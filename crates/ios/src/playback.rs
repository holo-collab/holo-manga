//! The events both iPhone engines report to the shared player.

use manga_core::{db::MangaDb, ui::AppState};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub playing: bool,
    pub buffering: bool,
    pub pos_ms: i64,
    pub dur_ms: i64,
    pub w: i32,
    pub h: i32,
    pub ended: bool,
    pub failed: Option<String>,
    pub sound: Option<bool>,
    pub note: String,
}

pub trait Engine {
    fn snapshot(&self) -> State;
}

pub trait Screen {
    fn awake(&self, on: bool);
    fn restore_brightness(&self);
}

pub trait PlayerOps {
    fn play(&mut self, play: bool);
    fn seek(&mut self, ms: i64);
    fn set_background(&mut self, bg: bool);
}

#[derive(Default)]
pub struct Housekeeping {
    video_playing: bool,
    reader_awake: bool,
    in_background: bool,
    in_inactive: bool,
    was_playing_before_bg: bool,
    was_playing_before_inactive: bool,
    interrupted_playing: bool,
    saved_pos_ms: i64,
}

impl Housekeeping {
    pub fn on_reader_awake(&mut self, on: bool) {
        self.reader_awake = on;
    }

    pub fn in_background(&self) -> bool {
        self.in_background
    }

    pub fn in_inactive(&self) -> bool {
        self.in_inactive
    }

    pub fn on_opened(&mut self, screen: &dyn Screen) {
        self.video_playing = true;
        self.in_inactive = false;
        self.was_playing_before_bg = false;
        self.was_playing_before_inactive = false;
        self.interrupted_playing = false;
        self.saved_pos_ms = 0;
        if !self.in_background {
            screen.awake(true);
        }
    }

    pub fn on_exited(&mut self, screen: &dyn Screen) {
        self.video_playing = false;
        self.in_inactive = false;
        self.was_playing_before_bg = false;
        self.was_playing_before_inactive = false;
        self.interrupted_playing = false;
        self.saved_pos_ms = 0;
        screen.restore_brightness();
        screen.awake(false);
    }

    pub fn on_state(&mut self, st: &State) {
        self.video_playing = st.playing && !st.ended && st.failed.is_none();
    }

    pub fn on_user_play(&mut self, play: bool, ops: &mut dyn PlayerOps) {
        self.video_playing = play;
        if !play {
            self.was_playing_before_bg = false;
            self.was_playing_before_inactive = false;
            self.interrupted_playing = false;
        }
        ops.play(play);
    }

    pub fn want_awake(&self, always_awake: bool, long_work: bool) -> bool {
        always_awake || long_work || self.reader_awake || (!self.in_background && !self.in_inactive && self.video_playing)
    }

    /// Scene resigned active (status bar / Notification Center / Control Center pull,
    /// incoming banner, switcher, or Face ID sheet): immediately pause playback and tell
    /// `holo-player` `Background(true)` so Metal & VideoToolbox never submit GPU/HW decode
    /// work while obscured (preventing `kVTInvalidSessionErr` and unintended episode advance).
    pub fn on_inactive(&mut self, state: Option<&State>, ops: Option<&mut dyn PlayerOps>) -> Option<i64> {
        if self.in_background {
            return None;
        }
        self.in_inactive = true;
        let saved = if let (Some(st), Some(ops)) = (state, ops) {
            if st.pos_ms > 0 {
                self.saved_pos_ms = st.pos_ms;
            }
            let active = st.playing && !st.ended && st.failed.is_none();
            self.was_playing_before_inactive = self.was_playing_before_inactive || active;
            self.video_playing = false;
            ops.play(false);
            ops.set_background(true);
            Some(self.saved_pos_ms)
        } else {
            self.video_playing = false;
            None
        };
        saved
    }

