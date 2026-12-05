//! Whether the computer asks for less motion: Windows' "Animation effects", the Mac's Reduce
//! motion and GNOME's (or KDE's) animations turned off. The app follows it until the person
//! sets its own Reduce motion switch in Appearance.

/// True when the system asks for less motion. `HOLO_REDUCE_MOTION=1` or `=0` overrides it (for
/// testing).
pub fn system_reduces_motion() -> bool {
    if let Some(v) = std::env::var_os("HOLO_REDUCE_MOTION") {
        return v == "1";
    }
    platform()
}

#[cfg(target_os = "linux")]
fn platform() -> bool {
    use std::process::Command;
    // GNOME: Settings > Accessibility > Reduce animation (`enable-animations`).
    if let Ok(out) = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "enable-animations"]).output() {
        if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "false" {
            return true;
        }
    }
    // KDE: the animation speed set to "instant" is a factor of 0.
    for tool in ["kreadconfig6", "kreadconfig5"] {
        if let Ok(out) = Command::new(tool).args(["--file", "kdeglobals", "--group", "KDE", "--key", "AnimationDurationFactor"]).output() {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout).trim().parse::<f32>().is_ok_and(|f| f <= 0.0);
            }
        }
    }
    false
}

#[cfg(windows)]
fn platform() -> bool {
    // SPI_GETCLIENTAREAANIMATION: the "Animation effects" switch.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut std::ffi::c_void, win_ini: u32) -> i32;
    }
    let mut on: i32 = 1;
    let ok = unsafe { SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0) };
    ok != 0 && on == 0
}

#[cfg(target_os = "macos")]
fn platform() -> bool {
    // System Settings > Accessibility > Display > Reduce motion.
    std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "1")
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn platform() -> bool {
    false
}
