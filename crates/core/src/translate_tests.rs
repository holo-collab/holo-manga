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
    assert!(!s.translate_pictures, "pictures stay on the phone unless asked");
    s.translate_pictures = true;
    assert_eq!(s.translate_effort, "", "reasoning is left to the service unless chosen");
    s.translate_effort = "low".into();
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert!(b.translate_pictures);
    assert_eq!(b.translate_effort, "low");
    assert_eq!(
        (b.translate_language, b.translate_sources, b.translate_kind, b.translate_address, b.translate_model, b.translate_checked, b.translate_pages, b.show_translated),
        ("Indonesian".to_string(), "ko".to_string(), "gemini".to_string(), "https://x".to_string(), "g".to_string(), true, 8, false)
    );
}

#[test]
fn not_ready_until_pack_service_and_check() {
    let (_db, mut st) = state();
    assert_eq!(st.translate_ready().unwrap_err(), "Needs the translation pack. Get it in Add-ons.");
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
    st.on_ai_service_row(AI_KIND, &db);
    assert!(!st.settings.translate_checked);
}

#[test]
fn unknown_source_language_is_refused() {
    let (_db, mut st) = ready_state();
    st.sources = vec![
        SourceInfo { id: 5, name: "J".into(), lang: "ja".into(), ..Default::default() },
        SourceInfo { id: 6, name: "E".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 7, name: "R".into(), lang: "ru".into(), ..Default::default() },
    ];
    let m = |sid| MangaItem { source_id: sid, url: "/m".into(), title: "T".into(), ..Default::default() };
    assert_eq!(st.script_for_manga(&m(5)), Ok(Script::Japanese));
    assert_eq!(
        st.script_for_manga(&m(7)).unwrap_err(),
        "Translation works on Japanese, Korean, Chinese and Latin-letter sources such as English and Indonesian"
    );
    assert!(st.script_for_manga(&m(6)).unwrap_err().contains("Tick Read English, Indonesian and more"));
    st.on_translate_pack(vec![Script::Chinese, Script::Latin], true);
    assert_eq!(st.script_for_manga(&m(6)), Ok(Script::Latin), "an English source reads with the Latin reader");
    st.on_translate_pack(vec![Script::Korean], true);
    assert_eq!(st.script_for_manga(&m(LOCAL_SOURCE_ID)), Ok(Script::Korean), "the only reader there is");
    st.on_translate_pack(vec![Script::Korean], true);
    assert!(st.script_for_manga(&m(5)).unwrap_err().contains("Read Japanese"), "reader not downloaded");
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
    assert_eq!(st.screen, Screen::TranslateLanguages);
    st.handle_back(&db);
    st.on_translation_row(TR_KOREAN, &db);
    assert_eq!(st.settings.translate_sources, "ja,zh");
    st.on_translation_row(TR_LATIN, &db);
    assert_eq!(st.settings.translate_sources, "ja,zh,latin");
    st.on_translation_row(TR_PICTURES, &db);
    assert!(st.settings.translate_pictures);
    assert!(db.load_settings().translate_pictures);
    assert_eq!(st.translation_rows()[TR_PICTURES].0, "Send text pictures to the AI service");
    st.on_translation_row(TR_LATIN, &db);
    st.on_translation_row(TR_PACK, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadTranslatePack { langs } if langs == "ja,zh")));
}

/// The pack row with no language ticked says what to do.
#[test]
fn the_pack_row_with_no_language_ticked_says_to_tick_one() {
    let (db, mut st) = state();
    st.settings.translate_sources = String::new();
    st.on_translation_row(TR_PACK, &db);
    assert_eq!(st.toast_msg, "Tick at least one language to read first");
}

/// Reasoning steps Default, Low, Medium, High and back, and is saved.
#[test]
fn reasoning_row_steps_through_the_levels() {
    let (db, mut st) = state();
    assert_eq!(st.ai_service_rows()[AI_EFFORT].0, "5. Reasoning");
    assert_eq!(st.ai_service_rows()[AI_EFFORT].2, RowEnd::Value("Default".into()));
    for want in ["low", "medium", "high", ""] {
        st.on_ai_service_row(AI_EFFORT, &db);
        assert_eq!(st.settings.translate_effort, want);
        assert_eq!(db.load_settings().translate_effort, want);
    }
    st.settings.translate_effort = "medium".into();
    assert_eq!(st.ai_service_rows()[AI_EFFORT].2, RowEnd::Value("Medium".into()));
}

