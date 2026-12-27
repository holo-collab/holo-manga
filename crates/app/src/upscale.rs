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
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static READER_EPOCH: AtomicU64 = AtomicU64::new(0);
static READER_CUR_PAGE: AtomicI32 = AtomicI32::new(0);
static READER_SCROLLING: AtomicBool = AtomicBool::new(false);
static READER_SCROLL_VEL_PX: AtomicU32 = AtomicU32::new(0);

/// Monotonic generation bumped on reader exit or chapter switch so queued/in-flight
/// mobile page-upscale jobs abort immediately instead of burning NPU/GPU/CPU battery.
pub fn reader_epoch() -> u64 {
    READER_EPOCH.load(Ordering::Acquire)
}

pub fn bump_reader_epoch() -> u64 {
    READER_EPOCH.fetch_add(1, Ordering::AcqRel) + 1
}

/// Tracks the currently visible reader page so stale queued/in-flight pages already
/// scrolled past are skipped immediately instead of burning GPU/NPU battery.
pub fn set_reader_page(idx: i32) {
    READER_CUR_PAGE.store(idx, Ordering::Release);
}

pub fn reader_page() -> i32 {
    READER_CUR_PAGE.load(Ordering::Acquire)
}

/// Tracks active scrolling and fling velocity so live Reader upscaling pauses during fast
/// flings and yields between GPU tiles to avoid spiking Adreno frequency bins.
pub fn set_reader_scroll_state(scrolling: bool, vel_px_s: f32) {
    READER_SCROLLING.store(scrolling, Ordering::Release);
    READER_SCROLL_VEL_PX.store(vel_px_s.abs().round().min(u32::MAX as f32) as u32, Ordering::Release);
}

pub fn is_reader_scrolling() -> bool {
    READER_SCROLLING.load(Ordering::Acquire)
}

pub fn is_fast_flinging() -> bool {
    READER_SCROLL_VEL_PX.load(Ordering::Relaxed) > 1800
}

/// Mobile VRAM safety cap for upscaled pages (`<= 2240 px` long side and `<= 4 Mpx`,
/// i.e. `<= 15.3 MiB` RGBA, `~10.9 MiB` for `1280×2240` webtoon strips) so `8–9` upscaled
/// pages fit inside the `96 MiB` PagePass cache without back-scroll eviction thrash.
const MAX_MOBILE_OUT_DIM: u32 = 2240;
const MAX_MOBILE_OUT_PIXELS: u64 = 4_000_000;

static REAL_ESRGAN_W8A8_MODEL: &[u8] = include_bytes!("../assets/real_esrgan_general_x4v3_w8a8.tflite");
static XLSR_W8A8_MODEL: &[u8] = include_bytes!("../assets/xlsr_w8a8.tflite");

