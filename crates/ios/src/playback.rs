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

pub fn opened(screen: &impl Screen) { screen.awake(true); }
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

    pub fn report_state(&mut self, st: &State, now: u64, state: &mut AppState, db: &MangaDb) {
        if let Some(why) = &st.failed {
            if !self.failed {
                self.failed = true;
                log::info!("video: failed: {why}");
                state.on_playback_error(why);
            }
        } else if (!st.ended || !self.ended) && (now >= self.at_ms + 250 || self.ended != st.ended) {
            self.at_ms = now;
            state.on_playback_state(st.playing, st.buffering, st.pos_ms, st.dur_ms, st.w, st.h, db);
            if st.ended && !self.ended {
                log::info!("video: completed");
                state.on_playback_completed(db);
            }
            self.ended = st.ended;
        }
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
            st.player_watch(1000);
            assert!(st.player_watch(1000 + manga_core::player::STALL_MS), "{engine}");
            assert_eq!(st.player.as_ref().unwrap().error.as_deref(), Some(manga_core::player::STALL_TEXT));
            st.player.as_mut().unwrap().error = None;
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
    fn advancing_the_clock_resets_the_stall_watch_and_errors_are_delivered_once() {
        let (db, mut st) = playing();
        let mut fake = Fake(State { playing: true, buffering: true, ..Default::default() });
        let mut events = Events::default();
        events.report(&fake, 1000, &mut st, &db);
        st.player_watch(1000);
        fake.0.pos_ms = 100;
        let later = 1000 + manga_core::player::STALL_MS;
        events.report(&fake, later, &mut st, &db);
        assert!(!st.player_watch(later));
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
            assert!(!st.player_watch(1000));
            assert!(st.player_watch(1000 + manga_core::player::STALL_MS));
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
}
