//! Big-screen mode: the title page and the version list over it. Left: cover, name, facts,
//! description, the big Continue button and "Add to library"; right: the list head and the
//! rows. Every part is the shared one; where things sit comes from `title_geom` and
//! `versions_geom`, and the words from the core (`bs_title_left`, `bs_title_row_content`,
//! `bs_versions_view`), so what is drawn is what the highlight moves over.

use manga_core::ui::big_parts::*;
use manga_core::ui::big_title::{LIBRARY_ID, PRIMARY_ID, RETRY_ID};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;

use crate::big_parts_draw as parts;

fn col(c: u32) -> Rgba {
    Rgba::hex(c)
}

/// The baseline of a line of `px` words that sits in a line box of height `lh` starting at `top`.
fn baseline(top: f32, lh: f32, px: f32) -> f32 {
    top + lh / 2.0 + px * 0.36
}

fn is_wide(c: char) -> bool {
    (c as u32) >= 0x2E80
}

/// `s` over at most `max_lines` lines no wider than `max_w`, broken at spaces. A word wider
/// than a line is the only thing cut: Japanese runs (no spaces) break between letters, any
/// other long word is cut with "…". When text is left over after the last line, that line ends
/// with "…" (after whole words where it can). `m` measures a string.
pub(crate) fn wrap_words(m: &mut dyn FnMut(&str) -> f32, s: &str, max_w: f32, max_lines: usize) -> Vec<String> {
    let mut words: Vec<String> = s.split_whitespace().map(str::to_string).collect();
    let mut at = 0;
    let mut lines: Vec<String> = Vec::new();
    // `cur` with "…" added, shortened by whole words (letters only when one word is left) to fit.
    let with_dots = |m: &mut dyn FnMut(&str) -> f32, cur: &str| -> String {
        let mut c = cur.to_string();
        loop {
            let t = format!("{c}…");
            if m(&t) <= max_w || c.is_empty() {
                return t;
            }
            match c.rfind(' ') {
                Some(i) => c.truncate(i),
                None => {
                    c.pop();
                }
            }
        }
    };
    while at < words.len() && lines.len() < max_lines {
        let mut cur = String::new();
        while at < words.len() {
            let cand = if cur.is_empty() { words[at].clone() } else { format!("{cur} {}", words[at]) };
            if m(&cand) <= max_w {
                cur = cand;
                at += 1;
                continue;
            }
            if cur.is_empty() {
                let w = words[at].clone();
                if w.chars().any(is_wide) {
                    // Between letters: as many as fit, the rest goes on.
                    let chars: Vec<char> = w.chars().collect();
                    let n = (1..=chars.len()).take_while(|n| m(&chars[..*n].iter().collect::<String>()) <= max_w).last().unwrap_or(1);
                    cur = chars[..n].iter().collect();
                    words[at] = chars[n..].iter().collect();
                    if words[at].is_empty() {
                        at += 1;
                    }
                } else {
                    cur = with_dots(m, &w);
                    at += 1;
                }
            }
            break;
        }
        if lines.len() + 1 == max_lines && at < words.len() && !cur.ends_with('…') {
            cur = with_dots(m, &cur);
        }
        lines.push(cur);
    }
    lines
}

/// `text` (its lines kept as lines) over at most `max_lines` lines no wider than `max_w`: each
/// source line wraps by itself; when words or lines are left over the last line ends with "…".
pub(crate) fn wrap_paragraphs(m: &mut dyn FnMut(&str) -> f32, text: &str, max_w: f32, max_lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let paras: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    for (pi, p) in paras.iter().enumerate() {
        let room = max_lines.saturating_sub(out.len());
        if room == 0 {
            break;
        }
        let mut lines = wrap_words(m, p, max_w, room);
        // Another source line follows but there is no room for it: this one ends in "…".
        if pi + 1 < paras.len() && out.len() + lines.len() >= max_lines {
            if let Some(last) = lines.last_mut() {
                if !last.ends_with('…') {
                    let mut c = last.clone();
                    loop {
                        let t = format!("{c}…");
                        if m(&t) <= max_w || c.is_empty() {
                            *last = t;
                            break;
                        }
                        match c.rfind(' ') {
                            Some(i) => c.truncate(i),
                            None => {
                                c.pop();
                            }
                        }
                    }
                }
            }
        }
        out.extend(lines);
    }
    out
}

