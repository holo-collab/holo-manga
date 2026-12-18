//! The first-start guide: its pages, their order, and where it is left.

use super::*;

fn fresh() -> (AppState, MangaDb) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.show_setup_if_needed();
    (st, db)
}

fn page(st: &AppState) -> SetupPage {
    match &st.screen {
        Screen::Setup(p) => *p,
        other => panic!("not in the guide: {other:?}"),
    }
}

#[test]
fn a_fresh_start_opens_the_guide() {
    let (st, _db) = fresh();
    assert!(!st.settings.setup_done);
    assert_eq!(page(&st), SetupPage::Welcome);
    assert!(st.back_stack.is_empty());
}

#[test]
fn an_existing_user_never_sees_the_guide() {
    let mut db = MangaDb::open_in_memory().unwrap();
    db.add_repo("https://example.org/index.min.json", "Example").unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    st.show_setup_if_needed();
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    let _ = &mut db;
}

#[test]
fn next_and_back_walk_the_pages_in_order() {
    let (mut st, db) = fresh();
    for want in [SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        st.setup_next(&db);
        assert_eq!(page(&st), want);
    }
    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Done);
    for want in [SetupPage::Languages, SetupPage::Lists, SetupPage::Storage, SetupPage::Welcome] {
        st.setup_back(&db);
        assert_eq!(page(&st), want);
    }
}

#[test]
fn skip_moves_on_without_changing_anything() {
    let (mut st, db) = fresh();
    st.setup_skip(&db);
    assert_eq!(page(&st), SetupPage::Welcome, "Welcome has no Skip");
    st.setup_next(&db);
    let before = st.settings.clone();
    for want in [SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        st.setup_skip(&db);
        assert_eq!(page(&st), want);
    }
    st.setup_skip(&db);
    assert_eq!(page(&st), SetupPage::Done, "Done has Finish, not Skip");
    let mut after = st.settings.clone();
    after.setup_page = before.setup_page;
    // Reaching Languages ticks the phone's language and English (their own test); Skip itself adds nothing.
    after.source_langs = before.source_langs.clone();
    after.setup_langs_seeded = before.setup_langs_seeded;
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
    assert!(!st.settings.setup_done);
}

#[test]
fn the_guide_resumes_where_it_was_left() {
    let (mut st, db) = fresh();
    st.setup_next(&db);
    st.setup_next(&db);
    assert_eq!(db.load_settings().setup_page, 2);
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    again.show_setup_if_needed();
    assert_eq!(page(&again), SetupPage::Lists);
}

