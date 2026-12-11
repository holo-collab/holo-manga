//! Compiles the Apple VideoToolbox AI page upscaler shim on macOS and physical iPhones.

fn main() {
    println!("cargo:rerun-if-changed=csrc/vt_img_sr.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = std::env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    let is_apple_device = os == "macos" || (os == "ios" && abi != "sim");
    if !is_apple_device {
        return;
    }
    cc::Build::new()
        .file("csrc/vt_img_sr.m")
        .flag("-fobjc-arc")
        .flag("-fmodules")
        .warnings(false)
        .compile("holo_vt_img_sr");
    for fw in ["VideoToolbox", "CoreVideo", "CoreMedia", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}
