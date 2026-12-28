//! Light Novel rich-text document IR, HTML-to-block parser, and local EPUB 2/3 & TXT reader.
//!
//! Pure Rust, zero `unsafe`, zero GUI dependencies — shared by the future GPU novel reader,
//! `holo-translate`, LNReader JS plugins, and local `.epub`/`.txt` imports.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::local::parse_chapter_number;
use crate::model::{ChapterItem, LOCAL_NOVEL_SOURCE_ID, MangaItem, MediaKind};

/// URL scheme for cover & inline illustration resources stored inside a local `.epub` archive:
/// `epub://<absolute_path_to_epub>#<normalized_zip_entry_path>`.
pub const EPUB_SCHEME: &str = "epub://";

const MAX_XHTML_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RESOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TXT_BYTES: u64 = 32 * 1024 * 1024;

// =========================================================================
// Rich-Text Document IR
// =========================================================================

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NovelDocument {
    pub blocks: Vec<NovelBlock>,
}

impl NovelDocument {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Plain-text projection across all textual blocks (useful for word count & search).
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for block in &self.blocks {
            match block {
                NovelBlock::Heading { runs, .. }
                | NovelBlock::Paragraph { runs }
                | NovelBlock::Blockquote { runs } => {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    for r in runs {
                        out.push_str(&r.text);
                    }
                }
                NovelBlock::Divider => {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str("***");
                }
                NovelBlock::Image { alt, .. } if !alt.is_empty() => {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(alt);
                }
                NovelBlock::Table { rows } => {
                    for row in rows {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        for (ci, cell) in row.iter().enumerate() {
                            if ci > 0 {
                                out.push_str(" | ");
                            }
                            for r in cell {
                                out.push_str(&r.text);
                            }
                        }
                    }
                }
                NovelBlock::Image { .. } => {}
            }
        }
        out
    }

    pub fn word_count(&self) -> usize {
        let mut total = 0usize;
        for block in &self.blocks {
            match block {
                NovelBlock::Heading { runs, .. }
                | NovelBlock::Paragraph { runs }
                | NovelBlock::Blockquote { runs } => {
                    for r in runs {
                        total += r.text.split_whitespace().count();
                    }
                }
                NovelBlock::Table { rows } => {
                    for row in rows {
                        for cell in row {
                            for r in cell {
                                total += r.text.split_whitespace().count();
                            }
                        }
                    }
                }
                NovelBlock::Divider | NovelBlock::Image { .. } => {}
            }
        }
        total
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NovelBlock {
    Heading { level: u8, runs: Vec<TextRun> },
    Paragraph { runs: Vec<TextRun> },
    Blockquote { runs: Vec<TextRun> },
    Divider,
    Image { url: String, alt: String },
    Table { rows: Vec<Vec<Vec<TextRun>>> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
}

impl TextRun {
    fn same_style(&self, other: &TextStyle) -> bool {
        self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.strike == other.strike
            && self.code == other.code
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TextStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    code: bool,
}

// =========================================================================
// HTML Entity Decoding & URL Resolution
// =========================================================================

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = input[i + 1..].find(';') {
                if semi_rel > 0 && semi_rel <= 12 {
                    let ent = &input[i + 1..i + 1 + semi_rel];
                    if let Some(decoded) = resolve_entity(ent) {
                        out.push_str(&decoded);
                        i += semi_rel + 2;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn resolve_entity(ent: &str) -> Option<String> {
    if let Some(num) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        let code = u32::from_str_radix(num, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(num) = ent.strip_prefix('#') {
        let code = num.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    let s = match ent {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ensp" | "emsp" | "thinsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "times" => "×",
        "divide" => "÷",
        "middot" => "·",
        "bull" => "•",
        "star" => "★",
        _ => return None,
    };
    Some(s.to_string())
}

/// Builds an `epub://<file>#<entry>` URL for a normalized archive entry.
pub fn epub_url(file: &Path, entry: &str) -> String {
    let clean = normalize_zip_path(entry);
    format!("{EPUB_SCHEME}{}#{clean}", file.to_string_lossy())
}

/// Parses an `epub://<file>#<entry>` URL back into `(archive_path, entry_path)`.
pub fn parse_epub_url(url: &str) -> Option<(PathBuf, String)> {
    let rest = url.strip_prefix(EPUB_SCHEME)?;
    let (file_part, entry_part) = rest.rsplit_once('#')?;
    if file_part.is_empty() || entry_part.is_empty() {
        return None;
    }
    let entry = normalize_zip_path(&percent_decode(entry_part));
    if entry.is_empty() {
        return None;
    }
    Some((PathBuf::from(file_part), entry))
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Normalizes a zip internal path, collapsing `.` and `..` safely so traversal cannot escape.
pub fn normalize_zip_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let stripped = replaced.split('#').next().unwrap_or("").split('?').next().unwrap_or("");
    let mut parts: Vec<&str> = Vec::new();
    for seg in stripped.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                let _ = parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn zip_parent(entry: &str) -> &str {
    entry.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

fn resolve_zip_href(base_dir: &str, href: &str) -> String {
    let clean_href = percent_decode(href.split('#').next().unwrap_or("").split('?').next().unwrap_or(""));
    if base_dir.is_empty() {
        normalize_zip_path(&clean_href)
    } else if clean_href.starts_with('/') {
        normalize_zip_path(clean_href.trim_start_matches('/'))
    } else {
        normalize_zip_path(&format!("{base_dir}/{clean_href}"))
    }
}

/// Resolves an `<img src>` URL against an optional `base_url` (`epub://...#...` or `http(s)://...`).
pub fn resolve_resource_url(src: &str, base_url: Option<&str>) -> String {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let low = trimmed.to_ascii_lowercase();
    if low.starts_with("http://")
        || low.starts_with("https://")
        || low.starts_with("data:")
        || low.starts_with("epub://")
        || low.starts_with("file://")
    {
        return trimmed.to_string();
    }
    let Some(base) = base_url else {
        return trimmed.to_string();
    };
    if let Some((epub_file, entry)) = parse_epub_url(base) {
        let resolved = resolve_zip_href(zip_parent(&entry), trimmed);
        return epub_url(&epub_file, &resolved);
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        let scheme = if base.to_ascii_lowercase().starts_with("http://") { "http" } else { "https" };
        return format!("{scheme}://{rest}");
    }
    if trimmed.starts_with('/') {
        if let Some(scheme_end) = base.find("://") {
            let after_scheme = &base[scheme_end + 3..];
            let origin_end = after_scheme.find('/').map(|i| scheme_end + 3 + i).unwrap_or(base.len());
            return format!("{}{}", &base[..origin_end], trimmed);
        }
        return trimmed.to_string();
    }
    if base.to_ascii_lowercase().starts_with("http://") || base.to_ascii_lowercase().starts_with("https://") {
        let without_q = base.split('#').next().unwrap_or(base).split('?').next().unwrap_or(base);
        let dir = if without_q.ends_with('/') {
            without_q
        } else {
            let scheme_end = without_q.find("://").map(|i| i + 3).unwrap_or(0);
            match without_q[scheme_end..].rfind('/') {
                Some(idx) => &without_q[..scheme_end + idx + 1],
                None => return format!("{without_q}/{trimmed}"),
            }
        };
        return format!("{dir}{trimmed}");
    }
    trimmed.to_string()
}

// =========================================================================
// HTML -> NovelDocument Parser
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContainerKind {
    Paragraph,
    Heading(u8),
    Blockquote,
    ListItem,
}

struct HtmlParser<'a> {
    base_url: Option<&'a str>,
    blocks: Vec<NovelBlock>,
    cur_runs: Vec<TextRun>,
    cur_kind: Option<ContainerKind>,
    style_stack: Vec<(&'static str, TextStyle)>,
    blockquote_depth: usize,
    list_stack: Vec<(bool, usize)>, // (ordered, counter)
    in_table: bool,
    table_rows: Vec<Vec<Vec<TextRun>>>,
    cur_row: Vec<Vec<TextRun>>,
    in_cell: bool,
    cell_runs: Vec<TextRun>,
}

impl<'a> HtmlParser<'a> {
    fn new(base_url: Option<&'a str>) -> Self {
        Self {
            base_url,
            blocks: Vec::new(),
            cur_runs: Vec::new(),
            cur_kind: None,
            style_stack: Vec::new(),
            blockquote_depth: 0,
            list_stack: Vec::new(),
            in_table: false,
            table_rows: Vec::new(),
            cur_row: Vec::new(),
            in_cell: false,
            cell_runs: Vec::new(),
        }
    }

    fn current_style(&self) -> TextStyle {
        self.style_stack.last().map(|(_, s)| *s).unwrap_or_default()
    }

    fn push_style(&mut self, tag: &'static str, mutate: impl FnOnce(&mut TextStyle)) {
        let mut s = self.current_style();
        mutate(&mut s);
        self.style_stack.push((tag, s));
    }

    fn pop_style(&mut self, tag: &str) {
        if let Some(pos) = self.style_stack.iter().rposition(|(t, _)| *t == tag) {
            self.style_stack.truncate(pos);
        }
    }

    fn active_runs_mut(&mut self) -> &mut Vec<TextRun> {
        if self.in_cell {
            &mut self.cell_runs
        } else {
            &mut self.cur_runs
        }
    }

    fn push_text(&mut self, raw: &str) {
        let decoded = decode_html_entities(raw);
        let style = self.current_style();
        let target = self.active_runs_mut();
        let preserve_ws = style.code;
        if preserve_ws {
            if decoded.is_empty() {
                return;
            }
            append_run(target, &decoded, style);
            return;
        }
        let mut collapsed = String::with_capacity(decoded.len());
        let mut last_ws = target
            .last()
            .is_some_and(|r| r.text.ends_with(' ') || r.text.ends_with('\n'));
        for ch in decoded.chars() {
            if ch.is_whitespace() {
                if !last_ws && !target.is_empty() || (!collapsed.is_empty() && !last_ws) {
                    collapsed.push(' ');
                    last_ws = true;
                }
            } else {
                collapsed.push(ch);
                last_ws = false;
            }
        }
        if !collapsed.is_empty() {
            append_run(target, &collapsed, style);
        }
    }

    fn push_newline(&mut self) {
        let style = self.current_style();
        let target = self.active_runs_mut();
        if target.is_empty() {
            return;
        }
        if let Some(last) = target.last_mut() {
            while last.text.ends_with(' ') {
                last.text.pop();
            }
        }
        append_run(target, "\n", style);
    }

    fn flush_block(&mut self) {
        if self.in_cell {
            return;
        }
        let mut runs = std::mem::take(&mut self.cur_runs);
        trim_runs(&mut runs);
        let kind = self.cur_kind.take();
        if runs.is_empty() {
            return;
        }
        let block = match kind {
            Some(ContainerKind::Heading(level)) => NovelBlock::Heading { level, runs },
            Some(ContainerKind::Blockquote) => NovelBlock::Blockquote { runs },
            Some(ContainerKind::ListItem) => {
                if self.blockquote_depth > 0 {
                    NovelBlock::Blockquote { runs }
                } else {
                    NovelBlock::Paragraph { runs }
                }
            }
            Some(ContainerKind::Paragraph) | None => {
                if self.blockquote_depth > 0 {
                    NovelBlock::Blockquote { runs }
                } else {
                    NovelBlock::Paragraph { runs }
                }
            }
        };
        self.blocks.push(block);
    }

    fn finish_cell(&mut self) {
        if !self.in_cell {
            return;
        }
        self.in_cell = false;
        let mut runs = std::mem::take(&mut self.cell_runs);
        trim_runs(&mut runs);
        self.cur_row.push(runs);
    }

    fn finish_row(&mut self) {
        self.finish_cell();
        if !self.cur_row.is_empty() {
            let row = std::mem::take(&mut self.cur_row);
            self.table_rows.push(row);
        }
    }

    fn finish_table(&mut self) {
        if !self.in_table {
            return;
        }
        self.finish_row();
        self.in_table = false;
        let rows = std::mem::take(&mut self.table_rows);
        if !rows.is_empty() {
            self.blocks.push(NovelBlock::Table { rows });
        }
    }

    fn handle_open_tag(&mut self, tag: &str, attrs: &str) {
        match tag {
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "figure" | "figcaption" => {
                if !self.in_cell {
                    self.flush_block();
                    if self.cur_kind.is_none() {
                        self.cur_kind = Some(ContainerKind::Paragraph);
                    }
                } else if !self.cell_runs.is_empty() {
                    self.push_newline();
                }
            }
            "br" => self.push_newline(),
            "hr" => {
                self.flush_block();
                self.blocks.push(NovelBlock::Divider);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if !self.in_cell {
                    self.flush_block();
                    let lvl = tag.as_bytes()[1].saturating_sub(b'0').clamp(1, 6);
                    self.cur_kind = Some(ContainerKind::Heading(lvl));
                }
            }
            "blockquote" => {
                self.flush_block();
                self.blockquote_depth += 1;
                self.cur_kind = Some(ContainerKind::Blockquote);
            }
            "ul" => {
                self.flush_block();
                self.list_stack.push((false, 0));
            }
            "ol" => {
                self.flush_block();
                self.list_stack.push((true, 0));
            }
            "li" => {
                self.flush_block();
                self.cur_kind = Some(ContainerKind::ListItem);
                let prefix = if let Some((ordered, count)) = self.list_stack.last_mut() {
                    if *ordered {
                        *count += 1;
                        format!("{count}. ")
                    } else {
                        "• ".into()
                    }
                } else {
                    "• ".into()
                };
                let style = self.current_style();
                append_run(&mut self.cur_runs, &prefix, style);
            }
            "b" | "strong" => self.push_style("b", |s| s.bold = true),
            "i" | "em" | "cite" => self.push_style("i", |s| s.italic = true),
            "u" | "ins" => self.push_style("u", |s| s.underline = true),
            "s" | "del" | "strike" => self.push_style("s", |s| s.strike = true),
            "code" | "pre" | "tt" | "kbd" => self.push_style("code", |s| s.code = true),
            "img" => {
                let raw_src = attr_value(attrs, "src")
                    .or_else(|| attr_value(attrs, "data-src"))
                    .or_else(|| attr_value(attrs, "data-lazy-src"))
                    .unwrap_or_default();
                let alt = decode_html_entities(&attr_value(attrs, "alt").unwrap_or_default());
                let resolved = resolve_resource_url(&decode_html_entities(&raw_src), self.base_url);
                if !resolved.is_empty() {
                    if !self.in_cell {
                        self.flush_block();
                        self.blocks.push(NovelBlock::Image { url: resolved, alt });
                    } else if !alt.is_empty() {
                        self.push_text(&alt);
                    }
                }
            }
            "image" => {
                // SVG `<image xlink:href="...">` used in many Japanese/LN EPUB cover/insert wrappers.
                let raw_href = attr_value(attrs, "xlink:href")
                    .or_else(|| attr_value(attrs, "href"))
                    .unwrap_or_default();
                let resolved = resolve_resource_url(&decode_html_entities(&raw_href), self.base_url);
                if !resolved.is_empty() && !self.in_cell {
                    self.flush_block();
                    self.blocks.push(NovelBlock::Image { url: resolved, alt: String::new() });
                }
            }
            "table" => {
                self.flush_block();
                if self.in_table {
                    self.finish_table();
                }
                self.in_table = true;
            }
            "tr" if self.in_table => self.finish_row(),
            "td" | "th" if self.in_table => {
                self.finish_cell();
                self.in_cell = true;
                if tag == "th" {
                    self.push_style("th", |s| s.bold = true);
                }
            }
            _ => {}
        }
    }

    fn handle_close_tag(&mut self, tag: &str) {
        match tag {
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "figure" | "figcaption"
            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" => {
                if !self.in_cell {
                    self.flush_block();
                }
            }
            "blockquote" => {
                self.flush_block();
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
            }
            "ul" | "ol" => {
                self.flush_block();
                let _ = self.list_stack.pop();
            }
            "b" | "strong" => self.pop_style("b"),
            "i" | "em" | "cite" => self.pop_style("i"),
            "u" | "ins" => self.pop_style("u"),
            "s" | "del" | "strike" => self.pop_style("s"),
            "code" | "pre" | "tt" | "kbd" => self.pop_style("code"),
            "th" if self.in_table => {
                self.pop_style("th");
                self.finish_cell();
            }
            "td" if self.in_table => self.finish_cell(),
            "tr" if self.in_table => self.finish_row(),
            "table" if self.in_table => self.finish_table(),
            _ => {}
        }
    }
}

fn append_run(target: &mut Vec<TextRun>, text: &str, style: TextStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = target.last_mut() {
        if last.same_style(&style) {
            last.text.push_str(text);
            return;
        }
    }
    target.push(TextRun {
        text: text.to_string(),
        bold: style.bold,
        italic: style.italic,
        underline: style.underline,
        strike: style.strike,
        code: style.code,
    });
}

fn trim_runs(runs: &mut Vec<TextRun>) {
    while let Some(first) = runs.first_mut() {
        let trimmed = first.text.trim_start_matches([' ', '\t', '\r', '\n']);
        if trimmed.is_empty() {
            runs.remove(0);
        } else {
            if trimmed.len() != first.text.len() {
                first.text = trimmed.to_string();
            }
            break;
        }
    }
    while let Some(last) = runs.last_mut() {
        let trimmed = last.text.trim_end_matches([' ', '\t', '\r', '\n']);
        if trimmed.is_empty() {
            runs.pop();
        } else {
            if trimmed.len() != last.text.len() {
                last.text = trimmed.to_string();
            }
            break;
        }
    }
}

/// Parses EPUB XHTML or web-novel HTML into a structured [`NovelDocument`].
pub fn parse_chapter_html(html: &str, base_url: Option<&str>) -> NovelDocument {
    let mut parser = HtmlParser::new(base_url);
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut text_start = 0;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if i > text_start {
            parser.push_text(&html[text_start..i]);
        }
        // HTML comment `<!-- ... -->`
        if html[i..].starts_with("<!--") {
            let end = html[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        // Processing instruction / doctype / CDATA
        if html[i..].starts_with("<?") {
            let end = html[i + 2..].find("?>").map(|p| i + 2 + p + 2).unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        if html[i..].starts_with("<![CDATA[") {
            let end = html[i + 9..].find("]]>").map(|p| i + 9 + p).unwrap_or(bytes.len());
            parser.push_text(&html[i + 9..end]);
            i = (end + 3).min(bytes.len());
            text_start = i;
            continue;
        }
        if html[i..].starts_with("<!") {
            let end = find_tag_end(html, i + 2).map(|p| p + 1).unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        let Some(tag_end) = find_tag_end(html, i + 1) else {
            parser.push_text(&html[i..]);
            text_start = bytes.len();
            break;
        };
        let inside = html[i + 1..tag_end].trim();
        let next_i = tag_end + 1;
        if inside.is_empty() {
            i = next_i;
            text_start = i;
            continue;
        }
        if let Some(closing) = inside.strip_prefix('/') {
            let name = closing
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            parser.handle_close_tag(&name);
            i = next_i;
            text_start = i;
            continue;
        }
        let self_close = inside.ends_with('/');
        let inside = inside.trim_end_matches('/').trim();
        let (name_raw, attrs) = match inside.find(|c: char| c.is_whitespace()) {
            Some(sp) => (&inside[..sp], inside[sp..].trim()),
            None => (inside, ""),
        };
        let tag = name_raw.to_ascii_lowercase();

        // Skip raw-text non-content elements completely.
        if matches!(tag.as_str(), "script" | "style" | "head" | "noscript" | "title") && !self_close {
            let close_pat = format!("</{tag}");
            let mut search_from = next_i;
            let mut end_pos = bytes.len();
            while let Some(rel) = find_ascii_case_insensitive(&html[search_from..], &close_pat) {
                let candidate = search_from + rel;
                if let Some(ce) = html[candidate..].find('>') {
                    end_pos = candidate + ce + 1;
                    break;
                }
                search_from = candidate + close_pat.len();
            }
            i = end_pos;
            text_start = i;
            continue;
        }

        parser.handle_open_tag(&tag, attrs);
        i = next_i;
        text_start = i;
    }

    if text_start < bytes.len() {
        parser.push_text(&html[text_start..]);
    }
    parser.finish_table();
    parser.flush_block();
    NovelDocument { blocks: parser.blocks }
}

fn find_tag_end(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    for i in 0..=hb.len() - nb.len() {
        if hb[i..i + nb.len()]
            .iter()
            .zip(nb.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(i);
        }
    }
    None
}

/// Extracts an XML/HTML attribute value (case-insensitive name, single/double/unquoted).
fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let lower_name = name.to_ascii_lowercase();
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let k_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let key = &attrs[k_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let s = &attrs[v_start..i];
            if i < bytes.len() {
                i += 1;
            }
            s
        } else {
            let v_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            &attrs[v_start..i]
        };
        if key.eq_ignore_ascii_case(&lower_name) {
            return Some(val.to_string());
        }
    }
    None
}

// =========================================================================
// Plain-Text Novel Parsing & Chapter Splitting
// =========================================================================

fn looks_like_chapter_heading(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    for prefix in ["chapter ", "prologue", "epilogue", "interlude", "volume ", "part ", "act "] {
        if let Some(rest) = low.strip_prefix(prefix) {
            if prefix == "chapter " || prefix == "volume " || prefix == "part " || prefix == "act " {
                return rest.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit() || c == 'i' || c == 'v' || c == 'x');
            }
            return rest.is_empty() || rest.starts_with([':', '-', '—', '–', ' ']);
        }
    }
    trimmed.starts_with("第") && (trimmed.contains('章') || trimmed.contains('話') || trimmed.contains('回'))
}

/// Converts plain text into a [`NovelDocument`], splitting paragraphs on blank lines (or single
/// newlines when lines are long) and recognizing scene dividers like `***` / `---`.
pub fn parse_plain_text_chapter(text: &str) -> NovelDocument {
    let mut blocks = Vec::new();
    let mut para = String::new();
    let flush = |p: &mut String, out: &mut Vec<NovelBlock>| {
        let trimmed = p.trim();
        if trimmed.is_empty() {
            p.clear();
            return;
        }
        if is_divider_line(trimmed) {
            out.push(NovelBlock::Divider);
        } else {
            out.push(NovelBlock::Paragraph {
                runs: vec![TextRun {
                    text: trimmed.to_string(),
                    ..Default::default()
                }],
            });
        }
        p.clear();
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush(&mut para, &mut blocks);
            continue;
        }
        if is_divider_line(line) {
            flush(&mut para, &mut blocks);
            blocks.push(NovelBlock::Divider);
            continue;
        }
        if !para.is_empty() {
            para.push('\n');
        }
        para.push_str(line);
    }
    flush(&mut para, &mut blocks);
    NovelDocument { blocks }
}

fn is_divider_line(s: &str) -> bool {
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && compact
            .chars()
            .all(|c| matches!(c, '*' | '-' | '_' | '—' | '–' | '─' | '·' | '•' | '◇' | '◆'))
}

fn split_txt_chapters(text: &str) -> Vec<(String, String)> {
    let mut chapters: Vec<(String, String)> = Vec::new();
    let mut cur_title: Option<String> = None;
    let mut cur_body = String::new();
    let mut prev_blank = true;

    for line in text.lines() {
        let trimmed = line.trim();
        if prev_blank && looks_like_chapter_heading(trimmed) {
            if !cur_body.trim().is_empty() || cur_title.is_some() {
                chapters.push((
                    cur_title.take().unwrap_or_else(|| "Chapter 1".into()),
                    std::mem::take(&mut cur_body),
                ));
            }
            cur_title = Some(trimmed.to_string());
            prev_blank = false;
            continue;
        }
        prev_blank = trimmed.is_empty();
        cur_body.push_str(line);
        cur_body.push('\n');
    }

    if chapters.is_empty() {
        return vec![("Chapter 1".into(), text.to_string())];
    }
    if !cur_body.trim().is_empty() || cur_title.is_some() {
        chapters.push((
            cur_title.unwrap_or_else(|| format!("Chapter {}", chapters.len() + 1)),
            cur_body,
        ));
    }
    chapters
}

// =========================================================================
// EPUB 2 / 3 Package Parsing
// =========================================================================

struct EpubManifestItem {
    href: String,
    media_type: String,
    properties: String,
}

struct EpubPackage {
    title: Option<String>,
    author: Option<String>,
    description: Option<String>,
    genres: Vec<String>,
    cover_entry: Option<String>,
    spine_entries: Vec<String>,
    toc_titles: HashMap<String, String>,
}

fn read_zip_string<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    entry_path: &str,
    limit: u64,
) -> Result<String, String> {
    let bytes = read_zip_bytes(archive, entry_path, limit)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_zip_bytes<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    entry_path: &str,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let target = normalize_zip_path(entry_path);
    let idx = find_zip_entry_index(archive, &target)
        .ok_or_else(|| format!("Missing EPUB entry: {target}"))?;
    let file = archive.by_index(idx).map_err(|e| format!("EPUB read error: {e}"))?;
    if file.size() > limit {
        return Err(format!("EPUB entry exceeds size limit: {target}"));
    }
    let mut out = Vec::with_capacity(file.size().min(1024 * 1024) as usize);
    file.take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("EPUB read error: {e}"))?;
    if out.len() as u64 > limit {
        return Err(format!("EPUB entry exceeds size limit: {target}"));
    }
    Ok(out)
}

fn find_zip_entry_index<R: Read + std::io::Seek>(archive: &ZipArchive<R>, target: &str) -> Option<usize> {
    if let Some(idx) = archive.index_for_name(target) {
        return Some(idx);
    }
    let decoded = percent_decode(target);
    for i in 0..archive.len() {
        if let Some(name) = archive.name_for_index(i) {
            let norm = normalize_zip_path(name);
            if norm == target || norm.eq_ignore_ascii_case(target) || percent_decode(&norm) == decoded {
                return Some(i);
            }
        }
    }
    None
}

fn parse_epub_package<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Result<EpubPackage, String> {
    let container_xml = read_zip_string(archive, "META-INF/container.xml", 256 * 1024)?;
    let opf_path = extract_rootfile_path(&container_xml)
        .ok_or_else(|| "EPUB container.xml missing rootfile full-path".to_string())?;
    let opf_dir = zip_parent(&opf_path).to_string();
    let opf_xml = read_zip_string(archive, &opf_path, 2 * 1024 * 1024)?;

    let title = extract_first_tag_text(&opf_xml, "dc:title")
        .or_else(|| extract_first_tag_text(&opf_xml, "title"));
    let author = extract_first_tag_text(&opf_xml, "dc:creator")
        .or_else(|| extract_first_tag_text(&opf_xml, "creator"));
    let description = extract_first_tag_text(&opf_xml, "dc:description")
        .or_else(|| extract_first_tag_text(&opf_xml, "description"))
        .map(|d| parse_chapter_html(&d, None).plain_text());
    let genres = extract_all_tag_texts(&opf_xml, "dc:subject");

    // Extract manifest items and `<meta name="cover" content="id">`
    let mut manifest: HashMap<String, EpubManifestItem> = HashMap::new();
    let mut cover_id: Option<String> = None;
    let mut cover_entry: Option<String> = None;
    let mut ncx_entry: Option<String> = None;
    let mut nav_entry: Option<String> = None;
    let mut spine_ids: Vec<String> = Vec::new();
    let mut spine_toc_attr: Option<String> = None;

    for_each_xml_tag(&opf_xml, |tag, attrs, _self_close| {
        match tag {
            "meta" => {
                if attr_value(attrs, "name").is_some_and(|n| n.eq_ignore_ascii_case("cover")) {
                    if let Some(c) = attr_value(attrs, "content").filter(|s| !s.trim().is_empty()) {
                        cover_id = Some(c.trim().to_string());
                    }
                }
            }
            "item" => {
                let (Some(id), Some(href)) = (attr_value(attrs, "id"), attr_value(attrs, "href")) else {
                    return;
                };
                let resolved = resolve_zip_href(&opf_dir, &decode_html_entities(&href));
                let media_type = attr_value(attrs, "media-type").unwrap_or_default();
                let properties = attr_value(attrs, "properties").unwrap_or_default();
                if properties.split_whitespace().any(|p| p == "cover-image") {
                    cover_entry = Some(resolved.clone());
                }
                if properties.split_whitespace().any(|p| p == "nav") {
                    nav_entry = Some(resolved.clone());
                }
                if media_type.eq_ignore_ascii_case("application/x-dtbncx+xml") {
                    ncx_entry = Some(resolved.clone());
                }
                manifest.insert(
                    id,
                    EpubManifestItem {
                        href: resolved,
                        media_type,
                        properties,
                    },
                );
            }
            "spine" => {
                if let Some(toc) = attr_value(attrs, "toc").filter(|s| !s.is_empty()) {
                    spine_toc_attr = Some(toc);
                }
            }
            "itemref" => {
                if let Some(idref) = attr_value(attrs, "idref") {
                    spine_ids.push(idref);
                }
            }
            _ => {}
        }
    });

    if cover_entry.is_none() {
        if let Some(cid) = cover_id {
            if let Some(item) = manifest.get(&cid) {
                if item.media_type.starts_with("image/") || is_image_ext(&item.href) {
                    cover_entry = Some(item.href.clone());
                }
            }
        }
    }
    if ncx_entry.is_none() {
        if let Some(tid) = spine_toc_attr {
            ncx_entry = manifest.get(&tid).map(|i| i.href.clone());
        }
    }

    let spine_entries: Vec<String> = spine_ids
        .into_iter()
        .filter_map(|id| {
            let item = manifest.get(&id)?;
            if item.properties.split_whitespace().any(|p| p == "nav") {
                return None;
            }
            Some(item.href.clone())
        })
        .collect();

    let mut toc_titles = HashMap::new();
    if let Some(nav_path) = nav_entry {
        if let Ok(nav_xml) = read_zip_string(archive, &nav_path, 2 * 1024 * 1024) {
            parse_epub3_nav_toc(&nav_xml, zip_parent(&nav_path), &mut toc_titles);
        }
    }
    if let Some(ncx_path) = ncx_entry {
        if let Ok(ncx_xml) = read_zip_string(archive, &ncx_path, 2 * 1024 * 1024) {
            parse_ncx_toc(&ncx_xml, zip_parent(&ncx_path), &mut toc_titles);
        }
    }

    Ok(EpubPackage {
        title,
        author,
        description,
        genres,
        cover_entry,
        spine_entries,
        toc_titles,
    })
}

fn extract_rootfile_path(container_xml: &str) -> Option<String> {
    let mut found = None;
    for_each_xml_tag(container_xml, |tag, attrs, _| {
        if found.is_none() && (tag == "rootfile" || tag.ends_with(":rootfile")) {
            if let Some(fp) = attr_value(attrs, "full-path").filter(|s| !s.trim().is_empty()) {
                found = Some(normalize_zip_path(&decode_html_entities(&fp)));
            }
        }
    });
    found
}

fn for_each_xml_tag(xml: &str, mut f: impl FnMut(&str, &str, bool)) {
    let bytes = xml.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if xml[i..].starts_with("<!--") {
            i = xml[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(bytes.len());
            continue;
        }
        if xml[i..].starts_with("<?") {
            i = xml[i + 2..].find("?>").map(|p| i + 2 + p + 2).unwrap_or(bytes.len());
            continue;
        }
        if xml[i..].starts_with("<!") {
            i = find_tag_end(xml, i + 2).map(|p| p + 1).unwrap_or(bytes.len());
            continue;
        }
        let Some(end) = find_tag_end(xml, i + 1) else { break };
        let inside = xml[i + 1..end].trim();
        i = end + 1;
        if inside.is_empty() || inside.starts_with('/') {
            continue;
        }
        let self_close = inside.ends_with('/');
        let inside = inside.trim_end_matches('/').trim();
        let (name, attrs) = match inside.find(|c: char| c.is_whitespace()) {
            Some(sp) => (&inside[..sp], inside[sp..].trim()),
            None => (inside, ""),
        };
        f(&name.to_ascii_lowercase(), attrs, self_close);
    }
}

fn extract_first_tag_text(xml: &str, tag_name: &str) -> Option<String> {
    extract_all_tag_texts(xml, tag_name).into_iter().next()
}

fn extract_all_tag_texts(xml: &str, tag_name: &str) -> Vec<String> {
    let open_pat = format!("<{tag_name}");
    let close_pat = format!("</{tag_name}");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = find_ascii_case_insensitive(&xml[pos..], &open_pat) {
        let start = pos + rel;
        let after_name = start + open_pat.len();
        if let Some(ch) = xml[after_name..].chars().next() {
            if !ch.is_whitespace() && ch != '>' && ch != '/' {
                pos = after_name;
                continue;
            }
        }
        let Some(open_end) = find_tag_end(xml, after_name) else { break };
        if xml[..open_end].ends_with('/') {
            pos = open_end + 1;
            continue;
        }
        let content_start = open_end + 1;
        let Some(close_rel) = find_ascii_case_insensitive(&xml[content_start..], &close_pat) else {
            break;
        };
        let raw = &xml[content_start..content_start + close_rel];
        let text = decode_html_entities(raw).trim().to_string();
        if !text.is_empty() {
            out.push(text);
        }
        pos = content_start + close_rel + close_pat.len();
    }
    out
}

fn parse_ncx_toc(ncx_xml: &str, ncx_dir: &str, out: &mut HashMap<String, String>) {
    let mut pos = 0;
    while let Some(rel) = find_ascii_case_insensitive(&ncx_xml[pos..], "<navpoint") {
        let start = pos + rel;
        let Some(close_rel) = find_ascii_case_insensitive(&ncx_xml[start..], "</navpoint") else {
            break;
        };
        let slice = &ncx_xml[start..start + close_rel];
        let label = extract_first_tag_text(slice, "text");
        let mut src = None;
        for_each_xml_tag(slice, |tag, attrs, _| {
            if src.is_none() && tag == "content" {
                src = attr_value(attrs, "src");
            }
        });
        if let (Some(label), Some(src)) = (label, src) {
            let resolved = resolve_zip_href(ncx_dir, &decode_html_entities(&src));
            out.entry(resolved).or_insert(label);
        }
        // Step past opening `<navPoint` so nested navPoints are still visited.
        pos = start + 9;
    }
}

fn parse_epub3_nav_toc(nav_xml: &str, nav_dir: &str, out: &mut HashMap<String, String>) {
    let mut pos = 0;
    while let Some(rel) = find_ascii_case_insensitive(&nav_xml[pos..], "<a ") {
        let start = pos + rel;
        let Some(open_end) = find_tag_end(nav_xml, start + 3) else { break };
        let attrs = &nav_xml[start + 3..open_end];
        let Some(close_rel) = find_ascii_case_insensitive(&nav_xml[open_end + 1..], "</a>") else {
            break;
        };
        if let Some(href) = attr_value(attrs, "href") {
            let inner = &nav_xml[open_end + 1..open_end + 1 + close_rel];
            let label = parse_chapter_html(inner, None).plain_text().trim().to_string();
            if !label.is_empty() {
                let resolved = resolve_zip_href(nav_dir, &decode_html_entities(&href));
                out.entry(resolved).or_insert(label);
            }
        }
        pos = open_end + 1 + close_rel + 4;
    }
}

fn is_image_ext(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".png")
        || low.ends_with(".webp")
        || low.ends_with(".gif")
        || low.ends_with(".bmp")
}

fn mime_for_path(path: &str) -> &'static str {
    let low = path.to_ascii_lowercase();
    if low.ends_with(".jpg") || low.ends_with(".jpeg") {
        "image/jpeg"
    } else if low.ends_with(".png") {
        "image/png"
    } else if low.ends_with(".webp") {
        "image/webp"
    } else if low.ends_with(".gif") {
        "image/gif"
    } else if low.ends_with(".bmp") {
        "image/bmp"
    } else if low.ends_with(".xhtml") || low.ends_with(".html") || low.ends_with(".htm") {
        "application/xhtml+xml"
    } else {
        "application/octet-stream"
    }
}

fn is_novel_chapter_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "txt" | "html" | "htm" | "xhtml")
}

// =========================================================================
// Public Local Light Novel API
// =========================================================================

/// Scans `root` for local light novels:
/// - standalone `.epub` files
/// - standalone `.txt` files
/// - folders containing `.txt`/`.html`/`.xhtml` chapters
pub fn scan_local_novels(root: &Path) -> Vec<MangaItem> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_file() {
            let low = name.to_ascii_lowercase();
            if low.ends_with(".epub") {
                if let Some(item) = inspect_epub_item(&path) {
                    out.push(item);
                }
            } else if low.ends_with(".txt") {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
                out.push(MangaItem {
                    source_id: LOCAL_NOVEL_SOURCE_ID,
                    url: path.to_string_lossy().into_owned(),
                    title: stem.to_string(),
                    kind: MediaKind::Novel.as_i32(),
                    ..Default::default()
                });
            }
        } else if path.is_dir() && dir_has_novel_chapters(&path) {
            let mut item = MangaItem {
                source_id: LOCAL_NOVEL_SOURCE_ID,
                url: path.to_string_lossy().into_owned(),
                title: name.to_string(),
                thumbnail_url: find_folder_cover(&path).unwrap_or_default(),
                kind: MediaKind::Novel.as_i32(),
                ..Default::default()
            };
            crate::local::apply_details_json(&path, &mut item);
            item.kind = MediaKind::Novel.as_i32();
            out.push(item);
        }
    }
    out.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
    out
}

