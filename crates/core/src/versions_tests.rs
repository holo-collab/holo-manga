//! The version list before play (Torrentio add-on): pressing play on an add-on episode shows the
//! versions and starts nothing until one is picked; every other source still starts by itself.
//! Also the loading line and the message after thirty quiet seconds.

use super::*;
use crate::addons::{TORRENTIO_ANIME, is_torrentio_source};
use super::glass_parts as gp;
use crate::player::{TorrentStats, parse_videos};

const H1: &str = "091b1b30d24c4d41759da1b0e24ddfffc89925c4";
const H2: &str = "a779fa75a779fa75a779fa75a779fa75a779fa75";
const H3: &str = "88594aaa88594aaa88594aaa88594aaa88594aaa";

fn tio_json() -> String {
    format!(
        r#"[{{"name":"Torrentio","lazy":false,"token":"tio|series/kitsu:46474:1","videos":[
 {{"token":"tio|{H1}|15","title":"1080p · 1.4 GB · 152 sharers","detail":"[Feibanyama] Frieren 01 [WebRip 1080p].mkv","url":"","resolution":1080,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1400000000,"sharers":152}},
 {{"token":"tio|{H2}|-1","title":"720p · 700 MB · 31 sharers","detail":"Frieren.S01E01.720p.mkv","url":"","resolution":720,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":700000000,"sharers":31}},
 {{"token":"tio|{H3}|2","title":"480p · 1 sharer","detail":"frieren 01 480p.mkv","url":"","resolution":480,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":0,"sharers":1}}]}}]"#
    )
}

fn resolved(token: &str) -> String {
    format!(r#"{{"token":"{token}","title":"[Feibanyama] Frieren 01.mkv","detail":"","url":"http://127.0.0.1:43121/secret/stream/{H1}/15/x.mkv","resolution":0,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1400000000,"sharers":3}}"#)
}

fn state(source: i64, ready: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.torrentio_ready = ready;
    let m = db.upsert_manga(&MangaItem { source_id: source, url: "kitsu:46474".into(), title: "Sousou no Frieren".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "series/kitsu:46474:2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "series/kitsu:46474:1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        1,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_player_now(m, chs, 1);
    st.cmds.clear();
    (db, st)
}

fn tio() -> (MangaDb, AppState) {
    state(TORRENTIO_ANIME, true)
}

fn resolves(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| if let AppCmd::ResolveVideo { token } = c { Some(token.clone()) } else { None }).collect()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1_000, db);
    st.on_touch(2, x, y, 1_050, db);
}

#[test]
fn an_addon_episode_shows_the_list_and_plays_nothing_until_a_pick() {
    let (_db, mut st) = tio();
    assert!(is_torrentio_source(st.player.as_ref().unwrap().manga.source_id));
    st.on_videos_loaded(&tio_json(), "");
    assert!(resolves(&st).is_empty(), "nothing is resolved before a pick");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));
    let p = st.player.as_ref().unwrap();
    assert!(!p.loading && !p.started && p.current.is_none());
    assert!(st.jump_open, "the list is open");
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Versions));
    let rows = st.version_rows();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].title, "1080p · 1.4 GB · 152 sharers");
    assert_eq!(rows[0].detail, "[Feibanyama] Frieren 01 [WebRip 1080p].mkv");
    assert!(rows.iter().all(|r| !r.current));
    let l = st.jump_rows().unwrap();
    assert_eq!((l.title, l.count.as_str()), ("Versions", "3 versions"));
}

#[test]
fn other_sources_still_start_by_themselves() {
    // A plain source.
    let (_db, mut st) = state(9, false);
    st.on_videos_loaded(&format!(r#"[{{"name":"S","lazy":false,"token":"9|0","videos":[{{"token":"9|0|0","title":"1080p","url":"","preferred":false}}]}}]"#), "");
    assert_eq!(resolves(&st), vec!["9|0|0".to_string()]);
    assert!(!st.jump_open && st.version_rows().is_empty());
    // A reserved id while the add-on is not there: the same, nothing of the list.
    let (_db, mut st) = state(TORRENTIO_ANIME, false);
    st.on_videos_loaded(&tio_json(), "");
    assert_eq!(resolves(&st).len(), 1);
    assert!(!st.jump_open && st.version_rows().is_empty());
    assert!(st.modal_shape().is_none());
}

#[test]
fn a_pick_resolves_that_token() {
    let (db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    let r = st.jump_row_rect(1).unwrap();
    tap(&mut st, &db, r);
    assert_eq!(resolves(&st), vec![format!("tio|{H2}|-1")]);
    assert!(!st.jump_open, "the list closes");
    let p = st.player.as_ref().unwrap();
    assert!(p.loading && p.current == Some((0, 1)));
    // The same through the call the list makes.
    let (_db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(2);
    assert_eq!(resolves(&st), vec![format!("tio|{H3}|2")]);
    // Out of range: nothing.
    st.cmds.clear();
    st.pick_version(9);
    assert!(st.cmds.is_empty());
}

#[test]
fn the_picked_row_keeps_its_own_words_after_the_address_comes_back() {
    let (_db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(0);
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    let rows = st.version_rows();
    assert_eq!(rows[0].title, "1080p · 1.4 GB · 152 sharers", "not the file's name");
    assert_eq!(rows[0].detail, "[Feibanyama] Frieren 01 [WebRip 1080p].mkv");
    assert!(rows[0].current && !rows[1].current);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { url, .. } if url.starts_with("http://127.0.0.1:43121/"))));
}

#[test]
fn an_answer_for_a_version_no_longer_wanted_is_dropped() {
    let (_db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(0);
    st.pick_version(1);
    st.cmds.clear();
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })), "the first pick was left behind");
    assert!(st.player.as_ref().unwrap().loading, "still waiting for the second");
    st.on_video_resolved(&resolved(&format!("tio|{H2}|-1")), "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));
}

