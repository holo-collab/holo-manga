//! Native Vulkan primary surface with direct native OpenGL ES 3.0 fallback on Android
//! `ANativeWindow` (skipping broken Vulkan 1.0 drivers like Adreno 530 and avoiding
//! `wgpu-hal/gles` offscreen-renderbuffer + `glBlitFramebuffer` overhead completely).
//!
//! Keeps the graphics context (`wgpu::Device` or EGL context) alive across
//! `SurfaceDestroyed` -> `SurfaceReady` so `Renderer`, `PagePass`, font atlases, and
//! cover textures survive without reloading.

#![cfg(target_os = "android")]

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use manga_platform::gl_surface::GlSurface;
use manga_platform::{Gl, gpu_gl, gpu_wgpu};
use ndk_sys::ANativeWindow;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};

enum BackendState {
    Wgpu {
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        backend: wgpu::Backend,
        surface: Option<wgpu::Surface<'static>>,
        config: wgpu::SurfaceConfiguration,
        win: Option<*mut ANativeWindow>,
        transparent: bool,
    },
    Gl {
        surface: GlSurface,
        win: Option<*mut ANativeWindow>,
    },
}

pub enum FrameToken {
    Wgpu {
        frame: wgpu::SurfaceTexture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    },
    Gl,
}

fn force_gl_prop() -> bool {
    let mut buf = [0u8; 92];
    let n = unsafe { libc::__system_property_get(c"debug.holo.backend".as_ptr(), buf.as_mut_ptr().cast()) };
    n >= 2 && &buf[..2] == b"gl"
}

fn perf_prop_on() -> bool {
    let mut buf = [0u8; 92];
    let n = unsafe { libc::__system_property_get(c"debug.holo.perf".as_ptr(), buf.as_mut_ptr().cast()) };
    n > 0 && buf[0] == b'1'
}

struct SubPerf {
    on: bool,
    checked: Option<std::time::Instant>,
    win_start: std::time::Instant,
    frames: u32,
    acquire_us: u64,
    view_us: u64,
    finish_us: u64,
    present_us: u64,
}

impl SubPerf {
    fn new() -> Self {
        Self { on: false, checked: None, win_start: std::time::Instant::now(), frames: 0, acquire_us: 0, view_us: 0, finish_us: 0, present_us: 0 }
    }
    fn poll(&mut self) -> bool {
        let now = std::time::Instant::now();
        if self.checked.is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_secs(1)) {
            self.checked = Some(now);
            self.on = perf_prop_on();
        }
        self.on
    }
    fn flush_if_due(&mut self, tag: &str) {
        if self.frames > 0 && self.win_start.elapsed() >= std::time::Duration::from_secs(5) {
            let n = self.frames.max(1) as f64;
            log::info!(
                "PERF sub [{tag}] frames={} sum_ms: acq={:.1} view={:.1} fin={:.1} pres={:.1} | avg_us: acq={:.0} view={:.0} fin={:.0} pres={:.0}",
                self.frames,
                self.acquire_us as f64 / 1000.0,
                self.view_us as f64 / 1000.0,
                self.finish_us as f64 / 1000.0,
                self.present_us as f64 / 1000.0,
                self.acquire_us as f64 / n,
                self.view_us as f64 / n,
                self.finish_us as f64 / n,
                self.present_us as f64 / n,
            );
            self.win_start = std::time::Instant::now();
            self.frames = 0;
            self.acquire_us = 0;
            self.view_us = 0;
            self.finish_us = 0;
            self.present_us = 0;
        }
    }
}

pub struct WgpuSurface {
    state: BackendState,
    adapter_name: String,
    gpu_tier: manga_platform::GlassTier,
    gl: Gl,
    sub_perf: std::cell::RefCell<SubPerf>,
}

// SAFETY: `WgpuSurface` is owned and used exclusively on the Android render worker thread.
unsafe impl Send for WgpuSurface {}

enum VulkanInitError {
    /// Driver is missing or known broken on Vulkan 1.0: fall back permanently to direct GLES3.
    FallbackGl(String),
    /// Driver is usable, but the `ANativeWindow` is transient/lost (e.g. screen off/dozing):
    /// defer until the next `SurfaceReady` instead of poisoning the window with GLES3.
    TransientSurface(String),
}

