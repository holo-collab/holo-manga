//! The add-on's small settings page, the notice shown once, and what removing it does.

use super::*;
use crate::addons::*;
use super::glass_parts as gp;

fn device(desktop: bool, look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if desktop { 1.0 } else { 2.0 });
    st.desktop = desktop;
    st.width = if desktop { 1280.0 } else { 780.0 };
    st.height = if desktop { 733.0 } else { 1688.0 };
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.media_kind = MediaKind::Anime;
    st.on_sources_loaded(vec![SourceInfo { id: 11, name: "AnimeOne".into(), lang: "en".into(), kind: 1, ..Default::default() }]);
    st.cmds.clear();
    (db, st)
}

fn with_addon(desktop: bool, look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = device(desktop, look);
    st.on_torrentio_present(true);
    st.cmds.clear();
    (db, st)
}

fn sent(st: &AppState) -> Vec<(u64, u64, bool, String)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::TorrentioSettings { store_limit_bytes, up_limit_bps, mobile_data, torrentio_base } => Some((*store_limit_bytes, *up_limit_bps, *mobile_data, torrentio_base.clone())),
            _ => None,
        })
        .collect()
}

fn row_of(st: &AppState, title: &str) -> usize {
    st.settings_rows(SettingsSection::Torrentio).iter().position(|r| r.0 == title).unwrap_or_else(|| panic!("no row {title}: {:?}", st.settings_rows(SettingsSection::Torrentio)))
}

#[test]
fn the_settings_open_from_the_addon_row_only() {
    for look in [Look::Modern, Look::Classic] {
        // Not downloaded: the row offers Download, there is no page and no way to open one.
        let (db, mut st) = device(false, look);
        assert_eq!(st.addon_rows().iter().find(|r| r.addon == Addon::Torrentio).unwrap().buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [AddonButton::Download]);
        assert!(!st.open_torrentio_settings());
        assert!(!matches!(st.screen, Screen::SettingsSub(SettingsSection::Torrentio)));
        assert!(st.settings_rows(SettingsSection::Torrentio).is_empty());
        // Downloaded: the row has Settings (Delete is behind its dots), and Settings opens the page.
        st.on_torrentio_present(true);
        st.open_addons();
        let row = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap();
        assert_eq!(row.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [AddonButton::Settings], "{look:?}");
        assert!(row.more.is_some(), "{look:?}: Delete is behind the three dots");
        let (r, _) = row.buttons[0];
        st.addons_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Torrentio), "{look:?}");
        assert!(!st.settings_rows(SettingsSection::Torrentio).is_empty());
        // It is nowhere else: not in the hub, not in any list of sections.
        assert!(!SettingsSection::HUB.contains(&SettingsSection::Torrentio));
        // The other add-ons' rows do not get a Settings button.
        let others: Vec<_> = st.addon_rows().into_iter().filter(|r| r.addon != Addon::Torrentio).flat_map(|r| r.buttons.into_iter().map(|b| b.1)).collect();
        assert!(!others.contains(&AddonButton::Settings));
    }
}

#[test]
fn mobile_data_shows_on_phones_only() {
    let (_, phone) = with_addon(false, Look::Modern);
    let (_, computer) = with_addon(true, Look::Modern);
    let titles = |st: &AppState| st.settings_rows(SettingsSection::Torrentio).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert!(titles(&phone).contains(&"Use mobile data".to_string()), "{:?}", titles(&phone));
    assert!(!titles(&computer).contains(&"Use mobile data".to_string()), "{:?}", titles(&computer));
    assert_eq!(titles(&phone).len(), titles(&computer).len() + 1);
}

#[test]
fn the_defaults_are_five_on_a_phone_and_twenty_on_a_computer() {
    let (_, phone) = with_addon(false, Look::Modern);
    let (_, computer) = with_addon(true, Look::Modern);
    assert_eq!(phone.torrentio_store_gb(), 5);
    assert_eq!(computer.torrentio_store_gb(), 20);
    assert_eq!(phone.settings.torrentio_up_kbps, 500);
    assert!(!phone.settings.torrentio_mobile_data);
    assert_eq!(phone.choice_options(Choice::TorrentioStore).0, ["2 GB", "5 GB", "10 GB", "20 GB", "50 GB"]);
    assert_eq!(phone.choice_options(Choice::TorrentioStore).1, 1);
    assert_eq!(computer.choice_options(Choice::TorrentioStore).1, 3);
    assert_eq!(phone.choice_options(Choice::TorrentioUpload).0, ["100 KB/s", "500 KB/s", "1000 KB/s", "5000 KB/s", "No limit"]);
    assert_eq!(phone.choice_options(Choice::TorrentioUpload).1, 1);
}

