//! The inline search's glass field drawn by the real screen code: it grows out of the search
//! button, is whole when open, and shrinks back; Classic and Frosted glass off keep their
//! Back, cross and underline. `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu search_screen`.

use manga_core::model::Look;
use manga_core::ui::AppState;
use manga_draw::batch::{Batch, KIND_GLASS};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::settings_screen_tests::base;

#[test]
fn repositories_draw_their_own_header_after_an_extensions_search() {
    use manga_core::ui::{BrowseSubTab, Screen, MainTab};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for desktop in [false, true] {
        for look in [Look::Classic, Look::Modern] {
            let (_db, mut st) = base(true, look);
            st.desktop = desktop;
            st.screen = Screen::Main(MainTab::Browse);
            st.browse_subtab = BrowseSubTab::Extensions;
            st.open_inline_search(String::new(), "Search extensions...");
            st.on_inline_search_changed("pahe".into());
            st.push_screen(Screen::Extensions);

            assert!(!st.search_active, "no host input may overlay the repositories title");
            let _ = frame(&gl, &mut r, &mut pages, &mut st);
            let size = (st.width as u32, st.height as u32);
            let searched = gl.capture(size);
            assert_eq!(st.ext_query, "pahe");

            st.ext_query.clear();
            st.sync_inline_search();
            let _ = frame(&gl, &mut r, &mut pages, &mut st);
            assert!(searched == gl.capture(size), "the saved query must not affect the repositories picture");
        }
    }
}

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

/// The glass shapes in the header band that are as wide as `w` (+- 2 px) and as tall as the field.
fn glass_near(b: &Batch, y0: f32, y1: f32, h: f32) -> Vec<[f32; 4]> {
    b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] >= y0 && i.rect[1] + i.rect[3] <= y1 && (i.rect[3] - h).abs() < 3.0).map(|i| i.rect).collect()
}

#[test]
fn the_field_grows_from_the_search_button_is_whole_when_open_and_shrinks_back() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = base(true, Look::Modern);
    st.settings.frosted_glass = true;
    st.motion.slow = 1.0;
    let _ = frame(&gl, &mut r, &mut pages, &mut st);
    st.advance_motion_ms(1000.0);
    let btn = st.header_rects().boxes[0];
    let field = st.inline_field_rect().unwrap();
    let (x, y) = (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5);
    st.on_touch(0, x, y, 1000, &db);
    st.on_touch(2, x, y, 1030, &db);
    assert!(st.search_active);
    let band = (0.0, st.header_bottom());
    // Midway: a glass shape that is wider than the button and narrower than the field.
    st.advance_motion_ms(110.0);
    let mid = frame(&gl, &mut r, &mut pages, &mut st);
    let g = glass_near(&mid, band.0, band.1, field.h);
    let _ = g;
    let widths: Vec<f32> = mid.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[1] == 0.0 && i.params[0] > 0.0 && i.rect[1] < band.1 && i.rect[3] > field.h * 0.5).map(|i| i.rect[2]).collect();
    assert!(widths.iter().any(|w| *w > btn.w * 1.5 && *w < field.w * 0.98), "a field on its way between button and field: {widths:?} (button {}, field {})", btn.w, field.w);
    // Open: exactly the field, one plain capsule across the header, and no separate Back circle.
    st.advance_motion_ms(1500.0);
    let open = frame(&gl, &mut r, &mut pages, &mut st);
    let head: Vec<[f32; 4]> = open.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[1] == 0.0 && i.params[0] > 0.0 && i.rect[1] < band.1 && i.rect[3] > field.h * 0.5).map(|i| i.rect).collect();
    assert_eq!(head.len(), 1, "one plain field capsule in the header (Apple's search field is not glass): {head:?}");
    assert!((head[0][0] - field.x).abs() < 1.0 && (head[0][2] - field.w).abs() < 1.0 && (head[0][3] - field.h).abs() < 1.0, "it is the field: {:?} against {field:?}", head[0]);
    // Back: it shrinks into the button, then the ordinary header is all there is.
    let cl = st.content_left();
    st.on_touch(0, cl + 30.0, 100.0, 3000, &db);
    st.on_touch(2, cl + 30.0, 100.0, 3030, &db);
    assert!(!st.search_active);
    st.advance_motion_ms(110.0);
    let shr = frame(&gl, &mut r, &mut pages, &mut st);
    let widths: Vec<f32> = shr.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[1] == 0.0 && i.params[0] > 0.0 && i.rect[1] < band.1 && i.rect[3] > field.h * 0.5).map(|i| i.rect[2]).collect();
    assert!(widths.iter().any(|w| *w > btn.w * 1.5 && *w < field.w * 0.98), "shrinking, not gone: {widths:?}");
    st.advance_motion_ms(1500.0);
    let home = frame(&gl, &mut r, &mut pages, &mut st);
    assert!(home.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < band.1).all(|i| i.rect[2] < field.w * 0.5), "only the header's own small glass is left");
}

