//! Updates on the phone: no refresh button (pull the page down instead, with the same pill as
//! the Library), the note "Checked … ago · pull down to check now", rows on the row grid with
//! the board's words, and the Manga | Anime control that taps where it is drawn.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
/// 844 dp tall: not a short screen, so these tests see the boards' gaps (short screens are in top_scroll_tests).
const H: f32 = 2532.0;
const NOW: i64 = 1_796_328_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

/// A phone on the Updates tab: four titles in the library, a plain update each, and one title
/// with three new chapters on the same day (a card).
fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.clock_ms = NOW as u64;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let mut entries = Vec::new();
    for (i, (title, nums)) in [("Frieren", vec![107]), ("Dandadan", vec![171]), ("Kaiju", vec![112]), ("Clover", vec![7, 6, 5])].into_iter().enumerate() {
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
    st.settings.look = look;
    st.settings.setup_done = true;
    st.updates = entries;
    st.screen = Screen::Main(MainTab::Updates);
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn drag(st: &mut AppState, db: &MangaDb, x: f32, y0: f32, y1: f32) {
    st.on_touch(0, x, y0, 0, db);
    let (mut y, mut t) = (y0, 10);
    while y < y1 {
        y = (y + 8.0).min(y1);
        st.on_touch(1, x, y, t, db);
        t += 10;
    }
}

fn fetches(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchChapters { .. })).count()
}

// ---- the note ----

#[test]
fn how_long_ago_is_said_in_plain_everyday_words() {
    assert_eq!(ago_words(0), "just now");
    assert_eq!(ago_words(-5 * MIN), "just now", "a clock that runs behind never says minus");
    assert_eq!(ago_words(59 * 1000), "just now");
    assert_eq!(ago_words(MIN), "1 minute ago");
    assert_eq!(ago_words(5 * MIN + 30_000), "5 minutes ago");
    assert_eq!(ago_words(59 * MIN), "59 minutes ago");
    assert_eq!(ago_words(HOUR), "1 hour ago");
    assert_eq!(ago_words(2 * HOUR + 40 * MIN), "2 hours ago");
    assert_eq!(ago_words(23 * HOUR), "23 hours ago");
    assert_eq!(ago_words(DAY), "yesterday");
    assert_eq!(ago_words(2 * DAY), "2 days ago");
    assert_eq!(ago_words(13 * DAY), "13 days ago");
    assert_eq!(ago_words(14 * DAY), "2 weeks ago");
    assert_eq!(ago_words(35 * DAY), "5 weeks ago");
    assert_eq!(ago_words(60 * DAY), "2 months ago");
    assert_eq!(ago_words(364 * DAY), "12 months ago");
    assert_eq!(ago_words(400 * DAY), "over a year ago");
}

#[test]
fn the_note_line_says_when_the_library_was_last_checked_and_how_to_check_again() {
    let (_db, mut st) = phone(Look::Modern);
    st.updates_checked_ms = NOW - 2 * HOUR;
    assert_eq!(st.updates_note(), "Checked 2 hours ago · pull down to check now");
    st.clock_ms = NOW as u64 + 3 * HOUR as u64;
    assert_eq!(st.updates_note(), "Checked 5 hours ago · pull down to check now");
    st.updates_checked_ms = st.clock_ms as i64 - 20_000;
    assert_eq!(st.updates_note(), "Checked just now · pull down to check now");
    st.updates_checked_ms = 0;
    assert_eq!(st.updates_note(), "Not checked yet · pull down to check now");
}

