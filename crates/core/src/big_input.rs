//! Big-screen mode: reading controller buttons and timing their repeats.
#![allow(dead_code)]

use super::*;

/// What a controller event turns into after the timing rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadAction {
    Press(PadButton),
    ToggleMode,
    Pan(f32, f32),
}

/// A direction held on a stick first acts beyond this, and lets go below `STICK_OFF`.
const STICK_ON: f32 = 0.5;
const STICK_OFF: f32 = 0.35;
/// The right stick reads as zero inside this.
const PAN_DEAD: f32 = 0.15;
/// A held direction acts again after this, then at the second pace.
const REPEAT_FIRST_MS: u64 = 330;
const REPEAT_EVERY_MS: u64 = 100;
/// Menu and View held together for this long switch the mode.
const COMBO_MS: u64 = 1000;

/// Turns raw controller events into actions: which controllers hold a button (two pads
/// pressing the same one count once), the left stick as directions with a dead band, the
/// right stick's pan, held-direction repeats, and the Menu and View hold. It never reads a
/// clock itself: every call is given the time.
#[derive(Clone, Debug, Default)]
pub struct InputTimer {
    /// How many controllers hold each button now.
    held: Vec<(PadButton, u32)>,
    /// Each controller's left and right stick.
    left: Vec<(u32, f32, f32)>,
    right: Vec<(u32, f32, f32)>,
    /// The direction the left stick holds now.
    stick_dir: Option<Dir>,
    pan: (f32, f32),
    /// The direction that repeats, and when it next acts.
    repeat: Option<(Dir, u64)>,
    /// Menu is down and View was pressed during the hold (so its release does nothing).
    menu_spoiled: bool,
    /// When Menu and View were both down; cleared once the switch has fired.
    combo_since: Option<u64>,
    /// When `trace` is set, the actions acted on are kept here for the host to log.
    pub trace: bool,
    pub seen: Vec<PadAction>,
}

impl InputTimer {
    fn count(&self, b: PadButton) -> u32 {
        self.held.iter().find(|(x, _)| *x == b).map_or(0, |(_, n)| *n)
    }

    fn dir_held(&self, d: Dir) -> bool {
        self.count(PadButton::Pad(d)) > 0 || self.stick_dir == Some(d)
    }

    fn start_repeat(&mut self, d: Dir, now: u64) {
        self.repeat = Some((d, now + REPEAT_FIRST_MS));
    }

    fn check_combo(&mut self, now: u64) {
        let both = self.count(PadButton::Menu) > 0 && self.count(PadButton::View) > 0;
        if both {
            self.menu_spoiled = true;
            if self.combo_since.is_none() {
                self.combo_since = Some(now);
            }
        } else {
            self.combo_since = None;
        }
    }

