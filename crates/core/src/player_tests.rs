//! The anime player: choosing a server and quality and starting playback.

use super::*;
use crate::model::SmoothMethod;
use crate::player::{Server, VideoOption, next_video, pick_video};

const SERVERS: &str = r#"[
 {"name":"SEV (Sub)","lazy":false,"token":"9|0","videos":[
   {"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","preferred":false,"headers":{"Referer":"https://kwik.cx/e/a","Origin":"https://kwik.cx"},"subtitles":[],"audio":[]},
   {"token":"9|0|1","title":"720p BD (HLS)","url":"https://v/720.m3u8","preferred":false,"headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}],"audio":[]}]},
 {"name":"SEV (English)","lazy":true,"token":"9|1","videos":[]}
]"#;

pub(crate) fn anime_state() -> (MangaDb, AppState, MangaItem) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 2208.0;
    st.height = 1768.0;
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "Frieren".into(), kind: 1, ..Default::default() })
        .unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "/play/2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/play/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        1,
    )
    .unwrap();
    (db, st, m)
}

pub(crate) fn open_episode(st: &mut AppState, db: &MangaDb, m: &MangaItem, idx: usize) {
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m.clone(), chs, idx);
}

#[test]
fn anime_episode_opens_player_and_asks_for_servers() {
    let (db, mut st, m) = anime_state();
    st.cmds.clear();
    open_episode(&mut st, &db, &m, 1);
    assert_eq!(st.screen, Screen::Player);
    assert!(st.reader.is_none());
    let p = st.player.as_ref().expect("player open");
    assert!(p.loading);
    assert_eq!(p.episode().name, "Episode 1");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { source_id: 9, episode_url } if episode_url == "/play/1")));
}

#[test]
fn pick_video_prefers_flag_then_quality_then_first() {
    let v = |t: &str, pref: bool| VideoOption { title: t.into(), preferred: pref, ..Default::default() };
    let mut servers = vec![
        Server { name: "A".into(), videos: vec![v("1080p", false), v("720p", false)], ..Default::default() },
        Server { name: "B".into(), videos: vec![v("360p", false), v("720p", true)], ..Default::default() },
    ];
    assert_eq!(pick_video(&servers, ""), Some((1, 1)), "the extension's preferred video wins");
    assert_eq!(pick_video(&servers, "720p"), Some((1, 1)));
    servers[1].videos[1].preferred = false;
    assert_eq!(pick_video(&servers, "720p"), Some((0, 1)), "then the quality setting");
    assert_eq!(pick_video(&servers, "480p"), Some((0, 0)), "then the first video");
    assert_eq!(pick_video(&[Server::default()], ""), None);
}

#[test]
fn resolved_video_starts_playback_with_headers_and_resume() {
    let (db, mut st, m) = anime_state();
    let ep = db.list_chapters(m.id).unwrap()[1].clone();
    db.set_episode_position(ep.id, 95_000, 1_440_000).unwrap();
    open_episode(&mut st, &db, &m, 1);
    st.cmds.clear();
    st.on_videos_loaded(SERVERS, "");
    let tok = st.cmds.iter().find_map(|c| match c { AppCmd::ResolveVideo { token } => Some(token.clone()), _ => None });
    assert_eq!(tok.as_deref(), Some("9|0|0"), "highest quality of the first server by default");
    st.cmds.clear();
    st.on_video_resolved(
        r#"{"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","headers":{"Referer":"https://kwik.cx/e/a","User-Agent":"UA"}}"#,
        "",
    );
    let play = st.cmds.iter().find_map(|c| match c { AppCmd::PlayVideo { url, headers, resume_ms, .. } => Some((url.clone(), headers.clone(), *resume_ms)), _ => None });
    let (url, headers, resume) = play.expect("PlayVideo sent");
    assert_eq!(url, "https://v/1080.m3u8");
    assert!(headers.contains(&("Referer".to_string(), "https://kwik.cx/e/a".to_string())));
    assert!(headers.contains(&("User-Agent".to_string(), "UA".to_string())));
    assert_eq!(resume, 95_000);
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.current, Some((0, 0)));
    assert_eq!(p.servers.len(), 2);
    assert!(p.servers[1].lazy);
}

#[test]
fn a_videos_separate_sound_playlists_go_to_the_player_with_it() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.on_videos_loaded(SERVERS, "");
    st.cmds.clear();
    st.on_video_resolved(
        r#"{"token":"9|0|0","title":"1080p","url":"https://v/1080.m3u8","headers":{},"audio":[{"url":"https://v/ja.m3u8","lang":"Japanese"},{"url":"https://v/en.m3u8","lang":"English"}]}"#,
        "",
    );
    let audio = st.cmds.iter().find_map(|c| match c { AppCmd::PlayVideo { audio, .. } => Some(audio.clone()), _ => None }).expect("PlayVideo sent");
    assert_eq!(audio.iter().map(|t| (t.lang.as_str(), t.url.as_str())).collect::<Vec<_>>(), [("Japanese", "https://v/ja.m3u8"), ("English", "https://v/en.m3u8")]);
}

#[test]
fn server_error_shows_message_and_keeps_player_open() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 0);
    st.on_videos_loaded("[]", "HTTP 403");
    let p = st.player.as_ref().unwrap();
    assert!(!p.loading);
    assert_eq!(p.error.as_deref(), Some("HTTP 403"));
    assert_eq!(st.screen, Screen::Player);

    st.on_videos_loaded(SERVERS, "");
    st.cmds.clear();
    st.on_video_resolved("{}", "Cloudflare protection (403)");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|0|1")),
        "first resolve error auto-falls back to the next untried video on the server"
    );
    st.cmds.clear();
    st.on_video_resolved("{}", "Cloudflare protection (403)");
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.error.as_deref(), Some("Cloudflare protection (403)"));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));

    st.handle_back(&db);
    assert!(st.player.is_none());
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "back returns to where the episode was opened");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::StopPlayer)));
}

#[test]
fn player_settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    assert_eq!((s.player_quality.as_str(), s.player_skip_s, s.player_watched_pct, s.player_subs_on), ("", 10, 90, true));
    s.player_quality = "720p".into();
    s.player_skip_s = 5;
    s.player_watched_pct = 80;
    s.player_subs_on = false;
    db.save_settings(&s).unwrap();
    let back = db.load_settings();
    assert_eq!((back.player_quality.as_str(), back.player_skip_s, back.player_watched_pct, back.player_subs_on), ("720p", 5, 80, false));
}

#[test]
fn playback_reports_update_the_player() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 0);
    st.on_playback_state(true, false, 99_000, 1_440_000, 1920, 1080, &db);
    assert_eq!(st.player.as_ref().unwrap().position_ms, 0, "reports before a video is handed over belong to the old episode");
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
    st.on_playback_state(true, false, 12_000, 1_440_000, 1920, 1080, &db);
    let p = st.player.as_ref().unwrap();
    assert!(p.playing && !p.buffering);
    assert_eq!((p.position_ms, p.duration_ms, p.video_w, p.video_h), (12_000, 1_440_000, 1920, 1080));
    st.on_playback_error("Playback error (1/-1004)");
    assert!(st.player.as_ref().unwrap().loading, "another version is left: it is tried before any failure shows");
    st.on_video_resolved(r#"{"token":"9|0|1","url":"https://v/720.m3u8"}"#, "");
    st.on_playback_error("Playback error (1/-1004)");
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.error.as_deref(), Some("Playback error (1/-1004)"));
    assert!(!p.playing && !p.buffering);
}

pub(crate) fn playing_state() -> (MangaDb, AppState) {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
    st.on_playback_state(true, false, 60_000, 1_440_000, 1920, 1080, &db);
    st.on_player_levels(0.5, 0.4);
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, at: u64) {
    st.on_touch(0, x, y, at, db);
    st.on_touch(2, x, y, at + 40, db);
}

/// Shows the controls, opens the player's settings list from its button and taps one of its lines
/// (the quality, speed, episode lines and the lock live there, in both looks).
fn tap_menu_line(st: &mut AppState, db: &MangaDb, label: &str, at: u64) {
    if !st.player_osd_visible() {
        tap(st, db, 1100.0, 1300.0, at);
        st.player_tick(at + 400);
    }
    let r = st.player_settings_rect();
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, at + 500);
    tap_panel(st, db, label, at + 1_000);
}

fn cmd_seek(st: &AppState) -> Option<i64> {
    st.cmds.iter().rev().find_map(|c| match c { AppCmd::SeekPlayer { ms } => Some(*ms), _ => None })
}

#[test]
fn tap_toggles_osd() {
    let (db, mut st) = playing_state();
    assert!(!st.player_osd_visible());
    tap(&mut st, &db, 1100.0, 1300.0, 10_000);
    st.player_tick(10_500);
    assert!(st.player_osd_visible());
    tap(&mut st, &db, 1100.0, 1300.0, 11_000);
    st.player_tick(11_500);
    assert!(!st.player_osd_visible());
    tap(&mut st, &db, 1100.0, 1300.0, 12_000);
    st.player_tick(12_500);
    assert!(st.player_osd_visible());
    st.player_tick(16_000);
    assert!(!st.player_osd_visible(), "controls hide on their own while playing");
}

#[test]
fn double_tap_sides_skip_by_setting() {
    let (db, mut st) = playing_state();
    st.settings.player_skip_s = 10;
    tap(&mut st, &db, 1900.0, 900.0, 10_000);
    tap(&mut st, &db, 1900.0, 900.0, 10_200);
    assert_eq!(cmd_seek(&st), Some(70_000));
    st.player_tick(10_600);
    assert!(!st.player_osd_visible(), "a double tap does not leave the controls toggled");
    st.cmds.clear();
    tap(&mut st, &db, 200.0, 900.0, 20_000);
    tap(&mut st, &db, 200.0, 900.0, 20_150);
    assert_eq!(cmd_seek(&st), Some(60_000), "left side goes back from the new position");
}

#[test]
fn horizontal_drag_seeks_on_release() {
    let (db, mut st) = playing_state();
    st.on_touch(0, 600.0, 900.0, 1_000, &db);
    for (i, x) in [700.0, 900.0, 1200.0].iter().enumerate() {
        st.on_touch(1, *x, 905.0, 1_050 + i as u64 * 30, &db);
    }
    assert_eq!(cmd_seek(&st), None, "no seeking while the finger moves");
    st.on_touch(2, 1200.0, 905.0, 1_200, &db);
    let target = cmd_seek(&st).expect("seek on release");
    assert!(target > 60_000, "dragging right moves forward, got {target}");
}

#[test]
fn vertical_drag_sides_send_brightness_and_volume() {
    let (db, mut st) = playing_state();
    st.on_touch(0, 300.0, 1200.0, 1_000, &db);
    st.on_touch(1, 302.0, 900.0, 1_050, &db);
    let b = st.cmds.iter().rev().find_map(|c| match c { AppCmd::SetBrightness { frac } => Some(*frac), _ => None });
    assert!(b.expect("brightness") > 0.4);
    st.on_touch(2, 302.0, 900.0, 1_100, &db);
    st.cmds.clear();
    st.on_touch(0, 1900.0, 900.0, 2_000, &db);
    st.on_touch(1, 1902.0, 1200.0, 2_050, &db);
    let v = st.cmds.iter().rev().find_map(|c| match c { AppCmd::SetVolume { frac } => Some(*frac), _ => None });
    assert!(v.expect("volume") < 0.5);
}

#[test]
fn swipes_from_the_top_or_bottom_edge_are_left_to_the_phone() {
    // Pulling down the notifications or swiping up to go home starts at the screen's edge.
    let (db, mut st) = playing_state();
    let (h, d) = (st.height, st.density);
    for (x, y0, y1) in [(300.0, 10.0 * d, 400.0), (1900.0, 10.0 * d, 400.0), (300.0, h - 10.0 * d, h - 400.0), (1900.0, h - 10.0 * d, h - 400.0)] {
        st.cmds.clear();
        st.on_touch(0, x, y0, 1_000, &db);
        st.on_touch(1, x + 2.0, (y0 + y1) * 0.5, 1_050, &db);
        st.on_touch(1, x + 2.0, y1, 1_100, &db);
        st.on_touch(2, x + 2.0, y1, 1_150, &db);
        assert!(
            !st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { .. } | AppCmd::SetVolume { .. })),
            "a swipe from y {y0} changed brightness or volume"
        );
    }
    st.cmds.clear();
    st.on_touch(0, 300.0, h * 0.5, 2_000, &db);
    st.on_touch(1, 302.0, h * 0.5 - 300.0, 2_050, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { .. })), "the middle of the screen still works");
}

#[test]
fn long_press_speeds_up_until_release() {
    let (db, mut st) = playing_state();
    st.on_touch(0, 1100.0, 1300.0, 1_000, &db);
    st.player_tick(1_500);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetPlayerSpeed { speed } if *speed == 2.0)));
    st.cmds.clear();
    st.on_touch(2, 1100.0, 1300.0, 3_000, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetPlayerSpeed { speed } if *speed == 1.0)));
    st.player_tick(3_500);
    assert!(!st.player_osd_visible(), "releasing a long press is not a tap");
}

