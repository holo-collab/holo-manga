//! Headless GPU rendering guard tests across representative computer and tablet shapes in
//! Modern dark, Modern light, and Classic dark. Verifies drawn glyphs stay inside the
//! viewport horizontally, respect safe-area insets on tablets/fold, and settle cleanly at rest.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, SourceInfo, ThemeMode, UpdateEntry};
use manga_core::ui::{AppState, MainTab, Screen, SetupPage};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{settle_frames, Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[derive(Clone, Copy)]
struct Shape {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    desktop: bool,
}

const SHAPES: [Shape; 8] = [
    Shape { name: "desk-1080-2x", w: 960.0, h: 540.0, d: 2.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-narrow", w: 700.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-tall-narrow", w: 520.0, h: 1100.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "ipad-port", w: 768.0, h: 1024.0, d: 2.0, top: 24.0, bot: 20.0, desktop: false },
    Shape { name: "ipad-land", w: 1024.0, h: 768.0, d: 2.0, top: 24.0, bot: 20.0, desktop: false },
    Shape { name: "fold-sq", w: 720.0, h: 720.0, d: 2.0, top: 24.0, bot: 16.0, desktop: false },
    Shape { name: "desktop", w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "wide", w: 1920.0, h: 1080.0, d: 2.0, top: 0.0, bot: 0.0, desktop: true },
];

const NOW: i64 = 1_796_328_000_000;

fn state_for(s: Shape, look: Look, dark: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..10 {
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: format!("/m/{i}"),
                title: format!("Lantern Harbor {i}"),
                author: "Mira Okonkwo".into(),
                description: "A ferry pilot inherits a lighthouse and a ledger of debts owed to the sea.".into(),
                genre: "Drama, Mystery".into(),
                in_library: true,
                unread_count: 3,
                ..Default::default()
            })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=6).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, date_upload: NOW - c * 86_400_000, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        let first = db.list_chapters(m.id).unwrap().into_iter().next().unwrap();
        db.update_chapter_progress(first.id, m.id, 2, 20, false, NOW - (i as i64 + 1) * 3_600_000, true).unwrap();
    }
    for cat in ["Reading", "Plan to read", "Finished"] {
        let _ = db.add_category(cat);
    }
    let mut st = AppState::new(s.d);
    st.desktop = s.desktop;
    st.height = s.h * s.d;
    st.top_ins = s.top * s.d;
    st.bot_ins = s.bot * s.d;
    st.clock_ms = NOW as u64;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.show_category_tabs = true;
    st.sources = (0..6).map(|i| SourceInfo { id: 5 + i, name: format!("Source {i}"), lang: "en".into(), base_url: format!("https://s{i}.example"), ..Default::default() }).collect();
    st.updates = (0..6)
        .map(|i| UpdateEntry {
            manga_id: i as i64 + 1,
            source_id: 5,
            manga_url: format!("/m/{i}"),
            manga_title: format!("Lantern Harbor {i}"),
            chapter_id: 100 + i as i64,
            chapter_name: format!("Chapter {}", 10 + i),
            date_fetch_ms: NOW - (i as i64) * 3_600_000 * 6,
            ..Default::default()
        })
        .collect();
    st.updates_checked_ms = NOW - 60_000;
    st.history = db.list_history(60, 0).unwrap();
    st.width = s.w * s.d;
    st.set_window_width(s.w * s.d);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn render_settled(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<Instance>, bool) {
    let mut batch = Batch::new();
    settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    let still_wants = r.wants_redraw();
    (batch.instances().to_vec(), still_wants)
}