    pub fn on_event(&mut self, ev: PadEvent, now_ms: u64) -> Vec<PadAction> {
        let mut out = Vec::new();
        match ev {
            PadEvent::Down(b) => {
                let n = self.count(b);
                match self.held.iter_mut().find(|(x, _)| *x == b) {
                    Some((_, c)) => *c += 1,
                    None => self.held.push((b, 1)),
                }
                if n == 0 {
                    match b {
                        PadButton::Menu => {
                            self.menu_spoiled = false;
                            self.check_combo(now_ms);
                        }
                        PadButton::View => self.check_combo(now_ms),
                        PadButton::Pad(d) => {
                            self.start_repeat(d, now_ms);
                            out.push(PadAction::Press(b));
                        }
                        _ => out.push(PadAction::Press(b)),
                    }
                }
            }
            PadEvent::Up(b) => {
                if self.count(b) == 0 {
                    return out;
                }
                if let Some((_, c)) = self.held.iter_mut().find(|(x, _)| *x == b) {
                    *c -= 1;
                }
                if self.count(b) == 0 {
                    self.held.retain(|(_, c)| *c > 0);
                    match b {
                        PadButton::Menu => {
                            if !self.menu_spoiled {
                                out.push(PadAction::Press(PadButton::Menu));
                            }
                            self.check_combo(now_ms);
                        }
                        PadButton::View => self.check_combo(now_ms),
                        PadButton::Pad(d) => {
                            if self.repeat.is_some_and(|(r, _)| r == d) && !self.dir_held(d) {
                                self.repeat = None;
                            }
                        }
                        _ => {}
                    }
                }
            }
            PadEvent::Stick { pad, right, x, y } => {
                let list = if right { &mut self.right } else { &mut self.left };
                match list.iter_mut().find(|(p, _, _)| *p == pad) {
                    Some(e) => *e = (pad, x, y),
                    None => list.push((pad, x, y)),
                }
                if right {
                    let (x, y) = strongest(&self.right);
                    let pan = if x.hypot(y) < PAN_DEAD { (0.0, 0.0) } else { (x, y) };
                    if pan != self.pan {
                        self.pan = pan;
                        out.push(PadAction::Pan(pan.0, pan.1));
                    }
                } else {
                    let (x, y) = strongest(&self.left);
                    let mag = x.abs().max(y.abs());
                    let toward = if x.abs() >= y.abs() {
                        if x > 0.0 { Dir::Right } else { Dir::Left }
                    } else if y > 0.0 {
                        Dir::Up
                    } else {
                        Dir::Down
                    };
                    let next = if mag < STICK_OFF {
                        None
                    } else if mag > STICK_ON && self.stick_dir != Some(toward) {
                        Some(toward)
                    } else {
                        self.stick_dir
                    };
                    if next != self.stick_dir {
                        let old = self.stick_dir;
                        self.stick_dir = next;
                        match next {
                            Some(d) => {
                                self.start_repeat(d, now_ms);
                                out.push(PadAction::Press(PadButton::Pad(d)));
                            }
                            None => {
                                if let Some(o) = old
                                    && self.repeat.is_some_and(|(r, _)| r == o)
                                    && !self.dir_held(o)
                                {
                                    self.repeat = None;
                                }
                            }
                        }
                    }
                }
            }
            PadEvent::ReleaseAll => {
                let had_pan = self.pan != (0.0, 0.0);
                *self = InputTimer { trace: self.trace, seen: std::mem::take(&mut self.seen), ..InputTimer::default() };
                if had_pan {
                    out.push(PadAction::Pan(0.0, 0.0));
                }
            }
        }
        out
    }

    /// What is due at `now_ms`: repeats of the held direction, and the mode switch.
    pub fn due(&mut self, now_ms: u64) -> Vec<PadAction> {
        let mut out = Vec::new();
        if let Some(since) = self.combo_since
            && now_ms >= since + COMBO_MS
        {
            self.combo_since = None;
            out.push(PadAction::ToggleMode);
        }
        if let Some((d, mut at)) = self.repeat {
            if !self.dir_held(d) {
                self.repeat = None;
            } else {
                // After a long stall, skip ahead rather than fire a burst.
                let mut fired = 0;
                while at <= now_ms && fired < 3 {
                    out.push(PadAction::Press(PadButton::Pad(d)));
                    at += REPEAT_EVERY_MS;
                    fired += 1;
                }
                if at <= now_ms {
                    at = now_ms + REPEAT_EVERY_MS;
                }
                self.repeat = Some((d, at));
            }
        }
        out
    }