#[test]
fn lock_ignores_everything_but_unlock() {
    let (db, mut st) = playing_state();
    tap_menu_line(&mut st, &db, "Lock the screen", 1_000);
    assert!(st.player_locked());
    st.cmds.clear();
    tap(&mut st, &db, 1900.0, 900.0, 3_000);
    tap(&mut st, &db, 1900.0, 900.0, 3_150);
    assert_eq!(cmd_seek(&st), None, "double tap does nothing while locked");
    st.player_tick(3_600);
    let u = st.player_lock_rect();
    tap(&mut st, &db, u.x + 5.0, u.y + 5.0, 4_000);
    assert!(!st.player_locked());
}

#[test]
fn drawer_switch_keeps_position() {
    let (db, mut st) = playing_state();
    tap_menu_line(&mut st, &db, "Quality", 1_000);
    assert!(st.player_drawer_open());
    // Rows: server 0 header, its two videos, server 1 header (lazy).
    let r = st.player_drawer_row_rect(2);
    st.cmds.clear();
    tap(&mut st, &db, r.x + 10.0, r.y + 10.0, 3_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|0|1")));
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.resume_ms, 60_000);
    assert!(!st.player_drawer_open());
    // A lazy server loads its videos when tapped.
    tap_menu_line(&mut st, &db, "Quality", 4_000);
    let r = st.player_drawer_row_rect(3);
    st.cmds.clear();
    tap(&mut st, &db, r.x + 10.0, r.y + 10.0, 5_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadHoster { token } if token == "9|1")));
    st.on_hoster_loaded("9|1", r#"[{"token":"9|1|0","title":"720p","url":"https://v/e720.m3u8"}]"#, "");
    assert_eq!(st.player.as_ref().unwrap().servers[1].videos.len(), 1);
}

#[test]
fn previous_episode_button_opens_earlier_episode() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 0); // Episode 2 (list is newest first)
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
    st.on_playback_state(true, false, 60_000, 1_440_000, 1920, 1080, &db);
    assert!(st.player.as_ref().unwrap().has_prev_episode());
    assert!(!st.player.as_ref().unwrap().has_next_episode());
    st.cmds.clear();
    tap_menu_line(&mut st, &db, "Previous episode", 10_000);
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.episode().name, "Episode 1");
    assert!(!p.has_prev_episode());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { episode_url, .. } if episode_url == "/play/1")));
}

#[test]
fn the_seek_slider_is_held_from_the_moment_a_finger_is_on_it_even_without_moving() {
    let (db, mut st) = playing_state();
    st.on_playback_state(true, false, 60_000, 1_440_000, 1920, 1080, &db);
    tap(&mut st, &db, 1100.0, 1300.0, 10_000); // show the controls
    let bar = st.player_seekbar_rect();
    assert!(!st.player_seek_held(), "nothing held");
    st.on_touch(0, bar.x + bar.w * 0.2, bar.y + bar.h * 0.5, 20_000, &db);
    assert!(st.player_seek_held(), "a finger down on the slider holds it, moved or not");
    st.on_touch(2, bar.x + bar.w * 0.2, bar.y + bar.h * 0.5, 20_900, &db);
    assert!(!st.player_seek_held(), "let go");
    // A finger down on the picture is not the slider.
    st.on_touch(0, 1100.0, 600.0, 30_000, &db);
    assert!(!st.player_seek_held());
}

#[test]
fn episode_buttons_sit_clear_of_the_time_labels() {
    let (_db, st) = playing_state();
    let bar = st.player_seekbar_rect();
    let labels_top = bar.y - 24.0 * st.density;
    for r in [st.player_prev_rect(), st.player_next_rect()] {
        assert!(r.y + r.h <= labels_top, "button bottom {} overlaps labels at {}", r.y + r.h, labels_top);
    }
    assert!(st.player_prev_rect().x + st.player_prev_rect().w < st.player_next_rect().x);
}

// ---- The note and the subtitle with the controls showing ----

/// The phone held across (what the pictures are made on) in both looks, controls up or not.
fn phone_player(look: crate::model::Look) -> (MangaDb, AppState) {
    let (db, mut st) = playing_state();
    st.settings.look = look;
    st.density = 2.6;
    st.width = 2520.0;
    st.height = 1080.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    (db, st)
}

fn settle_motion(st: &mut AppState) {
    st.advance_motion_ms(16.0);
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn the_note_never_sits_on_the_centre_buttons_or_the_bars() {
    use crate::model::Look;
    for look in [Look::Modern, Look::Classic] {
        for (w, h) in [(2520.0, 1080.0), (1080.0, 2520.0), (2160.0, 900.0)] {
            let (_db, mut st) = phone_player(look);
            st.width = w;
            st.height = h;
            let nr = st.player_note_rect(900.0_f32.min(w * 0.9));
            let bars: Vec<(&str, Rect)> = vec![
                ("play", st.player_play_rect()),
                ("skip back", st.player_skip_rect(-1)),
                ("skip forward", st.player_skip_rect(1)),
                ("top bar", Rect::new(0.0, 0.0, w, if look == Look::Modern { st.player_top_bar().y + st.player_top_bar().h } else { st.top_ins + 64.0 * st.density })),
                ("bottom bar", Rect::new(0.0, st.player_controls_top(), w, h)),
            ];
            for (name, r) in bars {
                assert!(!overlaps(nr, r), "{look:?} {w}x{h}: the note {nr:?} sits on the {name} {r:?}");
            }
        }
    }
}

#[test]
fn the_subtitle_lifts_clear_of_the_bottom_bar_while_the_controls_show_and_drops_back() {
    use crate::model::Look;
    for look in [Look::Modern, Look::Classic] {
        {
            let (_db, mut st) = phone_player(look);
            let video_bottom = st.height;
            st.player.as_mut().unwrap().osd_visible = false;
            settle_motion(&mut st);
            assert_eq!(st.player_subtitle_lift(video_bottom), 0.0, "{look:?}: controls hidden, the words stay put");
            st.player.as_mut().unwrap().osd_visible = true;
            settle_motion(&mut st);
            let lift = st.player_subtitle_lift(video_bottom);
            let top = st.player_controls_top();
            assert!(video_bottom - lift <= top - 8.0 * st.density, "{look:?}: the picture's bottom {} must be above the controls at {top}", video_bottom - lift);
            st.player.as_mut().unwrap().osd_visible = false;
            settle_motion(&mut st);
            assert_eq!(st.player_subtitle_lift(video_bottom), 0.0, "{look:?}: and back again when they hide");
        }
    }
}

#[test]
fn a_picture_that_already_ends_above_the_bar_is_not_lifted() {
    let (_db, mut st) = phone_player(crate::model::Look::Classic);
    st.player.as_mut().unwrap().osd_visible = true;
    assert_eq!(st.player_subtitle_lift(100.0), 0.0);
}

// ---- Task 4: resume, watched, history, next episode ----

fn saved(db: &MangaDb, m_id: i64, name: &str) -> ChapterItem {
    db.list_chapters(m_id).unwrap().into_iter().find(|c| c.name == name).unwrap()
}

fn play_episode1(db: &MangaDb, st: &mut AppState, m: &MangaItem) {
    open_episode(st, db, m, 1); // Episode 1
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
}

#[test]
fn position_saved_every_five_seconds_and_on_exit() {
    let (db, mut st, m) = anime_state();
    play_episode1(&db, &mut st, &m);
    st.on_playback_state(true, false, 3_000, 1_440_000, 1920, 1080, &db);
    assert_eq!(saved(&db, m.id, "Episode 1").position_ms, 0, "under 5 s of play: not saved yet");
    st.on_playback_state(true, false, 6_000, 1_440_000, 1920, 1080, &db);
    assert_eq!(saved(&db, m.id, "Episode 1").position_ms, 6_000);
    assert_eq!(saved(&db, m.id, "Episode 1").duration_ms, 1_440_000);
    st.on_playback_state(true, false, 8_500, 1_440_000, 1920, 1080, &db);
    assert_eq!(saved(&db, m.id, "Episode 1").position_ms, 6_000);
    st.close_player(&db);
    assert_eq!(saved(&db, m.id, "Episode 1").position_ms, 8_500, "leaving saves the exact spot");
    assert_eq!(db.list_history(10, 1).unwrap().len(), 1, "watching puts the show in History");
}

#[test]
fn resume_starts_at_saved_position() {
    let (db, mut st, m) = anime_state();
    let ep = saved(&db, m.id, "Episode 1");
    db.set_episode_position(ep.id, 432_000, 1_440_000).unwrap();
    play_episode1(&db, &mut st, &m);
    let resume = st.cmds.iter().find_map(|c| match c { AppCmd::PlayVideo { resume_ms, .. } => Some(*resume_ms), _ => None });
    assert_eq!(resume, Some(432_000));
}

#[test]
fn watched_episode_starts_from_the_beginning() {
    let (db, mut st, m) = anime_state();
    let ep = saved(&db, m.id, "Episode 1");
    db.set_episode_position(ep.id, 1_400_000, 1_440_000).unwrap();
    db.set_chapter_read(ep.id, true).unwrap();
    play_episode1(&db, &mut st, &m);
    let resume = st.cmds.iter().find_map(|c| match c { AppCmd::PlayVideo { resume_ms, .. } => Some(*resume_ms), _ => None });
    assert_eq!(resume, Some(0));
}

#[test]
fn crossing_threshold_marks_watched_once() {
    let (db, mut st, m) = anime_state();
    play_episode1(&db, &mut st, &m);
    st.on_playback_state(true, false, 1_000_000, 1_440_000, 1920, 1080, &db);
    assert!(!saved(&db, m.id, "Episode 1").read);
    st.on_playback_state(true, false, 1_300_000, 1_440_000, 1920, 1080, &db); // 90 % of 24 min = 1 296 000
    assert!(saved(&db, m.id, "Episode 1").read);
    assert!(st.player.as_ref().unwrap().episode().read);
    // Marked unwatched by hand later: playing on past the line does not mark it again.
    db.set_chapter_read(saved(&db, m.id, "Episode 1").id, false).unwrap();
    st.on_playback_state(true, false, 1_310_000, 1_440_000, 1920, 1080, &db);
    assert!(!saved(&db, m.id, "Episode 1").read);
}

#[test]
fn next_episode_button_opens_following_episode() {
    let (db, mut st, m) = anime_state();
    play_episode1(&db, &mut st, &m);
    st.on_playback_state(true, false, 300_000, 1_440_000, 1920, 1080, &db);
    st.cmds.clear();
    tap_menu_line(&mut st, &db, "Next episode", 10_000);
    assert_eq!(st.player.as_ref().unwrap().episode().name, "Episode 2");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { episode_url, .. } if episode_url == "/play/2")));
    assert_eq!(saved(&db, m.id, "Episode 1").position_ms, 300_000, "leaving an episode saves it");
}

#[test]
fn finished_episode_moves_on_to_the_next() {
    let (db, mut st, m) = anime_state();
    assert!(st.settings.player_autoplay_next, "autoplay defaults to on");
    play_episode1(&db, &mut st, &m);
    st.on_playback_state(true, false, 1_439_000, 1_440_000, 1920, 1080, &db);
    st.on_playback_completed(&db);
    assert!(saved(&db, m.id, "Episode 1").read);
    assert_eq!(st.player.as_ref().unwrap().episode().name, "Episode 2");
}

#[test]
fn autoplay_next_setting_persists_gates_completion_and_replays() {
    let (db, mut st, m) = anime_state();
    assert!(st.settings.player_autoplay_next);
    st.settings.player_autoplay_next = false;
    db.save_settings(&st.settings).unwrap();
    assert!(!db.load_settings().player_autoplay_next);

    // Turning off via Settings -> Player row works on phone and desktop without shifting prior rows.
    for desktop in [false, true] {
        for (smooth, rtx_hdr, rtx_frames) in [(0, false, false), (2, true, true)] {
            let mut s = AppState::new(3.0);
            s.desktop = desktop;
            s.settings.player_smooth = smooth;
            s.rtx_hdr = rtx_hdr;
            s.rtx_frames = rtx_frames;
            s.settings.player_autoplay_next = true;
            s.screen = Screen::SettingsSub(SettingsSection::Player);
            let row = s.player_autoplay_row();
            let rows = s.settings_rows(SettingsSection::Player);
            assert_eq!(rows[row].0, "Autoplay next episode");
            assert_eq!(rows.len(), row + 1);
            s.player_settings_tap(row, &db);
            assert!(!s.settings.player_autoplay_next);
            assert!(!db.load_settings().player_autoplay_next);
            s.player_settings_tap(row, &db);
            assert!(s.settings.player_autoplay_next);
        }
    }

    // With autoplay disabled, completion marks Episode 1 watched, stays on Ep 1 with OSD visible,
    // and tapping Play rewinds to 0 and resumes.
    st.settings.player_autoplay_next = false;
    db.save_settings(&st.settings).unwrap();
    play_episode1(&db, &mut st, &m);
    st.on_playback_state(true, false, 1_439_000, 1_440_000, 1920, 1080, &db);
    st.cmds.clear();
    st.on_playback_completed(&db);
    assert!(saved(&db, m.id, "Episode 1").read);
    assert_eq!(st.player.as_ref().unwrap().episode().name, "Episode 1");
    assert!(st.player.as_ref().unwrap().osd_visible);
    assert!(!st.player.as_ref().unwrap().playing);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. } | AppCmd::LoadDownloadedEpisode { .. })));

    st.cmds.clear();
    st.player_toggle_play();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms: 0 })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResumePlayer)));
    assert!(st.player.as_ref().unwrap().playing);

    // Quick toggle inside in-player PlayerPanel::Menu flips, saves, and shows HUD note.
    st.settings.look = crate::model::Look::Modern;
    tap_menu_line(&mut st, &db, "Autoplay next", 12_000);
    assert!(st.settings.player_autoplay_next);
    assert!(db.load_settings().player_autoplay_next);
    assert!(st.player.as_ref().unwrap().note.as_ref().is_some_and(|(t, _)| t == "Autoplay next: On"));
    tap_menu_line(&mut st, &db, "Autoplay next", 13_000);
    assert!(!st.settings.player_autoplay_next);
    assert!(st.player.as_ref().unwrap().note.as_ref().is_some_and(|(t, _)| t == "Autoplay next: Off"));
}