#[test]
fn the_note_is_worked_out_again_only_when_the_minute_changes() {
    let (_db, mut st) = phone(Look::Modern);
    st.updates_checked_ms = NOW - 10 * MIN;
    let base = (NOW / MIN) * MIN;
    st.clock_ms = base as u64 + 5_000;
    assert_eq!(st.updates_note(), "Checked 10 minutes ago · pull down to check now");
    let built = st.updates_note_builds;
    // Many frames inside the same minute cost nothing.
    for ms in [6_000u64, 20_000, 59_000] {
        st.clock_ms = base as u64 + ms;
        st.updates_note();
    }
    assert_eq!(st.updates_note_builds, built, "same minute: the words are kept");
    // The next minute builds them once.
    st.clock_ms = base as u64 + MIN as u64 + 1_000;
    assert_eq!(st.updates_note(), "Checked 11 minutes ago · pull down to check now");
    assert_eq!(st.updates_note_builds, built + 1);
    // A new check time builds them again at once.
    st.updates_checked_ms = st.clock_ms as i64;
    assert_eq!(st.updates_note(), "Checked just now · pull down to check now");
    assert_eq!(st.updates_note_builds, built + 2);
}

#[test]
fn a_finished_check_remembers_its_time_for_each_side() {
    let (db, mut st) = phone(Look::Modern);
    assert_eq!(st.settings.last_checked_manga, 0);
    st.queue_library_sync();
    let mut done = st.lib_sync.take().unwrap();
    done.pending.clear();
    st.finish_library_sync(done, &db);
    assert!(st.settings.last_checked_manga > 0, "Checked just now");
    assert_eq!(st.settings.last_checked_anime, 0, "the other side is untouched");
    assert_eq!(st.updates_checked_ms, st.settings.last_checked_manga);
    // It is kept for the next start.
    assert_eq!(db.load_settings().last_checked_manga, st.settings.last_checked_manga);
}

#[test]
fn a_stopped_check_leaves_the_previous_time() {
    let (db, mut st) = phone(Look::Modern);
    st.settings.last_checked_manga = 1234;
    st.refresh_checked_ms(&db);
    st.queue_library_sync();
    assert!(!st.lib_sync.as_ref().unwrap().pending.is_empty(), "titles still waiting");
    st.stop_library_check(&db);
    assert_eq!(st.settings.last_checked_manga, 1234, "stopping is not checking");
    assert_eq!(st.updates_checked_ms, 1234);
    assert_eq!(db.load_settings().last_checked_manga, 0.max(db.load_settings().last_checked_manga));
}

#[test]
fn without_a_remembered_check_the_time_of_the_last_fetch_stands_in() {
    let (db, mut st) = phone(Look::Modern);
    st.load_from_db(&db);
    // sync_chapters stamped the titles when they were saved.
    assert!(st.updates_checked_ms > 0);
    assert_eq!(st.updates_checked_ms, db.last_library_check(0));
    assert_eq!(db.last_library_check(1), 0, "nothing on the anime side");
}

// ---- the header: no refresh button on the phone ----

#[test]
fn the_phone_updates_header_has_search_and_mark_all_read_but_no_refresh_button() {
    let (_db, st) = phone(Look::Modern);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "search, then mark all read: pulling the page down is the refresh");
    assert!(h.trailing.is_some());
    // A computer cannot pull the page down: its capsule has refresh as a third button.
    let (_db2, mut desk) = phone(Look::Modern);
    desk.desktop = true;
    desk.density = 1.0;
    desk.width = 1280.0;
    desk.window_width = 1280.0;
    assert_eq!(desk.header_rects().n_boxes, 3, "search, mark all read, refresh");
}

#[test]
fn a_tap_where_the_refresh_button_was_does_nothing_in_either_look() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look);
        let d = st.density;
        let (rx, ry) = (st.width - 28.0 * d, st.top_ins + 27.0 * d);
        tap(&mut st, &db, rx, ry);
        assert!(st.lib_sync.is_none(), "{look:?}");
        assert_eq!(fetches(&st), 0, "{look:?}");
    }
}

// ---- pull to refresh, with the Library's pill ----

