//! More, Settings, Appearance and Downloads on the phone as the boards draw them: the rows
//! and their words, where each moved action lives now, the Theme taps, the glass words per
//! platform, and the Downloads sections with Clear unfinished, Retry all and the retry tap.
//! Taps are made on the same rectangles the drawing uses.

use super::*;
use glass_parts as gp;

const W: f32 = 1080.0;
const H: f32 = 2400.0;

fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.new_look_note_seen = true;
    st.screen = Screen::Main(MainTab::More);
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn tap_more_row(st: &mut AppState, db: &MangaDb, row: MoreRow) {
    let (y, h) = st.more_row_y(row);
    tap(st, db, st.width * 0.5, y + h * 0.5);
}

fn tap_hub_row(st: &mut AppState, db: &MangaDb, sec: SettingsSection) {
    let i = SettingsSection::HUB.iter().position(|s| *s == sec).unwrap();
    let y = st.header_bottom() - st.scroll_y + st.hub_row_top(i) + st.hub_row_h(i) * 0.5;
    tap(st, db, st.width * 0.5, y);
}

fn rows(st: &AppState) -> Vec<MoreRow> {
    st.more_infos().iter().map(|i| i.row).collect()
}

fn desc(st: &AppState, row: MoreRow) -> String {
    st.more_row_text(row).1.into_owned()
}

// ---- More ----

#[test]
fn more_has_the_boards_rows_in_the_boards_order_in_both_looks() {
    use MoreRow::*;
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = phone(look);
        assert_eq!(rows(&st), [DownloadedOnly, Incognito, PrivateLibrary, Categories, Downloads, Addons, Translations, Settings, About], "{look:?}");
        assert_eq!(st.more_row_text(Downloads).0, "Downloads");
        assert_eq!(st.more_row_text(Translations).0, "Translation queue");
        assert_eq!(st.more_row_text(PrivateLibrary).0, "Private library");
    }
}

#[test]
fn more_says_the_state_of_each_row_in_plain_words() {
    use MoreRow::*;
    let (_db, mut st) = phone(Look::Modern);
    assert_eq!(desc(&st, DownloadedOnly), "Hide titles with no downloads");
    assert_eq!(desc(&st, Incognito), "Reading isn't added to history");
    // Private library: Not set up, Locked, or Unlocked.
    assert_eq!(desc(&st, PrivateLibrary), "Not set up");
    st.private_vault_exists = true;
    assert_eq!(desc(&st, PrivateLibrary), "Locked");
    st.private_unlocked = true;
    assert_eq!(desc(&st, PrivateLibrary), "Unlocked");
    // Categories: the count.
    assert_eq!(desc(&st, Categories), "No categories yet");
    st.categories = (1..=4).map(|i| Category { id: i, name: format!("C{i}"), sort_order: i as i32 }).collect();
    assert_eq!(desc(&st, Categories), "4 categories");
    st.categories.truncate(1);
    assert_eq!(desc(&st, Categories), "1 category");
    // Downloads: the live state.
    assert_eq!(desc(&st, Downloads), "Nothing downloading");
    st.downloading_chapters.insert(1, (1, 10));
    st.downloading_chapters.insert(2, (3, 10));
    st.download_jobs.push(job(1, DlState::Running));
    st.download_jobs.push(job(2, DlState::Running));
    assert_eq!(desc(&st, Downloads), "2 downloading");
    // Translation queue: Nothing waiting, or how many are running.
    assert_eq!(desc(&st, Translations), "Nothing waiting");
    st.translating.insert(7, (1, 4));
    assert_eq!(desc(&st, Translations), "1 running");
    assert_eq!(desc(&st, About), "");
    assert_eq!(desc(&st, Settings), "");
}

#[test]
fn modern_more_stands_as_the_board_the_app_row_then_cards_twelve_apart() {
    use MoreRow::*;
    let (_db, st) = phone(Look::Modern);
    let (d, hb) = (st.density, st.header_bottom());
    let app = st.more_app_rect().expect("the app row");
    assert_eq!((app.y, app.h), (hb + 11.0 * d, 60.0 * d), "16 under the header's controls, one two-line row");
    assert_eq!((app.x, app.w), (16.0 * d, W - 32.0 * d));
    let top = |r: MoreRow| st.more_row_y(r).0;
    assert_eq!(top(DownloadedOnly), app.y + app.h + 12.0 * d);
    // Rows are 60 high and a card's rows touch; 12 between cards.
    let h = |r: MoreRow| st.more_row_y(r).1;
    assert_eq!(h(DownloadedOnly), 56.0 * d);
    assert_eq!(top(Incognito), top(DownloadedOnly) + 56.0 * d);
    assert_eq!(top(PrivateLibrary), top(Incognito) + 56.0 * d + 12.0 * d);
    assert_eq!(top(Settings), top(Translations) + 56.0 * d + 12.0 * d);
    // Settings and About have no second line: 56 high like the rest.
    assert_eq!(h(Settings), 56.0 * d);
    assert_eq!(h(About), 56.0 * d);
    let (_db, classic) = phone(Look::Classic);
    assert!(classic.more_app_rect().is_none(), "Classic keeps its centred name");
}

