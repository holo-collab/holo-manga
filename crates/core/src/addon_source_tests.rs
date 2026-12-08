use super::*;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn test_key() -> (SigningKey, String) {
    let sk = SigningKey::from_bytes(&[7u8; 32]);
    let key = b64(sk.verifying_key().as_bytes());
    (sk, key)
}

fn list_text() -> String {
    format!(
        r#"{{"version":"0.2.0","files":{{"android-arm64":{{"name":"libholo_torrentio-android-arm64.so","size":123,"sha256":"{SHA}"}},"linux-x64":{{"name":"holo-torrentio-linux-x64","size":456,"sha256":"{SHA}"}},"windows-x64":{{"name":"holo-torrentio-windows-x64.exe","size":789,"sha256":"{SHA}"}},"macos-arm64":{{"name":"holo-torrentio-macos-arm64","size":10,"sha256":"{SHA}"}}}}}}"#
    )
}

fn signed(sk: &SigningKey, bytes: &[u8]) -> Fetched {
    Fetched::Got(b64(&sk.sign(bytes).to_bytes()).into_bytes())
}

// ---- the list ----

#[test]
fn a_good_list_is_read() {
    let l = parse_list(list_text().as_bytes()).unwrap();
    assert_eq!(l.version, "0.2.0");
    let f = l.file_for("linux-x64").unwrap();
    assert_eq!((f.name.as_str(), f.size, f.sha256.as_str()), ("holo-torrentio-linux-x64", 456, SHA));
    assert!(l.file_for("android-arm64").is_some() && l.file_for("windows-x64").is_some() && l.file_for("macos-arm64").is_some());
    assert!(l.file_for("plan9").is_none());
}

#[test]
fn a_list_that_does_not_parse_is_refused_in_plain_words() {
    for bad in ["", "not json", "[]", r#"{"version":"1"}"#, r#"{"files":{}}"#, r#"{"version":"1","files":[]}"#, r#"{"version":"1","files":{"linux-x64":{"name":"a"}}}"#] {
        let e = parse_list(bad.as_bytes()).unwrap_err();
        assert!(e.contains("could not be read"), "{bad}: {e}");
    }
}

