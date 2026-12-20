//! Shared app self-update logic: SemVer comparison, GitHub Releases JSON parsing,
//! checksum file parsing, and UI state transitions across Android, Desktop, and iOS.

use serde_json::Value;

pub const UPDATE_REPO: &str = "holo-collab/holo-manga";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const AUTO_CHECK_INTERVAL_S: i64 = 24 * 3600;
pub const MAX_RELEASE_JSON_BYTES: u64 = 512 * 1024;
pub const MAX_CHECKSUM_BYTES: u64 = 64 * 1024;
pub const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateTarget {
    AndroidArm64,
    AndroidLiteArm64,
    AndroidLiteArmv7,
    WindowsX64,
    WindowsSetup,
    MacosArm64,
    LinuxBin,
    LinuxDeb,
    LinuxRpm,
    LinuxArch,
    LinuxFlatpak,
    Ios,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub html_url: String,
    pub prerelease: bool,
    pub asset: Option<ReleaseAsset>,
    pub checksums_url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppUpdateState {
    #[default]
    Idle,
    Checking { quiet: bool },
    UpToDate,
    Available(ReleaseInfo),
    Downloading { info: ReleaseInfo, done: u64, total: u64 },
    Installing(ReleaseInfo),
    ReadyToRestart(ReleaseInfo),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<String>,
}

impl AppVersion {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        let no_build = s.split('+').next().unwrap_or(s);
        let (core, pre) = match no_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p)),
            Some((_, _)) => return None,
            None => (no_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let major = parts[0].parse().ok()?;
        let minor = parts[1].parse().ok()?;
        let patch = if parts.len() == 3 { parts[2].parse().ok()? } else { 0 };
        let prerelease = match pre {
            Some(p) => {
                let ids: Vec<String> = p.split('.').map(str::to_string).collect();
                if ids.iter().any(|id| id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
                    return None;
                }
                ids
            }
            None => Vec::new(),
        };
        Some(Self { major, minor, patch, prerelease })
    }
}

impl Ord for AppVersion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            Ordering::Equal => {}
            ord => return ord,
        }
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => {}
        }
        for (a, b) in self.prerelease.iter().zip(&other.prerelease) {
            let a_num = a.bytes().all(|x| x.is_ascii_digit()).then(|| a.parse::<u64>().ok()).flatten();
            let b_num = b.bytes().all(|x| x.is_ascii_digit()).then(|| b.parse::<u64>().ok()).flatten();
            let ord = match (a_num, b_num) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => a.cmp(b),
            };
            if ord != Ordering::Equal {
                return ord;
            }
        }
        self.prerelease.len().cmp(&other.prerelease.len())
    }
}

impl PartialOrd for AppVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let Some(c) = AppVersion::parse(candidate) else { return false };
    let Some(cur) = AppVersion::parse(current) else { return false };
    c > cur
}

pub fn api_url(include_prerelease: bool) -> String {
    if include_prerelease {
        format!("https://api.github.com/repos/{UPDATE_REPO}/releases?per_page=10")
    } else {
        format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest")
    }
}

pub fn is_allowed_url(url: &str) -> bool {
    is_allowed_url_with(url, false)
}

