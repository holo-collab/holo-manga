//! Native GPU Light Novel Reader: state, reflowable rich-text layout engine, scroll & paginated
//! modes, exact paragraph/offset anchor preservation, text selection/copy/lookup, HUD & `Aa`
//! typography/theme sheet, and DB progress persistence.
//!
//! Pure layout & interaction logic with zero GPU dependencies so it is shared verbatim across
//! all 5 platforms and unit-tested deterministically.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use super::*;
use crate::novel::{NovelBlock, NovelDocument, TextRun};

// =========================================================================
// Themes
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NovelTheme {
    Light,
    Sepia,
    Dark,
    Amoled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NovelPalette {
    pub bg: u32,
    pub text: u32,
    pub sub: u32,
    pub accent: u32,
    pub quote_bar: u32,
    pub surface: u32,
    pub border: u32,
    pub sel: u32,
    pub is_dark: bool,
}

impl NovelTheme {
    pub const ALL: [NovelTheme; 4] = [
        NovelTheme::Light,
        NovelTheme::Sepia,
        NovelTheme::Dark,
        NovelTheme::Amoled,
    ];

    pub fn key(self) -> &'static str {
        match self {
            NovelTheme::Light => "light",
            NovelTheme::Sepia => "sepia",
            NovelTheme::Dark => "dark",
            NovelTheme::Amoled => "amoled",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NovelTheme::Light => "Light",
            NovelTheme::Sepia => "Sepia",
            NovelTheme::Dark => "Dark",
            NovelTheme::Amoled => "AMOLED",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => NovelTheme::Light,
            "sepia" => NovelTheme::Sepia,
            "amoled" | "black" => NovelTheme::Amoled,
            _ => NovelTheme::Dark,
        }
    }

    pub fn palette(self) -> NovelPalette {
        match self {
            NovelTheme::Light => NovelPalette {
                bg: 0xFAF8F5,
                text: 0x1E1E1E,
                sub: 0x6B665F,
                accent: 0x1D6FA5,
                quote_bar: 0xC8BFA8,
                surface: 0xEFECE6,
                border: 0xDDD6C8,
                sel: 0x2665C4,
                is_dark: false,
            },
            NovelTheme::Sepia => NovelPalette {
                bg: 0xF4ECD8,
                text: 0x3B2F23,
                sub: 0x7A6855,
                accent: 0x9C5A25,
                quote_bar: 0xC5AE87,
                surface: 0xE9DEC5,
                border: 0xD4C3A3,
                sel: 0xA86A2E,
                is_dark: false,
            },
            NovelTheme::Dark => NovelPalette {
                bg: 0x16181D,
                text: 0xDCDFE6,
                sub: 0x8F96A3,
                accent: 0x56B4E9,
                quote_bar: 0x454D5C,
                surface: 0x1F232B,
                border: 0x2F3542,
                sel: 0x337AB7,
                is_dark: true,
            },
            NovelTheme::Amoled => NovelPalette {
                bg: 0x000000,
                text: 0xD8D8D8,
                sub: 0x858585,
                accent: 0x56B4E9,
                quote_bar: 0x383838,
                surface: 0x111111,
                border: 0x262626,
                sel: 0x2B6CB0,
                is_dark: true,
            },
        }
    }
}

// =========================================================================
// Metrics Trait & Layout IR
// =========================================================================

