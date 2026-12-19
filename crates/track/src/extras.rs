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
    pub total: i32,
    pub score: f32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub cross_ids: CrossIds,
}

impl RemoteListItem {
    pub fn media_enum(&self) -> Media {
        if self.media == 1 { Media::Anime } else { Media::Manga }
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

/// Rich third-party title metadata fetched from AniList (cached per manga_id in SQLite).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleMetadata {
    pub anilist_id: i64,
    #[serde(default)]
    pub mal_id: Option<i64>,
    pub title: String,
    #[serde(default)]
    pub alt_titles: Vec<String>,
    #[serde(default)]
    pub banner_url: String,
    #[serde(default)]
    pub cover_url: String,
    /// 0..=100 community score (e.g. 87 -> ★ 8.7).
    #[serde(default)]
    pub average_score: Option<i32>,
    pub total: i32,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub next_airing_ep: Option<i32>,
    /// Next episode airing timestamp in Unix seconds.
    #[serde(default)]
    pub next_airing_at: Option<i64>,
    #[serde(default)]
    pub relations: Vec<RelatedTitle>,
    #[serde(default)]
    pub recommendations: Vec<RecommendedTitle>,
    pub fetched_at: i64,
}

/// Discovery chart tab in Browse -> Discover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscoverKind {
    Trending,
    Seasonal,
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
                url: format!("https://api.myanimelist.net/v2/users/@me/{kind}list?fields={fields}&limit=500&nsfw=true&sort=list_updated_at"),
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

// ---- #4: Title Detail Enrichment (AniList) ----

const META_FIELDS: &str = "id idMal title { userPreferred romaji english native } synonyms bannerImage coverImage { extraLarge large } averageScore chapters episodes status nextAiringEpisode { episode airingAt } relations { edges { relationType node { id type format title { userPreferred } coverImage { large } startDate { year } } } } recommendations(page: 1, perPage: 10, sort: RATING_DESC) { nodes { mediaRecommendation { id type format title { userPreferred } coverImage { large } averageScore startDate { year } } } }";

pub fn title_meta_req(
    media: Media,
    anilist_id: Option<i64>,
    mal_id: Option<i64>,
    title: &str,
    token: Option<&Token>,
) -> HttpRequest {
    let mt = anilist::json(anilist::media_word(media));
    let skip = if media == Media::Manga { ", format_not_in: [NOVEL]" } else { "" };
    if let Some(id) = anilist_id.filter(|n| *n > 0) {
        let q = format!("query ($id: Int, $type: MediaType) {{ Media(id: $id, type: $type) {{ {META_FIELDS} }} }}");
        anilist::post_opt(&q, &[("id", id.to_string()), ("type", mt)], token)
    } else if let Some(mid) = mal_id.filter(|n| *n > 0) {
        let q = format!("query ($idMal: Int, $type: MediaType) {{ Media(idMal: $idMal, type: $type) {{ {META_FIELDS} }} }}");
        anilist::post_opt(&q, &[("idMal", mid.to_string()), ("type", mt)], token)
    } else {
        let q = format!(
            "query ($search: String, $type: MediaType) {{ Page(page: 1, perPage: 5) {{ media(search: $search, type: $type, sort: [SEARCH_MATCH, POPULARITY_DESC]{skip}) {{ format popularity {META_FIELDS} }} }} }}"
        );
        anilist::post_opt(&q, &[("search", anilist::json(title)), ("type", mt)], token)
    }
}

pub fn read_title_meta(body: &str, media: Media, now_ms: i64) -> Result<Option<TitleMetadata>, TrackError> {
    let v = match anilist::parse(body) {
        Ok(v) => v,
        Err(TrackError::NotFound) => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = if v["data"]["Media"].is_object() {
        &v["data"]["Media"]
    } else if let Some(arr) = v["data"]["Page"]["media"].as_array() {
        // Prefer main series formats (TV / MANGA / MOVIE) over mini-specials/OVAs when popularity is strong.
        let picked = arr
            .iter()
            .filter(|x| x.is_object())
            .max_by_key(|x| {
                let fmt = x["format"].as_str().unwrap_or("");
                let fmt_bonus: i64 = match fmt {
                    "TV" | "MANGA" => 100_000,
                    "MOVIE" | "ONE_SHOT" => 40_000,
                    "OVA" | "ONA" => 10_000,
                    _ => 0,
                };
                fmt_bonus + x["popularity"].as_i64().unwrap_or(0)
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
    let alt_titles = anilist::parse_anilist_alt_titles(m, &title);
    let total_k = if media == Media::Anime { "episodes" } else { "chapters" };

    let mut relations = Vec::new();
    if let Some(edges) = m["relations"]["edges"].as_array() {
        for edge in edges {
            let node = &edge["node"];
            let Some(nid) = node["id"].as_i64() else { continue };
            let ntype = node["type"].as_str().unwrap_or("");
            if node["format"].as_str() == Some("NOVEL") || node["format"].as_str() == Some("MUSIC") {
                continue;
            }
            let r_media = match ntype {
                "ANIME" => 1u8,
                "MANGA" => 0u8,
                _ => continue,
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
            if node["format"].as_str() == Some("NOVEL") {
                continue;
            }
            let r_media = match node["type"].as_str().unwrap_or("") {
                "ANIME" => 1u8,
                "MANGA" => 0u8,
                _ => media_u8(media),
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

    Ok(Some(TitleMetadata {
        anilist_id: id,
        mal_id: m["idMal"].as_i64().filter(|n| *n > 0),
        title,
        alt_titles,
        banner_url: m["bannerImage"].as_str().unwrap_or("").to_string(),
        cover_url: m["coverImage"]["extraLarge"]
            .as_str()
            .or(m["coverImage"]["large"].as_str())
            .unwrap_or("")
            .to_string(),
        average_score: m["averageScore"].as_i64().map(|n| n as i32),
        total: m[total_k].as_i64().unwrap_or(0) as i32,
        status: parse_status_label(m["status"].as_str().unwrap_or("")),
        next_airing_ep: m["nextAiringEpisode"]["episode"].as_i64().map(|n| n as i32),
        next_airing_at: m["nextAiringEpisode"]["airingAt"].as_i64(),
        relations,
        recommendations,
        fetched_at: now_ms,
    }))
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
    let skip = if media == Media::Manga { ", format_not_in: [NOVEL]" } else { "" };
    let fields = "id idMal title { userPreferred } coverImage { large } averageScore startDate { year } format chapters episodes nextAiringEpisode { episode airingAt }";
    let p = page.max(1).to_string();
    match (kind, media, season) {
        (DiscoverKind::Seasonal, Media::Anime, Some((s, y))) => {
            let q = format!(
                "query ($page: Int, $season: MediaSeason, $year: Int) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: ANIME, season: $season, seasonYear: $year, sort: POPULARITY_DESC) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("season", anilist::json(s)), ("year", y.to_string())], token)
        }
        (DiscoverKind::TopRated, _, _) => {
            let q = format!(
                "query ($page: Int, $type: MediaType) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: $type, sort: SCORE_DESC{skip}) {{ {fields} }} }} }}"
            );
            anilist::post_opt(&q, &[("page", p), ("type", mt)], token)
        }
        _ => {
            let q = format!(
                "query ($page: Int, $type: MediaType) {{ Page(page: $page, perPage: 24) {{ pageInfo {{ hasNextPage }} media(type: $type, sort: TRENDING_DESC{skip}) {{ {fields} }} }} }}"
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
        let title = m["title"]["userPreferred"].as_str().unwrap_or("").to_string();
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
        assert_eq!(meta.relations.len(), 1);
        assert_eq!(meta.relations[0].relation, "Adaptation");
        assert_eq!(meta.relations[0].media, 1);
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
}
