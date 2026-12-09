//! Finds the parts of a drawn page in its instance list. Everything here reads what the app drew
//! (shapes, letters, pictures and their places) and changes nothing.
use manga_draw::batch::{Instance, KIND_IMAGE};

/// What one rendered state offers the detectors (all lengths in dp).
pub struct Geo {
    pub d: f32,
    pub win_w: f32,
    pub win_h: f32,
    pub header_bottom: f32,
    pub nav: [f32; 4],
    pub side: [f32; 4],
    pub modal: Option<[f32; 4]>,
    pub desktop: bool,
    pub classic: bool,
    pub floating_bar: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Sh {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rad: f32,
    pub bw: f32,
    pub kind: i32,
    pub a: f32,
    pub col: [f32; 3],
    pub idx: usize,
}

impl Sh {
    pub fn r(&self) -> f32 { self.x + self.w }
    pub fn b(&self) -> f32 { self.y + self.h }
    pub fn cx(&self) -> f32 { self.x + self.w * 0.5 }
    pub fn cy(&self) -> f32 { self.y + self.h * 0.5 }
    pub fn inside(&self, o: &[f32; 4], slack: f32) -> bool {
        self.x >= o[0] - slack && self.y >= o[1] - slack && self.r() <= o[0] + o[2] + slack && self.b() <= o[1] + o[3] + slack
    }
    pub fn rect(&self) -> [f32; 4] { [self.x, self.y, self.w, self.h] }
}

pub fn shapes(inst: &[Instance], d: f32) -> Vec<Sh> {
    let raw: Vec<Sh> = inst.iter().enumerate().map(|(idx, i)| {
        let a = if i.params[3] == KIND_IMAGE { i.color[0] } else { i.color[3] };
        // Premultiplied colour: undo the alpha to read the hue.
        let u = if a > 0.01 { 1.0 / a } else { 1.0 };
        Sh { x: i.rect[0] / d, y: i.rect[1] / d, w: i.rect[2] / d, h: i.rect[3] / d, rad: i.params[0] / d, bw: i.params[1] / d, kind: i.params[3] as i32, a, col: [i.color[0] * u, i.color[1] * u, i.color[2] * u], idx }
    }).collect();
    // Icons are drawn as runs of tiny dots: gather each run into one piece (kind 9).
    let dot = |s: &Sh| s.kind == 0 && s.bw == 0.0 && s.w <= 3.4 && s.h <= 3.4 && s.rad > 0.0;
    let mut out: Vec<Sh> = Vec::new();
    for s in raw {
        if dot(&s) {
            if let Some(last) = out.last_mut() {
                if last.kind == 9 && last.idx + 400 > s.idx && s.x <= last.r() + 3.6 && s.x + s.w >= last.x - 3.6 && s.y <= last.b() + 3.6 && s.y + s.h >= last.y - 3.6 {
                    let (x0, y0, x1, y1) = (last.x.min(s.x), last.y.min(s.y), last.r().max(s.r()), last.b().max(s.b()));
                    last.x = x0; last.y = y0; last.w = x1 - x0; last.h = y1 - y0;
                    continue;
                }
            }
            out.push(Sh { kind: 9, rad: 0.0, ..s });
        } else {
            out.push(s);
        }
    }
    out
}

/// A line of letters: its box, the height of its letters (about the text size), and how many letters.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub n: usize,
    pub em: f32,
    pub a: f32,
}

impl Line {
    pub fn b(&self) -> f32 { self.y + self.h }
    pub fn r(&self) -> f32 { self.x + self.w }
    pub fn cy(&self) -> f32 { self.y + self.h * 0.5 }
    pub fn rect(&self) -> [f32; 4] { [self.x, self.y, self.w, self.h] }
}

