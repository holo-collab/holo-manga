//! Big-screen mode's highlight on the kept pages and on every panel that opens over a page.
//! The walks below are the rules every page keeps: exactly one thing highlighted, every
//! direction either moves or is a real edge, every control can be reached from the first, the
//! frame is never cut by the page's edge, and B always leads somewhere.

use super::big_kept_samples::{extensions_tab_sample, kept_sample, kept_setup, KeptPage};
use super::modal_samples::modal_sample;
use super::*;
use std::collections::HashSet;

const SIZES: [(f32, f32); 5] = [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)];
const DIRS: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
const NOW: u64 = 5_000;
/// Scroll positions closer than this count as one place in the walk.
const BUCKET: f32 = 60.0;

fn centre(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// Whether some other target's centre lies beyond `from` in `d` (the rule's own wording).
fn something_beyond(from: Rect, d: Dir, all: &[Target]) -> bool {
    let (fx, fy) = centre(from);
    all.iter().filter(|t| t.rect != from).any(|t| {
        let (cx, cy) = centre(t.rect);
        match d {
            Dir::Up => fy - cy > 1.0,
            Dir::Down => cy - fy > 1.0,
            Dir::Left => fx - cx > 1.0,
            Dir::Right => cx - fx > 1.0,
        }
    })
}

/// Pages that have nothing to press in their sample (a state with no controls at all).
const NO_TARGETS: [KeptPage; 0] = [];

#[derive(Clone, Copy)]
struct Snap {
    scroll: f32,
    focus: Option<u64>,
    rect: Rect,
    page: u64,
}

fn snap(st: &AppState) -> Snap {
    Snap { scroll: st.kept_scroll_pos(), focus: st.big.focus, rect: st.big.focus_rect, page: st.big.focus_page }
}

fn restore(st: &mut AppState, s: Snap) {
    // A panel's own list scrolls apart from the page behind it.
    if st.jump_open {
        st.jump_scroll = s.scroll;
    } else {
        st.scroll_y = s.scroll;
    }
    st.big.focus = s.focus;
    st.big.focus_rect = s.rect;
    st.big.focus_page = s.page;
}

fn unique(ts: &[Target], label: &str) {
    let ids: HashSet<u64> = ts.iter().map(|t| t.id).collect();
    assert_eq!(ids.len(), ts.len(), "{label}: two targets share an id");
}

/// Where the frame must stay: the page's band (when it can scroll) and the window's width.
fn frame_inside(st: &AppState, r: Rect, label: &str) {
    let (top, bottom) = st.kept_band();
    assert!(r.x >= -0.5 && r.x + r.w <= st.window_w() + 0.5, "{label}: frame cut by the side edge {r:?}");
    if st.kept_is_pinned(Rect::new(r.x - st.frame_shift(), r.y, r.w, r.h)) && st.modal_shape().is_none() {
        // A control in the header, a pinned column or a bar: it never scrolls.
        return;
    }
    assert!(r.y + r.h > top && r.y < bottom, "{label}: frame off the page {r:?}");
    if st.scroll_y > 0.5 {
        assert!(r.y > top + 0.5, "{label}: frame clipped by the header, page could scroll up {r:?} scroll {}", st.scroll_y);
    }
    if st.scroll_y < st.bs_kept_scroll_room().max - 0.5 {
        assert!(r.y + r.h < bottom - 0.5, "{label}: frame clipped by the bottom edge, page could scroll down {r:?} scroll {}", st.scroll_y);
    }
}

/// The whole rule set for a page the engine drives (a kept page, with or without a panel):
/// real button presses through `big_press`.
fn walk(st: &mut AppState, db: &MangaDb, label: &str, inside: Option<Rect>) {
    walk_with(st, db, label, inside, false)
}

fn walk_with(st: &mut AppState, db: &MangaDb, label: &str, inside: Option<Rect>, may_be_empty: bool) {
    // The open panel's shape is in page positions; the targets are in window positions.
    let inside = inside.map(|m| Rect::new(m.x + st.frame_shift(), m.y, m.w, m.h));
    assert_eq!(st.big_page(), Some(BigPage::Kept), "{label}");
    let targets = st.big_targets();
    unique(&targets, label);
    if inside.is_none() {
        // Nothing sits under the hints strip (the normal interface's tab bar is not here).
        let bottom = st.height - st.bot_ins;
        for t in &targets {
            assert!(t.rect.y + t.rect.h <= bottom + 0.5, "{label}: a target under the hints strip {:?}", t.rect);
        }
    }
    if let Some(shape) = inside {
        for t in &targets {
            let (cx, cy) = centre(t.rect);
            assert!(shape.contains(cx, cy), "{label}: a target outside the open panel {:?} vs {shape:?}", t.rect);
        }
    }
    let before_b = (st.screen.clone(), st.back_stack.len(), st.modal_shape().map(|m| m.0), st.big.menu.is_some(), st.search_active, format!("{:?}", st.browse_subtab));
    if targets.is_empty() {
        assert!(may_be_empty, "{label}: a page with nothing to press");
        assert!(st.big_focus_target().is_none(), "{label}: highlight with nothing to sit on");
        b_leads_somewhere(st, db, label, before_b);
        return;
    }
    // Rule 1: exactly one thing is highlighted.
    let first = st.big_focus_target().expect("a page with targets highlights one");
    assert_eq!(targets.iter().filter(|t| t.id == first.id).count(), 1, "{label}: highlight is not on exactly one target");
    let start = snap(st);

    // Rules 2 and 3: every direction from every state moves or is a real edge; all reachable.
    let mut seen: HashSet<(i32, u64)> = HashSet::new();
    let mut reached: HashSet<u64> = HashSet::new();
    let mut todo = vec![start];
    seen.insert(((start.scroll / BUCKET).round() as i32, start.focus.unwrap()));
    reached.insert(start.focus.unwrap());
    while let Some(node) = todo.pop() {
        assert!(seen.len() < 4000, "{label}: the walk does not end");
        for d in DIRS {
            restore(st, node);
            let all = st.big_targets();
            let cur = all.iter().find(|t| Some(t.id) == st.big.focus).unwrap_or_else(|| panic!("{label}: focus lost its target before {d:?}")).rect;
            let was = snap(st);
            assert!(st.big_press(PadButton::Pad(d), NOW, db), "{label}: {d:?} was not used");
            let now = snap(st);
            let moved = now.focus != was.focus || (now.scroll - was.scroll).abs() > 0.5;
            if !moved {
                // A deliberate edge: nothing beyond and the page cannot scroll further.
                assert!(!something_beyond(cur, d, &all), "{label}: {d:?} from {cur:?} went nowhere but something lies beyond");
                match d {
                    Dir::Down => assert!(was.scroll >= st.bs_kept_scroll_room().max - 0.5, "{label}: Down stopped with room left to scroll"),
                    Dir::Up => assert!(was.scroll <= 0.5, "{label}: Up stopped with room left to scroll"),
                    _ => {}
                }
                continue;
            }
            let after = st.big_targets();
            let on = after.iter().find(|t| Some(t.id) == now.focus);
            let on = on.unwrap_or_else(|| panic!("{label}: after {d:?} the highlight is on nothing: was {:?} at scroll {} now {:?} at scroll {}, targets {:?}", was.rect, was.scroll, now.rect, now.scroll, after.iter().map(|t| t.rect).collect::<Vec<_>>())).rect;
            frame_inside(st, on, label);
            if let Some(shape) = inside {
                let (cx, cy) = centre(on);
                assert!(shape.contains(cx, cy), "{label}: the highlight left the open panel");
            }
            reached.insert(now.focus.unwrap());
            if seen.insert(((now.scroll / BUCKET).round() as i32, now.focus.unwrap())) {
                todo.push(now);
            }
        }
    }
    // Every control that shows fully, at any scroll position, was reached.
    restore(st, start);
    let (top, bottom) = st.kept_band();
    let steps = 8;
    for k in 0..=steps {
        st.scroll_y = st.max_scroll * k as f32 / steps as f32;
        for t in st.big_targets() {
            if t.rect.y > top + 0.5 && t.rect.y + t.rect.h < bottom - 0.5 {
                assert!(reached.contains(&t.id), "{label}: a control cannot be reached from the first one: {:?} at scroll {}", t.rect, st.scroll_y);
            }
        }
    }
    restore(st, start);
    b_leads_somewhere(st, db, label, before_b);
}

fn b_leads_somewhere(st: &mut AppState, db: &MangaDb, label: &str, before: (Screen, usize, Option<ModalKind>, bool, bool, String)) {
    assert!(st.big_press(PadButton::B, NOW, db), "{label}: B was not used");
    let after = (st.screen.clone(), st.back_stack.len(), st.modal_shape().map(|m| m.0), st.big.menu.is_some(), st.search_active, format!("{:?}", st.browse_subtab));
    assert_ne!(before, after, "{label}: B led nowhere");
}

#[test]
fn every_kept_page_keeps_the_highlight_rules() {
    for (w, h) in SIZES {
        for p in KeptPage::ALL {
            let (db, mut st) = kept_sample(p, kept_setup(w, h));
            walk_with(&mut st, &db, &format!("{p:?} {w}x{h}"), None, NO_TARGETS.contains(&p));
        }
    }
}

#[test]
fn the_kept_page_list_covers_every_screen() {
    for p in KeptPage::ALL {
        assert_eq!(KeptPage::of(&p.screen()), Some(p), "{p:?}");
    }
    let mut seen = HashSet::new();
    for p in KeptPage::ALL {
        assert!(seen.insert(format!("{:?}", p.screen())), "{p:?} twice");
    }
    let (_, st) = kept_sample(KeptPage::Settings, kept_setup(1280.0, 800.0));
    assert_eq!(st.big_page(), Some(BigPage::Kept));
    for s in [Screen::Main(MainTab::Library), Screen::SourceBrowse, Screen::GlobalSearch, Screen::MangaDetail, Screen::Reader, Screen::Player] {
        assert_eq!(KeptPage::of(&s), None);
    }
}

fn open_sample_modal(kind: ModalKind, w: f32, h: f32) -> (MangaDb, AppState) {
    let (db, mut st) = modal_sample(kind, kept_setup(w, h));
    st.big.on = true;
    st.apply_ui_scale();
    st.fit_frame();
    (db, st)
}

#[test]
fn every_panel_keeps_the_highlight_inside_until_it_closes() {
    for (w, h) in SIZES {
        for kind in ModalKind::ALL {
            let label = format!("{kind:?} {w}x{h}");
            let (db, mut st) = open_sample_modal(kind, w, h);
            let (k, shape) = st.modal_shape().unwrap_or_else(|| panic!("{label}: no panel is open"));
            // The download sheet is the phone's; a computer's window opens the title menu.
            assert!(k == kind || (kind == ModalKind::DownloadSheet && k == ModalKind::TitleMenu), "{label}: {k:?}");
            let targets = st.kept_spot_targets();
            unique(&targets, &label);
            if kind != ModalKind::PickLoading {
                assert!(!targets.is_empty(), "{label}: a panel with nothing to press");
            }
            for t in &targets {
                let (cx, cy) = centre(t.rect);
                assert!(Rect::new(shape.x + st.frame_shift(), shape.y, shape.w, shape.h).contains(cx, cy), "{label}: a target outside the panel {:?} vs {shape:?}", t.rect);
            }
            if st.big_page() == Some(BigPage::Kept) {
                walk(&mut st, &db, &label, Some(shape));
            } else if !targets.is_empty() {
                // The page behind is another task's: the panel's own targets still follow the rules.
                let rects: Vec<Rect> = targets.iter().map(|t| t.rect).collect();
                let reach = big_nav::reachable(0, &rects);
                assert!(reach.iter().all(|r| *r), "{label}: a control cannot be reached from the first one: {:?}", rects.iter().zip(&reach).filter(|(_, r)| !**r).map(|(r, _)| *r).collect::<Vec<_>>());
                for (i, r) in rects.iter().enumerate() {
                    for d in DIRS {
                        let go = big_nav::step(*r, d, &rects);
                        assert_eq!(go.is_none(), !something_beyond(*r, d, &targets), "{label}: {d:?} from target {i}");
                    }
                }
            }
            // B closes the panel (or leaves the page behind it).
            if !(st.big_page() == Some(BigPage::Kept)) {
                let before = (st.screen.clone(), st.back_stack.len(), st.modal_shape().map(|m| m.0));
                // (The page behind may have a layer of its own that takes B first; the plain
                // step back is what the panel must answer.)
                st.big_back(&db);
                let after = (st.screen.clone(), st.back_stack.len(), st.modal_shape().map(|m| m.0));
                assert_ne!(before, after, "{label}: B led nowhere");
            } else {
                assert!(st.modal_shape().is_none_or(|(k2, _)| k2 != kind) || st.screen != Screen::Settings, "{label}: B did not close the panel");
            }
        }
    }
}

#[test]
fn panels_over_kept_pages_hold_the_highlight_inside() {
    for (w, h) in SIZES {
        // A question over History, over Add-ons, a choice list over Settings.
        let cases: Vec<(&str, KeptPage, fn(&mut AppState))> = vec![
            ("history question", KeptPage::History, |st| st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None })),
            ("add-on question", KeptPage::Addons, |st| st.addons.asking_delete = Some(Addon::NvidiaRtx)),
            ("choice list", KeptPage::Settings, |st| st.choice_menu = Some((Choice::LibraryDisplay, Rect::new(40.0, 300.0, 600.0, 60.0)))),
        ];
        for (name, page, open) in cases {
            let label = format!("{name} {w}x{h}");
            let (db, mut st) = kept_sample(page, kept_setup(w, h));
            open(&mut st);
            let (_, shape) = st.modal_shape().unwrap_or_else(|| panic!("{label}: nothing opened"));
            walk(&mut st, &db, &label, Some(shape));
            assert!(st.modal_shape().is_none(), "{label}: B left the panel open");
        }
    }
}

