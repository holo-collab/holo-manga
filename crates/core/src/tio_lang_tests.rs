//! Languages of the Torrentio add-on's versions: the words on a row, hiding what is not wanted,
//! the three settings rows, starting the video on the chosen sound and subtitles, and the
//! loading words. With the add-on's new fields absent everything is as it was.

use super::*;
use crate::addons::{TORRENTIO_ANIME, TORRENTIO_FILMS};
use crate::player::{FileTrack, TorrentStage, TorrentStats, TrackKind};

const H1: &str = "091b1b30d24c4d41759da1b0e24ddfffc89925c4";
const H2: &str = "a779fa75a779fa75a779fa75a779fa75a779fa75";
const H3: &str = "88594aaa88594aaa88594aaa88594aaa88594aaa";

fn v(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// ---- the words on a row ----

#[test]
fn a_row_names_one_or_two_languages_and_counts_more() {
    assert_eq!(row_language_text(&v(&["ja"]), "single"), "Japanese");
    assert_eq!(row_language_text(&v(&["ja", "en"]), "dual"), "Japanese + English");
    assert_eq!(row_language_text(&v(&["ja", "en", "fr"]), "multi"), "Multi (3)");
    assert_eq!(row_language_text(&v(&["ja", "en", "fr", "de", "es"]), "multi"), "Multi (5)");
    // The same language twice is one.
    assert_eq!(row_language_text(&v(&["en", "EN"]), ""), "English");
}

#[test]
fn a_row_without_a_marked_language_says_dual_or_multi_audio_or_nothing() {
    assert_eq!(row_language_text(&[], "dual"), "Dual audio");
    assert_eq!(row_language_text(&[], "multi"), "Multi audio");
    for a in ["single", "unknown", "", "whatever"] {
        assert_eq!(row_language_text(&[], a), "", "audio {a:?}: nothing is added, never 'Unknown'");
    }
    // A marked language wins over the audio word.
    assert_eq!(row_language_text(&v(&["ja"]), "dual"), "Japanese");
}

#[test]
fn an_unknown_code_shows_in_capitals() {
    assert_eq!(row_language_text(&v(&["xx"]), ""), "XX");
    assert_eq!(row_language_text(&v(&["xx", "ja"]), ""), "XX + Japanese");
}

#[test]
fn the_language_stays_on_the_first_line_when_it_fits_and_moves_when_it_does_not() {
    let fits_all = |_: &str| true;
    assert_eq!(place_language("1080p · 2.1 GB · 139 sharers", "Japanese + English", "File.mkv", &fits_all), ("1080p · 2.1 GB · 139 sharers · Japanese + English".to_string(), "File.mkv".to_string()));
    let short = |s: &str| s.chars().count() <= 30;
    assert_eq!(place_language("1080p · 2.1 GB · 139 sharers", "Japanese + English", "File.mkv", &short), ("1080p · 2.1 GB · 139 sharers".to_string(), "Japanese + English · File.mkv".to_string()));
    // No release name: the language is the whole second line.
    assert_eq!(place_language("1080p · 2.1 GB · 139 sharers", "Japanese + English", "", &short), ("1080p · 2.1 GB · 139 sharers".to_string(), "Japanese + English".to_string()));
    // No language: nothing changes, whatever the width.
    assert_eq!(place_language("1080p", "", "File.mkv", &short), ("1080p".to_string(), "File.mkv".to_string()));
}

// ---- hiding ----

#[test]
fn a_version_hides_only_when_it_has_marks_and_none_is_ticked() {
    let ticked = v(&["ja"]);
    assert!(!version_hidden(&v(&["ja"]), &ticked), "its language is ticked");
    assert!(!version_hidden(&v(&["en", "ja"]), &ticked), "one of its languages is ticked");
    assert!(version_hidden(&v(&["en"]), &ticked), "marked, none ticked");
    assert!(version_hidden(&v(&["en", "fr"]), &ticked));
    assert!(!version_hidden(&[], &ticked), "unmarked always stays");
    assert!(!version_hidden(&v(&["en"]), &[]), "nothing ticked hides nothing");
    assert!(!version_hidden(&[], &[]));
    assert!(!version_hidden(&v(&["JA"]), &ticked), "case does not matter");
}

fn row_json(hash: &str, file: i32, title: &str, extra: &str) -> String {
    format!(r#"{{"token":"tio|{hash}|{file}","title":"{title}","detail":"{title}.mkv","url":"","resolution":1080,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1,"sharers":5{extra}}}"#)
}

fn answer(rows: &[String]) -> String {
    format!(r#"[{{"name":"Torrentio","lazy":false,"token":"tio|series/kitsu:46474:1","videos":[{}]}}]"#, rows.join(","))
}

/// Seven versions: ja, en, fr, unmarked, ja+en, dual-audio unmarked, en (the last two of them).
fn marked() -> String {
    answer(&[
        row_json(H1, 1, "A1080", r#","languages":["ja"],"audio_kind":"single","sub_languages":["en"]"#),
        row_json(H2, 2, "B1080", r#","languages":["en"],"audio_kind":"single","sub_languages":[]"#),
        row_json(H3, 3, "C720", r#","languages":["fr"],"audio_kind":"single","sub_languages":[]"#),
        row_json(H1, 4, "D720", ""),
        row_json(H2, 5, "E720", r#","languages":["ja","en"],"audio_kind":"dual","sub_languages":[]"#),
        row_json(H3, 6, "F480", r#","languages":[],"audio_kind":"dual","sub_languages":[]"#),
        row_json(H1, 7, "G480", r#","languages":["en"],"audio_kind":"single","sub_languages":[]"#),
    ])
}

#[test]
fn the_three_new_fields_are_read_and_absent_ones_are_empty() {
    let vs = crate::player::parse_videos(&format!("[{},{}]", row_json(H1, 1, "A", r#","languages":["ja","en"],"audio_kind":"dual","sub_languages":["id"]"#), row_json(H2, 2, "B", "")));
    assert_eq!(vs[0].languages, v(&["ja", "en"]));
    assert_eq!(vs[0].audio_kind, "dual");
    assert_eq!(vs[0].sub_languages, v(&["id"]));
    assert!(vs[1].languages.is_empty() && vs[1].audio_kind.is_empty() && vs[1].sub_languages.is_empty());
}

fn player(source: i64) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.torrentio_ready = true;
    let m = db.upsert_manga(&MangaItem { source_id: source, url: "kitsu:46474".into(), title: "Sousou no Frieren".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "series/kitsu:46474:1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_player_now(m, chs, 0);
    st.cmds.clear();
    (db, st)
}

fn ticked(st: &mut AppState, codes: &str) {
    st.settings.torrentio_show_langs = codes.to_string();
}

fn names(st: &AppState) -> Vec<String> {
    st.jump_rows().unwrap().rows.iter().map(|r| r.name.clone()).collect()
}

fn tap_row(st: &mut AppState, db: &MangaDb, i: usize) {
    // A long list scrolls: the row is brought into view first.
    let l = st.jump_layout().unwrap();
    let r = st.jump_row_rect(i).unwrap();
    if r.y < l.list.y || r.y + r.h > l.list.y + l.list.h {
        st.jump_scroll = (i as f32 * l.row_h - l.row_h).clamp(0.0, st.jump_max_scroll());
    }
    let r = st.jump_row_rect(i).expect("the row is on screen");
    assert!(r.y >= l.list.y - 0.5 && r.y + r.h <= l.list.y + l.list.h + 0.5, "row {i} is inside the list");
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1_000, db);
    st.on_touch(2, x, y, 1_030, db);
}

#[test]
fn rows_carry_their_language_and_with_no_marks_the_list_is_as_before() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    let rows = st.version_rows();
    assert_eq!(rows[0].lang, "Japanese");
    assert_eq!(rows[3].lang, "", "no marks, no audio word: nothing");
    assert_eq!(rows[4].lang, "Japanese + English");
    assert_eq!(rows[5].lang, "Dual audio");
    // The title is what the add-on wrote, untouched.
    assert_eq!(rows[0].title, "A1080");
    st.open_versions_list();
    let l = st.jump_rows().unwrap();
    assert_eq!(l.rows.len(), 7, "nothing ticked hides nothing");
    assert_eq!(l.count, "7 versions");
    assert_eq!(l.rows[4].lang, "Japanese + English");
    assert!(l.rows.iter().all(|r| r.idx != usize::MAX));
}

#[test]
fn fields_absent_means_todays_list() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&answer(&[row_json(H1, 1, "A", ""), row_json(H2, 2, "B", "")]), "");
    ticked(&mut st, "ja");
    st.open_versions_list();
    let l = st.jump_rows().unwrap();
    assert_eq!(l.rows.len(), 2, "unmarked versions always stay, even with a language ticked");
    assert_eq!(l.count, "2 versions");
    assert!(l.rows.iter().all(|r| r.lang.is_empty()));
}

#[test]
fn ticked_languages_hide_the_others_and_a_last_row_shows_them() {
    let (db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    ticked(&mut st, "ja");
    st.open_versions_list();
    // Shown: A (ja), D (unmarked), E (ja+en), F (dual audio, no marks). Hidden: B, C, G.
    assert_eq!(names(&st), ["A1080", "D720", "E720", "F480", "Show 3 hidden versions"]);
    let l = st.jump_rows().unwrap();
    assert_eq!(l.count, "7 versions · 3 hidden");
    assert!(l.versions);
    // Nothing is picked yet and the last row is not a version.
    assert!(l.rows[4].idx == usize::MAX && !l.rows[4].heading);
    // Pressing it shows them all, in their normal places, for as long as the panel is open.
    let n = l.rows.len();
    tap_row(&mut st, &db, n - 1);
    assert!(st.jump_open, "the panel stays open");
    assert_eq!(names(&st), ["A1080", "B1080", "C720", "D720", "E720", "F480", "G480"]);
    assert_eq!(st.jump_rows().unwrap().count, "7 versions");
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::ResolveVideo { .. })), "showing them starts nothing");
    // Opened again: hidden again.
    st.close_jump_list();
    st.open_versions_list();
    assert_eq!(names(&st).len(), 5);
}

#[test]
fn one_hidden_version_reads_in_the_singular() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&answer(&[row_json(H1, 1, "A", r#","languages":["ja"]"#), row_json(H2, 2, "B", r#","languages":["fr"]"#)]), "");
    ticked(&mut st, "ja");
    st.open_versions_list();
    assert_eq!(names(&st), ["A", "Show 1 hidden version"]);
    assert_eq!(st.jump_rows().unwrap().count, "2 versions · 1 hidden");
}

#[test]
fn a_pick_in_a_filtered_list_plays_the_version_that_was_tapped() {
    let (db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    ticked(&mut st, "ja");
    st.open_versions_list();
    // The list is A, D, E, F, show-hidden: the third row is E720 (file 5).
    tap_row(&mut st, &db, 2);
    let want = format!("tio|{H2}|5");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if *token == want)), "{:?}", st.cmds.len());
}

#[test]
fn hiding_everything_shows_everything_with_a_one_line_note() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&answer(&[row_json(H1, 1, "A", r#","languages":["en"]"#), row_json(H2, 2, "B", r#","languages":["fr"]"#)]), "");
    ticked(&mut st, "ja");
    st.open_versions_list();
    let l = st.jump_rows().unwrap();
    assert!(l.rows[0].heading, "the note is a heading row, not a choice");
    assert_eq!(l.rows[0].name, "None are in your languages. All are shown.");
    assert_eq!(l.rows.len(), 3);
    assert_eq!(l.rows[1].name, "A");
    assert_eq!(l.rows[2].name, "B");
    assert!(l.rows.iter().all(|r| r.idx != usize::MAX));
    assert_eq!(l.count, "2 versions");
}

#[test]
fn the_current_version_is_always_kept_in_view() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    st.player.as_mut().unwrap().current = Some((0, 1));
    ticked(&mut st, "ja");
    st.open_versions_list();
    // The playing one (B, English) would be hidden: it stays, so the tick has a row to stand on.
    assert!(names(&st).contains(&"B1080".to_string()));
    assert!(st.jump_rows().unwrap().rows.iter().any(|r| r.current));
}

fn page_pick(st: &mut AppState, db: &MangaDb, json: &str) {
    let m = db
        .upsert_manga(&MangaItem { source_id: TORRENTIO_FILMS, url: "tt1254207".into(), title: "Big Buck Bunny".into(), kind: 1, ..Default::default() })
        .unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "movie/tt1254207".into(), name: "Big Buck Bunny".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    st.screen = Screen::Main(MainTab::Library);
    st.open_manga_detail(m, db);
    st.detail_loading = false;
    st.fit_frame();
    let (m, chs) = (st.detail_manga.clone().unwrap(), st.detail_chapters.clone());
    st.open_pre_pick(m, chs, 0);
    st.on_videos_loaded(json, "");
}

#[test]
fn the_pick_over_a_page_hides_and_shows_the_same_way() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.torrentio_ready = true;
    ticked(&mut st, "ja");
    let json = marked().replace("tio|series/kitsu:46474:1", "tio|movie/tt1254207");
    page_pick(&mut st, &db, &json);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::PickList));
    assert_eq!(names(&st), ["A1080", "D720", "E720", "F480", "Show 3 hidden versions"]);
    assert_eq!(st.jump_rows().unwrap().count, "7 versions · 3 hidden");
    assert_eq!(st.jump_rows().unwrap().rows[0].lang, "Japanese");
    tap_row(&mut st, &db, 4);
    assert_eq!(names(&st).len(), 7);
    assert!(st.pre_pick.is_some(), "still the pick over the page");
    // A pick of a row of the filtered list starts that version.
    st.close_jump_list();
    page_pick(&mut st, &db, &json);
    tap_row(&mut st, &db, 1);
    let want = format!("tio|{H1}|4");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if *token == want)));
}

#[test]
fn the_playing_row_keeps_its_language_after_the_address_arrives() {
    let (_db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    st.pick_version(0);
    let url = format!("http://127.0.0.1:1/s/stream/{H1}/1/x.mkv");
    st.on_video_resolved_for(&format!("tio|{H1}|1"), &format!(r#"{{"token":"tio|{H1}|1","title":"x.mkv","detail":"","url":"{url}","resolution":0,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1,"sharers":3}}"#), "");
    let rows = st.version_rows();
    assert_eq!(rows[0].lang, "Japanese");
    assert!(rows[0].current);
}

// ---- the settings rows ----

fn settings_state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.media_kind = MediaKind::Anime;
    st.on_torrentio_present(true);
    st.cmds.clear();
    (db, st)
}

fn row(st: &AppState, title: &str) -> (usize, String, SetRowKind) {
    let rows = st.settings_rows(SettingsSection::Torrentio);
    let i = rows.iter().position(|r| r.0 == title).unwrap_or_else(|| panic!("no row {title}"));
    (i, rows[i].1.clone(), rows[i].2.clone())
}

fn value(st: &AppState, title: &str) -> String {
    match row(st, title).2 {
        SetRowKind::Value(s) => s,
        other => panic!("{title}: {other:?}"),
    }
}

#[test]
fn the_languages_rows_start_on_their_defaults() {
    let (_db, st) = settings_state();
    assert_eq!(value(&st, "Show versions in"), "All languages");
    assert_eq!(value(&st, "Sound starts in"), "Video's own");
    assert_eq!(value(&st, "Subtitles start in"), "Video's own");
}

#[test]
fn the_languages_rows_are_not_there_without_the_addon() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.settings.setup_done = true;
    let _ = &db;
    assert!(st.settings_rows(SettingsSection::Torrentio).is_empty());
}

#[test]
fn the_show_list_offers_sixteen_languages_in_alphabetical_order_and_ticks_any_number() {
    let (db, mut st) = settings_state();
    st.open_torrentio_settings();
    let (i, _, _) = row(&st, "Show versions in");
    st.on_torrentio_row(i, &db);
    assert!(st.jump_open);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::LanguageList));
    let l = st.jump_rows().unwrap();
    // "All languages" first, then sixteen.
    assert_eq!(l.rows.len(), 17);
    assert_eq!(l.rows[0].name, "All languages");
    let langs: Vec<&str> = l.rows[1..].iter().map(|r| r.name.as_str()).collect();
    let mut sorted = langs.clone();
    sorted.sort();
    assert_eq!(langs, sorted, "alphabetical");
    assert_eq!(langs.len(), 16);
    assert!(langs.contains(&"Japanese") && langs.contains(&"English") && langs.contains(&"Indonesian"));
    // Nothing ticked: "All languages" is the marked one.
    assert!(l.rows[0].current && l.rows[1..].iter().all(|r| !r.current));
    // Tick Japanese, then English: the panel stays open and both are ticked.
    let at = |st: &AppState, n: &str| st.jump_rows().unwrap().rows.iter().position(|r| r.name == n).unwrap();
    let j = at(&st, "Japanese");
    tap_row(&mut st, &db, j);
    assert!(st.jump_open);
    let e = at(&st, "English");
    tap_row(&mut st, &db, e);
    assert_eq!(st.settings.torrentio_show_langs, "en,ja", "kept in the list's order, as codes");
    let l = st.jump_rows().unwrap();
    assert!(l.rows.iter().filter(|r| r.current).count() == 2 && !l.rows[0].current);
    // Untick Japanese.
    let j = at(&st, "Japanese");
    tap_row(&mut st, &db, j);
    assert_eq!(st.settings.torrentio_show_langs, "en");
    // "All languages" clears the ticks.
    tap_row(&mut st, &db, 0);
    assert_eq!(st.settings.torrentio_show_langs, "");
    // It is saved with the other settings.
    let th = at(&st, "Thai");
    tap_row(&mut st, &db, th);
    assert_eq!(db.load_settings().torrentio_show_langs, "th");
}

#[test]
fn the_row_value_reads_all_languages_or_the_names() {
    let (_db, mut st) = settings_state();
    st.settings.torrentio_show_langs = "ja".into();
    assert_eq!(value(&st, "Show versions in"), "Japanese");
    st.settings.torrentio_show_langs = "en,ja".into();
    assert_eq!(value(&st, "Show versions in"), "2 languages");
    st.settings.torrentio_show_langs = "en,fr,ja".into();
    assert_eq!(value(&st, "Show versions in"), "3 languages");
}

#[test]
fn the_sound_and_subtitle_lists_pick_one_and_close() {
    let (db, mut st) = settings_state();
    st.open_torrentio_settings();
    let (i, _, _) = row(&st, "Sound starts in");
    st.on_torrentio_row(i, &db);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::LanguageList));
    let l = st.jump_rows().unwrap();
    assert_eq!(l.rows[0].name, "The video's own choice");
    assert!(l.rows[0].current);
    assert_eq!(l.rows.len(), 17);
    let ja = l.rows.iter().position(|r| r.name == "Japanese").unwrap();
    tap_row(&mut st, &db, ja);
    assert!(!st.jump_open, "one pick closes it");
    assert_eq!(st.settings.torrentio_sound_lang, "ja");
    assert_eq!(value(&st, "Sound starts in"), "Japanese");
    assert_eq!(db.load_settings().torrentio_sound_lang, "ja");
    // Subtitles: own choice, Off, then the languages.
    let (i, _, _) = row(&st, "Subtitles start in");
    st.on_torrentio_row(i, &db);
    let l = st.jump_rows().unwrap();
    assert_eq!(l.rows[0].name, "The video's own choice");
    assert_eq!(l.rows[1].name, "Off");
    assert_eq!(l.rows.len(), 18);
    tap_row(&mut st, &db, 1);
    assert_eq!(st.settings.torrentio_sub_lang, "off");
    assert_eq!(value(&st, "Subtitles start in"), "Off");
    st.on_torrentio_row(i, &db);
    let en = st.jump_rows().unwrap().rows.iter().position(|r| r.name == "English").unwrap();
    tap_row(&mut st, &db, en);
    assert_eq!(st.settings.torrentio_sub_lang, "en");
    assert_eq!(db.load_settings().torrentio_sub_lang, "en");
    // Back to the video's own choice.
    st.on_torrentio_row(i, &db);
    tap_row(&mut st, &db, 0);
    assert_eq!(st.settings.torrentio_sub_lang, "");
}

