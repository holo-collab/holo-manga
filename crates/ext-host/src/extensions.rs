//! The installed extensions, running: starts the helper, loads what the store holds
//! (converting it first when needed), installs from repos, and passes requests on.
//! Answers are the helper's JSON, in the shapes listed in `desktop/ext-helper` Main.kt.

use crate::apk::ExtInfo;
use crate::helper::{Handlers, Helper, Launch};
use crate::repo::{self, RepoEntry};
use crate::store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// One source an extension provides (an extension can have many, one per language).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Source {
    pub id: i64,
    pub name: String,
    pub lang: String,
    pub anime: bool,
    /// Whether it has a settings screen.
    pub settings: bool,
    /// Whether it has a "latest updates" list.
    #[serde(default)]
    pub latest: bool,
    /// Its website, empty when it doesn't say.
    #[serde(default)]
    pub site: String,
}

/// Browsing a source: its popular list, the latest updates, or a search.
pub enum Feed<'a> {
    Popular,
    Latest,
    Search(&'a str),
}

pub struct Extensions {
    helper: Helper,
    store: Store,
    /// Long enough for a person to pass a site's check in the browser window.
    pub limit: Duration,
}

impl Extensions {
    pub fn start(launch: &Launch, handlers: Handlers, store: Store) -> Result<Extensions, String> {
        // Without the `js` feature (the iPhone build) the helper's JavaScript questions go unanswered.
        #[cfg(feature = "js")]
        let handlers = handlers.with_javascript(Duration::from_secs(30));
        Ok(Extensions { helper: Helper::start(launch, handlers)?, store, limit: Duration::from_secs(240) })
    }

    pub fn helper_pid(&self) -> u32 {
        self.helper.pid()
    }

    /// False once the helper has stopped (crashed, or was killed).
    pub fn alive(&self) -> bool {
        self.helper.alive()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn ask(&self, op: &str, body: Value) -> Result<Value, String> {
        self.helper.ask(op, body, self.limit)
    }

    /// Converts [info]'s APK if needed and loads it; returns its sources.
    pub fn load(&self, info: &ExtInfo, apk: &Path) -> Result<Vec<Source>, String> {
        let converter = self.helper.converter();
        let jar = self.store.jar_for(info, converter);
        if !jar.exists() {
            self.helper.ask("convert", json!({"apk": apk, "jar": jar}), Duration::from_secs(120))?;
            self.store.remove_other_code(info, converter);
        }
        let list = self.ask("load", json!({"jar": jar, "pkg": info.pkg, "classes": info.classes, "nsfw": info.nsfw}))?;
        serde_json::from_value(list).map_err(|e| format!("{}: unexpected answer: {e}", info.pkg))
    }

    /// Loads every installed extension. One that fails doesn't stop the others.
    pub fn load_installed(&self) -> Vec<(ExtInfo, Result<Vec<Source>, String>)> {
        self.store.installed().into_iter().map(|(info, apk)| {
            let r = self.load(&info, &apk);
            (info, r)
        }).collect()
    }

    /// Installs (or updates) an extension listed in a repo and loads it.
    pub fn install(&self, entry: &RepoEntry) -> Result<Vec<Source>, String> {
        let info = self.store.install_from(&repo::apk_url(entry), &entry.pkg)?;
        let apk = self.store.installed().into_iter().find(|(i, _)| i.pkg == info.pkg).map(|(_, p)| p).ok_or("the installed copy went missing")?;
        self.load(&info, &apk)
    }

    /// `{"items": [manga or anime], "more": bool}`.
    /// A page of a source's list. `filters` is the source's filter list with the person's
    /// choices (as [filters] gave it, changed); empty for none. Searches use it.
    pub fn feed(&self, source: i64, feed: Feed, page: u32, filters: &str) -> Result<Value, String> {
        let (kind, query) = match feed {
            Feed::Popular => ("popular", ""),
            Feed::Latest => ("latest", ""),
            Feed::Search(q) => ("search", q),
        };
        self.ask("feed", json!({"source": source, "kind": kind, "page": page, "query": query, "filters": filters}))
    }

    /// The source's search filters: a list of `{"type", "name", ...}` the app draws.
    pub fn filters(&self, source: i64) -> Result<Value, String> {
        self.ask("filters", json!({"source": source}))
    }

    /// What to send about a title or chapter: its address, and its memo if it has one.
    fn about(source: i64, item: &Value) -> Value {
        let mut body = json!({"source": source, "url": item["url"]});
        if let Some(title) = item.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            body["title"] = json!(title);
        }
        if let Some(memo) = item.get("memo").filter(|m| !m.is_null()) {
            body["memo"] = memo.clone();
        }
        body
    }

    /// A title's details. [title] is the title as a feed listed it (at least its "url";
    /// its "memo", which some extensions keep with it, goes back to them).
    pub fn details(&self, source: i64, title: &Value) -> Result<Value, String> {
        self.ask("details", Self::about(source, title))
    }

