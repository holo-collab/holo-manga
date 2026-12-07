//! Picking a version of an add-on title on the title's page, before the player opens: the list
//! opens over the page (loading, then the versions, or a plain sentence with Retry), nothing is
//! asked of the add-on until a row is picked, and every way out leaves the person on the page.

use super::*;
use crate::addons::{TORRENTIO_ANIME, TORRENTIO_FILMS};

const H1: &str = "091b1b30d24c4d41759da1b0e24ddfffc89925c4";
const H2: &str = "a779fa75a779fa75a779fa75a779fa75a779fa75";

fn answer(episode: &str) -> String {
    format!(
        r#"[{{"name":"Torrentio","lazy":false,"token":"tio|{episode}","videos":[
 {{"token":"tio|{H1}|15","title":"1080p · 1.4 GB · 152 sharers","detail":"Frieren 01 [WebRip 1080p].mkv","url":"","resolution":1080,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1400000000,"sharers":152}},
 {{"token":"tio|{H2}|-1","title":"720p · 700 MB · 31 sharers","detail":"Frieren.S01E01.720p.mkv","url":"","resolution":720,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":700000000,"sharers":31}}]}}]"#
    )
}

/// A title's page (the title's own episodes, newest first) on a phone or a computer window.
fn page(source: i64, ready: bool, desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let d = if desktop { 1.0 } else { 2.0 };
    let mut st = AppState::new(d);
    st.desktop = desktop;
    st.width = if desktop { 1280.0 } else { 780.0 };
    st.height = if desktop { 733.0 } else { 1688.0 };
    st.settings.setup_done = true;
    st.settings.look = Look::Modern;
    st.screen = Screen::Main(MainTab::Library);
    if desktop {
        st.set_window_width(1280.0);
        st.fit_frame();
    }
    st.torrentio_ready = ready;
    let m = db.upsert_manga(&MangaItem { source_id: source, url: "kitsu:46474".into(), title: "Sousou no Frieren".into(), kind: 1, in_library: true, ..Default::default() }).unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "series/kitsu:46474:2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "series/kitsu:46474:1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        1,
    )
    .unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1_000, db);
    st.on_touch(2, x, y, 1_030, db);
}

/// A tap in the middle of a rectangle in the page's own positions (a computer's sidebar shifts
/// the page right in the window).
fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    let shift = st.frame_shift();
    tap(st, db, shift + r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// Taps a row of the open panel.
fn tap_row(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = st.jump_row_rect(i).expect("the row is in the panel");
    tap_rect(st, db, r);
}

/// Taps an episode's row on the page.
fn tap_episode(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = st.title_row_rect(i).expect("the row is on the page");
    tap_rect(st, db, r);
}

fn kind(st: &AppState) -> Option<ModalKind> {
    st.modal_shape().map(|(k, _)| k)
}

fn fetches(st: &AppState) -> usize {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchVideos { .. })).count()
}

fn resolves(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| if let AppCmd::ResolveVideo { token } = c { Some(token.clone()) } else { None }).collect()
}

/// Nothing of a player was started: no screen change, no video, no torrent.
fn nothing_played(st: &AppState) {
    assert!(st.player.is_none(), "no player");
    assert_eq!(st.screen, Screen::MangaDetail, "still on the title's page");
    assert!(resolves(st).is_empty(), "nothing resolved");
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PlayerScreen { .. } | AppCmd::PlayVideo { .. } | AppCmd::ResolveVideo { .. })), "no player command");
}

fn open_list(st: &mut AppState, db: &MangaDb) {
    tap_episode(st, db, 1);
    st.on_videos_loaded(&answer("series/kitsu:46474:1"), "");
}

#[test]
fn tapping_an_episode_keeps_the_page_and_shows_the_loading_panel() {
    for desktop in [false, true] {
        let (db, mut st) = page(TORRENTIO_ANIME, true, desktop);
        tap_episode(&mut st, &db, 1);
        nothing_played(&st);
        assert_eq!(kind(&st), Some(ModalKind::PickLoading), "desktop {desktop}");
        assert_eq!(fetches(&st), 1, "the versions are asked for once");
        assert!(st.jump_rows().is_some_and(|l| l.rows.is_empty()));
        assert!(st.jump_layout().is_some_and(|l| l.panel.h > 0.0));
    }
}

