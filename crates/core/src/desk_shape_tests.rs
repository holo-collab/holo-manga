//! Automated layout guard tests across all 14 computer and tablet window shapes in Modern and
//! Classic looks. Checks viewport containment, safe-area clearance, non-overlap of bars/chrome/
//! overlays, control reachability, and column/grid geometry.

use super::modal_samples::{file_tracks_player, modal_sample, sample_extensions, tracking_page_sample, SampleSetup};
use super::SetupPage;
use super::*;

#[derive(Clone, Copy)]
struct Shape {
    name: &'static str,
    w: f32,
    h: f32,
    d: f32,
    top: f32,
    bot: f32,
    desktop: bool,
}

const SHAPES: [Shape; 14] = [
    Shape { name: "desk-720", w: 1280.0, h: 720.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desktop", w: 1280.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-768", w: 1366.0, h: 768.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-1080", w: 1920.0, h: 1080.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-1080-2x", w: 960.0, h: 540.0, d: 2.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-1440", w: 2560.0, h: 1440.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-1440-2x", w: 1280.0, h: 720.0, d: 2.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "wide", w: 1920.0, h: 1080.0, d: 2.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "wide1", w: 3840.0, h: 2160.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-narrow", w: 700.0, h: 800.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "desk-tall-narrow", w: 520.0, h: 1100.0, d: 1.0, top: 0.0, bot: 0.0, desktop: true },
    Shape { name: "ipad-port", w: 768.0, h: 1024.0, d: 2.0, top: 24.0, bot: 20.0, desktop: false },
    Shape { name: "ipad-land", w: 1024.0, h: 768.0, d: 2.0, top: 24.0, bot: 20.0, desktop: false },
    Shape { name: "fold-sq", w: 720.0, h: 720.0, d: 2.0, top: 24.0, bot: 16.0, desktop: false },
];

const NOW: i64 = 1_796_328_000_000;

fn overlaps(a: Rect, b: Rect) -> bool {
    let eps = 0.5;
    a.w > 0.0 && a.h > 0.0 && b.w > 0.0 && b.h > 0.0 && a.x + a.w > b.x + eps && b.x + b.w > a.x + eps && a.y + a.h > b.y + eps && b.y + b.h > a.y + eps
}

fn inside_box(r: Rect, bx: f32, by: f32, bw: f32, bh: f32, tol: f32) -> bool {
    r.x >= bx - tol && r.y >= by - tol && r.x + r.w <= bx + bw + tol && r.y + r.h <= by + bh + tol
}

fn make_app(s: Shape, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    for i in 0..16 {
        let m = db
            .upsert_manga(&MangaItem {
                source_id: 5,
                url: format!("/m/{i}"),
                title: format!("Lantern Harbor Volume {i}"),
                author: "Mira Okonkwo".into(),
                description: "A ferry pilot inherits a lighthouse and a ledger of debts owed to the sea. Each night a different stranger asks for passage.".into(),
                genre: "Drama, Slice of life, Mystery".into(),
                in_library: true,
                unread_count: (i % 5) as i32 + 1,
                ..Default::default()
            })
            .unwrap();
        let chs: Vec<ChapterItem> = (1..=12)
            .rev()
            .map(|c| ChapterItem {
                url: format!("/m/{i}/{c}"),
                name: format!("Chapter {c}"),
                chapter_number: c as f32,
                date_upload: NOW - c * 86_400_000,
                ..Default::default()
            })
            .collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        let first = db.list_chapters(m.id).unwrap().into_iter().next().unwrap();
        db.update_chapter_progress(first.id, m.id, 3, 20, false, NOW - (i as i64 + 1) * 3_600_000, true).unwrap();
    }
    for cat in ["Reading", "Plan to read", "Finished", "On hold"] {
        let _ = db.add_category(cat);
    }

    let mut st = AppState::new(s.d);
    st.desktop = s.desktop;
    st.height = s.h * s.d;
    st.top_ins = s.top * s.d;
    st.bot_ins = s.bot * s.d;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.settings.show_category_tabs = true;
    st.sources = (0..10)
        .map(|i| SourceInfo {
            id: 5 + i,
            name: format!("Source {i}"),
            lang: if i < 6 { "en".into() } else { "ja".into() },
            pkg_name: format!("pkg.{i}"),
            supports_latest: true,
            base_url: format!("https://s{i}.example"),
            ..Default::default()
        })
        .collect();
    st.settings.pinned_sources = vec![5, 6];
    st.updates = (0..8)
        .map(|i| UpdateEntry {
            manga_id: i as i64 + 1,
            source_id: 5,
            manga_url: format!("/m/{i}"),
            manga_title: format!("Lantern Harbor Volume {i}"),
            chapter_id: 100 + i as i64,
            chapter_name: format!("Chapter {}", 10 + i),
            date_fetch_ms: NOW - (i as i64) * 3_600_000 * 6,
            ..Default::default()
        })
        .collect();
    st.updates_checked_ms = NOW - 120_000;
    st.history = db.list_history(120, 0).unwrap();
    st.width = s.w * s.d;
    st.set_window_width(s.w * s.d);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

fn check_chrome(st: &AppState, _s: Shape, tag: &str, errs: &mut Vec<String>) {
    let win_w = st.window_w();
    let win_h = st.height;
    let d = st.density;

    if st.wide_sidebar() || st.rail_on() {
        let sb = st.sidebar_rect();
        if !inside_box(sb, 0.0, 0.0, win_w, win_h, 0.5) {
            errs.push(format!("{tag}: sidebar/rail {sb:?} outside window {win_w}x{win_h}"));
        }
        if st.rail_on() && (sb.y < st.top_ins - 0.5 || sb.y + sb.h > win_h - st.bot_ins + 0.5) {
            errs.push(format!("{tag}: rail {sb:?} violates safe area [{}, {}]", st.top_ins, win_h - st.bot_ins));
        }
        if st.frame_shift() < st.side_frame() - 0.5 {
            errs.push(format!("{tag}: frame_shift {} < side_frame {}", st.frame_shift(), st.side_frame()));
        }
    } else if st.bar_tab().is_some() {
        let nb = st.nav_bar_rect();
        if !inside_box(nb, 0.0, st.top_ins, win_w, win_h - st.top_ins - st.bot_ins, 0.5) {
            errs.push(format!("{tag}: nav_bar {nb:?} violates safe bounds [0..{win_w}, {}..{}]", st.top_ins, win_h - st.bot_ins));
        }
    }

    if st.header_spec().is_some() {
        let h = st.header_rects();
        let span = st.header_span();
        if h.title_room <= 10.0 * d {
            errs.push(format!("{tag}: header title_room too narrow ({} dp)", h.title_room / d));
        }
        if let Some(lead) = h.lead {
            if !inside_box(lead, 0.0, st.top_ins, span, win_h, 1.0) {
                errs.push(format!("{tag}: header lead {lead:?} outside page/top_ins (span={span}, top_ins={})", st.top_ins));
            }
        }
        if let Some(tr) = h.trailing {
            if !inside_box(tr, 0.0, st.top_ins, span, win_h, 1.0) {
                errs.push(format!("{tag}: header trailing {tr:?} outside span={span}"));
            }
            if let Some(lead) = h.lead {
                if overlaps(lead, tr) {
                    errs.push(format!("{tag}: header lead {lead:?} overlaps trailing {tr:?}"));
                }
            }
        }
        for i in 0..h.n_boxes {
            if !inside_box(h.boxes[i], 0.0, st.top_ins, span, win_h, 1.0) {
                errs.push(format!("{tag}: header box[{i}] {:?} outside span={span}", h.boxes[i]));
            }
            for j in (i + 1)..h.n_boxes {
                if overlaps(h.boxes[i], h.boxes[j]) {
                    errs.push(format!("{tag}: header box[{i}] overlaps box[{j}]"));
                }
            }
        }
    }
}

#[test]
fn main_tabs_and_subpages_fit_every_shape() {
    let mut errs = Vec::new();
    for s in SHAPES {
        for look in [Look::Modern, Look::Classic] {
            let (db, mut st) = make_app(s, look);
            for tab in [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse, MainTab::More] {
                st.switch_main_tab(tab, &db);
                st.fit_frame();
                let tag = format!("{} {:?} {:?}", s.name, look, tab);
                check_chrome(&st, s, &tag, &mut errs);
                let d = st.density;
                match tab {
                    MainTab::Library => {
                        let cols = st.grid_cols();
                        let gm = st.grid_metrics(false);
                        if cols == 0 || gm.card_w < 72.0 * d {
                            errs.push(format!("{tag}: collapsed library grid cols={cols} card_w={}", gm.card_w / d));
                        }
                        if cols > 0 {
                            let last = st.grid_card_rect(cols - 1, 0.0, false);
                            if last.x + last.w > st.content_left() + st.content_width() + 1.0 {
                                errs.push(format!("{tag}: library last col {last:?} overflows content_width {}", st.content_width()));
                            }
                        }
                        // CoverMenu opened after set_window_width
                        let r = st.grid_card_rect(1.min(st.visible_library().len() - 1), st.library_grid_top(), false);
                        let m = st.visible_library()[1.min(st.visible_library().len() - 1)].clone();
                        st.open_cover_menu(m, r);
                        if let Some(cm) = st.cover_menu_layout() {
                            if !inside_box(cm.menu, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 1.0) {
                                errs.push(format!("{tag} CoverMenu: menu {:?} outside page [0..{}, {}..{}]", cm.menu, st.width, st.top_ins, st.height - st.bot_ins));
                            }
                        }
                        st.cover_menu = None;
                    }
                    MainTab::Updates => {
                        let (cols, cw) = st.updates_columns();
                        if cols == 0 || cw < 200.0 * d {
                            errs.push(format!("{tag}: updates cols={cols} cw={}", cw / d));
                        }
                        for c in st.updates_cells(0.0) {
                            let r = Rect::new(c.x, c.y, c.w, c.h);
                            if r.x < -0.5 || r.x + r.w > st.width + 0.5 {
                                errs.push(format!("{tag}: updates cell {r:?} outside page width {}", st.width));
                                break;
                            }
                        }
                    }
                    MainTab::History => {
                        for c in st.history_cells() {
                            let r = Rect::new(c.x, c.y, c.w, c.h);
                            if r.x < -0.5 || r.x + r.w > st.width + 0.5 {
                                errs.push(format!("{tag}: history cell {r:?} outside page width {}", st.width));
                                break;
                            }
                        }
                    }
                    MainTab::Browse => {
                        // Also check Extensions & ExtMenu opened with real window width
                        st.open_extensions_tab();
                        st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Repo".into() }];
                        st.repo_extensions = sample_extensions();
                        st.fit_frame();
                        check_chrome(&st, s, &format!("{tag} Extensions"), &mut errs);
                        let list = st.filtered_repo_extensions();
                        if let Some(ext) = list.first().cloned() {
                            let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
                            let (fx, fw) = st.ext_item_frame(0, counts);
                            let row_top = st.ext_list_start() + st.ext_item_y(0, counts);
                            let (_, more) = st.ext_row_buttons(fx, fw, row_top, true);
                            if let Some(m) = more {
                                let from = Rect::new(m.x, m.y + st.ext_body_top(), m.w, m.h);
                                st.open_extension_menu(ext, from);
                                if let Some(cm) = st.cover_menu_layout() {
                                    if !inside_box(cm.menu, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 1.0) {
                                        errs.push(format!("{tag} ExtMenu: menu {:?} outside page [0..{}]", cm.menu, st.width));
                                    }
                                }
                                st.cover_menu = None;
                            }
                        }
                    }
                    MainTab::More => {
                        for r in st.more_list_rows() {
                            let wx = r.rect.x + st.frame_shift();
                            if wx < st.side_frame() - 0.5 || wx + r.rect.w > st.frame_shift() + 0.5 {
                                errs.push(format!("{tag} more_list_row {:?} outside left column", r.rect));
                                break;
                            }
                        }
                    }
                }
            }

            // Secondary screens
            for scr in [
                Screen::Settings,
                Screen::SettingsSub(SettingsSection::Appearance),
                Screen::SettingsSub(SettingsSection::Tracking),
                Screen::SettingsSub(SettingsSection::AiService),
                Screen::Categories,
                Screen::Downloads,
                Screen::Addons,
                Screen::Translations,
                Screen::Languages,
                Screen::UpdateErrors,
            ] {
                st.screen = scr.clone();
                st.fit_frame();
                check_chrome(&st, s, &format!("{} {:?} {scr:?}", s.name, look), &mut errs);
            }
        }
    }
    assert!(errs.is_empty(), "Main tab / subpage layout failures ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn title_reader_and_player_fit_every_shape() {
    let mut errs = Vec::new();
    for s in SHAPES {
        for look in [Look::Modern, Look::Classic] {
            let tag_base = format!("{} {:?}", s.name, look);
            // 1. Title page (with Tracking button enabled)
            {
                let (db, mut st) = make_app(s, look);
                st.tracking.usable = vec![2, 1];
                let m = db.list_library(None, "", 0).unwrap().into_iter().next().unwrap();
                st.open_manga_detail(m, &db);
                st.detail_loading = false;
                st.fit_frame();
                let tag = format!("{tag_base} Title");
                check_chrome(&st, s, &tag, &mut errs);
                let f = st.title_flow();
                for (name, r) in [("cover", f.cover), ("library", f.library), ("download", f.download), ("card", f.card)] {
                    if !inside_box(r, 0.0, 0.0, st.width, f32::MAX, 1.0) {
                        errs.push(format!("{tag}: {name} {r:?} outside page width {}", st.width));
                    }
                }
                if st.desk_title() || st.title_two_pane() {
                    if f.cover.x + f.cover.w > f.card.x + 0.5 {
                        errs.push(format!("{tag}: cover {:?} overlaps chapter card {:?}", f.cover, f.card));
                    }
                    if f.library.x + f.library.w > f.card.x + 0.5 || f.download.x + f.download.w > f.card.x + 0.5 {
                        errs.push(format!("{tag}: left buttons overlap chapter card"));
                    }
                    if st.desk_title() {
                        let low = f.third.y + f.third.h;
                        if low > st.height - st.bot_ins + 1.0 {
                            errs.push(format!("{tag}: desktop left column bottom {low} exceeds viewport bottom {}", st.height - st.bot_ins));
                        }
                    }
                }
                // DownloadSheet on Title (phone/tablet bottom sheet intentionally floats 8 dp from bottom when bot_ins <= 32 dp; see title_glass_tests)
                st.open_title_menu(TitleMenu::Download);
                if let Some(sh) = st.dl_sheet() {
                    let bot_safe = if !st.desk_title() && st.bot_ins <= 32.0 * st.density { 8.0 * st.density } else { st.bot_ins };
                    if !inside_box(sh.sheet, 0.0, st.top_ins, st.width, st.height - st.top_ins - bot_safe, 1.0) {
                        errs.push(format!("{tag} DownloadSheet: {:?} outside safe page [0..{}, {}..{}]", sh.sheet, st.width, st.top_ins, st.height - bot_safe));
                    }
                }
            }

            // 2. Reader + ReaderSettings + JumpReader
            {
                let (db, mut st) = make_app(s, look);
                let m = db.list_library(None, "", 0).unwrap().into_iter().next().unwrap();
                let chs = db.list_chapters(m.id).unwrap();
                st.open_reader(m, chs, 0);
                if let Some(r) = st.reader.as_mut() {
                    r.hud_visible = true;
                }
                st.fit_frame();
                let tag = format!("{tag_base} Reader");
                let top = st.reader_top_bar();
                let bot = st.reader_bottom_bar();
                if !inside_box(top, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                    errs.push(format!("{tag}: top bar {top:?} outside safe viewport"));
                }
                if !inside_box(bot, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                    errs.push(format!("{tag}: bottom bar {bot:?} outside safe viewport"));
                }
                if overlaps(top, bot) {
                    errs.push(format!("{tag}: top bar overlaps bottom bar"));
                }
                // ReaderSettings popover (on desktop it hangs from top bar and must not overlap bottom bar)
                st.open_reader_settings();
                let sr = st.reader_sheet_rect();
                if !inside_box(sr, 0.0, 0.0, st.width, st.height, 0.5) {
                    errs.push(format!("{tag} ReaderSettings: sheet {sr:?} outside {}x{}", st.width, st.height));
                }
                if overlaps(sr, top) {
                    errs.push(format!("{tag} ReaderSettings: sheet {sr:?} overlaps top bar {top:?}"));
                }
                if s.desktop && overlaps(sr, bot) {
                    errs.push(format!("{tag} ReaderSettings: desktop popover {sr:?} overlaps bottom bar {bot:?}"));
                }
                if !s.desktop && sr.y + sr.h > st.height - st.bot_ins + 0.5 {
                    errs.push(format!("{tag} ReaderSettings: sheet {sr:?} overlaps bottom safe area {}", st.height - st.bot_ins));
                }
                st.reader_sheet_open = false;

                // JumpReader
                st.open_jump_list();
                if let Some(jl) = st.jump_layout() {
                    if !inside_box(jl.panel, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                        errs.push(format!("{tag} JumpReader: panel {:?} outside safe area", jl.panel));
                    }
                    if jl.list.h < jl.row_h {
                        errs.push(format!("{tag} JumpReader: list height {} < 1 row {}", jl.list.h, jl.row_h));
                    }
                }
            }

            // 3. Player + PlayerMenu + VideoError
            {
                let sample = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
                let (_db, mut st) = file_tracks_player(sample);
                st.top_ins = s.top * s.d;
                st.bot_ins = s.bot * s.d;
                if s.desktop || s.w >= 580.0 {
                    st.set_window_width(s.w * s.d);
                }
                st.fit_frame();
                let tag = format!("{tag_base} Player");
                let top = st.player_top_bar();
                let seek = st.player_seekbar_rect();
                let play = st.player_play_rect();
                let skip_b = st.player_skip_rect(-1);
                let skip_f = st.player_skip_rect(1);
                for (name, r) in [("top_bar", top), ("seek", seek), ("play", play), ("skip_back", skip_b), ("skip_fwd", skip_f)] {
                    if !inside_box(r, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 1.0) {
                        errs.push(format!("{tag}: {name} {r:?} outside safe viewport"));
                    }
                }
                if overlaps(top, play) || overlaps(play, seek) || overlaps(skip_b, play) || overlaps(play, skip_f) {
                    errs.push(format!("{tag}: transport controls overlap top/seek/each other"));
                }

                if let Some(p) = st.player.as_mut() {
                    p.drawer_open = true;
                    p.panel = crate::player::PlayerPanel::Menu;
                }
                let dr = st.player_drawer_rect();
                if !inside_box(dr, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                    errs.push(format!("{tag} PlayerMenu: drawer {dr:?} outside safe viewport"));
                }
                let n_items = st.player_panel_items().len();
                if n_items > 0 {
                    let last = st.player_drawer_row_rect(n_items - 1);
                    if !st.player_drawer_row_shown(last) && st.player_drawer_max_scroll() <= 0.0 {
                        errs.push(format!("{tag} PlayerMenu: last row clipped and drawer cannot scroll"));
                    }
                }
                if let Some(p) = st.player.as_mut() {
                    p.drawer_open = false;
                    p.error = Some("The site answered: Stream timed out".into());
                }
                let er = st.player_error_rect();
                let eb = st.player_error_button_rect();
                if !inside_box(er, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) || !inside_box(eb, er.x, er.y, er.w, er.h, 0.5) {
                    errs.push(format!("{tag} VideoError: card {er:?} or button {eb:?} out of bounds"));
                }
            }
        }
    }
    assert!(errs.is_empty(), "Media/Title layout failures ({}):\n{}", errs.len(), errs.join("\n"));
}

#[test]
fn setup_pages_and_modals_fit_every_shape() {
    let mut errs = Vec::new();
    for s in SHAPES {
        for look in [Look::Modern, Look::Classic] {
            let tag_base = format!("{} {:?}", s.name, look);
            for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored] {
                let (_db, mut st) = make_app(s, look);
                st.settings.setup_done = false;
                st.screen = Screen::Setup(page);
                if page == SetupPage::Restored {
                    st.setup_restored = Some(SetupRestored { manga: 42, anime: 12, categories: 5, sites: 3, needed: vec![1, 2, 3], ..Default::default() });
                }
                st.fit_frame();
                let l = st.setup_layout();
                let tag = format!("{tag_base} Setup::{page:?}");
                if l.view_bottom <= l.view_top + 40.0 * st.density {
                    errs.push(format!("{tag}: view area collapsed ({}..{})", l.view_top, l.view_bottom));
                }
                if !inside_box(l.primary, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                    errs.push(format!("{tag}: primary button {:?} outside safe viewport", l.primary));
                }
                if let Some(sec) = l.secondary {
                    if !inside_box(sec, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) || overlaps(l.primary, sec) {
                        errs.push(format!("{tag}: secondary button {sec:?} out of bounds or overlaps primary"));
                    }
                }
                if let Some(ter) = l.tertiary {
                    if !inside_box(ter, 0.0, st.top_ins, st.width, st.height - st.top_ins - st.bot_ins, 0.5) {
                        errs.push(format!("{tag}: tertiary button {ter:?} out of bounds"));
                    }
                }
                if matches!(page, SetupPage::Welcome | SetupPage::Done | SetupPage::Restored) && l.content_bottom > l.view_bottom + 1.0 {
                    errs.push(format!("{tag}: non-list setup page overflows above buttons (content_bottom={} > view_bottom={})", l.content_bottom, l.view_bottom));
                }
            }

            // Modals (note: alerts center in window coordinates, panels center in page coordinates).
            for kind in ModalKind::ALL {
                if matches!(kind, ModalKind::CoverMenu | ModalKind::ExtMenu) {
                    // Tested in main_tabs_and_subpages_fit_every_shape with window_width initialized beforehand.
                    continue;
                }
                let sample = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
                let (_db, mut st) = modal_sample(kind, sample);
                st.top_ins = s.top * s.d;
                st.bot_ins = s.bot * s.d;
                if s.desktop || s.w >= 580.0 {
                    st.set_window_width(s.w * s.d);
                }
                st.fit_frame();
                let tag = format!("{tag_base} Modal::{kind:?}");
                if let Some((k, mr)) = st.modal_shape() {
                    let is_alert = matches!(k, ModalKind::History | ModalKind::AddonQuestion | ModalKind::AddonSource | ModalKind::Notice | ModalKind::TrackQuestion | ModalKind::ExtRemove | ModalKind::LanQr);
                    let top_safe = if s.desktop { st.host_top_ins } else { st.top_ins };
                    let is_dl = k == ModalKind::DownloadSheet && !st.desk_title() && st.bot_ins <= 32.0 * st.density;
                    let bot_safe = if is_dl { 8.0 * st.density } else { st.bot_ins };
                    if is_alert {
                        let win_r = Rect::new(mr.x + st.frame_shift(), mr.y, mr.w, mr.h);
                        if !inside_box(win_r, 0.0, top_safe, st.window_w(), st.height - top_safe - bot_safe, 1.0) {
                            errs.push(format!("{tag}: alert {win_r:?} outside window [0..{}, {}..{}]", st.window_w(), top_safe, st.height - bot_safe));
                        }
                    } else if !inside_box(mr, 0.0, top_safe, st.width, st.height - top_safe - bot_safe, 1.0) {
                        errs.push(format!("{tag}: modal {mr:?} outside safe page [0..{}, {}..{}]", st.width, top_safe, st.height - bot_safe));
                    }
                }
            }

            for scr in [Screen::TrackingLog, Screen::TrackingLinkLibrary] {
                let sample = SampleSetup { look, frosted: true, width: s.w * s.d, height: s.h * s.d, density: s.d, desktop: s.desktop };
                let (_db, mut st) = tracking_page_sample(sample, scr.clone());
                st.top_ins = s.top * s.d;
                st.bot_ins = s.bot * s.d;
                if s.desktop || s.w >= 580.0 {
                    st.set_window_width(s.w * s.d);
                }
                st.fit_frame();
                check_chrome(&st, s, &format!("{tag_base} {scr:?}"), &mut errs);
            }
        }
    }
    assert!(errs.is_empty(), "Setup/Modal layout failures ({}):\n{}", errs.len(), errs.join("\n"));
}
