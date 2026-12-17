//! Activity indicators, pull-to-refresh ring, and progress bars (delegated to `holo-glass`).

pub(crate) use holo_glass::bars::{draw_activity, draw_bar, draw_pull_ring};
#[cfg(test)]
pub(crate) use holo_glass::bars::{head_step, ink, spoke_alpha, SPOKES};

pub(crate) const SMALL_DP: f32 = 14.0;
pub(crate) const REGULAR_DP: f32 = 20.0;
pub(crate) const LARGE_DP: f32 = manga_core::ui::glass_parts::SPINNER_LARGE_DP;

pub(crate) const BAR_DP: f32 = 4.0;
pub(crate) const CLASSIC_BAR_DP: f32 = 3.0;
