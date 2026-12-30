//! Android in-process JavaScript extension host (`holo-js-host` + QuickJS) running alongside
//! Android's native `.apk` ExtensionHost so users can install and use both APK and JS extensions.

use holo_ext_js::anime;
use holo_ext_js::engine::{Engine, Options};
use holo_ext_js::episodes;
use holo_ext_js::index;
use holo_ext_js::jar::{Cookie, Jar, RoutedNet, host_of};
use holo_ext_js::net::{Net, Web};
use holo_ext_js::stream::{Client, JarClient};
use holo_js_host::{HostConfig, HostCore, HostMsg, HostPaths, HostSender, PoolSizes};
use manga_core::model::LOCAL_SOURCE_ID;
use manga_core::ui::{AppCmd, OFFICIAL_ADULT_LIST, OFFICIAL_LIST};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How an `AppCmd` should be routed between the JS host and Android's Kotlin APK host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdRoute {
    /// Fully handled by the JS host; do not forward to Kotlin.
    Consumed,
    /// Dispatched to the JS host AND should also be forwarded to Kotlin.
    Both,
    /// Not handled by the JS host; forward to Kotlin as usual.
    PassThrough,
}

pub struct AndroidJsHost {
    core: HostCore,
    data_dir: PathBuf,
}

impl AndroidJsHost {
    pub fn start(data: &Path, native: Option<Arc<dyn Net>>, send: HostSender) -> Self {
        let _ = std::fs::create_dir_all(data);
        let jar = Arc::new(Jar::new(Some(data.join("site-cookies.json"))));
        let widened = jar.widen_bare_domains();
        if widened > 0 {
            log::info!("android-js: widened {widened} site cookies");
        }
        let prefer_native = native.is_some();
        let route = Arc::new(RoutedNet {
            web: Arc::new(Web::default()),
            native,
            jar: jar.clone(),
            prefer_native,
        });
        let net: Arc<dyn Net> = route.clone();
        let qjs = Arc::new(holo_ext_js::js::quickjs::QuickJsEngine);
        let opts = Options {
            idle_limit: Duration::from_secs(5 * 60),
            max_running: Some(4),
            ..Options::default()
        };
        let engine = Engine::new(data.join("js-extensions"), net, opts)
            .with_js(qjs.clone())
            .with_js_module(qjs);
        let video: Arc<dyn Client> = if let Some(native_net) = route.native.clone() {
            Arc::new(holo_ext_js::stream::Downloads {
                route: route.clone(),
                web: Arc::new(holo_ext_js::stream::RustClient(holo_js_host::video_agent())),
                native: Some(Arc::new(holo_ext_js::stream::NetClient {
                    net: native_net,
                    max_bytes: 32 << 20,
                }) as Arc<dyn Client>),
            })
        } else {
            Arc::new(JarClient {
                agent: holo_js_host::video_agent(),
                jar: jar.clone(),
            })
        };
        let cache_root = data
            .parent()
            .map(|p| p.join("cache"))
            .filter(|p| p.is_dir() || std::fs::create_dir_all(p).is_ok())
            .unwrap_or_else(|| data.to_path_buf());
        let cfg = HostConfig {
            paths: HostPaths {
                downloads: data.join("downloads"),
                pages: cache_root.join("pages"),
                covers: cache_root.join("covers"),
                persistent_covers: Some(data.join("covers")),
            },
            pools: PoolSizes { lists: 4, search: 6, images: 4, downloads: 2 },
            // Match Kotlin APK covers (192x192) so mixed APK + JS lists never thrash SlotPool.
            cover_px: 192,
            install_err_msg: "this extension has no JS version",
            toast_empty_settings: true,
            setting_err_prefix: "Couldn't change the setting: ",
            keep_stream_parts: false,
        };
        let core = HostCore::new(engine, jar, Some(route as Arc<dyn Net>), video, cfg, send);
        Self { core, data_dir: data.to_path_buf() }
    }

    pub fn set_device_name(&self, name: String) {
        self.core.shared.set_lan_cache_context(self.data_dir.clone(), name);
    }

    pub fn lan_cache(&self) -> Arc<holo_sync_client::LanCacheService> {
        self.core.shared.lan_cache.clone()
    }

    pub fn cloud_cache(&self) -> Arc<holo_sync_client::CloudCacheService> {
        self.core.shared.cloud_cache.clone()
    }

    pub fn load_installed(&self) {
        let _ = self.core.handle_common(AppCmd::ReloadExtensions);
    }

    pub fn is_js_url(url: &str) -> bool {
        let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
        path.ends_with(".js") || path.ends_with(".js.gz")
    }