#[test]
fn removing_the_addon_puts_the_language_settings_back() {
    let (_db, mut st) = settings_state();
    st.settings.torrentio_show_langs = "ja".into();
    st.settings.torrentio_sound_lang = "ja".into();
    st.settings.torrentio_sub_lang = "off".into();
    st.torrentio_settings_forgotten();
    assert!(st.settings.torrentio_show_langs.is_empty() && st.settings.torrentio_sound_lang.is_empty() && st.settings.torrentio_sub_lang.is_empty());
}

// ---- starting on the chosen language ----

fn track(id: i64, kind: TrackKind, lang: &str, label: &str) -> FileTrack {
    FileTrack { id, kind, lang: lang.into(), label: label.into(), can_show: true }
}

#[test]
fn the_start_track_matches_two_and_three_letter_codes() {
    let tracks = vec![track(1, TrackKind::Audio, "jpn", ""), track(2, TrackKind::Audio, "eng", "Dub"), track(1, TrackKind::Sub, "en", ""), track(2, TrackKind::Sub, "ind", "")];
    assert_eq!(start_track(&tracks, TrackKind::Audio, "en"), Some(2));
    assert_eq!(start_track(&tracks, TrackKind::Audio, "ja"), Some(1));
    assert_eq!(start_track(&tracks, TrackKind::Sub, "id"), Some(2));
    assert_eq!(start_track(&tracks, TrackKind::Sub, "en"), Some(1));
    assert_eq!(start_track(&tracks, TrackKind::Audio, "fr"), None, "no track in it");
    assert_eq!(start_track(&tracks, TrackKind::Audio, ""), None, "no choice, no track");
    // Regions and the other three-letter forms.
    let t2 = vec![track(5, TrackKind::Audio, "ja-JP", ""), track(6, TrackKind::Audio, "fre", ""), track(7, TrackKind::Audio, "zho", "")];
    assert_eq!(start_track(&t2, TrackKind::Audio, "ja"), Some(5));
    assert_eq!(start_track(&t2, TrackKind::Audio, "fr"), Some(6));
    assert_eq!(start_track(&t2, TrackKind::Audio, "zh"), Some(7));
    // Not "und".
    assert_eq!(start_track(&[track(1, TrackKind::Audio, "und", "")], TrackKind::Audio, "en"), None);
    // Subtitles: a plain track beats "Signs and songs" in the same language.
    let t3 = vec![track(1, TrackKind::Sub, "eng", "Signs & Songs"), track(2, TrackKind::Sub, "eng", "Full")];
    assert_eq!(start_track(&t3, TrackKind::Sub, "en"), Some(2));
    let t4 = vec![track(1, TrackKind::Sub, "eng", "Signs & Songs")];
    assert_eq!(start_track(&t4, TrackKind::Sub, "en"), Some(1), "better than none");
}

