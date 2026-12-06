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
    for _ in 0..4 {
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
    }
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
fn classic_and_frosted_glass_off_draw_no_glass_pill_for_a_plain_message() {
    let Some(classic) = glass_pills(Look::Classic, true, |st| st.toast("Library updated")) else { return eprintln!("no graphics card: skipped") };
    assert!(classic.is_empty(), "{classic:?}");
    let off = glass_pills(Look::Modern, false, |st| st.toast("Library updated")).unwrap();
    assert!(off.is_empty(), "{off:?}");
}
