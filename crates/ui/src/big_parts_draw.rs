//! Big-screen mode: the parts every big-screen page is built from, one function each (cover
//! tile, list row, tab bar, hints strip, menu row, keyboard key, focus frame, big button,
//! section label, message, empty/loading/failed block). Sizes and colours come from
//! `manga_core::ui::big_parts` only; nothing here has a number of its own except the shapes
//! of small icons. The look is "Holo": black page, square corners, thin lines, the blue
//! accent, flat, no shadows. The measuring picture test reads what these functions log.
#![allow(dead_code)]

use manga_core::model::MangaItem;
use manga_core::ui::big_parts::*;
use manga_core::ui::{AppState, BigTab, PadButton};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;
use manga_platform::Gl;

#[cfg(test)]
thread_local! {
    /// What the parts drew in the frames since the test last emptied it.
    pub(crate) static BIG_LOG: std::cell::RefCell<Vec<BigLogItem>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// One thing a part drew, for the measuring test.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) enum BigLogItem {
    /// A line of words: its kind, its size, the ink it covers and the room it was given.
    Text { role: BsText, px: f32, rect: Rect, part: Rect },
    /// A part and the rectangle it fills.
    Part { name: &'static str, rect: Rect },
}

fn log_part(name: &'static str, rect: Rect) {
    #[cfg(test)]
    BIG_LOG.with(|l| l.borrow_mut().push(BigLogItem::Part { name, rect }));
    let _ = (name, rect);
}

/// `r` with each edge moved to a whole pixel, so lines and fills drawn on it are crisp and a
/// frame laid round it meets it without a seam. The test log keeps the unsnapped rectangle.
fn snap(r: Rect) -> Rect {
    let (x0, y0) = (r.x.round(), r.y.round());
    Rect::new(x0, y0, (r.x + r.w).round() - x0, (r.y + r.h).round() - y0)
}

fn col(c: u32) -> Rgba {
    Rgba::hex(c)
}

/// One line of words to draw.
struct Line<'a> {
    role: BsText,
    s: &'a str,
    x: f32,
    baseline: f32,
    max_w: f32,
    color: u32,
    /// Letter spacing in pixels.
    spacing: f32,
    bold: bool,
    /// The room the words belong in (for the test); the default is the line's own box.
    part: Option<Rect>,
}

impl<'a> Line<'a> {
    fn new(role: BsText, s: &'a str, x: f32, baseline: f32, max_w: f32, color: u32) -> Line<'a> {
        Line { role, s, x, baseline, max_w, color, spacing: 0.0, bold: role.bold(), part: None }
    }
    fn spaced(mut self, px: f32) -> Self {
        self.spacing = px;
        self
    }
    fn bold(mut self, on: bool) -> Self {
        self.bold = on;
        self
    }
    fn in_part(mut self, p: Rect) -> Self {
        self.part = Some(p);
        self
    }
}

fn weight(bold: bool) -> Weight {
    if bold { Weight::Bold } else { Weight::Regular }
}

/// `s` cut with "…" so it is no wider than `max_w`.
fn cut(r: &mut Renderer, s: &str, px: f32, spacing: f32, max_w: f32, w: Weight) -> String {
    if r.measure_spaced(s, px, spacing, w) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    for n in (0..chars.len()).rev() {
        let head: String = chars[..n].iter().collect();
        let t = format!("{}…", head.trim_end());
        if r.measure_spaced(&t, px, spacing, w) <= max_w {
            return t;
        }
    }
    String::new()
}

/// `s` over at most `max_lines` lines no wider than `max_w`: broken at spaces where it can,
/// inside a word (or a Japanese sentence) where it must, the last line cut with "…".
pub(crate) fn wrap(r: &mut Renderer, s: &str, px: f32, w: Weight, max_w: f32, max_lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest: Vec<char> = s.chars().collect();
    while !rest.is_empty() {
        if out.len() + 1 == max_lines {
            let all: String = rest.iter().collect();
            out.push(cut(r, &all, px, 0.0, max_w, w));
            break;
        }
        let mut n = rest.len();
        while n > 1 && r.measure(&rest[..n].iter().collect::<String>(), px, f32::MAX, w) > max_w {
            n -= 1;
        }
        if n < rest.len() {
            if let Some(sp) = rest[..n].iter().rposition(|c| *c == ' ') {
                if sp > 0 {
                    n = sp;
                }
            }
        }
        out.push(rest[..n].iter().collect::<String>().trim_end().to_string());
        rest.drain(..n);
        while rest.first() == Some(&' ') {
            rest.remove(0);
        }
    }
    out
}

fn put(gl: &Gl, r: &mut Renderer, batch: &mut Batch, scale: f32, l: Line) -> f32 {
    let px = l.role.px(scale);
    let w = weight(l.bold);
    let shown = cut(r, l.s, px, l.spacing, l.max_w, w);
    let from = batch.len();
    let width = r.text_spaced(gl, batch, &shown, l.x, l.baseline, px, l.spacing, f32::MAX, col(l.color), w);
    #[cfg(test)]
    {
        let ink = batch.instances()[from..].iter().filter(|i| i.params[3] == manga_draw::batch::KIND_GLYPH).fold(None, |a: Option<(f32, f32, f32, f32)>, i| {
            let (x0, y0, x1, y1) = (i.rect[0], i.rect[1], i.rect[0] + i.rect[2], i.rect[1] + i.rect[3]);
            Some(a.map_or((x0, y0, x1, y1), |a| (a.0.min(x0), a.1.min(y0), a.2.max(x1), a.3.max(y1))))
        });
        if let Some((x0, y0, x1, y1)) = ink {
            let part = l.part.unwrap_or(Rect::new(l.x, l.baseline - px * 0.95, l.max_w, px * 1.3));
            BIG_LOG.with(|g| g.borrow_mut().push(BigLogItem::Text { role: l.role, px, rect: Rect::new(x0, y0, x1 - x0, y1 - y0), part }));
        }
    }
    let _ = from;
    width
}

/// Where a line of `px` words sits so its capitals are centred on `cy`.
pub(crate) fn centred(cy: f32, px: f32) -> f32 {
    cy + px * 0.36
}

/// One line of words, cut with "…" so it is no wider than `max_w`. Returns the width drawn.
pub(crate) fn text(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, role: BsText, s: &str, x: f32, baseline: f32, max_w: f32, color: u32) -> f32 {
    put(gl, r, batch, st.bs_scale(), Line::new(role, s, x, baseline, max_w, color))
}

/// The frame round the highlighted thing: 6 (scaled) thick, square, outside `rect`.
pub(crate) fn focus_frame(batch: &mut Batch, st: &AppState, rect: Rect) {
    let f = grid_geom(st.window_w(), st.height).frame;
    let base = snap(rect);
    let outer = Rect::new(base.x - f, base.y - f, base.w + 2.0 * f, base.h + 2.0 * f);
    log_part("focus_frame", outer);
    batch.outline(outer, col(ACCENT), 0.0, f);
}

/// The same frame drawn inside `rect`, for the pages kept from the normal interface: some of
/// their rows touch the window's edge, so a frame outside the box would be cut off there.
pub(crate) fn focus_frame_inside(batch: &mut Batch, st: &AppState, rect: Rect) {
    let f = grid_geom(st.window_w(), st.height).frame;
    let base = snap(rect);
    log_part("focus_frame", base);
    batch.outline(base, col(ACCENT), 0.0, f);
}

thread_local! {
    /// The filled blue buttons drawn lit in this frame, so the frame round the highlight can
    /// tell a lit filled button (a black gap, then the frame) from a lit row or cover.
    static LIT_FILLED: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn forget_lit_filled() {
    LIT_FILLED.with(|l| l.borrow_mut().clear());
}

/// True when the highlighted `rect` is a filled blue control: on a big page one of the lit
/// buttons drawn above; on a kept page (drawn by the normal interface) any fill of the
/// accent colour that covers the box.
fn lit_filled(batch: &Batch, rect: Rect, inside: bool) -> bool {
    let base = snap(rect);
    let close = |a: Rect| (a.x - base.x).abs() <= 4.0 && (a.y - base.y).abs() <= 4.0 && (a.w - base.w).abs() <= 8.0 && (a.h - base.h).abs() <= 8.0;
    if !inside {
        return LIT_FILLED.with(|l| l.borrow().iter().any(|r| close(snap(*r))));
    }
    let c = col(ACCENT).0;
    batch.instances().iter().any(|i| {
        i.params[3] == manga_draw::batch::KIND_SHAPE
            && i.params[1] == 0.0
            && i.color[3] > 0.99
            && (0..3).all(|k| (i.color[k] - c[k]).abs() < 0.04)
            && close(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]))
    })
}

