//! Picking the translation model from the service's own list.

use super::*;

fn picker() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.load_from_db(&db);
    st.settings.translate_kind = "openai".into();
    st.settings.translate_address = "http://localhost:8296/v1".into();
    st.settings.translate_model = "b-model".into();
    st.cmds.clear();
    (db, st)
}

fn tap_row(st: &mut AppState, db: &MangaDb, i: usize) {
    let y = st.header_bottom() + (i as f32 + 0.5) * TL_MODEL_ROW_H * st.density - st.scroll_y;
    st.handle_tap(st.width * 0.5, y, 0, db);
}

#[test]
fn the_model_row_asks_the_service_for_its_list() {
    let (db, mut st) = picker();
    st.on_translation_row(TR_MODEL, &db);
    assert_eq!(st.screen, Screen::TranslateModels);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ListTranslateModels)));
    let rows = st.translate_model_rows();
    assert_eq!(rows[0], ModelRow::Typed, "a name can always be typed");
    assert_eq!(rows[1], ModelRow::Note("Asking the service for its models...".into()));
}

#[test]
fn picking_one_sets_it_and_goes_back() {
    let (db, mut st) = picker();
    st.settings.translate_checked = true;
    st.on_translation_row(TR_MODEL, &db);
    st.on_translate_models(Ok(vec!["a-model".into(), "b-model".into(), "c-model".into()]));
    let rows = st.translate_model_rows();
    assert_eq!(rows[2], ModelRow::Model { name: "b-model".into(), current: true });
    tap_row(&mut st, &db, 3);
    assert_eq!(st.settings.translate_model, "c-model");
    assert!(!st.settings.translate_checked, "a new model needs a new check");
    assert_eq!(db.load_settings().translate_model, "c-model");
    assert_ne!(st.screen, Screen::TranslateModels);
}

#[test]
fn typing_narrows_the_list() {
    let (db, mut st) = picker();
    st.on_translation_row(TR_MODEL, &db);
    st.on_translate_models(Ok(vec!["gpt-x".into(), "Qwen3.8-27B".into(), "qwen-flash".into()]));
    st.on_inline_search_changed("QWEN".into());
    let names: Vec<ModelRow> = st.translate_model_rows().into_iter().skip(1).collect();
    assert_eq!(
        names,
        vec![ModelRow::Model { name: "Qwen3.8-27B".into(), current: false }, ModelRow::Model { name: "qwen-flash".into(), current: false }]
    );
}

#[test]
fn a_failed_list_says_why_and_typing_still_works() {
    let (db, mut st) = picker();
    st.on_translation_row(TR_MODEL, &db);
    st.on_translate_models(Err("the service refused the key: bad".into()));
    assert_eq!(st.translate_model_rows()[1], ModelRow::Note("Could not get the list: the service refused the key: bad".into()));
    st.cmds.clear();
    tap_row(&mut st, &db, 0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRANSLATE_MODEL, .. })));
}

#[test]
fn without_an_address_there_is_nothing_to_ask() {
    let (db, mut st) = picker();
    st.settings.translate_address.clear();
    st.on_translation_row(TR_MODEL, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TRANSLATE_MODEL, .. })), "falls back to typing");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ListTranslateModels)));
}

fn tap_language(st: &mut AppState, db: &MangaDb, i: usize) {
    let y = st.header_bottom() + (i as f32 + 0.5) * TL_MODEL_ROW_H * st.density - st.scroll_y;
    st.handle_tap(st.width * 0.5, y, 0, db);
}

#[test]
fn translate_into_opens_a_list_of_languages() {
    let (db, mut st) = picker();
    st.screen = Screen::SettingsSub(SettingsSection::Translation);
    st.on_translation_row(TR_LANGUAGE, &db);
    assert_eq!(st.screen, Screen::TranslateLanguages);
    let rows = st.translate_language_rows();
    assert_eq!(rows.len(), holo_translate::font::LANGUAGES.len());
    assert_eq!(rows[0], ("English".to_string(), true), "the current language is marked");
    assert!(rows.iter().any(|r| r.0 == "Vietnamese" && !r.1));
}

#[test]
fn picking_a_language_saves_it_and_goes_back() {
    let (db, mut st) = picker();
    st.screen = Screen::SettingsSub(SettingsSection::Translation);
    st.on_translation_row(TR_LANGUAGE, &db);
    let i = st.translate_language_rows().iter().position(|r| r.0 == "Spanish").unwrap();
    tap_language(&mut st, &db, i);
    assert_eq!(st.settings.translate_language, "Spanish");
    assert_eq!(db.load_settings().translate_language, "Spanish");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Translation));
}

#[test]
fn a_language_from_an_older_version_still_shows_as_current() {
    let (db, mut st) = picker();
    st.settings.translate_language = "Indonesian".into();
    st.on_translation_row(TR_LANGUAGE, &db);
    let rows = st.translate_language_rows();
    assert!(rows.iter().any(|r| r == &("Indonesian".to_string(), true)));
}
