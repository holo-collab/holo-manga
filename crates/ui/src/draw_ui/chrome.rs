//! Headers, inline search bar, media switch, and navigation chrome (sidebar, rail, bottom tabs,
//! floating glass bar, and Liquid Glass active tab lens).

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{button_h_dp, button_rect, button_width, label_baseline, ButtonKind, ButtonSize};
use manga_core::ui::{AppState, BrowseFeed, BrowseSubTab, MainTab, Screen, LANG_CHIP_RIGHT};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_button;

use super::widgets::{
    bar_fill, draw_centered_text, draw_close_icon, draw_filter_icon, draw_icon_badge_dot,
    draw_refresh_icon, draw_search_icon, draw_sync_icon, rect_center,
};
use super::{bar_glass, bg, control_glass, glass_on, glass_over};

/// How wide the phone's bottom bar draws its filled icons.
pub(crate) use holo_glass::icons::BAR_ICON_FILLED_DP;

/// How wide the rail's filled icons are drawn: a round one is about 23 dp across, like Apple's.
const RAIL_ICON_DP: f32 = 27.0;

// --- Shared Liquid Glass Panel & Active Tab Lens Helpers ---

/// Deferred Liquid Glass refractive droplet overlay drawn after tab icons/labels.
struct NavLensState {
    mark: Rect,
    lift: f32,
    fade: f32,
}

/// Draws a floating flat glass panel (sidebar / rail) when Frosted glass is on, or a solid card
/// fallback (with optional outline) when glass is off.
#[allow(clippy::too_many_arguments)]
fn draw_flat_glass_panel(
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    d: f32,
    panel: Rect,
    radius: f32,
    glass_light_outline_a: f32,
    fallback_outline: Option<(f32, f32)>,
) {
    let dark = glass::is_dark(pal);
    if glass_on(st) {
        let strength = if dark { 1.0 } else { 0.4 };
        glass::shadow_sized(batch, pal, d, panel, radius, strength, panel.w / d);
        batch.glass_flat(panel, radius, Rgba::hex(pal.glass).0, dark, d, glass::live());
        let edge = if dark {
            Rgba::hex(0xFFFFFF).with_alpha(0.16)
        } else {
            Rgba::hex(0x000000).with_alpha(glass_light_outline_a)
        };
        batch.outline(panel, edge, radius, d);
    } else {
        batch.rect(panel, Rgba::hex(pal.card), radius);
        if let Some((dark_a, light_a)) = fallback_outline {
            let edge = if dark {
                Rgba::hex(0xFFFFFF).with_alpha(dark_a)
            } else {
                Rgba::hex(0x000000).with_alpha(light_a)
            };
            batch.outline(panel, edge, radius, d);
        }
    }
}

/// Draws the resting active-tab capsule and under-lens shadow behind icons/labels, returning a
/// `NavLensState` if the lifted refractive Liquid Glass droplet should be drawn over them afterwards.
#[allow(clippy::too_many_arguments)]
fn prepare_nav_lens(
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    d: f32,
    container: Rect,
    mark: Rect,
    rest_color: Rgba,
    rest_radius: f32,
    fade: f32,
) -> Option<NavLensState> {
    let lift = manga_core::motion::lift_nav((container.x, container.y, container.w, container.h), st.tab_mark_lifting());
    let rest_a = fade * (1.0 - manga_core::motion::sstep(0.0, 0.25, lift));
    if rest_a > 0.003 {
        batch.rect(mark, rest_color.with_alpha(rest_color.0[3] * rest_a), rest_radius);
    }
    if lift > glass::MARK_LIFT_MIN {
        glass::draw_tab_lens_shadow(batch, pal, d, mark, lift, fade);
        Some(NavLensState { mark, lift, fade })
    } else {
        None
    }
}

fn finish_nav_lens(batch: &mut Batch, pal: &Palette, d: f32, lens: Option<NavLensState>) {
    if let Some(l) = lens {
        glass::draw_tab_lens_overlay(batch, pal, d, l.mark, l.lift, l.fade);
    }
}

/// Blends inactive and active glass tab ink based on proximity `near` of the sliding tab mark.
fn lerp_tab_ink(pal: &Palette, place: f32, index: usize, snap_active: bool) -> (f32, Rgba) {
    let near = (1.0 - (place - index as f32).abs()).clamp(0.0, 1.0);
    let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
    let col = if snap_active && near > 0.999 {
        chosen
    } else {
        let mix = |a: f32, b: f32| a + (b - a) * near;
        Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0])
    };
    (near, col)
}

// --- Shared Header Helpers ---

