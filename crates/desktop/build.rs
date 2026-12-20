//! Puts the packed parts (Java runtime, extension helper, bot-check window) inside the
//! program when HOLO_BUNDLE names their zip; see tools/bundle-desktop.sh.

use std::path::{Path, PathBuf};

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;

fn main() {
    println!("cargo:rerun-if-env-changed=HOLO_BUNDLE");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bundle.zip");
    let bytes = if std::env::var_os("CARGO_FEATURE_APPSTORE").is_some() {
        // App Store / App Sandbox builds ship pre-signed helpers inside Contents/Helpers;
        // never embed or unpack an executable zip at runtime.
        Vec::new()
    } else {
        match std::env::var("HOLO_BUNDLE") {
            Ok(p) if !p.is_empty() => {
                println!("cargo:rerun-if-changed={p}");
                std::fs::read(&p).unwrap_or_else(|e| panic!("HOLO_BUNDLE={p} can't be read: {e}"))
            }
            _ => Vec::new(),
        }
    };
    // FNV-1a over the bytes: a new set of parts gets a new folder.
    let id = if bytes.is_empty() {
        String::new()
    } else {
        let h = bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
        format!("{h:016x}")
    };
    if std::fs::read(&out).map(|old| old != bytes).unwrap_or(true) {
        std::fs::write(&out, &bytes).unwrap();
    }
    println!("cargo:rustc-env=HOLO_BUNDLE_ID={id}");
    // `video`: the computers whose builds play videos in the window (mpv's engine).
    println!("cargo::rustc-check-cfg=cfg(video)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(os.as_str(), "linux" | "windows" | "macos") {
        println!("cargo::rustc-cfg=video");
    }
    // The Mac: mpv's engine and its libraries sit in the app's Frameworks folder, and find
    // each other through the program's search path.
    if os == "macos" {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/../Frameworks");
    }
    // Native OS HTTP/2 client for WASM extensions (matches the OS browser engine used by holo-browser).
    println!("cargo:rerun-if-changed=csrc/nativenet_linux.c");
    println!("cargo:rerun-if-changed=csrc/nativenet_macos.m");
    println!("cargo:rerun-if-changed=csrc/macos_sandbox.m");
    println!("cargo:rerun-if-changed=csrc/nativenet_windows.c");
    match os.as_str() {
        "linux" => {
            cc::Build::new().file("csrc/nativenet_linux.c").warnings(false).compile("holo_desktop_net");
            println!("cargo:rustc-link-lib=dl");
        }
        "macos" => {
            cc::Build::new()
                .file("csrc/nativenet_macos.m")
                .file("csrc/macos_sandbox.m")
                .flag("-fobjc-arc")
                .flag("-fmodules")
                .warnings(false)
                .compile("holo_desktop_net");
            println!("cargo:rustc-link-lib=framework=Foundation");
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-lib=framework=Network");
        }
        "windows" => {
            cc::Build::new().file("csrc/nativenet_windows.c").warnings(false).compile("holo_desktop_net");
            println!("cargo:rustc-link-lib=winhttp");
        }
        _ => {}
    }
    // Laptops with two graphics chips: NVIDIA's and AMD's Windows drivers give the program
    // the fast chip when it lists these two markers (defined in main.rs) as exports.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:NvOptimusEnablement,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA");
        // The program's own icon, which File Explorer and the taskbar show.
        println!("cargo:rerun-if-changed=assets/holo-mark.rle");
        let dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        match icon_resource(&dir) {
            Ok(res) => println!("cargo:rustc-link-arg-bins={}", res.display()),
            Err(e) => println!("cargo:warning=the program gets no icon: {e}"),
        }
    }
}

/// Writes the icon as an .ico in 16, 32, 48 and 256 pixels and compiles it into a
/// resource file the linker takes.
fn icon_resource(dir: &Path) -> Result<PathBuf, String> {
    let sizes = [16u32, 32, 48, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&n| dib(n, &icon::rgba(n))).collect();
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (n, img) in sizes.iter().zip(&images) {
        let b = if *n >= 256 { 0 } else { *n as u8 };
        ico.extend_from_slice(&[b, b, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        ico.extend_from_slice(img);
    }
    let (ico_path, rc, res) = (dir.join("holo.ico"), dir.join("holo.rc"), dir.join("holo.res"));
    std::fs::write(&ico_path, ico).map_err(|e| e.to_string())?;
    std::fs::write(&rc, format!("1 ICON \"{}\"\n", ico_path.display().to_string().replace('\\', "/"))).map_err(|e| e.to_string())?;
    let compiler = std::env::var("HOLO_RC").unwrap_or_else(|_| "llvm-rc".into());
    let out = std::process::Command::new(&compiler)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(&rc)
        .output()
        .map_err(|e| format!("{compiler} didn't run: {e}"))?;
    if !out.status.success() {
        return Err(format!("{compiler}: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(res)
}

/// One icon picture: a bottom-up 32-bit bitmap with its (unused) transparency mask.
fn dib(n: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [40u32, n, n * 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    let mask_row = n.div_ceil(32) * 4;
    out.extend(std::iter::repeat_n(0u8, (mask_row * n) as usize));
    out
}
