//! Native `libass` FFI renderer for Windows (DirectWrite), Linux (Fontconfig), and macOS (CoreText),
//! with embedded MKV font support, SRT/WebVTT->ASS conversion, and PGS/VobSub bitmap subtitle compositing.

#[cfg(any(has_libass, target_os = "linux", target_os = "macos"))]
use std::ffi::{CString, c_char, c_int, c_void};
#[cfg(any(has_libass, target_os = "linux", target_os = "macos"))]
use std::ptr;

/// Decoded bitmap subtitle cue (Blu-ray PGS, DVD VobSub, DVB).
#[derive(Clone)]
pub(crate) struct BitmapSubCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub canvas_w: u32,
    pub canvas_h: u32,
    /// Premultiplied RGBA pixels (`w * h * 4`), empty for PGS clear display sets.
    pub rgba: Vec<u8>,
}

/// True when subtitle text is an ASS/SSA script.
#[cfg_attr(not(any(has_libass, target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) fn is_ass_script(text: &str) -> bool {
    let head = text.trim_start_matches('\u{feff}');
    let end = head.floor_char_boundary(head.len().min(4096));
    let sample = &head[..end];
    sample.contains("[Script Info]")
        || sample.contains("[V4+ Styles]")
        || sample.contains("[V4 Styles]")
        || sample.contains("[Events]")
        || sample.starts_with("Dialogue:")
        || sample.contains("\nDialogue:")
}

