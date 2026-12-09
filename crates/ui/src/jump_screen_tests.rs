//! The chapter list of the reader and the episode list of the player, drawn by the real screen
//! code in both looks, both themes and with Frosted glass on and off, on a phone, the opened
//! phone and a computer window. `JUMP_SHOTS=/path/prefix` saves each as `prefix-<name>.rgba`.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, PageInfo, ReaderMode, SourceInfo};
use manga_core::ui::{AppState, Screen};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

/// (name, width, height, density, desktop)
const SIZES: [(&str, f32, f32, f32, bool); 3] = [("phone", 780.0, 1688.0, 2.0, false), ("unfolded", 1080.0, 1296.0, 1.5625, false), ("desktop", 1280.0, 733.0, 1.0, true)];

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("JUMP_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn chapters(anime: bool, count: i64) -> Vec<ChapterItem> {
    (1..=count)
        .rev()
        .map(|n| {
            let mut c = ChapterItem {
                url: format!("/c{n}"),
                name: if anime { format!("Episode {n}") } else { format!("Chapter {n}") },
                chapter_number: n as f32,
                scanlator: if n % 3 == 0 { "Team A".into() } else { String::new() },
                date_upload: 1_700_000_000_000 + n * 86_400_000 * 3,
                read: n < 30,
                ..Default::default()
            };
            if n == 33 {
                c.last_page_read = 11;
                c.read = false;
            }
            if n == 35 {
                c.downloaded_path = "/dl/35".into();
            }
            if anime && n == 33 {
                c.position_ms = 612_000;
                c.duration_ms = 1_440_000;
                c.last_page_read = 0;
            }
            c
        })
        .collect()
}

fn setup(look: Look, glass: bool, size: (&str, f32, f32, f32, bool)) -> (MangaDb, AppState) {
    let (_, w, h, d, desktop) = size;
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(d);
    st.width = w;
    st.height = h;
    st.top_ins = 24.0 * d;
    st.bot_ins = if desktop { 0.0 } else { 16.0 * d };
    st.desktop = desktop;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.frosted_glass = glass;
    st.clock_ms = 1_720_000_000_000;
    (db, st)
}

pub(crate) fn reader_with_list(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool), gl: &Gl, pages: &mut PagePass) -> AppState {
    reader_with_n(look, light, glass, size, gl, pages, 60)
}

fn reader_with_n(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool), gl: &Gl, pages: &mut PagePass, count: i64) -> AppState {
    let (db, mut st) = setup(look, glass, size);
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/f".into(), title: "My Girlfriend Was Already Fully Trained".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(false, count), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Chapter 33").unwrap();
    let url = all[idx].url.clone();
    st.open_reader(m, all, idx);
    let list = (0..22).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(5, &url, list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 2;
    r.hud_visible = true;
    // A page of paper so the glass has something to be over.
    let (pw, ph) = (400u32, 600u32);
    let paper = if light { [0xF4, 0xF1, 0xEA, 0xFF] } else { [0x15, 0x17, 0x1C, 0xFF] };
    let px: Vec<u8> = (0..pw * ph).flat_map(|_| paper).collect();
    for i in 0..22 {
        r.page_sizes.insert(i, (pw, ph));
    }
    // The pages on show are in (two side by side on the unfolded phone), so no loading
    // indicator is spinning behind the list: it would ask for frames.
    let keys: Vec<String> = (2..4).map(|i| r.page_key(i)).collect();
    for key in keys {
        pages.upload_rgba(gl, key, pw, ph, &px);
    }
    st
}

pub(crate) fn player_with_list(look: Look, glass: bool, size: (&str, f32, f32, f32, bool)) -> AppState {
    let (db, mut st) = setup(look, glass, size);
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "My Girlfriend Was Already Fully Trained".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(true, 60), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Episode 33").unwrap();
    st.open_reader(m, all, idx);
    let p = st.player.as_mut().unwrap();
    p.loading = false;
    p.buffering = false;
    p.playing = true;
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    p.position_ms = 724_000;
    p.duration_ms = 1_450_000;
    st
}

pub(crate) fn rest(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, player: bool) -> (Vec<u8>, Vec<manga_draw::batch::Instance>) {
    let size = (st.width as u32, st.height as u32);
    let mut batch = Batch::new();
    let mut px = Vec::new();
    manga_platform::render::settle_frames(30, |_| {
        st.advance_motion_ms(100.0);
        if player {
            let mut scene = Batch::new();
            let (w, h) = (st.width, st.height);
            scene.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x1B2330), 0.0);
            scene.rect(Rect::new(0.0, h - 300.0, w, 300.0), Rgba::hex(0x243041), 0.0);
            scene.circle(w * 0.6, h * 0.35, h * 0.15, Rgba::hex(0x3A4A60));
            r.begin_frame();
            r.draw_layer(gl, &mut scene, (size.0 as i32, size.1 as i32), true);
        }
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
 r.wants_redraw()
});
    (px, batch.instances().to_vec())
}

