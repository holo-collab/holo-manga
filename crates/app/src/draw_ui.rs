//! Dark Holo OpenGL ES 3.0 UI & 120Hz GPU Manga Reader rendering.

use std::collections::HashMap;

use manga_core::model::{MangaItem, ReaderMode};
use manga_core::ui::{AppState, BrowseFeed, BrowseSubTab, EXT_LANG_CHIPS, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::page_pass::PagePass;
use manga_platform::render::Renderer;

const BG: u32 = 0x0C0C0C;
const BAR: u32 = 0x141414;
const CARD: u32 = 0x181818;
const DIV: u32 = 0x262626;
const HOLO: u32 = 0x33B5E5;
const GREEN: u32 = 0x99CC00;
const ORANGE: u32 = 0xFFBB33;
const RED: u32 = 0xFF4444;
const WHITE: u32 = 0xF5F5F5;
const SUB: u32 = 0x9A9A9A;
const DIM: u32 = 0x626262;

pub struct CoverStore {
    pub uploaded: HashMap<String, (u32, u32)>,
}

impl CoverStore {
    pub fn new() -> Self {
        Self { uploaded: HashMap::new() }
    }
}

pub fn draw_app(
    gl: &glow::Context,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    covers: &CoverStore,
) {
    let screen = (st.width as i32, st.height as i32);
    let screen_u = (st.width as u32, st.height as u32);

    r.begin_frame();
    batch.clear();

    if st.screen == Screen::Reader {
        draw_reader_screen(gl, r, page_pass, batch, st, screen, screen_u);
        return;
    }

    // Standard UI background
    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(BG), 0.0);

    match st.screen.clone() {
        Screen::Main(tab) => {
            draw_main_content(gl, r, batch, st, covers, tab);
            draw_main_header(gl, r, batch, st, tab);
            draw_bottom_tabs(gl, r, batch, st, tab);
        }
        Screen::SourceBrowse => {
            draw_source_browse(gl, r, batch, st, covers);
            draw_sub_header(
                gl,
                r,
                batch,
                st,
                &st.active_source.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "Source".into()),
                &["WEB", "FIND"],
            );
        }
        Screen::MangaDetail => {
            draw_manga_detail(gl, r, batch, st, covers);
            let title = st
                .detail_manga
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_else(|| "Manga".into());
            draw_sub_header(gl, r, batch, st, &title, &["WEB"]);
        }
        Screen::Extensions => {
            let hb = st.header_bottom();
            let view_h = (st.height - st.bot_ins - hb).max(1.0);
            draw_extensions_body(gl, r, batch, st, hb, view_h);
            draw_sub_header(gl, r, batch, st, "Extensions", &["FIND", "+ REPO"]);
        }
        Screen::Settings => {
            draw_settings(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Settings", &[]);
        }
        Screen::Reader => {}
    }

    draw_toast(gl, r, batch, st);
    r.draw(gl, batch, screen);
}

fn draw_main_header(gl: &glow::Context, r: &mut Renderer, batch: &mut Batch, st: &AppState, tab: MainTab) {
    let d = st.density;
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(BAR), 0.0);
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(HOLO), 0.0);

    let title = match tab {
        MainTab::Library => "Library",
        MainTab::Updates => "Updates",
        MainTab::History => "History",
        MainTab::Browse => "Browse",
        MainTab::More => "More",
    };
    let ty = st.top_ins + 34.0 * d;
    let tw = r.text(gl, batch, title, 16.0 * d, ty, 20.0 * d, st.width - 180.0 * d, Rgba::hex(WHITE), Weight::Bold);

    match tab {
        MainTab::Library => {
            // Mihon library count pill next to title
            if !st.library.is_empty() {
                let cnt = st.library.len().to_string();
                let cw = (r.measure(&cnt, 11.0 * d, 48.0 * d, Weight::Bold) + 12.0 * d).max(22.0 * d);
                let px = 16.0 * d + tw + 8.0 * d;
                batch.rect(Rect::new(px, st.top_ins + 16.0 * d, cw, 20.0 * d), Rgba::hex(HOLO).with_alpha(0.22), 10.0 * d);
                r.text(gl, batch, &cnt, px + 6.0 * d, st.top_ins + 30.0 * d, 11.0 * d, cw, Rgba::hex(HOLO), Weight::Bold);
            }
            r.text(gl, batch, "FIND", st.width - 166.0 * d, ty, 13.0 * d, 48.0 * d, Rgba::hex(SUB), Weight::Bold);
            let cols_lbl = format!("{}x", st.settings.library_columns);
            r.text(gl, batch, &cols_lbl, st.width - 104.0 * d, ty, 13.0 * d, 36.0 * d, Rgba::hex(SUB), Weight::Bold);
            r.text(gl, batch, "SYNC", st.width - 56.0 * d, ty, 13.0 * d, 48.0 * d, Rgba::hex(HOLO), Weight::Bold);
        }
        MainTab::Updates => {
            r.text(gl, batch, "SYNC", st.width - 58.0 * d, ty, 13.0 * d, 48.0 * d, Rgba::hex(HOLO), Weight::Bold);
        }
        MainTab::Browse => match st.browse_subtab {
            BrowseSubTab::Sources => {
                let lbl = format!("LANG: {}", st.source_lang_filter);
                batch.rect(Rect::new(st.width - 86.0 * d, st.top_ins + 14.0 * d, 72.0 * d, 26.0 * d), Rgba::hex(HOLO).with_alpha(0.18), 3.0 * d);
                let lw = r.measure(&lbl, 11.0 * d, 68.0 * d, Weight::Bold);
                r.text(gl, batch, &lbl, st.width - 86.0 * d + (72.0 * d - lw) * 0.5, st.top_ins + 31.0 * d, 11.0 * d, 68.0 * d, Rgba::hex(HOLO), Weight::Bold);
            }
            BrowseSubTab::Extensions => {
                r.text(gl, batch, "FIND", st.width - 134.0 * d, ty, 13.0 * d, 52.0 * d, Rgba::hex(SUB), Weight::Bold);
                r.text(gl, batch, "+ REPO", st.width - 72.0 * d, ty, 13.0 * d, 64.0 * d, Rgba::hex(HOLO), Weight::Bold);
            }
        },
        MainTab::History => {
            r.text(gl, batch, "CLEAR", st.width - 68.0 * d, ty, 13.0 * d, 60.0 * d, Rgba::hex(ORANGE), Weight::Bold);
        }
        MainTab::More => {}
    }
}

fn draw_sub_header(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    title: &str,
    actions: &[&str],
) {
    let d = st.density;
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(BAR), 0.0);
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(HOLO), 0.0);

    let ty = st.top_ins + 34.0 * d;
    r.text(gl, batch, "<", 16.0 * d, ty, 20.0 * d, 32.0 * d, Rgba::hex(HOLO), Weight::Bold);
    let right_pad = (actions.len() as f32) * 68.0 * d + 16.0 * d;
    r.text(gl, batch, title, 48.0 * d, ty, 17.0 * d, (st.width - 48.0 * d - right_pad).max(60.0), Rgba::hex(WHITE), Weight::Bold);

    for (i, act) in actions.iter().rev().enumerate() {
        let ax = st.width - (i as f32 + 1.0) * 66.0 * d;
        r.text(gl, batch, act, ax, ty, 13.0 * d, 62.0 * d, Rgba::hex(HOLO), Weight::Bold);
    }
}

