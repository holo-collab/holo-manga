//! Zero-copy hardware video surface importers for Linux (VAAPI DMA-BUF -> Vulkan)
//! and macOS (VideoToolbox CVPixelBuffer / IOSurface -> Metal).
//!
//! Both import bi-planar NV12 (`R8Unorm` + `Rg8Unorm`) and 10-bit P010 (`R16Uint` + `Rg16Uint`)
//! directly as `wgpu::Texture`s with zero CPU pixel copies, keeping the underlying `FfHwFrame`
//! alive until the GPU finishes sampling it.

use crate::ff::FfHwFrame;

#[allow(dead_code)]
pub struct ImportedYuv {
    pub _y_tex: wgpu::Texture,
    pub y_view: wgpu::TextureView,
    pub _uv_tex: wgpu::Texture,
    pub uv_view: wgpu::TextureView,
    /// Stable non-zero key when backed by a cached pooled surface (`IoSurfaceTexCache`), or `0` if uncached.
    pub surface_key: u64,
    pub w: u32,
    pub h: u32,
    pub surf_w: u32,
    pub surf_h: u32,
    pub uv_w: u32,
    pub uv_h: u32,
    pub bpc: u8,
    /// True when 10-bit P010 planes were imported as `R16Unorm`/`Rg16Unorm` (single-tap HW bilinear TMU).
    pub unorm_16: bool,
    pub _hw_keepalive: FfHwFrame,
}