#[test]
fn scrolling_down_reaches_the_end_of_a_long_page() {
    let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Library), kept_setup(1280.0, 800.0));
    assert!(st.max_scroll > 100.0, "the page is long enough to scroll: {}", st.max_scroll);
    for _ in 0..200 {
        st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    }
    assert!((st.scroll_y - st.max_scroll).abs() < 1.0, "scroll {} of {}", st.scroll_y, st.max_scroll);
    let all = st.big_targets();
    let last = all.iter().filter(|t| t.rect.y > st.kept_band().0).max_by(|a, b| (a.rect.y + a.rect.h).total_cmp(&(b.rect.y + b.rect.h))).unwrap();
    assert_eq!(st.big.focus, Some(last.id), "the lowest control is highlighted at the end");
    // And back up to the top.
    for _ in 0..200 {
        st.big_press(PadButton::Pad(Dir::Up), NOW, &db);
    }
    assert!(st.scroll_y < 1.0, "back at the top: {}", st.scroll_y);
}

#[test]
fn a_presses_what_the_frame_is_on() {
    let (db, mut st) = kept_sample(KeptPage::Settings, kept_setup(1280.0, 800.0));
    let first = st.big_focus_target().unwrap();
    // The first row of the Settings list is Appearance.
    assert!(st.big_press(PadButton::A, NOW, &db));
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "first row {:?}", first.rect);
    // B goes back to the list, then Down and A open the next section.
    assert!(st.big_press(PadButton::B, NOW, &db));
    assert_eq!(st.screen, Screen::Settings);
    st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    st.big_press(PadButton::A, NOW, &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Library));
}