#[test]
fn half_watched_episode_shows_progress() {
    let half = ChapterItem { position_ms: 720_000, duration_ms: 1_440_000, ..Default::default() };
    assert_eq!(AppState::episode_progress(&half), Some(0.5));
    let unstarted = ChapterItem { duration_ms: 1_440_000, ..Default::default() };
    assert_eq!(AppState::episode_progress(&unstarted), None);
    let watched = ChapterItem { position_ms: 1_400_000, duration_ms: 1_440_000, read: true, ..Default::default() };
    assert_eq!(AppState::episode_progress(&watched), None);
}

// ---- Task 5: subtitles ----

const SUB_SERVERS: &str = r#"[
 {"name":"HD-1","lazy":false,"token":"9|0","videos":[
   {"token":"9|0|0","title":"1080p","url":"https://v/1080.m3u8","preferred":false,"headers":{"Referer":"https://site/"},
    "subtitles":[{"url":"https://v/fr.vtt","lang":"French"},{"url":"https://v/en.vtt","lang":"English"}],"audio":[]}]}
]"#;

fn sub_cmd(st: &AppState) -> Option<String> {
    st.cmds.iter().rev().find_map(|c| match c { AppCmd::FetchSubtitle { url, .. } => Some(url.clone()), _ => None })
}

fn play_with_subs(db: &MangaDb, st: &mut AppState, m: &MangaItem) {
    open_episode(st, db, m, 1);
    st.on_videos_loaded(SUB_SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8","subtitles":[{"url":"https://v/fr.vtt","lang":"French"},{"url":"https://v/en.vtt","lang":"English"}],"headers":{"Referer":"https://site/"}}"#, "");
}

#[test]
fn subtitle_tracks_listed_from_video() {
    let (db, mut st, m) = anime_state();
    play_with_subs(&db, &mut st, &m);
    let langs: Vec<String> = st.player.as_ref().unwrap().current_video().unwrap().subtitles.iter().map(|t| t.lang.clone()).collect();
    assert_eq!(langs, vec!["French", "English"]);
    assert!(st.player_shows_subs_button());
}

#[test]
fn default_track_follows_setting_and_english_first() {
    let (db, mut st, m) = anime_state();
    play_with_subs(&db, &mut st, &m);
    assert_eq!(st.player.as_ref().unwrap().sub_track, Some(1));
    assert_eq!(sub_cmd(&st).as_deref(), Some("https://v/en.vtt"));
    let headers = st.cmds.iter().find_map(|c| match c { AppCmd::FetchSubtitle { headers, .. } => Some(headers.clone()), _ => None }).unwrap();
    assert!(headers.iter().any(|(k, v)| k == "Referer" && v == "https://site/"));

    let (db, mut st, m) = anime_state();
    st.settings.player_subs_on = false;
    play_with_subs(&db, &mut st, &m);
    assert_eq!(st.player.as_ref().unwrap().sub_track, None);
    assert_eq!(sub_cmd(&st), None);
}

#[test]
fn subtitle_text_arrives_for_the_chosen_track_only() {
    let (db, mut st, m) = anime_state();
    play_with_subs(&db, &mut st, &m);
    let gen0 = st.player.as_ref().unwrap().sub_gen;
    st.on_subtitle_loaded("https://v/fr.vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nBonjour", "");
    assert!(st.player.as_ref().unwrap().sub_text.is_none(), "a late answer for another track is dropped");
    st.on_subtitle_loaded("https://v/en.vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nHello", "");
    let p = st.player.as_ref().unwrap();
    assert!(p.sub_text.as_deref().unwrap().contains("Hello"));
    assert_eq!(p.sub_gen, gen0 + 1);
}

fn panel_labels(st: &AppState) -> Vec<String> {
    st.player_panel_items().into_iter().map(|(l, cur, _)| if cur { format!("{l} *") } else { l }).collect()
}

fn tap_panel(st: &mut AppState, db: &MangaDb, label: &str, at: u64) {
    let i = st.player_panel_items().iter().position(|(l, _, _)| l == label).expect(label);
    let r = st.player_drawer_row_rect(i);
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, at);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect, at: u64) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, at);
}

#[test]
fn subs_button_opens_a_list_with_off_first() {
    let (db, mut st, m) = anime_state();
    play_with_subs(&db, &mut st, &m);
    st.on_playback_state(true, false, 60_000, 1_440_000, 1920, 1080, &db);
    st.on_subtitle_loaded("https://v/en.vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nHello", "");
    tap(&mut st, &db, 1100.0, 1300.0, 10_000); // controls on
    let r = st.player_subs_rect();
    tap_rect(&mut st, &db, r, 11_000);
    // The shared list part's panel (the episode list's own), with Off first.
    assert!(st.jump_open && !st.player_drawer_open());
    let rows: Vec<(String, bool)> = st.subtitle_rows().into_iter().map(|r| (r.name, r.current)).collect();
    assert_eq!(rows, [("Off".to_string(), false), ("French".to_string(), false), ("English".to_string(), true)]);
    st.cmds.clear();
    let fr = st.jump_row_rect(1).unwrap();
    tap_rect(&mut st, &db, fr, 12_000);
    assert!(!st.jump_open, "picking closes the list");
    assert_eq!(st.player.as_ref().unwrap().sub_track, Some(0));
    assert_eq!(sub_cmd(&st).as_deref(), Some("https://v/fr.vtt"));
    assert!(st.player_osd_visible(), "the controls stay up after picking");
    tap_rect(&mut st, &db, r, 15_000);
    let off = st.jump_row_rect(0).unwrap();
    tap_rect(&mut st, &db, off, 16_000);
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.sub_track, None);
    assert!(p.sub_text.is_none());
}

#[test]
fn speed_button_opens_a_list_of_speeds() {
    let (db, mut st) = playing_state();
    assert_eq!(st.player_speed_label(), "1x");
    tap_menu_line(&mut st, &db, "Speed", 10_000);
    assert_eq!(panel_labels(&st), ["Speed", "0.5x", "0.75x", "Normal *", "1.25x", "1.5x", "2x"]);
    tap_panel(&mut st, &db, "1.5x", 12_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetPlayerSpeed { speed } if *speed == 1.5)));
    assert_eq!(st.player.as_ref().unwrap().speed, 1.5);
    assert_eq!(st.player_speed_label(), "1.5x");
}

#[test]
fn episodes_button_lists_the_episodes() {
    let (db, mut st) = playing_state();
    tap_menu_line(&mut st, &db, "Episodes", 10_000);
    // The row opens the episode list panel (the drawer closes), and a pick there switches.
    assert!(st.jump_open, "the menu's Episodes row opens the episode list panel");
    assert!(!st.player.as_ref().unwrap().drawer_open);
    let rows = st.jump_rows().unwrap().rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    assert_eq!(rows, ["Episode 2", "Episode 1"]);
    let r = st.jump_row_rect(0).unwrap();
    tap(&mut st, &db, r.x + r.w * 0.5, r.y + r.h * 0.5, 12_000);
    assert_eq!(st.player.as_ref().unwrap().episode().name, "Episode 2");
}

#[test]
fn top_bar_buttons_do_not_overlap() {
    let (db, mut st, m) = anime_state();
    play_with_subs(&db, &mut st, &m);
    let rects = [st.player_back_rect(), st.player_subs_rect(), st.player_settings_rect()];
    for w in rects.windows(2) {
        assert!(w[0].x + w[0].w <= w[1].x, "{:?} runs into {:?}", w[0], w[1]);
    }
}

// ---- Task 6: Player settings ----

#[test]
fn player_settings_rows_change_settings() {
    let (db, mut st, _m) = anime_state();
    assert!(SettingsSection::HUB.contains(&SettingsSection::Player));
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    let mut t = 10_000u64;
    let mut tap_row = |st: &mut AppState, row: usize| {
        let r = st.settings_row_rect(SettingsSection::Player, row);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, t, &db);
        st.on_touch(2, x, y, t + 40, &db);
        t += 1_000;
    };
    // Rows with several values open a list; picking a line sets and saves it.
    let mut choose = |st: &mut AppState, row: usize, label: &str| {
        tap_row(st, row);
        let r = st.choice_rows().into_iter().find(|(_, l, _)| l == label).map(|(r, _, _)| r).expect(label);
        st.on_touch(0, r.x + 10.0, r.y + 10.0, 900_000, &db);
        st.on_touch(2, r.x + 10.0, r.y + 10.0, 900_040, &db);
    };
    assert_eq!(st.settings.player_quality, "");
    choose(&mut st, 0, "1080p");
    assert_eq!(db.load_settings().player_quality, "1080p");
    choose(&mut st, 1, "15 s");
    assert_eq!(db.load_settings().player_skip_s, 15);
    choose(&mut st, 2, "95 %");
    assert_eq!(db.load_settings().player_watched_pct, 95);
    assert_eq!(st.settings.player_upscaler, "off", "the upscaler starts off");
    for (label, want) in [("Anime4K", "anime4k"), ("Snapdragon GSR", "gsr"), ("AMD FSR", "fsr"), ("NVIDIA NIS", "nis"), ("Off", "off")] {
        choose(&mut st, 4, label);
        assert_eq!(db.load_settings().player_upscaler, want);
    }
    assert_eq!(st.settings.player_smooth, 0, "smooth motion starts off");
    for (label, want) in [("2x", 2), ("3x", 3), ("4x", 4), ("5x", 5), ("Off", 0)] {
        choose(&mut st, 5, label);
        assert_eq!(db.load_settings().player_smooth, want);
    }
    drop(choose);
    tap_row(&mut st, 3);
    assert!(!db.load_settings().player_subs_on, "two values still flip");
}

#[test]
fn an_old_smooth_motion_switch_becomes_2x() {
    let db = MangaDb::open_in_memory().unwrap();
    db.set_setting("player_smooth", "1").unwrap();
    assert_eq!(db.load_settings().player_smooth, 2);
}

#[test]
fn an_old_anime4k_switch_carries_over_to_the_upscaler_choice() {
    let db = MangaDb::open_in_memory().unwrap();
    db.conn().execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('player_anime4k', '1')", []).unwrap();
    assert_eq!(db.load_settings().player_upscaler, "anime4k");
    let mut s = db.load_settings();
    s.player_upscaler = "fsr".into();
    db.save_settings(&s).unwrap();
    assert_eq!(db.load_settings().player_upscaler, "fsr", "a saved choice wins over the old switch");
}

#[test]
fn every_upscaler_has_a_name_for_the_settings_row() {
    for (key, name) in crate::model::PLAYER_UPSCALERS {
        assert!(!key.is_empty() && !name.is_empty());
    }
    assert_eq!(crate::model::player_upscaler_name("gsr"), "Snapdragon GSR");
    assert_eq!(crate::model::player_upscaler_name("something-old"), "Off");
}

#[test]
fn anime4k_runs_only_when_the_picture_is_enlarged() {
    // Anime4K's own rule: worth it when the picture is shown at 1.2x its size or more.
    assert!(AppState::anime4k_worth_it(720, 1080.0));
    assert!(!AppState::anime4k_worth_it(1080, 1080.0));
    assert!(!AppState::anime4k_worth_it(1000, 1150.0));
    assert!(!AppState::anime4k_worth_it(0, 1080.0));
}

// ---- Task 6: picture-in-picture and the player screen ----

fn screen_cmds(st: &AppState) -> Vec<bool> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::PlayerScreen { on } => Some(*on), _ => None }).collect()
}

#[test]
fn player_screen_command_on_open_and_close_only() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    assert_eq!(screen_cmds(&st), vec![true]);
    st.cmds.clear();
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
    st.player_next_episode(&db);
    assert!(screen_cmds(&st).is_empty(), "switching episodes keeps the player screen");
    st.close_player(&db);
    assert_eq!(screen_cmds(&st), vec![false]);
}

