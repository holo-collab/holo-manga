//! The iPhone's video glue (Objective-C: AVPlayer) is built only for iOS targets.

fn main() {
    println!("cargo:rerun-if-changed=csrc/video.m");
    println!("cargo:rerun-if-changed=csrc/web.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") {
        return;
    }
    cc::Build::new().file("csrc/video.m").file("csrc/web.m").flag("-fobjc-arc").flag("-fmodules").warnings(false).compile("holo_video");
    for f in ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation", "UIKit", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
}