#[test]
fn y_does_a_long_press_where_the_page_has_one() {
    // A title page's chapter row picks the chapter on a hold; the same hold is what Y does.
    let (db, mut st) = kept_sample(KeptPage::History, kept_setup(1280.0, 800.0));
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/hold".into(), title: "Held".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=8).map(|i| ChapterItem { url: format!("/h{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    let row = st.detail_row_rect(1).expect("a chapter row");
    let t = Rect::new(row.x + st.frame_shift(), row.y, row.w, row.h);
    assert!(!st.selecting_chapters());
    st.kept_hold(t, NOW, &db);
    assert!(st.selecting_chapters(), "the hold picked the row");
    // On a kept page with no hold, Y does nothing and says so.
    let (db, mut st) = kept_sample(KeptPage::Downloads, kept_setup(1280.0, 800.0));
    st.big_focus_target();
    let (screen, depth) = (st.screen.clone(), st.back_stack.len());
    st.big_press(PadButton::Y, NOW, &db);
    assert_eq!((st.screen.clone(), st.back_stack.len()), (screen, depth));
    assert!(!st.modal_open());
}

#[test]
fn a_tap_point_is_on_its_own_control() {
    for (w, h) in SIZES {
        for p in KeptPage::ALL {
            let (_db, st) = kept_sample(p, kept_setup(w, h));
            let all = st.kept_spot_targets();
            assert!(!all.is_empty() || NO_TARGETS.contains(&p), "{p:?} {w}x{h}: no targets");
            for t in all {
                let (x, y) = st.kept_tap_point(t.rect);
                assert!(t.rect.contains(x, y), "{p:?} {w}x{h}: tap point outside {:?}", t.rect);
                let hit = st.hover_spot_at(x, y).map(|s| s.rect);
                // A control the page's hover list knows is hit exactly; one it leaves out is
                // hit where no other hover spot is.
                // (The lit box may be the spot kept off the window's edge by the page margin.)
                let known = st.hover_spots_at_probe(None).iter().map(|s| Rect::new(s.rect.x + st.frame_shift(), s.rect.y, s.rect.w, s.rect.h)).find(|r| st.kept_inset(*r) == t.rect);
                if let Some(spot) = known {
                    assert_eq!(hit, Some(spot), "{p:?} {w}x{h}: a tap at ({x},{y}) lands on {hit:?}, not {:?}", t.rect);
                } else {
                    assert!(hit.is_none(), "{p:?} {w}x{h}: a tap at ({x},{y}) lands on {hit:?}, not {:?}", t.rect);
                }
            }
        }
    }
}

#[test]
fn a_switch_row_toggles_with_a_and_a_choice_row_opens_a_list() {
    let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Library), kept_setup(1280.0, 800.0));
    let before = st.settings.clone();
    let mut opened = false;
    let mut changed = false;
    // Press A on each row in turn; a switch changes the saved settings, a choice opens its list.
    let n = st.big_targets().len();
    for i in 0..n {
        let (db2, mut st2) = kept_sample(KeptPage::Section(SettingsSection::Library), kept_setup(1280.0, 800.0));
        for _ in 0..i {
            st2.big_press(PadButton::Pad(Dir::Down), NOW, &db2);
        }
        st2.big_press(PadButton::A, NOW, &db2);
        opened |= st2.choice_menu.is_some();
        changed |= format!("{:?}", st2.settings) != format!("{:?}", before);
    }
    let _ = db;
    assert!(opened, "some row opens a list");
    assert!(changed, "some row is a switch");
}

#[test]
fn with_the_mode_off_nothing_here_runs() {
    let (db, mut st) = kept_sample(KeptPage::Settings, kept_setup(1280.0, 800.0));
    st.big.on = false;
    assert!(st.big_targets().is_empty());
    assert!(!st.big_press(PadButton::A, NOW, &db));
    assert_eq!(st.screen, Screen::Settings);
    assert_eq!(st.big_focus_rect(), None);
}

#[test]
fn the_page_room_is_what_the_page_can_scroll() {
    let (_db, st) = kept_sample(KeptPage::Section(SettingsSection::Library), kept_setup(1280.0, 800.0));
    let room = st.bs_kept_scroll_room();
    assert_eq!(room.max, st.max_scroll);
    let (top, bottom) = st.kept_band();
    assert_eq!((room.area.y, room.area.y + room.area.h), (top, bottom));
    assert_eq!(st.bs_kept_hints(), vec![(PadButton::A, "Select"), (PadButton::B, "Back")]);
}

#[test]
fn scrolling_moves_the_page_like_the_wheel() {
    let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Library), kept_setup(1280.0, 800.0));
    let s0 = st.scroll_y;
    st.kept_scroll(-120.0, NOW, &db);
    assert!(st.scroll_y > s0 + 100.0 && st.scroll_y <= s0 + 120.5, "{} -> {}", s0, st.scroll_y);
    let s1 = st.scroll_y;
    st.kept_scroll(60.0, NOW, &db);
    assert!(st.scroll_y < s1 - 40.0, "{} -> {}", s1, st.scroll_y);
    assert!(!st.touch.active, "the drag was let go");
}

