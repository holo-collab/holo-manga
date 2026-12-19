//! Settings > Tracking: always listed, a row per site while signed out, the
//! switches and the waiting count once signed in, and what its taps ask of the worker.

use super::*;
use holo_track::store::{self, Field, Wish};
use holo_track::trackers::{ANILIST, MYANIMELIST};
use holo_track::{Job, Media};

fn page() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.tracking.usable = vec![ANILIST, MYANIMELIST];
    (db, st)
}

fn signed_in(st: &mut AppState, expired: bool) {
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired });
}

fn tracking_cmds(st: &mut AppState) -> Vec<AppCmd> {
    st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Tracking(_))).collect()
}

fn names(st: &AppState) -> Vec<String> {
    st.tracking_rows().into_iter().map(|r| r.0).collect()
}

#[test]
fn the_tracking_row_is_in_settings_always() {
    assert_eq!(SettingsSection::HUB.len(), 8);
    assert_eq!(SettingsSection::HUB[7], SettingsSection::Tracking);
    assert_eq!(SettingsSection::Tracking.title(), "Tracking");
    assert!(!SettingsSection::Tracking.own_page());
}

#[test]
fn signed_out_the_page_is_the_intro_and_the_trackers() {
    let (_db, st) = page();
    let rows = st.tracking_rows();
    assert_eq!(
        rows,
        vec![
            ("AniList".into(), String::new(), SetRowKind::Action("Sign in")),
            ("MyAnimeList".into(), String::new(), SetRowKind::Action("Sign in")),
        ]
    );
    assert!(!st.tracking_on());
}

#[test]
fn mangaupdates_is_offered_without_a_registration() {
    use holo_track::trackers::{BANGUMI, KITSU, MANGAUPDATES, SHIKIMORI};
    // What a build with no secrets file offers: the two browser sites and MangaUpdates.
    let (_db, mut st) = page();
    st.tracking.usable = vec![ANILIST, MYANIMELIST, MANGAUPDATES];
    let n = names(&st);
    assert_eq!(n, vec!["AniList", "MyAnimeList", "MangaUpdates"]);
    assert_eq!(st.tracking_rows()[2].2, SetRowKind::Action("Sign in"));
    for t in [KITSU, SHIKIMORI, BANGUMI] {
        assert!(!n.contains(&holo_track::tracker(t).unwrap().name.to_string()));
    }
}

#[test]
fn all_six_sites_in_their_order_when_registered() {
    use holo_track::trackers::{BANGUMI, KITSU, MANGAUPDATES, SHIKIMORI};
    let (_db, mut st) = page();
    st.tracking.usable = vec![ANILIST, MYANIMELIST, KITSU, MANGAUPDATES, SHIKIMORI, BANGUMI];
    assert_eq!(names(&st), vec!["AniList", "MyAnimeList", "Kitsu", "MangaUpdates", "Shikimori", "Bangumi"]);
    // The tap on a browser site asks the worker; on a password site it opens the typing box.
    st.tracking_sign_in(SHIKIMORI);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::SignIn { tracker: SHIKIMORI }))));
}

#[test]
fn without_a_client_a_tracker_is_not_offered() {
    let (_db, mut st) = page();
    st.tracking.usable = vec![];
    assert_eq!(names(&st), Vec::<String>::new());
    st.tracking.usable = vec![MYANIMELIST];
    assert_eq!(names(&st), vec!["MyAnimeList".to_string()]);
}

#[test]
fn signed_in_the_switches_appear() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    let rows = st.tracking_rows();
    let n: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(n, vec!["AniList", "MyAnimeList", "Update after reading", "After Mark read", "Pull read progress", "Include sign-ins in backups", "Link library", "Import from tracker", "Sync log"]);
    // A sub-line is state or a value, never an explanation.
    assert_eq!(rows[0].1, "");
    assert_eq!(rows[0].2, SetRowKind::Value("Holo Tester".into()), "one short name, the account as its value: the row never wraps");
    assert_eq!((rows[2].1.as_str(), rows[2].2.clone()), ("", SetRowKind::Toggle(true)));
    assert_eq!((rows[3].1.as_str(), rows[3].2.clone()), ("", SetRowKind::Value("Always".into())));
    assert_eq!((rows[4].1.as_str(), rows[4].2.clone()), ("", SetRowKind::Toggle(false)));
    st.tracking.waiting = 3;
    let rows = st.tracking_rows();
    assert_eq!(rows.last().unwrap().0, "Sync log");
    assert_eq!(rows.last().unwrap().2, SetRowKind::Value("3 waiting".into()));
}

