//! The big-screen title page and its version list: where the highlight starts and goes, what
//! each button does, what the rows say, and the version list's three states.

use super::big_parts::{title_geom, title_geom_with_note, versions_geom, RowIcon};
use super::big_samples::{big_sample, big_setup, BigKind};
use super::big_title::{torrentio_title, title_page, PageSpec, LIBRARY_ID, PRIMARY_ID, RETRY_ID, VERSION_BASE};
use super::*;
use crate::addons::TORRENTIO_ANIME;

const NOW: u64 = 1_000;

fn sample(kind: BigKind) -> (MangaDb, AppState) {
    big_sample(kind, big_setup(1280.0, 800.0)).expect("the sample is built")
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    st.big_press(b, NOW, db);
}

fn on(st: &mut AppState) -> u64 {
    st.big_focus_target().expect("something is highlighted").id
}

/// Right from the primary button into the list.
fn into_list(st: &mut AppState, db: &MangaDb) -> u64 {
    press(st, db, PadButton::Pad(Dir::Right));
    on(st)
}

fn row_index(st: &AppState, id: u64) -> usize {
    st.title_rows().iter().position(|c| c.id as u64 == id).expect("the highlight is on a chapter row")
}

fn one_chapter(anime: bool, in_library: bool) -> (MangaDb, AppState) {
    title_page(
        big_setup(1280.0, 800.0),
        &PageSpec { title: "A single placeholder", description: "", anime, source_id: 5, in_library, chapters: 1 },
    )
}

#[test]
fn opening_a_title_puts_the_highlight_on_continue() {
    for kind in [BigKind::Title, BigKind::TitleAnime] {
        let (_db, mut st) = sample(kind);
        assert_eq!(st.big_page(), Some(BigPage::Title));
        assert_eq!(on(&mut st), PRIMARY_ID, "{kind:?}");
        let t = st.big_targets();
        assert_eq!(&t.iter().map(|t| t.id).take(2).collect::<Vec<_>>(), &[PRIMARY_ID, LIBRARY_ID], "primary first, then the library button");
        let left = st.bs_title_left().unwrap();
        assert!(left.primary.as_deref().is_some_and(|p| p.starts_with("Continue")), "{:?}", left.primary);
    }
    // Nothing read yet: Start.
    let (_db, st) = one_chapter(false, true);
    assert!(st.bs_title_left().unwrap().primary.unwrap().starts_with("Start"));
}

#[test]
fn right_from_continue_reaches_the_list_and_left_comes_back() {
    let (db, mut st) = sample(BigKind::TitleAnime);
    let first = into_list(&mut st, &db);
    assert!(first != PRIMARY_ID && first != LIBRARY_ID);
    let g = title_geom(1280.0, 800.0, 1, 3, true);
    let r = st.big_focus_rect().unwrap();
    assert!(r.x >= g.list.x - 0.5, "the highlight is in the right column");
    press(&mut st, &db, PadButton::Pad(Dir::Left));
    assert!(matches!(on(&mut st), PRIMARY_ID | LIBRARY_ID));
}

#[test]
fn a_on_a_chapter_opens_the_reader_and_on_an_episode_the_player() {
    let (db, mut st) = sample(BigKind::Title);
    into_list(&mut st, &db);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Reader);
    assert!(st.reader.is_some());
    let (db, mut st) = sample(BigKind::TitleAnime);
    into_list(&mut st, &db);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Player);
    // A on Continue does the same for the chapter it names.
    let (db, mut st) = sample(BigKind::Title);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Reader);
    // A on the library button asks first (the shared alert); the question's own tests are below.
    let (db, mut st) = sample(BigKind::TitleAnime);
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert_eq!(on(&mut st), LIBRARY_ID);
    assert!(st.detail_manga.as_ref().unwrap().in_library);
    press(&mut st, &db, PadButton::A);
    assert!(st.detail_manga.as_ref().unwrap().in_library && st.history_dialog.is_some());
    st.history_dialog = None;
    st.toggle_detail_library(&db);
    assert_eq!(st.bs_title_left().unwrap().library, "Add to library");
}

