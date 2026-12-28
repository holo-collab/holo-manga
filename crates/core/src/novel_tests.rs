use std::io::Write;
use std::path::PathBuf;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::db::MangaDb;
use crate::model::{AppSettings, RepoExtension, SourceInfo};
use crate::ui::AppState;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "holo-novel-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_synthetic_epub(path: &Path, epub3: bool) {
    let file = File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();

    zip.start_file("mimetype", opts).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();

    zip.start_file("META-INF/container.xml", opts).unwrap();
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#,
    )
    .unwrap();

    let opf = if epub3 {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package version="3.0" xmlns="http://www.idpf.org/2007/opf">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Skyward &amp; Steel</dc:title>
    <dc:creator>A. Author</dc:creator>
    <dc:description>&lt;p&gt;An epic &lt;em&gt;journey&lt;/em&gt;.&lt;/p&gt;</dc:description>
    <dc:subject>Fantasy</dc:subject>
    <dc:subject>LitRPG</dc:subject>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="cover-img" href="images/cover.png" media-type="image/png" properties="cover-image"/>
    <item id="art1" href="images/insert.jpg" media-type="image/jpeg"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="nav"/>
    <itemref idref="ch1"/>
    <itemref idref="ch2"/>
  </spine>
</package>"#
    } else {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package version="2.0" xmlns="http://www.idpf.org/2007/opf">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Skyward &amp; Steel</dc:title>
    <dc:creator>A. Author</dc:creator>
    <dc:description>An epic journey.</dc:description>
    <dc:subject>Fantasy</dc:subject>
    <meta name="cover" content="cover-img"/>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="cover-img" href="images/cover.png" media-type="image/png"/>
    <item id="art1" href="images/insert.jpg" media-type="image/jpeg"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine toc="ncx">
    <itemref idref="ch1"/>
    <itemref idref="ch2"/>
  </spine>
</package>"#
    };
    zip.start_file("OEBPS/content.opf", opts).unwrap();
    zip.write_all(opf.as_bytes()).unwrap();

    if epub3 {
        zip.start_file("OEBPS/nav.xhtml", opts).unwrap();
        zip.write_all(
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>TOC</title></head><body>
<nav epub:type="toc"><ol>
  <li><a href="text/ch1.xhtml">Chapter 1: Departure</a></li>
  <li><a href="text/ch2.xhtml">Chapter 2: The Gate</a></li>
</ol></nav></body></html>"#,
        )
        .unwrap();
    } else {
        zip.start_file("OEBPS/toc.ncx", opts).unwrap();
        zip.write_all(
            br#"<ncx version="2005-1"><navMap>
  <navPoint id="p1" playOrder="1"><navLabel><text>Chapter 1: Departure</text></navLabel><content src="text/ch1.xhtml"/></navPoint>
  <navPoint id="p2" playOrder="2"><navLabel><text>Chapter 2: The Gate</text></navLabel><content src="text/ch2.xhtml#top"/></navPoint>
</navMap></ncx>"#,
        )
        .unwrap();
    }

    zip.start_file("OEBPS/images/cover.png", opts).unwrap();
    zip.write_all(b"\x89PNGFAKECOVER").unwrap();
    zip.start_file("OEBPS/images/insert.jpg", opts).unwrap();
    zip.write_all(b"\xFF\xD8\xFFFAKEINSERT").unwrap();

    zip.start_file("OEBPS/text/ch1.xhtml", opts).unwrap();
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
  <head><title>Ch1</title><style>body{color:red}</style><script>alert(1)</script></head>
  <body>
    <h1>Chapter 1: Departure</h1>
    <p>She held her <b>blade</b> close and whispered, <em>&ldquo;Stay back.&rdquo;</em></p>
    <hr/>
    <blockquote><p>Ancient vow &amp; oath.</p></blockquote>
    <img src="../images/insert.jpg" alt="Color Insert"/>
    <table>
      <tr><th>Stat</th><th>Value</th></tr>
      <tr><td>HP</td><td>120/120</td></tr>
    </table>
  </body>
