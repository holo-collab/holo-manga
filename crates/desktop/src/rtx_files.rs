//! NVIDIA's video libraries for RTX pages and the app's player, on Linux and Windows.
//! They are NVIDIA's to hand out, so the app fetches them from NVIDIA's own package server
//! the first time RTX is chosen, and keeps only the files it opens.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The exact package the app was tested with, and its published fingerprint.
#[cfg(not(windows))]
pub const PACKAGE: &str = "https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.0.0-cp312-abi3-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl";
#[cfg(not(windows))]
pub const PACKAGE_SHA256: &str = "0252866a7b798a6f92c8543443d88f716e8c5bbc6a7ddd77a2754728dada9fa8";
#[cfg(windows)]
pub const PACKAGE: &str = "https://pypi.nvidia.com/nvidia-vfx/nvidia_vfx-0.2.0.0-cp312-abi3-win_amd64.whl";
#[cfg(windows)]
pub const PACKAGE_SHA256: &str = "cebaa12411f7e22b39293205c5c4d07b8073d14ca1e0e7727ee4375207a36445";
/// The download's size, for the settings.
pub const PACKAGE_MB: u32 = manga_core::addons::nvidia_mb();

pub fn dir(data: &Path) -> PathBuf {
    data.join("rtx-video")
}

/// The folder the player is pointed at.
pub fn libs(data: &Path) -> PathBuf {
    dir(data).join("nvvfx").join("libs")
}

pub fn ready(data: &Path) -> bool {
    let frames = libs(data).join(if cfg!(windows) { "nvVFXVideoFrameGeneration.dll" } else { "libnvVFXVideoFrameGeneration.so" }).is_file();
    dir(data).join("complete").is_file() && frames
}

/// Whether the app needs this file from the package.
pub fn wanted(name: &str) -> bool {
    wanted_for(name, cfg!(windows))
}

/// The libraries sit in two folders on Linux that find each other by their places, so both
/// are kept as laid out.
fn wanted_for(name: &str, windows: bool) -> bool {
    let in_libs = name.starts_with("nvvfx/libs/") || name.starts_with("nvidia_vfx.libs/");
    if windows {
        in_libs && name.ends_with(".dll")
    } else {
        in_libs && name.contains(".so")
    }
}

