//! The panels that used to rise from the bottom or appear in one frame (the Library's filter
//! sheet, the Download list, the Migrate question, the reader's and the player's settings) grow
//! out of the button that opened them and shrink back into it, as the glass menus do. Classic
//! and Modern with Frosted glass off keep what they had. Time moves by exact steps.

use super::*;
use glass_parts as gp;

fn library(phone: bool, look: Look, frosted: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if phone { 3.0 } else { 1.25 });
    st.desktop = !phone;
    st.width = if phone { 1080.0 } else { 1700.0 };
    st.height = if phone { 2400.0 } else { 1100.0 };
    st.top_ins = if phone { 72.0 } else { 0.0 };
    st.bot_ins = if phone { 48.0 } else { 0.0 };
    st.settings.look = look;
    st.settings.frosted_glass = frosted;
    st.settings.setup_done = true;
    st.motion.slow = 1.0;
    if !phone {
        st.set_window_width(1700.0);
    }
    st.screen = Screen::Main(MainTab::Library);
    st.bar_seen = true;
    (db, st)
}

fn run_to_rest(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

fn box_of(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

fn shape_box(s: &crate::motion::MenuShape) -> [f32; 4] {
    [s.x, s.y, s.w, s.h]
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    let (x, y) = (r.x + st.frame_shift() + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn filter_button(st: &AppState) -> Rect {
    st.header_rects().boxes[1]
}

// ---- E9: the Library's Filter / Sort / Display sheet ----

#[test]
fn the_library_sheet_grows_out_of_the_filter_button_and_shrinks_back() {
    for phone in [true, false] {
        let (db, mut st) = library(phone, Look::Modern, true);
        let button = filter_button(&st);
        tap(&mut st, &db, button);
        assert!(st.lib_sheet_open);
        st.advance_motion_ms(0.0);
        let v = st.pop_view().expect("the sheet is a glass panel in Modern with Frosted glass on");
        assert_eq!(v.panel, Some(PanelKind::Library));
        assert_eq!(v.source, button, "it grows out of the filter button");
        assert_eq!(shape_box(&st.pop_shape(&v)), box_of(button), "first frame: the button");
        assert!(!v.dim, "a list that hangs from a button does not dim the page");
        run_to_rest(&mut st);
        assert_eq!(shape_box(&st.pop_shape(&v)), box_of(v.rect), "last frame: the panel");
        let side = gp::SHEET_SIDE_DP * st.density;
        assert!(v.rect.x >= side - 0.5 && v.rect.x + v.rect.w <= st.width - side + 0.5, "inside the margins: {:?}", v.rect);
        if phone {
            // The kit's sheet: floating 8 above the bottom of the screen.
            assert!((v.rect.y + v.rect.h - (st.height - st.bot_ins - 8.0 * st.density)).abs() < 0.5, "floating along the bottom: {:?}", v.rect);
        } else {
            // On a computer it hangs from its button, like the Download list on a title's page.
            assert!(v.rect.y >= button.y + button.h - 0.5 && v.rect.y - (button.y + button.h) < 16.0 * st.density, "just under the button: {:?} against {button:?}", v.rect);
        }
        assert!(v.rect.y >= st.top_ins, "below the top: {:?}", v.rect);
        // Back shrinks it into the button again.
        st.handle_back(&db);
        assert!(!st.lib_sheet_open);
        let g = st.pop_view().expect("still drawn while it shrinks");
        assert_eq!(g.rect, v.rect);
        st.advance_motion_ms(60.0);
        let mid = st.pop_shape(&g);
        assert!(mid.w < v.rect.w && mid.h < v.rect.h, "shrinking");
        run_to_rest(&mut st);
        assert!(st.pop_view().is_none(), "gone when it has come home");
    }
}

#[test]
fn the_library_sheet_taps_still_work_on_the_glass_panel() {
    let (db, mut st) = library(true, Look::Modern, true);
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    run_to_rest(&mut st);
    let p = st.lib_panel().expect("the panel's places");
    // Filter tab: the first line is Unread.
    tap(&mut st, &db, p.tabs.taps[0]);
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Filter);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.rows[0]);
    assert!(st.library_filter.unread_only, "a tap on the first line turns Unread on");
    // Sort tab: a tap on another sort picks it.
    tap(&mut st, &db, p.tabs.taps[1]);
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Sort);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.rows[2]);
    assert_eq!(st.settings.library_sort, LibrarySort::ALL[2]);
    // Display tab: the three modes, the columns line and two switches.
    tap(&mut st, &db, p.tabs.taps[2]);
    let p = st.lib_panel().unwrap();
    let seg = p.modes.expect("the Display tab has the three modes");
    tap(&mut st, &db, seg.taps[2]);
    assert_eq!(st.settings.library_display, LibraryDisplay::List);
    let before = st.settings.show_unread_badges;
    tap(&mut st, &db, p.rows[2]);
    assert_ne!(st.settings.show_unread_badges, before, "the badge switch");
    let before = st.settings.show_category_tabs;
    tap(&mut st, &db, p.rows[3]);
    assert_ne!(st.settings.show_category_tabs, before, "the category tabs switch");
    // A tap outside the panel closes it.
    assert!(st.lib_sheet_open);
    let y = st.height * 0.5;
    tap(&mut st, &db, Rect::new(10.0, y, 4.0, 4.0));
    assert!(!st.lib_sheet_open);
}