#[test]
fn the_quality_button_opens_the_list_again_while_playing() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = tio();
        st.settings.look = look;
        st.on_videos_loaded(&tio_json(), "");
        st.pick_version(1);
        st.on_video_resolved(&resolved(&format!("tio|{H2}|-1")), "");
        st.on_playback_state(true, false, 5_000, 1_400_000, 1920, 1080, &db);
        {
            let p = st.player.as_mut().unwrap();
            p.osd_visible = true;
            p.osd_until = u64::MAX;
            p.drawer_open = true;
            p.panel = crate::player::PlayerPanel::Menu;
        }
        let at = st.player_panel_items().iter().position(|(l, _, _)| l == "Quality").expect("the settings list has Quality");
        let row = st.player_drawer_row_rect(at);
        st.cmds.clear();
        tap(&mut st, &db, row);
        assert!(st.jump_open, "{look:?}: the list opens");
        assert!(!st.player.as_ref().unwrap().drawer_open, "{look:?}: in place of the settings list");
        assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Versions));
        let rows = st.version_rows();
        assert!(rows[1].current && !rows[0].current, "{look:?}: the playing one is marked");
        assert!(resolves(&st).is_empty(), "opening it changes nothing");
        // Picking the playing one only closes; picking another resolves it at the same place.
        let (_, panel) = st.modal_shape().unwrap();
        assert!(panel.w > 0.0);
        st.jump_pick(1, 2_000, &db);
        assert!(!st.jump_open && resolves(&st).is_empty());
    }
}