#[test]
fn the_app_row_has_the_library_count_and_does_nothing_when_tapped() {
    let (db, mut st) = phone(Look::Modern);
    st.library = vec![MangaItem::default(); 386];
    st.other_side_count = 2;
    assert_eq!(st.library_summary(), "386 manga and 2 anime in your library");
    let app = st.more_app_rect().unwrap();
    tap_rect(&mut st, &db, app);
    assert_eq!(st.screen, Screen::Main(MainTab::More));
}

#[test]
fn the_switch_rows_still_flip_their_settings() {
    let (db, mut st) = phone(Look::Modern);
    tap_more_row(&mut st, &db, MoreRow::DownloadedOnly);
    assert!(st.settings.downloaded_only);
    tap_more_row(&mut st, &db, MoreRow::Incognito);
    assert!(st.settings.incognito_mode);
    tap_more_row(&mut st, &db, MoreRow::Incognito);
    assert!(!st.settings.incognito_mode);
}

#[test]
fn every_more_row_still_opens_its_page() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look);
        for (row, want) in [(MoreRow::Categories, Screen::Categories), (MoreRow::Downloads, Screen::Downloads), (MoreRow::Addons, Screen::Addons), (MoreRow::Translations, Screen::Translations), (MoreRow::Settings, Screen::Settings), (MoreRow::About, Screen::SettingsSub(SettingsSection::About))] {
            st.screen = Screen::Main(MainTab::More);
            tap_more_row(&mut st, &db, row);
            assert_eq!(st.screen, want, "{row:?} in {look:?}");
        }
    }
}

// ---- where the two rows that left More went ----

#[test]
fn data_and_storage_is_a_settings_page_and_move_library_is_in_it() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = phone(look);
        tap_more_row(&mut st, &db, MoreRow::Settings);
        assert_eq!(st.screen, Screen::Settings);
        tap_hub_row(&mut st, &db, SettingsSection::DataStorage);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::DataStorage), "{look:?}");
        let idx = st.data_move_row();
        let r = st.settings_row_rect(SettingsSection::DataStorage, idx);
        tap_rect(&mut st, &db, r);
        assert_eq!(st.screen, Screen::MigrateList, "Move library to another source opens from Data and storage in {look:?}");
        // The sources list is reachable and Back goes to Data and storage.
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::DataStorage));
    }
}

#[test]
fn the_move_library_row_has_its_words() {
    let (_db, st) = phone(Look::Modern);
    assert_eq!(st.data_storage_row_text(st.data_move_row()), ("Move library to another source", "Switch titles to another site"));
}

// ---- the Settings hub ----

#[test]
fn the_settings_hub_has_the_boards_rows_with_data_and_storage_sixty_high() {
    let (_db, mut st) = phone(Look::Modern);
    st.screen = Screen::Settings;
    let d = st.density;
    assert_eq!(SettingsSection::HUB[5], SettingsSection::DataStorage);
    assert_eq!(SettingsSection::HUB.len(), 7);
    let want = [
        (SettingsSection::Appearance, "Look, theme, glass, library layout"),
        (SettingsSection::Library, "Sorting, update checks, categories"),
        (SettingsSection::Reader, "Reading mode, keep screen on"),
        (SettingsSection::Player, "Video quality, skipping, subtitles"),
        (SettingsSection::Browse, "Extension lists, 18+ sites, language"),
        (SettingsSection::DataStorage, "Back up, restore, free up space"),
        (SettingsSection::Translation, "Your own translation service"),
    ];
    for (i, (sec, words)) in want.iter().enumerate() {
        assert_eq!(SettingsSection::HUB[i], *sec);
        assert_eq!(sec.subtitle_for(false), *words);
        assert_eq!(st.hub_row_h(i), 56.0 * d, "rows are 56 high");
    }
    assert_eq!(st.hub_row_top(0), 11.0 * d, "16 under the header's controls");
}

