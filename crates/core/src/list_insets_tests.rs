//! The rows inside Modern's rounded cards keep the kit's room: 16 dp from the card's sides
//! (the first thing and the last thing alike), a picture row 90 high with 12 above and below
//! the cover, 16 between a cover and its words, and one style and place for the words above a
//! card. Classic is not touched.

use super::*;
use glass_parts as gp;

fn src(id: i64, name: &str, lang: &str, host: &str) -> SourceInfo {
    SourceInfo { id, name: name.into(), lang: lang.into(), base_url: format!("https://{host}"), ..Default::default() }
}

fn browse(look: Look, desktop: bool) -> AppState {
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.top_ins = 98.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    let mut latest = src(2, "Weeb Central", "en", "weebcentral.com");
    latest.supports_latest = true;
    let mut local = src(9, "Local source", "local", "");
    local.is_local = true;
    st.sources = vec![src(1, "MangaDex", "en", "mangadex.org"), latest, local];
    st.settings.pinned_sources = vec![1];
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Sources;
    if desktop {
        st.desktop = true;
        st.height = 800.0 * 2.0;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        st.set_window_width(1280.0 * 2.0);
    }
    st.cmds.clear();
    st
}

/// Whether a corner of `r` (inside the card `card` with round corners of `rad`) stays inside
/// the card's curve with `clear` to spare.
fn corner_inside(card: Rect, rad: f32, r: Rect, clear: f32) -> bool {
    let centres = [(card.x + rad, card.y + rad, r.x, r.y), (card.x + card.w - rad, card.y + rad, r.x + r.w, r.y), (card.x + rad, card.y + card.h - rad, r.x, r.y + r.h), (card.x + card.w - rad, card.y + card.h - rad, r.x + r.w, r.y + r.h)];
    centres.iter().all(|&(cx, cy, px, py)| {
        let (dx, dy) = ((px - cx).abs(), (py - cy).abs());
        // Only the corner square is curved.
        let in_zone = (px < card.x + rad || px > card.x + card.w - rad) && (py < card.y + rad || py > card.y + card.h - rad);
        !in_zone || (dx * dx + dy * dy).sqrt() + clear <= rad
    })
}

#[test]
fn a_source_rows_picture_is_as_far_from_the_cards_left_as_its_last_button_from_the_right() {
    for desktop in [false, true] {
        let st = browse(Look::Modern, desktop);
        let d = st.density;
        let mut seen = 0;
        for (i, cell) in st.source_cells().into_iter().enumerate() {
            let SourceRow::Site(ids) = &cell.row else { continue };
            let p = st.source_row_parts(i).expect("a site row has parts");
            let inset = gp::SIDE_DP * d;
            assert!((p.card.x - (cell.fx + inset)).abs() < 0.5, "desktop {desktop}: the card is 16 in from its frame");
            assert!((p.tile.x - p.card.x - 16.0 * d).abs() < 0.5, "desktop {desktop}: the picture is 16 dp in");
            // The last thing at the right: the pin's drawing (20 dp in a 44 box) or, with no
            // pin, the Latest button's edge, 16 dp from the right.
            let pinned_glyph = p.pin.map(|b| b.x + b.w * 0.5 + 10.0 * d);
            let last_right = pinned_glyph.or(p.latest.map(|b| b.x + b.w)).unwrap_or(p.card.x + p.card.w - 16.0 * d);
            assert!((p.card.x + p.card.w - last_right - 16.0 * d).abs() < 0.5, "desktop {desktop}: row {ids:?} ends 16 dp from the right edge");
            if let (Some(l), Some(pin)) = (p.latest, p.pin) {
                assert!(l.x + l.w <= pin.x + pin.w * 0.5 - 10.0 * d - 4.0 * d + 0.5, "the Latest pill clears the pin");
            }
            assert!(p.text_x >= p.tile.x + p.tile.w + 16.0 * d - 0.5, "16 dp between the picture and the words");
            seen += 1;
        }
        assert!(seen >= 3);
    }
}

