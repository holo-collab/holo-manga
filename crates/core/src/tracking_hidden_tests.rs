//! Tracking is invisible until a list site is signed in. With none signed in, walk the pages,
//! the title page and its lists, the menus and every sheet and panel in both looks, on a phone
//! and a computer, with and without links brought back by a restored backup: the only tracking
//! words are the Settings row "Tracking" and its page's own rows, nothing is asked of a shell,
//! and the restored links change nothing that shows.

#[cfg(feature = "samples")]
use super::modal_samples::{modal_sample, SampleSetup};
use super::tracking_tests::{finish_chapter, link, reading, tracking_cmds};
use super::*;
use holo_track::store;
use holo_track::trackers::{ANILIST, BANGUMI, COMICK, HIKKA, KITSU, MANGABAKA, MANGAUPDATES, MYANIMELIST, SHIKIMORI};

#[derive(Clone, Copy, Debug)]
struct Dev {
    look: Look,
    desktop: bool,
}

fn devices() -> Vec<Dev> {
    let mut v = Vec::new();
    for look in [Look::Modern, Look::Classic] {
        for desktop in [false, true] {
            v.push(Dev { look, desktop });
        }
    }
    v
}

/// The words a person could meet that name tracking in any way.
fn has_tracking_word(s: &str) -> bool {
    let l = s.to_lowercase();
    if l.contains("diy cloud sync") {
        return false;
    }
    ["track", "anilist", "myanimelist", "kitsu", "mangaupdates", "shikimori", "bangumi", "komga", "kavita", "suwayomi", "hikka", "mangabaka", "comick", "sync", "list site", "sign in to"].iter().any(|w| l.contains(w))
}

/// A library with one manga and one anime, with the links of a restored backup when asked.
fn world(dev: Dev, links: bool) -> (MangaDb, AppState, Vec<MangaItem>) {
    let mut db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if dev.desktop { 1.0 } else { 2.0 });
    st.desktop = dev.desktop;
    st.width = if dev.desktop { 1280.0 } else { 780.0 };
    st.height = if dev.desktop { 733.0 } else { 1688.0 };
    st.settings.look = dev.look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.select_tip_seen = true;
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }, SourceInfo { id: 6, name: "A".into(), lang: "en".into(), kind: 1, ..Default::default() }];
    let make = |db: &MangaDb, title: &str, kind: i32, source_id: i64| {
        let m = db.upsert_manga(&MangaItem { source_id, url: format!("/{title}"), title: title.into(), kind, in_library: true, ..Default::default() }).unwrap();
        db.set_in_library(m.id, true, 0).unwrap();
        m
    };
    if links {
        // The links come the way they do in life: inside a backup that is restored.
        let src = MangaDb::open_in_memory().unwrap();
        for (title, kind, source_id) in [("Frieren", 0, 5), ("Frieren Season 2", 1, 6)] {
            let m = make(&src, title, kind, source_id);
            for tracker in [ANILIST, MYANIMELIST, HIKKA, MANGABAKA, COMICK, 987_654] {
                store::save_link(src.conn(), m.id, &link(tracker, 12.0, 0)).unwrap();
            }
        }
        let path = std::env::temp_dir().join(format!("holo-hidden-restore-{}-{}.tachibk", std::process::id(), dev.desktop as u8 + 2 * (dev.look == Look::Classic) as u8));
        crate::backup::create_tachibk_file(&src, &path).unwrap();
        st.restore_backup(&mut db, &path, false);
        let _ = std::fs::remove_file(&path);
    } else {
        make(&db, "Frieren", 0, 5);
        make(&db, "Frieren Season 2", 1, 6);
    }
    st.load_from_db(&db);
    let titles: Vec<MangaItem> = ["Frieren", "Frieren Season 2"]
        .iter()
        .map(|t| {
            let id: i64 = db.conn().query_row("SELECT id FROM manga WHERE title = ?1", [t], |r| r.get(0)).unwrap();
            db.get_manga_by_id(id).unwrap().unwrap()
        })
        .collect();
    if links {
        for m in &titles {
            assert_eq!(db.list_tracks(m.id).unwrap().len(), 6, "{}: the restored links are there as data", m.title);
        }
    }
    st.cmds.clear();
    (db, st, titles)
}

