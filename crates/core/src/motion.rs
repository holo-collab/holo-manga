//! Modern's motion: every moving thing is one spring, stepped by real elapsed time, so the whole
//! app moves the same way (the approved "Subtle" glass mockup's `Spring` and `S` table).
//! Classic has no motion. The hosts keep drawing frames only while `Motion::moving` says so and
//! stop when everything has settled, so an idle app costs nothing.

/// The strength of the glass look the springs were tuned at (0.38 is Subtle).
pub const K: f32 = 0.38;

/// A step is never longer than this; a longer frame is split so the spring stays stable.
const MAX_STEP: f32 = 1.0 / 60.0;

/// `(stiffness, damping at full strength)` of each kind of motion.
pub mod preset {
    pub const MENU: (f32, f32) = (300.0, 25.0);
    pub const PAGE: (f32, f32) = (260.0, 27.0);
    pub const TAB_X: (f32, f32) = (420.0, 30.0);
    pub const MINI: (f32, f32) = (300.0, 28.0);
    pub const PRESS: (f32, f32) = (700.0, 34.0);
    pub const SCALE: (f32, f32) = (520.0, 22.0);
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
        let n = (dt / MAX_STEP).ceil().max(1.0) as u32;
        let h = dt / n as f32;
        let c = self.damping(reduced);
        for _ in 0..n {
            self.v += (-self.k * (self.x - self.to) - c * self.v) * h;
            self.x += self.v * h;
        }
        if (self.x - self.to).abs() < 0.0008 && self.v.abs() < 0.01 {
            self.x = self.to;
            self.v = 0.0;
            return false;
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

/// The springs of the whole app, and the one answer the hosts ask: is anything moving?
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub menu: Spring,
    pub page: Spring,
    pub tab_x: Spring,
    pub mini: Spring,
    /// Press light per control slot (0..1), and the slight growth under a press.
    pub press: Vec<Spring>,
    pub scale: Vec<Spring>,
    /// Plain (no bounce, no morph) when the person or the system asks for less motion.
    pub reduced: bool,
    /// 1.0 normally; testing stretches time (a value of 10 runs ten times slower).
    pub slow: f32,
}

impl Default for Motion {
    fn default() -> Motion {
        Motion {
            menu: Spring::new(0.0, preset::MENU),
            page: Spring::new(0.0, preset::PAGE),
            tab_x: Spring::new(0.0, preset::TAB_X),
            mini: Spring::new(0.0, preset::MINI),
            press: (0..5).map(|_| Spring::new(0.0, preset::PRESS)).collect(),
            scale: (0..5).map(|_| Spring::new(1.0, preset::SCALE)).collect(),
            reduced: false,
            // Testing only: HOLO_SLOWMO=10 runs every motion ten times slower.
            slow: std::env::var("HOLO_SLOWMO").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0),
        }
    }
}

impl Motion {
    fn all(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.menu, &mut self.page, &mut self.tab_x, &mut self.mini].into_iter().chain(self.press.iter_mut()).chain(self.scale.iter_mut())
    }

    /// Steps every spring by `dt` real seconds. Returns whether anything is still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.1) / self.slow.max(0.01);
        let reduced = self.reduced;
        let mut any = false;
        for s in self.all() {
            if s.is_moving() {
                any |= s.step(dt, reduced);
            }
        }
        any
    }

    /// True while any spring has not settled: the hosts keep drawing frames while this is so.
    pub fn moving(&self) -> bool {
        [&self.menu, &self.page, &self.tab_x, &self.mini].into_iter().chain(self.press.iter()).chain(self.scale.iter()).any(Spring::is_moving)
    }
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
                    let a = mockup_step(&mut x, &mut v, 1.0, k, c, 1.0 / 60.0, reduced);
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
}