#[test]
fn wrong_sizes_and_sums_are_refused() {
    let with = |size: &str, sha: &str| format!(r#"{{"version":"1","files":{{"linux-x64":{{"name":"a","size":{size},"sha256":"{sha}"}}}}}}"#);
    assert!(parse_list(with("0", SHA).as_bytes()).is_err());
    assert!(parse_list(with("-5", SHA).as_bytes()).is_err());
    assert!(parse_list(with("67108865", SHA).as_bytes()).is_err(), "over 64 MB");
    assert!(parse_list(with("67108864", SHA).as_bytes()).is_ok(), "exactly 64 MB");
    assert!(parse_list(with("5", "abc").as_bytes()).is_err());
    assert!(parse_list(with("5", &"g".repeat(64)).as_bytes()).is_err());
    // Capitals are the same sum.
    assert_eq!(parse_list(with("5", &SHA.to_uppercase()).as_bytes()).unwrap().files[0].1.sha256, SHA);
}

#[test]
fn a_file_name_that_could_leave_the_folder_is_refused() {
    for name in ["a/b", "../x", "..", "a\\b", "x..y", "", "/etc/passwd", "a b", "a?b", "a#b", "a%2fb"] {
        let t = format!(r#"{{"version":"1","files":{{"linux-x64":{{"name":"{}","size":5,"sha256":"{SHA}"}}}}}}"#, name.replace('\\', "\\\\"));
        assert!(parse_list(t.as_bytes()).is_err(), "{name:?} must be refused");
    }
}

#[test]
fn a_list_over_64_kb_is_refused() {
    let mut t = list_text();
    t.push_str(&" ".repeat(LIST_LIMIT as usize));
    let e = parse_list(t.as_bytes()).unwrap_err();
    assert!(e.contains("too big"), "{e}");
}

// ---- the address ----

#[test]
fn the_address_reader_takes_owner_slash_repo_and_github_addresses() {
    for ok in [
        "owner/repo",
        "  owner/repo  ",
        "https://github.com/owner/repo",
        "https://github.com/owner/repo/",
        "https://github.com/owner/repo.git",
        "github.com/owner/repo",
        "https://www.github.com/owner/repo",
        "HTTPS://GitHub.com/owner/repo",
    ] {
        assert_eq!(read_source(ok).as_deref(), Ok("owner/repo"), "{ok}");
    }
    assert_eq!(read_source("a-b/c.d_e").unwrap(), "a-b/c.d_e");
}

#[test]
fn the_address_reader_refuses_everything_else() {
    for bad in [
        "", "  ", "owner", "owner/", "/repo", "a/b/c", "http://github.com/owner/repo", "https://gitlab.com/owner/repo", "https://github.com/owner",
        "https://github.com.evil.example/owner/repo", "https://evil.example/github.com/owner/repo", "owner/repo?x=1", "owner/re po", "-owner/repo",
        "owner-/repo", "owner/..", "owner/.", "ow ner/repo", "javascript:alert(1)", "https://user@github.com/owner/repo", "https://github.com/owner/repo/releases",
        "own\u{e9}r/repo",
    ] {
        let e = read_source(bad).unwrap_err();
        assert!(e.contains("owner/repo"), "{bad:?}: {e}");
    }
}

#[test]
fn urls_are_built_from_the_source() {
    assert_eq!(list_url("o/r"), "https://github.com/o/r/releases/latest/download/addon.json");
    assert_eq!(sig_url("o/r"), "https://github.com/o/r/releases/latest/download/addon.json.sig");
    assert_eq!(file_url("o/r", "f.so"), "https://github.com/o/r/releases/latest/download/f.so");
    assert_eq!(list_url(ADDON_SOURCE), format!("https://github.com/{ADDON_SOURCE}/releases/latest/download/addon.json"));
}

#[test]
fn the_built_in_source_is_found_whatever_the_case() {
    assert!(is_builtin(ADDON_SOURCE));
    assert!(is_builtin(&ADDON_SOURCE.to_uppercase()));
    assert!(!is_builtin("someone/else"));
}

// ---- the signature ----

#[test]
fn a_valid_signature_is_accepted() {
    let (sk, key) = test_key();
    let l = list_text();
    let Fetched::Got(sig) = signed(&sk, l.as_bytes()) else { panic!() };
    assert!(signature_ok(&key, l.as_bytes(), &sig));
    assert!(signature_ok(&key, l.as_bytes(), format!("{}\n", String::from_utf8(sig).unwrap()).as_bytes()), "a final newline is fine");
}

#[test]
fn one_changed_byte_in_the_list_is_refused() {
    let (sk, key) = test_key();
    let l = list_text();
    let Fetched::Got(sig) = signed(&sk, l.as_bytes()) else { panic!() };
    let mut changed = l.clone().into_bytes();
    let at = changed.iter().position(|b| *b == b'4').unwrap();
    changed[at] = b'5';
    assert!(!signature_ok(&key, &changed, &sig));
}

#[test]
fn a_signature_from_another_key_or_junk_is_refused() {
    let (_, key) = test_key();
    let other = SigningKey::from_bytes(&[9u8; 32]);
    let l = list_text();
    let Fetched::Got(sig) = signed(&other, l.as_bytes()) else { panic!() };
    assert!(!signature_ok(&key, l.as_bytes(), &sig));
    assert!(!signature_ok(&key, l.as_bytes(), b"not base64 !!"));
    assert!(!signature_ok(&key, l.as_bytes(), b64(&[1u8; 63]).as_bytes()), "wrong length");
    assert!(!signature_ok("not a key", l.as_bytes(), &sig));
}

#[test]
fn a_key_file_is_read_as_32_bytes_of_base64() {
    let (_, key) = test_key();
    assert_eq!(read_key(format!("  {key}\n").as_bytes()), Some(key));
    assert_eq!(read_key(b"short"), None);
    assert_eq!(read_key(b64(&[1u8; 31]).as_bytes()), None);
    assert_eq!(read_key(b""), None);
}

// ---- what the app remembers of each source's key ----

#[test]
fn keys_are_remembered_per_source() {
    let (_, key) = test_key();
    assert_eq!(key_for("", "a/b"), None, "never seen");
    let k = with_key("", "a/b", "");
    assert_eq!(key_for(&k, "a/b"), Some(String::new()), "seen, offered none");
    let k = with_key(&k, "c/d", &key);
    assert_eq!(key_for(&k, "c/d"), Some(key.clone()));
    assert_eq!(key_for(&k, "A/B"), Some(String::new()), "a page's name has no case");
    let k = with_key(&k, "c/d", "");
    assert_eq!(key_for(&k, "c/d"), Some(String::new()), "set again replaces");
    let k = without_key(&k, "a/b");
    assert_eq!(key_for(&k, "a/b"), None);
    assert_eq!(key_for(&k, "c/d"), Some(String::new()));
}

// ---- the decision ----

fn ok_list() -> Fetched {
    Fetched::Got(list_text().into_bytes())
}

fn file() -> AddonFile {
    AddonFile { name: "holo-torrentio-linux-x64".into(), size: 456, sha256: SHA.into() }
}

fn run(src: &str, known: Option<&str>, list: Fetched, sig: Fetched, pubkey: Fetched) -> Result<Plan, String> {
    plan(src, known, "linux-x64", list, sig, pubkey)
}

#[test]
fn a_source_with_no_key_works_unsigned_and_is_remembered_as_keyless() {
    for src in [ADDON_SOURCE, "someone/else"] {
        let p = run(src, None, ok_list(), Fetched::Missing, Fetched::Missing).unwrap();
        assert_eq!(p, Plan::List { file: file(), version: "0.2.0".into(), learn: Some(String::new()) });
        // Seen before as keyless: it keeps working, even if a key shows up later.
        let (_, key) = test_key();
        let p = run(src, Some(""), ok_list(), Fetched::Missing, Fetched::Got(key.into_bytes())).unwrap();
        assert_eq!(p, Plan::List { file: file(), version: "0.2.0".into(), learn: None });
    }
}

#[test]
fn a_source_with_a_key_is_remembered_and_its_list_must_verify() {
    let (sk, key) = test_key();
    let l = list_text();
    let p = run("someone/else", None, ok_list(), signed(&sk, l.as_bytes()), Fetched::Got(format!("{key}\n").into_bytes())).unwrap();
    assert_eq!(p, Plan::List { file: file(), version: "0.2.0".into(), learn: Some(key.clone()) });
    // The next time the key is known: nothing new to learn.
    let p = run("someone/else", Some(&key), ok_list(), signed(&sk, l.as_bytes()), Fetched::Missing).unwrap();
    assert_eq!(p, Plan::List { file: file(), version: "0.2.0".into(), learn: None });
}

#[test]
fn a_different_key_or_a_missing_signature_is_refused_with_the_one_sentence() {
    let (sk, key) = test_key();
    let other = SigningKey::from_bytes(&[9u8; 32]);
    let l = list_text();
    for sig in [Fetched::Missing, signed(&other, l.as_bytes()), signed(&sk, b"something else")] {
        assert_eq!(run("someone/else", Some(&key), ok_list(), sig, Fetched::Missing), Err(KEY_CHANGED.to_string()));
    }
    // The built-in source has no special case.
    assert_eq!(run(ADDON_SOURCE, Some(&key), ok_list(), Fetched::Missing, Fetched::Missing), Err(KEY_CHANGED.to_string()));
}

#[test]
fn removing_and_adding_again_accepts_the_new_key() {
    let (_, old) = test_key();
    let new_sk = SigningKey::from_bytes(&[9u8; 32]);
    let new_key = b64(new_sk.verifying_key().as_bytes());
    let l = list_text();
    let mut keys = with_key("", "someone/else", &old);
    assert!(run("someone/else", key_for(&keys, "someone/else").as_deref(), ok_list(), signed(&new_sk, l.as_bytes()), Fetched::Got(new_key.clone().into_bytes())).is_err());
    keys = without_key(&keys, "someone/else");
    let p = run("someone/else", key_for(&keys, "someone/else").as_deref(), ok_list(), signed(&new_sk, l.as_bytes()), Fetched::Got(new_key.clone().into_bytes())).unwrap();
    assert_eq!(p, Plan::List { file: file(), version: "0.2.0".into(), learn: Some(new_key) });
}

#[test]
fn a_signed_list_with_one_changed_byte_is_refused() {
    let (sk, key) = test_key();
    let l = list_text();
    let sig = signed(&sk, l.as_bytes());
    let changed = l.replace("456", "457").into_bytes();
    assert_eq!(run("someone/else", Some(&key), Fetched::Got(changed.clone()), sig.clone(), Fetched::Missing), Err(KEY_CHANGED.to_string()));
    // A source seen for the first time that names a key but does not match it.
    assert_eq!(run("someone/else", None, Fetched::Got(changed), sig, Fetched::Got(key.into_bytes())), Err(KEY_MISMATCH.to_string()));
}

#[test]
fn a_key_file_that_cannot_be_read_is_refused() {
    let e = run("someone/else", None, ok_list(), Fetched::Missing, Fetched::Got(b"junk".to_vec())).unwrap_err();
    assert!(e.contains("key"), "{e}");
}

#[test]
fn a_missing_list_falls_back_to_the_old_pins_on_the_built_in_source_only() {
    assert_eq!(run(ADDON_SOURCE, None, Fetched::Missing, Fetched::Missing, Fetched::Missing), Ok(Plan::OldPins));
    let e = run("someone/else", None, Fetched::Missing, Fetched::Missing, Fetched::Missing).unwrap_err();
    assert!(e.contains("no add-on list"), "{e}");
}

#[test]
fn other_failures_never_fall_back() {
    for src in [ADDON_SOURCE, "someone/else"] {
        assert_eq!(run(src, None, Fetched::Failed("The download answered 500".into()), Fetched::Missing, Fetched::Missing), Err("The download answered 500".into()));
        let e = run(src, None, Fetched::Got(b"nonsense".to_vec()), Fetched::Missing, Fetched::Missing).unwrap_err();
        assert!(e.contains("could not be read"), "{e}");
    }
}

#[test]
fn a_list_without_this_device_is_refused() {
    let l = r#"{"version":"1","files":{"windows-x64":{"name":"a.exe","size":5,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}}"#;
    let e = run(ADDON_SOURCE, None, Fetched::Got(l.into()), Fetched::Missing, Fetched::Missing).unwrap_err();
    assert!(e.contains("no add-on for this device"), "{e}");
}

#[test]
fn this_device_has_a_name_in_the_list() {
    assert!(["android-arm64", "linux-x64", "windows-x64", "macos-arm64"].contains(&platform()));
}

// ---- the same decision for the phone, as one line of JSON ----

fn json(source: &str, keys: &str, list: Fetched, sig: Fetched, pubkey: Fetched) -> serde_json::Value {
    serde_json::from_str(&plan_json(source, keys, "android-arm64", list, sig, pubkey)).unwrap()
}

#[test]
fn the_phones_answer_says_what_to_download_or_why_not() {
    let v = json("someone/else", "", ok_list(), Fetched::Missing, Fetched::Missing);
    assert_eq!(v["mode"], "list");
    assert_eq!((v["name"].as_str(), v["size"].as_u64(), v["sha256"].as_str(), v["version"].as_str()), (Some("libholo_torrentio-android-arm64.so"), Some(123), Some(SHA), Some("0.2.0")));
    assert_eq!(v["learn"], "", "a page that offers no key is remembered as keyless");
    let v = json("someone/else", "someone/else|", ok_list(), Fetched::Missing, Fetched::Missing);
    assert!(v["learn"].is_null());
    assert_eq!(json(ADDON_SOURCE, "", Fetched::Missing, Fetched::Missing, Fetched::Missing)["mode"], "old");
    assert!(json("someone/else", "", Fetched::Missing, Fetched::Missing, Fetched::Missing)["error"].as_str().unwrap().contains("no add-on list"));
    let (_, key) = test_key();
    let v = json("someone/else", &format!("someone/else|{key}"), ok_list(), Fetched::Missing, Fetched::Missing);
    assert_eq!(v["error"], KEY_CHANGED);
}

// ---- is there an update? ----

fn listed(size: u64, sha: &str) -> AddonFile {
    AddonFile { name: "x".into(), size, sha256: sha.into() }
}

fn have(version: &str, size: u64, sha: &str) -> Installed {
    Installed { version: version.into(), size, sha256: sha.into() }
}

#[test]
fn a_newer_version_is_offered_and_an_equal_or_older_one_is_not() {
    let f = listed(2, "b");
    assert_eq!(update_offer("0.2.0", &f, &have("0.1.0", 1, "a")), Some("0.2.0".to_string()));
    assert_eq!(update_offer("0.2.0", &f, &have("0.2.0", 1, "a")), None, "the same version: nothing, whatever the sums");
    assert_eq!(update_offer("0.1.0", &f, &have("0.2.0", 1, "a")), None, "an older list is not an update");
    assert_eq!(update_offer("0.10.0", &f, &have("0.9.0", 1, "a")), Some("0.10.0".to_string()), "numbers, not letters");
    assert_eq!(update_offer("v1.0", &f, &have("0.9.9", 1, "a")), Some("v1.0".to_string()), "a leading v is not a difference");
    assert_eq!(update_offer("1.0.1", &f, &have("1.0", 1, "a")), Some("1.0.1".to_string()), "a longer number is newer");
    assert_eq!(update_offer("1.0.0", &f, &have("1.0", 1, "a")), None, "1.0.0 is 1.0");
}

#[test]
fn where_the_installed_version_is_not_known_a_different_file_is_offered() {
    let f = listed(2, "b");
    assert_eq!(update_offer("0.2.0", &f, &have("", 1, "a")), Some("0.2.0".to_string()), "another size and sum");
    assert_eq!(update_offer("0.2.0", &f, &have("", 2, "a")), Some("0.2.0".to_string()), "same size, other sum");
    assert_eq!(update_offer("0.2.0", &f, &have("", 2, "B")), None, "the same file, whatever the capitals");
}

#[test]
fn the_check_answers_in_one_line_for_the_phone() {
    let list = list_text();
    let got = |installed: Installed| check_json("a/b", "", "android-arm64", Fetched::Got(list.clone().into_bytes()), Fetched::Missing, Fetched::Missing, &installed);
    assert_eq!(got(have("0.1.0", 1, "a")), r#"{"update":"0.2.0"}"#);
    assert_eq!(got(have("0.2.0", 123, SHA)), "{}");
    assert!(check_json("a/b", "", "android-arm64", Fetched::Missing, Fetched::Missing, Fetched::Missing, &have("0.1.0", 1, "a")).contains("error"), "no list: said, and the host stays quiet about it");
    assert!(check_json("a/b", "", "plan9", Fetched::Got(list.into_bytes()), Fetched::Missing, Fetched::Missing, &have("0.1.0", 1, "a")).contains("error"), "no file for this device");
}

#[test]
fn a_signed_page_is_checked_the_same_way_for_an_update() {
    let (sk, key) = test_key();
    let list = list_text();
    let installed = have("0.1.0", 1, "a");
    // The page's key is remembered: the list must verify against it.
    let keys = format!("a/b|{key}");
    let ok = check_json("a/b", &keys, "linux-x64", Fetched::Got(list.clone().into_bytes()), signed(&sk, list.as_bytes()), Fetched::Missing, &installed);
    assert_eq!(ok, r#"{"update":"0.2.0"}"#);
    let bad = check_json("a/b", &keys, "linux-x64", Fetched::Got(list.clone().into_bytes()), Fetched::Missing, Fetched::Missing, &installed);
    assert!(bad.contains("error"), "{bad}");
}
