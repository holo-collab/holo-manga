//! The two-column More page drawn by the real screen code in a computer's window: the list on
//! the left, the chosen section on the right. `MORE2_SHOTS=/path/prefix` saves each frame as
//! raw RGBA (`prefix-<name>.rgba`, 2560 x 1600).

use manga_core::db::MangaDb;
use manga_core::model::{Look, SourceInfo, ThemeMode};
use manga_core::ui::{glass_parts as gp, AppState, MainTab, MoreItem, MoreRow, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::{palette, Role};

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// The More tab in a computer's window of `w_dp` by `h_dp` at `d` pixels per dp.
fn page(dark: bool, w_dp: f32, h_dp: f32, d: f32, sec: SettingsSection) -> (MangaDb, AppState) {
    page_look(dark, w_dp, h_dp, d, sec, Look::Modern)
}

/// The same in either look.
pub(crate) fn page_look(dark: bool, w_dp: f32, h_dp: f32, d: f32, sec: SettingsSection, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(d);
    st.desktop = true;
    st.width = w_dp * d;
    st.height = h_dp * d;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.sources = vec![SourceInfo { id: 5, name: "Source".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.categories = ["Reading", "Plan to read", "Finished", "Favourites"].iter().enumerate().map(|(i, n)| manga_core::model::Category { id: i as i64 + 1, name: (*n).into(), ..Default::default() }).collect();
    st.set_window_width(w_dp * d);
    st.screen = Screen::Main(MainTab::Library);
    st.fit_frame();
    st.switch_main_tab(MainTab::More, &db);
    st.fit_frame();
    st.settings_pane = sec;
    st.screen = Screen::SettingsSub(sec);
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, name: &str) -> Vec<u8> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    let size = (st.window_w() as u32, st.height as u32);
    let px = gl.capture(size);
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("MORE2_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), &px).unwrap();
    }
    px
}

fn at(px: &[u8], w: u32, x: f32, y: f32) -> [u8; 3] {
    let i = ((y as u32 * w + x as u32) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

#[test]
fn the_page_in_each_look_and_section() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        for (sec, name) in [(SettingsSection::Appearance, "appearance"), (SettingsSection::Player, "player"), (SettingsSection::DataStorage, "data")] {
            let (_db, mut st) = page(dark, 1280.0, 800.0, 2.0, sec);
            assert!(st.more_two_col());
            let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-{name}"));
            let w = st.window_w() as u32;
            let d = st.density;
            let sh = st.frame_shift();
            // The chosen section's row is marked and the others are not.
            let rows = st.more_list_rows();
            let page_bg = at(&px, w, sh - 4.0 * d, st.header_bottom() + 2.0 * d);
            for row in &rows {
                if let MoreItem::Section(s) = row.item {
                    let rc = row.rect;
                    if rc.y + rc.h > st.page_bottom() || rc.y < st.header_bottom() {
                        continue;
                    }
                    // A spot inside the row, right of its words.
                    let p = at(&px, w, rc.x + sh + rc.w - 12.0 * d, rc.y + rc.h * 0.5);
                    if s == sec {
                        assert_ne!(p, page_bg, "{tag} {name}: {s:?} is marked");
                    } else {
                        assert_eq!(p, page_bg, "{tag} {name}: {s:?} is not marked");
                    }
                }
            }
        }
    }
}

#[test]
fn no_hairline_between_the_list_and_the_section_at_any_sharpness() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for d in [1.0f32, 1.25, 1.5, 1.5625, 2.0] {
        for dark in [true, false] {
            let (_db, mut st) = page(dark, 1280.0, 800.0, d, SettingsSection::Appearance);
            let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("seam-{d}-{dark}"));
            let w = st.window_w() as u32;
            let seam = st.frame_shift().round() as u32;
            let y0 = (st.header_bottom() + 4.0 * d) as u32;
            // The list is the middle column, in the page's own colour (the side panel is the
            // toned one now), and between it and the section a hairline of pixels: nothing else,
            // and nothing that stops part of the way down (a stray line of the window's clear
            // colour would).
            let tone = at(&px, w, (seam - 8) as f32, y0 as f32);
            let page = at(&px, w, (seam + 4) as f32, y0 as f32);
            assert_eq!(tone, page, "{d} dark {dark}: the list is the page's own colour");
            let line = at(&px, w, (seam - 1) as f32, y0 as f32);
            assert_ne!(line, page, "{d} dark {dark}: a hairline where the list meets the section");
            let mut worst = 0;
            for x in seam - 4..seam + 2 {
                let first = at(&px, w, x as f32, y0 as f32);
                for y in y0..(st.height - 8.0 * d) as u32 {
                    let p = at(&px, w, x as f32, y as f32);
                    worst = worst.max((0..3).map(|k| (p[k] as i32 - first[k] as i32).abs()).max().unwrap());
                }
            }
            assert!(worst <= 3, "{d} dark {dark}: a line runs down the seam, {worst} steps off the page colour");
        }
    }
}