pub trait NovelTextMetrics {
    fn measure(
        &mut self,
        text: &str,
        em_px: f32,
        bold: bool,
        italic: bool,
        code: bool,
        serif: bool,
    ) -> f32;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NovelLayoutKey {
    pub chapter_id: i64,
    pub doc_rev: u64,
    pub width_px_q: u32,
    pub height_px_q: u32,
    pub top_ins_q: u32,
    pub bot_ins_q: u32,
    pub font_serif: bool,
    pub font_size_q: u32,
    pub line_height_q: u32,
    pub margin_q: u32,
    pub para_spacing_q: u32,
    pub paged: bool,
    pub image_sizes_hash: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidSpan {
    pub text: String,
    pub x: f32,
    pub w: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidLine {
    pub y: f32,
    pub h: f32,
    pub em_px: f32,
    pub baseline: f32,
    pub char_start: usize,
    pub char_end: usize,
    pub spans: Vec<LaidSpan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidTableCell {
    pub x: f32,
    pub w: f32,
    pub lines: Vec<LaidLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidTableRow {
    pub y: f32,
    pub h: f32,
    pub is_header: bool,
    pub cells: Vec<LaidTableCell>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LaidBlockKind {
    Text {
        is_heading: bool,
        heading_level: u8,
        is_quote: bool,
        lines: Vec<LaidLine>,
    },
    Divider,
    Image {
        url: String,
        alt: String,
        page_key: String,
        draw_w: f32,
        draw_h: f32,
    },
    Table {
        col_widths: Vec<f32>,
        rows: Vec<LaidTableRow>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidBlock {
    pub block_idx: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: LaidBlockKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NovelPage {
    pub first_block: usize,
    pub first_char: usize,
    pub last_block: usize,
    pub last_char: usize,
    pub y_top: f32,
    pub y_bottom: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NovelLayout {
    pub content_x: f32,
    pub content_w: f32,
    pub top_pad: f32,
    pub bottom_pad: f32,
    pub total_h: f32,
    pub blocks: Vec<LaidBlock>,
    pub pages: Vec<NovelPage>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NovelSelection {
    pub block_idx: usize,
    pub start_char: usize,
    pub end_char: usize,
    pub text: String,
    pub anchor_rect: Rect,
    pub expanded_para: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NovelSheetControl {
    ModeScroll,
    ModePaged,
    Theme(NovelTheme),
    FontSerif,
    FontSans,
    FontSizeMinus,
    FontSizePlus,
    LineHeightMinus,
    LineHeightPlus,
    MarginMinus,
    MarginPlus,
    ParaSpacingMinus,
    ParaSpacingPlus,
    KeepAwake,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NovelHudTop {
    pub bar: Rect,
    pub back: Rect,
    pub chapters: Rect,
    pub tl_btn: Option<Rect>,
    pub title_x: f32,
    pub title_w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NovelHudBot {
    pub bar: Rect,
    pub prev_ch: Rect,
    pub next_ch: Rect,
    pub track: Rect,
    pub aa_btn: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NovelSelPill {
    pub pill: Rect,
    pub copy: Rect,
    pub expand: Rect,
    pub lookup: Rect,
}

// =========================================================================
// State
// =========================================================================

pub struct NovelReaderState {
    pub manga: MangaItem,
    pub chapters: Vec<ChapterItem>,
    pub chapter_idx: usize,
    pub doc: Option<NovelDocument>,
    pub doc_rev: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub hud_visible: bool,
    pub sheet_open: bool,
    pub chapters_open: bool,
    pub chapters_scroll: f32,
    pub has_translation: bool,
    pub showing_translated: bool,
    pub scroll_y: f32,
    pub max_scroll: f32,
    pub scroll_vel: f32,
    /// Overscroll pull distance (px) at the bottom of a chapter in Scroll mode to auto-continue.
    pub pull_next: f32,
    /// Silently prefetched next chapter document so scroll-down auto-continue opens instantaneously.
    pub prefetched_next: Option<(String, NovelDocument)>,
    pub prefetch_requested_url: Option<String>,
    pub page_drag_x: f32,
    pub current_page: usize,
    pub open_at_end: bool,
    pub pending_anchor: Option<(usize, usize)>,
    pub pending_permille: Option<i32>,
    pub image_sizes: HashMap<String, (u32, u32)>,
    pub image_urls: HashMap<String, String>,
    pub requested_images: HashSet<String>,
    pub image_errors: HashSet<String>,
    pub image_sizes_hash: u64,
    pub selection: Option<NovelSelection>,
    pub layout_key: Option<NovelLayoutKey>,
    pub layout: NovelLayout,
    pub last_saved_permille: i32,
    pub progress_dirty: bool,
    pub last_click_ms: u64,
    pub last_click_pos: (f32, f32),
    pub scrubbing: bool,
}

impl NovelReaderState {
    pub fn chapter(&self) -> Option<&ChapterItem> {
        self.chapters.get(self.chapter_idx)
    }

    pub fn chapter_id(&self) -> i64 {
        self.chapter().map(|c| c.id).unwrap_or(0)
    }

    pub fn has_next_chapter(&self) -> bool {
        self.chapter_idx > 0
    }

    pub fn has_prev_chapter(&self) -> bool {
        self.chapter_idx + 1 < self.chapters.len()
    }

    pub fn page_key_for(&self, img_idx: usize) -> String {
        format!("novel:{}:{}:{}", self.manga.source_id, self.chapter_id(), img_idx)
    }

    /// Top-visible `(block_idx, char_offset)` anchor for reflow / mode-switch preservation.
    pub fn current_anchor(&self, paged: bool) -> (usize, usize) {
        if paged {
            if let Some(p) = self.layout.pages.get(self.current_page) {
                return (p.first_block, p.first_char);
            }
        }
        let target_y = self.scroll_y + self.layout.top_pad + 2.0;
        for blk in &self.layout.blocks {
            if blk.y + blk.h < target_y {
                continue;
            }
            if let LaidBlockKind::Text { lines, .. } = &blk.kind {
                for line in lines {
                    if line.y + line.h >= target_y {
                        return (blk.block_idx, line.char_start);
                    }
                }
            }
            return (blk.block_idx, 0);
        }
        self.layout
            .blocks
            .last()
            .map(|b| (b.block_idx, 0))
            .unwrap_or((0, 0))
    }

    /// Maps an anchor `(block_idx, char_offset)` back to `(scroll_y, page_idx)` after reflow.
    pub fn resolve_anchor(&self, anchor: (usize, usize)) -> (f32, usize) {
        let (target_blk, target_ch) = anchor;
        let mut resolved_y = 0.0f32;
        let mut found = false;
        for blk in &self.layout.blocks {
            if blk.block_idx < target_blk {
                continue;
            }
            if blk.block_idx == target_blk {
                if let LaidBlockKind::Text { lines, .. } = &blk.kind {
                    if let Some(line) = lines
                        .iter()
                        .find(|l| l.char_end > target_ch || l.char_start >= target_ch)
                        .or_else(|| lines.last())
                    {
                        resolved_y = (line.y - self.layout.top_pad).max(0.0);
                        found = true;
                        break;
                    }
                }
            }
            resolved_y = (blk.y - self.layout.top_pad).max(0.0);
            found = true;
            break;
        }
        if !found {
            resolved_y = 0.0;
        }
        let page_idx = self
            .layout
            .pages
            .iter()
            .position(|p| {
                (p.last_block > target_blk)
                    || (p.last_block == target_blk && p.last_char >= target_ch)
            })
            .unwrap_or_else(|| self.layout.pages.len().saturating_sub(1));
        (resolved_y.clamp(0.0, self.max_scroll.max(0.0)), page_idx)
    }

    /// Current reading progress in permille (`0..=1000`).
    pub fn permille(&self, paged: bool) -> i32 {
        if paged {
            let n = self.layout.pages.len();
            if n <= 1 {
                return 1000;
            }
            let cur = self.current_page.min(n - 1);
            return ((cur as f32 / (n - 1) as f32) * 1000.0)
                .round()
                .clamp(0.0, 1000.0) as i32;
        }
        if self.max_scroll <= 1.0 {
            return if self.doc.is_some() { 1000 } else { 0 };
        }
        ((self.scroll_y / self.max_scroll) * 1000.0)
            .round()
            .clamp(0.0, 1000.0) as i32
    }

    pub fn is_at_chapter_end(&self, paged: bool) -> bool {
        if paged {
            let n = self.layout.pages.len();
            n > 0 && self.current_page + 1 >= n
        } else {
            self.doc.is_some() && self.scroll_y >= self.max_scroll - 2.0
        }
    }

    pub fn progress_label(&self, paged: bool) -> String {
        if paged && !self.layout.pages.is_empty() {
            format!(
                "{} / {}",
                (self.current_page + 1).min(self.layout.pages.len()),
                self.layout.pages.len()
            )
        } else {
            let pct = (self.permille(paged) as f32 / 10.0).round() as i32;
            format!("{pct}%")
        }
    }

    pub fn recompute_image_sizes_hash(&mut self) {
        let mut keys: Vec<&String> = self.image_sizes.keys().collect();
        keys.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for k in keys {
            k.hash(&mut h);
            if let Some(&(w, ht)) = self.image_sizes.get(k) {
                w.hash(&mut h);
                ht.hash(&mut h);
            }
        }
        self.image_sizes_hash = h.finish();
    }
}

// =========================================================================
// Reflowable Rich-Text Layout Engine
// =========================================================================

fn hash_str_slice_len(runs: &[TextRun]) -> String {
    let mut s = String::new();
    for r in runs {
        s.push_str(&r.text);
    }
    s
}

#[derive(Clone)]
struct Token {
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
    char_start: usize,
    char_end: usize,
    is_ws: bool,
    is_nl: bool,
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

fn tokenize_runs(runs: &[TextRun]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut char_pos = 0usize;
    for run in runs {
        let mut chars = run.text.char_indices().peekable();
        while let Some((start_b, ch)) = chars.next() {
            if ch == '\r' {
                char_pos += 1;
                continue;
            }
            if ch == '\n' {
                tokens.push(Token {
                    text: String::new(),
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                    strike: run.strike,
                    code: run.code,
                    char_start: char_pos,
                    char_end: char_pos + 1,
                    is_ws: true,
                    is_nl: true,
                });
                char_pos += 1;
                continue;
            }
            if ch.is_whitespace() {
                let mut end_b = start_b + ch.len_utf8();
                let tok_start = char_pos;
                char_pos += 1;
                while let Some(&(nb, nch)) = chars.peek() {
                    if nch == '\n' || nch == '\r' || !nch.is_whitespace() {
                        break;
                    }
                    end_b = nb + nch.len_utf8();
                    char_pos += 1;
                    chars.next();
                }
                tokens.push(Token {
                    text: run.text[start_b..end_b].to_string(),
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                    strike: run.strike,
                    code: run.code,
                    char_start: tok_start,
                    char_end: char_pos,
                    is_ws: true,
                    is_nl: false,
                });
            } else if is_cjk(ch) {
                let end_b = start_b + ch.len_utf8();
                tokens.push(Token {
                    text: run.text[start_b..end_b].to_string(),
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                    strike: run.strike,
                    code: run.code,
                    char_start: char_pos,
                    char_end: char_pos + 1,
                    is_ws: false,
                    is_nl: false,
                });
                char_pos += 1;
            } else {
                let mut end_b = start_b + ch.len_utf8();
                let tok_start = char_pos;
                char_pos += 1;
                while let Some(&(nb, nch)) = chars.peek() {
                    if nch.is_whitespace() || is_cjk(nch) {
                        break;
                    }
                    end_b = nb + nch.len_utf8();
                    char_pos += 1;
                    chars.next();
                }
                tokens.push(Token {
                    text: run.text[start_b..end_b].to_string(),
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                    strike: run.strike,
                    code: run.code,
                    char_start: tok_start,
                    char_end: char_pos,
                    is_ws: false,
                    is_nl: false,
                });
            }
        }
    }
    tokens
}

fn push_span(spans: &mut Vec<LaidSpan>, tok_text: &str, x: f32, w: f32, tok: &Token) {
    if tok_text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.bold == tok.bold
            && last.italic == tok.italic
            && last.underline == tok.underline
            && last.strike == tok.strike
            && last.code == tok.code
            && last.char_end == tok.char_start
            && (last.x + last.w - x).abs() < 0.5
        {
            last.text.push_str(tok_text);
            last.w += w;
            last.char_end = tok.char_end;
            return;
        }
    }
    spans.push(LaidSpan {
        text: tok_text.to_string(),
        x,
        w,
        bold: tok.bold,
        italic: tok.italic,
        underline: tok.underline,
        strike: tok.strike,
        code: tok.code,
        char_start: tok.char_start,
        char_end: tok.char_end,
    });
}

#[allow(clippy::too_many_arguments)]
fn wrap_runs(
    runs: &[TextRun],
    x_origin: f32,
    start_y: f32,
    max_w: f32,
    em_px: f32,
    line_h: f32,
    serif: bool,
    force_bold: bool,
    metrics: &mut impl NovelTextMetrics,
) -> (Vec<LaidLine>, f32) {
    let max_w = max_w.max(em_px * 2.0);
    let baseline_off = (line_h - em_px) * 0.5 + em_px * 0.82;
    let tokens = tokenize_runs(runs);
    if tokens.is_empty() {
        return (Vec::new(), start_y);
    }

    let mut lines = Vec::new();
    let mut cur_spans: Vec<LaidSpan> = Vec::new();
    let mut cur_w = 0.0f32;
    let mut y = start_y;
    let mut line_start = 0usize;
    let mut line_end = 0usize;

    let flush_line = |lines: &mut Vec<LaidLine>,
                      cur_spans: &mut Vec<LaidSpan>,
                      y: &mut f32,
                      cur_w: &mut f32,
                      line_start: usize,
                      line_end: usize| {
        // Trim trailing whitespace-only span on wrapped line.
        while let Some(last) = cur_spans.last() {
            if last.text.chars().all(|c| c.is_whitespace()) {
                cur_spans.pop();
            } else {
                break;
            }
        }
        lines.push(LaidLine {
            y: *y,
            h: line_h,
            em_px,
            baseline: *y + baseline_off,
            char_start: line_start,
            char_end: line_end.max(line_start),
            spans: std::mem::take(cur_spans),
        });
        *y += line_h;
        *cur_w = 0.0;
    };

    for mut tok in tokens {
        if force_bold {
            tok.bold = true;
        }
        if tok.is_nl {
            flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, tok.char_end);
            line_start = tok.char_end;
            line_end = tok.char_end;
            continue;
        }
        if tok.is_ws && cur_spans.is_empty() {
            line_start = tok.char_end;
            line_end = tok.char_end;
            continue;
        }
        let tw = metrics.measure(&tok.text, em_px, tok.bold, tok.italic, tok.code, serif);
        if cur_w + tw <= max_w || (cur_spans.is_empty() && tw <= max_w) {
            if cur_spans.is_empty() {
                line_start = tok.char_start;
            }
            push_span(&mut cur_spans, &tok.text, x_origin + cur_w, tw, &tok);
            cur_w += tw;
            line_end = tok.char_end;
        } else if !cur_spans.is_empty() && !tok.is_ws && tw <= max_w {
            flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, line_end);
            line_start = tok.char_start;
            push_span(&mut cur_spans, &tok.text, x_origin, tw, &tok);
            cur_w = tw;
            line_end = tok.char_end;
        } else if tok.is_ws {
            flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, tok.char_end);
            line_start = tok.char_end;
            line_end = tok.char_end;
        } else {
            // Very long single word wider than line: split cleanly across characters.
            if !cur_spans.is_empty() {
                flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, line_end);
            }
            let mut piece = String::new();
            let mut piece_w = 0.0f32;
            let mut piece_start = tok.char_start;
            let mut cpos = tok.char_start;
            for ch in tok.text.chars() {
                let mut buf = [0u8; 4];
                let ch_str = ch.encode_utf8(&mut buf);
                let cw = metrics.measure(ch_str, em_px, tok.bold, tok.italic, tok.code, serif);
                if !piece.is_empty() && piece_w + cw > max_w {
                    let sub_tok = Token {
                        text: piece.clone(),
                        char_start: piece_start,
                        char_end: cpos,
                        ..tok.clone()
                    };
                    if cur_spans.is_empty() {
                        line_start = piece_start;
                    }
                    push_span(&mut cur_spans, &piece, x_origin + cur_w, piece_w, &sub_tok);
                    line_end = cpos;
                    flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, line_end);
                    piece.clear();
                    piece_w = 0.0;
                    piece_start = cpos;
                }
                piece.push(ch);
                piece_w += cw;
                cpos += 1;
            }
            if !piece.is_empty() {
                let sub_tok = Token {
                    text: piece.clone(),
                    char_start: piece_start,
                    char_end: cpos,
                    ..tok.clone()
                };
                if cur_spans.is_empty() {
                    line_start = piece_start;
                }
                push_span(&mut cur_spans, &piece, x_origin + cur_w, piece_w, &sub_tok);
                cur_w += piece_w;
                line_end = cpos;
            }
        }
    }
    if !cur_spans.is_empty() {
        flush_line(&mut lines, &mut cur_spans, &mut y, &mut cur_w, line_start, line_end);
    }
    (lines, y)
}

#[allow(clippy::too_many_arguments)]
pub fn layout_novel_document(
    doc: &NovelDocument,
    source_id: i64,
    chapter_id: i64,
    viewport_w: f32,
    viewport_h: f32,
    density: f32,
    top_ins: f32,
    bot_ins: f32,
    font_serif: bool,
    font_size_sp: f32,
    line_height_mult: f32,
    margin_dp: f32,
    para_spacing_em: f32,
    paged: bool,
    image_sizes: &HashMap<String, (u32, u32)>,
    metrics: &mut impl NovelTextMetrics,
) -> NovelLayout {
    let d = density.max(1.0);
    let side_margin = (margin_dp.clamp(8.0, 64.0) * d).min((viewport_w * 0.25).max(8.0 * d));
    let max_measure = (720.0 * d).max(viewport_w - 2.0 * side_margin);
    let content_w = (viewport_w - 2.0 * side_margin).min(max_measure).max(120.0 * d);
    let content_x = (viewport_w - content_w) * 0.5;
    let top_pad = top_ins + 24.0 * d;
    let bottom_pad = bot_ins + 40.0 * d;
    let page_h = (viewport_h - top_pad - bottom_pad).max(120.0 * d);

    let body_em = font_size_sp.clamp(12.0, 32.0) * d;
    let body_lh = body_em * line_height_mult.clamp(1.2, 2.2);
    let para_gap = body_em * para_spacing_em.clamp(0.2, 1.8);

    let mut y = top_pad;
    let mut blocks = Vec::with_capacity(doc.blocks.len());
    let mut img_counter = 0usize;

    for (block_idx, block) in doc.blocks.iter().enumerate() {
        match block {
            NovelBlock::Heading { level, runs } => {
                if block_idx > 0 {
                    y += para_gap * 0.7;
                }
                let scale = match level {
                    1 => 1.55,
                    2 => 1.35,
                    3 => 1.2,
                    _ => 1.1,
                };
                let em = body_em * scale;
                let lh = em * (line_height_mult.clamp(1.2, 2.2) * 0.92).max(1.18);
                let by = y;
                let (lines, next_y) = wrap_runs(runs, content_x, y, content_w, em, lh, font_serif, true, metrics);
                let bh = (next_y - by).max(lh);
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x,
                    y: by,
                    w: content_w,
                    h: bh,
                    kind: LaidBlockKind::Text {
                        is_heading: true,
                        heading_level: *level,
                        is_quote: false,
                        lines,
                    },
                });
                y = by + bh + para_gap * 0.85;
            }
            NovelBlock::Paragraph { runs } => {
                let by = y;
                let (lines, next_y) = wrap_runs(runs, content_x, y, content_w, body_em, body_lh, font_serif, false, metrics);
                if lines.is_empty() {
                    continue;
                }
                let bh = (next_y - by).max(body_lh);
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x,
                    y: by,
                    w: content_w,
                    h: bh,
                    kind: LaidBlockKind::Text {
                        is_heading: false,
                        heading_level: 0,
                        is_quote: false,
                        lines,
                    },
                });
                y = by + bh + para_gap;
            }
            NovelBlock::Blockquote { runs } => {
                let indent = 14.0 * d;
                let by = y;
                let (lines, next_y) = wrap_runs(
                    runs,
                    content_x + indent,
                    y,
                    (content_w - indent).max(60.0 * d),
                    body_em * 0.96,
                    body_lh * 0.98,
                    font_serif,
                    false,
                    metrics,
                );
                if lines.is_empty() {
                    continue;
                }
                let bh = (next_y - by).max(body_lh);
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x,
                    y: by,
                    w: content_w,
                    h: bh,
                    kind: LaidBlockKind::Text {
                        is_heading: false,
                        heading_level: 0,
                        is_quote: true,
                        lines,
                    },
                });
                y = by + bh + para_gap;
            }
            NovelBlock::Divider => {
                let by = y + para_gap * 0.3;
                let bh = 24.0 * d;
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x,
                    y: by,
                    w: content_w,
                    h: bh,
                    kind: LaidBlockKind::Divider,
                });
                y = by + bh + para_gap * 0.9;
            }
            NovelBlock::Image { url, alt } => {
                let page_key = format!("novel:{source_id}:{chapter_id}:{img_counter}");
                img_counter += 1;
                let max_h = (page_h * 0.78).max(120.0 * d);
                let (nat_w, nat_h) = image_sizes
                    .get(&page_key)
                    .copied()
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .unwrap_or((16, 10));
                let scale = (content_w / nat_w as f32).min(max_h / nat_h as f32);
                let draw_w = (nat_w as f32 * scale).max(40.0 * d).min(content_w);
                let draw_h = (nat_h as f32 * scale).max(40.0 * d).min(max_h);
                let by = y;
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x + (content_w - draw_w) * 0.5,
                    y: by,
                    w: draw_w,
                    h: draw_h,
                    kind: LaidBlockKind::Image {
                        url: url.clone(),
                        alt: alt.clone(),
                        page_key,
                        draw_w,
                        draw_h,
                    },
                });
                y = by + draw_h + para_gap;
            }
            NovelBlock::Table { rows } => {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                if cols == 0 {
                    continue;
                }
                let cell_pad_x = 8.0 * d;
                let cell_pad_y = 6.0 * d;
                let col_w = content_w / cols as f32;
                let col_widths = vec![col_w; cols];
                let table_em = body_em * 0.88;
                let table_lh = table_em * 1.32;
                let by = y;
                let mut ry = by;
                let mut laid_rows = Vec::with_capacity(rows.len());
                for (ri, row) in rows.iter().enumerate() {
                    let is_header = ri == 0 && rows.len() > 1;
                    let mut row_h = table_lh + 2.0 * cell_pad_y;
                    let mut cells = Vec::with_capacity(cols);
                    for ci in 0..cols {
                        let cx = content_x + ci as f32 * col_w;
                        let runs = row.get(ci).map(|v| v.as_slice()).unwrap_or(&[]);
                        let (lines, end_y) = wrap_runs(
                            runs,
                            cx + cell_pad_x,
                            ry + cell_pad_y,
                            (col_w - 2.0 * cell_pad_x).max(24.0 * d),
                            table_em,
                            table_lh,
                            font_serif,
                            is_header,
                            metrics,
                        );
                        let ch = (end_y - ry + cell_pad_y).max(table_lh + 2.0 * cell_pad_y);
                        row_h = row_h.max(ch);
                        cells.push(LaidTableCell { x: cx, w: col_w, lines });
                    }
                    laid_rows.push(LaidTableRow {
                        y: ry,
                        h: row_h,
                        is_header,
                        cells,
                    });
                    ry += row_h;
                }
                let bh = (ry - by).max(table_lh);
                blocks.push(LaidBlock {
                    block_idx,
                    x: content_x,
                    y: by,
                    w: content_w,
                    h: bh,
                    kind: LaidBlockKind::Table {
                        col_widths,
                        rows: laid_rows,
                    },
                });
                y = by + bh + para_gap;
            }
        }
    }

