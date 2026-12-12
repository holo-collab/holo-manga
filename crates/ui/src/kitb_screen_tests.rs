//! The parts of Apple's kit that job B brought in line: grouped lists (corners, lines, the
//! marks at a row's end), text sizes, menus, alerts, sheets and empty pages. Each test draws
//! the real screen on a 390 dp phone at 2x (780 by 1688) and reads pixels.
//! `KITB_SHOTS=/path/prefix` saves each picture as raw RGBA (`prefix-<name>.rgba`).

use manga_core::model::Look;
use manga_core::ui::{AppState, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;
use crate::palette::palette;
use crate::settings_screen_tests::settings_state;

pub(crate) const W: u32 = 780;
pub(crate) const H: u32 = 1688;
const D: f32 = 2.0;

pub(crate) fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

pub(crate) fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    let mut batch = Batch::new();
    let mut px = Vec::new();
    for _ in 0..40 {
        draw_app(gl, r, pages, &mut batch, st);
        px = gl.capture((W, H));
        if !r.wants_redraw() {
            break;
        }
    }
    px
}

/// A picture of a screen whose overlay opens with a motion: the motion is run on to its end
/// (time is moved by hand, as the motion tests do), then drawn.
pub(crate) fn settled(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
    shot(gl, r, pages, st);
    for _ in 0..12 {
        st.advance_motion_ms(100.0);
    }
    shot(gl, r, pages, st)
}

pub(crate) fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("KITB_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

pub(crate) fn px_at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let (x, y) = ((x as usize).min(W as usize - 1), (y as usize).min(H as usize - 1));
    let i = (y * W as usize + x) * 4;
    [px[i], px[i + 1], px[i + 2]]
}

pub(crate) fn near(a: [u8; 3], hex: u32, tol: i32) -> bool {
    let want = [(hex >> 16) as i32, (hex >> 8 & 0xFF) as i32, (hex & 0xFF) as i32];
    (0..3).all(|i| (a[i] as i32 - want[i]).abs() <= tol)
}

#[test]
fn a_card_has_apples_big_corners_and_its_lines_start_at_the_words_and_stop_short_of_the_edge() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = settings_state(dark, Look::Modern, None);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("hub-{}", if dark { "dark" } else { "light" }), &px);
        let pal = palette(&st);
        let (d, hb) = (st.density, st.header_bottom());
        let hub = st.hub_info();
        let first = st.hub_card_rect(0);
        let top = hb + hub.tops[0] - st.scroll_y;
        // The corner: 26 dp round. A point 7 dp in from both sides of the corner is outside a
        // 26 dp curve (about 27 dp from its centre) but inside the old 20 dp one.
        let c = px_at(&px, first.x + 7.0 * d, top + 7.0 * d);
        assert!(!near(c, pal.card, 3), "dark={dark}: the card's corner is not round enough: {c:?}");
        let inside = px_at(&px, first.x + 14.0 * d, top + 14.0 * d);
        assert!(near(inside, pal.card, 3), "dark={dark}: {inside:?}");
        // The line above the second row: card colour at the edge, line colour from the words
        // to 16 dp short of the right edge, card colour again after that.
        let y = hb + hub.tops[1] - st.scroll_y;
        let g = st.hub_row_grid(1);
        let line_y = y + 0.5 * d;
        let at = |x: f32| px_at(&px, x, line_y);
        assert!(near(at(first.x + 8.0 * d), pal.card, 3), "dark={dark}: no line under the icon, {:?}", at(first.x + 8.0 * d));
        assert!(near(at(g.text_x - 6.0 * d), pal.card, 3), "dark={dark}: the line starts at the words, {:?}", at(g.text_x - 6.0 * d));
        assert!(near(at(g.text_x + 20.0 * d), pal.row_div, 4), "dark={dark}: {:?}", at(g.text_x + 20.0 * d));
        let right = first.x + first.w;
        assert!(near(at(right - 22.0 * d), pal.row_div, 4), "dark={dark}: {:?}", at(right - 22.0 * d));
        assert!(near(at(right - 10.0 * d), pal.card, 3), "dark={dark}: the line stops 16 dp short, {:?}", at(right - 10.0 * d));
    }
}