#[test]
fn a_torrentio_episode_opens_the_version_list_first() {
    let (db, mut st) = torrentio_title(big_setup(1280.0, 800.0));
    assert!(st.torrentio_ready);
    let episode = into_list(&mut st, &db);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Versions), "the list opens over the page");
    assert!(st.player.is_none() && st.screen == Screen::MangaDetail);
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::ResolveVideo { .. } | AppCmd::PlayVideo { .. })), "nothing about a torrent starts");
    assert!(st.big_targets().is_empty(), "loading: no targets");
    // The versions arrive in the same box.
    let url = st.pre_pick.as_ref().unwrap().episodes[st.pre_pick.as_ref().unwrap().idx].url.clone();
    st.on_videos_loaded(&versions_answer(&url), "");
    let panel = versions_geom(1280.0, 800.0).panel;
    let t = st.big_targets();
    assert_eq!(t.len(), 2);
    assert!(t.iter().all(|t| t.rect.x >= panel.x && t.rect.x + t.rect.w <= panel.x + panel.w && t.rect.y >= panel.y && t.rect.y + t.rect.h <= panel.y + panel.h));
    assert_eq!(on(&mut st), VERSION_BASE);
    // B closes it with nothing playing, and the highlight is back on the episode.
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    assert!(st.player.is_none() && st.pre_pick.is_none());
    assert!(st.cmds.iter().all(|c| !matches!(c, AppCmd::ResolveVideo { .. })));
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(on(&mut st), episode);
    // Again, and pick the first version: the player opens on it.
    press(&mut st, &db, PadButton::A);
    let url = st.pre_pick.as_ref().unwrap().episodes[st.pre_pick.as_ref().unwrap().idx].url.clone();
    st.on_videos_loaded(&versions_answer(&url), "");
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::Pad(Dir::Up));
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::Player);
    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::ResolveVideo { .. })).count(), 1);
}

/// The add-on's answer for an episode: two versions.
fn versions_answer(episode: &str) -> String {
    const H1: &str = "091b1b30d24c4d41759da1b0e24ddfffc89925c4";
    const H2: &str = "a779fa75a779fa75a779fa75a779fa75a779fa75";
    format!(
        r#"[{{"name":"Torrentio","lazy":false,"token":"tio|{episode}","videos":[
 {{"token":"tio|{H1}|15","title":"1080p · 1.4 GB · 152 sharers","detail":"Placeholder 01 [WebRip 1080p].mkv","url":"","resolution":1080,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":1400000000,"sharers":152}},
 {{"token":"tio|{H2}|-1","title":"720p · 700 MB · 31 sharers","detail":"Placeholder.S01E01.720p.mkv","url":"","resolution":720,"preferred":false,"headers":{{}},"subtitles":[],"audio":[],"bytes":700000000,"sharers":31}}]}}]"#
    )
}

#[test]
fn x_marks_the_highlighted_chapter_read_and_again_unread() {
    let (db, mut st) = sample(BigKind::Title);
    // X on Continue does nothing.
    let before: Vec<bool> = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().map(|c| c.read).collect();
    press(&mut st, &db, PadButton::X);
    let same: Vec<bool> = db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().map(|c| c.read).collect();
    assert_eq!(before, same);
    let id = into_list(&mut st, &db);
    let read = |st: &AppState| st.title_rows().iter().find(|c| c.id as u64 == id).unwrap().read;
    assert!(!read(&st), "the newest chapter starts unread");
    press(&mut st, &db, PadButton::X);
    assert!(read(&st));
    assert!(db.list_chapters(st.detail_manga.as_ref().unwrap().id).unwrap().iter().any(|c| c.id as u64 == id && c.read), "saved");
    assert!(!st.selecting_chapters(), "the selection is cleared again");
    assert_eq!(on(&mut st), id, "the highlight stays");
    press(&mut st, &db, PadButton::X);
    assert!(!read(&st));
}