/// The frame round the highlight, drawn by every big page: a lit filled blue control gets a
/// black gap ring and then the frame (so the fill does not swallow it); anything else gets
/// the plain frame. `inside` draws it inside the box (kept pages).
pub(crate) fn focus_frame_for(batch: &mut Batch, st: &AppState, rect: Rect, inside: bool) {
    if !lit_filled(batch, rect, inside) {
        return if inside { focus_frame_inside(batch, st, rect) } else { focus_frame(batch, st, rect) };
    }
    let f = grid_geom(st.window_w(), st.height).frame;
    let g = filled_gap(st.height);
    let base = snap(rect);
    if inside {
        log_part("focus_frame", base);
        let ring = Rect::new(base.x + f, base.y + f, base.w - 2.0 * f, base.h - 2.0 * f);
        batch.outline(ring, col(BG), 0.0, g);
        batch.outline(base, col(ACCENT), 0.0, f);
    } else {
        let gap = Rect::new(base.x - g, base.y - g, base.w + 2.0 * g, base.h + 2.0 * g);
        let outer = Rect::new(gap.x - f, gap.y - f, gap.w + 2.0 * f, gap.h + 2.0 * f);
        log_part("focus_frame", outer);
        batch.outline(gap, col(BG), 0.0, g);
        batch.outline(outer, col(ACCENT), 0.0, f);
    }
}

/// Plain black at 60% over `rect`: what the side menu and the option lists dim behind them.
pub(crate) fn dim(batch: &mut Batch, _st: &AppState, rect: Rect) {
    log_part("dim", rect);
    batch.rect(rect, col(BG).with_alpha(DIM_ALPHA), 0.0);
}

/// A flat stand-in colour for a cover that has not arrived: grey in the app, a colour from the
/// title in tests so the pictures show where covers are.
fn cover_fill(key: &str) -> u32 {
    #[cfg(test)]
    {
        const COLOURS: [u32; 8] = [0x5B7FA6, 0xA65B6B, 0x6BA67F, 0xA68F5B, 0x7F5BA6, 0x5BA6A0, 0xA6735B, 0x8AA65B];
        return COLOURS[key.bytes().fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize)) % COLOURS.len()];
    }
    #[allow(unreachable_code)]
    {
        let _ = key;
        BAR_BACK
    }
}

/// A cover's picture in `rect` (or its stand-in), asking for it when it is not here yet.
pub(crate) fn cover_picture(r: &mut Renderer, batch: &mut Batch, st: &mut AppState, rect: Rect, item_key: &str, source_id: i64, url: &str) {
    if let Some(uv) = r.icon_uv(item_key) {
        batch.image(rect, uv, 0.0, 1.0);
    } else {
        batch.rect(rect, col(cover_fill(item_key)), 0.0);
        st.request_cover_if_needed(source_id, item_key, url);
    }
}

/// The small boxed word at the top right of a cover (the unread count, or a site's language).
fn cover_badge(gl: &Gl, r: &mut Renderer, batch: &mut Batch, s: f32, cover: Rect, label: &str) {
    let px = BsText::Badge.px(s);
    let tw = r.measure(label, px, f32::MAX, Weight::Bold);
    let (bh, bw) = (28.0 * s, (tw + 24.0 * s).max(28.0 * s));
    let b = Rect::new(cover.x + cover.w - bw, cover.y, bw, bh);
    log_part("badge", b);
    batch.rect(b, col(BG), 0.0);
    batch.outline(b, col(ACCENT), 0.0, 2.0 * s);
    put(gl, r, batch, s, Line::new(BsText::Badge, label, b.x + (bw - tw) / 2.0, centred(b.y + bh / 2.0, px), bw, ACCENT).in_part(b));
}

/// Extract the clean hostname from a base URL for compact row subtitles.
fn site_host(base_url: &str) -> &str {
    let trimmed = base_url.trim();
    let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    without_scheme.split(['/', '?', '#']).next().unwrap_or("")
}

