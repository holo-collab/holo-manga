//! The glass pages of the tabs drawn by the real screen code on a 390 dp wide page at 2x (780
//! by 1688, the size of the mockup boards), with covers painted like the boards' ones:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu pages_screen`. With
//! `PAGES_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`) for a
//! side-by-side look against its board.

use manga_core::db::MangaDb;
use manga_core::model::{ExtensionRepo, HistoryEntry, Look, RepoExtension, SourceInfo, ThemeMode, UpdateEntry};
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;
const DAY: i64 = 86_400_000;
/// A fixed "now": 13:00 UTC on a day well after 1970.
const NOW: i64 = 20_000 * DAY + 13 * 3_600_000;

const NAMES: [&str; 21] = [
    "Kaiju No. 8", "Blue Lock", "Spy x Family", "Sakamoto Days", "Frieren: Beyond Journey's End", "Dandadan", "Oshi no Ko", "Haikyu!!", "Witch Hat Atelier", "Chainsaw Man", "One Piece",
    "Blue Period", "Mashle: Magic and Muscles", "Vinland Saga", "Mob Psycho 100", "Dorohedoro", "Monster", "Pluto", "Hirayasumi", "Look Back", "Dungeon Meshi",
];
/// The boards' cover colours: base, lower band, upper block.
const COLS: [(u32, u32, u32); 6] =
    [(0x2F5F6F, 0x24495A, 0x6FA8B8), (0x7A5A4A, 0x5E4538, 0xC9A48C), (0x4A5A8A, 0x3A476E, 0x9AA8D8), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872)];

fn cover_pixels(i: usize) -> Vec<u8> {
    let (w, h) = (256usize, 256usize);
    let (base, band, block) = COLS[i % COLS.len()];
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
            let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    px
}

/// A tile like the boards' source tiles: the first letter on the band colour.
pub(crate) fn browse_state(dark: bool, look: Look, ext: bool) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    let src = |id: i64, n: &str, lang: &str, host: &str| SourceInfo { id, name: n.into(), lang: lang.into(), base_url: format!("https://{host}"), ..Default::default() };
    st.sources = vec![src(1, "MangaDex", "en", "mangadex.org"), src(2, "Weeb Central", "en", "weebcentral.com"), src(3, "Asura Scans", "en", "asuracomic.net"), src(4, "Comick", "all", "comick.io"), src(5, "Bato.to", "all", "bato.to"), src(6, "MangaPark", "en", "mangapark.net")];
    st.settings.pinned_sources = vec![1, 2];
    st.repos = vec![ExtensionRepo { url: "https://r.example/index.min.json".into(), ..Default::default() }];
    let e = |n: &str, lang: &str, inst: i64, code: i64| RepoExtension { name: n.into(), pkg: format!("p.{n}"), lang: lang.into(), code, version: format!("1.4.{code}"), installed_code: inst, repo_base_url: "https://r.example".into(), ..Default::default() };
    st.repo_extensions = vec![e("MangaDex", "en", 200, 212), e("Weeb Central", "en", 8, 9), e("Asura Scans", "en", 30, 40), e("Comick", "all", 88, 88), e("Bato.to", "all", 0, 31), e("MangaPark", "en", 0, 19)];
    st.ext_lang_filter = "ALL".into();
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = if ext { manga_core::ui::BrowseSubTab::Extensions } else { manga_core::ui::BrowseSubTab::Sources };
    (db, st)
}

pub(crate) fn items(from: usize, n: usize) -> Vec<manga_core::model::MangaItem> {
    (from..from + n).map(|i| manga_core::model::MangaItem { source_id: 1, url: format!("/t{i}"), title: NAMES[i % NAMES.len()].into(), ..Default::default() }).collect()
}

pub(crate) fn paint_items(gl: &Gl, r: &mut Renderer, list: &[manga_core::model::MangaItem], from: usize) {
    for (k, it) in list.iter().enumerate() {
        r.icon(gl, &it.cover_key(), &cover_pixels(from + k), 256, 256);
    }
}

fn tile_pixels(i: usize, letter: char) -> Vec<u8> {
    let (_, band, _) = COLS[i % COLS.len()];
    let mut px = vec![0u8; 64 * 64 * 4];
    for p in px.chunks_mut(4) {
        p.copy_from_slice(&[(band >> 16) as u8, (band >> 8) as u8, band as u8, 255]);
    }
    let _ = letter;
    px
}

