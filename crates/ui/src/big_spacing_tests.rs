//! One measuring test for every big-screen screen and state (`BigKind::ALL`), the same idea as
//! the normal interface's panel test. Each built sample is drawn at rest by the real screen
//! code at four window shapes, and what the parts logged and drew is measured against the
//! shared rules:
//!  - the first thing drawn covers the window in black;
//!  - the top bar is 88 (scaled) high with its line (not on Search), the hints strip 64 with its line;
//!  - nothing of the content sticks out past the side margins (48; a grid's own left edge);
//!  - every line of words is at least 18 (scaled), reading text at least 22, and stays inside
//!    the part it belongs to (cut with "..." rather than drawn over the next);
//!  - every list row and menu row is at least 72 high;
//!  - the grid's tiles are a tile and 20 apart across and a tile and 22 apart down;
//!  - exactly one frame (6 thick, in the blue) round the highlighted thing, none without one.
//! The rules are one function over what was drawn (`rule_failures`), so the tests below can
//! hand it a picture with one rule broken on purpose and see it fail.
//! `BIG_TABLE=/path/file.txt` writes every sample and size with its verdict; `BIG_SHOTS=/dir`
//! saves each picture as raw RGBA (`<name>.rgba`).

use manga_core::db::MangaDb;
use manga_core::ui::big_parts::*;
use manga_core::ui::big_samples::{big_sample, big_setup, BigKind, ALL_BUILT};
use manga_core::ui::{AppState, MainTab, PadButton, Screen, SettingsSection, Target};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::big_parts_draw::{self as parts, BigLogItem, BIG_LOG};
use crate::draw_ui::draw_app;

/// The window shapes: the deck, a 16:10 screen, a 16:9 screen and an ultra-wide one.
const SIZES: [(f32, f32); 4] = [(1280.0, 800.0), (1920.0, 1200.0), (1920.0, 1080.0), (2560.0, 1080.0)];

/// What one frame drew.
#[derive(Clone)]
struct Frame {
    instances: Vec<Instance>,
    log: Vec<BigLogItem>,
}

/// What the rules need to know about the page the frame shows.
#[derive(Clone)]
struct Opts {
    top_bar: bool,
    /// The highlighted thing's rect, when something is highlighted.
    focus: Option<Rect>,
    /// Search results: where their left edge must be (the text box's left edge).
    search_edge: Option<f32>,
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.5
}

fn rect_near(a: Rect, b: Rect) -> bool {
    near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h)
}

fn inside(inner: Rect, outer: Rect, slack: f32) -> bool {
    inner.x >= outer.x - slack && inner.y >= outer.y - slack && inner.x + inner.w <= outer.x + outer.w + slack && inner.y + inner.h <= outer.y + outer.h + slack
}

fn parts_named(f: &Frame, name: &str) -> Vec<Rect> {
    f.log.iter().filter_map(|i| if let BigLogItem::Part { name: n, rect } = i { (*n == name).then_some(*rect) } else { None }).collect()
}

fn is_colour(i: &Instance, rgb: u32) -> bool {
    let c = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    i.color[3] > 0.99 && (i.color[0] - c(16)).abs() < 0.01 && (i.color[1] - c(8)).abs() < 0.01 && (i.color[2] - c(0)).abs() < 0.01
}

fn is_line(i: &Instance, x: f32, y: f32, w: f32, h: f32, rgb: u32) -> bool {
    i.params[3] == KIND_SHAPE && i.params[1] == 0.0 && near(i.rect[0], x) && near(i.rect[1], y) && near(i.rect[2], w) && near(i.rect[3], h) && is_colour(i, rgb)
}

/// What is wrong with a frame of a `w` by `h` window; empty when every rule holds.
fn rule_failures(f: &Frame, w: f32, h: f32, o: &Opts) -> Vec<String> {
    let s = (h / 800.0).max(0.5);
    let hl = hairline(s);
    let mut bad = Vec::new();
    // Background.
    match f.instances.first() {
        Some(i) if i.params[3] == KIND_SHAPE && near(i.rect[0], 0.0) && near(i.rect[1], 0.0) && near(i.rect[2], w) && near(i.rect[3], h) && is_colour(i, BG) => {}
        other => bad.push(format!("the first thing drawn is not the black window: {:?}", other.map(|i| i.rect))),
    }
    // Top bar and hints strip.
    let bars = parts_named(f, "top_bar");
    if o.top_bar {
        match bars.as_slice() {
            [b] if rect_near(*b, Rect::new(0.0, 0.0, w, 88.0 * s)) => {}
            other => bad.push(format!("top bar is not 88 high across the window: {other:?}")),
        }
        if !f.instances.iter().any(|i| is_line(i, 0.0, 88.0 * s - hl, w, hl, LINE)) {
            bad.push("no line under the top bar".into());
        }
    } else if !bars.is_empty() {
        bad.push("a top bar on a page that has none".into());
    }
    match parts_named(f, "hints_strip").as_slice() {
        [b] if rect_near(*b, Rect::new(0.0, h - 64.0 * s, w, 64.0 * s)) => {}
        other => bad.push(format!("hints strip is not 64 high at the foot: {other:?}")),
    }
    if !f.instances.iter().any(|i| is_line(i, 0.0, h - 64.0 * s, w, hl, LINE)) {
        bad.push("no line over the hints strip".into());
    }
    // Nothing outside the window.
    for i in &f.instances {
        let r = Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]);
        if i.color[3] > 0.0 && !inside(r, Rect::new(0.0, 0.0, w, h), 1.0) {
            bad.push(format!("something is drawn outside the window: {:?}", i.rect));
            break;
        }
    }
    // Side margins.
    let margin = 48.0 * s;
    let tile_left = grid_geom(w, h).left;
    for name in ["cover_tile", "list_row", "site_row", "section_label", "big_button", "key_cap", "state_block", "message"] {
        let left = if name == "cover_tile" && o.search_edge.is_none() { tile_left } else { margin };
        for r in parts_named(f, name) {
            if r.x < left - 0.5 || r.x + r.w > w - left + 0.5 {
                bad.push(format!("{name} {r:?} is closer than {left:.0} to a side"));
            }
        }
    }
    // Words.
    for item in &f.log {
        if let BigLogItem::Text { role, px, rect, part } = item {
            if *px < 18.0 * s - 0.01 {
                bad.push(format!("{role:?} text is {px:.1} px, under {:.1}", 18.0 * s));
            }
            if role.body() && *px < 22.0 * s - 0.01 {
                bad.push(format!("{role:?} is reading text of {px:.1} px, under {:.1}", 22.0 * s));
            }
            if !inside(*rect, *part, 1.0) {
                bad.push(format!("{role:?} words {rect:?} are not inside their part {part:?}"));
            }
            // A panel's head keeps the panel's own side space (36), not the page margin.
            let side = if matches!(role, BsText::MenuHead) { menu_geom(w, h).pad_x } else { margin };
            if rect.x < side - 1.0 || rect.x + rect.w > w - side + 1.0 {
                bad.push(format!("{role:?} words {rect:?} are closer than {side:.0} to a side"));
            }
        }
    }
    // Rows.
    for name in ["list_row", "site_row", "menu_row"] {
        for r in parts_named(f, name) {
            if r.h < 72.0 * s - 0.01 {
                bad.push(format!("a {name} is {:.1} high, under {:.1}", r.h, 72.0 * s));
            }
        }
    }
    // Search results line up with the text box above them, not with the home grid's centring.
    if let Some(edge) = o.search_edge {
        let xs: Vec<f32> = ["section_label", "cover_tile"].iter().flat_map(|n| parts_named(f, n)).map(|r| r.x).collect();
        if let Some(min) = xs.iter().copied().reduce(f32::min) {
            if (min - edge).abs() > 1.0 {
                bad.push(format!("results start at {min:.1}, the text box at {edge:.1}"));
            }
        }
    }
    // Grid pitch.
    let g = grid_geom(w, h);
    let mut tiles = parts_named(f, "cover_tile");
    let labels = parts_named(f, "section_label");
    tiles.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());
    for t in &tiles {
        if !near(t.w, g.tile_w) || !near(t.h, g.tile_h) {
            bad.push(format!("a tile is {:.1} by {:.1}, not {:.1} by {:.1}", t.w, t.h, g.tile_w, g.tile_h));
        }
    }
    for (k, a) in tiles.iter().enumerate() {
        // The next tile along: the neighbour to its right in the same row.
        if let Some(b) = tiles[k + 1..].iter().find(|b| near(a.y, b.y)) {
            if !near(b.x - a.x, g.tile_w + 20.0 * s) {
                bad.push(format!("tiles across are {:.1} apart, not {:.1}", b.x - a.x, g.tile_w + 20.0 * s));
            }
        }
        // The tile under it: the nearest below in the same column.
        // (Tiles with a section heading between them, as in Browse, keep the heading's room instead.)
        let split = |b: &Rect| labels.iter().any(|l| l.y >= a.y + a.h - 1.0 && l.y + l.h <= b.y + 1.0);
        let below = tiles.iter().filter(|b| near(a.x, b.x) && b.y > a.y + 1.0 && !split(b)).map(|b| b.y - a.y).fold(f32::MAX, f32::min);
        if below < f32::MAX && !near(below, g.tile_h + 22.0 * s) {
            bad.push(format!("tiles down are {below:.1} apart, not {:.1}", g.tile_h + 22.0 * s));
        }
    }
    // The frame: one outline, the blue, 6 thick, round the highlighted thing.
    let frames: Vec<&Instance> = f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && (i.params[1] - 6.0 * s).abs() < 0.01 && is_colour(i, ACCENT)).collect();
    match (o.focus, frames.as_slice()) {
        (None, []) => {}
        (None, many) => bad.push(format!("{} frames with nothing highlighted", many.len())),
        (Some(_), []) => bad.push("something is highlighted but no frame is drawn".into()),
        (Some(r), [one]) => {
            // A lit filled button keeps a black gap (5) between its fill and the frame.
            let gap = if parts_named(f, "big_button").into_iter().any(|b| rect_near(b, r)) { 5.0 * s } else { 0.0 };
            let out = 6.0 * s + gap;
            let want = Rect::new(r.x - out, r.y - out, r.w + 2.0 * out, r.h + 2.0 * out);
            let got = Rect::new(one.rect[0], one.rect[1], one.rect[2], one.rect[3]);
            // The part lays itself on whole pixels, so each edge may be half a pixel off.
            let close = |a: f32, b: f32| (a - b).abs() <= 1.0;
            if !(close(got.x, want.x) && close(got.y, want.y) && close(got.w, want.w) && close(got.h, want.h)) || one.params[0] != 0.0 {
                bad.push(format!("the frame {got:?} is not square round the highlighted thing {want:?}"));
            }
        }
        (Some(_), many) => bad.push(format!("{} frames, not one", many.len())),
    }
    bad
}