/// What the person's eyes meet in the title page and its three lists, as plain text.
fn title_words(st: &mut AppState, db: &MangaDb, m: &MangaItem) -> Vec<String> {
    st.open_manga_detail(m.clone(), db);
    st.detail_loading = false;
    let mut out = vec![format!("{:?}", st.title_action_buttons().iter().map(|(_, b)| *b).collect::<Vec<_>>()), format!("{:?}", st.title_flow())];
    for menu in [TitleMenu::More, TitleMenu::Download, TitleMenu::Filter] {
        if menu == TitleMenu::More {
            st.open_more_menu(db);
        } else {
            st.open_title_menu(menu);
        }
        out.extend(st.title_menu_items().into_iter().map(|i| format!("{} {:?}", i.label, i.act)));
        st.title_menu = None;
    }
    // The picking bar of the chapters.
    let ids = st.detail_chapters.iter().map(|c| c.id).collect();
    st.chapter_selection = Some(ChapterSelection { ids, anchor: None, keep: false });
    out.extend(st.selection_actions().into_iter().map(|a| format!("{:?} {}", a, a.label_for(st.desktop, m.kind == 1))));
    st.chapter_selection = None;
    out
}

/// Every Settings page's title, note and rows, the library tray and the cover menu.
fn page_words(st: &mut AppState, db: &MangaDb, titles: &[MangaItem], _look: Look) -> Vec<String> {
    let mut out = Vec::new();
    for sec in SettingsSection::HUB.into_iter().chain([SettingsSection::AiService, SettingsSection::Torrentio, SettingsSection::About]) {
        out.push(sec.title().into());
        for (t, d, _) in st.settings_rows(sec) {
            out.push(t);
            out.push(d);
        }
    }
    out.extend(st.tray_actions().iter().map(|a| format!("{a:?}")));
    let from = Rect::new(0.0, 0.0, 100.0, 100.0);
    st.screen = Screen::Main(MainTab::Library);
    st.open_cover_menu(titles[0].clone(), from);
    out.extend(st.cover_menu_items().into_iter().map(|i| format!("{} {:?}", i.label, i.act)));
    st.cover_menu = None;
    for t in titles {
        out.extend(title_words(st, db, t));
    }
    out
}

/// The words of Settings' Tracking row and its page's own rows: all the person may see.
fn allowed(st: &AppState, _look: Look) -> Vec<String> {
    let mut v = vec![SettingsSection::Tracking.title().to_string()];
    for (t, d, _) in st.settings_rows(SettingsSection::Tracking) {
        v.push(t);
        v.push(d);
    }
    v
}

#[test]
fn signed_out_no_tracking_word_shows_outside_its_settings_page() {
    for dev in devices() {
        for links in [false, true] {
            let (db, mut st, titles) = world(dev, links);
            assert!(!st.tracking_on());
            let ok = allowed(&st, dev.look);
            assert!(ok.iter().any(|w| w == "Tracking"), "the Settings row exists: {ok:?}");
            let mut words = page_words(&mut st, &db, &titles, dev.look);
            words.extend(super::torrentio_hidden_tests::every_label(&mut st));
            assert!(words.iter().any(|w| w == "Frieren" || w.contains("Library")), "the words were really collected");
            let bad: Vec<&String> = words.iter().filter(|w| has_tracking_word(w) && !ok.contains(w)).collect();
            assert!(bad.is_empty(), "{dev:?} links={links}: {bad:?}");
        }
    }
}

#[test]
fn stage_three_sites_leave_no_trace_while_signed_out() {
    for dev in devices() {
        for links in [false, true] {
            let (db, mut st, titles) = world(dev, links);
            st.tracking.usable = vec![ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI];
            assert!(!st.tracking_on());
            let ok = allowed(&st, dev.look);
            assert!(ok.iter().any(|w| w == "MangaUpdates"), "the Tracking page lists it: {ok:?}");
            let words = page_words(&mut st, &db, &titles, dev.look);
            let bad: Vec<&String> = words.iter().filter(|w| has_tracking_word(w) && !ok.contains(w)).collect();
            assert!(bad.is_empty(), "{dev:?} links={links}: {bad:?}");
            // Only the Settings row and the Tracking page name a site.
            for sec in SettingsSection::HUB.into_iter().filter(|s| *s != SettingsSection::Tracking) {
                for (t, d, _) in st.settings_rows(sec) {
                    assert!(!has_tracking_word(&t) && !has_tracking_word(&d), "{sec:?}: {t} {d}");
                }
            }
            for m in &titles {
                st.open_manga_detail(m.clone(), &db);
                st.detail_loading = false;
                assert!(!st.tracking_button_shown() && st.title_tracking_button().is_none());
                st.open_tracking_sheet(&db);
                assert!(st.modal_shape().is_none());
            }
        }
    }
}

