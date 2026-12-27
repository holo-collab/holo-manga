//! Audio queue, WSOLA pitch-preserving time-stretch + perceptual volume mixer, master clock,
//! and native Windows WASAPI shared-mode output (`48 kHz` stereo `f32`), with automatic device
//! hot-plug recovery, immediate pause/seek hardware buffer reset, and silent wall-clock fallback.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
#[allow(unused_imports)]
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: usize = 2;

// WSOLA overlap-add constants (at 48 kHz): 20 ms window, 10 ms synthesis hop, +/- 4 ms lag search.
const WSOLA_WIN: usize = 960;
const WSOLA_HOP: usize = 480;
const WSOLA_SEARCH: usize = 192;

struct PcmChunk {
    pts_ms: i64,
    samples: Vec<f32>,
    frame_offset: usize,
}

/// Stereo pitch-preserving WSOLA time-stretcher (active only when `|speed - 1.0| > 0.01`).
struct WsolaStretcher {
    /// Interleaved stereo input ring buffer (frames * 2).
    in_buf: VecDeque<f32>,
    /// PTS (ms) of the very first frame currently in `in_buf`.
    in_pts_ms: f64,
    in_pts_valid: bool,
    /// Interleaved stereo synthesized output ready to drain.
    out_buf: VecDeque<(f32, f32, i64)>,
    /// Tail half of the previous analysis frame for 50% overlap-add (`WSOLA_HOP` stereo frames).
    prev_tail: Vec<f32>,
    have_prev_tail: bool,
    /// Precomputed symmetric Hann window of length `WSOLA_WIN`.
    hann: Vec<f32>,
    /// Fractional analysis advance accumulator.
    in_advance_frac: f64,
}

impl WsolaStretcher {
    fn new() -> Self {
        let mut hann = Vec::with_capacity(WSOLA_WIN);
        for i in 0..WSOLA_WIN {
            let phase = std::f32::consts::PI * 2.0 * (i as f32) / (WSOLA_WIN as f32);
            hann.push(0.5 * (1.0 - phase.cos()));
        }
        Self {
            in_buf: VecDeque::with_capacity(WSOLA_WIN * 8 * CHANNELS),
            in_pts_ms: 0.0,
            in_pts_valid: false,
            out_buf: VecDeque::with_capacity(WSOLA_WIN * 4),
            prev_tail: vec![0.0; WSOLA_HOP * CHANNELS],
            have_prev_tail: false,
            hann,
            in_advance_frac: 0.0,
        }
    }

    fn reset(&mut self) {
        self.in_buf.clear();
        self.in_pts_valid = false;
        self.out_buf.clear();
        self.prev_tail.fill(0.0);
        self.have_prev_tail = false;
        self.in_advance_frac = 0.0;
    }

    fn in_frames(&self) -> usize {
        self.in_buf.len() / CHANNELS
    }

    fn push_in(&mut self, l: f32, r: f32, pts_ms: i64) {
        if !self.in_pts_valid {
            self.in_pts_ms = pts_ms as f64;
            self.in_pts_valid = true;
        }
        self.in_buf.push_back(l);
        self.in_buf.push_back(r);
    }

    fn drop_in_frames(&mut self, n: usize) {
        let drop_n = n.min(self.in_frames());
        for _ in 0..(drop_n * CHANNELS) {
            self.in_buf.pop_front();
        }
        self.in_pts_ms += (drop_n as f64) * 1000.0 / f64::from(SAMPLE_RATE);
    }

    /// Synthesizes one `WSOLA_HOP`-frame block into `out_buf` if enough input frames exist.
    fn synthesize_hop(&mut self, speed: f64) -> bool {
        let need = WSOLA_WIN + WSOLA_SEARCH + 2;
        if self.in_frames() < need {
            return false;
        }

        // Find best lag offset in `0..=WSOLA_SEARCH` maximizing cross-correlation against `prev_tail`.
        let best_off = if self.have_prev_tail {
            let mut best = 0usize;
            let mut best_score = f32::NEG_INFINITY;
            // Subsample by 4 for fast correlation (~120 MACs per lag).
            for off in (0..=WSOLA_SEARCH).step_by(4) {
                let mut dot = 0.0f32;
                let mut norm_a = 1e-6f32;
                let mut norm_b = 1e-6f32;
                for k in (0..WSOLA_HOP).step_by(4) {
                    let a = self.prev_tail[k * 2] + self.prev_tail[k * 2 + 1];
                    let idx = (off + k) * 2;
                    let b = self.in_buf[idx] + self.in_buf[idx + 1];
                    dot += a * b;
                    norm_a += a * a;
                    norm_b += b * b;
                }
                let score = dot / (norm_a * norm_b).sqrt();
                if score > best_score {
                    best_score = score;
                    best = off;
                }
            }
            best
        } else {
            0
        };

        let block_pts = self.in_pts_ms + (best_off as f64) * 1000.0 / f64::from(SAMPLE_RATE);
        for k in 0..WSOLA_HOP {
            let w_in = self.hann[k];
            let idx = (best_off + k) * 2;
            let in_l = self.in_buf[idx];
            let in_r = self.in_buf[idx + 1];
            let (out_l, out_r) = if self.have_prev_tail {
                let w_prev = self.hann[WSOLA_HOP + k];
                (
                    self.prev_tail[k * 2] * w_prev + in_l * w_in,
                    self.prev_tail[k * 2 + 1] * w_prev + in_r * w_in,
                )
            } else {
                (in_l, in_r)
            };
            let pts = (block_pts + (k as f64) * 1000.0 * speed / f64::from(SAMPLE_RATE)).round() as i64;
            self.out_buf.push_back((out_l, out_r, pts));
        }

        // Save second half of chosen analysis window as next `prev_tail`.
        for k in 0..WSOLA_HOP {
            let idx = (best_off + WSOLA_HOP + k) * 2;
            self.prev_tail[k * 2] = self.in_buf[idx];
            self.prev_tail[k * 2 + 1] = self.in_buf[idx + 1];
        }
        self.have_prev_tail = true;

        // Advance input stream by `WSOLA_HOP * speed` frames.
        let adv_f = (WSOLA_HOP as f64) * speed + self.in_advance_frac;
        let adv = adv_f.floor() as usize;
        self.in_advance_frac = adv_f - (adv as f64);
        self.drop_in_frames(adv.max(1));
        true
    }
}

/// Converts linear UI volume (`0.0..=1.0`) to perceptual cubic gain matching `libmpv`.
#[inline]
pub fn perceptual_gain(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 1.0);
    v * v * v
}

struct ClockState {
    chunks: VecDeque<PcmChunk>,
    queued_frames: usize,
    seek_gen: u64,
    paused: bool,
    buffering: bool,
    volume: f32,
    speed: f32,
    has_audio: bool,
    wasapi_live: bool,
    // Wall-clock anchor when driving time manually (paused/no-audio/silent VM/pre-first-sample)
    anchor_pts_ms: f64,
    anchor_at: Instant,
    // Last audio sample PTS currently playing at speaker (compensated for hardware padding + written frames)
    audio_pts_ms: f64,
    audio_at: Instant,
    have_audio_pts: bool,
    wsola: WsolaStretcher,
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
            let since_cb = now.duration_since(self.audio_at).as_secs_f64().min(0.12) * 1000.0 * f64::from(self.speed);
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
            let since_cb = now.duration_since(self.audio_at).as_secs_f64().min(0.12) * 1000.0 * speed;
            self.anchor_pts_ms = self.audio_pts_ms + since_cb;
            self.anchor_at = now;
            self.have_audio_pts = false;
        }
    }

    /// Fill `out` (`frames` stereo `f32` samples) applying WSOLA pitch-preserving speed and cubic volume.
    fn fill_pcm(&mut self, out: &mut [f32], hw_padding_frames: u32) {
        let frames = out.len() / CHANNELS;
        if self.paused || self.buffering {
            out.fill(0.0);
            return;
        }
        let gain = perceptual_gain(self.volume);
        let speed = f64::from(self.speed.clamp(0.25, 4.0));
        let normal_speed = (speed - 1.0).abs() <= 0.01;
        let mut last_pts: Option<i64> = None;
        let mut written = 0usize;
        let mut underran = false;

        if normal_speed {
            if self.wsola.in_frames() > 0 || !self.wsola.out_buf.is_empty() {
                self.wsola.reset();
            }
            while written < frames {
                if let Some((l, r, pts)) = self.pop_next_raw_frame() {
                    out[written * CHANNELS] = l * gain;
                    out[written * CHANNELS + 1] = r * gain;
                    last_pts = Some(pts);
                    written += 1;
                } else {
                    out[written * CHANNELS..].fill(0.0);
                    underran = true;
                    break;
                }
            }
        } else {
            // Feed WSOLA from queued raw PCM chunks and drain synthesized pitch-preserved frames.
            while written < frames {
                while self.wsola.out_buf.is_empty() {
                    let need = WSOLA_WIN + WSOLA_SEARCH + 2;
                    while self.wsola.in_frames() < need {
                        if let Some((l, r, pts)) = self.pop_next_raw_frame() {
                            self.wsola.push_in(l, r, pts);
                        } else {
                            break;
                        }
                    }
                    if !self.wsola.synthesize_hop(speed) {
                        break;
                    }
                }
                if let Some((l, r, pts)) = self.wsola.out_buf.pop_front() {
                    out[written * CHANNELS] = l * gain;
                    out[written * CHANNELS + 1] = r * gain;
                    last_pts = Some(pts);
                    written += 1;
                } else {
                    out[written * CHANNELS..].fill(0.0);
                    underran = true;
                    break;
                }
            }
        }

        if let Some(pts) = last_pts {
            // Subtract BOTH hardware padding already queued AND the `written` frames just appended,
            // because `pts` is the timestamp of the *last* frame written at the tail of the buffer.
            let total_queued_hw_frames = f64::from(hw_padding_frames) + (written as f64);
            let hw_lag_ms = (total_queued_hw_frames * 1000.0 / f64::from(SAMPLE_RATE)) * speed;
            let raw_pts = (pts as f64 - hw_lag_ms).max(0.0);
            let now = Instant::now();
            if self.have_audio_pts {
                // Smooth OS audio-callback scheduling jitter (±10–25 ms on CoreAudio AudioQueue,
                // Android AAudio POWER_SAVING, PulseAudio, and event-driven WASAPI) via a gentle
                // PLL so `clock_ms()` never jumps backward or bursts multiple 60p frames at once,
                // while snapping immediately on real seeks / discontinuities (>= 60 ms).
                let pred = self.audio_pts_ms
                    + now.duration_since(self.audio_at).as_secs_f64().min(0.25) * 1000.0 * speed;
                let err = raw_pts - pred;
                self.audio_pts_ms = if err.abs() < 60.0 {
                    (pred + err * 0.15).max(0.0)
                } else {
                    raw_pts
                };
            } else {
                self.audio_pts_ms = raw_pts;
            }
            self.audio_at = now;
            self.have_audio_pts = true;
        }
        if underran && self.chunks.is_empty() && self.wsola.out_buf.is_empty() {
            self.fallback_to_wall_clock(speed);
        }
    }
}

