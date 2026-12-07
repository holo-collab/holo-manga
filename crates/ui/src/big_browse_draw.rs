//! Big-screen mode: the Browse tab (the installed sites as tiles under "MANGA SITES" and
//! "ANIME SITES") and a site's own page (its list as the grid of covers).

use manga_core::ui::big_browse::SitePhase;
use manga_core::ui::big_updates::BUTTON_ID;
use manga_core::ui::{AppState, BigPage};
use manga_draw::batch::Batch;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let _ = st.big_focus_target();
    if st.big_page() == Some(BigPage::Site) {
        draw_site(gl, r, batch, st);
    } else {
        draw_sites(gl, r, batch, st);
    }
}

fn draw_sites(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let focus = st.big.focus;
    let area = st.big_content_rect();
    let room = st.bs_state_area();
    let lay = st.bs_browse_layout();
    if lay.tiles.is_empty() {
        parts::state_block(gl, r, batch, st, room, "No sites installed yet", "Add-ons and extensions bring the sites you can read or watch from", Some(("Find extensions", focus == Some(BUTTON_ID))));
        return;
    }
    let (win_h, top) = (st.height, area.y);
    let seen = |y: f32, h: f32| y + h > top && y >= 0.0 && y + h <= win_h;
    for (name, rect) in &lay.labels {
        if seen(rect.y, rect.h) {
            parts::section_label(gl, r, batch, st, *rect, name);
        }
    }
    for t in &lay.tiles {
        if seen(t.rect.y, t.rect.h) {
            parts::site_tile(gl, r, batch, st, t.rect, &t.source.name, &t.source.lang, focus == Some(t.source.id as u64), 0.0, false);
        }
    }
}

fn draw_site(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let focus = st.big.focus;
    let area = st.bs_state_area();
    let content = st.big_content_rect();
    let name = st.active_source.as_ref().map_or(String::new(), |s| s.name.clone());
    let button = |label: &'static str| Some((label, focus == Some(BUTTON_ID)));
    match st.bs_site_phase() {
        SitePhase::Loading => parts::state_block(gl, r, batch, st, area, "Loading", &name, None),
        SitePhase::Failed => {
            let sub = st.browse_error_words().map_or(String::new(), |(head, _)| head);
            parts::state_block(gl, r, batch, st, area, "Couldn't load this site", &sub, button("Retry"));
        }
        SitePhase::Empty => parts::state_block(gl, r, batch, st, area, "Nothing here", &name, button("Search this site")),
        SitePhase::Tiles => {
            if let Some(words) = st.bs_site_query_words() {
                let rect = st.bs_site_query_rect();
                if rect.y + rect.h > content.y {
                    parts::section_label(gl, r, batch, st, rect, &words);
                }
            }
            for i in 0..st.browse_items.len() {
                let rect = st.bs_site_tile_rect(i);
                if rect.y + rect.h > content.y && rect.y >= 0.0 && rect.y + rect.h <= st.height {
                    let item = st.browse_items[i].clone();
                    parts::cover_tile(gl, r, batch, st, rect, &item, focus == Some(i as u64), 0.0, false);
                }
            }
        }
    }
}
