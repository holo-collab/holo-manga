//! The Add-ons page and the rule for features that need one: which rows a device has, what
//! each state offers, how far a download is, cancel and delete, greyed features, a click on
//! a greyed choice, and what finishing a download changes.

use super::*;
use crate::addons::*;
use holo_translate::lines::Script;

fn device(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.desktop = desktop;
    st.width = if desktop { 1280.0 } else { 780.0 };
    st.height = if desktop { 820.0 } else { 1688.0 };
    st.settings.look = Look::Modern;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    if desktop {
        st.set_window_width(st.width);
    }
    st.cmds.clear();
    (db, st)
}

/// A computer with an NVIDIA card that plays video through the app's own player.
fn nvidia(files_here: bool) -> (MangaDb, AppState) {
    let (db, mut st) = device(true);
    (st.rtx_video, st.rtx_frames, st.rtx_pages, st.rtx_hdr) = (true, true, true, true);
    st.rtx_files_needed = !files_here;
    (db, st)
}

fn qualcomm_phone() -> (MangaDb, AppState) {
    let (db, mut st) = device(false);
    st.settings.npu_upscale = true;
    st.addons.qualcomm_chip = true;
    (db, st)
}

fn cmds(st: &AppState, f: impl Fn(&AppCmd) -> bool) -> usize {
    st.cmds.iter().filter(|c| f(c)).count()
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn button(st: &AppState, a: Addon, b: AddonButton) -> Rect {
    let row = st.addon_rows().into_iter().find(|r| r.addon == a).expect("the row is listed");
    row.buttons.iter().find(|(_, x)| *x == b).map(|(r, _)| *r).unwrap_or_else(|| panic!("{a:?} has no {b:?} button: {:?}", row.buttons))
}

// ---- which rows a device has ----

#[test]
fn a_device_lists_only_the_add_ons_it_can_use() {
    let (_, phone) = device(false);
    assert_eq!(phone.addons_listed(), [Addon::TranslationPack, Addon::Torrentio], "no Snapdragon, no NVIDIA");
    let (_, snap) = qualcomm_phone();
    assert_eq!(snap.addons_listed(), [Addon::QualcommAi, Addon::TranslationPack, Addon::Torrentio]);
    let (_, mac) = device(true);
    assert_eq!(mac.addons_listed(), [Addon::TranslationPack, Addon::Torrentio], "a computer without an NVIDIA card (a Mac)");
    let (_, rtx) = nvidia(false);
    assert_eq!(rtx.addons_listed(), [Addon::NvidiaRtx, Addon::TranslationPack, Addon::Torrentio]);
    let (_, mut phone_rtx) = device(false);
    (phone_rtx.rtx_pages, phone_rtx.rtx_frames) = (true, true);
    assert_eq!(phone_rtx.addons_listed(), [Addon::TranslationPack, Addon::Torrentio], "NVIDIA is never on a phone");
    let (_, mut computer_qc) = device(true);
    computer_qc.addons.qualcomm_chip = true;
    assert_eq!(computer_qc.addons_listed(), [Addon::TranslationPack, Addon::Torrentio], "Qualcomm is never on a computer");
}

#[test]
fn more_has_an_add_ons_row_next_to_downloads_that_opens_the_page() {
    let (db, mut st) = device(false);
    st.screen = Screen::Main(MainTab::More);
    let rows: Vec<MoreRow> = st.more_infos().iter().map(|i| i.row).collect();
    let at = |r| rows.iter().position(|x| *x == r).unwrap();
    assert_eq!(at(MoreRow::Addons), at(MoreRow::Downloads) + 1);
    let (y, h) = st.more_row_y(MoreRow::Addons);
    st.on_touch(0, 300.0, y + h * 0.5, 1_000, &db);
    st.on_touch(2, 300.0, y + h * 0.5, 1_030, &db);
    assert_eq!(st.screen, Screen::Addons);
    let info = st.more_infos().iter().find(|i| i.row == MoreRow::Addons).cloned().unwrap();
    assert_eq!((info.title, info.desc.as_str()), ("Add-ons", "0 of 2 downloaded"));
}

// ---- each state and its buttons ----

#[test]
fn each_state_has_its_own_buttons() {
    assert_eq!(AddonState::Missing.buttons(), [AddonButton::Download]);
    assert_eq!(AddonState::Downloading { done: 1, total: 2 }.buttons(), [AddonButton::Cancel]);
    assert_eq!(AddonState::Failed("no network".into()).buttons(), [AddonButton::TryAgain]);
    assert_eq!(AddonState::Ready { bytes: 5 }.buttons(), [AddonButton::Delete]);
    assert_eq!(AddonButton::TryAgain.label(), "Try again");
}

#[test]
fn a_row_goes_from_missing_to_downloading_to_ready() {
    let (_, mut st) = nvidia(false);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Missing);
    st.addon_get(Addon::NvidiaRtx);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Downloading { done: 0, total: nvidia_mb() as u64 * 1_000_000 });
    st.on_addon_progress(Addon::NvidiaRtx, 123_000_000, 436_000_000);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Downloading { done: 123_000_000, total: 436_000_000 });
    st.on_addon_done(Addon::NvidiaRtx);
    st.on_addon_disk(Addon::NvidiaRtx, 440_000_000);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Ready { bytes: 440_000_000 });
    let (line, bad) = st.addon_state_line(Addon::NvidiaRtx);
    assert_eq!((line.as_str(), bad), ("Ready · takes 440 MB", false));
}

#[test]
fn the_state_line_says_size_progress_reason_or_space() {
    let (_, mut st) = nvidia(false);
    let want = format!("Not downloaded · {} MB", nvidia_mb());
    assert_eq!(st.addon_state_line(Addon::NvidiaRtx).0, want);
    st.on_addon_progress(Addon::NvidiaRtx, 123_000_000, 436_000_000);
    assert_eq!(st.addon_state_line(Addon::NvidiaRtx).0, "123 of 436 MB");
    st.on_addon_failed(Addon::NvidiaRtx, "the network dropped".into());
    assert_eq!(st.addon_state_line(Addon::NvidiaRtx), ("the network dropped".to_string(), true));
}

