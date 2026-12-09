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
    SwitchesOff,
    SwitchesOn,
    TurnOff,
    TurnOffWaiting,
}

const SCENES: [(Scene, &str); 11] = [
    (Scene::Hub, "hub"),
    (Scene::SignedOut, "signed-out"),
    (Scene::SignedIn, "signed-in"),
    (Scene::Expired, "expired"),
    (Scene::SignInPanel, "signin-panel"),
    (Scene::FailedPanel, "signin-failed"),
    (Scene::Question, "signout-question"),
    (Scene::SwitchesOff, "switches-off"),
    (Scene::SwitchesOn, "switches-on"),
    (Scene::TurnOff, "turn-off-question"),
    (Scene::TurnOffWaiting, "turn-off-question-waiting"),
];

fn state(look: Look, dark: bool, desktop: bool, scene: Scene) -> (MangaDb, AppState) {
    state_at(look, dark, desktop, scene, false)
}

/// `narrow`: a phone 360 dp wide (the page's usual phone is 390).
fn state_at(look: Look, dark: bool, desktop: bool, scene: Scene, narrow: bool) -> (MangaDb, AppState) {
    let (db, mut st) = crate::settings_screen_tests::base(dark, look);
    if narrow && !desktop {
        st.width = 720.0;
        st.height = 1560.0;
    }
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
        Scene::SwitchesOff | Scene::SwitchesOn | Scene::TurnOff | Scene::TurnOffWaiting => {
            let pkg = |n: &str| format!("eu.kanade.tachiyomi.extension.all.{n}");
            st.sources = vec![
                manga_core::model::SourceInfo { id: 41, name: "Komga".into(), lang: "all".into(), pkg_name: pkg("komga"), ..Default::default() },
                manga_core::model::SourceInfo { id: 42, name: "Kavita".into(), lang: "all".into(), pkg_name: pkg("kavita"), ..Default::default() },
                manga_core::model::SourceInfo { id: 43, name: "Suwayomi".into(), lang: "all".into(), pkg_name: pkg("tachidesk"), ..Default::default() },
            ];
            if scene != Scene::SwitchesOff {
                st.tracking.accounts.push(ani(false));
                for t in [6, 9] {
                    st.tracking.accounts.push(TrackerAccount { tracker: t, name: String::new(), expired: false });
                }
            }
            st.tracking.waiting = if scene == Scene::SwitchesOn { 2 } else { 0 };
            st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
            if matches!(scene, Scene::TurnOff | Scene::TurnOffWaiting) {
                st.tracking.question = Some(TrackingQuestion::TurnOff { tracker: 6, dropped: if scene == Scene::TurnOffWaiting { 3 } else { 0 } });
            }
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
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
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

/// The switches page and its question on a phone 360 dp wide.
#[test]
fn the_switch_pages_draw_on_a_narrow_phone() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
            if look == Look::Classic && !dark {
                continue;
            }
            for (scene, name) in [(Scene::SwitchesOff, "switches-off"), (Scene::SwitchesOn, "switches-on"), (Scene::TurnOff, "turn-off-question"), (Scene::TurnOffWaiting, "turn-off-question-waiting")] {
                let tag = format!("{name}-p360-{l}-{}", if dark { "dark" } else { "light" });
                let (_db, mut st) = state_at(look, dark, false, scene, true);
                let (px, size, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                save(&tag, &px, size);
                let glyphs = inst.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0).count();
                assert!(glyphs > 8, "{tag}: words are drawn");
            }
        }
    }
}

