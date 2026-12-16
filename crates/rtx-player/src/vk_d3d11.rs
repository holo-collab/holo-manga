//! Windows D3D11VA -> Vulkan zero-copy texture importer via `VK_KHR_external_memory_win32`
//! (`wgpu_hal::vulkan::Device::texture_from_d3d11_shared_handle`).
//!
//! Caches 2 double-buffered slots keyed by `(handle, generation, w, h)` matching
//! `HoloD3D11Blitter`'s ping-pong textures so Windows HANDLE reuse after reset can never
//! falsely cache-hit and D3D11 never overwrites a texture Vulkan is still reading.

use std::ffi::c_void;

#[cfg(windows)]
pub struct VkD3D11Importer {
    slots: Vec<(usize, u64, u32, u32, bool, wgpu::Texture)>,
}

#[cfg(windows)]
impl VkD3D11Importer {
    pub fn new() -> Self {
        Self { slots: Vec::with_capacity(2) }
    }

    pub fn is_supported(device: &wgpu::Device) -> bool {
        if !device.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32) {
            return false;
        }
        unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some()
    }

    pub fn import(&mut self, device: &wgpu::Device, handle: *mut c_void, hgen: u64, w: u32, h: u32, hdr_10bit: bool) -> Result<&wgpu::Texture, String> {
        if handle.is_null() || w == 0 || h == 0 {
            return Err("invalid D3D11 shared handle".into());
        }
        let key = handle as usize;
        if let Some(pos) = self.slots.iter().position(|(ck, cg, cw, ch, chdr, _)| (*ck, *cg, *cw, *ch, *chdr) == (key, hgen, w, h, hdr_10bit)) {
            return Ok(&self.slots[pos].5);
        }

        // Evict stale slots on dimension/format change or if cache exceeds 2 ping-pong textures.
        self.slots.retain(|(_, _, cw, ch, chdr, _)| *cw == w && *ch == h && *chdr == hdr_10bit);
        while self.slots.len() >= 2 {
            self.slots.remove(0);
        }

        let fmt = if hdr_10bit {
            wgpu::TextureFormat::Rgb10a2Unorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some(if hdr_10bit { "d3d11-vk-video-hdr10" } else { "d3d11-vk-video" }),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUses::RESOURCE | wgpu::TextureUses::COPY_SRC,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![],
        };
        let hal_tex = {
            let vk_dev = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or_else(|| "not a Vulkan wgpu device".to_string())?;
            unsafe {
                vk_dev.texture_from_d3d11_shared_handle(
                    windows::Win32::Foundation::HANDLE(handle),
                    &hal_desc,
                )
            }
            .map_err(|e| format!("texture_from_d3d11_shared_handle: {e:?}"))?
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: hal_desc.label,
            size: hal_desc.size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        };
        let tex = unsafe {
            device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_tex,
                &wgpu_desc,
                wgpu::TextureUses::RESOURCE,
            )
        };
        self.slots.push((key, hgen, w, h, hdr_10bit, tex));
        Ok(&self.slots.last().unwrap().5)
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

#[cfg(not(windows))]
pub struct VkD3D11Importer;

#[cfg(not(windows))]
impl VkD3D11Importer {
    pub fn new() -> Self {
        Self
    }

    pub fn is_supported(_device: &wgpu::Device) -> bool {
        false
    }

    pub fn import(&mut self, _device: &wgpu::Device, _handle: *mut c_void, _gen: u64, _w: u32, _h: u32, _hdr_10bit: bool) -> Result<&wgpu::Texture, String> {
        Err("D3D11->Vulkan interop is Windows-only".into())
    }

    pub fn clear(&mut self) {}
}

impl Default for VkD3D11Importer {
    fn default() -> Self {
        Self::new()
    }
}