#[test]
fn settings_pages_have_sixty_high_rows_in_one_card_under_the_header() {
    let (_db, mut st) = phone(Look::Modern);
    let d = st.density;
    st.screen = Screen::SettingsSub(SettingsSection::Reader);
    let (r0, r1) = (st.settings_row_rect(SettingsSection::Reader, 0), st.settings_row_rect(SettingsSection::Reader, 1));
    assert_eq!(r0.y, st.header_bottom() + 11.0 * d);
    assert_eq!((r0.h, r1.y - r0.y), (56.0 * d, 56.0 * d));
    let card = st.card_row_rect(r0);
    assert_eq!((card.x, card.w), (16.0 * d, W - 32.0 * d), "the card is 16 in from each side");
    let (_db, mut c) = phone(Look::Classic);
    c.screen = Screen::SettingsSub(SettingsSection::Reader);
    let (c0, c1) = (c.settings_row_rect(SettingsSection::Reader, 0), c.settings_row_rect(SettingsSection::Reader, 1));
    assert_eq!((c0.y, c1.y - c0.y), (c.header_bottom(), 68.0 * d), "Classic keeps its 68");
}

#[test]
fn the_settings_pages_show_the_tab_bar_with_more_lit() {
    let (_db, mut st) = phone(Look::Modern);
    for s in [Screen::Settings, Screen::SettingsSub(SettingsSection::Appearance), Screen::SettingsSub(SettingsSection::Reader), Screen::Downloads] {
        st.screen = s.clone();
        assert_eq!(st.bar_tab(), Some(MainTab::More), "{s:?}");
        assert!(st.floating_bar());
    }
    let (_db, mut c) = phone(Look::Classic);
    c.screen = Screen::Settings;
    assert_eq!(c.bar_tab(), None, "Classic keeps its pages without the bar");
}

#[test]
fn a_tab_in_the_bar_on_settings_goes_to_that_tab() {
    let (db, mut st) = phone(Look::Modern);
    st.push_screen(Screen::Settings);
    let bar = st.nav_bar_rect();
    let col = gp::bar_column(bar, 1, 5, st.density);
    tap(&mut st, &db, col.x + col.w * 0.5, col.y + col.h * 0.5);
    assert_eq!(st.screen, Screen::Main(MainTab::Updates));
}

// ---- Appearance ----

fn appearance(look: Look, desktop: bool) -> (MangaDb, AppState) {
    let (db, mut st) = phone(look);
    st.desktop = desktop;
    if desktop {
        st.width = 1280.0;
        st.density = 1.0;
        st.top_ins = 0.0;
    }
    st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
    (db, st)
}

#[test]
fn appearance_stands_where_the_board_has_it() {
    let (_db, st) = appearance(Look::Modern, false);
    let (d, hb) = (st.density, st.header_bottom());
    let [classic, modern] = st.look_card_rects();
    assert_eq!(classic.y, hb + 43.0 * d, "label Look, then the cards");
    assert_eq!(classic.h, 172.0 * d);
    assert_eq!((classic.x, modern.x - classic.x - classic.w), (16.0 * d, 12.0 * d));
    assert_eq!(modern.x + modern.w, W - 16.0 * d);
    let seg = st.theme_option_rects();
    assert_eq!(seg[0].y, hb + (43.0 + 172.0 + 28.0 + 26.0 + 6.0) * d, "label Theme 28 under the cards, then the track");
    assert_eq!(seg[0].h, 36.0 * d);
    let f = st.frosted_row_rect();
    assert_eq!(f.y, hb + (43.0 + 172.0 + 28.0 + 26.0 + 6.0 + 36.0 + 12.0) * d);
}

#[test]
fn the_theme_taps_pick_dark_light_and_system() {
    let (db, mut st) = appearance(Look::Modern, false);
    st.settings.theme_mode = ThemeMode::System;
    let [dark, light, system] = st.theme_option_rects();
    tap_rect(&mut st, &db, dark);
    assert_eq!(st.settings.theme_mode, ThemeMode::Dark);
    tap_rect(&mut st, &db, light);
    assert_eq!(st.settings.theme_mode, ThemeMode::Light);
    assert_eq!(db.load_settings().theme_mode, ThemeMode::Light, "saved");
    tap_rect(&mut st, &db, system);
    assert_eq!(st.settings.theme_mode, ThemeMode::System);
}