#[test]
fn a_restore_from_welcome_shows_the_result_then_goes_to_languages() {
    let dir = std::env::temp_dir().join(format!("holo-setup-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("b.tachibk");
    let (mut st, mut db) = fresh();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    assert!(st.create_backup(&db, &file, false));
    st.setup_restore();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: false })));
    st.restore_backup(&mut db, &file, false);
    assert_eq!(page(&st), SetupPage::Restored, "the result of the restore comes first");
    assert_eq!(db.load_settings().setup_page, 3);
    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Languages);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_restore_leaves_the_look_as_it_was_and_keeps_it_for_the_next_start() {
    let dir = std::env::temp_dir().join(format!("holo-setup-restore-look-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("b.tachibk");
    let (mut st, mut db) = fresh();
    assert_eq!(st.settings.look, Look::Modern, "a first start is Modern");
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    assert!(st.create_backup(&db, &file, false));
    // A new profile restores that backup (the backup holds no look).
    let mut db2 = MangaDb::open_in_memory().unwrap();
    let mut st2 = AppState::new(3.0);
    st2.load_from_db(&db2);
    st2.show_setup_if_needed();
    st2.restore_backup(&mut db2, &file, false);
    assert_eq!(st2.settings.look, Look::Modern, "restoring does not turn the look to Classic");
    assert_eq!(db2.load_settings().look, Look::Modern, "and the next start finds the same look");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_restore_stays_on_welcome() {
    let (mut st, mut db) = fresh();
    st.restore_backup(&mut db, std::path::Path::new("/no/such/file.tachibk"), false);
    assert_eq!(page(&st), SetupPage::Welcome);
}

#[test]
fn finishing_lands_on_browse_and_never_shows_the_guide_again() {
    let (mut st, db) = fresh();
    for _ in 0..4 {
        st.setup_next(&db);
    }
    st.setup_finish(&db);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert!(st.back_stack.is_empty());
    assert!(db.load_settings().setup_done);
    let mut again = AppState::new(3.0);
    again.load_from_db(&db);
    again.show_setup_if_needed();
    assert_eq!(again.screen, Screen::Main(MainTab::Library));
}

#[test]
fn run_setup_again_starts_at_welcome() {
    let (mut st, db) = fresh();
    for _ in 0..4 {
        st.setup_next(&db);
    }
    st.setup_finish(&db);
    st.rerun_setup(&db);
    assert_eq!(page(&st), SetupPage::Welcome);
    assert!(st.settings.setup_done, "running it again does not turn the first-run state back on");
}

#[test]
fn back_on_welcome_leaves_the_app() {
    let (mut st, db) = fresh();
    st.handle_back(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)));
    assert_eq!(page(&st), SetupPage::Welcome);
}

#[test]
fn back_on_a_later_page_goes_one_page_back() {
    let (mut st, db) = fresh();
    st.setup_next(&db);
    st.setup_next(&db);
    st.handle_back(&db);
    assert_eq!(page(&st), SetupPage::Storage);
}

#[test]
fn back_on_welcome_after_run_again_returns_to_settings() {
    let (mut st, db) = fresh();
    st.setup_finish(&db);
    st.push_screen(Screen::Settings);
    st.rerun_setup(&db);
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Settings);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::ExitApp)));
}

fn into_the_guide_at(st: &mut AppState, db: &MangaDb, page: SetupPage) {
    st.width = 1080.0;
    st.height = 2400.0;
    while self::page(st) != page {
        st.setup_next(db);
    }
}

fn tap_hit(st: &mut AppState, db: &MangaDb, which: SetupHit) {
    let r = st.setup_hits().into_iter().find(|(_, h)| *h == which).map(|(r, _)| r).unwrap_or_else(|| panic!("no {which:?} on this page"));
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

#[test]
fn the_storage_pick_sets_backups_and_local_manga() {
    let dir = std::env::temp_dir().join(format!("holo-setup-pick-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut st, db) = fresh();
    st.desktop = true;
    into_the_guide_at(&mut st, &db, SetupPage::Storage);
    let pick = dir.display().to_string();
    st.on_auto_backup_folder(pick.clone(), &db);
    assert_eq!(st.settings.auto_backup_folder, pick);
    assert_eq!(st.settings.local_dir, format!("{pick}/local"));
    assert!(dir.join("local").is_dir(), "the local folder is made when it is missing");
    let saved = db.load_settings();
    assert_eq!((saved.auto_backup_folder, saved.local_dir), (pick.clone(), format!("{pick}/local")));
    assert_eq!(page(&st), SetupPage::Storage, "picking does not move the guide on");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_phones_tree_pick_gives_a_local_folder_from_its_path() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Storage);
    let uri = "content://com.android.externalstorage.documents/tree/primary%3AHolo%20Manga";
    st.on_auto_backup_folder(uri.into(), &db);
    assert_eq!(st.settings.auto_backup_folder, uri);
    assert_eq!(st.settings.local_dir, "/storage/emulated/0/Holo Manga/local");
}

#[test]
fn a_folder_pick_outside_the_guide_leaves_the_local_folder_alone() {
    let (mut st, db) = fresh();
    st.setup_finish(&db);
    st.on_auto_backup_folder("/somewhere".into(), &db);
    assert_eq!(st.settings.auto_backup_folder, "/somewhere");
    assert_eq!(st.settings.local_dir, "");
}

#[test]
fn tree_addresses_turn_into_paths_only_on_the_main_storage() {
    let tree = |t: &str| format!("content://com.android.externalstorage.documents/tree/{t}");
    assert_eq!(tree_uri_to_path(&tree("primary%3AHolo%20Manga")).as_deref(), Some("/storage/emulated/0/Holo Manga"));
    assert_eq!(tree_uri_to_path(&tree("primary%3ADocuments%2FHolo%20Manga")).as_deref(), Some("/storage/emulated/0/Documents/Holo Manga"));
    assert_eq!(tree_uri_to_path(&tree("primary%3A")).as_deref(), Some("/storage/emulated/0"));
    assert_eq!(tree_uri_to_path(&format!("{}/document/primary%3AMangaX", tree("primary%3AManga"))).as_deref(), Some("/storage/emulated/0/Manga"));
    assert_eq!(tree_uri_to_path(&tree("1A2B-3C4D%3AManga")), None, "an SD card has no fixed path here");
    assert_eq!(tree_uri_to_path("/home/me/Manga"), None);
    assert_eq!(tree_uri_to_path(""), None);
}

#[test]
fn a_tree_on_an_sd_card_leaves_the_local_folder_unset() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Storage);
    let uri = "content://com.android.externalstorage.documents/tree/1A2B-3C4D%3AManga";
    st.on_auto_backup_folder(uri.into(), &db);
    assert_eq!(st.settings.auto_backup_folder, uri, "backups still go there");
    assert_eq!(st.settings.local_dir, "");
}