/// Classic sub-page / search header base: bar fill, 2 dp accent rule along its bottom, and Back
/// chevron on the left.
fn draw_classic_sub_header_base(batch: &mut Batch, st: &AppState, pal: &Palette, x: f32, w: f32, back_cy: f32) {
    let d = st.density;
    let hb = st.header_bottom();
    batch.rect(Rect::new(x, 0.0, w, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(x, hb - 2.0 * d, w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    glass::draw_back_chevron(batch, x + 24.0 * d, back_cy, d, Rgba::hex(pal.accent));
}

/// Glass phone search header: page backing, round glass Back button, search text-field pill with
/// magnifier, optional query text, and trailing clear disc.
#[allow(clippy::too_many_arguments)]
fn draw_glass_search_bar(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    x: f32,
    w: f32,
    back: Rect,
    field: Rect,
    cross: Rect,
    query: Option<&str>,
) {
    let d = st.density;
    let (fill, under) = (control_glass(st), bg(st));
    batch.rect(Rect::new(x, 0.0, w, st.header_bottom()), Rgba::hex(under), 0.0);
    glass::draw_capsule(batch, pal, d, back, fill, under);
    let (bx, by) = rect_center(back);
    let ink = glass::glass_ink(pal, false);
    glass::draw_back_chevron(batch, bx, by, d, ink);
    crate::parts::draw_text_field(batch, pal, d, field, field.h * 0.5, 1.0);
    draw_search_icon(batch, field.x + 26.0 * d, field.y + field.h * 0.5, d, ink);
    if let Some(q) = query {
        let em = pal.px(Role::Body, d);
        let room = (cross.x - field.x - 50.0 * d).max(20.0 * d);
        let base = label_baseline(field.y, field.h, em);
        r.text(gl, batch, q, field.x + 50.0 * d, base, em, room, Rgba::hex(pal.text), pal.weight(Role::Body));
    }
    glass::draw_clear_disc(batch, pal, d, cross.x + cross.w * 0.5 - 4.0 * d, cross.y + cross.h * 0.5);
}

fn draw_header_trailing_capsule(batch: &mut Batch, pal: &Palette, d: f32, h: &gp::HeaderRects, fill: Fill, under: u32) {
    if let Some(t) = h.trailing {
        glass::draw_capsule(batch, pal, d, t, fill, under);
    }
}

// --- Inline Search & Main Headers ---

/// Modern with Frosted glass on: the inline search's one glass field from Back to the cross,
/// `m` of the way open (1 is whole).
pub(super) fn draw_inline_field(batch: &mut Batch, st: &AppState, m: f32) {
    batch.mark_controls();
    let (pal, d) = (palette(st), st.density);
    let Some(f) = st.inline_field_rect() else { return };
    let from = st.search_from.unwrap_or(f);
    let sh = manga_core::motion::menu_shape(m, st.motion.reduced, [from.x, from.y, from.w, from.h], from.h * 0.5, [f.x, f.y, f.w, f.h], f.h * 0.5);
    let cover = st.search_cover();
    let band = Rect::new(st.content_left(), 0.0, st.content_width(), st.header_bottom());
    batch.rect(band, Rgba::hex(bar_fill(st, pal)).with_alpha(cover), 0.0);
    crate::parts::draw_text_field(batch, pal, d, Rect::new(sh.x, sh.y, sh.w, sh.h), sh.radius, sh.materialise);
    if sh.words > 0.01 {
        let ink = glass::glass_ink(pal, false).with_alpha(sh.words);
        let cy = f.y + f.h * 0.5;
        glass::draw_back_chevron(batch, f.x + 22.0 * d, cy, d, ink);
        if sh.words > 0.6 {
            glass::draw_clear_disc(batch, pal, d, f.x + f.w - 22.0 * d, cy);
        }
    }
}

fn draw_inline_search_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    batch.mark_controls();
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let cx = st.content_left();
    let cw = st.content_width();
    let cy = gp::header_cy(st.top_ins, d);
    if st.inline_field_rect().is_some() {
        batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
        draw_inline_field(batch, st, 1.0);
        return;
    }
    if pal.round {
        batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
        let (fill, under) = (control_glass(st), bg(st));
        let back = gp::round_button(cx + gp::SIDE_DP * d, cy, d);
        let clear = gp::capsule(cx + cw - gp::SIDE_DP * d, cy, 1, d).rect;
        if let (Some(field), Some(cross)) = (st.search_field_rect(), st.search_clear_rect()) {
            draw_glass_search_bar(gl, r, batch, st, pal, cx, cw, back, field, cross, None);
            return;
        }
        for b in [back, clear] {
            glass::draw_capsule(batch, pal, d, b, fill, under);
        }
        glass::draw_back_chevron(batch, back.x + back.w * 0.5, cy, d, glass::glass_ink(pal, false));
        glass::draw_cross(batch, clear.x + clear.w * 0.5, cy, d, glass::glass_ink(pal, false));
        let (x0, x1) = (back.x + back.w + 12.0 * d, clear.x - 12.0 * d);
        batch.rect(Rect::new(x0, cy + 14.0 * d, (x1 - x0).max(20.0), 1.5 * d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
        return;
    }
    draw_classic_sub_header_base(batch, st, pal, cx, cw, cy);
    batch.rect(Rect::new(cx + 48.0 * d, hb - 8.0 * d, (cw - 96.0 * d).max(20.0), 1.5 * d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
    draw_close_icon(batch, st.width - 26.0 * d, cy, d, Rgba::hex(pal.sub));
}

pub(super) fn draw_main_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, tab: MainTab) {
    let pal = palette(st);
    if pal.round && st.top_pinned() {
        batch.mark_controls();
        crate::library_draw::draw_pinned(gl, r, batch, st);
    }
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    if pal.round {
        draw_main_header_modern(gl, r, batch, st, tab);
        return;
    }
    let d = st.density;
    let hb = st.header_bottom();
    let cx = st.content_left();
    let cw = st.content_width();
    batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(cx, hb - d, cw, d), Rgba::hex(pal.div), 0.0);
    let title = if st.ext_page_open() { st.tr("Extensions") } else { st.tr(tab.label()) };
    let ty = st.top_ins + 34.0 * d;
    let title_max = if st.shows_media_switch() { st.main_title_slot() - 24.0 * d } else { (cw - 180.0 * d).max(60.0) };
    if st.ext_page_open() {
        glass::draw_back_chevron(batch, cx + 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
        let room = (cw - 52.0 * d - 190.0 * d).max(60.0);
        let em = sub_title_px(r, st, pal, title, room);
        r.text(gl, batch, title, cx + 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    } else if !(st.shows_media_switch() && st.main_title_slot() == 0.0) {
        let em = pal.px(Role::PageTitle, d);
        let w = st.cached_text_w(title, em, || r.measure(title, em, 4000.0 * d, pal.weight(Role::PageTitle)));
        let em = if w > title_max { (em * title_max / w).max(em * 0.5) } else { em };
        r.text(gl, batch, title, cx + 16.0 * d, ty, em, title_max, Rgba::hex(pal.text), pal.weight(Role::PageTitle));
    }
    if st.shows_media_switch() {
        draw_media_switch(gl, r, batch, st);
    }
    let icy = st.top_ins + 27.0 * d;
    match tab {
        MainTab::Library => {
            let cnt_val = st.visible_library_count();
            let lock = st.lock_button_shown();
            let sw = st.media_switch_rect();
            let cnt = manga_core::ui::titles_label(cnt_val);
            let cw_pill = (r.measure(&cnt, pal.px(Role::Badge, d), 100.0 * d, pal.weight(Role::Badge)) + 14.0 * d).max(24.0 * d);
            let right_w = if st.desktop || lock { 146.0 } else { 94.0 };
            if !st.desktop && (cnt_val > 0 || !st.lib_titles().is_empty()) && sw.x + sw.w + 8.0 * d + cw_pill < st.width - right_w * d {
                let px = sw.x + sw.w + 8.0 * d;
                batch.rect(Rect::new(px, st.top_ins + 16.0 * d, cw_pill, 20.0 * d), Rgba::hex(pal.accent).with_alpha(0.22), 0.0);
                r.text(gl, batch, &cnt, px + 7.0 * d, st.top_ins + 30.0 * d, pal.px(Role::Badge, d), cw_pill, Rgba::hex(pal.accent), pal.weight(Role::Badge));
            }
            let search_col = if st.library_query.is_empty() { Rgba::hex(pal.sub) } else { Rgba::hex(pal.accent) };
            let filt_col = if st.library_filter.any_active() { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
            if st.desktop || lock {
                draw_search_icon(batch, st.width - 132.0 * d, icy, d, search_col);
                draw_filter_icon(batch, st.width - 80.0 * d, icy, d, filt_col);
                if lock {
                    glass::draw_line_icon(batch, LineIcon::Lock, st.width - 28.0 * d, icy, 22.0 * d, Rgba::hex(pal.accent));
                } else {
                    draw_sync_icon(batch, st.width - 28.0 * d, icy, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
                }
            } else {
                draw_search_icon(batch, st.width - 80.0 * d, icy, d, search_col);
                draw_filter_icon(batch, st.width - 28.0 * d, icy, d, filt_col);
            }
        }
        MainTab::Updates => {
            if st.desktop {
                draw_sync_icon(batch, st.width - 28.0 * d, icy, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
            }
        }
        MainTab::History => {
            header_button(gl, r, batch, st, pal, st.tr("Clear"), 64.0, ButtonKind::Quiet, true);
        }
        MainTab::Browse => match st.browse_subtab {
            BrowseSubTab::Sources | BrowseSubTab::Extensions => {
                let ext = st.ext_page_open();
                let q = if ext { &st.ext_query } else { &st.source_query };
                let scol = if q.is_empty() { Rgba::hex(pal.sub) } else { Rgba::hex(pal.accent) };
                if ext {
                    draw_search_icon(batch, st.width - 112.0 * d, icy, d, scol);
                    header_button(gl, r, batch, st, pal, st.tr("Languages"), 72.0, ButtonKind::Tinted, false);
                } else {
                    draw_search_icon(batch, st.width - 164.0 * d, icy, d, scol);
                    glass::draw_line_icon(batch, LineIcon::Globe, st.width - 124.0 * d, icy, 20.0 * d, Rgba::hex(pal.sub));
                    let label = st.browse_tab_label(BrowseSubTab::Extensions);
                    header_button(gl, r, batch, st, pal, &label, 92.0, ButtonKind::Tinted, false);
                }
            }
            BrowseSubTab::Migrate => {}
        },
        MainTab::More => {}
    }
}

/// Modern's tab header: plain page, the title at 16, the Manga | Anime track beside the
/// controls, and the controls as glass (a capsule of icons, a round button, or words).
fn draw_main_header_modern(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, tab: MainTab) {
    batch.mark_controls();
    let pal = palette(st);
    let d = st.density;
    let (cx, cw, hb) = (st.content_left(), st.content_width(), st.header_bottom());
    let (mut fill, under) = (control_glass(st), bg(st));
    if st.ext_has_back() {
        let h = draw_opened_chrome(gl, r, batch, st, st.tr("Extensions"), "");
        let (x, y) = rect_center(h.boxes[0]);
        draw_search_icon(batch, x, y, d, glass::glass_ink(pal, !st.ext_query.is_empty()));
        let (x, y) = rect_center(h.boxes[1]);
        glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, glass::glass_ink(pal, false));
        return;
    }
    let flow = st.library_flow();
    let top_scrolls = st.title_scrolls();
    let scrolled = st.header_edge_on();
    if flow && st.selecting_titles() {
        crate::library_draw::draw_selection_header(gl, r, batch, st, scrolled);
        return;
    }
    if !st.header_words().is_empty() {
        let w = glass::text_capsule_words(r, pal, d, st.header_words());
        st.set_header_words_w(w);
    }
    let h = st.header_rects();
    let title = if st.ext_page_open() { st.tr("Extensions") } else { st.tr(tab.label()) };
    let (em, room) = if st.shows_media_switch() {
        let key = crate::palette::title_width_key("main", title, cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.header_title_width.0 != key {
            st.header_title_width = (key, r.measure(title, pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle)));
        }
        let widest_key = crate::palette::title_width_key("widest", st.ui_language(), cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.main_title_widest.0 != widest_key {
            let widest = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse]
                .into_iter()
                .map(|t| r.measure(st.tr(t.label()), pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle)))
                .fold(0.0, f32::max);
            st.main_title_widest = (widest_key, widest);
        }
        (st.header_title_dp(st.header_title_width.1), (st.main_title_slot() - 28.0 * d).max(20.0 * d))
    } else if matches!(st.screen, Screen::Main(_)) && !st.ext_page_open() {
        (gp::MAIN_TITLE_DP, h.title_room)
    } else {
        (pal.ty.size(Role::PageTitle), h.title_room)
    };
    let pinned = st.top_pinned();
    let solid_band = scrolled && !glass_on(st) && (top_scrolls || st.desk_under_glass()) && !pinned;
    if solid_band {
        crate::library_draw::draw_edge(batch, st);
    }
    if top_scrolls {
        let hh = gp::HeaderRects { title_room: room, cy: h.cy + st.big_title_dy(), ..h };
        glass::draw_header_title(gl, r, batch, pal, d, &hh, title, Role::PageTitle, em * d, Rgba::hex(pal.text));
        if st.shows_media_switch() && !st.top_scrolls() {
            draw_media_switch(gl, r, batch, st);
        }
    }
    if top_scrolls || st.desk_under_glass() {
        if scrolled {
            if !solid_band && !pinned {
                crate::library_draw::draw_edge(batch, st);
            }
            if glass_on(st) {
                fill = Fill::Frost;
            }
        }
    } else {
        batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(under), 0.0);
        glass::draw_header_title(gl, r, batch, pal, d, &gp::HeaderRects { title_room: room, ..h }, title, Role::PageTitle, em * d, Rgba::hex(pal.text));
        if st.shows_media_switch() {
            draw_media_switch(gl, r, batch, st);
        }
    }
    let ink = |on: bool| glass::glass_ink(pal, on);
    let glass_bg = glass_over(pal, under);
    match tab {
        MainTab::Library => {
            draw_header_trailing_capsule(batch, pal, d, &h, fill, under);
            let (x, y) = rect_center(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.library_query.is_empty()));
            let (x, y) = rect_center(h.boxes[1]);
            draw_filter_icon(batch, x, y, d, ink(st.library_filter.any_active()));
            if st.filter_dot() {
                let b = h.boxes[1];
                draw_icon_badge_dot(batch, b.x + b.w - 10.0 * d, b.y + 10.0 * d, d, Rgba::hex(pal.main), Some(glass_bg));
            }
            if h.n_boxes > 2 {
                let (x, y) = rect_center(h.boxes[2]);
                if st.lock_button_shown() {
                    glass::draw_line_icon_cached(gl, r, batch, LineIcon::Lock, x, y, 20.0 * d, ink(false));
                } else {
                    draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
                }
            }
        }
        MainTab::Updates if st.glass_page() => {
            draw_header_trailing_capsule(batch, pal, d, &h, fill, under);
            let (x, y) = rect_center(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.updates_query.is_empty()));
            let (x, y) = rect_center(h.boxes[1]);
            glass::draw_line_icon_cached(gl, r, batch, LineIcon::Select, x, y, 20.0 * d, ink(false));
            if h.n_boxes > 2 {
                let (x, y) = rect_center(h.boxes[2]);
                draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
            }
        }
        MainTab::Updates => {
            if h.n_boxes > 0 {
                glass::draw_capsule(batch, pal, d, h.boxes[0], fill, under);
                let (x, y) = rect_center(h.boxes[0]);
                draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
            }
        }
        MainTab::History if st.glass_page() => {
            draw_header_trailing_capsule(batch, pal, d, &h, fill, under);
            let (x, y) = rect_center(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.history_query.is_empty()));
            let (x, y) = rect_center(h.boxes[1]);
            glass::draw_line_icon_cached(gl, r, batch, LineIcon::Trash, x, y, 20.0 * d, ink(false));
        }
        MainTab::History => {
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], st.tr("Clear"), fill, under, Rgba::hex(if glass::is_dark(pal) { pal.red } else { pal.error_text }));
        }
        MainTab::Browse => {
            if st.browse_subtab != BrowseSubTab::Migrate {
                let ext = st.ext_page_open();
                let q = if ext { &st.ext_query } else { &st.source_query };
                draw_header_trailing_capsule(batch, pal, d, &h, fill, under);
                let (x, y) = rect_center(h.boxes[0]);
                draw_search_icon(batch, x, y, d, ink(!q.is_empty()));
                let (x, y) = rect_center(h.boxes[1]);
                glass::draw_line_icon_cached(gl, r, batch, LineIcon::Globe, x, y, 20.0 * d, ink(false));
                if !ext {
                    let (x, y) = rect_center(h.boxes[2]);
                    glass::draw_line_icon_cached(gl, r, batch, LineIcon::Puzzle, x, y, 20.0 * d, ink(false));
                    if st.extensions_dot() {
                        let b = h.boxes[2];
                        draw_icon_badge_dot(batch, b.x + b.w - 13.0 * d, b.y + 13.0 * d, d, Rgba::hex(pal.main), None);
                    }
                }
            }
        }
        MainTab::More => {}
    }
}

/// A button at the right end of a main header: a standard button high, as wide as its
/// words plus 8 dp each side (at least `min_dp`), its label centred.
#[allow(clippy::too_many_arguments)]
fn header_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, label: &str, min_dp: f32, kind: ButtonKind, danger: bool) {
    let d = st.density;
    let lw = r.measure(label, pal.px(Role::Button, d), 200.0 * d, pal.weight(Role::Button));
    let w = button_width(lw, min_dp, d);
    let rect = button_rect(st.width - 12.0 * d, st.top_ins + 27.0 * d, w, button_h_dp(ButtonSize::Standard, pal.round), d);
    st.set_drawn_ctl(rect);
    draw_button(gl, r, batch, pal, d, rect, label, kind, danger);
}

