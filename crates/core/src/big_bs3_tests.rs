//! Big-screen mode: the extension list scrolls the same way down as up, and a controller at rest does nothing.

use super::big_kept_samples::{extensions_tab_sample, kept_setup};
use super::big_input::InputTimer;
use super::big_samples::big_setup;
use super::modal_samples::{modal_sample, SampleSetup};
use super::*;

const NOW: u64 = 5_000;

fn many() -> Vec<RepoExtension> {
    (0..60)
        .map(|i| RepoExtension { name: format!("Site {i:02}"), pkg: format!("p.site{i}"), lang: "en".into(), version: "1.0.1".into(), code: 1, installed_code: if i < 3 { 1 } else { 0 }, repo_base_url: "https://x.example".into(), ..Default::default() })
        .collect()
}

fn ext_page() -> (MangaDb, AppState) {
    let (db, mut st) = extensions_tab_sample(kept_setup(1920.0, 1080.0));
    st.ext_lang_filter = "ALL".into();
    st.repo_extensions = many();
    st.scroll_y = 0.0;
    st.fit_frame();
    st.estimate_page_room();
    let n = st.filtered_repo_extensions().len();
    let (_, bottom) = st.kept_band();
    st.max_scroll = (st.page_top() + st.ext_manage_row_y(n) + 80.0 * st.density - bottom).max(0.0);
    (db, st)
}

fn hold(d: Dir) -> Vec<(u64, f32, f32)> {
    let (db, mut st) = extensions_tab_sample(kept_setup(1920.0, 1080.0));
    st.ext_lang_filter = "ALL".into();
    st.repo_extensions = many();
    st.scroll_y = 0.0;
    st.fit_frame();
    st.estimate_page_room();
    let n = st.filtered_repo_extensions().len();
    let (_, bottom) = st.kept_band();
    st.max_scroll = (st.page_top() + st.ext_manage_row_y(n) + 80.0 * st.density - bottom).max(0.0);
    st.big_focus_target();
    if d == Dir::Up {
        st.scroll_y = st.max_scroll / 2.0;
        st.big.focus = None;
        st.big_focus_target();
    }
    let mut out = vec![];
    let mut t = 5_000u64;
    st.big_input(PadEvent::Down(PadButton::Pad(d)), t, &db);
    for _ in 0..125 {
        t += 16;
        st.big_input_tick(t, &db);
        st.step_frame(16_000_000);
        out.push((t - 5000, st.kept_scroll_pos(), st.big.focus_rect.y));
    }
    out
}

/// Where the page sits after `presses` presses of `d`, each followed by a second of frames,
/// compared with where it sat the moment the press was handled.
fn drift_after_press(d: Dir) -> (f32, f32) {
    let (db, mut st) = ext_page();
    if d == Dir::Up {
        st.scroll_y = st.max_scroll / 2.0;
        st.big.focus = None;
    }
    st.big_focus_target();
    let mut worst = (0.0f32, 0.0f32);
    for k in 0..12u64 {
        st.big_press(PadButton::Pad(d), NOW + k * 100, &db);
        let at = st.kept_scroll_pos();
        for _ in 0..60 {
            st.step_frame(16_000_000);
        }
        worst.0 = worst.0.max((st.kept_scroll_pos() - at).abs());
        worst.1 = worst.1.max(st.fling_vel.abs());
    }
    worst
}

#[test]
fn a_press_scrolls_the_list_exactly_and_nothing_carries_on_after_it_down_or_up() {
    for d in [Dir::Down, Dir::Up] {
        let (drift, vel) = drift_after_press(d);
        assert!(drift < 1.0, "{d:?}: the list kept moving {drift} px by itself after a press (fling speed {vel})");
    }
}

#[test]
fn holding_down_moves_the_highlight_as_far_per_second_as_holding_up() {
    let rows = |d: Dir| {
        let w = hold(d);
        let (t, s, _) = *w.last().unwrap();
        let _ = t;
        (w.first().unwrap().1 - s).abs()
    };
    let (down, up) = (rows(Dir::Down), rows(Dir::Up));
    // Two seconds of hold at ten a second is about twenty rows of a few hundred pixels at most.
    assert!(down <= up * 1.5 + 400.0, "down travelled {down} px in two seconds, up {up}");
}

