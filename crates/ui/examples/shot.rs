//! Draws one page of the app to a PNG with no window, from invented sample data, for a quick
//! look at a change. Use it through `tools/shot.sh`; `shot --help` lists the options.

use manga_core::db::MangaDb;
use manga_core::model::{PageInfo, ChapterItem, ExtensionRepo, HistoryEntry, Look, MangaItem, MediaKind, RepoExtension, SourceInfo, ThemeMode, UpdateEntry};
use manga_core::ui::{HistoryDialog, Lacks, LibSheetTab, SetupPage, ToastAction, AppCmd, AppState, BrowseSubTab, DlState, DownloadJob, MainTab, Screen, SettingsSection, PROMPT_ADD_CATEGORY};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use manga_ui::draw_ui::draw_app;

#[path = "shot_parts/mod.rs"]
mod shot_parts;

const DAY: i64 = 86_400_000;
const NOW: i64 = 20_000 * DAY + 13 * 3_600_000;

/// Invented titles (nothing real).
const NAMES: [&str; 30] = [
    "Lantern Harbor", "The Quiet Cartographer", "Salt and Static", "Moonlit Courier", "Paper Kingdom Blues", "Ember Orchard", "Tidewatch Club", "Clockwork Sparrow",
    "Midnight Greenhouse", "Orbit Street Ramen", "Hollow Crown Tales", "Violet Rail Line", "Fox Lantern Inn", "Seventh Winter", "Pocket Atlas", "Glass Bell Academy",
    "The Last Tea Shop", "Skyfarm Diaries", "Iron Lily", "Copper Moon Detective", "Drift Season", "Little Comet Mail", "Stone Garden Rule", "Harbor of Crows",
    "Maple Signal", "Wren and the Wall", "Nightbus Poets", "Old Kite Mountain", "Brass Tide", "Amber Station",
];
const COLS: [(u32, u32, u32); 6] =
    [(0x2F5F6F, 0x24495A, 0x6FA8B8), (0x7A5A4A, 0x5E4538, 0xC9A48C), (0x4A5A8A, 0x3A476E, 0x9AA8D8), (0x6A3A3A, 0x522D2D, 0xC98A7A), (0x3F6A4A, 0x30523A, 0x94C4A0), (0x6B5A2E, 0x524523, 0xD2B872)];
const CATS: [&str; 5] = ["Reading", "Plan to read", "Finished", "On hold", "Favourites"];

pub const PAGES: [&str; 28] = [
    "library", "updates", "history", "browse", "extensions", "extensions-nolists", "more", "settings", "appearance", "categories", "repos", "languages", "data-and-storage", "title", "add-category", "downloads", "library-empty", "extensions-empty",
    "alert", "alert-category", "text-question", "reader-settings", "library-filter", "library-filter-on", "toast", "toast-undo", "video-error", "library-nomatch",
];

/// The words of a question box: SHOT_LINES=1|2|3 picks a short, medium or long one.
fn shot_words(by_length: &[&str; 3], usual: &str) -> String {
    match std::env::var("SHOT_LINES").ok().and_then(|v| v.parse::<usize>().ok()) {
        Some(n @ 1..=3) => by_length[n - 1].to_string(),
        _ => usual.to_string(),
    }
}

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

#[derive(Clone, Debug)]
struct Opt {
    page: String,
    size: String,
    look: Look,
    dark: bool,
    glass: bool,
    scroll: f32,
    scroll_end: bool,
    anime: bool,
    pill: bool,
    ext: String,
    keyboard: bool,
}

impl Default for Opt {
    fn default() -> Self {
        Opt { page: "library".into(), size: "phone".into(), look: Look::Modern, dark: true, glass: true, scroll: 0.0, scroll_end: false, anime: false, pill: false, ext: "current".into(), keyboard: false }
    }
}

pub const SETUP_PAGES: [&str; 7] = [
    "setup-welcome", "setup-storage", "setup-lists", "setup-lists-added", "setup-languages", "setup-done", "setup-restored",
];

#[derive(Clone, Copy)]
struct Dev {
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    left: f32,
    right: f32,
    desktop: bool,
    iphone: bool,
}

pub const MATRIX_DEVICES: [&str; 19] = [
    "android-small", "iphone-se", "iphone-13-mini", "phone", "iphone-13-pro", "iphone-15", "iphone-16-pro",
    "iphone-11", "android-frac", "android-tall", "iphone-14-plus", "iphone-15-pro-max", "iphone-16-pro-max",
    "android-fold", "iphone-se-land", "iphone-13-pro-land", "iphone-16-pro-max-land", "android-small-land", "android-std-land",
];

