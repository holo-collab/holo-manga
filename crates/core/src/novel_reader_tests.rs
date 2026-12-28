use super::*;
use crate::novel::{NovelBlock, NovelDocument, TextRun};

struct FixedMetrics;

impl NovelTextMetrics for FixedMetrics {
    fn measure(
        &mut self,
        text: &str,
        em_px: f32,
        _bold: bool,
        _italic: bool,
        _code: bool,
        _serif: bool,
    ) -> f32 {
        text.chars().count() as f32 * em_px * 0.55
    }
}

fn plain_run(s: &str) -> TextRun {
    TextRun {
        text: s.into(),
        ..Default::default()
    }
}

fn sample_novel_and_chapters(db: &MangaDb) -> (MangaItem, Vec<ChapterItem>) {
    let mut manga = MangaItem {
        source_id: -10,
        url: "epub://demo.epub".into(),
        title: "Chronicles of the Frost Citadel".into(),
        kind: MediaKind::Novel.as_i32(),
        in_library: true,
        ..Default::default()
    };
    let manga = db.upsert_manga(&manga).expect("upsert novel");
    // Chapters ordered newest-first in Holo Manga: index 0 is Ch 2, index 1 is Ch 1.
    let raw = vec![
        ChapterItem {
            manga_id: manga.id,
            url: "ch2".into(),
            name: "Chapter 2: The Gate".into(),
            chapter_number: 2.0,
            ..Default::default()
        },
        ChapterItem {
            manga_id: manga.id,
            url: "ch1".into(),
            name: "Chapter 1: Departure".into(),
            chapter_number: 1.0,
            ..Default::default()
        },
    ];
    let _ = db.sync_chapters(manga.id, &raw, 1000);
    let chapters = db.list_chapters(manga.id).expect("list chapters");
    (manga, chapters)
}

fn rich_doc() -> NovelDocument {
    let mut blocks = vec![
        NovelBlock::Heading {
            level: 1,
            runs: vec![plain_run("Chapter 1: Departure")],
        },
        NovelBlock::Blockquote {
            runs: vec![TextRun {
                text: "Winter arrived before the northern lanterns could be lit.".into(),
                italic: true,
                ..Default::default()
            }],
        },
        NovelBlock::Divider,
        NovelBlock::Image {
            url: "epub://demo.epub#images/map.png".into(),
            alt: "Northern citadel map".into(),
        },
        NovelBlock::Table {
            rows: vec![
                vec![vec![plain_run("Stat")], vec![plain_run("Value")]],
                vec![vec![plain_run("STR")], vec![plain_run("42")]],
                vec![vec![plain_run("INT")], vec![plain_run("19")]],
            ],
        },
    ];
    for i in 0..16 {
        blocks.push(NovelBlock::Paragraph {
            runs: vec![
                plain_run(&format!("Paragraph {i} opens with a crisp wind across the battlements and ")),
                TextRun {
                    text: "crystalline".into(),
                    bold: true,
                    ..Default::default()
                },
                plain_run(" echoes trailing downward through the stone stairwell toward the quiet harbor below."),
            ],
        });
    }
    NovelDocument { blocks }
}

fn setup_state(db: &MangaDb) -> (AppState, MangaItem, Vec<ChapterItem>) {
    let mut st = AppState::new(1.0);
    st.width = 400.0;
    st.height = 700.0;
    st.top_ins = 20.0;
    st.bot_ins = 16.0;
    st.load_from_db(db);
    let (manga, chapters) = sample_novel_and_chapters(db);
    (st, manga, chapters)
}

#[test]
fn open_reader_dispatches_novel_and_fetches_chapter() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.open_reader(manga.clone(), chapters, 1);
    assert_eq!(st.screen, Screen::NovelReader);
    assert!(st.novel_reader.is_some());
    assert!(st.reader.is_none());
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppCmd::FetchNovelChapter { source_id, chapter_url }
            if *source_id == manga.source_id && chapter_url == "ch1"
    )));
}