pub fn is_supported(device: &wgpu::Device) -> bool {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        unsafe { device.as_hal::<wgpu::hal::api::Metal>() }.is_some()
    }
    #[cfg(target_os = "linux")]
    {
        device.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
            && unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some()
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
    {
        let _ = device;
        false
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct IoSurfaceKey {
    id: u32,
    ptr: usize,
    surf_w: u32,
    surf_h: u32,
    uv_w: u32,
    uv_h: u32,
    bpc: u8,
    unorm_16: bool,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
struct CachedIoSurface {
    key: IoSurfaceKey,
    surface_key: u64,
    y_tex: wgpu::Texture,
    y_view: wgpu::TextureView,
    uv_tex: wgpu::Texture,
    uv_view: wgpu::TextureView,
}

/// Small bounded LRU cache (`<= 16` surfaces) of Metal `wgpu::Texture` wrappers around
/// VideoToolbox's recycled `CVPixelBufferPool` `IOSurface`s. Eliminates 48–120 per-second
/// `IOGPUResourceCreate` / `AGXTexture dealloc` kernel calls during steady 24p/60p playback
/// on iOS & macOS. Must be cleared on seek, background, and shutdown.
pub struct IoSurfaceTexCache {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    entries: Vec<CachedIoSurface>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    next_surface_key: u64,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    hits: u64,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    misses: u64,
}

impl IoSurfaceTexCache {
    pub fn new() -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            entries: Vec::with_capacity(16),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            next_surface_key: 1,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            hits: 0,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            misses: 0,
        }
    }

    pub fn clear(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            self.entries.clear();
        }
    }

    #[allow(dead_code)]
    pub fn stats(&self) -> (u64, u64) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            (self.hits, self.misses)
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            (0, 0)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub fn import(&mut self, device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
        use std::ffi::c_void;
        #[link(name = "IOSurface", kind = "framework")]
        unsafe extern "C" {
            fn IOSurfaceGetID(buffer: *mut c_void) -> u32;
        }
        let surf = match hw_frame.export_iosurface() {
            Ok(s) => s,
            Err(e) => return Err((hw_frame, e)),
        };
        if surf.iosurface.is_null() || surf.surf_w == 0 || surf.surf_h == 0 || surf.uv_w == 0 || surf.uv_h == 0 {
            return Err((hw_frame, "invalid IOSurface dimensions".into()));
        }
        let use_unorm16 = surf.bpc > 8 && device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
        let io_id = unsafe { IOSurfaceGetID(surf.iosurface as *mut c_void) };
        let key = IoSurfaceKey {
            id: io_id,
            ptr: surf.iosurface as usize,
            surf_w: surf.surf_w,
            surf_h: surf.surf_h,
            uv_w: surf.uv_w,
            uv_h: surf.uv_h,
            bpc: surf.bpc,
            unorm_16: use_unorm16,
        };
        if io_id != 0
            && let Some(pos) = self.entries.iter().position(|e| e.key == key)
        {
            self.hits = self.hits.saturating_add(1);
            let entry = self.entries.remove(pos);
            let out = ImportedYuv {
                _y_tex: entry.y_tex.clone(),
                y_view: entry.y_view.clone(),
                _uv_tex: entry.uv_tex.clone(),
                uv_view: entry.uv_view.clone(),
                surface_key: entry.surface_key,
                w: surf.w,
                h: surf.h,
                surf_w: surf.surf_w,
                surf_h: surf.surf_h,
                uv_w: surf.uv_w,
                uv_h: surf.uv_h,
                bpc: surf.bpc,
                unorm_16: use_unorm16,
                _hw_keepalive: hw_frame,
            };
            self.entries.push(entry);
            return Ok(out);
        }
        let mut imported = import_iosurface_uncached(device, surf, use_unorm16, hw_frame)?;
        self.misses = self.misses.saturating_add(1);
        if io_id != 0 {
            let sk = self.next_surface_key;
            self.next_surface_key = self.next_surface_key.wrapping_add(1).max(1);
            imported.surface_key = sk;
            if self.entries.len() >= 16 {
                self.entries.remove(0);
            }
            self.entries.push(CachedIoSurface {
                key,
                surface_key: sk,
                y_tex: imported._y_tex.clone(),
                y_view: imported.y_view.clone(),
                uv_tex: imported._uv_tex.clone(),
                uv_view: imported.uv_view.clone(),
            });
        }
        Ok(imported)
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub fn import(&mut self, _device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
        Err((hw_frame, "IOSurface->Metal interop is macOS/iOS-only".into()))
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn import_iosurface_uncached(
    device: &wgpu::Device,
    surf: crate::ff::VtSurface,
    use_unorm16: bool,
    hw_frame: FfHwFrame,
) -> Result<ImportedYuv, (FfHwFrame, String)> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    #[cfg(target_os = "macos")]
    use objc2_metal::MTLDevice;
    use objc2_metal::{MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
    use std::ffi::c_void;

    let (y_mtl_fmt, uv_mtl_fmt, y_wgpu_fmt, uv_wgpu_fmt) = if surf.bpc > 8 {
        if use_unorm16 {
            (
                MTLPixelFormat::R16Unorm,
                MTLPixelFormat::RG16Unorm,
                wgpu::TextureFormat::R16Unorm,
                wgpu::TextureFormat::Rg16Unorm,
            )
        } else {
            (
                MTLPixelFormat::R16Uint,
                MTLPixelFormat::RG16Uint,
                wgpu::TextureFormat::R16Uint,
                wgpu::TextureFormat::Rg16Uint,
            )
        }
    } else {
        (
            MTLPixelFormat::R8Unorm,
            MTLPixelFormat::RG8Unorm,
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureFormat::Rg8Unorm,
        )
    };

    let make_plane = |plane_idx: usize,
                      pw: u32,
                      ph: u32,
                      mtl_fmt: MTLPixelFormat,
                      wgpu_fmt: wgpu::TextureFormat,
                      label: &'static str|
     -> Result<wgpu::Texture, String> {
        let hal_tex = {
            let metal_dev = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }
                .ok_or_else(|| "not a Metal wgpu device".to_string())?;
            let mtl_dev = metal_dev.raw_device();
            let desc = MTLTextureDescriptor::new();
            desc.setTextureType(MTLTextureType::Type2D);
            desc.setPixelFormat(mtl_fmt);
            unsafe {
                desc.setWidth(pw as usize);
                desc.setHeight(ph as usize);
                desc.setMipmapLevelCount(1);
            }
            desc.setUsage(MTLTextureUsage::ShaderRead);
            #[cfg(target_os = "ios")]
            let storage = MTLStorageMode::Shared;
            #[cfg(target_os = "macos")]
            let storage = if mtl_dev.hasUnifiedMemory() {
                MTLStorageMode::Shared
            } else {
                MTLStorageMode::Managed
            };
            desc.setStorageMode(storage);

            let raw: Option<Retained<ProtocolObject<dyn MTLTexture>>> = unsafe {
                msg_send![
                    mtl_dev,
                    newTextureWithDescriptor: &*desc,
                    iosurface: surf.iosurface as *mut c_void,
                    plane: plane_idx
                ]
            };
            let raw = raw.ok_or_else(|| format!("MTLDevice::newTextureWithDescriptor:iosurface:plane:{plane_idx} returned nil"))?;
            unsafe {
                wgpu::hal::metal::Device::texture_from_raw(
                    raw,
                    wgpu_fmt,
                    MTLTextureType::Type2D,
                    1,
                    1,
                    wgpu::hal::CopyExtent { width: pw, height: ph, depth: 1 },
                    None,
                )
            }
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu_fmt,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        Ok(unsafe {
            device.create_texture_from_hal::<wgpu::hal::api::Metal>(hal_tex, &wgpu_desc, wgpu::TextureUses::RESOURCE)
        })
    };

    let y_tex = match make_plane(0, surf.surf_w, surf.surf_h, y_mtl_fmt, y_wgpu_fmt, "vt-iosurface-y") {
        Ok(t) => t,
        Err(e) => return Err((hw_frame, e)),
    };
    let uv_tex = match make_plane(1, surf.uv_w, surf.uv_h, uv_mtl_fmt, uv_wgpu_fmt, "vt-iosurface-uv") {
        Ok(t) => t,
        Err(e) => return Err((hw_frame, e)),
    };
    let y_view = y_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let uv_view = uv_tex.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(ImportedYuv {
        _y_tex: y_tex,
        y_view,
        _uv_tex: uv_tex,
        uv_view,
        surface_key: 0,
        w: surf.w,
        h: surf.h,
        surf_w: surf.surf_w,
        surf_h: surf.surf_h,
        uv_w: surf.uv_w,
        uv_h: surf.uv_h,
        bpc: surf.bpc,
        unorm_16: use_unorm16,
        _hw_keepalive: hw_frame,
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub fn import_iosurface(device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    let surf = match hw_frame.export_iosurface() {
        Ok(s) => s,
        Err(e) => return Err((hw_frame, e)),
    };
    if surf.iosurface.is_null() || surf.surf_w == 0 || surf.surf_h == 0 || surf.uv_w == 0 || surf.uv_h == 0 {
        return Err((hw_frame, "invalid IOSurface dimensions".into()));
    }
    let use_unorm16 = surf.bpc > 8 && device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
    import_iosurface_uncached(device, surf, use_unorm16, hw_frame)
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub fn import_iosurface(_device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    Err((hw_frame, "IOSurface->Metal interop is macOS-only".into()))
}

#[cfg(target_os = "linux")]
pub fn import_dmabuf(device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    use std::os::unix::io::{FromRawFd, OwnedFd};

    if !is_supported(device) {
        return Err((hw_frame, "VULKAN_EXTERNAL_MEMORY_DMA_BUF not supported on this device".into()));
    }
    let dmabuf = match hw_frame.export_dmabuf() {
        Ok(d) => d,
        Err(e) => return Err((hw_frame, e)),
    };
    // Immediately take ownership of both FDs so neither can ever leak on any error path.
    let fd0 = unsafe { OwnedFd::from_raw_fd(dmabuf.fd[0]) };
    let fd1 = unsafe { OwnedFd::from_raw_fd(dmabuf.fd[1]) };

    if dmabuf.surf_w == 0 || dmabuf.surf_h == 0 {
        return Err((hw_frame, "invalid DMA-BUF dimensions".into()));
    }
    let uv_w = dmabuf.surf_w.div_ceil(2);
    let uv_h = dmabuf.surf_h.div_ceil(2);
    let use_unorm16 = dmabuf.bpc > 8 && device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
    let (y_fmt, uv_fmt) = if dmabuf.bpc > 8 {
        if use_unorm16 {
            (wgpu::TextureFormat::R16Unorm, wgpu::TextureFormat::Rg16Unorm)
        } else {
            (wgpu::TextureFormat::R16Uint, wgpu::TextureFormat::Rg16Uint)
        }
    } else {
        (wgpu::TextureFormat::R8Unorm, wgpu::TextureFormat::Rg8Unorm)
    };

    let make_plane = |fd: OwnedFd,
                      pw: u32,
                      ph: u32,
                      fmt: wgpu::TextureFormat,
                      modifier: u64,
                      stride: u64,
                      offset: u64,
                      label: &'static str|
     -> Result<wgpu::Texture, String> {
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![],
        };
        let hal_tex = {
            let vk_dev = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or_else(|| "not a Vulkan wgpu device".to_string())?;
            unsafe { vk_dev.texture_from_dmabuf_fd(fd, &hal_desc, modifier, stride, offset) }
                .map_err(|e| format!("texture_from_dmabuf_fd({label}): {e:?}"))?
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some(label),
            size: hal_desc.size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        Ok(unsafe {
            device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(hal_tex, &wgpu_desc, wgpu::TextureUses::RESOURCE)
        })
    };

    let y_tex = match make_plane(
        fd0,
        dmabuf.surf_w,
        dmabuf.surf_h,
        y_fmt,
        dmabuf.modifier[0],
        dmabuf.stride[0],
        dmabuf.offset[0],
        "vaapi-dmabuf-y",
    ) {
        Ok(t) => t,
        Err(e) => return Err((hw_frame, e)),
    };
    let uv_tex = match make_plane(
        fd1,
        uv_w,
        uv_h,
        uv_fmt,
        dmabuf.modifier[1],
        dmabuf.stride[1],
        dmabuf.offset[1],
        "vaapi-dmabuf-uv",
    ) {
        Ok(t) => t,
        Err(e) => return Err((hw_frame, e)),
    };
    let y_view = y_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let uv_view = uv_tex.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(ImportedYuv {
        _y_tex: y_tex,
        y_view,
        _uv_tex: uv_tex,
        uv_view,
        surface_key: 0,
        w: dmabuf.w,
        h: dmabuf.h,
        surf_w: dmabuf.surf_w,
        surf_h: dmabuf.surf_h,
        uv_w,
        uv_h,
        bpc: dmabuf.bpc,
        unorm_16: use_unorm16,
        _hw_keepalive: hw_frame,
    })
}

#[cfg(not(target_os = "linux"))]
pub fn import_dmabuf(_device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    Err((hw_frame, "VAAPI DMA-BUF->Vulkan interop is Linux-only".into()))
}

/// Persistent `DEVICE_LOCAL` Vulkan buffer exported via `VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT`
/// for pure VRAM-to-VRAM Linux NVIDIA NVDEC (`CUDA`) -> Vulkan transfers (0 bytes in CPU RAM).
#[cfg(target_os = "linux")]
pub struct VkCudaStagingBuffer {
    device: wgpu::Device,
    wgpu_buf: Option<wgpu::Buffer>,
    vk_mem: ash::vk::DeviceMemory,
    opaque_fd: std::os::unix::io::OwnedFd,
    pub w: u32,
    pub h: u32,
    pub bpc: u8,
    pub y_pitch: u32,
    pub uv_offset: u64,
    pub uv_pitch: u32,
    pub mem_size: u64,
    pub generation: u64,
}

#[cfg(target_os = "linux")]
impl VkCudaStagingBuffer {
    pub fn ensure<'a>(
        slot: &'a mut Option<Self>,
        next_gen: &mut u64,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        bpc: u8,
    ) -> Result<&'a Self, String> {
        if let Some(cur) = slot.as_ref()
            && cur.w == w
            && cur.h == h
            && cur.bpc == bpc
        {
            return Ok(slot.as_ref().unwrap());
        }
        *slot = None;
        let created = Self::create(device, w, h, bpc, next_gen)?;
        *slot = Some(created);
        Ok(slot.as_ref().unwrap())
    }

    fn create(device: &wgpu::Device, w: u32, h: u32, bpc: u8, next_gen: &mut u64) -> Result<Self, String> {
        use ash::vk;
        use std::os::unix::io::{FromRawFd, OwnedFd};

        if w == 0 || h == 0 {
            return Err("invalid dimensions for CUDA->Vulkan staging buffer".into());
        }
        let bpp: u32 = if bpc > 8 { 2 } else { 1 };
        let uv_w = w.div_ceil(2);
        let uv_h = h.div_ceil(2);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let y_pitch = (w * bpp).div_ceil(align) * align;
        let uv_pitch = (uv_w * 2 * bpp).div_ceil(align) * align;
        let y_bytes = u64::from(y_pitch) * u64::from(h);
        let uv_offset = y_bytes.div_ceil(512) * 512;
        let buf_size = uv_offset + u64::from(uv_pitch) * u64::from(uv_h);

        let (vk_mem, mem_size, opaque_fd, hal_buf) = {
            let vk_dev = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or_else(|| "not a Vulkan wgpu device".to_string())?;
            if !vk_dev
                .enabled_device_extensions()
                .iter()
                .any(|e| *e == ash::khr::external_memory_fd::NAME)
            {
                return Err("VK_KHR_external_memory_fd not enabled on Vulkan device".into());
            }
            let raw_dev = vk_dev.raw_device();
            let raw_inst = vk_dev.shared_instance().raw_instance();
            let phys = vk_dev.raw_physical_device();

            let mut ext_buf_info = vk::ExternalMemoryBufferCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
            let buf_info = vk::BufferCreateInfo::default()
                .size(buf_size)
                .usage(vk::BufferUsageFlags::TRANSFER_SRC)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .push_next(&mut ext_buf_info);
            let vk_buf = unsafe { raw_dev.create_buffer(&buf_info, None) }
                .map_err(|e| format!("vkCreateBuffer(external): {e:?}"))?;

            let req = unsafe { raw_dev.get_buffer_memory_requirements(vk_buf) };
            let mem_props = unsafe { raw_inst.get_physical_device_memory_properties(phys) };
            let mem_type_idx = (0..mem_props.memory_type_count)
                .find(|&i| {
                    (req.memory_type_bits & (1 << i)) != 0
                        && mem_props.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or_else(|| {
                    unsafe { raw_dev.destroy_buffer(vk_buf, None) };
                    "no DEVICE_LOCAL memory type for external CUDA buffer".to_string()
                })?;

            let mut export_info = vk::ExportMemoryAllocateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(vk_buf);
            let alloc_info = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(mem_type_idx)
                .push_next(&mut export_info)
                .push_next(&mut dedicated);
            let vk_mem = match unsafe { raw_dev.allocate_memory(&alloc_info, None) } {
                Ok(m) => m,
                Err(e) => {
                    unsafe { raw_dev.destroy_buffer(vk_buf, None) };
                    return Err(format!("vkAllocateMemory(external): {e:?}"));
                }
            };
            if let Err(e) = unsafe { raw_dev.bind_buffer_memory(vk_buf, vk_mem, 0) } {
                unsafe {
                    raw_dev.free_memory(vk_mem, None);
                    raw_dev.destroy_buffer(vk_buf, None);
                }
                return Err(format!("vkBindBufferMemory: {e:?}"));
            }

            let ext_fd_fn = ash::khr::external_memory_fd::Device::new(raw_inst, raw_dev);
            let get_fd_info = vk::MemoryGetFdInfoKHR::default()
                .memory(vk_mem)
                .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
            let raw_fd = match unsafe { ext_fd_fn.get_memory_fd(&get_fd_info) } {
                Ok(fd) if fd >= 0 => fd,
                Ok(_) => {
                    unsafe {
                        raw_dev.free_memory(vk_mem, None);
                        raw_dev.destroy_buffer(vk_buf, None);
                    }
                    return Err("vkGetMemoryFdKHR returned negative fd".into());
                }
                Err(e) => {
                    unsafe {
                        raw_dev.free_memory(vk_mem, None);
                        raw_dev.destroy_buffer(vk_buf, None);
                    }
                    return Err(format!("vkGetMemoryFdKHR: {e:?}"));
                }
            };
            let opaque_fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
            let hal_buf = unsafe { wgpu::hal::vulkan::Buffer::from_raw(vk_buf) };
            (vk_mem, req.size, opaque_fd, hal_buf)
        };

        let wgpu_buf = unsafe {
            device.create_buffer_from_hal::<wgpu::hal::api::Vulkan>(
                hal_buf,
                &wgpu::BufferDescriptor {
                    label: Some("cuda-vk-ext-staging"),
                    size: buf_size,
                    usage: wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                },
            )
        };
        *next_gen = next_gen.wrapping_add(1).max(1);
        Ok(Self {
            device: device.clone(),
            wgpu_buf: Some(wgpu_buf),
            vk_mem,
            opaque_fd,
            w,
            h,
            bpc,
            y_pitch,
            uv_offset,
            uv_pitch,
            mem_size,
            generation: *next_gen,
        })
    }

    pub fn fd_raw(&self) -> i32 {
        use std::os::unix::io::AsRawFd;
        self.opaque_fd.as_raw_fd()
    }

    pub fn buffer(&self) -> &wgpu::Buffer {
        self.wgpu_buf.as_ref().unwrap()
    }
}

#[cfg(target_os = "linux")]
impl Drop for VkCudaStagingBuffer {
    fn drop(&mut self) {
        // `wgpu_buf` wraps `vk_buf` via `hal::vulkan::Buffer::from_raw` (with no internal
        // allocator block), so dropping `wgpu_buf` + waiting for GPU completion destroys
        // `vk_buf` automatically; we only free our externally-allocated `vk_mem`.
        self.wgpu_buf.take();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(vk_dev) = unsafe { self.device.as_hal::<wgpu::hal::api::Vulkan>() } {
            let raw_dev = vk_dev.raw_device();
            unsafe {
                raw_dev.free_memory(self.vk_mem, None);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct VkCudaStagingBuffer;

#[cfg(not(target_os = "linux"))]
impl VkCudaStagingBuffer {
    pub fn ensure<'a>(
        _slot: &'a mut Option<Self>,
        _next_gen: &mut u64,
        _device: &wgpu::Device,
        _w: u32,
        _h: u32,
        _bpc: u8,
    ) -> Result<&'a Self, String> {
        Err("CUDA->Vulkan staging buffer is Linux-only".into())
    }
}
