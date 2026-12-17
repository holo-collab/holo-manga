//! A library update keeps the reason each title failed, and Updates links to them.

use super::*;

fn library_with(db: &MangaDb, n: usize) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    for i in 0..n {
        db.upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Manga {i}"), in_library: true, ..Default::default() })
            .unwrap();
    }
    st.load_from_db(db);
    st.sources = vec![SourceInfo { id: 5, name: "Five".into(), lang: "en".into(), ..Default::default() }];
    st
}

fn run_update(st: &mut AppState, db: &MangaDb, fails: &[(usize, &str)], n: usize) {
    st.queue_library_sync();
    for i in 0..n {
        let err = fails.iter().find(|f| f.0 == i).map(|f| f.1.to_string());
        let chapters = if err.is_some() { vec![] } else { vec![ChapterItem { url: format!("/m/{i}/1"), name: "1".into(), ..Default::default() }] };
        st.on_chapters_loaded(5, &format!("/m/{i}"), chapters, err, 1, db);
    }
}

#[test]
fn failures_keep_their_reason() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 3);
    run_update(&mut st, &db, &[(0, "HTTP error 403"), (2, "HTTP error 403")], 3);
    assert!(st.lib_sync.is_none());
    let groups = st.update_error_groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].raw, "HTTP error 403");
    assert_eq!(groups[0].cause, ErrorCause::Refused);
    let mut titles: Vec<String> = groups[0].items.iter().map(|e| e.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, vec!["Manga 0", "Manga 2"]);
    assert_eq!(groups[0].items[0].source, "Five (EN)");
}

#[test]
fn updates_screen_links_to_the_errors() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    st.switch_main_tab(MainTab::Updates, &db);
    let d = st.density;
    let cell = st.updates_cells(0.0).into_iter().find(|c| c.row == UpdatesRow::Errors).expect("a line says some failed");
    st.handle_tap(st.width * 0.5, st.page_top() + cell.y + cell.h * 0.5 - st.scroll_y, 0, &db);
    assert_eq!(st.screen, Screen::UpdateErrors);
    // A title in the list opens its page.
    // The card opens first, then its title row opens the page.
    let card = st.update_error_cards()[0].clone();
    st.handle_tap(st.width * 0.5, st.header_bottom() + card.y + 10.0 * d, 0, &db);
    let card = st.update_error_cards()[0].clone();
    let part = card.parts.iter().find(|p| matches!(p.kind, UeKind::Title(_))).unwrap();
    st.handle_tap(st.width * 0.5, st.header_bottom() + part.y + part.h * 0.5, 0, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
    assert_eq!(st.detail_manga.as_ref().map(|m| m.title.as_str()), Some("Manga 1"));
}

#[test]
fn a_new_update_starts_with_no_errors() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    assert_eq!(st.update_errors.len(), 1);
    run_update(&mut st, &db, &[], 2);
    assert!(st.update_errors.is_empty());
    st.switch_main_tab(MainTab::Updates, &db);
    assert_eq!(st.updates_banner_h(), 0.0);
}

#[test]
fn the_summary_says_where_to_look() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[(1, "timeout")], 2);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LibraryUpdateDone { failed: 1, .. })));
}

const SCREENSHOT_MSG: &str = "Unable to resolve host \"weebcentral.com\": No address associated with hostname";

#[test]
fn real_messages_are_sorted_into_plain_causes() {
    use ErrorCause::*;
    let cases = [
        (SCREENSHOT_MSG, Lookup),
        ("java.net.UnknownHostException: weebcentral.com", Lookup),
        ("No connection to the internet", NoConnection),
        ("HTTP error 403 — tap WebView to solve Cloudflare", Refused),
        ("HTTP error 429", Refused),
        ("The site answered HTTP 503", Refused),
        ("timeout", TimedOut),
        ("SocketTimeoutException: timeout", TimedOut),
        ("Failed to connect to /10.0.0.1:443", Connect),
        ("Expected a string but was BEGIN_ARRAY at path $.data", PageChanged),
        ("Element not found", PageChanged),
        ("HTTP error 1403 odd", Other),
        ("Something nobody planned for", Other),
    ];
    for (msg, want) in cases {
        assert_eq!(ErrorCause::classify(msg), want, "{msg}");
    }
}

