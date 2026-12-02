//! `play --rtx-libs=<nvvfx libs folder> [mpv options] <file or address>`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = holo_rtx_player::play::play(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
