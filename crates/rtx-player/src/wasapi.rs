//! Audio queue, linear-interpolated speed/volume mixer, master clock, and native
//! Windows WASAPI shared-mode output (`48 kHz` stereo `f32`), with automatic silent
//! wall-clock fallback when no audio endpoint is present or the stream has no audio.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

pub const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: usize = 2;

struct PcmChunk {
    pts_ms: i64,
    samples: Vec<f32>,
    frame_offset: usize,
}

struct ClockState {
    chunks: VecDeque<PcmChunk>,
    queued_frames: usize,
    paused: bool,
    buffering: bool,
    volume: f32,
    speed: f32,
    has_audio: bool,
    wasapi_live: bool,
    // Wall-clock anchor when driving time manually (paused/no-audio/silent VM/pre-first-sample)
    anchor_pts_ms: f64,
    anchor_at: Instant,
    // Last audio sample PTS handed to WASAPI (minus hardware padding)
    audio_pts_ms: f64,
    audio_at: Instant,
    have_audio_pts: bool,
    src_frac: f64,
    prev_l: f32,
    prev_r: f32,
    cur_l: f32,
    cur_r: f32,
    have_prev_sample: bool,
}

impl ClockState {
    fn wall_clock_active(&self) -> bool {
        !self.has_audio || !self.wasapi_live || !self.have_audio_pts
    }

    fn current_ms(&mut self) -> i64 {
        let now = Instant::now();
        if self.paused || self.buffering {
            self.anchor_at = now;
            return self.anchor_pts_ms.round() as i64;
        }
        if self.wall_clock_active() {
            let elapsed_ms = now.duration_since(self.anchor_at).as_secs_f64() * 1000.0 * f64::from(self.speed);
            self.anchor_pts_ms += elapsed_ms;
            self.anchor_at = now;
            self.anchor_pts_ms.round() as i64
        } else {
            // Interpolate slightly between WASAPI callbacks (10ms chunks) for silky smooth frame pacing.
            let since_cb = now.duration_since(self.audio_at).as_secs_f64().min(0.05) * 1000.0 * f64::from(self.speed);
            let t = (self.audio_pts_ms + since_cb).round() as i64;
            self.anchor_pts_ms = t as f64;
            self.anchor_at = now;
            t
        }
    }

    fn pop_next_raw_frame(&mut self) -> Option<(f32, f32, i64)> {
        while let Some(front) = self.chunks.front_mut() {
            let total_frames = front.samples.len() / CHANNELS;
            if front.frame_offset < total_frames {
                let i = front.frame_offset * CHANNELS;
                let l = front.samples[i];
                let r = front.samples[i + 1];
                let pts = front.pts_ms + (front.frame_offset as i64 * 1000) / SAMPLE_RATE as i64;
                front.frame_offset += 1;
                self.queued_frames = self.queued_frames.saturating_sub(1);
                return Some((l, r, pts));
            }
            self.chunks.pop_front();
        }
        None
    }

    fn fallback_to_wall_clock(&mut self, speed: f64) {
        if self.have_audio_pts {
            let now = Instant::now();
            let since_cb = now.duration_since(self.audio_at).as_secs_f64().min(0.05) * 1000.0 * speed;
            self.anchor_pts_ms = self.audio_pts_ms + since_cb;
            self.anchor_at = now;
            self.have_audio_pts = false;
            self.have_prev_sample = false;
            self.src_frac = 0.0;
        }
    }

