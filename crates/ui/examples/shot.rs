//! Draws one page of the app to a PNG with no window, from invented sample data, for a quick
//! look at a change. Use it through `tools/shot.sh`; `shot --help` lists the options.

use manga_core::db::MangaDb;
use manga_core::model::{PageInfo, ChapterItem, ExtensionRepo, HistoryEntry, Look, MangaItem, MediaKind, RepoExtension, SourceInfo, ThemeMode, UpdateEntry};
use manga_core::ui::{HistoryDialog, LibSheetTab, ToastAction, AppCmd, AppState, BrowseSubTab, DlState, DownloadJob, MainTab, Screen, SettingsSection, PROMPT_ADD_CATEGORY};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};
use manga_ui::draw_ui::draw_app;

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

pub const PAGES: [&str; 24] = [
    "library", "updates", "history", "browse", "extensions", "more", "settings", "appearance", "categories", "repos", "languages", "data-and-storage", "title", "add-category", "downloads", "library-empty", "extensions-empty",
    "alert", "text-question", "reader-settings", "library-filter", "toast", "toast-undo", "video-error",
];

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
    anime: bool,
    pill: bool,
    ext: String,
    keyboard: bool,
}

impl Default for Opt {
    fn default() -> Self {
        Opt { page: "library".into(), size: "phone".into(), look: Look::Modern, dark: true, glass: true, scroll: 0.0, anime: false, pill: false, ext: "current".into(), keyboard: false }
    }
}

struct Dev {
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    desktop: bool,
}