#[test]
fn the_look_cards_pick_the_look_and_the_frosted_row_flips_the_glass() {
    let (db, mut st) = appearance(Look::Modern, false);
    let [classic, modern] = st.look_card_rects();
    tap_rect(&mut st, &db, classic);
    assert_eq!(st.settings.look, Look::Classic);
    let [_, modern2] = st.look_card_rects();
    tap_rect(&mut st, &db, modern2);
    assert_eq!(st.settings.look, Look::Modern);
    let _ = modern;
    let before = st.settings.frosted_glass;
    let f = st.frosted_row_rect();
    tap_rect(&mut st, &db, f);
    assert_eq!(st.settings.frosted_glass, !before);
    assert!(st.settings.glass_chosen);
}

#[test]
fn the_glass_words_are_honest_for_each_platform() {
    let (_db, phone_st) = appearance(Look::Modern, false);
    let words = phone_st.glass_text();
    assert!(words.starts_with("Bars blur what scrolls under them"), "{words}");
    assert!(words.contains("older phone") && words.contains("slow"), "older phones can turn it off if it feels slow: {words}");
    assert!(phone_st.frosted_row_two(), "that is two lines, so the row is marked two-line");
    assert_eq!(phone_st.frosted_row_rect().h, gp::row_min_dp(2) * phone_st.density);
    let (_db, desk) = appearance(Look::Modern, true);
    let words = desk.glass_text();
    assert!(words.ends_with("the side panel stays tinted"), "{words}");
    assert!(!words.to_lowercase().contains("phone"));
    assert!(!desk.frosted_row_two());
}

#[test]
fn the_library_rows_follow_the_board_and_still_change_their_settings() {
    let (db, mut st) = appearance(Look::Modern, false);
    st.height = 3600.0; // tall enough that the rows are above the bar
    let d = st.density;
    let first = st.settings_row_rect(SettingsSection::Appearance, 0);
    let third = st.settings_row_rect(SettingsSection::Appearance, 2);
    assert_eq!((first.h, third.h), (56.0 * d, 56.0 * d), "Display and Columns have a second line; Unread badges has none; both rows are 56");
    assert_eq!(st.appearance_row_words(0), ("Display", "Compact grid".to_string()));
    assert_eq!(st.appearance_row_words(1), ("Columns", "3".to_string()));
    st.settings.show_unread_badges = true;
    tap_rect(&mut st, &db, third);
    assert!(!st.settings.show_unread_badges);
    let before = st.settings.library_columns;
    let second = st.settings_row_rect(SettingsSection::Appearance, 1);
    tap_rect(&mut st, &db, second);
    assert!(st.choice_menu.is_some(), "Columns opens its short list, as before");
    assert_eq!(st.settings.library_columns, before);
}

// ---- Downloads ----

fn job(n: i64, state: DlState) -> DownloadJob {
    DownloadJob {
        manga: MangaItem { id: n, source_id: 1, url: format!("/m{n}"), title: format!("Title {n}"), ..Default::default() },
        chapter: ChapterItem { id: n, url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() },
        state,
    }
}

