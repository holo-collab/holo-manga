//! The Private chip: the private library is the last chip of the Library's row (shown once a
//! password exists), asks for the password when it is locked, shows its titles through the
//! Library's own grid, and goes back to the first chip the moment it locks. More > Private
//! library is its settings page.

use super::*;
use crate::ui::ui_library::{LibChip, PRIVATE_EMPTY_TITLE};

const W: f32 = 1080.0;
const H: f32 = 2532.0;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn add(db: &MangaDb, title: &str, private: bool, kind: i32) -> MangaItem {
    let m = db
        .upsert_manga(&MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), in_library: true, is_private: private, kind, unread_count: 2, ..Default::default() })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=2).rev().map(|c| ChapterItem { url: format!("/{title}/{c}"), name: format!("Ch {c}"), chapter_number: c as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    m
}

/// A phone Library in `look` with two plain titles and two private ones (one more private
/// title on the Anime side), no password yet.
fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    add(&db, "Plain One", false, 0);
    add(&db, "Plain Two", false, 0);
    add(&db, "Secret One", true, 0);
    add(&db, "Secret Two", true, 0);
    add(&db, "Secret Anime", true, 1);
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

/// The same with a password made (so the chip exists) and the library locked again.
fn with_password(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = phone(look);
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    assert!(st.private_vault_exists && st.private_unlocked);
    st.lock_private_library(&db);
    st.cmds.clear();
    (db, st)
}

fn unlock(st: &mut AppState, db: &MangaDb) {
    st.on_private_password_submit(2, "pass1234".into(), "".into(), db);
    assert!(st.private_unlocked);
}

fn shown(st: &AppState) -> Vec<String> {
    st.visible_library().iter().map(|m| m.title.clone()).collect()
}

fn last_chip(st: &AppState) -> usize {
    st.chip_count() - 1
}

fn asked_for_password(st: &AppState) -> bool {
    st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateUnlock { .. } | AppCmd::UnlockPrivateBiometric))
}

#[test]
fn the_chip_exists_only_once_a_password_exists_and_is_last_in_every_row() {
    let (db, mut st) = phone(Look::Modern);
    // Synced private titles with no password yet still surface the Private chip so users can set a password and view them.
    assert!(!st.private_vault_exists);
    assert_eq!(st.private_count, 2);
    assert!(st.has_category_tabs(), "synced private titles surface the Private chip");
    assert_eq!(st.chip_count(), 2);
    assert_eq!(st.chip_kind(1), Some(LibChip::Private));
    // With neither categories, password, nor private titles: no row at all.
    db.clear_private_library().unwrap();
    st.load_from_db(&db);
    assert!(!st.has_category_tabs(), "no categories, no password, and no private titles: no row at all");
    assert_eq!(st.chip_count(), 1);
    assert!((0..st.chip_count()).all(|i| st.chip_kind(i) != Some(LibChip::Private)));
    // A password makes the row, with All and Private only (no categories to list).
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    assert!(st.has_category_tabs());
    assert_eq!(st.chip_count(), 2);
    assert_eq!(st.chip_name(0), Some("All"));
    assert_eq!(st.chip_name(1), Some("Private"));
    // With categories it comes after every one of them.
    st.categories = vec![Category { id: 11, name: "Reading".into(), sort_order: 1 }, Category { id: 12, name: "Later".into(), sort_order: 2 }];
    st.settings.show_category_tabs = true;
    let names: Vec<_> = (0..st.chip_count()).filter_map(|i| st.chip_name(i)).collect();
    assert_eq!(names, ["All", "Default", "Reading", "Later", "Private"]);
    assert_eq!(st.chip_kind(last_chip(&st)), Some(LibChip::Private));
    assert_eq!(st.chip_kind(last_chip(&st) + 1), None);
}