/// A compact extension row in big-screen Browse: horizontal card with the extension's name,
/// optional host subtitle (or local device note), optional 18+ badge, and language badge.
pub(crate) fn site_row(
    gl: &Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    rect: Rect,
    source: &manga_core::model::SourceInfo,
    focused: bool,
) {
    let s = st.bs_scale();
    let hl = hairline(s);
    let g = browse_list_geom(st.window_w(), st.height);
    log_part("site_row", rect);
    let rect = snap(rect);
    let cy = rect.y + rect.h / 2.0;
    batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
    batch.outline(rect, col(if focused { ACCENT } else { TILE_LINE }), 0.0, hl);

    let (title_ink, sub_ink) = if focused { (BG, BG) } else { (TEXT, GREY) };
    let text_x = rect.x + hl + g.pad_x;
    let mut edge = rect.x + rect.w - hl - g.pad_x;

    let lang_label = if source.is_local {
        st.tr("LOCAL").to_string()
    } else {
        source.lang.trim().to_uppercase()
    };
    if !lang_label.is_empty() {
        let badge_col = if focused { BG } else { ACCENT };
        edge = small_box(gl, r, batch, s, edge, cy, &lang_label, None, Some(badge_col), badge_col) - g.inner_gap;
    }
    if source.is_nsfw {
        let nsfw_edge = if focused { BG } else { KIND_LINE };
        let nsfw_ink = if focused { BG } else { TEXT_SOFT };
        edge = small_box(gl, r, batch, s, edge, cy, "18+", None, Some(nsfw_edge), nsfw_ink) - g.inner_gap;
    }

    let room = (edge - text_x).max(0.0);
    if room <= 0.0 {
        return;
    }
    let sub = if source.is_local {
        st.tr("On this device")
    } else {
        site_host(&source.base_url)
    };
    let cell = Rect::new(text_x, rect.y + hl, room, rect.h - 2.0 * hl);
    if sub.is_empty() {
        let px = BsText::RowTitle.px(s);
        put(gl, r, batch, s, Line::new(BsText::RowTitle, &source.name, text_x, centred(cy, px), room, title_ink).in_part(cell));
    } else {
        put(gl, r, batch, s, Line::new(BsText::RowTitle, &source.name, text_x, cy - 5.0 * s, room, title_ink).in_part(cell));
        put(gl, r, batch, s, Line::new(BsText::RowSub, sub, text_x, cy + 20.0 * s, room, sub_ink).in_part(cell));
    }
}

/// A title in the grid: cover with its unread badge and progress line, and a bar with the
/// title under it. `slide` is how far the focused title has slid left (0 = from its start);
/// `two_lines` gives the title two lines (Reduce motion shows long titles that way).
pub(crate) fn cover_tile(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, rect: Rect, item: &MangaItem, focused: bool, slide: f32, two_lines: bool) {
    let s = st.bs_scale();
    let g = grid_geom(st.window_w(), st.height);
    let hl = hairline(s);
    let line = if focused { ACCENT } else { TILE_LINE };
    log_part("cover_tile", rect);
    let rect = snap(rect);
    batch.rect(rect, col(BG), 0.0);
    let bar_h = if two_lines { g.bar_h_two } else { g.bar_h };
    let inner = Rect::new(rect.x + hl, rect.y + hl, rect.w - 2.0 * hl, rect.h - 2.0 * hl);
    let cover = Rect::new(inner.x, inner.y, inner.w, inner.h - bar_h);
    cover_picture(r, batch, st, cover, &item.cover_key(), item.source_id, &item.thumbnail_url);
    if item.total_chapters > 0 && item.has_started {
        let done = ((item.total_chapters - item.unread_count).max(0) as f32 / item.total_chapters as f32).clamp(0.0, 1.0);
        let track = Rect::new(cover.x, cover.y + cover.h - g.progress_h, cover.w, g.progress_h);
        batch.rect(track, col(BG), 0.0);
        batch.rect(Rect::new(track.x, track.y, track.w * done, track.h), col(ACCENT), 0.0);
    }
    if st.settings.show_unread_badges && item.unread_count > 0 {
        let n = if item.unread_count > 99 { "99+".to_string() } else { item.unread_count.to_string() };
        cover_badge(gl, r, batch, s, cover, &n);
    }
    let bar = Rect::new(inner.x, cover.y + cover.h, inner.w, bar_h);
    batch.rect(bar, col(if focused { ACCENT } else { BG }), 0.0);
    batch.rect(Rect::new(bar.x, bar.y, bar.w, hl), col(line), 0.0);
    batch.outline(rect, col(line), 0.0, hl);
    let (ink, bold) = if focused { (BG, true) } else { (TEXT_SOFT, false) };
    let px = BsText::CoverTitle.px(s);
    let (tx, room) = (bar.x + 10.0 * s, bar.w - 20.0 * s);
    let cell = Rect::new(bar.x, bar.y + hl, bar.w, bar.h - hl);
    if two_lines {
        let lines = wrap(r, &item.title, px, weight(bold), room, 2);
        let lh = px * 1.25;
        let top = cell.y + (cell.h - lines.len() as f32 * lh) / 2.0;
        for (i, l) in lines.iter().enumerate() {
            put(gl, r, batch, s, Line::new(BsText::CoverTitle, l, tx, top + i as f32 * lh + px * 0.9, room, ink).bold(bold).in_part(cell));
        }
    } else {
        // A slid title drops the letters it has slid past.
        let mut shown = item.title.as_str();
        if slide > 0.0 {
            let mut used = 0.0;
            for (i, c) in item.title.char_indices() {
                used += r.measure(&c.to_string(), px, f32::MAX, weight(bold));
                if used > slide {
                    shown = &item.title[i..];
                    break;
                }
            }
        }
        put(gl, r, batch, s, Line::new(BsText::CoverTitle, shown, tx, centred(cell.y + cell.h / 2.0, px) - 1.0 * s, room, ink).bold(bold).in_part(cell));
    }
}

fn small_box(gl: &Gl, r: &mut Renderer, batch: &mut Batch, s: f32, right: f32, cy: f32, label: &str, fill: Option<u32>, edge: Option<u32>, ink: u32) -> f32 {
    let px = BsText::Mark.px(s);
    let spacing = 1.0 * s;
    let tw = r.measure_spaced(label, px, spacing, Weight::Bold);
    let (w, h) = (tw + 24.0 * s + spacing, 27.0 * s);
    let b = Rect::new(right - w, cy - h / 2.0, w, h);
    if let Some(f) = fill {
        batch.rect(b, col(f), 0.0);
    }
    if let Some(e) = edge {
        batch.outline(b, col(e), 0.0, hairline(s));
    }
    put(gl, r, batch, s, Line::new(BsText::Mark, label, b.x + 12.0 * s, centred(cy, px), tw + 2.0, ink).spaced(spacing).in_part(b));
    b.x
}

