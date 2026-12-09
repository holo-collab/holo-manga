//! A chapter read from the Updates page (or anywhere else) must show as Read in the Updates rows
//! the moment the person is back on them: no check, look change or restart needed.

use super::*;

const NOW: i64 = 1_700_000_000_000;

/// Three library titles of `kind`, one chapter each fetched today, on the Updates tab.
fn updates_page(look: Look, kind: i32) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.media_kind = if kind == 1 { MediaKind::Anime } else { MediaKind::Manga };
    st.width = 1080.0;
    st.height = 2160.0;
    st.clock_ms = NOW as u64;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Sample Title".into(), in_library: true, kind, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=1).rev().map(|n| ChapterItem { url: format!("/m/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, NOW - 3_600_000).unwrap();
    for n in 2..=3 {
        let t = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/t{n}"), title: format!("Other {n}"), in_library: true, kind, ..Default::default() }).unwrap();
        db.sync_chapters(t.id, &[ChapterItem { url: format!("/t{n}/1"), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() }], NOW - 3_600_000 * n as i64).unwrap();
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.media_kind = if kind == 1 { MediaKind::Anime } else { MediaKind::Manga };
    st.updates = db.list_updates(120, kind).unwrap();
    st.updates_checked_ms = NOW - 3 * 60_000;
    st.screen = Screen::Main(MainTab::Updates);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

/// Where the row of `title` is on the screen: a point on its words.
fn row_point(st: &AppState, title: &str) -> (f32, f32) {
    let i = st.updates.iter().position(|u| u.manga_title == title).unwrap();
    let top = st.page_top() + st.updates_banner_h();
    let c = st.updates_cells(0.0).into_iter().find(|c| c.row == UpdatesRow::Item(i)).unwrap();
    (c.x + 200.0 * st.density, top + c.y - st.scroll_y + c.h * 0.5)
}

fn row<'a>(st: &'a AppState, title: &str) -> &'a UpdateEntry {
    st.updates.iter().find(|u| u.manga_title == title).unwrap()
}

/// Opens the title's chapter from its Updates row and reads to the last page, as the reader does.
fn read_to_the_end(st: &mut AppState, db: &MangaDb, title: &str) {
    let (x, y) = row_point(st, title);
    st.updates_tap(x, y, db);
    assert_eq!(st.screen, Screen::Reader, "the row opens the reader");
    let r = st.reader.as_ref().unwrap();
    let (src, url) = (r.manga.source_id, r.chapters[r.chapter_idx].url.clone());
    let pages = (0..3).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(src, &url, pages, None, 1, db);
    for _ in 0..3 {
        st.reader_step_page(1, 0, db);
    }
}

#[test]
fn a_chapter_read_from_the_updates_row_says_read_when_back_in_both_looks() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = updates_page(look, 0);
        assert!(!row(&st, "Sample Title").read);
        read_to_the_end(&mut st, &db, "Sample Title");
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::Main(MainTab::Updates), "{look:?}: back on Updates");
        assert!(row(&st, "Sample Title").read, "{look:?}: the row is read, no reload");
        let i = st.updates.iter().position(|u| u.manga_title == "Sample Title").unwrap();
        assert!(st.updates_summary(i).ends_with("Read"), "{look:?}: {}", st.updates_summary(i));
        assert!(!row(&st, "Other 2").read, "{look:?}: the other rows stay unread");
    }
}

#[test]
fn the_same_while_an_update_check_is_running() {
    let (db, mut st) = updates_page(Look::Modern, 0);
    st.queue_library_sync();
    assert!(st.lib_sync.is_some(), "a check is running");
    read_to_the_end(&mut st, &db, "Sample Title");
    st.handle_back(&db);
    assert!(row(&st, "Sample Title").read, "the row is read while the check runs");
    // The check ends and reads the lists again: the row stays read.
    st.update_errors.clear();
    let ask = st.cmds.iter().find_map(|c| match c {
        AppCmd::ReadLibrary(a) => Some(a.clone()),
        _ => None,
    });
    if let Some(a) = ask {
        let read = crate::ui::read_library(&db, &a);
        st.on_library_read(read);
    }
    assert!(row(&st, "Sample Title").read, "after the check's own read");
}