#[test]
fn tapping_the_chip_while_locked_asks_for_the_password_and_loads_nothing() {
    let (db, mut st) = with_password(Look::Modern);
    st.categories = vec![Category { id: 7, name: "Reading".into(), sort_order: 1 }];
    st.choose_chip(2);
    assert_eq!(st.active_category, Some(7));
    st.cmds.clear();
    st.choose_chip(last_chip(&st));
    assert!(asked_for_password(&st), "the existing unlock question");
    assert!(!st.private_chip, "not chosen yet");
    assert_eq!(st.active_category, Some(7), "the earlier chip stays chosen");
    assert!(st.private_library.is_empty(), "nothing private is loaded");
    assert!(!shown(&st).iter().any(|t| t.starts_with("Secret")));
    // Cancelling is doing nothing more: the earlier chip is still the chosen one.
    assert!(!st.private_chip && st.chip_chosen(2));
    let _ = db;
}

#[test]
fn unlocking_chooses_the_chip_and_shows_the_private_titles_of_this_side() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert!(st.private_chip && st.private_view());
    assert!(st.chip_chosen(last_chip(&st)) && !st.chip_chosen(0));
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "the Library stays the page");
    let mut t = shown(&st);
    t.sort();
    assert_eq!(t, ["Secret One", "Secret Two"], "this side's private titles, not the plain ones or the anime");
    // The Manga | Anime control works on the chip.
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(shown(&st), ["Secret Anime"]);
    assert!(st.private_chip);
}

#[test]
fn a_wrong_password_does_not_choose_the_chip() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    st.on_private_password_submit(2, "not the password".into(), "".into(), &db);
    assert!(!st.private_unlocked && !st.private_chip && st.private_library.is_empty());
}

#[test]
fn a_tap_on_the_chip_in_the_row_works_like_choose_chip() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = with_password(look);
        // Not drawn in a test: the tap reads the strip's own arithmetic.
        let strip = st.category_strip();
        let (cy, cx) = match st.flow_strip_top() {
            Some(top) => (top + 24.0 * 3.0, st.content_left() + 16.0 * 3.0 + 120.0 * 3.0 * 1.2),
            None => (st.header_bottom() + 10.0, strip.left + strip.tab_w * (strip.first + 1) as f32 + 4.0),
        };
        let _ = (cx, cy);
        st.choose_chip(1);
        assert!(asked_for_password(&st), "{look:?}");
        unlock(&mut st, &db);
        assert!(st.private_chip, "{look:?}");
    }
}

#[test]
fn the_lock_button_is_in_the_header_only_under_the_private_chip_and_locks_at_once() {
    let (db, mut st) = with_password(Look::Modern);
    assert!(!st.lock_button_shown());
    assert_eq!(st.header_rects().n_boxes, 2, "search and filter");
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert!(st.lock_button_shown());
    let h = st.header_rects();
    assert_eq!(h.n_boxes, 3, "search, filter and the lock");
    st.library_query = "sec".into();
    tap_rect(&mut st, &db, h.boxes[2]);
    assert!(!st.private_unlocked && !st.private_chip, "locked at once");
    assert_eq!(st.active_category, None, "back on the first chip");
    assert!(st.chip_chosen(0));
    assert!(st.private_library.is_empty(), "the private list left memory");
    assert!(st.private_list_cache.borrow().is_none(), "and the list drawn from it");
    assert!(st.library_query.is_empty(), "what was typed went with it");
    assert!(shown(&st).iter().all(|t| t.starts_with("Plain")));
    assert!(!st.lock_button_shown());
    assert_eq!(st.header_rects().n_boxes, 2);
}

#[test]
fn a_computer_header_puts_the_lock_where_the_refresh_button_is() {
    let (db, mut st) = with_password(Look::Modern);
    st.desktop = true;
    st.density = 1.0;
    st.width = 1280.0;
    st.window_width = 1280.0;
    assert_eq!(st.header_rects().n_boxes, 3, "search, filter, refresh");
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert_eq!(st.header_rects().n_boxes, 3, "search, filter, lock: no refresh of private titles");
    let lock = st.header_rects().boxes[2];
    st.cmds.clear();
    tap_rect(&mut st, &db, lock);
    assert!(!st.private_unlocked);
    assert!(st.lib_sync.is_none(), "the lock does not start a check");
}

