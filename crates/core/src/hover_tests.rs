//! The mouse resting on a control on a computer: the light that follows it is on the control
//! a click acts on, in the wide Modern window, the narrow Modern window and Classic.

use super::*;

const NOW: i64 = 1_796_328_000_000;

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// A computer's window with a library, history, updates, sites and extensions in it.
fn world(w: f32, h: f32, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.height = h;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.sources = vec![
        SourceInfo { id: 5, name: "MangaDex".into(), lang: "en".into(), pkg_name: "pk.a".into(), supports_latest: true, base_url: "https://a.example".into(), configurable: true, ..Default::default() },
        SourceInfo { id: 6, name: "Other Site".into(), lang: "en".into(), pkg_name: "pk.b".into(), supports_latest: false, base_url: "https://b.example".into(), ..Default::default() },
    ];
    let mut entries = Vec::new();
    for (i, (title, nums)) in [("Frieren", vec![107]), ("Dandadan", vec![171]), ("Clover", vec![7, 6, 5])].into_iter().enumerate() {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{title}"), title: title.into(), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = nums.iter().map(|n| ChapterItem { url: format!("/{title}/{n}"), name: format!("Chapter {n}"), chapter_number: *n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        for c in db.list_chapters(m.id).unwrap() {
            db.update_chapter_progress(c.id, m.id, 4, 20, false, NOW - 60_000 * (i as i64 + 1), true).unwrap();
            entries.push(UpdateEntry {
                manga_id: m.id,
                source_id: 5,
                manga_url: m.url.clone(),
                manga_title: m.title.clone(),
                chapter_id: c.id,
                chapter_url: c.url.clone(),
                chapter_name: c.name.clone(),
                date_fetch_ms: NOW - 60_000 - i as i64,
                ..Default::default()
            });
        }
    }
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.updates = entries;
    st.updates_checked_ms = NOW - 3 * 60_000;
    st.history = db.list_history(120, 0).unwrap();
    st.set_window_width(w);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

/// The three layouts of a computer window.
const LAYOUTS: [(&str, f32, Look); 7] = [
    ("wide Modern", 1280.0, Look::Modern),
    ("narrow Modern", 700.0, Look::Modern),
    ("Classic", 1280.0, Look::Classic),
    // The pages flow into columns as the window widens: three, and the widest the pages go.
    ("Modern at 1600", 1600.0, Look::Modern),
    ("Modern at 2400", 2400.0, Look::Modern),
    ("Classic at 1600", 1600.0, Look::Classic),
    ("Classic at 2400", 2400.0, Look::Classic),
];

/// Pages worth probing, each as a way to reach it from a fresh world.
#[derive(Clone, Copy, Debug)]
enum Scene {
    Library,
    LibraryList,
    Updates,
    History,
    Sources,
    Extensions,
    More,
    Settings,
    Sub(SettingsSection),
    Title,
    Source,
    Categories,
    Private,
    LibSheet,
    HistoryDialog,
    TitleMore,
}