#[test]
fn reduce_motion_fades_the_library_sheet_with_no_travel() {
    let (db, mut st) = library(true, Look::Modern, true);
    st.settings.reduce_chosen = true;
    st.settings.reduce_motion = true;
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    st.advance_motion_ms(40.0);
    let v = st.pop_view().unwrap();
    let s = st.pop_shape(&v);
    assert_eq!(shape_box(&s), box_of(v.rect), "no travel: it is where it ends from the first frame");
    assert!(s.materialise < 1.0, "it fades in");
}

#[test]
fn classic_keeps_the_old_sheet() {
    let (db, mut st) = library(true, Look::Classic, true);
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    assert!(st.lib_sheet_open);
    st.advance_motion_ms(0.0);
    assert!(st.pop_view().is_none(), "no glass panel");
    assert!(st.lib_panel().is_none());
    assert!(st.overlay_open(), "the old rising sheet is still the one that moves");
}

/// The owner, 2026-12-06: with Frosted glass off the Filter / Sort / Display sheet was still the
/// old one (three pills across the whole screen, no header), unlike every other sheet. It has
/// the same places with Frosted glass off as with it on; only what it is made of differs.
#[test]
fn with_frosted_glass_off_the_library_sheet_has_the_same_places_as_with_it_on() {
    for phone in [true, false] {
        let places = |frosted: bool| {
            let (db, mut st) = library(phone, Look::Modern, frosted);
            let button = filter_button(&st);
            tap(&mut st, &db, button);
            run_to_rest(&mut st);
            let p = st.lib_panel().unwrap_or_else(|| panic!("phone {phone} frosted {frosted}: the sheet's places"));
            (box_of(p.panel), p.bar.map(|b| box_of(b.close)), box_of(p.tabs.taps[1]), p.rows.len())
        };
        assert_eq!(places(false), places(true), "phone {phone}");
    }
    // And it answers taps there: a tab, then outside to close.
    let (db, mut st) = library(true, Look::Modern, false);
    let button = filter_button(&st);
    tap(&mut st, &db, button);
    run_to_rest(&mut st);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.tabs.taps[2]);
    assert_eq!(st.lib_sheet_tab, LibSheetTab::Display);
    assert!(st.lib_sheet_open);
    let p = st.lib_panel().unwrap();
    tap(&mut st, &db, p.bar.expect("a phone's sheet has the header").close);
    assert!(!st.lib_sheet_open, "the X closes it");
}

/// The owner, 2026-12-06, on a computer: "it open the modal on the bottom, why it not showing on
/// the near button like the one on manga detail?" On a computer it hangs under the filter button.
#[test]
fn on_a_computer_the_library_sheet_hangs_under_the_filter_button() {
    for frosted in [true, false] {
        let (db, mut st) = library(false, Look::Modern, frosted);
        let button = filter_button(&st);
        tap(&mut st, &db, button);
        run_to_rest(&mut st);
        let d = st.density;
        let (p, a) = (st.lib_panel().expect("the panel"), st.lib_anchor());
        assert!(p.bar.is_none(), "frosted {frosted}: no phone header with a grabber");
        assert!(p.panel.y >= a.y + a.h - 0.5 && p.panel.y <= a.y + a.h + 16.0 * d, "frosted {frosted}: just under the button: {:?} against {:?}", p.panel, a);
        assert!(p.panel.x + p.panel.w <= a.x + a.w + 16.0 * d && p.panel.x + p.panel.w >= a.x, "frosted {frosted}: ending at the button's side");
        assert!(p.panel.w <= 400.0 * d, "frosted {frosted}: a small panel, not the window's width: {}", p.panel.w);
        assert!(p.panel.y + p.panel.h < st.height * 0.75, "frosted {frosted}: not along the bottom");
    }
}

// ---- F3: the Migrate question ----

fn asking(from: Rect) -> (MangaDb, AppState) {
    let (db, mut st) = library(true, Look::Modern, true);
    st.screen = Screen::Main(MainTab::Library);
    st.migrate_confirm = Some(MigrateConfirmState { from, ..Default::default() });
    (db, st)
}

