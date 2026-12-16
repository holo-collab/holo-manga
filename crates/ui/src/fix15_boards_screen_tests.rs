//! The pages and boxes touched by the last hands-on check, drawn by the real screen code at a
//! 360 dp phone and a computer window in Modern dark, Modern light and Classic. With
//! `FIX15_SHOTS=/dir` each picture is saved as raw RGBA (`dir/<name>-<w>x<h>.rgba`) for the
//! before and after boards.
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu fix15_boards`.

use manga_core::addons::Addon;
use manga_core::db::MangaDb;
use manga_core::model::{Look, ThemeMode};
use manga_core::ui::modal_samples::{modal_sample, sample_extensions, SampleSetup};
use manga_core::ui::{AppState, MainTab, ModalKind, Screen, SettingsSection, SetupPage};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

/// (tag, look, dark)
pub(crate) const VARIANTS: [(&str, Look, bool); 3] = [("mdark", Look::Modern, true), ("mlight", Look::Modern, false), ("classic", Look::Classic, true)];
/// (tag, width px, height px, density, desktop)
pub(crate) const SIZES: [(&str, f32, f32, f32, bool); 2] = [("phone", 720.0, 1560.0, 2.0, false), ("desk", 1280.0, 733.0, 1.0, true)];

pub(crate) fn setup(size: (&str, f32, f32, f32, bool), look: Look) -> SampleSetup {
    SampleSetup { look, frosted: true, width: size.1, height: size.2, density: size.3, desktop: size.4 }
}

pub(crate) fn themed(mut st: AppState, dark: bool, size: (&str, f32, f32, f32, bool)) -> AppState {
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if size.4 {
        st.set_window_width(size.1);
    }
    st.fit_frame();
    st
}

/// The ordinary page state of the sample: nothing open.
pub(crate) fn blank(size: (&str, f32, f32, f32, bool), look: Look, dark: bool) -> (MangaDb, AppState) {
    let (db, mut st) = modal_sample(ModalKind::ExtMenu, setup(size, look));
    st.close_modals_for_sample();
    st.settings.select_tip_seen = true;
    (db, themed(st, dark, size))
}

pub(crate) fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> (Vec<u8>, (u32, u32)) {
    let size = (st.window_w().max(st.width) as u32, st.height as u32);
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..30 {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture(size);
        if !r.wants_redraw() && !st.spinner_drawn {
            break;
        }
    }
    (px, size)
}

pub(crate) fn save(name: &str, px: &[u8], size: (u32, u32)) {
    assert!(px.iter().any(|&b| b != 0), "{name} drew nothing");
    if let Ok(dir) = std::env::var("FIX15_SHOTS") {
        std::fs::write(format!("{dir}/{name}-{}x{}.rgba", size.0, size.1), px).unwrap();
    }
}

fn snap(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, name: &str, st: &mut AppState) {
    let (px, size) = shot(gl, r, pages, st);
    save(name, &px, size);
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

#[test]
fn board_none_installed_card() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark) in VARIANTS {
            let (_db, mut st) = blank(size, look, dark);
            st.repo_extensions = sample_extensions().into_iter().map(|mut e| { e.installed_code = 0; e }).collect();
            st.ext_lang_filter = "INST".into();
            st.screen = Screen::Main(MainTab::Browse);
            st.browse_subtab = manga_core::ui::BrowseSubTab::Extensions;
            snap(&gl, &mut r, &mut pages, &format!("f4-none-{}-{v}", size.0), &mut st);
        }
    }
}

fn error_player(size: (&str, f32, f32, f32, bool), look: Look, dark: bool, big: bool) -> (MangaDb, AppState) {
    // Big-screen mode is a computer's mode with its own density (the window's height over 800).
    let s = if big { manga_core::ui::big_samples::big_setup(size.1, size.2) } else { setup(size, look) };
    let (db, mut st) = modal_sample(ModalKind::PlayerPanel, SampleSetup { look: if big { Look::Classic } else { look }, ..s });
    st.close_modals_for_sample();
    st = themed(st, dark, size);
    let p = st.player.as_mut().unwrap();
    p.drawer_open = false;
    p.loading = false;
    p.playing = false;
    p.osd_visible = true;
    p.osd_until = u64::MAX / 2;
    p.error = Some("This computer's video player can't show this video's format.".into());
    if big {
        st.settings.big_screen = true;
        st.big.on = true;
    }
    st.fit_frame();
    (db, st)
}

#[test]
fn board_player_error() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark) in VARIANTS {
            let (_db, mut st) = error_player(size, look, dark, false);
            snap(&gl, &mut r, &mut pages, &format!("f5-error-{}-{v}", size.0), &mut st);
        }
        let (_db, mut st) = error_player(size, Look::Modern, true, true);
        snap(&gl, &mut r, &mut pages, &format!("f5-error-{}-big", size.0), &mut st);
    }
}

/// The card for a stream that never answers: the plain sentence, Try again, and the way back showing.
#[test]
fn board_slow_source() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        let (_db, mut st) = error_player(size, Look::Modern, true, false);
        st.player.as_mut().unwrap().error = Some("The site stopped answering this video".to_string());
        let (px, dims) = shot(&gl, &mut r, &mut pages, &mut st);
        assert_eq!(st.player_error_words().0, "The site stopped answering this video");
        assert!(st.player_osd_visible(), "the way back shows with the card");
        save(&format!("n4-slow-{}", size.0), &px, dims);
    }
}

#[test]
fn board_sentences() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark) in VARIANTS {
            // The remove-extension alert.
            let (_db, st) = modal_sample(ModalKind::ExtRemove, setup(size, look));
            let mut st = themed(st, dark, size);
            snap(&gl, &mut r, &mut pages, &format!("f6-remove-{}-{v}", size.0), &mut st);
            // Settings > Translation > AI service.
            let (_db, mut st) = blank(size, look, dark);
            st.screen = Screen::SettingsSub(SettingsSection::AiService);
            snap(&gl, &mut r, &mut pages, &format!("f6-ai-{}-{v}", size.0), &mut st);
            // Settings > Appearance (the big-screen row is a computer's).
            let (_db, mut st) = blank(size, look, dark);
            st.screen = Screen::SettingsSub(SettingsSection::Appearance);
            snap(&gl, &mut r, &mut pages, &format!("f6-appearance-{}-{v}", size.0), &mut st);
            // The guide, step 2.
            let (db, mut st) = crate::setup_screen_tests::guide(dark, look, SetupPage::Storage);
            let (w, h, d, desk) = (size.1, size.2, size.3, size.4);
            st.density = d;
            st.width = w;
            st.height = h;
            st.desktop = desk;
            st.top_ins = if desk { 0.0 } else { 24.0 * d };
            let _ = db;
            snap(&gl, &mut r, &mut pages, &format!("f6-guide2-{}-{v}", size.0), &mut st);
            // The reader's first-time guide.
            let mut st = crate::media_screen_tests::reader_state(look, !dark, true, &gl, &mut pages);
            st.width = size.1 * 2.0 / size.3;
            st.height = size.2 * 2.0 / size.3;
            st.desktop = size.4;
            st.fit_frame();
            st.settings.reader_hint_seen = false;
            st.reader.as_mut().unwrap().hint = true;
            st.reader.as_mut().unwrap().hud_visible = false;
            snap(&gl, &mut r, &mut pages, &format!("f6-reader-{}-{v}", size.0), &mut st);
        }
    }
}

/// The rows of ink (pixels unlike the card's colour) in `x0..x1` of `y0..y1`: first and last.
fn ink_rows(px: &[u8], w: u32, x0: u32, x1: u32, y0: u32, y1: u32) -> Option<(u32, u32)> {
    let at = |x: u32, y: u32| [px[((y * w + x) * 4) as usize], px[((y * w + x) * 4) as usize + 1], px[((y * w + x) * 4) as usize + 2]];
    let bg = at(x1 + 6, y0 + 2);
    let differs = |a: [u8; 3]| a.iter().zip(bg).any(|(p, q)| (*p as i32 - q as i32).abs() > 40);
    let rows: Vec<u32> = (y0..y1).filter(|&y| (x0..x1).any(|x| differs(at(x, y)))).collect();
    Some((*rows.first()?, *rows.last()?))
}

#[test]
fn a_summary_card_with_one_line_has_it_centred() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark) in VARIANTS {
            let (_db, mut st) = blank(size, look, dark);
            st.repo_extensions = sample_extensions().into_iter().map(|mut e| { e.installed_code = 0; e }).collect();
            st.ext_lang_filter = "INST".into();
            st.screen = Screen::Main(MainTab::Browse);
            st.browse_subtab = manga_core::ui::BrowseSubTab::Extensions;
            let (px, (w, _h)) = shot(&gl, &mut r, &mut pages, &mut st);
            let d = st.density;
            let (y, h, _) = st.ext_top_rows().into_iter().find(|(_, _, row)| *row == manga_core::ui::ExtRow::Summary).expect("the summary row");
            let top = st.ext_body_top() + y - st.scroll_y;
            let x0 = st.frame_shift() + st.content_left() + 80.0 * d;
            let (a, b) = ink_rows(&px, w, x0 as u32, (x0 + 60.0 * d) as u32, top as u32 + 2, (top + h) as u32 - 2).expect("the words are drawn");
            let (above, below) = (a as f32 - top, top + h - b as f32);
            assert!((above - below).abs() <= 3.0 * d, "{v} {}: words {above}px under the top edge and {below}px over the bottom", size.0);
        }
    }
}

/// The reason on the player's error card is read in full: it wraps inside the card, the card
/// grows with it, and the button stays under the words.
#[test]
fn the_player_error_reason_wraps_and_the_card_grows_to_hold_it() {
    use manga_platform::fonts::Weight;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark, big) in [("mdark", Look::Modern, true, false), ("mlight", Look::Modern, false, false), ("classic", Look::Classic, true, false), ("big", Look::Classic, true, true)] {
            let (_db, mut st) = error_player(size, look, dark, big);
            let _ = shot(&gl, &mut r, &mut pages, &mut st);
            let d = st.density;
            let (card, button, pad) = (st.player_error_rect(), st.player_error_button_rect(), st.player_error_pad());
            let reason = "This computer's video player can't show this video's format.";
            let full = r.measure(reason, 12.5 * d, 100_000.0, Weight::Regular);
            let need = (full / (card.w - 2.0 * pad)).ceil().max(1.0);
            assert!(need >= 2.0 || big, "{} {v}: the sample reason is meant to be longer than one line", size.0);
            assert!(card.h >= (140.0 + 17.0 * (need - 1.0)) * d - 0.5, "{} {v}: {need} lines of reason but the card is {} dp high", size.0, card.h / d);
            // The last line ends above the button, and the card is on the screen.
            let last_line_bottom = card.y + pad + (38.0 + 17.0 * (need - 1.0) + 4.0) * d;
            assert!(last_line_bottom <= button.y, "{} {v}: the words run into the button", size.0);
            assert!(card.y >= 0.0 && card.y + card.h <= st.height, "{} {v}: inside the window", size.0);
            assert!(button.y + button.h <= card.y + card.h - pad + 0.5, "{} {v}: the button is inside the card", size.0);
        }
    }
}

fn with_runs(st: &mut AppState) {
    let run = |id: i64, title: &str, ch: &str, status: &str| manga_core::model::TranslateRun { id, chapter_id: id, manga_id: id, manga_title: title.into(), chapter_name: ch.into(), status: status.into(), created_ms: 1_720_000_000_000, ..Default::default() };
    st.translate_runs = vec![run(1, "Frieren", "Chapter 106", "done"), run(2, "Dandadan", "Chapter 171", "running"), run(3, "Blue Lock", "Chapter 290", "waiting")];
    st.translate_runs_checked = true;
}

#[test]
fn board_more_pages_with_the_bar() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let size = SIZES[0];
    for (v, look, dark) in VARIANTS {
        for (name, screen) in [("categories", Screen::Categories), ("queue", Screen::Translations), ("queue-runs", Screen::Translations), ("downloads", Screen::Downloads)] {
            let (_db, mut st) = blank(size, look, dark);
            st.screen = Screen::Main(MainTab::More);
            st.categories = vec![manga_core::model::Category { id: 1, name: "Reading".into(), sort_order: 0 }, manga_core::model::Category { id: 2, name: "Waiting".into(), sort_order: 1 }];
            if name == "queue-runs" {
                with_runs(&mut st);
            }
            st.push_screen(screen);
            snap(&gl, &mut r, &mut pages, &format!("f7-{name}-{}-{v}", size.0), &mut st);
        }
    }
}

#[test]
fn board_addons() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for size in SIZES {
        for (v, look, dark) in VARIANTS {
            let (_db, mut st) = blank(size, look, dark);
            st.screen = Screen::Main(MainTab::More);
            st.open_addons();
            st.on_torrentio_present(true);
            st.addons.disk.insert(Addon::Torrentio, 12_000_000);
            snap(&gl, &mut r, &mut pages, &format!("f8-addons-{}-{v}", size.0), &mut st);
            // The card's three dots opened.
            let dots = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).and_then(|r| r.more).expect("the dots");
            st.open_addon_menu(manga_core::addons::AddonMenuOwner::Row(Addon::Torrentio), dots);
            for _ in 0..4 {
                let _ = shot(&gl, &mut r, &mut pages, &mut st);
            }
            snap(&gl, &mut r, &mut pages, &format!("f8-menu-{}-{v}", size.0), &mut st);
            st.cover_menu = None;
            // The same with an update offered (the row's extra button).
            st.addons.tio_update.offer = Some("9.9.9".to_string());
            snap(&gl, &mut r, &mut pages, &format!("f8-addons-update-{}-{v}", size.0), &mut st);
        }
    }
}

/// The bar is drawn on every page the More list opens, not only allowed by the layout: its
/// place holds more than one colour (its tab words and icons).
#[test]
fn the_bar_is_drawn_on_every_page_under_more() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let size = SIZES[0];
    for (v, look, dark) in VARIANTS {
        for screen in [Screen::Downloads, Screen::Addons, Screen::Categories, Screen::Translations] {
            let (_db, mut st) = blank(size, look, dark);
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(screen.clone());
            let (px, (w, _)) = shot(&gl, &mut r, &mut pages, &mut st);
            let bar = st.nav_bar_rect();
            let mut colours = std::collections::HashSet::new();
            for y in (bar.y as u32 + 4)..((bar.y + bar.h) as u32 - 4) {
                for x in (bar.x as u32 + 4)..((bar.x + bar.w) as u32 - 4) {
                    let i = ((y * w + x) * 4) as usize;
                    colours.insert([px[i] / 16, px[i + 1] / 16, px[i + 2] / 16]);
                }
            }
            assert!(colours.len() >= 4, "{v} {screen:?}: the bar's place is empty ({} colours)", colours.len());
        }
    }
}

/// A long list on a page with the bar scrolls up until its last row is clear of the bar.
#[test]
fn long_lists_under_more_scroll_clear_of_the_bar() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let size = SIZES[0];
    for (v, look, dark) in VARIANTS {
        let (_db, mut st) = blank(size, look, dark);
        st.screen = Screen::Main(MainTab::More);
        st.categories = (0..40).map(|i| manga_core::model::Category { id: i + 1, name: format!("Category {i}"), sort_order: i as i32 }).collect();
        st.push_screen(Screen::Categories);
        let _ = shot(&gl, &mut r, &mut pages, &mut st);
        let d = st.density;
        let need = st.deep_total_h(st.categories.len(), manga_core::ui::glass_parts::ROW_MIN_ONE_DP * d) - (st.page_bottom() - st.header_bottom());
        assert!(st.max_scroll >= need - 0.5, "{v} categories: the list can be scrolled {} px, to clear the bar it needs {need}", st.max_scroll);

        let (_db, mut st) = blank(size, look, dark);
        st.screen = Screen::Main(MainTab::More);
        let run = |id: i64| manga_core::model::TranslateRun { id, chapter_id: id, manga_id: id, manga_title: format!("Title {id}"), chapter_name: "Chapter 1".into(), status: "done".into(), created_ms: 1_720_000_000_000, ..Default::default() };
        st.translate_runs = (1..=40).map(run).collect();
        st.translate_runs_checked = true;
        st.push_screen(Screen::Translations);
        let _ = shot(&gl, &mut r, &mut pages, &mut st);
        st.scroll_y = st.max_scroll;
        let last = st.tl_run_rect(39);
        assert!(last.y + last.h <= st.page_bottom() + 0.5, "{v} queue: the last row ends {} px under the top of the bar", last.y + last.h - st.page_bottom());
    }
}

/// The Manga | Anime switch is in the same place on every tab of a computer's window, whatever
/// the width of the tab's name.
#[test]
fn the_media_switch_stands_in_one_place_on_all_four_tabs() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for (wname, w) in [("1280", 1280.0f32), ("1920", 1920.0)] {
        for dark in [true, false] {
            let size = ("desk", w, 800.0, 1.0, true);
            let mut xs = Vec::new();
            for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse] {
                let (_db, mut st) = blank(size, Look::Modern, dark);
                st.screen = Screen::Main(tab);
                st.browse_subtab = manga_core::ui::BrowseSubTab::Sources;
                let (px, size_px) = shot(&gl, &mut r, &mut pages, &mut st);
                if dark {
                    save(&format!("f9-switch-{wname}-{}", tab.label().to_lowercase()), &px, size_px);
                }
                xs.push((tab.label(), st.media_switch_rect().x));
            }
            assert!(xs.windows(2).all(|p| (p[0].1 - p[1].1).abs() < 0.5), "{wname} dark {dark}: the switch's left edge by tab: {xs:?}");
        }
    }
}
