//! On a phone every question that wants typed text (the private library's password, a
//! category's name, an address, a service key) is the app's own box, typed into with the
//! phone's keyboard, not a system dialog. These tests pin what the box asks, where it sits,
//! how it answers and that a password is gone once it has been answered.

use super::*;
use crate::ui::glass_parts as gp;

const W: f32 = 1080.0;
const H: f32 = 2400.0;

fn phone(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.width = W;
    st.height = H;
    st.bot_ins = 48.0;
    st.top_ins = 72.0;
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

fn with_password(look: Look) -> (MangaDb, AppState) {
    let (db, mut st) = phone(look);
    st.on_private_password_submit(1, "pass1234".into(), String::new(), &db);
    assert!(st.private_unlocked);
    st.lock_private_library(&db);
    st.cmds.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 0, db);
    st.on_touch(2, x, y, 30, db);
}

fn tap_rect(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A system dialog was asked for (the old way).
fn system_dialog_asked(st: &AppState) -> bool {
    st.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { .. } | AppCmd::PromptPrivateSetup { .. } | AppCmd::PromptPrivateUnlock { .. } | AppCmd::PromptPrivateChangePwd { .. }))
}

fn input_cmds(st: &AppState) -> Vec<&AppCmd> {
    st.cmds.iter().filter(|c| matches!(c, AppCmd::ShowPromptInput { .. })).collect()
}

fn last_input(st: &AppState) -> AppCmd {
    (*input_cmds(st).last().expect("a ShowPromptInput")).clone()
}

#[test]
fn every_question_the_phone_asks_opens_the_apps_box() {
    let questions: Vec<(&str, AppCmd)> = vec![
        ("repo", AppCmd::ShowTextPrompt { kind: PROMPT_ADD_REPO, title: "Add Extension Repo".into(), hint: "https://x".into(), initial: String::new() }),
        ("category", AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() }),
        ("address", AppCmd::ShowTextPrompt { kind: PROMPT_TRANSLATE_ADDRESS, title: "Service address".into(), hint: "https://x".into(), initial: String::new() }),
        ("key", AppCmd::ShowTextPrompt { kind: PROMPT_TRANSLATE_KEY, title: "Service key".into(), hint: "Paste".into(), initial: String::new() }),
        ("model", AppCmd::ShowTextPrompt { kind: PROMPT_TRANSLATE_MODEL, title: "Model".into(), hint: "name".into(), initial: "m".into() }),
        ("filter", AppCmd::ShowTextPrompt { kind: PROMPT_FILTER_TEXT, title: "Author".into(), hint: String::new(), initial: String::new() }),
        ("manga list", AppCmd::ShowTextPrompt { kind: PROMPT_SETUP_MANGA_LIST, title: "Manga list".into(), hint: "a".into(), initial: String::new() }),
        ("anime list", AppCmd::ShowTextPrompt { kind: PROMPT_SETUP_ANIME_LIST, title: "Anime list".into(), hint: "a".into(), initial: String::new() }),
        ("language", AppCmd::ShowTextPrompt { kind: PROMPT_SETUP_LANG_SEARCH, title: "Find a language".into(), hint: "a".into(), initial: String::new() }),
        ("setup", AppCmd::PromptPrivateSetup { error: String::new() }),
        ("unlock", AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() }),
        ("change", AppCmd::PromptPrivateChangePwd { error: String::new() }),
    ];
    for (name, q) in questions {
        let (_db, mut st) = phone(Look::Modern);
        st.cmds.push(q);
        st.sync_prompt();
        assert!(!system_dialog_asked(&st), "{name}: no system dialog is asked for");
        assert!(st.phone_prompt.is_some(), "{name}: the app's own box is open");
        let AppCmd::ShowPromptInput { show, focus, .. } = last_input(&st) else { unreachable!() };
        assert!(show && focus, "{name}: the keyboard is raised into the box");
    }
}

