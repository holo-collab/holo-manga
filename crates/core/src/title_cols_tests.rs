//! The title page's chapter list on a wide computer window: it flows into columns (each at
//! least 520 dp, at most 3, 12 apart), reading down then across, newest first. One column
//! below 1040 dp of room; narrow windows and the phone are unchanged.

use super::desk_room_tests::room;
use super::*;

const N: usize = 30;

/// A computer window `w` dp wide on a title with `N` chapters.
fn wide(w: f32, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = room(w, look, Screen::Main(MainTab::Library));
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/long".into(), title: "Long".into(), description: "A story.".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=N).rev().map(|n| ChapterItem { url: format!("/long/{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    st.height = 4000.0;
    (db, st)
}

fn tap_at(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn the_chapter_list_flows_into_columns_across_then_down() {
    for look in [Look::Modern] {
        // (window dp, columns)
        for (w, want) in [(900.0_f32, 1), (1280.0, 1), (1600.0, 1), (1800.0, 2), (2000.0, 2), (2300.0, 3), (2560.0, 3)] {
            let (_db, st) = wide(w, look);
            let tag = format!("{look:?} {w}");
            let cols = st.title_cols().0;
            assert_eq!(cols, want, "{tag}");
            let rects: Vec<Rect> = (0..N).map(|i| st.detail_row_rect(i).unwrap_or_else(|| panic!("{tag}: row {i}"))).collect();
            let d = st.density;
            // Reading down: the first column holds the newest chapters, then the next column goes on.
            let lines = N.div_ceil(cols);
            for i in 0..N {
                let (line, col) = (i % lines, i / lines);
                assert!((rects[i].y - rects[line].y).abs() < 0.01, "{tag}: row {i} on its line");
                assert!(rects[i].y >= rects[0].y - 0.01);
                if line > 0 {
                    assert!(rects[i].y > rects[i - 1].y + rects[i].h - 0.01, "{tag}: row {i} under row {}", i - 1);
                }
                if col > 0 {
                    assert!(rects[i].x > rects[i - lines].x, "{tag}: row {i} right of row {}", i - lines);
                }
                if cols > 1 {
                    assert!(rects[i].w / d >= 520.0 - 0.01, "{tag}: a column is at least 520 dp: {}", rects[i].w / d);
                }
            }
            assert!(cols <= 3, "{tag}");
            // No two rows overlap; columns are 12 apart (the card rects, Modern's frames aside).
            for i in 0..N {
                for j in i + 1..N {
                    let (a, b) = (rects[i], rects[j]);
                    let apart = a.x + a.w <= b.x + 0.01 || b.x + b.w <= a.x + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
                    assert!(apart, "{tag}: {i} overlaps {j}");
                }
            }
            if cols > 1 {
                assert!((rects[lines].x - (rects[0].x + rects[0].w) - 12.0 * d).abs() < 0.5, "{tag}: 12 dp between columns");
            }
        }
    }
}

#[test]
fn a_click_on_a_row_in_any_column_reaches_that_row() {
    for look in [Look::Modern] {
        let (_db, st) = wide(2560.0, look);
        assert_eq!(st.title_cols().0, 3);
        for i in 0..N {
            let r = st.detail_row_rect(i).unwrap();
            let fx = st.frame_shift();
            // detail_row_at takes page positions.
            assert_eq!(st.detail_row_at(r.x + r.w * 0.5, r.y + r.h * 0.5), Some(i), "{look:?} row {i} (shift {fx})");
        }
        // A point between two columns is no row.
        let lines = N.div_ceil(st.title_cols().0);
        let (a, b) = (st.detail_row_rect(0).unwrap(), st.detail_row_rect(lines).unwrap());
        let gap_x = (a.x + a.w + b.x) * 0.5;
        assert_eq!(st.detail_row_at(gap_x, a.y + a.h * 0.5), None, "{look:?}: the gap");
    }
}

#[test]
fn tapping_a_row_in_the_third_column_opens_that_chapter() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = wide(2560.0, look);
        let r = st.detail_row_rect(2).unwrap();
        // Well to the left of the row's end, so not on its download mark.
        let (x, y) = (st.frame_shift() + r.x + r.w * 0.3, r.y + r.h * 0.5);
        tap_at(&mut st, &db, x, y);
        assert_eq!(st.screen, Screen::Reader, "{look:?}");
        // Rows are in list order: row 2 is the third newest, Ch 28.
        assert_eq!(st.reader.as_ref().map(|r| r.chapters[r.chapter_idx].name.clone()), Some("Ch 28".into()), "{look:?}");
    }
}

#[test]
fn the_download_mark_at_a_rows_end_is_that_rows() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = wide(2560.0, look);
        let r = st.detail_row_rect(1).unwrap();
        let (x, y) = (st.frame_shift() + r.x + r.w - 20.0 * st.density, r.y + r.h * 0.5);
        tap_at(&mut st, &db, x, y);
        assert_ne!(st.screen, Screen::Reader, "{look:?}: the mark is not a reader tap");
        assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })) || !st.download_jobs.is_empty() || !st.downloading_chapters.is_empty(), "{look:?}: a download of Ch 29 began");
    }
}

