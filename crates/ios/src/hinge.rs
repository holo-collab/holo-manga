//! Safe Rust bindings to `csrc/hinge.m` for Apple's foldable iPhone Duo (iOS 27.1+):
//! `UIHingeInteraction` posture/angle updates and `UITraitCollection.verticalBarEdge`.

use std::ffi::{c_int, c_void};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HingeStatus {
    /// Device does not expose a hinge (standard iPhone / iPad or iOS < 27.1).
    Unavailable,
    Unknown,
    Closed,
    PartiallyOpen,
    FullyOpen,
}

impl HingeStatus {
    pub fn present(self) -> bool {
        !matches!(self, HingeStatus::Unavailable)
    }

    pub fn unfolded(self) -> bool {
        matches!(self, HingeStatus::PartiallyOpen | HingeStatus::FullyOpen)
    }
}

unsafe extern "C" {
    fn hp_hinge_attach(view_ptr: *mut c_void, on_change: extern "C" fn());
    fn hp_hinge_state(out_angle: *mut f64) -> c_int;
    fn hp_vertical_bar_edge(view_ptr: *mut c_void) -> c_int;
    fn hp_vc_update_vertical_bar(vc_ptr: *mut c_void);
}

pub fn attach(view_ptr: *mut c_void, on_change: extern "C" fn()) {
    unsafe { hp_hinge_attach(view_ptr, on_change) };
}

pub fn state() -> (HingeStatus, f32) {
    let mut angle = 0.0f64;
    let raw = unsafe { hp_hinge_state(&mut angle) };
    let status = match raw {
        0 => HingeStatus::Unknown,
        1 => HingeStatus::Closed,
        2 => HingeStatus::PartiallyOpen,
        3 => HingeStatus::FullyOpen,
        _ => HingeStatus::Unavailable,
    };
    (status, angle as f32)
}

/// Returns `UITraitCollection.verticalBarEdge`: `0` = Unspecified, `1` = Leading, `2` = Trailing.
pub fn vertical_bar_edge(view_ptr: *mut c_void) -> u8 {
    let raw = unsafe { hp_vertical_bar_edge(view_ptr) };
    match raw {
        1 | 2 => raw as u8,
        _ => 0,
    }
}

pub fn update_vertical_bar_config(vc_ptr: *mut c_void) {
    unsafe { hp_vc_update_vertical_bar(vc_ptr) };
}