/// One site with 167 failed titles plus several small causes, as on the user's phone.
fn users_shape(db: &MangaDb) -> AppState {
    let mut st = AppState::new(3.0);
    st.width = 1080.0;
    st.height = 2400.0;
    st.sources = vec![
        SourceInfo { id: 5, name: "Weeb Central".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 6, name: "Other Site".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 7, name: "Third Site".into(), lang: "en".into(), ..Default::default() },
    ];
    let plan: [(i64, usize, &str); 5] = [
        (5, 167, SCREENSHOT_MSG),
        (6, 9, "HTTP error 403"),
        (6, 6, "timeout"),
        (7, 4, "Expected a string but was BEGIN_ARRAY"),
        (7, 3, "Something nobody planned for"),
    ];
    let mut n = 0;
    for (src, count, msg) in plan {
        for _ in 0..count {
            let id = db
                .upsert_manga(&MangaItem { source_id: src, url: format!("/m/{n}"), title: format!("Title {n:03}"), in_library: true, ..Default::default() })
                .unwrap();
            let label = st.source_label(src);
            st.update_errors.push(UpdateError { manga_id: id.id, source_id: src, title: format!("Title {n:03}"), source: label, reason: msg.into(), anime: false });
            n += 1;
        }
    }
    st
}

#[test]
fn the_first_screen_shows_every_cause_without_scrolling_through_titles() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = users_shape(&db);
    st.screen = Screen::UpdateErrors;
    let cards = st.update_error_cards();
    assert_eq!(cards.len(), 5);
    assert!(cards.iter().all(|c| !c.open && c.parts.is_empty()), "all collapsed");
    let groups = st.update_error_groups();
    assert_eq!(groups[0].cause, ErrorCause::Lookup);
    assert_eq!(groups[0].site_line(), "Weeb Central (EN) · 167 titles");
    let first_screen = st.height - st.bot_ins - st.header_bottom();
    for c in &cards {
        assert!(c.y + c.head_h <= first_screen, "card {} header must fit: {} > {first_screen}", c.gi, c.y + c.head_h);
    }
    // Most titles first.
    let counts: Vec<usize> = groups.iter().map(|g| g.items.len()).collect();
    assert_eq!(counts, vec![167, 9, 6, 4, 3]);
}

#[test]
fn opening_a_cause_shows_three_titles_then_all_and_closes_the_other() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = users_shape(&db);
    st.screen = Screen::UpdateErrors;
    let d = st.density;
    let key0 = st.update_error_groups()[0].key.clone();
    let tap_card = |st: &mut AppState, i: usize| {
        let c = st.update_error_cards()[i].clone();
        st.handle_tap(st.width * 0.5, st.header_bottom() + c.y + c.head_h * 0.5 - st.scroll_y, 0, &db);
    };
    tap_card(&mut st, 0);
    assert_eq!(st.ue_open.as_deref(), Some(key0.as_str()));
    let titles = |st: &AppState| st.update_error_cards()[0].parts.iter().filter(|p| matches!(p.kind, UeKind::Title(_))).count();
    assert_eq!(titles(&st), 3);
    // Show all 167.
    let show = st.update_error_cards()[0].parts.iter().find(|p| p.kind == UeKind::ShowAll).copied().unwrap();
    st.handle_tap(st.width * 0.5, st.header_bottom() + show.y + show.h * 0.5, 0, &db);
    assert_eq!(titles(&st), 167);
    // Another cause closes the first; the page then lists all headers near the top again.
    let second_y = st.update_error_cards()[1].y;
    st.scroll_y = 0.0;
    st.handle_tap(st.width * 0.5, st.header_bottom() + second_y + 10.0 * d + 0.0, 0, &db);
    assert_ne!(st.ue_open.as_deref(), Some(key0.as_str()), "the first closed or the tap landed inside its card");
}

#[test]
fn collapsed_and_expanded_tap_boxes_hit_the_rows_that_are_drawn() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = users_shape(&db);
    st.screen = Screen::UpdateErrors;
    let key = st.update_error_groups()[1].key.clone();
    st.ue_toggle(&key);
    st.ue_details = true;
    let cards = st.update_error_cards();
    let card = &cards[1];
    assert!(card.open);
    // Parts are contiguous below the header and inside the card.
    let mut y = card.y + card.head_h;
    for p in &card.parts {
        assert!((p.y - y).abs() < 0.01, "{:?} starts where the last ended", p.kind);
        y += p.h;
    }
    assert!(y <= card.y + card.h);
    // The next card starts below this one.
    assert!(cards[2].y >= card.y + card.h);
    // A tap in the middle of the first title row opens that title's page.
    let part = card.parts.iter().find(|p| p.kind == UeKind::Title(0)).unwrap();
    st.handle_tap(st.width * 0.5, st.header_bottom() + part.y + part.h * 0.5, 0, &db);
    assert_eq!(st.screen, Screen::MangaDetail);
}

