//! The reader and the video player drawn by the real screen code, for a side-by-side look
//! against the Reader and Player boards: `VK_DRIVER_FILES=... cargo test -p manga-ui --features
//! wgpu media_screen`. With `MEDIA_SHOTS=/path/prefix` each state is saved as raw RGBA
//! (`prefix-<name>.rgba`, 780x1688 for the reader, 1688x780 for the player).

use manga_core::db::MangaDb;
use manga_core::model::{ChapterItem, Look, MangaItem, ReaderMode, SourceInfo};
use manga_core::player::Server;
use manga_core::model::PageInfo;
use manga_core::ui::{AppState, Screen};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.0;

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("MEDIA_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// A made-up manga page: paper and four panels, like the board's.
fn page_pixels(light: bool) -> (u32, u32, Vec<u8>) {
    let (w, h) = (780u32, 1688u32);
    let (paper, ink, panels): (u32, u32, [u32; 4]) = if light {
        (0xF4F1EA, 0x1A1A1A, [0xD9D6CF, 0xCFCBC2, 0xE2DFD8, 0xD4D0C8])
    } else {
        (0x15171C, 0x050505, [0x232831, 0x1D2128, 0x2A303A, 0x20252D])
    };
    let boxes: [(u32, u32, u32, u32); 4] = [(22, 70, 346, 230), (22, 312, 168, 250), (200, 312, 168, 250), (22, 574, 346, 200)];
    let mut px = vec![0u8; (w * h * 4) as usize];
    let put = |px: &mut Vec<u8>, x: u32, y: u32, c: u32| {
        let i = ((y * w + x) * 4) as usize;
        px[i..i + 4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
    };
    for y in 0..h {
        for x in 0..w {
            put(&mut px, x, y, paper);
        }
    }
    // The board is 390 wide; the shot is 2x.
    for (i, (bx, by, bw, bh)) in boxes.into_iter().enumerate() {
        for y in by * 2..(by + bh) * 2 {
            for x in bx * 2..(bx + bw) * 2 {
                let edge = x < bx * 2 + 6 || x >= (bx + bw) * 2 - 6 || y < by * 2 + 6 || y >= (by + bh) * 2 - 6;
                put(&mut px, x, y, if edge { ink } else { panels[i] });
            }
        }
    }
    (w, h, px)
}

pub(crate) fn reader_state(look: Look, light: bool, glass: bool, gl: &Gl, pages: &mut PagePass) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = 780.0;
    st.height = 1688.0;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.frosted_glass = glass;
    st.sources = vec![SourceInfo { id: 5, name: "MangaDex".into(), ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/f".into(), title: "Frieren: Beyond Journey's End".into(), ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (101..=107).map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Chapter 106").unwrap();
    let url = all[idx].url.clone();
    st.open_reader(m, all, idx);
    let list = (0..22).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(5, &url, list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 2;
    r.hud_visible = true;
    let (w, h, px) = page_pixels(light);
    for i in 0..22 {
        r.page_sizes.insert(i, (w, h));
    }
    let key = r.page_key(2);
    pages.upload_rgba(gl, key, w, h, &px);
    st
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, size: (u32, u32)) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..30 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    px
}

#[test]
fn the_reader_bars_in_each_look() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (name, look, light, glass) in [
        ("reader-light", Look::Modern, true, true),
        ("reader-dark", Look::Modern, false, true),
        ("reader-glassoff", Look::Modern, true, false),
        ("reader-classic", Look::Classic, true, true),
    ] {
        let mut st = reader_state(look, light, glass, &gl, &mut pages);
        save(name, &shot(&gl, &mut r, &mut pages, &mut st, (780, 1688)));
    }
    // The settings list over the page.
    let mut st = reader_state(Look::Modern, true, true, &gl, &mut pages);
    st.open_reader_settings();
    save("reader-sheet", &shot(&gl, &mut r, &mut pages, &mut st, (780, 1688)));
    // Bars hidden: the small count stays.
    let mut st = reader_state(Look::Modern, true, true, &gl, &mut pages);
    st.reader.as_mut().unwrap().hud_visible = false;
    save("reader-hidden", &shot(&gl, &mut r, &mut pages, &mut st, (780, 1688)));
}

/// The player in landscape (1688 x 780): an intro known or not, the side panel open on a page of it,
/// the "can't play" message shown.
pub(crate) fn player_state(look: Look, intro: bool, panel: Option<manga_core::player::PlayerPanel>, error: bool) -> AppState {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = 1688.0;
    st.height = 780.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "Frieren: Beyond Journey's End".into(), kind: 1, ..Default::default() }).unwrap();
    let eps: Vec<ChapterItem> = (3..=7).rev().map(|n| ChapterItem { url: format!("/play/{n}"), name: format!("Episode {n} · Phantoms of the Dead"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &eps, 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    st.open_reader(m, all, 2);
    st.on_videos_loaded(
        r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","preferred":false,"headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}],"audio":[]}]}]"#,
        "",
    );
    st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}]}"#, "");
    let p = st.player.as_mut().unwrap();
    p.loading = false;
    p.buffering = false;
    p.playing = true;
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    p.position_ms = 724_000;
    p.duration_ms = 1_450_000;
    if intro {
        p.intro_ms = Some((700_000, 790_000));
    }
    if let Some(panel) = panel {
        p.drawer_open = true;
        p.panel = panel;
    }
    if error {
        p.error = Some("Source not found".into());
    }
    let _: Option<Server> = None;
    st
}

