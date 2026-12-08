//! Backups on iPhone: a new one is written into the Backups folder inside Documents (the Files
//! app shows it there), and restoring reads the newest file in that folder.

use std::path::{Path, PathBuf};

/// Milliseconds since 1970 (already moved to local time) to (year, month, day, hour, minute).
fn date_of(ms: i64) -> (i32, u32, u32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let mins = ms.rem_euclid(86_400_000) / 60_000;
    // Days since 1970 to a calendar date (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + if m <= 2 { 1 } else { 0 }) as i32;
    (y, m, d, (mins / 60) as u32, (mins % 60) as u32)
}

/// The name a new backup gets, like the other platforms': holo_manga_2026-12-02_19-30.tachibk
pub fn name(private: bool, now_ms: i64, local_offset_ms: i64) -> String {
    let (y, mo, d, h, mi) = date_of(now_ms + local_offset_ms);
    let prefix = if private { "holo_manga_private_" } else { "holo_manga_" };
    format!("{prefix}{y:04}-{mo:02}-{d:02}_{h:02}-{mi:02}.tachibk")
}

/// The newest backup in the folder (the date leads the name, so the last name is the newest).
pub fn newest(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "tachibk")).collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_os_string()));
    files.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_carries_the_local_date_and_time() {
        // 2026-12-08 13:16 UTC, seven hours ahead.
        let ms = 1_796_735_760_000;
        assert_eq!(name(false, ms, 7 * 3_600_000), "holo_manga_2026-12-08_20-16.tachibk");
        assert_eq!(name(true, ms, 0), "holo_manga_private_2026-12-08_13-16.tachibk");
        // The turn of the year, and a leap day.
        assert_eq!(name(false, 1_798_761_540_000, 0), "holo_manga_2026-12-31_23-59.tachibk");
        assert_eq!(name(false, 1_709_164_800_000, 0), "holo_manga_2024-02-29_00-00.tachibk");
    }

    #[test]
    fn the_newest_file_in_the_folder_is_the_one_to_restore() {
        let d = std::env::temp_dir().join(format!("holo-ios-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(newest(&d), None);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["holo_manga_2026-12-01_10-00.tachibk", "holo_manga_2026-12-08_20-16.tachibk", "notes.txt"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        assert_eq!(newest(&d).unwrap().file_name().unwrap(), "holo_manga_2026-12-08_20-16.tachibk");
        let _ = std::fs::remove_dir_all(&d);
    }
}
