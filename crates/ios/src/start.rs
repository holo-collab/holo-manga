//! The app state as it is at start-up: what the other platforms' start-ups do before the first screen.

use manga_core::db::MangaDb;
use manga_core::ui::AppState;
use std::path::Path;

/// The library file, opened. When it cannot be opened the app still runs on a library in memory
/// (nothing is kept), and the reason comes back so the person is told: lists, sources and
/// settings saved there would otherwise be gone at the next start with no word about why.
pub fn open_library(path: &Path) -> (MangaDb, Option<String>) {
    match MangaDb::open(path) {
        Ok(db) => (db, None),
        Err(e) => {
            eprintln!("Holo Manga couldn't open its library ({e}); nothing will be saved this time");
            (MangaDb::open_in_memory().expect("a library in memory"), Some(e.to_string()))
        }
    }
}

/// The state read from the library, with the signed-in trackers read from the account files (the
/// Tracking page lists the trackers this build can sign in to only after this).
pub fn new_state(db: &MangaDb, data_dir: &Path, downloads: &Path, local: &Path) -> AppState {
    rehome_downloads(db, downloads);
    let mut st = AppState::new(3.0);
    st.load_from_db(db);
    // The person's own manga files live in one folder of the app's (seen in the Files app); a
    // folder another phone's backup carried over would not exist here.
    let local = local.display().to_string();
    if st.settings.local_dir != local {
        st.settings.local_dir = local;
        let _ = db.save_settings(&st.settings);
    }
    st.refresh_local_novels();
    st.local_dir_label = "Files > Holo Manga > Local".into();
    // Automatic backups go to the app's own backups folder (seen in the Files app); nothing for the person to pick.
    if st.settings.auto_backup_folder.is_empty() {
        st.settings.auto_backup_folder = "Documents/backups".into();
        let _ = db.save_settings(&st.settings);
    }
    // Scheduled background library updates are disabled on iOS (Apple's ~30s background limits
    // cannot finish large libraries reliably; manual updates continue in background via iOS 26+
    // BGContinuedProcessingTask). Migrate any previously saved auto-update schedule to Off.
    if st.settings.auto_update_hours != 0
        || st.settings.auto_update_cycle_ms != 0
        || st.settings.manual_sync_resume_ms != 0
    {
        st.settings.auto_update_hours = 0;
        st.settings.auto_update_cycle_ms = 0;
        st.settings.manual_sync_resume_ms = 0;
        let _ = db.save_settings(&st.settings);
    }
    apply_platform(&mut st);
    st.on_tracking_start(data_dir, holo_track::clients::usable(holo_track::Platform::Phone), db);
    st
}

/// What this platform lacks or does differently, as the shared screens are told (the defaults are
/// the other platforms').
pub fn apply_platform(st: &mut AppState) {
    // The torrent program does not run on iPhone: nothing about it shows. The translation pack
    // does (its models run on the graphics chip, see translator.rs).
    st.addons_unavailable = vec![manga_core::addons::Addon::Torrentio];
    // The screen does not unfold, and scheduled background library updates are disabled on iOS
    // (manual updates keep running in background via iOS 26+ BGContinuedProcessingTask).
    use manga_core::ui::Lacks;
    st.platform_lacks = vec![
        Lacks::SetupStorage,
        Lacks::AutoUpdate,
        Lacks::QualcommChip,
        Lacks::Unfolding,
        Lacks::PhoneVideoShaders,
        Lacks::SmoothMotion,
        Lacks::AppSelfInstall,
    ];
    // Each video picture is handed to the app to draw under its own controls.
    st.video_as_pictures = true;
    st.converted_extensions = true;
    // Apple's upscaler is on the phone, not in the simulator (whose system has no MetalFX): the
    // simulator offers FSR and NIS only. A chip that lacks it falls back to FSR.
    st.metalfx = cfg!(all(target_os = "ios", not(target_abi = "sim")));
    st.apple_ai_video = manga_platform::gpu::apple_ai_video_supported();
    st.apple_ai_pages = holo_sharpen::apple_ai_image_supported();
    // The keyboard lets the page show through it, so the bottom bar is not drawn behind it.
    st.keyboard_shows_page = true;
    // The tall status area and the home indicator are washed to the screen's edges.
    st.bands_to_screen_edges = true;
}