fn inspect_epub_item(path: &Path) -> Option<MangaItem> {
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Novel")
        .to_string();
    let mut item = MangaItem {
        source_id: LOCAL_NOVEL_SOURCE_ID,
        url: path.to_string_lossy().into_owned(),
        title: fallback_title,
        kind: MediaKind::Novel.as_i32(),
        ..Default::default()
    };
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    if let Ok(pkg) = parse_epub_package(&mut archive) {
        if let Some(t) = pkg.title.filter(|s| !s.is_empty()) {
            item.title = t;
        }
        if let Some(a) = pkg.author {
            item.author = a;
        }
        if let Some(d) = pkg.description {
            item.description = d;
        }
        if !pkg.genres.is_empty() {
            item.genre = pkg.genres.join(", ");
        }
        if let Some(cover) = pkg.cover_entry {
            item.thumbnail_url = epub_url(path, &cover);
        }
    }
    Some(item)
}

fn dir_has_novel_chapters(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let p = e.path();
        p.is_file() && is_novel_chapter_file(&p)
    })
}

fn find_folder_cover(dir: &Path) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let low = name.to_ascii_lowercase();
        if low.starts_with("cover.") && is_image_ext(&low) {
            return Some(format!("file://{}", p.to_string_lossy()));
        }
    }
    None
}

