//! NVIDIA's Video Effects libraries (RTX Video Super Resolution and TrueHDR), opened from the
//! folder the add-on downloaded them to. Declarations follow NVIDIA's MIT-licensed headers
//! (nvVideoEffects.h, nvCVImage.h in NVIDIA-Maxine/MAXINE-VFX-SDK).

use libloading::os::unix::{Library, RTLD_GLOBAL, RTLD_NOW};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;

pub const NVCV_RGBA: i32 = 6;
pub const NVCV_RGB: i32 = 4;
pub const NVCV_U8: i32 = 1;
pub const NVCV_U32: i32 = 5;
pub const NVCV_F32: i32 = 7;
pub const NVCV_CHUNKY: u32 = 0;
pub const NVCV_PLANAR: u32 = 1;
pub const NVCV_CUDA: u32 = 1;

/// NVIDIA's image descriptor.
#[repr(C)]
pub struct NvCVImage {
    pub width: u32,
    pub height: u32,
    pub pitch: i32,
    pub pixel_format: i32,
    pub component_type: i32,
    pub pixel_bytes: u8,
    pub component_bytes: u8,
    pub num_components: u8,
    pub planar: u8,
    pub gpu_mem: u8,
    pub colorspace: u8,
    pub reserved: [u8; 2],
    pub pixels: *mut c_void,
    pub delete_ptr: *mut c_void,
    pub delete_proc: Option<unsafe extern "C" fn(*mut c_void)>,
    pub buffer_bytes: u64,
}

impl Default for NvCVImage {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

type Handle = *mut c_void;

/// The libraries, in the order NVIDIA's own loader opens them (each needs the ones before).
const LIBS: [&str; 18] = [
    "libnppc.so.12", "libnppial.so.12", "libnppicc.so.12", "libnppidei.so.12", "libnppif.so.12", "libnppig.so.12",
    "libnppim.so.12", "libnppist.so.12", "libnppitc.so.12", "libcudnn.so.9", "libNVCVImage.so", "libnvngxruntime.so",
    "libVideoFXLocal.so", "libVideoFX.so", "libnvVFXVideoSuperRes.so", "libnvidia-ngx-vsr.so.1.8.3",
    "libnvVFXTrueHDR.so", "libnvidia-ngx-truehdr.so.1.2.3",
];

pub struct Vfx {
    _libs: Vec<Library>,
    create: unsafe extern "C" fn(*const c_char, *mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle),
    set_u32: unsafe extern "C" fn(Handle, *const c_char, u32) -> i32,
    set_f32: unsafe extern "C" fn(Handle, *const c_char, f32) -> i32,
    set_image: unsafe extern "C" fn(Handle, *const c_char, *mut NvCVImage) -> i32,
    set_stream: unsafe extern "C" fn(Handle, *const c_char, *mut c_void) -> i32,
    load: unsafe extern "C" fn(Handle) -> i32,
    run: unsafe extern "C" fn(Handle, i32) -> i32,
    image_init: unsafe extern "C" fn(*mut NvCVImage, u32, u32, i32, *mut c_void, i32, i32, u32, u32) -> i32,
    error_text: unsafe extern "C" fn(i32) -> *const c_char,
}

unsafe impl Send for Vfx {}

impl Vfx {
    /// Opens the libraries in `dir` (the package's nvvfx/libs folder).
    pub fn open(dir: &Path) -> Result<Vfx, String> {
        let mut libs = vec![];
        for name in LIBS {
            let lib = unsafe { Library::open(Some(dir.join(name)), RTLD_NOW | RTLD_GLOBAL) }.map_err(|e| format!("{name}: {e}"))?;
            libs.push(lib);
        }
        let find = |lib: &Library, name: &str| -> Result<*const c_void, String> {
            let n = CString::new(name).unwrap();
            unsafe { lib.get::<*const c_void>(n.as_bytes_with_nul()).map(|s| *s).map_err(|e| format!("{name}: {e}")) }
        };
        let fx = &libs[13];
        let im = &libs[10];
        unsafe {
            Ok(Vfx {
                create: std::mem::transmute(find(fx, "NvVFX_CreateEffect")?),
                destroy: std::mem::transmute(find(fx, "NvVFX_DestroyEffect")?),
                set_u32: std::mem::transmute(find(fx, "NvVFX_SetU32")?),
                set_f32: std::mem::transmute(find(fx, "NvVFX_SetF32")?),
                set_image: std::mem::transmute(find(fx, "NvVFX_SetImage")?),
                set_stream: std::mem::transmute(find(fx, "NvVFX_SetCudaStream")?),
                load: std::mem::transmute(find(fx, "NvVFX_Load")?),
                run: std::mem::transmute(find(fx, "NvVFX_Run")?),
                image_init: std::mem::transmute(find(im, "NvCVImage_Init")?),
                error_text: std::mem::transmute(find(im, "NvCV_GetErrorStringFromCode")?),
                _libs: libs,
            })
        }
    }

