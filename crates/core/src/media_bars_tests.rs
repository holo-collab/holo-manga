//! The reader's and the video player's control bars: where they are, that every control is
//! on the rectangle it is drawn on, and what each control does.

use super::*;
use crate::player::PlayerPanel;

const D: f32 = 3.0;

fn tap(st: &mut AppState, db: &MangaDb, r: Rect) {
    tap_at(st, db, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn tap_at(st: &mut AppState, db: &MangaDb, x: f32, y: f32) {
    st.on_touch(0, x, y, 1000, db);
    st.on_touch(2, x, y, 1030, db);
}

// ---------------------------------------------------------------- the reader

/// A phone-sized reader in `look`, on chapter 2 of 2 (the older one), page 5 of 20, bars shown.
pub(crate) fn reader(look: Look, mode: ReaderMode) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.settings.look = look;
    st.width = 1080.0;
    st.height = 2400.0;
    st.top_ins = 72.0;
    st.bot_ins = 48.0;
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/m".into(), title: "Frieren".into(), ..Default::default() }).unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "/c2".into(), name: "Chapter 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/c1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        1,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.settings.reader_hint_seen = true;
    st.open_reader(m, chs, 1);
    let list = (0..20).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(9, "/c1", list, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = mode;
    r.current_page = 4;
    r.hud_visible = true;
    for i in 0..20 {
        r.page_sizes.insert(i, (836, 1200));
    }
    st.cmds.clear();
    (db, st)
}

fn chapter(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().chapter_idx
}

fn page(st: &AppState) -> usize {
    st.reader.as_ref().unwrap().current_page
}

#[test]
fn the_reader_bars_are_16_from_the_sides_56_high_with_radius_28() {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    assert_eq!(MEDIA_BAR_R_DP, 28.0);
    for bar in [st.reader_top_bar(), st.reader_bottom_bar()] {
        assert_eq!(bar.x, 16.0 * D);
        assert_eq!(bar.w, 1080.0 - 32.0 * D);
        assert_eq!(bar.h, 56.0 * D);
        // Radius 28 is half of 56: the bar is a capsule.
        assert_eq!(MEDIA_BAR_R_DP * D, bar.h * 0.5);
    }
    let top = st.reader_top_bar();
    assert_eq!(top.y, 72.0 + 5.0 * D, "the top bar lines up with the header controls of other pages");
    st.bot_ins = 0.0;
    let bot = st.reader_bottom_bar();
    assert_eq!(bot.y + bot.h, 2400.0 - 22.0 * D, "the bottom bar is 22 above the edge, like the tab bar");
}

#[test]
fn a_tall_gesture_area_lifts_the_bottom_bar_clear() {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    st.bot_ins = 120.0;
    let bot = st.reader_bottom_bar();
    assert_eq!(bot.y + bot.h, 2400.0 - 120.0 - 6.0 * D);
}

#[test]
fn the_top_bar_holds_back_the_words_translate_and_settings() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let bar = st.reader_top_bar();
    let t = st.reader_top_buttons(true);
    let translate = t.translate.expect("translate asked for");
    let list = t.list.expect("a list button");
    for b in [translate, list, t.settings] {
        assert_eq!((b.w, b.h), (44.0 * D, 44.0 * D));
        assert_eq!(b.y + b.h * 0.5, bar.y + bar.h * 0.5, "centred in the bar");
    }
    assert_eq!((t.back.w, t.back.h), (44.0 * D, 44.0 * D), "Back is the shared header button, centred beside the capsule");
    // The kit's top bar: Back is a round button of its own, and one capsule beside it holds the
    // name and the icons.
    let cap = st.reader_top_capsule();
    assert_eq!(t.back.x, bar.x, "back is its own round button at the left");
    assert_eq!(cap.x, t.back.x + t.back.w + 12.0 * D, "the capsule starts the header's 12 dp gap after it");
    assert_eq!((cap.h, t.back.h), (56.0 * D, 44.0 * D));
    assert_eq!(cap.x + cap.w, bar.x + bar.w, "and runs to the row's end");
    assert_eq!(t.settings.x + t.settings.w, cap.x + cap.w - 6.0 * D, "settings at the capsule's right, 6 in");
    assert_eq!(list.x + list.w, t.settings.x, "the list button beside settings");
    assert_eq!(translate.x + translate.w, list.x, "translate beside the list button");
    assert_eq!(t.title_x, cap.x + 20.0 * D, "the name starts 20 inside the capsule");
    assert_eq!(t.title_x + t.title_w + MEDIA_NAME_GAP_DP * D, translate.x, "and stops its gap before translate begins");
    let plain = st.reader_top_buttons(false);
    assert!(plain.translate.is_none());
    assert_eq!(plain.title_x + plain.title_w + MEDIA_NAME_GAP_DP * D, list.x, "without translate the name runs to the list button");
    assert_eq!(st.reader_settings_button(), t.settings);
}

#[test]
fn the_bottom_bar_is_one_row_chapter_slider_count_chapter() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let bar = st.reader_bottom_bar();
    let (l, r) = (st.reader_chapter_button(true), st.reader_chapter_button(false));
    for b in [l, r] {
        assert_eq!((b.w, b.h), (44.0 * D, 44.0 * D));
        assert_eq!(b.y + b.h * 0.5, bar.y + bar.h * 0.5);
    }
    assert_eq!(l.x, bar.x + 6.0 * D);
    assert_eq!(r.x + r.w, bar.x + bar.w - 6.0 * D);
    let slider = st.reader_bar();
    assert!(slider.x >= l.x + l.w, "the slider starts after the left chapter button");
    assert!(slider.x + slider.w <= st.reader_count_x(), "and ends before the count");
    // The handle is 20 dp across and sits on the ends of the track: it must clear the count
    // (it covered the count's first digit on the phone) and the button.
    let knob = MEDIA_KNOB_R_DP * D;
    assert!(slider.x - knob >= l.x + l.w, "the handle at the left end clears the left button");
    assert!(slider.x + slider.w + knob <= st.reader_count_x(), "the handle at the right end clears the count");
    assert!(st.reader_count_x() < r.x, "the count sits before the right chapter button");
    assert!(slider.w > bar.w * 0.45, "the slider takes about half the row or more");
    assert!(slider.h >= 40.0 * D - 0.01, "with a finger-sized strip");
    assert!(slider.y >= bar.y && slider.y + slider.h <= bar.y + bar.h, "inside the bar");
}

