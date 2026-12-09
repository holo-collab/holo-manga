//! Subtitle and spoken-language tracks inside the playing file: the player's subtitle button
//! lists them with the separate subtitle files a source hands over, and picking one sends it to
//! the player. A video without such tracks lists exactly what it did before.

use super::media_bars_tests::player;
use super::*;
use crate::player::{FileTrack, TrackKind};

fn track(id: i64, kind: TrackKind, lang: &str, label: &str) -> FileTrack {
    FileTrack { id, kind, lang: lang.into(), label: label.into(), can_show: true }
}

/// Two sound tracks (Japanese first) and one English subtitle track, as `tracks.mkv` has them.
fn mkv() -> Vec<FileTrack> {
    vec![track(1, TrackKind::Audio, "jpn", ""), track(2, TrackKind::Audio, "eng", ""), track(1, TrackKind::Sub, "eng", "")]
}

/// The phone sideways with the source's English file and no subtitle chosen yet.
fn fresh() -> (MangaDb, AppState) {
    let (db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = false;
    st.player.as_mut().unwrap().sub_track = None;
    (db, st)
}

fn names(st: &AppState) -> Vec<String> {
    st.subtitle_rows().into_iter().map(|r| r.name).collect()
}

fn sent(st: &AppState) -> Vec<(TrackKind, Option<i64>)> {
    st.cmds.iter().filter_map(|c| if let AppCmd::SetFileTrack { kind, id } = c { Some((*kind, *id)) } else { None }).collect()
}

#[test]
fn a_video_without_tracks_lists_exactly_what_it_did_before() {
    let (_db, mut st) = player(Look::Modern);
    // The fetched English file, then Off first: the same lines in the same order.
    assert_eq!(names(&st), vec!["Off".to_string(), "English".to_string()]);
    let words: Vec<String> = st.subtitle_rows().into_iter().map(|r| r.detail).collect();
    // One kind of source only: nothing to tell apart, so the grey lines are not there.
    assert!(words.iter().all(|w| w.is_empty()), "{words:?}");
    // The player still says there is nothing in the file.
    st.on_file_tracks(Vec::new(), None, None);
    assert_eq!(names(&st), vec!["Off".to_string(), "English".to_string()]);
    // Picking the fetched file works as before and sends nothing to the player's own tracks.
    st.cmds.clear();
    st.pick_subtitle_row(0);
    assert_eq!(st.player.as_ref().unwrap().sub_track, None);
    st.pick_subtitle_row(1);
    assert_eq!(st.player.as_ref().unwrap().sub_track, Some(0));
    assert!(sent(&st).is_empty());
    // Opening shows Off and the file, drawn by the shared list.
    st.open_subtitles_list();
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Subtitles));
    assert_eq!(st.jump_rows().unwrap().rows.len(), 2);
}

#[test]
fn the_subtitle_list_adds_the_files_own_tracks() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", ""), track(2, TrackKind::Sub, "jpn", "Signs and songs")], None, None);
    // Off, the fetched file, then the file's own, named by language.
    assert_eq!(names(&st), vec!["Off", "English", "English", "Japanese"]);
    let rows = st.subtitle_rows();
    assert_eq!(rows[1].detail, "Subtitle file", "the source's file keeps its place and name");
    assert_eq!(rows[2].detail, "In the video");
    assert_eq!(rows[3].detail, "In the video · Signs and songs");
    // A track with no language tag is numbered.
    st.on_file_tracks(vec![track(5, TrackKind::Sub, "", "")], None, None);
    assert_eq!(names(&st)[2], "Track 1");
    // The one the player shows is marked; Off is marked only when nothing is.
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "")], Some(1), None);
    let cur: Vec<bool> = st.subtitle_rows().iter().map(|r| r.current).collect();
    assert_eq!(cur, vec![false, false, true]);
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "")], None, None);
    assert!(st.subtitle_rows()[0].current);
    // The list that opens has those rows (the shared list part draws it).
    st.open_subtitles_list();
    let l = st.jump_rows().unwrap();
    assert_eq!(l.rows.len(), 3);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Subtitles));
}

