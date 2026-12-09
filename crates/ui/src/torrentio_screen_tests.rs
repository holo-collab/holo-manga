//! The Torrentio add-on's settings page, its two pick lists and the first-use notice, drawn
//! by the real screen code in both looks, dark and light, on a phone (780 by 1688 at 2x) and
//! a computer window (1280 by 820 dp):
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu torrentio_screen`. With
//! `TIO_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`, window
//! size in the name's size part). The measuring of the notice as a panel is done by
//! `panel_spacing_tests` (it walks `ModalKind::ALL`).

use manga_core::addons::Addon;
use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::{AppState, Choice, MainTab, ModalKind, Screen, SettingsSection};
use manga_draw::batch::{Batch, Instance};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

fn state(look: Look, dark: bool, desktop: bool) -> (MangaDb, AppState) {
    let (db, mut st) = crate::settings_screen_tests::base(dark, look);
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if desktop {
        st.desktop = true;
        st.height = 1640.0;
        st.top_ins = 0.0;
        st.set_window_width(2560.0);
    }
    st.on_torrentio_present(true);
    st.screen = Screen::Main(MainTab::More);
    st.open_addons();
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32)) {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    // The page slides in and the glass settles on the frame clock: step it to rest.
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    px = gl.capture(size);
    (px, size)
}

fn save(name: &str, px: &[u8], size: (u32, u32)) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("TIO_SHOTS") {
        std::fs::write(format!("{prefix}-{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
    }
}

fn rest_shapes(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<Instance>, bool) {
    let mut batch = Batch::new();
    draw_app(gl, r, pages, &mut batch, st);
    let wants_after_one = st.needs_scroll_frame();
    manga_platform::render::settle_frames(10, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    (batch.instances().to_vec(), wants_after_one)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1_000, db);
    st.on_touch(2, x, y, 1_030, db);
}

fn inside(r: Rect, w: f32, h: f32) -> bool {
    r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= w + 0.5 && r.y + r.h <= h + 0.5
}

/// Every state, every look and theme, phone and computer.
#[test]
fn the_page_the_lists_and_the_notice_in_both_looks_themes_and_sizes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for desktop in [false, true] {
        for dark in [true, false] {
            for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
                let tag = format!("{}-{l}-{}", if desktop { "desk" } else { "phone" }, if dark { "dark" } else { "light" });
                let (db, mut st) = state(look, dark, desktop);
                // The add-on's row with its two buttons.
                let (px, sz) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("row-{tag}"), &px, sz);
                let row = st.addon_rows().into_iter().find(|x| x.addon == Addon::Torrentio).unwrap();
                assert_eq!(row.buttons.len(), 1, "one text button");
                let (a, b) = (row.more.expect("the dots"), row.buttons[0].0);
                assert!(a.x + a.w <= b.x && (a.y, a.h) == (b.y, b.h), "{tag}: two buttons side by side, one line");
                assert!(a.x > row.text_x + 60.0 * st.density, "{tag}: they leave room for the words");
                // Settings opens from the button, by a real tap.
                let fs = st.frame_shift();
                tap(&mut st, &db, b.x + fs + b.w * 0.5, b.y + b.h * 0.5);
                assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Torrentio), "{tag}");
                let (page, sz) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("page-{tag}"), &page, sz);
                // Another settings page, for the board's side-by-side measuring.
                let mut other = state(look, dark, desktop).1;
                other.screen = Screen::SettingsSub(SettingsSection::Browse);
                other.scroll_y = 0.0;
                let (px, osz) = shot(&gl, &mut r, &mut pages, &mut other);
                save(&format!("browse-{tag}"), &px, osz);
                let rows = st.settings_rows(SettingsSection::Torrentio);
                assert_eq!(rows.len(), if desktop { 6 } else { 7 }, "{tag}");
                // The page's rows share the shared rows' left edge and width.
                let first = st.settings_row_rect(SettingsSection::Torrentio, 0);
                for i in 1..rows.len() {
                    let r2 = st.settings_row_rect(SettingsSection::Torrentio, i);
                    assert_eq!((r2.x, r2.w), (first.x, first.w), "{tag}: row {i} shares the edge");
                    assert!(r2.y >= first.y + first.h - 0.5, "{tag}: rows run down the page");
                }
                // Each list, opened by a tap on its row, hangs inside the window and ticks the current value.
                for (idx, choice) in [(0usize, Choice::TorrentioStore), (1, Choice::TorrentioUpload)] {
                    let row = st.settings_row_rect(SettingsSection::Torrentio, idx);
                    let fs = st.frame_shift();
                    tap(&mut st, &db, row.x + fs + row.w * 0.5, row.y + row.h * 0.5);
                    assert_eq!(st.choice_menu.map(|c| c.0), Some(choice), "{tag}");
                    let (kind, rect) = st.modal_shape().unwrap();
                    assert_eq!(kind, ModalKind::Choice);
                    assert!(inside(Rect::new(rect.x + fs, rect.y, rect.w, rect.h), st.window_w().max(st.width), st.height), "{tag}: {choice:?} list {rect:?} in the window");
                    let lines = st.choice_rows();
                    assert_eq!(lines.len(), 5, "{tag}");
                    assert_eq!(lines.iter().filter(|x| x.2).count(), 1, "{tag}: one value ticked");
                    let name = if idx == 0 { "store-list" } else { "upload-list" };
                    let (px, sz) = shot(&gl, &mut r, &mut pages, &mut st);
                    save(&format!("{name}-{tag}"), &px, sz);
                    if look == Look::Classic {
                        let (s, wants) = rest_shapes(&gl, &mut r, &mut pages, &mut st);
                        let bad = crate::classic_layout_screen_tests::bad_shapes(&s, st.density);
                        assert!(bad.is_empty() && !wants, "{tag} {name}: Classic is flat and still: {bad:?}");
                    }
                    // A pick closes it and changes the row.
                    let pick = lines[4].0;
                    tap(&mut st, &db, pick.x + fs + pick.w * 0.5, pick.y + pick.h * 0.5);
                    assert!(st.choice_menu.is_none(), "{tag}");
                }
                assert_eq!(st.torrentio_store_gb(), 50);
                assert_eq!(st.settings.torrentio_up_kbps, 0);
                if look == Look::Classic {
                    let (s, wants) = rest_shapes(&gl, &mut r, &mut pages, &mut st);
                    let bad = crate::classic_layout_screen_tests::bad_shapes(&s, st.density);
                    assert!(bad.is_empty() && !wants, "{tag} page: Classic is flat and still: {bad:?}");
                }
                // The notice, from the first open of the add-on's source.
                let (db, mut st) = state(look, dark, desktop);
                st.screen = Screen::Main(MainTab::Browse);
                st.open_source(manga_core::addons::torrentio_sources().remove(0));
                assert!(st.torrentio_notice);
                // The page behind is loading its list (a spinner moves): the notice is what is measured.
                st.browse_loading = false;
                let (px, sz) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("notice-{tag}"), &px, sz);
                // It is really drawn: the same page without it differs a lot.
                let mut behind = state(look, dark, desktop).1;
                behind.screen = Screen::Main(MainTab::Browse);
                behind.settings.torrentio_notice_seen = true;
                behind.open_source(manga_core::addons::torrentio_sources().remove(0));
                behind.browse_loading = false;
                let (plain, _) = shot(&gl, &mut r, &mut pages, &mut behind);
                let diff = px.iter().zip(&plain).filter(|(a, b)| a != b).count();
                assert!(diff > 20_000, "{tag}: the notice changed only {diff} bytes of the picture");
                let (b, ok) = st.torrentio_notice_rects().unwrap();
                assert!(inside(b, st.width, st.height) && inside(ok, st.width, st.height), "{tag}: notice {b:?} in the window");
                assert!(ok.y + ok.h <= b.y + b.h && ok.x >= b.x && ok.x + ok.w <= b.x + b.w, "{tag}: the button is in the box");
                if look == Look::Classic {
                    let (s, wants) = rest_shapes(&gl, &mut r, &mut pages, &mut st);
                    let bad = crate::classic_layout_screen_tests::bad_shapes(&s, st.density);
                    assert!(bad.is_empty() && !wants, "{tag} notice: Classic is flat and still: {bad:?}");
                }
                let fs = st.frame_shift();
                tap(&mut st, &db, ok.x + fs + ok.w * 0.5, ok.y + ok.h * 0.5);
                assert!(!st.torrentio_notice);
            }
        }
    }
}
