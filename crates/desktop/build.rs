//! Puts the packed parts (Java runtime, extension helper, bot-check window) inside the
//! program when HOLO_BUNDLE names their zip; see tools/bundle-desktop.sh.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=HOLO_BUNDLE");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bundle.zip");
    let bytes = match std::env::var("HOLO_BUNDLE") {
        Ok(p) if !p.is_empty() => {
            println!("cargo:rerun-if-changed={p}");
            std::fs::read(&p).unwrap_or_else(|e| panic!("HOLO_BUNDLE={p} can't be read: {e}"))
        }
        _ => Vec::new(),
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
    // Laptops with two graphics chips: NVIDIA's and AMD's Windows drivers give the program
    // the fast chip when it lists these two markers (defined in main.rs) as exports.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:NvOptimusEnablement,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA");
    }
}
