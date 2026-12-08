//! The build script that refuses a build which would hide tracker sites.

use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/check-tracker-secrets.sh")
}

fn run(file: Option<&Path>, allow: bool) -> (bool, String) {
    let mut c = Command::new("bash");
    c.arg(script()).env_remove("HOLO_TRACKER_SECRETS").env_remove("HOLO_ALLOW_MISSING_TRACKERS");
    if let Some(f) = file {
        c.env("HOLO_TRACKER_SECRETS", f);
    }
    if allow {
        c.env("HOLO_ALLOW_MISSING_TRACKERS", "1");
    }
    let o = c.output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

const FULL: &str = "# test values\nbangumi_desktop_id=a\nbangumi_desktop_secret=SECRETVALUE1\nshikimori_phone_id=b\nshikimori_phone_secret=SECRETVALUE2\nhikka_phone_id=c\nhikka_phone_secret=SECRETVALUE3\nkitsu_secret=SECRETVALUE4\nmangabaka_id=d\ncomick_id=e\n";

#[test]
fn a_build_without_the_secrets_stops_and_names_what_would_be_missing() {
    let (ok, out) = run(None, false);
    assert!(!ok);
    assert!(out.contains("HOLO_TRACKER_SECRETS is not set") && out.contains("bangumi shikimori hikka kitsu mangabaka comick"), "{out}");
    let (ok, out) = run(Some(Path::new("/nonexistent/secrets.env")), false);
    assert!(!ok && out.contains("can't be read"), "{out}");
}

#[test]
fn a_complete_file_passes_and_one_platform_pair_serves_both() {
    let d = std::env::temp_dir().join(format!("holo-secrets-check-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("ok.env");
    std::fs::write(&f, FULL).unwrap();
    let (ok, out) = run(Some(&f), false);
    assert!(ok, "{out}");
    assert!(!out.contains("SECRETVALUE"), "values are never printed");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_missing_line_or_half_a_pair_is_named_and_the_override_only_warns() {
    let d = std::env::temp_dir().join(format!("holo-secrets-check-b-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("part.env");
    let text = FULL.replace("comick_id=e\n", "").replace("hikka_phone_secret=SECRETVALUE3\n", "").replace("kitsu_secret=SECRETVALUE4\n", "kitsu_secret=\n");
    std::fs::write(&f, text).unwrap();
    let (ok, out) = run(Some(&f), false);
    assert!(!ok && out.contains("hikka kitsu comick") && !out.contains("bangumi") && !out.contains("SECRETVALUE"), "{out}");
    let (ok, out) = run(Some(&f), true);
    assert!(ok && out.contains("WARNING") && out.contains("hikka kitsu comick"), "{out}");
    let _ = std::fs::remove_dir_all(&d);
}

// ---- the check over a built program ----

fn table_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/check-tracker-table.sh")
}

fn table_run(file: &Path, platform: &str, allow: Option<&str>) -> (bool, String) {
    let mut c = Command::new("bash");
    c.arg(table_script()).args(["--platform", platform]).arg(file).env_remove("HOLO_ALLOW_MISSING_TRACKERS");
    if let Some(a) = allow {
        c.env("HOLO_ALLOW_MISSING_TRACKERS", a);
    }
    let o = c.output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn program_with(dir: &Path, name: &str, line: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join(name);
    let mut bytes = b"\x7fELF some program bytes \x00\x01 ".to_vec();
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(b"\x00 more bytes");
    std::fs::write(&f, bytes).unwrap();
    f
}

const ALL_YES: &str = "HOLO-TRACKERS;phone:anilist=yes,myanimelist=yes,kitsu=yes,mangaupdates=yes,shikimori=yes,bangumi=yes,hikka=yes,mangabaka=yes,comick=yes;desktop:anilist=yes,myanimelist=yes,kitsu=yes,mangaupdates=yes,shikimori=yes,bangumi=yes,hikka=yes,mangabaka=yes,comick=yes;END";

#[test]
fn a_built_program_with_every_tracker_passes_and_one_without_the_table_fails() {
    let d = std::env::temp_dir().join(format!("holo-table-check-{}", std::process::id()));
    let ok = program_with(&d, "full", ALL_YES);
    let (pass, out) = table_run(&ok, "desktop", None);
    assert!(pass, "{out}");
    let none = program_with(&d, "old", "nothing here");
    let (pass, out) = table_run(&none, "desktop", None);
    assert!(!pass && out.contains("no tracker table"), "{out}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_build_that_hides_trackers_is_named_and_only_the_accepted_ones_pass() {
    let d = std::env::temp_dir().join(format!("holo-table-check-b-{}", std::process::id()));
    // The shape of a build made without the secrets file: only the two that need none (and MangaUpdates).
    let line = "HOLO-TRACKERS;phone:anilist=yes,myanimelist=yes,kitsu=no,mangaupdates=yes,shikimori=no,bangumi=no,hikka=no,mangabaka=no,comick=no;desktop:anilist=yes,myanimelist=yes,kitsu=no,mangaupdates=yes,shikimori=no,bangumi=no,hikka=no,mangabaka=no,comick=no;END";
    let f = program_with(&d, "bare", line);
    let (pass, out) = table_run(&f, "desktop", None);
    assert!(!pass && out.contains("kitsu shikimori bangumi hikka mangabaka comick"), "{out}");
    let (pass, out) = table_run(&f, "desktop", Some("shikimori,comick"));
    assert!(!pass && out.contains("kitsu") && !out.contains("hide these trackers: shikimori"), "{out}");
    let (pass, out) = table_run(&f, "desktop", Some("kitsu,shikimori,bangumi,hikka,mangabaka,comick"));
    assert!(pass && out.contains("WARNING"), "{out}");
    let (pass, _) = table_run(&f, "phone", Some("1"));
    assert!(pass, "1 accepts every gap");
    // One platform short only: the check follows the platform it is asked about.
    let half = ALL_YES.replacen("desktop:anilist=yes,myanimelist=yes,kitsu=yes,mangaupdates=yes,shikimori=yes", "desktop:anilist=yes,myanimelist=yes,kitsu=yes,mangaupdates=yes,shikimori=no", 1);
    let g = program_with(&d, "half", &half);
    assert!(table_run(&g, "phone", None).0 && !table_run(&g, "desktop", None).0);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_table_is_found_inside_an_apk_too() {
    let d = std::env::temp_dir().join(format!("holo-table-check-c-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let so = program_with(&d, "libmanga.so", ALL_YES);
    let apk = d.join("app.apk");
    let zipped = Command::new("zip").arg("-q").arg(&apk).arg(&so).current_dir(&d).status();
    if zipped.map(|s| s.success()).unwrap_or(false) {
        let (pass, out) = table_run(&apk, "phone", None);
        assert!(pass, "{out}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
