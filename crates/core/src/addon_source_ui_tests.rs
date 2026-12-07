//! The "Add-on source" row on the Add-ons page: what it shows, the typed address, the one question
//! asked when a page is added, and what the app remembers of a page's key.

use super::*;
use crate::addon_source::{self, ADDON_SOURCE, ADD_QUESTION};
use crate::addons::*;

fn page(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.on_sources_loaded(vec![]);
    st.open_addons();
    st.cmds.clear();
    (db, st)
}

fn press(st: &mut AppState, db: &MangaDb, b: AddonSourceButton) {
    let row = st.addon_source_row().expect("the source row is on the page");
    let (r, _) = row.buttons.iter().copied().find(|(_, x)| *x == b).unwrap_or_else(|| panic!("no {b:?} button: {:?}", row.buttons));
    st.addons_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db);
}

fn dialog_button(st: &mut AppState, db: &MangaDb, go: bool) {
    let (_, [cancel, add]) = st.addon_dialog_rects().expect("the question is up");
    let r = if go { add } else { cancel };
    st.addon_dialog_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, db);
}

fn typed(st: &mut AppState, db: &MangaDb, text: &str) {
    st.on_prompt_result(PROMPT_ADDON_SOURCE, text.into(), db);
}

fn get_cmd(st: &AppState) -> Option<(String, String)> {
    st.cmds.iter().find_map(|c| match c {
        AppCmd::GetTorrentio { source, keys } => Some((source.clone(), keys.clone())),
        _ => None,
    })
}

#[test]
fn the_row_shows_the_built_in_source_with_one_button() {
    for look in [Look::Modern, Look::Classic] {
        let (_, st) = page(look);
        assert_eq!(st.addon_source(), ADDON_SOURCE);
        assert!(!st.addon_source_custom());
        let row = st.addon_source_row().unwrap();
        assert_eq!(row.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [AddonSourceButton::Change], "{look:?}");
        assert!(st.addon_source_words().contains(ADDON_SOURCE));
        // It sits below the add-on rows and never over them.
        let last = st.addon_rows().last().unwrap().card;
        assert!(row.card.y >= last.y + last.h, "{look:?}");
        assert!(st.addons_max_scroll() >= 0.0);
    }
}

#[test]
fn the_row_never_mentions_torrents() {
    let (_, mut st) = page(Look::Modern);
    st.settings.addon_source = "someone/else".into();
    let all = format!("{} {} {:?}", st.addon_source_words(), AddonSourceButton::Change.label(), AddonSourceButton::UseBuiltin.label()).to_lowercase();
    assert!(!all.contains("torrent"), "{all}");
    assert!(!ADD_QUESTION.to_lowercase().contains("torrent"));
}

#[test]
fn change_asks_for_an_address() {
    let (db, mut st) = page(Look::Modern);
    press(&mut st, &db, AddonSourceButton::Change);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_ADDON_SOURCE, .. })), "{:?}", st.cmds);
}

#[test]
fn junk_is_refused_with_a_sentence_and_nothing_changes() {
    let (db, mut st) = page(Look::Modern);
    typed(&mut st, &db, "not a page");
    assert!(st.addons.asking_source.is_none());
    assert_eq!(st.settings.addon_source, "");
    assert!(st.toast_msg.contains("owner/repo"), "{:?}", st.toast_msg);
}

#[test]
fn a_new_page_is_asked_about_once_and_added_only_on_add() {
    let (db, mut st) = page(Look::Modern);
    typed(&mut st, &db, "https://github.com/someone/else");
    assert_eq!(st.addons.asking_source.as_deref(), Some("someone/else"));
    assert!(st.modal_shape().is_some_and(|(k, _)| k == ModalKind::AddonSource));
    assert_eq!(st.settings.addon_source, "", "nothing is set before the answer");
    // Cancel: nothing changes.
    dialog_button(&mut st, &db, false);
    assert!(st.addons.asking_source.is_none());
    assert_eq!(st.addon_source(), ADDON_SOURCE);
    // Add: the page is the source, and there is no question again on the page.
    typed(&mut st, &db, "someone/else");
    dialog_button(&mut st, &db, true);
    assert!(st.addons.asking_source.is_none());
    assert_eq!(st.addon_source(), "someone/else");
    assert!(st.addon_source_custom());
    assert_eq!(db.load_settings().addon_source, "someone/else", "kept between runs");
    assert!(st.modal_shape().is_none());
    // The same page typed again is already the source: no question.
    typed(&mut st, &db, "someone/else");
    assert!(st.addons.asking_source.is_none());
}