#[test]
fn a_changed_limit_is_sent_to_the_addon() {
    let (db, mut st) = with_addon(false, Look::Modern);
    // The rows open their lists.
    let store = row_of(&st, "Video storage");
    assert_eq!(st.setting_choice_at(SettingsSection::Torrentio, store), Some(Choice::TorrentioStore));
    st.apply_choice(Choice::TorrentioStore, 2, &db);
    assert_eq!(sent(&st), [(10_000_000_000, 500_000, false, String::new())]);
    st.cmds.clear();
    st.apply_choice(Choice::TorrentioUpload, 4, &db);
    assert_eq!(sent(&st), [(10_000_000_000, 0, false, String::new())], "No limit is an explicit zero");
    st.cmds.clear();
    st.apply_choice(Choice::TorrentioUpload, 0, &db);
    assert_eq!(sent(&st), [(10_000_000_000, 100_000, false, String::new())]);
    st.cmds.clear();
    // The switch.
    let m = row_of(&st, "Use mobile data");
    st.settings_row_tap(SettingsSection::Torrentio, m, &db);
    assert_eq!(sent(&st), [(10_000_000_000, 100_000, true, String::new())]);
    // Kept across a restart.
    let again = db.load_settings();
    assert_eq!((again.torrentio_store_gb, again.torrentio_up_kbps, again.torrentio_mobile_data), (10, 100, true));
    // A computer sends its own default when nothing was chosen.
    let (_, mut pc) = device(true, Look::Modern);
    pc.on_torrentio_present(true);
    assert_eq!(sent(&pc), [(20_000_000_000, 500_000, false, String::new())], "the add-on is told what the app shows as soon as it is here");
}

#[test]
fn a_pasted_link_is_checked_and_sent() {
    let (db, mut st) = with_addon(true, Look::Modern);
    let link = row_of(&st, "Torrentio link");
    st.settings_row_tap(SettingsSection::Torrentio, link, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_TORRENTIO_LINK, .. })), "{:?}", st.cmds);
    st.cmds.clear();
    // Another site's link is refused and nothing changes or is sent.
    st.on_prompt_result(PROMPT_TORRENTIO_LINK, "https://example.com/qualityfilter=4k/manifest.json".into(), &db);
    assert!(sent(&st).is_empty());
    assert!(st.settings.torrentio_link.is_empty());
    assert!(st.active_toast().unwrap().contains("not a link from Torrentio"));
    // Torrentio's own, in either form.
    st.on_prompt_result(PROMPT_TORRENTIO_LINK, " stremio://torrentio.strem.fun/qualityfilter=4k/manifest.json ".into(), &db);
    assert_eq!(sent(&st).last().unwrap().3, "stremio://torrentio.strem.fun/qualityfilter=4k/manifest.json");
    assert_eq!(db.load_settings().torrentio_link, "stremio://torrentio.strem.fun/qualityfilter=4k/manifest.json");
    // An empty answer puts the default back.
    st.cmds.clear();
    st.on_prompt_result(PROMPT_TORRENTIO_LINK, "  ".into(), &db);
    assert_eq!(sent(&st).last().unwrap().3, "");
    assert!(st.settings.torrentio_link.is_empty());
}