#[test]
fn the_real_taps_that_ask_open_the_box_too() {
    // The Private chip while locked.
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(st.chip_count() - 1);
    st.sync_prompt();
    assert!(!system_dialog_asked(&st));
    assert_eq!(st.phone_prompt.as_ref().map(|p| p.title().to_string()), Some("Private library".to_string()));
    // Adding a category from its page.
    let (db2, mut st2) = phone(Look::Modern);
    st2.push_screen(Screen::Categories);
    let b = st2.header_rects().boxes[0];
    tap_rect(&mut st2, &db2, b);
    st2.sync_prompt();
    assert!(!system_dialog_asked(&st2));
    assert_eq!(st2.phone_prompt.as_ref().map(|p| p.title().to_string()), Some("Add category".to_string()));
    let _ = db;
}

fn class_of(kind: i32) -> i32 {
    let (_db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind, title: "t".into(), hint: "h".into(), initial: String::new() });
    st.sync_prompt();
    let AppCmd::ShowPromptInput { class, .. } = last_input(&st) else { unreachable!() };
    class
}

#[test]
fn each_question_gets_its_own_keyboard() {
    // 0 plain text, 1 address, 2 text without suggestions, 3 hidden (no learning, no suggestions)
    assert_eq!(class_of(PROMPT_ADD_CATEGORY), 0);
    assert_eq!(class_of(PROMPT_FILTER_TEXT), 0);
    assert_eq!(class_of(PROMPT_SETUP_LANG_SEARCH), 0);
    assert_eq!(class_of(PROMPT_ADD_REPO), 1);
    assert_eq!(class_of(PROMPT_TRANSLATE_ADDRESS), 1);
    assert_eq!(class_of(PROMPT_SETUP_MANGA_LIST), 1);
    assert_eq!(class_of(PROMPT_SETUP_ANIME_LIST), 1);
    assert_eq!(class_of(PROMPT_TRANSLATE_MODEL), 2);
    assert_eq!(class_of(PROMPT_TRANSLATE_KEY), 3, "a service key is hidden like a password");
    for cmd in [AppCmd::PromptPrivateSetup { error: String::new() }, AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() }, AppCmd::PromptPrivateChangePwd { error: String::new() }] {
        let (_db, mut st) = phone(Look::Modern);
        st.cmds.push(cmd);
        st.sync_prompt();
        let AppCmd::ShowPromptInput { class, initial, .. } = last_input(&st) else { unreachable!() };
        assert_eq!(class, 3);
        assert!(initial.is_empty(), "a password is never sent to the keyboard side");
    }
}

#[test]
fn typing_then_done_answers_the_question() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() });
    st.sync_prompt();
    st.on_prompt_text("Rea".into());
    st.on_prompt_text("Reading".into());
    st.prompt_confirm(&db);
    assert!(st.phone_prompt.is_none(), "the box closes");
    assert!(db.list_categories().unwrap().iter().any(|c| c.name == "Reading"), "the category was made");
    st.sync_prompt();
    assert!(matches!(last_input(&st), AppCmd::ShowPromptInput { show: false, .. }), "the keyboard side is told to go");
}

#[test]
fn back_cancels_and_changes_nothing() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() });
    st.sync_prompt();
    st.on_prompt_text("Reading".into());
    st.handle_back(&db);
    assert!(st.phone_prompt.is_none());
    assert!(db.list_categories().unwrap().iter().all(|c| c.name != "Reading"));
    assert_eq!(st.screen, Screen::Main(MainTab::Library), "Back closed the box, it did not also leave the page");
}

