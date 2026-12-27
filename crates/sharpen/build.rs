//! Compiles the Apple VideoToolbox AI and MPSGraph XLSR page upscaler shims on macOS and iOS.

fn main() {
    println!("cargo:rerun-if-changed=csrc/vt_img_sr.m");
    println!("cargo:rerun-if-changed=csrc/apple_xlsr.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = std::env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    let is_apple = os == "macos" || os == "ios";
    if !is_apple {
        return;
    }

    let mut b = cc::Build::new();
    b.file("csrc/apple_xlsr.m")
        .flag("-fobjc-arc")
        .flag("-fmodules")
        .warnings(false);
    if os == "macos" || abi != "sim" {
        b.file("csrc/vt_img_sr.m");
    }
    b.compile("holo_vt_img_sr");

    for fw in [
        "Foundation",
        "Metal",
        "MetalPerformanceShaders",
        "MetalPerformanceShadersGraph",
        "Accelerate",
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    if os == "macos" || abi != "sim" {
        for fw in ["VideoToolbox", "CoreVideo", "CoreMedia"] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    }
}
