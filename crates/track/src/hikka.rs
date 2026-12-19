use crate::api::{Api, Me, Remote};
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::ids::hikka_id;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Value, json};

/// Hikka: titles are named by a slug that sits in the link's address, and every request sends
/// the token in an `auth` header. A change is one PUT with the whole entry.
pub struct Hikka;

const API: &str = "https://api.hikka.io";
const SITE: &str = "https://hikka.io";

fn headers(t: &Token, with_body: bool) -> Vec<(String, String)> {
    let mut h = vec![("auth".to_string(), t.expose().to_string()), ("accept".to_string(), "application/json".to_string())];
    if with_body {
        h.push(("content-type".to_string(), "application/json".to_string()));
    }
    h
}

fn request(method: &'static str, url: String, body: Option<Value>, t: &Token) -> HttpRequest {
    HttpRequest { method, url, headers: headers(t, body.is_some()), body: body.map(|b| b.to_string()), ..Default::default() }
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

/// The title's name on the site, from the link's address (`https://hikka.io/manga/<slug>`).
fn slug_of(url: &str) -> &str {
    let rest = url.split_once("/manga/").map_or("", |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

fn status_word(s: Status) -> &'static str {
    match s {
        // The site has no rereading status; the reread count says it.
        Status::Reading | Status::Rereading => "reading",
        Status::Completed => "completed",
        Status::OnHold => "on_hold",
        Status::Dropped => "dropped",
        Status::Planned | Status::Considering => "planned",
    }
}

fn status_from(w: &str) -> Option<Status> {
    Some(match w {
        "reading" => Status::Reading,
        "completed" => Status::Completed,
        "on_hold" => Status::OnHold,
        "dropped" => Status::Dropped,
        "planned" => Status::Planned,
        _ => return None,
    })
}

/// "one_shot" as "One shot".
fn kind_of(media_type: &str) -> String {
    let words = media_type.replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => "Manga".to_string(),
    }
}

fn found_of(m: &Value) -> Option<Found> {
    let slug = m["slug"].as_str().filter(|s| !s.is_empty())?;
    let title = ["title_ua", "title_en", "title_original"].iter().find_map(|k| m[*k].as_str().map(str::trim).filter(|t| !t.is_empty())).unwrap_or(slug);
    let raw_alts: Vec<String> = ["title_en", "title_original", "title_ua"].iter().filter_map(|k| m[*k].as_str().map(str::to_string)).collect();
    let alt_titles = dedup_alt_titles(title, raw_alts);
    let cross_ids = CrossIds { mal: m["mal_id"].as_i64().filter(|n| *n > 0), ..Default::default() };
    Some(Found {
        remote_id: hikka_id(slug),
        title: title.to_string(),
        cover_url: m["image"].as_str().unwrap_or("").to_string(),
        kind_word: kind_of(m["media_type"].as_str().unwrap_or("")),
        year: m["year"].as_i64().map(|y| y as i32),
        total: m["chapters"].as_i64().unwrap_or(0) as i32,
        url: format!("{SITE}/manga/{slug}"),
        on_list: false,
        alt_titles,
        cross_ids,
    })
}

fn entry_of(v: &Value) -> Result<ListEntry, TrackError> {
    if !v.is_object() || v["status"].as_str().is_none() {
        return Err(TrackError::Permanent("the reply held no list entry".into()));
    }
    let secs = |k: &str| v[k].as_i64().filter(|s| *s > 0).map_or(0, |s| s * 1000);
    Ok(ListEntry {
        progress: v["chapters"].as_i64().unwrap_or(0) as i32,
        total: v["content"]["chapters"].as_i64().unwrap_or(0) as i32,
        status: v["status"].as_str().and_then(status_from),
        score: v["score"].as_f64().unwrap_or(0.0) as f32,
        start_ms: secs("start_date"),
        finish_ms: secs("end_date"),
        repeats: v["rereads"].as_i64().unwrap_or(0) as i32,
        ..Default::default()
    })
}

/// The whole entry the site is sent: what the change asks, on top of what the list holds now.
fn entry_body(r: &Remote, w: &Write) -> Value {
    let cur = r.current;
    let progress = w.progress.or(cur.map(|c| c.progress)).unwrap_or(0);
    let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if progress == 0 { Status::Planned } else { Status::Reading });
    let held = cur.map_or(0, |c| c.repeats);
    // Rereading is reading with at least one reread.
    let rereads = if status == Status::Rereading { held.max(1) } else { held };
    let score = w.score.or(cur.map(|c| c.score)).unwrap_or(0.0).round().clamp(0.0, 10.0) as i64;
    let day = |asked: Option<i64>, held: Option<i64>| match asked.or(held) {
        Some(ms) if ms > 0 => json!(ms / 1000),
        _ => Value::Null,
    };
    json!({
        "note": "",
        "chapters": progress,
        "volumes": 0,
        "rereads": rereads,
        "score": score,
        "status": status_word(status),
        "start_date": day(w.start_ms, cur.map(|c| c.start_ms)),
        "end_date": day(w.finish_ms, cur.map(|c| c.finish_ms)),
    })
}