#[test]
fn the_boxs_buttons_answer_and_a_tap_outside_does_nothing() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() });
    st.sync_prompt();
    st.on_prompt_text("Later".into());
    // Outside the box (as on a computer): nothing happens.
    tap(&mut st, &db, 5.0, 5.0);
    tap(&mut st, &db, W - 5.0, H - 5.0);
    assert!(st.phone_prompt.is_some(), "a tap outside leaves the box open");
    assert_eq!(st.screen, Screen::Main(MainTab::Library));
    // Cancel.
    let t = st.phone_prompt_rects().unwrap();
    tap_rect(&mut st, &db, t.cancel);
    assert!(st.phone_prompt.is_none());
    assert!(db.list_categories().unwrap().iter().all(|c| c.name != "Later"));
    // OK.
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "Add category".into(), hint: "Name".into(), initial: String::new() });
    st.sync_prompt();
    st.on_prompt_text("Later".into());
    let t = st.phone_prompt_rects().unwrap();
    tap_rect(&mut st, &db, t.ok);
    assert!(st.phone_prompt.is_none());
    assert!(db.list_categories().unwrap().iter().any(|c| c.name == "Later"));
}

#[test]
fn a_new_password_is_asked_twice_and_a_mismatch_shows_in_the_box() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::PromptPrivateSetup { error: String::new() });
    st.sync_prompt();
    let first = st.phone_prompt.as_ref().unwrap().title().to_string();
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    let p = st.phone_prompt.as_ref().expect("the second question");
    assert_ne!(p.title(), first, "the title says to type it again");
    assert_eq!(p.text_len(), 0, "the field starts empty");
    st.sync_prompt();
    let AppCmd::ShowPromptInput { reset, focus, .. } = last_input(&st) else { unreachable!() };
    assert!(reset && focus, "the keyboard side empties its field for the second question");
    st.on_prompt_text("different".into());
    st.prompt_confirm(&db);
    let p = st.phone_prompt.as_ref().expect("back to the first question");
    assert_eq!(p.title(), first);
    assert!(!p.error().is_empty(), "the mismatch is said in the box");
    assert!(st.private_submit.is_none(), "nothing was sent");
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    assert!(st.phone_prompt.is_none());
    assert_eq!(st.private_submit.take(), Some((1, "pass1234".to_string(), "pass1234".to_string())));
}

#[test]
fn a_wrong_password_shows_its_error_in_the_same_box_and_the_right_one_unlocks() {
    let (db, mut st) = with_password(Look::Modern);
    st.cmds.push(AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() });
    st.sync_prompt();
    st.on_prompt_text("nope".into());
    st.prompt_confirm(&db);
    let (k, a, b) = st.private_submit.take().expect("the answer goes to the library");
    st.on_private_password_submit(k, a, b, &db);
    assert!(!st.private_unlocked);
    st.sync_prompt();
    let p = st.phone_prompt.as_ref().expect("asked again");
    assert_eq!(p.error(), "Wrong password");
    assert_eq!(p.text_len(), 0);
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    let (k, a, b) = st.private_submit.take().unwrap();
    st.on_private_password_submit(k, a, b, &db);
    assert!(st.private_unlocked);
    st.sync_prompt();
    assert!(st.phone_prompt.is_none());
}

#[test]
fn cancelling_a_private_question_forgets_what_it_was_for() {
    let (db, mut st) = with_password(Look::Modern);
    st.choose_chip(st.chip_count() - 1);
    assert!(st.pending_private_action.is_some());
    st.sync_prompt();
    st.handle_back(&db);
    assert!(st.phone_prompt.is_none());
    assert!(st.pending_private_action.is_none(), "it does not happen later by surprise");
    assert!(!st.private_chip);
}

#[test]
fn the_box_stays_clear_of_the_keyboard_whatever_the_window() {
    // (width, height, density, keyboard height in px)
    let cases = [
        (1080.0, 2400.0, 3.0, 0.0),
        (1080.0, 2400.0, 3.0, 900.0),
        (1080.0, 2400.0, 3.0, 1100.0),
        (1080.0, 1296.0, 1.5625, 520.0), // folded out
        (2400.0, 1080.0, 3.0, 360.0),    // on its side
        (720.0, 1560.0, 2.0, 700.0),
    ];
    for (w, h, d, kb) in cases {
        for msg in [false, true] {
            let (_db, mut st) = phone(Look::Modern);
            st.width = w;
            st.height = h;
            st.density = d;
            st.keyboard_h = kb;
            st.cmds.push(AppCmd::PromptPrivateUnlock { has_bio: false, error: if msg { "Wrong password".into() } else { String::new() } });
            st.sync_prompt();
            let t = st.phone_prompt_rects().unwrap();
            assert!(t.panel.y + t.panel.h <= h - kb + 0.5, "{w}x{h} kb {kb}: the box ends above the keyboard ({} > {})", t.panel.y + t.panel.h, h - kb);
            assert!(t.panel.y >= 0.0 && t.panel.x >= 0.0 && t.panel.x + t.panel.w <= w + 0.5);
            // The typing line is inside the box, and what the keyboard side is told matches it.
            let AppCmd::ShowPromptInput { x, y, w: fw, h: fh, .. } = last_input(&st) else { unreachable!() };
            assert_eq!((x, y, fw, fh), (t.field.x.round() as i32, t.field.y.round() as i32, t.field.w.round() as i32, t.field.h.round() as i32));
        }
    }
}

