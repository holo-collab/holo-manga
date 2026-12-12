//! Anime support: titles, lists and the Manga / Anime switch.

use super::*;
use crate::model::MediaKind;

fn add_title(db: &MangaDb, source: i64, url: &str, kind: i32) -> MangaItem {
    let m = db
        .upsert_manga(&MangaItem { source_id: source, url: url.into(), title: url.into(), kind, ..Default::default() })
        .unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: format!("{url}/1"), name: "1".into(), chapter_number: 1.0, ..Default::default() }], 1)
        .unwrap();
    db.get_manga_by_id(m.id).unwrap().unwrap()
}

#[test]
fn old_database_rows_are_manga() {
    let path = std::env::temp_dir().join(format!("holo-kind-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE manga (id INTEGER PRIMARY KEY AUTOINCREMENT, source_id INTEGER NOT NULL, url TEXT NOT NULL,
             title TEXT NOT NULL, author TEXT NOT NULL DEFAULT '', artist TEXT NOT NULL DEFAULT '',
             description TEXT NOT NULL DEFAULT '', genre TEXT NOT NULL DEFAULT '', status INTEGER NOT NULL DEFAULT 0,
             thumbnail_url TEXT NOT NULL DEFAULT '', in_library INTEGER NOT NULL DEFAULT 0,
             category_id INTEGER NOT NULL DEFAULT 0, reader_mode TEXT, last_updated INTEGER NOT NULL DEFAULT 0,
             UNIQUE(source_id, url));
             INSERT INTO manga (source_id, url, title, in_library) VALUES (5, '/old', 'Old', 1);",
        )
        .unwrap();
    }
    let db = MangaDb::open(&path).unwrap();
    let lib = db.list_library(None, "", 0).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].kind, 0, "rows from before anime support are manga");
    assert!(db.list_library(None, "", 1).unwrap().is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn library_lists_only_the_current_kind() {
    let db = MangaDb::open_in_memory().unwrap();
    add_title(&db, 5, "/manga", 0);
    add_title(&db, 9, "/anime", 1);
    let manga = db.list_library(None, "", 0).unwrap();
    let anime = db.list_library(None, "", 1).unwrap();
    assert_eq!(manga.iter().map(|m| m.url.as_str()).collect::<Vec<_>>(), vec!["/manga"]);
    assert_eq!(anime.iter().map(|m| m.url.as_str()).collect::<Vec<_>>(), vec!["/anime"]);
    assert_eq!(anime[0].kind, 1);
}

#[test]
fn updates_and_history_follow_kind() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = add_title(&db, 5, "/manga", 0);
    let a = add_title(&db, 9, "/anime", 1);
    for t in [&m, &a] {
        let ch = db.list_chapters(t.id).unwrap().remove(0);
        db.update_chapter_progress(ch.id, t.id, 1, 2, false, 100, true).unwrap();
    }
    assert_eq!(db.list_updates(50, 0).unwrap().iter().map(|u| u.manga_id).collect::<Vec<_>>(), vec![m.id]);
    assert_eq!(db.list_updates(50, 1).unwrap().iter().map(|u| u.manga_id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(db.list_history(50, 0).unwrap().iter().map(|h| h.manga_id).collect::<Vec<_>>(), vec![m.id]);
    assert_eq!(db.list_history(50, 1).unwrap().iter().map(|h| h.manga_id).collect::<Vec<_>>(), vec![a.id]);
}

#[test]
fn media_kind_setting_round_trips() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    assert_eq!(s.media_kind, MediaKind::Manga);
    s.media_kind = MediaKind::Anime;
    db.save_settings(&s).unwrap();
    assert_eq!(db.load_settings().media_kind, MediaKind::Anime);
}

fn ui_state() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    (db, st)
}

