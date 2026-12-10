//! Modern's motion: springs stepped by real elapsed time (the approved "Subtle" glass
//! mockup's `Spring` and `S` table), and the tab content's timed dissolve.
//! Classic has no motion. The hosts keep drawing frames only while `Motion::moving` says so and
//! stop when everything has settled, so an idle app costs nothing.

/// The strength of the glass look the springs were tuned at (0.38 is Subtle).
pub const K: f32 = 0.38;

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// The mockup's `sstep`: 0 up to `a`, 1 from `b`, smooth between.
pub fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A step is never longer than this; a longer frame is split so the spring stays stable and
/// follows the same curve at 60 Hz and 120 Hz.
const MAX_STEP: f32 = 1.0 / 240.0;
/// `Motion::advance` steps real-time test spans in 60 Hz frames.
const ADVANCE_STEP: f32 = 1.0 / 60.0;

/// `(stiffness, damping at full strength)` of each kind of motion.
pub mod preset {
    pub const MENU: (f32, f32) = (300.0, 25.0);
    pub const PAGE: (f32, f32) = (260.0, 27.0);
    /// Sheets and dialogs: the menu's spring.
    pub const SHEET: (f32, f32) = MENU;
    /// The message pill: the same stiffness, critically damped so it never bounces.
    pub const TOAST: (f32, f32) = (300.0, 34.641_016);
    /// The reader's and the player's bars: quick and critically damped, so they never bounce.
    pub const HUD: (f32, f32) = (420.0, 40.987_803);
    pub const TAB_X: (f32, f32) = (420.0, 30.0);
    pub const MINI: (f32, f32) = (300.0, 28.0);
    pub const PRESS: (f32, f32) = (700.0, 34.0);
    pub const SCALE: (f32, f32) = (520.0, 22.0);
    /// A mouse's light: quick and never bouncing (the damping is critical).
    pub const HOVER: (f32, f32) = (1000.0, 63.0);
    /// A tab mark swelling into its lens and settling back: critically damped and a little slower
    /// than a mouse's light, so the whole change (size, tint, light edge) goes by a small step a
    /// frame and never overshoots.
    pub const MARK_LIFT: (f32, f32) = (300.0, 34.641_016);
}

/// One value chasing a target: `x` is where it is, `v` how fast it is going, `to` where it heads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
    k: f32,
    c: f32,
}

impl Spring {
    pub fn new(at: f32, (k, c): (f32, f32)) -> Spring {
        Spring { x: at, v: 0.0, to: at, k, c }
    }

    /// The damping in use: the approved (slightly springy) value scaled by the look's strength,
    /// or, with reduced motion, just past critical so nothing bounces.
    pub fn damping(&self, reduced: bool) -> f32 {
        let crit = 2.0 * self.k.sqrt();
        if reduced { crit * 1.05 } else { crit + (self.c - crit) * K }
    }

    /// Moves on by `dt` seconds. Returns whether it is still moving (false once it has settled
    /// on its target). The mockup's own step, repeated for long frames.
    pub fn step(&mut self, dt: f32, reduced: bool) -> bool {
        if dt <= 0.0 {
            return self.is_moving();
        }
        let n = (dt / MAX_STEP - 1e-3).ceil().max(1.0) as u32;
        let h = dt / n as f32;
        let c = self.damping(reduced);
        for _ in 0..n {
            self.v += (-self.k * (self.x - self.to) - c * self.v) * h;
            self.x += self.v * h;
            if (self.x - self.to).abs() < 0.0008 && self.v.abs() < 0.01 {
                self.x = self.to;
                self.v = 0.0;
                return false;
            }
        }
        true
    }

    /// Aims at a new target; it moves on the next steps.
    pub fn go(&mut self, to: f32) {
        self.to = to;
    }

    pub fn is_moving(&self) -> bool {
        self.x != self.to || self.v != 0.0
    }
}

#[cfg(test)]
mod ios_timing_tests {
    use super::*;

