//! The Add-ons page, the delete question, and the greyed choices, drawn by the real screen
//! code on a 390 dp wide phone page at 2x (780 by 1688) and a 1280 by 820 dp computer window:
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu addons_screen`. With
//! `ADDONS_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`).
//! The NVIDIA state here is forced in the state (as `HOLO_RTX` does in the app): a picture
//! test only; the real download is checked on a computer that has the card.

use manga_core::addons::Addon;
use manga_core::model::Look;
use manga_core::ui::{AppState, Choice, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::settings_screen_tests::base;

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    for _ in 0..40 {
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
    if let Ok(prefix) = std::env::var("ADDONS_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// A phone with a Snapdragon chip (so two rows) or a computer with an NVIDIA card forced on.
fn page(look: Look, nvidia: bool) -> (manga_core::db::MangaDb, AppState) {
    let (db, mut st) = base(true, look);
    if nvidia {
        (st.desktop, st.rtx_video, st.rtx_frames, st.rtx_pages, st.rtx_hdr, st.rtx_files_needed) = (true, true, true, true, true, true);
        st.height = 1640.0;
        st.set_window_width(2560.0);
        st.top_ins = 0.0;
    } else {
        st.addons.qualcomm_chip = true;
    }
    st.screen = Screen::Main(MainTab::More);
    st.open_addons();
    (db, st)
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[test]
fn the_add_ons_page_in_each_state_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
        let (_db, mut st) = page(look, false);
        let missing = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("phone-missing-{l}"), &missing);
        st.addon_get(Addon::QualcommAi);
        st.on_addon_progress(Addon::QualcommAi, 12_000_000, 75_957_725);
        let a = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("phone-downloading-a-{l}"), &a);
        st.on_addon_progress(Addon::QualcommAi, 48_000_000, 75_957_725);
        let b = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("phone-downloading-b-{l}"), &b);
        assert!(diff(&missing, &a) > 2000, "the bar and its words changed the page");
        assert!(diff(&a, &b) > 200, "a longer bar and other words: the picture moves with the bytes");
        st.on_addon_failed(Addon::QualcommAi, "the connection broke off".into());
        save(&format!("phone-failed-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.on_addon_done(Addon::QualcommAi);
        st.on_addon_disk(Addon::QualcommAi, 61_000_000);
        save(&format!("phone-ready-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.addon_ask_delete(Addon::QualcommAi);
        save(&format!("phone-delete-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
    }
}

#[test]
fn the_nvidia_row_and_what_waits_for_it_in_both_looks() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
        let (_db, mut st) = page(look, true);
        save(&format!("nvidia-missing-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.addon_get(Addon::NvidiaRtx);
        st.on_addon_progress(Addon::NvidiaRtx, 123_000_000, 436_000_000);
        save(&format!("nvidia-downloading-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.on_addon_done(Addon::NvidiaRtx);
        st.on_addon_disk(Addon::NvidiaRtx, 440_000_000);
        save(&format!("nvidia-ready-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        st.addon_ask_delete(Addon::NvidiaRtx);
        save(&format!("nvidia-delete-{l}"), &shot(&gl, &mut r, &mut pages, &mut st));
        // The greyed choices while the files are missing.
        let (db2, mut g) = page(look, true);
        g.screen = Screen::SettingsSub(SettingsSection::Player);
        g.settings.player_smooth = 2;
        save(&format!("nvidia-player-settings-{l}"), &shot(&gl, &mut r, &mut pages, &mut g));
        let row = g.settings_row_rect(SettingsSection::Player, 4);
        let (x, y) = (row.x + g.frame_shift() + row.w * 0.5, row.y + row.h * 0.5);
        g.on_touch(0, x, y, 1_000, &db2);
        g.on_touch(2, x, y, 1_030, &db2);
        assert!(g.choice_menu.is_some(), "the tap opened the list");
        let open = shot(&gl, &mut r, &mut pages, &mut g);
        save(&format!("nvidia-upscaler-list-{l}"), &open);
        assert!(g.choice_blocked(Choice::PlayerUpscaler, g.choice_options(Choice::PlayerUpscaler).0.iter().position(|n| n == "NVIDIA RTX").unwrap()).is_some());
    }
}

/// The fourth row, Torrentio, on a phone with a Snapdragon chip (three rows), dark and light,
/// both looks: not downloaded, going, failed, ready, and the delete question. The row is
/// drawn by the page's own row code, so its card must match its neighbours' size and gap.
#[test]
fn the_torrentio_row_in_each_state_in_both_looks_and_themes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
            let t = if dark { "dark" } else { "light" };
            let (_db, mut st) = base(dark, look);
            st.addons.qualcomm_chip = true;
            st.screen = Screen::Main(MainTab::More);
            st.open_addons();
            let rows = st.addon_rows();
            assert_eq!(rows.iter().map(|r| r.addon).collect::<Vec<_>>(), [Addon::QualcommAi, Addon::TranslationPack, Addon::Torrentio]);
            let (a, b, c) = (&rows[1].card, &rows[2].card, &rows[2].card);
            assert_eq!((b.h, b.w, b.x), (a.h, a.w, a.x), "same card as the row above");
            assert!(c.y + c.h <= st.height, "the new row is on the page, not below it");
            let name = format!("torrentio-missing-{l}-{t}");
            let missing = shot(&gl, &mut r, &mut pages, &mut st);
            save(&name, &missing);
            st.addon_get(Addon::Torrentio);
            st.on_addon_progress(Addon::Torrentio, 4_000_000, 9_000_000);
            let going = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("torrentio-downloading-{l}-{t}"), &going);
            assert!(diff(&missing, &going) > 2000, "{l} {t}: the row shows the bar");
            st.on_addon_failed(Addon::Torrentio, "the connection broke off".into());
            save(&format!("torrentio-failed-{l}-{t}"), &shot(&gl, &mut r, &mut pages, &mut st));
            st.on_addon_done(Addon::Torrentio);
            st.on_addon_disk(Addon::Torrentio, 8_000_000);
            let ready = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("torrentio-ready-{l}-{t}"), &ready);
            assert!(diff(&missing, &ready) > 2000, "{l} {t}: Ready and Delete show");
            st.addon_ask_delete(Addon::Torrentio);
            save(&format!("torrentio-delete-{l}-{t}"), &shot(&gl, &mut r, &mut pages, &mut st));
        }
    }
}

/// The Torrentio row with its two buttons (Settings and Delete) leaves the words at the left
/// only so much room: "Ready · takes 12 MB" was cut to "takes 12 …" in the Modern look on a
/// real phone. Every line the draw would put there must fit its room, in both looks and themes,
/// on a phone and a computer window, with the size the add-on really has.
#[test]
fn the_ready_line_beside_two_buttons_is_never_cut_short() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    for dark in [true, false] {
        for look in [Look::Modern, Look::Classic] {
            // A phone 390 dp wide at 2x, the test phone 360 dp wide at 3x, and a computer window.
            for kind in ["phone390", "phone360", "desktop"] {
                let desktop = kind == "desktop";
                let (_db, mut st) = base(dark, look);
                if kind == "phone360" {
                    st.density = 3.0;
                    st.width = 1080.0;
                    st.height = 2160.0;
                    st.top_ins = 49.0 * 3.0;
                }
                if desktop {
                    st.desktop = true;
                    st.height = 1640.0;
                    st.top_ins = 0.0;
                    st.set_window_width(2560.0);
                }
                st.on_torrentio_present(true);
                st.on_addon_disk(Addon::Torrentio, 11_863_552);
                st.screen = Screen::Main(MainTab::More);
                st.open_addons();
                let row = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap();
                assert_eq!(row.buttons.len(), 2, "Settings and Delete");
                let (lines, room) = crate::addons_draw::state_lines(&mut r, &st, &row);
                let em = crate::palette::palette(&st).px(crate::palette::Role::RowDesc, st.density);
                let weight = crate::palette::palette(&st).weight(crate::palette::Role::RowDesc);
                let words = st.addon_state_line(Addon::Torrentio).0;
                assert_eq!(lines.join(" "), words, "{look:?} dark={dark} {kind}: no word is dropped");
                for l in &lines {
                    let w = r.measure(l, em, room * 4.0, weight);
                    assert!(w <= room, "{look:?} dark={dark} {kind}: {l:?} is {w} wide in {room}");
                }
            }
        }
    }
}