#[test]
fn switch_changes_library_updates_history() {
    let (db, mut st) = ui_state();
    let m = add_title(&db, 5, "/manga", 0);
    let a = add_title(&db, 9, "/anime", 1);
    for t in [&m, &a] {
        let ch = db.list_chapters(t.id).unwrap().remove(0);
        db.update_chapter_progress(ch.id, t.id, 1, 2, false, 100, true).unwrap();
    }
    st.set_media_kind(MediaKind::Manga, &db);
    assert_eq!(st.library.iter().map(|x| x.id).collect::<Vec<_>>(), vec![m.id]);
    st.scroll_y = 500.0;
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(st.media_kind(), MediaKind::Anime);
    assert_eq!(st.library.iter().map(|x| x.id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(st.updates.iter().map(|u| u.manga_id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(st.history.iter().map(|h| h.manga_id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(st.scroll_y, 0.0, "switching starts at the top");
    assert_eq!(db.load_settings().media_kind, MediaKind::Anime, "the switch is saved");

    // Tapping the MANGA half of the pill on the Library header switches back.
    st.screen = Screen::Main(MainTab::Library);
    let p = st.media_switch_rect();
    st.handle_tap(p.x + p.w * 0.25, p.y + p.h * 0.5, 0, &db);
    assert_eq!(st.media_kind(), MediaKind::Manga);
    assert_eq!(st.library.iter().map(|x| x.id).collect::<Vec<_>>(), vec![m.id]);
}

#[test]
fn browse_sources_and_extensions_filter_by_kind() {
    let (db, mut st) = ui_state();
    st.settings.source_langs.clear();
    st.ext_lang_filter = "ALL".into();
    st.sources = vec![
        SourceInfo { id: 1, name: "Local".into(), is_local: true, ..Default::default() },
        SourceInfo { id: 2, name: "MangaDex".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 3, name: "AnimePahe".into(), lang: "en".into(), kind: 1, ..Default::default() },
    ];
    st.repo_extensions = vec![
        RepoExtension { pkg: "m".into(), name: "MangaDex".into(), lang: "en".into(), ..Default::default() },
        RepoExtension { pkg: "a".into(), name: "AnimePahe".into(), lang: "en".into(), kind: 1, ..Default::default() },
    ];
    let names = |v: Vec<SourceInfo>| v.into_iter().map(|s| s.name).collect::<Vec<_>>();
    assert_eq!(names(st.filtered_sources()), vec!["Local", "MangaDex"]);
    assert_eq!(names(st.all_searchable_sources()), vec!["Local", "MangaDex"]);
    assert_eq!(st.extensions_view().iter().map(|(e, _)| e.name.clone()).collect::<Vec<_>>(), vec!["MangaDex"]);
    st.set_media_kind(MediaKind::Anime, &db);
    assert_eq!(names(st.filtered_sources()), vec!["AnimePahe"], "the local folder holds manga only");
    assert_eq!(names(st.all_searchable_sources()), vec!["AnimePahe"]);
    assert_eq!(st.extensions_view().iter().map(|(e, _)| e.name.clone()).collect::<Vec<_>>(), vec!["AnimePahe"]);
}

#[test]
fn anime_detail_lists_episodes_with_episode_wording() {
    let (db, mut st) = ui_state();
    let a = add_title(&db, 9, "/anime", 1);
    st.open_manga_detail(a.clone(), &db);
    assert_eq!(st.detail_unit_plural(), "episodes");
    assert_eq!(st.detail_fab_label(), "Start watching · Episode 1");
    let chs = db.list_chapters(a.id).unwrap();
    st.cmds.clear();
    st.open_reader(a.clone(), chs, 0);
    assert!(st.reader.is_none(), "anime episodes do not open the manga reader");
    assert_eq!(st.screen, Screen::Player);
    st.close_player(&db);

    let m = add_title(&db, 5, "/manga", 0);
    st.open_manga_detail(m, &db);
    assert_eq!(st.detail_unit_plural(), "chapters");
    assert!(st.detail_fab_label().starts_with("Start reading · "), "{}", st.detail_fab_label());
}

#[test]
fn repo_page_labels_anime_repos() {
    let (_db, mut st) = ui_state();
    let repo = |url: &str| ExtensionRepo { url: url.into(), ..Default::default() };
    let ext = |base: &str, kind: i32| RepoExtension { repo_base_url: base.into(), kind, ..Default::default() };
    st.repo_extensions = vec![
        ext("https://x/manga", 0),
        ext("https://x/anime", 1),
        ext("https://x/both", 0),
        ext("https://x/both", 1),
    ];
    assert_eq!(st.repo_kind_label(&repo("https://x/manga/index.min.json")), "Manga");
    assert_eq!(st.repo_kind_label(&repo("https://x/anime/index.min.json")), "Anime");
    assert_eq!(st.repo_kind_label(&repo("https://x/both/index.pb")), "Manga + anime");
    assert_eq!(st.repo_kind_label(&repo("https://x/empty/index.pb")), "");
}

fn episode_cmds(st: &AppState) -> Vec<(i64, String, String)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::DownloadEpisode { chapter_id, episode_url, quality, .. } => Some((*chapter_id, episode_url.clone(), quality.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn episode_download_queues_episode_command() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    st.settings.player_quality = "720p".into();
    let a = add_title(&db, 9, "/anime", 1);
    st.open_manga_detail(a.clone(), &db);
    st.detail_chapters = db.list_chapters(a.id).unwrap();
    st.cmds.clear();
    let ch = st.detail_chapters[0].clone();
    st.queue_chapter_download(&ch);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })), "episodes are not page downloads");
    assert_eq!(episode_cmds(&st), vec![(ch.id, "/anime/1".to_string(), "720p".to_string())]);
    assert!(st.downloading_chapters.contains_key(&ch.id));
    st.cmds.clear();
    st.queue_chapter_download(&ch);
    assert!(episode_cmds(&st).is_empty(), "a running download is not queued twice");
}

#[test]
fn batch_download_takes_unwatched_episodes() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let a = add_title(&db, 9, "/anime", 1);
    db.sync_chapters(
        a.id,
        &[
            ChapterItem { url: "/anime/1".into(), name: "1".into(), chapter_number: 1.0, ..Default::default() },
            ChapterItem { url: "/anime/2".into(), name: "2".into(), chapter_number: 2.0, ..Default::default() },
        ],
        2,
    )
    .unwrap();
    let first = db.list_chapters(a.id).unwrap().into_iter().find(|c| c.url == "/anime/1").unwrap();
    db.set_chapter_read(first.id, true).unwrap();
    st.open_manga_detail(a.clone(), &db);
    st.detail_chapters = db.list_chapters(a.id).unwrap();
    st.cmds.clear();
    st.queue_batch_download_unread(5);
    let urls: Vec<String> = episode_cmds(&st).into_iter().map(|c| c.1).collect();
    assert_eq!(urls, vec!["/anime/2".to_string()]);
    assert_eq!(st.active_toast(), Some("Downloading 1 unwatched episode..."));
}

#[test]
fn episode_progress_text() {
    assert_eq!(AppState::episode_download_text(120 * 1024, 350 * 1024), ("34%".to_string(), "Downloading · 120 of 350 MB".to_string()));
    assert_eq!(AppState::episode_download_text(5 * 1024, 0), ("...".to_string(), "Downloading · 5 MB".to_string()));
    assert_eq!(AppState::episode_download_text(0, 0), ("...".to_string(), "Downloading".to_string()));
}

#[test]
fn streamed_episode_shows_no_guessed_total() {
    // A negative total is the downloader's guess (streams have no known size): the
    // percent still shows, but the guess is not printed, because it drifts as it goes.
    assert_eq!(AppState::episode_download_text(120 * 1024, -350 * 1024), ("34%".to_string(), "Downloading · 120 MB".to_string()));
}

fn update_flags(st: &AppState) -> Vec<bool> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::LibraryUpdateProgress { anime, .. } | AppCmd::LibraryUpdateDone { anime, .. } => Some(*anime),
            _ => None,
        })
        .collect()
}