#[test]
fn pages_the_hover_list_leaves_out_still_have_their_controls() {
    // These pages' clicks are not in the hover list; the highlight must still reach their rows
    // and buttons, not only Back.
    let pages = [
        KeptPage::Extensions,
        KeptPage::Categories,
        KeptPage::MigrateSource,
        KeptPage::MigrateList,
        KeptPage::UpdateErrors,
        KeptPage::SourceFilters,
        KeptPage::Languages,
        KeptPage::BulkMigrate,
        KeptPage::Translations,
        KeptPage::TranslationLog,
        KeptPage::TranslateModels,
        KeptPage::TranslateLanguages,
        KeptPage::Downloads,
    ];
    for (w, h) in SIZES {
        for p in pages {
            let (_db, st) = kept_sample(p, kept_setup(w, h));
            let (top, _) = st.kept_band();
            let in_body = st.kept_spot_targets().iter().filter(|t| t.rect.y >= top - 0.5).count();
            assert!(in_body >= 1, "{p:?} {w}x{h}: nothing to press below the header");
        }
    }
}

#[test]
fn those_controls_do_what_their_page_does() {
    let (w, h) = (1280.0, 800.0);
    let press_first_body = |p: KeptPage, down: usize| {
        let (db, mut st) = kept_sample(p, kept_setup(w, h));
        let (top, _) = st.kept_band();
        // Start on the first control below the header.
        let first = st.kept_spot_targets().into_iter().find(|t| t.rect.y >= top - 0.5).unwrap();
        st.big_focus_target();
        st.big.focus = Some(first.id);
        st.big.focus_rect = first.rect;
        for _ in 0..down {
            st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
        }
        (db, st)
    };
    // The language to translate into: a row chooses it and the page closes.
    let (db, mut st) = press_first_body(KeptPage::TranslateLanguages, 1);
    st.big_press(PadButton::A, NOW, &db);
    assert_ne!(st.screen, Screen::TranslateLanguages, "the choice closed the page");
    // A run on the Translations page opens its log.
    let (db, mut st) = press_first_body(KeptPage::Translations, 0);
    st.big_press(PadButton::A, NOW, &db);
    assert_eq!(st.screen, Screen::TranslationLog);
    // A filter row toggles.
    let (db, mut st) = press_first_body(KeptPage::SourceFilters, 1);
    let before = format!("{:?}", st.browse_filters);
    st.big_press(PadButton::A, NOW, &db);
    assert_ne!(before, format!("{:?}", st.browse_filters), "a tick box changed");
    // A bulk row's tick box.
    let (db, mut st) = press_first_body(KeptPage::BulkMigrate, 0);
    let was: Vec<bool> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.include).collect();
    st.big_press(PadButton::A, NOW, &db);
    let now: Vec<bool> = st.bulk.as_ref().unwrap().items.iter().map(|i| i.include).collect();
    assert_ne!(was, now, "the first row's tick box changed");
    // A language row on the languages page toggles its language.
    let (db, mut st) = press_first_body(KeptPage::Languages, 0);
    let was = st.settings.clone();
    st.big_press(PadButton::A, NOW, &db);
    assert_ne!(format!("{was:?}"), format!("{:?}", st.settings), "a language was switched");
}

#[test]
fn a_panels_list_scrolls_like_the_wheel() {
    let (_db, mut st) = open_sample_modal(ModalKind::Jump, 1280.0, 800.0);
    let db = MangaDb::open_in_memory().unwrap();
    assert!(st.bs_kept_scroll_room().max > 100.0, "the episode list is long: {}", st.bs_kept_scroll_room().max);
    let before = st.jump_scroll;
    let moved = st.kept_scroll_by(-150.0, NOW, &db);
    assert!(moved > 100.0 && st.jump_scroll > before, "the list scrolled {moved}");
    assert!(st.jump_open, "the panel stayed open: the drag was no tap");
}

#[test]
fn a_short_scroll_is_never_a_tap() {
    // A wish of a few pixels still goes past the touch slop: it must not press the page.
    let (db, mut st) = kept_sample(KeptPage::History, kept_setup(1280.0, 800.0));
    let screen = st.screen.clone();
    for dy in [-3.0, 3.0, -0.5] {
        st.kept_scroll_by(dy, NOW, &db);
        assert_eq!(st.screen, screen, "dy {dy}");
        assert!(!st.touch.active);
    }
}

#[test]
fn closing_a_panel_puts_the_highlight_back_on_the_row_that_opened_it() {
    let (w, h) = (1280.0, 800.0);
    let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Reader), kept_setup(w, h));
    // The row that opens a list: press A down the page until one does.
    let mut opener = None;
    for _ in 0..12 {
        let on = st.big_focus_target().unwrap();
        st.big_press(PadButton::A, NOW, &db);
        if st.choice_menu.is_some() {
            opener = Some(on);
            break;
        }
        // A switch row changed, not a list: go on to the next row.
        st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    }
    let opener = opener.expect("some row opens a list");
    assert!(st.modal_open());
    // Move inside the list, then B closes it: the highlight is back on the opening row.
    st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    assert_ne!(st.big.focus, Some(opener.id), "the highlight moved inside the list");
    st.big_press(PadButton::B, NOW, &db);
    assert!(!st.modal_open());
    assert_eq!(st.big_focus_target().map(|t| t.id), Some(opener.id), "B put it back on the row");
    // Choosing an entry closes the list too, and again the row has it.
    st.big_press(PadButton::A, NOW, &db);
    assert!(st.modal_open());
    st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
    st.big_press(PadButton::A, NOW, &db);
    assert!(!st.modal_open(), "an entry was chosen");
    assert_eq!(st.big_focus_target().map(|t| t.id), Some(opener.id), "choosing put it back on the row");
}

#[test]
fn back_that_only_closes_a_panel_counts_as_used() {
    // A question over History, a sheet over the library, a chosen-titles bar: Back closes the
    // thing and says so, so the host does not pass the same Back on and go back a page too.
    let cases: Vec<(&str, KeptPage, fn(&mut AppState))> = vec![
        ("history question", KeptPage::History, |st| st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None })),
        ("add-on question", KeptPage::Addons, |st| st.addons.asking_delete = Some(Addon::NvidiaRtx)),
        ("choice list", KeptPage::Settings, |st| st.choice_menu = Some((Choice::LibraryDisplay, Rect::new(40.0, 300.0, 600.0, 60.0)))),
        ("library sheet", KeptPage::History, |st| st.lib_sheet_open = true),
    ];
    for (name, page, open) in cases {
        let (db, mut st) = kept_sample(page, kept_setup(1280.0, 800.0));
        open(&mut st);
        let (screen, depth) = (st.screen.clone(), st.back_stack.len());
        assert!(st.big_back(&db), "{name}: Back closed something but said nothing happened");
        assert_eq!((st.screen.clone(), st.back_stack.len()), (screen, depth), "{name}: Back left the page as well");
    }
}

#[test]
fn back_through_the_press_routing_closes_a_panel_once() {
    // The common routing alone (no kept-page special case) must take the press.
    let (db, mut st) = kept_sample(KeptPage::History, kept_setup(1280.0, 800.0));
    st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
    assert!(st.big_press(PadButton::B, NOW, &db));
    assert!(st.history_dialog.is_none());
}