/// The service settings only work together, so they live on their own page behind
/// one row that says whether the whole thing is ready.
#[test]
fn the_ai_service_is_set_up_on_its_own_page() {
    let (db, mut st) = state();
    let rows = st.translation_rows();
    assert_eq!(rows.len(), TR_COUNT);
    assert_eq!(rows[TR_SERVICE].0, "AI service");
    assert_eq!(rows[TR_SERVICE].2, RowEnd::Value("Not set up".into()));
    assert!(!rows.iter().any(|r| r.0.contains("Key") || r.0.contains("Model")), "nothing left over on the main page");
    st.on_translation_row(TR_SERVICE, &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::AiService));
    let titles: Vec<String> = st.ai_service_rows().into_iter().map(|r| r.0).collect();
    assert_eq!(titles, vec!["1. Service", "2. Address", "3. Key", "4. Model", "5. Reasoning", "6. Check connection"]);
    assert_eq!(st.ai_service_rows().len(), AI_COUNT);
    let (_db, st) = ready_state();
    let row = &st.translation_rows()[TR_SERVICE];
    assert_eq!(row.2, RowEnd::Value("Ready".into()));
    assert!(row.1.contains(&st.settings.translate_model), "{}", row.1);
    let mut st = st;
    st.settings.translate_checked = false;
    assert_eq!(st.translation_rows()[TR_SERVICE].2, RowEnd::Value("Not checked".into()));
}

// ---- The per-chapter translate flow ----

/// A Japanese manga open on its details page with one chapter, ready to translate.
fn detail_state() -> (MangaDb, AppState, ChapterItem) {
    let (db, mut st) = ready_state();
    st.sources = vec![SourceInfo { id: 5, name: "J".into(), lang: "ja".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }], 100).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    let ch = chs[0].clone();
    st.detail_manga = Some(m);
    st.detail_chapters = chs;
    (db, st, ch)
}

/// A real folder for a downloaded chapter, removed when dropped.
struct TempChapter(std::path::PathBuf);
impl TempChapter {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("holo_tl_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("p00.jpg"), b"x").unwrap();
        TempChapter(d)
    }
    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
    /// What a finished translation leaves behind.
    fn finish(&self) {
        std::fs::create_dir_all(self.0.join(".tl")).unwrap();
        std::fs::write(self.0.join(".tl/p00.jpg"), b"x").unwrap();
        std::fs::write(
            self.0.join(".tl.json"),
            r#"{"language":"English","provider":"anthropic","model":"m","date":"2026-12-01","boxes":3,"translated":3}"#,
        )
        .unwrap();
    }
}
impl Drop for TempChapter {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn count(st: &AppState, f: impl Fn(&AppCmd) -> bool) -> usize {
    st.cmds.iter().filter(|c| f(c)).count()
}

#[test]
fn translate_waits_for_download() {
    let (db, mut st, ch) = detail_state();
    st.settings.download_sharpen = true;
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::DownloadChapter { chapter_id, .. } if *chapter_id == ch.id)), 1);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { .. })), 0);
    st.cmds.clear();
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    assert_eq!(
        count(&st, |c| matches!(c, AppCmd::TranslateChapter { chapter_id, dir, script, language, pages, pictures }
            if *chapter_id == ch.id && dir == "/dl/c1" && *script == Script::Japanese && language == "English" && *pages == 4 && !pictures)),
        1
    );
    assert_eq!(count(&st, |c| matches!(c, AppCmd::SharpenChapter { .. })), 0, "sharpen waits for the translation");
}