fn dev(size: &str) -> Dev {
    match size {
        // Legacy / audit presets (kept exact)
        "iphone" => Dev { w: 402.0, h: 874.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "tall" => Dev { w: 360.0, h: 2400.0, d: 3.0, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "tall-small" => Dev { w: 320.0, h: 2400.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "tall-iphone" => Dev { w: 402.0, h: 2400.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "tall-desktop" => Dev { w: 1280.0, h: 2400.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-720" => Dev { w: 1280.0, h: 720.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desktop" => Dev { w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-768" => Dev { w: 1366.0, h: 768.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-1080" => Dev { w: 1920.0, h: 1080.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-1080-2x" => Dev { w: 960.0, h: 540.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-1440" => Dev { w: 2560.0, h: 1440.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-1440-2x" => Dev { w: 1280.0, h: 720.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "wide" => Dev { w: 1920.0, h: 1080.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "wide1" => Dev { w: 3840.0, h: 2160.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-narrow" => Dev { w: 700.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "desk-tall-narrow" => Dev { w: 520.0, h: 1100.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false },
        "ipad-port" => Dev { w: 768.0, h: 1024.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "ipad-land" => Dev { w: 1024.0, h: 768.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "fold-sq" => Dev { w: 720.0, h: 720.0, d: 2.0, top: 24.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "px1080" => {
            let d: f32 = std::env::var("SHOT_DENSITY").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0);
            Dev { w: 1080.0 / d, h: 2160.0 / d, d, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false }
        }
        // iOS 16+ iPhone portrait classes (Apple documented points, scales & safe-area insets)
        "iphone-se" => Dev { w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-13-mini" => Dev { w: 375.0, h: 812.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-13-pro" => Dev { w: 390.0, h: 844.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-15" => Dev { w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-16-pro" => Dev { w: 402.0, h: 874.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-11" => Dev { w: 414.0, h: 896.0, d: 2.0, top: 48.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-14-plus" => Dev { w: 428.0, h: 926.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-15-pro-max" => Dev { w: 430.0, h: 932.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-16-pro-max" => Dev { w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        // iPhone landscape (reader/player)
        "iphone-se-land" => Dev { w: 667.0, h: 375.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true },
        "iphone-13-pro-land" => Dev { w: 844.0, h: 390.0, d: 3.0, top: 0.0, bot: 21.0, left: 47.0, right: 47.0, desktop: false, iphone: true },
        "iphone-16-pro-max-land" => Dev { w: 956.0, h: 440.0, d: 3.0, top: 0.0, bot: 21.0, left: 62.0, right: 62.0, desktop: false, iphone: true },
        // Android shapes (small + 3-button nav, standard, fractional density, very tall, foldable inner, landscape)
        "android-small" => Dev { w: 320.0, h: 568.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "android-frac" => Dev { w: 412.0, h: 915.0, d: 2.625, top: 32.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "android-tall" => Dev { w: 360.0, h: 880.0, d: 3.0, top: 36.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "android-fold" => Dev { w: 691.2, h: 829.44, d: 1.5625, top: 28.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
        "android-std-land" => Dev { w: 720.0, h: 360.0, d: 3.0, top: 0.0, bot: 16.0, left: 28.0, right: 0.0, desktop: false, iphone: false },
        "android-small-land" => Dev { w: 568.0, h: 320.0, d: 2.0, top: 0.0, bot: 0.0, left: 24.0, right: 48.0, desktop: false, iphone: false },
        _ => Dev { w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false },
    }
}

fn ext(name: &str, pkg: &str, lang: &str, installed: i64, code: i64, kind: i32) -> RepoExtension {
    RepoExtension { name: name.into(), pkg: pkg.into(), lang: lang.into(), code, version: format!("1.4.{code}"), installed_code: installed, repo_base_url: "https://repo.example".into(), kind, ..Default::default() }
}

/// Extensions of one side. `mode`: current (all installed are up to date), updates (three wait),
/// missing (the library needs one that is not installed is not made up here: updates only),
/// none (no list at all).
fn extensions(mode: &str, kind: i32) -> Vec<RepoExtension> {
    if mode == "none" {
        return Vec::new();
    }
    let up = mode == "updates";
    let n: [(&str, &str, i64, i64); 11] = [
        ("Northwind Reader", "en", 12, 12),
        ("Lantern Scans", "en", 8, if up { 9 } else { 8 }),
        ("Paper Moon", "all", 30, if up { 33 } else { 30 }),
        ("Quill and Ink", "es", 5, 5),
        ("Harbor Light", "ja", 14, if up { 15 } else { 14 }),
        ("Copper Page", "en", 3, 3),
        ("Fable Shelf", "fr", 21, 21),
        ("Tidepool Comics", "en", 0, 17),
        ("Marigold Reader", "all", 0, 6),
        ("Blue Kettle", "de", 0, 4),
        ("A Rather Long Extension Name Here", "en", 0, 2),
    ];
    n.iter().enumerate().map(|(i, (name, lang, inst, code))| ext(name, &format!("p.{kind}.{i}"), lang, *inst, *code, kind)).collect()
}

fn base(o: &Opt, dv: &Dev) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(dv.d);
    st.set_base_density(dv.d);
    st.width = dv.w * dv.d;
    st.height = dv.h * dv.d;
    st.top_ins = dv.top * dv.d;
    st.bot_ins = dv.bot * dv.d;
    st.left_ins = dv.left * dv.d;
    st.right_ins = dv.right * dv.d;
    st.desktop = dv.desktop;
    if dv.iphone {
        // What the iPhone start sets (crates/ios/src/start.rs) and the pictures depend on.
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
        st.converted_extensions = true;
        st.platform_lacks.push(Lacks::BackgroundBackup);
    }
    st.set_window_width(dv.w * dv.d);
    if dv.desktop || dv.w >= 580.0 {
        st.fit_frame();
    }
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    apply(&mut st, o);
    st.cmds.clear();
    (db, st)
}

/// The test's settings; put back after `load_from_db`, which reads the (empty) saved ones.
fn apply(st: &mut AppState, o: &Opt) {
    st.settings.look = o.look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.theme_mode = if o.dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = o.glass;
    st.settings.media_kind = if o.anime { MediaKind::Anime } else { MediaKind::Manga };
}

/// A library of 30 titles in five categories (anime side: 12), with unread badges.
/// Titles in Japanese for measuring the letter atlas: SHOT_CJK_CHARS names a file of the characters
/// to draw from (kanji and kana), SHOT_COUNT how many titles (300), each 6 to 14 characters.
fn cjk_titles() -> Option<Vec<String>> {
    let chars: Vec<char> = std::fs::read_to_string(std::env::var("SHOT_CJK_CHARS").ok()?).ok()?.chars().collect();
    let n: usize = std::env::var("SHOT_COUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let mut x: u64 = 12345;
    let mut next = move || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) as usize
    };
    Some((0..n).map(|_| (0..6 + next() % 9).map(|_| chars[next() % chars.len()]).collect()).collect())
}

fn fill_library(db: &MangaDb, st: &mut AppState, o: &Opt, n: usize) {
    let kind = o.anime as i32;
    let cats: Vec<i64> = CATS.iter().map(|c| db.add_category(c).unwrap()).collect();
    let n = if o.anime { n.min(12) } else { n };
    let names: Vec<String> = cjk_titles().unwrap_or_else(|| NAMES.iter().map(|s| s.to_string()).collect());
    for (i, name) in names.iter().enumerate().take(if cjk_titles().is_some() { usize::MAX } else { n }) {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: name.clone(), in_library: true, kind, ..Default::default() }).unwrap();
        db.set_manga_category(m.id, cats[i % cats.len()]).unwrap();
        let unread = [3, 0, 14, 1, 0, 21, 0, 4, 0, 197][i % 10];
        let total = unread.max(1);
        let word = if o.anime { "Episode" } else { "Chapter" };
        let chs: Vec<ChapterItem> = (0..total).rev().map(|c| ChapterItem { url: format!("/m/{i}/{c}"), name: format!("{word} {}", 100 + c), chapter_number: c as f32, read: unread == 0, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
    }
    st.load_from_db(db);
    apply(st, o);
    st.categories = db.list_categories().unwrap();
    st.settings.show_category_tabs = true;
    st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), ..Default::default() }];
}

fn paint(gl: &Gl, r: &mut Renderer, st: &AppState) {
    let idx = |t: &str| NAMES.iter().position(|n| *n == t).unwrap_or(0);
    for m in &st.library {
        r.icon(gl, &m.cover_key(), &cover_pixels(idx(&m.title)), 256, 256);
    }
    for j in &st.download_jobs {
        r.icon(gl, &j.manga.cover_key(), &cover_pixels(idx(&j.manga.title)), 256, 256);
    }
    if let Some(m) = st.detail_manga.as_ref() {
        r.icon(gl, &m.cover_key(), &cover_pixels(idx(&m.title)), 256, 256);
    }
    for u in &st.updates {
        r.icon(gl, &format!("cov:{}:{}", u.source_id, u.manga_url), &cover_pixels(idx(&u.manga_title)), 256, 256);
    }
    for h in &st.history {
        r.icon(gl, &format!("cov:{}:{}", h.source_id, h.manga_url), &cover_pixels(idx(&h.manga_title)), 256, 256);
    }
    for b in &st.browse_items {
        r.icon(gl, &b.cover_key(), &cover_pixels(idx(&b.title)), 256, 256);
    }
}

fn setup(o: &Opt) -> (MangaDb, AppState) {
    let dv = dev(&o.size);
    let (db, mut st) = base(o, &dv);
    let kind = o.anime as i32;
    let side_word = if o.anime { "Episode" } else { "Chapter" };
    // A source belongs to the extension of the same name in `extensions()`, so the sidebar's count of
    // what is installed and the Extensions page agree.
    let src = |id: i64, n: &str, lang: &str| {
        let index = ["Northwind Reader", "Lantern Scans", "Paper Moon", "Quill and Ink", "Harbor Light", "Copper Page", "Fable Shelf"].iter().position(|x| *x == n);
        SourceInfo { id, name: n.into(), lang: lang.into(), base_url: format!("https://{}.example", n.to_lowercase().replace(' ', "")), kind, pkg_name: index.map(|i| format!("p.{kind}.{i}")).unwrap_or_default(), ..Default::default() }
    };
    match o.page.as_str() {
        "library" => {
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
        }
        "library-empty" => {
            st.categories.clear();
            st.screen = Screen::Main(MainTab::Library);
        }
        "updates" | "history" => {
            let long = std::env::var("SHOT_LONG").is_ok();
            st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), ..Default::default() }];
            if o.page == "updates" {
                let specs: [(usize, &str, i64, bool, bool); 14] = [
                    (0, "107", 1, false, false), (2, "112", 2, false, false), (3, "34", 3, false, true), (5, "190", 4, false, false), (7, "118", 26, true, false), (8, "402", 27, false, false), (9, "12", 28, false, false),
                    (10, "55", 50, true, false), (11, "9", 51, false, false), (12, "76", 52, false, true), (13, "40", 75, false, false), (14, "3", 76, false, false), (15, "88", 77, true, false), (16, "21", 100, false, false),
                ];
                let count = if long { 28 } else { specs.len() };
                st.updates = (0..count)
                    .map(|idx| {
                        let (i, ch, ago, read, dl) = if idx < specs.len() {
                            specs[idx]
                        } else {
                            (idx % NAMES.len(), "12", 101 + (idx as i64) * 24, idx % 3 == 0, idx % 4 == 0)
                        };
                        UpdateEntry {
                        manga_id: idx as i64 + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: NAMES[i].into(),
                        chapter_id: 100 + idx as i64,
                        chapter_name: format!("{side_word} {ch}"),
                        date_fetch_ms: NOW - ago * 3_600_000,
                        read,
                        downloaded: dl,
                        ..Default::default()
                    }
                    })
                    .collect();
                st.updates_checked_ms = NOW - 2 * 3_600_000;
                // The last check left three titles that failed (the line and "See why" show on Updates).
                st.update_errors = (0..3)
                    .map(|k| manga_core::ui::UpdateError { manga_id: k + 20, source_id: 5, title: NAMES[k as usize + 4].into(), source: "Example Source (EN)".into(), reason: "timeout".into(), anime: o.anime })
                    .collect();
                st.screen = Screen::Main(MainTab::Updates);
            } else {
                let day0 = (NOW / DAY) * DAY;
                let specs: [(usize, &str, i32, i64, i64, i64); 12] = [
                    (0, "106", 2, 0, 11, 48), (1, "290", 11, 0, 10, 25), (2, "117", 19, 1, 17, 39), (3, "160", 0, 1, 16, 22), (4, "78", 29, 1, 9, 5), (5, "32", 6, 3, 8, 0),
                    (6, "14", 4, 3, 7, 10), (7, "61", 9, 4, 21, 30), (8, "5", 1, 5, 18, 2), (9, "73", 12, 6, 12, 12), (10, "40", 3, 8, 9, 9), (11, "22", 20, 9, 20, 50),
                ];
                let count = if long { 26 } else { specs.len() };
                st.history = (0..count)
                    .map(|idx| {
                        let (i, ch, page, days, h, m) = if idx < specs.len() {
                            specs[idx]
                        } else {
                            (idx % NAMES.len(), "45", (idx % 20) as i32, (idx as i64) + 1, 14, 15)
                        };
                        HistoryEntry {
                        manga_id: idx as i64 + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: NAMES[i].into(),
                        chapter_id: 200 + idx as i64,
                        // A few chapters carry a name after the number, as many sources give them.
                        chapter_name: match ch {
                            "290" => format!("{side_word} {ch}: The Night Ferry Home"),
                            "160" => format!("{side_word} {ch}: Salt, Rope and Lamp Oil"),
                            _ => format!("{side_word} {ch}"),
                        },
                        last_page_read: page,
                        last_read_ms: day0 - days * DAY + h * 3_600_000 + m * 60_000,
                        ..Default::default()
                    }
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::History);
            }
        }
        "browse" | "browse-ext" | "extensions" | "extensions-empty" | "extensions-nolists" => {
            let long = std::env::var("SHOT_LONG").is_ok();
            st.sources = vec![src(1, "Northwind Reader", "en"), src(2, "Lantern Scans", "en"), src(3, "Paper Moon", "all"), src(4, "Quill and Ink", "es"), src(6, "Harbor Light", "ja"), src(7, "Copper Page", "en"), src(8, "Fable Shelf", "fr")];
            if long {
                for i in 9..=24 {
                    st.sources.push(src(i, NAMES[i as usize % NAMES.len()], if i % 2 == 0 { "en" } else { "ja" }));
                }
            }
            st.settings.pinned_sources = vec![1, 2];
            st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example repo".into() }];
            st.repo_extensions = extensions(if o.page == "extensions-empty" { "none" } else { &o.ext }, kind);
            if long && o.page != "extensions-empty" {
                for i in 12..28 {
                    st.repo_extensions.push(ext(NAMES[i % NAMES.len()], &format!("p.{kind}.{i}"), "en", 0, (i % 9 + 1) as i64, kind));
                }
            }
            if o.page == "extensions-nolists" {
                st.repos.clear();
            }
            if o.page == "extensions-empty" {
                // Nothing loaded, so nothing is known to be installed either: the side panel agrees with the page.
                for s in st.sources.iter_mut() {
                    s.pkg_name.clear();
                }
            }
            st.ext_lang_filter = "ALL".into();
            st.screen = Screen::Main(MainTab::Browse);
            st.browse_subtab = if o.page == "browse" { BrowseSubTab::Sources } else { BrowseSubTab::Extensions };
        }
        "more" => {
            fill_library(&db, &mut st, o, 30);
            st.other_side_count = 2;
            st.settings.incognito_mode = true;
            st.private_vault_exists = true;
            st.screen = Screen::Main(MainTab::More);
        }
        "settings" | "appearance" | "data-and-storage" => {
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(match o.page.as_str() {
                "appearance" => Screen::SettingsSub(SettingsSection::Appearance),
                "data-and-storage" => Screen::SettingsSub(SettingsSection::DataStorage),
                _ => Screen::Settings,
            });
        }
        "categories" | "add-category" => {
            st.categories = CATS.iter().chain(["Weekend reads", "Short stories", "Re-read"].iter()).enumerate().map(|(i, n)| manga_core::model::Category { id: 11 + i as i64, name: (*n).into(), sort_order: i as i32 }).collect();
            if std::env::var("SHOT_LONG").is_ok() {
                for i in 8..28 {
                    st.categories.push(manga_core::model::Category { id: 11 + i as i64, name: format!("Category {i}"), sort_order: i as i32 });
                }
            }
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Categories);
            if o.page == "add-category" {
                st.set_keyboard_height(if o.keyboard { 300.0 * dv.d } else { 0.0 });
                st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() });
                st.sync_prompt();
            }
        }
        "repos" => {
            st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example repo".into() }];
            // SHOT_REPOS=3: more lists, the others with nothing loaded yet (as the phone shows them).
            for i in 2..=std::env::var("SHOT_REPOS").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(1) {
                st.repos.push(ExtensionRepo { id: i, url: format!("https://raw.githubusercontent.com/other{i}/extensions/repo/index.min.json"), name: format!("Other {i}") });
            }
            st.repo_extensions = extensions(&o.ext, kind);
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Extensions);
        }
        "languages" => {
            st.sources = vec![src(1, "Northwind Reader", "en"), src(3, "Paper Moon", "all"), src(4, "Quill and Ink", "es"), src(6, "Harbor Light", "ja"), src(8, "Fable Shelf", "fr")];
            st.repo_extensions = extensions("current", kind);
            if std::env::var("SHOT_LONG").is_ok() {
                for (i, l) in ["de", "it", "pt", "ru", "ko", "zh", "id", "th", "vi", "tr", "pl", "ar", "nl", "sv", "no", "da", "fi", "cs", "ro", "hu"].iter().enumerate() {
                    st.repo_extensions.push(ext(&format!("Lang Ext {i}"), &format!("p.lang.{i}"), l, 0, 1, kind));
                }
            }
            st.screen = Screen::Main(MainTab::Browse);
            st.push_screen(Screen::Languages);
        }
        "downloads" => {
            let job = |i: usize, n: i32, state: DlState| DownloadJob {
                manga: MangaItem { id: i as i64 + 1, source_id: 5, url: format!("/m/{i}"), title: NAMES[i].into(), ..Default::default() },
                chapter: ChapterItem { id: n as i64, url: format!("/c{n}"), name: format!("{side_word} {n}"), chapter_number: n as f32, ..Default::default() },
                state,
            };
            st.download_jobs = vec![
                job(0, 106, DlState::Running),
                job(2, 171, DlState::Running),
                job(0, 104, DlState::Failed("The site didn't answer after three tries".into())),
                job(3, 201, DlState::Failed("Out of space".into())),
                job(5, 172, DlState::Running),
            ];
            st.downloading_chapters.insert(106, (14, 22));
            st.downloading_chapters.insert(171, (4, 24));
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Downloads);
        }
        "title" => {
            let m = db
                .upsert_manga(&MangaItem {
                    source_id: 5,
                    url: "/lantern".into(),
                    title: NAMES[0].into(),
                    author: "Mira Okonkwo · Tavi Lindqvist".into(),
                    description: "A ferry pilot inherits a lighthouse and a ledger of debts owed to the sea. Each night a different stranger asks for passage, and each one leaves something behind.".into(),
                    genre: "Drama, Slice of life, Mystery".into(),
                    status: 1,
                    in_library: true,
                    kind,
                    ..Default::default()
                })
                .unwrap();
            let spec: Vec<(i64, i64)> = if std::env::var("SHOT_LONG").is_ok() {
                (78..=107).rev().enumerate().map(|(k, n)| (n, k as i64 * 3)).collect()
            } else {
                vec![(107, 0), (106, 3), (105, 10), (104, 17), (103, 24), (102, 40), (101, 41), (100, 60), (99, 80)]
            };
            let chs: Vec<ChapterItem> = spec.iter().map(|&(n, days)| ChapterItem { url: format!("/c{n}"), name: format!("{side_word} {n}"), chapter_number: n as f32, date_upload: NOW - days * DAY, ..Default::default() }).collect();
            db.sync_chapters(m.id, &chs, 100).unwrap();
            let all = db.list_chapters(m.id).unwrap();
            let read: Vec<i64> = all.iter().filter(|c| c.chapter_number < 105.0).map(|c| c.id).collect();
            db.set_chapters_read(&read, true).unwrap();
            st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), base_url: "https://example.example".into(), ..Default::default() }];
            st.open_manga_detail(m, &db);
            apply(&mut st, o);
            st.detail_loading = false;
            st.cmds.clear();
        }
        "alert" => {
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
            st.history_dialog = Some(HistoryDialog { count: 1, title: "Delete this download?".into(), text: shot_words(&["This chapter comes off the phone.", "Lantern Harbor, Chapter 106 comes off this phone. You can download it again.", "Lantern Harbor, Chapter 106 comes off this phone. You can download it again later from the list of chapters, whenever you want it back."], "Lantern Harbor, Chapter 106 comes off this phone. You can download it again later."), go: "Delete".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
        }
        "alert-category" => {
            // More > Categories > the three dots > Delete: the shared question over the page.
            st.categories = CATS.iter().enumerate().map(|(i, n)| manga_core::model::Category { id: 11 + i as i64, name: (*n).into(), sort_order: i as i32 }).collect();
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Categories);
            st.history_dialog = Some(HistoryDialog { count: 0, title: "Delete \"Favourites\"?".into(), text: String::new(), go: "Delete".into(), ext_pkg: None, library_id: None, category_id: Some(15), confirm: None });
        }
        "text-question" => {
            st.screen = Screen::Main(MainTab::More);
            st.set_keyboard_height(if o.keyboard { 300.0 * dv.d } else { 0.0 });
            st.cmds.push(AppCmd::PromptPrivateSetup { error: shot_words(&["Passwords did not match.", "The two passwords did not match. Try again with the same one twice.", "The two passwords did not match. Try again, and type the very same words twice so that they match each time."], "The two passwords didn't match. Try again.").into() });
            st.sync_prompt();
        }
        "library-filter" | "library-filter-on" => {
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
            st.lib_sheet_open = true;
            st.lib_sheet_tab = LibSheetTab::Filter;
            if o.page == "library-filter-on" {
                // Two filters switched on: their lines show the tick.
                st.library_filter.unread_only = true;
                st.library_filter.started_only = true;
            }
        }
        "library-nomatch" => {
            // Filters hide every title: the empty page with its one button.
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
            st.library_filter.unread_only = true;
            st.library_filter.started_only = true;
            st.library_filter.completed_only = true;
        }
        "toast" | "toast-undo" => {
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
            if o.page == "toast" {
                st.toast("Added 3 titles to Reading");
            } else {
                st.toast_with("Marked 4 chapters as read", ToastAction::UndoMarkRead);
            }
        }
        "reader-settings" | "video-error" => {
            let video = o.page == "video-error";
            let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: NAMES[0].into(), kind: video as i32, ..Default::default() }).unwrap();
            let chs: Vec<ChapterItem> = (3..=7).rev().map(|n| ChapterItem { url: format!("/c{n}"), name: format!("{} {n}", if video { "Episode" } else { "Chapter" }), chapter_number: n as f32, ..Default::default() }).collect();
            db.sync_chapters(m.id, &chs, 1).unwrap();
            let all = db.list_chapters(m.id).unwrap();
            st.sources = vec![SourceInfo { id: 9, name: "Example Source".into(), kind: video as i32, ..Default::default() }];
            st.open_reader(m, all, 2);
            if video {
                st.on_videos_loaded(r#"[{"name":"S","lazy":false,"token":"9|0","videos":[{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","preferred":false,"headers":{},"subtitles":[],"audio":[]}]}]"#, "");
                st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p","url":"https://v/1.m3u8","headers":{},"subtitles":[]}"#, "");
                let p = st.player.as_mut().unwrap();
                p.loading = false;
                p.buffering = false;
                p.playing = false;
                p.osd_visible = true;
                p.osd_until = u64::MAX;
                p.position_ms = 15_000;
                p.error = Some("Source not found".into());
            } else {
                let list = (0..20).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
                st.on_page_list_loaded(9, "/c5", list, None, 0, &db);
                // The settings are opened from the top bar's button, so the bar is up in the picture too.
                st.reader.as_mut().unwrap().hud_visible = true;
                st.open_reader_settings();
            }
            apply(&mut st, o);
            st.fit_frame();
            st.cmds.clear();
        }
        "setup-welcome" | "setup-storage" | "setup-lists" | "setup-lists-added" | "setup-languages" | "setup-done" | "setup-restored" => {
            let page = match o.page.as_str() {
                "setup-welcome" => SetupPage::Welcome,
                "setup-storage" => SetupPage::Storage,
                "setup-lists" | "setup-lists-added" => SetupPage::Lists,
                "setup-languages" => SetupPage::Languages,
                "setup-done" => SetupPage::Done,
                _ => SetupPage::Restored,
            };
            st.settings.setup_done = false;
            st.settings.setup_langs_seeded = true;
            st.settings.source_langs = vec!["en".into(), "ja".into()];
            st.setup_free_bytes = Some(48_000_000_000);
            if page == SetupPage::Restored {
                st.setup_restored = Some(manga_core::ui::SetupRestored { manga: 386, anime: 2, categories: 4, sites: 2, ..Default::default() });
            }
            if o.page == "setup-lists-added" {
                let url = manga_core::ui::OFFICIAL_LIST;
                let _ = db.add_repo(url, "Official");
                st.repos = db.list_repos().unwrap_or_default();
                let base = manga_core::model::repo_base(url).to_string();
                st.merge_repo_extensions(
                    (1..=14).map(|k| manga_core::model::RepoExtension { name: format!("Ext {k}"), pkg: format!("p.ext{k}"), repo_base_url: base.clone(), ..Default::default() }).collect(),
                );
                st.setup_lists.push((manga_core::model::MediaKind::Manga, url.into(), manga_core::ui::ListStatus::Loaded));
                st.on_setup_repo_loaded(url, None);
                st.toast_until = None;
            }
            if page == SetupPage::Done {
                st.on_prompt_result(manga_core::ui::PROMPT_SETUP_MANGA_LIST, "https://m.example/index.min.json".into(), &db);
                st.toast_until = None;
                st.on_setup_repo_loaded("https://m.example/index.min.json", None);
            }
            st.screen = Screen::Setup(page);
            st.cmds.clear();
        }
        other => return shot_parts::extra_setup(other, o),
    }
    st.fit_frame();
    (db, st)
}

fn size_i32(s: (u32, u32)) -> (i32, i32) {
    (s.0 as i32, s.1 as i32)
}

/// What the platform lays over a question box's field (the phone's own typing line, the window's on a computer): the
/// field is focused when the box opens, so it shows its hint in the secondary colour with the caret at the start.
/// Drawn here so the pictures show the whole box; `hint` is what the question asks for.
fn typing_stand_in(gl: &Gl, r: &mut Renderer, b: &mut Batch, st: &AppState, field: manga_draw::Rect, hint: &str) {
    use manga_core::ui::glass_parts as gp;
    let pal = manga_ui::palette::palette(st);
    let d = st.density;
    let (x, em) = (field.x + gp::TEXT_FIELD_PAD_DP * d, gp::TEXT_FIELD_EM_DP * d);
    let base = manga_core::ui::ui_parts::label_baseline(field.y, field.h, em);
    let caret_h = em * 1.3;
    b.rect(manga_draw::Rect::new(x, field.y + (field.h - caret_h) * 0.5, 2.0 * d, caret_h), manga_draw::Rgba::hex(pal.accent), 0.0);
    r.text(gl, b, hint, x + 4.0 * d, base, em, field.w - 2.0 * gp::TEXT_FIELD_PAD_DP * d, manga_draw::Rgba::hex(pal.sub), pal.weight(manga_ui::palette::Role::RowTitle));
}

fn render(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, o: &Opt) -> (u32, u32, Vec<u8>, Vec<Instance>) {
    let size = (st.window_w() as u32, st.height as u32);
    let d = st.density;
    if std::env::var("SHOT_PLAYER_NUMBERS").is_ok() && st.player.is_some() {
        let (tx, room) = st.player_title_room();
        let name = "Lantern Harbor".to_string();
        let pal = manga_ui::palette::palette(st);
        let w = r.measure(&name, pal.px(manga_ui::palette::Role::RowTitle, d), f32::MAX, pal.weight(manga_ui::palette::Role::RowTitle));
        eprintln!("player title {name:?}: width {:.1} dp, room {:.1} dp, starts {:.1} dp", w / d, room / d, tx / d);
    }
    // The cover store is made big enough for every title first, as the app does while it scrolls.
    paint(gl, r, st);
    r.reserve_icons(gl, 96, 256);
    paint(gl, r, st);
    let mut batch = Batch::new();
    let go = |st: &mut AppState, r: &mut Renderer, pages: &mut PagePass, batch: &mut Batch, n: usize| {
        for i in 0..n {
            st.advance_motion_ms(100.0);
            // The phone's video is drawn before the controls; here a plain dark picture stands for it.
            if st.screen == Screen::Player {
                manga_platform::gpu::clear(gl, (st.window_w() as i32, st.height as i32));
            }
            draw_app(gl, r, pages, batch, st);
            if i >= 3 && !r.wants_redraw() && !st.spinner_drawn && !st.motion.moving() {
                break;
            }
        }
    };
    go(st, r, pages, &mut batch, 40);
    if o.scroll_end {
        let end = if st.screen == Screen::MangaDetail { st.title_max_scroll() } else { st.max_scroll };
        st.scroll_y = end.max(0.0);
        st.settings_list_scroll = st.scroll_y;
        if o.pill {
            st.bar_mini = true;
        }
        go(st, r, pages, &mut batch, 40);
    } else if o.scroll > 0.0 || o.pill {
        st.scroll_y = o.scroll.max(if o.pill { 400.0 } else { 0.0 }) * d;
        st.max_scroll = st.max_scroll.max(st.scroll_y + 9000.0);
        st.settings_list_scroll = st.scroll_y;
        if o.pill {
            st.bar_mini = true;
        }
        go(st, r, pages, &mut batch, 40);
    }
    if st.screen == Screen::Player {
        manga_platform::gpu::clear(gl, (st.window_w() as i32, st.height as i32));
    }
    draw_app(gl, r, pages, &mut batch, st);
    if st.desktop && matches!(o.page.as_str(), "add-category" | "text-question") {
        // A computer's text question is drawn by its window over the finished page, dimming all of it.
        let (title, msg): (&str, String) = if o.page == "add-category" { ("Add category", String::new()) } else { ("Choose a password", shot_words(&["Passwords did not match.", "The two passwords did not match. Try again with the same one twice.", "The two passwords did not match. Try again, and type the very same words twice so that they match each time."], "The two passwords didn't match. Try again.")) };
        let mut b = Batch::new();
        manga_draw::batch::set_square(st.classic_flat());
        let t = manga_ui::text_dialog::draw_text_dialog(gl, r, &mut b, st, title, &msg);
        typing_stand_in(gl, r, &mut b, st, t.field, if o.page == "add-category" { "Name" } else { "Password" });
        manga_draw::batch::set_square(false);
        r.draw_layer(gl, &mut b, size_i32(size), false);
    } else if let (Some(t), Some(p)) = (st.phone_prompt_rects(), st.phone_prompt.as_ref()) {
        // The phone's own typing line is laid over its question box by the platform.
        let mut b = Batch::new();
        manga_draw::batch::set_square(st.classic_flat());
        let hint = p.hint.clone();
        typing_stand_in(gl, r, &mut b, st, t.field, &hint);
        manga_draw::batch::set_square(false);
        r.draw_layer(gl, &mut b, size_i32(size), false);
    }
    let px = gl.capture(size);
    (size.0, size.1, px, batch.instances().to_vec())
}


// ---- The spacing audit ----

/// One card's inner spaces (dp) and the gap to the label under it.
#[derive(Clone, Debug, Default)]
pub struct CardPads {
    pub top: Option<f32>,
    pub bottom: Option<f32>,
    pub left: f32,
    pub right: Option<f32>,
    /// The left space of each row's lead mark (an icon, a picture) and the right space of each
    /// row's end mark (a chevron, a switch, a button) or divider: the ink, one value per row.
    pub lefts: Vec<f32>,
    pub rights: Vec<f32>,
    /// From the card's foot to the baseline of the next section label.
    pub to_next_label: Option<f32>,
    /// The card's corner radius, how far inside the curve its first ink (top left) and last ink
    /// (bottom right) stand along the diagonal, and the widest clear gap between two lines of
    /// ink in it that no divider separates.
    pub radius: f32,
    pub clear_tl: Option<f32>,
    pub clear_br: Option<f32>,
    pub line_gap: Option<f32>,
    /// How far each divider's start is from the words of the row under it (dp, nearest letter within 12 dp).
    pub divider_offsets: Vec<f32>,
    /// The distance from each divider to the next (dp): the pitch of the card's rows.
    pub pitches: Vec<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct PageAudit {
    /// Label baseline to the card under it, one per section label.
    pub labels: Vec<f32>,
    pub cards: Vec<CardPads>,
    /// The question box over the page, when there is one.
    pub boxed: Option<BoxPads>,
    /// The pixels in a dp on the screen the page was drawn for.
    pub density: f32,
    /// Buttons inside cards whose drawn edge (read from the picture's pixels) is not where the layout says it is, in pixels.
    pub edge_misses: Vec<f32>,
    /// Pixels from each such button's bottom to its card's bottom, read from the picture.
    pub pixel_feet: Vec<f32>,
}

/// The spaces inside a question box (an alert, a text question), in dp, read off the ink.
#[derive(Clone, Debug, Default)]
pub struct BoxPads {
    /// The title's left, the field's and buttons' left, the buttons' right.
    pub title_left: f32,
    pub left: f32,
    pub right: f32,
    /// The title's top to the box's top, and the last button's foot to the box's foot.
    pub top: f32,
    pub bottom: f32,
    /// From the title's baseline to the top of the next thing under it, and the gap between the buttons.
    pub title_gap: f32,
    pub button_gap: Option<f32>,
    /// The clear space from the lowest ink of the message to the next part (the field, or the buttons), and from the field to the buttons.
    pub message_gap: Option<f32>,
    pub field_gap: Option<f32>,
    /// The box's corner radius, and how far inside the curve the title's first letter (its ink's
    /// top left) and the lower left button's arc stand, along the diagonal.
    pub radius: f32,
    pub title_clear: f32,
    pub button_clear: Option<f32>,
}

/// Reads a question box off a frame: the box is the biggest shape drawn after the scrim, its
/// words are the letters in it and its field and buttons the shapes in it.
pub fn audit_box(st: &AppState, inst: &[Instance]) -> Option<BoxPads> {
    let d = st.density;
    let dp = |i: &Instance| [i.rect[0] / d, i.rect[1] / d, i.rect[2] / d, i.rect[3] / d];
    let (win_w, win_h) = (st.width / d, st.height / d);
    let scrim = inst.iter().rposition(|i| i.params[3] == KIND_SHAPE && { let r = dp(i); r[2] >= win_w - 1.0 && r[3] >= win_h - 1.0 })?;
    let after = &inst[scrim + 1..];
    // On a computer the side panel and the pages are drawn after the box: stop at the first full-height shape.
    let end = after.iter().position(|i| i.params[3] == KIND_SHAPE && dp(i)[3] >= win_h - 1.0).unwrap_or(after.len());
    let after = &after[..end];
    let (pi, panel) = after.iter().enumerate().filter(|(_, i)| i.params[3] == KIND_SHAPE && i.params[2] == 0.0).map(|(k, i)| (k, dp(i))).max_by(|a, b| (a.1[2] * a.1[3]).total_cmp(&(b.1[2] * b.1[3])))?;
    let inside = |r: &[f32; 4]| r[0] >= panel[0] - 0.5 && r[1] >= panel[1] - 0.5 && r[0] + r[2] <= panel[0] + panel[2] + 0.5 && r[1] + r[3] <= panel[1] + panel[3] + 0.5;
    let mut glyphs: Vec<[f32; 4]> = Vec::new();
    let mut shapes: Vec<[f32; 4]> = Vec::new();
    for i in &after[pi..] {
        let r = dp(i);
        if r[2] * r[3] == 0.0 || !inside(&r) || r[2] >= panel[2] - 2.0 {
            continue;
        }
        if i.params[3] == KIND_GLYPH {
            glyphs.push(r);
        } else if i.params[3] == KIND_SHAPE && i.params[2] == 0.0 && r[3] >= 8.0 {
            shapes.push(r);
        }
    }
    let radius = after[pi].params[0] / d;
    glyphs.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let first = glyphs.first()?;
    let title: Vec<&[f32; 4]> = glyphs.iter().filter(|g| (g[1] + g[3] * 0.5 - (first[1] + first[3] * 0.5)).abs() < 8.0).collect();
    let title_left = title.iter().map(|g| g[0]).fold(f32::MAX, f32::min) - panel[0];
    let top = title.iter().map(|g| g[1]).fold(f32::MAX, f32::min) - panel[1];
    let mut bottoms: Vec<f32> = title.iter().map(|g| g[1] + g[3]).collect();
    bottoms.sort_by(f32::total_cmp);
    let base = bottoms[bottoms.len() / 2];
    let below = glyphs.iter().filter(|g| g[1] > first[1] + first[3] * 0.5 + 4.0).map(|g| g[1]).chain(shapes.iter().filter(|s| s[1] > base).map(|s| s[1])).fold(f32::MAX, f32::min);
    let left = shapes.iter().map(|s| s[0]).fold(f32::MAX, f32::min) - panel[0];
    let right = panel[0] + panel[2] - shapes.iter().map(|s| s[0] + s[2]).fold(f32::MIN, f32::max);
    let bottom = panel[1] + panel[3] - shapes.iter().map(|s| s[1] + s[3]).fold(f32::MIN, f32::max);
    // The buttons are the shapes of the lowest row; the gap is between the two nearest.
    let low = shapes.iter().map(|s| s[1] + s[3]).fold(f32::MIN, f32::max);
    let mut row: Vec<&[f32; 4]> = shapes.iter().filter(|s| (s[1] + s[3] - low).abs() < 1.0 && s[3] >= 30.0).collect();
    row.sort_by(|a, b| a[0].total_cmp(&b[0]));
    row.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.5);
    let button_gap = (row.len() == 2).then(|| row[1][0] - (row[0][0] + row[0][2]));
    let buttons_top = row.iter().map(|b| b[1]).fold(f32::MAX, f32::min);
    let field = shapes.iter().filter(|s| s[2] >= 0.8 * panel[2] && s[3] < 56.0 && s[1] + s[3] < buttons_top).max_by(|a, b| a[1].total_cmp(&b[1]));
    let stop = field.map_or(buttons_top, |f| f[1]);
    // The last line's foot is its baseline (the middle foot of its letters) and the 3 dp (0.2 em of 15) its tails would hang.
    let mut feet: Vec<(f32, f32)> = glyphs.iter().filter(|g| g[1] > base && g[1] + g[3] < stop + 1.0).map(|g| (g[1] + g[3] * 0.5, g[1] + g[3])).collect();
    let low = feet.iter().map(|f| f.0).fold(f32::MIN, f32::max);
    feet.retain(|f| low - f.0 < 6.0);
    let mut bl: Vec<f32> = feet.iter().map(|f| f.1).collect();
    bl.sort_by(f32::total_cmp);
    let message_foot = if bl.is_empty() { f32::MIN } else { bl[bl.len() / 2] + 3.0 };
    let message_gap = (message_foot > f32::MIN).then(|| stop - message_foot);
    let field_gap = field.map(|f| buttons_top - (f[1] + f[3]));
    let title_clear = manga_core::ui::glass_parts::corner_clearance(radius, title_left, top);
    let button_clear = row.first().map(|b| {
        let k = 1.0 - std::f32::consts::FRAC_1_SQRT_2;
        manga_core::ui::glass_parts::corner_clearance(radius, left + b[3] * 0.5 * k, bottom + b[3] * 0.5 * k)
    });
    Some(BoxPads { title_left, left, right, top, bottom, title_gap: below - base, button_gap, message_gap, field_gap, radius, title_clear, button_clear })
}

struct Line {
    x0: f32,
    top: f32,
    base: f32,
}

/// One space per row from the marks' ink: marks that overlap in height are one row's; the value
/// is the nearest to the edge (`f` = min of the gaps).
fn row_marks(mut v: Vec<[f32; 3]>, f: fn(f32, f32) -> f32) -> Vec<f32> {
    v.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let mut rows: Vec<(f32, f32)> = Vec::new();
    for m in v {
        match rows.last_mut() {
            Some((gap, bottom)) if m[1] <= *bottom + 8.0 => {
                *gap = f(*gap, m[0]);
                *bottom = bottom.max(m[2]);
            }
            _ => rows.push((m[0], m[2])),
        }
    }
    rows.into_iter().map(|r| r.0).collect()
}

/// Reads the spaces off what a frame drew: the cards (filled rounded boxes the width of the page
/// less its two margins, in the colour that covers most area), the letters in and out of them, and
/// the labels (letters outside the cards that start at the card text line, 32 in).
pub fn audit_page(st: &AppState, inst: &[Instance]) -> PageAudit {
    let d = st.density;
    let (win_w, win_h, hb, bar) = (st.width / d, st.height / d, st.header_bottom() / d, st.bottom_bar_top() / d);
    let dp = |i: &Instance| [i.rect[0] / d, i.rect[1] / d, i.rect[2] / d, i.rect[3] / d];
    let shape = |i: &Instance| i.params[3] == KIND_SHAPE;
    // A card is a filled box with room for rows: not the whole window, not a pane the full height.
    let cands: Vec<(&Instance, [f32; 4])> = inst
        .iter()
        .filter(|i| shape(i) && i.params[1] == 0.0 && i.color[3] > 0.95)
        .map(|i| (i, dp(i)))
        .filter(|(_, r)| r[2] >= 200.0 && r[2] < win_w - 1.0 && r[3] >= 40.0 && r[3] < win_h - 1.0 && r[0] >= 8.0)
        .collect();
    let key = |c: &[f32; 4]| ((c[0] * 255.0) as i32, (c[1] * 255.0) as i32, (c[2] * 255.0) as i32);
    let mut area: std::collections::HashMap<(i32, i32, i32), f32> = Default::default();
    for (i, r) in &cands {
        *area.entry(key(&i.color)).or_default() += r[2] * r[3];
    }
    let Some((&best, _)) = area.iter().max_by(|a, b| a.1.total_cmp(b.1)) else { return PageAudit::default() };
    let mut cards: Vec<[f32; 4]> = cands.iter().filter(|(i, _)| key(&i.color) == best).map(|(_, r)| *r).collect();
    // The cards of the page are the boxes of its commonest width.
    let mut widths: std::collections::HashMap<i32, usize> = Default::default();
    for c in &cards {
        *widths.entry((c[2] * 2.0).round() as i32).or_default() += 1;
    }
    if let Some((&w, _)) = widths.iter().max_by_key(|(w, n)| (**n, **w)) {
        cards.retain(|c| ((c[2] * 2.0).round() as i32 - w).abs() <= 1);
    }
    let radii: Vec<([f32; 4], f32)> = cands.iter().map(|(i, r)| (*r, i.params[0] / d)).collect();
    let cand_radius = |c: &[f32; 4]| radii.iter().find(|(r, _)| (0..4).all(|k| (r[k] - c[k]).abs() < 0.05)).map_or(0.0, |x| x.1);
    let side = cards.first().map_or(16.0, |c| c[0]);
    cards.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[3].total_cmp(&b[3])));
    cards.dedup_by(|a, b| (a[1] - b[1]).abs() < 0.2 && (a[3] - b[3]).abs() < 0.2);
    let inside = |r: &[f32; 4], c: &[f32; 4]| {
        let (cx, cy) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        cx >= c[0] && cx <= c[0] + c[2] && cy >= c[1] && cy <= c[1] + c[3]
    };
    // What is drawn inside each card: letters, pictures, small shapes (no rules, no backgrounds).
    let mut out = PageAudit { density: d, ..Default::default() };
    let _ = side;
    for c in &cards {
        let (mut lefts, mut rights): (Vec<[f32; 3]>, Vec<[f32; 3]>) = (Vec::new(), Vec::new());
        let mut div_right: Option<f32> = None;
        let mut text_feet: Vec<(f32, f32)> = Vec::new();
        let mut top = f32::MAX;
        let (mut bottom, mut left, mut right) = (f32::MIN, f32::MAX, f32::MIN);
        for i in inst {
            let r = dp(i);
            let kind = i.params[3];
            // Shadows and glows (a switch knob's) are not content.
            let ok = kind == KIND_GLYPH || (kind == KIND_SHAPE && i.params[2] == 0.0) || kind == 1.0;
            let rule = r[3] < 2.5 && r[2] > 0.4 * c[2];
            let big = r[2] >= c[2] - 2.0 || rule;
            if ok && rule && kind == KIND_SHAPE && r[2] < c[2] - 2.0 && inside(&r, c) {
                // A divider ends where the rows' end marks end.
                let g = c[0] + c[2] - r[0] - r[2];
                div_right = Some(div_right.map_or(g, |v: f32| v.min(g)));
            }
            if !ok || big || r[2] * r[3] == 0.0 || !inside(&r, c) {
                continue;
            }
            top = top.min(r[1]);
            if kind == KIND_GLYPH {
                text_feet.push((r[1] + r[3] * 0.5, r[1] + r[3]));
            } else {
                bottom = bottom.max(r[1] + r[3]);
            }
            left = left.min(r[0]);
            // The right space is the end control's (a mark, a switch, a button), not the length of a text.
            if kind != KIND_GLYPH {
                right = right.max(r[0] + r[2]);
                if r[0] - c[0] < 40.0 {
                    lefts.push([r[0] - c[0], r[1], r[1] + r[3]]);
                }
                if c[0] + c[2] - (r[0] + r[2]) < 40.0 && r[0] > c[0] + c[2] * 0.5 {
                    rights.push([c[0] + c[2] - (r[0] + r[2]), r[1], r[1] + r[3]]);
                }
            }
        }
        if top == f32::MAX {
            continue;
        }
        if std::env::var("AUDIT_LINES").is_ok() {
            let mut gl: Vec<[f32; 4]> = inst.iter().filter(|i| i.params[3] == KIND_GLYPH).map(dp).filter(|r| inside(r, c)).collect();
            gl.sort_by(|a, b| (a[1] + a[3] * 0.5).total_cmp(&(b[1] + b[3] * 0.5)));
            let mut lines: Vec<Vec<[f32; 4]>> = Vec::new();
            for g in gl {
                match lines.last_mut() {
                    Some(l) if (g[1] + g[3] * 0.5) - (l[0][1] + l[0][3] * 0.5) < 6.0 => l.push(g),
                    _ => lines.push(vec![g]),
                }
            }
            for l in &lines {
                let mut feet: Vec<f32> = l.iter().map(|g| g[1] + g[3]).collect();
                feet.sort_by(f32::total_cmp);
                eprintln!("card@{:.0} h {:.1} line: ink top {:.1} baseline {:.1} ink bottom {:.1} (from card top)", c[1], c[3], l.iter().map(|g| g[1]).fold(f32::MAX, f32::min) - c[1], feet[feet.len() / 2] - c[1], feet[feet.len() - 1] - c[1]);
            }
            for i in inst.iter().filter(|i| i.params[3] == KIND_SHAPE && i.params[2] == 0.0) {
                let r = dp(i);
                if inside(&r, c) && r[2] < c[2] - 2.0 && r[3] >= 20.0 {
                    eprintln!("card@{:.0} shape top {:.1} bottom {:.1} left {:.1} w {:.1}", c[1], r[1] - c[1], r[1] + r[3] - c[1], r[0] - c[0], r[2]);
                }
            }
        }
        // Letters end at their baseline: the tails of g, p and y hang into the padding and are not
        // counted (the baseline is the middle foot of the lowest line of letters).
        if let Some(low) = text_feet.iter().map(|f| f.0).fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v)))) {
            let mut feet: Vec<f32> = text_feet.iter().filter(|f| low - f.0 < 8.0).map(|f| f.1).collect();
            feet.sort_by(f32::total_cmp);
            bottom = bottom.max(feet[feet.len() / 2]);
        }
        // A card cut by the header or the bar has no true top or foot.
        let cut_top = c[1] < hb - 0.5;
        let cut_bottom = c[1] + c[3] > bar + 0.5;
        let (mut lefts, mut rights) = (row_marks(lefts, f32::min), row_marks(rights, f32::min));
        // A card whose one mark is centred in it (an empty state's picture) has no row edges to keep.
        if lefts.len() == 1 && rights.len() == 1 && (lefts[0] - rights[0]).abs() < 1.0 && lefts[0] > 20.0 {
            (lefts, rights) = (Vec::new(), Vec::new());
        }
        let radius = cand_radius(c);
        // Lines of ink (letters and shapes) in the card, and the dividers across it; the gaps
        // between neighbouring lines that no divider sits in.
        let mut ink: Vec<[f32; 2]> = Vec::new();
        let mut rules: Vec<f32> = Vec::new();
        for i in inst {
            let r = dp(i);
            let kind = i.params[3];
            if !(kind == KIND_GLYPH || (kind == KIND_SHAPE && i.params[2] == 0.0)) || r[2] * r[3] == 0.0 || !inside(&r, c) {
                continue;
            }
            if r[3] < 2.5 && r[2] > 0.4 * c[2] {
                rules.push(r[1]);
            } else if r[2] < c[2] - 2.0 {
                ink.push([r[1], r[1] + r[3]]);
            }
        }
        ink.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut bands: Vec<[f32; 2]> = Vec::new();
        for r in ink {
            match bands.last_mut() {
                Some(b) if r[0] <= b[1] => b[1] = b[1].max(r[1]),
                _ => bands.push(r),
            }
        }
        let line_gap = bands.windows(2).filter(|w| !rules.iter().any(|y| *y > w[0][1] - 1.0 && *y < w[1][0] + 1.0)).map(|w| w[1][0] - w[0][1]).fold(None, |m: Option<f32>, g| Some(m.map_or(g, |m| m.max(g))));
        // The dividers (thin rules shorter than the card): each starts where the words of the row under it start,
        // and rows of one line are one height.
        let mut div_rules: Vec<[f32; 4]> = inst
            .iter()
            .filter(|i| i.params[3] == KIND_SHAPE && i.params[2] == 0.0)
            .map(dp)
            .filter(|r| r[3] < 2.5 && r[2] > 0.4 * c[2] && r[2] < c[2] - 2.0 && inside(r, c))
            .collect();
        div_rules.sort_by(|a, b| a[1].total_cmp(&b[1]));
        let letters: Vec<[f32; 4]> = inst.iter().filter(|i| i.params[3] == KIND_GLYPH).map(dp).filter(|r| inside(r, c)).collect();
        let mut divider_offsets = Vec::new();
        for (k, rl) in div_rules.iter().enumerate() {
            let next = div_rules.get(k + 1).map_or(rl[1] + 100.0, |n| n[1]);
            let near = letters.iter().filter(|g| g[1] >= rl[1] && g[1] < next && (g[0] - rl[0]).abs() < 12.0).map(|g| (g[0] - rl[0]).abs()).fold(f32::MAX, f32::min);
            if near < f32::MAX {
                divider_offsets.push(near);
            }
        }
        let pitches: Vec<f32> = div_rules.windows(2).map(|w| w[1][1] - w[0][1]).filter(|p| *p < 100.0).collect();
        out.cards.push(CardPads {
            divider_offsets,
            pitches,
            top: (!cut_top).then_some(top - c[1]),
            bottom: (!cut_bottom).then_some(c[1] + c[3] - bottom),
            left: left - c[0],
            // An end control sits within a short way of the edge; a lone shape at the left is not one.
            right: (right > f32::MIN).then_some(c[0] + c[2] - right).filter(|r| *r < 40.0),
            lefts,
            rights: rights.into_iter().chain(div_right).collect(),
            to_next_label: None,
            radius,
            clear_tl: (!cut_top).then(|| manga_core::ui::glass_parts::corner_clearance(radius, left - c[0], top - c[1])),
            clear_br: (!cut_bottom && right > f32::MIN).then(|| manga_core::ui::glass_parts::corner_clearance(radius, c[0] + c[2] - right, c[1] + c[3] - bottom)),
            line_gap,
        });
    }
    // Lines of letters outside the cards, between the header and the bar.
    let mut glyphs: Vec<[f32; 4]> = inst
        .iter()
        .filter(|i| i.params[3] == KIND_GLYPH)
        .map(dp)
        .filter(|r| r[2] * r[3] > 0.0 && r[1] > hb && r[1] + r[3] < bar && !cards.iter().any(|c| inside(r, c)))
        .collect();
    glyphs.sort_by(|a, b| (a[1] + a[3] * 0.5).total_cmp(&(b[1] + b[3] * 0.5)));
    let mut groups: Vec<Vec<[f32; 4]>> = Vec::new();
    for g in glyphs {
        let cy = g[1] + g[3] * 0.5;
        match groups.last_mut() {
            Some(l) if cy - (l[l.len() - 1][1] + l[l.len() - 1][3] * 0.5) < 8.0 => l.push(g),
            _ => groups.push(vec![g]),
        }
    }
    let lines: Vec<Line> = groups
        .iter()
        .map(|g| {
            let mut bottoms: Vec<f32> = g.iter().map(|r| r[1] + r[3]).collect();
            bottoms.sort_by(f32::total_cmp);
            Line { x0: g.iter().map(|r| r[0]).fold(f32::MAX, f32::min), top: g.iter().map(|r| r[1]).fold(f32::MAX, f32::min), base: bottoms[bottoms.len() / 2] }
        })
        .collect();
    // A label is the last line before a card that starts at the card text line (32 in).
    for (k, l) in lines.iter().enumerate() {
        let Some(ci) = cards.iter().position(|c| c[1] > l.base) else { continue };
        let next_line = lines.get(k + 1).map(|n| n.top);
        if next_line.is_some_and(|t| t < cards[ci][1]) || !(15.0..=20.0).contains(&(l.x0 - cards[ci][0])) {
            continue;
        }
        out.labels.push(cards[ci][1] - l.base);
        // The card above it (if any) gets the gap to this label.
        if ci > 0 {
            let prev = &cards[ci - 1];
            if let Some(p) = out.cards.get_mut(ci - 1) {
                let _ = prev;
                p.to_next_label = Some(l.base - (prev[1] + prev[3]));
            }
        }
    }
    out
}