fn renderer() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn save_rgba(name: &str, px: &[u8]) {
    if let Ok(dir) = std::env::var("BIG_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.rgba"), px).unwrap();
    }
}

/// Draws the state at rest (30 frames of 100 ms) and returns the last frame.
fn draw_rest(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, shot: Option<&str>) -> Frame {
    let mut batch = Batch::new();
    let size = (st.window_w() as u32, st.height as u32);
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        BIG_LOG.with(|l| l.borrow_mut().clear());
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    if let (Some(name), Ok(_)) = (shot, std::env::var("BIG_SHOTS")) {
        save_rgba(name, &gl.capture(size));
    }
    Frame { instances: batch.instances().to_vec(), log: BIG_LOG.with(|l| l.borrow().clone()) }
}

fn opts_for(st: &AppState) -> Opts {
    let search = st.big_page() == Some(manga_core::ui::BigPage::Search);
    let edge = search.then(|| keyboard_geom(st.window_w(), st.height).field.x);
    Opts { top_bar: !search, focus: st.big_focus_rect(), search_edge: edge }
}

#[test]
fn every_big_screen_state_keeps_the_shared_rules() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    let mut unbuilt = Vec::new();
    for kind in BigKind::ALL {
        for (w, h) in SIZES {
            let Some((_db, mut st)) = big_sample(kind, big_setup(w, h)) else {
                if !unbuilt.contains(&kind) {
                    unbuilt.push(kind);
                }
                continue;
            };
            let shot = format!("{kind:?}_{w}x{h}");
            let frame = draw_rest(&gl, &mut r, &mut pages, &mut st, Some(&shot));
            let bad = rule_failures(&frame, w, h, &opts_for(&st));
            rows.push(format!("{kind:?} | {w}x{h} | {}", if bad.is_empty() { "pass".to_string() } else { format!("FAIL {}", bad.join("; ")) }));
            failures.extend(bad.into_iter().map(|b| format!("{kind:?} {w}x{h}: {b}")));
        }
    }
    rows.push(format!("not built yet: {unbuilt:?}"));
    if let Ok(path) = std::env::var("BIG_TABLE") {
        std::fs::write(path, rows.join("\n")).unwrap();
    }
    eprintln!("big-screen samples not built yet: {unbuilt:?}");
    assert!(failures.is_empty(), "{} broken rules:\n{}", failures.len(), failures.join("\n"));
    assert!(!ALL_BUILT || unbuilt.is_empty(), "ALL_BUILT is true but these have no sample: {unbuilt:?}");
}

/// A site's page after a search: the searched words are a line of their own, the same room under
/// the top bar's line as a heading on Browse and the same gap above the covers, at every shape
/// from the deck to a 4K screen.
#[test]
fn the_searched_words_on_a_site_page_keep_the_standard_gaps() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let sizes: [(f32, f32); 5] = [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)];
    for (w, h) in sizes {
        let s = (h / 800.0).max(0.5);
        let (_db, mut st) = big_sample(BigKind::SiteSearched, big_setup(w, h)).unwrap();
        let shot = format!("SiteSearched_{w}x{h}");
        let f = draw_rest(&gl, &mut r, &mut pages, &mut st, Some(&shot));
        let bad = rule_failures(&f, w, h, &opts_for(&st));
        assert!(bad.is_empty(), "{w}x{h}: {bad:?}");
        let labels = parts_named(&f, "section_label");
        let [label] = labels.as_slice() else { panic!("{w}x{h}: want one query line, got {labels:?}") };
        let bar_line = 88.0 * s;
        assert!(near(label.y - bar_line, 14.0 * s), "{w}x{h}: the query line is {:.1} under the bar line, not {:.1}", label.y - bar_line, 14.0 * s);
        let g = grid_geom(w, h);
        let first = parts_named(&f, "cover_tile").into_iter().map(|t| t.y).fold(f32::MAX, f32::min);
        assert!(near(first - (label.y + label.h), g.gap_y), "{w}x{h}: the covers start {:.1} under the query line, not {:.1}", first - (label.y + label.h), g.gap_y);
        assert!(near(label.x, g.left), "{w}x{h}: the query line starts at the covers' left edge");
        let words: Vec<&str> = f.log.iter().filter_map(|i| if let BigLogItem::Text { role: BsText::Section, .. } = i { Some("x") } else { None }).collect();
        assert_eq!(words.len(), 1, "{w}x{h}: the query is drawn as one line of words");
    }
}

fn mock_hints() -> Vec<(PadButton, &'static str)> {
    vec![(PadButton::A, "Open"), (PadButton::B, "Back"), (PadButton::X, "Search"), (PadButton::Y, "Options"), (PadButton::Menu, "Menu")]
}

/// The state every parts sheet is drawn on: the empty home page, nothing highlighted.
fn base_state(w: f32, h: f32) -> AppState {
    let (_db, mut st) = big_sample(BigKind::Message, big_setup(w, h)).expect("the message sample is built here");
    st.toast_msg.clear();
    st.toast_until = None;
    st.fit_frame();
    st
}

fn item(title: &str, unread: i32, total: i32) -> manga_core::model::MangaItem {
    manga_core::model::MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), unread_count: unread, total_chapters: total, ..Default::default() }
}

fn row(title: &str, sub: &str, cover: bool, new: bool, kind: Option<&'static str>, end: &'static str, icon: RowIcon, progress: Option<f32>) -> RowContent {
    RowContent { cover_key: cover.then(|| format!("cov:5:/{title}")), title: title.into(), sub: sub.into(), new, kind, end: end.to_string(), progress, icon }
}

type Pass = fn(&Gl, &mut Renderer, &mut AppState, Option<&str>) -> (Frame, Rect);

/// Draws a sheet until the letters it needs are all in the atlas (a frame has a time budget
/// for new letters), then once more for the picture; the last frame is what is measured.
fn settled(gl: &Gl, r: &mut Renderer, st: &mut AppState, shot: Option<&str>, pass: Pass) -> (Frame, Rect) {
    for _ in 0..8 {
        pass(gl, r, st, None);
    }
    let (frame, focus) = pass(gl, r, st, shot);
    let words = frame.log.iter().filter(|i| matches!(i, BigLogItem::Text { .. })).count();
    assert!(words >= 12, "the sheet drew only {words} lines of words");
    (frame, focus)
}

/// A page of tiles built from the parts alone: the top bar, two rows of tiles (the second one
/// highlighted) and the hints strip. Returns what it drew and the highlighted rect.
fn grid_pass(gl: &Gl, r: &mut Renderer, st: &mut AppState, shot: Option<&str>) -> (Frame, Rect) {
    let (w, h) = (st.window_w(), st.height);
    let g = grid_geom(w, h);
    let titles = ["Title one", "A longer placeholder title", "Title three", "Another long placeholder name", "Title five", "Title six", "Title seven", "Placeholder eight", "Title nine", "A third long placeholder title"];
    let mut batch = Batch::new();
    r.begin_frame();
    BIG_LOG.with(|l| l.borrow_mut().clear());
    batch.rect(Rect::new(0.0, 0.0, w, h), manga_draw::Rgba::hex(BG), 0.0);
    let mut focus = Rect::new(0.0, 0.0, 0.0, 0.0);
    for (i, t) in titles.iter().enumerate() {
        let rect = g.tile_rect(i, 0.0);
        let on = i == 1;
        if on {
            focus = rect;
        }
        parts::cover_tile(gl, r, &mut batch, st, rect, &item(t, if i % 3 == 0 { 3 } else { 0 }, 40), on, 0.0, false);
    }
    parts::top_bar(gl, r, &mut batch, st);
    parts::focus_frame(&mut batch, st, focus);
    parts::hints_list(gl, r, &mut batch, st, &mock_hints());
    if let Some(name) = shot {
        r.draw(gl, &batch, (w as i32, h as i32));
        save_rgba(name, &gl.capture((w as u32, h as u32)));
    }
    (Frame { instances: batch.instances().to_vec(), log: BIG_LOG.with(|l| l.borrow().clone()) }, focus)
}

