//! Big-screen mode's switch: the saved setting, the page names, turning on and off, the start
//! rules, the first controller press, and the buttons that work on every page.

use super::*;

fn fresh() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.settings.setup_done = true;
    (db, st)
}

fn on() -> (MangaDb, AppState) {
    let (db, mut st) = fresh();
    st.set_big_screen(true, true, &db);
    st.take_cmds();
    (db, st)
}

const PAGES: [(Screen, BigPage); 5] = [
    (Screen::SourceBrowse, BigPage::Site),
    (Screen::GlobalSearch, BigPage::Search),
    (Screen::MangaDetail, BigPage::Title),
    (Screen::Reader, BigPage::Reader),
    (Screen::Player, BigPage::Player),
];

#[test]
fn big_settings_round_trip() {
    let db = MangaDb::open_in_memory().unwrap();
    let s = db.load_settings();
    assert!(!s.big_screen && !s.big_screen_chosen);
    let mut s = s;
    s.big_screen = true;
    s.big_screen_chosen = true;
    db.save_settings(&s).unwrap();
    let s = db.load_settings();
    assert!(s.big_screen && s.big_screen_chosen);
}

#[test]
fn big_page_maps_screens() {
    let (_db, mut st) = on();
    let table = [
        (Screen::Main(MainTab::Library), BigPage::Grid),
        (Screen::Main(MainTab::Updates), BigPage::Updates),
        (Screen::Main(MainTab::Browse), BigPage::Browse),
        (Screen::Main(MainTab::History), BigPage::Kept),
        (Screen::Settings, BigPage::Kept),
        (Screen::Downloads, BigPage::Kept),
    ];
    for (s, p) in table.iter().chain(PAGES.iter()) {
        st.screen = s.clone();
        assert_eq!(st.big_page(), Some(*p), "{s:?}");
    }
    let (_db, mut st) = fresh();
    for (s, _) in table.iter().chain(PAGES.iter()) {
        st.screen = s.clone();
        assert_eq!(st.big_page(), None, "{s:?} with the mode off");
    }
}

#[test]
fn turning_on_by_hand_saves_and_lands_home() {
    let (db, mut st) = fresh();
    st.screen = Screen::Main(MainTab::More);
    st.push_screen(Screen::Settings);
    assert!(!st.back_stack.is_empty());
    st.take_cmds();
    st.set_big_screen(true, true, &db);
    assert!(st.big_on() && st.settings.big_screen && st.settings.big_screen_chosen);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(st.back_stack.is_empty());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: true })));
    let saved = db.load_settings();
    assert!(saved.big_screen && saved.big_screen_chosen);
}

#[test]
fn turning_off_keeps_the_page() {
    let (db, mut st) = on();
    st.push_screen(Screen::Settings);
    let page = st.screen.clone();
    st.set_big_screen(false, true, &db);
    assert!(!st.big_on());
    assert_eq!(st.screen, page);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::BigScreen { on: false })));
}

#[test]
fn start_choice_follows_the_rules() {
    // (arg, chosen, saved, deck) -> on
    let cases = [
        (Some(true), false, false, false, true),
        (Some(true), true, false, false, true),
        (Some(false), false, true, true, false),
        (Some(false), true, true, true, false),
        (None, true, true, false, true),
        (None, true, false, true, false),
        (None, false, false, true, true),
        (None, false, false, false, false),
    ];
    for (arg, chosen, saved, deck, want) in cases {
        let (db, mut st) = fresh();
        st.settings.big_screen_chosen = chosen;
        st.settings.big_screen = saved;
        st.big_start_choice(arg, deck, false, &db);
        assert_eq!(st.big_on(), want, "{arg:?} {chosen} {saved} {deck}");
        let saved_after = st.settings.big_screen;
        if arg.is_some() {
            assert_eq!(saved_after, saved, "an arg is never saved");
        }
        if arg.is_none() && !chosen && deck && want {
            assert!(saved_after, "the deck rule saves big_screen");
            assert!(!st.settings.big_screen_chosen);
            assert!(db.load_settings().big_screen);
        }
    }
}

#[test]
fn a_first_controller_press_on_a_first_start_turns_it_on_once() {
    let (db, mut st) = fresh();
    st.big_start_choice(None, false, true, &db);
    assert!(st.big.first_start && !st.big_on());
    assert!(st.big_note_input(true, &db));
    assert!(st.big_on());
    assert!(st.active_toast().is_some_and(|t| t.contains("F10")));
    st.set_big_screen(false, true, &db);
    assert!(st.settings.big_screen_chosen);

    // A new run that is not a first start: the pad changes nothing.
    st.big_start_choice(None, false, false, &db);
    assert!(!st.big.first_start);
    assert!(!st.big_note_input(true, &db));
    assert!(!st.big_on());

    // First start, but the mouse speaks first: stays off for the whole run.
    let (db, mut st) = fresh();
    st.big_start_choice(None, false, true, &db);
    assert!(!st.big_note_input(false, &db));
    assert!(!st.big_note_input(true, &db));
    assert!(!st.big_on());
}

#[test]
fn b_from_a_menu_page_returns_to_the_open_menu() {
    let (db, mut st) = on();
    st.big.menu_origin = Some((st.back_stack.len(), MenuEntry::Settings));
    st.push_screen(Screen::Settings);
    assert!(st.big_press(PadButton::B, 0, &db));
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.big.menu, Some(MenuEntry::Settings));
    assert!(st.big.menu_origin.is_none());
}