/// The Manga | Anime switch. Modern: a segmented control on a plain track with a raised
/// thumb; Classic: the outlined box with the chosen half filled Holo blue.
pub(crate) fn draw_media_switch(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    draw_media_switch_in(gl, r, batch, st, st.media_switch_rect(), st.top_fade().switch);
}

/// The same control in another place (the Extensions page's first row).
pub(crate) fn draw_media_switch_in(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, p: Rect, fade: f32) {
    let pal = palette(st);
    let d = st.density;
    let kinds = st.available_media_kinds();
    let n = kinds.len();
    let cur = kinds.iter().position(|&k| k == st.media_kind()).unwrap_or(0);
    let labels3 = [st.tr("Manga"), st.tr("Anime"), st.tr("Novels")];
    let labels_slice: &[&str] = if n == 3 { &labels3 } else { &labels3[..2] };
    let same_rect = |a: Rect, b: Rect| (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5 && (a.w - b.w).abs() < 0.5;
    let (drag_place, held) = if same_rect(st.media_switch_rect(), p) {
        st.seg_drag_state(manga_core::ui::SegDragKind::MediaSwitch)
    } else if st.ext_kind_tabs_rect().is_some_and(|r| same_rect(r, p)) {
        st.seg_drag_state(manga_core::ui::SegDragKind::ExtKindTabs)
    } else {
        (None, false)
    };
    let target = drag_place.unwrap_or(cur as f32);
    if pal.round {
        let seg = gp::segmented(p.x, p.y, p.w, n, d);
        let sticky_bar = same_rect(st.media_switch_rect(), p) && !st.media_switch_below();
        if sticky_bar {
            glass::draw_segmented_sticky(gl, r, batch, pal, d, &seg, labels_slice, Some(target), fade, held, Some((bar_glass(st), bg(st))), seg.track);
        } else {
            glass::draw_segmented_interactive(gl, r, batch, pal, d, &seg, labels_slice, Some(target), fade, held, Some((bar_glass(st), bg(st))));
        }
        return;
    }
    let part = p.w / n as f32;
    let (place, _, _) = manga_core::motion::knob_motion(p.x, p.y, target);
    let place = place.clamp(0.0, n.saturating_sub(1) as f32);
    let on = Rect::new(p.x + part * place, p.y, part, p.h);
    batch.rect(on, Rgba::hex(pal.accent), 0.0);
    batch.outline(p, Rgba::hex(pal.accent), 0.0, 1.0 * d);
    for (i, lbl) in labels_slice.iter().enumerate() {
        let active = (place - i as f32).abs() < 0.5;
        let col = if active { Rgba::hex(pal.on_accent) } else { Rgba::hex(pal.sub) };
        draw_centered_text(gl, r, batch, &lbl.to_uppercase(), p.x + i as f32 * part, part, p.y + p.h * 0.5 + 4.5 * d, pal.px(Role::TabLabel, d), part, col, pal.weight(Role::TabLabel));
    }
}

// --- Sub-Page Headers ---

/// The size (pixels) of a sub-page title: 22 dp, stepping down when the controls beside it
/// leave too little room. Measured once per title, room and density, then remembered.
pub(crate) fn sub_title_px(r: &mut Renderer, st: &mut AppState, pal: &Palette, title: &str, room: f32) -> f32 {
    let d = st.density;
    let key = crate::palette::title_width_key("sub", title, room, d, pal.round, pal.ty.size(Role::SubTitle));
    if st.header_title_width.0 != key {
        st.header_title_width = (key, r.measure(title, pal.px(Role::SubTitle, d), f32::MAX, pal.weight(Role::SubTitle)));
    }
    crate::palette::sub_title_dp(pal.ty.size(Role::SubTitle), st.header_title_width.1, room) * d
}

/// Modern, every opened page: the glass Back button, the title (17, left aligned, taking
/// all the room the controls leave) and the glass pieces at the right, drawn empty.
fn draw_opened_chrome(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, title: &str, words: &str) -> gp::HeaderRects {
    let pal = palette(st);
    let d = st.density;
    batch.mark_controls();
    let (mut fill, under) = (control_glass(st), bg(st));
    if st.rows_under_header() {
        if st.header_edge_on() {
            crate::library_draw::draw_edge(batch, st);
            if glass_on(st) {
                fill = Fill::Frost;
            }
        }
    } else {
        let hb = st.header_bottom();
        if pal.round && !pal.square && st.scroll_y > 0.5 {
            glass::draw_edge_fade(batch, st.width, hb, hb + glass::EDGE_FADE_DP * d, under);
        }
        batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(under), 0.0);
    }
    if !words.is_empty() {
        let w = glass::text_capsule_words(r, pal, d, words);
        st.set_header_words_w(w);
    }
    let h = st.header_rects();
    if let Some(back) = h.lead {
        let form = st.back_form();
        glass::draw_capsule_formed(batch, pal, d, back, fill, under, form);
        let (bx, by) = rect_center(back);
        glass::draw_back_chevron(batch, bx, by, d, glass::glass_ink(pal, false).with_alpha(form));
    }
    if let (Some(t), Some((_, gp::Trailing::Icons(_)))) = (h.trailing, st.header_spec()) {
        glass::draw_capsule(batch, pal, d, t, fill, under);
    }
    let shown = 1.0 - st.edge_amount();
    if shown > 0.0 {
        let em = sub_title_px(r, st, pal, title, h.title_room);
        glass::draw_header_title(gl, r, batch, pal, d, &h, title, Role::SubTitle, em, Rgba::hex(pal.text).with_alpha(shown));
    }
    h
}