/// How far inside its corner curve the first ink must stand, as a share of the padding: the
/// kit's alert stands at 0.84, so 0.8.
pub const CLEAR_OF_PAD: f32 = 0.8;
/// How much less than the gaps between its parts a box's padding may be (dp).
pub const PAD_VS_GAP_MARGIN: f32 = 2.0;

/// How far a card's top and bottom ink may differ (dp): one.
pub const ASYMMETRY_DP: f32 = 1.0;

/// How far a value may be from its kind's majority: the gaps around a label come from shared
/// constants, so more than one dp is a real difference; a mark's or card's sides
/// may differ by a pixel and a bit.
pub fn tolerance(kind: usize, d: f32) -> f32 {
    // A label's place is rounded to a pixel: on a computer's screen (a dp is one pixel) two of them.
    if kind == 0 || kind == 5 { 1.0_f32.max(2.0 / d) } else { 1.25 }
}

/// How far a card's top and bottom may differ at a pixel density: 1 dp, but never less than two
/// pixels (a line's place is rounded to a pixel, a dp is one pixel on a computer's screen).
pub fn asymmetry_dp(d: f32) -> f32 {
    ASYMMETRY_DP.max(2.0 / d)
}

fn gp_one_line() -> f32 {
    manga_core::ui::glass_parts::ROW_MIN_ONE_DP
}

