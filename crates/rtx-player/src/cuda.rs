//! The few CUDA driver calls the player needs, from the NVIDIA driver's libcuda.so.1.

// The raw pointers here are the driver's handles, passed back to it, never read.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use libloading::Library;
use std::ffi::c_void;

pub type CuResult = i32;
pub type DevPtr = u64;
/// A texture the card shares between OpenGL and CUDA.
pub type Resource = *mut c_void;
/// The memory behind a shared texture while CUDA holds it.
pub type Array = *mut c_void;

const MEM_DEVICE: i32 = 2;
const MEM_ARRAY: i32 = 3;
const GL_TEXTURE_2D: u32 = 0x0DE1;

#[repr(C)]
#[derive(Default)]
struct Copy2D {
    src_x_bytes: usize,
    src_y: usize,
    src_kind: i32,
    src_host: usize,
    src_device: DevPtr,
    src_array: usize,
    src_pitch: usize,
    dst_x_bytes: usize,
    dst_y: usize,
    dst_kind: i32,
    dst_host: usize,
    dst_device: DevPtr,
    dst_array: usize,
    dst_pitch: usize,
    width_bytes: usize,
    height: usize,
}

type Fn0 = unsafe extern "C" fn() -> CuResult;

pub struct Cuda {
    _lib: Library,
    pub ctx: *mut c_void,
    mem_alloc: unsafe extern "C" fn(*mut DevPtr, usize) -> CuResult,
    mem_free: unsafe extern "C" fn(DevPtr) -> CuResult,
    htod: unsafe extern "C" fn(DevPtr, *const c_void, usize) -> CuResult,
    dtoh: unsafe extern "C" fn(*mut c_void, DevPtr, usize) -> CuResult,
    sync: Fn0,
    dtod: unsafe extern "C" fn(DevPtr, DevPtr, usize) -> CuResult,
    gl_register: unsafe extern "C" fn(*mut Resource, u32, u32, u32) -> CuResult,
    unregister: unsafe extern "C" fn(Resource) -> CuResult,
    map: unsafe extern "C" fn(u32, *mut Resource, *mut c_void) -> CuResult,
    unmap: unsafe extern "C" fn(u32, *mut Resource, *mut c_void) -> CuResult,
    mapped_array: unsafe extern "C" fn(*mut Array, Resource, u32, u32) -> CuResult,
    copy_2d: unsafe extern "C" fn(*const Copy2D) -> CuResult,
}

unsafe impl Send for Cuda {}

fn check(r: CuResult, what: &str) -> Result<(), String> {
    if r == 0 { Ok(()) } else { Err(format!("CUDA {what} failed ({r})")) }
}

unsafe fn sym<T: Copy>(lib: &Library, name: &str) -> Result<T, String> {
    let n = format!("{name}\0");
    unsafe { lib.get::<T>(n.as_bytes()).map(|s| *s).map_err(|e| format!("{name}: {e}")) }
}