/// The two-column More page's list, beside one of the pages it opens on the right.
pub(super) fn draw_more_col_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if st.more_two_col() {
        crate::settings_draw::draw_more_list(gl, r, batch, st);
    }
}

pub(super) fn draw_sub_header(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
    actions: &[&str],
) {
    let pal = palette(st);
    let d = st.density;
    if pal.round {
        let words = st.header_words();
        let h = draw_opened_chrome(gl, r, batch, st, title, words);
        let (fill, under) = (control_glass(st), bg(st));
        if !words.is_empty() {
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], words, fill, under, glass::glass_ink(pal, false));
        }
        return;
    }
    draw_classic_sub_header_base(batch, st, pal, 0.0, st.width, st.top_ins + 27.0 * d);
    let ty = st.top_ins + 34.0 * d;
    let right_pad = (actions.len() as f32) * 68.0 * d + 16.0 * d;
    let room = crate::palette::sub_title_room(st.width, d, right_pad);
    let em = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));

    for (i, act) in actions.iter().rev().enumerate() {
        let right = st.width - (i as f32) * 68.0 * d - 12.0 * d;
        let room = if i == 0 { 80.0 * d } else { 64.0 * d };
        if act.is_empty() {
            continue;
        }
        let w = r.measure(act, pal.px(Role::Button, d), room, pal.weight(Role::Button));
        let rect = button_rect(right + 8.0 * d, st.top_ins + 27.0 * d, w + 16.0 * d, button_h_dp(ButtonSize::Standard, pal.round), d);
        st.set_drawn_ctl(rect);
        draw_button(gl, r, batch, pal, d, rect, act, ButtonKind::Tinted, false);
    }
}