/// A page of rows built from the parts alone: sections, Updates rows (the second highlighted),
/// episode rows, then the side menu's rows, a button, a keyboard key and an empty state.
fn lists_pass(gl: &Gl, r: &mut Renderer, st: &mut AppState, shot: Option<&str>) -> (Frame, Rect) {
    let (w, h) = (st.window_w(), st.height);
    let s = st.bs_scale();
    let l = list_geom(w, h);
    let mut batch = Batch::new();
    r.begin_frame();
    BIG_LOG.with(|l| l.borrow_mut().clear());
    batch.rect(Rect::new(0.0, 0.0, w, h), manga_draw::Rgba::hex(BG), 0.0);
    let mut y = l.top;
    parts::section_label(gl, r, &mut batch, st, Rect::new(l.left, y, l.width, l.section_h), "Today");
    y += l.section_h;
    let rows = [
        row("Title one", "Chapter 48 · 2 h ago", true, false, Some("Manga"), "Read", RowIcon::None, None),
        row("A longer placeholder title", "Episode 8 · 3 h ago", true, true, Some("Anime"), "Watch", RowIcon::None, None),
    ];
    let mut focus = Rect::new(0.0, 0.0, 0.0, 0.0);
    for (i, c) in rows.iter().enumerate() {
        let rect = Rect::new(l.left, y, l.width, l.row_h);
        if i == 1 {
            focus = rect;
        }
        parts::list_row(gl, r, &mut batch, st, rect, c, i == 1);
        y += l.row_h + l.row_gap;
    }
    // Under them, on the left, the title page's episodes and an empty state; on the right the
    // side menu's rows, a keyboard key and a button.
    let t = title_geom(w, h, 1, 3, true);
    let col_w = t.list.w.max(500.0 * s);
    let eps = [
        row("Episode 1", "Placeholder episode name 1", false, false, None, "Watched", RowIcon::Done, None),
        row("Episode 7", "Placeholder episode name 7", false, false, None, "13 min left", RowIcon::Half(0.5), Some(0.45)),
    ];
    let mut ey = y + 8.0 * s;
    for c in &eps {
        parts::list_row(gl, r, &mut batch, st, Rect::new(l.left, ey, col_w, t.ep_h), c, false);
        ey += t.ep_h + t.ep_gap;
    }
    parts::state_block(gl, r, &mut batch, st, Rect::new(l.left, ey, col_w, (h - 64.0 * s - ey).max(0.0)), "Nothing here yet", "Add a title to see it", Some(("Retry", false)));
    let m = menu_geom(w, h);
    let k = keyboard_geom(w, h);
    let mx = l.left + col_w + 40.0 * s;
    let right_w = w - l.left - mx;
    let mut my = y + 8.0 * s;
    for (i, label) in ["Search", "Downloads"].iter().enumerate() {
        parts::menu_row(gl, r, &mut batch, st, Rect::new(mx, my, right_w, m.row_h), label, i == 0);
        my += m.row_h + m.row_gap;
    }
    parts::key_cap(gl, r, &mut batch, st, Rect::new(mx, my, k.key_w, k.key_h), "Q", false);
    parts::big_button(gl, r, &mut batch, st, Rect::new(mx + k.key_w + 16.0 * s, my + 4.0 * s, right_w - k.key_w - 16.0 * s, 56.0 * s), "Library", false);
    parts::top_bar(gl, r, &mut batch, st);
    parts::focus_frame(&mut batch, st, focus);
    parts::hints_list(gl, r, &mut batch, st, &mock_hints());
    if let Some(name) = shot {
        r.draw(gl, &batch, (w as i32, h as i32));
        save_rgba(name, &gl.capture((w as u32, h as u32)));
    }
    (Frame { instances: batch.instances().to_vec(), log: BIG_LOG.with(|l| l.borrow().clone()) }, focus)
}

#[test]
fn the_shared_parts_keep_the_rules_at_every_window_shape() {
    let Some((gl, mut r, _pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in SIZES {
        let mut st = base_state(w, h);
        for (name, pass) in [("parts_grid", grid_pass as Pass), ("parts_lists", lists_pass as Pass)] {
            let shot = format!("{name}_{w}x{h}");
            let (frame, focus) = settled(&gl, &mut r, &mut st, Some(&shot), pass);
            let bad = rule_failures(&frame, w, h, &Opts { top_bar: true, focus: Some(focus), search_edge: None });
            assert!(bad.is_empty(), "{name} at {w}x{h}: {bad:?}");
        }
    }
}

/// A good frame to break one rule in.
fn good_frame() -> (Frame, Opts, (f32, f32)) {
    let (gl, mut r, _p) = renderer().expect("graphics");
    let mut st = base_state(1280.0, 800.0);
    let (frame, focus) = settled(&gl, &mut r, &mut st, None, grid_pass);
    let o = Opts { top_bar: true, focus: Some(focus), search_edge: None };
    assert!(rule_failures(&frame, 1280.0, 800.0, &o).is_empty());
    (frame, o, (1280.0, 800.0))
}

fn first_part(f: &mut Frame, name: &str) -> usize {
    f.log.iter().position(|i| matches!(i, BigLogItem::Part { name: n, .. } if *n == name)).unwrap()
}

fn expect_failure(mutate: impl FnOnce(&mut Frame, &mut Opts), word: &str) {
    if Gl::headless().is_none() {
        return eprintln!("no graphics card: skipped");
    }
    let (mut f, mut o, (w, h)) = good_frame();
    mutate(&mut f, &mut o);
    let bad = rule_failures(&f, w, h, &o);
    assert!(bad.iter().any(|b| b.contains(word)), "expected a failure about {word:?}, got {bad:?}");
}

#[test]
fn the_rules_notice_a_missing_black_ground() {
    expect_failure(|f, _| f.instances[0].color = [0.2, 0.2, 0.2, 1.0], "black window");
}

#[test]
fn the_rules_notice_a_wrong_top_bar_or_hints_strip() {
    expect_failure(
        |f, _| {
            let i = first_part(f, "top_bar");
            f.log[i] = BigLogItem::Part { name: "top_bar", rect: Rect::new(0.0, 0.0, 1280.0, 80.0) };
        },
        "top bar",
    );
    expect_failure(
        |f, _| {
            let i = first_part(f, "hints_strip");
            f.log[i] = BigLogItem::Part { name: "hints_strip", rect: Rect::new(0.0, 740.0, 1280.0, 60.0) };
        },
        "hints strip",
    );
    expect_failure(|f, _| f.instances.retain(|i| !(i.rect[3] <= 1.01 && i.rect[1] > 700.0 && i.rect[2] > 1200.0)), "line over the hints strip");
}

#[test]
fn the_rules_notice_content_too_close_to_a_side() {
    expect_failure(
        |f, _| {
            let i = first_part(f, "cover_tile");
            f.log[i] = BigLogItem::Part { name: "cover_tile", rect: Rect::new(30.0, 108.0, 180.667, 258.0) };
        },
        "closer than",
    );
}

#[test]
fn the_rules_notice_small_text_and_text_outside_its_part() {
    expect_failure(
        |f, _| {
            for i in f.log.iter_mut() {
                if let BigLogItem::Text { px, .. } = i {
                    *px = 16.0;
                    break;
                }
            }
        },
        "under",
    );
    expect_failure(
        |f, _| {
            for i in f.log.iter_mut() {
                if let BigLogItem::Text { rect, part, .. } = i {
                    if part.w < 300.0 {
                        rect.w = part.w + 40.0;
                        break;
                    }
                }
            }
        },
        "not inside their part",
    );
}

#[test]
fn the_rules_notice_a_short_row() {
    expect_failure(|f, _| f.log.push(BigLogItem::Part { name: "list_row", rect: Rect::new(48.0, 120.0, 1184.0, 60.0) }), "list_row is");
    expect_failure(|f, _| f.log.push(BigLogItem::Part { name: "menu_row", rect: Rect::new(48.0, 120.0, 400.0, 70.0) }), "menu_row is");
}

#[test]
fn the_rules_notice_a_wrong_grid_gap() {
    expect_failure(
        |f, _| {
            let mut seen = 0;
            for i in f.log.iter_mut() {
                if let BigLogItem::Part { name: "cover_tile", rect } = i {
                    seen += 1;
                    if seen == 2 {
                        rect.x += 3.0;
                    }
                }
            }
        },
        "tiles across",
    );
    expect_failure(
        |f, _| {
            let mut seen = 0;
            for i in f.log.iter_mut() {
                if let BigLogItem::Part { name: "cover_tile", rect } = i {
                    seen += 1;
                    if seen == 7 {
                        rect.y += 4.0;
                    }
                }
            }
        },
        "tiles down",
    );
}

#[test]
fn the_rules_notice_a_missing_extra_or_misplaced_frame() {
    let is_frame = |i: &Instance| i.params[3] == KIND_SHAPE && (i.params[1] - 6.0).abs() < 0.01 && i.color[3] > 0.99 && i.color[2] > 0.85 && i.color[0] < 0.25;
    expect_failure(|f, _| f.instances.retain(|i| !is_frame(i)), "no frame is drawn");
    expect_failure(
        |f, _| {
            let one = *f.instances.iter().find(|i| is_frame(i)).unwrap();
            f.instances.push(one);
        },
        "frames, not one",
    );
    expect_failure(
        |f, _| {
            for i in f.instances.iter_mut() {
                if is_frame(i) {
                    i.rect[0] += 4.0;
                }
            }
        },
        "not square round",
    );
    expect_failure(|_, o| o.focus = None, "nothing highlighted");
    expect_failure(
        |f, _| {
            for i in f.instances.iter_mut() {
                if is_frame(i) {
                    i.params[1] = 4.0;
                }
            }
        },
        "no frame is drawn",
    );
}

/// The frame of a window `h` high, so its thickness shows the scale.
#[test]
fn the_focus_frame_is_one_scaled_square_outline() {
    let Some((_gl, _r, _p)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for h in [800.0f32, 1200.0] {
        let st = base_state(h * 1.6, h);
        let s = h / 800.0;
        let mut batch = Batch::new();
        manga_draw::batch::set_square(false);
        let at = Rect::new(100.0, 200.0, 180.0, 250.0);
        parts::focus_frame(&mut batch, &st, at);
        let all = batch.instances();
        assert_eq!(all.len(), 1, "one instance");
        let i = all[0];
        assert_eq!(i.params[3], KIND_SHAPE);
        assert!((i.params[1] - 6.0 * s).abs() < 0.01, "6 scaled thick at {h}: {}", i.params[1]);
        assert_eq!(i.params[0], 0.0, "square corners even when the look rounds");
        assert!(is_colour(&i, ACCENT));
        assert!(rect_near(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), Rect::new(100.0 - 6.0 * s, 200.0 - 6.0 * s, 180.0 + 12.0 * s, 250.0 + 12.0 * s)));
    }
}

/// Every instance of what one part drew lies inside the part's rect.
fn only_inside(name: &str, batch: &Batch, rect: Rect) {
    for i in batch.instances() {
        let r = Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]);
        // A letter's picture may hang a pixel past its pen position.
        let slack = if i.params[3] == manga_draw::batch::KIND_GLYPH { 1.5 } else { 0.6 };
        assert!(inside(r, rect, slack), "{name}: drew {r:?} outside {rect:?}");
    }
}