#[test]
fn the_migrate_question_grows_out_of_the_tapped_result_and_shrinks_back() {
    let from = Rect::new(600.0, 1500.0, 300.0, 440.0);
    let (db, mut st) = asking(from);
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass panel in Modern with Frosted glass on");
    assert_eq!(v.panel, Some(PanelKind::Migrate));
    assert_eq!(v.source, from, "it grows out of the result that was tapped");
    assert!(v.dim, "a question dims the page behind it");
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], box_of(from), "first frame: the result");
    let side = gp::SHEET_SIDE_DP * st.density;
    assert!(v.rect.x >= side - 0.5 && v.rect.x + v.rect.w <= st.width - side + 0.5, "inset from the sides: {:?}", v.rect);
    assert!((v.rect.y + v.rect.h - (st.height - st.bot_ins - 8.0 * st.density)).abs() < 0.5, "the kit's sheet, floating 8 above the bottom: {:?}", v.rect);
    run_to_rest(&mut st);
    assert_eq!(shape_box(&st.pop_shape(&v)), box_of(v.rect));
    st.handle_back(&db);
    assert!(st.migrate_confirm.is_none());
    let g = st.pop_view().expect("drawn while it shrinks");
    assert_eq!(g.rect, v.rect);
    run_to_rest(&mut st);
    assert!(st.pop_view().is_none());
}

#[test]
fn the_migrate_questions_options_and_buttons_still_answer_taps() {
    let (db, mut st) = asking(Rect::new(600.0, 1500.0, 300.0, 440.0));
    run_to_rest(&mut st);
    let (_, body, row_h, btn_y, btn_h) = st.migrate_confirm_layout();
    let p = st.migrate_panel();
    assert!(body > p.y && btn_y + btn_h <= p.y + p.h, "rows and buttons are inside the panel");
    tap(&mut st, &db, Rect::new(p.x + 40.0, body + row_h * 0.5, 10.0, 2.0));
    assert!(st.migrate_confirm.as_ref().unwrap().migrate_chapters, "first option");
    let (_, go) = st.migrate_confirm_buttons();
    let m = Rect::new(go.x + go.w * 0.5, go.y + go.h * 0.5, 4.0, 2.0);
    tap(&mut st, &db, m);
    assert!(st.migrate_confirm.as_ref().unwrap().migrating, "Migrate");
    let (_, mut st) = asking(Rect::new(600.0, 1500.0, 300.0, 440.0));
    let (cancel, _) = st.migrate_confirm_buttons();
    tap(&mut st, &db, Rect::new(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, 4.0, 2.0));
    assert!(st.migrate_confirm.is_none(), "the round X cancels");
    let (_, mut st) = asking(Rect::new(600.0, 1500.0, 300.0, 440.0));
    tap(&mut st, &db, Rect::new(10.0, 10.0, 4.0, 4.0));
    assert!(st.migrate_confirm.is_none(), "a tap outside the panel closes it");
}

#[test]
fn classic_keeps_the_migrate_sheet_along_the_bottom() {
    for (look, frosted) in [(Look::Classic, true), (Look::Classic, false)] {
        let (_db, mut st) = asking(Rect::default());
        st.settings.look = look;
        st.settings.frosted_glass = frosted;
        st.advance_motion_ms(0.0);
        assert!(st.pop_view().is_none(), "{look:?}");
        let p = st.migrate_panel();
        assert_eq!((p.x, p.w, p.y + p.h), (0.0, st.width, st.height), "{look:?}: the old full-width sheet");
        assert!(st.overlay_open());
    }
}

// ---- an anime never says Read ----

#[test]
fn the_library_sheet_speaks_of_watching_and_episodes_on_the_anime_half() {
    let (_db, mut st) = library(true, Look::Modern, true);
    st.settings.media_kind = MediaKind::Manga;
    let m = st.lib_words();
    assert_eq!((m.unread, m.sort[1], m.sort[2], m.sort[3], m.sort[4], m.badge), ("Unread", "Last read", "Unread count", "Total chapters", "Latest chapter", "Show unread count badge"));
    st.settings.media_kind = MediaKind::Anime;
    let a = st.lib_words();
    assert_eq!((a.unread, a.sort[1], a.sort[2], a.sort[3], a.sort[4], a.badge), ("Unwatched", "Last watched", "Unwatched count", "Total episodes", "Latest episode", "Show unwatched count badge"));
    for w in std::iter::once(a.unread).chain(a.sort).chain([a.badge]) {
        assert!(!w.to_lowercase().contains("read") && !w.to_lowercase().contains("chapter"), "{w}");
    }
}

