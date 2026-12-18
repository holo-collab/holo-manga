//! The first-start guide on the glass rebuild: the shared buttons (main 48, second 44), the
//! 24 edge, "Step N of 5" and Back, an honest last page, and the page that says what a
//! restored backup brought back.

use super::*;

const W: f32 = 1080.0;
const H: f32 = 2532.0;
const D: f32 = 3.0;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn guide(look: Look) -> (AppState, MangaDb) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.width = W;
    st.height = H;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.show_setup_if_needed();
    (st, db)
}

fn at(st: &mut AppState, db: &MangaDb, page: SetupPage) {
    while st.screen != Screen::Setup(page) {
        st.setup_next(db);
    }
}

fn tap_hit(st: &mut AppState, db: &MangaDb, which: SetupHit) {
    let r = st.setup_hits().into_iter().find(|(_, h)| *h == which).map(|(r, _)| r).unwrap_or_else(|| panic!("no {which:?} on this page"));
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

fn add_list(st: &mut AppState, db: &MangaDb, kind: MediaKind, url: &str, state: ListStatus) {
    let code = if kind == MediaKind::Manga { PROMPT_SETUP_MANGA_LIST } else { PROMPT_SETUP_ANIME_LIST };
    st.on_prompt_result(code, url.into(), db);
    match state {
        ListStatus::Loaded => st.on_setup_repo_loaded(url, None),
        ListStatus::Failed(why) => st.on_setup_repo_loaded(url, Some(why)),
        _ => {}
    }
}

// ---- the buttons and the edge ----

#[test]
fn every_page_has_a_main_button_of_48_and_a_second_of_44_in_modern() {
    let (mut st, db) = guide(Look::Modern);
    for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        at(&mut st, &db, page);
        let l = st.setup_layout();
        assert!(near(l.primary.h, 48.0 * D), "{page:?}: main is 48, got {}", l.primary.h / D);
        let s = l.secondary.unwrap_or_else(|| panic!("{page:?} has a second button"));
        assert!(near(s.h, 44.0 * D), "{page:?}: second is 44, got {}", s.h / D);
        assert!(near(s.y, l.primary.y + l.primary.h + 12.0 * D), "{page:?}: 12 between the buttons");
        assert!(l.view_bottom <= l.primary.y, "{page:?}: the page ends above the buttons");
    }
}

#[test]
fn classic_has_the_same_button_heights_as_modern() {
    let (mut st, db) = guide(Look::Classic);
    for page in [SetupPage::Welcome, SetupPage::Languages, SetupPage::Done] {
        at(&mut st, &db, page);
        let l = st.setup_layout();
        assert!(near(l.primary.h, 48.0 * D), "{page:?}");
        assert!(near(l.secondary.unwrap().h, 44.0 * D), "{page:?}");
    }
}

#[test]
fn the_left_edge_is_24_and_the_buttons_run_edge_to_edge_of_the_column() {
    let (mut st, db) = guide(Look::Modern);
    for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Done] {
        at(&mut st, &db, page);
        let l = st.setup_layout();
        assert!(near(l.x, 24.0 * D), "{page:?}: column at 24, got {}", l.x / D);
        assert!(near(l.w, W - 48.0 * D), "{page:?}");
        assert!(near(l.primary.x, l.x) && near(l.primary.w, l.w));
        assert!(near(l.secondary.unwrap().x, l.x) && near(l.secondary.unwrap().w, l.w));
        assert!(near(l.title.x, l.x), "{page:?}: the title starts at the column");
    }
}

#[test]
fn the_buttons_are_tapped_where_they_are_drawn() {
    let (mut st, db) = guide(Look::Modern);
    let l = st.setup_layout();
    let hits = st.setup_hits();
    assert!(hits.iter().any(|(r, h)| *h == SetupHit::Next && *r == l.primary));
    assert!(hits.iter().any(|(r, h)| *h == SetupHit::Restore && Some(*r) == l.secondary));
    at(&mut st, &db, SetupPage::Lists);
    let l = st.setup_layout();
    let hits = st.setup_hits();
    assert!(hits.iter().any(|(r, h)| *h == SetupHit::Back && Some(*r) == l.secondary), "Back is the second button from step 2 on");
}