    let total_h = (y + bottom_pad).max(viewport_h);
    let pages = if paged {
        paginate_blocks(&blocks, top_pad, page_h)
    } else {
        Vec::new()
    };

    NovelLayout {
        content_x,
        content_w,
        top_pad,
        bottom_pad,
        total_h,
        blocks,
        pages,
    }
}

/// Slices laid blocks/lines into vertical pages without ever splitting a single line across pages.
fn paginate_blocks(blocks: &[LaidBlock], top_pad: f32, page_h: f32) -> Vec<NovelPage> {
    #[derive(Clone, Copy)]
    struct Atom {
        block_idx: usize,
        char_start: usize,
        char_end: usize,
        top: f32,
        bot: f32,
    }
    let mut atoms = Vec::new();
    for blk in blocks {
        match &blk.kind {
            LaidBlockKind::Text { lines, .. } => {
                for l in lines {
                    atoms.push(Atom {
                        block_idx: blk.block_idx,
                        char_start: l.char_start,
                        char_end: l.char_end,
                        top: l.y,
                        bot: l.y + l.h,
                    });
                }
            }
            LaidBlockKind::Table { rows, .. } => {
                for r in rows {
                    atoms.push(Atom {
                        block_idx: blk.block_idx,
                        char_start: 0,
                        char_end: 0,
                        top: r.y,
                        bot: r.y + r.h,
                    });
                }
            }
            LaidBlockKind::Divider | LaidBlockKind::Image { .. } => {
                atoms.push(Atom {
                    block_idx: blk.block_idx,
                    char_start: 0,
                    char_end: 0,
                    top: blk.y,
                    bot: blk.y + blk.h,
                });
            }
        }
    }
    if atoms.is_empty() {
        return vec![NovelPage {
            first_block: 0,
            first_char: 0,
            last_block: 0,
            last_char: 0,
            y_top: top_pad,
            y_bottom: top_pad + page_h,
        }];
    }
    let mut pages = Vec::new();
    let mut start = 0usize;
    while start < atoms.len() {
        let p_top = atoms[start].top;
        let limit = p_top + page_h;
        let mut end = start;
        while end + 1 < atoms.len() && atoms[end + 1].bot <= limit + 0.5 {
            end += 1;
        }
        pages.push(NovelPage {
            first_block: atoms[start].block_idx,
            first_char: atoms[start].char_start,
            last_block: atoms[end].block_idx,
            last_char: atoms[end].char_end,
            y_top: p_top,
            y_bottom: atoms[end].bot,
        });
        start = end + 1;
    }
    pages
}

// =========================================================================
// Geometry Helpers (shared with crates/ui/src/draw_ui/novel_reader.rs)
// =========================================================================

pub fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('_');
        } else {
            out.push('%');
            let hi = b >> 4;
            let lo = b & 0x0F;
            let hex = |n: u8| if n < 10 { (b'0' + n) as char } else { (b'A' + n - 10) as char };
            out.push(hex(hi));
            out.push(hex(lo));
        }
    }
    out
}

impl AppState {
    pub fn novel_theme(&self) -> NovelTheme {
        NovelTheme::from_key(&self.settings.novel_theme)
    }

    pub fn novel_paged(&self) -> bool {
        self.settings.novel_mode.eq_ignore_ascii_case("paged")
    }

    pub fn novel_font_serif(&self) -> bool {
        !self.settings.novel_font.eq_ignore_ascii_case("sans")
    }