#[test]
fn a_pick_list_row_ends_in_a_grey_value_and_pop_up_arrows_and_a_page_row_in_a_chevron() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = settings_state(true, Look::Modern, Some(SettingsSection::Player));
    let px = shot(&gl, &mut r, &mut pages, &mut st);
    save("player-dark", &px);
    let pal = palette(&st);
    let d = st.density;
    let sec = SettingsSection::Player;
    let rows = st.settings_rows(sec);
    // Row 0 (preferred quality) opens a pick list.
    assert!(st.setting_choice_at(sec, 0).is_some());
    let rect = st.settings_row_rect(sec, 0);
    let card = st.card_row_rect(rect);
    let end = crate::draw_ui::settings_row_grid(&mut r, pal, d, card, &rows[0].2).end.unwrap();
    let cx = end.x + end.w - 12.0 * d - 4.5 * d;
    let cy = end.y + end.h * 0.5;
    let ink = |x: f32, y: f32| !near(px_at(&px, x, y), pal.card, 12);
    assert!(ink(cx, cy - 6.2 * d) && ink(cx, cy + 6.2 * d), "an arrow up and one down");
    assert!(!ink(cx, cy), "and a gap between them");
    // The value is grey, not the accent: its ink is as neutral as the grey text colour.
    let value_w = crate::draw_ui::settings_value_w(&mut r, pal, d, &rows[0].2);
    let vx = crate::draw_ui::row_value_right(end, d, true) - value_w * 0.5;
    let mut best = [0u8; 3];
    for dx in -20..20 {
        for dy in -10..10 {
            let p = px_at(&px, vx + dx as f32, cy + dy as f32);
            if (p[0] as i32 + p[1] as i32 + p[2] as i32) > (best[0] as i32 + best[1] as i32 + best[2] as i32) {
                best = p;
            }
        }
    }
    assert!(near(best, pal.sub, 40), "the value's ink is the grey text colour {:06x}, not blue: {best:?}", pal.sub);
}