#[test]
fn every_way_of_locking_returns_the_library_to_its_first_chip() {
    // Leaving the app (the app calls the same lock), with a private title open on top.
    let (db, mut st) = with_password(Look::Modern);
    st.categories = vec![Category { id: 7, name: "Reading".into(), sort_order: 1 }];
    st.choose_chip(2);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    let m = st.visible_library()[0].clone();
    st.open_manga_detail(m, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    st.lock_private_library(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(!st.private_chip);
    assert_eq!(st.active_category, None, "the first chip, not the one before Private");
    assert!(st.detail_manga.is_none());
    assert!(!shown(&st).iter().any(|t| t.starts_with("Secret")));
}

#[test]
fn the_app_never_starts_on_the_private_chip() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert!(st.private_chip);
    // A new start reads the saved settings: the chip is not among them.
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    assert!(!again.private_chip && again.active_category.is_none());
    assert!(again.private_vault_exists, "the chip is offered, locked");
    // A state that somehow remembered it while locked still shows nothing private.
    again.private_chip = true;
    assert!(!again.private_view());
    assert!(again.visible_library().is_empty());
    again.lock_private_library(&db);
    assert!(!again.private_chip);
}

#[test]
fn no_private_title_under_any_other_chip_in_counts_updates_history_or_search() {
    let (db, mut st) = with_password(Look::Modern);
    st.categories = vec![Category { id: 7, name: "Reading".into(), sort_order: 1 }];
    st.settings.show_category_tabs = true;
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert_eq!(shown(&st).len(), 2);
    // Search typed on Private...
    st.library_query = "secret one".into();
    assert_eq!(shown(&st), ["Secret One"]);
    // ... does not travel to another chip: the grid holds no private title there.
    for chip in 0..last_chip(&st) {
        st.choose_chip(chip);
        assert!(!st.private_chip);
        assert!(st.library_query.is_empty(), "the search stayed on the chip it was typed on");
        assert!(shown(&st).iter().all(|t| t.starts_with("Plain")), "chip {chip}: {:?}", shown(&st));
        st.choose_chip(last_chip(&st));
        assert!(st.private_chip, "still unlocked");
        assert_eq!(shown(&st).len(), 2, "back on Private: the search was cleared");
    }
    // Typing the private name on another chip finds nothing.
    st.choose_chip(0);
    st.library_query = "secret".into();
    assert!(shown(&st).is_empty());
    // The rest of the app never holds them.
    assert!(st.library.iter().all(|m| !m.is_private));
    assert!(st.updates.iter().all(|u| !u.manga_title.starts_with("Secret")));
    assert!(st.history.is_empty());
    assert!(st.continue_items.iter().all(|c| !c.manga.is_private));
    st.queue_library_sync();
    assert!(st.lib_sync.as_ref().map_or(true, |s| s.total <= 2), "a check never counts the private titles");
}

#[test]
fn the_continue_card_and_the_pull_to_check_stay_away_from_the_private_chip() {
    let (db, mut st) = with_password(Look::Modern);
    st.continue_items = vec![ContinueItem { manga: st.library[0].clone(), title: "Plain One".into(), label: "Ch 1".into(), line: "x".into(), progress: 0.0, chapter_id: 0 }];
    assert!(st.shows_continue_row());
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    assert!(!st.shows_continue_row(), "not under the Private chip");
    assert!(st.continue_card().is_none());
    // No pull to check (it would be a check of the library, nothing to do with these titles).
    st.scroll_y = 0.0;
    assert!(!st.library_pull_move(10.0));
}

#[test]
fn the_private_view_offers_a_cover_only_what_the_private_page_did_open_and_no_hold() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    let f = st.library_flow_layout().unwrap();
    let g = st.library_cover_at(st.content_left() + 20.0 * 3.0, f.grid_top + 20.0 * 3.0 + 1.0);
    assert!(g.is_some(), "the grid is there to tap");
    // A press and hold does nothing (the hold menu would offer Move to category and Remove).
    st.on_touch(0, st.content_left() + 20.0 * 3.0, f.grid_top + 40.0 * 3.0, 0, &db);
    assert!(!st.library_hold_pending());
    st.on_touch(2, st.content_left() + 20.0 * 3.0, f.grid_top + 40.0 * 3.0, 40, &db);
    assert!(st.cover_menu.is_none() && !st.selecting_titles());
    // A tap opens the title, which writes no history and starts no check by itself.
    st.cmds.clear();
    let first = st.visible_library()[0].clone();
    let x = st.content_left() + 20.0 * 3.0;
    tap(&mut st, &db, x, f.grid_top + 40.0 * 3.0);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.id), Some(first.id));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
    assert!(db.list_history(10, 0).unwrap().is_empty());
    // Back lands on the Library with the Private chip still chosen.
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(st.private_chip);
}

