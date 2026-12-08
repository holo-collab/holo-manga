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
            // A later version on the source: the words and the Update button.
            st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
            let offer = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("torrentio-update-{l}-{t}"), &offer);
            assert!(diff(&ready, &offer) > 1500, "{l} {t}: Update available and its button show");
            st.addon_update(Addon::Torrentio);
            st.on_addon_progress(Addon::Torrentio, 4_000_000, 11_698_568);
            let updating = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("torrentio-updating-{l}-{t}"), &updating);
            assert!(diff(&offer, &updating) > 1500, "{l} {t}: the bar shows while it updates");
            st.on_torrentio_updated("");
            let after = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("torrentio-updated-{l}-{t}"), &after);
            assert!(diff(&updating, &after) > 1500, "{l} {t}: the bar is gone once it is updated");
            assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready · 8 MB", "{l} {t}: the plain Ready row again");
            assert_eq!(st.addon_rows().iter().find(|r| r.addon == Addon::Torrentio).unwrap().buttons.len(), 1, "one text button, the rest behind the dots");
            st.addon_ask_delete(Addon::Torrentio);
            save(&format!("torrentio-delete-{l}-{t}"), &shot(&gl, &mut r, &mut pages, &mut st));
        }
    }
}

/// A row's status words ("Ready · 12 MB", "Not downloaded · 12 MB") are one line, whole, and never
/// closer than the page's gap to a button. Beside the buttons when they fit there; when they do not
/// (the real phone, 360 dp wide, Settings and Delete) the buttons stand on a line of their own under
/// the words. Read from the drawn pixels, in both looks and themes, on a phone 360 dp wide, an
/// unfolded phone and a computer window.
#[test]
fn a_status_line_is_one_whole_line_and_the_buttons_make_room_for_it() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        for look in [Look::Modern, Look::Classic] {
            for kind in ["phone360", "unfolded", "desktop"] {
                for state in ["ready", "missing", "update"] {
                    let (ready, update) = (state != "missing", state == "update");
                    let (_db, mut st) = base(dark, look);
                    match kind {
                        "phone360" => {
                            st.density = 3.0;
                            st.width = 1080.0;
                            st.height = 2160.0;
                            st.top_ins = 49.0 * 3.0;
                        }
                        "unfolded" => {
                            st.density = 2.5;
                            st.width = 1080.0;
                            st.height = 1296.0;
                            st.top_ins = 40.0 * 2.5;
                        }
                        _ => {
                            st.desktop = true;
                            st.height = 1640.0;
                            st.top_ins = 0.0;
                            st.set_window_width(2560.0);
                        }
                    }
                    st.on_addon_size(Addon::Torrentio, 11_863_552);
                    if ready {
                        st.on_torrentio_present(true);
                        st.on_addon_disk(Addon::Torrentio, 11_863_552);
                    }
                    if update {
                        st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
                    }
                    st.screen = Screen::Main(MainTab::More);
                    st.open_addons();
                    let px = shot(&gl, &mut r, &mut pages, &mut st);
                    let size = (st.window_w().max(st.width) as u32, st.height as u32);
                    let d = st.density;
                    let tag = format!("{look:?} dark={dark} {kind} {state}");
                    let row = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap();
                    assert!(row.card.y + row.card.h <= st.height, "{tag}: the row is on the page");
                    let words = st.addon_state_line(Addon::Torrentio).0;
                    assert_eq!(words, match state { "ready" => "Ready · 12 MB", "update" => "Update available · 0.2.0 · 12 MB", _ => "Not downloaded · 12 MB" });
                    // Ink of the words: pixels unlike the card beside them, outside the buttons.
                    let at = |x: usize, y: usize| {
                        let i = (y * size.0 as usize + x) * 4;
                        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
                    };
                    let (sy0, sy1) = ((row.status.y - 2.0 * d) as usize, (row.status.y + row.status.h + 2.0 * d) as usize);
                    let fs = st.frame_shift();
                    let bg = at((row.text_x + fs - 6.0 * d) as usize, ((sy0 + sy1) / 2).min(size.1 as usize - 1));
                    let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0usize, usize::MAX, 0usize);
                    for y in sy0..=sy1 {
                        for x in (row.text_x + fs) as usize..(row.card.x + fs + row.card.w - 4.0 * d) as usize {
                            if row.buttons.iter().any(|(b, _)| b.contains(x as f32 - fs, y as f32)) || row.more.is_some_and(|m| m.contains(x as f32 - fs, y as f32)) {
                                continue;
                            }
                            let c = at(x, y);
                            if (0..3).map(|k| (c[k] - bg[k]).abs()).sum::<i32>() > 120 {
                                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                            }
                        }
                    }
                    assert!(x0 != usize::MAX, "{tag}: the words are drawn");
                    let (ink_w, ink_h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
                    let pal = crate::palette::palette(&st);
                    let em = pal.px(crate::palette::Role::RowDesc, d);
                    let want = r.measure(&words, em, 4000.0 * d, pal.weight(crate::palette::Role::RowDesc));
                    assert!(ink_h <= 18.0 * d, "{tag}: one line, not two (ink {ink_h} high)");
                    assert!(ink_w >= want * 0.92 && ink_w <= want + 2.0 * d, "{tag}: the whole words are drawn (ink {ink_w} wide, words {want})");
                    // Never closer than the page's gap to a button.
                    let (ix1, iy0, iy1) = (x1 as f32 + 1.0 - fs, y0 as f32, y1 as f32 + 1.0);
                    for (b, _) in &row.buttons {
                        let across = iy1 > b.y && iy0 < b.y + b.h;
                        if across {
                            assert!(b.x - ix1 >= 12.0 * d - 2.0, "{tag}: {} px from a button beside it", b.x - ix1);
                        } else {
                            assert!(b.y - iy1 >= 8.0 * d - 2.0, "{tag}: {} px above a button under it", b.y - iy1);
                        }
                    }
                    // Where the buttons stand: under the words only when they do not fit beside them.
                    // A ready row stands the way an offered update would need it (see `tio_room`), so the answer moves nothing.
                    if row.stacked {
                        assert!(row.buttons.iter().all(|(b, _)| b.y >= row.status.y + row.status.h), "{tag}: the buttons moved under the words");
                        let (s, dl) = (row.buttons[0].0, row.buttons.last().unwrap().0);
                        assert!(row.more.is_some_and(|m| m.y == s.y), "{tag}: the dots and the button on one line");
                        assert!((dl.x + dl.w) - (row.card.x + row.card.w) <= 0.0 && (row.card.x + row.card.w) - (dl.x + dl.w) <= 12.0 * d, "{tag}: right-aligned");
                        assert_eq!(row.buttons.len(), 1, "{tag}: one text button");
                        let m = row.more.expect("the dots");
                        assert!(s.x - (m.x + m.w) >= 4.0 * d, "{tag}: the dots do not touch the button");
                        assert!(m.x >= row.card.x + 8.0 * d - 1.0, "{tag}: the dots stay inside the card");
                    } else {
                        let first = row.more.or(row.buttons.first().map(|(b, _)| *b)).expect("a button");
                        assert!(row.status.x + row.status.w <= first.x, "{tag}: wide enough, the words are beside the buttons");
                    }
                }
            }
        }
    }
}

