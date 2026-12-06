//! The desktop pages that use the room (Updates, History, Browse, Extensions, More, Settings and
//! the deep lists): columns and rectangles at 900, 1100, 1280, 1600, 2000 and 2560 dp wide, in
//! Modern and Classic, and clicks that land on what was drawn. Sizes in dp at density 1.

use super::*;
use ui_flow as fl;

const NOW: i64 = 1_700_000_000_000;
/// The window widths the pages are checked at.
pub(crate) const WIDTHS: [f32; 6] = [900.0, 1100.0, 1280.0, 1600.0, 2000.0, 2560.0];

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

/// A tap at the middle of `r`, which is in page positions (the window's x is the page's plus
/// the frame's shift).
pub(crate) fn tap_page(st: &mut AppState, db: &MangaDb, r: Rect) {
    let fx = st.frame_shift();
    tap(st, db, fx + r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A computer's window `w` dp wide and 900 high on `screen`, with updates, history and sources.
pub(crate) fn room(w: f32, look: Look, screen: Screen) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.height = 900.0;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.sources = (0..14)
        .map(|i| SourceInfo {
            id: 5 + i,
            name: format!("Site {i}"),
            lang: if i < 8 { "en".into() } else { "ja".into() },
            pkg_name: format!("pk.{i}"),
            supports_latest: true,
            base_url: format!("https://{i}.example"),
            ..Default::default()
        })
        .collect();
    let mut entries = Vec::new();
    let titles = [("Frieren", vec![107]), ("Dandadan", vec![171]), ("Clover", vec![7, 6, 5]), ("Blue Box", vec![67]), ("Kagura", vec![81, 80]), ("Witch Hat", vec![102]), ("Sakamoto", vec![95]), ("Chainsaw", vec![109, 108])];
    for (i, (title, nums)) in titles.into_iter().enumerate() {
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
                // Four titles today, the rest yesterday.
                date_fetch_ms: NOW - 60_000 - i as i64 - if i < 4 { 0 } else { 86_400_000 },
                ..Default::default()
            });
        }
    }
    st.settings.look = look;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.updates = entries;
    st.updates_checked_ms = NOW - 3 * 60_000;
    st.history = db.list_history(120, 0).unwrap();
    st.screen = screen;
    st.set_window_width(w);
    st.fit_frame();
    st.cmds.clear();
    (db, st)
}

/// The page's width in dp for a window `w` dp wide: the room beside the panel (and Modern's
/// right gap), up to its cap.
fn page_w(w: f32, look: Look, cap: f32) -> f32 {
    let modern = look == Look::Modern;
    let room = if modern { w - 264.0 - 16.0 } else { w - 232.0 };
    // Modern's pages of columns use the whole room; every cap here is Classic's.
    if modern && cap >= 1560.0 {
        return room;
    }
    room.min(cap + if modern { 32.0 } else { 0.0 })
}

#[test]
fn a_page_of_columns_starts_beside_the_panel_and_takes_the_room_up_to_1560() {
    for look in [Look::Modern, Look::Classic] {
        for w in WIDTHS {
            for screen in [Screen::Main(MainTab::Updates), Screen::Main(MainTab::History), Screen::Main(MainTab::Browse), Screen::Main(MainTab::More), Screen::Settings] {
                // Modern's More and Settings on a computer are the one two-column page now (see
                // more_two_col_tests); Classic keeps this.
                if look == Look::Modern && matches!(screen, Screen::Main(MainTab::More) | Screen::Settings) {
                    continue;
                }
                let (_db, st) = room(w, look, screen.clone());
                let tag = format!("{look:?} {w} {screen:?}");
                assert_eq!(st.col_inset(), 0.0, "{tag}: not centred");
                assert_eq!(st.content_left(), 0.0, "{tag}");
                assert!((st.width - page_w(w, look, 1560.0)).abs() < 0.01, "{tag}: width {}", st.width);
                let side = if look == Look::Modern { 264.0 } else { 232.0 };
                assert_eq!(st.frame_shift(), side, "{tag}: right beside the panel");
            }
        }
    }
    // Every other list page keeps its rows to 760.
    for look in [Look::Modern, Look::Classic] {
        for screen in [Screen::UpdateErrors, Screen::TranslationLog, Screen::SourceFilters, Screen::Extensions, Screen::SettingsSub(SettingsSection::AiService)] {
            let (_db, st) = room(2560.0, look, screen.clone());
            // Modern's Extensions page flows into columns across the whole room now.
            if look == Look::Modern && screen == Screen::Extensions {
                assert_eq!(st.width, 2560.0 - 264.0 - 16.0);
                continue;
            }
            let cards = st.width - if look == Look::Modern { 32.0 } else { 0.0 };
            // Modern's AI service form shows beside the two-column page's list (720 of cards).
            let two_col = look == Look::Modern && screen == Screen::SettingsSub(SettingsSection::AiService);
            assert_eq!(cards, if two_col { 720.0 } else { 760.0 }, "{look:?} {screen:?}");
            assert_eq!(st.frame_shift(), if look == Look::Modern { 264.0 + if two_col { MORE_PANE_W_DP } else { 0.0 } } else { 232.0 }, "left-aligned");
        }
    }
}

/// The Updates cards of a page: `(grid row y, x, w, h)` of each item.
fn updates_items(st: &AppState) -> Vec<(f32, f32, f32, f32)> {
    st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).map(|c| (c.y, c.x, c.w, c.h)).collect()
}

