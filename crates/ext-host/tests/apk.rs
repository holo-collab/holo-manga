use manga_ext_host::apk;
use std::io::Write;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// An APK holding just these files, written to a temporary path.
fn apk_with(name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("ext-host-test-{}-{name}.apk", std::process::id()));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (n, bytes) in files {
        zip.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn a_mihon_extension_is_read_from_its_manifest() {
    let info = apk::read_manifest(&data("mangadex.manifest")).unwrap();
    assert_eq!(info.pkg, "eu.kanade.tachiyomi.extension.all.mangadex");
    assert_eq!(info.version, "1.6.5");
    assert_eq!(info.code, 106005, "as Keiyoushi's repo lists it");
    assert!(!info.anime);
    assert!(info.nsfw);
    assert_eq!(info.classes, vec!["keiyoushi.source.Generated"]);
}

#[test]
fn an_aniyomi_extension_is_read_from_its_manifest() {
    let info = apk::read_manifest(&data("animepahe.manifest")).unwrap();
    assert_eq!(info.pkg, "eu.kanade.tachiyomi.animeextension.en.animepahe");
    assert_eq!(info.version, "16.59");
    assert_eq!(info.code, 59, "the number repos compare to offer updates");
    assert!(info.anime);
    assert_eq!(info.classes, vec![".ExtensionGenerated"]);
    assert_eq!(info.class_names(), vec!["eu.kanade.tachiyomi.animeextension.en.animepahe.ExtensionGenerated"]);
}

#[test]
fn an_apk_file_is_read() {
    let path = apk_with("ok", &[("AndroidManifest.xml", &data("animepahe.manifest")), ("classes.dex", b"dex\n035\0")]);
    assert_eq!(apk::read(&path).unwrap().version, "16.59");
}

#[test]
fn files_that_are_not_extensions_are_refused_with_a_reason() {
    let no_manifest = apk_with("none", &[("classes.dex", b"dex")]);
    assert_eq!(apk::read(&no_manifest).unwrap_err(), "the APK has no manifest");
    assert_eq!(apk::read_manifest(b"<manifest/>").unwrap_err(), "the manifest is not compiled XML");
    let not_zip = std::env::temp_dir().join(format!("ext-host-test-{}-junk.apk", std::process::id()));
    std::fs::write(&not_zip, b"<html>Not found</html>").unwrap();
    assert!(apk::read(&not_zip).unwrap_err().starts_with("not an APK"));
}

#[test]
fn a_cut_off_manifest_is_an_error_not_a_crash() {
    let full = data("mangadex.manifest");
    for len in [8, 100, 1000, full.len() - 1] {
        assert!(apk::read_manifest(&full[..len]).is_err(), "length {len}");
    }
}