/// The Extensions page as the walk-through left it: the search bar open with one extension
/// found, the on-screen keyboard shut again.
fn extensions_with_search_open(w: f32, h: f32, query: &str) -> (MangaDb, AppState) {
    let (db, mut st) = extensions_tab_sample(kept_setup(w, h));
    st.big.last_input = BigInput::Pad;
    st.open_inline_search(query.to_string(), "Search extensions...");
    st.ext_query = query.to_string();
    st.fit_frame();
    st.estimate_page_room();
    assert!(st.big.keyboard.is_some(), "the pad opened the on-screen keyboard");
    st.big_press(PadButton::B, NOW, &db);
    assert!(st.big.keyboard.is_none(), "B shut the keyboard");
    st.big.focus = None;
    (db, st)
}

#[test]
fn the_extensions_page_with_its_search_open_reaches_every_control() {
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)] {
        for query in ["", "mangadex"] {
            let label = format!("extensions search {query:?} {w}x{h}");
            let (db, mut st) = extensions_with_search_open(w, h, query);
            assert!(st.search_active, "{label}: the search bar is open");
            let targets = st.big_targets();
            // The paste field, the rows' buttons and the repositories row are all there to be lit.
            if let Some((ry, rh, _)) = st.ext_top_rows().into_iter().find(|r| r.2 == ExtRow::RepoCard) {
                let (px, py) = (st.content_left() + st.width / 2.0, st.header_bottom() - st.scroll_y + ry + rh / 2.0);
                assert!(targets.iter().any(|t| t.rect.contains(px, py)), "{label}: the paste field is not a target");
            }
            assert!(targets.len() >= 4, "{label}: only {} targets", targets.len());
            // Walk with the pad: Down from wherever the highlight starts must get to the last
            // target, and every target must be reachable.
            let mut seen = HashSet::new();
            st.big_focus_target();
            for _ in 0..30 {
                if let Some(f) = st.big.focus {
                    seen.insert(f);
                }
                st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
            }
            let all = st.big_targets();
            let low = all.iter().max_by(|a, b| a.rect.y.total_cmp(&b.rect.y)).unwrap();
            assert_eq!(st.big.focus, Some(low.id), "{label}: Down did not reach the lowest control; targets {:?}", all.iter().map(|t| t.rect).collect::<Vec<_>>());
            walk(&mut st, &db, &label, None);
        }
    }
}

/// Every kept page's controls, as lit by the frame: the frame is drawn inside the control's
/// box, so a box that reaches the window's edge has its frame touching it.
fn kept_states(w: f32, h: f32) -> Vec<(String, MangaDb, AppState)> {
    let mut out = Vec::new();
    for p in KeptPage::ALL {
        let (db, st) = kept_sample(p, kept_setup(w, h));
        out.push((format!("{p:?}"), db, st));
    }
    let (db, st) = extensions_tab_sample(kept_setup(w, h));
    out.push(("Browse extensions".to_string(), db, st));
    for q in ["", "mangadex"] {
        let (db, st) = extensions_with_search_open(w, h, q);
        out.push((format!("Browse extensions, search {q:?}"), db, st));
    }
    out
}

