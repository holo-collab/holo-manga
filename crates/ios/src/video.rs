//! The video player of the iPhone: AVPlayer (see `csrc/video.m`) behind the app's own player
//! screens. The shared screens decide what to play and draw the controls; this plays it, tells
//! them where it is, and hands over each picture to draw under them.

use std::ffi::{CString, c_char, c_int, c_void};

#[repr(C)]
#[derive(Clone, Copy)]
struct HvState {
    playing: c_int,
    buffering: c_int,
    pos_ms: i64,
    dur_ms: i64,
    w: c_int,
    h: c_int,
    ended: c_int,
    failed: c_int,
    // 0 not known yet, 1 the stream holds a sound track, 2 it holds none
    sound: c_int,
    err: [c_char; 320],
}

unsafe extern "C" {
    fn hv_open(url: *const c_char, headers: *const c_char, resume_ms: i64, master: *const c_char) -> *mut c_void;
    fn hv_close(h: *mut c_void);
    fn hv_play(h: *mut c_void, play: c_int);
    fn hv_seek(h: *mut c_void, ms: i64);
    fn hv_speed(h: *mut c_void, speed: f32);
    fn hv_volume(h: *mut c_void, vol: f32);
    fn hv_state(h: *mut c_void, out: *mut HvState);
    fn hv_tracks(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hv_select(h: *mut c_void, kind: c_int, id: c_int);
    fn hv_cue(h: *mut c_void, dst: *mut c_char, cap: usize) -> c_int;
    fn hv_caption(text: *const c_char, bottom: f64, width: f64);
    fn hv_frame(h: *mut c_void, dst: *mut u8, cap: usize, w: *mut c_int, h: *mut c_int) -> c_int;
}

/// Where the player is.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub playing: bool,
    pub buffering: bool,
    pub pos_ms: i64,
    pub dur_ms: i64,
    pub w: i32,
    pub h: i32,
    pub ended: bool,
    /// Why it cannot play, when it cannot.
    pub failed: Option<String>,
    /// Whether the stream or file holds a sound track (None until known).
    pub sound: Option<bool>,
    /// The newest line of the system's error log for this stream (empty when none).
    pub note: String,
}

/// One picture, as RGBA.
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

pub struct Video {
    h: *mut c_void,
    /// The buffer pictures are copied into (kept between pictures).
    buf: Vec<u8>,
}

/// The most a picture may be: 4K, in bytes.
const MAX_FRAME: usize = 3840 * 2160 * 4;

impl Video {
    /// Starts playing `url` (an address or a file's path) with the request headers the source asked for.
    pub fn open(url: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with(url, headers, resume_ms, None)
    }

    /// Starts playing a master playlist the app made (`master` is its text): it names the picture and the
    /// separate sound together, and every address in it is complete.
    pub fn open_master(master: &str, headers: &[(String, String)], resume_ms: i64) -> Option<Video> {
        Self::open_with("holo-master://stream/master.m3u8", headers, resume_ms, Some(master))
    }

    fn open_with(url: &str, headers: &[(String, String)], resume_ms: i64, master: Option<&str>) -> Option<Video> {
        let m = CString::new(master.unwrap_or("").replace('\0', "")).ok()?;
        let u = CString::new(url.replace('\0', "")).ok()?;
        let hs = CString::new(headers.iter().map(|(k, v)| format!("{}: {}", k.replace(['\n', '\r'], " "), v.replace(['\n', '\r'], " "))).collect::<Vec<_>>().join("\n")).ok()?;
        // Safety: called on the main thread with valid strings.
        let h = unsafe { hv_open(u.as_ptr(), hs.as_ptr(), resume_ms, m.as_ptr()) };
        (!h.is_null()).then_some(Video { h, buf: Vec::new() })
    }

    pub fn play(&self, on: bool) {
        unsafe { hv_play(self.h, on as c_int) }
    }

    pub fn seek(&self, ms: i64) {
        unsafe { hv_seek(self.h, ms) }
    }

    pub fn speed(&self, s: f32) {
        unsafe { hv_speed(self.h, s) }
    }

    pub fn volume(&self, v: f32) {
        unsafe { hv_volume(self.h, v) }
    }

    pub fn state(&self) -> State {
        let mut o = std::mem::MaybeUninit::<HvState>::zeroed();
        // Safety: the player fills the whole structure.
        let o = unsafe {
            hv_state(self.h, o.as_mut_ptr());
            o.assume_init()
        };
        let err = unsafe { std::ffi::CStr::from_ptr(o.err.as_ptr()) }.to_string_lossy().into_owned();
        State { playing: o.playing != 0, buffering: o.buffering != 0, pos_ms: o.pos_ms, dur_ms: o.dur_ms, w: o.w, h: o.h, ended: o.ended != 0, failed: (o.failed != 0).then(|| err.clone()), note: if o.failed == 0 { err } else { String::new() }, sound: match o.sound { 1 => Some(true), 2 => Some(false), _ => None } }
    }

    /// The sound and subtitle tracks the stream or file holds, as the shared player reads them
    /// (`on_file_tracks_json`); None until the player is ready.
    pub fn tracks_json(&self) -> Option<String> {
        let mut b = vec![0 as c_char; 16 * 1024];
        // Safety: the buffer is as long as said.
        let got = unsafe { hv_tracks(self.h, b.as_mut_ptr(), b.len()) };
        (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
    }

    /// Chooses a sound track (`subtitles` false) or a subtitle track by the number `tracks_json` gave; no id turns subtitles off.
    pub fn select_track(&self, subtitles: bool, id: Option<i64>) {
        unsafe { hv_select(self.h, subtitles as c_int, id.map_or(-1, |i| i as c_int)) }
    }

    /// The subtitle line on screen when it changed since the last call (`Some("")`: none now).
    pub fn cue(&self) -> Option<String> {
        let mut b = vec![0 as c_char; 4096];
        // Safety: the buffer is as long as said.
        let got = unsafe { hv_cue(self.h, b.as_mut_ptr(), b.len()) };
        (got != 0).then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
    }

    /// The newest picture, if there is one that was not taken yet.
    pub fn frame(&mut self) -> Option<Frame> {
        if self.buf.len() < MAX_FRAME {
            self.buf.resize(MAX_FRAME, 0);
        }
        let (mut w, mut h) = (0, 0);
        // Safety: the buffer is MAX_FRAME bytes and the player writes no more than `cap`.
        let got = unsafe { hv_frame(self.h, self.buf.as_mut_ptr(), self.buf.len(), &mut w, &mut h) };
        (got != 0 && w > 0 && h > 0).then(|| Frame { w: w as u32, h: h as u32, rgba: self.buf[..(w as usize * h as usize * 4)].to_vec() })
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        unsafe { hv_close(self.h) }
    }
}

/// Shows the subtitle line with its bottom edge `bottom` points from the top of the screen (empty takes it away).
pub fn caption(text: &str, bottom: f64, width: f64) {
    if let Ok(t) = CString::new(text.replace('\0', "")) {
        // Safety: main thread, valid string.
        unsafe { hv_caption(t.as_ptr(), bottom, width) }
    }
}