#[test]
fn the_box_moves_when_the_keyboard_comes_and_goes() {
    let (_db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "t".into(), hint: "h".into(), initial: String::new() });
    st.sync_prompt();
    st.cmds.clear();
    let before = st.phone_prompt_rects().unwrap();
    st.sync_prompt();
    assert!(st.cmds.is_empty(), "nothing is said when nothing moved");
    st.set_keyboard_height(1000.0);
    st.sync_prompt();
    let up = st.phone_prompt_rects().unwrap();
    assert!(up.panel.y < before.panel.y, "the box rises above the keyboard");
    let AppCmd::ShowPromptInput { focus, reset, y, .. } = last_input(&st) else { unreachable!() };
    assert!(!focus && !reset, "the keyboard side only moves its line");
    assert_eq!(y, up.field.y.round() as i32);
    st.set_keyboard_height(0.0);
    st.sync_prompt();
    assert_eq!(st.phone_prompt_rects().unwrap(), before);
}

#[test]
fn nothing_typed_is_kept_logged_or_left_behind() {
    let (db, mut st) = with_password(Look::Modern);
    st.cmds.push(AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() });
    st.sync_prompt();
    st.on_prompt_text("hunter22".into());
    let shown = format!("{:?}", st.phone_prompt);
    assert!(!shown.contains("hunter22"), "a debug print never shows the password: {shown}");
    st.handle_back(&db);
    assert!(st.phone_prompt.is_none() && st.private_submit.is_none());
    st.sync_prompt();
    assert!(st.cmds.iter().all(|c| !format!("{c:?}").contains("hunter22")));
    // Two steps: the first answer is gone too when the box is cancelled half way.
    st.cmds.push(AppCmd::PromptPrivateChangePwd { error: String::new() });
    st.sync_prompt();
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    st.on_prompt_text("newpass99".into());
    st.prompt_confirm(&db);
    assert!(format!("{:?}", st.phone_prompt).contains("answers: 2"), "two answers are held while the box is open");
    st.handle_back(&db);
    assert!(st.phone_prompt.is_none());
    // After a full answer only the library's copy is left, until it takes it.
    st.cmds.push(AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() });
    st.sync_prompt();
    st.on_prompt_text("pass1234".into());
    st.prompt_confirm(&db);
    assert!(st.phone_prompt.is_none());
    assert!(st.private_submit.take().is_some());
    assert!(st.private_submit.is_none());
}

#[test]
fn the_screen_stays_blocked_from_screenshots_while_a_password_is_asked() {
    let (_db, mut st) = with_password(Look::Modern);
    assert!(!st.should_secure_screen());
    st.cmds.push(AppCmd::PromptPrivateUnlock { has_bio: false, error: String::new() });
    st.sync_prompt();
    assert!(st.should_secure_screen(), "the password box is not for screenshots");
    st.refresh_secure_screen();
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SetSecureScreen(true))));
    st.cmds.clear();
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "t".into(), hint: "h".into(), initial: String::new() });
    st.sync_prompt();
    assert!(!st.should_secure_screen(), "an ordinary question does not block them");
}

