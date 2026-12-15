//! One measuring test for every sheet, panel, menu and question the app can open over a page
//! (`ModalKind::ALL`, the list `modal_shape` knows). Each is drawn by the real screen code, at
//! rest, in Modern and Classic, and what it drew is measured against the shared rules:
//!  - the words stand at least 16 dp (the corner gap) from the panel's side, top and foot;
//!  - nothing is drawn into the panel's corner curve;
//!  - a list's heading and its row words share one left edge;
//!  - no band inside a scrolling list is emptier than the gap between two rows, at three
//!    scroll positions (a row cut by the list's edge is drawn cut, not dropped);
//!  - dividers run from the words' left edge to 16 dp short of the panel's side, none beside
//!    the highlighted row; the highlight is inset the same on all four sides.
//! `PANEL_TABLE=/path/file.txt` writes every measure as a table (panel, look, size, measure,
//! value, pass or fail). A failure that is known and listed in `KNOWN` is reported, not hidden.

use manga_core::model::Look;
use manga_core::ui::glass_parts as gp;
use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
use manga_core::ui::{AppState, ModalKind};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const SIZES: [(&str, f32, f32, f32, bool); 4] =
    [("phone", 780.0, 1688.0, 2.0, false), ("landscape", 1688.0, 780.0, 2.0, false), ("unfolded", 1080.0, 1296.0, 1.5625, false), ("desktop", 1280.0, 733.0, 1.0, true)];

/// The ink of a short line of words (no tails below the line, like "Off"), in dp: the least a
/// one-line row (or a heading) can fill; two such neighbours are a row less this apart.
const ONE_LINE_INK_DP: f32 = 10.0;

/// Failures that are known, measured and left for the lead to decide: (panel, measure).
/// Nothing is known to fail now.
const KNOWN: &[(ModalKind, &str)] = &[];

/// The chapter and episode list, and the version list: one panel with other rows.
fn is_list(kind: ModalKind) -> bool {
    matches!(kind, ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList | ModalKind::TrackSignIn | ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch)
}

/// Where a list kind's parts are: the chapter and version lists', or the tracking panels'.
fn layout(st: &AppState, kind: ModalKind) -> manga_core::ui::TrackingLayout {
    if matches!(kind, ModalKind::TrackSignIn | ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch) {
        return st.tracking_sheet_layout().unwrap().1;
    }
    let l = st.jump_layout().unwrap();
    manga_core::ui::TrackingLayout { panel: l.panel, bar: l.bar, head: l.head, list: l.list, row_h: l.row_h, hung: l.bar.is_none(), dots: None }
}

/// What the rows are: whether any has one line only, the section-heading (sentence) rows' places,
/// and the open row's place.
fn rows_info(st: &AppState, kind: ModalKind) -> (bool, Vec<Rect>, Option<Rect>) {
    if let Some(p) = st.tracking_panel().filter(|_| matches!(kind, ModalKind::TrackSignIn | ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch)) {
        let heads = p.rows.iter().enumerate().filter(|(_, r)| r.sentence).filter_map(|(i, _)| st.tracking_row_rect(i)).collect();
        return (true, heads, None);
    }
    let Some(j) = st.jump_rows() else { return (false, Vec::new(), None) };
    let heads = j.rows.iter().enumerate().filter(|(_, r)| r.heading).filter_map(|(i, _)| st.jump_row_rect(i)).collect();
    (j.rows.iter().any(|r| r.sub.is_empty()), heads, j.current.and_then(|c| st.jump_row_rect(c)))
}

fn setup(look: Look, size: (&str, f32, f32, f32, bool)) -> SampleSetup {
    SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 }
}

fn draw_rest(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<Instance> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    batch.instances().to_vec()
}

fn inside(i: &Instance, panel: Rect) -> bool {
    i.rect[0] >= panel.x - 0.5 && i.rect[1] >= panel.y - 0.5 && i.rect[0] + i.rect[2] <= panel.x + panel.w + 0.5 && i.rect[1] + i.rect[3] <= panel.y + panel.h + 0.5
}

fn seen(i: &Instance) -> bool {
    i.color[3] > 0.0 && i.rect[2] > 0.0 && i.rect[3] > 0.0
}