#[test]
fn pip_buttons_skip_and_toggle() {
    let (db, mut st) = playing_state(); // at 60 s, playing
    st.on_pip_action(1);
    assert_eq!(cmd_seek(&st), Some(70_000));
    st.on_pip_action(-1);
    assert_eq!(cmd_seek(&st), Some(60_000));
    st.cmds.clear();
    st.on_pip_action(0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
    assert!(!st.player.as_ref().unwrap().playing);
    let _ = db;
}

#[test]
fn pip_mode_hides_controls_and_ignores_touches() {
    let (db, mut st) = playing_state();
    st.on_pip_mode(true);
    tap(&mut st, &db, 1100.0, 1300.0, 10_000);
    st.player_tick(10_500);
    assert!(!st.player_osd_visible());
    st.on_pip_mode(false);
    tap(&mut st, &db, 1100.0, 1300.0, 12_000);
    st.player_tick(12_500);
    assert!(st.player_osd_visible());
}

#[test]
fn downloaded_episode_plays_from_disk() {
    let (db, mut st, m) = anime_state();
    let ep = db.list_chapters(m.id).unwrap()[1].clone();
    db.set_chapter_downloaded(ep.id, "/data/dl/c1").unwrap();
    st.cmds.clear();
    open_episode(&mut st, &db, &m, 1);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadDownloadedEpisode { path } if path == "/data/dl/c1")));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })), "no network needed");
    st.cmds.clear();
    st.on_videos_loaded(
        r#"[{"name":"Downloaded","lazy":false,"token":"local|0","videos":[
            {"token":"local|0|0","title":"720p","url":"file:///data/dl/c1/video.ts","headers":{},
             "subtitles":[{"url":"file:///data/dl/c1/sub0.vtt","lang":"English"}],"audio":[]}]}]"#,
        "",
    );
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { url, .. } if url == "file:///data/dl/c1/video.ts")));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchSubtitle { url, .. } if url == "file:///data/dl/c1/sub0.vtt")));
}

#[test]
fn saved_episode_description_becomes_one_local_server() {
    let desc = r#"{"video":"video.ts","title":"720p (HLS)","subtitles":[{"file":"sub0.vtt","lang":"English"}]}"#;
    let json = crate::player::downloaded_servers_json("/data/dl/c1", desc).expect("valid description");
    let servers = crate::player::parse_servers(&json);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "Downloaded");
    let v = &servers[0].videos[0];
    assert!(v.token.starts_with(crate::player::LOCAL_TOKEN));
    assert_eq!(v.url, "file:///data/dl/c1/video.ts");
    assert_eq!(v.title, "720p (HLS)");
    assert_eq!(v.subtitles, vec![crate::player::Track { url: "file:///data/dl/c1/sub0.vtt".into(), lang: "English".into() }]);
    assert!(crate::player::downloaded_servers_json("/d", "not json").is_none());
    assert!(crate::player::downloaded_servers_json("/d", "{}").is_none(), "no video file named");
}

// ---- The site sends no videos (it swallows its own errors) ----

const EMPTY: &str = r#"[{"name":"SEV (Sub)","lazy":false,"token":"9|0","videos":[]}]"#;

fn fetch_count(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchVideos { .. })).count()
}

#[test]
fn an_empty_answer_is_asked_for_again_once() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.cmds.clear();
    st.on_videos_loaded(EMPTY, "");
    assert_eq!(fetch_count(&st), 1, "asked again without showing an error");
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none() && p.loading);
    st.cmds.clear();
    st.on_videos_loaded(EMPTY, "");
    assert_eq!(fetch_count(&st), 0, "only once on its own");
    let err = st.player.as_ref().unwrap().error.clone().unwrap();
    assert!(err.contains("may be busy"), "{err}");
}

#[test]
fn tapping_the_error_asks_again() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.on_videos_loaded(EMPTY, "");
    st.on_videos_loaded(EMPTY, "");
    st.cmds.clear();
    let r = st.player_error_rect();
    st.on_touch(0, r.x + r.w * 0.5, r.y + r.h * 0.5, 50_000, &db);
    st.on_touch(2, r.x + r.w * 0.5, r.y + r.h * 0.5, 50_040, &db);
    assert_eq!(fetch_count(&st), 1);
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none() && p.loading);
}

#[test]
fn an_on_demand_server_is_tried_when_the_first_has_nothing() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.cmds.clear();
    st.on_videos_loaded(
        r#"[{"name":"SEV (Sub)","lazy":false,"token":"9|0","videos":[]},{"name":"SEV (English)","lazy":true,"token":"9|1","videos":[]}]"#,
        "",
    );
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadHoster { token } if token == "9|1")));
    assert_eq!(fetch_count(&st), 0);
    st.cmds.clear();
    st.on_hoster_loaded("9|1", r#"[{"token":"9|1|0","title":"720p","url":"https://v/e.m3u8","headers":{}}]"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|1|0")));
}

// ---- Reopening an episode reuses its links ----

const RESOLVED: &str = r#"{"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","headers":{"Referer":"https://kwik.cx/e/a"}}"#;

fn play_episode_once(st: &mut AppState, db: &MangaDb, m: &MangaItem) {
    open_episode(st, db, m, 1);
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(RESOLVED, "");
    st.close_player(db);
    st.cmds.clear();
}

fn play_urls(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::PlayVideo { url, .. } => Some(url.clone()), _ => None }).collect()
}

#[test]
fn reopening_an_episode_plays_its_saved_link_straight_away() {
    let (db, mut st, m) = anime_state();
    play_episode_once(&mut st, &db, &m);
    open_episode(&mut st, &db, &m, 1);
    assert_eq!(fetch_count(&st), 0, "the extension is not asked again");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { .. })));
    assert_eq!(play_urls(&st), vec!["https://v/1080.m3u8".to_string()]);
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.servers.len(), 2, "the server list is back for the quality drawer");
    assert_eq!(p.current, Some((0, 0)));
}

#[test]
fn a_saved_link_that_fails_is_replaced_by_a_fresh_one() {
    let (db, mut st, m) = anime_state();
    play_episode_once(&mut st, &db, &m);
    open_episode(&mut st, &db, &m, 1);
    st.on_playback_state(false, true, 30_000, 1_440_000, 1920, 1080, &db);
    st.cmds.clear();
    st.on_playback_error("HTTP 403");
    assert_eq!(fetch_count(&st), 1, "asks the extension for new links");
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none() && p.loading);
    assert_eq!(p.resume_ms, 30_000, "carries on where it was");
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(RESOLVED, "");
    st.cmds.clear();
    st.on_playback_error("HTTP 403");
    assert_eq!(fetch_count(&st), 0, "a fresh link that fails is not asked for again");
    st.on_video_resolved(r#"{"token":"9|0|1","url":"https://v/720.m3u8"}"#, "");
    st.on_playback_error("HTTP 403");
    assert!(st.player.as_ref().unwrap().error.is_some(), "with every version tried it is a real error");
}

#[test]
fn old_links_are_not_reused() {
    let (db, mut st, m) = anime_state();
    play_episode_once(&mut st, &db, &m);
    for v in st.video_links.values_mut() {
        v.saved_at = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(2 * 3600)).unwrap();
    }
    open_episode(&mut st, &db, &m, 1);
    assert_eq!(fetch_count(&st), 1);
}

#[test]
fn another_episode_does_not_use_this_ones_link() {
    let (db, mut st, m) = anime_state();
    play_episode_once(&mut st, &db, &m);
    open_episode(&mut st, &db, &m, 0);
    assert_eq!(fetch_count(&st), 1);
}

#[test]
fn about_has_a_licenses_row_that_opens_the_license_page() {
    let (db, mut st, _m) = anime_state();
    st.screen = Screen::SettingsSub(SettingsSection::About);
    let r = st.settings_row_rect(SettingsSection::About, 3);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 10_000, &db);
    st.on_touch(2, x, y, 10_040, &db);
    let opened: Vec<(String, String)> = st.cmds.iter().filter_map(|c| match c {
        AppCmd::OpenWebView { url, title } => Some((url.clone(), title.clone())),
        _ => None,
    }).collect();
    assert_eq!(opened, vec![("file:///android_asset/licenses.html".to_string(), "Open-source licenses".to_string())]);
}

#[test]
fn on_the_desktop_moving_the_mouse_shows_the_controls() {
    let (_db, mut st) = playing_state();
    st.desktop = true;
    st.player_tick(1_000_000);
    assert!(!st.player_osd_visible());
    assert!(st.player_pointer_moved(5_000_000), "a change to draw");
    assert!(st.player_osd_visible());
    st.player_tick(5_000_000 + 10_000);
    assert!(!st.player_osd_visible(), "and they hide again when the mouse rests");
}

#[test]
fn on_the_desktop_keys_pause_skip_and_change_the_volume() {
    use crate::ui::ReaderKey;
    let (_db, mut st) = playing_state();
    st.desktop = true;
    let skip = st.settings.player_skip_s as i64 * 1000;
    assert!(st.player_key(ReaderKey::Space, 1_000));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
    st.cmds.clear();
    assert!(st.player_key(ReaderKey::Right, 2_000));
    assert_eq!(cmd_seek(&st), Some(60_000 + skip));
    assert!(st.player_key(ReaderKey::Left, 3_000));
    assert_eq!(cmd_seek(&st), Some(60_000));
    st.cmds.clear();
    assert!(st.player_key(ReaderKey::Up, 4_000));
    let v = st.cmds.iter().rev().find_map(|c| match c { AppCmd::SetVolume { frac } => Some(*frac), _ => None });
    assert!((v.expect("volume") - 0.55).abs() < 0.01, "five steps of a hundred up from half");
    assert!(st.player_key(ReaderKey::Down, 5_000));
    assert!(!st.player_key(ReaderKey::Home, 6_000), "not a player key");
}

#[test]
fn on_the_desktop_dragging_up_or_down_changes_nothing() {
    let (db, mut st) = playing_state();
    st.desktop = true;
    st.on_touch(0, 300.0, 1200.0, 1_000, &db);
    st.on_touch(1, 302.0, 900.0, 1_050, &db);
    st.on_touch(2, 302.0, 900.0, 1_100, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { .. } | AppCmd::SetVolume { .. })));
}

#[test]
fn m_mutes_and_unmutes_back_to_the_same_level() {
    let (_db, mut st) = playing_state();
    st.desktop = true;
    let before = st.player.as_ref().unwrap().volume;
    let vol = |st: &AppState| st.cmds.iter().rev().find_map(|c| match c { AppCmd::SetVolume { frac } => Some(*frac), _ => None });
    assert!(st.player_toggle_mute(1_000));
    assert_eq!(vol(&st), Some(0.0));
    assert!(st.player_toggle_mute(2_000));
    assert!((vol(&st).unwrap() - before).abs() < 0.001, "back where it was");
}

#[test]
fn on_the_desktop_a_click_pauses_and_a_double_click_goes_full_screen() {
    let (db, mut st) = playing_state();
    st.desktop = true;
    // Above the middle buttons, on the picture itself.
    let (cx, cy) = (st.width * 0.5, st.height * 0.3);
    tap(&mut st, &db, cx, cy, 1_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)), "one click pauses");
    st.cmds.clear();
    tap(&mut st, &db, cx, cy, 5_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResumePlayer)), "another plays on");
    st.cmds.clear();
    // A quick second click: full screen, and the video plays as before.
    tap(&mut st, &db, cx, cy, 5_200);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ToggleFullscreen)));
    assert!(!st.player.as_ref().unwrap().playing, "paused as before the double click: its two clicks cancel out");
    // Even near the edges a double click never skips on a computer.
    st.cmds.clear();
    let left = st.width * 0.1;
    tap(&mut st, &db, left, cy, 9_000);
    tap(&mut st, &db, left, cy, 9_150);
    assert_eq!(cmd_seek(&st), None);
}

#[test]
fn the_desktop_player_has_no_padlock() {
    let (db, mut st) = playing_state();
    st.desktop = true;
    assert!(!st.player_shows_lock());
    st.player.as_mut().unwrap().osd_visible = true;
    let l = st.player_lock_rect();
    tap(&mut st, &db, l.x + l.w * 0.5, l.y + l.h * 0.5, 1_000);
    assert!(!st.player.as_ref().unwrap().locked);
}

#[test]
fn speeds_read_as_written() {
    assert_eq!(speed_label(1.5), "1.5x");
    assert_eq!(speed_label(2.0), "2x");
    assert_eq!(speed_label(0.75), "0.75x");
}

// ---- How smooth motion is made ----

fn desktop_with_rtx(rtx: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.5);
    st.desktop = true;
    st.rtx_frames = rtx;
    st.settings.player_smooth = 3;
    (db, st)
}

fn method_labels(st: &AppState) -> Option<Vec<String>> {
    let idx = st.player_method_row()?;
    let c = st.setting_choice_at(SettingsSection::Player, idx)?;
    Some(st.choice_options(c).0)
}

#[test]
fn the_smooth_motion_method_is_saved_and_old_settings_load_as_automatic() {
    let db = MangaDb::open_in_memory().unwrap();
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Automatic);
    let mut s = db.load_settings();
    for m in [SmoothMethod::Rtx, SmoothMethod::Blend, SmoothMethod::Automatic] {
        s.player_smooth_method = m;
        db.save_settings(&s).unwrap();
        assert_eq!(db.load_settings().player_smooth_method, m);
    }
    db.set_setting("player_smooth_method", "nonsense").unwrap();
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Automatic);
}

#[test]
fn the_method_row_shows_only_with_smooth_motion_on_a_computer_that_has_a_choice() {
    let (_db, mut st) = desktop_with_rtx(true);
    assert_eq!(st.player_method_row(), Some(6), "right after the strength");
    assert_eq!(method_labels(&st).unwrap(), ["Automatic", "NVIDIA RTX frames", "Frame blending"]);
    st.settings.player_smooth = 0;
    assert_eq!(st.player_method_row(), None, "nothing to choose with smooth motion off");
    let (_db, st) = desktop_with_rtx(false);
    assert_eq!(st.player_method_row(), None, "no card: blending is the only way");
    let (_db, mut phone) = desktop_with_rtx(true);
    phone.desktop = false;
    assert_eq!(phone.player_method_row(), None, "the phone has one way");
}