#[test]
fn the_count_reads_page_slash_total() {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    st.refresh_reader_texts();
    assert_eq!(st.reader_texts.1, "5 / 20");
    assert_eq!(st.reader_texts.0, "Page 5 of 20", "Classic keeps the long words");
    st.reader.as_mut().unwrap().current_page = 11;
    st.refresh_reader_texts();
    assert_eq!(st.reader_texts.1, "12 / 20");
}

#[test]
fn the_count_text_is_made_again_only_when_the_page_changes() {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    st.refresh_reader_texts();
    let before = st.reader_texts.1.as_ptr();
    for _ in 0..50 {
        st.refresh_reader_texts();
    }
    assert_eq!(st.reader_texts.1.as_ptr(), before, "fifty frames on one page make no new text");
    st.reader.as_mut().unwrap().current_page = 5;
    st.refresh_reader_texts();
    assert_eq!(st.reader_texts.1, "6 / 20");
}

#[test]
fn the_left_chapter_button_is_previous_in_ltr_and_next_in_rtl() {
    // Chapter 1 of 2 is the older one: index 1. The newer one is index 0.
    let (db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    assert_eq!(chapter(&st), 1);
    let b = st.reader_chapter_button(false);
    tap(&mut st, &db, b);
    assert_eq!(chapter(&st), 0, "right is the next chapter when reading left to right");

    let (db, mut st) = reader(Look::Modern, ReaderMode::Rtl);
    let b = st.reader_chapter_button(true);
    tap(&mut st, &db, b);
    assert_eq!(chapter(&st), 0, "left is the next chapter when reading right to left");

    let (db, mut st) = reader(Look::Modern, ReaderMode::Rtl);
    let b = st.reader_chapter_button(false);
    tap(&mut st, &db, b);
    assert_eq!(chapter(&st), 1, "right is previous: nothing older, so it stays");
}

#[test]
fn the_slider_follows_the_finger_both_ways() {
    let (db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    let bar = st.reader_bar();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x, y, 1000, &db);
    assert_eq!(page(&st), 0);
    st.on_touch(1, bar.x + bar.w, y, 1050, &db);
    assert_eq!(page(&st), 19);
    st.on_touch(2, bar.x + bar.w, y, 1100, &db);
    assert!(st.reader.as_ref().unwrap().hud_visible, "dragging the slider keeps the bars");

    let (db, mut st) = reader(Look::Modern, ReaderMode::Rtl);
    let bar = st.reader_bar();
    st.on_touch(0, bar.x + bar.w - 1.0, y, 1000, &db);
    assert_eq!(page(&st), 0, "page 1 is at the right end for right to left");
    st.on_touch(2, bar.x + bar.w - 1.0, y, 1100, &db);
}

#[test]
fn every_reader_control_is_found_on_its_own_rectangle() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let top = st.reader_top_buttons(false);
    let hit = |r: Rect| st.reader_hud_at(r.x + r.w * 0.5, r.y + r.h * 0.5);
    assert_eq!(hit(top.back), Some(ReaderHit::Back));
    assert_eq!(hit(top.settings), Some(ReaderHit::Settings));
    assert_eq!(hit(st.reader_chapter_button(true)), Some(ReaderHit::ChapterLeft));
    assert_eq!(hit(st.reader_chapter_button(false)), Some(ReaderHit::ChapterRight));
    // The slider is the page bar, not a button: it is the bar's own touch.
    assert_eq!(hit(st.reader_bar()), Some(ReaderHit::Bar));
    // Between and around the floating bars the page is touched, not the bars.
    let (tb, bb) = (st.reader_top_bar(), st.reader_bottom_bar());
    assert_eq!(st.reader_hud_at(540.0, 1200.0), None);
    assert_eq!(st.reader_hud_at(tb.x + 2.0, tb.y - 6.0), None, "above the top bar is page");
    assert_eq!(st.reader_hud_at(bb.x + 2.0, bb.y + bb.h + 6.0), None, "below the bottom bar is page");
    // No two controls share a point.
    let rects = [top.back, top.settings, st.reader_chapter_button(true), st.reader_chapter_button(false), st.reader_bar()];
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn tapping_back_and_settings_in_the_bar_does_what_it_did() {
    let (db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    let b = st.reader_settings_button();
    tap(&mut st, &db, b);
    assert!(st.reader_sheet_open, "settings opens the list");

    let (db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    let b = st.reader_back_button();
    tap(&mut st, &db, b);
    assert_ne!(st.screen, Screen::Reader, "back leaves the reader");
}

#[test]
fn the_bars_ignore_taps_when_hidden_and_a_middle_tap_still_shows_them() {
    let (db, mut st) = reader(Look::Modern, ReaderMode::Ltr);
    st.reader.as_mut().unwrap().hud_visible = false;
    let b = st.reader_back_button();
    tap(&mut st, &db, b);
    assert_eq!(st.screen, Screen::Reader, "a hidden bar has no back button");
    // A lone tap in the middle turns the bars on after the double-tap window.
    tap_at(&mut st, &db, 540.0, 1200.0);
    st.tick_taps(5000);
    assert!(st.reader.as_ref().unwrap().hud_visible);
}

#[test]
fn modern_reader_bars_draw_where_they_are_touched_for_translate_too() {
    // The translate button's rectangle comes from the same layout as the drawing.
    let (_db, st) = reader(Look::Modern, ReaderMode::Ltr);
    let with = st.reader_top_buttons(true);
    let list = with.list.expect("a title with chapters has the list button");
    assert_eq!(Some(with.translate.unwrap()), Some(Rect::new(list.x - 44.0 * D, with.settings.y, 44.0 * D, 44.0 * D)));
}

// ---------------------------------------------------------------- the player

const SERVERS: &str = r#"[
 {"name":"SEV (Sub)","lazy":false,"token":"9|0","videos":[
   {"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","preferred":false,"headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}],"audio":[]},
   {"token":"9|0|1","title":"720p BD (HLS)","url":"https://v/720.m3u8","preferred":false,"headers":{},"subtitles":[],"audio":[]}]}
]"#;

/// A phone held sideways in `look`, playing episode 2 of 3 (so it has a next and a previous
/// one), 90 seconds in of a 24 minute episode, controls showing.
pub(crate) fn player(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(D);
    st.settings.look = look;
    st.width = 2340.0;
    st.height = 1080.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "Frieren".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(
        m.id,
        &[
            ChapterItem { url: "/play/3".into(), name: "Episode 3".into(), chapter_number: 3.0, ..Default::default() },
            ChapterItem { url: "/play/2".into(), name: "Episode 2".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/play/1".into(), name: "Episode 1".into(), chapter_number: 1.0, ..Default::default() },
        ],
        1,
    )
    .unwrap();
    let chs = db.list_chapters(m.id).unwrap();
    st.open_reader(m, chs, 1);
    st.on_videos_loaded(SERVERS, "");
    st.on_video_resolved(r#"{"token":"9|0|0","title":"1080p BD (HLS)","url":"https://v/1080.m3u8","headers":{},"subtitles":[{"url":"https://v/en.vtt","lang":"English"}]}"#, "");
    let p = st.player.as_mut().unwrap();
    p.loading = false;
    p.playing = true;
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    p.position_ms = 90_000;
    p.duration_ms = 1_450_000;
    st.cmds.clear();
    (db, st)
}

fn pl(st: &AppState) -> &crate::player::PlayerState {
    st.player.as_ref().unwrap()
}

#[test]
fn the_player_bars_are_16_from_the_sides_56_high_with_radius_28() {
    let (_db, mut st) = player(Look::Modern);
    // A portrait phone: narrower than 752 dp, so the 720 dp cap does not apply.
    st.width = 1080.0;
    for bar in [st.player_top_bar(), st.player_bottom_bar()] {
        assert_eq!(bar.x, 16.0 * D);
        assert_eq!(bar.w, 1080.0 - 32.0 * D);
        assert_eq!(bar.h, 56.0 * D);
    }
    assert_eq!(st.player_top_bar().y, 16.0 * D);
    let bot = st.player_bottom_bar();
    assert_eq!(bot.y + bot.h, 1080.0 - 16.0 * D, "the bottom bar is 16 above the edge, as on the board");
}

#[test]
fn the_top_bar_is_back_title_subtitles_and_settings_as_on_the_board() {
    let (_db, st) = player(Look::Modern);
    let bar = st.player_top_bar();
    let (back, subs, set) = (st.player_back_rect(), st.player_subs_rect(), st.player_settings_rect());
    assert!(st.player_shows_subs_button(), "the subtitles icon is always on the bar");
    for (name, r) in [("back", back), ("subtitles", subs), ("settings", set)] {
        assert_eq!(r.h, 44.0 * D, "{name}'s height");
        assert_eq!(r.y + r.h * 0.5, bar.y + bar.h * 0.5, "{name} is centred in the bar");
        assert!(r.x >= bar.x && r.x + r.w <= bar.x + bar.w, "{name} is inside the bar");
    }
    assert_eq!(back.x, bar.x, "back is first, its own round button");
    assert_eq!(set.x + set.w, bar.x + bar.w - 6.0 * D, "settings is last");
    assert_eq!(subs.x + subs.w, set.x, "subtitles sits just before settings");
    let (tx, room) = st.player_title_room();
    assert!(tx >= back.x + back.w && tx + room + MEDIA_NAME_GAP_DP * D <= st.player_list_rect().x + 0.01, "the title fits between back and the icons (it may use part of the first box's empty edge)");
}

#[test]
fn the_top_bar_opens_the_subtitles_panel_and_the_settings_menu() {
    let (db, mut st) = player(Look::Modern);
    let r = st.player_subs_rect();
    tap(&mut st, &db, r);
    assert!(!pl(&st).drawer_open && st.jump_open);
    assert_eq!(st.modal_shape().map(|(k, _)| k), Some(ModalKind::Subtitles));

    let (db, mut st) = player(Look::Modern);
    let r = st.player_settings_rect();
    tap(&mut st, &db, r);
    assert!(pl(&st).drawer_open);
    assert_eq!(pl(&st).panel, PlayerPanel::Menu);
}

#[test]
fn the_old_top_pills_are_gone_in_modern_and_still_there_in_classic() {
    let (db, mut st) = player(Look::Modern);
    // Where the quality, speed, list and lock pills used to be there is nothing to hit.
    let bar = st.player_top_bar();
    for x in [bar.x + bar.w * 0.45, bar.x + bar.w * 0.55] {
        st.on_touch(0, x, bar.y + bar.h * 0.5, 1000, &db);
        st.on_touch(2, x, bar.y + bar.h * 0.5, 1030, &db);
        assert!(!pl(&st).drawer_open && !pl(&st).locked);
        st.player.as_mut().unwrap().osd_visible = true;
    }
    let (_db, st) = player(Look::Classic);
    assert!(st.player_quality_rect().w == 0.0 && st.player_speed_rect().w == 0.0, "no old pills in Classic either");
    assert!(st.player_settings_rect().w > 0.0, "Classic has the settings button");
}

fn menu_rows(st: &AppState) -> Vec<(String, bool, Option<PanelAct>)> {
    st.player_panel_items()
}

fn open_menu(st: &mut AppState, db: &MangaDb) {
    let r = st.player_settings_rect();
    tap(st, db, r);
    assert_eq!(pl(st).panel, PlayerPanel::Menu);
}

fn tap_row(st: &mut AppState, db: &MangaDb, act: PanelAct) {
    let i = menu_rows(st).iter().position(|(_, _, a)| *a == Some(act)).unwrap_or_else(|| panic!("no row for {act:?}"));
    // A long list scrolls: bring the row into view first, as a finger would.
    let max = st.player_drawer_max_scroll();
    while !st.player_drawer_row_shown(st.player_drawer_row_rect(i)) && st.player.as_ref().unwrap().drawer_scroll < max {
        let sc = &mut st.player.as_mut().unwrap().drawer_scroll;
        *sc = (*sc + 44.0 * D).min(max);
    }
    let r = st.player_drawer_row_rect(i);
    assert!(st.player_drawer_rect().contains(r.x + r.w * 0.5, r.y + r.h * 0.5), "the row is inside the drawer");
    tap(st, db, r);
}

#[test]
fn the_menu_has_a_row_for_every_control_that_left_the_bar() {
    let (db, mut st) = player(Look::Modern);
    open_menu(&mut st, &db);
    let acts: Vec<_> = menu_rows(&st).into_iter().filter_map(|(_, _, a)| a).collect();
    for want in [PanelAct::Open(PlayerPanel::Quality), PanelAct::Open(PlayerPanel::Speed), PanelAct::OpenEpisodes, PanelAct::Lock, PanelAct::PrevEpisode, PanelAct::NextEpisode] {
        assert!(acts.contains(&want), "the menu lacks {want:?}");
    }
    assert_eq!(menu_rows(&st)[0].2, None, "a section label comes first");
    // The list is longer than a landscape phone is high, so it scrolls: the first rows are in
    // view as it opens, and scrolled to the end the last one is.
    let n = menu_rows(&st).len();
    for i in 0..4 {
        assert!(st.player_drawer_row_shown(st.player_drawer_row_rect(i)), "row {i} fits the panel on a landscape phone");
    }
    st.player.as_mut().unwrap().drawer_scroll = st.player_drawer_max_scroll();
    assert!(st.player_drawer_row_shown(st.player_drawer_row_rect(n - 1)), "the last row scrolls into view");
}

#[test]
fn the_menu_rows_open_quality_speed_and_episodes() {
    for (act, panel) in [
        (PanelAct::Open(PlayerPanel::Quality), PlayerPanel::Quality),
        (PanelAct::Open(PlayerPanel::Speed), PlayerPanel::Speed),
    ] {
        let (db, mut st) = player(Look::Modern);
        open_menu(&mut st, &db);
        tap_row(&mut st, &db, act);
        assert!(pl(&st).drawer_open, "{act:?} keeps the drawer open");
        assert_eq!(pl(&st).panel, panel);
    }
}

#[test]
fn the_menu_episodes_row_opens_the_episode_list_panel_and_the_old_drawer_list_is_gone() {
    let (db, mut st) = player(Look::Modern);
    open_menu(&mut st, &db);
    tap_row(&mut st, &db, PanelAct::OpenEpisodes);
    assert!(st.jump_open && !pl(&st).drawer_open);
    assert_eq!(st.jump_rows().unwrap().title, "Episodes");
}

#[test]
fn the_menu_lock_and_episode_rows_work() {
    let (db, mut st) = player(Look::Modern);
    open_menu(&mut st, &db);
    tap_row(&mut st, &db, PanelAct::Lock);
    assert!(pl(&st).locked && !pl(&st).drawer_open);

    let (db, mut st) = player(Look::Modern);
    let now = pl(&st).episode().name.clone();
    open_menu(&mut st, &db);
    tap_row(&mut st, &db, PanelAct::NextEpisode);
    assert_ne!(pl(&st).episode().name, now, "next episode opens another");

    let (db, mut st) = player(Look::Modern);
    let now = pl(&st).episode().name.clone();
    open_menu(&mut st, &db);
    tap_row(&mut st, &db, PanelAct::PrevEpisode);
    assert_ne!(pl(&st).episode().name, now, "previous episode opens another");
}

#[test]
fn a_menu_row_is_left_out_when_it_has_nothing_to_do() {
    let (db, mut st) = player(Look::Modern);
    st.desktop = true; // no padlock on a computer
    open_menu(&mut st, &db);
    assert!(!menu_rows(&st).iter().any(|(_, _, a)| *a == Some(PanelAct::Lock)));
}

#[test]
fn the_modern_drawer_floats_16_in_from_the_edges() {
    let (_db, st) = player(Look::Modern);
    let dr = st.player_drawer_rect();
    assert_eq!(dr.x + dr.w, st.width - 16.0 * D);
    assert_eq!(dr.y, st.top_ins + 16.0 * D);
    assert_eq!(dr.y + dr.h, st.height - st.bot_ins - 16.0 * D);
    let row = st.player_drawer_row_rect(0);
    assert!(row.x >= dr.x && row.x + row.w <= dr.x + dr.w && row.y >= dr.y, "the first row is inside it");
    let (_db, c) = player(Look::Classic);
    assert_eq!(c.player_drawer_rect(), dr, "Classic has the same drawer");
}

#[test]
fn back_closes_the_player_and_a_locked_player_unlocks_on_the_hint() {
    let (db, mut st) = player(Look::Modern);
    let r = st.player_back_rect();
    tap(&mut st, &db, r);
    assert!(st.player.is_none(), "back closes the player");

    let (db, mut st) = player(Look::Modern);
    st.player.as_mut().unwrap().locked = true;
    let r = st.player_lock_rect();
    tap(&mut st, &db, r);
    assert!(!pl(&st).locked, "the unlock button is where it is drawn");
}

#[test]
fn the_middle_buttons_are_56_72_56_with_40_between() {
    let (_db, st) = player(Look::Modern);
    let (b, p, f) = (st.player_skip_rect(-1), st.player_play_rect(), st.player_skip_rect(1));
    assert_eq!((b.w, b.h, p.w, p.h, f.w, f.h), (56.0 * D, 56.0 * D, 72.0 * D, 72.0 * D, 56.0 * D, 56.0 * D));
    assert_eq!(b.x + b.w + 40.0 * D, p.x);
    assert_eq!(p.x + p.w + 40.0 * D, f.x);
    for r in [b, p, f] {
        assert_eq!(r.y + r.h * 0.5, 540.0, "centred on the screen's middle");
    }
    assert_eq!(p.x + p.w * 0.5, 1170.0);
}

#[test]
fn back_ten_and_forward_ten_seek_by_the_chosen_step() {
    let (db, mut st) = player(Look::Modern);
    let step = st.settings.player_skip_s.max(1) as i64 * 1000;
    let r = st.player_skip_rect(-1);
    tap(&mut st, &db, r);
    assert_eq!(pl(&st).position_ms, 90_000 - step);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms } if *ms == 90_000 - step)));
    st.cmds.clear();
    let r = st.player_skip_rect(1);
    tap(&mut st, &db, r);
    tap(&mut st, &db, r);
    assert_eq!(pl(&st).position_ms, 90_000 + step);
}

#[test]
fn the_play_button_pauses_and_resumes() {
    let (db, mut st) = player(Look::Modern);
    let r = st.player_play_rect();
    tap(&mut st, &db, r);
    assert!(!pl(&st).playing);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PausePlayer)));
    tap(&mut st, &db, r);
    assert!(pl(&st).playing);
}