#[test]
fn sound_tracks_show_only_when_there_are_two_or_more() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(vec![track(1, TrackKind::Audio, "jpn", "")], None, Some(1));
    assert_eq!(names(&st), vec!["Off", "English"], "one sound track is no choice");
    st.on_file_tracks(mkv(), Some(1), Some(1));
    assert_eq!(names(&st), vec!["Off", "English", "English", "Japanese", "English"]);
    let rows = st.subtitle_rows();
    // The list's heading says "Spoken language"; the rows do not repeat it.
    assert_eq!(rows[3].detail, "");
    assert_eq!(rows[4].detail, "");
    // The playing one is marked among the sound tracks.
    let cur: Vec<bool> = rows.iter().map(|r| r.current).collect();
    assert_eq!(cur, vec![false, false, true, true, false]);
    // A file with two sound tracks and no subtitle track still has the button.
    st.on_file_tracks(vec![track(1, TrackKind::Audio, "jpn", ""), track(2, TrackKind::Audio, "eng", "")], None, Some(1));
    assert!(st.player_shows_subs_button());
}

#[test]
fn picking_a_file_track_sends_it_to_the_player() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.cmds.clear();
    // Rows: Off, fetched English, file English, Japanese sound, English sound.
    st.pick_subtitle_row(2);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(1))]);
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.file_sub, p.sub_track), (Some(1), None));
    // Another language changes the sound track.
    st.cmds.clear();
    st.pick_subtitle_row(4);
    assert_eq!(sent(&st), vec![(TrackKind::Audio, Some(2))]);
    assert_eq!(st.player.as_ref().unwrap().file_audio, Some(2));
    // Off turns the file's subtitles off.
    st.cmds.clear();
    st.pick_subtitle_row(0);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, None)]);
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.file_sub, p.sub_track), (None, None));
    // The fetched file replaces the file's own, and tells the player to let go of it.
    st.pick_subtitle_row(2);
    st.cmds.clear();
    st.pick_subtitle_row(1);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, None)]);
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.file_sub, p.sub_track), (None, Some(0)));
    // Out of range does nothing.
    st.cmds.clear();
    st.pick_subtitle_row(40);
    assert!(st.cmds.is_empty());
}

#[test]
fn the_list_picks_through_a_tap_and_closes() {
    let (db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.cmds.clear();
    st.open_subtitles_list();
    // Rows: Subtitles (heading), Off, English, English, Spoken language (heading), Japanese, English.
    tap_row(&mut st, &db, 5, 1_000);
    assert!(!st.jump_open, "the list closes");
    assert_eq!(sent(&st), vec![(TrackKind::Audio, Some(1))]);
}

#[test]
fn the_subtitle_button_and_the_menu_row_open_that_list() {
    let (db, mut st) = player(Look::Modern);
    let b = st.player_subs_rect();
    assert!(b.w > 0.0);
    st.player.as_mut().unwrap().osd_until = u64::MAX;
    st.on_touch(0, b.x + b.w * 0.5, b.y + b.h * 0.5, 1_000, &db);
    st.on_touch(2, b.x + b.w * 0.5, b.y + b.h * 0.5, 1_050, &db);
    assert!(st.jump_open && !st.player.as_ref().unwrap().drawer_open);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Subtitles));
    assert_eq!(st.jump_rows().unwrap().title, "Subtitles");
    // Back puts it away without leaving the player.
    st.close_jump_list();
    assert!(st.player.is_some());
}

#[test]
fn a_new_video_forgets_the_old_files_tracks() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), Some(1), Some(2));
    st.on_video_resolved(r#"{"token":"9|0|0","title":"720p","url":"https://v/720.m3u8","headers":{},"subtitles":[]}"#, "");
    let p = st.player.as_ref().unwrap();
    assert!(p.file_tracks.is_empty() && p.file_sub.is_none() && p.file_audio.is_none());
}

#[test]
fn a_subtitle_setting_on_shows_the_first_track_of_the_file_once() {
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![track(3, TrackKind::Sub, "eng", "")], None, None);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(3))]);
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(3));
    // Turned off by the person, it is not turned on again by the next report.
    st.pick_subtitle_row(0);
    st.cmds.clear();
    st.on_file_tracks(vec![track(3, TrackKind::Sub, "eng", "")], None, None);
    assert!(sent(&st).is_empty());
    // With the setting off nothing is turned on.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = false;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![track(3, TrackKind::Sub, "eng", "")], None, None);
    assert!(sent(&st).is_empty());
}