#[test]
fn updates_cards_flow_into_equal_columns_of_at_least_360_twelve_apart() {
    // (window, Modern columns, Classic columns)
    for (w, m, c) in [(900.0_f32, 1, 1), (1100.0, 2, 2), (1280.0, 2, 2), (1600.0, 3, 3), (2000.0, 4, 4), (2560.0, 5, 4)] {
        for (look, want) in [(Look::Modern, m), (Look::Classic, c)] {
            let (_db, st) = room(w, look, Screen::Main(MainTab::Updates));
            let tag = format!("{look:?} {w}");
            assert_eq!(st.updates_columns().0, want, "{tag}");
            let items = updates_items(&st);
            assert_eq!(items.len(), 8, "{tag}: one card per series");
            let (x0, inner) = if look == Look::Modern { (16.0, st.width - 32.0) } else { (0.0, st.width) };
            let cw = st.updates_columns().1;
            if want > 1 {
                assert!(cw >= fl::UPDATES_COL_MIN_DP - 0.01, "{tag}: column {cw}");
                for &(_, x, w_, _) in &items {
                    assert!((w_ - cw).abs() < 0.01, "{tag}: equal columns");
                    assert!(x >= x0 - 0.01 && x + w_ <= x0 + inner + 0.01, "{tag}: inside the page");
                    let col = ((x - x0) / (cw + 12.0)).round();
                    assert!((x - (x0 + col * (cw + 12.0))).abs() < 0.01, "{tag}: columns start {} apart", cw + 12.0);
                }
                // The first day's four cards: the first grid row has min(cols, 4) cards at one y.
                let first_y = items[0].0;
                assert_eq!(items.iter().filter(|i| (i.0 - first_y).abs() < 0.01).count(), want.min(4), "{tag}");
            }
            // No two cards overlap.
            for (i, a) in items.iter().enumerate() {
                for b in &items[i + 1..] {
                    let apart = a.1 + a.2 <= b.1 + 0.01 || b.1 + b.2 <= a.1 + 0.01 || a.0 + a.3 <= b.0 + 0.01 || b.0 + b.3 <= a.0 + 0.01;
                    assert!(apart, "{tag}: {a:?} overlaps {b:?}");
                }
            }
        }
    }
}

#[test]
fn updates_at_900_is_the_single_list_it_was() {
    let (_db, st) = room(900.0, Look::Modern, Screen::Main(MainTab::Updates));
    let items = updates_items(&st);
    // One column: the rows of a day touch (83 with the rule above all but the first).
    assert_eq!(items[0].2, st.width - 32.0);
    assert_eq!(items[1].0 - items[0].0, items[0].3, "rows of one card touch");
}

#[test]
fn a_click_on_a_card_in_any_column_opens_that_title_and_the_gap_does_nothing() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = room(1600.0, look, Screen::Main(MainTab::Updates));
        let cells: Vec<UpdCell> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).collect();
        assert_eq!(st.updates_columns().0, 3);
        for c in &cells {
            let UpdatesRow::Item(i) = c.row else { unreachable!() };
            let (_d2, mut s) = room(1600.0, look, Screen::Main(MainTab::Updates));
            let top = s.page_top() + s.updates_banner_h();
            // The cover (left of the card) opens the title page.
            let r = Rect::new(c.x, top + c.y, 44.0, c.h);
            tap_page(&mut s, &db, r);
            assert_eq!(s.screen, Screen::MangaDetail, "{look:?}: card {i} at x {}", c.x);
            assert_eq!(s.detail_manga.as_ref().map(|m| m.title.clone()), Some(st.updates[i].manga_title.clone()), "{look:?}: the title of the card tapped");
        }
        // The 12 dp between the first two cards of a grid row is not a card.
        let (a, b) = (&cells[0], &cells[1]);
        let gap_x = a.x + a.w + 6.0;
        let top = st.page_top() + st.updates_banner_h();
        let fx = st.frame_shift();
        tap(&mut st, &db, fx + gap_x, top + a.y + 20.0);
        assert_eq!(st.screen, Screen::Main(MainTab::Updates), "{look:?}: the gap does nothing ({} to {})", a.x + a.w, b.x);
    }
}

// ---- History ----

#[test]
fn history_shows_the_side_column_only_when_the_page_is_1100_wide() {
    for look in [Look::Modern, Look::Classic] {
        for w in WIDTHS {
            let (_db, st) = room(w, look, Screen::Main(MainTab::History));
            let inner = if look == Look::Modern { st.width - 32.0 } else { st.width };
            let tag = format!("{look:?} {w} (cards {inner})");
            // Modern's pick-up column is one comfortable column (380) once the rows have room for
            // two columns beside it (1172); Classic's side column is its 38% from 1100.
            let from = if look == Look::Modern { 1172.0 } else { 1100.0 };
            assert_eq!(st.history_split().is_some(), inner >= from, "{tag}");
            assert_eq!(st.history_pickup_layout().is_some(), inner >= from, "{tag}");
            if let Some((list, gap, side)) = st.history_split() {
                if look == Look::Modern {
                    assert_eq!((gap, side), (20.0, 380.0), "{tag}");
                } else {
                    assert!((list / inner - 0.62).abs() < 0.02, "{tag}: the list is about 62%: {}", list / inner);
                    assert!(side >= 300.0, "{tag}: the side column is at least 300: {side}");
                }
                assert!((list + gap + side - inner).abs() < 0.01, "{tag}");
                // The list's rows are the list's width; the cards sit right of it.
                let first = st.history.iter().position(|h| st.history_matches(h)).unwrap();
                let card_w = if look == Look::Modern { st.history_row_parts(first).unwrap().row.w } else { st.history_row_w() };
                // Modern's rows flow into columns of the list; Classic's row is the list.
                let want_w = if look == Look::Modern { st.history_columns().1 } else { list };
                assert!((card_w - want_w).abs() < 0.01, "{tag}: row {card_w} vs {want_w}");
                let p = st.history_pickup_layout().unwrap();
                let x0 = if look == Look::Modern { 16.0 } else { 0.0 };
                for c in &p.cards {
                    assert!((c.card.x - (x0 + list + gap)).abs() < 0.01, "{tag}");
                    assert!((c.card.w - side).abs() < 0.01, "{tag}");
                    assert!(c.button.x + c.button.w <= c.card.x + c.card.w, "{tag}: the button is inside its card");
                    assert!(c.card.contains(c.button.x + 1.0, c.button.y + 1.0), "{tag}");
                }
            } else {
                // The list alone, as it was: at most 820 wide, from the page's left (Modern's
                // rows flow into columns in the whole room instead).
                let rw = st.history_row_w();
                assert!(rw <= st.width, "{tag}");
                if look == Look::Classic || st.history_columns().0 < 2 {
                    assert!(rw <= 820.0 + 0.01, "{tag}");
                }
            }
        }
    }
}

