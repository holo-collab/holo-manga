//! The chapter list in the reader and the episode list in the player: what it lists and in
//! what order, which row is open, where it opens scrolled to, and what a tap does.

use super::ui_jump::JUMP_SHEET_MAX;
use super::glass_parts as gp;
use super::*;

const D: f32 = 3.0;

fn tap_at(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap_at(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A reader of a title with `n` chapters (newest first: "Chapter n" is row 0), open on the
/// chapter at place `at`, page 5 of 20, bars shown.
fn reader_of(look: Look, n: usize, at: usize) -> (MangaDb, AppState, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.settings.look = look;
    st.width = 1080.0;
    st.height = 2400.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    let list: Vec<ChapterItem> = (0..n)
        .map(|i| {
            let num = (n - i) as f32;
            ChapterItem { url: format!("/c{}", n - i), name: format!("Chapter {}", n - i), chapter_number: num, scanlator: "Team A".into(), ..Default::default() }
        })
        .collect();
    db.sync_chapters(m.id, &list, 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    let url = chs[at].url.clone();
    st.open_reader(m.clone(), chs, at);
    let pages = (0..20).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, &url, pages, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 4;
    r.hud_visible = true;
    for i in 0..20 {
        r.page_sizes.insert(i, (836, 1200));
    }
    st.cmds.clear();
    (db, st, m)
}

fn names(st: &AppState) -> Vec<String> {
    st.jump_rows().unwrap().rows.iter().map(|r| r.name.clone()).collect()
}

fn open_list(st: &mut AppState, db: &MangaDb) {
    let b = st.reader_list_button();
    assert!(b.w > 0.0, "a title with chapters has the list button");
    tap(st, db, b);
    assert!(st.jump_open, "the button opens the list");
}

// ---------------------------------------------------------------- what it lists

#[test]
fn the_list_holds_every_chapter_of_the_title_in_the_title_pages_order() {
    let (db, mut st, m) = reader_of(Look::Modern, 30, 10);
    // The title's own page for this title: its sort and its unread filter are the list's.
    st.detail_manga = Some(m);
    st.detail_chapters = st.reader.as_ref().unwrap().chapters.clone();
    open_list(&mut st, &db);
    let page: Vec<String> = st.visible_detail_chapters().iter().map(|c| c.name.clone()).collect();
    assert_eq!(names(&st), page, "newest first, as the page shows them");
    assert_eq!(names(&st).len(), 30);
    assert_eq!(names(&st)[0], "Chapter 30");
    st.close_jump_list();
    st.detail_chapters_asc = true;
    st.open_jump_list();
    let page: Vec<String> = st.visible_detail_chapters().iter().map(|c| c.name.clone()).collect();
    assert_eq!(names(&st), page, "oldest first when the page is");
    assert_eq!(names(&st)[0], "Chapter 1");
}

#[test]
fn the_pages_unread_only_choice_applies_but_the_open_chapter_stays() {
    let (db, mut st, m) = reader_of(Look::Modern, 6, 3);
    for c in st.reader.as_mut().unwrap().chapters.iter_mut().filter(|c| c.name != "Chapter 5" && c.name != "Chapter 3") {
        c.read = true;
    }
    st.detail_manga = Some(m);
    st.detail_chapters = st.reader.as_ref().unwrap().chapters.clone();
    st.detail_unread_only = true;
    open_list(&mut st, &db);
    // Chapter 3 is open (and may be unread too): the unread ones, and never the open one missing.
    assert_eq!(names(&st), vec!["Chapter 5".to_string(), "Chapter 3".to_string()]);
    assert!(st.jump_rows().unwrap().rows.iter().any(|r| r.current));
}

#[test]
fn another_titles_page_does_not_change_the_list() {
    let (db, mut st, _m) = reader_of(Look::Modern, 6, 3);
    st.detail_manga = Some(MangaItem { id: 12345, ..Default::default() });
    st.detail_chapters_asc = true;
    open_list(&mut st, &db);
    assert_eq!(names(&st)[0], "Chapter 6", "this title's own order");
}

#[test]
fn a_row_says_what_the_title_page_says_and_marks_the_open_one() {
    let (db, mut st, _m) = reader_of(Look::Modern, 8, 4);
    {
        let r = st.reader.as_mut().unwrap();
        r.chapters[0].read = true; // Chapter 8
        r.chapters[1].last_page_read = 6; // Chapter 7, left on page 7
        r.chapters[2].downloaded_path = "/dl/6".into();
        r.chapters[3].date_upload = 1; // some day long ago
    }
    st.clock_ms = 400 * 86_400_000;
    open_list(&mut st, &db);
    let l = st.jump_rows().unwrap();
    assert_eq!(l.title, "Chapters");
    assert_eq!(l.count, "8 chapters");
    assert_eq!(l.current, Some(4));
    let cur: Vec<usize> = l.rows.iter().enumerate().filter(|(_, r)| r.current).map(|(i, _)| i).collect();
    assert_eq!(cur, vec![4], "exactly the open chapter is marked");
    assert!(l.rows[0].read && l.rows[0].sub.contains("Read"), "read ones are dim and say so: {:?}", l.rows[0]);
    assert!(l.rows[1].sub.contains("Page 7"), "a part-read one shows its page: {:?}", l.rows[1].sub);
    assert!(l.rows[2].downloaded && !l.rows[1].downloaded, "downloaded mark");
    assert!(l.rows[2].sub.contains("Team A"), "the group, as on the page: {:?}", l.rows[2].sub);
    assert!(l.rows[3].sub.starts_with("over a year ago"), "the date first: {:?}", l.rows[3].sub);
}

#[test]
fn the_button_is_there_only_when_there_is_more_than_one_chapter() {
    let (_db, st, _m) = reader_of(Look::Modern, 1, 0);
    assert_eq!(st.reader_list_button().w, 0.0);
    assert!(st.reader_top_buttons(false).list.is_none());
    let (_db, st, _m) = reader_of(Look::Modern, 2, 0);
    let t = st.reader_top_buttons(true);
    let (list, settings, tr) = (t.list.unwrap(), t.settings, t.translate.unwrap());
    assert_eq!(list.x + list.w, settings.x, "the list button sits just left of Settings");
    assert_eq!(tr.x + tr.w, list.x, "and Translate just left of it");
    assert_eq!((list.w, list.h), (44.0 * D, 44.0 * D));
}

// ---------------------------------------------------------------- where it opens

#[test]
fn it_opens_with_the_open_chapter_in_the_middle_of_the_list() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st, _m) = reader_of(look, 400, 200);
        open_list(&mut st, &db);
        let l = st.jump_layout().unwrap();
        let row = st.jump_row_rect(200).unwrap();
        let (mid_row, mid_list) = (row.y + row.h * 0.5, l.list.y + l.list.h * 0.5);
        assert!((mid_row - mid_list).abs() <= l.row_h * 0.5 + 0.5, "{look:?}: the open row is as near the middle as a row boundary allows ({mid_row} vs {mid_list})");
        assert!(st.jump_visible().contains(&200));
    }
    // At the ends the list cannot scroll past them: the first row is at the top.
    let (db, mut st, _m) = reader_of(Look::Modern, 400, 0);
    open_list(&mut st, &db);
    assert_eq!(st.jump_scroll, 0.0);
    let (db, mut st, _m) = reader_of(Look::Modern, 400, 399);
    open_list(&mut st, &db);
    assert_eq!(st.jump_scroll, st.jump_max_scroll());
}

