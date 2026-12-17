use super::*;

#[test]
fn rtl_tap_zones_and_chapter_progress_work() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 99,
            url: "/m/1".into(),
            title: "Test Manga".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "/c/2".into(), name: "Ch 2".into(), ..Default::default() },
            ChapterItem { url: "/c/1".into(), name: "Ch 1".into(), ..Default::default() },
        ],
        100,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), chs, 1);
    st.on_page_list_loaded(
        99,
        "/c/1",
        vec![
            PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
            PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
        ],
        None,
        200,
        &db,
    );
    assert_eq!(st.reader.as_ref().unwrap().current_page, 0);
    st.on_touch(0, 100.0, 1200.0, 300, &db);
    st.on_touch(2, 100.0, 1200.0, 350, &db);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 1);
    let updated = db.list_chapters(m.id).unwrap();
    assert!(updated[1].read);
}

#[test]
fn library_sort_and_migration_work() {
    let db = MangaDb::open_in_memory().unwrap();
    let m1 = db
        .upsert_manga(&MangaItem {
            source_id: 1,
            url: "/a".into(),
            title: "Alpha".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(
        m1.id,
        &[
            ChapterItem { url: "/a/2".into(), name: "Ch 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/a/1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        10,
    )
    .unwrap();
    let chs = db.list_chapters(m1.id).unwrap();
    db.set_chapter_read(chs[1].id, true).unwrap();

    let new_m = MangaItem { source_id: 2, url: "/a-new".into(), title: "Alpha".into(), ..Default::default() };
    let new_chs = vec![
        ChapterItem { url: "/n/2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
        ChapterItem { url: "/n/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
    ];
    let migrated = db.migrate_manga(m1.id, &new_m, &new_chs, true, true, true, 20).unwrap();
    assert_eq!(migrated.source_id, 2);
    assert_eq!(migrated.unread_count, 1);
    let lib = db.list_library(None, "", 0).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].source_id, 2);
}

#[test]
fn deduplicate_chapters_collapses_scanlators_and_preserves_progress() {
    let chs = vec![
        ChapterItem {
            id: 1,
            url: "/c2-a".into(),
            name: "Ch. 2".into(),
            scanlator: "Group A".into(),
            chapter_number: 2.0,
            date_upload: 100,
            read: false,
            ..Default::default()
        },
        ChapterItem {
            id: 2,
            url: "/c2-b".into(),
            name: "Chapter 2".into(),
            scanlator: "Group B".into(),
            chapter_number: 2.0,
            date_upload: 200,
            read: true,
            last_page_read: 18,
            ..Default::default()
        },
        ChapterItem {
            id: 3,
            url: "/c1-a".into(),
            name: "Ch. 1".into(),
            scanlator: "Group A".into(),
            chapter_number: 1.0,
            date_upload: 50,
            read: false,
            ..Default::default()
        },
        ChapterItem {
            id: 4,
            url: "/c1-b".into(),
            name: "Ch. 1".into(),
            scanlator: "Group B".into(),
            chapter_number: 1.0,
            date_upload: 90,
            read: false,
            ..Default::default()
        },
    ];
    let deduped = deduplicate_chapters(&chs);
    assert_eq!(deduped.len(), 2);
    assert_eq!(deduped[0].id, 2);
    assert!(deduped[0].read);
    assert_eq!(deduped[1].id, 4);

    // Ensure "Vol.12 Ch.106" vs "Vol.12 Ch.105" with chapter_number = -1.0 parses Ch.106/105 (NOT Vol.12!)
    let vol_chs = vec![
        ChapterItem { id: 10, url: "/106a".into(), name: "Vol.12 Ch.106".into(), scanlator: "Group A".into(), chapter_number: -1.0, ..Default::default() },
        ChapterItem { id: 11, url: "/106b".into(), name: "Vol.12 Ch.106 - Finale".into(), scanlator: "Group B".into(), chapter_number: -1.0, ..Default::default() },
        ChapterItem { id: 12, url: "/105a".into(), name: "Vol.12 Ch.105".into(), scanlator: "Group A".into(), chapter_number: -1.0, ..Default::default() },
    ];
    let vol_dedup = deduplicate_chapters(&vol_chs);
    assert_eq!(vol_dedup.len(), 2);
    assert_eq!(vol_dedup[0].name.contains("106"), true);
    assert_eq!(vol_dedup[1].name.contains("105"), true);
}

#[test]
fn downloaded_chapters_filter_library_and_open_offline() {
    let db = MangaDb::open_in_memory().unwrap();
    let m1 = db
        .upsert_manga(&MangaItem {
            source_id: 99,
            url: "/dl-manga".into(),
            title: "Downloaded Title".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let m2 = db
        .upsert_manga(&MangaItem {
            source_id: 99,
            url: "/online-manga".into(),
            title: "Online Only".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(
        m1.id,
        &[ChapterItem { url: "/c1".into(), name: "Ch 1".into(), chapter_number: 1.0, ..Default::default() }],
        100,
    )
    .unwrap();
    let ch = db.list_chapters(m1.id).unwrap().pop().unwrap();
    let tmp_dir = std::env::temp_dir().join(format!("holo_dl_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    db.set_chapter_downloaded(ch.id, tmp_dir.to_str().unwrap()).unwrap();

    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    assert!(st.downloaded_manga_ids.contains(&m1.id));
    assert!(!st.downloaded_manga_ids.contains(&m2.id));

    st.settings.downloaded_only = true;
    let vis = st.visible_library();
    assert_eq!(vis.len(), 1);
    assert_eq!(vis[0].id, m1.id);

    let chs = db.list_chapters(m1.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m1, chs, 0);
    assert!(st.cmds.iter().any(|c| matches!(
        c,
        AppCmd::LoadDownloadedPages { downloaded_path, .. } if downloaded_path == tmp_dir.to_str().unwrap()
    )));
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn dual_page_pinch_zoom_and_pan_work() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 2504.0;
    st.height = 2256.0;
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 99,
            url: "/dual".into(),
            title: "Dual Test".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(
        m.id,
        &[ChapterItem { url: "/c/1".into(), name: "Ch 1".into(), ..Default::default() }],
        100,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 0);
    st.on_page_list_loaded(
        99,
        "/c/1",
        vec![
            PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
            PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
            PageInfo { index: 2, url: "p2".into(), image_url: "i2".into() },
        ],
        None,
        200,
        &db,
    );
    {
        let r = st.reader.as_mut().unwrap();
        r.page_sizes.insert(0, (836, 1200));
        r.page_sizes.insert(1, (836, 1200));
        r.hud_visible = false;
    }
    assert!(st.is_dual_page_active());

    // Simulate incremental Android ScaleGestureDetector factors zooming in on right page
    st.on_pinch(0, 1.0, 1800.0, 600.0);
    for _ in 0..8 {
        st.on_pinch(1, 1.09, 1800.0, 600.0);
    }
    st.on_pinch(2, 1.0, 1800.0, 600.0);

    let r = st.reader.as_ref().unwrap();
    assert!(r.zoom > 1.9, "expected accumulated zoom > 1.9, got {}", r.zoom);
    assert!(r.pan_x < 0.0, "expected focal zoom on right page to pan left, got {}", r.pan_x);

    // Single-tap on outer edge while zoomed must NOT turn the page
    st.on_touch(0, 100.0, 1000.0, 400, &db);
    st.on_touch(2, 100.0, 1000.0, 450, &db);
    assert_eq!(st.reader.as_ref().unwrap().current_page, 0);

    // Double-tap anywhere while zoomed zooms cleanly back out to 1.0
    st.on_touch(0, 100.0, 1000.0, 520, &db);
    st.on_touch(2, 100.0, 1000.0, 560, &db);
    let r = st.reader.as_ref().unwrap();
    assert_eq!(r.zoom, 1.0);
    assert_eq!(r.pan_x, 0.0);
    assert_eq!(r.pan_y, 0.0);
    assert_eq!(r.current_page, 0);
}

#[test]
fn private_library_lock_unlock_manual_refresh_and_no_history() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.load_from_db(&db);
    assert!(!st.private_vault_exists);

    // Request Private Library before vault setup -> prompts setup
    st.request_private_unlock(PendingPrivateAction::OpenPrivateLibrary);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PromptPrivateSetup { .. })));
    st.cmds.clear();

    // Create password -> unlocks and opens PrivateLibrary with FLAG_SECURE
    st.on_private_password_submit(1, "pass1234".into(), "".into(), &db);
    assert!(st.private_vault_exists);
    assert!(st.private_unlocked);
    assert_eq!(st.screen, Screen::PrivateLibrary);
    assert!(st.last_secure_screen);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetSecureScreen(true))));

    // Add private manga and verify it stays isolated from normal library & global sync
    let pm = db
        .upsert_manga(&MangaItem {
            source_id: 99,
            url: "/priv/1".into(),
            title: "Private Title".into(),
            in_library: true,
            is_private: true,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(
        pm.id,
        &[ChapterItem { url: "/pc/1".into(), name: "Ch 1".into(), ..Default::default() }],
        100,
    )
    .unwrap();
    st.load_from_db(&db);
    assert!(st.library.is_empty());
    assert_eq!(st.private_library.len(), 1);
    assert_eq!(st.queue_library_sync(), 0);

    // Opening private manga detail must NOT auto-fetch; manual refresh DOES fetch
    st.cmds.clear();
    st.open_manga_detail(pm.clone(), &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { .. })));
    st.refresh_detail_manga();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchChapters { source_id: 99, .. })));

    // Reading private manga saves chapter progress without adding history
    let chs = db.list_chapters(pm.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(pm.clone(), chs, 0);
    st.on_page_list_loaded(
        99,
        "/pc/1",
        vec![
            PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
            PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
        ],
        None,
        200,
        &db,
    );
    st.save_reader_progress(500, &db);
    assert!(db.list_history(10, 0).unwrap().is_empty());

    // Locking clears in-memory private state, exits private screens, and clears FLAG_SECURE
    st.cmds.clear();
    st.lock_private_library(&db);
    assert!(!st.private_unlocked);
    assert!(st.private_library.is_empty());
    assert!(st.private_master_key.is_none());
    assert!(st.reader.is_none());
    assert!(st.detail_manga.is_none());
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    assert!(!st.last_secure_screen);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetSecureScreen(false))));
}