#[test]
fn every_part_draws_inside_its_rect() {
    let Some((gl, mut r, _p)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in [(1280.0f32, 800.0f32), (1728.0, 1080.0)] {
        let mut st = base_state(w, h);
        let s = h / 800.0;
        let g = grid_geom(w, h);
        let l = list_geom(w, h);
        BIG_LOG.with(|g| g.borrow_mut().clear());
        // A frame has a time budget for new letters: go round until they are all in the atlas.
        manga_platform::render::settle_frames(8, |_| {
        r.begin_frame();
        BIG_LOG.with(|g| g.borrow_mut().clear());
        let t = title_geom(w, h, 1, 3, true);
        let tile = Rect::new(g.left, g.top, g.tile_w, g.tile_h);
        for focused in [false, true] {
            for two in [false, true] {
                let mut b = Batch::new();
                r.begin_frame();
                parts::cover_tile(&gl, &mut r, &mut b, &mut st, tile, &item("A rather long placeholder title for a tile", 12, 40), focused, 0.0, two);
                only_inside("cover_tile", &b, tile);
                let mut b = Batch::new();
                parts::cover_tile(&gl, &mut r, &mut b, &mut st, tile, &item("A rather long placeholder title for a tile", 12, 40), focused, 60.0 * s, two);
                only_inside("cover_tile slid", &b, tile);
            }
            let rect = Rect::new(l.left, l.top, l.width, l.row_h);
            for c in [
                row("A long placeholder title that keeps going past the end of the row", "Chapter 48 · 2 h ago", true, true, Some("Manga"), "Read", RowIcon::None, Some(0.4)),
                row("Title", "Chapter 1", true, false, None, "Watch", RowIcon::None, None),
            ] {
                let mut b = Batch::new();
                parts::list_row(&gl, &mut r, &mut b, &mut st, rect, &c, focused);
                only_inside("list_row", &b, rect);
            }
            let rect = Rect::new(t.list.x, t.list.y, t.list.w.max(500.0 * s), t.ep_h);
            for icon in [RowIcon::None, RowIcon::Done, RowIcon::Half(0.5), RowIcon::Downloaded] {
                let mut b = Batch::new();
                parts::list_row(&gl, &mut r, &mut b, &mut st, rect, &row("Episode 1", "A placeholder name that is rather long indeed, longer than it fits", false, false, None, "13 min left", icon, Some(0.5)), focused);
                only_inside("episode row", &b, rect);
            }
            let rect = Rect::new(36.0 * s, 100.0 * s, 388.0 * s, 72.0 * s);
            let mut b = Batch::new();
            parts::menu_row(&gl, &mut r, &mut b, &st, rect, "Leave big-screen mode and go on to something much longer", focused);
            only_inside("menu_row", &b, rect);
            let rect = Rect::new(100.0, 100.0, 64.0 * s, 64.0 * s);
            let mut b = Batch::new();
            parts::key_cap(&gl, &mut r, &mut b, &st, rect, "Backspace", focused);
            only_inside("key_cap", &b, rect);
            let rect = Rect::new(100.0, 100.0, 300.0 * s, 56.0 * s);
            let mut b = Batch::new();
            parts::big_button(&gl, &mut r, &mut b, &st, rect, "A button label that is far too long to fit", focused);
            only_inside("big_button", &b, rect);
        }
        let rect = Rect::new(l.left, l.top, l.width, 36.0 * s);
        let mut b = Batch::new();
        parts::section_label(&gl, &mut r, &mut b, &st, rect, "Yesterday and a much longer name than fits");
        only_inside("section_label", &b, rect);
        let area = Rect::new(48.0 * s, 150.0 * s, w - 96.0 * s, 400.0 * s);
        let mut b = Batch::new();
        parts::state_block(&gl, &mut r, &mut b, &st, area, "Nothing here yet", "Add a title to see it", Some(("Retry", true)));
        only_inside("state_block", &b, area);
        let mut b = Batch::new();
        let n0 = BIG_LOG.with(|g| g.borrow().len());
        parts::message(&gl, &mut r, &mut b, &st, manga_core::ui::BIG_ON_NOTE);
        let m = parts_named(&Frame { instances: vec![], log: BIG_LOG.with(|g| g.borrow()[n0..].to_vec()) }, "message")[0];
        only_inside("message", &b, m);
        let hs = hints_geom(w, h);
        assert!(m.y + m.h <= hs.strip.y + 0.01, "the message sits above the hints strip");
        let mut b = Batch::new();
        parts::top_bar(&gl, &mut r, &mut b, &st);
        only_inside("top_bar", &b, top_bar_geom(w, h).bar);
        let mut b = Batch::new();
        parts::hints_list(&gl, &mut r, &mut b, &st, &mock_hints());
        only_inside("hints_strip", &b, hs.strip);
        let mut b = Batch::new();
        parts::dim(&mut b, &st, Rect::new(0.0, 0.0, w, hs.strip.y));
        only_inside("dim", &b, Rect::new(0.0, 0.0, w, hs.strip.y));
        r.wants_redraw()
        });
        let words = BIG_LOG.with(|g| g.borrow().iter().filter(|i| matches!(i, BigLogItem::Text { .. })).count());
        assert!(words >= 40, "the parts drew only {words} lines of words, so the checks above saw little");
    }
}

#[test]
fn top_bar_and_hints_match_the_mockup() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = big_sample(BigKind::Message, big_setup(1280.0, 800.0)).unwrap();
    let f = draw_rest(&gl, &mut r, &mut pages, &mut st, None);
    let lb = parts_named(&f, "shoulder")[0];
    assert!(near(lb.x, 48.0) && near(lb.h, 34.0), "LB mark {lb:?}");
    let rb = parts_named(&f, "shoulder")[1];
    assert!(near(rb.h, 34.0) && rb.x > lb.x + lb.w, "RB mark {rb:?}");
    // The lit tab (Manga, the home page's own) has a 4 high blue line under its words.
    let under = parts_named(&f, "tab_underline");
    assert_eq!(under.len(), 1, "one lit tab");
    assert!(near(under[0].h, 4.0));
    let tab_words: Vec<Rect> = f.log.iter().filter_map(|i| if let BigLogItem::Text { role: BsText::Tab, rect, .. } = i { Some(*rect) } else { None }).collect();
    assert_eq!(tab_words.len(), 4, "four tabs");
    assert!(tab_words[0].x >= under[0].x && tab_words[0].x + tab_words[0].w <= under[0].x + under[0].w, "the line is under the lit tab");
    assert!(under[0].y >= tab_words[0].y + tab_words[0].h - 1.0, "the line is under the words");
    assert!(tab_words[1].x > under[0].x + under[0].w, "the other tabs are not under the line");
    assert!(f.instances.iter().any(|i| is_colour(i, ACCENT) && near(i.rect[3], 4.0) && near(i.rect[1], under[0].y)), "the line is blue");
    // The strip: rings of 36, 12 to the word, groups 44 apart, the first at 48.
    // (A frame has a time budget for new letters: go round until they are all in the atlas.)
    let mut hf = Frame { instances: vec![], log: vec![] };
    manga_platform::render::settle_frames(8, |_| {
        let mut b = Batch::new();
        BIG_LOG.with(|g| g.borrow_mut().clear());
        r.begin_frame();
        parts::hints_list(&gl, &mut r, &mut b, &st, &mock_hints());
        hf = Frame { instances: b.instances().to_vec(), log: BIG_LOG.with(|g| g.borrow().clone()) };
 r.wants_redraw()
});
    let rings = parts_named(&hf, "hint_ring");
    assert_eq!(rings.len(), 5);
    assert!(near(rings[0].x, 48.0), "first ring at {}", rings[0].x);
    assert!(rings.iter().all(|r| near(r.w, 36.0) && near(r.h, 36.0)));
    let words: Vec<Rect> = hf.log.iter().filter_map(|i| if let BigLogItem::Text { role: BsText::Hint, rect, .. } = i { Some(*rect) } else { None }).collect();
    assert_eq!(words.len(), 5);
    for (ring, word) in rings.iter().zip(&words) {
        let gap = word.x - (ring.x + ring.w);
        assert!((gap - 12.0).abs() <= 3.0, "ring to word is {gap}");
    }
    for k in 1..5 {
        let gap = rings[k].x - (words[k - 1].x + words[k - 1].w);
        assert!((gap - 44.0).abs() <= 3.0, "groups are {gap} apart");
    }
}

