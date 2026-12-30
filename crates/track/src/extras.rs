//! Extra third-party metadata, user list import, airing schedules, and discovery charts.
//!
//! Pure request builders and reply parsers (no I/O). AniList metadata/airing/discovery queries
//! run either authenticated (when signed in) or unauthenticated (public GraphQL) and are only
//! invoked when the user opts in via Settings.

use crate::anilist;
use crate::api::{Api, html_decode, pct};
use crate::date::ymd;
use crate::entry::{CrossIds, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::ids::{comick_id, hikka_id};
use crate::secret::Token;
use crate::trackers::{
    ANILIST, BANGUMI, COMICK, HIKKA, KITSU, MANGABAKA, MANGAUPDATES, MYANIMELIST, Media, SHIKIMORI, Status,
    status_of, tracker,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One entry fetched from a signed-in user's remote tracker list (for Import from tracker).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteListItem {
    pub tracker_id: i32,
    pub media: u8, // 0 = Manga, 1 = Anime
    pub remote_id: i64,
    pub title: String,
    #[serde(default)]
    pub alt_titles: Vec<String>,
    #[serde(default)]
    pub cover_url: String,
    pub status: i32, // tracker-native or canonical Status ordinal; see `status_kind()`
    pub progress: i32,
    #[serde(default)]
    pub total: i32,
    pub score: f32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub cross_ids: CrossIds,
}

impl RemoteListItem {
    pub fn media_enum(&self) -> Media {
        match self.media {
            1 => Media::Anime,
            2 => Media::Novel,
            _ => Media::Manga,
        }
    }

    pub fn status_enum(&self) -> Option<Status> {
        status_from_ordinal(self.status)
    }

    pub fn as_found(&self) -> crate::Found {
        crate::Found {
            remote_id: self.remote_id,
            title: self.title.clone(),
            cover_url: self.cover_url.clone(),
            kind_word: if self.media == 1 { "Anime".into() } else { "Manga".into() },
            year: None,
            total: self.total,
            url: self.url.clone(),
            on_list: true,
            alt_titles: self.alt_titles.clone(),
            cross_ids: self.cross_ids.clone(),
        }
    }
}

pub fn status_to_ordinal(s: Status) -> i32 {
    match s {
        Status::Reading => 1,
        Status::Completed => 2,
        Status::OnHold => 3,
        Status::Dropped => 4,
        Status::Planned => 5,
        Status::Rereading => 6,
        Status::Considering => 7,
    }
}

pub fn status_from_ordinal(n: i32) -> Option<Status> {
    Some(match n {
        1 => Status::Reading,
        2 => Status::Completed,
        3 => Status::OnHold,
        4 => Status::Dropped,
        5 => Status::Planned,
        6 => Status::Rereading,
        7 => Status::Considering,
        _ => return None,
    })
}

/// One upcoming anime episode from AniList's airing schedule.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiringEntry {
    pub anilist_id: i64,
    #[serde(default)]
    pub mal_id: Option<i64>,
    pub title: String,
    #[serde(default)]
    pub alt_titles: Vec<String>,
    #[serde(default)]
    pub cover_url: String,
    pub episode: i32,
    /// Airing timestamp in Unix seconds.
    pub airing_at: i64,
    pub total_episodes: i32,
    #[serde(default)]
    pub score: Option<i32>,
    #[serde(default)]
    pub format: String,
}

/// A related title (prequel, sequel, adaptation, side story) on Title Detail.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTitle {
    pub anilist_id: i64,
    pub title: String,
    /// 0 = Manga, 1 = Anime.
    pub media: u8,
    pub relation: String,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub year: Option<i32>,
}

/// A recommended title on Title Detail.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecommendedTitle {
    pub anilist_id: i64,
    pub title: String,
    /// 0 = Manga, 1 = Anime.
    pub media: u8,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub score: Option<i32>,
    #[serde(default)]
    pub year: Option<i32>,
}

/// One third-party site's community rating for a title (normalized to 0..=1000 = 0.00..=10.00).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteScore {
    /// Site display name (e.g. "MyAnimeList", "AniList", "Kitsu", "Shikimori", "Bangumi", "MangaUpdates", "MangaBaka", "Hikka").
    pub site: String,
    /// Score multiplied by 100 (e.g. 924 => "9.24", 900 => "9.0").
    pub score_x100: i32,
    #[serde(default)]
    pub votes: Option<i64>,
    #[serde(default)]
    pub rank: Option<i32>,
    /// Direct title detail / reviews URL on this site (optional for backwards compatibility with cached rows).
    #[serde(default)]
    pub url: String,
}

impl SiteScore {
    /// Formats the score cleanly: "9.0" for exact tenths, "9.24" for hundredths.
    pub fn display_score(&self) -> String {
        if self.score_x100 % 10 == 0 {
            format!("{:.1}", self.score_x100 as f32 / 100.0)
        } else {
            format!("{:.2}", self.score_x100 as f32 / 100.0)
        }
    }

    /// Resolves the best web URL to open in the user's browser when tapping this rating.
    /// Uses the exact stored `url` when present, falling back to canonical ID/search URLs so
    /// even previously cached entries open cleanly.
    pub fn resolved_url(&self, media: Media, anilist_id: i64, mal_id: Option<i64>, title: &str) -> Option<String> {
        let u = self.url.trim();
        if u.starts_with("https://") || u.starts_with("http://") {
            return Some(u.to_string());
        }
        let kind = if media == Media::Anime { "anime" } else { "manga" };
        let shiki_kind = if media == Media::Anime { "animes" } else { "mangas" };
        let bgm_cat = if media == Media::Anime { 2 } else { 1 };
        let q = title.trim();
        match self.site.as_str() {
            "AniList" if anilist_id > 0 => Some(format!("https://anilist.co/{kind}/{anilist_id}")),
            "AniList" if !q.is_empty() => Some(format!("https://anilist.co/search/{kind}?search={}", pct(q))),
            "MyAnimeList" if mal_id.is_some_and(|n| n > 0) => Some(format!("https://myanimelist.net/{kind}/{}", mal_id.unwrap())),
            "MyAnimeList" if !q.is_empty() => Some(format!("https://myanimelist.net/{kind}.php?q={}", pct(q))),
            "Shikimori" if mal_id.is_some_and(|n| n > 0) => Some(format!("https://shikimori.one/{shiki_kind}/{}", mal_id.unwrap())),
            "Shikimori" if !q.is_empty() => Some(format!("https://shikimori.one/{shiki_kind}?search={}", pct(q))),
            "Kitsu" if !q.is_empty() => Some(format!("https://kitsu.app/explore/{kind}?text={}", pct(q))),
            "Bangumi" if !q.is_empty() => Some(format!("https://bgm.tv/subject_search/{}?cat={bgm_cat}", pct(q))),
            "MangaUpdates" if !q.is_empty() => Some(format!("https://www.mangaupdates.com/site/search/result?search={}", pct(q))),
            "MangaBaka" if !q.is_empty() => Some(format!("https://mangabaka.org/?q={}", pct(q))),
            "Hikka" if !q.is_empty() => Some(format!("https://hikka.io/{kind}?query={}", pct(q))),
            _ => None,
        }
    }
}

/// One character entry shown in the Title Info modal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterInfo {
    pub anilist_id: i64,
    pub name: String,
    /// "Main" or "Supporting".
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub image_url: String,
    /// Optional Japanese voice actor name (for anime).
    #[serde(default)]
    pub voice_actor: String,
}

/// Rich third-party title metadata (cached per manga_id in SQLite; loaded on demand when the user opens Info).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleMetadata {
    pub anilist_id: i64,
    #[serde(default)]
    pub mal_id: Option<i64>,
    pub title: String,
    #[serde(default)]
    pub native_title: String,
    #[serde(default)]
    pub alt_titles: Vec<String>,
    #[serde(default)]
    pub banner_url: String,
    #[serde(default)]
    pub cover_url: String,
    /// 0..=100 community score from AniList (e.g. 87 -> ★ 8.7).
    #[serde(default)]
    pub average_score: Option<i32>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub season: String,
    #[serde(default)]
    pub start_year: Option<i32>,
    #[serde(default)]
    pub total: i32,
    #[serde(default)]
    pub volumes: i32,
    #[serde(default)]
    pub duration_mins: i32,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub popularity: Option<i64>,
    #[serde(default)]
    pub favourites: Option<i64>,
    #[serde(default)]
    pub studios: Vec<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub next_airing_ep: Option<i32>,
    /// Next episode airing timestamp in Unix seconds.
    #[serde(default)]
    pub next_airing_at: Option<i64>,
    /// Community scores aggregated across third-party databases.
    #[serde(default)]
    pub scores: Vec<SiteScore>,
    /// True once all secondary third-party score lookups finished.
    #[serde(default)]
    pub scores_complete: bool,
    #[serde(default)]
    pub characters: Vec<CharacterInfo>,
    #[serde(default)]
    pub relations: Vec<RelatedTitle>,
    #[serde(default)]
    pub recommendations: Vec<RecommendedTitle>,
    #[serde(default)]
    pub fetched_at: i64,
}

/// Discovery chart tab in Browse -> Discover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscoverKind {
    Trending,
    Seasonal,
    Popular,
    TopRated,
}

/// One title in a Browse Discovery chart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverItem {
    pub anilist_id: i64,
    #[serde(default)]
    pub mal_id: Option<i64>,
    pub title: String,
    /// 0 = Manga, 1 = Anime.
    pub media: u8,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub score: Option<i32>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub total: i32,
    #[serde(default)]
    pub next_airing_ep: Option<i32>,
    #[serde(default)]
    pub next_airing_at: Option<i64>,
}

// ---- helpers ----

fn media_u8(m: Media) -> u8 {
    if m == Media::Anime { 1 } else { 0 }
}

fn parse_status_label(s: &str) -> String {
    match s {
        "FINISHED" => "Finished",
        "RELEASING" => "Releasing",
        "NOT_YET_RELEASED" => "Upcoming",
        "CANCELLED" => "Cancelled",
        "HIATUS" => "Hiatus",
        _ => "",
    }
    .to_string()
}

fn parse_relation_label(s: &str) -> String {
    match s {
        "PREQUEL" => "Prequel",
        "SEQUEL" => "Sequel",
        "ADAPTATION" => "Adaptation",
        "SIDE_STORY" => "Side Story",
        "SPIN_OFF" => "Spin-Off",
        "ALTERNATIVE" => "Alternative",
        "PARENT" => "Parent Story",
        "SUMMARY" => "Summary",
        "CHARACTER" => "Character",
        "SOURCE" => "Source",
        _ => "Related",
    }
    .to_string()
}

fn format_word(f: &str) -> String {
    match f {
        "TV" | "TV_SHORT" => "TV".into(),
        "MOVIE" => "Movie".into(),
        "OVA" | "ONA" => f.to_string(),
        "SPECIAL" => "Special".into(),
        "MANGA" => "Manga".into(),
        "ONE_SHOT" => "One-shot".into(),
        "NOVEL" => "Novel".into(),
        _ => String::new(),
    }
}

/// Formats a compact human countdown from `now_s` to `airing_at_s` (Unix seconds).
pub fn format_countdown(airing_at_s: i64, now_s: i64) -> String {
    let diff = airing_at_s - now_s;
    if diff <= 0 {
        return "aired".into();
    }
    let days = diff / 86_400;
    let hours = (diff % 86_400) / 3600;
    let mins = (diff % 3600) / 60;
    if days > 0 {
        if hours > 0 { format!("in {days}d {hours}h") } else { format!("in {days}d") }
    } else if hours > 0 {
        if mins > 0 { format!("in {hours}h {mins}m") } else { format!("in {hours}h") }
    } else {
        format!("in {}m", mins.max(1))
    }
}

/// Returns the current anime season ("WINTER", "SPRING", "SUMMER", "FALL") and year for a UTC ms clock.
pub fn current_anime_season(now_ms: i64) -> (&'static str, i32) {
    let (y, m, _) = ymd(now_ms, 0);
    let season = match m {
        1..=3 => "WINTER",
        4..=6 => "SPRING",
        7..=9 => "SUMMER",
        _ => "FALL",
    };
    (season, y)
}

// ---- #2: User list import ----

pub fn supports_list_import(tracker_id: i32) -> bool {
    matches!(
        tracker_id,
        ANILIST | MYANIMELIST | MANGABAKA | COMICK | KITSU | SHIKIMORI | BANGUMI | MANGAUPDATES | HIKKA
    )
}

