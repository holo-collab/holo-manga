//! The opened Fold's rail (Apple's upright tab bar) and the phone's bottom tab bar, drawn by the
//! real screen code on a real (headless) graphics card, dark and light, each tab chosen in turn.
//! `RAIL_SHOTS=/path/prefix` saves each as raw RGBA (`prefix-<name>.rgba`, 1080 x 1296 for the
//! Fold, 1080 x 2340 for the phone) for a look beside Apple's drawings. `VK_DRIVER_FILES=...
//! cargo test -p manga-ui --features wgpu rail_screen`.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::{palette, MODERN_DARK, MODERN_LIGHT};

pub(crate) fn state(dark: bool, frosted: bool, w: f32, h: f32, d: f32) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..12 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("A long title number {i} that wraps"), in_library: true, unread_count: (i % 4) as i32, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=4).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    let mut st = AppState::new(d);
    st.width = w;
    st.height = h;
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = frosted;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.sources = vec![SourceInfo { id: 5, name: "Source".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    st.set_window_width(w);
    st.fit_frame();
    (db, st)
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// Draws until every spring has settled and returns the picture.
fn picture(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, size: (u32, u32), name: &str) -> Vec<u8> {
    let mut b = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut b, st);
 r.wants_redraw()
});
    let img = gl.capture(size);
    if let Ok(prefix) = std::env::var("RAIL_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), &img).unwrap();
    }
    img
}

struct Shot<'a> {
    img: &'a [u8],
    w: u32,
}

impl Shot<'_> {
    fn px(&self, x: f32, y: f32) -> [i32; 3] {
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        [self.img[i] as i32, self.img[i + 1] as i32, self.img[i + 2] as i32]
    }

    fn lum(&self, x: f32, y: f32) -> i32 {
        let p = self.px(x, y);
        (p[0] + p[1] + p[2]) / 3
    }

    /// Bluish enough to be the accent: blue clearly over red.
    fn is_accent(&self, x: f32, y: f32) -> bool {
        let p = self.px(x, y);
        p[2] > p[0] + 40
    }
}

/// A point of a filled icon's solid part, `size` dp across centred on (cx, cy): the grid point (gx, gy).
fn on_icon(cx: f32, cy: f32, size: f32, d: f32, gx: f32, gy: f32) -> (f32, f32) {
    (cx + (gx - 12.0) * size / 24.0 * d, cy + (gy - 12.0) * size / 24.0 * d)
}

/// Where each tab's icon has solid ink, in grid units (the clock's and the compass's middles are open).
const SOLID: [(f32, f32); 5] = [(4.9, 12.0), (12.0, 10.5), (4.2, 12.0), (4.2, 12.0), (12.0, 12.0)];

const FOLD: (f32, f32, f32) = (1080.0, 1296.0, 1.5625);
const PHONE: (f32, f32, f32) = (1080.0, 2340.0, 2.8125);

#[test]
fn the_rail_is_one_capsule_with_filled_icons_and_the_chosen_one_in_the_accent_in_its_own_capsule() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = state(dark, true, FOLD.0, FOLD.1, FOLD.2);
        let d = st.density;
        for (n, tab) in MainTab::ALL.iter().enumerate() {
            st.switch_main_tab(*tab, &db);
            let img = picture(&gl, &mut r, &mut pages, &mut st, (FOLD.0 as u32, FOLD.1 as u32), &format!("rail-{tag}-{n}"));
            let s = Shot { img: &img, w: FOLD.0 as u32 };
            let p = st.rail_panel_rect();
            let page = s.px(2.0, 4.0);
            // A capsule: its corner is still the page's colour, its middle is not.
            assert_eq!(s.px(p.x + 2.0, p.y + 2.0), page, "{tag}/{n}: the bar's corner is round");
            assert_ne!(s.px(p.x + p.w * 0.5, p.y + 3.0 * d), page, "{tag}/{n}: the bar's top is there");
            // Each icon: only the chosen one is accent-coloured.
            for (i, t) in MainTab::ALL.iter().enumerate() {
                let tr = st.rail_tab_rect(i);
                let (x, y) = on_icon(tr.x + tr.w * 0.5, tr.y + tr.h * 0.5, 26.0, d, SOLID[i].0, SOLID[i].1);
                assert_eq!(s.is_accent(x, y), i == n, "{tag}: tab {i} ({t:?}) with {tab:?} chosen is drawn at ({x}, {y}) as {:?}", s.px(x, y));
            }
            // The chosen tab's own capsule is a shade darker than the bar: clearly in dark, faintly in light
            // (Apple's drawing: 7 against 26 in dark, about 6 per cent darker in light).
            let m = st.rail_mark_rect(n as f32);
            let (inside, bar) = (s.lum(m.x + 4.0 * d, m.y + m.h * 0.5), s.lum(m.x + 4.0 * d, if n == 0 { st.rail_tab_rect(4).y + 25.0 * d } else { st.rail_tab_rect(0).y + 25.0 * d }));
            if dark {
                assert!(inside + 8 < bar, "dark/{n}: the chosen capsule ({inside}) is clearly darker than the bar ({bar})");
            } else {
                assert!(inside + 5 < bar && inside + 60 > bar, "light/{n}: the chosen capsule ({inside}) is faintly darker than the bar ({bar})");
            }
        }
    }
}