#[test]
fn the_list_scrolls_to_keep_the_chapter_in_view_and_the_left_column_stays() {
    let (db, mut st) = sample(BigKind::Title);
    let still = [st.big_targets()[0].rect, st.big_targets()[1].rect];
    into_list(&mut st, &db);
    let room = st.big_scroll_room();
    assert!(room.max > 0.0, "sixty chapters do not fit");
    for _ in 0..25 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
        st.big_step(10.0);
        let _ = st.big_focus_target();
        let r = st.big_focus_rect().unwrap();
        assert!(r.y >= room.area.y - 0.5 && r.y + r.h <= room.area.y + room.area.h + 0.5, "the highlighted row is in view: {r:?} in {:?}", room.area);
    }
    assert!(st.big.scroll > 0.0, "the list moved");
    let t = st.big_targets();
    assert_eq!([t[0].rect, t[1].rect], still, "the left column did not move");
    // Up again brings the first rows back.
    for _ in 0..40 {
        press(&mut st, &db, PadButton::Pad(Dir::Up));
        st.big_step(10.0);
    }
    assert_eq!(st.big.scroll, 0.0);
}

#[test]
fn a_half_watched_episode_says_what_is_left() {
    let (_db, st) = sample(BigKind::TitleAnime);
    let rows = st.title_rows();
    let i = rows.iter().position(|c| c.name == "Episode 7").unwrap();
    let row = st.bs_title_row_content(i).unwrap();
    assert_eq!(row.end, "13 min left");
    assert!(matches!(row.icon, RowIcon::Half(_)));
    let p = row.progress.expect("a progress line under it");
    assert!((p - 11.0 / 24.0).abs() < 0.01, "{p}");
    let watched = st.bs_title_row_content(rows.iter().position(|c| c.name == "Episode 2").unwrap()).unwrap();
    assert_eq!((watched.end.as_str(), watched.icon, watched.progress), ("Watched", RowIcon::Done, None));
    let todo = st.bs_title_row_content(rows.iter().position(|c| c.name == "Episode 10").unwrap()).unwrap();
    assert_eq!((todo.end.as_str(), todo.icon), ("24 min", RowIcon::Todo));
    let left = st.bs_title_left().unwrap();
    assert_eq!(left.primary.as_deref(), Some("Continue · Episode 7"));
    // The count is said once, at the head of the list; under the button only the resume note.
    assert_eq!(st.bs_title_head().count, "6 of 12 watched");
    assert_eq!(left.primary_note.as_deref(), Some("13 min left in Episode 7"));
    // A manga says the page.
    let (_db, st) = sample(BigKind::Title);
    let rows = st.title_rows();
    let i = rows.iter().position(|c| c.last_page_read > 0 && !c.read).expect("a half-read chapter");
    assert_eq!(st.bs_title_row_content(i).unwrap().end, "Page 12 of 40");
    let note = st.bs_title_left().unwrap().primary_note.expect("a manga left part way has a note");
    assert!(note.starts_with("Page 12 of 40 in "), "{note}");
}

#[test]
fn the_resume_note_is_there_only_with_a_resume_point_and_costs_no_room_otherwise() {
    for kind in [BigKind::Title, BigKind::TitleAnime] {
        let (_db, mut st) = sample(kind);
        let with = st.bs_title_geom();
        assert!(st.bs_title_left().unwrap().primary_note.is_some(), "{kind:?}");
        assert!(with.sub_h > 0.0 && with.library.y > with.primary_sub_y + with.sub_h, "{kind:?}: the note has its line between the buttons");
        // Nothing left part way: no note, no line, no gap.
        for c in st.detail_chapters.iter_mut() {
            c.last_page_read = 0;
            c.position_ms = 0;
        }
        assert_eq!(st.bs_title_left().unwrap().primary_note, None, "{kind:?}");
        let without = st.bs_title_geom();
        assert_eq!(without.sub_h, 0.0, "{kind:?}");
        assert!(without.library.y < with.library.y, "{kind:?}: the library button moved up into the freed room");
        let g = title_geom(1280.0, 800.0, 1, 3, true);
        assert_eq!(g.sub_h, 0.0);
        assert_eq!(g.library.y, g.primary_sub_y, "{kind:?}: with no note the library button follows the big one");
    }
}

