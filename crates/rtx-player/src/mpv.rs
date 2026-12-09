//! mpv's engine (libmpv), opened at run time, drawing each frame into an OpenGL texture
//! the player owns or straight into its window. Linux uses the system's copy; Windows the
//! LGPL build that comes with the app. Declarations follow mpv's client.h, render.h and render_gl.h.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

type Handle = *mut c_void;
type RenderCtx = *mut c_void;
type Callback = unsafe extern "C" fn(*mut c_void);
pub type GetProc = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct GlInit {
    get_proc_address: GetProc,
    ctx: *mut c_void,
}

#[repr(C)]
struct GlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

const PARAM_API_TYPE: c_int = 1;
const PARAM_GL_INIT: c_int = 2;
const PARAM_GL_FBO: c_int = 3;
const PARAM_FLIP_Y: c_int = 4;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Str(String),
    Flag(bool),
    Int(i64),
    Double(f64),
}

#[derive(Debug)]
pub enum Event {
    Shutdown,
    /// A jump in the video: the frame before is no neighbour of the next.
    Seek,
    /// The file is open: its tracks are known and a subtitle can be added.
    FileLoaded,
    /// Playback (re)started: the first one is when the picture and sound decoders are up.
    Restart,
    Property(String, Value),
    /// The file ended: None at its end or when stopped, else why it couldn't play.
    Ended(Option<String>),
    Other,
}

/// The kinds a watched property is read as.
#[derive(Clone, Copy)]
pub enum Kind {
    Str,
    Flag,
    Int,
    Double,
}

struct Calls {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    set_option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    observe: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut RawEvent,
    set_wakeup: unsafe extern "C" fn(Handle, Option<Callback>, *mut c_void),
    destroy: unsafe extern "C" fn(Handle),
    free: unsafe extern "C" fn(*mut c_void),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    rc_create: unsafe extern "C" fn(*mut RenderCtx, Handle, *mut Param) -> c_int,
    rc_set_update: unsafe extern "C" fn(RenderCtx, Option<Callback>, *mut c_void),
    rc_update: unsafe extern "C" fn(RenderCtx) -> u64,
    rc_get_info: unsafe extern "C" fn(RenderCtx, Param) -> c_int,
    rc_render: unsafe extern "C" fn(RenderCtx, *mut Param) -> c_int,
    rc_swap: unsafe extern "C" fn(RenderCtx),
    rc_free: unsafe extern "C" fn(RenderCtx),
}

pub struct Mpv {
    calls: Calls,
    h: Handle,
    rc: RenderCtx,
    wakers: Vec<*mut Box<dyn Fn() + Send + Sync>>,
    /// Never unloaded: threads mpv's parts start can outlive mpv_terminate_destroy, and
    /// would run into unloaded code.
    _lib: std::mem::ManuallyDrop<Library>,
}

unsafe extern "C" fn trampoline(d: *mut c_void) {
    let f = unsafe { &*(d as *const Box<dyn Fn() + Send + Sync>) };
    f();
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

#[cfg(windows)]
const NAMES: [&str; 2] = ["libmpv-2.dll", "mpv-2.dll"];
#[cfg(target_os = "macos")]
const NAMES: [&str; 2] = ["libmpv.2.dylib", "libmpv.dylib"];
#[cfg(not(any(windows, target_os = "macos")))]
const NAMES: [&str; 3] = ["libmpv.so.2", "libmpv.so.1", "libmpv.so"];

/// mpv's library: the file `at` if given and there, else the system's.
fn open(at: Option<&Path>) -> Option<Library> {
    if let Some(p) = at.filter(|p| p.is_file()) {
        #[cfg(windows)]
        let lib = unsafe {
            use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WinLib};
            WinLib::load_with_flags(p, LOAD_WITH_ALTERED_SEARCH_PATH).map(Into::into)
        };
        #[cfg(not(windows))]
        let lib = unsafe { Library::new(p) };
        if let Ok(l) = lib {
            return Some(l);
        }
    }
    NAMES.iter().find_map(|n| unsafe { Library::new(n).ok() })
}

/// Whether mpv's library is here: the file `at`, or the system's.
pub fn available(at: Option<&Path>) -> bool {
    open(at).is_some()
}