impl Cuda {
    /// The first card's main context, made current on this thread.
    pub fn new() -> Result<Cuda, String> {
        unsafe {
            let lib = Library::new(if cfg!(windows) { "nvcuda.dll" } else { "libcuda.so.1" }).map_err(|e| format!("no NVIDIA driver: {e}"))?;
            let init: unsafe extern "C" fn(u32) -> CuResult = sym(&lib, "cuInit")?;
            let device_get: unsafe extern "C" fn(*mut i32, i32) -> CuResult = sym(&lib, "cuDeviceGet")?;
            let retain: unsafe extern "C" fn(*mut *mut c_void, i32) -> CuResult = sym(&lib, "cuDevicePrimaryCtxRetain")?;
            let set_current: unsafe extern "C" fn(*mut c_void) -> CuResult = sym(&lib, "cuCtxSetCurrent")?;
            check(init(0), "start")?;
            let mut dev = 0;
            check(device_get(&mut dev, 0), "find the card")?;
            let mut ctx = std::ptr::null_mut();
            check(retain(&mut ctx, dev), "open the card")?;
            check(set_current(ctx), "use the card")?;
            Ok(Cuda {
                ctx,
                mem_alloc: sym(&lib, "cuMemAlloc_v2")?,
                mem_free: sym(&lib, "cuMemFree_v2")?,
                htod: sym(&lib, "cuMemcpyHtoD_v2")?,
                dtoh: sym(&lib, "cuMemcpyDtoH_v2")?,
                sync: sym(&lib, "cuCtxSynchronize")?,
                dtod: sym(&lib, "cuMemcpyDtoD_v2")?,
                gl_register: sym(&lib, "cuGraphicsGLRegisterImage")?,
                unregister: sym(&lib, "cuGraphicsUnregisterResource")?,
                map: sym(&lib, "cuGraphicsMapResources")?,
                unmap: sym(&lib, "cuGraphicsUnmapResources")?,
                mapped_array: sym(&lib, "cuGraphicsSubResourceGetMappedArray")?,
                copy_2d: sym(&lib, "cuMemcpy2D_v2")?,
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
    /// Copies between two places in card memory.
    pub fn copy(&self, to: DevPtr, from: DevPtr, bytes: usize) -> Result<(), String> {
        check(unsafe { (self.dtod)(to, from, bytes) }, "copy")
    }
    pub fn synchronize(&self) -> Result<(), String> {
        check(unsafe { (self.sync)() }, "wait")
    }

    /// Shares an RGBA8 OpenGL texture with CUDA. `write_only`: CUDA only writes it, whole.
    pub fn register_texture(&self, texture: u32, write_only: bool) -> Result<Resource, String> {
        let mut r = std::ptr::null_mut();
        check(unsafe { (self.gl_register)(&mut r, texture, GL_TEXTURE_2D, if write_only { 2 } else { 0 }) }, "share a texture")?;
        Ok(r)
    }
    pub fn unregister(&self, r: Resource) {
        unsafe { (self.unregister)(r) };
    }
    /// Hands the textures to CUDA until `unmap`; OpenGL's drawing into them is finished first.
    pub fn map(&self, rs: &mut [Resource]) -> Result<(), String> {
        check(unsafe { (self.map)(rs.len() as u32, rs.as_mut_ptr(), std::ptr::null_mut()) }, "take a texture")
    }
    pub fn unmap(&self, rs: &mut [Resource]) -> Result<(), String> {
        check(unsafe { (self.unmap)(rs.len() as u32, rs.as_mut_ptr(), std::ptr::null_mut()) }, "give back a texture")
    }
    pub fn array(&self, r: Resource) -> Result<Array, String> {
        let mut a = std::ptr::null_mut();
        check(unsafe { (self.mapped_array)(&mut a, r, 0, 0) }, "reach a texture")?;
        Ok(a)
    }
    /// Copies a mapped texture's rows into plain card memory with rows `pitch` bytes apart.
    pub fn texture_to_memory(&self, from: Array, to: DevPtr, pitch: usize, row_bytes: usize, rows: usize) -> Result<(), String> {
        let c = Copy2D {
            src_kind: MEM_ARRAY,
            src_array: from as usize,
            dst_kind: MEM_DEVICE,
            dst_device: to,
            dst_pitch: pitch,
            width_bytes: row_bytes,
            height: rows,
            ..Default::default()
        };
        check(unsafe { (self.copy_2d)(&c) }, "copy from a texture")
    }
    pub fn memory_to_texture(&self, from: DevPtr, pitch: usize, to: Array, row_bytes: usize, rows: usize) -> Result<(), String> {
        let c = Copy2D {
            src_kind: MEM_DEVICE,
            src_device: from,
            src_pitch: pitch,
            dst_kind: MEM_ARRAY,
            dst_array: to as usize,
            width_bytes: row_bytes,
            height: rows,
            ..Default::default()
        };
        check(unsafe { (self.copy_2d)(&c) }, "copy into a texture")
    }
}