#[test]
fn the_bottom_bar_is_time_slider_time() {
    let (_db, st) = player(Look::Modern);
    let bar = st.player_bottom_bar();
    let slider = st.player_seekbar_rect();
    assert!(slider.x > bar.x + 20.0 * D, "the elapsed time comes first");
    assert!(slider.x + slider.w < bar.x + bar.w - 20.0 * D, "and the total after");
    assert!(slider.y >= bar.y && slider.y + slider.h <= bar.y + bar.h);
    let (e, t) = st.player_time_xs();
    assert_eq!(e, bar.x + 20.0 * D, "the elapsed time starts 20 in");
    assert!(e < slider.x && slider.x + slider.w < t, "time, slider, time");
    let knob = MEDIA_KNOB_R_DP * D;
    assert!(slider.x - knob >= e + st.player_time_w(), "the handle clears the elapsed time");
    assert!(slider.x + slider.w + knob <= t, "and the total");
    assert_eq!(t + st.player_time_w(), bar.x + bar.w - 20.0 * D, "the total ends 20 from the end with no intro button");
}

#[test]
fn dragging_the_slider_seeks() {
    let (db, mut st) = player(Look::Modern);
    let bar = st.player_seekbar_rect();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x + bar.w * 0.5, y, 1000, &db);
    st.on_touch(2, bar.x + bar.w * 0.5, y, 1100, &db);
    assert_eq!(pl(&st).position_ms, 725_000);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms: 725_000 })));
}

