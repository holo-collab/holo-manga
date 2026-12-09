//! A title's tracking sheet, its pickers and the search, drawn by the real screen code in both
//! looks, dark and light, on phones 360 and 390 dp wide and on a computer window:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_sheet_screen`. With
//! `TRK_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>-<w>x<h>.rgba`).
//! The measuring of the sheet and the search is done by `panel_spacing_tests`.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, TrackerAccount};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Scene {
    TitleOut,
    TitleIn,
    SheetManga,
    SheetAnime,
    BlockMenu,
    StatusList,
    ProgressPrompt,
    ScorePrompt,
    ScoreList,
    DateChoices,
    DateChoicesAnime,
    RemoveAlert,
    SearchResults,
    SearchNone,
    SearchFailed,
    FourSites,
    AnimeAllSites,
    KitsuSimpleList,
    KitsuRegularList,
    MangaUpdatesScoreBox,
    HostedSheet,
    HostedUnlinked,
    HostedMenu,
    HostedRemoveAlert,
}

pub(crate) const SCENES: [(Scene, &str); 24] = [
    (Scene::TitleOut, "title-signed-out"),
    (Scene::TitleIn, "title-signed-in"),
    (Scene::SheetManga, "sheet-manga"),
    (Scene::SheetAnime, "sheet-anime"),
    (Scene::BlockMenu, "block-menu"),
    (Scene::StatusList, "status-list"),
    (Scene::ProgressPrompt, "progress-entry"),
    (Scene::ScorePrompt, "score-entry-100"),
    (Scene::ScoreList, "score-list"),
    (Scene::DateChoices, "date-choices"),
    (Scene::DateChoicesAnime, "date-choices-anime"),
    (Scene::RemoveAlert, "remove-alert"),
    (Scene::SearchResults, "search-results"),
    (Scene::SearchNone, "search-none"),
    (Scene::SearchFailed, "search-failed"),
    (Scene::FourSites, "sheet-four-sites"),
    (Scene::AnimeAllSites, "sheet-anime-all-sites"),
    (Scene::KitsuSimpleList, "score-list-kitsu-simple"),
    (Scene::KitsuRegularList, "score-list-kitsu-regular"),
    (Scene::MangaUpdatesScoreBox, "score-entry-mangaupdates"),
    (Scene::HostedSheet, "sheet-komga"),
    (Scene::HostedUnlinked, "sheet-komga-unlinked"),
    (Scene::HostedMenu, "block-menu-komga"),
    (Scene::HostedRemoveAlert, "remove-alert-komga"),
];

/// (name, width px, height px, density, computer)
pub(crate) const SIZES: [(&str, f32, f32, f32, bool); 3] = [("p360", 720.0, 1560.0, 2.0, false), ("p390", 780.0, 1688.0, 2.0, false), ("desk", 2560.0, 1640.0, 2.0, true)];

pub(crate) fn link(tracker: i32, title: &str) -> manga_core::model::TrackLink {
    manga_core::model::TrackLink {
        tracker_id: tracker,
        remote_id: 1001,
        title: title.into(),
        last_chapter_read: 42.0,
        total_chapters: 120,
        status: 1,
        score: 80.0,
        start_date: 1_741_737_600_000,
        tracking_url: "https://anilist.co/manga/1001".into(),
        ..Default::default()
    }
}

/// A title page (a long name, eight chapters) with the accounts and links a scene needs.
pub(crate) fn title_state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), anime: bool, signed_in: bool) -> (MangaDb, AppState) {
    let (db, mut st) = crate::settings_screen_tests::base(dark, look);
    st.density = size.3;
    st.width = size.1;
    st.height = size.2;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.select_tip_seen = true;
    if size.4 {
        st.desktop = true;
        st.top_ins = 0.0;
        st.set_window_width(size.1);
    } else {
        st.top_ins = 24.0 * size.3;
        st.bot_ins = 16.0 * size.3;
    }
    st.clock_ms = 1_720_000_000_000;
    let name = if anime { "Sousou no Frieren: Beyond Journey's End (Season 2)" } else { "Sousou no Frieren: Beyond Journey's End" };
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: name.into(), description: "An elf mage outlives her party.".into(), in_library: true, kind: i32::from(anime), ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=8).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), kind: i32::from(anime), ..Default::default() }];
    if signed_in {
        st.tracking.accounts.push(TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
        st.tracking.accounts.push(TrackerAccount { tracker: 1, name: "Holo Tester".into(), expired: false });
        let _ = db.set_tracks(m.id, &[link(2, "Sousou no Frieren: Beyond Journey's End")]);
    }
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    (db, st)
}

