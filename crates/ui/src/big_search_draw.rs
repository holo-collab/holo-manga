//! Big-screen mode: Search. A heading line, the text box, and under it the results as the home's
//! cover tiles in sections (or one block: nothing asked, searching, nothing found). The host
//! draws the typing inside the box (its ordinary text field is laid over it); only the tests
//! draw a stand-in for it so the pictures show a box with words in it.

use manga_core::ui::big_parts::*;
use manga_core::ui::big_search::{big_search_field_rects, SearchView, SEARCH_EDIT, SEARCH_EMPTY};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::big_grid_draw::cut_to;
use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    st.big_search_arrive();
    let (w, h) = (st.window_w(), st.height);
    let s = st.bs_scale();
    let hl = hairline(s);
    let room = st.big_scroll_room().area;
    let area = st.big_search_state_area();
    let typing = st.big.keyboard.is_some();
    let site = st.big.search.site.clone();
    // The results, or the one block that says why there are none. While the keyboard is up
    // there is room for one line only, so the page shows the invitation.
    let view = if typing { SearchView::Idle } else { st.big_search_view() };
    match view {
        SearchView::Idle => {
            let line = match &site {
                Some(src) => format!("Search {}", src.name),
                None => SEARCH_EMPTY.0.to_string(),
            };
            let sub = if typing { "Choose Done when you have typed it" } else { SEARCH_EMPTY.1 };
            parts::state_block(gl, r, batch, st, area, &line, sub, None);
        }
        SearchView::Searching(n) => {
            let line = format!("Searching {n} {}...", if n == 1 { "site" } else { "sites" });
            parts::state_block(gl, r, batch, st, area, &line, "The library answers first, the sites as they reply", None);
        }
        SearchView::Nothing(q) => {
            let line = format!("Nothing found for \u{201c}{q}\u{201d}");
            let hit = st.big_focus_target().is_some_and(|t| t.rect == state_geom(area, h, true).button);
            parts::state_block(gl, r, batch, st, area, &line, "Check the spelling, or try fewer words", Some((SEARCH_EDIT, hit)));
        }
        SearchView::Results => {
            let lay = st.big_search_layout(st.big.scroll);
            let focus = st.big_focus_target().map(|t| t.id);
            let from = batch.len();
            for (rect, text) in &lay.labels {
                if rect.y + rect.h > room.y && rect.y < room.y + room.h {
                    parts::section_label(gl, r, batch, st, *rect, text);
                }
            }
            for (rect, i) in &lay.tiles {
                // Only the tiles that reach the room under the box (the bars draw over the edges).
                if rect.y + rect.h <= room.y || rect.y >= room.y + room.h {
                    continue;
                }
                let item = lay.items[*i].clone();
                let focused = focus == Some(1000 + *i as u64);
                parts::cover_tile(gl, r, batch, st, *rect, &item, focused, 0.0, false);
            }
            cut_to(batch, from, room.y, room.y + room.h);
        }
    }
    // The heading, over a black band so covers scrolled up under it do not show through.
    let band = Rect::new(0.0, 0.0, w, room.y);
    batch.rect(band, Rgba::hex(BG), 0.0);
    let margin = hints_geom(w, h).left;
    let top = top_bar_geom(w, h).bar;
    let px = BsText::ListHead.px(s);
    let base = parts::centred(top.h / 2.0, px);
    parts::text(gl, r, batch, st, BsText::ListHead, "Search", margin, base, w / 2.0 - margin, TEXT);
    let scope = match &site {
        Some(src) => src.name.clone(),
        None => {
            let n = st.global_search_sources().len();
            format!("Library and {n} {}", if n == 1 { "site" } else { "sites" })
        }
    };
    let sp = BsText::RowSub.px(s);
    let sw = r.measure(&scope, sp, w / 2.0, manga_platform::fonts::Weight::Regular).min(w / 2.0 - margin);
    parts::text(gl, r, batch, st, BsText::RowSub, &scope, w - margin - sw, parts::centred(top.h / 2.0, sp), w / 2.0 - margin, GREY);
    batch.rect(Rect::new(0.0, top.h - hl, w, hl), Rgba::hex(LINE), 0.0);
    // The box.
    let (field, line) = big_search_field_rects(w, h);
    batch.rect(field, Rgba::hex(BG), 0.0);
    batch.outline(field, Rgba::hex(if typing { ACCENT } else { BUTTON_LINE }), 0.0, 2.0 * s);
    #[cfg(test)]
    stand_in_text(gl, r, batch, st, line);
    let _ = line;
}

/// Tests only: the words the host's text field would draw in the box.
#[cfg(test)]
fn stand_in_text(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, line: Rect) {
    let px = BsText::Field.px(st.bs_scale());
    let base = parts::centred(line.y + line.h / 2.0, px);
    if st.global_query.is_empty() {
        parts::text(gl, r, batch, st, BsText::Field, "Search all sources...", line.x, base, line.w, GREY);
    } else {
        parts::text(gl, r, batch, st, BsText::Field, &st.global_query, line.x, base, line.w, TEXT);
    }
}
