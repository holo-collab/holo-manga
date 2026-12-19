use crate::api::{Api, Me, Remote, pct};
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::ids::{comick_hid, comick_id};
use crate::secret::Token;
use crate::trackers::{COMICK, Media, ScoreFormat, Status, status_code, status_of};
use serde_json::{Value, json};

/// Comick: a REST service with a bearer token; titles are named by an 8-letter id that is kept
/// as a number (`ids.rs`).
pub struct Comick;

const API: &str = "https://api.comick.dev/integrations/v1";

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

/// The 8-letter id of a title, from the number the link keeps ("" when it is no id).
fn hid_of(r: &Remote) -> String {
    comick_hid(r.id).unwrap_or_default()
}

/// A chapter number as the site takes it: a plain decimal with at most two places ("12.5", "12").
fn number_text(n: f64) -> String {
    let text = format!("{n:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn found_of(item: &Value) -> Option<Found> {
    let hid = item["hid"].as_str()?;
    let id = comick_id(hid)?;
    let kind_word = match item["country"].as_str() {
        Some("kr") => "Manhwa",
        Some("cn") => "Manhua",
        Some("fr") => "Manfra",
        _ => "Manga",
    };
    let url = item["url"].as_str().filter(|u| !u.is_empty()).map_or_else(|| Comick.entry_url(id, Media::Manga), str::to_string);
    let title = item["title"].as_str().unwrap_or("").to_string();
    let mut raw_alts = Vec::new();
    if let Some(a) = item["md_titles"].as_array() {
        for x in a {
            if let Some(t) = x["title"].as_str() {
                raw_alts.push(t.to_string());
            }
        }
    }
    if let Some(a) = item["alt_titles"].as_array() {
        for x in a {
            if let Some(t) = x.as_str() {
                raw_alts.push(t.to_string());
            }
        }
    }
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    let links = &item["links"];
    let num = |k: &str| links[k].as_i64().or_else(|| links[k].as_str().and_then(|s| s.trim().parse().ok())).filter(|n| *n > 0);
    let cross_ids = CrossIds {
        anilist: num("al"),
        mal: num("mal"),
        kitsu: num("kt"),
        mangaupdates: num("mu"),
        shikimori: None,
    };
    Some(Found {
        remote_id: id,
        title,
        cover_url: item["cover_url"].as_str().unwrap_or("").to_string(),
        kind_word: kind_word.to_string(),
        year: item["year"].as_i64().map(|y| y as i32),
        total: 0,
        url,
        on_list: false,
        alt_titles,
        cross_ids,
    })
}

fn entry_of(v: &Value) -> Result<ListEntry, TrackError> {
    let d = &v["data"];
    let Some(status) = d["status"].as_i64() else { return Err(TrackError::Permanent("the reply held no library entry".into())) };
    Ok(ListEntry {
        progress: d["progress"]["number"].as_str().and_then(|n| n.trim().parse::<f64>().ok()).unwrap_or(0.0).floor() as i32,
        status: status_of(COMICK, status as i32),
        score: d["rating"].as_f64().unwrap_or(0.0) as f32,
        ..Default::default()
    })
}

/// What a change asks, on top of what the list holds: the status number, the progress and the score.
fn merged(r: &Remote, w: &Write) -> (i32, i32, i64) {
    let cur = r.current;
    let progress = w.progress.or(cur.map(|c| c.progress)).unwrap_or(0);
    let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if progress == 0 { Status::Planned } else { Status::Reading });
    // The site has no rereading status; a person is still reading.
    let status = if status == Status::Rereading { Status::Reading } else { status };
    let score = w.score.or(cur.map(|c| c.score)).unwrap_or(0.0).round().clamp(0.0, 10.0) as i64;
    (status_code(COMICK, status).unwrap_or(1), progress, score)
}

impl Api for Comick {
    fn search(&self, q: &str, _m: Media, t: &Token) -> HttpRequest {
        // The site refuses a query of more than 100 letters.
        let cut: String = q.chars().take(100).collect();
        request("GET", format!("{API}/titles?q={}&media_type=manga&limit=20", pct(&cut)), None, t)
    }

    fn by_id(&self, id: i64, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/titles/{}", comick_hid(id).unwrap_or_default()), None, t)
    }

    /// The text after "id:" is the title's 8-letter id.
    fn by_id_text(&self, text: &str, _m: Media, t: &Token) -> Option<HttpRequest> {
        let hid = text.trim();
        comick_id(hid).map(|_| request("GET", format!("{API}/titles/{hid}"), None, t))
    }