#[test]
fn a_player_that_starts_again_gets_the_persons_choice_back() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    st.pick_subtitle_row(4);
    st.cmds.clear();
    // The new player says it chose its own: first sound track, no subtitles.
    st.on_file_tracks(mkv(), None, Some(1));
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(1)), (TrackKind::Audio, Some(2))]);
    // Once it agrees nothing more is sent.
    st.cmds.clear();
    st.on_file_tracks(mkv(), Some(1), Some(2));
    assert!(sent(&st).is_empty());
    // The same when a fetched file took the place of the file's own: nothing is asked.
    st.pick_subtitle_row(1);
    st.cmds.clear();
    st.on_file_tracks(mkv(), None, Some(2));
    assert!(sent(&st).is_empty());
}

// ---- Android: the player hands over the cue on screen; the app draws it ----

#[test]
fn a_cue_from_the_file_is_drawn_like_a_fetched_subtitle() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    let gen0 = st.player.as_ref().unwrap().sub_gen;
    st.on_cue_text(Some("First test line".into()));
    let p = st.player.as_ref().unwrap();
    // The same place a fetched file's text goes, so the same drawing shows it.
    let text = p.sub_text.as_deref().expect("the cue is the subtitle text");
    assert!(text.contains("First test line"));
    assert!(p.sub_gen > gen0, "the drawing re-reads it");
    // It is a plain one-cue subtitle text that shows from the start to the end of the video.
    assert!(text.starts_with("1\n00:00:00,000 --> 99:59:59,000\n"), "{text:?}");
    // A new cue replaces it.
    let gen1 = p.sub_gen;
    st.on_cue_text(Some("Second test line".into()));
    let p = st.player.as_ref().unwrap();
    assert!(p.sub_text.as_deref().unwrap().contains("Second test line") && !p.sub_text.as_deref().unwrap().contains("First"));
    assert!(p.sub_gen > gen1);
}

#[test]
fn off_clears_the_cue() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    st.on_cue_text(Some("First test line".into()));
    // The player ends the cue.
    st.on_cue_text(None);
    assert!(st.player.as_ref().unwrap().sub_text.is_none());
    // Off clears one that is showing, and a late cue from the player does not bring it back.
    st.on_cue_text(Some("Second test line".into()));
    st.pick_subtitle_row(0);
    assert!(st.player.as_ref().unwrap().sub_text.is_none());
    st.on_cue_text(Some("Second test line".into()));
    assert!(st.player.as_ref().unwrap().sub_text.is_none(), "no file track is chosen");
    // A cue with nothing in it is no cue.
    st.pick_subtitle_row(2);
    st.on_cue_text(Some("  ".into()));
    assert!(st.player.as_ref().unwrap().sub_text.is_none());
}

#[test]
fn a_cue_with_markup_shows_as_plain_words() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    st.on_cue_text(Some("Line one\nLine two".into()));
    let text = st.player.as_ref().unwrap().sub_text.clone().unwrap();
    assert!(text.contains("Line one") && text.contains("Line two"));
}

