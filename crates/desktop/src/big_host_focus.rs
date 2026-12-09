//! Big-screen mode: the highlight over the window's own dialogs (the typing box) and a source's
//! settings panel. The app's core cannot see these, so the window gives them the controller (and
//! the keyboard twin) itself: the buttons the core queued while the window owned them come here,
//! directions move with the same step as every other page, and each press says what to do.

use manga_core::ui::{big_nav, AppState, Dir, PadButton};
use crate::prompt::Prompt;
use crate::settings_panel::SettingsPanel;
use manga_draw::batch::Batch;
use manga_draw::Rect;
use manga_platform::render::Renderer;

/// Which of the window's own screens has the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The typing box: its targets are the text line, Cancel and OK, in that order.
    Dialog,
    /// A source's settings panel: its targets are its clickable lines, top to bottom.
    Panel,
}

/// What a press asks the window to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostAct {
    Nothing,
    /// The highlight moved: draw again.
    Moved,
    /// A on the text line: the on-screen keyboard opens.
    OpenKeyboard,
    /// A on OK (or Menu): the dialog answers.
    Confirm,
    /// A on Cancel, or B: the dialog closes unanswered.
    Cancel,
    /// A on the panel's target with this index.
    Row(usize),
    /// B on the panel: leaves an open choice list, else closes it.
    Back,
}

/// The lit target's index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostFocus {
    pub index: usize,
}

impl HostFocus {
    /// Moves to the neighbour in `d`, by the shared step; false at an edge.
    pub fn moved(&mut self, d: Dir, targets: &[Rect]) -> bool {
        let Some(&from) = targets.get(self.index) else { return false };
        match big_nav::step(from, d, targets) {
            Some(i) if i != self.index => {
                self.index = i;
                true
            }
            _ => false,
        }
    }

    /// Keeps the index on a target that still exists.
    pub fn clamp(&mut self, count: usize) {
        self.index = self.index.min(count.saturating_sub(1));
    }
}

/// One button on the window's own screen.
pub fn decide(owner: Owner, focus: &mut HostFocus, b: PadButton, targets: &[Rect]) -> HostAct {
    focus.clamp(targets.len());
    match (owner, b) {
        (_, PadButton::Pad(d)) => if focus.moved(d, targets) { HostAct::Moved } else { HostAct::Nothing },
        (Owner::Dialog, PadButton::A) => match focus.index {
            0 => HostAct::OpenKeyboard,
            1 => HostAct::Cancel,
            _ => HostAct::Confirm,
        },
        (Owner::Dialog, PadButton::B) => HostAct::Cancel,
        (Owner::Dialog, PadButton::Menu) => HostAct::Confirm,
        (Owner::Panel, PadButton::A) if !targets.is_empty() => HostAct::Row(focus.index),
        (Owner::Panel, PadButton::B) => HostAct::Back,
        _ => HostAct::Nothing,
    }
}

/// The hints strip for either screen.
pub const HINTS: [(PadButton, &str); 2] = [(PadButton::A, "Select"), (PadButton::B, "Close")];

/// Which of the window's own screens has the controller now, if any: only in big-screen mode,
/// and not while the on-screen keyboard is open (the keyboard is the core's layer then).
pub fn owner(st: &AppState, prompt: Option<&Prompt>, settings: Option<&SettingsPanel>) -> Option<Owner> {
    if !st.big_on() || st.big.keyboard.is_some() {
        return None;
    }
    if prompt.is_some_and(|p| p.inline.is_none()) {
        Some(Owner::Dialog)
    } else if settings.is_some() {
        Some(Owner::Panel)
    } else {
        None
    }
}

/// The lit things of the screen, in the order `decide` expects.
pub fn targets(owner: Owner, st: &AppState, prompt: Option<&Prompt>, settings: Option<&SettingsPanel>) -> Vec<Rect> {
    match owner {
        Owner::Dialog => prompt.map(|p| p.targets(st)).unwrap_or_default(),
        Owner::Panel => settings.map(|p| p.targets(st.window_w(), crate::settings_panel::room_h(st), st.density)).unwrap_or_default(),
    }
}