// ---- Welcome ----

#[test]
fn welcome_follows_the_board_an_88_tile_the_title_the_line_and_two_buttons() {
    let (mut st, _db) = guide(Look::Modern);
    let l = st.setup_layout();
    assert!(near(l.logo.w, 88.0 * D) && near(l.logo.h, 88.0 * D));
    assert!(near(l.logo.x + l.logo.w * 0.5, W * 0.5), "the tile is centred");
    assert!(near(l.title.y, l.logo.y + l.logo.h + 28.0 * D), "the title is 28 under the tile");
    assert_eq!(AppState::setup_title(SetupPage::Welcome), "Welcome to Holo Manga");
    assert_eq!(st.setup_primary_label(SetupPage::Welcome), "Get started");
    assert_eq!(st.setup_secondary_label(SetupPage::Welcome).as_deref(), Some("I have a backup"));
    assert!(l.counter.y + l.counter.h <= l.dots.y + 0.01, "the step line is above the dots");
    assert!(l.dots.y > l.body.y + l.body.h, "the dots come after the words");
    let kinds: Vec<SetupHit> = st.setup_hits().into_iter().map(|(_, h)| h).collect();
    assert_eq!(kinds, [SetupHit::Next, SetupHit::Restore, SetupHit::AppLanguage, SetupHit::Look(Look::Classic), SetupHit::Look(Look::Modern)]);
}

// ---- the counter and Back ----

#[test]
fn the_step_line_counts_every_page_and_has_no_number_on_the_restore_result() {
    let (mut st, db) = guide(Look::Modern);
    let mut seen = Vec::new();
    for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        at(&mut st, &db, page);
        seen.push(st.setup_step_label().unwrap());
    }
    assert_eq!(seen, ["Step 1 of 5", "Step 2 of 5", "Step 3 of 5", "Step 4 of 5", "Step 5 of 5"]);
    st.screen = Screen::Setup(SetupPage::Restored);
    assert_eq!(st.setup_step_label(), None);
}

#[test]
fn back_is_there_from_step_two_on_and_goes_one_page_back() {
    let (mut st, db) = guide(Look::Modern);
    assert_eq!(st.setup_secondary_label(SetupPage::Welcome).as_deref(), Some("I have a backup"));
    for (page, back_to) in [(SetupPage::Storage, SetupPage::Welcome), (SetupPage::Lists, SetupPage::Storage), (SetupPage::Languages, SetupPage::Lists)] {
        at(&mut st, &db, page);
        assert_eq!(st.setup_secondary_label(page).as_deref(), Some("Back"), "{page:?}");
        tap_hit(&mut st, &db, SetupHit::Back);
        assert_eq!(st.screen, Screen::Setup(back_to));
        at(&mut st, &db, page);
    }
    assert_eq!(st.setup_secondary_label(SetupPage::Done).as_deref(), Some("Go to Library"));
}

#[test]
fn the_steps_have_a_title_and_no_explaining_sentence() {
    let (mut st, db) = guide(Look::Modern);
    for page in [SetupPage::Welcome, SetupPage::Storage, SetupPage::Lists, SetupPage::Languages, SetupPage::Done] {
        at(&mut st, &db, page);
        assert!(!AppState::setup_title(page).is_empty());
        assert_eq!(st.setup_body(page), "", "{page:?}: the title names the step; nothing more");
        let l = st.setup_layout();
        assert_eq!(l.body.h, 0.0, "{page:?}: no room is kept for a sentence");
    }
}

// ---- the honest end ----