#[test]
fn back_closes_the_question_without_adding() {
    let (db, mut st) = page(Look::Modern);
    typed(&mut st, &db, "someone/else");
    st.handle_back(&db);
    assert!(st.addons.asking_source.is_none());
    assert_eq!(st.settings.addon_source, "");
}

#[test]
fn the_built_in_address_typed_goes_back_without_a_question() {
    let (db, mut st) = page(Look::Modern);
    st.settings.addon_source = "someone/else".into();
    typed(&mut st, &db, &format!("https://github.com/{ADDON_SOURCE}"));
    assert!(st.addons.asking_source.is_none());
    assert_eq!(st.settings.addon_source, "");
    assert!(!st.addon_source_custom());
}

#[test]
fn use_the_built_in_source_goes_back_and_the_button_shows_only_for_a_custom_one() {
    let (db, mut st) = page(Look::Modern);
    st.settings.addon_source = "someone/else".into();
    let row = st.addon_source_row().unwrap();
    assert_eq!(row.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [AddonSourceButton::UseBuiltin, AddonSourceButton::Change]);
    assert_eq!(AddonSourceButton::UseBuiltin.label(), "Use the built-in source");
    assert!(st.addon_source_words().contains("someone/else"));
    press(&mut st, &db, AddonSourceButton::UseBuiltin);
    assert_eq!(st.addon_source(), ADDON_SOURCE);
    assert_eq!(db.load_settings().addon_source, "");
}

#[test]
fn the_download_uses_the_source_and_what_is_remembered_of_keys() {
    let (_, mut st) = page(Look::Modern);
    st.addon_get(Addon::Torrentio);
    assert_eq!(get_cmd(&st), Some((ADDON_SOURCE.to_string(), String::new())), "the built-in source is the shared constant");
    st.cmds.clear();
    st.addons.clear_run(Addon::Torrentio);
    st.settings.addon_source = "someone/else".into();
    st.settings.addon_keys = "someone/else|".into();
    st.addon_get(Addon::Torrentio);
    assert_eq!(get_cmd(&st), Some(("someone/else".to_string(), "someone/else|".to_string())));
}

#[test]
fn a_key_a_page_offered_is_remembered_and_adding_the_page_again_forgets_it() {
    let (db, mut st) = page(Look::Modern);
    st.settings.addon_source = "someone/else".into();
    st.on_addon_source_key("someone/else", "KEY1", &db);
    assert_eq!(addon_source::key_for(&st.settings.addon_keys, "someone/else").as_deref(), Some("KEY1"));
    assert_eq!(addon_source::key_for(&db.load_settings().addon_keys, "someone/else").as_deref(), Some("KEY1"));
    // Remove (go back to the built-in one) and add it again: it is a new page to the app.
    press(&mut st, &db, AddonSourceButton::UseBuiltin);
    typed(&mut st, &db, "someone/else");
    dialog_button(&mut st, &db, true);
    assert_eq!(addon_source::key_for(&st.settings.addon_keys, "someone/else"), None);
    st.addon_get(Addon::Torrentio);
    assert_eq!(get_cmd(&st).unwrap().1, "", "the next download learns the key afresh");
}

#[test]
fn a_downloaded_add_on_stays_when_the_source_changes() {
    let (db, mut st) = page(Look::Modern);
    st.on_torrentio_present(true);
    st.cmds.clear();
    typed(&mut st, &db, "someone/else");
    dialog_button(&mut st, &db, true);
    assert!(st.torrentio_ready);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteAddon(_))));
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Ready { .. }));
}
