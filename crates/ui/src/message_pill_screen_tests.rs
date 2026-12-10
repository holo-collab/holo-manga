//! Messages as drawn: in Modern with Frosted glass on every message is one glass pill; Classic
//! keeps its card and draws no glass.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu message_pill_screen`

use manga_core::model::Look;
use manga_core::ui::{Screen, ToastAction};
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

fn glass_pills(look: Look, frosted: bool, build: impl Fn(&mut manga_core::ui::AppState)) -> Option<Vec<[f32; 4]>> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = crate::pages_screen_tests::base(true, look);
    st.settings.frosted_glass = frosted;
    st.screen = Screen::Main(manga_core::ui::MainTab::More);
    build(&mut st);
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(4, |_| {
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
    let bar_top = st.nav_bar_rect().y;
    // The glass shapes that sit just above the tab bar, where messages go.
    Some(batch.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] + i.rect[3] <= bar_top && i.rect[1] > bar_top - 400.0).map(|i| i.rect).collect())
}

#[test]
fn a_plain_message_and_one_with_a_button_are_both_the_glass_pill() {
    let Some(plain) = glass_pills(Look::Modern, true, |st| st.toast("Library updated")) else { return eprintln!("no graphics card: skipped") };
    assert_eq!(plain.len(), 1, "one glass pill: {plain:?}");
    let with_button = glass_pills(Look::Modern, true, |st| st.toast_with("Needs a setup first", ToastAction::TranslateSettings)).unwrap();
    assert_eq!(with_button.len(), 1, "{with_button:?}");
    assert_eq!(plain[0][3], with_button[0][3], "the same height");
}

#[test]
fn a_long_message_is_a_taller_glass_pill() {
    let Some(short) = glass_pills(Look::Modern, true, |st| st.toast("Saved")) else { return eprintln!("no graphics card: skipped") };
    let long = glass_pills(Look::Modern, true, |st| {
        st.toast("This message is long enough that it cannot possibly fit on a single line of a phone screen, so it wraps");
    })
    .unwrap();
    assert_eq!(long.len(), 1, "{long:?}");
    assert!(long[0][3] > short[0][3] * 1.3, "taller: {long:?} against {short:?}");
}

#[test]
fn classic_keeps_its_card_and_frosted_glass_off_draws_the_same_pill_in_plain_colour() {
    let Some(classic) = glass_pills(Look::Classic, true, |st| st.toast("Library updated")) else { return eprintln!("no graphics card: skipped") };
    assert!(classic.is_empty(), "{classic:?}");
    let off = glass_pills(Look::Modern, false, |st| st.toast("Library updated")).unwrap();
    let on = glass_pills(Look::Modern, true, |st| st.toast("Library updated")).unwrap();
    assert_eq!(off, on, "the same pill, same place and size, with Frosted glass off");
    assert_eq!(off.len(), 1);
}

fn hint_instances(look: Look) -> Option<Vec<manga_draw::batch::Instance>> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = crate::pages_screen_tests::base(true, look);
    let m = manga_core::model::MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), ..Default::default() };
    let ch = manga_core::model::ChapterItem { url: "/c1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() };
    st.open_reader(m, vec![ch], 0);
    st.screen = Screen::Reader;
    st.reader.as_mut().unwrap().hint = true;
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(4, |_| {
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
    Some(batch.instances().to_vec())
}

fn is_classic_blue(i: &manga_draw::batch::Instance) -> bool {
    (i.color[0] - 0x33 as f32 / 255.0).abs() < 0.01 && (i.color[1] - 0xB5 as f32 / 255.0).abs() < 0.01 && (i.color[2] - 0xE5 as f32 / 255.0).abs() < 0.01 && i.color[3] > 0.0
}

#[test]
fn the_first_open_hint_zones_use_modern_shapes_and_colours_not_classic_blue_and_squares_and_classic_draws_them_square() {
    let Some(modern) = hint_instances(Look::Modern) else { return eprintln!("no graphics card: skipped") };
    let blue: Vec<_> = modern.iter().filter(|i| is_classic_blue(i) && (i.rect[2] > 40.0 || i.rect[3] > 40.0)).map(|i| (i.rect, i.params)).collect();
    assert!(blue.is_empty(), "{blue:?} no Classic blue lines or outlines in Modern");
    assert!(!modern.iter().any(|i| i.params[3] == KIND_GLASS), "the hint is not glass");
    let pills = modern.iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.rect[3] < 400.0 && i.rect[3] > 20.0 && i.color[3] > 0.5 && i.params[0] > 0.0).count();
    assert!(pills >= 4, "the three zone names and the line below are rounded pills: {pills}");
    let classic = hint_instances(Look::Classic).unwrap();
    // Classic draws the same zones on the same layout as flat squares: no glass, no rounded piece.
    assert!(!classic.iter().any(|i| i.params[3] == KIND_GLASS), "the hint is not glass in Classic either");
    let zones = |v: &[manga_draw::batch::Instance]| v.iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.rect[3] < 400.0 && i.rect[3] > 20.0 && i.color[3] > 0.5).count();
    assert!(zones(&classic) >= 4, "Classic draws the three zone names and the line below");
    let rounded: Vec<_> = classic.iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.rect[3] > 20.0 && i.rect[2] > 40.0 && i.params[0] > 0.01).map(|i| i.rect).collect();
    assert!(rounded.is_empty(), "Classic's zones are square: {rounded:?}");
}

#[test]
fn modern_light_message_pill_uses_wide_frost_and_action_capsule() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (_db, mut st) = crate::pages_screen_tests::base(false, Look::Modern);
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(manga_core::ui::MainTab::More);
    st.toast_with("Needs a setup first", ToastAction::TranslateSettings);
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(16, |_| {
        st.advance_motion_ms(50.0);
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
        r.wants_redraw()
    });
    let bar_top = st.nav_bar_rect().y;
    let glass: Vec<_> = batch.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] + i.rect[3] <= bar_top && i.rect[1] > bar_top - 400.0).collect();
    assert_eq!(glass.len(), 1, "one message pill glass piece");
    assert!((glass[0].extra[2] + manga_draw::glass::LIGHT_BAR_FROST).abs() < 0.01, "expected LIGHT_BAR_FROST encoding, got {}", glass[0].extra[2]);
    let action = st.toast_pill_rects().and_then(|(_, a)| a).expect("action pill rect");
    let has_cap = batch.instances().iter().any(|i| {
        i.params[3] == manga_draw::batch::KIND_SHAPE
            && (i.rect[0] - action.x).abs() < 1.0
            && (i.rect[1] - action.y).abs() < 1.0
            && (i.rect[2] - action.w).abs() < 1.0
    });
    assert!(has_cap, "Modern Light message pill draws action capsule behind button text");
}
