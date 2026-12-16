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
    pub w: u32,
    pub h: u32,
    pub surf_w: u32,
    pub surf_h: u32,
    pub uv_w: u32,
    pub uv_h: u32,
    pub bpc: u8,
    pub _hw_keepalive: FfHwFrame,
}

pub fn is_supported(device: &wgpu::Device) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { device.as_hal::<wgpu::hal::api::Metal>() }.is_some()
    }
    #[cfg(target_os = "linux")]
    {
        device.features().contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
            && unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = device;
        false
    }
}

#[cfg(target_os = "macos")]
pub fn import_iosurface(device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_metal::{MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
    use std::ffi::c_void;

    let surf = match hw_frame.export_iosurface() {
        Ok(s) => s,
        Err(e) => return Err((hw_frame, e)),
    };
    if surf.iosurface.is_null() || surf.surf_w == 0 || surf.surf_h == 0 || surf.uv_w == 0 || surf.uv_h == 0 {
        return Err((hw_frame, "invalid IOSurface dimensions".into()));
    }

    let (y_mtl_fmt, uv_mtl_fmt, y_wgpu_fmt, uv_wgpu_fmt) = if surf.bpc > 8 {
        (
            MTLPixelFormat::R16Uint,
            MTLPixelFormat::RG16Uint,
            wgpu::TextureFormat::R16Uint,
            wgpu::TextureFormat::Rg16Uint,
        )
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
        w: surf.w,
        h: surf.h,
        surf_w: surf.surf_w,
        surf_h: surf.surf_h,
        uv_w: surf.uv_w,
        uv_h: surf.uv_h,
        bpc: surf.bpc,
        _hw_keepalive: hw_frame,
    })
}

#[cfg(not(target_os = "macos"))]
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
    let (y_fmt, uv_fmt) = if dmabuf.bpc > 8 {
        (wgpu::TextureFormat::R16Uint, wgpu::TextureFormat::Rg16Uint)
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
        w: dmabuf.w,
        h: dmabuf.h,
        surf_w: dmabuf.surf_w,
        surf_h: dmabuf.surf_h,
        uv_w,
        uv_h,
        bpc: dmabuf.bpc,
        _hw_keepalive: hw_frame,
    })
}

#[cfg(not(target_os = "linux"))]
pub fn import_dmabuf(_device: &wgpu::Device, hw_frame: FfHwFrame) -> Result<ImportedYuv, (FfHwFrame, String)> {
    Err((hw_frame, "VAAPI DMA-BUF->Vulkan interop is Linux-only".into()))
}