    fn check(&self, r: i32, what: &str) -> Result<(), String> {
        if r == 0 {
            return Ok(());
        }
        let text = unsafe { CStr::from_ptr((self.error_text)(r)) }.to_string_lossy().into_owned();
        Err(format!("{what}: {text} ({r})"))
    }

    /// Describes CUDA memory as an image.
    #[allow(clippy::too_many_arguments)]
    pub fn image(&self, w: u32, h: u32, pitch: i32, pixels: u64, format: i32, kind: i32, layout: u32) -> Result<NvCVImage, String> {
        let mut im = NvCVImage::default();
        self.check(unsafe { (self.image_init)(&mut im, w, h, pitch, pixels as *mut c_void, format, kind, layout, NVCV_CUDA) }, "describing an image")?;
        Ok(im)
    }
}

/// One effect: "VideoSuperRes" or "TrueHDR".
pub struct Effect<'a> {
    vfx: &'a Vfx,
    h: Handle,
}

impl<'a> Effect<'a> {
    pub fn new(vfx: &'a Vfx, selector: &str) -> Result<Effect<'a>, String> {
        let mut h = std::ptr::null_mut();
        let s = CString::new(selector).unwrap();
        vfx.check(unsafe { (vfx.create)(s.as_ptr(), &mut h) }, selector)?;
        Ok(Effect { vfx, h })
    }
    pub fn set_u32(&self, name: &str, v: u32) -> Result<(), String> {
        let s = CString::new(name).unwrap();
        self.vfx.check(unsafe { (self.vfx.set_u32)(self.h, s.as_ptr(), v) }, name)
    }
    pub fn set_f32(&self, name: &str, v: f32) -> Result<(), String> {
        let s = CString::new(name).unwrap();
        self.vfx.check(unsafe { (self.vfx.set_f32)(self.h, s.as_ptr(), v) }, name)
    }
    pub fn set_image(&self, name: &str, im: &mut NvCVImage) -> Result<(), String> {
        let s = CString::new(name).unwrap();
        self.vfx.check(unsafe { (self.vfx.set_image)(self.h, s.as_ptr(), im) }, name)
    }
    pub fn set_stream(&self, stream: *mut c_void) -> Result<(), String> {
        let s = CString::new("CudaStream").unwrap();
        self.vfx.check(unsafe { (self.vfx.set_stream)(self.h, s.as_ptr(), stream) }, "CudaStream")
    }
    pub fn load(&self) -> Result<(), String> {
        self.vfx.check(unsafe { (self.vfx.load)(self.h) }, "load")
    }
    pub fn run(&self) -> Result<(), String> {
        self.vfx.check(unsafe { (self.vfx.run)(self.h, 0) }, "run")
    }
}

impl Drop for Effect<'_> {
    fn drop(&mut self) {
        unsafe { (self.vfx.destroy)(self.h) };
    }
}