#[test]
fn a_pasted_list_shows_loading_then_loaded() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Empty);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://example.org/manga/index.min.json".into(), &db);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loading);
    assert_eq!(st.setup_list_status(MediaKind::Anime), ListStatus::Empty);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == "https://example.org/manga/index.min.json")));
    assert_eq!(db.list_repos().unwrap().len(), 1);
    st.on_setup_repo_loaded("https://example.org/manga/index.min.json", None);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loaded);
}

#[test]
fn a_list_that_fails_to_load_says_so_and_can_be_skipped() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    st.on_prompt_result(PROMPT_SETUP_ANIME_LIST, "https://example.org/anime/index.min.json".into(), &db);
    st.on_setup_repo_loaded("https://example.org/anime/index.min.json", Some("timed out".into()));
    match st.setup_list_status(MediaKind::Anime) {
        ListStatus::Failed(why) => assert!(why.contains("timed out"), "{why}"),
        other => panic!("{other:?}"),
    }
    st.setup_skip(&db);
    assert_eq!(page(&st), SetupPage::Languages);
}

#[test]
fn something_that_is_not_an_address_fails_at_once_and_fetches_nothing() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "hello there".into(), &db);
    assert!(matches!(st.setup_list_status(MediaKind::Manga), ListStatus::Failed(_)));
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { .. })));
    assert!(db.list_repos().unwrap().is_empty());
}

#[test]
fn the_guide_never_suggests_a_list() {
    let (mut st, db) = fresh();
    for _ in 0..4 {
        st.setup_next(&db);
    }
    assert!(db.list_repos().unwrap().is_empty());
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Empty);
    assert_eq!(st.setup_list_status(MediaKind::Anime), ListStatus::Empty);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { .. })));
}

#[test]
fn the_phones_language_and_english_start_ticked() {
    let (mut st, db) = fresh();
    st.on_system_look(true, "id_ID.UTF-8");
    into_the_guide_at(&mut st, &db, SetupPage::Languages);
    let ticked = |st: &AppState| st.setup_language_options().into_iter().filter(|o| o.selected).map(|o| o.code).collect::<Vec<_>>();
    let t = ticked(&st);
    assert!(t.contains(&"id".to_string()) && t.contains(&"en".to_string()), "{t:?}");
    assert!(db.load_settings().source_langs.contains(&"id".to_string()), "saved to the source-language setting");
    // Unticking one stays unticked when the page is visited again.
    st.toggle_language(Some("id"), &db);
    st.setup_back(&db);
    st.setup_next(&db);
    assert!(!ticked(&st).contains(&"id".to_string()));
}