/// The kinds of number the audit compares across pages.
const KINDS: [&str; 6] = ["label to card", "top", "bottom", "left", "right", "card to label"];

fn values(a: &PageAudit) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, f32)> = a.labels.iter().map(|x| (0, *x)).collect();
    for c in &a.cards {
        v.extend(c.top.map(|x| (1, x)));
        v.extend(c.bottom.map(|x| (2, x)));
        v.extend(c.lefts.iter().map(|x| (3, *x)));
        v.extend(c.rights.iter().map(|x| (4, *x)));
        v.extend(c.to_next_label.map(|x| (5, x)));
    }
    v
}

/// The most common value (to half a dp) of each kind over every page.
pub fn majority(all: &[(String, PageAudit)]) -> [f32; 6] {
    let mut m = [0.0; 6];
    for (k, slot) in m.iter_mut().enumerate() {
        let mut count: std::collections::HashMap<i32, usize> = Default::default();
        for (_, a) in all {
            for (kind, x) in values(a) {
                if kind == k {
                    *count.entry((x * 2.0).round() as i32).or_default() += 1;
                }
            }
        }
        *slot = count.iter().max_by_key(|(v, n)| (**n, -**v)).map_or(0.0, |(v, _)| *v as f32 / 2.0);
    }
    m
}

