//! The anime player: choosing a server and quality and starting playback.

use super::*;
use crate::player::{Server, VideoOption, pick_video};

const SERVERS: &str = r#"[
 {"name":"SEV (Sub)","lazy":false,"token":"9|0","videos":[
   {"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","preferred":false,"headers":{"Referer":"https://kwik.cx/e/a","Origin":"https://kwik.cx"},"subtitles":[],"audio":[]},
   {"token":"9|0|1","title":"720p BD (HLS)","url":"https://v/720.m3u8","preferred":false,"headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}],"audio":[]}]},
 {"name":"SEV (English)","lazy":true,"token":"9|1","videos":[]}
]"#;

fn anime_state() -> (MangaDb, AppState, MangaItem) {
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

fn open_episode(st: &mut AppState, db: &MangaDb, m: &MangaItem, idx: usize) {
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
    st.on_playback_state(true, false, 12_000, 1_440_000, 1920, 1080, &db);
    let p = st.player.as_ref().unwrap();
    assert!(p.playing && !p.buffering);
    assert_eq!((p.position_ms, p.duration_ms, p.video_w, p.video_h), (12_000, 1_440_000, 1920, 1080));
    st.on_playback_error("Playback error (1/-1004)");
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.error.as_deref(), Some("Playback error (1/-1004)"));
    assert!(!p.playing && !p.buffering);
}
