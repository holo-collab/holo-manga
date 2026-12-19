use crate::api::{Api, Me, Remote};
use crate::entry::{Found, ListEntry, Write};
use crate::error::{TrackError, sort_reply};
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Value, json};

/// Komga: the title's own address is the series (or read list) address. Every request goes
/// through the Komga extension's client, which carries the server sign-in; nothing is signed here.
pub struct Komga;

const READLIST: &str = "/api/v1/readlists";

fn request(method: &'static str, url: String, source: i64, body: Option<String>) -> HttpRequest {
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    HttpRequest { method, url, headers, body, via_source: Some(source), timeout_s: None }
}

/// Series have the newer progress address; read lists keep the older one under their own.
fn progress_url(url: &str) -> String {
    format!("{}/read-progress/tachiyomi", url.replace("/api/v1/series/", "/api/v2/series/"))
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

/// Not read / read / part read, from the counts the server keeps.
fn status_of_counts(total: i64, read: i64, unread: i64) -> Status {
    if total == unread {
        Status::Planned
    } else if total == read {
        Status::Completed
    } else {
        Status::Reading
    }
}

/// The entry from a progress reply: the newer shape (a number to read up to and the highest
/// number) or the older one (a place in the list).
fn entry_of_progress(p: &Value) -> ListEntry {
    let count = |k: &str| p[k].as_i64().unwrap_or(0);
    let (progress, total) = match p["lastReadContinuousNumberSort"].as_f64() {
        Some(last) => (last, p["maxNumberSort"].as_f64().unwrap_or(0.0)),
        None => (p["lastReadContinuousIndex"].as_f64().unwrap_or(0.0), count("booksCount") as f64),
    };
    ListEntry {
        progress: progress.max(0.0) as i32,
        total: total.max(0.0) as i32,
        status: Some(status_of_counts(count("booksCount"), count("booksReadCount"), count("booksUnreadCount"))),
        ..Default::default()
    }
}

impl Api for Komga {
    /// Never searched: titles are matched by their own address.
    fn search(&self, _q: &str, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn by_id(&self, _id: i64, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn read_found(&self, _body: &str, _m: Media) -> Result<Vec<Found>, TrackError> {
        Ok(Vec::new())
    }

    fn get_entry(&self, r: &Remote, _m: Media, _t: &Token) -> HttpRequest {
        request("GET", r.url.to_string(), r.source, None)
    }

    fn entry_more(&self, r: &Remote, _m: Media, got: &[HttpReply], _t: &Token) -> Option<HttpRequest> {
        (got.len() == 1).then(|| request("GET", progress_url(r.url), r.source, None))
    }

    /// The series alone has the counts but not the place read to; used only when no more is asked.
    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        Ok(Some(entry_of_progress(&parse(body)?)))
    }

    fn read_entry_all(&self, got: &[HttpReply], m: Media) -> Result<Option<ListEntry>, TrackError> {
        let (Some(series), Some(progress)) = (got.first(), got.get(1)) else {
            return match got.first() {
                Some(only) => self.read_entry(&only.body, m),
                None => Err(TrackError::Permanent("the site gave no reply".into())),
            };
        };
        sort_reply(series)?;
        parse(&series.body)?;
        sort_reply(progress)?;
        Ok(Some(entry_of_progress(&parse(&progress.body)?)))
    }

    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz: i64, _t: &Token) -> HttpRequest {
        let n = w.progress.unwrap_or_else(|| r.current.map_or(0, |c| c.progress));
        let body = if r.url.contains(READLIST) { json!({ "lastBookRead": n }) } else { json!({ "lastBookNumberSortRead": f64::from(n) }) };
        request("PUT", progress_url(r.url), r.source, Some(body.to_string()))
    }

    /// After the write, the title is read again: the series, then its progress.
    fn save_more(&self, r: &Remote, m: Media, _w: &Write, _tz: i64, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        match got.len() {
            1 => Some(self.get_entry(r, m, t)),
            2 => Some(request("GET", progress_url(r.url), r.source, None)),
            _ => None,
        }
    }

    fn read_saved(&self, body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        Ok(entry_of_progress(&parse(body)?))
    }

    fn read_saved_all(&self, got: &[HttpReply], m: Media, _w: &Write, _r: &Remote) -> Result<ListEntry, TrackError> {
        // The first reply is the write's own.
        match got.get(1..) {
            Some(rest) if !rest.is_empty() => self.read_entry_all(rest, m)?.ok_or(TrackError::NotFound),
            _ => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }

    /// Never sent: a link is only ever unlinked.
    fn remove(&self, _r: &Remote, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    /// Not used: the person is the one signed in on the server through the extension.
    fn whoami(&self, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn read_whoami(&self, _body: &str) -> Result<Me, TrackError> {
        Ok(Me { name: crate::trackers::tracker(crate::trackers::KOMGA).map_or("Komga", |t| t.name).to_string(), user: String::new(), score: ScoreFormat::NoScore })
    }

    fn entry_url(&self, _remote_id: i64, _m: Media) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpReply;
    use crate::trackers::Status;

    const SERIES: &str = include_str!("../testdata/komga_series.json");
    const LIST: &str = include_str!("../testdata/komga_readlist.json");
    const V2: &str = include_str!("../testdata/komga_progress_v2.json");
    const V1: &str = include_str!("../testdata/komga_progress_v1.json");

    fn tok() -> Token {
        Token::new(String::new())
    }
    fn ok(body: &str) -> HttpReply {
        HttpReply { status: 200, retry_after_s: None, body: body.into() }
    }
    fn series_at<'a>() -> Remote<'a> {
        Remote { url: "http://k.test/api/v1/series/0A1", source: 42, ..Default::default() }
    }

    #[test]
    fn komga_reads_series_then_its_progress() {
        let r = series_at();
        let first = Komga.get_entry(&r, Media::Manga, &tok());
        assert_eq!((first.method, first.url.as_str(), first.via_source), ("GET", "http://k.test/api/v1/series/0A1", Some(42)));
        let mut got = vec![ok(SERIES)];
        let more = Komga.entry_more(&r, Media::Manga, &got, &tok()).expect("the progress is asked for");
        assert_eq!((more.method, more.url.as_str(), more.via_source), ("GET", "http://k.test/api/v2/series/0A1/read-progress/tachiyomi", Some(42)));
        got.push(ok(V2));
        assert!(Komga.entry_more(&r, Media::Manga, &got, &tok()).is_none());
        let e = Komga.read_entry_all(&got, Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status), (2, 4, Some(Status::Reading)));
    }

    #[test]
    fn komga_writes_the_last_number_read() {
        let r = series_at();
        let w = Write { progress: Some(4), ..Default::default() };
        let put = Komga.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((put.method, put.url.as_str(), put.via_source), ("PUT", "http://k.test/api/v2/series/0A1/read-progress/tachiyomi", Some(42)));
        assert_eq!(put.body.as_deref(), Some("{\"lastBookNumberSortRead\":4.0}"));
        assert!(put.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v == "application/json"));
        let mut got = vec![HttpReply { status: 204, retry_after_s: None, body: String::new() }];
        let again = Komga.save_more(&r, Media::Manga, &w, 0, &got, &tok()).unwrap();
        assert_eq!((again.method, again.url.as_str()), ("GET", "http://k.test/api/v1/series/0A1"));
        got.push(ok(SERIES));
        let again = Komga.save_more(&r, Media::Manga, &w, 0, &got, &tok()).unwrap();
        assert_eq!(again.url, "http://k.test/api/v2/series/0A1/read-progress/tachiyomi");
        got.push(ok(V2));
        assert!(Komga.save_more(&r, Media::Manga, &w, 0, &got, &tok()).is_none());
        let e = Komga.read_saved_all(&got, Media::Manga, &w, &r).unwrap();
        assert_eq!((e.progress, e.total), (2, 4));
    }

    #[test]
    fn a_komga_read_list_uses_its_older_progress() {
        let r = Remote { url: "http://k.test/api/v1/readlists/0R1", source: 42, ..Default::default() };
        let w = Write { progress: Some(4), ..Default::default() };
        let put = Komga.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!(put.url, "http://k.test/api/v1/readlists/0R1/read-progress/tachiyomi");
        assert_eq!(put.body.as_deref(), Some("{\"lastBookRead\":4}"));
        let more = Komga.entry_more(&r, Media::Manga, &[ok(LIST)], &tok()).unwrap();
        assert_eq!(more.url, "http://k.test/api/v1/readlists/0R1/read-progress/tachiyomi");
        let e = Komga.read_entry_all(&[ok(LIST), ok(V1)], Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status), (2, 3, Some(Status::Reading)));
    }

    #[test]
    fn the_status_comes_from_the_counts() {
        let unread = r#"{"booksCount":5,"booksReadCount":0,"booksUnreadCount":5,"booksInProgressCount":0,"lastReadContinuousNumberSort":0.0,"maxNumberSort":5.0}"#;
        let done = r#"{"booksCount":5,"booksReadCount":5,"booksUnreadCount":0,"booksInProgressCount":0,"lastReadContinuousNumberSort":5.0,"maxNumberSort":5.0}"#;
        let status = |p: &str| Komga.read_entry_all(&[ok(SERIES), ok(p)], Media::Manga).unwrap().unwrap().status;
        assert_eq!(status(unread), Some(Status::Planned));
        assert_eq!(status(done), Some(Status::Completed));
        assert_eq!(status(V2), Some(Status::Reading));
    }

    #[test]
    fn a_reply_that_is_not_json_is_a_plain_failure() {
        assert!(matches!(Komga.read_entry_all(&[ok("<html>"), ok("<html>")], Media::Manga), Err(TrackError::Permanent(_))));
        assert!(matches!(Komga.read_entry_all(&[ok(SERIES), HttpReply { status: 404, retry_after_s: None, body: String::new() }], Media::Manga), Err(TrackError::NotFound)));
    }
}