const TILE: usize = 128;
const TILE_XLSR_GPU: usize = 256;
const OVERLAP: usize = 8;
const SCALE: usize = 4;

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
    resize_input_tensor: Option<unsafe extern "C" fn(*mut c_void, i32, *const c_int, i32) -> c_int>,
    modify_graph_with_delegate: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>,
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
    tile: usize,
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
            tile: TILE,
            _keep_alive: Vec::new(),
            in_buf: vec![0u8; TILE * TILE * 3],
            out_buf: vec![0u8; (TILE * SCALE) * (TILE * SCALE) * 3],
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
        self.tile = TILE;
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
            // Try dynamic 256×256 tile sizing on LiteRtGpu for XLSR to cut OpenCL kernel launches by ~4.3×.
            if backend == UpscaleBackend::LiteRtGpu
                && !use_realesrgan
                && let (Some(resize_fn), Some(modify_fn)) = (fns.resize_input_tensor, fns.modify_graph_with_delegate)
                && let Some((del, del_fn, keep)) = try_create_gpu_delegate(&self.cfg, "xlsr_w8a8_t256_v068")
            {
                let opts = unsafe { (fns.options_create)() };
                let interp = unsafe { (fns.interpreter_create)(self.model, opts) };
                unsafe { (fns.options_delete)(opts) };
                let dims: [c_int; 4] = [1, TILE_XLSR_GPU as c_int, TILE_XLSR_GPU as c_int, 3];
                let ok_256 = !interp.is_null()
                    && unsafe { resize_fn(interp, 0, dims.as_ptr(), 4) } == K_TFLITE_OK
                    && unsafe { modify_fn(interp, del) } == K_TFLITE_OK
                    && unsafe { (fns.allocate_tensors)(interp) } == K_TFLITE_OK
                    && {
                        let in_t = unsafe { (fns.get_input_tensor)(interp, 0) };
                        let out_t = unsafe { (fns.get_output_tensor)(interp, 0) };
                        let in_b = if in_t.is_null() { 0 } else { unsafe { (fns.tensor_byte_size)(in_t) } };
                        let out_b = if out_t.is_null() { 0 } else { unsafe { (fns.tensor_byte_size)(out_t) } };
                        let want_in = TILE_XLSR_GPU * TILE_XLSR_GPU * 3;
                        let want_out = (TILE_XLSR_GPU * SCALE) * (TILE_XLSR_GPU * SCALE) * 3;
                        (in_b == want_in || in_b == want_in * 4) && out_b == want_out
                    };
                if ok_256 {
                    self.interpreter = interp;
                    self.delegate = del;
                    self.delegate_delete = Some(del_fn);
                    self._keep_alive = keep;
                    self.backend = backend;
                    self.tile = TILE_XLSR_GPU;
                    self.configure_tensor_buffers();
                    self.status_detail = format!("LiteRT GPU ({model_name} 256px) active");
                    log::info!("{model_name} 4x Upscaler initialized on LiteRT GPU (tile={}px)", TILE_XLSR_GPU);
                    return Ok(());
                }
                if !interp.is_null() {
                    unsafe { (fns.interpreter_delete)(interp) };
                }
                unsafe { del_fn(del) };
                log::warn!("XLSR 256px dynamic resize failed on LiteRT GPU — falling back to 128px");
            }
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
                self.tile = TILE;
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

        // Universal fallback: LiteRT 2-thread CPU XNNPACK (capped so 4-core devices
        // like Snapdragon 820 never peg 100% of CPU while reading/scrolling).
        let opts = unsafe { (fns.options_create)() };
        unsafe { (fns.options_set_num_threads)(opts, 2) };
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

    fn upscale_rgba(
        &mut self,
        w: u32,
        h: u32,
        rgba: &[u8],
        use_realesrgan: bool,
        expected_epoch: Option<u64>,
        page_index: Option<i32>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return None;
        }
        if w.max(h) >= 2600 {
            return None;
        }
        if let Some(ep) = expected_epoch {
            if reader_epoch() != ep {
                return None;
            }
            while READER_SCROLL_VEL_PX.load(Ordering::Relaxed) > 1800 {
                std::thread::sleep(Duration::from_millis(25));
                if reader_epoch() != ep {
                    return None;
                }
                if let Some(pi) = page_index {
                    let cur = reader_page();
                    if pi < cur - 1 || pi > cur + 3 {
                        return None;
                    }
                }
            }
        }
        if let Some(pi) = page_index {
            let cur = reader_page();
            if pi < cur - 1 || pi > cur + 3 {
                return None;
            }
        }
        self.desired_realesrgan = use_realesrgan;
        if let Err(e) = self.ensure_loaded() {
            log::warn!("Upscaler unavailable: {e}");
            return None;
        }

        // Align XLSR mobile input pre-fit to 1104px (15 tiles of 256px instead of 24, -38% GPU work)
        // while 4x XLSR output remains >= 2.0x supersampled over MAX_MOBILE_OUT_DIM (2240px).
        let max_src_dim: u32 = if use_realesrgan { 1536 } else { 1104 };
        let (src_w, src_h, owned_src);
        let src: &[u8] = if w.max(h) > max_src_dim {
            let s = max_src_dim as f32 / w.max(h) as f32;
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

        let tile = self.tile;
        let out_tile = tile * SCALE;
        let in_tile_bytes = tile * tile * 3;
        let out_tile_bytes = out_tile * out_tile * 3;
        let tx_starts = tile_starts(src_w as usize, tile);
        let ty_starts = tile_starts(src_h as usize, tile);
        let tile_count = tx_starts.len() * ty_starts.len();

        let ow = src_w as usize * SCALE;
        let oh = src_h as usize * SCALE;
        // Allocate directly at the capped mobile output dimensions (<= 2240 px, <= 4 Mpx = <= 15.3 MiB)
        // instead of allocating a 78+ MiB 4x intermediate buffer and running a scalar full-page resize.
        let (final_w_u32, final_h_u32) = compute_mobile_out_size(ow as u32, oh as u32);
        let final_w = final_w_u32 as usize;
        let final_h = final_h_u32 as usize;
        let fused_scale = final_w != ow || final_h != oh;
        let mut out_rgba = vec![255u8; final_w * final_h * 4];
        let t0 = Instant::now();

        let fns = self.fns.as_ref()?;
        let in_t = unsafe { (fns.get_input_tensor)(self.interpreter, 0) };
        let out_t = unsafe { (fns.get_output_tensor)(self.interpreter, 0) };
        if in_t.is_null() || out_t.is_null() {
            return None;
        }
        if self.in_buf.len() < in_tile_bytes {
            self.in_buf.resize(in_tile_bytes, 0);
        }
        if self.out_buf.len() < out_tile_bytes {
            self.out_buf.resize(out_tile_bytes, 0);
        }

        let ow_u64 = ow as u64;
        let oh_u64 = oh as u64;
        let fw_u64 = final_w as u64;
        let fh_u64 = final_h as u64;
        let mut done_tiles = 0usize;

        for &ty in &ty_starts {
            for &tx in &tx_starts {
                if let Some(ep) = expected_epoch {
                    if reader_epoch() != ep {
                        log::debug!("upscale aborted mid-page (stale epoch {ep})");
                        return None;
                    }
                    while READER_SCROLL_VEL_PX.load(Ordering::Relaxed) > 1800 {
                        std::thread::sleep(Duration::from_millis(25));
                        if reader_epoch() != ep {
                            return None;
                        }
                        if let Some(pi) = page_index {
                            let cur = reader_page();
                            if pi < cur - 1 || pi > cur + 3 {
                                return None;
                            }
                        }
                    }
                }
                if let Some(pi) = page_index {
                    let cur = reader_page();
                    if pi < cur - 1 || pi > cur + 3 {
                        log::debug!("upscale aborted mid-page (page {pi} drifted from {cur})");
                        return None;
                    }
                }
                for y in 0..tile {
                    let sy = (ty + y).min(src_h as usize - 1);
                    let row_off = sy * src_w as usize;
                    for x in 0..tile {
                        let sx = (tx + x).min(src_w as usize - 1);
                        let si = (row_off + sx) * 4;
                        let di = (y * tile + x) * 3;
                        self.in_buf[di] = src[si];
                        self.in_buf[di + 1] = src[si + 1];
                        self.in_buf[di + 2] = src[si + 2];
                    }
                }

                let rc_in = unsafe {
                    (fns.tensor_copy_from)(
                        in_t,
                        self.in_buf.as_ptr().cast(),
                        in_tile_bytes,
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
                        out_tile_bytes,
                    )
                };
                if rc_out != K_TFLITE_OK {
                    return None;
                }

                let x0 = if tx > 0 { tx + OVERLAP } else { 0 };
                let y0 = if ty > 0 { ty + OVERLAP } else { 0 };
                let x1 = (tx + tile).min(src_w as usize);
                let y1 = (ty + tile).min(src_h as usize);

                if !fused_scale {
                    for oy in (y0 * SCALE)..(y1 * SCALE) {
                        let tile_y = oy - ty * SCALE;
                        let src_row = tile_y * out_tile;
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
                } else {
                    // Exact half-open destination partition with zero-alloc integer 2x2 box averaging.
                    let dy0 = (((y0 * SCALE) as u64 * fh_u64) / oh_u64) as usize;
                    let dy1 = ((((y1 * SCALE) as u64 * fh_u64) / oh_u64) as usize).min(final_h);
                    let dx0 = (((x0 * SCALE) as u64 * fw_u64) / ow_u64) as usize;
                    let dx1 = ((((x1 * SCALE) as u64 * fw_u64) / ow_u64) as usize).min(final_w);
                    let ty_base = ty * SCALE;
                    let tx_base = tx * SCALE;
                    let max_tile_y = out_tile - 1;
                    let max_tile_x = out_tile - 1;
                    for dy in dy0..dy1 {
                        let oy = ((((dy as u64) * 2 + 1) * oh_u64) / (2 * fh_u64)) as usize;
                        let sy0 = oy.saturating_sub(ty_base).min(max_tile_y);
                        let sy1 = (sy0 + 1).min(max_tile_y);
                        let r0 = sy0 * out_tile;
                        let r1 = sy1 * out_tile;
                        let dst_row = dy * final_w;
                        for dx in dx0..dx1 {
                            let ox = ((((dx as u64) * 2 + 1) * ow_u64) / (2 * fw_u64)) as usize;
                            let sx0 = ox.saturating_sub(tx_base).min(max_tile_x);
                            let sx1 = (sx0 + 1).min(max_tile_x);
                            let i00 = (r0 + sx0) * 3;
                            let i10 = (r0 + sx1) * 3;
                            let i01 = (r1 + sx0) * 3;
                            let i11 = (r1 + sx1) * 3;
                            let di = (dst_row + dx) * 4;
                            out_rgba[di] = self.out_lut[((self.out_buf[i00] as u16 + self.out_buf[i10] as u16 + self.out_buf[i01] as u16 + self.out_buf[i11] as u16 + 2) >> 2) as usize];
                            out_rgba[di + 1] = self.out_lut[((self.out_buf[i00 + 1] as u16 + self.out_buf[i10 + 1] as u16 + self.out_buf[i01 + 1] as u16 + self.out_buf[i11 + 1] as u16 + 2) >> 2) as usize];
                            out_rgba[di + 2] = self.out_lut[((self.out_buf[i00 + 2] as u16 + self.out_buf[i10 + 2] as u16 + self.out_buf[i01 + 2] as u16 + self.out_buf[i11 + 2] as u16 + 2) >> 2) as usize];
                            out_rgba[di + 3] = 255;
                        }
                    }
                }
                done_tiles += 1;
                if done_tiles < tile_count && expected_epoch.is_some() && self.backend == UpscaleBackend::LiteRtGpu {
                    let scrolling = READER_SCROLLING.load(Ordering::Acquire);
                    let yield_ms = if tile >= TILE_XLSR_GPU {
                        if scrolling { 8 } else { 3 }
                    } else if scrolling {
                        2
                    } else {
                        1
                    };
                    std::thread::sleep(Duration::from_millis(yield_ms));
                }
            }
        }

        let elapsed = t0.elapsed().as_secs_f32() * 1000.0;
        let model_tag = if self.loaded_realesrgan { "RealESRGAN" } else { "XLSR" };
        log::info!(
            "{} {:?}: {}x{} -> {}x{} (capped {}x{}) in {:.1}ms ({} tiles, {:.2}ms/tile)",
            model_tag,
            self.backend,
            w,
            h,
            ow,
            oh,
            final_w_u32,
            final_h_u32,
            elapsed,
            tile_count,
            elapsed / tile_count.max(1) as f32
        );
        Some((final_w_u32, final_h_u32, out_rgba))
    }
}