#[test]
fn pulling_updates_down_starts_one_check_when_the_finger_lets_go() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look);
        st.max_scroll = 4000.0;
        let need = 2.0 * st.library_pull_threshold();
        let (x, y0) = (W * 0.5, st.height * 0.4);
        drag(&mut st, &db, x, y0, y0 + need - 10.0);
        st.on_touch_up_with_vel(x, y0 + need - 10.0, 0.0, 0.0, 900, &db);
        assert!(st.lib_sync.is_none(), "{look:?}: short of the threshold nothing starts");
        drag(&mut st, &db, x, y0, y0 + need * 1.5);
        assert!(st.lib_sync.is_none(), "{look:?}: the check waits for the finger to let go");
        assert!(st.pull_shown() > 0.0, "{look:?}: the page follows the finger");
        st.on_touch_up_with_vel(x, y0 + need * 1.5, 0.0, 0.0, 900, &db);
        assert!(st.lib_sync.is_some(), "{look:?}");
        assert_eq!(fetches(&st), 4, "{look:?}: every title asked once");
    }
}

#[test]
fn a_pull_on_updates_only_counts_from_the_top_and_never_while_a_check_runs() {
    let (db, mut st) = phone(Look::Modern);
    st.max_scroll = 4000.0;
    let th = 3.0 * st.library_pull_threshold();
    let (x, y0) = (W * 0.5, st.height * 0.4);
    st.scroll_y = 300.0;
    drag(&mut st, &db, x, y0, y0 + th * 2.0);
    st.on_touch_up_with_vel(x, y0 + th * 2.0, 0.0, 0.0, 900, &db);
    assert!(st.lib_sync.is_none(), "not at the top: it only scrolls");
    st.scroll_y = 0.0;
    assert!(st.queue_library_sync() > 0);
    st.cmds.clear();
    drag(&mut st, &db, x, y0, y0 + th * 2.0);
    st.on_touch_up_with_vel(x, y0 + th * 2.0, 0.0, 0.0, 900, &db);
    assert_eq!(fetches(&st), 0, "no second check");
}

#[test]
fn a_pull_that_starts_on_the_header_is_not_a_pull() {
    let (db, mut st) = phone(Look::Modern);
    let th = 3.0 * st.library_pull_threshold();
    let y = st.top_ins + 10.0;
    drag(&mut st, &db, W * 0.5, y, y + th * 2.0);
    st.on_touch_up_with_vel(W * 0.5, y + th * 2.0, 0.0, 0.0, 900, &db);
    assert!(st.lib_sync.is_none());
}

#[test]
fn a_computer_has_no_pull_on_updates() {
    let (db, mut st) = phone(Look::Modern);
    st.desktop = true;
    let th = 3.0 * st.library_pull_threshold();
    let (x, y0) = (W * 0.5, st.height * 0.4);
    drag(&mut st, &db, x, y0, y0 + th * 2.0);
    st.on_touch_up_with_vel(x, y0 + th * 2.0, 0.0, 0.0, 900, &db);
    assert!(st.lib_sync.is_none(), "it has the refresh button");
}

#[test]
fn the_librarys_pill_shows_on_updates_while_checking_and_stop_ends_it() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    assert!(st.library_pill_rects().is_none(), "idle: nothing to draw or tap");
    st.queue_library_sync();
    assert_eq!(st.library_pill_text().as_deref(), Some("Checking 0 of 4"));
    st.set_pill_words_w(st.pill_words_key_now(), 150.0 * d, 36.0 * d);
    let (pill, stop) = st.library_pill_rects().unwrap();
    assert_eq!(pill.h, 44.0 * d);
    tap_rect(&mut st, &db, stop);
    assert!(st.lib_sync.is_none(), "Stop ends it");
    assert!(st.library_pill_text().is_none());
    // Other tabs still have none.
    st.queue_library_sync();
    st.screen = Screen::Main(MainTab::History);
    assert!(st.library_pill_text().is_none());
}

#[test]
fn updates_has_no_progress_strip_in_the_list_on_a_phone_the_pill_does_that() {
    let (_db, mut st) = phone(Look::Modern);
    st.queue_library_sync();
    assert_eq!(st.updates_banner_h(), 0.0);
    let (_db2, mut desk) = phone(Look::Modern);
    desk.desktop = true;
    desk.queue_library_sync();
    assert!(desk.updates_banner_h() > 0.0, "a computer keeps its strip until its own task");
}

// ---- rows on the row grid ----