#[test]
fn the_player_in_landscape() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    use manga_core::player::PlayerPanel;
    // Name, look, an intro known, the side panel shown, the "can't play" message shown.
    for (name, look, intro, panel, error) in [
        ("player", Look::Modern, true, None, false),
        ("player-nointro", Look::Modern, false, None, false),
        ("player-classic", Look::Classic, false, None, false),
        ("player-drawer", Look::Modern, false, Some(PlayerPanel::Menu), false),
        ("player-drawer-quality", Look::Modern, false, Some(PlayerPanel::Quality), false),
        ("player-error", Look::Modern, false, None, true),
        ("player-drawer-classic", Look::Classic, false, Some(PlayerPanel::Menu), false),
    ] {
        let mut st = player_state(look, intro, panel, error);
        assert_eq!(st.screen, Screen::Player);
        // The picture: a dark scene like the board's, drawn again each frame (the words take a
        // frame or two to reach the screen).
        let (w, h) = (1688.0, 780.0);
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..30 {
            let mut scene = Batch::new();
            scene.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x1B2330), 0.0);
            scene.rect(Rect::new(0.0, h - 300.0, w, 300.0), Rgba::hex(0x243041), 0.0);
            scene.circle(1060.0, 260.0, 120.0, Rgba::hex(0x3A4A60));
            scene.rect(Rect::new(280.0, 240.0, 180.0, 380.0), Rgba::hex(0x2C394C), 90.0);
            r.begin_frame();
            r.draw_layer(&gl, &mut scene, (1688, 780), true);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((1688, 780));
            if !r.wants_redraw() {
                break;
            }
        }
        save(name, &px);
    }
}