    pub fn is_official_js_repo(url: &str) -> bool {
        let norm = url.trim().trim_end_matches('/');
        let lower = norm.to_ascii_lowercase();
        norm == OFFICIAL_LIST.trim_end_matches('/')
            || norm == OFFICIAL_ADULT_LIST.trim_end_matches('/')
            || lower.ends_with("/plugins.min.json")
            || lower.ends_with("/plugins.json")
    }

    /// Fetches a JS extension repository index, supporting both direct `.json` URLs and folder URLs
    /// (appending `/index.json` when needed) while reporting results under the original `repo_url`.
    pub fn fetch_repo(&self, repo_url: String) {
        let s = self.core.shared.clone();
        self.core.lists.run(move || {
            let trimmed = repo_url.trim().trim_end_matches('/');
            if trimmed.ends_with(".json") {
                s.repo(&repo_url);
                return;
            }
            let json_url = format!("{trimmed}/index.json");
            match index::fetch(&json_url) {
                Ok(Some(entries)) => {
                    let had_entries = !entries.is_empty();
                    let supported: Vec<index::Entry> = entries
                        .into_iter()
                        .filter(|e| s.engine.supports_build(&e.build))
                        .collect();
                    if had_entries && supported.is_empty() {
                        s.send(HostMsg::Repo(repo_url, Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                        return;
                    }
                    s.engine.remember(&repo_url, &supported);
                    let installed: HashMap<String, i64> = s.engine.installed().into_iter().map(|d| (d.pkg, d.code)).collect();
                    let base = index::base_of(&json_url);
                    let list = supported
                        .iter()
                        .map(|e| holo_js_host::convert::index_entry_extension(e, &repo_url, &base, installed.get(&e.pkg).copied().unwrap_or(0)))
                        .collect();
                    s.send(HostMsg::Repo(repo_url, Ok(list)));
                }
                Ok(None) => {
                    s.send(HostMsg::Repo(repo_url, Err(manga_core::ui::REPO_INCOMPATIBLE_MARKER.to_string())));
                }
                Err(e) => {
                    s.send(HostMsg::Repo(repo_url, Err(e)));
                }
            }
        });
    }

    /// Stores cookies & User-Agent captured from Android's `WebView` into the JS cookie jar so
    /// Cloudflare-protected JS extensions reuse the cleared session immediately.
    pub fn import_webview_cookies(&self, url: &str, final_url: &str, raw_cookie_header: &str, ua: &str) {
        let target = if !final_url.trim().is_empty() { final_url } else { url };
        let Some(host) = host_of(target).or_else(|| host_of(url)) else {
            return;
        };
        let domain = format!(".{host}");
        let mut cookies = Vec::new();
        for pair in raw_cookie_header.split(';') {
            let trimmed = pair.trim();
            let Some((name, value)) = trimmed.split_once('=') else { continue };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            cookies.push(Cookie {
                domain: domain.clone(),
                path: "/".into(),
                name: name.to_string(),
                value: value.trim().to_string(),
                secure: target.starts_with("https://"),
                expires_ms: 0,
            });
        }
        if cookies.is_empty() && ua.trim().is_empty() {
            return;
        }
        self.core.shared.jar.replace_for_site(url, ua, cookies.clone());
        if !final_url.is_empty() && host_of(final_url) != host_of(url) {
            self.core.shared.jar.replace_for_site(final_url, ua, cookies);
        }
    }

    /// Merges cookies + User-Agent from the JS jar into playback headers for JS anime streams.
    pub fn apply_cookies(&self, url: &str, headers: &mut Vec<(String, String)>, now_ms: i64) {
        self.core.shared.jar.apply(url, headers, now_ms);
    }

    /// Fetches a JS page image to a temporary file so Android's existing crop/MediaStore saver can
    /// save it identically to APK extension pages.
    pub fn fetch_page_to_temp(
        &self,
        source_id: i64,
        page_index: i32,
        page_url: String,
        image_url: String,
        on_done: impl FnOnce(Result<PathBuf, String>) + Send + 'static,
    ) {
        let s = self.core.shared.clone();
        let tmp_dir = self.data_dir.join("js-pages");
        self.core.images.run(move || {
            let res = s
                .fetch_page_bytes(source_id, page_index, page_url, image_url, |p| {
                    std::fs::read(p).map_err(|e| e.to_string())
                })
                .and_then(|bytes| {
                    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let path = tmp_dir.join(format!("save_{stamp}.img"));
                    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                    Ok(path)
                });
            on_done(res);
        });
    }

    fn download_episode(&self, source_id: i64, manga_id: i64, chapter_id: i64, episode_url: String, quality: String) {
        let s = self.core.shared.clone();
        s.cancelled.lock().unwrap().remove(&chapter_id);
        self.core.downloads.run(move || {
            let res = s.download_episode_with_hls(
                source_id,
                manga_id,
                chapter_id,
                &episode_url,
                &quality,
                |ch, part, done, progress, cancelled| {
                    let video_name = episodes::download_hls(s.video.as_ref(), ch, &quality, part, progress, cancelled)?;
                    episodes::finish(s.video.as_ref(), ch, part, video_name)?;
                    let _ = std::fs::remove_dir_all(done);
                    std::fs::rename(part, done).map_err(|e| e.to_string())?;
                    Ok(Some(done.to_path_buf()))
                },
            );
            s.cancelled.lock().unwrap().remove(&chapter_id);
            let (dir, err) = match res {
                Ok(Some(d)) => (d.display().to_string(), None),
                Ok(None) => (String::new(), Some("No downloadable video for this episode".into())),
                Err(e) => (String::new(), Some(e)),
            };
            s.send(HostMsg::DownloadDone { chapter_id, dir, err });
        });
    }

    /// Routes an `AppCmd` to the JS host when appropriate.
    pub fn route_cmd(
        &self,
        cmd: &AppCmd,
        js_sources: &HashSet<i64>,
        js_pkgs: &HashSet<String>,
        player_is_js: bool,
    ) -> CmdRoute {
        match cmd {
            AppCmd::ReloadExtensions
            | AppCmd::CheckExtensions
            | AppCmd::CancelGlobalSearch
            | AppCmd::CancelMigrateSearch
            | AppCmd::CancelReaderPages
            | AppCmd::StopLibraryFetch
            | AppCmd::LibraryUpdateProgress { done: 0, .. }
            | AppCmd::CancelDownload { .. }
            | AppCmd::ClearCoverCache
            | AppCmd::UpdateCachePolicy { .. }
            | AppCmd::ClearAllDownloads => {
                let _ = self.core.handle_common(cmd.clone());
                CmdRoute::Both
            }
            AppCmd::ConfigureLanCache { .. } | AppCmd::RefreshCacheStatus => {
                let _ = self.core.handle_common(cmd.clone());
                CmdRoute::Consumed
            }
            AppCmd::SetSecureDns { mode, provider } => {
                holo_securedns::set(*mode, *provider);
                CmdRoute::Both
            }
            AppCmd::FetchRepoIndex { repo_url } => {
                if cfg!(feature = "appstore") || Self::is_official_js_repo(repo_url) {
                    self.fetch_repo(repo_url.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::InstallExtension { apk_url, pkg_name } => {
                if cfg!(feature = "appstore") || Self::is_js_url(apk_url) || pkg_name.starts_with("lnreader.") {
                    let _ = self.core.handle_common(cmd.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::RemoveExtension { pkg_name } => {
                if cfg!(feature = "appstore") || js_pkgs.contains(pkg_name) {
                    let _ = self.core.handle_common(cmd.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::FetchSourceFeed { source_id, .. }
            | AppCmd::FetchSourceFilters { source_id }
            | AppCmd::FetchGlobalSearch { source_id, .. }
            | AppCmd::FetchMigrateMatch { source_id, .. }
            | AppCmd::FetchMangaDetails { source_id, .. }
            | AppCmd::FetchChapters { source_id, .. }
            | AppCmd::FetchPageList { source_id, .. }
            | AppCmd::FetchNovelChapter { source_id, .. }
            | AppCmd::FetchPageImage { source_id, .. }
            | AppCmd::FetchCoverImage { source_id, .. }
            | AppCmd::OpenTitleWebsite { source_id, .. }
            | AppCmd::DownloadChapter { source_id, .. }
            | AppCmd::FetchVideos { source_id, .. }
            | AppCmd::OpenSourceSettings { source_id } => {
                if *source_id != LOCAL_SOURCE_ID && *source_id != manga_core::model::LOCAL_NOVEL_SOURCE_ID && js_sources.contains(source_id) {
                    let _ = self.core.handle_common(cmd.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::DownloadEpisode { source_id, manga_id, chapter_id, episode_url, quality, .. } => {
                if *source_id != LOCAL_SOURCE_ID && js_sources.contains(source_id) {
                    self.download_episode(*source_id, *manga_id, *chapter_id, episode_url.clone(), quality.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::LoadHoster { token } | AppCmd::ResolveVideo { token } => {
                if anime::unwrap(token).is_some_and(|(src, _)| js_sources.contains(&src)) {
                    let _ = self.core.handle_common(cmd.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::FetchSubtitle { url, .. } => {
                if player_is_js && !url.starts_with("file://") {
                    let _ = self.core.handle_common(cmd.clone());
                    CmdRoute::Consumed
                } else {
                    CmdRoute::PassThrough
                }
            }
            AppCmd::SetSourceSetting { .. } => {
                let _ = self.core.handle_common(cmd.clone());
                CmdRoute::Consumed
            }
            _ => CmdRoute::PassThrough,
        }
    }
}
