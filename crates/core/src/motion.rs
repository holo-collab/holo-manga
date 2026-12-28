//! Modern's motion: springs stepped by real elapsed time (the approved "Subtle" glass
//! mockup's `Spring` and `S` table), and the tab content's timed dissolve.
//! Classic has no motion. The hosts keep drawing frames only while `Motion::moving` says so and
//! stop when everything has settled, so an idle app costs nothing.

pub use holo_glass::motion::{
    bar_parts, bar_rect, lerp, menu_shape, page_slide, preset, sstep, tab_stretch, BarParts,
    MenuShape, PageSlide, Spring, K, MENU_DRAWN_FROM,
};

/// A mobile tab's content slides horizontally from the side of the tab left behind:
/// `from_right == true` (e.g. More -> Browse) slides incoming content in from the right (+w -> 0)
/// while outgoing content exits left (0 -> -w); `from_right == false` (e.g. Browse -> More)
/// slides incoming content in from the left (-w -> 0) while outgoing exits right (0 -> +w).
/// Driven by elapsed time so 60 Hz and 120 Hz follow the exact same curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabEnter {
    elapsed: f32,
    /// `+1.0`: slide in from right (+dx -> 0); `-1.0`: slide in from left (-dx -> 0).
    dir: f32,
}

impl TabEnter {
    pub const DURATION: f32 = 0.25;

    pub fn start(&mut self, from_right: bool) {
        self.elapsed = 0.0;
        self.dir = if from_right { 1.0 } else { -1.0 };
    }
    pub fn finish(&mut self) { self.elapsed = Self::DURATION; }
    pub fn is_moving(&self) -> bool { self.elapsed < Self::DURATION }

    pub fn step(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(Self::DURATION);
        if Self::DURATION - self.elapsed < 1e-6 {
            self.finish();
        }
    }

    pub fn frame(&self, w: f32) -> PageSlide {
        let t = (self.elapsed / Self::DURATION).clamp(0.0, 1.0);
        let q = 1.0 - (1.0 - t).powi(3);
        PageSlide {
            old_dx: -self.dir * q * w,
            old_a: lerp(1.0, 0.35, t),
            new_dx: self.dir * (1.0 - q) * w,
            new_a: lerp(0.5, 1.0, sstep(0.0, 0.6, t)),
        }
    }
}

impl Default for TabEnter {
    fn default() -> Self { Self { elapsed: Self::DURATION, dir: 1.0 } }
}

/// `Motion::advance` steps real-time test spans in 60 Hz frames.
const ADVANCE_STEP: f32 = 1.0 / 60.0;

/// The app's motion, and the one answer the hosts ask: is anything moving?
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub menu: Spring,
    /// The glass list from a control (a Settings row's value, a held cover): the menu's spring.
    pub pop: Spring,
    /// One list inside a grown panel giving way to another (0 the old, 1 the new).
    pub swap: Spring,
    pub page: Spring,
    pub tab_enter: TabEnter,
    /// A sheet or dialog opening (1) or closing (0), and the message pill.
    pub sheet: Spring,
    pub toast: Spring,
    /// The reader's or the player's bars showing (1) or hidden (0).
    pub bars: Spring,
    /// The "Checking N of M" pill showing (1) or not (0).
    pub lib_pill: Spring,
    pub tab_x: Spring,
    pub mini: Spring,
    /// The inline search's field growing out of its button (1) and back into it (0).
    pub search: Spring,
    /// Picking covers or chapters: the tray and the picking header taking over (1) from the
    /// tab bar and the ordinary header, and handing back (0).
    pub pick: Spring,
    /// Press light per control slot (0..1), and the slight growth under a press.
    pub press: Vec<Spring>,
    pub scale: Vec<Spring>,
    /// The light on the control under a mouse: coming in on the one it is on, going out on the
    /// one it just left (0..1 each).
    pub hover_in: Spring,
    pub hover_out: Spring,
    /// Plain (no bounce, no morph) when the person or the system asks for less motion.
    pub reduced: bool,
    /// Testing only: real time no longer moves anything; `advance` does.
    pub frozen: bool,
    /// 1.0 normally; testing stretches time (a value of 10 runs ten times slower).
    pub slow: f32,
}

