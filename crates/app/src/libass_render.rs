//! Native `libass` 0.17.3 FFI renderer for full ASS/SSA subtitle support on Android.
//! Renders positioned/karaoke/vector-drawn ASS scripts + embedded MKV fonts into a
//! premultiplied RGBA canvas ready for `VideoPass::upload_subtitle`.

#![cfg(all(target_os = "android", has_libass))]

use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr;

#[repr(C)]
struct ASS_Library {
    _unused: [u8; 0],
}

#[repr(C)]
struct ASS_Renderer {
    _unused: [u8; 0],
}

#[repr(C)]
struct ASS_Track {
    _unused: [u8; 0],
}

#[repr(C)]
struct ASS_Image {
    w: c_int,
    h: c_int,
    stride: c_int,
    bitmap: *mut u8,
    color: u32,
    dst_x: c_int,
    dst_y: c_int,
    next: *mut ASS_Image,
    kind: c_int,
}

type MsgCallback = Option<unsafe extern "C" fn(level: c_int, fmt: *const c_char, args: *mut c_void, data: *mut c_void)>;

const ASS_FONTPROVIDER_NONE: c_int = 0;

unsafe extern "C" {
    fn ass_library_init() -> *mut ASS_Library;
    fn ass_library_done(priv_: *mut ASS_Library);
    fn ass_set_message_cb(priv_: *mut ASS_Library, msg_cb: MsgCallback, msg_cb_data: *mut c_void);
    fn ass_add_font(library: *mut ASS_Library, name: *const c_char, data: *const c_char, data_size: c_int);
    fn ass_clear_fonts(library: *mut ASS_Library);

    fn ass_renderer_init(library: *mut ASS_Library) -> *mut ASS_Renderer;
    fn ass_renderer_done(priv_: *mut ASS_Renderer);
    fn ass_set_frame_size(priv_: *mut ASS_Renderer, w: c_int, h: c_int);
    fn ass_set_storage_size(priv_: *mut ASS_Renderer, w: c_int, h: c_int);
    fn ass_set_fonts(
        priv_: *mut ASS_Renderer,
        default_font: *const c_char,
        default_family: *const c_char,
        dfp: c_int,
        config: *const c_char,
        update: c_int,
    );

    fn ass_new_track(library: *mut ASS_Library) -> *mut ASS_Track;
    fn ass_free_track(track: *mut ASS_Track);
    fn ass_process_codec_private(track: *mut ASS_Track, data: *const c_char, size: c_int);
    fn ass_process_chunk(track: *mut ASS_Track, data: *const c_char, size: c_int, timecode: i64, duration: i64);
    fn ass_flush_events(track: *mut ASS_Track);
    fn ass_read_memory(library: *mut ASS_Library, buf: *const c_char, bufsize: usize, codepage: *const c_char) -> *mut ASS_Track;
    fn ass_render_frame(priv_: *mut ASS_Renderer, track: *mut ASS_Track, now: i64, detect_change: *mut c_int) -> *mut ASS_Image;
}

unsafe extern "C" fn silent_msg_cb(_level: c_int, _fmt: *const c_char, _args: *mut c_void, _data: *mut c_void) {}

/// Stateful `libass` library, renderer, and active track with cached RGBA output buffer.
pub(crate) struct LibassRenderer {
    lib: *mut ASS_Library,
    renderer: *mut ASS_Renderer,
    track: *mut ASS_Track,
    default_font: CString,
    default_family: CString,
    buf: Vec<u8>,
    buf_w: u32,
    buf_h: u32,
    has_content: bool,
    force_redraw: bool,
}

