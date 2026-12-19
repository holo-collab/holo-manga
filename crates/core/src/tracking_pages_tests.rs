//! The Sync log and the Link library pages: what they list, what a tap on them asks of the
//! worker, and that nothing of them is reachable while nobody is signed in.

use super::*;
use crate::model::TrackLink;
use holo_track::store::{self, Field, LogResult, LogRow, Wish};
use holo_track::trackers::{ANILIST, MYANIMELIST};
use holo_track::{Event, Found, Job, Media};

const NOW: i64 = 1_720_000_000_000;

fn world() -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.width = 780.0;
    st.height = 1688.0;
    st.clock_ms = NOW as u64;
    st.tracking.usable = vec![ANILIST, MYANIMELIST];
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    st.settings.setup_done = true;
    (db, st)
}

fn title(db: &MangaDb, name: &str, kind: i32, private: bool) -> i64 {
    db.upsert_manga(&MangaItem { source_id: 5, url: format!("/{name}"), title: name.into(), kind, in_library: true, is_private: private, ..Default::default() }).unwrap().id
}

fn log_row(db: &MangaDb, at: i64, tracker: i32, t: &str, what: &str, result: LogResult, why: &str) {
    store::log(db.conn(), &LogRow { at_ms: at, tracker, title: t.into(), what: what.into(), result, why: why.into() }).unwrap();
}