/// Every value that is not within a dp of its kind's majority: (page, kind, value, majority).
pub fn flags(all: &[(String, PageAudit)]) -> Vec<(String, &'static str, f32, f32)> {
    let m = majority(all);
    let mut out = Vec::new();
    for (name, a) in all {
        for (kind, x) in values(a) {
            // The top and foot of a card follow its rows (content centred in rows of their own
            // heights), so they are compared with each other, not with the majority.
            if kind != 1 && kind != 2 && (x - m[kind]).abs() > tolerance(kind, a.density.max(1.0)) {
                out.push((name.clone(), KINDS[kind], x, m[kind]));
            }
        }
        for m in &a.edge_misses {
            if m.abs() > 1.0 {
                out.push((name.clone(), "button edge drawn off its layout (px)", *m, 0.0));
            }
        }
        if let Some(b) = &a.boxed {
            // The words stand the same distance from the left and the top; the field and the buttons the
            // same from the left, the right and the foot. Modern: the words 22 in and the controls 13.5
            // (the kit's); Classic: one edge for both.
            let (words, controls) = if b.radius > 0.5 { (manga_core::ui::glass_parts::DIALOG_PAD_DP, manga_core::ui::glass_parts::DIALOG_BTN_PAD_DP) } else { (manga_core::ui::glass_parts::DIALOG_PAD_DP, manga_core::ui::glass_parts::DIALOG_PAD_DP) };
            for (kind, x, want) in [("box title left", b.title_left, words), ("box top", b.top, words), ("box field and buttons left", b.left, controls), ("box right", b.right, controls), ("box bottom", b.bottom, controls)] {
                if (x - want).abs() > 1.5 {
                    out.push((name.clone(), kind, x, want));
                }
            }
            // One clear space under the words and the field: the kit's (26.5).
            let has_field = b.field_gap.is_some();
            let (to_buttons, around_field) = (manga_core::ui::glass_parts::DIALOG_CLEAR_DP, manga_core::ui::glass_parts::DIALOG_FIELD_CLEAR_DP);
            // With a field the same gap lies above and below it (the kit's); without, the words stand the kit's distance over the buttons.
            for (kind, g, want) in [("box message gap", b.message_gap, if has_field { around_field } else { to_buttons }), ("box field gap", b.field_gap, around_field)] {
                if let Some(g) = g {
                    if (g - want).abs() > 1.25 {
                        out.push((name.clone(), kind, g, want));
                    }
                }
            }
            if let Some(g) = b.button_gap {
                if (g - 8.0).abs() > 1.25 {
                    out.push((name.clone(), "box button gap", g, 8.0));
                }
            }
            // The padding suits the corner: the title's first letter and the button's arc stand
            // well inside the curve (the kit's own letter stands 0.84 of its padding in).
            if b.title_clear < CLEAR_OF_PAD * b.title_left.min(b.top) {
                out.push((name.clone(), "box title too near the corner", b.title_clear, CLEAR_OF_PAD * b.title_left.min(b.top)));
            }
            if let Some(c) = b.button_clear {
                if c < CLEAR_OF_PAD * b.left {
                    out.push((name.clone(), "box button too near the corner", c, CLEAR_OF_PAD * b.left));
                }
            }
            // Content never sits closer to the edge than its own parts sit to each other.
            // (The gap to the buttons is the kit's 26.5, larger than the padding there too: only the gap between the buttons counts.)
            let widest = b.button_gap.unwrap_or(0.0);
            if b.title_left + PAD_VS_GAP_MARGIN < widest {
                out.push((name.clone(), "box padding less than its own gaps", b.left, widest));
            }
        }
        for c in &a.cards {
            // A divider starts where its row's words start (letters' own side bearing is under a dp).
            for o in &c.divider_offsets {
                if *o > 2.0_f32.max(2.5 / a.density.max(1.0)) {
                    out.push((name.clone(), "divider starts off its row's words", *o, 0.0));
                }
            }
            // One-line rows (50 to 59 dp: a two-line row is 60) are all the shared one-line height.
            for p in &c.pitches {
                if (50.0..59.5).contains(p) && (p - gp_one_line()).abs() > 0.6 {
                    out.push((name.clone(), "one-line row height", *p, gp_one_line()));
                }
            }
            if let (Some(t), Some(b)) = (c.top, c.bottom) {
                if (t - b).abs() > asymmetry_dp(a.density.max(1.0)) && !name.starts_with("repos") {
                    out.push((name.clone(), "top differs from bottom", t, b));
                }
            }
        }
    }
    out
}