#[test]
fn the_versions_arriving_fill_the_same_panel_and_start_nothing() {
    for desktop in [false, true] {
        let (db, mut st) = page(TORRENTIO_ANIME, true, desktop);
        open_list(&mut st, &db);
        nothing_played(&st);
        assert_eq!(kind(&st), Some(ModalKind::PickList));
        let rows = st.jump_rows().unwrap();
        assert_eq!(rows.rows.len(), 2);
        assert_eq!(rows.rows[0].name, "1080p · 1.4 GB · 152 sharers");
        assert_eq!(rows.rows[0].sub, "Frieren 01 [WebRip 1080p].mkv");
        assert_eq!(rows.title, "Versions");
        assert_eq!(rows.count, "2 versions");
        assert!(rows.rows.iter().all(|r| !r.current), "nothing is playing, no row is marked");
        assert_eq!(fetches(&st), 1);
    }
}

#[test]
fn a_failed_fetch_says_so_in_a_plain_sentence_with_a_retry_row() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded("[]", "Nobody answered. Check the connection.");
    nothing_played(&st);
    assert_eq!(kind(&st), Some(ModalKind::PickFailed));
    let l = st.jump_rows().unwrap();
    assert!(l.rows[0].heading && l.rows[0].name == "Nobody answered. Check the connection.", "the sentence is the first row");
    assert_eq!(l.rows[1].name, "Retry");
    // Retry asks again and shows the loading panel again.
    st.cmds.clear();
    tap_row(&mut st, &db, 1);
    assert_eq!(kind(&st), Some(ModalKind::PickLoading));
    assert_eq!(fetches(&st), 1);
    nothing_played(&st);
    // The sentence row is not a button.
    st.on_videos_loaded("[]", "Again.");
    st.cmds.clear();
    tap_row(&mut st, &db, 0);
    assert_eq!(kind(&st), Some(ModalKind::PickFailed));
    assert_eq!(fetches(&st), 0);
}

#[test]
fn an_answer_with_no_version_is_the_same_failure() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded(r#"[{"name":"Torrentio","lazy":false,"token":"tio|series/kitsu:46474:1","videos":[]}]"#, "");
    assert_eq!(kind(&st), Some(ModalKind::PickFailed));
    assert_eq!(st.jump_rows().unwrap().rows[0].name, "No version of this episode was found.");
}

#[test]
fn picking_a_row_closes_the_panel_and_opens_the_player_on_that_version() {
    for desktop in [false, true] {
        let (db, mut st) = page(TORRENTIO_ANIME, true, desktop);
        open_list(&mut st, &db);
        st.cmds.clear();
        tap_row(&mut st, &db, 1);
        assert_eq!(st.screen, Screen::Player);
        assert!(!st.jump_open, "the panel is closed");
        assert_eq!(kind(&st), None);
        assert_eq!(resolves(&st), vec![format!("tio|{H2}|-1")], "exactly the picked version is asked for");
        assert_eq!(fetches(&st), 0, "the list is not fetched twice");
        let p = st.player.as_ref().unwrap();
        assert!(p.loading, "the player shows its usual loading line");
        assert_eq!(p.current, Some((0, 1)));
        assert_eq!(p.return_to, Screen::MangaDetail, "Back from the player is the page again");
        assert_eq!(p.episode().url, "series/kitsu:46474:1");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayerScreen { on: true })));
    }
}

#[test]
fn back_a_tap_outside_and_the_corner_x_close_the_panel_with_nothing_played() {
    type Way = (&'static str, Box<dyn Fn(&mut AppState, &MangaDb)>);
    let ways: Vec<Way> = vec![
        ("back", Box::new(|st, db| st.handle_back(db))),
        ("tap above the panel", Box::new(|st, db| tap(st, db, st.width * 0.5, 40.0))),
        (
            "the round X",
            Box::new(|st, db| {
                if let Some(b) = st.jump_layout().and_then(|l| l.bar) {
                    tap_rect(st, db, b.close);
                } else {
                    st.handle_back(db);
                }
            }),
        ),
    ];
    for phase in ["loading", "list", "failed"] {
        for (name, way) in &ways {
            let (db, mut st) = page(TORRENTIO_ANIME, true, false);
            tap_episode(&mut st, &db, 1);
            match phase {
                "list" => st.on_videos_loaded(&answer("series/kitsu:46474:1"), ""),
                "failed" => st.on_videos_loaded("[]", "Nobody answered."),
                _ => {}
            }
            st.cmds.clear();
            way(&mut st, &db);
            assert!(!st.jump_open && kind(&st).is_none(), "{phase} / {name}: the panel is closed");
            nothing_played(&st);
            // A late answer changes nothing.
            st.on_videos_loaded(&answer("series/kitsu:46474:1"), "");
            nothing_played(&st);
            assert!(!st.jump_open, "{phase} / {name}: a late answer opens nothing");
        }
    }
}

#[test]
fn a_press_on_the_panel_or_outside_it_never_reaches_the_page_below() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    tap_episode(&mut st, &db, 1);
    let row = st.title_row_rect(0).unwrap();
    // A press inside the panel on its heading does nothing at all.
    let l = st.jump_layout().unwrap();
    st.on_touch(0, l.panel.x + 40.0, l.panel.y + 20.0, 1_000, &db);
    assert!(st.pressed.is_none(), "nothing under the panel is pressed");
    st.on_touch(2, l.panel.x + 40.0, l.panel.y + 20.0, 1_030, &db);
    assert!(st.jump_open, "a tap inside on no row keeps it open");
    nothing_played(&st);
    // A tap outside, right over another episode's row, only closes the panel.
    st.cmds.clear();
    let outside = Rect::new(row.x, row.y.min(l.panel.y - row.h), row.w, row.h);
    assert!(outside.y + outside.h <= l.panel.y);
    tap_rect(&mut st, &db, outside);
    assert!(!st.jump_open);
    nothing_played(&st);
    assert_eq!(fetches(&st), 0, "the press did not start another fetch");
}

