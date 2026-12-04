//! The list pages on a computer in Modern, which use the phone's glass layouts in the 720 dp
//! column beside the side panel: one layout per page, with the column's rectangle as the only
//! difference, so what is drawn and what is tapped share rects. Sizes in dp at density 1.

use super::*;
use glass_parts as gp;

const NOW: i64 = 1_700_000_000_000;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// A tap at the middle of `r`, which is in page coordinates: the window's x is the page's
/// plus the frame's shift.
fn tap_page(st: &mut AppState, db: &MangaDb, r: Rect) {
    let fx = st.frame_shift();
    tap(st, db, fx + r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A computer's window `w` by `h` dp in Modern on `screen`, with a few updates.
fn desk(w: f32, h: f32, screen: Screen) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.height = h;
    st.clock_ms = NOW as u64;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let mut entries = Vec::new();
    for (i, (title, nums)) in [("Frieren", vec![107]), ("Dandadan", vec![171]), ("Clover", vec![7, 6, 5])].into_iter().enumerate() {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = nums.iter().map(|n| ChapterItem { url: format!("/{title}/{n}"), name: format!("Chapter {n}"), chapter_number: *n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        for c in db.list_chapters(m.id).unwrap() {
            entries.push(UpdateEntry {
                manga_id: m.id,
                source_id: 5,
                manga_url: m.url.clone(),
                manga_title: m.title.clone(),
                chapter_id: c.id,
                chapter_url: c.url.clone(),
                chapter_name: c.name.clone(),
                date_fetch_ms: NOW - 60_000 - i as i64,
                ..Default::default()
            });
        }
    }
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.updates = entries;
    st.updates_checked_ms = NOW - 3 * 60_000;
    st.screen = screen;
    st.set_window_width(w);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

#[test]
fn updates_on_a_computer_is_the_glass_page_in_the_720_column() {
    for w in [1280.0f32, 1920.0] {
        let (_db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Updates));
        assert!(st.glass_page(), "a Modern computer's Updates is a glass page");
        assert_eq!(st.width, 752.0, "the 720 column and its two 16 dp margins, at {w}");
        let layout = st.updates_layout(0.0);
        assert!(matches!(layout[0].2, UpdatesRow::Note), "the 'Checked ... ago' note comes first");
        assert!(st.updates_note().starts_with("Checked 3 minutes ago"), "{}", st.updates_note());
        assert!(!st.updates_note().contains("pull down"), "a computer has no pull to refresh");
        // Rows are the glass rows: the grid's 44 end box, inside the column.
        let UpdatesRow::Item(first) = layout.iter().find(|(_, _, r)| matches!(r, UpdatesRow::Item(_))).unwrap().2 else { unreachable!() };
        let parts = st.updates_row_parts(first).expect("glass row parts");
        assert_eq!(parts.end.w, 44.0, "the end box");
        assert_eq!(parts.row.h, 82.0);
        assert!(parts.row.x >= 16.0 && parts.row.x + parts.row.w <= st.width, "the row stays in the column");
        // The capsule: search, mark all read, refresh.
        let h = st.header_rects();
        assert_eq!(h.n_boxes, 3, "search, mark all read, refresh");
        assert!(st.header_rects().trailing.is_some());
    }
}

#[test]
fn updates_taps_land_on_the_rects_that_are_drawn_at_1280_and_1920() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Updates));
        let h = st.header_rects();
        // Refresh is the third button of the capsule.
        tap_page(&mut st, &db, h.boxes[2]);
        assert!(st.lib_sync.is_some() || !st.cmds.is_empty(), "refresh did something at {w}");
        // Search is the first.
        tap_page(&mut st, &db, h.boxes[0]);
        assert!(st.search_active, "search opened at {w}");
        st.dismiss_inline_search(&db);
        // A row's end arrow asks to save its chapter; the cover opens the title.
        let UpdatesRow::Item(first) = st.updates_layout(0.0).into_iter().find(|(_, _, r)| matches!(r, UpdatesRow::Item(_))).unwrap().2 else { unreachable!() };
        let parts = st.updates_row_parts(first).unwrap();
        st.cmds.clear();
        tap_page(&mut st, &db, parts.end);
        assert!(!st.cmds.is_empty(), "the end arrow acts at {w}");
        st.cmds.clear();
        tap_page(&mut st, &db, parts.thumb);
        assert!(matches!(st.screen, Screen::MangaDetail), "the cover opens its title at {w}");
    }
}