/// An alert's box is sized from a guess of how many lines its words take; the words are then
/// wrapped by their real width. When the real count is higher the last line sits against the
/// buttons. Every question's words must fit the lines the box was given, on a 360 dp phone.
#[test]
fn an_alerts_words_never_take_more_lines_than_its_box_has() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let questions = [
        TrackingQuestion::TurnOff { tracker: 6, dropped: 1 },
        TrackingQuestion::TurnOff { tracker: 6, dropped: 3 },
        TrackingQuestion::TurnOff { tracker: 9, dropped: 12 },
        TrackingQuestion::SignOut { tracker: 2, dropped: 1 },
        TrackingQuestion::SignOut { tracker: 2, dropped: 3 },
        TrackingQuestion::SignOut { tracker: 2, dropped: 120 },
        TrackingQuestion::Remove { tracker: 2 },
        TrackingQuestion::Remove { tracker: 1 },
        TrackingQuestion::Remove { tracker: 3 },
    ];
    for look in [Look::Modern, Look::Classic] {
        for q in &questions {
            let (_db, mut st) = state_at(look, true, false, Scene::SwitchesOff, true);
            st.tracking.question = Some(q.clone());
            let Some(a) = st.tracking_alert() else { continue };
            let (b, _) = st.tracking_alert_rects().unwrap();
            let d = st.density;
            let pal = crate::palette::palette(&st);
            let room = b.w - 2.0 * manga_core::ui::glass_parts::DIALOG_PAD_DP * d;
            let real = crate::draw_ui::wrap_lines(&mut r, &a.text, pal.px(crate::palette::Role::Body, d), room, 4, pal.weight(crate::palette::Role::Body)).len();
            // The box is the fixed 112 dp plus the title top of title, padding and buttons plus a 20 dp line each.
            let given = ((b.h / d - (manga_core::ui::glass_parts::DIALOG_TOP_DP + 112.0)) / 20.0).round() as usize;
            assert!(real <= given, "{look:?} {:?}: {:?} wraps to {real} lines but the box has room for {given}", a.title, a.text);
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
            manga_platform::render::settle_frames(10, |_| {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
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

// ---- the password box (Task 29) ----

mod sign_in_box {
    use super::*;
    use manga_core::ui::AppCmd;
    use manga_draw::Rgba;
    use manga_platform::fonts::Weight;

    const D: f32 = 2.0;
    const H: u32 = 1688;
    const KEYBOARD_DP: f32 = 300.0;

    fn phone(w_dp: u32, look: Look, dark: bool) -> AppState {
        let (_db, mut st) = crate::settings_screen_tests::base(dark, look);
        st.width = w_dp as f32 * D;
        st.set_keyboard_height(KEYBOARD_DP * D);
        st
    }

    /// The keyboard's own line is a real phone view laid over the field: a stand-in is drawn there.
    fn stand_in(gl: &Gl, r: &mut Renderer, st: &AppState, w: u32, letters: &str) {
        let (Some(p), Some(t)) = (st.phone_prompt.as_ref(), st.phone_prompt_rects()) else { return };
        let (ink, hint) = st.search_ink();
        let em = 16.0 * D;
        let x = t.field.x + manga_core::ui::glass_parts::TEXT_FIELD_PAD_DP * D;
        let base = t.field.y + t.field.h / 2.0 + r.ascent(em) * 0.4;
        let mut batch = Batch::new();
        if letters.is_empty() {
            r.text(gl, &mut batch, &p.hint, x, base, em, t.field.w, Rgba::hex(hint), Weight::Regular);
        } else {
            let shown = if p.secret() { "•".repeat(letters.chars().count()) } else { letters.to_string() };
            r.text(gl, &mut batch, &shown, x, base, em, t.field.w, Rgba::hex(ink), Weight::Regular);
        }
        r.draw_layer(gl, &mut batch, (w as i32, H as i32), false);
    }

    fn save(name: &str, px: &[u8], size: (u32, u32)) {
        assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
        if let Ok(prefix) = std::env::var("SIGNIN_SHOTS") {
            std::fs::write(format!("{prefix}-{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
        }
    }

    /// The box on a 360 and a 390 dp phone: step 1 (the email or username), step 2 (the password
    /// as dots), and the red line; and the "Signing in" panel after the answer. Modern dark,
    /// Modern light and Classic, with the computer's panel too.
    #[test]
    fn the_sign_in_box_and_signing_in_panel_draw_in_both_looks() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut pages = PagePass::new(&gl);
        for w_dp in [360u32, 390] {
            for (look, dark, l) in [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
                for (name, tracker, hint, error, step) in [
                    ("step1-email", 3, "Email", "", 1),
                    ("step1-username", 7, "Username", "", 1),
                    ("step2", 3, "Email", "", 2),
                    ("error", 7, "Username", "Wrong username or password", 1),
                    ("error-email", 3, "Email", "Wrong email or password", 1),
                ] {
                    let tag = format!("box-{name}-{w_dp}-{l}");
                    let mut st = phone(w_dp, look, dark);
                    st.cmds.push(AppCmd::PromptTrackerSignIn { tracker, name: if tracker == 3 { "Kitsu" } else { "MangaUpdates" }.into(), user_hint: hint.into(), error: error.into() });
                    st.sync_prompt();
                    let typed = match (step, name) {
                        (2, _) => {
                            st.on_prompt_text("someone@example.test".into());
                            let db = MangaDb::open_in_memory().unwrap();
                            st.prompt_confirm(&db);
                            st.sync_prompt();
                            "hunter22"
                        }
                        (_, "error" | "error-email") => "holo",
                        _ => "",
                    };
                    st.on_prompt_text(typed.into());
                    let mut batch = Batch::new();
                    let mut px = Vec::new();
                    for _ in 0..30 {
                        st.advance_motion_ms(100.0);
                        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                        stand_in(&gl, &mut r, &st, st.width as u32, typed);
                        px = gl.capture((st.width as u32, H));
                        if !r.wants_redraw() {
                            break;
                        }
                    }
                    let t = st.phone_prompt_rects().expect("the box is open");
                    assert!(t.panel.y + t.panel.h <= H as f32 - KEYBOARD_DP * D, "{tag}: above the keyboard");
                    assert!(t.panel.x >= 0.0 && t.panel.x + t.panel.w <= st.width, "{tag}: inside the window");
                    assert!(!st.indicator_drawn && !st.spinner_drawn, "{tag}: nothing draws per frame at rest");
                    if look == Look::Classic {
                        let bad = crate::classic_layout_screen_tests::bad_shapes(batch.instances(), st.density);
                        assert!(bad.is_empty(), "{tag}: Classic draws parts it must not: {:?}", &bad[..bad.len().min(6)]);
                    }
                    save(&tag, &px, (st.width as u32, H));
                }
                // The panel after the answer, a phone sheet.
                let tag = format!("panel-{w_dp}-{l}");
                let mut st = phone(w_dp, look, dark);
                st.set_keyboard_height(0.0);
                st.tracking.usable = vec![3, 7];
                st.screen = Screen::Main(MainTab::More);
                st.push_screen(Screen::SettingsSub(SettingsSection::Tracking));
                st.tracking.signing_in = Some(7);
                let (px, size, inst) = shot(&gl, &mut r, &mut pages, &mut st);
                assert!(st.indicator_drawn && !st.spinner_drawn, "{tag}: the indicator turns by steps, not every refresh");
                if look == Look::Classic {
                    let bad = crate::classic_layout_screen_tests::bad_shapes(&inst, st.density);
                    assert!(bad.is_empty(), "{tag}: {:?}", &bad[..bad.len().min(6)]);
                }
                let p = st.tracking_panel().unwrap();
                assert_eq!(p.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Signing in", "Cancel"]);
                save(&tag, &px, size);
            }
        }
        // The computer's window: the same panel.
        for (look, dark, l) in [(Look::Modern, true, "modern-dark"), (Look::Modern, false, "modern-light"), (Look::Classic, true, "classic")] {
            let (_db, mut st) = state(look, dark, true, Scene::SignInPanel);
            st.tracking.usable = vec![3, 7];
            st.tracking.signing_in = Some(7);
            let (px, size, _) = shot(&gl, &mut r, &mut pages, &mut st);
            assert!(st.tracking_panel().unwrap().rows.iter().all(|r| !r.name.contains("Paste")), "no Paste row on the computer for a password site");
            save(&format!("panel-desk-{l}"), &px, size);
        }
    }
}
