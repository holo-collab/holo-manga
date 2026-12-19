use crate::api::{Api, Me, Remote, pct};
use crate::entry::{Found, ListEntry, Write};
use crate::error::{TrackError, sort_reply};
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::Value;

/// Kavita: requests go over the plain network with a token asked for from the key the Kavita
/// extension saved (see `authenticate`). The title's address is the series address.
pub struct Kavita;

fn request(method: &'static str, url: String, body: Option<&str>, t: &Token) -> HttpRequest {
    let mut headers = vec![("Authorization".to_string(), format!("Bearer {}", t.expose())), ("Accept".to_string(), "application/json".to_string())];
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    HttpRequest { method, url, headers, body: body.map(str::to_string), via_source: None, timeout_s: None }
}

/// The request that swaps the extension's saved key for a token. The key rides in the address,
/// which no log or printout shows. It never goes through the gate.
pub fn authenticate(api_url: &str, key: &Token) -> HttpRequest {
    HttpRequest {
        method: "POST",
        url: format!("{}/Plugin/authenticate?apiKey={}&pluginName=Tachiyomi-Kavita", api_url.trim_end_matches('/'), pct(key.expose())),
        headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
        body: Some("{}".into()),
        via_source: None,
        timeout_s: None,
    }
}

/// The token out of the authenticate reply.
pub fn read_token(body: &str) -> Result<Token, TrackError> {
    let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    match v["token"].as_str().filter(|t| !t.is_empty()) {
        Some(t) => Ok(Token::new(t.to_string())),
        None => Err(TrackError::Permanent("the site gave no token".into())),
    }
}

/// The server's own address: everything before `/api/`, then `/api`.
fn api_of(url: &str) -> String {
    format!("{}/api", url.split("/api/").next().unwrap_or(url))
}

/// The series number: the last part of the address.
fn series_id(url: &str) -> &str {
    url.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

fn parse(body: &str) -> Result<Value, TrackError> {
    serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))
}

