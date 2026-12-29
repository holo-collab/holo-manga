use crate::api::{Api, Me, Remote, day_noon_utc};
use crate::date::ymd;
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::Value;

/// AniList: one GraphQL address for everything, a bearer token on authenticated requests.
pub struct AniList;

pub(crate) const URL: &str = "https://graphql.anilist.co";

const MEDIA_FIELDS: &str = "id idMal title{userPreferred romaji english native} synonyms coverImage{large} format startDate{year} chapters episodes mediaListEntry{id}";
const ENTRY_FIELDS: &str = "id status progress scoreRaw: score(format: POINT_100) private startedAt{year month day} completedAt{year month day}";

pub(crate) fn media_word(m: Media) -> &'static str {
    match m {
        Media::Manga | Media::Novel => "MANGA",
        Media::Anime => "ANIME",
    }
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Reading => "CURRENT",
        Status::Completed => "COMPLETED",
        Status::OnHold => "PAUSED",
        Status::Dropped => "DROPPED",
        // Considering is MangaBaka's; no site here has it, so it reads as planned.
        Status::Planned | Status::Considering => "PLANNING",
        Status::Rereading => "REPEATING",
    }
}

pub(crate) fn status_from(s: &str) -> Option<Status> {
    Some(match s {
        "CURRENT" => Status::Reading,
        "COMPLETED" => Status::Completed,
        "PAUSED" => Status::OnHold,
        "DROPPED" => Status::Dropped,
        "PLANNING" => Status::Planned,
        "REPEATING" => Status::Rereading,
        _ => return None,
    })
}

pub(crate) fn json(v: &str) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "\"\"".into())
}

/// A request with its variables written in the order given, as raw JSON values.
/// When `t` is `None` or empty, omits `Authorization` so public GraphQL queries work unauthenticated.
pub(crate) fn post_opt(query: &str, vars: &[(&str, String)], t: Option<&Token>) -> HttpRequest {
    let vars: Vec<String> = vars.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    let mut headers = Vec::with_capacity(3);
    if let Some(tok) = t.filter(|tok| !tok.expose().is_empty()) {
        headers.push(("Authorization".into(), format!("Bearer {}", tok.expose())));
    }
    headers.push(("Content-Type".into(), "application/json".into()));
    headers.push(("Accept".into(), "application/json".into()));
    HttpRequest {
        method: "POST",
        url: URL.to_string(),
        headers,
        body: Some(format!("{{\"query\":{},\"variables\":{{{}}}}}", json(query), vars.join(","))),
        ..Default::default()
    }
}

fn post(query: &str, vars: &[(&str, String)], t: &Token) -> HttpRequest {
    post_opt(query, vars, Some(t))
}

/// Looks up an AniList entry by its MyAnimeList ID (for cross-tracker linking).
pub fn by_mal_id(mal_id: i64, m: Media, t: &Token) -> HttpRequest {
    let skip = match m {
        Media::Manga => ", format_not_in: [NOVEL]",
        Media::Novel => ", format_in: [NOVEL]",
        Media::Anime => "",
    };
    let q = format!(
        "query ($idMal: Int, $type: MediaType) {{ Page(perPage: 1) {{ media(idMal: $idMal, type: $type{skip}) {{ {MEDIA_FIELDS} }} }} }}"
    );
    post(&q, &[("idMal", mal_id.to_string()), ("type", json(media_word(m)))], t)
}

pub(crate) fn parse_anilist_alt_titles(x: &Value, primary: &str) -> Vec<String> {
    let mut raw = Vec::new();
    for k in ["english", "romaji", "native"] {
        if let Some(s) = x["title"][k].as_str() {
            raw.push(s.to_string());
        }
    }
    if let Some(syns) = x["synonyms"].as_array() {
        for s in syns {
            if let Some(t) = s.as_str() {
                raw.push(t.to_string());
            }
        }
    }
    dedup_alt_titles(primary, raw)
}

fn media_query(m: Media, by_id: bool) -> String {
    let skip = match m {
        Media::Manga => ", format_not_in: [NOVEL]",
        Media::Novel => ", format_in: [NOVEL]",
        Media::Anime => "",
    };
    let (declare, selector, per_page) = if by_id { ("$id: Int", "id: $id", 1) } else { ("$search: String", "search: $search", 50) };
    format!(
        "query ({declare}, $type: MediaType) {{ Page(perPage: {per_page}) {{ media({selector}, type: $type{skip}) {{ {MEDIA_FIELDS} }} }} }}"
    )
}

/// Trouble the site reports inside a reply that was otherwise delivered.
fn site_error(v: &Value) -> Option<TrackError> {
    let first = v.get("errors")?.as_array()?.first()?;
    let status = first.get("status").and_then(Value::as_u64).unwrap_or(0);
    Some(match status {
        401 | 403 => TrackError::SignedOut,
        404 => TrackError::NotFound,
        429 => TrackError::TooMany { wait_s: 60 },
        500..=599 => TrackError::Temporary("the site had a problem".into()),
        _ => TrackError::Permanent("the site refused the request".into()),
    })
}

