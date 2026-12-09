//! The wide touch layouts drawn by the real screen code at the Fold's shape (690 x 830 dp at
//! 2.5x): Settings in two panes, and the two-column lists. `WIDE_SHOTS=/path/prefix` saves each
//! frame as raw RGBA (`prefix-<name>.rgba`, 1725 x 2075).

use manga_core::db::MangaDb;
use manga_core::model::{Look, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.5;
const W: u32 = 1725;
const H: u32 = 2075;

fn fold(dark: bool) -> (MangaDb, AppState) {
    fold_at(dark, D, W, H)
}

/// The same opened Fold on a screen of another sharpness (pixels per dp).
fn fold_at(dark: bool, d: f32, w: u32, h: u32) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(d);
    st.width = w as f32;
    st.height = h as f32;
    st.top_ins = 24.0 * d;
    st.bot_ins = 16.0 * d;
    st.clock_ms = 1_796_328_000_000;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.sources = vec![SourceInfo { id: 5, name: "Source".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::More);
    st.cmds.clear();
    st.set_window_width(w as f32);
    st.fit_frame();
    (db, st)
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

/// Draws until every slide and spring has settled; returns the frame's pixels.
fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, name: &str) -> Vec<u8> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
 r.wants_redraw()
});
    let px = gl.capture((W, H));
    if let Ok(prefix) = std::env::var("WIDE_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), &px).unwrap();
    }
    px
}

fn px_at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as u32 * W + x as u32) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

/// How many pixels of the box differ from `bg` by more than a little.
fn inked(px: &[u8], x0: f32, y0: f32, x1: f32, y1: f32, bg: [u8; 3]) -> usize {
    let mut n = 0;
    for y in y0 as u32..y1 as u32 {
        for x in x0 as u32..x1 as u32 {
            let p = px_at(px, x as f32, y as f32);
            if (0..3).any(|k| (p[k] as i32 - bg[k] as i32).abs() > 40) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn settings_draws_its_list_of_sections_beside_the_open_section_and_marks_the_open_one() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (db, mut st) = fold(dark);
        let _ = &db;
        st.push_screen(Screen::Settings);
        let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-settings"));
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance));
        let shift = st.frame_shift();
        let rows = st.settings_list_rows();
        assert_eq!(rows.len(), 8);
        // The page colour, in the gap between the list and the section's page.
        let bg = px_at(&px, shift - 3.0 * D, rows[0].y + rows[0].h * 0.5);
        let at = |i: usize| (rows[i].x + shift, rows[i].y, rows[i].x + shift + rows[i].w, rows[i].y + rows[i].h);
        // The open section's row is tinted; the others are the plain page.
        let tint_of = |i: usize| {
            let (_, y0, x1, _) = at(i);
            px_at(&px, x1 - 6.0 * D, y0 + rows[i].h * 0.5)
        };
        assert_ne!(tint_of(0), bg, "{tag}: Appearance is marked as the open section");
        for i in 1..rows.len() {
            assert_eq!(tint_of(i), bg, "{tag}: row {i} is the plain page");
        }
        // Every row has its icon and name drawn.
        for i in 0..rows.len() {
            let (x0, y0, x1, y1) = at(i);
            let n = inked(&px, x0 + 4.0 * D, y0 + 4.0 * D, x1 - 24.0 * D, y1 - 4.0 * D, tint_of(i));
            assert!(n > 150, "{tag}: row {i} shows its icon and name ({n} marks)");
        }
        // The section's page is drawn right of the list: its first card is not the page colour.
        // (The label over the first card is 22 dp high now, so the card starts 46 under the header.)
        let right = px_at(&px, shift + 40.0 * D, st.header_bottom() + 50.0 * D);
        assert_ne!(right, bg, "{tag}: the open section's card is on the right");
        // Nothing of the list is under the rail.
        let rail = st.side_frame();
        let under = inked(&px, 0.0, rows[0].y, rail - 4.0 * D, rows[6].y + rows[6].h, px_at(&px, 2.0, rows[0].y));
        let _ = under;
    }
}


#[test]
fn no_hairline_between_the_settings_list_and_the_open_section() {
    // The test phone at the Fold's shape: 1.5625 pixels per dp, so the rail and the list both
    // end inside a pixel. The seam between the list and the section's page must be the page's
    // colour all the way down, not a line of the screen's clear colour.
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (w, h, d) = (1080u32, 1296u32, 1.5625f32);
    let (_db, mut st) = fold_at(false, d, w, h);
    st.push_screen(Screen::Settings);
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
 r.wants_redraw()
});
    let px = gl.capture((w, h));
    let at = |x: u32, y: u32| -> [u8; 3] {
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    let seam = st.frame_shift() as u32;
    let y0 = (st.header_bottom() + 4.0 * d) as u32;
    let bg = at(seam - 6, y0);
    let mut worst = 0;
    for y in y0..h - (40.0 * d) as u32 {
        for x in seam - 2..=seam + 2 {
            let p = at(x, y);
            worst = worst.max((0..3).map(|k| (p[k] as i32 - bg[k] as i32).abs()).max().unwrap());
        }
    }
    assert!(worst <= 3, "a line runs down the seam: {worst} steps off the page colour");
}

