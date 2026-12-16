use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_libass)");
    println!("cargo::rustc-check-cfg=cfg(has_static_ff)");
    println!("cargo:rerun-if-env-changed=HOLO_LIBASS_WIN_DIR");
    println!("cargo:rerun-if-env-changed=HOLO_LIBASS_MACOS_DIR");
    println!("cargo:rerun-if-env-changed=HOLO_FFMPEG_IOS_DIR");
    println!("cargo:rerun-if-env-changed=HOLO_LIBASS_ANDROID_DIR");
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
    } else if target_os == "ios" {
        let is_sim = std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim");
        let slice = if is_sim { "ios-arm64-sim" } else { "ios-arm64" };
        let base = std::env::var_os("HOLO_FFMPEG_IOS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_cache().join("ios-ffmpeg"));
        let lib_dir = if base.join("libholo_ffmpeg.a").is_file() {
            base
        } else {
            base.join(slice)
        };
        let ff_lib = lib_dir.join("libholo_ffmpeg.a");
        if ff_lib.is_file() {
            println!("cargo:rustc-cfg=has_static_ff");
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
            println!("cargo:rustc-link-lib=static=holo_ffmpeg");
            for lib in ["avformat", "avcodec", "swscale", "swresample", "avutil", "dav1d"] {
                if lib_dir.join(format!("lib{lib}.a")).is_file() {
                    println!("cargo:rustc-link-lib=static={lib}");
                }
            }
            for f in ["VideoToolbox", "CoreMedia", "CoreVideo", "IOSurface", "AudioToolbox", "Security", "CFNetwork", "CoreFoundation"] {
                println!("cargo:rustc-link-lib=framework={f}");
            }
            for l in ["z", "bz2", "iconv", "xml2"] {
                println!("cargo:rustc-link-lib=dylib={l}");
            }
            println!("cargo:rerun-if-changed={}", ff_lib.display());
        }
        let ass_lib = lib_dir.join("libass.a");
        if ass_lib.is_file() {
            println!("cargo:rustc-cfg=has_libass");
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
            for lib in ["ass", "harfbuzz", "fribidi", "freetype"] {
                if lib_dir.join(format!("lib{lib}.a")).is_file() {
                    println!("cargo:rustc-link-lib=static={lib}");
                }
            }
            for f in ["CoreText", "CoreFoundation", "CoreGraphics"] {
                println!("cargo:rustc-link-lib=framework={f}");
            }
            println!("cargo:rustc-link-lib=dylib=c++");
            println!("cargo:rustc-link-lib=dylib=z");
            println!("cargo:rustc-link-lib=dylib=iconv");
            println!("cargo:rerun-if-changed={}", ass_lib.display());
        }
    } else if target_os == "android" {
        let abi = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64-v8a",
            Ok("arm") => "armeabi-v7a",
            _ => "",
        };
        if !abi.is_empty() {
            let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            let candidates = [
                std::env::var_os("HOLO_LIBASS_ANDROID_DIR").map(|d| PathBuf::from(d).join(abi)),
                Some(manifest_dir.join("../../third_party/libass-android").join(abi)),
                Some(home.join("manga-reader-rs/third_party/libass-android").join(abi)),
            ];
            if let Some(lib_dir) = candidates
                .into_iter()
                .flatten()
                .map(|p| p.join("lib"))
                .find(|d| d.join("libass.a").is_file())
            {
                println!("cargo:rustc-cfg=has_libass");
                println!("cargo:rustc-link-search=native={}", lib_dir.display());
                println!("cargo:rustc-link-lib=static=ass");
                println!("cargo:rustc-link-lib=static=harfbuzz");
                println!("cargo:rustc-link-lib=static=fribidi");
                println!("cargo:rustc-link-lib=static=freetype");
                println!("cargo:rustc-link-lib=dylib=z");
                println!("cargo:rustc-link-lib=dylib=m");
                println!("cargo:rustc-link-lib=c++_static");
                println!("cargo:rustc-link-lib=c++abi");
                println!("cargo:rerun-if-changed={}", lib_dir.join("libass.a").display());
            }
        }
    }
}