    /// The time something is next due, if anything is held.
    pub fn next_wake(&self) -> Option<u64> {
        let a = self.repeat.map(|(_, at)| at);
        match (a, self.next_combo_wake()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Only the Menu and View hold's time (what still matters with the mode off).
    pub fn next_combo_wake(&self) -> Option<u64> {
        self.combo_since.map(|s| s + COMBO_MS)
    }
}

/// The stick value of the controller pushing hardest.
fn strongest(list: &[(u32, f32, f32)]) -> (f32, f32) {
    list.iter()
        .map(|&(_, x, y)| (x, y))
        .max_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
        .unwrap_or((0.0, 0.0))
}

impl AppState {
    /// A controller event. With the mode off only the Menu and View hold acts (and the
    /// first controller press of a first start, which turns the mode on); with it on, a
    /// press goes to the page. Returns whether the screen needs drawing.
    pub fn big_input(&mut self, ev: PadEvent, now_ms: u64, db: &MangaDb) -> bool {
        // The first-run reader guide names the button in use: a change of hands redraws it.
        let mut changed_hands = false;
        if matches!(ev, PadEvent::Down(_)) {
            changed_hands = self.big.last_input != BigInput::Pad && self.reader.as_ref().is_some_and(|r| r.hint);
            self.big.last_input = BigInput::Pad;
        }
        let actions = self.big.input.on_event(ev, now_ms);
        let mut dirty = self.big_apply(actions, now_ms, db) | changed_hands;
        if matches!(ev, PadEvent::Down(_)) && !self.big.on {
            dirty |= self.big_note_input(true, db);
        }
        dirty
    }

    /// Repeats and the hold that are due now.
    pub fn big_input_tick(&mut self, now_ms: u64, db: &MangaDb) -> bool {
        let actions = self.big.input.due(now_ms);
        self.big_apply(actions, now_ms, db)
    }

    /// When `big_input_tick` next has something to do. With the mode off only the hold.
    pub fn big_input_wake(&self) -> Option<u64> {
        if self.big.on { self.big.input.next_wake() } else { self.big.input.next_combo_wake() }
    }

    fn big_apply(&mut self, actions: Vec<PadAction>, now_ms: u64, db: &MangaDb) -> bool {
        let mut dirty = false;
        for a in actions {
            if self.big.input.trace {
                self.big.input.seen.push(a);
            }
            match a {
                PadAction::ToggleMode => {
                    let to = !self.big.on;
                    self.set_big_screen(to, true, db);
                    dirty = true;
                }
                PadAction::Press(b) if self.big.on => dirty |= self.big_press(b, now_ms, db),
                PadAction::Pan(x, y) if self.big.on => {
                    if self.big.pan != (x, y) {
                        self.big.pan = (x, y);
                        dirty = true;
                    }
                }
                _ => {}
            }
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PadAction::*;
    use PadButton as B;

    fn r() -> PadButton {
        B::Pad(Dir::Right)
    }
    fn stick(t: &mut InputTimer, pad: u32, x: f32, y: f32, at: u64) -> Vec<PadAction> {
        t.on_event(PadEvent::Stick { pad, right: false, x, y }, at)
    }

    #[test]
    fn a_direction_repeats_after_a_third_of_a_second_then_ten_a_second() {
        let mut t = InputTimer::default();
        assert_eq!(t.on_event(PadEvent::Down(r()), 0), vec![Press(r())]);
        assert_eq!(t.next_wake(), Some(330));
        assert!(t.due(329).is_empty());
        assert_eq!(t.due(330), vec![Press(r())]);
        assert_eq!(t.due(430), vec![Press(r())]);
        assert_eq!(t.due(530), vec![Press(r())]);
        assert!(t.on_event(PadEvent::Up(r()), 600).is_empty());
        assert!(t.due(700).is_empty());
        assert_eq!(t.next_wake(), None);
    }

    #[test]
    fn other_buttons_never_repeat() {
        let mut t = InputTimer::default();
        assert_eq!(t.on_event(PadEvent::Down(B::A), 0), vec![Press(B::A)]);
        assert!(t.due(5000).is_empty());
        assert_eq!(t.next_wake(), None);
    }

    #[test]
    fn small_stick_moves_do_nothing() {
        let mut t = InputTimer::default();
        assert!(stick(&mut t, 0, 0.4, 0.0, 0).is_empty());
        assert_eq!(stick(&mut t, 0, 0.6, 0.0, 10), vec![Press(r())]);
        assert!(stick(&mut t, 0, 0.4, 0.0, 20).is_empty());
        assert!(t.next_wake().is_some(), "still held at 0.4");
        assert!(stick(&mut t, 0, 0.3, 0.0, 30).is_empty());
        assert_eq!(t.next_wake(), None, "released below 0.35");
        assert!(t.due(1000).is_empty());
    }

    #[test]
    fn the_stick_picks_its_stronger_axis() {
        let mut t = InputTimer::default();
        assert_eq!(stick(&mut t, 0, 0.7, 0.8, 0), vec![Press(B::Pad(Dir::Up))]);
        let mut t = InputTimer::default();
        assert_eq!(stick(&mut t, 0, -0.2, -0.9, 0), vec![Press(B::Pad(Dir::Down))]);
    }

    #[test]
    fn menu_alone_opens_on_release_and_menu_with_view_toggles_after_a_second() {
        let mut t = InputTimer::default();
        assert!(t.on_event(PadEvent::Down(B::Menu), 0).is_empty());
        assert_eq!(t.on_event(PadEvent::Up(B::Menu), 200), vec![Press(B::Menu)]);
        // View alone does nothing.
        assert!(t.on_event(PadEvent::Down(B::View), 300).is_empty());
        assert!(t.on_event(PadEvent::Up(B::View), 400).is_empty());
        // Both held: toggle once at one second, and Menu's release then adds no press.
        assert!(t.on_event(PadEvent::Down(B::Menu), 1000).is_empty());
        assert!(t.on_event(PadEvent::Down(B::View), 1100).is_empty());
        assert_eq!(t.next_wake(), Some(2100));
        assert!(t.due(2099).is_empty());
        assert_eq!(t.due(2100), vec![ToggleMode]);
        assert!(t.due(3000).is_empty(), "once");
        assert!(t.on_event(PadEvent::Up(B::Menu), 3100).is_empty());
        assert!(t.on_event(PadEvent::Up(B::View), 3100).is_empty());
        assert_eq!(t.next_wake(), None);
    }

    #[test]
    fn letting_go_of_the_combo_early_does_nothing() {
        let mut t = InputTimer::default();
        t.on_event(PadEvent::Down(B::Menu), 0);
        t.on_event(PadEvent::Down(B::View), 10);
        assert!(t.on_event(PadEvent::Up(B::View), 500).is_empty());
        assert!(t.on_event(PadEvent::Up(B::Menu), 600).is_empty(), "View was pressed in the hold");
        assert!(t.due(5000).is_empty());
        assert_eq!(t.next_wake(), None);
    }

    #[test]
    fn two_pads_pressing_together_act_once() {
        let mut t = InputTimer::default();
        assert_eq!(t.on_event(PadEvent::Down(B::A), 0), vec![Press(B::A)]);
        assert!(t.on_event(PadEvent::Down(B::A), 5).is_empty());
        assert!(t.on_event(PadEvent::Up(B::A), 50).is_empty());
        assert!(t.on_event(PadEvent::Up(B::A), 60).is_empty());
        assert_eq!(t.on_event(PadEvent::Down(B::A), 100), vec![Press(B::A)], "pressable again once both let go");
    }

    #[test]
    fn two_pads_sticks_use_the_stronger() {
        let mut t = InputTimer::default();
        assert!(stick(&mut t, 0, 0.0, 0.0, 0).is_empty());
        assert_eq!(stick(&mut t, 1, 0.8, 0.0, 10), vec![Press(r())]);
        // The first pad's rest value does not cancel the second's hold.
        assert!(stick(&mut t, 0, 0.0, 0.0, 20).is_empty());
        assert!(t.next_wake().is_some());
        assert!(stick(&mut t, 1, 0.0, 0.0, 30).is_empty());
        assert_eq!(t.next_wake(), None);
    }

    #[test]
    fn release_all_stops_repeats() {
        let mut t = InputTimer::default();
        t.on_event(PadEvent::Down(r()), 0);
        stick(&mut t, 0, 0.0, 0.9, 5);
        t.on_event(PadEvent::Down(B::Menu), 10);
        t.on_event(PadEvent::ReleaseAll, 100);
        assert!(t.due(10_000).is_empty());
        assert_eq!(t.next_wake(), None);
        assert_eq!(t.on_event(PadEvent::Down(B::A), 200), vec![Press(B::A)], "counts start again");
    }

    #[test]
    fn the_right_stick_sets_the_pan() {
        let mut t = InputTimer::default();
        let rs = |t: &mut InputTimer, x, y| t.on_event(PadEvent::Stick { pad: 0, right: true, x, y }, 0);
        assert_eq!(rs(&mut t, 0.5, 0.0), vec![Pan(0.5, 0.0)]);
        assert_eq!(rs(&mut t, 0.1, 0.0), vec![Pan(0.0, 0.0)]);
        assert!(rs(&mut t, 0.1, 0.05).is_empty(), "still zero: nothing new to say");
        assert_eq!(t.next_wake(), None, "the pan needs no timer");
    }

    fn fresh() -> (MangaDb, AppState) {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.desktop = true;
        st.width = 1280.0;
        st.height = 800.0;
        st.settings.setup_done = true;
        (db, st)
    }

    #[test]
    fn with_the_mode_off_only_the_switch_acts() {
        let (db, mut st) = fresh();
        assert!(!st.big_input(PadEvent::Down(B::A), 0, &db));
        st.big_input(PadEvent::Up(B::A), 10, &db);
        assert!(!st.big_input(PadEvent::Down(r()), 20, &db));
        assert!(st.take_cmds().iter().all(|c| !matches!(c, AppCmd::BigScreen { .. })));
        st.big_input(PadEvent::Up(r()), 30, &db);
        st.big_input(PadEvent::Down(B::Menu), 1000, &db);
        st.big_input(PadEvent::Down(B::View), 1010, &db);
        assert_eq!(st.big_input_wake(), Some(2010), "the combo still needs its wake-up");
        assert!(!st.big_input_tick(2009, &db));
        assert!(st.big_input_tick(2010, &db));
        assert!(st.big_on());
        assert!(st.settings.big_screen && st.settings.big_screen_chosen);
        // And the same hold switches it off again.
        st.big_input(PadEvent::Up(B::Menu), 2100, &db);
        st.big_input(PadEvent::Up(B::View), 2100, &db);
        st.big_input(PadEvent::Down(B::Menu), 3000, &db);
        st.big_input(PadEvent::Down(B::View), 3000, &db);
        assert!(st.big_input_tick(4000, &db));
        assert!(!st.big_on());
    }

    #[test]
    fn with_the_mode_off_repeats_ask_for_no_wake_up() {
        let (db, mut st) = fresh();
        st.big_input(PadEvent::Down(r()), 0, &db);
        assert_eq!(st.big_input_wake(), None);
    }

    #[test]
    fn the_first_press_on_a_first_start_turns_the_mode_on_and_is_not_acted_on() {
        let (db, mut st) = fresh();
        st.big_start_choice(None, false, true, &db);
        assert!(st.big_input(PadEvent::Down(B::A), 0, &db));
        assert!(st.big_on());
        assert!(!st.settings.big_screen_chosen, "not chosen by hand");
    }

    #[test]
    fn with_the_mode_on_presses_reach_the_page_and_repeat() {
        let (db, mut st) = fresh();
        st.set_big_screen(true, true, &db);
        st.take_cmds();
        st.big_input(PadEvent::Down(B::Menu), 0, &db);
        assert!(st.big_input(PadEvent::Up(B::Menu), 50, &db), "Menu opens the side menu");
        assert_eq!(st.big.menu, Some(MenuEntry::Search));
        st.big_input(PadEvent::Down(r()), 100, &db);
        assert_eq!(st.big_input_wake(), Some(430));
    }

    #[test]
    fn the_right_stick_sets_the_pan_on_the_state() {
        let (db, mut st) = fresh();
        st.set_big_screen(true, true, &db);
        st.big_input(PadEvent::Stick { pad: 0, right: true, x: 0.5, y: 0.0 }, 0, &db);
        assert_eq!(st.big.pan, (0.5, 0.0));
        st.big_input(PadEvent::Stick { pad: 0, right: true, x: 0.1, y: 0.0 }, 5, &db);
        assert_eq!(st.big.pan, (0.0, 0.0));
    }
}