/// Converts plain SRT or WebVTT text into a clean ASS script so `libass` handles
/// word-wrapping, collision stacking, CJK DirectWrite fallback, and crisp vector outlines.
pub(crate) fn plain_to_ass_script(raw: &str) -> String {
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::from(
        "[Script Info]\n\
         ScriptType: v4.00+\n\
         PlayResX: 1920\n\
         PlayResY: 1080\n\
         WrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,Segoe UI,62,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3.2,1.6,2,60,60,52,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );

    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim();
        if let Some((start_ms, end_ms, settings)) = parse_cue_timing_line(line) {
            i += 1;
            let mut body_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                body_lines.push(lines[i].trim_end());
                i += 1;
            }
            if !body_lines.is_empty() && end_ms > start_ms {
                let mut ass_text = convert_markup_to_ass(&body_lines.join("\\N"));
                if let Some(tag) = vtt_settings_to_ass_tag(settings) {
                    ass_text = format!("{tag}{ass_text}");
                }
                if !ass_text.is_empty() {
                    out.push_str(&format!(
                        "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
                        fmt_ass_time(start_ms),
                        fmt_ass_time(end_ms),
                        ass_text
                    ));
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_cue_timing_line(line: &str) -> Option<(i64, i64, &str)> {
    let (left, right) = line.split_once("-->")?;
    let start = parse_srt_vtt_time(left.trim())?;
    let right = right.trim();
    let (end_tok, rest) = match right.find(char::is_whitespace) {
        Some(idx) => (&right[..idx], right[idx..].trim()),
        None => (right, ""),
    };
    let end = parse_srt_vtt_time(end_tok)?;
    Some((start, end, rest))
}

/// Parses `HH:MM:SS.mmm`, `HH:MM:SS,mmm`, `MM:SS.mmm`, including 1- or 2-digit fractional seconds.
pub(crate) fn parse_srt_vtt_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (hms, frac) = match s.find(['.', ',']) {
        Some(idx) => (&s[..idx], &s[idx + 1..]),
        None => (s, ""),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, sec): (i64, i64, i64) = match parts.len() {
        3 => (parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?),
        2 => (0, parts[0].parse().ok()?, parts[1].parse().ok()?),
        _ => return None,
    };
    let frac_digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
    let ms: i64 = match frac_digits.len() {
        0 => 0,
        1 => frac_digits.parse::<i64>().ok()? * 100,
        2 => frac_digits.parse::<i64>().ok()? * 10,
        _ => frac_digits[..3].parse::<i64>().ok()?,
    };
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

fn fmt_ass_time(ms: i64) -> String {
    let ms = ms.max(0);
    let cs = (ms / 10) % 100;
    let total_s = ms / 1000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

fn vtt_settings_to_ass_tag(settings: &str) -> Option<&'static str> {
    if settings.is_empty() {
        return None;
    }
    let top = settings.split_whitespace().any(|tok| {
        tok.strip_prefix("line:")
            .and_then(|v| v.trim_end_matches('%').parse::<f32>().ok())
            .is_some_and(|n| (0.0..=30.0).contains(&n))
    });
    if top { Some("{\\an8}") } else { None }
}

pub(crate) fn convert_markup_to_ass(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(rel_end) = s[i..].find('>')
        {
            let tag = s[i + 1..i + rel_end].trim();
            let low = tag.to_ascii_lowercase();
            match low.as_str() {
                "i" => out.push_str("{\\i1}"),
                "/i" => out.push_str("{\\i0}"),
                "b" => out.push_str("{\\b1}"),
                "/b" => out.push_str("{\\b0}"),
                "u" => out.push_str("{\\u1}"),
                "/u" => out.push_str("{\\u0}"),
                "br" | "br/" | "br /" => out.push_str("\\N"),
                _ if low.starts_with("font") => {
                    if let Some(hex) = extract_font_color_hex(&low) {
                        // HTML #RRGGBB -> ASS {\1c&HBBGGRR&}
                        out.push_str(&format!("{{\\1c&H{}{}{}&}}", &hex[4..6], &hex[2..4], &hex[0..2]));
                    }
                }
                "/font" => out.push_str("{\\1c&HFFFFFF&}"),
                _ => {}
            }
            i += rel_end + 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        if ch == '&' {
            if s[i..].starts_with("&amp;") {
                out.push('&');
                i += 5;
                continue;
            } else if s[i..].starts_with("&lt;") {
                out.push('<');
                i += 4;
                continue;
            } else if s[i..].starts_with("&gt;") {
                out.push('>');
                i += 4;
                continue;
            } else if s[i..].starts_with("&nbsp;") {
                out.push(' ');
                i += 6;
                continue;
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn extract_font_color_hex(low_tag: &str) -> Option<&str> {
    let idx = low_tag.find("color=")?;
    let rest = low_tag[idx + 6..].trim_start_matches(['"', '\'', ' ']);
    let rest = rest.strip_prefix('#')?;
    if rest.len() >= 6 && rest.as_bytes()[..6].iter().all(|b| b.is_ascii_hexdigit()) {
        Some(&rest[..6])
    } else {
        None
    }
}

/// Renders active PGS/VobSub/DVB bitmap cues onto a premultiplied RGBA canvas sized `(w, h)`.
pub(crate) fn composite_bitmap_cues(
    cues: &[BitmapSubCue],
    now_ms: i64,
    dst_w: u32,
    dst_h: u32,
    buf: &mut Vec<u8>,
) -> bool {
    // Find latest cue whose start_ms <= now_ms (PGS cues stay until end_ms or next clear cue).
    let mut active: Option<&BitmapSubCue> = None;
    for c in cues {
        if c.start_ms <= now_ms && now_ms < c.end_ms {
            active = Some(c);
        }
    }
    let Some(cue) = active else {
        return false;
    };
    if cue.rgba.is_empty() || cue.w == 0 || cue.h == 0 || dst_w == 0 || dst_h == 0 {
        return false;
    }
    let need = (dst_w as usize) * (dst_h as usize) * 4;
    if buf.len() != need {
        buf.resize(need, 0);
    }
    buf.fill(0);

    let cw = cue.canvas_w.max(cue.w).max(1) as f64;
    let ch = cue.canvas_h.max(cue.h).max(1) as f64;
    let sx = dst_w as f64 / cw;
    let sy = dst_h as f64 / ch;

    let x0 = ((cue.x as f64 * sx).round() as i32).clamp(0, dst_w as i32);
    let y0 = ((cue.y as f64 * sy).round() as i32).clamp(0, dst_h as i32);
    let x1 = (((cue.x as f64 + cue.w as f64) * sx).round() as i32).clamp(x0, dst_w as i32);
    let y1 = (((cue.y as f64 + cue.h as f64) * sy).round() as i32).clamp(y0, dst_h as i32);
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    if rw == 0 || rh == 0 {
        return false;
    }

    for dy in 0..rh {
        let src_y = ((dy * cue.h as usize) / rh).min(cue.h as usize - 1);
        let dst_row = ((y0 as usize + dy) * dst_w as usize + x0 as usize) * 4;
        let src_row = src_y * cue.w as usize * 4;
        for dx in 0..rw {
            let src_x = ((dx * cue.w as usize) / rw).min(cue.w as usize - 1);
            let sp = src_row + src_x * 4;
            let dp = dst_row + dx * 4;
            buf[dp..dp + 4].copy_from_slice(&cue.rgba[sp..sp + 4]);
        }
    }
    true
}

#[cfg(any(has_libass, target_os = "linux", target_os = "macos"))]
mod ffi {
    use super::*;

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

    #[cfg(target_os = "windows")]
    const DEFAULT_FONT_PROVIDER: c_int = 4; // ASS_FONTPROVIDER_DIRECTWRITE
    #[cfg(target_os = "android")]
    const DEFAULT_FONT_PROVIDER: c_int = 0; // ASS_FONTPROVIDER_NONE (no fontconfig on Android; system fonts added explicitly)
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    const DEFAULT_FONT_PROVIDER: c_int = 1; // ASS_FONTPROVIDER_AUTODETECT (Fontconfig on Linux, CoreText on macOS/iOS)

    #[cfg(target_os = "windows")]
    const DEFAULT_FONT_FAMILY: &str = "Segoe UI";
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const DEFAULT_FONT_FAMILY: &str = "Helvetica Neue";
    #[cfg(target_os = "android")]
    const DEFAULT_FONT_FAMILY: &str = "Roboto";
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "ios", target_os = "android")))]
    const DEFAULT_FONT_FAMILY: &str = "sans-serif";

    #[derive(Clone, Copy)]
    struct AssApi {
        library_init: unsafe extern "C" fn() -> *mut ASS_Library,
        library_done: unsafe extern "C" fn(*mut ASS_Library),
        set_message_cb: unsafe extern "C" fn(*mut ASS_Library, MsgCallback, *mut c_void),
        add_font: unsafe extern "C" fn(*mut ASS_Library, *const c_char, *const c_char, c_int),
        clear_fonts: unsafe extern "C" fn(*mut ASS_Library),
        renderer_init: unsafe extern "C" fn(*mut ASS_Library) -> *mut ASS_Renderer,
        renderer_done: unsafe extern "C" fn(*mut ASS_Renderer),
        set_frame_size: unsafe extern "C" fn(*mut ASS_Renderer, c_int, c_int),
        set_storage_size: unsafe extern "C" fn(*mut ASS_Renderer, c_int, c_int),
        set_font_scale: unsafe extern "C" fn(*mut ASS_Renderer, f64),
        set_fonts: unsafe extern "C" fn(*mut ASS_Renderer, *const c_char, *const c_char, c_int, *const c_char, c_int),
        new_track: unsafe extern "C" fn(*mut ASS_Library) -> *mut ASS_Track,
        free_track: unsafe extern "C" fn(*mut ASS_Track),
        process_codec_private: unsafe extern "C" fn(*mut ASS_Track, *const c_char, c_int),
        process_chunk: unsafe extern "C" fn(*mut ASS_Track, *const c_char, c_int, i64, i64),
        flush_events: unsafe extern "C" fn(*mut ASS_Track),
        read_memory: unsafe extern "C" fn(*mut ASS_Library, *const c_char, usize, *const c_char) -> *mut ASS_Track,
        render_frame: unsafe extern "C" fn(*mut ASS_Renderer, *mut ASS_Track, i64, *mut c_int) -> *mut ASS_Image,
    }

    #[cfg(has_libass)]
    fn load_api() -> Option<AssApi> {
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
            fn ass_set_font_scale(priv_: *mut ASS_Renderer, font_scale: f64);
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
        Some(AssApi {
            library_init: ass_library_init,
            library_done: ass_library_done,
            set_message_cb: ass_set_message_cb,
            add_font: ass_add_font,
            clear_fonts: ass_clear_fonts,
            renderer_init: ass_renderer_init,
            renderer_done: ass_renderer_done,
            set_frame_size: ass_set_frame_size,
            set_storage_size: ass_set_storage_size,
            set_font_scale: ass_set_font_scale,
            set_fonts: ass_set_fonts,
            new_track: ass_new_track,
            free_track: ass_free_track,
            process_codec_private: ass_process_codec_private,
            process_chunk: ass_process_chunk,
            flush_events: ass_flush_events,
            read_memory: ass_read_memory,
            render_frame: ass_render_frame,
        })
    }

    #[cfg(not(has_libass))]
    fn load_api() -> Option<AssApi> {
        use libloading::Library;
        use std::sync::OnceLock;
        static API: OnceLock<Option<AssApi>> = OnceLock::new();
        *API.get_or_init(|| {
            let mut candidates: Vec<std::path::PathBuf> = Vec::new();
            if let Some(p) = std::env::var_os("HOLO_LIBASS_LIB") {
                candidates.push(p.into());
            }
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                #[cfg(target_os = "macos")]
                {
                    candidates.push(dir.join("../Frameworks/libass.dylib"));
                    candidates.push(dir.join("../Frameworks/libass.9.dylib"));
                    candidates.push(dir.join("libass.dylib"));
                }
                #[cfg(target_os = "linux")]
                {
                    candidates.push(dir.join("libass.so.9"));
                    candidates.push(dir.join("libass.so"));
                }
            }
            let lib = candidates
                .into_iter()
                .filter(|p| p.is_file())
                .find_map(|p| unsafe { Library::new(&p).ok() })
                .or_else(|| {
                    #[cfg(target_os = "macos")]
                    let names: &[&str] = &["libass.9.dylib", "libass.dylib", "/opt/homebrew/lib/libass.dylib", "/usr/local/lib/libass.dylib"];
                    #[cfg(not(target_os = "macos"))]
                    let names: &[&str] = &["libass.so.9", "libass.so"];
                    names.iter().find_map(|n| unsafe { Library::new(n).ok() })
                })?;

            unsafe fn sym<T: Copy>(lib: &Library, name: &[u8]) -> Option<T> {
                unsafe { lib.get::<T>(name).ok().map(|s| *s) }
            }
            let api = unsafe {
                AssApi {
                    library_init: sym(&lib, b"ass_library_init\0")?,
                    library_done: sym(&lib, b"ass_library_done\0")?,
                    set_message_cb: sym(&lib, b"ass_set_message_cb\0")?,
                    add_font: sym(&lib, b"ass_add_font\0")?,
                    clear_fonts: sym(&lib, b"ass_clear_fonts\0")?,
                    renderer_init: sym(&lib, b"ass_renderer_init\0")?,
                    renderer_done: sym(&lib, b"ass_renderer_done\0")?,
                    set_frame_size: sym(&lib, b"ass_set_frame_size\0")?,
                    set_storage_size: sym(&lib, b"ass_set_storage_size\0")?,
                    set_font_scale: sym(&lib, b"ass_set_font_scale\0")?,
                    set_fonts: sym(&lib, b"ass_set_fonts\0")?,
                    new_track: sym(&lib, b"ass_new_track\0")?,
                    free_track: sym(&lib, b"ass_free_track\0")?,
                    process_codec_private: sym(&lib, b"ass_process_codec_private\0")?,
                    process_chunk: sym(&lib, b"ass_process_chunk\0")?,
                    flush_events: sym(&lib, b"ass_flush_events\0")?,
                    read_memory: sym(&lib, b"ass_read_memory\0")?,
                    render_frame: sym(&lib, b"ass_render_frame\0")?,
                }
            };
            // Keep libass resident for the process lifetime so fontconfig/CoreText caches never race dlclose.
            std::mem::forget(lib);
            Some(api)
        })
    }

    unsafe extern "C" fn silent_msg_cb(_level: c_int, _fmt: *const c_char, _args: *mut c_void, _data: *mut c_void) {}

    pub(crate) struct LibassWin {
        api: AssApi,
        lib: *mut ASS_Library,
        renderer: *mut ASS_Renderer,
        track: *mut ASS_Track,
        default_family: CString,
        buf: Vec<u8>,
        buf_w: u32,
        buf_h: u32,
        storage_w: u32,
        storage_h: u32,
        scale_pct: u32,
        has_content: bool,
        last_crop: (u32, u32, u32, u32),
        force_redraw: bool,
        plain_chunk_seq: i64,
    }

    #[cfg(target_os = "android")]
    fn android_fallback_font() -> CString {
        // With ASS_FONTPROVIDER_NONE, libass falls back to `default_font` for any glyph missing
        // from the matched style/embedded font. Prefer NotoSansCJK (full CJK + Latin) so Japanese
        // anime subs & signs always render even when an MKV embeds a Latin-only font.
        for path in [
            "/system/fonts/NotoSansCJK-Regular.ttc",
            "/system/fonts/DroidSansFallback.ttf",
            "/system/fonts/Roboto-Regular.ttf",
        ] {
            if std::path::Path::new(path).exists() {
                return CString::new(path).unwrap();
            }
        }
        CString::new("/system/fonts/Roboto-Regular.ttf").unwrap()
    }

    #[cfg(target_os = "android")]
    unsafe fn android_preload_fonts(api: &AssApi, lib: *mut ASS_Library) {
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
                    (api.add_font)(lib, cname.as_ptr(), bytes.as_ptr().cast(), bytes.len() as c_int);
                }
            }
        }
    }

    impl LibassWin {
        pub(crate) fn new() -> Option<Self> {
            let api = load_api()?;
            unsafe {
                let lib = (api.library_init)();
                if lib.is_null() {
                    return None;
                }
                (api.set_message_cb)(lib, Some(silent_msg_cb), ptr::null_mut());
                let renderer = (api.renderer_init)(lib);
                if renderer.is_null() {
                    (api.library_done)(lib);
                    return None;
                }
                #[cfg(target_os = "android")]
                android_preload_fonts(&api, lib);
                let default_family = CString::new(DEFAULT_FONT_FAMILY).unwrap();
                #[cfg(target_os = "android")]
                let default_font_c = android_fallback_font();
                #[cfg(target_os = "android")]
                let default_font_ptr = default_font_c.as_ptr();
                #[cfg(not(target_os = "android"))]
                let default_font_ptr = ptr::null();
                (api.set_fonts)(
                    renderer,
                    default_font_ptr,
                    default_family.as_ptr(),
                    DEFAULT_FONT_PROVIDER,
                    ptr::null(),
                    0,
                );
                (api.set_font_scale)(renderer, 1.0);
                Some(Self {
                    api,
                    lib,
                    renderer,
                    track: ptr::null_mut(),
                    default_family,
                    buf: Vec::new(),
                    buf_w: 0,
                    buf_h: 0,
                    storage_w: 0,
                    storage_h: 0,
                    scale_pct: 100,
                    has_content: false,
                    last_crop: (0, 0, 0, 0),
                    force_redraw: true,
                    plain_chunk_seq: 0,
                })
            }
        }

        pub(crate) fn set_scale_pct(&mut self, pct: u32) {
            let pct = pct.clamp(25, 400);
            if self.scale_pct != pct {
                self.scale_pct = pct;
                unsafe { (self.api.set_font_scale)(self.renderer, f64::from(pct) / 100.0) };
                self.force_redraw = true;
            }
        }

        pub(crate) fn reset_fonts(&mut self) {
            unsafe {
                (self.api.clear_fonts)(self.lib);
                #[cfg(target_os = "android")]
                android_preload_fonts(&self.api, self.lib);
                #[cfg(target_os = "android")]
                let default_font_c = android_fallback_font();
                #[cfg(target_os = "android")]
                let default_font_ptr = default_font_c.as_ptr();
                #[cfg(not(target_os = "android"))]
                let default_font_ptr = ptr::null();
                (self.api.set_fonts)(
                    self.renderer,
                    default_font_ptr,
                    self.default_family.as_ptr(),
                    DEFAULT_FONT_PROVIDER,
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
            let Ok(cname) = CString::new(name.replace('\0', "")) else { return };
            unsafe {
                (self.api.add_font)(self.lib, cname.as_ptr(), data.as_ptr().cast(), data.len() as c_int);
            }
            self.force_redraw = true;
        }

        pub(crate) fn finish_fonts(&mut self) {
            unsafe {
                #[cfg(target_os = "android")]
                let default_font_c = android_fallback_font();
                #[cfg(target_os = "android")]
                let default_font_ptr = default_font_c.as_ptr();
                #[cfg(not(target_os = "android"))]
                let default_font_ptr = ptr::null();
                (self.api.set_fonts)(
                    self.renderer,
                    default_font_ptr,
                    self.default_family.as_ptr(),
                    DEFAULT_FONT_PROVIDER,
                    ptr::null(),
                    1,
                );
            }
            self.force_redraw = true;
        }

        pub(crate) fn clear_track(&mut self) {
            if !self.track.is_null() {
                unsafe { (self.api.free_track)(self.track) };
                self.track = ptr::null_mut();
            }
            self.has_content = false;
            self.force_redraw = true;
            self.plain_chunk_seq = 0;
        }

        pub(crate) fn set_codec_private(&mut self, header: &[u8]) {
            self.clear_track();
            unsafe {
                let track = (self.api.new_track)(self.lib);
                if track.is_null() {
                    return;
                }
                if !header.is_empty() {
                    (self.api.process_codec_private)(track, header.as_ptr().cast(), header.len() as c_int);
                } else {
                    let default_hdr = plain_to_ass_script("");
                    (self.api.process_codec_private)(track, default_hdr.as_ptr().cast(), default_hdr.len() as c_int);
                }
                self.track = track;
            }
            self.force_redraw = true;
        }

        pub(crate) fn set_memory_script(&mut self, text: &str) {
            self.clear_track();
            if text.trim().is_empty() {
                return;
            }
            let converted;
            let bytes = if is_ass_script(text) {
                text.as_bytes()
            } else {
                converted = plain_to_ass_script(text);
                converted.as_bytes()
            };
            unsafe {
                let track = (self.api.read_memory)(self.lib, bytes.as_ptr().cast(), bytes.len(), ptr::null());
                if !track.is_null() {
                    self.track = track;
                }
            }
            self.force_redraw = true;
        }

        pub(crate) fn process_chunk(&mut self, chunk: &[u8], start_ms: i64, duration_ms: i64, is_ass: bool) {
            if self.track.is_null() || chunk.is_empty() {
                return;
            }
            if is_ass {
                unsafe {
                    (self.api.process_chunk)(
                        self.track,
                        chunk.as_ptr().cast(),
                        chunk.len() as c_int,
                        start_ms.max(0),
                        duration_ms.max(1),
                    );
                }
            } else {
                let raw = String::from_utf8_lossy(chunk);
                let clean = convert_markup_to_ass(&raw.replace("\r\n", "\\N").replace('\n', "\\N"));
                if clean.trim().is_empty() {
                    return;
                }
                self.plain_chunk_seq += 1;
                let line = format!("{},0,Default,,0,0,0,,{}", self.plain_chunk_seq, clean);
                unsafe {
                    (self.api.process_chunk)(
                        self.track,
                        line.as_ptr().cast(),
                        line.len() as c_int,
                        start_ms.max(0),
                        duration_ms.max(1),
                    );
                }
            }
            // Do NOT set `force_redraw = true` here: packets are demuxed seconds ahead of playback
            // and `ass_render_frame` natively sets `detect_change != 0` whenever a cue enters/leaves.
        }

        pub(crate) fn flush_events(&mut self) {
            if !self.track.is_null() {
                unsafe { (self.api.flush_events)(self.track) };
                self.force_redraw = true;
            }
        }

        pub(crate) fn needs_forced_redraw(&self) -> bool {
            self.force_redraw
        }

        /// Renders `time_ms` at `(frame_w, frame_h)` with video storage size `(storage_w, storage_h)`,
        /// returning a tightly cropped bounding box `(x, y, bw, bh, canvas_w, canvas_h, rgba, changed)`
        /// so GPU uploads and shading only cover the ~5–10% of the screen containing active subtitle text.
        pub(crate) fn render_cropped(
            &mut self,
            time_ms: i64,
            frame_w: u32,
            frame_h: u32,
            storage_w: u32,
            storage_h: u32,
        ) -> Option<(u32, u32, u32, u32, u32, u32, &[u8], bool)> {
            if self.track.is_null() || frame_w == 0 || frame_h == 0 {
                return None;
            }
            let fw = frame_w.clamp(320, 3840);
            let fh = frame_h.clamp(180, 2160);
            let sw = storage_w.max(1);
            let sh = storage_h.max(1);
            if self.buf_w != fw || self.buf_h != fh {
                self.buf_w = fw;
                self.buf_h = fh;
                unsafe { (self.api.set_frame_size)(self.renderer, fw as c_int, fh as c_int) };
                self.force_redraw = true;
            }
            if self.storage_w != sw || self.storage_h != sh {
                self.storage_w = sw;
                self.storage_h = sh;
                unsafe { (self.api.set_storage_size)(self.renderer, sw as c_int, sh as c_int) };
                self.force_redraw = true;
            }
            let mut changed: c_int = 0;
            let first_img = unsafe { (self.api.render_frame)(self.renderer, self.track, time_ms.max(0), &mut changed) };
            if changed == 0 && !self.force_redraw {
                let (cx, cy, cw, ch) = self.last_crop;
                return Some((cx, cy, if self.has_content { cw } else { 0 }, ch, fw, fh, &self.buf, false));
            }
            self.force_redraw = false;
            let mut min_x = fw as i32;
            let mut min_y = fh as i32;
            let mut max_x = 0i32;
            let mut max_y = 0i32;
            let mut img = first_img;
            while !img.is_null() {
                let im = unsafe { &*img };
                if im.w > 0 && im.h > 0 && !im.bitmap.is_null() && (255 - (im.color & 0xFF)) > 0 {
                    min_x = min_x.min(im.dst_x.max(0));
                    min_y = min_y.min(im.dst_y.max(0));
                    max_x = max_x.max((im.dst_x + im.w).min(fw as i32));
                    max_y = max_y.max((im.dst_y + im.h).min(fh as i32));
                }
                img = im.next;
            }
            if max_x <= min_x || max_y <= min_y {
                self.has_content = false;
                self.last_crop = (0, 0, 0, 0);
                return Some((0, 0, 0, 0, fw, fh, &[], true));
            }
            let bw = (max_x - min_x) as u32;
            let bh = (max_y - min_y) as u32;
            let need = (bw as usize) * (bh as usize) * 4;
            self.buf.resize(need, 0);
            self.buf.fill(0);
            let mut img = first_img;
            while !img.is_null() {
                let im = unsafe { &*img };
                if im.w > 0 && im.h > 0 && !im.bitmap.is_null() {
                    blend_ass_image_offset(im, &mut self.buf, min_x, min_y, bw as i32, bh as i32);
                }
                img = im.next;
            }
            self.has_content = true;
            self.last_crop = (min_x as u32, min_y as u32, bw, bh);
            Some((min_x as u32, min_y as u32, bw, bh, fw, fh, &self.buf, true))
        }

        /// Renders `time_ms` at `(frame_w, frame_h)` with video storage size `(storage_w, storage_h)`.
        /// Returns `(out_w, out_h, rgba, changed)` where `out_w == 0` means no visible subtitles.
        pub(crate) fn render(
            &mut self,
            time_ms: i64,
            frame_w: u32,
            frame_h: u32,
            storage_w: u32,
            storage_h: u32,
        ) -> Option<(u32, u32, &[u8], bool)> {
            if self.track.is_null() || frame_w == 0 || frame_h == 0 {
                return None;
            }
            let fw = frame_w.clamp(320, 3840);
            let fh = frame_h.clamp(180, 2160);
            let sw = storage_w.max(1);
            let sh = storage_h.max(1);
            if self.buf_w != fw || self.buf_h != fh {
                self.buf_w = fw;
                self.buf_h = fh;
                self.buf.resize((fw as usize) * (fh as usize) * 4, 0);
                unsafe { (self.api.set_frame_size)(self.renderer, fw as c_int, fh as c_int) };
                self.force_redraw = true;
            }
            if self.storage_w != sw || self.storage_h != sh {
                self.storage_w = sw;
                self.storage_h = sh;
                unsafe { (self.api.set_storage_size)(self.renderer, sw as c_int, sh as c_int) };
                self.force_redraw = true;
            }
            let mut changed: c_int = 0;
            let first_img = unsafe { (self.api.render_frame)(self.renderer, self.track, time_ms.max(0), &mut changed) };
            if changed == 0 && !self.force_redraw {
                return Some((if self.has_content { fw } else { 0 }, fh, &self.buf, false));
            }
            self.force_redraw = false;
            self.buf.resize((fw as usize) * (fh as usize) * 4, 0);
            self.buf.fill(0);
            let mut img = first_img;
            let mut any = false;
            while !img.is_null() {
                let im = unsafe { &*img };
                if im.w > 0 && im.h > 0 && !im.bitmap.is_null() {
                    any = true;
                    blend_ass_image(im, &mut self.buf, fw as i32, fh as i32);
                }
                img = im.next;
            }
            self.has_content = any;
            Some((if any { fw } else { 0 }, fh, &self.buf, true))
        }
    }

    impl Drop for LibassWin {
        fn drop(&mut self) {
            self.clear_track();
            unsafe {
                if !self.renderer.is_null() {
                    (self.api.renderer_done)(self.renderer);
                }
                if !self.lib.is_null() {
                    (self.api.library_done)(self.lib);
                }
            }
        }
    }

    fn blend_ass_image_offset(
        im: &ASS_Image,
        dst: &mut [u8],
        origin_x: i32,
        origin_y: i32,
        box_w: i32,
        box_h: i32,
    ) {
        let r = ((im.color >> 24) & 0xFF) as u32;
        let g = ((im.color >> 16) & 0xFF) as u32;
        let b = ((im.color >> 8) & 0xFF) as u32;
        let a = 255 - (im.color & 0xFF) as u32;
        if a == 0 {
            return;
        }
        let x0 = (im.dst_x - origin_x).max(0);
        let y0 = (im.dst_y - origin_y).max(0);
        let x1 = (im.dst_x + im.w - origin_x).min(box_w);
        let y1 = (im.dst_y + im.h - origin_y).min(box_h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = im.stride as isize;
        let cw = box_w as usize;
        for y in y0..y1 {
            let sy = (y + origin_y - im.dst_y) as isize;
            let src_row = unsafe { im.bitmap.offset(sy * stride) };
            let dst_row = (y as usize) * cw * 4;
            for x in x0..x1 {
                let sx = (x + origin_x - im.dst_x) as isize;
                let mask = unsafe { *src_row.offset(sx) } as u32;
                if mask == 0 {
                    continue;
                }
                let sa = (mask * a + 127) / 255;
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                let idx = dst_row + (x as usize) * 4;
                let pr = (r * sa + 127) / 255;
                let pg = (g * sa + 127) / 255;
                let pb = (b * sa + 127) / 255;
                dst[idx] = (pr + (dst[idx] as u32 * inv + 127) / 255).min(255) as u8;
                dst[idx + 1] = (pg + (dst[idx + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[idx + 2] = (pb + (dst[idx + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[idx + 3] = (sa + (dst[idx + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }

    fn blend_ass_image(im: &ASS_Image, dst: &mut [u8], canvas_w: i32, canvas_h: i32) {
        blend_ass_image_offset(im, dst, 0, 0, canvas_w, canvas_h);
    }
}

#[cfg(any(has_libass, target_os = "linux", target_os = "macos"))]
pub(crate) use ffi::LibassWin;

#[cfg(not(any(has_libass, target_os = "linux", target_os = "macos")))]
pub(crate) struct LibassWin;

#[cfg(not(any(has_libass, target_os = "linux", target_os = "macos")))]
impl LibassWin {
    pub(crate) fn new() -> Option<Self> {
        None
    }
    pub(crate) fn set_scale_pct(&mut self, _pct: u32) {}
    pub(crate) fn reset_fonts(&mut self) {}
    pub(crate) fn add_font(&mut self, _name: &str, _data: &[u8]) {}
    pub(crate) fn finish_fonts(&mut self) {}
    pub(crate) fn clear_track(&mut self) {}
    pub(crate) fn set_codec_private(&mut self, _header: &[u8]) {}
    pub(crate) fn set_memory_script(&mut self, _text: &str) {}
    pub(crate) fn process_chunk(&mut self, _chunk: &[u8], _start_ms: i64, _duration_ms: i64, _is_ass: bool) {}
    pub(crate) fn flush_events(&mut self) {}
    pub(crate) fn needs_forced_redraw(&self) -> bool {
        false
    }
    pub(crate) fn render_cropped(
        &mut self,
        _time_ms: i64,
        _frame_w: u32,
        _frame_h: u32,
        _storage_w: u32,
        _storage_h: u32,
    ) -> Option<(u32, u32, u32, u32, u32, u32, &[u8], bool)> {
        None
    }
    pub(crate) fn render(
        &mut self,
        _time_ms: i64,
        _frame_w: u32,
        _frame_h: u32,
        _storage_w: u32,
        _storage_h: u32,
    ) -> Option<(u32, u32, &[u8], bool)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_vtt_fractional_seconds_and_markup_convert_cleanly() {
        assert_eq!(parse_srt_vtt_time("00:00:01,5"), Some(1500));
        assert_eq!(parse_srt_vtt_time("00:00:01.25"), Some(1250));
        assert_eq!(parse_srt_vtt_time("01:02.005"), Some(62_005));
        let ass = plain_to_ass_script("WEBVTT\n\n00:00:01.5 --> 00:00:03.25 line:10%\n<i>Hello</i> &amp; <b>日本語</b>\n");
        assert!(ass.contains("0:00:01.50,0:00:03.25"));
        assert!(ass.contains("{\\an8}{\\i1}Hello{\\i0} & {\\b1}日本語{\\b0}"));
    }
}
