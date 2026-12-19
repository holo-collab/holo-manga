use crate::api::{Api, Me, Remote};
use crate::entry::{Found, ListEntry, Write};
use crate::error::{TrackError, sort_reply};
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Value, json};

/// Suwayomi: GraphQL at the server's own address, through the Suwayomi extension's client. The
/// title's address is `<server>/manga/<number>`. Chapters are only ever marked read here, never deleted.
pub struct Suwayomi;

const MANGA: &str = "query SuwayomiGetManga($mangaId: Int!) { manga(id: $mangaId) { description id status thumbnailUrl title url chapters { totalCount } latestReadChapter { chapterNumber } unreadCount } }";
const UNREAD: &str = "query SuwayomiGetMangaUnreadChapters($mangaId: Int!, $chapterNumber: Float!) { chapters(condition: { mangaId: $mangaId, isRead: false }, filter: { and: [{ chapterNumber: { lessThanOrEqualTo: $chapterNumber } }, { chapterNumber: { greaterThan: 0 } }] }) { nodes { id chapterNumber } } }";
const MARK: &str = "mutation SuwayomiMarkChaptersRead($chapters: [Int!]!) { updateChapters(input: { ids: $chapters, patch: { isRead: true } }) { __typename } }";
const TRACK: &str = "mutation SuwayomiUpdateMangaProgress($mangaId: Int!) { trackProgress(input: { mangaId: $mangaId }) { __typename } }";

/// The server's address: everything before the last `/manga/`.
fn base_of(url: &str) -> &str {
    url.rfind("/manga/").map_or(url.trim_end_matches('/'), |i| &url[..i])
}

fn manga_id(r: &Remote) -> i64 {
    r.url.rfind("/manga/").and_then(|i| r.url[i + 7..].trim_end_matches('/').parse().ok()).unwrap_or(r.id)
}