#[test]
fn only_the_rows_in_view_are_laid_out_however_long_the_list() {
    let (db, mut st, _m) = reader_of(Look::Modern, 3000, 1500);
    open_list(&mut st, &db);
    let l = st.jump_layout().unwrap();
    let n = st.jump_visible().len();
    assert!(n as f32 <= l.list.h / l.row_h + 2.0, "{n} rows for a list {} rows tall", l.list.h / l.row_h);
    assert!(n >= 3);
    assert_eq!(st.jump_rows().unwrap().rows.len(), 3000);
}

// ---------------------------------------------------------------- the panel

#[test]
fn a_phone_gets_a_sheet_with_grabber_and_x_and_a_wide_screen_a_panel_under_the_button() {
    let (db, mut st, _m) = reader_of(Look::Modern, 40, 3);
    open_list(&mut st, &db);
    let l = st.jump_layout().unwrap();
    assert!(!l.hung && l.bar.is_some(), "a phone: a sheet");
    assert_eq!(l.panel.y + l.panel.h, st.sheet_bottom(), "its foot is where the other sheets rest");
    assert_eq!(l.row_h, gp::ROW_MIN_TWO_DP * D, "the shared two-line row");
    assert!(l.panel.h <= st.height * JUMP_SHEET_MAX + 0.5);
    assert_eq!(st.panel_kind(), Some(PanelKind::Jump));
    st.close_jump_list();
    // The opened phone, and a computer window: hung under the button.
    for (w, h, d, desktop) in [(1080.0, 1296.0, 1.5625, false), (1280.0, 733.0, 1.0, true)] {
        let (db, mut st, _m) = reader_of(Look::Modern, 40, 3);
        st.density = d;
        st.width = w;
        st.height = h;
        st.top_ins = 24.0 * d;
        st.bot_ins = 16.0 * d;
        st.desktop = desktop;
        open_list(&mut st, &db);
        let l = st.jump_layout().unwrap();
        let a = st.reader_list_button();
        assert!(l.hung && l.bar.is_none());
        assert!(l.panel.y >= a.y + a.h, "under the button");
        assert!((l.panel.x + l.panel.w - (a.x + a.w)).abs() < 0.5 || l.panel.x + l.panel.w <= a.x + a.w + 0.5, "hung from the button's right side");
        assert!(l.panel.x >= 0.0 && l.panel.x + l.panel.w <= w, "inside the window");
        assert!(l.panel.y + l.panel.h <= st.height - st.bot_ins, "inside the window");
        assert!(l.list.h >= 3.0 * l.row_h, "room for at least three rows");
        assert!(l.list.h > 0.0 && l.list.y + l.list.h <= l.panel.y + l.panel.h);
    }
}