/// The round icon of an episode row.
fn row_icon(batch: &mut Batch, s: f32, cx: f32, cy: f32, icon: RowIcon, focused: bool) {
    let (ink, ground) = if focused { (BG, ACCENT) } else { (ACCENT, BG) };
    let rad = 18.0 * s;
    let ring = |batch: &mut Batch| batch.outline_raw(Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad), col(ink), rad, 3.0 * s);
    match icon {
        RowIcon::None => {}
        RowIcon::Done => {
            batch.circle(cx, cy, rad, col(ink));
            batch.stroke(cx - 8.0 * s, cy, cx - 2.0 * s, cy + 7.0 * s, 3.0 * s, col(ground));
            batch.stroke(cx - 2.0 * s, cy + 7.0 * s, cx + 9.0 * s, cy - 7.0 * s, 3.0 * s, col(ground));
        }
        RowIcon::Half(_) => {
            ring(batch);
            let inner = rad - 4.0 * s;
            let mut dy = -inner;
            while dy < inner {
                let w = (inner * inner - dy * dy).max(0.0).sqrt();
                batch.rect(Rect::new(cx, cy + dy, w, 1.0f32.max(s * 0.5)), col(ink), 0.0);
                dy += 1.0f32.max(s * 0.5);
            }
        }
        RowIcon::Todo => {
            batch.outline_raw(Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad), col(if focused { BG } else { SHOULDER_LINE }), rad, 3.0 * s);
        }
        RowIcon::Downloaded => {
            ring(batch);
            batch.stroke(cx, cy - 8.0 * s, cx, cy + 7.0 * s, 3.0 * s, col(ink));
            batch.stroke(cx - 7.0 * s, cy, cx, cy + 8.0 * s, 3.0 * s, col(ink));
            batch.stroke(cx + 7.0 * s, cy, cx, cy + 8.0 * s, 3.0 * s, col(ink));
        }
    }
}

/// A list row. With a cover (`row.cover_key`) it is an Updates-style row: a boxed row with
/// the cover's thumbnail, title and sub-line, a NEW mark, a kind box and the action word at
/// the right. Without one it is an episode row: a round icon, title and sub-line and the
/// state at the right, a line under it, and a progress line along its foot.
pub(crate) fn list_row(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, rect: Rect, row: &RowContent, focused: bool) {
    let s = st.bs_scale();
    let hl = hairline(s);
    let l = list_geom(st.window_w(), st.height);
    let t = title_geom(st.window_w(), st.height, 1, 1, true);
    log_part("list_row", rect);
    let rect = snap(rect);
    let cy = rect.y + rect.h / 2.0;
    let (title_ink, sub_ink, end_ink) = if focused { (BG, BG, BG) } else { (TEXT, GREY, GREY) };
    if let Some(key) = row.cover_key.as_deref() {
        batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
        batch.outline(rect, col(if focused { ACCENT } else { TILE_LINE }), 0.0, hl);
        let thumb = Rect::new(rect.x + hl + l.pad_left, cy - l.thumb.1 / 2.0, l.thumb.0, l.thumb.1);
        cover_picture(r, batch, st, thumb, key, 0, "");
        let text_x = thumb.x + thumb.w + l.inner_gap;
        let right = rect.x + rect.w - hl - l.pad_right;
        let end_x = right - l.end_w;
        let px = BsText::RowEnd.px(s);
        let ew = r.measure(&row.end, px, f32::MAX, Weight::Bold);
        let cell = Rect::new(end_x, rect.y + hl, l.end_w, rect.h - 2.0 * hl);
        put(gl, r, batch, s, Line::new(BsText::RowEnd, &row.end, right - ew, centred(cy, px), l.end_w, end_ink).in_part(cell));
        let mut edge = end_x - l.inner_gap;
        if let Some(kind) = row.kind {
            edge = small_box(gl, r, batch, s, edge, cy, &kind.to_uppercase(), None, Some(if focused { BG } else { KIND_LINE }), if focused { BG } else { TEXT_SOFT }) - l.inner_gap;
        }
        if row.new {
            edge = small_box(gl, r, batch, s, edge, cy, "NEW", Some(if focused { BG } else { ACCENT }), None, if focused { ACCENT } else { BG }) - l.inner_gap;
        }
        let room = (edge - text_x).max(0.0);
        let cell = Rect::new(text_x, rect.y + hl, room, rect.h - 2.0 * hl);
        put(gl, r, batch, s, Line::new(BsText::RowTitle, &row.title, text_x, cy - 5.0 * s, room, title_ink).in_part(cell));
        put(gl, r, batch, s, Line::new(BsText::RowSub, &row.sub, text_x, cy + 21.0 * s, room, sub_ink).in_part(cell));
    } else {
        batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
        if !focused {
            batch.rect(Rect::new(rect.x, rect.y + rect.h - hl, rect.w, hl), col(LINE), 0.0);
        }
        let mut text_x = rect.x + t.ep_pad_left;
        if row.icon != RowIcon::None {
            row_icon(batch, s, text_x + t.ep_icon / 2.0, cy, row.icon, focused);
            text_x += t.ep_icon + t.ep_inner_gap;
        }
        let right = rect.x + rect.w - t.ep_pad_right;
        let px = BsText::EpEnd.px(s);
        let ew = r.measure(&row.end, px, f32::MAX, Weight::Regular);
        let end_cell = Rect::new(right - ew - 2.0, rect.y, ew + 2.0, rect.h);
        put(gl, r, batch, s, Line::new(BsText::EpEnd, &row.end, right - ew, centred(cy, px), ew + 2.0, end_ink).in_part(end_cell));
        let room = (right - ew - t.ep_inner_gap - text_x).max(0.0);
        let cell = Rect::new(text_x, rect.y, room, rect.h);
        put(gl, r, batch, s, Line::new(BsText::EpTitle, &row.title, text_x, cy - 4.0 * s, room, title_ink).in_part(cell));
        put(gl, r, batch, s, Line::new(BsText::EpSub, &row.sub, text_x, cy + 20.0 * s, room, sub_ink).in_part(cell));
    }
    if let Some(p) = row.progress {
        let h = if row.cover_key.is_some() { 6.0 * s } else { t.ep_bar_h };
        let track = Rect::new(rect.x + hl, rect.y + rect.h - h - hl, rect.w - 2.0 * hl, h);
        batch.rect(track, col(if focused { 0x000000 } else { BAR_BACK }), 0.0);
        batch.rect(Rect::new(track.x, track.y, track.w * p.clamp(0.0, 1.0), track.h), col(if focused { ACCENT } else { ACCENT }), 0.0);
    }
}