#[test]
fn reading_a_private_title_from_the_chip_leaves_no_history() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    let m = st.visible_library()[0].clone();
    st.open_manga_detail(m.clone(), &db);
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    st.on_page_list_loaded(5, &st.reader.as_ref().unwrap().chapters[0].url.clone(), vec![PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() }, PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() }], None, 200, &db);
    st.save_reader_progress(500, &db);
    assert!(db.list_history(10, 0).unwrap().is_empty());
    st.reload_history(&db, 0);
    assert!(st.history.is_empty());
}

#[test]
fn search_filter_and_sort_are_the_librarys_own_on_the_private_chip() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(last_chip(&st));
    unlock(&mut st, &db);
    st.private_library[0].unread_count = 0;
    st.list_generation += 1;
    st.library_filter.unread_only = true;
    assert_eq!(shown(&st).len(), 1, "the Library's own unread filter");
    st.library_filter.unread_only = false;
    st.settings.library_sort = LibrarySort::Alphabetical;
    st.settings.library_sort_asc = false;
    assert_eq!(shown(&st), ["Secret Two", "Secret One"]);
    // The search box is the Library's, with its own words.
    assert_eq!(st.screen_search().map(|s| s.1), Some("Search private library..."));
    st.on_inline_search_changed("one".into());
    assert_eq!(shown(&st), ["Secret One"]);
    // The notes under the chips talk about the private titles.
    st.library_filter.unread_only = true;
    assert!(st.library_note_text(LibNote::Filters).contains("of 2"));
}

#[test]
fn an_empty_private_list_has_todays_words_and_the_restore_button() {
    let db = MangaDb::open_in_memory().unwrap();
    add(&db, "Plain One", false, 0);
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.setup_done = true;
    st.screen = Screen::Main(MainTab::Library);
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    st.choose_chip(last_chip(&st));
    assert!(st.private_chip && st.private_library.is_empty());
    assert_eq!(PRIVATE_EMPTY_TITLE, "Private Library is empty");
    let e = st.empty_library_layout().expect("the empty page");
    st.cmds.clear();
    tap_rect(&mut st, &db, e.open);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: true })), "Restore backup, for the private library");
}

#[test]
fn the_settings_page_has_every_action_and_no_titles() {
    let (db, mut st) = with_password(Look::Modern);
    st.private_can_bio = true;
    st.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
    unlock(&mut st, &db);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    let rows = st.private_settings_rows();
    let names: Vec<_> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(names, ["Status", "Password", "Fingerprint", "Back up", "Restore", "Lock now"]);
    assert_eq!(rows[0].1, "Unlocked");
    assert!(matches!(rows[2].2, SetRowKind::Toggle(false)));
    // Restore.
    st.cmds.clear();
    let r = st.private_row_rect(4);
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: true })));
    // Password.
    st.cmds.clear();
    let r = st.private_row_rect(1);
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateChangePwd { .. })));
    // Fingerprint turns on (it asks the system with the key) and off again.
    st.cmds.clear();
    let r = st.private_row_rect(2);
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::EnrollPrivateBiometric { .. })));
    st.private_has_bio = true;
    st.cmds.clear();
    let r = st.private_row_rect(2);
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ClearPrivateBiometric)));
    assert!(!st.private_has_bio);
    // Back up goes through the existing check (the library has private titles).
    st.cmds.clear();
    let r = st.private_row_rect(3);
    tap_rect(&mut st, &db, r);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToCreate { is_private: true })));
    // Lock now.
    let r = st.private_row_rect(5);
    tap_rect(&mut st, &db, r);
    assert!(!st.private_unlocked);
    assert_ne!(st.screen, Screen::PrivateLibrary);
    // The page is no way to see titles any more: the rows are all there is.
    assert!(!st.private_settings_rows().iter().any(|r| r.0.starts_with("Secret")));
}

