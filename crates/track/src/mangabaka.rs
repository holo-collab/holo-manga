use crate::api::{Api, Me, Remote, day_noon_utc, pct};
use crate::date::ymd;
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Value, json};

/// MangaBaka: a REST service with a bearer token; library entries are kept by the title's number
/// and written whole.
pub struct MangaBaka;

const API: &str = "https://api.mangabaka.org/v1";

fn request(method: &'static str, url: String, body: Option<Value>, t: &Token) -> HttpRequest {
    let mut headers = vec![("Authorization".to_string(), format!("Bearer {}", t.expose())), ("Accept".to_string(), "application/json".to_string())];
    if body.is_some() {
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    HttpRequest { method, url, headers, body: body.map(|b| b.to_string()), ..Default::default() }
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

fn state_word(s: Status) -> &'static str {
    match s {
        Status::Reading => "reading",
        Status::Completed => "completed",
        Status::OnHold => "paused",
        Status::Dropped => "dropped",
        Status::Planned => "plan_to_read",
        Status::Rereading => "rereading",
        Status::Considering => "considering",
    }
}

fn state_from(w: &str) -> Option<Status> {
    Some(match w {
        "reading" => Status::Reading,
        "completed" => Status::Completed,
        "paused" => Status::OnHold,
        "dropped" => Status::Dropped,
        "plan_to_read" => Status::Planned,
        "rereading" => Status::Rereading,
        "considering" => Status::Considering,
        _ => return None,
    })
}

/// The languages MangaBaka's own guide prefers for a title, best first (Mihon extends it with Chinese).
const TITLE_LANGUAGES: [&str; 7] = ["en", "ja-Latn", "ja", "ko-Latn", "ko", "zh-Latn", "zh"];

/// The best title: the first language in the list that has one, and within it the primary one,
/// then an official one, then a native one.
fn best_title(item: &Value) -> String {
    let titles: &[Value] = item["titles"].as_array().map_or(&[], |a| a.as_slice());
    let rank = |t: &Value| {
        let has = |trait_: &str| t["traits"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(trait_)));
        if t["is_primary"].as_bool().unwrap_or(false) {
            0
        } else if has("official") {
            1
        } else if has("native") {
            2
        } else {
            3
        }
    };
    for lang in TITLE_LANGUAGES {
        let best = titles.iter().filter(|t| t["language"].as_str() == Some(lang)).min_by_key(|t| rank(t));
        if let Some(name) = best.and_then(|t| t["title"].as_str()) {
            return name.to_string();
        }
    }
    titles.first().and_then(|t| t["title"].as_str()).map_or_else(|| format!("ID: {}", item["id"]), str::to_string)
}

fn parse_source_id(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .or_else(|| v["id"].as_i64())
        .or_else(|| v["id"].as_str().and_then(|s| s.trim().parse().ok()))
        .filter(|id| *id > 0)
}