// ---- progress maths ----

#[test]
fn progress_is_worked_out_from_real_byte_counts() {
    assert_eq!(share(0, 0), 0.0, "no total yet: nothing is drawn");
    assert_eq!(share(109_000_000, 436_000_000), 0.25);
    assert_eq!(share(900, 436), 1.0, "never past the end");
    assert_eq!(progress_words(123_400_000, 436_000_000), "123 of 436 MB");
    assert_eq!(progress_words(0, 436_000_000), "0 of 436 MB");
    assert_eq!(progress_words(1_240_000_000, 2_000_000_000), "1.2 of 2.0 GB");
    assert_eq!(progress_words(2_000, 0), "2 KB so far");
    assert_eq!(size_words(436_000_000), "436 MB");
    assert_eq!(size_words(820_000), "820 KB");
    assert_eq!(size_words(1_500_000_000), "1.5 GB");
}

#[test]
fn the_bar_follows_each_report_and_a_report_that_changes_nothing_draws_nothing() {
    let (_, mut st) = nvidia(false);
    st.screen = Screen::Addons;
    st.addon_get(Addon::NvidiaRtx);
    assert!(st.on_addon_progress(Addon::NvidiaRtx, 10_000_000, 436_000_000), "the page on screen changed");
    assert!(!st.on_addon_progress(Addon::NvidiaRtx, 10_000_000, 436_000_000), "the same count again: nothing to draw");
    let before = st.addon_share(Addon::NvidiaRtx).unwrap();
    st.on_addon_progress(Addon::NvidiaRtx, 200_000_000, 436_000_000);
    assert!(st.addon_share(Addon::NvidiaRtx).unwrap() > before);
    st.screen = Screen::Main(MainTab::Library);
    assert!(!st.on_addon_progress(Addon::NvidiaRtx, 300_000_000, 436_000_000), "off the page nothing needs drawing");
    st.screen = Screen::Addons;
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Downloading { done: 300_000_000, total: 436_000_000 }, "a download goes on while the page is away");
}

#[test]
fn the_translation_pack_costs_each_file_once() {
    let part = |n: &str, b: u64, l: &[&str]| PackPart { name: n.into(), bytes: b, langs: l.iter().map(|x| x.to_string()).collect() };
    let parts = vec![part("sorter", 40, &[]), part("tracer", 50, &[]), part("ja", 20, &["ja"]), part("ko", 10, &["ko"]), part("zh", 7, &["zh", "latin"])];
    assert_eq!(pack_bytes(&parts, "ja"), 110);
    assert_eq!(pack_bytes(&parts, "ja,ko"), 120);
    assert_eq!(pack_bytes(&parts, "zh,latin"), 97, "Chinese and Latin share one reader");
    assert_eq!(pack_bytes(&parts, ""), 90, "only what every language needs");
}

#[test]
fn the_phone_lists_its_pack_files_in_one_line() {
    let parts = pack_parts_from_spec("sorter.tflite,43242136,;reader-ja.tflite,21151728,ja;zh.tflite,100,zh|latin;broken;x,notanumber,");
    assert_eq!(parts.len(), 3, "a part that can't be read is skipped");
    assert_eq!(parts[0], PackPart { name: "sorter.tflite".into(), bytes: 43_242_136, langs: vec![] });
    assert_eq!(parts[2].langs, ["zh", "latin"]);
    assert_eq!(pack_bytes(&parts, "ja"), 43_242_136 + 21_151_728);
}

// ---- download, cancel, try again, delete ----

#[test]
fn download_asks_the_host_once_and_shows_the_bar_at_once() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::Addons;
    let r = button(&st, Addon::NvidiaRtx, AddonButton::Download);
    tap(&mut st, &db, r, 1_000);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 1);
    assert!(matches!(st.addon_state(Addon::NvidiaRtx), AddonState::Downloading { .. }));
    assert!(st.addon_rows()[0].buttons.iter().any(|(_, b)| *b == AddonButton::Cancel), "the button became Cancel");
    st.addon_get(Addon::NvidiaRtx);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 1, "a second press does not start a second download");
}

#[test]
fn each_add_on_asks_its_own_host_command() {
    let (_, mut st) = qualcomm_phone();
    st.addon_get(Addon::QualcommAi);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::InstallNpuRuntime)), 1);
    st.settings.translate_sources = "ja,ko".into();
    st.addon_get(Addon::TranslationPack);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DownloadTranslatePack { langs } if langs == "ja,ko")), 1);
    assert_eq!(st.addon_download_bytes(Addon::QualcommAi), QUALCOMM_DOWNLOAD_BYTES);
}

#[test]
fn cancel_asks_the_host_to_stop_and_the_row_goes_back_when_it_has() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::Addons;
    st.addon_get(Addon::NvidiaRtx);
    st.on_addon_progress(Addon::NvidiaRtx, 50_000_000, 436_000_000);
    st.cmds.clear();
    let r = button(&st, Addon::NvidiaRtx, AddonButton::Cancel);
    tap(&mut st, &db, r, 2_000);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::CancelAddon(Addon::NvidiaRtx))), 1);
    st.on_addon_cancelled(Addon::NvidiaRtx);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Missing);
    assert!(st.rtx_files_needed, "nothing was kept");
    assert!(st.active_toast().unwrap().starts_with("Stopped."), "{:?}", st.active_toast());
}

#[test]
fn a_download_that_stopped_says_why_and_try_again_starts_it_over() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::Addons;
    st.addon_get(Addon::NvidiaRtx);
    st.on_addon_failed(Addon::NvidiaRtx, "the connection dropped".into());
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Failed("the connection dropped".into()));
    st.cmds.clear();
    let r = button(&st, Addon::NvidiaRtx, AddonButton::TryAgain);
    tap(&mut st, &db, r, 3_000);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 1);
    assert!(matches!(st.addon_state(Addon::NvidiaRtx), AddonState::Downloading { done: 0, .. }));
}

