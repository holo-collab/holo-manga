//! Big-screen search and the on-screen keyboard: what opens, what each key sends to the text
//! field, how the highlight stays on the keyboard, and how the results show.

use super::big_samples::{big_sample, big_setup, BigKind};
use super::big_keyboard::KeyCap;
use super::big_search::SearchView;
use super::*;

const NOW: u64 = 5_000;

fn sample(kind: BigKind) -> (MangaDb, AppState) {
    big_sample(kind, big_setup(1280.0, 800.0)).unwrap_or_else(|| panic!("{kind:?} has no sample"))
}

/// A big-screen home with nothing else open.
fn home() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.65);
    st.desktop = true;
    st.width = 1280.0;
    st.height = 800.0;
    st.settings.setup_done = true;
    st.set_big_screen(true, true, &db);
    st.take_cmds();
    (db, st)
}

/// Search opened the way the side menu opens it.
fn opened() -> (MangaDb, AppState) {
    let (db, mut st) = home();
    st.big_open_search(None, &db);
    (db, st)
}

fn press(st: &mut AppState, db: &MangaDb, b: PadButton) {
    st.big_press(b, NOW, db);
}

fn edits(st: &mut AppState) -> Vec<KeyboardEdit> {
    st.take_cmds().into_iter().filter_map(|c| if let AppCmd::KeyboardEdit(e) = c { Some(e) } else { None }).collect()
}

fn key_id(st: &AppState, label: &str) -> u64 {
    st.big_keyboard_keys().iter().find(|k| k.label == label).unwrap_or_else(|| panic!("no key {label}")).id
}

/// Puts the highlight on the key with this label.
fn go_to(st: &mut AppState, label: &str) {
    let _ = st.big_focus_target();
    let k = st.big_keyboard_keys().into_iter().find(|k| k.label == label).unwrap_or_else(|| panic!("no key {label}"));
    st.big.focus = Some(k.id);
    st.big.focus_rect = k.rect;
}

fn on_key(st: &mut AppState) -> String {
    let id = st.big_focus_target().map(|t| t.id);
    st.big_keyboard_keys().into_iter().find(|k| Some(k.id) == id).map(|k| k.label).unwrap_or_default()
}

fn shown_field(cmds: &[AppCmd]) -> Option<(bool, bool, i32, i32, i32, i32)> {
    cmds.iter().rev().find_map(|c| match c {
        AppCmd::ShowInlineSearch { show, focus, top_px, height_px, left_px, right_px, .. } => Some((*show, *focus, *top_px, *height_px, *left_px, *right_px)),
        _ => None,
    })
}

#[test]
fn search_opens_with_the_keyboard_on_q() {
    let (_db, mut st) = opened();
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
    assert_eq!(on_key(&mut st), "q", "the highlight starts on q");
    // The text box is the ordinary one, laid over the page's field, with the keyboard typing.
    let g = big_parts::keyboard_geom(1280.0, 800.0);
    let cmds = st.take_cmds();
    let (show, focus, top, height, left, right) = shown_field(&cmds).expect("the text box was opened");
    assert!(show && focus);
    assert_eq!((top as f32, height as f32), (g.field.y, g.field.h));
    assert!(left as f32 >= g.field.x && left as f32 <= g.field.x + g.field.h, "the text starts inside the box");
    assert!((1280.0 - right as f32) <= g.field.x + g.field.w && (1280.0 - right as f32) >= g.field.x + g.field.w - g.field.h, "and ends inside it");
    // While it is open the page makes room for it: the keyboard and the hints strip.
    let hs = big_parts::hints_geom(1280.0, 800.0);
    assert_eq!(st.keyboard_h, g.panel.h + hs.strip.h);
}