#[test]
fn reflow_layout_wraps_paginates_and_renders_all_block_kinds() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.settings.novel_mode = "paged".into();
    st.open_reader(manga.clone(), chapters, 1);
    let _ = st.take_cmds();

    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let img_cmds = st.take_cmds();
    assert!(img_cmds.iter().any(|c| matches!(c, AppCmd::FetchPageImage { .. })));

    let mut m = FixedMetrics;
    st.ensure_novel_layout(&mut m);
    let nr = st.novel_reader.as_ref().unwrap();
    assert!(nr.layout.pages.len() >= 3, "expected multiple pages, got {}", nr.layout.pages.len());
    assert!(nr.layout.blocks.iter().any(|b| matches!(b.kind, LaidBlockKind::Text { is_heading: true, .. })));
    assert!(nr.layout.blocks.iter().any(|b| matches!(b.kind, LaidBlockKind::Text { is_quote: true, .. })));
    assert!(nr.layout.blocks.iter().any(|b| matches!(b.kind, LaidBlockKind::Divider)));
    assert!(nr.layout.blocks.iter().any(|b| matches!(b.kind, LaidBlockKind::Image { .. })));
    assert!(nr.layout.blocks.iter().any(|b| matches!(b.kind, LaidBlockKind::Table { .. })));

    // Verify no page splits a line vertically across page boundaries.
    for p in &nr.layout.pages {
        for blk in &nr.layout.blocks {
            if let LaidBlockKind::Text { lines, .. } = &blk.kind {
                for l in lines {
                    let mid = l.y + l.h * 0.5;
                    if mid >= p.y_top && mid <= p.y_bottom {
                        assert!(l.y >= p.y_top - 1.0 && l.y + l.h <= p.y_bottom + 1.0);
                    }
                }
            }
        }
    }
}

#[test]
fn anchor_preserved_across_mode_switch_and_font_resize() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.open_reader(manga.clone(), chapters, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let mut m = FixedMetrics;
    st.ensure_novel_layout(&mut m);

    // Scroll roughly halfway through the chapter.
    let half = st.novel_reader.as_ref().unwrap().max_scroll * 0.5;
    st.novel_reader.as_mut().unwrap().scroll_y = half;
    let before = st.novel_reader.as_ref().unwrap().current_anchor(false);
    assert!(before.0 > 0);

    // Switch scroll -> paged.
    st.novel_set_mode(true, &db);
    st.ensure_novel_layout(&mut m);
    let after_paged = st.novel_reader.as_ref().unwrap().current_anchor(true);
    assert!((after_paged.0 as isize - before.0 as isize).abs() <= 2);

    // Bump font size significantly while in paged mode.
    st.novel_adjust_typography(NovelSheetControl::FontSizePlus, &db);
    st.novel_adjust_typography(NovelSheetControl::FontSizePlus, &db);
    st.novel_adjust_typography(NovelSheetControl::FontSizePlus, &db);
    st.ensure_novel_layout(&mut m);
    let after_resize = st.novel_reader.as_ref().unwrap().current_anchor(true);
    assert!((after_resize.0 as isize - after_paged.0 as isize).abs() <= 2);
}