#[test]
fn the_phones_language_comes_first_with_a_note() {
    let (mut st, db) = fresh();
    st.on_system_look(true, "ja");
    into_the_guide_at(&mut st, &db, SetupPage::Languages);
    let o = st.setup_language_options();
    assert_eq!((o[0].code.as_str(), o[0].name.as_str()), ("ja", "Japanese"));
    assert!(o[0].hint);
    assert_eq!(o[1].code, "en");
    assert_eq!(o.iter().filter(|x| x.code == "ja").count(), 1, "no language twice");
}

#[test]
fn a_restore_does_not_tick_anything_on_top_of_the_restored_languages() {
    let dir = std::env::temp_dir().join(format!("holo-setup-restore-langs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("b.tachibk");
    let (mut st, mut db) = fresh();
    st.on_system_look(true, "id");
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    st.settings.source_langs = vec!["ja".into()];
    assert!(st.create_backup(&db, &file, false));
    st.restore_backup(&mut db, &file, false);
    assert_eq!(page(&st), SetupPage::Restored);
    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Languages);
    assert!(!st.settings.source_langs.contains(&"id".to_string()), "{:?}", st.settings.source_langs);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ticking_a_language_on_the_page_saves_it() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Languages);
    let i = st.setup_language_options().iter().position(|o| o.code == "fr").unwrap();
    tap_hit(&mut st, &db, SetupHit::Language(i));
    assert!(db.load_settings().source_langs.contains(&"fr".to_string()));
}

#[test]
fn the_buttons_on_welcome_go_on_and_ask_for_a_backup() {
    let (mut st, db) = fresh();
    st.width = 1080.0;
    st.height = 2400.0;
    tap_hit(&mut st, &db, SetupHit::Restore);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickBackupToRestore { preset_private: false })));
    tap_hit(&mut st, &db, SetupHit::Next);
    assert_eq!(page(&st), SetupPage::Storage);
    tap_hit(&mut st, &db, SetupHit::Skip);
    assert_eq!(page(&st), SetupPage::Lists);
    tap_hit(&mut st, &db, SetupHit::Back);
    assert_eq!(page(&st), SetupPage::Storage);
}

#[test]
fn switching_backups_on_defaults_to_daily_and_the_chips_and_keep_save() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Storage);
    assert_eq!(st.settings.auto_backup_hours, 0);
    tap_hit(&mut st, &db, SetupHit::ToggleBackups);
    assert_eq!(st.settings.auto_backup_hours, 24);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickAutoBackupFolder)), "no folder yet: asks for one");
    tap_hit(&mut st, &db, SetupHit::Every(168));
    assert_eq!(db.load_settings().auto_backup_hours, 168);
    tap_hit(&mut st, &db, SetupHit::Every(12));
    assert_eq!(st.settings.auto_backup_hours, 12);
    assert_eq!(st.settings.auto_backup_keep, 5);
    tap_hit(&mut st, &db, SetupHit::KeepMore);
    assert_eq!(db.load_settings().auto_backup_keep, 10);
    tap_hit(&mut st, &db, SetupHit::KeepMore);
    tap_hit(&mut st, &db, SetupHit::KeepMore);
    assert_eq!(st.settings.auto_backup_keep, 20, "stops at the top");
    for _ in 0..5 {
        tap_hit(&mut st, &db, SetupHit::KeepLess);
    }
    assert_eq!(st.settings.auto_backup_keep, 3, "stops at the bottom");
    tap_hit(&mut st, &db, SetupHit::ToggleBackups);
    assert_eq!(st.settings.auto_backup_hours, 0);
}