fn wish(db: &MangaDb, manga: i64, tracker: i32, value: f64, now: i64) {
    let w = Wish { manga_id: manga, tracker, media: Media::Manga, field: Field::Progress, value, by_hand: false, title: "Frieren".into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
    store::put_wish(db.conn(), &w, now).unwrap();
}

fn texts(st: &AppState) -> Vec<String> {
    st.tracking_page_rows().iter().map(|r| r.text()).collect()
}

fn jobs(st: &mut AppState) -> Vec<Job> {
    st.take_cmds().into_iter().filter_map(|c| if let AppCmd::Tracking(j) = c { Some(j) } else { None }).collect()
}

fn tap(st: &mut AppState, db: &MangaDb, i: usize) {
    let r = st.tracking_page_row_rect(i).unwrap_or_else(|| panic!("row {i}"));
    st.tracking_page_tap(r.x + r.w * 0.3, r.y + r.h * 0.5, db);
}

fn tap_named(st: &mut AppState, db: &MangaDb, name: &str) {
    let i = st.tracking_page_rows().iter().position(|r| r.name == name).unwrap_or_else(|| panic!("no row {name}: {:?}", texts(st)));
    tap(st, db, i);
}

// ---- the Sync log ----

#[test]
fn the_log_lists_newest_first_in_plain_words() {
    let (db, mut st) = world();
    log_row(&db, NOW - 3_600_000, ANILIST, "Frieren", "chapter 42", LogResult::Sent, "");
    log_row(&db, NOW - 60_000, ANILIST, "Frieren", "chapter 43", LogResult::Sent, "");
    log_row(&db, NOW - 120_000, ANILIST, "Frieren", "status Completed", LogResult::Sent, "");
    st.open_tracking_log(&db);
    assert_eq!(st.screen, Screen::TrackingLog);
    let t = texts(&st);
    assert_eq!(t[0], "Frieren \u{b7} chapter 43 \u{b7} sent \u{b7} AniList \u{b7} 09:45");
    assert_eq!(t[1], "Frieren \u{b7} status Completed \u{b7} sent \u{b7} AniList \u{b7} 09:44");
    assert_eq!(t[2], "Frieren \u{b7} chapter 42 \u{b7} sent \u{b7} AniList \u{b7} 08:46");
    assert_eq!(st.tracking_page_rows()[0].name, "Frieren", "the first line is the title alone");
}

#[test]
fn failures_say_why_and_show_in_the_error_colour() {
    let (db, mut st) = world();
    log_row(&db, NOW - 60_000, ANILIST, "Frieren", "chapter 43", LogResult::Failed, "no connection or the site had a problem");
    log_row(&db, NOW - 120_000, ANILIST, "Frieren", "chapter 42", LogResult::Sent, "");
    st.open_tracking_log(&db);
    let rows = st.tracking_page_rows();
    let bad: Vec<&str> = rows[0].line2.iter().filter(|g| g.bad).map(|g| g.text.as_str()).collect();
    assert_eq!(bad, ["failed", "site not reachable"], "only the result word and the reason are in the error colour: {:?}", rows[0]);
    assert!(rows[1].line2.iter().all(|g| !g.bad) && !rows[1].error);
}

#[test]
fn a_log_row_is_the_title_alone_and_then_what_result_reason_tracker_time() {
    let (db, mut st) = world();
    log_row(&db, NOW, ANILIST, "Sousou no Frieren: Beyond Journey's End Special Edition Volume", "score 8.5", LogResult::Failed, "no connection or the site had a problem");
    st.open_tracking_log(&db);
    let r = &st.tracking_page_rows()[0];
    assert_eq!(r.name, "Sousou no Frieren: Beyond Journey's End Special Edition Volume");
    let words: Vec<&str> = r.line2.iter().map(|g| g.text.as_str()).collect();
    assert_eq!(words, ["score 8.5", "failed", "site not reachable", "AniList", "09:46"]);
    let ranks: Vec<Rank> = r.line2.iter().map(|g| g.rank).collect();
    assert_eq!(ranks, [Rank::Keep, Rank::Keep, Rank::Reason, Rank::Tracker, Rank::Time]);
}

/// One letter is one unit wide.
fn units(t: &str) -> f32 {
    t.chars().count() as f32
}

fn line_of(pieces: &[(String, bool)]) -> String {
    pieces.iter().map(|p| p.0.as_str()).collect()
}

fn segs() -> Vec<Seg> {
    let g = |t: &str, rank, bad| Seg { text: t.into(), bad, rank };
    vec![g("score 8.5", Rank::Keep, false), g("failed", Rank::Keep, true), g("site not reachable", Rank::Reason, true), g("MyAnimeList", Rank::Tracker, false), g("09:26", Rank::Time, false)]
}

#[test]
fn a_too_long_second_line_drops_the_tracker_then_the_time_then_cuts_the_reason_and_never_the_result() {
    let full = "score 8.5 \u{b7} failed \u{b7} site not reachable \u{b7} MyAnimeList \u{b7} 09:26";
    let all = units(full);
    assert_eq!(line_of(&fit_line2(&segs(), all, &mut units)), full);
    let no_tracker = line_of(&fit_line2(&segs(), all - 1.0, &mut units));
    assert_eq!(no_tracker, "score 8.5 \u{b7} failed \u{b7} site not reachable \u{b7} 09:26", "the tracker goes first");
    let no_time = line_of(&fit_line2(&segs(), units(&no_tracker) - 1.0, &mut units));
    assert_eq!(no_time, "score 8.5 \u{b7} failed \u{b7} site not reachable", "then the time");
    let cut = line_of(&fit_line2(&segs(), units(&no_time) - 3.0, &mut units));
    assert!(cut.starts_with("score 8.5 \u{b7} failed \u{b7} site no") && cut.ends_with('\u{2026}') && units(&cut) <= units(&no_time) - 3.0, "{cut}");
    // Even with no room at all the result word and the number stay whole.
    let least = line_of(&fit_line2(&segs(), 1.0, &mut units));
    assert!(least.starts_with("score 8.5 \u{b7} failed"), "{least}");
    // Colours: the separators and the plain words are never in the error colour.
    let p = fit_line2(&segs(), all, &mut units);
    assert!(p.iter().filter(|x| x.1).map(|x| x.0.as_str()).eq(["failed", "site not reachable"]));
}

#[test]
fn retry_now_is_there_only_while_something_waits() {
    let (db, mut st) = world();
    let m = title(&db, "Frieren", 0, false);
    log_row(&db, NOW - 60_000, ANILIST, "Frieren", "chapter 42", LogResult::Sent, "");
    st.open_tracking_log(&db);
    assert!(!st.tracking_page_rows().iter().any(|r| r.end == PageEnd::Button("Retry now")), "{:?}", texts(&st));
    wish(&db, m, ANILIST, 43.0, NOW);
    st.on_tracking_event(Event::Changed { manga_id: m }, &db);
    let rows = st.tracking_page_rows();
    assert_eq!((rows[0].name.as_str(), &rows[0].end), ("1 waiting", &PageEnd::Button("Retry now")), "{:?}", texts(&st));
    st.cmds.clear();
    tap(&mut st, &db, 0);
    assert!(matches!(jobs(&mut st).as_slice(), [Job::RetryNow]));
}

#[test]
fn waiting_items_are_listed_above_the_history_with_their_next_try() {
    let (db, mut st) = world();
    let m = title(&db, "Frieren", 0, false);
    wish(&db, m, ANILIST, 43.0, NOW);
    let item = store::queue_items(db.conn()).unwrap().remove(0);
    store::failed(db.conn(), item.id, &holo_track::TrackError::Temporary("x".into()), NOW).unwrap();
    log_row(&db, NOW - 3_600_000, ANILIST, "Frieren", "chapter 42", LogResult::Sent, "");
    st.open_tracking_log(&db);
    let rows = st.tracking_page_rows();
    assert_eq!(rows[0].end, PageEnd::Button("Retry now"));
    assert_eq!(rows[1].text(), "Frieren \u{b7} chapter 43 \u{b7} waiting \u{b7} AniList \u{b7} next try in 1 min");
    assert_eq!(rows[2].text(), "Frieren \u{b7} chapter 42 \u{b7} sent \u{b7} AniList \u{b7} 08:46");
}

#[test]
fn a_stuck_item_can_be_dropped_by_hand() {
    let (db, mut st) = world();
    let m = title(&db, "Frieren", 0, false);
    wish(&db, m, ANILIST, 43.0, NOW - holo_track::queue::STUCK_AFTER_MS - 1000);
    let item = store::queue_items(db.conn()).unwrap().remove(0);
    store::failed(db.conn(), item.id, &holo_track::TrackError::Temporary("x".into()), NOW).unwrap();
    st.open_tracking_log(&db);
    let i = st.tracking_page_rows().iter().position(|r| r.text().contains(" \u{b7} stuck \u{b7} ")).unwrap_or_else(|| panic!("{:?}", texts(&st)));
    assert!(st.tracking_page_rows()[i].text().ends_with("stuck for 14 days"), "{}", st.tracking_page_rows()[i].text());
    st.cmds.clear();
    tap(&mut st, &db, i);
    let a = st.tracking_alert().expect("a question first");
    assert_eq!((a.title.as_str(), a.go), ("Drop this update?", "Drop"));
    assert!(jobs(&mut st).is_empty(), "nothing yet");
    let (_, [_, go]) = st.tracking_alert_rects().unwrap();
    st.tracking_alert_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, &db);
    assert!(matches!(jobs(&mut st).as_slice(), [Job::DropItem { id }] if *id == item.id));
}