#[test]
fn translated_then_sharpened() {
    let (db, mut st, ch) = detail_state();
    st.settings.download_sharpen = true;
    st.on_translate_button(&ch, &db, 1_000);
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    st.cmds.clear();
    st.on_chapter_translated(ch.id, None, 12, &db);
    let dirs: Vec<&str> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::SharpenChapter { downloaded_path, .. } => Some(downloaded_path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(dirs, vec!["/dl/c1", "/dl/c1/.tl"]);
}

#[test]
fn translate_waits_for_sharpening() {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new("sharpening");
    ch.downloaded_path = tc.path();
    st.settings.download_sharpen = true;
    st.sharpening_chapters.insert(ch.id);
    st.on_translate_button(&ch, &db, 1_000);
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::TranslateChapter { .. } | AppCmd::DownloadChapter { .. })));
    st.on_chapter_sharpened(ch.id, 1, None);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { dir, .. } if *dir == tc.path())), 1);
    st.cmds.clear();
    st.on_chapter_translated(ch.id, None, 3, &db);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::SharpenChapter { .. })), 0, "already sharpened");
}

#[test]
fn second_tap_cancels() {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new("cancel");
    ch.downloaded_path = tc.path();
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { .. })), 1);
    st.on_chapter_translate_progress(ch.id, 1, 5);
    st.on_translate_button(&ch, &db, 2_000);
    assert!(st.active_toast().unwrap().contains("tap again to cancel"));
    assert_eq!(count(&st, |c| matches!(c, AppCmd::CancelTranslate { .. })), 0);
    st.on_translate_button(&ch, &db, 4_000);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::CancelTranslate { chapter_id } if *chapter_id == ch.id)), 1);
    assert!(!st.translating.contains_key(&ch.id));
    // The worker's late "stopped" report says nothing more.
    st.on_chapter_translated(ch.id, Some("cancelled".into()), 0, &db);
    assert!(!st.active_toast().unwrap_or_default().contains("Translation stopped"));
}

#[test]
fn failure_reason_is_shown() {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new("fail");
    ch.downloaded_path = tc.path();
    st.on_translate_button(&ch, &db, 1_000);
    st.on_chapter_translated(ch.id, Some("the service refused the key: invalid".into()), 0, &db);
    assert_eq!(st.active_toast().unwrap(), "Translation stopped: the service refused the key: invalid");
    assert!(!st.translating.contains_key(&ch.id));
    assert!(!st.chapter_is_translated(&ch));
}

#[test]
fn killed_run_reads_as_untranslated() {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new("killed");
    std::fs::create_dir_all(tc.0.join(".tl")).unwrap();
    std::fs::write(tc.0.join(".tl/p00.jpg"), b"x").unwrap();
    ch.downloaded_path = tc.path();
    db.set_chapter_downloaded(ch.id, &tc.path()).unwrap();
    assert!(!st.chapter_is_translated(&ch));
    let m = st.detail_manga.clone().unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), db.list_chapters(m.id).unwrap(), 0);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::LoadDownloadedPages { translated: false, .. })), 1);
    let _ = db;
}

#[test]
fn reader_shows_translated_pages() {
    let (db, mut st, ch) = detail_state();
    let tc = TempChapter::new("reader");
    tc.finish();
    db.set_chapter_downloaded(ch.id, &tc.path()).unwrap();
    let m = st.detail_manga.clone().unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    assert!(st.chapter_is_translated(&chs[0]));
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::LoadDownloadedPages { translated: true, .. })), 1);
    st.cmds.clear();
    st.toggle_show_translated(&db);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::LoadDownloadedPages { translated: false, .. })), 1, "reloads the open chapter");
}

#[test]
fn translated_pages_have_their_own_key() {
    // The page picture is remembered by its key: a translated page must not reuse the original's.
    let (db, mut st, ch) = detail_state();
    let tc = TempChapter::new("key");
    tc.finish();
    db.set_chapter_downloaded(ch.id, &tc.path()).unwrap();
    let m = st.detail_manga.clone().unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), db.list_chapters(m.id).unwrap(), 0);
    let page = |p: &str| PageInfo { index: 0, url: p.into(), image_url: format!("file://{p}") };
    let orig = format!("{}/p00.jpg", tc.path());
    let tl = format!("{}/.tl/p00.jpg", tc.path());
    st.on_page_list_loaded(5, "/c1", vec![page(&orig)], None, 0, &db);
    let k1 = st.reader.as_ref().unwrap().page_key(0);
    st.on_page_list_loaded(5, "/c1", vec![page(&tl)], None, 0, &db);
    let k2 = st.reader.as_ref().unwrap().page_key(0);
    assert_ne!(k1, k2);
}