/// Lists chapters for a local novel (`.epub`, `.txt`, or folder of `.txt`/`.html`/`.xhtml` files),
/// newest-first to match Holo Manga's chapter list convention.
pub fn list_local_novel_chapters(novel_url: &str) -> Vec<ChapterItem> {
    let path = Path::new(novel_url);
    let mut out = Vec::new();
    if path.is_file() {
        let low = path.to_string_lossy().to_ascii_lowercase();
        if low.ends_with(".epub") {
            let Ok(file) = File::open(path) else { return Vec::new() };
            let Ok(mut archive) = ZipArchive::new(file) else { return Vec::new() };
            let Ok(pkg) = parse_epub_package(&mut archive) else { return Vec::new() };
            for (idx, entry) in pkg.spine_entries.into_iter().enumerate() {
                let name = pkg
                    .toc_titles
                    .get(&entry)
                    .cloned()
                    .unwrap_or_else(|| format!("Chapter {}", idx + 1));
                let num = parse_chapter_number(&name, (idx + 1) as f32);
                out.push(ChapterItem {
                    url: epub_url(path, &entry),
                    name,
                    chapter_number: num,
                    ..Default::default()
                });
            }
        } else if low.ends_with(".txt") {
            let Ok(text) = read_file_capped(path, MAX_TXT_BYTES) else { return Vec::new() };
            let parts = split_txt_chapters(&text);
            for (idx, (title, _)) in parts.into_iter().enumerate() {
                let num = parse_chapter_number(&title, (idx + 1) as f32);
                out.push(ChapterItem {
                    url: format!("{}#txt:{idx}", path.to_string_lossy()),
                    name: title,
                    chapter_number: num,
                    ..Default::default()
                });
            }
        }
    } else if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else { return Vec::new() };
        let mut files: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_file() || !is_novel_chapter_file(&p) {
                    return None;
                }
                let stem = p.file_stem()?.to_str()?.to_string();
                if stem.starts_with('.') {
                    return None;
                }
                Some((stem, p))
            })
            .collect();
        files.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
        for (idx, (stem, p)) in files.into_iter().enumerate() {
            let num = parse_chapter_number(&stem, (idx + 1) as f32);
            out.push(ChapterItem {
                url: p.to_string_lossy().into_owned(),
                name: stem,
                chapter_number: num,
                ..Default::default()
            });
        }
    }
    out.reverse();
    out
}