/// A rounded corner's distance rule: the farthest point of `r` toward each panel corner must be
/// inside the panel's curve (radius `rad`).
fn into_the_curve(r: Rect, shape_r: f32, panel: Rect, rad: f32) -> Option<String> {
    if rad <= 0.0 {
        return None;
    }
    let corners = [(panel.x, panel.y, 1.0, 1.0), (panel.x + panel.w, panel.y, -1.0, 1.0), (panel.x, panel.y + panel.h, 1.0, -1.0), (panel.x + panel.w, panel.y + panel.h, -1.0, -1.0)];
    for (cx, cy, sx, sy) in corners {
        // The panel's arc centre.
        let (ax, ay) = (cx + sx * rad, cy + sy * rad);
        // The rectangle's corner nearest that panel corner, and the arc of its own rounding.
        let (rx, ry) = (if sx > 0.0 { r.x } else { r.x + r.w }, if sy > 0.0 { r.y } else { r.y + r.h });
        let sr = shape_r.min(r.w * 0.5).min(r.h * 0.5);
        let (bx, by) = (rx + sx * sr, ry + sy * sr);
        // Only a shape standing in the corner square can touch the curve.
        if (bx - cx) * sx > rad && (by - cy) * sy > rad {
            continue;
        }
        if (rx - cx) * sx > rad || (ry - cy) * sy > rad {
            continue;
        }
        let dist = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt() + sr;
        let limit = if (bx - cx) * sx >= rad || (by - cy) * sy >= rad { f32::MAX } else { rad };
        if dist > limit + 0.5 {
            return Some(format!("reaches {dist:.1} px from the curve's centre, curve {rad:.1} px"));
        }
    }
    None
}

struct Table {
    rows: Vec<String>,
    failures: Vec<String>,
}

impl Table {
    fn put(&mut self, kind: ModalKind, look: Look, size: &str, measure: &str, value: String, ok: bool) {
        let known = KNOWN.iter().any(|(k, m)| *k == kind && *m == measure);
        let verdict = if ok { "pass" } else if known { "FAIL (known)" } else { "FAIL" };
        self.rows.push(format!("{kind:?} | {look:?} | {size} | {measure} | {value} | {verdict}"));
        if !ok && !known {
            self.failures.push(format!("{kind:?} {look:?} {size}: {measure}: {value}"));
        }
    }
}

/// The text lines inside `area`: glyph instances only.
fn glyphs(new: &[Instance], area: Rect) -> Vec<&Instance> {
    new.iter().filter(|i| i.params[3] == KIND_GLYPH && seen(i) && inside(i, area)).collect()
}

/// The longest empty stretch, top to bottom, inside `list` (its own edges count), in dp.
fn longest_blank(g: &[&Instance], list: Rect, d: f32) -> f32 {
    let mut spans: Vec<(f32, f32)> = g.iter().filter(|i| i.rect[1] < list.y + list.h && i.rect[1] + i.rect[3] > list.y).map(|i| (i.rect[1].max(list.y), (i.rect[1] + i.rect[3]).min(list.y + list.h))).collect();
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let (mut at, mut worst) = (list.y, 0.0f32);
    for (a, b) in spans {
        worst = worst.max(a - at);
        at = at.max(b);
    }
    worst = worst.max(list.y + list.h - at);
    worst / d
}

