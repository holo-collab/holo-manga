//! The reader's settings list (one button instead of two chips) and the rule that every way
//! of turning a page agrees on which way the pages go.

use super::*;

/// A phone-sized reader on page 5 of 20, bars showing.
fn reader(mode: ReaderMode) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "M".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "/c".into(), name: "1".into(), ..Default::default() }], 1).unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    let list = (0..20).map(|i| PageInfo { index: i as i32, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c", list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = mode;
    r.current_page = 4;
    r.hud_visible = true;
    for i in 0..20 {
        r.page_sizes.insert(i, (836, 1200));
    }
    st.cmds.clear();
    (db, st)
}

fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}

fn mode(st: &AppState) -> ReaderMode {
    st.reader.as_ref().unwrap().mode
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32, now: u64) {
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn row_of(st: &AppState, what: SheetRow) -> Rect {
    st.reader_sheet_rows().into_iter().find(|(_, r)| *r == what).map(|(rect, _)| rect).expect("row shown")
}

fn tap_row(st: &mut AppState, db: &MangaDb, what: SheetRow, now: u64) {
    let r = row_of(st, what);
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5, now);
}

fn open_sheet(st: &mut AppState, db: &MangaDb) {
    let b = st.reader_settings_button();
    tap(st, db, b.x + b.w * 0.5, b.y + b.h * 0.5, 1000);
    assert!(st.reader_sheet_open, "the settings button opens the list");
}

#[test]
fn two_pages_read_right_to_left_everywhere() {
    assert!(ReaderMode::Rtl.reads_rtl());
    assert!(ReaderMode::DualPage.reads_rtl());
    assert!(!ReaderMode::Ltr.reads_rtl());
    assert!(!ReaderMode::Webtoon.reads_rtl());

    // Taps: the left edge goes forward, as the pages are laid out.
    let (db, mut st) = reader(ReaderMode::DualPage);
    st.reader.as_mut().unwrap().hud_visible = false;
    tap(&mut st, &db, 40.0, 1200.0, 1000);
    assert_eq!(page(&st), 6, "left edge goes forward two pages");
    tap(&mut st, &db, 1040.0, 1200.0, 2000);
    assert_eq!(page(&st), 4, "right edge goes back");

    // Arrow keys agree.
    st.reader_key(ReaderKey::Left, 3000, &db);
    assert_eq!(page(&st), 6);
    st.reader_key(ReaderKey::Right, 4000, &db);
    assert_eq!(page(&st), 4);

    // And so does the first-open guide.
    st.reader.as_mut().unwrap().hint = true;
    let labels: Vec<String> = st.reader_hint_zones().into_iter().map(|z| z.1).collect();
    assert_eq!(labels, ["Next page", "Menu", "Previous page"]);
}

#[test]
fn the_long_strip_is_called_that() {
    assert_eq!(ReaderMode::Webtoon.label(), "Long strip");
}

#[test]
fn one_settings_button_opens_a_list_of_every_reading_mode() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    open_sheet(&mut st, &db);
    let modes: Vec<ReaderMode> = st
        .reader_sheet_rows()
        .into_iter()
        .filter_map(|(_, r)| if let SheetRow::Mode(m) = r { Some(m) } else { None })
        .collect();
    assert_eq!(modes, [ReaderMode::Rtl, ReaderMode::Ltr, ReaderMode::Webtoon, ReaderMode::DualPage]);
    let rows: Vec<SheetRow> = st.reader_sheet_rows().into_iter().map(|(_, r)| r).collect();
    assert!(rows.contains(&SheetRow::GroupLayout) && rows.contains(&SheetRow::GroupDisplay));
    assert!(rows.contains(&SheetRow::Sharpen) && rows.contains(&SheetRow::KeepAwake));
    let mode = rows.iter().position(|r| matches!(r, SheetRow::Mode(_))).unwrap();
    assert!(rows[..mode].contains(&SheetRow::GroupLayout));
    assert!(rows[mode..].contains(&SheetRow::GroupDisplay));
    assert!(!rows.contains(&SheetRow::MakeDefault), "already the default");
}

#[test]
fn picking_a_mode_changes_this_series_and_keeps_the_page() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    open_sheet(&mut st, &db);
    tap_row(&mut st, &db, SheetRow::Mode(ReaderMode::Ltr), 2000);
    assert_eq!(mode(&st), ReaderMode::Ltr);
    assert_eq!(page(&st), 4, "same page");
    assert!(st.reader_sheet_open, "stays open to see the change");
    let id = st.reader.as_ref().unwrap().manga.id;
    assert_eq!(db.get_manga_by_id(id).unwrap().unwrap().reader_mode.as_deref(), Some("ltr"));
    assert_eq!(st.settings.default_reader_mode, ReaderMode::Rtl, "other series unchanged");
}

