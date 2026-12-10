//! Turns the extension helper's answers into the shapes the shared app uses.

use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_ext_host::extensions::Source;
use manga_ext_host::repo::RepoEntry;
use serde_json::Value;
use std::collections::HashMap;

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// A source as the app lists it; [pkg] and [nsfw] come from its extension.
pub fn source_info(s: &Source, pkg: &str, nsfw: bool) -> SourceInfo {
    SourceInfo {
        id: s.id,
        name: s.name.clone(),
        lang: s.lang.clone(),
        pkg_name: pkg.to_string(),
        supports_latest: s.latest,
        is_nsfw: nsfw,
        is_local: false,
        base_url: s.site.clone(),
        kind: s.anime as i32,
        configurable: s.settings,
    }
}

/// A title as a feed or the details listed it.
/// `kind`: 1 for a title from an anime source (episodes, played), 0 for manga.
pub fn manga_item(source_id: i64, kind: i32, v: &Value) -> MangaItem {
    MangaItem {
        source_id,
        kind,
        url: text(v, "url"),
        title: text(v, "title"),
        author: text(v, "author"),
        artist: text(v, "artist"),
        description: text(v, "description"),
        genre: text(v, "genre"),
        status: v["status"].as_i64().unwrap_or(0) as i32,
        thumbnail_url: text(v, "thumbnail_url"),
        ..Default::default()
    }
}

/// A chapter or episode as the extension listed it.
pub fn chapter_item(v: &Value) -> ChapterItem {
    ChapterItem {
        url: text(v, "url"),
        name: text(v, "name"),
        scanlator: text(v, "scanlator"),
        chapter_number: v["number"].as_f64().unwrap_or(-1.0) as f32,
        date_upload: v["date"].as_i64().unwrap_or(0),
        ..Default::default()
    }
}

pub fn page_info(v: &Value) -> PageInfo {
    PageInfo { index: v["index"].as_i64().unwrap_or(0) as i32, url: text(v, "url"), image_url: text(v, "image_url") }
}

/// A repo's extension, with the version installed here (0 when it isn't).
pub fn repo_extension(e: &RepoEntry, installed: &HashMap<String, i64>) -> RepoExtension {
    RepoExtension {
        name: e.name.clone(),
        pkg: e.pkg.clone(),
        apk: e.apk.clone(),
        lang: e.lang.clone(),
        code: e.code,
        version: e.version.clone(),
        nsfw: e.nsfw,
        repo_base_url: e.repo_base_url.clone(),
        installed_code: installed.get(&e.pkg).copied().unwrap_or(0),
        installed_version: String::new(),
        unpacked_sha256: None,
        installed_sha256: None,
        source_ids: e.source_ids.clone(),
        kind: e.kind,
        stand_in: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manga_ext_host::extensions::Source;
    use manga_ext_host::repo::RepoEntry;
    use serde_json::json;
    use std::collections::HashMap;

    fn source(anime: bool) -> Source {
        Source { id: 42, name: "Pahe".into(), lang: "en".into(), anime, settings: true, latest: true, site: "https://pahe.example".into() }
    }

    #[test]
    fn a_title_from_an_anime_source_is_anime() {
        assert_eq!(manga_item(7, 1, &json!({"url": "/a/1", "title": "Show"})).kind, 1);
        assert_eq!(manga_item(7, 0, &json!({"url": "/m/1", "title": "Book"})).kind, 0);
    }

    #[test]
    fn a_source_keeps_its_extension_and_kind() {
        let s = source_info(&source(true), "eu.kanade.tachiyomi.animeextension.en.pahe", true);
        assert_eq!((s.id, s.name.as_str(), s.lang.as_str()), (42, "Pahe", "en"));
        assert_eq!(s.pkg_name, "eu.kanade.tachiyomi.animeextension.en.pahe");
        assert!(s.supports_latest && s.is_nsfw && s.configurable && !s.is_local);
        assert_eq!(s.base_url, "https://pahe.example");
        assert_eq!(s.kind, 1);
        assert_eq!(source_info(&source(false), "p", false).kind, 0);
    }

    #[test]
    fn a_listed_title_gets_its_source() {
        let m = manga_item(7, 0, &json!({"url": "/t/1", "title": "Berserk", "author": "Miura", "status": 2,
            "thumbnail_url": "https://c/1.jpg", "memo": {"slug": "b"}}));
        assert_eq!((m.source_id, m.url.as_str(), m.title.as_str()), (7, "/t/1", "Berserk"));
        assert_eq!((m.author.as_str(), m.status, m.thumbnail_url.as_str()), ("Miura", 2, "https://c/1.jpg"));
    }

    #[test]
    fn a_chapter_takes_its_number_and_date() {
        let c = chapter_item(&json!({"url": "/c/5", "name": "Ch. 5", "number": 5.5, "scanlator": "Team", "date": 1700000000000i64}));
        assert_eq!((c.url.as_str(), c.name.as_str(), c.scanlator.as_str()), ("/c/5", "Ch. 5", "Team"));
        assert_eq!(c.chapter_number, 5.5);
        assert_eq!(c.date_upload, 1700000000000);
        assert_eq!(chapter_item(&json!({"url": "/c/6", "name": "x"})).chapter_number, -1.0, "unknown number");
    }

    #[test]
    fn pages_keep_their_place_and_addresses() {
        let p = page_info(&json!({"index": 3, "url": "/p/3", "image_url": "https://i/3.jpg"}));
        assert_eq!((p.index, p.url.as_str(), p.image_url.as_str()), (3, "/p/3", "https://i/3.jpg"));
    }

    #[test]
    fn a_repo_entry_shows_what_is_installed() {
        let e = RepoEntry { name: "MangaDex".into(), pkg: "md".into(), apk: "md.apk".into(), lang: "all".into(), code: 9,
            version: "1.4.9".into(), nsfw: 1, repo_base_url: "https://r".into(), installed_code: 0, source_ids: vec![1, 2], kind: 0 };
        let installed = HashMap::from([("md".to_string(), 7i64)]);
        let r = repo_extension(&e, &installed);
        assert_eq!((r.name.as_str(), r.pkg.as_str(), r.code, r.installed_code), ("MangaDex", "md", 9, 7));
        assert_eq!(r.source_ids, vec![1, 2]);
        assert_eq!(repo_extension(&e, &HashMap::new()).installed_code, 0);
    }
}
