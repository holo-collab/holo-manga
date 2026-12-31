//! Extension repositories, source filtering, install/remove lifecycle, and category menus.

use super::*;

/// A readable name for an extension repo: "owner/project" for GitHub, otherwise the site name.
pub fn repo_label(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let host = parts.next().unwrap_or("").to_string();
    if host == "github.com" || host == "raw.githubusercontent.com" {
        if let (Some(owner), Some(project)) = (parts.next(), parts.next()) {
            return format!("{owner}/{project}");
        }
    }
    if host.is_empty() { url.to_string() } else { host }
}

pub(super) fn sort_sources(out: &mut [SourceInfo]) {
    out.sort_by(|a, b| {
        let rank = |s: &SourceInfo| -> u8 {
            if s.is_local {
                0
            } else if s.lang.eq_ignore_ascii_case("en") {
                1
            } else if s.lang.eq_ignore_ascii_case("all") {
                2
            } else {
                3
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

impl AppState {
    pub fn refresh_detail_manga(&mut self) {
        if self.detail_loading {
            return;
        }
        let Some(m) = self.detail_manga.as_ref() else { return };
        let sid = m.source_id;
        let url = m.url.clone();
        let title = m.title.clone();
        self.detail_loading = true;
        self.detail_error = None;
        self.cmds.push(AppCmd::FetchMangaDetails { source_id: sid, manga_url: url.clone(), manga_title: title.clone() });
        self.cmds.push(AppCmd::FetchChapters { source_id: sid, manga_url: url, manga_title: title, background: false });
        self.toast(self.tr("Refreshing details & chapters..."));
    }

    /// Whether `s` is classified as 18+ / NSFW (extension index rating overrides the source flag).
    pub fn source_is_nsfw(&self, s: &SourceInfo) -> bool {
        match self.repo_extensions.iter().find(|e| e.pkg == s.pkg_name && !s.pkg_name.is_empty()) {
            Some(e) => e.nsfw != 0,
            None => s.is_nsfw && !self.settings.all_ages_pkgs.contains(&s.pkg_name),
        }
    }

    /// 30-day TTL for runtime-detected Cloudflare host/package tags.
    pub const CLOUDFLARE_TTL_SECS: i64 = 30 * 86_400;

    fn cf_now_secs() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1)
    }

    /// Extracts a normalized lowercase hostname (without `www.`) from a URL or bare host.
    pub fn normalize_cf_host(url_or_host: &str) -> Option<String> {
        let trimmed = url_or_host.trim();
        if trimmed.is_empty() {
            return None;
        }
        let rest = trimmed.split_once("://").map_or(trimmed, |(_, r)| r);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit('@').next().unwrap_or("");
        let host = if let Some(v6) = host_port.strip_prefix('[') {
            v6.split(']').next().unwrap_or("")
        } else {
            host_port.split(':').next().unwrap_or("")
        };
        let low = host.trim().trim_end_matches('.').to_ascii_lowercase();
        let low = low.strip_prefix("www.").unwrap_or(&low);
        if low.is_empty() || !low.contains('.') || low.contains(char::is_whitespace) || low.contains(',') || low.contains('=') {
            return None;
        }
        Some(low.to_string())
    }

    /// True when an error string from a source/extension indicates a Cloudflare or browser check challenge.
    pub fn is_cloudflare_error(err: &str) -> bool {
        if ui_browser_check::SiteFailure::parse(err).is_some() {
            return true;
        }
        let low = err.to_ascii_lowercase();
        [
            "cloudflare",
            "cf-mitigated",
            "cf_clearance",
            "turnstile",
            "just a moment",
            "browser check",
            "challenge-platform",
        ]
        .iter()
        .any(|w| low.contains(w))
    }

    fn record_cf_key(&mut self, key: String, now_secs: i64) {
        let prev = self.settings.cloudflare_hosts.get(&key).copied();
        // Avoid redundant SQLite writes if already refreshed within the last 24h.
        if prev.is_some_and(|t| now_secs.saturating_sub(t) < 86_400) {
            return;
        }
        self.settings.cloudflare_hosts.insert(key, now_secs);
        // Prune expired entries (>30 days) and cap total entries to 256.
        let cutoff = now_secs.saturating_sub(Self::CLOUDFLARE_TTL_SECS);
        self.settings.cloudflare_hosts.retain(|_, ts| *ts >= cutoff);
        while self.settings.cloudflare_hosts.len() > 256 {
            if let Some(oldest) = self
                .settings
                .cloudflare_hosts
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
            {
                self.settings.cloudflare_hosts.remove(&oldest);
            } else {
                break;
            }
        }
        self.settings_unsaved = true;
        self.ext_sub_cache.1.clear();
        self.needs_redraw = true;
    }

    fn cf_key_active(&self, key: &str, now_secs: i64) -> bool {
        let cutoff = now_secs.saturating_sub(Self::CLOUDFLARE_TTL_SECS);
        self.settings.cloudflare_hosts.get(key).is_some_and(|&ts| ts >= cutoff)
    }

    /// Persists a runtime-detected Cloudflare-protected hostname (e.g. from `CloudflareInterceptor`).
    pub fn note_cloudflare_host(&mut self, host_or_url: &str) {
        self.note_cloudflare_host_at(host_or_url, Self::cf_now_secs());
    }

    pub fn note_cloudflare_host_at(&mut self, host_or_url: &str, now_secs: i64) {
        let Some(host) = Self::normalize_cf_host(host_or_url) else { return };
        self.record_cf_key(host.clone(), now_secs);
        let matching_pkgs: Vec<String> = self
            .sources
            .iter()
            .filter(|s| {
                !s.pkg_name.is_empty()
                    && Self::normalize_cf_host(&s.base_url).as_deref() == Some(host.as_str())
            })
            .map(|s| s.pkg_name.clone())
            .collect();
        for pkg in matching_pkgs {
            self.record_cf_key(format!("pkg:{pkg}"), now_secs);
        }
    }

    /// Records that `source_id` (and optionally `challenge_url`) answered with a Cloudflare challenge.
    pub fn note_cloudflare_for_source(&mut self, source_id: i64, challenge_url: Option<&str>) {
        self.note_cloudflare_for_source_at(source_id, challenge_url, Self::cf_now_secs());
    }

    pub fn note_cloudflare_for_source_at(&mut self, source_id: i64, challenge_url: Option<&str>, now_secs: i64) {
        if let Some(url) = challenge_url
            && let Some(host) = Self::normalize_cf_host(url)
        {
            self.record_cf_key(host, now_secs);
        }
        if let Some(src) = self.source_by_id(source_id).cloned() {
            if let Some(host) = Self::normalize_cf_host(&src.base_url) {
                self.record_cf_key(host, now_secs);
            }
            if !src.pkg_name.is_empty() {
                self.record_cf_key(format!("pkg:{}", src.pkg_name), now_secs);
            }
        }
    }

    /// Inspects an error returned by `source_id`; if it's a Cloudflare challenge, remembers the source.
    pub fn note_cloudflare_error(&mut self, source_id: i64, err: &str) {
        if !Self::is_cloudflare_error(err) {
            return;
        }
        let challenge_url = ui_browser_check::SiteFailure::parse(err).map(|f| match f {
            ui_browser_check::SiteFailure::BrowserChallenge { url } => url,
        });
        self.note_cloudflare_for_source(source_id, challenge_url.as_deref());
    }

    /// Whether `s` is known to be protected by Cloudflare (via repo tag or runtime detection within 30 days).
    pub fn source_is_cloudflare(&self, s: &SourceInfo) -> bool {
        self.source_is_cloudflare_at(s, Self::cf_now_secs())
    }

    pub(crate) fn rebuild_cf_repo_index(&mut self) {
        self.cf_repo_pkgs.clear();
        self.cf_repo_source_ids.clear();
        for e in &self.repo_extensions {
            if e.cloudflare {
                if !e.pkg.is_empty() {
                    self.cf_repo_pkgs.insert(e.pkg.clone());
                }
                for &sid in &e.source_ids {
                    self.cf_repo_source_ids.insert(sid);
                }
            }
        }
        self.cf_repo_indexed_len = self.repo_extensions.len();
    }

    pub fn source_is_cloudflare_at(&self, s: &SourceInfo, now_secs: i64) -> bool {
        if s.is_local || is_torrentio_source(s.id) {
            return false;
        }
        if self.cf_repo_indexed_len == self.repo_extensions.len() {
            if (!s.pkg_name.is_empty() && self.cf_repo_pkgs.contains(&s.pkg_name))
                || self.cf_repo_source_ids.contains(&s.id)
            {
                return true;
            }
        } else if self.repo_extensions.iter().any(|e| {
            e.cloudflare && ((!s.pkg_name.is_empty() && e.pkg == s.pkg_name) || e.source_ids.contains(&s.id))
        }) {
            return true;
        }
        if self.settings.cloudflare_hosts.is_empty() {
            return false;
        }
        if !s.pkg_name.is_empty() && self.cf_key_active(&format!("pkg:{}", s.pkg_name), now_secs) {
            return true;
        }
        if let Some(host) = Self::normalize_cf_host(&s.base_url)
            && self.cf_key_active(&host, now_secs)
        {
            return true;
        }
        false
    }

    /// Whether repo extension `e` is known to be protected by Cloudflare (pre-install repo tag or runtime detection).
    pub fn ext_is_cloudflare(&self, e: &RepoExtension) -> bool {
        self.ext_is_cloudflare_at(e, Self::cf_now_secs())
    }

    pub fn ext_is_cloudflare_at(&self, e: &RepoExtension, now_secs: i64) -> bool {
        if e.cloudflare {
            return true;
        }
        if self.cf_repo_indexed_len == self.repo_extensions.len()
            && !e.pkg.is_empty()
            && self.cf_repo_pkgs.contains(&e.pkg)
        {
            return true;
        }
        if self.settings.cloudflare_hosts.is_empty() {
            return false;
        }
        if !e.pkg.is_empty() && self.cf_key_active(&format!("pkg:{}", e.pkg), now_secs) {
            return true;
        }
        self.sources.iter().any(|s| {
            ((!e.pkg.is_empty() && s.pkg_name == e.pkg) || e.source_ids.contains(&s.id))
                && self.source_is_cloudflare_at(s, now_secs)
        })
    }

    /// With 18+ off, an adult source still shows when the library reads from it.
    pub(super) fn source_shown_for_age(&self, s: &SourceInfo) -> bool {
        let adult = self.source_is_nsfw(s);
        self.settings.show_nsfw_sources
            || !adult
            || self.library.iter().any(|m| m.source_id == s.id)
            || self.private_library.iter().any(|m| m.source_id == s.id)
    }

    pub fn filtered_sources(&self) -> Vec<SourceInfo> {
        self.filtered_sources_of(self.kind())
    }

    /// The sites shown for side `kind` (0 manga, 1 anime), after the language, age and search
    /// filters.
    pub fn filtered_sources_of(&self, kind: i32) -> Vec<SourceInfo> {
        let q = self.source_query.trim().to_ascii_lowercase();
        let mut out: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| self.source_shown_for_age(s))
            .filter(|s| s.kind == kind)
            .filter(|s| {
                if !(s.is_local || is_torrentio_source(s.id) || self.lang_ok(&s.lang)) {
                    return false;
                }
                if !q.is_empty() {
                    return s.name.to_ascii_lowercase().contains(&q)
                        || s.lang.to_ascii_lowercase().contains(&q)
                        || s.base_url.to_ascii_lowercase().contains(&q);
                }
                true
            })
            .cloned()
            .collect();
        sort_sources(&mut out);
        out
    }

    /// Whether this device can run in-app `.js` / `.js.gz` extensions (either JS-only or hybrid).
    pub fn supports_js_extensions(&self) -> bool {
        self.converted_extensions || self.hybrid_extensions
    }

    /// Whether `ext` is a converted desktop/iOS module package (`.wasm` or `.js`).
    fn ext_path_ends_with_ci(apk: &str, suffix: &str) -> bool {
        let path = apk.split(['?', '#']).next().unwrap_or(apk).as_bytes();
        let suf = suffix.as_bytes();
        path.len() >= suf.len() && path[path.len() - suf.len()..].eq_ignore_ascii_case(suf)
    }

    pub fn is_converted_ext(ext: &RepoExtension) -> bool {
        Self::ext_path_ends_with_ci(&ext.apk, ".wasm")
            || Self::ext_path_ends_with_ci(&ext.apk, ".wasm.gz")
            || Self::ext_path_ends_with_ci(&ext.apk, ".js")
            || Self::ext_path_ends_with_ci(&ext.apk, ".js.gz")
    }

    /// Whether `ext` is a QuickJS/JSC `.js` or `.js.gz` module package.
    pub fn is_js_ext(ext: &RepoExtension) -> bool {
        if ext.pkg.starts_with("lnreader.") {
            return true;
        }
        Self::ext_path_ends_with_ci(&ext.apk, ".js") || Self::ext_path_ends_with_ci(&ext.apk, ".js.gz")
    }

    /// Whether `ext` can be installed on this platform (or has an empty filename in unit fixtures).
    pub fn is_compatible_ext(&self, ext: &RepoExtension) -> bool {
        if ext.apk.trim().is_empty() {
            return true;
        }
        if self.hybrid_extensions {
            return !Self::is_converted_ext(ext) || Self::is_js_ext(ext);
        }
        Self::is_converted_ext(ext) == self.converted_extensions
    }

    /// Merges extensions from multiple repos (e.g. Keiyoushi + Yuzono) by package name.
    /// When a platform runs converted modules (`.wasm`/`.js`), a converted entry always beats an `.apk`
    /// entry so adding a Mihon/Aniyomi repo alongside the converted list never hides installable
    /// extensions; on hybrid platforms (Android), both `.apk` and `.js`/`.js.gz` entries coexist
    /// keyed by `(pkg, is_js)`; otherwise `.apk` beats converted modules.
    pub fn merge_repo_extensions(&mut self, incoming: Vec<RepoExtension>) {
        let had_updates = !self.extension_updates().is_empty();
        if self.hybrid_extensions {
            let hybrid_ok = |e: &RepoExtension| e.apk.trim().is_empty() || !Self::is_converted_ext(e) || Self::is_js_ext(e);
            let mut by_key: HashMap<(String, bool), RepoExtension> = self
                .repo_extensions
                .drain(..)
                .filter(|e| hybrid_ok(e))
                .map(|e| ((e.pkg.clone(), Self::is_js_ext(&e)), e))
                .collect();
            for ext in incoming {
                if !hybrid_ok(&ext) {
                    continue;
                }
                let key = (ext.pkg.clone(), Self::is_js_ext(&ext));
                let keep_old = by_key.get(&key).is_some_and(|old| old.code > ext.code);
                if !keep_old {
                    by_key.insert(key, ext);
                }
            }
            self.repo_extensions = by_key.into_values().collect();
            self.sync_installed_flags();
            self.note_banner_appeared(had_updates);
            return;
        }
        let wants_converted = self.converted_extensions;
        let is_converted = |e: &RepoExtension| Self::is_converted_ext(e);
        let mut by_pkg: HashMap<String, RepoExtension> = self
            .repo_extensions
            .drain(..)
            .map(|e| (e.pkg.clone(), e))
            .collect();
        for ext in incoming {
            let ext_ok = is_converted(&ext) == wants_converted;
            let keep_old = match by_pkg.get(&ext.pkg) {
                Some(old) => {
                    let old_ok = is_converted(old) == wants_converted;
                    (old_ok && !ext_ok) || (old_ok == ext_ok && old.code > ext.code)
                }
                None => false,
            };
            if !keep_old {
                by_pkg.insert(ext.pkg.clone(), ext);
            }
        }
        self.repo_extensions = by_pkg.into_values().collect();
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// The "updates ready" row just came into a page that was showing: it moves the rows under
    /// the pointer, so taps on it wait a moment (see `EXT_BANNER_SETTLE`).
    fn note_banner_appeared(&mut self, had_updates: bool) {
        if !had_updates && !self.extension_updates().is_empty() {
            self.ext_banner_since = Some(Instant::now());
        }
    }

    /// The versions of the extensions really loaded: the page's Installed marks follow them.
    pub fn on_installed_versions(&mut self, versions: HashMap<String, i64>) {
        let had_updates = !self.extension_updates().is_empty();
        self.installed_versions = Some(versions);
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// Installed converted module checksums, read and cached by the host outside drawing.
    pub fn on_installed_checksums(&mut self, checksums: HashMap<String, String>) {
        let had_updates = !self.extension_updates().is_empty();
        self.installed_checksums = checksums;
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    /// The computer reads each installed file's own version name: kept for the rows.
    pub fn on_installed_version_names(&mut self, names: HashMap<String, String>) {
        for e in &mut self.repo_extensions {
            e.installed_version = names.get(&e.pkg).cloned().unwrap_or_default();
        }
        self.installed_version_names = names;
    }

    /// Hybrid Android host reports APK and JS installed versions, JS version names, and JS checksums
    /// together so APK rows and JS rows track their own format accurately.
    pub fn on_hybrid_installed_versions(
        &mut self,
        apk_versions: HashMap<String, i64>,
        js_versions: HashMap<String, i64>,
        js_names: HashMap<String, String>,
        js_checksums: HashMap<String, String>,
    ) {
        let had_updates = !self.extension_updates().is_empty();
        let mut merged = apk_versions.clone();
        for (k, v) in &js_versions {
            merged.entry(k.clone()).or_insert(*v);
        }
        self.installed_apk_versions = apk_versions;
        self.installed_js_versions = js_versions;
        self.installed_version_names = js_names;
        self.installed_checksums = js_checksums;
        self.installed_versions = Some(merged);
        self.sync_installed_flags();
        self.note_banner_appeared(had_updates);
    }

    pub fn sync_installed_flags(&mut self) {
        // The page lists installed extensions from the lists' entries; with no list loaded (no network)
        // each installed one stands in for its own entry, so it can still be opened, set up or removed.
        // A stand-in has no list address and no file to fetch; it goes when its extension does or when
        // the real entry comes.
        let have_sources: HashSet<String> = self.sources.iter().filter(|s| !s.is_local && !s.pkg_name.is_empty()).map(|s| s.pkg_name.clone()).collect();
        self.repo_extensions.retain(|e| !e.stand_in || have_sources.contains(&e.pkg));
        for src in self.sources.iter().filter(|s| !s.is_local && !s.pkg_name.is_empty()) {
            let has_matching_entry = if self.hybrid_extensions {
                let src_is_js = self.installed_js_versions.contains_key(&src.pkg_name);
                let src_is_apk = self.installed_apk_versions.contains_key(&src.pkg_name);
                self.repo_extensions.iter().any(|e| {
                    e.pkg == src.pkg_name
                        && (e.stand_in
                            || (Self::is_js_ext(e) && src_is_js)
                            || (!Self::is_js_ext(e) && src_is_apk)
                            || (!src_is_js && !src_is_apk))
                })
            } else {
                self.repo_extensions.iter().any(|e| e.pkg == src.pkg_name)
            };
            if has_matching_entry {
                continue;
            }
            let apk = if self.hybrid_extensions && self.installed_js_versions.contains_key(&src.pkg_name) {
                format!("{}.js", src.pkg_name)
            } else {
                String::new()
            };
            self.repo_extensions.push(RepoExtension {
                name: src.name.clone(),
                pkg: src.pkg_name.clone(),
                apk,
                lang: src.lang.clone(),
                version: self.installed_version_names.get(&src.pkg_name).cloned().unwrap_or_default(),
                nsfw: i32::from(src.is_nsfw && !self.settings.all_ages_pkgs.contains(&src.pkg_name)),
                installed_code: 1,
                source_ids: vec![src.id],
                kind: src.kind,
                stand_in: true,
                ..Default::default()
            });
        }
        let installed_pkgs: HashSet<&str> = self.sources.iter().map(|s| s.pkg_name.as_str()).collect();
        let installed_sids: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let real = self.installed_versions.as_ref();
        for ext in &mut self.repo_extensions {
            if self.hybrid_extensions {
                let is_js = Self::is_js_ext(ext);
                if is_js {
                    ext.installed_sha256 = self.installed_checksums.get(&ext.pkg).cloned();
                    ext.installed_version = self.installed_version_names.get(&ext.pkg).cloned().unwrap_or_default();
                    ext.installed_code = self.installed_js_versions.get(&ext.pkg).copied().unwrap_or(0);
                } else if ext.stand_in {
                    ext.installed_sha256 = None;
                    ext.installed_version = String::new();
                    ext.installed_code = self
                        .installed_apk_versions
                        .get(&ext.pkg)
                        .or_else(|| self.installed_js_versions.get(&ext.pkg))
                        .copied()
                        .unwrap_or_else(|| if installed_pkgs.contains(ext.pkg.as_str()) { 1 } else { 0 });
                } else {
                    ext.installed_sha256 = None;
                    ext.installed_version = String::new();
                    let sid_match = !ext.source_ids.is_empty() && ext.source_ids.iter().any(|id| installed_sids.contains(id));
                    if let Some(&c) = self.installed_apk_versions.get(&ext.pkg) {
                        ext.installed_code = c;
                    } else if sid_match && !self.installed_js_versions.contains_key(&ext.pkg) && real.is_none() {
                        ext.installed_code = ext.installed_code.max(ext.code.max(1));
                    } else {
                        ext.installed_code = 0;
                    }
                }
                continue;
            }
            ext.installed_sha256 = self.installed_checksums.get(&ext.pkg).cloned();
            ext.installed_version = self.installed_version_names.get(&ext.pkg).cloned().unwrap_or_default();
            let pkg_match = installed_pkgs.contains(ext.pkg.as_str());
            let sid_match = !ext.source_ids.is_empty() && ext.source_ids.iter().any(|id| installed_sids.contains(id));
            if let Some(v) = real {
                // Reality wins: an extension removed or changed outside the app is noticed here.
                if let Some(&c) = v.get(&ext.pkg) {
                    ext.installed_code = c;
                } else if sid_match {
                    ext.installed_code = ext.installed_code.max(ext.code.max(1));
                } else {
                    ext.installed_code = 0;
                }
            } else if (pkg_match || sid_match) && ext.installed_code == 0 {
                ext.installed_code = ext.code.max(1);
            }
        }
        self.remember_list_ratings();
    }

    /// Installed extensions that call themselves 18+ while the extension list rates them for
    /// all ages (MangaDex does): kept in the settings, so they stay shown before the list
    /// is fetched again.
    fn remember_list_ratings(&mut self) {
        let mut all_ages = self.settings.all_ages_pkgs.clone();
        for e in &self.repo_extensions {
            // A stand-in row (no list address, no file) says nothing about the list's verdict.
            if e.stand_in {
                continue;
            }
            let flagged = self.sources.iter().any(|s| s.pkg_name == e.pkg && s.is_nsfw);
            all_ages.retain(|p| *p != e.pkg);
            if flagged && e.nsfw == 0 {
                all_ages.push(e.pkg.clone());
            }
        }
        all_ages.sort();
        if all_ages != self.settings.all_ages_pkgs {
            self.settings.all_ages_pkgs = all_ages;
            self.settings_unsaved = true;
        }
    }

    /// Saves the settings if something the app worked out on its own changed them.
    pub fn save_settings_if_changed(&mut self, db: &MangaDb) {
        if std::mem::take(&mut self.settings_unsaved) {
            let _ = db.save_settings(&self.settings);
        }
    }

    /// Returns how many Library manga need this uninstalled extension (matched by exact 64-bit source_id).
    pub fn needed_manga_count(&self, ext: &RepoExtension) -> usize {
        self.need_index().count(ext)
    }

    /// Installed sources and library manga per source, built once so a whole
    /// extension list can be counted without rescanning the library per row.
    fn need_index(&self) -> NeedIndex {
        let mut per_source: HashMap<i64, usize> = HashMap::new();
        for m in self.library.iter().chain(self.private_library.iter()) {
            *per_source.entry(m.source_id).or_default() += 1;
        }
        NeedIndex { installed: self.sources.iter().map(|s| s.id).collect(), per_source }
    }

    /// All uninstalled extensions from configured repos needed by Library manga, sorted by manga count desc.
    pub fn missing_extensions(&self) -> Vec<(RepoExtension, usize)> {
        let idx = self.need_index();
        let mut out: Vec<(RepoExtension, usize)> = self
            .repo_extensions
            .iter()
            .filter(|e| e.kind == self.kind() && self.is_compatible_ext(e))
            .filter_map(|e| {
                let cnt = idx.count(e);
                (cnt > 0).then(|| (e.clone(), cnt))
            })
            .collect();
        if self.hybrid_extensions {
            // Avoid double-installing both APK and JS for the same package when tapping "Install all";
            // prefer JS since it installs silently in-app without Android's system installer prompt.
            let mut by_pkg: HashMap<String, (RepoExtension, usize)> = HashMap::new();
            for (ext, cnt) in out {
                let replace = match by_pkg.get(&ext.pkg) {
                    None => true,
                    Some((old, _)) => Self::is_js_ext(&ext) && !Self::is_js_ext(old),
                };
                if replace {
                    by_pkg.insert(ext.pkg.clone(), (ext, cnt));
                }
            }
            out = by_pkg.into_values().collect();
        }
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase())));
        out
    }

    /// Distinct library sources on the active side that are neither installed nor available in any
    /// loaded compatible repo list: `(source_id, known_name, library_title_count)` sorted by count
    /// descending, then name.
    pub fn unmatched_library_sources(&self) -> Vec<(i64, String, usize)> {
        let installed: HashSet<i64> = self.sources.iter().map(|s| s.id).collect();
        let kind = self.kind();
        let covered: HashSet<i64> = self
            .repo_extensions
            .iter()
            .filter(|e| e.kind == kind && self.is_compatible_ext(e))
            .flat_map(|e| e.source_ids.iter().copied())
            .collect();
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for m in self.library.iter().chain(self.private_library.iter()) {
            if m.source_id != 0
                && m.source_id != LOCAL_SOURCE_ID
                && m.source_id != crate::model::LOCAL_NOVEL_SOURCE_ID
                && !is_torrentio_source(m.source_id)
                && !installed.contains(&m.source_id)
                && !covered.contains(&m.source_id)
            {
                *counts.entry(m.source_id).or_default() += 1;
            }
        }
        let mut out: Vec<(i64, String, usize)> = counts
            .into_iter()
            .map(|(sid, cnt)| {
                let name = self.backup_source_names.get(&sid).cloned().unwrap_or_default();
                (sid, name, cnt)
            })
            .collect();
        out.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
                .then_with(|| a.0.cmp(&b.0))
        });
        out
    }

    pub fn extension_apk_url(ext: &RepoExtension) -> String {
        if ext.apk.starts_with("http://") || ext.apk.starts_with("https://") {
            ext.apk.clone()
        } else {
            format!("{}/apk/{}", ext.repo_base_url.trim_end_matches('/'), ext.apk)
        }
    }

    pub fn install_all_missing_extensions(&mut self) {
        let missing = self.missing_extensions();
        if missing.is_empty() {
            self.toast(self.tr("All installed"));
            return;
        }
        let n = missing.len();
        for (ext, _) in missing {
            if self.begin_install(&ext) {
                let apk_url = Self::extension_apk_url(&ext);
                self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
            }
        }
        self.toast(self.tr("Installing {n} missing extensions...").replace("{n}", &n.to_string()));
    }

    pub fn filtered_repo_extensions(&self) -> Vec<RepoExtension> {
        self.filtered_repo_extensions_counted().into_iter().map(|(e, _)| e).collect()
    }

    fn ext_view_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.ext_query, &self.ext_lang_filter, &self.settings.source_langs, self.settings.show_nsfw_sources, self.kind(), self.glass_page(), self.big_on()).hash(&mut h);
        self.repo_extensions.len().hash(&mut h);
        for e in &self.repo_extensions {
            (
                e.pkg.as_ptr() as usize,
                e.pkg.len(),
                e.apk.as_ptr() as usize,
                e.apk.len(),
                e.kind,
                e.nsfw,
                e.code,
                e.installed_code,
                e.unpacked_sha256.as_deref().map(|s| (s.as_ptr() as usize, s.len())),
                e.installed_sha256.as_deref().map(|s| (s.as_ptr() as usize, s.len())),
            )
                .hash(&mut h);
        }
        for s in &self.sources {
            s.id.hash(&mut h);
        }
        for m in &self.library {
            m.source_id.hash(&mut h);
        }
        for m in &self.private_library {
            m.source_id.hash(&mut h);
        }
        h.finish()
    }

    pub(crate) fn extensions_view_cached(&self) -> std::sync::Arc<Vec<(RepoExtension, usize)>> {
        let key = self.ext_view_key();
        if let Some((k, list)) = &self.ext_view_cache {
            if *k == key {
                return list.clone();
            }
        }
        std::sync::Arc::new(self.filtered_repo_extensions_counted())
    }

    fn extensions_view_with_key(&mut self, key: u64) -> std::sync::Arc<Vec<(RepoExtension, usize)>> {
        if let Some((k, list)) = &self.ext_view_cache {
            if *k == key {
                return list.clone();
            }
        }
        let list = std::sync::Arc::new(self.filtered_repo_extensions_counted());
        self.ext_view_cache = Some((key, list.clone()));
        list
    }

    /// The extensions list as shown, with each one's "needed for N manga" count,
    /// kept between frames and rebuilt only when what it depends on changes.
    pub fn extensions_view(&mut self) -> std::sync::Arc<Vec<(RepoExtension, usize)>> {
        let key = self.ext_view_key();
        self.extensions_view_with_key(key)
    }

    fn ext_meta_key_from(&self, view_key: u64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        view_key.hash(&mut h);
        (self.width.to_bits(), self.density.to_bits(), self.desktop, self.side_frame().to_bits(), self.repos.len()).hash(&mut h);
        for r in &self.repos {
            r.url.hash(&mut h);
        }
        h.finish()
    }

    fn ext_meta_key(&self) -> u64 {
        self.ext_meta_key_from(self.ext_view_key())
    }

    /// Returns the cached `ExtMetaSnap` if still fresh (zero allocations, O(N_ints) key check).
    pub(crate) fn ext_meta_if_fresh(&self) -> Option<std::sync::Arc<ExtMetaSnap>> {
        let key = self.ext_meta_key();
        self.ext_meta_cache.as_ref().and_then(|(k, snap)| (*k == key).then(|| snap.clone()))
    }

    /// Cached Extensions-screen summary, banners, group counts, and filtered list so scrolling is O(visible rows).
    pub fn ext_meta_cached(&mut self) -> std::sync::Arc<ExtMetaSnap> {
        let view_key = self.ext_view_key();
        let key = self.ext_meta_key_from(view_key);
        if let Some((k, snap)) = &self.ext_meta_cache {
            if *k == key {
                return snap.clone();
            }
        }
        let filtered = self.extensions_view_with_key(view_key);
        let updates = self.extension_updates();
        let missing = self.missing_extensions();
        let top_rows = self.ext_top_rows_with(!updates.is_empty(), !missing.is_empty());
        let group_counts = Self::ext_group_counts(&filtered);
        let list_start = top_rows.last().map_or(0.0, |(y, h, _)| y + h);
        let manage_y = self.ext_manage_row_y_with(filtered.len(), list_start, group_counts);
        let empty_reason = if filtered.is_empty() { self.ext_empty_reason() } else { None };
        let kind = self.kind();
        let kind_count = self.repo_extensions.iter().filter(|e| e.kind == kind).count();
        let installed_count = self.repo_extensions.iter().filter(|e| e.kind == kind && e.installed_code > 0).count();
        let snap = std::sync::Arc::new(ExtMetaSnap {
            filtered,
            updates,
            missing,
            top_rows,
            group_counts,
            empty_reason,
            manage_y,
            list_start,
            kind_count,
            installed_count,
        });
        self.rebuild_cf_repo_index();
        self.ext_meta_cache = Some((key, snap.clone()));
        snap
    }

    pub fn filtered_repo_extensions_counted(&self) -> Vec<(RepoExtension, usize)> {
        let q = self.ext_query.trim().to_ascii_lowercase();
        // The glass page has no chips: it shows what the language choice and the library call for.
        let lang = if self.glass_page() { "LANG" } else { self.ext_lang_filter.as_str() };
        let idx = self.need_index();
        let mut out: Vec<(RepoExtension, usize)> = self
            .repo_extensions
            .iter()
            // Filter to the active Manga or Anime tab (both in normal and big-screen mode).
            .filter(|e| e.kind == self.kind())
            .filter(|e| self.settings.show_nsfw_sources || e.nsfw == 0 || idx.count(e) > 0)
            // A search looks through everything; the chips only narrow the plain list.
            .filter(|e| !q.is_empty() || match lang {
                "NEED" => idx.count(e) > 0,
                "ALL" => true,
                "INST" => e.installed_code > 0,
                // What is installed is always there, whatever its language: the page counts it.
                // A source that covers many languages covers the ticked ones too.
                "LANG" => self.lang_ok(&e.lang) || e.lang.eq_ignore_ascii_case("all") || idx.count(e) > 0 || e.installed_code > 0,
                other => e.lang.eq_ignore_ascii_case(other),
            })
            .filter(|e| {
                q.is_empty()
                    || e.name.to_ascii_lowercase().contains(&q)
                    || e.pkg.to_ascii_lowercase().contains(&q)
                    || e.lang.to_ascii_lowercase().contains(&q)
            })
            .map(|e| (e.clone(), idx.count(e)))
            .collect();
        // Updates first, then extensions your library needs, then installed, then by name.
        let has_update = |e: &RepoExtension| e.has_update();
        out.sort_by(|(a, a_need), (b, b_need)| {
            has_update(b)
                .cmp(&has_update(a))
                .then_with(|| (*b_need > 0).cmp(&(*a_need > 0)))
                .then_with(|| b_need.cmp(a_need))
                .then_with(|| (b.installed_code > 0).cmp(&(a.installed_code > 0)))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if self.glass_page() {
            // Installed, then needed by the library, then the rest (each keeps the order above).
            out.sort_by_key(|(e, n)| Self::ext_group_of(e, *n));
        }
        out
    }

    /// Groups current library manga by source for **Browse → MIGRATE** (1:1 Mihon).
    pub fn migrate_sources(&self) -> Vec<MigrateSourceSummary> {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for m in &self.library {
            *counts.entry(m.source_id).or_insert(0) += 1;
        }
        let mut out: Vec<MigrateSourceSummary> = counts
            .into_iter()
            .map(|(sid, cnt)| {
                let installed = self.has_installed_source(sid);
                MigrateSourceSummary {
                    source_id: sid,
                    name: self.source_display_name(sid),
                    manga_count: cnt,
                    is_installed: installed,
                }
            })
            .collect();
        out.sort_by(|a, b| a.is_installed.cmp(&b.is_installed).then_with(|| b.manga_count.cmp(&a.manga_count)).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// Top of the "Migrate N sources" bar on the Migrate tab.
    pub fn migrate_source_mangas(&self) -> Vec<MangaItem> {
        let mut out: Vec<MangaItem> = self
            .library
            .iter()
            .filter(|m| m.source_id == self.migrate_source_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        out
    }

    /// Opens an installed extension. One with several languages opens the one the language
    /// setting picks, else the first.
    pub(super) fn open_repo_extension(&mut self, ext: &RepoExtension) {
        let mine: Vec<SourceInfo> = self.sources.iter().filter(|s| s.pkg_name == ext.pkg).cloned().collect();
        match self.pick_language_source(&mine) {
            Some(src) => self.open_source(src.clone()),
            // Just installed: the list of installed sites comes a moment after the row turns to
            // Open. It opens the site when it arrives.
            None => self.open_when_listed = Some((ext.pkg.clone(), self.screen.clone(), self.clock_ms)),
        }
    }

    /// The button on an extension's row: install or update it, once.
    pub fn tap_repo_extension(&mut self, ext: RepoExtension) {
        if ext.installed_code > 0 && !ext.has_update() {
            self.open_repo_extension(&ext);
            return;
        }
        if !self.begin_install(&ext) {
            self.toast(self.tr("{name} is still installing").replace("{name}", &ext.name));
            return;
        }
        let text = if ext.installed_code > 0 { self.tr("Updating {name}...") } else { self.tr("Installing {name}...") };
        self.toast(text.replace("{name}", &ext.name));
        let apk_url = Self::extension_apk_url(&ext);
        self.cmds.push(AppCmd::InstallExtension { apk_url, pkg_name: ext.pkg });
    }

    /// The phone finished (or gave up on) installing `pkg`. On success `why` may carry the version
    /// code now in use (the phone reads it back from the file it loaded); the row then reads as
    /// installed at that version. A success note only appears when that version is the one asked for.
    /// Marks an install or update as started; false when one is already running for it.
    pub fn begin_install(&mut self, ext: &RepoExtension) -> bool {
        if !self.ext_installing.insert(ext.pkg.clone()) {
            return false;
        }
        if ext.installed_code > 0 {
            self.ext_updating.insert(ext.pkg.clone());
        }
        true
    }

    pub fn on_extension_installed(&mut self, pkg: &str, ok: bool, why: &str) {
        // Judged when it was asked: by now the app may already know the new file is there.
        let asked = self.ext_installing.remove(pkg);
        let kept_mark = self.ext_updating.remove(pkg);
        let was_installed = if asked { kept_mark } else { self.repo_extensions.iter().any(|e| e.pkg == pkg && e.installed_code > 0) };
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if !ok {
            let verb = if was_installed { "update" } else { "install" };
            self.on_setup_restored_extension_done(pkg, &name, false);
            // The reason only when it tells a person what to do; never a path or a code.
            self.toast(match Self::ext_short_reason(why) {
                Some(r) => format!("Couldn't {verb} {name}: {r}. Nothing changed."),
                None => format!("Couldn't {verb} {name}. Nothing changed."),
            });
            return;
        }
        let in_use: Option<i64> = why.trim().parse().ok();
        let mut stale = false;
        for e in self.repo_extensions.iter_mut().filter(|e| e.pkg == pkg) {
            let now = in_use.unwrap_or(e.code);
            stale |= now < e.code;
            e.installed_code = now;
        }
        let version = self.repo_extensions.iter().find(|e| e.pkg == pkg).map(|e| e.version.clone()).unwrap_or_default();
        self.on_setup_restored_extension_done(pkg, &name, true);
        self.toast(match (stale, was_installed) {
            (true, _) => format!("{name} is still the older version. Nothing changed."),
            (false, true) => format!("{name} updated to v{version}"),
            (false, false) => format!("{name} installed"),
        });
    }

    /// The few reasons worth saying: what a person can act on.
    fn ext_short_reason(why: &str) -> Option<&'static str> {
        let w = why.to_ascii_lowercase();
        let has = |ws: &[&str]| ws.iter().any(|x| w.contains(x));
        if has(&["no room", "enospc", "no space"]) {
            Some("no storage space")
        } else if has(&["unable to resolve", "unknownhost", "timeout", "timed out", "failed to connect", "connection", "network", "couldn't download", "broke off"]) {
            Some("no connection")
        } else if has(&["no iphone version"]) {
            Some("no iPhone version")
        } else if has(&["newer version"]) {
            Some("needs a newer app version")
        } else {
            None
        }
    }

    /// The row's more button asks first: "Remove X?" with Cancel and a red Remove. Nothing is
    /// removed by this call.
    /// Where the three dots of category row `i` are, on the page as it is scrolled now.
    pub fn category_dots(&self, i: usize) -> Rect {
        let d = self.density;
        let row_h = glass_parts::ROW_MIN_ONE_DP * d;
        let sh = if self.modern() { ui_parts::OLD_ROW_SHIFT_DP * d } else { 0.0 };
        let (fx, fw, ry) = self.deep_cell(i, row_h);
        let y = self.subpage_list_top() + ry - self.scroll_y;
        let (cx, cy) = (fx + fw - 28.0 * d - sh, y + row_h * 0.5);
        Rect::new(cx - 11.0 * d, cy - 11.0 * d, 22.0 * d, 22.0 * d)
    }

    /// The three dots of a category row: its menu (Rename, Delete).
    pub fn open_category_menu(&mut self, id: i64, dots: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Category(id), from: dots, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// A line of a category's menu was tapped.
    pub(crate) fn category_menu_act(&mut self, id: i64, act: CoverAct) {
        let Some(cat) = self.categories.iter().find(|c| c.id == id).cloned() else { return };
        match act {
            CoverAct::RenameCategory => {
                self.renaming_category = Some(id);
                self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_RENAME_CATEGORY, title: self.tr("Rename category").into(), hint: self.tr("Category name").into(), initial: cat.name });
            }
            CoverAct::DeleteCategory => {
                self.history_dialog = Some(ui_history::HistoryDialog { count: 0, title: format!("Delete \"{}\"?", cat.name), text: String::new(), go: self.tr("Delete").into(), ext_pkg: None, library_id: None, category_id: Some(id), confirm: None });
            }
            _ => {}
        }
    }

    /// The red Delete of that question: the category goes, its titles stay in the library.
    pub fn delete_category_now(&mut self, id: i64, db: &MangaDb) {
        let name = self.categories.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
        let _ = db.delete_category(id);
        self.categories = db.list_categories().unwrap_or_default();
        if self.active_category == Some(id) {
            self.active_category = None;
        }
        self.toast(self.tr("Deleted category \"{name}\"").replace("{name}", &name));
        self.maybe_auto_sync(db);
    }

    pub fn ask_remove_extension(&mut self, ext: &RepoExtension) {
        self.history_dialog = Some(ui_history::HistoryDialog {
            count: 0,
            title: self.tr("Remove {name}?").replace("{name}", &ext.name),
            text: String::new(),
            go: self.tr("Remove").into(),
            ext_pkg: Some(ext.pkg.clone()),
            library_id: None,
            category_id: None,
            confirm: None,
        });
    }

    /// The red Remove of that question: takes the extension off.
    pub fn confirm_remove_extension(&mut self, pkg: &str) {
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if self.ext_removing.contains(pkg) || self.ext_installing.contains(pkg) {
            self.toast(self.tr("{name} is busy, try again in a moment").replace("{name}", &name));
            return;
        }
        self.ext_removing.insert(pkg.to_string());
        self.toast(self.tr("Removing {name}...").replace("{name}", &name));
        self.cmds.push(AppCmd::RemoveExtension { pkg_name: pkg.to_string() });
    }

    /// The row's more button: opens the menu (Open when an update waits, and Remove) from it.
    pub fn open_extension_menu(&mut self, ext: RepoExtension, from: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Extension(ext), from, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// Which of an extension's language sources Open shows. The languages the person chose, in
    /// the order they chose them; with All chosen, the extension's own all-languages list when it
    /// has one, then the device language, then English, then the first. The phone lists sources
    /// sorted by code, so "first" alone used to open Afrikaans, which is often empty.
    fn pick_language_source(&self, mine: &[SourceInfo]) -> Option<SourceInfo> {
        let by = |code: &str| mine.iter().find(|s| s.lang.eq_ignore_ascii_case(code));
        let chosen = &self.settings.source_langs;
        let picked = if chosen.is_empty() {
            by("all").or_else(|| by(&self.system_lang)).or_else(|| by("en"))
        } else {
            chosen.iter().find_map(|l| by(l))
        };
        picked.or_else(|| by("all")).or_else(|| by("en")).or_else(|| mine.first()).cloned()
    }

    /// Opens an installed extension's site (the row's Open).
    pub fn tap_open_extension(&mut self, ext: RepoExtension) {
        let mine: Vec<SourceInfo> = self.sources.iter().filter(|s| s.pkg_name == ext.pkg).cloned().collect();
        match self.pick_language_source(&mine) {
            Some(src) => self.open_source(src.clone()),
            None => self.toast(self.tr("{name} has no site to open").replace("{name}", &ext.name)),
        }
    }

    /// The configurable source behind an installed extension, if any.
    pub fn extension_settings_source(&self, ext: &RepoExtension) -> Option<SourceInfo> {
        let mine: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| s.configurable && ((!ext.pkg.is_empty() && s.pkg_name == ext.pkg) || ext.source_ids.contains(&s.id)))
            .cloned()
            .collect();
        self.pick_language_source(&mine)
    }

    /// Opens an installed extension's settings page from its three-dot menu.
    pub fn tap_extension_settings(&mut self, ext: &RepoExtension) {
        if let Some(src) = self.extension_settings_source(ext) {
            self.cmds.push(AppCmd::OpenSourceSettings { source_id: src.id });
        }
    }

    /// The phone finished (or gave up on) removing `pkg`.
    pub fn on_extension_removed(&mut self, pkg: &str, ok: bool, why: &str) {
        self.ext_removing.remove(pkg);
        let name = self.repo_extensions.iter().find(|e| e.pkg == pkg).map_or_else(|| pkg.rsplit('.').next().unwrap_or(pkg).to_string(), |e| e.name.clone());
        if !ok {
            self.toast(if why.contains("through Android") {
                format!("{name} came from Android. Remove it in Android's app settings.")
            } else {
                format!("Couldn't remove {name}. Nothing changed.")
            });
            return;
        }
        for e in self.repo_extensions.iter_mut().filter(|e| e.pkg == pkg) {
            e.installed_code = 0;
            e.installed_sha256 = None;
        }
        self.installed_checksums.remove(pkg);
        self.sources.retain(|s| s.pkg_name != pkg);
        self.toast(self.tr("{name} removed").replace("{name}", &name));
    }

    /// What the list's card says when its fetch failed and nothing of it is known: the words, else `None`
    /// (still loading, or loaded).
    pub fn repo_load_failure(&self, repo: &ExtensionRepo) -> Option<String> {
        if self.repo_extension_count(repo) > 0 || self.repo_is_incompatible(repo) {
            return None;
        }
        self.repo_failed.get(&ui_setup::norm_repo_url(&repo.url)).map(|why| format!("Couldn't load this list ({why}). Tap Refresh to try again"))
    }

    /// Marks `url` as incompatible on this platform so the Extension repositories page shows it as
    /// disabled/not compatible instead of popping an error toast or spinning forever.
    pub fn on_repo_incompatible(&mut self, url: &str, db: Option<&MangaDb>) {
        let norm = ui_setup::norm_repo_url(url);
        if let Some(d) = db {
            let _ = d.save_repo_list(url, &[], -1);
        }
        self.clear_repo_busy(&norm);
        self.repo_fetched_at.insert(url.to_string(), -1);
        self.repo_failed.remove(&norm);
        self.repo_extensions.retain(|e| !e.belongs_to_repo(url));
        let incompatible_status = ListStatus::Failed(self.tr("Not available on this device").into());
        if let Some(entry) = self.setup_resumed.iter_mut().find(|(u, s)| *s == ListStatus::Loading && ui_setup::norm_repo_url(u) == norm) {
            entry.1 = incompatible_status.clone();
        }
        if let Some(entry) = self.setup_lists.iter_mut().find(|(_, u, s)| *s == ListStatus::Loading && ui_setup::norm_repo_url(u) == norm) {
            entry.2 = incompatible_status;
        }
        self.repo_incompatible.insert(norm.clone());
        self.clear_failed_deeplink_pending(&norm);
        self.maybe_report_pending_sources_done();
        self.needs_redraw = true;
    }

    pub fn repo_is_incompatible(&self, repo: &ExtensionRepo) -> bool {
        self.repo_extension_count(repo) == 0
            && self.repo_incompatible.contains(&ui_setup::norm_repo_url(&repo.url))
    }

    pub fn repo_extension_count_for_url(&self, url: &str) -> usize {
        self.repo_extensions.iter().filter(|e| e.belongs_to_repo(url)).count()
    }

    pub fn repo_extension_count(&self, repo: &ExtensionRepo) -> usize {
        self.repo_extension_count_for_url(&repo.url)
    }

    /// Modern's repositories page: the board's rows, sections and grey buttons (Classic keeps
    /// its cards).
    pub fn repos_glass(&self) -> bool {
        self.modern()
    }

    /// Where the repositories page's content starts: under the header, less the scroll.
    fn repos_top(&self) -> f32 {
        self.header_bottom() - self.scroll_y
    }

    /// Adding a list is handled by the `+` button in the header; no inline field row on the page.
    pub fn repo_paste_rect(&self) -> Option<Rect> {
        None
    }

    /// A one-tap list suggestion on platforms supporting converted JS extensions.
    pub fn official_repo_rect(&self) -> Option<Rect> {
        if cfg!(feature = "appstore") || !self.supports_js_extensions() || !self.repos.is_empty() {
            return None;
        }
        let r = if self.repos_glass() { self.repo_list_rect() } else { self.repo_card_rect(0) };
        Some(Rect::new(r.x, r.y, r.w, 56.0 * self.density))
    }

    /// Top of the label above the glass page's card of lists.
    pub fn repo_label_y(&self) -> f32 {
        self.repos_top() + glass_parts::PAGE_TOP_DP * self.density
    }

    /// The glass page's card holding the rows (with no list, the one sentence's height).
    pub fn repo_list_rect(&self) -> Rect {
        let d = self.density;
        let top = if self.repos.is_empty() {
            self.repos_top() + glass_parts::PAGE_TOP_DP * d
        } else {
            self.repo_label_y() + REPO_LABEL_H * d
        };
        let h = if self.repos.is_empty() { 56.0 * d } else { self.repo_rows_total_h() * self.density };
        Rect::new(self.content_left() + 16.0 * d, top, self.content_width() - 32.0 * d, h)
    }

    /// The height of the glass page's rows together, in dp (0 with no list).
    pub fn repo_rows_total_h(&self) -> f32 {
        self.repos.len() as f32 * REPO_ROW_H
    }

    /// How far the page's content reaches below the header when unscrolled (pixels).
    pub fn repos_content_h(&self) -> f32 {
        let d = self.density;
        if self.repos_glass() {
            let l = self.repo_list_rect();
            return l.y + l.h + self.scroll_y - self.header_bottom() + 16.0 * d;
        }
        8.0 * d + self.repos.len() as f32 * (REPO_CARD_H + 8.0) * d + 16.0 * d
    }

    /// One repo's card on the Extension repositories page (Modern: its row in the one card).
    pub fn repo_card_rect(&self, i: usize) -> Rect {
        let d = self.density;
        if self.repos_glass() {
            let l = self.repo_list_rect();
            return Rect::new(l.x, l.y + i as f32 * REPO_ROW_H * d, l.w, REPO_ROW_H * d);
        }
        // Name, address and the status line each have their own line; the two buttons sit
        // on a row of their own under them.
        let h = REPO_CARD_H * d;
        let top = self.header_bottom() + 8.0 * d + i as f32 * (h + 8.0 * d) - self.scroll_y;
        Rect::new(self.content_left() + 16.0 * d, top, self.content_width() - 32.0 * d, h)
    }

    pub fn repo_remove_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let c = self.repo_card_rect(i);
        if self.repos_glass() {
            return Rect::new(c.x + c.w - (REPO_BUTTON_RIGHT_DP + 88.0) * d, c.y + c.h - (REPO_BUTTON_INSET_DP + REPO_BUTTON_H) * d, 88.0 * d, REPO_BUTTON_H * d);
        }
        Rect::new(c.x + c.w - 100.0 * d, c.y + c.h - (8.0 + ui_parts::BUTTON_H_DP) * d, 92.0 * d, ui_parts::BUTTON_H_DP * d)
    }

    pub fn repo_refresh_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let r = self.repo_remove_rect(i);
        if self.repos_glass() {
            return Rect::new(r.x - 96.0 * d, r.y, 88.0 * d, r.h);
        }
        Rect::new(r.x - 96.0 * d, r.y, 92.0 * d, r.h)
    }

    pub fn repo_edit_rect(&self, i: usize) -> Rect {
        let d = self.density;
        let r = self.repo_refresh_rect(i);
        Rect::new(r.x - (76.0 + 8.0) * d, r.y, 76.0 * d, r.h)
    }

    /// True while a repo's Remove button is waiting for its second tap.
    pub fn repo_remove_pending(&self, repo_id: i64) -> bool {
        self.repo_remove_armed.is_some_and(|(id, until)| id == repo_id && self.clock_ms <= until)
    }

    pub(super) fn handle_repos_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if !cfg!(feature = "appstore") && self.official_repo_rect().is_some_and(|r| r.contains(x, y)) {
            self.on_prompt_result(PROMPT_ADD_REPO, ui_setup::OFFICIAL_LIST.into(), db);
            if self.settings.show_nsfw_sources {
                let adult = ui_setup::norm_repo_url(ui_setup::OFFICIAL_ADULT_LIST);
                if !self.repos.iter().any(|r| ui_setup::norm_repo_url(&r.url) == adult) {
                    let _ = db.add_repo(ui_setup::OFFICIAL_ADULT_LIST, "Official Holo JS (18+)");
                    self.repos = db.list_repos().unwrap_or_default();
                    self.request_repo_list(ui_setup::OFFICIAL_ADULT_LIST.into());
                    self.maybe_auto_sync(db);
                }
            }
            return;
        }
        for i in 0..self.repos.len() {
            let repo = self.repos[i].clone();
            if self.repo_edit_rect(i).contains(x, y) {
                self.repo_remove_armed = None;
                self.editing_repo = Some(repo.id);
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_EDIT_REPO,
                    title: self.tr("Edit Extension Repo").into(),
                    hint: "https://.../index.pb or index.min.json".into(),
                    initial: repo.url.clone(),
                });
                return;
            }
            if self.repo_remove_rect(i).contains(x, y) {
                let name = repo_label(&repo.url);
                if self.repo_remove_pending(repo.id) {
                    self.repo_remove_armed = None;
                    let _ = db.remove_repo(repo.id);
                    self.repos = db.list_repos().unwrap_or_default();
                    self.repo_extensions.clear();
                    for r in self.repos.clone() {
                        self.request_repo_list(r.url);
                    }
                    self.toast(self.tr("Removed {name}").replace("{name}", &name));
                    self.maybe_auto_sync(db);
                } else {
                    self.repo_remove_armed = Some((repo.id, self.clock_ms + 4_000));
                    self.toast(crate::i18n::interpolate(self.tr("{action} again to remove {name}"), &[("action", self.click_word()), ("name", &name)]));
                }
                return;
            }
            if self.repo_refresh_rect(i).contains(x, y) {
                if self.repo_is_incompatible(&repo) {
                    return;
                }
                self.repo_failed.remove(&ui_setup::norm_repo_url(&repo.url));
                self.request_repo_list(repo.url.clone());
                self.toast(self.tr("Refreshing {name}...").replace("{name}", &repo_label(&repo.url)));
                return;
            }
        }
    }
}