#[test]
fn the_page_below_does_not_move_while_the_panel_is_open() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    tap_episode(&mut st, &db, 1);
    assert!(st.modal_open(), "the page knows something is open over it");
    let before = st.scroll_y;
    st.on_touch(0, 100.0, 1500.0, 1_000, &db);
    st.on_touch(1, 100.0, 900.0, 1_020, &db);
    st.on_touch(2, 100.0, 900.0, 1_040, &db);
    assert_eq!(st.scroll_y, before);
}

#[test]
fn the_computer_sidebar_and_keys_only_work_the_panel() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, true);
    st.set_window_width(1280.0);
    st.fit_frame();
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded(&answer("series/kitsu:46474:1"), "");
    // The arrow keys scroll the panel's list (not the page).
    assert!(st.jump_key(ReaderKey::Down));
    // A click on the sidebar closes the panel and goes nowhere else.
    let tab_before = st.screen.clone();
    if st.side_frame() > 0.0 {
        let (start, item) = st.sidebar_layout();
        let sx = st.side_frame() * 0.5;
        tap(&mut st, &db, sx, start + item * 1.5);
        assert!(!st.jump_open);
        assert_eq!(st.screen, tab_before);
    }
    nothing_played(&st);
}

#[test]
fn the_start_button_and_a_films_play_row_go_the_same_way() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    let f = st.title_flow();
    let main = f.main.or(st.detail_fab_rect()).expect("the Start or Continue button");
    tap_rect(&mut st, &db, main);
    nothing_played(&st);
    assert_eq!(kind(&st), Some(ModalKind::PickLoading));
    assert_eq!(fetches(&st), 1);
    // A film has one play row.
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.setup_done = true;
    st.torrentio_ready = true;
    let m = db.upsert_manga(&MangaItem { source_id: TORRENTIO_FILMS, url: "tt1254207".into(), title: "A film".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "movie/tt1254207".into(), name: "A film".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    st.cmds.clear();
    tap_episode(&mut st, &db, 0);
    nothing_played(&st);
    assert_eq!(kind(&st), Some(ModalKind::PickLoading));
    st.on_videos_loaded(&answer("movie/tt1254207"), "");
    assert_eq!(kind(&st), Some(ModalKind::PickList));
}

#[test]
fn other_places_that_start_an_addon_episode_use_the_same_panel() {
    // The Continue card of the Library, History and Updates all end in `open_reader`.
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    st.screen = Screen::Main(MainTab::Library);
    let m = st.detail_manga.clone().unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m, chs, 0);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "whatever page shows stays");
    assert_eq!(kind(&st), Some(ModalKind::PickLoading));
    assert!(st.player.is_none());
    st.on_videos_loaded(&answer("series/kitsu:46474:2"), "");
    st.cmds.clear();
    tap_row(&mut st, &db, 0);
    assert_eq!(st.screen, Screen::Player);
    assert_eq!(st.player.as_ref().unwrap().return_to, Screen::Main(MainTab::Library));
    assert_eq!(resolves(&st), vec![format!("tio|{H1}|15")]);
}

#[test]
fn an_answer_for_another_episode_is_not_taken_for_this_one() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded(&answer("series/kitsu:46474:2"), "");
    assert_eq!(kind(&st), Some(ModalKind::PickLoading), "still waiting for its own answer");
}

#[test]
fn inside_the_player_the_next_episode_still_lists_the_versions_there() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    let m = st.detail_manga.clone().unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_player_now(m.clone(), chs.clone(), 0);
    st.on_videos_loaded(&answer("series/kitsu:46474:2"), "");
    assert_eq!(st.screen, Screen::Player);
    assert!(st.versions_open(), "the list is over the player");
    st.cmds.clear();
    st.close_jump_list();
    st.open_player(m, chs, 1);
    assert_eq!(st.screen, Screen::Player, "no page to return to: the player stays");
    assert!(st.pre_pick.is_none());
    assert_eq!(fetches(&st), 1, "its own fetch, as before");
    st.on_videos_loaded(&answer("series/kitsu:46474:1"), "");
    assert!(st.versions_open());
    assert!(resolves(&st).is_empty());
}