#[test]
fn the_notice_shows_once_on_first_open_of_an_addon_source() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = with_addon(false, look);
        // Another source never shows it.
        st.open_source(st.sources.iter().find(|s| s.id == 11).unwrap().clone());
        assert!(!st.torrentio_notice);
        st.screen = Screen::Main(MainTab::Browse);
        let src = torrentio_sources().remove(0);
        st.open_source(src.clone());
        assert!(st.torrentio_notice, "{look:?}");
        let (kind, _) = st.modal_shape().unwrap();
        assert_eq!(kind, ModalKind::Notice);
        assert_eq!(TORRENTIO_NOTICE_TITLE, "Playing from torrents");
        assert_eq!(
            TORRENTIO_NOTICE_TEXT,
            "Videos come from other people's devices, and while you watch, yours shares the parts it has with them. Others can see your internet address while you watch. What you may download depends on where you live."
        );
        assert_eq!(TORRENTIO_NOTICE_OK, "OK");
        // A tap inside the box that is not the button leaves it up; the button closes it.
        let (b, ok) = st.torrentio_notice_rects().unwrap();
        st.handle_tap(b.x + 4.0, b.y + 4.0, 0, &db);
        assert!(st.torrentio_notice);
        st.handle_tap(ok.x + ok.w * 0.5, ok.y + ok.h * 0.5, 0, &db);
        assert!(!st.torrentio_notice);
        assert!(st.settings.torrentio_notice_seen);
        assert!(db.load_settings().torrentio_notice_seen, "kept, so it never comes back");
        // Never again: not on the next open, not by search.
        st.handle_back(&db);
        st.open_source(src.clone());
        assert!(!st.torrentio_notice);
        st.open_source_search(src, "frieren".into());
        assert!(!st.torrentio_notice);
    }
}

#[test]
fn the_notice_cannot_appear_without_the_addon() {
    let (_, mut st) = device(false, Look::Modern);
    st.open_source(torrentio_sources().remove(0));
    assert!(!st.torrentio_notice);
    assert!(st.modal_shape().is_none());
}

fn saved_title(db: &MangaDb, st: &mut AppState) -> MangaItem {
    let m = db
        .upsert_manga(&MangaItem { source_id: TORRENTIO_ANIME, url: "kitsu:1".into(), title: "Frieren".into(), kind: 1, in_library: true, ..Default::default() })
        .unwrap();
    db.save_settings(&st.settings).unwrap();
    st.load_from_db(db);
    m
}

#[test]
fn after_removal_saved_titles_stay_and_say_the_addon_is_needed() {
    let (db, mut st) = with_addon(false, Look::Modern);
    let m = saved_title(&db, &mut st);
    st.settings.torrentio_store_gb = 10;
    st.settings.torrentio_link = "https://torrentio.strem.fun/qualityfilter=4k".into();
    // The settings page is open when it is removed: the page goes.
    st.open_addons();
    assert!(st.open_torrentio_settings());
    st.on_addon_deleted(Addon::Torrentio);
    assert!(!st.torrentio_ready);
    assert!(st.sources.iter().all(|s| !is_torrentio_source(s.id)));
    assert_eq!(st.screen, Screen::Addons, "the page is gone, the Add-ons page stays");
    assert!(st.settings_rows(SettingsSection::Torrentio).is_empty());
    assert!(!st.open_torrentio_settings());
    // The settings go with it.
    assert_eq!(st.settings.torrentio_store_gb, 0);
    assert!(st.settings.torrentio_link.is_empty());
    // The title is still in the library.
    assert!(st.visible_library().iter().any(|t| t.title == "Frieren"));
    // Opening it asks nothing of the add-on and says what is needed, with a way to Add-ons.
    st.cmds.clear();
    st.screen = Screen::Main(MainTab::Library);
    st.open_manga_detail(m, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { .. } | AppCmd::FetchChapters { .. })), "{:?}", st.cmds);
    assert_eq!(st.active_toast(), Some("This title needs the Torrentio add-on. Get it in Add-ons."));
    assert_eq!(st.toast_action(), Some(ToastAction::Addons));
    assert!(!st.detail_loading);
    // The same title with the add-on back is asked as before.
    st.on_torrentio_present(true);
    st.cmds.clear();
    let m = st.detail_manga.clone().unwrap();
    st.open_manga_detail(m, &db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
}

#[test]
fn library_update_skips_addon_titles_while_it_is_missing() {
    let (db, mut st) = with_addon(false, Look::Modern);
    saved_title(&db, &mut st);
    st.on_addon_deleted(Addon::Torrentio);
    st.cmds.clear();
    let n = st.queue_library_sync();
    assert_eq!(n, 0);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })), "{:?}", st.cmds);
    assert!(st.update_errors.is_empty(), "no failure is counted");
    assert!(st.lib_sync.is_none());
}

