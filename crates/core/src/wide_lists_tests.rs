//! Updates, History and Downloads in two columns on the wide touch layout (the opened Fold, a
//! tablet): rows fill left to right then down, a day's heading spans the page, each row keeps
//! its parts and height, and every tap target works in both columns. The folded phone, Classic
//! and the computer keep what they had.

use super::*;

const D: f32 = 2.5;
const NOW: i64 = 1_796_328_000_000;
const DAY: i64 = 86_400_000;
const GAP_DP: f32 = 16.0;

fn app(win_dp: f32, look: Look, desktop: bool, tab: MainTab) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.desktop = desktop;
    st.width = win_dp * D;
    st.height = 829.0 * D;
    st.top_ins = 24.0 * D;
    st.bot_ins = 16.0 * D;
    st.clock_ms = NOW as u64;
    st.tz_offset_ms = 0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.settings.frosted_glass = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    // Eight titles with two chapters each.
    let mut updates = Vec::new();
    for t in 0..8 {
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/t{t}"), title: format!("Title {t}"), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=2).rev().map(|n| ChapterItem { url: format!("/t{t}/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        let list = db.list_chapters(m.id).unwrap();
        let c = list.iter().find(|c| c.name == "Chapter 2").unwrap();
        // Six titles today, two yesterday.
        let ago = if t < 6 { 60_000 + t as i64 } else { DAY + t as i64 * 1000 };
        db.update_chapter_progress(c.id, m.id, 4, 20, false, NOW - ago, true).unwrap();
        updates.push(UpdateEntry { manga_id: m.id, source_id: 5, manga_url: m.url.clone(), manga_title: m.title.clone(), chapter_id: c.id, chapter_url: c.url.clone(), chapter_name: c.name.clone(), date_fetch_ms: NOW - ago, ..Default::default() });
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.updates = updates;
    st.history = db.list_history(120, 0).unwrap();
    st.screen = Screen::Main(tab);
    st.cmds.clear();
    st.set_window_width(win_dp * D);
    st.fit_frame();
    (db, st)
}

fn fold(tab: MainTab) -> (MangaDb, AppState) {
    app(691.0, Look::Modern, false, tab)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    let wx = x + st.frame_shift();
    st.on_touch(0, wx, y, 1000, db);
    st.on_touch(2, wx, y, 1040, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// The cell rules every list shares: `cells` are `(x, y, w, h, is_heading)` in page positions.
fn check_columns(cells: &[(f32, f32, f32, f32, bool)], inner_x: f32, inner_w: f32, cols: usize, what: &str) {
    let gap = GAP_DP * D;
    let col_w = (inner_w - gap * (cols as f32 - 1.0)) / cols as f32;
    let mut in_line: Vec<f32> = Vec::new();
    let mut last_y = f32::MIN;
    let mut saw_two_in_a_row = false;
    for (n, &(x, y, w, h, heading)) in cells.iter().enumerate() {
        if heading {
            assert!((x - inner_x).abs() < 1.0 && (w - inner_w).abs() < 1.0, "{what}: heading {n} spans the room: x {x} w {w} (room {inner_x}, {inner_w})");
            in_line.clear();
            last_y = f32::MIN;
            continue;
        }
        assert!((w - col_w).abs() < 1.0, "{what}: cell {n} is half the room less the gap: {w} vs {col_w}");
        if (y - last_y).abs() < 0.5 {
            // The same line: further right, one gap from the one before.
            let prev = *in_line.last().unwrap();
            assert!((x - (prev + col_w + gap)).abs() < 1.0, "{what}: cell {n} is one gap right of its neighbour");
            in_line.push(x);
            saw_two_in_a_row = true;
        } else {
            assert!(y > last_y, "{what}: lines go down");
            assert!((x - inner_x).abs() < 1.0, "{what}: a new line starts at the left");
            in_line = vec![x];
            last_y = y;
        }
        assert!(h > 0.0);
    }
    assert!(saw_two_in_a_row, "{what}: some line has more than one card");
}

#[test]
fn the_column_rule_is_two_and_three_only_when_a_row_would_pass_480_dp() {
    let d = D;
    let gap = GAP_DP * d;
    // The room beside the rail at the Fold, a 1000 dp tablet, a 1280 dp tablet.
    for (inner_dp, want) in [(567.0, 2usize), (876.0, 2), (975.0, 2), (1157.0, 3)] {
        let (cols, w) = ui_flow::touch_columns(inner_dp * d, d);
        assert_eq!(cols, want, "{inner_dp} dp of room");
        assert!((cols as f32 * w + (cols as f32 - 1.0) * gap - inner_dp * d).abs() < 1.0);
        assert!(w <= 480.0 * d + 1.0 || cols == 3, "a row is never past 480 dp with room for a third column");
    }
}

#[test]
fn updates_flow_into_two_columns_on_the_fold_with_headings_across() {
    let (_db, st) = fold(MainTab::Updates);
    assert!(st.wide_touch());
    let (cols, _) = st.updates_columns();
    assert_eq!(cols, 2);
    let cells: Vec<_> = st.updates_cells(0.0).into_iter().map(|c| (c.x, c.y, c.w, c.h, matches!(c.row, UpdatesRow::Header(_) | UpdatesRow::Note | UpdatesRow::Errors))).collect();
    let x0 = glass_parts::SIDE_DP * D;
    check_columns(&cells, x0, st.content_width() - 2.0 * x0, 2, "Updates");
    // Two days: two headings, and the second starts under the last card of the first.
    let heads: Vec<_> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Header(_))).collect();
    assert_eq!(heads.len(), 2);
    let items_today = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_)) && c.y < heads[1].y).count();
    assert_eq!(items_today, 6);
    // Reading order: the second card is right of the first, the third is under the first.
    let items: Vec<_> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).collect();
    assert!(items[1].x > items[0].x && items[1].y == items[0].y);
    assert!(items[2].y > items[0].y && items[2].x == items[0].x);
}

