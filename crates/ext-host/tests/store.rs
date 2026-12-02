use manga_ext_host::store::Store;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ext-store-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An APK holding just a manifest (and a stand-in for code).
fn apk(manifest: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("AndroidManifest.xml", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(&data(manifest)).unwrap();
    zip.start_file("classes.dex", zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"dex\n035\0").unwrap();
    zip.finish().unwrap().into_inner()
}

/// Serves [body] with [status] to the next [n] requests on a local port; returns its address.
fn serve(status: u16, body: Vec<u8>, n: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(n) {
            let mut s = stream.unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}/apk/ext.apk")
}

const PAHE: &str = "eu.kanade.tachiyomi.animeextension.en.animepahe";
const DEX: &str = "eu.kanade.tachiyomi.extension.all.mangadex";

#[test]
fn an_extension_is_downloaded_checked_and_kept() {
    let store = Store::new(temp("ok"));
    let info = store.install_from(&serve(200, apk("animepahe.manifest"), 1), PAHE).unwrap();
    assert_eq!(info.version, "16.59");
    let installed = store.installed();
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].0.pkg, PAHE);
    assert_eq!(installed[0].1.file_name().unwrap(), "eu.kanade.tachiyomi.animeextension.en.animepahe.apk");
}

#[test]
fn a_download_of_the_wrong_extension_is_refused_and_not_kept() {
    let store = Store::new(temp("wrong"));
    let err = store.install_from(&serve(200, apk("mangadex.manifest"), 1), PAHE).unwrap_err();
    assert_eq!(err, format!("the download is {DEX}, not {PAHE}"));
    assert!(store.installed().is_empty());
    assert_eq!(std::fs::read_dir(store.dir()).unwrap().count(), 0, "no leftovers");
}

#[test]
fn a_failed_download_leaves_the_installed_version_working() {
    let store = Store::new(temp("keep"));
    store.install_from(&serve(200, apk("animepahe.manifest"), 1), PAHE).unwrap();
    let err = store.install_from(&serve(404, b"Not Found".to_vec(), 1), PAHE).unwrap_err();
    assert!(err.contains("404"), "{err}");
    let junk = store.install_from(&serve(200, b"<html>rate limited</html>".to_vec(), 1), PAHE).unwrap_err();
    assert!(junk.starts_with("the download from 127.0.0.1 is not an extension"), "{junk}");
    assert_eq!(store.installed().len(), 1);
    assert_eq!(std::fs::read_dir(store.dir()).unwrap().count(), 1, "only the installed APK");
}

#[test]
fn converted_code_belongs_to_one_version_and_converter() {
    let store = Store::new(temp("jars"));
    let info = store.install_from(&serve(200, apk("animepahe.manifest"), 1), PAHE).unwrap();
    let jar = store.jar_for(&info, 3);
    assert_eq!(jar.file_name().unwrap(), "eu.kanade.tachiyomi.animeextension.en.animepahe-16.59-c3.jar");
    let old = store.dir().join("eu.kanade.tachiyomi.animeextension.en.animepahe-16.58-c3.jar");
    let old_converter = store.dir().join("eu.kanade.tachiyomi.animeextension.en.animepahe-16.59-c2.jar");
    std::fs::write(&old_converter, b"old").unwrap();
    std::fs::write(&old, b"old").unwrap();
    std::fs::write(&jar, b"current").unwrap();
    store.remove_other_code(&info, 3);
    assert!(!old.exists(), "a different version's code is removed");
    assert!(!old_converter.exists(), "code from an older converter is removed");
    assert!(jar.exists(), "the current code is kept");
}

#[test]
fn an_extension_can_be_removed() {
    let store = Store::new(temp("remove"));
    let info = store.install_from(&serve(200, apk("mangadex.manifest"), 1), DEX).unwrap();
    std::fs::write(store.jar_for(&info, 1), b"code").unwrap();
    store.remove(DEX).unwrap();
    assert!(store.installed().is_empty());
    assert_eq!(std::fs::read_dir(store.dir()).unwrap().count(), 0);
}