impl Default for Motion {
    fn default() -> Motion {
        Motion {
            menu: Spring::new(0.0, preset::MENU),
            pop: Spring::new(0.0, preset::MENU),
            swap: Spring::new(1.0, preset::HOVER),
            page: Spring::new(0.0, preset::PAGE),
            tab_enter: TabEnter::default(),
            sheet: Spring::new(0.0, preset::SHEET),
            toast: Spring::new(0.0, preset::TOAST),
            bars: Spring::new(0.0, preset::HUD),
            lib_pill: Spring::new(0.0, preset::TOAST),
            tab_x: Spring::new(0.0, preset::TAB_X),
            mini: Spring::new(0.0, preset::MINI),
            search: Spring::new(0.0, preset::MENU),
            pick: Spring::new(0.0, preset::MENU),
            hover_in: Spring::new(0.0, preset::HOVER),
            hover_out: Spring::new(0.0, preset::HOVER),
            press: (0..5).map(|_| Spring::new(0.0, preset::PRESS)).collect(),
            scale: (0..5).map(|_| Spring::new(1.0, preset::SCALE)).collect(),
            reduced: false,
            frozen: false,
            // Testing only: HOLO_SLOWMO=10 runs every motion ten times slower (debug builds).
            slow: slowmo_factor(cfg!(debug_assertions), std::env::var("HOLO_SLOWMO").ok().as_deref()),
        }
    }
}

/// How many times slower motions run: 1 always in a release build; in a debug build the
/// number `HOLO_SLOWMO` holds.
pub(crate) fn slowmo_factor(debug: bool, value: Option<&str>) -> f32 {
    if !debug {
        return 1.0;
    }
    value.and_then(|v| v.parse().ok()).unwrap_or(1.0)
}

impl Motion {
    fn all(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.menu, &mut self.pop, &mut self.swap, &mut self.page, &mut self.sheet, &mut self.toast, &mut self.bars, &mut self.lib_pill, &mut self.tab_x, &mut self.mini, &mut self.search, &mut self.pick, &mut self.hover_in, &mut self.hover_out].into_iter().chain(self.press.iter_mut()).chain(self.scale.iter_mut())
    }

    /// Steps every spring by `dt` real seconds. Returns whether anything is still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.frozen {
            return self.moving();
        }
        let dt = dt.clamp(0.0, 0.1) / self.slow.max(0.01);
        self.step_exact(dt)
    }

    /// Steps by exactly `dt` seconds (no stretching, no clamp but the spring's own sub-steps).
    pub fn step_exact(&mut self, dt: f32) -> bool {
        let reduced = self.reduced;
        let mut any = false;
        for s in self.all() {
            if s.is_moving() {
                any |= s.step(dt, reduced);
            }
        }
        self.tab_enter.step(dt);
        any |= self.tab_enter.is_moving();
        any |= step_knobs(dt, reduced);
        any
    }

    /// Testing: moves everything on by `ms` milliseconds of real time, in 60 Hz steps.
    pub fn advance(&mut self, ms: f32) {
        let mut left = ms / 1000.0;
        while left > 1e-6 {
            let h = left.min(ADVANCE_STEP);
            self.step_exact(h);
            left -= h;
        }
    }

    /// True while any motion has not settled: the hosts keep drawing frames while this is so.
    pub fn moving(&self) -> bool {
        [&self.menu, &self.pop, &self.swap, &self.page, &self.sheet, &self.toast, &self.bars, &self.lib_pill, &self.tab_x, &self.mini, &self.search, &self.pick, &self.hover_in, &self.hover_out].into_iter().chain(self.press.iter()).chain(self.scale.iter()).any(Spring::is_moving) || self.tab_enter.is_moving() || knobs_moving()
    }
}


// ---- knobs: switches and the marks of segmented controls ----