#[test]
fn stage_five_sites_leave_no_trace_while_signed_out() {
    for dev in devices() {
        for links in [false, true] {
            let (db, mut st, titles) = world(dev, links);
            st.tracking.usable = holo_track::known().iter().copied().filter(|t| !holo_track::self_hosted(*t)).collect();
            assert!(!st.tracking_on());
            let ok = allowed(&st, dev.look);
            assert!(ok.iter().any(|w| w == "Comick"), "the Tracking page lists it: {ok:?}");
            let words = page_words(&mut st, &db, &titles, dev.look);
            let bad: Vec<&String> = words.iter().filter(|w| has_tracking_word(w) && !ok.contains(w)).collect();
            assert!(bad.is_empty(), "{dev:?} links={links}: {bad:?}");
            // Only the Settings row and the Tracking page name a site.
            for sec in SettingsSection::HUB.into_iter().filter(|s| *s != SettingsSection::Tracking) {
                for (t, d, _) in st.settings_rows(sec) {
                    assert!(!has_tracking_word(&t) && !has_tracking_word(&d), "{sec:?}: {t} {d}");
                }
            }
            for m in &titles {
                st.open_manga_detail(m.clone(), &db);
                st.detail_loading = false;
                assert!(!st.tracking_button_shown() && st.title_tracking_button().is_none());
                st.open_tracking_sheet(&db);
                assert!(st.modal_shape().is_none());
            }
        }
    }
}

#[test]
fn signed_out_the_settings_row_is_the_only_trace_and_it_says_only_its_name() {
    for dev in devices() {
        let (_, st, _) = world(dev, true);
        let rows: Vec<String> = SettingsSection::HUB.iter().filter(|s| has_tracking_word(s.title())).map(|s| s.title().to_string()).collect();
        assert_eq!(rows, vec!["Tracking".to_string()], "{dev:?}");
        // Its page lists only what this build can sign in to: nothing here.
        assert!(st.settings_rows(SettingsSection::Tracking).is_empty());
    }
}

#[test]
fn signed_out_no_tracking_panel_can_be_opened() {
    for dev in devices() {
        let (db, mut st, titles) = world(dev, true);
        for m in &titles {
            st.open_manga_detail(m.clone(), &db);
            st.detail_loading = false;
            assert!(!st.tracking_button_shown());
            st.open_tracking_sheet(&db);
            assert!(st.modal_shape().is_none(), "{dev:?}: no sheet");
            st.open_more_menu(&db);
            assert!(!st.title_menu_items().iter().any(|i| i.act == TitleAct::Tracking));
            st.title_menu = None;
            // Nothing of tracking on the page itself: no button, no rect, nothing to hover.
            assert!(st.title_tracking_button().is_none(), "{dev:?}: no Tracking button while signed out");
            let f = st.title_flow();
            assert!((f.third.w, f.third.h) == (0.0, 0.0) && !f.third_short);
            for (x, y) in [(10.0, 10.0), (st.width * 0.5, st.height * 0.5), (st.width - 5.0, st.height - 5.0)] {
                assert!(!st.tracking_panel_tap(x, y, &db));
            }
            assert!(!st.tracking_panel_dismiss());
            assert!(st.tracking_panel().is_none() && st.tracking_alert().is_none());
        }
        assert!(tracking_cmds(&mut st).is_empty(), "{dev:?}: looking asks nothing of tracking");
    }
}

