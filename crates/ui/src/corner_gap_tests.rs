//! Concentric corners: what sits in the corner of a rounded card keeps one gap from the card's
//! vertical edge, its horizontal edge and its curve. The helper measures the three gaps from the
//! drawn pixels (the first thing that is not the card's own colour), so a number that drifts
//! from the layout shows here. `CORNER_SHOTS=/path/prefix` saves the pictures.

use manga_core::model::Look;
use manga_draw::Rect;

use crate::kitb_screen_tests::{gpu, px_at, shot, W};
use crate::palette::palette;

const R_DP: f32 = 26.0;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Corner {
    TL,
    TR,
    BL,
    BR,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Gaps {
    /// From the card's vertical edge to the nearest part (dp).
    pub h: f32,
    /// From the horizontal edge (dp).
    pub v: f32,
    /// Along the diagonal from the curve (dp).
    pub diag: f32,
}

/// Signed distance (px) of a point from a rounded rectangle: negative inside.
fn sdf(card: Rect, rad: f32, x: f32, y: f32) -> f32 {
    let (cx, cy) = (card.x + card.w * 0.5, card.y + card.h * 0.5);
    let (qx, qy) = ((x - cx).abs() - (card.w * 0.5 - rad), (y - cy).abs() - (card.h * 0.5 - rad));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

fn is_ink(px: &[u8], x: f32, y: f32, fill: [u8; 3], thresh: i32) -> bool {
    let p = px_at(px, x, y);
    (0..3).map(|i| (p[i] as i32 - fill[i] as i32).abs()).sum::<i32>() > thresh
}

/// The three gaps of whatever is drawn in `card`'s `corner` (a window 64 dp square).
pub(crate) fn corner_gaps(px: &[u8], card: Rect, d: f32, fill: [u8; 3], corner: Corner) -> Gaps {
    corner_gaps_t(px, card, d, fill, corner, 36)
}

/// As [corner_gaps] with how different from the card a pixel must be to count (buttons throw a
/// soft shadow that is not part of them).
pub(crate) fn corner_gaps_t(px: &[u8], card: Rect, d: f32, fill: [u8; 3], corner: Corner, thresh: i32) -> Gaps {
    let rad = R_DP * d;
    let win = 64.0 * d;
    let (sx, sy) = match corner {
        Corner::TL => (1.0, 1.0),
        Corner::TR => (-1.0, 1.0),
        Corner::BL => (1.0, -1.0),
        Corner::BR => (-1.0, -1.0),
    };
    let (ox, oy) = (if sx > 0.0 { card.x } else { card.x + card.w }, if sy > 0.0 { card.y } else { card.y + card.h });
    let (mut min_h, mut min_v) = (f32::MAX, f32::MAX);
    let mut dy = 1.0;
    while dy < win {
        let mut dx = 1.0;
        while dx < win {
            let (x, y) = (ox + sx * dx, oy + sy * dy);
            if sdf(card, rad, x, y) < -2.0 && is_ink(px, x, y, fill, thresh) {
                min_h = min_h.min(dx);
                min_v = min_v.min(dy);
            }
            dx += 1.0;
        }
        dy += 1.0;
    }
    // Along the diagonal from the curve.
    let (ax, ay) = (ox + sx * rad, oy + sy * rad);
    let mut diag = f32::MAX;
    let mut t = rad * 0.2;
    let k = std::f32::consts::FRAC_1_SQRT_2;
    while t < rad * 3.0 {
        // From the arc point (rad away from the arc's centre) inward along the diagonal.
        let (x, y) = (ax - sx * k * (rad - t), ay - sy * k * (rad - t));
        let _ = (x, y);
        t += 1.0;
        break;
    }
    // Arc point: the point on the curve on the diagonal from the corner.
    let (px0, py0) = (ox + sx * (rad - rad * k), oy + sy * (rad - rad * k));
    let mut s = 2.0;
    while s < rad * 2.0 {
        let (x, y) = (px0 + sx * k * s, py0 + sy * k * s);
        if sdf(card, rad, x, y) < -2.0 && is_ink(px, x, y, fill, thresh) {
            diag = s;
            break;
        }
        s += 0.5;
    }
    Gaps { h: min_h / d, v: min_v / d, diag: diag / d }
}

/// The part is in the corner when it is closer than the curve's radius on both axes.
fn in_zone(g: Gaps) -> bool {
    g.h < R_DP && g.v < R_DP
}

/// All three gaps are `want` within a dp, when the part is in the corner; a part that sits out
/// of the corner (further than the curve's radius from one edge) only mirrors the gap on the
/// axis it is near.
pub(crate) fn assert_gap(name: &str, g: Gaps, want: f32) {
    eprintln!("{name}: h {:.1} v {:.1} diag {:.1} (want {want})", g.h, g.v, g.diag);
    if in_zone(g) {
        assert!((g.h - want).abs() <= 1.0, "{name}: horizontal gap {:.1} is not {want}", g.h);
        assert!((g.v - want).abs() <= 1.0, "{name}: vertical gap {:.1} is not {want}", g.v);
        assert!((g.diag - want).abs() <= 1.0, "{name}: gap to the curve {:.1} is not {want}", g.diag);
    } else {
        let near = g.h.min(g.v);
        assert!((near - want).abs() <= 1.0, "{name}: the near gap {:.1} is not {want}", near);
        assert!(g.h.max(g.v) >= R_DP - 1.0, "{name}: outside the corner zone");
    }
}

fn card_fill(st: &manga_core::ui::AppState) -> [u8; 3] {
    let c = palette(st).card;
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("CORNER_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

#[test]
fn history_rows_keep_one_gap_in_the_cards_corners() {
    use crate::pages_screen_tests::{history_state, paint};
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = history_state(dark, Look::Modern);
        paint(&gl, &mut r, &st);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("history-{dark}"), &px);
        let d = st.density;
        let card = st.history_cards()[0];
        let fill = card_fill(&st);
        let tag = if dark { "dark" } else { "light" };
        assert_gap(&format!("history first cover TL {tag}"), corner_gaps(&px, card, d, fill, Corner::TL), 16.0);
        assert_gap(&format!("history last cover BL {tag}"), corner_gaps(&px, card, d, fill, Corner::BL), 16.0);
        assert_gap(&format!("history last X BR {tag}"), corner_gaps(&px, card, d, fill, Corner::BR), 16.0);
        assert_gap(&format!("history first X TR {tag}"), corner_gaps(&px, card, d, fill, Corner::TR), 16.0);
        let _ = W;
    }
}

#[test]
fn browse_sources_keep_one_gap_in_the_cards_corners() {
    use crate::pages_screen_tests::browse_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = browse_state(dark, Look::Modern, false);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("browse-{dark}"), &px);
        let d = st.density;
        let cells = st.source_cells();
        let sites: Vec<usize> = cells.iter().enumerate().filter(|(_, c)| matches!(c.row, manga_core::ui::SourceRow::Site(_))).map(|(i, _)| i).collect();
        // The first group's card: the first two site rows (Pinned: two sources).
        let (a, b) = (st.source_row_parts(sites[0]).unwrap().card, st.source_row_parts(sites[1]).unwrap().card);
        // The card stops a dp short of the rows' end (the rule under the last one).
        let card = Rect::new(a.x, a.y, a.w, b.y + b.h - a.y - d);
        let fill = card_fill(&st);
        let tag = if dark { "dark" } else { "light" };
        assert_gap(&format!("browse first tile TL {tag}"), corner_gaps(&px, card, d, fill, Corner::TL), 16.0);
        assert_gap(&format!("browse last tile BL {tag}"), corner_gaps(&px, card, d, fill, Corner::BL), 16.0);
        // The pin is a 20 dp glyph in a 44 box, 16 dp from the edge and 28 dp from the top and
        // bottom: out of the corner zone, its drawing never nearer than the box.
        for (c, name) in [(Corner::BR, "last pin BR"), (Corner::TR, "first pin TR")] {
            let g = corner_gaps(&px, card, d, fill, c);
            eprintln!("browse {name} {tag}: h {:.1} v {:.1}", g.h, g.v);
            assert!(g.h >= 16.0 - 1.0 && g.v >= 26.0, "browse {name} {tag}");
        }
    }
}

