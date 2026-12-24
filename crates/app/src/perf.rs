//! Frame timing for the drawing thread, for measuring on a phone. Off unless the system
//! property `debug.holo.perf` is `1` (`adb shell setprop debug.holo.perf 1`; read again once a
//! second, so no restart is needed). Off, every call is one branch on a bool.
//!
//! Log lines (tag HoloManga):
//! - `PERF slow ...`: any loop turn over 12 ms from waking to the end of its work, with the time
//!   of each part and the messages it handled.
//! - `PERF lock ...`: the drawing thread waited over 2 ms for the message queue.
//! - `PERF win ...`: every 5 s while frames are drawn: how many, how many over 12/16.7/33 ms,
//!   the worst, refreshes missed in glides, and the message kinds that cost the most.

use std::time::{Duration, Instant};

/// The parts of one loop turn, in order.
#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Msgs = 0,
    Cmds = 1,
    Covers = 2,
    Step = 3,
    Draw = 4,
    Swap = 5,
}

const PHASES: [&str; 6] = ["msgs", "cmds", "covers", "step", "draw", "swap"];
const SLOW: Duration = Duration::from_millis(12);
const LOCK_SLOW: Duration = Duration::from_millis(2);
const WINDOW: Duration = Duration::from_secs(5);

#[derive(Default)]
struct KindSum {
    n: u32,
    total: Duration,
    max: Duration,
}