#[test]
fn a_kept_page_gets_the_frame_and_the_hints_strip() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.65);
    st.desktop = true;
    st.height = 800.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.set_window_width(1280.0);
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.screen = Screen::Main(MainTab::More);
    st.set_big_screen(true, true, &db);
    st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
    st.fit_frame();
    st.cmds.clear();
    assert_eq!(st.big_page(), Some(manga_core::ui::BigPage::Kept));
    let rect = Rect::new(300.0, 300.0, 400.0, 70.0);
    st.big.test_targets = Some(vec![Target { id: 1, rect }]);
    let f = draw_rest(&gl, &mut r, &mut pages, &mut st, Some("Kept_1280x800"));
    let frames: Vec<&Instance> = f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && (i.params[1] - 6.0).abs() < 0.01 && is_colour(i, ACCENT)).collect();
    assert_eq!(frames.len(), 1, "one frame");
    assert!(rect_near(Rect::new(frames[0].rect[0], frames[0].rect[1], frames[0].rect[2], frames[0].rect[3]), Rect::new(300.0, 300.0, 400.0, 70.0)), "a kept page's frame lies inside the control's box");
    assert_eq!(parts_named(&f, "hints_strip").len(), 1, "the hints strip is at the foot");
    assert!(rect_near(parts_named(&f, "hints_strip")[0], Rect::new(0.0, 736.0, 1280.0, 64.0)));
    assert!(parts_named(&f, "top_bar").is_empty(), "a kept page keeps its own header");
    // Nothing of it with the mode off.
    let mut off = AppState::new(1.0);
    off.desktop = true;
    off.height = 800.0;
    off.set_window_width(1280.0);
    off.settings.setup_done = true;
    off.screen = Screen::Main(MainTab::More);
    let f = draw_rest(&gl, &mut r, &mut pages, &mut off, None);
    assert!(f.log.is_empty(), "the normal interface logs nothing from big-screen parts");
}

#[test]
fn nothing_is_drawn_at_rest() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for kind in BigKind::ALL {
        let Some((_db, mut st)) = big_sample(kind, big_setup(1280.0, 800.0)) else { continue };
        draw_rest(&gl, &mut r, &mut pages, &mut st, None);
        assert!(!st.needs_scroll_frame(), "{kind:?} still asks for frames at rest");
    }
}

/// How much of the pixel run `from..to` (along one line of the picture) is the frame's blue.
fn blue_share(px: &[u8], w: usize, h: usize, a: (i32, i32), b: (i32, i32)) -> f32 {
    let (mut hit, mut n) = (0, 0);
    let (dx, dy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let (mut x, mut y) = a;
    loop {
        n += 1;
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            let i = (y as usize * w + x as usize) * 4;
            let near_c = |c: u8, want: u32| (c as i32 - want as i32).abs() <= 6;
            if near_c(px[i], (ACCENT >> 16) & 0xFF) && near_c(px[i + 1], (ACCENT >> 8) & 0xFF) && near_c(px[i + 2], ACCENT & 0xFF) {
                hit += 1;
            }
        }
        if (x, y) == b {
            break;
        }
        x += dx;
        y += dy;
    }
    hit as f32 / n as f32
}

/// The blue frame on a kept page or panel lies inside the control's box, whole, on every side.
#[test]
fn the_frame_on_kept_pages_and_panels_is_whole_and_exactly_on_the_control() {
    use manga_core::ui::big_kept_samples::{kept_sample, kept_setup, KeptPage};
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let cases: Vec<(&str, KeptPage, fn(&mut AppState), bool)> = vec![
        ("settings", KeptPage::Settings, |_| {}, false),
        ("history", KeptPage::History, |_| {}, false),
        ("history_question", KeptPage::History, |st| st.history_dialog = Some(manga_core::ui::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None }), true),
    ];
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0)] {
        for (name, page, open, _panel) in &cases {
            let (_db, mut st) = kept_sample(*page, kept_setup(w, h));
            open(&mut st);
            st.fit_frame();
            let size = (w as u32, h as u32);
            let mut batch = Batch::new();
            manga_platform::render::settle_frames(30, |_| {
                st.advance_motion_ms(100.0);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
            let px = gl.capture(size);
            save_rgba(&format!("frame_{name}_{w}x{h}"), &px);
            let rect = st.big_focus_rect().unwrap_or_else(|| panic!("{name}: nothing is highlighted"));
            let t = (6.0 * h / 800.0).round() as i32;
            let (x0, y0, x1, y1) = (rect.x.round() as i32, rect.y.round() as i32, (rect.x + rect.w).round() as i32, (rect.y + rect.h).round() as i32);
            let (wi, hi) = (w as usize, h as usize);
            assert!(x0 >= 0 && y0 >= 0 && x1 <= w as i32 && y1 <= h as i32, "{name} {w}x{h}: the control {rect:?} is not inside the window");
            let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
            // The middle of each side of the ring is blue along its whole length...
            let on = |a: (i32, i32), b: (i32, i32), side: &str| {
                let s = blue_share(&px, wi, hi, a, b);
                assert!(s > 0.97, "{name} {w}x{h}: the {side} of the frame is only {:.0}% blue", s * 100.0);
            };
            let m = t / 2;
            on((x0 + t, y0 + m), (x1 - t, y0 + m), "top");
            on((x0 + t, y1 - 1 - m), (x1 - t, y1 - 1 - m), "bottom");
            on((x0 + m, y0 + t), (x0 + m, y1 - t), "left");
            on((x1 - 1 - m, y0 + t), (x1 - 1 - m, y1 - t), "right");
            // ...and the line just outside it is not (the frame does not spill out of the box).
            let off = |a: (i32, i32), b: (i32, i32), side: &str| {
                let s = blue_share(&px, wi, hi, a, b);
                assert!(s < 0.3, "{name} {w}x{h}: blue lies outside the {side} of the control ({:.0}%)", s * 100.0);
            };
            off((x0 + t, y0 - 2), (x1 - t, y0 - 2), "top");
            off((x0 + t, y1 + 1), (x1 - t, y1 + 1), "bottom");
            off((x0 - 2, y0 + t), (x0 - 2, y1 - t), "left");
            off((x1 + 1, y0 + t), (x1 + 1, y1 - t), "right");
            let _ = (cx, cy);
        }
    }
}

/// The side menu and the options lists keep the mock's sizes: a 460 wide panel (menu at the
/// left edge, lists at the right), rows 72 high 10 apart under a head line, the lit row a blue
/// fill, and the page behind dimmed by plain black at 60% down to the hints strip.
#[test]
fn the_menu_and_the_option_lists_keep_the_mocks_sizes() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in SIZES {
        let s = h / 800.0;
        for kind in [BigKind::Menu, BigKind::MenuNoAddon, BigKind::Options, BigKind::OptionsChapter, BigKind::OptionsSite] {
            let (_db, mut st) = big_sample(kind, big_setup(w, h)).unwrap();
            let f = draw_rest(&gl, &mut r, &mut pages, &mut st, None);
            let label = format!("{kind:?} {w}x{h}");
            // The dim: one plain black 60% box over everything above the hints strip.
            let dims = parts_named(&f, "dim");
            assert_eq!(dims.len(), 1, "{label}: one dim");
            assert!(rect_near(dims[0], Rect::new(0.0, 0.0, w, h - 64.0 * s)), "{label}: dim {:?}", dims[0]);
            assert!(f.instances.iter().any(|i| i.params[3] == KIND_SHAPE && rect_near(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), dims[0]) && i.color[..3] == [0.0, 0.0, 0.0] && (i.color[3] - 0.6).abs() < 0.01), "{label}: the dim is black at 60%");
            // The panel: 460 wide, down to the strip, at the side the layer opens from.
            let panel = parts_named(&f, "panel");
            assert_eq!(panel.len(), 1, "{label}: one panel");
            let right = !matches!(kind, BigKind::Menu | BigKind::MenuNoAddon);
            let want = Rect::new(if right { w - 460.0 * s } else { 0.0 }, 0.0, 460.0 * s, h - 64.0 * s);
            assert!(rect_near(panel[0], want), "{label}: panel {:?} not {want:?}", panel[0]);
            // Rows: 72 high, 10 apart, in the panel with 36 at the sides (the edge line is 2).
            let rows = parts_named(&f, "menu_row");
            assert!(rows.len() >= 3, "{label}: rows");
            for (i, row) in rows.iter().enumerate() {
                assert!(near(row.h, 72.0 * s) && near(row.w, 386.0 * s), "{label}: row {i} is {row:?}");
                assert!(near(row.x, if right { want.x + 38.0 * s } else { 36.0 * s }), "{label}: row {i} at {}", row.x);
                if i > 0 {
                    assert!(near(row.y - rows[i - 1].y, 78.0 * s), "{label}: rows are {} apart", row.y - rows[i - 1].y);
                }
            }
            // The first row starts where the mock's does.
            assert!((rows[0].y - 86.6 * s).abs() <= 1.0 * s + 0.5, "{label}: first row at {}", rows[0].y);
            // The lit row is a blue fill, and only one is.
            let lit = f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && i.params[1] == 0.0 && is_colour(i, ACCENT) && (i.rect[2] - rows[0].w).abs() <= 1.0 && (i.rect[3] - rows[0].h).abs() <= 1.0).count();
            assert_eq!(lit, 1, "{label}: one lit row");
            // Black ground inside the panel.
            assert!(f.instances.iter().any(|i| i.params[3] == KIND_SHAPE && rect_near(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), want) && is_colour(i, BG)), "{label}: black panel");
        }
    }
}