    #[test]
    fn iphone_page_and_tab_springs_follow_elapsed_time_at_both_rates() {
        for preset in [preset::PAGE, preset::TAB_X, preset::MENU, preset::SHEET, preset::TOAST, preset::HUD, preset::MINI, preset::PRESS, preset::SCALE, preset::HOVER, preset::MARK_LIFT] {
            for reduced in [false, true] {
                let run = |dt: f32, steps: usize| {
                    let mut spring = Spring::new(0.0, preset);
                    spring.go(1.0);
                    for _ in 0..steps {
                        spring.step(dt, reduced);
                    }
                    (spring.x, spring.v)
                };
                let (a, b) = (run(1.0 / 60.0, 15), run(1.0 / 120.0, 30));
                assert!((a.0 - b.0).abs() < 0.0001 && (a.1 - b.1).abs() < 0.0001, "{preset:?} reduced={reduced}: {a:?} {b:?}");
                let jitter = run(1.0 / 120.0 + 1e-6, 30);
                assert!((a.0 - jitter.0).abs() < 0.001 && (a.1 - jitter.1).abs() < 0.01, "{preset:?} reduced={reduced} jitter: {a:?} {jitter:?}");
            }
        }
    }
}

/// A tab's content dissolves in place, using elapsed time and the same smoothstep as page
/// fades. The incoming page is already visible at the start; loading never waits on motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabEnter {
    elapsed: f32,
}

impl TabEnter {
    pub const DURATION: f32 = 0.25;

    pub fn start(&mut self) { self.elapsed = 0.0; }
    pub fn finish(&mut self) { self.elapsed = Self::DURATION; }
    pub fn is_moving(&self) -> bool { self.elapsed < Self::DURATION }

    fn step(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(Self::DURATION);
        if Self::DURATION - self.elapsed < 1e-6 {
            self.finish();
        }
    }

    pub fn frame(&self) -> PageSlide {
        let q = sstep(0.0, Self::DURATION, self.elapsed);
        PageSlide { old_dx: 0.0, old_a: 1.0 - q, new_dx: 0.0, new_a: lerp(0.5, 1.0, q) }
    }
}

impl Default for TabEnter {
    fn default() -> Self { Self { elapsed: Self::DURATION } }
}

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

// ---- the glass menu growing out of its button ----

/// The glass menu at one moment of its growth: one shape (place, size and corner all move
/// together), thicker as it grows, forming by its bend and tint in the first tenth, its words
/// arriving after 55%. `m` is the menu spring (0 the button, 1 the menu); closing is the same
/// function with the spring heading back. Reduced motion shows the finished menu in place and
/// only fades it. (The mockup's `shapes()`.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuShape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
    /// How far the glass has formed, 0..1 (the shader's `materialise`).
    pub materialise: f32,
    /// 1 to 1.5: bigger glass is thicker.
    pub thickness: f32,
    /// How visible the words are, 0..1.
    pub words: f32,
}

/// The menu's glass is drawn from this `materialise` on (before it, the button is all there is).
pub const MENU_DRAWN_FROM: f32 = 0.15;

pub fn menu_shape(m: f32, reduced: bool, from: [f32; 4], r_from: f32, to: [f32; 4], r_to: f32) -> MenuShape {
    let mm = if reduced { 1.0 } else { m };
    MenuShape {
        x: lerp(from[0], to[0], mm),
        y: lerp(from[1], to[1], mm),
        w: lerp(from[2], to[2], mm),
        h: lerp(from[3], to[3], mm),
        radius: lerp(r_from, r_to, mm.clamp(0.0, 1.0)),
        materialise: if reduced { m.clamp(0.0, 1.0) } else { sstep(0.0, 0.12, m) },
        thickness: 1.0 + 0.5 * m.clamp(0.0, 1.0),
        words: sstep(0.55, 1.0, m),
    }
}

// ---- opening and leaving a page ----

/// Where the two pages are while one is replacing the other (`q` 0 to 1, the spring's place).
/// The mockup's numbers: the page that comes in slides from the right and fades in over the
/// first 60%; the one it covers drifts 28% of the width to the left and fades out between 10%
/// and 90%. Going back plays the same motion the other way. Reduced motion shows the new
/// page immediately.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSlide {
    pub old_dx: f32,
    pub old_a: f32,
    pub new_dx: f32,
    pub new_a: f32,
}

pub fn page_slide(q: f32, back: bool, reduced: bool, w: f32) -> PageSlide {
    let q = q.clamp(0.0, 1.0);
    if reduced {
        return PageSlide { old_dx: 0.0, old_a: 0.0, new_dx: 0.0, new_a: 1.0 };
    }
    // `p` is how far the upper page is in: 0 off to the right, 1 fully in.
    let p = if back { 1.0 - q } else { q };
    let upper = (( 1.0 - p) * w, sstep(0.0, 0.6, p));
    let lower = (-p * w * 0.28, 1.0 - sstep(0.1, 0.9, p));
    if back {
        PageSlide { old_dx: upper.0, old_a: upper.1, new_dx: lower.0, new_a: lower.1 }
    } else {
        PageSlide { old_dx: lower.0, old_a: lower.1, new_dx: upper.0, new_a: upper.1 }
    }
}

