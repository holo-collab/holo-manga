use crate::api::{Api, Me, Remote};
use crate::entry::{CrossIds, Found, ListEntry, Write, dedup_alt_titles};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat, Status};
use serde_json::{Value, json};

/// Shikimori: reads over GraphQL, writes over REST, a bearer token on every request.
pub struct Shikimori;

const SITE: &str = "https://shikimori.io";

/// The field the list over there counts progress in, and the name of the kind of title.
fn words(m: Media) -> (&'static str, &'static str, &'static str) {
    match m {
        Media::Manga | Media::Novel => ("mangas", "chapters", "Manga"),
        Media::Anime => ("animes", "episodes", "Anime"),
    }
}

/// What a search result needs.
fn title_fields(m: Media) -> String {
    format!("id malId name english japanese russian synonyms {} kind poster {{ mainUrl }} url airedOn {{ date }} userRate {{ id }}", words(m).1)
}

fn kind_filter(m: Media) -> &'static str {
    match m {
        Media::Manga => ", kind: \"!light_novel,!novel\"",
        Media::Novel => ", kind: \"light_novel,novel\"",
        Media::Anime => "",
    }
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Reading => "watching",
        Status::Completed => "completed",
        Status::OnHold => "on_hold",
        Status::Dropped => "dropped",
        Status::Planned | Status::Considering => "planned",
        Status::Rereading => "rewatching",
    }
}

fn status_from(s: &str) -> Option<Status> {
    Some(match s {
        "watching" => Status::Reading,
        "completed" => Status::Completed,
        "on_hold" => Status::OnHold,
        "dropped" => Status::Dropped,
        "planned" => Status::Planned,
        "rewatching" => Status::Rereading,
        _ => return None,
    })
}

fn headers(t: &Token) -> Vec<(String, String)> {
    vec![
        ("Authorization".into(), format!("Bearer {}", t.expose())),
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "application/json".into()),
    ]
}

fn graphql(query: &str, vars: Value, t: &Token) -> HttpRequest {
    HttpRequest {
        method: "POST",
        url: format!("{SITE}/api/graphql"),
        headers: headers(t),
        body: Some(json!({ "query": query, "variables": vars }).to_string()),
        ..Default::default()
    }
}

fn rest(method: &'static str, path: &str, body: Option<Value>, t: &Token) -> HttpRequest {
    HttpRequest { method, url: format!("{SITE}/api{path}"), headers: headers(t), body: body.map(|b| b.to_string()), ..Default::default() }
}

/// Trouble the site reports inside a reply that was otherwise delivered. Only its kind is read,
/// never its sentence (it can echo what was sent).
fn parse(body: &str) -> Result<Value, TrackError> {
    let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    if v.get("errors").and_then(Value::as_array).is_some_and(|e| !e.is_empty()) {
        let said = v["errors"].to_string().to_lowercase();
        return Err(if said.contains("unauthorized") || said.contains("unauthenticated") || said.contains("access token") {
            TrackError::SignedOut
        } else {
            TrackError::Permanent("the site refused the request".into())
        });
    }
    Ok(v)
}

/// Numbers come as text ("1001") in GraphQL.
fn id_of(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.trim().parse().ok()).or_else(|| v.as_i64())
}

fn kind_word(kind: &str, m: Media) -> String {
    match kind {
        "" => words(m).2.to_string(),
        "one_shot" => "Oneshot".into(),
        // Short names stay as the site writes them (TV, OVA, ONA).
        s if s.len() <= 3 => s.to_uppercase(),
        s => {
            let lower = s.replace('_', " ");
            let mut c = lower.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        }
    }
}

fn found_of(n: &Value, m: Media, site: &Shikimori) -> Option<Found> {
    let id = id_of(&n["id"])?;
    let kind = n["kind"].as_str().unwrap_or("");
    if m == Media::Manga && matches!(kind, "light_novel" | "novel") {
        return None;
    }
    let title = n["name"].as_str().unwrap_or("").to_string();
    let mut raw_alts = Vec::new();
    for k in ["english", "japanese", "russian"] {
        if let Some(s) = n[k].as_str() {
            raw_alts.push(s.to_string());
        }
    }
    if let Some(syns) = n["synonyms"].as_array() {
        for s in syns {
            if let Some(t) = s.as_str() {
                raw_alts.push(t.to_string());
            }
        }
    }
    let alt_titles = dedup_alt_titles(&title, raw_alts);
    let mal = id_of(&n["malId"]).or(Some(id));
    Some(Found {
        remote_id: id,
        title,
        cover_url: n["poster"]["mainUrl"].as_str().unwrap_or("").to_string(),
        kind_word: kind_word(kind, m),
        year: n["airedOn"]["date"].as_str().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
        total: n[words(m).1].as_i64().unwrap_or(0) as i32,
        url: n["url"].as_str().filter(|u| !u.is_empty()).map_or_else(|| site.entry_url(id, m), str::to_string),
        on_list: n["userRate"].is_object(),
        alt_titles,
        cross_ids: CrossIds { shikimori: Some(id), mal, ..Default::default() },
    })
}