#[test]
fn an_empty_log_says_so_in_one_line() {
    let (db, mut st) = world();
    st.open_tracking_log(&db);
    assert_eq!(texts(&st), vec!["Nothing sent yet".to_string()]);
}

#[test]
fn the_sync_log_row_in_settings_shows_the_waiting_count_and_opens_the_log() {
    let (db, mut st) = world();
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    st.tracking.waiting = 3;
    let rows = st.tracking_rows();
    let i = rows.iter().position(|r| r.0 == "Sync log").unwrap_or_else(|| panic!("{rows:?}"));
    assert_eq!(rows[i].2, SetRowKind::Value("3 waiting".into()));
    assert!(!rows.iter().any(|r| r.0.starts_with("Waiting updates")), "no second row for the same thing");
    st.on_tracking_row(i, &db);
    assert_eq!(st.screen, Screen::TrackingLog);
    st.tracking.waiting = 0;
    assert_eq!(st.tracking_rows()[i].2, SetRowKind::Action(""));
}

#[test]
fn a_new_event_rebuilds_the_open_log_and_nothing_else_does() {
    let (db, mut st) = world();
    st.open_tracking_log(&db);
    let _ = st.tracking_page_rows();
    let built = st.tracking.rows_built.get();
    let _ = st.tracking_page_rows();
    let _ = st.tracking_page_rows();
    assert_eq!(st.tracking.rows_built.get(), built, "asking twice builds nothing");
    log_row(&db, NOW, ANILIST, "Frieren", "chapter 43", LogResult::Sent, "");
    st.on_tracking_event(Event::Changed { manga_id: 1 }, &db);
    assert_eq!(texts(&st).len(), 1);
    assert_eq!(st.tracking.rows_built.get(), built + 1);
}