pub(crate) struct Perf {
    on: bool,
    checked: Option<Instant>,
    // This turn.
    start: Option<Instant>,
    start_mono_ns: i64,
    mark: Option<Instant>,
    phase: [Duration; 6],
    lock_wait: Duration,
    msgs: Vec<(&'static str, Duration, String)>,
    // The window.
    win_start: Option<Instant>,
    frames: u32,
    glide_frames: u32,
    over12: u32,
    over16: u32,
    over33: u32,
    worst: Duration,
    worst_phase: [Duration; 6],
    missed: u32,
    last_vsync: Option<i64>,
    kinds: Vec<(&'static str, KindSum)>,
    phase_sum: [Duration; 6],
    // From the display's frame time to the turn's start, in glides.
    late_max: i64,
    late_over8: u32,
}

/// The monotonic clock in nanoseconds, the clock Choreographer's frame times use.
fn mono_ns() -> i64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64
}

fn prop_on() -> bool {
    let mut buf = [0u8; 92];
    let n = unsafe { libc::__system_property_get(c"debug.holo.perf".as_ptr(), buf.as_mut_ptr().cast()) };
    n > 0 && buf[0] == b'1'
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

impl Perf {
    pub(crate) fn new() -> Self {
        Self {
            on: false,
            checked: None,
            start: None,
            start_mono_ns: 0,
            mark: None,
            phase: [Duration::ZERO; 6],
            lock_wait: Duration::ZERO,
            msgs: Vec::new(),
            win_start: None,
            frames: 0,
            glide_frames: 0,
            over12: 0,
            over16: 0,
            over33: 0,
            worst: Duration::ZERO,
            worst_phase: [Duration::ZERO; 6],
            missed: 0,
            last_vsync: None,
            kinds: Vec::new(),
            phase_sum: [Duration::ZERO; 6],
            late_max: 0,
            late_over8: 0,
        }
    }

    /// Reads the switch again once a second.
    pub(crate) fn poll_switch(&mut self) {
        let now = Instant::now();
        if self.checked.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
            return;
        }
        self.checked = Some(now);
        let on = prop_on();
        if on != self.on {
            log::info!("PERF timing {}", if on { "on" } else { "off" });
            self.on = on;
            self.win_start = None;
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// A clock reading, only when timing is on.
    pub(crate) fn now(&self) -> Option<Instant> {
        self.on.then(Instant::now)
    }

    /// The queue lock was taken; `asked` is when it was asked for.
    pub(crate) fn lock_taken(&mut self, asked: Option<Instant>) {
        let Some(a) = asked else { return };
        let w = a.elapsed();
        self.lock_wait += w;
        if w >= LOCK_SLOW {
            log::info!("PERF lock queue waited {:.1}ms", ms(w));
        }
    }

    /// The loop woke with its messages: the turn starts.
    pub(crate) fn begin(&mut self) {
        if !self.on {
            return;
        }
        let now = Instant::now();
        self.start = Some(now);
        self.start_mono_ns = mono_ns();
        self.mark = Some(now);
        self.phase = [Duration::ZERO; 6];
        self.msgs.clear();
    }

    /// One message was handled; `t` is when it began. `note` adds detail (only kept for slow ones).
    pub(crate) fn msg(&mut self, kind: &'static str, t: Option<Instant>, note: impl FnOnce() -> String) {
        let Some(t) = t else { return };
        let d = t.elapsed();
        if d >= Duration::from_millis(1) {
            self.msgs.push((kind, d, note()));
        } else if let Some(m) = self.msgs.iter_mut().find(|m| m.0 == kind && m.2.is_empty()) {
            m.1 += d;
        } else {
            self.msgs.push((kind, d, String::new()));
        }
        match self.kinds.iter_mut().find(|k| k.0 == kind) {
            Some((_, s)) => {
                s.n += 1;
                s.total += d;
                s.max = s.max.max(d);
            }
            None => self.kinds.push((kind, KindSum { n: 1, total: d, max: d })),
        }
    }

    /// The part `p` ends now (it began where the last one ended).
    pub(crate) fn phase(&mut self, p: Phase) {
        let Some(m) = self.mark else { return };
        if !self.on {
            return;
        }
        let now = Instant::now();
        self.phase[p as usize] += now.duration_since(m);
        self.mark = Some(now);
    }

    /// The turn is over. `drew`: a picture was swapped; `glide`: it was a stepped glide frame
    /// with this display frame time; `period_ns`: the refresh period; `checking`: a library check runs.
    pub(crate) fn end(&mut self, drew: bool, glide_vsync: Option<i64>, period_ns: i64, checking: bool) {
        if !self.on {
            return;
        }
        let Some(start) = self.start.take() else { return };
        let now = Instant::now();
        let total = now.duration_since(start);
        // Counted only between two glide frames in a row: the first after a rest has an old frame time.
        let late = match (glide_vsync, self.last_vsync) {
            (Some(v), Some(_)) => self.start_mono_ns - v,
            _ => 0,
        };
        self.late_max = self.late_max.max(late);
        self.late_over8 += (late > 8_000_000) as u32;
        if let Some(v) = glide_vsync {
            if let Some(last) = self.last_vsync {
                let gap = v - last;
                if period_ns > 0 && gap > period_ns + period_ns / 2 && gap < 1_000_000_000 {
                    self.missed += ((gap + period_ns / 2) / period_ns - 1) as u32;
                }
            }
            self.last_vsync = Some(v);
            self.glide_frames += 1;
        } else {
            self.last_vsync = None;
        }
        if total >= SLOW {
            let mut line = format!(
                "PERF slow {:.1}ms drew={} glide={} late={:.1} check={} lock={:.1}",
                ms(total),
                drew as u8,
                glide_vsync.is_some() as u8,
                late as f64 / 1e6,
                checking as u8,
                ms(self.lock_wait)
            );
            for (i, name) in PHASES.iter().enumerate() {
                line.push_str(&format!(" {name}={:.1}", ms(self.phase[i])));
            }
            line.push_str(" |");
            for (k, d, note) in &self.msgs {
                if note.is_empty() {
                    line.push_str(&format!(" {k}:{:.1}", ms(*d)));
                } else {
                    line.push_str(&format!(" {k}({note}):{:.1}", ms(*d)));
                }
            }
            log::info!("{line}");
        }
        self.lock_wait = Duration::ZERO;
        if !drew {
            return;
        }
        let ws = *self.win_start.get_or_insert(now);
        self.frames += 1;
        self.over12 += (total >= SLOW) as u32;
        self.over16 += (total >= Duration::from_micros(16_700)) as u32;
        self.over33 += (total >= Duration::from_micros(33_300)) as u32;
        for i in 0..6 {
            self.phase_sum[i] += self.phase[i];
        }
        if total > self.worst {
            self.worst = total;
            self.worst_phase = self.phase;
        }
        if now.duration_since(ws) >= WINDOW {
            let (rh, rb, rm) = manga_ui::draw_ui::take_retained_stats();
            let mut line = format!(
                "PERF win {:.1}s check={} frames={} glide={} over12={} over16={} over33={} worst={:.1} missed_refresh={} late_max={:.1} late_over8={} retained={}/{}/{} sum:",
                ms(now.duration_since(ws)) / 1000.0,
                checking as u8,
                self.frames,
                self.glide_frames,
                self.over12,
                self.over16,
                self.over33,
                ms(self.worst),
                self.missed,
                self.late_max as f64 / 1e6,
                self.late_over8,
                rh,
                rb,
                rm,
            );
            for (i, name) in PHASES.iter().enumerate() {
                line.push_str(&format!(" {name}={:.0}", ms(self.phase_sum[i])));
            }
            line.push_str(" worst:");
            for (i, name) in PHASES.iter().enumerate() {
                line.push_str(&format!(" {name}={:.1}", ms(self.worst_phase[i])));
            }
            self.kinds.sort_by(|a, b| b.1.total.cmp(&a.1.total));
            line.push_str(" |");
            for (k, s) in self.kinds.iter().take(6) {
                line.push_str(&format!(" {k} n={} sum={:.1} max={:.1};", s.n, ms(s.total), ms(s.max)));
            }
            log::info!("{line}");
            self.win_start = None;
            self.frames = 0;
            self.glide_frames = 0;
            self.over12 = 0;
            self.over16 = 0;
            self.over33 = 0;
            self.worst = Duration::ZERO;
            self.missed = 0;
            self.late_max = 0;
            self.late_over8 = 0;
            self.kinds.clear();
            self.phase_sum = [Duration::ZERO; 6];
        }
    }
}