#[test]
fn the_keyboard_has_five_rows_of_square_keys_the_same_size() {
    let (_db, st) = opened();
    let g = big_parts::keyboard_geom(1280.0, 800.0);
    let keys = st.big_keyboard_keys();
    assert_eq!(keys.len(), 10 * 4 + 7);
    let ys: std::collections::BTreeSet<i32> = keys.iter().map(|k| (k.rect.y * 10.0) as i32).collect();
    assert_eq!(ys.len(), g.rows);
    for row in [1, 2, 3] {
        let line: Vec<&KeyCap> = keys.iter().filter(|k| (k.rect.y * 10.0) as i32 == *ys.iter().nth(row).unwrap()).collect();
        assert_eq!(line.len(), 10);
        for k in &line {
            assert_eq!((k.rect.w, k.rect.h), (g.key_w, g.key_h));
        }
        for p in line.windows(2) {
            assert!((p[1].rect.x - (p[0].rect.x + p[0].rect.w) - g.gap).abs() < 0.01, "keys are a gap apart");
        }
    }
    // Every key sits inside the panel, which sits clear of the hints strip and in the middle.
    for k in &keys {
        assert!(k.rect.x >= g.panel.x && k.rect.x + k.rect.w <= g.panel.x + g.panel.w && k.rect.y >= g.panel.y && k.rect.y + k.rect.h <= g.panel.y + g.panel.h, "{k:?}");
    }
    assert!(g.panel.y + g.panel.h <= big_parts::hints_geom(1280.0, 800.0).strip.y);
    assert!(((g.panel.x + g.panel.w / 2.0) - 640.0).abs() < 0.01);
}

#[test]
fn keys_send_edits_to_the_text_field() {
    let (db, mut st) = opened();
    st.take_cmds();
    press(&mut st, &db, PadButton::A);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Insert("q".into())]);
    // Shift makes the next letter a capital and then lets go.
    go_to(&mut st, "Shift");
    press(&mut st, &db, PadButton::A);
    assert!(st.big.keyboard.as_ref().unwrap().shift);
    assert!(edits(&mut st).is_empty(), "Shift types nothing");
    go_to(&mut st, "A");
    press(&mut st, &db, PadButton::A);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Insert("A".into())]);
    assert!(!st.big.keyboard.as_ref().unwrap().shift);
    go_to(&mut st, "b");
    press(&mut st, &db, PadButton::A);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Insert("b".into())]);
    // The other buttons.
    press(&mut st, &db, PadButton::X);
    press(&mut st, &db, PadButton::Y);
    press(&mut st, &db, PadButton::LB);
    press(&mut st, &db, PadButton::RB);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Backspace, KeyboardEdit::Insert(" ".into()), KeyboardEdit::Left, KeyboardEdit::Right]);
    // The keys with names.
    for (label, want) in [("Space", KeyboardEdit::Insert(" ".into())), ("Del", KeyboardEdit::Backspace), ("Left", KeyboardEdit::Left), ("Right", KeyboardEdit::Right)] {
        go_to(&mut st, label);
        press(&mut st, &db, PadButton::A);
        assert_eq!(edits(&mut st), vec![want], "{label}");
    }
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard), "typing keeps the keyboard open");
}

#[test]
fn symbols_swap_the_letters_and_back() {
    let (db, mut st) = opened();
    let before: Vec<(u64, Rect)> = st.big_keyboard_keys().iter().map(|k| (k.id, k.rect)).collect();
    go_to(&mut st, "?123");
    press(&mut st, &db, PadButton::A);
    assert!(st.big.keyboard.as_ref().unwrap().symbols);
    let keys = st.big_keyboard_keys();
    assert_eq!(before, keys.iter().map(|k| (k.id, k.rect)).collect::<Vec<_>>(), "the same keys in the same places");
    for l in ["@", "#", "-", ":", "abc"] {
        assert!(keys.iter().any(|k| k.label == l), "symbols have {l}");
    }
    assert!(!keys.iter().any(|k| k.label == "q"));
    go_to(&mut st, "@");
    st.take_cmds();
    press(&mut st, &db, PadButton::A);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Insert("@".into())]);
    go_to(&mut st, "abc");
    press(&mut st, &db, PadButton::A);
    assert!(!st.big.keyboard.as_ref().unwrap().symbols);
    assert!(st.big_keyboard_keys().iter().any(|k| k.label == "q"));
}