pub(crate) fn tap(st: &mut AppState, db: &MangaDb, r: manga_draw::Rect) {
    // A computer's page stands right of the side panel: the touch is in window places.
    let (x, y) = (r.x + r.w * 0.5 + st.side_frame(), r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// Opens the sheet the way a person does: More, then the Tracking row.
pub(crate) fn open_more(st: &mut AppState, db: &MangaDb) {
    // Both looks have the same page: the More button is the header's last round control.
    let b = st.header_rects().boxes[usize::from(st.desktop)];
    tap(st, db, b);
}

pub(crate) fn open_sheet(st: &mut AppState, db: &MangaDb) {
    let button = st.title_tracking_button().expect("the Tracking button");
    tap(st, db, button);
}

/// Taps the sheet's row with this name (the sheet is scrolled to show it first).
pub(crate) fn tap_named(st: &mut AppState, db: &MangaDb, name: &str) {
    let i = st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("row {name}"));
    let l = st.tracking_sheet_layout().unwrap().1;
    st.tracking_scroll_by(i as f32 * l.row_h - st.tracking_scroll());
    let r = st.tracking_row_rect(i).unwrap();
    tap(st, db, r);
}

/// Taps a line of the open list by its words.
pub(crate) fn tap_line(st: &mut AppState, db: &MangaDb, word: &str) {
    let (labels, _) = st.choice_options(st.choice_menu.expect("a list is open").0);
    let i = labels.iter().position(|l| l == word).unwrap_or_else(|| panic!("{word}"));
    // A long list scrolls: bring the line into its box first.
    for _ in 0..30 {
        let (b, r) = (st.choice_rect().unwrap(), st.choice_rows()[i].0);
        if r.y >= b.y - 0.5 && r.y + r.h <= b.y + b.h + 0.5 {
            break;
        }
        st.choice_scroll_by(if r.y < b.y { r.y - b.y } else { r.y + r.h - b.y - b.h });
    }
    let r = st.choice_rows()[i].0;
    tap(st, db, r);
}

/// The four Stage 3 sites signed in with links (only `only`'s when given), on a title page.
fn stage_three_state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), anime: bool, only: Option<i32>) -> (MangaDb, AppState) {
    let (db, mut st) = title_state(look, dark, size, anime, false);
    st.tracking.usable = vec![2, 1, 3, 7, 4, 5];
    for t in [2, 1, 3, 7, 4, 5] {
        st.tracking.accounts.push(TrackerAccount { tracker: t, name: "Holo Tester".into(), expired: false });
    }
    let name = if anime { "Sousou no Frieren: Beyond Journey's End (Season 2)" } else { "Sousou no Frieren: Beyond Journey's End" };
    let mut links = Vec::new();
    for (t, status, score) in [(2, 1, 80.0), (3, 1, 14.0), (7, 0, 7.5), (4, 1, 8.0), (5, 3, 8.0)] {
        if only.is_none_or(|o| o == t) {
            links.push(manga_core::model::TrackLink { status, score, ..link(t, name) });
        }
    }
    let m = st.detail_manga.clone().unwrap();
    let _ = db.set_tracks(m.id, &links);
    st.cmds.clear();
    (db, st)
}

