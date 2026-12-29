use crate::api::{Api, Me, Remote, day_noon_utc, pct};
use crate::date::ymd;
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::Value;

/// MyAnimeList: a REST service, a bearer token on every request.
pub struct MyAnimeList;

const BASE: &str = "https://api.myanimelist.net/v2";

fn path(m: Media) -> &'static str {
    match m {
        Media::Manga | Media::Novel => "manga",
        Media::Anime => "anime",
    }
}

fn search_fields(m: Media) -> &'static str {
    match m {
        Media::Manga | Media::Novel => "id,title,alternative_titles,main_picture,media_type,start_date,num_chapters,my_list_status",
        Media::Anime => "id,title,alternative_titles,main_picture,media_type,start_date,num_episodes,my_list_status",
    }
}

fn status_word(s: Status, m: Media) -> &'static str {
    match (s, m) {
        (Status::Reading | Status::Rereading, Media::Manga | Media::Novel) => "reading",
        (Status::Reading | Status::Rereading, Media::Anime) => "watching",
        (Status::Completed, _) => "completed",
        (Status::OnHold, _) => "on_hold",
        (Status::Dropped, _) => "dropped",
        (Status::Planned | Status::Considering, Media::Manga | Media::Novel) => "plan_to_read",
        (Status::Planned | Status::Considering, Media::Anime) => "plan_to_watch",
    }
}

fn status_from(s: &str) -> Option<Status> {
    Some(match s {
        "reading" | "watching" => Status::Reading,
        "completed" => Status::Completed,
        "on_hold" => Status::OnHold,
        "dropped" => Status::Dropped,
        "plan_to_read" | "plan_to_watch" => Status::Planned,
        _ => return None,
    })
}

fn get(url: String, t: &Token) -> HttpRequest {
    HttpRequest {
        method: "GET",
        url,
        headers: vec![("Authorization".into(), format!("Bearer {}", t.expose())), ("Accept".into(), "application/json".into())],
        body: None,
        ..Default::default()
    }
}

/// Sorts what the site says inside a reply. Only its error word is read, never its sentence.
fn parse(body: &str) -> Result<Value, TrackError> {
    let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        return Err(match e {
            "invalid_token" | "invalid_grant" | "invalid_client" | "forbidden" => TrackError::SignedOut,
            "not_found" => TrackError::NotFound,
            "too_many_requests" => TrackError::TooMany { wait_s: 60 },
            "internal_server_error" | "service_unavailable" => TrackError::Temporary("the site had a problem".into()),
            // MyAnimeList lists titles in search that it will not let anyone add.
            "invalid_content" => TrackError::Permanent("the site does not accept this title".into()),
            _ => TrackError::Permanent("the site refused the request".into()),
        });
    }
    Ok(v)
}

/// "2025-03-12", "2025-03" or "2025" as a moment (see `day_noon_utc`); anything else is none.
fn read_day(s: &str) -> i64 {
    let mut parts = s.split('-');
    let y = parts.next().and_then(|p| p.parse::<i32>().ok());
    let m = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(1);
    let d = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(1);
    match y {
        Some(y) if (1..=12).contains(&m) && (1..=31).contains(&d) => day_noon_utc(y, m, d),
        _ => 0,
    }
}

fn status_entry(e: &Value, id: i64, m: Media, total: i32) -> ListEntry {
    let (read_key, again_key) = match m {
        Media::Manga | Media::Novel => ("num_chapters_read", "is_rereading"),
        Media::Anime => ("num_episodes_watched", "is_rewatching"),
    };
    // The reply and the update use different names for episodes watched.
    let progress = e[read_key].as_i64().or_else(|| e["num_watched_episodes"].as_i64()).unwrap_or(0) as i32;
    let status = if e[again_key].as_bool().unwrap_or(false) {
        Some(Status::Rereading)
    } else {
        e["status"].as_str().and_then(status_from)
    };
    ListEntry {
        // The site has no number of its own for an entry; the title's number stands in.
        entry_id: id,
        progress,
        total,
        status,
        score: e["score"].as_f64().unwrap_or(0.0) as f32,
        start_ms: e["start_date"].as_str().map_or(0, read_day),
        finish_ms: e["finish_date"].as_str().map_or(0, read_day),
        private: false,
        ..Default::default()
    }
}

fn total_of(v: &Value, m: Media) -> i32 {
    let k = if m == Media::Anime { "num_episodes" } else { "num_chapters" };
    v[k].as_i64().unwrap_or(0) as i32
}