fn check_glyphs_in_bounds(shapes: &[Instance], s: Shape, check_bottom: bool, tag: &str, errs: &mut Vec<String>) {
    let win_w = s.w * s.d;
    let win_h = s.h * s.d;
    for ins in shapes.iter().filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.0 && i.rect[2] > 0.5 && i.rect[3] > 0.5) {
        if ins.rect[0] < -1.0 || ins.rect[0] + ins.rect[2] > win_w + 1.0 {
            errs.push(format!("{tag}: glyph {:?} clipped horizontally outside [0..{win_w}]", ins.rect));
            break;
        }
        if !s.desktop && s.top > 0.0 && ins.rect[1] < s.top * s.d - 2.0 {
            errs.push(format!("{tag}: glyph {:?} under top safe inset {}", ins.rect, s.top * s.d));
            break;
        }
        if check_bottom && ins.rect[1] + ins.rect[3] > win_h + 2.0 {
            errs.push(format!("{tag}: glyph {:?} overflows window bottom {win_h}", ins.rect));
            break;
        }
    }
}

#[test]
fn desk_shapes_render_in_bounds_and_settle_at_rest() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let mut errs = Vec::new();

    let variants = [(Look::Modern, true, "dark"), (Look::Modern, false, "light"), (Look::Classic, true, "classic")];
    for s in SHAPES {
        for (look, dark, vname) in variants {
            // 1. Main tabs
            let (db, mut st) = state_for(s, look, dark);
            for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse, MainTab::More] {
                st.switch_main_tab(tab, &db);
                st.fit_frame();
                let (inst, wants) = render_settled(&gl, &mut r, &mut pages, &mut st);
                let tag = format!("{} {vname} {tab:?}", s.name);
                check_glyphs_in_bounds(&inst, s, false, &tag, &mut errs);
                if st.needs_scroll_frame() || wants {
                    errs.push(format!("{tag}: did not settle at rest (scroll={}, wants={wants})", st.needs_scroll_frame()));
                }
            }

            // 2. Title & Settings & Addons & Translations
            {
                let (db, mut st) = state_for(s, look, dark);
                let m = db.list_library(None, "", 0).unwrap().into_iter().next().unwrap();
                st.open_manga_detail(m, &db);
                st.detail_loading = false;
                st.fit_frame();
                let (inst, wants) = render_settled(&gl, &mut r, &mut pages, &mut st);
                let tag = format!("{} {vname} Title", s.name);
                check_glyphs_in_bounds(&inst, s, false, &tag, &mut errs);
                if st.needs_scroll_frame() || wants {
                    errs.push(format!("{tag}: did not settle at rest"));
                }
            }

            // 3. Setup Welcome & Done
            for page in [SetupPage::Welcome, SetupPage::Done] {
                let (_db, mut st) = state_for(s, look, dark);
                st.settings.setup_done = false;
                st.screen = Screen::Setup(page);
                st.fit_frame();
                let (inst, wants) = render_settled(&gl, &mut r, &mut pages, &mut st);
                let tag = format!("{} {vname} Setup::{page:?}", s.name);
                check_glyphs_in_bounds(&inst, s, true, &tag, &mut errs);
                if st.needs_scroll_frame() || wants {
                    errs.push(format!("{tag}: did not settle at rest"));
                }
            }

            // 4. Reader with ReaderSettings open
            {
                let (db, mut st) = state_for(s, look, dark);
                let m = db.list_library(None, "", 0).unwrap().into_iter().next().unwrap();
                let chs = db.list_chapters(m.id).unwrap();
                st.open_reader(m, chs, 0);
                if let Some(rd) = st.reader.as_mut() {
                    rd.hud_visible = true;
                }
                st.open_reader_settings();
                st.fit_frame();
                let (inst, wants) = render_settled(&gl, &mut r, &mut pages, &mut st);
                let tag = format!("{} {vname} ReaderSettings", s.name);
                check_glyphs_in_bounds(&inst, s, true, &tag, &mut errs);
                if st.needs_scroll_frame() || wants {
                    errs.push(format!("{tag}: did not settle at rest"));
                }
            }
        }
    }
    assert!(errs.is_empty(), "Rendered screen guard failures ({}):\n{}", errs.len(), errs.join("\n"));
}
