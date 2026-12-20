//! Screen-shape guard tests: verifies across every phone/foldable/landscape/desktop shape
//! that nothing sits under safe areas, nothing goes off-screen, and bottom controls clear
//! the bottom inset.

use super::modal_samples::{modal_sample, SampleSetup};
use super::*;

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

const SHAPES: &[Shape] = &[
    Shape { name: "android-small", w: 320.0, h: 568.0, d: 2.0, top: 24.0, bot: 48.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "iphone-se", w: 375.0, h: 667.0, d: 2.0, top: 20.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-mini", w: 375.0, h: 812.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "phone", w: 360.0, h: 720.0, d: 3.0, top: 28.0, bot: 16.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "iphone-13-pro", w: 390.0, h: 844.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-15", w: 393.0, h: 852.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-16-pro", w: 402.0, h: 874.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-11", w: 414.0, h: 896.0, d: 2.0, top: 48.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "android-frac", w: 412.0, h: 915.0, d: 2.625, top: 32.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-tall", w: 360.0, h: 880.0, d: 3.0, top: 36.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "iphone-14-plus", w: 428.0, h: 926.0, d: 3.0, top: 47.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-15-pro-max", w: 430.0, h: 932.0, d: 3.0, top: 59.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-16-pro-max", w: 440.0, h: 956.0, d: 3.0, top: 62.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-cover", w: 466.0, h: 678.0, d: 3.0, top: 0.0, bot: 21.0, left: 0.0, right: 84.0, desktop: false, iphone: true, landscape: false, vbar: VERTICAL_BAR_TRAILING },
    Shape { name: "iphone-duo-unfolded-port", w: 669.0, h: 951.0, d: 3.0, top: 50.0, bot: 34.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "iphone-duo-unfolded-land", w: 951.0, h: 669.0, d: 3.0, top: 24.0, bot: 21.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "android-fold", w: 691.2, h: 829.44, d: 1.5625, top: 28.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "ipad-mini-port", w: 744.0, h: 1133.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "ipad-pro-11-port", w: 834.0, h: 1194.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "ipad-pro-11-land", w: 1194.0, h: 834.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "ipad-pro-13-land", w: 1376.0, h: 1032.0, d: 2.0, top: 24.0, bot: 20.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: false, vbar: 0 },
    Shape { name: "android-tab-port", w: 800.0, h: 1280.0, d: 2.0, top: 24.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "android-tab-land", w: 1280.0, h: 800.0, d: 2.0, top: 24.0, bot: 24.0, left: 0.0, right: 0.0, desktop: false, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "desktop", w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: true, iphone: false, landscape: false, vbar: 0 },
    Shape { name: "iphone-se-land", w: 667.0, h: 375.0, d: 2.0, top: 0.0, bot: 0.0, left: 0.0, right: 0.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "iphone-13-pro-land", w: 844.0, h: 390.0, d: 3.0, top: 0.0, bot: 21.0, left: 47.0, right: 47.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "iphone-16-pro-max-land", w: 956.0, h: 440.0, d: 3.0, top: 0.0, bot: 21.0, left: 62.0, right: 62.0, desktop: false, iphone: true, landscape: true, vbar: 0 },
    Shape { name: "android-small-land", w: 568.0, h: 320.0, d: 2.0, top: 0.0, bot: 0.0, left: 24.0, right: 48.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
    Shape { name: "android-std-land", w: 720.0, h: 360.0, d: 3.0, top: 0.0, bot: 16.0, left: 28.0, right: 0.0, desktop: false, iphone: false, landscape: true, vbar: 0 },
];

fn configure(st: &mut AppState, s: &Shape, look: Look) {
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

fn check_safe_rect(errs: &mut Vec<String>, ctx: &str, label: &str, r: Rect, st: &AppState) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let eps = 0.5;
    let shift = if matches!(st.screen, Screen::Reader | Screen::Player | Screen::Setup(_)) { 0.0 } else { st.frame_shift() };
    let wx = r.x + shift;
    let win_w = st.window_w();
    if wx < st.left_ins - eps || wx + r.w > win_w - st.right_ins + eps {
        errs.push(format!("{ctx} [{label}] x={:.1}..{:.1} violates horizontal safe area [{:.1}..{:.1}] (win_w={:.1})", wx, wx + r.w, st.left_ins, win_w - st.right_ins, win_w));
    }
    if r.y < st.top_ins - eps || r.y + r.h > st.height - st.bot_ins + eps {
        errs.push(format!("{ctx} [{label}] y={:.1}..{:.1} violates vertical safe area [{:.1}..{:.1}] (h={:.1})", r.y, r.y + r.h, st.top_ins, st.height - st.bot_ins, st.height));
    }
}

#[test]
fn setup_pages_stay_inside_safe_areas_on_every_shape() {
    let mut errs = Vec::new();
    for s in SHAPES.iter().filter(|s| !s.landscape) {
        for look in [Look::Modern, Look::Classic] {
            let db = MangaDb::open_in_memory().unwrap();
            for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
                let mut st = AppState::new(s.d);
                configure(&mut st, s, look);
                st.settings.look = look;
                st.settings.setup_done = false;
                st.settings.setup_langs_seeded = true;
                st.setup_free_bytes = Some(48_000_000_000);
                if page == SetupPage::Restored {
                    st.setup_restored = Some(SetupRestored { manga: 12, anime: 2, categories: 3, sites: 1, ..Default::default() });
                }
                st.screen = Screen::Setup(page);
                let l = st.setup_layout();
                let ctx = format!("{} {:?} {:?}", s.name, look, page);
                check_safe_rect(&mut errs, &ctx, "primary", l.primary, &st);
                if let Some(r) = l.secondary {
                    check_safe_rect(&mut errs, &ctx, "secondary", r, &st);
                }
                if let Some(r) = l.tertiary {
                    check_safe_rect(&mut errs, &ctx, "tertiary", r, &st);
                }
                if let Some(r) = l.skip {
                    check_safe_rect(&mut errs, &ctx, "skip", r, &st);
                }
                if page.step().is_some() {
                    check_safe_rect(&mut errs, &ctx, "counter", l.counter, &st);
                    check_safe_rect(&mut errs, &ctx, "dots", l.dots, &st);
                }
                if l.view_bottom > l.primary.y + 0.5 {
                    errs.push(format!("{ctx}: view_bottom {:.1} > primary.y {:.1}", l.view_bottom, l.primary.y));
                }
                for (r, hit) in st.setup_hits() {
                    check_safe_rect(&mut errs, &ctx, &format!("hit:{hit:?}"), r, &st);
                }
            }
            let _ = db;
        }
    }
    assert!(errs.is_empty(), "setup shape violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn main_tabs_subpages_headers_bars_and_toasts_clear_safe_areas() {
    let mut errs = Vec::new();
    let screens = [
        Screen::Main(MainTab::Library),
        Screen::Main(MainTab::Updates),
        Screen::Main(MainTab::History),
        Screen::Main(MainTab::Browse),
        Screen::Main(MainTab::More),
        Screen::Settings,
        Screen::SettingsSub(SettingsSection::Appearance),
        Screen::SettingsSub(SettingsSection::DataStorage),
        Screen::Downloads,
        Screen::Categories,
        Screen::Languages,
        Screen::Extensions,
        Screen::UpdateErrors,
    ];
    for s in SHAPES.iter().filter(|s| !s.landscape) {
        for look in [Look::Modern, Look::Classic] {
            let db = MangaDb::open_in_memory().unwrap();
            let mut st = AppState::new(s.d);
            configure(&mut st, s, look);
            st.settings.look = look;
            st.settings.setup_done = true;
            st.toast_with("Marked 4 chapters as read", ToastAction::UndoMarkRead);
            for scr in &screens {
                st.screen = scr.clone();
                st.fit_frame();
                let ctx = format!("{} {:?} {:?}", s.name, look, scr);
                let h = st.header_rects();
                if let Some(lead) = h.lead {
                    check_safe_rect(&mut errs, &ctx, "header.lead", lead, &st);
                }
                if let Some(tr) = h.trailing {
                    check_safe_rect(&mut errs, &ctx, "header.trailing", tr, &st);
                }
                for i in 0..h.n_boxes {
                    let b = h.boxes[i];
                    if b.x < h.title_x - 0.5 {
                        errs.push(format!("{ctx}: header box {i} overlaps title"));
                    }
                }
                if st.floating_bar() || (!st.desktop && st.bar_tab().is_some() && !st.use_nav_rail()) {
                    let bar = st.nav_bar_rect();
                    check_safe_rect(&mut errs, &ctx, "nav_bar", bar, &st);
                }
                if let Some((pill, act)) = st.toast_pill_rects() {
                    check_safe_rect(&mut errs, &ctx, "toast_pill", pill, &st);
                    if let Some(a) = act {
                        check_safe_rect(&mut errs, &ctx, "toast_action", a, &st);
                    }
                }
                if let Some((card, btn)) = st.toast_action_rects() {
                    check_safe_rect(&mut errs, &ctx, "toast_card", card, &st);
                    check_safe_rect(&mut errs, &ctx, "toast_btn", btn, &st);
                }
            }
            let _ = db;
        }
    }
    assert!(errs.is_empty(), "screen bar/header/toast violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn reader_and_player_clear_safe_areas_in_portrait_and_landscape() {
    let mut errs = Vec::new();
    for s in SHAPES {
        for look in [Look::Modern, Look::Classic] {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
            // Reader
            {
                let (_db, mut st) = modal_sample(ModalKind::Jump, setup);
                st.jump_open = false;
                configure(&mut st, s, look);
                let ctx = format!("{} {:?} reader", s.name, look);
                let tb = st.reader_top_bar();
                let bb = st.reader_bottom_bar();
                if look == Look::Modern {
                    check_safe_rect(&mut errs, &ctx, "reader_top_bar", tb, &st);
                    check_safe_rect(&mut errs, &ctx, "reader_top_back", st.reader_top_back(), &st);
                    check_safe_rect(&mut errs, &ctx, "reader_top_capsule", st.reader_top_capsule(), &st);
                    check_safe_rect(&mut errs, &ctx, "reader_bottom_bar", bb, &st);
                }
                let top = st.reader_top_buttons(true);
                check_safe_rect(&mut errs, &ctx, "reader.back", top.back, &st);
                check_safe_rect(&mut errs, &ctx, "reader.settings", top.settings, &st);
                if let Some(t) = top.translate {
                    check_safe_rect(&mut errs, &ctx, "reader.translate", t, &st);
                }
                if let Some(l) = top.list {
                    check_safe_rect(&mut errs, &ctx, "reader.list", l, &st);
                }
                check_safe_rect(&mut errs, &ctx, "reader.ch_left", st.reader_chapter_button(true), &st);
                check_safe_rect(&mut errs, &ctx, "reader.ch_right", st.reader_chapter_button(false), &st);
                check_safe_rect(&mut errs, &ctx, "reader.bar", st.reader_bar(), &st);
            }
            // Player
            {
                let (_db, mut st) = modal_sample(ModalKind::Versions, setup);
                st.jump_open = false;
                configure(&mut st, s, look);
                let ctx = format!("{} {:?} player", s.name, look);
                if look == Look::Modern {
                    check_safe_rect(&mut errs, &ctx, "player_top_bar", st.player_top_bar(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_top_back", st.player_top_back(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_top_capsule", st.player_top_capsule(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_bottom_bar", st.player_bottom_bar(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_settings", st.player_settings_rect(), &st);
                    if st.player_shows_subs_button() {
                        check_safe_rect(&mut errs, &ctx, "player_subs", st.player_subs_rect(), &st);
                    }
                    if st.player_shows_list() {
                        check_safe_rect(&mut errs, &ctx, "player_list", st.player_list_rect(), &st);
                    }
                } else {
                    check_safe_rect(&mut errs, &ctx, "player_back", st.player_back_rect(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_lock", st.player_lock_rect(), &st);
                    check_safe_rect(&mut errs, &ctx, "player_quality", st.player_quality_rect(), &st);
                }
                if st.player_rotate_on_bar() {
                    check_safe_rect(&mut errs, &ctx, "player_rotate", st.player_rotate_rect(), &st);
                }
                check_safe_rect(&mut errs, &ctx, "player_seekbar", st.player_seekbar_rect(), &st);
                check_safe_rect(&mut errs, &ctx, "player_play", st.player_play_rect(), &st);
                check_safe_rect(&mut errs, &ctx, "player_skip_prev", st.player_skip_rect(-1), &st);
                check_safe_rect(&mut errs, &ctx, "player_skip_next", st.player_skip_rect(1), &st);
                check_safe_rect(&mut errs, &ctx, "player_error", st.player_error_rect(), &st);
                let (tx, room) = st.player_title_room();
                if tx < st.left_ins - 0.5 || tx + room > st.width - st.right_ins + 0.5 {
                    errs.push(format!("{ctx}: player title room {tx:.1}+{room:.1} exceeds safe area"));
                }
            }
        }
    }
    assert!(errs.is_empty(), "reader/player shape violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn modals_stay_inside_safe_areas_on_every_shape() {
    let mut errs = Vec::new();
    for s in SHAPES {
        for look in [Look::Modern, Look::Classic] {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
            for kind in ModalKind::ALL {
                if s.landscape && !matches!(kind, ModalKind::Jump | ModalKind::PlayerPanel | ModalKind::ReaderSheet | ModalKind::Versions | ModalKind::Subtitles) {
                    continue;
                }
                let (_db, mut st) = modal_sample(kind, setup);
                configure(&mut st, s, look);
                if kind == ModalKind::ExtMenu {
                    let list = st.filtered_repo_extensions();
                    if let Some(ext) = list.iter().find(|e| e.installed_code > 0 && e.code > e.installed_code).cloned() {
                        let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
                        let i = list.iter().position(|e| e.pkg == ext.pkg).unwrap();
                        let (fx, fw) = st.ext_item_frame(i, counts);
                        let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
                        if let (_, Some(m)) = st.ext_row_buttons(fx, fw, row_top, true) {
                            let from = Rect::new(m.x, m.y + st.ext_body_top() - st.scroll_y, m.w, m.h);
                            st.cover_menu = None;
                            st.open_extension_menu(ext, from);
                        }
                    }
                }
                if let Some((_k, mut r)) = st.modal_shape() {
                    let ctx = format!("{} {:?} {:?}", s.name, look, kind);
                    let window_centred = matches!(kind, ModalKind::History | ModalKind::AddonQuestion | ModalKind::AddonSource | ModalKind::Notice | ModalKind::ExtRemove | ModalKind::TrackQuestion | ModalKind::LanQr);
                    if window_centred {
                        r.x += st.frame_shift();
                        let eps = 0.5;
                        if r.x < st.left_ins - eps || r.x + r.w > st.window_w() - st.right_ins + eps {
                            errs.push(format!("{ctx} [modal] window x={:.1}..{:.1} violates horizontal safe area [{:.1}..{:.1}]", r.x, r.x + r.w, st.left_ins, st.window_w() - st.right_ins));
                        }
                        if r.y < st.top_ins - eps || r.y + r.h > st.height - st.bot_ins + eps {
                            errs.push(format!("{ctx} [modal] window y={:.1}..{:.1} violates vertical safe area [{:.1}..{:.1}]", r.y, r.y + r.h, st.top_ins, st.height - st.bot_ins));
                        }
                    } else {
                        check_safe_rect(&mut errs, &ctx, "modal", r, &st);
                    }
                }
            }
        }
    }
    assert!(errs.is_empty(), "modal shape violations ({}):\n{}", errs.len(), errs.join("\n"));
}

fn check_step2_shapes<'a>(shapes: impl Iterator<Item = &'a Shape>) -> Vec<String> {
    use super::modal_samples::{file_tracks_player, library};
    let mut errs = Vec::new();
    for s in shapes {
        for look in [Look::Modern, Look::Classic] {
            let setup = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: false };

            // 1. Player failure card & slow-source card (with OSD controls visible)
            for (tag, err_text) in [
                ("player-error", "This computer's video player can't show this video's format."),
                ("player-slow", "The site stopped answering this video"),
            ] {
                let (_db, mut st) = modal_sample(ModalKind::Versions, setup);
                st.jump_open = false;
                configure(&mut st, s, look);
                let d = st.density;
                if let Some(p) = st.player.as_mut() {
                    p.loading = false;
                    p.buffering = false;
                    p.playing = false;
                    p.osd_visible = true;
                    p.osd_until = u64::MAX;
                    p.error = Some(err_text.to_string());
                }
                let lines = ((err_text.len() as f32 * 6.5 * d) / ((st.player_error_rect().w - 2.0 * st.player_error_pad()).max(1.0))).ceil() as usize;
                st.note_player_error_lines(lines.max(1));
                let ctx = format!("{} {:?} {tag}", s.name, look);
                let card = st.player_error_rect();
                let btn = st.player_error_button_rect();
                check_safe_rect(&mut errs, &ctx, "player_error_card", card, &st);
                check_safe_rect(&mut errs, &ctx, "player_error_button", btn, &st);
                if btn.y + btn.h > card.y + card.h - st.player_error_pad() + 0.5 {
                    errs.push(format!("{ctx}: error button bottom exceeds padded card bottom"));
                }
            }

            // 2. Player Audio row (PlayerPanel) & "Subtitles and sound" list (Subtitles)
            {
                let (_db, mut st) = file_tracks_player(setup);
                configure(&mut st, s, look);
                if let Some(p) = st.player.as_mut() {
                    p.drawer_open = true;
                    p.panel = crate::player::PlayerPanel::Menu;
                }
                let ctx = format!("{} {:?} player-audio-row", s.name, look);
                assert!(st.player_panel_items().iter().any(|(n, _, _)| n == "Audio"), "{ctx}: Audio row missing");
                if let Some((_, r)) = st.modal_shape() {
                    check_safe_rect(&mut errs, &ctx, "player_panel", r, &st);
                }
            }
            {
                let (_db, mut st) = file_tracks_player(setup);
                configure(&mut st, s, look);
                st.open_subtitles_list();
                let ctx = format!("{} {:?} subtitles-and-sound", s.name, look);
                assert_eq!(st.jump_rows().unwrap().title, "Subtitles and sound", "{ctx}");
                if let Some((_, r)) = st.modal_shape() {
                    check_safe_rect(&mut errs, &ctx, "subtitles_modal", r, &st);
                }
            }

            if s.landscape {
                continue;
            }

            // 3. Per-title "Translate from" menu
            {
                let (_db, mut st) = modal_sample(ModalKind::TitleMenu, setup);
                configure(&mut st, s, look);
                st.open_title_menu(TitleMenu::TranslateFrom);
                let ctx = format!("{} {:?} title-translate-from", s.name, look);
                if let Some(r) = st.title_menu_rect() {
                    check_safe_rect(&mut errs, &ctx, "translate_from_menu", r, &st);
                } else {
                    errs.push(format!("{ctx}: title_menu_rect missing"));
                }
            }

            // 4. Secure address lookup settings rows (Settings -> Library)
            {
                let (_db, mut st) = library(setup, 1);
                configure(&mut st, s, look);
                st.screen = Screen::SettingsSub(SettingsSection::Library);
                st.fit_frame();
                let ctx = format!("{} {:?} settings-secure-dns", s.name, look);
                let rows = st.settings_rows(SettingsSection::Library);
                let mut found = 0;
                for (i, (name, _, _)) in rows.iter().enumerate() {
                    if name == "Secure address lookup" || name == "Secure lookup service" {
                        found += 1;
                        let r = st.settings_row_rect(SettingsSection::Library, i);
                        let wx = r.x + st.frame_shift();
                        if wx < st.left_ins - 0.5 || wx + r.w > st.window_w() - st.right_ins + 0.5 {
                            errs.push(format!("{ctx}: row {name:?} rect {r:?} violates horizontal safe area"));
                        }
                    }
                }
                assert_eq!(found, 2, "{ctx}: expected both secure DNS rows");
            }

            // 5. Extensions page with no network (installed stand-ins only, with and without repos)
            for has_repo in [true, false] {
                let (_db, mut st) = library(setup, 1);
                configure(&mut st, s, look);
                st.screen = Screen::Main(MainTab::Browse);
                st.browse_subtab = BrowseSubTab::Extensions;
                st.repo_extensions.clear();
                if !has_repo {
                    st.repos.clear();
                } else {
                    st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                }
                st.sources = vec![SourceInfo { id: 7, name: "Site A".into(), lang: "en".into(), pkg_name: "pkg.a".into(), ..Default::default() }];
                st.sync_installed_flags();
                st.fit_frame();
                let ctx = format!("{} {:?} extensions-offline(repo={has_repo})", s.name, look);
                let h = st.header_rects();
                if let Some(tr) = h.trailing {
                    check_safe_rect(&mut errs, &ctx, "header.trailing", tr, &st);
                }
                if !st.use_nav_rail() {
                    check_safe_rect(&mut errs, &ctx, "nav_bar", st.nav_bar_rect(), &st);
                }
                assert!(st.repo_extensions.iter().any(|e| e.pkg == "pkg.a" && e.stand_in), "{ctx}: stand-in missing");
            }

            // 6. Add-ons page (TranslationPack on iPhone; all phone add-ons on Android, plus empty state)
            for empty in [false, true] {
                let (_db, mut st) = library(setup, 1);
                configure(&mut st, s, look);
                if empty {
                    st.addons_unavailable = vec![crate::addons::Addon::TranslationPack, crate::addons::Addon::Torrentio];
                } else if s.iphone {
                    st.addons_unavailable = vec![crate::addons::Addon::Torrentio];
                } else {
                    st.addons.qualcomm_chip = true;
                    st.torrentio_ready = true;
                    st.addons.tio_update.offer = Some("1.2.0".into());
                    st.on_addon_disk(crate::addons::Addon::Torrentio, 42_000_000);
                }
                st.screen = Screen::Main(MainTab::More);
                st.open_addons();
                st.fit_frame();
                let ctx = format!("{} {:?} addons(empty={empty})", s.name, look);
                let h = st.header_rects();
                if let Some(lead) = h.lead {
                    check_safe_rect(&mut errs, &ctx, "header.lead", lead, &st);
                }
                for row in st.addon_rows() {
                    let wx = row.card.x + st.frame_shift();
                    if wx < st.left_ins - 0.5 || wx + row.card.w > st.window_w() - st.right_ins + 0.5 {
                        errs.push(format!("{ctx}: addon card {:?} violates horizontal safe area", row.card));
                    }
                    if row.card.y < st.header_bottom() - 0.5 {
                        errs.push(format!("{ctx}: addon card y={:.1} < header_bottom={:.1}", row.card.y, st.header_bottom()));
                    }
                    for (b, _) in &row.buttons {
                        if b.x < row.card.x - 0.5 || b.x + b.w > row.card.x + row.card.w + 0.5 {
                            errs.push(format!("{ctx}: addon button {b:?} outside card {:?}", row.card));
                        }
                    }
                }
            }
        }
    }
    errs
}

#[test]
fn step2_new_pages_and_states_stay_inside_safe_areas_on_iphones() {
    let errs = check_step2_shapes(SHAPES.iter().filter(|s| s.iphone));
    assert!(errs.is_empty(), "step2 iPhone shape violations ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn step2_new_pages_and_states_stay_inside_safe_areas_on_android_phones() {
    let errs = check_step2_shapes(SHAPES.iter().filter(|s| !s.iphone && !s.desktop));
    assert!(errs.is_empty(), "step2 Android shape violations ({}):\n{}", errs.len(), errs.join("\n"));
}