/// Builds a single HTTP request to fetch a signed-in user's list for `tracker_id` & `media`.
pub fn user_list_request(tracker_id: i32, media: Media, user: &str, t: &Token) -> Option<HttpRequest> {
    match tracker_id {
        ANILIST => {
            let uid: i64 = user.trim().parse().ok()?;
            let q = "query ($userId: Int, $type: MediaType) { MediaListCollection(userId: $userId, type: $type) { lists { entries { status progress scoreRaw: score(format: POINT_100) media { id idMal title { userPreferred romaji english native } synonyms coverImage { large } chapters episodes format } } } } }";
            Some(anilist::post_opt(q, &[("userId", uid.to_string()), ("type", anilist::json(anilist::media_word(media)))], Some(t)))
        }
        MYANIMELIST => {
            let kind = if media == Media::Anime { "anime" } else { "manga" };
            let fields = if media == Media::Anime {
                "list_status,num_episodes,main_picture,alternative_titles"
            } else {
                "list_status,num_chapters,main_picture,alternative_titles"
            };
            Some(HttpRequest {
                method: "GET",
                url: format!("https://api.myanimelist.net/v2/users/@me/{kind}list?fields={fields}&limit=500{}&sort=list_updated_at", if cfg!(feature = "appstore") { "" } else { "&nsfw=true" }),
                headers: vec![("Authorization".into(), format!("Bearer {}", t.expose())), ("Accept".into(), "application/json".into())],
                body: None,
                ..Default::default()
            })
        }
        MANGABAKA => Some(HttpRequest {
            method: "GET",
            url: "https://api.mangabaka.org/v1/my/library?limit=200".into(),
            headers: vec![("Authorization".into(), format!("Bearer {}", t.expose())), ("Accept".into(), "application/json".into())],
            body: None,
            ..Default::default()
        }),
        COMICK => Some(HttpRequest {
            method: "GET",
            url: "https://api.comick.dev/integrations/v1/me/library".into(),
            headers: vec![("Authorization".into(), format!("Bearer {}", t.expose())), ("Accept".into(), "application/json".into())],
            body: None,
            ..Default::default()
        }),
        KITSU => {
            let mt = if media == Media::Anime { "ANIME" } else { "MANGA" };
            let count = if media == Media::Anime { "episodeCount" } else { "chapterCount" };
            let kind = if media == Media::Anime { "Anime" } else { "Manga" };
            let q = format!(
                "query {{ currentAccount {{ profile {{ library {{ all(mediaType: {mt}, first: 200) {{ nodes {{ status progress rating media {{ id slug titles {{ preferred canonical }} posterImage {{ views(names: \"small\") {{ url }} original {{ url }} }} ... on {kind} {{ {count} }} }} }} }} }} }} }} }}"
            );
            Some(HttpRequest {
                method: "POST",
                url: "https://kitsu.app/api/graphql".into(),
                headers: vec![
                    ("Authorization".into(), format!("Bearer {}", t.expose())),
                    ("Content-Type".into(), "application/json".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Some(json!({ "query": q }).to_string()),
                ..Default::default()
            })
        }
        SHIKIMORI => {
            let uid: i64 = user.trim().parse().ok()?;
            let (target, field, count) = if media == Media::Anime {
                ("Anime", "anime", "episodes")
            } else {
                ("Manga", "manga", "chapters")
            };
            let q = format!(
                "query ($uid: PositiveInt!) {{ userRates(userId: $uid, targetType: {target}, limit: 50, page: 1) {{ status score {count} {field} {{ id malId name english japanese url {count} poster {{ mainUrl }} }} }} }}"
            );
            Some(HttpRequest {
                method: "POST",
                url: "https://shikimori.io/api/graphql".into(),
                headers: vec![
                    ("Authorization".into(), format!("Bearer {}", t.expose())),
                    ("Content-Type".into(), "application/json".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Some(json!({ "query": q, "variables": { "uid": uid } }).to_string()),
                ..Default::default()
            })
        }
        BANGUMI => {
            let u = if user.is_empty() { "-".to_string() } else { pct(user) };
            let st = if media == Media::Anime { 2 } else { 1 };
            let mut headers = vec![("Authorization".into(), format!("Bearer {}", t.expose())), ("Accept".into(), "application/json".into())];
            if let Some(agent) = tracker(BANGUMI).and_then(|i| i.user_agent) {
                headers.push(("User-Agent".into(), agent.to_string()));
            }
            Some(HttpRequest {
                method: "GET",
                url: format!("https://api.bgm.tv/v0/users/{u}/collections?subject_type={st}&limit=100&offset=0"),
                headers,
                body: None,
                ..Default::default()
            })
        }
        MANGAUPDATES => Some(HttpRequest {
            method: "POST",
            url: "https://api.mangaupdates.com/v1/lists/0/search".into(),
            headers: vec![
                ("Authorization".into(), format!("Bearer {}", t.expose())),
                ("Content-Type".into(), "application/json".into()),
                ("Accept".into(), "application/json".into()),
            ],
            body: Some(json!({ "page": 1, "perpage": 100 }).to_string()),
            ..Default::default()
        }),
        HIKKA => {
            let u = user.trim();
            if u.is_empty() {
                return None;
            }
            Some(HttpRequest {
                method: "POST",
                url: format!("https://api.hikka.io/user/{}/read?page=1&size=100", pct(u)),
                headers: vec![
                    ("auth".into(), t.expose().to_string()),
                    ("Content-Type".into(), "application/json".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Some(json!({}).to_string()),
                ..Default::default()
            })
        }
        _ => None,
    }
}

/// Parses a user list response into a deduplicated list of `RemoteListItem`s.
pub fn read_user_list(tracker_id: i32, media: Media, body: &str) -> Result<Vec<RemoteListItem>, TrackError> {
    let mut out = Vec::new();
    let m_u8 = media_u8(media);
    match tracker_id {
        ANILIST => {
            let v = anilist::parse(body)?;
            let mut seen = std::collections::HashSet::new();
            let lists = v["data"]["MediaListCollection"]["lists"].as_array().map_or(&[][..], Vec::as_slice);
            for list in lists {
                let entries = list["entries"].as_array().map_or(&[][..], Vec::as_slice);
                for e in entries {
                    let med = &e["media"];
                    let Some(id) = med["id"].as_i64() else { continue };
                    if !seen.insert(id) {
                        continue;
                    }
                    if media == Media::Manga && med["format"].as_str() == Some("NOVEL") {
                        continue;
                    }
                    let title = med["title"]["userPreferred"].as_str().unwrap_or("").to_string();
                    if title.is_empty() {
                        continue;
                    }
                    let alt_titles = anilist::parse_anilist_alt_titles(med, &title);
                    let total_key = if media == Media::Anime { "episodes" } else { "chapters" };
                    let status = e["status"].as_str().and_then(anilist::status_from).unwrap_or(Status::Reading);
                    let cross_ids = CrossIds {
                        anilist: Some(id),
                        mal: med["idMal"].as_i64().filter(|n| *n > 0),
                        ..Default::default()
                    };
                    out.push(RemoteListItem {
                        tracker_id: ANILIST,
                        media: m_u8,
                        remote_id: id,
                        title,
                        alt_titles,
                        cover_url: med["coverImage"]["large"].as_str().unwrap_or("").to_string(),
                        status: status_to_ordinal(status),
                        progress: e["progress"].as_i64().unwrap_or(0) as i32,
                        total: med[total_key].as_i64().unwrap_or(0) as i32,
                        score: e["scoreRaw"].as_f64().unwrap_or(0.0) as f32,
                        url: crate::anilist::AniList.entry_url(id, media),
                        cross_ids,
                    });
                }
            }
        }
        MYANIMELIST => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["data"].as_array().map_or(&[][..], Vec::as_slice);
            let (read_k, total_k) = if media == Media::Anime {
                ("num_episodes_watched", "num_episodes")
            } else {
                ("num_chapters_read", "num_chapters")
            };
            for row in list {
                let n = &row["node"];
                let ls = &row["list_status"];
                let Some(id) = n["id"].as_i64() else { continue };
                let title = n["title"].as_str().unwrap_or("").to_string();
                if title.is_empty() {
                    continue;
                }
                let mut raw_alts = Vec::new();
                if let Some(at) = n.get("alternative_titles") {
                    for k in ["en", "ja"] {
                        if let Some(s) = at[k].as_str() {
                            raw_alts.push(s.to_string());
                        }
                    }
                    if let Some(syns) = at["synonyms"].as_array() {
                        for s in syns {
                            if let Some(t) = s.as_str() {
                                raw_alts.push(t.to_string());
                            }
                        }
                    }
                }
                let status = match ls["status"].as_str().unwrap_or("") {
                    "reading" | "watching" => Status::Reading,
                    "completed" => Status::Completed,
                    "on_hold" => Status::OnHold,
                    "dropped" => Status::Dropped,
                    "plan_to_read" | "plan_to_watch" => Status::Planned,
                    _ => Status::Reading,
                };
                out.push(RemoteListItem {
                    tracker_id: MYANIMELIST,
                    media: m_u8,
                    remote_id: id,
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, raw_alts),
                    cover_url: n["main_picture"]["large"].as_str().or(n["main_picture"]["medium"].as_str()).unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: ls[read_k].as_i64().unwrap_or(0) as i32,
                    total: n[total_k].as_i64().unwrap_or(0) as i32,
                    score: ls["score"].as_f64().unwrap_or(0.0) as f32,
                    url: crate::myanimelist::MyAnimeList.entry_url(id, media),
                    cross_ids: CrossIds { mal: Some(id), ..Default::default() },
                });
            }
        }
        MANGABAKA => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["data"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let s = if row["Series"].is_object() { &row["Series"] } else if row["series"].is_object() { &row["series"] } else { row };
                let Some(id) = row["series_id"].as_i64().or_else(|| s["id"].as_i64()) else { continue };
                let title = s["title"]
                    .as_str()
                    .or_else(|| s["titles"].as_array().and_then(|a| a.first()).and_then(|x| x["title"].as_str()))
                    .unwrap_or("")
                    .to_string();
                if title.is_empty() {
                    continue;
                }
                let raw_alts: Vec<String> = s["titles"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x["title"].as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let status = match row["state"].as_str().unwrap_or("") {
                    "reading" => Status::Reading,
                    "completed" => Status::Completed,
                    "paused" => Status::OnHold,
                    "dropped" => Status::Dropped,
                    "plan_to_read" => Status::Planned,
                    "rereading" => Status::Rereading,
                    "considering" => Status::Considering,
                    _ => Status::Reading,
                };
                out.push(RemoteListItem {
                    tracker_id: MANGABAKA,
                    media: 0,
                    remote_id: id,
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, raw_alts),
                    cover_url: s["cover"]["x250"]["x1"].as_str().unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: row["progress_chapter"].as_f64().unwrap_or(0.0).floor() as i32,
                    total: s["total_chapters"].as_i64().unwrap_or(0) as i32,
                    score: row["rating"].as_f64().unwrap_or(0.0) as f32,
                    url: crate::mangabaka::MangaBaka.entry_url(id, Media::Manga),
                    cross_ids: CrossIds::default(),
                });
            }
        }
        COMICK => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["data"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let item = if row["comic"].is_object() { &row["comic"] } else if row["title"].is_object() { &row["title"] } else { row };
                let Some(hid) = row["hid"].as_str().or_else(|| item["hid"].as_str()) else { continue };
                let Some(id) = comick_id(hid) else { continue };
                let title = item["title"].as_str().or_else(|| row["title"].as_str()).unwrap_or("").to_string();
                if title.is_empty() {
                    continue;
                }
                let status = row["status"].as_i64().and_then(|n| status_of(COMICK, n as i32)).unwrap_or(Status::Reading);
                let progress = row["progress"]["number"].as_str().and_then(|n| n.trim().parse::<f64>().ok()).unwrap_or(0.0).floor() as i32;
                out.push(RemoteListItem {
                    tracker_id: COMICK,
                    media: 0,
                    remote_id: id,
                    title,
                    alt_titles: Vec::new(),
                    cover_url: item["cover_url"].as_str().or_else(|| row["cover_url"].as_str()).unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress,
                    total: 0,
                    score: row["rating"].as_f64().unwrap_or(0.0) as f32,
                    url: crate::comick::Comick.entry_url(id, Media::Manga),
                    cross_ids: CrossIds::default(),
                });
            }
        }
        KITSU => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let nodes = v["data"]["currentAccount"]["profile"]["library"]["all"]["nodes"].as_array().map_or(&[][..], Vec::as_slice);
            let count_k = if media == Media::Anime { "episodeCount" } else { "chapterCount" };
            for row in nodes {
                let med = &row["media"];
                let Some(id) = med["id"].as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| med["id"].as_i64()) else { continue };
                let title = med["titles"]["preferred"].as_str().or_else(|| med["titles"]["canonical"].as_str()).unwrap_or("").to_string();
                if title.is_empty() {
                    continue;
                }
                let status = match row["status"].as_str().unwrap_or("") {
                    "CURRENT" => Status::Reading,
                    "COMPLETED" => Status::Completed,
                    "ON_HOLD" => Status::OnHold,
                    "DROPPED" => Status::Dropped,
                    "PLANNED" => Status::Planned,
                    _ => Status::Reading,
                };
                let cover = med["posterImage"]["views"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|x| x["url"].as_str())
                    .or(med["posterImage"]["original"]["url"].as_str())
                    .unwrap_or("");
                let alt = med["titles"]["canonical"].as_str().map(str::to_string).into_iter().collect::<Vec<_>>();
                out.push(RemoteListItem {
                    tracker_id: KITSU,
                    media: m_u8,
                    remote_id: id,
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, alt),
                    cover_url: cover.to_string(),
                    status: status_to_ordinal(status),
                    progress: row["progress"].as_i64().unwrap_or(0) as i32,
                    total: med[count_k].as_i64().unwrap_or(0) as i32,
                    score: row["rating"].as_f64().unwrap_or(0.0) as f32,
                    url: crate::kitsu::Kitsu.entry_url(id, media),
                    cross_ids: CrossIds { kitsu: Some(id), ..Default::default() },
                });
            }
        }
        SHIKIMORI => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let (field, count) = if media == Media::Anime { ("anime", "episodes") } else { ("manga", "chapters") };
            let list = v["data"]["userRates"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let med = &row[field];
                let Some(id) = med["id"].as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| med["id"].as_i64()) else { continue };
                let title = med["name"].as_str().unwrap_or("").to_string();
                if title.is_empty() {
                    continue;
                }
                let raw_alts: Vec<String> = ["english", "japanese"].iter().filter_map(|k| med[*k].as_str().map(str::to_string)).collect();
                let status = match row["status"].as_str().unwrap_or("") {
                    "watching" => Status::Reading,
                    "completed" => Status::Completed,
                    "on_hold" => Status::OnHold,
                    "dropped" => Status::Dropped,
                    "planned" => Status::Planned,
                    "rewatching" => Status::Rereading,
                    _ => Status::Reading,
                };
                let mal = med["malId"].as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| med["malId"].as_i64()).or(Some(id));
                out.push(RemoteListItem {
                    tracker_id: SHIKIMORI,
                    media: m_u8,
                    remote_id: id,
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, raw_alts),
                    cover_url: med["poster"]["mainUrl"].as_str().unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: row[count].as_i64().unwrap_or(0) as i32,
                    total: med[count].as_i64().unwrap_or(0) as i32,
                    score: row["score"].as_f64().unwrap_or(0.0) as f32,
                    url: med["url"].as_str().unwrap_or("").to_string(),
                    cross_ids: CrossIds { shikimori: Some(id), mal, ..Default::default() },
                });
            }
        }
        BANGUMI => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["data"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let s = &row["subject"];
                let Some(id) = row["subject_id"].as_i64().or_else(|| s["id"].as_i64()) else { continue };
                let cn = s["name_cn"].as_str().unwrap_or("").trim();
                let orig = s["name"].as_str().unwrap_or("").trim();
                let title = html_decode(if cn.is_empty() { orig } else { cn });
                if title.is_empty() {
                    continue;
                }
                let status = row["type"].as_i64().and_then(|n| status_of(BANGUMI, n as i32)).unwrap_or(Status::Reading);
                out.push(RemoteListItem {
                    tracker_id: BANGUMI,
                    media: m_u8,
                    remote_id: id,
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, [html_decode(orig), html_decode(cn)]),
                    cover_url: s["images"]["common"].as_str().unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: row["ep_status"].as_i64().unwrap_or(0) as i32,
                    total: s["eps"].as_i64().unwrap_or(0) as i32,
                    score: row["rate"].as_f64().unwrap_or(0.0) as f32,
                    url: crate::bangumi::Bangumi.entry_url(id, media),
                    cross_ids: CrossIds::default(),
                });
            }
        }
        MANGAUPDATES => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["results"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let rec = &row["record"];
                let ser = &rec["series"];
                let Some(id) = ser["id"].as_i64() else { continue };
                let title = html_decode(ser["title"].as_str().unwrap_or(""));
                if title.is_empty() {
                    continue;
                }
                let status = rec["list_id"].as_i64().and_then(|n| status_of(MANGAUPDATES, n as i32)).unwrap_or(Status::Reading);
                out.push(RemoteListItem {
                    tracker_id: MANGAUPDATES,
                    media: 0,
                    remote_id: id,
                    title,
                    alt_titles: Vec::new(),
                    cover_url: row["metadata"]["series"]["image"]["url"]["original"].as_str().unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: rec["status"]["chapter"].as_i64().unwrap_or(0) as i32,
                    total: 0,
                    score: 0.0,
                    url: crate::mangaupdates::MangaUpdates.entry_url(id, Media::Manga),
                    cross_ids: CrossIds { mangaupdates: Some(id), ..Default::default() },
                });
            }
        }
        HIKKA => {
            let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
            let list = v["list"].as_array().map_or(&[][..], Vec::as_slice);
            for row in list {
                let m = &row["manga"];
                let Some(slug) = m["slug"].as_str().filter(|s| !s.is_empty()) else { continue };
                let title = ["title_ua", "title_en", "title_original"]
                    .iter()
                    .find_map(|k| m[*k].as_str().map(str::trim).filter(|t| !t.is_empty()))
                    .unwrap_or(slug)
                    .to_string();
                let raw_alts: Vec<String> = ["title_en", "title_original", "title_ua"].iter().filter_map(|k| m[*k].as_str().map(str::to_string)).collect();
                let status = match row["status"].as_str().unwrap_or("") {
                    "reading" => Status::Reading,
                    "completed" => Status::Completed,
                    "on_hold" => Status::OnHold,
                    "dropped" => Status::Dropped,
                    "planned" => Status::Planned,
                    _ => Status::Reading,
                };
                out.push(RemoteListItem {
                    tracker_id: HIKKA,
                    media: 0,
                    remote_id: hikka_id(slug),
                    title: title.clone(),
                    alt_titles: dedup_alt_titles(&title, raw_alts),
                    cover_url: m["image"].as_str().unwrap_or("").to_string(),
                    status: status_to_ordinal(status),
                    progress: row["chapters"].as_i64().unwrap_or(0) as i32,
                    total: m["chapters"].as_i64().unwrap_or(0) as i32,
                    score: row["score"].as_f64().unwrap_or(0.0) as f32,
                    url: format!("https://hikka.io/manga/{slug}"),
                    cross_ids: CrossIds { mal: m["mal_id"].as_i64().filter(|n| *n > 0), ..Default::default() },
                });
            }
        }
        _ => return Err(TrackError::Permanent("list import is not available on this site".into())),
    }
    Ok(out)
}