/// Two downloading (one with pages known), one waiting, two that did not finish, one done.
fn downloads(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = phone(look);
    st.sources = vec![SourceInfo { id: 1, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.download_jobs = vec![
        job(1, DlState::Running),
        job(2, DlState::Running),
        job(3, DlState::Running),
        job(4, DlState::Failed("The site didn't answer".into())),
        job(5, DlState::Failed("Out of space".into())),
        job(6, DlState::Finished),
    ];
    st.downloading_chapters.insert(1, (14, 22));
    st.downloading_chapters.insert(2, (4, 24));
    st.downloading_chapters.insert(3, (0, 0));
    st.push_screen(Screen::Downloads);
    (db, st)
}

fn kinds(st: &AppState) -> Vec<String> {
    st.downloads_layout()
        .into_iter()
        .map(|(_, _, r)| match r {
            DlRow::Note => "note".to_string(),
            DlRow::Header(h) => h.to_string(),
            DlRow::Job(i) => format!("job {}", st.download_jobs[i].chapter.id),
        })
        .collect()
}

#[test]
fn downloads_groups_now_then_didnt_finish_then_waiting_and_hides_what_is_done() {
    for look in [Look::Modern, Look::Classic] {
        let (_db, st) = downloads(look);
        let want: Vec<&str> = if look == Look::Modern {
            vec!["note", "Now", "job 1", "job 2", "Didn't finish", "job 4", "job 5", "Waiting", "job 3"]
        } else {
            vec!["Now", "job 1", "job 2", "Didn't finish", "job 4", "job 5", "Waiting", "job 3"]
        };
        assert_eq!(kinds(&st), want, "{look:?}");
    }
}

#[test]
fn empty_sections_are_hidden_and_nothing_queued_shows_the_empty_state() {
    let (_db, mut st) = downloads(Look::Modern);
    st.download_jobs.retain(|j| matches!(j.state, DlState::Failed(_)));
    assert_eq!(kinds(&st), ["note", "Didn't finish", "job 4", "job 5"]);
    assert!(!st.downloads_empty());
    st.download_jobs.clear();
    assert!(st.downloads_empty());
    assert!(st.downloads_layout().is_empty());
    st.download_jobs.push(job(9, DlState::Finished));
    assert!(st.downloads_empty(), "finished ones are not queued");
    assert_eq!(st.downloads_empty_words(), ("Nothing downloading", "Chapters you download show up here"));
}

#[test]
fn the_note_line_counts_what_is_going_on() {
    let (_db, mut st) = downloads(Look::Modern);
    assert_eq!(st.downloads_note(), "2 downloading · 1 waiting");
    st.download_jobs.retain(|j| j.chapter.id != 3);
    assert_eq!(st.downloads_note(), "2 downloading");
    st.download_jobs.retain(|j| !matches!(j.state, DlState::Running));
    assert_eq!(st.downloads_note(), "Nothing downloading");
}

#[test]
fn a_didnt_finish_row_has_its_reason_on_two_lines_and_a_red_retry_in_the_end_box() {
    let (_db, st) = downloads(Look::Modern);
    let i = st.download_jobs.iter().position(|j| j.chapter.id == 4).unwrap();
    assert!(st.download_job_two_line(i));
    assert_eq!(st.download_job_desc(i), "Chapter 4 · The site didn't answer");
    let p = st.download_job_parts(i).unwrap();
    assert_eq!(p.row.h, 98.0 * st.density);
    let (retry, kind) = st.download_job_buttons(i)[0];
    assert_eq!(kind, DlButton::Retry);
    assert_eq!(retry, p.end, "the retry glyph is the end box");
    assert_eq!((retry.w, retry.h), (44.0 * st.density, 44.0 * st.density));
    let now = st.download_jobs.iter().position(|j| j.chapter.id == 1).unwrap();
    assert!(!st.download_job_two_line(now));
    assert_eq!(st.download_job_desc(now), "Chapter 1 · 14 of 22 pages");
    assert_eq!(st.download_job_buttons(now)[0].1, DlButton::Cancel);
    let wait = st.download_jobs.iter().position(|j| j.chapter.id == 3).unwrap();
    assert_eq!(st.download_job_desc(wait), "Chapter 3 · Waiting");
}

#[test]
fn the_retry_tap_sends_that_download_again_and_nothing_else() {
    let (db, mut st) = downloads(Look::Modern);
    let i = st.download_jobs.iter().position(|j| j.chapter.id == 4).unwrap();
    st.cmds.clear();
    let r = st.download_job_buttons(i)[0].0;
    tap_rect(&mut st, &db, r);
    let sent: Vec<&str> = st.cmds.iter().filter_map(|c| if let AppCmd::DownloadChapter { chapter_url, .. } = c { Some(chapter_url.as_str()) } else { None }).collect();
    assert_eq!(sent, ["/c4"]);
    let again = st.download_jobs.iter().find(|j| j.chapter.id == 4).unwrap();
    assert!(matches!(again.state, DlState::Running), "back in the queue");
    // Tapping the words of a row that did not finish also tries again.
    let j = st.download_jobs.iter().position(|j| j.chapter.id == 5).unwrap();
    st.cmds.clear();
    let p = st.download_job_parts(j).unwrap();
    tap(&mut st, &db, p.text_x + 10.0, p.row.y + p.row.h * 0.5);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { chapter_url, .. } if chapter_url == "/c5")));
}

#[test]
fn retry_all_sends_every_unfinished_download_again() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = downloads(look);
        st.cmds.clear();
        let (_, retry_all) = st.downloads_header_actions().expect("on the Didn't finish header");
        tap_rect(&mut st, &db, retry_all);
        let mut sent: Vec<String> = st.cmds.iter().filter_map(|c| if let AppCmd::DownloadChapter { chapter_url, .. } = c { Some(chapter_url.clone()) } else { None }).collect();
        sent.sort();
        assert_eq!(sent, ["/c4", "/c5"], "{look:?}");
        assert!(!st.download_jobs.iter().any(|j| matches!(j.state, DlState::Failed(_))));
    }
}

