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
fn updates_on_a_computer_is_the_glass_page_beside_the_panel() {
    for w in [1280.0f32, 1920.0] {
        let (_db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Updates));
        assert!(st.glass_page(), "a Modern computer's Updates is a glass page");
        assert_eq!(st.width, w - 280.0, "the whole room beside the panel (no cap in the Modern look) at {w}");
        let layout = st.updates_layout(0.0);
        assert!(matches!(layout[0].2, UpdatesRow::Note), "the 'Checked ... ago' note comes first");
        assert!(st.updates_note().starts_with("Checked 3 minutes ago"), "{}", st.updates_note());
        assert!(!st.updates_note().contains("pull down"), "no instruction in the note");
        // Rows are the glass rows: the grid's 44 end box, inside the column.
        let UpdatesRow::Item(first) = layout.iter().find(|(_, _, r)| matches!(r, UpdatesRow::Item(_))).unwrap().2 else { unreachable!() };
        let parts = st.updates_row_parts(first).expect("glass row parts");
        assert_eq!(parts.end.w, 44.0, "the end box");
        assert_eq!(parts.row.h, 72.0);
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

#[test]
fn desktop_grouped_updates_card_is_compact_without_duplicate_end_icon() {
    for w in [900.0f32, 1280.0, 1920.0] {
        let (db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Updates));
        let grouped_i = st.updates.iter().position(|u| u.manga_title == "Clover").expect("Clover group");
        let parts = st.updates_row_parts(grouped_i).expect("grouped card parts");
        assert_eq!(parts.row.h, 72.0, "compact desktop grouped card height at {w}");
        assert!(parts.end.w > 0.0, "end download glyph present on grouped desktop cards at {w}");
        assert!(parts.text_x >= parts.thumb.x + parts.thumb.w, "text clears cover at {w}");
        assert!(parts.thumb.y + parts.thumb.h <= parts.row.y + parts.row.h, "cover fits inside card at {w}");
        assert!(st.updates_buttons(grouped_i).is_empty(), "no inline Read/Download all buttons at {w}");

        st.cmds.clear();
        tap_page(&mut st, &db, parts.end);
        let dl_cmds = st.cmds.iter().filter(|c| matches!(c, AppCmd::DownloadChapter { .. })).count();
        assert_eq!(dl_cmds, 3, "download arrow downloads all 3 chapters at {w}");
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
        assert_eq!((p.end.w, p.row.h), (44.0, 98.0));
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
        assert_eq!(h.n_boxes, 3, "search, Languages, and Extensions");
        // Rows stand on the row grid in the column: the pin is the 44 end box.
        let rows = st.source_rows();
        let site = rows.iter().position(|(_, _, r)| matches!(r, SourceRow::Site(_))).unwrap();
        let rh = rows[site].1;
        assert!(rh >= 64.0, "a source row's height");
        assert_eq!(st.source_buttons(site).iter().filter(|(_, b)| matches!(b, SourceButton::Pin)).count(), 1, "a pin on the row");
        // The Languages button opens the language picker directly.
        tap_page(&mut st, &db, h.boxes[1]);
        assert_eq!(st.screen, Screen::Languages, "at {w}");
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::Main(MainTab::Browse));
        // The Extensions button opens the page and Back returns.
        tap_page(&mut st, &db, h.boxes[2]);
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
        assert_eq!(h.n_boxes, 2, "search and the site: one capsule");
        // The feed and Filter track fills the page between its side margins.
        let (pop, lat, filter) = st.browse_bar_parts();
        assert_eq!(pop.x, st.content_left() + 16.0, "on the margin at {w}");
        assert!((filter.x + filter.w - (st.content_left() + st.content_width() - 16.0)).abs() < 0.01, "full width at {w}");
        // The cover grid grows with the window: 150 to 235 dp covers at these sizes.
        let g = st.grid_metrics(true);
        assert!(g.card_w >= 150.0 && g.card_w <= 235.0, "cover {} at {w}", g.card_w);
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
        assert!((150.0..=235.0).contains(&card), "cover {card} at {w}");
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

// ---- a computer's window narrower than 900 dp: the phone's glass pages ----

#[test]
fn a_narrow_modern_window_uses_the_phones_glass_pages_and_floating_bar() {
    for w in [800.0f32, 600.0] {
        for screen in [
            Screen::Main(MainTab::Updates),
            Screen::Main(MainTab::History),
            Screen::Main(MainTab::Browse),
            Screen::Main(MainTab::Library),
            Screen::Main(MainTab::More),
            Screen::SourceBrowse,
            Screen::GlobalSearch,
            Screen::PrivateLibrary,
            Screen::Downloads,
            Screen::Settings,
        ] {
            let (_db, mut st) = desk(w, 800.0, screen.clone());
            st.fit_frame();
            assert_eq!(st.side_frame(), 0.0, "no side panel at {w}");
            assert!(st.glass_page(), "{screen:?} at {w} is a glass page");
            assert!(!st.use_nav_rail(), "{screen:?} at {w}: the phone's bar, not the rail");
            assert_eq!(st.content_left(), 0.0);
            assert_eq!(st.content_width(), w);
            assert!(st.floating_bar(), "{screen:?} at {w} has the floating bar");
        }
        let (_db, mut st) = desk(w, 800.0, Screen::Main(MainTab::Library));
        assert!(st.library_flow(), "the Library flows under a one-row header at {w}");
        assert!(st.media_switch_below(), "the Manga | Anime switch sits under the title at {w}");
        st.settings.look = Look::Classic;
        st.fit_frame();
        assert!(st.glass_page(), "Classic has the same glass pages at {w}");
        // The reader keeps the whole window and no glass page.
        st.settings.look = Look::Modern;
        st.screen = Screen::Reader;
        assert!(!st.glass_page());
    }
    // At 900 dp the side panel is back.
    let (_db, st) = desk(900.0, 800.0, Screen::Main(MainTab::Updates));
    assert!(st.side_frame() > 0.0 && st.glass_page() && !st.floating_bar());
}

#[test]
fn a_narrow_window_taps_land_on_the_rects_that_are_drawn() {
    let (db, mut st) = desk(800.0, 800.0, Screen::Main(MainTab::Updates));
    let UpdatesRow::Item(first) = st.updates_layout(0.0).into_iter().find(|(_, _, r)| matches!(r, UpdatesRow::Item(_))).unwrap().2 else { unreachable!() };
    let parts = st.updates_row_parts(first).unwrap();
    assert!(parts.row.x >= 16.0 && parts.row.x + parts.row.w <= 800.0 - 15.99, "the row fills the narrow window");
    tap_page(&mut st, &db, parts.thumb);
    assert!(matches!(st.screen, Screen::MangaDetail), "the cover opens its title");
    // The floating bar's History tab switches the page.
    st.screen = Screen::Main(MainTab::Updates);
    st.fit_frame();
    let bar = st.full_bar_rect();
    let item = gp::bar_item(bar, 2, 5, 1.0);
    tap(&mut st, &db, item.x + item.w * 0.5, item.y + item.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
}

#[test]
fn resizing_across_900_dp_keeps_the_page_the_scroll_and_the_open_menu_and_taps_use_the_new_rects() {
    let (db, mut st) = desk_history(1280.0);
    st.scroll_y = 120.0;
    st.max_scroll = 300.0;
    st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    for (w, narrow) in [(800.0f32, true), (1280.0, false), (700.0, true), (1920.0, false)] {
        st.set_window_width(w);
        assert_eq!(st.screen, Screen::Main(MainTab::History), "the page stays at {w}");
        assert!(st.history_dialog.is_some(), "the open dialog stays at {w}");
        assert_eq!(st.scroll_y, 120.0, "the scroll position stays at {w}");
        assert_eq!(st.side_frame() == 0.0, narrow);
        assert_eq!(st.floating_bar(), narrow, "bar at {w}");
        assert_eq!(st.frame_shift() == 0.0, narrow, "shift at {w}");
        // The row's rects are the new layout's: its end box is inside the page's column.
        let first = st.history_layout().into_iter().find_map(|(_, _, r)| if let HistoryRow::Item(i) = r { Some(i) } else { None }).unwrap();
        let p = st.history_row_parts(first).unwrap();
        assert!(p.row.x + p.row.w <= st.width + 0.01, "row inside the column at {w}");
        assert_eq!(st.width, if narrow { w } else { w - 280.0 }, "width at {w}");
    }
    // A scroll longer than the new page is clamped to what it measured.
    st.set_window_width(800.0);
    st.max_scroll = 40.0;
    st.set_window_width(1280.0);
    assert!(st.scroll_y <= 40.0, "clamped, not left past the end: {}", st.scroll_y);
    // And a tap after a resize hits what is drawn now: take the dialog away, then the row's end.
    st.history_dialog = None;
    st.scroll_y = 0.0;
    st.set_window_width(800.0);
    let first = st.history_layout().into_iter().find_map(|(_, _, r)| if let HistoryRow::Item(i) = r { Some(i) } else { None }).unwrap();
    let p = st.history_row_parts(first).unwrap();
    tap_page(&mut st, &db, p.end);
    assert_eq!(st.history.len(), 2, "the end box removed that row after a resize");
}

// ---- the Settings repositories page in Modern ----

fn repo(id: i64, name: &str) -> ExtensionRepo {
    ExtensionRepo { id, url: format!("https://{name}.example/index.min.json"), name: name.into() }
}

/// The repositories page on a phone (`w` None) or a computer window `w` wide.
fn repos_page(w: Option<f32>, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = match w {
        Some(w) => desk(w, 800.0, Screen::Extensions),
        None => {
            let db = MangaDb::open_in_memory().unwrap();
            let mut st = AppState::new(1.0);
            st.width = 360.0;
            st.height = 800.0;
            st.top_ins = 24.0;
            st.bot_ins = 16.0;
            st.settings.setup_done = true;
            st.settings.reader_hint_seen = true;
            st.screen = Screen::Extensions;
            (db, st)
        }
    };
    st.settings.look = look;
    db.add_repo("https://one.example/index.min.json", "one").unwrap();
    db.add_repo("https://two.example/index.min.json", "two").unwrap();
    st.repos = db.list_repos().unwrap();
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_repositories_page_uses_header_plus_and_edit_refresh_remove_buttons() {
    for w in [None, Some(1280.0f32), Some(800.0)] {
        let (db, mut st) = repos_page(w, Look::Modern);
        let fx = st.frame_shift();
        assert!(st.repo_paste_rect().is_none(), "{w:?}: inline paste field removed");
        assert_eq!(st.header_rects().n_boxes, 1, "{w:?}: header has the + button");
        let plus = st.header_rects().boxes[0];
        // Tapping header + asks for a new list address.
        st.on_touch(0, fx + plus.x + plus.w * 0.5, plus.y + plus.h * 0.5, 1000, &db);
        st.on_touch(2, fx + plus.x + plus.w * 0.5, plus.y + plus.h * 0.5, 1030, &db);
        assert!(matches!(st.cmds.last(), Some(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_REPO, .. })), "{w:?}: {:?}", st.cmds);
        st.cmds.clear();
        // Rows are stacked under the label, inside the column, and Edit/Refresh/Remove do not overlap.
        let (r0, r1) = (st.repo_card_rect(0), st.repo_card_rect(1));
        assert!(r0.y > st.header_bottom() && r1.y >= r0.y + r0.h - 0.01, "{w:?}");
        for (i, r) in [r0, r1].into_iter().enumerate() {
            let (ed, rf, rm) = (st.repo_edit_rect(i), st.repo_refresh_rect(i), st.repo_remove_rect(i));
            assert!(ed.h >= 36.0 && rf.h >= 36.0 && rm.h >= 36.0, "{w:?}: touch height");
            assert!(ed.x >= r.x && ed.x + ed.w <= rf.x && rf.x + rf.w <= rm.x && rm.x + rm.w <= r.x + r.w && ed.y >= r.y && rm.y + rm.h <= r.y + r.h, "{w:?}: buttons inside row {i}: {ed:?} {rf:?} {rm:?} {r:?}");
        }
        // Tapping Edit asks for the new URL initialized with the existing one.
        let ed = st.repo_edit_rect(0);
        st.on_touch(0, fx + ed.x + ed.w * 0.5, ed.y + ed.h * 0.5, 1500, &db);
        st.on_touch(2, fx + ed.x + ed.w * 0.5, ed.y + ed.h * 0.5, 1530, &db);
        assert!(matches!(st.cmds.last(), Some(AppCmd::ShowTextPrompt { kind: PROMPT_EDIT_REPO, initial, .. }) if initial == "https://one.example/index.min.json"), "{w:?}: {:?}", st.cmds);
        // Rejects duplicate URL gracefully, then updates when distinct.
        st.on_prompt_result(PROMPT_EDIT_REPO, "https://two.example/index.min.json".into(), &db);
        assert_eq!(st.repos[0].url, "https://one.example/index.min.json", "{w:?}: duplicate rejected");
        st.on_touch(0, fx + ed.x + ed.w * 0.5, ed.y + ed.h * 0.5, 1600, &db);
        st.on_touch(2, fx + ed.x + ed.w * 0.5, ed.y + ed.h * 0.5, 1630, &db);
        st.cmds.clear();
        st.on_prompt_result(PROMPT_EDIT_REPO, "https://edited.example/index.min.json/".into(), &db);
        assert_eq!(st.repos[0].url, "https://edited.example/index.min.json", "{w:?}: updated without trailing slash");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == "https://edited.example/index.min.json")), "{w:?}: re-fetches edited repo");
        st.cmds.clear();
        // Refresh asks the list again.
        let rf = st.repo_refresh_rect(1);
        st.on_touch(0, fx + rf.x + rf.w * 0.5, rf.y + rf.h * 0.5, 2000, &db);
        st.on_touch(2, fx + rf.x + rf.w * 0.5, rf.y + rf.h * 0.5, 2030, &db);
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url.contains("two"))), "{w:?}");
        // Remove takes two taps; the second takes that list out.
        let rm = st.repo_remove_rect(0);
        for t in [3000, 3500] {
            st.clock_ms = t;
            st.on_touch(0, fx + rm.x + rm.w * 0.5, rm.y + rm.h * 0.5, t, &db);
            st.on_touch(2, fx + rm.x + rm.w * 0.5, rm.y + rm.h * 0.5, t + 30, &db);
        }
        assert_eq!(st.repos.len(), 1, "{w:?}: removed after the second tap");
        assert!(st.repos[0].url.contains("two"));
    }
}

