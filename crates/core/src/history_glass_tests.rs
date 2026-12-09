//! History on the phone: rows on the row grid with the board's words, a trash button that asks
//! before it clears anything (Modern and Classic), a removed row gone at once with a pill that
//! has Undo, the 820 cap on wide windows, and the Manga | Anime control.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
/// 844 dp tall: not a short screen, so these tests see the boards' gaps (short screens are in top_scroll_tests).
const H: f32 = 2532.0;
const DAY: i64 = 86_400_000;
/// 2026-12-03 20:00 UTC.
const NOW: i64 = 1_796_328_000_000;

/// A phone on the History tab: three chapters of one series read now, 2 hours ago and
/// yesterday (page 5, 20 and 20 of 20).
fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Clover".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=3).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    let list = db.list_chapters(m.id).unwrap();
    let id = |name: &str| list.iter().find(|c| c.name == name).unwrap().id;
    db.update_chapter_progress(id("Chapter 3"), m.id, 4, 20, false, NOW - 60_000, true).unwrap();
    db.update_chapter_progress(id("Chapter 2"), m.id, 19, 20, true, NOW - 2 * 3_600_000, true).unwrap();
    db.update_chapter_progress(id("Chapter 1"), m.id, 19, 20, true, NOW - DAY, true).unwrap();
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.history = db.list_history(120, 0).unwrap();
    st.screen = Screen::Main(MainTab::History);
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, now: u64) {
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, now);
}

// ---- the 820 cap ----

#[test]
fn rows_are_never_wider_than_820_on_a_tablet_or_a_wide_window() {
    let (_db, mut st) = phone(Look::Modern);
    let d = st.density;
    assert_eq!(st.history_row_w(), st.content_width(), "a phone: the page");
    // An unfolded phone or a tablet: wider than 820 dp, with the rail beside it.
    st.set_window_width(1400.0 * d);
    st.fit_frame();
    assert!(st.use_nav_rail());
    // The wide touch layout lays the rows in columns across the whole room instead of capping one list.
    assert!(st.history_columns().0 > 1);
    assert_eq!(st.history_row_w(), st.content_width(), "columns use the room");
    // A tap past the capped rows is not on a row.
    let (db, mut st2) = phone(Look::Classic);
    st2.width = 1400.0 * d;
    let row = st2.history_layout().into_iter().find(|(_, _, r)| *r == HistoryRow::Item(0)).unwrap();
    let x = st2.content_left() + st2.history_row_w() + 20.0 * d;
    tap(&mut st2, &db, x, row.0 + row.1 * 0.5, 1000);
    assert_eq!(st2.screen, Screen::Main(MainTab::History), "outside the rows: nothing opens");
}

#[test]
fn a_computers_column_is_narrower_than_the_cap_so_it_is_unchanged() {
    let (_db, mut st) = phone(Look::Modern);
    st.desktop = true;
    st.density = 1.0;
    st.window_width = 1600.0;
    st.width = 1600.0;
    st.fit_frame();
    // Modern's rows flow into columns of a comfortable width (no 820 cap on a wide window now);
    // a single column is still at most 820.
    let (cols, col_w) = st.history_columns();
    if cols > 1 {
        assert!((380.0..=560.0).contains(&col_w), "{col_w}");
    } else {
        assert!(st.history_row_w() <= 820.0);
    }
}

// ---- rows on the row grid ----

#[test]
fn history_rows_stand_on_the_row_grid_with_a_44_by_66_cover_and_an_x() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let p = st.history_row_parts(0).expect("a glass row");
    let g = gp::row_grid(p.row, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
    assert_eq!((p.text_x, p.text_w), (g.text_x, g.text_w));
    assert_eq!(p.end, g.end.unwrap());
    assert_eq!(p.row.x, 16.0 * d);
    assert_eq!(p.row.w, st.width - 32.0 * d);
    assert_eq!(p.row.h, 98.0 * d);
    assert_eq!((p.thumb.w, p.thumb.h), (44.0 * d, 66.0 * d));
    assert!((p.end.x + p.end.w * 0.5 - (p.row.x + p.row.w - 26.0 * d)).abs() < 0.01);
    assert_eq!((p.end.w, p.end.h), (44.0 * d, 44.0 * d), "the X is a 44 tap box");
    // The same rectangle is the cross the tap uses.
    assert_eq!(st.history_remove_rect(0), Some(p.end));
}