#[test]
fn already_translated_needs_a_second_tap() {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new("again");
    tc.finish();
    ch.downloaded_path = tc.path();
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(st.active_toast().unwrap(), "Already translated");
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { .. })), 0);
    st.on_translate_button(&ch, &db, 3_000);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { .. })), 1);
}

#[test]
fn cbz_chapter_has_no_translate() {
    let (db, mut st, mut ch) = detail_state();
    ch.downloaded_path = "/dl/c1.cbz".into();
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(st.active_toast().unwrap(), "Not downloaded");
    assert!(st.cmds.is_empty());
}

#[test]
fn not_ready_says_why() {
    let (db, mut st, ch) = detail_state();
    st.settings.translate_checked = false;
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(st.active_toast().unwrap(), "Check the connection in Settings");
    assert!(st.cmds.is_empty());
}

#[test]
fn not_ready_offers_a_way_to_the_settings() {
    let (db, mut st, ch) = detail_state();
    st.screen = Screen::MangaDetail;
    st.settings.translate_checked = false;
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(st.toast_action(), Some(ToastAction::TranslateSettings));
    let (_, button) = st.toast_action_rects().expect("the message has a button");
    let (x, y) = (button.x + button.w * 0.5, button.y + button.h * 0.5);
    st.on_touch(0, x, y, 2_000, &db);
    st.on_touch(2, x, y, 2_040, &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Translation));
    assert!(st.active_toast().is_none(), "the message goes once it is used");
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::MangaDetail, "back returns to the manga");
}

#[test]
fn a_plain_message_has_no_button() {
    let (_db, mut st) = state();
    st.toast_with("Check the connection in Settings", ToastAction::TranslateSettings);
    st.toast("Saved");
    assert_eq!(st.toast_action(), None);
    assert!(st.toast_action_rects().is_none());
}

// ---- Buttons, marks and the reader switch ----

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, at: u64) {
    st.on_touch(0, x, y, at, db);
    st.on_touch(2, x, y, at + 40, db);
}

/// The middle of the first chapter row on the details page.
fn first_row_y(st: &AppState) -> f32 {
    let d = st.density;
    st.header_bottom() + st.detail_ch_hdr_y.max(DETAIL_CH_HDR_MIN * d) + 48.0 * d + 30.0 * d
}

#[test]
fn translate_circle_tap_calls_the_button() {
    let (db, mut st, ch) = detail_state();
    let tc = TempChapter::new("circle");
    db.set_chapter_downloaded(ch.id, &tc.path()).unwrap();
    st.detail_chapters = db.list_chapters(ch.manga_id).unwrap();
    st.screen = Screen::MangaDetail;
    let (x, y) = (st.width - 78.0 * st.density, first_row_y(&st));
    tap(&mut st, &db, x, y, 1_000);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::TranslateChapter { chapter_id, .. } if *chapter_id == ch.id)), 1);
    assert_eq!(st.screen, Screen::MangaDetail, "the tap did not open the chapter");
}

#[test]
fn translate_circle_only_with_pack() {
    let (db, mut st, _ch) = detail_state();
    st.screen = Screen::MangaDetail;
    // With the pack, even before the service is set up: the tap says what is missing.
    st.on_translate_pack(vec![Script::Japanese], false);
    st.settings.translate_kind.clear();
    assert!(st.shows_translate_circle());
    let (x, y) = (st.width - 78.0 * st.density, first_row_y(&st));
    tap(&mut st, &db, x, y, 1_000);
    assert_eq!(st.active_toast().unwrap(), "Set up a translation service in Settings");
    assert_eq!(st.screen, Screen::MangaDetail);
    // Without the pack there is no circle: the same tap opens the chapter.
    st.on_translate_pack(vec![], false);
    assert!(!st.shows_translate_circle());
    tap(&mut st, &db, x, y, 5_000);
    assert_eq!(st.screen, Screen::Reader);
}

