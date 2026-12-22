//! Pure Rust XLSR 4x Super-Resolution Engine using LiteRT C API: the GPU delegate by default, the
//! Qualcomm QNN NPU delegate when its files were downloaded (optional), the CPU as a last resort.
//!
//! Dynamically loads `libtensorflowlite_jni.so` (LiteRT 1.4.2) and `libQnnTFLiteDelegate.so`
//! (QNN 2.51.0, downloaded with the QNN runtime) via `libc::dlopen`/`dlsym`, embeds 8-bit `xlsr_w8a8.tflite` and
//! `real_esrgan_general_x4v3_w8a8.tflite` files that this project converted from the original BSD-3-Clause
//! releases with open-source tools (see `tools/convert-models/`), each `128x128 -> 512x512`, and executes overlap-tiled 4x upscaling directly on the
//! Snapdragon Hexagon HTP NPU (with automatic LiteRT XNNPACK CPU fallback).

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static REAL_ESRGAN_W8A8_MODEL: &[u8] = include_bytes!("../assets/real_esrgan_general_x4v3_w8a8.tflite");
static XLSR_W8A8_MODEL: &[u8] = include_bytes!("../assets/xlsr_w8a8.tflite");

const TILE: usize = 128;
const OVERLAP: usize = 8;
const STRIDE: usize = TILE - 2 * OVERLAP; // 112
const SCALE: usize = 4;
const OUT_TILE: usize = TILE * SCALE; // 512

const K_TFLITE_OK: c_int = 0;
const K_TFLITE_UINT8: c_int = 3;

