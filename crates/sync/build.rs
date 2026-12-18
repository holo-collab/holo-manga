fn main() {
    println!("cargo:rerun-if-changed=apple/holo_ble_apple.m");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "ios" || os == "macos" {
        cc::Build::new()
            .file("apple/holo_ble_apple.m")
            .flag("-fobjc-arc")
            .flag("-fmodules")
            .warnings(false)
            .compile("holo_ble_apple");
        println!("cargo:rustc-link-lib=framework=CoreBluetooth");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