#[test]
fn chapter_rows_say_where_translation_is() {
    let (db, mut st, mut ch) = detail_state();
    assert_eq!(st.chapter_translate_text(&ch), None);
    st.on_translate_button(&ch, &db, 1_000);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Waiting to translate"));
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Waiting to translate"), "sent, but the worker has not begun");
    st.on_chapter_translate_log(ch.id, "Started".into(), &db);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Translating..."));
    st.on_chapter_translate_progress(ch.id, 3, 20);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Translating 3/20"));
    let tc = TempChapter::new("marks");
    tc.finish();
    ch.downloaded_path = tc.path();
    st.on_chapter_translated(ch.id, None, 5, &db);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Translated"));
}

#[test]
fn reader_switch_only_for_translated_chapters() {
    let (db, mut st, ch) = detail_state();
    let tc = TempChapter::new("switch");
    db.set_chapter_downloaded(ch.id, &tc.path()).unwrap();
    let m = st.detail_manga.clone().unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), db.list_chapters(m.id).unwrap(), 0);
    assert!(st.reader_translate_switch().is_none(), "no translation yet");
    tc.finish();
    st.on_chapter_translated(ch.id, None, 3, &db); // forgets what it knew about the chapter
    let r = st.reader_translate_switch().expect("switch once translated");
    st.reader.as_mut().unwrap().hud_visible = true;
    st.cmds.clear();
    tap(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5, 9_000);
    assert!(!st.settings.show_translated);
    assert_eq!(count(&st, |c| matches!(c, AppCmd::LoadDownloadedPages { translated: false, .. })), 1);
}

// ---- What happened to each translation: kept, shown and notified ----

fn pressed(name: &str) -> (MangaDb, AppState, ChapterItem, TempChapter) {
    let (db, mut st, mut ch) = detail_state();
    let tc = TempChapter::new(name);
    ch.downloaded_path = tc.path();
    st.on_translate_button(&ch, &db, 1_000);
    (db, st, ch, tc)
}

fn notice(st: &AppState) -> Option<(String, String, bool)> {
    st.cmds.iter().rev().find_map(|c| match c {
        AppCmd::TranslateNotice { title, text, active, .. } => Some((title.clone(), text.clone(), *active)),
        _ => None,
    })
}

#[test]
fn a_pressed_chapter_is_recorded_as_waiting() {
    let (db, st, ch, _tc) = pressed("rec");
    let runs = db.list_translate_runs(50).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].chapter_id, runs[0].status.as_str()), (ch.id, "waiting"));
    assert_eq!((runs[0].manga_title.as_str(), runs[0].chapter_name.as_str()), ("T", "Ch 1"));
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Waiting to translate"), "not started by the worker yet");
}

#[test]
fn log_lines_are_kept_and_mark_it_running() {
    let (db, mut st, ch, _tc) = pressed("log");
    st.on_chapter_translate_log(ch.id, "Started with anthropic · model m".into(), &db);
    st.on_chapter_translate_progress(ch.id, 1, 5);
    let run = &db.list_translate_runs(50).unwrap()[0];
    assert_eq!(run.status, "running");
    assert!(run.log.contains("Started with anthropic"), "{}", run.log);
    assert_eq!(st.chapter_translate_text(&ch).as_deref(), Some("Translating 1/5"));
    let (title, text, active) = notice(&st).expect("a notification");
    assert!(active);
    assert_eq!(title, "Translating T · Ch 1");
    assert!(text.contains("Page 1 of 5"), "{text}");
}