impl Api for Hikka {
    fn search(&self, q: &str, _m: Media, t: &Token) -> HttpRequest {
        let body = json!({
            "media_type": [],
            "status": [],
            "only_translated": false,
            "magazines": [],
            "genres": [],
            "score": [0, 10],
            "query": q,
            "sort": ["score:desc", "scored_by:desc"],
        });
        request("POST", format!("{API}/manga?page=1&size=50"), Some(body), t)
    }

    fn by_id(&self, id: i64, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/manga/{id}"), None, t)
    }

    /// The text after "id:" is the title's name on the site.
    fn by_id_text(&self, text: &str, _m: Media, t: &Token) -> Option<HttpRequest> {
        let slug = text.trim();
        let ok = !slug.is_empty() && slug.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        ok.then(|| request("GET", format!("{API}/manga/{slug}"), None, t))
    }

    /// Reads a search (`list`) or one title.
    fn read_found(&self, body: &str, _m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["list"].as_array() {
            return Ok(list.iter().filter_map(found_of).collect());
        }
        Ok(found_of(&v).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/read/manga/{}", slug_of(r.url)), None, t)
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        entry_of(&parse(body)?).map(Some)
    }

    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz_offset_ms: i64, t: &Token) -> HttpRequest {
        request("PUT", format!("{API}/read/manga/{}", slug_of(r.url)), Some(entry_body(r, w)), t)
    }

    fn read_saved(&self, body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        entry_of(&parse(body)?)
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("DELETE", format!("{API}/read/manga/{}", slug_of(r.url)), None, t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/user/me"), None, t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let name = v["username"].as_str().filter(|u| !u.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        Ok(Me { name: name.to_string(), user: v["reference"].as_str().unwrap_or("").to_string(), score: ScoreFormat::Mal10 })
    }

    /// The site's pages are by name, which a number cannot give back; the link keeps the real address.
    fn entry_url(&self, _remote_id: i64, _m: Media) -> String {
        format!("{SITE}/manga")
    }

    fn missing_is_404(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::hikka_id;
    use crate::trackers::Status;
    use serde_json::Value;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }
    const URL: &str = "https://hikka.io/manga/berserk-5a1e7d";

    fn json(r: &HttpRequest) -> Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }

    fn held() -> ListEntry {
        ListEntry { progress: 42, status: Some(Status::Reading), score: 8.0, start_ms: 1_741_132_800_000, repeats: 2, total: 380, ..Default::default() }
    }

