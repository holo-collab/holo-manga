use manga_ext_host::repo::{self, RepoEntry};
use std::io::Write;

#[test]
fn a_repo_address_gives_the_index_to_fetch_and_the_base_for_apks() {
    assert_eq!(
        repo::index_url(" https://raw.githubusercontent.com/yuzono/anime-repo/repo/index.min.json "),
        ("https://raw.githubusercontent.com/yuzono/anime-repo/repo/index.min.json".to_string(), "https://raw.githubusercontent.com/yuzono/anime-repo/repo".to_string())
    );
    assert_eq!(
        repo::index_url("https://github.com/keiyoushi/extensions/raw/repo/"),
        ("https://github.com/keiyoushi/extensions/raw/repo/index.pb".to_string(), "https://github.com/keiyoushi/extensions/raw/repo".to_string())
    );
}

const JSON: &str = r#"[
  {"name":"Tachiyomi: MangaFoo","pkg":"eu.kanade.tachiyomi.extension.en.mangafoo","apk":"tachiyomi-en.mangafoo-v1.4.2.apk","lang":"en","code":2,"version":"1.4.2","nsfw":0,
   "sources":[{"name":"MangaFoo","lang":"en","id":"1234567890123","baseUrl":"https://foo"}]},
  {"name":"Aniyomi: AnimeBar","pkg":"eu.kanade.tachiyomi.animeextension.en.animebar","apk":"aniyomi-en.animebar-v14.7.apk","lang":"en","code":7,"version":"14.7","nsfw":1,
   "sources":[{"name":"AnimeBar","lang":"en","id":"-42"}]},
  {"name":"Aniyomi: Torrents","pkg":"eu.kanade.tachiyomi.animeextension.all.torrents","apk":"t.apk","lang":"all","code":1,"version":"14.1","nsfw":0,"torrent":1}
]"#;

#[test]
fn a_json_index_is_read_like_the_phone_reads_it() {
    let list = repo::parse_json(JSON.as_bytes(), "https://repo.example/repo").unwrap();
    assert_eq!(list.len(), 2, "torrent extensions are left out");
    assert_eq!(
        list[0],
        RepoEntry {
            name: "MangaFoo".into(),
            pkg: "eu.kanade.tachiyomi.extension.en.mangafoo".into(),
            apk: "tachiyomi-en.mangafoo-v1.4.2.apk".into(),
            lang: "en".into(),
            code: 2,
            version: "1.4.2".into(),
            nsfw: 0,
            cloudflare: false,
            repo_base_url: "https://repo.example/repo".into(),
            installed_code: 0,
            source_ids: vec![1234567890123],
            kind: 0,
        }
    );
    assert_eq!((list[1].name.as_str(), list[1].kind, list[1].nsfw), ("AnimeBar", 1, 1));
    assert_eq!(list[1].source_ids, vec![-42]);
    assert_eq!(repo::apk_url(&list[0]), "https://repo.example/repo/apk/tachiyomi-en.mangafoo-v1.4.2.apk");
}

#[test]
fn keiyoushis_outdated_app_stub_is_recognised() {
    let stub = r#"[{"name":"Outdated App","pkg":"eu.kanade.tachiyomi.extension.all.keiyoushi","apk":"x.apk","lang":"all","code":1,"version":"1.4.1","nsfw":0}]"#;
    assert!(repo::is_outdated_stub(stub.as_bytes()));
    assert!(!repo::is_outdated_stub(JSON.as_bytes()));
}

// A tiny protobuf writer, enough to build index.pb files for the tests.
fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}
fn field_bytes(n: u64, bytes: &[u8], out: &mut Vec<u8>) {
    varint(n << 3 | 2, out);
    varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}