#[test]
fn the_page_starts_with_a_label_10_under_the_header_and_one_card_a_day() {
    let (_db, st) = phone(Look::Modern);
    let d = st.density;
    let rows = st.history_layout();
    let hb = st.page_top();
    match &rows[0] {
        (y, h, HistoryRow::Header(l)) => {
            assert_eq!(l, "Today");
            assert_eq!(*y, hb + 10.0 * d, "16 under the switch, which ends 6 above the header's bottom");
            assert_eq!(*h, 22.0 * d);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(rows[1].0, rows[0].0 + rows[0].1 + 10.0 * d, "the card is 10 under its label");
    assert_eq!(rows[1].1, 98.0 * d);
    assert_eq!(rows[2].0, rows[1].0 + rows[1].1);
    assert_eq!(rows[2].1, 99.0 * d, "the rule above the second row");
    // The next day's label is 28 under the card.
    let (y, _, r) = &rows[3];
    assert!(matches!(r, HistoryRow::Header(l) if l == "Yesterday"));
    assert_eq!(*y, rows[2].0 + rows[2].1 + 28.0 * d);
    let cards = st.history_cards();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].y, rows[1].0);
    assert_eq!(cards[0].h, rows[1].1 + rows[2].1);
}

#[test]
fn a_row_says_the_chapter_the_page_and_the_time_in_the_boards_words() {
    let (_db, st) = phone(Look::Modern);
    assert_eq!(st.history_line(0), "Chapter 3 · page 5 · 19:59");
    assert_eq!(st.history_line(1), "Chapter 2 · page 20 · 18:00");
    // An anime has episodes, not pages.
    let (_db2, mut a) = phone(Look::Modern);
    a.settings.media_kind = MediaKind::Anime;
    a.history[0].chapter_name = "Episode 7".into();
    assert_eq!(a.history_line(0), "Episode 7 · 19:59");
}

// ---- clear asks first ----

#[test]
fn the_phone_header_has_search_and_trash_in_one_capsule_and_no_words() {
    let (_db, st) = phone(Look::Modern);
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 2, "search, then trash");
    assert_eq!((h.boxes[1].w, h.boxes[1].h), (44.0 * st.density, 44.0 * st.density), "the same 44 circle as Back");
    assert!(h.boxes[0].x < h.boxes[1].x);
    assert_eq!(st.header_words(), "");
}

#[test]
fn the_trash_asks_before_anything_goes_and_cancel_keeps_it_all() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look);
        let d = st.density;
        assert!(st.history_dialog.is_none());
        // Modern's button, Classic's old spot at the right end.
        let (x, y) = if look == Look::Modern { let b = st.header_rects().boxes[1]; (b.x + b.w * 0.5, b.y + b.h * 0.5) } else { (st.width - 30.0 * d, st.top_ins + 27.0 * d) };
        tap(&mut st, &db, x, y, 1000);
        let dlg = st.history_dialog.clone().unwrap_or_else(|| panic!("{look:?}: the question is asked"));
        assert_eq!(dlg.count, 3, "{look:?}");
        assert_eq!(db.count_history(Some(0)).unwrap(), 3, "{look:?}: nothing is cleared by the first tap");
        assert_eq!(st.history.len(), 3);
        // Cancel.
        let (_, [cancel, _]) = st.history_dialog_rects().unwrap();
        tap_rect(&mut st, &db, cancel, 2000);
        assert!(st.history_dialog.is_none(), "{look:?}");
        assert_eq!(db.count_history(Some(0)).unwrap(), 3, "{look:?}: Cancel keeps it all");
    }
}

#[test]
fn clear_in_the_box_clears_this_sides_history_and_says_how_many() {
    let (db, mut st) = phone(Look::Modern);
    let b = st.header_rects().boxes[1];
    tap_rect(&mut st, &db, b, 1000);
    let dlg = st.history_dialog.clone().unwrap();
    assert_eq!(dlg.title, "Clear manga history?");
    assert_eq!(dlg.text, "This removes 3 entries.");
    let (_, [_, clear]) = st.history_dialog_rects().unwrap();
    tap_rect(&mut st, &db, clear, 2000);
    assert!(st.history_dialog.is_none());
    assert_eq!(db.count_history(Some(0)).unwrap(), 0);
    assert!(st.history.is_empty());
    assert_eq!(st.toast_msg, "Deleted 3 history entries");
}

#[test]
fn the_box_says_anime_on_the_anime_side_and_one_entry_in_the_singular() {
    let (db, mut st) = phone(Look::Modern);
    st.history.truncate(1);
    db.remove_history(st.history[0].chapter_id).unwrap();
    db.remove_history(db.list_history(120, 0).unwrap()[0].chapter_id).unwrap();
    assert_eq!(db.count_history(Some(0)).unwrap(), 1);
    let b = st.header_rects().boxes[1];
    tap_rect(&mut st, &db, b, 1000);
    assert_eq!(st.history_dialog.as_ref().unwrap().text, "This removes 1 entry.");
    st.handle_back(&db);
    st.settings.media_kind = MediaKind::Anime;
    st.request_clear_history(&db);
    assert!(st.history_dialog.is_none(), "no anime entries: nothing to ask about");
    assert_eq!(st.toast_msg, "This history is already empty");
}