#[test]
fn a_plain_source_keeps_its_quality_list() {
    let (db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    {
        let p = st.player.as_mut().unwrap();
        p.osd_visible = true;
        p.osd_until = u64::MAX;
        p.drawer_open = true;
        p.panel = crate::player::PlayerPanel::Menu;
    }
    let at = st.player_panel_items().iter().position(|(l, _, _)| l == "Quality").unwrap();
    let row = st.player_drawer_row_rect(at);
    tap(&mut st, &db, row);
    assert!(!st.jump_open);
    assert_eq!(st.player.as_ref().unwrap().panel, crate::player::PlayerPanel::Quality);
}

#[test]
fn addon_links_are_never_saved_for_reuse() {
    let (_db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(0);
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    assert!(st.video_links.is_empty(), "the stream address is only good for this run of the add-on");
    // The control: a plain source does save its link.
    let (_db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","preferred":false,"headers":{}}"#, "");
    assert_eq!(st.video_links.len(), 1);
}

#[test]
fn a_version_row_reads_old_answers_with_defaults() {
    let v = parse_videos(r#"[{"token":"a|0|0","title":"720p"}]"#);
    assert_eq!((v[0].detail.as_str(), v[0].bytes, v[0].sharers), ("", 0, 0));
    let v = parse_videos(&format!(r#"[{{"token":"t","title":"x","detail":"d","bytes":5,"sharers":2}}]"#));
    assert_eq!((v[0].detail.as_str(), v[0].bytes, v[0].sharers), ("d", 5, 2));
}

// ---- Loading line and the thirty-second message ----

fn stats(down_bps: u64, sharers: u32, have_bytes: u64, waited_ms: u64) -> TorrentStats {
    TorrentStats { down_bps, sharers, have_bytes, waited_ms, ..Default::default() }
}

fn loading() -> (MangaDb, AppState) {
    let (db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(0);
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_loading_line_shows_speed_and_sharers() {
    let (_db, mut st) = loading();
    st.on_torrent_stats(stats(2_400_000, 37, 5_000_000, 4_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("2.4 MB/s · 37 sharers"));
    st.on_torrent_stats(stats(310_000, 1, 100_000, 5_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("310 KB/s · 1 sharer"));
    st.on_torrent_stats(stats(0, 0, 0, 2_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Looking for sharers"));
    st.on_torrent_stats(TorrentStats { blocked: true, ..stats(0, 0, 0, 2_000) });
    assert_eq!(st.player_torrent_line().as_deref(), Some("Paused on mobile data"));
}

#[test]
fn nothing_after_thirty_seconds_offers_the_list() {
    let (db, mut st) = loading();
    st.on_torrent_stats(stats(0, 2, 0, 29_999));
    assert!(!st.player_torrent_message());
    st.on_torrent_stats(stats(0, 2, 0, 30_000));
    assert!(st.player_torrent_message());
    let b = st.player_torrent_button();
    assert!(b.w > 0.0 && st.player_torrent_card().contains(b.x + 1.0, b.y + 1.0));
    st.cmds.clear();
    {
        let p = st.player.as_mut().unwrap();
        p.osd_visible = true;
        p.osd_until = u64::MAX;
    }
    tap(&mut st, &db, b);
    assert!(st.jump_open, "the list opens");
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Versions));
    assert!(st.version_rows()[0].current, "the one that is waiting is marked");
    // Another pick starts over.
    st.pick_version(1);
    assert!(!st.player_torrent_message() && st.player_torrent_line().is_none());
}

#[test]
fn bytes_arriving_keeps_the_message_away() {
    let (_db, mut st) = loading();
    st.on_torrent_stats(stats(1_000, 3, 1, 60_000));
    assert!(!st.player_torrent_message());
    // Paused on mobile data is its own line, not "nothing arrived".
    st.on_torrent_stats(TorrentStats { blocked: true, ..stats(0, 0, 0, 90_000) });
    assert!(!st.player_torrent_message());
}

#[test]
fn closing_the_player_tells_the_addon() {
    let (db, mut st) = loading();
    st.cmds.clear();
    st.close_player(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CloseTorrent)));
    // A plain source says nothing of the kind.
    let (db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.cmds.clear();
    st.close_player(&db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::CloseTorrent)));
}

#[test]
fn the_line_redraws_only_when_stats_change() {
    let (_db, mut st) = loading();
    st.needs_redraw = false;
    st.on_torrent_stats(stats(2_400_000, 37, 5_000_000, 4_000));
    assert!(st.needs_redraw, "a new line");
    st.needs_redraw = false;
    // Other numbers, the same words.
    st.on_torrent_stats(stats(2_410_000, 37, 7_000_000, 5_000));
    assert!(!st.needs_redraw, "the same line is not drawn again");
    st.on_torrent_stats(stats(2_900_000, 37, 9_000_000, 6_000));
    assert!(st.needs_redraw, "the speed changed");
    // The message appearing is a change too.
    st.needs_redraw = false;
    st.on_torrent_stats(stats(0, 37, 0, 30_000));
    assert!(st.needs_redraw);
    st.needs_redraw = false;
    st.on_torrent_stats(stats(0, 37, 0, 31_000));
    assert!(!st.needs_redraw);
}

#[test]
fn the_core_asks_for_the_numbers_once_a_second_while_loading_and_stops_when_smooth() {
    let (db, mut st) = loading();
    let polls = |st: &AppState| st.cmds.iter().filter(|c| matches!(c, AppCmd::PollTorrentStats { hash } if hash == H1)).count();
    assert!(st.player_wants_tick());
    st.player_tick(10_000);
    assert_eq!(polls(&st), 1);
    st.player_tick(10_400);
    assert_eq!(polls(&st), 1, "not before a second has passed");
    st.player_tick(11_000);
    assert_eq!(polls(&st), 2);
    // Playing smoothly: no more asking.
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    st.on_playback_state(true, false, 1_000, 1_400_000, 1920, 1080, &db);
    st.cmds.clear();
    st.player_tick(20_000);
    assert_eq!(polls(&st), 0);
    // Buffering again: it asks again.
    st.on_playback_state(false, true, 1_000, 1_400_000, 1920, 1080, &db);
    st.player_tick(21_000);
    assert_eq!(polls(&st), 1);
    // A plain source never asks.
    let (_db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.cmds.clear();
    st.player_tick(30_000);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PollTorrentStats { .. })));
}

#[test]
fn stats_for_another_player_or_none_are_ignored() {
    let (_db, mut st) = state(9, false);
    st.needs_redraw = false;
    st.on_torrent_stats(stats(1, 1, 1, 1));
    assert!(!st.needs_redraw && st.player_torrent_line().is_none() && !st.player_torrent_message());
    st.player = None;
    st.on_torrent_stats(stats(1, 1, 1, 1));
}

#[test]
fn without_the_addon_the_player_shows_no_trace_of_versions() {
    let (_db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.player.as_mut().unwrap().drawer_open = true;
    st.player.as_mut().unwrap().panel = crate::player::PlayerPanel::Menu;
    for (label, _, _) in st.player_panel_items() {
        let l = label.to_lowercase();
        assert!(!l.contains("version") && !l.contains("sharer") && !l.contains("torrent"), "{label}");
    }
    assert!(st.version_rows().is_empty() && st.player_torrent_line().is_none());
}

#[test]
fn the_list_opens_on_a_whole_row_with_the_playing_version_in_view() {
    for (w, h, d) in [(780.0, 1688.0, 2.0), (1688.0, 780.0, 2.0)] {
        let (_db, mut st) = tio();
        st.width = w;
        st.height = h;
        let json = tio_json().replace(
            "]}]",
            &(0..9).map(|i| format!(r#",{{"token":"tio|{:040x}|{i}","title":"480p · {i} sharers","detail":"x{i}.mkv"}}"#, i + 7)).collect::<String>() ,
        ) + "";
        let json = format!("{}]}}]", json.trim_end_matches("]}]").to_string());
        st.on_videos_loaded(&json, "");
        st.pick_version(11);
        st.on_video_resolved(&resolved(&st.player.as_ref().unwrap().current_video().unwrap().token.clone()), "");
        st.open_versions_list();
        let l = st.jump_layout().unwrap();
        let rows = st.version_rows().len();
        assert_eq!(rows, 12);
        let at_end = (st.jump_scroll - st.jump_max_scroll()).abs() < 0.5;
        assert!(at_end || (st.jump_scroll / l.row_h).fract().abs() < 1e-3, "a whole row at the top: scroll {} of row {}", st.jump_scroll, l.row_h);
        let r = st.jump_row_rect(11).unwrap();
        assert!(r.y >= l.list.y - 0.5 && r.y + r.h <= l.list.y + l.list.h + 0.5, "the playing one is whole in view");
    }
}

fn film() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.torrentio_ready = true;
    let m = db.upsert_manga(&MangaItem { source_id: crate::addons::TORRENTIO_FILMS, url: "tt1254207".into(), title: "Big Buck Bunny".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "movie/tt1254207".into(), name: "Big Buck Bunny".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    assert_eq!(chs.len(), 1, "a film is a title with one episode");
    st.open_player_now(m, chs, 0);
    (db, st)
}

#[test]
fn a_film_opens_with_one_episode_and_the_version_list() {
    let (_db, mut st) = film();
    // Play asked the add-on for the film's versions (by its source and its one episode).
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { source_id, episode_url } if *source_id == crate::addons::TORRENTIO_FILMS && episode_url == "movie/tt1254207")), "{:?}", st.cmds);
    st.cmds.clear();
    st.on_videos_loaded(&tio_json(), "");
    assert!(resolves(&st).is_empty(), "nothing starts before a pick");
    assert!(st.jump_open && st.versions_open());
    assert_eq!(st.version_rows().len(), 3);
    st.pick_version(0);
    assert_eq!(resolves(&st), vec![format!("tio|{H1}|15")]);
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));
    // The film's address is never kept for later, like every add-on address.
    assert!(!st.player.as_ref().unwrap().episodes.is_empty());
}

// ---- Fix round: dismissing, stale answers, the card's place ----

fn list_dismissals() -> Vec<(&'static str, Box<dyn Fn(&mut AppState, &MangaDb)>)> {
    vec![
        ("a tap outside the panel", Box::new(|st, db| {
            st.on_touch(0, 2.0, 2.0, 5_000, db);
            st.on_touch(2, 2.0, 2.0, 5_050, db);
        })),
        ("the round X of the sheet", Box::new(|st, db| {
            let l = st.jump_layout().unwrap();
            let b = l.bar.expect("a sheet on the upright phone").close;
            tap(st, db, b);
        })),
        ("Back", Box::new(|st, db| st.handle_back(db))),
    ]
}

#[test]
fn dismissing_the_list_before_any_pick_leaves_the_player_like_back() {
    for (how, dismiss) in list_dismissals() {
        let (db, mut st) = tio();
        let back = st.player.as_ref().unwrap().return_to.clone();
        st.on_videos_loaded(&tio_json(), "");
        assert!(st.jump_open);
        st.cmds.clear();
        dismiss(&mut st, &db);
        assert!(st.player.is_none(), "{how}: the player is left");
        assert_eq!(st.screen, back, "{how}: back to where the person came from");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::StopPlayer)), "{how}");
        assert!(!st.jump_open && st.modal_shape().is_none(), "{how}");
    }
}

#[test]
fn dismissing_the_list_with_a_video_playing_or_chosen_only_closes_it() {
    for (how, dismiss) in list_dismissals() {
        // Playing.
        let (db, mut st) = tio();
        st.on_videos_loaded(&tio_json(), "");
        st.pick_version(0);
        st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
        st.on_playback_state(true, false, 5_000, 1_400_000, 1920, 1080, &db);
        st.open_versions_list();
        dismiss(&mut st, &db);
        assert!(st.player.is_some() && st.screen == Screen::Player && !st.jump_open, "{how}: playing");
        // A pick is loading and the list was opened again.
        let (db, mut st) = tio();
        st.on_videos_loaded(&tio_json(), "");
        st.pick_version(1);
        st.open_versions_list();
        dismiss(&mut st, &db);
        assert!(st.player.is_some() && st.screen == Screen::Player && !st.jump_open, "{how}: loading");
    }
}

#[test]
fn an_abandoned_picks_error_or_answer_is_dropped() {
    let (_db, mut st) = tio();
    st.on_videos_loaded(&tio_json(), "");
    st.pick_version(0);
    st.pick_version(1);
    st.cmds.clear();
    // A's error arrives after B was picked.
    st.on_video_resolved_for(&format!("tio|{H1}|15"), "", "Nobody is sharing this version right now. Pick another one.");
    let p = st.player.as_ref().unwrap();
    assert!(p.error.is_none(), "nothing shown for the abandoned pick");
    assert!(p.loading && p.current == Some((0, 1)), "B goes on");
    // A's late success is dropped too.
    st.on_video_resolved_for(&format!("tio|{H1}|15"), &resolved(&format!("tio|{H1}|15")), "");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));
    // B's own error is shown, B's own answer plays.
    st.on_video_resolved_for(&format!("tio|{H2}|-1"), "", "Not enough free space: this version needs 700 MB");
    assert_eq!(st.player.as_ref().unwrap().error.as_deref(), Some("Not enough free space: this version needs 700 MB"));
    st.pick_version(1);
    st.on_video_resolved_for(&format!("tio|{H2}|-1"), &resolved(&format!("tio|{H2}|-1")), "");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayVideo { .. })));
}