#[test]
fn the_failed_page_retries() {
    let (db, mut st) = sample(BigKind::TitleFailed);
    assert_eq!(st.title_body(), TitleBody::Failed);
    let t = st.big_targets();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].id, RETRY_ID);
    assert_eq!(t[0].rect, st.bs_state_button(), "the target is where the button is drawn");
    press(&mut st, &db, PadButton::A);
    assert!(st.detail_loading && st.detail_error.is_none());
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. })));
    // Loading: nothing to highlight, B still goes back.
    assert!(st.big_targets().is_empty());
    press(&mut st, &db, PadButton::B);
    assert_ne!(st.screen, Screen::MangaDetail);
}

#[test]
fn loading_has_no_targets_and_says_so() {
    let (_db, mut st) = sample(BigKind::TitleLoading);
    assert_eq!(st.title_body(), TitleBody::Loading);
    assert!(st.big_targets().is_empty());
    assert!(st.big_focus_target().is_none());
}

#[test]
fn the_three_version_states_open_in_the_same_box() {
    let want = versions_geom(1280.0, 800.0).panel;
    for kind in [BigKind::VersionsLoading, BigKind::VersionsList, BigKind::VersionsFailed] {
        let (_db, mut st) = sample(kind);
        assert_eq!(st.big_layer(), Some(BigLayer::Versions), "{kind:?}");
        let v = st.bs_versions_view().expect("the list is open");
        assert_eq!(v.panel, want, "{kind:?}");
        match kind {
            BigKind::VersionsLoading => assert!(st.big_targets().is_empty()),
            BigKind::VersionsList => {
                assert!(v.rows.len() >= 7, "enough rows to scroll");
                assert_eq!(st.big_targets().len(), 6, "the six that show");
            }
            _ => {
                let t = st.big_targets();
                assert_eq!(t.len(), 1, "only the Retry row");
                assert!(t[0].rect.y > v.list.y + v.note_h - 1.0, "under the sentence");
                assert_eq!(on(&mut st), VERSION_BASE + 1);
            }
        }
    }
}

#[test]
fn the_failed_list_retries_in_the_same_box() {
    let (db, mut st) = sample(BigKind::VersionsFailed);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Versions));
    assert!(st.bs_versions_view().unwrap().waiting.is_some(), "asking again shows the wait");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })));
    // B closes with nothing playing.
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    assert!(st.player.is_none());
}

#[test]
fn the_version_rows_are_the_normal_lists_rows() {
    let (db, mut st) = sample(BigKind::VersionsList);
    let normal: Vec<String> = st.jump_rows().unwrap().rows.iter().map(|r| r.name.clone()).collect();
    let big: Vec<String> = st.bs_versions_view().unwrap().rows.iter().map(|r| r.label.clone()).collect();
    assert_eq!(normal, big, "the same words, row for row");
    // A row the normal list gains later (a language, a "Show hidden" row) is in the big list too.
    let mut list = (**st.jump_list.as_ref().unwrap()).clone();
    list.rows[0].name = "1080p · 1.4 GB · 152 sharers · Japanese + English".into();
    let n = list.rows.len();
    list.rows.push(JumpRow { idx: n, name: "Show 3 hidden versions".into(), sub: String::new(), read: false, current: false, downloaded: false, heading: false, lang: String::new() });
    st.jump_list = Some(std::sync::Arc::new(list));
    let big: Vec<String> = st.bs_versions_view().unwrap().rows.iter().map(|r| r.label.clone()).collect();
    assert_eq!(big[0], "1080p · 1.4 GB · 152 sharers · Japanese + English");
    assert_eq!(big.last().unwrap(), "Show 3 hidden versions");
    assert_eq!(st.bs_versions_view().unwrap().rows.len(), n + 1);
    let _ = db;
}