fn found_of(item: &Value) -> Option<Found> {
    let id = item["id"].as_i64()?;
    let kind = item["type"].as_str().unwrap_or("");
    let mut chars = kind.chars();
    let kind_word = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Manga".to_string(),
    };
    let title = best_title(item);
    let raw_alts: Vec<String> = item["titles"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t["title"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    let src = &item["source"];
    let cross_ids = CrossIds {
        anilist: parse_source_id(&src["anilist"]),
        mal: parse_source_id(&src["my_anime_list"]),
        kitsu: parse_source_id(&src["kitsu"]),
        mangaupdates: parse_source_id(&src["manga_updates"]),
        shikimori: parse_source_id(&src["shikimori"]),
    };
    Some(Found {
        remote_id: id,
        title,
        cover_url: item["cover"]["x250"]["x1"].as_str().unwrap_or("").to_string(),
        kind_word,
        year: item["published"]["start_date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        total: 0,
        url: MangaBaka.entry_url(id, Media::Manga),
        on_list: false,
        alt_titles,
        cross_ids,
    })
}

/// "2025-03-01" or "2025-03-01T00:00:00.000Z": the date part is the day, as a moment at noon UTC.
fn read_day(v: &Value) -> i64 {
    let Some(text) = v.as_str() else { return 0 };
    let mut parts = text.split('T').next().unwrap_or("").split('-');
    let (y, m, d) = (parts.next().and_then(|p| p.parse::<i32>().ok()), parts.next().and_then(|p| p.parse::<u32>().ok()), parts.next().and_then(|p| p.parse::<u32>().ok()));
    match (y, m, d) {
        (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d) => day_noon_utc(y, m, d),
        _ => 0,
    }
}

fn entry_of(v: &Value, series: Option<&Value>) -> Result<ListEntry, TrackError> {
    let d = &v["data"];
    let Some(state) = d["state"].as_str() else { return Err(TrackError::Permanent("the reply held no library entry".into())) };
    Ok(ListEntry {
        progress: d["progress_chapter"].as_f64().unwrap_or(0.0).floor() as i32,
        // Not known to be given by the site; 0 means "not known" everywhere.
        total: series.and_then(|s| s["data"]["total_chapters"].as_i64()).unwrap_or(0) as i32,
        status: state_from(state),
        score: d["rating"].as_f64().unwrap_or(0.0) as f32,
        start_ms: read_day(&d["start_date"]),
        finish_ms: read_day(&d["finish_date"]),
        private: d["is_private"].as_bool().unwrap_or(false),
        ..Default::default()
    })
}

/// "2025-03-12", the person's own day for a moment.
fn day_text(ms: i64, tz: i64) -> String {
    let (y, m, d) = ymd(ms, tz);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The body of a library write. A new entry (POST) leaves out what is empty, as Mihon does; a
/// held one (PUT) is the whole entry with nulls for what is empty.
fn library_body(r: &Remote, w: &Write, tz: i64) -> Value {
    let cur = r.current;
    let progress = w.progress.or(cur.map(|c| c.progress)).unwrap_or(0);
    let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if progress == 0 { Status::Planned } else { Status::Reading });
    let score = w.score.or(cur.map(|c| c.score)).unwrap_or(0.0).round().clamp(0.0, 100.0) as i64;
    let day = |asked: Option<i64>, held: Option<i64>| match asked.or(held) {
        Some(ms) if ms > 0 => json!(day_text(ms, tz)),
        _ => Value::Null,
    };
    let mut b = json!({
        "state": state_word(status),
        "is_private": w.private.or(cur.map(|c| c.private)).unwrap_or(false),
        "progress_chapter": if progress > 0 { json!(progress as f64) } else { Value::Null },
        "rating": if score > 0 { json!(score) } else { Value::Null },
        "start_date": day(w.start_ms, cur.map(|c| c.start_ms)),
        "finish_date": day(w.finish_ms, cur.map(|c| c.finish_ms)),
    });
    if cur.is_none() {
        if let Some(o) = b.as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
    }
    b
}

impl Api for MangaBaka {
    fn search(&self, q: &str, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/series/search?q={}&type_not=novel", pct(q)), None, t)
    }

    fn by_id(&self, id: i64, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/series/{id}"), None, t)
    }

    /// Reads a search (`data` is a list) or one title (`data` is the title).
    fn read_found(&self, body: &str, _m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["data"].as_array() {
            return Ok(list.iter().filter_map(found_of).collect());
        }
        Ok(found_of(&v["data"]).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/my/library/{}", r.id), None, t)
    }

    /// After the library item, the series itself.
    fn entry_more(&self, r: &Remote, _m: Media, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        (got.len() == 1).then(|| request("GET", format!("{API}/series/{}", r.id), None, t))
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        entry_of(&parse(body)?, None).map(Some)
    }

    fn read_entry_all(&self, got: &[HttpReply], _m: Media) -> Result<Option<ListEntry>, TrackError> {
        let Some(first) = got.first() else { return Err(TrackError::Permanent("the site gave no reply".into())) };
        // The series is read only for what it adds; a reply that is not one leaves the entry as it is.
        let series = got.get(1).filter(|r| (200..300).contains(&r.status)).and_then(|r| parse(&r.body).ok());
        entry_of(&parse(&first.body)?, series.as_ref()).map(Some)
    }

    fn save(&self, r: &Remote, _m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let method = if r.current.is_none() { "POST" } else { "PUT" };
        request(method, format!("{API}/my/library/{}", r.id), Some(library_body(r, w, tz_offset_ms)), t)
    }

    fn read_saved(&self, _body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        // The reply only says that it worked; `read_saved_all` builds the entry.
        Err(TrackError::Permanent("the reply held no library entry".into()))
    }

    /// The entry is what was asked on top of what the list held.
    fn read_saved_all(&self, _got: &[HttpReply], _m: Media, w: &Write, r: &Remote) -> Result<ListEntry, TrackError> {
        let cur = r.current;
        let b = library_body(r, w, 0);
        let day = |asked: Option<i64>, held: Option<i64>| asked.or(held).filter(|ms| *ms > 0).unwrap_or(0);
        Ok(ListEntry {
            progress: w.progress.or(cur.map(|c| c.progress)).unwrap_or(0),
            total: cur.map_or(0, |c| c.total),
            status: b["state"].as_str().and_then(state_from),
            score: b["rating"].as_i64().unwrap_or(0) as f32,
            start_ms: day(w.start_ms, cur.map(|c| c.start_ms)),
            finish_ms: day(w.finish_ms, cur.map(|c| c.finish_ms)),
            private: b["is_private"].as_bool().unwrap_or(false),
            ..Default::default()
        })
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("DELETE", format!("{API}/my/library/{}", r.id), None, t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/my/profile"), None, t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let d = &v["data"];
        let id = d["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        let score = match d["rating_steps"].as_i64() {
            Some(1) => ScoreFormat::Point100,
            Some(5) => ScoreFormat::Step5,
            Some(10) => ScoreFormat::Step10,
            Some(20) => ScoreFormat::Step20,
            Some(25) => ScoreFormat::Step25,
            _ => return Err(TrackError::Permanent("unknown score steps".into())),
        };
        let name = ["nickname", "preferred_username"].iter().find_map(|k| d[*k].as_str().filter(|n| !n.is_empty())).unwrap_or(id);
        Ok(Me { name: name.to_string(), user: id.to_string(), score })
    }

    fn entry_url(&self, remote_id: i64, _m: Media) -> String {
        format!("https://mangabaka.org/{remote_id}")
    }

    fn missing_is_404(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::Status;
    use serde_json::Value;

    const T0: i64 = 1_741_780_800_000;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }
    fn json(r: &HttpRequest) -> Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }
    fn reply(body: &str) -> HttpReply {
        HttpReply { status: 200, retry_after_s: None, body: body.to_string() }
    }
    fn held() -> ListEntry {
        ListEntry { progress: 42, status: Some(Status::Reading), score: 85.0, start_ms: T0 - 11 * 86_400_000, private: true, ..Default::default() }
    }

    #[test]
    fn mangabaka_reads_the_entry_and_its_title() {
        let r = Remote { id: 1001, ..Default::default() };
        let first = MangaBaka.get_entry(&r, Media::Manga, &tok());
        assert_eq!((first.method, first.url.as_str()), ("GET", "https://api.mangabaka.org/v1/my/library/1001"));
        assert!(first.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer tok-1"));
        assert!(MangaBaka.missing_is_404());
        let lib = reply(include_str!("../testdata/baka_library.json"));
        // The chain: the library item, then the series (for the title), then done.
        let next = MangaBaka.entry_more(&r, Media::Manga, std::slice::from_ref(&lib), &tok()).unwrap();
        assert_eq!((next.method, next.url.as_str()), ("GET", "https://api.mangabaka.org/v1/series/1001"));
        let both = [lib.clone(), reply(include_str!("../testdata/baka_series.json"))];
        assert!(MangaBaka.entry_more(&r, Media::Manga, &both, &tok()).is_none());
        let e = MangaBaka.read_entry_all(&both, Media::Manga).unwrap().unwrap();
        assert_eq!((e.status, e.progress, e.score, e.private), (Some(Status::Considering), 42, 85.0, true));
        assert_eq!((e.start_ms, e.finish_ms), (crate::api::day_noon_utc(2025, 3, 1), 0));
        // The library item alone reads too (the title is only a bonus).
        assert_eq!(MangaBaka.read_entry(&lib.body, Media::Manga).unwrap().unwrap().progress, 42);
        for (w, s) in [("reading", Status::Reading), ("completed", Status::Completed), ("paused", Status::OnHold), ("dropped", Status::Dropped), ("plan_to_read", Status::Planned), ("rereading", Status::Rereading), ("considering", Status::Considering)] {
            let b = format!("{{\"data\":{{\"state\":\"{w}\",\"is_private\":false,\"progress_chapter\":null,\"rating\":null,\"start_date\":null,\"finish_date\":null}}}}");
            let e = MangaBaka.read_entry(&b, Media::Manga).unwrap().unwrap();
            assert_eq!((e.status, e.progress, e.score), (Some(s), 0, 0.0), "{w}");
        }
        assert!(MangaBaka.read_entry("{}", Media::Manga).is_err());
    }

    #[test]
    fn mangabaka_writes_the_whole_entry() {
        let cur = held();
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), start_ms: Some(T0), ..Default::default() };
        let req = MangaBaka.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((req.method, req.url.as_str()), ("PUT", "https://api.mangabaka.org/v1/my/library/1001"));
        let b = json(&req);
        assert_eq!((b["state"].as_str(), b["is_private"].as_bool(), b["progress_chapter"].as_f64(), b["rating"].as_i64()), (Some("reading"), Some(true), Some(43.0), Some(85)));
        assert_eq!((b["start_date"].as_str(), b["finish_date"].is_null()), (Some("2025-03-12"), true), "{b}");
        // A change that clears: zero progress and score are null, a zero date is null.
        let w = Write { progress: Some(0), score: Some(0.0), start_ms: Some(0), ..Default::default() };
        let b = json(&MangaBaka.save(&r, Media::Manga, &w, 0, &tok()));
        assert!(b["progress_chapter"].is_null() && b["rating"].is_null() && b["start_date"].is_null(), "{b}");
        // Every status word.
        for (s, word) in [(Status::Completed, "completed"), (Status::OnHold, "paused"), (Status::Dropped, "dropped"), (Status::Planned, "plan_to_read"), (Status::Rereading, "rereading"), (Status::Considering, "considering")] {
            let b = json(&MangaBaka.save(&r, Media::Manga, &Write { status: Some(s), ..Default::default() }, 0, &tok()));
            assert_eq!(b["state"], word);
        }
        // The date is the person's own day: 23:30 UTC is already the next day seven hours ahead.
        let late = Write { finish_ms: Some(T0 + 11 * 3_600_000 + 30 * 60_000), ..Default::default() };
        assert_eq!(json(&MangaBaka.save(&r, Media::Manga, &late, 7 * 3_600_000, &tok()))["finish_date"], "2025-03-13");
        // A score is kept inside 0 to 100.
        assert_eq!(json(&MangaBaka.save(&r, Media::Manga, &Write { score: Some(140.0), ..Default::default() }, 0, &tok()))["rating"], 100);
    }

    #[test]
    fn a_new_mangabaka_entry_is_a_post_that_leaves_out_what_is_empty() {
        let r = Remote { id: 1001, ..Default::default() };
        let add = MangaBaka.save(&r, Media::Manga, &Write::default(), 0, &tok());
        assert_eq!((add.method, add.url.as_str()), ("POST", "https://api.mangabaka.org/v1/my/library/1001"));
        let b = json(&add);
        assert_eq!((b["state"].as_str(), b["is_private"].as_bool()), (Some("plan_to_read"), Some(false)));
        assert!(b.get("progress_chapter").is_none() && b.get("rating").is_none() && b.get("start_date").is_none(), "{b}");
        let b = json(&MangaBaka.save(&r, Media::Manga, &Write { progress: Some(3), ..Default::default() }, 0, &tok()));
        assert_eq!((b["state"].as_str(), b["progress_chapter"].as_f64()), (Some("reading"), Some(3.0)));
    }

    #[test]
    fn a_saved_mangabaka_entry_is_what_was_asked() {
        let cur = held();
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), status: Some(Status::Completed), ..Default::default() };
        let got = [HttpReply { status: 201, retry_after_s: None, body: r#"{"status":201,"data":true}"#.into() }];
        let e = MangaBaka.read_saved_all(&got, Media::Manga, &w, &r).unwrap();
        assert_eq!((e.progress, e.status, e.score, e.private), (43, Some(Status::Completed), 85.0, true));
        let rm = MangaBaka.remove(&r, Media::Manga, &tok());
        assert_eq!((rm.method, rm.url.as_str()), ("DELETE", "https://api.mangabaka.org/v1/my/library/1001"));
    }

    #[test]
    fn mangabaka_searches_and_finds_by_number() {
        let r = MangaBaka.search("Test Journey", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.mangabaka.org/v1/series/search?q=Test%20Journey&type_not=novel"));
        let by = MangaBaka.by_id(1001, Media::Manga, &tok());
        assert_eq!(by.url, "https://api.mangabaka.org/v1/series/1001");
        let found = MangaBaka.read_found(include_str!("../testdata/baka_search.json"), Media::Manga).unwrap();
        assert_eq!(found.len(), 2);
        let f = &found[0];
        // The English title wins, and within it the primary one.
        assert_eq!((f.remote_id, f.title.as_str(), f.year, f.kind_word.as_str(), f.url.as_str()), (1001, "Test Journey Alt", Some(2020), "Manga", "https://mangabaka.org/1001"));
        assert!(f.cover_url.ends_with("1001.jpg"));
        assert_eq!((found[1].title.as_str(), found[1].cover_url.as_str(), found[1].year, found[1].kind_word.as_str()), ("Hangul Only", "", None, "Manhwa"));
        // One title (the id search) reads the same.
        let one = MangaBaka.read_found(include_str!("../testdata/baka_series.json"), Media::Manga).unwrap();
        assert_eq!((one.len(), one[0].remote_id), (1, 1001));
    }

    #[test]
    fn mangabaka_score_steps_come_from_the_profile() {
        let w = MangaBaka.whoami(&tok());
        assert_eq!((w.method, w.url.as_str()), ("GET", "https://api.mangabaka.org/v1/my/profile"));
        let me = MangaBaka.read_whoami(include_str!("../testdata/baka_profile.json")).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str(), me.score), ("Holo Tester", "user-baka-1", ScoreFormat::Step20));
        let with = |steps: i64, extra: &str| format!("{{\"data\":{{\"id\":\"u\",\"rating_steps\":{steps}{extra}}}}}");
        for (n, f) in [(1, ScoreFormat::Point100), (5, ScoreFormat::Step5), (10, ScoreFormat::Step10), (20, ScoreFormat::Step20), (25, ScoreFormat::Step25)] {
            assert_eq!(MangaBaka.read_whoami(&with(n, "")).unwrap().score, f, "{n}");
        }
        assert!(matches!(MangaBaka.read_whoami(&with(7, "")), Err(TrackError::Permanent(_))), "an odd step is an error, as in Mihon");
        // The name: nickname, else the username, else the number.
        assert_eq!(MangaBaka.read_whoami(&with(5, ",\"preferred_username\":\"uname\"")).unwrap().name, "uname");
        assert_eq!(MangaBaka.read_whoami(&with(5, ",\"nickname\":\"nick\",\"preferred_username\":\"uname\"")).unwrap().name, "nick");
        assert_eq!(MangaBaka.read_whoami(&with(5, "")).unwrap().name, "u");
        assert_eq!(MangaBaka.entry_url(1001, Media::Manga), "https://mangabaka.org/1001");
    }
}
