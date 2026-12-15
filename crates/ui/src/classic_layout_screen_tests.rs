//! Classic on a computer's window, drawn by the real screen code: every page has Modern's places,
//! sizes and arrangement and is drawn in Classic's own square, flat style.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu classic_desk`. With
//! `CLASSIC_DESK_SHOTS=/path/prefix` each page of both looks is saved as raw RGBA
//! (`prefix-<look>-<page>-<size>-<theme>.rgba`, 2560 x 1600 or 3840 x 2160).

use manga_core::model::Look;
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::library_screen_tests::{paint_covers, reload, state};
use crate::more_two_screen_tests as m2;
use crate::pages_screen_tests as pg;
use manga_core::ui::MoreRow;
use crate::settings_screen_tests as se;
use crate::title_screen_tests::{paint, title_state};

const D: f32 = 2.0;

/// The window sizes every check runs at (name, width dp, height dp): the phone, the folded-out
/// phone, a computer window just under the panel's 900 dp, and two wide ones.
pub(crate) const SIZES: [(&str, f32, f32); 5] = [("390", 390.0, 844.0), ("691", 691.0, 829.0), ("880", 880.0, 800.0), ("1280", 1280.0, 800.0), ("1920", 1920.0, 1080.0)];

/// Puts a state into the window size `w_dp` x `h_dp`: under 500 dp wide it stays the phone it was
/// built as (390 x 844 dp at 2x), under 800 dp it is the folded-out phone (691 x 829 dp at 1.5625x,
/// still a touch screen), and from 800 dp it is a computer window (the narrow one is under 900 dp).
fn desk(st: &mut AppState, w_dp: f32, h_dp: f32) {
    if w_dp < 500.0 {
        return;
    }
    if w_dp < 800.0 {
        let d = 1.5625;
        st.density = d;
        st.width = w_dp * d;
        st.height = h_dp * d;
        st.top_ins = 24.0 * d;
        st.bot_ins = 16.0 * d;
        st.set_window_width(w_dp * d);
        st.fit_frame();
        return;
    }
    st.desktop = true;
    st.height = h_dp * D;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(w_dp * D);
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w() as u32, st.height as u32);
    for _ in 0..40 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("CLASSIC_DESK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}


/// Every page of the list below, in the look, at the window size (dp) and theme: the one place
/// that builds the states, for the pictures and the checks.
pub(crate) fn pages_for(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, dark: bool, w: f32, h: f32) -> Vec<(&'static str, AppState)> {
    let mut out: Vec<(&'static str, AppState)> = Vec::new();
    macro_rules! add {
        ($n:expr, $st:expr) => {{
            let mut s: AppState = $st;
            desk(&mut s, w, h);
            out.push(($n, s));
        }};
    }
    let (db, mut st) = state(21, dark, look);
    paint_covers(gl, r, &st);
    let m = db.get_manga_by_source_url(5, "/m/4").unwrap().unwrap();
    let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 106").unwrap();
    db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
    for name in ["Reading", "Plan to read", "Finished", "On hold"] {
        db.add_category(name).unwrap();
    }
    reload(&mut st, &db, dark);
    st.settings.look = look;
    add!("library", st);
    // Some titles picked.
    let (db, mut st) = state(21, dark, look);
    paint_covers(gl, r, &st);
    reload(&mut st, &db, dark);
    st.settings.look = look;
    st.lib_selection = Some(st.library.iter().take(2).map(|m| m.id).collect());
    add!("library-picked", st);
    let (_d, t) = title_state(dark, look);
    paint(gl, r, &t);
    add!("title", t);
    let (_d, s) = pg::updates_state(dark, look);
    pg::paint(gl, r, &s);
    add!("updates", s);
    let (_d, s) = pg::history_state(dark, look);
    pg::paint(gl, r, &s);
    add!("history", s);
    let (_d, s) = pg::browse_state(dark, look, false);
    add!("browse", s);
    let (_d, s) = pg::browse_state(dark, look, true);
    add!("browse-ext", s);
    let (_d, mut s) = pg::browse_state(dark, look, false);
    s.sources[0].supports_latest = true;
    let s0 = s.sources[0].clone();
    s.open_source_with_feed(s0, manga_core::ui::BrowseFeed::Popular);
    s.browse_items = pg::items(0, 30);
    s.browse_loading = false;
    pg::paint_items(gl, r, &s.browse_items.clone(), 0);
    add!("source", s);
    let (_d, mut s) = pg::browse_state(dark, look, false);
    s.screen = Screen::GlobalSearch;
    s.global_query = "frieren".into();
    let (g1, g2) = (pg::items(4, 8), pg::items(8, 3));
    pg::paint_items(gl, r, &g1, 4);
    pg::paint_items(gl, r, &g2, 8);
    s.global_results = vec![
        manga_core::ui::SearchGroup { source_id: 1, name: "MangaDex".into(), loading: false, items: g1, error: None },
        manga_core::ui::SearchGroup { source_id: 2, name: "Weeb Central".into(), loading: false, items: g2, error: None },
    ];
    add!("search", s);
    let (_d, s) = se::more_state(dark, look);
    add!("more", s);
    // An old library (Classic, the note about the new look not closed yet) opens More.
    let (_d, mut s) = se::more_state(dark, look);
    s.settings.new_look_note_seen = false;
    add!("more-note", s);
    // Pages with nothing to show.
    let (db0, mut e) = state(0, dark, look);
    reload(&mut e, &db0, dark);
    e.settings.look = look;
    add!("library-empty", e);
    let (_d, mut s) = pg::updates_state(dark, look);
    s.updates.clear();
    add!("updates-empty", s);
    let (_d, mut s) = pg::history_state(dark, look);
    s.history.clear();
    add!("history-empty", s);
    let (_d, s) = se::settings_state(dark, look, None);
    add!("settings", s);
    for (sec, name) in [(SettingsSection::Appearance, "set-appearance"), (SettingsSection::Library, "set-library"), (SettingsSection::Reader, "set-reader"), (SettingsSection::DataStorage, "set-data")] {
        let (_d, s) = se::settings_state(dark, look, Some(sec));
        add!(name, s);
    }
    let (_d, mut s) = se::downloads_state(dark, look);
    se::paint_jobs(gl, r, &s);
    s.back_stack.push((Screen::Main(MainTab::More), 0.0));
    add!("downloads", s);
    let (_d, mut s) = se::base(dark, look);
    s.screen = Screen::Main(MainTab::More);
    s.open_addons();
    add!("addons", s);
    let (_d, mut s) = se::more_state(dark, look);
    s.push_screen(Screen::Categories);
    add!("categories", s);
    let _ = pages;
    out
}

/// The five pages of More's list in the right column, in the look (1280 x 800 dp at 1x).
pub(crate) fn column_pages_for(look: Look, dark: bool, w: f32, h: f32) -> Vec<(&'static str, AppState)> {
    [(MoreRow::PrivateLibrary, "col-private"), (MoreRow::Categories, "col-categories"), (MoreRow::SwitchSources, "col-switch-sources"), (MoreRow::Downloads, "col-downloads"), (MoreRow::Addons, "col-addons"), (MoreRow::Translations, "col-translations")]
        .into_iter()
        .map(|(row, name)| (name, m2::page_in_col_look(dark, w, h, row, look).1))
        .collect()
}

/// Moves the pop-ups' motion to its end, drawing as it goes.
fn settle(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(24, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    shot(gl, r, pages, st)
}

/// The pop-ups on a computer's window, in the look: a Settings row's list, the Library's filter
/// panel, a held cover's menu and an alert. Each is a picture taken once the motion has ended.
pub(crate) fn popup_states(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, dark: bool, w: f32, h: f32) -> Vec<(&'static str, AppState)> {
    let mut out: Vec<(&'static str, AppState)> = Vec::new();
    // A Settings row's list.
    let (db, mut st) = se::settings_state(dark, look, Some(SettingsSection::Player));
    desk(&mut st, w, h);
    let _ = shot(gl, r, pages, &mut st);
    let row = st.settings_row_rect(SettingsSection::Player, 1);
    let (tx, ty) = (row.x + st.frame_shift() + row.w * 0.5, row.y + row.h * 0.5);
    st.on_touch(0, tx, ty, 1_000, &db);
    st.on_touch(2, tx, ty, 1_030, &db);
    assert!(st.choice_menu.is_some(), "{look:?}: the tap opened the list");
    let _ = settle(gl, r, pages, &mut st);
    out.push(("pop-list", st));
    // The Library's filter panel.
    let (db, mut st) = state(21, dark, look);
    paint_covers(gl, r, &st);
    reload(&mut st, &db, dark);
    st.settings.look = look;
    desk(&mut st, w, h);
    let _ = shot(gl, r, pages, &mut st);
    st.lib_sheet_open = true;
    let _ = settle(gl, r, pages, &mut st);
    out.push(("pop-sheet", st));
    // A held cover's menu.
    let (db, mut st) = state(21, dark, look);
    paint_covers(gl, r, &st);
    reload(&mut st, &db, dark);
    st.settings.look = look;
    desk(&mut st, w, h);
    let _ = shot(gl, r, pages, &mut st);
    let cell = st.grid_card_rect(2, st.library_grid_top(), false);
    let (x, y) = (cell.x + st.frame_shift() + cell.w * 0.5, cell.y + cell.h * 0.5);
    st.on_touch(0, x, y, 5_000, &db);
    st.tick_taps(5_000 + manga_core::ui::LONG_PRESS_MS + 10);
    st.on_touch_up_with_vel(x, y, 0.0, 0.0, 5_000 + manga_core::ui::LONG_PRESS_MS + 20, &db);
    let _ = settle(gl, r, pages, &mut st);
    out.push(("pop-cover", st));
    // An alert over History.
    let (_d, mut st) = pg::history_state(dark, look);
    pg::paint(gl, r, &st);
    desk(&mut st, w, h);
    let _ = shot(gl, r, pages, &mut st);
    st.history_dialog = Some(manga_core::ui::HistoryDialog { count: 6, title: "Clear manga history?".into(), text: "This removes 6 entries.".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    let _ = settle(gl, r, pages, &mut st);
    out.push(("pop-alert", st));
    // A message at the foot of the page.
    let (_d, mut st) = pg::history_state(dark, look);
    pg::paint(gl, r, &st);
    desk(&mut st, w, h);
    let _ = shot(gl, r, pages, &mut st);
    st.toast_with("Removed from history", manga_core::ui::ToastAction::UndoHistory);
    let _ = settle(gl, r, pages, &mut st);
    out.push(("pop-toast", st));
    out
}

#[test]
fn pictures_of_every_page_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in SIZES {
        for look in [Look::Modern, Look::Classic] {
            for dark in [true, false] {
                if look == Look::Classic && !dark {
                    continue;
                }
                let tag = format!("{}-{}", if look == Look::Classic { "classic" } else { "modern" }, if dark { "dark" } else { "light" });
                for (name, mut st) in pages_for(&gl, &mut r, &mut pages, look, dark, w, h) {
                    let px = shot(&gl, &mut r, &mut pages, &mut st);
                    save(&format!("{tag}-{name}-{wname}"), &px);
                }
                if wname == "1280" || w < 900.0 {
                    for (name, mut st) in popup_states(&gl, &mut r, &mut pages, look, dark, w, h) {
                        let px = settle(&gl, &mut r, &mut pages, &mut st);
                        save(&format!("{tag}-{name}-{wname}"), &px);
                    }
                    if wname == "1280" {
                        for (name, mut st) in column_pages_for(look, dark, w, h) {
                            let px = shot(&gl, &mut r, &mut pages, &mut st);
                            save(&format!("{tag}-{name}-{wname}"), &px);
                        }
                    }
                }
            }
        }
    }
}

/// The shapes of the last frame drawn for `st`, once its motion has ended.
fn frame_shapes(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<manga_draw::batch::Instance> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    batch.instances().to_vec()
}

/// What Classic must not draw on a computer's window: a rounded corner, glass, a frosted pane, a
/// soft shadow. Dots (a status dot, a spinner's spokes) are the only round things, and small.
pub(crate) fn bad_shapes(shapes: &[manga_draw::batch::Instance], d: f32) -> Vec<String> {
    use manga_draw::batch::{KIND_FROST, KIND_GLASS, KIND_SHAPE};
    let mut bad = Vec::new();
    for s in shapes {
        let [x, y, w, h] = s.rect;
        let (radius, kind, soft) = (s.params[0], s.params[3], s.params[2]);
        if kind == KIND_GLASS || kind == KIND_FROST {
            bad.push(format!("glass or frost at {x:.0},{y:.0} {w:.0}x{h:.0}"));
        } else if kind == KIND_SHAPE {
            let dot = (w - h).abs() < 0.6 && (radius * 2.0 - w).abs() < 0.6 && w <= 14.0 * d;
            // Classic's own icons keep their little rounded corners and rings (an outline drawn small).
            let icon = s.params[1] > 0.0 && w <= 44.0 * d && h <= 44.0 * d;
            if radius > 0.01 && !dot && !icon && s.extra[3] == 0.0 {
                bad.push(format!("rounded ({radius:.1}) at {x:.0},{y:.0} {w:.0}x{h:.0}"));
            }
            if soft > 0.01 {
                bad.push(format!("a soft shadow at {x:.0},{y:.0} {w:.0}x{h:.0}"));
            }
        }
        if kind == manga_draw::batch::KIND_IMAGE && s.extra[0] > 0.01 {
            bad.push(format!("a rounded picture at {x:.0},{y:.0} {w:.0}x{h:.0}"));
        }
    }
    bad
}

#[test]
fn classic_on_a_computer_window_has_no_rounded_glass_or_shadowed_part() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in SIZES {
        let mut all = pages_for(&gl, &mut r, &mut pages, Look::Classic, true, w, h);
        if wname == "1280" {
            all.extend(column_pages_for(Look::Classic, true, w, h));
        }
        if wname == "1280" || w < 900.0 {
            all.extend(popup_states(&gl, &mut r, &mut pages, Look::Classic, true, w, h));
        }
        for (name, mut st) in all {
            let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
            assert!(shapes.len() > 20, "{name} at {wname} drew {} shapes", shapes.len());
            let bad = bad_shapes(&shapes, st.density);
            assert!(bad.is_empty(), "{name} at {wname}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
        }
        // The same check finds Modern's rounded and glass parts, so it cannot pass by looking at nothing.
        let (_d, mut m) = pg::updates_state(true, Look::Modern);
        pg::paint(&gl, &mut r, &m);
        desk(&mut m, w, h);
        let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut m);
        assert!(!bad_shapes(&shapes, m.density).is_empty(), "Modern's updates page has rounded parts");
    }
}

#[test]
fn classic_pop_ups_hang_from_their_button_in_the_same_place_as_modern() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let rects = |look: Look, r: &mut Renderer, pages: &mut PagePass| {
        let (db, mut st) = state(21, true, look);
        paint_covers(&gl, r, &st);
        reload(&mut st, &db, true);
        st.settings.look = look;
        desk(&mut st, 1280.0, 800.0);
        let _ = shot(&gl, r, pages, &mut st);
        st.lib_sheet_open = true;
        let _ = settle(&gl, r, pages, &mut st);
        st.pop_view().expect("the filter panel").rect
    };
    let (m, c) = (rects(Look::Modern, &mut r, &mut pages), rects(Look::Classic, &mut r, &mut pages));
    assert_eq!(m, c, "the filter panel is in the same place");
}

/// The tab row of the Library: Classic's underline tabs sit in the row Modern's chips have, with the
/// chosen tab's accent line along that row's foot.
#[test]
fn classics_category_tabs_are_underlined_words_in_the_chips_row() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in SIZES {
        let mut by_look = Vec::new();
        for look in [Look::Modern, Look::Classic] {
            let all = pages_for(&gl, &mut r, &mut pages, look, true, w, h);
            let (_, mut st) = all.into_iter().find(|(n, _)| *n == "library").unwrap();
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            let strip = st.category_strip();
            let (ww, d) = (st.window_w() as usize, st.density);
            // A horizontal run of at least 20 dp of the accent colour inside the tab row's band.
            let accent = crate::palette::CLASSIC.accent;
            let want = [(accent >> 16) as u8, (accent >> 8) as u8, accent as u8];
            let shift = st.frame_shift();
            let (y0, y1) = (st.header_bottom() as usize, st.library_grid_top() as usize);
            let mut run_at = None;
            for y in y0..y1 {
                let mut run = 0;
                for x in (shift as usize)..ww {
                    let p = &px[(y * ww + x) * 4..];
                    if [p[0], p[1], p[2]] == want {
                        run += 1;
                        if run as f32 >= 20.0 * d {
                            run_at = Some(y);
                            break;
                        }
                    } else {
                        run = 0;
                    }
                }
            }
            by_look.push((look, run_at, format!("{strip:?}")));
        }
        let (m, c) = (&by_look[0], &by_look[1]);
        assert!(c.1.is_some(), "{wname}: Classic's chosen tab has its accent line");
        assert_eq!(m.2, c.2, "{wname}: the tab row is the same rectangle in both looks");
    }
}

/// The four corners of `r` (window pixels) are drawn, and the pixel just outside its left edge is
/// the page: the card is square, and it is where the layout puts it.
fn square_card_at(px: &[u8], ww: usize, r: Rect, d: f32, bg: [u8; 3]) -> Result<(), String> {
    let at = |x: f32, y: f32| {
        let i = (y.max(0.0) as usize * ww + x.max(0.0) as usize) * 4;
        [px[i], px[i + 1], px[i + 2]]
    };
    let k = 1.0;
    for (name, x, y) in [("top left", r.x + k, r.y + k), ("top right", r.x + r.w - k - 1.0, r.y + k), ("bottom left", r.x + k, r.y + r.h - k - 1.0), ("bottom right", r.x + r.w - k - 1.0, r.y + r.h - k - 1.0)] {
        if at(x, y) == bg {
            return Err(format!("the {name} corner of {r:?} shows the page: it is rounded or not there"));
        }
    }
    if at(r.x - 2.0 * d, r.y + r.h * 0.5) != bg {
        return Err(format!("left of {r:?} is not the page"));
    }
    Ok(())
}

#[test]
fn classics_cards_and_covers_are_square_and_sit_where_modern_puts_them() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h) in SIZES {
        let mut firsts: std::collections::HashMap<&str, Vec<Rect>> = Default::default();
        for look in [Look::Modern, Look::Classic] {
            for (name, mut st) in pages_for(&gl, &mut r, &mut pages, look, true, w, h) {
                if !["library", "updates", "history", "browse"].contains(&name) {
                    continue;
                }
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                let (ww, d) = (st.window_w() as usize, st.density);
                let bg = crate::draw_ui::bg(&st);
                let bg = [(bg >> 16) as u8, (bg >> 8) as u8, bg as u8];
                let rect = if name == "library" {
                    let c = st.grid_card_rect(0, st.library_grid_top(), false);
                    Rect::new(c.x + st.frame_shift(), c.y, c.w, c.h)
                } else {
                    // The first card under the header: what the pointer finds as one spot.
                    let hb = st.header_bottom();
                    let x = st.frame_shift() + 120.0 * d;
                    let mut y = hb + 6.0 * d;
                    loop {
                        assert!(y < st.height, "{name}: no card found");
                        if let Some(s) = st.hover_spot_at(x, y) {
                            if s.rect.w >= 200.0 * d && s.rect.h >= 40.0 * d && s.rect.y >= hb {
                                break s.rect;
                            }
                        }
                        y += 4.0 * d;
                    }
                };
                firsts.entry(name).or_default().push(rect);
                let res = square_card_at(&px, ww, rect, d, bg);
                if look == Look::Classic {
                    // Settings rows sit in a card that starts a little way in; its corner row is the first row's.
                    assert!(res.is_ok() || name == "set-library", "Classic {name} at {wname}: {res:?}");
                } else if name != "set-library" {
                    assert!(res.is_err(), "Modern {name} at {wname} has rounded corners (so the check can tell)");
                }
            }
        }
        for (name, v) in &firsts {
            assert_eq!(v[0], v[1], "{name} at {wname}: the first card is the same rectangle in both looks");
        }
    }
}