fn compute_mobile_out_size(ow: u32, oh: u32) -> (u32, u32) {
    let max_dim = ow.max(oh);
    let px = ow as u64 * oh as u64;
    if max_dim <= MAX_MOBILE_OUT_DIM && px <= MAX_MOBILE_OUT_PIXELS {
        return (ow, oh);
    }
    let s_dim = MAX_MOBILE_OUT_DIM as f64 / max_dim.max(1) as f64;
    let s_px = (MAX_MOBILE_OUT_PIXELS as f64 / px.max(1) as f64).sqrt();
    let s = s_dim.min(s_px).min(1.0);
    let nw = ((ow as f64 * s).round() as u32).max(1);
    let nh = ((oh as f64 * s).round() as u32).max(1);
    (nw, nh)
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

pub fn upscale_page_rgba(
    w: u32,
    h: u32,
    rgba: &[u8],
    use_realesrgan: bool,
    expected_epoch: Option<u64>,
    page_index: Option<i32>,
) -> Option<(u32, u32, Vec<u8>)> {
    let m = ENGINE.get()?;
    let mut eng = m.lock().ok()?;
    eng.upscale_rgba(w, h, rgba, use_realesrgan, expected_epoch, page_index)
}

fn tile_starts(n: usize, tile: usize) -> Vec<usize> {
    if n <= tile {
        return vec![0];
    }
    let stride = tile.saturating_sub(2 * OVERLAP).max(1);
    let mut out = Vec::new();
    let mut x = 0usize;
    loop {
        if x + tile >= n {
            out.push(n - tile);
            break;
        }
        out.push(x);
        x += stride;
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
            resize_input_tensor: dlsym_fn(lib, "TfLiteInterpreterResizeInputTensor").ok(),
            modify_graph_with_delegate: dlsym_fn(lib, "TfLiteInterpreterModifyGraphWithDelegate").ok(),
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
        assert_eq!(tile_starts(100, 128), vec![0]);
        assert_eq!(tile_starts(128, 128), vec![0]);
        let s = tile_starts(300, 128);
        assert_eq!(*s.first().unwrap(), 0);
        assert_eq!(*s.last().unwrap(), 300 - 128);
        let s256 = tile_starts(1400, 256);
        assert_eq!(s256.len(), 6);
        assert_eq!(*s256.first().unwrap(), 0);
        assert_eq!(*s256.last().unwrap(), 1400 - 256);
        assert_eq!(XLSR_W8A8_MODEL.len(), 43912);
    }
}