/// Proportions of the rounded containers, listed apart from the equality flags (they are for a
/// person to decide on): ink too near a corner curve for its padding, and padding smaller than
/// the clear gap between the card's own lines of ink.
pub fn proportions(all: &[(String, PageAudit)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, a) in all {
        for (k, c) in a.cards.iter().enumerate() {
            if c.radius > 0.5 {
                if let (Some(cl), Some(t)) = (c.clear_tl, c.top) {
                    let pad = c.left.min(t);
                    if cl < CLEAR_OF_PAD * pad {
                        out.push((name.clone(), format!("{k}|first ink {cl:.1} dp inside the corner curve (radius {:.0}), padding {pad:.1}: needs {:.1}", c.radius, CLEAR_OF_PAD * pad)));
                    }
                }
                if let (Some(cl), Some(b), Some(r)) = (c.clear_br, c.bottom, c.right) {
                    let pad = b.min(r);
                    if cl < CLEAR_OF_PAD * pad {
                        out.push((name.clone(), format!("{k}|last ink {cl:.1} dp inside the corner curve (radius {:.0}), padding {pad:.1}: needs {:.1}", c.radius, CLEAR_OF_PAD * pad)));
                    }
                }
            }
            if let (Some(g), Some(t), Some(b)) = (c.line_gap, c.top, c.bottom) {
                let pad = t.min(b);
                if pad + PAD_VS_GAP_MARGIN < g {
                    out.push((name.clone(), format!("{k}|padding {pad:.1} dp is less than the {g:.1} dp gap between its own lines")));
                }
            }
        }
    }
    out
}

/// The pages that hold cards, drawn whole on a tall window of `size` (tall, tall-iphone,
/// tall-desktop), with their spaces; the question boxes over a page are read too.
/// The Updates page of the sample data (read and unread rows, three failed titles) drawn once, tall enough to show every row.
pub fn updates_frame(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, dark: bool) -> (AppState, Vec<Instance>) {
    let o = Opt { page: "updates".into(), size: "tall".into(), look, dark, ..Opt::default() };
    let (_db, mut st) = setup(&o);
    let (_, _, _, inst) = render(gl, r, pages, &mut st, &o);
    (st, inst)
}

pub fn audit_all(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, size: &str) -> Vec<(String, PageAudit)> {
    audit_all_in(gl, r, pages, look, size, true)
}