/// Saves the package from `from` (`size` bytes if known), checks it is NVIDIA's, and
/// unpacks the wanted files into `to`. `progress` hears the bytes that have arrived and the
/// total (0 if unknown) a few times a second; when `stop` is pressed it quits, removes what
/// it saved and answers [crate::addons::CANCELLED].
pub fn install(
    to: &Path,
    mut from: impl Read,
    size: Option<u64>,
    sha256: &str,
    progress: &dyn Fn(u64, u64),
    stop: &crate::addons::Stop,
) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let part = to.join("package.part");
    let result = (|| {
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut got = 0u64;
        let total = size.unwrap_or(0);
        let mut throttle = crate::addons::Throttle::new();
        loop {
            if stop.pressed() {
                return Err(crate::addons::CANCELLED.to_string());
            }
            let n = from.read(&mut buf).map_err(|e| format!("the connection broke off: {e}"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            got += n as u64;
            if throttle.due(got, total) {
                progress(got, total);
            }
        }
        drop(file);
        let have: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if have != sha256 {
            return Err("the download didn't match NVIDIA's package; try again".to_string());
        }
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&part).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            if stop.pressed() {
                return Err(crate::addons::CANCELLED.to_string());
            }
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(name) = entry.enclosed_name() else { continue };
            if !wanted(&name.to_string_lossy()) {
                continue;
            }
            let out = to.join(&name);
            std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
        }
        std::fs::write(to.join("complete"), PACKAGE).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_file(&part);
    if result.is_err() {
        // Nothing half-unpacked is kept: the folder is either all there or gone.
        let _ = std::fs::remove_dir_all(to);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn keeps_only_the_libraries_the_player_opens() {
        let to = std::env::temp_dir().join(format!("holo-rtx-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        let pkg = package(&[
            ("nvvfx/libs/libnvVFXVideoSuperRes.so", b"sr"),
            ("nvvfx/libs/libnvidia-ngx-vsr.so.1.8.3", b"ngx"),
            ("nvvfx/libs/libnvVFXVideoFrameGeneration.so", b"frames"),
            ("nvvfx/_ext.abi3.so", b"python's"),
            ("nvvfx/__init__.py", b"python"),
            ("nvidia_vfx.libs/libcudart-256e6409.so.12.9.79", b"cudart"),
        ]);
        let heard = std::cell::RefCell::new(vec![]);
        install(&to, &pkg[..], Some(pkg.len() as u64), &sha(&pkg), &|done, total| heard.borrow_mut().push((done, total)), &crate::addons::Stop::default()).unwrap();
        assert_eq!(heard.borrow().last().copied(), Some((pkg.len() as u64, pkg.len() as u64)), "the last count is the whole");
        assert_eq!(std::fs::read(to.join("nvvfx/libs/libnvVFXVideoSuperRes.so")).unwrap(), b"sr");
        assert!(to.join("nvvfx/libs/libnvidia-ngx-vsr.so.1.8.3").is_file());
        assert!(to.join("nvidia_vfx.libs/libcudart-256e6409.so.12.9.79").is_file(), "the libraries' own helper, beside them");
        assert!(to.join("nvvfx/libs/libnvVFXVideoFrameGeneration.so").is_file(), "frame generation, for smooth motion");
        assert!(!to.join("nvvfx/_ext.abi3.so").exists() && !to.join("nvvfx/__init__.py").exists(), "no Python parts");
        assert!(!to.join("package.part").exists(), "the download itself is removed");
        assert!(to.join("complete").is_file());
        let _ = std::fs::remove_dir_all(&to);
    }

    #[test]
    fn windows_keeps_its_dlls_frame_generation_included() {
        assert!(wanted_for("nvvfx/libs/nvVFXVideoSuperRes.dll", true));
        assert!(wanted_for("nvvfx/libs/cudart64_12.dll", true));
        assert!(wanted_for("nvvfx/libs/nvVFXVideoFrameGeneration.dll", true), "the player makes smooth motion with it");
        assert!(!wanted_for("nvvfx/_ext.pyd", true));
        assert!(wanted_for("nvvfx/libs/libnvVFXVideoFrameGeneration.so", false), "Linux plays with it");
        assert!(!wanted_for("nvvfx/libs/nvVFXVideoSuperRes.dll", false));
    }

    #[test]
    fn cancel_stops_the_transfer_and_leaves_nothing_behind() {
        let to = std::env::temp_dir().join(format!("holo-rtx-files-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        let pkg = package(&[("nvvfx/libs/libnvVFXVideoSuperRes.so", b"sr")]);
        let stop = crate::addons::Stop::default();
        stop.press();
        let e = install(&to, &pkg[..], Some(pkg.len() as u64), &sha(&pkg), &|_, _| {}, &stop).unwrap_err();
        assert_eq!(e, crate::addons::CANCELLED);
        assert!(!to.exists(), "the partial file and the folder are gone");
    }

    #[test]
    fn a_connection_that_breaks_off_says_so() {
        struct Breaks(bool);
        impl Read for Breaks {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 {
                    return Err(std::io::Error::other("reset"));
                }
                self.0 = true;
                buf[..4].copy_from_slice(b"abcd");
                Ok(4)
            }
        }
        let to = std::env::temp_dir().join(format!("holo-rtx-files-broke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        let e = install(&to, Breaks(false), Some(100), "x", &|_, _| {}, &crate::addons::Stop::default()).unwrap_err();
        assert!(e.starts_with("the connection broke off"), "{e}");
        assert!(!to.exists());
    }

    #[test]
    fn refuses_a_package_that_isnt_nvidias() {
        let to = std::env::temp_dir().join(format!("holo-rtx-files-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        let pkg = package(&[("nvvfx/libs/libnvVFXVideoSuperRes.so", b"sr")]);
        let e = install(&to, &pkg[..], None, &"0".repeat(64), &|_, _| {}, &crate::addons::Stop::default()).unwrap_err();
        assert!(e.contains("didn't match"), "{e}");
        assert!(!to.join("complete").exists() && !to.join("nvvfx").exists() && !to.join("package.part").exists());
        let _ = std::fs::remove_dir_all(&to);
    }

    /// Fetches NVIDIA's real package into HOLO_RTX_FILES_TO. Run by hand: 443 MB.
    #[test]
    #[ignore]
    fn installs_nvidias_real_package() {
        let to = PathBuf::from(std::env::var("HOLO_RTX_FILES_TO").expect("HOLO_RTX_FILES_TO"));
        let resp = ureq::get(PACKAGE).call().unwrap();
        let size = resp.body().content_length();
        install(&to, resp.into_body().into_reader(), size, PACKAGE_SHA256, &|d, t| eprintln!("{d} of {t}"), &crate::addons::Stop::default()).unwrap();
        assert!(to.join("nvvfx/libs/libnvVFXVideoSuperRes.so").is_file());
    }
}