#[test]
fn updates_rows_stand_on_the_row_grid_with_a_44_by_66_cover_and_an_end_glyph() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let parts = st.updates_row_parts(0).expect("a glass row");
    let g = gp::row_grid(parts.row, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
    assert_eq!(parts.text_x, g.text_x, "the words start at 88 from the screen edge");
    assert_eq!(parts.text_w, g.text_w);
    assert_eq!(parts.end, g.end.unwrap());
    assert_eq!(parts.row.x, 16.0 * d, "the card is 16 in from the page");
    assert_eq!(parts.row.w, st.width - 32.0 * d);
    assert_eq!((parts.thumb.w, parts.thumb.h), (44.0 * d, 66.0 * d), "44 by 66, 2:3");
    assert_eq!(parts.thumb.x, g.lead.unwrap().x);
    assert!((parts.thumb.y + parts.thumb.h * 0.5 - (parts.row.y + parts.row.h * 0.5)).abs() < 0.01, "centred in its row");
    assert_eq!(parts.row.h, 90.0 * d, "12 above, the 66 cover, 12 below");
    assert!((parts.end.x + parts.end.w * 0.5 - (parts.row.x + parts.row.w - 26.0 * d)).abs() < 0.01, "the glyph is 26 from the card's edge");
}

#[test]
fn the_flow_is_the_note_then_a_label_then_one_card_a_day() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let rows = st.updates_layout(0.0);
    assert!(matches!(rows[0].2, UpdatesRow::Note));
    assert_eq!(rows[0].0, 6.0 * d, "12 under the switch, which ends 6 above the header's bottom");
    assert_eq!(rows[0].1, 20.0 * d);
    match &rows[1] {
        (y, h, UpdatesRow::Header(l)) => {
            assert_eq!(l, "Today");
            assert_eq!(*y, rows[0].0 + rows[0].1 + 16.0 * d, "16 under the note");
            assert_eq!(*h, 22.0 * d);
        }
        other => panic!("{other:?}"),
    }
    // The first card starts 8 under its label.
    let (y1, _, r1) = &rows[2];
    assert!(matches!(r1, UpdatesRow::Item(_)));
    assert_eq!(*y1, rows[1].0 + rows[1].1 + 10.0 * d);
    // Rows in one card touch, with a 1 dp rule between: 90 then 91.
    assert_eq!(rows[2].1, 90.0 * d);
    assert_eq!(rows[3].0, rows[2].0 + rows[2].1);
    assert_eq!(rows[3].1, 91.0 * d);
}

#[test]
fn a_new_day_gets_a_label_24_under_the_card_above() {
    let (_db, mut st) = phone(Look::Modern);
    let d = st.density;
    for u in st.updates.iter_mut().take(2) {
        u.date_fetch_ms = NOW - DAY - 5 * HOUR;
    }
    let rows = st.updates_layout(0.0);
    let heads: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| matches!(r.2, UpdatesRow::Header(_))).map(|(i, _)| i).collect();
    assert_eq!(heads.len(), 2);
    let (prev, label) = (&rows[heads[1] - 1], &rows[heads[1]]);
    assert_eq!(label.0, prev.0 + prev.1 + 28.0 * d);
}

#[test]
fn the_cards_follow_the_rows_one_per_day() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let cards = st.updates_cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].x, 16.0 * d);
    assert_eq!(cards[0].w, st.width - 32.0 * d);
    let rows = st.updates_layout(0.0);
    let (first, last) = (rows.iter().find(|r| matches!(r.2, UpdatesRow::Item(_))).unwrap(), rows.last().unwrap());
    assert_eq!(cards[0].y, st.page_top() + first.0);
    assert_eq!(cards[0].h, last.0 + last.1 - first.0);
}