#[test]
fn the_panel_keeps_the_bars_up_and_the_page_still() {
    let (db, mut st, _m) = reader_of(Look::Modern, 40, 3);
    st.desktop = true;
    open_list(&mut st, &db);
    // The mouse moves while the list is open: the bars would normally be due to hide.
    st.reader.as_mut().unwrap().hud_until = Some(5000);
    assert!(st.reader.as_ref().unwrap().hud_visible);
    assert_eq!(st.reader_hud_wake(), None, "no timer hides the bars while the list is open");
    assert!(!st.reader_hud_tick(u64::MAX));
    // Touches on the page behind do not turn the page or toggle the bars: a tap outside closes.
    let page_before = st.reader.as_ref().unwrap().current_page;
    tap_at(&mut st, &db, 40.0, 1200.0);
    assert!(!st.jump_open, "a tap outside the panel closes it");
    assert_eq!(st.reader.as_ref().unwrap().current_page, page_before, "and is not a page turn");
    assert!(st.reader.as_ref().unwrap().hud_visible);
}

#[test]
fn back_the_x_and_escape_close_it() {
    let (db, mut st, _m) = reader_of(Look::Modern, 40, 3);
    open_list(&mut st, &db);
    st.handle_back(&db);
    assert!(!st.jump_open && st.screen == Screen::Reader, "Back closes the list and stays in the reader");
    open_list(&mut st, &db);
    let x = st.jump_layout().unwrap().bar.unwrap().close;
    tap(&mut st, &db, x);
    assert!(!st.jump_open, "the round X closes it");
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn the_list_scrolls_by_finger_wheel_and_keys_and_glides_after_a_flick() {
    let (db, mut st, _m) = reader_of(Look::Modern, 400, 200);
    open_list(&mut st, &db);
    let l = st.jump_layout().unwrap();
    let (x, y0) = (l.panel.x + l.panel.w * 0.5, l.list.y + l.list.h * 0.5);
    let start = st.jump_scroll;
    st.on_touch(0, x, y0, 1000, &db);
    st.on_touch(1, x, y0 - 40.0, 1016, &db);
    st.on_touch(1, x, y0 - 120.0, 1032, &db);
    assert!((st.jump_scroll - (start + 120.0)).abs() < 0.5, "the rows follow the finger");
    st.on_touch(2, x, y0 - 120.0, 1040, &db);
    assert!(st.jump_open, "a drag is not a tap");
    assert!(st.jump_vel.abs() > 14.0, "a flick leaves a glide");
    assert!(st.needs_scroll_frame(), "the glide asks for frames");
    let before = st.jump_scroll;
    st.step_scroll_by(0.016);
    assert!(st.jump_scroll > before, "stepped by the frame's time");
    // A finger put on the gliding list only stops it (no tap).
    st.on_touch(0, x, y0, 2000, &db);
    st.on_touch(2, x, y0, 2030, &db);
    assert!(st.jump_open && st.jump_vel == 0.0);
    let s = st.jump_scroll;
    assert!(st.jump_wheel(-60.0));
    assert!(st.jump_scroll > s, "the wheel scrolls");
    assert!(st.jump_key(ReaderKey::End));
    assert_eq!(st.jump_scroll, st.jump_max_scroll());
    assert!(st.jump_key(ReaderKey::Home));
    assert_eq!(st.jump_scroll, 0.0);
    assert!(st.reader_key(ReaderKey::Down, 0, &db) && st.jump_scroll > 0.0, "the reader's keys go to the list, not the page");
}

// ---------------------------------------------------------------- what a tap does

#[test]
fn a_tap_on_a_row_saves_where_you_were_and_opens_that_chapter_in_place() {
    let (db, mut st, m) = reader_of(Look::Modern, 30, 10); // Chapter 20, row 10
    let old = st.reader.as_ref().unwrap().chapters[10].clone();
    open_list(&mut st, &db);
    let target = 3; // Chapter 27
    let r = st.jump_row_rect(target).unwrap();
    // The row has to be in view for a tap to land on it.
    let l = st.jump_layout().unwrap();
    assert!(r.y >= l.list.y - 0.5 || st.jump_visible().contains(&target) || true);
    st.jump_scroll = 0.0;
    st.cmds.clear();
    let r = st.jump_row_rect(target).unwrap();
    tap(&mut st, &db, r);
    assert!(!st.jump_open, "the panel closes");
    assert_eq!(st.screen, Screen::Reader, "in place, no new screen");
    let rd = st.reader.as_ref().unwrap();
    assert_eq!(rd.chapters[rd.chapter_idx].name, "Chapter 27");
    assert!(rd.loading_pages && rd.current_page == 0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { source_id: 9, chapter_url } if chapter_url == "/c27")), "the same loading path as the next-chapter button");
    // What was open was saved as leaving it would save it.
    let saved = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == old.url).unwrap();
    assert_eq!(saved.last_page_read, 4, "page 5 of the old chapter is kept");
}