fn create_surface(
    instance: &wgpu::Instance,
    win: *mut ANativeWindow,
) -> Result<wgpu::Surface<'static>, String> {
    let nn = NonNull::new(win.cast::<c_void>()).ok_or_else(|| "null ANativeWindow".to_string())?;
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Android(AndroidDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(nn)),
    };
    // `wgpu-hal` calls `.expect("AndroidSurface failed")` on `ERROR_NATIVE_WINDOW_IN_USE_KHR` /
    // lost surfaces during cold start or doze; catch it so the app defers until next `SurfaceReady`.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        instance.create_surface_unsafe(target)
    })) {
        Ok(Ok(surface)) => Ok(surface),
        Ok(Err(e)) => Err(format!("wgpu create_surface_unsafe(Android) failed: {e}")),
        Err(payload) => {
            let msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");
            Err(format!("wgpu create_surface_unsafe(Android) panicked: {msg}"))
        }
    }
}

fn pick_alpha_mode(caps: &wgpu::SurfaceCapabilities, transparent: bool) -> wgpu::CompositeAlphaMode {
    if transparent {
        for pref in [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::Inherit,
            wgpu::CompositeAlphaMode::PostMultiplied,
        ] {
            if caps.alpha_modes.contains(&pref) {
                return pref;
            }
        }
    } else if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
        return wgpu::CompositeAlphaMode::Opaque;
    }
    caps.alpha_modes
        .first()
        .copied()
        .unwrap_or(wgpu::CompositeAlphaMode::Auto)
}

