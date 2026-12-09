//! Round 2, point 2: whatever opens over a page (a panel, a menu, a list, a message) must be
//! painted over the page's glass thumbs and switch knobs, never under them. A lens is painted
//! after the whole page, at the place where the page's controls begin; if no control marked
//! that place, it was the end of everything, which is over the overlay. The rule is kept in one
//! place: the overlays start where `draw_app` says so.

use manga_core::model::Look;
use manga_core::ui::{AppState, SettingsSection, TitleMenu};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{is_lens, Renderer, RendererConfig};

use crate::draw_ui::{draw_app, OVER_FROM};

fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Batch {
    // Letters are made a few at a time: draw again, without moving time, until none are waiting.
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(1, |_| {
        batch = Batch::new();
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    batch
}

/// Every lens of the page is painted before the first piece of the overlay.
fn check(name: &str, b: &Batch, need_lens: bool) {
    let over = OVER_FROM.with(|c| c.get());
    let page_lenses = b.instances()[..over.min(b.len())].iter().filter(|i| is_lens(i)).count();
    if need_lens {
        assert!(page_lenses > 0, "{name}: the page has no lens, so this proves nothing");
    }
    assert!(b.controls_from() <= over, "{name}: the page's lenses are painted after the overlay (controls begin at {}, the overlay at {over})", b.controls_from());
}

#[test]
fn glass_thumbs_and_knobs_are_painted_under_every_kind_of_overlay() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    // Library with its Manga | Anime thumb, then the filter panel over it.
    let (db, mut st) = crate::library_screen_tests::state(6, true, Look::Modern);
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    // The thumb is a flat capsule at rest and turns to the lens while it is touched: hold a finger on it.
    let sw = st.media_switch_rect();
    st.on_touch(0, sw.x + sw.w * 0.5, sw.y + sw.h * 0.5, 1_000, &db);
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(16.0);
        let _ = frame(&gl, &mut r, &mut pages, &mut st);
        r.wants_redraw()
    });
    let b = frame(&gl, &mut r, &mut pages, &mut st);
    check("the Library alone", &b, true);
    st.lib_sheet_open = true;
    for _ in 0..30 {
        st.advance_motion_ms(16.0);
    }
    let b = frame(&gl, &mut r, &mut pages, &mut st);
    check("the Library filter panel", &b, true);
    st.lib_sheet_open = false;
    // A message over the Library.
    st.toast_msg = "Added to the library".into();
    st.toast_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
    st.advance_motion_ms(16.0);
    let b = frame(&gl, &mut r, &mut pages, &mut st);
    check("a message over the Library", &b, true);
    // The title page: the three-dot menu and the Download list.
    for menu in [TitleMenu::More, TitleMenu::Download] {
        let (_db, mut t) = crate::title_screen_tests::title_state(true, Look::Modern);
        t.open_title_menu(menu);
        for _ in 0..30 {
            t.advance_motion_ms(16.0);
        }
        let b = frame(&gl, &mut r, &mut pages, &mut t);
        check(&format!("the title page with {menu:?}"), &b, false);
    }
    // Pages with a thumb or switch and no header marking where the controls begin, with a
    // message over them.
    for sec in [SettingsSection::Appearance, SettingsSection::Player, SettingsSection::Reader] {
        let (_db, mut a) = crate::settings_screen_tests::base(true, Look::Modern);
        a.screen = manga_core::ui::Screen::SettingsSub(sec);
        a.toast_msg = "Saved".into();
        a.toast_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        for _ in 0..30 {
            a.advance_motion_ms(16.0);
        }
        let b = frame(&gl, &mut r, &mut pages, &mut a);
        let lenses = b.instances().iter().filter(|i| is_lens(i)).count();
        eprintln!("SETTINGS {sec:?}: lenses {lenses}, controls {}, over {}", b.controls_from(), OVER_FROM.with(|c| c.get()));
        check(&format!("a message over Settings {sec:?}"), &b, false);
    }
    // A Settings value list over a Settings page.
    let (db, mut s) = crate::settings_screen_tests::base(true, Look::Modern);
    s.screen = manga_core::ui::Screen::SettingsSub(SettingsSection::Player);
    let row = s.settings_row_rect(SettingsSection::Player, 1);
    let (tx, ty) = (row.x + s.frame_shift() + row.w * 0.5, row.y + row.h * 0.5);
    s.on_touch(0, tx, ty, 1_000, &db);
    s.on_touch(2, tx, ty, 1_030, &db);
    for _ in 0..30 {
        s.advance_motion_ms(16.0);
    }
    assert!(s.choice_menu.is_some(), "the tap opened the list");
    let b = frame(&gl, &mut r, &mut pages, &mut s);
    check("a Settings value list", &b, false);
}

#[test]
fn a_lens_in_a_page_with_no_marked_controls_is_painted_under_what_opens_over_it() {
    use manga_draw::glass::Live;
    use manga_draw::{Rect, Rgba};
    // A page with no header marking where its controls begin: a switch's lens, then an overlay.
    let mut b = Batch::new();
    b.rect(Rect::new(0.0, 0.0, 400.0, 800.0), Rgba::hex(0x101010), 0.0);
    let a = b.len();
    b.glass_lens(Rect::new(20.0, 20.0, 60.0, 30.0), 15.0, [0.1, 0.1, 0.1, 0.5], true, 1.0, Live::default());
    b.defer(a);
    crate::draw_ui::begin_overlays(&mut b);
    b.rect(Rect::new(0.0, 0.0, 400.0, 800.0), Rgba::hex(0x000000).with_alpha(0.5), 0.0);
    let order = b.in_draw_order().expect("the lens was deferred");
    let (lens, scrim) = (order.iter().position(|i| is_lens(i)).unwrap(), order.len() - 1);
    assert!(lens < scrim, "the lens (at {lens}) is painted after the overlay (at {scrim})");
}