#[test]
fn done_and_the_menu_button_submit_and_b_closes_without_submitting() {
    for how in 0..2 {
        let (db, mut st) = opened();
        st.take_cmds();
        if how == 0 {
            go_to(&mut st, "Done");
            press(&mut st, &db, PadButton::A);
        } else {
            press(&mut st, &db, PadButton::Menu);
        }
        assert_eq!(edits(&mut st), vec![KeyboardEdit::Submit], "how {how}");
        assert_eq!(st.big_layer(), None, "the keyboard goes when it submits");
        assert_eq!(st.keyboard_h, 0.0);
    }
    let (db, mut st) = opened();
    st.take_cmds();
    press(&mut st, &db, PadButton::B);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Close], "B only closes");
    assert_eq!(st.big_layer(), None);
    assert_eq!(st.screen, Screen::GlobalSearch, "B closed the keyboard, not the page");
    assert_eq!(st.keyboard_h, 0.0);
}

#[test]
fn the_highlight_stays_on_the_keyboard_until_it_closes() {
    let (db, mut st) = opened();
    let ids: std::collections::HashSet<u64> = st.big_keyboard_keys().iter().map(|k| k.id).collect();
    assert_eq!(ids.len(), 47);
    for start in st.big_keyboard_keys() {
        for b in [PadButton::Pad(Dir::Up), PadButton::Pad(Dir::Down), PadButton::Pad(Dir::Left), PadButton::Pad(Dir::Right), PadButton::LT, PadButton::RT, PadButton::View] {
            go_to(&mut st, &start.label);
            press(&mut st, &db, b);
            let t = st.big_focus_target().expect("a key is highlighted");
            assert!(ids.contains(&t.id), "{b:?} from {} left the keyboard", start.label);
            assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
        }
    }
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    let t = st.big_focus_target().unwrap();
    assert!(!ids.contains(&t.id), "afterwards the highlight is on the page");
}

#[test]
fn moving_off_a_side_wraps_in_the_same_row_and_the_ends_up_and_down_are_edges() {
    let (db, mut st) = opened();
    for (row, first, last) in [("1", "1", "0"), ("q", "q", "p"), ("a", "a", "'"), ("z", "z", "-"), ("Shift", "Shift", "Done")] {
        go_to(&mut st, row);
        let y = st.big_focus_target().unwrap().rect.y;
        go_to(&mut st, first);
        press(&mut st, &db, PadButton::Pad(Dir::Left));
        assert_eq!(on_key(&mut st), last, "left from {first}");
        assert_eq!(st.big_focus_target().unwrap().rect.y, y, "the same row");
        press(&mut st, &db, PadButton::Pad(Dir::Right));
        assert_eq!(on_key(&mut st), first, "right from {last}");
    }
    go_to(&mut st, "Space");
    let at = st.big_focus_rect();
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    assert_eq!(st.big_focus_rect(), at, "down from the last row goes nowhere");
    go_to(&mut st, "5");
    let at = st.big_focus_rect();
    press(&mut st, &db, PadButton::Pad(Dir::Up));
    assert_eq!(st.big_focus_rect(), at, "up from the top row goes nowhere");
}

