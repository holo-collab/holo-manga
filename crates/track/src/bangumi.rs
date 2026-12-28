use crate::api::{Api, Me, Remote, html_decode, pct};
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{BANGUMI, Media, ScoreFormat, Status, status_code, status_of, tracker};
use serde_json::{Value, json};

/// Bangumi: a REST service, a bearer token on every request and the app's own name in the
/// User-Agent, as the site asks. Collections are kept by the title's number.
pub struct Bangumi;

const API: &str = "https://api.bgm.tv";

fn request(method: &'static str, url: String, body: Option<Value>, t: &Token) -> HttpRequest {
    let mut headers = vec![("Authorization".into(), format!("Bearer {}", t.expose()))];
    if let Some(agent) = tracker(BANGUMI).and_then(|i| i.user_agent) {
        headers.push(("User-Agent".into(), agent.to_string()));
    }
    headers.push(("Content-Type".into(), "application/json".into()));
    headers.push(("Accept".into(), "application/json".into()));
    HttpRequest { method, url, headers, body: body.map(|b| b.to_string()), ..Default::default() }
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

/// The site's type number for a title: books are 1, anime 2.
fn subject_type(m: Media) -> i64 {
    if m == Media::Anime { 2 } else { 1 }
}

/// A comic as the site writes it (漫画), a novel (小说), or anime (unfiltered).
fn wanted(subject: &Value, m: Media) -> bool {
    match m {
        Media::Anime => true,
        Media::Manga => subject["platform"].as_str().is_none_or(|p| p == "漫画"),
        Media::Novel => subject["platform"].as_str().is_none_or(|p| p == "小说"),
    }
}

fn found_of(s: &Value, m: Media) -> Option<Found> {
    let id = s["id"].as_i64()?;
    if !wanted(s, m) {
        return None;
    }
    let cn = s["name_cn"].as_str().unwrap_or("").trim();
    let orig = s["name"].as_str().unwrap_or("").trim();
    let title = html_decode(if cn.is_empty() { orig } else { cn });
    let alt_titles = dedup_alt_titles(&title, [html_decode(orig), html_decode(cn)]);
    let kind = match (m, s["platform"].as_str()) {
        (Media::Manga, _) => "Manga".to_string(),
        (Media::Novel, _) => "Novel".to_string(),
        (Media::Anime, Some(p)) if !p.is_empty() => p.to_string(),
        (Media::Anime, _) => "Anime".to_string(),
    };
    Some(Found {
        remote_id: id,
        title,
        cover_url: s["images"]["common"].as_str().unwrap_or("").to_string(),
        kind_word: kind,
        year: s["date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        total: s["eps"].as_i64().unwrap_or(0) as i32,
        url: Bangumi.entry_url(id, m),
        on_list: false,
        alt_titles,
        cross_ids: CrossIds::default(),
    })
}

/// The body of a collection write: the whole of it, filled from what the list holds now.
fn collection_body(r: &Remote, w: &Write) -> Value {
    let cur = r.current;
    let progress = w.progress.or(cur.map(|c| c.progress)).unwrap_or(0);
    let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if progress == 0 { Status::Planned } else { Status::Reading });
    // The site has no rereading type; a person is still reading.
    let status = if status == Status::Rereading { Status::Reading } else { status };
    let score = w.score.or(cur.map(|c| c.score)).unwrap_or(0.0).round().clamp(0.0, 10.0) as i64;
    json!({
        "type": status_code(BANGUMI, status).unwrap_or(3),
        "rate": score,
        "ep_status": progress,
        "private": w.private.or(cur.map(|c| c.private)).unwrap_or(false),
    })
}

impl Api for Bangumi {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        let body = json!({ "keyword": q, "sort": "match", "filter": { "type": [subject_type(m)] } });
        request("POST", format!("{API}/v0/search/subjects?limit=20"), Some(body), t)
    }

    fn by_id(&self, id: i64, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/v0/subjects/{id}"), None, t)
    }

    /// Reads a search (`data`) or one title (the id search).
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["data"].as_array() {
            return Ok(list.iter().filter_map(|s| found_of(s, m)).collect());
        }
        Ok(found_of(&v, m).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        let user = if r.user.is_empty() { "-".to_string() } else { pct(r.user) };
        request("GET", format!("{API}/v0/users/{user}/collections/{}", r.id), None, t)
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        if !v.is_object() || v.get("type").is_none() {
            return Err(TrackError::Permanent("the reply held no collection".into()));
        }
        Ok(Some(ListEntry {
            progress: v["ep_status"].as_i64().unwrap_or(0) as i32,
            total: v["subject"]["eps"].as_i64().unwrap_or(0) as i32,
            status: v["type"].as_i64().and_then(|n| status_of(BANGUMI, n as i32)),
            score: v["rate"].as_f64().unwrap_or(0.0) as f32,
            private: v["private"].as_bool().unwrap_or(false),
            ..Default::default()
        }))
    }

    /// A new collection is a POST and a held one a PATCH, both to the same address and both with
    /// the whole body.
    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let method = if r.current.is_none() { "POST" } else { "PATCH" };
        request(method, format!("{API}/v0/users/-/collections/{}", r.id), Some(collection_body(r, w)), t)
    }

    fn read_saved(&self, _body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        // The reply is empty (202 or 204); `read_saved_all` builds the entry.
        Err(TrackError::Permanent("the reply held no collection".into()))
    }

    /// The reply says only that it worked, so the entry is what was asked on top of what was there.
    fn read_saved_all(&self, _got: &[HttpReply], _m: Media, w: &Write, r: &Remote) -> Result<ListEntry, TrackError> {
        let b = collection_body(r, w);
        Ok(ListEntry {
            progress: b["ep_status"].as_i64().unwrap_or(0) as i32,
            total: r.current.map_or(0, |c| c.total),
            status: b["type"].as_i64().and_then(|n| status_of(BANGUMI, n as i32)),
            score: b["rate"].as_f64().unwrap_or(0.0) as f32,
            private: b["private"].as_bool().unwrap_or(false),
            ..Default::default()
        })
    }

    /// The site has no way to remove a collection and the tracker says so (`remove: false`), so
    /// nothing sends this; it only keeps the trait whole.
    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("DELETE", format!("{API}/v0/users/-/collections/{}", r.id), None, t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/v0/me"), None, t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let username = v["username"].as_str().filter(|u| !u.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        let nick = v["nickname"].as_str().map(str::trim).filter(|n| !n.is_empty());
        Ok(Me { name: nick.unwrap_or(username).to_string(), user: username.to_string(), score: ScoreFormat::Mal10 })
    }

    fn entry_url(&self, remote_id: i64, _m: Media) -> String {
        format!("https://bangumi.tv/subject/{remote_id}")
    }

    fn missing_is_404(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpReply;
    use serde_json::Value;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn json(r: &HttpRequest) -> Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }

    fn held() -> ListEntry {
        ListEntry { progress: 42, status: Some(Status::Reading), score: 7.0, private: true, total: 140, ..Default::default() }
    }

    #[test]
    fn bangumi_books_search_keeps_comics_only() {
        let r = Bangumi.search("Frieren", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.bgm.tv/v0/search/subjects?limit=20"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("\"type\":[1]") && b.contains("\"keyword\":\"Frieren\"") && b.contains("\"sort\":\"match\""), "{b}");
        assert!(r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer tok-1"));
        let found = Bangumi.read_found(include_str!("../testdata/bgm_search_book.json"), Media::Manga).unwrap();
        let ids: Vec<i64> = found.iter().map(|f| f.remote_id).collect();
        assert_eq!(ids, vec![1001, 1003], "the novel (小说) is left out, a missing platform stays");
        let f = &found[0];
        assert_eq!((f.title.as_str(), f.total, f.year, f.kind_word.as_str(), f.on_list), ("葬送的芙莉莲", 140, Some(2020), "Manga", false));
        assert_eq!(f.url, "https://bangumi.tv/subject/1001");
        assert!(f.cover_url.ends_with("1001_x.jpg"));
        assert_eq!(found[1].title, "Plain Book");
        assert_eq!(found[1].cover_url, "");
    }

    #[test]
    fn bangumi_anime_search_asks_for_type_two() {
        let b = Bangumi.search("Frieren", Media::Anime, &tok()).body.unwrap();
        assert!(b.contains("\"type\":[2]"), "{b}");
        let found = Bangumi.read_found(include_str!("../testdata/bgm_search_anime.json"), Media::Anime).unwrap();
        assert_eq!((found[0].remote_id, found[0].total, found[0].title.as_str(), found[0].kind_word.as_str()), (2001, 28, "葬送のフリーレン", "TV"));
    }

    #[test]
    fn bangumi_finds_a_title_by_id() {
        let r = Bangumi.by_id(1001, Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.bgm.tv/v0/subjects/1001"));
        let one = Bangumi.read_found(include_str!("../testdata/bgm_subject.json"), Media::Manga).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].remote_id, 1001);
        let novel = include_str!("../testdata/bgm_subject.json").replace("漫画", "小说");
        assert!(Bangumi.read_found(&novel, Media::Manga).unwrap().is_empty());
    }

    #[test]
    fn bangumi_reads_a_collection_by_username() {
        let r = Bangumi.get_entry(&Remote { id: 1001, user: "holo", ..Default::default() }, Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.bgm.tv/v0/users/holo/collections/1001"));
        let e = Bangumi.read_entry(include_str!("../testdata/bgm_collection.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.status, e.progress, e.score, e.private, e.total), (Some(Status::Reading), 42, 7.0, true, 140));
        assert!(Bangumi.missing_is_404());
        let anime = Bangumi.read_entry(r#"{"rate":0,"type":2,"ep_status":12,"private":false,"subject":{"volumes":0,"eps":12}}"#, Media::Anime).unwrap().unwrap();
        assert_eq!((anime.status, anime.progress, anime.total), (Some(Status::Completed), 12, 12));
        for (n, s) in [(1, Status::Planned), (2, Status::Completed), (3, Status::Reading), (4, Status::OnHold), (5, Status::Dropped)] {
            let e = Bangumi.read_entry(&format!("{{\"type\":{n},\"rate\":null,\"ep_status\":null}}"), Media::Manga).unwrap().unwrap();
            assert_eq!((e.status, e.progress, e.score), (Some(s), 0, 0.0));
        }
    }

    #[test]
    fn bangumi_writes_the_whole_collection() {
        let cur = held();
        let r = Remote { id: 1001, user: "holo", current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), ..Default::default() };
        let u = Bangumi.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((u.method, u.url.as_str()), ("PATCH", "https://api.bgm.tv/v0/users/-/collections/1001"));
        let b = json(&u);
        assert_eq!((b["type"].as_i64(), b["rate"].as_i64(), b["ep_status"].as_i64(), b["private"].as_bool()), (Some(3), Some(7), Some(43), Some(true)));
        // A new collection is a POST, with the plan-to-read type while nothing is read.
        let add = Bangumi.save(&Remote { id: 1001, user: "holo", ..Default::default() }, Media::Manga, &Write::default(), 0, &tok());
        assert_eq!((add.method, add.url.as_str()), ("POST", "https://api.bgm.tv/v0/users/-/collections/1001"));
        let b = json(&add);
        assert_eq!((b["type"].as_i64(), b["rate"].as_i64(), b["ep_status"].as_i64(), b["private"].as_bool()), (Some(1), Some(0), Some(0), Some(false)));
        // What the change asks wins; a score is kept inside 0 to 10; rereading is reading.
        let w = Write { status: Some(Status::Rereading), score: Some(11.0), private: Some(false), ..Default::default() };
        let b = json(&Bangumi.save(&r, Media::Manga, &w, 0, &tok()));
        assert_eq!((b["type"].as_i64(), b["rate"].as_i64(), b["private"].as_bool(), b["ep_status"].as_i64()), (Some(3), Some(10), Some(false), Some(42)));
        let w = Write { status: Some(Status::Dropped), ..Default::default() };
        assert_eq!(json(&Bangumi.save(&r, Media::Manga, &w, 0, &tok()))["type"], 5);
    }

    #[test]
    fn bangumi_reads_what_it_saved_from_what_it_asked() {
        let cur = held();
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), ..Default::default() };
        let got = [HttpReply { status: 204, retry_after_s: None, body: String::new() }];
        let e = Bangumi.read_saved_all(&got, Media::Manga, &w, &r).unwrap();
        assert_eq!((e.progress, e.status, e.score, e.private, e.total), (43, Some(Status::Reading), 7.0, true, 140));
        let added = Bangumi.read_saved_all(&got, Media::Manga, &Write { progress: Some(1), ..Default::default() }, &Remote { id: 1001, ..Default::default() }).unwrap();
        assert_eq!((added.progress, added.status), (1, Some(Status::Reading)));
    }

    #[test]
    fn bangumi_sends_its_own_user_agent() {
        let cur = held();
        let r = Remote { id: 1001, user: "holo", current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(1), ..Default::default() };
        for req in [
            Bangumi.search("x", Media::Manga, &tok()),
            Bangumi.by_id(1, Media::Manga, &tok()),
            Bangumi.get_entry(&r, Media::Manga, &tok()),
            Bangumi.save(&r, Media::Manga, &w, 0, &tok()),
            Bangumi.save(&Remote::default(), Media::Manga, &w, 0, &tok()),
            Bangumi.remove(&r, Media::Manga, &tok()),
            Bangumi.whoami(&tok()),
        ] {
            let agents: Vec<&String> = req.headers.iter().filter(|(k, _)| k == "User-Agent").map(|(_, v)| v).collect();
            assert_eq!(agents.len(), 1, "{req:?}");
            assert!(agents[0].starts_with("holo-collab/HoloManga/"), "{}", agents[0]);
        }
    }

    #[test]
    fn bangumi_reads_who_i_am() {
        let r = Bangumi.whoami(&tok());
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.bgm.tv/v0/me"));
        let me = Bangumi.read_whoami(include_str!("../testdata/bgm_me.json")).unwrap();
        assert_eq!(me, Me { name: "holo".into(), user: "holo".into(), score: ScoreFormat::Mal10 });
        let me = Bangumi.read_whoami(r#"{"username":"holo","nickname":"Holo Tester"}"#).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str()), ("Holo Tester", "holo"));
        assert!(Bangumi.read_whoami("{}").is_err());
    }

    #[test]
    fn bangumi_addresses() {
        assert_eq!(Bangumi.entry_url(1001, Media::Manga), "https://bangumi.tv/subject/1001");
    }
}
