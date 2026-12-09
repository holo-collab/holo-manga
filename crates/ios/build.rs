//! The iPhone's video glue (Objective-C: AVPlayer) is built only for iOS targets.

fn main() {
    println!("cargo:rerun-if-changed=csrc/video.m");
    println!("cargo:rerun-if-changed=csrc/web.m");
    println!("cargo:rerun-if-changed=csrc/probe.m");
    println!("cargo:rerun-if-changed=csrc/hls.m");
    println!("cargo:rerun-if-changed=csrc/bg.m");
    println!("cargo:rerun-if-changed=csrc/privacy.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") {
        return;
    }
    cc::Build::new().file("csrc/video.m").file("csrc/web.m").file("csrc/probe.m").file("csrc/hls.m").file("csrc/bg.m").file("csrc/privacy.m").flag("-fobjc-arc").flag("-fmodules").warnings(false).compile("holo_video");
    for f in ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation", "UIKit", "WebKit", "Metal", "BackgroundTasks", "UserNotifications", "Network", "LocalAuthentication", "Security", "JavaScriptCore", "VideoToolbox"] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
}