/// The player on a phone held sideways (1688x780) and upright (780x1688), with the rotate button,
/// in each look. `MEDIA_SHOTS` saves them as `player-rot-<look>-<sideways|upright>`.
#[test]
fn the_player_with_the_rotate_button_sideways_and_upright() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, lname) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
        for upright in [false, true] {
            let (w, h) = if upright { (780.0f32, 1688.0f32) } else { (1688.0, 780.0) };
            let db = MangaDb::open_in_memory().unwrap();
            let mut st = AppState::new(D);
            st.width = w;
            st.height = h;
            st.top_ins = if upright { 48.0 } else { 0.0 };
            st.bot_ins = if upright { 32.0 } else { 0.0 };
            st.settings.look = look;
            st.settings.setup_done = true;
            st.settings.frosted_glass = true;
            st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
            let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "Frieren: Beyond Journey's End".into(), kind: 1, ..Default::default() }).unwrap();
            let eps: Vec<ChapterItem> = (3..=7).rev().map(|n| ChapterItem { url: format!("/play/{n}"), name: format!("Episode {n} · Phantoms of the Dead"), chapter_number: n as f32, ..Default::default() }).collect();
            db.sync_chapters(m.id, &eps, 1).unwrap();
            let all = db.list_chapters(m.id).unwrap();
            st.open_reader(m, all, 2);
            st.on_videos_loaded(
                r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","preferred":false,"headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}],"audio":[]}]}]"#,
                "",
            );
            st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}]}"#, "");
            let p = st.player.as_mut().unwrap();
            p.loading = false;
            p.buffering = false;
            p.playing = true;
            p.osd_visible = true;
            p.osd_until = u64::MAX;
            p.position_ms = 724_000;
            p.duration_ms = 1_450_000;
            p.intro_ms = Some((700_000, 790_000));
            if upright {
                p.upright_lock = Some(true);
            }
            let rr = st.player_rotate_rect();
            // The bars fade in; take the motion to its end first.
            for _ in 0..90 {
                st.advance_motion_ms(16.0);
            }
            let mut batch = Batch::new();
            let mut px = Vec::new();
            for _ in 0..30 {
                let mut scene = Batch::new();
                scene.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x1B2330), 0.0);
                // The video, fitted to the screen's width at 16:9, like the real picture.
                let (vw, vh) = if upright { (w, w * 9.0 / 16.0) } else { (h * 16.0 / 9.0, h) };
                scene.rect(Rect::new((w - vw) * 0.5, (h - vh) * 0.5, vw, vh), Rgba::hex(0x243041), 0.0);
                scene.circle(w * 0.62, h * 0.4, vh * 0.15, Rgba::hex(0x3A4A60));
                r.begin_frame();
                r.draw_layer(&gl, &mut scene, (w as i32, h as i32), true);
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                px = gl.capture((w as u32, h as u32));
                if !r.wants_redraw() {
                    break;
                }
            }
            assert!(rr.w > 0.0, "{lname}: the rotate button stays on the bar, narrow or not");
            // The button is drawn on its box: a good many pixels in it differ from its corner's.
            let at = |x: f32, y: f32| -> [i32; 3] {
                let i = ((y as usize) * w as usize + x as usize) * 4;
                [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
            };
            let base = at(rr.x + 2.0, rr.y + 2.0);
            let mut ink = 0;
            for y in rr.y as usize..(rr.y + rr.h) as usize {
                for x in rr.x as usize..(rr.x + rr.w) as usize {
                    let c = at(x as f32, y as f32);
                    if (0..3).map(|i| (c[i] - base[i]).abs()).sum::<i32>() > 120 {
                        ink += 1;
                    }
                }
            }
            save(&format!("player-rot-{lname}-{}", if upright { "upright" } else { "sideways" }), &px);
            assert!(ink > 40, "{lname} upright {upright}: the rotate button is not drawn ({ink} marked pixels, box {rr:?}, base {base:?})");
        }
    }
}

fn rgb_at(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

/// The kit's loading page in the reader: the large indicator centred, the thin bar only once the
/// download's progress is known; both looks say which page it is; Classic's bar is flat and always there.
#[test]
fn the_reader_loading_page_follows_the_kit_in_modern_and_stays_flat_in_classic() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (cx, cy) = (390u32, 844u32);
    for (name, look, light) in [("modern-dark", Look::Modern, false), ("modern-light", Look::Modern, true), ("classic", Look::Classic, false)] {
        for progress in [None, Some(40u8)] {
            let mut st = reader_state(look, light, true, &gl, &mut pages);
            let rd = st.reader.as_mut().unwrap();
            rd.hud_visible = false;
            rd.current_page = 3;
            if let Some(p) = progress {
                rd.page_progress.insert(3, p);
            }
            let px = shot(&gl, &mut r, &mut pages, &mut st, (780, 1688));
            save(&format!("loading-{name}-{}", progress.map_or("unknown".to_string(), |p| p.to_string())), &px);
            let bg = rgb_at(&px, 780, 40, 700);
            let differs = |x: u32, y: u32| rgb_at(&px, 780, x, y) != bg;
            // The indicator: something inside the large size's circle (35 dp across), nothing a hand's width outside it.
            let near = (0..70).any(|dy| (0..70).any(|dx| differs(cx - 35 + dx, cy - 35 + dy)));
            assert!(near, "{name}: an indicator in the middle");
            let modern = look == Look::Modern;
            if modern {
                // The page's words stand under the indicator, as in Classic; then nothing but the bar.
                let words = (cx - 80..cx + 80).any(|x| (cy + 36..cy + 48).any(|y| differs(x, y)));
                assert!(words, "{name}: Modern says which page too");
                let bar_y = cy + 64;
                for y in (cy + 52..cy + 140).filter(|y| progress.is_none() || *y < bar_y - 2 || *y > bar_y + 10) {
                    for x in (cx - 200..cx + 200).step_by(3) {
                        assert!(!differs(x, y), "{name} {progress:?}: nothing but the bar under the indicator, found ink at ({x}, {y})");
                    }
                }
                if let Some(p) = progress {
                    // The bar: 140 dp wide, 4 dp high, centred; the left 40% is the accent, the rest a grey track, and no knob.
                    let (x0, w) = (cx - 140, 280u32);
                    let at = |f: f32| rgb_at(&px, 780, x0 + (w as f32 * f) as u32, bar_y + 4);
                    let fill = at(0.2);
                    assert!(fill[2] > 200 && fill[0] < 60, "{name}: accent fill at 20%: {fill:?}");
                    assert_ne!(at(0.8), bg, "{name}: the track shows to the right");
                    assert!(at(0.8)[2] < 200 || at(0.8)[0] > 60, "{name}: the track is grey, not the accent: {:?}", at(0.8));
                    assert!(p == 40);
                }
            } else {
                let words = (cx - 80..cx + 80).any(|x| (cy + 36..cy + 48).any(|y| differs(x, y)));
                assert!(words, "Classic keeps its words under the indicator");
            }
        }
    }
}