#[test]
fn start_reading_finishes_the_guide_in_browse() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Done);
    tap_hit(&mut st, &db, SetupHit::Next);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert!(db.load_settings().setup_done);
}

#[test]
fn the_guide_has_no_sidebar_and_every_page_fits_a_phone() {
    let (mut st, _db) = fresh();
    st.desktop = true;
    st.window_width = 1600.0;
    assert_eq!(st.side_frame(), 0.0);
    // A common phone and a small one (the test phone is about 330 by 660 dp).
    for (w, h) in [(360.0, 780.0), (330.0, 660.0)] {
        let (mut st, db) = fresh();
        st.width = w * 3.0;
        st.height = h * 3.0;
        for p in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
            while page(&st) != p {
                st.setup_next(&db);
            }
            let lay = st.setup_layout();
            // The buttons are two stacked ones now (main 48, second 44), so the two longest pages,
            // Storage and the language list, scroll on the smallest phone; every other page fits.
            let scrolls = matches!(p, SetupPage::Storage | SetupPage::Languages) && h < 700.0;
            assert!(scrolls || lay.content_bottom <= lay.view_bottom + 1.0, "{w}x{h} {p:?} runs {} past the buttons", lay.content_bottom - lay.view_bottom);
            assert!(lay.view_bottom <= lay.primary.y, "{w}x{h} {p:?}: the buttons stay clear of the page");
            for (r, _) in st.setup_hits() {
                assert!(r.x >= 0.0 && r.x + r.w <= st.width + 0.5, "{p:?}: {r:?} leaves the screen");
            }
        }
    }
}

#[test]
fn replacing_an_address_keeps_a_list_added_before_the_guide() {
    let (mut st, db) = fresh();
    db.add_repo("https://mine.example/index.min.json", "Mine").unwrap();
    st.repos = db.list_repos().unwrap();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    // The same address pasted (with a trailing slash), then replaced by another one.
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://mine.example/index.min.json/".into(), &db);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://other.example/index.min.json".into(), &db);
    let urls: Vec<String> = db.list_repos().unwrap().into_iter().map(|r| r.url).collect();
    assert!(urls.contains(&"https://mine.example/index.min.json".to_string()), "{urls:?}");
}

#[test]
fn replacing_an_address_drops_the_list_the_guide_itself_added() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://first.example/index.min.json/".into(), &db);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://second.example/index.min.json".into(), &db);
    let urls: Vec<String> = db.list_repos().unwrap().into_iter().map(|r| r.url).collect();
    assert_eq!(urls, ["https://second.example/index.min.json"]);
}

#[test]
fn a_list_result_goes_to_the_box_with_that_address() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://m.example/index.min.json".into(), &db);
    st.on_prompt_result(PROMPT_SETUP_ANIME_LIST, "https://a.example/index.min.json".into(), &db);
    st.on_setup_repo_loaded("https://a.example/index.min.json", Some("HTTP 404".into()));
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loading);
    assert!(matches!(st.setup_list_status(MediaKind::Anime), ListStatus::Failed(_)));
    st.on_setup_repo_loaded("https://unrelated.example/index.min.json", None);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loading, "another list's answer is ignored");
    st.on_setup_repo_loaded("https://m.example/index.min.json/", None);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loaded);
}

#[test]
fn a_rerun_starts_with_empty_boxes() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    st.on_prompt_result(PROMPT_SETUP_MANGA_LIST, "https://m.example/index.min.json".into(), &db);
    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    st.on_prompt_result(PROMPT_SETUP_LANG_SEARCH, "fre".into(), &db);
    st.setup_finish(&db);
    st.rerun_setup(&db);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Empty);
    assert_eq!(st.setup_list_url(MediaKind::Manga), "");
    assert_eq!(st.setup_lang_query, "");
}