#[test]
fn choosing_a_method_is_kept_and_rtx_without_its_files_opens_add_ons() {
    let (db, mut st) = desktop_with_rtx(true);
    st.rtx_files_needed = true;
    st.apply_choice(Choice::PlayerSmoothMethod, 2, &db);
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Blend);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::GetRtxFiles)));
    st.apply_choice(Choice::PlayerSmoothMethod, 1, &db);
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Blend, "RTX waits for its files");
    assert_eq!(st.screen, Screen::Addons);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::GetRtxFiles)), "nothing is fetched on a choice");
    st.rtx_files_needed = false;
    st.apply_choice(Choice::PlayerSmoothMethod, 1, &db);
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Rtx);
    st.cmds.clear();
    st.apply_choice(Choice::PlayerSmoothMethod, 0, &db);
    assert_eq!(db.load_settings().player_smooth_method, SmoothMethod::Automatic);
}

#[test]
fn rtx_hdr_moves_down_two_rows_when_the_method_and_gives_way_rows_are_there() {
    let (db, mut st) = desktop_with_rtx(true);
    st.rtx_hdr = true;
    st.player_settings_tap(8, &db);
    assert!(st.settings.player_rtx_hdr);
    st.settings.player_smooth = 0;
    st.player_settings_tap(6, &db);
    assert!(!st.settings.player_rtx_hdr);
}

#[test]
fn which_way_the_host_makes_smooth_motion() {
    use crate::model::SmoothMethod::*;
    // (method, smooth, files ready, wants the RTX libraries for something else) -> (frames from RTX, load RTX)
    let table = [
        (Automatic, 3, true, false, false, false),
        (Automatic, 3, true, true, true, true),
        (Automatic, 3, false, true, false, true),
        (Automatic, 0, true, true, false, true),
        (Rtx, 3, true, false, true, true),
        (Rtx, 3, false, false, false, true),
        (Rtx, 0, true, false, false, false),
        (Blend, 3, true, false, false, false),
        (Blend, 3, true, true, false, true),
        (Blend, 0, true, true, false, true),
    ];
    for (m, smooth, ready, other, frames, load) in table {
        assert_eq!(m.wants_rtx_libs(smooth, other), load, "load {m:?} {smooth} {other}");
        assert_eq!(m.rtx_frames(smooth, ready && m.wants_rtx_libs(smooth, other)), frames, "frames {m:?} {smooth} {ready} {other}");
    }
}

// ---- Picture settings while a video plays ----

fn open_panel(st: &mut AppState, panel: crate::player::PlayerPanel) {
    let p = st.player.as_mut().unwrap();
    p.drawer_open = true;
    p.panel = panel;
    p.drawer_scroll = 0.0;
}

fn pick(st: &mut AppState, db: &MangaDb, label: &str, at: u64) {
    tap_panel(st, db, label, at);
}

fn look_cmds(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::PlayerLookChanged)).count()
}

#[test]
fn the_picture_list_has_the_rows_this_device_can_use() {
    use crate::player::PlayerPanel::Look;
    let (_db, mut st) = playing_state();
    open_panel(&mut st, Look);
    assert_eq!(panel_labels(&st), ["Picture", "Upscaler", "Smooth motion"], "a phone: no method, no HDR");
    st.desktop = true;
    st.rtx_frames = true;
    st.settings.player_smooth = 2;
    assert_eq!(panel_labels(&st), ["Picture", "Upscaler", "Smooth motion", "Motion method"]);
    st.rtx_hdr = true;
    assert_eq!(panel_labels(&st), ["Picture", "Upscaler", "Smooth motion", "Motion method", "NVIDIA RTX HDR"]);
    st.settings.player_smooth = 0;
    assert_eq!(panel_labels(&st), ["Picture", "Upscaler", "Smooth motion", "NVIDIA RTX HDR"], "no method with smooth motion off");
    let v = |st: &AppState, l: &str| {
        let a = st.player_panel_items().into_iter().find(|(n, _, _)| n == l).and_then(|(_, _, a)| a).unwrap();
        st.player_panel_value(a)
    };
    assert_eq!(v(&st, "Upscaler").as_deref(), Some("Off"));
    assert_eq!(v(&st, "Smooth motion").as_deref(), Some("Off"));
    assert_eq!(v(&st, "NVIDIA RTX HDR").as_deref(), Some("Off"));
}

#[test]
fn the_lists_open_with_ticks_and_the_same_lines_as_settings() {
    use crate::player::PlayerPanel::*;
    let (_db, mut st) = playing_state();
    open_panel(&mut st, Smooth);
    assert_eq!(panel_labels(&st), ["Smooth motion", "Off *", "2x", "3x", "4x", "5x"]);
    open_panel(&mut st, Upscaler);
    let names: Vec<String> = st.choice_options(Choice::PlayerUpscaler).0;
    let shown: Vec<String> = panel_labels(&st).into_iter().skip(1).map(|l| l.trim_end_matches(" *").to_string()).collect();
    assert_eq!(shown, names);
    assert!(names.contains(&"Off".to_string()));
    st.desktop = true;
    st.rtx_frames = true;
    st.settings.player_smooth = 3;
    open_panel(&mut st, SmoothMethod);
    assert_eq!(panel_labels(&st), ["Motion method", "Automatic *", "NVIDIA RTX frames", "Frame blending"]);
}

#[test]
fn choosing_in_the_player_saves_the_same_setting_and_tells_the_computer_host() {
    use crate::player::PlayerPanel::*;
    let (db, mut st) = playing_state();
    st.desktop = true;
    st.rtx_frames = true;
    st.rtx_video = true;
    open_panel(&mut st, Smooth);
    pick(&mut st, &db, "3x", 1_000);
    assert_eq!(db.load_settings().player_smooth, 3);
    assert_eq!(look_cmds(&st), 1);
    assert!(!st.player_drawer_open(), "picking closes the list, as the other lists do");
    open_panel(&mut st, SmoothMethod);
    pick(&mut st, &db, "Frame blending", 2_000);
    assert_eq!(db.load_settings().player_smooth_method, crate::model::SmoothMethod::Blend);
    open_panel(&mut st, Upscaler);
    pick(&mut st, &db, "AMD FSR", 3_000);
    assert_eq!(db.load_settings().player_upscaler, "fsr");
    assert_eq!(look_cmds(&st), 3);
    st.rtx_hdr = true;
    open_panel(&mut st, Look);
    st.cmds.clear();
    pick(&mut st, &db, "NVIDIA RTX HDR", 4_000);
    assert!(db.load_settings().player_rtx_hdr);
    assert_eq!(look_cmds(&st), 1);
    // The phone applies settings on its next frame, so it needs no request.
    let (db, mut phone) = playing_state();
    open_panel(&mut phone, Smooth);
    pick(&mut phone, &db, "2x", 1_000);
    assert_eq!(db.load_settings().player_smooth, 2);
    assert_eq!(look_cmds(&phone), 0);
}

#[test]
fn choosing_rtx_in_the_player_without_nvidias_files_opens_add_ons() {
    use crate::player::PlayerPanel::*;
    let (db, mut st) = playing_state();
    st.desktop = true;
    (st.rtx_video, st.rtx_frames, st.rtx_files_needed) = (true, true, true);
    open_panel(&mut st, Upscaler);
    pick(&mut st, &db, "NVIDIA RTX", 1_000);
    assert_ne!(db.load_settings().player_upscaler, "rtx", "greyed: not switched on");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::GetRtxFiles)), "and nothing is downloaded");
    assert_eq!(st.screen, Screen::Addons);
}

#[test]
fn the_picture_menu_row_exists_in_both_looks() {
    use crate::player::PlayerPanel;
    let (_db, mut st) = playing_state();
    for look in [Look::Classic, Look::Modern] {
        st.settings.look = look;
        open_panel(&mut st, PlayerPanel::Menu);
    assert!(st.player_panel_items().iter().any(|(l, _, a)| l == "Picture" && *a == Some(PanelAct::Open(PlayerPanel::Look))));
        assert_eq!(st.player_look_rect().w, 0.0, "{look:?}: no such button");
    }
}

#[test]
fn a_long_list_scrolls_no_further_than_its_last_line() {
    use crate::player::PlayerPanel::Menu;
    let (_db, mut st) = playing_state();
    st.settings.look = Look::Modern;
    st.height = 1080.0;
    st.width = 2340.0;
    open_panel(&mut st, Menu);
    let max = st.player_drawer_max_scroll();
    st.player.as_mut().unwrap().drawer_scroll = max;
    let n = st.player_panel_items().len();
    let last = st.player_drawer_row_rect(n - 1);
    assert!(st.player_drawer_row_shown(last), "the last line can be scrolled into view");
    st.player.as_mut().unwrap().drawer_scroll = 0.0;
    assert_eq!(st.player_drawer_max_scroll(), max);
}

#[test]
fn u_and_i_turn_the_upscaler_and_smooth_motion_off_and_back_on() {
    let (db, mut st) = playing_state();
    st.desktop = true;
    let hud = |st: &AppState| st.player.as_ref().unwrap().hud.map(|(h, _)| h);
    // Nothing remembered: Anime4K and 2x.
    assert!(st.player_toggle_upscaler(1_000, &db));
    assert_eq!(st.settings.player_upscaler, "anime4k");
    assert_eq!(hud(&st), Some(crate::player::Hud::Upscaler("Anime4K")));
    assert!(st.player_toggle_upscaler(2_000, &db));
    assert_eq!(db.load_settings().player_upscaler, "off");
    assert_eq!(hud(&st), Some(crate::player::Hud::Upscaler("Off")));
    st.settings.player_upscaler = "fsr".into();
    st.player_toggle_upscaler(3_000, &db);
    st.player_toggle_upscaler(4_000, &db);
    assert_eq!(st.settings.player_upscaler, "fsr", "back to the last one used");
    assert!(st.player_toggle_smooth(5_000, &db));
    assert_eq!((st.settings.player_smooth, hud(&st)), (2, Some(crate::player::Hud::Smooth(2))));
    st.settings.player_smooth = 4;
    st.player_toggle_smooth(6_000, &db);
    assert_eq!((db.load_settings().player_smooth, hud(&st)), (0, Some(crate::player::Hud::Smooth(0))));
    st.player_toggle_smooth(7_000, &db);
    assert_eq!(st.settings.player_smooth, 4);
    assert_eq!(look_cmds(&st), 7, "the host is told each time");
    st.screen = Screen::Main(MainTab::Library);
    assert!(!st.player_toggle_smooth(8_000, &db), "only in the player");
}

#[test]
fn what_the_player_must_do_for_a_change_of_look() {
    use crate::model::{LookChange::*, VideoLook, look_change};
    let l = |u: &str, s: u32, m: SmoothMethod, hdr: bool| VideoLook { upscaler: u.into(), smooth: s, method: m, hdr };
    use SmoothMethod::*;
    // (old, new, engine has NVIDIA's libraries, they could be loaded now) -> what happens
    let table = [
        (l("off", 0, Automatic, false), l("off", 0, Automatic, false), false, true, Nothing),
        (l("off", 0, Automatic, false), l("anime4k", 0, Automatic, false), false, true, Live),
        (l("anime4k", 0, Automatic, false), l("fsr", 0, Automatic, false), false, true, Live),
        (l("off", 0, Automatic, false), l("off", 3, Automatic, false), false, true, Live),
        (l("off", 3, Automatic, false), l("off", 0, Automatic, false), false, true, Live),
        (l("off", 3, Automatic, false), l("off", 3, Blend, false), false, true, Live),
        (l("off", 0, Automatic, false), l("rtx", 0, Automatic, false), false, true, Reopen),
        (l("off", 0, Automatic, false), l("rtx", 0, Automatic, false), true, true, Live),
        (l("off", 0, Automatic, false), l("rtx", 0, Automatic, false), false, false, Live),
        (l("off", 3, Automatic, false), l("off", 3, Rtx, false), false, true, Reopen),
        (l("off", 3, Automatic, false), l("off", 3, Rtx, false), true, true, Live),
        (l("off", 0, Automatic, false), l("off", 0, Automatic, true), false, true, Reopen),
        (l("rtx", 3, Automatic, false), l("off", 0, Automatic, false), true, true, Live),
        (l("rtx", 3, Automatic, false), l("rtx", 3, Blend, false), true, true, Live),
        (l("off", 0, Rtx, false), l("off", 4, Rtx, false), false, true, Reopen),
    ];
    for (i, (old, new, engine, ready, want)) in table.into_iter().enumerate() {
        assert_eq!(look_change(&old, &new, engine, ready), want, "row {i}: {old:?} -> {new:?}");
    }
}

// ---- What gives way when the graphics card runs out of time ----

fn way_labels(st: &AppState) -> Option<Vec<String>> {
    let idx = st.player_gives_way_row()?;
    let c = st.setting_choice_at(SettingsSection::Player, idx)?;
    Some(st.choice_options(c).0)
}