/// A title from a Komga source with the switch on, linked or not.
fn hosted_state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), linked: bool) -> (MangaDb, AppState) {
    let (db, mut st) = title_state(look, dark, size, false, false);
    st.sources = vec![SourceInfo { id: 5, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://komga.local:25600".into(), ..Default::default() }];
    st.tracking.accounts.push(TrackerAccount { tracker: 6, name: String::new(), expired: false });
    if linked {
        let m = st.detail_manga.clone().unwrap();
        let l = manga_core::model::TrackLink { tracker_id: 6, remote_id: 0, title: "Sousou no Frieren: Beyond Journey's End".into(), last_chapter_read: 4.0, total_chapters: 8, status: 2, tracking_url: "http://komga.local:25600/api/v1/series/0A1".into(), ..Default::default() };
        let _ = db.set_tracks(m.id, &[l]);
    }
    st.cmds.clear();
    (db, st)
}

fn state(look: Look, dark: bool, size: (&str, f32, f32, f32, bool), scene: Scene) -> (MangaDb, AppState) {
    if matches!(scene, Scene::HostedSheet | Scene::HostedUnlinked | Scene::HostedMenu | Scene::HostedRemoveAlert) {
        let (db, mut st) = hosted_state(look, dark, size, scene != Scene::HostedUnlinked);
        open_sheet(&mut st, &db);
        if matches!(scene, Scene::HostedMenu | Scene::HostedRemoveAlert) {
            let dots = st.tracking_dots_rect().unwrap();
            tap(&mut st, &db, dots);
        }
        if scene == Scene::HostedRemoveAlert {
            tap_line(&mut st, &db, "Remove");
        }
        st.cmds.clear();
        return (db, st);
    }
    if matches!(scene, Scene::FourSites | Scene::AnimeAllSites | Scene::KitsuSimpleList | Scene::KitsuRegularList | Scene::MangaUpdatesScoreBox) {
        let only = match scene {
            Scene::KitsuSimpleList | Scene::KitsuRegularList => Some(3),
            Scene::MangaUpdatesScoreBox => Some(7),
            _ => None,
        };
        let (db, mut st) = stage_three_state(look, dark, size, scene == Scene::AnimeAllSites, only);
        if scene == Scene::KitsuSimpleList {
            let _ = db.set_setting("tracking_score_3", "KitsuSimple");
        }
        if scene == Scene::KitsuRegularList {
            let _ = db.set_setting("tracking_score_3", "KitsuRegular");
        }
        open_sheet(&mut st, &db);
        if !matches!(scene, Scene::FourSites | Scene::AnimeAllSites) {
            tap_named(&mut st, &db, if only == Some(3) { "Kitsu" } else { "MangaUpdates" });
            tap_named(&mut st, &db, "Score");
            st.sync_prompt();
        }
        st.cmds.clear();
        return (db, st);
    }
    let (db, mut st) = title_state(look, dark, size, matches!(scene, Scene::SheetAnime | Scene::DateChoicesAnime), scene != Scene::TitleOut);
    if matches!(scene, Scene::DateChoices | Scene::DateChoicesAnime) {
        let m = st.detail_manga.clone().unwrap();
        let ch = db.list_chapters(m.id).unwrap()[0].id;
        let _ = db.restore_history(ch, m.id, 1_741_737_600_000);
    }
    if scene == Scene::ScorePrompt {
        let _ = db.set_setting("tracking_score_2", "Point100");
    }
    match scene {
        Scene::FourSites | Scene::AnimeAllSites | Scene::KitsuSimpleList | Scene::KitsuRegularList | Scene::MangaUpdatesScoreBox => {}
        Scene::HostedSheet | Scene::HostedUnlinked | Scene::HostedMenu | Scene::HostedRemoveAlert => {}
        Scene::TitleOut => {}
        Scene::TitleIn => open_more(&mut st, &db),
        Scene::SheetManga | Scene::SheetAnime => open_sheet(&mut st, &db),
        Scene::BlockMenu => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            let dots = st.tracking_dots_rect().unwrap();
            tap(&mut st, &db, dots);
        }
        Scene::StatusList => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            tap_named(&mut st, &db, "Status");
        }
        Scene::ProgressPrompt => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            tap_named(&mut st, &db, "Chapters");
            st.sync_prompt();
        }
        Scene::ScorePrompt => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            tap_named(&mut st, &db, "Score");
            st.sync_prompt();
        }
        Scene::ScoreList => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            tap_named(&mut st, &db, "Score");
        }
        Scene::DateChoices | Scene::DateChoicesAnime => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            tap_named(&mut st, &db, "Started");
        }
        Scene::SearchResults | Scene::SearchNone | Scene::SearchFailed => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "MyAnimeList");
            st.sample_search_answer(match scene {
                Scene::SearchResults => 0,
                Scene::SearchNone => 1,
                _ => 2,
            });
        }
        Scene::RemoveAlert => {
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "AniList");
            let dots = st.tracking_dots_rect().unwrap();
            tap(&mut st, &db, dots);
            tap_line(&mut st, &db, "Remove");
        }
    }
    st.cmds.clear();
    (db, st)
}

