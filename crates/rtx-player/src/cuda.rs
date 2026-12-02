//! The few CUDA driver calls the player needs, from the NVIDIA driver's libcuda.so.1.

use libloading::{Library, Symbol};
use std::ffi::c_void;

pub type CuResult = i32;
pub type DevPtr = u64;

pub struct Cuda {
    _lib: Library,
    pub ctx: *mut c_void,
    mem_alloc: unsafe extern "C" fn(*mut DevPtr, usize) -> CuResult,
    mem_free: unsafe extern "C" fn(DevPtr) -> CuResult,
    htod: unsafe extern "C" fn(DevPtr, *const c_void, usize) -> CuResult,
    dtoh: unsafe extern "C" fn(*mut c_void, DevPtr, usize) -> CuResult,
    sync: unsafe extern "C" fn() -> CuResult,
}

unsafe impl Send for Cuda {}

fn check(r: CuResult, what: &str) -> Result<(), String> {
    if r == 0 { Ok(()) } else { Err(format!("CUDA {what} failed ({r})")) }
}

impl Cuda {
    /// The first card's main context, made current on this thread.
    pub fn new() -> Result<Cuda, String> {
        unsafe {
            let lib = Library::new("libcuda.so.1").map_err(|e| format!("no NVIDIA driver: {e}"))?;
            let f = |name: &[u8]| -> Result<*const c_void, String> {
                let s: Symbol<*const c_void> = lib.get(name).map_err(|e| e.to_string())?;
                Ok(*s)
            };
            let init: unsafe extern "C" fn(u32) -> CuResult = std::mem::transmute(f(b"cuInit\0")?);
            let device_get: unsafe extern "C" fn(*mut i32, i32) -> CuResult = std::mem::transmute(f(b"cuDeviceGet\0")?);
            let retain: unsafe extern "C" fn(*mut *mut c_void, i32) -> CuResult = std::mem::transmute(f(b"cuDevicePrimaryCtxRetain\0")?);
            let set_current: unsafe extern "C" fn(*mut c_void) -> CuResult = std::mem::transmute(f(b"cuCtxSetCurrent\0")?);
            check(init(0), "start")?;
            let mut dev = 0;
            check(device_get(&mut dev, 0), "find the card")?;
            let mut ctx = std::ptr::null_mut();
            check(retain(&mut ctx, dev), "open the card")?;
            check(set_current(ctx), "use the card")?;
            Ok(Cuda {
                ctx,
                mem_alloc: std::mem::transmute(f(b"cuMemAlloc_v2\0")?),
                mem_free: std::mem::transmute(f(b"cuMemFree_v2\0")?),
                htod: std::mem::transmute(f(b"cuMemcpyHtoD_v2\0")?),
                dtoh: std::mem::transmute(f(b"cuMemcpyDtoH_v2\0")?),
                sync: std::mem::transmute(f(b"cuCtxSynchronize\0")?),
                _lib: lib,
            })
        }
    }

    pub fn alloc(&self, bytes: usize) -> Result<DevPtr, String> {
        let mut p = 0;
        check(unsafe { (self.mem_alloc)(&mut p, bytes) }, "allocate")?;
        Ok(p)
    }
    pub fn free(&self, p: DevPtr) {
        unsafe { (self.mem_free)(p) };
    }
    pub fn upload(&self, to: DevPtr, from: &[u8]) -> Result<(), String> {
        check(unsafe { (self.htod)(to, from.as_ptr().cast(), from.len()) }, "upload")
    }
    pub fn download(&self, to: &mut [u8], from: DevPtr) -> Result<(), String> {
        check(unsafe { (self.dtoh)(to.as_mut_ptr().cast(), from, to.len()) }, "download")
    }
    pub fn synchronize(&self) -> Result<(), String> {
        check(unsafe { (self.sync)() }, "wait")
    }
}