#[test]
fn delete_asks_first_in_the_words_it_was_given_then_removes_the_files() {
    let (db, mut st) = nvidia(true);
    st.screen = Screen::Addons;
    let r = button(&st, Addon::NvidiaRtx, AddonButton::Delete);
    tap(&mut st, &db, r, 1_000);
    assert_eq!(st.addons.asking_delete, Some(Addon::NvidiaRtx));
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DeleteAddon(_))), 0, "pressing Delete deletes nothing");
    let (title, text) = Addon::NvidiaRtx.delete_question();
    assert_eq!(title, "Delete NVIDIA's RTX video files?");
    assert_eq!(text, "RTX upscaling, RTX HDR and RTX frame generation will stop working until you download them again.");
    let (_, [_, del]) = st.addon_dialog_rects().unwrap();
    tap(&mut st, &db, del, 2_000);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DeleteAddon(Addon::NvidiaRtx))), 1);
    assert!(st.addons.asking_delete.is_none());
    st.on_addon_deleted(Addon::NvidiaRtx);
    assert_eq!(st.addon_state(Addon::NvidiaRtx), AddonState::Missing);
    assert!(st.rtx_files_needed, "the features that need them are greyed again");
}

#[test]
fn the_delete_question_can_be_turned_down_and_back_closes_it_first() {
    let (db, mut st) = nvidia(true);
    st.screen = Screen::Addons;
    st.addon_ask_delete(Addon::NvidiaRtx);
    let (_, [cancel, _]) = st.addon_dialog_rects().unwrap();
    tap(&mut st, &db, cancel, 1_000);
    assert!(st.addons.asking_delete.is_none());
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DeleteAddon(_))), 0);
    st.addon_ask_delete(Addon::NvidiaRtx);
    st.handle_back(&db);
    assert!(st.addons.asking_delete.is_none());
    assert_eq!(st.screen, Screen::Addons, "Back closed the question, not the page");
    st.addon_ask_delete(Addon::QualcommAi);
    assert!(st.addons.asking_delete.is_none(), "only a ready add-on asks");
}

#[test]
fn the_translation_pack_deletes_through_its_own_command() {
    let (_, mut st) = device(false);
    st.settings.translate_sources = "ja,ko".into();
    st.on_translate_pack(vec![Script::Japanese, Script::Korean], false);
    st.addon_ask_delete(Addon::TranslationPack);
    assert_eq!(st.addons.asking_delete, Some(Addon::TranslationPack));
    st.addon_delete(Addon::TranslationPack);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DeleteTranslatePack)), 1);
}

#[test]
fn the_translation_row_follows_the_languages_ticked() {
    let (_, mut st) = device(false);
    st.settings.translate_sources = "ja".into();
    assert_eq!(st.addon_state(Addon::TranslationPack), AddonState::Missing);
    st.on_translate_pack(vec![Script::Japanese], false);
    assert!(matches!(st.addon_state(Addon::TranslationPack), AddonState::Ready { .. }));
    assert_eq!(st.addon_state_line(Addon::TranslationPack).0, "Ready · reads Japanese");
    st.settings.translate_sources = "ja,ko".into();
    assert_eq!(st.addon_state(Addon::TranslationPack), AddonState::Missing, "Korean is ticked and not here");
    assert!(st.addon_state_line(Addon::TranslationPack).0.starts_with("Reads Japanese"));
    assert!(st.addon_here(Addon::TranslationPack), "translating Japanese still works");
}

// ---- features that need an add-on ----

fn notes() -> (String, String) {
    (Addon::NvidiaRtx.needs_line(), Addon::TranslationPack.needs_line())
}

#[test]
fn the_line_under_a_greyed_feature_names_what_it_needs() {
    let (rtx, tr) = notes();
    assert_eq!(rtx, "Needs NVIDIA's RTX video files. Get them in Add-ons.");
    assert_eq!(tr, "Needs the translation pack. Get it in Add-ons.");
    assert_eq!(Addon::QualcommAi.needs_line(), "Needs Qualcomm's AI chip files. Get them in Add-ons.");
}

#[test]
fn every_rtx_feature_is_greyed_without_the_files_and_free_with_them() {
    let (_, mut st) = nvidia(false);
    for f in [Feature::RtxUpscaler, Feature::RtxFrames, Feature::RtxHdr, Feature::RtxPages] {
        assert_eq!(st.feature_blocked(f), Some(Addon::NvidiaRtx), "{f:?}");
        assert_eq!(st.feature_note(f).as_deref(), Some("Needs NVIDIA's RTX video files. Get them in Add-ons."));
    }
    st.on_addon_done(Addon::NvidiaRtx);
    for f in [Feature::RtxUpscaler, Feature::RtxFrames, Feature::RtxHdr, Feature::RtxPages] {
        assert_eq!(st.feature_blocked(f), None, "{f:?} can be chosen once the files are here");
    }
    // A computer with no card has no such feature to grey at all.
    let (_, mac) = device(true);
    assert_eq!(mac.feature_blocked(Feature::RtxUpscaler), None);
    assert_eq!(mac.feature_blocked(Feature::RtxPages), None);
}

#[test]
fn the_translate_feature_is_greyed_until_the_pack_is_here() {
    let (_, mut st) = device(false);
    assert_eq!(st.feature_blocked(Feature::Translate), Some(Addon::TranslationPack));
    st.on_translate_pack(vec![Script::Japanese], false);
    assert_eq!(st.feature_blocked(Feature::Translate), None);
}

/// The choices of a list, as (label, blocked).
fn list(st: &AppState, c: Choice) -> Vec<(String, bool)> {
    let (labels, _) = st.choice_options(c);
    labels.into_iter().enumerate().map(|(i, l)| (l, st.choice_blocked(c, i).is_some())).collect()
}