#[test]
fn the_repositories_page_with_no_lists_uses_header_plus_and_has_no_rows() {
    let (db, mut st) = repos_page(None, Look::Modern);
    for r in st.repos.clone() {
        db.remove_repo(r.id).unwrap();
    }
    st.repos.clear();
    assert!(st.repo_paste_rect().is_none());
    assert_eq!(st.header_rects().n_boxes, 1);
    assert_eq!(st.repo_rows_total_h(), 0.0, "no rows, just the empty card");
}

// ---- the search page lights what is clickable, with the field in use or not ----

/// The window point at the middle of a page rectangle.
fn mid(st: &AppState, r: Rect) -> (f32, f32) {
    (st.frame_shift() + r.x + r.w * 0.5, r.y + r.h * 0.5)
}

fn lit(st: &AppState, r: Rect) -> bool {
    let (x, y) = mid(st, r);
    st.hover_spot_at(x, y).is_some()
}

/// The first cover of the first source's row, as drawn.
fn first_cover(st: &AppState) -> Rect {
    let (ry, rh, _) = st.search_page_layout(false).into_iter().find(|(_, _, r)| matches!(r, SearchRow::Carousel(0))).unwrap();
    Rect::new(st.search_card_x(0), st.header_bottom() - st.scroll_y + ry, st.search_card_w(), rh)
}

