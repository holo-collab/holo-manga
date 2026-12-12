//! The phone Library drawn by the real screen code on a 390 dp wide page at 2x (780 by 1688,
//! the size of the mockup boards), with covers painted like the boards' ones: `VK_DRIVER_FILES=...
//! cargo test -p manga-ui --features wgpu`. With `LIBRARY_SHOTS=/path/prefix` each state is
//! saved as raw RGBA (`prefix-<name>.rgba`) for a side-by-side look against its board.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, ThemeMode};
use manga_core::ui::{AppState, LibrarySync, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;

const NAMES: [&str; 21] = [
    "Kaiju No. 8", "Blue Lock", "Spy x Family", "Sakamoto Days", "Frieren: Beyond Journey's End", "Dandadan", "Oshi no Ko", "Haikyu!!", "Witch Hat Atelier", "Chainsaw Man", "One Piece",
    "Blue Period", "Mashle: Magic and Muscles", "Vinland Saga", "Mob Psycho 100", "Dorohedoro", "Monster", "Pluto", "Hirayasumi", "Look Back", "Dungeon Meshi",
];
/// The boards' cover colours: base, lower band, upper block.
const COLS: [(u32, u32, u32); 6] =
    [(0x2F5F6F, 0x24495A, 0x6FA8B8), (0x7A5A4A, 0x5E4538, 0xC9A48C), (0x4A5A8A, 0x3A476E, 0x9AA8D8), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872)];
/// Unread counts like the board's.
const UNREAD: [(usize, i32); 6] = [(0, 3), (2, 14), (3, 1), (5, 21), (7, 4), (9, 197)];

fn cover_pixels(i: usize) -> Vec<u8> {
    let (w, h) = (256usize, 256usize);
    let (base, band, block) = COLS[i % COLS.len()];
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
            let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    px
}