#[test]
fn a_controller_at_rest_does_nothing_and_down_and_up_repeat_at_the_same_pace() {
    // Resting stick readings a worn pad can give (the pad that was reported on could not be read: it was off).
    let mut t = InputTimer::default();
    let mut acts = vec![];
    for (i, (x, y)) in [(0.0, 0.0), (0.02, -0.04), (-0.05, -0.12), (0.08, -0.3), (0.0, 0.3), (0.0, -0.34)].into_iter().enumerate() {
        acts.extend(t.on_event(PadEvent::Stick { pad: 0, right: false, x, y }, i as u64 * 16));
        // The right stick only pans the player, and has its own wider dead zone.
        acts.extend(t.on_event(PadEvent::Stick { pad: 0, right: true, x: x * 0.4, y: y * 0.4 }, i as u64 * 16));
    }
    acts.extend(t.due(10_000));
    assert!(acts.is_empty(), "a resting pad acted: {acts:?}");
    let count = |y: f32| {
        let mut t = InputTimer::default();
        let mut n = t.on_event(PadEvent::Stick { pad: 0, right: false, x: 0.0, y }, 0).len();
        let mut at = 0;
        while at < 2_000 {
            at += 16;
            n += t.due(at).len();
        }
        n
    };
    assert_eq!(count(0.9), count(-0.9), "up and down repeat at the same pace");
}

// ---- The player after a failed load ----

fn failed_player(look: Look, big: bool, w: f32, h: f32) -> (MangaDb, AppState) {
    let setup = SampleSetup { look, frosted: look == Look::Modern, ..big_setup(w, h) };
    let (db, mut st) = modal_sample(ModalKind::PlayerPanel, setup);
    st.close_modals_for_sample();
    let p = st.player.as_mut().unwrap();
    p.drawer_open = false;
    p.osd_visible = true;
    p.osd_until = u64::MAX / 2;
    p.error = Some("Loading failed".into());
    p.playing = false;
    if big {
        st.settings.big_screen = true;
        st.big.on = true;
    }
    st.cmds.clear();
    st.fit_frame();
    (db, st)
}

fn inside(outer: Rect, r: Rect) -> bool {
    r.x >= outer.x - 0.5 && r.y >= outer.y - 0.5 && r.x + r.w <= outer.x + outer.w + 0.5 && r.y + r.h <= outer.y + outer.h + 0.5
}

#[test]
fn a_failed_video_leaves_no_transport_button_to_see_light_or_press() {
    for look in [Look::Classic, Look::Modern] {
        for big in [false, true] {
            let (db, mut st) = failed_player(look, big, 1280.0, 800.0);
            let label = format!("{look:?} big={big}");
            let button = st.player_error_button_rect();
            assert!(inside(st.player_error_rect(), button), "{label}: the button sits inside the card");
            // The places of the centre buttons hold no spot, and no target but the one button.
            let transport = [st.player_play_rect(), st.player_skip_rect(-1), st.player_skip_rect(1), st.player_prev_rect(), st.player_next_rect()];
            for sp in st.hover_spots_at_probe(None) {
                for t in transport {
                    assert!(!(sp.rect.x == t.x && sp.rect.y == t.y), "{label}: a transport button {t:?} is still a control");
                }
            }
            if big {
                // The bars may carry the highlight; with nothing lit the one button has it.
                let ts = st.big_targets();
                assert!(!ts.is_empty(), "{label}: something can be lit");
                for t in &ts {
                    let r = Rect::new(t.rect.x - st.frame_shift(), t.rect.y, t.rect.w, t.rect.h);
                    let bar = r.y + r.h <= st.height * 0.3 || r.y >= st.height * 0.7;
                    assert!(r == button || bar, "{label}: a lit stop {r:?} is neither the button nor a bar");
                }
                let lit = st.big_focus_target().expect("lit");
                assert_eq!(Rect::new(lit.rect.x - st.frame_shift(), lit.rect.y, lit.rect.w, lit.rect.h), button, "{label}: the button has the highlight");
                assert!(st.big_press(PadButton::A, NOW, &db), "{label}");
                assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })), "{label}: A asked again: {:?}", st.cmds);
                assert!(st.player.as_ref().unwrap().error.is_none(), "{label}");
            } else {
                // A tap where play was does nothing; a tap on the button asks again.
                let play = st.player_play_rect();
                let (px, py) = (play.x + 2.0, play.y + 2.0);
                if !st.player_error_rect().contains(px, py) {
                    st.on_touch(0, px, py, NOW, &db);
                    st.on_touch(2, px, py, NOW + 40, &db);
                    assert!(st.cmds.is_empty() && st.player.as_ref().unwrap().error.is_some(), "{label}: a tap on the old play place did something");
                }
                st.on_touch(0, button.x + 5.0, button.y + 5.0, NOW + 100, &db);
                st.on_touch(2, button.x + 5.0, button.y + 5.0, NOW + 140, &db);
                assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })), "{label}");
            }
        }
    }
}