#[test]
fn progress_persists_in_db_marks_read_and_restores_on_reopen() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.open_reader(manga.clone(), chapters.clone(), 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let mut m = FixedMetrics;
    st.ensure_novel_layout(&mut m);

    st.novel_scrub_to(0.45, 1000, &db);
    let saved_mid = db.list_chapters(manga.id).unwrap()[1].clone();
    assert!((saved_mid.last_page_read - 450).abs() <= 2);
    assert_eq!(saved_mid.total_pages, 1000);
    assert!(!saved_mid.read);

    // Reopen and verify scroll position restores to ~45%.
    st.handle_back(&db);
    let fresh_ch = db.list_chapters(manga.id).unwrap();
    st.open_reader(manga.clone(), fresh_ch, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    st.ensure_novel_layout(&mut m);
    let restored = st.novel_reader.as_ref().unwrap().permille(false);
    assert!((restored - 450).abs() <= 5, "expected ~450, got {restored}");

    // Scrub to end and verify read flag.
    st.novel_scrub_to(1.0, 2000, &db);
    let saved_end = db.list_chapters(manga.id).unwrap()[1].clone();
    assert!(saved_end.read);
    assert_eq!(saved_end.last_page_read, 1000);
}

#[test]
fn selection_expand_copy_lookup_and_back_dismiss() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.open_reader(manga.clone(), chapters, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let _ = st.take_cmds();
    let mut m = FixedMetrics;
    st.ensure_novel_layout(&mut m);

    // Pick a known text span coordinate from the first paragraph.
    let (px, py) = st
        .novel_reader
        .as_ref()
        .unwrap()
        .layout
        .blocks
        .iter()
        .find_map(|b| match &b.kind {
            LaidBlockKind::Text { is_heading: false, is_quote: false, lines, .. } => {
                let l = lines.first()?;
                let s = l.spans.first()?;
                Some((s.x + 8.0, l.y + l.h * 0.5))
            }
            _ => None,
        })
        .expect("paragraph span");

    assert!(st.novel_select_word_at(px, py));
    let word = st.novel_reader.as_ref().unwrap().selection.as_ref().unwrap().text.clone();
    assert_eq!(word, "Paragraph");

    // Back dismisses selection before exiting the reader.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::NovelReader);
    assert!(st.novel_reader.as_ref().unwrap().selection.is_none());

    // Select again -> expand to paragraph -> copy.
    assert!(st.novel_select_word_at(px, py));
    assert!(st.novel_expand_selection_paragraph());
    let para_text = st.novel_reader.as_ref().unwrap().selection.as_ref().unwrap().text.clone();
    assert!(para_text.contains("crystalline"));
    assert!(st.novel_copy_selection());
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::CopyToClipboard { text, .. } if text == &para_text)));

    // Select again -> lookup opens wiktionary URL.
    assert!(st.novel_select_word_at(px, py));
    assert!(st.novel_lookup_selection());
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppCmd::OpenInBrowser { url } if url.0.contains("wiktionary.org/wiki/Paragraph")
    )));
}

#[test]
fn typography_sheet_and_chapter_picker_and_idle_vram_gate() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.open_reader(manga.clone(), chapters, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let _ = st.take_cmds();
    let mut m = FixedMetrics;
    st.ensure_novel_layout(&mut m);

    // Stationary Novel Reader MUST NOT keep animating.
    assert!(!st.needs_scroll_frame(), "stationary novel reader should settle to 0.0% idle CPU");

    // Typography edits persist to DB.
    st.novel_adjust_typography(NovelSheetControl::Theme(NovelTheme::Sepia), &db);
    st.novel_adjust_typography(NovelSheetControl::FontSans, &db);
    st.novel_adjust_typography(NovelSheetControl::MarginPlus, &db);
    let saved = db.load_settings();
    assert_eq!(saved.novel_theme, "sepia");
    assert_eq!(saved.novel_font, "sans");
    assert_eq!(saved.novel_margin_dp, st.settings.novel_margin_dp);

    // Open in-reader chapter drawer & tap row 0 (Chapter 2).
    st.novel_open_chapter_jump();
    assert!(st.novel_reader.as_ref().unwrap().chapters_open);
    let sheet = st.novel_chapters_sheet_rect();
    st.handle_novel_tap(sheet.x + 24.0, sheet.y + 44.0 + 12.0, 3000, &db);
    assert!(!st.novel_reader.as_ref().unwrap().chapters_open);
    assert_eq!(st.novel_reader.as_ref().unwrap().chapter_idx, 0);
    let sw_cmds = st.take_cmds();
    assert!(sw_cmds.iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
    assert!(sw_cmds.iter().any(|c| matches!(c, AppCmd::FetchNovelChapter { chapter_url, .. } if chapter_url == "ch2")));

    // Leaving Novel Reader releases VRAM and keep-screen-on cleanly.
    st.handle_back(&db);
    assert_ne!(st.screen, Screen::NovelReader);
    assert!(st.novel_reader.is_none());
    let exit_cmds = st.take_cmds();
    assert!(exit_cmds.iter().any(|c| matches!(c, AppCmd::CancelReaderPages)));
    assert!(exit_cmds.iter().any(|c| matches!(c, AppCmd::SetKeepScreenOn(false))));
}

#[test]
fn novel_inline_images_are_wanted_and_protected_while_open() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.toast("Tip: hold a chapter to select several");
    st.open_reader(manga.clone(), chapters, 1);
    assert!(st.active_toast().is_none(), "opening novel reader should clear lingering detail toast");
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    let key = st.novel_reader.as_ref().unwrap().page_key_for(0);
    assert!(st.wants_page_key(&key), "inline novel image key must be retained during upload");
    assert!(st.protected_page_keys().contains(&key), "inline novel image key must be protected from eviction");
    st.handle_back(&db);
    assert!(!st.wants_page_key(&key), "inline novel image key must be released on exit");
    assert!(st.protected_page_keys().is_empty());
}