#[test]
fn done_lists_what_was_chosen() {
    let (mut st, db) = guide(Look::Modern);
    st.settings.source_langs = vec!["en".into(), "ja".into()];
    st.setup_free_bytes = Some(48_000_000_000);
    at(&mut st, &db, SetupPage::Done);
    st.setup_free_bytes = Some(48_000_000_000);
    let rows = st.setup_done_rows();
    assert_eq!(rows.iter().map(|r| r.title).collect::<Vec<_>>(), ["Languages", "Extension lists", "Storage"]);
    assert_eq!(rows[0].desc, "English, Japanese");
    assert_eq!(rows[2].desc, "On this phone · 48 GB free");
    st.desktop = true;
    assert_eq!(st.setup_done_rows()[2].desc, "On this computer · 48 GB free");
    st.settings.auto_backup_folder = "/home/me/Manga".into();
    assert_eq!(st.setup_done_rows()[2].desc, "/home/me/Manga · 48 GB free");
    st.setup_free_bytes = None;
    assert_eq!(st.setup_done_rows()[2].desc, "/home/me/Manga");
}

#[test]
fn done_counts_a_list_as_added_only_once_it_has_loaded() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    assert_eq!(st.setup_done_rows()[1].desc, "None yet");
    assert_eq!(st.setup_done_rows()[1].mark, DoneMark::Empty);

    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loading);
    let row = st.setup_done_rows()[1].clone();
    assert_eq!(row.desc, "1 still loading");
    assert_eq!(row.mark, DoneMark::Spinner);

    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    let row = st.setup_done_rows()[1].clone();
    assert_eq!(row.desc, "1 added");
    assert_eq!(row.mark, DoneMark::Check);

    add_list(&mut st, &db, MediaKind::Anime, "https://a.example/index.min.json", ListStatus::Loading);
    let row = st.setup_done_rows()[1].clone();
    assert_eq!(row.desc, "1 added · 1 still loading");
    assert_eq!(row.mark, DoneMark::Spinner, "the spinner shows while anything loads");
}

#[test]
fn a_list_that_could_not_load_is_not_called_added() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Failed("HTTP 404".into()));
    let row = st.setup_done_rows()[1].clone();
    assert_eq!(row.desc, "None yet · 1 couldn't load");
    assert_eq!(row.mark, DoneMark::Empty);
}

#[test]
fn a_list_the_person_already_had_counts_as_added_only_once_it_has_loaded() {
    let (mut st, db) = guide(Look::Modern);
    db.add_repo("https://mine.example/index.min.json", "Mine").unwrap();
    st.repos = db.list_repos().unwrap();
    assert_eq!(st.setup_done_rows()[1].desc, "None yet", "never loaded: not added");
    st.repo_extensions = vec![RepoExtension { name: "S".into(), pkg: "p.s".into(), repo_base_url: "https://mine.example".into(), ..Default::default() }];
    assert_eq!(st.setup_done_rows()[1].desc, "1 added");
}

#[test]
fn the_note_about_loading_lists_shows_only_while_one_is_loading() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loading);
    assert_eq!(
        st.setup_done_note().as_deref(),
        Some("A list is still loading")
    );
    add_list(&mut st, &db, MediaKind::Anime, "https://a.example/index.min.json", ListStatus::Loading);
    assert_eq!(
        st.setup_done_note().as_deref(),
        Some("Lists are still loading")
    );
    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    st.on_setup_repo_loaded("https://a.example/index.min.json", None);
    assert_eq!(st.setup_done_note(), None, "everything loaded: no note");
}

#[test]
fn with_no_list_the_last_page_says_so_and_offers_add_a_list() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Done);
    assert!(st.setup_done_note().unwrap().starts_with("No sources yet"), "{:?}", st.setup_done_note());
    assert_eq!(st.setup_primary_label(SetupPage::Done), "Add a list");
    tap_hit(&mut st, &db, SetupHit::Next);
    assert!(db.load_settings().setup_done);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert_eq!(st.browse_subtab, BrowseSubTab::Extensions, "it opens where a list is added");
}