fn search_page(look: Look, field_in_use: bool) -> AppState {
    let (_db, mut st) = desk_search(1280.0);
    st.settings.look = look;
    st.fit_frame();
    st.search_active = field_in_use;
    st
}

#[test]
fn on_the_modern_search_page_back_the_cross_the_chips_and_the_covers_light_with_the_field_in_use_or_not() {
    for in_use in [true, false] {
        let mut st = search_page(Look::Modern, in_use);
        // Tall enough that the (bigger) result covers leave the foot of the page empty.
        st.height = 1800.0;
        st.fit_frame();
        assert!(st.glass_page() && st.desktop);
        let back = st.back_rect().expect("Back is drawn");
        assert!(lit(&st, back), "in_use={in_use}: Back lights where it is drawn");
        let (x, y) = mid(&st, back);
        assert_eq!(st.hover_spot_at(x, y).unwrap().tip, "Back (Esc)", "in_use={in_use}: and says so");
        let cross = st.search_clear_rect().unwrap();
        assert!(lit(&st, cross), "in_use={in_use}: the cross lights");
        for (i, c) in st.search_scope_chips().into_iter().enumerate() {
            assert!(lit(&st, c), "in_use={in_use}: chip {i} lights");
        }
        let cover = first_cover(&st);
        assert!(lit(&st, cover), "in_use={in_use}: a result cover lights");
        // Where nothing is drawn nothing lights: the gap between two covers, and below the rows.
        let gap = Rect::new(cover.x + cover.w + 2.0, cover.y + 40.0, 4.0, 10.0);
        assert!(!lit(&st, gap), "in_use={in_use}: the gap between covers does not light");
        assert!(!lit(&st, Rect::new(cover.x, st.height - 6.0, cover.w, 2.0)), "in_use={in_use}: nor the empty bottom of the page");
    }
}