/// A section heading ("TODAY"): blue capitals with a thin line under them.
pub(crate) fn section_label(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str) {
    let s = st.bs_scale();
    let hl = hairline(s);
    log_part("section_label", rect);
    let px = BsText::Section.px(s);
    let up = label.to_uppercase();
    put(gl, r, batch, s, Line::new(BsText::Section, &up, rect.x, centred(rect.y + (rect.h - hl) / 2.0, px), rect.w, ACCENT).spaced(1.0 * s).in_part(rect));
    batch.rect(Rect::new(rect.x, rect.y + rect.h - hl, rect.w, hl), col(LINE), 0.0);
}

/// A row of the side menu or an option list.
pub(crate) fn menu_row(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, focused: bool) {
    let s = st.bs_scale();
    log_part("menu_row", rect);
    let rect = snap(rect);
    batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
    batch.outline(rect, col(if focused { ACCENT } else { TILE_LINE }), 0.0, hairline(s));
    let px = BsText::MenuRow.px(s);
    let pad = 20.0 * s + hairline(s);
    put(gl, r, batch, s, Line::new(BsText::MenuRow, label, rect.x + pad, centred(rect.y + rect.h / 2.0, px), rect.w - 2.0 * pad, if focused { BG } else { TEXT_SOFT }).in_part(rect));
}

/// The side menu's or an options list's panel: plain black with the blue line down the edge
/// that faces the page (`right`: the panel sits at the right edge, so the line is on its left).
pub(crate) fn panel(batch: &mut Batch, st: &AppState, rect: Rect, right: bool) {
    let b = menu_geom(st.window_w(), st.height).border;
    log_part("panel", rect);
    let rect = snap(rect);
    batch.rect(rect, col(BG), 0.0);
    let x = if right { rect.x } else { rect.x + rect.w - b };
    batch.rect(Rect::new(x, rect.y, b, rect.h), col(ACCENT), 0.0);
}

/// The head of a panel with its thin line under it. The side menu's is in capitals with the
/// letters spaced; an options list shows the title as it is.
pub(crate) fn panel_head(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, capitals: bool) {
    let s = st.bs_scale();
    let g = menu_geom(st.window_w(), st.height);
    let hl = hairline(s);
    let part = Rect::new(rect.x, g.head_y, rect.w, g.head_line_y + hl - g.head_y);
    log_part("panel_head", part);
    let px = BsText::MenuHead.px(s);
    let shown = if capitals { label.to_uppercase() } else { label.to_string() };
    let mut line = Line::new(BsText::MenuHead, &shown, rect.x, g.head_y + px * 0.93, rect.w, TEXT).in_part(part);
    if capitals {
        line = line.spaced(2.0 * s);
    }
    put(gl, r, batch, s, line);
    batch.rect(Rect::new(rect.x, g.head_line_y, rect.w, hl), col(TILE_LINE), 0.0);
}

/// A description's words wrapped inside `rect`; what does not fit is cut with "…".
pub(crate) fn wrapped_words(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, words: &str) {
    let s = st.bs_scale();
    let px = BsText::Desc.px(s);
    let lh = px * 1.4;
    let n = ((rect.h / lh).floor() as usize).max(1);
    log_part("wrapped_words", rect);
    // A line break in the words stays a line break; what does not fit ends in "…".
    let mut lines: Vec<String> = Vec::new();
    let paras: Vec<&str> = words.lines().filter(|l| !l.trim().is_empty()).collect();
    for (pi, p) in paras.iter().enumerate() {
        let room = n.saturating_sub(lines.len());
        if room == 0 {
            break;
        }
        let mut got = wrap(r, p, px, Weight::Regular, rect.w, if pi + 1 < paras.len() && room == 1 { 1 } else { room });
        if pi + 1 < paras.len() && lines.len() + got.len() >= n {
            if let Some(last) = got.last_mut() {
                if !last.ends_with('…') {
                    let all = format!("{last} …");
                    *last = cut(r, &all, px, 0.0, rect.w, Weight::Regular);
                }
            }
        }
        lines.extend(got);
    }
    for (i, l) in lines.iter().enumerate() {
        put(gl, r, batch, s, Line::new(BsText::Desc, l, rect.x, rect.y + i as f32 * lh + px * 1.0, rect.w, TEXT_SOFT).in_part(rect));
    }
}

/// A key of the on-screen keyboard.
pub(crate) fn key_cap(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, focused: bool) {
    let s = st.bs_scale();
    log_part("key_cap", rect);
    let rect = snap(rect);
    batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
    batch.outline(rect, col(if focused { ACCENT } else { TILE_LINE }), 0.0, hairline(s));
    let px = BsText::Key.px(s);
    let room = rect.w - 8.0 * s;
    let w = r.measure(label, px, room, Weight::Bold).min(room);
    put(gl, r, batch, s, Line::new(BsText::Key, label, rect.x + (rect.w - w) / 2.0, centred(rect.y + rect.h / 2.0, px), room, if focused { BG } else { TEXT_SOFT }).in_part(rect));
}

/// A big button with words in it (the title page's Continue, Retry).
pub(crate) fn big_button(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, focused: bool) {
    big_button_with(gl, r, batch, st, rect, label, focused, false);
}

/// The same button with a small play triangle before its words (the Start and Continue button).
pub(crate) fn big_play_button(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, focused: bool) {
    big_button_with(gl, r, batch, st, rect, label, focused, true);
}

fn big_button_with(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, rect: Rect, label: &str, focused: bool, play: bool) {
    let s = st.bs_scale();
    log_part("big_button", rect);
    let rect = snap(rect);
    if focused {
        LIT_FILLED.with(|l| l.borrow_mut().push(rect));
    }
    batch.rect(rect, col(if focused { ACCENT } else { BG }), 0.0);
    batch.outline(rect, col(if focused { ACCENT } else { BUTTON_LINE }), 0.0, 2.0 * s);
    let px = BsText::Primary.px(s);
    let ink = if focused { BG } else { TEXT };
    // The triangle is as high as the capitals, with a gap before the words; both sit in the middle together.
    let (tri_w, tri_h, gap) = if play { (px * 0.6, px * 0.7, 14.0 * s) } else { (0.0, 0.0, 0.0) };
    let room = rect.w - 24.0 * s - tri_w - gap;
    let w = r.measure(label, px, room, Weight::Bold).min(room);
    let left = rect.x + (rect.w - (w + tri_w + gap)) / 2.0;
    if play {
        let cy = rect.y + rect.h / 2.0;
        // Thin upright slices, tallest at the left, make a solid triangle pointing right.
        let n = (tri_w / s.max(0.5)).ceil().max(9.0) as i32;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let h = tri_h * (1.0 - t);
            batch.rect(Rect::new(left + tri_w * t, cy - h / 2.0, tri_w / n as f32 + 0.2, h), col(ink), 0.0);
        }
    }
    put(gl, r, batch, s, Line::new(BsText::Primary, label, left + tri_w + gap, centred(rect.y + rect.h / 2.0, px), room, ink).in_part(rect));
}

