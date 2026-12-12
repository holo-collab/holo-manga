//! Zero-copy D3D11 texture → OpenGL 2D texture interop via `WGL_NV_DX_interop2`.
//! Used on Windows when the driver supports sharing `ID3D11Texture2D` surfaces with
//! the WGL context; automatically falls back to `d3d11va-copy` + PBO upload on failure.

#![cfg_attr(not(windows), allow(dead_code))]

use crate::engine::VideoDisplay;
use glow::HasContext;
use std::ffi::c_void;

#[cfg(windows)]
const WGL_ACCESS_READ_ONLY_NV: u32 = 0x0000;

#[cfg(windows)]
#[derive(Clone, Copy)]
pub struct WglDxProcs {
    open_device: unsafe extern "system" fn(*mut c_void) -> *mut c_void,
    close_device: unsafe extern "system" fn(*mut c_void) -> i32,
    register_object: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32) -> *mut c_void,
    unregister_object: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    lock_objects: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32,
    unlock_objects: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32,
}

#[cfg(not(windows))]
#[derive(Clone, Copy)]
pub struct WglDxProcs;

impl WglDxProcs {
    #[cfg(windows)]
    pub fn probe(display: &VideoDisplay) -> Option<Self> {
        use glutin::prelude::GlDisplay as _;
        if std::env::var("HOLO_HWDEC_INTEROP").as_deref() == Ok("0") {
            return None;
        }
        unsafe fn sym(display: &VideoDisplay, name: &std::ffi::CStr) -> Option<*const c_void> {
            let p = display.get_proc_address(name);
            (!p.is_null()).then_some(p)
        }
        unsafe {
            Some(Self {
                open_device: std::mem::transmute(sym(display, c"wglDXOpenDeviceNV")?),
                close_device: std::mem::transmute(sym(display, c"wglDXCloseDeviceNV")?),
                register_object: std::mem::transmute(sym(display, c"wglDXRegisterObjectNV")?),
                unregister_object: std::mem::transmute(sym(display, c"wglDXUnregisterObjectNV")?),
                lock_objects: std::mem::transmute(sym(display, c"wglDXLockObjectsNV")?),
                unlock_objects: std::mem::transmute(sym(display, c"wglDXUnlockObjectsNV")?),
            })
        }
    }

    #[cfg(not(windows))]
    pub fn probe(_display: &VideoDisplay) -> Option<Self> {
        None
    }
}

pub struct WglDxInterop {
    procs: WglDxProcs,
    gl_tex: glow::Texture,
    dx_dev_handle: *mut c_void,
    dx_obj_handle: *mut c_void,
    d3d_dev: *mut c_void,
    d3d_tex: *mut c_void,
    size: (u32, u32),
}

impl WglDxInterop {
    pub fn new(gl: &glow::Context, procs: WglDxProcs) -> Result<Self, String> {
        let gl_tex = unsafe { gl.create_texture()? };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(gl_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        Ok(Self {
            procs,
            gl_tex,
            dx_dev_handle: std::ptr::null_mut(),
            dx_obj_handle: std::ptr::null_mut(),
            d3d_dev: std::ptr::null_mut(),
            d3d_tex: std::ptr::null_mut(),
            size: (0, 0),
        })
    }

    /// Unregister the shared texture before the D3D11 blitter reallocates its texture at a new size.
    #[cfg(windows)]
    pub fn prepare_for_size(&mut self, w: u32, h: u32) {
        if self.size != (w, h) && !self.dx_obj_handle.is_null() {
            if !self.dx_dev_handle.is_null() {
                unsafe { (self.procs.unregister_object)(self.dx_dev_handle, self.dx_obj_handle) };
            }
            self.dx_obj_handle = std::ptr::null_mut();
            self.d3d_tex = std::ptr::null_mut();
            self.size = (0, 0);
        }
    }

    #[cfg(not(windows))]
    pub fn prepare_for_size(&mut self, _w: u32, _h: u32) {}

    #[cfg(windows)]
    pub fn with_locked_texture<F>(
        &mut self,
        _gl: &glow::Context,
        d3d_dev: *mut c_void,
        d3d_tex: *mut c_void,
        w: u32,
        h: u32,
        draw: F,
    ) -> Result<(), String>
    where
        F: FnOnce(glow::Texture),
    {
        if d3d_dev.is_null() || d3d_tex.is_null() || w == 0 || h == 0 {
            return Err("invalid D3D11 interop handle".into());
        }
        if self.d3d_dev != d3d_dev {
            self.release_handles();
            let hdev = unsafe { (self.procs.open_device)(d3d_dev) };
            if hdev.is_null() {
                return Err("wglDXOpenDeviceNV failed (GPU mismatch or unsupported driver)".into());
            }
            self.dx_dev_handle = hdev;
            self.d3d_dev = d3d_dev;
        }
        if self.d3d_tex != d3d_tex || self.size != (w, h) || self.dx_obj_handle.is_null() {
            if !self.dx_obj_handle.is_null() {
                unsafe { (self.procs.unregister_object)(self.dx_dev_handle, self.dx_obj_handle) };
                self.dx_obj_handle = std::ptr::null_mut();
            }
            let hobj = unsafe {
                (self.procs.register_object)(
                    self.dx_dev_handle,
                    d3d_tex,
                    self.gl_tex.0.get(),
                    glow::TEXTURE_2D,
                    WGL_ACCESS_READ_ONLY_NV,
                )
            };
            if hobj.is_null() {
                return Err("wglDXRegisterObjectNV failed".into());
            }
            self.dx_obj_handle = hobj;
            self.d3d_tex = d3d_tex;
            self.size = (w, h);
        }

        let mut obj = self.dx_obj_handle;
        let locked = unsafe { (self.procs.lock_objects)(self.dx_dev_handle, 1, &mut obj) };
        if locked == 0 {
            return Err("wglDXLockObjectsNV failed".into());
        }
        draw(self.gl_tex);
        unsafe { (self.procs.unlock_objects)(self.dx_dev_handle, 1, &mut obj) };
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn with_locked_texture<F>(
        &mut self,
        _gl: &glow::Context,
        _d3d_dev: *mut c_void,
        _d3d_tex: *mut c_void,
        _w: u32,
        _h: u32,
        _draw: F,
    ) -> Result<(), String>
    where
        F: FnOnce(glow::Texture),
    {
        Err("WGL_NV_DX_interop2 requires Windows".into())
    }

    #[cfg(windows)]
    fn release_handles(&mut self) {
        if !self.dx_obj_handle.is_null() && !self.dx_dev_handle.is_null() {
            unsafe { (self.procs.unregister_object)(self.dx_dev_handle, self.dx_obj_handle) };
        }
        self.dx_obj_handle = std::ptr::null_mut();
        self.d3d_tex = std::ptr::null_mut();
        self.size = (0, 0);
        if !self.dx_dev_handle.is_null() {
            unsafe { (self.procs.close_device)(self.dx_dev_handle) };
            self.dx_dev_handle = std::ptr::null_mut();
        }
        self.d3d_dev = std::ptr::null_mut();
    }

    #[cfg(not(windows))]
    fn release_handles(&mut self) {
        self.dx_obj_handle = std::ptr::null_mut();
        self.dx_dev_handle = std::ptr::null_mut();
        self.d3d_tex = std::ptr::null_mut();
        self.d3d_dev = std::ptr::null_mut();
        self.size = (0, 0);
    }

    pub fn delete(mut self, gl: &glow::Context) {
        self.release_handles();
        unsafe { gl.delete_texture(self.gl_tex) };
    }
}