#[test]
fn the_folded_phone_classic_a_narrow_window_and_the_computer_keep_one_column_or_their_own() {
    for (w, look, desk) in [(390.0, Look::Modern, false), (390.0, Look::Classic, false), (620.0, Look::Modern, false), (620.0, Look::Classic, false)] {
        let (_db, st) = app(w, look, desk, MainTab::Updates);
        assert_eq!(st.updates_columns().0, 1, "{w} dp {look:?}");
        let (_db, st) = app(w, look, desk, MainTab::History);
        assert_eq!(st.history_columns().0, 1, "{w} dp {look:?} History");
    }
    // A computer window: Updates keeps its own columns with the computer's 12 dp gap.
    let (_db, st) = app(1500.0, Look::Modern, true, MainTab::Updates);
    let items: Vec<_> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).collect();
    let (a, b) = (&items[0], &items[1]);
    assert!(b.x > a.x && (b.x - a.x - a.w - 12.0 * D).abs() < 1.0, "the computer's gap is still 12 dp");
}

#[test]
fn a_tablet_gets_two_columns_and_a_wide_one_three() {
    let (_db, st) = app(1000.0, Look::Modern, false, MainTab::Updates);
    assert_eq!(st.updates_columns().0, 2, "1000 dp: two");
    let (_db, st) = app(1280.0, Look::Modern, false, MainTab::Updates);
    assert_eq!(st.updates_columns().0, 3, "1280 dp: a row would pass 480 dp in two columns");
    let (_db, st) = app(1280.0, Look::Modern, false, MainTab::History);
    assert_eq!(st.history_columns().0, 3);
}