#[test]
fn an_expired_sign_in_says_sign_in_again() {
    let (_db, mut st) = page();
    signed_in(&mut st, true);
    let rows = st.tracking_rows();
    assert_eq!((rows[0].0.as_str(), rows[0].1.as_str(), rows[0].2.clone()), ("AniList", "Sign in again", SetRowKind::Action("Sign in")));
}

#[test]
fn no_row_explains_itself() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 2;
    // Only state or a value may stand under a label.
    for (t, s, _) in st.tracking_rows() {
        assert!(s.is_empty() || s == "Sign in again", "{t}: {s}");
    }
}

#[test]
fn every_row_has_at_most_one_text_button() {
    let (_db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 2;
    // A row's end is one kind: a button, a switch or a value, never two buttons.
    for (_, _, k) in st.tracking_rows() {
        assert!(matches!(k, SetRowKind::Action(_) | SetRowKind::Toggle(_) | SetRowKind::Value(_) | SetRowKind::Info));
    }
}

#[test]
fn tapping_sign_in_asks_the_worker() {
    let (db, mut st) = page();
    st.on_tracking_row(0, &db);
    let cmds = tracking_cmds(&mut st);
    assert!(matches!(cmds.as_slice(), [AppCmd::Tracking(Job::SignIn { tracker: 2 })]), "{cmds:?}");
    assert_eq!(st.tracking.signing_in, Some(ANILIST));
    // A row past the end does nothing.
    let mut st2 = page().1;
    st2.on_tracking_row(9, &db);
    assert!(tracking_cmds(&mut st2).is_empty());
}

#[test]
fn an_expired_row_signs_in_again_on_a_tap() {
    let (db, mut st) = page();
    signed_in(&mut st, true);
    st.on_tracking_row(0, &db);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignIn { tracker: 2 })]));
}

#[test]
fn sign_out_asks_first_and_says_how_many_go() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    for n in 1..=3 {
        let m = db.upsert_manga(&MangaItem { source_id: 9, url: format!("/m{n}"), title: format!("T{n}"), ..Default::default() }).unwrap();
        let w = Wish { manga_id: m.id, tracker: ANILIST, media: Media::Manga, field: Field::Progress, value: 4.0, by_hand: false, title: format!("T{n}"), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
        store::put_wish(db.conn(), &w, 1_000).unwrap();
    }
    st.on_tracking_row(0, &db);
    assert!(tracking_cmds(&mut st).is_empty(), "nothing is sent before the answer");
    let a = st.tracking_alert().expect("the question is an alert");
    assert_eq!((a.title.as_str(), a.text.as_str(), a.go), ("Sign out of AniList?", "3 waiting updates dropped", "Sign out"));
    let (_, [cancel, go]) = st.tracking_alert_rects().unwrap();
    st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignOut { tracker: 2 })]));
    assert!(st.tracking_alert().is_none());
    // Cancel does nothing.
    st.on_tracking_row(0, &db);
    st.tracking_alert_tap(cancel.x + cancel.w * 0.5, cancel.y + cancel.h * 0.5, &db);
    assert!(tracking_cmds(&mut st).is_empty());
    assert!(st.tracking_alert().is_none());
}

#[test]
fn sign_out_with_nothing_waiting_is_a_plain_question() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    st.on_tracking_row(0, &db);
    let a = st.tracking_alert().unwrap();
    assert_eq!((a.title.as_str(), a.text.as_str()), ("Sign out of AniList?", ""), "no line when nothing waits");
}

#[test]
fn after_mark_read_flips_between_always_and_never() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    let at = names(&st).iter().position(|n| n == "After Mark read").unwrap();
    st.on_tracking_row(at, &db);
    assert!(!st.settings.tracking_after_mark_read);
    assert_eq!(st.tracking_rows()[at].2, SetRowKind::Value("Never".into()));
    st.on_tracking_row(at, &db);
    assert!(st.settings.tracking_after_mark_read);
    // The reading switch too.
    st.on_tracking_row(at - 1, &db);
    assert!(!st.settings.tracking_after_reading);
}