pub(crate) fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32), Vec<Instance>) {
    let mut batch = Batch::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    (gl.capture(size), size, batch.instances().to_vec())
}

pub(crate) fn save(name: &str, px: &[u8], size: (u32, u32)) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("TRK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
    }
}

pub(crate) fn words(inst: &[Instance]) -> usize {
    inst.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0).count()
}

/// Every scene, every look and theme, both phone widths and a computer.
#[test]
fn the_title_page_and_the_sheet_draw_in_both_looks_themes_and_sizes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for dark in [true, false] {
            for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
                if look == Look::Classic && !dark {
                    continue;
                }
                for (scene, name) in SCENES {
                    // A computer asks its typed questions in its own dialog, not drawn here.
                    if size.4 && matches!(scene, Scene::ProgressPrompt | Scene::ScorePrompt | Scene::MangaUpdatesScoreBox) {
                        continue;
                    }
                    let tag = format!("{name}-{}-{l}-{}", size.0, if dark { "dark" } else { "light" });
                    let (_db, mut st) = state(look, dark, size, scene);
                    let (px, sz, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                    save(&tag, &px, sz);
                    assert!(words(&inst) > 8, "{tag}: words are drawn");
                    assert!(!st.needs_scroll_frame() || scene == Scene::TitleOut, "{tag}: it rests");
                    assert_eq!(st.modal_shape().is_some(), scene != Scene::TitleOut, "{tag}");
                }
            }
        }
    }
}

/// The sheet's rows are built once; frames at rest build nothing more and ask for no frames.
#[test]
fn a_settled_sheet_asks_for_no_frames_and_keeps_its_rows() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = state(look, true, SIZES[1], Scene::SheetManga);
        let _ = shot(&gl, &mut r, &mut pages, &mut st);
        let before = st.tracking_panel().unwrap();
        let mut batch = Batch::new();
        manga_platform::render::settle_frames(10, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
        assert!(std::rc::Rc::ptr_eq(&before, &st.tracking_panel().unwrap()), "{look:?}: the rows are the same ones");
        assert!(!st.needs_scroll_frame(), "{look:?}: at rest");
    }
}

/// Search results carry their covers: each cover sits inside its row and the words stand to its
/// right; each cover is asked for once, through the cover path, and nothing is asked at rest.
#[test]
fn search_rows_with_covers_keep_the_list_rules() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        for size in [SIZES[0], SIZES[2]] {
            let (db, mut st) = title_state(look, true, size, false, true);
            open_sheet(&mut st, &db);
            tap_named(&mut st, &db, "MyAnimeList");
            st.sample_search_answer(0);
            let (_, _, inst) = shot(&gl, &mut r, &mut pages, &mut st);
            let d = st.density;
            let l = st.tracking_sheet_layout().unwrap().1;
            let side = 44.0 * d;
            let squares: Vec<(usize, &Instance)> = inst.iter().enumerate().filter(|(_, i)| i.color[3] > 0.0 && (i.rect[2] - side).abs() < 0.6 && (i.rect[3] - side).abs() < 0.6 && i.rect[1] + i.rect[3] * 0.5 > l.list.y).collect();
            assert!(squares.len() >= 3, "{look:?} {}: covers are drawn ({})", size.0, squares.len());
            for (at, c) in &squares {
                let (x, y, w, h) = (c.rect[0], c.rect[1], c.rect[2], c.rect[3]);
                assert!(x >= l.panel.x && x + w <= l.panel.x + l.panel.w && y >= l.list.y - 0.5 && y + h <= l.list.y + l.list.h + 0.5, "{look:?} {}: cover inside the list", size.0);
                let row_top = y - (l.row_h - h) * 0.5;
                for g in inst.iter().skip(*at).filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[1] >= row_top && i.rect[1] + i.rect[3] <= row_top + l.row_h) {
                    assert!(g.rect[0] < l.panel.x || g.rect[0] >= x + w - 0.5, "{look:?} {}: words stand right of the cover", size.0);
                }
            }
            let asks: Vec<String> = st.take_cmds().into_iter().filter_map(|c| if let manga_core::ui::AppCmd::FetchCoverImage { source_id, cover_key, .. } = c { assert_eq!(source_id, manga_core::model::TRACKER_COVERS_SOURCE_ID); Some(cover_key) } else { None }).collect();
            let mut once = asks.clone();
            once.sort();
            once.dedup();
            assert_eq!(asks.len(), once.len(), "{look:?} {}: each cover asked for once", size.0);
            assert_eq!(asks.len(), 6, "{look:?} {}", size.0);
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            assert!(!st.take_cmds().iter().any(|c| matches!(c, manga_core::ui::AppCmd::FetchCoverImage { .. })), "nothing is asked again");
        }
    }
}

