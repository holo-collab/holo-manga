//! Apple's MetalFX spatial upscaler, made for games, run on video frames and pages
//! (macOS). It works on wgpu's own Metal textures and command queue, so its work lands in
//! order with the app's drawing; Metal tracks the textures between them.

use super::Gl;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLPixelFormat, MTLTextureUsage};
use objc2_metal_fx::{MTLFXSpatialScaler, MTLFXSpatialScalerBase, MTLFXSpatialScalerColorProcessingMode, MTLFXSpatialScalerDescriptor};

type Metal = wgpu::hal::api::Metal;

/// MetalFX set up for one input and one output size.
pub struct MetalFx {
    scaler: Retained<ProtocolObject<dyn MTLFXSpatialScaler>>,
    pub from: (u32, u32),
    pub to: (u32, u32),
}

impl MetalFx {
    /// None where MetalFX can't run: not drawing with Metal, or a chip without it.
    pub fn new(gl: &Gl, from: (u32, u32), to: (u32, u32)) -> Option<MetalFx> {
        // SAFETY: the device stays alive with `gl`; only read here.
        let dev = unsafe { gl.device.as_hal::<Metal>() }?;
        let raw = dev.raw_device();
        // SAFETY: plain MetalFX calls on a live Metal device.
        unsafe {
            if !MTLFXSpatialScalerDescriptor::supportsDevice(raw) {
                return None;
            }
            let d = MTLFXSpatialScalerDescriptor::new();
            d.setInputWidth(from.0 as usize);
            d.setInputHeight(from.1 as usize);
            d.setOutputWidth(to.0 as usize);
            d.setOutputHeight(to.1 as usize);
            d.setColorTextureFormat(MTLPixelFormat::RGBA8Unorm);
            d.setOutputTextureFormat(MTLPixelFormat::RGBA8Unorm);
            // Video and pages hold gamma-encoded colour, not linear light.
            d.setColorProcessingMode(MTLFXSpatialScalerColorProcessingMode::Perceptual);
            let scaler = d.newSpatialScalerWithDevice(raw)?;
            Some(MetalFx { scaler, from, to })
        }
    }

    /// Whether MetalFX writes its output as a shader would (the output picture then needs
    /// to allow that too).
    pub fn writes_like_a_shader(&self) -> bool {
        // SAFETY: a property read.
        unsafe { self.scaler.outputTextureUsage() }.contains(MTLTextureUsage::ShaderWrite)
    }

    /// Enlarges `src` (`from` big, RGBA8) into `dst` (`to` big, RGBA8). False if Metal
    /// isn't reachable.
    pub fn run(&self, gl: &Gl, src: &wgpu::Texture, dst: &wgpu::Texture) -> bool {
        // Anything wgpu still holds back (the frame's upload) goes first.
        gl.queue.submit([]);
        // wgpu lets one of these lookups be open at a time: each object is held on to
        // and the lookup closed before the next.
        // SAFETY: the objects are wgpu's and stay alive past this call; Metal keeps them
        // alive until the command buffer finishes.
        unsafe {
            let Some(queue) = gl.queue.as_hal::<Metal>().map(|q| q.as_raw().retain()) else { return false };
            let Some(s) = src.as_hal::<Metal>().map(|t| t.raw_handle().retain()) else { return false };
            let Some(d) = dst.as_hal::<Metal>().map(|t| t.raw_handle().retain()) else { return false };
            let Some(cb) = queue.commandBuffer() else { return false };
            self.scaler.setColorTexture(Some(&s));
            self.scaler.setOutputTexture(Some(&d));
            self.scaler.setInputContentWidth(self.from.0 as usize);
            self.scaler.setInputContentHeight(self.from.1 as usize);
            self.scaler.encodeToCommandBuffer(&cb);
            cb.commit();
        }
        true
    }
}