/// Frosted glass is a Modern setting: on a computer in Classic every page and pop-up is drawn the
/// same with it on or off, so Classic's Appearance does not offer it.
#[test]
fn frosted_glass_changes_nothing_in_classic_on_a_computer() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let mut draws: Vec<Vec<(String, Vec<u8>)>> = Vec::new();
        for frosted in [true, false] {
            let mut all = Vec::new();
            let mut sets = pages_for(&gl, &mut r, &mut pages, Look::Classic, dark, 1280.0, 800.0);
            sets.extend(popup_states(&gl, &mut r, &mut pages, Look::Classic, dark, 1280.0, 800.0));
            for (name, mut st) in sets {
                st.settings.frosted_glass = frosted;
                all.push((name.to_string(), settle(&gl, &mut r, &mut pages, &mut st)));
            }
            draws.push(all);
        }
        for ((n, on), (_, off)) in draws[0].iter().zip(&draws[1]) {
            let bbox = || {
                let w = 2560usize;
                let d: Vec<usize> = (0..on.len() / 4).filter(|&i| on[i * 4..i * 4 + 4] != off[i * 4..i * 4 + 4]).collect();
                (d.len(), d.iter().map(|i| i % w).min(), d.iter().map(|i| i % w).max(), d.iter().map(|i| i / w).min(), d.iter().map(|i| i / w).max())
            };
            assert!(on == off, "dark {dark}: {n} is drawn differently with Frosted glass on and off in Classic on a computer {:?}", bbox());
        }
    }
}