#[test]
fn the_phones_track_list_is_read_as_the_player_wrote_it() {
    let (_db, mut st) = fresh();
    st.on_file_tracks_json(
        r#"{"sub":null,"audio":1,"tracks":[{"id":1,"kind":"audio","lang":"ja","label":""},{"id":2,"kind":"audio","lang":"en","label":"Dub \"x\""},{"id":100,"kind":"sub","lang":"en","label":"Full"}]}"#,
    );
    let p = st.player.as_ref().unwrap();
    assert_eq!(
        p.file_tracks,
        vec![track(1, TrackKind::Audio, "ja", ""), track(2, TrackKind::Audio, "en", "Dub \"x\""), track(100, TrackKind::Sub, "en", "Full")]
    );
    assert_eq!((p.file_sub, p.file_audio), (None, Some(1)));
    assert_eq!(names(&st), vec!["Off", "English", "English", "Japanese", "English"]);
    // A selected subtitle is the one shown.
    st.on_file_tracks_json(r#"{"sub":100,"audio":2,"tracks":[{"id":2,"kind":"audio","lang":"en","label":""},{"id":100,"kind":"sub","lang":"en","label":""}]}"#);
    let p = st.player.as_ref().unwrap();
    assert_eq!((p.file_sub, p.file_audio), (Some(100), Some(2)));
    // Nonsense is no tracks, and does not stop the player.
    st.on_file_tracks_json("not json");
    assert!(st.player.as_ref().unwrap().file_tracks.is_empty());
    st.on_file_tracks_json(r#"{"tracks":[{"id":"x"}]}"#);
    assert!(st.player.as_ref().unwrap().file_tracks.is_empty());
}

#[test]
fn a_new_player_never_reuses_a_subtitle_number_the_drawing_may_still_hold() {
    // The drawing keeps the last parsed subtitle under its number and re-reads only when the
    // number changes; a player that started counting again from zero could show the old one.
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    let mut seen = std::collections::HashSet::new();
    for i in 0..5 {
        st.on_cue_text(Some(format!("Line {i}")));
        seen.insert(st.player.as_ref().unwrap().sub_gen);
        st.on_cue_text(None);
        seen.insert(st.player.as_ref().unwrap().sub_gen);
    }
    // Another video in the same app run.
    let m = st.player.as_ref().unwrap().manga.clone();
    let eps = st.player.as_ref().unwrap().episodes.clone();
    st.open_player(m, eps, 0);
    let mut later = vec![st.player.as_ref().unwrap().sub_gen];
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p","url":"https://v/1.mkv","headers":{},"subtitles":[]}"#, "");
    later.push(st.player.as_ref().unwrap().sub_gen);
    st.on_file_tracks(mkv(), None, Some(1));
    st.pick_subtitle_row(2);
    st.on_cue_text(Some("Line".into()));
    later.push(st.player.as_ref().unwrap().sub_gen);
    assert!(later.iter().all(|g| !seen.contains(g)), "{later:?} met {seen:?}");
}

/// A tap in the middle of row `row`, with the list scrolled so that row is in view.
fn tap_row(st: &mut AppState, db: &MangaDb, row: usize, at: u64) {
    let l = st.jump_layout().unwrap();
    st.jump_scroll = (row as f32 * l.row_h).min(st.jump_max_scroll());
    let r = st.jump_row_rect(row).unwrap();
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    assert!(y > l.list.y && y < l.list.y + l.list.h, "row {row} is in view");
    st.on_touch(0, x, y, at, db);
    st.on_touch(2, x, y, at + 50, db);
}

fn open_rows(st: &AppState) -> Vec<(String, bool, bool, String)> {
    st.jump_rows().unwrap().rows.iter().map(|r| (r.name.clone(), r.heading, r.current, r.sub.clone())).collect()
}

#[test]
fn subtitles_and_spoken_languages_are_two_sections_with_their_own_headings() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(mkv(), Some(1), Some(1));
    st.open_subtitles_list();
    let rows = open_rows(&st);
    let heads: Vec<(usize, &str)> = rows.iter().enumerate().filter(|(_, r)| r.1).map(|(i, r)| (i, r.0.as_str())).collect();
    assert_eq!(heads, vec![(0, "Subtitles"), (4, "Spoken language")], "{rows:?}");
    // With two sections the panel's own title says both, so the first heading is not its twin.
    assert_eq!(st.jump_rows().unwrap().title, "Subtitles and sound");
    // The ticks: one subtitle row and one spoken-language row, each under its own heading.
    let ticked: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.2).map(|(i, _)| i).collect();
    assert_eq!(ticked, vec![3, 5], "{rows:?}");
    assert_eq!(st.jump_rows().unwrap().current, Some(3));
    // A heading has no grey line, and the sound rows do not repeat the heading's words.
    assert!(rows.iter().filter(|r| r.1).all(|r| r.3.is_empty()));
    assert!(rows[5..].iter().all(|r| r.3.is_empty()), "{rows:?}");
    // The count line still counts subtitles and languages, not headings.
    assert_eq!(st.jump_rows().unwrap().count, "2 subtitles · 2 languages");
}

#[test]
fn a_heading_is_not_a_choice() {
    let (db, mut st) = fresh();
    st.on_file_tracks(mkv(), None, Some(1));
    st.open_subtitles_list();
    st.cmds.clear();
    for row in [0, 4] {
        tap_row(&mut st, &db, row, 2_000);
        assert!(st.jump_open, "a tap on a heading leaves the list open");
        assert!(st.cmds.is_empty(), "{:?}", st.cmds);
    }
    st.jump_pick(0, 2_100, &db);
    st.jump_pick(4, 2_100, &db);
    assert!(st.jump_open && sent(&st).is_empty());
}

