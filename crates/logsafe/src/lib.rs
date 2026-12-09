//! What the app's log may say. A configured service's address and key are registered when they are
//! read ([`secret`]); every line the log writes goes through [`scrub`], which also masks the
//! usual carriers of secrets (bearer and cookie headers, `token=` style query values, sign-in links).
//! Each platform wraps its logger in [`Scrubbed`], so no call site has to remember.

use std::sync::Mutex;

static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Registers something that must never be written to the log (a key, an address, its host).
/// Values shorter than 4 characters are ignored (they would mask ordinary words).
pub fn secret(value: &str) {
    let v = value.trim();
    if v.len() < 4 {
        return;
    }
    let mut all = SECRETS.lock().unwrap();
    if !all.iter().any(|s| s == v) {
        all.push(v.to_string());
    }
}

/// Registers an address and the pieces of it a line could carry: the whole, without the scheme, and the host.
pub fn secret_address(addr: &str) {
    let a = addr.trim().trim_end_matches('/');
    if a.is_empty() {
        return;
    }
    secret(a);
    let rest = a.split("://").nth(1).unwrap_or(a);
    secret(rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    secret(host.split(':').next().unwrap_or(""));
}

/// Query or header names whose values are masked.
const KEYS: [&str; 16] = [
    "access_token", "refresh_token", "id_token", "token", "api_key", "apikey", "key", "secret", "password", "passwd", "code", "session", "sid", "auth", "authorization", "signature",
];

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Masks the secrets in one log line.
pub fn scrub(line: &str) -> String {
    let mut out = line.to_string();
    for s in SECRETS.lock().unwrap().iter() {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "***");
        }
    }
    out = mask_headers(&out);
    out = mask_pairs(&out);
    out = mask_sign_in(&out);
    out
}