#[test]
fn no_lit_frame_touches_or_crosses_the_window_edge_on_the_kept_pages() {
    let mut bad: Vec<String> = Vec::new();
    for (w, h) in [(1280.0f32, 800.0f32), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)] {
        // The frame's thickness (6 at 800 high): it must clear the edge by at least that.
        let gap = 6.0 * h / 800.0;
        for (name, _db, st) in kept_states(w, h) {
            let ww = st.window_w();
            for t in st.big_targets() {
                let r = t.rect;
                if r.x < gap - 0.5 || r.x + r.w > ww - gap + 0.5 {
                    bad.push(format!("{name} {w}x{h}: frame {r:?} reaches the side edge"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} frames touch the window edge:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_paste_field_asks_for_a_button_press_in_big_mode_and_a_click_otherwise() {
    let (_db, mut st) = extensions_tab_sample(kept_setup(1280.0, 800.0));
    assert_eq!(st.paste_field_words(true), "Press A to type the address of a Mihon or Aniyomi extension list");
    assert_eq!(st.paste_field_words(false), "Press A to type the address of a list");
    st.big.on = false;
    assert_eq!(st.paste_field_words(true), "Click here and paste the address of a Mihon or Aniyomi extension list");
    assert_eq!(st.paste_field_words(false), "Click here and paste the address of a list");
    st.desktop = false;
    assert_eq!(st.paste_field_words(true), "Tap here and paste the address of a Mihon or Aniyomi extension list");
}

/// The five window shapes the walk-through is held at.
const ALL_SIZES: [(f32, f32); 5] = [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0), (3840.0, 2160.0)];
const SETUP_PAGES: [SetupPage; 6] = [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done, SetupPage::Restored];

fn touches(a: Rect, b: Rect) -> bool {
    a.w > 0.0 && a.h > 0.0 && b.w > 0.0 && b.h > 0.0 && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn the_setup_step_line_and_skip_are_always_in_view_and_clear_of_each_other() {
    for (w, h) in ALL_SIZES {
        for p in SETUP_PAGES {
            let label = format!("setup {p:?} {w}x{h}");
            let (_db, st) = kept_sample(KeptPage::Setup(p), kept_setup(w, h));
            let l = st.setup_layout();
            let mut fixed: Vec<(&str, Rect)> = vec![("primary", l.primary)];
            fixed.extend(l.secondary.map(|r| ("secondary", r)));
            fixed.extend(l.tertiary.map(|r| ("tertiary", r)));
            if p.step().is_some() {
                // The step line and the dots are in the band above the page's content, never
                // among the content that scrolls under the buttons.
                for (name, r) in [("counter", l.counter), ("dots", l.dots)] {
                    assert!(r.y >= 0.0 && r.y + r.h <= l.view_top + 0.5, "{label}: the {name} {r:?} is not above the content (view starts {})", l.view_top);
                    for (fname, f) in &fixed {
                        assert!(!touches(r, *f), "{label}: the {name} is under the {fname} button");
                    }
                }
                assert!(!touches(l.counter, l.dots), "{label}: counter and dots overlap");
            }
            if let Some(skip) = l.skip {
                assert!(p.step().is_some(), "{label}: Skip on a page that has no step");
                assert!(!touches(skip, l.counter) && !touches(skip, l.dots), "{label}: Skip overlaps the step line");
                assert!(skip.x >= 0.0 && skip.x + skip.w <= st.window_w() - 0.5 && skip.y >= 0.0 && skip.y + skip.h <= l.view_top + 0.5, "{label}: Skip {skip:?} is not whole in the band");
            }
            // The content shows between the band and the buttons.
            assert!(l.view_bottom <= l.primary.y, "{label}: the content runs under the buttons");
            for r in [l.title, l.body] {
                assert!(r.y >= l.view_top - 0.5, "{label}: words start above the content's top");
            }
        }
    }
}

/// The setup page's content rects, whole (page positions moved by the scroll), for matching a
/// lit control that the page cut to its room.
fn setup_content_rects(st: &AppState) -> Vec<Rect> {
    let l = st.setup_layout();
    let dy = -st.scroll_y;
    let mut all: Vec<Rect> = vec![l.folder_row, l.toggle, l.keep_less, l.keep_more, l.search];
    all.extend(l.looks);
    all.extend(l.chips);
    all.extend(l.fields);
    all.extend(l.lang_rows.iter().copied());
    all.into_iter().filter(|r| r.w > 0.0 && r.h > 0.0).map(|r| Rect::new(r.x, r.y + dy, r.w, r.h)).collect()
}

#[test]
fn on_the_setup_pages_the_lit_control_is_always_whole_and_clear_of_the_buttons() {
    for (w, h) in ALL_SIZES {
        for p in SETUP_PAGES {
            let label = format!("setup {p:?} {w}x{h}");
            let (db, mut st) = kept_sample(KeptPage::Setup(p), kept_setup(w, h));
            st.big_focus_target();
            let mut seen = HashSet::new();
            for step in 0..60 {
                let l = st.setup_layout();
                if let Some(f) = st.big_focus_rect() {
                    // A control of the page's content: the lit box must show whole between the
                    // band and the buttons (not cut by either, not under them).
                    let whole = setup_content_rects(&st).into_iter().find(|r| (r.x - f.x).abs() < 1.0 && (r.w - f.w).abs() < 1.0 && r.y <= f.y + 1.0 && r.y + r.h >= f.y + f.h - 1.0);
                    if let Some(r) = whole {
                        assert!(r.y >= l.view_top - 0.5 && r.y + r.h <= l.view_bottom + 0.5, "{label} step {step}: the lit control {r:?} is cut (content shows {}..{}, scroll {})", l.view_top, l.view_bottom, st.scroll_y);
                    }
                    assert!(f.y >= -0.5 && f.y + f.h <= h + 0.5, "{label}: lit box off the window {f:?}");
                    seen.insert(st.big.focus);
                }
                st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
            }
            assert!(!seen.is_empty(), "{label}: nothing was lit");
        }
    }
}

/// The pages this round touched keep the whole set of highlight rules at every window shape
/// the walk-through is held at (the older walk above keeps to two).
#[test]
fn the_setup_pages_and_the_extensions_pages_keep_the_highlight_rules_at_every_size() {
    for (w, h) in ALL_SIZES {
        for p in SETUP_PAGES {
            let (db, mut st) = kept_sample(KeptPage::Setup(p), kept_setup(w, h));
            walk(&mut st, &db, &format!("setup {p:?} {w}x{h}"), None);
        }
        let (db, mut st) = extensions_tab_sample(kept_setup(w, h));
        walk(&mut st, &db, &format!("extensions {w}x{h}"), None);
        for q in ["", "mangadex"] {
            let (db, mut st) = extensions_with_search_open(w, h, q);
            walk(&mut st, &db, &format!("extensions search {q:?} {w}x{h}"), None);
        }
    }
}

#[test]
fn the_setup_welcome_shows_whole_above_the_buttons_and_the_buttons_share_a_row() {
    for (w, h) in ALL_SIZES {
        for p in SETUP_PAGES {
            let label = format!("setup {p:?} {w}x{h}");
            let (_db, st) = kept_sample(KeptPage::Setup(p), kept_setup(w, h));
            let l = st.setup_layout();
            if p == SetupPage::Welcome {
                // Nothing of Welcome is hidden: the look cards (with their names and ticks) end
                // above the buttons without any scrolling.
                assert!(l.content_bottom <= l.view_bottom + 0.5, "{label}: the content ends at {} under the buttons that start at {}", l.content_bottom, l.view_bottom);
                for c in l.looks {
                    assert!(c.y >= l.view_top && c.y + c.h <= l.view_bottom, "{label}: a look card {c:?} is cut");
                }
            }
            // Two buttons sit side by side, none over another.
            if let Some(sec) = l.secondary {
                assert!((sec.y - l.primary.y).abs() < 0.5 && sec.x + sec.w <= l.primary.x, "{label}: the buttons do not share a row");
            }
            assert!(l.view_bottom <= l.primary.y.min(l.secondary.map_or(f32::MAX, |r| r.y)), "{label}: content under a button");
        }
    }
}

#[test]
fn big_mode_says_press_a_where_the_normal_app_says_tap_or_click() {
    let (db, mut st) = kept_sample(KeptPage::Downloads, kept_setup(1280.0, 800.0));
    let cases = [
        ("Tap to retry", "Press A to retry"),
        ("Tap again", "Press A again"),
        ("Tap Add repo to add one.", "Press A on Add repo to add one."),
        ("Couldn't load more  \u{00B7}  Tap to retry", "Couldn't load more  \u{00B7}  Press A to retry"),
        ("tap WebView to solve Cloudflare", "press A on WebView to solve Cloudflare"),
        ("Tip: right-click a chapter to select several", "Tip: right-click a chapter to select several"),
    ];
    for (from, to) in cases {
        assert_eq!(st.neutral_words(from), to);
    }
    // The questions a second press answers, and the toasts: no tap or click left.
    assert_eq!(st.click_word(), "Press A on");
    st.toast(format!("{} again to remove Site", st.click_word()));
    assert_eq!(st.toast_msg, "Press A again to remove Site");
    st.toast("The pack is ready · tap again to delete it");
    assert_eq!(st.toast_msg, "The pack is ready · press A again to delete it");
    st.toast("Private manga — tap Refresh to fetch chapters");
    assert_eq!(st.toast_msg, "Private manga — press A on Refresh to fetch chapters");
    // Words the pad reaches on the kept pages: History's question, Categories' empty page.
    super::fix_tests::one_history_entry(&db);
    st.clear_history_asked(&db, true);
    let d = st.history_dialog.clone().expect("History's question is the shared alert");
    for w in [d.title.to_lowercase(), d.text.to_lowercase()] {
        assert!(!w.contains("click") && !w.contains("tap "), "{w}");
    }
    st.history_dialog = None;
    assert_eq!(st.categories_empty_words(), format!("Press A on {} above to organize your Library", CATEGORIES_ADD_WORD));
    // With the mode off the words are exactly the normal app's.
    st.big.on = false;
    st.desktop = true;
    assert_eq!(st.neutral_words("Tap to retry"), "Tap to retry");
    assert_eq!(st.click_word(), "Click");
    st.toast("Tap again");
    assert_eq!(st.toast_msg, "Tap again");
    st.desktop = false;
    assert_eq!(st.click_word(), "Tap");
}

#[test]
fn no_kept_page_shows_tap_or_click_words_for_the_pad() {
    // What the pages build themselves (the ones a sample can reach without a network).
    for (w, h) in [(1280.0, 800.0), (3840.0, 2160.0)] {
        let (_db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Translation), kept_setup(w, h));
        for row_text in [st.paste_field_words(true), st.paste_field_words(false)] {
            let t = row_text.to_lowercase();
            assert!(!t.contains("tap ") && !t.contains("click here"), "{row_text}");
        }
        st.setup_lists.push((MediaKind::Manga, "https://x".into(), ListStatus::Loading));
        st.on_setup_repo_loaded("https://x", Some("boom".into()));
        let failed = st.setup_lists.iter().find_map(|(_, _, s)| if let ListStatus::Failed(m) = s { Some(m.clone()) } else { None }).expect("a failed list");
        assert_eq!(failed, "Couldn't load that list (boom)", "an error in a few plain words, with no instruction after it");
    }
}

// ---- What the tracker, extension and site-error work added, with the controller only ----

use super::big_samples::{big_sample, big_setup, BigKind};

fn signed_in(st: &mut AppState) {
    st.tracking.usable = vec![holo_track::trackers::ANILIST, holo_track::trackers::MYANIMELIST];
    st.tracking.accounts = vec![
        TrackerAccount { tracker: holo_track::trackers::ANILIST, name: "Holo Tester".into(), expired: false },
        TrackerAccount { tracker: holo_track::trackers::MYANIMELIST, name: "Holo Tester".into(), expired: true },
    ];
}

#[test]
fn the_tracking_settings_page_is_walkable_signed_out_and_signed_in() {
    for (w, h) in SIZES {
        let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Tracking), kept_setup(w, h));
        assert!(st.kept_spot_targets().len() > 3, "{w}x{h}: the page lists the sites");
        walk(&mut st, &db, &format!("tracking, signed out {w}x{h}"), None);
        let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Tracking), kept_setup(w, h));
        signed_in(&mut st);
        st.fit_frame();
        st.estimate_page_room();
        walk(&mut st, &db, &format!("tracking, signed in {w}x{h}"), None);
    }
}