#[test]
fn ordinary_sites_and_a_missing_addon_start_as_before() {
    let (db, mut st) = page(5, true, false);
    tap_episode(&mut st, &db, 1);
    assert_eq!(st.screen, Screen::Player, "an ordinary site opens the player at once");
    assert!(st.pre_pick.is_none() && !st.jump_open);
    let (db, mut st) = page(TORRENTIO_ANIME, false, false);
    tap_episode(&mut st, &db, 1);
    assert_eq!(st.screen, Screen::Player, "without the add-on nothing about it shows");
    assert!(st.pre_pick.is_none());
}

#[test]
fn the_panel_asks_for_no_frames_once_the_list_or_the_sentence_shows() {
    let (db, mut st) = page(TORRENTIO_ANIME, true, false);
    // The page's own arrival settles first; what it asks for then is the baseline.
    st.advance_motion_ms(3_000.0);
    let rest = st.needs_scroll_frame();
    open_list(&mut st, &db);
    st.advance_motion_ms(3_000.0);
    for _ in 0..240 {
        st.step_scroll_by(1.0 / 60.0);
    }
    assert_eq!(st.needs_scroll_frame(), rest, "the list asks for no frames");
    st.close_jump_list();
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded("[]", "Nobody answered.");
    st.advance_motion_ms(3_000.0);
    assert_eq!(st.needs_scroll_frame(), rest, "nor does the sentence");
}



fn many(n: usize) -> String {
    let videos: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"token":"tio|{:040x}|{i}","title":"1080p · {i} GB · {} sharers","detail":"Film.{i}.mkv","sharers":{}}}"#, i + 1, 50 - i, 50 - i))
        .collect();
    format!(r#"[{{"name":"Torrentio","lazy":false,"token":"tio|series/kitsu:46474:1","videos":[{}]}}]"#, videos.join(","))
}

/// The panel's box in each state, a long list.
fn boxes(desktop: bool) -> (Rect, Rect, Rect) {
    let (db, mut st) = page(TORRENTIO_ANIME, true, desktop);
    tap_episode(&mut st, &db, 1);
    let loading = st.jump_layout().unwrap().panel;
    st.on_videos_loaded(&many(14), "");
    let list = st.jump_layout().unwrap().panel;
    let (db, mut st) = page(TORRENTIO_ANIME, true, desktop);
    tap_episode(&mut st, &db, 1);
    st.on_videos_loaded("[]", "Nobody answered.");
    let _ = db;
    (loading, list, st.jump_layout().unwrap().panel)
}

#[test]
fn the_loading_and_failed_panels_open_at_the_height_a_long_list_takes() {
    for desktop in [false, true] {
        let (loading, list, failed) = boxes(desktop);
        assert_eq!(loading, list, "desktop {desktop}: the rows arrive in place");
        assert_eq!(failed, list, "desktop {desktop}: the sentence stands in the same box");
    }
}

#[test]
fn a_short_list_shrinks_the_panel_eased_in_modern_and_at_once_in_classic_or_reduced_motion() {
    for (look, reduced) in [(Look::Modern, false), (Look::Classic, false), (Look::Modern, true)] {
        let (db, mut st) = page(TORRENTIO_ANIME, true, false);
        st.settings.look = look;
        st.settings.reduce_motion = reduced;
        st.settings.reduce_chosen = true;
        tap_episode(&mut st, &db, 1);
        let full = st.jump_layout().unwrap().panel;
        st.on_videos_loaded(&answer("series/kitsu:46474:1"), "");
        let first = st.jump_layout().unwrap().panel;
        let rows_h = 2.0 * 56.0 * st.density;
        if look == Look::Modern && !reduced {
            assert!(first.h > rows_h + 80.0 * st.density, "starts from the full box, not the end");
            assert_eq!(first.h, full.h);
            assert!(st.needs_scroll_frame(), "frames are asked for while it eases");
            let mut last = first.h;
            for _ in 0..120 {
                st.step_scroll_by(1.0 / 60.0);
                let h = st.jump_layout().unwrap().panel.h;
                assert!(h <= last + 0.01, "never grows again");
                last = h;
            }
            assert!(last < full.h - 100.0, "it got smaller");
        } else {
            assert!(first.h < full.h - 100.0, "{look:?} reduced {reduced}: smaller at once");
        }
        // The bottom edge of the sheet stays where it is.
        let end = st.jump_layout().unwrap().panel;
        assert_eq!(end.y + end.h, full.y + full.h);
    }
}
