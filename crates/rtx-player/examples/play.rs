//! `play [--rtx-libs=<nvvfx libs folder>] [--holo-mpv=<libmpv file>] [mpv options] <file or address>`
#[cfg(any(target_os = "linux", windows))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = holo_rtx_player::play::play(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() {
    eprintln!("the player is for Linux and Windows");
}