#[test]
fn the_rtx_lines_in_the_settings_lists_are_greyed_and_a_click_opens_add_ons() {
    let (db, mut st) = nvidia(false);
    st.settings.player_smooth = 2;
    st.settings.player_upscaler = "off".into();
    assert!(list(&st, Choice::PlayerUpscaler).contains(&("NVIDIA RTX".to_string(), true)));
    assert!(list(&st, Choice::PlayerSmoothMethod).contains(&("NVIDIA RTX frames".to_string(), true)));
    assert!(list(&st, Choice::PageUpscaler).contains(&("NVIDIA RTX".to_string(), true)));
    assert!(list(&st, Choice::PlayerUpscaler).iter().filter(|(_, b)| *b).count() == 1, "only the RTX line is greyed");
    // Click each greyed line: Add-ons opens, nothing is set, nothing is downloaded.
    for (c, name) in [(Choice::PlayerUpscaler, "NVIDIA RTX"), (Choice::PlayerSmoothMethod, "NVIDIA RTX frames"), (Choice::PageUpscaler, "NVIDIA RTX")] {
        st.screen = Screen::SettingsSub(SettingsSection::Player);
        let before = format!("{:?}", st.settings);
        let i = st.choice_options(c).0.iter().position(|n| n == name).unwrap();
        st.apply_choice(c, i, &db);
        assert_eq!(st.screen, Screen::Addons, "{c:?}");
        assert_eq!(format!("{:?}", st.settings), before, "{c:?} was not switched on");
        assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 0, "no silent download");
        assert_eq!(st.active_toast().unwrap(), "Needs NVIDIA's RTX video files. Get them in Add-ons.");
    }
}

#[test]
fn a_real_click_on_a_greyed_line_of_the_open_list_opens_add_ons() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    let idx = 4;
    assert_eq!(st.setting_choice_at(SettingsSection::Player, idx), Some(Choice::PlayerUpscaler));
    assert!(st.settings_row_choice(SettingsSection::Player, idx));
    let rows = st.choice_rows();
    let names = st.choice_options(Choice::PlayerUpscaler).0;
    let i = names.iter().position(|n| n == "NVIDIA RTX").unwrap();
    let plain = rows[0].0.h;
    assert!(rows[i].0.h > plain, "a greyed line is taller: its note sits under it");
    tap(&mut st, &db, rows[i].0, 5_000);
    assert_eq!(st.screen, Screen::Addons);
    assert_ne!(st.settings.player_upscaler, "rtx");
}

#[test]
fn with_the_files_the_same_lines_are_choosable() {
    let (db, mut st) = nvidia(true);
    st.settings.player_smooth = 2;
    for c in [Choice::PlayerUpscaler, Choice::PlayerSmoothMethod, Choice::PageUpscaler] {
        assert!(list(&st, c).iter().all(|(_, b)| !*b), "{c:?}");
    }
    let i = st.choice_options(Choice::PlayerUpscaler).0.iter().position(|n| n == "NVIDIA RTX").unwrap();
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    st.apply_choice(Choice::PlayerUpscaler, i, &db);
    assert_eq!(st.settings.player_upscaler, "rtx");
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player), "it just worked");
    st.apply_choice(Choice::PlayerSmoothMethod, 1, &db);
    assert_eq!(st.settings.player_smooth_method, crate::model::SmoothMethod::Rtx);
}

#[test]
fn rtx_hdr_stays_off_and_opens_add_ons_without_the_files() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    assert_eq!(st.rtx_hdr_note(), "Needs NVIDIA's RTX video files. Get them in Add-ons.");
    st.toggle_rtx_hdr(&db);
    assert!(!st.settings.player_rtx_hdr);
    assert_eq!(st.screen, Screen::Addons);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 0);
    // Turning it off is never held back.
    st.settings.player_rtx_hdr = true;
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    st.toggle_rtx_hdr(&db);
    assert!(!st.settings.player_rtx_hdr);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Player));
}

/// The page upscalers' names on this device, and the position of one.
fn page_pick(st: &AppState, name: &str) -> usize {
    st.page_upscalers().iter().position(|n| *n == name).unwrap()
}

#[test]
fn without_nvidias_files_a_pick_of_xlsr_or_real_esrgan_just_sets_it() {
    // The default is Real-ESRGAN, NVIDIA RTX sits after it in the list.
    let (db, mut st) = nvidia(false);
    st.settings.npu_model_realesrgan = true;
    st.settings.sharpen_rtx = false;
    st.screen = Screen::SettingsSub(SettingsSection::Reader);
    let xlsr = page_pick(&st, "XLSR");
    st.apply_choice(Choice::PageUpscaler, xlsr, &db);
    assert_eq!(st.page_upscaler_name(), "XLSR");
    assert_ne!(st.screen, Screen::Addons, "a pick of XLSR never opens Add-ons");
    let re = page_pick(&st, "Real-ESRGAN");
    st.apply_choice(Choice::PageUpscaler, re, &db);
    assert_eq!(st.page_upscaler_name(), "Real-ESRGAN");
    // Only an explicit pick of the greyed entry opens Add-ons, and changes nothing.
    let rtx = page_pick(&st, "NVIDIA RTX");
    st.apply_choice(Choice::PageUpscaler, rtx, &db);
    assert_eq!(st.screen, Screen::Addons);
    assert_eq!(st.page_upscaler_name(), "Real-ESRGAN");
}

#[test]
fn the_page_upscaler_cycle_steps_over_a_greyed_rtx_without_opening_add_ons() {
    let (db, mut st) = nvidia(false);
    st.settings.npu_model_realesrgan = true;
    st.settings.sharpen_rtx = false;
    st.screen = Screen::SettingsSub(SettingsSection::Reader);
    st.cycle_page_upscaler(&db);
    assert_ne!(st.screen, Screen::Addons, "stepping never opens Add-ons");
    assert!(!st.settings.sharpen_rtx);
    assert_eq!(st.page_upscaler_name(), "XLSR", "from Real-ESRGAN the next free one is XLSR");
    st.cycle_page_upscaler(&db);
    assert_eq!(st.page_upscaler_name(), "Real-ESRGAN");
    // With the files, RTX is part of the cycle again.
    let (db, mut st) = nvidia(true);
    st.settings.npu_model_realesrgan = true;
    st.settings.sharpen_rtx = false;
    st.cycle_page_upscaler(&db);
    assert_eq!(st.page_upscaler_name(), "NVIDIA RTX");
}