    pub fn load_downloaded_novel_doc(dl_path: &str, prefer_translated: bool) -> Option<(NovelDocument, bool, bool)> {
        if dl_path.is_empty() {
            return None;
        }
        let dir = std::path::Path::new(dl_path);
        let tl_path = dir.join(".tl").join("novel.json");
        let orig_path = dir.join("novel.json");
        let has_tl = tl_path.is_file();
        if prefer_translated && has_tl {
            if let Ok(bytes) = std::fs::read(&tl_path) {
                if let Ok(doc) = serde_json::from_slice::<NovelDocument>(&bytes) {
                    return Some((doc, true, true));
                }
            }
        }
        if orig_path.is_file() {
            if let Ok(bytes) = std::fs::read(&orig_path) {
                if let Ok(doc) = serde_json::from_slice::<NovelDocument>(&bytes) {
                    return Some((doc, false, has_tl));
                }
            }
        }
        if has_tl {
            if let Ok(bytes) = std::fs::read(&tl_path) {
                if let Ok(doc) = serde_json::from_slice::<NovelDocument>(&bytes) {
                    return Some((doc, true, true));
                }
            }
        }
        None
    }

    pub fn open_novel_reader(
        &mut self,
        manga: MangaItem,
        chapters: Vec<ChapterItem>,
        chapter_idx: usize,
    ) {
        let Some(ch) = chapters.get(chapter_idx) else { return };
        self.close_jump_list();
        self.reader_sheet_open = false;
        self.toast_msg.clear();
        self.toast_until = None;
        self.toast_action = None;
        let finished = ch.read || (ch.total_pages > 0 && ch.last_page_read >= ch.total_pages - 1);
        let pending_permille = if finished || ch.last_page_read <= 0 {
            None
        } else if ch.total_pages > 0 {
            Some(((ch.last_page_read as f32 / ch.total_pages.max(1) as f32) * 1000.0).round().clamp(0.0, 1000.0) as i32)
        } else {
            Some(ch.last_page_read.clamp(0, 1000))
        };
        let source_id = manga.source_id;
        let ch_url = ch.url.clone();
        let offline = Self::load_downloaded_novel_doc(&ch.downloaded_path, self.settings.show_translated);
        self.usage_tracker.start_reader_session_kind(
            ui_player::wall_ms(),
            manga.id,
            ch.id,
            2,
            pending_permille.unwrap_or(0) as usize,
            manga.is_private,
            self.settings.incognito_mode,
        );
        self.novel_reader = Some(NovelReaderState {
            manga,
            chapters,
            chapter_idx,
            doc: None,
            doc_rev: 0,
            loading: offline.is_none(),
            error: None,
            hud_visible: false,
            sheet_open: false,
            chapters_open: false,
            chapters_scroll: 0.0,
            has_translation: false,
            showing_translated: false,
            scroll_y: 0.0,
            max_scroll: 0.0,
            scroll_vel: 0.0,
            pull_next: 0.0,
            prefetched_next: None,
            prefetch_requested_url: None,
            page_drag_x: 0.0,
            current_page: 0,
            open_at_end: false,
            pending_anchor: None,
            pending_permille,
            image_sizes: HashMap::new(),
            image_urls: HashMap::new(),
            requested_images: HashSet::new(),
            image_errors: HashSet::new(),
            image_sizes_hash: 0,
            selection: None,
            layout_key: None,
            layout: NovelLayout::default(),
            last_saved_permille: -1,
            progress_dirty: false,
            last_click_ms: 0,
            last_click_pos: (0.0, 0.0),
            scrubbing: false,
        });
        self.push_screen(Screen::NovelReader);
        if self.settings.keep_screen_on {
            self.cmds.push(AppCmd::SetKeepScreenOn(true));
        }
        self.cmds.push(AppCmd::CancelReaderPages);
        if let Some((doc, is_tl, has_tl)) = offline {
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.has_translation = has_tl;
                nr.showing_translated = is_tl;
            }
            self.on_novel_chapter_doc(source_id, &ch_url, Some(doc), None);
        } else {
            self.cmds.push(AppCmd::FetchNovelChapter {
                source_id,
                chapter_url: ch_url,
            });
        }
        self.needs_redraw = true;
    }

    pub fn novel_toggle_translated(&mut self, db: &MangaDb) {
        let dl_path = self
            .novel_reader
            .as_ref()
            .and_then(|n| n.chapter())
            .map(|c| c.downloaded_path.clone())
            .unwrap_or_default();
        let want = !self.settings.show_translated;
        self.settings.show_translated = want;
        let _ = db.save_settings(&self.settings);
        if let Some((doc, is_tl, has_tl)) = Self::load_downloaded_novel_doc(&dl_path, want) {
            self.snapshot_novel_anchor();
            let (source_id, ch_url) = match self.novel_reader.as_mut() {
                Some(nr) => {
                    nr.has_translation = has_tl;
                    nr.showing_translated = is_tl;
                    (nr.manga.source_id, nr.chapter().map(|c| c.url.clone()).unwrap_or_default())
                }
                None => return,
            };
            self.on_novel_chapter_doc(source_id, &ch_url, Some(doc), None);
            self.toast(if is_tl { self.tr("Translated") } else { self.tr("Original") });
        }
    }

    pub fn refresh_open_novel_translation(&mut self) {
        let (dl_path, want_tl) = match self.novel_reader.as_ref().and_then(|n| n.chapter()) {
            Some(c) => (c.downloaded_path.clone(), self.settings.show_translated),
            None => return,
        };
        if let Some((doc, is_tl, has_tl)) = Self::load_downloaded_novel_doc(&dl_path, want_tl) {
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.has_translation = has_tl;
                if want_tl && is_tl && !nr.showing_translated {
                    let source_id = nr.manga.source_id;
                    let ch_url = nr.chapter().map(|c| c.url.clone()).unwrap_or_default();
                    nr.showing_translated = true;
                    self.snapshot_novel_anchor();
                    self.on_novel_chapter_doc(source_id, &ch_url, Some(doc), None);
                }
            }
            self.needs_redraw = true;
        }
    }

    pub fn on_novel_chapter_doc(
        &mut self,
        source_id: i64,
        chapter_url: &str,
        doc: Option<NovelDocument>,
        error: Option<String>,
    ) {
        let Some(nr) = self.novel_reader.as_mut() else { return };
        if nr.manga.source_id != source_id {
            return;
        }
        // Silently cache prefetched next-chapter responses without disturbing the active chapter.
        if nr.has_next_chapter()
            && nr.chapters.get(nr.chapter_idx - 1).map(|c| c.url.as_str()) == Some(chapter_url)
            && nr.chapter().map(|c| c.url.as_str()) != Some(chapter_url)
        {
            if let Some(d) = doc {
                nr.prefetched_next = Some((chapter_url.to_string(), d));
            }
            return;
        }
        if nr.chapter().map(|c| c.url.as_str()) != Some(chapter_url) {
            return;
        }
        nr.loading = false;
        nr.selection = None;
        nr.image_urls.clear();
        nr.requested_images.clear();
        nr.image_errors.clear();
        nr.image_sizes.clear();
        nr.image_sizes_hash = 0;
        let had_empty_doc = doc.as_ref().is_some_and(|d| d.blocks.is_empty());
        if let Some(d) = doc.filter(|d| !d.blocks.is_empty()) {
            let mut img_idx = 0usize;
            for blk in &d.blocks {
                if let NovelBlock::Image { url, .. } = blk {
                    let key = nr.page_key_for(img_idx);
                    nr.image_urls.insert(key, url.clone());
                    img_idx += 1;
                }
            }
            nr.doc = Some(d);
            nr.doc_rev = nr.doc_rev.wrapping_add(1);
            nr.error = None;
            nr.layout_key = None;
            self.queue_novel_images();
        } else {
            nr.doc = None;
            nr.error = error
                .filter(|s| !s.trim().is_empty())
                .or_else(|| Some(if had_empty_doc { "This chapter has no readable content." } else { "Couldn't load chapter" }.into()));
        }
        self.needs_redraw = true;
    }

    pub fn queue_novel_images(&mut self) {
        let Some(nr) = self.novel_reader.as_mut() else { return };
        let source_id = nr.manga.source_id;
        let chapter_id = nr.chapter_id();
        let Some(doc) = nr.doc.as_ref() else { return };
        let mut img_idx = 0usize;
        let mut cmds = Vec::new();
        for blk in &doc.blocks {
            if let NovelBlock::Image { url, .. } = blk {
                let key = format!("novel:{source_id}:{chapter_id}:{img_idx}");
                if !nr.requested_images.contains(&key) && !nr.image_errors.contains(&key) {
                    nr.requested_images.insert(key.clone());
                    cmds.push(AppCmd::FetchPageImage {
                        source_id,
                        page_key: key,
                        page_index: img_idx as i32,
                        page_url: url.clone(),
                        image_url: url.clone(),
                    });
                }
                img_idx += 1;
            }
        }
        self.cmds.extend(cmds);
    }

    pub fn on_novel_image_size(&mut self, page_key: &str, w: u32, h: u32) -> bool {
        let paged = self.novel_paged();
        let Some(nr) = self.novel_reader.as_mut() else { return false };
        if !nr.image_urls.contains_key(page_key) {
            return false;
        }
        if nr.image_sizes.get(page_key).copied() == Some((w, h)) {
            return true;
        }
        if nr.pending_anchor.is_none() && nr.pending_permille.is_none() {
            nr.pending_anchor = Some(nr.current_anchor(paged));
        }
        nr.image_sizes.insert(page_key.to_string(), (w, h));
        nr.recompute_image_sizes_hash();
        nr.layout_key = None;
        self.needs_redraw = true;
        true
    }

    pub fn on_novel_image_failed(&mut self, page_key: &str) -> bool {
        let Some(nr) = self.novel_reader.as_mut() else { return false };
        if !nr.image_urls.contains_key(page_key) {
            return false;
        }
        nr.image_errors.insert(page_key.to_string());
        self.needs_redraw = true;
        true
    }

    /// Recomputes layout ONLY when `NovelLayoutKey` changes (zero-alloc on stationary/scroll frames).
    pub fn ensure_novel_layout(&mut self, metrics: &mut impl NovelTextMetrics) {
        let paged = self.novel_paged();
        let serif = self.novel_font_serif();
        let font_size = self.settings.novel_font_size_sp;
        let line_h = self.settings.novel_line_height;
        let margin = self.settings.novel_margin_dp;
        let para_sp = self.settings.novel_para_spacing_em;
        let (vw, vh, d, top_ins, bot_ins) = (
            self.width,
            self.height,
            self.density,
            self.top_ins,
            self.bot_ins,
        );
        let Some(nr) = self.novel_reader.as_mut() else { return };
        let Some(doc) = nr.doc.as_ref() else { return };
        let key = NovelLayoutKey {
            chapter_id: nr.chapter_id(),
            doc_rev: nr.doc_rev,
            width_px_q: (vw * 2.0).round() as u32,
            height_px_q: (vh * 2.0).round() as u32,
            top_ins_q: (top_ins * 2.0).round() as u32,
            bot_ins_q: (bot_ins * 2.0).round() as u32,
            font_serif: serif,
            font_size_q: (font_size * 4.0).round() as u32,
            line_height_q: (line_h * 100.0).round() as u32,
            margin_q: (margin * 2.0).round() as u32,
            para_spacing_q: (para_sp * 100.0).round() as u32,
            paged,
            image_sizes_hash: nr.image_sizes_hash,
        };
        if nr.layout_key.as_ref() == Some(&key) {
            return;
        }
        let prev_anchor = nr.pending_anchor.take().or_else(|| {
            (!nr.layout.blocks.is_empty() && nr.pending_permille.is_none() && !nr.open_at_end)
                .then(|| nr.current_anchor(paged))
        });
        let layout = layout_novel_document(
            doc,
            nr.manga.source_id,
            nr.chapter_id(),
            vw,
            vh,
            d,
            top_ins,
            bot_ins,
            serif,
            font_size,
            line_h,
            margin,
            para_sp,
            paged,
            &nr.image_sizes,
            metrics,
        );
        // Reserve enough space below the chapter text for the full `Next chapter` pill + hint
        // and breathing room above the bottom footer strip (`bot_ins + 30 dp`) so it is never clipped.
        let footer_extra = if paged { 0.0 } else { bot_ins + 124.0 * d };
        nr.max_scroll = (layout.total_h + footer_extra - vh).max(0.0);
        nr.layout = layout;
        nr.layout_key = Some(key);

        if std::mem::take(&mut nr.open_at_end) {
            nr.scroll_y = nr.max_scroll;
            nr.current_page = nr.layout.pages.len().saturating_sub(1);
        } else if let Some(perm) = nr.pending_permille.take() {
            let f = (perm.clamp(0, 1000) as f32) / 1000.0;
            nr.scroll_y = (f * nr.max_scroll).clamp(0.0, nr.max_scroll);
            let n = nr.layout.pages.len();
            nr.current_page = if n <= 1 {
                0
            } else {
                (f * (n - 1) as f32).round() as usize
            }
            .min(n.saturating_sub(1));
        } else if let Some(anchor) = prev_anchor {
            let (sy, pi) = nr.resolve_anchor(anchor);
            nr.scroll_y = sy;
            nr.current_page = pi;
        } else {
            nr.scroll_y = nr.scroll_y.clamp(0.0, nr.max_scroll);
            nr.current_page = nr.current_page.min(nr.layout.pages.len().saturating_sub(1));
        }
    }

    pub fn save_novel_progress(&mut self, now_ms: i64, db: &MangaDb) {
        let paged = self.novel_paged();
        let tracking = self.tracking_on();
        let mut tracked: Option<(MangaItem, f32)> = None;
        let mut finished_info: Option<(i64, i64)> = None;
        let mut is_private = false;
        if let Some(nr) = self.novel_reader.as_mut() {
            if nr.doc.is_none() {
                return;
            }
            is_private = nr.manga.is_private;
            if self.settings.incognito_mode && !is_private {
                nr.progress_dirty = false;
                return;
            }
            let perm = nr.permille(paged);
            let mark_read = perm >= 980 || nr.is_at_chapter_end(paged);
            let saved_perm = if mark_read { 1000 } else { perm };
            if let Some(ch) = nr.chapters.get_mut(nr.chapter_idx) {
                ch.last_page_read = saved_perm;
                ch.total_pages = 1000;
                if mark_read && !ch.read {
                    ch.read = true;
                    finished_info = Some((nr.manga.id, ch.id));
                    if tracking {
                        tracked = Some((nr.manga.clone(), Self::tracking_number(ch)));
                    }
                }
                let record_history = !is_private && !self.settings.incognito_mode;
                let _ = db.update_chapter_progress(
                    ch.id,
                    nr.manga.id,
                    saved_perm,
                    1000,
                    ch.read,
                    now_ms,
                    record_history,
                );
            }
            nr.last_saved_permille = saved_perm;
            nr.progress_dirty = false;
        }
        self.note_novel_reader_usage(now_ms, db);
        let had_finished = finished_info.is_some();
        if let Some((manga_id, ch_id)) = finished_info {
            self.usage_tracker.record_unit_completed(
                now_ms,
                self.tz_offset_ms,
                manga_id,
                2,
                Some(ch_id),
                is_private,
                self.settings.incognito_mode,
                db,
            );
        }
        if let Some((manga, num)) = tracked {
            self.tracking_read(&manga, num, db);
        }
        if had_finished {
            self.maybe_auto_sync(db);
        }
    }

    /// Overscroll pull distance (px) past the bottom of a chapter to auto-continue in Scroll mode.
    pub fn novel_pull_next_threshold(&self) -> f32 {
        72.0 * self.density
    }

    /// Silently prefetches the next chapter once the user scrolls past 75% (or on short chapters)
    /// so scrolling past the bottom continues seamlessly with zero loading spinner.
    pub fn maybe_prefetch_next_novel_chapter(&mut self) {
        if self.novel_paged() {
            return;
        }
        let req = {
            let Some(nr) = self.novel_reader.as_mut() else { return };
            if nr.loading || nr.doc.is_none() || !nr.has_next_chapter() {
                return;
            }
            let perm = nr.permille(false);
            if perm < 750 && nr.max_scroll > 1.0 {
                return;
            }
            let next_ch = &nr.chapters[nr.chapter_idx - 1];
            if nr.prefetched_next.as_ref().is_some_and(|(u, _)| u == &next_ch.url)
                || nr.prefetch_requested_url.as_deref() == Some(next_ch.url.as_str())
            {
                return;
            }
            nr.prefetch_requested_url = Some(next_ch.url.clone());
            if let Some((doc, _, _)) = Self::load_downloaded_novel_doc(&next_ch.downloaded_path, self.settings.show_translated) {
                nr.prefetched_next = Some((next_ch.url.clone(), doc));
                return;
            }
            Some((nr.manga.source_id, next_ch.url.clone()))
        };
        if let Some((source_id, chapter_url)) = req {
            self.cmds.push(AppCmd::FetchNovelChapter { source_id, chapter_url });
        }
    }

    pub fn novel_switch_chapter(&mut self, delta_older: isize, open_at_end: bool, now_ms: i64, db: &MangaDb) -> bool {
        self.save_novel_progress(now_ms, db);
        let next_idx = {
            let Some(nr) = self.novel_reader.as_ref() else { return false };
            let Some(i) = nr.chapter_idx.checked_add_signed(delta_older) else { return false };
            if i >= nr.chapters.len() {
                return false;
            }
            i
        };
        let (source_id, ch_url, dl_path, cached_doc) = {
            let Some(nr) = self.novel_reader.as_mut() else { return false };
            let target_url = nr.chapters[next_idx].url.clone();
            let cached_doc = nr
                .prefetched_next
                .take()
                .and_then(|(u, d)| (u == target_url).then_some(d));
            nr.prefetch_requested_url = None;
            nr.chapter_idx = next_idx;
            nr.doc = None;
            nr.doc_rev = nr.doc_rev.wrapping_add(1);
            nr.loading = cached_doc.is_none();
            nr.error = None;
            nr.has_translation = false;
            nr.showing_translated = false;
            nr.scroll_y = 0.0;
            nr.max_scroll = 0.0;
            nr.scroll_vel = 0.0;
            nr.pull_next = 0.0;
            nr.page_drag_x = 0.0;
            nr.current_page = 0;
            nr.open_at_end = open_at_end;
            nr.pending_anchor = None;
            nr.pending_permille = None;
            nr.selection = None;
            nr.layout_key = None;
            nr.layout = NovelLayout::default();
            nr.image_sizes.clear();
            nr.image_urls.clear();
            nr.requested_images.clear();
            nr.image_errors.clear();
            nr.image_sizes_hash = 0;
            nr.last_saved_permille = -1;
            nr.progress_dirty = false;
            let ch = &nr.chapters[next_idx];
            (nr.manga.source_id, ch.url.clone(), ch.downloaded_path.clone(), cached_doc)
        };
        self.cmds.push(AppCmd::CancelReaderPages);
        if let Some(doc) = cached_doc {
            self.on_novel_chapter_doc(source_id, &ch_url, Some(doc), None);
        } else if let Some((doc, is_tl, has_tl)) = Self::load_downloaded_novel_doc(&dl_path, self.settings.show_translated) {
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.has_translation = has_tl;
                nr.showing_translated = is_tl;
            }
            self.on_novel_chapter_doc(source_id, &ch_url, Some(doc), None);
        } else {
            self.cmds.push(AppCmd::FetchNovelChapter {
                source_id,
                chapter_url: ch_url,
            });
        }
        self.needs_redraw = true;
        true
    }

    pub fn novel_step_page(&mut self, delta: isize, now_ms: i64, db: &MangaDb) -> bool {
        let Some((cur, len)) = self
            .novel_reader
            .as_ref()
            .map(|nr| (nr.current_page, nr.layout.pages.len()))
        else {
            return false;
        };
        if len == 0 {
            return false;
        }
        if delta > 0 {
            if cur + 1 < len {
                if let Some(nr) = self.novel_reader.as_mut() {
                    nr.current_page = cur + 1;
                    nr.selection = None;
                    nr.progress_dirty = true;
                }
                self.save_novel_progress(now_ms, db);
                self.needs_redraw = true;
                return true;
            }
            if !self.novel_switch_chapter(-1, false, now_ms, db) {
                self.save_novel_progress(now_ms, db);
                self.toast(self.tr("Last chapter"));
            }
            return true;
        }
        if delta < 0 {
            if cur > 0 {
                if let Some(nr) = self.novel_reader.as_mut() {
                    nr.current_page = cur - 1;
                    nr.selection = None;
                    nr.progress_dirty = true;
                }
                self.save_novel_progress(now_ms, db);
                self.needs_redraw = true;
                return true;
            }
            if !self.novel_switch_chapter(1, true, now_ms, db) {
                self.toast(self.tr("First chapter"));
            }
            return true;
        }
        false
    }

    pub fn novel_set_mode(&mut self, paged: bool, db: &MangaDb) {
        let want = if paged { "paged" } else { "scroll" };
        if self.settings.novel_mode == want {
            return;
        }
        let was_paged = self.novel_paged();
        if let Some(nr) = self.novel_reader.as_mut() {
            if !nr.layout.blocks.is_empty() {
                nr.pending_anchor = Some(nr.current_anchor(was_paged));
            }
            nr.scroll_vel = 0.0;
            nr.page_drag_x = 0.0;
            nr.selection = None;
            nr.layout_key = None;
        }
        self.settings.novel_mode = want.to_string();
        let _ = db.save_settings(&self.settings);
        self.needs_redraw = true;
    }

    pub fn novel_set_theme(&mut self, theme: NovelTheme, db: &MangaDb) {
        if self.settings.novel_theme == theme.key() {
            return;
        }
        self.settings.novel_theme = theme.key().to_string();
        let _ = db.save_settings(&self.settings);
        self.needs_redraw = true;
    }

    pub fn novel_set_font(&mut self, serif: bool, db: &MangaDb) {
        let want = if serif { "serif" } else { "sans" };
        if self.settings.novel_font == want {
            return;
        }
        self.snapshot_novel_anchor();
        self.settings.novel_font = want.to_string();
        let _ = db.save_settings(&self.settings);
        self.needs_redraw = true;
    }

    fn snapshot_novel_anchor(&mut self) {
        let paged = self.novel_paged();
        if let Some(nr) = self.novel_reader.as_mut() {
            if !nr.layout.blocks.is_empty() {
                nr.pending_anchor = Some(nr.current_anchor(paged));
            }
            nr.selection = None;
            nr.layout_key = None;
        }
    }

    pub fn novel_adjust_typography(&mut self, ctrl: NovelSheetControl, db: &MangaDb) {
        match ctrl {
            NovelSheetControl::ModeScroll => self.novel_set_mode(false, db),
            NovelSheetControl::ModePaged => self.novel_set_mode(true, db),
            NovelSheetControl::Theme(t) => self.novel_set_theme(t, db),
            NovelSheetControl::FontSerif => self.novel_set_font(true, db),
            NovelSheetControl::FontSans => self.novel_set_font(false, db),
            NovelSheetControl::FontSizeMinus => {
                self.snapshot_novel_anchor();
                self.settings.novel_font_size_sp = (self.settings.novel_font_size_sp - 1.0).clamp(12.0, 32.0);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::FontSizePlus => {
                self.snapshot_novel_anchor();
                self.settings.novel_font_size_sp = (self.settings.novel_font_size_sp + 1.0).clamp(12.0, 32.0);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::LineHeightMinus => {
                self.snapshot_novel_anchor();
                self.settings.novel_line_height = (((self.settings.novel_line_height - 0.1) * 10.0).round() / 10.0).clamp(1.2, 2.2);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::LineHeightPlus => {
                self.snapshot_novel_anchor();
                self.settings.novel_line_height = (((self.settings.novel_line_height + 0.1) * 10.0).round() / 10.0).clamp(1.2, 2.2);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::MarginMinus => {
                self.snapshot_novel_anchor();
                self.settings.novel_margin_dp = (self.settings.novel_margin_dp - 4.0).clamp(8.0, 48.0);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::MarginPlus => {
                self.snapshot_novel_anchor();
                self.settings.novel_margin_dp = (self.settings.novel_margin_dp + 4.0).clamp(8.0, 48.0);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::ParaSpacingMinus => {
                self.snapshot_novel_anchor();
                self.settings.novel_para_spacing_em = (((self.settings.novel_para_spacing_em - 0.2) * 10.0).round() / 10.0).clamp(0.2, 1.6);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::ParaSpacingPlus => {
                self.snapshot_novel_anchor();
                self.settings.novel_para_spacing_em = (((self.settings.novel_para_spacing_em + 0.2) * 10.0).round() / 10.0).clamp(0.2, 1.6);
                let _ = db.save_settings(&self.settings);
                self.needs_redraw = true;
            }
            NovelSheetControl::KeepAwake => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
                self.cmds.push(AppCmd::SetKeepScreenOn(self.settings.keep_screen_on));
                self.needs_redraw = true;
            }
        }
    }

    // =========================================================================
    // Text Selection (Word / Paragraph / Copy / Lookup)
    // =========================================================================

    pub fn novel_y_offset(&self) -> f32 {
        let Some(nr) = self.novel_reader.as_ref() else { return 0.0 };
        if self.novel_paged() {
            nr.layout
                .pages
                .get(nr.current_page)
                .map(|p| p.y_top - nr.layout.top_pad)
                .unwrap_or(0.0)
        } else {
            nr.scroll_y
        }
    }

    pub fn novel_select_word_at(&mut self, sx: f32, sy: f32) -> bool {
        let doc_y = sy + self.novel_y_offset();
        let y_off = self.novel_y_offset();
        let Some(nr) = self.novel_reader.as_mut() else { return false };
        let Some(doc) = nr.doc.as_ref() else { return false };
        let paged = nr.layout.pages.first().is_some();
        let cur_page = paged.then(|| nr.layout.pages.get(nr.current_page).copied()).flatten();

        for blk in &nr.layout.blocks {
            let LaidBlockKind::Text { lines, .. } = &blk.kind else { continue };
            for line in lines {
                if let Some(p) = cur_page {
                    if line.y + line.h < p.y_top - 0.5 || line.y > p.y_bottom + 0.5 {
                        continue;
                    }
                }
                if doc_y < line.y - 4.0 || doc_y > line.y + line.h + 4.0 {
                    continue;
                }
                for span in &line.spans {
                    if sx < span.x - 4.0 || sx > span.x + span.w + 4.0 {
                        continue;
                    }
                    let chars: Vec<char> = span.text.chars().collect();
                    if chars.is_empty() {
                        continue;
                    }
                    let frac = ((sx - span.x) / span.w.max(1.0)).clamp(0.0, 0.999);
                    let local_hit = (frac * chars.len() as f32) as usize;
                    let target_char = span.char_start + local_hit;
                    // Reconstruct full block plain text so word boundaries span across bold/italic runs!
                    let full = match doc.blocks.get(blk.block_idx) {
                        Some(NovelBlock::Heading { runs, .. })
                        | Some(NovelBlock::Paragraph { runs })
                        | Some(NovelBlock::Blockquote { runs }) => hash_str_slice_len(runs),
                        _ => continue,
                    };
                    let fchars: Vec<char> = full.chars().collect();
                    if fchars.is_empty() {
                        continue;
                    }
                    let idx = target_char.min(fchars.len() - 1);
                    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '-';
                    let (mut ws, mut we) = (idx, idx + 1);
                    if is_word(fchars[idx]) {
                        while ws > 0 && is_word(fchars[ws - 1]) {
                            ws -= 1;
                        }
                        while we < fchars.len() && is_word(fchars[we]) {
                            we += 1;
                        }
                    } else if fchars[idx].is_whitespace() {
                        continue;
                    }
                    let word: String = fchars[ws..we].iter().collect();
                    if word.trim().is_empty() {
                        continue;
                    }
                    let anchor_rect = Rect::new(span.x, line.y - y_off, span.w.max(24.0), line.h);
                    nr.selection = Some(NovelSelection {
                        block_idx: blk.block_idx,
                        start_char: ws,
                        end_char: we,
                        text: word,
                        anchor_rect,
                        expanded_para: false,
                    });
                    self.needs_redraw = true;
                    return true;
                }
            }
        }
        false
    }

    pub fn novel_expand_selection_paragraph(&mut self) -> bool {
        let Some(nr) = self.novel_reader.as_mut() else { return false };
        let Some(sel) = nr.selection.as_mut() else { return false };
        let Some(doc) = nr.doc.as_ref() else { return false };
        let full = match doc.blocks.get(sel.block_idx) {
            Some(NovelBlock::Heading { runs, .. })
            | Some(NovelBlock::Paragraph { runs })
            | Some(NovelBlock::Blockquote { runs }) => hash_str_slice_len(runs),
            _ => return false,
        };
        let char_len = full.chars().count();
        sel.start_char = 0;
        sel.end_char = char_len;
        sel.text = full.trim().to_string();
        sel.expanded_para = true;
        self.needs_redraw = true;
        true
    }

    pub fn novel_copy_selection(&mut self) -> bool {
        let Some(text) = self.novel_reader.as_ref().and_then(|n| n.selection.as_ref()).map(|s| s.text.clone()) else {
            return false;
        };
        self.cmds.push(AppCmd::CopyToClipboard {
            label: "Novel text".into(),
            text,
        });
        if let Some(nr) = self.novel_reader.as_mut() {
            nr.selection = None;
        }
        self.toast(self.tr("Copied"));
        self.needs_redraw = true;
        true
    }

    pub fn novel_lookup_selection(&mut self) -> bool {
        let Some(text) = self.novel_reader.as_ref().and_then(|n| n.selection.as_ref()).map(|s| s.text.clone()) else {
            return false;
        };
        let q = text.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        let encoded = percent_encode_component(&q);
        let url = format!("https://en.wiktionary.org/wiki/{encoded}");
        self.cmds.push(AppCmd::OpenInBrowser { url: Secret(url) });
        if let Some(nr) = self.novel_reader.as_mut() {
            nr.selection = None;
        }
        self.needs_redraw = true;
        true
    }

    // =========================================================================
    // Layout Rects for HUD, Sheet, Footer & Selection Pill
    // =========================================================================

    pub fn novel_hud_top(&self) -> NovelHudTop {
        let d = self.density;
        let w = self.width;
        let pad = 12.0 * d;
        let bar_h = 52.0 * d;
        let bar = Rect::new(pad, self.top_ins + 8.0 * d, (w - 2.0 * pad).max(160.0 * d), bar_h);
        let btn = 44.0 * d;
        let back = Rect::new(bar.x + 4.0 * d, bar.y + (bar_h - btn) * 0.5, btn, btn);
        let chapters = Rect::new(bar.x + bar.w - btn - 4.0 * d, bar.y + (bar_h - btn) * 0.5, btn, btn);
        let has_tl = self.novel_reader.as_ref().is_some_and(|n| n.has_translation);
        let tl_btn = has_tl.then(|| {
            let tw = 74.0 * d;
            let th = 30.0 * d;
            Rect::new(chapters.x - tw - 4.0 * d, bar.y + (bar_h - th) * 0.5, tw, th)
        });
        let title_x = back.x + back.w + 6.0 * d;
        let right_bound = tl_btn.map_or(chapters.x, |r| r.x);
        let title_w = (right_bound - title_x - 6.0 * d).max(40.0 * d);
        NovelHudTop { bar, back, chapters, tl_btn, title_x, title_w }
    }

    pub fn novel_hud_bot(&self) -> NovelHudBot {
        let d = self.density;
        let w = self.width;
        let pad = 12.0 * d;
        let bar_h = 56.0 * d;
        let bar = Rect::new(
            pad,
            self.height - self.bot_ins - bar_h - 10.0 * d,
            (w - 2.0 * pad).max(160.0 * d),
            bar_h,
        );
        let btn = 44.0 * d;
        let cy = bar.y + (bar_h - btn) * 0.5;
        let prev_ch = Rect::new(bar.x + 4.0 * d, cy, btn, btn);
        let aa_btn = Rect::new(bar.x + bar.w - btn - 4.0 * d, cy, btn, btn);
        let next_ch = Rect::new(aa_btn.x - btn - 2.0 * d, cy, btn, btn);
        let track_x = prev_ch.x + prev_ch.w + 10.0 * d;
        let track_w = (next_ch.x - track_x - 10.0 * d).max(40.0 * d);
        let track = Rect::new(track_x, bar.y + 8.0 * d, track_w, bar_h - 16.0 * d);
        NovelHudBot { bar, prev_ch, next_ch, track, aa_btn }
    }

    pub fn novel_sheet_rect(&self) -> Rect {
        let d = self.density;
        let w = self.width.min(480.0 * d);
        let h = 392.0 * d;
        let x = (self.width - w) * 0.5;
        let y = (self.height - self.bot_ins - h - 8.0 * d).max(self.top_ins + 16.0 * d);
        Rect::new(x, y, w, h)
    }

    pub fn novel_sheet_controls(&self) -> Vec<(Rect, NovelSheetControl)> {
        let d = self.density;
        let p = self.novel_sheet_rect();
        let pad = 18.0 * d;
        let inner_w = p.w - 2.0 * pad;
        let mut out = Vec::with_capacity(14);
        let mut y = p.y + 42.0 * d;

        // Mode segmented pill: Scroll | Paged
        let seg_h = 36.0 * d;
        let half = (inner_w - 6.0 * d) * 0.5;
        out.push((Rect::new(p.x + pad, y, half, seg_h), NovelSheetControl::ModeScroll));
        out.push((Rect::new(p.x + pad + half + 6.0 * d, y, half, seg_h), NovelSheetControl::ModePaged));
        y += seg_h + 14.0 * d;

        // Theme swatches: Light | Sepia | Dark | AMOLED
        let sw_h = 36.0 * d;
        let sw_gap = 6.0 * d;
        let sw_w = (inner_w - 3.0 * sw_gap) / 4.0;
        for (i, t) in NovelTheme::ALL.iter().enumerate() {
            out.push((Rect::new(p.x + pad + i as f32 * (sw_w + sw_gap), y, sw_w, sw_h), NovelSheetControl::Theme(*t)));
        }
        y += sw_h + 14.0 * d;

        // Font toggle: Serif | Sans
        out.push((Rect::new(p.x + pad, y, half, seg_h), NovelSheetControl::FontSerif));
        out.push((Rect::new(p.x + pad + half + 6.0 * d, y, half, seg_h), NovelSheetControl::FontSans));
        y += seg_h + 14.0 * d;

        // 4 stepper rows: Font size, Line height, Margins, Para spacing
        let row_h = 38.0 * d;
        let btn_w = 42.0 * d;
        let plus_x = p.x + p.w - pad - btn_w;
        let minus_x = plus_x - 86.0 * d - btn_w;
        let pairs = [
            (NovelSheetControl::FontSizeMinus, NovelSheetControl::FontSizePlus),
            (NovelSheetControl::LineHeightMinus, NovelSheetControl::LineHeightPlus),
            (NovelSheetControl::MarginMinus, NovelSheetControl::MarginPlus),
            (NovelSheetControl::ParaSpacingMinus, NovelSheetControl::ParaSpacingPlus),
        ];
        for (m, pl) in pairs {
            out.push((Rect::new(minus_x, y + 3.0 * d, btn_w, row_h - 6.0 * d), m));
            out.push((Rect::new(plus_x, y + 3.0 * d, btn_w, row_h - 6.0 * d), pl));
            y += row_h;
        }

        // Keep screen on toggle row
        out.push((Rect::new(p.x + pad, y + 4.0 * d, inner_w, 38.0 * d), NovelSheetControl::KeepAwake));
        out
    }

    pub fn novel_selection_pill(&self) -> Option<NovelSelPill> {
        let sel = self.novel_reader.as_ref()?.selection.as_ref()?;
        let d = self.density;
        let pw = (246.0 * d).min(self.width - 24.0 * d);
        let ph = 38.0 * d;
        let mut x = sel.anchor_rect.x + (sel.anchor_rect.w - pw) * 0.5;
        x = x.clamp(12.0 * d, (self.width - pw - 12.0 * d).max(12.0 * d));
        let above = sel.anchor_rect.y - ph - 10.0 * d;
        let y = if above >= self.top_ins + 12.0 * d {
            above
        } else {
            (sel.anchor_rect.y + sel.anchor_rect.h + 10.0 * d)
                .min(self.height - self.bot_ins - ph - 12.0 * d)
        };
        let third = pw / 3.0;
        Some(NovelSelPill {
            pill: Rect::new(x, y, pw, ph),
            copy: Rect::new(x, y, third, ph),
            expand: Rect::new(x + third, y, third, ph),
            lookup: Rect::new(x + 2.0 * third, y, third, ph),
        })
    }

    pub fn novel_footer_next_rect(&self) -> Option<Rect> {
        if self.novel_paged() {
            return None;
        }
        let nr = self.novel_reader.as_ref()?;
        if nr.doc.is_none() || !nr.has_next_chapter() {
            return None;
        }
        let d = self.density;
        let bw = (228.0 * d).min(self.width - 48.0 * d);
        let bh = 44.0 * d;
        let doc_y = nr.layout.total_h + 22.0 * d;
        Some(Rect::new(
            (self.width - bw) * 0.5,
            doc_y - nr.scroll_y - nr.pull_next * 0.45,
            bw,
            bh,
        ))
    }

    pub fn novel_error_retry_rect(&self) -> Rect {
        let d = self.density;
        let bw = 136.0 * d;
        let bh = 42.0 * d;
        Rect::new((self.width - bw) * 0.5, self.height * 0.5 + 28.0 * d, bw, bh)
    }

    pub fn novel_current_chapter_web_url(&self) -> Option<String> {
        let nr = self.novel_reader.as_ref()?;
        if nr.manga.source_id == crate::model::LOCAL_NOVEL_SOURCE_ID {
            return None;
        }
        let raw = nr.chapter()?.url.trim();
        if raw.is_empty()
            || raw.starts_with("file://")
            || raw.starts_with(crate::novel::EPUB_SCHEME)
        {
            return None;
        }
        if raw.starts_with("http://") || raw.starts_with("https://") {
            return Some(raw.to_string());
        }
        let base = self
            .sources
            .iter()
            .find(|s| s.id == nr.manga.source_id)
            .map(|s| s.base_url.trim().trim_end_matches('/'))
            .filter(|b| b.starts_with("http://") || b.starts_with("https://"))?;
        Some(format!("{base}/{}", raw.trim_start_matches('/')))
    }

    pub fn novel_error_open_browser_rect(&self) -> Option<Rect> {
        self.novel_current_chapter_web_url()?;
        let d = self.density;
        let retry = self.novel_error_retry_rect();
        let bw = 176.0 * d;
        let bh = 42.0 * d;
        Some(Rect::new(
            (self.width - bw) * 0.5,
            retry.y + retry.h + 12.0 * d,
            bw,
            bh,
        ))
    }

    // =========================================================================
    // Input Handlers (Tap, Drag, Scroll, Wheel, Keys)
    // =========================================================================

    pub fn novel_chapters_row_h(&self) -> f32 {
        48.0 * self.density
    }

    pub fn novel_chapters_sheet_rect(&self) -> Rect {
        let d = self.density;
        let w = self.width.min(440.0 * d);
        let h = (self.height * 0.62).clamp(240.0 * d, 520.0 * d);
        let x = (self.width - w) * 0.5;
        let y = (self.height - self.bot_ins - h - 10.0 * d).max(self.top_ins + 16.0 * d);
        Rect::new(x, y, w, h)
    }

    pub fn novel_chapters_max_scroll(&self) -> f32 {
        let Some(nr) = self.novel_reader.as_ref() else { return 0.0 };
        let header_h = 44.0 * self.density;
        let list_h = (self.novel_chapters_sheet_rect().h - header_h).max(1.0);
        let total = nr.chapters.len() as f32 * self.novel_chapters_row_h();
        (total - list_h).max(0.0)
    }

    pub fn handle_novel_tap(&mut self, x: f32, y: f32, now_ms: u64, db: &MangaDb) {
        if self.novel_reader.as_ref().is_some_and(|n| n.chapters_open) {
            let p = self.novel_chapters_sheet_rect();
            if !p.contains(x, y) {
                if let Some(nr) = self.novel_reader.as_mut() {
                    nr.chapters_open = false;
                }
                self.needs_redraw = true;
                return;
            }
            let header_h = 44.0 * self.density;
            let row_h = self.novel_chapters_row_h();
            if y >= p.y + header_h {
                let rel_y = (y - (p.y + header_h)) + self.novel_reader.as_ref().map(|n| n.chapters_scroll).unwrap_or(0.0);
                let idx = (rel_y / row_h).floor() as usize;
                let (cur_idx, count) = self
                    .novel_reader
                    .as_ref()
                    .map(|n| (n.chapter_idx, n.chapters.len()))
                    .unwrap_or((0, 0));
                if idx < count {
                    if let Some(nr) = self.novel_reader.as_mut() {
                        nr.chapters_open = false;
                        nr.hud_visible = false;
                    }
                    if idx != cur_idx {
                        let delta = idx as isize - cur_idx as isize;
                        let _ = self.novel_switch_chapter(delta, false, now_ms as i64, db);
                    }
                    self.needs_redraw = true;
                }
            }
            return;
        }
        if self.novel_reader.as_ref().is_some_and(|n| n.sheet_open) {
            let p = self.novel_sheet_rect();
            if !p.contains(x, y) {
                if let Some(nr) = self.novel_reader.as_mut() {
                    nr.sheet_open = false;
                }
                self.needs_redraw = true;
                return;
            }
            for (r, ctrl) in self.novel_sheet_controls() {
                if r.contains(x, y) {
                    self.novel_adjust_typography(ctrl, db);
                    return;
                }
            }
            return;
        }

        if let Some(sp) = self.novel_selection_pill() {
            if sp.copy.contains(x, y) {
                self.novel_copy_selection();
                return;
            }
            if sp.expand.contains(x, y) {
                self.novel_expand_selection_paragraph();
                return;
            }
            if sp.lookup.contains(x, y) {
                self.novel_lookup_selection();
                return;
            }
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.selection = None;
            }
            self.needs_redraw = true;
            return;
        }

        if self.novel_reader.as_ref().is_some_and(|n| n.error.is_some()) {
            let retry = self.novel_error_retry_rect();
            if retry.contains(x, y) {
                let _ = self.novel_switch_chapter(0, false, now_ms as i64, db);
                return;
            }
            if self.novel_error_open_browser_rect().is_some_and(|r| r.contains(x, y)) {
                if let Some(url) = self.novel_current_chapter_web_url() {
                    let title = self
                        .novel_reader
                        .as_ref()
                        .map(|n| n.manga.title.clone())
                        .unwrap_or_default();
                    self.cmds.push(AppCmd::OpenWebView { url, title });
                    self.needs_redraw = true;
                    return;
                }
            }
        }

        let hud_on = self.novel_reader.as_ref().is_some_and(|n| n.hud_visible);
        if hud_on {
            let top = self.novel_hud_top();
            if top.bar.contains(x, y) {
                if top.back.contains(x, y) {
                    self.handle_back(db);
                } else if top.chapters.contains(x, y) {
                    self.novel_open_chapter_jump();
                } else if top.tl_btn.is_some_and(|r| r.contains(x, y)) {
                    self.novel_toggle_translated(db);
                }
                return;
            }
            let bot = self.novel_hud_bot();
            if bot.bar.contains(x, y) {
                if bot.prev_ch.contains(x, y) {
                    let _ = self.novel_switch_chapter(1, false, now_ms as i64, db);
                } else if bot.next_ch.contains(x, y) {
                    let _ = self.novel_switch_chapter(-1, false, now_ms as i64, db);
                } else if bot.aa_btn.contains(x, y) {
                    if let Some(nr) = self.novel_reader.as_mut() {
                        nr.sheet_open = true;
                    }
                    self.needs_redraw = true;
                } else if bot.track.contains(x, y) {
                    let frac = ((x - bot.track.x) / bot.track.w.max(1.0)).clamp(0.0, 1.0);
                    self.novel_scrub_to(frac, now_ms as i64, db);
                }
                return;
            }
        }

        if let Some(footer) = self.novel_footer_next_rect() {
            if footer.contains(x, y) {
                let _ = self.novel_switch_chapter(-1, false, now_ms as i64, db);
                return;
            }
        }

        // Desktop double-click selects word under cursor.
        if self.desktop {
            let is_dbl = self
                .novel_reader
                .as_ref()
                .is_some_and(|n| {
                    now_ms.saturating_sub(n.last_click_ms) <= 340
                        && (x - n.last_click_pos.0).hypot(y - n.last_click_pos.1) <= 10.0 * self.density
                });
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.last_click_ms = now_ms;
                nr.last_click_pos = (x, y);
            }
            if is_dbl && self.novel_select_word_at(x, y) {
                return;
            }
        }

        if self.novel_paged() && !hud_on {
            if x < self.width * 0.28 {
                self.novel_step_page(-1, now_ms as i64, db);
                return;
            }
            if x > self.width * 0.72 {
                self.novel_step_page(1, now_ms as i64, db);
                return;
            }
        }

        if let Some(nr) = self.novel_reader.as_mut() {
            nr.hud_visible = !nr.hud_visible;
        }
        self.needs_redraw = true;
    }

    pub fn novel_scrub_to(&mut self, frac: f32, now_ms: i64, db: &MangaDb) {
        let f = frac.clamp(0.0, 1.0);
        let paged = self.novel_paged();
        if let Some(nr) = self.novel_reader.as_mut() {
            nr.scroll_vel = 0.0;
            nr.selection = None;
            if paged {
                let n = nr.layout.pages.len();
                nr.current_page = if n <= 1 { 0 } else { (f * (n - 1) as f32).round() as usize };
            } else {
                nr.scroll_y = (f * nr.max_scroll).clamp(0.0, nr.max_scroll);
            }
            nr.progress_dirty = true;
        }
        self.save_novel_progress(now_ms, db);
        self.needs_redraw = true;
    }

    pub fn novel_open_chapter_jump(&mut self) {
        let row_h = self.novel_chapters_row_h();
        let header_h = 44.0 * self.density;
        let list_h = (self.novel_chapters_sheet_rect().h - header_h).max(1.0);
        let max_s = self.novel_chapters_max_scroll();
        if let Some(nr) = self.novel_reader.as_mut() {
            nr.chapters_open = !nr.chapters_open;
            nr.sheet_open = false;
            nr.selection = None;
            if nr.chapters_open {
                let target = nr.chapter_idx as f32 * row_h - (list_h - row_h) * 0.5;
                nr.chapters_scroll = target.clamp(0.0, max_s);
            }
        }
        self.needs_redraw = true;
    }

    pub fn novel_wheel(&mut self, dy: f32, now_ms: i64, db: &MangaDb) -> bool {
        if self.screen != Screen::NovelReader {
            return false;
        }
        if self.novel_reader.as_ref().is_some_and(|n| n.chapters_open) {
            let max_s = self.novel_chapters_max_scroll();
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.chapters_scroll = (nr.chapters_scroll - dy).clamp(0.0, max_s);
            }
            self.needs_redraw = true;
            return true;
        }
        if self.novel_reader.as_ref().is_some_and(|n| n.sheet_open) {
            return true;
        }
        if self.novel_paged() {
            let notch = 60.0 * self.density;
            if self.reader_wheel_acc.signum() != dy.signum() {
                self.reader_wheel_acc = 0.0;
            }
            self.reader_wheel_acc += dy;
            if self.reader_wheel_acc.abs() + 0.01 >= notch {
                let forward = self.reader_wheel_acc < 0.0;
                self.reader_wheel_acc = 0.0;
                self.novel_step_page(if forward { 1 } else { -1 }, now_ms, db);
            }
            return true;
        }
        let thresh = self.novel_pull_next_threshold();
        let mut advance_next = false;
        if let Some(nr) = self.novel_reader.as_mut() {
            nr.selection = None;
            let max_s = nr.max_scroll.max(0.0);
            let next_y = nr.scroll_y - dy;
            if next_y > max_s && dy < 0.0 && nr.has_next_chapter() && !nr.loading {
                nr.scroll_y = max_s;
                nr.pull_next = (nr.pull_next + (next_y - max_s) * 0.65).clamp(0.0, 120.0 * self.density);
                if nr.pull_next >= thresh {
                    advance_next = true;
                }
            } else {
                if dy > 0.0 {
                    nr.pull_next = 0.0;
                }
                nr.scroll_y = next_y.clamp(0.0, max_s);
            }
            nr.progress_dirty = true;
        }
        if advance_next {
            let _ = self.novel_switch_chapter(-1, false, now_ms, db);
            return true;
        }
        self.maybe_prefetch_next_novel_chapter();
        self.save_novel_progress(now_ms, db);
        self.needs_redraw = true;
        true
    }

    pub fn novel_key(&mut self, key: ReaderKey, now_ms: i64, db: &MangaDb) -> bool {
        if self.screen != Screen::NovelReader {
            return false;
        }
        use ReaderKey::*;
        if self.novel_paged() {
            match key {
                Right | Down | PageDown | Space => self.novel_step_page(1, now_ms, db),
                Left | Up | PageUp => self.novel_step_page(-1, now_ms, db),
                Home => {
                    self.novel_scrub_to(0.0, now_ms, db);
                    true
                }
                End => {
                    self.novel_scrub_to(1.0, now_ms, db);
                    true
                }
            }
        } else {
            let step = self.height * 0.82;
            let mut advance_next = false;
            if let Some(nr) = self.novel_reader.as_mut() {
                nr.selection = None;
                nr.scroll_vel = 0.0;
                nr.pull_next = 0.0;
                let max_s = nr.max_scroll.max(0.0);
                if matches!(key, Down | PageDown | Space | Right)
                    && nr.scroll_y >= max_s - 1.0
                    && nr.has_next_chapter()
                    && !nr.loading
                {
                    advance_next = true;
                } else {
                    nr.scroll_y = match key {
                        Down | PageDown | Space | Right => nr.scroll_y + step,
                        Up | PageUp | Left => nr.scroll_y - step,
                        Home => 0.0,
                        End => max_s,
                    }
                    .clamp(0.0, max_s);
                    nr.progress_dirty = true;
                }
            }
            if advance_next {
                let _ = self.novel_switch_chapter(-1, false, now_ms, db);
                return true;
            }
            self.maybe_prefetch_next_novel_chapter();
            self.save_novel_progress(now_ms, db);
            self.needs_redraw = true;
            true
        }
    }

    pub fn wants_page_key(&self, key: &str) -> bool {
        self.reader.as_ref().is_some_and(|r| r.wants_page_key(key))
            || self.novel_reader.as_ref().is_some_and(|nr| nr.image_urls.contains_key(key))
    }

    pub fn protected_page_keys(&self) -> Vec<String> {
        if let Some(r) = self.reader.as_ref() {
            r.protected_page_keys(self.is_dual_page_active())
        } else if let Some(nr) = self.novel_reader.as_ref() {
            nr.image_urls.keys().cloned().collect()
        } else {
            Vec::new()
        }
    }

    pub fn priority_page_keys(&self) -> Vec<String> {
        if let Some(r) = self.reader.as_ref() {
            r.priority_page_keys(self.is_dual_page_active())
        } else {
            self.protected_page_keys()
        }
    }

    pub fn novel_hold_pending(&self) -> bool {
        self.screen == Screen::NovelReader
            && self
                .novel_reader
                .as_ref()
                .is_some_and(|n| !n.sheet_open && !n.chapters_open && !n.hud_visible && n.doc.is_some())
    }
}
