//! Big-screen mode: the shared frame. `draw_big` draws a whole big page (black ground, the
//! page, the top bar, the open layer, the highlight's frame, the message, the hints strip);
//! `draw_over` adds what belongs over the pages kept from the normal interface and over the
//! reader and player. Each page's own drawing is in its `big_*_draw.rs` file.

use manga_core::ui::big_parts::*;
use manga_core::ui::{AppState, BigLayer, BigPage};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

/// True when big-screen mode draws the whole frame: every big page except the kept pages and
/// the reader and player, which are drawn by the normal interface.
pub(crate) fn owns_frame(st: &AppState) -> bool {
    matches!(st.big_page(), Some(p) if !matches!(p, BigPage::Kept | BigPage::Reader | BigPage::Player))
}

/// The open layer's drawing. The panel layers dim the page behind them (plain black at 60%,
/// under the hints strip); the keyboard does not.
fn draw_layer(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(layer) = st.big_layer() else { return };
    if !matches!(layer, BigLayer::Keyboard) {
        let hs = hints_geom(st.window_w(), st.height);
        parts::dim(batch, st, Rect::new(0.0, 0.0, st.window_w(), hs.strip.y));
    }
    match layer {
        BigLayer::Menu | BigLayer::Options => crate::big_menu_draw::draw(gl, r, batch, st),
        BigLayer::Keyboard => crate::big_keyboard_draw::draw(gl, r, batch, st),
        BigLayer::LanQr => crate::big_parts_draw::draw_lan_qr_layer(gl, r, batch, st),
        BigLayer::Versions => crate::big_title_draw::draw_versions(gl, r, batch, st),
    }
}

/// The highlight's frame, when something is highlighted.
fn draw_focus(batch: &mut Batch, st: &mut AppState) {
    // The window's own dialog or panel is open and lights its own target.
    if st.big.host_owns {
        return;
    }
    let _ = st.big_focus_target();
    if let Some(rect) = st.big_focus_rect() {
        let inside = st.big_frame_inside();
        parts::focus_frame_for(batch, st, rect, inside);
    }
}

/// The big page as it was, with its top bar, under the flat dark layer the window's own dialogs
/// use (plain black from the top bar's lower line to the hints strip, so no cover or highlight
/// of the page shows round the panel). The caller draws the panel, then `draw_over`.
pub(crate) fn draw_page_behind_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(page) = st.big_page() else { return };
    batch.rect(Rect::new(0.0, 0.0, st.window_w(), st.height), Rgba::hex(BG), 0.0);
    parts::forget_lit_filled();
    match page {
        BigPage::Grid => crate::big_grid_draw::draw(gl, r, batch, st),
        BigPage::Updates => crate::big_updates_draw::draw(gl, r, batch, st),
        BigPage::Browse | BigPage::Site => crate::big_browse_draw::draw(gl, r, batch, st),
        BigPage::Search => crate::big_search_draw::draw(gl, r, batch, st),
        BigPage::Title => crate::big_title_draw::draw(gl, r, batch, st),
        BigPage::Kept | BigPage::Reader | BigPage::Player => {}
    }
    if page != BigPage::Search {
        parts::top_bar(gl, r, batch, st);
    }
    let (w, h) = (st.window_w(), st.height);
    let bar = top_bar_geom(w, h).bar;
    let strip = hints_geom(w, h).strip;
    batch.rect(Rect::new(0.0, bar.y + bar.h, w, strip.y - (bar.y + bar.h)), Rgba::hex(BG), 0.0);
}

pub(crate) fn draw_big(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, screen: (i32, i32)) {
    let Some(page) = st.big_page() else { return };
    batch.rect(Rect::new(0.0, 0.0, st.window_w(), st.height), Rgba::hex(BG), 0.0);
    parts::forget_lit_filled();
    match page {
        BigPage::Grid => crate::big_grid_draw::draw(gl, r, batch, st),
        BigPage::Updates => crate::big_updates_draw::draw(gl, r, batch, st),
        BigPage::Browse | BigPage::Site => crate::big_browse_draw::draw(gl, r, batch, st),
        BigPage::Search => crate::big_search_draw::draw(gl, r, batch, st),
        BigPage::Title => crate::big_title_draw::draw(gl, r, batch, st),
        BigPage::Kept | BigPage::Reader | BigPage::Player => {}
    }
    if page != BigPage::Search {
        parts::top_bar(gl, r, batch, st);
    }
    draw_layer(gl, r, batch, st);
    draw_focus(batch, st);
    if let Some(msg) = st.active_toast().map(str::to_owned) {
        parts::message(gl, r, batch, st, &msg);
    }
    parts::hints(gl, r, batch, st);
    r.draw(gl, batch, screen);
}

/// Over a kept page: the open layer, the highlight's frame and the hints strip. Over the
/// reader and player: the open layer and the frame when there is one (no hints strip).
pub(crate) fn draw_over(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Some(page) = st.big_page() else { return };
    let panel = st.big_kept_panel_over_page();
    if !panel && !matches!(page, BigPage::Kept | BigPage::Reader | BigPage::Player) {
        return;
    }
    draw_layer(gl, r, batch, st);
    draw_focus(batch, st);
    if page == BigPage::Kept || panel {
        parts::hints(gl, r, batch, st);
    }
}

/// The highlight's frame the window draws round a target of its own dialogs and panels: drawn
/// inside `rect`, so it sits fully on the target and never reaches a neighbour.
pub fn focus_frame(batch: &mut Batch, st: &AppState, rect: Rect) {
    parts::focus_frame_inside(batch, st, rect);
}

/// The hints strip with the given buttons, for the window's own dialogs and panels.
pub fn hints_for(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, list: &[(manga_core::ui::PadButton, &'static str)]) {
    parts::hints_list(gl, r, batch, st, list);
}