#[test]
fn classic_keeps_back_the_cross_and_the_underline_and_modern_has_one_plain_field_frosted_or_not() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, frosted) in [(Look::Modern, false), (Look::Modern, true), (Look::Classic, true)] {
        let (_db, mut st) = base(true, look);
        st.settings.frosted_glass = frosted;
        st.open_inline_search(String::new(), "Search...");
        st.advance_motion_ms(16.0);
        let b = frame(&gl, &mut r, &mut pages, &mut st);
        let hb = st.header_bottom();
        let wide = b.instances().iter().filter(|i| i.params[3] == KIND_GLASS && i.rect[1] < hb && i.rect[2] > st.width * 0.6).count();
        assert_eq!(wide, 0, "{look:?}/{frosted}: no glass field");
        let plain = b.instances().iter().filter(|i| i.params[3] == manga_draw::batch::KIND_SHAPE && i.params[1] == 0.0 && i.params[0] > 0.0 && i.rect[1] < hb && i.rect[2] > st.width * 0.6).count();
        assert_eq!(plain > 0, look == Look::Modern, "{look:?}/{frosted}: Modern's one plain field capsule across the header (Frosted glass on or off), Classic's underline");
    }
}

/// The old header's words (the big title) must be taken away in step with the field's growth:
/// at no moment is a header word drawn at more strength than what the field has not yet covered.
#[test]
fn the_old_title_fades_out_as_the_field_grows_and_back_in_as_it_shrinks_so_no_two_texts_overlap() {
    use manga_draw::batch::KIND_GLYPH;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for reduced in [false, true] {
        let (db, mut st) = base(true, Look::Modern);
        st.settings.frosted_glass = true;
        st.settings.reduce_motion = reduced;
        st.motion.slow = 1.0;
        // The letters of a new size come a few at a time, a frame each: warm them up first.
        manga_platform::render::settle_frames(8, |_| {
            let _ = frame(&gl, &mut r, &mut pages, &mut st);
            r.wants_redraw()
        });
        st.advance_motion_ms(1000.0);
        let hb = st.header_bottom();
        // The strongest header word, at the strength the ordinary header draws it.
        let title_strength = |b: &Batch| b.instances().iter().filter(|i| i.params[3] == KIND_GLYPH && i.rect[1] + i.rect[3] * 0.5 < hb).map(|i| i.color[3]).fold(0.0f32, f32::max);
        let fb = frame(&gl, &mut r, &mut pages, &mut st);
        let rest = title_strength(&fb);
        assert!(rest > 0.5, "the ordinary header has its title: {rest}");
        let btn = st.header_rects().boxes[0];
        let (x, y) = (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5);
        st.on_touch(0, x, y, 1000, &db);
        st.on_touch(2, x, y, 1030, &db);
        let mut opening = vec![];
        for _ in 0..14 {
            st.advance_motion_ms(16.0);
            let b = frame(&gl, &mut r, &mut pages, &mut st);
            opening.push((st.search_morph(), title_strength(&b)));
        }
        for (m, t) in &opening {
            let cover = if *m >= 0.999 { 1.0 } else { manga_core::motion::sstep(0.0, 0.6, *m) };
            assert!(*t <= rest * (1.0 - cover) + 0.03, "reduced {reduced}: field at {m:.2} but the title is still drawn at {t:.2} (allowed {:.2})", rest * (1.0 - cover));
        }
        assert!(opening.iter().any(|(m, _)| *m > 0.1 && *m < 0.9), "frames between were looked at");
        st.advance_motion_ms(1500.0);
        let _ = frame(&gl, &mut r, &mut pages, &mut st);
        let cl = st.content_left();
        st.on_touch(0, cl + 30.0, 100.0, 3000, &db);
        st.on_touch(2, cl + 30.0, 100.0, 3030, &db);
        let mut closing = vec![];
        for _ in 0..14 {
            st.advance_motion_ms(16.0);
            let b = frame(&gl, &mut r, &mut pages, &mut st);
            closing.push((st.search_morph(), title_strength(&b)));
        }
        for (m, t) in &closing {
            let cover = if *m >= 0.999 { 1.0 } else { manga_core::motion::sstep(0.0, 0.6, *m) };
            assert!(*t <= rest * (1.0 - cover) + 0.03, "reduced {reduced}, closing: field at {m:.2} but the title is drawn at {t:.2}");
        }
        st.advance_motion_ms(1500.0);
        assert!(title_strength(&frame(&gl, &mut r, &mut pages, &mut st)) > 0.5, "the title is back at rest");
    }
}

