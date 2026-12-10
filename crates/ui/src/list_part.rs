//! The list inside a panel or sheet, as ONE shared part (the chapter list and the episode list
//! are drawn only through it): the heading with its count (or a sheet's kit header), rows of a
//! name and a grey line, dividers, the selection's bar and tick, and the pixel cut at the
//! list's top and foot. Every place comes from `manga_core::ui::glass_parts` (`list_frame`,
//! `list_row_grid`); Modern has the round shapes, Classic the flat square twin (the same
//! places, no rounding).

use crate::glass::{self, Fill};
use crate::palette::{Palette, Role};
use manga_core::ui::glass_parts::{self as gp};
use manga_core::ui::ui_parts::label_baseline;
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

/// A row's cover: its side and the gap before the words.
const COVER_DP: f32 = 44.0;
const COVER_GAP_DP: f32 = 12.0;

/// What stands at a row's right end (a tick and a mark are the chapter list's own).
#[derive(Clone, Copy, Default)]
pub(crate) enum ListEnd<'a> {
    #[default]
    None,
    /// The chevron of a row that opens a page.
    Chevron,
    /// One flat text button in the row's end, drawn by the shared nested-button part.
    Button(&'a str),
}

/// What one row says.
pub(crate) struct ListLine<'a> {
    pub name: &'a str,
    pub sub: &'a str,
    pub current: bool,
    pub read: bool,
    pub downloaded: bool,
    /// A section heading: its words only, in the section label's size, no divider or tick.
    pub heading: bool,
    /// A heading that is a sentence: it wraps (two lines at most) and stands centred in its row.
    pub wrap: bool,
    /// A version's spoken language: after the first line when that fits the row, else at the
    /// start of the second line (measured here, in the row's own words and width).
    pub lang: &'a str,
    /// A sentence in the error colour.
    pub error: bool,
    /// A sentence set as large as a row's name (a panel with only a sentence and its buttons).
    pub big: bool,
    /// Room kept free at the row's right end (px), for an indicator standing there.
    pub reserve: f32,
    /// A small cover at the row's start (the key it is kept under): a placeholder until the
    /// picture is in. The words start after it.
    pub cover: Option<&'a str>,
    /// A chevron or a button at the row's end: the words stop before it.
    pub end: ListEnd<'a>,
    /// One quiet line of grey words (the row's grey size), no divider, one line cut with an
    /// ellipsis: the entry a page is about.
    pub quiet: bool,
}

/// What the list draws, and where it is scrolled to.
pub(crate) struct ListSpec<'a> {
    pub title: &'a str,
    pub count: &'a str,
    pub frame: gp::ListFrame,
    pub row_h: f32,
    pub scroll: f32,
    pub rows: usize,
    pub line: &'a dyn Fn(usize) -> ListLine<'a>,
    /// How a sheet's round X is filled, and what is under it.
    pub bar_fill: Fill,
    pub bar_under: u32,
    /// A page inside a sheet: its back control and three dots in the header.
    pub ends: crate::sheet_bar::BarEnds,
}