pub(crate) fn draw(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::TitleBody;
    let _ = st.big_focus_target();
    let focus = st.big.focus;
    let room = st.bs_state_area();
    match st.title_body() {
        TitleBody::Loading => return parts::state_block(gl, r, batch, st, room, st.tr("Loading…"), "", None),
        TitleBody::Failed => {
            let (line, sub) = st.title_error_words().unwrap_or_default();
            return parts::state_block(gl, r, batch, st, room, &line, &sub, Some((st.tr("Retry"), focus == Some(RETRY_ID))));
        }
        TitleBody::Content => {}
    }
    let Some(left) = st.bs_title_left() else { return };
    let s = st.bs_scale();
    let hl = hairline(s);
    let g = st.bs_title_geom();

    // The cover, with the thin line round it.
    parts::cover_picture(r, batch, st, g.cover, &left.cover_key, left.source_id, &left.thumbnail_url);
    batch.outline(g.cover, col(TILE_LINE), 0.0, hl);

    // The name beside it, then the facts under the name.
    let px = BsText::Name.px(s);
    let lines = wrap_words(&mut |t| r.measure(t, px, f32::MAX, Weight::Bold), &left.name, g.name_w, left.name_lines);
    for (i, l) in lines.iter().enumerate() {
        parts::text(gl, r, batch, st, BsText::Name, l, g.name_x, baseline(g.name_top + i as f32 * g.name_lh, g.name_lh, px), g.name_w, TEXT);
    }
    let fpx = BsText::Fact.px(s);
    for (i, f) in left.facts.iter().take(4).enumerate() {
        parts::text(gl, r, batch, st, BsText::Fact, f, g.name_x, baseline(g.facts_top + i as f32 * g.fact_lh, g.fact_lh, fpx), g.name_w, GREY);
    }

    // The description, cut to its lines.
    let dpx = BsText::Desc.px(s);
    let lines = wrap_paragraphs(&mut |t| r.measure(t, dpx, f32::MAX, Weight::Regular), &left.desc, g.left_col.w, left.desc_lines);
    for (i, l) in lines.iter().enumerate() {
        parts::text(gl, r, batch, st, BsText::Desc, l, g.left_col.x, baseline(g.desc_top + i as f32 * g.desc_lh, g.desc_lh, dpx), g.left_col.w, TEXT_SOFT);
    }

    // The big button, the resume note under it when there is a resume point, and the library button.
    if let Some(label) = &left.primary {
        parts::big_play_button(gl, r, batch, st, g.primary, label, focus == Some(PRIMARY_ID));
        if let Some(note) = &left.primary_note {
            let spx = BsText::PrimarySub.px(s);
            let w = r.measure(note, spx, g.primary.w, Weight::Regular).min(g.primary.w);
            parts::text(gl, r, batch, st, BsText::PrimarySub, note, g.primary.x + (g.primary.w - w) / 2.0, baseline(g.primary_sub_y, g.sub_h, spx), g.primary.w, GREY);
        }
    }
    parts::big_button(gl, r, batch, st, g.library, left.library, focus == Some(LIBRARY_ID));

    // The rows first; the head and the room above it then cover the ones scrolled past.
    let lay = st.bs_title_layout();
    for (i, id, rect) in &lay.rows {
        if let Some(content) = st.bs_title_row_content(*i) {
            parts::list_row(gl, r, batch, st, *rect, &content, focus == Some(*id));
        }
    }
    // A title whose list came back empty says so, in the list's room.
    if let Some(words) = st.bs_title_empty_words() {
        parts::state_block(gl, r, batch, st, lay.area, words, "", None);
    }
    let top = st.big_content_rect().y;
    batch.rect(Rect::new(g.list.x, top, g.list.w, lay.area.y - top), col(BG), 0.0);
    let head = st.bs_title_head();
    let hpx = BsText::ListHead.px(s);
    let cell = Rect::new(g.list.x, g.list.y, g.list.w, g.list_head_h - hl);
    parts::text(gl, r, batch, st, BsText::ListHead, head.name, g.list.x, baseline(cell.y, cell.h, hpx), g.list.w * 0.6, TEXT);
    let cpx = BsText::ListCount.px(s);
    let cw = r.measure(&head.count, cpx, g.list.w * 0.4, Weight::Regular).min(g.list.w * 0.4);
    parts::text(gl, r, batch, st, BsText::ListCount, &head.count, g.list.x + g.list.w - cw, baseline(cell.y, cell.h, cpx), cw + 2.0, GREY);
    batch.rect(Rect::new(g.list.x, lay.area.y - hl, g.list.w, hl), col(TILE_LINE), 0.0);
}