/// Letters gathered into lines: same height band, no gap wider than `gap` dp.
pub fn lines(sh: &[Sh], gap: f32) -> Vec<Line> {
    let mut gl: Vec<&Sh> = sh.iter().filter(|s| s.kind == 2 && s.w > 0.2 && s.h > 0.2).collect();
    gl.sort_by(|a, b| a.cy().total_cmp(&b.cy()).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<Line> = Vec::new();
    // Letters are drawn in reading order, so sort within a band by x.
    let mut i = 0;
    while i < gl.len() {
        let band = gl[i].cy();
        let tol = (gl[i].h * 0.45).max(2.0);
        let mut j = i;
        while j < gl.len() && (gl[j].cy() - band).abs() <= tol.max(gl[j].h * 0.2) { j += 1; }
        let mut row: Vec<&Sh> = gl[i..j].to_vec();
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut cur: Option<Line> = None;
        for g in row {
            match cur.as_mut() {
                Some(l) if g.x - l.r() <= gap => {
                    let (x0, y0) = (l.x.min(g.x), l.y.min(g.y));
                    let (x1, y1) = (l.r().max(g.r()), (l.y + l.h).max(g.b()));
                    l.x = x0; l.y = y0; l.w = x1 - x0; l.h = y1 - y0; l.n += 1; l.em = l.em.max(g.h); l.a = l.a.max(g.a);
                }
                _ => {
                    if let Some(l) = cur.take() { out.push(l); }
                    cur = Some(Line { x: g.x, y: g.y, w: g.w, h: g.h, n: 1, em: g.h, a: g.a });
                }
            }
        }
        if let Some(l) = cur { out.push(l); }
        i = j;
    }
    out
}

/// One thing found: which part, which kind of it, where, and its key distances (dp).
#[derive(Clone, Debug)]
pub struct Found {
    pub part: &'static str,
    pub variant: String,
    pub rect: [f32; 4],
    pub nums: Vec<(&'static str, f32)>,
    /// Guide lines to draw over the crop: (vertical?, position in dp on the page).
    pub guides: Vec<(bool, f32)>,
}

fn f(part: &'static str, variant: impl Into<String>, rect: [f32; 4], nums: Vec<(&'static str, f32)>, guides: Vec<(bool, f32)>) -> Found {
    Found { part, variant: variant.into(), rect, nums, guides }
}

fn r1(v: f32) -> f32 { (v * 10.0).round() / 10.0 }

fn is_accent(c: [f32; 3]) -> bool { c[2] > 0.7 && c[2] > c[0] + 0.3 }
fn is_red(c: [f32; 3]) -> bool { c[0] > 0.7 && c[1] < 0.45 && c[2] < 0.45 }
fn is_green(c: [f32; 3]) -> bool { c[1] > 0.6 && c[0] < 0.45 && c[2] < 0.55 }

/// Cards: big opaque rounded (or, in Classic, square) panels that hold rows.
pub fn cards(sh: &[Sh], g: &Geo) -> Vec<Sh> {
    sh.iter().filter(|s| {
        s.kind == 0 && s.bw == 0.0 && s.a >= 0.9 && s.w >= (g.win_w * 0.5).min(260.0) && s.h >= 52.0 && s.h < g.win_h * 0.95
            && !(s.x <= 1.0 && s.w >= g.win_w - 2.0) && s.x >= 1.0
            && (s.rad < s.h * 0.5 - 1.0 || g.classic)
            && !(s.h > g.win_h * 0.6 && s.w > g.win_w * 0.9 && s.y + s.h >= g.win_h - 20.0)
    }).copied().collect()
}

/// A row of a card: from one divider to the next.
pub struct Row {
    pub card: Sh,
    pub y: f32,
    pub h: f32,
    pub index: usize,
    pub count: usize,
}

pub fn rows(sh: &[Sh], card: &Sh) -> Vec<Row> {
    let mut divs: Vec<&Sh> = sh.iter().filter(|s| s.kind == 0 && s.bw == 0.0 && s.h <= 2.0 && s.w >= 24.0 && s.x >= card.x - 0.5 && s.r() <= card.r() + 0.5 && s.y > card.y + 8.0 && s.b() < card.b() - 8.0 && s.w < card.w).collect();
    divs.sort_by(|a, b| a.y.total_cmp(&b.y));
    divs.dedup_by(|a, b| (a.y - b.y).abs() < 1.0);
    let mut edges = vec![card.y];
    edges.extend(divs.iter().map(|s| s.cy()));
    edges.push(card.b());
    let n = edges.len() - 1;
    (0..n).map(|i| Row { card: *card, y: edges[i], h: edges[i + 1] - edges[i], index: i, count: n }).filter(|r| r.h >= 30.0).collect()
}

/// The pieces of a row that are ink (not the card, not its dividers, not a whole-row highlight).
fn row_ink<'a>(sh: &'a [Sh], row: &Row) -> Vec<&'a Sh> {
    sh.iter().filter(|s| {
        s.cy() >= row.y + 1.0 && s.cy() <= row.y + row.h - 1.0 && s.x >= row.card.x && s.r() <= row.card.r() + 0.5 && s.idx > row.card.idx
            && !(s.kind == 0 && ((s.h <= 2.0 && s.w >= 24.0) || s.w >= row.card.w * 0.8 || s.h >= row.h * 0.9))
            && s.a > 0.05 && s.w > 0.0
    }).collect()
}

