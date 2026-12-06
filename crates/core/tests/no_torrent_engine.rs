//! The torrent engine lives in the separately downloaded add-on, never in the app.

#[test]
fn no_torrent_engine_in_the_app() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).expect("the workspace Cargo.lock");
    let names: Vec<&str> = lock.lines().filter_map(|l| l.strip_prefix("name = \"")).map(|l| l.trim_end_matches('"')).collect();
    assert!(names.len() > 50, "the lock file was really read");
    let bad: Vec<&&str> = names.iter().filter(|n| n.starts_with("librqbit") || **n == "jellytorrent" || n.starts_with("holo-torrentio")).collect();
    assert!(bad.is_empty(), "torrent code in the app: {bad:?}");
}
