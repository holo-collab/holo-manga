//! Runtime loader and safe Rust wrapper for our slim LGPL `holo-ffmpeg.dll`.
//! Struct layouts match `tools/windows-ffmpeg/holo_ff.h`.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const HOLO_FF_EVENT_ERROR: i32 = -1;
pub const HOLO_FF_EVENT_VIDEO_YUV: i32 = 1;
pub const HOLO_FF_EVENT_VIDEO_AV1: i32 = 2;
pub const HOLO_FF_EVENT_AUDIO_PCM: i32 = 3;
pub const HOLO_FF_EVENT_SUB_PKT: i32 = 4;
pub const HOLO_FF_EVENT_EOF: i32 = 5;
pub const HOLO_FF_EVENT_VIDEO_D3D11: i32 = 6;
pub const HOLO_FF_EVENT_SUB_BITMAP: i32 = 7;
pub const HOLO_FF_EVENT_VIDEO_DMABUF: i32 = 8;
pub const HOLO_FF_EVENT_VIDEO_IOSURFACE: i32 = 9;
pub const HOLO_FF_EVENT_VIDEO_CUDA: i32 = 10;
pub const HOLO_FF_EVENT_VIDEO_MEDIACODEC: i32 = 11;

pub const HOLO_FF_TRACK_AUDIO: i32 = 0;
pub const HOLO_FF_TRACK_SUB: i32 = 1;

pub const HOLO_FF_PIX_PLANAR: i32 = 0;
pub const HOLO_FF_PIX_SEMIPLANAR: i32 = 1;

pub const HOLO_FF_CS_BT709: u8 = 0;
pub const HOLO_FF_CS_BT601: u8 = 1;
pub const HOLO_FF_CS_BT2020: u8 = 2;

pub const HOLO_FF_TRC_SDR: u8 = 0;
pub const HOLO_FF_TRC_PQ: u8 = 1;
pub const HOLO_FF_TRC_HLG: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawInfo {
    pub dur_ms: i64,
    pub w: i32,
    pub h: i32,
    pub fps: f64,
    pub video_is_av1: i32,
    pub num_audio: i32,
    pub num_sub: i32,
    pub num_attachments: i32,
    pub selected_audio_id: i32,
    pub selected_sub_id: i32,
    pub hwaccel: i32,
    pub rotation_deg: i32,
    pub sar_num: i32,
    pub sar_den: i32,
    pub video_codec: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawTrack {
    pub id: i32,
    pub is_default: i32,
    pub is_ass: i32,
    pub is_bitmap: i32,
    pub extradata_len: i32,
    pub extradata: *const u8,
    pub lang: [u8; 16],
    pub title: [u8; 128],
    pub codec: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawEvent {
    pub kind: i32,
    pub track_id: i32,
    pub pts_ms: i64,
    pub dur_ms: i64,
    pub w: i32,
    pub h: i32,
    pub uv_w: i32,
    pub uv_h: i32,
    pub bpc: i32,
    pub bt2020: i32,
    pub full_range: i32,
    pub color_space: i32,
    pub color_trc: i32,
    pub y_stride_px: i32,
    pub uv_stride_px: i32,
    pub pixel_fmt: i32,
    pub y: *const u8,
    pub u: *const u8,
    pub v: *const u8,
    pub data: *const u8,
    pub data_len: i32,
    pub audio_frames: i32,
    pub is_ass: i32,
    pub sub_x: i32,
    pub sub_y: i32,
    pub sub_canvas_w: i32,
    pub sub_canvas_h: i32,
    pub pad1: i32,
    pub hw_frame: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawVtSurface {
    pub iosurface: *mut c_void,
    pub w: i32,
    pub h: i32,
    pub surf_w: i32,
    pub surf_h: i32,
    pub uv_w: i32,
    pub uv_h: i32,
    pub bpc: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawDmaBuf {
    pub fd: [i32; 2],
    pub modifier: [u64; 2],
    pub stride: [u64; 2],
    pub offset: [u64; 2],
    pub w: i32,
    pub h: i32,
    pub surf_w: i32,
    pub surf_h: i32,
    pub bpc: i32,
}

pub struct VtSurface {
    pub iosurface: *mut c_void,
    pub w: u32,
    pub h: u32,
    pub surf_w: u32,
    pub surf_h: u32,
    pub uv_w: u32,
    pub uv_h: u32,
    pub bpc: u8,
}

pub struct DmaBuf {
    pub fd: [i32; 2],
    pub modifier: [u64; 2],
    pub stride: [u64; 2],
    pub offset: [u64; 2],
    pub w: u32,
    pub h: u32,
    pub surf_w: u32,
    pub surf_h: u32,
    pub bpc: u8,
}

#[derive(Clone, Copy)]
struct Calls {
    version: unsafe extern "C" fn() -> *const c_char,
    open: unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, i64, c_int, *mut c_char, c_int) -> *mut c_void,
    open_with_surface: Option<
        unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, i64, c_int, *mut c_void, *mut c_char, c_int) -> *mut c_void,
    >,
    abort: unsafe extern "C" fn(*mut c_void),
    close: unsafe extern "C" fn(*mut c_void),
    info: unsafe extern "C" fn(*mut c_void, *mut RawInfo) -> c_int,
    track: unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut RawTrack) -> c_int,
    attachment: unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_char, *mut *const u8, *mut c_int) -> c_int,
    select_audio: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    select_sub: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    seek: unsafe extern "C" fn(*mut c_void, i64) -> c_int,
    read: unsafe extern "C" fn(*mut c_void, *mut RawEvent, *mut c_char, c_int) -> c_int,
    set_d3d11_zero_copy: unsafe extern "C" fn(*mut c_void, c_int),
    set_video_paused: Option<unsafe extern "C" fn(*mut c_void, c_int)>,
    hw_frame_unref: unsafe extern "C" fn(*mut c_void),
    hw_frame_copy_yuv: unsafe extern "C" fn(*mut c_void, *mut RawEvent, *mut *mut c_void) -> c_int,
    vt_export_iosurface: Option<unsafe extern "C" fn(*mut c_void, *mut RawVtSurface) -> c_int>,
    vt_get_pixel_buffer: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    mediacodec_render: Option<unsafe extern "C" fn(*mut c_void, i64) -> c_int>,
    vaapi_export_dmabuf: Option<unsafe extern "C" fn(*mut c_void, *mut RawDmaBuf) -> c_int>,
    d3d11_blitter_create: unsafe extern "C" fn() -> *mut c_void,
    d3d11_blitter_destroy: unsafe extern "C" fn(*mut c_void),
    d3d11_blitter_blit: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, c_int, *mut *mut c_void, *mut *mut c_void, *mut c_int, *mut c_int) -> c_int,
    d3d11_blitter_blit_ex: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, c_int, c_int, *mut *mut c_void, *mut *mut c_void, *mut c_int, *mut c_int) -> c_int>,
    d3d11_blitter_shared_handle: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    d3d11_blitter_shared_handle_gen: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    cuda_bridge_create: Option<unsafe extern "C" fn() -> *mut c_void>,
    cuda_bridge_destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    cuda_bridge_copy: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, u64, u64, u32, u64, u32) -> c_int>,
    set_java_vm: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    clip_export: Option<
        unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
            i64,
            i64,
            *const c_char,
            *mut i32,
            *mut c_char,
            c_int,
        ) -> c_int,
    >,
}

