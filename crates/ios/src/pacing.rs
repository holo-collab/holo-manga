//! Host timing helpers, also exercised on Linux.

use std::collections::VecDeque;

/// Finger speed over recent *sample* times, rather than event-delivery times.
#[derive(Default)]
pub struct Velocity {
    samples: VecDeque<(u64, f32, f32)>,
}

impl Velocity {
    pub fn clear(&mut self) { self.samples.clear(); }

    pub fn add(&mut self, now: u64, x: f32, y: f32) {
        if self.samples.back().is_some_and(|s| now <= s.0) { return; }
        self.samples.push_back((now, x, y));
        while self.samples.front().is_some_and(|s| now.saturating_sub(s.0) > 100) {
            self.samples.pop_front();
        }
    }

    pub fn get(&self, now: u64) -> (f32, f32) {
        // The speed at the moment of release: a flick speeds up as the finger leaves, so the
        // average over the whole kept stretch comes out too slow and the list travels less
        // than the same flick on Android. Only the last few samples count.
        let Some(b) = self.samples.back() else { return (0.0, 0.0) };
        let Some(a) = self.samples.iter().find(|s| b.0 - s.0 <= 40) else { return (0.0, 0.0) };
        if now.saturating_sub(b.0) > 50 || a.0 == b.0 { return (0.0, 0.0); }
        let seconds = (b.0 - a.0) as f32 / 1000.0;
        ((b.1 - a.1) / seconds, (b.2 - a.2) / seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_opts_into_promotion() {
        let script = include_str!("../../../tools/bundle-ios.sh");
        let plist = script.split("<<PLIST\n").nth(1).unwrap().split("\nPLIST").next().unwrap();
        assert!(plist.contains("<key>CADisableMinimumFrameDurationOnPhone</key><true/>"));
    }

    #[test]
    fn bundle_supports_ipad_universal_and_all_orientations() {
        let script = include_str!("../../../tools/bundle-ios.sh");
        let plist = script.split("<<PLIST\n").nth(1).unwrap().split("\nPLIST").next().unwrap();
        assert!(plist.contains("<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>"));
        assert!(plist.contains("<key>UISupportedInterfaceOrientations~ipad</key>"));
        assert!(plist.contains("UIInterfaceOrientationPortraitUpsideDown"));
    }

    #[test]
    fn batched_samples_have_the_same_velocity_as_individual_delivery() {
        let mut v = Velocity::default();
        // UIKit may deliver all these samples in a single callback.
        for ms in (1000..=1096).step_by(8) { v.add(ms, 0.0, (ms - 1000) as f32 * 2.0); }
        assert!((v.get(1100).1 - 2000.0).abs() < 0.01);
        assert_eq!(v.get(1200), (0.0, 0.0));
        v.clear();
        assert_eq!(v.get(1200), (0.0, 0.0));
    }

    #[test]
    fn a_flick_that_speeds_up_reports_its_release_speed() {
        let mut v = Velocity::default();
        // Slow start, fast end: the last stretch moves three points a millisecond.
        for ms in (1000..=1056).step_by(8) { v.add(ms, 0.0, (ms - 1000) as f32 * 0.5); }
        for ms in (1064..=1096).step_by(8) { v.add(ms, 0.0, 28.0 + (ms - 1056) as f32 * 3.0); }
        let speed = v.get(1100).1;
        assert!(speed > 2900.0, "{speed}");
    }

    #[test]
    fn duplicate_or_old_samples_do_not_change_velocity() {
        let mut v = Velocity::default();
        v.add(1000, 0.0, 0.0);
        v.add(1020, 20.0, 40.0);
        v.add(1020, 100.0, 100.0);
        v.add(1010, 100.0, 100.0);
        assert_eq!(v.get(1020), (1000.0, 2000.0));
    }
}