impl LibassRenderer {
    /// Initializes `libass` with Android's Roboto fallback font and no fontconfig.
    pub(crate) fn new() -> Option<Self> {
        unsafe {
            let lib = ass_library_init();
            if lib.is_null() {
                return None;
            }
            ass_set_message_cb(lib, Some(silent_msg_cb), ptr::null_mut());
            let renderer = ass_renderer_init(lib);
            if renderer.is_null() {
                ass_library_done(lib);
                return None;
            }
            let default_font = CString::new("/system/fonts/Roboto-Regular.ttf").unwrap();
            let default_family = CString::new("Roboto").unwrap();
            let mut out = Self {
                lib,
                renderer,
                track: ptr::null_mut(),
                default_font,
                default_family,
                buf: Vec::new(),
                buf_w: 0,
                buf_h: 0,
                has_content: false,
                force_redraw: true,
            };
            out.load_system_fonts();
            ass_set_fonts(
                out.renderer,
                out.default_font.as_ptr(),
                out.default_family.as_ptr(),
                ASS_FONTPROVIDER_NONE,
                ptr::null(),
                0,
            );
            Some(out)
        }
    }

    fn load_system_fonts(&mut self) {
        for (name, path) in [
            ("Roboto-Regular.ttf", "/system/fonts/Roboto-Regular.ttf"),
            ("Roboto-Bold.ttf", "/system/fonts/Roboto-Bold.ttf"),
            ("Roboto-Italic.ttf", "/system/fonts/Roboto-Italic.ttf"),
            ("Roboto-Medium.ttf", "/system/fonts/Roboto-Medium.ttf"),
            ("NotoSansCJK-Regular.ttc", "/system/fonts/NotoSansCJK-Regular.ttc"),
        ] {
            if let Ok(bytes) = std::fs::read(path)
                && let Ok(cname) = CString::new(name)
            {
                unsafe {
                    ass_add_font(self.lib, cname.as_ptr(), bytes.as_ptr().cast(), bytes.len() as c_int);
                }
            }
        }
    }

    pub(crate) fn reset_fonts(&mut self) {
        unsafe {
            ass_clear_fonts(self.lib);
            self.load_system_fonts();
            ass_set_fonts(
                self.renderer,
                self.default_font.as_ptr(),
                self.default_family.as_ptr(),
                ASS_FONTPROVIDER_NONE,
                ptr::null(),
                1,
            );
        }
        self.force_redraw = true;
    }

    pub(crate) fn add_font(&mut self, name: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let Ok(cname) = CString::new(name) else { return };
        unsafe {
            ass_add_font(self.lib, cname.as_ptr(), data.as_ptr().cast(), data.len() as c_int);
            ass_set_fonts(
                self.renderer,
                self.default_font.as_ptr(),
                self.default_family.as_ptr(),
                ASS_FONTPROVIDER_NONE,
                ptr::null(),
                1,
            );
        }
        self.force_redraw = true;
    }

    pub(crate) fn clear_track(&mut self) {
        if !self.track.is_null() {
            unsafe { ass_free_track(self.track) };
            self.track = ptr::null_mut();
        }
        self.has_content = false;
        self.force_redraw = true;
    }

    pub(crate) fn set_codec_private(&mut self, header: &[u8]) {
        self.clear_track();
        unsafe {
            let track = ass_new_track(self.lib);
            if track.is_null() {
                return;
            }
            if !header.is_empty() {
                ass_process_codec_private(track, header.as_ptr().cast(), header.len() as c_int);
            }
            self.track = track;
        }
        self.force_redraw = true;
    }

    pub(crate) fn set_memory_script(&mut self, data: &[u8]) {
        self.clear_track();
        if data.is_empty() {
            return;
        }
        unsafe {
            let track = ass_read_memory(self.lib, data.as_ptr().cast(), data.len(), ptr::null());
            if !track.is_null() {
                self.track = track;
            }
        }
        self.force_redraw = true;
    }

    pub(crate) fn process_chunk(&mut self, chunk: &[u8], start_ms: i64, duration_ms: i64) {
        if self.track.is_null() || chunk.is_empty() {
            return;
        }
        unsafe {
            ass_process_chunk(
                self.track,
                chunk.as_ptr().cast(),
                chunk.len() as c_int,
                start_ms,
                duration_ms.max(1),
            );
        }
        self.force_redraw = true;
    }

    pub(crate) fn flush_events(&mut self) {
        if !self.track.is_null() {
            unsafe { ass_flush_events(self.track) };
            self.force_redraw = true;
        }
    }