const SCREENS: [(&str, f32, f32, f32, bool); 4] = [("phone", 780.0, 1688.0, 2.0, false), ("landscape", 1688.0, 780.0, 2.0, false), ("unfolded", 1080.0, 1296.0, 1.5625, false), ("desktop", 1280.0, 733.0, 1.0, true)];

fn quiet_on(size: (&str, f32, f32, f32, bool)) -> AppState {
    let (_db, mut st) = loading();
    st.width = size.1;
    st.height = size.2;
    st.density = size.3;
    st.desktop = size.4;
    st.top_ins = if size.4 { 0.0 } else { 24.0 * size.3 };
    st.bot_ins = if size.4 { 0.0 } else { 16.0 * size.3 };
    st.on_torrent_stats(stats(0, 2, 0, 31_000));
    st
}

#[test]
fn the_card_has_a_fixed_place_between_the_bars_and_clear_of_the_skip_buttons() {
    for size in SCREENS {
        let st = quiet_on(size);
        let d = size.3;
        let gap = gp::HEADER_GAP_DP * d;
        assert!(st.player_torrent_message(), "{}", size.0);
        let (card, top, bottom) = (st.player_torrent_card(), st.player_top_bar(), st.player_bottom_bar());
        let skip = [st.player_skip_rect(-1), st.player_skip_rect(1)];
        assert!(card.y >= top.y + top.h + gap - 0.5, "{}: {:.1} dp under the top bar", size.0, (card.y - top.y - top.h) / d);
        assert!(bottom.y >= card.y + card.h + gap - 0.5, "{}: {:.1} dp over the bottom bar", size.0, (bottom.y - card.y - card.h) / d);
        let overlaps_skip_row = |r: Rect| skip.iter().any(|s| r.x < s.x + s.w + gap && r.x + r.w > s.x - gap && r.y < s.y + s.h + gap && r.y + r.h > s.y - gap);
        if st.player_torrent_replaces() {
            assert_eq!(size.0, "landscape", "only the low screen replaces the spinner");
            // Centred in the free area between the bars; the skip buttons are not there.
            let (a, b) = (top.y + top.h + gap, bottom.y - gap);
            assert!((card.y + card.h * 0.5 - (a + b) * 0.5).abs() <= 1.0, "{}: centred in the free area", size.0);
            assert!(st.player_skip_hidden());
        } else {
            assert!(!overlaps_skip_row(card), "{}: closer than 12 dp to a skip button", size.0);
            let sk = skip[0].y + skip[0].h;
            let (a, b) = (sk + gap, bottom.y - gap);
            assert!((card.y + card.h * 0.5 - (a + b) * 0.5).abs() <= 1.0, "{}: centred in the free area under the skip buttons", size.0);
            assert!(!st.player_skip_hidden());
        }
        assert!(card.x >= 0.0 && card.x + card.w <= st.width);
        // The button keeps the shared inset from the card's sides and foot.
        let btn = st.player_torrent_button();
        let g = gp::CORNER_G_DP * d;
        assert!((btn.x - card.x - g).abs() < 0.5 && (card.x + card.w - btn.x - btn.w - g).abs() < 0.5 && (card.y + card.h - btn.y - btn.h - g).abs() < 0.5);
    }
}

