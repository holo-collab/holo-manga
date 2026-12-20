//! Rendered screen-shape guard tests: draws real frames across phone, notched iPhone,
//! Dynamic Island iPhone, foldable, desktop, and landscape shapes in Modern dark, Modern light,
//! and Classic dark, asserting nothing interactive or fixed sits under safe areas or off-screen.

use manga_core::db::MangaDb;
use manga_core::model::{Look, MangaItem, SourceInfo, ThemeMode};
use manga_core::ui::modal_samples::{modal_sample, SampleSetup};
use manga_core::ui::{AppState, Lacks, MainTab, ModalKind, Screen, SettingsSection, SetupPage, SetupRestored, ToastAction, VERTICAL_BAR_TRAILING};
use manga_draw::batch::{Batch, Instance, KIND_GLYPH, KIND_SHAPE};
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::draw_ui::draw_app;

#[derive(Clone, Copy)]
struct Shape {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    left: f32,
    right: f32,
    desktop: bool,
    iphone: bool,
    landscape: bool,
    vbar: u8,
}

const PORTRAIT_SHAPES: &[Shape] = &[
    Shape { name: "android-small", w: 320.0, h: 568.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-mini", w: 375.0, h: 812.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-pro", w: 390.0, h: 844.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-16-pro-max", w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-cover", w: 466.0, h: 678.0, d: 3.0, top: 0.0, bot: 21.0, left: 0.0, right: 84.0, desktop: false, iphone: true, landscape: false, vbar: VERTICAL_BAR_TRAILING },
    Shape { name: "iphone-duo-unfolded-port", w: 669.0, h: 951.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-unfolded-land", w: 951.0, h: 669.0, d: 3.0, top: 24.0, bot: 21.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "android-frac", w: 412.0, h: 915.0, d: 2.625, top: 32.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-tall", w: 360.0, h: 880.0, d: 3.0, top: 36.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-fold", w: 691.2, h: 829.44, d: 1.5625, top: 28.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "desktop", w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false, landscape: false, vbar: 0 },
];

const LANDSCAPE_SHAPES: &[Shape] = &[
    Shape { name: "iphone-13-pro-land", w: 844.0, h: 390.0, d: 3.0, top: 0.0, bot: 21.0, left: 47.0, right: 47.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "iphone-16-pro-max-land", w: 956.0, h: 440.0, d: 3.0, top: 0.0, bot: 21.0, left: 62.0, right: 62.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "android-small-land", w: 568.0, h: 320.0, d: 2.0, top: 0.0, bot: 0.0, left: 24.0, right: 48.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
    Shape { name: "android-std-land", w: 720.0, h: 360.0, d: 3.0, top: 0.0, bot: 16.0, left: 28.0, right: 0.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
];

const ALL_IPHONE_SHAPES: &[Shape] = &[
    Shape { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-mini", w: 375.0, h: 812.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-pro", w: 390.0, h: 844.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-15", w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-16-pro", w: 402.0, h: 874.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-11", w: 414.0, h: 896.0, d: 2.0, top: 48.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-14-plus", w: 428.0, h: 926.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-15-pro-max", w: 430.0, h: 932.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-16-pro-max", w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-cover", w: 466.0, h: 678.0, d: 3.0, top: 0.0, bot: 21.0, left: 0.0, right: 84.0, desktop: false, iphone: true, landscape: false, vbar: VERTICAL_BAR_TRAILING },
    Shape { name: "iphone-duo-unfolded-port", w: 669.0, h: 951.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-unfolded-land", w: 951.0, h: 669.0, d: 3.0, top: 24.0, bot: 21.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-se-land", w: 667.0, h: 375.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "iphone-13-pro-land", w: 844.0, h: 390.0, d: 3.0, top: 0.0, bot: 21.0, left: 47.0, right: 47.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "iphone-16-pro-max-land", w: 956.0, h: 440.0, d: 3.0, top: 0.0, bot: 21.0, left: 62.0, right: 62.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
];

const ALL_ANDROID_SHAPES: &[Shape] = &[
    Shape { name: "android-small", w: 320.0, h: 568.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "phone", w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-frac", w: 412.0, h: 915.0, d: 2.625, top: 32.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-tall", w: 360.0, h: 880.0, d: 3.0, top: 36.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-fold", w: 691.2, h: 829.44, d: 1.5625, top: 28.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-small-land", w: 568.0, h: 320.0, d: 2.0, top: 0.0, bot: 0.0, left: 24.0, right: 48.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
    Shape { name: "android-std-land", w: 720.0, h: 360.0, d: 3.0, top: 0.0, bot: 16.0, left: 28.0, right: 0.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
];

fn configure(st: &mut AppState, s: &Shape, look: Look, dark: bool) {
    st.set_base_density(s.d);
    st.width = s.w * s.d;
    st.height = s.h * s.d;
    st.top_ins = s.top * s.d;
    st.bot_ins = s.bot * s.d;
    st.left_ins = s.left * s.d;
    st.right_ins = s.right * s.d;
    st.vertical_bar_edge = s.vbar;
    st.desktop = s.desktop;
    st.settings.look = look;
    st.settings.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    st.settings.frosted_glass = true;
    if s.iphone {
        st.keyboard_shows_page = true;
        st.bands_to_screen_edges = true;
        if !st.platform_lacks.contains(&Lacks::BackgroundBackup) {
            st.platform_lacks.push(Lacks::BackgroundBackup);
        }
    }
    st.set_window_width(s.w * s.d);
}

fn render_settled(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, st: &mut AppState) -> Vec<Instance> {
    let mut batch = Batch::new();
    manga_platform::render::settle_frames(20, |_| {
        st.advance_motion_ms(100.0);
        draw_app(gl, r, pages, &mut batch, st);
        r.wants_redraw()
    });
    batch.instances().to_vec()
}

fn gpu() -> Option<(Gl, Renderer, PagePass)> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some((gl, r, pages))
}

fn check_glyphs_in_rect(errs: &mut Vec<String>, ctx: &str, inst: &[Instance], win_w: f32, win_h: f32, left: f32, right: f32, top: f32, bot: f32) {
    let eps = 2.0;
    for i in inst {
        if i.color[3] <= 0.01 || i.rect[2] <= 0.0 || i.rect[3] <= 0.0 {
            continue;
        }
        let kind = i.params[3];
        if kind != KIND_GLYPH {
            continue;
        }
        let [x, y, w, h] = i.rect;
        if x < left - eps || x + w > win_w - right + eps || y < top - eps || y + h > win_h - bot + eps {
            errs.push(format!("{ctx}: glyph ({x:.1},{y:.1},{w:.1},{h:.1}) outside safe area [{left:.1}..{:.1}, {top:.1}..{:.1}]", win_w - right, win_h - bot));
            break;
        }
    }
}

fn check_shapes_in_bounds(errs: &mut Vec<String>, ctx: &str, inst: &[Instance], win_w: f32, win_h: f32, check_top: bool, check_bottom: bool) {
    let eps = 2.0;
    for i in inst {
        if i.color[3] <= 0.01 || i.rect[2] <= 0.0 || i.rect[3] <= 0.0 {
            continue;
        }
        if i.params[3] != KIND_SHAPE {
            continue;
        }
        // Shadows/glows (params[2] > 0) intentionally bloom slightly around bars/buttons.
        if i.params[2] > 0.0 {
            continue;
        }
        let [x, y, w, h] = i.rect;
        let bad_top = check_top && y < -eps;
        let bad_bottom = check_bottom && y + h > win_h + eps;
        if x < -eps || x + w > win_w + eps || bad_top || bad_bottom {
            errs.push(format!("{ctx}: shape ({x:.1},{y:.1},{w:.1},{h:.1}) off-screen {win_w:.1}x{win_h:.1}"));
            break;
        }
    }
}

fn check_modal_safe(errs: &mut Vec<String>, ctx: &str, st: &AppState) {
    if let Some((_k, mut r)) = st.modal_shape() {
        let eps = 1.0;
        r.x += st.frame_shift();
        let left = st.left_ins;
        let right = st.window_w() - st.right_ins;
        if r.x < left - eps || r.x + r.w > right + eps || r.y < st.top_ins - eps || r.y + r.h > st.height - st.bot_ins + eps {
            errs.push(format!("{ctx}: modal ({:.1},{:.1},{:.1},{:.1}) violates safe area [{left:.1}..{right:.1}, {:.1}..{:.1}]", r.x, r.y, r.w, r.h, st.top_ins, st.height - st.bot_ins));
        }
    }
}

#[test]
fn rendered_setup_and_media_clear_safe_areas_across_shapes() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let mut errs = Vec::new();
    for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        for s in PORTRAIT_SHAPES {
            for page in [SetupPage::Welcome, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
                let db = MangaDb::open_in_memory().unwrap();
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look, dark);
                st.settings.setup_done = false;
                st.settings.setup_langs_seeded = true;
                st.settings.source_langs = vec!["en".into(), "ja".into()];
                st.setup_free_bytes = Some(48_000_000_000);
                if page == SetupPage::Restored {
                    st.setup_restored = Some(SetupRestored { manga: 12, anime: 2, categories: 3, sites: 1, ..Default::default() });
                }
                st.screen = Screen::Setup(page);
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} setup {:?}", s.name, look, dark, page);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
                let _ = db;
            }
        }
        for s in PORTRAIT_SHAPES.iter().chain(LANDSCAPE_SHAPES.iter()) {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
            // Reader HUD + ReaderSheet
            for sheet in [false, true] {
                let (_db, mut st) = modal_sample(ModalKind::ReaderSheet, setup);
                configure(&mut st, s, look, dark);
                st.reader_sheet_open = sheet;
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} reader(sheet={sheet})", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
            }
            // Player HUD
            {
                let (_db, mut st) = modal_sample(ModalKind::Versions, setup);
                configure(&mut st, s, look, dark);
                st.jump_open = false;
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} player", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
            }
        }
    }
    assert!(errs.is_empty(), "rendered safe-area violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn rendered_pages_and_modals_keep_bars_and_buttons_clear_across_shapes() {
    let Some((gl, mut r, mut pages)) = gpu() else { return eprintln!("no graphics card: skipped") };
    let mut errs = Vec::new();
    for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        for s in PORTRAIT_SHAPES {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
            // Main tabs + toast
            for tab in [MainTab::Library, MainTab::Updates, MainTab::More] {
                let (_db, mut st) = modal_sample(ModalKind::LibraryPanel, setup);
                st.lib_sheet_open = false;
                st.screen = Screen::Main(tab);
                configure(&mut st, s, look, dark);
                st.toast_with("Marked 4 chapters as read", ToastAction::UndoMarkRead);
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} {:?}", s.name, look, dark, tab);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
                if st.floating_bar() || (!st.desktop && st.bar_tab().is_some() && !st.use_nav_rail()) {
                    let bar = st.nav_bar_rect();
                    if bar.y + bar.h > st.height - st.bot_ins + 0.5 {
                        errs.push(format!("{ctx}: nav_bar bottom {:.1} > {:.1}", bar.y + bar.h, st.height - st.bot_ins));
                    }
                }
            }
            // Subpages + modals
            for kind in [ModalKind::History, ModalKind::DownloadSheet, ModalKind::LibraryPanel, ModalKind::Migrate, ModalKind::TrackSheet] {
                let (_db, mut st) = modal_sample(kind, setup);
                configure(&mut st, s, look, dark);
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} {:?}", s.name, look, dark, kind);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
                check_modal_safe(&mut errs, &ctx, &st);
            }
            // Settings & Appearance
            for scr in [Screen::Settings, Screen::SettingsSub(SettingsSection::Appearance), Screen::SettingsSub(SettingsSection::DataStorage)] {
                let db = MangaDb::open_in_memory().unwrap();
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look, dark);
                st.settings.setup_done = true;
                st.sources = vec![SourceInfo { id: 1, name: "Example".into(), lang: "en".into(), ..Default::default() }];
                let m = db.upsert_manga(&MangaItem { source_id: 1, url: "/m".into(), title: "Title".into(), in_library: true, ..Default::default() }).unwrap();
                let _ = m;
                st.screen = scr.clone();
                st.fit_frame();
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} {:?}", s.name, look, dark, scr);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
            }
        }
    }
    assert!(errs.is_empty(), "rendered page/modal violations ({}):\n{}", errs.len(), errs.join("\n"));
}

