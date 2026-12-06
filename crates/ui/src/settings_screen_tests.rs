//! More, Settings, Appearance and Downloads drawn by the real screen code on a 390 dp wide
//! page at 2x (780 by 1688, the size of the mockup boards):
//! `VK_DRIVER_FILES=... cargo test -p manga-ui --features wgpu settings_screen`. With
//! `SETTINGS_SHOTS=/path/prefix` each state is saved as raw RGBA (`prefix-<name>.rgba`) for a
//! side-by-side look against its board.

use manga_core::db::MangaDb;
use manga_core::model::{Category, ChapterItem, Look, MangaItem, ThemeMode};
use manga_core::ui::{AppState, DlState, DownloadJob, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

const D: f32 = 2.0;
const W: u32 = 780;
const H: u32 = 1688;
const COLS: [(u32, u32, u32); 4] = [(0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x2F5F6F, 0x24495A, 0x6FA8B8)];

fn cover_pixels(i: usize) -> Vec<u8> {
    let (w, h) = (256usize, 256usize);
    let (base, band, block) = COLS[i % COLS.len()];
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_block = x >= w * 9 / 100 && x < w * 91 / 100 && y >= h * 9 / 100 && y < h * 43 / 100;
            let c = if in_block { block } else if y >= h * 65 / 100 { band } else { base };
            px[(y * w + x) * 4..][..4].copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    px
}

pub(crate) fn base(dark: bool, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W as f32;
    st.height = H as f32;
    st.top_ins = 49.0 * D;
    st.bot_ins = 0.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    st.cmds.clear();
    (db, st)
}

fn shot(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<u8> {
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

fn save(name: &str, px: &[u8]) {
    if let Ok(prefix) = std::env::var("SETTINGS_SHOTS") {
        std::fs::write(format!("{prefix}-{name}.rgba"), px).unwrap();
    }
}

/// The board's More: 386 manga and 2 anime, Incognito on, a locked private library, four
/// categories, two downloading, nothing waiting to translate.
pub(crate) fn more_state(dark: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    st.library = vec![MangaItem::default(); 386];
    st.other_side_count = 2;
    st.settings.incognito_mode = true;
    st.private_vault_exists = true;
    st.categories = (1..=4).map(|i| Category { id: i, name: format!("C{i}"), sort_order: i as i32 }).collect();
    for n in [106, 171] {
        st.download_jobs.push(job("X", n, DlState::Running));
    }
    st.screen = Screen::Main(MainTab::More);
    (db, st)
}

fn job(title: &str, n: i32, state: DlState) -> DownloadJob {
    DownloadJob {
        manga: MangaItem { id: n as i64, source_id: 1, url: format!("/m{n}"), title: title.into(), ..Default::default() },
        chapter: ChapterItem { id: n as i64, url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() },
        state,
    }
}

pub(crate) fn settings_state(dark: bool, look: Look, sec: Option<SettingsSection>) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(match sec {
        Some(s) => Screen::SettingsSub(s),
        None => Screen::Settings,
    });
    (db, st)
}

/// The board's Downloads: two running, two that did not finish, two waiting.
pub(crate) fn downloads_state(dark: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = base(dark, look);
    let rows: [(&str, i32, DlState); 6] = [
        ("Frieren: Beyond Journey's End", 106, DlState::Running),
        ("Dandadan", 171, DlState::Running),
        ("Frieren: Beyond Journey's End", 104, DlState::Failed("The site didn't answer after three tries".into())),
        ("Sakamoto Days", 201, DlState::Failed("Out of space".into())),
        ("Dandadan", 172, DlState::Running),
        ("Chainsaw Man", 191, DlState::Running),
    ];
    for (t, n, s) in rows {
        st.download_jobs.push(job(t, n, s));
    }
    st.downloading_chapters.insert(106, (14, 22));
    st.downloading_chapters.insert(171, (4, 24));
    st.screen = Screen::Downloads;
    (db, st)
}

pub(crate) fn paint_jobs(gl: &Gl, r: &mut Renderer, st: &AppState) {
    for j in &st.download_jobs {
        r.icon(gl, &j.manga.cover_key(), &cover_pixels(j.manga.title.len()), 256, 256);
    }
}

#[test]
fn the_settings_pages_in_each_of_the_boards_states() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    for dark in [true, false] {
        let s = if dark { "dark" } else { "light" };
        let (_db, mut m) = more_state(dark, Look::Modern);
        save(&format!("more-{s}"), &shot(&gl, &mut r, &mut pages, &mut m));
        let (_db, mut h) = settings_state(dark, Look::Modern, None);
        save(&format!("settings-{s}"), &shot(&gl, &mut r, &mut pages, &mut h));
        let (_db, mut a) = settings_state(dark, Look::Modern, Some(SettingsSection::Appearance));
        a.settings.theme_mode = ThemeMode::System;
        save(&format!("appearance-{s}"), &shot(&gl, &mut r, &mut pages, &mut a));
        let (_db, mut dl) = downloads_state(dark, Look::Modern);
        paint_jobs(&gl, &mut r, &dl);
        save(&format!("downloads-{s}"), &shot(&gl, &mut r, &mut pages, &mut dl));
        dl.download_jobs.clear();
        save(&format!("downloads-empty-{s}"), &shot(&gl, &mut r, &mut pages, &mut dl));
    }
    let (_db, mut m) = more_state(true, Look::Classic);
    save("more-classic", &shot(&gl, &mut r, &mut pages, &mut m));
    let (_db, mut h) = settings_state(true, Look::Classic, None);
    save("settings-classic", &shot(&gl, &mut r, &mut pages, &mut h));
    let (_db, mut a) = settings_state(true, Look::Classic, Some(SettingsSection::Appearance));
    save("appearance-classic", &shot(&gl, &mut r, &mut pages, &mut a));
    let (_db, mut dl) = downloads_state(true, Look::Classic);
    paint_jobs(&gl, &mut r, &dl);
    save("downloads-classic", &shot(&gl, &mut r, &mut pages, &mut dl));
}

#[test]
fn a_reason_that_did_not_fit_one_line_is_set_on_two_and_measured_once() {
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let (_db, st) = downloads_state(true, Look::Modern);
    let i = st.download_jobs.iter().position(|j| matches!(j.state, DlState::Failed(_))).unwrap();
    let (mut text, parts) = (String::new(), st.download_job_parts(i).unwrap());
    st.download_job_desc_into(i, &mut text);
    assert!(text.starts_with("Chapter 104 · The site didn't answer"), "{text}");
    assert!(!text.contains("Tap to try again"), "the hint is not repeated in the reason");
    let pal = crate::palette::palette(&st);
    crate::parts::measure_desc(&mut r, &st, pal, &text, parts.text_w);
    let (lines, split) = st.desc_measured(&text, parts.text_w).unwrap();
    assert_eq!(lines, 2, "{text}");
    assert!(split > 0 && split < text.len());
    // A second pass reads the answer: no new measurement.
    let before = st.measure_gen.get();
    crate::parts::measure_desc(&mut r, &st, pal, &text, parts.text_w);
    assert_eq!(st.measure_gen.get(), before);
}

/// No Settings note is cut at a 360 dp phone, in either look: a note that does not fit on one
/// line wraps (three lines at most), the room it wraps in stops before the real switch, value
/// or button, and the row's height was made from the number of lines drawn. Notes that show
/// the user's own folder path are as long as the path and are left out.
#[test]
fn no_settings_note_is_cut_on_a_phone() {
    use crate::draw_ui::{settings_row_grid, settings_value_w};
    use crate::palette::{palette, Role};
    use manga_core::ui::SetRowKind;
    use manga_draw::Rect;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let d = D;
    let secs = [
        SettingsSection::Appearance, SettingsSection::Library, SettingsSection::Reader, SettingsSection::Player,
        SettingsSection::Browse, SettingsSection::DataStorage, SettingsSection::Translation, SettingsSection::AiService, SettingsSection::About,
    ];
    let mut bad = Vec::new();
    let mut wrapped = 0;
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = base(false, look);
        st.width = 360.0 * d;
        st.private_count = 12;
        let pal = palette(&st);
        let (em, wt) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        for sec in secs {
            let rows = st.settings_rows(sec);
            crate::parts::measure_notes(&mut r, &st, pal, &rows, 0.0, st.width);
            let layout = st.settings_row_layout(&rows, 0.0, st.width);
            for (i, (title, sub, kind)) in rows.iter().enumerate() {
                if title.ends_with("folder") {
                    continue;
                }
                let room = st.settings_note_room_px(kind, 0.0, st.width);
                let lines = crate::parts::wrap_note(&mut r, sub, em, room, wt, manga_core::ui::NOTE_MAX_LINES);
                let name = format!("{look:?} {sec:?} row {i} \"{title}\"");
                if lines.len() > 1 {
                    wrapped += 1;
                }
                // Nothing is cut: the last line fits whole.
                if crate::parts::note_is_cut(&mut r, sub, &lines, em, room, wt) {
                    bad.push(format!("{name}: \"{sub}\" is still cut after {} lines in {:.0} dp", lines.len(), room / d));
                }
                // The name is never cut: at most two lines, the last whole.
                let (tem, twt) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle));
                let name_room = st.settings_name_room_px(kind, 0.0, st.width);
                let nlines = crate::parts::wrap_note(&mut r, title, tem, name_room, twt, manga_core::ui::NAME_MAX_LINES);
                if crate::parts::note_is_cut(&mut r, title, &nlines, tem, name_room, twt) {
                    bad.push(format!("{name}: the name is cut after {} lines in {:.0} dp", nlines.len(), name_room / d));
                }
                if st.settings_name_lines(title, name_room) != nlines.len().max(1) {
                    bad.push(format!("{name}: the row was made for {} name lines, {} drawn", st.settings_name_lines(title, name_room), nlines.len()));
                }
                // The row is as tall as the lines drawn.
                let want = st.settings_row_h2_px(nlines.len().max(1), lines.len().max(1));
                if layout[i].2 != lines.len().max(1) || (layout[i].1 - want).abs() > 0.5 {
                    bad.push(format!("{name}: row is {:.0} dp for {} note lines; {} name + {} note lines drawn want {:.0} dp", layout[i].1 / d, layout[i].2, nlines.len(), lines.len(), want / d));
                }
                // The room stops before the real end part.
                let value_w = settings_value_w(&mut r, pal, d, kind);
                if look == Look::Modern {
                    let card = st.card_row_rect(Rect::new(0.0, 0.0, st.width, 60.0 * d));
                    let real = settings_row_grid(&mut r, pal, d, card, kind).text_w - if value_w > 0.0 { value_w + 14.0 * d } else { 0.0 };
                    if room > real + 0.5 {
                        bad.push(format!("{name}: room {:.0} dp runs under the end part ({:.0} dp)", room / d, real / d));
                    }
                } else {
                    let end_start = match kind {
                        SetRowKind::Action(a) if !a.is_empty() => st.width - 18.0 * d - r.measure(a, pal.px(Role::RowValue, d), 84.0 * d, pal.weight(Role::RowValue)),
                        SetRowKind::Value(_) => st.width - 18.0 * d - value_w,
                        SetRowKind::Toggle(_) => st.width - 62.0 * d,
                        _ => st.width,
                    };
                    if 18.0 * d + room > end_start - 4.0 * d {
                        bad.push(format!("{name}: note ends at {:.0} dp, the end part starts at {:.0} dp", (18.0 * d + room) / d, end_start / d));
                    }
                }
            }
        }
    }
    assert!(wrapped > 0, "some notes do wrap at this width");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The wide page's Frosted glass and Reduce motion notes are never cut: each wraps to as many