#[test]
fn with_a_list_added_the_main_button_is_open_browse() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loaded);
    at(&mut st, &db, SetupPage::Done);
    assert_eq!(st.setup_primary_label(SetupPage::Done), "Open Browse");
    tap_hit(&mut st, &db, SetupHit::Next);
    assert_eq!(st.screen, Screen::Main(MainTab::Browse));
    assert_eq!(st.browse_subtab, BrowseSubTab::Sources);
}

#[test]
fn a_list_still_loading_also_gets_open_browse() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loading);
    at(&mut st, &db, SetupPage::Done);
    assert_eq!(st.setup_primary_label(SetupPage::Done), "Open Browse");
}

#[test]
fn go_to_library_finishes_the_guide_in_the_library() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Done);
    tap_hit(&mut st, &db, SetupHit::GoLibrary);
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(db.load_settings().setup_done);
}

#[test]
fn only_a_loading_list_asks_the_screen_to_keep_redrawing() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Done);
    assert!(!st.setup_spinning(), "idle: nothing animates");
    st.screen = Screen::Setup(SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loading);
    st.screen = Screen::Setup(SetupPage::Done);
    assert!(st.setup_spinning());
    st.screen = Screen::Setup(SetupPage::Storage);
    assert!(!st.setup_spinning(), "only the last page shows the spinner");
    st.screen = Screen::Setup(SetupPage::Done);
    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    assert!(!st.setup_spinning());
}

#[test]
fn the_free_space_is_read_once_when_the_last_page_opens() {
    let (mut st, db) = guide(Look::Modern);
    st.setup_free_bytes = None;
    at(&mut st, &db, SetupPage::Done);
    assert!(st.setup_free_bytes.is_some() || !cfg!(unix), "the disk answered");
    assert_eq!(free_text(48_000_000_000), "48 GB");
    assert_eq!(free_text(900_000_000), "900 MB");
}

// ---- a restored backup ----

#[test]
fn the_restore_result_says_what_came_back() {
    let (mut st, _db) = guide(Look::Modern);
    st.setup_restored = Some(SetupRestored { manga: 386, anime: 2, categories: 4, sites: 2, ..Default::default() });
    assert_eq!(st.setup_restored_line(), "386 manga, 2 anime, 4 categories restored · 2 sites need installing");
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Install both");
    assert_eq!(st.setup_secondary_label(SetupPage::Restored).as_deref(), Some("Continue"));
    st.setup_restored = Some(SetupRestored { manga: 1, anime: 0, categories: 1, sites: 1, ..Default::default() });
    assert_eq!(st.setup_restored_line(), "1 manga, 1 category restored · 1 site needs installing");
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Install it");
    st.setup_restored = Some(SetupRestored { manga: 10, anime: 0, categories: 0, sites: 5, ..Default::default() });
    assert_eq!(st.setup_restored_line(), "10 manga restored · 5 sites need installing");
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Install all");
    st.setup_restored = Some(SetupRestored { manga: 3, anime: 0, categories: 0, sites: 0, ..Default::default() });
    assert_eq!(st.setup_restored_line(), "3 manga restored");
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Continue");
    assert_eq!(st.setup_secondary_label(SetupPage::Restored), None);
    st.setup_restored = Some(SetupRestored { manga: 0, anime: 0, categories: 0, sites: 0, ..Default::default() });
    assert_eq!(st.setup_restored_line(), "Nothing came back from that backup.");
}