#[test]
fn the_failed_card_has_a_button_with_a_label_and_no_sentence() {
    let (_db, st) = failed_player(Look::Classic, true, 1280.0, 800.0);
    assert_eq!(st.player_error_words().1, "Try again");
}

#[test]
fn the_video_engines_short_phrases_become_plain_words() {
    assert_eq!(AppState::plain_playback_reason("loading failed"), "The video would not load");
    assert_eq!(AppState::plain_playback_reason("Nobody answered"), "Nobody answered");
}

// ---- Switching tabs ----

/// A library as big as a long-time user's: `n` manga and `n` anime, each with `eps` chapters, on a real file
/// (the app's database is a file, and a write to it costs more than one in memory).
fn big_library(n: usize, eps: usize, dir: &std::path::Path) -> (MangaDb, AppState) {
    let db = MangaDb::open(&dir.join("lib.db")).unwrap();
    for kind in 0..2i32 {
        for i in 0..n {
            let m = db
                .upsert_manga(&MangaItem {
                    source_id: 1 + kind as i64,
                    url: format!("/t/{kind}/{i}"),
                    title: format!("Sample title {kind}-{i:04}"),
                    thumbnail_url: format!("https://img.example/{kind}/{i}.jpg"),
                    in_library: true,
                    kind,
                    ..Default::default()
                })
                .unwrap();
            let chapters: Vec<ChapterItem> = (0..eps).map(|c| ChapterItem { url: format!("/c/{c}"), name: format!("Chapter {c}"), chapter_number: c as f32, date_upload: 1_700_000_000_000 + c as i64, ..Default::default() }).collect();
            db.sync_chapters(m.id, &chapters, 1_700_000_000_000).unwrap();
            db.set_in_library(m.id, true, 0).unwrap();
        }
    }
    let mut st = AppState::new(2.0);
    st.width = 1920.0;
    st.height = 1080.0;
    st.desktop = true;
    st.settings.setup_done = true;
    st.settings.big_screen = true;
    st.big.on = true;
    st.settings.media_kind = MediaKind::Manga;
    st.categories = db.list_categories().unwrap_or_default();
    st.reload_library(&db);
    st.screen = Screen::Main(MainTab::Library);
    st.cmds.clear();
    (db, st)
}

/// What a tab switch may cost the interface thread: its own CPU time (not the wall clock, which
/// a busy machine stretches) and the read and write calls it makes. The wall clock is only a
/// generous backstop against a hang.
const SWITCH_CPU_BUDGET_MS: f64 = 100.0;
const SWITCH_WALL_BACKSTOP_MS: f64 = 5_000.0;
/// Read and write calls, and bytes moved, by the interface thread during the whole sequence of
/// six switches. The database's own few small reads are inside these; a file read or a library-wide
/// query added to the switch is not.
const SWITCH_IO_CALLS_MAX: u64 = 60;
const SWITCH_IO_BYTES_MAX: u64 = 256 * 1024;