/// `Cookie: ...`, `Set-Cookie: ...` and `Authorization: ...`/`Bearer x` carry the rest of the line or word.
fn mask_headers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let lower = s.to_ascii_lowercase();
    let mut i = 0;
    while i < s.len() {
        let rest = &lower[i..];
        let hit = ["set-cookie:", "cookie:", "authorization:"].iter().find(|h| rest.starts_with(**h));
        if let Some(h) = hit {
            out.push_str(&s[i..i + h.len()]);
            out.push_str(" ***");
            // to the end of the line
            i += s[i..].find(['\n', '\r']).unwrap_or(s.len() - i);
            continue;
        }
        if rest.starts_with("bearer ") {
            out.push_str(&s[i..i + 7]);
            out.push_str("***");
            let end = s[i + 7..].find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',').map(|e| i + 7 + e).unwrap_or(s.len());
            i = end;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `name=value` and `"name":"value"` where the name is one of [`KEYS`].
fn mask_pairs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if is_key_char(b[i]) && (i == 0 || !is_key_char(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_key_char(b[j]) {
                j += 1;
            }
            let name: String = b[i..j].iter().collect::<String>().to_ascii_lowercase();
            let quoted = j < b.len() && b[j] == '"';
            let k = if quoted { j + 1 } else { j };
            let sep = k < b.len() && (b[k] == '=' || b[k] == ':');
            if KEYS.contains(&name.as_str()) && sep {
                out.extend(b[i..=k].iter());
                let mut v = k + 1;
                while v < b.len() && (b[v] == ' ' || b[v] == '"') {
                    out.push(b[v]);
                    v += 1;
                }
                out.push_str("***");
                while v < b.len() && !matches!(b[v], '&' | ' ' | '"' | '\'' | ',' | ')' | '}' | '\n') {
                    v += 1;
                }
                i = v;
                continue;
            }
            out.extend(b[i..j].iter());
            i = j;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// A sign-in link (`.../oauth/authorize?...`, `holomanga://...-auth?code=`) keeps only its host.
fn mask_sign_in(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("://") {
        let start = rest[..p].rfind(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '.' && c != '-').map(|x| x + 1).unwrap_or(0);
        let end = rest[p..].find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')').map(|e| p + e).unwrap_or(rest.len());
        let url = &rest[start..end];
        let l = url.to_ascii_lowercase();
        let sign_in = ["oauth", "/authorize", "-auth", "/login", "/signin", "/sign-in", "/auth/"].iter().any(|m| l.contains(m));
        out.push_str(&rest[..start]);
        if sign_in {
            let host_end = url[p - start + 3..].find(['/', '?', '#']).map(|e| p - start + 3 + e).unwrap_or(url.len());
            out.push_str(&url[..host_end]);
            out.push_str("/***");
        } else {
            out.push_str(url);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A logger that scrubs every line before the real one writes it.
pub struct Scrubbed<L: log::Log>(pub L);

impl<L: log::Log> log::Log for Scrubbed<L> {
    fn enabled(&self, m: &log::Metadata) -> bool {
        self.0.enabled(m)
    }
    fn log(&self, r: &log::Record) {
        let text = scrub(&r.args().to_string());
        self.0.log(&log::Record::builder().args(format_args!("{text}")).level(r.level()).target(r.target()).file(r.file()).line(r.line()).module_path(r.module_path()).build());
    }
    fn flush(&self) {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_built_from_a_request_to_a_configured_service_carries_no_host_or_key() {
        secret_address("https://llm.service-test.example/v1");
        secret("sk-live-abc123XYZ");
        let line = "translating chapter 5 via Provider { address: \"https://llm.service-test.example/v1\", key: \"sk-live-abc123XYZ\" }; POST https://llm.service-test.example/v1/chat/completions failed: connect to llm.service-test.example: refused (Bearer sk-live-abc123XYZ)";
        let out = scrub(line);
        for bad in ["llm.service-test.example", "sk-live-abc123XYZ", "service-test"] {
            assert!(!out.contains(bad), "{bad} in: {out}");
        }
        assert!(out.contains("translating chapter 5"), "{out}");
    }

    #[test]
    fn tokens_cookies_and_sign_in_links_are_masked() {
        let out = scrub("GET https://api.site.example/x?access_token=AAA111&page=2 Set-Cookie: sid=zzz; Path=/\nnext line");
        assert!(!out.contains("AAA111") && !out.contains("zzz"), "{out}");
        assert!(out.contains("page=2") && out.contains("next line"), "{out}");
        let out = scrub(r#"body {"refresh_token":"RRR222","name":"x"}"#);
        assert!(!out.contains("RRR222") && out.contains("\"name\":\"x\""), "{out}");
        let out = scrub("opened https://anilist.co/api/v2/oauth/authorize?client_id=1&response_type=token and holomanga://anilist-auth?code=CCC333 done");
        assert!(!out.contains("client_id") && !out.contains("CCC333"), "{out}");
        assert!(out.contains("https://anilist.co") && out.ends_with("done"), "{out}");
        assert_eq!(scrub("an ordinary line about keyboards and passwords"), "an ordinary line about keyboards and passwords");
        assert!(scrub("a key=value pair").contains("key=***"));
    }

    #[test]
    fn short_secrets_do_not_mask_words() {
        secret("ab");
        assert_eq!(scrub("a lab about abc"), "a lab about abc");
    }
}

#[cfg(test)]
mod video_tests {
    use super::*;

    #[test]
    fn a_stream_address_with_a_token_in_its_query_is_masked_in_the_log() {
        let out = scrub("video: opened https://srv23.host.example/DDL/ANIME/X/X_Ep_01_SUB_ITA.mp4?token=y-mXcefOfMFZyhc1JwJn8g&expires=1796879895 (headers: )");
        assert!(!out.contains("y-mXcef"), "{out}");
        assert!(out.contains("srv23.host.example") && out.contains("(headers: )"), "{out}");
    }
}