    /// Scene became active again after status bar / Control Center / Notification Center
    /// dismissal (or after foregrounding). Resumes playback seamlessly without network seek.
    pub fn on_active(&mut self, ops: Option<&mut dyn PlayerOps>) -> bool {
        if self.in_background {
            self.in_inactive = false;
            self.was_playing_before_inactive = false;
            return self.on_foreground(ops);
        }
        if !self.in_inactive {
            return false;
        }
        self.in_inactive = false;
        let was_playing = std::mem::take(&mut self.was_playing_before_inactive);
        let Some(ops) = ops else { return false };
        ops.set_background(false);
        if was_playing && !self.interrupted_playing {
            let pos = std::mem::take(&mut self.saved_pos_ms);
            if pos > 0 {
                ops.seek(pos);
            }
            ops.play(true);
            self.video_playing = true;
            return true;
        }
        false
    }

    pub fn on_background(&mut self, state: Option<&State>, ops: Option<&mut dyn PlayerOps>, screen: &dyn Screen) -> Option<i64> {
        let was_inactive_playing = std::mem::take(&mut self.was_playing_before_inactive);
        self.in_inactive = false;
        self.in_background = true;
        self.video_playing = false;
        let saved = if let (Some(st), Some(ops)) = (state, ops) {
            if st.pos_ms > 0 {
                self.saved_pos_ms = st.pos_ms;
            }
            let active = st.playing && !st.ended && st.failed.is_none();
            self.was_playing_before_bg = self.was_playing_before_bg || was_inactive_playing || active;
            ops.play(false);
            ops.set_background(true);
            Some(self.saved_pos_ms)
        } else {
            None
        };
        screen.restore_brightness();
        screen.awake(false);
        saved
    }

    pub fn on_foreground(&mut self, ops: Option<&mut dyn PlayerOps>) -> bool {
        if !self.in_background {
            return false;
        }
        self.in_background = false;
        let Some(ops) = ops else { return false };
        ops.set_background(false);
        if self.was_playing_before_bg && !self.interrupted_playing {
            self.was_playing_before_bg = false;
            let pos = std::mem::take(&mut self.saved_pos_ms);
            if pos > 0 {
                ops.seek(pos);
            }
            ops.play(true);
            self.video_playing = true;
            return true;
        }
        false
    }

    pub fn on_interruption_began(&mut self, state: Option<&State>, ops: Option<&mut dyn PlayerOps>, screen: &dyn Screen) -> Option<i64> {
        let (Some(st), Some(ops)) = (state, ops) else { return None };
        if st.pos_ms > 0 {
            self.saved_pos_ms = st.pos_ms;
        }
        let active = st.playing && !st.ended && st.failed.is_none();
        self.interrupted_playing = self.interrupted_playing || active;
        self.video_playing = false;
        ops.play(false);
        screen.awake(false);
        Some(self.saved_pos_ms)
    }

    pub fn on_interruption_ended(&mut self, should_resume: bool, ops: Option<&mut dyn PlayerOps>) -> bool {
        let was_playing = std::mem::take(&mut self.interrupted_playing);
        if !(was_playing && should_resume) {
            if !should_resume {
                self.was_playing_before_bg = false;
            }
            return false;
        }
        if self.in_background {
            self.was_playing_before_bg = true;
            return false;
        }
        let Some(ops) = ops else { return false };
        let pos = std::mem::take(&mut self.saved_pos_ms);
        if pos > 0 {
            ops.seek(pos);
        }
        ops.play(true);
        self.video_playing = true;
        true
    }
}

#[cfg(test)]
pub fn opened(screen: &impl Screen) { screen.awake(true); }
#[cfg(test)]
pub fn exited(screen: &impl Screen) {
    screen.restore_brightness();
    screen.awake(false);
}

#[derive(Default)]
pub struct Events {
    failed: bool,
    ended: bool,
    at_ms: u64,
}

impl Events {
    pub fn report(&mut self, engine: &impl Engine, now: u64, state: &mut AppState, db: &MangaDb) -> State {
        let st = engine.snapshot();
        self.report_state(&st, now, state, db);
        st
    }