#[test]
fn anime_update_messages_say_anime_and_episodes() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    add_title(&db, 9, "/anime", 1);
    st.set_media_kind(MediaKind::Anime, &db);
    let n = st.queue_library_sync();
    assert_eq!(n, 1);
    assert_eq!(st.library_sync_message(n), "Checking 1 anime for new episodes");
    assert_eq!(st.library_sync_message(0), "Already checking for new episodes");
    assert_eq!(update_flags(&st), vec![true]);
    st.on_chapters_loaded(9, "/anime", vec![], None, 1, &db);
    assert_eq!(update_flags(&st), vec![true, true], "the summary says episodes too");
}

#[test]
fn manga_update_messages_unchanged() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), ..Default::default() }];
    add_title(&db, 5, "/manga", 0);
    st.reload_library(&db);
    let n = st.queue_library_sync();
    assert_eq!(st.library_sync_message(n), "Checking 1 manga for new chapters");
    assert_eq!(update_flags(&st), vec![false]);
}

#[test]
fn private_anime_lists_on_anime_side_only() {
    let (db, mut st) = ui_state();
    st.load_from_db(&db);
    st.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    assert!(st.private_unlocked);
    let m = add_title(&db, 5, "/manga", 0);
    let a = add_title(&db, 9, "/anime", 1);
    st.set_media_kind(MediaKind::Anime, &db);
    st.open_manga_detail(a.clone(), &db);
    st.pending_private_action = Some(PendingPrivateAction::ToggleMangaPrivate(a.id));
    st.execute_pending_private_action(&db);
    assert!(st.library.is_empty(), "the anime leaves the normal Anime library");
    assert_eq!(st.private_library.iter().map(|x| x.id).collect::<Vec<_>>(), vec![a.id]);
    assert_eq!(st.private_count, 1);
    st.set_media_kind(MediaKind::Manga, &db);
    assert_eq!(st.library.iter().map(|x| x.id).collect::<Vec<_>>(), vec![m.id]);
    assert!(st.private_library.is_empty(), "the Manga side's private library has no anime");
    assert_eq!(st.private_count, 0);
}