/// The same computer window on History, with three chapters of one series read now, 2 hours
/// ago and yesterday.
fn desk_history(w: f32) -> (MangaDb, AppState) {
    let (db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Updates));
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/h".into(), title: "Clover".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=3).rev().map(|n| ChapterItem { url: format!("/hc{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    let list = db.list_chapters(m.id).unwrap();
    let id = |name: &str| list.iter().find(|c| c.name == name).unwrap().id;
    db.update_chapter_progress(id("Chapter 3"), m.id, 4, 20, false, NOW - 60_000, true).unwrap();
    db.update_chapter_progress(id("Chapter 2"), m.id, 19, 20, true, NOW - 2 * 3_600_000, true).unwrap();
    db.update_chapter_progress(id("Chapter 1"), m.id, 19, 20, true, NOW - 86_400_000, true).unwrap();
    st.history = db.list_history(120, 0).unwrap();
    st.screen = Screen::Main(MainTab::History);
    st.fit_frame();
    (db, st)
}

#[test]
fn history_on_a_computer_is_the_glass_page_and_its_taps_use_the_drawn_rects() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk_history(w);
        assert!(st.glass_page(), "History on a Modern computer is a glass page");
        let h = st.header_rects();
        assert_eq!(h.n_boxes, 2, "search and the bin, in one capsule: no X per row, no Clear pill");
        let first = st.history_layout().into_iter().find_map(|(_, _, r)| if let HistoryRow::Item(i) = r { Some(i) } else { None }).unwrap();
        let p = st.history_row_parts(first).expect("glass row parts");
        assert_eq!((p.end.w, p.row.h), (44.0, 82.0));
        assert!(p.row.x >= 16.0 && p.row.x + p.row.w <= st.width + 0.01, "inside the column at {w}");
        // The bin asks before it clears; the end box takes the row out with an Undo.
        tap_page(&mut st, &db, h.boxes[1]);
        assert!(st.history_dialog.is_some(), "the bin asks first at {w}");
        st.history_dialog = None;
        tap_page(&mut st, &db, p.end);
        assert_eq!(st.history.len(), 2, "the end box removed that row at {w}");
        assert_eq!(st.toast_action(), Some(ToastAction::UndoHistory));
    }
}

fn src(id: i64, name: &str, lang: &str, host: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: lang.into(), base_url: format!("https://{host}"), ..Default::default() }
}

/// The same window on Browse: three sources, two of them with an extension in the repository.
fn desk_browse(w: f32) -> (MangaDb, AppState) {
    let (db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Browse));
    st.sources = vec![src(1, "MangaDex", "en", "mangadex.org"), src(2, "Comick", "all", "comick.io"), src(3, "Asura Scans", "en", "asuracomic.net")];
    st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    let e = |n: &str, inst: i64, code: i64| RepoExtension { name: n.into(), pkg: format!("pkg.{n}"), lang: "en".into(), code, version: format!("1.4.{code}"), installed_code: inst, ..Default::default() };
    st.repo_extensions = vec![e("MangaDex", 5, 9), e("Asura", 3, 3)];
    st.browse_subtab = BrowseSubTab::Sources;
    st.fit_frame();
    (db, st)
}

#[test]
fn browse_on_a_computer_is_the_glass_page_with_pins_and_taps_on_the_drawn_rects() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk_browse(w);
        assert!(st.glass_page(), "Browse on a Modern computer is a glass page");
        let h = st.header_rects();
        assert_eq!(h.n_boxes, 2, "search and Extensions");
        // Rows stand on the row grid in the column: the pin is the 44 end box.
        let rows = st.source_rows();
        let site = rows.iter().position(|(_, _, r)| matches!(r, SourceRow::Site(_))).unwrap();
        let rh = rows[site].1;
        assert!(rh >= 64.0, "a source row's height");
        assert_eq!(st.source_buttons(site).iter().filter(|(_, b)| matches!(b, SourceButton::Pin)).count(), 1, "a pin on the row");
        // The Extensions button opens the page and Back returns.
        tap_page(&mut st, &db, h.boxes[1]);
        assert_eq!(st.browse_subtab, BrowseSubTab::Extensions, "at {w}");
        st.handle_back(&db);
        assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
        tap_page(&mut st, &db, h.boxes[0]);
        assert_eq!(st.screen, Screen::GlobalSearch);
    }
}