#[test]
fn scroll_footer_clears_bottom_strip_with_safe_area_inset() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.settings.novel_mode = "scroll".into();
    st.density = 3.0;
    st.width = 1206.0;
    st.height = 2622.0;
    st.top_ins = 59.0 * st.density;
    st.bot_ins = 34.0 * st.density;
    st.open_reader(manga.clone(), chapters, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    st.ensure_novel_layout(&mut FixedMetrics);
    let max_s = st.novel_reader.as_ref().unwrap().max_scroll;
    st.novel_reader.as_mut().unwrap().scroll_y = max_s;
    let footer = st.novel_footer_next_rect().expect("Next chapter footer pill");
    let strip_top = st.height - (st.bot_ins + 30.0 * st.density);
    assert!(
        footer.y + footer.h <= strip_top - 16.0 * st.density,
        "footer pill bottom ({}) must clear strip_top ({}) by >=16dp",
        footer.y + footer.h,
        strip_top
    );
}

#[test]
fn scroll_prefetch_caches_next_chapter_and_overscroll_advances_instantly() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    st.settings.novel_mode = "scroll".into();
    st.open_reader(manga.clone(), chapters, 1);
    st.on_novel_chapter_loaded(manga.source_id, "ch1".into(), Some(rich_doc()), None);
    st.ensure_novel_layout(&mut FixedMetrics);
    st.take_cmds();

    // Scroll to 80% -> emits a single FetchNovelChapter prefetch for ch2.
    let max_s = st.novel_reader.as_ref().unwrap().max_scroll;
    st.novel_reader.as_mut().unwrap().scroll_y = max_s * 0.80;
    st.maybe_prefetch_next_novel_chapter();
    st.maybe_prefetch_next_novel_chapter(); // idempotent
    let pref_cmds = st.take_cmds();
    let fetches: Vec<_> = pref_cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchNovelChapter { chapter_url, .. } => Some(chapter_url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(fetches, vec!["ch2"], "must prefetch next chapter exactly once");

    // Delivering prefetched ch2 caches it silently without disturbing ch1.
    let ch2_doc = NovelDocument {
        blocks: vec![NovelBlock::Paragraph {
            runs: vec![plain_run("Chapter two begins here.")],
        }],
    };
    st.on_novel_chapter_doc(manga.source_id, "ch2", Some(ch2_doc), None);
    assert_eq!(st.novel_reader.as_ref().unwrap().chapter_idx, 1);
    assert!(st.novel_reader.as_ref().unwrap().prefetched_next.is_some());

    // Jump to bottom and wheel-scroll past bottom until pull_next hits threshold.
    st.novel_reader.as_mut().unwrap().scroll_y = max_s;
    let d = st.density;
    assert!(st.novel_wheel(-140.0 * d, 1000, &db));
    let nr = st.novel_reader.as_ref().unwrap();
    assert_eq!(nr.chapter_idx, 0, "overscroll should advance to ch2");
    assert!(!nr.loading, "prefetched chapter should open instantly with zero spinner");
    assert_eq!(nr.scroll_y, 0.0);
    assert_eq!(nr.pull_next, 0.0);
    assert!(!st.needs_scroll_frame(), "reader must settle to idle with no active anim");

    // Partial pull decays cleanly back to 0.0 and settles idle.
    st.novel_switch_chapter(1, false, 2000, &db);
    st.on_novel_chapter_doc(manga.source_id, "ch1", Some(rich_doc()), None);
    st.ensure_novel_layout(&mut FixedMetrics);
    let max_s1 = st.novel_reader.as_ref().unwrap().max_scroll;
    st.novel_reader.as_mut().unwrap().scroll_y = max_s1;
    st.touch.active = false;
    st.novel_reader.as_mut().unwrap().pull_next = 20.0 * d;
    assert!(st.needs_scroll_frame());
    for _ in 0..40 {
        st.step_scroll_by(1.0 / 60.0);
    }
    assert_eq!(st.novel_reader.as_ref().unwrap().pull_next, 0.0);
    assert!(!st.needs_scroll_frame(), "partial pull_next must decay to 0.0 so idle CPU stays 0.0%");
}