fn restore_one(st: &mut AppState, db: &mut MangaDb, tag: &str) {
    let dir = std::env::temp_dir().join(format!("holo-setup-glass-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("b.tachibk");
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    assert!(st.create_backup(db, &file, false));
    st.restore_backup(db, &file, false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_restore_from_welcome_lands_on_the_result_with_the_real_counts() {
    let (mut st, mut db) = guide(Look::Modern);
    restore_one(&mut st, &mut db, "result");
    assert_eq!(st.screen, Screen::Setup(SetupPage::Restored));
    let r = st.setup_restored.clone().expect("the counts the restore had");
    assert_eq!((r.manga, r.anime), (1, 0));
    assert_eq!(r.sites, 1, "the one site the title needs is not installed");
    assert_eq!(st.setup_restored_line(), "1 manga restored · 1 site needs installing");
    assert_eq!(db.load_settings().setup_page, 3, "leaving the app here resumes on Languages");
    tap_hit(&mut st, &db, SetupHit::Continue);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Languages));
}

#[test]
fn back_from_the_restore_result_goes_to_welcome() {
    let (mut st, mut db) = guide(Look::Modern);
    restore_one(&mut st, &mut db, "back");
    st.handle_back(&db);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Welcome));
}

#[test]
fn install_asks_for_the_missing_sites_once_the_lists_have_loaded() {
    let (mut st, mut db) = guide(Look::Modern);
    restore_one(&mut st, &mut db, "install");
    st.repo_extensions.clear();
    st.cmds.clear();
    st.toast_until = None;
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { .. })));
    assert_eq!(st.setup_restored_status().as_deref(), Some("The lists are still loading. Try again in a moment."));
    assert_eq!(st.active_toast(), None, "the page says it, no toast");
    assert_eq!(st.screen, Screen::Setup(SetupPage::Restored), "it stays here");

    st.repo_extensions = vec![RepoExtension { name: "Site".into(), pkg: "p.site".into(), lang: "en".into(), code: 3, installed_code: 0, repo_base_url: "https://r.example".into(), apk: "s.apk".into(), source_ids: vec![5], ..Default::default() }];
    st.cmds.clear();
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::InstallExtension { pkg_name, .. } if pkg_name == "p.site")), "{:?}", st.cmds.len());
}

#[test]
fn a_restore_with_no_missing_site_has_a_single_continue_button() {
    let (mut st, _db) = guide(Look::Modern);
    st.screen = Screen::Setup(SetupPage::Restored);
    st.setup_restored = Some(SetupRestored { manga: 3, anime: 0, categories: 0, sites: 0, ..Default::default() });
    let l = st.setup_layout();
    assert!(l.secondary.is_none());
    assert!(st.setup_hits().iter().any(|(r, h)| *h == SetupHit::Next && *r == l.primary));
}

#[test]
fn the_restore_result_and_the_last_page_fit_a_small_phone_without_scrolling() {
    for (w, h) in [(360.0, 780.0), (330.0, 660.0)] {
        let (mut st, db) = guide(Look::Modern);
        st.width = w * D;
        st.height = h * D;
        st.top_ins = 24.0 * D;
        st.bot_ins = 0.0;
        st.screen = Screen::Setup(SetupPage::Restored);
        st.setup_restored = Some(SetupRestored { manga: 386, anime: 2, categories: 4, sites: 2, ..Default::default() });
        st.setup_lines = [1, 3, 1, 1];
        let l = st.setup_layout();
        assert!(l.content_bottom <= l.view_bottom, "{w}x{h}: the result fits");
        at(&mut st, &db, SetupPage::Done);
        add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loading);
        st.setup_lines = [2, 1, 2, 1];
        let l = st.setup_layout();
        assert!(l.content_bottom <= l.view_bottom, "{w}x{h}: the last page fits with its note");
        assert!(l.done_rows.iter().all(|r| r.y >= l.view_top && r.y + r.h <= l.view_bottom));
    }
}

// ---- fix round: look cards, copy, both sides, own files ----

