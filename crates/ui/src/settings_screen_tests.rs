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
fn more_state(dark: bool, look: Look) -> (MangaDb, AppState) {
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

fn settings_state(dark: bool, look: Look, sec: Option<SettingsSection>) -> (MangaDb, AppState) {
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

/// A grey note beside a button, a switch or a value is never cut: at a 360 dp phone, in both
/// looks, every Settings row has a note that fits before its end part. (Notes that show the user's own folder
/// path are as long as the path and are left out.)
#[test]
fn a_note_beside_a_button_is_never_cut_on_a_phone() {
    use crate::palette::{palette, Role};
    use manga_draw::Rect;
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card: skipped") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let d = D;
    let secs = [
        SettingsSection::Appearance, SettingsSection::Library, SettingsSection::Reader, SettingsSection::Player,
        SettingsSection::Browse, SettingsSection::DataStorage, SettingsSection::Translation, SettingsSection::AiService, SettingsSection::About,
    ];
    let mut cut = Vec::new();
    for look in [Look::Modern, Look::Classic] {
        let (_db, mut st) = base(false, look);
        st.width = 360.0 * d;
        st.private_count = 12;
        let pal = palette(&st);
        for sec in secs {
            for (i, (title, sub, kind)) in st.settings_rows(sec).into_iter().enumerate() {
                if title.ends_with("folder") {
                    continue;
                }
                let card = st.card_row_rect(Rect::new(0.0, 0.0, st.width, 60.0 * d));
                let room = crate::draw_ui::settings_sub_room(&mut r, pal, d, &st, (0.0, st.width), card, &kind);
                let w = r.measure(&sub, pal.px(Role::RowDesc, d), f32::MAX, pal.weight(Role::RowDesc));
                let tw = r.measure(&title, pal.px(Role::RowTitle, d), f32::MAX, pal.weight(Role::RowTitle));
                if pal.round && tw > room {
                    cut.push(format!("{look:?} {sec:?} row {i}: title \"{title}\" needs {:.0} dp, room {:.0} dp", tw / d, room / d));
                }
                if w > room {
                    cut.push(format!("{look:?} {sec:?} row {i} \"{title}\": \"{sub}\" needs {:.0} dp, room {:.0} dp", w / d, room / d));
                }
            }
        }
    }
    assert!(cut.is_empty(), "cut notes:\n{}", cut.join("\n"));
}