fn scene(sc: Scene, w: f32, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = world(w, 800.0, look);
    let open = |st: &mut AppState, s: Screen| {
        st.back_stack = vec![(Screen::Main(MainTab::Library), 0.0)];
        st.screen = s;
        st.scroll_y = 0.0;
        st.fit_frame();
    };
    match sc {
        Scene::Library => st.screen = Screen::Main(MainTab::Library),
        Scene::LibraryList => {
            st.settings.library_display = LibraryDisplay::List;
            st.screen = Screen::Main(MainTab::Library);
        }
        Scene::Updates => st.screen = Screen::Main(MainTab::Updates),
        Scene::History | Scene::HistoryDialog => st.screen = Screen::Main(MainTab::History),
        Scene::Sources => st.screen = Screen::Main(MainTab::Browse),
        Scene::Extensions => {
            st.screen = Screen::Main(MainTab::Browse);
            st.repo_extensions = vec![
                RepoExtension { name: "MangaDex".into(), pkg: "pk.a".into(), lang: "en".into(), code: 3, version: "1.3".into(), installed_code: 3, kind: 0, ..Default::default() },
                RepoExtension { name: "Another".into(), pkg: "pk.c".into(), lang: "en".into(), code: 1, version: "1.1".into(), installed_code: 0, kind: 0, ..Default::default() },
            ];
            st.open_extensions_tab();
        }
        Scene::More => st.screen = Screen::Main(MainTab::More),
        Scene::Settings => open(&mut st, Screen::Settings),
        Scene::Sub(s) => open(&mut st, Screen::SettingsSub(s)),
        Scene::Title | Scene::TitleMore => {
            let m = st.library[0].clone();
            st.open_manga_detail(m, &db);
            st.detail_loading = false;
            st.fit_frame();
            if matches!(sc, Scene::TitleMore) {
                st.open_title_menu(TitleMenu::More);
            }
        }
        Scene::Source => {
            st.active_source = st.sources.first().cloned();
            st.browse_items = st.library.clone();
            open(&mut st, Screen::SourceBrowse);
        }
        Scene::Categories => open(&mut st, Screen::Categories),
        Scene::Private => {
            st.private_unlocked = true;
            open(&mut st, Screen::PrivateLibrary);
        }
        Scene::LibSheet => {
            st.screen = Screen::Main(MainTab::Library);
            st.lib_sheet_open = true;
        }
    }
    if matches!(sc, Scene::HistoryDialog) {
        st.request_clear_history(&db);
    }
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

const SCENES: [Scene; 22] = [
    Scene::Library,
    Scene::LibraryList,
    Scene::Updates,
    Scene::History,
    Scene::Sources,
    Scene::Extensions,
    Scene::More,
    Scene::Settings,
    Scene::Sub(SettingsSection::Appearance),
    Scene::Sub(SettingsSection::Library),
    Scene::Sub(SettingsSection::Reader),
    Scene::Sub(SettingsSection::Player),
    Scene::Sub(SettingsSection::Browse),
    Scene::Sub(SettingsSection::DataStorage),
    Scene::Sub(SettingsSection::About),
    Scene::Title,
    Scene::Source,
    Scene::Categories,
    Scene::Private,
    Scene::LibSheet,
    Scene::HistoryDialog,
    Scene::TitleMore,
];

/// Everything a click can change, as words.
fn fingerprint(st: &AppState) -> String {
    format!(
        "{:?}|{}|{:?}|{}|{}|{:?}|{}|{}|{}|{:?}|{}|{:?}|{:?}|{:?}|{}|{:?}|{}|{}|{}|{}|{}|{}",
        st.screen,
        st.back_stack.len(),
        st.browse_subtab,
        st.lib_sheet_open,
        st.search_active,
        st.choice_menu,
        st.cover_menu.is_some(),
        st.history_dialog.is_some(),
        st.cmds.len(),
        st.title_menu,
        st.toast_msg,
        st.settings,
        st.active_category,
        st.lib_selection,
        st.lib_sheet_tab as u8,
        st.chapter_selection.is_some(),
        st.history.len(),
        st.detail_desc_expanded,
        st.ext_lang_filter,
        st.detail_unread_only,
        st.detail_chapters_asc,
        st.scroll_y,
    )
}

/// A click at the middle of the spot, in a fresh copy of the scene: what changed.
fn click_changes(sc: Scene, w: f32, look: Look, spot: HoverSpot) -> bool {
    let (db, mut st) = scene(sc, w, look);
    // A click on the tab already open takes the page back to its top.
    st.scroll_y = 3.0;
    let before = fingerprint(&st);
    let (x, y) = (st.frame_shift() + spot.rect.x + spot.rect.w * 0.5, spot.rect.y + spot.rect.h * 0.5);
    tap(&mut st, &db, x, y);
    fingerprint(&st) != before
}

/// The rectangle is the card of the look the app is in now.
fn look_card_is_chosen(st: &AppState, r: Rect) -> bool {
    let [classic, modern] = st.look_card_rects();
    (r == classic && st.settings.look == Look::Classic) || (r == modern && st.settings.look == Look::Modern)
}

#[test]
fn a_click_at_the_middle_of_every_spot_does_something() {
    let mut checked = 0;
    let mut bad = Vec::new();
    for (look_name, w, look) in LAYOUTS {
        for sc in SCENES {
            let (_db, st) = scene(sc, w, look);
            for (i, spot) in st.hover_spots().into_iter().enumerate() {
                // The look card of the look already chosen: a click there rightly changes nothing.
                if st.look_card_rects().iter().any(|c| *c == spot.rect) && look_card_is_chosen(&st, spot.rect) {
                    continue;
                }
                checked += 1;
                if !click_changes(sc, w, look, spot) {
                    bad.push(format!("{look_name}, {sc:?}: spot {i} {:?} {:?}", spot.rect, spot.tip));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {checked} spots do nothing when clicked:\n{}", bad.len(), bad.join("\n"));
    assert!(checked > 100, "only {checked} spots were checked");
}

/// What a click at (fx, fy) of the spot (as shares of its width and height) changes.
fn effect_at(sc: Scene, w: f32, look: Look, spot: HoverSpot, fx: f32, fy: f32) -> String {
    let (db, mut st) = scene(sc, w, look);
    st.scroll_y = 3.0;
    let (x, y) = (st.frame_shift() + spot.rect.x + spot.rect.w * fx, spot.rect.y + spot.rect.h * fy);
    tap(&mut st, &db, x, y);
    fingerprint(&st)
}

#[test]
fn a_small_control_does_the_same_all_over_its_light() {
    let mut checked = 0;
    let mut bad = Vec::new();
    for (look_name, w, look) in LAYOUTS {
        for sc in SCENES {
            let (_db, st) = scene(sc, w, look);
            let d = st.density;
            for (i, spot) in st.hover_spots().into_iter().enumerate() {
                // Buttons and icons: one control, one effect. (A row has parts: a cover opens
                // the title, the words carry on reading.)
                if spot.rect.w > 130.0 * d || spot.rect.h > 60.0 * d {
                    continue;
                }
                checked += 1;
                let centre = effect_at(sc, w, look, spot, 0.5, 0.5);
                for (fx, fy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    if effect_at(sc, w, look, spot, fx, fy) != centre {
                        bad.push(format!("{look_name}, {sc:?}: spot {i} {:?} {:?} acts differently at ({fx}, {fy})", spot.rect, spot.tip));
                        break;
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of {checked} small spots:\n{}", bad.len(), bad.join("\n"));
}

/// The header's controls, in the window's positions, have a spot each, and the Back button
/// is the header's own round button: the spots took their own numbers once and drifted.
#[test]
fn the_headers_controls_and_back_each_have_a_spot_on_the_same_rectangle() {
    let pages = [
        Scene::Library,
        Scene::Updates,
        Scene::History,
        Scene::Sources,
        Scene::Extensions,
        Scene::Title,
        Scene::Source,
        Scene::Private,
        Scene::Settings,
        Scene::Categories,
    ];
    for (look_name, w, look) in LAYOUTS {
        if look != Look::Modern {
            continue;
        }
        for sc in pages {
            let (_db, st) = scene(sc, w, look);
            let spots = st.hover_spots();
            let h = st.header_rects();
            for (i, b) in h.boxes[..h.n_boxes].iter().enumerate() {
                assert!(spots.iter().any(|s| s.rect == *b), "{look_name}, {sc:?}: header control {i} {b:?} has no spot");
            }
            if let Some(lead) = h.lead {
                assert!(spots.iter().any(|s| s.rect == lead && s.tip == "Back (Esc)"), "{look_name}, {sc:?}: Back {lead:?} has no spot");
            }
        }
    }
}

/// A spot never reaches into the strip under the header or past the bottom bar (a row half
/// scrolled away lights only where it shows), and none is empty.
#[test]
fn a_light_stays_inside_the_visible_page() {
    for (look_name, w, look) in LAYOUTS {
        for sc in [Scene::Updates, Scene::History, Scene::Title, Scene::Sources, Scene::More] {
            let (_db, mut st) = scene(sc, w, look);
            for scroll in [0.0, 37.0, 91.0] {
                st.scroll_y = scroll;
                let (top, bottom) = (st.header_bottom(), if st.use_nav_rail() { st.height - st.bot_ins } else { st.nav_bar_rect().y.min(st.height) });
                for s in st.hover_spots() {
                    assert!(s.rect.w > 0.0 && s.rect.h > 0.0, "{look_name}, {sc:?}: an empty spot");
                    // The header's own controls and the sidebar are above the band.
                    if s.rect.y + s.rect.h <= top + 0.5 {
                        continue;
                    }
                    if s.rect.y < top - 0.5 {
                        panic!("{look_name}, {sc:?}, scrolled {scroll}: {:?} reaches under the header ({top})", s.rect);
                    }
                    assert!(s.rect.y + s.rect.h <= bottom.max(st.height) + 0.5, "{look_name}, {sc:?}: {:?} past the bottom", s.rect);
                }
            }
        }
    }
}

/// The light follows what is under a resting mouse: when a menu opens, or the page changes,
/// the old spot goes and the new one takes over once the pointer is looked at again.
#[test]
fn a_light_does_not_outlive_its_control() {
    for (look_name, w, look) in LAYOUTS {
        let (db, mut st) = scene(Scene::Title, w, look);
        // Rest the mouse on the header's refresh button (Modern) or icon (Classic).
        let spot = st.hover_spots().into_iter().find(|s| s.tip.starts_with("Check for new") || s.tip == "More").expect("a header button");
        let (x, y) = (st.frame_shift() + spot.rect.x + spot.rect.w * 0.5, spot.rect.y + spot.rect.h * 0.5);
        assert!(st.on_pointer_hover(x, y, 1000), "{look_name}: the light comes on");
        assert_eq!(st.hover.map(|(s, _)| s.rect.x), Some(spot.rect.x + st.frame_shift()));
        // A menu opens under the resting mouse: it covers the button.
        st.open_title_menu(TitleMenu::More);
        st.fit_frame();
        st.on_pointer_hover(x, y, 1100);
        let on_menu = st.hover.map(|(s, _)| s.rect);
        assert!(on_menu.is_none_or(|r| st.title_menu_rows().iter().any(|(m, _)| m.x + st.frame_shift() == r.x && m.y == r.y)), "{look_name}: the light is on the refresh button under an open menu");
        // The page changes (Back): the light goes or moves to what is there now.
        st.close_title_menu();
        st.on_pointer_hover(x, y, 1200);
        st.handle_back(&db);
        st.fit_frame();
        st.on_pointer_hover(x, y, 1300);
        if let Some((s, _)) = st.hover {
            let fs = st.frame_shift();
            let page = st.hover_spots().into_iter().any(|p| p.rect.x + fs == s.rect.x && p.rect.y == s.rect.y);
            let side = st.side_frame() > 0.0 && x < st.side_frame();
            assert!(page || side, "{look_name}: the light stayed on a control the new page does not have: {:?}", s.rect);
        }
    }
}

/// A lit row in the middle of a Modern card is square; the first row of a card carries the
/// card's top corners and the last its bottom ones; a row alone is round all round.
#[test]
fn a_lit_row_has_the_shape_of_its_place_in_the_card() {
    for (look_name, w, look) in LAYOUTS {
        if look != Look::Modern {
            continue;
        }
        for sc in [Scene::More, Scene::Settings, Scene::Sub(SettingsSection::Appearance), Scene::Sub(SettingsSection::Player)] {
            let (_db, st) = scene(sc, w, look);
            let fs = st.frame_shift();
            let mut rows: Vec<Rect> = st.hover_spots().into_iter().map(|s| Rect::new(s.rect.x + fs, s.rect.y, s.rect.w, s.rect.h)).filter(|r| r.w > 200.0).collect();
            rows.sort_by(|a, b| a.y.total_cmp(&b.y));
            let (mut middles, mut firsts) = (0, 0);
            for (i, r) in rows.iter().enumerate() {
                let (top, bottom) = st.hover_wash_corners(*r);
                let same = |o: &Rect| (o.x - r.x).abs() < 1.5 && (o.w - r.w).abs() < 1.5;
                // Rows in the same column touching this one (columns side by side are not neighbours).
                let above = rows.iter().any(|o| same(o) && (r.y - (o.y + o.h)).abs() < 3.0 * st.density);
                let below = rows.iter().any(|o| same(o) && (o.y - (r.y + r.h)).abs() < 3.0 * st.density);
                let _ = i;
                assert_eq!((top, bottom), (!above, !below), "{look_name}, {sc:?}: row {i} {r:?}");
                if above && below {
                    middles += 1;
                }
                if !above && below {
                    firsts += 1;
                }
            }
            assert!(middles + firsts > 0, "{look_name}, {sc:?}: no stacked rows found, so nothing was checked");
        }
    }
}

#[test]
fn every_lit_pill_in_modern_side_panel_is_round_all_the_way_round() {
    let (_db, st) = scene(Scene::Library, 1280.0, Look::Modern);
    for tab in 0..MainTab::ALL.len() {
        let (start, item) = st.sidebar_layout();
        let r = st.sidebar_rect();
        let spot = st.hover_spot_at(r.x + r.w * 0.5, start + (tab as f32 + 0.5) * item).expect("a row");
        assert_eq!(st.hover_wash_corners(spot.rect), (true, true), "row {tab}");
    }
}

#[test]
fn a_cover_scrolled_under_the_browse_bar_is_lit_only_below_it() {
    for (look_name, w, look) in LAYOUTS {
        let (_db, mut st) = scene(Scene::Source, w, look);
        let one = st.browse_items[0].clone();
        st.browse_items = vec![one; 60];
        let grid_top = st.header_bottom() + st.browse_bar_h();
        for scroll in [0.0, 40.0, 130.0, 400.0] {
            st.scroll_y = scroll;
            let fs = st.frame_shift();
            for s in st.hover_spots() {
                let r = Rect::new(s.rect.x + fs, s.rect.y, s.rect.w, s.rect.h);
                assert!(!(r.y < grid_top - 1.0 && r.y + r.h > grid_top + 1.0), "{look_name} scrolled {scroll}: a light {r:?} crosses the line {grid_top} where the covers go under the bar");
            }
        }
    }
}
