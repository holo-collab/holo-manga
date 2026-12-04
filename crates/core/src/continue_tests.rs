//! The "Continue reading" row at the top of a wide Library: the last few series read, each
//! saying where it carries on, one click to carry on.

use super::*;

/// A computer-sized Library with three series (A, B, C), each with chapters 1-4.
fn library(desktop: bool) -> (MangaDb, AppState, Vec<MangaItem>) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if desktop { 1.5 } else { 3.0 });
    st.desktop = desktop;
    if desktop {
        st.width = 1280.0 * 1.5;
        st.height = 820.0 * 1.5;
    } else {
        st.width = 1080.0;
        st.height = 2400.0;
    }
    let mut out = Vec::new();
    for t in ["A", "B", "C"] {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: format!("/{t}"), title: t.into(), in_library: true, ..Default::default() })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=4)
            .rev()
            .map(|n| ChapterItem { url: format!("/{t}/{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        out.push(m);
    }
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    (db, st, out)
}

fn read(db: &MangaDb, m: &MangaItem, ch: &str, page: i32, done: bool, at: i64) {
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == ch).unwrap();
    db.update_chapter_progress(c.id, m.id, page, 20, done, at, true).unwrap();
}

fn titles(st: &AppState) -> Vec<(String, String)> {
    st.continue_items.iter().map(|c| (c.title.clone(), c.label.clone())).collect()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

#[test]
fn the_last_series_read_come_first_with_where_they_carry_on() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    read(&db, &ms[1], "Ch 1", 19, true, 20);
    read(&db, &ms[2], "Ch 3", 0, false, 5);
    st.reload_library(&db);
    assert!(st.shows_continue_row());
    assert_eq!(
        titles(&st),
        [("B".into(), "Next: Ch 2".into()), ("A".into(), "Ch 2 · page 5".into()), ("C".into(), "Ch 3".into())]
    );
}

#[test]
fn a_series_read_to_the_end_is_left_out() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 4", 19, true, 10);
    read(&db, &ms[1], "Ch 1", 3, false, 5);
    st.reload_library(&db);
    assert_eq!(titles(&st), [("B".into(), "Ch 1 · page 4".into())]);
}

#[test]
fn a_click_carries_on_where_it_says() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[1], "Ch 1", 19, true, 20);
    st.reload_library(&db);
    let card = st.continue_cards()[0];
    tap(&mut st, &db, card, 1000);
    assert_eq!(st.screen, Screen::Reader);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.manga.title, "B");
    assert_eq!(r.chapter().unwrap().name, "Ch 2");
}

#[test]
fn the_covers_below_move_down_and_still_open() {
    let (db, mut st, ms) = library(true);
    let before = st.library_grid_top();
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    let after = st.library_grid_top();
    assert!(after > before + 60.0, "room for the row: {before} -> {after}");
    let comfortable = st.settings.library_display == LibraryDisplay::ComfortableGrid;
    let first = st.grid_card_rect(0, after, comfortable);
    tap(&mut st, &db, first, 1000);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn not_on_a_narrow_phone_or_while_searching() {
    let (db, mut st, ms) = library(false);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    assert!(!st.shows_continue_row(), "a phone has History one tap away");
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.library_query = "zz".into();
    assert!(!st.shows_continue_row());
}

#[test]
fn the_cover_wash_is_only_drawn_with_desktop_glass() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    assert!(st.cover_wash_wanted(), "desktop, Modern, glass on");
    assert_eq!(st.cover_wash_key(), Some("wash:dark:cov:5:/A"), "taken from the newest Continue title");

    st.settings.frosted_glass = false;
    assert!(!st.cover_wash_wanted(), "glass off");
    assert_eq!(st.cover_wash_key(), None);
    st.settings.frosted_glass = true;
    st.settings.look = Look::Classic;
    assert!(!st.cover_wash_wanted(), "Classic");
    st.settings.look = Look::Modern;
    st.screen = Screen::Reader;
    assert!(!st.cover_wash_wanted(), "only on the main screens");
    st.screen = Screen::Main(MainTab::Library);

    st.continue_items.clear();
    assert!(!st.cover_wash_wanted(), "no Continue cover: nothing extra");
    st.reload_library(&db);

    st.continue_items[0].manga.is_private = true;
    assert!(!st.cover_wash_wanted(), "a private title never washes the window");
    st.reload_library(&db);

    let (db, mut phone, ms) = library(false);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    phone.reload_library(&db);
    phone.settings.look = Look::Modern;
    phone.settings.frosted_glass = true;
    assert!(!phone.cover_wash_wanted(), "never on the phone");
}

#[test]
fn the_wash_asks_for_the_cover_once_and_follows_the_title() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    st.continue_items[0].manga.thumbnail_url = "https://c/a.png".into();
    st.cmds.clear();
    st.request_cover_wash();
    st.request_cover_wash();
    let asked: Vec<_> = st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchCoverImage { cover_key, .. } if cover_key == "wash:dark:cov:5:/A")).collect();
    assert_eq!(asked.len(), 1, "asked once while the answer is on its way");
    read(&db, &ms[1], "Ch 1", 3, false, 50);
    st.reload_library(&db);
    assert_eq!(st.cover_wash_key(), Some("wash:dark:cov:5:/B"), "a new Continue title gets its own wash");
}

#[test]
fn a_pending_or_failed_wash_is_not_asked_for_again_every_frame() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    st.continue_items[0].manga.thumbnail_url = "https://c/a.png".into();
    let asks = |st: &AppState| st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchCoverImage { cover_key, .. } if cover_key.starts_with("wash:"))).count();
    st.cmds.clear();
    for _ in 0..50 {
        st.request_cover_wash();
    }
    assert_eq!(asks(&st), 1, "one ask for fifty frames while the answer is pending");
    st.on_cover_result("wash:dark:cov:5:/A", false);
    for _ in 0..50 {
        st.request_cover_wash();
    }
    assert_eq!(asks(&st), 1, "a failure waits for its retry time");
    st.clock_ms += 31_000;
    st.request_cover_wash();
    assert_eq!(asks(&st), 2, "and asks again once that time is up");
}

#[test]
fn the_wash_follows_the_dark_or_light_look() {
    let (db, mut st, ms) = library(true);
    read(&db, &ms[0], "Ch 2", 4, false, 10);
    st.reload_library(&db);
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = ThemeMode::Dark;
    assert_eq!(st.cover_wash_key(), Some("wash:dark:cov:5:/A"));
    st.settings.theme_mode = ThemeMode::Light;
    assert_eq!(st.cover_wash_key(), Some("wash:light:cov:5:/A"));
}