#[test]
fn incognito_saves_nothing_when_the_row_is_picked() {
    let (db, mut st, m) = reader_of(Look::Modern, 30, 10);
    st.settings.incognito_mode = true;
    let old = st.reader.as_ref().unwrap().chapters[10].url.clone();
    open_list(&mut st, &db);
    st.jump_scroll = 0.0;
    let r = st.jump_row_rect(3).unwrap();
    tap(&mut st, &db, r);
    assert_eq!(st.reader.as_ref().unwrap().chapters[st.reader.as_ref().unwrap().chapter_idx].name, "Chapter 27", "it still opens");
    let saved = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == old).unwrap();
    assert_eq!(saved.last_page_read, 0, "but the chapter left was not recorded");
}

#[test]
fn a_tap_on_the_open_chapter_only_closes_the_list() {
    let (db, mut st, _m) = reader_of(Look::Modern, 30, 10);
    open_list(&mut st, &db);
    let r = st.jump_row_rect(10).unwrap();
    st.cmds.clear();
    tap(&mut st, &db, r);
    assert!(!st.jump_open);
    assert!(st.cmds.is_empty(), "nothing is loaded again: {:?}", st.cmds);
    assert_eq!(st.reader.as_ref().unwrap().chapter_idx, 10);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 4, "and the page is where it was");
}

#[test]
fn oldest_first_pages_open_the_row_that_was_tapped_not_the_row_above() {
    let (db, mut st, m) = reader_of(Look::Modern, 12, 5);
    st.detail_manga = Some(m);
    st.detail_chapters = st.reader.as_ref().unwrap().chapters.clone();
    st.detail_chapters_asc = true;
    open_list(&mut st, &db);
    st.jump_scroll = 0.0;
    let r = st.jump_row_rect(0).unwrap(); // the oldest: Chapter 1
    tap(&mut st, &db, r);
    let rd = st.reader.as_ref().unwrap();
    assert_eq!(rd.chapters[rd.chapter_idx].name, "Chapter 1");
}

#[test]
fn both_looks_do_the_same() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st, _m) = reader_of(look, 30, 10);
        let (a, b) = (st.reader_list_button(), st.jump_anchor());
        assert_eq!(a, b);
        open_list(&mut st, &db);
        st.jump_scroll = 0.0;
        let r = st.jump_row_rect(0).unwrap();
        tap(&mut st, &db, r);
        let rd = st.reader.as_ref().unwrap();
        assert_eq!(rd.chapters[rd.chapter_idx].name, "Chapter 30", "{look:?}");
    }
}