pub(super) fn draw_sub_header_with_search(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
    show_web: bool,
    show_search: bool,
) {
    let pal = palette(st);
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    let d = st.density;
    if pal.round {
        if show_web && st.glass_page() {
            let h = draw_opened_chrome(gl, r, batch, st, title, "");
            let ink = glass::glass_ink(pal, false);
            let (x, y) = rect_center(h.boxes[0]);
            draw_search_icon(batch, x, y, d, glass::glass_ink(pal, st.browse_feed == BrowseFeed::Search && !st.browse_query.is_empty()));
            let (x, y) = rect_center(h.boxes[1]);
            glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, ink);
            if h.n_boxes > 2 {
                let (x, y) = rect_center(h.boxes[2]);
                glass::draw_dots(batch, x, y, 20.0 * d, Rgba::hex(pal.text));
            }
            return;
        }
        let words = if show_web { if st.active_source_has_menu() { st.tr("More") } else { st.tr("Website") } } else { "" };
        let h = draw_opened_chrome(gl, r, batch, st, title, words);
        let (fill, under) = (control_glass(st), bg(st));
        let ink = glass::glass_ink(pal, false);
        if show_web {
            let label = if st.active_source_has_menu() { st.tr("More") } else { st.tr("Website") };
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], label, fill, under, ink);
            glass::draw_capsule(batch, pal, d, h.boxes[1], fill, under);
            draw_search_icon(batch, h.boxes[1].x + h.boxes[1].w * 0.5, h.cy, d, ink);
        } else if show_search {
            draw_search_icon(batch, h.boxes[0].x + h.boxes[0].w * 0.5, h.cy, d, ink);
        }
        return;
    }
    draw_classic_sub_header_base(batch, st, pal, 0.0, st.width, st.top_ins + 27.0 * d);
    let ty = st.top_ins + 34.0 * d;
    let rpad = (if show_web { 64.0 } else { 0.0 } + if show_search { 56.0 } else { 0.0 } + 16.0) * d;
    let room = crate::palette::sub_title_room(st.width, d, rpad);
    let em = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    if show_web {
        let label = if st.active_source_has_menu() { st.tr("More") } else { st.tr("Website") };
        let w = r.measure(label, pal.px(Role::Button, d), 120.0 * d, pal.weight(Role::Button));
        st.set_drawn_ctl(Rect::new(st.width - 66.0 * d - w, st.top_ins + 27.0 * d - 18.0 * d, w + 16.0 * d, 36.0 * d));
        r.text(gl, batch, label, st.width - 58.0 * d - w, ty, pal.px(Role::Button, d), w + 2.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
    if show_search {
        draw_search_icon(batch, st.width - 32.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
    }
}

pub(super) fn draw_search_header_with_lang(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
) {
    batch.mark_controls();
    let pal = palette(st);
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    let d = st.density;
    let lbl = st.lang_chip_text();
    if let (true, Some(field), Some(cross)) = (st.glass_page(), st.search_field_rect(), st.search_clear_rect()) {
        let back = st.header_rects().lead.unwrap_or_default();
        draw_glass_search_bar(gl, r, batch, st, pal, 0.0, st.width, back, field, cross, Some(&st.global_query));
        return;
    }
    if pal.round {
        let em = pal.px(Role::Button, d);
        let w = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Button));
        st.set_header_words_w(w);
        let h = draw_opened_chrome(gl, r, batch, st, title, "");
        let (fill, under) = (control_glass(st), bg(st));
        let ink = glass::glass_ink(pal, false);
        glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], &lbl, fill, under, ink);
        glass::draw_capsule(batch, pal, d, h.boxes[1], fill, under);
        draw_search_icon(batch, h.boxes[1].x + h.boxes[1].w * 0.5, h.cy, d, ink);
        return;
    }
    let icy = st.top_ins + 27.0 * d;
    draw_classic_sub_header_base(batch, st, pal, 0.0, st.width, icy);
    let ty = st.top_ins + 34.0 * d;
    let em = pal.px(Role::Chip, d);
    let lw = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Chip));
    let cw = lw + 16.0 * d;
    let px = st.width - LANG_CHIP_RIGHT * d - cw;
    let room = (px - 60.0 * d).max(60.0);
    let em_title = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em_title, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    st.set_drawn_ctl(Rect::new(px, st.top_ins + 14.0 * d, cw, 26.0 * d));
    batch.rect(Rect::new(px, st.top_ins + 14.0 * d, cw, 26.0 * d), Rgba::hex(pal.accent).with_alpha(0.18), 0.0);
    r.text(gl, batch, &lbl, px + 8.0 * d, st.top_ins + 31.0 * d, em, lw + d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
    draw_search_icon(batch, st.width - 30.0 * d, icy, d, Rgba::hex(pal.accent));
}

// --- Tab Icons & Navigation Chrome ---

const fn tab_shape(t: MainTab) -> holo_glass::icons::TabShape {
    match t {
        MainTab::Library => holo_glass::icons::TabShape::Books,
        MainTab::Updates => holo_glass::icons::TabShape::Bell,
        MainTab::History => holo_glass::icons::TabShape::Clock,
        MainTab::Browse => holo_glass::icons::TabShape::Compass,
        MainTab::More => holo_glass::icons::TabShape::Dots,
    }
}