// ---- the tab bar ----

/// How far the tab mark stretches while it travels, in dp: with its speed (dp a second), up to
/// 16 at full strength, scaled by the look's strength (about 6 dp). None with reduced motion.
pub fn tab_stretch(speed_dp_per_s: f32, reduced: bool) -> f32 {
    if reduced { 0.0 } else { (speed_dp_per_s.abs() * 0.012).min(16.0) * K }
}

/// What shows of the bar while it shrinks to the current tab (`mn` 0 whole, 1 shrunk).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarParts {
    /// The other tabs' icons.
    pub others: f32,
    /// Every tab's word.
    pub labels: f32,
    /// The shrunk bar's own word.
    pub word: f32,
}

pub fn bar_parts(mn: f32) -> BarParts {
    BarParts { others: 1.0 - sstep(0.0, 0.45, mn), labels: 1.0 - sstep(0.0, 0.5, mn), word: sstep(0.5, 1.0, mn) }
}

/// The bar's box between the whole bar and the shrunk one. Reduced motion has no in-between.
pub fn bar_rect(mn: f32, full: [f32; 4], mini: [f32; 4], reduced: bool) -> [f32; 4] {
    if reduced {
        return if mn > 0.5 { mini } else { full };
    }
    let t = mn.clamp(-0.05, 1.05);
    [lerp(full[0], mini[0], t), lerp(full[1], mini[1], t), lerp(full[2], mini[2], t), lerp(full[3], mini[3], t)]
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
}

thread_local! {
    static FRAME: std::cell::Cell<Frame> = const { std::cell::Cell::new(Frame { reduced: false, page: 0, scroll: 0.0 }) };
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

fn lift_spring(r: (f32, f32, f32, f32), follow: Option<(f32, f32)>, moving: bool, spring: (f32, f32)) -> f32 {
    let f = FRAME.with(|f| f.get());
    if f.reduced {
        return 0.0;
    }
    let held = moving || DOWN.with(|d| d.get()).is_some_and(|(px, py)| px >= r.0 && px <= r.0 + r.2 && py >= r.1 && py <= r.1 + r.3);
    let follow = follow.map(|(x, y)| knob_key(f.page, x, y, f.scroll));
    let target = if held || follow.is_some_and(knob_moving_now) { 1.0 } else { 0.0 };
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (f.page, 0x6c69_6674u32, r.0.round() as i32, (r.1 + f.scroll).round() as i32).hash(&mut h);
        h.finish()
    };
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
                k.push(Lift { key, spring: Spring::new(0.0, spring), held, follow });
                k.len() - 1
            }
        };
        let n = &mut k[i];
        n.held = held;
        n.follow = follow;
        if n.spring.to != target {
            n.spring.go(target);
        }
        n.spring.x.clamp(0.0, 1.0)
    })
}