fn trailing_kind(ink: &[&Sh], lines: &[Line], text_end_hint: f32, card_cx: f32) -> String {
    let mut kinds: Vec<&str> = Vec::new();
    let nonglyph: Vec<&&Sh> = ink.iter().filter(|s| s.kind != 2 && s.cx() > card_cx - 20.0 + (text_end_hint - card_cx).max(0.0) * 0.0).collect();
    let right: Vec<&&Sh> = nonglyph.iter().filter(|s| s.cx() > card_cx).copied().collect();
    if right.iter().any(|s| s.w >= 36.0 && s.w <= 72.0 && s.h >= 22.0 && s.h <= 36.0 && s.rad >= s.h * 0.4) { kinds.push("switch"); }
    let button = right.iter().find(|s| s.h >= 26.0 && s.h <= 46.0 && s.w >= 48.0 && s.w <= 200.0 && lines.iter().any(|l| l.x >= s.x && l.r() <= s.r() && l.y >= s.y && l.y + l.h <= s.b()));
    if button.is_some() { kinds.push("text button"); }
    if lines.iter().any(|l| l.x > card_cx && button.is_none_or(|b| !(l.x >= b.x && l.r() <= b.r()))) { kinds.push("value"); }
    let small: Vec<&&&Sh> = right.iter().filter(|s| s.w <= 6.0 && s.h <= 6.0).collect();
    let icons: Vec<&&Sh> = right.iter().filter(|s| s.kind == 9 || s.kind == 1).copied().collect();
    if small.len() >= 3 && small.windows(2).all(|w| (w[0].cx() - w[1].cx()).abs() < 2.0 || (w[0].cy() - w[1].cy()).abs() < 2.0) { kinds.push("three dots"); }
    else if icons.iter().any(|s| s.w <= 16.0 && s.h <= 22.0 && s.cx() > card_cx + 40.0) { kinds.push("chevron"); }
    else if icons.iter().any(|s| s.w > 16.0 && s.w <= 40.0 && s.cx() > card_cx + 40.0) { kinds.push("icon"); }
    if right.iter().any(|s| s.w >= 18.0 && s.w <= 30.0 && s.h >= 18.0 && s.h <= 30.0 && s.rad >= 8.0 && s.kind == 0 && !is_green(s.col)) { kinds.push("tick/mark"); }
    if kinds.is_empty() { "none".into() } else { kinds.join("+") }
}