#[test]
fn use_for_every_series_sets_the_default() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    open_sheet(&mut st, &db);
    tap_row(&mut st, &db, SheetRow::Mode(ReaderMode::Webtoon), 2000);
    tap_row(&mut st, &db, SheetRow::MakeDefault, 3000);
    assert_eq!(st.settings.default_reader_mode, ReaderMode::Webtoon);
    assert_eq!(db.load_settings().default_reader_mode, ReaderMode::Webtoon);
    assert_eq!(st.toast_msg, "New series now open in Long strip");
    let rows: Vec<SheetRow> = st.reader_sheet_rows().into_iter().map(|(_, r)| r).collect();
    assert!(!rows.contains(&SheetRow::MakeDefault), "nothing left to set");
}

#[test]
fn all_reader_settings_opens_the_reader_section_and_back_returns_to_the_same_page() {
    let (db, mut st) = reader(ReaderMode::DualPage);
    open_sheet(&mut st, &db);
    assert!(st.reader_sheet_rows().iter().any(|(_, row)| *row == SheetRow::AllSettings));
    tap_row(&mut st, &db, SheetRow::AllSettings, 2000);

    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Reader));
    assert!(!st.reader_sheet_open);
    assert_eq!(page(&st), 4);
    assert_eq!(mode(&st), ReaderMode::DualPage);

    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Reader);
    assert_eq!(page(&st), 4);
    assert_eq!(mode(&st), ReaderMode::DualPage);
    assert!(!st.reader_sheet_open);
}

#[test]
fn sharpen_and_keep_screen_on_are_switches_in_the_list() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    st.settings.npu_upscale = false;
    st.settings.keep_screen_on = true;
    open_sheet(&mut st, &db);
    tap_row(&mut st, &db, SheetRow::Sharpen, 2000);
    assert!(st.settings.npu_upscale && db.load_settings().npu_upscale);
    assert!(!st.toast_msg.contains("XLSR") && !st.toast_msg.contains("NPU"), "plain words: {}", st.toast_msg);
    tap_row(&mut st, &db, SheetRow::KeepAwake, 3000);
    assert!(!st.settings.keep_screen_on && !db.load_settings().keep_screen_on);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetKeepScreenOn(false))), "applies at once");
}

#[test]
fn back_or_a_tap_outside_closes_the_list_without_turning_the_page() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    open_sheet(&mut st, &db);
    st.handle_back(&db);
    assert!(!st.reader_sheet_open);
    assert_eq!(st.screen, Screen::Reader, "still reading");
    open_sheet(&mut st, &db);
    let sheet = st.reader_sheet_rect();
    tap(&mut st, &db, 40.0, sheet.y - 300.0, 3000);
    assert!(!st.reader_sheet_open);
    assert_eq!(page(&st), 4);
}

#[test]
fn the_list_is_clickable_on_a_computer() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    st.desktop = true;
    let b = st.reader_settings_button();
    let spot = st.hover_spot_at(b.x + 4.0, b.y + 4.0).expect("settings button");
    assert_eq!(spot.tip, "Reader settings");
    open_sheet(&mut st, &db);
    let r = row_of(&st, SheetRow::Mode(ReaderMode::Ltr));
    assert!(st.hover_spot_at(r.x + 4.0, r.y + 4.0).is_some());
}

// ---- the list grows out of the settings button (E13) ----

fn settle(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

#[test]
fn the_reader_settings_grow_out_of_their_button_and_shrink_back() {
    let (db, mut st) = reader(ReaderMode::Rtl);
    st.settings.look = Look::Modern;
    st.settings.frosted_glass = true;
    let b = st.reader_settings_button();
    st.open_reader_settings();
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass panel in Modern with Frosted glass on");
    assert_eq!(v.panel, Some(PanelKind::ReaderSettings));
    assert_eq!(v.source, b, "it starts at the settings button");
    assert_eq!(v.rect, st.reader_sheet_rect());
    assert!(!v.dim, "a list from a button does not dim the page");
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [b.x, b.y, b.w, b.h]);
    settle(&mut st);
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h]);
    // A tap outside shrinks it back.
    tap(&mut st, &db, 4.0, 4.0, 5000);
    assert!(!st.reader_sheet_open);
    let g = st.pop_view().expect("drawn while it shrinks");
    assert_eq!(g.rect, v.rect);
    settle(&mut st);
    assert!(st.pop_view().is_none());
}

#[test]
fn a_platform_that_cannot_sharpen_has_no_sharpen_row_in_the_reading_list() {
    use super::Lacks;
    let (db, mut st) = reader(ReaderMode::Rtl);
    st.platform_lacks = vec![Lacks::PageSharpening];
    open_sheet(&mut st, &db);
    let rows: Vec<SheetRow> = st.reader_sheet_rows().into_iter().map(|(_, r)| r).collect();
    assert!(!rows.contains(&SheetRow::Sharpen) && rows.contains(&SheetRow::KeepAwake), "{rows:?}");
    // The display label still groups the remaining switch.
    assert!(rows.windows(2).any(|pair| pair == [SheetRow::GroupDisplay, SheetRow::KeepAwake]));
    // And the row listed still does what it says.
    let before = st.settings.keep_screen_on;
    tap_row(&mut st, &db, SheetRow::KeepAwake, 2000);
    assert_ne!(st.settings.keep_screen_on, before);
}