/// Vertical Bar + Dot bed-safe one-hand landscape player: Modern Left/Right, Classic Left,
/// Hold-to-Expand Timeline & Brightness Focus Modes, and Bed Lock 0.5s hold ring.
/// With `MEDIA_SHOTS` saves `player-onehand-<variant>.rgba` (1688x780).
#[test]
fn the_player_one_hand_bed_mode_renders_cleanly() {
    use manga_core::model::PlayerOneHand;
    use manga_core::player::{Drag, Hud};
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let (w, h) = (1688.0f32, 780.0f32);
    for (name, look, side, mode) in [
        ("player-onehand-left", Look::Modern, PlayerOneHand::Left, 0u8),
        ("player-onehand-right", Look::Modern, PlayerOneHand::Right, 0u8),
        ("player-onehand-classic", Look::Classic, PlayerOneHand::Left, 0u8),
        ("player-onehand-focus-timeline", Look::Modern, PlayerOneHand::Left, 1u8),
        ("player-onehand-focus-brightness", Look::Classic, PlayerOneHand::Right, 2u8),
        ("player-onehand-bedlock", Look::Modern, PlayerOneHand::Right, 3u8),
    ] {
        let mut st = player_state(look, true, None, false);
        st.settings.player_one_hand = side;
        st.left_ins = 47.0 * D;
        st.right_ins = 47.0 * D;
        st.bot_ins = 21.0 * D;
        st.clock_ms = 10_325;
        if let Some(p) = st.player.as_mut() {
            p.volume = 0.64;
            p.brightness = 0.72;
            match mode {
                1 => {
                    p.down = Some((360.0, 320.0, 10_000));
                    p.drag = Drag::SeekBar { start_pos: 1_000_000, start_y: 320.0 };
                    p.hud = Some((Hud::Seek { target_ms: 1_024_000, delta_ms: 24_000 }, 12_000));
                }
                2 => {
                    p.brightness = 0.78;
                    p.down = Some((1_300.0, 320.0, 10_000));
                    p.drag = Drag::BrightnessBar { start: 0.72, start_y: 320.0 };
                }
                3 => {
                    p.locked = true;
                    p.osd_visible = false;
                    p.lock_hint_until = 12_500;
                    p.drag = Drag::UnlockHold;
                    p.unlock_hold_start = Some(10_000);
                }
                _ => {}
            }
        }
        for _ in 0..90 {
            st.advance_motion_ms(16.0);
        }
        let mut batch = Batch::new();
        let mut px = Vec::new();
        for _ in 0..30 {
            let mut scene = Batch::new();
            scene.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x1B2330), 0.0);
            scene.rect(Rect::new(0.0, h - 300.0, w, 300.0), Rgba::hex(0x243041), 0.0);
            scene.circle(1060.0, 260.0, 120.0, Rgba::hex(0x3A4A60));
            scene.rect(Rect::new(280.0, 240.0, 180.0, 380.0), Rgba::hex(0x2C394C), 90.0);
            r.begin_frame();
            r.draw_layer(&gl, &mut scene, (1688, 780), true);
            draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
            px = gl.capture((1688, 780));
            if !r.wants_redraw() {
                break;
            }
        }
        save(name, &px);
    }
}