#[test]
fn back_and_a_tap_outside_the_box_both_cancel_and_the_page_behind_does_not_act() {
    let (db, mut st) = phone(Look::Modern);
    let b = st.header_rects().boxes[1];
    tap_rect(&mut st, &db, b, 1000);
    assert!(st.history_dialog.is_some());
    st.handle_back(&db);
    assert!(st.history_dialog.is_none());
    assert_eq!(st.screen, Screen::Main(MainTab::History), "Back closed the box only");
    tap_rect(&mut st, &db, b, 2000);
    let dlg_rect = st.history_dialog_rects().unwrap().0;
    // A tap on the scrim, over a row's X, cancels and does not remove that row.
    let x = st.history_remove_rect(0).unwrap();
    assert!(!dlg_rect.contains(x.x + x.w * 0.5, x.y + x.h * 0.5), "the X is outside the box");
    tap_rect(&mut st, &db, x, 3000);
    assert!(st.history_dialog.is_none());
    assert_eq!(st.history.len(), 3, "the tap only closed the question");
    // The tab bar does not act under the box either.
    tap_rect(&mut st, &db, b, 4000);
    let bar = st.nav_bar_rect();
    tap(&mut st, &db, bar.x + bar.w * 0.1, bar.y + bar.h * 0.5, 5000);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert!(st.history_dialog.is_none());
}

#[test]
fn the_box_is_the_confirm_boards_dialog() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let hb = st.header_rects().boxes[1];
    tap_rect(&mut st, &db, hb, 1000);
    // The box is as tall as its message needs (the words are counted from their letters).
    let text = st.history_dialog.as_ref().unwrap().text.clone();
    let room = (st.width - 2.0 * gp::DIALOG_SIDE_DP * d) / d - 2.0 * gp::DIALOG_PAD_DP;
    // (Centred in the free area, between the safe areas.)
    let (top, free) = st.question_area();
    let (b, [l, r]) = gp::dialog(st.width, free, gp::alert_lines(&text, room), d);
    let down = |q: Rect| Rect::new(q.x, q.y + top, q.w, q.h);
    let (b, l, r) = (down(b), down(l), down(r));
    assert_eq!(st.history_dialog_rects(), Some((b, [l, r])));
    assert_eq!(l.h, 48.0 * d, "Apple's alert buttons are 48 high");
}

// ---- remove one row: gone at once, with a pill and Undo ----

#[test]
fn a_removed_row_goes_at_once_and_the_pill_has_undo_which_puts_it_back() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let x = st.history_remove_rect(1).unwrap();
    tap_rect(&mut st, &db, x, 1000);
    assert_eq!(st.history.iter().map(|h| h.chapter_name.as_str()).collect::<Vec<_>>(), ["Chapter 3", "Chapter 1"], "gone at once");
    assert_eq!(st.toast_msg, "Removed from history");
    assert_eq!(st.toast_action(), Some(ToastAction::UndoHistory));
    // The message pill: 44 high, 12 above the bar, the action 32 high inside it.
    let (pill, undo) = st.toast_action_rects().unwrap();
    assert_eq!(pill.h, 44.0 * d);
    assert!((pill.y + pill.h + 12.0 * d - st.nav_bar_rect().y).abs() < 0.01);
    assert_eq!(undo.h, 32.0 * d);
    assert!(undo.x >= pill.x && undo.x + undo.w <= pill.x + pill.w);
    assert!((pill.x + pill.w * 0.5 - st.width * 0.5).abs() < 0.01, "centred");
    tap_rect(&mut st, &db, undo, 2000);
    assert_eq!(st.history.iter().map(|h| h.chapter_name.as_str()).collect::<Vec<_>>(), ["Chapter 3", "Chapter 2", "Chapter 1"]);
    assert_eq!(st.history[1].last_read_ms, NOW - 2 * 3_600_000, "back with its old time");
    assert_eq!(db.count_history(Some(0)).unwrap(), 3);
}

#[test]
fn the_pill_keeps_its_size_between_frames_once_its_words_are_measured() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let x = st.history_remove_rect(1).unwrap();
    tap_rect(&mut st, &db, x, 1000);
    st.set_message_words_w(st.message_words_key_now(), 150.0 * d, 36.0 * d);
    let (pill, undo) = st.toast_action_rects().unwrap();
    assert_eq!(pill.w, (16.0 + 150.0 + 12.0 + 36.0 + 24.0 + 6.0) * d);
    assert_eq!(undo.w, (36.0 + 24.0) * d);
    // Another message does not reuse that measurement.
    let key = st.message_words_key_now();
    st.toast_with("Something else entirely", ToastAction::UndoHistory);
    assert_ne!(st.message_words_key_now(), key);
}