#[test]
fn a_thousand_lines_are_all_there() {
    let (db, mut st) = world();
    for i in 0..1000 {
        log_row(&db, NOW - i * 1000, ANILIST, "Frieren", &format!("chapter {i}"), LogResult::Sent, "");
    }
    st.open_tracking_log(&db);
    assert_eq!(st.tracking_page_rows().len(), 1000);
    assert!(st.tracking_page_max_scroll() > 0.0);
}

// ---- both pages are signed-in only ----

#[test]
fn the_pages_are_not_reachable_signed_out() {
    let (db, mut st) = world();
    st.tracking.accounts.clear();
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    st.open_tracking_log(&db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Tracking));
    st.open_tracking_link_library(&db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Tracking));
    assert!(!st.tracking_rows().iter().any(|r| r.0 == "Sync log" || r.0 == "Link library"), "{:?}", st.tracking_rows());
}

#[test]
fn signing_out_while_a_page_is_open_leaves_it() {
    let (db, mut st) = world();
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    st.open_tracking_log(&db);
    st.on_tracking_event(Event::SignedOut { tracker: ANILIST, dropped: 0 }, &db);
    assert!(!matches!(st.screen, Screen::TrackingLog), "{:?}", st.screen);
}

// ---- the Link library ----

fn library_world() -> (MangaDb, AppState, [i64; 4]) {
    let (db, mut st) = world();
    let open = title(&db, "Sousou no Frieren", 0, false);
    let private = title(&db, "Hidden", 0, true);
    let linked = title(&db, "Already", 0, false);
    store::save_link(db.conn(), linked, &TrackLink { tracker_id: ANILIST, remote_id: 5, title: "Already".into(), ..Default::default() }).unwrap();
    let anime = title(&db, "Some Anime", 1, false);
    st.load_from_db(&db);
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    (db, st, [open, private, linked, anime])
}

fn found(i: i64, name: &str) -> Found {
    Found { remote_id: 1000 + i, title: name.into(), cover_url: String::new(), kind_word: "Manga".into(), year: Some(2020), total: 120, url: String::new(), on_list: false, ..Default::default() }
}

fn start(st: &mut AppState, db: &MangaDb) {
    st.open_tracking_link_library(db);
    tap_named(st, db, "Find matches");
}

#[test]
fn only_unlinked_open_titles_of_that_kind_are_searched() {
    let (db, mut st, ids) = library_world();
    st.open_tracking_link_library(&db);
    assert_eq!(st.screen, Screen::TrackingLinkLibrary);
    assert_eq!(texts(&st)[..2], ["Site".to_string(), "Titles".to_string()]);
    st.cmds.clear();
    tap_named(&mut st, &db, "Find matches");
    let j = jobs(&mut st);
    match j.as_slice() {
        [Job::MatchLibrary { tracker, media, titles }] => {
            assert_eq!((*tracker, *media), (ANILIST, Media::Manga));
            assert_eq!(titles, &vec![(ids[0], "Sousou no Frieren".to_string())], "one open, unlinked manga: not the private, linked or anime one");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_choosing_rows_flip_the_site_and_the_kind() {
    let (db, mut st, ids) = library_world();
    st.tracking.accounts.push(TrackerAccount { tracker: MYANIMELIST, name: "x".into(), expired: false });
    st.open_tracking_link_library(&db);
    assert_eq!(st.tracking_page_rows()[0].end, PageEnd::Value("AniList".into()));
    tap_named(&mut st, &db, "Site");
    assert_eq!(st.tracking_page_rows()[0].end, PageEnd::Value("MyAnimeList".into()));
    tap_named(&mut st, &db, "Titles");
    assert_eq!(st.tracking_page_rows()[1].end, PageEnd::Value("Anime".into()));
    st.cmds.clear();
    tap_named(&mut st, &db, "Find matches");
    assert!(matches!(jobs(&mut st).as_slice(), [Job::MatchLibrary { tracker: 1, media: Media::Anime, titles }] if titles == &vec![(ids[3], "Some Anime".to_string())]));
}

#[test]
fn a_same_title_starts_ticked_and_a_near_one_does_not() {
    let (db, mut st, ids) = library_world();
    let second = title(&db, "Frieren", 0, false);
    st.load_from_db(&db);
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Sousou No Frieren!")] }, &db);
    st.on_tracking_event(Event::Matched { manga_id: second, results: vec![found(2, "Sousou no Frieren")] }, &db);
    let rows = st.tracking_page_rows();
    let a = rows.iter().find(|r| r.name == "Sousou no Frieren").unwrap();
    let b = rows.iter().find(|r| r.name == "Frieren").unwrap();
    assert_eq!(a.end, PageEnd::Tick(true));
    assert_eq!(a.sub, "100% \u{b7} Sousou No Frieren!");
    assert_eq!(b.end, PageEnd::Tick(false));
    assert!(b.sub.ends_with(" \u{b7} Sousou no Frieren") && !b.sub.starts_with("100%"), "{}", b.sub);
}

#[test]
fn no_match_says_so_and_cannot_be_ticked() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![] }, &db);
    let i = st.tracking_page_rows().iter().position(|r| r.name == "Sousou no Frieren").unwrap();
    assert_eq!(st.tracking_page_rows()[i].sub, "No match found");
    assert_eq!(st.tracking_page_rows()[i].end, PageEnd::Tick(false));
    let r = st.tracking_page_row_rect(i).unwrap();
    st.tracking_page_tap(r.x + r.w - 20.0, r.y + r.h * 0.5, &db);
    assert_eq!(st.tracking_page_rows()[i].end, PageEnd::Tick(false));
}