pub fn list_rows(sh: &[Sh], g: &Geo, card: &Sh) -> Vec<Found> {
    let all_lines = lines(sh, 14.0);
    let mut out = Vec::new();
    for row in rows(sh, card) {
        let ink = row_ink(sh, &row);
        if ink.is_empty() { continue; }
        let in_row: Vec<Line> = all_lines.iter().filter(|l| l.cy() >= row.y && l.cy() <= row.y + row.h && l.x >= card.x && l.r() <= card.r() + 1.0).copied().collect();
        if in_row.is_empty() { continue; }
        let left_lines: Vec<&Line> = in_row.iter().filter(|l| l.x < card.cx()).collect();
        let text_left = in_row.iter().map(|l| l.x).fold(f32::MAX, f32::min);
        let first_ink = ink.iter().map(|s| s.x).fold(f32::MAX, f32::min);
        let last_ink = ink.iter().map(|s| s.r()).fold(f32::MIN, f32::max);
        let non_glyph_left: Vec<&&Sh> = ink.iter().filter(|s| s.kind != 2 && s.r() <= text_left + 0.5).collect();
        let lead = if non_glyph_left.iter().any(|s| s.kind == 1 || s.w >= 40.0) { "lead cover" } else if non_glyph_left.is_empty() { "no lead" } else { "lead icon" };
        let nlines = {
            let mut ys: Vec<f32> = left_lines.iter().map(|l| l.cy()).collect();
            ys.sort_by(f32::total_cmp);
            ys.dedup_by(|a, b| (*a - *b).abs() < 6.0);
            ys.len().max(1)
        };
        let trail = trailing_kind(&ink, &in_row, text_left, card.cx());
        let first = left_lines.iter().map(|l| l.cy()).fold(f32::MAX, f32::min);
        let wrapped = if left_lines.is_empty() { 0.0 } else { first - row.y };
        let em = left_lines.iter().map(|l| l.em).fold(0.0, f32::max);
        let rect = [card.x, row.y, card.w, row.h];
        out.push(f("row", format!("{nlines}-line | {lead} | trail {trail}"), rect, vec![
            ("height", r1(row.h)),
            ("first ink in from card", r1(first_ink - card.x)),
            ("text in from card", r1(text_left - card.x)),
            ("trailing ink in from card", r1(card.r() - last_ink)),
            ("1st line centre from row top", r1(wrapped)),
            ("letter height", r1(em)),
            ("position in card (0=first)", row.index as f32),
        ], vec![(true, card.x + 16.0), (true, text_left), (true, card.r() - 16.0), (false, row.y), (false, row.y + row.h)]));
        let _ = g;
    }
    out
}

/// Dividers: each rule inside a card, with its left and right stops from the card's edges.
pub fn dividers(sh: &[Sh], card: &Sh) -> Vec<Found> {
    let mut out = Vec::new();
    let mut divs: Vec<&Sh> = sh.iter().filter(|s| s.kind == 0 && s.bw == 0.0 && s.h <= 2.0 && s.w >= 24.0 && s.x >= card.x - 0.5 && s.r() <= card.r() + 0.5 && s.y > card.y + 8.0 && s.b() < card.b() - 8.0 && s.w < card.w).collect();
    divs.sort_by(|a, b| a.y.total_cmp(&b.y));
    divs.dedup_by(|a, b| (a.y - b.y).abs() < 1.0);
    let ls = lines(sh, 14.0);
    for s in divs {
        let text = ls.iter().filter(|l| l.cy() > s.y && l.cy() < s.y + 40.0 && l.x >= card.x).map(|l| l.x).fold(f32::MAX, f32::min);
        let rect = [card.x, s.y - 14.0, card.w, 28.0];
        out.push(f("divider", "rule in card", rect, vec![("thickness", r1(s.h)), ("starts in from card", r1(s.x - card.x)), ("ends in from card", r1(card.r() - s.r())), ("starts vs text below", if text < f32::MAX { r1(s.x - text) } else { f32::NAN })], vec![(true, s.x), (true, s.r()), (false, s.cy())]));
    }
    out
}

pub fn card_found(c: &Sh, g: &Geo, nrows: usize) -> Found {
    f("card", format!("{nrows} row{}", if nrows == 1 { "" } else { "s" }), c.rect(), vec![
        ("height", r1(c.h)), ("radius", r1(c.rad)), ("left from screen edge", r1(c.x)), ("right from screen edge", r1(g.win_w - c.r())),
        ("radius / height", r1(c.rad / c.h)),
    ], vec![(true, c.x), (true, c.r()), (false, c.y), (false, c.b())])
}

/// Section labels: a line of small words that sits just above a card, outside it.
pub fn labels(sh: &[Sh], cards: &[Sh]) -> Vec<Found> {
    let ls = lines(sh, 20.0);
    let mut out = Vec::new();
    for l in &ls {
        let Some(c) = cards.iter().filter(|c| c.y > l.y + l.h && c.y - (l.y + l.h) < 34.0 && l.x >= c.x - 4.0 && l.x < c.x + 48.0 && l.r() <= c.r()).min_by(|a, b| a.y.total_cmp(&b.y)) else { continue };
        if l.h > 24.0 || l.a < 0.3 { continue; }
        out.push(f("section label", "above a card", [c.x - 4.0, l.y - 6.0, c.w + 8.0, c.y - l.y + 20.0], vec![("letter height", r1(l.h)), ("in from card left", r1(l.x - c.x)), ("bottom to card top", r1(c.y - (l.y + l.h))), ("top of card to label centre", r1(c.y - l.cy()))], vec![(true, c.x), (false, l.cy()), (false, c.y)]));
    }
    out
}