#[test]
fn clear_unfinished_takes_the_unfinished_ones_off_the_page_and_touches_nothing_else() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = downloads(look);
        st.cmds.clear();
        let (clear, _) = st.downloads_header_actions().unwrap();
        tap_rect(&mut st, &db, clear);
        assert!(!kinds(&st).contains(&"Didn't finish".to_string()), "{look:?}");
        assert_eq!(st.download_jobs.iter().filter(|j| j.state == DlState::Running).count(), 3);
        assert!(st.cmds.is_empty(), "nothing is sent or cancelled");
        assert!(st.downloads_header_actions().is_none());
    }
}

#[test]
fn the_header_actions_sit_on_the_right_of_the_header_and_apart() {
    let (_db, st) = downloads(Look::Modern);
    let (clear, retry) = st.downloads_header_actions().unwrap();
    let d = st.density;
    assert!(clear.x + clear.w <= retry.x + 0.01, "apart");
    assert!(retry.x + retry.w <= W);
    assert!(clear.h >= 44.0 * d && retry.h >= 44.0 * d, "a roomy touch target");
    let (hy, _, _) = st.downloads_layout().into_iter().find(|(_, _, r)| *r == DlRow::Header("Didn't finish")).unwrap();
    assert!(clear.y <= hy + 9.0 * d && clear.y + clear.h >= hy + 9.0 * d, "on the label's line: {clear:?} {hy}");
}

#[test]
fn cancel_stops_a_downloading_row_and_a_tap_on_its_words_opens_the_title() {
    let (db, mut st) = downloads(Look::Modern);
    let i = st.download_jobs.iter().position(|j| j.chapter.id == 2).unwrap();
    st.cmds.clear();
    let cancel = st.download_job_buttons(i)[0].0;
    assert_eq!(st.download_job_buttons(i)[0].1, DlButton::Cancel);
    tap_rect(&mut st, &db, cancel);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::CancelDownload { .. })));
    let j = st.download_jobs.iter().position(|j| j.chapter.id == 1).unwrap();
    let p = st.download_job_parts(j).unwrap();
    tap(&mut st, &db, p.text_x + 10.0, p.row.y + p.row.h * 0.5);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn downloads_rows_are_laid_out_once_and_progress_does_not_rebuild_them() {
    let (_db, mut st) = downloads(Look::Modern);
    let a = st.downloads_view();
    assert!(std::rc::Rc::ptr_eq(&a, &st.downloads_view()));
    st.on_chapter_download_progress(1, 15, 22);
    assert!(std::rc::Rc::ptr_eq(&a, &st.downloads_view()), "more pages of the same chapter change no row");
    // A waiting download that starts moves into Now: that is a change.
    st.on_chapter_download_progress(3, 1, 9);
    assert!(!std::rc::Rc::ptr_eq(&a, &st.downloads_view()));
}

#[test]
fn the_progress_bar_is_the_share_of_pages_done() {
    let (_db, st) = downloads(Look::Modern);
    let i = st.download_jobs.iter().position(|j| j.chapter.id == 1).unwrap();
    let share = st.download_job_progress(i).unwrap();
    assert!((share - 14.0 / 22.0).abs() < 1e-6);
    let w = st.download_jobs.iter().position(|j| j.chapter.id == 3).unwrap();
    assert!(st.download_job_progress(w).is_none());
}

#[test]
fn downloads_scroll_stops_above_the_bar_with_room() {
    let (_db, mut st) = downloads(Look::Modern);
    for n in 20..60 {
        st.download_jobs.push(job(n, DlState::Running));
    }
    let d = st.density;
    let end = st.downloads_view().total_h;
    let view = st.page_bottom() - st.header_bottom();
    assert_eq!(st.downloads_max_scroll(), (end + 16.0 * d - view).max(0.0));
}

// ---- carried in from the title page ----

#[test]
fn an_author_called_unknown_is_not_shown() {
    use crate::ui::shown_author;
    assert_eq!(shown_author("Unknown"), "");
    assert_eq!(shown_author("unknown"), "");
    assert_eq!(shown_author("  UNKNOWN "), "");
    assert_eq!(shown_author(""), "");
    assert_eq!(shown_author(" Kanehito Yamada "), "Kanehito Yamada");
    assert_eq!(shown_author("Unknown Artist"), "Unknown Artist");
}

