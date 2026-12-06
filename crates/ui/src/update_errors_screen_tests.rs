//! The update errors page drawn by the real screen code: phone (780 by 1688 at 2x) and a
//! computer window (1280 by 800 at 1x), Modern dark and light and Classic, with the user's shape
//! of data (one site with 167 titles plus small causes). `UE_SHOTS=/path/prefix` saves each
//! picture as raw RGBA (`prefix-<name>.rgba`).

use manga_core::db::MangaDb;
use manga_core::model::{Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::{AppState, Screen, UpdateError};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::palette;

const LOOKUP: &str = "Unable to resolve host \"weebcentral.com\": No address associated with hostname";

pub(crate) fn state(look: Look, dark: bool, desk: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if desk { 1.0 } else { 2.0 });
    if desk {
        st.desktop = true;
        st.height = 800.0;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        st.settings.look = look;
        st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        st.set_window_width(1280.0);
    } else {
        st.width = 780.0;
        st.height = 1688.0;
        st.top_ins = 49.0 * 2.0;
        st.bot_ins = 0.0;
    }
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.frosted_glass = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.sources = vec![
        SourceInfo { id: 5, name: "Weeb Central".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 6, name: "MangaDex".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 7, name: "Asura Scans".into(), lang: "en".into(), ..Default::default() },
    ];
    let names = ["365 Days to the Wedding", "A Brief Moment of Ichika", "A Story of an Utterly Ordinary Couple", "Aharen-san wa Hakarenai", "Akuninzura shita B-kyuu Boukensha - Shujinkou-tachi yori Yoppodo Yuusha-rashii", "All My Neighbors are Convinced the Female Lead Is a Villainess"];
    let plan: [(i64, usize, &str); 5] = [
        (5, 167, LOOKUP),
        (6, 9, "HTTP error 403 — tap WebView to solve Cloudflare"),
        (6, 6, "SocketTimeoutException: timeout"),
        (7, 4, "Expected a string but was BEGIN_ARRAY at line 1 column 2 path $.data"),
        (7, 3, "java.lang.IllegalStateException: something nobody planned for"),
    ];
    let mut n = 0;
    for (src, count, msg) in plan {
        for _ in 0..count {
            let title = if src == 5 && n < names.len() { names[n].to_string() } else { format!("Title {n:03}") };
            let id = db.upsert_manga(&MangaItem { source_id: src, url: format!("/m/{n}"), title: title.clone(), in_library: true, ..Default::default() }).unwrap().id;
            let label = match src {
                5 => "Weeb Central (EN)",
                6 => "MangaDex (EN)",
                _ => "Asura Scans (EN)",
            };
            st.update_errors.push(UpdateError { manga_id: id, source_id: src, title, source: label.into(), reason: msg.into(), anime: false });
            n += 1;
        }
    }
    st.screen = Screen::UpdateErrors;
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w() as u32, st.height as u32);
    for _ in 0..40 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

fn save(name: &str, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(prefix) = std::env::var("UE_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn px_at(px: &[u8], w: usize, x: f32, y: f32) -> [u8; 3] {
    let i = (y as usize * w + x as usize) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

#[test]
fn the_page_in_every_look_and_size_with_every_cause_on_the_first_screen() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (look, lname) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
        for dark in [true, false] {
            for desk in [false, true] {
                if look == Look::Classic && !dark && !desk {
                    // Classic light on the phone is the same code as dark; the desk gets both.
                }
                let (_db, mut st) = state(look, dark, desk);
                let name = format!("{lname}-{}-{}", if dark { "dark" } else { "light" }, if desk { "desk" } else { "phone" });
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("{name}-collapsed"), &px);
                // Every cause's header lies inside the picture.
                let first = st.height - st.bot_ins - st.header_bottom();
                for c in st.update_error_cards() {
                    assert!(c.y + c.head_h <= first, "{name}: card {} fits the first screen", c.gi);
                }
                // The card's own colour is drawn where the first card is.
                let pal = palette(&st);
                let c0 = st.update_error_cards()[0].clone();
                let g = st.ue_geom();
                let w = st.window_w() as usize;
                let (cx, cy) = (g.x + g.w * 0.5, st.header_bottom() + c0.y + c0.head_h - 4.0 * st.density);
                let p = px_at(&px, w, cx, cy);
                let want = [(pal.card >> 16) as i32, (pal.card >> 8 & 0xFF) as i32, (pal.card & 0xFF) as i32];
                assert!((0..3).all(|i| (p[i] as i32 - want[i]).abs() <= 4), "{name}: the card is filled with the card colour, got {p:?}");
                // Classic's card is square at its corner, Modern's is rounded.
                let corner = px_at(&px, w, g.x + 1.0, st.header_bottom() + c0.y + 1.0);
                let corner_is_card = (0..3).all(|i| (corner[i] as i32 - want[i]).abs() <= 6);
                assert_eq!(corner_is_card, look == Look::Classic, "{name}: corner square only in Classic");
                // Open the biggest cause with its technical details.
                let key = st.update_error_groups()[0].key.clone();
                st.ue_toggle(&key);
                st.ue_details = true;
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("{name}-open"), &px);
                st.ue_all = true;
                st.scroll_y = 0.0;
                let px = shot(&gl, &mut r, &mut pages, &mut st);
                save(&format!("{name}-all"), &px);
            }
        }
    }
}