#[test]
fn the_rails_icons_are_filled_and_the_clocks_hands_and_the_needle_show_the_bar_through_them() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = state(dark, true, FOLD.0, FOLD.1, FOLD.2);
        let d = st.density;
        st.switch_main_tab(MainTab::Library, &db);
        let img = picture(&gl, &mut r, &mut pages, &mut st, (FOLD.0 as u32, FOLD.1 as u32), &format!("rail-fill-{tag}"));
        let s = Shot { img: &img, w: FOLD.0 as u32 };
        let pal = if dark { &MODERN_DARK } else { &MODERN_LIGHT };
        let ink = pal.text;
        let ink_lum = (((ink >> 16) & 0xFF) + ((ink >> 8) & 0xFF) + (ink & 0xFF)) as i32 / 3;
        let bar_lum = s.lum(st.rail_panel_rect().x + 8.0 * d, st.rail_panel_rect().y + st.rail_panel_rect().h * 0.5);
        for i in [1usize, 2, 3, 4] {
            let tr = st.rail_tab_rect(i);
            let (cx, cy) = (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5);
            // The solid part is the ink, not the bar.
            let (x, y) = on_icon(cx, cy, 26.0, d, SOLID[i].0 + if i == 1 { 0.0 } else { 0.8 }, SOLID[i].1);
            assert!((s.lum(x, y) - ink_lum).abs() < 24, "{tag}: tab {i} is filled with the ink: {} against {ink_lum}", s.lum(x, y));
            assert!((s.lum(x, y) - bar_lum).abs() > 40, "{tag}: and the ink stands clear of the bar ({bar_lum})");
        }
        // The clock's long hand and the compass's needle are open: the bar shows through, as it does beside the icon.
        for (i, (gx, gy)) in [(2usize, (12.0, 8.5)), (3, (9.0, 15.0))] {
            let tr = st.rail_tab_rect(i);
            let (x, y) = on_icon(tr.x + tr.w * 0.5, tr.y + tr.h * 0.5, 26.0, d, gx, gy);
            let beside = s.lum(tr.x + tr.w * 0.5, tr.y + 4.0 * d);
            assert!((s.lum(x, y) - beside).abs() < 14, "{tag}: tab {i}'s cut-out shows the bar ({}) not ink or paint ({beside})", s.lum(x, y));
        }
    }
}

#[test]
fn with_frosted_glass_off_the_bar_is_the_same_shape_in_the_plain_card() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = state(dark, false, FOLD.0, FOLD.1, FOLD.2);
        let d = st.density;
        st.switch_main_tab(MainTab::Updates, &db);
        let img = picture(&gl, &mut r, &mut pages, &mut st, (FOLD.0 as u32, FOLD.1 as u32), &format!("rail-flat-{tag}"));
        let s = Shot { img: &img, w: FOLD.0 as u32 };
        let pal = palette(&st);
        let card = [((pal.card >> 16) & 0xFF) as i32, ((pal.card >> 8) & 0xFF) as i32, (pal.card & 0xFF) as i32];
        let p = st.rail_panel_rect();
        // Between two tabs' icons, away from the chosen capsule: the card's colour, exactly.
        assert_eq!(s.px(p.x + 3.0 * d, st.rail_tab_rect(3).y + 25.0 * d), card, "{tag}: the plain material");
        assert_eq!(s.px(p.x + 2.0, p.y + 2.0), s.px(2.0, 4.0), "{tag}: still a capsule");
        // The chosen icon is accent.
        let tr = st.rail_tab_rect(1);
        let (x, y) = on_icon(tr.x + tr.w * 0.5, tr.y + tr.h * 0.5, 26.0, d, SOLID[1].0, SOLID[1].1);
        assert!(s.is_accent(x, y), "{tag}: the chosen icon is accent: {:?}", s.px(x, y));
    }
}