#[test]
fn signed_out_nothing_is_asked_of_any_shell() {
    let dir = std::env::temp_dir().join(format!("holo-hidden-empty-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    for links in [false, true] {
        // Start: the files are read, nothing else.
        let (db, mut st, titles) = world(Dev { look: Look::Modern, desktop: false }, links);
        st.on_tracking_start(&dir, Vec::new(), &db);
        assert!(!st.tracking_on());
        assert!(tracking_cmds(&mut st).is_empty());
        // Reading, with links on the title.
        let rdb = MangaDb::open_in_memory().unwrap();
        let (mut rst, m) = reading(&rdb, false, 5.0);
        for t in [ANILIST, MYANIMELIST] {
            store::save_link(rdb.conn(), m.id, &link(t, 1.0, 0)).unwrap();
        }
        finish_chapter(&mut rst, &rdb);
        // Mark read from every place.
        rst.mark_titles_read(&[m.clone()], &rdb);
        rst.run_selection_action(SelAction::MarkRead, &rdb);
        assert!(tracking_cmds(&mut rst).is_empty(), "links={links}");
        assert_eq!(store::waiting(rdb.conn()).unwrap(), 0);
        // Watching.
        let (pdb, mut pst) = super::media_bars_tests::player(Look::Modern);
        let pm = pst.player.as_ref().unwrap().manga.clone();
        store::save_link(pdb.conn(), pm.id, &link(ANILIST, 0.0, 0)).unwrap();
        {
            let p = pst.player.as_mut().unwrap();
            p.started = true;
            p.position_ms = 1_440_000;
        }
        pst.player_progress(&pdb, false);
        assert!(tracking_cmds(&mut pst).is_empty());
        assert_eq!(store::waiting(pdb.conn()).unwrap(), 0);
        // Moving a title to another source takes its links and asks nothing.
        let new = db.upsert_manga(&MangaItem { source_id: 6, url: "/moved".into(), title: "Moved".into(), ..Default::default() }).unwrap();
        db.migrate_manga(titles[0].id, &new, &[], true, true, false, 1000).unwrap();
        assert!(tracking_cmds(&mut st).is_empty());
        assert_eq!(store::waiting(db.conn()).unwrap(), 0);
        assert!(store::log_rows(db.conn(), 10).unwrap().is_empty(), "nothing is logged either");
    }
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn restored_links_change_nothing_signed_out() {
    for dev in devices() {
        let (db0, mut st0, t0) = world(dev, false);
        let (db1, mut st1, t1) = world(dev, true);
        assert_eq!(page_words(&mut st0, &db0, &t0, dev.look), page_words(&mut st1, &db1, &t1, dev.look), "{dev:?}");
        for sec in SettingsSection::HUB {
            assert_eq!(st0.settings_rows(sec), st1.settings_rows(sec), "{dev:?} {sec:?}");
        }
    }
}

#[test]
fn signed_in_the_tracking_screens_carry_no_addon_words() {
    let (db, mut st, titles) = world(Dev { look: Look::Modern, desktop: false }, true);
    st.tracking.usable = vec![ANILIST, MYANIMELIST];
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    let anime = titles.iter().find(|m| m.kind == 1).unwrap().clone();
    st.open_manga_detail(anime, &db);
    st.detail_loading = false;
    let bad = |s: &str| {
        let l = s.to_lowercase();
        ["torrentio", "torrent", "sharers"].iter().any(|w| l.contains(w))
    };
    assert!(st.title_tracking_button().is_some(), "the Tracking button is on the page");
    st.open_more_menu(&db);
    let more: Vec<String> = st.title_menu_items().into_iter().map(|i| i.label).collect();
    assert!(!more.iter().any(|l| l.starts_with("Tracking")), "one way in, not two: {more:?}");
    st.title_menu = None;
    st.open_tracking_sheet(&db);
    let mut words: Vec<String> = st.tracking_panel().unwrap().rows.iter().flat_map(|r| [r.name.clone(), r.sub.clone()]).collect();
    // The sign-in panel and the questions.
    st.tracking_panel_dismiss();
    words.extend(page_words_of_sign_in(&mut st, &db));
    assert!(words.iter().all(|w| !bad(w)), "{:?}", words.iter().filter(|w| bad(w)).collect::<Vec<_>>());
}

/// The sign-in panel and the questions, for a signed-in app.
fn page_words_of_sign_in(st: &mut AppState, db: &MangaDb) -> Vec<String> {
    let mut out = Vec::new();
    st.tracking_sign_in(MYANIMELIST);
    out.extend(st.tracking_panel().unwrap().rows.iter().map(|r| r.name.clone()));
    st.tracking_panel_dismiss();
    st.on_tracking_row(0, db);
    if let Some(a) = st.tracking_alert() {
        out.extend([a.title, a.text, a.go.to_string()]);
    }
    st.tracking.question = None;
    out
}

#[cfg(feature = "samples")]
#[test]
fn signed_out_every_sample_is_free_of_tracking_unless_it_is_a_tracking_one() {
    let tracking_kinds = [ModalKind::TrackSignIn, ModalKind::TrackQuestion, ModalKind::TrackSheet, ModalKind::TrackDetail, ModalKind::TrackSearch];
    for dev in devices() {
        let s = SampleSetup { look: dev.look, frosted: true, width: if dev.desktop { 1280.0 } else { 780.0 }, height: if dev.desktop { 733.0 } else { 1688.0 }, density: if dev.desktop { 1.0 } else { 2.0 }, desktop: dev.desktop };
        for kind in ModalKind::ALL {
            let (db, mut st) = modal_sample(kind, s);
            assert!(st.modal_shape().is_some(), "{dev:?} {kind:?}");
            if tracking_kinds.contains(&kind) {
                assert_eq!(st.modal_shape().map(|(k, _)| k), Some(kind));
                continue;
            }
            assert!(!format!("{kind:?}").to_lowercase().contains("track"), "{kind:?}");
            assert!(!st.tracking_on(), "{dev:?} {kind:?}");
            assert!(st.tracking_panel().is_none() && st.tracking_alert().is_none(), "{dev:?} {kind:?}");
            let mut words: Vec<String> = st.title_menu_items().into_iter().map(|i| i.label).collect();
            words.extend(st.cover_menu_items().into_iter().map(|i| i.label));
            words.extend(st.choice_rows().into_iter().map(|r| r.1));
            let bad: Vec<&String> = words.iter().filter(|w| has_tracking_word(w)).collect();
            assert!(bad.is_empty(), "{dev:?} {kind:?}: {bad:?}");
            assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::Tracking(_) | AppCmd::OpenInBrowser { .. } | AppCmd::ScheduleTrackingJob { .. })));
            let _ = &db;
        }
    }
}