#[test]
fn the_slider_does_not_seek_while_the_cant_play_card_is_up() {
    let (db, mut st) = player(Look::Modern);
    st.player.as_mut().unwrap().error = Some("Source not found".into());
    assert!(st.player_failed());
    let bar = st.player_seekbar_rect();
    let y = bar.y + bar.h * 0.5;
    st.on_touch(0, bar.x + bar.w * 0.5, y, 1000, &db);
    st.on_touch(2, bar.x + bar.w * 0.5, y, 1100, &db);
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { .. })), "the bar is not drawn, so it does nothing");
}

#[test]
fn skip_intro_shows_only_when_an_intro_is_known() {
    let (db, mut st) = player(Look::Modern);
    assert!(st.player_skip_intro_rect().is_none(), "no intro known: no button");
    let slider_without = st.player_seekbar_rect();
    st.player.as_mut().unwrap().intro_ms = Some((60_000, 150_000));
    let r = st.player_skip_intro_rect().expect("an intro is known");
    let bar = st.player_bottom_bar();
    assert_eq!(r.h, 44.0 * D);
    assert_eq!(r.y + r.h * 0.5, bar.y + bar.h * 0.5);
    assert_eq!(r.x + r.w, bar.x + bar.w - 6.0 * D, "6 in from the end of the bar, as far as from its top");
    let slider = st.player_seekbar_rect();
    assert!(slider.w < slider_without.w, "the slider gives way to the button");
    assert!(slider.x + slider.w < r.x, "and stops before it");
    tap(&mut st, &db, r);
    assert_eq!(pl(&st).position_ms, 150_000, "it seeks to the end of the intro");
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::SeekPlayer { ms: 150_000 })));
    assert!(st.player_skip_intro_rect().is_none(), "once past the intro the button goes");
}

