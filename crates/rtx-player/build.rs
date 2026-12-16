use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_libass)");
    println!("cargo:rerun-if-env-changed=HOLO_LIBASS_WIN_DIR");
    println!("cargo:rerun-if-env-changed=HOLO_LIBASS_MACOS_DIR");
    println!("cargo:rerun-if-env-changed=HOLO_BUNDLE_CACHE");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let default_cache = || {
        std::env::var_os("HOLO_BUNDLE_CACHE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                home.join(".cache").join("holo-bundle")
            })
    };

    if target_os == "windows" {
        let dir = std::env::var_os("HOLO_LIBASS_WIN_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_cache().join("libass-win64"));
        let lib_dir = dir.join("lib");
        let ass_lib = lib_dir.join("ass.lib");
        if ass_lib.is_file() {
            println!("cargo:rustc-cfg=has_libass");
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
            println!("cargo:rustc-link-lib=static=ass");
            println!("cargo:rustc-link-lib=static=harfbuzz");
            println!("cargo:rustc-link-lib=static=fribidi");
            println!("cargo:rustc-link-lib=static=freetype");
            println!("cargo:rustc-link-lib=dylib=dwrite");
            println!("cargo:rustc-link-lib=dylib=gdi32");
            println!("cargo:rustc-link-lib=dylib=user32");
            println!("cargo:rerun-if-changed={}", ass_lib.display());
        }
    } else if target_os == "macos" {
        let dir = std::env::var_os("HOLO_LIBASS_MACOS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_cache().join("libass-macos"));
        let lib_dir = dir.join("lib");
        let ass_lib = lib_dir.join("libass.a");
        if ass_lib.is_file() {
            println!("cargo:rustc-cfg=has_libass");
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
            println!("cargo:rustc-link-lib=static=ass");
            println!("cargo:rustc-link-lib=static=harfbuzz");
            println!("cargo:rustc-link-lib=static=fribidi");
            println!("cargo:rustc-link-lib=static=freetype");
            if lib_dir.join("libunibreak.a").is_file() {
                println!("cargo:rustc-link-lib=static=unibreak");
            }
            if lib_dir.join("libpng16.a").is_file() {
                println!("cargo:rustc-link-lib=static=png16");
            }
            println!("cargo:rustc-link-lib=framework=CoreText");
            println!("cargo:rustc-link-lib=framework=CoreFoundation");
            println!("cargo:rustc-link-lib=framework=CoreGraphics");
            println!("cargo:rustc-link-lib=dylib=c++");
            println!("cargo:rustc-link-lib=dylib=z");
            println!("cargo:rustc-link-lib=dylib=bz2");
            println!("cargo:rustc-link-lib=dylib=iconv");
            println!("cargo:rerun-if-changed={}", ass_lib.display());
        }
    }
}
