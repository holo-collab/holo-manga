//! Builds the wasm3 interpreter and the app's glue for it.

fn main() {
    let mut b = cc::Build::new();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // wasm3 dispatches by guaranteed tail calls, which clang gives; GCC before 15 does not, and
    // then each instruction costs a native stack frame. Apple's compiler is clang already.
    if os == "linux" && std::env::var_os("CC").is_none() && std::process::Command::new("clang").arg("--version").output().is_ok() {
        b.compiler("clang");
    }
    b.include("wasm3")
        .opt_level(3)
        .flag_if_supported("-std=gnu11")
        .flag_if_supported("-Wno-unused-parameter")
        .flag_if_supported("-Wno-unused-function")
        .flag_if_supported("-Wno-unused-variable")
        .flag_if_supported("-Wno-unused-but-set-variable")
        .flag_if_supported("-Wno-sign-compare")
        .flag_if_supported("-Wno-missing-field-initializers")
        // No guarded memory: that reserves a very large address range up front and catches bad
        // accesses with a SIGSEGV handler, neither of which suits running inside the app. Memory
        // is bounds-checked in software instead.
        .define("d_m3GuardedMemory", "0")
        .warnings(false);
    for f in [
        "m3_bind.c",
        "m3_code.c",
        "m3_compile.c",
        "m3_core.c",
        "m3_deterministic.c",
        "m3_env.c",
        "m3_exec.c",
        "m3_function.c",
        "m3_info.c",
        "m3_module.c",
        "m3_parse.c",
        "m3_snapshot.c",
        "m3_validate.c",
        "m3_xxh64.c",
    ] {
        b.file(format!("wasm3/{f}"));
    }
    b.file("csrc/holo_vm.c");
    b.compile("holo_wasm3");
    println!("cargo:rerun-if-changed=wasm3");
    println!("cargo:rerun-if-changed=csrc");
}