/// `knob_at`, and whether the knob is still on its way.
pub fn knob_state(x: f32, y: f32, target: f32) -> (f32, bool) {
    let f = FRAME.with(|f| f.get());
    if f.reduced {
        return (target, false);
    }
    let key = knob_key(f.page, x, y, f.scroll);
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
        (n.spring.x, n.spring.is_moving())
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
    let settled: Vec<(u64, bool)> = LIFTS.with(|k| k.borrow().iter().map(|n| (n.key, n.held || n.follow.is_some_and(knob_moving_now))).collect());
    LIFTS.with(|k| {
        for (n, (_, keep)) in k.borrow_mut().iter_mut().zip(settled) {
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

    /// The mockup's `Spring.step`, written out here as it is in the page, as the reference.
    fn mockup_step(x: &mut f32, v: &mut f32, to: f32, k: f32, c0: f32, dt: f32, reduced: bool) -> bool {
        let crit = 2.0 * k.sqrt();
        let c = if reduced { crit * 1.05 } else { crit + (c0 - crit) * 0.38 };
        *v += (-k * (*x - to) - c * *v) * dt;
        *x += *v * dt;
        if (*x - to).abs() < 0.0008 && v.abs() < 0.01 {
            *x = to;
            *v = 0.0;
            return false;
        }
        true
    }

    #[test]
    fn it_matches_the_mockup_step_for_step_on_a_fixed_time_step() {
        for (k, c) in [preset::MENU, preset::PAGE, preset::TAB_X, preset::MINI, preset::PRESS, preset::SCALE] {
            for reduced in [false, true] {
                let mut s = Spring::new(0.0, (k, c));
                s.go(1.0);
                let (mut x, mut v) = (0.0f32, 0.0f32);
                for i in 0..400 {
                    // All hosts use the 1/240 s sub-step so 60 Hz and 120 Hz follow the same curve.
                    let mut a = false;
                    for _ in 0..4 {
                        a = mockup_step(&mut x, &mut v, 1.0, k, c, 1.0 / 240.0, reduced);
                        if !a {
                            break;
                        }
                    }
                    let b = s.step(1.0 / 60.0, reduced);
                    assert_eq!(a, b, "k={k} step {i}");
                    assert!((s.x - x).abs() < 1e-6 && (s.v - v).abs() < 1e-5, "k={k} reduced={reduced} step {i}: {} vs {x}", s.x);
                }
            }
        }
    }

    #[test]
    fn every_spring_settles_on_its_target() {
        for (k, c) in [preset::MENU, preset::PAGE, preset::TAB_X, preset::MINI, preset::PRESS, preset::SCALE] {
            let mut s = Spring::new(0.0, (k, c));
            s.go(1.0);
            let mut frames = 0;
            while s.step(1.0 / 60.0, false) {
                frames += 1;
                assert!(frames < 600, "k={k} never settles");
            }
            assert_eq!(s.x, 1.0);
            assert!(!s.is_moving());
        }
    }

    #[test]
    fn reduced_motion_never_overshoots() {
        for (k, c) in [preset::MENU, preset::PAGE, preset::TAB_X, preset::MINI, preset::PRESS, preset::SCALE] {
            let mut s = Spring::new(0.0, (k, c));
            s.go(1.0);
            while s.step(1.0 / 60.0, true) {
                assert!(s.x <= 1.0 + 1e-4, "k={k}: reduced motion went past its target ({})", s.x);
            }
        }
    }

    #[test]
    fn at_subtle_the_springs_barely_bounce() {
        let mut s = Spring::new(0.0, preset::MENU);
        s.go(1.0);
        let mut peak = 0.0f32;
        while s.step(1.0 / 60.0, false) {
            peak = peak.max(s.x);
        }
        assert!(peak > 0.9 && peak < 1.05, "peak {peak}");
    }

    #[test]
    fn a_long_frame_gives_the_same_answer_as_short_ones() {
        let mut a = Spring::new(0.0, preset::PAGE);
        let mut b = a;
        a.go(1.0);
        b.go(1.0);
        a.step(0.05, false);
        for _ in 0..3 {
            b.step(0.05 / 3.0, false);
        }
        assert!((a.x - b.x).abs() < 0.01, "{} vs {}", a.x, b.x);
    }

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

    // ---- the glass menu growing out of its button (the mockup's `shapes()` menu) ----

    /// The mockup's numbers (from the page's own script, node): the button is 44 by 44 at
    /// (330, 52) with radius 22, the menu 232 by 208 at (142, 52) with radius 26.
    const FROM: [f32; 4] = [330.0, 52.0, 44.0, 44.0];
    const TO: [f32; 4] = [142.0, 52.0, 232.0, 208.0];

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_menu_is_the_button_at_the_start_and_the_menu_at_the_end() {
        let s0 = menu_shape(0.0, false, FROM, 22.0, TO, 26.0);
        assert_eq!([s0.x, s0.y, s0.w, s0.h, s0.radius], [330.0, 52.0, 44.0, 44.0, 22.0]);
        assert_eq!((s0.materialise, s0.thickness, s0.words), (0.0, 1.0, 0.0));
        let s1 = menu_shape(1.0, false, FROM, 22.0, TO, 26.0);
        assert_eq!([s1.x, s1.y, s1.w, s1.h, s1.radius], [142.0, 52.0, 232.0, 208.0, 26.0]);
        assert_eq!((s1.materialise, s1.thickness, s1.words), (1.0, 1.5, 1.0));
    }

    #[test]
    fn the_menu_shape_in_between_matches_the_mockup() {
        let s = menu_shape(0.25, false, FROM, 22.0, TO, 26.0);
        assert!(near(s.x, 283.0) && near(s.y, 52.0) && near(s.w, 91.0) && near(s.h, 85.0) && near(s.radius, 23.0), "{s:?}");
        assert!(near(s.materialise, 1.0) && near(s.thickness, 1.125) && near(s.words, 0.0), "the glass has formed and is thicker, no words yet: {s:?}");
        let s = menu_shape(0.55, false, FROM, 22.0, TO, 26.0);
        assert!(near(s.x, 226.6) && near(s.w, 147.4) && near(s.h, 134.2) && near(s.radius, 24.2), "{s:?}");
        assert!(near(s.thickness, 1.275) && near(s.words, 0.0), "words start after 55%: {s:?}");
        assert!(menu_shape(0.8, false, FROM, 22.0, TO, 26.0).words > 0.5);
    }

    #[test]
    fn the_glass_forms_in_the_first_tenth_by_its_bend_and_tint() {
        let m = |p| menu_shape(p, false, FROM, 22.0, TO, 26.0).materialise;
        assert_eq!(m(0.0), 0.0);
        assert!(m(0.06) > 0.4 && m(0.06) < 0.6, "{}", m(0.06));
        assert_eq!(m(0.12), 1.0);
    }

    #[test]
    fn reduced_motion_shows_the_menu_in_place_and_fades_it() {
        for (p, a) in [(0.0, 0.0), (0.25, 0.25), (0.55, 0.55), (1.0, 1.0)] {
            let s = menu_shape(p, true, FROM, 22.0, TO, 26.0);
            assert_eq!([s.x, s.y, s.w, s.h, s.radius], [142.0, 52.0, 232.0, 208.0, 26.0], "no morph at {p}");
            assert!(near(s.materialise, a), "a plain fade at {p}: {s:?}");
        }
    }

    #[test]
    fn closing_runs_the_same_shapes_backwards() {
        // The spring just heads for 0 instead of 1: the shape is a function of the spring only.
        let mut s = Spring::new(1.0, preset::MENU);
        s.go(0.0);
        let mut last = menu_shape(s.x, false, FROM, 22.0, TO, 26.0).w;
        while s.step(1.0 / 60.0, false) {
            last = menu_shape(s.x, false, FROM, 22.0, TO, 26.0).w;
        }
        assert!(near(last, 44.0) || last < 60.0);
        assert_eq!(menu_shape(s.x, false, FROM, 22.0, TO, 26.0).w, 44.0);
    }

    // ---- the tab bar ----

    #[test]
    fn the_tab_mark_stretches_with_speed_up_to_six_dp_and_not_at_all_when_reduced() {
        assert_eq!(tab_stretch(0.0, false), 0.0);
        assert!(tab_stretch(400.0, false) > 1.0 && tab_stretch(400.0, false) < 6.2);
        assert!((tab_stretch(100000.0, false) - 6.08).abs() < 0.01, "the cap is 16 x 0.38");
        assert_eq!(tab_stretch(-400.0, false), tab_stretch(400.0, false));
        assert_eq!(tab_stretch(400.0, true), 0.0);
    }

    #[test]
    fn the_bar_shrink_fades_the_other_tabs_first_and_brings_the_word_in_last() {
        let p = bar_parts(0.0);
        assert_eq!((p.others, p.labels, p.word), (1.0, 1.0, 0.0));
        let p = bar_parts(0.25);
        assert!(near(p.others, 0.417) && near(p.labels, 0.5) && near(p.word, 0.0), "{p:?}");
        let p = bar_parts(0.5);
        assert!(near(p.others, 0.0) && near(p.labels, 0.0) && near(p.word, 0.0));
        let p = bar_parts(1.0);
        assert_eq!((p.others, p.labels, p.word), (0.0, 0.0, 1.0));
    }

    #[test]
    fn the_bar_rectangle_goes_from_the_whole_bar_to_the_small_one() {
        let full = [20.0, 696.0, 350.0, 62.0];
        let mini = [20.0, 702.0, 62.0, 50.0];
        assert_eq!(bar_rect(0.0, full, mini, false), full);
        assert_eq!(bar_rect(1.0, full, mini, false), mini);
        let m = bar_rect(0.25, full, mini, false);
        assert!(near(m[0], 20.0) && near(m[1], 697.5) && near(m[2], 278.0) && near(m[3], 59.0), "{m:?}");
        // Reduced: no morph, it is simply one or the other.
        assert_eq!(bar_rect(0.25, full, mini, true), full);
        assert_eq!(bar_rect(0.75, full, mini, true), mini);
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