#[test]
fn a_title_with_one_chapter_or_outside_the_library_keeps_the_rules() {
    for (anime, in_library) in [(false, true), (true, false), (false, false)] {
        let (db, mut st) = one_chapter(anime, in_library);
        let t = st.big_targets();
        assert_eq!(t.len(), 3, "primary, library and the one row");
        let area = st.big_content_rect();
        for t in &t {
            assert!(t.rect.y >= area.y && t.rect.y + t.rect.h <= area.y + area.h, "{t:?} is between the bars");
        }
        assert_eq!(st.bs_title_left().unwrap().library, if in_library { "In library" } else { "Add to library" });
        assert_eq!(st.big_scroll_room().max, 0.0, "one row never scrolls");
        for d in [Dir::Down, Dir::Right, Dir::Up, Dir::Left] {
            st.big_move(d);
            assert!(st.big_focus_target().is_some());
        }
        press(&mut st, &db, PadButton::B);
        assert_ne!(st.screen, Screen::MangaDetail);
    }
}

#[test]
fn a_long_title_and_a_long_description_keep_inside_their_lines() {
    let (_db, mut st) = sample(BigKind::Title);
    let left = st.bs_title_left().unwrap();
    assert_eq!((left.name_lines, left.desc_lines), (2, 2), "a long name takes two lines; with the resume note under the big button the room leaves two of description, with every gap kept");
    let g = title_geom_with_note(1280.0, 800.0, left.name_lines, left.desc_lines, true, true);
    // The library button still ends above the hints strip, with either split of the lines.
    assert!(g.library.y + g.library.h <= 736.0, "{:?}", g.library);
    // With no resume point nothing sits under the button and all three lines fit.
    for c in st.detail_chapters.iter_mut() {
        c.last_page_read = 0;
    }
    let left = st.bs_title_left().unwrap();
    assert_eq!((left.name_lines, left.desc_lines), (2, 3));
    let g = title_geom(1280.0, 800.0, 2, 3, true);
    assert!(g.library.y + g.library.h <= 736.0, "{:?}", g.library);
    let (_db, st) = one_chapter(false, true);
    assert_eq!(st.bs_title_left().unwrap().desc_lines, 0);
}

#[test]
fn the_hints_follow_what_is_highlighted() {
    let (db, mut st) = sample(BigKind::TitleAnime);
    let words = |st: &AppState| st.big_hints().iter().map(|(b, w)| format!("{b:?}:{w}")).collect::<Vec<_>>();
    assert!(words(&st).contains(&"A:Play".to_string()), "{:?}", words(&st));
    assert!(!words(&st).iter().any(|w| w.starts_with("X:")), "no X on the button");
    into_list(&mut st, &db);
    let w = words(&st);
    assert!(w.contains(&"A:Open".to_string()) && w.contains(&"X:Mark watched".to_string()) && w.contains(&"Y:Options".to_string()), "{w:?}");
    let (_db, st) = sample(BigKind::VersionsList);
    assert_eq!(st.big_hints().iter().map(|(b, _)| *b).collect::<Vec<_>>(), [PadButton::A, PadButton::B]);
    let _ = TORRENTIO_ANIME;
}