#[test]
fn any_letter_is_a_few_moves_from_q() {
    // From q, every key is reachable and none needs more than 12 moves.
    let (db, mut st) = opened();
    let all = st.big_keyboard_keys();
    assert_eq!(all.len(), 47, "the keyboard has its keys");
    let mut worst = 0;
    for k in &all {
        // Breadth-first by pressing: count moves from q to k.
        let mut seen = std::collections::HashSet::new();
        let mut frontier = vec![key_id(&st, "q")];
        let mut moves = 0;
        let mut found = false;
        while !frontier.is_empty() && !found {
            let mut next = Vec::new();
            for id in frontier {
                if id == k.id {
                    found = true;
                    break;
                }
                if !seen.insert(id) {
                    continue;
                }
                let at = st.big_keyboard_keys().into_iter().find(|x| x.id == id).unwrap();
                for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                    let _ = st.big_focus_target();
                    st.big.focus = Some(at.id);
                    st.big.focus_rect = at.rect;
                    press(&mut st, &db, PadButton::Pad(d));
                    if let Some(t) = st.big.focus {
                        next.push(t);
                    }
                }
            }
            if !found {
                moves += 1;
            }
            frontier = next;
        }
        assert!(found, "key {} cannot be reached", k.label);
        worst = worst.max(moves);
    }
    assert!(worst <= 12, "the farthest key is {worst} moves away");
}

#[test]
fn a_held_direction_keeps_moving_over_the_keys() {
    let (db, mut st) = opened();
    st.big_input(PadEvent::Down(PadButton::Pad(Dir::Right)), 1000, &db);
    assert_eq!(on_key(&mut st), "w");
    st.big_input_tick(1000 + 330, &db);
    assert_eq!(on_key(&mut st), "e", "after the first wait it repeats");
    st.big_input_tick(1000 + 330 + 100, &db);
    assert_eq!(on_key(&mut st), "r");
    st.big_input(PadEvent::ReleaseAll, 2000, &db);
}

#[test]
fn typed_words_never_show_in_a_debug_line() {
    let e = KeyboardEdit::Insert("hunter2".into());
    assert!(!format!("{e:?}").contains("hunter2"), "{e:?}");
    let c = AppCmd::KeyboardEdit(KeyboardEdit::Insert("hunter2".into()));
    assert!(!format!("{c:?}").contains("hunter2"));
    let (_db, st) = sample(BigKind::SearchPassword);
    assert!(!format!("{:?}", st.big.keyboard).contains("hunter2"));
    // Closing and submitting carry no words at all.
    assert_eq!(format!("{:?}", KeyboardEdit::Submit), "Submit");
}

#[test]
fn a_password_keyboard_opens_for_a_dialog_without_a_search_box() {
    let (db, mut st) = home();
    st.big_open_keyboard(KeyboardFor::Dialog);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "no page changed");
    assert!(shown_field(&st.take_cmds()).is_none(), "the host's own dialog is the field");
    press(&mut st, &db, PadButton::A);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Insert("q".into())]);
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Submit]);
    assert_eq!(st.big_layer(), None);
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "a dialog's keyboard leaves the page alone");
}

#[test]
fn with_the_mode_off_none_of_it_runs() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.settings.setup_done = true;
    st.big_open_keyboard(KeyboardFor::Search);
    assert!(st.big.keyboard.is_none());
    assert_eq!(st.keyboard_h, 0.0);
    // The normal search page keeps its own box and its own searching.
    st.push_screen(Screen::GlobalSearch);
    st.take_cmds();
    st.sync_inline_search();
    assert!(st.search_active, "the normal Search page keeps its box");
    st.on_inline_search_submit("moon".into());
    assert_eq!(st.global_query, "moon");
    assert!(st.big.search.asked.is_none(), "nothing of big-screen search ran");
    assert!(st.big_keyboard_keys().is_empty() || st.big.keyboard.is_none());
    let _ = db;
}

#[test]
fn submitting_runs_the_global_search_and_keeps_the_box() {
    let (db, mut st) = opened();
    st.sources = vec![SourceInfo { id: 5, name: "Sample manga".into(), lang: "en".into(), ..Default::default() }];
    st.take_cmds();
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(edits(&mut st), vec![KeyboardEdit::Submit]);
    // The host applies Submit to its text box, which answers the page with the typed words.
    st.on_inline_search_submit("moon".into());
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchGlobalSearch { source_id: 5, query } if query == "moon")));
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.big.search.asked.as_deref(), Some("moon"));
    assert_eq!(st.global_results.len(), 1);
    assert_eq!(st.big_search_view(), SearchView::Searching(1));
    let (show, focus, ..) = shown_field(&cmds).expect("the box is shown again");
    assert!(show && !focus, "the box stays, the keyboard is down");
    assert_eq!(st.big_layer(), None);
}