/// A list opened from the sheet stands under the sheet's title bar and above the end of the
/// screen, on every phone and on a computer, in both looks; and no line in it cuts a number or
/// a date. The short phone is 360 dp by 640.
#[test]
fn lists_from_the_sheet_stay_under_its_title_bar_and_cut_no_number_or_date() {
    use crate::palette::{palette, Role};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let sizes = [SIZES[0], SIZES[1], SIZES[2], ("short", 720.0, 1280.0, 2.0, false)];
    for size in sizes {
        for look in [Look::Modern, Look::Classic] {
            for scene in [Scene::StatusList, Scene::ScoreList, Scene::DateChoices, Scene::DateChoicesAnime, Scene::KitsuSimpleList, Scene::KitsuRegularList] {
                let tag = format!("{scene:?} {} {look:?}", size.0);
                let (_db, mut st) = state(look, true, size, scene);
                let (px, sz, _) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("list-{}-{}-{look:?}", format!("{scene:?}").to_lowercase(), size.0), &px, sz);
                let (b, l) = (st.choice_rect().expect("a list is open"), st.tracking_sheet_layout().unwrap().1);
                let d = st.density;
                assert!(b.y >= l.list.y - 0.5, "{tag}: the list runs up over the sheet's title bar ({} < {})", b.y, l.list.y);
                assert!(b.y + b.h <= st.height - st.bot_ins + 0.5, "{tag}: the list runs past the end of the screen");
                assert!(b.x >= 0.0 && b.x + b.w <= st.window_w().max(st.width), "{tag}: the list is inside the width");
                let pal = palette(&st);
                let (labels, _) = st.choice_options(st.choice_menu.unwrap().0);
                let room = b.w - 60.0 * d;
                for label in &labels {
                    let w = r.measure(label, pal.px(Role::RowTitle, d), 4000.0 * d, pal.weight(Role::RowTitle));
                    assert!(w <= room, "{tag}: \"{label}\" is cut ({w} wide in {room})");
                }
                if matches!(scene, Scene::ScoreList | Scene::KitsuSimpleList | Scene::KitsuRegularList) {
                    assert!(st.choice_rect().unwrap().h <= l.panel.h, "{tag}: not taller than the sheet");
                }
            }
        }
    }
}

/// Both sites linked, the sheet open: at the start and at the end of its scroll, every row that
/// shows stands whole inside the list, none partly under the sheet's title bar.
#[test]
fn no_row_of_the_sheet_is_partly_under_its_title_bar_at_the_start_or_the_end() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let sizes = [SIZES[0], SIZES[1], SIZES[2], ("tall", 720.0, 1800.0, 2.0, false), ("short", 720.0, 1280.0, 2.0, false)];
    for size in sizes {
        for look in [Look::Modern, Look::Classic] {
            for (anime, four) in [(false, false), (true, false), (false, true), (true, true)] {
                let (db, mut st) = if four {
                    stage_three_state(look, true, size, anime, None)
                } else {
                    let (db, st) = title_state(look, true, size, anime, true);
                    let m = st.detail_manga.clone().unwrap();
                    let _ = db.set_tracks(m.id, &[link(2, "Sousou no Frieren"), link(1, "Sousou no Frieren")]);
                    (db, st)
                };
                open_sheet(&mut st, &db);
                let n = st.tracking_panel().unwrap().rows.len();
                for (pos, end) in [("start", false), ("mid", false), ("end", true)] {
                    if pos == "mid" && !four {
                        continue;
                    }
                    let tag = format!("{} {look:?} anime={anime} four={four} {pos}", size.0);
                    let l = st.tracking_sheet_layout().unwrap().1;
                    let to = match pos {
                        "end" => st.tracking_max_scroll(),
                        "mid" => ((st.tracking_max_scroll() * 0.5) / l.row_h).round() * l.row_h,
                        _ => 0.0,
                    };
                    let by = to - st.tracking_scroll();
                    st.tracking_scroll_by(by);
                    let (px, sz, _) = shot(&gl, &mut r, &mut pages, &mut st);
                    save(&format!("sheet2-{}-{look:?}-{}{}-{}", size.0, if anime { "anime" } else { "manga" }, if four { "-four" } else { "" }, pos), &px, sz);
                    for i in 0..n {
                        let rr = st.tracking_row_rect(i).unwrap();
                        let (top, bottom) = (rr.y, rr.y + rr.h);
                        let shows = bottom > l.list.y + 0.5 && top < l.list.y + l.list.h - 0.5;
                        // None may start under the bar, at the start or at the end of the scroll.
                        assert!(!shows || top >= l.list.y - 0.5, "{tag}: row {i} is partly under the title bar ({top}..{bottom}, the list starts at {})", l.list.y);
                        if end {
                            assert!(!shows || bottom <= l.list.y + l.list.h + 0.5, "{tag}: row {i} runs past the end of the list at the end of the scroll");
                        }
                    }
                    if pos == "start" {
                        assert!(st.tracking_row_rect(0).unwrap().y >= l.list.y - 0.5, "{tag}: the first row starts under the bar");
                    }
                }
            }
        }
    }
}