#[test]
fn a_dialogs_keyboard_has_a_plain_black_page_with_the_question_above_the_field() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        let (_db, mut st) = big_sample(BigKind::SearchPassword, big_setup(w, h)).unwrap();
        let mut batch = Batch::new();
        let mut px = Vec::new();
        manga_platform::render::settle_frames(30, |_| {
            st.advance_motion_ms(100.0);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((w as u32, h as u32));
 r.wants_redraw()
});
        let g = keyboard_geom(w, h);
        // Between the field and the keyboard, and under the top band, nothing but black.
        let (y0, y1) = ((g.field.y + g.field.h + 6.0) as u32, (g.panel.y - 6.0) as u32);
        let mut lit = 0;
        for y in y0..y1 {
            for x in 0..w as u32 {
                let i = ((y * w as u32 + x) * 4) as usize;
                if px[i] > 8 || px[i + 1] > 8 || px[i + 2] > 8 {
                    lit += 1;
                }
            }
        }
        assert_eq!(lit, 0, "{w}x{h}: {lit} lit pixels between the field and the keyboard (the page shows through)");
        // And the question is there: some light pixels in the band above the field.
        let band = (g.field.y * 0.1) as u32..(g.field.y * 0.75) as u32;
        let words = band.flat_map(|y| (0..w as u32 / 2).map(move |x| (x, y))).filter(|&(x, y)| px[((y * w as u32 + x) * 4) as usize] > 200).count();
        assert!(words > 20, "{w}x{h}: no heading above the field");
    }
}

#[test]
fn the_continue_button_has_a_play_triangle_before_its_words() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for kind in [BigKind::Title, BigKind::TitleAnime] {
        let (_db, mut st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        let g = st.bs_title_geom();
        let f = draw_rest(&gl, &mut r, &mut pages, &mut st, Some(&format!("Triangle_{kind:?}")));
        // The triangle is thin slices of the button's ink colour (black on the lit button).
        let slices: Vec<&Instance> = f
            .instances
            .iter()
            .filter(|i| i.params[3] == KIND_SHAPE && is_colour(i, BG) && i.rect[2] < 4.0 && i.rect[3] > 4.0 && inside(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), g.primary, 0.0))
            .collect();
        assert!(slices.len() >= 8, "{kind:?}: {} slices of a play triangle on the Continue button", slices.len());
        let first_word = f.instances.iter().filter(|i| i.params[3] == KIND_GLYPH && inside(Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3]), g.primary, 0.0)).map(|i| i.rect[0]).fold(f32::MAX, f32::min);
        let tri_right = slices.iter().map(|i| i.rect[0] + i.rect[2]).fold(f32::MIN, f32::max);
        assert!(tri_right <= first_word, "{kind:?}: the triangle ends at {tri_right}, the words start at {first_word}");
    }
}

fn pixel(px: &[u8], w: usize, x: f32, y: f32) -> [u8; 3] {
    let i = (y.round() as usize * w + x.round() as usize) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn is_px(c: [u8; 3], rgb: u32) -> bool {
    let want = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
    (0..3).all(|k| (c[k] as i32 - want[k] as i32).abs() <= 8)
}

/// Draws the state at rest and returns the last frame's pixels with what the parts logged.
fn rest_pixels(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, Frame) {
    let mut batch = Batch::new();
    let size = (st.window_w() as u32, st.height as u32);
    let mut px = Vec::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        BIG_LOG.with(|l| l.borrow_mut().clear());
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
 r.wants_redraw()
});
    (px, Frame { instances: batch.instances().to_vec(), log: BIG_LOG.with(|l| l.borrow().clone()) })
}

/// A lit filled blue control has the mock's look: the fill, a black gap ring, then the blue frame,
/// on all four sides.
#[test]
fn a_lit_filled_button_has_a_black_gap_ring_and_then_the_blue_frame() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let mut seen = Vec::new();
    for kind in BigKind::ALL {
        for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0)] {
            let Some((_db, mut st)) = big_sample(kind, big_setup(w, h)) else { continue };
            let (px, f) = rest_pixels(&gl, &mut r, &mut pages, &mut st);
            let Some(focus) = st.big_focus_rect() else { continue };
            let lit_button = parts_named(&f, "big_button").into_iter().any(|b| rect_near(b, focus));
            if !lit_button {
                continue;
            }
            seen.push(kind);
            let s = h / 800.0;
            let (gap, fr) = (5.0 * s, 6.0 * s);
            let (x0, y0, x1, y1) = (focus.x.round(), focus.y.round(), (focus.x + focus.w).round(), (focus.y + focus.h).round());
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let wi = w as usize;
            // Each side: a point in the gap (black) and a point in the frame (blue).
            for (side, g, b) in [
                ("left", (x0 - gap / 2.0, cy), (x0 - gap - fr / 2.0, cy)),
                ("right", (x1 + gap / 2.0, cy), (x1 + gap + fr / 2.0, cy)),
                ("top", (cx, y0 - gap / 2.0), (cx, y0 - gap - fr / 2.0)),
                ("bottom", (cx, y1 + gap / 2.0), (cx, y1 + gap + fr / 2.0)),
            ] {
                assert!(is_px(pixel(&px, wi, g.0, g.1), BG), "{kind:?} {w}x{h}: the gap on the {side} is not black: {:?}", pixel(&px, wi, g.0, g.1));
                assert!(is_px(pixel(&px, wi, b.0, b.1), ACCENT), "{kind:?} {w}x{h}: the frame on the {side} is not blue: {:?}", pixel(&px, wi, b.0, b.1));
            }
            // The fill itself is still blue inside the box.
            assert!(is_px(pixel(&px, wi, x0 + 4.0 * s, y0 + 4.0 * s), ACCENT), "{kind:?} {w}x{h}: the button is not filled");
        }
    }
    assert!(seen.len() >= 4, "only {seen:?} had a lit filled button to measure");
}

/// On a kept page the same ring sits inside the control's box: frame at the edge, black gap, fill.
#[test]
fn a_lit_download_button_on_the_addons_page_has_the_ring_inside_its_box() {
    use manga_core::ui::big_kept_samples::{kept_sample, kept_setup, KeptPage};
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0)] {
        let (db, mut st) = kept_sample(KeptPage::Addons, kept_setup(w, h));
        st.fit_frame();
        let s = h / 800.0;
        let (gap, fr) = (5.0 * s, 6.0 * s);
        let wi = w as usize;
        // The first button (Download, filled blue) is lit: frame at the edge, black gap, then the fill.
        let (px, _f) = rest_pixels(&gl, &mut r, &mut pages, &mut st);
        save_rgba(&format!("addons_lit_0_{w}x{h}"), &px);
        let first = st.big_focus_rect().expect("a highlight on the Add-ons page");
        let (x0, y0, x1, y1) = (first.x.round(), first.y.round(), (first.x + first.w).round(), (first.y + first.h).round());
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        for (side, b, g) in [
            ("left", (x0 + fr / 2.0, cy), (x0 + fr + gap / 2.0, cy)),
            ("right", (x1 - fr / 2.0, cy), (x1 - fr - gap / 2.0, cy)),
            ("top", (cx, y0 + fr / 2.0), (cx, y0 + fr + gap / 2.0)),
            ("bottom", (cx, y1 - fr / 2.0), (cx, y1 - fr - gap / 2.0)),
        ] {
            assert!(is_px(pixel(&px, wi, b.0, b.1), ACCENT), "{w}x{h}: the frame on the {side} is not blue");
            assert!(is_px(pixel(&px, wi, g.0, g.1), BG), "{w}x{h}: the gap on the {side} is not black: {:?}", pixel(&px, wi, g.0, g.1));
        }
        // The highlight moves on (to the Delete button, which is not filled): the Download button
        // is plain again, with no ring, and the new one has the plain frame.
        st.big_press(PadButton::Pad(manga_core::ui::Dir::Down), 0, &db);
        let (px, _f) = rest_pixels(&gl, &mut r, &mut pages, &mut st);
        save_rgba(&format!("addons_lit_1_{w}x{h}"), &px);
        let second = st.big_focus_rect().unwrap();
        assert_ne!(first, second, "the highlight moved");
        assert!(is_px(pixel(&px, wi, x0 + fr + gap / 2.0, cy), ACCENT), "{w}x{h}: the unlit Download button still has a ring");
        assert!(is_px(pixel(&px, wi, second.x + fr / 2.0, second.y + second.h / 2.0), ACCENT), "{w}x{h}: the lit button has no frame");
    }
}

/// The pixels of one frame of `st` drawn at rest.
fn rest_shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, Frame) {
    let f = draw_rest(gl, r, pages, st, None);
    (gl.capture((st.window_w() as u32, st.height as u32)), f)
}

