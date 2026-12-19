//! Native Vulkan (with automatic `wgpu` GLES3 fallback on buggy Vulkan 1.0 drivers)
//! `wgpu` surface on Android `ANativeWindow`.
//!
//! Keeps `wgpu::Device` + `wgpu::Queue` alive across `SurfaceDestroyed` -> `SurfaceReady`
//! (backgrounding and orientation changes) so `Renderer`, `PagePass`, font atlases, and
//! cover textures survive without reloading, while cleanly destroying and recreating the
//! swapchain before Android tears down the `ANativeWindow`.

#![cfg(target_os = "android")]

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use manga_platform::Gl;
use ndk_sys::ANativeWindow;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};

pub struct WgpuSurface {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    adapter_name: String,
    gpu_tier: manga_platform::GlassTier,
    backend: wgpu::Backend,
    gl: Gl,
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    win: Option<*mut ANativeWindow>,
}

// SAFETY: `WgpuSurface` is owned and used exclusively on the Android render worker thread.
unsafe impl Send for WgpuSurface {}

fn create_surface(
    instance: &wgpu::Instance,
    win: *mut ANativeWindow,
) -> Result<wgpu::Surface<'static>, String> {
    let nn = NonNull::new(win.cast::<c_void>()).ok_or_else(|| "null ANativeWindow".to_string())?;
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(nn)),
    };
    unsafe { instance.create_surface_unsafe(target) }
        .map_err(|e| format!("wgpu create_surface_unsafe(Android) failed: {e}"))
}

fn configure_for(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    w: u32,
    h: u32,
    preferred_format: Option<wgpu::TextureFormat>,
) -> Result<wgpu::SurfaceConfiguration, String> {
    let mut config = surface
        .get_default_config(adapter, w.max(1), h.max(1))
        .ok_or_else(|| "wgpu adapter cannot draw to Android Surface".to_string())?;
    let caps = surface.get_capabilities(adapter);
    config.format = preferred_format
        .filter(|f| caps.formats.contains(f))
        .or_else(|| {
            [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm]
                .into_iter()
                .find(|f| caps.formats.contains(f))
        })
        .unwrap_or_else(|| config.format.remove_srgb_suffix());
    config.present_mode = wgpu::PresentMode::Fifo;
    config.alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
        wgpu::CompositeAlphaMode::Opaque
    } else {
        caps.alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto)
    };
    config.desired_maximum_frame_latency = 2;
    log::info!(
        "Android wgpu surface caps: formats={:?} alpha={:?} present={:?} -> chosen fmt={:?} alpha={:?} size={}x{}",
        caps.formats,
        caps.alpha_modes,
        caps.present_modes,
        config.format,
        config.alpha_mode,
        config.width,
        config.height
    );
    surface.configure(device, &config);
    Ok(config)
}

/// Old 2016–2018 Qualcomm Adreno 5xx Vulkan 1.0 drivers (Android 7/8, `EV031.22`) fail to
/// compile Naga SPIR-V fragment shaders (`Shader compilation failed for shaderType: 1`),
/// silently poisoning the `VkDevice`. Prefer `wgpu` GLES3 on those drivers while keeping
/// native `wgpu` Vulkan on modern Android GPUs (Vulkan 1.1+ / Adreno 6xx+ / Mali / Xclipse).
fn is_known_broken_vulkan_10(info: &wgpu::AdapterInfo) -> bool {
    if info.backend != wgpu::Backend::Vulkan {
        return false;
    }
    let name = info.name.as_str();
    let adreno_5xx = name.contains("Adreno") && (name.contains("530") || name.contains("540") || name.contains("512") || name.contains("510") || name.contains("509") || name.contains("508") || name.contains("506") || name.contains("505") || name.contains("504"));
    let legacy_driver = info.driver_info.is_empty() || info.driver_info == "?";
    adreno_5xx && legacy_driver
}

