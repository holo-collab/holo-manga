//! Putting a cover that has just arrived into the graphics store.

use manga_core::ui::AppState;
use manga_platform::gpu::Gl;
use manga_platform::render::Renderer;

/// A cover came in from the host: put it in the store and tell the page.
///
/// A full store is first made bigger (`may_grow`: the computer's store; the phone keeps the size
/// it has) to hold what the page shows. When the cover still has no place it is marked as
/// "no room", so the page does not ask for it again until something changes.
pub fn deliver_cover(gl: &Gl, r: &mut Renderer, st: &mut AppState, key: &str, w: u32, h: u32, rgba: &[u8], may_grow: bool) {
    if w == 0 || h == 0 || w != h || rgba.len() != (w as usize * h as usize * 4) {
        st.on_cover_result(key, false);
        return;
    }
    let mut placed = r.icon(gl, key, rgba, w, h).is_some();
    if !placed && may_grow && r.fit_icons(gl) {
        st.cover_room_changed();
        placed = r.icon(gl, key, rgba, w, h).is_some();
    }
    if placed {
        st.on_cover_result(key, true);
    } else {
        st.on_cover_unplaced(key);
    }
}