#[test]
fn the_phones_bottom_bar_has_only_filled_icons_and_the_chosen_one_in_the_accent() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = state(dark, true, PHONE.0, PHONE.1, PHONE.2);
        let d = st.density;
        assert!(st.floating_bar() && !st.rail_on(), "the folded phone has the floating bar");
        for (n, tab) in MainTab::ALL.iter().enumerate() {
            st.switch_main_tab(*tab, &db);
            let img = picture(&gl, &mut r, &mut pages, &mut st, (PHONE.0 as u32, PHONE.1 as u32), &format!("bar-{tag}-{n}"));
            let s = Shot { img: &img, w: PHONE.0 as u32 };
            let bar = st.nav_bar_rect();
            for i in 0..5 {
                let item = st.tab_item_rect(bar, i);
                let icy = item.y + item.h * 0.5;
                let (x, y) = on_icon(item.x + item.w * 0.5, icy, 24.0, d, SOLID[i].0, SOLID[i].1);
                assert_eq!(s.is_accent(x, y), i == n, "{tag}: tab {i} with {tab:?} chosen at ({x}, {y}): {:?}", s.px(x, y));
            }
        }
    }
}

#[test]
fn bottom_tab_text_and_script_names_follow_the_look_and_host() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for desktop in [false, true] {
        for look in [Look::Modern, Look::Classic] {
            for dark in [false, true] {
                let (db, mut st) = state(dark, true, PHONE.0, PHONE.1, PHONE.2);
                st.desktop = desktop;
                st.settings.look = look;
                st.updates = vec![manga_core::model::UpdateEntry::default()];
                st.fit_frame();
                for mini in [false, true] {
                    st.bar_mini = mini;
                    st.scroll_y = if mini { 400.0 * st.density } else { 0.0 };
                    manga_platform::render::text_log_start();
                    picture(&gl, &mut r, &mut pages, &mut st, (PHONE.0 as u32, PHONE.1 as u32), "tab-text");
                    let text = manga_platform::render::text_log_take();
                    manga_platform::render::text_log_stop();
                    let bar = st.nav_bar_rect();
                    let labels: Vec<_> = text.iter().filter(|t| MainTab::ALL.iter().any(|tab| tab.label() == t.text) && bar.contains(t.x + t.width * 0.5, t.baseline - t.em_px * 0.5)).collect();
                    if look == Look::Modern && !desktop {
                        assert!(labels.is_empty());
                        if !mini {
                            let count = st.updates.iter().filter(|u| !u.read).count();
                            assert!(count > 0);
                            {
                                let badge = manga_core::ui::badge_text(count as i32);
                                assert!(text.iter().any(|t| t.text == badge && bar.contains(t.x + t.width * 0.5, t.baseline - t.em_px * 0.5)));
                            }
                        }
                        let names = st.script_targets();
                        for tab in MainTab::ALL {
                            assert!(manga_core::ui::ui_script::find(&names, tab.label(), None).is_ok());
                        }
                    } else {
                        assert!(!labels.is_empty());
                    }
                }
                drop(db);
            }
        }
    }
}

#[test]
fn phone_list_scroll_padding_tracks_the_actual_bar() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for look in [Look::Modern, Look::Classic] {
        for bottom in [0.0, 16.0, 34.0, 40.0] {
            let (_db, mut st) = state(true, true, PHONE.0, PHONE.1, PHONE.2);
            st.settings.look = look;
            st.settings.library_display = manga_core::model::LibraryDisplay::List;
            st.bot_ins = bottom * st.density;
            picture(&gl, &mut r, &mut pages, &mut st, (PHONE.0 as u32, PHONE.1 as u32), "tab-padding");
            let top = st.library_flow_layout().unwrap().grid_top;
            let rows = st.visible_library_shared().len() as f32 * manga_core::ui::LIST_ROW_DP * st.density;
            let expected = (rows + 24.0 * st.density - (st.full_bar_rect().y - top)).max(0.0);
            assert!((st.max_scroll - expected).abs() < 0.01);
        }
    }
}