/// A rate of the site's own (GraphQL `userRate` or the REST reply) as a list entry.
fn entry_of(rate: &Value, m: Media, total: i32) -> Option<ListEntry> {
    Some(ListEntry {
        entry_id: id_of(&rate["id"])?,
        progress: rate[words(m).1].as_i64().unwrap_or(0) as i32,
        total,
        status: rate["status"].as_str().and_then(status_from),
        score: rate["score"].as_f64().unwrap_or(0.0) as f32,
        ..Default::default()
    })
}

impl Api for Shikimori {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest {
        let query = format!("query ($search: String!) {{ {}(search: $search, limit: 20{}) {{ {} }} }}", words(m).0, kind_filter(m), title_fields(m));
        graphql(&query, json!({ "search": q }), t)
    }

    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest {
        let query = format!("query ($id: String!) {{ {}(ids: $id, limit: 1{}) {{ {} }} }}", words(m).0, kind_filter(m), title_fields(m));
        graphql(&query, json!({ "id": id.to_string() }), t)
    }

    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError> {
        let v = parse(body)?;
        let list = v["data"][words(m).0].as_array().ok_or_else(|| TrackError::Permanent("the reply held no titles".into()))?;
        if m == Media::Novel {
            let novels: Vec<Found> = list
                .iter()
                .filter(|n| matches!(n["kind"].as_str().unwrap_or(""), "light_novel" | "novel"))
                .filter_map(|n| found_of(n, m, self))
                .collect();
            if !novels.is_empty() {
                return Ok(novels);
            }
        }
        Ok(list.iter().filter_map(|n| found_of(n, m, self)).collect())
    }