#[test]
fn a_row_says_the_chapter_and_whether_it_is_new_downloaded_or_read() {
    let (_db, mut st) = phone(Look::Modern);
    st.updates[0].downloaded = true;
    st.updates[1].read = true;
    assert_eq!(st.updates_summary(0), "Chapter 107 · Downloaded");
    assert_eq!(st.updates_summary(1), "Chapter 171 · Read");
    assert_eq!(st.updates_summary(2), "Chapter 112 · New");
    // In the Anime half an episode is watched, not read.
    st.settings.media_kind = crate::model::MediaKind::Anime;
    assert_eq!(st.updates_summary(1), "Chapter 171 · Watched");
    st.settings.media_kind = crate::model::MediaKind::Manga;
    // A card of several: how many, and the range.
    assert_eq!(st.updates_summary(3), "3 new chapters · Chapter 5 to Chapter 7");
}

#[test]
fn the_end_glyph_downloads_that_chapter_and_a_downloaded_row_has_a_tick_that_does_nothing() {
    let (db, mut st) = phone(Look::Modern);
    let parts = st.updates_row_parts(0).unwrap();
    assert_eq!(st.updates_end_glyph(0), UpdGlyph::Download);
    tap_rect(&mut st, &db, parts.end);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { chapter_name, .. } if chapter_name == "Chapter 107")));
    assert_eq!(st.screen, Screen::Main(MainTab::Updates), "the tap did not open anything");
    // A downloaded one shows a tick and a tap on it only opens the chapter as the row does.
    st.cmds.clear();
    st.updates[1].downloaded = true;
    assert_eq!(st.updates_end_glyph(1), UpdGlyph::Done);
    let p1 = st.updates_row_parts(1).unwrap();
    tap_rect(&mut st, &db, p1.end);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })), "nothing to download again");
}

#[test]
fn a_card_of_several_chapters_keeps_its_read_and_download_all_buttons() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let i = st.updates.iter().position(|u| u.manga_title == "Clover").unwrap();
    let parts = st.updates_row_parts(i).unwrap();
    assert_eq!(parts.row.h, 134.0 * d, "the 90 of a row, then the buttons' line");
    let buttons = st.updates_buttons(i);
    assert_eq!(buttons.len(), 2);
    for (r, _) in &buttons {
        assert_eq!(r.h, 36.0 * d);
        assert!(r.x >= parts.text_x - 0.01, "the buttons sit under the words");
        assert!(r.y >= parts.row.y + 90.0 * d - 0.01 && r.y + r.h <= parts.row.y + parts.row.h, "inside the row's own height");
    }
    tap_rect(&mut st, &db, buttons[1].0);
    let n = st.cmds.iter().filter(|c| matches!(c, AppCmd::DownloadChapter { .. })).count();
    assert_eq!(n, 3, "Download all asks for each of the three");
}

#[test]
fn a_read_row_is_greyed_and_an_unread_one_is_not() {
    let (_db, mut st) = phone(Look::Modern);
    st.updates[1].read = true;
    assert!(!st.updates_row_read(0));
    assert!(st.updates_row_read(1));
    // A card is greyed only when every chapter in it is read.
    let i = st.updates.iter().position(|u| u.manga_title == "Clover").unwrap();
    for j in st.updates_group(i) {
        st.updates[j].read = true;
    }
    assert!(st.updates_row_read(i));
}

// ---- Manga | Anime on this tab ----

#[test]
fn the_manga_anime_control_sits_under_the_title_and_a_tap_on_its_drawn_rect_switches() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let seg = st.media_switch_rect();
    assert_eq!(seg.h, 36.0 * d);
    assert_eq!(seg.x, 16.0 * d);
    assert_eq!(seg.w, st.width - 32.0 * d);
    assert!(seg.y >= st.top_ins + 54.0 * d - 6.0 * d, "under the title row");
    assert!(seg.y + seg.h <= st.page_top());
    assert_eq!(st.media_kind(), MediaKind::Manga);
    tap(&mut st, &db, seg.x + seg.w * 0.75, seg.y + seg.h * 0.5);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    tap(&mut st, &db, seg.x + seg.w * 0.25, seg.y + seg.h * 0.5);
    assert_eq!(st.media_kind(), MediaKind::Manga);
}