/// Classic is the light look: the tab bar's icons are Classic's own few-stroke outlines, not the
/// filled drawings Modern cuts out of scanlines, so a page costs far fewer shapes than Modern's.
#[test]
fn classics_library_is_far_cheaper_to_draw_than_moderns() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let mut counts = Vec::new();
    for look in [Look::Classic, Look::Modern] {
        let all = pages_for(&gl, &mut r, &mut pages, look, true, 400.0, 860.0);
        let (_, mut st) = all.into_iter().find(|(n, _)| *n == "library").unwrap();
        counts.push(frame_shapes(&gl, &mut r, &mut pages, &mut st).len());
    }
    assert!(counts[0] * 2 < counts[1], "Classic's library draws {} shapes, Modern's {}", counts[0], counts[1]);
}

#[test]
fn classic_scrolled_title_modals_setup_and_source_filters_have_no_glass_frost_or_rounding() {
    use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
    use manga_core::ui::{ModalKind, SetupPage};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);

    for (wname, w, h, d, desktop) in [("phone", 360.0, 720.0, 3.0, false), ("desktop", 1280.0, 800.0, 2.0, true)] {
        // Scrolled Title page with frosted_glass = true (both bands_to_screen_edges false and true).
        for bands in [false, true] {
            let (_db, mut st) = title_state(true, Look::Classic);
            desk(&mut st, w, h);
            st.settings.frosted_glass = true;
            st.bands_to_screen_edges = bands;
            st.scroll_y = 420.0 * st.density;
            st.max_scroll = 4000.0;
            paint(&gl, &mut r, &st);
            let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
            let bad = bad_shapes(&shapes, st.density);
            assert!(bad.is_empty(), "scrolled title {wname} bands={bands}: {bad:?}");
            assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "scrolled title {wname} bands={bands} asked for backdrop");
        }

        // All 20 modals from ModalKind::ALL.
        for kind in ModalKind::ALL {
            let s = SampleSetup { look: Look::Classic, frosted: true, width: w * d, height: h * d, density: d, desktop };
            let (_db, mut st) = modal_sample(kind, s);
            st.settings.frosted_glass = true;
            let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
            let bad = bad_shapes(&shapes, st.density);
            assert!(bad.is_empty(), "modal {kind:?} at {wname}: {bad:?}");
            assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "modal {kind:?} at {wname} asked for backdrop");
        }

        // Setup pages (Welcome, Lists, Languages).
        for page in [SetupPage::Welcome, SetupPage::Lists, SetupPage::Languages] {
            let (_db, mut st) = state(0, true, Look::Classic);
            desk(&mut st, w, h);
            st.settings.setup_done = false;
            st.settings.frosted_glass = true;
            st.screen = Screen::Setup(page);
            let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
            let bad = bad_shapes(&shapes, st.density);
            assert!(bad.is_empty(), "setup {page:?} at {wname}: {bad:?}");
            assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "setup {page:?} at {wname} asked for backdrop");
        }

        // SourceFilters with Check, Tristate, Text, Select, and Group filters.
        let (_db, mut st) = pg::browse_state(true, Look::Classic, false);
        desk(&mut st, w, h);
        st.settings.frosted_glass = true;
        st.browse_filters = vec![
            manga_core::ui::SourceFilter::Header { name: "Status".into() },
            manga_core::ui::SourceFilter::Checkbox { name: "Ongoing".into(), state: true },
            manga_core::ui::SourceFilter::Tristate { name: "Completed".into(), state: 2 },
            manga_core::ui::SourceFilter::Text { name: "Author".into(), state: String::new() },
            manga_core::ui::SourceFilter::Select { name: "Order".into(), values: vec!["Popular".into(), "Latest".into()], state: 0 },
        ];
        st.filters_open.insert(4);
        st.screen = Screen::SourceFilters;
        let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
        let bad = bad_shapes(&shapes, st.density);
        assert!(bad.is_empty(), "source filters at {wname}: {bad:?}");
        assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "source filters at {wname} asked for backdrop");
    }
}

#[test]
fn classic_lan_qr_modal_has_no_glass_frost_or_rounding() {
    use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
    use manga_core::ui::ModalKind;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (wname, w, h, d, desktop) in [("phone", 360.0, 720.0, 3.0, false), ("desktop", 1280.0, 800.0, 2.0, true)] {
        let s = SampleSetup { look: Look::Classic, frosted: true, width: w * d, height: h * d, density: d, desktop };
        let (_db, mut st) = modal_sample(ModalKind::LanQr, s);
        if !desktop {
            st.screen = Screen::Setup(manga_core::ui::SetupPage::Welcome);
            st.settings.setup_done = false;
        }
        st.settings.frosted_glass = true;
        let shapes = frame_shapes(&gl, &mut r, &mut pages, &mut st);
        let bad = bad_shapes(&shapes, st.density);
        assert!(bad.is_empty(), "LanQr modal at {wname}: {bad:?}");
        assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "LanQr modal at {wname} asked for backdrop");
    }
}
