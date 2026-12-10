//! The time step of every glide and spring. It comes from the display's own frame times, not from
//! the moment the program happens to run its step: frames reach the screen evenly, but the
//! program finishes them unevenly (13 ms, then 5 ms, on a screen that refreshes every 8.3 ms), and
//! stepping by that wall time moved a gliding list 1.5 times too far in one frame and 0.6 times in
//! the next.

/// The longest step one frame may take (a long stall must not throw a list across the page).
pub const MAX_DT: f32 = 0.033;
/// The shortest.
pub const MIN_DT: f32 = 0.001;
/// After a pause longer than this the next frame counts as one refresh, not as the whole pause.
const REST_NS: i64 = 100_000_000;

#[derive(Clone, Debug)]
pub struct FrameClock {
    /// One refresh, in seconds (refined from the frames themselves).
    period: f32,
    prev_ns: Option<i64>,
    /// The phase-locked clock used when no frame time exists (a window on a computer).
    virt_ns: Option<i64>,
}

impl Default for FrameClock {
    fn default() -> Self {
        FrameClock { period: 1.0 / 60.0, prev_ns: None, virt_ns: None }
    }
}

impl FrameClock {
    pub fn period(&self) -> f32 {
        self.period
    }

    /// The host knows the screen's rate (the monitor's, or the mode asked for).
    pub fn set_period(&mut self, seconds: f32) {
        if seconds > 0.002 && seconds < 0.1 {
            self.period = seconds;
        }
    }

    fn learn(&mut self, delta: f32) {
        if delta < self.period * 0.6 && delta > 0.002 {
            // A faster screen than thought.
            self.period = delta;
        } else if delta > self.period * 0.8 && delta < self.period * 1.25 {
            self.period += (delta - self.period) * 0.1;
        }
    }

    /// Marks a rest between active animations without forgetting the screen's refresh period,
    /// so the next animation starts with one refresh rather than the idle gap.
    pub fn note_idle(&mut self) {
        self.prev_ns = None;
        self.virt_ns = None;
    }

    /// The step for a frame the display stamped `ns` (nanoseconds, any fixed origin): the
    /// difference to the frame before. A skipped refresh gives two periods, a normal frame one,
    /// the first frame after a rest exactly one.
    pub fn dt_from_frame_time(&mut self, ns: i64) -> f32 {
        let dt = match self.prev_ns {
            Some(p) if ns > p && ns - p < REST_NS => {
                let d = (ns - p) as f32 * 1e-9;
                self.learn(d);
                d
            }
            _ => self.period,
        };
        self.prev_ns = Some(ns);
        dt.clamp(MIN_DT, MAX_DT)
    }

    /// The step when only the wall clock is known (`ns`): whole refreshes, phase-locked. The
    /// frame count comes from a clock that moves a period at a time and is pulled back toward the
    /// real one, so one late frame is not followed by a short one, and the time does not drift.
    pub fn dt_from_wall(&mut self, ns: i64) -> f32 {
        let p_ns = (self.period * 1e9) as i64;
        let dt = match self.virt_ns {
            Some(v) if ns - v < REST_NS && ns >= v - p_ns => {
                let n = (((ns - v) as f64 / p_ns as f64).round() as i64).clamp(1, 4);
                self.virt_ns = Some(v + n * p_ns);
                n as f32 * self.period
            }
            _ => {
                self.virt_ns = Some(ns);
                self.period
            }
        };
        dt.clamp(MIN_DT, MAX_DT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_frame_times_give_the_period_whatever_the_wall_time_did() {
        let mut c = FrameClock::default();
        c.set_period(1.0 / 120.0);
        let p = 8_333_333i64;
        let mut dts = Vec::new();
        for i in 0..40 {
            dts.push(c.dt_from_frame_time(1_000_000_000 + i * p));
        }
        for d in &dts {
            assert!((d - 1.0 / 120.0).abs() < 1e-4, "{d}");
        }
    }

    #[test]
    fn a_skipped_refresh_is_two_periods_and_the_first_frame_after_a_rest_is_one() {
        let mut c = FrameClock::default();
        c.set_period(1.0 / 120.0);
        let p = 8_333_333i64;
        c.dt_from_frame_time(0);
        c.dt_from_frame_time(p);
        let skipped = c.dt_from_frame_time(3 * p);
        assert!((skipped - 2.0 / 120.0).abs() < 2e-4, "{skipped}");
        let after_rest = c.dt_from_frame_time(3 * p + 2_000_000_000);
        assert!((after_rest - 1.0 / 120.0).abs() < 2e-4, "{after_rest}");
    }

    #[test]
    fn the_period_is_learned_from_a_faster_screen() {
        let mut c = FrameClock::default();
        for i in 0..10 {
            c.dt_from_frame_time(i * 6_944_444);
        }
        assert!((c.period() - 1.0 / 144.0).abs() < 3e-4, "{}", c.period());
    }

    #[test]
    fn wall_time_that_alternates_13_and_5_ms_still_steps_one_period_a_frame() {
        let mut c = FrameClock::default();
        c.set_period(0.00833333);
        let mut now = 5_000_000_000i64;
        let mut dts = Vec::new();
        for i in 0..60 {
            now += if i % 2 == 0 { 12_500_000 } else { 4_166_667 };
            dts.push(c.dt_from_wall(now));
        }
        // After the first pair, every step is one period.
        for d in &dts[4..] {
            assert!((d - 0.00833333).abs() < 1e-4, "{dts:?}");
        }
    }

    #[test]
    fn wall_time_does_not_drift_from_the_real_clock() {
        let mut c = FrameClock::default();
        c.set_period(1.0 / 60.0);
        let mut now = 0i64;
        let mut sum = 0.0f32;
        for i in 0..600 {
            now += if i % 3 == 0 { 25_000_000 } else { 12_500_000 };
            sum += c.dt_from_wall(now);
        }
        let real = now as f32 * 1e-9;
        assert!((sum - real).abs() < 0.05 * real, "stepped {sum} s in {real} s");
    }

    #[test]
    fn note_idle_resets_short_pause_without_forgetting_refresh_period() {
        let mut c = FrameClock::default();
        c.set_period(1.0 / 120.0);
        let p = 8_333_333i64;
        c.dt_from_frame_time(1_000_000_000);
        c.dt_from_frame_time(1_000_000_000 + p);
        // Without note_idle, a skipped refresh returns 2 periods.
        let skipped = c.dt_from_frame_time(1_000_000_000 + 3 * p);
        assert!((skipped - 2.0 / 120.0).abs() < 2e-4, "{skipped}");
        // After note_idle, a 50 ms pause (< REST_NS) starts cleanly at 1 period, not 0.033.
        c.note_idle();
        let resumed = c.dt_from_frame_time(1_000_000_000 + 3 * p + 50_000_000);
        assert!((resumed - 1.0 / 120.0).abs() < 2e-4, "{resumed}");
    }
}
