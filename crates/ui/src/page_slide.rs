//! Opening and leaving a page (Modern): the page that comes in slides from the right while the
//! one it covers drifts left and fades, and the other way on Back. Only the page moves; the
//! glass controls (header, bars) are drawn after it and stay where they are. The old page is the
//! last frame's picture of it (what was drawn before its controls), kept while no slide is on.

use manga_core::ui::AppState;
use manga_draw::batch::{Batch, Instance, KIND_FROST, KIND_GLASS, KIND_SHAPE};
use manga_core::motion::lerp;
use manga_draw::{Rect, Rgba};
use crate::palette::palette;
use std::cell::RefCell;

thread_local! {
    static OLD_PAGE: RefCell<(f32, Vec<Instance>)> = const { RefCell::new((0.0, Vec::new())) };
    /// The header's trailing capsule as drawn last frame (before any slide): its place and
    /// everything drawn on it.
    /// The tab bar as drawn last frame (before any slide): its place and everything drawn on it.
    static OLD_BAR: RefCell<(Option<Rect>, Vec<Instance>)> = const { RefCell::new((None, Vec::new())) };
    static OLD_TRAIL: RefCell<(Option<Rect>, Vec<Instance>)> = const { RefCell::new((None, Vec::new())) };
}

fn centre_in(i: &Instance, r: Rect) -> bool {
    let (cx, cy) = (i.rect[0] + i.rect[2] * 0.5, i.rect[1] + i.rect[3] * 0.5);
    cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h
}

/// The capsule's own shape (glass, edge, shadow) is as big as the capsule; the rest on it is
/// icons.
fn is_body(i: &Instance, r: Rect) -> bool {
    i.rect[2] >= r.w * 0.9 && i.rect[3] >= r.h * 0.9
}

/// 1 when the middle of `i` is well inside `cap`, falling to 0 at its edge: an icon is not drawn
/// outside the glass it sits on, whichever size the glass is at that moment.
fn inside_factor(i: &Instance, cap: Rect) -> f32 {
    let cx = i.rect[0] + i.rect[2] * 0.5;
    let room = (cx - cap.x).min(cap.x + cap.w - cx);
    (room / (i.rect[2] * 0.5).max(1.0)).clamp(0.0, 1.0)
}

fn faded(mut i: Instance, a: f32) -> Instance {
    for c in &mut i.color {
        *c *= a;
    }
    i
}

/// The trailing capsule on a page change: it changes size in place (with the page's spring)
/// and its icons cross-fade; one that was not there forms, one that is not there any more
/// dissolves. `now` is where the capsule is now, `from` where it was (None for neither).
fn trailing_change(batch: &mut Batch, st: &AppState, now: Option<Rect>, q: f32) {
    let (old_rect, old_items) = OLD_TRAIL.with(|o| o.borrow().clone());
    let cf = batch.controls_from();
    if let Some(t) = now {
        // What is drawn on the new capsule.
        let from = old_rect.unwrap_or(t);
        let to = Rect::new(lerp(from.x, t.x, q), lerp(from.y, t.y, q), lerp(from.w, t.w, q), lerp(from.h, t.h, q));
        let (kx, ky) = (to.w / t.w.max(1.0), to.h / t.h.max(1.0));
        let appear = if old_rect.is_some() { 1.0 } else { q };
        let n = batch.len();
        batch.map_range(cf, n, |i| {
            if !centre_in(&i, t) {
                return i;
            }
            if is_body(&i, t) {
                let mut j = i;
                j.rect = [to.x + (i.rect[0] - t.x) * kx, to.y + (i.rect[1] - t.y) * ky, i.rect[2] * kx, i.rect[3] * ky];
                faded(j, appear)
            } else {
                faded(i, q * inside_factor(&i, to))
            }
        });
    }
    if let Some(o) = old_rect {
        // The old capsule's icons fade out where they were; a capsule that is gone fades whole.
        let gone = now.is_none();
        let n = batch.len();
        let _ = n;
        // ... and only while they are still over the glass (the capsule's size now).
        let cap = match now {
            Some(t) => Rect::new(lerp(o.x, t.x, q), lerp(o.y, t.y, q), lerp(o.w, t.w, q), lerp(o.h, t.h, q)),
            None => o,
        };
        batch.insert_at(usize::MAX, old_items.iter().filter(|i| gone || !is_body(i, o)).map(|i| faded(*i, (1.0 - q) * inside_factor(i, cap))));
    }
    let _ = st;
}