/// What the drawing knows about the frame, so a switch can find its own spring without being
/// told who it is: reduced motion, which page, and how far it is scrolled.
#[derive(Clone, Copy)]
struct Frame {
    reduced: bool,
    page: u64,
    scroll: f32,
}

struct Knob {
    key: u64,
    spring: Spring,
}

/// A control's glass lift: it follows the pointer being held on the control and the control's
/// knob or thumb being on its way. The spring itself decides, as it is stepped, when the knob
/// has settled, so a control left alone goes back to plain even if nothing else is drawn.
struct Lift {
    key: u64,
    spring: Spring,
    held: bool,
    follow: Option<u64>,
    seen_gen: u64,
}

thread_local! {
    static FRAME: std::cell::Cell<Frame> = const { std::cell::Cell::new(Frame { reduced: false, page: 0, scroll: 0.0 }) };
    static FRAME_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static KNOBS: std::cell::RefCell<Vec<Knob>> = const { std::cell::RefCell::new(Vec::new()) };
    /// How far each switch and segmented control is lifted into glass (0 plain, 1 glass).
    static LIFTS: std::cell::RefCell<Vec<Lift>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Where the finger or mouse button is down (the page's own positions), if it is.
    static DOWN: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
    /// Modern with Frosted glass on: switches and segmented controls may take on glass.
    static LENS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const MAX_KNOBS: usize = 48;

/// Called at the start of each frame's drawing.
pub fn set_frame(reduced: bool, page: u64, scroll: f32) {
    FRAME.with(|f| f.set(Frame { reduced, page, scroll }));
    FRAME_GEN.with(|g| g.set(g.get().wrapping_add(1)));
}

/// Where a control that has `target` (0 or 1 for a switch, a place for a mark) is now. The
/// control is found by where it sits on the page; the first time it is seen it is already at
/// its target, and when the target changes it slides there with the tab mark's spring.
pub fn knob_at(x: f32, y: f32, target: f32) -> f32 {
    knob_state(x, y, target).0
}

fn knob_key(page: u64, x: f32, y: f32, scroll: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (page, x.round() as i32, (y + scroll).round() as i32).hash(&mut h);
    h.finish()
}

fn knob_moving_now(key: u64) -> bool {
    KNOBS.with(|k| k.borrow().iter().any(|n| n.key == key && n.spring.is_moving()))
}

/// Where the pointer is held down this frame, if it is (set by the drawing each frame).
pub fn set_touch(down: Option<(f32, f32)>) {
    DOWN.with(|d| d.set(down));
}

/// Whether switches and segmented controls may lift into glass (Modern, Frosted glass on).
pub fn set_lens(on: bool) {
    LENS.with(|l| l.set(on));
}

pub fn lens_on() -> bool {
    LENS.with(|l| l.get())
}

/// How far the control in `r` (x, y, w, h) is lifted into glass, 0 to 1: up while the pointer
/// is held on it and while the knob or thumb at `follow` (its position, as given to `knob_at`)
/// is on its way, back down after, with the mouse light's quick spring. Always 0 without the
/// lens or with Reduce motion, and nothing is kept for a control that is at rest.
pub fn lift_at(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>) -> f32 {
    lift_with(r, follow, false)
}

/// `lift_at`, and also up while `moving` (a piece that travels by its own spring, such as the
/// tab bar's mark, tells it so here).
pub fn lift_with(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool) -> f32 {
    if !lens_on() {
        return 0.0;
    }
    lift_free(r, follow, moving)
}

/// `lift_with` for a motion that does not need the lens (a switch's knob swells under a finger
/// and on its way whether Frosted glass is on or not; only what it is made of differs). Still 0
/// with Reduce motion.
pub fn lift_free(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool) -> f32 {
    lift_spring(r, follow, moving, preset::HOVER)
}

/// `lift_with` for a tab mark or a segmented control's thumb: the same lift, on its own gentler
/// spring (`preset::MARK_LIFT`). `follow` is as for `lift_at`.
pub fn lift_mark_follow(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool) -> f32 {
    if !lens_on() {
        return 0.0;
    }
    lift_spring(r, follow, moving, preset::MARK_LIFT)
}

/// `lift_mark_follow` for a mark that is told by its owner when it moves (no follower).
pub fn lift_mark(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    lift_mark_follow(r, None, moving)
}

/// Tactile swell/lift spring for a gliding mark when Frosted glass is off (still 0 with Reduce motion).
pub fn lift_mark_free(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    lift_spring(r, None, moving, preset::MARK_LIFT)
}

/// `lift_mark` for a sticky control whose screen `(x, y)` stays fixed when the page scrolls
/// (e.g., SourceBrowse's `Popular | Latest | Filter` bar), so scrolling or resetting `scroll_y`
/// never resets the lift spring.
pub fn lift_mark_sticky(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    if !lens_on() {
        return 0.0;
    }
    lift_mark_sticky_free(r, moving)
}

/// Tactile swell/lift spring for a sticky gliding mark when Frosted glass is off.
pub fn lift_mark_sticky_free(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    let f = FRAME.with(|f| f.get());
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (f.page, 0x6c69_6674u32, r.0.round() as i32, r.1.round() as i32).hash(&mut h);
        h.finish()
    };
    lift_spring_key(key, r, None, moving, preset::MARK_LIFT)
}

/// Lift state for persistent chrome (bottom floating bar / upright glass rail) that stays fixed
/// across tab switches and page scrolling: keyed globally rather than per `(page, scroll)`.
pub fn lift_nav(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    if !lens_on() {
        return 0.0;
    }
    lift_nav_free(r, moving)
}

/// Tactile swell/lift spring for persistent navbar/rail gliding when Frosted glass is off.
pub fn lift_nav_free(r: (f32, f32, f32, f32), moving: bool) -> f32 {
    lift_spring_key(0x6e61_766c_6966_7401u64, r, None, moving, preset::MARK_LIFT)
}

fn lift_spring(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool, spring: (f32, f32)) -> f32 {
    let f = FRAME.with(|f| f.get());
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (f.page, 0x6c69_6674u32, r.0.round() as i32, (r.1 + f.scroll).round() as i32).hash(&mut h);
        h.finish()
    };
    lift_spring_key(key, r, follow, moving, spring)
}