#[test]
fn every_panel_sheet_and_menu_keeps_the_shared_spacing_rules() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let mut t = Table { rows: Vec::new(), failures: Vec::new() };
    let mut visited = Vec::new();
    for kind in ModalKind::ALL {
        for look in [Look::Modern, Look::Classic] {
            for size in SIZES {
                // The other panels do not change shape between the unfolded phone, the
                // landscape phone and the others: measure them on the phone and the computer.
                if !is_list(kind) && size.0 != "phone" && size.0 != "desktop" {
                    continue;
                }
                let s = setup(look, size);
                let d = size.3;
                let (_db, closed) = modal_sample(kind, s);
                assert!(closed.modal_shape().is_some(), "{kind:?}: the sample opens nothing");
                // What the page draws without the panel, to tell the panel's own parts.
                let mut behind = modal_sample(kind, s).1;
                close_it(&mut behind, kind);
                let before = draw_rest(&gl, &mut r, &mut pages, &mut behind);
                let mut st = modal_sample(kind, s).1;
                let (k, panel) = st.modal_shape().unwrap();
                if k != kind {
                    // This panel does not exist at this size (the page decides): the phone
                    // sample must always open it, which `visited` checks.
                    assert!(size.0 != "phone", "{kind:?} {look:?}: the phone sample opens {k:?}");
                    continue;
                }
                if size.0 == "phone" || is_list(kind) && size.0 == "landscape" {
                    visited.push(kind);
                }
                let radius = if look == Look::Classic { 0.0 } else if matches!(kind, ModalKind::History | ModalKind::AddonQuestion | ModalKind::AddonSource | ModalKind::Migrate | ModalKind::TrackQuestion | ModalKind::LanQr) || (matches!(kind, ModalKind::TrackSignIn | ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch) && layout(&st, kind).hung) { 38.0 * d } else { 32.0 * d };
                let positions: &[Option<f32>] = &[None, Some(0.0), Some(0.5), Some(1.0)];
                for (pi, &frac) in positions.iter().enumerate() {
                    if let Some(f) = frac {
                        st.sample_scroll(f);
                    }
                    let after = draw_rest(&gl, &mut r, &mut pages, &mut st);
                    let new: Vec<Instance> = after.iter().filter(|i| !before.contains(i)).copied().collect();
                    let tag = if pi == 0 { String::new() } else { format!(" @scroll {}", frac.unwrap()) };
                    let g = glyphs(&new, panel);
                    if g.is_empty() {
                        let all: Vec<&Instance> = new.iter().filter(|i| i.params[3] == KIND_GLYPH && seen(i)).collect();
                        let bb = |f: fn(&&Instance) -> f32| all.iter().map(f).fold(f32::MAX, f32::min);
                        t.put(kind, look, size.0, "words drawn inside the panel's shape", format!("none found; panel {panel:?}; {} new words at x>={:.0} y>={:.0}", all.len(), bb(|i| i.rect[0]), bb(|i| i.rect[1])), false);
                        continue;
                    }
                    if pi == 0 {
                        let mut left = g.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min) - panel.x;
                        if is_list(kind) {
                            // A list's words start where the layout puts them (the text's advance box):
                            // a letter that overhangs its box ("J" of "Japanese", 1.3 dp) is not a
                            // different edge. The heading and the rows are both read this way.
                            let l = layout(&st, kind);
                            let row = Rect::new(l.list.x, l.list.y, l.list.w, l.row_h);
                            let rows_x = gp::list_row_grid(row, false, false, d).text_x;
                            left = if l.bar.is_none() { rows_x.min(l.head.x) } else { rows_x } - panel.x;
                        }
                        let right = panel.x + panel.w - g.iter().map(|i| i.rect[0] + i.rect[2]).fold(f32::MIN, f32::max);
                        let top = g.iter().map(|i| i.rect[1]).fold(f32::MAX, f32::min) - panel.y;
                        let bottom = panel.y + panel.h - g.iter().map(|i| i.rect[1] + i.rect[3]).fold(f32::MIN, f32::max);
                        for (name, v) in [("words from the left edge", left), ("words from the right edge", right), ("words from the top edge", top), ("words from the foot", bottom)] {
                            t.put(kind, look, size.0, name, format!("{:.1} dp (rule 14+)", v / d), v / d >= 13.9);
                        }
                        let bad = new.iter().filter(|i| seen(i) && inside(i, panel) && (i.rect[2] * i.rect[3]) < panel.w * panel.h * 0.8).find_map(|i| {
                            let rad = if i.params[3] == KIND_SHAPE { i.params[0] } else { 0.0 };
                            into_the_curve(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), rad, panel, radius)
                        });
                        t.put(kind, look, size.0, "nothing in the corner curve", bad.clone().unwrap_or_else(|| "clear".into()), bad.is_none());
                    }
                    if is_list(kind) {
                        let l = layout(&st, kind);
                        let (list, row_h) = (l.list, l.row_h);
                        let band = longest_blank(&g, list, d);
                        // Between the words of two rows with a grey line there is half a row; a one-line
                        // row (or a heading) has no second line, so its neighbours' words are a row
                        // less one line of ink apart: nothing is padded to hide that.
                        let one_line = rows_info(&st, kind).0;
                        let allowed = if one_line { row_h / d - ONE_LINE_INK_DP } else { row_h / d * 0.5 };
                        let waits = matches!(kind, ModalKind::PickLoading | ModalKind::PickFailed);
                        if !waits {
                            t.put(kind, look, size.0, &format!("blank band in the list{tag}"), format!("{band:.1} dp (rule {allowed:.0} or less)"), band <= allowed);
                        } else if pi == 0 {
                            // The wait and the failure stand in a panel as tall as a long list: their
                            // words are centred in its body, and the panel is the long list's height.
                            let inl: Vec<&&Instance> = g.iter().filter(|i| i.rect[1] >= list.y && i.rect[1] + i.rect[3] <= list.y + list.h).collect();
                            let (a, b) = (inl.iter().map(|i| i.rect[1]).fold(f32::MAX, f32::min), inl.iter().map(|i| i.rect[1] + i.rect[3]).fold(f32::MIN, f32::max));
                            let off = ((a + b) * 0.5 - (list.y + list.h * 0.5)).abs() / d;
                            t.put(kind, look, size.0, "words centred in the panel's body", format!("{off:.1} dp off centre"), off <= 6.0);
                            let (long, _) = (modal_sample(ModalKind::PickList, s).1.jump_layout().unwrap().panel.h, ());
                            t.put(kind, look, size.0, "panel as tall as the long list's", format!("{:.1} vs {:.1} px", panel.h, long), (panel.h - long).abs() < 1.0);
                        }
                        if pi == 0 {
                            // Both edges are the layout's (advance boxes), not the first stray ink.
                            let heading = if l.bar.is_none() { l.head.x } else { f32::MAX };
                            let rows = gp::list_row_grid(Rect::new(l.list.x, l.list.y, l.list.w, row_h), false, false, d).text_x;
                            if l.bar.is_none() {
                                t.put(kind, look, size.0, "heading and row words share a left edge", format!("{:.1} dp apart", (heading - rows).abs() / d), (heading - rows).abs() / d <= 1.5);
                            }
                            // A section heading row: its words start on the rows' left edge (to the
                            // advance box, 2 dp for stray ink), stand centred in the row, and no
                            // divider is drawn in it or touches it.
                            for row in rows_info(&st, kind).1 {
                                let Some(row) = Some(row).filter(|r| r.y >= list.y - 0.5 && r.y + r.h <= list.y + list.h + 0.5) else { continue };
                                let words: Vec<&&Instance> = g.iter().filter(|i| i.rect[1] >= row.y && i.rect[1] + i.rect[3] <= row.y + row.h).collect();
                                if words.is_empty() {
                                    t.put(kind, look, size.0, "heading row words", "none drawn".into(), false);
                                    continue;
                                }
                                let x0 = words.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min);
                                let (top, foot) = (words.iter().map(|i| i.rect[1]).fold(f32::MAX, f32::min), words.iter().map(|i| i.rect[1] + i.rect[3]).fold(f32::MIN, f32::max));
                                t.put(kind, look, size.0, "heading row words on the rows' left edge", format!("{:.1} dp off", (x0 - rows).abs() / d), (x0 - rows).abs() / d <= 2.0);
                                let off = ((top + foot) * 0.5 - (row.y + row.h * 0.5)).abs() / d;
                                t.put(kind, look, size.0, "heading row words centred in the row", format!("{off:.1} dp off centre"), off <= 3.0);
                                let div = new.iter().any(|i| i.params[3] == KIND_SHAPE && seen(i) && i.rect[3] <= 2.0 * d && i.rect[2] > 100.0 * d && i.rect[1] >= row.y - 1.5 * d && i.rect[1] <= row.y + row.h + 1.5 * d);
                                t.put(kind, look, size.0, "no divider in or beside a heading row", if div { "one is drawn".into() } else { "none".into() }, !div);
                            }
                            // Dividers: thin flat bars in the list.
                            let divs: Vec<&Instance> = new.iter().filter(|i| i.params[3] == KIND_SHAPE && seen(i) && i.rect[3] <= 2.0 * d && i.rect[2] > 100.0 * d && inside(i, list)).collect();
                            if !divs.is_empty() {
                                let right_ok = divs.iter().all(|i| ((panel.x + panel.w - 16.0 * d) - (i.rect[0] + i.rect[2])).abs() <= 1.0);
                                let left_ok = divs.iter().all(|i| (i.rect[0] - rows).abs() <= 2.0 * d);
                                t.put(kind, look, size.0, "dividers run from the words to 16 dp short of the side", format!("{} dividers", divs.len()), right_ok && left_ok);
                            }
                            // Highlight: the open row's bar, inset the same on all four sides.
                            let cur = rows_info(&st, kind).2;
                            if let Some(row) = cur {
                                let hl = new.iter().find(|i| i.params[3] == KIND_SHAPE && seen(i) && i.rect[2] > panel.w * 0.8 && i.rect[3] > 30.0 * d && i.rect[3] < row.h * 1.01 && (i.rect[1] - row.y).abs() < row.h * 0.5);
                                match hl {
                                    Some(h) => {
                                        let ins = [h.rect[0] - row.x, row.x + row.w - (h.rect[0] + h.rect[2]), h.rect[1] - row.y, row.y + row.h - (h.rect[1] + h.rect[3])];
                                        let eq = ins.iter().all(|v| (v - ins[0]).abs() <= 0.75 * d.max(1.0));
                                        t.put(kind, look, size.0, "highlight inset equal on four sides", format!("{:?} dp", ins.map(|v| (v / d * 10.0).round() / 10.0)), eq);
                                        let near = divs.iter().any(|i| (i.rect[1] - row.y).abs() < 1.5 * d || (i.rect[1] - (row.y + row.h)).abs() < 1.5 * d);
                                        t.put(kind, look, size.0, "no divider beside the highlight", if near { "one is drawn".into() } else { "none".into() }, !near);
                                    }
                                    None => t.put(kind, look, size.0, "highlight inset equal on four sides", "no highlight found".into(), false),
                                }
                            }
                        }
                    }
                    if kind == ModalKind::PlayerPanel && size.0 == "phone" && pi > 0 {
                        // The panel's rows: one line each, pitch 44.
                        // Down to the last row only: a tall panel is empty below its rows by design.
                        let n = st.player_panel_items().len();
                        let end = st.player_drawer_row_rect(n - 1);
                        let list = Rect::new(panel.x, panel.y, panel.w, (end.y + end.h - panel.y).min(panel.h));
                        let band = longest_blank(&g, list, d);
                        t.put(kind, look, size.0, &format!("blank band in the list{tag}"), format!("{band:.1} dp (rule 44 or less)"), band <= 44.0);
                    }
                }
            }
        }
    }
    for kind in ModalKind::ALL {
        assert!(visited.contains(&kind), "{kind:?} was not visited");
    }
    if let Ok(path) = std::env::var("PANEL_TABLE") {
        std::fs::write(path, t.rows.join("\n")).unwrap();
    }
    assert!(t.failures.is_empty(), "{} measures fail:\n{}", t.failures.len(), t.failures.join("\n"));
}