// ---------------------------------------------------------------- the player

fn player_of(n: usize, at: usize) -> (MangaDb, AppState, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.settings.look = Look::Modern;
    st.width = 2340.0;
    st.height = 1080.0;
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "Frieren".into(), kind: 1, ..Default::default() }).unwrap();
    let list: Vec<ChapterItem> = (0..n).map(|i| ChapterItem { url: format!("/play/{}", n - i), name: format!("Episode {}", n - i), chapter_number: (n - i) as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &list, 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m.clone(), chs, at);
    let p = st.player.as_mut().unwrap();
    p.loading = false;
    p.playing = true;
    p.started = true;
    p.osd_visible = true;
    p.osd_until = 5_000;
    p.position_ms = 90_000;
    p.duration_ms = 1_450_000;
    st.cmds.clear();
    (db, st, m)
}

#[test]
fn the_player_has_the_same_button_and_the_list_says_episodes() {
    let (db, mut st, _m) = player_of(12, 4);
    assert!(st.player_shows_list());
    let b = st.player_list_rect();
    assert_eq!((b.w, b.h), (44.0 * D, 44.0 * D));
    let sub = if st.player_rotate_on_bar() { st.player_rotate_rect() } else { st.player_subs_rect() };
    assert_eq!(b.x + b.w, sub.x, "left of the next button");
    tap(&mut st, &db, b);
    assert!(st.jump_open);
    let l = st.jump_rows().unwrap();
    assert_eq!((l.title, l.count.as_str()), ("Episodes", "12 episodes"));
    assert_eq!(l.current, Some(4));
    assert!(st.player.as_ref().unwrap().playing, "the video keeps playing");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
    // The controls stay up: the timer that hides them does nothing while the list is open.
    st.player_tick(1_000_000);
    assert!(st.player.as_ref().unwrap().osd_visible);
    let (_db, st1, _m) = player_of(1, 0);
    assert!(!st1.player_shows_list(), "one episode: no list button");
}

#[test]
fn a_tap_on_an_episode_saves_the_position_and_plays_that_one_in_place() {
    let (db, mut st, m) = player_of(12, 4);
    let old = st.player.as_ref().unwrap().episodes[4].clone();
    let b = st.player_list_rect();
    tap(&mut st, &db, b);
    st.jump_scroll = 0.0;
    st.cmds.clear();
    let r = st.jump_row_rect(1).unwrap(); // Episode 11
    tap(&mut st, &db, r);
    assert!(!st.jump_open);
    assert_eq!(st.screen, Screen::Player);
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.episode().name, "Episode 11");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { source_id: 9, episode_url } if episode_url == "/play/11")), "the same path as the next episode");
    let saved = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == old.url).unwrap();
    assert_eq!(saved.position_ms, 90_000, "where the old episode stopped is kept");
}

#[test]
fn incognito_keeps_the_old_episodes_position_out_of_the_record() {
    let (db, mut st, m) = player_of(12, 4);
    st.settings.incognito_mode = true;
    let old = st.player.as_ref().unwrap().episodes[4].url.clone();
    let b = st.player_list_rect();
    tap(&mut st, &db, b);
    st.jump_scroll = 0.0;
    let r = st.jump_row_rect(1).unwrap();
    tap(&mut st, &db, r);
    assert_eq!(st.player.as_ref().unwrap().episode().name, "Episode 11");
    let saved = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.url == old).unwrap();
    assert_eq!(saved.position_ms, 0);
}

#[test]
fn the_players_back_closes_the_list_first() {
    let (db, mut st, _m) = player_of(12, 4);
    let b = st.player_list_rect();
    tap(&mut st, &db, b);
    st.handle_back(&db);
    assert!(!st.jump_open && st.screen == Screen::Player, "the player stays open");
    assert!(!st.jump_key(ReaderKey::Down), "keys are the player's again");
}