fn lift_spring_key(key: u64, r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool, spring: (f32, f32)) -> f32 {
    let f = FRAME.with(|f| f.get());
    let frame_gen = FRAME_GEN.with(|g| g.get());
    if f.reduced {
        return 0.0;
    }
    let held = moving || DOWN.with(|d| d.get()).is_some_and(|(px, py)| px >= r.0 && px <= r.0 + r.2 && py >= r.1 && py <= r.1 + r.3);
    let follow = follow.map(|(x, y)| knob_key(f.page, x, y, f.scroll));
    let target = if held || follow.is_some_and(knob_moving_now) { 1.0 } else { 0.0 };
    let wanted = if spring == preset::MARK_LIFT && target > 0.5 { preset::MARK_LIFT_RISE } else { spring };
    LIFTS.with(|k| {
        let mut k = k.borrow_mut();
        let i = match k.iter().position(|n| n.key == key) {
            Some(i) => i,
            None if target == 0.0 => return 0.0,
            None => {
                if k.len() >= MAX_KNOBS {
                    let at = k.iter().position(|n| !n.spring.is_moving()).unwrap_or(0);
                    k.remove(at);
                }
                k.push(Lift { key, spring: Spring::new(0.0, wanted), held, follow, seen_gen: frame_gen });
                k.len() - 1
            }
        };
        let n = &mut k[i];
        n.held = held;
        n.follow = follow;
        n.seen_gen = frame_gen;
        if n.spring.to != target {
            let mut s = Spring::new(n.spring.x, wanted);
            s.v = n.spring.v;
            s.go(target);
            n.spring = s;
        }
        n.spring.x.clamp(0.0, 1.0)
    })
}