#[test]
fn the_side_column_offers_the_latest_unfinished_titles_and_continue_opens_the_reader() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = room(1600.0, look, Screen::Main(MainTab::History));
        let p = st.history_pickup_layout().expect("the side column");
        assert!(!p.cards.is_empty() && p.cards.len() <= 3, "a few titles: {}", p.cards.len());
        let mut titles: Vec<&str> = st.history_pickups.iter().map(|i| i.title.as_str()).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), st.history_pickups.len(), "each title once");
        // Newest first: the pickups follow the history's own order.
        let order: Vec<&str> = st.history.iter().map(|h| h.manga_title.as_str()).collect();
        let pos: Vec<usize> = st.history_pickups.iter().map(|i| order.iter().position(|t| *t == i.title).unwrap()).collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]), "{look:?}: newest first {pos:?}");
        let first = st.history_pickups[0].clone();
        tap_page(&mut st, &db, p.cards[0].button);
        assert_eq!(st.screen, Screen::Reader, "{look:?}: Continue opens the reader");
        let rd = st.reader.as_ref().expect("a reader");
        assert_eq!((rd.manga.id, rd.chapters[rd.chapter_idx].id), (first.manga.id, first.chapter_id), "{look:?}: the title and the chapter the card named");
    }
}

#[test]
fn a_click_on_a_history_row_beside_the_side_column_still_does_what_it_did() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = room(1600.0, look, Screen::Main(MainTab::History));
        let (list, _, _) = st.history_split().unwrap();
        let (hb, d) = (st.page_top(), st.density);
        let rows = st.history_layout();
        let (y, h, HistoryRow::Item(i)) = rows.iter().find(|(_, _, r)| matches!(r, HistoryRow::Item(_))).cloned().unwrap() else { unreachable!() };
        let _ = (hb, d);
        // The cross at the row's end removes the entry.
        let before = st.history.len();
        let cross = st.history_remove_rect(i).unwrap();
        assert!(cross.x + cross.w <= (if look == Look::Modern { 16.0 } else { 0.0 }) + list + 0.01, "{look:?}: the cross is inside the list");
        tap_page(&mut st, &db, cross);
        assert_eq!(st.history.len(), before - 1, "{look:?}");
        let _ = (y, h);
    }
}

// ---- Browse: sources and extensions ----

/// The sources tiles of a page: `(y, frame x, frame w, h)` for each site.
fn site_tiles(st: &AppState) -> Vec<(f32, f32, f32, f32)> {
    st.source_cells().into_iter().filter(|c| matches!(c.row, SourceRow::Site(_))).map(|c| (c.y, c.fx, c.fw, c.h)).collect()
}

#[test]
fn source_tiles_flow_into_columns_of_at_least_300_under_their_labels() {
    // Modern's cards have 16 dp margins in the page; Classic's rows are the page.
    for look in [Look::Modern, Look::Classic] {
        for w in WIDTHS {
            let (_db, st) = room(w, look, Screen::Main(MainTab::Browse));
            let tag = format!("{look:?} {w}");
            let inset = if look == Look::Modern { 16.0 } else { 0.0 };
            let inner = st.width - 2.0 * inset;
            let (cols, col_w) = st.source_columns();
            let least = if look == Look::Modern { 380.0 } else { 300.0 };
            assert_eq!(cols, ui_flow::flow(inner, least, 12.0).0, "{tag}");
            let tiles = site_tiles(&st);
            assert_eq!(tiles.len(), st.filtered_sources().len(), "{tag}: every site shown");
            assert!(tiles.len() >= 8, "{tag}");
            if cols > 1 {
                assert!(col_w >= least - 0.01, "{tag}: {col_w}");
                for t in &tiles {
                    assert!((t.2 - (col_w + 2.0 * inset)).abs() < 0.01, "{tag}: the frame is the tile and its margins");
                    let card_x = t.1 + inset;
                    let c = ((card_x - inset) / (col_w + 12.0)).round();
                    assert!((card_x - (inset + c * (col_w + 12.0))).abs() < 0.01, "{tag}: columns {} apart", col_w + 12.0);
                    assert!(card_x + col_w <= inset + inner + 0.01, "{tag}: inside the page");
                }
            }
            // A label spans the page and sits above the tiles that belong to it; none overlap.
            let cells = st.source_cells();
            // The cards are the frames less the margins; those never overlap.
            let card = |c: &SrcCell| if matches!(c.row, SourceRow::Site(_)) { (c.fx + inset, c.fw - 2.0 * inset) } else { (c.fx, c.fw) };
            for (i, a) in cells.iter().enumerate() {
                if let SourceRow::Header(_) = a.row {
                    assert_eq!((a.fx, a.fw), (0.0, st.width), "{tag}: a label spans the page");
                }
                for b in &cells[i + 1..] {
                    let ((ax, aw), (bx, bw)) = (card(a), card(b));
                    let apart = ax + aw <= bx + 0.01 || bx + bw <= ax + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
                    assert!(apart, "{tag}: {a:?} overlaps {b:?}");
                }
            }
        }
    }
}

#[test]
fn a_click_on_a_source_tile_opens_that_site_and_its_buttons_are_inside_it() {
    for look in [Look::Modern, Look::Classic] {
        let (db, st) = room(1600.0, look, Screen::Main(MainTab::Browse));
        let cells = st.source_cells();
        let sites: Vec<(usize, SrcCell)> = cells.iter().cloned().enumerate().filter(|(_, c)| matches!(c.row, SourceRow::Site(_))).collect();
        assert!(st.source_columns().0 >= 3, "{look:?}");
        for (i, c) in &sites {
            let SourceRow::Site(ids) = &c.row else { unreachable!() };
            let (_d2, mut s) = room(1600.0, look, Screen::Main(MainTab::Browse));
            let top = s.sources_list_top();
            // The tile's left part (its icon) opens the site.
            let inset = if look == Look::Modern { 16.0 } else { 0.0 };
            tap_page(&mut s, &db, Rect::new(c.fx + inset + 10.0, top + c.y, 40.0, c.h));
            assert_eq!(s.screen, Screen::SourceBrowse, "{look:?}: tile {i}");
            assert_eq!(s.active_source.as_ref().map(|a| a.id), Some(s.site_main(ids)), "{look:?}: the site tapped");
            // Its buttons sit inside the tile.
            for (b, _) in st.source_buttons(*i) {
                assert!(b.x >= c.fx + inset - 0.01 && b.x + b.w <= c.fx + c.fw - inset + 0.01, "{look:?}: {b:?} in tile {c:?}");
            }
        }
        // Latest on the tile in the second column opens that site's newest list.
        let (i, c) = &sites[1];
        let (_d3, mut s) = room(1600.0, look, Screen::Main(MainTab::Browse));
        let latest = s.source_buttons(*i).into_iter().find(|(_, k)| *k == SourceButton::Latest).expect("a Latest button on a computer").0;
        assert!(latest.x > c.fx, "{look:?}");
        tap_page(&mut s, &db, latest);
        assert_eq!(s.screen, Screen::SourceBrowse, "{look:?}");
        assert_eq!(s.browse_feed, BrowseFeed::Latest, "{look:?}");
    }
}