/// The version list: a box in the middle with its head, the rows of the normal list, or the
/// wait, or the failure's sentence with a Retry row. The box is the same size in all three.
pub(crate) fn draw_versions(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let _ = st.big_focus_target();
    let focus = st.big.focus;
    let Some(v) = st.bs_versions_view() else { return };
    let s = st.bs_scale();
    let hl = hairline(s);
    let g = versions_geom(st.window_w(), st.height);
    batch.rect(v.panel, col(BG), 0.0);
    if let Some(words) = v.waiting {
        parts::state_block(gl, r, batch, st, v.list, words, "", None);
    }
    for row in &v.rows {
        // Rows scrolled past the room are left out; the head and the foot cover the part of a
        // row that is cut.
        if row.rect.y + row.rect.h <= v.list.y || row.rect.y >= v.list.y + v.list.h {
            continue;
        }
        if row.note {
            let px = BsText::StateLine.px(s);
            for (i, l) in wrap_words(&mut |t| r.measure(t, px, f32::MAX, Weight::Bold), &row.label, row.rect.w, 3).iter().enumerate() {
                parts::text(gl, r, batch, st, BsText::StateLine, l, row.rect.x, baseline(row.rect.y + i as f32 * px * 1.4, px * 1.4, px), row.rect.w, TEXT);
            }
        } else {
            parts::menu_row(gl, r, batch, st, row.rect, &row.label, focus == Some(row.id));
        }
    }
    // Over what scrolled past: the head above the rows and the padding below them.
    batch.rect(Rect::new(v.panel.x, v.panel.y, v.panel.w, v.list.y - v.panel.y), col(BG), 0.0);
    let foot = v.list.y + v.list.h;
    batch.rect(Rect::new(v.panel.x, foot, v.panel.w, v.panel.y + v.panel.h - foot), col(BG), 0.0);
    let px = BsText::MenuHead.px(s);
    let hy = v.panel.y + g.head_y;
    parts::text(gl, r, batch, st, BsText::MenuHead, &v.head, v.list.x, hy + px * 0.95, v.list.w * 0.6, TEXT);
    let cpx = BsText::ListCount.px(s);
    let cw = r.measure(&v.count, cpx, v.list.w * 0.4, Weight::Regular).min(v.list.w * 0.4);
    parts::text(gl, r, batch, st, BsText::ListCount, &v.count, v.list.x + v.list.w - cw, hy + px * 0.95, cw + 2.0, GREY);
    batch.rect(Rect::new(v.panel.x + g.pad_x, v.panel.y + g.head_line_y, v.panel.w - 2.0 * g.pad_x, hl), col(TILE_LINE), 0.0);
    batch.outline(v.panel, col(ACCENT), 0.0, g.border);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "wgpu")]
    use manga_core::ui::big_samples::{big_sample, big_setup, BigKind};

    /// Ten units a letter, five for a space.
    fn fake(t: &str) -> f32 {
        t.chars().map(|c| if c == ' ' { 5.0 } else { 10.0 }).sum()
    }

    /// No line may end inside a word of the text (a cut "…" or a Japanese break excepted).
    fn whole_words(text: &str, lines: &[String]) {
        let words: Vec<&str> = text.split_whitespace().collect();
        for l in lines {
            for (i, w) in l.split(' ').enumerate() {
                let w = w.trim_end_matches('…');
                let last = i == l.split(' ').count() - 1;
                if !last || l.ends_with('…') && !w.is_empty() && !words.contains(&w) {
                    continue;
                }
                assert!(words.contains(&w) || w.is_empty(), "{w:?} is not a whole word of {text:?} in {lines:?}");
            }
        }
    }

    #[test]
    fn lines_break_at_spaces_and_never_inside_a_word() {
        let text = "A longer placeholder title";
        // Room for ten letters: "placeholder" (11) is longer than a line and is the only thing cut.
        let lines = wrap_words(&mut |t| fake(t), text, 100.0, 3);
        assert_eq!(lines, ["A longer", "placehold…", "title"]);
        // With room for twelve it is whole.
        let lines = wrap_words(&mut |t| fake(t), text, 125.0, 3);
        assert_eq!(lines, ["A longer", "placeholder", "title"]);
        whole_words(text, &lines);
        // Too little room: the last line ends with "…" after whole words.
        let lines = wrap_words(&mut |t| fake(t), "one two three four five six seven", 90.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'), "{lines:?}");
        whole_words("one two three four five six seven", &lines);
        // Japanese has no spaces: it breaks between letters.
        let jp = "とても長い日本語のタイトル";
        let lines = wrap_words(&mut |t| fake(t), jp, 30.0, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[2].ends_with('…'));
        assert!(wrap_words(&mut |t| fake(t), "", 100.0, 3).is_empty());
    }

    #[cfg(feature = "wgpu")]
    #[test]
    fn the_long_title_samples_break_at_spaces_with_the_real_font() {
        use manga_platform::gpu::Gl;
        use manga_platform::render::RendererConfig;
        let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
        let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
        r.load_fonts();
        for kind in [BigKind::TitleAnime, BigKind::Title] {
            let (_db, st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
            let left = st.bs_title_left().unwrap();
            let g = st.bs_title_geom();
            let px = BsText::Name.px(st.bs_scale());
            let lines = wrap_words(&mut |t| r.measure(t, px, f32::MAX, Weight::Bold), &left.name, g.name_w, left.name_lines);
            eprintln!("{kind:?}: {lines:?}");
            whole_words(&left.name, &lines);
            for l in &lines {
                assert!(r.measure(l, px, f32::MAX, Weight::Bold) <= g.name_w + 0.5, "{l:?} is wider than its place");
            }
            let dpx = BsText::Desc.px(st.bs_scale());
            let lines = wrap_paragraphs(&mut |t| r.measure(t, dpx, f32::MAX, Weight::Regular), &left.desc, g.left_col.w, left.desc_lines);
            whole_words(&left.desc, &lines);
            assert_eq!(lines.len(), left.desc_lines.min(lines.len()));
        }
    }
}