/// Pill-shaped buttons with words in them.
pub fn buttons(sh: &[Sh], g: &Geo) -> Vec<Found> {
    let ls = lines(sh, 12.0);
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| (s.kind == 0 || s.kind == 4) && s.bw == 0.0 && s.h >= 26.0 && s.h <= 56.0 && s.w >= 52.0 && s.w <= g.win_w - 8.0 && (s.rad >= s.h * 0.4 || g.classic) && s.a > 0.04) {
        let Some(l) = ls.iter().find(|l| l.x >= s.x && l.r() <= s.r() && l.y >= s.y - 1.0 && l.y + l.h <= s.b() + 1.0 && l.n >= 2) else { continue };
        if (l.cy() - s.cy()).abs() > s.h * 0.3 { continue; }
        // Skip the tab bar's own pieces and header capsules: they are other parts.
        if s.cy() < g.header_bottom && s.kind == 4 { continue; }
        let tone = if s.kind == 4 { "glass" } else if is_red(s.col) && s.a > 0.5 { "filled red" } else if is_accent(s.col) && s.a > 0.5 { "filled accent" } else if s.col[0] > 0.8 && s.col[1] > 0.8 && s.col[2] > 0.8 { "light" } else if s.a < 0.5 { "tinted/see-through" } else { "plain grey" };
        let ink = if is_red(l.a_col(sh)) { "red words" } else { "words" };
        out.push(f("button", format!("{tone}, {ink} ({}x{})", s.w.round(), s.h.round()), [s.x - 4.0, s.y - 4.0, s.w + 8.0, s.h + 8.0], vec![("height", r1(s.h)), ("width", r1(s.w)), ("radius / height", r1(s.rad / s.h)), ("words in from left", r1(l.x - s.x)), ("words in from right", r1(s.r() - l.r())), ("words above/below centre", r1(l.cy() - s.cy())), ("letter height", r1(l.em))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
    }
    out
}

impl Line {
    fn a_col(&self, sh: &[Sh]) -> [f32; 3] {
        sh.iter().find(|s| s.kind == 2 && (s.cy() - self.cy()).abs() < 2.0 && s.x >= self.x - 0.1 && s.r() <= self.r() + 0.1).map_or([1.0; 3], |s| s.col)
    }
}

/// The header's glass pieces: back button, capsule of icons, text capsule, and the page title.
pub fn header(sh: &[Sh], g: &Geo) -> Vec<Found> {
    let ls = lines(sh, 20.0);
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| (s.kind == 4 || s.kind == 0) && s.bw == 0.0 && s.cy() < g.header_bottom && s.h >= 36.0 && s.h <= 52.0 && s.w >= 36.0 && s.w <= 220.0 && s.a > 0.03 && s.y >= 0.0 && s.x < g.win_w - 1.0 && (s.rad >= s.h * 0.45 || g.classic)) {
        // The page's own wash is a wide, low shape; only the controls are this small.
        let words = ls.iter().any(|l| l.x >= s.x && l.r() <= s.r() && l.y >= s.y && l.y + l.h <= s.b());
        let kind = if (s.w - s.h).abs() < 3.0 && s.x < g.win_w * 0.3 { "back / round button" } else if (s.w - s.h).abs() < 3.0 { "round button" } else if words { "text capsule" } else { "icon capsule" };
        out.push(f("header control", kind, [s.x - 6.0, s.y - 6.0, s.w + 12.0, s.h + 12.0], vec![("height", r1(s.h)), ("width", r1(s.w)), ("left from edge", r1(s.x)), ("right from edge", r1(g.win_w - s.r())), ("centre from top", r1(s.cy())), ("radius / height", r1(s.rad / s.h))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
    }
    // The page title: the tallest line of letters in the header band.
    if let Some(l) = ls.iter().filter(|l| l.cy() < g.header_bottom && l.n >= 3).max_by(|a, b| a.em.total_cmp(&b.em)) {
        out.push(f("page title", if l.em > 26.0 { "large title" } else { "title" }, [l.x - 8.0, l.y - 8.0, l.w + 16.0, l.h + 16.0], vec![("letter height", r1(l.em)), ("left from edge", r1(l.x)), ("centre from top", r1(l.cy())), ("header height", r1(g.header_bottom))], vec![(true, l.x), (false, l.cy())]));
    }
    out
}

/// Segmented switches: a 36 dp capsule track with two or three words in it.
pub fn segmented(sh: &[Sh], g: &Geo) -> Vec<Found> {
    let ls = lines(sh, 12.0);
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| (s.kind == 0 || s.kind == 4) && s.bw == 0.0 && (s.h - 36.0).abs() < 4.0 && s.w >= 150.0 && (s.rad >= s.h * 0.4 || g.classic)) {
        let inside: Vec<&Line> = ls.iter().filter(|l| l.x >= s.x && l.r() <= s.r() && l.cy() > s.y && l.cy() < s.b()).collect();
        if inside.len() >= 2 && inside.len() <= 4 {
            out.push(f("segmented switch", format!("{} segments", inside.len()), [s.x - 8.0, s.y - 8.0, s.w + 16.0, s.h + 16.0], vec![("height", r1(s.h)), ("width", r1(s.w)), ("left from screen", r1(s.x)), ("right from screen", r1(g.win_w - s.r())), ("radius / height", r1(s.rad / s.h)), ("letter height", r1(inside[0].em))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
        }
    }
    out
}

/// Switches: a track about 64 by 28 with a knob and no words.
pub fn switches(sh: &[Sh]) -> Vec<Found> {
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| s.kind == 0 && s.bw == 0.0 && s.w >= 40.0 && s.w <= 72.0 && s.h >= 22.0 && s.h <= 34.0 && s.w / s.h > 1.7 && s.a > 0.3) {
        let on = is_green(s.col) || is_accent(s.col);
        out.push(f("switch", if on { "on" } else { "off" }, [s.x - 12.0, s.y - 12.0, s.w + 24.0, s.h + 24.0], vec![("width", r1(s.w)), ("height", r1(s.h)), ("radius / height", r1(s.rad / s.h))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
    }
    out
}

/// Round ticks (24 dp discs with a drawn tick) and square boxes with a tick.
pub fn ticks(sh: &[Sh]) -> Vec<Found> {
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| s.kind == 0 && s.bw == 0.0 && s.w >= 16.0 && s.w <= 30.0 && (s.w - s.h).abs() < 1.0 && s.a > 0.5 && s.rad >= s.h * 0.3) {
        let dots = sh.iter().filter(|t| t.kind == 9 && t.idx > s.idx && t.idx < s.idx + 400 && t.cx() > s.x && t.cx() < s.r() && t.cy() > s.y && t.cy() < s.b()).count();
        if dots >= 1 {
            out.push(f("tick", if s.rad >= s.h * 0.45 { "round" } else { "rounded square" }, [s.x - 10.0, s.y - 10.0, s.w + 20.0, s.h + 20.0], vec![("size", r1(s.w)), ("radius / size", r1(s.rad / s.w))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
        }
    }
    out
}

/// Cover cards: a picture about two to three as tall as wide, with its band of words.
pub fn covers(sh: &[Sh], inst: &[Instance], d: f32) -> Vec<Found> {
    let ls = lines(sh, 14.0);
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| s.kind == 1 && s.w >= 60.0 && s.h / s.w > 1.2 && s.h / s.w < 1.8) {
        let mask = inst[s.idx].extra[0] / d;
        let below: Vec<&Line> = ls.iter().filter(|l| l.y >= s.b() - 2.0 && l.y < s.b() + 40.0 && l.x >= s.x - 2.0 && l.r() <= s.r() + 6.0).collect();
        let inside: Vec<&Line> = ls.iter().filter(|l| l.x >= s.x && l.r() <= s.r() && l.y >= s.y && l.b() <= s.b()).collect();
        let badge = sh.iter().find(|b| b.idx > s.idx && b.kind == 0 && b.bw == 0.0 && b.w <= 34.0 && b.h <= 24.0 && b.h >= 12.0 && b.x >= s.x && b.r() <= s.r() && b.y >= s.y && b.b() <= s.y + 40.0 && b.idx < s.idx + 40);
        let mut nums = vec![("cover width", r1(s.w)), ("cover height", r1(s.h)), ("height / width", r1(s.h / s.w)), ("corner radius", r1(mask))];
        if let Some(b) = badge { nums.push(("badge in from right", r1(s.r() - b.r()))); nums.push(("badge in from top", r1(b.y - s.y))); nums.push(("badge height", r1(b.h))); }
        if let Some(l) = below.first() { nums.push(("title top below cover", r1(l.y - s.b()))); nums.push(("title letter height", r1(l.em))); }
        let place = if !below.is_empty() { "title under" } else if !inside.is_empty() { "title in cover" } else { "no title" };
        out.push(f("cover card", format!("{place}{}", if badge.is_some() { " + badge" } else { "" }), [s.x - 6.0, s.y - 6.0, s.w + 12.0, s.h + 52.0], nums, vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
    }
    out
}

/// A cover picture at the head of a row (Updates, History): its size and place in the row's card.
pub fn row_thumbs(sh: &[Sh], cards: &[Sh], inst: &[Instance], d: f32) -> Vec<Found> {
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| s.kind == 1 && s.w >= 30.0 && s.w < 80.0) {
        let Some(c) = cards.iter().find(|c| s.x >= c.x && s.r() <= c.r() && s.y >= c.y && s.b() <= c.b()) else { continue };
        out.push(f("list cover", "thumb in a row", [c.x, s.y - 12.0, c.w, s.h + 24.0], vec![("width", r1(s.w)), ("height", r1(s.h)), ("in from card left", r1(s.x - c.x)), ("radius", r1(inst[s.idx].extra[0] / d))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
    }
    out
}

/// Whatever the app reports as open over the page (question box, sheet, menu, panel): by the kind it names.
pub fn modal(g: &Geo, _state: &str, kind: Option<String>) -> Option<Found> {
    let m = g.modal?;
    let k = kind.unwrap_or_default();
    let part = match k.as_str() {
        "History" | "AddonQuestion" | "AddonSource" | "Notice" | "ExtRemove" | "TrackQuestion" | "TrackSignIn" => "question box",
        "TitleMenu" | "CoverMenu" | "ExtMenu" | "Choice" => "menu",
        _ if g.desktop => "panel / popover",
        _ => "bottom sheet",
    };
    Some(f(part, k, [m[0] - 10.0, m[1] - 10.0, m[2] + 20.0, m[3] + 20.0], vec![("width", r1(m[2])), ("height", r1(m[3])), ("left from edge", r1(m[0])), ("right from edge", r1(g.win_w - m[0] - m[2])), ("bottom from edge", r1(g.win_h - m[1] - m[3])), ("top from edge", r1(m[1]))], vec![(true, m[0]), (true, m[0] + m[2]), (false, m[1]), (false, m[1] + m[3])]))
}

pub fn bars(g: &Geo) -> Vec<Found> {
    let mut out = Vec::new();
    let n = g.nav;
    if n[2] > 0.0 && n[3] > 0.0 && !g.desktop {
        out.push(f("tab bar", if g.floating_bar { "floating glass" } else { "flat" }, [n[0] - 8.0, n[1] - 8.0, n[2] + 16.0, n[3] + 16.0], vec![("height", r1(n[3])), ("width", r1(n[2])), ("left from edge", r1(n[0])), ("right from edge", r1(g.win_w - n[0] - n[2])), ("bottom from edge", r1(g.win_h - n[1] - n[3]))], vec![(true, n[0]), (true, n[0] + n[2]), (false, n[1]), (false, n[1] + n[3])]));
    }
    let s = g.side;
    if g.desktop && s[2] > 0.0 && s[3] > 0.0 {
        out.push(f("sidebar", "side panel", [0.0, s[1], s[2] + 8.0, s[3].min(g.win_h)], vec![("width", r1(s[2])), ("height", r1(s[3]))], vec![(true, s[2])]));
    }
    out
}

/// Spinner and progress parts, by shape: a ring of dots, a thin bar with a fill.
pub fn progress(sh: &[Sh]) -> Vec<Found> {
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| s.kind == 0 && s.bw == 0.0 && s.w >= 40.0 && s.h >= 2.0 && s.h <= 6.0 && s.rad >= s.h * 0.4 && s.a > 0.3) {
        out.push(f("progress", "bar", [s.x - 8.0, s.y - 10.0, s.w + 16.0, s.h + 20.0], vec![("width", r1(s.w)), ("height", r1(s.h))], vec![(false, s.y), (false, s.b())]));
    }
    out
}

pub fn fields(sh: &[Sh], g: &Geo) -> Vec<Found> {
    let ls = lines(sh, 12.0);
    let mut out = Vec::new();
    for s in sh.iter().filter(|s| (s.kind == 0 || s.kind == 4 || s.kind == 3) && s.bw == 0.0 && s.h >= 34.0 && s.h <= 54.0 && s.w >= 150.0 && (s.rad >= s.h * 0.4 || g.classic) && s.cy() > g.header_bottom - 60.0) {
        // A field is a low, wide shape with at most one line of words and no other shape inside it.
        let inside = ls.iter().filter(|l| l.x >= s.x && l.r() <= s.r() && l.cy() > s.y && l.cy() < s.b()).count();
        let nested = sh.iter().filter(|t| t.idx > s.idx && t.kind == 0 && t.bw == 0.0 && t.w >= 36.0 && t.h >= 24.0 && t.inside(&s.rect(), 0.5) && t.idx != s.idx).count();
        if inside == 1 && nested == 0 && s.w >= g.win_w * 0.4 {
            out.push(f("text field", format!("{}", if s.kind == 0 { "plain fill" } else { "glass" }), [s.x - 6.0, s.y - 6.0, s.w + 12.0, s.h + 12.0], vec![("height", r1(s.h)), ("width", r1(s.w)), ("radius / height", r1(s.rad / s.h)), ("words in from left", r1(ls.iter().find(|l| l.x >= s.x && l.r() <= s.r() && l.cy() > s.y && l.cy() < s.b()).map_or(0.0, |l| l.x - s.x)))], vec![(true, s.x), (true, s.r()), (false, s.y), (false, s.b())]));
        }
    }
    out
}

pub fn chips(sh: &[Sh], g: &Geo) -> Vec<Found> {
    let ls = lines(sh, 10.0);
    let mut out = Vec::new();
    let mut c: Vec<&Sh> = sh.iter().filter(|s| (s.kind == 0 || s.kind == 4) && s.bw == 0.0 && s.h >= 28.0 && s.h <= 40.0 && s.w >= 40.0 && s.w <= 200.0 && (s.rad >= s.h * 0.4 || g.classic) && s.a > 0.04 && s.cy() > g.header_bottom - 70.0).collect();
    c.retain(|s| ls.iter().any(|l| l.x >= s.x && l.r() <= s.r() && l.cy() > s.y && l.cy() < s.b()) && !sh.iter().any(|t| t.idx != s.idx && t.kind == s.kind && (t.cy() - s.cy()).abs() < 1.0 && t.x > s.x && t.r() < s.r()));
    // A row of chips: three or more of the same height side by side.
    for s in &c {
        let mates = c.iter().filter(|t| (t.cy() - s.cy()).abs() < 1.5 && (t.h - s.h).abs() < 1.0).count();
        if mates >= 3 {
            out.push(f("chip", if mates >= 3 { "in a row" } else { "single" }, [s.x - 6.0, s.y - 6.0, s.w + 12.0, s.h + 12.0], vec![("height", r1(s.h)), ("width", r1(s.w)), ("radius / height", r1(s.rad / s.h))], vec![(false, s.y), (false, s.b())]));
        }
    }
    out
}

pub fn fades(g: &Geo) -> Vec<Found> {
    vec![f("scroll-edge fade", "top of the page", [0.0, 0.0, g.win_w, (g.header_bottom + 40.0).min(g.win_h)], vec![("header height", r1(g.header_bottom))], vec![(false, g.header_bottom)])]
}