    pub(crate) fn has_track(&self) -> bool {
        !self.track.is_null()
    }

    /// Renders `now_ms` into a premultiplied RGBA buffer sized `(w, h)`.
    /// Returns `(out_w, h, rgba, changed)` where `out_w == 0` means no visible subtitles.
    pub(crate) fn render(&mut self, time_ms: i64, w: u32, h: u32) -> Option<(u32, u32, &[u8], bool)> {
        if self.track.is_null() || w == 0 || h == 0 {
            return None;
        }
        let size_changed = self.buf_w != w || self.buf_h != h;
        if size_changed {
            self.buf_w = w;
            self.buf_h = h;
            self.buf.resize((w as usize) * (h as usize) * 4, 0);
            unsafe {
                ass_set_frame_size(self.renderer, w as c_int, h as c_int);
                ass_set_storage_size(self.renderer, w as c_int, h as c_int);
            }
            self.force_redraw = true;
        }
        let mut changed: c_int = 0;
        let first_img = unsafe { ass_render_frame(self.renderer, self.track, time_ms.max(0), &mut changed) };
        if changed == 0 && !self.force_redraw {
            return Some((if self.has_content { w } else { 0 }, h, &self.buf, false));
        }
        self.force_redraw = false;
        self.buf.fill(0);
        let mut img = first_img;
        let mut any = false;
        while !img.is_null() {
            let im = unsafe { &*img };
            if im.w > 0 && im.h > 0 && !im.bitmap.is_null() {
                any = true;
                blend_ass_image(im, &mut self.buf, w as i32, h as i32);
            }
            img = im.next;
        }
        self.has_content = any;
        Some((if any { w } else { 0 }, h, &self.buf, true))
    }
}

impl Drop for LibassRenderer {
    fn drop(&mut self) {
        self.clear_track();
        unsafe {
            if !self.renderer.is_null() {
                ass_renderer_done(self.renderer);
            }
            if !self.lib.is_null() {
                ass_library_done(self.lib);
            }
        }
    }
}

fn blend_ass_image(im: &ASS_Image, dst: &mut [u8], canvas_w: i32, canvas_h: i32) {
    // libass color is 0xRRGGBBAA with inverted alpha (0 = opaque, 255 = transparent).
    let r = ((im.color >> 24) & 0xFF) as u32;
    let g = ((im.color >> 16) & 0xFF) as u32;
    let b = ((im.color >> 8) & 0xFF) as u32;
    let base_a = 255 - (im.color & 0xFF);
    if base_a == 0 {
        return;
    }

    let x0 = im.dst_x.max(0);
    let y0 = im.dst_y.max(0);
    let x1 = (im.dst_x + im.w).min(canvas_w);
    let y1 = (im.dst_y + im.h).min(canvas_h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let stride = im.stride as isize;
    for py in y0..y1 {
        let sy = (py - im.dst_y) as isize;
        let src_row = unsafe { im.bitmap.offset(sy * stride) };
        let dst_row = ((py * canvas_w) as usize) * 4;
        for px in x0..x1 {
            let sx = (px - im.dst_x) as isize;
            let cov = unsafe { *src_row.offset(sx) } as u32;
            if cov == 0 {
                continue;
            }
            let src_a = (cov * base_a + 127) / 255;
            if src_a == 0 {
                continue;
            }
            let off = dst_row + (px as usize) * 4;
            let sr = (r * src_a + 127) / 255;
            let sg = (g * src_a + 127) / 255;
            let sb = (b * src_a + 127) / 255;
            let inv = 255 - src_a;
            dst[off] = (sr + (dst[off] as u32 * inv + 127) / 255).min(255) as u8;
            dst[off + 1] = (sg + (dst[off + 1] as u32 * inv + 127) / 255).min(255) as u8;
            dst[off + 2] = (sb + (dst[off + 2] as u32 * inv + 127) / 255).min(255) as u8;
            dst[off + 3] = (src_a + (dst[off + 3] as u32 * inv + 127) / 255).min(255) as u8;
        }
    }
}