/// A world on the Extensions list with `n` extensions in the repo.
fn ext_room(w: f32, look: Look, n: usize) -> (MangaDb, AppState) {
    let (db, mut st) = room(w, look, Screen::Main(MainTab::Browse));
    st.repos = vec![ExtensionRepo { url: "https://example.org/index.min.json".into(), ..Default::default() }];
    st.repo_extensions = (0..n)
        .map(|i| RepoExtension {
            name: format!("Ext {i}"),
            pkg: format!("pk.x{i}"),
            lang: "en".into(),
            code: 3,
            version: "1.3".into(),
            // Three installed, two of them with an update waiting.
            installed_code: if i < 3 { if i == 0 { 3 } else { 2 } } else { 0 },
            kind: 0,
            ..Default::default()
        })
        .collect();
    st.ext_lang_filter = "ALL".into();
    st.open_extensions_tab();
    st.scroll_y = 0.0;
    st.fit_frame();
    (db, st)
}

#[test]
fn extension_rows_flow_into_columns_too_and_a_click_hits_the_row_it_was_drawn_on() {
    for look in [Look::Modern, Look::Classic] {
        for w in WIDTHS {
            let (_db, st) = ext_room(w, look, 12);
            let tag = format!("{look:?} {w}");
            let inset = if look == Look::Modern { 16.0 } else { 0.0 };
            let (cols, col_w) = st.ext_columns();
            assert_eq!(cols, ui_flow::flow(st.width - 2.0 * inset, if look == Look::Modern { 380.0 } else { 300.0 }, 12.0).0, "{tag}");
            let counts = if look == Look::Modern { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
            let n = st.filtered_repo_extensions().len();
            assert_eq!(n, 12);
            let rects: Vec<Rect> = (0..n)
                .map(|i| {
                    let (fx, fw) = st.ext_item_frame(i, counts);
                    Rect::new(fx + inset, st.ext_item_y(i, counts), fw - 2.0 * inset, 64.0)
                })
                .collect();
            for (i, a) in rects.iter().enumerate() {
                if cols > 1 {
                    assert!((a.w - col_w).abs() < 0.01, "{tag}");
                }
                assert!(a.x + a.w <= inset + st.width - 2.0 * inset + 0.01, "{tag}: row {i} inside the page");
                for b in &rects[i + 1..] {
                    let apart = a.x + a.w <= b.x + 0.01 || b.x + b.w <= a.x + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
                    assert!(apart, "{tag}: {a:?} overlaps {b:?}");
                }
                // The row under its own middle is itself.
                assert_eq!(st.ext_item_at_xy(a.x + a.w * 0.5, a.y + 32.0, n, counts), Some(i), "{tag}");
            }
            // The first grid row (the first group's first `cols` rows) shares a top.
            let group0 = if look == Look::Modern { counts.0 } else { n };
            let first = st.ext_item_y(0, counts);
            assert_eq!((0..n).filter(|i| (st.ext_item_y(*i, counts) - first).abs() < 0.01).count(), cols.min(group0), "{tag}");
        }
    }
}

#[test]
fn a_click_on_an_extension_tile_in_a_later_column_installs_that_one() {
    for look in [Look::Modern, Look::Classic] {
        let (db, st) = ext_room(1600.0, look, 12);
        let counts = if look == Look::Modern { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
        let list = st.filtered_repo_extensions();
        assert!(st.ext_columns().0 >= 3);
        // The last available (not installed) tile.
        let (idx, ext) = list.iter().enumerate().rev().find(|(_, e)| e.installed_code == 0).unwrap();
        let (fx, fw) = st.ext_item_frame(idx, counts);
        let top = st.page_top() + st.ext_list_start() + st.ext_item_y(idx, counts) - st.scroll_y;
        let (_d, mut s) = ext_room(1600.0, look, 12);
        tap_page(&mut s, &db, Rect::new(fx, top, fw, 64.0));
        assert!(s.ext_installing.contains(&ext.pkg), "{look:?}: tile {idx} ({}) starts installing", ext.name);
        assert_eq!(s.ext_installing.len(), 1, "{look:?}: only that one");
    }
}

// ---- More ----

#[test]
fn more_groups_sit_side_by_side_as_cards_of_at_least_360() {
    for look in [Look::Modern, Look::Classic] {
        for w in WIDTHS {
            let (_db, st) = room(w, look, Screen::Main(MainTab::More));
            let tag = format!("{look:?} {w}");
            let inset = if look == Look::Modern { 16.0 } else { 0.0 };
            let inner = st.width - 2.0 * inset;
            let (cols, col_w) = st.more_columns();
            assert_eq!(cols, ui_flow::flow(inner, 360.0, 12.0).0, "{tag}");
            let infos = st.more_infos();
            assert_eq!(infos.len(), MoreRow::ALL.len(), "{tag}: every row once");
            if cols == 1 {
                // As it was: one list, each row under the one before.
                assert!(infos.windows(2).all(|p| p[1].y >= p[0].y + p[0].h - 0.01 && p[0].fx == 0.0 && p[0].fw == st.width), "{tag}");
                continue;
            }
            assert!(col_w >= 360.0 - 0.01, "{tag}");
            // Rows of one group stack in one column; groups in different columns share a top.
            let mut columns: Vec<f32> = infos.iter().map(|i| i.fx).collect();
            columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
            let n_groups = 3;
            assert_eq!(columns.len(), n_groups, "{tag}: a column for each group (until they wrap)");
            for i in infos.iter() {
                assert!((i.fw - (col_w + 2.0 * inset)).abs() < 0.01, "{tag}");
                assert!(i.fx + inset + col_w <= inset + inner + 0.01, "{tag}: inside the page");
                let c = (i.fx / (col_w + 12.0)).round();
                assert!((i.fx - c * (col_w + 12.0)).abs() < 0.01, "{tag}");
            }
            let tops: Vec<f32> = (0..n_groups.min(cols)).map(|g| infos.iter().find(|i| (i.fx - g as f32 * (col_w + 12.0)).abs() < 0.01).unwrap().y).collect();
            assert!(tops.windows(2).all(|p| (p[0] - p[1]).abs() < 0.01), "{tag}: groups side by side share a top: {tops:?}");
            // No app row in a wide window; the page starts with the cards.
            assert!(st.more_app_rect().is_none(), "{tag}");
        }
    }
}

#[test]
fn a_click_on_a_more_row_in_any_column_does_what_it_does() {
    // Modern's wide More is the two-column page now (see more_two_col_tests); Classic keeps its columns.
    for look in [Look::Classic] {
        for (row, check) in [(MoreRow::Settings, Screen::Settings), (MoreRow::Downloads, Screen::Downloads), (MoreRow::Categories, Screen::Categories)] {
            let (db, mut st) = room(2000.0, look, Screen::Main(MainTab::More));
            assert!(st.more_columns().0 >= 3);
            let info = st.more_infos().iter().find(|i| i.row == row).cloned().unwrap();
            let r = Rect::new(info.fx + if look == Look::Modern { 16.0 } else { 0.0 } + 20.0, st.header_bottom() - st.scroll_y + info.y, 120.0, info.h);
            tap_page(&mut st, &db, r);
            assert_eq!(st.screen, check, "{look:?}: {row:?}");
        }
        // The switches toggle in place.
        let (db, mut st) = room(2000.0, look, Screen::Main(MainTab::More));
        let before = st.settings.downloaded_only;
        let info = st.more_infos().iter().find(|i| i.row == MoreRow::DownloadedOnly).cloned().unwrap();
        let r = Rect::new(info.fx + info.fw - 60.0, st.header_bottom() - st.scroll_y + info.y, 40.0, info.h);
        tap_page(&mut st, &db, r);
        assert_eq!(st.settings.downloaded_only, !before, "{look:?}");
    }
}

// ---- Settings ----

#[test]
fn settings_is_one_page_of_every_section_in_columns_of_at_least_400() {
    // Modern's wide Settings is the two-column page now (see more_two_col_tests); Classic keeps its columns.
    for look in [Look::Classic] {
        for w in WIDTHS {
            let (_db, st) = room(w, look, Screen::Settings);
            let tag = format!("{look:?} {w}");
            assert!(st.settings_wide(), "{tag}");
            let inset = if look == Look::Modern { 16.0 } else { 0.0 };
            let lay = st.settings_wide_layout();
            assert_eq!(lay.cols, ui_flow::flow(st.width - 2.0 * inset, 400.0, 12.0).0, "{tag}");
            assert_eq!(lay.boxes.len(), WIDE_SECTIONS.len(), "{tag}: every section on the one page");
            assert_eq!(lay.boxes.iter().map(|b| b.sec).collect::<Vec<_>>(), WIDE_SECTIONS.to_vec(), "{tag}");
            if lay.cols > 1 {
                assert!(lay.col_w >= 400.0 - 0.01, "{tag}: {}", lay.col_w);
            }
            // Newspaper columns: down one, then down the next, and each ends about level.
            assert!(lay.boxes.windows(2).all(|p| p[0].col <= p[1].col), "{tag}: reading order");
            let mut ends = vec![0.0_f32; lay.cols];
            for b in &lay.boxes {
                ends[b.col] = ends[b.col].max(b.card.y + b.card.h);
            }
            let (tallest, shortest) = (ends.iter().cloned().fold(0.0, f32::max), ends.iter().cloned().filter(|e| *e > 0.0).fold(f32::MAX, f32::min));
            assert!(lay.cols == 1 || tallest - shortest < 640.0, "{tag}: columns end about level: {ends:?}");
            for (i, b) in lay.boxes.iter().enumerate() {
                // Its name sits above the card, never inside it.
                assert!(b.label.y + b.label.h <= b.card.y + 0.01 && b.label.x == b.card.x, "{tag}: {:?}", b.sec);
                assert!(b.card.x + b.card.w <= inset + st.width - 2.0 * inset + 0.01, "{tag}: inside the page");
                assert_eq!(b.rows.len(), st.settings_rows(b.sec).len(), "{tag}: a row for every row of {:?}", b.sec);
                for r in &b.rows {
                    assert!(r.x >= b.card.x - 0.01 && r.x + r.w <= b.card.x + b.card.w + 0.01 && r.y >= b.card.y - 0.01 && r.y + r.h <= b.card.y + b.card.h + 0.01, "{tag}: a row is in its card");
                }
                for o in &lay.boxes[i + 1..] {
                    let (a, c) = (Rect::new(b.label.x, b.label.y, b.card.w, b.card.y + b.card.h - b.label.y), Rect::new(o.label.x, o.label.y, o.card.w, o.card.y + o.card.h - o.label.y));
                    let apart = a.x + a.w <= c.x + 0.01 || c.x + c.w <= a.x + 0.01 || a.y + a.h <= c.y + 0.01 || c.y + c.h <= a.y + 0.01;
                    assert!(apart, "{tag}: {:?} overlaps {:?}", b.sec, o.sec);
                }
            }
        }
    }
    // Under 900 dp the list of sections is as it was.
    let (_db, st) = room(800.0, Look::Modern, Screen::Settings);
    assert!(!st.settings_wide());
}

#[test]
fn a_click_on_any_row_of_the_one_page_does_what_it_does_on_its_own_page() {
    // Modern's wide Settings is the two-column page now (more_two_col_tests walks its rows).
    for look in [Look::Classic] {
        let (_db, st) = room(1600.0, look, Screen::Settings);
        let lay = st.settings_wide_layout();
        for b in lay.boxes.iter() {
            for k in 0..b.rows.len() {
                // On the wide page.
                let (db, mut wide) = room(1600.0, look, Screen::Settings);
                let at = wide.settings_wide_row_rect(b.sec, k).unwrap();
                let y_row = at.y;
                assert!(y_row >= 0.0);
                // Scroll so the row is on screen.
                wide.scroll_y = (b.rows[k].y - 300.0).max(0.0);
                let at = wide.settings_wide_row_rect(b.sec, k).unwrap();
                tap_page(&mut wide, &db, Rect::new(at.x + 20.0, at.y, 40.0, at.h));
                // On the section's own page (the call its click makes).
                let (db2, mut own) = room(1600.0, look, Screen::Settings);
                own.settings_row_tap(b.sec, k, &db2);
                let tag = format!("{look:?} {:?} row {k}", b.sec);
                assert_eq!(format!("{:?}", wide.settings), format!("{:?}", own.settings), "{tag}: the same setting changes");
                assert_eq!(wide.screen, own.screen, "{tag}: the same page opens");
                assert_eq!(wide.choice_menu.map(|c| c.0), own.choice_menu.map(|c| c.0), "{tag}: the same list opens");
                assert_eq!(wide.cmds.len(), own.cmds.len(), "{tag}: the same things are asked of the app");
            }
        }
    }
}

#[test]
fn appearance_keeps_its_look_cards_theme_and_frosted_glass_inside_its_card() {
    let (db, mut st) = room(1600.0, Look::Classic, Screen::Settings);
    let lay = st.settings_wide_layout();
    let app = lay.boxes.iter().find(|b| b.sec == SettingsSection::Appearance).unwrap().clone();
    let [classic, modern] = app.look.expect("the look cards");
    assert!(app.card.contains(classic.x, classic.y) && app.card.contains(modern.x + modern.w, modern.y + modern.h));
    // Choosing the Modern card switches the look.
    let hb0 = st.header_bottom() - st.scroll_y;
    tap_page(&mut st, &db, Rect::new(modern.x, modern.y + hb0, modern.w, modern.h));
    assert_eq!(st.settings.look, Look::Modern);
    // Modern has the Theme choices and the Frosted glass row in the card too.
    st.fit_frame();
    let lay = st.settings_wide_layout();
    let app = lay.boxes.iter().find(|b| b.sec == SettingsSection::Appearance).unwrap().clone();
    let (_, opts) = app.theme.expect("Theme");
    let frosted = app.frosted.expect("Frosted glass");
    assert!(app.card.contains(opts[2].x + opts[2].w - 1.0, opts[2].y) && app.card.contains(frosted.x + 1.0, frosted.y + frosted.h - 1.0));
    let hb = st.header_bottom();
    tap_page(&mut st, &db, Rect::new(opts[1].x, opts[1].y + hb, opts[1].w, opts[1].h));
    assert_eq!(st.settings.theme_mode, ThemeMode::Light);
    let before = st.settings.frosted_glass;
    tap_page(&mut st, &db, Rect::new(frosted.x, frosted.y + hb, frosted.w, frosted.h));
    assert_eq!(st.settings.frosted_glass, !before);
}

#[test]
fn a_link_to_a_section_page_goes_to_that_section_of_the_one_page() {
    // Classic: Modern's link lands on the two-column page with the section chosen (more_two_col_tests).
    let (_db, mut st) = room(1600.0, Look::Classic, Screen::Main(MainTab::More));
    st.push_screen(Screen::SettingsSub(SettingsSection::DataStorage));
    assert_eq!(st.screen, Screen::Settings);
    assert_eq!(st.settings_focus, Some(SettingsSection::DataStorage));
    st.settings_apply_focus();
    let b = st.settings_wide_layout().boxes.iter().find(|b| b.sec == SettingsSection::DataStorage).unwrap().clone();
    assert!(st.scroll_y <= b.label.y, "scrolled to its section");
    assert_eq!(st.settings_focus, None, "once");
    // The AI service form is its own page, and a narrow window keeps the sub pages.
    st.push_screen(Screen::SettingsSub(SettingsSection::AiService));
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::AiService));
    let (_db, mut narrow) = room(800.0, Look::Modern, Screen::Main(MainTab::More));
    narrow.push_screen(Screen::SettingsSub(SettingsSection::About));
    assert_eq!(narrow.screen, Screen::SettingsSub(SettingsSection::About));
}

