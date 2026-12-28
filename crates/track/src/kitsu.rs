use crate::api::{Api, Me, Remote, day_noon_utc};
use crate::date::ymd;
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Map, Value, json};

/// Kitsu: one GraphQL address for everything, a bearer token on every request. The queries are
/// the ones Mihon sends for manga; anime asks the same through Kitsu's anime fields.
pub struct Kitsu;

const URL: &str = "https://kitsu.app/api/graphql";

/// "Manga" or "Anime" as it ends the field names (`findMangaById`), and "MANGA" or "ANIME".
fn words(m: Media) -> (&'static str, &'static str) {
    match m {
        Media::Manga | Media::Novel => ("Manga", "MANGA"),
        Media::Anime => ("Anime", "ANIME"),
    }
}

fn count_field(m: Media) -> &'static str {
    if m == Media::Anime { "episodeCount" } else { "chapterCount" }
}

/// What a search result needs.
fn title_fields(m: Media) -> String {
    format!(
        "id titles {{ preferred canonical localized alternatives }} {} posterImage {{ views(names: \"small\") {{ url }} original {{ url }} }} startDate slug subtype myLibraryEntry {{ id }} mappings(first: 20) {{ nodes {{ externalSite externalId }} }}",
        count_field(m)
    )
}

const ENTRY_FIELDS: &str = "id private progress rating status startedAt finishedAt";

fn status_word(s: Status) -> &'static str {
    match s {
        // Kitsu has no rereading status; a person is still reading.
        Status::Reading | Status::Rereading => "CURRENT",
        Status::Completed => "COMPLETED",
        Status::OnHold => "ON_HOLD",
        Status::Dropped => "DROPPED",
        Status::Planned | Status::Considering => "PLANNED",
    }
}

fn status_from(s: &str) -> Option<Status> {
    Some(match s {
        "CURRENT" => Status::Reading,
        "COMPLETED" => Status::Completed,
        "ON_HOLD" => Status::OnHold,
        "DROPPED" => Status::Dropped,
        "PLANNED" => Status::Planned,
        _ => return None,
    })
}