pub(crate) fn state(n: usize, dark: bool, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for (i, name) in NAMES.iter().enumerate().take(n) {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: (*name).into(), in_library: true, ..Default::default() }).unwrap();
        let unread = UNREAD.iter().find(|(k, _)| *k == i).map_or(0, |(_, c)| *c);
        // Frieren has read up to Chapter 105 and is part way through 106.
        let n = if i == 4 { 7 } else { unread.max(1) };
        let chs: Vec<ChapterItem> = (0..n).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {}", 100 + c), chapter_number: c as f32, read: unread == 0 && c != 6, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(D);
    st.load_from_db(&db);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.categories = vec![
        manga_core::model::Category { id: 11, name: "Reading".into(), sort_order: 1 },
        manga_core::model::Category { id: 12, name: "Plan to read".into(), sort_order: 2 },
        manga_core::model::Category { id: 13, name: "Finished".into(), sort_order: 3 },
        manga_core::model::Category { id: 14, name: "On hold".into(), sort_order: 4 },
    ];
    st.settings.show_category_tabs = true;
    st.sources = vec![manga_core::model::SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

/// Loads the database again (the continue card, the chips) and puts the test's settings back.
pub(crate) fn reload(st: &mut AppState, db: &MangaDb, dark: bool) {
    st.load_from_db(db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.settings.show_category_tabs = true;
}

pub(crate) fn paint_covers(gl: &Gl, r: &mut Renderer, st: &AppState) {
    for (i, m) in st.library.iter().enumerate() {
        let name = NAMES.iter().position(|n| *n == m.title).unwrap_or(i);
        r.icon(gl, &m.cover_key(), &cover_pixels(name), 256, 256);
    }
}

/// Draws the state until its words are all in, and returns the picture.
fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("LIBRARY_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn hold(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.tick_taps(manga_core::ui::LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, manga_core::ui::LONG_PRESS_MS + 20, db);
}

fn centre(r: manga_draw::Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

#[test]
fn the_phone_library_in_each_of_the_boards_states() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        // Main: Continue card, chips, covers with the board's badges.
        let (db, mut st) = state(21, dark, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        let m = db.get_manga_by_source_url(5, "/m/4").unwrap().unwrap();
        let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 106").unwrap();
        db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
        for name in ["Reading", "Plan to read", "Finished", "On hold"] {
            db.add_category(name).unwrap();
        }
        reload(&mut st, &db, dark);
        let top = shot(&gl, &mut r, &mut pages, &mut st);
        assert!(top.iter().any(|&b| b != 0));
        save(&format!("main-{suffix}"), &top);

        // Scrolled: the page under the header, the bar shrunk.
        st.scroll_y = 90.0 * D + 16.0 * 3.0 * D + 600.0;
        st.max_scroll = 9000.0;
        st.bar_mini = true;
        let scrolled = shot(&gl, &mut r, &mut pages, &mut st);
        assert_ne!(top, scrolled);
        save(&format!("scrolled-{suffix}"), &scrolled);
        st.scroll_y = 0.0;
        st.bar_mini = false;

        // Checking: the pill over the bar.
        st.lib_sync = Some(LibrarySync { total: 386, done: 120, ..Default::default() });
        save(&format!("refresh-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.lib_sync = None;

        // Hold a cover: the menu.
        let cover = st.grid_card_rect(0, st.library_grid_top(), false);
        let (x, y) = centre(cover);
        hold(&mut st, &db, x, y);
        assert!(st.cover_menu.is_some());
        save(&format!("covermenu-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut st));
        // Select, and pick more.
        let sel = st.cover_menu_layout().unwrap().items[1].0;
        let (sx, sy) = centre(sel);
        st.on_touch(0, sx, sy, 0, &db);
        st.on_touch(2, sx, sy, 30, &db);
        for i in [2usize, 3, 4] {
            let (x, y) = centre(st.grid_card_rect(i, st.library_grid_top(), false));
            st.on_touch(0, x, y, 0, &db);
            st.on_touch(2, x, y, 30, &db);
        }
        assert_eq!(st.selected_titles_count(), 4);
        st.scroll_y = 160.0 * D;
        st.max_scroll = 9000.0;
        save(&format!("select-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.handle_back(&db);

        // Filtered: notes and the dot.
        let (_db2, mut f) = state(9, dark, Look::Modern);
        paint_covers(&gl, &mut r, &f);
        f.library_filter.unread_only = true;
        f.settings.incognito_mode = true;
        f.settings.downloaded_only = true;
        f.downloaded_manga_ids = f.library.iter().map(|m| m.id).collect();
        f.categories = db.list_categories().unwrap();
        save(&format!("filtered-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut f));

        // Empty.
        let (_db3, mut e) = state(0, dark, Look::Modern);
        e.categories.clear();
        save(&format!("empty-{suffix}"), &shot(&gl, &mut r, &mut pages, &mut e));
    }
    // Classic: the header without refresh, and the pill square.
    let (_db, mut c) = state(21, true, Look::Classic);
    paint_covers(&gl, &mut r, &c);
    c.lib_sync = Some(LibrarySync { total: 386, done: 120, ..Default::default() });
    save("classic-refresh", &shot(&gl, &mut r, &mut pages, &mut c));
}

/// The chips must be on screen where the page's layout has them, which is also where a tap on
/// one lands. A chip's fill differs from the page colour, so a pixel just inside the top of the
/// pill (clear of its words) must not be the page colour, and a pixel in the gap beside the
/// first chip must be.
fn chips_show_where_the_page_has_them(px: &[u8], st: &AppState, what: &str) {
    let want = st.library_flow_layout().unwrap().chips.unwrap();
    let hit = st.cat_tab_hits.iter().find(|h| h.w > 0.0).copied().unwrap();
    let at = |x: f32, y: f32| {
        let i = (y as usize * W as usize + x as usize) * 4;
        [px[i], px[i + 1], px[i + 2]]
    };
    let gap = at(hit.x - 4.0 * D, want.y + want.h * 0.5);
    let pill = at(hit.x + hit.w * 0.5, want.y + 3.0 * D);
    assert_ne!(pill, gap, "{what}: no chip is drawn at y {} where the page has them", want.y);
    // And none in the status bar, where the bug drew them.
    let top = at(hit.x + hit.w * 0.5, 3.0 * D);
    assert_eq!(top, at(hit.x - 4.0 * D, 3.0 * D), "{what}: a chip is drawn at the top of the screen");
}

#[test]
fn the_chips_are_drawn_where_the_page_has_them_and_where_a_tap_lands() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let (_db, mut st) = state(21, dark, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        st.max_scroll = 9000.0;
        // The steps a person takes: open it, scroll a little, come back, scroll right back.
        for scroll in [0.0, 8.0 * D, 0.0, 14.0 * D, 0.0] {
            st.scroll_y = scroll;
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            chips_show_where_the_page_has_them(&px, &st, &format!("scroll {scroll}, dark {dark}"));
        }
    }
}

#[test]
fn a_pull_draws_the_spinner_in_the_gap_and_a_page_at_rest_draws_none() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = state(21, true, look);
        paint_covers(&gl, &mut r, &st);
        let at = |px: &[u8], x: f32, y: f32| {
            let i = (y as usize * W as usize + x as usize) * 4;
            [px[i], px[i + 1], px[i + 2]]
        };
        let rest = shot(&gl, &mut r, &mut pages, &mut st);
        // Pulled down 80 dp (past the threshold): the ring is solid in the gap above the page.
        st.scroll_y = -80.0 * D;
        let pulled = shot(&gl, &mut r, &mut pages, &mut st);
        let (cx, cy) = (st.content_left() + st.content_width() * 0.5, st.pull_gap_top() + 40.0 * D);
        // A lit dot of the ring, straight above the centre.
        let dot = (cx, cy - 9.0 * D);
        assert_eq!(st.pull_fill(), 1.0);
        assert_ne!(at(&pulled, dot.0, dot.1), at(&rest, dot.0, dot.1), "{look:?}: no spinner in the gap");
        save(&format!("pull-{look:?}"), &pulled);
        // Back at rest: the same picture as before, nothing left behind.
        st.scroll_y = 0.0;
        assert_eq!(shot(&gl, &mut r, &mut pages, &mut st), rest, "{look:?}");
    }
}

/// The colour of one pixel of a captured frame.
fn px_at(px: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

#[test]
fn the_manga_anime_control_fades_away_whole_with_nothing_left_behind() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let suffix = if dark { "dark" } else { "light" };
        let (_db, mut st) = state(21, dark, Look::Modern);
        // Without the category row: its chips are glass now and cast their own faint shadow up
        // into the margin this test reads, which would be taken for a ghost of the control.
        st.settings.show_category_tabs = false;
        paint_covers(&gl, &mut r, &st);
        st.max_scroll = 9000.0;
        for dp in [0.0f32, 4.0, 8.0, 12.0, 16.0, 20.0] {
            st.scroll_y = dp * D;
            st.bar_mini = dp >= 6.0;
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("fade-{suffix}-{}", dp as i32), &px);
            if st.top_fade().switch > 0.0 {
                continue;
            }
            // Gone: the control's place, and the soft shadow under its thumb, is plain page.
            let ctl = st.media_switch_rect();
            let (x0, x1) = (ctl.x as u32 + 4, (ctl.x + ctl.w) as u32 - 4);
            let top = (ctl.y.max(st.header_bottom() + 16.0 * D)) as u32; // below the header capsules and their shadows
            let bottom = ((ctl.y + ctl.h + 10.0 * D) as u32).min(H - 1);
            assert!(top < bottom, "some of it is under the header and on show");
            for y in top..bottom {
                for x in (x0..x1).step_by(7) {
                    // The page beside the control (its left margin) is what the row should be.
                    let (c, page) = (px_at(&px, x, y), px_at(&px, 4, y));
                    assert!(c.iter().zip(page.iter()).all(|(a, b)| a.abs_diff(*b) <= 1), "{suffix}: a ghost at ({x}, {y}) is {c:?}, the page is {page:?}");
                }
            }
        }
    }
}

fn lum(p: [u8; 3]) -> u32 {
    p[0] as u32 + p[1] as u32 + p[2] as u32
}

/// Compact and Comfort must look different in both looks and both themes: Compact darkens the
/// cover's foot (the name sits on it) and leaves the page colour under the cover; Comfort leaves
/// the foot as the cover's own colour and draws the name below.
#[test]
fn compact_and_comfort_draw_the_title_on_or_under_the_cover_in_both_looks() {
    use manga_core::model::LibraryDisplay;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        for dark in [true, false] {
            let tag = format!("{}-{}", if look == Look::Modern { "modern" } else { "classic" }, if dark { "dark" } else { "light" });
            let (_db, mut st) = state(12, dark, look);
            st.settings.show_category_tabs = false;
            paint_covers(&gl, &mut r, &st);
            let mut shots = Vec::new();
            for mode in [LibraryDisplay::CompactGrid, LibraryDisplay::ComfortableGrid] {
                st.settings.library_display = mode;
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("display-{tag}-{}", mode.as_str()), &px);
                let cover = st.grid_card_rect(0, st.library_grid_top(), mode == LibraryDisplay::ComfortableGrid);
                // A point on the cover's foot clear of the corner curve and the words.
                let foot = px_at(&px, (cover.x + 14.0 * D) as u32, (cover.y + cover.h - 3.0 * D) as u32);
                // A point under the cover, 16 dp down, left of the first word.
                let under = px_at(&px, (cover.x + 2.0 * D) as u32, (cover.y + cover.h + 16.0 * D) as u32);
                shots.push((px, foot, under));
            }
            let (c, f) = (&shots[0], &shots[1]);
            assert_ne!(c.0, f.0, "{tag}: the two modes draw different pages");
            assert!(lum(c.1) + 60 < lum(f.1), "{tag}: Compact darkens the cover's foot ({:?} vs {:?})", c.1, f.1);
        }
    }
}

/// While the library is checked, the pill's indicator turns. It changes eight times a second, so
/// it must not keep the phone drawing the whole page at the screen's top rate (120 times a second
/// on a fast screen) for the minutes a check takes: that load is what made lists judder while a
/// check ran. Only real motion asks for a frame every refresh.
#[test]
fn the_checking_pill_does_not_ask_for_a_frame_every_refresh() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, tab) in [(Look::Modern, MainTab::Library), (Look::Classic, MainTab::Library), (Look::Modern, MainTab::Updates), (Look::Modern, MainTab::History)] {
        let (_db, mut st) = state(21, true, look);
        paint_covers(&gl, &mut r, &st);
        st.screen = Screen::Main(tab);
        st.lib_sync = Some(LibrarySync { total: 386, done: 120, ..Default::default() });
        let mut batch = Batch::new();
        // The pill forms (frames are wanted while it does), then rests with its indicator turning.
        let mut frames = 0;
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
        while st.needs_scroll_frame() && frames < 600 {
            st.step_scroll_by(1.0 / 60.0);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            frames += 1;
        }
        assert!(!st.needs_scroll_frame(), "{look:?} {tab:?}: after {frames} frames the page still asks for every refresh");
        if tab != MainTab::History {
            assert!(st.library_pill_active(), "{look:?} {tab:?}: the pill is shown");
            assert!(st.indicator_drawn, "{look:?} {tab:?}: its indicator is drawn");
            assert!(st.indicator_wake_ms().is_some(), "{look:?} {tab:?}: the indicator asks for its next step instead");
        }
    }
}

#[test]
fn covers_draw_before_first_backdrop_capture_even_with_frosted_chips_visible() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = state(21, true, Look::Modern);
    st.categories = vec![manga_core::model::Category { id: 100, name: "Reading".into(), sort_order: 0 }];
    st.settings.frosted_glass = true;
    paint_covers(&gl, &mut r, &st);
    let mut batch = Batch::new();
    draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
    let ordered = batch.in_draw_order();
    let items = ordered.as_deref().unwrap_or(batch.instances());
    let first_backdrop = items
        .iter()
        .position(manga_platform::render::needs_backdrop)
        .expect("floating bar needs backdrop");
    let last_cover = items
        .iter()
        .rposition(|i| i.params[3] == manga_draw::batch::KIND_IMAGE)
        .expect("library covers drawn");
    assert!(
        last_cover < first_backdrop,
        "covers must draw before first glass/frost capture ({last_cover} vs {first_backdrop})"
    );
}