#[test]
fn delete_question_says_the_store_goes_too() {
    let (_, text) = Addon::Torrentio.delete_question();
    assert!(text.contains("videos"), "{text}");
    assert!(text.contains("deleted"), "{text}");
    assert!(text.contains("library"), "{text}");
    // Both looks draw it through the same box; it fits its lines.
    let (_, mut st) = with_addon(false, Look::Classic);
    st.addon_ask_delete(Addon::Torrentio);
    assert!(st.addon_dialog_rects().is_some());
}

#[test]
fn removal_stops_the_notice_and_the_settings_page() {
    let (_, mut st) = with_addon(false, Look::Modern);
    st.open_source(torrentio_sources().remove(0));
    assert!(st.torrentio_notice);
    st.on_addon_deleted(Addon::Torrentio);
    assert!(!st.torrentio_notice);
}

/// The page is built from the shared rows: its first row starts where another settings page's
/// does, on the same left edge and width, and a one-line row is as high as theirs.
#[test]
fn the_page_measures_the_same_as_the_other_settings_pages() {
    for desktop in [false, true] {
        for look in [Look::Modern, Look::Classic] {
            let (_, mut st) = with_addon(desktop, look);
            let one_line = |st: &AppState, sec: SettingsSection| -> Vec<(usize, Rect)> {
                st.settings_rows(sec).iter().enumerate().filter(|(_, r)| r.1.len() <= 26).map(|(i, _)| (i, st.settings_row_rect(sec, i))).collect()
            };
            st.screen = Screen::SettingsSub(SettingsSection::Browse);
            let b0 = st.settings_row_rect(SettingsSection::Browse, 0);
            let browse = one_line(&st, SettingsSection::Browse);
            st.screen = Screen::SettingsSub(SettingsSection::Torrentio);
            let t0 = st.settings_row_rect(SettingsSection::Torrentio, 0);
            let tio = one_line(&st, SettingsSection::Torrentio);
            println!("MEASURE desktop={desktop} {look:?}: browse first ({:.1},{:.1},{:.1}) torrentio first ({:.1},{:.1},{:.1}); one-line rows browse {:?} torrentio {:?}", b0.x, b0.y, b0.w, t0.x, t0.y, t0.w, browse.first().map(|r| r.1.h), tio.first().map(|r| r.1.h));
            assert_eq!((t0.x, t0.y, t0.w), (b0.x, b0.y, b0.w), "{desktop} {look:?}");
            // A row is as high as the shared height for its lines of note (one with none, one with a line).
            for (sec, row) in [(SettingsSection::Browse, browse.first()), (SettingsSection::Torrentio, tio.first())] {
                if let Some((i, r)) = row {
                    let want = if st.settings_rows(sec)[*i].1.is_empty() { gp::ROW_MIN_ONE_DP } else { gp::ROW_MIN_TWO_DP };
                    assert_eq!(r.h, want * st.density, "{desktop} {look:?} {sec:?}: a row is as high as the other pages'");
                }
            }
        }
    }
}

#[test]
fn removing_the_addon_puts_its_settings_back_in_the_database_too() {
    let (db, mut st) = with_addon(false, Look::Modern);
    st.settings.torrentio_store_gb = 50;
    st.settings.torrentio_up_kbps = 0;
    st.settings.torrentio_mobile_data = true;
    st.settings.torrentio_link = "https://torrentio.strem.fun/qualityfilter=4k".into();
    db.save_settings(&st.settings).unwrap();
    assert_eq!(db.load_settings().torrentio_store_gb, 50);
    st.on_addon_deleted(Addon::Torrentio);
    // What the host does after every turn: keep what changed.
    st.save_settings_if_changed(&db);
    let kept = db.load_settings();
    assert_eq!((kept.torrentio_store_gb, kept.torrentio_up_kbps, kept.torrentio_mobile_data, kept.torrentio_link.as_str()), (0, 500, false, ""), "the database still holds the removed add-on's settings");
}