#[derive(Clone)]
pub struct FfLibrary {
    // Keep DLL resident (matching mpv.rs) so Windows threadpool/D3D11/WinHTTP callbacks never race FreeLibrary.
    _lib: Option<Arc<ManuallyDrop<Library>>>,
    calls: Calls,
}

#[cfg(has_static_ff)]
unsafe extern "C" {
    fn holo_ff_version() -> *const c_char;
    fn holo_ff_open(url: *const c_char, ua: *const c_char, referer: *const c_char, headers: *const c_char, start_ms: i64, hwdec: c_int, err: *mut c_char, err_cap: c_int) -> *mut c_void;
    fn holo_ff_open_with_surface(url: *const c_char, headers: *const c_char, ua: *const c_char, referer: *const c_char, start_ms: i64, audio_only: c_int, android_surface: *mut c_void, err: *mut c_char, err_cap: c_int) -> *mut c_void;
    fn holo_ff_abort(h: *mut c_void);
    fn holo_ff_close(h: *mut c_void);
    fn holo_ff_info(h: *mut c_void, out: *mut RawInfo) -> c_int;
    fn holo_ff_track(h: *mut c_void, kind: c_int, idx: c_int, out: *mut RawTrack) -> c_int;
    fn holo_ff_attachment(h: *mut c_void, idx: c_int, name: *mut *const c_char, data: *mut *const u8, len: *mut c_int) -> c_int;
    fn holo_ff_select_audio(h: *mut c_void, id: c_int) -> c_int;
    fn holo_ff_select_sub(h: *mut c_void, id: c_int) -> c_int;
    fn holo_ff_seek(h: *mut c_void, ms: i64) -> c_int;
    fn holo_ff_read(h: *mut c_void, ev: *mut RawEvent, err: *mut c_char, err_cap: c_int) -> c_int;
    fn holo_ff_set_d3d11_zero_copy(h: *mut c_void, on: c_int);
    fn holo_ff_set_video_paused(h: *mut c_void, paused: c_int);
    fn holo_ff_hw_frame_unref(f: *mut c_void);
    fn holo_ff_hw_frame_copy_yuv(f: *mut c_void, out: *mut RawEvent, sw_out: *mut *mut c_void) -> c_int;
    fn holo_ff_vt_export_iosurface(f: *mut c_void, out: *mut RawVtSurface) -> c_int;
    fn holo_ff_vt_get_pixel_buffer(f: *mut c_void) -> *mut c_void;
    fn holo_ff_mediacodec_render(f: *mut c_void, render_time_ns: i64) -> c_int;
    fn holo_ff_vaapi_export_dmabuf(f: *mut c_void, out: *mut RawDmaBuf) -> c_int;
    fn holo_ff_d3d11_blitter_create() -> *mut c_void;
    fn holo_ff_d3d11_blitter_destroy(b: *mut c_void);
    fn holo_ff_d3d11_blitter_blit(b: *mut c_void, f: *mut c_void, cs: c_int, fr: c_int, dev: *mut *mut c_void, tex: *mut *mut c_void, w: *mut c_int, h: *mut c_int) -> c_int;
    fn holo_ff_d3d11_blitter_blit_ex(b: *mut c_void, f: *mut c_void, cs: c_int, trc: c_int, fr: c_int, dev: *mut *mut c_void, tex: *mut *mut c_void, w: *mut c_int, h: *mut c_int) -> c_int;
    fn holo_ff_d3d11_blitter_shared_handle(b: *mut c_void) -> *mut c_void;
    fn holo_ff_d3d11_blitter_shared_handle_gen(b: *mut c_void) -> u64;
    fn holo_ff_cuda_bridge_create() -> *mut c_void;
    fn holo_ff_cuda_bridge_destroy(b: *mut c_void);
    fn holo_ff_cuda_bridge_copy(b: *mut c_void, f: *mut c_void, fd: c_int, total: u64, y_off: u64, y_stride: u32, uv_off: u64, uv_stride: u32) -> c_int;
    fn holo_ff_set_java_vm(vm: *mut c_void) -> c_int;
    fn holo_ff_clip_export(
        url: *const c_char,
        audio_url: *const c_char,
        headers_crlf: *const c_char,
        user_agent: *const c_char,
        referer: *const c_char,
        start_ms: i64,
        end_ms: i64,
        out_path: *const c_char,
        abort_flag: *mut i32,
        err: *mut c_char,
        err_cap: c_int,
    ) -> c_int;
}