/// The rows (by place) that show wholly or partly.
pub(crate) fn visible(spec: &ListSpec) -> std::ops::Range<usize> {
    let first = (spec.scroll / spec.row_h).floor().max(0.0) as usize;
    let last = (((spec.scroll + spec.frame.list.h) / spec.row_h).ceil().max(0.0) as usize).min(spec.rows);
    first.min(last)..last
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, ink: Rgba, soft: Rgba, spec: &ListSpec) {
    let (d, f) = (st.density, spec.frame);
    let em = pal.px(Role::Heading, d);
    let cem = pal.px(Role::RowDesc, d);
    let cw = r.measure(spec.count, cem, f.panel.w * 0.5, pal.weight(Role::RowDesc));
    // The heading, and the count at the other end, both the corner gap from the panel's side.
    let count_x = f.panel.x + f.panel.w - gp::SIDE_DP * d - cw;
    let title_w = pal.weight(Role::Heading);
    let title_full = r.measure(spec.title, em, f32::MAX, title_w);
    if let Some(mut bar) = f.bar {
        if spec.count.is_empty() {
            crate::sheet_bar::draw_sheet_bar_with(gl, r, batch, st, pal, &bar, spec.title, spec.bar_fill, spec.bar_under, spec.ends);
        } else if bar.title_x + title_full + 10.0 * d <= count_x {
            bar.title_w = bar.title_w.min((count_x - bar.title_x - 8.0 * d).max(1.0));
            crate::sheet_bar::draw_sheet_bar_with(gl, r, batch, st, pal, &bar, spec.title, spec.bar_fill, spec.bar_under, spec.ends);
            r.text(gl, batch, spec.count, count_x, label_baseline(bar.close.y, bar.close.h, cem), cem, cw + 2.0, soft, pal.weight(Role::RowDesc));
        } else if title_full <= bar.title_w {
            crate::sheet_bar::draw_sheet_bar_chrome(batch, pal, d, &bar, spec.bar_fill, spec.bar_under, spec.ends);
            r.text(gl, batch, spec.title, bar.title_x, label_baseline(bar.close.y + 2.0 * d, 22.0 * d, em), em, bar.title_w, Rgba::hex(pal.text), title_w);
            r.text(gl, batch, spec.count, bar.title_x, label_baseline(bar.close.y + 24.0 * d, 18.0 * d, cem), cem, bar.title_w, soft, pal.weight(Role::RowDesc));
        } else {
            crate::sheet_bar::draw_sheet_bar_with(gl, r, batch, st, pal, &bar, spec.title, spec.bar_fill, spec.bar_under, spec.ends);
        }
    } else {
        let x = f.head.x;
        let same_line_w = count_x - x - 10.0 * d;
        if spec.count.is_empty() || title_full <= same_line_w {
            let max_w = if spec.count.is_empty() { f.head.w } else { count_x - x - 8.0 * d };
            r.text(gl, batch, spec.title, x, label_baseline(f.head.y, f.head.h, em), em, max_w, Rgba::hex(pal.text), title_w);
            if !spec.count.is_empty() {
                r.text(gl, batch, spec.count, count_x, label_baseline(f.head.y, f.head.h, cem), cem, cw + 2.0, soft, pal.weight(Role::RowDesc));
            }
        } else if title_full <= f.head.w {
            r.text(gl, batch, spec.title, x, label_baseline(f.head.y - 3.0 * d, 20.0 * d, em), em, f.head.w, Rgba::hex(pal.text), title_w);
            r.text(gl, batch, spec.count, x, label_baseline(f.head.y + 17.0 * d, 15.0 * d, cem), cem, f.head.w, soft, pal.weight(Role::RowDesc));
        } else {
            let lines = crate::draw_ui::wrap_lines(r, spec.title, em, f.head.w, 2, title_w);
            let pitch = 20.0 * d;
            let top = f.head.y + (f.head.h - lines.len() as f32 * pitch) * 0.5;
            for (i, line) in lines.iter().enumerate() {
                r.text(gl, batch, line, x, label_baseline(top + i as f32 * pitch, pitch, em), em, f.head.w, Rgba::hex(pal.text), title_w);
            }
        }
    }

    let (tem, dem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let (tw, dw) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
    let (t_off, d_off) = crate::parts::row_base(pal, spec.row_h / d, 1);
    let (top, foot) = (f.list.y, f.list.y + f.list.h);
    let range = visible(spec);
    for i in range {
        let row = Rect::new(f.list.x, f.list.y + i as f32 * spec.row_h - spec.scroll, f.list.w, spec.row_h);
        let item = (spec.line)(i);
        let g = gp::list_row_grid(row, item.current, item.downloaded, d);
        if item.heading && item.wrap {
            // A sentence: wrapped, its block centred in the row, on the rows' left edge.
            let from = batch.len();
            let room = (g.text_w - item.reserve).max(1.0);
            let (sem, sw) = if item.big { (tem, tw) } else { (dem, dw) };
            let lines = crate::draw_ui::wrap_lines(r, item.name, sem, room, 2, sw);
            let pitch = sem * 1.3;
            let top_y = row.y + (row.h - pitch * lines.len() as f32) * 0.5;
            for (k, line) in lines.iter().enumerate() {
                let ly = top_y + pitch * k as f32;
                let line_ink = if item.error { Rgba::hex(pal.error_text) } else { ink };
                r.text(gl, batch, line, g.text_x, label_baseline(ly, pitch, sem), sem, room, line_ink, sw);
            }
            batch.clip_y(from, top, foot);
            continue;
        }
        if item.quiet {
            let from = batch.len();
            r.text(gl, batch, item.name, g.text_x, label_baseline(row.y, row.h, dem), dem, g.text_w, soft, dw);
            batch.clip_y(from, top, foot);
            continue;
        }
        if item.heading {
            // Section heading: no divider above or below it, words on the rows' own left edge.
            let (hem, hw) = (pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
            let from = batch.len();
            r.text(gl, batch, item.name, g.text_x, label_baseline(row.y, row.h, hem), hem, (g.text_w - item.reserve).max(1.0), soft, hw);
            batch.clip_y(from, top, foot);
            continue;
        }
        if item.current {
            crate::parts::draw_row_highlight(batch, pal, d, g.hl, glass::on_fill(pal), gp::LIST_HL_R_DP, Some((top, foot)));
        }
        let from = batch.len();
        // The kit hides a separator next to a selection; the first row has none above it.
        let beside = item.current || (i > 0 && ((spec.line)(i - 1).current || (spec.line)(i - 1).heading || (spec.line)(i - 1).quiet));
        if i > 0 && !beside {
            crate::parts::draw_divider(batch, pal, d, g.divider.x, g.divider.x + g.divider.w, g.divider.y);
        }
        if item.current {
            crate::parts::draw_tick(batch, pal, d, g.tick.x + g.tick.w * 0.5, g.tick.y + g.tick.h * 0.5, true);
        }
        if item.downloaded {
            glass::draw_downloaded_mark(batch, pal, d, g.mark.x + g.mark.w * 0.5, g.mark.y + g.mark.h * 0.5);
        }
        // A chevron or a button at the row's end: the words stop a gap before it.
        let end_box = match item.end {
            ListEnd::None => None,
            ListEnd::Chevron => gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Glyph, d).end,
            ListEnd::Button(w) => {
                let wd = r.measure(w, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d;
                gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Button(wd), d).end
            }
        };
        // A cover at the start of the row: the words begin after it.
        let (mut text_x, mut text_w) = (g.text_x, g.text_w);
        if let Some(e) = end_box {
            text_w = (e.x - gp::ROW_GAP_DP * d - text_x).max(8.0);
        }
        if let Some(key) = item.cover {
            let side = COVER_DP * d;
            let c = Rect::new(g.text_x, row.y + (row.h - side) * 0.5, side, side);
            let rad = if pal.round { gp::INNER_R_DP * d } else { 0.0 };
            batch.rect(c, Rgba::hex(pal.placeholder), rad);
            if let Some(uv) = r.icon_uv(key) {
                batch.image(c, uv, rad, 1.0);
            } else {
                crate::parts::draw_book_mark(batch, pal, c);
            }
            let shift = side + COVER_GAP_DP * d;
            text_x += shift;
            text_w = (text_w - shift).max(8.0);
        }
        let name_ink = if item.current { Rgba::hex(pal.accent) } else if item.read { soft } else { ink };
        let (first, second) = if item.lang.is_empty() {
            (item.name.to_string(), item.sub.to_string())
        } else {
            let rr = std::cell::RefCell::new(&mut *r);
            gp_place(&item, |s| rr.borrow_mut().measure(s, tem, 1.0e6, tw) <= text_w)
        };
        // A result's grey line that is too long for the row loses its first parts (the kind of
        // work, then the year) rather than have its last words cut: those are the state and the length.
        let second = if item.cover.is_some() && second.contains(" \u{b7} ") {
            let mut parts: Vec<&str> = second.split(" \u{b7} ").collect();
            while parts.len() > 1 && r.measure(&parts.join(" \u{b7} "), dem, 1.0e6, dw) > text_w {
                parts.remove(0);
            }
            parts.join(" \u{b7} ")
        } else {
            second
        };
        let name_y = if second.is_empty() { label_baseline(row.y, row.h, tem) } else { row.y + t_off * d };
        r.text(gl, batch, &first, text_x, name_y, tem, text_w, name_ink, tw);
        if !second.is_empty() {
            r.text(gl, batch, &second, text_x, row.y + d_off * d, dem, text_w, soft, dw);
        }
        if let Some(e) = end_box {
            match item.end {
                ListEnd::Chevron => crate::parts::draw_row_chevron(batch, pal, d, e),
                ListEnd::Button(w) => crate::parts::draw_nested_button(gl, r, batch, pal, d, e, w, manga_core::ui::ui_parts::ButtonKind::Tinted, false),
                ListEnd::None => {}
            }
        }
        batch.clip_y(from, top, foot);
    }
}

fn gp_place(item: &ListLine, fits: impl Fn(&str) -> bool) -> (String, String) {
    manga_core::ui::place_language(item.name, item.lang, item.sub, &fits)
}