pub fn is_allowed_url_with(url: &str, allow_loopback: bool) -> bool {
    let rest = if let Some(r) = url.strip_prefix("https://") {
        r
    } else if allow_loopback {
        if let Some(r) = url.strip_prefix("http://") {
            let host = r.split(['/', '?', '#']).next().unwrap_or("");
            let host_only = host.split(':').next().unwrap_or("");
            return matches!(host_only, "127.0.0.1" | "localhost");
        }
        return false;
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        host.as_str(),
        "github.com" | "api.github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    ) || host.ends_with(".githubusercontent.com")
}

pub fn parse_release_json(json: &str, include_prerelease: bool, target: UpdateTarget) -> Result<Option<ReleaseInfo>, String> {
    parse_release_json_for(json, include_prerelease, target, CURRENT_VERSION, false)
}

pub fn parse_release_json_for(
    json: &str,
    include_prerelease: bool,
    target: UpdateTarget,
    current_version: &str,
    allow_loopback: bool,
) -> Result<Option<ReleaseInfo>, String> {
    let val: Value = serde_json::from_str(json).map_err(|_| "Couldn't read update information".to_string())?;
    let list: Vec<&Value> = if let Some(arr) = val.as_array() {
        arr.iter().collect()
    } else if val.is_object() {
        vec![&val]
    } else {
        return Err("Couldn't read update information".into());
    };

    let mut best: Option<(AppVersion, ReleaseInfo)> = None;
    for rel in list {
        if rel["draft"].as_bool() == Some(true) {
            continue;
        }
        let prerelease = rel["prerelease"].as_bool() == Some(true);
        if prerelease && !include_prerelease {
            continue;
        }
        let Some(tag) = rel["tag_name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(ver) = AppVersion::parse(tag) else {
            continue;
        };
        if !is_newer(tag, current_version) {
            continue;
        }
        let html_url = rel["html_url"].as_str().unwrap_or("").trim().to_string();
        if !html_url.is_empty() && !is_allowed_url_with(&html_url, allow_loopback) {
            continue;
        }
        let assets = rel["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let asset = pick_asset(assets, target, allow_loopback);
        if target != UpdateTarget::Ios && asset.is_none() {
            continue;
        }
        let checksums_url = pick_checksums(assets, asset.as_ref().map(|a| a.name.as_str()), allow_loopback);
        let version = tag.strip_prefix('v').or_else(|| tag.strip_prefix('V')).unwrap_or(tag).to_string();
        let info = ReleaseInfo {
            version,
            tag: tag.to_string(),
            name: rel["name"].as_str().unwrap_or(tag).trim().to_string(),
            notes: rel["body"].as_str().unwrap_or("").trim().to_string(),
            html_url,
            prerelease,
            asset,
            checksums_url,
        };
        if best.as_ref().is_none_or(|(b, _)| ver > *b) {
            best = Some((ver, info));
        }
    }
    Ok(best.map(|(_, info)| info))
}

fn pick_asset(assets: &[Value], target: UpdateTarget, allow_loopback: bool) -> Option<ReleaseAsset> {
    if target == UpdateTarget::Ios {
        return None;
    }
    let mut ranked: Vec<(i32, ReleaseAsset)> = Vec::new();
    for a in assets {
        let Some(name) = a["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(url) = a["browser_download_url"].as_str().map(str::trim).filter(|u| is_allowed_url_with(u, allow_loopback)) else {
            continue;
        };
        let size = a["size"].as_u64().unwrap_or(0);
        if size > MAX_ASSET_BYTES {
            continue;
        }
        let Some(score) = score_asset(&name.to_ascii_lowercase(), target) else {
            continue;
        };
        let sha256 = parse_digest_field(a["digest"].as_str()).unwrap_or_default();
        ranked.push((score, ReleaseAsset { name: name.to_string(), url: url.to_string(), size, sha256 }));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    ranked.into_iter().next().map(|(_, a)| a)
}

fn score_asset(lower: &str, target: UpdateTarget) -> Option<i32> {
    if lower.ends_with(".sha256") || lower.ends_with(".sig") || lower.ends_with(".asc") {
        return None;
    }
    match target {
        UpdateTarget::AndroidArm64 => {
            if !lower.ends_with(".apk") || lower.contains("lite") || lower.contains("armv7") || lower.contains("armeabi") {
                None
            } else if lower.contains("arm64") {
                Some(20)
            } else {
                Some(10)
            }
        }
        UpdateTarget::AndroidLiteArm64 => {
            if !lower.ends_with(".apk") || lower.contains("armv7") || lower.contains("armeabi") {
                None
            } else if lower.contains("lite") && lower.contains("arm64") {
                Some(30)
            } else if lower.contains("lite") {
                Some(20)
            } else {
                None
            }
        }
        UpdateTarget::AndroidLiteArmv7 => {
            if !lower.ends_with(".apk") || lower.contains("arm64") {
                None
            } else if lower.contains("lite") && (lower.contains("armv7") || lower.contains("armeabi")) {
                Some(30)
            } else if lower.contains("armv7") || lower.contains("armeabi") {
                Some(20)
            } else {
                None
            }
        }
        UpdateTarget::WindowsX64 => (lower.ends_with(".exe") && !lower.contains("setup") && !lower.contains("installer"))
            .then(|| if lower.contains("windows") || lower.contains("x64") { 20 } else { 10 }),
        UpdateTarget::WindowsSetup => (lower.ends_with(".exe") && (lower.contains("setup") || lower.contains("installer")))
            .then(|| if lower.contains("windows") || lower.contains("x64") { 30 } else { 20 }),
        UpdateTarget::MacosArm64 => lower.ends_with(".dmg").then(|| if lower.contains("macos") || lower.contains("arm64") { 20 } else { 10 }),
        UpdateTarget::LinuxDeb => lower.ends_with(".deb").then(|| if lower.contains("amd64") || lower.contains("x86_64") { 20 } else { 10 }),
        UpdateTarget::LinuxRpm => lower.ends_with(".rpm").then(|| if lower.contains("x86_64") || lower.contains("amd64") { 20 } else { 10 }),
        UpdateTarget::LinuxArch => lower.ends_with(".pkg.tar.zst").then(|| if lower.contains("x86_64") { 20 } else { 10 }),
        UpdateTarget::LinuxFlatpak => lower.ends_with(".flatpak").then(|| if lower.contains("x86_64") || lower.contains("amd64") { 20 } else { 10 }),
        UpdateTarget::LinuxBin => {
            if lower == "holo-manga-linux-x64" {
                Some(30)
            } else if lower.contains("linux") && !lower.contains('.') {
                Some(10)
            } else {
                None
            }
        }
        UpdateTarget::Ios => None,
    }
}

fn pick_checksums(assets: &[Value], asset_name: Option<&str>, allow_loopback: bool) -> String {
    let want_sidecar = asset_name.map(|n| format!("{}.sha256", n.to_ascii_lowercase()));
    let mut best: Option<(i32, String)> = None;
    for a in assets {
        let Some(name) = a["name"].as_str().map(str::trim) else { continue };
        let Some(url) = a["browser_download_url"].as_str().map(str::trim).filter(|u| is_allowed_url_with(u, allow_loopback)) else {
            continue;
        };
        if a["size"].as_u64().unwrap_or(0) > MAX_CHECKSUM_BYTES {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let score = if want_sidecar.as_deref() == Some(lower.as_str()) {
            30
        } else if matches!(lower.as_str(), "sha256sums.txt" | "sha256sums" | "checksums.txt" | "checksums-sha256.txt") {
            20
        } else if lower.ends_with("-sums.txt") || lower.ends_with("_sums.txt") {
            15
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, url.to_string()));
        }
    }
    best.map_or_else(String::new, |(_, u)| u)
}

fn parse_digest_field(raw: Option<&str>) -> Option<String> {
    let hex = raw?.trim().strip_prefix("sha256:")?;
    is_hex_sha256(hex).then(|| hex.to_ascii_lowercase())
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_sha256_for(text: &str, asset_name: &str) -> Option<String> {
    let want = asset_name.trim().to_ascii_lowercase();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    for line in &lines {
        let mut parts = line.splitn(2, |c: char| c.is_ascii_whitespace());
        let first = parts.next().unwrap_or("");
        if is_hex_sha256(first) {
            let rest = parts.next().unwrap_or("").trim();
            let file = rest.trim_start_matches('*').trim_start_matches("./");
            let base = file.rsplit('/').next().unwrap_or(file).to_ascii_lowercase();
            if base == want {
                return Some(first.to_ascii_lowercase());
            }
        }
    }
    if lines.len() == 1 && is_hex_sha256(lines[0]) {
        return Some(lines[0].to_ascii_lowercase());
    }
    None
}

pub fn short_notes(notes: &str) -> String {
    let mut parts = Vec::new();
    for raw in notes.lines() {
        let line = raw.trim().trim_start_matches('#').trim().trim_start_matches(['-', '*', '+']).trim();
        if line.is_empty() {
            continue;
        }
        parts.push(line);
        if parts.len() >= 4 {
            break;
        }
    }
    let joined = parts.join("\n");
    if joined.chars().count() <= 220 {
        joined
    } else {
        let cut: String = joined.chars().take(217).collect();
        format!("{}...", cut.trim_end())
    }
}

pub fn progress_words(done: u64, total: u64) -> String {
    let mb = |b: u64| format!("{:.1} MB", b as f64 / (1024.0 * 1024.0));
    if total > 0 {
        let clamped = done.min(total);
        let pct = ((clamped as u128 * 100) / total as u128).min(100);
        format!("Downloading {} / {} ({pct}%)", mb(clamped), mb(total))
    } else {
        format!("Downloading {}", mb(done))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_handles_prefixes_prereleases_and_bad_tags() {
        assert!(is_newer("v0.6.2", "0.6.1"));
        assert!(is_newer("0.7.0", "0.6.1"));
        assert!(is_newer("0.6.2-preview.2", "0.6.2-preview.1"));
        assert!(is_newer("0.6.2-preview.10", "0.6.2-preview.2"));
        assert!(is_newer("0.6.2", "0.6.2-preview.10"));
        assert!(!is_newer("0.6.1", "0.6.1"));
        assert!(!is_newer("0.6.0", "0.6.1"));
        assert!(!is_newer("0.6.1-preview.1", "0.6.1"));
        assert!(AppVersion::parse("modules-20261211").is_none());
    }

    #[test]
    fn parse_release_picks_newest_matching_asset_and_respects_prerelease_flag() {
        let json = r###"[
          {"tag_name": "modules-20261211", "prerelease": false, "draft": false, "html_url": "https://github.com/holo-collab/holo-manga/releases/tag/m", "assets": []},
          {"tag_name": "v0.7.0-preview.2", "name": "Preview 2", "prerelease": true, "draft": false, "html_url": "https://github.com/holo-collab/holo-manga/releases/tag/v0.7.0-preview.2", "body": "## Changes\n- Unscrambling\n- Updater", "assets": [
            {"name": "holo-manga-linux-x64", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0-preview.2/holo-manga-linux-x64", "size": 50000000, "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"name": "holo-manga_0.7.0-preview.2_amd64.deb", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0-preview.2/holo-manga.deb", "size": 45000000},
            {"name": "holo-manga-x86_64.flatpak", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0-preview.2/holo-manga-x86_64.flatpak", "size": 78000000},
            {"name": "holo-manga-arm64-v8a.apk", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0-preview.2/holo-manga-arm64-v8a.apk", "size": 30000000},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0-preview.2/SHA256SUMS.txt", "size": 512}
          ]},
          {"tag_name": "v0.6.5", "name": "0.6.5", "prerelease": false, "draft": false, "html_url": "https://github.com/holo-collab/holo-manga/releases/tag/v0.6.5", "body": "Stable fix", "assets": [
            {"name": "holo-manga-linux-x64", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.6.5/holo-manga-linux-x64", "size": 50000000},
            {"name": "holo-manga-windows-x64.exe", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.6.5/holo-manga-windows-x64.exe", "size": 60000000},
            {"name": "holo-manga-windows-x64-setup.exe", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v0.6.5/holo-manga-windows-x64-setup.exe", "size": 55000000}
          ]}
        ]"###;
        let stable = parse_release_json_for(json, false, UpdateTarget::LinuxBin, "0.6.1", false).unwrap().unwrap();
        assert_eq!(stable.version, "0.6.5");
        assert_eq!(stable.asset.unwrap().name, "holo-manga-linux-x64");

        let win_portable = parse_release_json_for(json, false, UpdateTarget::WindowsX64, "0.6.1", false).unwrap().unwrap();
        assert_eq!(win_portable.asset.unwrap().name, "holo-manga-windows-x64.exe");

        let win_setup = parse_release_json_for(json, false, UpdateTarget::WindowsSetup, "0.6.1", false).unwrap().unwrap();
        assert_eq!(win_setup.asset.unwrap().name, "holo-manga-windows-x64-setup.exe");

        let pre = parse_release_json_for(json, true, UpdateTarget::AndroidArm64, "0.6.1", false).unwrap().unwrap();
        assert_eq!(pre.version, "0.7.0-preview.2");
        assert_eq!(pre.asset.unwrap().name, "holo-manga-arm64-v8a.apk");
        assert!(pre.checksums_url.ends_with("SHA256SUMS.txt"));

        let flatpak = parse_release_json_for(json, true, UpdateTarget::LinuxFlatpak, "0.6.1", false).unwrap().unwrap();
        assert_eq!(flatpak.asset.unwrap().name, "holo-manga-x86_64.flatpak");

        let linux = parse_release_json_for(json, true, UpdateTarget::LinuxBin, "0.6.1", false).unwrap().unwrap();
        assert_eq!(linux.asset.unwrap().sha256, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");

        let ios = parse_release_json_for(json, false, UpdateTarget::Ios, "0.6.1", false).unwrap().unwrap();
        assert!(ios.asset.is_none());
        assert_eq!(ios.version, "0.6.5");

        assert!(parse_release_json_for(json, false, UpdateTarget::LinuxBin, "0.6.5", false).unwrap().is_none());
    }

    #[test]
    fn checksum_parser_and_url_allowlist_work() {
        let sum = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  dist/holo-manga-linux-x64\n";
        assert_eq!(
            parse_sha256_for(sum, "holo-manga-linux-x64").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parse_sha256_for(sum, "other.exe").is_none());
        assert!(parse_sha256_for("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n", "x").is_some());

        assert!(is_allowed_url("https://api.github.com/repos/holo-collab/holo-manga/releases/latest"));
        assert!(is_allowed_url("https://objects.githubusercontent.com/file"));
        assert!(!is_allowed_url("http://github.com/holo-collab/holo-manga"));
        assert!(!is_allowed_url("https://evil.example/file.exe"));
    }

    #[test]
    fn state_machine_about_rows_auto_check_and_dialogs_behave_cleanly() {
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(3.0);
        st.settings.setup_done = true;

        // Quiet startup check runs once and waits 24 hours before checking again.
        st.maybe_auto_check_app_update(100_000);
        assert!(matches!(st.app_update, AppUpdateState::Checking { quiet: true }));
        assert!(matches!(
            st.take_cmds().as_slice(),
            [crate::ui::AppCmd::CheckAppUpdate { include_prerelease: false, quiet: true }]
        ));
        st.on_app_update_checked(true, 100_000, Ok(None), &db);
        assert_eq!(st.app_update, AppUpdateState::UpToDate);
        assert!(st.active_toast().is_none(), "quiet up-to-date shows no toast");

        // Next start before 24h elapsed does not auto-check.
        st.app_update = AppUpdateState::Idle;
        st.maybe_auto_check_app_update(100_000 + 3600);
        assert_eq!(st.app_update, AppUpdateState::Idle);
        assert!(st.take_cmds().is_empty());

        // Past 24h: release available raises toast action and Update row in About.
        st.maybe_auto_check_app_update(100_000 + AUTO_CHECK_INTERVAL_S);
        assert!(matches!(st.take_cmds().as_slice(), [crate::ui::AppCmd::CheckAppUpdate { .. }]));
        let rel = ReleaseInfo {
            version: "0.7.0".into(),
            tag: "v0.7.0".into(),
            name: "0.7.0".into(),
            notes: "- Faster startup".into(),
            html_url: "https://github.com/holo-collab/holo-manga/releases/tag/v0.7.0".into(),
            prerelease: false,
            asset: Some(ReleaseAsset {
                name: "holo-manga-linux-x64".into(),
                url: "https://github.com/holo-collab/holo-manga/releases/download/v0.7.0/holo-manga-linux-x64".into(),
                size: 10 << 20,
                sha256: String::new(),
            }),
            checksums_url: String::new(),
        };
        st.on_app_update_checked(true, 100_000 + AUTO_CHECK_INTERVAL_S, Ok(Some(rel)), &db);
        assert_eq!(st.toast_action(), Some(crate::ui::ToastAction::AppUpdate));

        let rows = st.settings_rows(crate::ui::SettingsSection::About);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[5], ("Check for updates".into(), "Version 0.7.0 available".into(), crate::ui::SetRowKind::Action("Update")));
        assert_eq!(rows[6].2, crate::ui::SetRowKind::Toggle(false));
        assert_eq!(rows[7], ("Privacy policy".into(), String::new(), crate::ui::SetRowKind::Action("View")));

        // Tapping row 5 opens confirmation dialog -> confirming starts DownloadAppUpdate.
        st.settings_row_tap(crate::ui::SettingsSection::About, 5, &db);
        assert_eq!(st.history_dialog.as_ref().map(|d| d.go.as_str()), Some("Update"));
        st.run_confirmed(crate::ui::Confirm::InstallAppUpdate, &db);
        assert!(matches!(st.app_update, AppUpdateState::Downloading { .. }));
        assert!(matches!(st.take_cmds().as_slice(), [crate::ui::AppCmd::DownloadAppUpdate { .. }]));

        // Cancelling resets to Idle cleanly.
        st.settings_row_tap(crate::ui::SettingsSection::About, 5, &db);
        assert_eq!(st.app_update, AppUpdateState::Idle);
        assert!(matches!(st.take_cmds().as_slice(), [crate::ui::AppCmd::CancelAppUpdate]));

        // iOS (`AppSelfInstall` lacking) opens release page instead of downloading binary.
        st.platform_lacks.push(crate::ui::Lacks::AppSelfInstall);
        st.request_app_update_check(false);
        let _ = st.take_cmds();
        let ios_rel = ReleaseInfo {
            version: "0.7.0".into(),
            tag: "v0.7.0".into(),
            name: "0.7.0".into(),
            notes: String::new(),
            html_url: "https://github.com/holo-collab/holo-manga/releases/tag/v0.7.0".into(),
            prerelease: false,
            asset: None,
            checksums_url: String::new(),
        };
        st.on_app_update_checked(false, 200_000, Ok(Some(ios_rel)), &db);
        assert_eq!(st.settings_rows(crate::ui::SettingsSection::About)[5].2, crate::ui::SetRowKind::Action("View"));
        st.open_app_update_dialog();
        assert_eq!(st.history_dialog.as_ref().map(|d| d.go.as_str()), Some("Open"));
        st.run_confirmed(crate::ui::Confirm::OpenAppRelease, &db);
        assert!(matches!(st.take_cmds().as_slice(), [crate::ui::AppCmd::OpenInBrowser { .. }]));
    }

    #[test]
    fn android_flavor_and_abi_matching_never_crosses_full_lite_or_abis() {
        let json = r###"{
            "tag_name": "v1.0.0",
            "prerelease": false,
            "draft": false,
            "html_url": "https://github.com/holo-collab/holo-manga/releases/tag/v1.0.0",
            "assets": [
                {"name": "holo-manga-1.0.0.apk", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v1.0.0/holo-manga-1.0.0.apk", "size": 18000000},
                {"name": "holo-manga-1.0.0-lite-arm64.apk", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v1.0.0/holo-manga-1.0.0-lite-arm64.apk", "size": 14000000},
                {"name": "holo-manga-1.0.0-lite-armv7.apk", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v1.0.0/holo-manga-1.0.0-lite-armv7.apk", "size": 13000000},
                {"name": "preview-62-sums.txt", "browser_download_url": "https://github.com/holo-collab/holo-manga/releases/download/v1.0.0/preview-62-sums.txt", "size": 900}
            ]
        }"###;
        let full = parse_release_json_for(json, false, UpdateTarget::AndroidArm64, "0.6.0", false).unwrap().unwrap();
        assert_eq!(full.asset.unwrap().name, "holo-manga-1.0.0.apk");
        assert!(full.checksums_url.ends_with("preview-62-sums.txt"));

        let lite64 = parse_release_json_for(json, false, UpdateTarget::AndroidLiteArm64, "0.6.0", false).unwrap().unwrap();
        assert_eq!(lite64.asset.unwrap().name, "holo-manga-1.0.0-lite-arm64.apk");

        let lite32 = parse_release_json_for(json, false, UpdateTarget::AndroidLiteArmv7, "0.6.0", false).unwrap().unwrap();
        assert_eq!(lite32.asset.unwrap().name, "holo-manga-1.0.0-lite-armv7.apk");
    }

    #[test]
    fn ready_with_restart_triggers_one_click_auto_relaunch() {
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(1.0);
        let rel = ReleaseInfo {
            version: "0.8.0".into(),
            tag: "v0.8.0".into(),
            name: "0.8.0".into(),
            notes: String::new(),
            html_url: "https://github.com/holo-collab/holo-manga/releases/tag/v0.8.0".into(),
            prerelease: false,
            asset: Some(ReleaseAsset {
                name: "holo-manga-linux-x64".into(),
                url: "https://github.com/holo-collab/holo-manga/releases/download/v0.8.0/holo-manga-linux-x64".into(),
                size: 10 << 20,
                sha256: String::new(),
            }),
            checksums_url: String::new(),
        };
        st.on_app_update_checked(false, 100, Ok(Some(rel)), &db);
        st.run_confirmed(crate::ui::Confirm::InstallAppUpdate, &db);
        let _ = st.take_cmds();
        st.on_app_update_progress(5 << 20, 10 << 20);
        assert_eq!(progress_words(5 << 20, 10 << 20), "Downloading 5.0 MB / 10.0 MB (50%)");
        st.on_app_update_installing();
        st.on_app_update_ready(true, "Restarting Holo Manga...".into());
        assert!(matches!(st.app_update, AppUpdateState::ReadyToRestart(_)));
        assert!(matches!(st.take_cmds().as_slice(), [crate::ui::AppCmd::RestartForAppUpdate]));
    }

    #[test]
    fn privacy_policy_and_appstore_compliance_gates() {
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        let mut st = crate::ui::AppState::new(1.0);
        st.converted_extensions = true;
        st.settings.setup_done = true;

        // Privacy policy row is always present and opens https://hollocollab.app/privacy.
        let about = st.settings_rows(crate::ui::SettingsSection::About);
        let pp_idx = about.iter().position(|r| r.0 == "Privacy policy").expect("Privacy policy row");
        st.settings_row_tap(crate::ui::SettingsSection::About, pp_idx, &db);
        let cmds = st.take_cmds();
        assert!(
            cmds.iter().any(|c| matches!(c, crate::ui::AppCmd::OpenInBrowser { url } if url.0 == "https://hollocollab.app/privacy")),
            "expected privacy policy OpenInBrowser, got {cmds:?}"
        );

        #[cfg(feature = "appstore")]
        {
            assert!(!st.settings.show_nsfw_sources, "18+ sources must default off in appstore builds");
            assert!(crate::ui::OFFICIAL_LIST.is_empty());
            assert!(crate::ui::OFFICIAL_ADULT_LIST.is_empty());
            assert!(st.official_repo_rect().is_none());
            assert!(!st.addon_usable(crate::addons::Addon::Torrentio));
            assert!(!crate::addons::is_torrentio_source(crate::addons::TORRENTIO_ANIME));
            assert!(crate::addons::torrentio_sources().is_empty());
            assert!(about.iter().all(|r| !r.0.contains("Check for updates") && !r.0.contains("pre-releases")));
            assert!(!about[0].1.to_ascii_lowercase().contains("beta"), "App Store About version must not say beta: {}", about[0].1);
            st.maybe_auto_check_app_update(100_000);
            assert!(st.take_cmds().is_empty(), "appstore builds must never auto-check GitHub releases");
        }
    }
}