#[test]
fn progress_is_a_line_of_state() {
    let (db, mut st, _) = library_world();
    let extra: Vec<i64> = (0..388).map(|i| title(&db, &format!("Extra {i}"), 0, false)).collect();
    st.load_from_db(&db);
    start(&mut st, &db);
    assert_eq!(st.tracking_page_rows()[0].name, "Checked 0 of 389");
    for id in &extra[..120] {
        st.on_tracking_event(Event::Matched { manga_id: *id, results: vec![] }, &db);
    }
    assert_eq!(st.tracking_page_rows()[0].name, "Checked 120 of 389");
    assert!(st.tracking.library.as_ref().unwrap().searching);
    assert!(!st.needs_scroll_frame(), "no spinner asks for frames");
    st.on_tracking_event(Event::MatchDone, &db);
    assert!(!st.tracking.library.as_ref().unwrap().searching);
}

#[test]
fn the_link_button_counts_the_ticks() {
    let (db, mut st, ids) = library_world();
    let a = title(&db, "A Title", 0, false);
    let b = title(&db, "B Title", 0, false);
    st.load_from_db(&db);
    start(&mut st, &db);
    for (m, n) in [(ids[0], "Sousou no Frieren"), (a, "A Title"), (b, "Other")] {
        st.on_tracking_event(Event::Matched { manga_id: m, results: vec![found(m, n)] }, &db);
    }
    assert_eq!(st.tracking_page_view().button().map(|b| b.name.clone()), Some("Link 2".to_string()));
    // Tick the near one: three.
    let i = st.tracking_page_rows().iter().position(|r| r.name == "B Title").unwrap();
    let r = st.tracking_page_row_rect(i).unwrap();
    st.tracking_page_tap(r.x + r.w - 20.0, r.y + r.h * 0.5, &db);
    assert_eq!(st.tracking_page_view().button().map(|b| b.name.clone()), Some("Link 3".to_string()));
}

#[test]
fn nothing_is_sent_until_link_is_pressed() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Sousou no Frieren")] }, &db);
    st.on_tracking_event(Event::MatchDone, &db);
    let sent: Vec<Job> = jobs(&mut st).into_iter().filter(|j| matches!(j, Job::Look { .. })).collect();
    assert!(sent.is_empty());
    assert!(store::get_link(db.conn(), ids[0], ANILIST).unwrap().is_none());
    assert!(store::queue_items(db.conn()).unwrap().is_empty());
}