pub(crate) fn base(dark: bool, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("PAGES_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

pub(crate) fn paint(gl: &Gl, r: &mut Renderer, st: &AppState) {
    for u in &st.updates {
        let i = NAMES.iter().position(|n| *n == u.manga_title).unwrap_or(0);
        r.icon(gl, &format!("cov:{}:{}", u.source_id, u.manga_url), &cover_pixels(i), 256, 256);
    }
    for h in &st.history {
        let i = NAMES.iter().position(|n| *n == h.manga_title).unwrap_or(0);
        r.icon(gl, &format!("cov:{}:{}", h.source_id, h.manga_url), &cover_pixels(i), 256, 256);
    }
}

pub(crate) fn updates_state(dark: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    let row = |name: &str, ch: &str, ago_h: i64, read: bool, downloaded: bool| UpdateEntry {
        manga_id: NAMES.iter().position(|n| *n == name).unwrap() as i64 + 1,
        source_id: 5,
        manga_url: format!("/m/{}", NAMES.iter().position(|n| *n == name).unwrap()),
        manga_title: name.into(),
        chapter_id: 100 + NAMES.iter().position(|n| *n == name).unwrap() as i64,
        chapter_name: ch.into(),
        date_fetch_ms: NOW - ago_h * 3_600_000,
        read,
        downloaded,
        ..Default::default()
    };
    st.updates = vec![
        row("Frieren: Beyond Journey's End", "Chapter 107", 1, false, false),
        row("Dandadan", "Chapter 171", 2, false, false),
        row("Kaiju No. 8", "Chapter 112", 3, false, true),
        row("Chainsaw Man", "Chapter 190", 4, false, false),
        row("Spy x Family", "Mission 118", 26, true, false),
        row("Haikyu!!", "Chapter 402", 27, false, false),
    ];
    st.updates_checked_ms = NOW - 2 * 3_600_000;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Updates);
    (db, st)
}

pub(crate) fn history_state(dark: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    let day0 = (NOW / DAY) * DAY;
    let e = |name: &str, ch: &str, page: i32, days_ago: i64, h: i64, m: i64| HistoryEntry {
        manga_id: NAMES.iter().position(|n| *n == name).unwrap() as i64 + 1,
        source_id: 5,
        manga_url: format!("/m/{}", NAMES.iter().position(|n| *n == name).unwrap()),
        manga_title: name.into(),
        chapter_id: 200 + NAMES.iter().position(|n| *n == name).unwrap() as i64,
        chapter_name: ch.into(),
        last_page_read: page,
        last_read_ms: day0 - days_ago * DAY + h * 3_600_000 + m * 60_000,
        ..Default::default()
    };
    st.history = vec![
        e("Frieren: Beyond Journey's End", "Chapter 106", 2, 0, 11, 48),
        e("Blue Lock", "Chapter 290", 11, 0, 10, 25),
        e("Spy x Family", "Mission 117", 19, 1, 17, 39),
        e("Oshi no Ko", "Chapter 160", 0, 1, 16, 22),
        e("Witch Hat Atelier", "Chapter 78", 29, 1, 9, 5),
        e("One Piece", "Chapter 1132", 6, 3, 8, 0),
    ];
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::History);
    (db, st)
}