fn post(query: &str, vars: Value, t: &Token) -> HttpRequest {
    HttpRequest {
        method: "POST",
        url: URL.to_string(),
        headers: vec![
            ("Authorization".into(), format!("Bearer {}", t.expose())),
            ("Content-Type".into(), "application/json".into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: Some(json!({ "query": query, "variables": vars }).to_string()),
        ..Default::default()
    }
}

/// Trouble the site reports inside a reply that was otherwise delivered. Only its kind is read,
/// never its sentence (it can echo what was sent).
fn site_error(v: &Value) -> Option<TrackError> {
    let errors = v.get("errors")?.as_array().filter(|e| !e.is_empty())?;
    let said = errors.iter().filter_map(|e| e["message"].as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
    Some(if said.contains("unauthorized") || said.contains("unauthenticated") || said.contains("not authorized") || said.contains("expired") {
        TrackError::SignedOut
    } else if said.contains("too many") || said.contains("rate limit") {
        TrackError::TooMany { wait_s: 60 }
    } else {
        TrackError::Permanent("the site refused the request".into())
    })
}

fn parse(body: &str) -> Result<Value, TrackError> {
    let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    match site_error(&v) {
        Some(e) => Err(e),
        None => Ok(v),
    }
}

/// Kitsu's numbers come as text ("1001") in GraphQL.
fn id_of(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64())
}

/// "2025-03-12T12:00:00Z" as that day (see `day_noon_utc`); none when empty or odd.
fn read_day(v: &Value) -> i64 {
    let Some(s) = v.as_str() else { return 0 };
    let mut p = s.get(..10).unwrap_or("").split('-');
    match (p.next().and_then(|y| y.parse::<i32>().ok()), p.next().and_then(|m| m.parse::<u32>().ok()), p.next().and_then(|d| d.parse::<u32>().ok())) {
        (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d) => day_noon_utc(y, m, d),
        _ => 0,
    }
}

/// A day the person means, written as that local day at noon UTC; null clears it.
fn day_json(ms: i64, tz: i64) -> Value {
    if ms == 0 {
        return Value::Null;
    }
    let (y, m, d) = ymd(ms, tz);
    Value::String(format!("{y:04}-{m:02}-{d:02}T12:00:00Z"))
}

fn entry_of(e: &Value, total: i32) -> ListEntry {
    ListEntry {
        entry_id: id_of(&e["id"]).unwrap_or(0),
        progress: e["progress"].as_i64().unwrap_or(0) as i32,
        total,
        status: e["status"].as_str().and_then(status_from),
        // Kitsu keeps a score on its own 2 to 20 scale, nothing for "not rated".
        score: e["rating"].as_f64().unwrap_or(0.0) as f32,
        start_ms: read_day(&e["startedAt"]),
        finish_ms: read_day(&e["finishedAt"]),
        private: e["private"].as_bool().unwrap_or(false),
        ..Default::default()
    }
}

fn kind_word(subtype: &str, m: Media) -> String {
    match subtype {
        "" => words(m).0.to_string(),
        // Short names stay as the site writes them (TV, OVA, ONA, OEL).
        s if s.len() <= 3 => s.to_string(),
        s => {
            let lower = s.to_lowercase().replace('_', " ");
            let mut c = lower.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        }
    }
}

fn found_of(n: &Value, m: Media, site: &Kitsu) -> Option<Found> {
    let id = id_of(&n["id"])?;
    let subtype = n["subtype"].as_str().unwrap_or("");
    // Novels are not manga for tracking.
    if m == Media::Manga && subtype == "NOVEL" {
        return None;
    }
    let cover = n["posterImage"]["views"].as_array().and_then(|v| v.first()).and_then(|v| v["url"].as_str()).or(n["posterImage"]["original"]["url"].as_str());
    let url = match n["slug"].as_str().filter(|s| !s.is_empty()) {
        Some(slug) => format!("https://kitsu.app/{}/{slug}", words(m).0.to_lowercase()),
        None => site.entry_url(id, m),
    };
    let title = n["titles"]["preferred"].as_str().unwrap_or("").to_string();
    let mut raw_alts = Vec::new();
    if let Some(c) = n["titles"]["canonical"].as_str() {
        raw_alts.push(c.to_string());
    }
    if let Some(loc) = n["titles"]["localized"].as_object() {
        for v in loc.values() {
            if let Some(s) = v.as_str() {
                raw_alts.push(s.to_string());
            }
        }
    }
    if let Some(alts) = n["titles"]["alternatives"].as_array() {
        for v in alts {
            if let Some(s) = v.as_str() {
                raw_alts.push(s.to_string());
            }
        }
    }
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    let mut cross_ids = CrossIds { kitsu: Some(id), ..Default::default() };
    if let Some(nodes) = n["mappings"]["nodes"].as_array() {
        for node in nodes {
            let site_key = node["externalSite"].as_str().unwrap_or("").to_uppercase();
            let ext_id = node["externalId"].as_str().and_then(|s| s.trim().parse::<i64>().ok()).filter(|n| *n > 0);
            if let Some(eid) = ext_id {
                if site_key.starts_with("ANILIST") {
                    cross_ids.anilist = Some(eid);
                } else if site_key.starts_with("MYANIMELIST") {
                    cross_ids.mal = Some(eid);
                } else if site_key.starts_with("MANGAUPDATES") {
                    cross_ids.mangaupdates = Some(eid);
                }
            }
        }
    }
    Some(Found {
        remote_id: id,
        title,
        cover_url: cover.unwrap_or("").to_string(),
        kind_word: kind_word(subtype, m),
        year: n["startDate"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        total: n[count_field(m)].as_i64().unwrap_or(0) as i32,
        url,
        on_list: n["myLibraryEntry"].is_object(),
        alt_titles,
        cross_ids,
    })
}

impl Api for Kitsu {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        let w = words(m).0;
        let query = format!("query ($title: String!) {{ search{w}ByTitle(title: $title, first: 20) {{ nodes {{ {} }} }} }}", title_fields(m));
        post(&query, json!({ "title": q }), t)
    }

    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest {
        let w = words(m).0;
        post(&format!("query ($id: ID!) {{ find{w}ById(id: $id) {{ {} }} }}", title_fields(m)), json!({ "id": id.to_string() }), t)
    }

    /// Digits are the number; any other text is the title's slug.
    fn by_id_text(&self, text: &str, m: Media, t: &Token) -> Option<HttpRequest> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if text.bytes().all(|b| b.is_ascii_digit()) {
            return text.parse::<i64>().ok().map(|id| self.by_id(id, m, t));
        }
        let w = words(m).0;
        Some(post(&format!("query ($slug: String!) {{ find{w}BySlug(slug: $slug) {{ {} }} }}", title_fields(m)), json!({ "slug": text }), t))
    }

    /// Reads a search (`search…ByTitle`) or one title (`find…ById`, `find…BySlug`).
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        let w = words(m).0;
        let data = &v["data"];
        if let Some(list) = data[format!("search{w}ByTitle")]["nodes"].as_array() {
            if m == Media::Novel {
                let novels: Vec<Found> = list
                    .iter()
                    .filter(|n| n["subtype"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("NOVEL")))
                    .filter_map(|n| found_of(n, m, self))
                    .collect();
                if !novels.is_empty() {
                    return Ok(novels);
                }
            }
            return Ok(list.iter().filter_map(|n| found_of(n, m, self)).collect());
        }
        let one = [format!("find{w}ById"), format!("find{w}BySlug")].iter().map(|k| &data[k.as_str()]).find(|n| n.is_object()).and_then(|n| found_of(n, m, self));
        Ok(one.into_iter().collect())
    }

    fn get_entry(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest {
        let w = words(m).0;
        let query = format!("query ($id: ID!) {{ find{w}ById(id: $id) {{ id {} myLibraryEntry {{ {ENTRY_FIELDS} }} }} }}", count_field(m));
        post(&query, json!({ "id": r.id.to_string() }), t)
    }

    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        let title = &v["data"][format!("find{}ById", words(m).0)];
        let e = &title["myLibraryEntry"];
        if !e.is_object() {
            return Ok(None);
        }
        Ok(Some(entry_of(e, title[count_field(m)].as_i64().unwrap_or(0) as i32)))
    }

    fn save(&self, r: &Remote, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let cur = r.current;
        let mut vars = Map::new();
        // Kitsu needs the status, progress and privacy every time; what the change leaves out is
        // what the list holds now (or, for a first save, plain defaults).
        let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if r.entry_id == 0 && w.progress.unwrap_or(0) == 0 { Status::Planned } else { Status::Reading });
        vars.insert("status".into(), json!(status_word(status)));
        vars.insert("progress".into(), json!(w.progress.or(cur.map(|c| c.progress)).unwrap_or(0)));
        vars.insert("private".into(), json!(w.private.or(cur.map(|c| c.private)).unwrap_or(false)));
        if let Some(s) = w.score {
            // Stored on Kitsu's 2 to 20 scale; nothing for "not rated".
            vars.insert("rating".into(), if s > 0.0 { json!(s.round() as i64) } else { Value::Null });
        }
        if let Some(ms) = w.start_ms {
            vars.insert("startedAt".into(), day_json(ms, tz_offset_ms));
        }
        if let Some(ms) = w.finish_ms {
            vars.insert("finishedAt".into(), day_json(ms, tz_offset_ms));
        }
        let mut declared = String::from("$status: LibraryEntryStatusEnum!, $progress: Int!, $private: Boolean!, $rating: Int, $startedAt: ISO8601DateTime, $finishedAt: ISO8601DateTime");
        let mut input = String::from("status: $status, progress: $progress, private: $private, rating: $rating, startedAt: $startedAt, finishedAt: $finishedAt");
        let query = if r.entry_id != 0 {
            vars.insert("id".into(), json!(r.entry_id.to_string()));
            declared.insert_str(0, "$id: ID!, ");
            input.insert_str(0, "id: $id, ");
            format!("mutation ({declared}) {{ libraryEntry {{ update(input: {{ {input} }}) {{ errors {{ message }} libraryEntry {{ {ENTRY_FIELDS} }} }} }} }}")
        } else {
            vars.insert("mediaId".into(), json!(r.id.to_string()));
            declared.insert_str(0, "$mediaId: ID!, ");
            input.insert_str(0, &format!("mediaId: $mediaId, mediaType: {}, ", words(m).1));
            format!("mutation ({declared}) {{ libraryEntry {{ create(input: {{ {input} }}) {{ errors {{ message }} libraryEntry {{ {ENTRY_FIELDS} }} }} }} }}")
        };
        post(&query, Value::Object(vars), t)
    }

    fn read_saved(&self, body: &str, _m: Media) -> Result<ListEntry, TrackError> {
        let v = parse(body)?;
        let payload = ["update", "create"].iter().map(|k| &v["data"]["libraryEntry"][*k]).find(|p| p.is_object());
        let Some(p) = payload else { return Err(TrackError::Permanent("the reply held no list entry".into())) };
        if p["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            return Err(TrackError::Permanent("the site refused the change".into()));
        }
        let e = &p["libraryEntry"];
        if !e.is_object() {
            return Err(TrackError::Permanent("the reply held no list entry".into()));
        }
        Ok(entry_of(e, 0))
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        let q = "mutation ($id: ID!) { libraryEntry { delete(input: { id: $id }) { errors { message } libraryEntry { id } } } }";
        post(q, json!({ "id": r.entry_id.to_string() }), t)
    }

    /// Deleting an entry that is not there answers 500 with "Couldn't find LibraryEntry": the
    /// person has what they wanted.
    fn remove_done(&self, reply: &HttpReply) -> bool {
        reply.status == 500 && reply.body.contains("Couldn't find LibraryEntry with 'id'=")
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        post("query { currentAccount { id ratingSystem profile { name } } }", json!({}), t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let acct = &v["data"]["currentAccount"];
        let name = acct["profile"]["name"].as_str().ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        // Mihon's fallback: anything but the two named systems is advanced.
        let score = match acct["ratingSystem"].as_str().map(str::to_lowercase).as_deref() {
            Some("simple") => ScoreFormat::KitsuSimple,
            Some("regular") => ScoreFormat::KitsuRegular,
            _ => ScoreFormat::KitsuAdvanced,
        };
        Ok(Me { name: name.to_string(), user: id_of(&acct["id"]).map(|i| i.to_string()).unwrap_or_default(), score })
    }

    fn entry_url(&self, remote_id: i64, m: Media) -> String {
        format!("https://kitsu.app/{}/{remote_id}", words(m).0.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::from_ymd;
    use serde_json::Value;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn vars(r: &HttpRequest) -> Value {
        let v: Value = serde_json::from_str(r.body.as_ref().unwrap()).unwrap();
        v["variables"].clone()
    }

    fn held(status: Status, private: bool) -> ListEntry {
        ListEntry { entry_id: 5001, progress: 42, status: Some(status), private, score: 16.0, ..Default::default() }
    }

    #[test]
    fn kitsu_search_asks_graphql_for_manga_by_title() {
        let r = Kitsu.search("Frieren", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://kitsu.app/api/graphql"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("searchMangaByTitle") && !b.contains("Anime"), "{b}");
        assert_eq!(vars(&r)["title"], "Frieren");
        assert!(r.headers.contains(&("Authorization".into(), "Bearer tok-1".into())));
        assert!(r.headers.contains(&("Content-Type".into(), "application/json".into())));
        assert!(!b.contains("tok-1"), "the token rides in the header only");
    }

    #[test]
    fn kitsu_anime_search_asks_for_anime() {
        let b = Kitsu.search("Frieren", Media::Anime, &tok()).body.unwrap();
        assert!(b.contains("searchAnimeByTitle") && b.contains("episodeCount") && !b.contains("Manga"), "{b}");
    }

    #[test]
    fn kitsu_reads_results_and_leaves_out_novels() {
        let f = Kitsu.read_found(include_str!("../testdata/kitsu_search_manga.json"), Media::Manga).unwrap();
        assert_eq!(f.len(), 2, "the novel is left out");
        assert_eq!((f[0].remote_id, f[0].title.as_str(), f[0].kind_word.as_str(), f[0].year, f[0].total), (1001, "Sousou no Frieren", "Manga", Some(2020), 120));
        assert_eq!(f[0].url, "https://kitsu.app/manga/sousou-no-frieren");
        assert_eq!(f[0].cover_url, "https://example.test/k/1001-small.jpg");
        assert!(f[0].on_list && !f[1].on_list);
        assert_eq!((f[1].remote_id, f[1].kind_word.as_str(), f[1].cover_url.as_str()), (1004, "OEL", "https://example.test/k/1004.jpg"));
        let a = Kitsu.read_found(include_str!("../testdata/kitsu_search_anime.json"), Media::Anime).unwrap();
        assert_eq!((a[0].remote_id, a[0].total, a[0].kind_word.as_str(), a[0].url.as_str()), (1003, 28, "TV", "https://kitsu.app/anime/sousou-no-frieren-anime"));
    }

    #[test]
    fn kitsu_reads_one_title_found_by_number_or_slug() {
        let by_id = r#"{"data":{"findMangaById":{"id":"1001","titles":{"preferred":"Sousou no Frieren"},"chapterCount":null,"posterImage":null,"startDate":null,"slug":"sousou-no-frieren","subtype":"MANGA","myLibraryEntry":null}}}"#;
        let f = Kitsu.read_found(by_id, Media::Manga).unwrap();
        assert_eq!((f.len(), f[0].remote_id, f[0].total), (1, 1001, 0));
        let by_slug = by_id.replace("findMangaById", "findMangaBySlug");
        assert_eq!(Kitsu.read_found(&by_slug, Media::Manga).unwrap().len(), 1);
        assert!(Kitsu.read_found(r#"{"data":{"findMangaById":null}}"#, Media::Manga).unwrap().is_empty());
    }

    #[test]
    fn kitsu_reads_a_library_entry_and_its_absence() {
        let e = Kitsu.read_entry(include_str!("../testdata/kitsu_entry.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.entry_id, e.progress, e.status, e.score, e.private, e.total), (5001, 42, Some(Status::Reading), 16.0, true, 120));
        assert_eq!(crate::date::ymd(e.start_ms, 7 * 3_600_000), (2025, 3, 12));
        assert_eq!(crate::date::ymd(e.start_ms, -5 * 3_600_000), (2025, 3, 12), "a day, not a moment");
        assert_eq!(e.finish_ms, 0);
        assert_eq!(Kitsu.read_entry(include_str!("../testdata/kitsu_entry_none.json"), Media::Manga).unwrap(), None);
        let anime = r#"{"data":{"findAnimeById":{"id":"1003","episodeCount":28,"myLibraryEntry":{"id":"77","private":false,"progress":3,"rating":null,"status":"PLANNED","startedAt":null,"finishedAt":"2025-04-01T00:00:00Z"}}}}"#;
        let a = Kitsu.read_entry(anime, Media::Anime).unwrap().unwrap();
        assert_eq!((a.entry_id, a.total, a.status, a.score, a.progress), (77, 28, Some(Status::Planned), 0.0, 3));
        assert_eq!(crate::date::ymd(a.finish_ms, 0), (2025, 4, 1));
        let r = Kitsu.get_entry(&Remote { id: 1001, ..Default::default() }, Media::Anime, &tok());
        let b = r.body.clone().unwrap();
        assert!(b.contains("findAnimeById") && b.contains("myLibraryEntry"), "{b}");
        assert_eq!(vars(&r)["id"], "1001");
    }

    #[test]
    fn a_progress_change_keeps_the_lists_status_and_privacy() {
        let cur = held(Status::OnHold, true);
        let r = Remote { id: 1001, entry_id: 5001, current: Some(&cur), ..Default::default() };
        let req = Kitsu.save(&r, Media::Manga, &Write { progress: Some(43), ..Default::default() }, 0, &tok());
        let b = req.body.clone().unwrap();
        assert!(b.contains("update"), "{b}");
        assert_eq!(vars(&req), serde_json::json!({"id": "5001", "progress": 43, "status": "ON_HOLD", "private": true}));
    }

    #[test]
    fn an_update_that_names_a_status_or_privacy_wins_over_the_list() {
        let cur = held(Status::OnHold, true);
        let r = Remote { id: 1001, entry_id: 5001, current: Some(&cur), ..Default::default() };
        let w = Write { status: Some(Status::Completed), private: Some(false), score: Some(0.0), ..Default::default() };
        let v = vars(&Kitsu.save(&r, Media::Manga, &w, 0, &tok()));
        assert_eq!(v, serde_json::json!({"id": "5001", "progress": 42, "status": "COMPLETED", "private": false, "rating": null}));
        let w = Write { score: Some(17.0), ..Default::default() };
        assert_eq!(vars(&Kitsu.save(&r, Media::Manga, &w, 0, &tok()))["rating"], 17);
        // With nothing known about the list, the safe defaults.
        let none = Remote { id: 1001, entry_id: 5001, ..Default::default() };
        let v = vars(&Kitsu.save(&none, Media::Manga, &Write { progress: Some(1), ..Default::default() }, 0, &tok()));
        assert_eq!((v["status"].as_str(), v["private"].as_bool(), v["progress"].as_i64()), (Some("CURRENT"), Some(false), Some(1)));
    }

    #[test]
    fn a_new_entry_is_created_with_its_media_id() {
        let r = Remote { id: 1001, ..Default::default() };
        let w = Write { progress: Some(1), status: Some(Status::Reading), ..Default::default() };
        let req = Kitsu.save(&r, Media::Manga, &w, 0, &tok());
        let b = req.body.clone().unwrap();
        assert!(b.contains("create") && b.contains("MANGA") && b.contains("\"mediaId\":\"1001\""), "{b}");
        assert_eq!(vars(&req), serde_json::json!({"mediaId": "1001", "status": "CURRENT", "progress": 1, "private": false}));
        let a = Kitsu.save(&r, Media::Anime, &w, 0, &tok()).body.unwrap();
        assert!(a.contains("ANIME") && !a.contains("MANGA"), "{a}");
    }

    #[test]
    fn kitsu_dates_are_the_local_day_at_noon_utc() {
        let tz = 7 * 3_600_000;
        let start = from_ymd(2025, 3, 11, 0) + 17 * 3_600_000 + 30 * 60_000;
        let cur = held(Status::Reading, false);
        let r = Remote { id: 1001, entry_id: 5001, current: Some(&cur), ..Default::default() };
        let w = Write { start_ms: Some(start), finish_ms: Some(0), ..Default::default() };
        let v = vars(&Kitsu.save(&r, Media::Manga, &w, tz, &tok()));
        assert_eq!(v["startedAt"], "2025-03-12T12:00:00Z");
        assert!(v["finishedAt"].is_null() && v.as_object().unwrap().contains_key("finishedAt"), "{v}");
        assert!(!vars(&Kitsu.save(&r, Media::Manga, &Write { progress: Some(1), ..Default::default() }, tz, &tok())).as_object().unwrap().contains_key("startedAt"));
    }

    #[test]
    fn what_a_save_answers_is_read() {
        let e = Kitsu.read_saved(include_str!("../testdata/kitsu_saved.json"), Media::Manga).unwrap();
        assert_eq!((e.entry_id, e.progress, e.status, e.private, e.score), (5001, 43, Some(Status::Reading), true, 16.0));
        let created = r#"{"data":{"libraryEntry":{"create":{"errors":null,"libraryEntry":{"id":"6001","private":false,"progress":1,"rating":null,"status":"CURRENT","startedAt":null,"finishedAt":null}}}}}"#;
        assert_eq!(Kitsu.read_saved(created, Media::Manga).unwrap().entry_id, 6001);
        let refused = r#"{"data":{"libraryEntry":{"update":{"errors":[{"message":"tok-leak"}],"libraryEntry":null}}}}"#;
        let err = Kitsu.read_saved(refused, Media::Manga).unwrap_err();
        assert!(matches!(err, TrackError::Permanent(ref m) if !m.contains("tok-leak")), "{err:?}");
        assert!(Kitsu.read_saved(r#"{"data":{"libraryEntry":{"update":null}}}"#, Media::Manga).is_err());
    }

    #[test]
    fn removing_an_entry_already_gone_counts_as_done() {
        let gone = HttpReply { status: 500, retry_after_s: None, body: include_str!("../testdata/kitsu_remove_gone.json").into() };
        assert!(Kitsu.remove_done(&gone));
        assert!(!Kitsu.remove_done(&HttpReply { status: 500, retry_after_s: None, body: "{}".into() }));
        assert!(!Kitsu.remove_done(&HttpReply { status: 400, ..gone.clone() }));
        let req = Kitsu.remove(&Remote { id: 1001, entry_id: 5001, ..Default::default() }, Media::Manga, &tok());
        assert!(req.body.clone().unwrap().contains("delete"));
        assert_eq!(vars(&req)["id"], "5001");
    }

    #[test]
    fn an_id_search_takes_digits_or_a_slug() {
        let r = Kitsu.by_id_text("1001", Media::Manga, &tok()).unwrap();
        assert!(r.body.clone().unwrap().contains("findMangaById") && vars(&r)["id"] == "1001");
        let r = Kitsu.by_id_text("sousou-no-frieren", Media::Manga, &tok()).unwrap();
        assert!(r.body.clone().unwrap().contains("findMangaBySlug") && vars(&r)["slug"] == "sousou-no-frieren");
        assert!(Kitsu.by_id_text("findAnimeBySlug", Media::Anime, &tok()).unwrap().body.unwrap().contains("findAnimeBySlug"));
        assert!(Kitsu.by_id_text("  ", Media::Manga, &tok()).is_none());
        assert!(Kitsu.by_id(1001, Media::Anime, &tok()).body.unwrap().contains("findAnimeById"));
    }

    #[test]
    fn kitsu_reads_who_i_am_and_the_rating_system() {
        assert_eq!(
            Kitsu.read_whoami(include_str!("../testdata/kitsu_account.json")).unwrap(),
            Me { name: "Holo Tester".into(), user: "4242".into(), score: ScoreFormat::KitsuRegular }
        );
        assert!(Kitsu.whoami(&tok()).body.unwrap().contains("currentAccount"));
        let one = |sys: &str| format!(r#"{{"data":{{"currentAccount":{{"id":"1","ratingSystem":"{sys}","profile":{{"name":"x"}}}}}}}}"#);
        assert_eq!(Kitsu.read_whoami(&one("SIMPLE")).unwrap().score, ScoreFormat::KitsuSimple);
        assert_eq!(Kitsu.read_whoami(&one("advanced")).unwrap().score, ScoreFormat::KitsuAdvanced);
    }

    #[test]
    fn an_unknown_rating_system_is_advanced() {
        let body = r#"{"data":{"currentAccount":{"id":"1","ratingSystem":"SOMETHING_NEW","profile":{"name":"x"}}}}"#;
        assert_eq!(Kitsu.read_whoami(body).unwrap().score, ScoreFormat::KitsuAdvanced);
        assert!(Kitsu.read_whoami(r#"{"data":{"currentAccount":null}}"#).is_err());
    }

    #[test]
    fn kitsu_error_replies_sort_and_never_echo() {
        let e = |m: &str| format!(r#"{{"errors":[{{"message":"{m}"}}],"data":null}}"#);
        assert_eq!(Kitsu.read_entry(&e("Unauthorized"), Media::Manga), Err(TrackError::SignedOut));
        assert_eq!(Kitsu.read_found(&e("You are not authorized to do that"), Media::Manga), Err(TrackError::SignedOut));
        assert!(matches!(Kitsu.read_found(&e("bad tok-leak"), Media::Manga), Err(TrackError::Permanent(m)) if !m.contains("tok-leak")));
        assert!(matches!(Kitsu.read_found("not json", Media::Manga), Err(TrackError::Permanent(_))));
        assert_eq!(Kitsu.entry_url(1001, Media::Manga), "https://kitsu.app/manga/1001");
        assert_eq!(Kitsu.entry_url(5, Media::Anime), "https://kitsu.app/anime/5");
        assert!(!Kitsu.missing_is_404());
    }

    #[test]
    fn kitsu_is_one_of_the_sites() {
        assert!(crate::api::api(crate::trackers::KITSU).is_some());
    }
}