impl FfLibrary {
    pub fn load(at: Option<&Path>) -> Result<Self, String> {
        #[cfg(has_static_ff)]
        {
            let _ = at;
            let calls = Calls {
                version: holo_ff_version,
                open: holo_ff_open,
                open_with_surface: Some(holo_ff_open_with_surface),
                abort: holo_ff_abort,
                close: holo_ff_close,
                info: holo_ff_info,
                track: holo_ff_track,
                attachment: holo_ff_attachment,
                select_audio: holo_ff_select_audio,
                select_sub: holo_ff_select_sub,
                seek: holo_ff_seek,
                read: holo_ff_read,
                set_d3d11_zero_copy: holo_ff_set_d3d11_zero_copy,
                set_video_paused: Some(holo_ff_set_video_paused),
                hw_frame_unref: holo_ff_hw_frame_unref,
                hw_frame_copy_yuv: holo_ff_hw_frame_copy_yuv,
                vt_export_iosurface: Some(holo_ff_vt_export_iosurface),
                vt_get_pixel_buffer: Some(holo_ff_vt_get_pixel_buffer),
                mediacodec_render: Some(holo_ff_mediacodec_render),
                vaapi_export_dmabuf: Some(holo_ff_vaapi_export_dmabuf),
                d3d11_blitter_create: holo_ff_d3d11_blitter_create,
                d3d11_blitter_destroy: holo_ff_d3d11_blitter_destroy,
                d3d11_blitter_blit: holo_ff_d3d11_blitter_blit,
                d3d11_blitter_blit_ex: Some(holo_ff_d3d11_blitter_blit_ex),
                d3d11_blitter_shared_handle: Some(holo_ff_d3d11_blitter_shared_handle),
                d3d11_blitter_shared_handle_gen: Some(holo_ff_d3d11_blitter_shared_handle_gen),
                cuda_bridge_create: Some(holo_ff_cuda_bridge_create),
                cuda_bridge_destroy: Some(holo_ff_cuda_bridge_destroy),
                cuda_bridge_copy: Some(holo_ff_cuda_bridge_copy),
                set_java_vm: Some(holo_ff_set_java_vm),
                clip_export: Some(holo_ff_clip_export),
            };
            return Ok(Self { _lib: None, calls });
        }
        #[cfg(not(has_static_ff))]
        {
            let lib = open_library(at).ok_or_else(|| "holo-ffmpeg library is missing".to_string())?;
            fn sym<T: Copy>(lib: &Library, name: &str) -> Result<T, String> {
                let n = format!("{name}\0");
                unsafe { lib.get::<T>(n.as_bytes()).map(|s| *s).map_err(|e| format!("{name}: {e}")) }
            }
            let calls = Calls {
                version: sym(&lib, "holo_ff_version")?,
                open: sym(&lib, "holo_ff_open")?,
                open_with_surface: sym(&lib, "holo_ff_open_with_surface").ok(),
                abort: sym(&lib, "holo_ff_abort")?,
                close: sym(&lib, "holo_ff_close")?,
                info: sym(&lib, "holo_ff_info")?,
                track: sym(&lib, "holo_ff_track")?,
                attachment: sym(&lib, "holo_ff_attachment")?,
                select_audio: sym(&lib, "holo_ff_select_audio")?,
                select_sub: sym(&lib, "holo_ff_select_sub")?,
                seek: sym(&lib, "holo_ff_seek")?,
                read: sym(&lib, "holo_ff_read")?,
                set_d3d11_zero_copy: sym(&lib, "holo_ff_set_d3d11_zero_copy")?,
                set_video_paused: sym(&lib, "holo_ff_set_video_paused").ok(),
                hw_frame_unref: sym(&lib, "holo_ff_hw_frame_unref")?,
                hw_frame_copy_yuv: sym(&lib, "holo_ff_hw_frame_copy_yuv")?,
                vt_export_iosurface: sym(&lib, "holo_ff_vt_export_iosurface").ok(),
                vt_get_pixel_buffer: sym(&lib, "holo_ff_vt_get_pixel_buffer").ok(),
                mediacodec_render: sym(&lib, "holo_ff_mediacodec_render").ok(),
                vaapi_export_dmabuf: sym(&lib, "holo_ff_vaapi_export_dmabuf").ok(),
                d3d11_blitter_create: sym(&lib, "holo_ff_d3d11_blitter_create")?,
                d3d11_blitter_destroy: sym(&lib, "holo_ff_d3d11_blitter_destroy")?,
                d3d11_blitter_blit: sym(&lib, "holo_ff_d3d11_blitter_blit")?,
                d3d11_blitter_blit_ex: sym(&lib, "holo_ff_d3d11_blitter_blit_ex").ok(),
                d3d11_blitter_shared_handle: sym(&lib, "holo_ff_d3d11_blitter_shared_handle").ok(),
                d3d11_blitter_shared_handle_gen: sym(&lib, "holo_ff_d3d11_blitter_shared_handle_gen").ok(),
                cuda_bridge_create: sym(&lib, "holo_ff_cuda_bridge_create").ok(),
                cuda_bridge_destroy: sym(&lib, "holo_ff_cuda_bridge_destroy").ok(),
                cuda_bridge_copy: sym(&lib, "holo_ff_cuda_bridge_copy").ok(),
                set_java_vm: sym(&lib, "holo_ff_set_java_vm").ok(),
                clip_export: sym(&lib, "holo_ff_clip_export").ok(),
            };
            Ok(Self { _lib: Some(Arc::new(ManuallyDrop::new(lib))), calls })
        }
    }

    pub fn version(&self) -> String {
        unsafe { CStr::from_ptr((self.calls.version)()) }.to_string_lossy().into_owned()
    }

    pub fn set_java_vm(&self, vm: *mut c_void) -> bool {
        self.calls.set_java_vm.is_some_and(|f| unsafe { f(vm) == 0 })
    }

    /// Losslessly stream-copies `[start_ms..end_ms]` from `url` (plus optional separate `audio_url`)
    /// into `out_path` (`.mp4` or `.mkv`).
    #[allow(clippy::too_many_arguments)]
    pub fn export_clip(
        &self,
        url: &str,
        audio_url: Option<&str>,
        headers: &[(String, String)],
        start_ms: i64,
        end_ms: i64,
        out_path: &Path,
    ) -> Result<(), String> {
        let Some(f) = self.calls.clip_export else {
            return Err("This FFmpeg build does not support video clipping yet".into());
        };
        let open_url = normalize_open_url(url);
        let c_url = to_cstring_or_empty(&open_url);
        let open_audio = audio_url.filter(|s| !s.is_empty()).map(normalize_open_url);
        let c_audio = open_audio.as_deref().map(to_cstring_or_empty);
        let mut ua = String::new();
        let mut referer = String::new();
        let mut extra = String::new();
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("user-agent") {
                ua = v.clone();
            } else if k.eq_ignore_ascii_case("referer") {
                referer = v.clone();
            } else if !k.is_empty() {
                extra.push_str(k);
                extra.push_str(": ");
                extra.push_str(v);
                extra.push_str("\r\n");
            }
        }
        let c_hdr = if extra.is_empty() { None } else { Some(to_cstring_or_empty(&extra)) };
        let c_ua = if ua.is_empty() { None } else { Some(to_cstring_or_empty(&ua)) };
        let c_ref = if referer.is_empty() { None } else { Some(to_cstring_or_empty(&referer)) };
        let out_str = out_path.to_string_lossy();
        let c_out = to_cstring_or_empty(&out_str);
        let mut abort_flag: i32 = 0;
        let mut err = [0 as c_char; 512];
        let rc = unsafe {
            f(
                c_url.as_ptr(),
                c_audio.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_hdr.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_ua.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_ref.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                start_ms,
                end_ms,
                c_out.as_ptr(),
                &mut abort_flag,
                err.as_mut_ptr(),
                err.len() as c_int,
            )
        };
        if rc != 0 {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(if msg.is_empty() { format!("clip export failed ({rc})") } else { msg });
        }
        Ok(())
    }
}