#[test]
fn what_gives_way_is_saved_and_old_settings_keep_the_sharpness() {
    use crate::model::GiveWay;
    let db = MangaDb::open_in_memory().unwrap();
    assert_eq!(db.load_settings().player_gives_way, GiveWay::Sharpness, "nobody's playback changes until they choose");
    let mut s = db.load_settings();
    for g in [GiveWay::SmoothMotion, GiveWay::Sharpness] {
        s.player_gives_way = g;
        db.save_settings(&s).unwrap();
        assert_eq!(db.load_settings().player_gives_way, g);
    }
    db.set_setting("player_gives_way", "nonsense").unwrap();
    assert_eq!(db.load_settings().player_gives_way, GiveWay::Sharpness);
}

#[test]
fn the_gives_way_row_sits_after_the_method_row_and_shows_where_it_can_matter() {
    let (_db, mut st) = desktop_with_rtx(true);
    assert_eq!(st.player_gives_way_row(), Some(7), "right after the method row");
    assert_eq!(way_labels(&st).unwrap(), ["Keep sharpness", "Keep smooth motion"]);
    assert_eq!(st.player_hdr_row(), 8, "the HDR row moves down one");
    let rows = st.settings_rows(SettingsSection::Player);
    let r = rows.iter().find(|r| r.0 == "When the card can't keep up").expect("the row is on the page");
    assert_eq!(r.2, SetRowKind::Value("Keep sharpness".into()));
    assert!(r.1.is_empty(), "{}", r.1);
    st.settings.player_smooth = 0;
    assert_eq!(st.player_gives_way_row(), None, "same condition as the method row");
    let (_db, st) = desktop_with_rtx(false);
    assert_eq!(st.player_gives_way_row(), None, "no RTX card: nothing to give up");
}

#[test]
fn picking_what_gives_way_is_saved() {
    use crate::model::GiveWay;
    let (db, mut st) = desktop_with_rtx(true);
    st.apply_choice(Choice::PlayerGivesWay, 1, &db);
    assert_eq!(st.settings.player_gives_way, GiveWay::SmoothMotion);
    assert_eq!(db.load_settings().player_gives_way, GiveWay::SmoothMotion);
    st.apply_choice(Choice::PlayerGivesWay, 0, &db);
    assert_eq!(db.load_settings().player_gives_way, GiveWay::Sharpness);
}

#[test]
fn a_note_from_the_player_shows_once_and_goes_away_by_itself() {
    let (_db, mut st) = playing_state();
    st.clock_ms = 10_000;
    st.on_player_note("Upscaling lowered to 1440p to keep 4x smooth motion.");
    let shown = st.player.as_ref().unwrap().note.clone();
    assert_eq!(shown.as_ref().map(|n| n.0.as_str()), Some("Upscaling lowered to 1440p to keep 4x smooth motion."));
    assert!(st.player_wants_tick(), "it needs ticks to go away");
    st.player_tick(11_000);
    assert!(st.player.as_ref().unwrap().note.is_some(), "still there a second later");
    st.player_tick(shown.unwrap().1 + 1);
    assert!(st.player.as_ref().unwrap().note.is_none(), "gone after its time");
    // With no video playing there is nothing to tell.
    st.player = None;
    st.on_player_note("anything");
}

#[test]
fn next_video_skips_what_failed_and_keeps_the_pick_order() {
    let v = |tok: &str, t: &str, pref: bool| VideoOption { token: tok.into(), title: t.into(), preferred: pref, ..Default::default() };
    let servers = vec![
        Server { name: "A".into(), videos: vec![v("a0", "1080p", false), v("a1", "720p", false)], ..Default::default() },
        Server { name: "B".into(), videos: vec![v("b0", "360p", false), v("b1", "720p", true)], ..Default::default() },
    ];
    let tried = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(next_video(&servers, &tried(&[]), "720p"), Some((1, 1)), "nothing failed yet: the usual pick");
    assert_eq!(next_video(&servers, &tried(&["b1"]), "720p"), Some((0, 1)), "then the quality setting");
    assert_eq!(next_video(&servers, &tried(&["b1", "a1"]), "720p"), Some((0, 0)), "then listing order");
    assert_eq!(next_video(&servers, &tried(&["b1", "a1", "a0"]), "720p"), Some((1, 0)));
    assert_eq!(next_video(&servers, &tried(&["b1", "a1", "a0", "b0"]), "720p"), None, "all tried: give up");
}

#[test]
fn a_video_that_cannot_play_hands_over_to_the_next_one_by_itself() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/1080.m3u8"}"#, "");
    st.on_playback_state(false, true, 30_000, 1_440_000, 1920, 1080, &db);
    st.cmds.clear();
    st.on_playback_error("This site sent a web page, not a video.");
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none() && p.loading, "no failure card while another version is left");
    assert_eq!(p.current, Some((0, 1)));
    assert_eq!(p.resume_ms, 30_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|0|1")));
    st.on_video_resolved(r#"{"token":"9|0|1","url":"https://v/720.m3u8"}"#, "");
    st.cmds.clear();
    st.on_playback_error("This site sent a web page, not a video.");
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.error.as_deref(), Some("This site sent a web page, not a video."), "nothing left to try: the plain sentence stays");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { .. })));
}

fn trk(lang: &str) -> crate::player::Track {
    crate::player::Track { url: format!("https://v/{lang}.vtt"), lang: lang.into() }
}

#[test]
fn the_first_subtitle_is_a_full_one_in_the_language_not_a_forced_or_signs_only_one() {
    use crate::player::default_sub_track;
    // The source lists the forced one first (as AniZone does).
    let tracks = [trk("English - Forced"), trk("English")];
    assert_eq!(default_sub_track(&tracks, false), Some(1));
    for signs in ["English (Signs)", "English - Signs & Songs", "English [Forced]", "english signs and songs", "Forced"] {
        let t = [trk(signs), trk("Japanese"), trk("English")];
        assert_eq!(default_sub_track(&t, false), Some(2), "{signs}");
    }
    // Only a forced one in the language: it is all there is.
    assert_eq!(default_sub_track(&[trk("Japanese"), trk("English - Forced")], false), Some(1));
    // The sound is already in the language: the forced one (signs only) is the right default.
    assert_eq!(default_sub_track(&tracks, true), Some(0));
    // With no forced one nothing changes: English first, else the first.
    assert_eq!(default_sub_track(&[trk("French"), trk("English")], false), Some(1));
    assert_eq!(default_sub_track(&[trk("French"), trk("German")], false), Some(0));
    assert_eq!(default_sub_track(&[], false), None);
    // A word that only contains the letters is not a forced track.
    assert_eq!(default_sub_track(&[trk("English (Assigned)"), trk("English")], false), Some(0));
}

#[test]
fn a_video_that_is_slow_to_arrive_keeps_loading_without_a_complaint() {
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 0);
    // The list of videos is asked for and nothing comes for a long time: slow is not an error.
    assert!(st.player.as_ref().unwrap().loading);
    for t in [10_000, 40_000, 120_000, 600_000] {
        st.tick_indicator(t);
    }
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none(), "a slow source only keeps loading: {:?}", p.error);
    assert!(p.loading, "the loading indicator stays");
}

#[test]
fn a_failed_video_shows_the_way_back_at_once() {
    let (db, mut st) = playing_state();
    // The other version is tried first; when it fails too the card shows.
    st.on_playback_error("HTTP 403");
    st.on_video_resolved(r#"{"token":"9|0|1","url":"https://v/720.m3u8"}"#, "");
    st.player.as_mut().unwrap().osd_visible = false;
    st.on_playback_error("HTTP 403");
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_some());
    assert!(p.osd_visible, "the back button shows with the failure card");
    // The phone's player may go on saying it is "playing" while it waits: the controls still stay.
    st.on_playback_state(true, false, 0, 1_440_000, 1920, 1080, &db);
    st.player_tick(60_000);
    assert!(st.player.as_ref().unwrap().osd_visible, "the way back stays for as long as the card does");
}

#[test]
fn a_stream_that_stays_buffering_keeps_buffering_without_a_complaint() {
    let (db, mut st) = playing_state();
    st.on_playback_state(false, true, 60_000, 1_440_000, 1920, 1080, &db);
    for t in [1_000, 31_000, 90_000, 600_000] {
        st.tick_indicator(t);
    }
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none(), "buffering for a long time is not an error: {:?}", p.error);
    assert!(p.buffering, "still waiting for the stream");
}

#[test]
fn player_record_clip_and_save_pill_emits_export_command() {
    use crate::player::PlayerPanel;
    let (db, mut st) = playing_state();
    st.on_playback_state(true, false, 12_000, 1_440_000, 1920, 1080, &db);
    open_panel(&mut st, PlayerPanel::Menu);
    assert!(st.player_panel_items().iter().any(|(l, _, a)| l == "Record clip" && *a == Some(PanelAct::ToggleClip)));

    // Start recording at 12s
    st.player_toggle_clip(1_000);
    assert_eq!(st.player.as_ref().unwrap().clip_start_ms, Some(12_000));
    let pill = st.player_clip_pill_rects().expect("recording pill visible");

    // Advance playback to 19.5s and tap Save on the floating pill
    st.on_playback_state(true, false, 19_500, 1_440_000, 1920, 1080, &db);
    st.cmds.clear();
    st.on_touch(0, pill.save.x + 6.0, pill.save.y + 6.0, 2_000, &db);
    st.on_touch(2, pill.save.x + 6.0, pill.save.y + 6.0, 2_020, &db);
    assert!(st.player.as_ref().unwrap().clip_start_ms.is_none());
    assert!(st.player.as_ref().unwrap().clip_saving);

    let clip = st.cmds.iter().find_map(|c| match c {
        AppCmd::ExportVideoClip { start_ms, end_ms, suggested_name, .. } => {
            Some((*start_ms, *end_ms, suggested_name.clone()))
        }
        _ => None,
    }).expect("ExportVideoClip emitted");
    assert_eq!(clip.0, 12_000);
    assert_eq!(clip.1, 19_500);
    assert!(clip.2.contains("_clip_12s_19s"));

    st.on_video_clip_saved(Some("Movies/Holo Manga"), None);
    assert!(!st.player.as_ref().unwrap().clip_saving);
    assert_eq!(st.toast_msg, "Saved clip to Movies/Holo Manga");
}

#[test]
fn paused_and_locked_player_stay_at_zero_ticks_and_hidden_osd_ignores_clock_updates() {
    let (db, mut st) = playing_state();
    st.clock_ms = 10_000;
    // Initial transition to playing with OSD hidden: visual change once (size + buffering),
    // then steady clock updates do not ask for redundant redraws while OSD is hidden.
    st.player.as_mut().unwrap().osd_visible = false;
    // Buffering transition triggers redraw; steady clock updates while OSD is hidden do not.
    assert!(st.on_playback_state(true, true, 1_000, 1_440_000, 1920, 1080, &db));
    assert!(st.on_playback_state(true, false, 1_000, 1_440_000, 1920, 1080, &db));
    assert!(!st.on_playback_state(true, false, 1_250, 1_440_000, 1920, 1080, &db));
    assert!(!st.on_playback_state(true, false, 2_000, 1_440_000, 1920, 1080, &db));
    assert!(!st.player_wants_tick());
    assert_eq!(st.player_tick_wake_ms(), None);

    // Paused with OSD visible: OSD stays up while paused, so zero timer ticks are needed.
    assert!(st.on_playback_state(false, false, 2_000, 1_440_000, 1920, 1080, &db));
    st.player.as_mut().unwrap().osd_visible = true;
    st.player.as_mut().unwrap().osd_until = 14_000;
    assert!(!st.player_wants_tick(), "paused OSD must not spin a tick timer");
    assert_eq!(st.player_tick_wake_ms(), None);

    // Playing with OSD visible: wants a single wake at osd_until, and clock ticks redraw.
    assert!(st.on_playback_state(true, false, 2_000, 1_440_000, 1920, 1080, &db));
    assert!(st.player_wants_tick());
    assert_eq!(st.player_tick_wake_ms(), Some(14_000));
    assert!(st.on_playback_state(true, false, 3_000, 1_440_000, 1920, 1080, &db));

    // Locked after lock hint expires: zero timer ticks.
    st.player.as_mut().unwrap().osd_visible = false;
    st.player.as_mut().unwrap().locked = true;
    st.player.as_mut().unwrap().lock_hint_until = 12_000;
    assert!(st.player_wants_tick());
    assert_eq!(st.player_tick_wake_ms(), Some(12_000));
    st.clock_ms = 12_500;
    assert!(!st.player_wants_tick(), "expired lock hint must stay idle");
    assert_eq!(st.player_tick_wake_ms(), None);
}

#[test]
fn html_only_title_description_reports_zero_lines_without_spinning() {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 1920.0;
    st.detail_manga = Some(MangaItem {
        source_id: 5,
        url: "/m/html".into(),
        title: "HTML Desc".into(),
        description: "<br><p>   </p>".into(),
        ..Default::default()
    });
    assert_eq!(st.title_desc_total_lines(), 0);
    st.set_desc_lines_measured(0);
    assert_eq!(st.title_desc_total_lines(), 0);
}