fn downloading_episode() -> (MangaDb, AppState, ChapterItem) {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let a = add_title(&db, 9, "/anime", 1);
    st.open_manga_detail(a.clone(), &db);
    st.detail_chapters = db.list_chapters(a.id).unwrap();
    let ch = st.detail_chapters[0].clone();
    st.on_download_button(&ch, &db, 1_000);
    st.on_chapter_download_progress(ch.id, 48 * 1024, 109 * 1024);
    st.cmds.clear();
    (db, st, ch)
}

fn cancel_cmds(st: &AppState) -> Vec<i64> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::CancelDownload { chapter_id } => Some(*chapter_id), _ => None }).collect()
}

#[test]
fn second_tap_on_a_running_download_cancels_it() {
    let (db, mut st, ch) = downloading_episode();
    st.on_download_button(&ch, &db, 2_000);
    assert!(cancel_cmds(&st).is_empty(), "one tap only shows the progress");
    assert!(st.active_toast().is_some_and(|t| t.contains("48 of 109 MB") && t.contains("tap again to cancel")));
    st.on_download_button(&ch, &db, 3_500);
    assert_eq!(cancel_cmds(&st), vec![ch.id]);
    assert!(!st.downloading_chapters.contains_key(&ch.id));
    assert_eq!(st.active_toast(), Some("Download cancelled"));
}

#[test]
fn a_slow_second_tap_does_not_cancel() {
    let (db, mut st, ch) = downloading_episode();
    st.on_download_button(&ch, &db, 2_000);
    st.on_download_button(&ch, &db, 7_000);
    assert!(cancel_cmds(&st).is_empty());
    assert!(st.downloading_chapters.contains_key(&ch.id));
}

#[test]
fn reports_after_cancelling_are_ignored() {
    let (db, mut st, ch) = downloading_episode();
    st.on_download_button(&ch, &db, 2_000);
    st.on_download_button(&ch, &db, 2_500);
    st.on_chapter_download_progress(ch.id, 60 * 1024, 109 * 1024);
    assert!(!st.downloading_chapters.contains_key(&ch.id), "late progress does not bring the row back");
    st.on_chapter_download_done(ch.id, String::new(), Some("Cancelled".into()), &db);
    assert_eq!(st.active_toast(), Some("Download cancelled"), "no failure message");
    assert!(db.list_chapters(ch.manga_id).unwrap()[0].downloaded_path.is_empty());
}

