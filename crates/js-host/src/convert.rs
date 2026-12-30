//! Turns converted extension and repo answers into the shapes the shared app uses.

use holo_ext_js::engine::{Chapter, PageRef, Title};
use holo_ext_js::index;
use holo_ext_js::store::SourceDesc;
use manga_core::model::{ChapterItem, MangaItem, PageInfo, RepoExtension, SourceInfo};
use manga_ext_host::repo::RepoEntry;
use std::collections::HashMap;

/// A source as the app lists it; `pkg` and `nsfw` come from its extension.
pub fn source_info(s: &SourceDesc, pkg: &str, nsfw: bool) -> SourceInfo {
    SourceInfo {
        id: s.id,
        name: s.name.clone(),
        lang: s.lang.clone(),
        pkg_name: pkg.to_string(),
        supports_latest: s.latest,
        is_nsfw: nsfw,
        is_local: false,
        base_url: s.site.clone(),
        kind: s.effective_kind(),
        configurable: s.settings,
    }
}

/// A title as a feed or the details listed it.
pub fn manga_item(source_id: i64, kind: i32, t: &Title) -> MangaItem {
    MangaItem {
        source_id,
        kind,
        url: t.url.clone(),
        title: t.title.clone(),
        author: t.author.clone(),
        artist: t.artist.clone(),
        description: t.description.clone(),
        genre: t.genre.clone(),
        status: t.status,
        thumbnail_url: t.thumbnail_url.clone(),
        ..Default::default()
    }
}

/// A chapter or episode as the extension listed it.
pub fn chapter_item(c: &Chapter) -> ChapterItem {
    ChapterItem {
        url: c.url.clone(),
        name: c.name.clone(),
        scanlator: c.scanlator.clone(),
        chapter_number: c.number,
        date_upload: c.date,
        ..Default::default()
    }
}

pub fn page_info(p: &PageRef) -> PageInfo {
    PageInfo { index: p.index, url: p.url.clone(), image_url: p.image_url.clone() }
}

/// A converted extension index entry turned into a repo list item for the UI.
pub fn index_entry_extension(e: &index::Entry, repo_url: &str, base: &str, installed_code: i64) -> RepoExtension {
    RepoExtension {
        name: e.name.clone(),
        pkg: e.pkg.clone(),
        apk: e.module.clone(),
        lang: e.lang.clone(),
        code: e.code,
        version: e.version.clone(),
        nsfw: e.nsfw,
        cloudflare: e.cloudflare,
        repo_base_url: base.to_string(),
        repo_url: repo_url.trim().trim_end_matches('/').to_string(),
        installed_code,
        installed_version: String::new(),
        unpacked_sha256: (!e.unpacked_sha256.is_empty()).then(|| e.unpacked_sha256.clone()),
        installed_sha256: None,
        source_ids: e.sources.iter().map(|s| s.id).collect(),
        kind: match e.kind.as_str() {
            "anime" => 1,
            "novel" => 2,
            _ => 0,
        },
        stand_in: false,
    }
}

/// A Mihon/Aniyomi repo's extension entry (kept for repo parsing tests).
#[allow(dead_code)]
pub fn repo_extension(e: &RepoEntry, installed: &HashMap<String, i64>) -> RepoExtension {
    RepoExtension {
        name: e.name.clone(),
        pkg: e.pkg.clone(),
        apk: e.apk.clone(),
        lang: e.lang.clone(),
        code: e.code,
        version: e.version.clone(),
        nsfw: e.nsfw,
        cloudflare: e.cloudflare,
        repo_base_url: e.repo_base_url.clone(),
        repo_url: String::new(),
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

    fn source(anime: bool) -> SourceDesc {
        SourceDesc { id: 42, name: "Pahe".into(), lang: "en".into(), anime, kind: i32::from(anime), settings: true, latest: true, site: "https://pahe.example".into() }
    }

    #[test]
    fn a_title_from_an_anime_source_is_anime() {
        let t = Title { url: "/a/1".into(), title: "Show".into(), ..Default::default() };
        assert_eq!(manga_item(7, 1, &t).kind, 1);
        assert_eq!(manga_item(7, 0, &t).kind, 0);
        assert_eq!(manga_item(7, 2, &t).kind, 2);
    }

    #[test]
    fn novel_kind_roundtrips_through_source_and_index_entry() {
        let src = SourceDesc { id: 99, name: "Royal Road".into(), lang: "en".into(), anime: false, kind: 2, latest: false, settings: false, site: "https://rr.example".into() };
        assert_eq!(source_info(&src, "lnreader.royalroad", false).kind, 2);
        let e = index::Entry {
            name: "Royal Road".into(),
            pkg: "lnreader.royalroad".into(),
            version: "1.0.0".into(),
            lang: "en".into(),
            kind: "novel".into(),
            module: "https://rr.example/p.js".into(),
            build: index::BUILD_LNREADER.into(),
            sources: vec![index::IndexSource { id: 99, name: "Royal Road".into(), lang: "en".into() }],
            ..Default::default()
        };
        assert_eq!(index_entry_extension(&e, "https://rr.example/plugins.min.json", "https://rr.example", 0).kind, 2);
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
    fn chapters_pages_and_repo_entries_convert_cleanly() {
        let c = chapter_item(&Chapter { url: "/c/5".into(), name: "Ch. 5".into(), number: 5.5, date: 1700000000000, scanlator: "Team".into() });
        assert_eq!((c.url.as_str(), c.chapter_number, c.date_upload), ("/c/5", 5.5, 1700000000000));
        let p = page_info(&PageRef { index: 3, url: "/p/3".into(), image_url: "https://i/3.jpg".into() });
        assert_eq!((p.index, p.image_url.as_str()), (3, "https://i/3.jpg"));
        let e = RepoEntry { name: "MangaDex".into(), pkg: "md".into(), apk: "md.apk".into(), lang: "all".into(), code: 9,
            version: "1.4.9".into(), nsfw: 1, cloudflare: false, repo_base_url: "https://r".into(), installed_code: 0, source_ids: vec![1, 2], kind: 0 };
        let r = repo_extension(&e, &HashMap::from([("md".to_string(), 7i64)]));
        assert_eq!((r.pkg.as_str(), r.installed_code, r.source_ids.len()), ("md", 7, 2));
    }
}
