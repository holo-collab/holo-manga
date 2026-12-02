//! The Linux RTX player: mpv does the playing, NVIDIA's RTX upscaler (from NVIDIA's Video
//! Effects package, downloaded from NVIDIA) enlarges each frame on the card.

pub mod cuda;
pub mod vfx;