#[test]
fn save_page_image_row_emits_command_with_sanitized_name_and_handles_callbacks() {
    let (db, mut st) = reader(ReaderMode::Ltr);
    let r = st.reader.as_mut().unwrap();
    r.manga.title = "Frieren: Beyond / Journey?".into();
    r.chapters[0].name = "Ch. 12: *Test*".into();
    r.current_page = 4;

    open_sheet(&mut st, &db);
    assert!(st.reader_sheet_rows().iter().any(|(_, row)| *row == SheetRow::SavePage));
    tap_row(&mut st, &db, SheetRow::SavePage, 2000);
    assert!(!st.reader_sheet_open, "tapping Save page image closes the sheet");

    let saved = st.cmds.iter().find_map(|c| match c {
        AppCmd::SavePageImage { source_id, page_index, page_url, image_url, suggested_name, crop } => {
            Some((*source_id, *page_index, page_url.clone(), image_url.clone(), suggested_name.clone(), *crop))
        }
        _ => None,
    }).expect("SavePageImage command emitted");
    assert_eq!(saved.0, 9);
    assert_eq!(saved.1, 4);
    assert_eq!(saved.2, "/p4");
    assert_eq!(saved.3, "https://x/4.jpg");
    assert_eq!(saved.4, "Frieren_Beyond_Journey_Ch._12_Test_p005");
    assert_eq!(saved.5, None);
    assert!(!saved.4.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']));

    st.on_page_saved(Some("Photos"), None);
    assert_eq!(st.toast_msg, "Saved page to Photos");
    st.on_page_saved(None, None);
    assert_eq!(st.toast_msg, "Saved page image");
    st.on_page_saved(None, Some("disk full"));
    assert_eq!(st.toast_msg, "Couldn't save page: disk full");

    // Empty pages list hides the row and toasts cleanly if invoked directly.
    st.reader.as_mut().unwrap().pages.clear();
    st.cmds.clear();
    open_sheet(&mut st, &db);
    assert!(!st.reader_sheet_rows().iter().any(|(_, row)| *row == SheetRow::SavePage));
    st.save_current_reader_page();
    assert!(st.cmds.is_empty());
    assert_eq!(st.toast_msg, "No page to save");
}

#[test]
fn reader_crop_overlay_and_crop_image_bytes_work_end_to_end() {
    let (db, mut st) = reader(ReaderMode::Ltr);
    st.reader.as_mut().unwrap().page_sizes.insert(0, (1000, 1000));

    open_sheet(&mut st, &db);
    assert!(st.reader_sheet_rows().iter().any(|(_, row)| *row == SheetRow::CropPage));
    tap_row(&mut st, &db, SheetRow::CropPage, 2000);
    assert!(!st.reader_sheet_open);
    let c0 = st.reader_crop.clone().expect("crop overlay opened");
    assert!(c0.box_rect.w > 30.0 && c0.box_rect.h > 30.0);

    // Drag bottom-right corner inward and tap Save.
    let br_x = c0.box_rect.x + c0.box_rect.w;
    let br_y = c0.box_rect.y + c0.box_rect.h;
    st.on_touch(0, br_x, br_y, 2100, &db);
    st.on_touch(1, br_x - 40.0, br_y - 40.0, 2120, &db);
    st.on_touch(2, br_x - 40.0, br_y - 40.0, 2140, &db);
    let c1 = st.reader_crop.as_ref().unwrap();
    assert!(c1.box_rect.w < c0.box_rect.w - 30.0);

    let bar = st.reader_crop_bar();
    st.cmds.clear();
    st.on_touch(0, bar.save.x + 10.0, bar.save.y + 10.0, 2200, &db);
    st.on_touch(2, bar.save.x + 10.0, bar.save.y + 10.0, 2220, &db);
    assert!(st.reader_crop.is_none());

    let crop = st.cmds.iter().find_map(|c| match c {
        AppCmd::SavePageImage { suggested_name, crop: Some(rect), .. } => {
            assert!(suggested_name.ends_with("_crop"));
            Some(*rect)
        }
        _ => None,
    }).expect("SavePageImage with crop emitted");
    assert!(crop[0] >= 0.0 && crop[1] >= 0.0 && crop[2] > 0.05 && crop[3] > 0.05);

    // Verify `crop_image_bytes` crops a real PNG to exact pixel dimensions and preserves pixel values.
    let mut img = image::RgbaImage::new(200, 100);
    for y in 0..100 {
        for x in 0..200 {
            let color = if x >= 100 && y >= 50 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            img.put_pixel(x, y, image::Rgba(color));
        }
    }
    let mut raw = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).write_to(&mut raw, image::ImageFormat::Png).unwrap();
    let cropped_png = crate::local::crop_image_bytes(&raw.into_inner(), [0.5, 0.5, 0.5, 0.5]).unwrap();
    let decoded = image::load_from_memory(&cropped_png).unwrap().to_rgba8();
    assert_eq!((decoded.width(), decoded.height()), (100, 50));
    assert_eq!(decoded.get_pixel(50, 25).0, [255, 0, 0, 255]);
}
