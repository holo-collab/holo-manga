//! Switching the window between ordinary colour and HDR10 while an HDR video shows.

/// The window format for HDR10 (10-bit, BT.2020 colours, PQ brightness), if the screen
/// takes it: Windows always does (it maps HDR10 down itself when HDR is off), Linux
/// when the driver and desktop offer it.
pub fn hdr_format(caps: &[wgpu::SurfaceFormatCapabilities]) -> Option<wgpu::TextureFormat> {
    caps.iter()
        .find(|c| c.format == wgpu::TextureFormat::Rgb10a2Unorm && c.color_spaces.contains(wgpu::SurfaceColorSpaces::BT2100_PQ))
        .map(|c| c.format)
}

/// What the screen says about HDR: whether it shows HDR now (None when it doesn't say),
/// the brightness it gives ordinary white, and its peak, in nits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub hdr_on: Option<bool>,
    pub sdr_white: f32,
    pub peak: Option<f32>,
}

/// Windows' "SDR content brightness" default puts ordinary white near this many nits;
/// it's also the usual reference for white in HDR video.
const WHITE: f32 = 203.0;

pub fn screen(info: &wgpu::DisplayHdrInfo) -> Screen {
    let lum = info.luminance.as_ref();
    Screen {
        hdr_on: info.coarse.as_ref().and_then(|c| c.high_dynamic_range),
        sdr_white: lum.and_then(|l| l.sdr_white_nits).filter(|n| *n >= 40.0).unwrap_or(WHITE),
        peak: lum.and_then(|l| l.max_nits),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(format: wgpu::TextureFormat, spaces: wgpu::SurfaceColorSpaces) -> wgpu::SurfaceFormatCapabilities {
        wgpu::SurfaceFormatCapabilities { format, color_spaces: spaces }
    }

    #[test]
    fn hdr_needs_a_10_bit_window_the_screen_reads_as_hdr10() {
        use wgpu::{SurfaceColorSpaces as S, TextureFormat as F};
        // What Windows offers.
        let windows = [caps(F::Bgra8Unorm, S::SRGB), caps(F::Rgb10a2Unorm, S::SRGB | S::BT2100_PQ), caps(F::Rgba16Float, S::EXTENDED_SRGB_LINEAR)];
        assert_eq!(hdr_format(&windows), Some(F::Rgb10a2Unorm));
        // A Linux desktop without HDR: 10-bit, but only as ordinary colour.
        let plain = [caps(F::Bgra8Unorm, S::SRGB), caps(F::Rgb10a2Unorm, S::SRGB)];
        assert_eq!(hdr_format(&plain), None);
    }

    #[test]
    fn the_screens_white_and_peak_come_from_windows_or_sensible_guesses() {
        let unknown = screen(&wgpu::DisplayHdrInfo::default());
        assert_eq!(unknown, Screen { hdr_on: None, sdr_white: 203.0, peak: None });
        let mut info = wgpu::DisplayHdrInfo::default();
        info.luminance = Some(wgpu::DisplayLuminance { max_nits: Some(1000.0), max_full_frame_nits: None, min_nits: None, sdr_white_nits: Some(280.0) });
        info.coarse = Some(wgpu::DisplayCoarseRange { high_dynamic_range: Some(true), gamut: None });
        assert_eq!(screen(&info), Screen { hdr_on: Some(true), sdr_white: 280.0, peak: Some(1000.0) });
    }
}