/// The "Add-on source" row under the add-on rows: the built-in page, a page the person added, and
/// the question asked once when a page is added. Both looks, both themes, on a phone.
#[test]
fn the_add_on_source_row_and_its_question_in_both_looks_and_themes() {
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
            let builtin = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("source-builtin-{l}-{t}"), &builtin);
            let row = st.addon_source_row().unwrap();
            let last = st.addon_rows().last().unwrap().card;
            assert!(row.card.y >= last.y + last.h, "{l} {t}: the row is under the add-ons");
            assert!(row.card.y + row.card.h <= st.height, "{l} {t}: the row is on the page");
            st.settings.addon_source = "someone/else".into();
            let custom = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("source-custom-{l}-{t}"), &custom);
            let row = st.addon_source_row().unwrap();
            assert_eq!(row.buttons.len(), 1, "one text button; Use built-in is behind the dots");
            let dots = row.more.expect("the dots");
            for b in [row.buttons[0].0, dots] {
                assert!(b.x >= row.card.x && b.x + b.w <= row.card.x + row.card.w && b.y + b.h <= row.card.y + row.card.h, "{l} {t}: a button stays inside the card");
            }
            assert!(dots.x + dots.w <= row.buttons[0].0.x, "the dots and the button do not overlap");
            assert!(diff(&builtin, &custom) > 1000, "{l} {t}: the custom page changes the row");
            st.addons.asking_source = Some("someone/else".into());
            for _ in 0..10 {
                st.advance_motion_ms(100.0);
            }
            let ask = shot(&gl, &mut r, &mut pages, &mut st);
            save(&format!("source-ask-{l}-{t}"), &ask);
            assert!(diff(&custom, &ask) > 5000, "{l} {t}: the question is drawn");
        }
    }
}

