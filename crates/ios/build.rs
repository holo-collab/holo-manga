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
    for f in ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation", "UIKit", "WebKit", "Metal", "BackgroundTasks", "UserNotifications", "Network", "LocalAuthentication", "Security", "JavaScriptCore", "VideoToolbox", "Photos", "CoreText", "ActivityKit"] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
    // Compile the shared ActivityKit model + host bridge (Swift) into libholo_airing.a.
    println!("cargo:rerun-if-changed=../../ios/LiveActivity/HoloAiringAttributes.swift");
    println!("cargo:rerun-if-changed=../../ios/LiveActivity/HoloAiringBridge.swift");
    let sdk = if std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim") { "iphonesimulator" } else { "iphoneos" };
    let swift_target = if sdk == "iphonesimulator" { "arm64-apple-ios16.1-simulator" } else { "arm64-apple-ios16.1" };
    if let (Ok(sdk_out), Ok(out_dir)) = (
        std::process::Command::new("xcrun").args(["--sdk", sdk, "--show-sdk-path"]).output(),
        std::env::var("OUT_DIR"),
    ) {
        let sdk_path = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
        let out = std::path::PathBuf::from(&out_dir);
        let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
        let la_dir = manifest.join("../../ios/LiveActivity");
        let attr_o = out.join("HoloAiringAttributes.o");
        let bridge_o = out.join("HoloAiringBridge.o");
        let mod_path = out.join("HoloAiringShared.swiftmodule");
        let lib_a = out.join("libholo_airing.a");
        let st1 = std::process::Command::new("xcrun")
            .args([
                "swiftc",
                "-O",
                "-target", swift_target,
                "-sdk", &sdk_path,
                "-module-name", "HoloAiringShared",
                "-emit-module",
                "-emit-object",
                "-parse-as-library",
                "-emit-module-path", mod_path.to_str().unwrap(),
                la_dir.join("HoloAiringAttributes.swift").to_str().unwrap(),
                "-o", attr_o.to_str().unwrap(),
            ])
            .status();
        let st2 = st1.ok().filter(|s| s.success()).and_then(|_| {
            std::process::Command::new("xcrun")
                .args([
                    "swiftc",
                    "-O",
                    "-target", swift_target,
                    "-sdk", &sdk_path,
                    "-module-name", "HoloAiringBridge",
                    "-I", out.to_str().unwrap(),
                    "-emit-object",
                    "-parse-as-library",
                    la_dir.join("HoloAiringBridge.swift").to_str().unwrap(),
                    "-o", bridge_o.to_str().unwrap(),
                ])
                .status()
                .ok()
        });
        if st2.is_some_and(|s| s.success()) {
            let ar_ok = std::process::Command::new("ar")
                .args(["rcs", lib_a.to_str().unwrap(), attr_o.to_str().unwrap(), bridge_o.to_str().unwrap()])
                .status()
                .is_ok_and(|s| s.success());
            if ar_ok {
                println!("cargo:rustc-link-search=native={}", out.display());
                println!("cargo:rustc-link-lib=static=holo_airing");
                println!("cargo:rustc-link-arg=-L{sdk_path}/usr/lib/swift");
                println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
                if let Ok(tc_out) = std::process::Command::new("xcrun").args(["--find", "swiftc"]).output() {
                    let swiftc = String::from_utf8_lossy(&tc_out.stdout).trim().to_string();
                    if let Some(lib_dir) = std::path::Path::new(&swiftc).parent().and_then(|p| p.parent()).map(|p| p.join("lib/swift").join(sdk)) {
                        if lib_dir.is_dir() {
                            println!("cargo:rustc-link-arg=-L{}", lib_dir.display());
                        }
                    }
                }
            } else {
                panic!("ar failed building libholo_airing.a");
            }
        } else {
            panic!("swiftc failed compiling HoloAiring LiveActivity bridge");
        }
    }
    // Rust passes -nodefaultlibs to ld, so Obj-C `@available` helpers (`___isPlatformVersionAtLeast`)
    // need clang's iOS runtime archive explicitly when linking slim static libraries.
    let rt_lib = if sdk == "iphonesimulator" { "libclang_rt.iossim.a" } else { "libclang_rt.ios.a" };
    if let Ok(out) = std::process::Command::new("xcrun").args(["--sdk", sdk, "clang", "--print-resource-dir"]).output() {
        let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let rt = std::path::PathBuf::from(dir).join("lib/darwin").join(rt_lib);
        if rt.is_file() {
            println!("cargo:rustc-link-arg={}", rt.display());
        }
    }
}