    /// The site has no list query by title, so the title is asked for with the person's rate
    /// inside it (null when the title is not on the list).
    fn get_entry(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest {
        let (list, count, _) = words(m);
        let query = format!("query ($id: String!) {{ {list}(ids: $id, limit: 1) {{ id url name {count} userRate {{ id {count} status score }} }} }}");
        graphql(&query, json!({ "id": r.id.to_string() }), t)
    }

    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError> {
        let v = parse(body)?;
        let list = v["data"][words(m).0].as_array().ok_or_else(|| TrackError::Permanent("the reply held no titles".into()))?;
        // The title itself is gone from the site: not the same as a title that is not on the list.
        let Some(title) = list.first() else { return Err(TrackError::NotFound) };
        if !title["userRate"].is_object() {
            return Ok(None);
        }
        Ok(entry_of(&title["userRate"], m, title[words(m).1].as_i64().unwrap_or(0) as i32))
    }

    fn save(&self, r: &Remote, m: Media, w: &Write, _tz_offset_ms: i64, t: &Token) -> HttpRequest {
        let (_, count, kind) = words(m);
        let cur = r.current;
        let progress = w.progress.or(cur.map(|c| c.progress)).unwrap_or(0);
        let score = w.score.or(cur.map(|c| c.score)).unwrap_or(0.0).round() as i64;
        let status = w.status.or(cur.and_then(|c| c.status)).unwrap_or(if progress == 0 { Status::Planned } else { Status::Reading });
        let mut rate = serde_json::Map::new();
        if r.entry_id == 0 {
            rate.insert("user_id".into(), json!(r.user));
            rate.insert("target_id".into(), json!(r.id));
            rate.insert("target_type".into(), json!(kind));
        }
        rate.insert(count.into(), json!(progress));
        rate.insert("score".into(), json!(score));
        rate.insert("status".into(), json!(status_word(status)));
        let body = Some(json!({ "user_rate": Value::Object(rate) }));
        if r.entry_id == 0 { rest("POST", "/v2/user_rates", body, t) } else { rest("PUT", &format!("/v2/user_rates/{}", r.entry_id), body, t) }
    }

    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError> {
        let v: Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
        entry_of(&v, m, 0).ok_or_else(|| TrackError::Permanent("the reply held no list entry".into()))
    }

    fn remove(&self, r: &Remote, _m: Media, t: &Token) -> HttpRequest {
        rest("DELETE", &format!("/v2/user_rates/{}", r.entry_id), None, t)
    }

    fn whoami(&self, t: &Token) -> HttpRequest {
        graphql("query { currentUser { id nickname } }", json!({}), t)
    }

    fn read_whoami(&self, body: &str) -> Result<Me, TrackError> {
        let v = parse(body)?;
        let u = &v["data"]["currentUser"];
        let name = u["nickname"].as_str().ok_or_else(|| TrackError::Permanent("the reply held no account".into()))?;
        Ok(Me { name: name.to_string(), user: id_of(&u["id"]).map(|i| i.to_string()).unwrap_or_default(), score: ScoreFormat::Mal10 })
    }

    fn entry_url(&self, remote_id: i64, m: Media) -> String {
        format!("{SITE}/{}/{remote_id}", words(m).0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    fn held() -> ListEntry {
        ListEntry { entry_id: 7001, progress: 42, status: Some(Status::Reading), score: 8.0, ..Default::default() }
    }

    fn json(r: &HttpRequest) -> serde_json::Value {
        serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn shikimori_search_leaves_out_novels() {
        let r = Shikimori.search("Frieren", Media::Manga, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://shikimori.io/api/graphql"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("!light_novel,!novel") && b.contains("mangas") && b.contains("Frieren"), "{b}");
        assert!(r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer tok-1"));
        let found = Shikimori.read_found(include_str!("../testdata/shiki_search_manga.json"), Media::Manga).unwrap();
        assert_eq!(found.len(), 1, "the light novel is left out: {found:?}");
        let f = &found[0];
        assert_eq!((f.remote_id, f.title.as_str(), f.total, f.kind_word.as_str(), f.year, f.on_list), (1001, "Sousou no Frieren", 140, "Manga", Some(2020), false));
        assert_eq!(f.url, "https://shikimori.io/mangas/1001-sousou-no-frieren");
        assert!(f.cover_url.ends_with("1001.jpg"));
    }

    #[test]
    fn shikimori_anime_search_uses_animes_and_episodes() {
        let b = Shikimori.search("Frieren", Media::Anime, &tok()).body.unwrap();
        assert!(b.contains("animes") && !b.contains("mangas") && b.contains("episodes"), "{b}");
        let found = Shikimori.read_found(include_str!("../testdata/shiki_search_anime.json"), Media::Anime).unwrap();
        assert_eq!((found[0].remote_id, found[0].total, found[0].kind_word.as_str(), found[0].on_list), (52991, 28, "TV", true));
    }

    #[test]
    fn shikimori_finds_a_title_by_id() {
        let r = Shikimori.by_id(1001, Media::Manga, &tok());
        let b = json(&r);
        assert_eq!(b["variables"]["id"], "1001");
        assert!(b["query"].as_str().unwrap().contains("ids"), "{b}");
        let one = Shikimori.read_found(include_str!("../testdata/shiki_entry.json"), Media::Manga).unwrap();
        assert_eq!(one[0].remote_id, 1001);
    }

    #[test]
    fn shikimori_reads_its_rate_or_none() {
        let r = Shikimori.get_entry(&Remote { id: 1001, ..Default::default() }, Media::Manga, &tok());
        assert!(r.body.unwrap().contains("userRate"));
        let e = Shikimori.read_entry(include_str!("../testdata/shiki_entry.json"), Media::Manga).unwrap().unwrap();
        assert_eq!((e.entry_id, e.progress, e.status, e.score, e.total), (7001, 42, Some(Status::Reading), 8.0, 140));
        assert_eq!(Shikimori.read_entry(include_str!("../testdata/shiki_entry_none.json"), Media::Manga).unwrap(), None);
        assert_eq!(Shikimori.read_entry(r#"{"data":{"mangas":[]}}"#, Media::Manga), Err(TrackError::NotFound));
        assert!(Shikimori.read_entry("not json", Media::Manga).is_err());
        assert_eq!(Shikimori.read_entry(r#"{"errors":[{"message":"x"}]}"#, Media::Manga), Err(TrackError::Permanent("the site refused the request".into())));
    }

    #[test]
    fn shikimori_reads_an_anime_rate_by_episodes() {
        let body = r#"{"data":{"animes":[{"id":"52991","url":"u","name":"n","episodes":28,"userRate":{"id":"9001","episodes":12,"status":"rewatching","score":0}}]}}"#;
        let r = Shikimori.get_entry(&Remote { id: 52991, ..Default::default() }, Media::Anime, &tok());
        assert!(r.body.unwrap().contains("animes"));
        let e = Shikimori.read_entry(body, Media::Anime).unwrap().unwrap();
        assert_eq!((e.entry_id, e.progress, e.status, e.total), (9001, 12, Some(Status::Rereading), 28));
    }

    #[test]
    fn shikimori_adds_with_the_users_id() {
        let w = Write { progress: Some(3), ..Default::default() };
        let r = Shikimori.save(&Remote { id: 1001, user: "4242", ..Default::default() }, Media::Manga, &w, 0, &tok());
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://shikimori.io/api/v2/user_rates"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("\"user_id\":\"4242\"") && b.contains("\"target_type\":\"Manga\""), "{b}");
        let v = json(&r)["user_rate"].clone();
        assert_eq!((v["target_id"].as_i64(), v["chapters"].as_i64(), v["status"].as_str()), (Some(1001), Some(3), Some("watching")));
        // Nothing read yet means planned.
        let w = Write::default();
        let b = Shikimori.save(&Remote { id: 1001, user: "4242", ..Default::default() }, Media::Manga, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("\"status\":\"planned\""), "{b}");
    }

    #[test]
    fn shikimori_updates_and_removes_its_rate() {
        let cur = held();
        let r = Remote { id: 1001, entry_id: 7001, user: "4242", current: Some(&cur), ..Default::default() };
        let w = Write { progress: Some(43), ..Default::default() };
        let u = Shikimori.save(&r, Media::Manga, &w, 0, &tok());
        assert_eq!((u.method, u.url.as_str()), ("PUT", "https://shikimori.io/api/v2/user_rates/7001"));
        let v = json(&u)["user_rate"].clone();
        assert_eq!((v["chapters"].as_i64(), v["score"].as_i64(), v["status"].as_str()), (Some(43), Some(8), Some("watching")));
        assert!(v.get("user_id").is_none() && v.get("target_id").is_none());
        let d = Shikimori.remove(&r, Media::Manga, &tok());
        assert_eq!((d.method, d.url.as_str()), ("DELETE", "https://shikimori.io/api/v2/user_rates/7001"));
        let w = Write { score: Some(9.0), status: Some(Status::Completed), ..Default::default() };
        let v = json(&Shikimori.save(&r, Media::Manga, &w, 0, &tok()))["user_rate"].clone();
        assert_eq!((v["chapters"].as_i64(), v["score"].as_i64(), v["status"].as_str()), (Some(42), Some(9), Some("completed")));
    }

    #[test]
    fn shikimori_anime_counts_episodes() {
        let w = Write { progress: Some(12), ..Default::default() };
        let b = Shikimori.save(&Remote { id: 52991, user: "4242", ..Default::default() }, Media::Anime, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("\"episodes\":12") && b.contains("\"target_type\":\"Anime\"") && !b.contains("chapters"), "{b}");
    }

    #[test]
    fn rereading_is_rewatching_there() {
        let w = Write { status: Some(Status::Rereading), progress: Some(1), ..Default::default() };
        let b = Shikimori.save(&Remote { id: 1001, user: "4242", ..Default::default() }, Media::Manga, &w, 0, &tok()).body.unwrap();
        assert!(b.contains("\"status\":\"rewatching\""), "{b}");
    }

    #[test]
    fn shikimori_reads_what_it_saved() {
        let e = Shikimori.read_saved(include_str!("../testdata/shiki_saved.json"), Media::Manga).unwrap();
        assert_eq!((e.entry_id, e.progress, e.status, e.score), (7001, 43, Some(Status::Reading), 8.0));
        assert!(Shikimori.read_saved("{}", Media::Manga).is_err());
    }

    #[test]
    fn shikimori_reads_who_i_am() {
        let r = Shikimori.whoami(&tok());
        assert!(r.body.unwrap().contains("currentUser"));
        let me = Shikimori.read_whoami(include_str!("../testdata/shiki_user.json")).unwrap();
        assert_eq!(me, Me { name: "Holo Tester".into(), user: "4242".into(), score: ScoreFormat::Mal10 });
        assert!(Shikimori.read_whoami(r#"{"data":{"currentUser":null}}"#).is_err());
    }

    #[test]
    fn shikimori_addresses() {
        assert_eq!(Shikimori.entry_url(1001, Media::Manga), "https://shikimori.io/mangas/1001");
        assert_eq!(Shikimori.entry_url(52991, Media::Anime), "https://shikimori.io/animes/52991");
        assert!(!Shikimori.missing_is_404());
    }
}