#[test]
fn on_the_classic_search_page_back_the_covers_and_the_language_chip_light_with_the_field_in_use_or_not() {
    for in_use in [true, false] {
        let st = search_page(Look::Classic, in_use);
        let back = st.back_rect().expect("Back is drawn");
        assert!(lit(&st, Rect::new(back.x, back.y, 40.0, 40.0)), "in_use={in_use}: Back lights");
        let cover = first_cover(&st);
        assert!(lit(&st, cover), "in_use={in_use}: a result cover lights");
        let (ry, rh, _) = st.search_page_layout(false).into_iter().find(|(_, _, r)| matches!(r, SearchRow::Chips)).unwrap();
        let chip = Rect::new(st.search_card_x(0), st.header_bottom() - st.scroll_y + ry + 8.0, 40.0, rh - 16.0);
        assert!(lit(&st, chip), "in_use={in_use}: the language chip lights");
        assert!(!lit(&st, Rect::new(cover.x + cover.w + 2.0, cover.y + 40.0, 4.0, 10.0)), "in_use={in_use}: the gap between covers does not");
    }
}

#[test]
fn the_tip_for_back_on_the_search_page_does_not_cover_a_chip_with_the_field_in_use_or_not() {
    for in_use in [true, false] {
        let st = search_page(Look::Modern, in_use);
        let sh = st.frame_shift();
        let back = st.back_rect().unwrap();
        let back = Rect::new(back.x + sh, back.y, back.w, back.h);
        let avoid = st.tip_avoid_rects();
        let tip = super::ui_tip::tip_box(back, (96.0, 28.0), (st.window_w(), st.height), 1.0, &avoid);
        for (i, c) in st.search_scope_chips().into_iter().enumerate() {
            let c = Rect::new(c.x + sh, c.y, c.w, c.h);
            assert!(avoid.contains(&c), "in_use={in_use}: chip {i} is one of the controls the tip avoids");
            let overlap = tip.x < c.x + c.w && tip.x + tip.w > c.x && tip.y < c.y + c.h && tip.y + tip.h > c.y;
            assert!(!overlap, "in_use={in_use}: the tip {tip:?} covers chip {i} {c:?}");
        }
    }
}