pub(crate) fn parse(body: &str) -> Result<Value, TrackError> {
    let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    match site_error(&v) {
        Some(e) => Err(e),
        None => Ok(v),
    }
}

fn day_of(v: &Value) -> i64 {
    match (v["year"].as_i64(), v["month"].as_u64(), v["day"].as_u64()) {
        (Some(y), m, d) => day_noon_utc(y as i32, m.unwrap_or(1) as u32, d.unwrap_or(1) as u32),
        _ => 0,
    }
}

fn kind_word(format: &str, m: Media) -> String {
    match format {
        "" => match m {
            Media::Manga => "Manga",
            Media::Anime => "Anime",
            Media::Novel => "Novel",
        }
        .to_string(),
        "MANGA" => "Manga".into(),
        "TV" | "OVA" | "ONA" => format.to_string(),
        other => {
            let s = other.to_lowercase().replace('_', " ");
            let mut c = s.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        }
    }
}

fn read_entry_value(e: &Value, total: i32) -> ListEntry {
    ListEntry {
        entry_id: e["id"].as_i64().unwrap_or(0),
        progress: e["progress"].as_i64().unwrap_or(0) as i32,
        total,
        status: e["status"].as_str().and_then(status_from),
        score: e["scoreRaw"].as_f64().unwrap_or(0.0) as f32,
        start_ms: day_of(&e["startedAt"]),
        finish_ms: day_of(&e["completedAt"]),
        private: e["private"].as_bool().unwrap_or(false),
        ..Default::default()
    }
}

fn total_of(media: &Value, m: Media) -> i32 {
    let k = if m == Media::Anime { "episodes" } else { "chapters" };
    media[k].as_i64().unwrap_or(0) as i32
}

fn date_json(ms: i64, tz: i64) -> String {
    if ms == 0 {
        return "{\"year\":null,\"month\":null,\"day\":null}".into();
    }
    let (y, m, d) = ymd(ms, tz);
    format!("{{\"year\":{y},\"month\":{m},\"day\":{d}}}")
}

