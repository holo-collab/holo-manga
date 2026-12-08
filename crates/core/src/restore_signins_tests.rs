//! Restoring a backup that carries list sign-ins, with made-up accounts only: what comes back
//! (each field, the end time, the registration it was issued to), a second restore over the
//! first, a restore over a different signed-in state, and a token already past its end.

use super::*;
use holo_track::accounts::{Account, accounts_dir, load_accounts, save_account};
use holo_track::trackers::{ANILIST, KITSU, MANGAUPDATES, MYANIMELIST, SHIKIMORI};
use holo_track::{Job, Platform, Token};

const FAR: i64 = 4_102_444_800_000;
const PAST: i64 = 1_000_000_000_000;

fn acct(tracker: i32, token: &str, renew: Option<&str>, expires_ms: i64, user: &str, client: Option<Platform>) -> Account {
    Account { tracker, token: Token::new(token.into()), renew: renew.map(|r| Token::new(r.into())), expires_ms, expired: false, user: user.into(), client }
}

fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("holo-restore-signins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn one_title(db: &MangaDb) {
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Made Up".into(), in_library: true, ..Default::default() }).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
}

/// A device with `accounts` signed in, and a backup of it made with the sign-ins switch on.
fn backup_with(accounts: &[Account], name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = folder(&format!("{name}-src"));
    for a in accounts {
        save_account(&dir, a).unwrap();
    }
    let db = MangaDb::open_in_memory().unwrap();
    one_title(&db);
    let mut st = AppState::new(3.0);
    st.on_tracking_start(&dir, vec![ANILIST, MYANIMELIST, KITSU, SHIKIMORI, MANGAUPDATES], &db);
    st.settings.tracking_backup_sign_ins = true;
    let file = dir.join("b.tachibk");
    assert!(st.create_backup(&db, &file, false));
    (dir, file)
}

fn device(name: &str, local: &[Account]) -> (std::path::PathBuf, MangaDb, AppState) {
    let dir = folder(name);
    for a in local {
        save_account(&dir, a).unwrap();
    }
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.on_tracking_start(&dir, vec![ANILIST, MYANIMELIST, KITSU, SHIKIMORI, MANGAUPDATES], &db);
    (dir, db, st)
}

fn five() -> Vec<Account> {
    vec![
        acct(MYANIMELIST, "mal-tok", Some("mal-ren"), FAR, "", Some(Platform::Desktop)),
        acct(ANILIST, "ani-tok", None, FAR, "4242", Some(Platform::Desktop)),
        acct(KITSU, "kit-tok", Some("kit-ren"), FAR, "77", Some(Platform::Phone)),
        acct(SHIKIMORI, "shi-tok", Some("shi-ren"), FAR, "88", Some(Platform::Desktop)),
        acct(MANGAUPDATES, "mu-tok", None, 0, "99", None),
    ]
}

fn same(a: &Account, b: &Account) -> bool {
    (a.tracker, a.token.expose(), a.renew.as_ref().map(|t| t.expose()), a.expires_ms, a.expired, &a.user, a.client)
        == (b.tracker, b.token.expose(), b.renew.as_ref().map(|t| t.expose()), b.expires_ms, b.expired, &b.user, b.client)
}

#[test]
fn every_sign_in_comes_back_whole_and_a_second_restore_changes_nothing() {
    let (src, file) = backup_with(&five(), "whole");
    let (dir, mut db, mut st) = device("whole-dst", &[]);
    assert!(!st.tracking_on());
    st.restore_backup(&mut db, &file, false);
    let want = load_accounts(&src);
    let got = load_accounts(&dir);
    assert_eq!(got.len(), 5);
    for (w, g) in want.iter().zip(&got) {
        assert!(same(w, g), "{w:?} vs {g:?}");
    }
    assert_eq!(got.iter().find(|a| a.tracker == ANILIST).unwrap().expires_ms, FAR, "the end time is kept");
    assert_eq!(got.iter().find(|a| a.tracker == KITSU).unwrap().client, Some(Platform::Phone), "the registration is kept");
    assert_eq!(got.iter().find(|a| a.tracker == MANGAUPDATES).unwrap().client, None);
    assert_eq!(st.tracking.accounts.len(), 5);
    assert!(st.tracking.accounts.iter().all(|a| !a.expired));
    assert_eq!(st.toast_msg, "Restored 1 manga and your list sign-ins");
    // Each restored site is asked once who the sign-in belongs to (the only thing that would use the network).
    let checks: Vec<_> = st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Tracking(Job::CheckAccount { .. }))).collect();
    assert_eq!(checks.len(), 5);

    // Again, over the first: one file per site, nothing lost, nothing doubled, the library once.
    st.restore_backup(&mut db, &file, false);
    let again = load_accounts(&dir);
    assert_eq!(again.len(), 5);
    for (w, g) in want.iter().zip(&again) {
        assert!(same(w, g));
    }
    assert_eq!(std::fs::read_dir(accounts_dir(&dir)).unwrap().count(), 5);
    assert_eq!(st.tracking.accounts.len(), 5);
    assert_eq!(db.count_library(0), 1);
    let _ = (std::fs::remove_dir_all(&src), std::fs::remove_dir_all(&dir));
}

