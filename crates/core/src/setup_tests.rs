//! The first-start guide: its pages, their order, and where it is left.

use super::*;

fn fresh() -> (AppState, MangaDb) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.show_setup_if_needed();
    (st, db)
}

fn page(st: &AppState) -> SetupPage {
    match &st.screen {
        Screen::Setup(p) => *p,
        other => panic!("not in the guide: {other:?}"),
    }
}

#[test]
fn a_fresh_start_opens_the_guide() {
    let (st, _db) = fresh();
    assert!(!st.settings.setup_done);
    assert_eq!(page(&st), SetupPage::Welcome);
    assert!(st.back_stack.is_empty());
}

#[test]
fn an_existing_user_never_sees_the_guide() {
    let mut db = MangaDb::open_in_memory().unwrap();
    db.add_repo("https://example.org/index.min.json", "Example").unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.show_setup_if_needed();
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let _ = &mut db;
}

#[test]
fn next_and_back_walk_the_pages_in_order() {
    let (mut st, db) = fresh();
    for want in [SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        st.setup_next(&db);
        assert_eq!(page(&st), want);
    }
    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Done);
    for want in [SetupPage::Languages, SetupPage::Lists, SetupPage::Storage, SetupPage::Welcome] {
        st.setup_back(&db);
        assert_eq!(page(&st), want);
    }
}

#[test]
fn skip_moves_on_without_changing_anything() {
    let (mut st, db) = fresh();
    st.setup_skip(&db);
    assert_eq!(page(&st), SetupPage::Welcome, "Welcome has no Skip");
    st.setup_next(&db);
    let before = st.settings.clone();
    for want in [SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        st.setup_skip(&db);
        assert_eq!(page(&st), want);
    }
    st.setup_skip(&db);
    assert_eq!(page(&st), SetupPage::Done, "Done has Finish, not Skip");
    let mut after = st.settings.clone();
    after.setup_page = before.setup_page;
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
    assert!(!st.settings.setup_done);
}

#[test]
fn the_guide_resumes_where_it_was_left() {
    let (mut st, db) = fresh();
    st.setup_next(&db);
    st.setup_next(&db);
    assert_eq!(db.load_settings().setup_page, 2);
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    again.show_setup_if_needed();
    assert_eq!(page(&again), SetupPage::Lists);
}

#[test]
fn a_restore_from_welcome_jumps_to_languages() {
    let dir = std::env::temp_dir().join(format!("holo-setup-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("b.tachibk");
    let (mut st, mut db) = fresh();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    assert!(st.create_backup(&db, &file, false));
    st.setup_restore();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: false })));
    st.restore_backup(&mut db, &file, false);
    assert_eq!(page(&st), SetupPage::Languages);
    assert_eq!(db.load_settings().setup_page, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_restore_stays_on_welcome() {
    let (mut st, mut db) = fresh();
    st.restore_backup(&mut db, std::path::Path::new("/no/such/file.tachibk"), false);
    assert_eq!(page(&st), SetupPage::Welcome);
}

#[test]
fn finishing_lands_on_browse_and_never_shows_the_guide_again() {
    let (mut st, db) = fresh();
    for _ in 0..4 {
        st.setup_next(&db);
    }
    st.setup_finish(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert!(st.back_stack.is_empty());
    assert!(db.load_settings().setup_done);
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    again.show_setup_if_needed();
    assert_eq!(again.screen, Screen::Main(MainTab::Library));
}

#[test]
fn run_setup_again_starts_at_welcome() {
    let (mut st, db) = fresh();
    for _ in 0..4 {
        st.setup_next(&db);
    }
    st.setup_finish(&db);
    st.rerun_setup(&db);
    assert_eq!(page(&st), SetupPage::Welcome);
    assert!(st.settings.setup_done, "running it again does not turn the first-run state back on");
}

#[test]
fn back_on_welcome_leaves_the_app() {
    let (mut st, db) = fresh();
    st.handle_back(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)));
    assert_eq!(page(&st), SetupPage::Welcome);
}

#[test]
fn back_on_a_later_page_goes_one_page_back() {
    let (mut st, db) = fresh();
    st.setup_next(&db);
    st.setup_next(&db);
    st.handle_back(&db);
    assert_eq!(page(&st), SetupPage::Storage);
}

#[test]
fn back_on_welcome_after_run_again_returns_to_settings() {
    let (mut st, db) = fresh();
    st.setup_finish(&db);
    st.push_screen(Screen::Settings);
    st.rerun_setup(&db);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Settings);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)));
}