/// A phone 320 dp wide: the two buttons of a custom source stand side by side and fit, and the
/// question with a very long page name stays inside its box.
#[test]
fn the_source_row_at_320_dp_and_a_very_long_name_in_both_looks_and_themes() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
            let t = if dark { "dark" } else { "light" };
            let (_db, mut st) = base(dark, look);
            st.width = 640.0;
            st.addons.qualcomm_chip = true;
            st.screen = Screen::Main(MainTab::More);
            st.open_addons();
            st.settings.addon_source = "someone/else".into();
            save(&format!("n320-custom-{l}-{t}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let row = st.addon_source_row().unwrap();
            let (a, b) = (row.more.expect("the dots"), row.buttons[0].0);
            assert!(a.x + a.w <= b.x && a.y == b.y, "{l} {t}: the dots and the button stand side by side, never stacked");
            assert!(row.status.y + row.status.h <= a.y, "{l} {t}: the words are above the buttons");
            assert!(row.card.y + row.card.h <= st.height, "{l} {t}: the row is on the page");
            st.addons.asking_source = Some(format!("{}/{}", "o".repeat(39), "r".repeat(100)));
            for _ in 0..10 {
                st.advance_motion_ms(100.0);
            }
            save(&format!("n320-long-ask-{l}-{t}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let (boxr, _) = st.addon_dialog_rects().unwrap();
            assert!(boxr.x >= 0.0 && boxr.x + boxr.w <= st.width, "{l} {t}: the box is on the screen");
        }
    }
}

/// The source card at 360 dp and 390 dp in both looks: the state words and Change share one line, a long name is cut in its middle and stays inside, and a page added by the user puts both buttons on one line.
#[test]
fn the_source_card_has_the_state_line_and_its_button_on_one_row_at_360_and_390_dp() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for width in [720.0f32, 780.0] {
        for (look, l) in [(Look::Modern, "modern"), (Look::Classic, "classic")] {
            let (_db, mut st) = base(true, look);
            st.width = width;
            st.addons.qualcomm_chip = true;
            st.screen = Screen::Main(MainTab::More);
            st.open_addons();
            let dp = (width / 2.0) as u32;
            let tag = format!("{l} {dp}");
            save(&format!("source-row-builtin-{l}-{dp}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let row = st.addon_source_row().unwrap();
            let [(change, _)] = row.buttons[..] else { panic!("{tag}") };
            assert!(row.status.x + row.status.w <= change.x && row.status.y >= row.card.y + 40.0 * st.density, "{tag}: the words are left of Change on the button's row");
            assert!(row.status.y + row.status.h <= change.y + change.h && row.status.y >= change.y, "{tag}: one row");
            let pal = crate::palette::palette(&st);
            let em = pal.px(crate::palette::Role::RowDesc, st.density);
            let words = crate::addons_draw::middle_cut(&mut r, &st.addon_source_words(), em, row.status.w, pal.weight(crate::palette::Role::RowDesc));
            assert!(r.measure(&words, em, row.status.w * 4.0, pal.weight(crate::palette::Role::RowDesc)) <= row.status.w, "{tag}: the words fit");
            assert_eq!(words, "Built-in", "{tag}: the built-in source says only that, whole");
            st.settings.addon_source = format!("{}/{}", "someone-with-a-long-name", "and-a-very-long-repository-name-too");
            save(&format!("source-row-custom-{l}-{dp}"), &shot(&gl, &mut r, &mut pages, &mut st));
            let row = st.addon_source_row().unwrap();
            let (a, b) = (row.more.expect("the dots"), row.buttons[0].0);
            assert!(a.x + a.w <= b.x && a.y == b.y, "{tag}: the dots and the button on one line");
            assert!(row.card.y + row.card.h <= st.height, "{tag}: on the page");
            let words = crate::addons_draw::middle_cut(&mut r, &st.addon_source_words(), em, row.status.w, pal.weight(crate::palette::Role::RowDesc));
            assert!(words.contains('…') && words.starts_with("someone") && words.ends_with("name-too"), "{tag}: {words}");
        }
    }
}