/// Chapters in the series, ignoring volumes; a volume of one unnumbered file counts as a chapter.
/// A file with no chapter number is "0" on an older server and "-100000" on a newer one (0.9.1.4
/// was seen), so any number up to 0 means unnumbered.
fn total_of(volumes: &Value) -> i32 {
    let (mut by_volume, mut max_chapter) = (0i64, 0i64);
    for v in volumes.as_array().into_iter().flatten() {
        let numbers: Vec<f32> = v["chapters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["number"].as_str().and_then(|n| n.replace(',', ".").trim().parse::<f32>().ok()))
            .collect();
        let Some(top) = numbers.into_iter().reduce(f32::max) else { continue };
        if top <= 0.0 {
            by_volume += 1;
        } else if top > max_chapter as f32 {
            max_chapter = top as i64;
        }
    }
    max_chapter.max(by_volume) as i32
}

impl Api for Kavita {
    fn search(&self, _q: &str, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn by_id(&self, _id: i64, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn read_found(&self, _body: &str, _m: Media) -> Result<Vec<Found>, TrackError> {
        Ok(Vec::new())
    }

    fn get_entry(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        request("GET", r.url.to_string(), None, t)
    }

    /// The series, then its volumes (for the total), then the latest chapter read.
    fn entry_more(&self, r: &Remote, _m: Media, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        let (api, id) = (api_of(r.url), series_id(r.url));
        match got.len() {
            1 => Some(request("GET", format!("{api}/Series/volumes?seriesId={id}"), None, t)),
            2 => Some(request("GET", format!("{api}/Tachiyomi/latest-chapter?seriesId={id}"), None, t)),
            _ => None,
        }
    }

    fn read_entry(&self, body: &str, _m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        let (pages, read) = (v["pages"].as_i64().unwrap_or(0), v["pagesRead"].as_i64().unwrap_or(0));
        let status = if read == pages {
            Status::Completed
        } else if read == 0 {
            Status::Planned
        } else {
            Status::Reading
        };
        Ok(Some(ListEntry { status: Some(status), ..Default::default() }))
    }

    fn read_entry_all(&self, got: &[HttpReply], m: Media) -> Result<Option<ListEntry>, TrackError> {
        let Some(series) = got.first() else { return Err(TrackError::Permanent("the site gave no reply".into())) };
        sort_reply(series)?;
        let mut e = self.read_entry(&series.body, m)?.unwrap_or_default();
        if let Some(volumes) = got.get(1) {
            sort_reply(volumes)?;
            e.total = total_of(&parse(&volumes.body)?);
        }
        if let Some(latest) = got.get(2) {
            sort_reply(latest)?;
            // 204 says nothing has been read.
            if latest.status == 200 {
                let n = parse(&latest.body)?["number"].as_str().and_then(|n| n.replace(',', ".").trim().parse::<f32>().ok()).unwrap_or(0.0);
                e.progress = n.max(0.0) as i32;
            }
        }
        Ok(Some(e))
    }

    fn save(&self, r: &Remote, _m: Media, w: &Write, _tz: i64, t: &Token) -> HttpRequest {
        let n = w.progress.unwrap_or_else(|| r.current.map_or(0, |c| c.progress));
        request("POST", format!("{}/Tachiyomi/mark-chapter-until-as-read?seriesId={}&chapterNumber={n}", api_of(r.url), series_id(r.url)), Some("{}"), t)
    }

    /// After the write, the title is read again: series, volumes, latest chapter.
    fn save_more(&self, r: &Remote, m: Media, _w: &Write, _tz: i64, got: &[HttpReply], t: &Token) -> Option<HttpRequest> {
        match got.len() {
            1 => Some(self.get_entry(r, m, t)),
            2.. if got.len() <= 3 => self.entry_more(r, m, &got[1..], t),
            _ => None,
        }
    }

    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError> {
        self.read_entry(body, m)?.ok_or(TrackError::NotFound)
    }

    fn read_saved_all(&self, got: &[HttpReply], m: Media, _w: &Write, _r: &Remote) -> Result<ListEntry, TrackError> {
        match got.get(1..) {
            Some(rest) if !rest.is_empty() => self.read_entry_all(rest, m)?.ok_or(TrackError::NotFound),
            _ => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }

    fn remove(&self, _r: &Remote, _m: Media, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn whoami(&self, _t: &Token) -> HttpRequest {
        HttpRequest::default()
    }

    fn read_whoami(&self, _body: &str) -> Result<Me, TrackError> {
        Ok(Me { name: crate::trackers::tracker(crate::trackers::KAVITA).map_or("Kavita", |t| t.name).to_string(), user: String::new(), score: ScoreFormat::NoScore })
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

    const SERIES: &str = include_str!("../testdata/kavita_series.json");
    const VOLUMES: &str = include_str!("../testdata/kavita_volumes.json");
    const LATEST: &str = include_str!("../testdata/kavita_latest.json");
    const TOKEN: &str = include_str!("../testdata/kavita_token.json");

    fn tok() -> Token {
        Token::new("jwt-1".into())
    }
    fn ok(body: &str) -> HttpReply {
        HttpReply { status: 200, retry_after_s: None, body: body.into() }
    }
    fn at<'a>() -> Remote<'a> {
        Remote { url: "http://kv.test/api/Series/12", source: 7, ..Default::default() }
    }

    #[test]
    fn kavita_marks_up_to_a_chapter() {
        let w = Write { progress: Some(4), ..Default::default() };
        let r = Kavita.save(&at(), Media::Manga, &w, 0, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "http://kv.test/api/Tachiyomi/mark-chapter-until-as-read?seriesId=12&chapterNumber=4"));
        assert_eq!(r.body.as_deref(), Some("{}"));
        assert_eq!(r.via_source, None, "Kavita goes over the plain network");
        assert!(r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer jwt-1"), "{:?}", r.headers);
        // then the reads again, in order
        let mut got = vec![ok("{}")];
        let urls: Vec<String> = (0..3)
            .map(|_| {
                let n = Kavita.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).unwrap();
                got.push(ok("{}"));
                n.url
            })
            .collect();
        assert_eq!(urls, vec!["http://kv.test/api/Series/12", "http://kv.test/api/Series/volumes?seriesId=12", "http://kv.test/api/Tachiyomi/latest-chapter?seriesId=12"]);
        assert!(Kavita.save_more(&at(), Media::Manga, &w, 0, &got, &tok()).is_none());
    }

    #[test]
    fn kavita_reads_total_and_latest_chapter() {
        let first = Kavita.get_entry(&at(), Media::Manga, &tok());
        assert_eq!((first.method, first.url.as_str(), first.via_source), ("GET", "http://kv.test/api/Series/12", None));
        let mut got = vec![ok(SERIES)];
        let v = Kavita.entry_more(&at(), Media::Manga, &got, &tok()).unwrap();
        assert_eq!(v.url, "http://kv.test/api/Series/volumes?seriesId=12");
        got.push(ok(VOLUMES));
        let l = Kavita.entry_more(&at(), Media::Manga, &got, &tok()).unwrap();
        assert_eq!(l.url, "http://kv.test/api/Tachiyomi/latest-chapter?seriesId=12");
        got.push(ok(LATEST));
        assert!(Kavita.entry_more(&at(), Media::Manga, &got, &tok()).is_none());
        let e = Kavita.read_entry_all(&got, Media::Manga).unwrap().unwrap();
        assert_eq!((e.progress, e.total, e.status), (2, 4, Some(Status::Reading)));
        // 204: nothing read yet
        got[2] = HttpReply { status: 204, retry_after_s: None, body: String::new() };
        let e = Kavita.read_entry_all(&got, Media::Manga).unwrap().unwrap();
        assert_eq!(e.progress, 0);
    }

    #[test]
    fn volumes_with_no_chapter_numbers_count_as_chapters() {
        let vols = r#"[{"id":1,"number":1,"name":"1","pages":1,"pagesRead":0,"lastModified":"","created":"","seriesId":12,"chapters":[{"id":1,"number":"0"}]},{"id":2,"number":2,"name":"2","pages":1,"pagesRead":0,"lastModified":"","created":"","seriesId":12,"chapters":[{"id":2,"number":"0"}]}]"#;
        let got = [ok(SERIES), ok(vols), HttpReply { status: 204, retry_after_s: None, body: String::new() }];
        assert_eq!(Kavita.read_entry_all(&got, Media::Manga).unwrap().unwrap().total, 2);
    }

    #[test]
    fn a_real_servers_volume_only_series_counts_each_volume() {
        // Recorded from Kavita 0.9.1.4: three volume files, each one chapter numbered -100000.
        let vols = include_str!("../testdata/kavita_volumes_by_volume.json");
        let got = [ok(SERIES), ok(vols), HttpReply { status: 204, retry_after_s: None, body: String::new() }];
        assert_eq!(Kavita.read_entry_all(&got, Media::Manga).unwrap().unwrap().total, 3);
    }

    #[test]
    fn the_status_comes_from_the_pages() {
        let s = |read: i32| {
            let body = SERIES.replace("\"pagesRead\":6,", &format!("\"pagesRead\":{read},"));
            Kavita.read_entry_all(&[ok(&body), ok(VOLUMES), ok(LATEST)], Media::Manga).unwrap().unwrap().status
        };
        assert_eq!((s(0), s(6), s(12)), (Some(Status::Planned), Some(Status::Reading), Some(Status::Completed)));
    }

    #[test]
    fn the_token_request_carries_the_key_and_the_reply_gives_the_token() {
        let r = authenticate("http://kv.test/api", &Token::new("k-1".into()));
        assert_eq!((r.method, r.url.as_str(), r.body.as_deref(), r.via_source), ("POST", "http://kv.test/api/Plugin/authenticate?apiKey=k-1&pluginName=Tachiyomi-Kavita", Some("{}"), None));
        assert_eq!(read_token(TOKEN).unwrap().expose(), "jwt-1");
        assert!(read_token("{}").is_err());
        let printed = format!("{r:?}");
        assert!(!printed.contains("k-1"), "{printed}");
    }
}