#[test]
fn manga_downloads_cancel_the_same_way() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), ..Default::default() }];
    let m = add_title(&db, 5, "/manga", 0);
    st.open_manga_detail(m.clone(), &db);
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    let ch = st.detail_chapters[0].clone();
    st.on_download_button(&ch, &db, 1_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DownloadChapter { .. })));
    st.on_download_button(&ch, &db, 2_000);
    st.on_download_button(&ch, &db, 2_500);
    assert_eq!(cancel_cmds(&st), vec![ch.id]);
}

// ---- Sharpening downloaded chapters ----

fn downloaded_manga_chapter(sharpen: bool, kind: i32) -> (MangaDb, AppState, ChapterItem) {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), ..Default::default() }];
    st.settings.download_sharpen = sharpen;
    st.settings.npu_model_realesrgan = true;
    let m = add_title(&db, 5, "/manga", kind);
    st.open_manga_detail(m.clone(), &db);
    st.detail_chapters = db.list_chapters(m.id).unwrap();
    let ch = st.detail_chapters[0].clone();
    st.on_download_button(&ch, &db, 1_000);
    st.cmds.clear();
    (db, st, ch)
}

fn sharpen_cmds(st: &AppState) -> Vec<(i64, String, bool)> {
    st.cmds.iter().filter_map(|c| match c {
        AppCmd::SharpenChapter { chapter_id, downloaded_path, realesrgan } => Some((*chapter_id, downloaded_path.clone(), *realesrgan)),
        _ => None,
    }).collect()
}

#[test]
fn a_finished_download_is_sharpened_when_the_option_is_on() {
    let (db, mut st, ch) = downloaded_manga_chapter(true, 0);
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    assert_eq!(sharpen_cmds(&st), vec![(ch.id, "/dl/c1".to_string(), true)]);
    assert!(st.sharpening_chapters.contains(&ch.id));
    assert_eq!(st.active_toast(), Some("Sharpening pages"));
}

#[test]
fn downloads_are_not_sharpened_with_the_option_off_or_for_episodes() {
    let (db, mut st, ch) = downloaded_manga_chapter(false, 0);
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    assert!(sharpen_cmds(&st).is_empty());
    let (db, mut st, ep) = downloaded_manga_chapter(true, 1);
    st.on_chapter_download_done(ep.id, "/dl/e1".into(), None, &db);
    assert!(sharpen_cmds(&st).is_empty());
}

#[test]
fn sharpening_reports_when_done_or_failed() {
    let (db, mut st, ch) = downloaded_manga_chapter(true, 0);
    st.on_chapter_download_done(ch.id, "/dl/c1".into(), None, &db);
    st.on_chapter_sharpened(ch.id, 22, None);
    assert!(!st.sharpening_chapters.contains(&ch.id));
    assert_eq!(st.active_toast(), Some("Sharpened 22 pages"));
    st.sharpening_chapters.insert(ch.id);
    st.on_chapter_sharpened(ch.id, 3, Some("004.png: the upscaler gave no picture".into()));
    assert_eq!(st.active_toast(), Some("Sharpening stopped: 004.png: the upscaler gave no picture"));
}

#[test]
fn a_chapter_being_sharpened_is_read_online_meanwhile() {
    let dir = std::env::temp_dir().join(format!("sharpening-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (db, mut st, ch) = downloaded_manga_chapter(true, 0);
    st.on_chapter_download_done(ch.id, dir.to_string_lossy().into_owned(), None, &db);
    st.cmds.clear();
    st.open_reader(st.detail_manga.clone().unwrap(), st.detail_chapters.clone(), 0);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchPageList { .. })));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::LoadDownloadedPages { .. })));
}