#[test]
fn a_failure_keeps_its_reason_and_says_so() {
    let (db, mut st, ch, _tc) = pressed("fail2");
    st.on_chapter_translate_log(ch.id, "Started".into(), &db);
    st.on_chapter_translated(ch.id, Some("the model refused to translate. It said: no".into()), 0, &db);
    let run = &db.list_translate_runs(50).unwrap()[0];
    assert_eq!(run.status, "failed");
    assert_eq!(run.error, "the model refused to translate. It said: no");
    assert!(run.finished_ms > 0);
    let (title, text, active) = notice(&st).unwrap();
    assert!(!active);
    assert_eq!(title, "Translation failed: T · Ch 1");
    assert!(text.contains("refused"), "{text}");
}

#[test]
fn a_cancelled_run_says_cancelled() {
    let (db, mut st, ch, _tc) = pressed("cancel2");
    st.cancel_translate(ch.id, &db);
    assert_eq!(db.list_translate_runs(50).unwrap()[0].status, "cancelled");
}

#[test]
fn runs_left_open_when_the_app_closed_say_so() {
    let (db, _st, _ch, _tc) = pressed("closed");
    let mut fresh = AppState::new(3.0);
    fresh.load_from_db(&db);
    let run = &db.list_translate_runs(50).unwrap()[0];
    assert_eq!(run.status, "stopped");
    assert_eq!(run.error, "the app was closed before it finished");
}

#[test]
fn the_translations_page_lists_runs_and_opens_a_log() {
    let (db, mut st, ch, _tc) = pressed("page");
    st.on_chapter_translate_log(ch.id, "Page 1 of 1: 3 text boxes".into(), &db);
    st.on_chapter_translated(ch.id, Some("timed out".into()), 0, &db);
    st.open_translations(&db);
    assert_eq!(st.screen, Screen::Translations);
    assert_eq!(st.translate_runs.len(), 1);
    let y = st.header_bottom() + TL_RUN_ROW_H * st.density * 0.5;
    st.handle_tap(st.width * 0.5, y, 0, &db);
    assert_eq!(st.screen, Screen::TranslationLog);
    assert_eq!(st.translate_log_run.as_ref().map(|r| r.chapter_id), Some(ch.id));
    st.cmds.clear();
    st.copy_translate_log();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CopyToClipboard { text, .. } if text.contains("Page 1 of 1") && text.contains("timed out"))));
}

#[test]
fn retry_queues_the_chapter_again_from_the_log_page() {
    let (db, mut st, ch, _tc) = pressed("retry");
    db.set_chapter_downloaded(ch.id, &_tc.path()).ok();
    st.on_chapter_translated(ch.id, Some("timed out".into()), 0, &db);
    st.detail_manga = None; // the log page is reached from anywhere
    st.open_translations(&db);
    let run = st.translate_runs[0].clone();
    st.open_translate_log(run.id, &db);
    st.cmds.clear();
    st.retry_translate_run(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::TranslateChapter { chapter_id, .. } if *chapter_id == ch.id)));
    assert_eq!(db.list_translate_runs(50).unwrap().len(), 2, "a new run is recorded");
    let shown = st.translate_log_run.as_ref().map(|r| r.id);
    assert_ne!(shown, Some(run.id), "the page follows the new run");
    assert_eq!(st.screen, Screen::TranslationLog);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Translations, "back goes to the list, not to the old run");
}

#[test]
fn a_failure_the_worker_explained_is_not_written_twice() {
    let (db, mut st, ch, _tc) = pressed("twice");
    st.on_chapter_translate_log(ch.id, "Stopped after 9 s: the model refused".into(), &db);
    st.on_chapter_translated(ch.id, Some("the model refused".into()), 0, &db);
    let log = db.list_translate_runs(50).unwrap()[0].log.clone();
    assert_eq!(log.matches("the model refused").count(), 1, "{log}");
}

#[test]
fn a_failure_before_the_worker_began_is_written() {
    let (db, mut st, ch, _tc) = pressed("early");
    st.on_chapter_translated(ch.id, Some("no pack".into()), 0, &db);
    assert!(db.list_translate_runs(50).unwrap()[0].log.contains("Failed: no pack"));
}