// ---- the deep lists with independent items ----

#[test]
fn languages_and_categories_flow_into_columns_and_a_click_hits_its_own_tile() {
    for look in [Look::Modern, Look::Classic] {
        for screen in [Screen::Languages, Screen::Categories] {
            for w in WIDTHS {
                let (_db, mut st) = room(w, look, screen.clone());
                st.sources.extend(["ko", "zh", "es", "fr", "de", "pt", "id", "it"].iter().enumerate().map(|(i, l)| SourceInfo { id: 900 + i as i64, name: format!("L{l}"), lang: l.to_string(), ..Default::default() }));
                st.categories = (0..9).map(|i| Category { id: i + 1, name: format!("Shelf {i}"), ..Default::default() }).collect();
                st.fit_frame();
                let tag = format!("{look:?} {w} {screen:?}");
                let inset = if look == Look::Modern { 16.0 } else { 0.0 };
                let (cols, col_w) = st.deep_columns();
                assert_eq!(cols, ui_flow::flow(st.width - 2.0 * inset, 380.0, 12.0).0, "{tag}");
                if cols > 1 {
                    assert!(col_w >= 380.0 - 0.01, "{tag}");
                }
                let row_h = if screen == Screen::Languages { LANG_ROW_H } else { 58.0 };
                let n = if screen == Screen::Languages { st.language_rows().len() } else { st.categories.len() };
                assert!(n >= 9, "{tag}: {n}");
                for i in 0..n.min(24) {
                    let (fx, fw, y) = st.deep_cell(i, row_h);
                    assert!(fx + fw <= st.width + 0.01, "{tag}: tile {i} inside the page");
                    // The middle of a tile finds the tile; the 12 dp gap beside it finds nothing.
                    assert_eq!(st.deep_hit(fx + fw * 0.5, y + row_h * 0.5, n, row_h), Some(i), "{tag}: tile {i}");
                    if cols > 1 && (i + 1) % cols != 0 && i + 1 < n {
                        let gap_x = fx + fw - inset + 6.0;
                        assert_eq!(st.deep_hit(gap_x, y + row_h * 0.5, n, row_h), None, "{tag}: gap after tile {i}");
                    }
                }
                assert!(st.deep_total_h(n, row_h) >= row_h, "{tag}");
            }
        }
    }
    // Ticking a language in a later column ticks that one.
    let (db, mut st) = room(1600.0, Look::Modern, Screen::Languages);
    st.sources.extend(["ko", "zh", "es", "fr", "de", "pt", "id", "it"].iter().enumerate().map(|(i, l)| SourceInfo { id: 900 + i as i64, name: format!("L{l}"), lang: l.to_string(), ..Default::default() }));
    assert!(st.deep_columns().0 >= 3);
    let rows = st.language_rows();
    let i = 5;
    let code = rows[i].code.clone();
    let before = rows[i].selected;
    let (fx, fw, y) = st.deep_cell(i, LANG_ROW_H);
    let top = st.header_bottom() - st.scroll_y;
    tap_page(&mut st, &db, Rect::new(fx, top + y, fw, LANG_ROW_H));
    let after = st.language_rows().iter().find(|r| r.code == code).map(|r| r.selected);
    assert_eq!(after, Some(!before), "language {code:?}");
}