fn configure_for(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    w: u32,
    h: u32,
    preferred_format: Option<wgpu::TextureFormat>,
    transparent: bool,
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
    config.alpha_mode = pick_alpha_mode(&caps, transparent);
    // Triple-buffered swapchain matches Android SurfaceView's BLASTBufferQueue and avoids
    // 3.5 ms per-frame stalls in vkAcquireNextImageKHR while AChoreographer paces to VSync.
    config.desired_maximum_frame_latency = 3;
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
/// silently poisoning the `VkDevice`. Prefer direct native GLES3 on those drivers while
/// keeping native `wgpu` Vulkan on modern Android GPUs (Vulkan 1.1+ / Adreno 6xx+ / Mali / Xclipse).
fn is_known_broken_vulkan_10(info: &wgpu::AdapterInfo) -> bool {
    if info.backend != wgpu::Backend::Vulkan {
        return false;
    }
    let name = info.name.as_str();
    let adreno_5xx = name.contains("Adreno")
        && (name.contains("530")
            || name.contains("540")
            || name.contains("512")
            || name.contains("510")
            || name.contains("509")
            || name.contains("508")
            || name.contains("506")
            || name.contains("505")
            || name.contains("504"));
    let legacy_driver = info.driver_info.is_empty() || info.driver_info == "?";
    adreno_5xx && legacy_driver
}

fn try_init_vulkan(win: *mut ANativeWindow, w: u32, h: u32) -> Result<WgpuSurface, VulkanInitError> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    // Suppress HAL debug markers (reduces per-pass driver overhead at 120 Hz).
    desc.flags |= wgpu::InstanceFlags::DISCARD_HAL_LABELS;
    desc.backend_options.gl.debug_fns = wgpu::GlDebugFns::Disabled;
    let instance = wgpu::Instance::new(desc);
    // Probe Vulkan adapters BEFORE connecting a `VkSurface` to `ANativeWindow`, so legacy
    // Adreno 5xx Vulkan 1.0 drivers never touch the window and cold-start is faster.
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    if adapters.is_empty() {
        return Err(VulkanInitError::FallbackGl("no Vulkan adapter found".into()));
    }
    let probe = adapters
        .iter()
        .find(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
        .unwrap_or(&adapters[0]);
    let probe_info = probe.get_info();
    if is_known_broken_vulkan_10(&probe_info) {
        return Err(VulkanInitError::FallbackGl(format!(
            "skipping legacy Vulkan 1.0 driver {} (driver={}) in favor of direct native GLES3",
            probe_info.name, probe_info.driver_info
        )));
    }
    let surface = create_surface(&instance, win).map_err(VulkanInitError::TransientSurface)?;
    let (adapter, device, queue) =
        pollster::block_on(gpu_wgpu::adapter(&instance, Some(&surface)))
            .map_err(VulkanInitError::TransientSurface)?;
    let info = adapter.get_info();
    if is_known_broken_vulkan_10(&info) {
        return Err(VulkanInitError::FallbackGl(format!(
            "skipping legacy Vulkan 1.0 driver {} (driver={}) in favor of direct native GLES3",
            info.name, info.driver_info
        )));
    }
    let saw_err = Arc::new(AtomicBool::new(false));
    let saw_err_cb = saw_err.clone();
    device.on_uncaptured_error(Arc::new(move |e| {
        saw_err_cb.store(true, Ordering::Release);
        log::error!("WGPU UNCAPTURED ERROR: {e}");
    }));
    let config = configure_for(&adapter, &device, &surface, w, h, None, false)
        .map_err(VulkanInitError::TransientSurface)?;
    let adapter_name = info.name.clone();
    let gpu_tier = manga_platform::classify_gpu(
        &adapter_name,
        info.device_type == wgpu::DeviceType::Cpu,
        info.device_type == wgpu::DeviceType::DiscreteGpu,
    );
    let backend = info.backend;
    let gl = Gl::from_wgpu(gpu_wgpu::Gl::new(device, queue, config.format));
    if saw_err.load(Ordering::Acquire) {
        return Err(VulkanInitError::TransientSurface(format!(
            "wgpu {backend:?} pipeline init failed on {adapter_name}"
        )));
    }
    log::info!(
        "Android Vulkan ready: {} ({:?}, driver={}, glass_tier={:?})",
        adapter_name,
        backend,
        info.driver_info,
        gpu_tier
    );
    Ok(WgpuSurface {
        state: BackendState::Wgpu {
            instance,
            adapter,
            backend,
            surface: Some(surface),
            config,
            win: Some(win),
            transparent: false,
        },
        adapter_name,
        gpu_tier,
        gl,
        sub_perf: std::cell::RefCell::new(SubPerf::new()),
    })
}

unsafe fn try_init_direct_gl(win: *mut ANativeWindow) -> Result<WgpuSurface, String> {
    let surface = unsafe { GlSurface::new(win)? };
    let gl_ctx = gpu_gl::Gl::new(surface.gl_arc());
    let adapter_name = gl_ctx.renderer_name();
    let gpu_tier = manga_platform::classify_gpu(&adapter_name, false, false);
    gl_ctx.set_glass_tier(gpu_tier);
    let (w, h) = surface.size();
    log::info!(
        "Android direct native GLES3 ready: {} ({}x{}, glass_tier={:?})",
        adapter_name,
        w,
        h,
        gpu_tier
    );
    unsafe { ndk_sys::ANativeWindow_acquire(win) };
    Ok(WgpuSurface {
        state: BackendState::Gl {
            surface,
            win: Some(win),
        },
        adapter_name,
        gpu_tier,
        gl: Gl::from_gl(gl_ctx),
        sub_perf: std::cell::RefCell::new(SubPerf::new()),
    })
}

impl WgpuSurface {
    /// Creates a Vulkan primary surface, or falls back directly to native FBO-0 OpenGL ES 3.0.
    /// Acquires its own `ANativeWindow` reference (caller still releases its own).
    pub unsafe fn new(win: *mut ANativeWindow) -> Result<Self, String> {
        if win.is_null() {
            return Err("null ANativeWindow".into());
        }
        if force_gl_prop() {
            log::info!("debug.holo.backend=gl: forcing direct native GLES3");
            return unsafe { try_init_direct_gl(win) };
        }
        unsafe { ndk_sys::ANativeWindow_acquire(win) };
        let (w, h) = unsafe {
            (
                ndk_sys::ANativeWindow_getWidth(win).max(1) as u32,
                ndk_sys::ANativeWindow_getHeight(win).max(1) as u32,
            )
        };
        match try_init_vulkan(win, w, h) {
            Ok(s) => Ok(s),
            Err(VulkanInitError::FallbackGl(vk_err)) => {
                log::warn!("Android Vulkan unavailable ({vk_err}); using direct native GLES3");
                match unsafe { try_init_direct_gl(win) } {
                    Ok(s) => {
                        // `try_init_direct_gl` acquires its own `win` ref; release our initial ref.
                        unsafe { ndk_sys::ANativeWindow_release(win) };
                        Ok(s)
                    }
                    Err(gl_err) => {
                        unsafe { ndk_sys::ANativeWindow_release(win) };
                        Err(format!("Vulkan failed ({vk_err}); Direct GLES3 failed ({gl_err})"))
                    }
                }
            }
            Err(VulkanInitError::TransientSurface(vk_err)) => {
                log::warn!("Android Vulkan surface unavailable ({vk_err}); deferring until next SurfaceReady");
                unsafe { ndk_sys::ANativeWindow_release(win) };
                Err(vk_err)
            }
        }
    }

    /// Reattaches the surface to a new `ANativeWindow`, keeping GPU device/context & atlases intact.
    pub unsafe fn resume(&mut self, win: *mut ANativeWindow) -> Result<(), String> {
        if win.is_null() {
            return Err("null ANativeWindow".into());
        }
        match &mut self.state {
            BackendState::Wgpu { instance, adapter, surface, config, win: cur_win, transparent, .. } => {
                if surface.is_some() {
                    let _ = self.size();
                    return Ok(());
                }
                let wg = self.gl.as_wgpu().expect("wgpu backend");
                unsafe { ndk_sys::ANativeWindow_acquire(win) };
                let (w, h) = unsafe {
                    (
                        ndk_sys::ANativeWindow_getWidth(win).max(1) as u32,
                        ndk_sys::ANativeWindow_getHeight(win).max(1) as u32,
                    )
                };
                let new_surface = match create_surface(instance, win) {
                    Ok(s) => s,
                    Err(e) => {
                        unsafe { ndk_sys::ANativeWindow_release(win) };
                        return Err(e);
                    }
                };
                let new_config = match configure_for(
                    adapter,
                    &wg.device,
                    &new_surface,
                    w,
                    h,
                    Some(config.format),
                    *transparent,
                ) {
                    Ok(c) => c,
                    Err(e) => {
                        drop(new_surface);
                        unsafe { ndk_sys::ANativeWindow_release(win) };
                        return Err(e);
                    }
                };
                *config = new_config;
                *surface = Some(new_surface);
                *cur_win = Some(win);
                Ok(())
            }
            BackendState::Gl { surface, win: cur_win } => {
                if surface.has_surface() && !unsafe { surface.outgrown(win) } {
                    return Ok(());
                }
                unsafe { surface.resume(win)? };
                if let Some(old) = cur_win.take() {
                    unsafe { ndk_sys::ANativeWindow_release(old) };
                }
                unsafe { ndk_sys::ANativeWindow_acquire(win) };
                *cur_win = Some(win);
                Ok(())
            }
        }
    }

    /// Waits for GPU idle (Vulkan) and destroys the window surface before releasing `ANativeWindow`.
    pub fn suspend(&mut self) {
        match &mut self.state {
            BackendState::Wgpu { surface, win, .. } => {
                if let Some(wg) = self.gl.as_wgpu() {
                    let _ = wg.device.poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    });
                }
                *surface = None;
                if let Some(w) = win.take() {
                    unsafe { ndk_sys::ANativeWindow_release(w) };
                }
            }
            BackendState::Gl { surface, win } => {
                surface.suspend();
                if let Some(w) = win.take() {
                    unsafe { ndk_sys::ANativeWindow_release(w) };
                }
            }
        }
    }

    pub fn has_surface(&self) -> bool {
        match &self.state {
            BackendState::Wgpu { surface, win, .. } => surface.is_some() && win.is_some(),
            BackendState::Gl { surface, win } => surface.has_surface() && win.is_some(),
        }
    }

    /// Toggles swapchain alpha compositing on Android Vulkan: `Opaque` for Library/Reader (zero
    /// alpha-blend cost on HWC/DPU), `PreMultiplied`/`Inherit` ONLY while a hardware `SurfaceView`
    /// video overlay renders underneath.
    pub fn set_transparent(&mut self, want: bool) {
        if let BackendState::Wgpu { adapter, surface, config, transparent, .. } = &mut self.state {
            if *transparent == want {
                return;
            }
            *transparent = want;
            if let (Some(surf), Some(wg)) = (surface.as_ref(), self.gl.as_wgpu()) {
                let caps = surf.get_capabilities(adapter);
                let new_alpha = pick_alpha_mode(&caps, want);
                if config.alpha_mode != new_alpha {
                    let _ = wg.device.poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    });
                    config.alpha_mode = new_alpha;
                    surf.configure(&wg.device, config);
                    log::info!(
                        "Android wgpu surface alpha_mode -> {:?} (transparent={want})",
                        config.alpha_mode
                    );
                }
            }
        }
    }

    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    pub fn graphics_label(&self) -> String {
        match &self.state {
            BackendState::Wgpu { backend, .. } => format!("{:?} ({})", backend, self.adapter_name),
            BackendState::Gl { .. } => format!("OpenGL ES 3 ({})", self.adapter_name),
        }
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn gpu_tier(&self) -> manga_platform::GlassTier {
        self.gpu_tier
    }

    pub fn wgpu_host(&self) -> Option<holo_rtx_player::engine::WgpuHost> {
        match (&self.state, self.gl.as_wgpu()) {
            (BackendState::Wgpu { backend, .. }, Some(wg)) => Some(holo_rtx_player::engine::WgpuHost {
                device: wg.device.clone(),
                queue: wg.queue.clone(),
                backend: *backend,
            }),
            _ => None,
        }
    }

    /// Current surface dimensions in pixels, reconfiguring the Vulkan swapchain if resized.
    pub fn size(&mut self) -> (i32, i32) {
        match &mut self.state {
            BackendState::Wgpu { surface, config, win, .. } => {
                let Some(w_ptr) = *win else {
                    return (config.width as i32, config.height as i32);
                };
                let w = unsafe { ndk_sys::ANativeWindow_getWidth(w_ptr) }.max(1) as u32;
                let h = unsafe { ndk_sys::ANativeWindow_getHeight(w_ptr) }.max(1) as u32;
                if (w, h) != (config.width, config.height) {
                    config.width = w;
                    config.height = h;
                    if let (Some(s), Some(wg)) = (surface.as_ref(), self.gl.as_wgpu()) {
                        s.configure(&wg.device, config);
                    }
                }
                (w as i32, h as i32)
            }
            BackendState::Gl { surface, .. } => surface.size(),
        }
    }

    /// Begins a frame on either Vulkan or direct native GLES3.
    pub fn begin_frame(&mut self) -> Option<FrameToken> {
        match &mut self.state {
            BackendState::Wgpu { surface, config, win, .. } => {
                let w_ptr = (*win)?;
                let w = unsafe { ndk_sys::ANativeWindow_getWidth(w_ptr) }.max(1) as u32;
                let h = unsafe { ndk_sys::ANativeWindow_getHeight(w_ptr) }.max(1) as u32;
                let wg = self.gl.as_wgpu()?;
                let s = surface.as_ref()?;
                if (w, h) != (config.width, config.height) {
                    config.width = w;
                    config.height = h;
                    s.configure(&wg.device, config);
                }
                let t0 = self.sub_perf.borrow_mut().poll().then(std::time::Instant::now);
                let frame = match s.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        s.configure(&wg.device, config);
                        match s.get_current_texture() {
                            wgpu::CurrentSurfaceTexture::Success(frame)
                            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                let t1 = t0.map(|s0| {
                    let now = std::time::Instant::now();
                    self.sub_perf.borrow_mut().acquire_us += now.duration_since(s0).as_micros() as u64;
                    now
                });
                let view = frame.texture.create_view(&Default::default());
                if let Some(s1) = t1 {
                    self.sub_perf.borrow_mut().view_us += s1.elapsed().as_micros() as u64;
                }
                wg.begin_frame();
                Some(FrameToken::Wgpu { frame, view, width: w, height: h })
            }
            BackendState::Gl { surface, .. } => {
                if !surface.has_surface() {
                    return None;
                }
                let (w, h) = surface.size();
                if w <= 0 || h <= 0 {
                    return None;
                }
                Some(FrameToken::Gl)
            }
        }
    }

    /// Submits (Vulkan) and presents/swaps the current frame.
    pub fn present(&self, token: FrameToken) {
        match (token, &self.state) {
            (FrameToken::Wgpu { frame, view, width, height }, BackendState::Wgpu { .. }) => {
                if let Some(wg) = self.gl.as_wgpu() {
                    let t0 = self.sub_perf.borrow().on.then(std::time::Instant::now);
                    wg.finish(&view, (width, height));
                    let t1 = t0.map(|s0| {
                        let now = std::time::Instant::now();
                        self.sub_perf.borrow_mut().finish_us += now.duration_since(s0).as_micros() as u64;
                        now
                    });
                    wg.queue.present(frame);
                    if let Some(s1) = t1 {
                        let mut sp = self.sub_perf.borrow_mut();
                        sp.present_us += s1.elapsed().as_micros() as u64;
                        sp.frames += 1;
                        sp.flush_if_due("vk");
                    }
                }
            }
            (FrameToken::Gl, BackendState::Gl { surface, .. }) => {
                let t0 = self.sub_perf.borrow_mut().poll().then(std::time::Instant::now);
                if let Err(e) = surface.swap() {
                    log::warn!("GlSurface swap failed: {e}");
                }
                if let Some(s0) = t0 {
                    let mut sp = self.sub_perf.borrow_mut();
                    sp.present_us += s0.elapsed().as_micros() as u64;
                    sp.frames += 1;
                    sp.flush_if_due("gl");
                }
            }
            _ => {}
        }
    }

    /// Sets EGL swap interval on the GLES3 fallback backend (no-op on Vulkan).
    pub fn set_swap_interval(&self, interval: i32) -> bool {
        match &self.state {
            BackendState::Gl { surface, .. } => surface.set_swap_interval(interval),
            BackendState::Wgpu { .. } => false,
        }
    }

    /// Requests a display refresh rate on Android 11+ (API 30+); no-op on older API levels.
    /// On Android 12+ (API 31+), prefers `ANativeWindow_setFrameRateWithChangeStrategy` with
    /// `ONLY_IF_SEAMLESS` (0) so LTPO/ARR panels switch smoothly to exact video cadence (24/30/48/60 Hz).
    pub fn set_frame_rate_with(&self, hz: f32, compatibility: i32) {
        type SetFrameRateStratFn = unsafe extern "C" fn(*mut ANativeWindow, f32, i8, i8) -> i32;
        type SetFrameRateFn = unsafe extern "C" fn(*mut ANativeWindow, f32, i8) -> i32;
        static FN_STRAT: OnceLock<Option<SetFrameRateStratFn>> = OnceLock::new();
        static FN_BASIC: OnceLock<Option<SetFrameRateFn>> = OnceLock::new();
        let win = match &self.state {
            BackendState::Wgpu { win, .. } | BackendState::Gl { win, .. } => *win,
        };
        let Some(win) = win else { return };
        let f_strat = *FN_STRAT.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            let handle = if lib.is_null() { libc::RTLD_DEFAULT } else { lib };
            let ptr = libc::dlsym(handle, c"ANativeWindow_setFrameRateWithChangeStrategy".as_ptr());
            (!ptr.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRateStratFn>(ptr))
        });
        if let Some(set_rate_strat) = f_strat {
            let rc = unsafe {
                // ANATIVEWINDOW_CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS = 0
                set_rate_strat(win, hz, compatibility as i8, 0)
            };
            log::info!("display: ANativeWindow_setFrameRateWithChangeStrategy({hz:.2} Hz, compat={compatibility}) -> {rc}");
            return;
        }
        let f = *FN_BASIC.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            let handle = if lib.is_null() { libc::RTLD_DEFAULT } else { lib };
            let ptr = libc::dlsym(handle, c"ANativeWindow_setFrameRate".as_ptr());
            (!ptr.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRateFn>(ptr))
        });
        if let Some(set_rate) = f {
            let rc = unsafe {
                set_rate(win, hz, compatibility as i8)
            };
            log::info!("display: ANativeWindow_setFrameRate({hz:.2} Hz, compat={compatibility}) -> {rc}");
        }
    }
}

impl Drop for WgpuSurface {
    fn drop(&mut self) {
        self.suspend();
    }
}
