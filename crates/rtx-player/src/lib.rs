//! Linux add-on: plays video through mpv with NVIDIA's RTX Video Super Resolution on each
//! frame. NVIDIA's libraries are downloaded when the add-on is installed, not shipped.
pub mod cuda;
pub mod mpv;
pub mod page;
pub mod play;
pub mod vfx;