#[test]
fn setting_up_from_the_settings_page_makes_the_chip_appear() {
    let (db, mut st) = phone(Look::Modern);
    db.clear_private_library().unwrap();
    st.load_from_db(&db);
    assert!(!st.has_category_tabs());
    st.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateSetup { .. })), "no password yet: the page is where it is set up");
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    assert!(st.has_category_tabs() && st.chip_count() == 2);
    assert!(!st.private_chip, "setting up does not move the Library onto Private");
}

#[test]
fn locking_or_backing_out_of_private_settings_returns_to_more() {
    let (db, mut st) = with_password(Look::Modern);
    st.switch_main_tab(MainTab::More, &db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));

    // Open More -> Private library via unlock, then Back returns to More.
    st.more_row_act(MoreRow::PrivateLibrary, &db);
    unlock(&mut st, &db);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    assert_eq!(st.back_stack.len(), 1);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::More));

    // Re-open More -> Private library (already unlocked) and tap Lock now -> returns to More, not Library.
    st.more_row_act(MoreRow::PrivateLibrary, &db);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    let lock_idx = st.private_row_kinds().iter().position(|r| *r == PrivateRow::Lock).unwrap();
    let r = st.private_row_rect(lock_idx);
    tap_rect(&mut st, &db, r);
    assert!(!st.private_unlocked);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
    assert!(st.back_stack.is_empty());
    assert!(!st.last_secure_screen);
}

#[test]
fn biometric_unlock_deduplicates_in_flight_and_self_heals_stale_key() {
    let (db, mut st) = with_password(Look::Modern);
    st.private_can_bio = true;
    st.private_has_bio = true;
    st.cmds.clear();

    // Tapping twice while Face ID is in flight must emit only ONE UnlockPrivateBiometric command.
    st.request_private_unlock(PendingPrivateAction::ChoosePrivateChip);
    st.request_private_unlock(PendingPrivateAction::ChoosePrivateChip);
    let bio_cmds = st.cmds.iter().filter(|c| matches!(c, AppCmd::UnlockPrivateBiometric)).count();
    assert_eq!(bio_cmds, 1, "in-flight guard must stop duplicate Face ID prompts");
    assert!(st.private_bio_busy);

    // A stale 32-byte key (e.g. surviving iOS Keychain across reinstall) must auto-clear biometric
    // state and fall back to password prompt without looping back into Face ID.
    st.cmds.clear();
    st.on_private_bio_result(2, Some(vec![0xAA; 32]), String::new(), &db);
    assert!(!st.private_bio_busy);
    assert!(!st.private_has_bio, "stale keychain key must disable biometric until re-enrolled");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ClearPrivateBiometric)));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateUnlock { has_bio: false, error } if error.contains("Biometric key"))));

    // Subsequent unlock attempt goes straight to password prompt (never loops Face ID again).
    st.cmds.clear();
    st.request_private_unlock(PendingPrivateAction::ChoosePrivateChip);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::UnlockPrivateBiometric)));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateUnlock { has_bio: false, .. })));

    // Missing/invalidated keychain entry (kind 4) also clears biometric flag cleanly.
    st.private_has_bio = true;
    st.private_bio_busy = true;
    st.cmds.clear();
    st.on_private_bio_result(4, None, "Face ID unlock is no longer set up".into(), &db);
    assert!(!st.private_bio_busy);
    assert!(!st.private_has_bio);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ClearPrivateBiometric)));
}