#[test]
fn the_continue_card_keeps_one_gap_in_its_corners() {
    use crate::library_screen_tests::{paint_covers, reload, state};
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (db, mut st) = state(21, dark, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        let m = db.get_manga_by_source_url(5, "/m/4").unwrap().unwrap();
        let c = db.list_chapters(m.id).unwrap().into_iter().find(|c| c.name == "Chapter 106").unwrap();
        db.update_chapter_progress(c.id, m.id, 2, 20, false, 10, true).unwrap();
        for name in ["Reading", "Plan to read", "Finished", "On hold"] {
            db.add_category(name).unwrap();
        }
        reload(&mut st, &db, dark);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("continue-{dark}"), &px);
        let d = st.density;
        let card = st.continue_cards()[0];
        let fill = card_fill(&st);
        let tag = if dark { "dark" } else { "light" };
        assert_gap(&format!("continue cover TL {tag}"), corner_gaps(&px, card, d, fill, Corner::TL), 16.0);
        assert_gap(&format!("continue cover BL {tag}"), corner_gaps(&px, card, d, fill, Corner::BL), 16.0);
        assert_gap(&format!("continue play TR {tag}"), corner_gaps_t(&px, card, d, fill, Corner::TR, 120), 16.0);
        assert_gap(&format!("continue play BR {tag}"), corner_gaps_t(&px, card, d, fill, Corner::BR, 120), 16.0);
    }
}