/// lines as it needs (three at most), its row grows with it, the rows below move down, and the
/// taps and the hover light read the same rectangles.
#[test]
fn the_wide_page_toggle_notes_are_never_cut() {
    use crate::palette::{palette, Role};
    use manga_core::ui::SetRowKind;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut bad = Vec::new();
    let mut wrapped = 0;
    for dens in [1.0_f32, 1.5] {
        for wide in [1280.0_f32, 1440.0, 1707.0, 1920.0] {
            for chosen in [false, true] {
                let (_db, mut st) = base(true, Look::Modern);
                st.density = dens;
                st.desktop = true;
                st.settings.reduce_chosen = chosen;
                st.width = wide * dens;
                st.height = 900.0 * dens;
                st.set_window_width(wide * dens);
                // (Modern's computer shows these two rows on the two-column page now; the wide
                // page's own layout is still built the same way, and is what this checks.)
                st.screen = Screen::Settings;
                let pal = palette(&st);
                let (em, wt) = (pal.px(Role::RowDesc, dens), pal.weight(Role::RowDesc));
                let rows = st.appearance_toggle_rows();
                for sec in manga_core::ui::WIDE_SECTIONS {
                    let all = st.settings_rows(sec);
                    let (_, col_w) = st.settings_columns();
                    crate::parts::measure_notes(&mut r, &st, pal, &all, 0.0, col_w + 2.0 * manga_core::ui::glass_parts::SIDE_DP * dens);
                }
                let (_, col_w) = st.settings_columns();
                let frame_w = col_w + 2.0 * manga_core::ui::glass_parts::SIDE_DP * dens;
                crate::parts::measure_notes(&mut r, &st, pal, &rows, 0.0, frame_w);
                let lay = st.settings_wide_layout();
                let b = lay.boxes.iter().find(|b| b.sec == SettingsSection::Appearance).unwrap();
                let (f, rd) = (b.frosted.unwrap(), b.reduce.unwrap());
                for (rect, (title, note, _)) in [f, rd].iter().zip(&rows) {
                    let room = st.settings_note_room_px(&SetRowKind::Toggle(false), 0.0, frame_w);
                    let lines = crate::parts::wrap_note(&mut r, note, em, room, wt, manga_core::ui::NOTE_MAX_LINES);
                    let name = format!("{wide} wide x{dens} chosen={chosen} \"{title}\"");
                    if lines.len() > 1 {
                        wrapped += 1;
                    }
                    if crate::parts::note_is_cut(&mut r, note, &lines, em, room, wt) {
                        bad.push(format!("{name}: still cut after {} lines", lines.len()));
                    }
                    let want = st.settings_row_h2_px(1, lines.len().max(1));
                    if (rect.h - want).abs() > 0.5 {
                        bad.push(format!("{name}: row is {:.0} dp, {} lines want {:.0} dp", rect.h / dens, lines.len(), want / dens));
                    }
                }
                if (rd.y - (f.y + f.h)).abs() > 0.01 {
                    bad.push(format!("{wide}: Reduce motion does not start where Frosted glass ends"));
                }
                if let Some(first) = b.rows.first() {
                    if (first.y - (rd.y + rd.h)).abs() > 0.01 {
                        bad.push(format!("{wide}: the Library display row does not follow Reduce motion"));
                    }
                }
            }
        }
    }
    assert!(wrapped > 0, "some note wraps in these windows");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
