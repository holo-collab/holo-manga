//! Interface size: one number that scales every part of the screen together.

use super::*;

/// The choices, in the order a tap steps through them. 0 means Automatic.
pub const UI_SCALES: [f32; 5] = [0.0, 0.9, 1.0, 1.15, 1.3];
/// Limits on how far Automatic follows the phone's text size, so screens still fit.
pub const UI_SCALE_MIN: f32 = 0.85;
pub const UI_SCALE_MAX: f32 = 1.3;

pub fn ui_scale_label(v: f32) -> &'static str {
    match UI_SCALES.iter().position(|s| (s - v).abs() < 0.01).unwrap_or(0) {
        1 => "Small",
        2 => "Normal",
        3 => "Large",
        4 => "Larger",
        _ => "Automatic",
    }
}

impl AppState {
    pub fn ui_scale_factor(&self) -> f32 {
        if self.settings.ui_scale > 0.0 {
            self.settings.ui_scale
        } else {
            self.system_text_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
        }
    }

    pub fn apply_ui_scale(&mut self) {
        // Big-screen mode: the size comes from the window's height alone.
        self.density = if self.big_on() { self.kept_density() } else { self.base_density * self.ui_scale_factor() };
    }

    /// The screen's own scale, before the interface size is applied.
    pub fn set_base_density(&mut self, d: f32) {
        self.base_density = d;
        self.apply_ui_scale();
    }

    /// The phone's text size setting (1.0 is its default).
    pub fn set_system_text_scale(&mut self, s: f32) {
        self.system_text_scale = if s.is_finite() && s > 0.0 { s } else { 1.0 };
        self.apply_ui_scale();
    }

    pub fn set_ui_scale(&mut self, scale: f32, db: &MangaDb) {
        self.settings.ui_scale = scale;
        let _ = db.save_settings(&self.settings);
        self.apply_ui_scale();
        self.fit_frame();
        // Positions were measured at the old size.
        self.scroll_y = 0.0;
    }

    pub fn cycle_ui_scale(&mut self, db: &MangaDb) {
        let cur = UI_SCALES.iter().position(|s| (s - self.settings.ui_scale).abs() < 0.01).unwrap_or(0);
        self.set_ui_scale(UI_SCALES[(cur + 1) % UI_SCALES.len()], db);
    }
}