#[test]
fn one_hand_setting_persists_and_hides_on_desktop_and_portrait() {
    use crate::model::PlayerOneHand;
    let (db, mut st) = playing_state();
    assert_eq!(st.settings.player_one_hand, PlayerOneHand::Off);
    assert!(st.player_one_hand_side().is_none());
    assert!(st.player_one_hand_row().is_some(), "phone shows One-hand controls in Player settings");

    st.settings.player_one_hand = PlayerOneHand::Right;
    db.save_settings(&st.settings).unwrap();
    let loaded = db.load_settings();
    assert_eq!(loaded.player_one_hand, PlayerOneHand::Right);
    assert_eq!(st.player_one_hand_side(), Some(PlayerOneHand::Right));

    // Portrait falls back cleanly to normal portrait layout.
    let (lw, lh) = (st.width, st.height);
    (st.width, st.height) = (1080.0, 1920.0);
    assert!(st.player_one_hand_side().is_none());
    assert!(st.player_one_hand_rects().is_none());
    (st.width, st.height) = (lw, lh);

    // Desktop never activates one-hand controls and hides the phone-only setting row.
    st.desktop = true;
    assert!(st.player_one_hand_side().is_none());
    assert!(st.player_one_hand_row().is_none());
}

#[test]
fn one_hand_layout_clears_palm_zone_mirrors_sides_and_docks_drawer() {
    use crate::model::PlayerOneHand;
    let (_, mut st) = playing_state();
    st.player.as_mut().unwrap().intro_ms = Some((50_000, 140_000));

    // Test both compact 16:9 Android phone (SH_04H) and notched iPhone landscape.
    let screens = [
        ("SH_04H", 1920.0f32, 1080.0f32, 3.0f32, 0.0f32, 0.0f32, 0.0f32),
        ("iPhone", 2532.0, 1170.0, 3.0, 141.0, 141.0, 63.0),
    ];
    for (name, w, h, d, li, ri, bi) in screens {
        st.width = w;
        st.height = h;
        st.density = d;
        st.left_ins = li;
        st.right_ins = ri;
        st.bot_ins = bi;

        for side in [PlayerOneHand::Right, PlayerOneHand::Left] {
            st.settings.player_one_hand = side;
            let oh = st.player_one_hand_rects().expect("one-hand rects active");
            assert!(oh.palm_strip.w >= ONE_HAND_PALM_DP * d - 0.1, "{name} {side:?}: >= 28dp palm zone");
            // Top cluster strictly above Vertical Trio -> Playback -> Utility, clearing bottom subtitle zone.
            assert!(oh.back.y + oh.back.h < oh.vol_card.y, "{name} {side:?}: back clears vertical trio");
            assert!((oh.vol_card.y - oh.bri_card.y).abs() < 0.5 && (oh.bri_card.y - oh.seek_card.y).abs() < 0.5);
            assert!(oh.vol_card.y + oh.vol_card.h < oh.play_capsule.y, "{name} {side:?}: vertical trio clears play");
            assert!(oh.play_capsule.y + oh.play_capsule.h < oh.util_pill.y, "{name} {side:?}: play clears util");
            let sub_clear_dp = (h - (oh.util_pill.y + oh.util_pill.h)) / d;
            assert!(sub_clear_dp >= 50.0, "{name} {side:?}: clears bottom subtitle band ({sub_clear_dp}dp)");
            // Skip Intro sits beside Utility without overlapping any pod row.
            let intro = oh.skip_intro.expect("skip intro rect");
            assert!((intro.y - oh.util_pill.y).abs() < 0.5, "{name} {side:?}: skip intro aligns with utility row");
            if side == PlayerOneHand::Left {
                assert!(intro.x > oh.util_pill.x + oh.util_pill.w + 4.0 * d, "{name} Left: skip intro clears util");
                assert!(oh.vol_card.x < oh.bri_card.x && oh.bri_card.x < oh.seek_card.x, "Left order: Vol · Bri · Seek");
            } else {
                assert!(intro.x + intro.w < oh.util_pill.x - 4.0 * d, "{name} Right: skip intro clears util");
                assert!(oh.seek_card.x < oh.bri_card.x && oh.bri_card.x < oh.vol_card.x, "Right mirror: Seek · Bri · Vol");
            }
            // Subtitles stay put at the bottom in one-hand mode (no upward jump into controls).
            assert_eq!(st.player_subtitle_lift(h - bi), 0.0, "{name} {side:?}: subtitles stay anchored at bottom");

            // All interactive controls stay completely outside the palm rejection dead zone.
            for r in [oh.back, oh.ep_pill, oh.vol_card, oh.bri_card, oh.seek_card, oh.play_capsule, oh.util_pill, oh.unlock_pill] {
                if side == PlayerOneHand::Right {
                    assert!(r.x + r.w <= oh.palm_strip.x + 0.5, "{name} Right: control clears palm strip");
                } else {
                    assert!(r.x >= oh.palm_strip.x + oh.palm_strip.w - 0.5, "{name} Left: control clears palm strip");
                }
            }
            // Drawer anchors on the active thumb side.
            let dr = st.player_drawer_rect();
            if side == PlayerOneHand::Left {
                assert!(dr.x < w * 0.25, "{name} Left: drawer docks on left side");
            } else {
                assert!(dr.x + dr.w > w * 0.75, "{name} Right: drawer docks on right side");
            }
        }
    }
}

#[test]
fn one_hand_guardrails_palm_zone_tap_to_wake_flip_and_menu() {
    use crate::model::PlayerOneHand;
    use crate::player::PlayerPanel;
    let (db, mut st) = playing_state();
    st.width = 1920.0;
    st.height = 1080.0;
    st.density = 3.0;
    st.settings.player_one_hand = PlayerOneHand::Right;
    st.player.as_mut().unwrap().osd_visible = false;
    let oh = st.player_one_hand_rects().unwrap();

    // 1. Touch inside 28 dp right palm bezel is 100% ignored (no HUD wake, no 2x boost, no drag).
    let px = oh.palm_strip.x + oh.palm_strip.w * 0.5;
    st.on_touch(0, px, 540.0, 1_000, &db);
    st.player_tick(1_600);
    assert!(!st.player.as_ref().unwrap().boosted, "palm rest must never trigger 2x speed boost");
    st.on_touch(2, px, 540.0, 1_650, &db);
    assert!(!st.player.as_ref().unwrap().osd_visible, "palm tap must never wake HUD");

    // 2. First tap on bare video (right side, outside palm zone) wakes HUD without pausing.
    let wake_x = oh.play.x + oh.play.w * 0.5;
    let wake_y = oh.play.y + oh.play.h * 0.5;
    tap(&mut st, &db, wake_x, wake_y, 2_000);
    assert!(st.player.as_ref().unwrap().osd_visible, "tap wakes HUD");
    assert!(st.player.as_ref().unwrap().playing, "first tap must not trigger pause button");

    // 3. Immediate tap (180ms later) on visible Play/Pause button pauses instead of double-tap skipping!
    st.cmds.clear();
    tap(&mut st, &db, wake_x, wake_y, 2_180);
    assert!(!st.player.as_ref().unwrap().playing, "tapping visible pause button must pause immediately");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "must not misfire double-tap skip");

    // 4. 1-tap ⇄ flip switches Right -> Left and persists to DB.
    tap(&mut st, &db, oh.flip.x + oh.flip.w * 0.5, oh.flip.y + oh.flip.h * 0.5, 2_600);
    assert_eq!(st.settings.player_one_hand, PlayerOneHand::Left);
    assert_eq!(db.load_settings().player_one_hand, PlayerOneHand::Left);

    // 5. Opening Settings -> One-hand controls subpanel switches back to Off cleanly.
    let oh_left = st.player_one_hand_rects().unwrap();
    tap(&mut st, &db, oh_left.settings.x + oh_left.settings.w * 0.5, oh_left.settings.y + oh_left.settings.h * 0.5, 3_000);
    assert!(st.player.as_ref().unwrap().drawer_open);
    assert_eq!(st.player.as_ref().unwrap().panel, PlayerPanel::Menu);
    let idx = st
        .player_panel_items()
        .iter()
        .position(|(_, _, act)| *act == Some(PanelAct::Open(PlayerPanel::OneHand)))
        .expect("One-hand controls row in player menu");
    let row = st.player_drawer_row_rect(idx);
    tap(&mut st, &db, row.x + row.w * 0.5, row.y + row.h * 0.5, 3_300);
    assert_eq!(st.player.as_ref().unwrap().panel, PlayerPanel::OneHand);
    let off_idx = st
        .player_panel_items()
        .iter()
        .position(|(_, _, act)| *act == Some(PanelAct::Pick(Choice::PlayerOneHand, 0)))
        .expect("Off choice in OneHand panel");
    let off_row = st.player_drawer_row_rect(off_idx);
    tap(&mut st, &db, off_row.x + off_row.w * 0.5, off_row.y + off_row.h * 0.5, 3_600);
    assert_eq!(st.settings.player_one_hand, PlayerOneHand::Off);
    assert!(st.player.as_ref().unwrap().osd_visible);
}

#[test]
fn one_hand_gestures_volume_only_and_vertical_hold_to_expand_precision_focus() {
    use crate::model::PlayerOneHand;
    use crate::ui::OneHandFocus;
    let (db, mut st) = playing_state();
    st.width = 1920.0;
    st.height = 1080.0;
    st.density = 3.0;
    st.settings.player_one_hand = PlayerOneHand::Right;
    st.player.as_mut().unwrap().osd_visible = false;
    st.on_player_levels(0.5, 0.4);
    st.cmds.clear();

    // 1. Bare-video vertical swipe on the LEFT side adjusts Volume ONLY (never Brightness).
    st.on_touch(0, 400.0, 600.0, 1_000, &db);
    st.on_touch(1, 400.0, 400.0, 1_050, &db);
    st.on_touch(2, 400.0, 400.0, 1_100, &db);
    assert!(st.player.as_ref().unwrap().volume > 0.6, "vertical swipe adjusts volume");
    assert!((st.player.as_ref().unwrap().brightness - 0.4).abs() < 0.001, "vertical swipe must not change brightness");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { .. })));

    // 2. Small horizontal wobble (18 dp < 24 dp slop) does not seek.
    st.cmds.clear();
    st.on_touch(0, 900.0, 500.0, 2_000, &db);
    st.on_touch(1, 900.0 + 18.0 * 3.0, 500.0, 2_050, &db);
    st.on_touch(2, 900.0 + 18.0 * 3.0, 500.0, 2_100, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "< 24dp drag must not seek");

    // 3. Bed-safe seek (> 24 dp horizontal), then drag back to ±0s -> cancels cleanly with no SeekPlayer.
    st.cmds.clear();
    st.on_touch(0, 900.0, 500.0, 3_000, &db);
    st.on_touch(1, 1_200.0, 500.0, 3_050, &db);
    st.on_touch(1, 905.0, 500.0, 3_100, &db);
    st.on_touch(2, 905.0, 500.0, 3_150, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "drag back to ~0s cancels seek");
    assert_eq!(st.player.as_ref().unwrap().position_ms, 60_000);

    // 4. Intentional horizontal seek (> 1s delta) commits cleanly.
    st.cmds.clear();
    st.on_touch(0, 900.0, 500.0, 4_000, &db);
    st.on_touch(1, 1_280.0, 500.0, 4_050, &db);
    st.on_touch(2, 1_280.0, 500.0, 4_100, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms } if *ms > 70_000)));

    // 5. Hold-to-Expand Focus on Brightness: zero jump on press, dragging up reaches 100%, release exits Focus.
    st.player.as_mut().unwrap().osd_visible = true;
    st.on_player_levels(0.55, 0.40);
    let oh = st.player_one_hand_rects().unwrap();
    st.cmds.clear();
    let bx = oh.bri_card.x + oh.bri_card.w * 0.5;
    let by = oh.bri_card.y + oh.bri_card.h * 0.7;
    st.on_touch(0, bx, by, 5_000, &db);
    assert_eq!(st.player_one_hand_focus(), Some(OneHandFocus::Brightness));
    assert!((st.player.as_ref().unwrap().brightness - 0.40).abs() < 0.001, "zero jump on press");
    assert!(st.cmds.is_empty(), "press without movement must not emit spurious brightness jump");
    let bri_track = oh.focus_track(OneHandFocus::Brightness, st.density);
    assert!(bri_track.h > oh.bri_track.h * 2.0, "focus rail expands >2x taller for precision");
    st.on_touch(1, bx, bri_track.y, 5_050, &db);
    assert!((st.player.as_ref().unwrap().brightness - 1.0).abs() < 0.01, "dragging to top reaches 100%");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetBrightness { frac } if *frac > 0.99)));
    st.on_touch(2, bx, bri_track.y, 5_100, &db);
    assert_eq!(st.player_one_hand_focus(), None, "release collapses immediately back to rest");

    // 6. Hold-to-Expand Focus on Volume: drag down reduces volume cleanly, touch cancel reverts to start.
    st.cmds.clear();
    let vx = oh.vol_card.x + oh.vol_card.w * 0.5;
    let vy = oh.vol_card.y + oh.vol_card.h * 0.5;
    st.on_touch(0, vx, vy, 5_500, &db);
    assert_eq!(st.player_one_hand_focus(), Some(OneHandFocus::Volume));
    let vol_track = oh.focus_track(OneHandFocus::Volume, st.density);
    st.on_touch(1, vx, vol_track.y + vol_track.h, 5_550, &db);
    assert!(st.player.as_ref().unwrap().volume < 0.02, "dragging to bottom mutes cleanly");
    st.on_touch(3, vx, vol_track.y + vol_track.h, 5_600, &db); // OS cancel
    assert!((st.player.as_ref().unwrap().volume - 0.55).abs() < 0.01, "cancel restores starting volume");
    assert_eq!(st.player_one_hand_focus(), None);

    // 7. Hold-to-Expand Focus on Timeline: press + release with 0 move does NOT seek; drag up scrubs & commits.
    st.player.as_mut().unwrap().position_ms = 60_000;
    st.player.as_mut().unwrap().duration_ms = 600_000;
    st.cmds.clear();
    let sx = oh.seek_card.x + oh.seek_card.w * 0.5;
    let sy = oh.seek_card.y + oh.seek_card.h * 0.6;
    st.on_touch(0, sx, sy, 6_000, &db);
    assert_eq!(st.player_one_hand_focus(), Some(OneHandFocus::Timeline));
    st.on_touch(2, sx, sy, 6_050, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "zero-move hold must not emit SeekPlayer");
    assert_eq!(st.player_one_hand_focus(), None);

    st.on_touch(0, sx, sy, 6_200, &db);
    let seek_track = oh.focus_track(OneHandFocus::Timeline, st.density);
    st.on_touch(1, sx, seek_track.y + seek_track.h * 0.25, 6_250, &db);
    st.on_touch(2, sx, seek_track.y + seek_track.h * 0.25, 6_300, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms } if *ms > 120_000)), "dragging timeline up seeks forward");
    assert!(st.player.as_ref().unwrap().position_ms > 120_000);
    assert_eq!(st.player_one_hand_focus(), None);
}

