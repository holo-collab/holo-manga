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

/// A source's page on a computer: Popular, with covers.
fn desk_source(w: f32) -> (MangaDb, AppState) {
    let (db, mut st) = desk_browse(w);
    st.sources[0].supports_latest = true;
    let s0 = st.sources[0].clone();
    st.open_source_with_feed(s0, BrowseFeed::Popular);
    st.browse_items = (0..30).map(|i| MangaItem { source_id: 1, url: format!("/s{i}"), title: format!("Title {i}"), ..Default::default() }).collect();
    st.browse_loading = false;
    st.fit_frame();
    (db, st)
}

#[test]
fn a_source_on_a_computer_has_the_glass_header_and_bar_and_keeps_its_cover_grid() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk_source(w);
        assert!(st.glass_page(), "a source on a Modern computer is a glass page");
        let h = st.header_rects();
        assert_eq!(h.n_boxes, 3, "search, filter, the site: one capsule");
        // The Popular | Latest control sits on the page's 16 dp margin, as everything does.
        let (pop, lat, _) = st.browse_bar_parts();
        assert_eq!(pop.x, st.content_left() + 16.0, "on the margin at {w}");
        assert!(lat.x > pop.x && lat.x + lat.w - pop.x <= 360.0 + 0.01, "a short control, not the page's width, at {w}");
        // The cover grid keeps its 140 to 160 dp covers.
        let g = st.grid_metrics(true);
        assert!(g.card_w >= 140.0 && g.card_w <= 160.0, "cover {} at {w}", g.card_w);
        // The control switches the feed on the rects it is drawn on.
        tap_page(&mut st, &db, lat);
        assert_eq!(st.browse_feed, BrowseFeed::Latest, "at {w}");
    }
}

#[test]
fn no_page_on_a_computer_borrows_the_phones_bottom_bar() {
    let (_db, mut st) = desk_source(1280.0);
    for screen in [Screen::SourceBrowse, Screen::GlobalSearch, Screen::PrivateLibrary, Screen::Downloads, Screen::Settings] {
        st.screen = screen.clone();
        st.fit_frame();
        assert!(!st.floating_bar() && !st.subpage_bar(), "{screen:?} has the side panel, not the bar");
        assert_eq!(st.page_bottom(), st.height - st.bot_ins, "{screen:?}: rows run to the window's bottom");
    }
}

fn desk_search(w: f32) -> (MangaDb, AppState) {
    let (db, mut st) = desk_browse(w);
    st.screen = Screen::GlobalSearch;
    st.global_query = "frieren".into();
    let items = |n: usize| (0..n).map(|i| MangaItem { source_id: 1, url: format!("/q{i}"), title: format!("Result {i}"), ..Default::default() }).collect::<Vec<_>>();
    st.global_results = vec![
        SearchGroup { source_id: 1, name: "MangaDex".into(), loading: false, items: items(8), error: None },
        SearchGroup { source_id: 3, name: "Asura Scans".into(), loading: false, items: items(3), error: None },
    ];
    st.fit_frame();
    (db, st)
}

#[test]
fn search_on_a_computer_is_the_glass_page_with_a_field_in_the_header_and_140_to_160_covers() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk_search(w);
        assert!(st.glass_page());
        let f = st.search_field_rect().expect("the field is in the header");
        assert!(f.x >= st.content_left() && f.x + f.w <= st.content_left() + st.content_width(), "inside the page at {w}");
        let card = st.search_card_w();
        assert!((140.0..=160.0).contains(&card), "cover {card} at {w}");
        assert_eq!(st.search_cover_h(), card * 1.5);
        // A tap on a cover in the first row opens that title on the drawn rect.
        let rows = st.search_page_layout(false);
        let (ry, _, _) = rows.iter().cloned().find(|(_, _, r)| matches!(r, SearchRow::Carousel(0))).unwrap();
        let top = st.header_bottom() - st.scroll_y + ry;
        let x = st.search_card_x(1) + st.content_left() + card * 0.5;
        let fx = st.frame_shift();
        tap(&mut st, &db, fx + x, top + 20.0);
        assert!(!st.cmds.is_empty() || st.screen != Screen::GlobalSearch, "a cover took the tap at {w}");
    }
}

#[test]
fn downloads_on_a_computer_is_one_layout_in_the_column_and_taps_use_its_rects() {
    for w in [1280.0f32, 1920.0] {
        let (db, mut st) = desk(w, 800.0, Screen::Downloads);
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/d".into(), title: "Clover".into(), in_library: true, ..Default::default() }).unwrap();
        let ch = |n: i64, state: DlState| DownloadJob {
            manga: m.clone(),
            chapter: ChapterItem { id: n, url: format!("/d{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() },
            state,
        };
        st.download_jobs = vec![ch(1, DlState::Running), ch(2, DlState::Failed("Out of space".into()))];
        st.fit_frame();
        let rows = st.downloads_layout();
        assert!(matches!(rows[0].2, DlRow::Note), "the note line comes first at {w}");
        let p = st.download_job_parts(0).expect("a glass row");
        assert_eq!(p.end.w, 44.0);
        assert!(p.row.x >= 16.0 && p.row.x + p.row.w <= st.width + 0.01, "inside the column at {w}");
        let (r, b) = st.download_job_buttons(1).into_iter().next().unwrap();
        assert_eq!(b, DlButton::Retry);
        assert_eq!(r, st.download_job_parts(1).unwrap().end, "the button is the row's end box");
        st.cmds.clear();
        tap_page(&mut st, &db, r);
        assert!(!st.cmds.is_empty() || matches!(st.download_jobs[1].state, DlState::Running), "retry acted at {w}");
    }
}