#[test]
fn a_site_search_lands_on_that_sites_grid() {
    let (db, mut st) = home();
    let site = SourceInfo { id: 9, name: "Sample site".into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![site.clone()];
    st.big_open_search(Some(site), &db);
    assert_eq!(st.screen, Screen::GlobalSearch);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
    st.take_cmds();
    press(&mut st, &db, PadButton::Menu);
    st.on_inline_search_submit("lantern".into());
    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.big_page(), Some(BigPage::Site));
    assert_eq!(st.browse_feed, BrowseFeed::Search);
    assert_eq!(st.browse_query, "lantern");
    assert_eq!(st.active_source.as_ref().map(|s| s.id), Some(9));
    assert!(st.global_results.is_empty(), "no search of every site was started");
    assert_eq!(st.big_layer(), None);
}

#[test]
fn results_show_as_one_grid_and_a_opens_a_title() {
    let (db, mut st) = sample(BigKind::SearchResults);
    assert_eq!(st.big_search_view(), SearchView::Results);
    let lay = st.big_search_layout(0.0);
    assert!(lay.items.len() >= 12, "library hits and every site's covers: {}", lay.items.len());
    let names: Vec<&str> = lay.labels.iter().map(|l| l.1.as_str()).collect();
    assert_eq!(names[0], "In your library", "the library comes first, then the sites in the order the search page gives");
    assert!(names.len() >= 3);
    // The covers use the home's tile and the home's columns.
    let g = big_parts::grid_geom(1280.0, 800.0);
    for (r, _) in &lay.tiles {
        assert_eq!((r.w, r.h), (g.tile_w, g.tile_h));
        let col = ((r.x - g.left) / (g.tile_w + g.gap_x)).round();
        assert!((r.x - (g.left + col * (g.tile_w + g.gap_x))).abs() < 0.01, "a column of the home grid");
    }
    // The highlight starts on the box; down goes to the first cover; A opens its title.
    let field = st.big_focus_target().unwrap();
    assert_eq!(field.rect, big_parts::keyboard_geom(1280.0, 800.0).field);
    let ts = st.big_targets();
    assert_eq!(ts.len(), 1 + lay.tiles.len());
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    let first = st.big_focus_target().unwrap();
    assert_eq!(first.rect.y, lay.tiles[0].0.y, "down from the box lands on a cover of the first row");
    assert!(first.id >= 1000);
    // Go to the first cover itself, then open it.
    while st.big_focus_target().unwrap().rect.x > lay.tiles[0].0.x + 1.0 {
        press(&mut st, &db, PadButton::Pad(Dir::Left));
    }
    assert_eq!(st.big_focus_target().unwrap().rect, lay.tiles[0].0);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.clone()), Some(lay.items[lay.tiles[0].1].title.clone()));
}

#[test]
fn a_on_the_box_opens_the_keyboard_again_and_the_text_stays() {
    let (db, mut st) = sample(BigKind::SearchResults);
    assert_eq!(st.big_layer(), None);
    let q = st.global_query.clone();
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
    assert_eq!(st.global_query, q);
    let (show, focus, ..) = shown_field(&st.take_cmds()).expect("the box takes the keyboard");
    assert!(show && focus);
}

#[test]
fn searching_shows_a_line_and_no_covers() {
    let (db, mut st) = sample(BigKind::SearchLoading);
    assert!(matches!(st.big_search_view(), SearchView::Searching(n) if n >= 2));
    assert_eq!(st.big_targets().len(), 1, "only the box can be highlighted");
    assert!(st.big_search_layout(0.0).tiles.is_empty());
    press(&mut st, &db, PadButton::B);
    assert_ne!(st.screen, Screen::GlobalSearch, "B leaves");
}