</html>"#,
    )
    .unwrap();

    zip.start_file("OEBPS/text/ch2.xhtml", opts).unwrap();
    zip.write_all(b"<html><body><p>Beyond the gate waited silence.</p></body></html>")
        .unwrap();
    zip.finish().unwrap();
}

#[test]
fn epub2_and_epub3_roundtrip_metadata_toc_html_and_resources() {
    for epub3 in [false, true] {
        let dir = temp_dir(if epub3 { "epub3" } else { "epub2" });
        let epub_path = dir.join("book.epub");
        build_synthetic_epub(&epub_path, epub3);

        let items = scan_local_novels(&dir);
        assert_eq!(items.len(), 1);
        let book = &items[0];
        assert_eq!(book.source_id, LOCAL_NOVEL_SOURCE_ID);
        assert_eq!(book.kind, MediaKind::Novel.as_i32());
        assert_eq!(book.title, "Skyward & Steel");
        assert_eq!(book.author, "A. Author");
        assert!(book.description.contains("epic journey"));
        assert!(book.genre.contains("Fantasy"));
        assert!(book.thumbnail_url.starts_with(EPUB_SCHEME));

        let (cover_bytes, cover_mime) = load_local_novel_resource(&book.thumbnail_url).unwrap();
        assert_eq!(cover_bytes, b"\x89PNGFAKECOVER");
        assert_eq!(cover_mime, "image/png");

        // Chapters are returned newest-first.
        let chs = list_local_novel_chapters(&book.url);
        assert_eq!(chs.len(), 2);
        assert_eq!(chs[0].name, "Chapter 2: The Gate");
        assert_eq!(chs[1].name, "Chapter 1: Departure");
        assert!((chs[1].chapter_number - 1.0).abs() < 0.01);

        let doc = load_local_novel_chapter(&chs[1].url).unwrap();
        assert!(matches!(&doc.blocks[0], NovelBlock::Heading { level: 1, .. }));
        let NovelBlock::Paragraph { runs } = &doc.blocks[1] else {
            panic!("expected paragraph, got {:?}", doc.blocks[1]);
        };
        assert!(runs.iter().any(|r| r.bold && r.text == "blade"));
        assert!(runs.iter().any(|r| r.italic && r.text.contains("“Stay back.”")));
        assert!(matches!(doc.blocks[2], NovelBlock::Divider));
        assert!(matches!(doc.blocks[3], NovelBlock::Blockquote { .. }));
        let NovelBlock::Image { url, alt } = &doc.blocks[4] else {
            panic!("expected image, got {:?}", doc.blocks[4]);
        };
        assert_eq!(alt, "Color Insert");
        let (img_bytes, img_mime) = load_local_novel_resource(url).unwrap();
        assert_eq!(img_bytes, b"\xFF\xD8\xFFFAKEINSERT");
        assert_eq!(img_mime, "image/jpeg");

        let NovelBlock::Table { rows } = &doc.blocks[5] else {
            panic!("expected table, got {:?}", doc.blocks[5]);
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0][0].text, "Stat");
        assert!(rows[0][0][0].bold);
        assert_eq!(rows[1][1][0].text, "120/120");
        let plain = doc.plain_text();
        assert!(!plain.contains("alert(1)"));
        assert!(!plain.contains("color:red"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn plain_txt_splitting_and_messy_html_parsing() {
    let dir = temp_dir("txt");
    let txt_path = dir.join("wanderer.txt");
    std::fs::write(
        &txt_path,
        "Prologue\n\nBefore the dawn.\n\nChapter 1: Roads\nFirst line.\n\n***\n\nSecond line.\n\nChapter 2: Rain\nIt poured.\n",
    )
    .unwrap();

    let items = scan_local_novels(&dir);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "wanderer");
    let chs = list_local_novel_chapters(&items[0].url);
    assert_eq!(chs.len(), 3);
    assert_eq!(chs[0].name, "Chapter 2: Rain");
    assert_eq!(chs[1].name, "Chapter 1: Roads");
    assert_eq!(chs[2].name, "Prologue");

    let ch1 = load_local_novel_chapter(&chs[1].url).unwrap();
    assert_eq!(ch1.blocks.len(), 3);
    assert!(matches!(ch1.blocks[1], NovelBlock::Divider));

    let messy = r#"
        <!-- hidden -->
        <script>bad()</script>
        <div>Hello &amp; <em><strong>world</strong></em>!&#160;&#x2605;</div>
        <img src="/art/01.webp" alt="map">
        <img src="02.png">
        <table><tr><td>ATK</td><td>99</td></tr></table>
    "#;
    let doc = parse_chapter_html(messy, Some("https://novel.example/book/ch1/index.html"));
    let plain = doc.plain_text();
    assert!(plain.contains("Hello & world! ★"));
    assert!(!plain.contains("bad()"));
    let NovelBlock::Paragraph { runs } = &doc.blocks[0] else {
        panic!("expected paragraph");
    };
    assert!(runs.iter().any(|r| r.italic && r.bold && r.text == "world"));
    assert!(matches!(&doc.blocks[1], NovelBlock::Image { url, .. } if url == "https://novel.example/art/01.webp"));
    assert!(matches!(&doc.blocks[2], NovelBlock::Image { url, .. } if url == "https://novel.example/book/ch1/02.png"));
    assert!(matches!(&doc.blocks[3], NovelBlock::Table { rows } if rows.len() == 1));
    assert_eq!(normalize_zip_path("OEBPS/../../etc/passwd"), "etc/passwd");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn media_kind_novel_settings_and_dynamic_switcher_visibility() {
    let db = MangaDb::open_in_memory().unwrap();
    let s = AppSettings {
        media_kind: MediaKind::Novel,
        novel_mode: "paged".into(),
        novel_theme: "sepia".into(),
        novel_font: "sans".into(),
        novel_font_size_sp: 22.0,
        novel_line_height: 1.8,
        novel_margin_dp: 28.0,
        novel_para_spacing_em: 1.1,
        ..Default::default()
    };
    db.save_settings(&s).unwrap();
    let loaded = db.load_settings();
    assert_eq!(loaded.media_kind, MediaKind::Novel);
    assert_eq!(loaded.novel_mode, "paged");
    assert_eq!(loaded.novel_theme, "sepia");
    assert_eq!(loaded.novel_font, "sans");
    assert!((loaded.novel_font_size_sp - 22.0).abs() < 0.01);
    assert!((loaded.novel_line_height - 1.8).abs() < 0.01);
    assert!((loaded.novel_margin_dp - 28.0).abs() < 0.01);
    assert!((loaded.novel_para_spacing_em - 1.1).abs() < 0.01);

    // Switcher always shows all 3 media kinds (Manga | Anime | Novels), while `has_novel_presence`
    // tracks whether novel titles/sources/extensions exist yet.
    let mut st = AppState::new(1.0);
    assert!(!st.has_novel_presence());
    assert_eq!(
        st.available_media_kinds(),
        &[MediaKind::Manga, MediaKind::Anime, MediaKind::Novel]
    );
    assert_eq!(st.big_tabs().len(), 5);

    // Adding a novel source sets `has_novel_presence` to true.
    st.sources.push(SourceInfo {
        id: 9001,
        name: "Test Novel Site".into(),
        kind: MediaKind::Novel.as_i32(),
        ..Default::default()
    });
    assert!(st.has_novel_presence());
    assert_eq!(
        st.available_media_kinds(),
        &[MediaKind::Manga, MediaKind::Anime, MediaKind::Novel]
    );
    assert_eq!(st.big_tabs().len(), 5);

    // Removing the source and adding a novel repo extension keeps presence true.
    st.sources.clear();
    assert!(!st.has_novel_presence());
    st.repo_extensions.push(RepoExtension {
        name: "LN Source".into(),
        pkg: "ln.test".into(),
        kind: MediaKind::Novel.as_i32(),
        ..Default::default()
    });
    assert!(st.has_novel_presence());

    // DB library counts isolate kind = 2 cleanly.
    let m = db
        .upsert_manga(&MangaItem {
            source_id: LOCAL_NOVEL_SOURCE_ID,
            url: "/tmp/book.epub".into(),
            title: "My Light Novel".into(),
            kind: MediaKind::Novel.as_i32(),
            ..Default::default()
        })
        .unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    assert_eq!(db.count_library(0), 0);
    assert_eq!(db.count_library(1), 0);
    assert_eq!(db.count_library(2), 1);
    st.repo_extensions.clear();
    st.reload_library(&db);
    assert!(st.has_novel_presence());
    assert_eq!(st.library_summary(), "1 novel");
    assert_eq!(st.other_side_label().as_deref(), Some("Switch to Novels · 1 title"));
}

#[test]
fn novel_survives_tachibk_backup_and_restore_with_kind_two() {
    let src = MangaDb::open_in_memory().unwrap();
    let novel = src
        .upsert_manga(&MangaItem {
            source_id: LOCAL_NOVEL_SOURCE_ID,
            url: "epub://frost.epub".into(),
            title: "Frost Citadel".into(),
            kind: MediaKind::Novel.as_i32(),
            ..Default::default()
        })
        .unwrap();
    src.set_in_library(novel.id, true, 0).unwrap();
    let ch = ChapterItem {
        manga_id: novel.id,
        url: "ch1".into(),
        name: "Chapter 1".into(),
        chapter_number: 1.0,
        last_page_read: 420,
        total_pages: 1000,
        ..Default::default()
    };
    let _ = src.sync_chapters(novel.id, &[ch], 1000);

    let path = std::env::temp_dir().join(format!("holo-novel-bk-{}.tachibk", std::process::id()));
    let _ = std::fs::remove_file(&path);
    crate::backup::create_tachibk_file(&src, &path).unwrap();

    let mut dst = MangaDb::open_in_memory().unwrap();
    let _stats = crate::backup::restore_tachibk_file(&mut dst, &path).unwrap();
    let _ = std::fs::remove_file(&path);

    let restored = dst.list_library(None, "", 2).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].kind, 2);
    assert_eq!(restored[0].title, "Frost Citadel");
    assert_eq!(dst.count_library(0), 0);
    assert_eq!(dst.count_library(1), 0);
}

#[test]
fn downloaded_novel_loads_offline_and_toggles_translated_json() {
    let dir = std::env::temp_dir().join(format!("holo-novel-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".tl")).unwrap();
    let orig = NovelDocument {
        blocks: vec![NovelBlock::Paragraph {
            runs: vec![TextRun { text: "原文".into(), ..Default::default() }],
        }],
    };
    let tl = NovelDocument {
        blocks: vec![NovelBlock::Paragraph {
            runs: vec![TextRun { text: "Original text".into(), ..Default::default() }],
        }],
    };
    std::fs::write(dir.join("novel.json"), serde_json::to_vec(&orig).unwrap()).unwrap();
    std::fs::write(dir.join(".tl/novel.json"), serde_json::to_vec(&tl).unwrap()).unwrap();

    let (d0, is_tl0, has_tl0) =
        crate::ui::AppState::load_downloaded_novel_doc(&dir.to_string_lossy(), false).unwrap();
    assert!(!is_tl0 && has_tl0);
    assert_eq!(d0.plain_text(), "原文");

    let (d1, is_tl1, has_tl1) =
        crate::ui::AppState::load_downloaded_novel_doc(&dir.to_string_lossy(), true).unwrap();
    assert!(is_tl1 && has_tl1);
    assert_eq!(d1.plain_text(), "Original text");
    let _ = std::fs::remove_dir_all(&dir);
}