#[test]
fn welcome_has_two_small_look_cards_between_the_words_and_the_step_line() {
    let (mut st, db) = guide(Look::Modern);
    assert_eq!(st.settings.look, Look::Modern, "a new reader starts on Modern");
    let l = st.setup_layout();
    for c in l.looks {
        assert!(c.y >= l.body.y + l.body.h && c.y + c.h <= l.counter.y, "a card sits between the words and the step line");
        assert!(c.x >= l.x && c.x + c.w <= l.x + l.w + 0.01);
    }
    assert!(l.looks[0].x + l.looks[0].w <= l.looks[1].x);
    for (i, look) in [Look::Classic, Look::Modern].into_iter().enumerate() {
        assert!(st.setup_hits().iter().any(|(r, h)| *h == SetupHit::Look(look) && *r == l.looks[i]));
    }
    tap_hit(&mut st, &db, SetupHit::Look(Look::Classic));
    assert_eq!(st.settings.look, Look::Classic);
    assert_eq!(db.load_settings().look, Look::Classic);
    tap_hit(&mut st, &db, SetupHit::Look(Look::Modern));
    assert_eq!(st.settings.look, Look::Modern);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Welcome));
}

#[test]
fn welcome_keeps_both_buttons_and_everything_on_screen_on_small_phones() {
    for look in [Look::Modern, Look::Classic] {
        for (w, h) in [(360.0, 720.0), (330.0, 660.0)] {
            let (mut st, _db) = guide(look);
            st.width = w * D;
            st.height = h * D;
            st.top_ins = 24.0 * D;
            st.bot_ins = 0.0;
            st.setup_lines = [2, 3, 1, 1];
            let l = st.setup_layout();
            assert!(l.content_bottom <= l.view_bottom, "{look:?} {w}x{h}: Welcome fits ({} past)", l.content_bottom - l.view_bottom);
            assert!(l.secondary.unwrap().y + l.secondary.unwrap().h <= st.height, "{look:?} {w}x{h}: both buttons on screen");
        }
    }
}

#[test]
fn the_welcome_page_is_a_title_and_the_two_looks() {
    let (st, _db) = guide(Look::Modern);
    assert_eq!(AppState::setup_title(SetupPage::Welcome), "Welcome to Holo Manga");
    assert_eq!(st.setup_body(SetupPage::Welcome), "");
}

fn ext(name: &str, kind: i32, ids: &[i64]) -> RepoExtension {
    RepoExtension { name: name.into(), pkg: format!("p.{name}"), kind, source_ids: ids.to_vec(), repo_base_url: "https://r.example".into(), apk: format!("{name}.apk"), code: 3, ..Default::default() }
}

fn restored_page(needed: &[i64]) -> (AppState, MangaDb) {
    let (mut st, db) = guide(Look::Modern);
    st.screen = Screen::Setup(SetupPage::Restored);
    st.setup_restored = Some(SetupRestored { manga: 3, anime: 1, sites: needed.len(), needed: needed.to_vec(), ..Default::default() });
    st.cmds.clear();
    (st, db)
}

fn installs(st: &AppState) -> Vec<String> {
    st.cmds.iter().filter_map(|c| match c { AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name.clone()), _ => None }).collect()
}

#[test]
fn install_covers_both_manga_and_anime_sites_and_the_page_says_what_started() {
    let (mut st, db) = restored_page(&[5, 6]);
    st.repo_extensions = vec![ext("a", 0, &[5]), ext("b", 1, &[6]), ext("c", 0, &[9])];
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert_eq!(installs(&st), ["p.a", "p.b"], "one of each side, nothing that is not needed");
    assert_eq!(st.setup_restored_status().as_deref(), Some("Installing 2 extensions for 2 sites."));
    assert_eq!(st.active_toast(), None);
}

#[test]
fn a_site_in_no_added_list_is_said_plainly() {
    let (mut st, db) = restored_page(&[5, 7]);
    st.repo_extensions = vec![ext("a", 0, &[5])];
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert_eq!(installs(&st), ["p.a"]);
    assert_eq!(st.setup_restored_status().as_deref(), Some("Installing 1 extension for 1 site. 1 site isn't in your lists."));

    let (mut st, db) = restored_page(&[5, 7]);
    st.repo_extensions = vec![ext("z", 0, &[1])];
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert!(installs(&st).is_empty());
    assert_eq!(st.setup_restored_status().as_deref(), Some("2 sites aren't in your lists."));
    assert_eq!(st.active_toast(), None, "no false toast");
}