/// The library keeps a downloaded chapter's whole path; the app's container moves when the app is
/// updated or restored, so the paths are brought under the downloads folder as it is now.
fn rehome_downloads(db: &MangaDb, downloads: &Path) {
    let rows: Vec<(i64, String)> = db
        .conn()
        .prepare("SELECT id, downloaded_path FROM chapters WHERE downloaded_path != ''")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .unwrap_or_default();
    for (id, old) in rows {
        let new = crate::paths::rebase_download(&old, downloads).display().to_string();
        if new != old {
            let _ = db.set_chapter_downloaded(id, &new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_cannot_be_opened_is_reported_and_one_that_can_keeps_its_lists() {
        let dir = std::env::temp_dir().join(format!("holo-ios-open-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("manga.db");
        let (db, why) = open_library(&file);
        assert!(why.is_none());
        db.add_repo("https://example.org/index.json", "x").unwrap();
        drop(db);
        let (db, why) = open_library(&file);
        assert!(why.is_none());
        assert_eq!(db.list_repos().unwrap().len(), 1, "a saved list is there after the library is opened again");
        drop(db);
        // A folder where the file should be: no library, and the app says so.
        let bad = dir.join("bad.db");
        std::fs::create_dir_all(&bad).unwrap();
        let (_db, why) = open_library(&bad);
        assert!(why.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tracking_page_lists_the_trackers_that_can_be_signed_in_to() {
        let db = MangaDb::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join("holo-ios-start-test");
        let _ = std::fs::create_dir_all(&dir);
        let st = new_state(&db, &dir, &dir.join("downloads"), &dir.join("Local"));
        assert!(!st.tracking_rows().is_empty(), "an empty page with nothing on it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_leave_out_the_rows_iphone_cannot_do() {
        use manga_core::ui::SettingsSection;
        let db = MangaDb::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join("holo-ios-rows-test");
        let _ = std::fs::create_dir_all(&dir);
        let st = new_state(&db, &dir, &dir.join("downloads"), &dir.join("Local"));
        let words = |sec| st.settings_rows(sec).into_iter().map(|r| r.0).collect::<Vec<_>>().join("|");
        let data = words(SettingsSection::DataStorage);
        for kept in ["Create backup", "Restore backup", "Local manga folder", "Automatic backups", "Backup folder", "Backups to keep"] {
            assert!(data.contains(kept), "{kept}");
        }
        let reader = words(SettingsSection::Reader);
        assert!(!reader.contains("Qualcomm"), "{reader}");
        assert!(!reader.contains("unfolded"), "{reader}");
        // Translation is here: its Settings page and the queue on More.
        assert!(st.hub_sections().contains(&SettingsSection::Translation));
        assert!(st.more_infos().iter().any(|i| i.title == "Translation queue"));
        assert_eq!(st.setup_steps().len(), 4);
        assert!(st.converted_extensions);
        assert_eq!(st.settings.local_dir, dir.join("Local").display().to_string(), "the local source reads the app's own folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_add_ons_page_lists_the_translation_pack_and_nothing_else_on_iphone() {
        use manga_core::addons::Addon;
        let db = MangaDb::open_in_memory().unwrap();
        let st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        assert_eq!(st.addons_listed(), vec![Addon::TranslationPack]);
        assert!(st.addon_source_row().is_none());
    }

    #[test]
    fn downloaded_chapter_paths_follow_the_container() {
        let db = MangaDb::open_in_memory().unwrap();
        db.conn().execute("INSERT INTO manga (id, source_id, url, title) VALUES (1, 2, '/m', 'T')", []).ok();
        db.conn().execute("INSERT INTO chapters (id, manga_id, url, name, downloaded_path) VALUES (7, 1, '/c', 'C', '/old/Documents/downloads/s2/m1/c7')", []).unwrap();
        let now = Path::new("/new/Documents/downloads");
        rehome_downloads(&db, now);
        let got: String = db.conn().query_row("SELECT downloaded_path FROM chapters WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(got, "/new/Documents/downloads/s2/m1/c7");
    }

    #[test]
    fn no_settings_row_on_iphone_leads_to_a_request_the_app_drops() {
        use manga_core::ui::SettingsSection;
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        let mut seen = 0;
        let mut dropped = Vec::new();
        let mut pages = st.hub_sections();
        pages.push(SettingsSection::AiService);
        pages.push(SettingsSection::DiySync);
        pages.push(SettingsSection::LanTransfer);
        for sec in pages {
            for idx in 0..st.settings_rows(sec).len() {
                for cmd in st.settings_row_commands(sec, idx, &db) {
                    seen += 1;
                    if !crate::cmds::handled(&cmd) {
                        dropped.push(format!("{sec:?} row {idx}: {}", format!("{cmd:?}").chars().take(50).collect::<String>()));
                    }
                }
            }
        }
        assert!(seen > 5, "the taps asked for something: {seen}");
        assert!(dropped.is_empty(), "rows that lead nowhere: {dropped:#?}");
    }

    #[test]
    fn rows_for_what_iphone_does_not_do_yet_are_left_out() {
        use manga_core::ui::SettingsSection;
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        let names: Vec<String> = st.settings_rows(SettingsSection::Library).into_iter().map(|r| r.0).collect();
        for kept in ["Secure address lookup", "Secure lookup service", "Update: skip completed titles"] {
            assert!(names.contains(&kept.to_string()), "{kept} is there: {names:?}");
        }
        for gone in ["Check for updates automatically", "Automatic updates: Wi-Fi only", "Automatic updates: charging only"] {
            assert!(!names.contains(&gone.to_string()), "{gone} must be hidden on iOS: {names:?}");
        }
        // An unlocked private library has the Face ID row.
        st.private_vault_exists = true;
        st.private_unlocked = true;
        assert!(st.private_row_kinds().contains(&manga_core::ui::PrivateRow::Biometric));
    }

    #[test]
    fn ios_startup_migrates_previous_auto_update_schedule_to_off() {
        let db = MangaDb::open_in_memory().unwrap();
        let mut s = db.load_settings();
        s.auto_update_hours = 12;
        s.auto_update_cycle_ms = 1_700_000_000_000;
        s.manual_sync_resume_ms = 1_700_000_000_123;
        db.save_settings(&s).unwrap();

        let st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        assert!(st.platform_lacks.contains(&manga_core::ui::Lacks::AutoUpdate));
        assert_eq!(st.settings.auto_update_hours, 0);
        assert_eq!(st.settings.auto_update_cycle_ms, 0);
        assert_eq!(st.settings.manual_sync_resume_ms, 0);
        let reloaded = db.load_settings();
        assert_eq!((reloaded.auto_update_hours, reloaded.auto_update_cycle_ms, reloaded.manual_sync_resume_ms), (0, 0, 0));
    }

    #[test]
    fn sharpening_options_appear_only_after_enabling_it_on_iphone() {
        use manga_core::ui::SettingsSection;
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        let off = st.settings_rows(SettingsSection::Reader);
        assert!(off.iter().any(|r| r.0 == "Sharpen pages"));
        assert!(!off.iter().any(|r| r.0 == "Sharpening model" || r.0 == "Where sharpening runs"));
        st.settings.npu_upscale = true;
        let names: Vec<String> = st.settings_rows(SettingsSection::Reader).into_iter().map(|r| r.0).collect();
        for shown in ["Sharpen pages", "Sharpening model", "Where sharpening runs", "Sharpen downloaded chapters"] {
            assert!(names.contains(&shown.to_string()), "{shown} shows: {names:?}");
        }
        assert!(!names.iter().any(|n| n.contains("Qualcomm")), "no Qualcomm chip row on iPhone");
        assert!(!names.iter().any(|n| n.starts_with("Two pages")), "iPhone does not unfold");
    }

    #[test]
    fn the_video_player_offers_only_upscalers_this_phone_runs_and_no_smooth_motion() {
        use manga_core::ui::{Choice, SettingsSection};
        let db = MangaDb::open_in_memory().unwrap();
        let st = new_state(&db, &std::env::temp_dir(), &std::env::temp_dir().join("downloads"), &std::env::temp_dir().join("Local"));
        let (names, _) = st.choice_options(Choice::PlayerUpscaler);
        for gone in ["Anime4K", "Snapdragon GSR", "NVIDIA RTX"] {
            assert!(!names.contains(&gone.to_string()), "{gone} is left out: {names:?}");
        }
        for kept in ["Off", "AMD FSR", "NVIDIA NIS"] {
            assert!(names.contains(&kept.to_string()), "{kept} stays: {names:?}");
        }
        // Apple's upscaler is offered on the phone only (the simulator's system has none).
        assert_eq!(names.contains(&"Apple MetalFX".to_string()), cfg!(all(target_os = "ios", not(target_abi = "sim"))));
        let rows: Vec<String> = st.settings_rows(SettingsSection::Player).into_iter().map(|r| r.0).collect();
        assert!(!rows.iter().any(|r| r.contains("Smooth motion")), "{rows:?}");
        assert!(rows.contains(&"Video upscaler".to_string()), "{rows:?}");
    }
}