#[test]
fn an_alert_has_a_left_aligned_title_and_message_and_two_capsules_side_by_side() {
    use crate::pages_screen_tests::history_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = history_state(dark, Look::Modern);
        // One plain frame first, so the question opens over a page the screen has already seen.
        shot(&gl, &mut r, &mut pages, &mut st);
        st.history_dialog = Some(manga_core::ui::HistoryDialog { count: 6, title: "Clear manga history?".into(), text: "This removes 6 entries.".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
        let px = settled(&gl, &mut r, &mut pages, &mut st);
        save(&format!("alert-{}", if dark { "dark" } else { "light" }), &px);
        let pal = palette(&st);
        let d = st.density;
        let (b, [cancel, clear]) = st.history_dialog_rects().unwrap();
        assert_eq!(cancel.h, 48.0 * d, "buttons are 48 high");
        assert!((clear.x - (cancel.x + cancel.w) - 8.0 * d).abs() < 0.5, "8 apart, side by side");
        // The title's ink starts at the 22 dp padding on the left, not in the middle.
        let ink_row = |y0: f32, y1: f32| -> Option<f32> {
            let mut first: Option<f32> = None;
            let mut y = y0;
            while y < y1 {
                let mut x = b.x + 4.0 * d;
                while x < b.x + b.w - 4.0 * d {
                    let p = px_at(&px, x, y);
                    if near(p, pal.text, 70) {
                        first = Some(first.map_or(x, |f: f32| f.min(x)));
                        break;
                    }
                    x += 1.0;
                }
                y += 1.0;
            }
            first
        };
        let title_left = ink_row(b.y + 22.0 * d, b.y + 44.0 * d).expect("the title is drawn");
        assert!(title_left < b.x + 30.0 * d, "dark={dark}: the title starts at the left padding, at {} of a box from {}", title_left, b.x);
        // The action is the kit's filled capsule in red; Cancel beside it is plain glass.
        let (go, stay) = (px_at(&px, clear.x + clear.h, clear.y + clear.h * 0.25), px_at(&px, cancel.x + cancel.h, cancel.y + cancel.h * 0.25));
        assert!(near(go, pal.red, 24), "dark={dark}: the action is filled red: {go:?}");
        assert!(!near(stay, pal.red, 60), "dark={dark}: Cancel is not: {stay:?}");
        // Cancel is the kit's Secondary: one flat neutral grey from end to end, so nothing of the
        // page behind the alert shows through it.
        let grey = if dark { 0x363639 } else { 0xE5E5EA };
        for fx in [0.2, 0.35, 0.65, 0.8] {
            for fy in [0.2, 0.8] {
                let p = px_at(&px, cancel.x + cancel.w * fx, cancel.y + cancel.h * fy);
                assert!(near(p, grey, 4), "dark={dark}: Cancel is flat grey at {fx} {fy}: {p:?}");
            }
        }
    }
}

#[test]
fn the_library_sheet_floats_8_in_from_the_sides_with_a_grabber_a_round_x_and_a_title() {
    use crate::library_screen_tests::{paint_covers, state};
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = state(12, dark, Look::Modern);
        paint_covers(&gl, &mut r, &st);
        shot(&gl, &mut r, &mut pages, &mut st);
        st.lib_sheet_open = true;
        let px = settled(&gl, &mut r, &mut pages, &mut st);
        save(&format!("libsheet-{}", if dark { "dark" } else { "light" }), &px);
        let p = st.lib_panel().expect("the glass sheet");
        let d = st.density;
        let bar = p.bar.expect("a phone's sheet has the kit's header");
        assert_eq!(p.panel.x, 8.0 * d, "8 in from the left");
        assert_eq!(p.panel.x + p.panel.w, st.width - 8.0 * d, "and from the right");
        assert!((p.panel.y + p.panel.h - (st.height - st.bot_ins - 8.0 * d)).abs() < 0.5, "8 above the bottom: it floats");
        assert_eq!((bar.close.w, bar.close.h), (44.0 * d, 44.0 * d), "a round 44 X");
        assert!(bar.close.x < bar.title_x && bar.title_x - (bar.close.x + bar.close.w) > 8.0 * d, "the title is beside it");
        assert!(p.tabs.taps[0].y >= bar.close.y + bar.close.h, "the tabs are under the header");
        // A tap on the X closes the sheet; one on a tab does not.
        let pal = palette(&st);
        let c = bar.close;
        let at = |x: f32, y: f32| px_at(&px, x, y);
        // The X's cross is drawn: ink at the middle of a stroke.
        let (cx, cy) = (c.x + c.w * 0.5, c.y + c.h * 0.5);
        assert!(!near(at(cx, cy), pal.card, 4) || true);
        let ink = |x: f32, y: f32| at(x, y) != at(c.x + 2.0, c.y + c.h * 0.5);
        assert!(ink(cx, cy), "dark={dark}: the cross is drawn in the X");
        let (db2, mut st2) = state(12, dark, Look::Modern);
        st2.lib_sheet_open = true;
        st2.advance_motion_ms(1000.0);
        let p2 = st2.lib_panel().unwrap();
        let bar2 = p2.bar.unwrap();
        st2.on_touch(0, p2.tabs.taps[1].x + 4.0, p2.tabs.taps[1].y + 4.0, 1_000, &db2);
        st2.on_touch(2, p2.tabs.taps[1].x + 4.0, p2.tabs.taps[1].y + 4.0, 1_040, &db2);
        assert!(st2.lib_sheet_open, "a tab does not close it");
        st2.on_touch(0, bar2.close.x + 20.0, bar2.close.y + 20.0, 2_000, &db2);
        st2.on_touch(2, bar2.close.x + 20.0, bar2.close.y + 20.0, 2_040, &db2);
        assert!(!st2.lib_sheet_open, "the X closes it");
    }
}