/// Presses A on the first control below the header of the open page and says what opened.
#[test]
fn a_on_a_tracking_row_opens_the_sign_in_and_b_closes_it() {
    let (db, mut st) = kept_sample(KeptPage::Section(SettingsSection::Tracking), kept_setup(1280.0, 800.0));
    let (top, _) = st.kept_band();
    let ts: Vec<Target> = st.kept_spot_targets().into_iter().filter(|t| t.rect.y >= top - 0.5).collect();
    assert!(!ts.is_empty(), "the page has rows to press");
    // Some row on the page opens a panel; B always closes it again and leaves the page where it was.
    let mut opened = 0;
    for t in ts {
        let (db2, mut s2) = kept_sample(KeptPage::Section(SettingsSection::Tracking), kept_setup(1280.0, 800.0));
        s2.big_focus_target();
        s2.big.focus = Some(t.id);
        s2.big.focus_rect = t.rect;
        let page = s2.screen.clone();
        s2.big_press(PadButton::A, NOW, &db2);
        if s2.modal_shape().is_some() {
            opened += 1;
            assert!(s2.big_press(PadButton::B, NOW, &db2), "B was used");
            assert!(s2.modal_shape().is_none(), "B closed the panel");
            assert_eq!(s2.screen, page, "B did not leave the page");
        }
    }
    assert!(opened >= 1, "a row opened the sign-in");
    let _ = db;
}

#[test]
fn the_tracking_pages_with_things_on_them_keep_the_highlight_rules() {
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        for p in [KeptPage::TrackingLog, KeptPage::TrackingLinkLibrary] {
            let (db, mut st) = kept_sample(p, kept_setup(w, h));
            signed_in(&mut st);
            st.fit_frame();
            st.estimate_page_room();
            walk_with(&mut st, &db, &format!("{p:?} {w}x{h}"), None, true);
        }
    }
}

#[test]
fn the_title_options_list_has_a_tracking_row_that_opens_the_sheet() {
    for kind in [BigKind::Title, BigKind::TitleAnime] {
        let (db, mut st) = big_sample(kind, big_setup(1280.0, 800.0)).unwrap();
        // Signed out: no row, as the normal page has no button.
        st.big_focus_target();
        st.big_press(PadButton::Y, NOW, &db);
        let rows: Vec<String> = st.big.options.as_ref().unwrap().rows.iter().map(|r| r.0.clone()).collect();
        assert!(!rows.iter().any(|r| r.starts_with("Tracking")), "{kind:?}: {rows:?}");
        st.big_press(PadButton::B, NOW, &db);
        assert!(st.big.options.is_none());
        // Signed in: the row is there, A on it opens the sheet over the page.
        signed_in(&mut st);
        st.big_press(PadButton::Y, NOW, &db);
        let rows: Vec<String> = st.big.options.as_ref().unwrap().rows.iter().map(|r| r.0.clone()).collect();
        let at = rows.iter().position(|r| r.starts_with("Tracking")).unwrap_or_else(|| panic!("{kind:?}: no Tracking row in {rows:?}"));
        st.big_focus_target();
        for _ in 0..at {
            st.big_press(PadButton::Pad(Dir::Down), NOW, &db);
        }
        st.big_press(PadButton::A, NOW, &db);
        assert!(st.big.options.is_none(), "the list closed");
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::TrackSheet), "{kind:?}: the sheet opened");
        // The sheet has things to press, every one reachable, and B closes it back to the page.
        let rects: Vec<Rect> = st.big_targets().iter().map(|t| t.rect).collect();
        assert!(!rects.is_empty(), "{kind:?}: a sheet with nothing to press");
        assert!(big_nav::reachable(0, &rects).iter().all(|r| *r), "{kind:?}: a control cannot be reached");
        let screen = st.screen.clone();
        assert!(st.big_press(PadButton::B, NOW, &db));
        assert!(st.modal_shape().is_none(), "{kind:?}: B closed the sheet");
        assert_eq!(st.screen, screen, "{kind:?}: B stayed on the title page");
    }
}

#[test]
fn the_tracking_sheet_leads_to_its_search_and_back_by_buttons_alone() {
    let (db, mut st) = open_sample_modal(ModalKind::TrackSheet, 1280.0, 800.0);
    // Press A on each control of the sheet in turn; whatever opens (a list, the search, a
    // question) can be walked and B comes back to the sheet or the page, never to nothing.
    let n = st.big_targets().len();
    assert!(n >= 3, "the sheet has controls");
    let mut opened = 0;
    for i in 0..n {
        let (db2, mut s2) = open_sample_modal(ModalKind::TrackSheet, 1280.0, 800.0);
        let t = s2.big_targets()[i].clone();
        s2.big_focus_target();
        s2.big.focus = Some(t.id);
        s2.big.focus_rect = t.rect;
        let before = s2.modal_shape().map(|m| m.0);
        s2.big_press(PadButton::A, NOW, &db2);
        if s2.modal_shape().map(|m| m.0) != before || s2.choice_menu.is_some() {
            opened += 1;
            let rects: Vec<Rect> = s2.big_targets().iter().map(|t| t.rect).collect();
            assert!(!rects.is_empty(), "control {i}: what opened has nothing to press");
            assert!(big_nav::reachable(0, &rects).iter().all(|r| *r), "control {i}: not every control of what opened is reachable");
            for _ in 0..3 {
                s2.big_press(PadButton::B, NOW, &db2);
            }
        }
    }
    assert!(opened >= 1, "a control of the sheet opens something");
    let _ = db;
}