#[test]
fn a_site_whose_extension_is_installed_is_not_said_to_be_missing_from_the_lists() {
    let (mut st, db) = restored_page(&[5, 7]);
    let mut a = ext("a", 0, &[5]);
    a.installed_code = 3;
    st.repo_extensions = vec![a, ext("b", 0, &[7])];
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert_eq!(installs(&st), ["p.b"], "only the one that is not installed");
    assert_eq!(st.setup_restored_status().as_deref(), Some("Installing 1 extension for 1 site. 1 site already has its extension installed."));

    // Nothing to install and nothing missing: said as it is.
    let (mut st, db) = restored_page(&[5]);
    let mut a = ext("a", 0, &[5]);
    a.installed_code = 3;
    st.repo_extensions = vec![a];
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert!(installs(&st).is_empty());
    let line = st.setup_restored_status().unwrap();
    assert!(!line.contains("isn't in your lists") && !line.contains("aren't in your lists"), "{line}");
}

#[test]
fn done_without_a_list_also_offers_read_my_own_files() {
    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Done);
    let l = st.setup_layout();
    let t = l.tertiary.expect("a third button");
    assert!(near(t.h, 44.0 * D) && t.y >= l.secondary.unwrap().y + l.secondary.unwrap().h);
    assert_eq!(st.setup_tertiary_label(SetupPage::Done).as_deref(), Some("Read my own files"));
    assert!(l.view_bottom <= l.primary.y);
    tap_hit(&mut st, &db, SetupHit::OwnFiles);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)));

    let (mut st, db) = guide(Look::Modern);
    at(&mut st, &db, SetupPage::Lists);
    add_list(&mut st, &db, MediaKind::Manga, "https://m.example/index.min.json", ListStatus::Loaded);
    at(&mut st, &db, SetupPage::Done);
    assert!(st.setup_layout().tertiary.is_none());
    assert_eq!(st.setup_tertiary_label(SetupPage::Done), None);
}

/// The app opened again in the middle of the guide: the lists added before are saved but their
/// extensions are not kept between runs, so the last page used to say "None yet".
fn reopened_at_the_last_page(urls: &[&str]) -> (AppState, MangaDb) {
    let db = MangaDb::open_in_memory().unwrap();
    for (i, u) in urls.iter().enumerate() {
        db.add_repo(u, &format!("List {i}")).unwrap();
    }
    db.save_settings(&AppSettings { setup_page: SetupPage::Done.index(), setup_done: false, ..AppSettings::default() }).unwrap();
    let mut st = AppState::new(D);
    st.width = W;
    st.height = H;
    st.load_from_db(&db);
    st.settings.look = Look::Modern;
    st.show_setup_if_needed();
    (st, db)
}

#[test]
fn done_counts_the_saved_lists_after_the_app_was_opened_again_in_the_guide() {
    let (mut st, _db) = reopened_at_the_last_page(&["https://m.example/index.min.json", "https://a.example/index.min.json"]);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Done));
    let asked: Vec<String> = st.cmds.iter().filter_map(|c| if let AppCmd::FetchRepoIndex { repo_url } = c { Some(repo_url.clone()) } else { None }).collect();
    assert_eq!(asked.len(), 2, "each saved list is asked again: {asked:?}");
    assert_eq!(st.setup_done_rows()[1].desc, "2 still loading", "not 'None yet' while they come");
    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    assert_eq!(st.setup_done_rows()[1].desc, "1 added · 1 still loading");
    st.on_setup_repo_loaded("https://a.example/index.min.json", None);
    let row = st.setup_done_rows()[1].clone();
    assert_eq!(row.desc, "2 added");
    assert_eq!(row.mark, DoneMark::Check);
    assert!(st.setup_done_note().is_none());
}