#[test]
fn without_nvidias_files_any_other_video_upscaler_can_be_picked_from_settings_and_the_picture_list() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    let keys: Vec<&str> = st.player_upscalers().into_iter().map(|(k, _)| k).collect();
    for from in keys.iter().copied().filter(|k| *k != "rtx") {
        for to in keys.iter().copied().filter(|k| *k != "rtx") {
            st.settings.player_upscaler = from.to_string();
            let i = keys.iter().position(|k| *k == to).unwrap();
            st.apply_choice(Choice::PlayerUpscaler, i, &db);
            assert_eq!(st.settings.player_upscaler, to, "picking {to} from {from}");
            assert_ne!(st.screen, Screen::Addons);
        }
    }
    // The player's own Picture list uses the same pick.
    let (db, mut st) = super::player_tests::playing_state();
    st.desktop = true;
    (st.rtx_video, st.rtx_frames, st.rtx_hdr) = (true, true, true);
    st.rtx_files_needed = true;
    st.settings.player_upscaler = "nis".into();
    let off = st.player_upscalers().iter().position(|(k, _)| *k == "off").unwrap();
    st.player_look_pick(Choice::PlayerUpscaler, off, &db);
    assert_eq!(st.settings.player_upscaler, "off");
    assert!(st.player.is_some() && st.screen == Screen::Player, "the video goes on");
    // An explicit pick of the greyed entry opens Add-ons and leaves the upscaler.
    let rtx = st.player_upscalers().iter().position(|(k, _)| *k == "rtx").unwrap();
    st.player_look_pick(Choice::PlayerUpscaler, rtx, &db);
    assert_eq!(st.screen, Screen::Addons);
    assert_eq!(st.settings.player_upscaler, "off");
}

#[test]
fn the_video_upscaler_cycle_steps_over_a_greyed_rtx() {
    let (db, mut st) = nvidia(false);
    st.screen = Screen::SettingsSub(SettingsSection::Player);
    let mut seen = std::collections::HashSet::new();
    for _ in 0..10 {
        st.cycle_player_upscaler(&db);
        assert_ne!(st.settings.player_upscaler, "rtx");
        assert_ne!(st.screen, Screen::Addons, "stepping never opens Add-ons");
        seen.insert(st.settings.player_upscaler.clone());
    }
    assert!(seen.len() >= 3, "it keeps going round the free ones: {seen:?}");
    // With the files, the cycle reaches RTX.
    let (db, mut st) = nvidia(true);
    let mut reached = false;
    for _ in 0..10 {
        st.cycle_player_upscaler(&db);
        reached |= st.settings.player_upscaler == "rtx";
    }
    assert!(reached);
}

#[test]
fn the_u_and_i_keys_do_their_job_without_nvidias_files() {
    let (db, mut st) = super::player_tests::playing_state();
    st.desktop = true;
    (st.rtx_video, st.rtx_frames, st.rtx_hdr) = (true, true, true);
    st.rtx_files_needed = true;
    st.settings.player_upscaler = "nis".into();
    assert!(st.player_toggle_upscaler(1000, &db));
    assert_eq!(st.settings.player_upscaler, "off");
    assert_eq!(st.screen, Screen::Player, "U does not close the video or open Add-ons");
    assert!(st.player_toggle_upscaler(2000, &db));
    assert_eq!(st.settings.player_upscaler, "nis", "U again brings it back");
    // I with the RTX method chosen and no files: it only turns smoothing off and on.
    st.settings.player_smooth_method = crate::model::SmoothMethod::Rtx;
    st.settings.player_smooth = 3;
    assert!(st.player_toggle_smooth(3000, &db));
    assert_eq!(st.settings.player_smooth, 0);
    assert!(st.player_toggle_smooth(4000, &db));
    assert_eq!(st.settings.player_smooth, 3);
    assert_eq!(st.screen, Screen::Player);
}

#[test]
fn the_phones_upscaler_lists_are_picked_and_stepped_freely() {
    // The phone has no greyed entry in these lists; a pick is a pick and the cycle visits all.
    let (db, mut st) = qualcomm_phone();
    st.settings.npu_model_realesrgan = true;
    let xlsr = page_pick(&st, "XLSR");
    st.apply_choice(Choice::PageUpscaler, xlsr, &db);
    assert_eq!(st.page_upscaler_name(), "XLSR");
    st.cycle_page_upscaler(&db);
    assert_eq!(st.page_upscaler_name(), "Real-ESRGAN");
    let keys: Vec<&str> = st.player_upscalers().into_iter().map(|(k, _)| k).collect();
    let last = keys.len() - 1;
    st.apply_choice(Choice::PlayerUpscaler, last, &db);
    assert_eq!(st.settings.player_upscaler, keys[last]);
    assert_ne!(st.screen, Screen::Addons);
}

#[test]
fn the_players_picture_list_greys_rtx_with_its_note_and_a_click_opens_add_ons() {
    use crate::player::PlayerPanel::*;
    let (db, mut st) = super::player_tests::playing_state();
    st.desktop = true;
    (st.rtx_video, st.rtx_frames, st.rtx_hdr) = (true, true, true);
    st.rtx_files_needed = true;
    st.settings.player_smooth = 2;
    let panel = |st: &mut AppState, p| {
        let pl = st.player.as_mut().unwrap();
        (pl.drawer_open, pl.panel, pl.drawer_scroll) = (true, p, 0.0);
    };
    let labels = |st: &AppState| st.player_panel_items().into_iter().map(|(l, _, _)| l).collect::<Vec<_>>();
    panel(&mut st, Upscaler);
    let l = labels(&st);
    let at = l.iter().position(|n| n == "NVIDIA RTX").unwrap();
    assert_eq!(l[at + 1], "Needs NVIDIA's RTX video files. Get them in Add-ons.", "the note is right under the line");
    panel(&mut st, SmoothMethod);
    assert!(labels(&st).contains(&"Needs NVIDIA's RTX video files. Get them in Add-ons.".to_string()));
    panel(&mut st, Look);
    let l = labels(&st);
    let at = l.iter().position(|n| n == "NVIDIA RTX HDR").unwrap();
    assert!(l[at + 1].starts_with("Needs NVIDIA's RTX video files"));
    // A click on the greyed HDR row: no HDR, the video stops, Add-ons opens.
    let r = st.player_drawer_row_rect(at);
    tap(&mut st, &db, r, 10_000);
    assert!(!st.settings.player_rtx_hdr);
    assert_eq!(st.screen, Screen::Addons);
    assert!(st.player.is_none(), "the video stopped so it does not play behind another page");
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::GetRtxFiles)), 0);
}