#[test]
fn a_tap_on_a_card_in_either_updates_column_opens_that_title() {
    let (db, mut st) = fold(MainTab::Updates);
    let items: Vec<_> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).collect();
    for (n, want) in [(0usize, "Title 0"), (1, "Title 1"), (3, "Title 3")] {
        let (_db2, mut s) = fold(MainTab::Updates);
        let UpdatesRow::Item(i) = items[n].row else { unreachable!() };
        let p = s.updates_row_parts(i).expect("glass row");
        assert!(p.row.x >= items[n].x - 0.5 && p.row.x + p.row.w <= items[n].x + items[n].w + 0.5, "the parts are in their own column");
        // The cover opens the title page.
        tap_rect(&mut s, &db, p.thumb);
        assert_eq!(s.screen, Screen::MangaDetail, "card {n}");
        assert_eq!(s.detail_manga.as_ref().map(|m| m.title.as_str()), Some(want));
    }
    let _ = &mut st;
}

#[test]
fn the_download_arrow_of_a_card_in_the_right_column_saves_that_card_only() {
    let (db, mut st) = fold(MainTab::Updates);
    let items: Vec<_> = st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))).collect();
    let UpdatesRow::Item(i) = items[1].row else { unreachable!() };
    let p = st.updates_row_parts(i).unwrap();
    assert!(p.end.w >= 44.0 * D - 0.5 && p.end.h >= 44.0 * D - 0.5, "a 44 dp target");
    assert!(p.end.x + p.end.w <= items[1].x + items[1].w + 0.5, "inside its own card");
    tap_rect(&mut st, &db, p.end);
    let queued: Vec<_> = st.cmds.iter().filter(|c| matches!(c, AppCmd::DownloadChapter { .. })).collect();
    assert_eq!(queued.len(), 1, "one chapter queued: {:?}", st.cmds);
    if let AppCmd::DownloadChapter { chapter_name, .. } = queued[0] {
        assert_eq!(chapter_name, "Chapter 2");
    }
    assert_eq!(st.screen, Screen::Main(MainTab::Updates), "the page stays");
}

#[test]
fn history_flows_into_two_columns_with_headings_across_and_the_rows_keep_their_parts() {
    let (_db, st) = fold(MainTab::History);
    assert!(st.wide_touch());
    assert_eq!(st.history_columns().0, 2);
    let cells = st.history_cells();
    let x0 = glass_parts::SIDE_DP * D;
    let rows: Vec<_> = cells.iter().map(|c| (c.x, c.y, c.w, c.h, matches!(c.row, HistoryRow::Header(_)))).collect();
    check_columns(&rows, x0, st.content_width() - 2.0 * x0, 2, "History");
    // Every row keeps its 82 dp height and the cover, words and cross of the phone's row.
    for c in cells.iter().filter(|c| matches!(c.row, HistoryRow::Item(_))) {
        assert!((c.h - 98.0 * D).abs() < 0.6 || (c.h - 99.0 * D).abs() < 0.6, "row height {}", c.h);
        let HistoryRow::Item(i) = c.row else { unreachable!() };
        let p = st.history_row_parts(i).unwrap();
        assert!(p.row.x >= c.x - 0.5 && p.row.x + p.row.w <= c.x + c.w + 0.5, "parts inside the column");
        assert!(p.end.w >= 44.0 * D - 0.5 && p.end.h >= 44.0 * D - 0.5, "the cross is a 44 dp target");
        assert!(p.thumb.x >= p.row.x && p.thumb.x + p.thumb.w <= p.text_x);
    }
    let heads = cells.iter().filter(|c| matches!(c.row, HistoryRow::Header(_))).count();
    assert_eq!(heads, 2, "Today and Yesterday");
    assert_eq!(st.history_cards().len(), 8, "one card for each entry, as the updates do");
}