#[test]
fn linking_goes_through_the_same_path_as_one_title() {
    let (db, mut st, ids) = library_world();
    let b = title(&db, "B Title", 0, false);
    st.load_from_db(&db);
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Sousou no Frieren")] }, &db);
    st.on_tracking_event(Event::Matched { manga_id: b, results: vec![found(2, "Other")] }, &db);
    st.on_tracking_event(Event::MatchDone, &db);
    st.cmds.clear();
    tap_named(&mut st, &db, "Link 1");
    let looks: Vec<(i64, i64)> = jobs(&mut st).into_iter().filter_map(|j| if let Job::Look { manga_id, found, .. } = j { Some((manga_id, found.remote_id)) } else { None }).collect();
    assert_eq!(looks, vec![(ids[0], 1001)], "one Look per ticked row");
    assert_eq!(texts(&st)[0], "Linking 0 of 1");
    st.on_tracking_event(Event::Looked { manga_id: ids[0], tracker: ANILIST, found: found(1, "Sousou no Frieren"), entry: None }, &db);
    assert_eq!(store::get_link(db.conn(), ids[0], ANILIST).unwrap().map(|l| l.remote_id), Some(1001));
    assert_eq!(wishes(&db).len(), 1, "the add waits in the queue like a single link");
    assert_eq!(texts(&st)[0], "Linked 1");
    assert!(!texts(&st).iter().any(|t| t == "Sousou no Frieren"), "the linked row is gone");
    assert!(texts(&st).iter().any(|t| t == "B Title"), "the unticked row is still there");
}

fn wishes(db: &MangaDb) -> Vec<Wish> {
    store::queue_items(db.conn()).unwrap().into_iter().map(|i| i.wish).collect()
}

#[test]
fn a_link_that_could_not_be_made_is_counted_in_the_error_colour() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Sousou no Frieren")] }, &db);
    st.on_tracking_event(Event::MatchDone, &db);
    tap_named(&mut st, &db, "Link 1");
    st.on_tracking_event(Event::LookFailed { manga_id: ids[0], tracker: ANILIST, why: "no connection".into() }, &db);
    let r = &st.tracking_page_rows()[0];
    assert!(r.error && r.name == "1 could not be linked", "{r:?}");
}

#[test]
fn choosing_another_result_ticks_it() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Frieren Side Story")] }, &db);
    st.on_tracking_event(Event::MatchDone, &db);
    assert_eq!(st.tracking_page_rows().iter().find(|r| r.name == "Sousou no Frieren").unwrap().end, PageEnd::Tick(false));
    st.cmds.clear();
    tap_named(&mut st, &db, "Sousou no Frieren");
    assert_eq!(st.modal_shape().map(|s| s.0), Some(ModalKind::TrackSearch));
    let ticket = jobs(&mut st).into_iter().find_map(|j| if let Job::Search { ticket, query, .. } = j { assert_eq!(query, "Sousou no Frieren"); Some(ticket) } else { None }).expect("a search");
    st.on_tracking_event(Event::Found { ticket, tracker: ANILIST, results: Ok(vec![found(7, "Sousou no Frieren"), found(8, "Another")]) }, &db);
    let p = st.tracking_panel().unwrap();
    let k = p.rows.iter().position(|r| r.name == "Another").unwrap();
    let r = st.tracking_row_rect(k).unwrap();
    assert!(st.tracking_panel_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db));
    assert!(st.tracking_panel().is_none(), "the search closes");
    assert!(jobs(&mut st).iter().all(|j| !matches!(j, Job::Look { .. })), "choosing links nothing");
    let row = st.tracking_page_rows().iter().find(|r| r.name == "Sousou no Frieren").cloned().unwrap();
    assert_eq!(row.end, PageEnd::Tick(true));
    assert!(row.sub.ends_with(" \u{b7} Another"), "{}", row.sub);
    assert!(store::get_link(db.conn(), ids[0], ANILIST).unwrap().is_none());
}

#[test]
fn cancelling_midway_leaves_nothing_half_linked() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Sousou no Frieren")] }, &db);
    st.cmds.clear();
    assert_eq!(st.library_header_word(), "Cancel");
    st.tracking_header_tap(&db);
    assert!(matches!(jobs(&mut st).as_slice(), [Job::MatchLibrary { titles, .. }] if titles.is_empty()), "the rest is stopped");
    assert_eq!(texts(&st)[..3], ["Site".to_string(), "Titles".to_string(), "Find matches".to_string()]);
    assert!(store::get_link(db.conn(), ids[0], ANILIST).unwrap().is_none());
    assert!(wishes(&db).is_empty());
    // A late answer from before the cancel changes nothing.
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "x")] }, &db);
    assert_eq!(texts(&st)[0], "Site");
}