#[test]
fn the_page_is_as_tall_as_its_lines() {
    for look in [Look::Modern] {
        let (_db, one) = wide(1280.0, look);
        let (_db2, three) = wide(2560.0, look);
        assert!(three.title_cols().0 == 3 && one.title_cols().0 == 1);
        // 30 rows in 3 columns is 10 lines: the list is a third as tall (the page's top parts differ little).
        let tall = |st: &AppState| {
            let a = st.detail_row_rect(0).unwrap();
            let z = st.detail_row_rect(N - 1).unwrap();
            z.y + z.h - a.y
        };
        let d1 = one.density;
        assert!((tall(&one) / d1 / 30.0 - tall(&three) / three.density / 10.0).abs() < 1.0, "{look:?}");
    }
}

#[test]
fn a_narrow_window_and_the_phone_keep_the_single_column_they_had() {
    // Under 900 dp there is no side panel: one column, the row as wide as the page.
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = wide(800.0, look);
        assert_eq!(st.title_cols().0, 1);
        let r0 = st.detail_row_rect(0).unwrap();
        let r1 = st.detail_row_rect(1).unwrap();
        assert!((r0.x - r1.x).abs() < 0.01 && (r1.y - r0.y - r0.h).abs() < 0.01);
    }
    // A phone (not a computer), unfolded or not.
    for (w, dens) in [(1080.0_f32, 3.0_f32), (2208.0, 3.0)] {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(dens);
        st.width = w;
        st.height = 2400.0;
        let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/p".into(), title: "P".into(), in_library: true, ..Default::default() }).unwrap();
        let chs: Vec<ChapterItem> = (1..=N).rev().map(|n| ChapterItem { url: format!("/p/{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() }).collect();
        db.sync_chapters(m.id, &chs, 100).unwrap();
        st.open_manga_detail(m, &db);
        st.detail_loading = false;
        assert_eq!(st.title_cols().0, 1, "phone {w}");
        let r0 = st.detail_row_rect(0).unwrap();
        let r5 = st.detail_row_rect(5).unwrap();
        assert!((r0.x - r5.x).abs() < 0.01 && (r5.y - r0.y - 5.0 * r0.h).abs() < 0.01, "phone {w}: one list");
    }
}

#[test]
fn the_description_stops_at_900_dp_but_the_chapters_use_the_room() {
    let (_db, mut st) = wide(2560.0, Look::Modern);
    st.detail_manga.as_mut().unwrap().description = "word ".repeat(400);
    let f = st.title_flow();
    let d = st.density;
    assert!(f.desc.unwrap().w <= 900.0 * d + 0.01);
    assert!(f.card.w > 1500.0 * d, "the chapters have the whole right part");
}


#[test]
fn the_two_buttons_give_every_word_the_room_it_needs() {
    let d = 1.5;
    for lw in [280.0_f32, 320.0, 360.0, 440.0] {
        for first in ["Add to library", "In library"] {
            let (a, b) = AppState::title_two_buttons(16.0 * d, 100.0, lw * d, 44.0 * d, first, "Download", d);
            for (r, label) in [(a, first), (b, "Download")] {
                assert!(r.w >= AppState::title_button_need(label, d) - 0.01, "{lw} {first}: {label} gets {} needs {}", r.w, AppState::title_button_need(label, d));
                assert!(r.x >= 16.0 * d - 0.01 && r.x + r.w <= (16.0 + lw) * d + 0.01, "{lw} {first}: inside the column");
            }
            let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{lw} {first}: no overlap");
        }
    }
    // The user's laptop: "Add to library" and "Download" do not both fit side by side, so they stack.
    let (a, b) = AppState::title_two_buttons(0.0, 0.0, 280.0, 44.0, "Add to library", "Download", 1.0);
    assert!(b.y > a.y, "stacked");
    // Short words stay side by side as equal halves where they fit.
    let (a, b) = AppState::title_two_buttons(0.0, 0.0, 440.0, 44.0, "In library", "Download", 1.0);
    assert!((a.w - b.w).abs() < 0.01 && a.y == b.y);
}

#[test]
fn the_title_pages_buttons_on_a_computer_are_never_cut() {
    for look in [Look::Modern] {
        let (_db, st) = wide(1700.0, look);
        let f = st.title_flow();
        let d = st.density;
        assert!(f.library.w >= AppState::title_button_need(st.title_library_label(), d) - 0.01);
        assert!(f.download.w >= AppState::title_button_need("Download", d) - 0.01);
        let apart = f.library.x + f.library.w <= f.download.x || f.download.x + f.download.w <= f.library.x || f.library.y + f.library.h <= f.download.y || f.download.y + f.download.h <= f.library.y;
        assert!(apart);
    }
}

#[test]
fn about_names_the_graphics_system_a_computer_really_uses() {
    let (_db, mut st) = wide(1600.0, Look::Modern);
    let renderer = |st: &AppState| st.settings_rows(SettingsSection::About).into_iter().find(|r| r.0 == "Renderer").unwrap().1;
    assert_eq!(renderer(&st), "Not known", "a computer never says OpenGL ES");
    st.graphics_name = "Vulkan".into();
    assert_eq!(renderer(&st), "Vulkan");
    let mut phone = AppState::new(3.0);
    phone.width = 1080.0;
    assert_eq!(renderer(&phone), "OpenGL ES 3.0", "the phone is unchanged");
    let rows = phone.settings_rows(SettingsSection::About);
    assert!(rows[..3].iter().all(|r| matches!(r.2, SetRowKind::Info)), "About info rows should not show disclosure chevrons");
}