    /// Fill `out` (`frames` stereo `f32` samples) applying software speed and volume.
    fn fill_pcm(&mut self, out: &mut [f32], hw_padding_frames: u32) {
        let frames = out.len() / CHANNELS;
        if self.paused || self.buffering {
            out.fill(0.0);
            return;
        }
        let vol = self.volume.clamp(0.0, 1.0);
        let speed = f64::from(self.speed.clamp(0.25, 4.0));
        let mut last_pts = None;
        let mut underran = false;

        let mut i = 0usize;
        if !self.have_prev_sample {
            if let Some((l0, r0, pts0)) = self.pop_next_raw_frame() {
                if let Some((l1, r1, pts1)) = self.pop_next_raw_frame() {
                    self.prev_l = l0;
                    self.prev_r = r0;
                    self.cur_l = l1;
                    self.cur_r = r1;
                    self.src_frac = 0.0;
                    self.have_prev_sample = true;
                    last_pts = Some(pts1.max(pts0));
                } else {
                    if frames > 0 {
                        out[0] = l0 * vol;
                        out[1] = r0 * vol;
                        out[2..].fill(0.0);
                    }
                    let hw_lag_ms = (f64::from(hw_padding_frames) * 1000.0 / f64::from(SAMPLE_RATE)) * speed;
                    self.audio_pts_ms = pts0 as f64 - hw_lag_ms;
                    self.audio_at = Instant::now();
                    self.have_audio_pts = true;
                    self.fallback_to_wall_clock(speed);
                    return;
                }
            } else {
                out.fill(0.0);
                self.fallback_to_wall_clock(speed);
                return;
            }
        }

        while i < frames {
            while self.src_frac >= 1.0 {
                if let Some((nl, nr, pts)) = self.pop_next_raw_frame() {
                    self.prev_l = self.cur_l;
                    self.prev_r = self.cur_r;
                    self.cur_l = nl;
                    self.cur_r = nr;
                    self.src_frac -= 1.0;
                    last_pts = Some(pts);
                } else {
                    break;
                }
            }
            if self.src_frac >= 1.0 {
                // Underrun: silence the remainder cleanly.
                out[i * CHANNELS..].fill(0.0);
                underran = true;
                break;
            }
            let t = self.src_frac as f32;
            let l = (self.prev_l + (self.cur_l - self.prev_l) * t) * vol;
            let r = (self.prev_r + (self.cur_r - self.prev_r) * t) * vol;
            out[i * CHANNELS] = l;
            out[i * CHANNELS + 1] = r;
            self.src_frac += speed;
            i += 1;
        }

        if let Some(pts) = last_pts {
            let hw_lag_ms = (f64::from(hw_padding_frames) * 1000.0 / f64::from(SAMPLE_RATE)) * speed;
            self.audio_pts_ms = pts as f64 - hw_lag_ms;
            self.audio_at = Instant::now();
            self.have_audio_pts = true;
        }
        if underran && self.chunks.is_empty() {
            self.fallback_to_wall_clock(speed);
        }
    }
}

#[derive(Clone)]
pub struct AudioClock {
    state: Arc<Mutex<ClockState>>,
}

impl AudioClock {
    pub fn new(start_ms: i64, has_audio: bool, wasapi_live: bool) -> Self {
        let now = Instant::now();
        Self {
            state: Arc::new(Mutex::new(ClockState {
                chunks: VecDeque::new(),
                queued_frames: 0,
                paused: false,
                buffering: true,
                volume: 1.0,
                speed: 1.0,
                has_audio,
                wasapi_live,
                anchor_pts_ms: start_ms as f64,
                anchor_at: now,
                audio_pts_ms: start_ms as f64,
                audio_at: now,
                have_audio_pts: false,
                src_frac: 0.0,
                prev_l: 0.0,
                prev_r: 0.0,
                cur_l: 0.0,
                cur_r: 0.0,
                have_prev_sample: false,
            })),
        }
    }

    pub fn queued_ms(&self) -> i64 {
        let g = self.state.lock().unwrap();
        (g.queued_frames as i64 * 1000) / i64::from(SAMPLE_RATE)
    }

    pub fn push(&self, pts_ms: i64, samples: Vec<f32>) {
        let frames = samples.len() / CHANNELS;
        if frames == 0 {
            return;
        }
        let mut g = self.state.lock().unwrap();
        if g.have_prev_sample == false && !g.have_audio_pts {
            // Do not warp clock backward wildly if first audio PTS differs slightly from seek target
        }
        g.queued_frames += frames;
        g.chunks.push_back(PcmChunk { pts_ms, samples, frame_offset: 0 });
    }