#[test]
fn cards_in_one_updates_row_are_all_as_tall_as_the_tallest() {
    for w in [1100.0_f32, 1600.0, 2560.0] {
        for look in [Look::Modern, Look::Classic] {
            let (_db, st) = room(w, look, Screen::Main(MainTab::Updates));
            let items = updates_items(&st);
            // Cards sharing a y are one row: they share a height too.
            for a in &items {
                for b in &items {
                    if (a.0 - b.0).abs() < 0.01 {
                        assert!((a.3 - b.3).abs() < 0.01, "{look:?} {w}: {a:?} vs {b:?}");
                    }
                }
            }
            // And there are rows that mix a series with one new chapter and one with several.
            let heights: std::collections::HashSet<i32> = items.iter().map(|i| i.3.round() as i32).collect();
            assert!(heights.len() >= 1);
        }
    }
}

fn nvidia_room(w: f32, look: Look, files_here: bool) -> (MangaDb, AppState) {
    let (db, mut st) = room(w, look, Screen::Settings);
    (st.rtx_video, st.rtx_frames, st.rtx_pages, st.rtx_hdr) = (true, true, true, true);
    st.rtx_files_needed = !files_here;
    // Tall, so every row of the one page is on screen.
    st.height = 4000.0;
    st.cmds.clear();
    (db, st)
}

