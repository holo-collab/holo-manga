//! The iPhone's video glue (Objective-C: AVPlayer) is built only for iOS targets.

fn main() {
    println!("cargo:rerun-if-changed=csrc/video.m");
    println!("cargo:rerun-if-changed=csrc/video_layer.m");
    println!("cargo:rerun-if-changed=csrc/web.m");
    println!("cargo:rerun-if-changed=csrc/nativenet.m");
    println!("cargo:rerun-if-changed=csrc/probe.m");
    println!("cargo:rerun-if-changed=csrc/hls.m");
    println!("cargo:rerun-if-changed=csrc/bg.m");
    println!("cargo:rerun-if-changed=csrc/privacy.m");
    println!("cargo:rerun-if-changed=csrc/qr.m");
    println!("cargo:rerun-if-changed=csrc/save_image.m");
    println!("cargo:rerun-if-changed=csrc/mpvplay.m");
    println!("cargo:rerun-if-changed=csrc/hinge.m");
    println!("cargo:rerun-if-changed=csrc/hv_common.h");
    println!("cargo:rerun-if-env-changed=HOLO_MPV_DIR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") {
        return;
    }
    let mut build = cc::Build::new();
    build.file("csrc/video.m").file("csrc/video_layer.m").file("csrc/web.m").file("csrc/nativenet.m").file("csrc/probe.m").file("csrc/hls.m").file("csrc/bg.m").file("csrc/privacy.m").file("csrc/qr.m").file("csrc/save_image.m").file("csrc/mpvplay.m").file("csrc/hinge.m");
    // The fallback player: with HOLO_MPV_DIR (the folder the MPVKit xcframeworks were unzipped into) libmpv and
    // what it needs are linked in; without it the fallback is left out and Apple's player is the only one.
    let mpv = std::env::var("HOLO_MPV_DIR").ok().filter(|d| std::path::Path::new(d).is_dir());
    if let Some(dir) = &mpv {
        let hs = if std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim") { "ios-arm64_x86_64-simulator" } else { "ios-arm64" };
        build.define("HOLO_MPV", "1").include(format!("{dir}/Libmpv.xcframework/{hs}/Libmpv.framework/Headers"));
    }
    build.flag("-fobjc-arc").flag("-fmodules").warnings(false).compile("holo_video");
    if let Some(dir) = &mpv {
        let mut libs = Vec::new();
        // The Simulator takes the other slice of each xcframework.
        let slice_name = if std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim") { "ios-arm64_x86_64-simulator" } else { "ios-arm64" };
        for x in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let slice = x.path().join(slice_name);
            for f in std::fs::read_dir(&slice).into_iter().flatten().flatten() {
                let p = f.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                if name.ends_with(".framework") {
                    libs.push(p.join(name.trim_end_matches(".framework")));
                } else if name.ends_with(".a") {
                    libs.push(p);
                }
            }
        }
        libs.sort();
        for l in libs {
            println!("cargo:rustc-link-arg={}", l.display());
        }
        for f in ["OpenGLES", "QuartzCore", "CoreGraphics", "CoreImage", "IOSurface", "AudioToolbox", "CoreAudio", "CoreFoundation", "CFNetwork", "Security"] {
            println!("cargo:rustc-link-lib=framework={f}");
        }
        for l in ["bz2", "iconv", "expat", "resolv", "xml2", "z", "c++"] {
            println!("cargo:rustc-link-lib={l}");
        }
    }
    for f in ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation", "UIKit", "WebKit", "Metal", "BackgroundTasks", "UserNotifications", "Network", "LocalAuthentication", "Security", "JavaScriptCore", "VideoToolbox", "Photos", "CoreText"] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
    // Rust passes -nodefaultlibs to ld, so Obj-C `@available` helpers (`___isPlatformVersionAtLeast`)
    // need clang's iOS runtime archive explicitly when linking slim static libraries.
    let sdk = if std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim") { "iphonesimulator" } else { "iphoneos" };
    let rt_lib = if sdk == "iphonesimulator" { "libclang_rt.iossim.a" } else { "libclang_rt.ios.a" };
    if let Ok(out) = std::process::Command::new("xcrun").args(["--sdk", sdk, "clang", "--print-resource-dir"]).output() {
        let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let rt = std::path::PathBuf::from(dir).join("lib/darwin").join(rt_lib);
        if rt.is_file() {
            println!("cargo:rustc-link-arg={}", rt.display());
        }
    }
}
