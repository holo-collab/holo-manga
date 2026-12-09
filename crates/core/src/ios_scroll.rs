//! iPhone scroll physics. Other hosts keep their existing tuning.

/// UIKit's normal deceleration retains 0.998 of velocity per millisecond.
/// Integrate the exponential exactly so distance does not depend on refresh rate.
pub(crate) fn glide(velocity: f32, dt: f32) -> (f32, f32) {
    let decay = -1000.0 * 0.998_f32.ln();
    let lost = -(-decay * dt).exp_m1();
    (velocity * lost / decay, velocity * (1.0 - lost))
}

/// The familiar bounded, progressively stiffer iPhone edge resistance.
pub(crate) fn rubber_band(distance: f32, extent: f32) -> f32 {
    let extent = extent.max(1.0);
    let scaled = distance.max(0.0) * 0.55;
    extent * scaled / (extent + scaled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_deceleration_is_elapsed_time_based() {
        let run = |hz: u32| {
            let (mut distance, mut velocity) = (0.0, 3000.0);
            for _ in 0..hz {
                let (dx, v) = glide(velocity, 1.0 / hz as f32);
                distance += dx;
                velocity = v;
            }
            (distance, velocity)
        };
        let (a, b) = (run(60), run(120));
        assert!((a.0 - b.0).abs() < 0.01, "{a:?} {b:?}");
        assert!((a.1 - 3000.0 * 0.998_f32.powi(1000)).abs() < 0.1);
        assert!((a.1 - b.1).abs() < 0.01);
    }

    #[test]
    fn deceleration_preserves_direction_and_a_skipped_refresh_matches_two_steps() {
        for v in [-4000.0, 0.0, 4000.0] {
            let (x, end) = glide(v, 1.0 / 60.0);
            let (x1, v1) = glide(v, 1.0 / 120.0);
            let (x2, v2) = glide(v1, 1.0 / 120.0);
            assert!((x - x1 - x2).abs() < 0.001);
            assert!((end - v2).abs() < 0.001);
            assert!(end.abs() <= v.abs());
            assert!(x * v >= 0.0);
        }
    }

    #[test]
    fn rubber_band_starts_responsive_and_progressively_resists() {
        assert_eq!(rubber_band(0.0, 800.0), 0.0);
        let a = rubber_band(100.0, 800.0);
        let b = rubber_band(200.0, 800.0);
        assert!(a > 40.0 && a < 55.0);
        assert!(b - a < a);
        assert!(rubber_band(1e6, 800.0) < 800.0);
    }
}