#[test]
fn details_open_in_full_and_copy_puts_the_message_on_the_clipboard() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = users_shape(&db);
    st.screen = Screen::UpdateErrors;
    let key = st.update_error_groups()[0].key.clone();
    st.ue_toggle(&key);
    let details = st.update_error_cards()[0].parts.iter().find(|p| p.kind == UeKind::Details).copied().unwrap();
    st.handle_tap(st.width * 0.5, st.header_bottom() + details.y + details.h * 0.5, 0, &db);
    assert!(st.ue_details);
    let part = st.update_error_cards()[0].parts.iter().find(|p| p.kind == UeKind::Actions).copied().unwrap();
    let (_, copy) = st.ue_buttons(&part);
    let c = copy.expect("Copy shows once the details are open");
    st.handle_tap(c.x + c.w * 0.5, st.header_bottom() + c.y + c.h * 0.5, 0, &db);
    let copied = st.cmds.iter().find_map(|c| match c {
        AppCmd::CopyToClipboard { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert!(copied.unwrap().contains(SCREENSHOT_MSG), "the whole message, not a cut one");
}

#[test]
fn try_again_checks_only_that_cause() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = users_shape(&db);
    st.screen = Screen::UpdateErrors;
    let key = st.update_error_groups()[1].key.clone(); // the 9 refused titles
    st.cmds.clear();
    let n = st.retry_update_error_group(&key, &db);
    assert_eq!(n, 9);
    let fetches: Vec<(i64, String)> = st
        .cmds
        .iter()
        .filter_map(|c| match c {
            AppCmd::FetchChapters { source_id, manga_url, .. } => Some((*source_id, manga_url.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(fetches.len(), 9, "nothing else is queued");
    assert!(fetches.iter().all(|f| f.0 == 6));
    // The other causes keep their errors while the retry runs and after it ends well.
    assert_eq!(st.update_errors.len(), 167 + 6 + 4 + 3);
    for (src, url) in fetches {
        st.on_chapters_loaded(src, &url, vec![], None, 1, &db);
    }
    assert!(st.lib_sync.is_none());
    assert_eq!(st.update_errors.len(), 167 + 6 + 4 + 3);
    assert_eq!(st.update_error_groups().len(), 4);
}

#[test]
fn no_connection_is_said_once_not_per_title() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 4);
    st.auto_update = Some(false);
    run_update(&mut st, &db, &[(0, "No connection to the internet"), (1, "No connection to the internet"), (2, "No connection to the internet"), (3, "No connection to the internet")], 4);
    assert!(st.update_errors.is_empty(), "no title is shown as failed");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::LibraryUpdateDone { failed: 0, no_connection: true, .. })));
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::AutoUpdateFinished { retry: true })), "the system is asked to try again later");
    assert_eq!(st.settings.last_checked_manga, 0, "a run that checked nothing is not 'checked'");
}

#[test]
fn the_summary_lists_each_title_with_its_count() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    for m in &st.library {
        db.sync_chapters(m.id, &[], 1).unwrap();
    }
    st.queue_library_sync();
    let two = vec![
        ChapterItem { url: "/m/0/1".into(), name: "1".into(), ..Default::default() },
        ChapterItem { url: "/m/0/2".into(), name: "2".into(), ..Default::default() },
    ];
    st.on_chapters_loaded(5, "/m/0", two, None, 1, &db);
    st.on_chapters_loaded(5, "/m/1", vec![ChapterItem { url: "/m/1/1".into(), name: "1".into(), ..Default::default() }], None, 1, &db);
    let t = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { titles, .. } => Some(titles.clone()),
        _ => None,
    });
    let mut t = t.unwrap();
    t.sort();
    assert_eq!(t, vec![("Manga 0".to_string(), 2), ("Manga 1".to_string(), 1)]);
}

#[test]
fn stopping_a_check_tells_the_host_to_drop_the_queue() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 3);
    st.queue_library_sync();
    st.stop_library_check(&db);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::StopLibraryFetch)));
}

fn lost(n: usize) -> Vec<(usize, &'static str)> {
    (0..n).map(|i| (i, "No connection to the internet")).collect()
}

#[test]
fn losing_the_connection_part_way_is_not_a_finished_check() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 4);
    let fails: Vec<(usize, &str)> = lost(4).into_iter().filter(|f| f.0 >= 2).collect();
    run_update(&mut st, &db, &fails, 4);
    assert_eq!(st.settings.last_checked_manga, 0, "not stamped as checked");
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { unreached, total, no_connection, .. } => Some((*unreached, *total, *no_connection)),
        _ => None,
    });
    assert_eq!(done, Some((2, 4, false)), "the summary knows 2 of 4 were not reached");
    assert_eq!(st.unreached_count(), 2);
    assert_eq!(st.update_errors_line(), "Checked 2 of 4 · connection lost");
    let groups = st.update_error_groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].cause, ErrorCause::NoConnection);
}