#[test]
fn nothing_in_a_source_row_runs_into_the_cards_curve() {
    let st = browse(Look::Modern, false);
    let d = st.density;
    for (i, cell) in st.source_cells().into_iter().enumerate() {
        if !matches!(cell.row, SourceRow::Site(_)) {
            continue;
        }
        let p = st.source_row_parts(i).unwrap();
        let rad = 26.0 * d;
        assert!(corner_inside(p.card, rad, p.tile, 4.0 * d), "the picture keeps 4 dp from the curve");
        assert!((p.tile.y - p.card.y - 12.0 * d).abs() < 0.5, "12 dp above the picture");
    }
}

#[test]
fn a_source_row_is_as_tall_as_its_picture_and_12_dp_above_and_below() {
    let st = browse(Look::Modern, false);
    let d = st.density;
    let h = st.source_cells().into_iter().find(|c| matches!(c.row, SourceRow::Site(_))).unwrap().h;
    assert!((h - gp::TILE_ROW_DP * d).abs() < 0.5);
    assert_eq!(gp::TILE_ROW_DP, 44.0 + 2.0 * gp::THUMB_PAD_Y_DP);
}

#[test]
fn a_local_sources_heading_is_in_words_like_the_languages() {
    let st = browse(Look::Modern, false);
    let heads: Vec<String> = st.source_cells().into_iter().filter_map(|c| if let SourceRow::Header(t) = c.row { Some(t) } else { None }).collect();
    assert!(heads.contains(&"Local".to_string()), "{heads:?}");
    assert!(heads.iter().all(|h| h.chars().any(|c| c.is_lowercase())), "no heading is all capitals: {heads:?}");
}

#[test]
fn every_list_heading_sits_on_the_card_text_line_and_the_same_gap_above_its_card() {
    let st = browse(Look::Modern, false);
    let d = st.density;
    let cells = st.source_cells();
    let (head, first_row) = (cells.iter().find(|c| matches!(c.row, SourceRow::Header(_))).unwrap(), cells.iter().find(|c| matches!(c.row, SourceRow::Site(_))).unwrap());
    assert!((first_row.y - head.y - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d).abs() < 0.5, "the same label box and gap as History's");
    // Between two groups: the shared label top.
    let heads: Vec<&SrcCell> = cells.iter().filter(|c| matches!(c.row, SourceRow::Header(_))).collect();
    assert!(heads.len() >= 2);
    let prev_row_bottom = cells.iter().filter(|c| matches!(c.row, SourceRow::Site(_)) && c.y < heads[1].y).map(|c| c.y + c.h).fold(0.0, f32::max);
    assert!((heads[1].y - prev_row_bottom - gp::LABEL_TOP_DP * d).abs() < 0.5, "the same gap above a label as History's");
}

#[test]
fn history_and_updates_rows_have_room_round_the_cover() {
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    let d = st.density;
    let h = gp::THUMB_ROW_DP * d;
    assert_eq!(gp::THUMB_ROW_DP, 66.0 + 2.0 * gp::THUMB_PAD_Y_DP);
    let p = st.history_parts_at(0.0, h);
    assert!((p.thumb.y - p.row.y - 12.0 * d).abs() < 0.5, "12 dp above the cover");
    assert!((p.thumb.x - p.row.x - 16.0 * d).abs() < 0.5, "16 dp from the card's side");
    assert!((p.text_x - (p.thumb.x + p.thumb.w) - 16.0 * d).abs() < 0.5, "16 dp between the cover and the words");
    assert!(corner_inside(p.row, 26.0 * d, p.thumb, 4.0 * d));
    let u = st.updates_parts_at(0.0, h, false);
    assert!((u.thumb.y - u.row.y - 12.0 * d).abs() < 0.5);
    assert!((u.text_x - (u.thumb.x + u.thumb.w) - 16.0 * d).abs() < 0.5);
}

#[test]
fn the_shared_trailing_mark_is_as_far_in_as_the_leading_picture() {
    let d = 2.0;
    let row = Rect::new(32.0, 0.0, 700.0, gp::THUMB_ROW_DP * d);
    let g = gp::row_grid(row, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
    let (lead, end) = (g.lead.unwrap(), g.end.unwrap());
    // A 20 dp mark in the 44 box.
    let mark_right = end.x + end.w * 0.5 + 10.0 * d;
    assert!(((row.x + row.w - mark_right) - (lead.x - row.x)).abs() < 0.5);
}