/// A tab's icon, drawn as the boards draw it: a 22 dp outline icon (stroke 1.9 on a 24 grid,
/// round ends), the three dots of More filled.
pub(crate) fn draw_tab_icon(batch: &mut Batch, t: MainTab, cx: f32, iy: f32, d: f32, col: Rgba, modern: bool) {
    holo_glass::icons::draw_tab_icon(batch, tab_shape(t), cx, iy, d, col, modern);
}

/// A tab's icon as the glass tab bars draw it: a filled shape, `size_dp` across, centred on (`cx`, `cy`).
#[cfg(test)]
pub(crate) fn draw_tab_icon_filled(batch: &mut Batch, t: MainTab, cx: f32, cy: f32, d: f32, size_dp: f32, col: Rgba) {
    holo_glass::icons::draw_tab_icon_filled(batch, tab_shape(t), cx, cy, d, size_dp, col, glass::round_icons());
}

/// Fast-path cached filled tab icon using the renderer's R8 glyph atlas (1 quad per icon).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_tab_icon_filled_cached(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, t: MainTab, cx: f32, cy: f32, d: f32, size_dp: f32, col: Rgba) {
    holo_glass::icons::draw_tab_icon_filled_cached(gl, r, batch, tab_shape(t), cx, cy, d, size_dp, col, glass::round_icons());
}

pub(crate) fn draw_subpage_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, _screen: (i32, i32)) {
    let Some(tab) = st.bar_tab().filter(|_| st.subpage_bar() && st.floating_bar()) else { return };
    batch.mark_controls();
    crate::library_draw::measure_words(r, st);
    draw_navigation(gl, r, batch, st, tab);
}

pub(super) fn draw_navigation(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    if st.big_on() {
        return;
    }
    if st.framed_main() {
        if st.library_tray_drawn() {
            batch.mark_controls();
            crate::library_draw::draw_tray(gl, r, batch, st);
        }
        return;
    }
    if st.wide_sidebar() {
        draw_sidebar(gl, r, batch, st, active, st.nav_rail_width());
        if st.library_tray_drawn() {
            batch.mark_controls();
            crate::library_draw::draw_tray(gl, r, batch, st);
        }
    } else if st.use_nav_rail() {
        draw_nav_rail(gl, r, batch, st, active);
        if st.library_tray_drawn() {
            batch.mark_controls();
            crate::library_draw::draw_tray(gl, r, batch, st);
        }
    } else if !st.bottom_bar_hidden_by_keyboard()
        && !(st.classic_flat() && st.pop_view().is_some_and(|v| v.panel.is_some() && v.rect.x <= 16.0 * st.density && v.rect.y + v.rect.h >= st.nav_bar_rect().y))
    {
        draw_bottom_tabs(gl, r, batch, st, active);
    }
}

/// The desktop's sidebar: each tab with its icon and name.
pub(super) fn draw_sidebar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab, w: f32) {
    let pal = palette(st);
    let d = st.density;
    let modern = pal.round;
    let square = pal.square;
    let panel = st.sidebar_rect();
    let glass_panel = Rect::new(
        panel.x + 8.0 * d,
        panel.y + 10.0 * d,
        (panel.w - 16.0 * d).max(1.0),
        (panel.h - 20.0 * d).max(1.0),
    );
    if square {
        let edge = panel.w.ceil();
        batch.rect(Rect::new(0.0, 0.0, edge, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(edge - d.round().max(1.0), 0.0, d.round().max(1.0), st.height), Rgba::hex(pal.div), 0.0);
    } else if modern {
        batch.rect(Rect::new(0.0, 0.0, panel.w.ceil(), st.height), Rgba::hex(bg(st)), 0.0);
        draw_flat_glass_panel(batch, st, pal, d, glass_panel, 22.0 * d, 0.08, Some((0.08, 0.06)));
    } else {
        batch.rect(Rect::new(0.0, 0.0, w, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(w - d, 0.0, d, st.height), Rgba::hex(pal.div), 0.0);
    }
    let (start, item_h) = st.sidebar_layout();
    if modern && !square {
        let place = st.tab_mark_place();
        let r0 = st.side_row(0);
        let stretch = st.tab_mark_stretch_dp(item_h / d) * d;
        let mark = Rect::new(r0.x, r0.y + place * item_h - stretch * 0.5, r0.w, r0.h + stretch);
        let lens = if glass_on(st) && manga_core::motion::lens_on() {
            prepare_nav_lens(batch, st, pal, d, glass_panel, mark, glass::chosen_capsule(pal), mark.h * 0.5, 1.0)
        } else {
            let lift = manga_core::motion::lift_nav_free((glass_panel.x, glass_panel.y, glass_panel.w, glass_panel.h), st.tab_mark_lifting());
            let (gx, gy) = (0.04 * lift, 0.08 * lift);
            let r = Rect::new(mark.x - mark.w * gx * 0.5, mark.y - mark.h * gy * 0.5, mark.w * (1.0 + gx), mark.h * (1.0 + gy));
            let rad = r.h * 0.5;
            batch.rect(r, glass::chosen_capsule(pal), rad);
            if lift > glass::MARK_LIFT_MIN {
                let rim = if glass::is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.24 * lift) } else { Rgba::hex(0x000000).with_alpha(0.12 * lift) };
                batch.outline(r, rim, rad, d);
            }
            None
        };
        let unread_updates = st.updates.iter().filter(|u| !u.read).count();
        for (i, t) in MainTab::ALL.iter().enumerate() {
            let row = st.side_row(i);
            let (near, col) = lerp_tab_ink(pal, place, i, *t == active);
            draw_tab_icon_filled_cached(gl, r, batch, *t, row.x + 23.0 * d, row.y + row.h * 0.5, d, 21.0, col);
            let badge_room = if *t == MainTab::Updates && unread_updates > 0 { 38.0 * d } else { 0.0 };
            let role = if near > 0.5 { Role::SideItemOn } else { Role::SideItem };
            let em = pal.px(role, d);
            r.text(
                gl,
                batch,
                st.tr(t.label()),
                row.x + 46.0 * d,
                label_baseline(row.y, row.h, em),
                em,
                (row.w - 58.0 * d - badge_room).max(8.0),
                col,
                pal.weight(role),
            );
            if *t == MainTab::Updates && unread_updates > 0 {
                let mut buf = [0; 4];
                let text = manga_core::ui::badge_str(unread_updates.min(i32::MAX as usize) as i32, &mut buf);
                let bem = pal.px(Role::Badge, d);
                let bw_weight = pal.weight(Role::Badge);
                let tw = r.measure(text, bem, 40.0 * d, bw_weight);
                let bh = 18.0 * d;
                let bw = (tw + 10.0 * d).max(bh);
                let badge = Rect::new(row.x + row.w - bw - 10.0 * d, row.y + (row.h - bh) * 0.5, bw, bh);
                batch.rect(badge, Rgba::hex(pal.accent), bh * 0.5);
                r.text(gl, batch, text, badge.x + (bw - tw) * 0.5, label_baseline(badge.y, bh, bem), bem, bw, Rgba::hex(pal.on_main), bw_weight);
            }
        }
        finish_nav_lens(batch, pal, d, lens);
    } else {
        let place = st.tab_mark_place();
        if modern {
            let r0 = st.side_row(0);
            let mark = Rect::new(r0.x, r0.y + place * item_h, r0.w, r0.h);
            batch.rect(mark, Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
        } else {
            batch.rect(Rect::new(0.0, start + place * item_h, w - d, item_h), Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
        }
        for (i, t) in MainTab::ALL.iter().enumerate() {
            let y0 = start + i as f32 * item_h;
            let near = (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0);
            let on = near > 0.5;
            let col = if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.nav_idle) };
            let role = if on { Role::SideItemOn } else { Role::SideItem };
            if modern {
                let row = st.side_row(i);
                draw_tab_icon(batch, *t, row.x + 23.0 * d, row.y + (row.h - 16.0 * d) * 0.5, d, col, false);
                let em = pal.px(role, d);
                r.text(gl, batch, st.tr(t.label()), row.x + 46.0 * d, label_baseline(row.y, row.h, em), em, row.w - 58.0 * d, col, pal.weight(role));
            } else {
                draw_tab_icon(batch, *t, 30.0 * d, y0 + (item_h - 16.0 * d) * 0.5, d, col, false);
                r.text(gl, batch, st.tr(t.label()), 30.0 * d + 24.0 * d, y0 + item_h * 0.5 + 5.0 * d, pal.px(role, d), w - 70.0 * d, col, pal.weight(role));
            }
        }
    }
    let extensions = st
        .sources
        .iter()
        .filter(|s| s.id != manga_core::model::LOCAL_SOURCE_ID && !manga_core::addons::is_torrentio_source(s.id))
        .map(|s| s.pkg_name.as_str())
        .filter(|p| !p.is_empty())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let foot = if modern && !square { glass_panel.y + glass_panel.h - 46.0 * d } else { panel.y + panel.h - 56.0 * d };
    if modern && !square {
        let div_col = if glass::is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.10) } else { Rgba::hex(0x000000).with_alpha(0.07) };
        batch.rect(Rect::new(glass_panel.x + 14.0 * d, foot, glass_panel.w - 28.0 * d, d.round().max(1.0)), div_col, 0.0);
    } else if !modern {
        batch.rect(Rect::new(0.0, foot, w - d, d), Rgba::hex(pal.div), 0.0);
    }
    let note = match extensions {
        0 => st.tr("No extensions installed").to_string(),
        1 => st.tr("1 extension installed").to_string(),
        n => st.tr("{n} extensions installed").replace("{n}", &n.to_string()),
    };
    r.text(gl, batch, &note, panel.x + if modern { 24.0 } else { 20.0 } * d, foot + if modern && !square { 28.0 } else { 32.0 } * d, pal.px(Role::Meta, d), (panel.w - 48.0 * d).max(20.0), Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Meta));
}