#[test]
fn a_saved_list_that_cannot_load_is_said_so_after_the_app_was_opened_again() {
    let (mut st, _db) = reopened_at_the_last_page(&["https://m.example/index.min.json", "https://a.example/index.min.json"]);
    st.on_setup_repo_loaded("https://m.example/index.min.json", None);
    st.on_setup_repo_loaded("https://a.example/index.min.json", Some("timeout".into()));
    assert_eq!(st.setup_done_rows()[1].desc, "1 added · 1 couldn't load");
}

#[test]
fn welcome_changes_app_language_without_changing_source_languages() {
    for look in [Look::Classic, Look::Modern] {
        let (mut st, db) = guide(look);
        let sources = st.settings.source_langs.clone();
        let l = st.setup_layout();
        assert!(l.app_language.y >= l.title.y + l.title.h);
        assert!(l.app_language.y + l.app_language.h <= l.looks[0].y);
        tap_hit(&mut st, &db, SetupHit::AppLanguage);
        let rows = st.choice_rows();
        let r = rows.iter().find(|(_, name, _)| name == "Bahasa Indonesia").unwrap().0;
        st.choice_tap(r.x + r.w / 2.0, r.y + r.h / 2.0, &db);
        assert_eq!(st.setup_primary_label(SetupPage::Welcome), "Mulai");
        assert_eq!(db.load_settings().app_language, "id");
        assert_eq!(st.settings.source_langs, sources);
        assert_eq!(st.screen, Screen::Setup(SetupPage::Welcome));
    }
}

#[test]
fn restored_install_all_shows_live_progress_auto_starts_after_repo_load_and_finishes_to_continue() {
    let (mut st, db) = restored_page(&[5, 7]);
    st.converted_extensions = true;
    st.repo_extensions.clear();
    st.repo_refresh.insert(OFFICIAL_LIST.into(), (0, true));
    st.cmds.clear();

    // Tapping Install all while repo lists are still downloading queues a pending install.
    tap_hit(&mut st, &db, SetupHit::InstallRestored);
    assert!(st.setup_restored.as_ref().unwrap().pending_install);
    assert!(st.setup_restored.as_ref().unwrap().show_progress_card());
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Loading lists...");
    let l = st.setup_layout();
    assert!(l.restored_card.h > 0.0);
    assert!(l.restored_card.y >= l.body.y + l.body.h, "progress card must sit cleanly below title/body");
    assert!(l.restored_card.y + l.restored_card.h <= l.primary.y, "progress card must clear primary button");

    // Repo list arrives (with an incompatible .apk + two compatible .js extensions): auto-starts JS installs only.
    let mut apk_bad = ext("bad", 0, &[5]);
    apk_bad.apk = "bad.apk".into();
    let mut js_a = ext("alpha", 0, &[5]);
    js_a.apk = "alpha.js".into();
    let mut js_b = ext("beta", 0, &[7]);
    js_b.apk = "beta.js".into();
    st.repo_extensions = vec![apk_bad, js_a, js_b];
    st.on_setup_repo_loaded(OFFICIAL_LIST, None);

    assert_eq!(installs(&st), ["p.alpha", "p.beta"]);
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Installing 0/2...");
    assert!(st.setup_restored.as_ref().unwrap().is_installing());

    // First extension finishes -> live counter advances to 1/2.
    st.on_extension_installed("p.alpha", true, "3");
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Installing 1/2...");
    assert_eq!(st.setup_restored.as_ref().unwrap().install_done, 1);

    // Second extension finishes -> switches to Continue and hides duplicate secondary Continue.
    st.on_extension_installed("p.beta", true, "3");
    assert!(st.setup_restored.as_ref().unwrap().install_finished());
    assert_eq!(st.setup_primary_label(SetupPage::Restored), "Continue");
    assert_eq!(st.setup_secondary_label(SetupPage::Restored), None);

    // Tapping primary Continue moves on to Languages.
    let p = st.setup_layout().primary;
    st.setup_tap(p.x + p.w * 0.5, p.y + p.h * 0.5, &db);
    assert_eq!(st.screen, Screen::Setup(SetupPage::Languages));
}