#[test]
fn leaving_the_page_while_searching_stops_the_rest() {
    let (db, mut st, _) = library_world();
    start(&mut st, &db);
    st.cmds.clear();
    st.handle_back(&db);
    assert!(matches!(jobs(&mut st).as_slice(), [Job::MatchLibrary { titles, .. }] if titles.is_empty()));
    assert!(st.tracking.library.is_none());
}

#[test]
fn a_check_that_stops_says_why() {
    let (db, mut st, _) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::MatchFailed { why: "Sign in again.".into() }, &db);
    let r = &st.tracking_page_rows()[0];
    assert!(r.error && r.name == "Stopped: Sign in again", "{:?}", texts(&st));
    assert!(!st.tracking.library.as_ref().unwrap().searching);
}

#[test]
fn private_titles_never_appear_even_when_the_site_answers_for_them() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[1], results: vec![found(1, "Hidden")] }, &db);
    assert!(!texts(&st).iter().any(|t| t.contains("Hidden")), "{:?}", texts(&st));
}

#[test]
fn several_hundred_rows_scroll() {
    let (db, mut st, _) = library_world();
    let extra: Vec<i64> = (0..400).map(|i| title(&db, &format!("Extra {i}"), 0, false)).collect();
    st.load_from_db(&db);
    start(&mut st, &db);
    for id in &extra {
        st.on_tracking_event(Event::Matched { manga_id: *id, results: vec![] }, &db);
    }
    assert!(st.tracking_page_max_scroll() > 1000.0);
    let built = st.tracking.rows_built.get();
    let _ = st.tracking_page_rows();
    assert_eq!(st.tracking.rows_built.get(), built);
}

#[test]
fn the_foot_button_reads_link_and_is_greyed_when_nothing_is_ticked_and_never_says_link_0() {
    let (db, mut st, ids) = library_world();
    start(&mut st, &db);
    st.on_tracking_event(Event::Matched { manga_id: ids[0], results: vec![found(1, "Other")] }, &db);
    let v = st.tracking_page_view();
    let b = v.button().unwrap();
    assert_eq!((b.name.as_str(), b.dim, b.act), ("Link", true, PageAct::None));
    assert!(v.foot, "fixed at the foot of the page");
    let all: Vec<String> = st.tracking_page_rows().iter().map(|r| r.name.clone()).collect();
    assert!(!all.iter().any(|n| n == "Link 0"));
    st.cmds.clear();
    let r = st.tracking_page_row_rect(st.tracking_page_rows().len() - 1).unwrap();
    st.tracking_page_tap(r.x + r.w * 0.5, r.y + r.h * 0.5, &db);
    assert!(jobs(&mut st).is_empty(), "a greyed button does nothing");
}

#[test]
fn the_header_button_is_cancel_while_checking_and_start_over_after() {
    let (db, mut st, _) = library_world();
    st.open_tracking_link_library(&db);
    assert_eq!(st.library_header_word(), "");
    assert_eq!(st.header_words(), "");
    tap_named(&mut st, &db, "Find matches");
    assert_eq!((st.library_header_word(), st.header_words()), ("Cancel", "Cancel"));
    st.on_tracking_event(Event::MatchDone, &db);
    assert_eq!(st.library_header_word(), "Start over");
    st.cmds.clear();
    st.tracking_header_tap(&db);
    assert_eq!(texts(&st)[0], "Site");
}

#[test]
fn choosing_has_one_card_a_quiet_line_and_one_button_under_it() {
    let (db, mut st, _) = library_world();
    st.open_tracking_link_library(&db);
    let v = st.tracking_page_view();
    assert_eq!((v.n_states, v.n_top, v.n_card, v.note.as_str(), v.foot), (0, 2, 0, "1 title", false));
    assert!(matches!(v.top()[0].end, PageEnd::Value(ref s) if s == "AniList"));
    assert_eq!(v.button().unwrap().name, "Find matches");
}