/// A panel of the normal interface opened over a big page (Sort and filter over the grid, the
/// Torrentio notice over a site) is drawn over the big page itself: its top bar is there, a flat
/// black layer covers the rest (no cover, no title of the normal page, no highlight of the
/// page), and the panel sits whole between the top bar and the hints strip with the blue frame
/// on a control inside it. The version list over Updates is the big Versions list.
#[test]
fn a_normal_panel_over_a_big_page_is_drawn_and_lit() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    type Open = fn(&mut AppState);
    // (name, the sample with the panel, how to open it, the plain page's sample for the top bar)
    let cases: Vec<(&str, BigKind, Open, BigKind)> = vec![
        ("sort_and_filter_over_grid", BigKind::GridManga, |st| st.lib_sheet_open = true, BigKind::GridManga),
        ("notice_over_site", BigKind::Site, |st| st.torrentio_notice = true, BigKind::Site),
        ("versions_over_updates", BigKind::VersionsList, |st| {
            st.screen = Screen::Main(MainTab::Updates);
            st.back_stack.clear();
        }, BigKind::Updates),
    ];
    for (w, h) in SIZES {
        for (name, kind, open, plain) in &cases {
            let (_db, mut st) = big_sample(*kind, big_setup(w, h)).unwrap();
            open(&mut st);
            st.fit_frame();
            let versions = *name == "versions_over_updates";
            if versions {
                assert_eq!(st.big_layer(), Some(manga_core::ui::BigLayer::Versions), "{name}: the big version list");
            } else {
                assert!(st.modal_open() && st.big_kept_panel_over_page(), "{name}: a normal panel over a big page");
            }
            let (px, f) = rest_shot(&gl, &mut r, &mut pages, &mut st);
            save_rgba(&format!("panel_{name}_{w}x{h}"), &px);
            let (wi, hi) = (w as usize, h as usize);
            let bar = top_bar_geom(w, h).bar;
            let strip = hints_geom(w, h).strip;
            let panel = if versions { st.bs_versions_view().unwrap().panel } else { st.modal_shape().unwrap().1 };
            // Between the top bar's lower line and the hints strip, whole.
            assert!(panel.y >= bar.y + bar.h - 1.0 && panel.y + panel.h <= strip.y + 1.0, "{name} {w}x{h}: the panel {panel:?} is not between the top bar and the hints strip");
            // The big top bar and the hints strip are there.
            assert_eq!(parts_named(&f, "top_bar").len(), 1, "{name} {w}x{h}: the big top bar is behind the panel");
            assert_eq!(parts_named(&f, "hints_strip").len(), 1, "{name}: the hints strip is at the foot");
            // The bar is the plain big page's bar, pixel for pixel: no title of the normal page.
            let (_db2, mut st2) = big_sample(*plain, big_setup(w, h)).unwrap();
            st2.fit_frame();
            let (px2, _) = rest_shot(&gl, &mut r, &mut pages, &mut st2);
            // (A panel's own scrim may dim the bar, so the shapes are compared, not the colours.)
            let sum = |p: &[u8], i: usize| p[i] as i32 + p[i + 1] as i32 + p[i + 2] as i32;
            let mut foreign = 0;
            let mut missing = 0;
            for k in 0..(bar.y + bar.h) as usize * wi {
                let (a, b) = (sum(&px, k * 4), sum(&px2, k * 4));
                if a > 60 && b < 30 {
                    foreign += 1;
                }
                if b > 240 && a < 15 {
                    missing += 1;
                }
            }
            assert!(foreign == 0 && missing == 0, "{name} {w}x{h}: the top bar is not the big page's own ({foreign} pixels of something else, {missing} missing)");
            // Drawn: the panel's body is among the shapes.
            let near = |i: &Instance| (i.rect[0] - panel.x).abs() < 3.0 && (i.rect[1] - panel.y).abs() < 3.0 && (i.rect[2] - panel.w).abs() < 3.0 && (i.rect[3] - panel.h).abs() < 3.0;
            assert!(f.instances.iter().any(near), "{name} {w}x{h}: no shape is the panel's body {panel:?}");
            // Nothing of the page lit outside the panel, and (for the flat layer) nothing at all.
            let (mut blue, mut lit) = (0, 0);
            for y in (bar.y + bar.h) as usize + 1..strip.y as usize - 1 {
                for x in 0..wi {
                    if panel.x - 8.0 <= x as f32 && (x as f32) <= panel.x + panel.w + 8.0 && panel.y - 8.0 <= y as f32 && (y as f32) <= panel.y + panel.h + 8.0 {
                        continue;
                    }
                    let i = (y * wi + x) * 4;
                    if px[i] as i32 + px[i + 1] as i32 + px[i + 2] as i32 > 12 {
                        lit += 1;
                    }
                    let near_c = |c: u8, want: u32| (c as i32 - want as i32).abs() <= 6;
                    if near_c(px[i], (ACCENT >> 16) & 0xFF) && near_c(px[i + 1], (ACCENT >> 8) & 0xFF) && near_c(px[i + 2], ACCENT & 0xFF) {
                        blue += 1;
                    }
                }
            }
            assert_eq!(blue, 0, "{name} {w}x{h}: {blue} highlight-coloured pixels of the page show outside the panel");
            if !versions {
                assert_eq!(lit, 0, "{name} {w}x{h}: the page shows round the panel ({lit} lit pixels): the layer is not flat black");
            }
            // Lit: the frame lies whole on a control inside the panel.
            let rect = st.big_focus_rect().unwrap_or_else(|| panic!("{name}: nothing is highlighted"));
            assert!(rect.x >= panel.x - 2.0 && rect.y >= panel.y - 2.0 && rect.x + rect.w <= panel.x + panel.w + 2.0 && rect.y + rect.h <= panel.y + panel.h + 2.0, "{name}: the lit control {rect:?} is not in the panel {panel:?}");
            let t = (6.0 * h / 800.0).round() as i32;
            let (x0, y0, x1, y1) = (rect.x.round() as i32, rect.y.round() as i32, (rect.x + rect.w).round() as i32, (rect.y + rect.h).round() as i32);
            let m = t / 2;
            for (a, b, side) in [((x0 + t, y0 + m), (x1 - t, y0 + m), "top"), ((x0 + t, y1 - 1 - m), (x1 - t, y1 - 1 - m), "bottom"), ((x0 + m, y0 + t), (x0 + m, y1 - t), "left"), ((x1 - 1 - m, y0 + t), (x1 - 1 - m, y1 - t), "right")] {
                let sh = blue_share(&px, wi, hi, a, b);
                assert!(sh > 0.97, "{name} {w}x{h}: the {side} of the frame is only {:.0}% blue", sh * 100.0);
            }
        }
    }
}

/// A title with no chapters shows the normal page's words in the list's room, and a title with
/// chapters shows no such block; the highlight is on the library button, fully drawn.
#[test]
fn a_title_with_no_chapters_shows_its_message_in_the_list_room() {
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in SIZES.into_iter().chain([(3840.0, 2160.0)]) {
        let (_db, mut st) = big_sample(BigKind::TitleNoChapters, big_setup(w, h)).unwrap();
        let area = st.bs_title_layout().area;
        let f = draw_rest(&gl, &mut r, &mut pages, &mut st, Some(&format!("TitleNoChapters_{w}x{h}")));
        let blocks = parts_named(&f, "state_block");
        assert_eq!(blocks.len(), 1, "{w}x{h}: one message block");
        assert!(rect_near(blocks[0], area), "{w}x{h}: the message fills the list's room {:?} vs {area:?}", blocks[0]);
        let lines = f.log.iter().filter(|i| matches!(i, BigLogItem::Text { role: BsText::StateLine, part, .. } if rect_near(*part, area))).count();
        assert_eq!(lines, 1, "{w}x{h}: the message's line is drawn in the list's room");
        let lit = st.big_focus_rect().expect("something is lit");
        assert!(rect_near(lit, st.bs_title_geom().library), "{w}x{h}: the library button is lit");
        let (_db, mut full) = big_sample(BigKind::Title, big_setup(w, h)).unwrap();
        let f = draw_rest(&gl, &mut r, &mut pages, &mut full, None);
        assert!(parts_named(&f, "state_block").is_empty(), "{w}x{h}: a title with chapters shows no message block");
    }
}

const WALK_SIZES: [(f32, f32); 5] = [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)];

/// Draws a few frames (a state that never moved needs no more) and returns the last one's shapes,
/// logged parts and, when asked for, its picture.
fn draw_few(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Frame, Vec<u8>) {
    let mut batch = Batch::new();
    let size = (st.window_w() as u32, st.height as u32);
    // At least four frames of motion, then as many more as the renderer asks for: it spreads new
    // letters over frames (a time budget each) and says so with `wants_redraw`, so on a busy machine
    // a fixed count of frames can end with words still waiting to be drawn.
    for n in 0..400 {
        st.advance_motion_ms(100.0);
        BIG_LOG.with(|l| l.borrow_mut().clear());
        draw_app(gl, r, pages, &mut batch, st);
        if n >= 3 && !r.wants_redraw() {
            break;
        }
    }
    // A picture that could not be read back fails here with the reason, not later as "nothing is drawn".
    let px = gl.capture_checked(size).unwrap_or_else(|why| panic!("the render could not be captured: {why}"));
    (Frame { instances: batch.instances().to_vec(), log: BIG_LOG.with(|l| l.borrow().clone()) }, px)
}

/// The lit frames of a frame: shapes in the accent blue as thick as the frame is at this height.
fn lit_frames(f: &Frame, h: f32) -> Vec<Rect> {
    let t = 6.0 * h / 800.0;
    f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && (i.params[1] - t).abs() < 0.6 && is_colour(i, ACCENT)).map(|i| Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3])).collect()
}