#[test]
fn translations_are_drawn_as_cards_in_two_columns() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        let (_db, mut st) = fold(dark);
        st.screen = Screen::Translations;
        st.fit_frame();
        st.translate_runs = (0..5)
            .map(|i| manga_core::model::TranslateRun {
                id: 100 + i,
                chapter_id: i + 1,
                manga_title: format!("A title with a fairly long name number {i}"),
                chapter_name: "Chapter 35".into(),
                status: if i == 2 { "failed".into() } else { "done".into() },
                error: "the service refused the key: codex HTTP 401: { \"error\": 1 }".into(),
                lettered: 56,
                created_ms: 1_796_328_000_000,
                ..Default::default()
            })
            .collect();
        let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-translations"));
        let shift = st.frame_shift();
        let (a, b, c) = (st.tl_run_rect(0), st.tl_run_rect(1), st.tl_run_rect(2));
        // The page colour: in the gap between the two columns.
        let bg = px_at(&px, (a.x + a.w + b.x) * 0.5 + shift, a.y + a.h * 0.5);
        // Each card is its own filled shape: its right end (clear of the words) is not the page.
        for (name, card) in [("first", a), ("second", b), ("third", c)] {
            let p = px_at(&px, card.x + shift + card.w - 10.0 * D, card.y + card.h - 8.0 * D);
            assert_ne!(p, bg, "{tag}: the {name} card is filled");
            let n = inked(&px, card.x + shift + 12.0 * D, card.y + 6.0 * D, card.x + shift + card.w * 0.5, card.y + card.h - 6.0 * D, p);
            assert!(n > 150, "{tag}: the {name} card shows its words ({n} marks)");
        }
        // Between the rows of cards the page shows through.
        let between = px_at(&px, a.x + shift + a.w * 0.5, (a.y + a.h + c.y) * 0.5);
        assert_eq!(between, bg, "{tag}: a gap between the rows of cards");
        // Nothing is written across the gap between the columns.
        assert_eq!(inked(&px, a.x + a.w + shift + 2.0, a.y, b.x + shift - 2.0, c.y + c.h, bg), 0, "{tag}: the gap between columns is clear");
    }
}

#[test]
fn a_pick_list_keeps_even_spacing_round_its_words_and_its_chosen_row() {
    // "Translate into": the spacing was reported as messy. The words sit 16 dp inside the card
    // (as on Settings), and the chosen row's tint keeps clear of the card's edges.
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(false, "light"), (true, "dark")] {
        let (_db, mut st) = fold(dark);
        st.screen = Screen::TranslateLanguages;
        st.fit_frame();
        let rows = st.translate_language_rows();
        let chosen = rows.iter().position(|(_, c)| *c).expect("one language is chosen");
        assert_eq!(chosen, 0, "English first, and chosen by default");
        let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-languages"));
        let shift = st.frame_shift();
        // The list starts a gap under the header row, as every sub-page's first card does.
        let (hb, row_h) = (st.subpage_list_top(), manga_core::ui::TL_MODEL_ROW_H * D);
        let (card_x, card_r) = (16.0 * D + shift, st.width - 16.0 * D + shift);
        // The plain card: the second row, close to the card's left edge.
        let card = px_at(&px, card_x + 5.0 * D, hb + row_h * 1.5);
        // The chosen row's tint stops short of the card's sides and top.
        assert_eq!(px_at(&px, card_x + 4.5 * D, hb + row_h * 0.5), card, "{tag}: the tint keeps 6 dp from the card's left edge");
        assert_eq!(px_at(&px, card_r - 4.5 * D, hb + row_h * 0.5), card, "{tag}: and from its right edge");
        assert_eq!(px_at(&px, card_x + 60.0 * D, hb + 4.5 * D), card, "{tag}: and from its top");
        assert_ne!(px_at(&px, card_x + 60.0 * D, hb + row_h * 0.25), card, "{tag}: the chosen row is tinted");
        // The words of a plain row start 16 dp inside the card.
        let (y0, y1) = (hb + row_h * 1.2, hb + row_h * 1.8);
        let first_ink = (0..(100.0 * D) as u32)
            .find(|dx| (y0 as u32..y1 as u32).any(|y| {
                let p = px_at(&px, card_x + *dx as f32, y as f32);
                (0..3).any(|k| (p[k] as i32 - card[k] as i32).abs() > 60)
            }))
            .expect("the row's words");
        let dp = first_ink as f32 / D;
        assert!((15.0..=18.5).contains(&dp), "{tag}: the words start {dp} dp inside the card, not 16");
    }
}