#[test]
fn finishing_a_download_unlocks_what_waited_without_switching_anything_on() {
    let (db, mut st) = nvidia(false);
    st.settings.player_smooth = 2;
    st.addon_get(Addon::NvidiaRtx);
    let before = format!("{:?}", st.settings);
    st.on_addon_done(Addon::NvidiaRtx);
    assert_eq!(format!("{:?}", st.settings), before, "nothing was switched on");
    assert_eq!(st.feature_blocked(Feature::RtxUpscaler), None);
    assert!(list(&st, Choice::PlayerUpscaler).iter().all(|(_, b)| !*b), "no restart: the line is choosable at once");
    assert!(st.active_toast().unwrap().starts_with("NVIDIA's RTX video files ready"), "{:?}", st.active_toast());
    let i = st.choice_options(Choice::PlayerUpscaler).0.iter().position(|n| n == "NVIDIA RTX").unwrap();
    st.apply_choice(Choice::PlayerUpscaler, i, &db);
    assert_eq!(st.settings.player_upscaler, "rtx");
}

#[test]
fn qualcomm_and_the_pack_report_through_the_same_calls() {
    let (_, mut st) = qualcomm_phone();
    st.addon_get(Addon::QualcommAi);
    assert!(st.npu_installing);
    st.on_addon_done(Addon::QualcommAi);
    assert!(st.npu_ready && !st.npu_installing);
    assert!(matches!(st.addon_state(Addon::QualcommAi), AddonState::Ready { .. }));
    st.on_addon_deleted(Addon::QualcommAi);
    assert!(!st.npu_ready);
    st.addon_get(Addon::TranslationPack);
    assert!(st.translate_pack_busy);
    st.on_addon_failed(Addon::TranslationPack, "no network".into());
    assert!(!st.translate_pack_busy, "the Translation page's Download works again");
}

#[test]
fn a_missing_translation_pack_sends_a_translate_press_to_add_ons() {
    let (db, mut st) = device(false);
    let ch = ChapterItem { id: 7, name: "Ch 1".into(), ..Default::default() };
    let m = MangaItem { id: 3, ..Default::default() };
    st.press_translate(&ch, &m, &db, 1_000, false);
    assert_eq!(st.active_toast().unwrap(), "Needs the translation pack. Get it in Add-ons.");
    assert_eq!(st.toast_action(), Some(ToastAction::Addons));
    assert_eq!(ToastAction::Addons.label(), "Add-ons");
}

// ---- Reader > Qualcomm AI chip row agrees with the Add-ons page ----

fn qualcomm_row_of(st: &AppState) -> (String, String) {
    let rows = st.settings_rows(SettingsSection::Reader);
    let (_, note, kind) = rows.iter().find(|(t, _, _)| t == "Qualcomm AI chip (optional)").cloned().expect("the row");
    match kind {
        SetRowKind::Action(button) => (note, button.to_string()),
        // Words only: no button and nothing to tap.
        SetRowKind::Info => (note, String::new()),
        other => panic!("not an action row: {other:?}"),
    }
}

#[test]
fn the_qualcomm_row_has_an_add_ons_button_only_when_the_add_ons_page_lists_it() {
    // A phone whose chip can run the files: listed, so the button is there.
    let (_db, st) = qualcomm_phone();
    assert!(st.addons_listed().contains(&Addon::QualcommAi));
    assert_eq!(qualcomm_row_of(&st).1, "Add-ons");
    // A phone whose chip only runs in CPU mode (the Xperia): not listed, no button, plain words.
    let (_db, mut st) = device(false);
    st.settings.npu_upscale = true;
    assert!(!st.addons_listed().contains(&Addon::QualcommAi));
    assert_eq!(qualcomm_row_of(&st), ("Not available on this phone's chip".to_string(), String::new()));
    // Downloading and ready still show their state.
    let (_db, mut st) = qualcomm_phone();
    st.npu_installing = true;
    assert_eq!(qualcomm_row_of(&st).1, "Downloading");
    st.npu_installing = false;
    st.npu_ready = true;
    assert_eq!(qualcomm_row_of(&st).1, "Ready");
}

#[test]
fn a_tap_on_the_qualcomm_row_opens_add_ons_only_where_it_is_listed() {
    let (db, mut st) = qualcomm_phone();
    st.settings_row_tap(SettingsSection::Reader, 5, &db);
    assert_eq!(st.screen, Screen::Addons);
    let (db, mut st) = device(false);
    st.settings.npu_upscale = true;
    st.settings_row_tap(SettingsSection::Reader, 5, &db);
    assert_ne!(st.screen, Screen::Addons);
}

#[test]
fn the_stopped_message_agrees_with_what_was_stopped() {
    let (_db, mut st) = nvidia(false);
    st.on_addon_cancelled(Addon::NvidiaRtx);
    assert_eq!(st.active_toast().as_deref(), Some("Stopped. NVIDIA's RTX video files weren't kept"));
    st.on_addon_cancelled(Addon::QualcommAi);
    assert_eq!(st.active_toast().as_deref(), Some("Stopped. Qualcomm's AI chip files weren't kept"));
    st.on_addon_cancelled(Addon::TranslationPack);
    assert_eq!(st.active_toast().as_deref(), Some("Stopped. The translation pack wasn't kept"));
}

#[test]
fn the_phones_first_ai_chip_status_uses_plain_words() {
    let st = AppState::new(1.0);
    assert!(!st.npu_status_text.contains("LiteRT") && !st.npu_status_text.contains("CPU"), "{:?}", st.npu_status_text);
}