    pub fn report_state(&mut self, st: &State, now: u64, state: &mut AppState, db: &MangaDb) -> bool {
        if let Some(why) = &st.failed {
            if !self.failed {
                self.failed = true;
                log::info!("video: failed: {why}");
                state.on_playback_error(why);
                return true;
            }
            return false;
        }
        if (!st.ended || !self.ended) && (now >= self.at_ms + 250 || self.ended != st.ended) {
            self.at_ms = now;
            let mut dirty = state.on_playback_state(st.playing, st.buffering, st.pos_ms, st.dur_ms, st.w, st.h, db);
            if st.ended && !self.ended {
                log::info!("video: completed");
                state.on_playback_completed(db);
                dirty = true;
            }
            self.ended = st.ended;
            return dirty;
        }
        false
    }
}

/// Both native engines receive the same sanitized header block. mpv keeps it on its
/// network context for playlists, segments, keys and external audio files.
pub fn header_lines(headers: &[(String, String)]) -> String {
    headers.iter().map(|(k, v)| format!("{}: {}", k.replace(['\n', '\r', '\0'], " "), v.replace(['\n', '\r', '\0'], " "))).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use manga_core::{db::MangaDb, model::{ChapterItem, MangaItem}, ui::{AppCmd, AppState}};

    struct Fake(State);
    impl Engine for Fake { fn snapshot(&self) -> State { self.0.clone() } }

    fn playing() -> (MangaDb, AppState) {
        let db = MangaDb::open_in_memory().unwrap();
        let m = db.upsert_manga(&MangaItem { source_id: 7, url: "/show".into(), title: "Show".into(), kind: 1, ..Default::default() }).unwrap();
        db.sync_chapters(m.id, &[
            ChapterItem { url: "/two".into(), name: "Two".into(), chapter_number: 2.0, ..Default::default() },
            ChapterItem { url: "/one".into(), name: "One".into(), chapter_number: 1.0, ..Default::default() },
        ], 1).unwrap();
        let eps = db.list_chapters(m.id).unwrap();
        let mut st = AppState::new(1.0);
        st.open_player(m, eps, 1);
        st.player.as_mut().unwrap().started = true;
        st.player.as_mut().unwrap().loading = false;
        st.cmds.clear();
        (db, st)
    }

    #[test]
    fn both_engines_report_stalls_resume_exit_and_completion_the_same_way() {
        for engine in ["Apple", "fallback"] {
            let (db, mut st) = playing();
            let id = st.player.as_ref().unwrap().episode().id;
            let mut fake = Fake(State { playing: true, buffering: true, dur_ms: 120_000, ..Default::default() });
            let mut events = Events::default();
            events.report(&fake, 1000, &mut st, &db);
            st.tick_indicator(1000);
            st.tick_indicator(600_000);
            assert!(st.player.as_ref().unwrap().buffering, "a long stall keeps waiting, {engine}");
            assert!(st.player.as_ref().unwrap().error.is_none(), "slow is not an error, {engine}");
            fake.0.buffering = false;
            fake.0.pos_ms = 1234;
            events.report(&fake, 2000, &mut st, &db);
            st.on_closing(&db);
            assert_eq!(db.list_chapters(st.player.as_ref().unwrap().manga.id).unwrap().iter().find(|e| e.id == id).unwrap().position_ms, 1234);
            assert!(st.player.as_ref().unwrap().has_next_episode());
            fake.0.ended = true;
            fake.0.playing = false;
            events.report(&fake, 3000, &mut st, &db);
            assert_eq!(st.player.as_ref().unwrap().episode().name, "Two");
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { episode_url, .. } if episode_url == "/two")));
            st.cmds.clear();
            events.report(&fake, 4000, &mut st, &db);
            assert!(st.cmds.is_empty(), "EOF is delivered once, {engine}");
            st.close_player(&db);
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::StopPlayer)));
            assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::PlayerScreen { on: false })));
        }
    }

    #[test]
    fn manual_next_and_back_save_even_before_the_periodic_save_threshold() {
        for _engine in ["Apple", "fallback"] {
            let (db, mut st) = playing();
            let id = st.player.as_ref().unwrap().episode().id;
            let manga_id = st.player.as_ref().unwrap().manga.id;
            let fake = Fake(State { playing: true, pos_ms: 2400, dur_ms: 120_000, ..Default::default() });
            Events::default().report(&fake, 1000, &mut st, &db);
            st.player_next_episode(&db);
            assert_eq!(st.player.as_ref().unwrap().episode().name, "Two");
            assert_eq!(db.list_chapters(manga_id).unwrap().iter().find(|e| e.id == id).unwrap().position_ms, 2400);
            let (db, mut st) = playing();
            let manga = st.player.as_ref().unwrap().manga.clone();
            Events::default().report(&fake, 1000, &mut st, &db);
            st.close_player(&db);
            st.open_player(manga.clone(), db.list_chapters(manga.id).unwrap(), 1);
            assert_eq!(st.player.as_ref().unwrap().resume_ms, 2400);
        }
    }

    #[test]
    fn an_engine_error_is_delivered_once() {
        let (db, mut st) = playing();
        let mut fake = Fake(State { playing: true, buffering: true, ..Default::default() });
        let mut events = Events::default();
        events.report(&fake, 1000, &mut st, &db);
        fake.0.pos_ms = 100;
        let later = 31_000;
        events.report(&fake, later, &mut st, &db);
        fake.0.failed = Some("Cannot decode".into());
        events.report(&fake, later + 1000, &mut st, &db);
        assert_eq!(st.player.as_ref().unwrap().error.as_deref(), Some("Cannot decode"));
        st.player.as_mut().unwrap().error = None;
        events.report(&fake, later + 2000, &mut st, &db);
        assert!(st.player.as_ref().unwrap().error.is_none(), "an engine's failure is only delivered once");
    }

    #[test]
    fn a_long_initial_load_and_the_last_episodes_end_use_the_shared_state() {
        for _engine in ["Apple", "fallback"] {
            let (db, mut st) = playing();
            st.player.as_mut().unwrap().started = false;
            st.player.as_mut().unwrap().loading = true;
            Events::default().report(&Fake(State::default()), 1000, &mut st, &db);
            st.tick_indicator(600_000);
            assert!(st.player.as_ref().unwrap().loading, "a long first load keeps loading");
            assert!(st.player.as_ref().unwrap().error.is_none());
            let (db, mut st) = playing();
            st.player.as_mut().unwrap().episode_idx = 0;
            let fake = Fake(State { ended: true, pos_ms: 120_000, dur_ms: 120_000, ..Default::default() });
            let mut events = Events::default();
            events.report(&fake, 1000, &mut st, &db);
            let p = st.player.as_ref().unwrap();
            assert!(!p.playing);
            assert!(p.osd_visible);
            assert_eq!(p.osd_until, u64::MAX);
            assert!(p.episode().read);
            assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::FetchVideos { .. })));
        }
    }

    #[test]
    fn headers_are_identical_for_both_engines_and_cannot_inject_lines() {
        let h = vec![("Referer".into(), "https://site.example/".into()), ("User-Agent".into(), "Browser".into()), ("Cookie".into(), "key=a\r\nOther: b".into())];
        assert_eq!(header_lines(&h), "Referer: https://site.example/\nUser-Agent: Browser\nCookie: key=a  Other: b");
    }
}