/// Loads and parses a local novel chapter (`epub://...#...`, `<file>.txt#txt:<idx>`, or chapter file path).
pub fn load_local_novel_chapter(chapter_url: &str) -> Result<NovelDocument, String> {
    if let Some((epub_file, entry)) = parse_epub_url(chapter_url) {
        let file = File::open(&epub_file).map_err(|e| format!("Failed to open EPUB: {e}"))?;
        let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid EPUB archive: {e}"))?;
        let html = read_zip_string(&mut archive, &entry, MAX_XHTML_BYTES)?;
        return Ok(parse_chapter_html(&html, Some(chapter_url)));
    }
    if let Some((txt_path, idx_str)) = chapter_url.rsplit_once("#txt:") {
        let idx: usize = idx_str
            .parse()
            .map_err(|_| "Invalid TXT chapter index".to_string())?;
        let text = read_file_capped(Path::new(txt_path), MAX_TXT_BYTES)?;
        let parts = split_txt_chapters(&text);
        let (_, body) = parts
            .into_iter()
            .nth(idx)
            .ok_or_else(|| "TXT chapter index out of range".to_string())?;
        return Ok(parse_plain_text_chapter(&body));
    }
    let path = Path::new(chapter_url);
    let raw = read_file_capped(path, MAX_XHTML_BYTES)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "html" | "htm" | "xhtml") {
        Ok(parse_chapter_html(&raw, None))
    } else {
        Ok(parse_plain_text_chapter(&raw))
    }
}

/// Loads raw bytes and MIME type for an embedded EPUB resource (`epub://<file>#<entry>`).
pub fn load_local_novel_resource(url: &str) -> Result<(Vec<u8>, String), String> {
    let (epub_file, entry) =
        parse_epub_url(url).ok_or_else(|| "Not an epub:// resource URL".to_string())?;
    let file = File::open(&epub_file).map_err(|e| format!("Failed to open EPUB: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid EPUB archive: {e}"))?;
    let bytes = read_zip_bytes(&mut archive, &entry, MAX_RESOURCE_BYTES)?;
    let mime = mime_for_path(&entry).to_string();
    Ok((bytes, mime))
}

fn read_file_capped(path: &Path, limit: u64) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("Failed to stat file: {e}"))?;
    if meta.len() > limit {
        return Err("Novel file exceeds size limit".into());
    }
    let mut bytes = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read file: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("Novel file exceeds size limit".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
#[path = "novel_tests.rs"]
mod tests;