/// Before the download the Torrentio row says its size like the other rows do, once the host
/// has told the app the size of the file it would fetch; until then it says only the state.
#[test]
fn the_torrentio_row_says_its_size_before_the_download() {
    let (_db, mut st) = device(false);
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Not downloaded", "unknown size: no size words");
    st.on_addon_size(Addon::Torrentio, 11_590_280);
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Not downloaded · 12 MB");
    assert_eq!(st.addon_download_bytes(Addon::Torrentio), 11_590_280);
    // Ready still says the size on disk.
    st.on_torrentio_present(true);
    st.on_addon_disk(Addon::Torrentio, 11_590_280);
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready · 12 MB");
}

// ---- an update for the Torrentio add-on ----

fn tio_phone() -> (MangaDb, AppState) {
    let (db, mut st) = device(false);
    st.on_torrentio_present(true);
    st.on_addon_disk(Addon::Torrentio, 11_698_568);
    st.cmds.clear();
    (db, st)
}

fn checks(st: &AppState) -> usize {
    cmds(st, |c| matches!(c, AppCmd::CheckTorrentioUpdate { .. }))
}

#[test]
fn opening_the_page_with_the_add_on_here_asks_the_host_once_per_run() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    assert_eq!(checks(&st), 1);
    st.handle_back(&db);
    st.open_addons();
    assert_eq!(checks(&st), 1, "the second visit does not ask again");
}

#[test]
fn nothing_is_asked_when_the_add_on_is_not_here() {
    let (_, mut st) = device(false);
    st.open_addons();
    assert_eq!(checks(&st), 0);
    // Not on other screens either, with the add-on here.
    let (_, mut st) = tio_phone();
    st.on_torrentio_present(true);
    assert_eq!(checks(&st), 0, "only the page asks");
}

#[test]
fn the_question_carries_the_source_the_keys_and_the_mobile_data_rule() {
    let (_, mut st) = tio_phone();
    st.settings.torrentio_mobile_data = true;
    st.settings.addon_keys = "a/b|KEY".into();
    st.open_addons();
    let Some(AppCmd::CheckTorrentioUpdate { source, keys, mobile_data }) = st.cmds.iter().find(|c| matches!(c, AppCmd::CheckTorrentioUpdate { .. })) else { panic!("no check") };
    assert_eq!((source.as_str(), keys.as_str(), *mobile_data), (crate::addon_source::ADDON_SOURCE, "a/b|KEY", true));
    let (_, mut st) = tio_phone();
    st.open_addons();
    let Some(AppCmd::CheckTorrentioUpdate { mobile_data, .. }) = st.cmds.iter().find(|c| matches!(c, AppCmd::CheckTorrentioUpdate { .. })) else { panic!("no check") };
    assert!(!*mobile_data, "mobile data is off by default");
}

#[test]
fn a_check_the_host_did_not_make_is_asked_again_on_the_next_visit() {
    // On mobile data with the rule off the host stays out of it; the next visit may be on Wi-Fi.
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_skipped();
    st.handle_back(&db);
    st.cmds.clear();
    st.open_addons();
    assert_eq!(checks(&st), 1);
}

#[test]
fn a_newer_version_makes_the_row_say_so_and_offer_update() {
    let (_, mut st) = tio_phone();
    st.open_addons();
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready · 12 MB");
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    assert_eq!(st.addon_state_line(Addon::Torrentio), ("Update available · 0.2.0 · 12 MB".to_string(), false));
    let row = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap();
    assert_eq!(row.buttons.iter().map(|(_, b)| *b).collect::<Vec<_>>(), [AddonButton::Update], "one text button");
    assert!(row.more.is_some(), "the rest is behind the three dots");
    assert_eq!(st.addon_menu_items(AddonMenuOwner::Row(Addon::Torrentio)).iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Settings", "Delete"]);
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Ready { .. }), "it is still downloaded and counted so");
}

#[test]
fn nothing_changes_when_there_is_no_update_or_the_list_could_not_be_read() {
    for answer in ["{}", r#"{"error":"Couldn't reach the page"}"#, "not json", ""] {
        let (_, mut st) = tio_phone();
        st.open_addons();
        st.on_torrentio_update_checked(answer);
        assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready · 12 MB", "{answer}");
        assert!(st.active_toast().is_none(), "{answer}: silent");
        let row = st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap();
        assert_eq!(row.buttons.iter().map(|(_, b)| *b).collect::<Vec<_>>(), [AddonButton::Settings], "{answer}: one text button");
        assert_eq!(st.addon_menu_items(AddonMenuOwner::Row(Addon::Torrentio)).iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Delete"], "{answer}");
    }
}

#[test]
fn an_answer_that_comes_after_the_add_on_was_deleted_is_ignored() {
    let (_, mut st) = tio_phone();
    st.open_addons();
    st.on_addon_deleted(Addon::Torrentio);
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    assert_eq!(st.addon_state(Addon::Torrentio), AddonState::Missing);
    assert!(st.addon_state_line(Addon::Torrentio).0.starts_with("Not downloaded"));
}

#[test]
fn update_sends_the_host_off_and_the_row_shows_the_bar_while_the_add_on_stays_here() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    st.cmds.clear();
    let b = button(&st, Addon::Torrentio, AddonButton::Update);
    tap(&mut st, &db, b, 1_000);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::UpdateTorrentio { .. })), 1);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::DeleteAddon(_))), 0, "an update deletes nothing");
    st.on_addon_progress(Addon::Torrentio, 4_000_000, 11_698_568);
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Downloading { .. }));
    assert!(st.torrentio_ready, "its sources stay in Browse while it updates");
    // Done: the row is Ready again, with no offer.
    st.on_torrentio_updated("");
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready · 12 MB");
    assert_eq!(st.active_toast(), Some("Torrentio updated"));
}

#[test]
fn an_update_that_needs_the_app_restarted_says_so() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    let b = button(&st, Addon::Torrentio, AddonButton::Update);
    tap(&mut st, &db, b, 1_000);
    st.on_torrentio_updated("restart");
    assert!(st.active_toast().is_some_and(|t| t.starts_with("Torrentio updated.") && t.contains("open it again")), "{:?}", st.active_toast());
}