/// An empty, loading or failed page: two lines of words in the middle of `area` and, when
/// given, one button under them (its label and whether it is the highlighted one).
pub(crate) fn state_block(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, area: Rect, line: &str, sub: &str, button: Option<(&str, bool)>) {
    let s = st.bs_scale();
    log_part("state_block", area);
    let (lp, sp) = (BsText::StateLine.px(s), BsText::RowSub.px(s));
    let g = state_geom(area, st.height, button.is_some());
    let (lh, gap, top) = (g.line_h, g.gap, g.top);
    let room = (area.w - 96.0 * s).max(0.0);
    let cx = area.x + area.w / 2.0;
    let lw = r.measure(line, lp, room, Weight::Bold).min(room);
    put(gl, r, batch, s, Line::new(BsText::StateLine, line, cx - lw / 2.0, top + lp * 1.05, room, TEXT).in_part(area));
    let sw = r.measure(sub, sp, room, Weight::Regular).min(room);
    put(gl, r, batch, s, Line::new(BsText::RowSub, sub, cx - sw / 2.0, top + lh + gap + sp * 1.05, room, GREY).in_part(area));
    if let Some((label, focused)) = button {
        big_button(gl, r, batch, st, g.button, label, focused);
    }
}

/// A message just above the hints strip, as wide as the page's margins allow.
pub(crate) fn message(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, text: &str) {
    let s = st.bs_scale();
    let hs = hints_geom(st.window_w(), st.height);
    let px = BsText::Message.px(s);
    let (pad_x, pad_y, lh) = (20.0 * s, 14.0 * s, px * 1.35);
    let w = st.window_w() - 2.0 * hs.left;
    let lines = wrap(r, text, px, Weight::Regular, w - 2.0 * pad_x, 3);
    let h = lines.len() as f32 * lh + 2.0 * pad_y;
    let b = Rect::new(hs.left, hs.strip.y - 12.0 * s - h, w, h);
    log_part("message", b);
    batch.rect(b, col(BAR_BACK), 0.0);
    batch.outline(b, col(ACCENT), 0.0, hairline(s));
    for (i, l) in lines.iter().enumerate() {
        put(gl, r, batch, s, Line::new(BsText::Message, l, b.x + pad_x, b.y + pad_y + i as f32 * lh + px * 1.0, w - 2.0 * pad_x, TEXT).in_part(b));
    }
}

fn wifi_icon(batch: &mut Batch, s: f32, x: f32, cy: f32, on: bool, ink: u32) {
    let (cx, base) = (x + 17.0 * s, cy + 12.0 * s);
    for rad in [22.0, 15.0, 8.0] {
        let mut a = -40.0f32;
        let mut prev: Option<(f32, f32)> = None;
        while a <= 40.5 {
            let (px, py) = (cx + (a.to_radians()).sin() * rad * s, base - (a.to_radians()).cos() * rad * s);
            if let Some(p) = prev {
                batch.stroke(p.0, p.1, px, py, 3.0 * s, col(ink));
            }
            prev = Some((px, py));
            a += 10.0;
        }
    }
    batch.circle(cx, base, 1.8 * s, col(ink));
    if !on {
        batch.stroke(x + 4.0 * s, cy - 13.0 * s, x + 30.0 * s, cy + 13.0 * s, 3.0 * s, col(ink));
    }
}

fn battery_icon(batch: &mut Batch, s: f32, x: f32, cy: f32, level: u8, ink: u32) {
    let top = cy - 8.0 * s;
    batch.outline(Rect::new(x + 2.0 * s, top, 26.0 * s, 16.0 * s), col(ink), 0.0, 2.5 * s);
    batch.rect(Rect::new(x + 30.0 * s, cy - 3.0 * s, 3.0 * s, 6.0 * s), col(ink), 0.0);
    batch.rect(Rect::new(x + 5.0 * s, top + 3.0 * s, 17.0 * s * (level.min(100) as f32 / 100.0), 10.0 * s), col(ink), 0.0);
}

