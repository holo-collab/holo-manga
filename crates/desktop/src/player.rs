//! Videos play inside the app, through mpv's engine (`holo_rtx_player::engine`). This
//! turns the player settings into mpv options and asks the computer what RTX can do.

use std::path::Path;
use std::process::{Command, Stdio};

/// The shaders mpv runs for the player's upscaler setting, built into the program. FSR
/// and NIS aren't among them: see [app_upscaler].
const SHADERS: [(&str, &str); 2] = [
    ("Anime4K_Restore_CNN_S.glsl", include_str!("../assets/mpv/Anime4K_Restore_CNN_S.glsl")),
    ("Anime4K_Upscale_CNN_x2_S.glsl", include_str!("../assets/mpv/Anime4K_Upscale_CNN_x2_S.glsl")),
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

/// mpv options for the player's look: the upscaler mpv runs (Anime4K; see [mpv_upscaler]),
/// smooth motion (frames blended to the screen's
/// `refresh`, unless NVIDIA's frame generation makes them: `rtx_frames`), and subtitles
/// starting off when the setting says so.
pub fn look_args(upscaler: &str, smooth: u32, shaders: &Path, rtx_frames: bool, refresh: Option<f64>, subs_on: bool) -> Vec<String> {
    let files: &[&str] = match upscaler {
        "anime4k" => &["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl"],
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

/// The same look as [`look_args`], for a video that is already playing: every part is said
/// outright (mpv's shader list cleared first, blending explicitly off) so it replaces what was set.
pub fn live_look_args(upscaler: &str, smooth: u32, shaders: &Path, rtx_frames: bool, refresh: Option<f64>) -> Vec<String> {
    let mut a = vec!["--glsl-shaders-clr=".to_string()];
    let files: &[&str] = match upscaler {
        "anime4k" => &["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl"],
        _ => &[],
    };
    a.extend(files.iter().map(|f| format!("--glsl-shaders-append={}", shaders.join(f).display())));
    if smooth > 0 && !rtx_frames {
        a.extend(["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"].map(String::from));
        if let Some(hz) = refresh {
            a.push(format!("--display-fps-override={hz}"));
        }
    } else {
        a.extend(["--video-sync=audio", "--interpolation=no"].map(String::from));
    }
    a
}

/// The upscaler the app runs itself on the graphics chip: FSR (also standing in for the
/// phone's Snapdragon GSR) and NIS, on every computer. mpv's versions need its newer
/// renderer (gpu-next) to read their settings, and an embedded mpv only uses that from
/// 2025 on: the Mac's mpv and many Linux systems' don't, and drew the video without them.
pub fn app_upscaler(upscaler: &str) -> Option<manga_platform::gpu::Upscaler> {
    use manga_platform::gpu::Upscaler;
    match upscaler {
        "fsr" | "gsr" => Some(Upscaler::Fsr),
        "nis" => Some(Upscaler::Nis),
        "metalfx" => Some(Upscaler::MetalFx),
        "apple_ai" => Some(Upscaler::AppleAi),
        _ => None,
    }
}

/// The upscaler left for mpv to run: "off" when the app runs it itself.
pub fn mpv_upscaler(upscaler: &str) -> &str {
    if app_upscaler(upscaler).is_some() { "off" } else { upscaler }
}

/// Whether `nvidia-smi --query-gpu=name` lists an RTX card.
pub fn has_rtx(names: &str) -> bool {
    names.lines().any(|l| l.split_whitespace().any(|w| w == "RTX"))
}

/// Asks the computer once what RTX can do here: (video, HDR, card). The card comes from
/// the NVIDIA driver's `nvidia-smi`; the app's player does RTX video and RTX HDR with it.
/// HOLO_RTX=1 says yes, to look at the settings.
pub fn rtx_check() -> (bool, bool, bool) {
    if std::env::var("HOLO_RTX").as_deref() == Ok("1") {
        return (true, true, true);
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
    // RTX Video HDR comes in the same NVIDIA files as the upscaler.
    (card, card, card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playing_videos_look_is_said_outright_so_it_replaces_the_old_one() {
        let dir = Path::new("/d");
        let a = live_look_args("anime4k", 3, dir, false, Some(144.0));
        assert_eq!(a[0], "--glsl-shaders-clr=");
        assert!(a[1].ends_with("Anime4K_Restore_CNN_S.glsl") && a[2].ends_with("Anime4K_Upscale_CNN_x2_S.glsl"));
        assert!(a.contains(&"--interpolation=yes".to_string()) && a.contains(&"--display-fps-override=144".to_string()));
        let off = live_look_args("off", 0, dir, false, Some(144.0));
        assert_eq!(off, ["--glsl-shaders-clr=", "--video-sync=audio", "--interpolation=no"]);
        let rtx = live_look_args("off", 3, dir, true, None);
        assert_eq!(rtx, ["--glsl-shaders-clr=", "--video-sync=audio", "--interpolation=no"], "NVIDIA makes those frames, mpv blends none");
    }

    #[test]
    fn the_upscaler_setting_becomes_mpv_shaders_and_smooth_motion_blends_frames() {
        let dir = Path::new("/d");
        let look = |u: &str, smooth: u32| look_args(u, smooth, dir, false, None, true);
        assert!(look("off", 0).is_empty());
        assert_eq!(look("anime4k", 0), ["--glsl-shaders-append=/d/Anime4K_Restore_CNN_S.glsl", "--glsl-shaders-append=/d/Anime4K_Upscale_CNN_x2_S.glsl"]);
        // FSR and NIS are the app's own (see app_upscaler): mpv is given no shader for them.
        assert!(look("fsr", 0).is_empty() && look("gsr", 0).is_empty() && look("nis", 0).is_empty());
        assert_eq!(look("off", 3), ["--video-sync=display-resample", "--interpolation=yes", "--tscale=oversample"]);
        assert_eq!(look_args("off", 3, dir, false, Some(144.0), true)[3], "--display-fps-override=144", "the screen's pace, as mpv can't see it");
    }

    #[test]
    fn the_app_runs_fsr_and_nis_itself_on_every_computer() {
        use manga_platform::gpu::Upscaler;
        assert_eq!(app_upscaler("fsr"), Some(Upscaler::Fsr));
        assert_eq!(app_upscaler("gsr"), Some(Upscaler::Fsr), "GSR's stand-in, as in the phone's list");
        assert_eq!(app_upscaler("nis"), Some(Upscaler::Nis));
        assert_eq!(app_upscaler("metalfx"), Some(Upscaler::MetalFx), "Apple's, on a Mac");
        assert_eq!(mpv_upscaler("metalfx"), "off");
        assert_eq!(app_upscaler("apple_ai"), Some(Upscaler::AppleAi), "Apple VideoToolbox AI");
        assert_eq!(mpv_upscaler("apple_ai"), "off");
        assert_eq!(app_upscaler("anime4k"), None, "mpv runs Anime4K");
        assert_eq!(app_upscaler("rtx"), None);
        assert_eq!(app_upscaler("off"), None);
        assert_eq!(mpv_upscaler("nis"), "off");
        assert_eq!(mpv_upscaler("anime4k"), "anime4k");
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
        for f in ["Anime4K_Restore_CNN_S.glsl", "Anime4K_Upscale_CNN_x2_S.glsl"] {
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