#[test]
fn library_navbar_and_pill_blur_covers_under_them() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = state(21, true, Look::Modern);
    paint_covers(&gl, &mut r, &st);
    let m = db.get_manga_by_source_url(5, "/m/4").unwrap().unwrap();
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 106").unwrap();
    db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
    reload(&mut st, &db, true);
    assert!(st.shows_continue_row(), "Continue card must be active");
    st.max_scroll = 9000.0;
    st.lib_sync = Some(LibrarySync { total: 385, done: 299, ..Default::default() });
    for &(scroll_dp, mini) in &[(0.0f32, false), (20.0, false), (20.0, true), (120.0, true)] {
        st.scroll_y = scroll_dp * D;
        st.bar_mini = mini;
        let mut batch = Batch::new();
        for _ in 0..40 {
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            if !r.wants_redraw() {
                break;
            }
        }
        let ordered = batch.in_draw_order();
        let items = ordered.as_deref().unwrap_or(batch.instances());
        let first_backdrop = items.iter().position(manga_platform::render::needs_backdrop).expect("floating bar needs backdrop");
        let last_cover = items.iter().rposition(|i| i.params[3] == manga_draw::batch::KIND_IMAGE).expect("library covers drawn");
        assert!(last_cover < first_backdrop, "scroll={scroll_dp} mini={mini}: last cover ({last_cover}) must draw before first backdrop ({first_backdrop})");
        let px = gl.capture((W, H));
        let bar = st.nav_bar_drawn_rect();
        let sx = (bar.x + if mini { 28.0 } else { bar.w / D - 28.0 } * D) as u32;
        let sy = (bar.y + 8.0 * D) as u32;
        let c = px_at(&px, sx, sy);
        assert!(c[0] > 25 || c[1] > 25 || c[2] > 25, "scroll={scroll_dp} mini={mini}: navbar blurred pixel {c:?} at ({sx},{sy}) should reflect cover behind it, not black void");
    }
}