fn kind_word(media_type: &str, m: Media) -> String {
    match media_type {
        "" => path(m).to_string(),
        "tv" | "ova" | "ona" => media_type.to_uppercase(),
        other => {
            let s = other.replace('_', " ");
            let mut c = s.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        }
    }
}

fn found_of(n: &Value, m: Media, api: &MyAnimeList) -> Option<Found> {
    let id = n["id"].as_i64()?;
    let title = n["title"].as_str().unwrap_or("").to_string();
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
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    Some(Found {
        remote_id: id,
        title,
        cover_url: n["main_picture"]["large"].as_str().or(n["main_picture"]["medium"].as_str()).unwrap_or("").to_string(),
        kind_word: kind_word(n["media_type"].as_str().unwrap_or(""), m),
        year: n["start_date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        total: total_of(n, m),
        url: api.entry_url(id, m),
        on_list: n.get("my_list_status").is_some_and(|s| !s.is_null()),
        alt_titles,
        cross_ids: CrossIds { mal: Some(id), ..Default::default() },
    })
}

fn form_date(ms: i64, tz: i64) -> String {
    if ms == 0 {
        return String::new();
    }
    let (y, m, d) = ymd(ms, tz);
    format!("{y:04}-{m:02}-{d:02}")
}

impl Api for MyAnimeList {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        // The site answers a question over 64 characters with an error.
        let q: String = q.chars().take(64).collect();
        let nsfw = if cfg!(feature = "appstore") { "" } else { "&nsfw=true" };
        get(format!("{BASE}/{}?q={}{nsfw}&limit=50&fields={}", path(m), pct(&q), search_fields(m)), t)
    }

    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest {
        get(format!("{BASE}/{}/{id}?fields={}", path(m), search_fields(m)), t)
    }

    /// Reads a search (`{"data":[{"node":..}]}`) or one title (`by_id`).
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["data"].as_array() {
            if m == Media::Novel {
                let novels: Vec<Found> = list
                    .iter()
                    .filter(|x| x["node"]["media_type"].as_str().is_some_and(|t| t.contains("novel") || t == "one_shot"))
                    .filter_map(|x| found_of(&x["node"], m, self))
                    .collect();
                if !novels.is_empty() {
                    return Ok(novels);
                }
                return Ok(list.iter().filter_map(|x| found_of(&x["node"], m, self)).collect());
            }
            return Ok(list
                .iter()
                .filter(|x| !(m == Media::Manga && x["node"]["media_type"].as_str().is_some_and(|t| t.contains("novel"))))
                .filter_map(|x| found_of(&x["node"], m, self))
                .collect());
        }
        Ok(found_of(&v, m, self).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest {
        let count = if m == Media::Anime { "num_episodes" } else { "num_chapters" };
        get(format!("{BASE}/{}/{}?fields={count},my_list_status{{start_date,finish_date}}", path(m), r.id), t)
    }

    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        let s = &v["my_list_status"];
        if s.is_null() {
            return Ok(None);
        }
        Ok(Some(status_entry(s, v["id"].as_i64().unwrap_or(0), m, total_of(&v, m))))
    }

    fn save(&self, r: &Remote, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let mut f: Vec<String> = Vec::new();
        if let Some(p) = w.progress {
            let k = if m == Media::Anime { "num_watched_episodes" } else { "num_chapters_read" };
            f.push(format!("{k}={p}"));
        }
        if let Some(s) = w.status {
            f.push(format!("status={}", status_word(s, m)));
            let k = if m == Media::Anime { "is_rewatching" } else { "is_rereading" };
            f.push(format!("{k}={}", s == Status::Rereading));
        }
        if let Some(s) = w.score {
            f.push(format!("score={}", s.round() as i64));
        }
        if let Some(ms) = w.start_ms {
            f.push(format!("start_date={}", form_date(ms, tz_offset_ms)));
        }
        if let Some(ms) = w.finish_ms {
            f.push(format!("finish_date={}", form_date(ms, tz_offset_ms)));
        }
        HttpRequest {
            method: "PUT",
            url: format!("{BASE}/{}/{}/my_list_status", path(m), r.id),
            headers: vec![
                ("Authorization".into(), format!("Bearer {}", t.expose())),
                ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
                ("Accept".into(), "application/json".into()),
            ],
            body: Some(f.join("&")),
            ..Default::default()
        }
    }

    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError> {
        let v = parse(body)?;
        if v["status"].is_null() {
            return Err(TrackError::Permanent("the reply held no list entry".into()));
        }
        // The reply to a save does not say which title or how long it is.
        Ok(status_entry(&v, 0, m, 0))
    }

    fn remove(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest {
        let mut req = get(format!("{BASE}/{}/{}/my_list_status", path(m), r.id), t);
        req.method = "DELETE";
        req
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        get(format!("{BASE}/users/@me"), t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let name = v["name"].as_str().ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        Ok(Me { name: name.to_string(), user: v["id"].as_i64().map(|i| i.to_string()).unwrap_or_default(), score: ScoreFormat::Mal10 })
    }

    fn entry_url(&self, remote_id: i64, m: Media) -> String {
        format!("https://myanimelist.net/{}/{remote_id}", path(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::from_ymd;
    use crate::error::sort_reply;
    use crate::http::HttpReply;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn rm(id: i64) -> Remote<'static> {
        Remote { id, ..Default::default() }
    }

    #[test]
    fn mal_search_uses_the_v2_address() {
        let r = MyAnimeList.search("Frieren", Media::Manga, &tok());
        assert_eq!(r.method, "GET");
        assert!(r.url.starts_with("https://api.myanimelist.net/v2/manga?q=Frieren"), "{}", r.url);
        assert!(r.headers.contains(&("Authorization".into(), "Bearer tok-1".into())));
        assert!(MyAnimeList.search("x", Media::Anime, &tok()).url.contains("/v2/anime?q=x"));
    }

    #[test]
    fn mal_search_text_is_encoded_and_cut_at_sixty_four() {
        let r = MyAnimeList.search("a b&c=d", Media::Manga, &tok());
        assert!(r.url.contains("q=a%20b%26c%3Dd&"), "{}", r.url);
        let long = "x".repeat(100);
        let r = MyAnimeList.search(&long, Media::Manga, &tok());
        assert!(r.url.contains(&format!("q={}&", "x".repeat(64))));
    }

    #[test]
    fn mal_reads_search_results_and_leaves_novels_out_of_manga() {
        let f = MyAnimeList.read_found(include_str!("../testdata/mal_search_manga.json"), Media::Manga).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].remote_id, f[0].title.as_str(), f[0].kind_word.as_str(), f[0].year), (1001, "Sousou no Frieren", "Manga", Some(2020)));
        assert_eq!(f[0].cover_url, "https://example.test/l/1001.jpg");
        assert!(f[0].on_list && !f[1].on_list);
        assert_eq!((f[1].remote_id, f[1].kind_word.as_str(), f[1].total, f[1].cover_url.as_str()), (1004, "One shot", 1, ""));
        assert_eq!(f[0].url, "https://myanimelist.net/manga/1001");
        let a = MyAnimeList.read_found(include_str!("../testdata/mal_search_anime.json"), Media::Anime).unwrap();
        assert_eq!((a[0].total, a[0].kind_word.as_str(), a[0].url.as_str()), (28, "TV", "https://myanimelist.net/anime/1003"));
    }

    #[test]
    fn mal_anime_progress_is_watched_episodes() {
        let r = MyAnimeList.save(&rm(1001), Media::Anime, &Write { progress: Some(12), status: Some(Status::Reading), ..Default::default() }, 0, &tok());
        assert_eq!((r.method, r.url.as_str()), ("PUT", "https://api.myanimelist.net/v2/anime/1001/my_list_status"));
        let b = r.body.unwrap();
        assert!(b.contains("num_watched_episodes=12") && b.contains("status=watching"), "{b}");
        assert!(!b.contains("tok-1"));
    }

    #[test]
    fn mal_rereading_is_reading_with_a_flag() {
        let w = Write { status: Some(Status::Rereading), ..Default::default() };
        let b = MyAnimeList.save(&rm(1), Media::Manga, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("status=reading") && b.contains("is_rereading=true"), "{b}");
        let b = MyAnimeList.save(&rm(1), Media::Anime, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("status=watching") && b.contains("is_rewatching=true"), "{b}");
        let w = Write { status: Some(Status::Planned), ..Default::default() };
        let b = MyAnimeList.save(&rm(1), Media::Manga, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("status=plan_to_read") && b.contains("is_rereading=false"), "{b}");
    }

    #[test]
    fn mal_save_sends_only_what_changed_and_dates_as_the_local_day() {
        let b = MyAnimeList.save(&rm(1), Media::Manga, &Write { progress: Some(5), ..Default::default() }, 0, &tok()).body.unwrap();
        assert_eq!(b, "num_chapters_read=5");
        let tz = 7 * 3_600_000;
        let start = from_ymd(2025, 3, 11, 0) + 17 * 3_600_000 + 30 * 60_000;
        let w = Write { start_ms: Some(start), finish_ms: Some(0), score: Some(8.0), ..Default::default() };
        let b = MyAnimeList.save(&rm(1), Media::Manga, &w, tz, &tok()).body.unwrap();
        assert_eq!(b, "score=8&start_date=2025-03-12&finish_date=");
    }

    #[test]
    fn mal_reads_entries_both_kinds() {
        let e = MyAnimeList.read_entry(include_str!("../testdata/mal_entry_manga.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status, e.score), (42, 120, Some(Status::Reading), 8.0));
        assert_eq!(crate::date::ymd(e.start_ms, 7 * 3_600_000), (2025, 3, 12));
        assert_eq!(e.finish_ms, 0);
        let a = MyAnimeList.read_entry(include_str!("../testdata/mal_entry_anime.json"), Media::Anime).unwrap().unwrap();
        assert_eq!((a.progress, a.total, a.status), (12, 28, Some(Status::Reading)));
        assert_eq!(crate::date::ymd(a.start_ms, 0), (2025, 3, 1), "a month alone is its first day");
        assert_eq!(MyAnimeList.read_entry(include_str!("../testdata/mal_entry_none.json"), Media::Manga).unwrap(), None);
    }

    #[test]
    fn mal_reads_rereading_and_a_saved_entry() {
        let again = r#"{"id":1,"num_chapters":5,"my_list_status":{"status":"completed","score":0,"num_chapters_read":5,"is_rereading":true}}"#;
        assert_eq!(MyAnimeList.read_entry(again, Media::Manga).unwrap().unwrap().status, Some(Status::Rereading));
        let s = MyAnimeList.read_saved(include_str!("../testdata/mal_saved_manga.json"), Media::Manga).unwrap();
        assert_eq!((s.progress, s.status, s.score), (43, Some(Status::Reading), 8.0));
        assert!(MyAnimeList.read_saved("{}", Media::Manga).is_err());
    }

    #[test]
    fn mal_reads_who_i_am() {
        assert_eq!(MyAnimeList.read_whoami(include_str!("../testdata/mal_me.json")).unwrap(), Me { name: "Holo Tester".into(), user: "3001".into(), score: ScoreFormat::Mal10 });
        let r = MyAnimeList.whoami(&tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.myanimelist.net/v2/users/@me"));
    }

    #[test]
    fn mal_remove_and_entry_requests() {
        let r = MyAnimeList.remove(&rm(1001), Media::Anime, &tok());
        assert_eq!((r.method, r.url.as_str()), ("DELETE", "https://api.myanimelist.net/v2/anime/1001/my_list_status"));
        let r = MyAnimeList.get_entry(&rm(1001), Media::Manga, &tok());
        assert!(r.url.starts_with("https://api.myanimelist.net/v2/manga/1001?fields=num_chapters,my_list_status{start_date,finish_date}"), "{}", r.url);
    }

    #[test]
    fn error_replies_sort_for_both() {
        let reply = HttpReply { status: 404, retry_after_s: None, body: r#"{"error":"not_found"}"#.into() };
        assert_eq!(sort_reply(&reply), Err(TrackError::NotFound));
        let bad = r#"{"error":"invalid_token","message":"tok-leak"}"#;
        assert_eq!(MyAnimeList.read_entry(bad, Media::Manga), Err(TrackError::SignedOut));
        assert_eq!(MyAnimeList.read_entry(r#"{"error":"not_found"}"#, Media::Manga), Err(TrackError::NotFound));
        let c = r#"{"message":"Invalid content","error":"invalid_content"}"#;
        assert!(matches!(MyAnimeList.read_saved(c, Media::Manga), Err(TrackError::Permanent(_))));
        assert!(!format!("{:?}", MyAnimeList.read_found(bad, Media::Manga)).contains("tok-leak"));
        let a = crate::anilist::AniList;
        assert_eq!(a.read_found(r#"{"errors":[{"message":"Invalid token","status":401}]}"#, Media::Manga), Err(TrackError::SignedOut));
    }

    #[test]
    fn id_search_finds_one_entry() {
        let r = MyAnimeList.by_id(1001, Media::Manga, &tok());
        assert!(r.url.starts_with("https://api.myanimelist.net/v2/manga/1001?fields="), "{}", r.url);
        let one = r#"{"id":1001,"title":"Sousou no Frieren","media_type":"manga","num_chapters":0}"#;
        let f = MyAnimeList.read_found(one, Media::Manga).unwrap();
        assert_eq!((f.len(), f[0].remote_id), (1, 1001));
        assert_eq!(MyAnimeList.entry_url(5, Media::Anime), "https://myanimelist.net/anime/5");
    }
}