#[test]
fn the_loading_line_has_one_fixed_gap_under_the_skip_row_and_clear_of_the_bottom_bar() {
    for size in SCREENS {
        let mut st = quiet_on(size);
        st.on_torrent_stats(stats(2_400_000, 37, 1, 4_000));
        assert!(!st.player_torrent_message());
        let (d, l, skip, bar) = (size.3, st.player_torrent_line_rect(), st.player_skip_rect(1), st.player_bottom_bar());
        assert!(((l.y - skip.y - skip.h) / d - gp::HEADER_GAP_DP).abs() < 0.1, "{}: gap {:.1} dp", size.0, (l.y - skip.y - skip.h) / d);
        assert!(bar.y - (l.y + l.h) >= gp::HEADER_GAP_DP * d - 0.5, "{}: clear of the bottom bar", size.0);
        assert!(!st.player_skip_hidden() && !st.player_torrent_replaces());
    }
}

// ---- a video that dries up in the middle of playing ----

/// A version that played: the video is going, then it stalls (buffering).
fn playing_then_stalled() -> (MangaDb, AppState) {
    let (db, mut st) = loading();
    st.on_video_resolved(&resolved(&format!("tio|{H1}|15")), "");
    st.on_playback_state(true, false, 60_000, 1_400_000, 1920, 1080, &db);
    st.on_playback_state(true, true, 60_000, 1_400_000, 1920, 1080, &db);
    (db, st)
}

fn dry(since_last_byte_ms: u64) -> TorrentStats {
    TorrentStats { down_bps: 0, sharers: 2, have_bytes: 90_000_000, waited_ms: 200_000, since_last_byte_ms, ..Default::default() }
}