#[test]
fn a_sharpened_chapter_is_not_upscaled_again_while_reading() {
    let dir = std::env::temp_dir().join(format!("sharpened-read-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (db, mut st, ch) = downloaded_manga_chapter(true, 0);
    st.on_chapter_download_done(ch.id, dir.to_string_lossy().into_owned(), None, &db);
    st.on_chapter_sharpened(ch.id, 1, None);
    st.open_reader(st.detail_manga.clone().unwrap(), st.detail_chapters.clone(), 0);
    assert!(!st.reader_chapter_presharpened(), "no marker yet");
    std::fs::write(dir.join(crate::sharpen::MARKER), "2x").unwrap();
    assert!(st.reader_chapter_presharpened());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reader_settings_switch_turns_download_sharpening_on_and_off() {
    let (db, mut st) = ui_state();
    st.screen = Screen::SettingsSub(SettingsSection::Reader);
    let row = st.settings_row_rect(SettingsSection::Reader, st.real_row_to_listed(SettingsSection::Reader, 7));
    let (x, y) = (row.x + row.w * 0.5, row.y + row.h * 0.5);
    st.on_touch(0, x, y, 10_000, &db);
    st.on_touch(2, x, y, 10_040, &db);
    assert!(db.load_settings().download_sharpen);
    st.on_touch(0, x, y, 11_000, &db);
    st.on_touch(2, x, y, 11_040, &db);
    assert!(!db.load_settings().download_sharpen);
}

#[test]
fn update_picture_opens_the_anime() {
    let (db, mut st) = ui_state();
    let a = add_title(&db, 9, "/anime", 1);
    let ch = db.list_chapters(a.id).unwrap().remove(0);
    db.update_chapter_progress(ch.id, a.id, 1, 2, false, 100, true).unwrap();
    st.set_media_kind(MediaKind::Anime, &db);
    st.switch_main_tab(MainTab::Updates, &db);
    assert!(!st.updates.is_empty());
    let d = st.density;
    // The first row's picture: below its day heading.
    let (ry, rh, _) = st.updates_layout(0.0).into_iter().find(|r| matches!(r.2, UpdatesRow::Item(_))).unwrap();
    let y = st.header_bottom() + st.updates_banner_h() + ry + rh * 0.5;
    st.handle_tap(st.content_left() + 30.0 * d, y, 0, &db);
    assert_eq!(st.screen, Screen::MangaDetail, "the picture opens the anime's page");
    assert_eq!(st.detail_manga.as_ref().map(|m| m.id), Some(a.id));
}

#[test]
fn a_site_that_renames_its_episodes_does_not_list_them_twice() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = add_title(&db, 9, "/anime", 1);
    let renamed = vec![ChapterItem { url: "/play/new/1".into(), name: "1".into(), chapter_number: 1.0, ..Default::default() }];
    st.on_chapters_loaded(9, "/anime", renamed, None, 2, &db);
    let urls: Vec<String> = db.list_chapters(m.id).unwrap().into_iter().map(|c| c.url).collect();
    assert_eq!(urls, vec!["/play/new/1".to_string()]);
}

/// Episodes 10 down to 1, newest first, as the title page keeps them.
fn ten_episodes() -> Vec<ChapterItem> {
    (1..=10).rev().map(|n| ChapterItem { id: n, name: n.to_string(), chapter_number: n as f32, url: format!("/e{n}"), ..Default::default() }).collect()
}

#[test]
fn continue_carries_on_the_episode_left_part_way_not_the_oldest_unwatched() {
    let (db, mut st) = ui_state();
    let a = add_title(&db, 9, "/anime", 1);
    st.open_manga_detail(a, &db);
    // Episode 10 was stopped part way; 1 to 9 were never watched.
    st.detail_chapters = ten_episodes();
    st.detail_chapters[0].position_ms = 600_000;
    assert_eq!(st.detail_fab_label(), "Continue watching · Episode 10");
    let (chs, i) = st.detail_fab_target().unwrap();
    assert_eq!(chs[i].name, "10");

    // Two left part way: the later one in the series.
    st.detail_chapters[6].position_ms = 30_000;
    let (chs, i) = st.detail_fab_target().unwrap();
    assert_eq!(chs[i].name, "10");

    // A finished episode is not "part way", whatever its saved place.
    st.detail_chapters[0].read = true;
    let (chs, i) = st.detail_fab_target().unwrap();
    assert_eq!(chs[i].name, "4", "the other one left part way");

    // Nothing part way: the oldest unwatched, as before.
    st.detail_chapters[6].position_ms = 0;
    let (chs, i) = st.detail_fab_target().unwrap();
    assert_eq!(chs[i].name, "1");
}

#[test]
fn continue_carries_on_the_chapter_left_part_way_too() {
    let (db, mut st) = ui_state();
    let m = add_title(&db, 5, "/manga", 0);
    st.open_manga_detail(m, &db);
    st.detail_chapters = ten_episodes();
    st.detail_chapters[2].last_page_read = 3;
    let (chs, i) = st.detail_fab_target().unwrap();
    assert_eq!(chs[i].name, "8");
    assert!(st.detail_fab_label().ends_with(", page 4"), "{}", st.detail_fab_label());
}

#[test]
fn an_episode_is_watched_where_a_chapter_is_read() {
    let (db, mut st) = ui_state();
    let a = add_title(&db, 9, "/anime", 1);
    st.open_manga_detail(a, &db);
    let mut ep = ten_episodes().remove(0);
    ep.read = true;
    assert_eq!(st.chapter_status(&ep).words(), "Watched");
    let m = add_title(&db, 5, "/manga", 0);
    st.open_manga_detail(m, &db);
    assert_eq!(st.chapter_status(&ep).words(), "Read");

    // The picking tray says the same.
    use crate::ui::SelAction;
    assert_eq!(SelAction::MarkRead.tray_label_for(false, true), "Watched");
    assert_eq!(SelAction::MarkUnread.tray_label_for(false, true), "Unwatched");
    assert_eq!(SelAction::EarlierRead.tray_label_for(false, true), "Earlier");
    assert_eq!(SelAction::MarkRead.tray_label_for(true, true), "Mark watched");
    assert_eq!(SelAction::MarkUnread.tray_label_for(true, true), "Mark unwatched");
    assert_eq!(SelAction::EarlierRead.tray_label_for(true, true), "Mark earlier watched");
    assert_eq!(SelAction::MarkRead.tray_label_for(false, false), "Mark read");
    assert_eq!(SelAction::MarkUnread.tray_label_for(true, false), "Mark unread");
}

#[test]
fn details_that_leave_fields_empty_keep_what_the_app_already_has() {
    // An extension may answer details with only the fields it fills in (no title, no cover, no description).
    let db = MangaDb::open_in_memory().unwrap();
    let have = db
        .upsert_manga(&MangaItem {
            source_id: 9,
            url: "/a/1".into(),
            title: "From the list".into(),
            thumbnail_url: "https://x/cover.jpg".into(),
            description: "Earlier text".into(),
            kind: 1,
            ..Default::default()
        })
        .unwrap();
    let mut st = AppState::new(3.0);
    st.detail_manga = Some(have.clone());
    st.on_manga_details_loaded(
        MangaItem { source_id: 9, url: "/a/1".into(), author: "Someone".into(), kind: 1, ..Default::default() },
        None,
        &db,
    );
    let now = st.detail_manga.clone().unwrap();
    assert_eq!(now.title, "From the list", "an empty title leaves the title alone");
    assert_eq!(now.thumbnail_url, "https://x/cover.jpg", "an unset cover is kept");
    assert_eq!(now.description, "Earlier text", "an unset description is kept");
    assert_eq!(now.author, "Someone", "what the details do say is taken");
    // the same when it is stored without the page open
    st.on_manga_details_loaded(MangaItem { source_id: 9, url: "/a/1".into(), description: "New".into(), kind: 1, ..Default::default() }, None, &db);
    let row = db.get_manga_by_source_url(9, "/a/1").unwrap().unwrap();
    assert_eq!((row.title.as_str(), row.description.as_str()), ("From the list", "New"));
}

#[test]
fn details_chapters_and_sync_carry_manga_title() {
    let (db, mut st) = ui_state();
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let anime = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/a/6863".into(), title: "Aristocrat S3".into(), kind: 1, ..Default::default() })
        .unwrap();
    db.set_in_library(anime.id, true, 0).unwrap();
    let anime = db.get_manga_by_id(anime.id).unwrap().unwrap();

    st.open_manga_detail(anime.clone(), &db);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { source_id: 9, manga_url, manga_title } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 9, manga_url, manga_title, background: false } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");

    st.refresh_detail_manga();
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchMangaDetails { source_id: 9, manga_url, manga_title } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 9, manga_url, manga_title, background: false } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");

    st.set_media_kind(MediaKind::Anime, &db);
    st.reload_library(&db);
    st.take_cmds();
    assert_eq!(st.queue_library_sync(), 1);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 9, manga_url, manga_title, background: true } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");
}