/// Modern's rail on an unfolded phone or iPhone Duo cover screen: Apple's upright tab bar.
pub(super) fn draw_glass_rail(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    let strip = st.rail_strip_rect();
    let panel = st.rail_panel_rect();
    batch.rect(Rect::new(strip.x.floor(), 0.0, strip.w.ceil(), st.height), Rgba::hex(bg(st)), 0.0);
    draw_flat_glass_panel(batch, st, pal, d, panel, panel.w * 0.5, 0.06, None);

    let place = st.tab_mark_place();
    let item_h = st.rail_tab_rect(0).h;
    let mut mark = st.rail_mark_rect(place);
    let stretch = st.tab_mark_stretch_dp(item_h / d) * d;
    mark.y -= stretch * 0.5;
    mark.h += stretch;
    let lens = if glass_on(st) && manga_core::motion::lens_on() {
        let rest_col = Rgba::hex(0x000000).with_alpha(glass::rail_mark_shade(pal));
        prepare_nav_lens(batch, st, pal, d, panel, mark, rest_col, mark.w.min(mark.h) * 0.5, 1.0)
    } else if pal.round && !pal.square {
        let lift = manga_core::motion::lift_nav_free((panel.x, panel.y, panel.w, panel.h), st.tab_mark_lifting());
        let (gx, gy) = (0.10 * lift, 0.10 * lift);
        let r = Rect::new(mark.x - mark.w * gx * 0.5, mark.y - mark.h * gy * 0.5, mark.w * (1.0 + gx), mark.h * (1.0 + gy));
        let rad = r.w.min(r.h) * 0.5;
        let rest_col = Rgba::hex(0x000000).with_alpha(glass::rail_mark_shade(pal));
        batch.rect(r, rest_col, rad);
        if lift > glass::MARK_LIFT_MIN {
            let rim = if glass::is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.26 * lift) } else { Rgba::hex(0x000000).with_alpha(0.14 * lift) };
            batch.outline(r, rim, rad, d);
        }
        None
    } else {
        glass::draw_rail_mark(batch, pal, d, mark, panel, st.tab_mark_travelling());
        None
    };
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let tab = st.rail_tab_rect(i);
        let (_, col) = lerp_tab_ink(pal, place, i, *t == active);
        let (tx, ty) = rect_center(tab);
        draw_tab_icon_filled_cached(gl, r, batch, *t, tx, ty, d, RAIL_ICON_DP, col);
    }
    finish_nav_lens(batch, pal, d, lens);
}

fn draw_nav_rail(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    if st.rail_glass() {
        return draw_glass_rail(gl, r, batch, st, active);
    }
    let pal = palette(st);
    let d = st.density;
    let rail_w = st.nav_rail_width();
    batch.rect(Rect::new(0.0, 0.0, rail_w, st.height), Rgba::hex(pal.bar), 0.0);
    batch.rect(Rect::new(rail_w - d, 0.0, d, st.height), Rgba::hex(pal.div), 0.0);

    let (start_y, item_h) = st.nav_rail_layout();
    let cx = rail_w * 0.5;
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let y0 = start_y + i as f32 * item_h;
        let is_act = *t == active;
        if is_act {
            batch.rect(Rect::new(0.0, y0 + 10.0 * d, 3.0 * d, item_h - 20.0 * d), Rgba::hex(pal.accent), 0.0);
            batch.rect(Rect::new(cx - 26.0 * d, y0 + 11.0 * d, 52.0 * d, 28.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), 14.0 * d);
        }
        let col = if is_act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
        draw_tab_icon(batch, *t, cx, y0 + 16.0 * d, d, col, pal.round);
        let lbl = st.tr(t.label());
        draw_centered_text(gl, r, batch, lbl, 0.0, rail_w, y0 + 55.0 * d, pal.px(Role::NavLabel, d), rail_w - 8.0 * d, col, pal.weight(Role::NavLabel));
    }
}