fn field_int(n: u64, v: u64, out: &mut Vec<u8>) {
    varint(n << 3, out);
    varint(v, out);
}
fn extension(name: &str, pkg: &str, apk: &str, code: u64, version: &str, rating: u64, sources: &[(i64, &str)]) -> Vec<u8> {
    let mut e = Vec::new();
    field_bytes(1, name.as_bytes(), &mut e);
    field_bytes(2, pkg.as_bytes(), &mut e);
    if !apk.is_empty() {
        let mut d = Vec::new();
        field_bytes(1, apk.as_bytes(), &mut d);
        field_bytes(2, b"https://cdn/icon.png", &mut d);
        field_bytes(3, &d, &mut e);
    }
    field_int(5, code, &mut e);
    field_bytes(6, version.as_bytes(), &mut e);
    field_int(7, rating, &mut e);
    for (id, lang) in sources {
        let mut s = Vec::new();
        field_int(1, *id as u64, &mut s);
        field_bytes(2, b"Name", &mut s);
        field_bytes(3, lang.as_bytes(), &mut s);
        field_bytes(8, &s, &mut e);
    }
    e
}
fn index(exts: &[Vec<u8>]) -> Vec<u8> {
    let mut list = Vec::new();
    for e in exts {
        field_bytes(1, e, &mut list);
    }
    let mut out = Vec::new();
    field_int(100, 7, &mut out); // an unrelated field first
    field_bytes(101, &list, &mut out);
    out
}

#[test]
fn a_protobuf_index_is_read_like_the_phone_reads_it() {
    let bytes = index(&[
        extension("Tachiyomi: MangaDex", "eu.kanade.tachiyomi.extension.all.mangadex", "https://github.com/x/mangadex.apk", 65, "1.6.5", 3, &[(11, "en"), (12, "ja"), (13, "all")]),
        extension("Weeb", "eu.kanade.tachiyomi.extension.en.weeb", "https://github.com/x/weeb.apk", 3, "1.6.3", 1, &[(21, "en")]),
        extension("Multi", "eu.kanade.tachiyomi.extension.multi", "https://github.com/x/multi.apk", 1, "1.6.1", 2, &[(31, "fr"), (32, "en")]),
        extension("No download", "eu.kanade.tachiyomi.extension.en.gone", "", 1, "1.6.1", 1, &[]),
    ]);
    let list = repo::parse_pb(&bytes, "https://github.com/x").unwrap();
    assert_eq!(list.len(), 3, "extensions without a download are left out");
    assert_eq!((list[0].name.as_str(), list[0].lang.as_str(), list[0].nsfw, list[0].code), ("MangaDex", "all", 1, 65));
    assert_eq!(list[0].source_ids, vec![11, 12, 13]);
    assert_eq!(repo::apk_url(&list[0]), "https://github.com/x/mangadex.apk");
    assert_eq!((list[1].lang.as_str(), list[1].nsfw), ("en", 0));
    assert_eq!(list[2].lang, "en", "several languages: English wins");
}

#[test]
fn a_gzipped_protobuf_index_reads_the_same() {
    let plain = index(&[extension("A", "eu.kanade.tachiyomi.animeextension.en.a", "https://x/a.apk", 1, "14.1", 1, &[(5, "en")])]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&plain).unwrap();
    let list = repo::parse_pb(&gz.finish().unwrap(), "https://x").unwrap();
    assert_eq!((list.len(), list[0].kind), (1, 1));
}

#[test]
fn a_broken_index_is_an_error_not_a_crash() {
    assert!(repo::parse_json(b"<html>rate limited</html>", "https://x").is_err());
    let bytes = index(&[extension("A", "p.a", "https://x/a.apk", 1, "1", 1, &[(1, "en")])]);
    for len in 0..bytes.len() {
        let _ = repo::parse_pb(&bytes[..len], "https://x");
    }
}

/// Needs the internet: `cargo test -p manga-ext-host -- --ignored`.
#[test]
#[ignore]
fn the_real_keiyoushi_and_yuzono_repos_are_read() {
    let manga = repo::fetch("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json").unwrap();
    let mangadex = manga.iter().find(|e| e.pkg == "eu.kanade.tachiyomi.extension.all.mangadex").expect("MangaDex listed");
    assert!(manga.len() > 500, "{} manga extensions", manga.len());
    assert!(repo::apk_url(mangadex).ends_with(".apk"));
    let anime = repo::fetch("https://raw.githubusercontent.com/yuzono/anime-repo/repo/index.min.json").unwrap();
    let pahe = anime.iter().find(|e| e.pkg == "eu.kanade.tachiyomi.animeextension.en.animepahe").expect("AnimePahe listed");
    assert_eq!(pahe.kind, 1);
    assert!(repo::apk_url(pahe).starts_with("https://raw.githubusercontent.com/yuzono/anime-repo/repo/apk/"));
    println!("{} manga, {} anime extensions; {} at {}", manga.len(), anime.len(), pahe.name, repo::apk_url(pahe));
}
