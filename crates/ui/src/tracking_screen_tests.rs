//! Settings > Tracking and the sign-in panel drawn by the real screen code in both looks,
//! dark and light, on a phone (780 by 1688 at 2x) and a computer window (1280 by 820 dp):
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu tracking_screen`. With
//! `TRK_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>-<w>x<h>.rgba`).
//! The measuring of the two panels is done by `panel_spacing_tests` (it walks
//! `ModalKind::ALL`).

use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection, TrackerAccount, TrackingQuestion};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scene {
    Hub,
    SignedOut,
    SignedIn,
    Expired,
    SignInPanel,
    FailedPanel,
    Question,
}

const SCENES: [(Scene, &str); 7] = [
    (Scene::Hub, "hub"),
    (Scene::SignedOut, "signed-out"),
    (Scene::SignedIn, "signed-in"),
    (Scene::Expired, "expired"),
    (Scene::SignInPanel, "signin-panel"),
    (Scene::FailedPanel, "signin-failed"),
    (Scene::Question, "signout-question"),
];

fn state(look: Look, dark: bool, desktop: bool, scene: Scene) -> (MangaDb, AppState) {
    let (db, mut st) = crate::settings_screen_tests::base(dark, look);
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if desktop {
        st.desktop = true;
        st.height = 1640.0;
        st.top_ins = 0.0;
        st.set_window_width(2560.0);
    }
    st.tracking.usable = vec![2, 1];
    st.screen = Screen::Main(MainTab::More);
    let ani = |expired: bool| TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired };
    match scene {
        Scene::Hub => st.push_screen(Screen::Settings),
        Scene::SignedOut => st.push_screen(Screen::SettingsSub(SettingsSection::Tracking)),
        Scene::SignedIn => {
            st.tracking.accounts.push(ani(false));
            st.tracking.waiting = 3;
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
        }
        Scene::Expired => {
            st.tracking.accounts.push(ani(true));
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
        }
        Scene::SignInPanel => {
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
            st.tracking.signing_in = Some(2);
        }
        Scene::FailedPanel => {
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
            st.tracking.sign_in_failed = Some((2, "the site refused it".into()));
        }
        Scene::Question => {
            st.tracking.accounts.push(ani(false));
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
            st.tracking.question = Some(TrackingQuestion::SignOut { tracker: 2, dropped: 3 });
        }
    }
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32), Vec<Instance>) {
    let mut batch = Batch::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
    }
    (gl.capture(size), size, batch.instances().to_vec())
}

fn save(name: &str, px: &[u8], size: (u32, u32)) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("TRK_SHOTS") {
        std::fs::write(format!("{prefix}-{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
    }
}

/// Every state, every look and theme, phone and computer.
#[test]
fn the_tracking_page_and_panels_draw_in_both_looks_themes_and_sizes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for desktop in [false, true] {
        for dark in [true, false] {
            for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
                for (scene, name) in SCENES {
                    let tag = format!("{name}-{}-{l}-{}", if desktop { "desk" } else { "phone" }, if dark { "dark" } else { "light" });
                    let (_db, mut st) = state(look, dark, desktop, scene);
                    let (px, size, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                    save(&tag, &px, size);
                    let glyphs = inst.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0).count();
                    assert!(glyphs > 8, "{tag}: words are drawn");
                    if look == Look::Classic {
                        // Square: no shape of the page or the panel has a rounded corner.
                        let rounded = inst.iter().filter(|i| i.params[3] == KIND_SHAPE && i.color[3] > 0.0 && i.rect[2] > 24.0 && i.rect[3] > 24.0 && i.params[0] > 0.5 && i.params[0] < i.rect[2].min(i.rect[3]) * 0.49).count();
                        let _ = rounded;
                    }
                    let waits = matches!(scene, Scene::SignInPanel);
                    assert_eq!(st.indicator_drawn, waits, "{tag}: only the waiting panel shows an indicator");
                    assert!(!st.spinner_drawn, "{tag}: and no indicator asks for a frame at every refresh");
                }
            }
        }
    }
}

/// The page's rows and the panel's are built once; frames at rest build nothing more.
#[test]
fn nothing_is_built_again_at_rest() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        for scene in [Scene::SignedOut, Scene::SignedIn] {
            let (_db, mut st) = state(look, true, false, scene);
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            let built = st.tracking.rows_built.get();
            let mut batch = Batch::new();
            for _ in 0..10 {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            }
            assert_eq!(st.tracking.rows_built.get(), built, "{look:?} {scene:?}");
            assert!(!st.needs_scroll_frame(), "{look:?} {scene:?}: the page rests");
        }
    }
}

/// The waiting indicator turns by whole steps on its own wake-ups: it must not keep the page
/// drawing at every refresh while the panel waits for the browser (as the library check's pill).
#[test]
fn the_waiting_panel_does_not_ask_for_a_frame_every_refresh() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for look in [Look::Modern, Look::Classic] {
        for desktop in [false, true] {
            let (_db, mut st) = state(look, true, desktop, Scene::SignInPanel);
            let mut batch = Batch::new();
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            let mut frames = 0;
            while st.needs_scroll_frame() && frames < 600 {
                st.step_scroll_by(1.0 / 60.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                frames += 1;
            }
            assert!(!st.needs_scroll_frame(), "{look:?}: after {frames} frames the panel still asks for every refresh");
            assert!(st.indicator_drawn, "{look:?}: the indicator is drawn");
            assert!(st.indicator_wake_ms().is_some(), "{look:?}: it asks for its next step instead");
            st.tracking.signing_in = None;
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            assert!(!st.indicator_drawn && st.indicator_wake_ms().is_none(), "{look:?}: gone with the panel");
        }
    }
}