#[test]
fn a_video_that_dries_up_in_the_middle_offers_another_version() {
    let (db, mut st) = playing_then_stalled();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PollTorrentStats { .. })) || st.player.as_ref().unwrap().buffering);
    st.on_torrent_stats(dry(29_999));
    assert!(!st.player_torrent_message(), "29 seconds is not yet");
    st.on_torrent_stats(dry(30_000));
    assert!(st.player_torrent_message(), "buffering with no byte for 30 seconds shows the card");
    let b = st.player_torrent_button();
    assert!(b.w > 0.0);
    st.player.as_mut().unwrap().osd_visible = true;
    st.player.as_mut().unwrap().osd_until = u64::MAX;
    st.cmds.clear();
    tap(&mut st, &db, b);
    assert!(st.jump_open, "Pick another version opens the list");
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Versions));
    // The new pick carries on from where the video was.
    st.pick_version(1);
    assert_eq!(st.player.as_ref().unwrap().resume_ms, 60_000);
}

#[test]
fn the_middle_card_goes_as_soon_as_bytes_arrive() {
    let (_db, mut st) = playing_then_stalled();
    st.on_torrent_stats(dry(45_000));
    assert!(st.player_torrent_message());
    st.needs_redraw = false;
    st.on_torrent_stats(TorrentStats { down_bps: 800_000, have_bytes: 91_000_000, since_last_byte_ms: 300, ..dry(0) });
    assert!(!st.player_torrent_message());
    assert!(st.needs_redraw, "the card is taken off the screen");
}

#[test]
fn a_dry_spell_that_ended_does_not_come_back_with_the_next_stall() {
    let (db, mut st) = playing_then_stalled();
    st.on_torrent_stats(dry(45_000));
    assert!(st.player_torrent_message());
    // Playing again, then a short stall: the old numbers are not shown while the new ones wait.
    st.on_playback_state(true, false, 61_000, 1_400_000, 1920, 1080, &db);
    st.on_playback_state(true, true, 70_000, 1_400_000, 1920, 1080, &db);
    assert!(!st.player_torrent_message(), "stale numbers are dropped");
    assert!(st.player_torrent_line().is_none());
}

#[test]
fn a_paused_video_never_shows_the_card() {
    let (db, mut st) = playing_then_stalled();
    st.on_playback_state(false, false, 60_000, 1_400_000, 1920, 1080, &db);
    st.on_torrent_stats(dry(120_000));
    assert!(!st.player_torrent_message(), "not buffering: nothing is waited for");
}

#[test]
fn a_mid_play_dry_spell_on_mobile_data_is_not_called_nothing_arrived() {
    let (_db, mut st) = playing_then_stalled();
    st.on_torrent_stats(TorrentStats { blocked: true, ..dry(60_000) });
    assert!(!st.player_torrent_message());
}

// ---- Joined fixes: what the player says when it cannot show a picture, "looking" only while there
// is nothing to read, the add-on's own error, and the numbers passed on whole ----

const CANT_SHOW: &str = "This computer's video player can't show this video's format.";

fn played() -> (MangaDb, AppState) {
    let (db, mut st) = loading();
    st.on_video_resolved_for(&format!("tio|{H1}|15"), &resolved(&format!("tio|{H1}|15")), "");
    st.cmds.clear();
    (db, st)
}

#[test]
fn a_video_the_player_cannot_show_says_so_and_an_addon_pick_offers_another_version() {
    let (db, mut st) = played();
    st.on_playback_error(CANT_SHOW);
    assert_eq!(st.player_error_words(), (CANT_SHOW.to_string(), "Pick another version".to_string()));
    // A tap on the card opens the version list and takes the message away; nothing is asked again.
    let card = st.player_error_rect();
    tap(&mut st, &db, card);
    assert!(st.player.as_ref().unwrap().error.is_none());
    assert!(st.jump_open && st.versions_open());
    assert!(resolves(&st).is_empty() && !st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })), "{:?}", st.cmds);
    // Another pick starts again.
    st.pick_version(1);
    assert_eq!(resolves(&st), vec![format!("tio|{H2}|-1")]);
}

#[test]
fn another_source_keeps_the_usual_way_back_from_the_same_message() {
    let (_db, mut st) = state(9, false);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    st.on_video_resolved(&resolved("9|0|0"), "");
    st.on_playback_error(CANT_SHOW);
    assert_eq!(st.player_error_words(), (CANT_SHOW.to_string(), "Try again".to_string()));
}

#[test]
fn looking_for_sharers_shows_only_while_the_addon_has_nothing_to_read() {
    let (_db, mut st) = loading();
    // Nothing of the file, nobody connected: looking.
    st.on_torrent_stats(stats(0, 0, 0, 3_000));
    assert_eq!(st.player_torrent_line().as_deref(), Some("Looking for sharers"));
    // The file is already on disk (a replay, or right after a seek into what is there): no line says "looking".
    st.on_torrent_stats(stats(0, 0, 218_000_000, 100));
    assert_eq!(st.player_torrent_line(), None);
    // Some of it and sharers coming: the numbers, as before.
    st.on_torrent_stats(stats(900_000, 3, 218_000_000, 500));
    assert_eq!(st.player_torrent_line().as_deref(), Some("900 KB/s · 3 sharers"));
}

