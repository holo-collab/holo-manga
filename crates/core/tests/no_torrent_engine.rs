//! The torrent engine lives in the separately downloaded add-on, never in the app.

#[test]
fn no_torrent_engine_in_the_app() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).expect("the workspace Cargo.lock");
    let names: Vec<&str> = lock.lines().filter_map(|l| l.strip_prefix("name = \"")).map(|l| l.trim_end_matches('"')).collect();
    assert!(names.len() > 50, "the lock file was really read");
    let bad: Vec<&&str> = names.iter().filter(|n| n.starts_with("librqbit") || **n == "jellytorrent" || n.starts_with("holo-torrentio")).collect();
    assert!(bad.is_empty(), "torrent code in the app: {bad:?}");
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// No Gradle dependency of the phone app is a torrent library (the Kotlin side only loads the add-on).
#[test]
fn no_torrent_library_in_the_gradle_dependencies() {
    let mut files = vec![root().join("android/app/build.gradle.kts"), root().join("android/build.gradle.kts"), root().join("android/settings.gradle.kts")];
    let toml = root().join("android/gradle/libs.versions.toml");
    if toml.exists() {
        files.push(toml);
    }
    let words = ["rqbit", "libtorrent", "jlibtorrent", "frostwire", "bittorrent", "anitorrent", "torrent-stream", "webtorrent", "bt-core", "ttorrent", "atorrent"];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display())).to_lowercase();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with("//") || line.starts_with('#') {
                continue;
            }
            for w in words {
                assert!(!line.contains(w), "{}:{}: a torrent library in the dependencies: {line}", f.display(), n + 1);
            }
        }
    }
}

/// The script the final build runs over the APK and bundle finds torrent code, and passes a clean one.
#[test]
fn the_build_check_finds_torrent_code_in_an_app_and_passes_a_clean_one() {
    let script = root().join("tools/check-no-torrent-code.sh");
    assert!(script.exists(), "tools/check-no-torrent-code.sh is missing");
    let base = std::env::temp_dir().join(format!("holo-notorrent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let clean = base.join("clean");
    std::fs::create_dir_all(clean.join("lib/arm64-v8a")).unwrap();
    std::fs::write(clean.join("lib/arm64-v8a/libmangareader.so"), b"\x7fELF the app: holo_torrentio_start loads the add-on").unwrap();
    let run = |p: &std::path::Path| std::process::Command::new("bash").arg(&script).arg(p).output().unwrap();
    assert!(run(&clean).status.success(), "a clean app must pass: {}", String::from_utf8_lossy(&run(&clean).stdout));
    // A torrent library by name, and one by what is inside a library.
    let by_name = base.join("by-name");
    std::fs::create_dir_all(by_name.join("lib")).unwrap();
    std::fs::write(by_name.join("lib/librqbit_core.so"), b"x").unwrap();
    assert!(!run(&by_name).status.success(), "a torrent library file must be found");
    let by_text = base.join("by-text");
    std::fs::create_dir_all(by_text.join("lib")).unwrap();
    std::fs::write(by_text.join("lib/libmangareader.so"), b"\x7fELF ... \x13BitTorrent protocol ...").unwrap();
    assert!(!run(&by_text).status.success(), "torrent code inside a library must be found");
    // The add-on's own file is not allowed in the app either.
    let addon = base.join("addon");
    std::fs::create_dir_all(addon.join("lib")).unwrap();
    std::fs::write(addon.join("lib/libholo_torrentio-android-arm64.so"), b"x").unwrap();
    assert!(!run(&addon).status.success());
    let _ = std::fs::remove_dir_all(&base);
}