pub(crate) fn differ(a: &[u8], b: &[u8], w: u32, area: manga_draw::Rect) -> f32 {
    let (x0, y0, x1, y1) = (area.x.max(0.0) as u32, area.y.max(0.0) as u32, (area.x + area.w) as u32, (area.y + area.h) as u32);
    let (mut n, mut total) = (0usize, 0usize);
    for y in y0..y1 {
        for x in x0..x1.min(w) {
            let i = ((y * w + x) * 4) as usize;
            if i + 3 < a.len().min(b.len()) {
                total += 1;
                if a[i..i + 3] != b[i..i + 3] {
                    n += 1;
                }
            }
        }
    }
    n as f32 / total.max(1) as f32
}

#[test]
fn the_chapter_list_of_the_reader_in_each_look_size_and_theme() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in [
            ("dark", Look::Modern, false, true),
            ("light", Look::Modern, true, true),
            ("plain", Look::Modern, true, false),
            ("classic", Look::Classic, false, true),
        ] {
            let mut closed = reader_with_list(look, light, glass, size, &gl, &mut pages);
            let (before, _) = rest(&gl, &mut r, &mut pages, &mut closed, false);
            let mut st = reader_with_list(look, light, glass, size, &gl, &mut pages);
            st.open_jump_list();
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
            let name = format!("reader-{}-{tag}", size.0);
            save(&name, &px);
            let l = st.jump_layout().expect("open");
            assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}: the panel is drawn over the page");
            // At rest nothing moves and nothing is asked for: no frames wanted, the same picture again.
            assert!(!st.needs_scroll_frame() && !r.wants_redraw(), "{name}: at rest (scroll frame {}, redraw {})", st.needs_scroll_frame(), r.wants_redraw());
            let (again, _) = rest(&gl, &mut r, &mut pages, &mut st, false);
            assert!(px == again, "{name}: a second frame at rest is the same picture");
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
                assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
            }
        }
    }
}

#[test]
fn the_episode_list_of_the_player_in_each_look_and_size() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let sizes = [("phone", 780.0, 1688.0, 2.0, false), ("landscape", 1688.0, 780.0, 2.0, false), ("desktop", 1280.0, 733.0, 1.0, true)];
    for size in sizes {
        for (tag, look, glass) in [("modern", Look::Modern, true), ("plain", Look::Modern, false), ("classic", Look::Classic, true)] {
            let mut closed = player_with_list(look, glass, size);
            let (before, _) = rest(&gl, &mut r, &mut pages, &mut closed, true);
            let mut st = player_with_list(look, glass, size);
            assert_eq!(st.screen, Screen::Player);
            st.open_jump_list();
            let (px, shapes) = rest(&gl, &mut r, &mut pages, &mut st, true);
            let name = format!("player-{}-{tag}", size.0);
            save(&name, &px);
            let l = st.jump_layout().expect("open");
            assert!(differ(&before, &px, st.width as u32, l.panel) > 0.15, "{name}: the panel is drawn over the video");
            assert!(!st.needs_scroll_frame() && !r.wants_redraw(), "{name}: at rest");
            if look == Look::Classic {
                let bad = crate::classic_layout_screen_tests::bad_shapes(&shapes, st.density);
                assert!(bad.is_empty(), "{name}: {} parts Classic must not draw: {:?}", bad.len(), &bad[..bad.len().min(6)]);
                assert!(!shapes.iter().any(manga_platform::render::needs_backdrop), "{name}: Classic asks for a backdrop pass");
            }
        }
    }
}

#[test]
fn a_long_list_draws_no_more_than_a_short_one() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let mut counts = Vec::new();
    for n in [60, 3000] {
        let mut st = reader_with_n(Look::Modern, false, true, SIZES[0], &gl, &mut pages, n);
        st.open_jump_list();
        let (_, shapes) = rest(&gl, &mut r, &mut pages, &mut st, false);
        counts.push(shapes.len());
    }
    assert!(counts[1] <= counts[0] + 40, "3000 chapters draw {} shapes, 60 draw {}: only the rows in view are drawn", counts[1], counts[0]);
}