/// The top bar: LB, the four tabs (the lit one white with a blue line under it), RB, and on
/// the right the clock, Wi-Fi and battery when they are known.
pub(crate) fn top_bar(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let s = st.bs_scale();
    let g = top_bar_geom(st.window_w(), st.height);
    let hl = hairline(s);
    log_part("top_bar", g.bar);
    batch.rect(g.bar, col(BG), 0.0);
    batch.rect(Rect::new(0.0, g.bar.h - hl, g.bar.w, hl), col(LINE), 0.0);
    let cy = g.bar.h / 2.0;
    let shoulder = |gl: &Gl, r: &mut Renderer, batch: &mut Batch, rect: Rect, label: &str| {
        log_part("shoulder", rect);
        batch.outline(rect, col(SHOULDER_LINE), 0.0, hl);
        let px = BsText::Shoulder.px(s);
        let w = r.measure(label, px, f32::MAX, Weight::Bold);
        put(gl, r, batch, s, Line::new(BsText::Shoulder, label, rect.x + (rect.w - w) / 2.0, centred(rect.y + rect.h / 2.0, px), rect.w, TEXT_SOFT).in_part(rect));
    };
    shoulder(gl, r, batch, g.lb, "LB");
    let lit = st.big_tab();
    let px = BsText::Tab.px(s);
    let spacing = 2.0 * s;
    let mut x = g.tabs_x;
    for &tab in st.big_tabs() {
        let label = match tab {
            BigTab::Manga => "MANGA",
            BigTab::Anime => "ANIME",
            BigTab::Novels => "NOVELS",
            BigTab::Updates => "UPDATES",
            BigTab::Browse => "BROWSE",
        };
        let tw = r.measure_spaced(label, px, spacing, Weight::Regular) + spacing;
        let on = lit == Some(tab);
        let bx = Rect::new(x, cy - 33.0 * s, tw + 8.0 * s, 66.0 * s);
        put(gl, r, batch, s, Line::new(BsText::Tab, label, x + 4.0 * s, 55.0 * s, tw + 2.0 * s, if on { TEXT } else { TAB_OFF }).spaced(spacing).bold(false).in_part(bx));
        if on {
            let u = Rect::new(x, 69.0 * s, tw + 8.0 * s, g.underline_h);
            log_part("tab_underline", u);
            batch.rect(u, col(ACCENT), 0.0);
        }
        x += tw + 8.0 * s + g.tab_gap;
    }
    let rb = Rect::new(x - g.tab_gap + 16.0 * s, g.lb.y, g.lb.w, g.lb.h);
    shoulder(gl, r, batch, rb, "RB");
    // Status, from the right edge inwards: battery and its number, Wi-Fi, the clock.
    let sp = BsText::Status.px(s);
    let gap = 16.0 * s;
    let mut right = g.status_right;
    if let Some(level) = st.big.status.battery {
        let label = format!("{level}%");
        let w = r.measure(&label, sp, f32::MAX, Weight::Regular);
        let cell = Rect::new(right - w - 2.0, cy - 20.0 * s, w + 2.0, 40.0 * s);
        put(gl, r, batch, s, Line::new(BsText::Status, &label, right - w, centred(cy, sp) - 1.0 * s, w + 2.0, TEXT_SOFT).in_part(cell));
        right -= w + gap;
        let icon = Rect::new(right - 34.0 * s, cy - 15.0 * s, 34.0 * s, 30.0 * s);
        log_part("status_icon", icon);
        battery_icon(batch, s, icon.x, cy, level, TEXT_SOFT);
        right = icon.x - gap;
    }
    if let Some(on) = st.big.status.wifi {
        let icon = Rect::new(right - 34.0 * s, cy - 15.0 * s, 34.0 * s, 30.0 * s);
        log_part("status_icon", icon);
        wifi_icon(batch, s, icon.x, cy, on, if on { TEXT_SOFT } else { TAB_OFF });
        right = icon.x - gap;
    }
    let clock = manga_core::ui::clock_hms(st.clock_ms as i64, st.tz_offset_ms);
    let clock = &clock[..5];
    let w = r.measure(clock, sp, f32::MAX, Weight::Regular);
    let cell = Rect::new(right - w - 2.0, cy - 20.0 * s, w + 2.0, 40.0 * s);
    put(gl, r, batch, s, Line::new(BsText::Status, clock, right - w, centred(cy, sp) - 1.0 * s, w + 2.0, TEXT_SOFT).in_part(cell));
}

/// One hint: a ring with its button's mark, then what the button does. Returns where the
/// next group may start (before the gap between groups).
fn hint(gl: &Gl, r: &mut Renderer, batch: &mut Batch, g: &HintsGeom, s: f32, x: f32, cy: f32, button: PadButton, word: &str, limit: f32) -> Option<f32> {
    let (hp, kp) = (BsText::Hint.px(s), BsText::HintKey.px(s));
    let ww = r.measure(word, hp, f32::MAX, Weight::Regular);
    let mark = match button {
        PadButton::A => Some("A"),
        PadButton::B => Some("B"),
        PadButton::X => Some("X"),
        PadButton::Y => Some("Y"),
        PadButton::LB => Some("LB"),
        PadButton::RB => Some("RB"),
        PadButton::LT => Some("LT"),
        PadButton::RT => Some("RT"),
        _ => None,
    };
    let two = matches!(button, PadButton::LB | PadButton::RB | PadButton::LT | PadButton::RT);
    // Shoulder and trigger marks are small boxes, the others rings.
    let mw = if two { r.measure(mark.unwrap_or(""), kp, f32::MAX, Weight::Bold) + 20.0 * s } else { g.ring };
    if x + mw + g.inner_gap + ww > limit {
        return None;
    }
    let ring = Rect::new(x, cy - g.ring / 2.0, mw, g.ring);
    log_part("hint_ring", ring);
    if two {
        batch.outline(ring, col(HINT_RING), 0.0, 2.0 * s);
    } else {
        batch.outline_raw(ring, col(HINT_RING), g.ring / 2.0, 2.0 * s);
    }
    let (mx, my) = (ring.x + ring.w / 2.0, cy);
    match (mark, button) {
        (Some(m), _) => {
            let w = r.measure(m, kp, f32::MAX, Weight::Bold);
            put(gl, r, batch, s, Line::new(BsText::HintKey, m, mx - w / 2.0, centred(my, kp), ring.w, TEXT).in_part(ring));
        }
        (None, PadButton::Menu) => {
            for k in [-6.0, 0.0, 6.0] {
                batch.rect(Rect::new(mx - 8.0 * s, my + k * s - 1.0 * s, 16.0 * s, 2.5 * s), col(TEXT), 0.0);
            }
        }
        (None, PadButton::View) => {
            batch.outline(Rect::new(mx - 9.0 * s, my - 5.0 * s, 12.0 * s, 12.0 * s), col(TEXT), 0.0, 2.0 * s);
            batch.outline(Rect::new(mx - 3.0 * s, my - 8.0 * s, 12.0 * s, 12.0 * s), col(TEXT), 0.0, 2.0 * s);
        }
        _ => {
            batch.rect(Rect::new(mx - 8.0 * s, my - 1.25 * s, 16.0 * s, 2.5 * s), col(TEXT), 0.0);
            batch.rect(Rect::new(mx - 1.25 * s, my - 8.0 * s, 2.5 * s, 16.0 * s), col(TEXT), 0.0);
        }
    }
    let wx = ring.x + ring.w + g.inner_gap;
    let cell = Rect::new(wx, cy - 20.0 * s, ww + 2.0, 40.0 * s);
    put(gl, r, batch, s, Line::new(BsText::Hint, word, wx, centred(cy, hp), ww + 2.0, TEXT_SOFT).in_part(cell));
    Some(wx + ww)
}

/// The hints strip along the foot: what each button does on this page or layer.
pub(crate) fn hints(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    hints_list(gl, r, batch, st, &st.big_hints());
}