fn playing(source: i64, tokenless: bool) -> (MangaDb, AppState) {
    let (db, mut st) = player(source);
    let token = if tokenless { "9|0|0".to_string() } else { format!("tio|{H1}|1") };
    let video = crate::player::VideoOption { token, title: "1080p".into(), url: "http://127.0.0.1:1/x.mkv".into(), ..Default::default() };
    let p = st.player.as_mut().unwrap();
    p.servers = vec![crate::player::Server { name: "S".into(), token: "t".into(), lazy: false, videos: vec![video] }];
    p.current = Some((0, 0));
    p.started = true;
    st.cmds.clear();
    (db, st)
}

fn file_tracks() -> Vec<FileTrack> {
    vec![track(1, TrackKind::Sub, "eng", ""), track(2, TrackKind::Sub, "ind", ""), track(1, TrackKind::Audio, "jpn", ""), track(2, TrackKind::Audio, "eng", "Dub")]
}

fn set_tracks(st: &AppState) -> Vec<(TrackKind, Option<i64>)> {
    st.cmds.iter().filter_map(|c| if let AppCmd::SetFileTrack { kind, id } = c { Some((*kind, *id)) } else { None }).collect()
}

#[test]
fn an_addon_video_starts_on_the_chosen_sound_and_subtitles_once() {
    let (_db, mut st) = playing(TORRENTIO_ANIME, false);
    st.settings.torrentio_sound_lang = "en".into();
    st.settings.torrentio_sub_lang = "id".into();
    // The player picked Japanese and no subtitles by itself.
    st.on_file_tracks(file_tracks(), None, Some(1));
    let cmds = set_tracks(&st);
    assert!(cmds.contains(&(TrackKind::Audio, Some(2))), "{cmds:?}");
    assert!(cmds.contains(&(TrackKind::Sub, Some(2))), "{cmds:?}");
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.file_audio, p.file_sub), (Some(2), Some(2)));
    // The person picks by hand: it is never switched again.
    st.cmds.clear();
    st.player.as_mut().unwrap().file_audio = Some(1);
    st.pick_subtitle_row(0);
    st.cmds.clear();
    st.on_file_tracks(file_tracks(), Some(1), Some(1));
    assert!(!set_tracks(&st).iter().any(|c| *c == (TrackKind::Audio, Some(2))), "{:?}", set_tracks(&st));
}