    /// Chapters of a manga, or episodes of an anime, as listed by a feed (see [details]).
    pub fn chapters(&self, source: i64, title: &Value) -> Result<Value, String> {
        self.ask("chapters", Self::about(source, title))
    }

    /// A chapter's pages; [chapter] as [chapters] listed it.
    pub fn pages(&self, source: i64, chapter: &Value) -> Result<Value, String> {
        self.ask("pages", Self::about(source, chapter))
    }

    /// Downloads one page (as listed by [pages]) through the extension into [out].
    pub fn image(&self, source: i64, page: &Value, out: &Path) -> Result<Value, String> {
        self.ask("image", json!({"source": source, "page": page, "out": out}))
    }

    /// Downloads a cover into [out] with the source's own connection and headers, as the
    /// phone app does (some sources' page downloader only understands their pages).
    pub fn cover(&self, source: i64, url: &str, out: &Path) -> Result<Value, String> {
        self.ask("cover", json!({"source": source, "url": url, "out": out}))
    }

    /// An episode's servers and their videos; [episode] as [chapters] listed it.
    pub fn videos(&self, source: i64, episode: &Value) -> Result<Value, String> {
        self.ask("videos", Self::about(source, episode))
    }

    /// Saves an episode for watching offline into `root`/s{source}/m{manga}/c{chapter}, the
    /// phone's layout; progress comes as `episode_progress` events. Answers {"dir", "err"}.
    pub fn download_episode(&self, source: i64, episode: &Value, manga: i64, chapter: i64, quality: &str, root: &Path) -> Result<Value, String> {
        let mut body = Self::about(source, episode);
        body["manga"] = json!(manga);
        body["chapter"] = json!(chapter);
        body["quality"] = json!(quality);
        body["root"] = json!(root);
        // A long episode over a slow line takes a while.
        self.helper.ask("episode", body, Duration::from_secs(6 * 3600))
    }

    /// Stops an episode download (its answer then says "Cancelled").
    pub fn cancel_episode(&self, chapter: i64) -> Result<Value, String> {
        self.ask("cancel_episode", json!({"chapter": chapter}))
    }

    /// The videos of a server that was listed as lazy.
    pub fn hoster(&self, token: &str) -> Result<Value, String> {
        self.ask("hoster", json!({"token": token}))
    }

    /// Makes a listed video playable: its address and the headers to send.
    pub fn resolve(&self, token: &str) -> Result<Value, String> {
        self.ask("resolve", json!({"token": token}))
    }

    /// A local address a player can open for a resolved video: requests go out through
    /// the extension's connection with the video's headers (some video servers refuse
    /// other programs' connections). One video at a time.
    pub fn relay(&self, video: &Value) -> Result<String, String> {
        let url = video["url"].as_str().filter(|u| !u.is_empty()).ok_or("the video has no address")?;
        let local = self.ask("relay", json!({"url": url, "headers": video["headers"]}))?;
        local.as_str().map(String::from).ok_or_else(|| "unexpected answer from the relay".into())
    }

    /// As `relay`, for one playback: the picture and its separate sound playlists are opened together
    /// (opening them one by one would let each wipe the ones before). Gives the picture's local address and
    /// the sound playlists' that could be prepared.
    pub fn relay_group(&self, video: &Value, audio: &[String]) -> Result<(String, Vec<String>), String> {
        let url = video["url"].as_str().filter(|u| !u.is_empty()).ok_or("the video has no address")?;
        let got = self.ask("relay_group", json!({"url": url, "audio": audio, "headers": video["headers"]}))?;
        let local = got["url"].as_str().map(String::from).ok_or("unexpected answer from the relay")?;
        let sound = got["audio"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        Ok((local, sound))
    }

    /// The source's settings screen, as a list of entries to draw.
    pub fn settings(&self, source: i64) -> Result<Value, String> {
        self.ask("settings", json!({"source": source}))
    }

    /// Sends a self-hosted server's request with the loaded source's own client. The helper gives
    /// up at 30 s; this waits five seconds longer for its answer. Answers `{status, retry_after, body}`
    /// or `{error}`.
    pub fn track_request(&self, source: i64, body: Value) -> Result<Value, String> {
        let mut body = body;
        body["source"] = json!(source);
        self.helper.ask("track_request", body, Duration::from_secs(35))
    }

    /// One of the source's saved settings as `{value}` (null when it has none).
    pub fn track_setting(&self, source: i64, key: &str) -> Result<Value, String> {
        self.helper.ask("track_setting", json!({"source": source, "key": key}), Duration::from_secs(10))
    }

    /// Changes one setting; false if the extension turned the value down.
    pub fn set_setting(&self, source: i64, key: &str, value: Value) -> Result<bool, String> {
        Ok(self.ask("set", json!({"source": source, "key": key, "value": value}))?.as_bool().unwrap_or(false))
    }
}