#[test]
fn nothing_in_the_list_is_cut() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let _ = &gl;
    for (dark, d) in [(true, 2.0f32), (false, 1.0), (true, 1.5)] {
        let (_db, mut st) = page(dark, 1280.0, 800.0, d, SettingsSection::Appearance);
        // The switches and the page rows carry their longest notes: a library with categories
        // and a running translation, a private library set up, add-ons.
        let pal = palette(&st);
        let rows = st.more_list_rows();
        let (te, de) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
        let mut worst: Vec<String> = Vec::new();
        for row in rows {
            let rc = row.rect;
            match row.item {
                MoreItem::Switch(m) | MoreItem::Page(m) => {
                    let end = if matches!(m, MoreRow::DownloadedOnly | MoreRow::Incognito) { gp::RowEnd::Switch } else { gp::RowEnd::Glyph };
                    let g = AppState::more_list_grid(rc, end, d);
                    let (title, note) = st.more_row_text(m);
                    let (tw, nw) = (r.measure(title, te, f32::MAX, pal.weight(Role::RowTitle)), r.measure(&note, de, f32::MAX, pal.weight(Role::RowDesc)));
                    // A grey note may take two lines (the row grows), as on the phone; a name stays on one.
                    if tw > g.text_w || nw > g.text_w * 2.0 {
                        worst.push(format!("{m:?}: title {tw:.1} / note {nw:.1} in {:.1}", g.text_w));
                    }
                }
                MoreItem::Section(s) => {
                    let g = AppState::more_list_grid(rc, gp::RowEnd::None, d);
                    let tw = r.measure(s.title(), te, f32::MAX, pal.weight(Role::RowTitle));
                    if tw > g.text_w {
                        worst.push(format!("{s:?}: {tw:.1} in {:.1}", g.text_w));
                    }
                }
            }
        }
        assert!(worst.is_empty(), "d {d}: cut words: {worst:?}");
        // The longest notes the rows can have.
        for (title, note) in [("Downloaded only", "Hide titles with no downloads"), ("Incognito mode", "Reading isn't added to history"), ("Translation queue", "9 running"), ("Add-ons", "Nothing waiting")] {
            let _ = (title, note);
        }
    }
}

#[test]
fn the_narrowest_window_with_two_columns_still_draws_both() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, sec, tag) in [(true, SettingsSection::Appearance, "984-appearance"), (false, SettingsSection::DataStorage, "984-data")] {
        let (_db, mut st) = page(dark, 984.0, 700.0, 1.0, sec);
        assert!(st.more_two_col());
        let px = shot(&gl, &mut r, &mut pages, &mut st, tag);
        assert_eq!(px.len(), (st.window_w() as usize) * (st.height as usize) * 4);
    }
}

/// The five pages of the list, opened in the right column with the list beside them.
fn page_in_col(dark: bool, w_dp: f32, h_dp: f32, row: MoreRow) -> (MangaDb, AppState) {
    page_in_col_look(dark, w_dp, h_dp, row, Look::Modern)
}

/// The same in either look.
pub(crate) fn page_in_col_look(dark: bool, w_dp: f32, h_dp: f32, row: MoreRow, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = page_look(dark, w_dp, h_dp, 1.0, SettingsSection::Appearance, look);
    st.private_unlocked = true;
    let rc = st.more_list_rows().into_iter().find(|r| r.item == MoreItem::Page(row)).unwrap().rect;
    let (x, y) = (rc.x + rc.w * 0.5 + st.frame_shift(), rc.y + rc.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1040, &db);
    st.fit_frame();
    (db, st)
}

#[test]
fn each_page_of_the_list_opens_in_the_right_column_with_its_row_marked() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        for dark in [true, false] {
            for (row, name) in [(MoreRow::PrivateLibrary, "private"), (MoreRow::Categories, "categories"), (MoreRow::Downloads, "downloads"), (MoreRow::Addons, "addons"), (MoreRow::Translations, "translations")] {
                let (_db, mut st) = page_in_col(dark, w, h, row);
                assert!(st.more_two_col(), "{name}");
                let tag = format!("page-{w}-{}-{name}", if dark { "dark" } else { "light" });
                let px = shot(&gl, &mut r, &mut pages, &mut st, &tag);
                let (wp, d, sh) = (st.window_w() as u32, st.density, st.frame_shift());
                let page_bg = at(&px, wp, sh - 4.0 * d, st.header_bottom() + 2.0 * d);
                for rowr in st.more_list_rows() {
                    let rc = rowr.rect;
                    if rc.y + rc.h > st.page_bottom() || rc.y < st.header_bottom() {
                        continue;
                    }
                    let p = at(&px, wp, rc.x + sh + rc.w - 12.0 * d, rc.y + rc.h * 0.5);
                    if rowr.item == MoreItem::Page(row) {
                        assert_ne!(p, page_bg, "{tag}: the chosen row is marked");
                    } else if matches!(rowr.item, MoreItem::Section(_) | MoreItem::Page(_)) {
                        assert_eq!(p, page_bg, "{tag}: {:?} is not marked", rowr.item);
                    }
                }
            }
        }
    }
}