    pub fn clear(&self, new_pts_ms: i64) {
        let mut g = self.state.lock().unwrap();
        g.chunks.clear();
        g.queued_frames = 0;
        g.anchor_pts_ms = new_pts_ms as f64;
        g.anchor_at = Instant::now();
        g.audio_pts_ms = new_pts_ms as f64;
        g.audio_at = Instant::now();
        g.have_audio_pts = false;
        g.have_prev_sample = false;
        g.src_frac = 0.0;
    }

    pub fn set_has_audio(&self, has_audio: bool) {
        let mut g = self.state.lock().unwrap();
        if g.has_audio != has_audio {
            let cur = g.current_ms();
            g.has_audio = has_audio;
            g.anchor_pts_ms = cur as f64;
            g.anchor_at = Instant::now();
            if !has_audio {
                g.chunks.clear();
                g.queued_frames = 0;
                g.have_audio_pts = false;
            }
        }
    }

    pub fn set_paused(&self, paused: bool) {
        let mut g = self.state.lock().unwrap();
        let _ = g.current_ms();
        g.paused = paused;
        g.anchor_at = Instant::now();
        g.audio_at = Instant::now();
    }

    pub fn set_buffering(&self, buffering: bool) {
        let mut g = self.state.lock().unwrap();
        let _ = g.current_ms();
        g.buffering = buffering;
        g.anchor_at = Instant::now();
        g.audio_at = Instant::now();
    }

    pub fn set_volume(&self, volume: f32) {
        self.state.lock().unwrap().volume = volume.clamp(0.0, 1.0);
    }

    pub fn set_speed(&self, speed: f32) {
        let mut g = self.state.lock().unwrap();
        let _ = g.current_ms();
        g.speed = speed.clamp(0.25, 4.0);
        g.anchor_at = Instant::now();
        g.audio_at = Instant::now();
    }

    pub fn set_wasapi_live(&self, live: bool) {
        let mut g = self.state.lock().unwrap();
        let cur = g.current_ms();
        g.wasapi_live = live;
        g.anchor_pts_ms = cur as f64;
        g.anchor_at = Instant::now();
    }

    pub fn clock_ms(&self) -> i64 {
        self.state.lock().unwrap().current_ms()
    }

    /// Snap the silent clock cleanly to a specific timestamp (for paused seeks or first frame).
    pub fn snap_ms(&self, pts_ms: i64) {
        let mut g = self.state.lock().unwrap();
        g.anchor_pts_ms = pts_ms as f64;
        g.anchor_at = Instant::now();
    }

    pub fn fill_pcm(&self, out: &mut [f32], hw_padding_frames: u32) {
        self.state.lock().unwrap().fill_pcm(out, hw_padding_frames);
    }
}