fn dev(size: &str) -> Dev {
    match size {
        "iphone" => Dev { w: 402.0, h: 874.0, d: 3.0, top: 59.0, bot: 34.0, desktop: false },
        // A phone as wide as ever but tall enough to lay a whole page out with no scrolling (for the audit).
        "tall" => Dev { w: 360.0, h: 2400.0, d: 3.0, top: 28.0, bot: 16.0, desktop: false },
        "desktop" => Dev { w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
        _ => Dev { w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, desktop: false },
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
    st.width = dv.w * dv.d;
    st.height = dv.h * dv.d;
    st.top_ins = dv.top * dv.d;
    st.bot_ins = dv.bot * dv.d;
    st.desktop = dv.desktop;
    if o.size == "iphone" {
        // What the iPhone start sets (crates/ios/src/start.rs) and the pictures depend on.
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
    }
    if dv.desktop {
        st.set_window_width(dv.w * dv.d);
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
fn fill_library(db: &MangaDb, st: &mut AppState, o: &Opt, n: usize) {
    let kind = o.anime as i32;
    let cats: Vec<i64> = CATS.iter().map(|c| db.add_category(c).unwrap()).collect();
    let n = if o.anime { n.min(12) } else { n };
    for (i, name) in NAMES.iter().enumerate().take(n) {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: (*name).into(), in_library: true, kind, ..Default::default() }).unwrap();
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
}

fn setup(o: &Opt) -> (MangaDb, AppState) {
    let dv = dev(&o.size);
    let (db, mut st) = base(o, &dv);
    let kind = o.anime as i32;
    let side_word = if o.anime { "Episode" } else { "Chapter" };
    let src = |id: i64, n: &str, lang: &str| SourceInfo { id, name: n.into(), lang: lang.into(), base_url: format!("https://{}.example", n.to_lowercase().replace(' ', "")), kind, ..Default::default() };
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
            st.sources = vec![SourceInfo { id: 5, name: "Example Source".into(), lang: "en".into(), ..Default::default() }];
            if o.page == "updates" {
                let specs: [(usize, &str, i64, bool, bool); 14] = [
                    (0, "107", 1, false, false), (2, "112", 2, false, false), (3, "34", 3, false, true), (5, "190", 4, false, false), (7, "118", 26, true, false), (8, "402", 27, false, false), (9, "12", 28, false, false),
                    (10, "55", 50, true, false), (11, "9", 51, false, false), (12, "76", 52, false, true), (13, "40", 75, false, false), (14, "3", 76, false, false), (15, "88", 77, true, false), (16, "21", 100, false, false),
                ];
                st.updates = specs
                    .iter()
                    .map(|&(i, ch, ago, read, dl)| UpdateEntry {
                        manga_id: i as i64 + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: NAMES[i].into(),
                        chapter_id: 100 + i as i64,
                        chapter_name: format!("{side_word} {ch}"),
                        date_fetch_ms: NOW - ago * 3_600_000,
                        read,
                        downloaded: dl,
                        ..Default::default()
                    })
                    .collect();
                st.updates_checked_ms = NOW - 2 * 3_600_000;
                st.screen = Screen::Main(MainTab::Updates);
            } else {
                let day0 = (NOW / DAY) * DAY;
                let specs: [(usize, &str, i32, i64, i64, i64); 12] = [
                    (0, "106", 2, 0, 11, 48), (1, "290", 11, 0, 10, 25), (2, "117", 19, 1, 17, 39), (3, "160", 0, 1, 16, 22), (4, "78", 29, 1, 9, 5), (5, "32", 6, 3, 8, 0),
                    (6, "14", 4, 3, 7, 10), (7, "61", 9, 4, 21, 30), (8, "5", 1, 5, 18, 2), (9, "73", 12, 6, 12, 12), (10, "40", 3, 8, 9, 9), (11, "22", 20, 9, 20, 50),
                ];
                st.history = specs
                    .iter()
                    .map(|&(i, ch, page, days, h, m)| HistoryEntry {
                        manga_id: i as i64 + 1,
                        source_id: 5,
                        manga_url: format!("/m/{i}"),
                        manga_title: NAMES[i].into(),
                        chapter_id: 200 + i as i64,
                        // A few chapters carry a name after the number, as many sources give them.
                        chapter_name: match ch {
                            "290" => format!("{side_word} {ch}: The Night Ferry Home"),
                            "160" => format!("{side_word} {ch}: Salt, Rope and Lamp Oil"),
                            _ => format!("{side_word} {ch}"),
                        },
                        last_page_read: page,
                        last_read_ms: day0 - days * DAY + h * 3_600_000 + m * 60_000,
                        ..Default::default()
                    })
                    .collect();
                st.screen = Screen::Main(MainTab::History);
            }
        }
        "browse" | "browse-ext" | "extensions" | "extensions-empty" => {
            st.sources = vec![src(1, "Northwind Reader", "en"), src(2, "Lantern Scans", "en"), src(3, "Paper Moon", "all"), src(4, "Quill and Ink", "es"), src(6, "Harbor Light", "ja"), src(7, "Copper Page", "en"), src(8, "Fable Shelf", "fr")];
            st.settings.pinned_sources = vec![1, 2];
            st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example repo".into() }];
            st.repo_extensions = extensions(if o.page == "extensions-empty" { "none" } else { &o.ext }, kind);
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
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Categories);
            if o.page == "add-category" {
                st.set_keyboard_height(if o.keyboard { 300.0 * dv.d } else { 0.0 });
                st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add Category".into(), hint: "Name".into(), initial: String::new() });
                st.sync_prompt();
            }
        }
        "repos" => {
            st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example repo".into() }];
            st.repo_extensions = extensions(&o.ext, kind);
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Extensions);
        }
        "languages" => {
            st.sources = vec![src(1, "Northwind Reader", "en"), src(3, "Paper Moon", "all"), src(4, "Quill and Ink", "es"), src(6, "Harbor Light", "ja"), src(8, "Fable Shelf", "fr")];
            st.repo_extensions = extensions("current", kind);
            st.screen = Screen::Main(MainTab::More);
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
            let spec: [(i64, i64); 9] = [(107, 0), (106, 3), (105, 10), (104, 17), (103, 24), (102, 40), (101, 41), (100, 60), (99, 80)];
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
            st.history_dialog = Some(HistoryDialog { count: 1, title: "Delete this download?".into(), text: "Lantern Harbor, Chapter 106 comes off this phone. You can download it again later.".into(), go: "Delete".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
        }
        "text-question" => {
            st.screen = Screen::Main(MainTab::More);
            st.set_keyboard_height(if o.keyboard { 300.0 * dv.d } else { 0.0 });
            st.cmds.push(AppCmd::PromptPrivateSetup { error: "The two passwords didn't match. Try again.".into() });
            st.sync_prompt();
        }
        "library-filter" => {
            fill_library(&db, &mut st, o, 30);
            st.screen = Screen::Main(MainTab::Library);
            st.lib_sheet_open = true;
            st.lib_sheet_tab = LibSheetTab::Filter;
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
                st.open_reader_settings();
            }
            apply(&mut st, o);
            st.cmds.clear();
        }
        other => panic!("no such page: {other}"),
    }
    (db, st)
}