// ---- #3: Anime Airing Schedule (AniList) ----

pub fn airing_schedule_req(from_s: i64, to_s: i64, token: Option<&Token>) -> HttpRequest {
    let q = "query ($from: Int, $to: Int) { Page(page: 1, perPage: 50) { airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) { airingAt episode media { id idMal title { userPreferred romaji english native } synonyms coverImage { large } episodes averageScore format } } } }";
    anilist::post_opt(q, &[("from", from_s.to_string()), ("to", to_s.to_string())], token)
}

pub fn read_airing_schedule(body: &str) -> Result<Vec<AiringEntry>, TrackError> {
    let v = anilist::parse(body)?;
    let list = v["data"]["Page"]["airingSchedules"].as_array().map_or(&[][..], Vec::as_slice);
    let mut out = Vec::with_capacity(list.len());
    for row in list {
        let m = &row["media"];
        let Some(id) = m["id"].as_i64() else { continue };
        let title = m["title"]["userPreferred"].as_str().unwrap_or("").to_string();
        if title.is_empty() {
            continue;
        }
        let alt_titles = anilist::parse_anilist_alt_titles(m, &title);
        out.push(AiringEntry {
            anilist_id: id,
            mal_id: m["idMal"].as_i64().filter(|n| *n > 0),
            title,
            alt_titles,
            cover_url: m["coverImage"]["large"].as_str().unwrap_or("").to_string(),
            episode: row["episode"].as_i64().unwrap_or(0) as i32,
            airing_at: row["airingAt"].as_i64().unwrap_or(0),
            total_episodes: m["episodes"].as_i64().unwrap_or(0) as i32,
            score: m["averageScore"].as_i64().map(|n| n as i32),
            format: format_word(m["format"].as_str().unwrap_or("")),
        });
    }
    Ok(out)
}

// ---- #4: Title Detail Enrichment (AniList + Multi-Site Third-Party Scores & Characters) ----

const META_FIELDS: &str = "id idMal title { userPreferred romaji english native } synonyms bannerImage coverImage { extraLarge large } averageScore format season seasonYear startDate { year } chapters volumes episodes duration status popularity favourites genres description(asHtml: false) studios(isMain: true) { nodes { name } } staff(sort: [RELEVANCE], perPage: 6) { edges { role node { name { full } } } } nextAiringEpisode { episode airingAt } characters(sort: [ROLE, RELEVANCE, ID], perPage: 12) { edges { role node { id name { full } image { medium large } } voiceActors(language: JAPANESE, sort: RELEVANCE) { name { full } } } } relations { edges { relationType node { id type format title { userPreferred } coverImage { large } startDate { year } } } } recommendations(page: 1, perPage: 10, sort: RATING_DESC) { nodes { mediaRecommendation { id type format title { userPreferred } coverImage { large } averageScore startDate { year } } } }";

fn clean_anilist_description(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag.push(tc);
            }
            let t = tag.trim().to_ascii_lowercase();
            if t.starts_with("br") || t == "/p" {
                out.push('\n');
            }
        } else {
            out.push(c);
        }
    }
    let decoded = html_decode(&out);
    let mut cleaned = Vec::new();
    for line in decoded.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            cleaned.push(trimmed);
        }
    }
    cleaned.join("\n")
}

fn format_season_label(season: &str, year: Option<i32>) -> String {
    let s = match season {
        "WINTER" => "Winter",
        "SPRING" => "Spring",
        "SUMMER" => "Summer",
        "FALL" => "Fall",
        _ => "",
    };
    match (s.is_empty(), year) {
        (false, Some(y)) if y > 0 => format!("{s} {y}"),
        (false, _) => s.to_string(),
        (true, Some(y)) if y > 0 => y.to_string(),
        _ => String::new(),
    }
}

/// Strips common release/edition/format suffixes & prefixes from manga/anime extension titles
/// (e.g. `"The Greatest Estate Developer (Official)"` -> `"The Greatest Estate Developer"`).
pub fn clean_search_title(raw: &str) -> String {
    let mut s = raw
        .trim()
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"");
    loop {
        let before = s.clone();
        s = s.trim().to_string();
        // Strip leading release tags like "[Official] Title" or "(Colored) Title".
        for (open, close) in [('[', ']'), ('(', ')'), ('\u{3010}', '\u{3011}')] {
            if s.starts_with(open) {
                if let Some(end) = s.find(close) {
                    let inner = &s[open.len_utf8()..end];
                    let rest = s[end + close.len_utf8()..].trim();
                    if !rest.is_empty() && is_release_tag(inner) {
                        s = rest.to_string();
                    }
                }
            }
        }
        // Strip trailing release tags like "Title (Official)", "Title [Colored]", "Title (2024)".
        for (open, close) in [('(', ')'), ('[', ']'), ('\u{3010}', '\u{3011}')] {
            if s.ends_with(close) {
                if let Some(start) = s.rfind(open) {
                    let inner = &s[start + open.len_utf8()..s.len() - close.len_utf8()];
                    let prefix = s[..start].trim();
                    if !prefix.is_empty() && is_release_tag(inner) {
                        s = prefix.to_string();
                    }
                }
            }
        }
        // Strip trailing "- Official", "| Official", "- Colored", "- Full Color", etc.
        for sep in [" - ", " \u{2013} ", " \u{2014} ", " | "] {
            if let Some((left, right)) = s.rsplit_once(sep) {
                if !left.trim().is_empty() && is_release_tag(right) {
                    s = left.trim().to_string();
                }
            }
        }
        if s == before {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_release_tag(tag: &str) -> bool {
    let t = tag.trim().to_ascii_lowercase();
    if t.is_empty() {
        return true;
    }
    if t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(y) = t.parse::<u32>() {
            if (1950..=2035).contains(&y) {
                return true;
            }
        }
    }
    const WORDS: &[&str] = &[
        "official",
        "official translation",
        "official colored",
        "official color",
        "colored",
        "color",
        "full color",
        "full-color",
        "digital",
        "digital colored",
        "digital colored comics",
        "uncensored",
        "decensored",
        "censored",
        "manhwa",
        "manhua",
        "manga",
        "webtoon",
        "webcomic",
        "comic",
        "complete",
        "completed",
        "ongoing",
        "raw",
        "raws",
        "scan",
        "scans",
        "tapas",
        "tappytoon",
        "lezhin",
        "webcomics",
        "manta",
        "pocket comics",
        "mangaplus",
        "viz",
        "kodansha",
        "yen press",
        "seven seas",
        "bato",
        "promo",
        "one-shot",
        "oneshot",
        "remake",
        "reboot",
        "vertical",
        "horizontal",
        "hq",
        "hd",
        "en",
        "eng",
        "english",
        "kr",
        "jp",
        "cn",
        "ind",
        "id",
        "indo",
        "es",
        "spa",
        "fr",
        "de",
        "pt",
        "pt-br",
        "ru",
        "tr",
        "vi",
        "th",
        "ar",
        "mature",
        "18+",
        "nsfw",
        "r18",
        "simulpub",
        "serialization",
        "serialized",
        "tankoubon",
        "web",
        "novel",
    ];
    if WORDS.contains(&t.as_str()) {
        return true;
    }
    // Multi-word combinations of known tag tokens (e.g. "Official Uncensored", "Full Color Manhwa").
    let parts: Vec<&str> = t.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '+').filter(|p| !p.is_empty()).collect();
    !parts.is_empty() && parts.len() <= 4 && parts.iter().all(|p| WORDS.contains(p))
}

fn strip_any_trailing_brackets(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let before = s.clone();
        for (open, close) in [('(', ')'), ('[', ']'), ('\u{3010}', '\u{3011}')] {
            if s.ends_with(close) {
                if let Some(start) = s.rfind(open) {
                    let prefix = s[..start].trim();
                    if prefix.chars().count() >= 4 {
                        s = prefix.to_string();
                    }
                }
            }
        }
        if s == before {
            break;
        }
    }
    s.trim().to_string()
}

/// Extracts candidate alternative titles from an extension's description text
/// (e.g. `"Alternative Names: - The Greatest Estate Designer - The World's Best Engineer"`).
pub fn extract_alt_titles_from_description(desc: &str) -> Vec<String> {
    if desc.trim().is_empty() {
        return Vec::new();
    }
    let low = desc.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "alternative names:",
        "alternative name:",
        "alternative titles:",
        "alternative title:",
        "alternative:",
        "alt names:",
        "alt name:",
        "alt titles:",
        "alt title:",
        "synonyms:",
        "also known as:",
        "other names:",
        "other name:",
    ];
    let mut out = Vec::new();
    for marker in MARKERS {
        let Some(pos) = low.find(marker) else { continue };
        let start = pos + marker.len();
        if !desc.is_char_boundary(start) {
            continue;
        }
        let after = &desc[start..];
        // Stop at double newline or common metadata labels ("Author:", "Genre:", "Status:", "Summary:", "Description:").
        let mut end = after
            .find("\n\n")
            .unwrap_or(after.len())
            .min(360);
        while end > 0 && !after.is_char_boundary(end) {
            end -= 1;
        }
        let block = &after[..end];
        let block_low = block.to_ascii_lowercase();
        let mut cut = block.len();
        for stop in ["author:", "artist:", "genre:", "genres:", "status:", "summary:", "description:", "synopsis:", "release:", "views:"] {
            if let Some(sp) = block_low.find(stop) {
                cut = cut.min(sp);
            }
        }
        while cut > 0 && !block.is_char_boundary(cut) {
            cut -= 1;
        }
        let block = &block[..cut];
        // Split on common alt-name delimiters (" - ", " / ", " ; ", " | ", newlines).
        for chunk in block.split(['\n', ';', '|', '/']) {
            for part in chunk.split(" - ") {
                let trimmed = part.trim().trim_start_matches(['-', '*', '\u{2022}', '\u{00b7}']).trim();
                let cleaned = clean_search_title(trimmed);
                let chars = cleaned.chars().count();
                if !(3..=90).contains(&chars) {
                    continue;
                }
                if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
                    continue;
                }
                if cleaned.chars().all(|c| c.is_ascii_digit() || c.is_ascii_punctuation() || c.is_whitespace()) {
                    continue;
                }
                if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&cleaned)) {
                    out.push(cleaned);
                }
                if out.len() >= 4 {
                    return out;
                }
            }
        }
    }
    out
}

