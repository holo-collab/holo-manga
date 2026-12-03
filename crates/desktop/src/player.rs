//! Videos play inside the app, through mpv's engine (`holo_rtx_player::engine`). This
//! turns the player settings into mpv options and asks the computer what RTX can do.

use std::path::Path;
use std::process::{Command, Stdio};

/// The shaders mpv runs for the player's upscaler setting, built into the program.
const SHADERS: [(&str, &str); 4] = [
    ("Anime4K_Restore_CNN_S.glsl", include_str!("../assets/mpv/Anime4K_Restore_CNN_S.glsl")),
    ("Anime4K_Upscale_CNN_x2_S.glsl", include_str!("../assets/mpv/Anime4K_Upscale_CNN_x2_S.glsl")),
    ("FSR.glsl", include_str!("../assets/mpv/FSR.glsl")),
    ("NVScaler.glsl", include_str!("../assets/mpv/NVScaler.glsl")),
];

/// Puts the shaders in `dir` for mpv to read, rewriting any that changed.
pub fn write_shaders(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in SHADERS {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).ok().as_deref() != Some(text) {
            std::fs::write(&p, text)?;
        }
    }
    Ok(())
}

/// mpv options for the player's look: the upscaler (the phone's choices; Snapdragon GSR
/// has no mpv version, so FSR stands in), smooth motion (frames blended to the screen's
/// `refresh`, unless NVIDIA's frame generation makes them: `rtx_frames`), and subtitles
/// starting off when the setting says so.
pub fn look_args(upscaler: &str, smooth: u32, shaders: &Path, rtx_frames: bool, refresh: Option<f64>, subs_on: bool) -> Vec<String> {
    let files: &[&str] = match upscaler {
        "anime4k" => &["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl"],
        "fsr" | "gsr" => &["FSR.glsl"],
        "nis" => &["NVScaler.glsl"],
        _ => &[],
    };
    let mut a: Vec<String> = files.iter().map(|f| format!("--glsl-shaders-append={}", shaders.join(f).display())).collect();
    if smooth > 0 && !rtx_frames {
        a.extend(["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"].map(String::from));
        // The engine draws off screen, so mpv is told the screen's pace.
        if let Some(hz) = refresh {
            a.push(format!("--display-fps-override={hz}"));
        }
    }
    if !subs_on {
        a.push("--sid=no".into());
    }
    a
}

/// The upscaler the app runs itself on the graphics chip: FSR and NIS on a Mac, where
/// mpv draws with Apple's OpenGL, which can't run them (no compute shaders).
pub fn app_upscaler(upscaler: &str, mac: bool) -> Option<manga_platform::gpu::Upscaler> {
    use manga_platform::gpu::Upscaler;
    match upscaler {
        "fsr" | "gsr" if mac => Some(Upscaler::Fsr),
        "nis" if mac => Some(Upscaler::Nis),
        _ => None,
    }
}

/// The upscaler left for mpv to run: "off" when the app runs it itself.
pub fn mpv_upscaler(upscaler: &str, mac: bool) -> &str {
    if app_upscaler(upscaler, mac).is_some() { "off" } else { upscaler }
}

/// Whether `nvidia-smi --query-gpu=name` lists an RTX card.
pub fn has_rtx(names: &str) -> bool {
    names.lines().any(|l| l.split_whitespace().any(|w| w == "RTX"))
}

/// Asks the computer once what RTX can do here: (video, HDR, card). The card comes from
/// the NVIDIA driver's `nvidia-smi`; the app's player does RTX video with it. No HDR: it
/// needs a picture the app's window can't show yet. HOLO_RTX=1 says yes, to look at the
/// settings.
pub fn rtx_check() -> (bool, bool, bool) {
    if std::env::var("HOLO_RTX").as_deref() == Ok("1") {
        return (true, false, true);
    }
    if !cfg!(any(target_os = "linux", windows)) {
        return (false, false, false);
    }
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name", "--format=csv,noheader"]).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let names = cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let card = has_rtx(&names);
    (card, false, card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upscaler_setting_becomes_mpv_shaders_and_smooth_motion_blends_frames() {
        let dir = Path::new("/d");
        let look = |u: &str, smooth: u32| look_args(u, smooth, dir, false, None, true);
        assert!(look("off", 0).is_empty());
        assert_eq!(look("anime4k", 0), ["--glsl-shaders-append=/d/Anime4K_Restore_CNN_S.glsl", "--glsl-shaders-append=/d/Anime4K_Upscale_CNN_x2_S.glsl"]);
        assert_eq!(look("fsr", 0), ["--glsl-shaders-append=/d/FSR.glsl"]);
        assert_eq!(look("gsr", 0), ["--glsl-shaders-append=/d/FSR.glsl"], "no mpv GSR: the nearest, FSR");
        assert_eq!(look("nis", 0), ["--glsl-shaders-append=/d/NVScaler.glsl"]);
        assert_eq!(look("off", 3), ["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"]);
        assert_eq!(look_args("off", 3, dir, false, Some(144.0), true)[3], "--display-fps-override=144", "the screen's pace, as mpv can't see it");
    }

    #[test]
    fn on_a_mac_the_app_runs_fsr_and_nis_itself() {
        use manga_platform::gpu::Upscaler;
        assert_eq!(app_upscaler("fsr", true), Some(Upscaler::Fsr));
        assert_eq!(app_upscaler("gsr", true), Some(Upscaler::Fsr), "GSR's stand-in, as in mpv");
        assert_eq!(app_upscaler("nis", true), Some(Upscaler::Nis));
        assert_eq!(app_upscaler("anime4k", true), None, "mpv runs Anime4K on a Mac too");
        assert_eq!(app_upscaler("off", true), None);
        assert_eq!(app_upscaler("fsr", false), None, "elsewhere mpv runs them");
        // mpv is then given no shader for them.
        let dir = Path::new("/d");
        assert!(look_args(mpv_upscaler("nis", true), 0, dir, false, None, true).is_empty());
        assert_eq!(mpv_upscaler("anime4k", true), "anime4k");
        assert_eq!(mpv_upscaler("nis", false), "nis");
    }

    #[test]
    fn nvidias_frames_replace_mpvs_blending_and_subtitles_can_start_off() {
        let dir = Path::new("/d");
        assert!(look_args("rtx", 3, dir, true, Some(60.0), true).is_empty(), "the frames are NVIDIA's, not blends");
        assert_eq!(look_args("off", 0, dir, false, None, false), ["--sid=no"]);
    }

    #[test]
    fn the_shaders_are_written_out_once_for_mpv_to_read() {
        let dir = std::env::temp_dir().join(format!("holo-shaders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_shaders(&dir).unwrap();
        for f in ["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl", "FSR.glsl", "NVScaler.glsl"] {
            assert!(std::fs::read_to_string(dir.join(f)).unwrap().contains("//!HOOK"), "{f}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_rtx_card_is_told_apart_from_other_nvidia_cards() {
        assert!(has_rtx("NVIDIA GeForce RTX 4090 Laptop GPU\n"));
        assert!(has_rtx("NVIDIA GeForce GTX 1650\nNVIDIA RTX A2000\n"));
        assert!(!has_rtx("NVIDIA GeForce GTX 1080 Ti\n"));
        assert!(!has_rtx(""));
    }
}