/// Where the tab bar is on this page, with room for its shadow; None when the page has none.
fn bar_zone(st: &AppState) -> Option<Rect> {
    if !st.floating_bar() {
        return None;
    }
    let (b, m) = (st.nav_bar_rect(), 40.0 * st.density);
    Some(Rect::new(b.x - m, b.y - m, b.w + 2.0 * m, b.h + 2.0 * m))
}

/// The tab bar on a page change: when the page reached has none, the old bar fades out where it
/// was; when the page reached has one and the old had none, it fades in. A bar both pages have
/// stays. `q` is how far the change has come (0 just begun, 1 done).
fn bar_change(batch: &mut Batch, old: &(Option<Rect>, Vec<Instance>), now: Option<Rect>, q: f32) {
    match (old.0, now) {
        (Some(_), None) => {
            let a = 1.0 - q;
            batch.insert_at(usize::MAX, old.1.iter().map(|i| crate::overlay_motion::fade(*i, a)));
        }
        (None, Some(z)) => {
            let (cf, n) = (batch.controls_from(), batch.len());
            batch.map_range(cf, n, |i| if centre_in(&i, z) { crate::overlay_motion::fade(i, q) } else { i });
        }
        _ => {}
    }
}

fn flatten_glass(i: &mut Instance) {
    if i.params[3] == KIND_GLASS && i.extra[2] < 0.5 {
        i.extra[2] = 1.0;
    } else if i.params[3] == KIND_FROST {
        i.params[3] = KIND_SHAPE;
    }
}

/// Called once per frame when the page and its controls are drawn: puts the slide in, or, when
/// no slide is on, keeps this frame's page as the one a later slide will start from.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn finish(batch: &mut Batch, st: &AppState) {
    finish_with(batch, st, true);
}

/// Same as `finish`, guarded by `page_in_batch`: when a GPU-retained pass (`RetainedUi`) already
/// drew the page body directly to the framebuffer and cleared `batch`, never paint a full-screen
/// opaque background rect over the framebuffer and never overwrite `OLD_PAGE` with an empty batch.
pub(crate) fn finish_with(batch: &mut Batch, st: &AppState, page_in_batch: bool) {
    batch.mark_controls();
    if !page_in_batch {
        return;
    }
    let pal = palette(st);
    if !pal.round || pal.square {
        return;
    }
    OLD_PAGE.with(|old| match st.page_slide_now(st.width) {
        Some(s) => {
            let old = old.borrow();
            let shift_adj = old.0 - st.frame_shift();
            batch.slide_page(&old.1, s.old_dx + shift_adj, s.old_a, s.new_dx, s.new_a);
            if !st.motion.tab_enter.is_moving() {
                if st.search_field_rect().is_none() {
                    trailing_change(batch, st, st.header_rects().trailing.filter(|_| header_on(st)), st.page_change_progress());
                }
                let old_bar = OLD_BAR.with(|o| o.borrow().clone());
                bar_change(batch, &old_bar, bar_zone(st), st.motion.page.x.clamp(0.0, 1.0));
            }
            // Under both pages: their own colour fading must not show the window behind.
            let under = Rgba::hex(crate::draw_ui::bg(st));
            batch.rect_first(Rect::new(0.0, 0.0, st.width, st.height), under, 0.0);
        }
        None => {
            let mut old = old.borrow_mut();
            old.0 = st.frame_shift();
            old.1.clear();
            old.1.extend_from_slice(batch.page_part());
            // The sliding-out snapshot sits in front of the incoming page: flatten any glass/frost
            // in `old` so it keeps its capsule/tint look without triggering backdrop capture
            // before the incoming page is rendered.
            for inst in &mut old.1 {
                flatten_glass(inst);
            }
            OLD_BAR.with(|o| {
                let mut o = o.borrow_mut();
                o.1.clear();
                o.0 = bar_zone(st);
                if let Some(z) = o.0 {
                    let cf = batch.controls_from();
                    let n = batch.len();
                    o.1.extend(batch.range(cf, n).iter().filter(|i| centre_in(i, z)).copied());
                    for inst in &mut o.1 {
                        flatten_glass(inst);
                    }
                }
            });
            OLD_TRAIL.with(|o| {
                let mut o = o.borrow_mut();
                o.1.clear();
                o.0 = st.header_rects().trailing.filter(|_| header_on(st));
                if let Some(t) = o.0 {
                    let cf = batch.controls_from();
                    let n = batch.len();
                    o.1.extend(batch.range(cf, n).iter().filter(|i| centre_in(i, t)).copied());
                    for inst in &mut o.1 {
                        flatten_glass(inst);
                    }
                }
            });
        }
    });
}