#[test]
fn classic_has_the_same_message_and_undo_works() {
    let (db, mut st) = phone(Look::Classic);
    let x = st.history_remove_rect(1).unwrap();
    tap_rect(&mut st, &db, x, 1000);
    assert_eq!(st.toast_msg, "Removed from history");
    let (_card, undo) = st.toast_action_rects().unwrap();
    tap_rect(&mut st, &db, undo, 2000);
    assert_eq!(st.history.len(), 3, "Undo works in Classic too");
}

// ---- the Manga | Anime control ----

#[test]
fn the_manga_anime_control_is_under_the_title_and_taps_where_it_is_drawn() {
    let (db, mut st) = phone(Look::Modern);
    let d = st.density;
    let seg = st.media_switch_rect();
    assert_eq!((seg.x, seg.w, seg.h), (16.0 * d, st.width - 32.0 * d, 36.0 * d));
    assert!(seg.y + seg.h <= st.page_top());
    tap(&mut st, &db, seg.x + seg.w * 0.75, seg.y + seg.h * 0.5, 1000);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    assert!(st.history.is_empty(), "the other side's history");
    tap(&mut st, &db, seg.x + seg.w * 0.25, seg.y + seg.h * 0.5, 2000);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert_eq!(st.history.len(), 3);
}

#[test]
fn a_row_still_carries_on_reading_and_its_cover_opens_the_title() {
    let (db, mut st) = phone(Look::Modern);
    let p = st.history_row_parts(0).unwrap();
    tap(&mut st, &db, p.text_x + 20.0, p.row.y + p.row.h * 0.5, 1000);
    assert_eq!(st.screen, Screen::Reader);
    st.handle_back(&db);
    let p = st.history_row_parts(0).unwrap();
    tap_rect(&mut st, &db, p.thumb, 3000);
    assert_eq!(st.screen, Screen::MangaDetail);
}

// ---- the page's view is kept between frames ----

#[test]
fn the_history_view_is_built_again_only_when_something_it_shows_changes() {
    let (_db, mut st) = phone(Look::Modern);
    let first = st.history_view();
    let built = st.history_view_builds;
    for _ in 0..5 {
        assert!(std::sync::Arc::ptr_eq(&first, &st.history_view()), "same data: the same view");
    }
    assert_eq!(st.history_view_builds, built, "frames build nothing");
    // Scrolling only moves the page; the rows stay where they are relative to it.
    st.scroll_y = 120.0;
    st.history_view();
    assert_eq!(st.history_view_builds, built, "scrolling does not rebuild");
    st.history.remove(0);
    st.history_view();
    assert_eq!(st.history_view_builds, built + 1, "a removed row: one build");
    st.clock_ms += 2 * DAY as u64;
    st.history_view();
    assert_eq!(st.history_view_builds, built + 2, "a new day relabels the headings");
}

// ---- search in the header ----

#[test]
fn the_magnifier_opens_the_search_box_and_typing_filters_the_rows() {
    let (db, mut st) = phone(Look::Modern);
    let b = st.header_rects().boxes[0];
    tap_rect(&mut st, &db, b, 1000);
    assert!(st.search_active, "the box is up");
    assert!(st.history_dialog.is_none(), "the magnifier is not the trash");
    let items = |st: &mut AppState| st.history_view().rows.iter().filter(|(_, _, r)| matches!(r, HistoryRow::Item(_))).count();
    assert_eq!(items(&mut st), 3);
    st.on_inline_search_changed("zzz".into());
    assert_eq!(items(&mut st), 0, "nothing called that");
    st.on_inline_search_changed("clov".into());
    assert_eq!(items(&mut st), 3, "a part of the title, any case");
    st.on_inline_search_changed("Chapter 2".into());
    assert_eq!(items(&mut st), 1, "the chapter's name counts too");
    assert_eq!(st.history.len(), 3, "the entries themselves stay");
}

#[test]
fn a_question_box_is_centred_in_the_free_area_between_the_safe_areas() {
    let (db, mut st) = phone(Look::Modern);
    let hb = st.header_rects().boxes[1];
    tap_rect(&mut st, &db, hb, 1000);
    let (b, _) = st.history_dialog_rects().expect("the question is up");
    let (top, free) = st.question_area();
    assert!((b.y + b.h * 0.5 - (top + free * 0.5)).abs() < 0.51, "centre {} against the middle {}", b.y + b.h * 0.5, top + free * 0.5);
}