/// No lit frame touches or crosses the window's edge: every kept page, lit on each of its
/// controls in turn (up to a dozen), at every window shape; the frame is drawn inside the
/// control's box, so the box must keep the frame's own thickness clear of the edge.
#[test]
fn no_lit_frame_on_a_kept_page_touches_the_window_edge() {
    use manga_core::ui::big_kept_samples::{extensions_tab_sample, kept_sample, kept_setup, KeptPage};
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    let mut bad = Vec::new();
    for (w, h) in WALK_SIZES {
        let t = 6.0 * h / 800.0;
        let mut states: Vec<(String, MangaDb, AppState)> = Vec::new();
        for p in KeptPage::ALL {
            let (db, st) = kept_sample(p, kept_setup(w, h));
            states.push((format!("{p:?}"), db, st));
        }
        let (db, st) = extensions_tab_sample(kept_setup(w, h));
        states.push(("Extensions tab".into(), db, st));
        for (name, db, mut st) in states {
            st.big_focus_target();
            for step in 0..12 {
                let (f, _) = draw_few(&gl, &mut r, &mut pages, &mut st);
                for fr in lit_frames(&f, h) {
                    if fr.x < t - 0.5 || fr.x + fr.w > w - t + 0.5 {
                        bad.push(format!("{name} {w}x{h} lit control {step}: frame {fr:?} touches the window edge"));
                    }
                }
                st.big_press(PadButton::Pad(manga_core::ui::Dir::Down), 5_000, &db);
            }
        }
    }
    bad.dedup();
    assert!(bad.is_empty(), "{} frames:\n{}", bad.len(), bad.join("\n"));
}

/// The Extensions page's paste field: its lit frame is exactly the drawn field, and the
/// field says to press A (not "click here") with big-screen mode on.
#[test]
fn the_extensions_paste_field_is_lit_on_the_drawn_card_with_no_click_words() {
    use manga_core::ui::big_kept_samples::{extensions_tab_sample, kept_setup};
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in WALK_SIZES {
        let (_db, mut st) = extensions_tab_sample(kept_setup(w, h));
        let Some((ry, rh, _)) = st.ext_top_rows().into_iter().find(|r| r.2 == manga_core::ui::ExtRow::RepoCard) else { continue };
        assert!(st.paste_field_words(true).starts_with("Press A to type"), "{w}x{h}");
        // Light the paste field.
        let want_y = st.header_bottom() - st.scroll_y + ry;
        st.big_focus_target();
        let mut lit = false;
        for _ in 0..12 {
            if st.big_focus_rect().is_some_and(|f| (f.y - want_y).abs() < 1.0) {
                lit = true;
                break;
            }
            st.big_press(PadButton::Pad(manga_core::ui::Dir::Down), 5_000, &_db);
        }
        assert!(lit, "{w}x{h}: the paste field cannot be lit");
        let (f, _) = draw_few(&gl, &mut r, &mut pages, &mut st);
        let frames = lit_frames(&f, h);
        assert_eq!(frames.len(), 1, "{w}x{h}: one frame");
        let card = f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && !is_colour(i, ACCENT)).map(|i| Rect::new(i.rect[0], i.rect[1], i.rect[2], i.rect[3])).find(|c| (c.x - frames[0].x).abs() <= 1.0 && (c.y - frames[0].y).abs() <= 1.0 && (c.w - frames[0].w).abs() <= 1.0 && (c.h - frames[0].h).abs() <= 1.0 && *c != frames[0]);
        assert!(card.is_some(), "{w}x{h}: the frame {:?} is not on a drawn card; shapes near: {:?}", frames[0], f.instances.iter().filter(|i| i.params[3] == KIND_SHAPE && (i.rect[1] - frames[0].y).abs() < 30.0).map(|i| i.rect).collect::<Vec<_>>());
    }
}

/// The first-start guide in big-screen mode: the step line is in view above the content on every
/// page, Skip's word has the same room all round as a lit button's label, and between the content
/// and the buttons there is a clean black gap (nothing of the content shows through or under).
#[test]
fn the_first_start_guide_has_its_step_line_in_view_skip_room_and_a_clean_gap() {
    first_start_guide_check(None);
}

/// The same check with a letter budget so small that every frame draws only a few words: the
/// words still arrive (the picture is taken once the renderer wants no more frames), which is what
/// a full run on a busy machine does by itself. With a fixed four frames this failed with
/// "Skip's word is not drawn" and "the step line is not drawn".
#[test]
fn the_first_start_guide_words_arrive_however_slowly_the_letters_are_made() {
    first_start_guide_check(Some(std::time::Duration::from_micros(300)));
}

fn first_start_guide_check(budget: Option<std::time::Duration>) {
    use manga_core::ui::big_kept_samples::{kept_sample, kept_setup, KeptPage};
    use manga_core::ui::SetupPage;
    let Some((gl, mut r, mut pages)) = renderer() else { return eprintln!("no graphics card: skipped") };
    if let Some(b) = budget {
        r.set_glyph_budget(b);
    }
    let ink = |c: &[u8]| c[0] as i32 + c[1] as i32 + c[2] as i32 > 150;
    for (w, h) in WALK_SIZES {
        let t = 6.0 * h / 800.0;
        let gap = filled_gap(h);
        for p in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
            let label = format!("{p:?} {w}x{h}");
            let (_db, mut st) = kept_sample(KeptPage::Setup(p), kept_setup(w, h));
            st.big_focus_target();
            let (f, px) = draw_few(&gl, &mut r, &mut pages, &mut st);
            let l = st.setup_layout();
            let (wi, hi) = (w as usize, h as usize);
            let at = |x: usize, y: usize| &px[(y * wi + x) * 4..(y * wi + x) * 4 + 4];
            save_rgba(&format!("Setup_{p:?}_{w}x{h}"), &px);
            // The step line is drawn, in view above the content.
            if p.step().is_some() {
                let c = l.counter;
                let mut n = 0;
                for y in (c.y as usize)..((c.y + c.h) as usize).min(hi) {
                    for x in (c.x as usize)..((c.x + c.w) as usize).min(wi) {
                        n += ink(at(x, y)) as usize;
                    }
                }
                assert!(n > 40, "{label}: the step line is not drawn above the content ({n} light pixels)");
            }
            // The gap between the content and the buttons is clean black.
            let (y0, y1) = (l.view_bottom.ceil() as usize, (l.primary.y.floor() as usize).min(hi));
            for y in y0..y1 {
                for x in (l.x as usize)..((l.x + l.w) as usize).min(wi) {
                    assert!(!ink(at(x, y)), "{label}: content shows in the gap above the buttons at ({x},{y})");
                }
            }
            // Nothing of the content is drawn in the footer between or round the buttons.
            let btns: Vec<Rect> = std::iter::once(l.primary).chain(l.secondary).chain(l.tertiary).collect();
            let last = btns.iter().map(|b| b.y + b.h).fold(0.0f32, f32::max).ceil() as usize;
            for y in (l.view_bottom.ceil() as usize)..last.min(hi) {
                for x in (l.x as usize)..((l.x + l.w) as usize).min(wi) {
                    let under = btns.iter().any(|b| b.contains(x as f32 + 0.5, y as f32 + 0.5));
                    assert!(under || !ink(at(x, y)), "{label}: content shows beside the buttons at ({x},{y})");
                }
            }
            // Welcome's two look cards show whole, each with its name; the chosen one has its tick.
            if p == SetupPage::Welcome {
                let on_x = |c: &Rect| ((c.x + c.w * 0.75) as usize, (c.y + c.h * 0.78) as usize);
                for (i, c) in l.looks.iter().enumerate() {
                    assert!(c.y + c.h <= l.view_bottom + 0.5, "{label}: look card {i} runs under the buttons");
                    // The name sits at the card's foot, at the left.
                    let mut n = 0;
                    for y in ((c.y + c.h * 0.74) as usize)..((c.y + c.h - 2.0) as usize) {
                        for x in ((c.x + 6.0) as usize)..((c.x + c.w * 0.5) as usize) {
                            n += ink(at(x, y)) as usize;
                        }
                    }
                    assert!(n > 60, "{label}: look card {i} shows no name ({n} light pixels)");
                }
                // The chosen look's tick: blue pixels at the foot of its card on the right.
                let blue = |c: &[u8]| (c[0] as i32 - 0x33).abs() < 12 && (c[1] as i32 - 0xB5).abs() < 12 && (c[2] as i32 - 0xE5).abs() < 12;
                let chosen = if st.settings.look == manga_core::model::Look::Modern { 1 } else { 0 };
                let c = l.looks[chosen];
                let _ = on_x(&c);
                let mut n = 0;
                for y in ((c.y + c.h * 0.6) as usize)..((c.y + c.h) as usize) {
                    for x in ((c.x + c.w * 0.8) as usize)..((c.x + c.w) as usize).min(wi) {
                        n += blue(at(x, y)) as usize;
                    }
                }
                assert!(n > 20, "{label}: the chosen look card shows no tick ({n} blue pixels)");
            }
            // Skip, lit: the word keeps the frame's thickness and the same black gap from every side.
            if let Some(skip) = l.skip {
                let frames = lit_frames(&f, h);
                assert!(frames.iter().any(|fr| rect_near(*fr, skip)), "{label}: Skip is not the lit control, frames {frames:?}");
                let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0usize, usize::MAX, 0usize);
                let inner = (t + 1.0).ceil() as usize;
                for y in (skip.y as usize + inner)..((skip.y + skip.h) as usize - inner) {
                    for x in (skip.x as usize + inner)..((skip.x + skip.w) as usize - inner) {
                        if ink(at(x, y)) {
                            x0 = x0.min(x);
                            x1 = x1.max(x);
                            y0 = y0.min(y);
                            y1 = y1.max(y);
                        }
                    }
                }
                assert!(x0 != usize::MAX, "{label}: Skip's word is not drawn");
                let room = [x0 as f32 - skip.x - t, skip.x + skip.w - 1.0 - x1 as f32 - t, y0 as f32 - skip.y - t, skip.y + skip.h - 1.0 - y1 as f32 - t];
                assert!(room.iter().all(|m| *m >= gap - 1.0), "{label}: Skip's word has only {room:?} of room inside its frame (a lit button keeps {gap})");
            }
        }
    }
}