#[test]
fn a_restore_over_a_different_signed_in_state_replaces_the_same_sites_and_keeps_the_others() {
    let (src, file) = backup_with(&[acct(ANILIST, "ani-backup", None, FAR, "1", Some(Platform::Desktop)), acct(MYANIMELIST, "mal-backup", Some("r"), FAR, "", Some(Platform::Desktop))], "over");
    // Here: AniList is signed in as someone else, Kitsu too, and MyAnimeList is not.
    let (dir, mut db, mut st) = device("over-dst", &[acct(ANILIST, "ani-local", None, FAR + 1000, "2", Some(Platform::Phone)), acct(KITSU, "kit-local", None, FAR, "3", Some(Platform::Phone))]);
    st.restore_backup(&mut db, &file, false);
    let got = load_accounts(&dir);
    let of = |t: i32| got.iter().find(|a| a.tracker == t).map(|a| (a.token.expose().to_string(), a.user.clone(), a.client));
    // The backup's wins for a site both have, whichever is newer; the others are left alone.
    assert_eq!(of(ANILIST), Some(("ani-backup".into(), "1".into(), Some(Platform::Desktop))));
    assert_eq!(of(MYANIMELIST).map(|a| a.0), Some("mal-backup".into()));
    assert_eq!(of(KITSU).map(|a| a.0), Some("kit-local".into()));
    assert_eq!(got.len(), 3);
    assert_eq!(st.toast_msg, "Restored 1 manga and your list sign-ins");
    let _ = (std::fs::remove_dir_all(&src), std::fs::remove_dir_all(&dir));
}

#[test]
fn a_token_already_past_its_end_is_restored_as_signed_in_until_the_site_says_otherwise() {
    let (src, file) = backup_with(&[acct(ANILIST, "ani-old", None, PAST, "1", Some(Platform::Desktop))], "past");
    let (dir, mut db, mut st) = device("past-dst", &[]);
    st.restore_backup(&mut db, &file, false);
    // No clock decides it here: the row says signed in, and the one check each site gets is queued.
    assert!(!st.tracking.accounts[0].expired);
    assert_eq!(st.tracking_rows()[0].2, SetRowKind::Value("Signed in".into()));
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::CheckAccount { tracker }) if *tracker == ANILIST)));
    // When the site refuses it, the worker says so and the row asks to sign in again.
    st.on_tracking_event(holo_track::Event::NeedsSignIn { tracker: ANILIST }, &db);
    let rows = st.tracking_rows();
    assert_eq!((rows[0].1.as_str(), rows[0].2.clone()), ("Sign in again", SetRowKind::Action("Sign in")));
    let _ = (std::fs::remove_dir_all(&src), std::fs::remove_dir_all(&dir));
}

#[test]
fn an_account_already_refused_is_not_carried_into_a_backup() {
    let mut dead = acct(ANILIST, "ani-dead", None, FAR, "1", Some(Platform::Desktop));
    dead.expired = true;
    let (src, file) = backup_with(&[dead, acct(MYANIMELIST, "mal-ok", Some("r"), FAR, "", None)], "dead");
    let got = manga_core_backup_sign_ins(&file);
    assert_eq!(got, vec![MYANIMELIST]);
    let _ = std::fs::remove_dir_all(&src);
}

fn manga_core_backup_sign_ins(file: &std::path::Path) -> Vec<i32> {
    crate::backup::backup_sign_ins(file).iter().map(|a| a.tracker).collect()
}