#[test]
fn incompatible_repo_shows_disabled_persists_offline_and_clears_on_valid_list() {
    let db = MangaDb::open_in_memory().unwrap();
    let url = "https://raw.githubusercontent.com/holo-collab/holo-ext-convert/repo/index.json";
    db.add_repo(url, "holo-ext-convert").unwrap();

    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    assert_eq!(st.repos.len(), 1);
    st.screen = Screen::Extensions;
    st.fit_frame();

    st.on_repo_incompatible(url, Some(&db));
    let repo = st.repos[0].clone();
    assert!(st.repo_is_incompatible(&repo));
    assert_eq!(st.repo_load_failure(&repo), None);
    assert_eq!(st.repo_refresh.get(url).map(|(_, busy)| *busy), None);

    // Tapping Refresh on an incompatible repo does not queue another FetchRepoIndex command.
    st.cmds.clear();
    let r = st.repo_refresh_rect(0);
    tap_page(&mut st, &db, r);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { .. })));

    // State persists offline across restart via saved fetched_at = -1.
    let mut restarted = AppState::new(1.0);
    restarted.load_from_db(&db);
    assert!(restarted.repo_is_incompatible(&restarted.repos[0]));

    // Replacing the repo with a compatible APK list clears the incompatible mark.
    restarted.on_repo_list_loaded(
        url,
        vec![RepoExtension { name: "Test".into(), pkg: "eu.test.apk".into(), apk: "https://example.org/test.apk".into(), ..Default::default() }],
        &db,
        12345,
    );
    assert!(!restarted.repo_is_incompatible(&restarted.repos[0]));
    assert!(!REPO_INCOMPATIBLE_MARKER.is_empty());
}