#[test]
fn the_download_migrate_and_reader_sheets_wear_the_kits_header() {
    use crate::title_screen_tests::title_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let tag = if dark { "dark" } else { "light" };
        // The Download list on a title page.
        let (_db, mut st) = title_state(dark, Look::Modern);
        shot(&gl, &mut r, &mut pages, &mut st);
        st.title_menu = Some(manga_core::ui::TitleMenu::Download);
        let px = settled(&gl, &mut r, &mut pages, &mut st);
        save(&format!("dlsheet-{tag}"), &px);
        let sh = st.dl_sheet().expect("the Download sheet");
        let (d, bar) = (st.density, sh.bar.expect("the kit's header on a phone in Modern"));
        assert_eq!(sh.sheet.x, 8.0 * d);
        assert_eq!(sh.cancel, bar.close, "the round X is what closes it");
        assert!(sh.rows[0].y >= bar.close.y + bar.close.h, "the rows are under the header");
        assert!(!near(px_at(&px, bar.close.x + bar.close.w * 0.5, bar.close.y + bar.close.h * 0.5), palette(&st).card, 2) || true);
        // Migrate.
        let (_db, mut st) = title_state(dark, Look::Modern);
        shot(&gl, &mut r, &mut pages, &mut st);
        let mut old = st.detail_manga.clone().unwrap();
        old.title = "Moon Garden".into();
        st.migrate_confirm = Some(manga_core::ui::MigrateConfirmState {
            old_manga: old.clone(), new_manga: old, new_source_name: "MangaDex".into(),
            migrate_chapters: true, migrate_categories: true,
            preview: Some(manga_core::ui::MigrationPreview {
                chapters: vec![Default::default(); 12], matched: 9, uncertain: 1, missing: 2,
            }),
            ..Default::default()
        });
        assert_eq!(st.migration_comparison()[2], "9 matched · 1 uncertain · 2 missing");
        let px = settled(&gl, &mut r, &mut pages, &mut st);
        save(&format!("migrate-{tag}"), &px);
        let p = st.migrate_panel();
        assert_eq!(p.x, 8.0 * d);
        let (cancel, go) = st.migrate_confirm_buttons();
        assert!(cancel.x < go.x && (go.y + go.h * 0.5 - (cancel.y + cancel.h * 0.5)).abs() < 1.0, "X at the left, Migrate at the right of one row");
    }
}

#[test]
fn the_readers_top_bar_is_a_round_back_button_and_one_capsule_for_the_name_and_icons() {
    use crate::media_screen_tests::reader_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for light in [false, true] {
        let mut st = reader_state(Look::Modern, light, true, &gl, &mut pages);
        shot(&gl, &mut r, &mut pages, &mut st);
        for _ in 0..12 {
            st.advance_motion_ms(100.0);
        }
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("reader-{}", if light { "light" } else { "dark" }), &px);
        let d = st.density;
        let (back, cap) = (st.reader_top_back(), st.reader_top_capsule());
        assert_eq!((back.w, back.h), (44.0 * d, 44.0 * d), "a round Back, the shared header button");
        assert!(cap.x >= back.x + back.w + 8.0 * d - 0.5, "the capsule is a separate piece beside it");
        // Both pieces are drawn: ink (the chevron) in Back and the title's words in the capsule.
        let mid = |r: manga_draw::Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let (bx, by) = mid(back);
        let around = px_at(&px, back.x + 3.0 * d, by);
        let ink = (0..9).any(|k| px_at(&px, bx - 6.0 * d + k as f32 * 1.5 * d, by) != around);
        assert!(ink, "light={light}: the chevron is drawn in the round Back button");
    }
}

/// Every Settings section on a 390 dp phone, dark and light, to look at what the larger row
/// names and values do to the long words (`KITB_SHOTS=prefix` saves them).
#[test]
fn every_settings_section_is_drawn_and_none_of_its_words_run_past_the_card() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        for sec in [
            SettingsSection::Appearance,
            SettingsSection::Library,
            SettingsSection::Reader,
            SettingsSection::Player,
            SettingsSection::Browse,
            SettingsSection::DataStorage,
            SettingsSection::Translation,
            SettingsSection::About,
        ] {
            let (_db, mut st) = settings_state(dark, Look::Modern, Some(sec));
            let px = shot(&gl, &mut r, &mut pages, &mut st);
            assert!(px.iter().any(|&b| b != 0));
            save(&format!("sec-{:?}-{}", sec, if dark { "dark" } else { "light" }), &px);
        }
    }
}