#[test]
fn nothing_found_offers_to_edit_the_search() {
    let (db, mut st) = sample(BigKind::SearchEmpty);
    assert!(matches!(st.big_search_view(), SearchView::Nothing(ref q) if !q.is_empty()));
    let ts = st.big_targets();
    assert_eq!(ts.len(), 2, "the box and the Edit search button");
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    let t = st.big_focus_target().unwrap();
    assert_eq!(t.rect, big_parts::state_geom(st.big_search_state_area(), 800.0, true).button);
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big_layer(), Some(BigLayer::Keyboard));
}

#[test]
fn the_library_answers_first_and_hides_the_add_on_titles_without_the_add_on() {
    let (_db, mut st) = sample(BigKind::SearchResults);
    let hit = |url: &str, source_id: i64| MangaItem { id: 900, source_id, url: url.into(), title: "Moon Torrent".into(), in_library: true, ..Default::default() };
    st.library.push(hit("/t", 7_340_000_001));
    let titles = |st: &AppState| st.big_search_layout(0.0).items.iter().map(|m| m.title.clone()).collect::<Vec<_>>();
    assert!(!titles(&st).contains(&"Moon Torrent".to_string()), "without the add-on nothing of it shows");
    st.torrentio_ready = true;
    assert!(titles(&st).contains(&"Moon Torrent".to_string()), "with the add-on it does");
    let lay = st.big_search_layout(0.0);
    assert_eq!(lay.labels[0].1, "In your library");
    let first_site = lay.items.iter().position(|m| !m.in_library).unwrap();
    let last_lib = lay.items.iter().rposition(|m| m.in_library).unwrap();
    assert!(last_lib < first_site, "library covers come before the sites'");
}

#[test]
fn the_menu_over_the_results_takes_the_text_away_and_gives_it_back() {
    let (db, mut st) = sample(BigKind::SearchResults);
    st.take_cmds();
    press(&mut st, &db, PadButton::Menu);
    assert_eq!(st.big_layer(), Some(BigLayer::Menu));
    let cmds = st.take_cmds();
    assert_eq!(shown_field(&cmds).map(|f| f.0), Some(false), "the text box goes while the menu is over it");
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big_layer(), None);
    st.big_search_field_sync();
    assert_eq!(shown_field(&st.take_cmds()).map(|f| f.0), Some(true), "and comes back when it closes");
}

#[test]
fn every_search_sample_has_the_layer_it_says() {
    for (kind, layer) in [
        (BigKind::Search, Some(BigLayer::Keyboard)),
        (BigKind::SearchTyped, Some(BigLayer::Keyboard)),
        (BigKind::SearchSymbols, Some(BigLayer::Keyboard)),
        (BigKind::SearchPassword, Some(BigLayer::Keyboard)),
        (BigKind::SearchResults, None),
        (BigKind::SearchLoading, None),
        (BigKind::SearchEmpty, None),
    ] {
        let (_db, st) = sample(kind);
        assert_eq!(st.big_layer(), layer, "{kind:?}");
    }
    let (_db, st) = sample(BigKind::SearchSymbols);
    assert!(st.big.keyboard.as_ref().unwrap().symbols);
    let (_db, st) = sample(BigKind::SearchTyped);
    assert!(st.big.keyboard.as_ref().unwrap().shift && !st.global_query.is_empty());
    let (_db, st) = sample(BigKind::SearchPassword);
    assert!(st.big.keyboard.as_ref().unwrap().secret && st.big.keyboard.as_ref().unwrap().for_ == KeyboardFor::Dialog);
}

#[test]
fn site_counts_read_as_words() {
    use super::big_search::site_count_words;
    assert_eq!(site_count_words(0), "0 sites");
    assert_eq!(site_count_words(1), "1 site");
    assert_eq!(site_count_words(5), "5 sites");
}