#[test]
fn skip_intro_waits_for_the_intro_to_come() {
    let (_db, mut st) = player(Look::Modern);
    st.player.as_mut().unwrap().intro_ms = Some((100_000, 190_000));
    assert!(st.player_skip_intro_rect().is_some(), "before the intro the button is there, ready");
    st.player.as_mut().unwrap().position_ms = 190_000;
    assert!(st.player_skip_intro_rect().is_none());
}

#[test]
fn the_clock_text_is_made_again_only_when_the_second_changes() {
    let (_db, mut st) = player(Look::Modern);
    st.refresh_player_clock(90_000);
    assert_eq!(pl(&st).clock_text, ("01:30".to_string(), "24:10".to_string()));
    let before = pl(&st).clock_text.0.as_ptr();
    for ms in [90_100, 90_400, 90_900] {
        st.refresh_player_clock(ms);
    }
    assert_eq!(pl(&st).clock_text.0.as_ptr(), before, "the same second: the same text");
    st.refresh_player_clock(91_000);
    assert_eq!(pl(&st).clock_text.0, "01:31");
}

#[test]
fn the_time_labels_make_room_for_hours() {
    let (_db, mut st) = player(Look::Modern);
    let short = st.player_time_w();
    st.player.as_mut().unwrap().duration_ms = 3_900_000;
    assert!(st.player_time_w() > short);
}

