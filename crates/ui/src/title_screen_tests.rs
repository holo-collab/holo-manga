//! The title page drawn by the real screen code on a 390 dp wide page at 2x (780 by 1688, the
//! size of the mockup boards), in each state the boards show:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu title_screen`. With
//! `TITLE_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`) for a
//! side-by-side look against its board.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, DlChoice, MainTab, Screen, TitleMenu};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;
const DAY: i64 = 86_400_000;
const NOW: i64 = 20_000 * DAY + 13 * 3_600_000;

fn cover_pixels() -> Vec<u8> {
    let (w, h) = (256usize, 256usize);
    let (base, band, block) = (0x3F6A4Au32, 0x30523Au32, 0x94C4A0u32);
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
            let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    px
}

const DESC: &str = "The adventure is over, but life goes on for an elf mage just beginning to learn what living is all about. Years after the party's victory the old companions meet again.";

/// The board's title: Frieren, seven chapters in the board's download states.
pub(crate) fn title_state(dark: bool, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), base_url: "https://mangadex.org".into(), ..Default::default() }];
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/frieren".into(),
            title: "Frieren: Beyond Journey's End".into(),
            author: "Kanehito Yamada · Tsukasa Abe".into(),
            description: DESC.into(),
            genre: "Fantasy, Adventure, Drama".into(),
            status: 1,
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let ago = |days: i64| NOW - days * DAY;
    let spec: [(i64, i64); 7] = [(107, 0), (106, 3), (105, 10), (104, 17), (103, 24), (102, 40), (101, 41)];
    let chs: Vec<ChapterItem> = spec
        .iter()
        .map(|&(n, days)| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, date_upload: ago(days), ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let id = |n: &str| all.iter().find(|c| c.name == n).unwrap().id;
    db.set_chapters_read(&[id("Chapter 105"), id("Chapter 102"), id("Chapter 101"), id("Chapter 103"), id("Chapter 104")], true).unwrap();
    db.set_chapters_read(&[id("Chapter 103"), id("Chapter 104")], false).unwrap();
    db.set_chapter_downloaded(id("Chapter 105"), "/dl/105").unwrap();
    st.open_manga_detail(m.clone(), &db);
    st.detail_loading = false;
    st.cmds.clear();
    // The board's states: 106 downloading at 40%, 104 failed, 103 waiting.
    let ch = |st: &AppState, n: &str| st.detail_chapters.iter().find(|c| c.name == n).unwrap().clone();
    let (c106, c104, c103) = (ch(&st, "Chapter 106"), ch(&st, "Chapter 104"), ch(&st, "Chapter 103"));
    for c in [&c106, &c104, &c103] {
        st.queue_chapter_download(c);
    }
    st.on_chapter_download_progress(c106.id, 4, 10);
    st.on_chapter_download_done(c104.id, String::new(), Some("the site didn't answer".into()), &db);
    st.toast_msg.clear();
    st.toast_until = None;
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("TITLE_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

pub(crate) fn paint(gl: &Gl, r: &mut Renderer, st: &AppState) {
    if let Some(m) = st.detail_manga.as_ref() {
        r.icon(gl, &m.cover_key(), &cover_pixels(), 256, 256);
    }
}

#[test]
fn the_title_page_in_each_of_the_boards_states() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let sfx = if dark { "dark" } else { "light" };
        let (db, mut st) = title_state(dark, Look::Modern);
        paint(&gl, &mut r, &st);
        save(&format!("title-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        // The download choices over the page.
        let f = st.title_flow();
        st.open_title_menu(TitleMenu::Download);
        let _ = f;
        save(&format!("sheet-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.close_title_menu_for_tests();
        // Three picked.
        let rows = st.title_rows();
        for n in ["Chapter 107", "Chapter 106", "Chapter 105"] {
            let i = rows.iter().position(|c| c.name == n).unwrap();
            let rect = st.title_row_rect(i).unwrap();
            st.select_chapter_at(rect.x + 60.0, rect.y + 10.0);
        }
        st.scroll_y = 0.0;
        save(&format!("selection-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.clear_chapter_selection();
        // The menu.
        st.open_title_menu(TitleMenu::More);
        save(&format!("menu-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.close_title_menu_for_tests();
        // Scrolled a little: the name is in the header and the rows pass under it.
        st.scroll_y = 220.0;
        save(&format!("scrolled-{sfx}"), &shot(&gl, &mut r, &mut pages, &mut st));
        let _ = db;
    }
    // Loading and failing, dark.
    let (_db, mut ld) = title_state(true, Look::Modern);
    ld.detail_chapters.clear();
    ld.detail_loading = true;
    save("loading-dark", &shot(&gl, &mut r, &mut pages, &mut ld));
    let (_db, mut er) = title_state(true, Look::Modern);
    er.detail_chapters.clear();
    er.detail_loading = false;
    er.detail_error = Some("failed to connect to mangadex.org".into());
    save("error-dark", &shot(&gl, &mut r, &mut pages, &mut er));
    let (_db, mut erl) = title_state(false, Look::Modern);
    erl.detail_chapters.clear();
    erl.detail_error = Some("failed to connect to mangadex.org".into());
    save("error-light", &shot(&gl, &mut r, &mut pages, &mut erl));
    // A long name stays within three lines beside the cover.
    let (_db, mut long) = title_state(true, Look::Modern);
    long.detail_manga.as_mut().unwrap().title = "Tensei shitara Slime Datta Ken: The Great Adventures of the Slime Who Rose to Rule the Forest of Jura and Beyond Forever".into();
    paint(&gl, &mut r, &long);
    save("long-name-dark", &shot(&gl, &mut r, &mut pages, &mut long));
    // Classic: the page keeps its layout; the sheet, the states, the failed page are new.
    let (_db, mut c) = title_state(true, Look::Classic);
    paint(&gl, &mut r, &c);
    save("title-classic", &shot(&gl, &mut r, &mut pages, &mut c));
    c.open_title_menu(TitleMenu::Download);
    save("sheet-classic", &shot(&gl, &mut r, &mut pages, &mut c));
    c.pick_dl_choice(DlChoice::Pick, &_db);
    save("selection-classic", &shot(&gl, &mut r, &mut pages, &mut c));
    let (_db, mut ce) = title_state(true, Look::Classic);
    ce.detail_chapters.clear();
    ce.detail_error = Some("timeout".into());
    ce.detail_loading = false;
    save("error-classic", &shot(&gl, &mut r, &mut pages, &mut ce));
    let (_db, mut cl) = title_state(true, Look::Classic);
    cl.detail_chapters.clear();
    cl.detail_loading = true;
    save("loading-classic", &shot(&gl, &mut r, &mut pages, &mut cl));
    let _ = (MainTab::Library, Screen::MangaDetail);
}

#[test]
fn every_tray_label_fits_on_one_line_at_360_dp_with_five_actions() {
    use crate::palette::{palette, Role};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for look in [Look::Modern] {
        for dark in [true, false] {
            let (_db, mut st) = title_state(dark, look);
            st.width = 360.0 * D;
            st.height = 720.0 * D;
            let rows = st.title_rows();
            let i = rows.iter().position(|c| c.name == "Chapter 106").unwrap();
            let rect = st.title_row_rect(i).unwrap();
            st.select_chapter_at(rect.x + 60.0, rect.y + 10.0);
            let bar = st.selection_bar();
            assert_eq!(bar.len(), 5, "Mark read, Mark unread, Download, Delete, Earlier read");
            let pal = palette(&st);
            let em = pal.px(Role::NavLabel, D);
            for (item, act) in bar {
                let label = act.tray_label(false);
                let w = r.measure(label, em, 10_000.0, pal.weight(Role::NavLabel));
                assert!(w <= item.w - 4.0 * D, "{look:?} dark {dark}: \"{label}\" is {w} px in a {} px slot", item.w);
                assert!(item.w >= 44.0 * D && item.h >= 44.0 * D, "{act:?} keeps a 44 dp tap: {item:?}");
            }
        }
    }
}

#[test]
fn the_download_sheet_clears_a_three_button_bar() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let (_db, mut st) = title_state(dark, Look::Modern);
        paint(&gl, &mut r, &st);
        st.bot_ins = 48.0 * D;
        st.open_title_menu(TitleMenu::Download);
        let sheet = st.dl_sheet().unwrap();
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("dlsheet-bar-{}", if dark { "dark" } else { "light" }), &px);
        // The Cancel pill ends above the bar's top edge, with the margin between.
        assert!(sheet.cancel.y + sheet.cancel.h + 8.0 * D <= st.height - st.bot_ins + 0.01, "{:?}", sheet.cancel);
    }
}

#[test]
fn chapters_draw_before_first_backdrop_capture_so_navbar_blurs_chapters() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (db, mut st) = title_state(true, Look::Modern);
    st.bot_ins = 24.0 * D;
    let m_id = st.detail_manga.as_ref().unwrap().id;
    let chs: Vec<ChapterItem> = (1..=250)
        .rev()
        .map(|n| ChapterItem {
            manga_id: m_id,
            url: format!("/estate/{n}"),
            name: format!("Chapter {n}: The Greatest Estate Developer"),
            chapter_number: n as f32,
            date_upload: NOW - (n as i64) * DAY,
            ..Default::default()
        })
        .collect();
    db.refresh_chapters(m_id, &chs, NOW).unwrap();
    st.detail_chapters = db.list_chapters(m_id).unwrap();
    paint(&gl, &mut r, &st);

    let mut batch = Batch::new();
    let px = shot(&gl, &mut r, &mut pages, &mut st);
    batch.clear();
    draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
    let items = batch.instances();
    let first_backdrop = items
        .iter()
        .position(manga_platform::render::needs_backdrop)
        .expect("frosted controls/bar need backdrop");
    let f = st.title_flow();
    let card_index = items
        .iter()
        .position(|i| {
            (i.rect[0] - f.card.x).abs() < 1.0
                && (i.rect[1] - f.card.y).abs() < 1.0
                && (i.rect[2] - f.card.w).abs() < 1.0
        })
        .expect("chapter card drawn");
    assert!(
        card_index < first_backdrop,
        "chapter card ({card_index}) must draw before first backdrop capture ({first_backdrop})"
    );
    let bar = st.nav_bar_rect();
    let cx = (bar.x + bar.w * 0.5) as usize;
    let cy = (bar.y + bar.h * 0.5) as usize;
    let off = (cy * W as usize + cx) * 4;
    let rgb = [px[off], px[off + 1], px[off + 2]];
    assert!(
        rgb.iter().any(|&c| c > 12),
        "floating navbar over chapter card must blur card tone, not pure black: {rgb:?}"
    );
}