/// Builds an ordered, deduplicated list of search queries for a title (cleaned primary title first,
/// followed by stripped-bracket variant, subtitle prefix, and extracted/tracked alternative titles).
pub fn title_search_candidates(title: &str, alt_titles: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |out: &mut Vec<String>, cand: String| {
        if out.len() >= 6 {
            return;
        }
        let c = cand.trim().to_string();
        if c.chars().count() < 2 {
            return;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
            out.push(c);
        }
    };
    let clean = clean_search_title(title);
    push(&mut out, clean.clone());
    let no_brackets = strip_any_trailing_brackets(&clean);
    push(&mut out, no_brackets.clone());
    // If the title has a subtitle ("Main Title: Subtitle" or "Main Title - Subtitle"), keep it as fallback.
    for sep in [": ", " - ", " \u{2013} ", " \u{2014} "] {
        if let Some((left, _)) = no_brackets.split_once(sep) {
            if left.trim().chars().count() >= 5 {
                push(&mut out, left.trim().to_string());
            }
        }
    }
    for alt in alt_titles {
        push(&mut out, clean_search_title(alt));
    }
    push(&mut out, title.trim().to_string());
    out
}

/// Strips a trailing parenthetical (`(...)`, `[...]`, `【...】`) or subtitle (`: ...`, ` - ...`,
/// ` – ...`, ` — ...`) to extract the main base title for exact-prefix comparison.
fn title_base_form(raw: &str) -> String {
    let mut s = strip_any_trailing_brackets(raw);
    for sep in [": ", " - ", " \u{2013} ", " \u{2014} ", " (", " ["] {
        if let Some((left, _)) = s.split_once(sep) {
            let trimmed = left.trim();
            if trimmed.chars().count() >= 4 {
                s = trimmed.to_string();
            }
        }
    }
    s
}

/// Scores how closely a single candidate title string `cand` matches `query`.
/// Exact match: 1_000_000; base-exact (ignoring trailing subtitle/parenthetical): 920_000;
/// word-boundary prefix: 550_000..800_000; mid-string substring: 200_000..400_000;
/// word overlap: 0..180_000.
fn title_str_similarity(query: &str, cand: &str) -> i64 {
    let nq = norm_cmp(query);
    let nt = norm_cmp(cand);
    if nq.is_empty() || nt.is_empty() {
        return 0;
    }
    if nt == nq {
        return 1_000_000;
    }
    // Exact match after stripping parenthetical/subtitle on either side:
    // e.g. "Please Leave Me Alone" vs "Please Leave Me Alone (For Some Reason, She Wants...)"
    // must decisively beat unrelated titles that merely end with the phrase ("Your Grace, Please Leave Me Alone").
    let base_t = norm_cmp(&title_base_form(cand));
    let base_q = norm_cmp(&title_base_form(query));
    if (!base_t.is_empty() && base_t == nq) || (!base_q.is_empty() && base_q == nt) || (!base_t.is_empty() && !base_q.is_empty() && base_t == base_q) {
        return 920_000;
    }
    let q_words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    let t_words: Vec<String> = cand
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    if nt.len() >= 4 && nq.len() >= 4 {
        let ratio = (nt.len().min(nq.len()) as f64) / (nt.len().max(nq.len()) as f64);
        let word_prefix = !q_words.is_empty()
            && !t_words.is_empty()
            && ((t_words.len() >= q_words.len() && t_words[..q_words.len()] == q_words[..])
                || (q_words.len() >= t_words.len() && q_words[..t_words.len()] == t_words[..]));
        if word_prefix || nt.starts_with(&nq) || nq.starts_with(&nt) {
            return 550_000 + (ratio * 250_000.0) as i64;
        }
        if nt.contains(&nq) || nq.contains(&nt) {
            return 200_000 + (ratio * 200_000.0) as i64;
        }
    }
    if !q_words.is_empty() && !t_words.is_empty() {
        let hits = q_words.iter().filter(|w| t_words.contains(w)).count();
        if hits > 0 {
            let denom = q_words.len().max(t_words.len());
            return ((hits as f64 / denom as f64) * 180_000.0) as i64;
        }
    }
    0
}

/// Returns true if a cached `TitleMetadata` still plausibly belongs to `title` / `alt_titles`.
/// Used to auto-refresh stale cached entries that were previously matched to an unrelated book.
pub fn cached_meta_matches_title(meta: &TitleMetadata, title: &str, alt_titles: &[String]) -> bool {
    let queries = title_search_candidates(title, alt_titles);
    if queries.is_empty() {
        return true;
    }
    let mut meta_titles: Vec<&str> = Vec::new();
    if !meta.title.trim().is_empty() {
        meta_titles.push(meta.title.as_str());
    }
    if !meta.native_title.trim().is_empty() {
        meta_titles.push(meta.native_title.as_str());
    }
    for a in &meta.alt_titles {
        if !a.trim().is_empty() {
            meta_titles.push(a.as_str());
        }
    }
    if meta_titles.is_empty() {
        return false;
    }
    for q in &queries {
        for mt in &meta_titles {
            if title_str_similarity(q, mt) >= 450_000 {
                return true;
            }
        }
    }
    false
}

fn title_similarity_bonus(query: &str, m: &Value) -> i64 {
    if norm_cmp(query).is_empty() {
        return 0;
    }
    let mut best = 0i64;
    let mut titles: Vec<&str> = Vec::new();
    for k in ["userPreferred", "english", "romaji", "native"] {
        if let Some(t) = m["title"][k].as_str().filter(|s| !s.is_empty()) {
            titles.push(t);
        }
    }
    if let Some(syns) = m["synonyms"].as_array() {
        for s in syns {
            if let Some(t) = s.as_str().filter(|s| !s.is_empty()) {
                titles.push(t);
            }
        }
    }
    for t in titles {
        best = best.max(title_str_similarity(query, t));
        if best >= 1_000_000 {
            return best;
        }
    }
    best
}

fn has_novel_relation(m: &Value) -> bool {
    m["relations"]["edges"].as_array().is_some_and(|edges| {
        edges.iter().any(|e| {
            e["node"]["format"].as_str().is_some_and(|f| f.eq_ignore_ascii_case("NOVEL"))
                && e["node"]["id"].as_i64().is_some_and(|id| id > 0)
        })
    })
}

pub fn title_meta_req(
    media: Media,
    anilist_id: Option<i64>,
    mal_id: Option<i64>,
    title: &str,
    token: Option<&Token>,
) -> HttpRequest {
    let mt = anilist::json(anilist::media_word(media));
    let skip = match media {
        Media::Manga => ", format_not_in: [NOVEL]",
        Media::Novel => ", format_in: [NOVEL]",
        Media::Anime => "",
    };
    let adult_filter = if cfg!(feature = "appstore") { ", isAdult: false" } else { "" };
    if let Some(id) = anilist_id.filter(|n| *n > 0) {
        let q = format!("query ($id: Int, $type: MediaType) {{ Media(id: $id, type: $type) {{ {META_FIELDS} }} }}");
        anilist::post_opt(&q, &[("id", id.to_string()), ("type", mt)], token)
    } else if let Some(mid) = mal_id.filter(|n| *n > 0) {
        let q = format!("query ($idMal: Int, $type: MediaType) {{ Media(idMal: $idMal, type: $type) {{ {META_FIELDS} }} }}");
        anilist::post_opt(&q, &[("idMal", mid.to_string()), ("type", mt)], token)
    } else {
        let q = format!(
            "query ($search: String, $type: MediaType) {{ Page(page: 1, perPage: 10) {{ media(search: $search, type: $type, sort: [SEARCH_MATCH, POPULARITY_DESC]{skip}{adult_filter}) {{ format popularity {META_FIELDS} }} }} }}"
        );
        anilist::post_opt(&q, &[("search", anilist::json(title)), ("type", mt)], token)
    }
}

/// Unfiltered AniList `type: MANGA` search used as a fallback for Light Novels whose English title
/// only matches a Manga adaptation, allowing the worker to follow its `NOVEL` relation edge.
pub fn title_meta_req_unfiltered_manga(title: &str, token: Option<&Token>) -> HttpRequest {
    let adult_filter = if cfg!(feature = "appstore") { ", isAdult: false" } else { "" };
    let q = format!(
        "query ($search: String, $type: MediaType) {{ Page(page: 1, perPage: 10) {{ media(search: $search, type: $type, sort: [SEARCH_MATCH, POPULARITY_DESC]{adult_filter}) {{ format popularity {META_FIELDS} }} }} }}"
    );
    anilist::post_opt(&q, &[("search", anilist::json(title)), ("type", anilist::json("MANGA"))], token)
}

pub fn read_title_meta(body: &str, media: Media, now_ms: i64) -> Result<Option<TitleMetadata>, TrackError> {
    read_title_meta_for(body, media, now_ms, "")
}