#[test]
fn player_404_refreshes_rotated_episode_url_and_retries() {
    let (db, mut st) = ui_state();
    let anime = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/a/6863".into(), title: "Aristocrat S3".into(), kind: 1, ..Default::default() })
        .unwrap();
    let ep11 = ChapterItem { url: "/play/old-uuid/ep11".into(), name: "Episode 11".into(), chapter_number: 11.0, ..Default::default() };
    db.sync_chapters(anime.id, &[ep11], 1000).unwrap();
    let episodes = db.list_chapters(anime.id).unwrap();

    st.open_player_now(anime, episodes, 0);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchVideos { source_id: 9, episode_url } if episode_url == "/play/old-uuid/ep11")));

    // First 404 asks for fresh chapters with manga_title instead of failing immediately.
    st.on_videos_loaded("[]", "HTTP error 404");
    let p = st.player.as_ref().unwrap();
    assert!(p.loading && p.error.is_none() && p.waiting_episodes_refresh && p.refreshed_episodes);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 9, manga_url, manga_title, background: false } if manga_url == "/a/6863" && manga_title == "Aristocrat S3")), "{cmds:?}");

    // Updated session UUID arrives: player switches episode URL and retries FetchVideos automatically.
    let refreshed = vec![ChapterItem { url: "/play/new-uuid/ep11".into(), name: "Episode 11".into(), chapter_number: 11.0, ..Default::default() }];
    st.on_chapters_loaded(9, "/a/6863", refreshed, None, 2000, &db);
    let p = st.player.as_ref().unwrap();
    assert!(!p.waiting_episodes_refresh && p.error.is_none() && p.loading);
    assert_eq!(p.episode().url, "/play/new-uuid/ep11");
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { source_id: 9, episode_url } if episode_url == "/play/new-uuid/ep11")), "{cmds:?}");

    // A second 404 does not loop infinitely and shows the error.
    st.on_videos_loaded("[]", "HTTP error 404");
    let p = st.player.as_ref().unwrap();
    assert!(!p.loading && p.error.is_some());
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
}

#[test]
fn player_404_shows_error_when_refresh_keeps_same_url() {
    let (db, mut st) = ui_state();
    let anime = db
        .upsert_manga(&MangaItem { source_id: 9, url: "/a/6863".into(), title: "Aristocrat S3".into(), kind: 1, ..Default::default() })
        .unwrap();
    let same = vec![ChapterItem { url: "/play/same-uuid/ep11".into(), name: "Episode 11".into(), chapter_number: 11.0, ..Default::default() }];
    db.sync_chapters(anime.id, &same, 1000).unwrap();
    let episodes = db.list_chapters(anime.id).unwrap();

    st.open_player_now(anime, episodes, 0);
    st.take_cmds();
    st.on_videos_loaded("[]", "HTTP error 404");
    st.take_cmds();
    st.on_chapters_loaded(9, "/a/6863", same, None, 2000, &db);
    let p = st.player.as_ref().unwrap();
    assert!(!p.loading && !p.waiting_episodes_refresh);
    assert!(p.error.is_some());
    assert!(st.take_cmds().is_empty());
}