// ---------------------------------------------------------------- wide windows

#[test]
fn the_modern_reader_bars_stop_at_720_dp_and_stay_centred_on_a_wide_window() {
    for w in [1280.0f32, 1920.0] {
        let (_db, mut st) = reader(Look::Modern, ReaderMode::Rtl);
        st.density = 1.0;
        st.width = w;
        st.height = 900.0;
        st.top_ins = 0.0;
        st.bot_ins = 0.0;
        for bar in [st.reader_top_bar(), st.reader_bottom_bar()] {
            assert!((bar.w - 720.0).abs() < 0.01, "bar {} wide at {w}", bar.w);
            assert!((bar.x - (w - bar.w) * 0.5).abs() < 0.01, "centred at {w}: x {}", bar.x);
        }
        // The controls ride the capped bar, and a tap on them lands there.
        let top = st.reader_top_buttons(false);
        let bar = st.reader_top_bar();
        assert!(top.back.x >= bar.x && top.settings.x + top.settings.w <= bar.x + bar.w);
        let sl = st.reader_slider_modern();
        let bb = st.reader_bottom_bar();
        assert!(sl.x > bb.x && sl.x + sl.w < bb.x + bb.w, "the slider stays inside the bar");
    }
}

#[test]
fn a_phone_wide_reader_keeps_its_16_dp_side_margins() {
    let (_db, st) = reader(Look::Modern, ReaderMode::Rtl);
    let d = st.density;
    let bar = st.reader_top_bar();
    assert!((bar.x - 16.0 * d).abs() < 0.01 && (bar.w - (st.width - 32.0 * d)).abs() < 0.01);
}