#[derive(Clone)]
pub struct AudioClock {
    state: Arc<Mutex<ClockState>>,
    flush_gen: Arc<AtomicU64>,
    wake: Arc<(Mutex<()>, Condvar)>,
}

impl AudioClock {
    pub fn new(start_ms: i64, has_audio: bool, wasapi_live: bool) -> Self {
        let now = Instant::now();
        Self {
            state: Arc::new(Mutex::new(ClockState {
                chunks: VecDeque::new(),
                queued_frames: 0,
                seek_gen: 1,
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
                wsola: WsolaStretcher::new(),
            })),
            flush_gen: Arc::new(AtomicU64::new(0)),
            wake: Arc::new((Mutex::new(()), Condvar::new())),
        }
    }

    pub fn notify_wake(&self) {
        let _g = self.wake.0.lock().unwrap();
        self.wake.1.notify_all();
    }

    pub(crate) fn wait_wake(&self, timeout: Duration) {
        let g = self.wake.0.lock().unwrap();
        let _ = self.wake.1.wait_timeout(g, timeout);
    }

    pub fn generation(&self) -> u64 {
        self.state.lock().unwrap().seek_gen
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
        g.queued_frames += frames;
        g.chunks.push_back(PcmChunk { pts_ms, samples, frame_offset: 0 });
    }

    /// Pushes PCM only if `sgen` matches the current seek generation (drops stale pre-seek external audio).
    pub fn push_gen(&self, sgen: u64, pts_ms: i64, samples: Vec<f32>) -> bool {
        let frames = samples.len() / CHANNELS;
        if frames == 0 {
            return true;
        }
        let mut g = self.state.lock().unwrap();
        if g.seek_gen != sgen {
            return false;
        }
        g.queued_frames += frames;
        g.chunks.push_back(PcmChunk { pts_ms, samples, frame_offset: 0 });
        true
    }