pub fn read_title_meta_for(body: &str, media: Media, now_ms: i64, query: &str) -> Result<Option<TitleMetadata>, TrackError> {
    let v = match anilist::parse(body) {
        Ok(v) => v,
        Err(TrackError::NotFound) => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = if v["data"]["Media"].is_object() {
        &v["data"]["Media"]
    } else if let Some(arr) = v["data"]["Page"]["media"].as_array() {
        // Rank candidates by title similarity first (when searching by title), then format + popularity.
        let picked = arr
            .iter()
            .filter(|x| x.is_object())
            .max_by_key(|x| {
                let fmt = x["format"].as_str().unwrap_or("");
                let fmt_bonus: i64 = if media == Media::Novel {
                    match fmt {
                        "NOVEL" => 250_000,
                        "MANGA" if has_novel_relation(x) => 170_000,
                        "MANGA" => 20_000,
                        _ if has_novel_relation(x) => 150_000,
                        _ => 0,
                    }
                } else {
                    match fmt {
                        "TV" | "MANGA" => 100_000,
                        "MOVIE" | "ONE_SHOT" => 40_000,
                        "OVA" | "ONA" => 10_000,
                        _ => 0,
                    }
                };
                title_similarity_bonus(query, x) + fmt_bonus + x["popularity"].as_i64().unwrap_or(0)
            });
        match picked {
            Some(x) => x,
            None => return Ok(None),
        }
    } else {
        return Ok(None);
    };
    if m.is_null() || !m.is_object() {
        return Ok(None);
    }
    let Some(id) = m["id"].as_i64() else { return Ok(None) };
    let title = m["title"]["userPreferred"].as_str().unwrap_or("").to_string();
    let native_title = m["title"]["native"].as_str().unwrap_or("").trim().to_string();
    let alt_titles = anilist::parse_anilist_alt_titles(m, &title);
    let total_k = if media == Media::Anime { "episodes" } else { "chapters" };

    let mut studios: Vec<String> = Vec::new();
    if media == Media::Anime {
        if let Some(nodes) = m["studios"]["nodes"].as_array() {
            for s in nodes {
                if let Some(name) = s["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                    if !studios.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                        studios.push(name.to_string());
                    }
                }
            }
        }
    } else if let Some(edges) = m["staff"]["edges"].as_array() {
        for edge in edges {
            let role = edge["role"].as_str().unwrap_or("").to_ascii_lowercase();
            let relevant = role.contains("story") || role.contains("art") || role.contains("original creator") || role.contains("author");
            if !relevant && !studios.is_empty() {
                continue;
            }
            if let Some(name) = edge["node"]["name"]["full"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                if !studios.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                    studios.push(name.to_string());
                }
            }
            if studios.len() >= 3 {
                break;
            }
        }
    }

    let genres: Vec<String> = m["genres"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
                .take(8)
                .collect()
        })
        .unwrap_or_default();

    let mut characters = Vec::new();
    if let Some(edges) = m["characters"]["edges"].as_array() {
        for edge in edges {
            let node = &edge["node"];
            let Some(cid) = node["id"].as_i64() else { continue };
            let name = node["name"]["full"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let role = match edge["role"].as_str().unwrap_or("") {
                "MAIN" => "Main",
                "SUPPORTING" => "Supporting",
                _ => "",
            }
            .to_string();
            let image_url = node["image"]["medium"]
                .as_str()
                .or(node["image"]["large"].as_str())
                .unwrap_or("")
                .to_string();
            let voice_actor = if media == Media::Anime {
                edge["voiceActors"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|va| va["name"]["full"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string()
            } else {
                String::new()
            };
            characters.push(CharacterInfo { anilist_id: cid, name, role, image_url, voice_actor });
            if characters.len() >= 12 {
                break;
            }
        }
    }

    let mut relations = Vec::new();
    if let Some(edges) = m["relations"]["edges"].as_array() {
        for edge in edges {
            let node = &edge["node"];
            let Some(nid) = node["id"].as_i64() else { continue };
            let ntype = node["type"].as_str().unwrap_or("");
            if node["format"].as_str() == Some("MUSIC") {
                continue;
            }
            let r_media = if node["format"].as_str() == Some("NOVEL") {
                2u8
            } else {
                match ntype {
                    "ANIME" => 1u8,
                    "MANGA" => 0u8,
                    _ => continue,
                }
            };
            let ntitle = node["title"]["userPreferred"].as_str().unwrap_or("").to_string();
            if ntitle.is_empty() {
                continue;
            }
            relations.push(RelatedTitle {
                anilist_id: nid,
                title: ntitle,
                media: r_media,
                relation: parse_relation_label(edge["relationType"].as_str().unwrap_or("")),
                cover_url: node["coverImage"]["large"].as_str().unwrap_or("").to_string(),
                year: node["startDate"]["year"].as_i64().map(|y| y as i32),
            });
            if relations.len() >= 12 {
                break;
            }
        }
    }

    let mut recommendations = Vec::new();
    if let Some(nodes) = m["recommendations"]["nodes"].as_array() {
        for rec in nodes {
            let node = &rec["mediaRecommendation"];
            let Some(nid) = node["id"].as_i64() else { continue };
            let r_media = if node["format"].as_str() == Some("NOVEL") {
                2u8
            } else {
                match node["type"].as_str().unwrap_or("") {
                    "ANIME" => 1u8,
                    "MANGA" => 0u8,
                    _ => media_u8(media),
                }
            };
            let ntitle = node["title"]["userPreferred"].as_str().unwrap_or("").to_string();
            if ntitle.is_empty() {
                continue;
            }
            recommendations.push(RecommendedTitle {
                anilist_id: nid,
                title: ntitle,
                media: r_media,
                cover_url: node["coverImage"]["large"].as_str().unwrap_or("").to_string(),
                score: node["averageScore"].as_i64().map(|n| n as i32),
                year: node["startDate"]["year"].as_i64().map(|y| y as i32),
            });
            if recommendations.len() >= 10 {
                break;
            }
        }
    }

    let avg = m["averageScore"].as_i64().map(|n| n as i32).filter(|n| *n > 0);
    let mut scores = Vec::new();
    let al_kind = if media == Media::Anime { "anime" } else { "manga" };
    if let Some(s) = avg {
        scores.push(SiteScore {
            site: "AniList".into(),
            score_x100: s * 10,
            votes: None,
            rank: None,
            url: format!("https://anilist.co/{al_kind}/{id}"),
        });
    }
    let start_year = m["startDate"]["year"].as_i64().map(|y| y as i32).filter(|y| *y > 0);
    let season_year = m["seasonYear"].as_i64().map(|y| y as i32).filter(|y| *y > 0).or(start_year);

    Ok(Some(TitleMetadata {
        anilist_id: id,
        mal_id: m["idMal"].as_i64().filter(|n| *n > 0),
        title,
        native_title,
        alt_titles,
        banner_url: m["bannerImage"].as_str().unwrap_or("").to_string(),
        cover_url: m["coverImage"]["extraLarge"]
            .as_str()
            .or(m["coverImage"]["large"].as_str())
            .unwrap_or("")
            .to_string(),
        average_score: avg,
        format: format_word(m["format"].as_str().unwrap_or("")),
        season: format_season_label(m["season"].as_str().unwrap_or(""), season_year),
        start_year,
        total: m[total_k].as_i64().unwrap_or(0) as i32,
        volumes: m["volumes"].as_i64().unwrap_or(0) as i32,
        duration_mins: m["duration"].as_i64().unwrap_or(0) as i32,
        status: parse_status_label(m["status"].as_str().unwrap_or("")),
        popularity: m["popularity"].as_i64().filter(|n| *n > 0),
        favourites: m["favourites"].as_i64().filter(|n| *n > 0),
        studios,
        genres,
        description: clean_anilist_description(m["description"].as_str().unwrap_or("")),
        next_airing_ep: m["nextAiringEpisode"]["episode"].as_i64().map(|n| n as i32),
        next_airing_at: m["nextAiringEpisode"]["airingAt"].as_i64(),
        scores,
        scores_complete: false,
        characters,
        relations,
        recommendations,
        fetched_at: now_ms,
    }))
}

// ---- Multi-site public score builders & parsers (MyAnimeList, Kitsu, Shikimori, Bangumi, MangaBaka, MangaUpdates, Hikka) ----

fn score_x100_from_10(v: f64) -> Option<i32> {
    if v > 0.0 && v <= 10.05 { Some((v * 100.0).round() as i32) } else { None }
}

fn score_x100_from_100(v: f64) -> Option<i32> {
    if v > 0.0 && v <= 100.5 { Some((v * 10.0).round() as i32) } else { None }
}

fn norm_cmp(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn title_matches_loose(a: &str, b: &str) -> bool {
    let (na, nb) = (norm_cmp(a), norm_cmp(b));
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    na == nb || (na.len() >= 4 && nb.len() >= 4 && (na.contains(&nb) || nb.contains(&na)))
}

/// Official MyAnimeList v2 public metadata lookup using `X-MAL-CLIENT-ID` (no user login needed).
pub fn mal_score_req(media: Media, mal_id: i64, client_id: &str) -> HttpRequest {
    let kind = if media == Media::Anime { "anime" } else { "manga" };
    HttpRequest {
        method: "GET",
        url: format!("https://api.myanimelist.net/v2/{kind}/{mal_id}?fields=mean,num_scoring_users,rank"),
        headers: vec![
            ("X-MAL-CLIENT-ID".into(), client_id.to_string()),
            ("Accept".into(), "application/json".into()),
        ],
        body: None,
        ..Default::default()
    }
}

pub fn read_mal_score(body: &str) -> Option<SiteScore> {
    read_mal_score_for(Media::Anime, 0, body)
}

pub fn read_mal_score_for(media: Media, mal_id: i64, body: &str) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let score_x100 = v["mean"].as_f64().and_then(score_x100_from_10)?;
    let kind = if media == Media::Anime { "anime" } else { "manga" };
    let url = if mal_id > 0 { format!("https://myanimelist.net/{kind}/{mal_id}") } else { String::new() };
    Some(SiteScore {
        site: "MyAnimeList".into(),
        score_x100,
        votes: v["num_scoring_users"].as_i64().filter(|n| *n > 0),
        rank: v["rank"].as_i64().filter(|n| *n > 0).map(|n| n as i32),
        url,
    })
}

/// Kitsu public GraphQL exact lookup by AniList external mapping.
pub fn kitsu_score_req(media: Media, anilist_id: i64) -> HttpRequest {
    let (ext_site, ty) = if media == Media::Anime {
        ("ANILIST_ANIME", "Anime")
    } else {
        ("ANILIST_MANGA", "Manga")
    };
    let q = format!(
        "query($id: ID!) {{ lookupMapping(externalId: $id, externalSite: {ext_site}) {{ ... on {ty} {{ id slug averageRating }} }} }}"
    );
    HttpRequest {
        method: "POST",
        url: "https://kitsu.app/api/graphql".into(),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some(json!({ "query": q, "variables": { "id": anilist_id.to_string() } }).to_string()),
        ..Default::default()
    }
}

pub fn read_kitsu_score(body: &str) -> Option<SiteScore> {
    read_kitsu_score_for(Media::Anime, body)
}

pub fn read_kitsu_score_for(media: Media, body: &str) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let node = &v["data"]["lookupMapping"];
    let raw = node["averageRating"].as_f64().or_else(|| node["averageRating"].as_str()?.parse::<f64>().ok())?;
    let score_x100 = score_x100_from_100(raw)?;
    let kind = if media == Media::Anime { "anime" } else { "manga" };
    let slug = node["slug"].as_str().filter(|s| !s.is_empty()).or_else(|| node["id"].as_str().filter(|s| !s.is_empty()));
    let url = slug.map(|s| format!("https://kitsu.app/{kind}/{s}")).unwrap_or_default();
    Some(SiteScore { site: "Kitsu".into(), score_x100, votes: None, rank: None, url })
}

/// Shikimori public GraphQL exact lookup by MAL ID (Shikimori IDs equal MAL IDs).
pub fn shikimori_score_req(media: Media, mal_id: i64) -> HttpRequest {
    let field = if media == Media::Anime { "animes" } else { "mangas" };
    let q = format!("query($ids: String!) {{ {field}(ids: $ids, limit: 1) {{ id score url }} }}");
    HttpRequest {
        method: "POST",
        url: "https://shikimori.io/api/graphql".into(),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some(json!({ "query": q, "variables": { "ids": mal_id.to_string() } }).to_string()),
        ..Default::default()
    }
}

pub fn read_shikimori_score(media: Media, body: &str) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let field = if media == Media::Anime { "animes" } else { "mangas" };
    let row = v["data"][field].as_array()?.first()?;
    let score_x100 = row["score"].as_f64().and_then(score_x100_from_10)?;
    let url = row["url"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(|u| if u.starts_with("http") { u.to_string() } else { format!("https://shikimori.one/{}", u.trim_start_matches('/')) })
        .or_else(|| row["id"].as_str().filter(|s| !s.is_empty()).map(|id| format!("https://shikimori.one/{field}/{id}")))
        .unwrap_or_default();
    Some(SiteScore { site: "Shikimori".into(), score_x100, votes: None, rank: None, url })
}

/// Bangumi public subject search (prefers AniList's native Japanese title for accurate matching).
pub fn bangumi_score_req(media: Media, keyword: &str) -> HttpRequest {
    let st = if media == Media::Anime { 2 } else { 1 };
    let mut headers = vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())];
    if let Some(agent) = tracker(BANGUMI).and_then(|i| i.user_agent) {
        headers.push(("User-Agent".into(), agent.to_string()));
    }
    HttpRequest {
        method: "POST",
        url: "https://api.bgm.tv/v0/search/subjects?limit=3".into(),
        headers,
        body: Some(json!({ "keyword": keyword, "filter": { "type": [st] } }).to_string()),
        ..Default::default()
    }
}

pub fn read_bangumi_score(body: &str, native_title: &str, title: &str) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let rows = v["data"].as_array()?;
    let picked = rows.iter().find(|r| {
        let name = r["name"].as_str().unwrap_or("");
        let name_cn = r["name_cn"].as_str().unwrap_or("");
        (!native_title.is_empty() && (title_matches_loose(name, native_title) || title_matches_loose(name_cn, native_title)))
            || title_matches_loose(name, title)
            || title_matches_loose(name_cn, title)
    })?;
    let rating = &picked["rating"];
    let score_x100 = rating["score"].as_f64().and_then(score_x100_from_10)?;
    let votes = rating["total"].as_i64().filter(|n| *n > 0);
    let rank = rating["rank"].as_i64().filter(|n| *n > 0).map(|n| n as i32);
    let url = picked["id"].as_i64().filter(|n| *n > 0).map(|id| format!("https://bgm.tv/subject/{id}")).unwrap_or_default();
    Some(SiteScore { site: "Bangumi".into(), score_x100, votes, rank, url })
}

/// MangaBaka public exact lookup by AniList ID (Manga only): returns MangaBaka's score plus
/// aggregated source ratings (MangaUpdates, MyAnimeList, Kitsu, Shikimori).
pub fn mangabaka_scores_req(anilist_id: i64) -> HttpRequest {
    HttpRequest {
        method: "GET",
        url: format!("https://api.mangabaka.org/v1/source/anilist/{anilist_id}"),
        headers: vec![("Accept".into(), "application/json".into())],
        body: None,
        ..Default::default()
    }
}

fn json_id_str(v: &Value) -> Option<String> {
    if let Some(n) = v.as_i64().filter(|n| *n > 0) {
        Some(n.to_string())
    } else {
        v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
    }
}

pub fn read_mangabaka_scores(body: &str) -> Vec<SiteScore> {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let Some(s) = v["data"]["series"].as_array().and_then(|a| a.first()) else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(x100) = s["rating"].as_f64().and_then(score_x100_from_100) {
        let url = json_id_str(&s["id"]).map(|id| format!("https://mangabaka.org/{id}")).unwrap_or_default();
        out.push(SiteScore { site: "MangaBaka".into(), score_x100: x100, votes: None, rank: None, url });
    }
    let src = &s["source"];
    if let Some(x100) = src["manga_updates"]["rating"].as_f64().and_then(score_x100_from_10) {
        let url = json_id_str(&src["manga_updates"]["id"])
            .map(|id| {
                if id.chars().all(|c| c.is_ascii_digit()) {
                    format!("https://www.mangaupdates.com/series.html?id={id}")
                } else {
                    format!("https://www.mangaupdates.com/series/{id}")
                }
            })
            .unwrap_or_default();
        out.push(SiteScore { site: "MangaUpdates".into(), score_x100: x100, votes: None, rank: None, url });
    }
    if let Some(x100) = src["my_anime_list"]["rating"].as_f64().and_then(score_x100_from_10) {
        let url = json_id_str(&src["my_anime_list"]["id"]).map(|id| format!("https://myanimelist.net/manga/{id}")).unwrap_or_default();
        out.push(SiteScore { site: "MyAnimeList".into(), score_x100: x100, votes: None, rank: None, url });
    }
    if let Some(x100) = src["kitsu"]["rating"].as_f64().and_then(score_x100_from_10) {
        let url = json_id_str(&src["kitsu"]["id"]).map(|id| format!("https://kitsu.app/manga/{id}")).unwrap_or_default();
        out.push(SiteScore { site: "Kitsu".into(), score_x100: x100, votes: None, rank: None, url });
    }
    if let Some(x100) = src["shikimori"]["rating"].as_f64().and_then(score_x100_from_10) {
        let url = json_id_str(&src["shikimori"]["id"]).map(|id| format!("https://shikimori.one/mangas/{id}")).unwrap_or_default();
        out.push(SiteScore { site: "Shikimori".into(), score_x100: x100, votes: None, rank: None, url });
    }
    out
}

/// MangaUpdates public search fallback (Manga only).
pub fn mangaupdates_score_req(title: &str) -> HttpRequest {
    HttpRequest {
        method: "POST",
        url: "https://api.mangaupdates.com/v1/series/search".into(),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some(json!({ "search": title, "perpage": 5 }).to_string()),
        ..Default::default()
    }
}

pub fn read_mangaupdates_score(body: &str, title: &str) -> Option<SiteScore> {
    read_mangaupdates_score_for(body, title, Media::Manga)
}

pub fn read_mangaupdates_score_for(body: &str, title: &str, media: Media) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let rows = v["results"].as_array()?;
    let title_hit = |r: &&Value| {
        let t = html_decode(r["record"]["title"].as_str().unwrap_or(""));
        title_matches_loose(&t, title)
    };
    let is_novel = |r: &&Value| {
        r["record"]["type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("novel"))
    };
    let picked = if media == Media::Novel {
        rows.iter().find(|r| is_novel(r) && title_hit(r))
            .or_else(|| rows.iter().find(title_hit))
    } else {
        rows.iter().find(title_hit)
    }?;
    let rec = &picked["record"];
    let score_x100 = rec["bayesian_rating"].as_f64().and_then(score_x100_from_10)?;
    let votes = rec["rating_votes"].as_i64().filter(|n| *n > 0);
    let url = rec["url"]
        .as_str()
        .filter(|u| u.starts_with("http"))
        .map(str::to_string)
        .or_else(|| rec["series_id"].as_i64().filter(|n| *n > 0).map(|id| format!("https://www.mangaupdates.com/series.html?id={id}")))
        .unwrap_or_default();
    Some(SiteScore { site: "MangaUpdates".into(), score_x100, votes, rank: None, url })
}