/// The page has a header with controls at its right (not the reader, the player or the
/// first-start pages, which never get here).
fn header_on(st: &AppState) -> bool {
    st.header_rects().trailing.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capsule(b: &mut Batch, r: Rect) {
        b.rect(r, Rgba::hex(0xffffff), r.h * 0.5);
        b.circle(r.x + r.w * 0.5, r.y + r.h * 0.5, 4.0, Rgba::hex(0x000000));
    }

    #[test]
    fn every_tab_draws_incoming_content_on_its_first_frame_and_leaves_controls_still() {
        use manga_core::db::MangaDb;
        use manga_core::model::Look;
        use manga_core::ui::{MainTab, Screen};
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.settings.look = Look::Modern;
        st.width = 360.0;
        st.height = 800.0;
        st.screen = Screen::Main(MainTab::More);
        st.page_change_seen();
        let content = Rect::new(20.0, 200.0, 30.0, 40.0);
        let control = Rect::new(250.0, 20.0, 40.0, 40.0);
        let draw = || {
            let mut b = Batch::new();
            b.rect(content, Rgba::hex(0xffffff), 0.0);
            b.mark_controls();
            b.rect(control, Rgba::hex(0xffffff), 0.0);
            b
        };
        let idx = |t: MainTab| MainTab::ALL.iter().position(|x| *x == t).unwrap();
        let mut cur = MainTab::More;
        finish(&mut draw(), &st);
        for to in [MainTab::Browse, MainTab::More, MainTab::Library, MainTab::Updates, MainTab::History] {
            let expected_dx = if idx(cur) > idx(to) { st.width } else { -st.width };
            st.switch_main_tab(to, &db);
            cur = to;
            st.page_change_seen();
            let mut b = draw();
            finish(&mut b, &st);
            let incoming = b.instances().iter().rev().find(|i| i.rect == [content.x + expected_dx, content.y, content.w, content.h]).unwrap();
            assert!(incoming.color[3] > 0.0 && incoming.color[3] < 1.0, "{to:?}: incoming content is already drawn");
            let fixed = b.instances().iter().find(|i| i.rect == [control.x, control.y, control.w, control.h]).unwrap();
            assert_eq!(fixed.color[3], 1.0, "the header and bar stay still");
            st.advance_motion_ms(1000.0);
            let mut rest = draw();
            finish(&mut rest, &st);
            assert_eq!(rest.len(), 2, "no outgoing page or animation drawing remains");
        }
        // Desktop Modern also animates tab transitions smoothly; Classic stays instant.
        st.desktop = true;
        st.switch_main_tab(MainTab::Browse, &db);
        st.page_change_seen();
        let mut b = draw();
        finish(&mut b, &st);
        assert!(b.len() > 2, "desktop Modern slides tabs like mobile");
        st.advance_motion_ms(400.0);
        st.settings.look = Look::Classic;
        st.switch_main_tab(MainTab::Library, &db);
        st.page_change_seen();
        let mut c = draw();
        finish(&mut c, &st);
        assert_eq!(c.len(), 2);
        assert_eq!(c.instances()[0].rect, [content.x, content.y, content.w, content.h]);
        assert_eq!(c.instances()[0].color[3], 1.0);
    }

    #[test]
    fn the_trailing_capsule_resizes_in_place_and_its_icons_cross_fade() {
        let st = AppState::new(1.0);
        let (old, new) = (Rect::new(300.0, 10.0, 100.0, 44.0), Rect::new(340.0, 10.0, 60.0, 44.0));
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        capsule(&mut b, old);
        let cf = b.controls_from();
        OLD_TRAIL.with(|o| *o.borrow_mut() = (Some(old), b.range(cf, b.len()).to_vec()));
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 0.5);
        let it = b.instances();
        assert_eq!(it.len(), 4, "page, body, new icon, old icon");
        assert!(it[1].rect[2] > 60.0 && it[1].rect[2] < 100.0, "the body is between the two sizes: {}", it[1].rect[2]);
        assert!((it[2].color[3] - 0.5).abs() < 1e-6, "the new icon fades in");
        assert!(it[3].color[3] > 0.0 && it[3].color[3] <= 0.5 && it[3].rect[0] > 340.0, "the old icon fades out where it was");
        // An old icon that the shrinking capsule has left behind is not drawn at all.
        let mut b = Batch::new();
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 0.5);
        let old_icon_cx = 350.0;
        let cap_left = lerp(300.0, 340.0, 0.5);
        assert!(old_icon_cx > cap_left, "(the icon is inside at this moment)");
        let mut b = Batch::new();
        b.mark_controls();
        let (far_old, far_new) = (Rect::new(300.0, 10.0, 100.0, 44.0), Rect::new(360.0, 10.0, 40.0, 44.0));
        capsule(&mut b, far_new);
        OLD_TRAIL.with(|o| {
            let mut items = Vec::new();
            let mut tmp = Batch::new();
            tmp.circle(310.0, 32.0, 4.0, Rgba::hex(0x000000));
            tmp.rect(far_old, Rgba::hex(0xffffff), 22.0);
            items.extend_from_slice(tmp.instances());
            *o.borrow_mut() = (Some(far_old), items);
        });
        trailing_change(&mut b, &st, Some(far_new), 0.8);
        assert_eq!(b.instances().last().unwrap().color[3], 0.0, "an old icon outside the capsule is gone");
        // Done: the body is the new capsule and the old icon is gone.
        let mut b = Batch::new();
        b.mark_controls();
        capsule(&mut b, new);
        trailing_change(&mut b, &st, Some(new), 1.0);
        assert_eq!(b.instances()[0].rect, [340.0, 10.0, 60.0, 44.0]);
        assert_eq!(b.instances().last().unwrap().color[3], 0.0, "the old icon is fully gone");
    }

    fn bar_items(z: Rect) -> Vec<Instance> {
        let mut t = Batch::new();
        t.rect(Rect::new(z.x + 40.0, z.y + 40.0, z.w - 80.0, z.h - 80.0), Rgba::hex(0xffffff), 20.0);
        t.circle(z.x + z.w * 0.5, z.y + z.h * 0.5, 4.0, Rgba::hex(0x000000));
        t.instances().to_vec()
    }

    #[test]
    fn a_bar_the_new_page_lacks_fades_out_where_it_was_and_one_it_gains_fades_in() {
        let z = Rect::new(0.0, 700.0, 400.0, 160.0);
        let old = (Some(z), bar_items(z));
        // Going to a page without a bar: the old bar is put back, fainter as the change goes on.
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        bar_change(&mut b, &old, None, 0.25);
        assert_eq!(b.len(), 3, "the page and the old bar's two pieces");
        assert!((b.instances()[1].color[3] - 0.75).abs() < 1e-3, "three quarters left: {}", b.instances()[1].color[3]);
        let mut b = Batch::new();
        b.mark_controls();
        bar_change(&mut b, &old, None, 1.0);
        assert!(b.instances().iter().all(|i| i.color[3] == 0.0), "gone when the change is done");
        // Coming to a page with a bar from one without: the bar in the new page's controls forms.
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        b.rect(Rect::new(z.x + 40.0, z.y + 40.0, z.w - 80.0, z.h - 80.0), Rgba::hex(0xffffff), 20.0);
        b.circle(z.x + z.w * 0.5, z.y + z.h * 0.5, 4.0, Rgba::hex(0x000000));
        bar_change(&mut b, &(None, Vec::new()), Some(z), 0.25);
        assert!((b.instances()[1].color[3] - 0.25).abs() < 1e-3, "a quarter formed: {}", b.instances()[1].color[3]);
        // Both pages have a bar: nothing changes.
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Rgba::hex(0x123456), 0.0);
        b.mark_controls();
        b.rect(Rect::new(z.x + 40.0, z.y + 40.0, z.w - 80.0, z.h - 80.0), Rgba::hex(0xffffff), 20.0);
        b.circle(z.x + z.w * 0.5, z.y + z.h * 0.5, 4.0, Rgba::hex(0x000000));
        bar_change(&mut b, &old, Some(z), 0.25);
        assert_eq!(b.len(), 3);
        assert_eq!(b.instances()[1].color[3], 1.0);
    }

    #[test]
    fn classic_skips_page_slide_cloning() {
        let mut st = AppState::new(2.0);
        st.settings.look = manga_core::model::Look::Classic;
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 100.0, 100.0), Rgba::hex(0x123456), 0.0);
        finish(&mut b, &st);
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn old_page_glass_is_flattened_so_back_slide_never_captures_before_new_page() {
        use manga_core::model::Look;
        use manga_core::ui::Screen;
        let mut st = AppState::new(2.0);
        st.settings.look = Look::Modern;
        st.settings.frosted_glass = true;
        st.width = 780.0;
        st.height = 1688.0;
        st.screen = Screen::MangaDetail;
        st.page_change_seen();
        let mut prev = Batch::new();
        prev.glass_frosted(Rect::new(20.0, 200.0, 300.0, 88.0), 44.0, [0.1, 0.1, 0.1, 0.5], true, 2.0, Default::default(), 0.0);
        prev.mark_controls();
        finish(&mut prev, &st);

        st.screen = manga_core::ui::Screen::Main(manga_core::ui::MainTab::Library);
        st.page_change_seen();
        let mut next = Batch::new();
        next.rect(Rect::new(20.0, 300.0, 200.0, 300.0), Rgba::hex(0x4488cc), 12.0);
        next.mark_controls();
        next.glass_frosted(Rect::new(20.0, 1500.0, 740.0, 124.0), 62.0, [0.1, 0.1, 0.1, 0.5], true, 2.0, Default::default(), 0.0);
        finish(&mut next, &st);

        let items = next.instances();
        let incoming_cover = items.iter().position(|i| i.rect[3] == 300.0).expect("incoming library cover");
        let first_backdrop = items.iter().position(manga_platform::render::needs_backdrop).expect("floating navbar needs backdrop");
        assert!(
            incoming_cover < first_backdrop,
            "incoming cover ({incoming_cover}) must draw before first backdrop capture ({first_backdrop})"
        );
    }

    #[test]
    fn opening_global_search_never_draws_old_trailing_capsule_over_search_field() {
        use manga_core::model::Look;
        use manga_core::ui::{MainTab, Screen};
        let mut st = AppState::new(3.0);
        st.settings.look = Look::Modern;
        st.settings.frosted_glass = true;
        st.width = 1179.0;
        st.height = 2556.0;
        st.top_ins = 160.0;
        st.screen = Screen::Main(MainTab::Browse);
        st.page_change_seen();
        let trail = st.header_rects().trailing.expect("Browse trailing capsule");
        let mut prev = Batch::new();
        prev.mark_controls();
        prev.glass_frosted(trail, 22.0, [0.1, 0.1, 0.1, 0.5], true, 3.0, Default::default(), 0.0);
        finish(&mut prev, &st);

        st.push_screen(Screen::GlobalSearch);
        st.page_change_seen();
        let field = st.search_field_rect().expect("GlobalSearch wide field");
        let mut next = Batch::new();
        next.rect(Rect::new(0.0, 200.0, 300.0, 40.0), Rgba::hex(0x222222), 10.0);
        next.mark_controls();
        next.rect(field, Rgba::hex(0x2c2c2e), field.h * 0.5);
        finish(&mut next, &st);

        let right_glass_over_field = next.instances().iter().any(|i| {
            i.params[3] == KIND_GLASS && (i.rect[0] - trail.x).abs() < 2.0 && (i.rect[2] - trail.w).abs() < 2.0
        });
        assert!(!right_glass_over_field, "old Browse trailing glass must not stamp over GlobalSearch field");
    }
}