pub fn set_java_vm(at: Option<&Path>, vm: *mut c_void) -> bool {
    FfLibrary::load(at).is_ok_and(|lib| lib.set_java_vm(vm))
}

#[allow(clippy::too_many_arguments)]
pub fn export_clip(
    at: Option<&Path>,
    url: &str,
    audio_url: Option<&str>,
    headers: &[(String, String)],
    start_ms: i64,
    end_ms: i64,
    out_path: &Path,
) -> Result<(), String> {
    let lib = FfLibrary::load(at)?;
    lib.export_clip(url, audio_url, headers, start_ms, end_ms, out_path)
}

fn open_library(at: Option<&Path>) -> Option<Library> {
    let try_path = |p: &Path| -> Option<Library> {
        if !p.is_file() {
            return None;
        }
        #[cfg(windows)]
        let lib = unsafe {
            use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WinLib};
            WinLib::load_with_flags(p, LOAD_WITH_ALTERED_SEARCH_PATH).map(Into::into)
        };
        #[cfg(not(windows))]
        let lib = unsafe { Library::new(p) };
        lib.ok()
    };

    if let Some(p) = at
        && let Some(l) = try_path(p)
    {
        return Some(l);
    }
    if let Some(env_p) = std::env::var_os("HOLO_FFMPEG_LIB")
        && let Some(l) = try_path(Path::new(&env_p))
    {
        return Some(l);
    }

    let names: &[&str] = if cfg!(windows) {
        &["holo-ffmpeg.dll"]
    } else if cfg!(target_os = "macos") {
        &["libholo_ffmpeg.dylib"]
    } else {
        &["libholo_ffmpeg.so", "libholo_ff.so"]
    };

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for n in names {
            if let Some(l) = try_path(&dir.join(n)) {
                return Some(l);
            }
            #[cfg(target_os = "macos")]
            if let Some(l) = try_path(&dir.join("../Frameworks").join(n)) {
                return Some(l);
            }
        }
    }

    names.iter().find_map(|n| unsafe { Library::new(n).ok() })
}

pub fn available(at: Option<&Path>) -> bool {
    #[cfg(has_static_ff)]
    {
        let _ = at;
        true
    }
    #[cfg(not(has_static_ff))]
    {
        open_library(at).is_some()
    }
}

fn c_str_bytes(buf: &[u8]) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

fn to_cstring_or_empty(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new(s.replace('\0', "")).unwrap())
}

#[derive(Debug, Clone)]
pub struct FfInfo {
    pub dur_ms: i64,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub video_is_av1: bool,
    pub num_audio: i32,
    pub num_sub: i32,
    pub num_attachments: i32,
    pub selected_audio_id: i32,
    pub selected_sub_id: i32,
    pub hwaccel: bool,
    pub rotation_deg: u16,
    pub sar_num: u32,
    pub sar_den: u32,
    pub video_codec: String,
}

#[derive(Debug, Clone)]
pub struct FfTrack {
    pub id: i32,
    pub is_default: bool,
    pub is_ass: bool,
    pub is_bitmap: bool,
    pub extradata: Vec<u8>,
    pub lang: String,
    pub title: String,
    pub codec: String,
}

#[derive(Debug, Clone)]
pub struct FfAttachment {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct BufferPool(Arc<Mutex<Vec<Vec<u8>>>>);

impl BufferPool {
    pub fn take(&self, len: usize) -> Vec<u8> {
        let mut g = self.0.lock().unwrap();
        let mut buf = g
            .iter()
            .position(|b| b.capacity() >= len)
            .map(|i| g.swap_remove(i))
            .unwrap_or_else(|| g.pop().unwrap_or_else(|| Vec::with_capacity(len)));
        buf.resize(len, 0);
        buf
    }

    pub fn put(&self, mut buf: Vec<u8>) {
        if buf.capacity() == 0 {
            return;
        }
        buf.clear();
        let mut g = self.0.lock().unwrap();
        if g.len() < 18 {
            g.push(buf);
        }
    }
}

pub struct FfHwFrame {
    lib: FfLibrary,
    ptr: *mut c_void,
}

// SAFETY: `FfHwFrame` wraps an independent cloned `AVFrame*` whose GPU texture buffers
// are refcounted in FFmpeg's thread-safe `AVHWFramesContext`.
unsafe impl Send for FfHwFrame {}

impl FfHwFrame {
    pub fn copy_to_yuv(&self, pts_ms: i64, pool: &BufferPool) -> Result<FfEvent, String> {
        let mut raw = unsafe { std::mem::zeroed::<RawEvent>() };
        let mut sw_frame: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { (self.lib.calls.hw_frame_copy_yuv)(self.ptr, &mut raw, &mut sw_frame) };
        struct SwGuard(unsafe extern "C" fn(*mut c_void), *mut c_void);
        impl Drop for SwGuard {
            fn drop(&mut self) {
                if !self.1.is_null() {
                    unsafe { (self.0)(self.1) };
                }
            }
        }
        let _guard = SwGuard(self.lib.calls.hw_frame_unref, sw_frame);
        if rc != 0 {
            return Err("D3D11 frame fallback copy failed".into());
        }
        raw.pts_ms = pts_ms;
        yuv_event_from_raw(&raw, pool)
    }

    pub fn export_iosurface(&self) -> Result<VtSurface, String> {
        let f = self
            .lib
            .calls
            .vt_export_iosurface
            .ok_or_else(|| "holo_ff_vt_export_iosurface unavailable".to_string())?;
        let mut raw = unsafe { std::mem::zeroed::<RawVtSurface>() };
        if unsafe { f(self.ptr, &mut raw) } != 0 || raw.iosurface.is_null() {
            return Err("VideoToolbox IOSurface export failed".into());
        }
        Ok(VtSurface {
            iosurface: raw.iosurface,
            w: raw.w.max(0) as u32,
            h: raw.h.max(0) as u32,
            surf_w: raw.surf_w.max(0) as u32,
            surf_h: raw.surf_h.max(0) as u32,
            uv_w: raw.uv_w.max(0) as u32,
            uv_h: raw.uv_h.max(0) as u32,
            bpc: raw.bpc as u8,
        })
    }

    pub fn vt_pixel_buffer(&self) -> Option<*mut c_void> {
        let f = self.lib.calls.vt_get_pixel_buffer?;
        let ptr = unsafe { f(self.ptr) };
        (!ptr.is_null()).then_some(ptr)
    }

