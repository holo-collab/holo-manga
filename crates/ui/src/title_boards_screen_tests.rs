//! The top capsule of the reader and the player on a phone, the opened phone and a computer
//! window, for before/after boards: `TITLE_SHOTS=/path/prefix` saves each as raw RGBA
//! (`prefix-<name>.rgba`). Uses only what the app had before the list button, so the same file
//! draws the old bars.

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, PageInfo, ReaderMode, SourceInfo};
use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const SIZES: [(&str, f32, f32, f32, bool); 4] = [
    ("narrow", 720.0, 1560.0, 2.0, false),
    ("phone", 1080.0, 2400.0, 2.625, false),
    ("unfolded", 1080.0, 1296.0, 1.5625, false),
    ("desktop", 1280.0, 733.0, 1.0, true),
];

const PLAYER_SIZES: [(&str, f32, f32, f32, bool); 4] = [
    ("narrow", 720.0, 1560.0, 2.0, false),
    ("phone", 2400.0, 1080.0, 2.625, false),
    ("unfolded", 1080.0, 1296.0, 1.5625, false),
    ("desktop", 1280.0, 733.0, 1.0, true),
];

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
    (db, st)
}

fn chapters(anime: bool) -> Vec<ChapterItem> {
    (48..=52).map(|n| ChapterItem { url: format!("/c{n}"), name: if anime { format!("Episode {n}") } else { format!("Chapter {n}") }, chapter_number: n as f32, ..Default::default() }).collect()
}

fn reader(look: Look, light: bool, glass: bool, size: (&str, f32, f32, f32, bool), gl: &Gl, pages: &mut PagePass) -> AppState {
    let (db, mut st) = setup(look, glass, size);
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/f".into(), title: "My Girlfriend Was Already Fully Trained".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(false), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Chapter 51").unwrap();
    let url = all[idx].url.clone();
    st.open_reader(m, all, idx);
    let list = (0..9).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(5, &url, list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 1;
    r.hud_visible = true;
    let (pw, ph) = (400u32, 600u32);
    let paper = if light { [0xF4, 0xF1, 0xEA, 0xFF] } else { [0x9A, 0x8E, 0x7A, 0xFF] };
    let px: Vec<u8> = (0..pw * ph).flat_map(|_| paper).collect();
    for i in 0..9 {
        r.page_sizes.insert(i, (pw, ph));
    }
    let key = r.page_key(1);
    pages.upload_rgba(gl, key, pw, ph, &px);
    st
}

fn player(look: Look, glass: bool, size: (&str, f32, f32, f32, bool)) -> AppState {
    let (db, mut st) = setup(look, glass, size);
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "My Girlfriend Was Already Fully Trained".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(true), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Episode 51").unwrap();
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

fn rest(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, player: bool) -> Vec<u8> {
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
            r.begin_frame();
            r.draw_layer(gl, &mut scene, (size.0 as i32, size.1 as i32), true);
        }
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
 r.wants_redraw()
});
    px
}

#[test]
fn top_capsule_boards() {
    let Ok(prefix) = std::env::var("TITLE_SHOTS") else { return };
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for size in SIZES {
        for (tag, look, light, glass) in [("dark", Look::Modern, false, true), ("light", Look::Modern, true, true), ("classic", Look::Classic, false, true)] {
            let mut st = reader(look, light, glass, size, &gl, &mut pages);
            let px = rest(&gl, &mut r, &mut pages, &mut st, false);
            std::fs::write(format!("{prefix}-reader-{}-{tag}.rgba", size.0), px).unwrap();
        }
    }
    for size in PLAYER_SIZES {
        for (tag, look) in [("modern", Look::Modern), ("classic", Look::Classic)] {
            let mut st = player(look, true, size);
            let px = rest(&gl, &mut r, &mut pages, &mut st, true);
            std::fs::write(format!("{prefix}-player-{}-{tag}.rgba", size.0), px).unwrap();
        }
    }
}
