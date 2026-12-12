use super::*;
use std::io::Write;

fn zip_of(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut out);
    for (name, bytes, mode) in files {
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    out.into_inner()
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("holo-bundle-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn the_parts_are_unpacked_once_and_programs_stay_runnable() {
    let root = dir("once");
    let zip = zip_of(&[("holo-browser", b"#!/bin/sh\n", 0o755), ("extra/data.bin", b"dat", 0o644)]);
    let at = unpack(&zip, "v1", &root).unwrap();
    assert_eq!(at, root.join("runtime").join("v1"));
    assert_eq!(std::fs::read(at.join("extra/data.bin")).unwrap(), b"dat");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(at.join("holo-browser")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "holo-browser can be started");
    }
    // A second start finds it ready and leaves it alone.
    std::fs::write(at.join("extra/data.bin"), b"touched").unwrap();
    unpack(&zip, "v1", &root).unwrap();
    assert_eq!(std::fs::read(at.join("extra/data.bin")).unwrap(), b"touched");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_new_version_replaces_the_old_one() {
    let root = dir("versions");
    unpack(&zip_of(&[("helper/a.jar", b"old", 0o644)]), "v1", &root).unwrap();
    let at = unpack(&zip_of(&[("helper/a.jar", b"new", 0o644)]), "v2", &root).unwrap();
    assert_eq!(std::fs::read(at.join("helper/a.jar")).unwrap(), b"new");
    assert!(!root.join("runtime/v1").exists(), "the old copy is removed");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_unpack_cut_short_is_done_again() {
    let root = dir("cut");
    let part = root.join("runtime").join("v1.part");
    std::fs::create_dir_all(part.join("helper")).unwrap();
    std::fs::write(part.join("helper/half.jar"), b"half").unwrap();
    let at = unpack(&zip_of(&[("helper/a.jar", b"whole", 0o644)]), "v1", &root).unwrap();
    assert_eq!(std::fs::read(at.join("helper/a.jar")).unwrap(), b"whole");
    assert!(!at.join("helper/half.jar").exists());
    assert!(!part.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn names_that_climb_out_of_the_folder_are_refused() {
    let root = dir("climb");
    let err = unpack(&zip_of(&[("../evil", b"x", 0o644)]), "v1", &root).unwrap_err();
    assert!(err.contains("evil"), "{err}");
    assert!(!root.join("evil").exists() && !root.join("runtime/evil").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_build_without_parts_inside_has_nothing_to_unpack() {
    assert!(ready(Path::new("/nonexistent"), &[], "").is_none());
}