#[test]
fn the_header_and_the_body_count_the_same_sites() {
    let (_db, st) = sample(BigKind::SearchLoading);
    let n = match st.big_search_view() {
        SearchView::Searching(n) => n,
        v => panic!("{v:?}"),
    };
    assert_eq!(st.big_search_site_count(), n);
    // Before anything is asked the header counts the sites that would be asked.
    let (_db, st) = sample(BigKind::Search);
    assert_eq!(st.big_search_site_count(), st.global_search_sources().len());
}

#[test]
fn results_start_at_the_text_boxs_left_edge_and_stay_inside_its_right() {
    for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (1920.0, 1200.0), (2560.0, 1080.0)] {
        let (_db, st) = big_sample(BigKind::SearchResults, big_setup(w, h)).unwrap();
        let f = big_parts::keyboard_geom(w, h).field;
        let lay = st.big_search_layout(0.0);
        let min = lay.labels.iter().map(|l| l.0.x).chain(lay.tiles.iter().map(|t| t.0.x)).fold(f32::MAX, f32::min);
        assert!((min - f.x).abs() <= 1.0, "{w}x{h}: results start at {min}, the box at {}", f.x);
        for (r, _) in &lay.tiles {
            assert!(r.x + r.w <= f.x + f.w + 0.5, "{w}x{h}: a cover runs past the box");
        }
    }
}

#[test]
fn search_from_the_side_menu_goes_back_to_the_menu() {
    let (db, mut st) = sample(BigKind::Menu);
    st.big_focus_target();
    press(&mut st, &db, PadButton::A); // Search is the first entry
    assert_eq!(st.screen, Screen::GlobalSearch);
    press(&mut st, &db, PadButton::B); // closes the keyboard
    assert_eq!(st.big_layer(), None);
    press(&mut st, &db, PadButton::B); // leaves the page
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert_eq!(st.big.menu, Some(MenuEntry::Search), "the menu is open on Search again");
    // From the home grid's own Search (X) there is no menu to return to.
    let (db, mut st) = sample(BigKind::GridManga);
    press(&mut st, &db, PadButton::X);
    press(&mut st, &db, PadButton::B);
    press(&mut st, &db, PadButton::B);
    assert_eq!(st.big.menu, None);
}