#[test]
fn the_sync_log_row_carries_the_waiting_count_and_there_is_no_retry_button_here() {
    let (db, mut st) = page();
    signed_in(&mut st, false);
    st.tracking.waiting = 4;
    let at = names(&st).len() - 1;
    assert_eq!(st.tracking_rows()[at].0, "Sync log");
    assert_eq!(st.tracking_rows()[at].2, SetRowKind::Value("4 waiting".into()));
    st.on_tracking_row(at, &db);
    assert!(tracking_cmds(&mut st).is_empty(), "the page only opens: Retry now is on the log");
    assert_eq!(st.screen, Screen::TrackingLog);
}

#[test]
fn the_rows_are_built_again_only_when_they_change() {
    let (_db, mut st) = page();
    for _ in 0..5 {
        let _ = st.tracking_rows();
    }
    assert_eq!(st.tracking.rows_built.get(), 1);
    signed_in(&mut st, false);
    let _ = st.tracking_rows();
    let _ = st.tracking_rows();
    assert_eq!(st.tracking.rows_built.get(), 2);
}

#[test]
fn the_page_opens_from_settings_and_its_rows_are_the_settings_rows() {
    let (db, mut st) = page();
    st.screen = Screen::Settings;
    let i = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::Tracking).unwrap();
    st.settings_row_tap(SettingsSection::Tracking, 0, &db);
    assert_eq!(st.settings_rows(SettingsSection::Tracking), st.tracking_rows());
    assert_eq!(i, 7);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignIn { .. })]));
}

// ---- the password box (sites that sign in with a typed name and password) ----