#[test]
fn a_title_from_the_addon_names_its_source_even_when_the_addon_is_missing() {
    use crate::addons::{TORRENTIO_ANIME, TORRENTIO_FILMS, TORRENTIO_SERIES};
    let (db, mut st) = with_addon(false, Look::Modern);
    let m = saved_title(&db, &mut st);
    st.on_addon_deleted(Addon::Torrentio);
    // The page's status line says which of the three it is, never "The site".
    for (id, name) in [(TORRENTIO_ANIME, "Anime"), (TORRENTIO_FILMS, "Films"), (TORRENTIO_SERIES, "Series")] {
        let mut t = m.clone();
        t.source_id = id;
        st.open_manga_detail(t, &db);
        let status = st.title_static().status.clone();
        assert!(status.contains(name) && !status.contains("The site"), "{id}: {status}");
        assert_eq!(st.source_display_name(id), name);
        // Where the page names the extension, it is Torrentio.
        assert_eq!(st.site_error(id, "boom".into()), "Needs Torrentio. Get it in Add-ons.");
    }
    // The error page's own words name the source too.
    let mut t = m.clone();
    t.source_id = TORRENTIO_FILMS;
    st.open_manga_detail(t, &db);
    st.detail_error = Some("boom".into());
    assert!(!st.title_error_words().unwrap().1.contains("The site"), "{:?}", st.title_error_words());
}

// ---- The add-on streams; it keeps no files: no download control anywhere for its titles ----

fn episodes_of(db: &MangaDb, st: &mut AppState, source: i64) -> MangaItem {
    let m = db.upsert_manga(&MangaItem { source_id: source, url: "kitsu:1".into(), title: "Frieren".into(), kind: 1, in_library: true, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=3).map(|i| ChapterItem { url: format!("series/kitsu:1:{i}"), name: format!("Episode {i}"), chapter_number: i as f32, ..Default::default() }).collect();
    db.sync_chapters(m.id, &chs, 1).unwrap();
    st.open_manga_detail(m.clone(), db);
    st.detail_loading = false;
    st.cmds.clear();
    m
}

#[test]
fn an_addon_title_shows_no_download_control_and_starts_no_download() {
    for desktop in [false, true] {
        for look in [Look::Modern, Look::Classic] {
            let (db, mut st) = with_addon(desktop, look);
            episodes_of(&db, &mut st, TORRENTIO_FILMS);
            let tag = format!("desktop={desktop} {look:?}");
            // Rows end in no arrow.
            let rows = st.title_rows();
            assert!(!rows.is_empty(), "{tag}");
            assert!(rows.iter().all(|c| st.chapter_end(c) == ChapterEnd::None), "{tag}");
            // The Download button is gone: In library takes its place, and a tap there opens no menu.
            let f = st.title_flow();
            assert_eq!(f.download.w, 0.0, "{tag}: {:?}", f.download);
            assert!(f.library.w > 0.0);
            st.open_title_menu(TitleMenu::Download);
            assert_ne!(st.title_menu, Some(TitleMenu::Download), "{tag}");
            // Picking rows offers no Download or Delete download.
            st.chapter_selection = Some(ChapterSelection { keep: true, ..Default::default() });
            let ch = st.title_rows()[0].clone();
            st.chapter_selection.as_mut().unwrap().ids.insert(ch.id);
            let acts = st.selection_actions();
            assert!(!acts.contains(&SelAction::Download) && !acts.contains(&SelAction::DeleteDownloads), "{tag}: {acts:?}");
            st.chapter_selection = None;
            // Every way in is shut: the row end, the sheet's lines, the batch, the queue.
            st.on_download_button(&ch, &db, 1_000);
            st.queue_chapter_download(&ch);
            st.queue_batch_download_unread(5);
            st.download_chapters(&st.title_rows());
            assert!(st.downloading_chapters.is_empty() && st.download_jobs.is_empty(), "{tag}");
            assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. } | AppCmd::DownloadEpisode { .. })), "{tag}: {:?}", st.cmds);
        }
    }
}

#[test]
fn another_source_keeps_all_its_download_controls() {
    let (db, mut st) = with_addon(false, Look::Modern);
    episodes_of(&db, &mut st, 11);
    let rows = st.title_rows();
    assert!(rows.iter().all(|c| st.chapter_end(c) == ChapterEnd::Download));
    assert!(st.title_flow().download.w > 0.0);
    assert!(st.title_action_buttons().iter().any(|(_, b)| *b == TitleButton::Download));
}