/// The pill buttons inside cards, found in the drawn picture itself: for each, the row where its fill ends under
/// its middle, against the row the layout drew it to. Reads the real edge in either theme, whatever the contrast.
pub fn button_edges(st: &AppState, inst: &[Instance], w: u32, px: &[u8]) -> (Vec<f32>, Vec<f32>) {
    let d = st.density;
    let at = |x: i64, y: i64| -> [i32; 3] {
        let (x, y) = (x.clamp(0, w as i64 - 1) as usize, y.max(0) as usize);
        let i = (y * w as usize + x) * 4;
        if i + 2 >= px.len() { return [0; 3]; }
        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
    };
    let diff = |a: [i32; 3], b: [i32; 3]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs();
    let cards: Vec<&Instance> = inst.iter().filter(|i| i.params[3] == KIND_SHAPE && i.params[1] == 0.0 && i.color[3] > 0.95 && i.rect[2] >= 200.0 * d && i.rect[3] >= 80.0 * d && i.rect[3] < st.height - 1.0).collect();
    let (mut misses, mut feet) = (Vec::new(), Vec::new());
    for b in inst.iter().filter(|i| i.params[3] == KIND_SHAPE && i.params[1] == 0.0 && i.color[3] > 0.95) {
        let (h, bw) = (b.rect[3], b.rect[2]);
        // The tab bar's own pills lie on the glass bar, over whatever scrolls under it, not on a card.
        if st.floating_bar() && b.rect[1] >= st.nav_bar_rect().y - 1.0 {
            continue;
        }
        // A pill: its corner radius is half its height (the radius is stored squared in square mode only).
        if !(32.0 * d..=52.0 * d).contains(&h) || bw > 160.0 * d || (b.params[0] - h * 0.5).abs() > 1.0 {
            continue;
        }
        let Some(c) = cards.iter().filter(|c| c.rect[0] <= b.rect[0] && c.rect[1] <= b.rect[1] && c.rect[0] + c.rect[2] >= b.rect[0] + bw && c.rect[1] + c.rect[3] >= b.rect[1] + h).min_by(|a, c| a.rect[3].total_cmp(&c.rect[3])) else { continue };
        let x = (b.rect[0] + bw * 0.5) as i64;
        let card_col = at((c.rect[0] + 4.0 * d) as i64, (b.rect[1] + h * 0.5) as i64);
        let fill = at((b.rect[0] + 4.0 * d) as i64, (b.rect[1] + h * 0.5) as i64);
        let want = (b.rect[1] + h) as i64;
        // Under the middle of the button (clear of its words, which sit higher): rows from 4 px inside to 8 dp below.
        let ink = |y: i64| diff(at(x, y), fill) < diff(at(x, y), card_col);
        if diff(fill, card_col) < 6 { continue; }
        let mut edge = want - 4;
        while ink(edge) && edge < want + (8.0 * d) as i64 { edge += 1; }
        misses.push((edge - want) as f32);
        let mut bottom = edge;
        let end = (c.rect[1] + c.rect[3]) as i64;
        while bottom < end + 8 && diff(at(x, bottom), card_col) < 6 { bottom += 1; }
        feet.push((bottom - edge) as f32);
    }
    (misses, feet)
}

pub fn audit_all_in(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, size: &str, dark: bool) -> Vec<(String, PageAudit)> {
    let mut all = Vec::new();
    // Pages whose picture is a sheet, a toast or only buttons: no cards to read.
    const OVER: [&str; 11] = ["extensions-nolists", "alert-category", "reader-settings", "library-filter", "library-filter-on", "toast", "toast-undo", "video-error", "library-empty", "library", "library-nomatch"];
    const BOXES: [&str; 3] = ["alert", "text-question", "add-category"];
    for p in PAGES.iter().filter(|p| !OVER.contains(p)) {
        if std::env::var("AUDIT_ONLY").is_ok_and(|n| n != *p) {
            continue;
        }
        let o = Opt { page: (*p).into(), size: size.into(), look, dark, ..Opt::default() };
        let (_db, mut st) = setup(&o);
        let (pw, _, px, inst) = render(gl, r, pages, &mut st, &o);
        let mut a = if BOXES[..2].contains(p) { PageAudit::default() } else { audit_page(&st, &inst) };
        if !BOXES.contains(p) {
            (a.edge_misses, a.pixel_feet) = button_edges(&st, &inst, pw, &px);
        }
        if BOXES.contains(p) {
            a.boxed = if size.contains("desktop") && *p != "alert" {
                // A computer's text question is drawn by its window, not by the page: draw it the same way.
                let (title, msg): (&str, String) = if *p == "add-category" { ("Add category", String::new()) } else { ("Choose a password", shot_words(&["Passwords did not match.", "The two passwords did not match. Try again with the same one twice.", "The two passwords did not match. Try again, and type the very same words twice so that they match each time."], "The two passwords didn't match. Try again.")) };
                let mut b = Batch::new();
                let scrim = manga_draw::Rect::new(0.0, 0.0, st.width, st.height);
                b.rect(scrim, manga_draw::Rgba::hex(0x000000).with_alpha(0.4), 0.0);
                manga_draw::batch::set_square(st.classic_flat());
                manga_ui::text_dialog::draw_text_dialog(gl, r, &mut b, &st, title, &msg);
                manga_draw::batch::set_square(false);
                audit_box(&st, b.instances())
            } else {
                audit_box(&st, &inst)
            };
        }
        all.push((p.to_string(), a));
    }
    // The pages with an extension list in its other states.
    for (name, page, ext) in [("extensions-updates", "extensions", "updates"), ("repos-updates", "repos", "updates")] {
        let o = Opt { page: page.into(), ext: ext.into(), size: size.into(), look, dark, ..Opt::default() };
        let (_db, mut st) = setup(&o);
        let (pw, _, px, inst) = render(gl, r, pages, &mut st, &o);
        let mut a = audit_page(&st, &inst);
        (a.edge_misses, a.pixel_feet) = button_edges(&st, &inst, pw, &px);
        all.push((name.to_string(), a));
    }
    all
}

pub fn print_audit(size: &str, all: &[(String, PageAudit)]) {
    let m = majority(all);
    let f = |x: f32, kind: usize, d: f32| if kind != 1 && kind != 2 && (x - m[kind]).abs() > tolerance(kind, d) { format!("{x:.1}*") } else { format!("{x:.1}") };
    println!("majority (dp): label baseline to card {:.1} | card top {:.1} | card bottom {:.1} | left {:.1} | right {:.1} | card to next label baseline {:.1}", m[0], m[1], m[2], m[3], m[4], m[5]);
    println!("a * marks a value more than 1 dp from its kind's majority, or a card whose top and bottom differ by more than 1 dp (top and bottom follow the rows, so they are only compared with each other)\n");
    for (name, a) in all {
        if let Some(b) = &a.boxed {
            println!("{name}: box title left {:.1} | field and buttons left {:.1} | right {:.1} | top {:.1} | bottom {:.1} | title baseline to next {:.1} | button gap {} | message gap {} | field gap {} | radius {:.1} | corner clearance: title {:.1} button {}", b.title_left, b.left, b.right, b.top, b.bottom, b.title_gap, b.button_gap.map_or("-".into(), |g| format!("{g:.1}")), b.message_gap.map_or("-".into(), |g| format!("{g:.1}")), b.field_gap.map_or("-".into(), |g| format!("{g:.1}")), b.radius, b.title_clear, b.button_clear.map_or("-".into(), |g| format!("{g:.1}")));
        }
        if a.labels.is_empty() && a.cards.is_empty() {
            if a.boxed.is_none() {
                println!("{name}: no cards");
            }
            continue;
        }
        if !a.pixel_feet.is_empty() {
            let d = a.density.max(1.0);
            println!("{name}: buttons: edge off by [{}] px | button bottom to card bottom, from the picture's pixels [{}] px ({} dp)", a.edge_misses.iter().map(|x| format!("{x:.0}")).collect::<Vec<_>>().join(" "), a.pixel_feet.iter().map(|x| format!("{x:.0}")).collect::<Vec<_>>().join(" "), a.pixel_feet.iter().map(|x| format!("{:.1}", x / d)).collect::<Vec<_>>().join(" "));
        }
        let labels: Vec<String> = a.labels.iter().map(|x| f(*x, 0, a.density.max(1.0))).collect();
        println!("{name}: labels [{}]", labels.join(" "));
        for (i, c) in a.cards.iter().enumerate() {
            let opt = |v: Option<f32>, k: usize| v.map_or("-".to_string(), |x| f(x, k, a.density.max(1.0)));
            let asym = c.top.zip(c.bottom).is_some_and(|(t, b)| (t - b).abs() > asymmetry_dp(a.density.max(1.0)));
            let rows = |v: &[f32], k: usize| v.iter().map(|x| f(*x, k, a.density.max(1.0))).collect::<Vec<_>>().join(" ");
            println!("  card {i}: top {} bottom {}{} | row marks left [{}] right [{}] | to next label {} | radius {:.0} corner clearance {}/{} | widest line gap {}", opt(c.top, 1), opt(c.bottom, 2), if asym { "*" } else { "" }, rows(&c.lefts, 3), rows(&c.rights, 4), opt(c.to_next_label, 5), c.radius, c.clear_tl.map_or("-".into(), |v| format!("{v:.1}")), c.clear_br.map_or("-".into(), |v| format!("{v:.1}")), c.line_gap.map_or("-".into(), |v| format!("{v:.1}")));
        }
    }
    for (page, kind, x, maj) in flags(all).iter() {
        println!("flag {page}: {kind} {x:.1} (others {maj:.1})");
    }
    println!("\n{size} {}: {} flagged", all.len(), flags(all).len());
    // Cards with the same finding on a page are one line.
    let mut grouped: Vec<(String, String, Vec<String>)> = Vec::new();
    for (page, what) in proportions(all) {
        let (k, text) = what.split_once('|').unwrap_or(("", &what));
        match grouped.iter_mut().find(|g| g.0 == page && g.1 == text) {
            Some(g) => g.2.push(k.to_string()),
            None => grouped.push((page, text.to_string(), vec![k.to_string()])),
        }
    }
    for (page, text, ks) in grouped {
        println!("proportion {page}: card{} {}: {text}", if ks.len() > 1 { "s" } else { "" }, ks.join(","));
    }
}

fn audit_matrix_shapes(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look, dark: bool) -> usize {
    let mut flags = 0usize;
    let eps = 1.0f32;
    for &size in &MATRIX_DEVICES {
        let land = size.ends_with("-land");
        let pages_to_check: &[&str] = if land {
            &["reader", "reader-settings", "player", "video-error"]
        } else {
            &["setup-welcome", "setup-lists", "setup-languages", "setup-done", "library", "toast-undo", "alert", "library-filter", "modal-DownloadSheet"]
        };
        for &page in pages_to_check {
            let o = Opt { page: page.into(), size: size.into(), look, dark, ..Opt::default() };
            let (_db, mut st) = setup(&o);
            let (_w, _h, _px, inst) = render(gl, r, pages, &mut st, &o);
            if st.floating_bar() || (!st.desktop && st.bar_tab().is_some() && !st.use_nav_rail()) {
                let bar = st.nav_bar_rect();
                if bar.y + bar.h > st.height - st.bot_ins + eps {
                    println!("flag shape {size} {page}: nav_bar bottom {:.1} > {:.1}", bar.y + bar.h, st.height - st.bot_ins);
                    flags += 1;
                }
            }
            if let Some((_k, mut m)) = st.modal_shape() {
                m.x += st.frame_shift();
                if m.x < st.left_ins - eps || m.x + m.w > st.window_w() - st.right_ins + eps || m.y < st.top_ins - eps || m.y + m.h > st.height - st.bot_ins + eps {
                    println!("flag shape {size} {page}: modal ({:.1},{:.1},{:.1},{:.1}) violates safe area", m.x, m.y, m.w, m.h);
                    flags += 1;
                }
            }
            if page.starts_with("setup-") || land {
                for i in &inst {
                    if i.color[3] > 0.01 && i.params[3] == KIND_GLYPH && i.rect[2] > 0.0 && i.rect[3] > 0.0 {
                        let [x, y, w, h] = i.rect;
                        if x < st.left_ins - 2.0 || x + w > st.window_w() - st.right_ins + 2.0 || y < st.top_ins - 2.0 || y + h > st.height - st.bot_ins + 2.0 {
                            println!("flag shape {size} {page}: glyph ({x:.1},{y:.1},{w:.1},{h:.1}) outside safe area");
                            flags += 1;
                            break;
                        }
                    }
                }
            }
        }
    }
    println!("\nmatrix shapes {}: {} flagged", MATRIX_DEVICES.len(), flags);
    flags
}