/// Draws the window's own panel and dialog over the finished frame. In big-screen mode the
/// keyboard's page covers the window, so the panel stays away then; when a dialog or panel has
/// the controller its lit target gets the frame and the hints strip the page would have had.
pub fn draw_over(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, settings: Option<&SettingsPanel>, prompt: Option<&Prompt>, focus: HostFocus) {
    let owner = owner(st, prompt, settings);
    if owner.is_some() {
        // One flat black layer over the page, from the top bar to the hints strip: no cover, no
        // highlight of the page shows round the dialog or panel.
        let (w, h) = (st.window_w(), st.height);
        let bar = manga_core::ui::big_parts::top_bar_geom(w, h).bar;
        let strip = manga_core::ui::big_parts::hints_geom(w, h).strip;
        batch.clear();
        batch.rect(Rect::new(0.0, bar.y + bar.h, w, strip.y - (bar.y + bar.h)), manga_draw::Rgba::hex(manga_core::ui::big_parts::BG), 0.0);
        r.draw_layer(gl, batch, (w as i32, h as i32), false);
    }
    if !(st.big_on() && st.big.keyboard.is_some())
        && let Some(p) = settings
    {
        p.draw(gl, r, batch, st);
    }
    if let Some(p) = prompt {
        p.draw(gl, r, batch, st);
    }
    let Some(o) = owner else { return };
    let ts = targets(o, st, prompt, settings);
    batch.clear();
    if let Some(&t) = ts.get(focus.index.min(ts.len().saturating_sub(1))) {
        manga_ui::big_draw::focus_frame(batch, st, t);
    }
    manga_ui::big_draw::hints_for(gl, r, batch, st, &HINTS);
    r.draw_layer(gl, batch, (st.window_w() as i32, st.height as i32), false);
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    fn big(w: f32, h: f32) -> AppState {
        let mut st = AppState::new(1.0);
        st.desktop = true;
        st.set_window_width(w);
        st.height = h;
        st.big.on = true;
        st
    }

    fn dialog() -> Prompt {
        Prompt::dialog(1, "Name".into(), "Name".into(), "abc".into())
    }

    fn panel() -> SettingsPanel {
        let rows = json!([
            {"kind": "group", "key": null, "title": "Reading", "summary": "", "enabled": true, "value": null},
            {"kind": "switch", "key": "hd", "title": "High quality", "summary": "", "enabled": true, "value": false},
            {"kind": "list", "key": "lang", "title": "Language", "summary": "%s", "enabled": true, "value": "en", "entries": ["English", "Indonesian"], "values": ["en", "id"]},
            {"kind": "info", "key": "", "title": "About", "summary": "Sample text", "enabled": true, "value": null},
            {"kind": "text", "key": "token", "title": "Sign-in token", "summary": "", "enabled": true, "value": "xyz"},
            {"kind": "switch", "key": "off", "title": "Locked", "summary": "", "enabled": false, "value": true},
        ]);
        SettingsPanel::new(7, "Sample site".into(), &rows.to_string(), String::new())
    }

    #[test]
    fn a_dialogs_targets_are_its_field_cancel_and_ok() {
        let st = big(1280.0, 800.0);
        let p = dialog();
        let t = p.targets(&st);
        assert_eq!(t.len(), 3);
        let (ok, cancel) = p.buttons(&st).unwrap();
        assert_eq!((t[1], t[2]), (cancel, ok));
        assert!(t[0].y + t[0].h <= cancel.y, "the field is above the buttons");
    }

    /// The name-and-password sign-in of a list site is this same typing box: the controller owns
    /// it, A on the line opens the on-screen keyboard, OK moves from the name to the password
    /// (the box stays), B closes it unanswered, and nothing is a dead end.
    #[test]
    fn the_list_sites_sign_in_box_is_driven_by_the_controller() {
        for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
            let st = big(w, h);
            let mut p = Prompt::sign_in(17, 3, "Kitsu", "Email", "Wrong email or password");
            assert_eq!(owner(&st, Some(&p), None), Some(Owner::Dialog), "{w}x{h}: the box has the controller");
            let t = p.targets(&st);
            assert_eq!(t.len(), 3, "{w}x{h}: the line, Cancel and OK");
            let mut f = HostFocus::default();
            assert_eq!(decide(Owner::Dialog, &mut f, PadButton::A, &t), HostAct::OpenKeyboard);
            // Every target is reachable by the shared step.
            assert!(big_nav::reachable(0, &t).iter().all(|r| *r), "{w}x{h}");
            // OK with a name typed moves on to the password; the box is still open and still lit.
            p.insert("someone@example.test");
            let mut f = HostFocus { index: 2 };
            assert_eq!(decide(Owner::Dialog, &mut f, PadButton::A, &t), HostAct::Confirm);
            assert_eq!(p.submit(), None);
            assert!(p.secret && p.hint == "Password", "the second step asks for the password");
            assert_eq!(owner(&st, Some(&p), None), Some(Owner::Dialog), "{w}x{h}: still the controller's");
            assert_eq!(p.targets(&st).len(), 3);
            // B closes it unanswered, from either step.
            assert_eq!(decide(Owner::Dialog, &mut f, PadButton::B, &t), HostAct::Cancel);
            // While the on-screen keyboard is open the core owns the buttons, not the box.
            let mut kb = big(w, h);
            kb.big_open_keyboard(manga_core::ui::KeyboardFor::Dialog);
            assert_eq!(owner(&kb, Some(&p), None), None);
        }
    }

    #[test]
    fn the_dialog_moves_up_above_the_keyboard() {
        for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
            let mut st = big(w, h);
            let before = dialog().targets(&st);
            st.keyboard_h = 380.0;
            let p = dialog();
            let after = p.targets(&st);
            for r in &after {
                assert!(r.y + r.h <= h - 380.0, "{w}x{h}: {r:?} reaches into the keyboard");
            }
            assert!(after[2].y < before[2].y);
            assert!(p.field_rect(&st).y < before[0].y);
        }
    }

    #[test]
    fn host_focus_moves_with_the_shared_step() {
        let st = big(1280.0, 800.0);
        let t = dialog().targets(&st);
        let mut f = HostFocus::default();
        assert!(!f.moved(Dir::Up, &t), "the field is the top edge");
        assert!(f.moved(Dir::Down, &t));
        assert!(f.index == 1 || f.index == 2);
        let first = f.index;
        assert!(f.moved(if first == 1 { Dir::Right } else { Dir::Left }, &t));
        assert_ne!(f.index, first);
        assert!(!f.moved(Dir::Down, &t), "the buttons are the bottom edge");
        assert!(f.moved(Dir::Up, &t));
        assert_eq!(f.index, 0);
    }

    #[test]
    fn every_dialog_target_is_reachable_and_a_presses_the_right_one() {
        let st = big(1280.0, 800.0);
        let t = dialog().targets(&st);
        let mut f = HostFocus::default();
        assert_eq!(decide(Owner::Dialog, &mut f, PadButton::A, &t), HostAct::OpenKeyboard);
        decide(Owner::Dialog, &mut f, PadButton::Pad(Dir::Down), &t);
        let a = decide(Owner::Dialog, &mut f, PadButton::A, &t);
        assert!(matches!(a, HostAct::Cancel | HostAct::Confirm));
        let other = if a == HostAct::Cancel { Dir::Right } else { Dir::Left };
        decide(Owner::Dialog, &mut f, PadButton::Pad(other), &t);
        let b = decide(Owner::Dialog, &mut f, PadButton::A, &t);
        assert!(matches!(b, HostAct::Cancel | HostAct::Confirm) && a != b);
    }

    #[test]
    fn the_site_settings_panel_rows_are_targets() {
        let st = big(1280.0, 800.0);
        let p = panel();
        let room = crate::settings_panel::room_h(&st);
        assert!(room < 800.0, "the panel keeps clear of the hints strip");
        let t = p.targets(1280.0, room, st.density);
        // The heading, the plain information line and the locked row are not targets.
        assert_eq!(t.len(), 3);
        assert_eq!(p.target_lines(), vec![1, 2, 4]);
        let f = p.frame(1280.0, room, st.density);
        assert!(f.y + f.h <= room, "the panel ends above the strip");
        for r in &t {
            assert!(r.x >= f.x && r.x + r.w <= f.x + f.w && r.y >= f.y && r.y + r.h <= f.y + f.h, "{r:?} outside {f:?}");
        }
        for w in t.windows(2) {
            assert!(w[0].y + w[0].h <= w[1].y + 0.5, "rows do not overlap");
        }
    }

    #[test]
    fn a_choice_list_shows_all_its_choices_as_targets() {
        let st = big(1280.0, 800.0);
        let mut p = panel();
        p.click(2);
        assert_eq!(p.targets(1280.0, 800.0, st.density).len(), 2);
    }

    #[test]
    fn a_long_panel_scrolls_to_show_the_lit_row() {
        let rows: Vec<_> = (0..30).map(|i| json!({"kind": "switch", "key": format!("k{i}"), "title": format!("Setting {i}"), "summary": "", "enabled": true, "value": false})).collect();
        let mut p = SettingsPanel::new(7, "Sample site".into(), &json!(rows).to_string(), String::new());
        p.big = true;
        let (w, h, d) = (1280.0, 800.0, 1.0);
        let f = p.frame(w, h, d);
        let last = p.target_lines().len() - 1;
        p.reveal(last, w, h, d);
        let r = p.targets(w, h, d)[last];
        assert!(r.y >= f.y + 56.0 * d - 0.5 && r.y + r.h <= f.y + f.h - 8.0 * d + 0.5, "{r:?} not inside the list of {f:?}");
        p.reveal(0, w, h, d);
        assert_eq!(p.scroll, 0.0);
    }

    fn many_rows() -> SettingsPanel {
        let mut p = long_panel();
        p.big = true;
        p
    }

    /// Whole lines from the top (what the panel can show at rest) fill its list exactly: no half
    /// line is left out, so no empty band above and no strip below (past the foot padding).
    #[test]
    fn a_panel_too_tall_for_its_room_is_cut_to_whole_lines() {
        for d in [1.0f32, 1.65, 2.2, 2.46] {
            let p = many_rows();
            let (w, h) = (1280.0 * d / 1.65, 700.0 * d / 1.65);
            let f = p.frame(w, h, d);
            let list = f.h - 56.0 * d - 8.0 * d;
            let mut sum = 0.0;
            let lines = p.shown().len();
            let mut fits = lines == 0;
            for i in 0..lines {
                sum += if p.is_heading(i) { 40.0 * d } else { 60.0 * d };
                if (sum - list).abs() < 0.5 {
                    fits = true;
                }
            }
            assert!(fits, "d {d}: the list height {list} is not a whole number of lines");
        }
    }

    #[test]
    fn scrolling_to_a_row_lands_on_a_line_start() {
        for d in [1.0f32, 1.65, 2.46] {
            let mut p = many_rows();
            let (w, h) = (1280.0 * d / 1.65, 700.0 * d / 1.65);
            let last = p.target_lines().len() - 1;
            p.reveal(last, w, h, d);
            assert!(p.scroll > 0.0);
            let starts: Vec<f32> = (0..p.shown().len()).scan(0.0, |a, i| { let s = *a; *a += if p.is_heading(i) { 40.0 * d } else { 60.0 * d }; Some(s) }).collect();
            let max = starts.last().copied().unwrap_or(0.0);
            assert!(starts.iter().any(|s| (s - p.scroll).abs() < 0.5) || p.scroll >= max - 0.5, "d {d}: scroll {} is between lines", p.scroll);
            let t = p.targets(w, h, d)[last];
            let f = p.frame(w, h, d);
            assert!(t.y + t.h <= f.y + f.h - 8.0 * d + 0.5, "d {d}: the last row is not whole");
        }
    }

    #[test]
    fn b_cancels_a_dialog_and_backs_out_of_a_panel() {
        let st = big(1280.0, 800.0);
        let t = dialog().targets(&st);
        for i in 0..3 {
            let mut f = HostFocus { index: i };
            assert_eq!(decide(Owner::Dialog, &mut f, PadButton::B, &t), HostAct::Cancel);
        }
        let mut f = HostFocus::default();
        assert_eq!(decide(Owner::Panel, &mut f, PadButton::B, &[]), HostAct::Back);
        let t = panel().targets(1280.0, 800.0, 1.0);
        assert_eq!(decide(Owner::Panel, &mut f, PadButton::A, &t), HostAct::Row(0));
    }

    // ---- Pictures: the window's own screens drawn over real big-screen pages ----

    use manga_core::ui::big_samples::{big_sample, big_setup, BigKind};
    use manga_core::ui::big_parts::hints_geom;
    use manga_platform::gpu::Gl;
    use manga_platform::page_pass::PagePass;
    use manga_platform::render::RendererConfig;

    fn lit(px: &[u8], w: u32, x: f32, y: f32) -> bool {
        let i = ((y as u32 * w + x as u32) * 4) as usize;
        let c = (px[i] as i32, px[i + 1] as i32, px[i + 2] as i32);
        (c.0 - 0x33).abs() < 24 && (c.1 - 0xB5).abs() < 24 && (c.2 - 0xE5).abs() < 24
    }

    /// Any colour at all (the page's blue highlight, its covers): the flat layer is plain black.
    fn coloured(px: &[u8], w: u32, x: u32, y: u32) -> bool {
        let i = ((y * w + x) * 4) as usize;
        let (a, b) = (px[i..i + 3].iter().max().unwrap(), px[i..i + 3].iter().min().unwrap());
        a - b > 12
    }

    fn save(name: &str, px: &[u8]) {
        if let Ok(dir) = std::env::var("BIG_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}/{name}.rgba"), px).unwrap();
        }
    }

    fn long_panel() -> SettingsPanel {
        let mut rows = vec![json!({"kind": "group", "key": null, "title": "Reading", "summary": "", "enabled": true, "value": null})];
        for (i, t) in ["High quality images", "Use the data saver", "Show adult titles", "Hide duplicates"].iter().enumerate() {
            rows.push(json!({"kind": "switch", "key": format!("s{i}"), "title": t, "summary": "", "enabled": true, "value": i % 2 == 0}));
        }
        rows.push(json!({"kind": "list", "key": "lang", "title": "Language", "summary": "%s", "enabled": true, "value": "en", "entries": ["English", "Indonesian"], "values": ["en", "id"]}));
        rows.push(json!({"kind": "group", "key": null, "title": "Account", "summary": "", "enabled": true, "value": null}));
        rows.push(json!({"kind": "text", "key": "token", "title": "Sign-in token", "summary": "", "enabled": true, "value": "xyz"}));
        SettingsPanel::new(7, "Sample site".into(), &json!(rows).to_string(), String::new())
    }

    /// The dialog, the keyboard's page and the settings panel drawn over made-up big pages at the
    /// two usual sizes: the lit frame sits on its target, nothing reaches the hints strip, and
    /// the keyboard's page is black round the field. With BIG_SHOTS set the pictures are saved.
    #[test]
    fn host_screens_over_big_pages() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut pages = PagePass::new(&gl);
        for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0)] {
            let size = (w as u32, h as u32);
            for what in ["dialog_field", "dialog_ok", "password", "panel_row", "panel_top"] {
                let kind = match what {
                    "password" => BigKind::SearchPassword,
                    "panel_row" | "panel_top" => BigKind::Site,
                    _ => BigKind::GridManga,
                };
                let (_db, mut st) = big_sample(kind, big_setup(w, h)).unwrap();
                let (prompt, mut panel, focus) = match what {
                    "dialog_field" => (Some(dialog()), None, HostFocus { index: 0 }),
                    "dialog_ok" => (Some(dialog()), None, HostFocus { index: 2 }),
                    "password" => {
                        let mut p = Prompt::password(2, "");
                        for c in "hunter2".chars() {
                            p.insert(&c.to_string());
                        }
                        (Some(p), Some(long_panel()), HostFocus::default())
                    }
                    "panel_top" => (None, Some(long_panel()), HostFocus { index: 1 }),
                    _ => (None, Some(long_panel()), HostFocus { index: 3 }),
                };
                if let Some(p) = panel.as_mut() {
                    p.place(&st);
                    p.reveal(focus.index, w, crate::settings_panel::room_h(&st), st.density);
                }
                st.big.host_owns = owner(&st, prompt.as_ref(), panel.as_ref()).is_some();
                let mut batch = Batch::new();
                let mut px = Vec::new();
                manga_platform::render::settle_frames(30, |_| {
                    st.advance_motion_ms(100.0);
                    manga_ui::draw_ui::draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                    draw_over(&gl, &mut r, &mut batch, &st, panel.as_ref(), prompt.as_ref(), focus);
                    px = gl.capture(size);
 r.wants_redraw()
});
                save(&format!("host_{what}_{}x{}", w as u32, h as u32), &px);
                let strip = hints_geom(w, h).strip;
                let bar = manga_core::ui::big_parts::top_bar_geom(w, h).bar;
                if let (Some(pn), None) = (panel.as_ref(), st.big.keyboard.as_ref()) {
                    let f = pn.frame(w, crate::settings_panel::room_h(&st), st.density);
                    assert!(f.y >= bar.y + bar.h, "{what} {w}x{h}: the panel {f:?} rides over the top bar");
                    assert!(f.y + f.h <= strip.y, "{what} {w}x{h}: the panel {f:?} reaches the hints strip");
                }
                if let Some(o) = owner(&st, prompt.as_ref(), panel.as_ref()) {
                    let t = targets(o, &st, prompt.as_ref(), panel.as_ref());
                    let t = t[focus.index];
                    assert!(t.y + t.h <= strip.y, "{what} {w}x{h}: the target reaches the hints strip");
                    // The frame sits on the target: lit pixels just inside each side.
                    assert!(lit(&px, size.0, t.x + 1.0, t.y + t.h / 2.0), "{what} {w}x{h}: no frame on the left of {t:?}");
                    assert!(lit(&px, size.0, t.x + t.w - 2.0, t.y + t.h / 2.0), "{what} {w}x{h}: no frame on the right");
                    assert!(lit(&px, size.0, t.x + t.w / 2.0, t.y + 1.0), "{what} {w}x{h}: no frame on the top");
                    assert!(lit(&px, size.0, t.x + t.w / 2.0, t.y + t.h - 2.0), "{what} {w}x{h}: no frame on the bottom");
                }
                if let Some(o) = owner(&st, prompt.as_ref(), panel.as_ref()) {
                    // One flat layer covers the page: no colour from the page (its highlight, its covers) outside the dialog or panel.
                    let host = match o {
                        Owner::Dialog => manga_core::ui::glass_parts::text_dialog_in(w, h - st.keyboard_h, false, st.density, st.box_btn_pad_dp()).panel,
                        Owner::Panel => panel.as_ref().unwrap().frame(w, crate::settings_panel::room_h(&st), st.density),
                    };
                    let host = Rect::new(host.x - 4.0, host.y - 4.0, host.w + 8.0, host.h + 8.0);
                    let blue = (((bar.y + bar.h) as u32 + 1)..strip.y as u32 - 1)
                        .flat_map(|y| (0..size.0).map(move |x| (x, y)))
                        .filter(|&(x, y)| !host.contains(x as f32, y as f32) && coloured(&px, size.0, x, y))
                        .count();
                    assert_eq!(blue, 0, "{what} {w}x{h}: {blue} coloured pixels of the page show round the {o:?}");
                }
                if what == "panel_top" || what == "panel_row" {
                    let pn = panel.as_ref().unwrap();
                    let (f, d) = (pn.frame(w, crate::settings_panel::room_h(&st), st.density), st.density);
                    // At rest the section heading is drawn inside the panel (blue words), right
                    // under the title line; and the list ends on a whole row, not a strip.
                    if what == "panel_top" {
                    let (y0, y1) = ((f.y + 56.0 * d) as u32, (f.y + 56.0 * d + 40.0 * d) as u32);
                    let heading = (y0..y1).flat_map(|y| ((f.x as u32)..(f.x + f.w) as u32).map(move |x| (x, y))).filter(|&(x, y)| lit(&px, size.0, x as f32, y as f32)).count();
                    assert!(heading > 40, "{w}x{h}: no section heading under the panel's title ({heading} blue pixels)");
                    }
                    // Foot: the last row's divider (grey 1C) is within the foot padding of the edge.
                    let x = (f.x + 20.0 * d + 5.0) as u32;
                    let mut last = None;
                    for y in (f.y + 56.0 * d) as u32..(f.y + f.h) as u32 {
                        let i = ((y * size.0 + x) * 4) as usize;
                        if (px[i] as i32 - 0x1C).abs() <= 1 && (px[i + 1] as i32 - 0x1C).abs() <= 1 {
                            last = Some(y);
                        }
                    }
                    let gap = (f.y + f.h) - last.expect("no row divider in the panel") as f32;
                    let foot = pn.empty_foot(w, crate::settings_panel::room_h(&st), d);
                    assert!(foot < 0.5, "{what} {w}x{h}: {foot} of the list is left empty under the last line");
                    assert!(gap <= 8.0 * d + 40.0 * d + 3.0, "{w}x{h}: a strip of {gap} is left under the last row");
                }
                if what == "password" {
                    // The panel is not drawn over the keyboard's page: it has no light of its own.
                    let g = manga_core::ui::big_parts::keyboard_geom(w, h);
                    let (y0, y1) = ((g.field.y + g.field.h + 6.0) as u32, (g.panel.y - 6.0) as u32);
                    let stray = (y0..y1).flat_map(|y| (0..size.0).map(move |x| (x, y))).filter(|&(x, y)| px[((y * size.0 + x) * 4) as usize] > 8).count();
                    assert_eq!(stray, 0, "{w}x{h}: page content shows between the field and the keyboard");
                }
            }
        }
    }

    /// The lit button differs from the unlit one, and moving the highlight swaps them; a button
    /// that is not lit is plain (OK is not blue by itself).
    #[test]
    fn the_lit_dialog_button_is_told_from_the_plain_one() {
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        let mut pages = PagePass::new(&gl);
        for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0)] {
            let size = (w as u32, h as u32);
            let mut seen = Vec::new();
            for index in [0usize, 1, 2] {
                let (_db, mut st) = big_sample(BigKind::GridManga, big_setup(w, h)).unwrap();
                let p = dialog();
                st.big.host_owns = true;
                let mut batch = Batch::new();
                let mut px = Vec::new();
                manga_platform::render::settle_frames(30, |_| {
                    st.advance_motion_ms(100.0);
                    manga_ui::draw_ui::draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                    draw_over(&gl, &mut r, &mut batch, &st, None, Some(&p), HostFocus { index });
                    px = gl.capture(size);
 r.wants_redraw()
});
                let (ok, cancel) = p.buttons(&st).unwrap();
                // Just inside the left edge (the frame's place) and in the body, clear of the label.
                let edge = |b: Rect| lit(&px, size.0, b.x + 1.0, b.y + b.h / 2.0);
                let body = |b: Rect| lit(&px, size.0, b.x + 14.0, b.y + b.h / 2.0);
                assert!(!body(ok) && !body(cancel), "{w}x{h} focus {index}: a button is filled blue instead of plain");
                seen.push((edge(cancel), edge(ok)));
            }
            assert_eq!(seen, vec![(false, false), (true, false), (false, true)], "{w}x{h}: the lit button is not told from the plain one");
        }
    }
}