#[test]
fn an_update_row_of_an_addon_title_has_no_download_arrow_or_download_all() {
    let (db, mut st) = with_addon(false, Look::Modern);
    let m = episodes_of(&db, &mut st, TORRENTIO_ANIME);
    let chs = db.list_chapters(m.id).unwrap();
    let entry = |c: &ChapterItem| UpdateEntry { manga_id: m.id, source_id: m.source_id, manga_url: m.url.clone(), manga_title: m.title.clone(), chapter_id: c.id, chapter_url: c.url.clone(), chapter_name: c.name.clone(), date_fetch_ms: 1_000, ..Default::default() };
    st.updates = chs.iter().map(entry).collect();
    st.screen = Screen::Main(MainTab::Updates);
    assert_eq!(st.updates_end_glyph(0), UpdGlyph::None);
    assert!(st.updates_buttons(0).iter().all(|(_, b)| *b != UpdButton::Download), "{:?}", st.updates_buttons(0));
    st.cmds.clear();
    st.download_update_group(0, &db);
    assert!(st.downloading_chapters.is_empty() && st.download_jobs.is_empty());
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. } | AppCmd::DownloadEpisode { .. })), "{:?}", st.cmds);
}

// ---- Hardening wave: nothing secret on the screen, and a window-less update reads the disk ----

#[test]
fn the_pasted_link_shows_as_set_with_its_host_never_its_path() {
    let (db, mut st) = with_addon(true, Look::Modern);
    st.on_prompt_result(PROMPT_TORRENTIO_LINK, "https://torrentio.strem.fun/realdebrid=KEY123SECRET/qualityfilter=4k/manifest.json".into(), &db);
    let rows = st.torrentio_rows();
    let link = rows.iter().find(|r| r.0 == "Torrentio link").unwrap();
    assert!(!link.1.contains("KEY123SECRET") && !link.1.contains("realdebrid") && !link.1.contains("manifest"), "{:?}", link.1);
    assert!(link.1.contains("torrentio.strem.fun"), "{:?}", link.1);
    assert!(matches!(&link.2, SetRowKind::Value(v) if v == "Set"));
    // Every word of every row, in both looks of the page, is free of the secret.
    for row in st.settings_rows(SettingsSection::Torrentio) {
        assert!(!format!("{row:?}").contains("KEY123SECRET"), "{row:?}");
    }
    // The stremio form gives the same.
    st.on_prompt_result(PROMPT_TORRENTIO_LINK, "stremio://torrentio.strem.fun/realdebrid=KEY123SECRET/manifest.json".into(), &db);
    let rows = st.torrentio_rows();
    assert!(!rows.iter().any(|r| r.1.contains("KEY123SECRET")), "{rows:?}");
}

fn bg_dir(name: &str, with_file: bool) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("holo-bg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    if with_file {
        let t = d.join("addons").join("torrentio");
        std::fs::create_dir_all(&t).unwrap();
        std::fs::write(t.join(ANDROID_FILE), b"x").unwrap();
    }
    d
}

#[test]
fn a_library_update_with_no_window_decides_from_the_disk_whether_the_addon_is_there() {
    // The file is on the disk: an add-on title is asked for its episodes like any other.
    let (db, mut st) = device(false, Look::Modern);
    saved_title(&db, &mut st);
    let d = bg_dir("here", true);
    st.on_headless_start(&d);
    st.on_sources_loaded(vec![]);
    st.cmds.clear();
    let n = st.queue_library_sync();
    assert_eq!(n, 1);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id, .. } if *source_id == TORRENTIO_ANIME)), "{:?}", st.cmds);
    // Nothing on the disk: skipped quietly, as when it was removed.
    let (db, mut st) = device(false, Look::Modern);
    saved_title(&db, &mut st);
    st.on_headless_start(&bg_dir("gone", false));
    st.on_sources_loaded(vec![]);
    st.cmds.clear();
    assert_eq!(st.queue_library_sync(), 0);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
    assert!(st.update_errors.is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

/// The name the phone's file has is one name in two places; they must not drift apart.
#[test]
fn the_phones_file_name_is_the_one_the_kotlin_side_downloads() {
    let kt = include_str!("../../../android/app/src/sideload/java/dev/mangareader/app/TorrentioAddon.kt");
    assert!(kt.contains(&format!("\"{ANDROID_FILE}\"")), "TorrentioAddon.kt names another file than {ANDROID_FILE}");
}