fn draw_bottom_tabs(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    if st.floating_bar() {
        draw_floating_bar(gl, r, batch, st, active);
        return;
    }
    if st.library_flow() && st.selecting_titles() {
        crate::library_draw::draw_tray(gl, r, batch, st);
        return;
    }
    let top = st.bottom_bar_top();
    let h = st.height - top;
    batch.rect(Rect::new(0.0, top, st.width, h), Rgba::hex(pal.bar), 0.0);
    batch.rect(Rect::new(0.0, top, st.width, 1.0 * d), Rgba::hex(pal.div), 0.0);

    let tab_w = st.width / MainTab::ALL.len() as f32;
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let x0 = i as f32 * tab_w;
        let cx = x0 + tab_w * 0.5;
        let is_act = *t == active;
        if is_act {
            batch.rect(Rect::new(x0, top, tab_w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
        }
        let col = if is_act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
        draw_tab_icon(batch, *t, cx, top + 12.0 * d, d, col, pal.round);
        let lbl = st.tr(t.label());
        draw_centered_text(gl, r, batch, lbl, x0, tab_w, top + 47.0 * d, pal.px(Role::NavLabel, d), tab_w - 4.0 * d, col, pal.weight(Role::NavLabel));
    }
}

/// Modern, phone: a glass bar floating over the page (radius 32, a hairline edge, a soft
/// shadow). Five equal columns; each item fills its column, 52 high, and the chosen one is tinted.
fn draw_floating_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    if st.library_flow() && st.selecting_titles() {
        crate::library_draw::draw_tray(gl, r, batch, st);
        return;
    }
    if st.title_tray_on() {
        crate::title_draw::draw_title_tray(gl, r, batch, st);
        return;
    }
    let mn = st.bar_morph();
    if st.bar_is_mini() && mn >= 1.0 - 1e-4 {
        crate::library_draw::draw_mini_bar(gl, r, batch, st, active);
        return;
    }
    let bar = st.nav_bar_drawn_rect();
    if st.classic_flat() {
        batch.glow(Rect::new(bar.x, bar.y + 8.0 * d, bar.w, bar.h), Rgba::hex(0x000000).with_alpha(0.45), bar.h * 0.5, 22.0 * d);
    }
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    let parts = manga_core::motion::bar_parts(mn);
    let sel = st.tab_mark_place();
    let it0 = st.tab_item_rect(bar, 0);
    let mut lens: Option<NavLensState> = None;
    if parts.others > 0.0 || mn < 0.999 {
        let stretch = st.tab_mark_stretch_dp(it0.w / d) * d;
        let (mx, mw) = (it0.x + sel * it0.w - stretch * 0.5, it0.w + stretch);
        let pad = gp::BAR_PAD_DP * d;
        let m = mn.clamp(0.0, 1.0);
        let lerp = manga_core::motion::lerp;
        let mark = Rect::new(lerp(mx, bar.x + pad, m), lerp(it0.y, bar.y + pad, m), lerp(mw, bar.w - 2.0 * pad, m), lerp(it0.h, bar.h - 2.0 * pad, m));
        let a = 1.0 - manga_core::motion::sstep(0.5, 1.0, mn);
        if a > 0.003 {
            if pal.round && !pal.square && manga_core::motion::lens_on() {
                lens = prepare_nav_lens(batch, st, pal, d, bar, mark, glass::chosen_capsule(pal), mark.h * 0.5, a);
            } else if pal.round && !pal.square {
                // Modern with Frosted glass off: smooth gliding/stretching capsule with subtle swell & rim on drag/move.
                let lift = manga_core::motion::lift_nav_free((bar.x, bar.y, bar.w, bar.h), st.tab_mark_lifting());
                let (gx, gy) = (0.10 * lift, 0.10 * lift);
                let r = Rect::new(mark.x - mark.w * gx * 0.5, mark.y - mark.h * gy * 0.5, mark.w * (1.0 + gx), mark.h * (1.0 + gy));
                let rad = r.h * 0.5;
                batch.rect(r, glass::chosen_capsule(pal).with_alpha(a), rad);
                if lift > glass::MARK_LIFT_MIN {
                    let rim = if glass::is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.28 * lift * a) } else { Rgba::hex(0x000000).with_alpha(0.14 * lift * a) };
                    batch.outline(r, rim, rad, d);
                }
            } else {
                // Classic: gliding square highlight with a 2 dp accent top bar.
                glass::draw_tab_mark(batch, pal, d, mark, bar, a, st.tab_mark_travelling());
                batch.rect(Rect::new(mark.x, mark.y, mark.w, 2.0 * d), Rgba::hex(pal.accent).with_alpha(a), 0.0);
            }
        }
    }
    let em = pal.px(Role::NavLabel, d);
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let item = st.tab_item_rect(bar, i);
        let is_active = *t == active;
        let (_, col) = lerp_tab_ink(pal, sel, i, false);
        let alpha = if is_active { 1.0 } else { parts.others };
        let (icy, wtop) = if st.icon_only_tabs() { (item.y + item.h * 0.5, 0.0) } else { gp::bar_item_content(item, d) };
        let (fx, fy) = (item.x + item.w * 0.5, icy - 8.0 * d);
        let (tx, ty) = (bar.x + bar.w * 0.5, bar.y + bar.h * 0.5 - 8.0 * d);
        let m = mn.clamp(0.0, 1.0);
        let (cx, cy) = if is_active { (manga_core::motion::lerp(fx, tx, m), manga_core::motion::lerp(fy, ty, m)) } else { (fx, fy) };
        if alpha > 0.003 {
            draw_tab_icon_filled_cached(gl, r, batch, *t, cx, cy + 8.0 * d, d, BAR_ICON_FILLED_DP, col.with_alpha(alpha));
            if st.icon_only_tabs() && *t == MainTab::Updates {
                draw_tab_badge(gl, r, batch, st, cx, cy + 8.0 * d, alpha);
            }
        }
        if let Some(label) = st.drawn_tab_label(*t).filter(|_| parts.labels > 0.003) {
            let room = (item.w - 4.0 * d).max(8.0);
            draw_centered_text(gl, r, batch, label, item.x, item.w, label_baseline(wtop, gp::BAR_WORD_H_DP * d, em), em, room, col.with_alpha(parts.labels), pal.weight(Role::NavLabel));
        }
    }
    finish_nav_lens(batch, pal, d, lens);
}

pub(crate) fn draw_tab_badge(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, cx: f32, cy: f32, alpha: f32) {
    let count = st.updates.iter().filter(|u| !u.read).count();
    if count == 0 {
        return;
    }
    let pal = palette(st);
    let d = st.density;
    let mut buf = [0; 4];
    let text = manga_core::ui::badge_str(count.min(i32::MAX as usize) as i32, &mut buf);
    let em = pal.px(Role::Badge, d);
    let weight = pal.weight(Role::Badge);
    let tw = r.measure(text, em, 40.0 * d, weight);
    let h = 18.0 * d;
    let badge = Rect::new(cx + 4.0 * d, cy - 20.0 * d, (tw + 8.0 * d).max(h), h);
    batch.rect(badge, Rgba::hex(pal.accent).with_alpha(alpha), h * 0.5);
    r.text(gl, batch, text, badge.x + (badge.w - tw) * 0.5, label_baseline(badge.y, h, em), em, badge.w, Rgba::hex(pal.on_main).with_alpha(alpha), weight);
}
