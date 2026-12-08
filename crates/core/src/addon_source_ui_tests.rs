//! The "Add-on source" row on the Add-ons page: what it shows, the typed address, the one question
//! asked when a page is added, and what the app remembers of a page's key.

use super::*;
use crate::addon_source::{self, ADDON_SOURCE};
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
    if b == AddonSourceButton::UseBuiltin {
        // It is behind the three dots: open the menu from them, then take its one line.
        let dots = row.more.expect("a page was added: the dots are there");
        st.addons_tap(dots.x + dots.w * 0.5, dots.y + dots.h * 0.5, db);
        let (item, _) = st.cover_menu_layout().expect("the menu is open").items[0];
        st.handle_tap(item.x + item.w * 0.5, item.y + item.h * 0.5, 0, db);
        return;
    }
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
        assert_eq!(st.addon_source_words(), "Built-in");
        // It sits below the add-on rows and never over them.
        let last = st.addon_rows().last().unwrap().card;
        assert!(row.card.y >= last.y + last.h, "{look:?}");
        assert!(st.addons_max_scroll() >= 0.0);
    }
}

#[test]
fn the_row_says_it_is_the_torrentio_source_and_nothing_wider() {
    let (db, mut st) = page(Look::Modern);
    assert_eq!(SOURCE_TITLE, "Torrentio source");
    press(&mut st, &db, AddonSourceButton::Change);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { title, .. } if title == "Torrentio source")), "{:?}", st.cmds);
    // Only the Torrentio download uses it: the other two add-ons never get a source.
    st.cmds.clear();
    st.addon_get(Addon::QualcommAi);
    st.addon_get(Addon::TranslationPack);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::GetTorrentio { .. })));
}

#[test]
fn the_question_names_the_page_being_added() {
    let (db, mut st) = page(Look::Modern);
    typed(&mut st, &db, "someone/else");
    let (title, text, go) = st.addon_dialog_words().unwrap();
    assert_eq!((title.as_str(), text.as_str(), go), ("Torrentio source", "Add-ons from someone/else run on your device. Add it?", "Add"));
    // A very long name is cut in the middle with an ellipsis, so the box holds it.
    st.addons.asking_source = None;
    let long = format!("{}/{}", "o".repeat(39), "r".repeat(100));
    typed(&mut st, &db, &long);
    let (_, text, _) = st.addon_dialog_words().unwrap();
    assert!(text.contains('\u{2026}'), "{text}");
    assert!(text.chars().count() < 80, "{text}");
    assert!(text.starts_with("Add-ons from ooo") && text.ends_with("run on your device. Add it?"), "{text}");
    // The page is added whole, whatever was shown.
    let (_, [_, add]) = st.addon_dialog_rects().unwrap();
    st.addon_dialog_tap(add.x + add.w * 0.5, add.y + add.h * 0.5, &db);
    assert_eq!(st.settings.addon_source, long);
}

#[test]
fn on_a_narrow_phone_the_button_and_the_dots_stand_side_by_side_and_never_overlap() {
    for width in [640.0f32, 780.0, 1200.0] {
        let (_, mut st) = page(Look::Modern);
        st.width = width;
        st.settings.addon_source = "someone/else".into();
        let row = st.addon_source_row().unwrap();
        let dp = row.card.w / st.density;
        let [(b, _)] = row.buttons[..] else { panic!("one text button") };
        let a = row.more.expect("the dots");
        for r in [a, b] {
            assert!(r.x >= row.card.x && r.x + r.w <= row.card.x + row.card.w && r.y + r.h <= row.card.y + row.card.h, "{width}: inside the card");
        }
        let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
        assert!(apart, "{width}: {a:?} {b:?}");
        assert!(a.x + a.w <= b.x && a.y == b.y, "{width} ({dp} dp): one line, never stacked");
        assert!(row.status.y + row.status.h <= a.y || row.status.x + row.status.w <= a.x, "{width}: the words are clear of the buttons");
    }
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
    assert_eq!(row.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [AddonSourceButton::Change], "one text button");
    assert!(row.more.is_some(), "Use built-in is behind the three dots");
    assert_eq!(AddonSourceButton::UseBuiltin.label(), "Use built-in");
    assert_eq!(st.addon_source_words(), "someone/else");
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