#[test]
fn the_two_columns_keep_their_own_moves() {
    let (db, mut st) = sample(BigKind::TitleAnime);
    assert_eq!(on(&mut st), PRIMARY_ID);
    // Up from Continue: nothing above it in its column.
    let before = st.big_focus_rect();
    assert!(!st.big_move(Dir::Up));
    assert_eq!((on(&mut st), st.big_focus_rect()), (PRIMARY_ID, before));
    assert!(!st.big_move(Dir::Left));
    // Down: the library button; and nothing below it, the list does not scroll by it.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert_eq!(on(&mut st), LIBRARY_ID);
    assert!(!st.big_move(Dir::Down));
    assert_eq!(st.big.scroll_to, 0.0);
    // Right from the library button: the row level with it; Left comes back to it.
    let from = st.big_focus_rect().unwrap();
    assert!(st.big_move(Dir::Right));
    let row = st.big_focus_rect().unwrap();
    assert!(row.x >= 528.0 && row.y < from.y + from.h && row.y + row.h > from.y, "level with the button: {row:?} vs {from:?}");
    assert!(!st.big_move(Dir::Right));
    assert!(st.big_move(Dir::Left));
    assert_eq!(on(&mut st), LIBRARY_ID);
    // From Continue the way back is Continue, even from a row at the top of the list.
    press(&mut st, &db, PadButton::Pad(Dir::Up));
    assert_eq!(on(&mut st), PRIMARY_ID);
    assert!(st.big_move(Dir::Right));
    for _ in 0..5 {
        assert!(st.big_move(Dir::Up) || true);
    }
    let top = st.big_focus_rect().unwrap();
    assert!(top.y < 250.0, "at the top of the list");
    assert!(st.big_move(Dir::Left));
    assert_eq!(on(&mut st), PRIMARY_ID);
}

#[test]
fn up_and_down_in_the_list_stay_in_the_list() {
    let (db, mut st) = sample(BigKind::Title);
    into_list(&mut st, &db);
    for _ in 0..30 {
        st.big_move(Dir::Up);
        st.big_step(10.0);
        assert!(on(&mut st) < PRIMARY_ID, "never jumps to a button");
    }
    assert_eq!(on(&mut st), st.title_rows()[0].id as u64);
    assert!(!st.big_move(Dir::Up), "the first row has nothing above it");
    let n = st.title_rows().len();
    for _ in 0..n + 5 {
        st.big_move(Dir::Down);
        st.big_step(10.0);
        assert!(on(&mut st) < PRIMARY_ID, "never jumps to a button");
    }
    assert_eq!(on(&mut st), st.title_rows()[n - 1].id as u64, "ends on the last chapter");
    assert!(!st.big_move(Dir::Down));
}

#[test]
fn a_short_list_is_still_reached_from_the_buttons() {
    let (_db, mut st) = one_chapter(false, true);
    assert!(st.big_move(Dir::Right), "no row is level with the button: the first one is taken");
    assert!(on(&mut st) < PRIMARY_ID);
    assert!(st.big_move(Dir::Left));
    assert_eq!(on(&mut st), PRIMARY_ID);
}

#[test]
fn the_library_button_ends_clear_of_the_hints_strip() {
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0), (1920.0, 1200.0)] {
        let s = big_setup(w, h);
        for kind in [BigKind::Title, BigKind::TitleAnime] {
            let (_db, st) = big_sample(kind, s).unwrap();
            let g = st.bs_title_geom();
            let strip_top = h - 64.0 * (h / 800.0);
            let gap = strip_top - (g.library.y + g.library.h);
            assert!(gap >= 20.0 * (h / 800.0) - 0.5, "{kind:?} at {w}x{h}: only {gap} between the library button and the strip");
        }
    }
}

#[test]
fn a_title_with_no_chapters_says_so_in_the_normal_apps_words() {
    let (db, mut st) = sample(BigKind::TitleNoChapters);
    assert_eq!(st.big_page(), Some(BigPage::Title));
    assert_eq!(st.title_body(), TitleBody::Content);
    // A pad cannot pull down, so big mode drops that half of the normal page's sentence.
    assert_eq!(st.bs_title_empty_words(), Some("No chapters yet."));
    assert!(st.title_empty_words().starts_with("No chapters yet."), "the normal page keeps its own words");
    // X checks again, as the normal page's refresh does, and the strip says so.
    assert!(st.big_hints().contains(&(PadButton::X, "Check again")), "{:?}", st.big_hints());
    st.take_cmds();
    press(&mut st, &db, PadButton::X);
    assert!(st.detail_loading, "X started the check");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })), "the chapters are asked for again");
    let (db, mut st) = sample(BigKind::TitleNoChapters);
    let _ = on(&mut st);
    // The head still counts: nothing read of nothing.
    assert_eq!(st.bs_title_head().count, "0 of 0 read");
    // No Continue or Start (the normal page has none either); the library button is lit.
    assert!(st.bs_title_left().unwrap().primary.is_none());
    assert_eq!(st.big_targets().iter().map(|t| t.id).collect::<Vec<_>>(), [LIBRARY_ID]);
    assert_eq!(on(&mut st), LIBRARY_ID);
    // A page that has chapters, or is still loading, has no such words.
    assert_eq!(sample(BigKind::Title).1.bs_title_empty_words(), None);
    assert_eq!(sample(BigKind::TitleLoading).1.bs_title_empty_words(), None);
    assert_eq!(sample(BigKind::TitleFailed).1.bs_title_empty_words(), None);
    assert!(!sample(BigKind::Title).1.big_hints().iter().any(|h| h.1 == "Check again"));
    // B still goes back.
    press(&mut st, &db, PadButton::B);
    assert_ne!(st.screen, Screen::MangaDetail);
}