#[test]
fn rows_of_a_card_are_one_height_and_the_foot_button_never_covers_a_row() {
    let (db, mut st, _) = library_world();
    let extra: Vec<i64> = (0..60).map(|i| title(&db, &format!("Extra {i}"), 0, false)).collect();
    st.load_from_db(&db);
    st.height = 1688.0;
    start(&mut st, &db);
    for id in &extra {
        st.on_tracking_event(Event::Matched { manga_id: *id, results: vec![found(*id, "Whatever")] }, &db);
    }
    let max = st.tracking_page_max_scroll();
    assert!(max > 0.0);
    for at in [0.0, 0.5, 1.0] {
        st.scroll_y = max * at;
        let g = st.tracking_page_geo();
        let b = g.button.unwrap();
        assert!(g.foot_top.unwrap() < b.y, "the line rows stay above is over the button");
        assert!(b.y + b.h <= st.page_bottom() + 0.5, "the button stands above the bottom");
        let v = st.tracking_page_view();
        let n = v.len();
        let first = v.n_states;
        let h = st.tracking_page_row_rect(first).unwrap().h;
        for i in first..n - 1 {
            let r = st.tracking_page_row_rect(i).unwrap();
            assert!((r.h - h).abs() < 0.01, "one height");
        }
    }
    // At the end of the page the last row is wholly above the foot line.
    st.scroll_y = max;
    let g = st.tracking_page_geo();
    let last = st.tracking_page_row_rect(st.tracking_page_view().len() - 2).unwrap();
    assert!(last.y + last.h <= g.foot_top.unwrap() + 0.5, "{} against {}", last.y + last.h, g.foot_top.unwrap());
}

#[test]
fn a_skipped_lines_reason_is_plain_and_only_a_failures_is_in_the_error_colour() {
    let (db, mut st) = world();
    log_row(&db, NOW - 60_000, ANILIST, "Frieren", "episode 14", LogResult::Skipped, "the list is already further");
    st.open_tracking_log(&db);
    let r = &st.tracking_page_rows()[0];
    assert!(r.line2.iter().all(|g| !g.bad) && r.line2.iter().any(|g| g.text == "the list is already further"), "{r:?}");
}

#[cfg(feature = "samples")]
#[test]
fn the_header_button_has_a_place_on_a_computer_too() {
    use super::modal_samples::{tracking_page_scene, SampleSetup};
    for desktop in [false, true] {
        let s = SampleSetup { look: Look::Modern, frosted: true, width: if desktop { 2560.0 } else { 780.0 }, height: 1640.0, density: 2.0, desktop };
        let (_db, st) = tracking_page_scene(s, Screen::TrackingLinkLibrary, 2);
        let h = st.header_rects();
        assert_eq!(st.header_words(), "Start over");
        assert!(h.n_boxes >= 1 && h.boxes[0].w > 0.0 && h.boxes[0].x + h.boxes[0].w <= st.width + st.side_frame() + 1.0, "{desktop}: {:?} of {}", h.boxes[0], st.width);
    }
}

#[test]
fn link_library_lists_no_self_hosted_site() {
    use holo_track::trackers::KOMGA;
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    // Only a Komga switch is on: there is no site to link to, so the page does not open.
    st.tracking.accounts.push(TrackerAccount { tracker: KOMGA, name: String::new(), expired: false });
    st.open_tracking_link_library(&db);
    assert_ne!(st.screen, Screen::TrackingLinkLibrary);
    // With a site signed in too, the page checks that site, never the server.
    st.tracking.accounts.push(TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
    st.open_tracking_link_library(&db);
    assert_eq!(st.screen, Screen::TrackingLinkLibrary);
    assert_eq!(st.tracking.library.as_ref().unwrap().tracker, 2);
    // And the Tracking page offers the row only when there is a site to check.
    let mut only = AppState::new(3.0);
    only.tracking.accounts.push(TrackerAccount { tracker: KOMGA, name: String::new(), expired: false });
    let names: Vec<String> = only.tracking_rows().into_iter().map(|r| r.0).collect();
    assert!(!names.contains(&"Link library".to_string()), "{names:?}");
}