#[test]
fn b_on_the_home_with_nothing_behind_opens_the_menu() {
    let (db, mut st) = on();
    assert_eq!(st.big_page(), Some(BigPage::Grid));
    assert!(st.back_stack.is_empty());
    assert!(st.big_press(PadButton::B, 0, &db));
    assert_eq!(st.big.menu, Some(MenuEntry::Search));
}

#[test]
fn shoulder_buttons_walk_the_tabs_in_order() {
    let (db, mut st) = on();
    assert_eq!(st.big_tab(), Some(BigTab::Manga));
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Anime));
    assert_eq!(st.settings.media_kind, MediaKind::Anime);
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Updates));
    assert!(st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert!(!st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Browse));
    assert!(st.big_press(PadButton::LB, 0, &db));
    assert_eq!(st.big_tab(), Some(BigTab::Updates));
}

#[test]
fn with_the_mode_off_presses_do_nothing() {
    let (db, mut st) = fresh();
    let screen = st.screen.clone();
    assert!(!st.big_press(PadButton::A, 0, &db));
    assert!(!st.big_press(PadButton::B, 0, &db));
    assert!(!st.big_press(PadButton::RB, 0, &db));
    assert_eq!(st.screen, screen);
    assert!(st.take_cmds().is_empty());
    assert!(st.big.menu.is_none());
}

#[test]
fn big_screen_owns_input_on_its_pages_only() {
    let (_db, mut st) = fresh();
    assert!(!st.big_owns_input());
    let (_db, mut st2) = on();
    assert!(st2.big_owns_input());
    st2.screen = Screen::Settings;
    assert!(!st2.big_owns_input());
    st2.big.menu = Some(MenuEntry::Search);
    assert!(st2.big_owns_input());
    let _ = &mut st;
}

mod kept_look {
    use super::*;

    fn desk(w: f32, h: f32) -> (MangaDb, AppState) {
        let (db, mut st) = fresh();
        st.height = h;
        st.set_window_width(w);
        (db, st)
    }

    #[test]
    fn big_screen_draws_in_classic_without_changing_the_choice() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.settings.look = Look::Modern;
        st.settings.theme_mode = ThemeMode::Light;
        assert!(st.modern_look() && !st.classic_flat() && !st.dark());
        st.set_big_screen(true, true, &db);
        assert!(!st.modern_look() && st.classic_flat() && st.dark());
        assert_eq!(st.shown_look(), Look::Classic);
        assert_eq!(st.settings.look, Look::Modern);
        assert_eq!(st.settings.theme_mode, ThemeMode::Light);
        assert_eq!(db.load_settings().look, Look::Modern);
        st.set_big_screen(false, true, &db);
        assert!(st.modern_look() && !st.dark());
        assert_eq!(st.shown_look(), Look::Modern);
    }

    #[test]
    fn kept_pages_are_big_screen_size() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.settings.ui_scale = 1.3;
        st.apply_ui_scale();
        let off = st.density;
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert!((st.density - 1.65).abs() < 0.01, "{}", st.density);
        st.height = 1080.0;
        st.set_window_width(1920.0);
        assert!((st.density - 2.2275).abs() < 0.01, "{}", st.density);
        st.set_big_screen(false, true, &db);
        st.height = 800.0;
        st.set_window_width(1280.0);
        assert!((st.density - off).abs() < 0.001, "{} vs {off}", st.density);
    }

    #[test]
    fn kept_pages_have_no_side_panel_or_tab_bar() {
        let (db, mut st) = desk(1920.0, 1080.0);
        st.screen = Screen::Settings;
        assert!(st.side_frame() > 0.0);
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert_eq!(st.side_frame(), 0.0);
        assert_eq!(st.bar_tab(), None);
        assert!(!st.floating_bar());
    }

    #[test]
    fn kept_pages_leave_room_for_the_hints_strip() {
        let (db, mut st) = desk(1280.0, 800.0);
        st.bot_ins = 7.0;
        st.set_big_screen(true, true, &db);
        st.screen = Screen::Settings;
        st.fit_frame();
        assert_eq!(st.bot_ins, 64.0);
        st.screen = Screen::Reader;
        st.fit_frame();
        assert_eq!(st.bot_ins, 7.0);
        st.screen = Screen::Settings;
        st.fit_frame();
        st.set_big_screen(false, true, &db);
        st.fit_frame();
        assert_eq!(st.bot_ins, 7.0);
    }

    #[derive(PartialEq, Debug)]
    struct Snap(f32, f32, f32, f32, bool, bool, f32);

    fn snap(st: &AppState) -> Snap {
        Snap(st.density, st.side_frame(), st.bot_ins, st.top_ins, st.modern_look(), st.dark(), st.width)
    }

    #[test]
    fn the_normal_interface_is_untouched() {
        for look in [Look::Modern, Look::Classic] {
            for (w, h) in [(1280.0, 733.0), (1920.0, 1080.0)] {
                for screen in [Screen::Main(MainTab::Library), Screen::Settings, Screen::MangaDetail] {
                    let (db, mut st) = desk(w, h);
                    st.settings.look = look;
                    st.top_ins = 9.0;
                    st.bot_ins = 5.0;
                    st.screen = screen.clone();
                    st.fit_frame();
                    let before = snap(&st);
                    st.set_big_screen(true, true, &db);
                    st.fit_frame();
                    st.set_big_screen(false, true, &db);
                    // Turning the mode on lands on the home page; the person goes back to theirs.
                    st.screen = screen.clone();
                    st.fit_frame();
                    assert_eq!(snap(&st), before, "{look:?} {w}x{h} {screen:?}");
                }
            }
        }
    }
}