/// `knob_at`, and whether the knob is still on its way.
pub fn knob_state(x: f32, y: f32, target: f32) -> (f32, bool) {
    let (pos, _, moving) = knob_motion(x, y, target);
    (pos, moving)
}

/// `knob_state` plus velocity (tabs/slots per second), for horizontal stretch.
pub fn knob_motion(x: f32, y: f32, target: f32) -> (f32, f32, bool) {
    let f = FRAME.with(|f| f.get());
    knob_motion_key(knob_key(f.page, x, y, f.scroll), target, f.reduced)
}

/// `knob_motion` for a sticky control whose screen `(x, y)` stays fixed when the page scrolls.
pub fn knob_motion_sticky(x: f32, y: f32, target: f32) -> (f32, f32, bool) {
    knob_motion_sticky_slots(x, y, 0, target)
}

/// `knob_motion_sticky` keyed by segment count `slots` so switching between a 2-tab and 3-tab
/// sticky control at the same screen rect (e.g. Discover Manga vs Anime) never overshoots or flickers.
pub fn knob_motion_sticky_slots(x: f32, y: f32, slots: usize, target: f32) -> (f32, f32, bool) {
    let f = FRAME.with(|f| f.get());
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (f.page, 0x7374_696bu32, x.round() as i32, y.round() as i32, slots as u32).hash(&mut h);
        h.finish()
    };
    knob_motion_key(key, target, f.reduced)
}

fn knob_motion_key(key: u64, target: f32, reduced: bool) -> (f32, f32, bool) {
    if reduced {
        return (target, 0.0, false);
    }
    KNOBS.with(|k| {
        let mut k = k.borrow_mut();
        let i = match k.iter().position(|n| n.key == key) {
            Some(i) => i,
            None => {
                if k.len() >= MAX_KNOBS {
                    let at = k.iter().position(|n| !n.spring.is_moving()).unwrap_or(0);
                    k.remove(at);
                }
                k.push(Knob { key, spring: Spring::new(target, preset::TAB_X) });
                k.len() - 1
            }
        };
        let n = &mut k[i];
        if n.spring.to != target {
            n.spring.go(target);
        }
        (n.spring.x, n.spring.v, n.spring.is_moving())
    })
}

/// Steps every knob, then every lift (which looks at whether its knob has settled), by `dt`.
/// True while any is still moving.
pub fn step_knobs(dt: f32, reduced: bool) -> bool {
    let mut any = false;
    KNOBS.with(|k| {
        for n in k.borrow_mut().iter_mut() {
            if n.spring.is_moving() {
                any |= n.spring.step(dt, reduced);
            }
        }
    });
    let cur_gen = FRAME_GEN.with(|g| g.get());
    let settled: Vec<(u64, bool)> = LIFTS.with(|k| {
        k.borrow()
            .iter()
            .map(|n| {
                // Any Lift not drawn on the latest frame (e.g. scrolled away or page changed)
                // releases its hold immediately so stale lenses can never stay stuck at 1.0.
                let held_now = n.held && n.seen_gen == cur_gen;
                (n.key, held_now || n.follow.is_some_and(knob_moving_now))
            })
            .collect()
    });
    LIFTS.with(|k| {
        for (n, (_, keep)) in k.borrow_mut().iter_mut().zip(settled) {
            if n.seen_gen != cur_gen {
                n.held = false;
            }
            let target = if keep { 1.0 } else { 0.0 };
            if n.spring.to != target {
                n.spring.go(target);
            }
            if n.spring.is_moving() {
                any |= n.spring.step(dt, reduced);
            }
        }
    });
    any
}