#[test]
fn the_glass_pages_in_each_of_the_boards_states() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        let (_db, mut u) = updates_state(dark, Look::Modern);
        paint(&gl, &mut r, &u);
        let px = shot(&gl, &mut r, &mut pages, &mut u);
        assert!(px.iter().any(|&b| b != 0));
        save(&format!("updates-{suffix}"), &px);
        u.lib_sync = Some(manga_core::ui::LibrarySync { total: 386, done: 120, ..Default::default() });
        save(&format!("updates-checking-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut u));

        let (db, mut h) = history_state(dark, Look::Modern);
        paint(&gl, &mut r, &h);
        save(&format!("history-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut h));
        // The trash asks first.
        // The database is empty here, so the question is opened as the trash tap would.
        h.history_dialog = Some(manga_core::ui::HistoryDialog {
            count: 6,
            title: "Clear manga history?".into(),
            text: "This removes 6 entries.".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
        save(&format!("confirm-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut h));
        h.handle_back(&db);
        // A removed row: the pill with Undo. (The rows are state only; the database is empty.)
        h.toast_with("Removed from history", manga_core::ui::ToastAction::UndoHistory);
        h.history.remove(3);
        h.history.remove(3);
        h.history.remove(3);
        h.history.remove(1);
        save(&format!("message-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut h));
    }
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        let (_db, mut b) = browse_state(dark, Look::Modern, false);
        save(&format!("browse-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut b));
        let (_db, mut e) = browse_state(dark, Look::Modern, true);
        save(&format!("extensions-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut e));
    }
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        let (_db, mut src) = browse_state(dark, Look::Modern, false);
        src.sources[0].supports_latest = true;
        let s0 = src.sources[0].clone();
        src.open_source_with_feed(s0, manga_core::ui::BrowseFeed::Popular);
        src.browse_items = items(0, 12);
        src.browse_loading = false;
        paint_items(&gl, &mut r, &src.browse_items.clone(), 0);
        save(&format!("source-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut src));
        let (_db, mut se) = browse_state(dark, Look::Modern, false);
        se.screen = Screen::GlobalSearch;
        se.global_query = "frieren".into();
        let g1 = items(4, 5);
        let g2 = items(8, 2);
        paint_items(&gl, &mut r, &g1, 4);
        paint_items(&gl, &mut r, &g2, 8);
        se.global_results = vec![
            manga_core::ui::SearchGroup { source_id: 1, name: "MangaDex".into(), loading: false, items: g1, error: None },
            manga_core::ui::SearchGroup { source_id: 2, name: "Weeb Central".into(), loading: false, items: g2, error: None },
        ];
        save(&format!("search-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut se));
        let (_db, mut pv) = browse_state(dark, Look::Modern, false);
        pv.screen = Screen::PrivateLibrary;
        pv.private_unlocked = true;
        pv.private_library = items(16, 9);
        // Two categories in use, as the board's Reading and Finished chips.
        pv.categories = vec![manga_core::model::Category { id: 11, name: "Reading".into(), sort_order: 1 }, manga_core::model::Category { id: 12, name: "Finished".into(), sort_order: 2 }];
        for (i, m) in pv.private_library.iter_mut().enumerate() {
            m.category_id = if i % 3 == 0 { 12 } else { 11 };
        }
        paint_items(&gl, &mut r, &pv.private_library.clone(), 16);
        save(&format!("private-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut pv));
    }
    let (_db, mut bc) = browse_state(true, Look::Classic, false);
    save("browse-classic", &shot(&gl, &mut r, &mut pages, &mut bc));
    let (_db, mut ec) = browse_state(true, Look::Classic, true);
    save("extensions-classic", &shot(&gl, &mut r, &mut pages, &mut ec));
    // Classic: Updates with the pill and no refresh button, History's dialog.
    let (_db, mut c) = updates_state(true, Look::Classic);
    paint(&gl, &mut r, &c);
    save("updates-classic", &shot(&gl, &mut r, &mut pages, &mut c));
    c.lib_sync = Some(manga_core::ui::LibrarySync { total: 386, done: 120, ..Default::default() });
    save("updates-checking-classic", &shot(&gl, &mut r, &mut pages, &mut c));
    let (db, mut ch) = history_state(true, Look::Classic);
    paint(&gl, &mut r, &ch);
    save("history-classic", &shot(&gl, &mut r, &mut pages, &mut ch));
    let _ = tile_pixels(0, 'M');
    let _ = db;
}

/// The top of each tab page scrolls away: the big title, the control and the note go up with
/// the rows, the small title takes over, and the header washes. (`PAGES_SHOTS=prefix` saves
/// `updates-scrolled-*`, `updates-moving-*`, `private-scrolled-*` and `browse-ext-scrolled-*`.)
#[test]
fn the_tab_pages_scroll_their_top_away() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        // Updates with enough rows to scroll, at the top, moving and scrolled.
        let (_db, mut u) = updates_state(dark, Look::Modern);
        let first = u.updates.clone();
        for k in 1..4 {
            for e in &first {
                let mut e = e.clone();
                e.chapter_id += 1000 * k;
                e.date_fetch_ms -= k * DAY;
                u.updates.push(e);
            }
        }
        paint(&gl, &mut r, &u);
        let top = shot(&gl, &mut r, &mut pages, &mut u);
        u.scroll_y = 14.0 * D;
        let moving = shot(&gl, &mut r, &mut pages, &mut u);
        u.scroll_y = 120.0 * D;
        let scrolled = shot(&gl, &mut r, &mut pages, &mut u);
        assert!(u.max_scroll > 120.0 * D, "the page has enough rows to scroll");
        assert_eq!(u.scroll_y, 120.0 * D, "the page was left where it was put");
        assert!(top != moving && moving != scrolled, "each state is a different picture");
        save(&format!("updates-moving-{suffix}"), &moving);
        save(&format!("updates-scrolled-{suffix}"), &scrolled);
    }
    let (_db, mut pv) = browse_state(true, Look::Modern, false);
    pv.screen = Screen::PrivateLibrary;
    pv.private_unlocked = true;
    pv.private_library = items(0, 21);
    pv.categories = vec![manga_core::model::Category { id: 11, name: "Reading".into(), sort_order: 1 }];
    for (i, m) in pv.private_library.iter_mut().enumerate() {
        m.category_id = if i % 3 == 0 { 11 } else { 0 };
    }
    paint_items(&gl, &mut r, &pv.private_library.clone(), 0);
    let top = shot(&gl, &mut r, &mut pages, &mut pv);
    pv.scroll_y = 150.0 * D;
    let scrolled = shot(&gl, &mut r, &mut pages, &mut pv);
    // The page is a short list of rows that fits: a place forced past its end is put back at the top.
    assert_eq!(pv.max_scroll, 0.0, "the private library's page fits the screen");
    assert_eq!(top, scrolled);
    save("private-scrolled-dark", &scrolled);
    let (_db, mut e) = browse_state(true, Look::Modern, true);
    // The page lost its Manga | Anime row when it gained a Back button, and six extensions
    // then just fit the screen: a longer list is what has to scroll.
    for n in 0..8 {
        let x = RepoExtension { name: format!("Extra {n}"), pkg: format!("p.extra{n}"), lang: "en".into(), code: 5, version: "1.4.5".into(), installed_code: 0, repo_base_url: "https://r.example".into(), ..Default::default() };
        e.repo_extensions.push(x);
    }
    let before = shot(&gl, &mut r, &mut pages, &mut e);
    e.scroll_y = 60.0 * D;
    let after = shot(&gl, &mut r, &mut pages, &mut e);
    assert!(before != after);
    save("browse-ext-scrolled-dark", &after);
}