const K_QNN_BACKEND_HTP: c_int = 2;
const K_QNN_HTP_BURST: c_int = 2;
const K_QNN_HTP_PERF_CTRL_AUTO: c_int = 1;
const K_QNN_HTP_PRECISION_QUANTIZED: c_int = 0;
const K_QNN_HTP_OPT_FOR_INFERENCE: c_int = 0;
const K_QNN_LOG_ERROR: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateGpuBackendOptions {
    precision: c_int,
    performance_mode: c_int,
    kernel_repo_dir: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateHtpBackendOptions {
    performance_mode: c_int,
    perf_ctrl_strategy: c_int,
    precision: c_int,
    pd_session: c_int,
    optimization_strategy: c_int,
    use_conv_hmx: u8,
    use_fold_relu: u8,
    vtcm_size: u32,
    num_hvx_threads: u32,
    device_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateDspBackendOptions {
    performance_mode: c_int,
    perf_ctrl_strategy: c_int,
    pd_session: c_int,
    encoding: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateIrBackendOptions {
    output_path: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateOpPackageOptions {
    num_op_package_infos: c_int,
    op_package_infos: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQnnDelegateSkipOption {
    skip_delegate_ops: *const c_int,
    skip_delegate_ops_nr: u32,
    skip_delegate_node_ids: *const c_int,
    skip_delegate_node_ids_nr: u32,
}

/// Byte-exact `aarch64-linux-android` mirror of `TfLiteQnnDelegateOptions` (192 bytes, align 8).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TfLiteQnnDelegateOptions {
    backend_type: c_int,
    library_path: *const c_char,
    skel_library_dir: *const c_char,
    gpu_options: TfLiteQnnDelegateGpuBackendOptions,
    htp_options: TfLiteQnnDelegateHtpBackendOptions,
    dsp_options: TfLiteQnnDelegateDspBackendOptions,
    ir_options: TfLiteQnnDelegateIrBackendOptions,
    log_level: c_int,
    profiling: c_int,
    op_package_options: TfLiteQnnDelegateOpPackageOptions,
    tensor_dump_output_path: *const c_char,
    cache_dir: *const c_char,
    model_token: *const c_char,
    skip_options: TfLiteQnnDelegateSkipOption,
    graph_priority: c_int,
}

/// LiteRT's GPU delegate options (`tensorflow/lite/delegates/gpu/delegate_options.h`).
#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteGpuDelegateOptionsV2 {
    is_precision_loss_allowed: i32,
    inference_preference: i32,
    inference_priority1: i32,
    inference_priority2: i32,
    inference_priority3: i32,
    experimental_flags: i64,
    max_delegated_partitions: i32,
    serialization_dir: *const c_char,
    model_token: *const c_char,
    first_delegate_node_index: c_int,
    last_delegate_node_index: c_int,
    gpu_invoke_loop_times: c_int,
}

const GPU_SUSTAINED_SPEED: i32 = 1;
const GPU_FLAG_ENABLE_QUANT: i64 = 1 << 0;
const GPU_FLAG_ENABLE_SERIALIZATION: i64 = 1 << 3;

#[derive(Clone, Debug, Default)]
pub struct RuntimeConfig {
    pub native_lib_dir: String,
    pub npu_lib_dir: String,
    pub cache_dir: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpscaleBackend {
    Unavailable,
    LiteRtCpu,
    LiteRtGpu,
    QualcommQnnNpu,
}

/// The order to try: the AI chip only when its Qualcomm files were downloaded (it is
/// optional), then the graphics chip (Google's open-source LiteRT GPU delegate), then the CPU.
fn backend_order(npu_downloaded: bool) -> Vec<UpscaleBackend> {
    let mut v = Vec::new();
    if npu_downloaded {
        v.push(UpscaleBackend::QualcommQnnNpu);
    }
    v.push(UpscaleBackend::LiteRtGpu);
    v.push(UpscaleBackend::LiteRtCpu);
    v
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TfLiteQuantizationParams {
    scale: f32,
    zero_point: i32,
}

struct LiteRtFns {
    _lib: *mut c_void,
    model_create: unsafe extern "C" fn(*const c_void, usize) -> *mut c_void,
    model_delete: unsafe extern "C" fn(*mut c_void),
    options_create: unsafe extern "C" fn() -> *mut c_void,
    options_delete: unsafe extern "C" fn(*mut c_void),
    options_set_num_threads: unsafe extern "C" fn(*mut c_void, i32),
    options_add_delegate: unsafe extern "C" fn(*mut c_void, *mut c_void),
    interpreter_create: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    interpreter_delete: unsafe extern "C" fn(*mut c_void),
    allocate_tensors: unsafe extern "C" fn(*mut c_void) -> c_int,
    invoke: unsafe extern "C" fn(*mut c_void) -> c_int,
    get_input_tensor: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    get_output_tensor: unsafe extern "C" fn(*const c_void, i32) -> *const c_void,
    tensor_type: unsafe extern "C" fn(*const c_void) -> c_int,
    tensor_byte_size: unsafe extern "C" fn(*const c_void) -> usize,
    tensor_quant_params: unsafe extern "C" fn(*const c_void) -> TfLiteQuantizationParams,
    tensor_copy_from: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> c_int,
    tensor_copy_to: unsafe extern "C" fn(*const c_void, *mut c_void, usize) -> c_int,
}

struct Engine {
    cfg: RuntimeConfig,
    fns: Option<LiteRtFns>,
    model: *mut c_void,
    interpreter: *mut c_void,
    delegate: *mut c_void,
    delegate_delete: Option<unsafe extern "C" fn(*mut c_void)>,
    backend: UpscaleBackend,
    desired_realesrgan: bool,
    loaded_realesrgan: bool,
    // Keep C strings alive while a delegate is active
    _keep_alive: Vec<CString>,
    in_buf: Vec<u8>,
    out_buf: Vec<u8>,
    out_lut: [u8; 256],
    in_is_f32: bool,
    status_detail: String,
}

unsafe impl Send for Engine {}

impl Engine {
    fn empty(cfg: RuntimeConfig) -> Self {
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = i as u8;
        }
        Self {
            cfg,
            fns: None,
            model: std::ptr::null_mut(),
            interpreter: std::ptr::null_mut(),
            delegate: std::ptr::null_mut(),
            delegate_delete: None,
            backend: UpscaleBackend::Unavailable,
            desired_realesrgan: true,
            loaded_realesrgan: true,
            _keep_alive: Vec::new(),
            in_buf: vec![0u8; TILE * TILE * 3],
            out_buf: vec![0u8; OUT_TILE * OUT_TILE * 3],
            out_lut: lut,
            in_is_f32: false,
            status_detail: "Not initialized".into(),
        }
    }

    fn teardown_interpreter(&mut self) {
        if let Some(ref fns) = self.fns {
            unsafe {
                if !self.interpreter.is_null() {
                    (fns.interpreter_delete)(self.interpreter);
                    self.interpreter = std::ptr::null_mut();
                }
                if !self.delegate.is_null() {
                    if let Some(del) = self.delegate_delete {
                        del(self.delegate);
                    }
                    self.delegate = std::ptr::null_mut();
                }
                if !self.model.is_null() {
                    (fns.model_delete)(self.model);
                    self.model = std::ptr::null_mut();
                }
            }
        }
        self._keep_alive.clear();
        self.backend = UpscaleBackend::Unavailable;
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if !self.interpreter.is_null() && self.loaded_realesrgan == self.desired_realesrgan {
            return Ok(());
        }
        if !self.interpreter.is_null() {
            self.teardown_interpreter();
        }
        if self.fns.is_none() {
            self.fns = Some(load_litert_fns(&self.cfg.native_lib_dir)?);
        }
        let use_realesrgan = self.desired_realesrgan;
        let model_bytes = if use_realesrgan { REAL_ESRGAN_W8A8_MODEL } else { XLSR_W8A8_MODEL };
        let model_name = if use_realesrgan { "Real-ESRGAN-General-x4v3" } else { "XLSR" };
        let token_str = if use_realesrgan { "realesrgan_general_x4v3_v067" } else { "xlsr_w8a8_v067" };

        let fns = self.fns.as_ref().unwrap();
        let model = unsafe {
            (fns.model_create)(model_bytes.as_ptr().cast(), model_bytes.len())
        };
        if model.is_null() {
            self.status_detail = format!("Failed to load embedded {model_name}");
            return Err(self.status_detail.clone());
        }
        self.model = model;
        self.loaded_realesrgan = use_realesrgan;

        let npu_downloaded = !self.cfg.npu_lib_dir.is_empty()
            && ["libQnnHtp.so", "libQnnTFLiteDelegate.so"].iter().all(|f| Path::new(&self.cfg.npu_lib_dir).join(f).is_file());
        let order = backend_order(npu_downloaded);
        for backend in order {
            let made = match backend {
                UpscaleBackend::QualcommQnnNpu => try_create_qnn_delegate(&self.cfg, token_str),
                UpscaleBackend::LiteRtGpu => try_create_gpu_delegate(&self.cfg, token_str),
                _ => break,
            };
            let Some((del, del_fn, keep)) = made else { continue };
            let opts = unsafe { (fns.options_create)() };
            unsafe { (fns.options_add_delegate)(opts, del) };
            let interp = unsafe { (fns.interpreter_create)(self.model, opts) };
            unsafe { (fns.options_delete)(opts) };
            if !interp.is_null() && unsafe { (fns.allocate_tensors)(interp) } == K_TFLITE_OK {
                let chip = if backend == UpscaleBackend::LiteRtGpu { "LiteRT GPU" } else { "Qualcomm QNN HTP NPU" };
                self.interpreter = interp;
                self.delegate = del;
                self.delegate_delete = Some(del_fn);
                self._keep_alive = keep;
                self.backend = backend;
                self.configure_tensor_buffers();
                self.status_detail = format!("{chip} ({model_name}) active");
                log::info!("{model_name} 4x Upscaler initialized on {chip}");
                return Ok(());
            }
            if !interp.is_null() {
                unsafe { (fns.interpreter_delete)(interp) };
            }
            unsafe { del_fn(del) };
            log::warn!("{backend:?} init failed — trying the next one");
        }

        // Universal fallback: LiteRT 4-thread CPU XNNPACK
        let opts = unsafe { (fns.options_create)() };
        unsafe { (fns.options_set_num_threads)(opts, 4) };
        let interp = unsafe { (fns.interpreter_create)(self.model, opts) };
        unsafe { (fns.options_delete)(opts) };
        if interp.is_null() || unsafe { (fns.allocate_tensors)(interp) } != K_TFLITE_OK {
            if !interp.is_null() {
                unsafe { (fns.interpreter_delete)(interp) };
            }
            self.teardown_interpreter();
            self.status_detail = "LiteRT interpreter creation failed".into();
            return Err(self.status_detail.clone());
        }
        self.interpreter = interp;
        self.backend = UpscaleBackend::LiteRtCpu;
        self.configure_tensor_buffers();
        self.status_detail = format!("LiteRT CPU ({model_name}) active");
        log::info!("{model_name} 4x Upscaler initialized on LiteRT CPU");
        Ok(())
    }

    fn configure_tensor_buffers(&mut self) {
        let Some(ref fns) = self.fns else { return };
        if self.interpreter.is_null() {
            return;
        }
        unsafe {
            let in_t = (fns.get_input_tensor)(self.interpreter, 0);
            let ty = (fns.tensor_type)(in_t);
            let in_bytes = (fns.tensor_byte_size)(in_t);
            let out_t = (fns.get_output_tensor)(self.interpreter, 0);
            let out_bytes = (fns.tensor_byte_size)(out_t);
            let qp = (fns.tensor_quant_params)(out_t);
            self.in_is_f32 = ty != K_TFLITE_UINT8;
            if in_bytes > self.in_buf.len() {
                self.in_buf.resize(in_bytes, 0);
            }
            if out_bytes > self.out_buf.len() {
                self.out_buf.resize(out_bytes, 0);
            }
            if qp.scale > 0.0 {
                for i in 0..256usize {
                    self.out_lut[i] = ((i as f32 - qp.zero_point as f32) * qp.scale * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            } else {
                for i in 0..256usize {
                    self.out_lut[i] = i as u8;
                }
            }
            log::info!(
                "SR tensors configured: type={ty}, in={in_bytes}B, out={out_bytes}B, out_scale={:.6}, out_zp={}",
                qp.scale,
                qp.zero_point
            );
        }
    }

    fn upscale_rgba(&mut self, w: u32, h: u32, rgba: &[u8], use_realesrgan: bool) -> Option<(u32, u32, Vec<u8>)> {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return None;
        }
        if w.max(h) >= 2600 {
            return None;
        }
        self.desired_realesrgan = use_realesrgan;
        if let Err(e) = self.ensure_loaded() {
            log::warn!("Upscaler unavailable: {e}");
            return None;
        }

        // Preserve full native pixels up to 1536px (so 836x1200/1080x1536 manga pages are NEVER blurred first!);
        // only fit giant >1536px inputs so 4x output stays within <= 6144px OpenGL texture limits.
        let (src_w, src_h, owned_src);
        let src: &[u8] = if w.max(h) > 1536 {
            let s = 1536.0 / w.max(h) as f32;
            let nw = ((w as f32 * s).round() as u32).max(1);
            let nh = ((h as f32 * s).round() as u32).max(1);
            owned_src = resize_rgba_bilinear(rgba, w, h, nw, nh);
            src_w = nw;
            src_h = nh;
            &owned_src
        } else {
            src_w = w;
            src_h = h;
            rgba
        };

        let tx_starts = tile_starts(src_w as usize);
        let ty_starts = tile_starts(src_h as usize);
        let tile_count = tx_starts.len() * ty_starts.len();

        let ow = src_w as usize * SCALE;
        let oh = src_h as usize * SCALE;
        let mut out_rgba = vec![255u8; ow * oh * 4];
        let t0 = Instant::now();

        let fns = self.fns.as_ref()?;
        let in_t = unsafe { (fns.get_input_tensor)(self.interpreter, 0) };
        let out_t = unsafe { (fns.get_output_tensor)(self.interpreter, 0) };
        if in_t.is_null() || out_t.is_null() {
            return None;
        }

        for &ty in &ty_starts {
            for &tx in &tx_starts {
                for y in 0..TILE {
                    let sy = (ty + y).min(src_h as usize - 1);
                    let row_off = sy * src_w as usize;
                    for x in 0..TILE {
                        let sx = (tx + x).min(src_w as usize - 1);
                        let si = (row_off + sx) * 4;
                        let di = (y * TILE + x) * 3;
                        self.in_buf[di] = src[si];
                        self.in_buf[di + 1] = src[si + 1];
                        self.in_buf[di + 2] = src[si + 2];
                    }
                }

                let rc_in = unsafe {
                    (fns.tensor_copy_from)(
                        in_t,
                        self.in_buf.as_ptr().cast(),
                        TILE * TILE * 3,
                    )
                };
                if rc_in != K_TFLITE_OK {
                    return None;
                }
                if unsafe { (fns.invoke)(self.interpreter) } != K_TFLITE_OK {
                    return None;
                }
                let rc_out = unsafe {
                    (fns.tensor_copy_to)(
                        out_t,
                        self.out_buf.as_mut_ptr().cast(),
                        OUT_TILE * OUT_TILE * 3,
                    )
                };
                if rc_out != K_TFLITE_OK {
                    return None;
                }

                let x0 = if tx > 0 { tx + OVERLAP } else { 0 };
                let y0 = if ty > 0 { ty + OVERLAP } else { 0 };
                let x1 = (tx + TILE).min(src_w as usize);
                let y1 = (ty + TILE).min(src_h as usize);

                for oy in (y0 * SCALE)..(y1 * SCALE) {
                    let tile_y = oy - ty * SCALE;
                    let src_row = tile_y * OUT_TILE;
                    let dst_row = oy * ow;
                    for ox in (x0 * SCALE)..(x1 * SCALE) {
                        let tile_x = ox - tx * SCALE;
                        let si = (src_row + tile_x) * 3;
                        let di = (dst_row + ox) * 4;
                        out_rgba[di] = self.out_lut[self.out_buf[si] as usize];
                        out_rgba[di + 1] = self.out_lut[self.out_buf[si + 1] as usize];
                        out_rgba[di + 2] = self.out_lut[self.out_buf[si + 2] as usize];
                        out_rgba[di + 3] = 255;
                    }
                }
            }
        }

        let elapsed = t0.elapsed().as_secs_f32() * 1000.0;
        let model_tag = if self.loaded_realesrgan { "RealESRGAN" } else { "XLSR" };
        log::info!(
            "{} {:?}: {}x{} -> {}x{} in {:.1}ms ({} tiles, {:.2}ms/tile)",
            model_tag,
            self.backend,
            w,
            h,
            ow,
            oh,
            elapsed,
            tile_count,
            elapsed / tile_count.max(1) as f32
        );
        Some((ow as u32, oh as u32, out_rgba))
    }
}

static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();

static PATHS: manga_core::npu_paths::PathsHolder = manga_core::npu_paths::PathsHolder::new();

/// Records where the runtime libraries live. Never takes the engine lock (the
/// upscale thread holds it for a whole GPU load), so the render worker cannot
/// get stuck behind it. Returns true when the paths changed: the caller must
/// queue a reload on the upscale thread, which picks the new paths up there.
pub fn init_paths(native_lib_dir: String, npu_lib_dir: String, cache_dir: String) -> bool {
    use manga_core::npu_paths::{NpuPaths, PathsChange};
    let paths = NpuPaths { native_lib_dir, npu_lib_dir, cache_dir };
    match PATHS.set(paths.clone()) {
        PathsChange::First => {
            let cfg = RuntimeConfig {
                native_lib_dir: paths.native_lib_dir,
                npu_lib_dir: paths.npu_lib_dir,
                cache_dir: paths.cache_dir,
            };
            let _ = ENGINE.set(Mutex::new(Engine::empty(cfg)));
            false
        }
        PathsChange::Same => false,
        PathsChange::Changed => true,
    }
}

/// Copies the latest paths into the engine (called on the upscale thread, with
/// the engine lock held). A different runtime library folder needs a fresh load.
fn adopt_paths(eng: &mut Engine) {
    if let Some(p) = PATHS.get() {
        if p.native_lib_dir != eng.cfg.native_lib_dir {
            eng.fns = None;
        }
        eng.cfg = RuntimeConfig {
            native_lib_dir: p.native_lib_dir,
            npu_lib_dir: p.npu_lib_dir,
            cache_dir: p.cache_dir,
        };
    }
}

pub fn reload_backend() -> UpscaleBackend {
    let Some(m) = ENGINE.get() else {
        return UpscaleBackend::Unavailable;
    };
    let Ok(mut eng) = m.lock() else {
        return UpscaleBackend::Unavailable;
    };
    eng.teardown_interpreter();
    adopt_paths(&mut eng);
    let _ = eng.ensure_loaded();
    eng.backend
}

pub fn active_backend() -> UpscaleBackend {
    let Some(m) = ENGINE.get() else {
        return UpscaleBackend::Unavailable;
    };
    let Ok(mut eng) = m.lock() else {
        return UpscaleBackend::Unavailable;
    };
    if eng.backend == UpscaleBackend::Unavailable {
        let _ = eng.ensure_loaded();
    }
    eng.backend
}

pub fn upscale_page_rgba(w: u32, h: u32, rgba: &[u8], use_realesrgan: bool) -> Option<(u32, u32, Vec<u8>)> {
    let m = ENGINE.get()?;
    let mut eng = m.lock().ok()?;
    eng.upscale_rgba(w, h, rgba, use_realesrgan)
}

fn tile_starts(n: usize) -> Vec<usize> {
    if n <= TILE {
        return vec![0];
    }
    let mut out = Vec::new();
    let mut x = 0usize;
    loop {
        if x + TILE >= n {
            out.push(n - TILE);
            break;
        }
        out.push(x);
        x += STRIDE;
    }
    out
}

fn resize_rgba_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![255u8; (dw * dh * 4) as usize];
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;
    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = fy - y0 as f32;
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = fx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let di = ((y * dw + x) * 4) as usize;
            for c in 0..3 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                dst[di + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = 255;
        }
    }
    dst
}

fn dlopen_path(path: &str, flags: c_int) -> *mut c_void {
    let Ok(c) = CString::new(path) else {
        return std::ptr::null_mut();
    };
    unsafe { libc::dlopen(c.as_ptr(), flags) }
}

unsafe fn dlsym_fn<T: Copy>(lib: *mut c_void, name: &str) -> Result<T, String> {
    let c = CString::new(name).map_err(|_| name.to_string())?;
    let sym = unsafe { libc::dlsym(lib, c.as_ptr()) };
    if sym.is_null() {
        let err = unsafe {
            let p = libc::dlerror();
            if p.is_null() { "null".into() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        return Err(format!("missing symbol {name}: {err}"));
    }
    Ok(unsafe { std::mem::transmute_copy(&sym) })
}

fn load_litert_fns(native_lib_dir: &str) -> Result<LiteRtFns, String> {
    let candidates = [
        if native_lib_dir.is_empty() {
            String::new()
        } else {
            format!("{native_lib_dir}/libtensorflowlite_jni.so")
        },
        "libtensorflowlite_jni.so".into(),
    ];
    let mut lib = std::ptr::null_mut();
    for path in &candidates {
        if !path.is_empty() {
            lib = dlopen_path(path, libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !lib.is_null() {
                break;
            }
        }
    }
    if lib.is_null() {
        return Err("libtensorflowlite_jni.so could not be loaded".into());
    }
    unsafe {
        Ok(LiteRtFns {
            _lib: lib,
            model_create: dlsym_fn(lib, "TfLiteModelCreate")?,
            model_delete: dlsym_fn(lib, "TfLiteModelDelete")?,
            options_create: dlsym_fn(lib, "TfLiteInterpreterOptionsCreate")?,
            options_delete: dlsym_fn(lib, "TfLiteInterpreterOptionsDelete")?,
            options_set_num_threads: dlsym_fn(lib, "TfLiteInterpreterOptionsSetNumThreads")?,
            options_add_delegate: dlsym_fn(lib, "TfLiteInterpreterOptionsAddDelegate")?,
            interpreter_create: dlsym_fn(lib, "TfLiteInterpreterCreate")?,
            interpreter_delete: dlsym_fn(lib, "TfLiteInterpreterDelete")?,
            allocate_tensors: dlsym_fn(lib, "TfLiteInterpreterAllocateTensors")?,
            invoke: dlsym_fn(lib, "TfLiteInterpreterInvoke")?,
            get_input_tensor: dlsym_fn(lib, "TfLiteInterpreterGetInputTensor")?,
            get_output_tensor: dlsym_fn(lib, "TfLiteInterpreterGetOutputTensor")?,
            tensor_type: dlsym_fn(lib, "TfLiteTensorType")?,
            tensor_byte_size: dlsym_fn(lib, "TfLiteTensorByteSize")?,
            tensor_quant_params: dlsym_fn(lib, "TfLiteTensorQuantizationParams")?,
            tensor_copy_from: dlsym_fn(lib, "TfLiteTensorCopyFromBuffer")?,
            tensor_copy_to: dlsym_fn(lib, "TfLiteTensorCopyToBuffer")?,
        })
    }
}

#[cfg(feature = "appstore")]
fn try_create_qnn_delegate(
    _cfg: &RuntimeConfig,
    _token_str: &str,
) -> Option<(
    *mut c_void,
    unsafe extern "C" fn(*mut c_void),
    Vec<CString>,
)> {
    None
}

#[cfg(not(feature = "appstore"))]
fn try_create_qnn_delegate(
    cfg: &RuntimeConfig,
    token_str: &str,
) -> Option<(
    *mut c_void,
    unsafe extern "C" fn(*mut c_void),
    Vec<CString>,
)> {
    // Require QNN HTP runtime either in npu_lib_dir or native_lib_dir
    let qnn_dir = [cfg.npu_lib_dir.as_str(), cfg.native_lib_dir.as_str()]
        .into_iter()
        .find(|d| !d.is_empty() && Path::new(d).join("libQnnHtp.so").is_file())?;

    // Expose extracted Qualcomm Skel/Stub/Prepare libraries to CDSP & dynamic linker before QNN opens
    let adsp = format!("{qnn_dir};/vendor/dsp/cdsp;/vendor/lib/rfsa/adsp;/system/lib/rfsa/adsp;/dsp");
    let ld = format!(
        "{qnn_dir}:{}:/vendor/lib64:/system/lib64",
        cfg.native_lib_dir
    );
    if let (Ok(k), Ok(v)) = (CString::new("ADSP_LIBRARY_PATH"), CString::new(adsp)) {
        unsafe { libc::setenv(k.as_ptr(), v.as_ptr(), 1) };
    }
    if let (Ok(k), Ok(v)) = (CString::new("LD_LIBRARY_PATH"), CString::new(ld)) {
        unsafe { libc::setenv(k.as_ptr(), v.as_ptr(), 1) };
    }

    // Preload QNN shared objects with RTLD_GLOBAL so libQnnTFLiteDelegate finds them immediately
    for name in ["libQnnSystem.so", "libQnnHtpPrepare.so", "libQnnHtp.so"] {
        let p = format!("{qnn_dir}/{name}");
        if Path::new(&p).is_file() {
            let h = dlopen_path(&p, libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if h.is_null() {
                let err = unsafe {
                    let ptr = libc::dlerror();
                    if ptr.is_null() { "unknown".into() } else { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
                };
                log::warn!("QNN preload {p} failed: {err}");
            }
        }
    }

    // Qualcomm's delegate is downloaded next to the QNN runtime; it is not packed into the APK.
    let del_path = [qnn_dir, cfg.native_lib_dir.as_str()]
        .into_iter()
        .filter(|d| !d.is_empty())
        .map(|d| format!("{d}/libQnnTFLiteDelegate.so"))
        .find(|p| Path::new(p).is_file())
        .unwrap_or_else(|| "libQnnTFLiteDelegate.so".into());
    let lib = dlopen_path(&del_path, libc::RTLD_NOW | libc::RTLD_LOCAL);
    if lib.is_null() {
        log::warn!("libQnnTFLiteDelegate.so not loaded from {del_path}");
        return None;
    }

    let opts_default: unsafe extern "C" fn() -> TfLiteQnnDelegateOptions =
        unsafe { dlsym_fn(lib, "TfLiteQnnDelegateOptionsDefault") }.ok()?;
    let create_fn: unsafe extern "C" fn(*const TfLiteQnnDelegateOptions) -> *mut c_void =
        unsafe { dlsym_fn(lib, "TfLiteQnnDelegateCreate") }.ok()?;
    let delete_fn: unsafe extern "C" fn(*mut c_void) =
        unsafe { dlsym_fn(lib, "TfLiteQnnDelegateDelete") }.ok()?;

    let mut opts = unsafe { opts_default() };
    let mut keep = Vec::new();

    let htp_so = CString::new(format!("{qnn_dir}/libQnnHtp.so")).ok()?;
    let skel_dir = CString::new(qnn_dir).ok()?;
    let cache_dir = CString::new(cfg.cache_dir.as_str()).ok()?;
    let token = CString::new(token_str).ok()?;

    opts.backend_type = K_QNN_BACKEND_HTP;
    opts.library_path = htp_so.as_ptr();
    opts.skel_library_dir = skel_dir.as_ptr();
    opts.htp_options.performance_mode = K_QNN_HTP_BURST;
    opts.htp_options.perf_ctrl_strategy = K_QNN_HTP_PERF_CTRL_AUTO;
    opts.htp_options.precision = K_QNN_HTP_PRECISION_QUANTIZED;
    opts.htp_options.optimization_strategy = K_QNN_HTP_OPT_FOR_INFERENCE;
    opts.htp_options.use_conv_hmx = 1;
    opts.htp_options.use_fold_relu = 1;
    opts.log_level = K_QNN_LOG_ERROR;
    if !cfg.cache_dir.is_empty() {
        let _ = std::fs::create_dir_all(&cfg.cache_dir);
        opts.cache_dir = cache_dir.as_ptr();
        opts.model_token = token.as_ptr();
    }

    keep.push(htp_so);
    keep.push(skel_dir);
    keep.push(cache_dir);
    keep.push(token);

    let delegate = unsafe { create_fn(&opts) };
    if delegate.is_null() {
        log::warn!("TfLiteQnnDelegateCreate returned null (check ADSP_LIBRARY_PATH / VxxSkel)");
        return None;
    }
    Some((delegate, delete_fn, keep))
}

/// Google's open-source GPU delegate, shipped in the APK by `litert-gpu`. Compiled GPU
/// programs are kept in the cache folder so later starts are quick.
fn try_create_gpu_delegate(
    cfg: &RuntimeConfig,
    token_str: &str,
) -> Option<(*mut c_void, unsafe extern "C" fn(*mut c_void), Vec<CString>)> {
    let path = if cfg.native_lib_dir.is_empty() {
        "libtensorflowlite_gpu_jni.so".to_string()
    } else {
        format!("{}/libtensorflowlite_gpu_jni.so", cfg.native_lib_dir)
    };
    let lib = dlopen_path(&path, libc::RTLD_NOW | libc::RTLD_LOCAL);
    if lib.is_null() {
        log::warn!("libtensorflowlite_gpu_jni.so not loaded from {path}");
        return None;
    }
    let defaults: unsafe extern "C" fn() -> TfLiteGpuDelegateOptionsV2 =
        unsafe { dlsym_fn(lib, "TfLiteGpuDelegateOptionsV2Default") }.ok()?;
    let create_fn: unsafe extern "C" fn(*const TfLiteGpuDelegateOptionsV2) -> *mut c_void =
        unsafe { dlsym_fn(lib, "TfLiteGpuDelegateV2Create") }.ok()?;
    let delete_fn: unsafe extern "C" fn(*mut c_void) = unsafe { dlsym_fn(lib, "TfLiteGpuDelegateV2Delete") }.ok()?;

    let mut keep = Vec::new();
    let mut opts = unsafe { defaults() };
    opts.is_precision_loss_allowed = 1; // half precision: the pictures are 8-bit anyway
    opts.inference_preference = GPU_SUSTAINED_SPEED;
    opts.experimental_flags |= GPU_FLAG_ENABLE_QUANT;
    if !cfg.cache_dir.is_empty() {
        let dir = format!("{}/gpu", cfg.cache_dir);
        let _ = std::fs::create_dir_all(&dir);
        let dir = CString::new(dir).ok()?;
        let token = CString::new(format!("{token_str}_gpu")).ok()?;
        opts.serialization_dir = dir.as_ptr();
        opts.model_token = token.as_ptr();
        opts.experimental_flags |= GPU_FLAG_ENABLE_SERIALIZATION;
        keep.push(dir);
        keep.push(token);
    }
    let delegate = unsafe { create_fn(&opts) };
    if delegate.is_null() {
        log::warn!("TfLiteGpuDelegateV2Create returned null");
        return None;
    }
    Some((delegate, delete_fn, keep))
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<TfLiteQnnDelegateHtpBackendOptions>() == 36);
    assert!(size_of::<TfLiteQnnDelegateOptions>() == 192);
    assert!(align_of::<TfLiteQnnDelegateOptions>() == 8);
    assert!(offset_of!(TfLiteQnnDelegateOptions, backend_type) == 0);
    assert!(offset_of!(TfLiteQnnDelegateOptions, library_path) == 8);
    assert!(offset_of!(TfLiteQnnDelegateOptions, skel_library_dir) == 16);
    assert!(offset_of!(TfLiteQnnDelegateOptions, htp_options) == 40);
    assert!(offset_of!(TfLiteQnnDelegateOptions, cache_dir) == 136);
    assert!(offset_of!(TfLiteQnnDelegateOptions, model_token) == 144);
    assert!(offset_of!(TfLiteQnnDelegateOptions, graph_priority) == 184);
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn qnn_delegate_options_matches_aarch64_c_abi() {
        assert_eq!(size_of::<TfLiteQnnDelegateHtpBackendOptions>(), 36);
        assert_eq!(size_of::<TfLiteQnnDelegateOptions>(), 192);
        assert_eq!(align_of::<TfLiteQnnDelegateOptions>(), 8);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, backend_type), 0);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, library_path), 8);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, skel_library_dir), 16);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, gpu_options), 24);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, htp_options), 40);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, dsp_options), 76);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, ir_options), 96);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, log_level), 104);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, cache_dir), 136);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, model_token), 144);
        assert_eq!(offset_of!(TfLiteQnnDelegateOptions, graph_priority), 184);
    }

    #[test]
    fn gpu_delegate_options_matches_aarch64_c_abi() {
        assert_eq!(size_of::<TfLiteGpuDelegateOptionsV2>(), 72);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, inference_priority3), 16);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, experimental_flags), 24);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, max_delegated_partitions), 32);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, serialization_dir), 40);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, model_token), 48);
        assert_eq!(offset_of!(TfLiteGpuDelegateOptionsV2, gpu_invoke_loop_times), 64);
    }

    #[test]
    fn the_ai_chip_is_only_tried_once_downloaded() {
        use UpscaleBackend::*;
        assert_eq!(backend_order(false), vec![LiteRtGpu, LiteRtCpu]);
        assert_eq!(backend_order(true), vec![QualcommQnnNpu, LiteRtGpu, LiteRtCpu]);
    }

    #[test]
    fn xlsr_tile_starts_cover_edges_with_overlap() {
        assert_eq!(tile_starts(100), vec![0]);
        assert_eq!(tile_starts(128), vec![0]);
        let s = tile_starts(300);
        assert_eq!(*s.first().unwrap(), 0);
        assert_eq!(*s.last().unwrap(), 300 - 128);
        assert_eq!(XLSR_W8A8_MODEL.len(), 43912);
    }
}