#[test]
fn the_questions_and_the_sign_in_close_with_b_and_hold_the_highlight() {
    for kind in [ModalKind::TrackQuestion, ModalKind::TrackSignIn, ModalKind::ExtRemove, ModalKind::AddonSource] {
        for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
            let (db, mut st) = open_sample_modal(kind, w, h);
            let (_, shape) = st.modal_shape().unwrap();
            let shape = Rect::new(shape.x + st.frame_shift(), shape.y, shape.w, shape.h);
            let targets = st.big_targets();
            assert!(!targets.is_empty(), "{kind:?}: nothing to press");
            // Every direction from every control lands on a control inside the box.
            for t in &targets {
                for d in DIRS {
                    st.big.focus = Some(t.id);
                    st.big.focus_rect = t.rect;
                    st.big_press(PadButton::Pad(d), NOW, &db);
                    let f = st.big_targets().into_iter().find(|x| Some(x.id) == st.big.focus).unwrap_or_else(|| panic!("{kind:?}: {d:?} left the controls"));
                    let (cx, cy) = centre(f.rect);
                    assert!(shape.contains(cx, cy), "{kind:?}: {d:?} left the box");
                }
            }
            let before = st.modal_shape().map(|m| m.0);
            assert!(st.big_press(PadButton::B, NOW, &db), "{kind:?}: B unused");
            assert!(st.modal_shape().map(|m| m.0) != before || st.modal_shape().is_none(), "{kind:?}: B led nowhere");
        }
    }
}

#[test]
fn an_installed_extension_rows_three_dots_can_be_lit_and_opened() {
    for (w, h) in SIZES {
        let (db, mut st) = extensions_tab_sample(kept_setup(w, h));
        st.ext_lang_filter = "ALL".into();
        st.repo_extensions = super::modal_samples::sample_extensions();
        st.scroll_y = 0.0;
        st.fit_frame();
        st.estimate_page_room();
        let label = format!("extension rows {w}x{h}");
        let list = st.filtered_repo_extensions();
        let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
        let (i, ext) = list.iter().enumerate().find(|(_, e)| e.installed_code > 0).map(|(i, e)| (i, e.clone())).expect("an installed row");
        let (fx, fw) = st.ext_item_frame(i, counts);
        let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
        let (_, more) = st.ext_row_buttons(fx, fw, row_top, true);
        let m = more.unwrap();
        // Bring the row on screen, then the dots must be inside a lit target.
        let (top, bottom) = st.kept_band();
        let dots_y = m.y + st.ext_body_top() - st.scroll_y;
        if dots_y + m.h > bottom {
            st.scroll_y = (dots_y + m.h - bottom + 20.0).min(st.max_scroll.max(0.0));
        }
        let dots = Rect::new(m.x, m.y + st.ext_body_top() - st.scroll_y, m.w, m.h);
        assert!(dots.y > top && dots.y + dots.h < bottom, "{label}: dots {dots:?} not in the band");
        let at = st.big_targets().into_iter().filter(|t| t.rect.contains(dots.x + dots.w / 2.0, dots.y + dots.h / 2.0)).min_by(|a, b| (a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h)));
        let at = at.unwrap_or_else(|| panic!("{label}: the three dots of {} are not a target", ext.name));
        st.big_focus_target();
        st.big.focus = Some(at.id);
        st.big.focus_rect = at.rect;
        st.big_press(PadButton::A, NOW, &db);
        assert_eq!(st.modal_shape().map(|m| m.0), Some(ModalKind::ExtMenu), "{label}: A on the dots opened the menu");
        let (_, shape) = st.modal_shape().unwrap();
        let rects: Vec<Rect> = st.big_targets().iter().map(|t| t.rect).collect();
        assert!(rects.len() >= 2, "{label}: the menu's lines are targets");
        assert!(big_nav::reachable(0, &rects).iter().all(|r| *r), "{label}");
        for r in &rects {
            let (cx, cy) = centre(*r);
            assert!(shape.contains(cx - st.frame_shift(), cy), "{label}: a line outside the menu");
        }
        // The last line asks before removing; B on the question leaves it; B on the menu closes it.
        st.big.focus = Some(st.big_targets().last().unwrap().id);
        st.big.focus_rect = st.big_targets().last().unwrap().rect;
        st.big_press(PadButton::A, NOW, &db);
        if st.modal_shape().map(|m| m.0) == Some(ModalKind::ExtRemove) {
            assert!(!st.big_targets().is_empty());
            st.big_press(PadButton::B, NOW, &db);
        }
        for _ in 0..2 {
            st.big_press(PadButton::B, NOW, &db);
        }
        assert!(st.modal_shape().is_none(), "{label}: B closed what the dots opened");
    }
}

#[test]
fn the_failed_site_page_can_be_left_retried_and_its_list_opened_without_getting_stuck() {
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        let (db, mut st) = big_sample(BigKind::SiteFailed, big_setup(w, h)).unwrap();
        let ts = st.big_targets();
        assert_eq!(ts.len(), 1, "the failed page has its one button");
        st.big_focus_target();
        // Every direction stays on it; Y opens the site's list and B shuts it; B leaves the page.
        for d in DIRS {
            st.big_press(PadButton::Pad(d), NOW, &db);
            assert_eq!(st.big.focus, Some(ts[0].id));
        }
        st.big_press(PadButton::Y, NOW, &db);
        assert!(st.big.options.is_some(), "Y opened the failed page's list (Technical details; Open in browser too when the site has an address)");
        let n = st.big_targets().len();
        assert!(n >= 1);
        st.big_press(PadButton::B, NOW, &db);
        assert!(st.big.options.is_none());
        assert!(st.big_press(PadButton::A, NOW, &db), "A on Try again is used");
        let screen = st.screen.clone();
        assert!(st.big_press(PadButton::B, NOW, &db));
        assert_ne!(st.screen, screen, "B left the failed page");
    }
}

#[test]
fn big_mode_answers_a_wipe_question_with_the_pad() {
    // The wipes used to be a toast and a second press; they are the shared alert now, so the
    // pad answers them as it answers every other alert: B cancels, A on the red button goes on.
    let (db, mut st) = kept_sample(KeptPage::History, kept_setup(1280.0, 800.0));
    super::fix_tests::one_history_entry(&db);
    assert!(db.count_history(Some(st.kind())).unwrap_or(0) > 0, "there is a history to clear");
    st.clear_history_asked(&db, false);
    assert!(st.history_dialog.is_some() && st.modal_open(), "asks in the shared alert");
    assert!(st.big_press(PadButton::B, NOW, &db));
    assert!(st.history_dialog.is_none());
    assert!(db.count_history(Some(st.kind())).unwrap_or(0) > 0, "B cancels");
    st.clear_history_asked(&db, false);
    let (_, [_cancel, go]) = st.history_dialog_rects().expect("the alert is up");
    let first = st.big_focus_target().expect("the highlight is inside the alert").id;
    assert_eq!(st.big_targets().iter().position(|t| t.id == first), Some(0));
    let t = st.big_targets().into_iter().find(|t| t.rect.x == go.x && t.rect.y == go.y).expect("the red button is a stop");
    st.big.focus = Some(t.id);
    st.big.focus_rect = t.rect;
    st.big_press(PadButton::A, NOW, &db);
    assert!(st.history_dialog.is_none());
    assert_eq!(db.count_history(Some(st.kind())).unwrap_or(1), 0, "A on the red button clears");
}