#[test]
fn two_page_chapter_in_dual_page_spread_marks_read_when_finished() {
    let db = MangaDb::open_in_memory().unwrap();
    let m = db
        .upsert_manga(&MangaItem { source_id: 1, url: "/m/dual".into(), title: "Dual".into(), in_library: true, ..Default::default() })
        .unwrap();
    db.refresh_chapters(
        m.id,
        &[ChapterItem { url: "/c/2p".into(), name: "Chapter 2".into(), chapter_number: 2.0, ..Default::default() }],
        100,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    let mut st = AppState::new(1.0);
    st.width = 1280.0;
    st.height = 800.0;
    st.settings.auto_dual_page = true;
    st.settings.reader_hint_seen = true;
    st.open_reader(m.clone(), chs, 0);
    st.on_page_list_loaded(
        1,
        "/c/2p",
        vec![
            PageInfo { index: 0, url: "p0".into(), image_url: "i0".into() },
            PageInfo { index: 1, url: "p1".into(), image_url: "i1".into() },
        ],
        None,
        100,
        &db,
    );
    assert!(st.is_dual_page_active());
    assert!(st.reader_step_page(1, 200, &db));
    assert!(st.reader.as_ref().unwrap().end_card);
    let after = db.list_chapters(m.id).unwrap();
    assert!(after[0].read, "2-page chapter in dual spread must be marked read when advancing to Finished");
    assert_eq!(after[0].last_page_read, 1);
    st.refresh_reader_texts();
    assert!(st.reader_texts.1.is_empty(), "Finished screen hides corner page count");
}

#[test]
fn about_library_stats_combines_manga_and_anime_counts() {
    let mut st = AppState::new(1.0);
    st.library = vec![MangaItem::default(); 2];
    st.other_side_count = 1;
    let rows = st.settings_rows(SettingsSection::About);
    let stats = rows.iter().find(|r| r.0 == "Library stats").expect("Library stats row");
    assert!(stats.1.starts_with("3 titles"), "expected combined count, got: {}", stats.1);
}