fn sign_in_asks(cmds: &[AppCmd]) -> Vec<(i32, String, String, String)> {
    cmds.iter()
        .filter_map(|c| match c {
            AppCmd::PromptTrackerSignIn { tracker, name, user_hint, error } => Some((*tracker, name.clone(), user_hint.clone(), error.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn signing_in_to_kitsu_asks_for_email_then_password() {
    let (_db, mut st) = page();
    // Kitsu is not in `known()` yet (a later task adds it), so the tap's own step is called.
    st.tracking.usable = vec![holo_track::trackers::KITSU, holo_track::trackers::MANGAUPDATES];
    st.tracking_sign_in(holo_track::trackers::KITSU);
    let cmds = st.take_cmds();
    assert_eq!(sign_in_asks(&cmds), vec![(3, "Kitsu".to_string(), "Email".to_string(), String::new())], "{cmds:?}");
    assert!(!cmds.iter().any(|c| matches!(c, AppCmd::Tracking(_))), "no request and no browser yet");
    assert_eq!(st.tracking.signing_in, None);
    st.tracking_sign_in(holo_track::trackers::MANGAUPDATES);
    assert_eq!(sign_in_asks(&st.take_cmds()), vec![(7, "MangaUpdates".to_string(), "Username".to_string(), String::new())]);
}

#[test]
fn a_browser_tracker_still_opens_the_browser() {
    let (_db, mut st) = page();
    st.tracking_sign_in(ANILIST);
    let cmds = st.take_cmds();
    assert!(sign_in_asks(&cmds).is_empty());
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Tracking(Job::SignIn { tracker: ANILIST }))), "{cmds:?}");
}

#[test]
fn the_answer_goes_to_the_worker_as_secrets() {
    let (_db, mut st) = page();
    st.desktop = true;
    st.on_tracker_sign_in_answer(7, "holo".into(), "pw-secret-1".into());
    let cmds = st.take_cmds();
    let jobs: Vec<&AppCmd> = cmds.iter().filter(|c| matches!(c, AppCmd::Tracking(Job::SignInPassword { tracker: 7, .. }))).collect();
    assert_eq!(jobs.len(), 1, "{cmds:?}");
    let shown = format!("{jobs:?}");
    assert!(!shown.contains("pw-secret") && !shown.contains("holo"), "{shown}");
    assert_eq!(st.tracking.signing_in, Some(7));
    let p = st.tracking_panel().expect("the panel opens");
    assert_eq!(p.kind, ModalKind::TrackSignIn);
    assert_eq!(p.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["Signing in", "Cancel"]);
    assert!(p.rows[0].waiting, "the indicator stands at its end");
    assert!(!p.rows.iter().any(|r| r.name.contains("Paste")), "no Paste row for a password sign-in");
}

#[test]
fn a_wrong_password_brings_the_box_back_with_one_red_line() {
    let (db, mut st) = page();
    st.on_tracker_sign_in_answer(7, "holo".into(), "bad".into());
    st.take_cmds();
    st.on_tracking_event(holo_track::Event::SignInRefused { tracker: 7 }, &db);
    assert_eq!(sign_in_asks(&st.take_cmds()), vec![(7, "MangaUpdates".to_string(), "Username".to_string(), "Wrong username or password".to_string())]);
    assert!(st.tracking_panel().is_none(), "the panel closed");
    assert_eq!(st.tracking.signing_in, None);
    assert!(st.tracking.sign_in_failed.is_none());
    st.on_tracker_sign_in_answer(3, "a@b.test".into(), "bad".into());
    st.take_cmds();
    st.on_tracking_event(holo_track::Event::SignInRefused { tracker: 3 }, &db);
    assert_eq!(sign_in_asks(&st.take_cmds())[0].3, "Wrong email or password");
}

#[test]
fn an_empty_answer_asks_again() {
    let (_db, mut st) = page();
    st.on_tracker_sign_in_answer(7, String::new(), "pw".into());
    let cmds = st.take_cmds();
    assert_eq!(sign_in_asks(&cmds).len(), 1, "{cmds:?}");
    assert!(!cmds.iter().any(|c| matches!(c, AppCmd::Tracking(_))), "no request for an empty field");
    st.on_tracker_sign_in_answer(7, "holo".into(), String::new());
    assert_eq!(sign_in_asks(&st.take_cmds()).len(), 1);
    assert_eq!(st.tracking.signing_in, None);
}

// ---- self-hosted switches ----

const KOMGA_PKG: &str = "eu.kanade.tachiyomi.extension.all.komga";

fn komga_source() -> SourceInfo {
    SourceInfo { id: 42, name: "Komga".into(), lang: "all".into(), pkg_name: KOMGA_PKG.into(), base_url: "http://k.test".into(), ..Default::default() }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("holo-core-switch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn row_of(st: &AppState, name: &str) -> usize {
    names(st).iter().position(|n| n == name).unwrap_or_else(|| panic!("no row {name}: {:?}", names(st)))
}

fn library_title(db: &MangaDb, source: i64, n: i64) -> MangaItem {
    db.upsert_manga(&MangaItem { source_id: source, url: format!("/api/v1/series/{n}"), title: format!("T{n}"), in_library: true, ..Default::default() }).unwrap()
}

#[test]
fn a_switch_row_shows_only_with_its_extension() {
    let (_db, mut st) = page();
    assert_eq!(names(&st), vec!["AniList", "MyAnimeList"], "no Komga source: no Komga row");
    st.sources = vec![SourceInfo { id: 7, name: "Other".into(), lang: "en".into(), pkg_name: "eu.kanade.tachiyomi.extension.en.other".into(), ..Default::default() }];
    assert!(!names(&st).contains(&"Komga".to_string()));
    st.sources = vec![komga_source()];
    let rows = st.tracking_rows();
    assert_eq!(rows.last().unwrap().clone(), ("Komga".to_string(), String::new(), SetRowKind::Toggle(false)));
    assert!(!names(&st).contains(&"Kavita".to_string()) && !names(&st).contains(&"Suwayomi".to_string()));
    assert_eq!(st.tracking_extension_source(holo_track::trackers::KOMGA), Some(42));
    assert_eq!(st.tracking_extension_source(holo_track::trackers::KAVITA), None);
    // The extension goes away: the row goes with it.
    st.sources.clear();
    assert!(!names(&st).contains(&"Komga".to_string()));
}

#[test]
fn turning_a_switch_on_counts_as_signed_in_and_links_the_library() {
    use holo_track::trackers::KOMGA;
    let (db, mut st) = page();
    let dir = temp_dir("on");
    st.tracking.data_dir = Some(dir.clone());
    st.sources = vec![komga_source()];
    let a = library_title(&db, 42, 1);
    let b = library_title(&db, 42, 2);
    let _other = library_title(&db, 7, 3);
    assert!(!st.tracking_on());
    let i = row_of(&st, "Komga");
    st.on_tracking_row(i, &db);
    assert!(st.tracking_on(), "a switch counts as signed in");
    assert_eq!(st.tracking_rows().iter().find(|r| r.0 == "Komga").unwrap().2, SetRowKind::Toggle(true));
    let jobs: Vec<_> = tracking_cmds(&mut st).into_iter().filter_map(|c| if let AppCmd::Tracking(j) = c { Some(j) } else { None }).collect();
    let ids: Vec<i64> = jobs.iter().filter_map(|j| if let Job::MatchExtension { manga_id, tracker } = j { assert_eq!(*tracker, KOMGA); Some(*manga_id) } else { None }).collect();
    assert_eq!(ids, vec![a.id, b.id], "one match for each library title of that extension, none for other sources");
    // The switch is a file with no token, so it lives through a restart.
    let got = holo_track::accounts::load_accounts(&dir);
    assert_eq!((got.len(), got[0].tracker, got[0].token.expose()), (1, KOMGA, ""));
    let mut again = AppState::new(2.0);
    again.on_tracking_start(&dir, vec![], &db);
    assert!(again.tracking_on());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn turning_it_off_asks_and_says_how_many_go() {
    use holo_track::trackers::KOMGA;
    let (db, mut st) = page();
    st.sources = vec![komga_source()];
    st.tracking.accounts.push(TrackerAccount { tracker: KOMGA, name: String::new(), expired: false });
    let m = library_title(&db, 42, 1);
    let i = row_of(&st, "Komga");
    // Nothing waits: the question has no second line.
    st.on_tracking_row(i, &db);
    let a = st.tracking_alert().expect("the shared alert");
    assert_eq!((a.title.as_str(), a.text.as_str(), a.go), ("Turn off Komga?", "", "Turn off"));
    st.tracking_answer(1, &db);
    assert!(tracking_cmds(&mut st).is_empty(), "Cancel does nothing");
    for n in 1..=3 {
        let w = Wish { manga_id: m.id, tracker: KOMGA, media: Media::Manga, field: Field::Progress, value: n as f64, by_hand: false, title: "T1".into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
        store::put_wish(db.conn(), &w, 1_000).unwrap();
    }
    st.on_tracking_row(i, &db);
    let a = st.tracking_alert().unwrap();
    assert_eq!((a.title.as_str(), a.text.as_str(), a.go), ("Turn off Komga?", "1 waiting update dropped", "Turn off"), "one wish per title waits");
    let (_, [_cancel, go]) = st.tracking_alert_rects().unwrap();
    st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
    assert!(matches!(tracking_cmds(&mut st).as_slice(), [AppCmd::Tracking(Job::SignOut { tracker: KOMGA })]));
    // Three titles waiting say three.
    for n in 2..=3 {
        let t = library_title(&db, 42, n);
        let w = Wish { manga_id: t.id, tracker: KOMGA, media: Media::Manga, field: Field::Progress, value: 1.0, by_hand: false, title: format!("T{n}"), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
        store::put_wish(db.conn(), &w, 1_000).unwrap();
    }
    st.on_tracking_row(i, &db);
    assert_eq!(st.tracking_alert().unwrap().text, "3 waiting updates dropped");
}

#[test]
fn a_removed_extension_keeps_its_waiting_updates() {
    use holo_track::trackers::KOMGA;
    let (db, mut st) = page();
    st.sources = vec![komga_source()];
    st.tracking.accounts.push(TrackerAccount { tracker: KOMGA, name: String::new(), expired: false });
    let m = library_title(&db, 42, 1);
    let w = Wish { manga_id: m.id, tracker: KOMGA, media: Media::Manga, field: Field::Progress, value: 4.0, by_hand: false, title: "T1".into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
    store::put_wish(db.conn(), &w, 1_000).unwrap();
    assert!(names(&st).contains(&"Komga".to_string()));
    st.sources.clear();
    assert!(!names(&st).contains(&"Komga".to_string()), "the row hides");
    assert!(st.tracking_on(), "the switch stays, so putting the extension back resumes");
    assert_eq!(store::waiting(db.conn()).unwrap(), 1, "the waiting update stays");
    // The log says why it waits, in the words of the worker.
    let it = store::queue_items(db.conn()).unwrap().remove(0);
    store::failed(db.conn(), it.id, &holo_track::TrackError::Temporary(holo_track::error::EXTENSION_MISSING.into()), 2_000).unwrap();
    let rows = store::queue_items(db.conn()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].last_error, "extension not available");
}

#[test]
fn the_switch_is_off_by_default_and_shows_only_when_signed_in() {
    let (db, mut st) = page();
    assert!(!names(&st).iter().any(|n| n == "Include sign-ins in backups"), "signed out: no row");
    signed_in(&mut st, false);
    let rows = st.tracking_rows();
    let i = rows.iter().position(|r| r.0 == "Include sign-ins in backups").expect("the row shows while signed in");
    assert_eq!((rows[i].1.as_str(), &rows[i].2), ("", &SetRowKind::Toggle(false)));
    assert!(!st.settings.tracking_backup_sign_ins);
    st.on_tracking_row(i, &db);
    assert!(st.settings.tracking_backup_sign_ins);
    assert!(db.load_settings().tracking_backup_sign_ins);
    assert_eq!(st.tracking_rows()[i].2, SetRowKind::Toggle(true));
    st.on_tracking_row(i, &db);
    assert!(!st.settings.tracking_backup_sign_ins);
}

#[test]
fn all_twelve_sites_in_one_list_in_their_order() {
    use holo_track::trackers::{COMICK, HIKKA, MANGABAKA};
    let (_db, mut st) = page();
    st.tracking.usable = holo_track::known().iter().copied().filter(|t| !holo_track::self_hosted(*t)).collect();
    let n = names(&st);
    assert_eq!(n, vec!["AniList", "MyAnimeList", "Kitsu", "MangaUpdates", "Shikimori", "Bangumi", "Hikka", "MangaBaka", "Comick"]);
    // Mixed states: one signed in, one that needs signing in again.
    st.tracking.accounts.push(TrackerAccount { tracker: HIKKA, name: "holo".into(), expired: false });
    st.tracking.accounts.push(TrackerAccount { tracker: COMICK, name: "holo".into(), expired: true });
    let rows = st.tracking_rows();
    let at = |name: &str| rows.iter().find(|r| r.0 == name).cloned().unwrap();
    assert_eq!(at("Hikka").2, SetRowKind::Value("holo".into()));
    assert_eq!(at("MangaBaka").2, SetRowKind::Action("Sign in"));
    assert_eq!((at("Comick").1.as_str(), at("Comick").2), ("Sign in again", SetRowKind::Action("Sign in")));
    assert!(rows.iter().all(|r| r.1.is_empty() || r.1 == "Sign in again"), "no sentence on any row: {rows:?}");
    assert_eq!(rows.iter().position(|r| r.0 == "Hikka"), Some(6), "{rows:?}");
    // A site with no client in the build is not offered.
    st.tracking.usable.retain(|t| *t != MANGABAKA);
    assert!(!names(&st).contains(&"MangaBaka".to_string()));
}

#[test]
fn the_new_sites_sign_in_with_the_browser_and_sign_out_with_a_question() {
    use holo_track::trackers::{COMICK, HIKKA, MANGABAKA};
    let (db, mut st) = page();
    st.tracking.usable = vec![HIKKA, MANGABAKA, COMICK];
    for t in [HIKKA, MANGABAKA, COMICK] {
        st.tracking_sign_in(t);
        assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(Job::SignIn { tracker }) if *tracker == t)), "{t}");
    }
    st.tracking.accounts.push(TrackerAccount { tracker: COMICK, name: "holo".into(), expired: false });
    st.on_tracking_row(2, &db);
    assert_eq!(st.tracking_alert().unwrap().title, "Sign out of Comick?");
}