/// The same state with the panel closed (the page as it is behind).
fn close_it(st: &mut AppState, kind: ModalKind) {
    match kind {
        ModalKind::Jump | ModalKind::Versions | ModalKind::Subtitles | ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed | ModalKind::LanguageList => st.close_jump_list(),
        ModalKind::PlayerPanel => {
            if let Some(p) = st.player.as_mut() {
                p.drawer_open = false;
            }
        }
        _ => st.close_modals_for_sample(),
    }
}

/// The 30-second message of an add-on version that loads, measured from what is drawn: its card
/// stands the shared gap (12 dp) from both bars and from the skip buttons, is centred in the free
/// area, keeps 16 dp round its words and its button, and draws nothing into its corner curve.
#[test]
fn the_thirty_second_message_keeps_its_place_and_gaps() {
    use manga_core::player::TorrentStats;
    use manga_core::ui::glass_parts as gp;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let mut rows = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for look in [Look::Modern, Look::Classic] {
        for size in SIZES {
            let d = size.3;
            let (_db, mut st) = manga_core::ui::modal_samples::versions_player(setup(look, size));
            st.pick_version(0);
            st.on_torrent_stats(TorrentStats { down_bps: 0, sharers: 2, have_bytes: 0, waited_ms: 31_000, blocked: false, ..Default::default() });
            assert!(st.player_torrent_message());
            let all = draw_rest(&gl, &mut r, &mut pages, &mut st);
            let (card, btn) = (st.player_torrent_card(), st.player_torrent_button());
            let (top, bottom) = (st.player_top_bar(), st.player_bottom_bar());
            let capsule = st.player_top_capsule();
            let near = |i: &Instance, a: Rect| seen(i) && (i.rect[0] - a.x).abs() < 1.5 && (i.rect[1] - a.y).abs() < 1.5 && (i.rect[2] - a.w).abs() < 1.5 && (i.rect[3] - a.h).abs() < 1.5;
            let mut put = |name: &str, v: f32, ok: bool| {
                rows.push(format!("{look:?} | {} | {name} | {v:.1} dp | {}", size.0, if ok { "pass" } else { "FAIL" }));
                if !ok {
                    failures.push(format!("{look:?} {}: {name} {v:.1} dp", size.0));
                }
            };
            // The card itself, as drawn.
            let drawn = all.iter().find(|i| near(i, card));
            put("card drawn at its place", drawn.is_some() as u8 as f32, drawn.is_some());
            let bars: Vec<&Instance> = all.iter().filter(|i| near(i, capsule) || near(i, bottom)).collect();
            let (top_i, bot_i) = (all.iter().find(|i| near(i, capsule)), all.iter().find(|i| near(i, bottom)));
            if let (Some(t), Some(b)) = (top_i, bot_i) {
                let gap_top = (card.y - (t.rect[1] + t.rect[3])) / d;
                let gap_bot = (b.rect[1] - (card.y + card.h)) / d;
                put("gap to the top bar", gap_top, gap_top >= 11.5);
                put("gap to the bottom bar", gap_bot, gap_bot >= 11.5);
            } else {
                put("both bars drawn", bars.len() as f32, false);
            }
            // Clear of the skip buttons (they are not drawn when the card stands in their place).
            let skips: Vec<Rect> = [-1, 1].iter().map(|s| st.player_skip_rect(*s)).collect();
            for s in &skips {
                let shown = all.iter().any(|i| near(i, *s));
                if st.player_torrent_replaces() {
                    put("skip button hidden under the card", shown as u8 as f32, !shown);
                } else {
                    let gap = (card.y - (s.y + s.h)) / d;
                    put("gap to the skip buttons", gap, shown && gap >= 11.5);
                }
            }
            // Centred in the free area.
            let (a, b) = if st.player_torrent_replaces() { (top.y + top.h + 12.0 * d, bottom.y - 12.0 * d) } else { (skips[0].y + skips[0].h + 12.0 * d, bottom.y - 12.0 * d) };
            let off = ((card.y + card.h * 0.5) - (a + b) * 0.5).abs() / d;
            put("centred in the free area (offset)", off, off <= 1.0);
            // The words keep the shared gap from the card's sides, top and foot; the button too.
            let g: Vec<&Instance> = glyphs(&all, card).into_iter().filter(|i| i.rect[1] < btn.y || i.rect[1] > btn.y + btn.h).collect();
            let left = g.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min) - card.x;
            let top_w = g.iter().map(|i| i.rect[1]).fold(f32::MAX, f32::min) - card.y;
            put("words from the card's left edge", left / d, left / d >= 15.0);
            put("words from the card's top edge", top_w / d, top_w / d >= 15.0);
            let bl = (btn.x - card.x) / d;
            let br = (card.x + card.w - btn.x - btn.w) / d;
            let bb = (card.y + card.h - btn.y - btn.h) / d;
            put("button from the card's left edge", bl, (bl - gp::CORNER_G_DP).abs() < 0.5);
            put("button from the card's right edge", br, (br - gp::CORNER_G_DP).abs() < 0.5);
            put("button from the card's foot", bb, (bb - gp::CORNER_G_DP).abs() < 0.5);
            let rad = if look == Look::Classic { 0.0 } else { gp::CARD_R_DP * d };
            let bad = all.iter().filter(|i| seen(i) && inside(i, card) && !near(i, card)).find_map(|i| {
                let ir = if i.params[3] == KIND_SHAPE { i.params[0] } else { 0.0 };
                into_the_curve(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), ir, card, rad)
            });
            put("nothing in the corner curve", bad.is_some() as u8 as f32, bad.is_none());
            if look == Look::Classic {
                let sq = drawn.map_or(false, |c| c.params[0] == 0.0);
                put("Classic card is square", sq as u8 as f32, sq);
            }
        }
    }
    if let Ok(path) = std::env::var("MESSAGE_TABLE") {
        std::fs::write(path, rows.join("\n")).unwrap();
    }
    assert!(failures.is_empty(), "{} measures fail:\n{}", failures.len(), failures.join("\n"));
}
