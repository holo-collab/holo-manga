//! Saving a backup of the library on a schedule, into a folder of the user's choosing.
use super::*;
use crate::db::MangaDb;

const HOUR: i64 = 3600;
const NOON: (i32, u32, u32, u32, u32) = (2026, 12, 4, 12, 0);

fn state(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "M".into(), in_library: true, ..Default::default() }).unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.desktop = desktop;
    st.load_from_db(&db);
    st.cmds.clear();
    (db, st)
}

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("holo-auto-backup-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn schedules(st: &AppState) -> Vec<(u32, String, u32)> {
    st.cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::ScheduleAutoBackup { hours, folder, keep } => Some((*hours, folder.clone(), *keep)),
            _ => None,
        })
        .collect()
}

#[test]
fn automatic_backup_settings_are_saved() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut s = db.load_settings();
    assert_eq!((s.auto_backup_hours, s.auto_backup_keep, s.auto_backup_folder.as_str(), s.last_auto_backup), (0, 5, "", 0), "off, keeps five");
    s.auto_backup_hours = 12;
    s.auto_backup_keep = 10;
    s.auto_backup_folder = "/backups".into();
    s.last_auto_backup = 99;
    db.save_settings(&s).unwrap();
    let b = db.load_settings();
    assert_eq!((b.auto_backup_hours, b.auto_backup_keep, b.auto_backup_folder.as_str(), b.last_auto_backup), (12, 10, "/backups", 99));
}

#[test]
fn the_intervals_read_naturally() {
    let names: Vec<&str> = AUTO_BACKUP_HOURS.iter().map(|&h| auto_backup_label(h)).collect();
    assert_eq!(names, vec!["Off", "Every hour", "Every 12 hours", "Daily", "Weekly"]);
}

#[test]
fn backups_are_named_by_when_they_were_made() {
    assert_eq!(auto_backup_name((2026, 12, 4, 9, 5)), "holo_manga_auto_2026-12-04_09-05.tachibk");
}

#[test]
fn only_the_oldest_automatic_backups_beyond_the_limit_go() {
    let names: Vec<String> = [
        "holo_manga_auto_2026-12-04_09-00.tachibk",
        "holo_manga_2026-01-01_00-00.tachibk",
        "holo_manga_auto_2026-12-02_09-00.tachibk",
        "notes.txt",
        "holo_manga_auto_2026-12-03_09-00.tachibk",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(old_auto_backups(&names, 2), vec!["holo_manga_auto_2026-12-02_09-00.tachibk".to_string()], "hand-made backups and other files stay");
    assert!(old_auto_backups(&names, 5).is_empty());
}

#[test]
fn a_phone_folder_shows_as_its_path() {
    assert_eq!(backup_folder_label("content://com.android.externalstorage.documents/tree/primary%3ADocuments%2FHolo"), "Documents/Holo");
    assert_eq!(backup_folder_label("/home/me/Backups"), "/home/me/Backups");
    assert_eq!(backup_folder_label(""), "Not chosen");
}

#[test]
fn turning_it_on_without_a_folder_asks_for_one() {
    let (db, mut st) = state(false);
    st.cycle_auto_backup(&db);
    assert_eq!(db.load_settings().auto_backup_hours, 1);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickAutoBackupFolder)));
    st.cmds.clear();
    st.on_auto_backup_folder("content://x/tree/primary%3ABackups".into(), &db);
    assert_eq!(db.load_settings().auto_backup_folder, "content://x/tree/primary%3ABackups");
    assert_eq!(schedules(&st), vec![(1, "content://x/tree/primary%3ABackups".to_string(), 5)], "the phone gets all it needs to run alone");
}

#[test]
fn the_interval_and_count_go_round_and_reach_the_phone() {
    let (db, mut st) = state(false);
    st.settings.auto_backup_folder = "content://f".into();
    for want in [1, 12, 24, 168, 0] {
        st.cycle_auto_backup(&db);
        assert_eq!(st.settings.auto_backup_hours, want);
    }
    for want in [10, 20, 3, 5] {
        st.cycle_auto_backup_keep(&db);
        assert_eq!(db.load_settings().auto_backup_keep, want);
    }
    assert_eq!(schedules(&st).last(), Some(&(0, "content://f".to_string(), 5)));
}