#[test]
fn source_browse_filter_row_draws_below_search_in_both_looks() {
    use manga_core::model::SourceInfo;
    use manga_core::ui::BrowseFeed;
    use manga_platform::render::{text_log_start, text_log_stop, text_log_take};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, dark) in [(Look::Classic, true), (Look::Modern, true), (Look::Modern, false)] {
        for (width, desktop) in [(320.0, false), (390.0, false), (1280.0, true)] {
            for supported in [false, true] {
                let (_db, mut st) = base(dark, look);
                st.desktop = desktop;
                st.set_window_width(width * st.density);
                st.bot_ins = 34.0 * st.density;
                st.open_source_with_feed(SourceInfo { id: 5, name: "Source".into(), supports_latest: supported, ..Default::default() }, BrowseFeed::Popular);
                st.browse_loading = false;
                st.open_inline_search(String::new(), "Search source...");
                st.on_inline_search_changed("adventure".into());
                let _ = frame(&gl, &mut r, &mut pages, &mut st);
                st.advance_motion_ms(1500.0);
                let batch = frame(&gl, &mut r, &mut pages, &mut st);
                text_log_start();
                let _ = frame(&gl, &mut r, &mut pages, &mut st);
                let text = text_log_take();
                text_log_stop();
                let (popular, latest, filters) = st.browse_bar_parts();
                let pal = crate::palette::palette(&st);
                let d = st.density;
                let n = if supported { 3 } else { 2 };
                let seg = manga_core::ui::glass_parts::segmented(popular.x, popular.y, filters.x + filters.w - popular.x, n, d);
                let shift = st.frame_shift();
                let same_rect = |actual: &[f32; 4], expected: manga_draw::Rect| {
                    actual.iter().zip([expected.x + shift, expected.y, expected.w, expected.h]).all(|(a, b)| (a - b).abs() < 0.01)
                };
                for i in 0..n {
                    let rect = if pal.round { seg.thumbs[i] } else { seg.taps[i] };
                    assert!(!batch.instances().iter().any(|i| same_rect(&i.rect, rect) && i.params[1] == 0.0), "search has no selected segment");
                }
                for marked in [false, true] {
                    st.browse_filters_default = vec![manga_core::ui::SourceFilter::Checkbox { name: "Only free".into(), state: false }];
                    st.browse_filters = vec![manga_core::ui::SourceFilter::Checkbox { name: "Only free".into(), state: marked }];
                    st.browse_filters_applied = true;
                    text_log_start();
                    let marked_batch = frame(&gl, &mut r, &mut pages, &mut st);
                    let marked_text = text_log_take();
                    text_log_stop();
                    let em = pal.px(crate::palette::Role::TabLabel, d);
                    let tw = r.measure("Filter", em, filters.w, pal.weight(crate::palette::Role::TabLabel));
                    let dot = manga_draw::Rect::new(filters.x + (filters.w + tw) * 0.5, filters.y + (filters.h - 5.0 * d) * 0.5, 5.0 * d, 5.0 * d);
                    let label = marked_text.iter().find(|t| t.text == "Filter" && t.baseline >= st.header_bottom()).unwrap();
                    assert!(!label.truncated);
                    let right = if marked { dot.x + dot.w } else { label.x + label.width };
                    assert!((label.x + (right - label.x) * 0.5 - (filters.x + filters.w * 0.5)).abs() < d);
                    assert!(label.x >= filters.x && right <= filters.x + filters.w);
                    let accent = manga_draw::Rgba::hex(pal.accent).premul();
                    assert_eq!(marked_batch.instances().iter().any(|i| same_rect(&i.rect, dot) && i.color == accent), marked, "{look:?}, dark={dark}, width={width}, latest={supported}");
                }
                for (rect, label) in [(popular, "Popular"), (latest, "Latest"), (filters, "Filter")] {
                    let drawn = text.iter().find(|t| t.text == label && t.baseline >= st.header_bottom());
                    if rect.w == 0.0 {
                        assert!(drawn.is_none());
                        continue;
                    }
                    let drawn = drawn.expect("the feed row label is drawn while searching");
                    assert!(!drawn.truncated);
                    assert!(drawn.x >= rect.x && drawn.x + drawn.width <= rect.x + rect.w);
                    assert!(rect.contains(drawn.x, drawn.baseline));
                    if look == Look::Classic {
                        assert!(batch.instances().iter().filter(|i| i.rect[1] >= rect.y && i.rect[1] < rect.y + rect.h).all(|i| i.params[3] != KIND_GLASS));
                    }
                }
                for reduced in [false, true] {
                    st.set_system_reduced(reduced);
                    st.set_browse_feed(BrowseFeed::Popular, String::new());
                    let _ = frame(&gl, &mut r, &mut pages, &mut st);
                    st.advance_motion_ms(1500.0);
                    let selected = frame(&gl, &mut r, &mut pages, &mut st);
                    let (feed_popular, _, feed_filter) = st.browse_bar_parts();
                    let feed_seg = manga_core::ui::glass_parts::segmented(feed_popular.x, feed_popular.y, feed_filter.x + feed_filter.w - feed_popular.x, n, d);
                    let thumb_rect = |i| if pal.round { feed_seg.thumbs[i] } else { feed_seg.taps[i] };
                    assert!(selected.instances().iter().any(|i| same_rect(&i.rect, thumb_rect(0)) && i.params[1] == 0.0), "{look:?}, dark={dark}, width={width}, latest={supported}, reduced={reduced}");
                    if supported {
                        st.set_browse_feed(BrowseFeed::Latest, String::new());
                        let switched = frame(&gl, &mut r, &mut pages, &mut st);
                        if reduced || look == Look::Classic {
                            assert!(switched.instances().iter().any(|i| same_rect(&i.rect, thumb_rect(1)) && i.params[1] == 0.0), "reduced motion and Classic snap to the feed");
                        }
                        st.advance_motion_ms(1500.0);
                        let _ = frame(&gl, &mut r, &mut pages, &mut st);
                        st.advance_motion_ms(1500.0);
                        let settled = frame(&gl, &mut r, &mut pages, &mut st);
                        assert!(settled.instances().iter().any(|i| same_rect(&i.rect, thumb_rect(1)) && i.params[1] == 0.0));
                    }
                }
            }
        }
    }
}