fn graphql(r: &Remote, query: &str, vars: Value) -> HttpRequest {
    HttpRequest {
        method: "POST",
        url: format!("{}/api/graphql", base_of(r.url)),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some(json!({ "query": query, "variables": vars }).to_string()),
        via_source: Some(r.source),
        timeout_s: None,
    }
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

fn has_errors(v: &Value) -> bool {
    v["errors"].as_array().is_some_and(|e| !e.is_empty())
}

/// The ids of the chapters the first reply of a save found to mark.
fn ids_of(reply: &HttpReply) -> Vec<i64> {
    parse(&reply.body).ok().map(|v| v["data"]["chapters"]["nodes"].as_array().into_iter().flatten().filter_map(|n| n["id"].as_i64()).collect()).unwrap_or_default()
}

fn read_manga(reply: &HttpReply) -> Result<ListEntry, TrackError> {
    sort_reply(reply)?;
    let v = parse(&reply.body)?;
    let m = &v["data"]["manga"];
    if m.is_null() {
        return Err(if has_errors(&v) { TrackError::NotFound } else { TrackError::Permanent("the reply could not be read".into()) });
    }
    let total = m["chapters"]["totalCount"].as_i64().unwrap_or(0);
    let unread = m["unreadCount"].as_i64().unwrap_or(0);
    let status = if unread == total {
        Status::Planned
    } else if unread == 0 {
        Status::Completed
    } else {
        Status::Reading
    };
    Ok(ListEntry {
        progress: m["latestReadChapter"]["chapterNumber"].as_f64().unwrap_or(0.0).max(0.0) as i32,
        total: total as i32,
        status: Some(status),
        ..Default::default()
    })
}

impl Api for Suwayomi {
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
        graphql(r, MANGA, json!({ "mangaId": manga_id(r) }))
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        read_manga(&HttpReply { status: 200, retry_after_s: None, body: body.to_string() }).map(Some)
    }

    fn read_entry_all(&self, got: &[HttpReply], _m: Media) -> Result<Option<ListEntry>, TrackError> {
        match got.first() {
            Some(first) => read_manga(first).map(Some),
            None => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }

    /// First the unread chapters up to the number; `save_more` marks them and reads back.
    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz: i64, _t: &Token) -> HttpRequest {
        let n = w.progress.unwrap_or_else(|| r.current.map_or(0, |c| c.progress));
        graphql(r, UNREAD, json!({ "mangaId": manga_id(r), "chapterNumber": f64::from(n) }))
    }

    /// Chapters to mark: mark them, tell the server to follow up, read back. None to mark: read back.
    fn save_more(&self, r: &Remote, _m: Media, _w: &Write, _tz: i64, got: &[HttpReply], _t: &Token) -> Option<HttpRequest> {
        let ids = ids_of(got.first()?);
        let read_back = || graphql(r, MANGA, json!({ "mangaId": manga_id(r) }));
        match (ids.is_empty(), got.len()) {
            (true, 1) => Some(read_back()),
            (false, 1) => Some(graphql(r, MARK, json!({ "chapters": ids }))),
            (false, 2) => Some(graphql(r, TRACK, json!({ "mangaId": manga_id(r) }))),
            (false, 3) => Some(read_back()),
            _ => None,
        }
    }

    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError> {
        self.read_entry(body, m)?.ok_or(TrackError::NotFound)
    }

    fn read_saved_all(&self, got: &[HttpReply], _m: Media, _w: &Write, _r: &Remote) -> Result<ListEntry, TrackError> {
        // The mark itself must have gone through; the follow-up (trackProgress) is the server's own business.
        if got.len() >= 2 && !ids_of(&got[0]).is_empty() {
            sort_reply(&got[1])?;
            if has_errors(&parse(&got[1].body)?) {
                return Err(TrackError::Permanent("the server refused to mark the chapters".into()));
            }
        }
        match got.last() {
            Some(last) => read_manga(last),
            None => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }

    fn remove(&self, _r: &Remote, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn whoami(&self, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn read_whoami(&self, _body: &str) -> Result<Me, TrackError> {
        Ok(Me { name: crate::trackers::tracker(crate::trackers::SUWAYOMI).map_or("Suwayomi", |t| t.name).to_string(), user: String::new(), score: ScoreFormat::NoScore })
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
    use serde_json::Value;

    const MANGA: &str = include_str!("../testdata/suwa_manga.json");
    const CHAPTERS: &str = include_str!("../testdata/suwa_chapters.json");
    const OK_MARK: &str = r#"{"data":{"updateChapters":{"__typename":"UpdateChaptersPayload"}}}"#;
    const OK_TRACK: &str = r#"{"data":{"trackProgress":{"__typename":"TrackProgressPayload"}}}"#;

    fn tok() -> Token {
        Token::new(String::new())
    }
    fn ok(body: &str) -> HttpReply {
        HttpReply { status: 200, retry_after_s: None, body: body.into() }
    }
    fn at<'a>() -> Remote<'a> {
        Remote { url: "http://sw.test:4567/manga/7", source: 9, id: 7, ..Default::default() }
    }
    fn query(r: &HttpRequest) -> String {
        serde_json::from_str::<Value>(r.body.as_deref().unwrap()).unwrap()["query"].as_str().unwrap().to_string()
    }
    fn vars(r: &HttpRequest) -> Value {
        serde_json::from_str::<Value>(r.body.as_deref().unwrap()).unwrap()["variables"].clone()
    }

    #[test]
    fn suwayomi_reads_the_manga_through_the_source() {
        let r = Suwayomi.get_entry(&at(), Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str(), r.via_source), ("POST", "http://sw.test:4567/api/graphql", Some(9)));
        assert!(query(&r).contains("latestReadChapter") && query(&r).contains("unreadCount") && query(&r).contains("totalCount"));
        assert_eq!(vars(&r)["mangaId"], 7);
        assert!(Suwayomi.entry_more(&at(), Media::Manga, &[ok(MANGA)], &tok()).is_none());
        let e = Suwayomi.read_entry_all(&[ok(MANGA)], Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status), (2, 4, Some(Status::Reading)));
    }

    #[test]
    fn a_title_the_server_does_not_have_is_not_found() {
        // Recorded from Suwayomi v2.4: a status 200 with only an "errors" list.
        let gone = include_str!("../testdata/suwa_manga_missing.json");
        assert_eq!(Suwayomi.read_entry_all(&[ok(gone)], Media::Manga), Err(TrackError::NotFound));
    }

    #[test]
    fn the_status_comes_from_the_unread_count() {
        let s = |unread: i32| Suwayomi.read_entry_all(&[ok(&MANGA.replace("\"unreadCount\":2", &format!("\"unreadCount\":{unread}")))], Media::Manga).unwrap().unwrap().status;
        assert_eq!((s(4), s(2), s(0)), (Some(Status::Planned), Some(Status::Reading), Some(Status::Completed)));
    }

    #[test]
    fn suwayomi_marks_only_unread_chapters_up_to_the_number_and_never_deletes() {
        let w = Write { progress: Some(4), ..Default::default() };
        let mut sent = vec![Suwayomi.save(&at(), Media::Manga, &w, 0, &tok())];
        assert_eq!(vars(&sent[0])["mangaId"], 7);
        assert_eq!(vars(&sent[0])["chapterNumber"], 4.0);
        assert!(query(&sent[0]).contains("isRead") && query(&sent[0]).contains("lessThanOrEqualTo"));
        let mut got = vec![ok(CHAPTERS)];
        for reply in [OK_MARK, OK_TRACK] {
            let n = Suwayomi.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).expect("a next step");
            sent.push(n);
            got.push(ok(reply));
        }
        let mark = &sent[1];
        assert!(query(mark).contains("updateChapters") && query(mark).contains("isRead"), "{}", query(mark));
        assert_eq!(vars(mark)["chapters"], serde_json::json!([1, 2]));
        assert!(query(&sent[2]).contains("trackProgress"));
        let last = Suwayomi.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).expect("the read back");
        sent.push(last);
        got.push(ok(MANGA));
        assert!(Suwayomi.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).is_none());
        assert!(sent.iter().all(|r| r.via_source == Some(9)));
        for r in &sent {
            let b = r.body.as_deref().unwrap();
            assert!(!b.contains("deleteDownloadedChapters") && !b.to_lowercase().contains("delete"), "{b}");
        }
        let e = Suwayomi.read_saved_all(&got, Media::Manga, &w, &at()).unwrap();
        assert_eq!((e.progress, e.total), (2, 4));
    }

    #[test]
    fn nothing_to_mark_skips_to_reading_back() {
        let w = Write { progress: Some(4), ..Default::default() };
        let empty = r#"{"data":{"chapters":{"nodes":[]}}}"#;
        let mut got = vec![ok(empty)];
        let n = Suwayomi.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).unwrap();
        assert!(query(&n).contains("latestReadChapter"), "{}", query(&n));
        got.push(ok(MANGA));
        assert!(Suwayomi.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).is_none());
        assert!(Suwayomi.read_saved_all(&got, Media::Manga, &w, &at()).is_ok());
    }

    #[test]
    fn a_refused_mark_is_a_failure_not_a_quiet_success() {
        let w = Write { progress: Some(4), ..Default::default() };
        let bad = r#"{"errors":[{"message":"no"}],"data":null}"#;
        let got = [ok(CHAPTERS), ok(bad), ok(OK_TRACK), ok(MANGA)];
        assert!(matches!(Suwayomi.read_saved_all(&got, Media::Manga, &w, &at()), Err(TrackError::Permanent(_))));
    }

    #[test]
    fn a_manga_the_server_no_longer_has_is_not_found() {
        let gone = r#"{"data":{"manga":null},"errors":[{"message":"x"}]}"#;
        assert!(matches!(Suwayomi.read_entry_all(&[ok(gone)], Media::Manga), Err(TrackError::NotFound)));
    }

    #[test]
    fn the_base_is_the_address_before_the_manga_part() {
        let r = Remote { url: "https://host.test/suwa/manga/12", source: 9, ..Default::default() };
        let q = Suwayomi.get_entry(&r, Media::Manga, &tok());
        assert_eq!(q.url, "https://host.test/suwa/api/graphql");
        assert_eq!(vars(&q)["mangaId"], 12);
    }
}