fn render(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState, o: &Opt) -> (u32, u32, Vec<u8>, Vec<Instance>) {
    let size = (st.window_w() as u32, st.height as u32);
    let d = st.density;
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
            if i >= 3 && !r.wants_redraw() && !st.spinner_drawn {
                break;
            }
        }
    };
    go(st, r, pages, &mut batch, 40);
    if o.scroll > 0.0 || o.pill {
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
    /// From the card's foot to the baseline of the next section label.
    pub to_next_label: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct PageAudit {
    /// Label baseline to the card under it, one per section label.
    pub labels: Vec<f32>,
    pub cards: Vec<CardPads>,
}

struct Line {
    x0: f32,
    top: f32,
    base: f32,
}

/// Reads the spaces off what a frame drew: the cards (filled rounded boxes the width of the page
/// less its two margins, in the colour that covers most area), the letters in and out of them, and
/// the labels (letters outside the cards that start at the card text line, 32 in).
pub fn audit_page(st: &AppState, inst: &[Instance]) -> PageAudit {
    let d = st.density;
    let side = 16.0;
    let (win_w, hb, bar) = (st.width / d, st.header_bottom() / d, st.bottom_bar_top() / d);
    let dp = |i: &Instance| [i.rect[0] / d, i.rect[1] / d, i.rect[2] / d, i.rect[3] / d];
    let shape = |i: &Instance| i.params[3] == KIND_SHAPE;
    let cands: Vec<(&Instance, [f32; 4])> = inst
        .iter()
        .filter(|i| shape(i) && i.params[1] == 0.0 && i.color[3] > 0.95)
        .map(|i| (i, dp(i)))
        .filter(|(_, r)| (r[2] - (win_w - 2.0 * side)).abs() < 1.0 && (r[0] - side).abs() < 1.0 && r[3] >= 40.0)
        .collect();
    let key = |c: &[f32; 4]| ((c[0] * 255.0) as i32, (c[1] * 255.0) as i32, (c[2] * 255.0) as i32);
    let mut area: std::collections::HashMap<(i32, i32, i32), f32> = Default::default();
    for (i, r) in &cands {
        *area.entry(key(&i.color)).or_default() += r[2] * r[3];
    }
    let Some((&best, _)) = area.iter().max_by(|a, b| a.1.total_cmp(b.1)) else { return PageAudit::default() };
    let mut cards: Vec<[f32; 4]> = cands.iter().filter(|(i, _)| key(&i.color) == best).map(|(_, r)| *r).collect();
    cards.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[3].total_cmp(&b[3])));
    cards.dedup_by(|a, b| (a[1] - b[1]).abs() < 0.2 && (a[3] - b[3]).abs() < 0.2);
    let inside = |r: &[f32; 4], c: &[f32; 4]| {
        let (cx, cy) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        cx >= c[0] && cx <= c[0] + c[2] && cy >= c[1] && cy <= c[1] + c[3]
    };
    // What is drawn inside each card: letters, pictures, small shapes (no rules, no backgrounds).
    let mut out = PageAudit::default();
    for c in &cards {
        let mut top = f32::MAX;
        let (mut bottom, mut left, mut right) = (f32::MIN, f32::MAX, f32::MIN);
        for i in inst {
            let r = dp(i);
            let kind = i.params[3];
            // Shadows and glows (a switch knob's) are not content.
            let ok = kind == KIND_GLYPH || (kind == KIND_SHAPE && i.params[2] == 0.0) || kind == 1.0;
            let big = r[2] >= c[2] - 2.0 || (r[3] < 2.5 && r[2] > 0.4 * c[2]);
            if !ok || big || r[2] * r[3] == 0.0 || !inside(&r, c) {
                continue;
            }
            top = top.min(r[1]);
            bottom = bottom.max(r[1] + r[3]);
            left = left.min(r[0]);
            // The right space is the end control's (a mark, a switch, a button), not the length of a text.
            if kind != KIND_GLYPH {
                right = right.max(r[0] + r[2]);
            }
        }
        if top == f32::MAX {
            continue;
        }
        // A card cut by the header or the bar has no true top or foot.
        let cut_top = c[1] < hb - 0.5;
        let cut_bottom = c[1] + c[3] > bar + 0.5;
        out.cards.push(CardPads {
            top: (!cut_top).then_some(top - c[1]),
            bottom: (!cut_bottom).then_some(c[1] + c[3] - bottom),
            left: left - c[0],
            // An end control sits within a short way of the edge; a lone shape at the left is not one.
            right: (right > f32::MIN).then_some(c[0] + c[2] - right).filter(|r| *r < 40.0),
            to_next_label: None,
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
        if next_line.is_some_and(|t| t < cards[ci][1]) || !(31.0..=36.0).contains(&l.x0) {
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

/// The kinds of number the audit compares across pages.
const KINDS: [&str; 6] = ["label to card", "top", "bottom", "left", "right", "card to label"];

fn values(a: &PageAudit) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, f32)> = a.labels.iter().map(|x| (0, *x)).collect();
    for c in &a.cards {
        v.extend(c.top.map(|x| (1, x)));
        v.extend(c.bottom.map(|x| (2, x)));
        v.push((3, c.left));
        v.extend(c.right.map(|x| (4, x)));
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
            if kind != 1 && kind != 2 && (x - m[kind]).abs() > 1.25 {
                out.push((name.clone(), KINDS[kind], x, m[kind]));
            }
        }
        for c in &a.cards {
            if let (Some(t), Some(b)) = (c.top, c.bottom) {
                if (t - b).abs() > 1.25 {
                    out.push((name.clone(), "top differs from bottom", t, b));
                }
            }
        }
    }
    out
}

/// The pages that hold cards, drawn whole on a tall phone, with their spaces.
pub fn audit_all(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, look: Look) -> Vec<(String, PageAudit)> {
    let mut all = Vec::new();
    // Pages whose picture is a sheet, a question or a message over another page, or only buttons.
    const OVER: [&str; 9] = ["alert", "text-question", "reader-settings", "library-filter", "toast", "toast-undo", "video-error", "library-empty", "library"];
    for p in PAGES.iter().filter(|p| !OVER.contains(p)) {
        for (suffix, o) in [("", Opt { page: (*p).into(), size: "tall".into(), look, ..Opt::default() })] {
            let (mut st, _) = {
                let (_db, st) = setup(&o);
                (st, ())
            };
            let (_, _, _, inst) = render(gl, r, pages, &mut st, &o);
            all.push((format!("{p}{suffix}"), audit_page(&st, &inst)));
        }
    }
    // The pages with an extension list in its other states.
    for (name, page, ext) in [("extensions-updates", "extensions", "updates"), ("repos-updates", "repos", "updates")] {
        let o = Opt { page: page.into(), ext: ext.into(), size: "tall".into(), look, ..Opt::default() };
        let (_db, mut st) = setup(&o);
        let (_, _, _, inst) = render(gl, r, pages, &mut st, &o);
        all.push((name.to_string(), audit_page(&st, &inst)));
    }
    all
}

fn print_audit(all: &[(String, PageAudit)]) {
    let m = majority(all);
    let f = |x: f32, kind: usize| if kind != 1 && kind != 2 && (x - m[kind]).abs() > 1.25 { format!("{x:.1}*") } else { format!("{x:.1}") };
    println!("majority (dp): label baseline to card {:.1} | card top {:.1} | card bottom {:.1} | left {:.1} | right {:.1} | card to next label baseline {:.1}", m[0], m[1], m[2], m[3], m[4], m[5]);
    println!("a * marks a value more than 1 dp from its kind's majority, or a card whose top and bottom differ by more than 1 dp (top and bottom follow the rows, so they are only compared with each other)\n");
    for (name, a) in all {
        if a.labels.is_empty() && a.cards.is_empty() {
            println!("{name}: no cards");
            continue;
        }
        let labels: Vec<String> = a.labels.iter().map(|x| f(*x, 0)).collect();
        println!("{name}: labels [{}]", labels.join(" "));
        for (i, c) in a.cards.iter().enumerate() {
            let opt = |v: Option<f32>, k: usize| v.map_or("-".to_string(), |x| f(x, k));
            let asym = c.top.zip(c.bottom).is_some_and(|(t, b)| (t - b).abs() > 1.25);
            println!("  card {i}: top {} bottom {}{} left {} right {} to next label {}", opt(c.top, 1), opt(c.bottom, 2), if asym { "*" } else { "" }, f(c.left, 3), opt(c.right, 4), opt(c.to_next_label, 5));
        }
    }
    println!("\n{} flagged", flags(all).len());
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
            "--scroll" => o.scroll = val().parse().expect("--scroll takes dp"),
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
        "audit" => {
            let look = if args.iter().any(|a| a == "classic") { Look::Classic } else { Look::Modern };
            let all = audit_all(&gl, &mut r, &mut pages, look);
            print_audit(&all);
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