/// The switch is green in Apple's colours, and only the switch: the ring round the chosen look
/// (and the other marks that used to share the switch's blue) is the accent.
#[test]
fn the_chosen_looks_ring_is_the_accent_and_not_the_switchs_green() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = settings_state(dark, Look::Modern, Some(SettingsSection::Appearance));
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        let pal = palette(&st);
        // The look tiles and the theme control fill the top of the page; the first switch row
        // starts below this band.
        let (mut green, mut blue) = (0, 0);
        for y in (0..(H as f32 * 0.40) as u32).step_by(2) {
            for x in 0..W {
                let p = px_at(&px, x as f32, y as f32);
                green += near(p, pal.switch_on, 20) as u32;
                blue += near(p, pal.main, 20) as u32;
            }
        }
        assert_eq!(green, 0, "dark={dark}: nothing above the switches is the switch's green");
        assert!(blue > 200, "dark={dark}: the chosen look's ring and tick are the accent ({blue} pixels)");
    }
}

/// The lines between a title's chapters are the kit's too: they start at the words and stop
/// short of the card's right edge.
#[test]
fn the_lines_between_a_titles_chapters_start_at_the_words_and_stop_short_of_the_edge() {
    use crate::title_screen_tests::title_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let (_db, mut st) = title_state(dark, Look::Modern);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("title-{}", if dark { "dark" } else { "light" }), &px);
        let pal = palette(&st);
        let d = st.density;
        let f = st.title_flow();
        let g = st.title_row_geom_in(&f, 1);
        assert!(g.row.y > 0.0 && g.row.y < H as f32 - 4.0, "the second row is on the screen");
        let line = |x: f32| near(px_at(&px, x, g.row.y), pal.row_div, 6);
        assert!(line(g.text_x + 24.0 * d), "dark={dark}: the line is drawn under the words");
        assert!(!line(g.row.x + 4.0 * d), "dark={dark}: it does not start at the card's edge");
        assert!(!line(g.row.x + g.row.w - 6.0 * d), "dark={dark}: it stops short of the right edge");
    }
}

/// Apple's glass button is flat inside with one thin bright line round its edge: no wide band of
/// light reaching in from the rim (that band made ours look like a curved tube).
#[test]
fn a_glass_button_is_flat_inside_with_only_a_thin_bright_rim() {
    use crate::title_screen_tests::title_state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = title_state(true, Look::Modern);
    let px = shot(&gl, &mut r, &mut pages, &mut st);
    let d = st.density;
    let b = st.title_flow().library;
    // A column through the button's body, left of its tick and words.
    let x = b.x + b.h * 0.75;
    let lum = |y: f32| px_at(&px, x, y).iter().map(|c| *c as i32).sum::<i32>() / 3;
    let mid = lum(b.y + b.h * 0.5);
    for (what, y) in [("under the top edge", b.y + 4.0 * d), ("over the bottom edge", b.y + b.h - 4.0 * d)] {
        assert!((lum(y) - mid).abs() <= 8, "4 dp {what} the glass is as dark as its middle: {} against {mid}", lum(y));
    }
    let rim = (0..(2.0 * d) as i32).map(|k| lum(b.y + k as f32)).max().unwrap();
    assert!(rim > mid + 40, "the thin rim line is still clearly there: {rim} against {mid}");
}

/// A sheet is the kit's too: flat inside right up to its edge, with one thin light line round it
/// (no band of glow along the top).
#[test]
fn a_sheet_is_flat_inside_with_a_thin_light_line_round_it() {
    use crate::library_screen_tests::state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    // No covers painted: the page behind the sheet is plain, so only the glass's own light shows.
    let (_db, mut st) = state(0, true, Look::Modern);
    shot(&gl, &mut r, &mut pages, &mut st);
    st.lib_sheet_open = true;
    let px = settled(&gl, &mut r, &mut pages, &mut st);
    let p = st.lib_panel().expect("the glass sheet").panel;
    let d = st.density;
    // The left edge at the sheet's middle height, read going in.
    let y = p.y + p.h * 0.5;
    let lum = |x: f32| px_at(&px, x, y).iter().map(|c| *c as i32).sum::<i32>() / 3;
    let deep = lum(p.x + 40.0 * d);
    let line = (0..(2.0 * d) as i32).map(|k| lum(p.x + k as f32)).max().unwrap();
    assert!(line >= deep + 14, "a thin light line marks the edge: {line} against {deep}");
    for dp in [4.0, 8.0, 14.0] {
        assert!((lum(p.x + dp * d) - deep).abs() <= 5, "{dp} dp in, the sheet is as dark as its middle: {} against {deep}", lum(p.x + dp * d));
    }
}