    /// Releases an Android `AV_PIX_FMT_MEDIACODEC` frame directly to its bound hardware `Surface`.
    /// `render_time_ns > 0`: render at `CLOCK_MONOTONIC` nanosecond timestamp;
    /// `render_time_ns == 0`: render immediately; `< 0`: drop without rendering.
    pub fn mediacodec_render(&self, render_time_ns: i64) -> Result<(), String> {
        let f = self
            .lib
            .calls
            .mediacodec_render
            .ok_or_else(|| "holo_ff_mediacodec_render unavailable".to_string())?;
        if unsafe { f(self.ptr, render_time_ns) } != 0 {
            Err("MediaCodec surface render failed".into())
        } else {
            Ok(())
        }
    }

    pub fn export_dmabuf(&self) -> Result<DmaBuf, String> {
        let f = self
            .lib
            .calls
            .vaapi_export_dmabuf
            .ok_or_else(|| "holo_ff_vaapi_export_dmabuf unavailable".to_string())?;
        let mut raw = unsafe { std::mem::zeroed::<RawDmaBuf>() };
        if unsafe { f(self.ptr, &mut raw) } != 0 || raw.fd[0] < 0 || raw.fd[1] < 0 {
            return Err("VAAPI DMA-BUF export failed".into());
        }
        Ok(DmaBuf {
            fd: raw.fd,
            modifier: raw.modifier,
            stride: raw.stride,
            offset: raw.offset,
            w: raw.w.max(0) as u32,
            h: raw.h.max(0) as u32,
            surf_w: raw.surf_w.max(0) as u32,
            surf_h: raw.surf_h.max(0) as u32,
            bpc: raw.bpc as u8,
        })
    }
}

impl Drop for FfHwFrame {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { (self.lib.calls.hw_frame_unref)(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

pub struct FfD3D11Blitter {
    lib: FfLibrary,
    ptr: *mut c_void,
}

impl FfD3D11Blitter {
    pub fn new(lib: &FfLibrary) -> Result<Self, String> {
        let ptr = unsafe { (lib.calls.d3d11_blitter_create)() };
        if ptr.is_null() {
            return Err("D3D11 blitter unavailable".into());
        }
        Ok(Self { lib: lib.clone(), ptr })
    }

    pub fn blit(&mut self, frame: &FfHwFrame, bt2020: bool, full_range: bool) -> Result<(*mut c_void, *mut c_void, u32, u32), String> {
        let mut dev: *mut c_void = std::ptr::null_mut();
        let mut tex: *mut c_void = std::ptr::null_mut();
        let mut w: c_int = 0;
        let mut h: c_int = 0;
        let rc = unsafe {
            (self.lib.calls.d3d11_blitter_blit)(
                self.ptr,
                frame.ptr,
                i32::from(bt2020),
                i32::from(full_range),
                &mut dev,
                &mut tex,
                &mut w,
                &mut h,
            )
        };
        if rc != 0 || dev.is_null() || tex.is_null() || w <= 0 || h <= 0 {
            return Err("D3D11 VideoProcessorBlt failed".into());
        }
        Ok((dev, tex, w as u32, h as u32))
    }

    pub fn blit_ex(&mut self, frame: &FfHwFrame, color_space: u8, color_trc: u8, full_range: bool) -> Result<(*mut c_void, *mut c_void, u32, u32), String> {
        let Some(f) = self.lib.calls.d3d11_blitter_blit_ex else {
            if color_trc > 0 {
                return Err("D3D11 HDR blitter_blit_ex unavailable".into());
            }
            return self.blit(frame, color_space == HOLO_FF_CS_BT2020, full_range);
        };
        let mut dev: *mut c_void = std::ptr::null_mut();
        let mut tex: *mut c_void = std::ptr::null_mut();
        let mut w: c_int = 0;
        let mut h: c_int = 0;
        let rc = unsafe {
            f(
                self.ptr,
                frame.ptr,
                i32::from(color_space),
                i32::from(color_trc),
                i32::from(full_range),
                &mut dev,
                &mut tex,
                &mut w,
                &mut h,
            )
        };
        if rc != 0 || dev.is_null() || tex.is_null() || w <= 0 || h <= 0 {
            return Err("D3D11 VideoProcessorBlt (ex) failed".into());
        }
        Ok((dev, tex, w as u32, h as u32))
    }

    pub fn shared_handle(&self) -> Option<(*mut c_void, u64)> {
        let f = self.lib.calls.d3d11_blitter_shared_handle?;
        let h = unsafe { f(self.ptr) };
        if h.is_null() {
            return None;
        }
        let hgen = self.lib.calls.d3d11_blitter_shared_handle_gen.map_or(0, |gf| unsafe { gf(self.ptr) });
        Some((h, hgen))
    }
}

impl Drop for FfD3D11Blitter {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { (self.lib.calls.d3d11_blitter_destroy)(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

pub struct FfCudaBridge {
    lib: FfLibrary,
    ptr: *mut c_void,
}

impl FfCudaBridge {
    pub fn new(lib: &FfLibrary) -> Result<Self, String> {
        let f = lib
            .calls
            .cuda_bridge_create
            .ok_or_else(|| "holo_ff_cuda_bridge_create unavailable".to_string())?;
        let ptr = unsafe { f() };
        if ptr.is_null() {
            return Err("CUDA->Vulkan bridge unavailable".into());
        }
        Ok(Self { lib: lib.clone(), ptr })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn copy_to_vk(
        &mut self,
        frame: &FfHwFrame,
        vk_opaque_fd: i32,
        vk_mem_size: u64,
        vk_gen: u64,
        y_pitch: u32,
        uv_offset: u64,
        uv_pitch: u32,
    ) -> Result<(), String> {
        let f = self
            .lib
            .calls
            .cuda_bridge_copy
            .ok_or_else(|| "holo_ff_cuda_bridge_copy unavailable".to_string())?;
        let rc = unsafe { f(self.ptr, frame.ptr, vk_opaque_fd, vk_mem_size, vk_gen, y_pitch, uv_offset, uv_pitch) };
        if rc != 0 {
            Err("CUDA->Vulkan VRAM copy failed".into())
        } else {
            Ok(())
        }
    }
}

impl Drop for FfCudaBridge {
    fn drop(&mut self) {
        if !self.ptr.is_null()
            && let Some(f) = self.lib.calls.cuda_bridge_destroy
        {
            unsafe { f(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

fn yuv_event_from_raw(raw: &RawEvent, pool: &BufferPool) -> Result<FfEvent, String> {
    let semiplanar = raw.pixel_fmt == HOLO_FF_PIX_SEMIPLANAR;
    let bpp = if raw.bpc > 8 { 2usize } else { 1usize };
    let y_len = (raw.y_stride_px.max(0) as usize) * bpp * (raw.h.max(0) as usize);
    let uv_row_bytes = (raw.uv_stride_px.max(0) as usize) * bpp * if semiplanar { 2 } else { 1 };
    let uv_len = uv_row_bytes * (raw.uv_h.max(0) as usize);
    if raw.y.is_null() || raw.u.is_null() || (!semiplanar && raw.v.is_null()) || y_len == 0 || uv_len == 0 {
        return Err("invalid video frame planes".into());
    }
    let mut y = pool.take(y_len);
    y.copy_from_slice(unsafe { std::slice::from_raw_parts(raw.y, y_len) });
    let mut u = pool.take(uv_len);
    u.copy_from_slice(unsafe { std::slice::from_raw_parts(raw.u, uv_len) });
    let v = if semiplanar {
        Vec::new()
    } else {
        let mut vb = pool.take(uv_len);
        vb.copy_from_slice(unsafe { std::slice::from_raw_parts(raw.v, uv_len) });
        vb
    };
    Ok(FfEvent::VideoYuv {
        pts_ms: raw.pts_ms,
        w: raw.w.max(0) as u32,
        h: raw.h.max(0) as u32,
        uv_w: raw.uv_w.max(0) as u32,
        uv_h: raw.uv_h.max(0) as u32,
        bpc: raw.bpc as u8,
        bt2020: raw.bt2020 != 0,
        full_range: raw.full_range != 0,
        color_space: raw.color_space.clamp(0, 2) as u8,
        color_trc: raw.color_trc.clamp(0, 2) as u8,
        semiplanar,
        y_stride_px: raw.y_stride_px,
        uv_stride_px: raw.uv_stride_px,
        y,
        u,
        v,
    })
}

pub enum FfEvent {
    VideoYuv {
        pts_ms: i64,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        bt2020: bool,
        full_range: bool,
        color_space: u8,
        color_trc: u8,
        semiplanar: bool,
        y_stride_px: i32,
        uv_stride_px: i32,
        y: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
    },
    VideoD3D11 {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        bt2020: bool,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    VideoCuda {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    VideoDmaBuf {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    VideoIoSurface {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    VideoMediaCodec {
        pts_ms: i64,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        frame: FfHwFrame,
    },
    VideoAv1 {
        pts_ms: i64,
        color_trc: u8,
        data: Vec<u8>,
    },
    AudioPcm {
        pts_ms: i64,
        samples: Vec<f32>,
    },
    SubPkt {
        track_id: i32,
        pts_ms: i64,
        dur_ms: i64,
        is_ass: bool,
        data: Vec<u8>,
    },
    SubBitmap {
        track_id: i32,
        pts_ms: i64,
        dur_ms: i64,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        canvas_w: u32,
        canvas_h: u32,
        rgba: Vec<u8>,
    },
    Eof,
}

/// Safe non-owning abort handle that clears cleanly before `HoloFf` is closed.
#[derive(Clone)]
pub struct FfAbortHandle {
    _lib: Option<Arc<ManuallyDrop<Library>>>,
    ptr: Arc<Mutex<usize>>,
    abort_fn: unsafe extern "C" fn(*mut c_void),
}

impl FfAbortHandle {
    pub fn abort(&self) {
        let g = self.ptr.lock().unwrap();
        if *g != 0 {
            unsafe { (self.abort_fn)(*g as *mut c_void) };
        }
    }
}

pub struct FfStream {
    lib: FfLibrary,
    ptr: *mut c_void,
    abort_ptr: Arc<Mutex<usize>>,
}

// SAFETY: `FfStream` is owned and used exclusively by its single demux/decode thread;
// cross-thread cancellation goes solely through `abort_ptr` and `holo_ff_abort`.
unsafe impl Send for FfStream {}

/// Returns `true` if `s` starts with a Windows drive prefix (`C:/` or `C:\`).
fn is_win_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

/// Decodes `%XX` percent-escapes as UTF-8.
fn percent_decode_utf8(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Normalizes `file://` URIs (including Windows `file://C:/...` and `file:///C:/...`)
/// into native filesystem paths for FFmpeg `avformat_open_input`.
pub fn normalize_open_url(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.to_string();
    };
    let path = if let Some(after) = rest.strip_prefix("localhost/") {
        if is_win_drive_path(after) { after.to_string() } else { format!("/{after}") }
    } else if let Some(after) = rest.strip_prefix('/') {
        if is_win_drive_path(after) { after.to_string() } else { rest.to_string() }
    } else if is_win_drive_path(rest) {
        rest.to_string()
    } else {
        format!("//{rest}")
    };
    if path.contains('%') && !Path::new(&path).exists()
        && let Some(decoded) = percent_decode_utf8(&path)
        && Path::new(&decoded).exists()
    {
        return decoded;
    }
    path
}

impl FfStream {
    pub fn open(
        lib: &FfLibrary,
        url: &str,
        headers_crlf: &str,
        user_agent: &str,
        referer: &str,
        start_ms: i64,
        audio_only: bool,
    ) -> Result<Self, String> {
        Self::open_with_surface(lib, url, headers_crlf, user_agent, referer, start_ms, audio_only, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_with_surface(
        lib: &FfLibrary,
        url: &str,
        headers_crlf: &str,
        user_agent: &str,
        referer: &str,
        start_ms: i64,
        audio_only: bool,
        android_surface: Option<usize>,
    ) -> Result<Self, String> {
        let open_url = normalize_open_url(url);
        let c_url = to_cstring_or_empty(&open_url);
        let c_hdr = if headers_crlf.is_empty() { None } else { Some(to_cstring_or_empty(headers_crlf)) };
        let c_ua = if user_agent.is_empty() { None } else { Some(to_cstring_or_empty(user_agent)) };
        let c_ref = if referer.is_empty() { None } else { Some(to_cstring_or_empty(referer)) };
        let mut err = [0 as c_char; 512];
        let surf_ptr = android_surface.map_or(std::ptr::null_mut(), |p| p as *mut c_void);
        let ptr = unsafe {
            if !surf_ptr.is_null()
                && let Some(open_s) = lib.calls.open_with_surface
            {
                open_s(
                    c_url.as_ptr(),
                    c_hdr.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    c_ua.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    c_ref.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    start_ms,
                    i32::from(audio_only),
                    surf_ptr,
                    err.as_mut_ptr(),
                    err.len() as c_int,
                )
            } else {
                (lib.calls.open)(
                    c_url.as_ptr(),
                    c_hdr.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    c_ua.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    c_ref.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    start_ms,
                    i32::from(audio_only),
                    err.as_mut_ptr(),
                    err.len() as c_int,
                )
            }
        };
        if ptr.is_null() {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(if msg.is_empty() { "failed to open video stream".into() } else { msg });
        }
        Ok(Self {
            lib: lib.clone(),
            ptr,
            abort_ptr: Arc::new(Mutex::new(ptr as usize)),
        })
    }

    pub fn abort_handle(&self) -> FfAbortHandle {
        FfAbortHandle {
            _lib: self.lib._lib.clone(),
            ptr: self.abort_ptr.clone(),
            abort_fn: self.lib.calls.abort,
        }
    }

    pub fn info(&self) -> Result<FfInfo, String> {
        let mut raw = unsafe { std::mem::zeroed::<RawInfo>() };
        if unsafe { (self.lib.calls.info)(self.ptr, &mut raw) } != 0 {
            return Err("holo_ff_info failed".into());
        }
        Ok(FfInfo {
            dur_ms: raw.dur_ms.max(0),
            w: raw.w.max(0) as u32,
            h: raw.h.max(0) as u32,
            fps: raw.fps,
            video_is_av1: raw.video_is_av1 != 0,
            num_audio: raw.num_audio,
            num_sub: raw.num_sub,
            num_attachments: raw.num_attachments,
            selected_audio_id: raw.selected_audio_id,
            selected_sub_id: raw.selected_sub_id,
            hwaccel: raw.hwaccel != 0,
            rotation_deg: (raw.rotation_deg.rem_euclid(360)) as u16,
            sar_num: raw.sar_num.max(1) as u32,
            sar_den: raw.sar_den.max(1) as u32,
            video_codec: c_str_bytes(&raw.video_codec),
        })
    }

    pub fn tracks(&self, kind: i32, count: i32) -> Vec<FfTrack> {
        let mut out = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let mut raw = unsafe { std::mem::zeroed::<RawTrack>() };
            if unsafe { (self.lib.calls.track)(self.ptr, kind, i, &mut raw) } == 0 {
                let extradata = if !raw.extradata.is_null() && raw.extradata_len > 0 {
                    unsafe { std::slice::from_raw_parts(raw.extradata, raw.extradata_len as usize) }.to_vec()
                } else {
                    Vec::new()
                };
                out.push(FfTrack {
                    id: raw.id,
                    is_default: raw.is_default != 0,
                    is_ass: raw.is_ass != 0,
                    is_bitmap: raw.is_bitmap != 0,
                    extradata,
                    lang: c_str_bytes(&raw.lang),
                    title: c_str_bytes(&raw.title),
                    codec: c_str_bytes(&raw.codec),
                });
            }
        }
        out
    }

    pub fn attachments(&self, count: i32) -> Vec<FfAttachment> {
        let mut out = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let mut name_ptr: *const c_char = std::ptr::null();
            let mut data_ptr: *const u8 = std::ptr::null();
            let mut len: c_int = 0;
            if unsafe { (self.lib.calls.attachment)(self.ptr, i, &mut name_ptr, &mut data_ptr, &mut len) } == 0
                && !name_ptr.is_null()
                && !data_ptr.is_null()
                && len > 0
            {
                let name = unsafe { CStr::from_ptr(name_ptr) }.to_string_lossy().into_owned();
                let data = unsafe { std::slice::from_raw_parts(data_ptr, len as usize) }.to_vec();
                out.push(FfAttachment { name, data });
            }
        }
        out
    }

    pub fn select_audio(&self, audio_id: i32) -> Result<(), String> {
        if unsafe { (self.lib.calls.select_audio)(self.ptr, audio_id) } != 0 {
            Err(format!("failed to select audio track {audio_id}"))
        } else {
            Ok(())
        }
    }

    pub fn select_sub(&self, sub_id: i32) -> Result<(), String> {
        if unsafe { (self.lib.calls.select_sub)(self.ptr, sub_id) } != 0 {
            Err(format!("failed to select subtitle track {sub_id}"))
        } else {
            Ok(())
        }
    }

    pub fn seek(&self, target_ms: i64) -> Result<(), String> {
        if unsafe { (self.lib.calls.seek)(self.ptr, target_ms) } != 0 {
            Err("seek failed".into())
        } else {
            Ok(())
        }
    }

    pub fn set_d3d11_zero_copy(&self, enable: bool) {
        unsafe { (self.lib.calls.set_d3d11_zero_copy)(self.ptr, i32::from(enable)) };
    }

    pub fn set_video_paused(&self, paused: bool) {
        if let Some(f) = self.lib.calls.set_video_paused {
            unsafe { f(self.ptr, i32::from(paused)) };
        }
    }

    pub fn read_event(&self) -> Result<FfEvent, String> {
        self.read_event_pooled(&BufferPool::default())
    }

    pub fn read_event_pooled(&self, pool: &BufferPool) -> Result<FfEvent, String> {
        let mut raw = unsafe { std::mem::zeroed::<RawEvent>() };
        let mut err = [0 as c_char; 512];
        let rc = unsafe { (self.lib.calls.read)(self.ptr, &mut raw, err.as_mut_ptr(), err.len() as c_int) };
        if rc != 0 || raw.kind == HOLO_FF_EVENT_ERROR {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(if msg.is_empty() { "decode error".into() } else { msg });
        }
        match raw.kind {
            HOLO_FF_EVENT_VIDEO_YUV => yuv_event_from_raw(&raw, pool),
            HOLO_FF_EVENT_VIDEO_D3D11 => {
                if raw.hw_frame.is_null() {
                    return Err("missing D3D11 frame pointer".into());
                }
                Ok(FfEvent::VideoD3D11 {
                    pts_ms: raw.pts_ms,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    bpc: raw.bpc as u8,
                    bt2020: raw.bt2020 != 0,
                    color_space: raw.color_space as u8,
                    color_trc: raw.color_trc as u8,
                    full_range: raw.full_range != 0,
                    frame: FfHwFrame {
                        lib: self.lib.clone(),
                        ptr: raw.hw_frame,
                    },
                })
            }
            HOLO_FF_EVENT_VIDEO_CUDA => {
                if raw.hw_frame.is_null() {
                    return Err("missing CUDA frame pointer".into());
                }
                Ok(FfEvent::VideoCuda {
                    pts_ms: raw.pts_ms,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    bpc: raw.bpc as u8,
                    color_space: raw.color_space as u8,
                    color_trc: raw.color_trc as u8,
                    full_range: raw.full_range != 0,
                    frame: FfHwFrame {
                        lib: self.lib.clone(),
                        ptr: raw.hw_frame,
                    },
                })
            }
            HOLO_FF_EVENT_VIDEO_DMABUF => {
                if raw.hw_frame.is_null() {
                    return Err("missing VAAPI DMA-BUF frame pointer".into());
                }
                Ok(FfEvent::VideoDmaBuf {
                    pts_ms: raw.pts_ms,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    bpc: raw.bpc as u8,
                    color_space: raw.color_space as u8,
                    color_trc: raw.color_trc as u8,
                    full_range: raw.full_range != 0,
                    frame: FfHwFrame {
                        lib: self.lib.clone(),
                        ptr: raw.hw_frame,
                    },
                })
            }
            HOLO_FF_EVENT_VIDEO_IOSURFACE => {
                if raw.hw_frame.is_null() {
                    return Err("missing VideoToolbox IOSurface frame pointer".into());
                }
                Ok(FfEvent::VideoIoSurface {
                    pts_ms: raw.pts_ms,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    bpc: raw.bpc as u8,
                    color_space: raw.color_space as u8,
                    color_trc: raw.color_trc as u8,
                    full_range: raw.full_range != 0,
                    frame: FfHwFrame {
                        lib: self.lib.clone(),
                        ptr: raw.hw_frame,
                    },
                })
            }
            HOLO_FF_EVENT_VIDEO_MEDIACODEC => {
                if raw.hw_frame.is_null() {
                    return Err("missing MediaCodec frame pointer".into());
                }
                Ok(FfEvent::VideoMediaCodec {
                    pts_ms: raw.pts_ms,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    bpc: raw.bpc as u8,
                    color_space: raw.color_space as u8,
                    color_trc: raw.color_trc as u8,
                    full_range: raw.full_range != 0,
                    frame: FfHwFrame {
                        lib: self.lib.clone(),
                        ptr: raw.hw_frame,
                    },
                })
            }
            HOLO_FF_EVENT_VIDEO_AV1 => {
                let data = if !raw.data.is_null() && raw.data_len > 0 {
                    unsafe { std::slice::from_raw_parts(raw.data, raw.data_len as usize) }.to_vec()
                } else {
                    Vec::new()
                };
                Ok(FfEvent::VideoAv1 {
                    pts_ms: raw.pts_ms,
                    color_trc: raw.color_trc.clamp(0, 2) as u8,
                    data,
                })
            }
            HOLO_FF_EVENT_AUDIO_PCM => {
                let count = (raw.audio_frames.max(0) as usize) * 2;
                let samples = if !raw.data.is_null() && count > 0 {
                    unsafe { std::slice::from_raw_parts(raw.data as *const f32, count) }.to_vec()
                } else {
                    Vec::new()
                };
                Ok(FfEvent::AudioPcm { pts_ms: raw.pts_ms, samples })
            }
            HOLO_FF_EVENT_SUB_PKT => {
                let data = if !raw.data.is_null() && raw.data_len > 0 {
                    unsafe { std::slice::from_raw_parts(raw.data, raw.data_len as usize) }.to_vec()
                } else {
                    Vec::new()
                };
                Ok(FfEvent::SubPkt {
                    track_id: raw.track_id,
                    pts_ms: raw.pts_ms,
                    dur_ms: raw.dur_ms,
                    is_ass: raw.is_ass != 0,
                    data,
                })
            }
            HOLO_FF_EVENT_SUB_BITMAP => {
                let rgba = if !raw.data.is_null() && raw.data_len > 0 {
                    unsafe { std::slice::from_raw_parts(raw.data, raw.data_len as usize) }.to_vec()
                } else {
                    Vec::new()
                };
                Ok(FfEvent::SubBitmap {
                    track_id: raw.track_id,
                    pts_ms: raw.pts_ms,
                    dur_ms: raw.dur_ms,
                    x: raw.sub_x,
                    y: raw.sub_y,
                    w: raw.w.max(0) as u32,
                    h: raw.h.max(0) as u32,
                    canvas_w: raw.sub_canvas_w.max(0) as u32,
                    canvas_h: raw.sub_canvas_h.max(0) as u32,
                    rgba,
                })
            }
            HOLO_FF_EVENT_EOF => Ok(FfEvent::Eof),
            other => Err(format!("unexpected event {other}")),
        }
    }
}

impl Drop for FfStream {
    fn drop(&mut self) {
        let ptr = {
            let mut g = self.abort_ptr.lock().unwrap();
            let p = *g;
            *g = 0;
            p
        };
        if ptr != 0 {
            unsafe { (self.lib.calls.close)(ptr as *mut c_void) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_structs_have_expected_natural_alignment_and_sizes() {
        assert_eq!(std::mem::size_of::<RawInfo>(), 96);
        assert_eq!(std::mem::size_of::<RawTrack>(), 208);
        assert_eq!(std::mem::size_of::<RawEvent>(), 144);
    }

    #[test]
    fn buffer_pool_reuses_allocations_without_reallocate() {
        let pool = BufferPool::default();
        let a = pool.take(1920 * 1080);
        let ptr_a = a.as_ptr();
        let cap_a = a.capacity();
        pool.put(a);
        let b = pool.take(1920 * 1080);
        assert_eq!(b.as_ptr(), ptr_a, "expected pooled Vec pointer reuse");
        assert_eq!(b.capacity(), cap_a);
    }

    #[test]
    fn normalize_open_url_handles_windows_unix_unc_and_percent_encoding() {
        assert_eq!(normalize_open_url("file://C:/Temp/ep1/video.mkv"), "C:/Temp/ep1/video.mkv");
        assert_eq!(normalize_open_url(r"file://C:\Temp\ep1\video.mkv"), r"C:\Temp\ep1\video.mkv");
        assert_eq!(normalize_open_url("file:///C:/Temp/ep1/video.mkv"), "C:/Temp/ep1/video.mkv");
        assert_eq!(normalize_open_url("file://localhost/C:/Temp/ep1/video.mkv"), "C:/Temp/ep1/video.mkv");
        assert_eq!(normalize_open_url("file:///home/user/video.mkv"), "/home/user/video.mkv");
        assert_eq!(normalize_open_url("file://nas/share/ep1.mkv"), "//nas/share/ep1.mkv");
        assert_eq!(normalize_open_url("https://example.com/v.m3u8"), "https://example.com/v.m3u8");
        assert_eq!(normalize_open_url(r"C:\Temp\a.mkv"), r"C:\Temp\a.mkv");

        let dir = std::env::temp_dir().join(format!("holo_ff_url_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let real_file = dir.join("my video clip.mkv");
        std::fs::write(&real_file, b"ok").unwrap();
        let encoded_name = "my%20video%20clip.mkv";
        let uri = format!("file://{}/{}", dir.display().to_string().trim_end_matches(['/', '\\']), encoded_name);
        let normalized = normalize_open_url(&uri);
        assert_eq!(Path::new(&normalized), real_file.as_path());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