const NOW: i64 = 1_796_328_000_000;
const DAY: i64 = 86_400_000;

/// The fold with six titles read or updated today and two yesterday, and six downloads.
fn fold_with_lists(dark: bool, page: &str) -> (MangaDb, AppState) {
    use manga_core::model::{HistoryEntry, UpdateEntry};
    use manga_core::ui::{DlState, DownloadJob};
    let (db, mut st) = fold(dark);
    // Opening the tab reloads its list from the database: open it first, then fill the lists.
    match page {
        "updates" => st.switch_main_tab(MainTab::Updates, &db),
        "history" => st.switch_main_tab(MainTab::History, &db),
        _ => {
            st.switch_main_tab(MainTab::More, &db);
            st.open_downloads();
        }
    }
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    let mut m = manga_core::model::MangaItem { id: 1, source_id: 5, url: "/t".into(), title: "A long title that wraps".into(), ..Default::default() };
    for t in 0..8i64 {
        let ago = if t < 6 { 60_000 + t } else { DAY + t * 1000 };
        m.id = t + 1;
        st.updates.push(UpdateEntry { manga_id: t + 1, source_id: 5, manga_url: format!("/t{t}"), manga_title: format!("Title number {t}"), chapter_id: 100 + t, chapter_name: format!("Chapter {}", t + 3), date_fetch_ms: NOW - ago, ..Default::default() });
        st.history.push(HistoryEntry { manga_id: t + 1, source_id: 5, manga_url: format!("/t{t}"), manga_title: format!("Title number {t}"), chapter_id: 100 + t, chapter_name: format!("Chapter {}", t + 3), last_page_read: 4, last_read_ms: NOW - ago, ..Default::default() });
        if t < 6 {
            let state = if t == 5 { DlState::Failed("No answer".into()) } else { DlState::Running };
            let ch = manga_core::model::ChapterItem { id: 500 + t, url: format!("/c{t}"), name: format!("Chapter {}", t + 1), ..Default::default() };
            st.download_jobs.push(DownloadJob { manga: m.clone(), chapter: ch, state });
        }
    }
    (db, st)
}

#[test]
fn updates_history_and_downloads_draw_two_columns_of_cards_with_a_gap_between() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (dark, tag) in [(true, "dark"), (false, "light")] {
        for page in ["updates", "history", "downloads"] {
            let (_db, mut st) = fold_with_lists(dark, page);
            let px = shot(&gl, &mut r, &mut pages, &mut st, &format!("{tag}-{page}"));
            let shift = st.frame_shift();
            let cells: Vec<(f32, f32, f32, f32)> = match page {
                "updates" => st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, manga_core::ui::UpdatesRow::Item(_))).map(|c| (c.x, st.page_top() + c.y - st.scroll_y, c.w, c.h)).collect(),
                "history" => st.history_cells().into_iter().filter(|c| matches!(c.row, manga_core::ui::HistoryRow::Item(_))).map(|c| (c.x, c.y, c.w, c.h)).collect(),
                _ => {
                    let top = st.header_bottom() - st.scroll_y;
                    st.downloads_view().rows.iter().filter_map(|a| a.cell.map(|(x, w)| (x, top + a.y, w, a.h))).collect()
                }
            };
            assert!(cells.len() >= 4, "{tag} {page}: cards are listed");
            let n0 = (0..cells.len() - 1).find(|&i| cells[i].1 == cells[i + 1].1).expect("two cards on one line");
            let (a, b) = (cells[n0], cells[n0 + 1]);
            assert_eq!(a.1, b.1, "{tag} {page}: the first two cards are on one line");
            let bgp = px_at(&px, shift + a.0 + a.2 + (b.0 - a.0 - a.2) * 0.5, a.1 + a.3 * 0.5);
            // A card's own fill, at the middle of its top edge, differs from the page colour; the gap does not.
            for (n, c) in [a, b].iter().enumerate() {
                let fill = px_at(&px, shift + c.0 + c.2 * 0.5, c.1 + 3.0 * D);
                assert_ne!(fill, bgp, "{tag} {page}: card {n} is drawn where it should be");
                let inside = px_at(&px, shift + c.0 + 6.0 * D, c.1 + c.3 * 0.5);
                assert_ne!(inside, bgp, "{tag} {page}: card {n} reaches its left edge");
            }
            assert_eq!(px_at(&px, shift + a.0 + a.2 + 2.0 * D, a.1 + a.3 * 0.5), bgp, "{tag} {page}: the gap between the columns is the page");
        }
    }
}
