//! EGL display, OpenGL ES 3.0 context, and window surface bound directly to
//! an Android `ANativeWindow*` (obtained from `SurfaceView`'s `Surface`).
//! The EGL context outlives the surface so glyph/emoji textures survive
//! keyboard hide/show cycles.

use std::ffi::{CString, c_void};

use khronos_egl as egl;
use ndk_sys::ANativeWindow;

type Egl = egl::Instance<egl::Static>;

pub struct GlSurface {
    egl: Egl,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    surface: Option<egl::Surface>,
    built_for: (i32, i32),
    /// The window the surface draws to, held so the refresh rate can be asked for.
    window: *mut ANativeWindow,
    gl: glow::Context,
}

impl GlSurface {
    /// # Safety
    /// `window` must be a valid non-null `ANativeWindow*` alive for the call.
    pub unsafe fn new(window: *mut ANativeWindow) -> Result<GlSurface, String> {
        let egl = egl::Instance::new(egl::Static);
        let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
            .ok_or("no EGL display")?;
        egl.initialize(display).map_err(|e| format!("eglInitialize: {e}"))?;

        let attrs = [
            egl::RED_SIZE, 8,
            egl::GREEN_SIZE, 8,
            egl::BLUE_SIZE, 8,
            egl::ALPHA_SIZE, 8,
            egl::DEPTH_SIZE, 0,
            egl::STENCIL_SIZE, 0,
            egl::RENDERABLE_TYPE, egl::OPENGL_ES3_BIT,
            egl::SURFACE_TYPE, egl::WINDOW_BIT,
            egl::NONE,
        ];
        let config = egl
            .choose_first_config(display, &attrs)
            .map_err(|e| format!("eglChooseConfig: {e}"))?
            .ok_or("no RGBA8888 ES3 config")?;
        let context = egl
            .create_context(display, config, None, &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE])
            .map_err(|e| format!("eglCreateContext: {e}"))?;

        let surface = unsafe { make_surface(&egl, display, config, context, window)? };
        let gl = unsafe { glow::Context::from_loader_function(|name| load_gl(&egl, name)) };
        let built_for = unsafe { (ndk_sys::ANativeWindow_getWidth(window), ndk_sys::ANativeWindow_getHeight(window)) };
        unsafe { ndk_sys::ANativeWindow_acquire(window) };
        let me = GlSurface { egl, display, config, context, surface: Some(surface), built_for, window, gl };
        log::info!("GlSurface: ready {}x{}", built_for.0, built_for.1);
        Ok(me)
    }

    /// # Safety
    /// `window` must be a valid non-null `ANativeWindow*`.
    pub unsafe fn resume(&mut self, window: *mut ANativeWindow) -> Result<(), String> {
        self.suspend();
        self.surface = Some(unsafe { make_surface(&self.egl, self.display, self.config, self.context, window)? });
        self.built_for = unsafe { (ndk_sys::ANativeWindow_getWidth(window), ndk_sys::ANativeWindow_getHeight(window)) };
        unsafe { ndk_sys::ANativeWindow_acquire(window) };
        self.window = window;
        log::info!("GlSurface: resumed {}x{}", self.built_for.0, self.built_for.1);
        Ok(())
    }

    pub fn suspend(&mut self) {
        if let Some(surface) = self.surface.take() {
            let _ = self.egl.make_current(self.display, None, None, None);
            let _ = self.egl.destroy_surface(self.display, surface);
        }
        if !self.window.is_null() {
            unsafe { ndk_sys::ANativeWindow_release(self.window) };
            self.window = std::ptr::null_mut();
        }
    }

    /// Asks the screen to refresh `fps` times a second while this window shows
    /// video, or 0 to leave it to the system. Does nothing before Android 11.
    pub fn set_frame_rate(&self, fps: f32) -> bool {
        // 1: the video has a fixed rate, so a whole multiple of it suits best.
        self.set_frame_rate_with(fps, 1)
    }

    /// As `set_frame_rate` with Android's compatibility value: 0 is "the app's own pace, as close to
    /// this as the screen goes" (what the pages and lists ask for: the top rate), 1 is a fixed
    /// source (a video).
    pub fn set_frame_rate_with(&self, fps: f32, compatibility: i8) -> bool {
        type SetFrameRate = unsafe extern "C" fn(*mut ANativeWindow, f32, i8) -> i32;
        static FUNC: std::sync::OnceLock<Option<SetFrameRate>> = std::sync::OnceLock::new();
        let f = *FUNC.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libnativewindow.so".as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let sym = libc::dlsym(lib, c"ANativeWindow_setFrameRate".as_ptr());
            (!sym.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRate>(sym))
        });
        match f {
            Some(f) if !self.window.is_null() => unsafe { f(self.window, fps, compatibility) == 0 },
            _ => false,
        }
    }

    /// # Safety
    /// `window` must be a valid non-null `ANativeWindow*`.
    pub unsafe fn outgrown(&self, window: *mut ANativeWindow) -> bool {
        let cur = unsafe { (ndk_sys::ANativeWindow_getWidth(window), ndk_sys::ANativeWindow_getHeight(window)) };
        self.surface.is_some() && cur != self.built_for
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    pub fn gl(&self) -> &glow::Context {
        &self.gl
    }

    pub fn size(&self) -> (i32, i32) {
        let Some(surface) = self.surface else { return (0, 0) };
        let w = self.egl.query_surface(self.display, surface, egl::WIDTH).unwrap_or(0);
        let h = self.egl.query_surface(self.display, surface, egl::HEIGHT).unwrap_or(0);
        (w, h)
    }

    pub fn swap(&self) -> Result<(), String> {
        let surface = self.surface.ok_or("no surface")?;
        self.egl.swap_buffers(self.display, surface).map_err(|e| format!("eglSwapBuffers: {e}"))
    }
}

impl Drop for GlSurface {
    fn drop(&mut self) {
        self.suspend();
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.terminate(self.display);
    }
}

unsafe fn make_surface(
    egl: &Egl,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    window: *mut ANativeWindow,
) -> Result<egl::Surface, String> {
    let surface = unsafe {
        egl.create_window_surface(display, config, window as egl::NativeWindowType, None)
    }
    .map_err(|e| format!("eglCreateWindowSurface: {e}"))?;
    egl.make_current(display, Some(surface), Some(surface), Some(context))
        .map_err(|e| format!("eglMakeCurrent: {e}"))?;
    Ok(surface)
}

fn load_gl(egl: &Egl, name: &str) -> *const c_void {
    static LIB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let lib = *LIB.get_or_init(|| unsafe {
        libc::dlopen(c"libGLESv3.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) as usize
    });
    let cname = CString::new(name).unwrap();
    if lib != 0 {
        let p = unsafe { libc::dlsym(lib as *mut c_void, cname.as_ptr()) };
        if !p.is_null() {
            return p;
        }
    }
    egl.get_proc_address(name).map_or(std::ptr::null(), |p| p as *const c_void)
}