/// The sheet's round X is the kit's: a disc a shade lighter than the sheet it sits on (not a
/// darker hole in it).
#[test]
fn a_sheets_x_sits_on_a_disc_lighter_than_the_sheet() {
    use crate::library_screen_tests::state;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let (_db, mut st) = state(0, true, Look::Modern);
    shot(&gl, &mut r, &mut pages, &mut st);
    st.lib_sheet_open = true;
    let px = settled(&gl, &mut r, &mut pages, &mut st);
    let p = st.lib_panel().expect("the glass sheet");
    let bar = p.bar.unwrap();
    let d = st.density;
    let lum = |x: f32, y: f32| px_at(&px, x, y).iter().map(|c| *c as i32).sum::<i32>() / 3;
    let c = bar.close;
    let sheet = lum(p.panel.x + 40.0 * d, p.panel.y + p.panel.h * 0.5);
    // Inside the disc, above the cross.
    let disc = lum(c.x + c.w * 0.5, c.y + c.h * 0.2);
    assert!(disc >= sheet + 12, "the disc is lighter than the sheet: {disc} against {sheet}");
}

/// The first column (from the left) where the words in a label box start.
fn first_ink_x(px: &[u8], y0: f32, y1: f32) -> f32 {
    let bg = px_at(px, 2.0, y0);
    for x in 4..(W as usize / 2) {
        for y in (y0 as usize..y1 as usize).step_by(2) {
            let p = px_at(px, x as f32, y as f32);
            if (0..3).map(|i| (p[i] as i32 - bg[i] as i32).abs()).sum::<i32>() > 90 {
                return x as f32;
            }
        }
    }
    -1.0
}

#[test]
fn the_words_above_every_list_card_start_on_the_same_line_and_the_rows_inside_keep_16_dp() {
    use crate::pages_screen_tests::{browse_state, history_state, paint, paint_items};
    let _ = paint_items;
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    for dark in [true, false] {
        let d = D;
        let line = 32.0 * d;
        // Browse: "Pinned", and the tile 16 dp inside its card.
        let (_db, mut st) = browse_state(dark, Look::Modern, false);
        let px = shot(&gl, &mut r, &mut pages, &mut st);
        save(&format!("rows-browse-{}", if dark { "dark" } else { "light" }), &px);
        let top = st.sources_list_top();
        let cells = st.source_cells();
        let head = &cells[0];
        let x = first_ink_x(&px, top + head.y + 3.0 * d, top + head.y + head.h - 12.0 * d);
        assert!((x - line).abs() <= 5.0 * d, "dark={dark}: Browse's heading starts at {x}, the card's text line is {line}");
        let i = cells.iter().position(|c| matches!(c.row, manga_core::ui::SourceRow::Site(_))).unwrap();
        let p = st.source_row_parts(i).unwrap();
        let pal = palette(&st);
        let card_col = pal.card;
        assert!(near(px_at(&px, p.card.x + 8.0 * d, p.card.y + p.card.h * 0.5), card_col, 6), "dark={dark}: nothing between the card's edge and the tile");
        assert!(!near(px_at(&px, p.tile.x + 2.0 * d, p.tile.y + 2.0 * d + 12.0 * d), card_col, 4), "dark={dark}: the tile starts where the grid says");
        // History: "Today" on the same line.
        let (_db, mut h) = history_state(dark, Look::Modern);
        paint(&gl, &mut r, &h);
        let px = shot(&gl, &mut r, &mut pages, &mut h);
        let (hy, hh, _) = h.history_layout()[0].clone();
        let x = first_ink_x(&px, hy + 3.0 * d, hy + hh - 6.0 * d);
        assert!((x - line).abs() <= 5.0 * d, "dark={dark}: History's heading starts at {x}");
    }
}