#[test]
fn the_ai_service_rows_have_labels_and_values_but_no_explaining_sentence() {
    let (_db, mut st) = state();
    for kind in ["anthropic", "openai"] {
        st.settings.translate_kind = kind.into();
        for (label, desc, _) in st.ai_service_rows() {
            assert!(!desc.contains("Only for"), "{label}: {desc}");
        }
    }
    st.settings.translate_kind = "anthropic".into();
    assert_eq!(st.ai_service_rows()[1].1, "", "the address row of a service with its own address says nothing");
}

#[test]
fn translate_from_per_title_overrides_the_source_tag_and_is_remembered() {
    let (db, mut st) = ready_state();
    st.sources = vec![SourceInfo { id: 6, name: "E".into(), lang: "en".into(), ..Default::default() }];
    st.on_translate_pack(vec![Script::Japanese, Script::Latin], true);
    let m = MangaItem { id: 9, source_id: 6, url: "/m".into(), title: "T".into(), ..Default::default() };
    // Automatic: the source's tag, as before.
    assert_eq!(st.script_for_manga(&m), Ok(Script::Latin));
    // The person says the pages are Japanese.
    st.set_translate_from(9, Some(Script::Japanese), &db);
    assert_eq!(st.script_for_manga(&m), Ok(Script::Japanese));
    // Another title is not touched.
    let other = MangaItem { id: 10, ..m.clone() };
    assert_eq!(st.script_for_manga(&other), Ok(Script::Latin));
    // Remembered through a restart.
    let loaded = db.load_settings();
    assert_eq!(loaded.translate_from.get(&9).map(String::as_str), Some("ja"));
    // A chosen reader that is not downloaded says so by name.
    st.on_translate_pack(vec![Script::Latin], true);
    assert!(st.script_for_manga(&m).unwrap_err().contains("Read Japanese"));
    // Automatic again forgets the choice.
    st.set_translate_from(9, None, &db);
    assert_eq!(st.script_for_manga(&m), Ok(Script::Latin));
    assert!(!db.load_settings().translate_from.contains_key(&9));
}

#[test]
fn a_local_title_can_say_what_its_pages_are() {
    let (db, mut st) = ready_state();
    let m = MangaItem { id: 3, source_id: LOCAL_SOURCE_ID, url: "/l".into(), title: "L".into(), ..Default::default() };
    // Two readers installed and no language: asked to choose, as before.
    assert!(st.script_for_manga(&m).is_err());
    st.set_translate_from(3, Some(Script::Korean), &db);
    assert_eq!(st.script_for_manga(&m), Ok(Script::Korean));
}

#[test]
fn the_more_list_offers_translate_from_and_its_list_ticks_the_choice() {
    let (db, mut st) = ready_state();
    st.detail_manga = Some(MangaItem { id: 9, source_id: 6, url: "/m".into(), title: "T".into(), ..Default::default() });
    st.open_more_menu(&db);
    let items = st.title_menu_items();
    assert!(items.iter().any(|i| i.label == "Translate from" && i.act == TitleAct::TranslateFrom), "{:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
    st.title_menu = Some(TitleMenu::TranslateFrom);
    let labels: Vec<_> = st.title_menu_items().into_iter().map(|i| (i.label, i.tick)).collect();
    assert_eq!(labels[0], ("Automatic".to_string(), Some(true)), "{labels:?}");
    assert_eq!(labels.len(), 5, "{labels:?}");
    st.set_translate_from(9, Some(Script::Chinese), &db);
    let labels: Vec<_> = st.title_menu_items().into_iter().map(|i| (i.label, i.tick)).collect();
    assert_eq!(labels[0].1, Some(false));
    assert!(labels.iter().any(|(l, t)| l == "Chinese" && *t == Some(true)), "{labels:?}");
}

#[test]
fn the_translate_from_list_opens_as_a_glass_menu_like_the_more_list() {
    let (db, mut st) = ready_state();
    st.detail_manga = Some(MangaItem { id: 9, source_id: 6, url: "/m".into(), title: "T".into(), ..Default::default() });
    st.open_more_menu(&db);
    st.open_title_menu(TitleMenu::TranslateFrom);
    assert_eq!(st.menu_goal(), if st.title_flow_on() { 1.0 } else { 0.0 });
    assert!(st.title_menu_view().is_some(), "a list to draw");
}