    #[test]
    fn hikka_requests_use_its_auth_header() {
        let r = Hikka.get_entry(&Remote { url: URL, ..Default::default() }, Media::Manga, &tok());
        assert!(r.headers.iter().any(|(k, v)| k == "auth" && v == "tok-1"), "{:?}", r.headers);
        assert!(r.headers.iter().any(|(k, v)| k == "accept" && v == "application/json"));
        assert!(!r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
        let saved = Hikka.save(&Remote { url: URL, ..Default::default() }, Media::Manga, &Write::default(), 0, &tok());
        assert!(saved.headers.iter().any(|(k, v)| k == "content-type" && v == "application/json"));
        // The token never shows in a printout.
        assert!(!format!("{r:?}").contains("tok-1"));
    }

    #[test]
    fn hikka_reads_by_slug_from_the_links_address() {
        let r = Hikka.get_entry(&Remote { url: URL, ..Default::default() }, Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.hikka.io/read/manga/berserk-5a1e7d"));
        assert!(Hikka.missing_is_404());
        // A trailing path or query on the address is not part of the name.
        let r = Hikka.get_entry(&Remote { url: "https://hikka.io/manga/berserk-5a1e7d?tab=1", ..Default::default() }, Media::Manga, &tok());
        assert!(r.url.ends_with("/read/manga/berserk-5a1e7d"), "{}", r.url);
        let rm = Hikka.remove(&Remote { url: URL, ..Default::default() }, Media::Manga, &tok());
        assert_eq!((rm.method, rm.url.as_str()), ("DELETE", "https://api.hikka.io/read/manga/berserk-5a1e7d"));
    }

    #[test]
    fn hikka_reads_the_list_entry() {
        let e = Hikka.read_entry(include_str!("../testdata/hikka_read.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status, e.score, e.repeats), (42, 380, Some(Status::Reading), 8.0, 2));
        assert_eq!((e.start_ms, e.finish_ms, e.private), (1_741_132_800_000, 0, false));
        // Every status word the site uses.
        for (w, s) in [("reading", Status::Reading), ("completed", Status::Completed), ("on_hold", Status::OnHold), ("dropped", Status::Dropped), ("planned", Status::Planned)] {
            let b = format!("{{\"status\":\"{w}\",\"chapters\":0,\"volumes\":0,\"rereads\":0,\"score\":0}}");
            assert_eq!(Hikka.read_entry(&b, Media::Manga).unwrap().unwrap().status, Some(s), "{w}");
        }
        assert!(Hikka.read_entry("[]", Media::Manga).is_err());
    }

    #[test]
    fn hikka_rereading_is_reading_with_a_reread() {
        let cur = ListEntry { repeats: 0, ..held() };
        let r = Remote { url: URL, current: Some(&cur), ..Default::default() };
        let w = Write { status: Some(Status::Rereading), ..Default::default() };
        let req = Hikka.save(&r, Media::Manga, &w, 0, &tok());
        let b = req.body.clone().unwrap();
        assert!(b.contains("\"status\":\"reading\"") && b.contains("\"rereads\":1"), "{b}");
        assert_eq!((req.method, req.url.as_str()), ("PUT", "https://api.hikka.io/read/manga/berserk-5a1e7d"));
        // A count already held is kept, and plain reading keeps it too.
        let cur = held();
        let r = Remote { url: URL, current: Some(&cur), ..Default::default() };
        assert_eq!(json(&Hikka.save(&r, Media::Manga, &w, 0, &tok()))["rereads"], 2);
        assert_eq!(json(&Hikka.save(&r, Media::Manga, &Write { progress: Some(43), ..Default::default() }, 0, &tok()))["rereads"], 2);
    }

    #[test]
    fn hikka_writes_the_whole_entry() {
        let cur = held();
        let r = Remote { url: URL, current: Some(&cur), ..Default::default() };
        let b = json(&Hikka.save(&r, Media::Manga, &Write { progress: Some(43), ..Default::default() }, 0, &tok()));
        assert_eq!((b["chapters"].as_i64(), b["volumes"].as_i64(), b["score"].as_i64(), b["status"].as_str()), (Some(43), Some(0), Some(8), Some("reading")));
        assert_eq!((b["start_date"].as_i64(), b["end_date"].is_null(), b["note"].as_str()), (Some(1_741_132_800), true, Some("")));
        // A new entry is the same PUT, planned while nothing is read.
        let add = json(&Hikka.save(&Remote { url: URL, ..Default::default() }, Media::Manga, &Write::default(), 0, &tok()));
        assert_eq!((add["status"].as_str(), add["chapters"].as_i64(), add["score"].as_i64(), add["rereads"].as_i64()), (Some("planned"), Some(0), Some(0), Some(0)));
        // What the change asks wins; scores stay inside 0 to 10.
        let w = Write { status: Some(Status::Completed), score: Some(11.0), ..Default::default() };
        let b = json(&Hikka.save(&r, Media::Manga, &w, 0, &tok()));
        assert_eq!((b["status"].as_str(), b["score"].as_i64()), (Some("completed"), Some(10)));
        for (s, word) in [(Status::OnHold, "on_hold"), (Status::Dropped, "dropped"), (Status::Planned, "planned")] {
            let b = json(&Hikka.save(&r, Media::Manga, &Write { status: Some(s), ..Default::default() }, 0, &tok()));
            assert_eq!(b["status"], word);
        }
    }

    #[test]
    fn hikka_dates_go_in_seconds() {
        let cur = held();
        let r = Remote { url: URL, current: Some(&cur), ..Default::default() };
        let w = Write { start_ms: Some(1_741_780_800_000), finish_ms: Some(1_741_867_200_999), ..Default::default() };
        let b = json(&Hikka.save(&r, Media::Manga, &w, 0, &tok()));
        assert_eq!((b["start_date"].as_i64(), b["end_date"].as_i64()), (Some(1_741_780_800), Some(1_741_867_200)));
        // Some(0) clears a date; a date not asked for stays as it was.
        let w = Write { start_ms: Some(0), ..Default::default() };
        let b = json(&Hikka.save(&r, Media::Manga, &w, 0, &tok()));
        assert!(b["start_date"].is_null() && b["end_date"].is_null(), "{b}");
        let b = json(&Hikka.save(&r, Media::Manga, &Write::default(), 0, &tok()));
        assert_eq!(b["start_date"].as_i64(), Some(1_741_132_800));
    }

    #[test]
    fn hikka_found_numbers_are_mihons() {
        let found = Hikka.read_found(include_str!("../testdata/hikka_search.json"), Media::Manga).unwrap();
        assert_eq!(found.len(), 2);
        let f = &found[0];
        assert_eq!(f.remote_id, hikka_id("berserk-5a1e7d"));
        assert_eq!(f.url, URL);
        assert_eq!((f.title.as_str(), f.total, f.year, f.kind_word.as_str(), f.on_list), ("Берсерк", 380, Some(1989), "Manga", false));
        assert!(f.cover_url.ends_with("berserk.jpg"));
        // No Ukrainian or English title: the original one; nothing known: zero chapters.
        assert_eq!((found[1].title.as_str(), found[1].total, found[1].year, found[1].kind_word.as_str()), ("Plain Light Story", 0, None, "One shot"));
        assert_eq!(found[1].remote_id, hikka_id("plain-light-story-0f0f0f"));
        // One title (the id search) reads the same.
        let one = Hikka.read_found(include_str!("../testdata/hikka_manga.json"), Media::Manga).unwrap();
        assert_eq!((one.len(), one[0].remote_id), (1, hikka_id("berserk-5a1e7d")));
    }

    #[test]
    fn hikka_search_and_id_search() {
        let r = Hikka.search("Berserk", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.hikka.io/manga?page=1&size=50"));
        let b = json(&r);
        assert_eq!((b["query"].as_str(), b["only_translated"].as_bool()), (Some("Berserk"), Some(false)));
        assert_eq!(b["score"], serde_json::json!([0, 10]));
        // "id:" takes the title's name on the site.
        let by = Hikka.by_id_text(" berserk-5a1e7d ", Media::Manga, &tok()).unwrap();
        assert_eq!((by.method, by.url.as_str()), ("GET", "https://api.hikka.io/manga/berserk-5a1e7d"));
        assert!(Hikka.by_id_text("  ", Media::Manga, &tok()).is_none());
        assert!(Hikka.by_id_text("a b/c", Media::Manga, &tok()).is_none(), "a name has no spaces or slashes");
    }

    #[test]
    fn hikka_saved_and_who_am_i() {
        let s = Hikka.read_saved(include_str!("../testdata/hikka_read.json"), Media::Manga).unwrap();
        assert_eq!(s.progress, 42);
        let me = Hikka.read_whoami(include_str!("../testdata/hikka_me.json")).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str(), me.score), ("holo_tester", "user-ref-1", ScoreFormat::Mal10));
        let w = Hikka.whoami(&tok());
        assert_eq!((w.method, w.url.as_str()), ("GET", "https://api.hikka.io/user/me"));
        assert!(Hikka.read_whoami("{}").is_err());
        assert_eq!(Hikka.entry_url(1, Media::Manga), "https://hikka.io/manga");
    }
}