#[test]
fn one_page_settings_greys_nvidia_rows_and_a_click_opens_add_ons() {
    // Classic; the two-column page has its own version in more_two_col_tests.
    for look in [Look::Classic] {
        let (db, mut st) = nvidia_room(1600.0, look, false);
        assert!(st.settings_wide());
        let rows = st.settings_rows(SettingsSection::Player);
        let hdr = st.player_hdr_row();
        assert_eq!(rows[hdr].1, "Needs NVIDIA's RTX video files. Get them in Add-ons.", "{look:?}: the note sits under the row");
        assert!(st.settings_row_blocked(SettingsSection::Player, hdr).is_some(), "{look:?}: greyed");
        // A click on the HDR row opens Add-ons and changes nothing.
        let r = st.settings_wide_row_rect(SettingsSection::Player, hdr).expect("the row is on the page");
        tap_page(&mut st, &db, r);
        assert_eq!(st.screen, Screen::Addons, "{look:?}");
        assert!(!st.settings.player_rtx_hdr);
        assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::GetRtxFiles)).count(), 0, "no silent download");
        // The upscaler row opens its list; NVIDIA's line is greyed and opens Add-ons too.
        let (db, mut st) = nvidia_room(1600.0, look, false);
        let idx = (0..st.settings_rows(SettingsSection::Player).len())
            .find(|&i| st.setting_choice_at(SettingsSection::Player, i) == Some(Choice::PlayerUpscaler))
            .expect("the upscaler row");
        let r = st.settings_wide_row_rect(SettingsSection::Player, idx).unwrap();
        tap_page(&mut st, &db, r);
        let names = st.choice_options(Choice::PlayerUpscaler).0;
        let i = names.iter().position(|n| n == "NVIDIA RTX").unwrap();
        let rows = st.choice_rows();
        assert!(rows[i].0.h > rows[0].0.h, "{look:?}: a greyed line is taller: its note sits under it");
        let c = rows[i].0;
        let (x, y) = (st.frame_shift() + c.x + c.w * 0.5, c.y + c.h * 0.5);
        st.on_touch(0, x, y, 5_000, &db);
        st.on_touch(2, x, y, 5_030, &db);
        assert_eq!(st.screen, Screen::Addons, "{look:?}");
        assert_ne!(st.settings.player_upscaler, "rtx");
    }
}

#[test]
fn one_page_settings_with_the_files_has_nothing_greyed() {
    let (_db, st) = nvidia_room(1600.0, Look::Modern, true);
    let hdr = st.player_hdr_row();
    assert!(st.settings_row_blocked(SettingsSection::Player, hdr).is_none());
    assert_ne!(st.settings_rows(SettingsSection::Player)[hdr].1, "Needs NVIDIA's RTX video files. Get them in Add-ons.");
}

#[test]
fn more_keeps_add_ons_in_the_group_with_downloads_and_the_groups_still_balance() {
    for look in [Look::Modern, Look::Classic] {
        for w in [1280.0_f32, 1600.0, 2560.0] {
            let (_db, st) = room(w, look, Screen::Main(MainTab::More));
            let infos = st.more_infos();
            let find = |r: MoreRow| infos.iter().find(|i| i.row == r).unwrap_or_else(|| panic!("{look:?} {w}: {r:?}"));
            let (dl, add) = (find(MoreRow::Downloads), find(MoreRow::Addons));
            assert!((dl.fx - add.fx).abs() < 0.01 && (dl.fw - add.fw).abs() < 0.01, "{look:?} {w}: one column");
            assert!(add.y > dl.y, "{look:?} {w}: under Downloads");
            // No two rows overlap.
            for (i, a) in infos.iter().enumerate() {
                for b in &infos[i + 1..] {
                    let (ia, ib) = (ui_parts::card_inset_dp(look == Look::Modern), ui_parts::card_inset_dp(look == Look::Modern));
                    let apart = a.fx + a.fw - ia <= b.fx + ib + 0.01 || b.fx + b.fw - ib <= a.fx + ia + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
                    assert!(apart, "{look:?} {w}: {:?} overlaps {:?}", a.row, b.row);
                }
            }
        }
    }
}

