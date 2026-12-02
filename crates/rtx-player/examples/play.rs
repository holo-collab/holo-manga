//! `play --rtx-libs=<nvvfx libs folder> [mpv options] <file or address>`
#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = holo_rtx_player::play::play(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("the RTX player is Linux only");
}