    /// Reads a search (`data` is a list) or one title.
    fn read_found(&self, body: &str, _m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["data"].as_array() {
            return Ok(list.iter().filter_map(found_of).collect());
        }
        Ok(found_of(&v["data"]).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/me/library/{}", hid_of(r)), None, t)
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        entry_of(&parse(body)?).map(Some)
    }

    /// A new entry is a PUT with its status and progress; a held one a PATCH with the rating too.
    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let (status, progress, score) = merged(r, w);
        let url = format!("{API}/me/library/{}", hid_of(r));
        if r.current.is_none() {
            let number = if progress > 0 { json!({ "number": number_text(progress as f64) }) } else { Value::Null };
            return request("PUT", url, Some(json!({ "status": status, "progress": number })), t);
        }
        let rating = if score > 0 { json!(score) } else { Value::Null };
        request("PATCH", url, Some(json!({ "rating": rating, "status": status, "progress": { "number": number_text(progress as f64) } })), t)
    }

    fn read_saved(&self, _body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        // The reply gives back nothing more than was sent; `read_saved_all` builds the entry.
        Err(TrackError::Permanent("the reply held no library entry".into()))
    }

    fn read_saved_all(&self, _got: &[HttpReply], _m: Media, w: &Write, r: &Remote) -> Result<ListEntry, TrackError> {
        let (status, progress, score) = merged(r, w);
        Ok(ListEntry { progress, status: status_of(COMICK, status), score: score as f32, ..Default::default() })
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("DELETE", format!("{API}/me/library/{}", hid_of(r)), None, t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        request("GET", format!("{API}/me"), None, t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let id = v["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        let name = v["username"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
        Ok(Me { name: name.to_string(), user: id.to_string(), score: ScoreFormat::Mal10 })
    }

    fn entry_url(&self, remote_id: i64, _m: Media) -> String {
        format!("https://comick.dev/comic/{}", comick_hid(remote_id).unwrap_or_default())
    }

    fn missing_is_404(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpReply;
    use crate::ids::comick_id;
    use crate::trackers::Status;
    use serde_json::Value;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }
    fn json(r: &HttpRequest) -> Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }
    fn id() -> i64 {
        comick_id("AbCdEfGh").unwrap()
    }
    fn held() -> ListEntry {
        ListEntry { progress: 12, status: Some(Status::Reading), score: 8.0, ..Default::default() }
    }

    #[test]
    fn comick_search_cuts_long_queries() {
        let q: String = "abcdefghij".repeat(15);
        let r = Comick.search(&q, Media::Manga, &tok());
        assert_eq!(r.method, "GET");
        let cut = r.url.split("q=").nth(1).unwrap().split('&').next().unwrap().to_string();
        assert_eq!(cut.len(), 100, "{}", r.url);
        assert!(r.url.starts_with("https://api.comick.dev/integrations/v1/titles?q="), "{}", r.url);
        assert!(r.url.contains("&media_type=manga&limit=20"), "{}", r.url);
        // Long text in other letters is cut by letters, not bytes.
        let jp = Comick.search(&"\u{3042}".repeat(150), Media::Manga, &tok());
        let n = jp.url.split("q=").nth(1).unwrap().split('&').next().unwrap().matches("%E3%81%82").count();
        assert_eq!(n, 100);
        assert!(r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer tok-1"));
    }

    #[test]
    fn comick_reads_and_writes_by_hid() {
        let r = Remote { id: id(), ..Default::default() };
        let g = Comick.get_entry(&r, Media::Manga, &tok());
        assert_eq!((g.method, g.url.as_str()), ("GET", "https://api.comick.dev/integrations/v1/me/library/AbCdEfGh"));
        assert!(Comick.missing_is_404());
        let cur = held();
        let r = Remote { id: id(), current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(13), ..Default::default() };
        let u = Comick.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((u.method, u.url.as_str()), ("PATCH", "https://api.comick.dev/integrations/v1/me/library/AbCdEfGh"));
        let b = json(&u);
        assert_eq!((b["progress"]["number"].as_str(), b["rating"].as_i64(), b["status"].as_i64()), (Some("13"), Some(8), Some(1)), "{b}");
        // A score of zero is null; status and rating asked for win; rereading is reading.
        let w = Write { score: Some(0.0), status: Some(Status::Rereading), ..Default::default() };
        let b = json(&Comick.save(&r, Media::Manga, &w, 0, &tok()));
        assert!(b["rating"].is_null(), "{b}");
        assert_eq!(b["status"], 1);
        let w = Write { status: Some(Status::OnHold), score: Some(11.0), ..Default::default() };
        let b = json(&Comick.save(&r, Media::Manga, &w, 0, &tok()));
        assert_eq!((b["status"].as_i64(), b["rating"].as_i64()), (Some(3), Some(10)));
        let rm = Comick.remove(&r, Media::Manga, &tok());
        assert_eq!((rm.method, rm.url.as_str()), ("DELETE", "https://api.comick.dev/integrations/v1/me/library/AbCdEfGh"));
    }

    #[test]
    fn comick_adds_with_a_put_that_leaves_out_what_is_empty() {
        let r = Remote { id: id(), ..Default::default() };
        let add = Comick.save(&r, Media::Manga, &Write::default(), 0, &tok());
        assert_eq!((add.method, add.url.as_str()), ("PUT", "https://api.comick.dev/integrations/v1/me/library/AbCdEfGh"));
        let b = json(&add);
        assert_eq!(b["status"], 5);
        assert!(b["progress"].is_null() && b.get("rating").is_none(), "{b}");
        let b = json(&Comick.save(&r, Media::Manga, &Write { progress: Some(3), ..Default::default() }, 0, &tok()));
        assert_eq!((b["status"].as_i64(), b["progress"]["number"].as_str()), (Some(1), Some("3")));
    }

    #[test]
    fn a_progress_number_is_a_plain_decimal() {
        assert_eq!(number_text(12.5), "12.5");
        assert_eq!(number_text(12.0), "12");
        assert_eq!(number_text(0.0), "0");
        assert_eq!(number_text(12.345), "12.35");
        assert_eq!(number_text(100.10), "100.1");
    }

    #[test]
    fn comick_reads_the_library_entry() {
        let e = Comick.read_entry(include_str!("../testdata/comick_library.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.status, e.progress, e.score, e.private), (Some(Status::Reading), 12, 8.0, false));
        for (n, s) in [(1, Status::Reading), (2, Status::Completed), (3, Status::OnHold), (4, Status::Dropped), (5, Status::Planned)] {
            let b = format!("{{\"data\":{{\"hid\":\"AbCdEfGh\",\"title\":\"x\",\"status\":{n},\"progress\":null,\"rating\":null}}}}");
            let e = Comick.read_entry(&b, Media::Manga).unwrap().unwrap();
            assert_eq!((e.status, e.progress, e.score), (Some(s), 0, 0.0), "{n}");
        }
        assert!(Comick.read_entry("{}", Media::Manga).is_err());
        let saved = Comick.read_saved_all(&[HttpReply { status: 200, retry_after_s: None, body: "{}".into() }], Media::Manga, &Write { progress: Some(13), ..Default::default() }, &Remote { id: id(), current: Some(&held()), ..Default::default() }).unwrap();
        assert_eq!((saved.progress, saved.status, saved.score), (13, Some(Status::Reading), 8.0));
    }

    #[test]
    fn comick_finds_titles_and_reads_ids() {
        let found = Comick.read_found(include_str!("../testdata/comick_search.json"), Media::Manga).unwrap();
        assert_eq!(found.len(), 2, "a title with a broken id is left out");
        let f = &found[0];
        assert_eq!((f.remote_id, f.title.as_str(), f.year, f.kind_word.as_str(), f.url.as_str()), (id(), "Test Journey", Some(2020), "Manhwa", "https://comick.dev/comic/test-journey"));
        assert!(f.cover_url.ends_with("abcd.jpg"));
        assert_eq!((found[1].kind_word.as_str(), found[1].cover_url.as_str(), found[1].year), ("Manga", "", None));
        let one = Comick.read_found(include_str!("../testdata/comick_title.json"), Media::Manga).unwrap();
        assert_eq!((one.len(), one[0].kind_word.as_str()), (1, "Manhua"));
        // "id:" takes the 8-letter id.
        let by = Comick.by_id_text(" AbCdEfGh ", Media::Manga, &tok()).unwrap();
        assert_eq!((by.method, by.url.as_str()), ("GET", "https://api.comick.dev/integrations/v1/titles/AbCdEfGh"));
        assert!(Comick.by_id_text("12345", Media::Manga, &tok()).is_none(), "five letters are no id");
        assert_eq!(Comick.by_id(id(), Media::Manga, &tok()).url, by.url);
        assert!(Comick.entry_url(id(), Media::Manga).contains("AbCdEfGh"));
    }

    #[test]
    fn comick_who_am_i() {
        let w = Comick.whoami(&tok());
        assert_eq!((w.method, w.url.as_str()), ("GET", "https://api.comick.dev/integrations/v1/me"));
        let me = Comick.read_whoami(include_str!("../testdata/comick_me.json")).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str(), me.score), ("holo", "user-comick-1", ScoreFormat::Mal10));
        // A person with no username is known by the number.
        assert_eq!(Comick.read_whoami(r#"{"id":"u-9","username":null}"#).unwrap().name, "u-9");
        assert!(Comick.read_whoami("{}").is_err());
    }
}