/// This thread's CPU time in milliseconds.
fn thread_cpu_ms() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: a valid pointer to a timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1.0e6
}

/// (Read and write system calls, bytes read and written) this thread has made, from the kernel's per-thread counters.
fn thread_io() -> (u64, u64) {
    let text = std::fs::read_to_string("/proc/thread-self/io").unwrap_or_default();
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
    (get("syscr:") + get("syscw:"), get("rchar:") + get("wchar:"))
}

#[test]
fn switching_between_manga_and_anime_does_no_slow_disk_work_and_asks_for_nothing() {
    let dir = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/bs3-probe");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (db, mut st) = big_library(500, 12, &dir);
    let (mut worst_cpu, mut worst_wall, mut name_cpu) = (0.0f64, 0.0f64, "");
    let io0 = thread_io();
    for (name, delta) in [("manga->anime", 1), ("anime->manga", -1), ("manga->anime", 1), ("anime->updates", 1), ("updates->anime", -1), ("anime->manga", -1)] {
        let (c0, t) = (thread_cpu_ms(), std::time::Instant::now());
        assert!(st.big_switch_tab(delta, &db));
        let (cpu, wall) = (thread_cpu_ms() - c0, t.elapsed().as_secs_f64() * 1000.0);
        if cpu > worst_cpu {
            (worst_cpu, name_cpu) = (cpu, name);
        }
        worst_wall = worst_wall.max(wall);
        // Nothing goes out to the network or the extensions while the page changes.
        assert!(st.cmds.is_empty(), "{name}: the switch sent {:?}", st.cmds);
    }
    let io1 = thread_io();
    let (io, bytes) = (io1.0 - io0.0, io1.1 - io0.1);
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("SWITCH worst cpu {worst_cpu:.1} ms ({name_cpu}), wall {worst_wall:.1} ms, io calls {io}, bytes {bytes}");
    assert!(io <= SWITCH_IO_CALLS_MAX, "the switches made {io} read/write calls on the interface thread (allowed {SWITCH_IO_CALLS_MAX})");
    assert!(bytes <= SWITCH_IO_BYTES_MAX, "the switches moved {bytes} bytes through read/write calls on the interface thread (allowed {SWITCH_IO_BYTES_MAX})");
    assert!(worst_cpu < SWITCH_CPU_BUDGET_MS, "{name_cpu} used {worst_cpu:.1} ms of the interface thread's CPU (budget {SWITCH_CPU_BUDGET_MS} ms)");
    assert!(worst_wall < SWITCH_WALL_BACKSTOP_MS, "a switch took {worst_wall:.0} ms of wall time (backstop {SWITCH_WALL_BACKSTOP_MS} ms)");
}

#[test]
fn the_failed_card_hugs_its_content_centred_with_equal_gaps_and_no_empty_half() {
    for (w, h, d) in [(1280.0f32, 800.0f32, 2.0f32), (1920.0, 1080.0, 2.0), (360.0, 740.0, 1.0), (720.0, 1480.0, 2.0)] {
        let (_db, mut st) = failed_player(Look::Classic, true, w, h);
        st.width = w;
        st.height = h;
        st.density = d;
        let (c, b) = (st.player_error_rect(), st.player_error_button_rect());
        let label = format!("{w}x{h} d{d}");
        assert!(((c.x + c.w * 0.5) - w * 0.5).abs() < 0.5, "{label}: card centred");
        assert!(c.x >= 16.0 * d - 0.5 && c.x + c.w <= w - 16.0 * d + 0.5, "{label}: standard margins kept");
        assert!(((b.x - c.x) - (c.x + c.w - (b.x + b.w))).abs() < 0.5, "{label}: left and right gaps of the button differ");
        assert!(c.w <= 330.0 * d, "{label}: card {} wide hugs nothing", c.w);
        assert!(b.w >= c.w * 0.8, "{label}: the button fills the card's inner width");
        assert!(inside(c, b), "{label}");
    }
}