#[test]
fn novel_error_normalizes_empty_and_supports_open_in_browser() {
    let db = MangaDb::open_in_memory().unwrap();
    let (mut st, manga, chapters) = setup_state(&db);
    let online_manga = MangaItem {
        source_id: 9999,
        url: "/series/please-leave-me-alone/".into(),
        title: "Please Leave Me Alone".into(),
        kind: MediaKind::Novel.as_i32(),
        ..manga.clone()
    };
    st.sources.push(SourceInfo {
        id: online_manga.source_id,
        name: "KDT Novels".into(),
        lang: "en".into(),
        pkg_name: "lnreader.kdtnovels".into(),
        base_url: "https://kdtnovels.net/".into(),
        ..Default::default()
    });
    st.open_reader(online_manga.clone(), chapters, 1);

    // Empty error normalizes to readable fallback.
    st.on_novel_chapter_loaded(online_manga.source_id, "ch1".into(), None, Some("   ".into()));
    assert_eq!(
        st.novel_reader.as_ref().unwrap().error.as_deref(),
        Some("Couldn't load chapter")
    );

    // Non-empty error sentence is preserved verbatim.
    let msg = "KDT Novels gives chapter text only to its own page in a browser.";
    st.on_novel_chapter_loaded(online_manga.source_id, "ch1".into(), None, Some(msg.into()));
    assert_eq!(st.novel_reader.as_ref().unwrap().error.as_deref(), Some(msg));

    // Online chapter exposes Open in browser button and tapping emits OpenWebView with full URL.
    let open_btn = st.novel_error_open_browser_rect().expect("online chapter shows Open in browser");
    st.take_cmds();
    st.handle_novel_tap(
        open_btn.x + open_btn.w * 0.5,
        open_btn.y + open_btn.h * 0.5,
        1000,
        &db,
    );
    let web_urls: Vec<String> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::OpenWebView { url, .. } => Some(url),
            _ => None,
        })
        .collect();
    assert_eq!(web_urls, vec!["https://kdtnovels.net/ch1"]);

    // Local novel chapter hides Open in browser button.
    let local_manga = MangaItem {
        source_id: crate::model::LOCAL_NOVEL_SOURCE_ID,
        url: "local.epub".into(),
        title: "Local Book".into(),
        kind: 2,
        ..manga
    };
    let local_chs = vec![ChapterItem {
        id: 10,
        manga_id: 2,
        url: "epub://local.epub/0".into(),
        name: "Ch 1".into(),
        chapter_number: 1.0,
        ..Default::default()
    }];
    st.open_reader(local_manga, local_chs, 0);
    assert!(st.novel_error_open_browser_rect().is_none());
}

#[test]
fn empty_novel_document_shows_error_instead_of_blank_screen() {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2160.0;
    let manga = MangaItem {
        id: 5,
        source_id: 987_654,
        url: "/novel/empty".into(),
        title: "Skythewood Test".into(),
        kind: MediaKind::Novel.as_i32(),
        ..Default::default()
    };
    let chapters = vec![ChapterItem {
        id: 50,
        manga_id: 5,
        url: "/ch/missing".into(),
        name: "Vol 3 Prologue".into(),
        chapter_number: 1.0,
        ..Default::default()
    }];
    st.open_reader(manga.clone(), chapters, 0);
    st.on_novel_chapter_loaded(
        manga.source_id,
        "/ch/missing".into(),
        Some(NovelDocument { blocks: Vec::new() }),
        None,
    );
    let nr = st.novel_reader.as_ref().unwrap();
    assert!(nr.doc.is_none(), "empty document must never be rendered as blank page");
    assert_eq!(nr.error.as_deref(), Some("This chapter has no readable content."));
}