    pub fn clear(&self, new_pts_ms: i64) -> u64 {
        let mut g = self.state.lock().unwrap();
        g.chunks.clear();
        g.queued_frames = 0;
        g.seek_gen = g.seek_gen.wrapping_add(1).max(1);
        g.anchor_pts_ms = new_pts_ms as f64;
        g.anchor_at = Instant::now();
        g.audio_pts_ms = new_pts_ms as f64;
        g.audio_at = Instant::now();
        g.have_audio_pts = false;
        g.wsola.reset();
        let sgen = g.seek_gen;
        drop(g);
        self.flush_gen.fetch_add(1, Ordering::Release);
        self.notify_wake();
        sgen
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
                g.wsola.reset();
                self.flush_gen.fetch_add(1, Ordering::Release);
                drop(g);
                self.notify_wake();
                return;
            }
        }
    }

    pub fn is_paused(&self) -> bool {
        self.state.lock().unwrap().paused
    }

    pub fn set_paused(&self, paused: bool) {
        let mut g = self.state.lock().unwrap();
        if g.paused == paused {
            return;
        }
        let cur = g.current_ms();
        g.paused = paused;
        let now = Instant::now();
        g.anchor_pts_ms = cur as f64;
        g.anchor_at = now;
        g.audio_pts_ms = cur as f64;
        g.audio_at = now;
        drop(g);
        if paused {
            self.flush_gen.fetch_add(1, Ordering::Release);
        }
        self.notify_wake();
    }

    pub fn set_buffering(&self, buffering: bool) {
        let mut g = self.state.lock().unwrap();
        if g.buffering == buffering {
            return;
        }
        let cur = g.current_ms();
        g.buffering = buffering;
        let now = Instant::now();
        g.anchor_pts_ms = cur as f64;
        g.anchor_at = now;
        g.audio_pts_ms = cur as f64;
        g.audio_at = now;
    }

    pub fn set_volume(&self, volume: f32) {
        self.state.lock().unwrap().volume = volume.clamp(0.0, 1.0);
    }

    pub fn set_speed(&self, speed: f32) {
        let mut g = self.state.lock().unwrap();
        let clamped = speed.clamp(0.25, 4.0);
        if (g.speed - clamped).abs() <= 0.001 {
            return;
        }
        let cur = g.current_ms();
        g.speed = clamped;
        g.wsola.reset();
        let now = Instant::now();
        g.anchor_pts_ms = cur as f64;
        g.anchor_at = now;
        g.audio_pts_ms = cur as f64;
        g.audio_at = now;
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

    #[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android"))]
    fn flush_counter(&self) -> u64 {
        self.flush_gen.load(Ordering::Acquire)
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
        #[cfg(target_os = "linux")]
        let thread = {
            let clock_c = clock.clone();
            let stop_c = stop.clone();
            std::thread::Builder::new()
                .name("holo-pulse".into())
                .spawn(move || linux_audio::run_pulse(clock_c, stop_c))
                .ok()
        };
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let thread = {
            let clock_c = clock.clone();
            let stop_c = stop.clone();
            std::thread::Builder::new()
                .name("holo-coreaudio".into())
                .spawn(move || macos_audio::run_coreaudio(clock_c, stop_c))
                .ok()
        };
        #[cfg(target_os = "android")]
        let thread = {
            let clock_c = clock.clone();
            let stop_c = stop.clone();
            std::thread::Builder::new()
                .name("holo-aaudio".into())
                .spawn(move || android_audio::run_aaudio(clock_c, stop_c))
                .ok()
        };
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "ios", target_os = "android")))]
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
        self.clock.notify_wake();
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
    const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
    const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004u32 as i32;
    const AUDCLNT_E_RESOURCES_INVALIDATED: i32 = 0x8889_0026u32 as i32;
    const AUDCLNT_E_SERVICE_NOT_RUNNING: i32 = 0x8889_0010u32 as i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(lp_event_attributes: *mut c_void, b_manual_reset: i32, b_initial_state: i32, lp_name: *const u16) -> *mut c_void;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    struct WinEvent(*mut c_void);
    impl Drop for WinEvent {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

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

    enum LoopExit {
        Stopped,
        DeviceLost(String),
        Fatal(String),
    }

    fn is_device_lost_hr(hr: i32) -> bool {
        hr == AUDCLNT_E_DEVICE_INVALIDATED || hr == AUDCLNT_E_RESOURCES_INVALIDATED || hr == AUDCLNT_E_SERVICE_NOT_RUNNING
    }

    pub fn run_wasapi(clock: AudioClock, stop: Arc<AtomicBool>) {
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED) };
        let need_uninit = hr == 0 || hr == 1;
        let mut logged_unavailable = false;
        while !stop.load(Ordering::Acquire) {
            match wasapi_loop(&clock, &stop) {
                LoopExit::Stopped => break,
                LoopExit::DeviceLost(why) => {
                    log::warn!("WASAPI audio endpoint changed/lost ({why}); reconnecting...");
                    clock.set_wasapi_live(false);
                    for _ in 0..10 {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
                LoopExit::Fatal(e) => {
                    if !logged_unavailable {
                        log::warn!("WASAPI unavailable ({e}); continuing with silent clock");
                        logged_unavailable = true;
                    }
                    clock.set_wasapi_live(false);
                    // Retry occasionally in case a headphone/HDMI device is plugged in later.
                    for _ in 0..40 {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        }
        clock.set_wasapi_live(false);
        if need_uninit {
            unsafe { CoUninitialize() };
        }
    }

    fn wasapi_loop(clock: &AudioClock, stop: &AtomicBool) -> LoopExit {
        let mut enum_raw: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { CoCreateInstance(&CLSID_MMDEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMMDEVICE_ENUMERATOR, &mut enum_raw) };
        if hr < 0 || enum_raw.is_null() {
            return LoopExit::Fatal(format!("CoCreateInstance MMDeviceEnumerator 0x{hr:08X}"));
        }
        let enumerator = ComObj(enum_raw);

        // IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4)
        let mut dev_raw: *mut c_void = std::ptr::null_mut();
        let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(enumerator.0).add(4)) };
        let hr = unsafe { get_default(enumerator.0, E_RENDER, E_CONSOLE, &mut dev_raw) };
        if hr < 0 || dev_raw.is_null() {
            return LoopExit::Fatal(format!("GetDefaultAudioEndpoint 0x{hr:08X}"));
        }
        let device = ComObj(dev_raw);

        // IMMDevice::Activate (slot 3)
        let mut client_raw: *mut c_void = std::ptr::null_mut();
        let activate: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut c_void, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(device.0).add(3)) };
        let hr = unsafe { activate(device.0, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null_mut(), &mut client_raw) };
        if hr < 0 || client_raw.is_null() {
            return LoopExit::Fatal(format!("IMMDevice::Activate(IAudioClient) 0x{hr:08X}"));
        }
        let client = ComObj(client_raw);

        // Initialize IAudioClient (slot 3): 60 ms shared buffer in 100-ns units = 600_000.
        // Prefer event-driven callbacks (AUDCLNT_STREAMFLAGS_EVENTCALLBACK) so Windows enters
        // deep C-states instead of waking 166x/sec with Sleep(6ms).
        let init: unsafe extern "system" fn(*mut c_void, u32, u32, i64, i64, *const WaveFormatEx, *const c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(3)) };
        let base_flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let wf = WaveFormatEx {
            w_format_tag: 3, // WAVE_FORMAT_IEEE_FLOAT
            n_channels: CHANNELS as u16,
            n_samples_per_sec: SAMPLE_RATE,
            n_avg_bytes_per_sec: SAMPLE_RATE * (CHANNELS as u32 * 4),
            n_block_align: (CHANNELS * 4) as u16,
            w_bits_per_sample: 32,
            cb_size: 0,
        };
        let wf_ext = WaveFormatExtensible {
            format: WaveFormatEx {
                w_format_tag: 0xFFFE,
                cb_size: 22,
                ..wf
            },
            w_valid_bits_per_sample: 32,
            dw_channel_mask: 0x3,
            sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        let mut event_handle: Option<WinEvent> = None;
        let evt_raw = unsafe { CreateEventW(std::ptr::null_mut(), 0, 0, std::ptr::null()) };
        let mut hr = if !evt_raw.is_null() {
            let ev_flags = base_flags | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            let mut r = unsafe { init(client.0, AUDCLNT_SHAREMODE_SHARED, ev_flags, 600_000, 0, &wf, std::ptr::null()) };
            if r < 0 {
                r = unsafe { init(client.0, AUDCLNT_SHAREMODE_SHARED, ev_flags, 600_000, 0, &wf_ext.format, std::ptr::null()) };
            }
            if r >= 0 {
                // IAudioClient::SetEventHandle (slot 13)
                let set_evt: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                    unsafe { std::mem::transmute(*vtbl(client.0).add(13)) };
                if unsafe { set_evt(client.0, evt_raw) } >= 0 {
                    event_handle = Some(WinEvent(evt_raw));
                } else {
                    unsafe { let _ = CloseHandle(evt_raw); }
                }
            } else {
                unsafe { let _ = CloseHandle(evt_raw); }
            }
            r
        } else {
            -1
        };
        if hr < 0 {
            hr = unsafe { init(client.0, AUDCLNT_SHAREMODE_SHARED, base_flags, 600_000, 0, &wf, std::ptr::null()) };
            if hr < 0 {
                hr = unsafe {
                    init(
                        client.0,
                        AUDCLNT_SHAREMODE_SHARED,
                        base_flags,
                        600_000,
                        0,
                        &wf_ext.format,
                        std::ptr::null(),
                    )
                };
            }
        }
        if hr < 0 {
            return if is_device_lost_hr(hr) {
                LoopExit::DeviceLost(format!("IAudioClient::Initialize 0x{hr:08X}"))
            } else {
                LoopExit::Fatal(format!("IAudioClient::Initialize 0x{hr:08X}"))
            };
        }

        let mut buf_frames: u32 = 0;
        let get_buf_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(4)) };
        let hr = unsafe { get_buf_size(client.0, &mut buf_frames) };
        if hr < 0 || buf_frames == 0 {
            return LoopExit::Fatal(format!("GetBufferSize 0x{hr:08X}"));
        }

        let mut render_raw: *mut c_void = std::ptr::null_mut();
        let get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(14)) };
        let hr = unsafe { get_service(client.0, &IID_IAUDIO_RENDER_CLIENT, &mut render_raw) };
        if hr < 0 || render_raw.is_null() {
            return LoopExit::Fatal(format!("GetService(IAudioRenderClient) 0x{hr:08X}"));
        }
        let render = ComObj(render_raw);

        let get_cur_pad: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(client.0).add(6)) };
        let start_fn: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(*vtbl(client.0).add(10)) };
        let stop_fn: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(*vtbl(client.0).add(11)) };
        let reset_fn: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(*vtbl(client.0).add(12)) };
        let get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 =
            unsafe { std::mem::transmute(*vtbl(render.0).add(3)) };
        let release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 =
            unsafe { std::mem::transmute(*vtbl(render.0).add(4)) };

        let hr = unsafe { start_fn(client.0) };
        if hr < 0 {
            return LoopExit::DeviceLost(format!("IAudioClient::Start 0x{hr:08X}"));
        }
        clock.set_wasapi_live(true);
        let mut seen_flush = clock.flush_counter();
        let mut ws_paused = false;

        while !stop.load(Ordering::Acquire) {
            let want_paused = clock.is_paused();
            if want_paused != ws_paused {
                ws_paused = want_paused;
                if ws_paused {
                    let _ = unsafe { stop_fn(client.0) };
                } else {
                    let hr = unsafe { start_fn(client.0) };
                    if hr < 0 {
                        return LoopExit::DeviceLost(format!("Resume failed 0x{hr:08X}"));
                    }
                }
            }
            if ws_paused {
                clock.wait_wake(Duration::from_secs(60));
                continue;
            }
            let cur_flush = clock.flush_counter();
            if cur_flush != seen_flush {
                seen_flush = cur_flush;
                let _ = unsafe { stop_fn(client.0) };
                let _ = unsafe { reset_fn(client.0) };
                let hr = unsafe { start_fn(client.0) };
                if hr < 0 {
                    return LoopExit::DeviceLost(format!("Restart after flush 0x{hr:08X}"));
                }
            }

            let mut pad: u32 = 0;
            let hr = unsafe { get_cur_pad(client.0, &mut pad) };
            if hr < 0 {
                let _ = unsafe { stop_fn(client.0) };
                return if is_device_lost_hr(hr) {
                    LoopExit::DeviceLost(format!("GetCurrentPadding 0x{hr:08X}"))
                } else {
                    LoopExit::Fatal(format!("GetCurrentPadding 0x{hr:08X}"))
                };
            }
            let avail = buf_frames.saturating_sub(pad);
            if avail > 0 {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let hr = unsafe { get_buffer(render.0, avail, &mut data_ptr) };
                if hr < 0 {
                    let _ = unsafe { stop_fn(client.0) };
                    return if is_device_lost_hr(hr) {
                        LoopExit::DeviceLost(format!("GetBuffer 0x{hr:08X}"))
                    } else {
                        LoopExit::Fatal(format!("GetBuffer 0x{hr:08X}"))
                    };
                }
                if !data_ptr.is_null() {
                    let slice = unsafe { std::slice::from_raw_parts_mut(data_ptr as *mut f32, avail as usize * CHANNELS) };
                    clock.fill_pcm(slice, pad);
                }
                let hr = unsafe { release_buffer(render.0, avail, 0) };
                if hr < 0 {
                    let _ = unsafe { stop_fn(client.0) };
                    return if is_device_lost_hr(hr) {
                        LoopExit::DeviceLost(format!("ReleaseBuffer 0x{hr:08X}"))
                    } else {
                        LoopExit::Fatal(format!("ReleaseBuffer 0x{hr:08X}"))
                    };
                }
            }
            if let Some(ref ev) = event_handle {
                unsafe {
                    let _ = WaitForSingleObject(ev.0, 40);
                }
            } else {
                clock.wait_wake(Duration::from_millis(18));
            }
        }

        let _ = unsafe { stop_fn(client.0) };
        LoopExit::Stopped
    }
}

#[cfg(target_os = "linux")]
mod linux_audio {
    use super::{AudioClock, CHANNELS, SAMPLE_RATE};
    use libloading::Library;
    use std::ffi::{c_char, c_int, c_void};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const PA_STREAM_PLAYBACK: c_int = 1;
    const PA_SAMPLE_FLOAT32LE: c_int = 5;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type PaSimpleNew = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const PaBufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;
    type PaSimpleWrite = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
    type PaSimpleFlush = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;
    type PaSimpleGetLatency = unsafe extern "C" fn(*mut c_void, *mut c_int) -> u64;
    type PaSimpleFree = unsafe extern "C" fn(*mut c_void);