/// The hints strip with the given buttons.
pub(crate) fn hints_list(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, list: &[(PadButton, &'static str)]) {
    let s = st.bs_scale();
    let g = hints_geom(st.window_w(), st.height);
    log_part("hints_strip", g.strip);
    batch.rect(g.strip, col(BG), 0.0);
    batch.rect(Rect::new(0.0, g.strip.y, g.strip.w, hairline(s)), col(LINE), 0.0);
    let cy = g.strip.y + g.strip.h / 2.0;
    let mut x = g.left;
    for &(button, word) in list {
        match hint(gl, r, batch, &g, s, x, cy, button, word, g.strip.w - g.left) {
            Some(end) => x = end + g.group_gap,
            None => break,
        }
    }
}

/// Renders a boolean square QR code matrix inside `area` with a crisp white quiet zone and
/// horizontal run-merged black modules (no hairline gaps between neighboring dark cells).
pub(crate) fn draw_qr_matrix(batch: &mut Batch, area: Rect, size: usize, dark: &[bool]) {
    let outer = snap(area);
    batch.rect(outer, Rgba::hex(0xFFFFFF), 0.0);
    if size == 0 || dark.len() < size * size {
        return;
    }
    let quiet = 4usize;
    let total = size + 2 * quiet;
    let cell = (outer.w.min(outer.h) / total as f32).floor().max(1.0);
    let qr_px = size as f32 * cell;
    let ox = (outer.x + (outer.w - qr_px) * 0.5).floor();
    let oy = (outer.y + (outer.h - qr_px) * 0.5).floor();
    let black = Rgba::hex(0x000000);
    for row in 0..size {
        let base = row * size;
        let y = oy + row as f32 * cell;
        let mut col_idx = 0;
        while col_idx < size {
            if !dark[base + col_idx] {
                col_idx += 1;
                continue;
            }
            let start = col_idx;
            while col_idx < size && dark[base + col_idx] {
                col_idx += 1;
            }
            let run = (col_idx - start) as f32;
            batch.rect(Rect::new(ox + start as f32 * cell, y, run * cell, cell), black, 0.0);
        }
    }
}

/// Big-screen LAN QR pairing overlay: displays the Wi-Fi pairing QR code, manual code fallback,
/// live transfer state, and Cancel / Open Library button.
pub(crate) fn draw_lan_qr_layer(gl: &Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::LanQrPhase;
    let Some(q) = st.lan_qr.clone() else { return };
    let _ = st.big_focus_target();
    let g = lan_qr_geom(st.window_w(), st.height);
    let s = st.bs_scale();
    let hl = hairline(s);
    let panel = snap(g.panel);
    batch.rect(panel, col(BG), 0.0);
    batch.outline(panel, col(ACCENT), 0.0, g.border);

    if q.qr_size > 0 && q.qr_modules.len() >= q.qr_size * q.qr_size {
        draw_qr_matrix(batch, g.qr_box, q.qr_size, &q.qr_modules);
    } else {
        let box_r = snap(g.qr_box);
        batch.rect(box_r, col(BAR_BACK), 0.0);
        batch.outline(box_r, col(TILE_LINE), 0.0, hl);
    }

    let head_rect = Rect::new(g.info_x, g.head_y, g.info_w, g.head_line_y - g.head_y);
    let head_px = BsText::MenuHead.px(s);
    put(
        gl,
        r,
        batch,
        s,
        Line::new(BsText::MenuHead, st.tr("Import (show QR and code)"), g.info_x, g.head_y + head_px * 0.93, g.info_w, TEXT).in_part(head_rect),
    );
    batch.rect(Rect::new(g.info_x, g.head_line_y, g.info_w, hl), col(TILE_LINE), 0.0);

    let steps_area = Rect::new(g.info_x, g.body_y, g.info_w, (g.code_y - 34.0 * s - g.body_y).max(40.0 * s));
    let steps_text = format!(
        "{}\n{}\n{}",
        st.tr("1. Connect both devices to the same Wi-Fi."),
        st.tr("2. Open Settings -> Data and storage -> Wi-Fi transfer on the other device."),
        st.tr("3. Tap Export with QR to scan, or Export with Code to type the code below.")
    );
    wrapped_words(gl, r, batch, st, steps_area, &steps_text);

    if !q.manual_code.is_empty() {
        let lbl_rect = Rect::new(g.info_x, g.code_y - 24.0 * s, g.info_w, 22.0 * s);
        let lpx = BsText::RowSub.px(s);
        put(
            gl,
            r,
            batch,
            s,
            Line::new(BsText::RowSub, st.tr("Code"), g.info_x, centred(lbl_rect.y + lbl_rect.h / 2.0, lpx), g.info_w, GREY).in_part(lbl_rect),
        );
        let code_rect = Rect::new(g.info_x, g.code_y, g.info_w, 34.0 * s);
        let cpx = BsText::RowEnd.px(s);
        put(
            gl,
            r,
            batch,
            s,
            Line::new(BsText::RowEnd, &q.manual_code, g.info_x, centred(code_rect.y + code_rect.h / 2.0, cpx), g.info_w, ACCENT).in_part(code_rect),
        );
    }

    let status_txt: String = match &q.phase {
        LanQrPhase::Starting => st.tr("Starting local pairing server...").into(),
        LanQrPhase::Waiting => st.tr("Waiting for the other device on Wi-Fi...").into(),
        LanQrPhase::Done { titles, history, installing, .. } => {
            if *installing > 0 {
                format!("Imported {titles} titles · {history} history · installing {installing} extensions")
            } else {
                format!("Imported {titles} titles and {history} history entries")
            }
        }
        LanQrPhase::Error(e) => e.clone(),
        LanQrPhase::Setup { .. } => st.tr("Open Sync & cache → Scan setup QR on your phone").into(),
    };
    let status_color = match &q.phase {
        LanQrPhase::Error(_) => 0xFF6B6B,
        LanQrPhase::Done { .. } => ACCENT,
        _ => GREY,
    };
    let st_rect = Rect::new(g.info_x, g.status_y, g.info_w, 28.0 * s);
    let spx = BsText::RowSub.px(s);
    put(
        gl,
        r,
        batch,
        s,
        Line::new(BsText::RowSub, &status_txt, g.info_x, centred(st_rect.y + st_rect.h / 2.0, spx), g.info_w, status_color).in_part(st_rect),
    );

    let btn_label = match &q.phase {
        LanQrPhase::Done { .. } => st.tr("Open Library"),
        LanQrPhase::Setup { .. } => st.tr("Done"),
        _ => st.tr("Cancel"),
    };
    let focused = st
        .big_focus_rect()
        .is_some_and(|f| (f.x - g.button.x).abs() < 1.0 && (f.y - g.button.y).abs() < 1.0);
    big_button(gl, r, batch, st, g.button, btn_label, focused);
}