pub struct AudioOutput {
    clock: AudioClock,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AudioOutput {
    pub fn start(start_ms: i64, has_audio: bool) -> Self {
        let clock = AudioClock::new(start_ms, has_audio, false);
        let stop = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        let thread = {
            let clock_c = clock.clone();
            let stop_c = stop.clone();
            std::thread::Builder::new()
                .name("holo-wasapi".into())
                .spawn(move || win::run_wasapi(clock_c, stop_c))
                .ok()
        };
        #[cfg(not(windows))]
        let thread = None;
        Self { clock, stop, thread }
    }

    pub fn clock(&self) -> AudioClock {
        self.clock.clone()
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{AudioClock, CHANNELS, SAMPLE_RATE};
    use std::ffi::c_void;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WaveFormatExtensible {
        format: WaveFormatEx,
        w_valid_bits_per_sample: u16,
        dw_channel_mask: u32,
        sub_format: Guid,
    }

    const CLSID_MMDEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMMDEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA95664D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
        data1: 0xF294ACFC,
        data2: 0x3146,
        data3: 0x4483,
        data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
    };
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid {
        data1: 0x00000003,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 23;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_coinit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    #[inline]
    unsafe fn vtbl(obj: *mut c_void) -> *const *const c_void {
        unsafe { *(obj as *const *const *const c_void) }
    }

    unsafe fn release(obj: *mut c_void) {
        if !obj.is_null() {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(*vtbl(obj).add(2)) };
            unsafe { f(obj) };
        }
    }

    struct ComObj(*mut c_void);
    impl Drop for ComObj {
        fn drop(&mut self) {
            unsafe { release(self.0) };
        }
    }

    pub fn run_wasapi(clock: AudioClock, stop: Arc<AtomicBool>) {
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED) };
        let need_uninit = hr == 0 || hr == 1; // S_OK or S_FALSE
        if let Err(e) = wasapi_loop(&clock, &stop) {
            log::warn!("WASAPI unavailable ({e}); continuing with silent clock");
            clock.set_wasapi_live(false);
        }
        if need_uninit {
            unsafe { CoUninitialize() };
        }
    }

    fn wasapi_loop(clock: &AudioClock, stop: &AtomicBool) -> Result<(), String> {
        let mut enum_raw: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { CoCreateInstance(&CLSID_MMDEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMMDEVICE_ENUMERATOR, &mut enum_raw) };
        if hr < 0 || enum_raw.is_null() {
            return Err(format!("CoCreateInstance MMDeviceEnumerator 0x{hr:08X}"));
        }
        let enumerator = ComObj(enum_raw);

        // IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4)
        let mut dev_raw: *mut c_void = std::ptr::null_mut();
        let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(enumerator.0).add(4)) };
        let hr = unsafe { get_default(enumerator.0, E_RENDER, E_CONSOLE, &mut dev_raw) };
        if hr < 0 || dev_raw.is_null() {
            return Err(format!("GetDefaultAudioEndpoint 0x{hr:08X}"));
        }
        let device = ComObj(dev_raw);

        // IMMDevice::Activate (slot 3)
        let mut client_raw: *mut c_void = std::ptr::null_mut();
        let activate: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut c_void, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(device.0).add(3)) };
        let hr = unsafe { activate(device.0, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null_mut(), &mut client_raw) };
        if hr < 0 || client_raw.is_null() {
            return Err(format!("IMMDevice::Activate(IAudioClient) 0x{hr:08X}"));
        }
        let client = ComObj(client_raw);

        // Initialize IAudioClient (slot 3): 100 ms buffer in 100-ns units = 1_000_000.
        let init: unsafe extern "system" fn(*mut c_void, u32, u32, i64, i64, *const WaveFormatEx, *const c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(3)) };
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let wf = WaveFormatEx {
            w_format_tag: 3, // WAVE_FORMAT_IEEE_FLOAT
            n_channels: CHANNELS as u16,
            n_samples_per_sec: SAMPLE_RATE,
            n_avg_bytes_per_sec: SAMPLE_RATE * (CHANNELS as u32 * 4),
            n_block_align: (CHANNELS * 4) as u16,
            w_bits_per_sample: 32,
            cb_size: 0,
        };
        let mut hr = unsafe { init(client.0, AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &wf, std::ptr::null()) };
        if hr < 0 {
            let wf_ext = WaveFormatExtensible {
                format: WaveFormatEx {
                    w_format_tag: 0xFFFE, // WAVE_FORMAT_EXTENSIBLE
                    cb_size: 22,
                    ..wf
                },
                w_valid_bits_per_sample: 32,
                dw_channel_mask: 0x3, // SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT
                sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            };
            hr = unsafe {
                init(
                    client.0,
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    1_000_000,
                    0,
                    &wf_ext.format,
                    std::ptr::null(),
                )
            };
        }
        if hr < 0 {
            return Err(format!("IAudioClient::Initialize 0x{hr:08X}"));
        }

        let mut buf_frames: u32 = 0;
        let get_buf_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(4)) };
        let hr = unsafe { get_buf_size(client.0, &mut buf_frames) };
        if hr < 0 || buf_frames == 0 {
            return Err(format!("GetBufferSize 0x{hr:08X}"));
        }

        let mut render_raw: *mut c_void = std::ptr::null_mut();
        let get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(14)) };
        let hr = unsafe { get_service(client.0, &IID_IAUDIO_RENDER_CLIENT, &mut render_raw) };
        if hr < 0 || render_raw.is_null() {
            return Err(format!("GetService(IAudioRenderClient) 0x{hr:08X}"));
        }
        let render = ComObj(render_raw);

        let get_cur_pad: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(6)) };
        let start_fn: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(*vtbl(client.0).add(10)) };
        let stop_fn: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(*vtbl(client.0).add(11)) };
        let get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 =
            unsafe { std::mem::transmute(*vtbl(render.0).add(3)) };
        let release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(render.0).add(4)) };

        let hr = unsafe { start_fn(client.0) };
        if hr < 0 {
            return Err(format!("IAudioClient::Start 0x{hr:08X}"));
        }
        clock.set_wasapi_live(true);

        while !stop.load(Ordering::Acquire) {
            let mut pad: u32 = 0;
            let hr = unsafe { get_cur_pad(client.0, &mut pad) };
            if hr < 0 {
                let _ = unsafe { stop_fn(client.0) };
                return Err(format!("GetCurrentPadding 0x{hr:08X}"));
            }
            let avail = buf_frames.saturating_sub(pad);
            if avail > 0 {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let hr = unsafe { get_buffer(render.0, avail, &mut data_ptr) };
                if hr < 0 {
                    let _ = unsafe { stop_fn(client.0) };
                    return Err(format!("GetBuffer 0x{hr:08X}"));
                }
                if !data_ptr.is_null() {
                    let slice = unsafe { std::slice::from_raw_parts_mut(data_ptr as *mut f32, avail as usize * CHANNELS) };
                    clock.fill_pcm(slice, pad);
                }
                let hr = unsafe { release_buffer(render.0, avail, 0) };
                if hr < 0 {
                    let _ = unsafe { stop_fn(client.0) };
                    return Err(format!("ReleaseBuffer 0x{hr:08X}"));
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }

        let _ = unsafe { stop_fn(client.0) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_resamples_speed_and_applies_volume() {
        let clock = AudioClock::new(1000, true, true);
        // Push 4 stereo frames of linear ramp: (0,0), (1,-1), (2,-2), (3,-3)
        clock.push(1000, vec![0.0, 0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
        clock.set_buffering(false);
        clock.set_volume(0.5);
        clock.set_speed(2.0);
        let mut out = vec![0.0f32; 4]; // 2 output frames
        clock.fill_pcm(&mut out, 0);
        // Frame 0 uses sample 0 scaled by 0.5 -> (0.0, 0.0)
        // Frame 1 advances src_frac by 2.0 -> sample 2 scaled by 0.5 -> (1.0, -1.0)
        assert!((out[0] - 0.0).abs() < 1e-5);
        assert!((out[2] - 1.0).abs() < 1e-5);
        assert!((out[3] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn silent_clock_advances_when_not_paused_or_buffering() {
        let clock = AudioClock::new(500, false, false);
        assert_eq!(clock.clock_ms(), 500, "buffering holds clock");
        clock.set_buffering(false);
        clock.set_speed(2.0);
        std::thread::sleep(Duration::from_millis(30));
        let now = clock.clock_ms();
        assert!(now >= 530, "expected silent clock advance, got {now}");
    }

    #[test]
    fn clock_continues_advancing_on_audio_underrun() {
        let clock = AudioClock::new(1000, true, true);
        clock.push(1000, vec![0.1, 0.1, 0.2, 0.2]); // 2 frames
        clock.set_buffering(false);
        let mut out = vec![0.0f32; 8]; // 4 frames -> drains chunk and underruns
        clock.fill_pcm(&mut out, 0);
        // Second underrun callback when queue is empty must also stay live on wall clock
        clock.fill_pcm(&mut out, 0);
        let t0 = clock.clock_ms();
        std::thread::sleep(Duration::from_millis(30));
        let t1 = clock.clock_ms();
        assert!(t1 >= t0 + 15, "expected clock to advance across underrun: t0={t0}, t1={t1}");
    }
}