#[test]
fn one_hand_bed_lock_requires_half_second_hold_and_stays_idle_at_rest() {
    use crate::model::PlayerOneHand;
    let (db, mut st) = playing_state();
    st.width = 1920.0;
    st.height = 1080.0;
    st.density = 3.0;
    st.settings.player_one_hand = PlayerOneHand::Right;
    st.player.as_mut().unwrap().osd_visible = true;
    let oh = st.player_one_hand_rects().unwrap();

    // Tap Bed Lock button -> locks screen and hides OSD.
    tap(&mut st, &db, oh.lock.x + oh.lock.w * 0.5, oh.lock.y + oh.lock.h * 0.5, 1_000);
    assert!(st.player.as_ref().unwrap().locked);
    assert!(!st.player.as_ref().unwrap().osd_visible);

    // Wait for lock hint to expire -> must be 100% idle (0 timer ticks).
    st.clock_ms = 5_000;
    assert!(!st.player_wants_tick());
    assert_eq!(st.player_tick_wake_ms(), None);

    // Single tap on unlock pill wakes hint but does NOT unlock!
    let (ux, uy) = (oh.unlock_pill.x + oh.unlock_pill.w * 0.5, oh.unlock_pill.y + oh.unlock_pill.h * 0.5);
    tap(&mut st, &db, ux, uy, 6_000);
    assert!(st.player.as_ref().unwrap().locked, "single tap must never unlock Bed Lock");

    // Short hold (300ms < 500ms) advances progress ring, then releasing stays LOCKED.
    st.clock_ms = 6_200;
    st.on_touch(0, ux, uy, 6_200, &db);
    assert!(st.player_unlock_holding());
    assert!(st.player_wants_tick());
    st.clock_ms = 6_500;
    st.player_tick(6_500);
    assert!(st.player_unlock_hold_progress() >= 0.55 && st.player_unlock_hold_progress() < 1.0);
    assert!(st.player.as_ref().unwrap().locked);
    st.on_touch(2, ux, uy, 6_500, &db);
    assert!(st.player.as_ref().unwrap().locked, "releasing before 0.5s must stay locked");
    assert_eq!(st.player_unlock_hold_progress(), 0.0);

    // Full 500ms hold unlocks cleanly and restores OSD.
    st.clock_ms = 7_000;
    st.on_touch(0, ux, uy, 7_000, &db);
    st.clock_ms = 7_500;
    st.player_tick(7_500);
    assert!(!st.player.as_ref().unwrap().locked, "holding 0.5s unlocks Bed Lock");
    assert!(st.player.as_ref().unwrap().osd_visible);
    st.on_touch(2, ux, uy, 7_520, &db);
}

#[test]
fn one_hand_upper_mid_vertical_pod_aligns_flush_and_clears_subtitles_on_compact_and_tall_phones() {
    use crate::model::PlayerOneHand;
    use crate::ui::OneHandFocus;
    let (_db, mut st) = playing_state();
    st.settings.player_one_hand = PlayerOneHand::Left;
    st.player.as_mut().unwrap().intro_ms = Some((0, 90_000));

    // Tall modern phone (iPhone 18 Pro Max landscape: 2868x1320 @ 3x -> 956x440 dp).
    st.width = 2868.0;
    st.height = 1320.0;
    st.density = 3.0;
    st.left_ins = 62.0 * 3.0;
    st.right_ins = 62.0 * 3.0;
    st.bot_ins = 21.0 * 3.0;
    let tall = st.player_one_hand_rects().unwrap();
    let bot_gap_dp = (st.height - (tall.util_pill.y + tall.util_pill.h)) / st.density;
    assert!(bot_gap_dp >= 90.0, "tall phone leaves >=90dp clear for bottom subtitles: {bot_gap_dp}dp");
    let top_gap_dp = (tall.vol_card.y - (tall.back.y + tall.back.h)) / st.density;
    assert!((top_gap_dp - 10.0).abs() < 1.0, "vertical trio sits directly below top bar: {top_gap_dp}dp");
    // All 3 rows align flush left & right.
    assert!((tall.vol_card.x - tall.play_capsule.x).abs() < 1.0);
    assert!((tall.play_capsule.x - tall.util_pill.x).abs() < 1.0);
    assert!(((tall.seek_card.x + tall.seek_card.w) - (tall.play_capsule.x + tall.play_capsule.w)).abs() < 1.5);
    assert!(((tall.play_capsule.x + tall.play_capsule.w) - (tall.util_pill.x + tall.util_pill.w)).abs() < 1.5);
    // Focus card expands well past rest card height and stays clear of subtitles & palm strip.
    let fc = tall.focus_card(OneHandFocus::Timeline, st.density);
    assert!(fc.h > tall.seek_card.h * 2.0, "focus card >2x taller than rest card");
    assert!(fc.x >= tall.palm_strip.x + tall.palm_strip.w - 0.5);
    let callout = tall.focus_callout(OneHandFocus::Timeline, st.density, st.width);
    assert!(callout.x > fc.x + fc.w && callout.x + callout.w < st.width);

    // Compact 360dp phone (SH_04H landscape: 1920x1080 @ 3x -> 640x360 dp).
    st.width = 1920.0;
    st.height = 1080.0;
    st.left_ins = 0.0;
    st.right_ins = 0.0;
    st.bot_ins = 0.0;
    let compact = st.player_one_hand_rects().unwrap();
    let compact_bot_dp = (st.height - (compact.util_pill.y + compact.util_pill.h)) / st.density;
    assert!(compact_bot_dp >= 50.0, "compact phone keeps >=50dp bottom subtitle clearance: {compact_bot_dp}dp");
    assert!(compact.vol_card.h >= 120.0 * st.density, "compact vertical bars stay tall & grabbable");
}

#[test]
fn player_quality_lazy_hoster_fallback_stale_token_eof_replay_and_speed_persist() {
    // 1. Explicit player_quality wins over an unrelated preferred flag.
    let v = |t: &str, pref: bool| VideoOption { title: t.into(), preferred: pref, ..Default::default() };
    let servers = vec![
        Server { name: "A".into(), videos: vec![v("1080p", false), v("720p", true)], ..Default::default() },
    ];
    assert_eq!(pick_video(&servers, "1080p"), Some((0, 0)), "explicit quality setting beats arbitrary preferred");
    assert_eq!(pick_video(&servers, ""), Some((0, 1)), "empty quality setting honors preferred");

    // 2. Lazy hoster auto-fallback across resolve error, empty URL, and playback error.
    let (db, mut st, m) = anime_state();
    open_episode(&mut st, &db, &m, 1);
    st.cmds.clear();
    let lazy_servers = r#"[
      {"name":"HD-1","lazy":true,"token":"9|0","videos":[]},
      {"name":"HD-2","lazy":true,"token":"9|1","videos":[]},
      {"name":"HD-3","lazy":true,"token":"9|2","videos":[]}
    ]"#;
    st.on_videos_loaded(lazy_servers, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadHoster { token } if token == "9|0")));
    st.cmds.clear();
    st.on_hoster_loaded("9|0", r#"[{"token":"9|0|0","title":"1080p","url":"","headers":{}}]"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|0|0")));

    // Stale resolve response for a different token is ignored.
    st.cmds.clear();
    st.on_video_resolved_for("9|9|9", r#"{"token":"9|9|9","url":"https://stale/v.m3u8"}"#, "");
    assert!(st.cmds.is_empty(), "stale token must be dropped for all sources");

    // Empty URL from HD-1 auto-falls back to HD-2.
    st.on_video_resolved_for("9|0|0", r#"{"token":"9|0|0","url":""}"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadHoster { token } if token == "9|1")), "empty URL falls back to next lazy hoster");

    // HD-2 fails to resolve -> auto-falls back to HD-3.
    st.cmds.clear();
    st.on_hoster_loaded("9|1", r#"[{"token":"9|1|0","title":"1080p","url":"","headers":{}}]"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { token } if token == "9|1|0")));
    st.cmds.clear();
    st.on_video_resolved_for("9|1|0", "", "hoster dead");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LoadHoster { token } if token == "9|2")), "resolve error falls back to HD-3");

    // HD-3 resolves and plays cleanly.
    st.cmds.clear();
    st.on_hoster_loaded("9|2", r#"[{"token":"9|2|0","title":"1080p","url":"","headers":{}}]"#, "");
    st.cmds.clear();
    st.on_video_resolved_for("9|2|0", r#"{"token":"9|2|0","title":"1080p","url":"https://v/hd3.m3u8"}"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { url, .. } if url == "https://v/hd3.m3u8")));

    // 3. Playback speed carries across episode switch.
    st.player.as_mut().unwrap().speed = 1.5;
    st.cmds.clear();
    st.player_next_episode(&db);
    assert!((st.player.as_ref().unwrap().speed - 1.5).abs() < 0.01, "speed persists on next episode");
    st.on_videos_loaded(SERVERS, "");
    st.cmds.clear();
    st.on_video_resolved_for("9|0|0", r#"{"token":"9|0|0","url":"https://v/ep2.m3u8"}"#, "");
    assert!(
        st.cmds.iter().any(|c| matches!(c, AppCmd::SetPlayerSpeed { speed } if (*speed - 1.5).abs() < 0.01)),
        "persisted speed is re-applied when next episode starts"
    );

    // 4. Last episode EOF replay: pressing play/Space seeks to 0 and resumes.
    st.on_playback_state(true, false, 120_000, 120_000, 1920, 1080, &db);
    st.on_playback_completed(&db);
    assert!(!st.player.as_ref().unwrap().playing);
    st.cmds.clear();
    assert!(st.player_key(crate::ui::ReaderKey::Space, 50_000));
    assert!(st.player.as_ref().unwrap().playing);
    assert_eq!(st.player.as_ref().unwrap().position_ms, 0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms: 0 })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ResumePlayer)));
}

#[test]
fn status_bar_pull_and_mid_playback_local_decode_error_do_not_switch_video() {
    let (db, mut st, mut m) = anime_state();
    m.is_private = true;
    st.top_ins = 59.0; // iPhone Dynamic Island / status bar inset
    open_episode(&mut st, &db, &m, 1);
    st.on_videos_loaded(SERVERS, "");
    st.cmds.clear();
    st.on_video_resolved(r#"{"token":"9|0|0","url":"https://v/ep1.m3u8"}"#, "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { url, .. } if url == "https://v/ep1.m3u8")));
    st.on_playback_state(true, false, 30_000, 120_000, 1920, 1080, &db);
    st.cmds.clear();

    // 1. Touch starting strictly inside the OS status bar (pulling Notification/Control Center)
    // must be ignored cleanly without toggling OSD, closing player, or switching episodes.
    st.player.as_mut().unwrap().osd_visible = false;
    st.on_touch(0, 200.0, 20.0, 10_000, &db);
    st.on_touch(2, 200.0, 22.0, 10_050, &db);
    assert!(!st.player.as_ref().unwrap().osd_visible, "status-bar touch must not fire player_tap");
    assert!(st.cmds.is_empty(), "status-bar touch must emit no player commands");

    // 2. A mid-playback local VideoToolbox/HW decode error after playback already succeeded must
    // NOT silently jump to another server/video; it surfaces the error on the same episode.
    st.on_playback_error("video decode: Generic error in an external library");
    assert!(
        !st.cmds.iter().any(|c| matches!(c, AppCmd::ResolveVideo { .. } | AppCmd::LoadHoster { .. } | AppCmd::FetchVideos { .. })),
        "mid-playback local decode error must not switch to a different server/video: {:?}",
        st.cmds
    );
    assert!(st.player.as_ref().unwrap().error.is_some());
}