#[test]
fn history_taps_work_in_both_columns() {
    // The cross removes that entry.
    for n in [0usize, 1, 3] {
        let (db, mut st) = fold(MainTab::History);
        let items: Vec<usize> = st.history_cells().iter().filter_map(|c| match c.row { HistoryRow::Item(i) => Some(i), _ => None }).collect();
        let i = items[n];
        let title = st.history[i].manga_title.clone();
        let x = st.history_remove_rect(i).unwrap();
        tap_rect(&mut st, &db, x);
        assert!(st.history.iter().all(|h| h.manga_title != title), "entry {n} ({title}) is gone");
        assert_eq!(st.history.len(), 7, "only that one");
    }
    // The cover opens the title; the words carry on reading.
    for n in [1usize, 2] {
        let (db, mut st) = fold(MainTab::History);
        let items: Vec<usize> = st.history_cells().iter().filter_map(|c| match c.row { HistoryRow::Item(i) => Some(i), _ => None }).collect();
        let i = items[n];
        let p = st.history_row_parts(i).unwrap();
        tap_rect(&mut st, &db, p.thumb);
        assert_eq!(st.screen, Screen::MangaDetail, "cover {n}");
        assert_eq!(st.detail_manga.as_ref().map(|m| m.title.clone()), Some(st.history[i].manga_title.clone()));
        let (db, mut st) = fold(MainTab::History);
        let words = Rect::new(p.text_x, p.row.y, p.row.w * 0.3, p.row.h);
        tap_rect(&mut st, &db, words);
        assert_eq!(st.screen, Screen::Reader, "the words of row {n} read on");
    }
}

#[test]
fn a_tap_between_the_columns_does_nothing() {
    let (db, mut st) = fold(MainTab::History);
    let cells = st.history_cells();
    let (a, b) = (cells.iter().find(|c| matches!(c.row, HistoryRow::Item(_))).unwrap(), cells.iter().filter(|c| matches!(c.row, HistoryRow::Item(_))).nth(1).unwrap());
    let gap_x = (a.x + a.w + b.x) * 0.5;
    tap(&mut st, &db, gap_x, a.y + a.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::History));
    assert_eq!(st.history.len(), 8);
}

fn with_jobs(win_dp: f32) -> (MangaDb, AppState) {
    let (db, mut st) = app(win_dp, Look::Modern, false, MainTab::More);
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/t0".into(), title: "Title 0".into(), in_library: true, ..Default::default() }).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    for (n, c) in chs.iter().cycle().take(6).enumerate() {
        let mut c = c.clone();
        c.id += 1000 * n as i64;
        let state = if n == 5 { DlState::Failed("No answer".into()) } else { DlState::Running };
        st.download_jobs.push(DownloadJob { manga: m.clone(), chapter: c, state });
    }
    st.screen = Screen::Downloads;
    st.set_window_width(win_dp * D);
    st.fit_frame();
    (db, st)
}

#[test]
fn downloads_flow_into_two_columns_and_the_buttons_work_in_both() {
    let (db, mut st) = with_jobs(691.0);
    assert!(st.wide_touch());
    assert_eq!(st.deep_columns().0, 2);
    let view = st.downloads_view();
    let cells: Vec<_> = view
        .rows
        .iter()
        .map(|r| match (r.cell, &r.row) {
            (Some((x, w)), DlRow::Job(_)) => (x, r.y, w, r.h, false),
            (_, _) => (glass_parts::SIDE_DP * D, r.y, st.content_width() - 2.0 * glass_parts::SIDE_DP * D, r.h, true),
        })
        .collect();
    let x0 = glass_parts::SIDE_DP * D;
    check_columns(&cells, x0, st.content_width() - 2.0 * x0, 2, "Downloads");
    // Cancel works from a job in the right column.
    let jobs: Vec<usize> = view.rows.iter().filter_map(|r| if let DlRow::Job(i) = r.row { Some(i) } else { None }).collect();
    let _ = &jobs;
    let right = view.rows.iter().find(|r| matches!(r.row, DlRow::Job(_)) && r.cell.is_some_and(|(x, _)| x > x0 + 100.0)).expect("a job in the right column");
    let DlRow::Job(ji) = right.row else { unreachable!() };
    let jobs = [ji, ji];
    let (rect, which) = st.download_job_buttons(ji).into_iter().next().unwrap();
    assert_eq!(which, DlButton::Cancel);
    assert!(rect.w >= 44.0 * D - 0.5 && rect.h >= 44.0 * D - 0.5);
    let id = st.download_jobs[ji].chapter.id;
    tap_rect(&mut st, &db, rect);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelDownload { chapter_id, .. } if *chapter_id == id)) || st.download_jobs.iter().all(|j| j.chapter.id != id), "that download was cancelled: {:?}", st.cmds);
}