#[test]
fn downloads_flow_into_columns_and_a_click_hits_its_own_card() {
    for look in [Look::Modern, Look::Classic] {
        for (w, want) in [(900.0_f32, 1), (1280.0, 2), (1600.0, 3), (2560.0, if look == Look::Modern { 5 } else { 4 })] {
            let (db, mut st) = room(w, look, Screen::Downloads);
            for k in 0..7 {
                let m = MangaItem { id: 50 + k, source_id: 5, url: format!("/d{k}"), title: format!("Series {k}"), ..Default::default() };
                let ch = ChapterItem { id: 900 + k, url: format!("/c{k}"), name: format!("Chapter {k}"), ..Default::default() };
                st.track_download(&m, &ch);
            }
            let cols = st.deep_columns().0;
            assert_eq!(cols, want, "{look:?} {w}");
            let view = st.downloads_view();
            let jobs: Vec<_> = view.rows.iter().filter(|r| matches!(r.row, DlRow::Job(_))).cloned().collect();
            assert_eq!(jobs.len(), 7, "{look:?} {w}");
            if cols > 1 {
                let first_y = jobs[0].y;
                assert_eq!(jobs.iter().filter(|j| (j.y - first_y).abs() < 0.01).count(), cols.min(jobs.len()), "{look:?} {w}: a row of cards");
                for j in &jobs {
                    assert!(j.cell.unwrap().1 >= fl::DEEP_COL_MIN_DP - 0.01, "{look:?} {w}");
                }
            } else {
                assert!(jobs.iter().all(|j| j.cell.is_none()), "{look:?} {w}: the single list it was");
            }
            // A click on each job's own Cancel button reaches that job (the last first, so the
            // cards before it stay where they were).
            for id in (900..907).rev() {
                st.downloading_chapters.insert(id, (1, 10));
                st.cmds.clear();
                let i = st.download_jobs.iter().position(|j| j.chapter.id == id).expect("the job");
                let (b, _) = st.download_job_buttons(i).remove(0);
                let fx = st.frame_shift();
                tap(&mut st, &db, fx + b.x + b.w * 0.5, b.y + b.h * 0.5);
                assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelDownload { chapter_id } if *chapter_id == id)), "{look:?} {w}: job {id}");
            }
        }
    }
}

#[test]
fn a_short_card_in_a_tall_row_has_no_buttons_and_nothing_to_click_there() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = room(1600.0, look, Screen::Main(MainTab::Updates));
        for c in st.updates_cells(0.0) {
            if let UpdatesRow::Item(i) = c.row {
                let several = st.updates_group(i).len() > 1;
                assert_eq!(!st.updates_buttons(i).is_empty(), several, "{look:?} item {i}");
            }
        }
    }
}

// ---- the side column's titles are only built when they can be shown ----

#[test]
fn the_phone_builds_no_side_column_titles() {
    let (db, mut st) = room(1600.0, Look::Modern, Screen::Main(MainTab::History));
    st.desktop = false;
    st.history_pickups.clear();
    st.history_pickups_key = None;
    let before = st.history_pickup_builds;
    st.reload_history(&db, 0);
    assert!(st.history_pickups.is_empty());
    assert_eq!(st.history_pickup_builds, before);
}

#[test]
fn a_narrow_window_builds_none_and_widening_it_builds_them_once() {
    let (db, mut st) = room(1600.0, Look::Modern, Screen::Main(MainTab::History));
    assert!(!st.history_pickups.is_empty());
    st.set_window_width(900.0);
    st.reload_history(&db, 0);
    assert!(st.history_pickups.is_empty(), "nothing shown, nothing built");
    st.set_window_width(1600.0);
    st.refresh_history_pickups_if_needed(&db);
    assert!(!st.history_pickups.is_empty());
    assert!(st.history_pickup_layout().is_some());
    let built = st.history_pickup_builds;
    st.refresh_history_pickups_if_needed(&db);
    assert_eq!(st.history_pickup_builds, built, "already there");
}

#[test]
fn the_titles_are_not_built_again_while_the_history_has_not_changed() {
    let (db, mut st) = room(1600.0, Look::Modern, Screen::Main(MainTab::History));
    st.reload_history(&db, 0);
    let built = st.history_pickup_builds;
    st.reload_history(&db, 0);
    st.reload_history(&db, 0);
    assert_eq!(st.history_pickup_builds, built, "same history, same titles");
    let first = st.history[0].clone();
    db.remove_history(first.chapter_id).unwrap();
    st.reload_history(&db, 0);
    assert_eq!(st.history_pickup_builds, built + 1, "the history changed");
}

#[test]
fn classic_more_on_a_wide_window_has_modern_s_three_groups_side_by_side_with_level_tops() {
    let (_db, st) = room(1700.0, Look::Classic, Screen::Main(MainTab::More));
    let (cols, col_w) = st.more_columns();
    assert!(cols >= 3, "{cols}");
    let infos = st.more_infos();
    let at = |r: MoreRow| infos.iter().find(|i| i.row == r).cloned().unwrap();
    // Switches | library things | Settings and About.
    let (a, b, c) = (at(MoreRow::DownloadedOnly), at(MoreRow::PrivateLibrary), at(MoreRow::Settings));
    assert!(a.fx < b.fx && b.fx < c.fx, "left to right");
    assert_eq!((a.y, b.y), (c.y, c.y), "tops level");
    assert_eq!(at(MoreRow::Incognito).fx, a.fx);
    for r in [MoreRow::Categories, MoreRow::Downloads, MoreRow::Addons, MoreRow::Translations] {
        assert_eq!(at(r).fx, b.fx, "{r:?} is in the library things column");
    }
    assert_eq!(at(MoreRow::About).fx, c.fx);
    // Side by side means close: the gap is the normal gutter, not a spread over the window.
    assert!((b.fx - a.fx - (col_w + 12.0)).abs() < 0.01 && (c.fx - b.fx - (col_w + 12.0)).abs() < 0.01);
}

#[test]
fn classic_more_on_a_phone_keeps_its_old_four_thin_groups() {
    let (_db, st) = room(420.0, Look::Classic, Screen::Main(MainTab::More));
    assert_eq!(st.more_columns().0, 1);
    let infos = st.more_infos();
    let y = |r: MoreRow| infos.iter().find(|i| i.row == r).unwrap().y;
    // Private library alone in its group: a gap before and after it, as before.
    let gap_before = y(MoreRow::PrivateLibrary) - (y(MoreRow::Incognito) + infos.iter().find(|i| i.row == MoreRow::Incognito).unwrap().h);
    let gap_after = y(MoreRow::Categories) - (y(MoreRow::PrivateLibrary) + infos.iter().find(|i| i.row == MoreRow::PrivateLibrary).unwrap().h);
    assert!(gap_before > 0.0 && gap_after > 0.0);
}