#[test]
fn an_anime_with_no_episodes_says_episodes() {
    let (_db, mut st) = title_page(
        big_setup(1280.0, 800.0),
        &PageSpec { title: "A placeholder anime", description: "", anime: true, source_id: 5, in_library: false, chapters: 0 },
    );
    st.detail_loading = false;
    assert_eq!(st.bs_title_empty_words(), Some("No episodes yet."));
}

#[test]
fn chapters_arriving_after_the_page_opened_pull_the_highlight_to_the_main_action() {
    let (db, mut st) = sample(BigKind::TitleNoChapters);
    assert_eq!(on(&mut st), LIBRARY_ID, "with no chapters the library button is the only stop");
    let (_db2, full) = sample(BigKind::TitleAnime);
    st.detail_chapters = full.detail_chapters.clone();
    assert_eq!(on(&mut st), PRIMARY_ID, "the main action takes the highlight once it exists");
    // Once the person has moved, the highlight stays where they put it.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert_eq!(on(&mut st), LIBRARY_ID);
    st.detail_chapters.clear();
    st.detail_chapters = full.detail_chapters.clone();
    assert_eq!(on(&mut st), LIBRARY_ID);
}

#[test]
fn a_on_in_library_asks_first_and_only_the_red_remove_removes() {
    let (db, mut st) = sample(BigKind::TitleAnime);
    assert!(st.detail_manga.as_ref().unwrap().in_library);
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert_eq!(on(&mut st), LIBRARY_ID);
    press(&mut st, &db, PadButton::A);
    assert!(st.detail_manga.as_ref().unwrap().in_library, "A alone removes nothing");
    let d = st.history_dialog.as_ref().expect("the shared alert asks");
    assert_eq!(d.go, "Remove");
    assert!(st.modal_open());
    // B (Cancel) leaves the title in the library.
    press(&mut st, &db, PadButton::B);
    assert!(st.history_dialog.is_none() && st.detail_manga.as_ref().unwrap().in_library);
    // A, then the red button.
    press(&mut st, &db, PadButton::A);
    let (_, [_cancel, remove]) = st.history_dialog_rects().expect("the alert is up");
    let first = on(&mut st);
    assert_eq!(st.big_targets().iter().position(|t| t.id == first), Some(0), "the highlight is inside the alert");
    let t = st.big_targets().into_iter().find(|t| t.rect.x == remove.x && t.rect.y == remove.y).expect("Remove is a stop");
    st.big.focus = Some(t.id);
    st.big.focus_rect = t.rect;
    press(&mut st, &db, PadButton::A);
    assert!(st.history_dialog.is_none());
    assert!(!st.detail_manga.as_ref().unwrap().in_library, "the red Remove removes");
    // Adding needs no question.
    st.big.focus = Some(LIBRARY_ID);
    let lib = st.bs_title_geom().library;
    st.big.focus_rect = lib;
    press(&mut st, &db, PadButton::A);
    assert!(st.history_dialog.is_none() && st.detail_manga.as_ref().unwrap().in_library);
}