fn draw_bottom_tabs(gl: &glow::Context, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let d = st.density;
    let top = st.bottom_bar_top();
    let h = st.height - top;
    batch.rect(Rect::new(0.0, top, st.width, h), Rgba::hex(BAR), 0.0);
    batch.rect(Rect::new(0.0, top, st.width, 1.0 * d), Rgba::hex(DIV), 0.0);

    let tab_w = st.width / MainTab::ALL.len() as f32;
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let x0 = i as f32 * tab_w;
        let cx = x0 + tab_w * 0.5;
        let is_act = *t == active;
        if is_act {
            batch.rect(Rect::new(x0 + 6.0 * d, top, tab_w - 12.0 * d, 3.0 * d), Rgba::hex(HOLO), 0.0);
            batch.rect(Rect::new(cx - 24.0 * d, top + 8.0 * d, 48.0 * d, 24.0 * d), Rgba::hex(HOLO).with_alpha(0.14), 12.0 * d);
        }
        let col = if is_act { Rgba::hex(HOLO) } else { Rgba::hex(SUB) };
        let iy = top + 12.0 * d;
        // Crisp geometric Dark Holo vector icons for Mihon's 5 tabs
        match t {
            MainTab::Library => {
                // 3 books on a shelf
                batch.rect(Rect::new(cx - 8.5 * d, iy + 2.0 * d, 4.0 * d, 13.0 * d), col, 0.8 * d);
                batch.rect(Rect::new(cx - 2.0 * d, iy + 0.5 * d, 4.0 * d, 14.5 * d), col, 0.8 * d);
                batch.rect(Rect::new(cx + 4.5 * d, iy + 3.0 * d, 4.0 * d, 12.0 * d), col, 0.8 * d);
            }
            MainTab::Updates => {
                // Alert / updates badge
                batch.outline(Rect::new(cx - 7.5 * d, iy + 1.0 * d, 15.0 * d, 14.0 * d), col, 3.0 * d, 1.8 * d);
                batch.rect(Rect::new(cx - 1.0 * d, iy + 4.0 * d, 2.0 * d, 5.5 * d), col, 0.5 * d);
                batch.rect(Rect::new(cx - 1.2 * d, iy + 11.0 * d, 2.4 * d, 2.2 * d), col, 1.0 * d);
            }
            MainTab::History => {
                // Clock icon
                batch.outline(Rect::new(cx - 7.5 * d, iy + 1.0 * d, 15.0 * d, 15.0 * d), col, 7.5 * d, 1.8 * d);
                batch.rect(Rect::new(cx - 0.9 * d, iy + 4.0 * d, 1.8 * d, 5.2 * d), col, 0.4 * d);
                batch.rect(Rect::new(cx - 0.5 * d, iy + 8.0 * d, 4.8 * d, 1.8 * d), col, 0.4 * d);
            }
            MainTab::Browse => {
                // Compass / 2x2 catalog grid
                batch.rect(Rect::new(cx - 7.5 * d, iy + 1.5 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
                batch.rect(Rect::new(cx + 1.3 * d, iy + 1.5 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
                batch.rect(Rect::new(cx - 7.5 * d, iy + 9.8 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
                batch.outline(Rect::new(cx + 1.3 * d, iy + 9.8 * d, 6.2 * d, 6.2 * d), col, 1.2 * d, 1.6 * d);
            }
            MainTab::More => {
                // Three horizontal dots (Mihon More)
                batch.rect(Rect::new(cx - 8.5 * d, iy + 7.0 * d, 3.6 * d, 3.6 * d), col, 1.8 * d);
                batch.rect(Rect::new(cx - 1.8 * d, iy + 7.0 * d, 3.6 * d, 3.6 * d), col, 1.8 * d);
                batch.rect(Rect::new(cx + 4.9 * d, iy + 7.0 * d, 3.6 * d, 3.6 * d), col, 1.8 * d);
            }
        }
        let lbl = t.label();
        let tw = r.measure(lbl, 11.0 * d, tab_w - 4.0 * d, Weight::Bold);
        r.text(
            gl,
            batch,
            lbl,
            x0 + (tab_w - tw) * 0.5,
            top + 47.0 * d,
            11.0 * d,
            tab_w - 4.0 * d,
            col,
            Weight::Bold,
        );
    }
}

/// Draws up to `max_lines` word-wrapped lines cleanly, ellipsizing only the final line.
#[allow(clippy::too_many_arguments)]
fn draw_wrapped_text(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    x: f32,
    y_first_baseline: f32,
    em_px: f32,
    line_h: f32,
    max_w: f32,
    max_lines: usize,
    color: Rgba,
    weight: Weight,
) -> usize {
    if text.is_empty() || max_lines == 0 || max_w <= 4.0 {
        return 0;
    }
    let mut lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut cur = String::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let candidate = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if r.measure(&candidate, em_px, max_w * 4.0, weight) <= max_w || cur.is_empty() {
            cur = candidate;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                cur = String::new();
                break;
            }
            cur = word.to_string();
        }
        if lines.len() + 1 == max_lines && words.peek().is_some() {
            // Let the last line accumulate remaining words and naturally clip with renderer's max_w
            while let Some(rem) = words.next() {
                cur.push(' ');
                cur.push_str(rem);
            }
            break;
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line, x, y_first_baseline + i as f32 * line_h, em_px, max_w, color, weight);
    }
    lines.len()
}

fn draw_main_content(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    covers: &CoverStore,
    tab: MainTab,
) {
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.bottom_bar_top() - hb).max(1.0);

    match tab {
        MainTab::Library => {
            if st.library.is_empty() && st.library_query.is_empty() {
                st.max_scroll = 0.0;
                let msg = "Your Library is empty";
                let sub = "Add Mihon extensions or a local CBZ folder to start reading";
                let mw = r.measure(msg, 18.0 * d, st.width, Weight::Bold);
                let sw = r.measure(sub, 13.0 * d, st.width - 40.0 * d, Weight::Regular);
                let cy = hb + view_h * 0.42;
                r.text(gl, batch, msg, (st.width - mw) * 0.5, cy, 18.0 * d, st.width, Rgba::hex(WHITE), Weight::Bold);
                r.text(gl, batch, sub, (st.width - sw) * 0.5, cy + 28.0 * d, 13.0 * d, st.width - 40.0 * d, Rgba::hex(SUB), Weight::Regular);

                let btn_y = cy + 64.0 * d;
                let btn_w = (st.width - 48.0 * d) * 0.5;
                batch.rect(Rect::new(16.0 * d, btn_y, btn_w, 44.0 * d), Rgba::hex(HOLO).with_alpha(0.18), 4.0 * d);
                batch.rect(Rect::new(16.0 * d, btn_y + 42.0 * d, btn_w, 2.0 * d), Rgba::hex(HOLO), 0.0);
                let b1 = "BROWSE SOURCES";
                let b1w = r.measure(b1, 12.0 * d, btn_w, Weight::Bold);
                r.text(gl, batch, b1, 16.0 * d + (btn_w - b1w) * 0.5, btn_y + 27.0 * d, 12.0 * d, btn_w, Rgba::hex(HOLO), Weight::Bold);

                let x2 = 32.0 * d + btn_w;
                batch.rect(Rect::new(x2, btn_y, btn_w, 44.0 * d), Rgba::hex(CARD), 4.0 * d);
                batch.rect(Rect::new(x2, btn_y + 42.0 * d, btn_w, 2.0 * d), Rgba::hex(DIV), 0.0);
                let b2 = "EXTENSION REPOS";
                let b2w = r.measure(b2, 12.0 * d, btn_w, Weight::Bold);
                r.text(gl, batch, b2, x2 + (btn_w - b2w) * 0.5, btn_y + 27.0 * d, 12.0 * d, btn_w, Rgba::hex(WHITE), Weight::Bold);
                return;
            }
            let mut grid_top = hb;
            let mut grid_h = view_h;
            if !st.library_query.is_empty() {
                let bar_h = 36.0 * d;
                batch.rect(Rect::new(0.0, hb, st.width, bar_h), Rgba::hex(CARD), 0.0);
                let flbl = format!("Filter: \"{}\"", st.library_query);
                r.text(gl, batch, &flbl, 16.0 * d, hb + 23.0 * d, 13.0 * d, st.width - 90.0 * d, Rgba::hex(HOLO), Weight::Bold);
                r.text(gl, batch, "CLEAR", st.width - 62.0 * d, hb + 23.0 * d, 12.0 * d, 52.0 * d, Rgba::hex(ORANGE), Weight::Bold);
                grid_top += bar_h;
                grid_h = (view_h - bar_h).max(1.0);
            }
            let items = st.library.clone();
            draw_manga_grid(gl, r, batch, st, covers, &items, grid_top, grid_h, false);
        }
        MainTab::Updates => {
            let row_h = 68.0 * d;
            st.max_scroll = (st.updates.len() as f32 * row_h - view_h).max(0.0);
            if st.updates.is_empty() {
                let msg = "No recent updates";
                let sub = "Tap SYNC above to check library manga for new chapters";
                let mw = r.measure(msg, 17.0 * d, st.width, Weight::Bold);
                let sw = r.measure(sub, 13.0 * d, st.width - 36.0 * d, Weight::Regular);
                r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.42, 17.0 * d, st.width, Rgba::hex(WHITE), Weight::Bold);
                r.text(gl, batch, sub, (st.width - sw) * 0.5, hb + view_h * 0.42 + 26.0 * d, 13.0 * d, st.width - 36.0 * d, Rgba::hex(SUB), Weight::Regular);
                return;
            }
            let updates = st.updates.clone();
            for (i, u) in updates.iter().enumerate() {
                let y = hb + i as f32 * row_h - st.scroll_y;
                if y + row_h < hb || y > st.bottom_bar_top() {
                    continue;
                }
                batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
                // Cover thumbnail on left (Mihon style)
                let thumb = Rect::new(14.0 * d, y + 8.0 * d, 36.0 * d, 52.0 * d);
                batch.rect(thumb, Rgba::hex(0x222222), 3.0 * d);
                let key = format!("cov:{}:{}", u.source_id, u.manga_url);
                if let Some(uv) = r.icon_uv(&key) {
                    batch.image(thumb, uv, 3.0 * d, 1.0);
                } else if !covers.uploaded.contains_key(&key) {
                    st.request_cover_if_needed(u.source_id, &key, &u.thumbnail_url);
                }
                let tc = if u.read { Rgba::hex(SUB) } else { Rgba::hex(WHITE) };
                r.text(gl, batch, &u.manga_title, 62.0 * d, y + 28.0 * d, 15.0 * d, st.width - 96.0 * d, tc, Weight::Bold);
                r.text(gl, batch, &u.chapter_name, 62.0 * d, y + 50.0 * d, 12.0 * d, st.width - 96.0 * d, Rgba::hex(SUB), Weight::Regular);
                if !u.read {
                    batch.rect(Rect::new(st.width - 24.0 * d, y + 29.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(HOLO), 4.0 * d);
                }
            }
        }
        MainTab::History => {
            let row_h = 72.0 * d;
            st.max_scroll = (st.history.len() as f32 * row_h - view_h).max(0.0);
            if st.history.is_empty() {
                let msg = "No reading history yet";
                let sub = "Chapters you open will appear here for quick resume";
                let mw = r.measure(msg, 17.0 * d, st.width, Weight::Bold);
                let sw = r.measure(sub, 13.0 * d, st.width - 36.0 * d, Weight::Regular);
                r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.42, 17.0 * d, st.width, Rgba::hex(WHITE), Weight::Bold);
                r.text(gl, batch, sub, (st.width - sw) * 0.5, hb + view_h * 0.42 + 26.0 * d, 13.0 * d, st.width - 36.0 * d, Rgba::hex(SUB), Weight::Regular);
                return;
            }
            let hist = st.history.clone();
            for (i, h) in hist.iter().enumerate() {
                let y = hb + i as f32 * row_h - st.scroll_y;
                if y + row_h < hb || y > st.bottom_bar_top() {
                    continue;
                }
                batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
                let thumb = Rect::new(14.0 * d, y + 9.0 * d, 37.0 * d, 54.0 * d);
                batch.rect(thumb, Rgba::hex(0x222222), 3.0 * d);
                let key = format!("cov:{}:{}", h.source_id, h.manga_url);
                if let Some(uv) = r.icon_uv(&key) {
                    batch.image(thumb, uv, 3.0 * d, 1.0);
                } else if !covers.uploaded.contains_key(&key) {
                    st.request_cover_if_needed(h.source_id, &key, &h.thumbnail_url);
                }
                r.text(gl, batch, &h.manga_title, 63.0 * d, y + 29.0 * d, 15.0 * d, st.width - 142.0 * d, Rgba::hex(WHITE), Weight::Bold);
                let sub = format!("{}  ·  Page {}", h.chapter_name, h.last_page_read + 1);
                r.text(gl, batch, &sub, 63.0 * d, y + 51.0 * d, 12.0 * d, st.width - 142.0 * d, Rgba::hex(HOLO), Weight::Regular);
                batch.rect(Rect::new(st.width - 74.0 * d, y + 21.0 * d, 60.0 * d, 28.0 * d), Rgba::hex(HOLO).with_alpha(0.18), 3.0 * d);
                r.text(gl, batch, "READ", st.width - 60.0 * d, y + 40.0 * d, 11.0 * d, 48.0 * d, Rgba::hex(HOLO), Weight::Bold);
            }
        }
        MainTab::Browse => {
            // Mihon 2-subtab bar: SOURCES | EXTENSIONS
            let sub_h = 42.0 * d;
            let content_top = hb + sub_h;
            let sub_view_h = (st.bottom_bar_top() - content_top).max(1.0);

            match st.browse_subtab {
                BrowseSubTab::Sources => {
                    let visible = st.filtered_sources();
                    if visible.is_empty() {
                        st.max_scroll = 0.0;
                        let card_h = 74.0 * d;
                        let y1 = content_top + 16.0 * d;
                        batch.rect(Rect::new(14.0 * d, y1, st.width - 28.0 * d, card_h), Rgba::hex(CARD), 4.0 * d);
                        batch.rect(Rect::new(14.0 * d, y1, 4.0 * d, card_h), Rgba::hex(HOLO), 0.0);
                        r.text(gl, batch, "Install Mihon Extensions", 30.0 * d, y1 + 31.0 * d, 16.0 * d, st.width - 72.0 * d, Rgba::hex(WHITE), Weight::Bold);
                        r.text(gl, batch, "Switch to EXTENSIONS tab to add a repo & install sources", 30.0 * d, y1 + 54.0 * d, 12.0 * d, st.width - 72.0 * d, Rgba::hex(HOLO), Weight::Regular);
                        r.text(gl, batch, ">", st.width - 34.0 * d, y1 + 43.0 * d, 18.0 * d, 20.0 * d, Rgba::hex(HOLO), Weight::Bold);

                        let y2 = y1 + card_h + 12.0 * d;
                        batch.rect(Rect::new(14.0 * d, y2, st.width - 28.0 * d, card_h), Rgba::hex(CARD), 4.0 * d);
                        batch.rect(Rect::new(14.0 * d, y2, 4.0 * d, card_h), Rgba::hex(GREEN), 0.0);
                        r.text(gl, batch, "Local CBZ / Folder Source", 30.0 * d, y2 + 31.0 * d, 16.0 * d, st.width - 72.0 * d, Rgba::hex(WHITE), Weight::Bold);
                        r.text(gl, batch, "Tap to select a local manga folder on this device", 30.0 * d, y2 + 54.0 * d, 12.0 * d, st.width - 72.0 * d, Rgba::hex(SUB), Weight::Regular);
                        r.text(gl, batch, ">", st.width - 34.0 * d, y2 + 43.0 * d, 18.0 * d, 20.0 * d, Rgba::hex(DIM), Weight::Bold);
                    } else {
                        let sec_h = 30.0 * d;
                        let row_h = 64.0 * d;
                        st.max_scroll = (sec_h + visible.len() as f32 * row_h - sub_view_h).max(0.0);

                        let sec_y = content_top - st.scroll_y;
                        let sec_lbl = format!("{} SOURCES ({})", st.source_lang_filter, visible.len());
                        r.text(gl, batch, &sec_lbl, 16.0 * d, sec_y + 21.0 * d, 11.0 * d, st.width - 32.0 * d, Rgba::hex(HOLO), Weight::Bold);

                        for (i, src) in visible.iter().enumerate() {
                            let y = content_top + sec_h + i as f32 * row_h - st.scroll_y;
                            if y + row_h < content_top || y > st.bottom_bar_top() {
                                continue;
                            }
                            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
                            let lang = src.lang.to_ascii_uppercase();
                            let pill_col = if src.is_local { GREEN } else { HOLO };
                            batch.rect(Rect::new(14.0 * d, y + 18.0 * d, 44.0 * d, 26.0 * d), Rgba::hex(pill_col).with_alpha(0.18), 3.0 * d);
                            let lw = r.measure(&lang, 11.0 * d, 40.0 * d, Weight::Bold);
                            r.text(gl, batch, &lang, 14.0 * d + (44.0 * d - lw) * 0.5, y + 35.0 * d, 11.0 * d, 40.0 * d, Rgba::hex(pill_col), Weight::Bold);

                            let right_reserve = if src.supports_latest { 96.0 * d } else { 40.0 * d };
                            r.text(gl, batch, &src.name, 70.0 * d, y + 29.0 * d, 15.0 * d, st.width - 70.0 * d - right_reserve, Rgba::hex(WHITE), Weight::Bold);
                            let meta = if !src.base_url.is_empty() {
                                src.base_url.trim_start_matches("https://").trim_start_matches("http://").to_string()
                            } else {
                                src.pkg_name.clone()
                            };
                            r.text(gl, batch, &meta, 70.0 * d, y + 49.0 * d, 11.0 * d, st.width - 70.0 * d - right_reserve, Rgba::hex(SUB), Weight::Regular);

                            // Mihon's signature "Latest" quick-jump button on each source row
                            if src.supports_latest {
                                batch.rect(Rect::new(st.width - 78.0 * d, y + 17.0 * d, 64.0 * d, 28.0 * d), Rgba::hex(HOLO).with_alpha(0.14), 3.0 * d);
                                r.text(gl, batch, "Latest", st.width - 66.0 * d, y + 36.0 * d, 12.0 * d, 52.0 * d, Rgba::hex(HOLO), Weight::Bold);
                            } else {
                                r.text(gl, batch, ">", st.width - 26.0 * d, y + 39.0 * d, 16.0 * d, 20.0 * d, Rgba::hex(DIM), Weight::Bold);
                            }
                        }
                    }
                }
                BrowseSubTab::Extensions => {
                    draw_extensions_body(gl, r, batch, st, content_top, sub_view_h);
                }
            }

            // Draw Mihon sub-tab bar on top of scrolling content so it stays pinned cleanly
            batch.rect(Rect::new(0.0, hb, st.width, sub_h), Rgba::hex(BAR), 0.0);
            batch.rect(Rect::new(0.0, hb + sub_h - d, st.width, d), Rgba::hex(DIV), 0.0);
            let half = st.width * 0.5;
            for (si, (subtab, lbl)) in [
                (BrowseSubTab::Sources, "SOURCES"),
                (BrowseSubTab::Extensions, "EXTENSIONS"),
            ]
            .iter()
            .enumerate()
            {
                let x0 = si as f32 * half;
                let act = st.browse_subtab == *subtab;
                if act {
                    batch.rect(Rect::new(x0 + 14.0 * d, hb + sub_h - 3.0 * d, half - 28.0 * d, 3.0 * d), Rgba::hex(HOLO), 0.0);
                }
                let col = if act { Rgba::hex(HOLO) } else { Rgba::hex(SUB) };
                let lw = r.measure(lbl, 12.0 * d, half, Weight::Bold);
                r.text(gl, batch, lbl, x0 + (half - lw) * 0.5, hb + 27.0 * d, 12.0 * d, half, col, Weight::Bold);
            }
        }
        MainTab::More => {
            let banner_h = 84.0 * d;
            let row_h = 62.0 * d;
            let rows = [
                ("Default reader mode", st.settings.default_reader_mode.label().to_string()),
                ("Library grid columns", format!("{} columns (auto-expands on Fold)", st.settings.library_columns)),
                ("Show 18+ / NSFW sources", if st.settings.show_nsfw_sources { "Shown".into() } else { "Hidden".into() }),
                ("Extension repositories", format!("{} repo(s) configured — tap to manage", st.repos.len())),
                ("Reload Mihon extensions", format!("{} sources loaded from extensions", st.sources.len())),
                (
                    "Local manga folder",
                    if st.settings.local_dir.is_empty() {
                        "Tap to choose local CBZ / chapter folder".into()
                    } else {
                        st.settings.local_dir.clone()
                    },
                ),
                ("Clear reading history", format!("{} history entries", st.history.len())),
            ];
            let total_h = banner_h + rows.len() as f32 * row_h + 24.0 * d;
            st.max_scroll = (total_h - view_h).max(0.0);

            let by = hb - st.scroll_y;
            batch.rect(Rect::new(0.0, by, st.width, banner_h - d), Rgba::hex(0x111111), 0.0);
            batch.rect(Rect::new(0.0, by, 4.0 * d, banner_h - d), Rgba::hex(HOLO), 0.0);
            r.text(gl, batch, "HOLO MANGA", 18.0 * d, by + 34.0 * d, 18.0 * d, st.width - 36.0 * d, Rgba::hex(HOLO), Weight::Bold);
            let stats = format!(
                "Rust GPU Reader + Mihon Extensions  ·  {} in library  ·  {} sources",
                st.library.len(),
                st.sources.len()
            );
            r.text(gl, batch, &stats, 18.0 * d, by + 58.0 * d, 12.0 * d, st.width - 36.0 * d, Rgba::hex(SUB), Weight::Regular);
            batch.rect(Rect::new(0.0, by + banner_h - d, st.width, d), Rgba::hex(DIV), 0.0);

            for (i, (title, sub)) in rows.iter().enumerate() {
                let y = hb + banner_h + i as f32 * row_h - st.scroll_y;
                if y + row_h < hb || y > st.bottom_bar_top() {
                    continue;
                }
                batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
                r.text(gl, batch, title, 16.0 * d, y + 26.0 * d, 15.0 * d, st.width - 44.0 * d, Rgba::hex(WHITE), Weight::Bold);
                r.text(gl, batch, sub, 16.0 * d, y + 47.0 * d, 12.0 * d, st.width - 44.0 * d, Rgba::hex(HOLO), Weight::Regular);
                r.text(gl, batch, ">", st.width - 24.0 * d, y + 36.0 * d, 14.0 * d, 16.0 * d, Rgba::hex(DIM), Weight::Bold);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_manga_grid(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    covers: &CoverStore,
    items: &[MangaItem],
    grid_top: f32,
    view_h: f32,
    show_in_lib_badge: bool,
) {
    let d = st.density;
    let cols = st.grid_cols();
    let pad = 10.0 * d;
    let gap = 10.0 * d;
    let card_w = ((st.width - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
    let card_h = card_w * 1.48;
    let rows = items.len().div_ceil(cols);
    let extra_bot = if st.browse_has_next && st.screen == Screen::SourceBrowse { 70.0 * d } else { 16.0 * d };
    let total_h = pad * 2.0 + rows as f32 * (card_h + gap) + extra_bot;
    st.max_scroll = (total_h - view_h).max(0.0);

    for (i, item) in items.iter().enumerate() {
        let rect = st.grid_card_rect(i, grid_top);
        if rect.y + rect.h < grid_top || rect.y > st.height {
            continue;
        }
        batch.rect(rect, Rgba::hex(CARD), 4.0 * d);

        let key = item.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(rect, uv, 4.0 * d, 1.0);
        } else if !covers.uploaded.contains_key(&key) {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }

        // Dim cover slightly if already in Library when browsing a source (Mihon style)
        if show_in_lib_badge && item.in_library {
            batch.rect(rect, Rgba::hex(0x000000).with_alpha(0.45), 4.0 * d);
        }

        // Bottom 2-line title scrim (Mihon compact cover grid)
        let scrim_h = 48.0 * d;
        batch.rect(
            Rect::new(rect.x, rect.y + rect.h - scrim_h, rect.w, scrim_h),
            Rgba::hex(0x000000).with_alpha(0.78),
            0.0,
        );
        draw_wrapped_text(
            gl,
            r,
            batch,
            &item.title,
            rect.x + 6.0 * d,
            rect.y + rect.h - 28.0 * d,
            11.5 * d,
            15.0 * d,
            rect.w - 12.0 * d,
            2,
            Rgba::hex(WHITE),
            Weight::Bold,
        );

        // Badges (top-left Holo Blue pill, Mihon style)
        if item.unread_count > 0 && !show_in_lib_badge {
            let badge = item.unread_count.to_string();
            let bw = (r.measure(&badge, 11.0 * d, 40.0 * d, Weight::Bold) + 12.0 * d).max(22.0 * d);
            batch.rect(Rect::new(rect.x + 6.0 * d, rect.y + 6.0 * d, bw, 20.0 * d), Rgba::hex(HOLO), 3.0 * d);
            r.text(gl, batch, &badge, rect.x + 12.0 * d, rect.y + 20.0 * d, 11.0 * d, bw, Rgba::hex(0x000000), Weight::Bold);
        } else if show_in_lib_badge && item.in_library {
            batch.rect(Rect::new(rect.x + 6.0 * d, rect.y + 6.0 * d, 72.0 * d, 20.0 * d), Rgba::hex(HOLO), 3.0 * d);
            r.text(gl, batch, "IN LIBRARY", rect.x + 11.0 * d, rect.y + 20.0 * d, 9.5 * d, 64.0 * d, Rgba::hex(0x000000), Weight::Bold);
        }
    }

    if st.screen == Screen::SourceBrowse && st.browse_has_next && !st.browse_loading {
        let btn_y = grid_top + pad + rows as f32 * (card_h + gap) - st.scroll_y;
        batch.rect(Rect::new(24.0 * d, btn_y, st.width - 48.0 * d, 44.0 * d), Rgba::hex(HOLO).with_alpha(0.22), 4.0 * d);
        batch.outline(Rect::new(24.0 * d, btn_y, st.width - 48.0 * d, 44.0 * d), Rgba::hex(HOLO), 4.0 * d, 1.5 * d);
        let lbl = "LOAD MORE";
        let lw = r.measure(lbl, 14.0 * d, st.width, Weight::Bold);
        r.text(gl, batch, lbl, (st.width - lw) * 0.5, btn_y + 28.0 * d, 14.0 * d, st.width, Rgba::hex(HOLO), Weight::Bold);
    }
}

fn draw_source_browse(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    covers: &CoverStore,
) {
    let d = st.density;
    let hb = st.header_bottom();
    let bar_h = 42.0 * d;

    // Popular / Latest / Search sub-bar
    batch.rect(Rect::new(0.0, hb, st.width, bar_h), Rgba::hex(BAR), 0.0);
    let third = st.width / 3.0;
    let tabs = [
        (BrowseFeed::Popular, "POPULAR"),
        (BrowseFeed::Latest, "LATEST"),
        (BrowseFeed::Search, if st.browse_query.is_empty() { "SEARCH" } else { &st.browse_query }),
    ];
    for (i, (feed, label)) in tabs.iter().enumerate() {
        let x0 = i as f32 * third;
        let act = st.browse_feed == *feed;
        if act {
            batch.rect(Rect::new(x0 + 8.0 * d, hb + bar_h - 3.0 * d, third - 16.0 * d, 3.0 * d), Rgba::hex(HOLO), 0.0);
        }
        let col = if act { Rgba::hex(HOLO) } else { Rgba::hex(SUB) };
        let lw = r.measure(label, 12.0 * d, third - 12.0 * d, Weight::Bold);
        r.text(gl, batch, label, x0 + (third - lw).max(6.0 * d) * 0.5, hb + 27.0 * d, 12.0 * d, third - 12.0 * d, col, Weight::Bold);
    }

    let grid_top = hb + bar_h;
    let view_h = (st.height - st.bot_ins - grid_top).max(1.0);

    if let Some(err) = st.browse_error.clone() {
        r.text(gl, batch, &err, 16.0 * d, grid_top + 40.0 * d, 14.0 * d, st.width - 32.0 * d, Rgba::hex(RED), Weight::Regular);
    }
    if st.browse_loading && st.browse_items.is_empty() {
        let msg = "Loading manga...";
        let mw = r.measure(msg, 15.0 * d, st.width, Weight::Regular);
        r.text(gl, batch, msg, (st.width - mw) * 0.5, grid_top + view_h * 0.4, 15.0 * d, st.width, Rgba::hex(HOLO), Weight::Regular);
        return;
    }
    let items = st.browse_items.clone();
    draw_manga_grid(gl, r, batch, st, covers, &items, grid_top, view_h, true);
}

fn draw_manga_detail(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    covers: &CoverStore,
) {
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let Some(m) = st.detail_manga.clone() else { return };

    let ch_top = 350.0 * d;
    let ch_h = 58.0 * d;
    let total_h = ch_top + st.detail_chapters.len() as f32 * ch_h + 96.0 * d;
    st.max_scroll = (total_h - view_h).max(0.0);

    let y0 = hb - st.scroll_y;
    // Mihon-style subtle backdrop panel for cover & metadata
    batch.rect(Rect::new(0.0, y0, st.width, 174.0 * d), Rgba::hex(0x111111), 0.0);

    // 2:3 Cover on left
    let cov = Rect::new(16.0 * d, y0 + 14.0 * d, 100.0 * d, 148.0 * d);
    batch.rect(cov, Rgba::hex(CARD), 4.0 * d);
    let key = m.cover_key();
    if let Some(uv) = r.icon_uv(&key) {
        batch.image(cov, uv, 4.0 * d, 1.0);
    } else if !covers.uploaded.contains_key(&key) {
        st.request_cover_if_needed(m.source_id, &key, &m.thumbnail_url);
    }

    let tx = 130.0 * d;
    let tw = (st.width - tx - 16.0 * d).max(60.0);
    let title_lines = draw_wrapped_text(gl, r, batch, &m.title, tx, y0 + 36.0 * d, 17.0 * d, 21.0 * d, tw, 3, Rgba::hex(WHITE), Weight::Bold);
    let mut meta_y = y0 + 40.0 * d + title_lines as f32 * 21.0 * d;
    if !m.author.is_empty() {
        r.text(gl, batch, &m.author, tx, meta_y, 13.0 * d, tw, Rgba::hex(SUB), Weight::Regular);
        meta_y += 20.0 * d;
    }
    let src_name = st
        .sources
        .iter()
        .find(|s| s.id == m.source_id)
        .map(|s| s.name.as_str())
        .unwrap_or("Source");
    let status = format!("{}  ·  {}", m.status_label(), src_name);
    r.text(gl, batch, &status, tx, meta_y, 12.0 * d, tw, Rgba::hex(HOLO), Weight::Bold);

    // Mihon Action Row: Add/In Library + WebView
    let btn_y = y0 + 182.0 * d;
    let btn_w = (st.width - 42.0 * d) * 0.5;
    let btn_h = 44.0 * d;
    let lib_col = if m.in_library { HOLO } else { SUB };
    batch.rect(Rect::new(16.0 * d, btn_y, btn_w, btn_h), Rgba::hex(lib_col).with_alpha(if m.in_library { 0.22 } else { 0.10 }), 4.0 * d);
    batch.outline(Rect::new(16.0 * d, btn_y, btn_w, btn_h), Rgba::hex(lib_col), 4.0 * d, 1.2 * d);
    let lib_lbl = if m.in_library { "IN LIBRARY" } else { "+ ADD TO LIBRARY" };
    let llw = r.measure(lib_lbl, 12.0 * d, btn_w - 8.0 * d, Weight::Bold);
    r.text(gl, batch, lib_lbl, 16.0 * d + (btn_w - llw) * 0.5, btn_y + 27.0 * d, 12.0 * d, btn_w - 8.0 * d, Rgba::hex(lib_col), Weight::Bold);

    let web_x = 26.0 * d + btn_w;
    batch.rect(Rect::new(web_x, btn_y, btn_w, btn_h), Rgba::hex(CARD), 4.0 * d);
    batch.outline(Rect::new(web_x, btn_y, btn_w, btn_h), Rgba::hex(DIV), 4.0 * d, 1.2 * d);
    let wlbl = "WEBVIEW";
    let wlw = r.measure(wlbl, 12.0 * d, btn_w, Weight::Bold);
    r.text(gl, batch, wlbl, web_x + (btn_w - wlw) * 0.5, btn_y + 27.0 * d, 12.0 * d, btn_w, Rgba::hex(WHITE), Weight::Bold);

    // Synopsis (2-line wrapped) + Genre pills (Mihon style)
    if !m.description.is_empty() {
        draw_wrapped_text(gl, r, batch, &m.description, 16.0 * d, y0 + 250.0 * d, 12.0 * d, 16.0 * d, st.width - 32.0 * d, 2, Rgba::hex(SUB), Weight::Regular);
    }
    if !m.genre.is_empty() {
        let mut gx = 16.0 * d;
        let gy = y0 + 276.0 * d;
        for tag in m.genre.split(',').map(str::trim).filter(|s| !s.is_empty()).take(6) {
            let tw_tag = r.measure(tag, 10.5 * d, 120.0 * d, Weight::Bold) + 14.0 * d;
            if gx + tw_tag > st.width - 16.0 * d {
                break;
            }
            batch.rect(Rect::new(gx, gy, tw_tag, 22.0 * d), Rgba::hex(CARD), 3.0 * d);
            batch.outline(Rect::new(gx, gy, tw_tag, 22.0 * d), Rgba::hex(DIV), 3.0 * d, 1.0 * d);
            r.text(gl, batch, tag, gx + 7.0 * d, gy + 15.0 * d, 10.5 * d, tw_tag - 10.0 * d, Rgba::hex(SUB), Weight::Bold);
            gx += tw_tag + 6.0 * d;
        }
    }

    // Chapters header + Sort toggle
    let sec_y = y0 + 332.0 * d;
    let sec_title = if st.detail_loading {
        "Loading chapters...".to_string()
    } else {
        format!("{} chapters", st.detail_chapters.len())
    };
    r.text(gl, batch, &sec_title, 16.0 * d, sec_y, 14.0 * d, st.width - 130.0 * d, Rgba::hex(WHITE), Weight::Bold);
    let sort_lbl = if st.detail_chapters_asc { "OLDEST" } else { "NEWEST" };
    r.text(gl, batch, sort_lbl, st.width - 82.0 * d, sec_y, 12.0 * d, 70.0 * d, Rgba::hex(HOLO), Weight::Bold);
    batch.rect(Rect::new(0.0, y0 + 346.0 * d, st.width, d), Rgba::hex(DIV), 0.0);

    if let Some(err) = st.detail_error.as_ref() {
        r.text(gl, batch, err, 16.0 * d, y0 + ch_top + 24.0 * d, 13.0 * d, st.width - 32.0 * d, Rgba::hex(RED), Weight::Regular);
    }

    let n_ch = st.detail_chapters.len();
    for row in 0..n_ch {
        let actual_idx = if st.detail_chapters_asc { n_ch - 1 - row } else { row };
        let ch = &st.detail_chapters[actual_idx];
        let cy = y0 + ch_top + row as f32 * ch_h;
        if cy + ch_h < hb || cy > st.height {
            continue;
        }
        batch.rect(Rect::new(0.0, cy, st.width, ch_h - d), Rgba::hex(BG), 0.0);
        batch.rect(Rect::new(16.0 * d, cy + ch_h - d, st.width - 32.0 * d, d), Rgba::hex(0x1C1C1C), 0.0);
        if !ch.read {
            batch.rect(Rect::new(16.0 * d, cy + 19.0 * d, 6.0 * d, 6.0 * d), Rgba::hex(HOLO), 3.0 * d);
        }
        let tc = if ch.read { Rgba::hex(DIM) } else { Rgba::hex(WHITE) };
        let nx = if ch.read { 16.0 * d } else { 28.0 * d };
        r.text(gl, batch, &ch.name, nx, cy + 26.0 * d, 14.0 * d, st.width - nx - 16.0 * d, tc, Weight::Bold);
        let mut sub = String::new();
        if !ch.scanlator.is_empty() {
            sub.push_str(&ch.scanlator);
        }
        if ch.last_page_read > 0 && !ch.read {
            if !sub.is_empty() {
                sub.push_str("  ·  ");
            }
            sub.push_str(&format!("Page {}", ch.last_page_read + 1));
        }
        if !sub.is_empty() {
            r.text(gl, batch, &sub, nx, cy + 46.0 * d, 11.5 * d, st.width - nx - 16.0 * d, Rgba::hex(SUB), Weight::Regular);
        }
    }

    // Mihon Floating Holo Action Button (bottom-right: START / RESUME)
    if !st.detail_chapters.is_empty() {
        let fab_w = 124.0 * d;
        let fab_h = 48.0 * d;
        let fab_x = st.width - fab_w - 16.0 * d;
        let fab_y = st.height - st.bot_ins - fab_h - 16.0 * d;
        batch.rect(Rect::new(fab_x, fab_y, fab_w, fab_h), Rgba::hex(HOLO), 6.0 * d);
        let flbl = if st.detail_chapters.iter().any(|c| c.last_page_read > 0 || c.read) {
            "RESUME"
        } else {
            "START"
        };
        let flw = r.measure(flbl, 14.0 * d, fab_w, Weight::Bold);
        r.text(gl, batch, flbl, fab_x + (fab_w - flw) * 0.5, fab_y + 30.0 * d, 14.0 * d, fab_w, Rgba::hex(0x000000), Weight::Bold);
    }
}

fn draw_extensions_body(
    gl: &glow::Context,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    top: f32,
    view_h: f32,
) {
    let d = st.density;
    let y0 = top - st.scroll_y;
    r.text(gl, batch, "REPOSITORIES", 16.0 * d, y0 + 24.0 * d, 11.0 * d, st.width - 32.0 * d, Rgba::hex(HOLO), Weight::Bold);
    let mut y = y0 + 36.0 * d;
    if st.repos.is_empty() {
        batch.rect(Rect::new(16.0 * d, y, st.width - 32.0 * d, 42.0 * d), Rgba::hex(CARD), 4.0 * d);
        r.text(gl, batch, "Tap + REPO to add a Mihon index.pb / index.min.json repo", 26.0 * d, y + 26.0 * d, 12.0 * d, st.width - 52.0 * d, Rgba::hex(SUB), Weight::Regular);
        y += 48.0 * d;
    } else {
        for repo in &st.repos {
            batch.rect(Rect::new(16.0 * d, y, st.width - 32.0 * d, 42.0 * d), Rgba::hex(CARD), 4.0 * d);
            r.text(gl, batch, &repo.url, 26.0 * d, y + 26.0 * d, 12.0 * d, st.width - 86.0 * d, Rgba::hex(WHITE), Weight::Regular);
            r.text(gl, batch, "X", st.width - 42.0 * d, y + 26.0 * d, 13.0 * d, 24.0 * d, Rgba::hex(RED), Weight::Bold);
            y += 48.0 * d;
        }
    }

    // Language filter chip bar
    y += 8.0 * d;
    let chip_w = (st.width - 32.0 * d) / EXT_LANG_CHIPS.len() as f32;
    for (ci, chip) in EXT_LANG_CHIPS.iter().enumerate() {
        let cx = 16.0 * d + ci as f32 * chip_w;
        let active = st.ext_lang_filter == *chip;
        let bg = if active { Rgba::hex(HOLO).with_alpha(0.22) } else { Rgba::hex(CARD) };
        batch.rect(Rect::new(cx + 2.0 * d, y, chip_w - 4.0 * d, 30.0 * d), bg, 3.0 * d);
        if active {
            batch.rect(Rect::new(cx + 2.0 * d, y + 28.0 * d, chip_w - 4.0 * d, 2.0 * d), Rgba::hex(HOLO), 0.0);
        }
        let cw = r.measure(chip, 11.0 * d, chip_w - 6.0 * d, Weight::Bold);
        let col = if active { Rgba::hex(HOLO) } else { Rgba::hex(SUB) };
        r.text(gl, batch, chip, cx + (chip_w - cw) * 0.5, y + 20.0 * d, 11.0 * d, chip_w - 6.0 * d, col, Weight::Bold);
    }
    y += 34.0 * d;

    let filtered = st.filtered_repo_extensions();
    let hdr = if st.ext_query.is_empty() {
        format!("AVAILABLE ({} of {})", filtered.len(), st.repo_extensions.len())
    } else {
        format!("SEARCH \"{}\" ({})", st.ext_query, filtered.len())
    };
    r.text(gl, batch, &hdr, 16.0 * d, y + 21.0 * d, 11.0 * d, st.width - 104.0 * d, Rgba::hex(HOLO), Weight::Bold);
    if !st.ext_query.is_empty() {
        r.text(gl, batch, "CLEAR", st.width - 66.0 * d, y + 21.0 * d, 11.0 * d, 56.0 * d, Rgba::hex(ORANGE), Weight::Bold);
    }
    y += 32.0 * d;

    let row_h = 64.0 * d;
    let total_h = (y - y0) + filtered.len() as f32 * row_h + 40.0 * d;
    st.max_scroll = (total_h - view_h).max(0.0);

    for ext in &filtered {
        if y + row_h >= top && y <= top + view_h + row_h {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
            let lang = ext.lang.to_ascii_uppercase();
            let lcol = if ext.nsfw != 0 { ORANGE } else { HOLO };
            batch.rect(Rect::new(14.0 * d, y + 18.0 * d, 42.0 * d, 26.0 * d), Rgba::hex(lcol).with_alpha(0.16), 3.0 * d);
            r.text(gl, batch, &lang, 19.0 * d, y + 36.0 * d, 10.0 * d, 34.0 * d, Rgba::hex(lcol), Weight::Bold);

            r.text(gl, batch, &ext.name, 66.0 * d, y + 27.0 * d, 15.0 * d, st.width - 168.0 * d, Rgba::hex(WHITE), Weight::Bold);
            let sub = if ext.nsfw != 0 {
                format!("v{}  ·  18+", ext.version)
            } else {
                format!("v{}  ·  {}", ext.version, ext.pkg.trim_start_matches("eu.kanade.tachiyomi.extension."))
            };
            r.text(gl, batch, &sub, 66.0 * d, y + 48.0 * d, 11.0 * d, st.width - 168.0 * d, Rgba::hex(SUB), Weight::Regular);

            let (lbl, col) = if ext.installed_code >= ext.code && ext.installed_code > 0 {
                ("INSTALLED", GREEN)
            } else if ext.installed_code > 0 {
                ("UPDATE", ORANGE)
            } else {
                ("INSTALL", HOLO)
            };
            batch.rect(Rect::new(st.width - 94.0 * d, y + 17.0 * d, 80.0 * d, 30.0 * d), Rgba::hex(col).with_alpha(0.20), 4.0 * d);
            let lw = r.measure(lbl, 11.0 * d, 76.0 * d, Weight::Bold);
            r.text(gl, batch, lbl, st.width - 94.0 * d + (80.0 * d - lw) * 0.5, y + 36.0 * d, 11.0 * d, 76.0 * d, Rgba::hex(col), Weight::Bold);
        }
        y += row_h;
    }
}

fn draw_settings(gl: &glow::Context, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let d = st.density;
    let hb = st.header_bottom();
    let rows = [
        ("Default reader mode", st.settings.default_reader_mode.label().to_string()),
        ("Library grid columns", format!("{} columns (auto-expands on Fold)", st.settings.library_columns)),
        ("Show 18+ / NSFW sources", if st.settings.show_nsfw_sources { "Shown".into() } else { "Hidden".into() }),
        (
            "Local manga folder",
            if st.settings.local_dir.is_empty() {
                "Tap to choose folder (CBZ / ZIP / chapters)".into()
            } else {
                st.settings.local_dir.clone()
            },
        ),
        ("Reload Mihon extensions", format!("{} sources currently loaded", st.sources.len())),
        ("Clear reading history", "Remove all entries from History".into()),
    ];
    let row_h = 68.0 * d;
    st.max_scroll = (rows.len() as f32 * row_h - (st.height - st.bot_ins - hb)).max(0.0);

    for (i, (title, sub)) in rows.iter().enumerate() {
        let y = hb + i as f32 * row_h - st.scroll_y;
        batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(CARD), 0.0);
        r.text(gl, batch, title, 16.0 * d, y + 28.0 * d, 15.0 * d, st.width - 32.0 * d, Rgba::hex(WHITE), Weight::Bold);
        r.text(gl, batch, sub, 16.0 * d, y + 50.0 * d, 12.0 * d, st.width - 32.0 * d, Rgba::hex(HOLO), Weight::Regular);
    }
}

fn draw_reader_screen(
    gl: &glow::Context,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    screen: (i32, i32),
    screen_u: (u32, u32),
) {
    use glow::HasContext;
    unsafe {
        gl.viewport(0, 0, screen.0, screen.1);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
    }

    let d = st.density;
    let w = st.width;
    let h = st.height;

    let Some(reader) = st.reader.as_mut() else { return };
    if !reader.pages.is_empty() {
        match reader.mode {
            ReaderMode::Webtoon => {
                // Continuous vertical webtoon strip
                let mut cur_y = 0.0f32;
                let mut visible_center_page = reader.current_page;
                let mid_y = reader.strip_scroll + h * 0.5;
                for idx in 0..reader.pages.len() {
                    let key = reader.page_key(idx);
                    let (pw, ph) = page_pass
                        .size(&key)
                        .or_else(|| reader.page_sizes.get(&idx).copied())
                        .unwrap_or((1080, 1600));
                    let disp_w = w * reader.zoom;
                    let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
                    let top = cur_y - reader.strip_scroll;
                    if mid_y >= cur_y && mid_y < cur_y + disp_h {
                        visible_center_page = idx;
                    }
                    if top + disp_h >= -200.0 && top <= h + 200.0 {
                        let dst = Rect::new((w - disp_w) * 0.5 + reader.pan_x, top, disp_w, disp_h);
                        let drawn = page_pass.draw(gl, screen_u, &key, dst, 1.0);
                        if !drawn {
                            batch.rect(dst, Rgba::hex(0x141414), 0.0);
                            let lbl = format!("Loading page {}...", idx + 1);
                            let lw = r.measure(&lbl, 14.0 * d, w, Weight::Regular);
                            r.text(gl, batch, &lbl, (w - lw) * 0.5, top + disp_h * 0.5, 14.0 * d, w, Rgba::hex(SUB), Weight::Regular);
                        }
                    }
                    cur_y += disp_h;
                }
                reader.strip_max_scroll = (cur_y - h).max(0.0);
                if visible_center_page != reader.current_page {
                    reader.current_page = visible_center_page;
                    st.queue_reader_preloads();
                }
            }
            ReaderMode::DualPage if w > h => {
                // Two-page spread (right-to-left: current_page on right, next on left)
                let half_w = w * 0.5;
                let idx_r = reader.current_page;
                let idx_l = idx_r + 1;
                for (slot_x, idx) in [(half_w, idx_r), (0.0, idx_l)] {
                    if idx >= reader.pages.len() {
                        continue;
                    }
                    let key = reader.page_key(idx);
                    if let Some((pw, ph)) = page_pass.size(&key) {
                        let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * reader.zoom;
                        let dw = pw as f32 * scale;
                        let dh = ph as f32 * scale;
                        let dx = slot_x + (half_w - dw) * 0.5 + reader.pan_x;
                        let dy = (h - dh) * 0.5 + reader.pan_y;
                        page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0);
                    }
                }
            }
            _ => {
                // Single-page Paged RTL / LTR
                let idx = reader.current_page;
                let key = reader.page_key(idx);
                if let Some((pw, ph)) = page_pass.size(&key) {
                    let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * reader.zoom;
                    let dw = pw as f32 * scale;
                    let dh = ph as f32 * scale;
                    let dx = (w - dw) * 0.5 + reader.pan_x;
                    let dy = (h - dh) * 0.5 + reader.pan_y;
                    page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0);
                } else {
                    let lbl = format!("Loading page {} / {}...", idx + 1, reader.pages.len());
                    let lw = r.measure(&lbl, 15.0 * d, w, Weight::Regular);
                    r.text(gl, batch, &lbl, (w - lw) * 0.5, h * 0.5, 15.0 * d, w, Rgba::hex(HOLO), Weight::Regular);
                }
            }
        }
    } else if reader.loading_pages {
        let lbl = "Loading chapter pages...";
        let lw = r.measure(lbl, 15.0 * d, w, Weight::Regular);
        r.text(gl, batch, lbl, (w - lw) * 0.5, h * 0.5, 15.0 * d, w, Rgba::hex(HOLO), Weight::Regular);
    } else if let Some(err) = reader.error.as_ref() {
        r.text(gl, batch, err, 20.0 * d, h * 0.48, 14.0 * d, w - 40.0 * d, Rgba::hex(RED), Weight::Regular);
    }

    // Reader HUD overlay (top & bottom Dark Holo bars)
    if let Some(reader) = st.reader.as_ref() {
        if reader.hud_visible {
            let top_h = st.top_ins + 54.0 * d;
            batch.rect(Rect::new(0.0, 0.0, w, top_h), Rgba::hex(BAR).with_alpha(0.90), 0.0);
            batch.rect(Rect::new(0.0, top_h - 2.0 * d, w, 2.0 * d), Rgba::hex(HOLO), 0.0);
            let ty = st.top_ins + 34.0 * d;
            r.text(gl, batch, "<", 16.0 * d, ty, 20.0 * d, 32.0 * d, Rgba::hex(HOLO), Weight::Bold);
            let ch_title = reader.chapter().map(|c| c.name.as_str()).unwrap_or(&reader.manga.title);
            r.text(gl, batch, ch_title, 48.0 * d, ty, 15.0 * d, w - 180.0 * d, Rgba::hex(WHITE), Weight::Bold);
            let mlbl = reader.mode.label();
            let mw = r.measure(mlbl, 12.0 * d, 120.0 * d, Weight::Bold);
            batch.rect(Rect::new(w - mw - 24.0 * d, st.top_ins + 14.0 * d, mw + 14.0 * d, 28.0 * d), Rgba::hex(HOLO).with_alpha(0.22), 4.0 * d);
            r.text(gl, batch, mlbl, w - mw - 17.0 * d, ty - 1.0 * d, 12.0 * d, mw + 4.0 * d, Rgba::hex(HOLO), Weight::Bold);

            // Bottom scrubber bar
            let bot_h = 74.0 * d + st.bot_ins;
            let bot_top = h - bot_h;
            batch.rect(Rect::new(0.0, bot_top, w, bot_h), Rgba::hex(BAR).with_alpha(0.90), 0.0);
            r.text(gl, batch, "PREV", 12.0 * d, bot_top + 32.0 * d, 12.0 * d, 44.0 * d, Rgba::hex(SUB), Weight::Bold);
            r.text(gl, batch, "NEXT", w - 48.0 * d, bot_top + 32.0 * d, 12.0 * d, 44.0 * d, Rgba::hex(HOLO), Weight::Bold);

            let bar_x = 60.0 * d;
            let bar_w = (w - 120.0 * d).max(40.0);
            let bar_y = bot_top + 24.0 * d;
            batch.rect(Rect::new(bar_x, bar_y, bar_w, 6.0 * d), Rgba::hex(0x303030), 3.0 * d);
            let total = reader.pages.len().max(1);
            let frac = if total > 1 {
                reader.current_page as f32 / (total - 1) as f32
            } else {
                1.0
            };
            batch.rect(Rect::new(bar_x, bar_y, (bar_w * frac).max(8.0 * d), 6.0 * d), Rgba::hex(HOLO), 3.0 * d);

            let pg_lbl = format!("{} / {}", reader.current_page + 1, reader.pages.len());
            let pw = r.measure(&pg_lbl, 12.0 * d, w, Weight::Bold);
            r.text(gl, batch, &pg_lbl, (w - pw) * 0.5, bot_top + 56.0 * d, 12.0 * d, w, Rgba::hex(WHITE), Weight::Bold);
        }
    }

    draw_toast(gl, r, batch, st);
    // Draw HUD/overlay on top of PagePass without clearing the rendered manga page!
    r.draw_layer(gl, batch, screen, false);
}

fn draw_toast(gl: &glow::Context, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(msg) = st.active_toast() else { return };
    let d = st.density;
    let tw = r.measure(msg, 13.0 * d, st.width - 64.0 * d, Weight::Bold);
    let bw = (tw + 28.0 * d).min(st.width - 32.0 * d);
    let bh = 36.0 * d;
    let bx = (st.width - bw) * 0.5;
    let by = st.height - st.bot_ins - 96.0 * d;
    batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(0x202020).with_alpha(0.95), 4.0 * d);
    batch.outline(Rect::new(bx, by, bw, bh), Rgba::hex(HOLO), 4.0 * d, 1.0 * d);
    r.text(gl, batch, msg, bx + 14.0 * d, by + 23.0 * d, 13.0 * d, bw - 28.0 * d, Rgba::hex(WHITE), Weight::Bold);
}