#[test]
fn incompatible_repo_hides_side_has_repo_and_surfaces_unmatched_sources() {
    let db = MangaDb::open_in_memory().unwrap();
    let url = "https://keiyoushi.example/index.min.json";
    db.add_repo(url, "Keiyoushi").unwrap();
    db.upsert_source_name(555, "MangaKatana").unwrap();
    let m = MangaItem {
        id: 0,
        source_id: 555,
        url: "/mk/1".into(),
        title: "Sample".into(),
        ..Default::default()
    };
    let saved = db.upsert_manga(&m).unwrap();
    db.set_in_library(saved.id, true, 0).unwrap();

    let mut st = AppState::new(1.0);
    st.converted_extensions = true;
    st.load_from_db(&db);
    st.on_repo_incompatible(url, Some(&db));

    assert!(!st.side_has_repo(), "incompatible repo should not suppress RepoCard or pretend side has extensions");
    assert_eq!(st.unmatched_library_sources(), vec![(555, "MangaKatana".into(), 1)]);
    assert!(st.ext_top_rows().iter().any(|(_, _, r)| *r == ExtRow::Missing));
}

#[test]
fn extensions_empty_state_with_incompatible_only_repo_guides_user_to_add_compatible_repo() {
    for (converted, needle) in [(true, "add a JS repo"), (false, "add an APK repo")] {
        let db = MangaDb::open_in_memory().unwrap();
        let foreign = "https://foreign.example/index.min.json";
        db.add_repo(foreign, "Foreign").unwrap();
        let m = MangaItem { id: 0, source_id: 555, url: "/mk/1".into(), title: "Sample".into(), ..Default::default() };
        let saved = db.upsert_manga(&m).unwrap();
        db.set_in_library(saved.id, true, 0).unwrap();

        let mut st = AppState::new(1.0);
        st.converted_extensions = converted;
        st.load_from_db(&db);
        st.on_repo_incompatible(foreign, Some(&db));
        st.width = 1080.0;
        st.height = 2400.0;
        st.screen = Screen::Main(MainTab::Browse);
        st.browse_subtab = BrowseSubTab::Extensions;
        st.fit_frame();

        let empty = st.extensions_empty_page().expect("incompatible-only repo renders empty guide");
        assert_eq!(empty.title, "No extension lists yet");
        assert_eq!(empty.button.as_deref(), Some("Add a list"));
        assert!(empty.second_button.is_none());
        assert!(empty.text.contains(needle), "unexpected text: {}", empty.text);

        tap_page(&mut st, &db, empty.layout.open);
        assert_eq!(st.screen, Screen::Extensions);
    }
}