impl Mpv {
    /// Opens libmpv (the file `at`, else the system's) and makes a player that has not
    /// started yet.
    pub fn new(at: Option<&Path>) -> Result<Mpv, String> {
        let lib = open(at).ok_or("mpv's library (libmpv) is not installed")?;
        fn f<T: Copy>(lib: &Library, name: &str) -> Result<T, String> {
            let n = format!("{name}\0");
            unsafe { lib.get::<T>(n.as_bytes()).map(|s| *s).map_err(|e| format!("{name}: {e}")) }
        }
        let calls = Calls {
            create: f(&lib, "mpv_create")?,
            initialize: f(&lib, "mpv_initialize")?,
            set_option: f(&lib, "mpv_set_option_string")?,
            command: f(&lib, "mpv_command")?,
            observe: f(&lib, "mpv_observe_property")?,
            get_property: f(&lib, "mpv_get_property")?,
            wait_event: f(&lib, "mpv_wait_event")?,
            set_wakeup: f(&lib, "mpv_set_wakeup_callback")?,
            destroy: f(&lib, "mpv_terminate_destroy")?,
            free: f(&lib, "mpv_free")?,
            error_string: f(&lib, "mpv_error_string")?,
            rc_create: f(&lib, "mpv_render_context_create")?,
            rc_set_update: f(&lib, "mpv_render_context_set_update_callback")?,
            rc_update: f(&lib, "mpv_render_context_update")?,
            rc_get_info: f(&lib, "mpv_render_context_get_info")?,
            rc_render: f(&lib, "mpv_render_context_render")?,
            rc_swap: f(&lib, "mpv_render_context_report_swap")?,
            rc_free: f(&lib, "mpv_render_context_free")?,
        };
        let h = unsafe { (calls.create)() };
        if h.is_null() {
            return Err("mpv would not start".into());
        }
        Ok(Mpv { calls, h, rc: std::ptr::null_mut(), wakers: vec![], _lib: std::mem::ManuallyDrop::new(lib) })
    }

    fn check(&self, r: c_int, what: &str) -> Result<(), String> {
        if r >= 0 {
            return Ok(());
        }
        let text = unsafe { CStr::from_ptr((self.calls.error_string)(r)) }.to_string_lossy().into_owned();
        Err(format!("mpv: {what}: {text}"))
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        self.check(unsafe { (self.calls.set_option)(self.h, n.as_ptr(), v.as_ptr()) }, &format!("--{name}={value}"))
    }

    pub fn initialize(&self) -> Result<(), String> {
        self.check(unsafe { (self.calls.initialize)(self.h) }, "starting")
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        self.check(unsafe { (self.calls.command)(self.h, ptrs.as_mut_ptr()) }, &args.join(" "))
    }

    pub fn observe(&self, name: &str, kind: Kind) {
        let n = cstr(name);
        unsafe { (self.calls.observe)(self.h, 0, n.as_ptr(), format_of(kind)) };
    }