/// Builds a rich `TitleMetadata` directly from MangaUpdates search results when a manga/manhwa/manhua/novel
/// is not indexed on AniList, so "More info" still shows ratings, cover, synopsis, format, year, and genres.
pub fn read_mangaupdates_fallback_meta(body: &str, candidates: &[String], now_ms: i64) -> Option<TitleMetadata> {
    read_mangaupdates_fallback_meta_for(body, candidates, Media::Manga, now_ms)
}

pub fn read_mangaupdates_fallback_meta_for(body: &str, candidates: &[String], media: Media, now_ms: i64) -> Option<TitleMetadata> {
    let v: Value = serde_json::from_str(body).ok()?;
    let rows = v["results"].as_array()?;
    let title_hit = |r: &&Value| {
        let rec_title = html_decode(r["record"]["title"].as_str().unwrap_or(""));
        let hit_title = html_decode(r["hit_title"].as_str().unwrap_or(""));
        candidates.iter().any(|q| title_matches_loose(&rec_title, q) || (!hit_title.is_empty() && title_matches_loose(&hit_title, q)))
    };
    let is_novel = |r: &&Value| {
        r["record"]["type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("novel"))
    };
    let picked = if media == Media::Novel {
        rows.iter().find(|r| is_novel(r) && title_hit(r))
            .or_else(|| rows.iter().find(title_hit))
    } else {
        rows.iter().find(title_hit)
    }?;
    let rec = &picked["record"];
    let title = html_decode(rec["title"].as_str().unwrap_or("")).trim().to_string();
    if title.is_empty() {
        return None;
    }
    let url = rec["url"]
        .as_str()
        .filter(|u| u.starts_with("http"))
        .map(str::to_string)
        .or_else(|| rec["series_id"].as_i64().filter(|n| *n > 0).map(|id| format!("https://www.mangaupdates.com/series.html?id={id}")))
        .unwrap_or_default();
    let mut scores = Vec::new();
    let avg_score = rec["bayesian_rating"].as_f64().and_then(score_x100_from_10).map(|x100| {
        let votes = rec["rating_votes"].as_i64().filter(|n| *n > 0);
        scores.push(SiteScore { site: "MangaUpdates".into(), score_x100: x100, votes, rank: None, url });
        (x100 + 5) / 10
    });
    let genres: Vec<String> = rec["genres"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g["genre"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let cover_url = rec["image"]["url"]["original"]
        .as_str()
        .or(rec["image"]["url"]["thumb"].as_str())
        .unwrap_or("")
        .to_string();
    let start_year = rec["year"]
        .as_str()
        .and_then(|y| y.trim().parse::<i32>().ok())
        .or_else(|| rec["year"].as_i64().map(|y| y as i32))
        .filter(|y| *y > 1900);
    let format = rec["type"].as_str().map(str::trim).unwrap_or("Manga").to_string();
    let description = clean_anilist_description(rec["description"].as_str().unwrap_or(""));
    let total = rec["latest_chapter"].as_i64().filter(|n| *n > 0).unwrap_or(0) as i32;
    Some(TitleMetadata {
        anilist_id: 0,
        mal_id: None,
        title,
        native_title: String::new(),
        alt_titles: Vec::new(),
        banner_url: String::new(),
        cover_url,
        average_score: avg_score,
        format,
        season: start_year.map(|y| y.to_string()).unwrap_or_default(),
        start_year,
        total,
        volumes: 0,
        duration_mins: 0,
        status: String::new(),
        popularity: None,
        favourites: None,
        studios: Vec::new(),
        genres,
        description,
        next_airing_ep: None,
        next_airing_at: None,
        scores,
        scores_complete: true,
        characters: Vec::new(),
        relations: Vec::new(),
        recommendations: Vec::new(),
        fetched_at: now_ms,
    })
}

/// Hikka public search matched strictly by MAL ID; uses Hikka's own native community score when present.
pub fn hikka_score_req(media: Media, title: &str) -> HttpRequest {
    let kind = if media == Media::Anime { "anime" } else { "manga" };
    HttpRequest {
        method: "POST",
        url: format!("https://api.hikka.io/{kind}?page=1&size=5"),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some(json!({ "query": title }).to_string()),
        ..Default::default()
    }
}

pub fn read_hikka_score(body: &str, mal_id: i64) -> Option<SiteScore> {
    read_hikka_score_for(Media::Anime, body, mal_id)
}

pub fn read_hikka_score_for(media: Media, body: &str, mal_id: i64) -> Option<SiteScore> {
    let v: Value = serde_json::from_str(body).ok()?;
    let rows = v["list"].as_array()?;
    let picked = rows.iter().find(|r| r["mal_id"].as_i64() == Some(mal_id))?;
    let votes = picked["native_scored_by"].as_i64().filter(|n| *n > 0)?;
    let score_x100 = picked["native_score"].as_f64().and_then(score_x100_from_10)?;
    let kind = if media == Media::Anime { "anime" } else { "manga" };
    let url = picked["slug"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|slug| format!("https://hikka.io/{kind}/{slug}"))
        .unwrap_or_default();
    Some(SiteScore { site: "Hikka".into(), score_x100, votes: Some(votes), rank: None, url })
}

fn site_score_order(site: &str) -> usize {
    match site {
        "MyAnimeList" => 0,
        "AniList" => 1,
        "Kitsu" => 2,
        "Shikimori" => 3,
        "Bangumi" => 4,
        "MangaUpdates" => 5,
        "MangaBaka" => 6,
        "Hikka" => 7,
        _ => 99,
    }
}

/// Merges site scores without duplicates, keeping richer entries (votes/rank) and preserving direct URLs.
pub fn merge_site_scores(target: &mut Vec<SiteScore>, incoming: Vec<SiteScore>) {
    for mut sc in incoming {
        if sc.score_x100 <= 0 {
            continue;
        }
        if let Some(cur) = target.iter_mut().find(|x| x.site.eq_ignore_ascii_case(&sc.site)) {
            let cur_rich = usize::from(cur.votes.is_some()) + usize::from(cur.rank.is_some());
            let new_rich = usize::from(sc.votes.is_some()) + usize::from(sc.rank.is_some());
            if new_rich > cur_rich {
                if sc.url.is_empty() && !cur.url.is_empty() {
                    sc.url = cur.url.clone();
                }
                *cur = sc;
            } else if cur.url.is_empty() && !sc.url.is_empty() {
                cur.url = sc.url;
            }
        } else {
            target.push(sc);
        }
    }
    target.sort_by_key(|s| site_score_order(&s.site));
}

// ---- #5: Browse Discovery Charts (AniList) ----

pub fn discover_req(
    kind: DiscoverKind,
    media: Media,
    page: u32,
    season: Option<(&str, i32)>,
    token: Option<&Token>,
) -> HttpRequest {
    let mt = anilist::json(anilist::media_word(media));
    let skip = match media {
        Media::Manga => ", format_not_in: [NOVEL]",
        Media::Novel => ", format_in: [NOVEL]",
        Media::Anime => "",
    };
    let fields = "id idMal title { userPreferred english } coverImage { large } averageScore startDate { year } format chapters episodes nextAiringEpisode { episode airingAt }";
    let p = page.max(1).to_string();
    let adult_filter = if cfg!(feature = "appstore") { ", isAdult: false" } else { "" };
    match (kind, media, season) {
        (DiscoverKind::Seasonal, Media::Anime, Some((s, y))) => {
            let q = format!(
                "query ($page: Int, $season: MediaSeason, $year: Int) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: ANIME, season: $season, seasonYear: $year, sort: POPULARITY_DESC{adult_filter}) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("season", anilist::json(s)), ("year", y.to_string())], token)
        }
        (DiscoverKind::Popular, _, _) => {
            let q = format!(
                "query ($page: Int, $type: MediaType) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: $type, sort: POPULARITY_DESC{skip}{adult_filter}) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("type", mt)], token)
        }
        (DiscoverKind::TopRated, _, _) => {
            let q = format!(
                "query ($page: Int, $type: MediaType) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: $type, sort: SCORE_DESC{skip}{adult_filter}) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("type", mt)], token)
        }
        _ => {
            let q = format!(
                "query ($page: Int, $type: MediaType) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: $type, sort: TRENDING_DESC{skip}{adult_filter}) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("type", mt)], token)
        }
    }
}

pub fn read_discover(body: &str, media: Media) -> Result<(Vec<DiscoverItem>, bool), TrackError> {
    let v = anilist::parse(body)?;
    let has_more = v["data"]["Page"]["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false);
    let list = v["data"]["Page"]["media"].as_array().map_or(&[][..], Vec::as_slice);
    let total_k = if media == Media::Anime { "episodes" } else { "chapters" };
    let m_u8 = media_u8(media);
    let mut out = Vec::with_capacity(list.len());
    for m in list {
        let Some(id) = m["id"].as_i64() else { continue };
        // For Light Novels, prefer English title when available so Discover cards are immediately
        // recognizable and tapping them matches English LNReader extensions cleanly.
        let title = if media == Media::Novel {
            m["title"]["english"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| m["title"]["userPreferred"].as_str().map(str::trim))
                .unwrap_or("")
                .to_string()
        } else {
            m["title"]["userPreferred"].as_str().unwrap_or("").to_string()
        };
        if title.is_empty() {
            continue;
        }
        out.push(DiscoverItem {
            anilist_id: id,
            mal_id: m["idMal"].as_i64().filter(|n| *n > 0),
            title,
            media: m_u8,
            cover_url: m["coverImage"]["large"].as_str().unwrap_or("").to_string(),
            score: m["averageScore"].as_i64().map(|n| n as i32),
            year: m["startDate"]["year"].as_i64().map(|y| y as i32),
            format: format_word(m["format"].as_str().unwrap_or("")),
            total: m[total_k].as_i64().unwrap_or(0) as i32,
            next_airing_ep: m["nextAiringEpisode"]["episode"].as_i64().map(|n| n as i32),
            next_airing_at: m["nextAiringEpisode"]["airingAt"].as_i64(),
        });
    }
    Ok((out, has_more))
}

// ---- Optional Edge Cache Proxy (`holo-meta-proxy`) request builders & parsers ----

/// Resolves the configured edge cache proxy `(base_url, optional_access_key)`.
/// Checks runtime `HOLO_META_PROXY_URL` first (for local/dev testing), then the build-time
/// `HOLO_META_PROXY_URL` baked in during release packaging. Returns `None` when unset or invalid.
pub fn meta_proxy_config() -> Option<(String, Option<String>)> {
    let raw_url = std::env::var("HOLO_META_PROXY_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| option_env!("HOLO_META_PROXY_URL").map(str::to_string))?;
    let clean = raw_url.trim().trim_end_matches('/');
    if !(clean.starts_with("https://") || clean.starts_with("http://")) {
        return None;
    }
    let key = std::env::var("HOLO_META_PROXY_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| option_env!("HOLO_META_PROXY_KEY").map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((clean.to_string(), key))
}

fn proxy_headers(key: Option<&str>) -> Vec<(String, String)> {
    let mut h = vec![("Accept".into(), "application/json".into())];
    if let Some(k) = key.filter(|s| !s.is_empty()) {
        h.push(("X-Holo-Key".into(), k.to_string()));
    }
    h
}

pub fn proxy_title_req(
    base: &str,
    key: Option<&str>,
    media: Media,
    anilist_id: Option<i64>,
    mal_id: Option<i64>,
    title: &str,
) -> HttpRequest {
    let m = match media {
        Media::Anime => "anime",
        Media::Novel => "novel",
        Media::Manga => "manga",
    };
    let mut url = format!("{}/v1/title?media={m}", base.trim_end_matches('/'));
    if let Some(al) = anilist_id.filter(|n| *n > 0) {
        url.push_str(&format!("&al={al}"));
    } else if let Some(mid) = mal_id.filter(|n| *n > 0) {
        url.push_str(&format!("&mal={mid}"));
    } else {
        let q: String = title.trim().chars().take(160).collect();
        url.push_str(&format!("&q={}", pct(&q)));
    }
    HttpRequest {
        method: "GET",
        url,
        headers: proxy_headers(key),
        body: None,
        via_source: None,
        timeout_s: Some(8),
    }
}

pub fn read_proxy_title(body: &str, now_ms: i64) -> Result<Option<TitleMetadata>, TrackError> {
    #[derive(Deserialize)]
    struct ProxyTitleReply {
        found: bool,
        meta: Option<TitleMetadata>,
    }
    let parsed: ProxyTitleReply =
        serde_json::from_str(body).map_err(|_| TrackError::Temporary("invalid proxy title reply".into()))?;
    if !parsed.found {
        return Ok(None);
    }
    let mut meta = parsed.meta.ok_or_else(|| TrackError::Temporary("missing proxy title payload".into()))?;
    if meta.anilist_id <= 0 {
        return Ok(None);
    }
    meta.scores_complete = true;
    if meta.fetched_at <= 0 {
        meta.fetched_at = now_ms;
    }
    Ok(Some(meta))
}

pub fn proxy_airing_req(base: &str, key: Option<&str>) -> HttpRequest {
    HttpRequest {
        method: "GET",
        url: format!("{}/v1/airing", base.trim_end_matches('/')),
        headers: proxy_headers(key),
        body: None,
        via_source: None,
        timeout_s: Some(6),
    }
}

pub fn read_proxy_airing(body: &str) -> Result<Vec<AiringEntry>, TrackError> {
    #[derive(Deserialize)]
    struct ProxyAiringReply {
        entries: Vec<AiringEntry>,
    }
    let parsed: ProxyAiringReply =
        serde_json::from_str(body).map_err(|_| TrackError::Temporary("invalid proxy airing reply".into()))?;
    Ok(parsed.entries)
}

pub fn proxy_discover_req(
    base: &str,
    key: Option<&str>,
    kind: DiscoverKind,
    media: Media,
    page: u32,
    season: Option<(&str, i32)>,
) -> HttpRequest {
    let m = match media {
        Media::Anime => "anime",
        Media::Novel => "novel",
        Media::Manga => "manga",
    };
    let k = match kind {
        DiscoverKind::Trending => "trending",
        DiscoverKind::Seasonal => "seasonal",
        DiscoverKind::Popular => "popular",
        DiscoverKind::TopRated => "top",
    };
    let mut url = format!("{}/v1/discover?media={m}&kind={k}&page={}", base.trim_end_matches('/'), page.max(1));
    if kind == DiscoverKind::Seasonal && media == Media::Anime {
        if let Some((s, y)) = season {
            url.push_str(&format!("&season={}&year={y}", pct(s)));
        }
    }
    HttpRequest {
        method: "GET",
        url,
        headers: proxy_headers(key),
        body: None,
        via_source: None,
        timeout_s: Some(6),
    }
}

pub fn read_proxy_discover(body: &str) -> Result<(Vec<DiscoverItem>, bool), TrackError> {
    #[derive(Deserialize)]
    struct ProxyDiscoverReply {
        items: Vec<DiscoverItem>,
        #[serde(default)]
        has_more: bool,
    }
    let parsed: ProxyDiscoverReply =
        serde_json::from_str(body).map_err(|_| TrackError::Temporary("invalid proxy discover reply".into()))?;
    Ok((parsed.items, parsed.has_more))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_anilist_requests_omit_authorization_header() {
        let req = discover_req(DiscoverKind::Trending, Media::Manga, 1, None, None);
        assert!(req.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")));
        let meta = title_meta_req(Media::Anime, Some(154587), None, "Frieren", None);
        assert!(meta.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")));
        let air = airing_schedule_req(1000, 2000, None);
        assert!(air.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")));
    }

    #[test]
    fn reads_anilist_title_metadata_relations_and_recs() {
        let body = r#"{
            "data": {
                "Media": {
                    "id": 118586,
                    "idMal": 126287,
                    "title": { "userPreferred": "Sousou no Frieren", "english": "Frieren: Beyond Journey's End", "romaji": "Sousou no Frieren", "native": "葬送のフリーレン" },
                    "synonyms": ["Frieren at the Funeral"],
                    "bannerImage": "https://s4.anilist.co/banner.jpg",
                    "coverImage": { "extraLarge": "https://s4.anilist.co/xl.jpg", "large": "https://s4.anilist.co/l.jpg" },
                    "averageScore": 87,
                    "chapters": 138,
                    "episodes": null,
                    "status": "RELEASING",
                    "nextAiringEpisode": { "episode": 9, "airingAt": 1800000000 },
                    "relations": {
                        "edges": [
                            { "relationType": "ADAPTATION", "node": { "id": 154587, "type": "ANIME", "format": "TV", "title": { "userPreferred": "Frieren Anime" }, "coverImage": { "large": "https://s4.anilist.co/a.jpg" }, "startDate": { "year": 2023 } } },
                            { "relationType": "SIDE_STORY", "node": { "id": 999, "type": "MANGA", "format": "NOVEL", "title": { "userPreferred": "Skip Novel" }, "coverImage": { "large": "" }, "startDate": { "year": 2024 } } }
                        ]
                    },
                    "recommendations": {
                        "nodes": [
                            { "mediaRecommendation": { "id": 86769, "type": "MANGA", "format": "MANGA", "title": { "userPreferred": "Dungeon Meshi" }, "coverImage": { "large": "https://s4.anilist.co/dm.jpg" }, "averageScore": 86, "startDate": { "year": 2014 } } }
                        ]
                    }
                }
            }
        }"#;
        let meta = read_title_meta(body, Media::Manga, 12345).unwrap().unwrap();
        assert_eq!(meta.anilist_id, 118586);
        assert_eq!(meta.mal_id, Some(126287));
        assert_eq!(meta.average_score, Some(87));
        assert_eq!(meta.total, 138);
        assert_eq!(meta.status, "Releasing");
        assert_eq!(meta.next_airing_ep, Some(9));
        assert!(meta.alt_titles.contains(&"Frieren: Beyond Journey's End".to_string()));
        assert!(meta.alt_titles.contains(&"Frieren at the Funeral".to_string()));
        assert_eq!(meta.relations.len(), 2);
        assert_eq!(meta.relations[0].relation, "Adaptation");
        assert_eq!(meta.relations[0].media, 1);
        assert_eq!(meta.relations[1].title, "Skip Novel");
        assert_eq!(meta.relations[1].media, 2);
        assert_eq!(meta.recommendations.len(), 1);
        assert_eq!(meta.recommendations[0].title, "Dungeon Meshi");
    }

    #[test]
    fn reads_anilist_user_list_and_airing_and_discover() {
        let list_body = r#"{"data":{"MediaListCollection":{"lists":[{"entries":[{"status":"CURRENT","progress":58,"scoreRaw":90,"media":{"id":118586,"idMal":126287,"title":{"userPreferred":"Sousou no Frieren","english":"Frieren"},"synonyms":[],"coverImage":{"large":"https://img/1.jpg"},"chapters":138,"format":"MANGA"}}]}]}}}"#;
        let items = read_user_list(ANILIST, Media::Manga, list_body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].progress, 58);
        assert_eq!(items[0].cross_ids.mal, Some(126287));
        assert_eq!(items[0].status_enum(), Some(Status::Reading));

        let air_body = r#"{"data":{"Page":{"airingSchedules":[{"airingAt":1800090000,"episode":12,"media":{"id":154587,"idMal":52991,"title":{"userPreferred":"Frieren"},"synonyms":[],"coverImage":{"large":"https://img/a.jpg"},"episodes":28,"averageScore":91,"format":"TV"}}]}}}"#;
        let air = read_airing_schedule(air_body).unwrap();
        assert_eq!(air.len(), 1);
        assert_eq!(air[0].episode, 12);
        assert_eq!(format_countdown(1800090000, 1800000000), "in 1d 1h");

        let disc_body = r#"{"data":{"Page":{"pageInfo":{"hasNextPage":true},"media":[{"id":154587,"idMal":52991,"title":{"userPreferred":"Frieren"},"coverImage":{"large":"https://img/a.jpg"},"averageScore":91,"startDate":{"year":2023},"format":"TV","episodes":28,"nextAiringEpisode":{"episode":12,"airingAt":1800090000}}]}}}"#;
        let (disc, more) = read_discover(disc_body, Media::Anime).unwrap();
        assert!(more);
        assert_eq!(disc.len(), 1);
        assert_eq!(disc[0].score, Some(91));
    }

    #[test]
    fn reads_multi_site_scores_and_characters_and_details() {
        let body = r#"{
            "data": {
                "Media": {
                    "id": 154587,
                    "idMal": 52991,
                    "title": { "userPreferred": "Sousou no Frieren", "english": "Frieren", "romaji": "Sousou no Frieren", "native": "葬送のフリーレン" },
                    "synonyms": [],
                    "bannerImage": "https://s4.anilist.co/b.jpg",
                    "coverImage": { "extraLarge": "https://s4.anilist.co/c.jpg" },
                    "averageScore": 90,
                    "format": "TV",
                    "season": "FALL",
                    "seasonYear": 2023,
                    "startDate": { "year": 2023 },
                    "episodes": 28,
                    "duration": 24,
                    "status": "FINISHED",
                    "popularity": 509141,
                    "favourites": 58444,
                    "genres": ["Adventure", "Drama", "Fantasy"],
                    "description": "After a <b>ten-year</b> quest.<br><i>New journey</i>.",
                    "studios": { "nodes": [{ "name": "MADHOUSE" }] },
                    "characters": {
                        "edges": [
                            { "role": "MAIN", "node": { "id": 176754, "name": { "full": "Frieren" }, "image": { "medium": "https://img/f.jpg" } }, "voiceActors": [{ "name": { "full": "Atsumi Tanezaki" } }] }
                        ]
                    },
                    "relations": { "edges": [] },
                    "recommendations": { "nodes": [] }
                }
            }
        }"#;
        let mut meta = read_title_meta(body, Media::Anime, 1000).unwrap().unwrap();
        assert_eq!(meta.native_title, "葬送のフリーレン");
        assert_eq!(meta.format, "TV");
        assert_eq!(meta.season, "Fall 2023");
        assert_eq!(meta.duration_mins, 24);
        assert_eq!(meta.studios, vec!["MADHOUSE"]);
        assert_eq!(meta.genres, vec!["Adventure", "Drama", "Fantasy"]);
        assert_eq!(meta.description, "After a ten-year quest.\nNew journey.");
        assert_eq!(meta.characters.len(), 1);
        assert_eq!(meta.characters[0].name, "Frieren");
        assert_eq!(meta.characters[0].role, "Main");
        assert_eq!(meta.characters[0].voice_actor, "Atsumi Tanezaki");
        assert_eq!(meta.scores.len(), 1);
        assert_eq!(meta.scores[0].display_score(), "9.0");

        let mal = read_mal_score(r#"{"mean":9.24,"num_scoring_users":961923,"rank":1}"#).unwrap();
        assert_eq!(mal.display_score(), "9.24");
        assert_eq!(mal.rank, Some(1));
        let kitsu = read_kitsu_score(r#"{"data":{"lookupMapping":{"id":"46474","averageRating":88.87}}}"#).unwrap();
        assert_eq!(kitsu.display_score(), "8.89");
        let shiki = read_shikimori_score(Media::Anime, r#"{"data":{"animes":[{"id":"52991","score":9.24}]}}"#).unwrap();
        assert_eq!(shiki.display_score(), "9.24");
        let bgm = read_bangumi_score(r#"{"data":[{"name":"葬送のフリーレン","rating":{"score":8.5,"total":37237,"rank":43}}]}"#, "葬送のフリーレン", "Sousou no Frieren").unwrap();
        assert_eq!(bgm.display_score(), "8.5");
        assert_eq!(bgm.votes, Some(37237));
        let mb = read_mangabaka_scores(r#"{"data":{"series":[{"rating":87.06,"source":{"manga_updates":{"rating":8.6},"my_anime_list":{"rating":8.87}}}]}}"#);
        assert_eq!(mb.len(), 3);
        let hikka = read_hikka_score(r#"{"list":[{"mal_id":52991,"native_score":9.1,"native_scored_by":210}]}"#, 52991).unwrap();
        assert_eq!(hikka.display_score(), "9.1");

        let mut incoming = vec![mal, kitsu, shiki, bgm, hikka];
        incoming.extend(mb);
        merge_site_scores(&mut meta.scores, incoming);
        let sites: Vec<&str> = meta.scores.iter().map(|s| s.site.as_str()).collect();
        assert_eq!(sites, vec!["MyAnimeList", "AniList", "Kitsu", "Shikimori", "Bangumi", "MangaUpdates", "MangaBaka", "Hikka"]);
        // Direct MAL entry with votes & rank wins over MangaBaka's plain MAL fallback.
        assert_eq!(meta.scores[0].votes, Some(961923));
    }

    #[test]
    fn proxy_requests_and_parsers_match_holo_meta_proxy_contract() {
        let tr = proxy_title_req("https://meta.example/", Some("k-1"), Media::Anime, Some(154587), None, "Frieren");
        assert_eq!(tr.url, "https://meta.example/v1/title?media=anime&al=154587");
        assert!(tr.headers.iter().any(|(k, v)| k == "X-Holo-Key" && v == "k-1"));
        assert_eq!(tr.timeout_s, Some(8));

        let qreq = proxy_title_req("https://meta.example", None, Media::Manga, None, None, "Berserk");
        assert_eq!(qreq.url, "https://meta.example/v1/title?media=manga&q=Berserk");
        assert!(!qreq.headers.iter().any(|(k, _)| k == "X-Holo-Key"));

        let dreq = proxy_discover_req("https://meta.example", None, DiscoverKind::Seasonal, Media::Anime, 2, Some(("FALL", 2026)));
        assert_eq!(dreq.url, "https://meta.example/v1/discover?media=anime&kind=seasonal&page=2&season=FALL&year=2026");

        let areq = proxy_airing_req("https://meta.example/", None);
        assert_eq!(areq.url, "https://meta.example/v1/airing");

        let miss = read_proxy_title(r#"{"found":false,"meta":null}"#, 5000).unwrap();
        assert!(miss.is_none());

        let hit_json = r#"{
            "found": true,
            "meta": {
                "anilist_id": 154587,
                "mal_id": 52991,
                "title": "Sousou no Frieren",
                "status": "Finished",
                "total": 28,
                "scores": [
                    {"site":"MyAnimeList","score_x100":924,"votes":962000,"rank":1},
                    {"site":"AniList","score_x100":900,"votes":null,"rank":null}
                ],
                "scores_complete": true,
                "characters": [],
                "relations": [],
                "recommendations": [],
                "fetched_at": 0
            }
        }"#;
        let parsed = read_proxy_title(hit_json, 9999).unwrap().unwrap();
        assert_eq!(parsed.anilist_id, 154587);
        assert_eq!(parsed.scores.len(), 2);
        assert!(parsed.scores_complete);
        assert_eq!(parsed.fetched_at, 9999);

        let (ditems, has_more) = read_proxy_discover(
            r#"{"items":[{"anilist_id":154587,"title":"Sousou no Frieren","media":1,"total":28}],"has_more":true}"#,
        )
        .unwrap();
        assert_eq!(ditems.len(), 1);
        assert!(has_more);

        let aitems = read_proxy_airing(
            r#"{"entries":[{"anilist_id":154587,"title":"Sousou no Frieren","episode":12,"airing_at":1800090000,"total_episodes":28}]}"#,
        )
        .unwrap();
        assert_eq!(aitems.len(), 1);
        assert_eq!(aitems[0].episode, 12);
    }

    #[test]
    fn cleans_manga_release_tags_extracts_alt_titles_and_builds_fallback_meta() {
        assert_eq!(clean_search_title("The Greatest Estate Developer (Official)"), "The Greatest Estate Developer");
        assert_eq!(clean_search_title("[Full Color] Solo Leveling (Manhwa) (2021)"), "Solo Leveling");
        assert_eq!(clean_search_title("One Piece (Digital Colored Comics)"), "One Piece");
        assert_eq!(clean_search_title("Omniscient Reader - Official"), "Omniscient Reader");

        let desc = "5 (8) View: 231,221 · Release: 2025 Alternative Names: - The Greatest Estate Designer - The World's Best Engineer\n\nA civil engineering student wakes up in a novel.";
        let alts = extract_alt_titles_from_description(desc);
        assert_eq!(alts, vec!["The Greatest Estate Designer", "The World's Best Engineer"]);

        let cands = title_search_candidates("The Greatest Estate Developer (Official)", &alts);
        assert_eq!(cands[0], "The Greatest Estate Developer");
        assert!(cands.iter().any(|c| c == "The Greatest Estate Designer"));

        // Exact title match beats unrelated higher-popularity candidate in AniList Page search.
        let page_json = r#"{
            "data": { "Page": { "media": [
                { "id": 1, "title": { "userPreferred": "Unrelated Mega Hit", "english": "Unrelated Mega Hit" }, "synonyms": [], "format": "MANGA", "popularity": 900000 },
                { "id": 140407, "title": { "userPreferred": "Yeokdaegeum Yeongji Seolgyesa", "english": "The Greatest Estate Developer" }, "synonyms": [], "format": "MANGA", "popularity": 75571, "averageScore": 87 }
            ] } }
        }"#;
        let picked = read_title_meta_for(page_json, Media::Manga, 1234, "The Greatest Estate Developer").unwrap().unwrap();
        assert_eq!(picked.anilist_id, 140407);
        assert_eq!(picked.scores[0].url, "https://anilist.co/manga/140407");

        // MangaUpdates fallback builds full metadata when AniList has no entry.
        let mu_body = r#"{
            "results": [{
                "hit_title": "The Greatest Estate Developer",
                "record": {
                    "series_id": 27180626786,
                    "title": "The Greatest Estate Developer",
                    "url": "https://www.mangaupdates.com/series/chin5uq/the-greatest-estate-developer",
                    "type": "Manhwa",
                    "year": "2021",
                    "description": "Civil engineering in a fantasy kingdom.",
                    "bayesian_rating": 9.13,
                    "rating_votes": 1159,
                    "genres": [{"genre": "Action"}, {"genre": "Comedy"}],
                    "image": {"url": {"original": "https://cdn.mangaupdates.com/image/i534063.jpg"}}
                }
            }]
        }"#;
        let mu = read_mangaupdates_fallback_meta(mu_body, &cands, 5555).unwrap();
        assert_eq!(mu.title, "The Greatest Estate Developer");
        assert_eq!(mu.format, "Manhwa");
        assert_eq!(mu.start_year, Some(2021));
        assert_eq!(mu.genres, vec!["Action", "Comedy"]);
        assert_eq!(mu.scores.len(), 1);
        assert_eq!(mu.scores[0].url, "https://www.mangaupdates.com/series/chin5uq/the-greatest-estate-developer");
        assert!(mu.scores_complete);
    }

    #[test]
    fn site_scores_carry_direct_urls_and_resolve_cached_fallbacks() {
        let mal = read_mal_score_for(Media::Anime, 52991, r#"{"mean":9.24,"num_scoring_users":961923,"rank":1}"#).unwrap();
        assert_eq!(mal.url, "https://myanimelist.net/anime/52991");
        let kitsu = read_kitsu_score_for(Media::Anime, r#"{"data":{"lookupMapping":{"id":"46474","slug":"sousou-no-frieren","averageRating":88.87}}}"#).unwrap();
        assert_eq!(kitsu.url, "https://kitsu.app/anime/sousou-no-frieren");
        let shiki = read_shikimori_score(Media::Anime, r#"{"data":{"animes":[{"id":"52991","score":9.24,"url":"/animes/52991-sousou-no-frieren"}]}}"#).unwrap();
        assert_eq!(shiki.url, "https://shikimori.one/animes/52991-sousou-no-frieren");
        let bgm = read_bangumi_score(r#"{"data":[{"id":400602,"name":"葬送のフリーレン","rating":{"score":8.5,"total":37237,"rank":43}}]}"#, "葬送のフリーレン", "Sousou no Frieren").unwrap();
        assert_eq!(bgm.url, "https://bgm.tv/subject/400602");
        let hikka = read_hikka_score_for(Media::Anime, r#"{"list":[{"mal_id":52991,"slug":"sousou-no-frieren-ab12","native_score":9.1,"native_scored_by":210}]}"#, 52991).unwrap();
        assert_eq!(hikka.url, "https://hikka.io/anime/sousou-no-frieren-ab12");

        // Cached entry with empty `url` still resolves cleanly via IDs or site search.
        let cached_al = SiteScore { site: "AniList".into(), score_x100: 900, votes: None, rank: None, url: String::new() };
        assert_eq!(cached_al.resolved_url(Media::Anime, 154587, Some(52991), "Frieren").as_deref(), Some("https://anilist.co/anime/154587"));
        let cached_mal = SiteScore { site: "MyAnimeList".into(), score_x100: 924, votes: None, rank: None, url: String::new() };
        assert_eq!(cached_mal.resolved_url(Media::Manga, 140407, Some(147272), "Estate").as_deref(), Some("https://myanimelist.net/manga/147272"));
        let cached_kitsu = SiteScore { site: "Kitsu".into(), score_x100: 880, votes: None, rank: None, url: String::new() };
        assert_eq!(cached_kitsu.resolved_url(Media::Anime, 154587, Some(52991), "Overgeared").as_deref(), Some("https://kitsu.app/explore/anime?text=Overgeared"));
    }

    #[test]
    fn novel_requests_filter_to_novel_and_rank_novel_above_manga() {
        let req = title_meta_req(Media::Novel, None, None, "Mushoku Tensei", None);
        assert!(req.body.as_deref().unwrap().contains("format_in: [NOVEL]"));
        let dreq = discover_req(DiscoverKind::Trending, Media::Novel, 1, None, None);
        assert!(dreq.body.as_deref().unwrap().contains("format_in: [NOVEL]"));
        let preq = proxy_title_req("https://meta.example", None, Media::Novel, None, None, "Overlord");
        assert!(preq.url.contains("media=novel"));

        let page_json = r#"{
            "data": { "Page": { "media": [
                { "id": 100, "title": { "userPreferred": "Mushoku Tensei" }, "synonyms": [], "format": "MANGA", "popularity": 90000 },
                { "id": 85470, "title": { "userPreferred": "Mushoku Tensei" }, "synonyms": [], "format": "NOVEL", "popularity": 50000, "volumes": 26, "averageScore": 85 }
            ] } }
        }"#;
        let picked = read_title_meta_for(page_json, Media::Novel, 1234, "Mushoku Tensei").unwrap().unwrap();
        assert_eq!(picked.anilist_id, 85470);
        assert_eq!(picked.format, "Novel");
        assert_eq!(picked.volumes, 26);

        let mu_body = r#"{
            "results": [
                { "hit_title": "Demo Title", "record": { "series_id": 1, "title": "Demo Title", "type": "Manga", "bayesian_rating": 7.5 } },
                { "hit_title": "Demo Title", "record": { "series_id": 2, "title": "Demo Title", "type": "Novel", "bayesian_rating": 8.4 } }
            ]
        }"#;
        let mu = read_mangaupdates_fallback_meta_for(mu_body, &["Demo Title".into()], Media::Novel, 99).unwrap();
        assert_eq!(mu.format, "Novel");
        assert_eq!(mu.scores[0].score_x100, 840);
    }

    #[test]
    fn novel_base_exact_synonym_beats_unrelated_suffix_and_discover_popular_uses_english() {
        // Real AniList response for "Please Leave Me Alone":
        // 186926 ("Koushaku-sama...", synonym "Your Grace, Please Leave Me Alone") must NOT beat
        // 151360 ("Douka Ore wo Houtte Oitekure", synonym "Please Leave Me Alone (For Some Reason...)")!
        let page_json = r#"{
            "data": { "Page": { "media": [
                {
                    "id": 186926, "format": "MANGA", "popularity": 529,
                    "title": { "romaji": "Koushaku-sama, Akusai no Watashi wa Mou Houtteoite Kudasai", "english": "Your Grace, Please Just Forget About This Wicked Wife!", "native": "公爵様、悪妻の私はもう放っておいてください", "userPreferred": "Koushaku-sama, Akusai no Watashi wa Mou Houtteoite Kudasai" },
                    "synonyms": ["Your Grace, Please Leave Me Alone", "Duke, please leave me alone as a bad wife."],
                    "relations": { "edges": [{ "relationType": "ADAPTATION", "node": { "id": 186927, "type": "MANGA", "format": "NOVEL", "title": { "userPreferred": "Koushaku-sama, Akusai no Watashi wa Mou Houtteoite Kudasai" } } }] }
                },
                {
                    "id": 151214, "format": "MANGA", "popularity": 28,
                    "title": { "romaji": "Yan Dong Xiansheng Bie Guolai", "userPreferred": "Yan Dong Xiansheng Bie Guolai" },
                    "synonyms": ["Please Leave Me Alone, Mr. Yan Dong!"],
                    "relations": { "edges": [] }
                },
                {
                    "id": 151360, "format": "MANGA", "popularity": 6595,
                    "title": { "romaji": "Douka Ore wo Houtte Oitekure: Naze ka Bocchi no Owatta Koukou Seikatsu wo Kanojo ga Kaeyou to Shitekuru", "english": "Let Me Be Single in Peace!", "userPreferred": "Douka Ore wo Houtte Oitekure: Naze ka Bocchi no Owatta Koukou Seikatsu wo Kanojo ga Kaeyou to Shitekuru" },
                    "synonyms": ["Please Leave Me Alone (For Some Reason, She Wants to Change a Lone Wolf's Helpless High School Life)", "Bochikano"],
                    "relations": { "edges": [{ "relationType": "ADAPTATION", "node": { "id": 142243, "type": "MANGA", "format": "NOVEL", "title": { "userPreferred": "Douka Ore wo Houtte Oitekure" } } }] }
                }
            ] } }
        }"#;
        let picked = read_title_meta_for(page_json, Media::Novel, 1234, "Please Leave Me Alone").unwrap().unwrap();
        assert_eq!(picked.anilist_id, 151360, "base-exact parenthetical synonym must beat unrelated suffix");
        assert!(picked.relations.iter().any(|r| r.media == 2 && r.anilist_id == 142243));

        // Cache validation rejects stale wrong Koushaku-sama cache and accepts Douka Ore with matched alt title.
        let wrong_cache = TitleMetadata {
            anilist_id: 186927,
            title: "Koushaku-sama, Akusai no Watashi wa Mou Houtteoite Kudasai".into(),
            native_title: "公爵様、悪妻の私はもう放っておいてください".into(),
            alt_titles: vec!["Your Grace, Please Just Forget About This Wicked Wife!".into()],
            ..Default::default()
        };
        assert!(!cached_meta_matches_title(&wrong_cache, "Please Leave Me Alone", &[]));
        let right_cache = TitleMetadata {
            anilist_id: 142243,
            title: "Douka Ore wo Houtte Oitekure".into(),
            alt_titles: vec!["Please Leave Me Alone".into()],
            ..Default::default()
        };
        assert!(cached_meta_matches_title(&right_cache, "Please Leave Me Alone", &[]));

        // Discover Popular for Novels uses POPULARITY_DESC + format_in: [NOVEL] and prefers English titles.
        let pop_req = discover_req(DiscoverKind::Popular, Media::Novel, 1, None, None);
        let body = pop_req.body.as_deref().unwrap();
        assert!(body.contains("sort: POPULARITY_DESC") && body.contains("format_in: [NOVEL]"));
        let disc_json = r#"{
            "data": { "Page": { "pageInfo": { "hasNextPage": true }, "media": [
                { "id": 99026, "idMal": 86769, "format": "NOVEL", "averageScore": 88, "title": { "userPreferred": "Kusuriya no Hitorigoto", "english": "The Apothecary Diaries" }, "coverImage": { "large": "https://img/a.jpg" } },
                { "id": 221719, "format": "NOVEL", "title": { "userPreferred": "Ao no Hako Epilogue", "english": null }, "coverImage": { "large": "https://img/b.jpg" } }
            ] } }
        }"#;
        let (items, has_more) = read_discover(disc_json, Media::Novel).unwrap();
        assert!(has_more);
        assert_eq!(items[0].title, "The Apothecary Diaries");
        assert_eq!(items[1].title, "Ao no Hako Epilogue");
    }

    #[test]
    fn extract_alt_titles_handles_multibyte_utf8_at_360_and_multiple_stops() {
        // Repro #1 (Kun Manga Online / MangaGeko): 3-byte Japanese 'か' straddling byte 360 (bytes 359..362).
        let pad_359 = "a".repeat(359);
        let desc_jp = format!("Alternative Names: {pad_359}か remaining text");
        let _ = extract_alt_titles_from_description(&desc_jp);

        // Repro #2 (Toonily): 3-byte Vietnamese 'ồ' straddling byte 360 (bytes 359..362).
        let desc_vi = format!("Alternative: First Alt / Second Alt / {pad_359}ồ trailing");
        let alts_vi = extract_alt_titles_from_description(&desc_vi);
        assert!(alts_vi.iter().any(|t| t == "First Alt"));
        assert!(alts_vi.iter().any(|t| t == "Second Alt"));

        // Repro #3: Earlier stop label ("Status:") appears BEFORE a later-checked label ("Author:")
        // — must not panic with out-of-bounds slice on the second stop label!
        let desc_multi_stop = "Alternative Titles: My Cool Manga / Ore no Manga Status: Ongoing Author: Some Author Views: 100";
        let alts_stop = extract_alt_titles_from_description(desc_multi_stop);
        assert_eq!(alts_stop, vec!["My Cool Manga".to_string(), "Ore no Manga".to_string()]);
    }
}