pub fn knobs_moving() -> bool {
    KNOBS.with(|k| k.borrow().iter().any(|n| n.spring.is_moving())) || LIFTS.with(|k| k.borrow().iter().any(|n| n.spring.is_moving()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_turns_false_when_everything_settles() {
        let mut m = Motion::default();
        assert!(!m.moving());
        m.menu.go(1.0);
        m.press[2].go(1.0);
        m.scale[2].go(1.027);
        assert!(m.moving());
        let mut frames = 0;
        while m.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600);
        }
        assert!(!m.moving());
        assert_eq!(m.menu.x, 1.0);
    }

    #[test]
    fn slow_motion_stretches_time() {
        let mut fast = Motion { slow: 1.0, ..Motion::default() };
        let mut slow = Motion { slow: 10.0, ..Motion::default() };
        fast.menu.go(1.0);
        slow.menu.go(1.0);
        for _ in 0..6 {
            fast.step(1.0 / 60.0);
            slow.step(1.0 / 60.0);
        }
        assert!(slow.menu.x < fast.menu.x * 0.3, "{} vs {}", slow.menu.x, fast.menu.x);
    }

    // ---- switches, segmented marks, hover ----

    #[test]
    fn a_knob_is_at_rest_the_first_time_it_is_seen_then_slides_when_its_target_changes() {
        set_frame(false, 7, 0.0);
        assert_eq!(knob_at(10.0, 20.0, 0.0), 0.0);
        assert!(!knobs_moving());
        assert_eq!(knob_at(10.0, 20.0, 1.0), 0.0, "heads for 1, not there yet");
        assert!(knobs_moving());
        let mut mid = 0.0f32;
        for i in 0..200 {
            step_knobs(1.0 / 60.0, false);
            let v = knob_at(10.0, 20.0, 1.0);
            if i == 4 {
                mid = v;
            }
        }
        assert!(mid > 0.05 && mid < 0.95, "partway after 5 steps: {mid}");
        assert_eq!(knob_at(10.0, 20.0, 1.0), 1.0);
        assert!(!knobs_moving());
    }

    #[test]
    fn a_knob_does_not_slide_when_the_page_scrolls_under_it() {
        set_frame(false, 9, 0.0);
        knob_at(10.0, 500.0, 1.0);
        set_frame(false, 9, 100.0);
        assert_eq!(knob_at(10.0, 400.0, 1.0), 1.0, "the same control, 100 up and the page 100 down");
        assert!(!knobs_moving());
    }

    #[test]
    fn with_reduced_motion_a_knob_jumps() {
        set_frame(true, 11, 0.0);
        knob_at(5.0, 5.0, 0.0);
        assert_eq!(knob_at(5.0, 5.0, 1.0), 1.0);
        assert!(!knobs_moving());
    }

    // ---- the glass moment of switches and segmented controls ----

    fn settle(frames: usize) {
        for _ in 0..frames {
            step_knobs(1.0 / 60.0, false);
        }
    }

    const CTL: (f32, f32, f32, f32) = (100.0, 100.0, 150.0, 40.0);

    #[test]
    fn a_control_at_rest_is_not_lifted_and_keeps_nothing_moving() {
        set_frame(false, 21, 0.0);
        set_lens(true);
        set_touch(None);
        assert_eq!(lift_at(CTL, None), 0.0);
        assert!(!knobs_moving());
    }

    #[test]
    fn a_held_control_lifts_into_glass_and_settles_back_after_release() {
        set_frame(false, 22, 0.0);
        set_lens(true);
        set_touch(Some((120.0, 110.0)));
        assert_eq!(lift_at(CTL, None), 0.0, "it has only just gone down");
        assert!(knobs_moving());
        let mut peak = 0.0f32;
        for _ in 0..20 {
            step_knobs(1.0 / 60.0, false);
            peak = peak.max(lift_at(CTL, None));
        }
        assert!(peak > 0.95, "fully lifted within a third of a second: {peak}");
        set_touch(None);
        lift_at(CTL, None);
        settle(40);
        assert_eq!(lift_at(CTL, None), 0.0, "back to plain");
        assert!(!knobs_moving(), "and nothing asks for frames");
    }

    #[test]
    fn a_pointer_elsewhere_does_not_lift_it() {
        set_frame(false, 23, 0.0);
        set_lens(true);
        set_touch(Some((500.0, 500.0)));
        assert_eq!(lift_at(CTL, None), 0.0);
        settle(10);
        assert_eq!(lift_at(CTL, None), 0.0);
        assert!(!knobs_moving());
        set_touch(None);
    }

    #[test]
    fn a_control_stays_lifted_while_its_knob_is_on_the_way_and_drops_when_it_settles_with_no_further_drawing() {
        set_frame(false, 24, 0.0);
        set_lens(true);
        set_touch(Some((120.0, 110.0)));
        knob_at(10.0, 20.0, 0.0);
        lift_at(CTL, Some((10.0, 20.0)));
        settle(3);
        // The tap lets go and flips the switch: the knob heads for the other end.
        set_touch(None);
        knob_at(10.0, 20.0, 1.0);
        lift_at(CTL, Some((10.0, 20.0)));
        settle(10);
        assert!(lift_at(CTL, Some((10.0, 20.0))) > 0.9, "still glass on the way");
        // Nobody draws any more: the stepping alone brings it back to plain, then stops.
        let mut frames = 0;
        while knobs_moving() && frames < 600 {
            step_knobs(1.0 / 60.0, false);
            frames += 1;
        }
        assert!(frames < 600, "it comes to rest");
        assert_eq!(lift_at(CTL, Some((10.0, 20.0))), 0.0, "plain again once it has settled");
    }

    #[test]
    fn reduce_motion_and_a_plain_look_never_lift() {
        set_touch(Some((120.0, 110.0)));
        set_frame(true, 25, 0.0);
        set_lens(true);
        assert_eq!(lift_at(CTL, Some((1.0, 1.0))), 0.0);
        set_frame(false, 26, 0.0);
        set_lens(false);
        assert_eq!(lift_at(CTL, Some((1.0, 1.0))), 0.0);
        assert!(!knobs_moving());
        set_touch(None);
        set_lens(true);
    }

    #[test]
    fn the_hover_light_comes_in_and_goes_out_quickly_without_bouncing() {
        let mut s = Spring::new(0.0, preset::HOVER);
        s.go(1.0);
        let mut frames = 0;
        let mut peak = 0.0f32;
        let mut nearly = None;
        while s.step(1.0 / 60.0, false) {
            frames += 1;
            peak = peak.max(s.x);
            if s.x > 0.95 && nearly.is_none() {
                nearly = Some(frames);
            }
        }
        assert!(nearly.unwrap() <= 10, "lit to 95% within about a sixth of a second: {nearly:?} frames");
        assert!(frames <= 40, "{frames} frames");
        assert!(peak <= 1.0 + 1e-3, "no overshoot: {peak}");
        assert!(s.x == 1.0);
    }

    #[test]
    fn a_frozen_motion_ignores_the_clock_and_advance_moves_it_by_exact_time() {
        let mut m = Motion { frozen: true, slow: 1.0, ..Motion::default() };
        m.menu.go(1.0);
        m.step(0.05);
        assert_eq!(m.menu.x, 0.0, "real time does nothing");
        assert!(m.moving());
        m.advance(100.0);
        let a = m.menu.x;
        assert!(a > 0.05 && a < 1.2, "{a}");
        let mut b = Motion { slow: 1.0, ..Motion::default() };
        b.menu.go(1.0);
        for _ in 0..6 {
            b.step_exact(1.0 / 60.0);
        }
        b.step_exact(0.1 - 6.0 / 60.0);
        assert!((a - b.menu.x).abs() < 0.02, "{a} vs {}", b.menu.x);
    }

    #[test]
    fn a_page_comes_in_from_the_right_while_the_old_one_drifts_left_and_fades() {
        let w = 1000.0;
        let start = page_slide(0.0, false, false, w);
        assert_eq!((start.old_dx, start.old_a, start.new_dx, start.new_a), (0.0, 1.0, w, 0.0));
        let end = page_slide(1.0, false, false, w);
        assert_eq!((end.old_dx, end.old_a, end.new_dx, end.new_a), (-280.0, 0.0, 0.0, 1.0), "the old one has drifted 28% and gone");
        let mid = page_slide(0.5, false, false, w);
        assert!(mid.old_dx < 0.0 && mid.old_dx > -280.0 && mid.new_dx > 0.0 && mid.new_dx < w);
        assert!(mid.old_a > 0.0 && mid.old_a < 1.0 && mid.new_a > 0.0);
    }

    #[test]
    fn going_back_is_the_same_motion_the_other_way() {
        let w = 1000.0;
        for q in [0.0, 0.2, 0.5, 0.8, 1.0] {
            let fwd = page_slide(1.0 - q, false, false, w);
            let back = page_slide(q, true, false, w);
            // On Back the page that leaves is the one that came in, and the one that returns is the old one.
            assert!((back.old_dx - fwd.new_dx).abs() < 1e-3 && (back.old_a - fwd.new_a).abs() < 1e-3);
            assert!((back.new_dx - fwd.old_dx).abs() < 1e-3 && (back.new_a - fwd.old_a).abs() < 1e-3);
        }
    }

    #[test]
    fn reduced_motion_shows_the_new_page_immediately() {
        for back in [false, true] {
            for q in [0.0, 0.4, 1.0] {
                let s = page_slide(q, back, true, 1000.0);
                assert_eq!((s.old_dx, s.new_dx), (0.0, 0.0));
                assert_eq!((s.old_a, s.new_a), (0.0, 1.0));
            }
        }
    }
}