    pub fn get_int(&self, name: &str) -> Option<i64> {
        let n = cstr(name);
        let mut v: i64 = 0;
        let r = unsafe { (self.calls.get_property)(self.h, n.as_ptr(), FORMAT_INT64, (&mut v as *mut i64).cast()) };
        (r >= 0).then_some(v)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        let mut v: *mut c_char = std::ptr::null_mut();
        let r = unsafe { (self.calls.get_property)(self.h, n.as_ptr(), FORMAT_STRING, (&mut v as *mut *mut c_char).cast()) };
        if r < 0 || v.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(v) }.to_string_lossy().into_owned();
        unsafe { (self.calls.free)(v.cast()) };
        Some(s)
    }

    /// Calls `f` from mpv's own thread whenever it has news; then call `next_event` until Other.
    pub fn on_wakeup(&mut self, f: impl Fn() + Send + Sync + 'static) {
        let b: *mut Box<dyn Fn() + Send + Sync> = Box::into_raw(Box::new(Box::new(f)));
        self.wakers.push(b);
        unsafe { (self.calls.set_wakeup)(self.h, Some(trampoline), b.cast()) };
    }

    /// The next waiting event, or None when there are no more for now.
    pub fn next_event(&self) -> Option<Event> {
        let e = unsafe { &*(self.calls.wait_event)(self.h, 0.0) };
        match e.id {
            0 => None,
            1 => Some(Event::Shutdown),
            7 => {
                #[repr(C)]
                struct EndFile {
                    reason: c_int,
                    error: c_int,
                }
                let end = unsafe { &*(e.data as *const EndFile) };
                // Reason 4 is an error; the others are the end, a stop, a quit or a redirect.
                Some(Event::Ended((end.reason == 4).then(|| unsafe { CStr::from_ptr((self.calls.error_string)(end.error)) }.to_string_lossy().into_owned())))
            }
            8 => Some(Event::FileLoaded),
            20 => Some(Event::Seek),
            21 => Some(Event::Restart),
            22 => {
                let p = unsafe { &*(e.data as *const RawProperty) };
                let name = unsafe { CStr::from_ptr(p.name) }.to_string_lossy().into_owned();
                let v = unsafe {
                    match p.format {
                        _ if p.data.is_null() => Value::None,
                        FORMAT_STRING => Value::Str(CStr::from_ptr(*(p.data as *const *const c_char)).to_string_lossy().into_owned()),
                        FORMAT_FLAG => Value::Flag(*(p.data as *const c_int) != 0),
                        FORMAT_INT64 => Value::Int(*(p.data as *const i64)),
                        FORMAT_DOUBLE => Value::Double(*(p.data as *const f64)),
                        _ => Value::None,
                    }
                };
                Some(Event::Property(name, v))
            }
            _ => Some(Event::Other),
        }
    }

    /// Lets mpv draw with the OpenGL context current on this thread. `wake` runs on mpv's
    /// thread when a new frame is due.
    pub fn start_drawing(&mut self, get_proc: GetProc, proc_ctx: *mut c_void, wake: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
        let api = cstr("opengl");
        let mut init = GlInit { get_proc_address: get_proc, ctx: proc_ctx };
        let mut params = [
            Param { kind: PARAM_API_TYPE, data: api.as_ptr() as *mut c_void },
            Param { kind: PARAM_GL_INIT, data: (&mut init as *mut GlInit).cast() },
            Param { kind: 0, data: std::ptr::null_mut() },
        ];
        let mut rc = std::ptr::null_mut();
        self.check(unsafe { (self.calls.rc_create)(&mut rc, self.h, params.as_mut_ptr()) }, "drawing with OpenGL")?;
        self.rc = rc;
        let b: *mut Box<dyn Fn() + Send + Sync> = Box::into_raw(Box::new(Box::new(wake)));
        self.wakers.push(b);
        unsafe { (self.calls.rc_set_update)(rc, Some(trampoline), b.cast()) };
        Ok(())
    }

    /// Whether a new frame is waiting to be drawn.
    pub fn frame_waiting(&self) -> bool {
        !self.rc.is_null() && unsafe { (self.calls.rc_update)(self.rc) } & 1 != 0
    }

    /// Whether the frame about to be drawn is a new picture, rather than the last one again
    /// (a redraw for the on-screen controls, or a repeat).
    pub fn next_is_new(&self) -> bool {
        #[repr(C)]
        struct Info {
            flags: u64,
            target_time: i64,
        }
        let mut info = Info { flags: 0, target_time: 0 };
        let p = Param { kind: 11, data: (&mut info as *mut Info).cast() };
        let r = unsafe { (self.calls.rc_get_info)(self.rc, p) };
        r >= 0 && info.flags & 1 != 0 && info.flags & 0b110 == 0
    }

    /// Draws the current frame into framebuffer `fbo`, `w` x `h`, bottom row first.
    /// Draws the frame into framebuffer `fbo`. `flip`: bottom row first, as a window
    /// shows it; without, the top row is first in memory, as pictures are read back.
    pub fn draw(&self, fbo: u32, w: i32, h: i32, flip: bool) -> Result<(), String> {
        let mut target = GlFbo { fbo: fbo as c_int, w, h, internal_format: 0 };
        let mut flip: c_int = flip as c_int;
        let mut params = [
            Param { kind: PARAM_GL_FBO, data: (&mut target as *mut GlFbo).cast() },
            Param { kind: PARAM_FLIP_Y, data: (&mut flip as *mut c_int).cast() },
            Param { kind: 0, data: std::ptr::null_mut() },
        ];
        self.check(unsafe { (self.calls.rc_render)(self.rc, params.as_mut_ptr()) }, "drawing")
    }

    pub fn swapped(&self) {
        if !self.rc.is_null() {
            unsafe { (self.calls.rc_swap)(self.rc) };
        }
    }

    /// Stops drawing; call with the OpenGL context still current.
    pub fn stop_drawing(&mut self) {
        if !self.rc.is_null() {
            unsafe { (self.calls.rc_free)(self.rc) };
            self.rc = std::ptr::null_mut();
        }
    }
}

fn format_of(kind: Kind) -> c_int {
    match kind {
        Kind::Str => FORMAT_STRING,
        Kind::Flag => FORMAT_FLAG,
        Kind::Int => FORMAT_INT64,
        Kind::Double => FORMAT_DOUBLE,
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.stop_drawing();
        unsafe {
            (self.calls.set_wakeup)(self.h, None, std::ptr::null_mut());
            (self.calls.destroy)(self.h);
            for w in self.wakers.drain(..) {
                drop(Box::from_raw(w));
            }
        }
        let _ = self.calls.free;
    }
}