#[test]
fn a_computers_window_still_gets_the_prompts_as_commands() {
    let (_db, mut st) = phone(Look::Modern);
    st.desktop = true;
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "t".into(), hint: "h".into(), initial: String::new() });
    st.sync_prompt();
    assert!(st.phone_prompt.is_none());
    assert!(system_dialog_asked(&st), "the window draws it itself, as before");
}

#[test]
fn the_phone_layout_is_the_alerts_own_width_and_centres_without_a_keyboard() {
    let (_db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_ADD_CATEGORY, title: "t".into(), hint: "h".into(), initial: String::new() });
    st.sync_prompt();
    let t = st.phone_prompt_rects().unwrap();
    // (Centred in the free area between the safe areas, as the alert is.)
    let (top, free) = st.question_area();
    let alert = gp::text_dialog(W, free, false, 3.0).moved(top);
    assert_eq!(t, alert, "no keyboard: exactly the desktop's box");
    assert!((t.panel.w - (W - 2.0 * gp::DIALOG_SIDE_DP * 3.0)).abs() < 0.5);
}

#[test]
fn the_phone_box_uses_the_email_keyboard_then_hides_the_password() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::PromptTrackerSignIn { tracker: 3, name: "Kitsu".into(), user_hint: "Email".into(), error: String::new() });
    st.sync_prompt();
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::PromptTrackerSignIn { .. })), "the box took the command");
    let p = st.phone_prompt.as_ref().expect("the box opens");
    assert_eq!((p.title(), p.hint.as_str(), p.class(), p.secret()), ("Kitsu", "Email", InputClass::Email, false));
    assert_eq!(p.message(), "", "no explanatory line");
    let AppCmd::ShowPromptInput { class, hint, .. } = last_input(&st) else { unreachable!() };
    assert_eq!((class, hint.as_str()), (5, "Email"));
    st.on_prompt_text("holo@kitsu.test".into());
    st.prompt_confirm(&db);
    let p = st.phone_prompt.as_ref().expect("the password question");
    assert_eq!((p.title(), p.hint.as_str(), p.class(), p.secret(), p.text_len()), ("Kitsu", "Password", InputClass::Password, true, 0));
    assert!(!format!("{p:?}").contains("holo"), "{p:?}");
    st.sync_prompt();
    let AppCmd::ShowPromptInput { class, reset, initial, hint, .. } = last_input(&st) else { unreachable!() };
    assert_eq!((class, reset, initial.as_str(), hint.as_str()), (3, true, "", "Password"));
    st.on_prompt_text("pw-secret-1".into());
    st.take_cmds();
    st.prompt_confirm(&db);
    assert!(st.phone_prompt.is_none());
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Tracking(holo_track::Job::SignInPassword { tracker: 3, .. }))), "{cmds:?}");
    assert!(!format!("{cmds:?}").contains("pw-secret"));
    assert_eq!(st.tracking.signing_in, Some(3));
}

#[test]
fn the_phone_box_shows_the_wrong_password_line_and_an_empty_field_stays() {
    let (db, mut st) = phone(Look::Modern);
    st.cmds.push(AppCmd::PromptTrackerSignIn { tracker: 7, name: "MangaUpdates".into(), user_hint: "Username".into(), error: "Wrong username or password".into() });
    st.sync_prompt();
    let p = st.phone_prompt.as_ref().unwrap();
    assert!(p.is_error() && p.message() == "Wrong username or password");
    assert_eq!(p.class(), InputClass::Plain);
    st.prompt_confirm(&db);
    assert_eq!(st.phone_prompt.as_ref().unwrap().hint, "Username", "an empty name asks again");
    st.on_prompt_text("holo".into());
    st.prompt_confirm(&db);
    assert!(!st.phone_prompt.as_ref().unwrap().is_error(), "the red line goes once the next question shows");
    st.prompt_confirm(&db);
    assert_eq!(st.phone_prompt.as_ref().unwrap().hint, "Password", "an empty password asks again");
    st.prompt_cancel();
    assert!(st.phone_prompt.is_none());
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Tracking(_))));
}