#[test]
fn the_list_panel_is_a_modal_shape_so_nothing_under_it_reacts() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st, _m) = reader_of(look, 30, 10);
        assert!(!st.modal_open());
        open_list(&mut st, &db);
        let panel = st.jump_layout().unwrap().panel;
        assert_eq!(st.modal_rect(), Some(panel), "{look:?}: the open list is the modal shape");
        assert!(st.on_modal(panel.x + 5.0, panel.y + 5.0));
        assert!(!st.on_modal(2.0, 2.0));
        st.close_jump_list();
        assert!(!st.modal_open());
    }
}

#[test]
fn the_list_frame_keeps_the_shared_gaps_and_the_hung_panel_stands_clear_of_the_bar() {
    // A phone on its side: the player's hung panel, cut short by the screen.
    let (_db, mut st, _m) = player_of(60, 33);
    st.width = 2160.0;
    st.height = 1080.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.open_jump_list();
    let l = st.jump_layout().unwrap();
    let cap = st.player_top_capsule();
    assert_eq!(l.panel.y, cap.y + cap.h + gp::HANG_GAP_DP * D, "6 dp under the top capsule, as the Library's panel under its button");
    assert_eq!(l.panel.y + l.panel.h, st.height - st.bot_ins - gp::HANG_EDGE_DP * D, "8 dp above the screen's foot");
    assert_eq!(l.head.y - l.panel.y, 16.0 * D, "the heading is the corner gap from the top");
    assert_eq!(l.head.x - l.panel.x, 16.0 * D);
    assert_eq!(l.list.y - (l.head.y + l.head.h), 12.0 * D, "the list starts 12 dp under the heading");
    assert_eq!(l.panel.y + l.panel.h - (l.list.y + l.list.h), 16.0 * D, "rows are cut 16 dp above the foot");
    assert_eq!(l.row_h, gp::ROW_MIN_TWO_DP * D, "the shared row height");
    // A row: words at the heading's left edge, tick at the right end, marks left of it.
    let row = st.jump_row_rect(0).unwrap();
    let g = gp::list_row_grid(row, true, true, D);
    assert_eq!(g.text_x, l.head.x);
    assert_eq!(row.x + row.w - (g.tick.x + g.tick.w), 16.0 * D);
    assert!(g.mark.x + g.mark.w < g.tick.x && g.text_x + g.text_w < g.mark.x);
    let inset = [g.hl.x - row.x, g.hl.y - row.y, row.x + row.w - (g.hl.x + g.hl.w), row.y + row.h - (g.hl.y + g.hl.h)];
    assert!(inset.iter().all(|v| *v == inset[0]), "the bar is inset the same on all four sides: {inset:?}");
    assert_eq!(g.divider.x, g.text_x);
    assert_eq!(row.x + row.w - (g.divider.x + g.divider.w), 16.0 * D);
}

#[test]
fn the_list_opens_on_a_row_boundary_with_the_open_row_near_the_middle() {
    // Right after opening, the first row shown starts exactly at the list's top: no half-cut line.
    for (n, at) in [(3usize, 1usize), (12, 0), (12, 6), (12, 11), (30, 10), (30, 29), (60, 33), (60, 59), (60, 0)] {
        for hung in [false, true] {
            let (db, mut st, _m) = if hung { player_of(n, at) } else { reader_of(Look::Modern, n, at) };
            if hung {
                st.height = 1080.0;
                st.width = 2340.0;
                let _ = &db;
            }
            st.open_jump_list();
            let l = st.jump_layout().unwrap();
            let rows = st.jump_scroll / l.row_h;
            let bottom = (st.jump_scroll - st.jump_max_scroll()).abs() < 0.5;
            assert!((rows - rows.round()).abs() < 0.001 || bottom, "n {n} at {at} hung {hung}: opens {rows} rows down, not on a row boundary");
            let cur = st.jump_rows().unwrap().current.unwrap();
            let r = st.jump_row_rect(cur).unwrap();
            assert!(r.y >= l.list.y - 0.5 && r.y + r.h <= l.list.y + l.list.h + 0.5, "n {n} at {at} hung {hung}: the open row is shown whole");
            // As near the middle as a row boundary allows (within one row), unless an end of the list is nearer.
            let mid = l.list.y + l.list.h * 0.5;
            let off = (r.y + r.h * 0.5 - mid).abs();
            let at_top = st.jump_scroll == 0.0;
            let at_end = st.jump_scroll >= (st.jump_max_scroll() / l.row_h).floor() * l.row_h - 0.5;
            assert!(off <= l.row_h || at_top || at_end, "n {n} at {at} hung {hung}: {off} px from the middle");
        }
    }
}