#[test]
fn the_addons_error_ends_the_loading_with_its_own_words_and_offers_another_version() {
    let (db, mut st) = played();
    let sentence = "Nobody is sharing this version right now. Pick another one.";
    st.on_torrent_stats_json(&format!(r#"{{"state":"error","down_bps":0,"sharers":0,"have_bytes":0,"waited_ms":5000,"since_last_byte_ms":0,"error":"{sentence}"}}"#));
    let p = st.player.as_ref().unwrap();
    assert_eq!(p.error.as_deref(), Some(sentence));
    assert!(!p.loading && !p.buffering);
    assert_eq!(st.player_error_words().1, "Pick another version");
    // It stops asking.
    st.cmds.clear();
    st.player_tick(10_000_000);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PollTorrentStats { .. })));
    let card = st.player_error_rect();
    tap(&mut st, &db, card);
    assert!(st.versions_open());
}

#[test]
fn the_dry_spell_number_and_the_state_pass_through_from_the_addons_answer() {
    let (_db, mut st) = played();
    st.on_playback_state(true, true, 60_000, 600_000, 1280, 720, &MangaDb::open_in_memory().unwrap());
    st.on_torrent_stats_json(r#"{"state":"ready","down_bps":0,"up_bps":0,"sharers":2,"have_bytes":90000000,"file_bytes":300000000,"waited_ms":200000,"since_last_byte_ms":31000,"error":""}"#);
    assert_eq!(st.player.as_ref().unwrap().torrent.unwrap().since_last_byte_ms, 31_000);
    assert!(st.player_torrent_message(), "no byte for 31 seconds while the player waits is the mid-play card");
    // Mobile data says so too.
    st.on_torrent_stats_json(r#"{"state":"blocked","down_bps":0,"sharers":0,"have_bytes":0,"waited_ms":0,"since_last_byte_ms":0,"error":"You are on mobile data."}"#);
    assert_eq!(st.player_torrent_line().as_deref(), Some("Paused on mobile data"));
    // Words that are not an answer change nothing.
    st.on_torrent_stats_json("not json");
    assert_eq!(st.player_torrent_line().as_deref(), Some("Paused on mobile data"));
}

#[test]
fn the_addons_error_for_a_version_it_has_not_heard_of_yet_is_not_shown() {
    // Right after the pick the add-on has not yet been given the version (the resolve is still
    // running), so its stats say "This version is not being played." That is not a failure.
    let (_db, mut st) = loading();
    st.on_torrent_stats_json(r#"{"state":"error","down_bps":0,"sharers":0,"have_bytes":0,"waited_ms":0,"since_last_byte_ms":0,"error":"This version is not being played."}"#);
    assert!(st.player.as_ref().unwrap().error.is_none(), "the pick is still being resolved");
    assert!(st.player.as_ref().unwrap().loading);
    // Once the resolve has answered, the same words are the add-on's real word.
    st.on_video_resolved_for(&format!("tio|{H1}|15"), &resolved(&format!("tio|{H1}|15")), "");
    st.on_torrent_stats_json(r#"{"state":"error","error":"The add-on lost this version."}"#);
    assert_eq!(st.player.as_ref().unwrap().error.as_deref(), Some("The add-on lost this version."));
}

// ---- Hardening wave: another version's numbers are not this one's, and the mobile-data sentence ----

const OFF_MOBILE: &str = "Playing from torrents is off on mobile data";

#[test]
fn the_mobile_data_sentence_offers_the_addons_settings_not_another_version() {
    let (db, mut st) = loading();
    st.on_video_resolved_for(&format!("tio|{H1}|15"), "", OFF_MOBILE);
    assert!(!st.player_error_picks_version(), "another version cannot help: the setting is what stops it");
    assert_eq!(st.player_error_words(), (OFF_MOBILE.to_string(), "Torrentio settings".to_string()));
    let card = st.player_error_rect();
    tap(&mut st, &db, card);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Torrentio));
    assert!(!st.versions_open());
    assert!(st.player.is_none(), "the player is left for the page");
}

#[test]
fn numbers_for_another_version_are_dropped() {
    let (_db, mut st) = loading();
    let said = |state: &str| format!(r#"{{"state":"{state}","down_bps":900000,"sharers":3,"have_bytes":1,"waited_ms":0,"since_last_byte_ms":0,"error":"Nope"}}"#);
    // An answer about version two while version one loads: nothing shows, no error card.
    st.on_torrent_stats_for(H2, &said("ready"));
    assert!(st.player_torrent_line().is_none());
    st.on_torrent_stats_for(H2, &said("error"));
    assert!(st.player.as_ref().unwrap().error.is_none());
    // The picked one's answer is taken.
    st.on_torrent_stats_for(H1, &said("ready"));
    assert_eq!(st.player_torrent_line().as_deref(), Some("900 KB/s · 3 sharers"));
}

/// The phone's sentence and the start of it the card looks for are one text in two places.
#[test]
fn the_phones_mobile_data_sentence_starts_as_the_card_expects() {
    let kt = include_str!("../../../android/app/src/sideload/java/dev/mangareader/app/TorrentioRoute.kt");
    assert!(kt.contains(&format!("\"{OFF_MOBILE}\"")), "TorrentioRoute.kt says another sentence than the tests'");
    assert!(OFF_MOBILE.starts_with(super::ui_versions::OFF_ON_MOBILE_START), "the card looks for another beginning");
}

#[test]
fn magnet_links_convert_to_torrentio_tokens_for_hex_and_base32() {
    use crate::player::magnet_to_tio_token;
    let hex = "0123456789ABCDEF0123456789abcdef01234567";
    assert_eq!(
        magnet_to_tio_token(&format!("magnet:?xt=urn:btih:{hex}&dn=ep1&tr=udp://t.example&index=7")),
        Some((format!("tio|{}|7", hex.to_ascii_lowercase()), hex.to_ascii_lowercase()))
    );
    assert_eq!(
        magnet_to_tio_token(&format!("magnet:?xt=urn%3Abtih%3A{hex}")),
        Some((format!("tio|{}|-1", hex.to_ascii_lowercase()), hex.to_ascii_lowercase()))
    );
    // 32 'A' chars in RFC 4648 Base32 decode to 20 zero bytes = 40 '0' hex chars.
    assert_eq!(
        magnet_to_tio_token("magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&fileIdx=3"),
        Some((format!("tio|{}|3", "0".repeat(40)), "0".repeat(40)))
    );
    assert_eq!(magnet_to_tio_token("https://example.com/video.mp4"), None);
}

#[test]
fn external_torrent_extension_magnets_route_through_torrentio_addon_and_poll_stats() {
    let (db, mut st) = state(7_490_206_640_756_700_883, true);
    let magnet = format!("magnet:?xt=urn:btih:{H1}&dn=show&tr=udp://t.example&index=4");
    let json = format!(r#"[{{"name":"Torrentio Anime","lazy":false,"token":"s749|h|0","videos":[{{"token":"s749|v|0","title":"1080p","url":"{magnet}","preferred":false}}]}}]"#);
    st.on_videos_loaded(&json, "");
    assert_eq!(resolves(&st), vec![format!("tio|{H1}|4")], "magnet URL is rewritten to a tio| token and resolved through the add-on");
    assert_eq!(st.player.as_ref().unwrap().torrent_hash.as_deref(), Some(H1));
    assert!(!st.player_error_picks_version(), "non-built-in source uses the player drawer, not Versions");
    st.cmds.clear();
    st.player_tick(10_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PollTorrentStats { hash } if hash == H1)));
    st.cmds.clear();
    st.close_player(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CloseTorrent)));

    // Lazy-resolved magnet returned inside on_video_resolved also hands off to the add-on.
    let (_db, mut st) = state(7_490_206_640_756_700_883, true);
    st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"s749|h|0","videos":[{"token":"s749|v|0","title":"1080p","url":"","preferred":false}]}]"#, "");
    assert_eq!(resolves(&st), vec!["s749|v|0"]);
    st.cmds.clear();
    st.on_video_resolved(&format!(r#"{{"token":"s749|v|0","title":"1080p","url":"magnet:?xt=urn:btih:{H2}&index=2","headers":{{}},"subtitles":[]}}"#), "");
    assert_eq!(resolves(&st), vec![format!("tio|{H2}|2")]);
    assert_eq!(st.player.as_ref().unwrap().torrent_hash.as_deref(), Some(H2));
}

#[test]
fn long_versions_list_scrolls_on_phone_tablet_and_desktop() {
    let videos: Vec<String> = (0..492)
        .map(|i| format!(r#"{{"token":"tio|{:040x}|{i}","title":"4K · 10 GB · {} sharers","detail":"Release.{i}.mkv","url":"","sharers":{}}}"#, i + 1, 500 - i, 500 - i))
        .collect();
    let json = format!(r#"[{{"name":"Torrentio","lazy":false,"token":"tio|movie/tt1","videos":[{}]}}]"#, videos.join(","));

    for (desktop, w, h, d) in [(false, 1179.0, 2556.0, 3.0), (false, 2200.0, 1800.0, 2.0), (true, 1600.0, 1000.0, 1.0)] {
        let (db, mut st) = state(TORRENTIO_ANIME, true);
        st.desktop = desktop;
        st.width = w;
        st.height = h;
        st.density = d;
        st.on_videos_loaded(&json, "");
        assert!(st.versions_open() && st.modal_open());
        assert!(st.jump_max_scroll() > 1000.0, "492 versions must overflow the panel");

        // Touch drag (mobile & tablet) scrolls down.
        let l = st.jump_layout().unwrap();
        let cx = l.list.x + l.list.w * 0.5;
        let cy = l.list.y + l.list.h * 0.7;
        st.on_touch(0, cx, cy, 100, &db);
        st.on_touch(1, cx, cy - 120.0 * d, 130, &db);
        st.on_touch(2, cx, cy - 240.0 * d, 160, &db);
        assert!(st.jump_scroll > 100.0 * d, "touch drag scrolled ({desktop}, {})", st.jump_scroll);

        // Mouse wheel (desktop) scrolls even while modal_open() is true.
        let before = st.jump_scroll;
        assert!(st.jump_wheel(-180.0 * d));
        assert!(st.jump_scroll > before, "mouse wheel scrolled further ({desktop})");
    }
}