#[test]
fn a_failed_update_says_why_keeps_the_row_ready_and_the_offer() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    let b = button(&st, Addon::Torrentio, AddonButton::Update);
    tap(&mut st, &db, b, 1_000);
    st.on_addon_failed(Addon::Torrentio, "The download arrived damaged. Try again".into());
    assert_eq!(st.active_toast(), Some("Couldn't update Torrentio: The download arrived damaged. Try again"));
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Ready { .. }), "the old program is still there and ready");
    assert!(st.addon_state_line(Addon::Torrentio).0.starts_with("Update available"), "and can be tried again");
}

#[test]
fn cancelling_an_update_keeps_the_add_on_as_it_was() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    let b = button(&st, Addon::Torrentio, AddonButton::Update);
    tap(&mut st, &db, b, 1_000);
    st.on_addon_cancelled(Addon::Torrentio);
    assert_eq!(st.active_toast(), Some("Stopped. Torrentio was not changed"));
    assert!(st.addon_state_line(Addon::Torrentio).0.starts_with("Update available"));
}

#[test]
fn an_update_is_refused_with_a_sentence_while_a_video_from_the_add_on_plays() {
    let (db, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    st.cmds.clear();
    let (_d, play) = super::player_tests::playing_state();
    st.player = play.player;
    st.player.as_mut().unwrap().torrent_hash = Some("abc".into());
    st.addon_update(Addon::Torrentio);
    assert_eq!(cmds(&st, |c| matches!(c, AppCmd::UpdateTorrentio { .. })), 0);
    assert_eq!(st.active_toast(), Some("Close the video first: Torrentio can't update while it is playing one."));
    let _ = db;
}

#[test]
fn deleting_the_add_on_forgets_the_offer_and_a_new_download_is_not_offered_the_same_update() {
    let (_, mut st) = tio_phone();
    st.open_addons();
    st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
    st.on_addon_deleted(Addon::Torrentio);
    st.on_addon_done(Addon::Torrentio);
    assert_eq!(st.addon_state_line(Addon::Torrentio).0, "Ready", "a fresh download is the newest: no offer");
}

#[test]
fn only_torrentio_has_an_update_button() {
    let (_, st) = qualcomm_phone();
    assert!(AddonState::Ready { bytes: 1 }.buttons().iter().all(|b| *b != AddonButton::Update));
    assert_eq!(AddonButton::Update.label(), "Update");
    let _ = st;
}

// ---- the cards ----

#[test]
fn a_card_has_one_text_button_and_every_card_the_same_gap_under_its_name() {
    for offer in [false, true] {
        for long_words in [false, true] {
            let (_, mut st) = tio_phone();
            st.open_addons();
            if offer {
                st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
            }
            // The drawing measured the words: short ones fit beside the button, long ones do not.
            let width = if long_words { 5000.0 } else { 100.0 };
            for a in st.addons_listed() {
                st.note_addon_status(a, 1, width, 1);
            }
            let rows = st.addon_rows();
            assert!(rows.len() >= 2, "a pack row and the Torrentio row at least");
            let gaps: Vec<f32> = rows.iter().map(|r| r.status.y - r.card.y).collect();
            for r in &rows {
                assert!(r.buttons.len() <= 1, "{:?}: {} text buttons on one row", r.addon, r.buttons.len());
                assert!(r.status.y - r.card.y > 0.0);
            }
            assert!(gaps.windows(2).all(|g| (g[0] - g[1]).abs() < 0.5), "offer {offer} long {long_words}: the gap under the name differs between cards: {gaps:?}");
        }
    }
}

// ---- what a platform cannot run ----

#[test]
fn an_add_on_the_platform_cannot_run_is_not_listed_and_nothing_needing_it_shows() {
    let (_, mut st) = device(false);
    assert!(st.addons_listed().contains(&Addon::TranslationPack) && st.addons_listed().contains(&Addon::Torrentio));
    assert!(st.addon_source_row().is_some());
    st.addons_unavailable = vec![Addon::TranslationPack, Addon::Torrentio];
    assert!(st.addons_listed().is_empty(), "no row for either");
    assert!(st.addon_source_row().is_none(), "no Torrentio source row");
    assert!(st.addons_empty());
    assert_eq!(st.addons_summary(), "None");
    assert_eq!(st.feature_blocked(Feature::Translate), None, "nothing is greyed for want of the pack");
    // One of them can still be listed alone.
    st.addons_unavailable = vec![Addon::Torrentio];
    assert!(st.addons_listed().contains(&Addon::TranslationPack) && !st.addons_listed().contains(&Addon::Torrentio));
    assert!(!st.addons_empty());
}

#[test]
fn about_names_the_drawing_system_the_platform_gives_and_android_keeps_its_own() {
    let (_, mut st) = device(false);
    assert_eq!(st.renderer_words(), "OpenGL ES 3.0", "a phone that names nothing draws with OpenGL ES");
    st.graphics_name = "Metal".into();
    assert_eq!(st.renderer_words(), "Metal");
}

#[test]
fn more_and_settings_agree_when_only_some_languages_of_the_pack_are_here() {
    let (_, mut st) = device(false);
    st.addons_unavailable = vec![Addon::Torrentio];
    // Four languages are ticked, only Japanese is on the device.
    st.settings.translate_sources = "ja,ko,zh,latin".into();
    st.on_translate_pack(vec![holo_translate::lines::Script::Japanese], true);
    let rows = st.translation_rows();
    assert_eq!(rows[0].2, crate::ui::RowEnd::Value("Ready".into()), "Settings says the pack is ready");
    assert_eq!(st.addons_summary(), "1 of 1 downloaded", "so More counts it");
    // Nothing here at all: both say not downloaded.
    st.on_translate_pack(vec![], true);
    assert_eq!(st.addons_summary(), "0 of 1 downloaded");
    assert!(matches!(st.translation_rows()[0].2, crate::ui::RowEnd::Action(_)));
}