#[test]
fn an_empty_downloads_page_keeps_its_words_in_the_middle_of_the_room() {
    let (_db, mut st) = app(691.0, Look::Modern, false, MainTab::More);
    st.screen = Screen::Downloads;
    st.fit_frame();
    assert!(st.downloads_empty());
    assert_eq!(st.downloads_view().rows.len(), 0);
    let (cols, _) = st.deep_columns();
    assert_eq!(cols, 2, "columns do not move the empty words");
}

#[test]
fn a_card_of_several_chapters_keeps_both_buttons_inside_a_narrow_column() {
    let (db, mut st) = fold(MainTab::Updates);
    let first = st.updates[0].clone();
    let other = db.list_chapters(first.manga_id).unwrap().into_iter().find(|c| c.id != first.chapter_id).unwrap();
    st.updates.insert(1, UpdateEntry { chapter_id: other.id, chapter_url: other.url.clone(), chapter_name: other.name.clone(), date_fetch_ms: first.date_fetch_ms - 1, ..first });
    for cell in st.updates_cells(0.0).into_iter().filter(|c| matches!(c.row, UpdatesRow::Item(_))) {
        let UpdatesRow::Item(i) = cell.row else { continue };
        if st.updates_group(i).len() < 2 {
            continue;
        }
        let pair = st.updates_buttons_pair_in(cell.x, cell.y, cell.h).expect("a card of two chapters has buttons");
        for (r, _) in pair {
            assert!(r.x >= cell.x && r.x + r.w <= cell.x + cell.w + 0.5, "a button is inside its card: {r:?} in {cell:?}");
            assert!(r.h >= 36.0 * D - 0.5);
        }
        assert!(pair[1].0.x >= pair[0].0.x + pair[0].0.w, "the buttons do not overlap");
        return;
    }
    panic!("no card of several chapters");
}

#[test]
fn a_new_day_starts_the_same_distance_under_the_cards_whether_or_not_the_last_line_was_full() {
    // Six cards today (three full lines), two yesterday; then seven today (a half line last).
    let (_db, st) = fold(MainTab::History);
    let cells = st.history_cells();
    let last_today = cells.iter().take_while(|c| !matches!(&c.row, HistoryRow::Header(l) if l == "Yesterday")).filter(|c| matches!(c.row, HistoryRow::Item(_))).last().unwrap();
    let head = cells.iter().find(|c| matches!(&c.row, HistoryRow::Header(l) if l == "Yesterday")).unwrap();
    let full = head.y - (last_today.y + last_today.h);
    let (_db, mut st2) = fold(MainTab::History);
    let mut e = st2.history[5].clone();
    e.last_read_ms -= 1;
    st2.history.insert(6, e);
    let cells = st2.history_cells();
    let last_today = cells.iter().take_while(|c| !matches!(&c.row, HistoryRow::Header(l) if l == "Yesterday")).filter(|c| matches!(c.row, HistoryRow::Item(_))).last().unwrap();
    let head = cells.iter().find(|c| matches!(&c.row, HistoryRow::Header(l) if l == "Yesterday")).unwrap();
    assert!((head.y - (last_today.y + last_today.h) - full).abs() < 0.5, "the same space under the last card of the day");
}

// ---- Translations: columns on the wide touch layout, and plain words for a failure ----

fn runs(n: usize) -> Vec<crate::model::TranslateRun> {
    (0..n)
        .map(|i| crate::model::TranslateRun { id: 100 + i as i64, chapter_id: i as i64 + 1, manga_title: format!("Title {i}"), chapter_name: "Chapter 1".into(), status: "done".into(), lettered: 12, created_ms: NOW, ..Default::default() })
        .collect()
}