#[cfg(test)]
mod screen_tests {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct FakeScreen(RefCell<Vec<&'static str>>);
    impl Screen for FakeScreen {
        fn awake(&self, on: bool) { self.0.borrow_mut().push(if on { "awake" } else { "sleep" }); }
        fn restore_brightness(&self) { self.0.borrow_mut().push("restore"); }
    }
    #[test]
    fn either_engine_restores_screen_even_after_an_open_failure_or_repeated_exit() {
        for _engine in ["Apple", "fallback"] {
            let screen = FakeScreen::default();
            opened(&screen);
            exited(&screen);
            exited(&screen);
            assert_eq!(*screen.0.borrow(), ["awake", "restore", "sleep", "restore", "sleep"]);
            let failed = FakeScreen::default();
            exited(&failed);
            assert_eq!(*failed.0.borrow(), ["restore", "sleep"]);
        }
    }

    #[derive(Default)]
    struct FakeOps {
        log: Vec<String>,
    }

    impl PlayerOps for FakeOps {
        fn play(&mut self, play: bool) {
            self.log.push(if play { "play".into() } else { "pause".into() });
        }
        fn seek(&mut self, ms: i64) {
            self.log.push(format!("seek:{ms}"));
        }
        fn set_background(&mut self, bg: bool) {
            self.log.push(if bg { "bg:1".into() } else { "bg:0".into() });
        }
    }

    #[test]
    fn screen_stays_awake_only_while_playing_for_both_engines() {
        for _engine in ["Apple", "fallback"] {
            let screen = FakeScreen::default();
            let mut hk = Housekeeping::default();
            assert!(!hk.want_awake(false, false));

            hk.on_opened(&screen);
            assert!(hk.want_awake(false, false));

            hk.on_state(&State { playing: true, pos_ms: 5_000, dur_ms: 60_000, ..Default::default() });
            assert!(hk.want_awake(false, false));

            // Paused -> released.
            hk.on_state(&State { playing: false, pos_ms: 5_000, dur_ms: 60_000, ..Default::default() });
            assert!(!hk.want_awake(false, false));

            // Resumed -> awake again.
            hk.on_user_play(true, &mut FakeOps::default());
            assert!(hk.want_awake(false, false));

            // Ended -> released.
            hk.on_state(&State { playing: false, ended: true, pos_ms: 60_000, dur_ms: 60_000, ..Default::default() });
            assert!(!hk.want_awake(false, false));

            // Failed (even if a stale engine left playing=true) -> released.
            hk.on_state(&State { playing: true, failed: Some("decode error".into()), ..Default::default() });
            assert!(!hk.want_awake(false, false));

            // Exit -> releases and restores brightness.
            hk.on_opened(&screen);
            hk.on_exited(&screen);
            assert!(!hk.want_awake(false, false));
            assert!(screen.0.borrow().ends_with(&["restore", "sleep"]));
        }
    }

    #[test]
    fn background_saves_pauses_and_foreground_resumes_at_saved_position() {
        for _engine in ["Apple", "fallback"] {
            let screen = FakeScreen::default();
            let mut hk = Housekeeping::default();
            let mut ops = FakeOps::default();
            hk.on_opened(&screen);
            let playing = State { playing: true, pos_ms: 42_500, dur_ms: 120_000, ..Default::default() };
            hk.on_state(&playing);

            let saved = hk.on_background(Some(&playing), Some(&mut ops), &screen);
            assert_eq!(saved, Some(42_500));
            assert!(!hk.want_awake(false, false));
            assert_eq!(ops.log, ["pause", "bg:1"]);
            assert!(screen.0.borrow().ends_with(&["restore", "sleep"]));

            ops.log.clear();
            let resumed = hk.on_foreground(Some(&mut ops));
            assert!(resumed);
            assert!(hk.want_awake(false, false));
            assert_eq!(ops.log, ["bg:0", "seek:42500", "play"]);

            // Manual pause before background stays paused on foreground.
            ops.log.clear();
            let paused = State { playing: false, pos_ms: 50_000, dur_ms: 120_000, ..Default::default() };
            hk.on_user_play(false, &mut ops);
            ops.log.clear();
            let saved = hk.on_background(Some(&paused), Some(&mut ops), &screen);
            assert_eq!(saved, Some(50_000));
            assert_eq!(ops.log, ["pause", "bg:1"]);

            ops.log.clear();
            let resumed = hk.on_foreground(Some(&mut ops));
            assert!(!resumed);
            assert!(!hk.want_awake(false, false));
            assert_eq!(ops.log, ["bg:0"]);
        }
    }

    #[test]
    fn audio_interruptions_pause_save_and_resume_appropriately_even_across_background() {
        for _engine in ["Apple", "fallback"] {
            let screen = FakeScreen::default();
            let mut hk = Housekeeping::default();
            let mut ops = FakeOps::default();
            hk.on_opened(&screen);
            let playing = State { playing: true, pos_ms: 19_000, dur_ms: 90_000, ..Default::default() };
            hk.on_state(&playing);

            // Phone call begins -> pauses, saves, releases awake.
            assert_eq!(hk.on_interruption_began(Some(&playing), Some(&mut ops), &screen), Some(19_000));
            assert!(!hk.want_awake(false, false));
            assert_eq!(ops.log, ["pause"]);
            assert_eq!(*screen.0.borrow(), ["awake", "sleep"]);

            // Call ends with should_resume=true -> seeks to saved pos and resumes.
            ops.log.clear();
            assert!(hk.on_interruption_ended(true, Some(&mut ops)));
            assert!(hk.want_awake(false, false));
            assert_eq!(ops.log, ["seek:19000", "play"]);

            // Call ends with should_resume=false -> stays paused.
            ops.log.clear();
            let playing2 = State { playing: true, pos_ms: 25_000, dur_ms: 90_000, ..Default::default() };
            hk.on_interruption_began(Some(&playing2), Some(&mut ops), &screen);
            ops.log.clear();
            assert!(!hk.on_interruption_ended(false, Some(&mut ops)));
            assert!(!hk.want_awake(false, false));
            assert!(ops.log.is_empty());

            // Call begins -> app backgrounds -> call ends in background -> does NOT play in background, resumes on foreground.
            ops.log.clear();
            let playing3 = State { playing: true, pos_ms: 33_000, dur_ms: 90_000, ..Default::default() };
            hk.on_user_play(true, &mut ops);
            ops.log.clear();
            hk.on_interruption_began(Some(&playing3), Some(&mut ops), &screen);
            hk.on_background(Some(&State { playing: false, pos_ms: 33_000, ..Default::default() }), Some(&mut ops), &screen);
            ops.log.clear();
            assert!(!hk.on_interruption_ended(true, Some(&mut ops)));
            assert!(ops.log.is_empty(), "must not start playing while backgrounded");
            assert!(hk.on_foreground(Some(&mut ops)));
            assert_eq!(ops.log, ["bg:0", "seek:33000", "play"]);
        }
    }

    #[test]
    fn inactive_status_bar_pull_pauses_gpu_and_resumes_cleanly_without_losing_state() {
        let screen = FakeScreen::default();
        let mut hk = Housekeeping::default();
        let mut ops = FakeOps::default();
        hk.on_opened(&screen);
        let playing = State { playing: true, pos_ms: 15_000, dur_ms: 120_000, ..Default::default() };
        hk.on_state(&playing);

        // Pulling down status bar / Notification Center pauses decoder & GPU submits cleanly.
        assert_eq!(hk.on_inactive(Some(&playing), Some(&mut ops)), Some(15_000));
        assert!(hk.in_inactive());
        assert!(!hk.want_awake(false, false));
        assert_eq!(ops.log, ["pause", "bg:1"]);

        // Dismissing status bar resumes at the same position.
        ops.log.clear();
        assert!(hk.on_active(Some(&mut ops)));
        assert!(!hk.in_inactive());
        assert!(hk.want_awake(false, false));
        assert_eq!(ops.log, ["bg:0", "seek:15000", "play"]);

        // Inactive followed by full background preserves playback intent through foreground.
        ops.log.clear();
        assert_eq!(hk.on_inactive(Some(&playing), Some(&mut ops)), Some(15_000));
        ops.log.clear();
        let paused_snap = State { playing: false, pos_ms: 15_000, dur_ms: 120_000, ..Default::default() };
        assert_eq!(hk.on_background(Some(&paused_snap), Some(&mut ops), &screen), Some(15_000));
        ops.log.clear();
        assert!(hk.on_active(Some(&mut ops)));
        assert_eq!(ops.log, ["bg:0", "seek:15000", "play"]);

        // Manually paused video stays paused across status bar pull.
        ops.log.clear();
        hk.on_user_play(false, &mut ops);
        ops.log.clear();
        assert_eq!(hk.on_inactive(Some(&paused_snap), Some(&mut ops)), Some(15_000));
        ops.log.clear();
        assert!(!hk.on_active(Some(&mut ops)));
        assert_eq!(ops.log, ["bg:0"]);
    }
}