fn check_rendered_step2_shapes(shapes: &[Shape]) -> Vec<String> {
    use manga_core::addons::Addon;
    use manga_core::model::ExtensionRepo;
    use manga_core::player::PlayerPanel;
    use manga_core::ui::{BrowseSubTab, TitleMenu};
    use manga_core::ui::modal_samples::file_tracks_player;

    let Some((gl, mut r, mut pages)) = gpu() else {
        eprintln!("no graphics card: skipped");
        return Vec::new();
    };
    let mut errs = Vec::new();
    for (look, dark) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)] {
        for s in shapes {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: false };

            // 1. Player failure card & slow-source card
            for (tag, err_text) in [
                ("player-error", "This computer's video player can't show this video's format."),
                ("player-slow", "The site stopped answering this video"),
            ] {
                let (_db, mut st) = modal_sample(ModalKind::Versions, setup);
                st.jump_open = false;
                configure(&mut st, s, look, dark);
                if let Some(p) = st.player.as_mut() {
                    p.loading = false;
                    p.buffering = false;
                    p.playing = false;
                    p.osd_visible = true;
                    p.osd_until = u64::MAX;
                    p.error = Some(err_text.to_string());
                }
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} {tag}", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
            }

            // 2. Player Audio row (PlayerPanel) & "Subtitles and sound" list (Subtitles)
            {
                let (_db, mut st) = file_tracks_player(setup);
                configure(&mut st, s, look, dark);
                if let Some(p) = st.player.as_mut() {
                    p.drawer_open = true;
                    p.panel = PlayerPanel::Menu;
                }
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} player-audio-row", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
                check_modal_safe(&mut errs, &ctx, &st);
            }
            {
                let (_db, mut st) = file_tracks_player(setup);
                configure(&mut st, s, look, dark);
                st.open_subtitles_list();
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} subtitles-and-sound", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, true);
                check_glyphs_in_rect(&mut errs, &ctx, &inst, st.window_w(), st.height, st.left_ins, st.right_ins, st.top_ins, st.bot_ins);
                check_modal_safe(&mut errs, &ctx, &st);
                if let (Some(l), Some(list)) = (st.jump_layout(), st.jump_rows()) {
                    if let Some(bar) = l.bar {
                        let pal = crate::media_draw::media_pal(&st);
                        let em = pal.px(crate::palette::Role::Heading, s.d);
                        let cem = pal.px(crate::palette::Role::RowDesc, s.d);
                        let title_full = r.measure(&list.title, em, f32::MAX, pal.weight(crate::palette::Role::Heading));
                        let cw = r.measure(&list.count, cem, l.panel.w * 0.5, pal.weight(crate::palette::Role::RowDesc));
                        let count_x = l.panel.x + l.panel.w - manga_core::ui::glass_parts::SIDE_DP * s.d - cw;
                        if bar.title_x + title_full + 10.0 * s.d <= count_x {
                            let title_right = inst.iter()
                                .filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.01 && i.rect[1] >= bar.close.y && i.rect[1] + i.rect[3] <= bar.close.y + bar.close.h && i.rect[0] >= bar.title_x - 1.0 && i.rect[0] < count_x - 2.0)
                                .map(|i| i.rect[0] + i.rect[2])
                                .fold(0.0_f32, f32::max);
                            if title_right > count_x - 2.0 * s.d {
                                errs.push(format!("{ctx}: sheet title right {title_right:.1} collides with count_x {count_x:.1}"));
                            }
                        } else if title_full <= bar.title_w {
                            let title_right = inst.iter()
                                .filter(|i| i.params[3] == KIND_GLYPH && i.color[3] > 0.01 && i.rect[1] >= bar.close.y && i.rect[1] + i.rect[3] <= bar.close.y + 24.0 * s.d && i.rect[0] >= bar.title_x - 1.0)
                                .map(|i| i.rect[0] + i.rect[2])
                                .fold(0.0_f32, f32::max);
                            if title_right > bar.title_x + bar.title_w + 1.0 {
                                errs.push(format!("{ctx}: stacked sheet title right {title_right:.1} exceeds bar.title_w {:.1}", bar.title_x + bar.title_w));
                            }
                        }
                    }
                }
            }

            if s.landscape {
                continue;
            }

            // 3. Per-title "Translate from" menu
            {
                let (_db, mut st) = modal_sample(ModalKind::TitleMenu, setup);
                configure(&mut st, s, look, dark);
                st.open_title_menu(TitleMenu::TranslateFrom);
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} title-translate-from", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
                check_modal_safe(&mut errs, &ctx, &st);
            }

            // 4. Secure address lookup settings rows (Settings -> Library, scrolled to bottom)
            {
                let db = MangaDb::open_in_memory().unwrap();
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look, dark);
                st.settings.setup_done = true;
                st.screen = Screen::SettingsSub(SettingsSection::Library);
                st.scroll_y = 9999.0;
                st.fit_frame();
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} settings-secure-dns", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, false, false);
                if st.floating_bar() || (!st.desktop && st.bar_tab().is_some() && !st.use_nav_rail()) {
                    let bar = st.nav_bar_rect();
                    if bar.y + bar.h > st.height - st.bot_ins + 0.5 {
                        errs.push(format!("{ctx}: nav_bar bottom {:.1} > {:.1}", bar.y + bar.h, st.height - st.bot_ins));
                    }
                }
                let _ = db;
            }

            // 5. Extensions page with no network
            {
                let db = MangaDb::open_in_memory().unwrap();
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look, dark);
                st.settings.setup_done = true;
                st.screen = Screen::Main(MainTab::Browse);
                st.browse_subtab = BrowseSubTab::Extensions;
                st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                st.repo_extensions.clear();
                st.sources = vec![SourceInfo { id: 7, name: "Site A".into(), lang: "en".into(), pkg_name: "pkg.a".into(), ..Default::default() }];
                st.sync_installed_flags();
                st.fit_frame();
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} extensions-offline", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
                let _ = db;
            }

            // 6. Add-ons page
            {
                let db = MangaDb::open_in_memory().unwrap();
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look, dark);
                st.settings.setup_done = true;
                if s.iphone {
                    st.addons_unavailable = vec![Addon::Torrentio];
                } else {
                    st.addons.qualcomm_chip = true;
                    st.torrentio_ready = true;
                    st.addons.tio_update.offer = Some("1.2.0".into());
                    st.on_addon_disk(Addon::Torrentio, 42_000_000);
                }
                st.screen = Screen::Main(MainTab::More);
                st.open_addons();
                st.fit_frame();
                let inst = render_settled(&gl, &mut r, &mut pages, &mut st);
                let ctx = format!("{} {:?} dark={} addons", s.name, look, dark);
                check_shapes_in_bounds(&mut errs, &ctx, &inst, st.window_w(), st.height, true, false);
                let _ = db;
            }
        }
    }
    errs
}

#[test]
fn rendered_step2_pages_on_every_iphone_shape() {
    let errs = check_rendered_step2_shapes(ALL_IPHONE_SHAPES);
    assert!(errs.is_empty(), "rendered step2 iPhone violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn rendered_step2_pages_on_every_android_shape() {
    let errs = check_rendered_step2_shapes(ALL_ANDROID_SHAPES);
    assert!(errs.is_empty(), "rendered step2 Android violations ({}):\n{}", errs.len(), errs.join("\n"));
}
