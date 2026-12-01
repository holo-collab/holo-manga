//! Translation settings, readiness and the per-chapter translate flow.

use super::*;
use holo_translate::lines::Script;

fn state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    (db, st)
}

/// Pack installed, service filled in and checked.
fn ready_state() -> (MangaDb, AppState) {
    let (db, mut st) = state();
    st.on_translate_pack(vec![Script::Japanese, Script::Korean], true);
    st.settings.translate_kind = "anthropic".into();
    st.settings.translate_model = "m".into();
    st.settings.translate_checked = true;
    (db, st)
}

#[test]
fn settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = AppSettings::default();
    assert_eq!((s.translate_language.as_str(), s.translate_pages, s.show_translated, s.translate_checked), ("English", 4, true, false));
    s.translate_language = "Indonesian".into();
    s.translate_sources = "ko".into();
    s.translate_kind = "gemini".into();
    s.translate_address = "https://x".into();
    s.translate_model = "g".into();
    s.translate_checked = true;
    s.translate_pages = 8;
    s.show_translated = false;
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert_eq!(
        (b.translate_language, b.translate_sources, b.translate_kind, b.translate_address, b.translate_model, b.translate_checked, b.translate_pages, b.show_translated),
        ("Indonesian".to_string(), "ko".to_string(), "gemini".to_string(), "https://x".to_string(), "g".to_string(), true, 8, false)
    );
}

#[test]
fn not_ready_until_pack_service_and_check() {
    let (_db, mut st) = state();
    assert_eq!(st.translate_ready().unwrap_err(), "Download the translation pack in Settings");
    st.on_translate_pack(vec![Script::Korean], false);
    assert_eq!(st.translate_ready().unwrap_err(), "Set up a translation service in Settings");
    st.settings.translate_kind = "openai".into();
    st.settings.translate_model = "m".into();
    st.on_translate_pack(vec![Script::Korean], true);
    assert_eq!(st.translate_ready().unwrap_err(), "Set up a translation service in Settings", "OpenAI-compatible needs an address");
    st.settings.translate_address = "https://x".into();
    assert_eq!(st.translate_ready().unwrap_err(), "Check the connection in Settings");
    st.settings.translate_checked = true;
    assert!(st.translate_ready().is_ok());
}

#[test]
fn editing_provider_needs_a_new_check() {
    for kind in [PROMPT_TRANSLATE_MODEL, PROMPT_TRANSLATE_KEY, PROMPT_TRANSLATE_ADDRESS] {
        let (db, mut st) = ready_state();
        assert!(st.translate_ready().is_ok());
        st.on_prompt_result(kind, "new value".into(), &db);
        assert!(!st.settings.translate_checked);
        assert_eq!(st.translate_ready().unwrap_err(), "Check the connection in Settings");
    }
    // Changing the service kind too.
    let (db, mut st) = ready_state();
    st.on_translation_row(TR_SERVICE, &db);
    assert!(!st.settings.translate_checked);
}

#[test]
fn unknown_source_language_is_refused() {
    let (_db, mut st) = ready_state();
    st.sources = vec![
        SourceInfo { id: 5, name: "J".into(), lang: "ja".into(), ..Default::default() },
        SourceInfo { id: 6, name: "E".into(), lang: "en".into(), ..Default::default() },
    ];
    let m = |sid| MangaItem { source_id: sid, url: "/m".into(), title: "T".into(), ..Default::default() };
    assert_eq!(st.script_for_manga(&m(5)), Ok(Script::Japanese));
    assert_eq!(st.script_for_manga(&m(6)).unwrap_err(), "Translation works on Japanese, Korean and Chinese sources");
    st.on_translate_pack(vec![Script::Korean], true);
    assert_eq!(st.script_for_manga(&m(LOCAL_SOURCE_ID)), Ok(Script::Korean), "the only reader there is");
    assert!(st.script_for_manga(&m(5)).unwrap_err().contains("Japanese reader"), "reader not downloaded");
}

#[test]
fn key_never_shows_in_debug() {
    let c = AppCmd::SetTranslateKey { key: Secret("sk-abc".into()) };
    assert!(!format!("{c:?}").contains("sk-abc"));
}

#[test]
fn key_prompt_sends_the_key_once() {
    let (db, mut st) = state();
    st.on_prompt_result(PROMPT_TRANSLATE_KEY, "  sk-abc  ".into(), &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetTranslateKey { key } if key.0 == "sk-abc")));
    assert!(st.translate_key_set);
    assert!(!db.load_settings().translate_model.contains("sk-abc"));
}

#[test]
fn check_result_is_shown() {
    let (db, mut st) = ready_state();
    st.settings.translate_checked = false;
    st.on_translate_checked(false, "the service refused the key: invalid key".into(), &db);
    assert!(!st.settings.translate_checked);
    assert!(st.active_toast().unwrap().contains("invalid key"));
    st.on_translate_checked(true, String::new(), &db);
    assert!(st.settings.translate_checked);
    assert!(db.load_settings().translate_checked);
}

#[test]
fn rows_and_taps_line_up() {
    let (db, mut st) = state();
    assert_eq!(st.translation_rows().len(), TR_COUNT);
    st.on_translation_row(TR_LANGUAGE, &db);
    assert_eq!(st.settings.translate_language, "Indonesian");
    st.on_translation_row(TR_LANGUAGE, &db);
    assert_eq!(st.settings.translate_language, "English");
    st.on_translation_row(TR_KOREAN, &db);
    assert_eq!(st.settings.translate_sources, "ja,zh");
    st.on_translation_row(TR_PACK, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadTranslatePack { langs } if langs == "ja,zh")));
}