#[test]
fn a_status_the_site_never_gave_leaves_just_the_site() {
    let m = MangaItem { status: 0, ..Default::default() };
    assert_eq!(m.status_line("AniZone", " · "), "AniZone");
    let m = MangaItem { status: 1, ..Default::default() };
    assert_eq!(m.status_line("AniZone", " · "), "Ongoing · AniZone");
    assert_eq!(m.status_line("AniZone", "  ·  "), "Ongoing  ·  AniZone");
}

#[test]
fn a_scanlator_called_unknown_is_not_shown() {
    assert_eq!(shown_scanlator("Unknown"), "");
    assert_eq!(shown_scanlator("unknown"), "");
    assert_eq!(shown_scanlator("  UNKNOWN "), "");
    assert_eq!(shown_scanlator("Unknown Scans"), "Unknown Scans");
}

#[test]
fn the_selection_header_has_the_same_top_as_every_other_opened_page() {
    let (db, mut st) = phone(Look::Modern);
    let m = db.upsert_manga(&MangaItem { source_id: 1, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=3).map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.open_manga_detail(m, &db);
    st.settings.select_tip_seen = true;
    let opened_top = st.header_rects().lead.unwrap().y;
    st.select_all_chapters();
    assert!(st.selecting_chapters());
    let (close, all) = st.selection_header_rects();
    assert_eq!(close.y, opened_top, "Close where Back is");
    assert_eq!(all.y, close.y, "Select all on the same line");
    // The same 5 dp under the status bar as the Back button of every other opened page.
    assert_eq!(all.y - st.top_ins, opened_top - st.top_ins);
}

// ---- Fix round 1: the per-frame Downloads path, and the Data and storage rows ----

fn big_queue(st: &mut AppState, n: i64) {
    for k in 0..n {
        let m = MangaItem { id: 1 + k % 7, source_id: 3, url: format!("/m{}", k % 7), title: format!("Title {}", k % 7), thumbnail_url: format!("https://x/{}.jpg", k % 7), ..Default::default() };
        let ch = ChapterItem { id: 1000 + k, name: format!("Chapter {k}"), url: format!("/c{k}"), ..Default::default() };
        let state = if k % 5 == 0 { DlState::Failed("The site didn't answer".into()) } else { DlState::Running };
        st.download_jobs.push(DownloadJob { manga: m, chapter: ch, state });
        if k % 3 == 0 {
            st.downloading_chapters.insert(1000 + k, (1, 20));
        }
    }
}

#[test]
fn the_downloads_frame_path_builds_the_view_once_and_holds_the_cover_keys() {
    let (_db, mut st) = phone(Look::Modern);
    st.height = 3600.0;
    st.screen = Screen::Downloads;
    big_queue(&mut st, 300);
    let first = st.downloads_view();
    let builds = st.dl_builds.get();
    assert!(builds >= 1);
    for _ in 0..50 {
        let v = st.downloads_view();
        for at in &v.rows {
            if let DlRow::Job(i) = at.row {
                let p = st.download_job_parts_at(at).expect("a glass row");
                assert_eq!(Some(p), st.download_job_parts(i), "the frame's rects are the tap's rects");
                assert_eq!(v.cover_keys.get(&i).map(String::as_str), Some(st.download_jobs[i].manga.cover_key().as_str()));
            }
        }
        let _ = (st.downloads_header_actions(), st.downloads_max_scroll());
    }
    assert_eq!(st.dl_builds.get(), builds, "fifty frames over three hundred jobs rebuilt nothing");
    assert_eq!(first.rows.len(), st.downloads_view().rows.len());
    // A download moving along is not a change to the page's lines.
    st.downloading_chapters.insert(1000 + 3, (9, 20));
    let _ = st.downloads_view();
    assert_eq!(st.dl_builds.get(), builds);
    // A change in the queue is.
    st.download_ended(1001, None);
    let _ = st.downloads_view();
    assert_eq!(st.dl_builds.get(), builds + 1);
}

#[test]
fn data_rows_are_one_list_with_a_place_each() {
    let all = DataRow::ALL;
    for (i, r) in all.iter().enumerate() {
        assert_eq!(r.index(), i, "{r:?}");
        assert_eq!(DataRow::from_index(i), Some(*r));
    }
    assert_eq!(DataRow::from_index(all.len()), None);
    assert_eq!(st_move_index(), DataRow::MoveLibrary.index());
    let destructive: Vec<DataRow> = all.iter().copied().filter(|r| r.is_destructive()).collect();
    assert_eq!(destructive, vec![DataRow::ClearCovers, DataRow::ClearHistory, DataRow::ClearDownloads, DataRow::ClearPrivate]);
}

fn st_move_index() -> usize {
    phone(Look::Modern).1.data_move_row()
}

#[test]
fn each_destructive_data_row_reaches_its_own_action_and_nothing_else() {
    for look in [Look::Modern, Look::Classic] {
        for row in DataRow::ALL.iter().copied().filter(|r| r.is_destructive()) {
            let (db, mut st) = phone(look);
            st.height = 3600.0;
            st.push_screen(Screen::SettingsSub(SettingsSection::DataStorage));
            st.cmds.clear();
            let r = st.settings_row_rect(SettingsSection::DataStorage, row.index());
            tap_rect(&mut st, &db, r);
            let cmds = st.cmds.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>();
            let msg = st.toast_msg.clone();
            let ctx = format!("{look:?} {row:?}: toast {msg:?}, sent {cmds:?}");
            assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::DataStorage), "{ctx}");
            match row {
                DataRow::ClearCovers => {
                    assert_eq!(cmds, vec!["ClearCoverCache".to_string()], "{ctx}");
                    assert_eq!(msg, "Cover cache cleared", "{ctx}");
                }
                DataRow::ClearHistory => {
                    assert!(cmds.is_empty(), "{ctx}");
                    assert_eq!(msg, "History is already empty", "{ctx}");
                }
                DataRow::ClearDownloads => {
                    assert!(cmds.is_empty(), "the first tap only asks: {ctx}");
                    assert!(msg.contains("CLEAR again to delete every downloaded chapter"), "{ctx}");
                }
                DataRow::ClearPrivate => {
                    assert!(cmds.is_empty(), "{ctx}");
                    assert_eq!(msg, "Private Library is already empty", "{ctx}");
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn reduce_motion_is_a_card_under_frosted_glass_and_a_tap_flips_it_and_keeps_it() {
    let (db, mut st) = appearance(Look::Modern, false);
    let d = st.density;
    let (f, r) = (st.frosted_row_rect(), st.reduce_row_rect());
    assert_eq!(r.y, f.y + f.h + 12.0 * d, "12 dp under Frosted glass, as that is under Theme");
    assert_eq!((r.x, r.w, r.h), (f.x, f.w, f.h));
    let geom = st.appearance_geom();
    assert_eq!(geom.library_label_y, (r.y - st.header_bottom() + st.scroll_y) + r.h + 28.0 * d, "the Library label moved down by the new card");
    assert!(!st.reduced_motion());
    tap_rect(&mut st, &db, r);
    assert!(st.reduced_motion() && st.settings.reduce_chosen);
    assert!(db.load_settings().reduce_motion, "kept");
    tap_rect(&mut st, &db, r);
    assert!(!st.reduced_motion());
    // Once the switch has been used by hand the note says only what it does.
    let words = st.reduce_motion_text();
    assert!(!words.contains("Follows"), "{words}");
    let (_db, fresh) = appearance(Look::Modern, false);
    let words = fresh.reduce_motion_text();
    assert!(words.contains("Follows your phone") && !words.to_lowercase().contains("computer"), "{words}");
    let (_db, desk) = appearance(Look::Modern, true);
    assert!(desk.reduce_motion_text().contains("this computer"));
}

#[test]
fn the_reduce_motion_switch_shows_what_is_in_force_even_when_the_device_decides() {
    let (_db, mut st) = appearance(Look::Modern, false);
    st.set_system_reduced(true);
    assert!(st.reduced_motion(), "the row's switch is drawn from this");
    assert!(!st.settings.reduce_chosen);
}

#[test]
fn classics_appearance_subtitle_names_only_what_its_page_has() {
    let classic = SettingsSection::Appearance.subtitle_in(Look::Classic, false);
    assert!(!classic.to_lowercase().contains("glass"), "{classic}");
    assert_eq!(SettingsSection::Appearance.subtitle_in(Look::Modern, false), "Look, theme, glass, library layout");
    for sec in SettingsSection::HUB {
        if sec != SettingsSection::Appearance {
            assert_eq!(sec.subtitle_in(Look::Classic, false), sec.subtitle_in(Look::Modern, false));
        }
    }
}