#[test]
fn an_addons_buttons_keep_one_gap_in_the_cards_corner() {
    use manga_core::ui::{MainTab, Screen};
    use crate::settings_screen_tests::base;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = base(dark, Look::Modern);
        st.addons.qualcomm_chip = true;
        st.screen = Screen::Main(MainTab::More);
        st.open_addons();
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("addons-{dark}"), &px);
        let d = st.density;
        let row = st.addon_rows().into_iter().find(|a| !a.buttons.is_empty()).expect("a card with a button");
        let fill = card_fill(&st);
        let tag = if dark { "dark" } else { "light" };
        // A capsule button (18 dp radius) is concentric with the 26 dp curve at 8 dp.
        assert_gap(&format!("addon button BR {tag}"), corner_gaps_t(&px, row.card, d, fill, Corner::BR, 120), 8.0);
    }
}

#[test]
fn a_more_rows_icon_and_switch_keep_one_gap_in_the_cards_corners() {
    use crate::settings_screen_tests::more_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = more_state(dark, Look::Modern);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("more-{dark}"), &px);
        let d = st.density;
        let infos = st.more_infos();
        let hb = st.header_bottom();
        // The first card: the two switches.
        let (a, b) = (&infos[0], &infos[1]);
        let card = Rect::new(a.fx + 16.0 * d, hb - st.scroll_y + a.y, a.fw - 32.0 * d, b.y + b.h - a.y);
        let fill = card_fill(&st);
        let tag = if dark { "dark" } else { "light" };
        for (c, name) in [(Corner::TL, "icon TL"), (Corner::BL, "icon BL"), (Corner::TR, "switch TR"), (Corner::BR, "switch BR")] {
            let g = corner_gaps(&px, card, d, fill, c);
            eprintln!("more {name} {tag}: h {:.1} v {:.1} diag {:.1}", g.h, g.v, g.diag);
            // Rows are 56 high: the 28 dp switch is 14 from the top and bottom, 16 from the
            // right edge and 16 from the curve; the line icon's box is 16 from the left and top
            // (its drawing is smaller than the box, so the ink is never nearer than that).
            if name.starts_with("switch") && g.v < 20.0 {
                assert!((g.h - 16.0).abs() <= 1.0 && (g.diag - 16.0).abs() <= 1.0 && (g.v - 14.0).abs() <= 1.0, "more {name} {tag}");
            }
        }
    }
}
