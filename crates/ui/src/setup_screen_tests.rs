//! The first-start guide and the empty pages drawn by the real screen code on a 390 dp wide
//! page at 2x (780 by 1688, the size of the mockup boards):
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu setup_screen`. With
//! `SETUP_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`) for a
//! side-by-side look against its board.

use manga_core::db::MangaDb;
use manga_core::model::{Look, MediaKind, ThemeMode};
use manga_core::ui::{AppState, MainTab, Screen, SetupPage, SetupRestored, PROMPT_SETUP_ANIME_LIST, PROMPT_SETUP_MANGA_LIST};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::palette;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;

pub(crate) fn guide(dark: bool, look: Look, page: SetupPage) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.settings.look = look;
    st.settings.setup_done = false;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.settings.source_langs = vec!["en".into(), "ja".into()];
    st.settings.setup_langs_seeded = true;
    st.setup_free_bytes = Some(48_000_000_000);
    st.screen = Screen::Setup(page);
    st.cmds.clear();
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

/// One frame, as the host draws it (the spinner flag is the frame's own).
fn frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    draw_app(gl, r, pages, &mut batch, st);
    gl.capture((W, H))
}

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("SETUP_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

fn at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as usize) * W as usize + x as usize) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

fn hex3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 3)
}

fn add_list(st: &mut AppState, db: &MangaDb, kind: MediaKind, url: &str, loaded: bool) {
    let code = if kind == MediaKind::Manga { PROMPT_SETUP_MANGA_LIST } else { PROMPT_SETUP_ANIME_LIST };
    st.on_prompt_result(code, url.into(), db);
    st.toast_until = None; // the "Repo added" message is the Lists page's, not the picture's
    if loaded {
        st.on_setup_repo_loaded(url, None);
    }
}

#[test]
fn the_guide_pages_are_drawn_with_the_shared_buttons() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, look, name) in [(true, Look::Modern, "dark"), (false, Look::Modern, "light"), (true, Look::Classic, "classic")] {
        for (page, key) in [(SetupPage::Welcome, "welcome"), (SetupPage::Storage, "storage"), (SetupPage::Lists, "lists"), (SetupPage::Languages, "languages")] {
            let (db, mut st) = guide(dark, look, page);
            if page == SetupPage::Lists {
                add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", true);
            }
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            let l = st.setup_layout();
            let pal = palette(&st);
            // The main button is filled with the look's main colour, the second is not.
            let (cx, cy) = (l.primary.x + 12.0, l.primary.y + l.primary.h * 0.5);
            assert!(near(at(&px, cx + 4.0, cy), hex3(pal.main)) || look == Look::Classic && near(at(&px, cx + 4.0, cy), hex3(pal.accent)), "{key} {name}: main button fill {:?}", at(&px, cx + 4.0, cy));
            let s = l.secondary.expect("a second button");
            assert!(!near(at(&px, s.x + 40.0, s.y + s.h * 0.5), hex3(pal.main)), "{key} {name}: the second button is quiet");
            save(&format!("{key}-{name}"), &px);
        }
    }
}

#[test]
fn the_last_page_spins_only_while_a_list_is_loading() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, look, name) in [(true, Look::Modern, "dark"), (false, Look::Modern, "light"), (true, Look::Classic, "classic")] {
        // Nothing added: honest, and nothing animates.
        let (_db, mut none) = guide(dark, look, SetupPage::Done);
        frame(&gl, &mut r, &mut pages, &mut none);
        assert!(!none.indicator_drawn, "{name}: idle, nothing animates");
        save(&format!("done-none-{name}"), &shot(&gl, &mut r, &mut pages, &mut none));

        // One loaded, one loading: the spinner turns and the screen keeps asking to be drawn.
        let (db, mut busy) = guide(dark, look, SetupPage::Done);
        add_list(&mut busy, &db, MediaKind::Manga, "https://m.example/index.min.json", true);
        add_list(&mut busy, &db, MediaKind::Anime, "https://a.example/index.min.json", false);
        frame(&gl, &mut r, &mut pages, &mut busy);
        assert!(busy.indicator_drawn, "{name}: loading draws the spinner");
        let px = frame(&gl, &mut r, &mut pages, &mut busy);
        save(&format!("done-{name}"), &px);

        // The list finishes: the next frame has no spinner.
        busy.on_setup_repo_loaded("https://a.example/index.min.json", None);
        frame(&gl, &mut r, &mut pages, &mut busy);
        assert!(!busy.indicator_drawn, "{name}: finished, the spinner is gone");
        save(&format!("done-all-{name}"), &shot(&gl, &mut r, &mut pages, &mut busy));
    }
}

#[test]
fn the_restore_result_is_drawn() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, look, name) in [(true, Look::Modern, "dark"), (false, Look::Modern, "light"), (true, Look::Classic, "classic")] {
        let (_db, mut st) = guide(dark, look, SetupPage::Restored);
        st.setup_restored = Some(SetupRestored { manga: 386, anime: 2, categories: 4, sites: 2, ..Default::default() });
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("restored-{name}"), &px);
        let l = st.setup_layout();
        assert!(l.secondary.is_some() && st.setup_primary_label(SetupPage::Restored) == "Install both");
    }
}

fn empty_state(dark: bool, look: Look, tab: MainTab) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.screen = Screen::Main(tab);
    st.cmds.clear();
    (db, st)
}

#[test]
fn the_empty_pages_are_drawn_by_one_part() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (dark, look, name) in [(true, Look::Modern, "dark"), (false, Look::Modern, "light"), (true, Look::Classic, "classic")] {
        for (tab, key) in [(MainTab::Updates, "updates"), (MainTab::History, "history"), (MainTab::Browse, "browse")] {
            let (_db, mut st) = empty_state(dark, look, tab);
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            let layout = match tab {
                MainTab::Updates => st.updates_empty_page().unwrap().layout,
                MainTab::History => st.history_empty_page().unwrap().layout,
                _ => st.browse_empty_page().unwrap().layout,
            };
            let pal = palette(&st);
            let bgc = at(&px, 8.0, H as f32 * 0.5);
            // The tile is not the page's colour, and the grey button sits where its rectangle is.
            let t = layout.icon;
            assert!(!near(at(&px, t.x + 6.0, t.y + t.h * 0.5), bgc), "{key} {name}: the tile is drawn");
            let b = layout.open;
            assert!(!near(at(&px, b.x + 8.0, b.y + b.h * 0.5), bgc), "{key} {name}: the button is drawn where it is tapped");
            if look == Look::Modern {
                // Sampled past the capsule's round end; the glass lays a faint top-to-bottom sheen
                // over the fill, so the colour is the main one within that sheen.
                let (got, want) = (at(&px, b.x + b.h, b.y + b.h * 0.5), hex3(pal.main));
                assert!(got.iter().zip(want).all(|(x, y)| (*x as i32 - y as i32).abs() <= 24), "{key} {name}: the kit's accent capsule, the page's main action: {got:?} for {want:?}");
            } else {
                // Classic has the same page: the same main action, in a flat square.
                let (got, want) = (at(&px, b.x + 8.0, b.y + b.h * 0.5), hex3(pal.main));
                assert!(got.iter().zip(want).all(|(x, y)| (*x as i32 - y as i32).abs() <= 24), "{key} {name}: the page's main action in Classic's accent: {got:?} for {want:?}");
            }
            save(&format!("empty-{key}-{name}"), &px);
        }
        if look == Look::Modern {
            let (_db, mut st) = empty_state(dark, look, MainTab::Library);
            st.screen = Screen::Main(MainTab::Library);
            save(&format!("empty-library-{name}"), &shot(&gl, &mut r, &mut pages, &mut st));
        }
    }
}

#[test]
fn official_list_button_and_note_follow_apple_kit() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    for (w_dp, h_dp, tag) in [(320.0_f32, 568.0_f32, "se"), (390.0_f32, 844.0_f32, "15")] {
        for dark in [true, false] {
            let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
            r.load_fonts();
            let mut pages = PagePass::new(&gl);
            let (db, mut st) = guide(dark, Look::Modern, SetupPage::Lists);
            st.converted_extensions = true;
            st.width = w_dp * D;
            st.height = h_dp * D;
            let mut batch = Batch::new();
            let size = (st.width as u32, st.height as u32);
            let mut px = Vec::new();
            for _ in 0..40 {
                draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                px = gl.capture_checked(size).expect("capture");
                if !r.wants_redraw() && !st.spinner_drawn {
                    break;
                }
            }
            let l = st.setup_layout();
            let b = l.official_list.expect("official list button");
            assert!((b.h - manga_core::ui::glass_parts::BTN_MAIN_DP * D).abs() < 0.5, "height mismatch on {tag}");
            // Verify capsule shape: rounded-rect fill near BTN_MAIN_DP height and corner radius ~ h/2, tinted pal.main.
            let pal = palette(&st);
            let row = b.y + b.h * 0.5;
            let col = b.x + b.h;
            let i = ((row as usize) * st.width as usize + col as usize) * 4;
            let got = [px[i], px[i + 1], px[i + 2]];
            let want = hex3(pal.main);
            assert!(got.iter().zip(want).all(|(x, y)| (*x as i32 - y as i32).abs() <= 24), "{tag} dark={dark}: button fill {got:?} != {want:?}");
            // Top-left corner outside the capsule radius must NOT have the accent fill.
            let corner_i = ((b.y as usize + 1) * st.width as usize + b.x as usize + 1) * 4;
            let corner = [px[corner_i], px[corner_i + 1], px[corner_i + 2]];
            assert!(!corner.iter().zip(want).all(|(x, y)| (*x as i32 - y as i32).abs() <= 24), "{tag} dark={dark}: expected capsule corner rounding, got accent {corner:?}");

            // Text width check: label fits inside horizontal padding without truncation.
            let label_w = r.measure(manga_core::ui::OFFICIAL_LIST_LABEL, pal.px(crate::palette::Role::Button, D), f32::MAX, pal.weight(crate::palette::Role::Button));
            assert!(label_w + 24.0 * D <= b.w, "{tag}: label overflows button ({label_w} > {})", b.w);

            // Loaded state shows the extension count and does not truncate.
            let url = manga_core::ui::OFFICIAL_LIST;
            st.on_touch(0, b.x + b.w * 0.5, b.y + b.h * 0.5, 100, &db);
            st.on_touch(2, b.x + b.w * 0.5, b.y + b.h * 0.5, 120, &db);
            st.toast_until = None;
            let base = manga_core::model::repo_base(url).to_string();
            st.merge_repo_extensions(
                (0..12).map(|k| manga_core::model::RepoExtension { name: format!("Ext {k}"), pkg: format!("p.{k}"), repo_base_url: base.clone(), ..Default::default() }).collect(),
            );
            st.on_setup_repo_loaded(url, None);
            let (note, ok) = st.setup_list_note(MediaKind::Manga).expect("note after load");
            assert!(ok && note.contains("12 extensions"), "{tag}: note={note}");
            let note_w = r.measure(&note, pal.px(crate::palette::Role::RowDesc, D), f32::MAX, pal.weight(crate::palette::Role::RowDesc));
            assert!(note_w <= l.primary.w, "{tag}: note overflows page width ({note_w} > {})", l.primary.w);
        }
    }
}