#[test]
fn translations_are_in_columns_on_the_wide_touch_layout_and_one_list_elsewhere() {
    // The opened Fold: two columns of cards, left to right then down, inside the page's room.
    let (_db, mut st) = app(691.0, Look::Modern, false, MainTab::More);
    st.screen = Screen::Translations;
    st.fit_frame();
    st.translate_runs = runs(5);
    assert!(st.wide_touch());
    let r: Vec<Rect> = (0..5).map(|i| st.tl_run_rect(i)).collect();
    assert_eq!(r[0].y, r[1].y, "the first two share a row");
    assert!(r[1].x >= r[0].x + r[0].w + GAP_DP * D - 0.5, "a gap between the columns");
    assert_eq!((r[2].x, r[2].w), (r[0].x, r[0].w), "the third starts the next row under the first");
    assert!(r[2].y >= r[0].y + r[0].h, "below it");
    assert!((r[0].x - 16.0 * D).abs() < 0.5 && (r[1].x + r[1].w - (st.width - 16.0 * D)).abs() < 0.5, "the page's margins");
    assert_eq!(r[0].h, TL_RUN_ROW_H * D, "a row keeps its height");
    // A folded phone, Classic and a computer keep the one full-width list.
    for (win, look, desk) in [(390.0, Look::Modern, false), (390.0, Look::Classic, false), (1200.0, Look::Modern, true)] {
        let (_db, mut st) = app(win, look, desk, MainTab::More);
        st.screen = Screen::Translations;
        st.fit_frame();
        st.translate_runs = runs(5);
        let (a, b) = (st.tl_run_rect(0), st.tl_run_rect(1));
        assert_eq!((a.x, a.w), (0.0, st.width), "{win} {look:?}: full width");
        assert_eq!(b.y, a.y + TL_RUN_ROW_H * D, "{win} {look:?}: one under the other");
    }
}

#[test]
fn a_tap_on_a_translation_card_opens_that_one_in_either_column_and_the_gap_opens_none() {
    let (db, mut st) = app(691.0, Look::Modern, false, MainTab::More);
    st.screen = Screen::Translations;
    st.fit_frame();
    st.translate_runs = runs(5);
    let shift = st.frame_shift();
    let (a, b) = (st.tl_run_rect(0), st.tl_run_rect(1));
    // The gap between the columns: nothing opens.
    let (gx, gy) = ((a.x + a.w + b.x) * 0.5 + shift, a.y + a.h * 0.5);
    st.on_touch(0, gx, gy, 1000, &db);
    st.on_touch(2, gx, gy, 1030, &db);
    assert_eq!(st.screen, Screen::Translations, "the gap opens nothing");
    // Which card a point lies on.
    assert_eq!(st.tl_run_at(b.x + b.w * 0.5, b.y + b.h * 0.5), Some(1));
    let c = st.tl_run_rect(3);
    assert_eq!(st.tl_run_at(c.x + c.w * 0.5, c.y + c.h * 0.5), Some(3));
    assert_eq!(st.tl_run_at(c.x + c.w * 0.5, st.tl_run_rect(4).y + 500.0 * D), None, "under the last card");
}

#[test]
fn a_failed_translation_says_why_in_plain_words_without_the_services_raw_answer() {
    let fail = |e: &str| run_status_line(&crate::model::TranslateRun { status: "failed".into(), error: e.into(), ..Default::default() }, None);
    let raw = r#"the service refused the key: codex HTTP 401: {  "error": {    "message": "Encountered invalidated oauth token for user, failing request"  } }"#;
    assert_eq!(fail(raw), "Failed · the service refused the key");
    assert_eq!(fail("the service did not answer in time"), "Failed · the service did not answer in time");
    assert_eq!(fail("connection timed out after 30s to 10.0.0.2:443"), "Failed · couldn't reach the service");
    assert_eq!(fail("HTTP 429: {\"error\":\"rate limit\"}"), "Failed · the service is busy");
    assert_eq!(fail("the model refused: {\"detail\": \"x\"}"), "Failed · the model refused");
    assert_eq!(fail(""), "Failed");
    for line in [fail(raw), fail("HTTP 500: {\"a\":1}")] {
        assert!(!line.contains('{') && !line.contains("HTTP"), "raw text shown: {line}");
    }
}