#[test]
fn continuing_fetches_only_the_titles_that_were_skipped() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 4);
    let fails: Vec<(usize, &str)> = lost(4).into_iter().filter(|f| f.0 >= 2).collect();
    run_update(&mut st, &db, &fails, 4);
    st.cmds.clear();
    let key = st.update_error_groups()[0].key.clone();
    assert_eq!(st.retry_update_error_group(&key, &db), 2);
    let mut asked: Vec<String> = st.cmds.iter().filter_map(|c| match c {
        AppCmd::FetchChapters { manga_url, .. } => Some(manga_url.clone()),
        _ => None,
    }).collect();
    asked.sort();
    assert_eq!(asked, vec!["/m/2", "/m/3"], "only the two that were not reached");
    for u in ["/m/2", "/m/3"] {
        st.on_chapters_loaded(5, u, vec![], None, 1, &db);
    }
    assert!(st.update_errors.is_empty());
    assert!(st.settings.last_checked_manga > 0, "now the whole library has been checked");
    assert_eq!(st.update_errors_line(), "0 failed to update");
}

#[test]
fn a_continue_that_loses_the_connection_again_stays_unchecked() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 4);
    let fails: Vec<(usize, &str)> = lost(4).into_iter().filter(|f| f.0 >= 2).collect();
    run_update(&mut st, &db, &fails, 4);
    let key = st.update_error_groups()[0].key.clone();
    st.retry_update_error_group(&key, &db);
    st.on_chapters_loaded(5, "/m/2", vec![], None, 1, &db);
    st.on_chapters_loaded(5, "/m/3", vec![], Some("No connection to the internet".into()), 1, &db);
    assert_eq!(st.settings.last_checked_manga, 0, "one title is still not reached");
    assert_eq!(st.unreached_count(), 1);
    assert_eq!(st.update_errors_line(), "Checked 3 of 4 · connection lost");
}

/// A check of 4 titles of which 2 answered, then the person pressed Stop.
fn stopped_after_two(db: &MangaDb) -> AppState {
    let mut st = library_with(db, 4);
    st.queue_library_sync();
    for i in 0..2 {
        st.on_chapters_loaded(5, &format!("/m/{i}"), vec![ChapterItem { url: format!("/m/{i}/1"), name: "1".into(), ..Default::default() }], None, 1, db);
    }
    st.cmds.clear();
    st.stop_library_check(db);
    st
}

#[test]
fn a_stopped_check_says_so_on_the_updates_page_even_with_nothing_failed() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = stopped_after_two(&db);
    assert!(st.update_errors.is_empty());
    assert!(st.shows_update_errors_strip(), "a line says the check was stopped");
    assert_eq!(st.update_errors_line(), "Stopped · checked 2 of 4");
    st.switch_main_tab(MainTab::Updates, &db);
    assert!(st.updates_cells(0.0).iter().any(|c| c.row == UpdatesRow::Errors), "the line is on the page");
    assert!(!st.update_errors_has_reasons(), "there is nothing to see why for");
}

#[test]
fn the_stopped_line_goes_when_the_next_check_starts_and_a_finished_check_does_not_have_it() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = stopped_after_two(&db);
    st.queue_library_sync();
    assert!(!st.shows_update_errors_strip(), "while it runs the pill speaks");
    for i in 0..4 {
        st.on_chapters_loaded(5, &format!("/m/{i}"), vec![], None, 1, &db);
    }
    assert!(st.lib_sync.is_none());
    assert!(!st.shows_update_errors_strip(), "a check that finished says nothing about stopping");
}

#[test]
fn the_notification_for_a_stopped_check_knows_it_was_stopped() {
    let db = MangaDb::open_in_memory().unwrap();
    let st = stopped_after_two(&db);
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { stopped, checked, total, .. } => Some((*stopped, *checked, *total)),
        _ => None,
    });
    assert_eq!(done, Some((true, 2, 4)));
    // A finished check is not marked.
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 2);
    run_update(&mut st, &db, &[], 2);
    let done = st.cmds.iter().find_map(|c| match c {
        AppCmd::LibraryUpdateDone { stopped, .. } => Some(*stopped),
        _ => None,
    });
    assert_eq!(done, Some(false));
}

#[test]
fn switching_after_a_failed_update_only_selects_the_failed_group() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = library_with(&db, 4);
    run_update(&mut st, &db, &[(0, "HTTP 403"), (1, "HTTP 403"), (2, "timeout")], 4);
    st.screen = Screen::UpdateErrors;
    let group = st.update_error_groups().remove(0);
    assert_eq!(group.items.len(), 2);
    st.ue_toggle(&group.key);
    let part = st.update_error_cards()[0].parts.iter().find(|p| p.kind == UeKind::SwitchSource).copied().unwrap();
    st.cmds.clear();
    st.handle_tap(st.width * 0.5, st.header_bottom() + part.y + part.h * 0.5, 0, &db);
    assert_eq!(st.screen, Screen::MigrateSource);
    assert_eq!(st.migrate_selected, group.items.iter().map(|e| e.manga_id).collect());
    assert_eq!(st.migrate_source_mangas().len(), 4);
    assert!(st.cmds.is_empty());
}