#[test]
fn off_turns_the_files_subtitles_off_once() {
    let (_db, mut st) = playing(TORRENTIO_ANIME, false);
    st.settings.torrentio_sub_lang = "off".into();
    st.on_file_tracks(file_tracks(), Some(1), Some(1));
    assert!(set_tracks(&st).contains(&(TrackKind::Sub, None)));
    assert_eq!(st.player.as_ref().unwrap().file_sub, None);
    assert!(st.player.as_ref().unwrap().file_sub_decided);
}

#[test]
fn a_language_the_file_does_not_have_changes_nothing() {
    let (_db, mut st) = playing(TORRENTIO_ANIME, false);
    st.settings.torrentio_sound_lang = "fr".into();
    st.settings.torrentio_sub_lang = "fr".into();
    st.on_file_tracks(file_tracks(), Some(1), Some(1));
    assert!(set_tracks(&st).is_empty(), "{:?}", set_tracks(&st));
    assert!(!st.player.as_ref().unwrap().file_audio_decided, "the person may still choose");
}

#[test]
fn the_own_choice_and_other_sites_are_left_alone() {
    // Own choice (the default): nothing is switched.
    let (_db, mut st) = playing(TORRENTIO_ANIME, false);
    st.settings.player_subs_on = false;
    st.on_file_tracks(file_tracks(), None, Some(1));
    assert!(set_tracks(&st).is_empty());
    // Another site's video: the settings are not looked at.
    let (_db, mut st) = playing(5, true);
    st.settings.player_subs_on = false;
    st.settings.torrentio_sound_lang = "en".into();
    st.settings.torrentio_sub_lang = "off".into();
    st.on_file_tracks(file_tracks(), Some(1), Some(1));
    assert!(set_tracks(&st).is_empty(), "{:?}", set_tracks(&st));
    assert_eq!(st.player.as_ref().unwrap().file_audio, Some(1));
}

