//! The block on screenshots follows the screen: on for the private library and for a
//! private title's page, reading and playing, off everywhere else, whichever way the screen
//! was reached. (Windows' own capture can't be tried here: these check what the app asks.)

use super::player_tests::{anime_state, open_episode};
use super::*;

/// The block as the window would have it after a turn's requests.
fn host_after(st: &mut AppState, was: bool) -> bool {
    st.take_cmds().into_iter().fold(was, |on, c| if let AppCmd::SetSecureScreen(v) = c { v } else { on })
}

/// A title in the private library and one that is not, both with two episodes.
fn world() -> (MangaDb, AppState, MangaItem, MangaItem) {
    let (db, mut st, plain) = anime_state();
    let secret = db.upsert_manga(&MangaItem { source_id: 9, url: "/s".into(), title: "Secret".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(
        secret.id,
        &[ChapterItem { url: "/s/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() }],
        1,
    )
    .unwrap();
    db.set_manga_private(secret.id, true, true).unwrap();
    let secret = db.get_manga_by_id(secret.id).unwrap().unwrap();
    st.settings.look = Look::Modern;
    st.private_unlocked = true;
    st.cmds.clear();
    (db, st, plain, secret)
}

fn in_step(st: &AppState, what: &str) {
    assert_eq!(st.last_secure_screen, st.should_secure_screen(), "{what}: the block is out of step with {:?}", st.screen);
}

#[test]
fn a_private_title_is_blocked_on_its_page_and_while_playing_and_a_plain_one_is_not() {
    let (db, mut st, plain, secret) = world();
    st.open_manga_detail(plain.clone(), &db);
    in_step(&st, "plain title page");
    assert!(!st.last_secure_screen);
    st.handle_back(&db);
    st.open_manga_detail(secret.clone(), &db);
    in_step(&st, "private title page");
    assert!(st.last_secure_screen, "private page");
    let chs = db.list_chapters(secret.id).unwrap();
    st.open_player(secret.clone(), chs, 0);
    in_step(&st, "private title playing");
    assert!(st.last_secure_screen, "playing a private title");
    st.close_player(&db);
    in_step(&st, "back from the private player");
    assert!(st.last_secure_screen);
    st.handle_back(&db);
    in_step(&st, "back from the private page");
    assert!(!st.last_secure_screen, "left on after leaving the private page");
}

#[test]
fn playing_a_plain_title_after_a_private_one_is_not_blocked() {
    let (db, mut st, plain, secret) = world();
    st.open_manga_detail(secret, &db);
    assert!(st.last_secure_screen);
    // The title page of a plain title, reached from the private one's page (a related title
    // or a search): the block follows the page now showing.
    st.open_manga_detail(plain.clone(), &db);
    in_step(&st, "plain page over a private one");
    assert!(!st.last_secure_screen, "a plain title page is blocked after a private one");
    let chs = db.list_chapters(plain.id).unwrap();
    st.open_player(plain, chs, 0);
    in_step(&st, "plain title playing");
    assert!(!st.last_secure_screen);
    st.close_player(&db);
    in_step(&st, "plain title closed");
}

#[test]
fn reading_a_private_title_is_blocked_and_closing_the_reader_follows_the_page() {
    let (db, mut st, plain, secret) = world();
    st.open_manga_detail(secret.clone(), &db);
    open_episode(&mut st, &db, &secret, 0);
    in_step(&st, "private reader");
    assert!(st.last_secure_screen);
    st.handle_back(&db);
    in_step(&st, "reader closed");
    st.handle_back(&db);
    assert!(!st.last_secure_screen);
    // Incognito does not make a plain title private, nor the reverse.
    st.settings.incognito_mode = true;
    st.open_manga_detail(plain.clone(), &db);
    open_episode(&mut st, &db, &plain, 0);
    in_step(&st, "plain reader in incognito");
    assert!(!st.last_secure_screen);
}

#[test]
fn moving_a_title_in_or_out_of_the_private_library_changes_the_block_at_once() {
    let (db, mut st, plain, _secret) = world();
    st.open_manga_detail(plain, &db);
    st.apply_toggle_detail_private(&db);
    in_step(&st, "moved in");
    assert!(st.last_secure_screen, "a title just moved in is on show");
    st.apply_toggle_detail_private(&db);
    in_step(&st, "moved out");
    assert!(!st.last_secure_screen, "left on after the title moved out");
}

#[test]
fn a_title_that_turns_private_or_plain_under_an_open_page_is_followed() {
    let (db, mut st, plain, _secret) = world();
    st.open_manga_detail(plain.clone(), &db);
    // A restored backup (or another window) marks the open title private.
    db.set_manga_private(plain.id, true, true).unwrap();
    st.on_manga_details_loaded(plain.clone(), None, &db);
    in_step(&st, "turned private");
    assert!(st.last_secure_screen);
    db.set_manga_private(plain.id, false, false).unwrap();
    st.on_manga_details_loaded(plain, None, &db);
    in_step(&st, "turned plain");
    assert!(!st.last_secure_screen);
}

#[test]
fn locking_the_private_library_ends_a_private_video_and_the_block() {
    let (db, mut st, _plain, secret) = world();
    st.open_manga_detail(secret.clone(), &db);
    let chs = db.list_chapters(secret.id).unwrap();
    st.open_player(secret, chs, 0);
    assert!(st.last_secure_screen);
    st.cmds.clear();
    st.lock_private_library(&db);
    assert!(st.player.is_none(), "the private video goes on playing after the lock");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::StopPlayer)));
    in_step(&st, "locked");
    assert!(!st.last_secure_screen);
}

#[test]
fn switching_tabs_away_from_private_pages_lifts_the_block() {
    let (db, mut st, _plain, secret) = world();
    st.open_manga_detail(secret, &db);
    assert!(st.last_secure_screen);
    st.switch_main_tab(MainTab::History, &db);
    in_step(&st, "tab switch");
    assert!(!st.last_secure_screen);
}

#[test]
fn the_turns_request_check_catches_a_screen_changed_any_way_and_sends_only_changes() {
    let (db, mut st, plain, secret) = world();
    let mut on = false;
    // A screen set directly, as a path nobody thought of would.
    st.open_manga_detail(secret, &db);
    st.screen = Screen::Main(MainTab::Library);
    st.last_secure_screen = true;
    on = host_after(&mut st, on);
    assert!(!on, "the window was left blocked on a library page");
    // Nothing changed: nothing is sent.
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::SetSecureScreen(_))));
    // The private settings page and the Library under its Private chip are both blocked.
    st.screen = Screen::PrivateLibrary;
    on = host_after(&mut st, on);
    assert!(on, "the settings page stays blocked");
    st.screen = Screen::Main(MainTab::Library);
    st.private_unlocked = true;
    st.private_vault_exists = true;
    st.private_chip = true;
    on = host_after(&mut st, on);
    assert!(on, "the private covers are blocked from screenshots");
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::SetSecureScreen(_))), "sent again with no change");
    st.private_chip = false;
    st.screen = Screen::Main(MainTab::Library);
    st.detail_manga = Some(plain);
    on = host_after(&mut st, on);
    assert!(!on);
}

#[test]
fn the_log_names_the_screen() {
    let (db, mut st, plain, secret) = world();
    st.open_manga_detail(plain, &db);
    assert_eq!(st.secure_reason(), "the title page is not private");
    st.handle_back(&db);
    st.open_manga_detail(secret, &db);
    assert_eq!(st.secure_reason(), "a private title is open");
    st.screen = Screen::PrivateLibrary;
    assert_eq!(st.secure_reason(), "the private library is open");
    st.screen = Screen::Main(MainTab::Library);
    st.private_unlocked = true;
    st.private_vault_exists = true;
    st.private_chip = true;
    assert_eq!(st.secure_reason(), "the private library is open");
}