#[test]
fn an_episode_watched_from_the_updates_row_says_watched_when_back() {
    let (db, mut st) = updates_page(Look::Modern, 1);
    let (x, y) = row_point(&st, "Sample Title");
    st.updates_tap(x, y, &db);
    assert!(st.player.is_some(), "the row opens the player");
    {
        let p = st.player.as_mut().unwrap();
        p.started = true;
        p.duration_ms = 100_000;
        p.position_ms = 99_000;
    }
    st.player_progress(&db, true);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
    assert!(row(&st, "Sample Title").read, "the episode row is watched, no reload");
    let i = st.updates.iter().position(|u| u.manga_title == "Sample Title").unwrap();
    assert!(st.updates_summary(i).ends_with("Watched"), "{}", st.updates_summary(i));
}

#[test]
fn a_chapter_read_from_the_title_page_shows_read_on_the_updates_tab() {
    let (db, mut st) = updates_page(Look::Modern, 0);
    let m = db.get_manga_by_source_url(5, "/m").unwrap().unwrap();
    st.open_manga_detail(m.clone(), &db);
    let chs = db.list_chapters(m.id).unwrap();
    db.set_chapters_read(&[chs[0].id], true).unwrap();
    st.enter_main_tab(MainTab::Updates, &db, ui_tabs::TabEntry::Press, None);
    assert!(row(&st, "Sample Title").read || st.updates.iter().filter(|u| u.manga_url == "/m").all(|u| u.read || u.chapter_id != chs[0].id));
    let u = st.updates.iter().find(|u| u.chapter_id == chs[0].id).unwrap();
    assert!(u.read, "the Updates tab reads the list again when entered");
}

#[test]
fn the_same_when_the_host_reads_the_lists_on_its_own_thread() {
    let (db, mut st) = updates_page(Look::Modern, 0);
    st.check_writes_elsewhere = true;
    read_to_the_end(&mut st, &db, "Sample Title");
    assert!(row(&st, "Sample Title").read, "the row turns read as the last page is reached");
    st.handle_back(&db);
    assert!(row(&st, "Sample Title").read, "and stays read before the host's read comes back");
    // The host's read (made after the marks were saved) agrees.
    let ask = st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::ReadLibrary(a) => Some(a.clone()),
        _ => None,
    });
    if let Some(a) = ask {
        st.on_library_read(crate::ui::read_library(&db, &a));
    }
    assert!(row(&st, "Sample Title").read);
}

#[test]
fn marking_a_title_read_from_its_page_opened_from_updates_shows_when_back() {
    let (db, mut st) = updates_page(Look::Modern, 0);
    let m = db.get_manga_by_source_url(5, "/m").unwrap().unwrap();
    st.open_manga_detail(m, &db);
    st.mark_all_chapters_read(&db);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
    assert!(row(&st, "Sample Title").read, "the row is read after Mark all read on its page");
}

/// The library badge of "Sample Title" and whether History has it.
fn badge_and_history(st: &AppState) -> (i32, bool) {
    let badge = st.library.iter().find(|m| m.title == "Sample Title").map_or(-1, |m| m.unread_count);
    (badge, st.history.iter().any(|h| h.manga_title == "Sample Title"))
}

#[test]
fn history_and_the_library_badge_follow_a_chapter_read_too_even_during_a_check() {
    for check in [false, true] {
        let (db, mut st) = updates_page(Look::Modern, 0);
        assert_eq!(badge_and_history(&st), (1, false), "before");
        if check {
            st.queue_library_sync();
            assert!(st.lib_sync.is_some());
        }
        read_to_the_end(&mut st, &db, "Sample Title");
        st.handle_back(&db);
        assert_eq!(badge_and_history(&st), (0, true), "check running {check}: badge gone, History has it");
    }
}

#[test]
fn a_host_read_asked_before_the_chapter_was_read_does_not_bring_the_old_marks_back() {
    let (db, mut st) = updates_page(Look::Modern, 0);
    st.check_writes_elsewhere = true;
    st.queue_library_sync();
    // A read of the lists goes out (the check's own), then the chapter is read, then the old answer arrives.
    st.ask_library_read(true);
    let old = st.cmds.iter().find_map(|c| match c {
        AppCmd::ReadLibrary(a) => Some(a.clone()),
        _ => None,
    });
    let stale = crate::ui::read_library(&db, &old.expect("a read was asked"));
    read_to_the_end(&mut st, &db, "Sample Title");
    st.handle_back(&db);
    st.on_library_read(stale);
    assert!(row(&st, "Sample Title").read, "the answer that predates the reading does not undo it");
    // And the read asked again meanwhile settles on the real marks.
    let again = st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::ReadLibrary(a) => Some(a.clone()),
        _ => None,
    });
    if let Some(a) = again {
        st.on_library_read(crate::ui::read_library(&db, &a));
    }
    assert!(row(&st, "Sample Title").read);
    assert_eq!(badge_and_history(&st).0, 0);
}
