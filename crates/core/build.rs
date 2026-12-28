// Compile reviewed catalogs into static strings for all front ends.
use std::{collections::BTreeMap, env, fs, path::Path};

fn main() {
    let dir = Path::new("../../translations");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut languages =
        String::from("pub const LANGUAGES: &[(&str, &str)] = &[(\"en\", \"English\"),\n");
    let mut lookup =
        String::from("fn lookup(code: &str, key: &str) -> Option<&'static str> { match code {\n");
    let mut native =
        String::from("pub fn native_messages(code: &str) -> &'static str { match code {\n");
    for path in files {
        let code = path.file_stem().unwrap().to_str().unwrap();
        if code == "en" {
            continue;
        }
        assert!(
            code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase()),
            "Invalid language code {code}"
        );
        let mut messages: BTreeMap<String, String> =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let name = messages.remove("@name").expect("Missing @name");
        assert!(!name.trim().is_empty());
        // Native dialogs use the same snapshot as the Rust UI.
        let json = serde_json::to_string(&messages).unwrap();
        native.push_str(&format!("{code:?} => {json:?},\n"));
        languages.push_str(&format!("({code:?}, {name:?}),\n"));
        lookup.push_str(&format!("{code:?} => match key {{\n"));
        for (key, value) in messages {
            if !value.trim().is_empty() {
                lookup.push_str(&format!("{key:?} => Some({value:?}),\n"));
            }
        }
        lookup.push_str("_ => None },\n");
    }
    native.push_str("_ => \"{}\" } }\n");
    let output = format!("{native}{languages}];\n{lookup}_ => None }} }}");
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("languages.rs"),
        output,
    )
    .unwrap();

    emit_build_stamp();
}

fn emit_build_stamp() {
    println!("cargo:rerun-if-env-changed=HOLO_BUILD_STAMP");
    let git_head = Path::new("../../.git/HEAD");
    if git_head.is_file() {
        println!("cargo:rerun-if-changed={}", git_head.display());
        if let Ok(head) = fs::read_to_string(git_head) {
            if let Some(rel) = head.trim().strip_prefix("ref: ") {
                let ref_path = Path::new("../../.git").join(rel);
                if ref_path.is_file() {
                    println!("cargo:rerun-if-changed={}", ref_path.display());
                }
            }
        }
    }
    let stamp = match env::var("HOLO_BUILD_STAMP") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => {
            let short_sha = std::process::Command::new("git")
                .args(["rev-parse", "--short=8", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());
            let ts = wib_stamp_now();
            match (ts, short_sha) {
                (Some(t), Some(h)) => format!("{t} · {h}"),
                (Some(t), None) => t,
                (None, Some(h)) => h,
                (None, None) => String::new(),
            }
        }
    };
    println!("cargo:rustc-env=HOLO_BUILD_STAMP={stamp}");
}

/// Formats current WIB (UTC+7) time as `YYMMDD-HHMM` without external dependencies.
fn wib_stamp_now() -> Option<String> {
    const WIB_OFFSET_SECS: i64 = 7 * 3_600;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64
        + WIB_OFFSET_SECS;
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hh = day_secs / 3_600;
    let mm = (day_secs % 3_600) / 60;
    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    Some(format!("{:02}{:02}{:02}-{:02}{:02}", y.rem_euclid(100), m, d, hh, mm))
}
