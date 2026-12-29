use crate::api::{Api, Me, Remote, html_decode};
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{MANGAUPDATES, Media, ScoreFormat, status_code, status_of};
use serde_json::{Value, json};

/// MangaUpdates: a REST service, the session token as a bearer token. A title's list entry and
/// its rating are two addresses, so reading and saving take more than one request.
pub struct MangaUpdates;

const BASE: &str = "https://api.mangaupdates.com";

fn request(method: &'static str, path: &str, body: Option<Value>, t: &Token) -> HttpRequest {
    HttpRequest {
        method,
        url: format!("{BASE}{path}"),
        headers: vec![
            ("Authorization".into(), format!("Bearer {}", t.expose())),
            ("Content-Type".into(), "application/json".into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: body.map(|b| b.to_string()),
        ..Default::default()
    }
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

/// The number in base 36, the way the site's own addresses write it.
fn base36(mut n: i64) -> String {
    if n <= 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(std::char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
        n /= 36;
    }
    out.iter().rev().collect()
}

fn found_of(rec: &Value, site: &MangaUpdates) -> Option<Found> {
    let id = rec["series_id"].as_i64()?;
    let kind = rec["type"].as_str().filter(|t| !t.is_empty()).unwrap_or("Manga");
    let title = html_decode(rec["title"].as_str().unwrap_or(""));
    let raw_alts: Vec<String> = rec["associated"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["title"].as_str().map(html_decode)).collect())
        .unwrap_or_default();
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    Some(Found {
        remote_id: id,
        title,
        cover_url: rec["image"]["url"]["original"].as_str().unwrap_or("").to_string(),
        kind_word: kind.to_string(),
        year: rec["year"].as_str().and_then(|y| y.trim().parse().ok()),
        // The site gives no length Mihon reads.
        total: 0,
        url: rec["url"].as_str().filter(|u| !u.is_empty()).map_or_else(|| site.entry_url(id, Media::Manga), str::to_string),
        on_list: false,
        alt_titles,
        cross_ids: CrossIds { mangaupdates: Some(id), ..Default::default() },
    })
}

/// One request of a save, in the order they go out.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Add,
    Update,
    Score,
}

fn steps(r: &Remote, w: &Write) -> Vec<Step> {
    let mut v = Vec::new();
    if r.current.is_none() {
        v.push(Step::Add);
    }
    if w.progress.is_some() || w.status.is_some() || (v.is_empty() && w.score.is_none()) {
        v.push(Step::Update);
    }
    if w.score.is_some() {
        v.push(Step::Score);
    }
    v
}

/// The list the title is on or goes to: the one asked for, else the one it is on, else Reading
/// when something has been read and the wish list when nothing has.
fn list_of(r: &Remote, w: &Write) -> i32 {
    w.status
        .or(r.current.and_then(|c| c.status))
        .and_then(|s| status_code(MANGAUPDATES, s))
        .unwrap_or(if r.current.is_none() && w.progress.unwrap_or(0) == 0 { 1 } else { 0 })
}

fn step_request(step: Step, r: &Remote, w: &Write, t: &Token) -> HttpRequest {
    let series = json!({ "id": r.id });
    match step {
        Step::Add => request("POST", "/v1/lists/series", Some(json!([{ "series": series, "list_id": list_of(r, w) }])), t),
        Step::Update => {
            let chapter = w.progress.or(r.current.map(|c| c.progress)).unwrap_or(0);
            request("POST", "/v1/lists/series/update", Some(json!([{ "series": series, "list_id": list_of(r, w), "status": { "chapter": chapter } }])), t)
        }
        Step::Score => {
            let s = w.score.unwrap_or(0.0);
            let path = format!("/v1/series/{}/rating", r.id);
            if s > 0.0 {
                // Tenths, written as the site reads them.
                request("PUT", &path, Some(json!({ "rating": (f64::from(s) * 10.0).round() / 10.0 })), t)
            } else {
                request("DELETE", &path, None, t)
            }
        }
    }
}

impl Api for MangaUpdates {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        let body = if m == Media::Novel {
            json!({ "search": q, "type": ["Novel"] })
        } else {
            json!({ "search": q, "filter_types": ["drama cd", "novel"] })
        };
        request("POST", "/v1/series/search", Some(body), t)
    }

    fn by_id(&self, id: i64, _m: Media, t: &Token) -> HttpRequest {
        request("GET", &format!("/v1/series/{id}"), None, t)
    }

    /// A number, or the base 36 text the site's own addresses use.
    fn by_id_text(&self, text: &str, m: Media, t: &Token) -> Option<HttpRequest> {
        let text = text.trim();
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let id = text.parse::<i64>().ok().or_else(|| i64::from_str_radix(text, 36).ok())?;
        Some(self.by_id(id, m, t))
    }

    /// Reads a search (`results[].record`) or one title (the id search).
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        if let Some(list) = v["results"].as_array() {
            let all: Vec<Found> = list.iter().filter_map(|x| found_of(&x["record"], self)).collect();
            if m == Media::Novel {
                let novels: Vec<Found> = all
                    .iter()
                    .filter(|f| f.kind_word.eq_ignore_ascii_case("novel"))
                    .cloned()
                    .collect();
                if !novels.is_empty() {
                    return Ok(novels);
                }
            }
            return Ok(all);
        }
        Ok(found_of(&v, self).into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("GET", &format!("/v1/lists/series/{}", r.id), None, t)
    }

    fn entry_more(&self, r: &Remote, _m: Media, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        (got.len() == 1).then(|| request("GET", &format!("/v1/series/{}/rating", r.id), None, t))
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        if v.get("series").is_none() && v.get("list_id").is_none() {
            return Err(TrackError::Permanent("the reply held no list entry".into()));
        }
        // Mihon: a list item with no list number is on the Reading list (number 0).
        let list = v["list_id"].as_i64().unwrap_or(0) as i32;
        Ok(Some(ListEntry {
            progress: v["status"]["chapter"].as_i64().unwrap_or(0) as i32,
            status: status_of(MANGAUPDATES, list),
            ..Default::default()
        }))
    }

    /// The list item, with the rating from the second reply. A rating that could not be read is
    /// no score.
    fn read_entry_all(&self, got: &[HttpReply], m: Media) -> Result<Option<ListEntry>, TrackError> {
        let Some(first) = got.first() else { return Err(TrackError::Permanent("the site gave no reply".into())) };
        let Some(mut e) = self.read_entry(&first.body, m)? else { return Ok(None) };
        if let Some(rating) = got.get(1).filter(|r| r.status == 200) {
            e.score = serde_json::from_str::<Value>(&rating.body).ok().and_then(|v| v["rating"].as_f64()).unwrap_or(0.0) as f32;
        }
        Ok(Some(e))
    }

    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz_offset_ms: i64, t: &Token) -> HttpRequest {
        step_request(steps(r, w)[0], r, w, t)
    }

    fn save_more(&self, r: &Remote, _m: Media, w: &Write, _tz_offset_ms: i64, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        steps(r, w).get(got.len()).map(|s| step_request(*s, r, w, t))
    }

    fn read_saved(&self, _body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        // The replies carry nothing useful; `read_saved_all` builds the entry.
        Err(TrackError::Permanent("the reply held no list entry".into()))
    }

    /// The replies say only that it worked, so the entry is what was asked on top of what was there.
    fn read_saved_all(&self, _got: &[HttpReply], _m: Media, w: &Write, r: &Remote) -> Result<ListEntry, TrackError> {
        let base = r.current.cloned().unwrap_or_default();
        let progress = w.progress.unwrap_or(base.progress);
        let list = list_of(r, w);
        Ok(ListEntry {
            entry_id: 0,
            progress,
            total: base.total,
            status: w.status.or(base.status).or_else(|| status_of(MANGAUPDATES, list)),
            score: w.score.unwrap_or(base.score),
            ..Default::default()
        })
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("POST", "/v1/lists/series/delete", Some(json!([r.id])), t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        request("GET", "/v1/account/profile", None, t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let name = v["username"].as_str().ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        // The person's number comes from the sign-in reply, not from here.
        Ok(Me { name: name.to_string(), user: String::new(), score: ScoreFormat::Decimal10 })
    }

    fn entry_url(&self, remote_id: i64, _m: Media) -> String {
        format!("https://www.mangaupdates.com/series/{}", base36(remote_id))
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

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn reply(status: u16, body: &str) -> HttpReply {
        HttpReply { status, retry_after_s: None, body: body.into() }
    }

    fn item() -> HttpReply {
        reply(200, include_str!("../testdata/mu_list_item.json"))
    }

    fn rating() -> HttpReply {
        reply(200, include_str!("../testdata/mu_rating.json"))
    }

    fn json(r: &HttpRequest) -> Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }

    fn held(progress: i32, status: Status) -> ListEntry {
        ListEntry { progress, status: Some(status), score: 8.5, ..Default::default() }
    }

    #[test]
    fn mu_search_leaves_out_novels_and_drama_cds() {
        let r = MangaUpdates.search("Frieren", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.mangaupdates.com/v1/series/search"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("\"drama cd\"") && b.contains("\"novel\""), "{b}");
        assert_eq!(json(&r)["search"], "Frieren");
        assert!(r.headers.contains(&("Authorization".into(), "Bearer tok-1".into())));
        assert!(!b.contains("tok-1"));
    }

    #[test]
    fn mu_reads_results_with_decoded_titles() {
        let f = MangaUpdates.read_found(include_str!("../testdata/mu_search.json"), Media::Manga).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].remote_id, f[0].title.as_str(), f[0].total, f[0].year), (1001, "Frieren & Co", 0, Some(2020)));
        assert_eq!(f[0].url, "https://www.mangaupdates.com/series/rt/sousou-no-frieren");
        assert_eq!((f[0].cover_url.as_str(), f[0].kind_word.as_str()), ("https://example.test/mu/1001.jpg", "Manga"));
        assert_eq!((f[1].remote_id, f[1].kind_word.as_str(), f[1].year, f[1].cover_url.as_str()), (1005, "Manhwa", None, ""));
        // One title (the id search) reads the same way.
        let one = MangaUpdates.read_found(include_str!("../testdata/mu_series.json"), Media::Manga).unwrap();
        assert_eq!((one.len(), one[0].remote_id, one[0].title.as_str()), (1, 1001, "Sousou no Frieren"));
    }

    #[test]
    fn mu_id_search_takes_decimal_or_base36() {
        let r = MangaUpdates.by_id_text("1001", Media::Manga, &tok()).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("GET", "https://api.mangaupdates.com/v1/series/1001"));
        let r = MangaUpdates.by_id_text("rt", Media::Manga, &tok()).unwrap();
        assert!(r.url.ends_with("/v1/series/1001"), "{}", r.url);
        assert!(MangaUpdates.by_id_text("x y", Media::Manga, &tok()).is_none());
        assert!(MangaUpdates.by_id_text("", Media::Manga, &tok()).is_none());
        assert!(MangaUpdates.by_id_text("-5", Media::Manga, &tok()).is_none());
        assert!(MangaUpdates.by_id(1001, Media::Manga, &tok()).url.ends_with("/v1/series/1001"));
        assert!(MangaUpdates.missing_is_404());
    }

    #[test]
    fn mu_entry_is_the_list_item_then_its_rating() {
        let r = Remote { id: 1001, ..Default::default() };
        let first = MangaUpdates.get_entry(&r, Media::Manga, &tok());
        assert_eq!((first.method, first.url.as_str()), ("GET", "https://api.mangaupdates.com/v1/lists/series/1001"));
        let more = MangaUpdates.entry_more(&r, Media::Manga, &[item()], &tok()).unwrap();
        assert_eq!((more.method, more.url.as_str()), ("GET", "https://api.mangaupdates.com/v1/series/1001/rating"));
        assert!(MangaUpdates.entry_more(&r, Media::Manga, &[item(), rating()], &tok()).is_none());
        let e = MangaUpdates.read_entry_all(&[item(), rating()], Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.status, e.score, e.entry_id, e.total), (42, Some(Status::Reading), 8.5, 0, 0));
    }

    #[test]
    fn a_list_item_in_the_first_list_is_reading_not_empty() {
        let wish = reply(200, r#"{"series":{"id":1001},"list_id":1,"status":{"chapter":0}}"#);
        let e = MangaUpdates.read_entry_all(&[wish, reply(404, "{}")], Media::Manga).unwrap().unwrap();
        assert_eq!(e.status, Some(Status::Planned));
        let first = reply(200, r#"{"series":{"id":1001},"list_id":0,"status":{"chapter":null}}"#);
        let e = MangaUpdates.read_entry_all(&[first], Media::Manga).unwrap().unwrap();
        assert_eq!((e.status, e.progress), (Some(Status::Reading), 0));
        assert!(MangaUpdates.read_entry_all(&[reply(200, r#"{"status":"exception"}"#)], Media::Manga).is_err());
    }

    #[test]
    fn a_missing_rating_is_no_score() {
        let e = MangaUpdates.read_entry_all(&[item(), reply(404, r#"{"status":"exception","reason":"no rating"}"#)], Media::Manga).unwrap().unwrap();
        assert_eq!((e.score, e.progress), (0.0, 42));
        let e = MangaUpdates.read_entry_all(&[item(), reply(200, "{}")], Media::Manga).unwrap().unwrap();
        assert_eq!(e.score, 0.0);
        let e = MangaUpdates.read_entry_all(&[item(), reply(500, "oops")], Media::Manga).unwrap().unwrap();
        assert_eq!(e.score, 0.0, "a failed rating read is no score, as Mihon");
    }

    #[test]
    fn mu_saves_the_list_then_the_score() {
        let cur = held(42, Status::Reading);
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), score: Some(7.5), ..Default::default() };
        let req = MangaUpdates.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((req.method, req.url.as_str()), ("POST", "https://api.mangaupdates.com/v1/lists/series/update"));
        let b = req.body.clone().unwrap();
        assert!(b.contains("\"chapter\":43") && b.contains("\"list_id\":0") && b.contains("\"id\":1001"), "{b}");
        let ok = reply(200, "{}");
        let next = MangaUpdates.save_more(&r, Media::Manga, &w, 0, std::slice::from_ref(&ok), &tok()).unwrap();
        assert_eq!((next.method, next.url.as_str()), ("PUT", "https://api.mangaupdates.com/v1/series/1001/rating"));
        assert!(next.body.clone().unwrap().contains("\"rating\":7.5"));
        assert!(MangaUpdates.save_more(&r, Media::Manga, &w, 0, &[ok.clone(), ok], &tok()).is_none());
    }

    #[test]
    fn mu_update_keeps_the_list_the_title_is_on() {
        let cur = held(42, Status::OnHold);
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let b = MangaUpdates.save(&r, Media::Manga, &Write { progress: Some(43), ..Default::default() }, 0, &tok()).body.unwrap();
        assert!(b.contains("\"list_id\":4") && b.contains("\"chapter\":43"), "{b}");
        let b = MangaUpdates.save(&r, Media::Manga, &Write { status: Some(Status::Completed), ..Default::default() }, 0, &tok()).body.unwrap();
        assert!(b.contains("\"list_id\":2") && b.contains("\"chapter\":42"), "{b}");
    }

    #[test]
    fn mu_adds_then_updates() {
        let r = Remote { id: 1001, ..Default::default() };
        let w = Write { progress: Some(3), ..Default::default() };
        let add = MangaUpdates.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((add.method, add.url.as_str()), ("POST", "https://api.mangaupdates.com/v1/lists/series"));
        assert_eq!(json(&add), serde_json::json!([{"series": {"id": 1001}, "list_id": 0}]));
        let ok = reply(200, "{}");
        let update = MangaUpdates.save_more(&r, Media::Manga, &w, 0, std::slice::from_ref(&ok), &tok()).unwrap();
        assert_eq!(update.url, "https://api.mangaupdates.com/v1/lists/series/update");
        assert_eq!(json(&update), serde_json::json!([{"series": {"id": 1001}, "list_id": 0, "status": {"chapter": 3}}]));
        assert!(MangaUpdates.save_more(&r, Media::Manga, &w, 0, &[ok.clone(), ok], &tok()).is_none());
        // A title added with nothing read goes to the wish list, and no update follows.
        let w = Write { status: Some(Status::Planned), ..Default::default() };
        let add = MangaUpdates.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!(json(&add)[0]["list_id"], 1);
        assert!(MangaUpdates.save_more(&r, Media::Manga, &w, 0, &[reply(200, "{}")], &tok()).is_some(), "the status goes with an update");
    }

    #[test]
    fn a_zero_score_deletes_the_rating() {
        let cur = held(42, Status::Reading);
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { score: Some(0.0), ..Default::default() };
        let first = MangaUpdates.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((first.method, first.url.as_str()), ("DELETE", "https://api.mangaupdates.com/v1/series/1001/rating"));
        assert!(first.body.is_none());
        assert!(MangaUpdates.save_more(&r, Media::Manga, &w, 0, &[reply(200, "{}")], &tok()).is_none(), "a score alone is one request");
    }

    #[test]
    fn mu_remove_and_whoami() {
        let r = MangaUpdates.remove(&Remote { id: 1001, ..Default::default() }, Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.mangaupdates.com/v1/lists/series/delete"));
        assert_eq!(json(&r), serde_json::json!([1001]));
        let w = MangaUpdates.whoami(&tok());
        assert_eq!((w.method, w.url.as_str()), ("GET", "https://api.mangaupdates.com/v1/account/profile"));
        assert_eq!(
            MangaUpdates.read_whoami(include_str!("../testdata/mu_profile.json")).unwrap(),
            Me { name: "Holo Tester".into(), user: String::new(), score: ScoreFormat::Decimal10 }
        );
        assert!(MangaUpdates.read_whoami("{}").is_err());
    }

    #[test]
    fn what_a_save_did_is_built_from_what_was_asked() {
        let cur = held(42, Status::Reading);
        let r = Remote { id: 1001, current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), score: Some(7.5), ..Default::default() };
        let e = MangaUpdates.read_saved_all(&[reply(200, "{}"), reply(200, "{}")], Media::Manga, &w, &r).unwrap();
        assert_eq!((e.progress, e.status, e.score), (43, Some(Status::Reading), 7.5));
        let new = Remote { id: 1001, ..Default::default() };
        let e = MangaUpdates.read_saved_all(&[reply(200, "{}")], Media::Manga, &Write { progress: Some(3), ..Default::default() }, &new).unwrap();
        assert_eq!((e.progress, e.status, e.score), (3, Some(Status::Reading), 0.0));
        let e = MangaUpdates.read_saved_all(&[reply(200, "{}")], Media::Manga, &Write::default(), &new).unwrap();
        assert_eq!(e.status, Some(Status::Planned));
    }

    #[test]
    fn mu_is_one_of_the_sites_and_prints_no_token() {
        assert!(crate::api::api(crate::trackers::MANGAUPDATES).is_some());
        assert!(!format!("{:?}", MangaUpdates.get_entry(&Remote::default(), Media::Manga, &tok())).contains("tok-1"));
        assert_eq!(MangaUpdates.entry_url(1001, Media::Manga), "https://www.mangaupdates.com/series/rt");
    }
}