#[test]
fn the_modern_player_bars_stop_at_720_dp_too() {
    let (_db, mut st) = player(Look::Modern);
    st.density = 1.0;
    st.width = 1920.0;
    st.height = 900.0;
    st.top_ins = 0.0;
    st.bot_ins = 0.0;
    for bar in [st.player_top_bar(), st.player_bottom_bar()] {
        assert!((bar.w - 720.0).abs() < 0.01 && (bar.x - 600.0).abs() < 0.01, "{bar:?}");
    }
    st.width = 700.0;
    assert!((st.player_top_bar().w - 668.0).abs() < 0.01, "a narrow window keeps the margins");
}

// ---- the settings panel grows out of its button; its lists cross-fade (E12) ----

fn settle(st: &mut AppState) {
    let mut n = 0;
    while st.needs_scroll_frame() {
        st.advance_motion_ms(16.0);
        n += 1;
        assert!(n < 600, "never settles");
    }
}

#[test]
fn the_player_settings_grow_out_of_the_settings_button_and_shrink_back() {
    let (db, mut st) = player(Look::Modern);
    st.settings.frosted_glass = true;
    let b = st.player_settings_rect();
    open_menu(&mut st, &db);
    st.advance_motion_ms(0.0);
    let v = st.pop_view().expect("a glass panel in Modern with Frosted glass on");
    assert_eq!(v.panel, Some(PanelKind::PlayerSettings));
    assert_eq!(v.source, b);
    assert_eq!(v.rect, st.player_drawer_rect());
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [b.x, b.y, b.w, b.h], "first frame: the button");
    settle(&mut st);
    let s = st.pop_shape(&v);
    assert_eq!([s.x, s.y, s.w, s.h], [v.rect.x, v.rect.y, v.rect.w, v.rect.h]);
    // A tap outside the panel closes it, shrinking back.
    tap(&mut st, &db, Rect::new(10.0, 540.0, 4.0, 4.0));
    assert!(!pl(&st).drawer_open);
    let g = st.pop_view().expect("drawn while it shrinks");
    assert_eq!(g.rect, v.rect);
    settle(&mut st);
    assert!(st.pop_view().is_none());
}

