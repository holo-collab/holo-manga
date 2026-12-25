//! Custom URL scheme deep-link parser for one-click repository and extension adding from websites:
//! - `holomanga://add-repo?url=<encoded>[&name=<encoded>]`
//! - `holomanga://add-extension?pkg=<id>[&repo=<encoded>][&name=<encoded>]`
//!
//! On non-store sideload builds (`#[cfg(not(feature = "appstore"))]`), when the host passes
//! `allow_mihon_schemes = true` (Android `full`/`lite`), `tachiyomi://` and `aniyomi://` are
//! also accepted for seamless compatibility with existing community links.

/// A parsed and validated deep-link request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLink {
    AddRepo { repo_url: String, name: Option<String> },
    AddExtension { repo_url: Option<String>, pkg: String, name: Option<String> },
}

/// An extension install waiting for its repository index to finish fetching after user confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeepLinkInstall {
    pub repo_norm: Option<String>,
    pub pkg: String,
    pub display: String,
}

/// Returns true when `raw` is a valid add-repo or add-extension deep link for this platform.
pub fn is_deep_link_url(raw: &str, allow_mihon_schemes: bool) -> bool {
    parse_deep_link(raw, allow_mihon_schemes).is_some()
}

/// Parses and validates a custom-scheme URL (`holomanga://add-repo` / `holomanga://add-extension`,
/// plus `tachiyomi://` and `aniyomi://` when allowed on non-store sideload builds).
pub fn parse_deep_link(raw: &str, allow_mihon_schemes: bool) -> Option<DeepLink> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return None;
    }
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    let scheme_ok = scheme == "holomanga" || {
        #[cfg(not(feature = "appstore"))]
        {
            allow_mihon_schemes && (scheme == "tachiyomi" || scheme == "aniyomi")
        }
        #[cfg(feature = "appstore")]
        {
            let _ = allow_mihon_schemes;
            false
        }
    };
    if !scheme_ok {
        return None;
    }
    // Ignore URL fragment when parsing host + query.
    let no_frag = rest.split('#').next().unwrap_or(rest);
    let (host_path, query) = no_frag.split_once('?').unwrap_or((no_frag, ""));
    let action = host_path.trim_end_matches('/').to_ascii_lowercase();

    match action.as_str() {
        "add-repo" => {
            let repo_raw = find_query(query, &["url", "repo"], false)?;
            let repo_url = validate_repo_url(&repo_raw)?;
            let name = find_query(query, &["name"], true)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control));
            Some(DeepLink::AddRepo { repo_url, name })
        }
        "add-extension" => {
            let pkg_raw = find_query(query, &["pkg", "package", "id"], false)?;
            let pkg = validate_pkg(&pkg_raw)?;
            let repo_url = match find_query(query, &["repo", "url"], false) {
                Some(u) if !u.trim().is_empty() => Some(validate_repo_url(&u)?),
                _ => None,
            };
            let name = find_query(query, &["name"], true)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control));
            Some(DeepLink::AddExtension { repo_url, pkg, name })
        }
        _ => None,
    }
}

fn find_query(query: &str, keys: &[&str], plus_as_space: bool) -> Option<String> {
    for want in keys {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k.eq_ignore_ascii_case(want) {
                let decoded = percent_decode(v, plus_as_space)?;
                if !decoded.is_empty() {
                    return Some(decoded);
                }
            }
        }
    }
    None
}

fn percent_decode(input: &str, plus_as_space: bool) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return None;
                }
                let hi = hex_val(bytes[i + 1])?;
                let lo = hex_val(bytes[i + 2])?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn validate_repo_url(raw: &str) -> Option<String> {
    let u = raw.trim();
    if u.is_empty() || u.len() > 2048 {
        return None;
    }
    if u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let after = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))?;
    let host = after.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.contains('@') {
        return None;
    }
    Some(u.trim_end_matches('/').to_string())
}

fn validate_pkg(raw: &str) -> Option<String> {
    let p = raw.trim();
    if p.is_empty() || p.len() > 256 {
        return None;
    }
    if p.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    if p.contains('/') || p.contains('\\') || p.contains("..") {
        return None;
    }
    Some(p.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_holomanga_add_repo_and_add_extension() {
        let r = parse_deep_link(
            "holomanga://add-repo?url=https%3A%2F%2Fexample.com%2Frepo%2Findex.min.json%2F&name=My+Repo",
            false,
        );
        assert_eq!(
            r,
            Some(DeepLink::AddRepo {
                repo_url: "https://example.com/repo/index.min.json".into(),
                name: Some("My Repo".into()),
            })
        );

        let e = parse_deep_link(
            "HOLOMANGA://ADD-EXTENSION/?repo=https%3A%2F%2Fexample.com%2Findex.json&pkg=eu.kanade.test&name=Test+Source",
            false,
        );
        assert_eq!(
            e,
            Some(DeepLink::AddExtension {
                repo_url: Some("https://example.com/index.json".into()),
                pkg: "eu.kanade.test".into(),
                name: Some("Test Source".into()),
            })
        );

        // Plus signs in pkg/url must NOT be turned into spaces.
        assert_eq!(
            parse_deep_link("holomanga://add-repo?url=https://example.com/a+b/index.json", false),
            Some(DeepLink::AddRepo {
                repo_url: "https://example.com/a+b/index.json".into(),
                name: None,
            })
        );
    }

    #[test]
    fn mihon_schemes_respect_allow_flag() {
        let t = "tachiyomi://add-repo?url=https://example.com/index.min.json";
        let a = "aniyomi://add-extension?repo=https://example.com/index.json&pkg=com.anime.src";
        assert_eq!(parse_deep_link(t, false), None);
        assert_eq!(parse_deep_link(a, false), None);
        #[cfg(not(feature = "appstore"))]
        {
            assert!(matches!(parse_deep_link(t, true), Some(DeepLink::AddRepo { .. })));
            assert!(matches!(parse_deep_link(a, true), Some(DeepLink::AddExtension { .. })));
        }
    }

    #[test]
    fn rejects_invalid_or_unsafe_links() {
        for bad in [
            "",
            "https://example.com/add-repo?url=https://a.com/index.json",
            "holomanga://anilist-auth?code=123",
            "holomanga://add-repo?url=javascript:alert(1)",
            "holomanga://add-repo?url=file:///etc/passwd",
            "holomanga://add-repo?url=content://evil",
            "holomanga://add-repo?url=https://user@example.com/index.json",
            "holomanga://add-repo?url=https://bad%20host/index.json",
            "holomanga://add-repo",
            "holomanga://add-extension?pkg=../evil",
            "holomanga://add-extension?pkg=a/b",
            "holomanga://add-extension",
            "holomanga://add-repo?url=https://example.com/%ZZ",
        ] {
            assert_eq!(parse_deep_link(bad, true), None, "should reject {bad}");
        }
    }
}
