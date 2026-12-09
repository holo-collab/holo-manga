//! iPhone scroll physics. Other hosts keep their existing tuning.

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
    fn rubber_band_starts_responsive_and_progressively_resists() {
        assert_eq!(rubber_band(0.0, 800.0), 0.0);
        let a = rubber_band(100.0, 800.0);
        let b = rubber_band(200.0, 800.0);
        assert!(a > 40.0 && a < 55.0);
        assert!(b - a < a);
        assert!(rubber_band(1e6, 800.0) < 800.0);
    }
}