#[cfg(test)]
mod slowmo_tests {
    use super::slowmo_factor;

    #[test]
    fn a_piece_that_travels_by_its_own_spring_lifts_while_it_does_and_settles_after() {
        use crate::motion::{knobs_moving, lift_with, set_frame, set_lens, set_touch, step_knobs};
        set_lens(true);
        set_touch(None);
        set_frame(false, 9100, 0.0);
        let r = (10.0, 10.0, 200.0, 60.0);
        assert_eq!(lift_with(r, None, false), 0.0, "at rest, down");
        let mut up = 0.0;
        for _ in 0..30 {
            step_knobs(1.0 / 60.0, false);
            up = lift_with(r, None, true);
        }
        assert!(up > 0.9, "up while it travels: {up}");
        for _ in 0..90 {
            step_knobs(1.0 / 60.0, false);
            lift_with(r, None, false);
        }
        step_knobs(1.0 / 60.0, false);
        assert!(lift_with(r, None, false) < 0.01, "back down after");
        assert!(!knobs_moving());
    }

    #[test]
    fn a_marks_lift_rises_and_falls_by_small_steps_and_never_overshoots() {
        use crate::motion::{knobs_moving, lift_mark, set_frame, set_lens, set_touch, step_knobs};
        set_lens(true);
        set_touch(None);
        set_frame(false, 9200, 0.0);
        let r = (10.0, 10.0, 200.0, 60.0);
        let mut up = vec![0.0];
        for _ in 0..90 {
            step_knobs(1.0 / 60.0, false);
            up.push(lift_mark(r, true));
        }
        let mut down = vec![*up.last().unwrap()];
        for _ in 0..180 {
            step_knobs(1.0 / 60.0, false);
            down.push(lift_mark(r, false));
        }
        assert!(up.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.14), "up in small steps: {up:?}");
        assert!(down.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 0.14), "down in small steps: {down:?}");
        assert!(up.iter().chain(&down).all(|l| (0.0..=1.0).contains(l)), "never past either end");
        assert!(*up.last().unwrap() > 0.99 && *down.last().unwrap() == 0.0);
        step_knobs(1.0 / 60.0, false);
        assert!(!knobs_moving(), "and at rest nothing steps");
        set_frame(true, 9201, 0.0);
        assert_eq!(lift_mark(r, true), 0.0, "Reduce motion: no lift");
    }

    #[test]
    fn slow_motion_is_for_debug_builds_only() {
        assert_eq!(slowmo_factor(true, Some("10")), 10.0);
        assert_eq!(slowmo_factor(true, None), 1.0);
        assert_eq!(slowmo_factor(true, Some("fast")), 1.0);
        assert_eq!(slowmo_factor(false, Some("10")), 1.0, "a release build ignores the switch");
    }
}