#[test]
fn changing_the_list_in_the_player_panel_cross_fades_instead_of_swapping_in_one_frame() {
    let (db, mut st) = player(Look::Modern);
    open_menu(&mut st, &db);
    settle(&mut st);
    assert_eq!(st.motion.swap.x, 1.0);
    let before = st.pop_view().unwrap().sub;
    tap_row(&mut st, &db, PanelAct::Open(PlayerPanel::Speed));
    assert_eq!(pl(&st).panel, PlayerPanel::Speed);
    st.advance_motion_ms(16.0);
    let after = st.pop_view().unwrap().sub;
    assert_ne!(before, after, "the panel knows another list shows");
    assert!(st.motion.swap.x < 1.0, "the old list is still fading out: {}", st.motion.swap.x);
    settle(&mut st);
    assert_eq!(st.motion.swap.x, 1.0);
}

#[test]
fn player_settings_have_no_grown_panel_in_classic_and_the_same_one_in_modern_without_frosted_glass() {
    let (db, mut st) = player(Look::Modern);
    st.settings.frosted_glass = false;
    open_menu(&mut st, &db);
    st.advance_motion_ms(0.0);
    assert!(st.pop_view().is_some(), "Modern keeps its panel with Frosted glass off");
    for (look, frosted) in [(Look::Classic, true), (Look::Classic, false)] {
        let (db, mut st) = player(look);
        st.settings.frosted_glass = frosted;
        if look == Look::Classic {
            let r = st.player_quality_rect();
            tap(&mut st, &db, r);
        } else {
            open_menu(&mut st, &db);
        }
        st.advance_motion_ms(0.0);
        assert!(st.pop_view().is_none(), "{look:?} frosted {frosted}");
    }
}

#[test]
fn reader_slider_is_symmetric_with_no_blank_count_gap_while_loading() {
    let (_db, mut st) = reader(Look::Modern, ReaderMode::Rtl);
    st.reader.as_mut().unwrap().pages.clear();
    let left = st.reader_chapter_button(true);
    let right = st.reader_chapter_button(false);
    let slider = st.reader_bar();
    let left_gap = slider.x - (left.x + left.w);
    let right_gap = right.x - (slider.x + slider.w);
    assert!((left_gap - right_gap).abs() < 1.0, "loading slider must be symmetric between chapter buttons: left_gap={left_gap}, right_gap={right_gap}");
}
