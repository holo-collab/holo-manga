//! Big-screen mode: the Updates tab. New chapters and episodes of both sides by day, one row
//! each, built from the shared list row and section label; an empty list shows the shared
//! empty block with its Check for updates button.

use manga_core::ui::big_parts::*;
use manga_core::ui::big_updates::BUTTON_ID;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let _ = st.big_focus_target();
    let focus = st.big.focus;
    let area = st.big_content_rect();
    let room = st.bs_state_area();
    if st.big.updates.rows.is_empty() {
        let (line, sub) = if st.lib_sync.is_some() {
            ("Checking for new chapters and episodes", "This can take a minute")
        } else {
            ("No new chapters or episodes", "Check for updates to look for new ones")
        };
        parts::state_block(gl, r, batch, st, room, line, sub, Some(("Check for updates", focus == Some(BUTTON_ID))));
        return;
    }
    let lay = st.bs_updates_layout();
    // What is under the top bar or the hints strip is left out (they cover it anyway); nothing
    // is drawn past the window.
    let (win_h, top) = (st.height, area.y);
    let seen = |y: f32, h: f32| y + h > top && y >= 0.0 && y + h <= win_h;
    for (day, rect) in &lay.labels {
        if seen(rect.y, rect.h) {
            let label = st.big.updates.groups[*day].0.clone();
            parts::section_label(gl, r, batch, st, *rect, &label);
        }
    }
    for (i, id, rect) in &lay.rows {
        if !seen(rect.y, rect.h) {
            continue;
        }
        let row = st.big.updates.rows[*i].clone();
        // The list row has no way to ask for the cover, so it is asked for here.
        st.request_cover_if_needed(row.source_id, &row.cover_key, &row.thumbnail_url);
        let content = RowContent {
            cover_key: Some(row.cover_key.clone()),
            title: row.title,
            sub: row.sub,
            new: row.new,
            kind: Some(if row.kind == 1 { "Anime" } else { "Manga" }),
            end: if row.kind == 1 { "Watch" } else { "Read" }.to_string(),
            progress: None,
            icon: RowIcon::None,
        };
        parts::list_row(gl, r, batch, st, *rect, &content, focus == Some(*id));
    }
}