#[test]
fn a_list_with_no_spoken_languages_has_no_headings_and_names_where_a_subtitle_comes_from() {
    let (_db, mut st) = fresh();
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "Signs")], None, None);
    st.open_subtitles_list();
    let rows = open_rows(&st);
    assert!(rows.iter().all(|r| !r.1), "{rows:?}");
    assert_eq!(st.jump_rows().unwrap().title, "Subtitles");
    // The source's file and the file's own track are both English: the grey line tells them apart.
    assert_eq!(rows.iter().map(|r| r.3.as_str()).collect::<Vec<_>>(), vec!["", "Subtitle file", "In the video · Signs"]);
    // Only the file's own track: its title alone, nothing to tell apart.
    let (_db2, mut st) = fresh();
    st.player.as_mut().unwrap().servers.clear();
    st.player.as_mut().unwrap().current = None;
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "Signs")], None, None);
    assert_eq!(st.subtitle_rows().iter().map(|r| r.detail.as_str()).collect::<Vec<_>>(), vec!["", "Signs"]);
}

// ---- subtitles the player cannot draw, and a video with none ----

/// The sentence the player tells the person on the video (the player draws no toast).
fn note(st: &AppState) -> Option<String> {
    st.player.as_ref().and_then(|p| p.note.as_ref()).map(|(t, _)| t.clone())
}

fn picture(id: i64, lang: &str) -> FileTrack {
    FileTrack { can_show: false, ..track(id, TrackKind::Sub, lang, "") }
}

/// The fetched file taken away: only what is inside the video is left.
fn without_fetched_files(st: &mut AppState) {
    for s in st.player.as_mut().unwrap().servers.iter_mut() {
        for v in s.videos.iter_mut() {
            v.subtitles.clear();
        }
    }
}

#[test]
fn a_picture_subtitle_is_listed_and_marked_and_picking_it_changes_nothing() {
    let (_db, mut st) = fresh();
    without_fetched_files(&mut st);
    st.on_file_tracks(vec![picture(1, "eng"), track(2, TrackKind::Sub, "jpn", "")], None, None);
    assert_eq!(names(&st), vec!["Off", "English", "Japanese"]);
    let rows = st.subtitle_rows();
    assert_eq!(rows[1].detail, "Can't be shown");
    assert_eq!(rows[2].detail, "");
    st.cmds.clear();
    st.pick_subtitle_row(1);
    assert!(sent(&st).is_empty(), "nothing goes to the player");
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.file_sub, None);
    assert!(!p.file_sub_decided, "the person has not chosen anything");
    assert!(note(&st).is_some_and(|t| t.contains("can't be shown")), "it says so on the video: {:?}", note(&st));
    // The other one still works.
    st.pick_subtitle_row(2);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(2))]);
}

#[test]
fn the_title_of_a_picture_subtitle_stays_on_its_line() {
    let (_db, mut st) = fresh();
    without_fetched_files(&mut st);
    st.on_file_tracks(vec![FileTrack { can_show: false, ..track(1, TrackKind::Sub, "eng", "Full") }], None, None);
    assert_eq!(st.subtitle_rows()[1].detail, "Can't be shown · Full");
}

#[test]
fn a_picture_the_player_picked_by_itself_is_not_taken_for_a_shown_subtitle() {
    let (_db, mut st) = fresh();
    without_fetched_files(&mut st);
    st.on_file_tracks(vec![picture(1, "eng")], Some(1), None);
    assert_eq!(st.player.as_ref().unwrap().file_sub, None);
    assert!(st.subtitle_rows()[0].current, "Off is what is on");
}

#[test]
fn the_subtitles_setting_starts_on_the_first_track_that_can_be_shown() {
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![picture(1, "eng"), track(2, TrackKind::Sub, "eng", "")], Some(1), None);
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(2))]);
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(2));
    // Pictures alone: nothing is turned on.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![picture(1, "eng")], None, None);
    assert!(sent(&st).is_empty());
}

#[test]
fn the_phones_list_says_which_track_cannot_be_shown() {
    let (_db, mut st) = fresh();
    st.on_file_tracks_json(
        r#"{"sub":null,"audio":null,"tracks":[{"id":200,"kind":"sub","lang":"en","label":"","show":false},{"id":300,"kind":"sub","lang":"ja","label":"","show":true},{"id":400,"kind":"sub","lang":"fr","label":""}]}"#,
    );
    let shown: Vec<bool> = st.player.as_ref().unwrap().file_tracks.iter().map(|t| t.can_show).collect();
    assert_eq!(shown, vec![false, true, true], "no word on it is the older player: shown");
}