#[test]
fn the_computer_saves_a_backup_when_due_and_keeps_the_newest() {
    let (db, mut st) = state(true);
    let dir = folder("desk");
    for old in ["holo_manga_auto_2026-12-01_09-00.tachibk", "holo_manga_auto_2026-12-02_09-00.tachibk", "holo_manga_auto_2026-12-03_09-00.tachibk"] {
        std::fs::write(dir.join(old), b"old").unwrap();
    }
    std::fs::write(dir.join("mine.tachibk"), b"mine").unwrap();
    st.settings.auto_backup_hours = 1;
    st.settings.auto_backup_keep = 3;
    st.settings.auto_backup_folder = dir.display().to_string();
    st.tick_auto_backup(10 * HOUR, NOON, &db);
    assert_eq!(
        files(&dir),
        vec!["holo_manga_auto_2026-12-02_09-00.tachibk", "holo_manga_auto_2026-12-03_09-00.tachibk", "holo_manga_auto_2026-12-04_12-00.tachibk", "mine.tachibk"]
    );
    assert!(std::fs::metadata(dir.join("holo_manga_auto_2026-12-04_12-00.tachibk")).unwrap().len() > 0);
    assert_eq!(db.load_settings().last_auto_backup, 10 * HOUR);
    std::fs::remove_file(dir.join("holo_manga_auto_2026-12-04_12-00.tachibk")).unwrap();
    st.tick_auto_backup(11 * HOUR - 1, (2026, 12, 4, 12, 59), &db);
    assert_eq!(files(&dir).len(), 3, "not due yet");
    st.tick_auto_backup(11 * HOUR, (2026, 12, 4, 13, 0), &db);
    assert!(files(&dir).contains(&"holo_manga_auto_2026-12-04_13-00.tachibk".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_phone_leaves_the_timing_to_android() {
    let (db, mut st) = state(false);
    let dir = folder("phone");
    st.settings.auto_backup_hours = 1;
    st.settings.auto_backup_folder = dir.display().to_string();
    st.tick_auto_backup(10 * HOUR, NOON, &db);
    assert!(files(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_folder_is_said_once_not_every_minute() {
    let (db, mut st) = state(true);
    st.settings.auto_backup_hours = 1;
    st.settings.auto_backup_folder = "/no/such/folder/anywhere".into();
    st.tick_auto_backup(10 * HOUR, NOON, &db);
    assert!(st.active_toast().unwrap().contains("Automatic backup failed"), "{:?}", st.active_toast());
    assert_eq!(db.load_settings().last_auto_backup, 10 * HOUR, "tried again at the next interval");
}

#[test]
fn storage_rows_reach_the_backup_settings() {
    let (db, mut st) = state(false);
    st.screen = Screen::SettingsSub(SettingsSection::DataStorage);
    let tap = |st: &mut AppState, row: usize, t: u64| {
        let r = st.settings_row_rect(SettingsSection::DataStorage, row);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, t, &db);
        st.on_touch(2, x, y, t + 40, &db);
    };
    let pick = |st: &mut AppState, label: &str, t: u64| {
        let r = st.choice_rows().into_iter().find(|(_, l, _)| l == label).unwrap_or_else(|| panic!("no option {label:?}")).0;
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, t, &db);
        st.on_touch(2, x, y, t + 40, &db);
    };
    tap(&mut st, 3, 10_000);
    assert!(st.choice_menu.is_some(), "Automatic backups opens an options picker");
    pick(&mut st, "Every hour", 10_200);
    assert_eq!(db.load_settings().auto_backup_hours, 1);
    st.cmds.clear();
    tap(&mut st, 4, 11_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickAutoBackupFolder)));
    tap(&mut st, 5, 12_000);
    assert!(st.choice_menu.is_some(), "Backups to keep opens an options picker");
    pick(&mut st, "10", 12_200);
    assert_eq!(db.load_settings().auto_backup_keep, 10);
    st.cmds.clear();
    tap(&mut st, 6, 13_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PickLocalFolder)), "the rows after them moved down");
}