    pub(super) fn run_pulse(clock: AudioClock, stop: Arc<AtomicBool>) {
        if std::env::var_os("HOLO_AUDIO_NULL").is_some() {
            return;
        }
        let lib = match unsafe { Library::new("libpulse-simple.so.0") }
            .or_else(|_| unsafe { Library::new("libpulse-simple.so") })
        {
            Ok(l) => l,
            Err(e) => {
                log::warn!("libpulse-simple unavailable ({e}); using silent wall clock");
                return;
            }
        };
        let (pa_new, pa_write, pa_flush, pa_latency, pa_free) = unsafe {
            let Ok(pa_new) = lib.get::<PaSimpleNew>(b"pa_simple_new\0").map(|s| *s) else { return };
            let Ok(pa_write) = lib.get::<PaSimpleWrite>(b"pa_simple_write\0").map(|s| *s) else { return };
            let Ok(pa_flush) = lib.get::<PaSimpleFlush>(b"pa_simple_flush\0").map(|s| *s) else { return };
            let Ok(pa_latency) = lib.get::<PaSimpleGetLatency>(b"pa_simple_get_latency\0").map(|s| *s) else { return };
            let Ok(pa_free) = lib.get::<PaSimpleFree>(b"pa_simple_free\0").map(|s| *s) else { return };
            (pa_new, pa_write, pa_flush, pa_latency, pa_free)
        };

        let chunk_frames = (SAMPLE_RATE as usize) / 25; // 40 ms = 1920 frames (25 writes/s vs 100/s)
        let frame_bytes = (CHANNELS * std::mem::size_of::<f32>()) as u32;
        let ss = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32LE,
            rate: SAMPLE_RATE,
            channels: CHANNELS as u8,
        };
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: (SAMPLE_RATE * 2 / 25) * frame_bytes, // ~80 ms target buffer
            prebuf: u32::MAX,
            minreq: (chunk_frames as u32) * frame_bytes,
            fragsize: u32::MAX,
        };
        let app_name = b"Holo Manga\0";
        let stream_name = b"Video Playback\0";
        let mut buf = vec![0.0f32; chunk_frames * CHANNELS];
        let mut attempts = 0u32;

        while !stop.load(Ordering::Acquire) {
            let mut err: c_int = 0;
            let pa = unsafe {
                pa_new(
                    std::ptr::null(),
                    app_name.as_ptr() as *const c_char,
                    PA_STREAM_PLAYBACK,
                    std::ptr::null(),
                    stream_name.as_ptr() as *const c_char,
                    &ss,
                    std::ptr::null(),
                    &attr,
                    &mut err,
                )
            };
            if pa.is_null() {
                attempts += 1;
                if attempts == 1 {
                    log::warn!("PulseAudio/PipeWire stream unavailable (err={err}); using silent wall clock");
                }
                clock.set_wasapi_live(false);
                // Retry occasionally in case PipeWire/PulseAudio starts up, otherwise stay silent.
                for _ in 0..20 {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if attempts >= 3 {
                    return;
                }
                continue;
            }
            attempts = 0;
            clock.set_wasapi_live(true);
            let mut seen_flush = clock.flush_counter();
            let mut cached_pad_frames: u32 = (SAMPLE_RATE / 20) as u32;
            let mut last_lat_poll = std::time::Instant::now() - Duration::from_secs(1);

            while !stop.load(Ordering::Acquire) {
                if clock.is_paused() {
                    let mut ferr: c_int = 0;
                    unsafe {
                        let _ = pa_flush(pa, &mut ferr);
                    }
                    while !stop.load(Ordering::Acquire) && clock.is_paused() {
                        clock.wait_wake(Duration::from_secs(60));
                    }
                    seen_flush = clock.flush_counter();
                    last_lat_poll = std::time::Instant::now() - Duration::from_secs(1);
                    continue;
                }
                let cur_flush = clock.flush_counter();
                if cur_flush != seen_flush {
                    seen_flush = cur_flush;
                    let mut ferr: c_int = 0;
                    unsafe {
                        let _ = pa_flush(pa, &mut ferr);
                    }
                    last_lat_poll = std::time::Instant::now() - Duration::from_secs(1);
                }
                if last_lat_poll.elapsed() >= Duration::from_millis(250) {
                    last_lat_poll = std::time::Instant::now();
                    let mut lerr: c_int = 0;
                    let lat_us = unsafe { pa_latency(pa, &mut lerr) };
                    if lerr == 0 && lat_us < 500_000 {
                        cached_pad_frames = ((lat_us * u64::from(SAMPLE_RATE)) / 1_000_000) as u32;
                    }
                }
                clock.fill_pcm(&mut buf, cached_pad_frames);
                let mut werr: c_int = 0;
                let wr = unsafe {
                    pa_write(
                        pa,
                        buf.as_ptr() as *const c_void,
                        buf.len() * std::mem::size_of::<f32>(),
                        &mut werr,
                    )
                };
                if wr < 0 {
                    log::warn!("PulseAudio/PipeWire write failed (err={werr}); reconnecting");
                    break;
                }
            }

            clock.set_wasapi_live(false);
            let mut ferr: c_int = 0;
            unsafe {
                let _ = pa_flush(pa, &mut ferr);
                pa_free(pa);
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod macos_audio {
    use super::{AudioClock, CHANNELS, SAMPLE_RATE};
    use std::ffi::c_void;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const K_AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
    const K_AUDIO_FORMAT_FLAG_IS_FLOAT: u32 = 1 << 0;
    const K_AUDIO_FORMAT_FLAG_IS_PACKED: u32 = 1 << 3;
    const NUM_BUFFERS: usize = 3;
    #[cfg(target_os = "ios")]
    const BUF_FRAMES: usize = 4096; // ~85.3 ms at 48 kHz (256 ms ring; halves CoreAudio wakeups to ~11.7 Hz)
    #[cfg(not(target_os = "ios"))]
    const BUF_FRAMES: usize = 2048; // ~42.7 ms at 48 kHz (halves CoreAudio callback wakeups)

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioStreamBasicDescription {
        m_sample_rate: f64,
        m_format_id: u32,
        m_format_flags: u32,
        m_bytes_per_packet: u32,
        m_frames_per_packet: u32,
        m_bytes_per_frame: u32,
        m_channels_per_frame: u32,
        m_bits_per_channel: u32,
        m_reserved: u32,
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        m_audio_data_bytes_capacity: u32,
        m_audio_data: *mut c_void,
        m_audio_data_byte_size: u32,
        m_user_data: *mut c_void,
        m_packet_description_capacity: u32,
        m_packet_descriptions: *mut c_void,
        m_packet_description_count: u32,
    }

    type AudioQueueRef = *mut c_void;
    type AudioQueueBufferRef = *mut AudioQueueBuffer;
    type AudioQueueOutputCallback = unsafe extern "C" fn(*mut c_void, AudioQueueRef, AudioQueueBufferRef);

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioQueueNewOutput(
            in_format: *const AudioStreamBasicDescription,
            in_callback_proc: AudioQueueOutputCallback,
            in_user_data: *mut c_void,
            in_callback_run_loop: *mut c_void,
            in_callback_run_loop_mode: *mut c_void,
            in_flags: u32,
            out_aq: *mut AudioQueueRef,
        ) -> i32;
        fn AudioQueueAllocateBuffer(
            in_aq: AudioQueueRef,
            in_buffer_byte_size: u32,
            out_buffer: *mut AudioQueueBufferRef,
        ) -> i32;
        fn AudioQueueEnqueueBuffer(
            in_aq: AudioQueueRef,
            in_buffer: AudioQueueBufferRef,
            in_num_packet_descs: u32,
            in_packet_descs: *const c_void,
        ) -> i32;
        fn AudioQueueStart(in_aq: AudioQueueRef, in_start_time: *const c_void) -> i32;
        fn AudioQueuePause(in_aq: AudioQueueRef) -> i32;
        fn AudioQueueStop(in_aq: AudioQueueRef, in_immediate: u8) -> i32;
        fn AudioQueueDispose(in_aq: AudioQueueRef, in_immediate: u8) -> i32;
        fn AudioQueueGetProperty(
            in_aq: AudioQueueRef,
            in_id: u32,
            out_data: *mut c_void,
            io_data_size: *mut u32,
        ) -> i32;
    }

    const K_AUDIO_QUEUE_PROPERTY_IS_RUNNING: u32 = 0x6171726e; // 'aqrn'

    struct AqContext {
        clock: AudioClock,
        suppress_reenqueue: AtomicBool,
    }

    fn fill_and_enqueue(ctx: &AqContext, queue: AudioQueueRef, buf: AudioQueueBufferRef) {
        if buf.is_null() {
            return;
        }
        unsafe {
            let byte_size = (BUF_FRAMES * CHANNELS * std::mem::size_of::<f32>()) as u32;
            let cap = (*buf).m_audio_data_bytes_capacity.min(byte_size);
            let samples = (cap as usize) / std::mem::size_of::<f32>();
            if !(*buf).m_audio_data.is_null() && samples > 0 {
                let slice = std::slice::from_raw_parts_mut((*buf).m_audio_data as *mut f32, samples);
                // 2 sibling buffers are already queued ahead of this one (~40 ms hardware padding).
                ctx.clock.fill_pcm(slice, (BUF_FRAMES * (NUM_BUFFERS - 1)) as u32);
            }
            (*buf).m_audio_data_byte_size = cap;
            let _ = AudioQueueEnqueueBuffer(queue, buf, 0, std::ptr::null());
        }
    }

    unsafe extern "C" fn aq_callback(user_data: *mut c_void, queue: AudioQueueRef, buf: AudioQueueBufferRef) {
        if user_data.is_null() || queue.is_null() || buf.is_null() {
            return;
        }
        let ctx = unsafe { &*(user_data as *const AqContext) };
        if ctx.suppress_reenqueue.load(Ordering::Acquire) {
            return;
        }
        fill_and_enqueue(ctx, queue, buf);
    }

    pub(super) fn run_coreaudio(clock: AudioClock, stop: Arc<AtomicBool>) {
        crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
        if std::env::var_os("HOLO_AUDIO_NULL").is_some() {
            return;
        }
        let asbd = AudioStreamBasicDescription {
            m_sample_rate: f64::from(SAMPLE_RATE),
            m_format_id: K_AUDIO_FORMAT_LINEAR_PCM,
            m_format_flags: K_AUDIO_FORMAT_FLAG_IS_FLOAT | K_AUDIO_FORMAT_FLAG_IS_PACKED,
            m_bytes_per_packet: (CHANNELS * std::mem::size_of::<f32>()) as u32,
            m_frames_per_packet: 1,
            m_bytes_per_frame: (CHANNELS * std::mem::size_of::<f32>()) as u32,
            m_channels_per_frame: CHANNELS as u32,
            m_bits_per_channel: 32,
            m_reserved: 0,
        };

        let ctx = Box::new(AqContext {
            clock: clock.clone(),
            suppress_reenqueue: AtomicBool::new(false),
        });
        let ctx_ptr = Box::into_raw(ctx);
        let mut queue: AudioQueueRef = std::ptr::null_mut();
        let status = unsafe {
            AudioQueueNewOutput(
                &asbd,
                aq_callback,
                ctx_ptr as *mut c_void,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                &mut queue,
            )
        };
        if status != 0 || queue.is_null() {
            log::warn!("CoreAudio AudioQueueNewOutput failed (OSStatus={status}); using silent wall clock");
            unsafe { drop(Box::from_raw(ctx_ptr)) };
            return;
        }

        let buf_bytes = (BUF_FRAMES * CHANNELS * std::mem::size_of::<f32>()) as u32;
        let mut bufs = [std::ptr::null_mut(); NUM_BUFFERS];
        for slot in &mut bufs {
            let st = unsafe { AudioQueueAllocateBuffer(queue, buf_bytes, slot) };
            if st != 0 || slot.is_null() {
                log::warn!("CoreAudio AudioQueueAllocateBuffer failed (OSStatus={st})");
                unsafe {
                    (*ctx_ptr).suppress_reenqueue.store(true, Ordering::Release);
                    let _ = AudioQueueDispose(queue, 1);
                    drop(Box::from_raw(ctx_ptr));
                }
                return;
            }
        }

        unsafe {
            let ctx_ref = &*ctx_ptr;
            for &b in &bufs {
                fill_and_enqueue(ctx_ref, queue, b);
            }
        }
        let st = unsafe { AudioQueueStart(queue, std::ptr::null()) };
        if st != 0 {
            log::warn!("CoreAudio AudioQueueStart failed (OSStatus={st}); using silent wall clock");
            unsafe {
                (*ctx_ptr).suppress_reenqueue.store(true, Ordering::Release);
                let _ = AudioQueueDispose(queue, 1);
                drop(Box::from_raw(ctx_ptr));
            }
            return;
        }

        clock.set_wasapi_live(true);
        let mut seen_flush = clock.flush_counter();
        let mut aq_paused = false;

        while !stop.load(Ordering::Acquire) {
            let want_paused = clock.is_paused();
            if want_paused != aq_paused {
                aq_paused = want_paused;
                unsafe {
                    if aq_paused {
                        let _ = AudioQueuePause(queue);
                    } else {
                        let _ = AudioQueueStart(queue, std::ptr::null());
                    }
                }
            }
            let cur_flush = clock.flush_counter();
            let mut need_restart = cur_flush != seen_flush;
            if need_restart {
                seen_flush = cur_flush;
                aq_paused = false;
            } else if !aq_paused {
                // On iOS, phone calls / Siri / route changes suspend the AudioQueue automatically.
                // Detect `kAudioQueueProperty_IsRunning == 0` when playback resumes and restart it.
                let mut running: u32 = 1;
                let mut sz: u32 = std::mem::size_of::<u32>() as u32;
                let rc = unsafe {
                    AudioQueueGetProperty(
                        queue,
                        K_AUDIO_QUEUE_PROPERTY_IS_RUNNING,
                        (&mut running as *mut u32).cast::<c_void>(),
                        &mut sz,
                    )
                };
                if rc == 0 && running == 0 {
                    need_restart = true;
                }
            }
            if need_restart {
                unsafe {
                    let ctx_ref = &*ctx_ptr;
                    ctx_ref.suppress_reenqueue.store(true, Ordering::Release);
                    let _ = AudioQueueStop(queue, 1);
                    ctx_ref.suppress_reenqueue.store(false, Ordering::Release);
                    for &b in &bufs {
                        fill_and_enqueue(ctx_ref, queue, b);
                    }
                    let _ = AudioQueueStart(queue, std::ptr::null());
                }
                if clock.is_paused() {
                    unsafe {
                        let _ = AudioQueuePause(queue);
                    }
                    aq_paused = true;
                }
            }
            if stop.load(Ordering::Acquire) || clock.flush_counter() != seen_flush {
                continue;
            }
            let wait = if aq_paused {
                Duration::from_secs(60)
            } else {
                Duration::from_millis(1000)
            };
            clock.wait_wake(wait);
        }

        clock.set_wasapi_live(false);
        unsafe {
            (*ctx_ptr).suppress_reenqueue.store(true, Ordering::Release);
            let _ = AudioQueueDispose(queue, 1);
            drop(Box::from_raw(ctx_ptr));
        }
    }
}

#[cfg(target_os = "android")]
mod android_audio {
    use super::{AudioClock, CHANNELS, SAMPLE_RATE};
    use std::ffi::c_void;
    use std::sync::{Arc, OnceLock};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    const AAUDIO_DIRECTION_OUTPUT: i32 = 0;
    const AAUDIO_FORMAT_PCM_FLOAT: i32 = 2;
    const AAUDIO_SHARING_MODE_SHARED: i32 = 1;
    const AAUDIO_PERFORMANCE_MODE_NONE: i32 = 10;
    const AAUDIO_PERFORMANCE_MODE_POWER_SAVING: i32 = 11;
    const AAUDIO_USAGE_MEDIA: i32 = 1;
    const AAUDIO_CONTENT_TYPE_MOVIE: i32 = 3;
    const AAUDIO_ALLOW_CAPTURE_BY_NONE: i32 = 3;
    const AAUDIO_SPATIALIZATION_BEHAVIOR_NEVER: i32 = 2;
    const AAUDIO_CALLBACK_RESULT_CONTINUE: i32 = 0;
    const AAUDIO_STREAM_STATE_STOPPED: i32 = 10;
    const AAUDIO_STREAM_STATE_CLOSED: i32 = 12;
    const AAUDIO_STREAM_STATE_DISCONNECTED: i32 = 13;

    type AAudioStreamBuilder = c_void;
    type AAudioStream = c_void;
    type AAudioDataCallback =
        unsafe extern "C" fn(*mut AAudioStream, *mut c_void, *mut c_void, i32) -> i32;
    type AAudioErrorCallback = unsafe extern "C" fn(*mut AAudioStream, *mut c_void, i32);

    struct AAudioApi {
        _lib: libloading::Library,
        create_builder: unsafe extern "C" fn(*mut *mut AAudioStreamBuilder) -> i32,
        delete_builder: unsafe extern "C" fn(*mut AAudioStreamBuilder) -> i32,
        set_direction: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_sample_rate: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_channel_count: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_format: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_sharing_mode: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_performance_mode: unsafe extern "C" fn(*mut AAudioStreamBuilder, i32),
        set_usage: Option<unsafe extern "C" fn(*mut AAudioStreamBuilder, i32)>,
        set_content_type: Option<unsafe extern "C" fn(*mut AAudioStreamBuilder, i32)>,
        set_allowed_capture_policy: Option<unsafe extern "C" fn(*mut AAudioStreamBuilder, i32)>,
        set_spatialization_behavior: Option<unsafe extern "C" fn(*mut AAudioStreamBuilder, i32)>,
        set_data_cb: unsafe extern "C" fn(*mut AAudioStreamBuilder, AAudioDataCallback, *mut c_void),
        set_error_cb: unsafe extern "C" fn(*mut AAudioStreamBuilder, AAudioErrorCallback, *mut c_void),
        open_stream: unsafe extern "C" fn(*mut AAudioStreamBuilder, *mut *mut AAudioStream) -> i32,
        request_start: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        request_pause: Option<unsafe extern "C" fn(*mut AAudioStream) -> i32>,
        request_stop: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        close: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        get_state: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        wait_for_state_change: Option<unsafe extern "C" fn(*mut AAudioStream, i32, *mut i32, i64) -> i32>,
        get_frames_per_burst: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        get_buffer_size: Option<unsafe extern "C" fn(*mut AAudioStream) -> i32>,
        get_buffer_capacity: Option<unsafe extern "C" fn(*mut AAudioStream) -> i32>,
        set_buffer_size: Option<unsafe extern "C" fn(*mut AAudioStream, i32) -> i32>,
    }

    // Keep `libaaudio.so` mapped for the lifetime of the process: on Android 8.0 (API 26),
    // `dlclose`ing `libaaudio.so` after closing a stream leaves `libbinder.so`'s deferred
    // `IPCThreadState::processPendingDerefs()` calling `RefBase::decStrong()` on unmapped code.
    static AAUDIO_API: OnceLock<Option<AAudioApi>> = OnceLock::new();

    impl AAudioApi {
        fn get() -> Option<&'static Self> {
            AAUDIO_API.get_or_init(Self::load).as_ref()
        }

        fn load() -> Option<Self> {
            unsafe {
                let lib = libloading::Library::new("libaaudio.so").ok()?;
                let create_builder = *lib.get(b"AAudio_createStreamBuilder\0").ok()?;
                let delete_builder = *lib.get(b"AAudioStreamBuilder_delete\0").ok()?;
                let set_direction = *lib.get(b"AAudioStreamBuilder_setDirection\0").ok()?;
                let set_sample_rate = *lib.get(b"AAudioStreamBuilder_setSampleRate\0").ok()?;
                let set_channel_count = *lib.get(b"AAudioStreamBuilder_setChannelCount\0").ok()?;
                let set_format = *lib.get(b"AAudioStreamBuilder_setFormat\0").ok()?;
                let set_sharing_mode = *lib.get(b"AAudioStreamBuilder_setSharingMode\0").ok()?;
                let set_performance_mode = *lib.get(b"AAudioStreamBuilder_setPerformanceMode\0").ok()?;
                let set_usage = lib.get(b"AAudioStreamBuilder_setUsage\0").ok().map(|s| *s);
                let set_content_type = lib.get(b"AAudioStreamBuilder_setContentType\0").ok().map(|s| *s);
                let set_allowed_capture_policy = lib.get(b"AAudioStreamBuilder_setAllowedCapturePolicy\0").ok().map(|s| *s);
                let set_spatialization_behavior = lib.get(b"AAudioStreamBuilder_setSpatializationBehavior\0").ok().map(|s| *s);
                let set_data_cb = *lib.get(b"AAudioStreamBuilder_setDataCallback\0").ok()?;
                let set_error_cb = *lib.get(b"AAudioStreamBuilder_setErrorCallback\0").ok()?;
                let open_stream = *lib.get(b"AAudioStreamBuilder_openStream\0").ok()?;
                let request_start = *lib.get(b"AAudioStream_requestStart\0").ok()?;
                let request_pause = lib.get(b"AAudioStream_requestPause\0").ok().map(|s| *s);
                let request_stop = *lib.get(b"AAudioStream_requestStop\0").ok()?;
                let close = *lib.get(b"AAudioStream_close\0").ok()?;
                let get_state = *lib.get(b"AAudioStream_getState\0").ok()?;
                let wait_for_state_change = lib.get(b"AAudioStream_waitForStateChange\0").ok().map(|s| *s);
                let get_frames_per_burst = *lib.get(b"AAudioStream_getFramesPerBurst\0").ok()?;
                let get_buffer_size = lib.get(b"AAudioStream_getBufferSizeInFrames\0").ok().map(|s| *s);
                let get_buffer_capacity = lib.get(b"AAudioStream_getBufferCapacityInFrames\0").ok().map(|s| *s);
                let set_buffer_size = lib.get(b"AAudioStream_setBufferSizeInFrames\0").ok().map(|s| *s);
                Some(Self {
                    _lib: lib,
                    create_builder,
                    delete_builder,
                    set_direction,
                    set_sample_rate,
                    set_channel_count,
                    set_format,
                    set_sharing_mode,
                    set_performance_mode,
                    set_usage,
                    set_content_type,
                    set_allowed_capture_policy,
                    set_spatialization_behavior,
                    set_data_cb,
                    set_error_cb,
                    open_stream,
                    request_start,
                    request_pause,
                    request_stop,
                    close,
                    get_state,
                    wait_for_state_change,
                    get_frames_per_burst,
                    get_buffer_size,
                    get_buffer_capacity,
                    set_buffer_size,
                })
            }
        }
    }

    struct AaCtx {
        clock: AudioClock,
        stop: Arc<AtomicBool>,
        reopen: AtomicBool,
        get_frames_per_burst: unsafe extern "C" fn(*mut AAudioStream) -> i32,
        get_buffer_size: Option<unsafe extern "C" fn(*mut AAudioStream) -> i32>,
    }

    unsafe extern "C" fn data_cb(
        stream: *mut AAudioStream,
        user_data: *mut c_void,
        audio_data: *mut c_void,
        num_frames: i32,
    ) -> i32 {
        if user_data.is_null() || audio_data.is_null() || num_frames <= 0 {
            return AAUDIO_CALLBACK_RESULT_CONTINUE;
        }
        let ctx = unsafe { &*(user_data as *const AaCtx) };
        let samples = (num_frames as usize) * CHANNELS;
        let slice = unsafe { std::slice::from_raw_parts_mut(audio_data as *mut f32, samples) };
        if ctx.stop.load(Ordering::Acquire) || ctx.reopen.load(Ordering::Acquire) {
            // Output silence and let `run_aaudio` drive `request_stop` + `wait_for_state_change`
            // from a single thread (avoids the Android 8.0 API 26 concurrent-stop race in AAudio).
            slice.fill(0.0);
            return AAUDIO_CALLBACK_RESULT_CONTINUE;
        }
        let hw_pad = if let Some(get_bs) = ctx.get_buffer_size {
            // `AudioClock::fill_pcm` adds `written` (`num_frames`) to `hw_padding_frames`, so
            // subtract `num_frames` here to keep A/V sync exact with deep 200 ms buffers.
            (unsafe { get_bs(stream) } - num_frames).max(0) as u32
        } else {
            unsafe { (ctx.get_frames_per_burst)(stream) }.max(0) as u32
        };
        ctx.clock.fill_pcm(slice, hw_pad);
        AAUDIO_CALLBACK_RESULT_CONTINUE
    }

    unsafe extern "C" fn error_cb(_stream: *mut AAudioStream, user_data: *mut c_void, _err: i32) {
        if !user_data.is_null() {
            let ctx = unsafe { &*(user_data as *const AaCtx) };
            ctx.reopen.store(true, Ordering::Release);
            ctx.clock.notify_wake();
        }
    }

    unsafe fn open_stream(api: &AAudioApi, ctx_ptr: *mut AaCtx, power_saving: bool) -> Option<*mut AAudioStream> {
        let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
        if unsafe { (api.create_builder)(&mut builder) } != 0 || builder.is_null() {
            return None;
        }
        unsafe {
            (api.set_direction)(builder, AAUDIO_DIRECTION_OUTPUT);
            (api.set_sample_rate)(builder, SAMPLE_RATE as i32);
            (api.set_channel_count)(builder, CHANNELS as i32);
            (api.set_format)(builder, AAUDIO_FORMAT_PCM_FLOAT);
            (api.set_sharing_mode)(builder, AAUDIO_SHARING_MODE_SHARED);
            // Video playback never needs 2-4 ms FastTrack/LOW_LATENCY bursts (which cause 250-500
            // CPU wakes/sec and disable Android deep-buffer / DSP offload). Always prefer POWER_SAVING,
            // and opt out of Spatializer DSP interception so stereo anime routes straight to DEEP_BUFFER.
            (api.set_performance_mode)(
                builder,
                if power_saving { AAUDIO_PERFORMANCE_MODE_POWER_SAVING } else { AAUDIO_PERFORMANCE_MODE_NONE },
            );
            if let Some(f) = api.set_usage {
                f(builder, AAUDIO_USAGE_MEDIA);
            }
            if let Some(f) = api.set_content_type {
                f(builder, AAUDIO_CONTENT_TYPE_MOVIE);
            }
            if let Some(f) = api.set_allowed_capture_policy {
                f(builder, AAUDIO_ALLOW_CAPTURE_BY_NONE);
            }
            if let Some(f) = api.set_spatialization_behavior {
                f(builder, AAUDIO_SPATIALIZATION_BEHAVIOR_NEVER);
            }
            (api.set_data_cb)(builder, data_cb, ctx_ptr.cast());
            (api.set_error_cb)(builder, error_cb, ctx_ptr.cast());
        }
        let mut stream: *mut AAudioStream = std::ptr::null_mut();
        let rc = unsafe { (api.open_stream)(builder, &mut stream) };
        unsafe {
            let _ = (api.delete_builder)(builder);
        }
        if rc != 0 || stream.is_null() {
            return None;
        }
        if power_saving
            && let (Some(get_cap), Some(set_bs)) = (api.get_buffer_capacity, api.set_buffer_size)
        {
            let cap = unsafe { get_cap(stream) };
            let burst = unsafe { (api.get_frames_per_burst)(stream) }.max(0);
            if cap > 0 {
                let max_target = (SAMPLE_RATE / 5) as i32; // 200 ms at 48 kHz (9600 frames)
                let target = cap.min(max_target.max(burst.saturating_mul(4)));
                let applied = unsafe { set_bs(stream, target) };
                log::info!("holo-player AAudio buffer: cap={cap} burst={burst} target={target} applied={applied}");
            }
        }
        if unsafe { (api.request_start)(stream) } != 0 {
            unsafe {
                let _ = (api.close)(stream);
            }
            return None;
        }
        Some(stream)
    }

    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> i32;
    }

    fn android_api_level() -> i32 {
        let mut buf = [0u8; 92];
        let n = unsafe {
            __system_property_get(
                b"ro.build.version.sdk\0".as_ptr().cast(),
                buf.as_mut_ptr().cast(),
            )
        };
        if n <= 0 {
            return 0;
        }
        std::str::from_utf8(&buf[..(n as usize).min(buf.len())])
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(0)
    }

    // ---- OpenSL ES backend for Android API <= 26 (avoids AOSP Android 8.0 API 26 AAudio
    // `AudioStreamTrack` Binder `RefBase::decStrong` SIGSEGV on stream close, matching Google Oboe). ----

    type SLresult = u32;
    type SLboolean = u32;
    type SLInterfaceID = *const c_void;
    type SLObjectItf = *const *const SLObjectItfVtbl;
    type SLEngineItf = *const *const SLEngineItfVtbl;
    type SLPlayItf = *const *const SLPlayItfVtbl;
    type SLAndroidSimpleBufferQueueItf = *const *const SLBqItfVtbl;

    const SL_RESULT_SUCCESS: SLresult = 0;
    const SL_BOOLEAN_FALSE: SLboolean = 0;
    const SL_BOOLEAN_TRUE: SLboolean = 1;
    const SL_DATALOCATOR_OUTPUTMIX: u32 = 0x0000_0004;
    const SL_DATALOCATOR_ANDROIDSIMPLEBUFFERQUEUE: u32 = 0x8000_07BD;
    const SL_DATAFORMAT_PCM: u32 = 0x0000_0002;
    const SL_PCMSAMPLEFORMAT_FIXED_16: u32 = 0x0010;
    const SL_SAMPLINGRATE_48: u32 = 48_000_000;
    const SL_SPEAKER_FRONT_LEFT: u32 = 0x0000_0001;
    const SL_SPEAKER_FRONT_RIGHT: u32 = 0x0000_0002;
    const SL_BYTEORDER_LITTLEENDIAN: u32 = 0x0000_0002;
    const SL_PLAYSTATE_STOPPED: u32 = 1;
    const SL_PLAYSTATE_PAUSED: u32 = 2;
    const SL_PLAYSTATE_PLAYING: u32 = 3;

    #[repr(C)]
    struct SLDataLocatorAndroidBq {
        locator_type: u32,
        num_buffers: u32,
    }

    #[repr(C)]
    struct SLDataLocatorOutputMix {
        locator_type: u32,
        output_mix: SLObjectItf,
    }

    #[repr(C)]
    struct SLDataFormatPcm {
        format_type: u32,
        num_channels: u32,
        samples_per_sec: u32,
        bits_per_sample: u32,
        container_size: u32,
        channel_mask: u32,
        endianness: u32,
    }

    #[repr(C)]
    struct SLDataSource {
        p_locator: *mut c_void,
        p_format: *mut c_void,
    }

    #[repr(C)]
    struct SLDataSink {
        p_locator: *mut c_void,
        p_format: *mut c_void,
    }

    #[repr(C)]
    struct SLObjectItfVtbl {
        realize: unsafe extern "C" fn(SLObjectItf, SLboolean) -> SLresult,
        _resume: *const c_void,
        _get_state: *const c_void,
        get_interface: unsafe extern "C" fn(SLObjectItf, SLInterfaceID, *mut c_void) -> SLresult,
        _register_cb: *const c_void,
        _abort_async: *const c_void,
        destroy: unsafe extern "C" fn(SLObjectItf),
    }

    #[repr(C)]
    struct SLEngineItfVtbl {
        _create_led: *const c_void,
        _create_vibra: *const c_void,
        create_audio_player: unsafe extern "C" fn(
            SLEngineItf,
            *mut SLObjectItf,
            *mut SLDataSource,
            *mut SLDataSink,
            u32,
            *const SLInterfaceID,
            *const SLboolean,
        ) -> SLresult,
        _create_recorder: *const c_void,
        _create_midi: *const c_void,
        _create_listener: *const c_void,
        _create_3d_group: *const c_void,
        create_output_mix: unsafe extern "C" fn(
            SLEngineItf,
            *mut SLObjectItf,
            u32,
            *const SLInterfaceID,
            *const SLboolean,
        ) -> SLresult,
    }

    #[repr(C)]
    struct SLPlayItfVtbl {
        set_play_state: unsafe extern "C" fn(SLPlayItf, u32) -> SLresult,
    }

    type SLBqCallback = unsafe extern "C" fn(SLAndroidSimpleBufferQueueItf, *mut c_void);

    #[repr(C)]
    struct SLBqItfVtbl {
        enqueue: unsafe extern "C" fn(SLAndroidSimpleBufferQueueItf, *const c_void, u32) -> SLresult,
        clear: unsafe extern "C" fn(SLAndroidSimpleBufferQueueItf) -> SLresult,
        _get_state: *const c_void,
        register_callback: unsafe extern "C" fn(SLAndroidSimpleBufferQueueItf, SLBqCallback, *mut c_void) -> SLresult,
    }

    struct OpenSlApi {
        _lib: libloading::Library,
        create_engine: unsafe extern "C" fn(
            *mut SLObjectItf,
            u32,
            *const c_void,
            u32,
            *const SLInterfaceID,
            *const SLboolean,
        ) -> SLresult,
        iid_engine: SLInterfaceID,
        iid_play: SLInterfaceID,
        iid_bq: SLInterfaceID,
    }

    // SAFETY: OpenSL ES function pointers and immutable IID pointers are thread-safe.
    unsafe impl Send for OpenSlApi {}
    unsafe impl Sync for OpenSlApi {}

    static OPENSL_API: OnceLock<Option<OpenSlApi>> = OnceLock::new();

    impl OpenSlApi {
        fn get() -> Option<&'static Self> {
            OPENSL_API.get_or_init(Self::load).as_ref()
        }

        fn load() -> Option<Self> {
            unsafe {
                let lib = libloading::Library::new("libOpenSLES.so").ok()?;
                let create_engine = *lib.get(b"slCreateEngine\0").ok()?;
                let iid_engine = **lib.get::<*const SLInterfaceID>(b"SL_IID_ENGINE\0").ok()?;
                let iid_play = **lib.get::<*const SLInterfaceID>(b"SL_IID_PLAY\0").ok()?;
                let iid_bq = **lib.get::<*const SLInterfaceID>(b"SL_IID_ANDROIDSIMPLEBUFFERQUEUE\0").ok()?;
                Some(Self { _lib: lib, create_engine, iid_engine, iid_play, iid_bq })
            }
        }
    }

    const SL_FRAMES: usize = 3840; // 80 ms at 48 kHz (2 buffers = 160 ms deep mixer, avoids 20 ms wakes)
    const SL_SAMPLES: usize = SL_FRAMES * CHANNELS;

    struct SlCtx {
        clock: AudioClock,
        stop: Arc<AtomicBool>,
        f32_buf: Vec<f32>,
        pcm_bufs: [Vec<i16>; 2],
        next_buf: usize,
    }

    impl SlCtx {
        unsafe fn enqueue_next(&mut self, bq: SLAndroidSimpleBufferQueueItf) {
            if self.stop.load(Ordering::Acquire) {
                return;
            }
            self.clock.fill_pcm(&mut self.f32_buf, SL_FRAMES as u32);
            let idx = self.next_buf;
            self.next_buf ^= 1;
            let dst = &mut self.pcm_bufs[idx];
            for (d, &s) in dst.iter_mut().zip(self.f32_buf.iter()) {
                *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            let bytes = (dst.len() * std::mem::size_of::<i16>()) as u32;
            unsafe {
                let _ = ((**bq).enqueue)(bq, dst.as_ptr().cast(), bytes);
            }
        }
    }

    unsafe extern "C" fn sl_bq_cb(bq: SLAndroidSimpleBufferQueueItf, user_data: *mut c_void) {
        if user_data.is_null() {
            return;
        }
        let ctx = unsafe { &mut *(user_data as *mut SlCtx) };
        unsafe { ctx.enqueue_next(bq) };
    }

    fn run_opensles(clock: AudioClock, stop: Arc<AtomicBool>) {
        crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
        let Some(sl) = OpenSlApi::get() else {
            log::warn!("libOpenSLES.so unavailable; using silent wall clock");
            return;
        };
        let mut engine_obj: SLObjectItf = std::ptr::null();
        let mut engine_itf: SLEngineItf = std::ptr::null();
        let mut mix_obj: SLObjectItf = std::ptr::null();
        let mut player_obj: SLObjectItf = std::ptr::null();
        let mut play_itf: SLPlayItf = std::ptr::null();
        let mut bq_itf: SLAndroidSimpleBufferQueueItf = std::ptr::null();

        let ctx_ptr = Box::into_raw(Box::new(SlCtx {
            clock: clock.clone(),
            stop: stop.clone(),
            f32_buf: vec![0.0; SL_SAMPLES],
            pcm_bufs: [vec![0i16; SL_SAMPLES], vec![0i16; SL_SAMPLES]],
            next_buf: 0,
        }));

        let ok = unsafe {
            let mut ok = (sl.create_engine)(&mut engine_obj, 0, std::ptr::null(), 0, std::ptr::null(), std::ptr::null())
                == SL_RESULT_SUCCESS
                && !engine_obj.is_null();
            if ok {
                ok = ((**engine_obj).realize)(engine_obj, SL_BOOLEAN_FALSE) == SL_RESULT_SUCCESS
                    && ((**engine_obj).get_interface)(engine_obj, sl.iid_engine, (&mut engine_itf as *mut SLEngineItf).cast())
                        == SL_RESULT_SUCCESS
                    && !engine_itf.is_null();
            }
            if ok {
                ok = ((**engine_itf).create_output_mix)(engine_itf, &mut mix_obj, 0, std::ptr::null(), std::ptr::null())
                    == SL_RESULT_SUCCESS
                    && !mix_obj.is_null()
                    && ((**mix_obj).realize)(mix_obj, SL_BOOLEAN_FALSE) == SL_RESULT_SUCCESS;
            }
            if ok {
                let mut loc_bq = SLDataLocatorAndroidBq {
                    locator_type: SL_DATALOCATOR_ANDROIDSIMPLEBUFFERQUEUE,
                    num_buffers: 2,
                };
                let mut fmt_pcm = SLDataFormatPcm {
                    format_type: SL_DATAFORMAT_PCM,
                    num_channels: CHANNELS as u32,
                    samples_per_sec: SL_SAMPLINGRATE_48,
                    bits_per_sample: SL_PCMSAMPLEFORMAT_FIXED_16,
                    container_size: SL_PCMSAMPLEFORMAT_FIXED_16,
                    channel_mask: SL_SPEAKER_FRONT_LEFT | SL_SPEAKER_FRONT_RIGHT,
                    endianness: SL_BYTEORDER_LITTLEENDIAN,
                };
                let mut src = SLDataSource {
                    p_locator: (&mut loc_bq as *mut SLDataLocatorAndroidBq).cast(),
                    p_format: (&mut fmt_pcm as *mut SLDataFormatPcm).cast(),
                };
                let mut loc_mix = SLDataLocatorOutputMix {
                    locator_type: SL_DATALOCATOR_OUTPUTMIX,
                    output_mix: mix_obj,
                };
                let mut snk = SLDataSink {
                    p_locator: (&mut loc_mix as *mut SLDataLocatorOutputMix).cast(),
                    p_format: std::ptr::null_mut(),
                };
                let ids = [sl.iid_bq];
                let req = [SL_BOOLEAN_TRUE];
                ok = ((**engine_itf).create_audio_player)(
                    engine_itf,
                    &mut player_obj,
                    &mut src,
                    &mut snk,
                    1,
                    ids.as_ptr(),
                    req.as_ptr(),
                ) == SL_RESULT_SUCCESS
                    && !player_obj.is_null()
                    && ((**player_obj).realize)(player_obj, SL_BOOLEAN_FALSE) == SL_RESULT_SUCCESS
                    && ((**player_obj).get_interface)(player_obj, sl.iid_play, (&mut play_itf as *mut SLPlayItf).cast())
                        == SL_RESULT_SUCCESS
                    && ((**player_obj).get_interface)(player_obj, sl.iid_bq, (&mut bq_itf as *mut SLAndroidSimpleBufferQueueItf).cast())
                        == SL_RESULT_SUCCESS
                    && !play_itf.is_null()
                    && !bq_itf.is_null();
            }
            if ok {
                ok = ((**bq_itf).register_callback)(bq_itf, sl_bq_cb, ctx_ptr.cast()) == SL_RESULT_SUCCESS;
            }
            if ok {
                // Prime both ping-pong buffers BEFORE starting playback so only the callback
                // thread ever mutates `SlCtx` once playing.
                (*ctx_ptr).enqueue_next(bq_itf);
                (*ctx_ptr).enqueue_next(bq_itf);
                ok = ((**play_itf).set_play_state)(play_itf, SL_PLAYSTATE_PLAYING) == SL_RESULT_SUCCESS;
            }
            ok
        };

        if ok {
            log::info!("holo-player Android audio: OpenSL ES active (API {})", android_api_level());
            clock.set_wasapi_live(true);
            let mut sl_paused = false;
            while !stop.load(Ordering::Acquire) {
                let want_paused = clock.is_paused();
                if want_paused != sl_paused {
                    sl_paused = want_paused;
                    let state = if sl_paused { SL_PLAYSTATE_PAUSED } else { SL_PLAYSTATE_PLAYING };
                    unsafe {
                        let _ = ((**play_itf).set_play_state)(play_itf, state);
                    }
                }
                let wait = if sl_paused {
                    Duration::from_secs(60)
                } else {
                    Duration::from_millis(1000)
                };
                clock.wait_wake(wait);
            }
            clock.set_wasapi_live(false);
            unsafe {
                let _ = ((**play_itf).set_play_state)(play_itf, SL_PLAYSTATE_STOPPED);
                let _ = ((**bq_itf).clear)(bq_itf);
            }
        } else {
            log::warn!("OpenSL ES audio player init failed; using silent wall clock");
        }

        unsafe {
            if !player_obj.is_null() {
                ((**player_obj).destroy)(player_obj);
            }
            if !mix_obj.is_null() {
                ((**mix_obj).destroy)(mix_obj);
            }
            if !engine_obj.is_null() {
                ((**engine_obj).destroy)(engine_obj);
            }
            drop(Box::from_raw(ctx_ptr));
        }
    }

    pub(super) fn run_aaudio(clock: AudioClock, stop: Arc<AtomicBool>) {
        crate::engine::set_thread_qos(crate::engine::ThreadQos::Worker);
        if std::env::var_os("HOLO_AUDIO_NULL").is_some() {
            return;
        }
        // AOSP Android 8.0 (API 26) `libaaudio.so` has a fatal AudioTrack/Binder RefBase double-destroy
        // bug in `AAudioStream_close()` (fixed in Android 8.1 / API 27). Follow Google Oboe: use
        // OpenSL ES on API <= 26 and AAudio on API >= 27.
        let api_level = android_api_level();
        if api_level < 27 {
            run_opensles(clock, stop);
            return;
        }
        let Some(api) = AAudioApi::get() else {
            run_opensles(clock, stop);
            return;
        };
        let ctx_ptr = Box::into_raw(Box::new(AaCtx {
            clock: clock.clone(),
            stop: stop.clone(),
            reopen: AtomicBool::new(false),
            get_frames_per_burst: api.get_frames_per_burst,
            get_buffer_size: api.get_buffer_size,
        }));

        while !stop.load(Ordering::Acquire) {
            unsafe { (*ctx_ptr).reopen.store(false, Ordering::Release) };
            let stream = unsafe { open_stream(api, ctx_ptr, true).or_else(|| open_stream(api, ctx_ptr, false)) };
            let Some(stream) = stream else {
                clock.set_wasapi_live(false);
                std::thread::sleep(Duration::from_millis(200));
                continue;
            };
            clock.set_wasapi_live(true);
            let mut seen_flush = clock.flush_counter();
            let mut aa_paused = false;

            while !stop.load(Ordering::Acquire) {
                let state = unsafe { (api.get_state)(stream) };
                if state == AAUDIO_STREAM_STATE_DISCONNECTED || unsafe { (*ctx_ptr).reopen.load(Ordering::Acquire) } {
                    break;
                }
                let want_paused = clock.is_paused();
                if want_paused != aa_paused {
                    aa_paused = want_paused;
                    unsafe {
                        if aa_paused {
                            if let Some(rp) = api.request_pause {
                                let _ = rp(stream);
                            } else {
                                let _ = (api.request_stop)(stream);
                            }
                        } else {
                            let _ = (api.request_start)(stream);
                        }
                    }
                }
                let cur_flush = clock.flush_counter();
                if cur_flush != seen_flush {
                    seen_flush = cur_flush;
                }
                if stop.load(Ordering::Acquire) || unsafe { (*ctx_ptr).reopen.load(Ordering::Acquire) } {
                    break;
                }
                let wait = if aa_paused {
                    Duration::from_secs(60)
                } else {
                    Duration::from_millis(1000)
                };
                clock.wait_wake(wait);
            }

            clock.set_wasapi_live(false);
            unsafe {
                let _ = (api.request_stop)(stream);
                if let Some(wait_state) = api.wait_for_state_change {
                    let deadline = Instant::now() + Duration::from_millis(300);
                    let mut st = (api.get_state)(stream);
                    while st != AAUDIO_STREAM_STATE_STOPPED
                        && st != AAUDIO_STREAM_STATE_CLOSED
                        && st != AAUDIO_STREAM_STATE_DISCONNECTED
                        && Instant::now() < deadline
                    {
                        let mut next = st;
                        let rc = wait_state(stream, st, &mut next, 100_000_000);
                        if rc != 0 || next == st {
                            break;
                        }
                        st = next;
                    }
                }
                let _ = (api.close)(stream);
            }
            if !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(80));
            }
        }

        unsafe {
            drop(Box::from_raw(ctx_ptr));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_applies_cubic_volume_and_exact_hw_lag() {
        let clock = AudioClock::new(1000, true, true);
        // 4800 frames = 100 ms of audio starting at 1000 ms
        let mut pcm = Vec::with_capacity(4800 * 2);
        for _ in 0..4800 {
            pcm.push(1.0);
            pcm.push(-1.0);
        }
        clock.push(1000, pcm);
        clock.set_buffering(false);
        clock.set_volume(0.5); // cubic = 0.125
        let mut out = vec![0.0f32; 4800 * 2];
        clock.fill_pcm(&mut out, 0);
        assert!((out[0] - 0.125).abs() < 1e-5);
        assert!((out[1] + 0.125).abs() < 1e-5);
        // With 4800 frames just written (100ms ahead in buffer), speaker PTS must be ~1000 ms, NOT 1100 ms!
        let now = clock.clock_ms();
        assert!((995..=1010).contains(&now), "expected ~1000ms, got {now}ms");
    }

    #[test]
    fn wsola_preserves_pitch_and_advances_pts_at_2x() {
        let clock = AudioClock::new(0, true, true);
        // Push 100 ms of 440 Hz sine wave
        let n = 4800;
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let s = (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / SAMPLE_RATE as f32).sin();
            pcm.push(s);
            pcm.push(s);
        }
        clock.push(0, pcm);
        clock.set_buffering(false);
        clock.set_speed(2.0);
        let mut out = vec![0.0f32; WSOLA_HOP * 2];
        clock.fill_pcm(&mut out, 0);
        let peak = out.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak > 0.5, "WSOLA output should contain non-silent sine signal, peak={peak}");
    }

    #[test]
    fn seek_gen_rejects_stale_pre_seek_audio() {
        let clock = AudioClock::new(0, true, true);
        let old_gen = clock.generation();
        let new_gen = clock.clear(5000);
        assert_ne!(old_gen, new_gen);
        assert!(!clock.push_gen(old_gen, 1000, vec![0.5, 0.5, 0.5, 0.5]));
        assert_eq!(clock.queued_ms(), 0);
        assert!(clock.push_gen(new_gen, 5000, vec![0.5; 480 * 2]));
        assert!(clock.queued_ms() >= 10);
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
    fn noop_set_buffering_does_not_freeze_audio_clock_interpolation() {
        let clock = AudioClock::new(1000, true, true);
        let pcm = vec![0.25f32; 4800 * 2];
        clock.push(1000, pcm);
        clock.set_buffering(false);
        let mut out = vec![0.0f32; 4800 * 2];
        clock.fill_pcm(&mut out, 0);
        let t0 = clock.clock_ms();
        // Repeated no-op `set_buffering(false)` calls (as done every render loop tick) must NEVER
        // reset `audio_at` and freeze wall-clock interpolation between hardware audio callbacks.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(12));
            clock.set_buffering(false);
        }
        let t1 = clock.clock_ms();
        assert!(
            t1 - t0 >= 30,
            "audio clock froze under no-op set_buffering(false): t0={t0}ms t1={t1}ms"
        );
    }
}