#[test]
fn search_from_browse_allows_filtering_by_manga_anime_and_pinned_sources() {
    use super::big_search::BigSearchKind;
    let (db, mut st) = sample(BigKind::Browse);
    st.sources = vec![
        SourceInfo { id: 11, name: "MangaPinned".into(), lang: "en".into(), kind: 0, ..Default::default() },
        SourceInfo { id: 12, name: "MangaOther".into(), lang: "en".into(), kind: 0, ..Default::default() },
        SourceInfo { id: 21, name: "AnimePinned".into(), lang: "en".into(), kind: 1, ..Default::default() },
    ];
    db.upsert_manga(&MangaItem { source_id: 11, url: "/m1".into(), title: "Star Manga".into(), in_library: true, kind: 0, ..Default::default() }).unwrap();
    db.upsert_manga(&MangaItem { source_id: 21, url: "/a1".into(), title: "Star Anime".into(), in_library: true, kind: 1, ..Default::default() }).unwrap();
    st.load_from_db(&db);
    st.settings.pinned_sources = vec![11, 21];
    st.settings.big_screen = true;
    st.big.on = true;
    st.screen = Screen::Main(MainTab::Browse);

    // Search opened from Browse defaults to All (both manga & anime sources and library titles).
    press(&mut st, &db, PadButton::X);
    assert_eq!(st.big.search.kind, BigSearchKind::All);
    assert!(st.big_search_scope_label().starts_with("All"));
    press(&mut st, &db, PadButton::Menu);
    st.on_inline_search_submit("star".into());
    let asked: Vec<i64> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id, .. } => Some(source_id),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 3, "all three manga+anime sources queried: {asked:?}");
    let lib_titles: Vec<String> = st.big_search_layout(0.0).items.into_iter().map(|m| m.title).collect();
    assert!(lib_titles.contains(&"Star Manga".into()) && lib_titles.contains(&"Star Anime".into()));

    // Pressing Y opens the search filter panel (Filter hint shown).
    assert!(st.big_hints().iter().any(|h| h.0 == PadButton::Y && h.1 == "Filter"));
    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.big_layer(), Some(BigLayer::Options));
    // Row 0 = All · active, Row 1 = Manga only. Select Row 1.
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big.search.kind, BigSearchKind::Manga);
    let asked: Vec<i64> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id, .. } => Some(source_id),
            _ => None,
        })
        .collect();
    assert!(asked.contains(&11) && asked.contains(&12) && !asked.contains(&21), "only manga sources queried: {asked:?}");
    let lib_titles: Vec<String> = st.big_search_layout(0.0).items.into_iter().map(|m| m.title).collect();
    assert!(lib_titles.contains(&"Star Manga".into()) && !lib_titles.contains(&"Star Anime".into()));

    // Switch to Anime only (row 2) and Pinned only (row 3).
    press(&mut st, &db, PadButton::Y);
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::Pad(Dir::Down));
    press(&mut st, &db, PadButton::A);
    assert_eq!(st.big.search.kind, BigSearchKind::Anime);
    let asked: Vec<i64> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id, .. } => Some(source_id),
            _ => None,
        })
        .collect();
    assert_eq!(asked, vec![21]);

    // Toggle Pinned sources only (row 3) back on All: keeps already-fetched 21, fetches missing pinned 11, skips unpinned 12.
    st.big.search.kind = BigSearchKind::All;
    press(&mut st, &db, PadButton::Y);
    for _ in 0..3 {
        press(&mut st, &db, PadButton::Pad(Dir::Down));
    }
    press(&mut st, &db, PadButton::A);
    assert!(st.search_pinned_only);
    assert!(st.big_search_scope_label().contains("Pinned"));
    let asked: Vec<i64> = st
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::FetchGlobalSearch { source_id, .. } => Some(source_id),
            _ => None,
        })
        .collect();
    assert!(asked.contains(&11) && !asked.contains(&21) && !asked.contains(&12), "only missing pinned fetched: {asked:?}");
    let shown: Vec<i64> = st.shown_search_groups(false).into_iter().map(|g| g.source_id).collect();
    assert!(shown.contains(&11) && shown.contains(&21) && !shown.contains(&12), "shown pinned groups: {shown:?}");
}

#[test]
fn single_site_search_opens_source_filters_on_y_and_applies_to_site_results() {
    let (db, mut st) = home();
    let site = SourceInfo { id: 9, name: "Sample site".into(), lang: "en".into(), ..Default::default() };
    st.sources = vec![site.clone()];
    st.big_open_search(Some(site), &db);
    press(&mut st, &db, PadButton::B); // close keyboard so Search page has Y hint
    assert!(st.big_hints().iter().any(|h| h.0 == PadButton::Y && h.1 == "Filters"));
    st.global_query = "lantern".into();
    st.take_cmds();

    press(&mut st, &db, PadButton::Y);
    assert_eq!(st.screen, Screen::SourceFilters);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchSourceFilters { source_id: 9 })));

    st.on_source_filters_loaded(9, r#"[{"type":"checkbox","name":"Completed","state":false}]"#);
    if let SourceFilter::Checkbox { state, .. } = &mut st.browse_filters[0] {
        *state = true;
    }
    st.apply_source_filters();

    assert_eq!(st.screen, Screen::SourceBrowse);
    assert_eq!(st.big_page(), Some(BigPage::Site));
    assert_eq!(st.browse_feed, BrowseFeed::Search);
    assert_eq!(st.browse_query, "lantern");
    assert!(st.bs_site_query_words().as_deref().unwrap_or("").contains("Filtered"));
    assert!(st.bs_site_query_room() > 0.0);
}