// ---- the loading words ----

fn stage_stats(stage: TorrentStage, sharers: u32, down: u64) -> TorrentStats {
    TorrentStats { down_bps: down, sharers, have_bytes: 0, waited_ms: 1_000, stage, ..Default::default() }
}

fn loading() -> (MangaDb, AppState) {
    let (db, mut st) = player(TORRENTIO_ANIME);
    st.on_videos_loaded(&marked(), "");
    st.pick_version(0);
    (db, st)
}

#[test]
fn the_loading_line_says_the_stage_in_plain_words() {
    let (_db, mut st) = loading();
    st.on_torrent_stats(stage_stats(TorrentStage::Finding, 0, 0));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Finding sharers"));
    st.on_torrent_stats(stage_stats(TorrentStage::FileList, 0, 0));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Getting the file list"));
    st.on_torrent_stats(stage_stats(TorrentStage::Connecting, 2, 0));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Connecting"));
    st.on_torrent_stats(stage_stats(TorrentStage::Receiving, 37, 2_400_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("2.4 MB/s · 37 sharers"));
}

#[test]
fn without_a_stage_the_words_are_todays() {
    let (_db, mut st) = loading();
    st.on_torrent_stats(stage_stats(TorrentStage::None, 0, 0));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Looking for sharers"));
    st.on_torrent_stats(stage_stats(TorrentStage::None, 37, 2_400_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("2.4 MB/s · 37 sharers"));
}

#[test]
fn the_stage_word_is_read_from_the_stats_answer() {
    let (_db, mut st) = loading();
    let ans = |stage: &str| format!(r#"{{"state":"finding","down_bps":0,"sharers":0,"have_bytes":0,"waited_ms":100,"since_last_byte_ms":0,"error":"","stage":"{stage}"}}"#);
    st.on_torrent_stats_json(&ans("getting file list"));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Getting the file list"));
    st.on_torrent_stats_json(&ans("finding sharers"));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Finding sharers"));
    st.on_torrent_stats_json(&ans("connecting"));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Connecting"));
    // A word the app does not know is as no word.
    st.on_torrent_stats_json(&ans("brewing tea"));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Looking for sharers"));
    // Paused on mobile data still says so.
    st.on_torrent_stats_json(r#"{"state":"blocked","stage":"connecting"}"#);
    assert_eq!(st.player_torrent_line().as_deref(), Some("Paused on mobile data"));
}

#[test]
fn the_chosen_subtitle_language_skips_a_picture_in_that_language() {
    let (_db, mut st) = playing(TORRENTIO_ANIME, false);
    st.settings.player_subs_on = false;
    st.settings.torrentio_sub_lang = "en".into();
    let picture = FileTrack { can_show: false, ..track(1, TrackKind::Sub, "eng", "") };
    st.on_file_tracks(vec![picture, track(2, TrackKind::Sub, "eng", "")], Some(1), None);
    assert!(set_tracks(&st).contains(&(TrackKind::Sub, Some(2))), "{:?}", set_tracks(&st));
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(2));
}