#[test]
fn the_migrate_question_speaks_of_watching_for_an_anime_and_keeps_its_lines_short_in_glass() {
    let (_db, mut st) = asking(Rect::new(600.0, 1500.0, 300.0, 440.0));
    st.migrate_confirm.as_mut().unwrap().old_manga.kind = 1;
    let a = st.migrate_words();
    assert_eq!(a.title, "Migrate anime?");
    assert!(!a.progress.to_lowercase().contains("read") && !a.progress.to_lowercase().contains("chapter"), "{}", a.progress);
    st.migrate_confirm.as_mut().unwrap().old_manga.kind = 0;
    let m = st.migrate_words();
    assert_eq!(m.title, "Migrate manga?");
    for w in [m.progress, m.categories, m.remove, a.progress, a.categories, a.remove] {
        assert!(w.chars().count() <= 26, "short enough for the switch row: {w}");
    }
    // Modern's words do not depend on Frosted glass.
    let (_db, mut st) = asking(Rect::default());
    st.settings.frosted_glass = false;
    assert_eq!(st.migrate_words().progress, m.progress);
    // Classic keeps its words (an anime's still say watched).
    st.settings.look = Look::Classic;
    assert_eq!(st.migrate_words().progress, "Transfer read chapter progress");
    assert_eq!(st.migrate_words().remove, "Remove old entry from Library");
}

#[test]
fn the_settings_sort_list_and_badge_rows_say_watching_on_the_anime_half() {
    use crate::ui::{Choice, SettingsSection};
    let bad = |w: &str| {
        let l = w.to_lowercase();
        l.contains("read") || l.contains("chapter")
    };
    let (_db, mut st) = library(true, Look::Modern, true);
    st.settings.media_kind = MediaKind::Manga;
    let (manga, _) = st.choice_options(Choice::LibrarySort);
    assert!(manga.iter().any(|w| w == "Unread count") && manga.iter().any(|w| w == "Total chapters"), "manga keeps its words: {manga:?}");
    assert_eq!(st.appearance_row_words(2).0, "Unread badges");
    st.settings.media_kind = MediaKind::Anime;
    let (anime, _) = st.choice_options(Choice::LibrarySort);
    assert!(anime.iter().all(|w| !bad(w)), "the Settings sort list says read or chapter for an anime: {anime:?}");
    assert!(!bad(st.appearance_row_words(2).0), "{}", st.appearance_row_words(2).0);
    for (name, note, _) in st.settings_rows(SettingsSection::Appearance) {
        assert!(!bad(&name) && !bad(&note), "an Appearance row says read or chapter for an anime: {name} / {note}");
    }
}

#[test]
fn the_migrate_questions_buttons_answer_only_where_they_are_drawn() {
    // Cancel's whole face cancels, right up to its edge; the gap between the two does nothing.
    for (look, frosted) in [(Look::Modern, true), (Look::Modern, false), (Look::Classic, false)] {
        let (db, mut st) = library(true, look, frosted);
        st.screen = Screen::Main(MainTab::Library);
        let ask = |st: &mut AppState| {
            st.migrate_confirm = Some(MigrateConfirmState { from: Rect::new(600.0, 1500.0, 300.0, 440.0), ..Default::default() });
            for _ in 0..40 {
                st.advance_motion_ms(50.0);
            }
            st.cmds.clear();
        };
        ask(&mut st);
        let (cancel, go) = st.migrate_confirm_buttons();
        assert!(cancel.x + cancel.w < go.x && cancel.w > 0.0 && go.w > 0.0, "{look:?}: two buttons side by side");
        let y = cancel.y + cancel.h * 0.5;
        // Cancel's right edge, just inside.
        tap(&mut st, &db, Rect::new(cancel.x + cancel.w - 2.5, y - 0.5, 1.0, 1.0));
        assert!(st.migrate_confirm.is_none(), "{look:?} frosted {frosted}: Cancel's right edge cancels");
        assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })), "{look:?}: and starts nothing");
        // The gap between the buttons: nothing happens.
        ask(&mut st);
        tap(&mut st, &db, Rect::new((cancel.x + cancel.w + go.x) * 0.5 - 0.5, y - 0.5, 1.0, 1.0));
        assert!(st.migrate_confirm.as_ref().is_some_and(|m| !m.migrating), "{look:?}: the gap does nothing");
        // Migrate's own face starts it.
        tap(&mut st, &db, Rect::new(go.x + go.w * 0.5 - 0.5, y - 0.5, 1.0, 1.0));
        assert!(st.migrate_confirm.as_ref().is_some_and(|m| m.migrating), "{look:?}: Migrate starts it");
    }
}