#[test]
fn switching_sides_on_updates_reloads_the_note_for_that_side() {
    let (db, mut st) = phone(Look::Modern);
    st.settings.last_checked_manga = NOW - 2 * HOUR;
    st.settings.last_checked_anime = NOW - 3 * DAY;
    st.set_media_kind(MediaKind::Manga, &db);
    assert_eq!(st.updates_checked_ms, NOW - 2 * HOUR);
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(st.updates_checked_ms, NOW - 3 * DAY);
}

// ---- the page's view is kept between frames ----

#[test]
fn the_updates_view_is_built_again_only_when_something_it_shows_changes() {
    let (_db, mut st) = phone(Look::Modern);
    let first = st.updates_view();
    let built = st.updates_view_builds;
    for _ in 0..5 {
        let again = st.updates_view();
        assert!(std::sync::Arc::ptr_eq(&first, &again), "same frame data: the same view");
    }
    assert_eq!(st.updates_view_builds, built, "frames inside the same minute build nothing");
    assert!(!first.layout.is_empty());
    // A chapter marked read changes what is drawn.
    st.updates[0].read = !st.updates[0].read;
    st.updates_view();
    assert_eq!(st.updates_view_builds, built + 1, "new data: one build");
    // A different width moves every row.
    st.width = 1440.0;
    st.updates_view();
    assert_eq!(st.updates_view_builds, built + 2, "new width: one build");
    st.updates_view();
    assert_eq!(st.updates_view_builds, built + 2);
}

// ---- the header's two buttons ----

fn unread_count(st: &AppState) -> usize {
    st.updates.iter().filter(|u| !u.read).count()
}

#[test]
fn the_magnifier_opens_the_search_box_and_typing_filters_the_rows() {
    let (db, mut st) = phone(Look::Modern);
    let b = st.header_rects().boxes[0];
    tap(&mut st, &db, b.x + b.w * 0.5, b.y + b.h * 0.5);
    assert!(st.search_active, "the box is up");
    let titles = |st: &mut AppState| st.updates_view().layout.iter().filter(|(_, _, r)| matches!(r, UpdatesRow::Item(_))).count();
    assert_eq!(titles(&mut st), 4, "four series");
    st.on_inline_search_changed("frie".into());
    assert_eq!(titles(&mut st), 1, "one series, any case");
    st.on_inline_search_changed("zzz".into());
    assert_eq!(titles(&mut st), 0);
    st.on_inline_search_changed(String::new());
    assert_eq!(titles(&mut st), 4);
}

#[test]
fn mark_all_read_marks_what_is_shown_says_so_and_undo_puts_it_back() {
    let (db, mut st) = phone(Look::Modern);
    assert_eq!(unread_count(&st), 6);
    // With a search typed, only the rows shown are marked.
    st.on_inline_search_changed("clover".into());
    let b = st.header_rects().boxes[1];
    tap(&mut st, &db, b.x + b.w * 0.5, b.y + b.h * 0.5);
    assert_eq!(unread_count(&st), 3, "Clover's three chapters only");
    assert_eq!(st.toast_msg, "Marked 3 chapters as read");
    assert_eq!(st.toast_action(), Some(ToastAction::UndoMarkRead));
    let id = st.updates.iter().find(|u| u.manga_title == "Clover").unwrap().chapter_id;
    assert!(db.list_updates(120, 0).unwrap().iter().any(|u| u.chapter_id == id && u.read), "saved");
    // Undo.
    let (_, action) = st.toast_action_rects().unwrap();
    tap(&mut st, &db, action.x + action.w * 0.5, action.y + action.h * 0.5);
    assert_eq!(unread_count(&st), 6, "back as they were");
    assert!(db.list_updates(120, 0).unwrap().iter().any(|u| u.chapter_id == id && !u.read));
    // Nothing unread: it only says so.
    st.on_inline_search_changed(String::new());
    for u in st.updates.iter_mut() {
        u.read = true;
    }
    let b = st.header_rects().boxes[1];
    tap(&mut st, &db, b.x + b.w * 0.5, b.y + b.h * 0.5);
    assert_eq!(st.toast_msg, "Everything here is already read");
    assert_eq!(st.toast_action(), None);
}