fn save_png(path: &str, w: u32, h: u32, px: &[u8]) {
    assert!(px.iter().any(|&b| b != 0), "{path}: drew nothing");
    if let Some(p) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in px.chunks(4) {
        rgb.extend_from_slice(&p[..3]);
    }
    image::save_buffer(path, &rgb, w, h, image::ColorType::Rgb8).unwrap();
}

fn rgb(px: &[u8], w: u32, x: u32, y: u32) -> [i32; 3] {
    let i = ((y * w + x) * 4) as usize;
    [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
}

/// Gap in dp from the header buttons' bottom to the first thing under them (a card or a label),
/// read from the picture the same way the screen test does.
fn gap(st: &AppState, w: u32, h: u32, px: &[u8]) -> Option<f32> {
    let d = st.density;
    let cy = manga_core::ui::glass_parts::header_cy(st.top_ins, d);
    let bottom = (cy + 22.0 * d).ceil() as u32;
    let bgc = rgb(px, w, 4, bottom + 2);
    let (x0, x1) = ((100.0 * d) as u32, w - (130.0 * d) as u32);
    for y in bottom + 1..h / 2 {
        for x in (x0..x1).step_by(3) {
            let c = rgb(px, w, x, y);
            if (0..3).map(|k| (c[k] - bgc[k]).abs()).max().unwrap() > 6 {
                return Some((y as f32 - (cy + 22.0 * d)) / d);
            }
        }
    }
    None
}

const SUBPAGES: [&str; 12] = ["categories", "repos", "languages", "settings", "appearance", "data-and-storage", "downloads", "add-category", "extensions", "extensions-empty", "extensions-updates", "repos-updates"];

/// The page and the extension state a name in [SUBPAGES] stands for ("repos-updates" is the repository page with updates waiting).
fn gap_page(name: &str) -> (String, String) {
    match name.strip_suffix("-updates") {
        Some(page) => (page.to_string(), "updates".to_string()),
        None => (name.to_string(), "current".to_string()),
    }
}

fn parse(args: &[String]) -> Opt {
    let mut o = Opt::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut val = || {
            i += 1;
            args.get(i).unwrap_or_else(|| panic!("{a} needs a value")).clone()
        };
        match a {
            "--size" => o.size = val(),
            "--look" => o.look = if val() == "classic" { Look::Classic } else { Look::Modern },
            "--theme" => o.dark = val() == "dark",
            "--glass" => o.glass = val() != "off",
            "--scroll" => {
                let v = val();
                if v == "end" {
                    o.scroll_end = true;
                } else {
                    o.scroll = v.parse().expect("--scroll takes dp or end");
                }
            }
            "--side" => o.anime = val() == "anime",
            "--bar" => o.pill = val() == "pill",
            "--ext" => o.ext = val(),
            "--keyboard" => o.keyboard = true,
            p if !p.starts_with("--") => o.page = p.to_string(),
            _ => panic!("unknown option {a}"),
        }
        i += 1;
    }
    o
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" {
        eprintln!("shot <page> <out.png> [--size phone|iphone|desktop] [--look modern|classic] [--theme dark|light] [--glass on|off]\n  [--scroll dp] [--side manga|anime] [--bar full|pill] [--ext current|updates] [--keyboard]\nshot all <outdir>      every page, phone size, dark and light\nshot audit [classic]   the spaces of every card and label, flagged against the majority\nshot gaps              header-button gap of each sub-page (Browse extensions in both states too), in dp\npages: {} (extensions = the Browse tab list; repos = the repository page)", PAGES.join(" "));
        return;
    }
    let t0 = std::time::Instant::now();
    let Some(gl) = Gl::headless() else { return eprintln!("no graphics card") };
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    let run = |gl: &Gl, r: &mut Renderer, pages: &mut PagePass, o: &Opt| {
        let (_db, mut st) = setup(o);
        let (w, h, px, _) = render(gl, r, pages, &mut st, o);
        (st, w, h, px)
    };
    match args[0].as_str() {
        "all" => {
            let dir = args.get(1).expect("shot all <outdir>");
            std::fs::create_dir_all(dir).unwrap();
            let mut jobs: Vec<(String, Opt)> = Vec::new();
            for dark in [true, false] {
                let th = if dark { "dark" } else { "light" };
                for p in PAGES {
                    jobs.push((format!("{p}-{th}"), Opt { page: p.into(), dark, ..Opt::default() }));
                }
                jobs.push((format!("library-scrolled-pill-{th}"), Opt { page: "library".into(), dark, scroll: 700.0, pill: true, ..Opt::default() }));
                jobs.push((format!("library-scrolled-full-{th}"), Opt { page: "library".into(), dark, scroll: 700.0, ..Opt::default() }));
                jobs.push((format!("library-anime-{th}"), Opt { page: "library".into(), dark, anime: true, ..Opt::default() }));
                jobs.push((format!("extensions-updates-{th}"), Opt { page: "extensions".into(), dark, ext: "updates".into(), ..Opt::default() }));
                jobs.push((format!("extensions-anime-{th}"), Opt { page: "extensions".into(), dark, anime: true, ..Opt::default() }));
                jobs.push((format!("repos-updates-{th}"), Opt { page: "repos".into(), dark, ext: "updates".into(), ..Opt::default() }));
                jobs.push((format!("library-noglass-{th}"), Opt { page: "library".into(), dark, glass: false, ..Opt::default() }));
            }
            // Classic is dark only.
            for p in PAGES {
                jobs.push((format!("{p}-classic-dark"), Opt { page: p.into(), look: Look::Classic, ..Opt::default() }));
            }
            for p in ["library", "browse", "more", "categories", "extensions", "title"] {
                jobs.push((format!("{p}-iphone-dark"), Opt { page: p.into(), size: "iphone".into(), ..Opt::default() }));
                jobs.push((format!("{p}-desktop-dark"), Opt { page: p.into(), size: "desktop".into(), ..Opt::default() }));
            }
            for (name, o) in jobs {
                let (_, w, h, px) = run(&gl, &mut r, &mut pages, &o);
                save_png(&format!("{dir}/{name}.png"), w, h, &px);
            }
        }
        "parts" => {
            let dir = args.get(1).expect("shot parts <outdir>");
            shot_parts::run(&gl, &mut r, &mut pages, dir);
        }
        "desk-batch" => {
            shot_parts::desk::run_desk_batch(&gl, &mut r, &mut pages, &args);
        }
        "dump" => {
            let o = parse(&args[1..]);
            shot_parts::dump(&gl, &mut r, &mut pages, &o);
        }
        "atlas" => {
            // shot atlas <page> <phone|iphone|desktop|wide|big> [steps]: draws the page, then scrolls it a
            // screen at a time in one renderer, and prints how much of the letter atlas is in use.
            // SHOT_CJK_CHARS / SHOT_COUNT give the library Japanese titles (see `cjk_titles`).
            let (page, size) = (args.get(1).expect("page").clone(), args.get(2).expect("size").clone());
            let steps: usize = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(20);
            let big = size == "big";
            let o = Opt { page: page.clone(), size: if big { "wide".into() } else { size.clone() }, ..Opt::default() };
            let (_db, mut st) = if big {
                use manga_core::ui::big_kept_samples::{kept_sample, kept_setup, KeptPage};
                let (db, mut st) = kept_sample(KeptPage::History, kept_setup(3840.0, 2160.0));
                if page == "library" {
                    st.screen = Screen::Main(MainTab::Library);
                    if let Some(t) = cjk_titles() {
                        st.library = t.iter().enumerate().map(|(i, t)| MangaItem { source_id: 5, url: format!("/m/{i}"), title: t.clone(), in_library: true, unread_count: 2, ..Default::default() }).collect();
                    } else {
                        st.library = (0..300).map(|i| MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("{} {i}", NAMES[i % NAMES.len()]), in_library: true, unread_count: 2, ..Default::default() }).collect();
                    }
                }
                (db, st)
            } else {
                setup(&o)
            };
            let mut batch = Batch::new();
            let d = st.density;
            println!("{page} {size}: {}x{} px, density {d}", st.window_w() as u32, st.height as u32);
            for step in 0..=steps {
                if step > 0 {
                    st.scroll_y += 0.8 * (st.height - st.header_bottom());
                    st.max_scroll = st.max_scroll.max(st.scroll_y + 9000.0);
                }
                paint(&gl, &mut r, &st);
                for i in 0..60 {
                    st.advance_motion_ms(100.0);
                    draw_app(&gl, &mut r, &mut pages, &mut batch, &mut st);
                    if i >= 3 && !r.wants_redraw() && !st.motion.moving() {
                        break;
                    }
                }
                let a = r.glyph_atlas_stats();
                println!("step {step:>2} scroll {:>6.0} dp | atlas {}x{} | {:>5} letters | {:>9} px2 = {:>5.1}% of 1024x1024, {:>5.1}% of 2048x1024 | fill {:>5.1}%", st.scroll_y / d, a.size.0, a.size.1, a.letters, a.used_px, a.used_px as f32 / 10485.76, a.used_px as f32 / 20971.52, a.fill * 100.0);
            }
        }
        "audit" => {
            let look = if args.iter().any(|a| a == "classic") { Look::Classic } else { Look::Modern };
            let dark = !args.iter().any(|a| a == "light");
            let mut counts = Vec::new();
            // The same three sizes, under the same names, as the spacing test, plus small phone.
            let sizes: Vec<(&str, &str)> = if std::env::var("SHOT_DENSITY").is_ok() { vec![("px1080", "px1080")] } else { vec![("tall", "tall"), ("tall-small", "tall-small"), ("tall-iphone", "tall-iphone"), ("tall-desktop", "tall-desktop")] };
            for (name, size) in sizes {
                println!("\n=== {name} ===");
                let all = audit_all_in(&gl, &mut r, &mut pages, look, size, dark);
                print_audit(name, &all);
                counts.push(format!("{name} {}", flags(&all).len()));
            }
            let shape_flags = audit_matrix_shapes(&gl, &mut r, &mut pages, look, dark);
            counts.push(format!("shapes {}", shape_flags));
            println!("\nflags: {}", counts.join(" | "));
        }
        "gaps" => {
            println!("| page | light dp | dark dp |");
            println!("|---|---|---|");
            for p in SUBPAGES {
                let g: Vec<String> = [false, true]
                    .iter()
                    .map(|&dark| {
                        let (page, ext) = gap_page(p);
                        let (st, w, h, px) = run(&gl, &mut r, &mut pages, &Opt { page, ext, dark, ..Opt::default() });
                        gap(&st, w, h, &px).map_or("none".into(), |g| format!("{g:.1}"))
                    })
                    .collect();
                println!("| {p} | {} | {} |", g[0], g[1]);
            }
        }
        _ => {
            let out = args.get(1).filter(|a| !a.starts_with("--")).expect("shot <page> <out.png>").clone();
            let mut rest = vec![args[0].clone()];
            rest.extend(args[2..].iter().cloned());
            let o = parse(&rest);
            let (st, w, h, px) = run(&gl, &mut r, &mut pages, &o);
            save_png(&out, w, h, &px);
            let known = SUBPAGES.iter().any(|p| gap_page(p).0 == o.page);
            if let Some(g) = gap(&st, w, h, &px).filter(|_| known) {
                eprintln!("gap under the header buttons: {g:.1} dp");
            }
        }
    }
    eprintln!("done in {:.1}s", t0.elapsed().as_secs_f32());
}
// touch