#[test]
fn signed_out_the_log_and_the_library_cannot_be_opened_and_ask_nothing() {
    for dev in devices() {
        for links in [false, true] {
            let (db, mut st, _) = world(dev, links);
            st.screen = Screen::SettingsSub(SettingsSection::Tracking);
            st.open_tracking_log(&db);
            st.open_tracking_link_library(&db);
            assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Tracking), "{dev:?}");
            assert!(st.tracking_page_rows().is_empty(), "{dev:?}: no rows to show");
            assert!(tracking_cmds(&mut st).is_empty(), "{dev:?}: nothing is asked of a shell");
            assert!(st.tracking_rows().iter().all(|r| r.0 != "Sync log" && r.0 != "Link library"), "{dev:?}");
        }
    }
}

#[test]
fn an_installed_extension_with_its_switch_off_leaves_no_trace() {
    for dev in devices() {
        let (db, mut st, titles) = world(dev, false);
        // Komga's extension is installed (under a plain name); its switch was never turned on.
        st.sources.push(SourceInfo { id: 42, name: "Library server".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://k.test".into(), ..Default::default() });
        assert!(!st.tracking_on());
        let ok = allowed(&st, dev.look);
        assert!(ok.iter().any(|w| w == "Komga"), "the Tracking page lists the switch: {ok:?}");
        let words = page_words(&mut st, &db, &titles, dev.look);
        let bad: Vec<&String> = words.iter().filter(|w| has_tracking_word(w) && !ok.contains(w)).collect();
        assert!(bad.is_empty(), "{dev:?}: {bad:?}");
        for sec in SettingsSection::HUB.into_iter().filter(|s| *s != SettingsSection::Tracking) {
            for (t, d, _) in st.settings_rows(sec) {
                assert!(!has_tracking_word(&t) && !has_tracking_word(&d), "{sec:?}: {t} {d}");
            }
        }
        // A title of that extension joins the library, is read and moved: nothing is asked.
        let k = db.upsert_manga(&MangaItem { source_id: 42, url: "http://k.test/api/v1/series/1".into(), title: "Berserk".into(), ..Default::default() }).unwrap();
        st.open_manga_detail(k.clone(), &db);
        st.detail_loading = false;
        st.toggle_detail_library(&db);
        assert!(!st.tracking_button_shown() && st.title_tracking_button().is_none());
        st.open_tracking_sheet(&db);
        assert!(st.modal_shape().is_none(), "{dev:?}: no sheet");
        let moved = db.upsert_manga(&MangaItem { source_id: 6, url: "/moved".into(), title: "Moved".into(), ..Default::default() }).unwrap();
        db.migrate_manga(k.id, &moved, &[], true, true, false, 1000).unwrap();
        st.tracking_after_migration(moved.id, &db);
        assert!(tracking_cmds(&mut st).is_empty(), "{dev:?}: no job, no gate call, nothing for a shell");
        assert_eq!(store::waiting(db.conn()).unwrap(), 0);
        assert!(store::log_rows(db.conn(), 10).unwrap().is_empty());
    }
}