#[test]
fn a_video_with_no_subtitles_says_so_instead_of_opening_an_empty_list() {
    let (_db, mut st) = fresh();
    without_fetched_files(&mut st);
    st.on_file_tracks(Vec::new(), None, None);
    st.open_subtitles_list();
    assert!(!st.subtitles_open(), "no list with only Off in it");
    assert_eq!(note(&st).as_deref(), Some("This video has no subtitles"));
    // Two spoken languages are a choice: the list opens.
    st.on_file_tracks(vec![track(1, TrackKind::Audio, "jpn", ""), track(2, TrackKind::Audio, "eng", "")], None, Some(1));
    st.open_subtitles_list();
    assert!(st.subtitles_open());
}

#[test]
fn a_video_with_only_pictures_lists_them_and_says_none_can_be_shown() {
    let (_db, mut st) = fresh();
    without_fetched_files(&mut st);
    st.on_file_tracks(vec![picture(1, "eng"), picture(2, "jpn")], None, None);
    st.open_subtitles_list();
    assert!(st.subtitles_open());
    let l = st.jump_rows().unwrap();
    assert_eq!(l.count, "None can be shown");
    assert_eq!(l.rows.len(), 3);
}

#[test]
fn a_subtitle_setting_on_starts_a_full_track_in_the_language_before_a_forced_one() {
    // The player itself picked the forced track (mpv does when the file marks it so).
    let forced_first = vec![track(1, TrackKind::Sub, "eng", "Forced"), track(2, TrackKind::Sub, "eng", "Full"), track(1, TrackKind::Audio, "jpn", "")];
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(forced_first.clone(), Some(1), Some(1));
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(2), "the full one, not the signs");
    assert_eq!(sent(&st), vec![(TrackKind::Sub, Some(2))]);
    // Signs and songs by title.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "Signs & Songs"), track(2, TrackKind::Sub, "eng", ""), track(1, TrackKind::Audio, "jpn", "")], None, Some(1));
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(2));
    // The sound already English: the forced track stands.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "Forced"), track(2, TrackKind::Sub, "eng", "Full"), track(1, TrackKind::Audio, "eng", "")], Some(1), Some(1));
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(1));
    // Only a forced one: it is what there is.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.cmds.clear();
    st.on_file_tracks(vec![track(1, TrackKind::Sub, "eng", "Forced"), track(1, TrackKind::Audio, "jpn", "")], Some(1), Some(1));
    assert_eq!(st.player.as_ref().unwrap().file_sub, Some(1));
    // A choice made by hand is never undone.
    let (_db, mut st) = player(Look::Modern);
    st.settings.player_subs_on = true;
    st.player.as_mut().unwrap().sub_track = None;
    st.on_file_tracks(forced_first.clone(), Some(1), Some(1));
    st.pick_subtitle_row(0);
    st.cmds.clear();
    st.on_file_tracks(forced_first, Some(1), Some(1));
    assert_eq!(st.player.as_ref().unwrap().file_sub, None);
}

#[test]
fn the_player_menu_has_an_audio_row_when_the_file_has_two_or_more_sound_tracks() {
    let (_db, mut st) = fresh();
    let has = |st: &mut AppState| {
        st.player.as_mut().unwrap().panel = crate::player::PlayerPanel::Menu;
        st.player_panel_items().iter().any(|(n, _, _)| n == "Audio")
    };
    st.on_file_tracks(vec![track(1, TrackKind::Audio, "jpn", "")], None, None);
    assert!(!has(&mut st), "one sound track is no choice");
    st.on_file_tracks(mkv(), None, None);
    assert!(has(&mut st));
}

#[test]
fn separate_sound_the_source_lists_shows_in_the_audio_row_by_the_words_it_gave() {
    let (_db, mut st) = fresh();
    // Two sound playlists the app added, named by the source in words; the first one plays.
    st.on_file_tracks(vec![track(1, TrackKind::Audio, "Japanese", ""), track(2, TrackKind::Audio, "English", "")], None, Some(1));
    st.player.as_mut().unwrap().panel = crate::player::PlayerPanel::Menu;
    assert!(st.player_panel_items().iter().any(|(n, _, _)| n == "Audio"), "the two sound tracks make an Audio row");
    let rows = st.subtitle_rows();
    assert!(rows.iter().any(|r| r.name == "Japanese"), "{rows:?}");
    // Choosing the English one (the last row of that name) sends that track to the player.
    let idx = rows.iter().rposition(|r| r.name == "English").expect("English row");
    st.cmds.clear();
    st.pick_subtitle_row(idx);
    assert_eq!(sent(&st), vec![(TrackKind::Audio, Some(2))], "{rows:?}");
}