fn try_init_backend(
    backends: wgpu::Backends,
    win: *mut ANativeWindow,
    w: u32,
    h: u32,
) -> Result<WgpuSurface, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    // Suppress GLES/Vulkan HAL debug markers: Adreno 5xx libGLESv2_adreno.so crashes in
    // EsxContext::GlPushDebugGroup (strlcpy SIGSEGV on non-NUL-terminated slice), and debug
    // labels add unnecessary per-pass driver overhead at 120 Hz.
    desc.flags |= wgpu::InstanceFlags::DISCARD_HAL_LABELS;
    desc.backend_options.gl.debug_fns = wgpu::GlDebugFns::Disabled;
    let instance = wgpu::Instance::new(desc);
    let surface = create_surface(&instance, win)?;
    let (adapter, device, queue) =
        pollster::block_on(manga_platform::gpu::adapter(&instance, Some(&surface)))?;
    let info = adapter.get_info();
    if backends == wgpu::Backends::VULKAN && is_known_broken_vulkan_10(&info) {
        return Err(format!(
            "skipping legacy Vulkan 1.0 driver {} (driver={}) in favor of wgpu GLES3",
            info.name, info.driver_info
        ));
    }
    let saw_err = Arc::new(AtomicBool::new(false));
    let saw_err_cb = saw_err.clone();
    device.on_uncaptured_error(Arc::new(move |e| {
        saw_err_cb.store(true, Ordering::Release);
        log::error!("WGPU UNCAPTURED ERROR: {e}");
    }));
    let config = configure_for(&adapter, &device, &surface, w, h, None)?;
    let adapter_name = info.name.clone();
    let gpu_tier = manga_platform::classify_gpu(
        &adapter_name,
        info.device_type == wgpu::DeviceType::Cpu,
        info.device_type == wgpu::DeviceType::DiscreteGpu,
    );
    let backend = info.backend;
    let gl = Gl::new(device, queue, config.format);
    if saw_err.load(Ordering::Acquire) {
        return Err(format!("wgpu {backend:?} pipeline init failed on {adapter_name}"));
    }
    log::info!(
        "Android wgpu ready: {} ({:?}, driver={}, glass_tier={:?})",
        adapter_name,
        backend,
        info.driver_info,
        gpu_tier
    );
    Ok(WgpuSurface {
        instance,
        adapter,
        adapter_name,
        gpu_tier,
        backend,
        gl,
        surface: Some(surface),
        config,
        win: Some(win),
    })
}

impl WgpuSurface {
    /// Creates a new `wgpu` instance (Vulkan primary, GLES3 fallback), device, queue, and surface on `win`.
    /// Acquires its own `ANativeWindow` reference (caller still releases its own).
    pub unsafe fn new(win: *mut ANativeWindow) -> Result<Self, String> {
        if win.is_null() {
            return Err("null ANativeWindow".into());
        }
        unsafe { ndk_sys::ANativeWindow_acquire(win) };
        let (w, h) = unsafe {
            (
                ndk_sys::ANativeWindow_getWidth(win).max(1) as u32,
                ndk_sys::ANativeWindow_getHeight(win).max(1) as u32,
            )
        };
        match try_init_backend(wgpu::Backends::VULKAN, win, w, h) {
            Ok(s) => Ok(s),
            Err(vk_err) => {
                log::warn!("Android wgpu Vulkan unavailable ({vk_err}); trying wgpu GLES3");
                match try_init_backend(wgpu::Backends::GL, win, w, h) {
                    Ok(s) => Ok(s),
                    Err(gl_err) => {
                        unsafe { ndk_sys::ANativeWindow_release(win) };
                        Err(format!("Vulkan failed ({vk_err}); GLES failed ({gl_err})"))
                    }
                }
            }
        }
    }

