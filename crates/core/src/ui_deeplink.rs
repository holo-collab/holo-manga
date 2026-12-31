//! `AppState` handlers for website deep links (`holomanga://add-repo`, `holomanga://add-extension`,
//! and `tachiyomi://` / `aniyomi://` on Android sideload builds). Always shows a one-tap
//! confirmation dialog before saving a repository or installing an extension.

use super::*;
use crate::deeplink::{DeepLink, PendingDeepLinkInstall, parse_deep_link};

impl AppState {
    /// Handles an incoming custom-scheme deep link by showing a one-tap confirmation dialog
    /// (or refreshing/reporting if already added/installed). Returns true when handled.
    pub fn on_deep_link(&mut self, raw: &str, allow_mihon: bool, db: &MangaDb) -> bool {
        let Some(link) = parse_deep_link(raw, allow_mihon) else {
            return false;
        };
        if matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
            self.handle_back(db);
        }
        match link {
            DeepLink::AddRepo { repo_url, name } => {
                let norm = ui_setup::norm_repo_url(&repo_url);
                if let Some(existing) = self.repos.iter().find(|r| ui_setup::norm_repo_url(&r.url) == norm).cloned() {
                    self.repo_failed.remove(&norm);
                    self.repo_incompatible.remove(&norm);
                    self.request_repo_list(existing.url);
                    if !matches!(self.screen, Screen::Setup(_)) {
                        self.open_extension_repos();
                    }
                    self.toast(self.tr("Repository already added — refreshing..."));
                    self.needs_redraw = true;
                    return true;
                }
                let label = name
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| repo_label(&repo_url));
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title: self.tr("Add extension repository?").into(),
                    text: format!("{label} \u{b7} {repo_url}"),
                    go: self.tr("Add").into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(ui_history::Confirm::AddDeepLinkRepo { repo_url, name }),
                });
            }
            DeepLink::AddExtension { repo_url, pkg, name } => {
                let display = name
                    .filter(|s| !s.is_empty())
                    .or_else(|| self.repo_extensions.iter().find(|e| e.pkg == pkg).map(|e| e.name.clone()))
                    .unwrap_or_else(|| pkg.rsplit('.').next().unwrap_or(&pkg).to_string());
                let repo_match_ext = self.repo_extensions.iter().find(|e| e.pkg == pkg);
                let already_up_to_date = match repo_match_ext {
                    Some(e) => e.installed_code > 0 && !e.has_update(),
                    None => self.sources.iter().any(|s| !s.pkg_name.is_empty() && s.pkg_name == pkg),
                };
                if already_up_to_date {
                    self.toast(format!("{display} is already installed"));
                    self.needs_redraw = true;
                    return true;
                }
                let text = match &repo_url {
                    Some(u) if !self.repos.iter().any(|r| ui_setup::norm_repo_url(&r.url) == ui_setup::norm_repo_url(u)) => {
                        format!("Adds repository {} and installs {pkg}.", repo_label(u))
                    }
                    _ => pkg.clone(),
                };
                self.history_dialog = Some(ui_history::HistoryDialog {
                    count: 0,
                    title: format!("Install {display}?"),
                    text,
                    go: self.tr("Install").into(),
                    ext_pkg: None,
                    library_id: None,
                    category_id: None,
                    confirm: Some(ui_history::Confirm::InstallDeepLinkExtension { repo_url, pkg, display }),
                });
            }
        }
        self.needs_redraw = true;
        true
    }

    pub(crate) fn run_confirm_add_deeplink_repo(&mut self, repo_url: String, name: Option<String>, db: &MangaDb) {
        let label = name
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| repo_label(&repo_url));
        let norm = ui_setup::norm_repo_url(&repo_url);
        let _ = db.add_repo(&repo_url, &label);
        self.repos = db.list_repos().unwrap_or_default();
        self.repo_failed.remove(&norm);
        self.repo_incompatible.remove(&norm);
        self.request_repo_list(repo_url);
        self.maybe_auto_sync(db);
        if !matches!(self.screen, Screen::Setup(_)) {
            self.open_extension_repos();
        }
        self.toast(self.tr("Repo added — fetching index..."));
        self.needs_redraw = true;
    }

    pub(crate) fn run_confirm_install_deeplink_extension(
        &mut self,
        repo_url: Option<String>,
        pkg: String,
        display: String,
        db: &MangaDb,
    ) {
        let repo_norm = repo_url.as_deref().map(ui_setup::norm_repo_url);
        if let Some(ref url) = repo_url {
            let norm = ui_setup::norm_repo_url(url);
            if !self.repos.iter().any(|r| ui_setup::norm_repo_url(&r.url) == norm) {
                let _ = db.add_repo(url, &repo_label(url));
                self.repos = db.list_repos().unwrap_or_default();
                self.maybe_auto_sync(db);
            }
            self.repo_failed.remove(&norm);
            self.repo_incompatible.remove(&norm);
        }
        self.pending_deeplink_installs.retain(|p| p.pkg != pkg);
        self.pending_deeplink_installs.push(PendingDeepLinkInstall {
            repo_norm,
            pkg: pkg.clone(),
            display: display.clone(),
        });
        if !matches!(self.screen, Screen::Setup(_)) {
            self.enter_main_tab(MainTab::Browse, db, ui_tabs::TabEntry::Fresh, None);
            self.open_extensions_tab();
        }
        self.try_install_deeplink_pending(None);
        if self.pending_deeplink_installs.iter().any(|p| p.pkg == pkg) {
            if let Some(url) = repo_url {
                self.request_repo_list(url);
                self.toast(format!("Fetching repository to install {display}..."));
            } else if !self.repos.is_empty() {
                self.refresh_repo_lists(Self::repo_now(), true);
                self.toast(format!("Searching repositories for {display}..."));
            } else {
                self.pending_deeplink_installs.retain(|p| p.pkg != pkg);
                self.toast(self.tr("No extension repository added yet"));
            }
        }
        self.needs_redraw = true;
    }

    /// Tries to satisfy any confirmed deep-link extension installs from loaded repository indexes.
    pub fn try_install_deeplink_pending(&mut self, finished_repo_norm: Option<&str>) {
        if self.pending_deeplink_installs.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_deeplink_installs);
        let mut keep = Vec::new();
        for p in pending {
            let best: Option<RepoExtension> = self
                .repo_extensions
                .iter()
                .filter(|e| e.pkg == p.pkg && self.is_compatible_ext(e))
                .max_by_key(|e| {
                    let repo_hit = p.repo_norm.as_deref().is_some_and(|rn| ui_setup::norm_repo_url(&e.repo_url) == rn);
                    let prefer_js = self.converted_extensions && Self::is_js_ext(e);
                    (repo_hit as u8, prefer_js as u8, e.code)
                })
                .cloned();
            if let Some(ext) = best {
                if ext.installed_code > 0 && !ext.has_update() {
                    self.toast(format!("{} is already installed", ext.name));
                } else if self.begin_install(&ext) {
                    let apk_url = Self::extension_apk_url(&ext);
                    self.cmds.push(AppCmd::InstallExtension {
                        apk_url,
                        pkg_name: ext.pkg.clone(),
                    });
                    self.toast(format!("Installing {}...", ext.name));
                }
                self.needs_redraw = true;
                continue;
            }
            let repo_finished = match (finished_repo_norm, p.repo_norm.as_deref()) {
                (Some(done), Some(want)) => done == want,
                (Some(_), None) => !self.any_repo_loading(),
                (None, _) => false,
            };
            if repo_finished {
                let has_incompatible = self.repo_extensions.iter().any(|e| e.pkg == p.pkg && !self.is_compatible_ext(e));
                if has_incompatible {
                    self.toast(self.tr("This extension isn't compatible with this device"));
                } else {
                    self.toast(format!("Couldn't find {} in that repository", p.display));
                }
                self.needs_redraw = true;
            } else {
                keep.push(p);
            }
        }
        self.pending_deeplink_installs = keep;
    }

    /// Drops pending deep-link installs targeting a repository that failed or is incompatible.
    pub(crate) fn clear_failed_deeplink_pending(&mut self, failed_repo_norm: &str) {
        if self.pending_deeplink_installs.is_empty() {
            return;
        }
        let no_busy = !self.any_repo_loading();
        self.pending_deeplink_installs.retain(|p| match p.repo_norm.as_deref() {
            Some(want) => want != failed_repo_norm,
            None => !no_busy,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_add_repo_saves_and_fetches() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        let url = "https://example.com/repo/index.json";
        assert!(st.on_deep_link(&format!("holomanga://add-repo?url={url}&name=Demo"), false, &db));
        assert!(st.repos.is_empty(), "must wait for confirmation");
        let dlg = st.history_dialog.clone().expect("confirmation dialog shown");
        assert_eq!(dlg.go, "Add");
        st.run_confirmed(dlg.confirm.unwrap(), &db);
        assert_eq!(st.repos.len(), 1);
        assert_eq!(st.repos[0].url, url);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == url)));
    }

    #[test]
    fn confirm_add_extension_fetches_repo_then_installs() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.converted_extensions = true;
        let repo = "https://example.com/repo/index.json";
        assert!(st.on_deep_link(&format!("holomanga://add-extension?repo={repo}&pkg=demo.src&name=Demo+Src"), false, &db));
        let dlg = st.history_dialog.clone().expect("confirmation dialog shown");
        assert_eq!(dlg.title, "Install Demo Src?");
        assert_eq!(dlg.go, "Install");
        st.run_confirmed(dlg.confirm.unwrap(), &db);
        assert!(st.repos.iter().any(|r| r.url == repo));
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == repo)));
        assert_eq!(st.pending_deeplink_installs.len(), 1);

        let ext = RepoExtension {
            name: "Demo Src".into(),
            pkg: "demo.src".into(),
            apk: "demo.src.js.gz".into(),
            lang: "en".into(),
            version: "1.0.1".into(),
            code: 1,
            nsfw: 0,
            cloudflare: false,
            repo_base_url: repo.into(),
            repo_url: repo.into(),
            installed_code: 0,
            installed_version: String::new(),
            unpacked_sha256: None,
            installed_sha256: None,
            kind: 0,
            source_ids: vec![42],
            stand_in: false,
        };
        st.on_repo_list_loaded(repo, vec![ext], &db, 1000);
        assert!(st.pending_deeplink_installs.is_empty());
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { pkg_name, .. } if pkg_name == "demo.src")));
    }

    #[test]
    fn missing_extension_reports_error_and_clears_pending() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        let repo = "https://example.com/repo/index.json";
        st.on_deep_link(&format!("holomanga://add-extension?repo={repo}&pkg=missing.src"), false, &db);
        let confirm = st.history_dialog.take().unwrap().confirm.unwrap();
        st.run_confirmed(confirm, &db);
        st.on_repo_list_loaded(repo, vec![], &db, 1000);
        assert!(st.pending_deeplink_installs.is_empty());
        assert!(st.toast_msg.contains("Couldn't find"));
    }

    #[test]
    fn existing_repo_refreshes_without_duplicating() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        let repo = "https://example.com/repo/index.json";
        db.add_repo(repo, "Demo").unwrap();
        st.repos = db.list_repos().unwrap();
        assert!(st.on_deep_link(&format!("holomanga://add-repo?url={repo}"), false, &db));
        assert!(st.history_dialog.is_none());
        assert_eq!(st.repos.len(), 1);
        assert!(st.toast_msg.contains("already added"));
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == repo)));
    }
}