#[test]
fn official_list_is_opt_in_and_uses_the_normal_fetch_path() {
    let (mut st, db) = fresh();
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    assert!(!st.setup_hits().iter().any(|(_, h)| *h == SetupHit::OfficialList));
    assert!(st.official_repo_rect().is_none());
    st.converted_extensions = true;
    tap_hit(&mut st, &db, SetupHit::OfficialList);
    assert_eq!(db.list_repos().unwrap()[0].url, ui_setup::OFFICIAL_LIST);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loading);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == ui_setup::OFFICIAL_LIST)));
    assert!(!st.setup_hits().iter().any(|(_, h)| *h == SetupHit::OfficialList));
    assert!(st.setup_hits().iter().any(|(_, h)| *h == SetupHit::ListBox(MediaKind::Anime)));
}

#[test]
fn empty_lists_offer_the_official_list_in_both_looks() {
    for look in [Look::Classic, Look::Modern] {
        let (mut st, db) = fresh();
        st.settings.look = look;
        st.converted_extensions = true;
        st.width = 1080.0;
        st.height = 2400.0;
        st.screen = Screen::Extensions;
        let r = st.official_repo_rect().unwrap();
        st.on_touch(0, r.x + r.w / 2.0, r.y + r.h / 2.0, 1000, &db);
        st.on_touch(2, r.x + r.w / 2.0, r.y + r.h / 2.0, 1030, &db);
        let urls: Vec<String> = db.list_repos().unwrap().into_iter().map(|r| r.url).collect();
        assert!(urls.contains(&ui_setup::OFFICIAL_LIST.to_string()));
        assert!(urls.contains(&ui_setup::OFFICIAL_ADULT_LIST.to_string()));
        assert!(st.official_repo_rect().is_none());
    }
}

#[test]
fn official_list_loaded_reports_count_and_populates_extensions_tab() {
    let (mut st, db) = fresh();
    st.converted_extensions = true;
    into_the_guide_at(&mut st, &db, SetupPage::Lists);
    assert!(st.setup_hits().iter().any(|(_, h)| *h == SetupHit::OfficialList));
    let l = st.setup_layout();
    let btn = l.official_list.expect("official list button");
    assert!((btn.h - glass_parts::BTN_MAIN_DP * st.density).abs() < 0.5);

    tap_hit(&mut st, &db, SetupHit::OfficialList);
    assert_eq!(st.setup_list_status(MediaKind::Manga), ListStatus::Loading);
    assert_eq!(
        st.cmds.iter().filter(|c| matches!(c, AppCmd::FetchRepoIndex { .. })).count(),
        1,
    );
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == ui_setup::OFFICIAL_LIST)));

    let base = repo_base(ui_setup::OFFICIAL_LIST).to_string();
    st.merge_repo_extensions(vec![
        RepoExtension { name: "Ext One".into(), pkg: "p.one".into(), repo_base_url: base.clone(), ..Default::default() },
        RepoExtension { name: "Ext Two".into(), pkg: "p.two".into(), repo_base_url: base.clone(), ..Default::default() },
        RepoExtension { name: "Ext Three".into(), pkg: "p.three".into(), repo_base_url: base, ..Default::default() },
    ]);
    st.on_setup_repo_loaded(ui_setup::OFFICIAL_LIST, None);
    let (note, ok) = st.setup_list_note(MediaKind::Manga).expect("list note");
    assert!(ok, "note should be success: {note}");
    assert!(note.contains("List added") && note.contains("3 extensions"), "unexpected note: {note}");

    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Languages);
    st.setup_next(&db);
    assert_eq!(page(&st), SetupPage::Done);
    st.setup_finish(&db);
    assert!(st.settings.setup_done);
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Extensions;
    assert_eq!(st.repo_extension_count_for_url(ui_setup::OFFICIAL_LIST), 3);
    assert_eq!(st.repo_extensions.len(), 3);
}