    /// Reattaches the swapchain to a new `ANativeWindow`, keeping `wgpu::Device` & atlases intact.
    pub unsafe fn resume(&mut self, win: *mut ANativeWindow) -> Result<(), String> {
        if win.is_null() {
            return Err("null ANativeWindow".into());
        }
        // Android fires both surfaceCreated and surfaceChanged without surfaceDestroyed in between.
        // Rebuilding VkSurfaceKHR while a live surface exists triggers VK_ERROR_NATIVE_WINDOW_IN_USE_KHR.
        if self.surface.is_some() {
            let _ = self.size();
            return Ok(());
        }
        unsafe { ndk_sys::ANativeWindow_acquire(win) };
        let (w, h) = unsafe {
            (
                ndk_sys::ANativeWindow_getWidth(win).max(1) as u32,
                ndk_sys::ANativeWindow_getHeight(win).max(1) as u32,
            )
        };
        let surface = match create_surface(&self.instance, win) {
            Ok(s) => s,
            Err(e) => {
                unsafe { ndk_sys::ANativeWindow_release(win) };
                return Err(e);
            }
        };
        let config = match configure_for(
            &self.adapter,
            &self.gl.device,
            &surface,
            w,
            h,
            Some(self.config.format),
        ) {
            Ok(c) => c,
            Err(e) => {
                drop(surface);
                unsafe { ndk_sys::ANativeWindow_release(win) };
                return Err(e);
            }
        };
        self.config = config;
        self.surface = Some(surface);
        self.win = Some(win);
        Ok(())
    }

    /// Waits for GPU idle and destroys the swapchain/surface before releasing `ANativeWindow`.
    pub fn suspend(&mut self) {
        let _ = self.gl.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        self.surface = None;
        if let Some(win) = self.win.take() {
            unsafe { ndk_sys::ANativeWindow_release(win) };
        }
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some() && self.win.is_some()
    }

    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    pub fn graphics_label(&self) -> String {
        format!("{:?} ({})", self.backend, self.adapter_name)
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn gpu_tier(&self) -> manga_platform::GlassTier {
        self.gpu_tier
    }

    pub fn wgpu_host(&self) -> holo_rtx_player::engine::WgpuHost {
        holo_rtx_player::engine::WgpuHost {
            device: self.gl.device.clone(),
            queue: self.gl.queue.clone(),
            backend: self.backend,
        }
    }

    /// Current surface dimensions in pixels, reconfiguring the swapchain if rotated/resized.
    pub fn size(&mut self) -> (i32, i32) {
        let Some(win) = self.win else {
            return (self.config.width as i32, self.config.height as i32);
        };
        let w = unsafe { ndk_sys::ANativeWindow_getWidth(win) }.max(1) as u32;
        let h = unsafe { ndk_sys::ANativeWindow_getHeight(win) }.max(1) as u32;
        if (w, h) != (self.config.width, self.config.height) {
            self.config.width = w;
            self.config.height = h;
            if let Some(s) = self.surface.as_ref() {
                s.configure(&self.gl.device, &self.config);
            }
        }
        (w as i32, h as i32)
    }

    /// Acquires the next swapchain texture for drawing, automatically reconfiguring on Outdated/Lost.
    pub fn acquire(&mut self) -> Option<(wgpu::SurfaceTexture, u32, u32)> {
        let (w, h) = self.size();
        let surface = self.surface.as_ref()?;
        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some((frame, w as u32, h as u32)),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.gl.device, &self.config);
                match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                        Some((frame, w as u32, h as u32))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Requests a display refresh rate on Android 11+ (API 30+); no-op on older API levels.
    pub fn set_frame_rate_with(&self, hz: f32, compatibility: i32) {
        type SetFrameRateFn = unsafe extern "C" fn(*mut ANativeWindow, f32, i8) -> i32;
        static FN: OnceLock<Option<SetFrameRateFn>> = OnceLock::new();
        let Some(win) = self.win else { return };
        let f = *FN.get_or_init(|| unsafe {
            let sym = CStr::from_bytes_with_nul_unchecked(b"ANativeWindow_setFrameRate\0");
            let ptr = libc::dlsym(libc::RTLD_DEFAULT, sym.as_ptr());
            (!ptr.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRateFn>(ptr))
        });
        if let Some(set_rate) = f {
            unsafe {
                let _ = set_rate(win, hz, compatibility as i8);
            }
        }
    }
}

impl Drop for WgpuSurface {
    fn drop(&mut self) {
        self.suspend();
    }
}