impl Api for AniList {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        post(&media_query(m, false), &[("search", json(q)), ("type", json(media_word(m)))], t)
    }

    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest {
        post(&media_query(m, true), &[("id", id.to_string()), ("type", json(media_word(m)))], t)
    }

    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        let list = v["data"]["Page"]["media"].as_array().cloned().unwrap_or_default();
        Ok(list
            .iter()
            .filter_map(|x| {
                let id = x["id"].as_i64()?;
                let title = x["title"]["userPreferred"].as_str().unwrap_or("").to_string();
                let alt_titles = parse_anilist_alt_titles(x, &title);
                let cross_ids = CrossIds {
                    anilist: Some(id),
                    mal: x["idMal"].as_i64().filter(|n| *n > 0),
                    ..Default::default()
                };
                Some(Found {
                    remote_id: id,
                    title,
                    cover_url: x["coverImage"]["large"].as_str().unwrap_or("").to_string(),
                    kind_word: kind_word(x["format"].as_str().unwrap_or(""), m),
                    year: x["startDate"]["year"].as_i64().map(|y| y as i32),
                    total: total_of(x, m),
                    url: self.entry_url(id, m),
                    on_list: !x["mediaListEntry"].is_null(),
                    alt_titles,
                    cross_ids,
                })
            })
            .collect())
    }

    fn get_entry(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest {
        let q = format!(
            "query ($id: Int, $type: MediaType) {{ Media(id: $id, type: $type) {{ id chapters episodes mediaListEntry {{ {ENTRY_FIELDS} }} }} }}"
        );
        post(&q, &[("id", r.id.to_string()), ("type", json(media_word(m)))], t)
    }

    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        let media = &v["data"]["Media"];
        let e = &media["mediaListEntry"];
        if e.is_null() {
            return Ok(None);
        }
        Ok(Some(read_entry_value(e, total_of(media, m))))
    }

    fn save(&self, r: &Remote, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let mut vars: Vec<(&str, String)> = Vec::new();
        // An entry that exists is saved by its own number; a new one by the title's.
        if r.entry_id != 0 {
            vars.push(("id", r.entry_id.to_string()));
        } else {
            vars.push(("mediaId", r.id.to_string()));
        }
        if let Some(p) = w.progress {
            vars.push(("progress", p.to_string()));
        }
        if let Some(s) = w.status {
            vars.push(("status", json(status_word(s))));
        }
        if let Some(s) = w.score {
            vars.push(("scoreRaw", (s.round() as i64).to_string()));
        }
        if let Some(p) = w.private {
            vars.push(("private", p.to_string()));
        }
        if let Some(ms) = w.start_ms {
            vars.push(("startedAt", date_json(ms, tz_offset_ms)));
        }
        if let Some(ms) = w.finish_ms {
            vars.push(("completedAt", date_json(ms, tz_offset_ms)));
        }
        let q = format!(
            "mutation ($id: Int, $mediaId: Int, $progress: Int, $status: MediaListStatus, $scoreRaw: Int, $private: Boolean, $startedAt: FuzzyDateInput, $completedAt: FuzzyDateInput) {{ SaveMediaListEntry(id: $id, mediaId: $mediaId, progress: $progress, status: $status, scoreRaw: $scoreRaw, private: $private, startedAt: $startedAt, completedAt: $completedAt) {{ {ENTRY_FIELDS} media {{ chapters episodes }} }} }}"
        );
        let _ = m;
        post(&q, &vars, t)
    }

    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError> {
        let v = parse(body)?;
        let e = &v["data"]["SaveMediaListEntry"];
        if e.is_null() {
            return Err(TrackError::Permanent("the reply held no list entry".into()));
        }
        Ok(read_entry_value(e, total_of(&e["media"], m)))
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        post(
            "mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }",
            &[("id", r.entry_id.to_string())],
            t,
        )
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        post("query { Viewer { id name mediaListOptions { scoreFormat } } }", &[], t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let viewer = &v["data"]["Viewer"];
        let name = viewer["name"].as_str().ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        // Mihon's fallback when the site does not say.
        let f = match viewer["mediaListOptions"]["scoreFormat"].as_str() {
            Some("POINT_100") => ScoreFormat::Point100,
            Some("POINT_10") => ScoreFormat::Point10,
            Some("POINT_5") => ScoreFormat::Point5,
            Some("POINT_3") => ScoreFormat::Point3,
            _ => ScoreFormat::Point10Decimal,
        };
        Ok(Me { name: name.to_string(), user: viewer["id"].as_i64().map(|i| i.to_string()).unwrap_or_default(), score: f })
    }

    fn entry_url(&self, remote_id: i64, m: Media) -> String {
        format!("https://anilist.co/{}/{remote_id}", if m == Media::Anime { "anime" } else { "manga" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::from_ymd;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn rm(id: i64, entry_id: i64) -> Remote<'static> {
        Remote { id, entry_id, ..Default::default() }
    }

    #[test]
    fn anilist_search_asks_for_manga_by_name() {
        let r = AniList.search("Frieren", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://graphql.anilist.co"));
        let b = r.body.unwrap();
        assert!(b.contains("\"search\":\"Frieren\"") && b.contains("MANGA"));
        assert!(r.headers.contains(&("Authorization".into(), "Bearer tok-1".into())));
        assert!(b.contains("NOVEL"), "novels are left out of manga search");
    }

    #[test]
    fn anilist_anime_search_asks_for_anime() {
        let b = AniList.search("Frieren", Media::Anime, &tok()).body.unwrap();
        assert!(b.contains("ANIME") && !b.contains("MANGA") && !b.contains("NOVEL"));
    }

    #[test]
    fn anilist_search_text_with_quotes_stays_one_value() {
        let b = AniList.search("a\"b\\c", Media::Manga, &tok()).body.unwrap();
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["variables"]["search"], "a\"b\\c");
    }

    #[test]
    fn anilist_reads_search_results() {
        let f = AniList.read_found(include_str!("../testdata/anilist_search_manga.json"), Media::Manga).unwrap();
        assert_eq!(f[0].remote_id, 1001);
        assert_eq!(f[0].title, "Sousou no Frieren");
        assert_eq!(f[0].kind_word, "Manga");
        assert_eq!(f[0].year, Some(2020));
        assert!(f[0].on_list);
        assert_eq!(f[0].total, 120);
        assert_eq!(f[0].url, "https://anilist.co/manga/1001");
        assert_eq!(f[1].total, 0);
        assert!(!f[1].on_list);
        assert_eq!((f[1].year, f[1].cover_url.as_str(), f[1].kind_word.as_str()), (None, "", "One shot"));
        let a = AniList.read_found(include_str!("../testdata/anilist_search_anime.json"), Media::Anime).unwrap();
        assert_eq!((a[0].total, a[0].kind_word.as_str(), a[0].url.as_str()), (28, "TV", "https://anilist.co/anime/1003"));
    }

    #[test]
    fn anilist_reads_a_list_entry_and_its_absence() {
        let e = AniList.read_entry(include_str!("../testdata/anilist_entry.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.entry_id, e.progress, e.total, e.status, e.score, e.private), (5001, 42, 120, Some(Status::Reading), 85.0, true));
        assert_eq!(crate::date::ymd(e.start_ms, 7 * 3_600_000), (2025, 3, 12));
        assert_eq!(crate::date::ymd(e.start_ms, -5 * 3_600_000), (2025, 3, 12));
        assert_eq!(e.finish_ms, 0);
        assert_eq!(AniList.read_entry(include_str!("../testdata/anilist_entry_none.json"), Media::Manga).unwrap(), None);
    }

    #[test]
    fn anilist_reads_what_a_save_answers() {
        let e = AniList.read_saved(include_str!("../testdata/anilist_saved.json"), Media::Manga).unwrap();
        assert_eq!((e.entry_id, e.progress, e.total), (5001, 43, 120));
        assert!(AniList.read_saved(r#"{"data":{"SaveMediaListEntry":null}}"#, Media::Manga).is_err());
    }

    #[test]
    fn anilist_save_sends_only_what_changed() {
        let r = AniList.save(&rm(1001, 5001), Media::Manga, &Write { progress: Some(43), ..Default::default() }, 0, &tok());
        let b = r.body.unwrap();
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["variables"], serde_json::json!({"id": 5001, "progress": 43}));
        assert!(b.contains("\"progress\":43") && !b.contains("\"status\""));
        assert!(!b.contains("tok-1"), "the token rides in the header only");
    }

    #[test]
    fn anilist_adds_a_new_entry_by_the_titles_number() {
        let w = Write { progress: Some(1), status: Some(Status::Rereading), private: Some(true), score: Some(85.0), ..Default::default() };
        let v: Value = serde_json::from_str(&AniList.save(&rm(1001, 0), Media::Manga, &w, 0, &tok()).body.unwrap()).unwrap();
        assert_eq!(v["variables"], serde_json::json!({"mediaId": 1001, "progress": 1, "status": "REPEATING", "scoreRaw": 85, "private": true}));
    }

    #[test]
    fn anilist_dates_are_the_local_day() {
        let tz = 7 * 3_600_000;
        let start = from_ymd(2025, 3, 11, 0) + 17 * 3_600_000 + 30 * 60_000;
        let w = Write { start_ms: Some(start), finish_ms: Some(0), ..Default::default() };
        let b = AniList.save(&rm(1001, 5001), Media::Manga, &w, tz, &tok()).body.unwrap();
        assert!(b.contains("\"year\":2025,\"month\":3,\"day\":12"), "{b}");
        assert!(b.contains("\"completedAt\":{\"year\":null,\"month\":null,\"day\":null}"), "{b}");
    }

    #[test]
    fn anilist_reads_the_viewer_and_score_format() {
        assert_eq!(
            AniList.read_whoami(include_str!("../testdata/anilist_viewer.json")).unwrap(),
            Me { name: "Holo Tester".into(), user: "2001".into(), score: ScoreFormat::Point10Decimal }
        );
        let five = r#"{"data":{"Viewer":{"name":"x","mediaListOptions":{"scoreFormat":"POINT_5"}}}}"#;
        assert_eq!(AniList.read_whoami(five).unwrap().score, ScoreFormat::Point5);
    }

    #[test]
    fn anilist_remove_and_entry_requests() {
        let b = AniList.remove(&rm(1001, 5001), Media::Manga, &tok()).body.unwrap();
        assert!(b.contains("DeleteMediaListEntry") && b.contains("\"id\":5001"));
        let b = AniList.get_entry(&rm(1001, 0), Media::Anime, &tok()).body.unwrap();
        assert!(b.contains("\"id\":1001") && b.contains("ANIME") && !b.contains("MANGA"));
        assert!(AniList.whoami(&tok()).body.unwrap().contains("Viewer"));
    }

    #[test]
    fn anilist_error_replies_sort() {
        let e = |s: u32| format!(r#"{{"errors":[{{"message":"x","status":{s}}}],"data":null}}"#);
        assert_eq!(AniList.read_found(&e(401), Media::Manga), Err(TrackError::SignedOut));
        assert_eq!(AniList.read_entry(&e(404), Media::Manga), Err(TrackError::NotFound));
        assert!(matches!(AniList.read_saved(&e(400), Media::Manga), Err(TrackError::Permanent(_))));
        assert!(matches!(AniList.read_whoami("not json"), Err(TrackError::Permanent(_))));
        // The reason never carries the site's own words (they can echo what was sent).
        let msg = r#"{"errors":[{"message":"bad tok-leak","status":400}]}"#;
        assert!(!format!("{:?}", AniList.read_found(msg, Media::Manga)).contains("tok-leak"));
    }

    #[test]
    fn anilist_id_search_finds_one_entry() {
        let b = AniList.by_id(1001, Media::Manga, &tok()).body.unwrap();
        assert!(b.contains("\"id\":1001"));
        assert_eq!(AniList.entry_url(5, Media::Anime), "https://anilist.co/anime/5");
    }
}