/// The title page's button row at the phone widths and on a computer, in both looks, signed in
/// and out, manga and anime, in the library and not: the words of every button fit whole inside it
/// (icon, gap and a few dp at each side), the buttons stand in one row with the standard gaps on a
/// phone, and signed out there are two buttons and nothing else. Pictures go to TRK_SHOTS.
#[test]
fn the_title_pages_button_row_fits_its_words_in_one_row_in_both_looks() {
    use crate::palette::{palette, Role};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let sizes = [("p320", 640.0, 1400.0, 2.0, false), SIZES[0], SIZES[1], ("tall", 720.0, 1800.0, 2.0, false), SIZES[2]];
    for size in sizes {
        for (look, dark, l) in [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
            for anime in [false, true] {
                for in_library in [true, false] {
                    for signed_in in [true, false] {
                        let tag = format!("{} {l} anime={anime} lib={in_library} in={signed_in}", size.0);
                        let (db, mut st) = title_state(look, dark, size, anime, signed_in);
                        if !in_library {
                            let mut m = st.detail_manga.clone().unwrap();
                            m.in_library = false;
                            let _ = db.upsert_manga(&m);
                            st.detail_manga = Some(m);
                        }
                        let (px, sz, _) = shot(&gl, &mut r, &mut pages, &mut st);
                        save(&format!("buttons-{}-{l}-{}-{}-{}", size.0, if anime { "anime" } else { "manga" }, if in_library { "in" } else { "add" }, if signed_in { "signed-in" } else { "signed-out" }), &px, sz);
                        let (f, d, pal) = (st.title_flow(), st.density, palette(&st));
                        let (em, weight) = (pal.px(Role::Button, d), pal.weight(Role::Button));
                        let mut fits = |rect: manga_draw::Rect, label: &str, what: &str| {
                            let w = if label.is_empty() { 0.0 } else { r.measure(label, em, 4000.0 * d, weight) };
                            let need = 2.0 * 4.0 * d + 20.0 * d + if label.is_empty() { 0.0 } else { 6.0 * d + w };
                            assert!(need <= rect.w + 0.5, "{tag}: {what} \"{label}\" needs {need} in {}", rect.w);
                        };
                        fits(f.library, st.title_library_label(), "In library");
                        fits(f.download, "Download", "Download");
                        if !signed_in {
                            assert_eq!(f.third.w, 0.0, "{tag}: signed out there is no third button");
                            continue;
                        }
                        let (full, short) = st.title_tracking_words();
                        fits(f.third, if f.third_short { &short } else { &full }, "Tracking");
                        // A 320 dp phone is too narrow for three buttons: Tracking takes a row of its own under the two.
                        if !size.4 && size.0 != "p320" {
                            assert!(f.library.y == f.download.y && f.download.y == f.third.y, "{tag}: one row");
                            assert!(f.library.x + f.library.w + 11.9 * d <= f.download.x && f.download.x + f.download.w + 11.9 * d <= f.third.x, "{tag}: standard gaps");
                        }
                        let right = f.third.x + f.third.w;
                        assert!(right <= st.width - 16.0 * d + 0.5, "{tag}: the row stays inside the page");
                    }
                }
            }
        }
    }
}
