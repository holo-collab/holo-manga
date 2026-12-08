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

// ---- The making side: every way a backup file is made carries every signed-in site, with the switch on, and none with it off ----

use holo_track::trackers::{BANGUMI, COMICK, HIKKA, MANGABAKA};

const EVERY_SITE: [i32; 9] = [ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI, HIKKA, MANGABAKA, COMICK];

fn all_sites() -> Vec<Account> {
    EVERY_SITE.iter().map(|&t| acct(t, &format!("tok-{t}"), (t != ANILIST && t != MANGAUPDATES).then_some("ren"), FAR, "9", Some(Platform::Desktop))).collect()
}

/// A device that is signed in everywhere, with its database on disk beside the sign-ins.
fn signed_in_device(name: &str) -> (std::path::PathBuf, MangaDb, AppState) {
    let dir = folder(name);
    for a in all_sites() {
        save_account(&dir, &a).unwrap();
    }
    let db = MangaDb::open(&dir.join("manga.db")).unwrap();
    one_title(&db);
    let mut st = AppState::new(3.0);
    st.on_tracking_start(&dir, EVERY_SITE.to_vec(), &db);
    (dir, db, st)
}

/// What the person does: opens Settings > Tracking and taps the "Include sign-ins in backups" row.
fn tap_the_switch(st: &mut AppState, db: &MangaDb) {
    let idx = st.tracking_rows().iter().position(|r| r.0 == "Include sign-ins in backups").expect("the row is on the page");
    st.on_tracking_row(idx, db);
}

fn sites_in(file: &std::path::Path) -> Vec<i32> {
    let mut v: Vec<i32> = crate::backup::backup_sign_ins(file).iter().map(|a| a.tracker).collect();
    v.sort();
    v
}

fn every_site_sorted() -> Vec<i32> {
    let mut v = EVERY_SITE.to_vec();
    v.sort();
    v
}

#[test]
fn the_switch_defaults_to_off_and_is_kept_across_a_restart() {
    let (dir, db, mut st) = signed_in_device("switch");
    assert!(!st.settings.tracking_backup_sign_ins);
    tap_the_switch(&mut st, &db);
    assert!(st.settings.tracking_backup_sign_ins);
    assert!(MangaDb::open(&dir.join("manga.db")).unwrap().load_settings().tracking_backup_sign_ins, "saved, read again by a fresh start");
    tap_the_switch(&mut st, &db);
    assert!(!MangaDb::open(&dir.join("manga.db")).unwrap().load_settings().tracking_backup_sign_ins);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_save_backup_button_on_the_computer_and_the_phone_carries_every_site_when_on() {
    let (dir, db, mut st) = signed_in_device("button");
    let file = dir.join("by-button.tachibk");
    // Off: the picked file is a plain backup.
    st.on_backup_picked(&mut db_mut(&dir), &file, true, false);
    assert!(sites_in(&file).is_empty());
    tap_the_switch(&mut st, &db);
    // The computer: the picker answers with the file; the phone: the same call after its own picker.
    st.on_backup_picked(&mut db_mut(&dir), &file, true, false);
    assert_eq!(sites_in(&file), every_site_sorted());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The button's function wants `&mut MangaDb`; a second handle on the same file stands in.
fn db_mut(dir: &std::path::Path) -> MangaDb {
    MangaDb::open(&dir.join("manga.db")).unwrap()
}

#[test]
fn the_computers_saved_backups_on_a_timer_carry_every_site_when_on() {
    let (dir, db, mut st) = signed_in_device("timer");
    st.desktop = true;
    let out = dir.join("auto");
    std::fs::create_dir_all(&out).unwrap();
    st.settings.auto_backup_hours = 1;
    st.settings.auto_backup_folder = out.display().to_string();
    let file = out.join("holo_manga_auto_2026-12-04_12-00.tachibk");
    st.tick_auto_backup(10 * 3600, (2026, 12, 4, 12, 0), &db);
    assert!(file.exists() && sites_in(&file).is_empty());
    tap_the_switch(&mut st, &db);
    st.tick_auto_backup(20 * 3600, (2026, 12, 4, 12, 0), &db);
    assert_eq!(sites_in(&file), every_site_sorted());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_phones_saved_backups_on_a_timer_carry_every_site_when_on() {
    let (dir, db, mut st) = signed_in_device("phone-timer");
    let out = dir.join("auto.tachibk");
    // The phone's job opens the database itself, with nothing of the running app: it reads the switch from there.
    crate::backup::write_auto_backup(&dir.join("manga.db"), &out).unwrap();
    assert!(sites_in(&out).is_empty());
    tap_the_switch(&mut st, &db);
    crate::backup::write_auto_backup(&dir.join("manga.db"), &out).unwrap();
    assert_eq!(sites_in(&out), every_site_sorted());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_site_signed_in_after_the_start_is_in_the_next_backup() {
    let (dir, db, mut st) = signed_in_device("late");
    let _ = std::fs::remove_file(holo_track::accounts::accounts_dir(&dir).join("2.json"));
    st.on_tracking_start(&dir, EVERY_SITE.to_vec(), &db);
    tap_the_switch(&mut st, &db);
    save_account(&dir, &acct(ANILIST, "late", None, FAR, "1", Some(Platform::Desktop))).unwrap();
    st.on_tracking_event(holo_track::Event::SignedIn { tracker: ANILIST, name: "x".into(), score: holo_track::ScoreFormat::Point100 }, &db);
    let file = dir.join("late.tachibk");
    assert!(st.create_backup(&db, &file, false));
    assert_eq!(sites_in(&file), every_site_sorted());
    let _ = std::fs::remove_dir_all(&dir);
}
