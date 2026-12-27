//! The script file runner (`--script-file=PATH`): steps that act by NAME on what the page drew.
//! This part holds no UIKit: it is told what is on screen and says what to do next, so it can be
//! tested anywhere. The app (app.rs) carries the actions out and writes the results file.

use crate::script::{Dir, Step};
use manga_core::ui::ui_script::{self, Shown};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Something for the app to do.
#[derive(Debug, PartialEq)]
pub enum Act {
    Tap(f32, f32),
    Long(f32, f32),
    Swipe { from: (f32, f32), to: (f32, f32) },
    Type { text: String, submit: bool },
    Back,
    Shot(String),
    Dump(String, String),
    Restore(String),
}

pub struct Runner {
    steps: VecDeque<(usize, Step)>,
    /// Result lines not yet written.
    pub out: Vec<String>,
    pub pass: usize,
    pub fail: usize,
    pub finished: bool,
    ready_at: Instant,
    wait_since: Option<Instant>,
    /// The words on screen last time, and since when they have stayed the same.
    last_shown: Vec<String>,
    still_since: Instant,
}

/// After an action the page is given this long (and one new picture) before the next step reads it.
const SETTLE: Duration = Duration::from_millis(450);
const IDLE: Duration = Duration::from_millis(900);

impl Runner {
    pub fn new(steps: Vec<Step>, now: Instant) -> Runner {
        Runner { steps: steps.into_iter().enumerate().map(|(i, s)| (i + 1, s)).collect(), out: Vec::new(), pass: 0, fail: 0, finished: false, ready_at: now + Duration::from_millis(1500), wait_since: None, last_shown: Vec::new(), still_since: now }
    }

    /// Milliseconds remaining until the script's current `wait` expires (`None` when ready to act
    /// or waiting on screen content), allowing `CADisplayLink` to pause cleanly during script waits.
    pub fn wake_in_ms(&self, now: Instant) -> Option<u64> {
        if self.finished {
            return None;
        }
        (now < self.ready_at).then(|| self.ready_at.duration_since(now).as_millis().max(1) as u64)
    }

    fn ok(&mut self, n: usize, what: &str) {
        self.pass += 1;
        self.out.push(format!("PASS step {n}: {what}"));
    }

    fn bad(&mut self, n: usize, what: &str, why: &str) {
        self.fail += 1;
        self.out.push(format!("FAIL step {n}: {what}: {why}"));
    }

    fn finish(&mut self) {
        self.finished = true;
        self.out.push(format!("SCRIPT DONE pass={} fail={}", self.pass, self.fail));
    }

    /// The next thing to do, given what is on screen now (pixels) and the screen's size.
    /// `drawn` says a picture has been drawn since the last action.
    pub fn next(&mut self, now: Instant, shown: &[Shown], screen: (f32, f32), drawn: bool) -> Option<Act> {
        if self.finished {
            return None;
        }
        let words: Vec<String> = shown.iter().map(|s| format!("{}@{:.0},{:.0}", s.text, s.x, s.y)).collect();
        if words != self.last_shown {
            self.last_shown = words;
            self.still_since = now;
        }
        loop {
            if now < self.ready_at || !drawn {
                return None;
            }
            let Some((n, step)) = self.steps.front().cloned() else {
                self.finish();
                return None;
            };
            let act = match &step {
                Step::Wait(ms) => {
                    self.steps.pop_front();
                    self.ready_at = now + Duration::from_millis(*ms);
                    return None;
                }
                Step::Note(t) => {
                    self.out.push(format!("NOTE step {n}: {t}"));
                    self.steps.pop_front();
                    continue;
                }
                Step::WaitIdle => {
                    if now.duration_since(self.still_since) >= IDLE {
                        self.steps.pop_front();
                        self.ok(n, "wait-idle");
                    }
                    return None;
                }
                Step::WaitFor { name, secs } => {
                    if ui_script::find(shown, name, None).is_ok() || shown.iter().any(|s| s.text.to_lowercase().contains(&name.to_lowercase())) {
                        self.steps.pop_front();
                        self.wait_since = None;
                        self.ok(n, &format!("wait-for {name:?}"));
                        continue;
                    }
                    let since = *self.wait_since.get_or_insert(now);
                    if now.duration_since(since) >= Duration::from_secs(*secs) {
                        self.bad(n, &format!("wait-for {name:?}"), &format!("not there after {secs} s; on screen:\n{}", ui_script::listing(shown)));
                        self.abort();
                    }
                    return None;
                }
                Step::WaitGone { name, secs } => {
                    if !shown.iter().any(|s| s.text.to_lowercase().contains(&name.to_lowercase())) {
                        self.steps.pop_front();
                        self.wait_since = None;
                        self.ok(n, &format!("wait-gone {name:?}"));
                        continue;
                    }
                    let since = *self.wait_since.get_or_insert(now);
                    if now.duration_since(since) >= Duration::from_secs(*secs) {
                        self.bad(n, &format!("wait-gone {name:?}"), &format!("still on screen after {secs} s"));
                        self.abort();
                    }
                    return None;
                }
                Step::Expect(name) => {
                    let there = shown.iter().any(|s| s.text.to_lowercase().contains(&name.to_lowercase()));
                    self.steps.pop_front();
                    if there {
                        self.ok(n, &format!("expect {name:?}"));
                    } else {
                        self.bad(n, &format!("expect {name:?}"), &format!("not on screen:\n{}", ui_script::listing(shown)));
                    }
                    continue;
                }
                Step::ExpectNo(name) => {
                    let there = shown.iter().any(|s| s.text.to_lowercase().contains(&name.to_lowercase()));
                    self.steps.pop_front();
                    if !there {
                        self.ok(n, &format!("expect-no {name:?}"));
                    } else {
                        self.bad(n, &format!("expect-no {name:?}"), "it is on screen");
                    }
                    continue;
                }
                Step::TapName { name, nth } => match ui_script::find(shown, name, *nth) {
                    Ok(t) => {
                        let (x, y) = t.centre();
                        self.ok(n, &format!("tap {name:?} at {x:.0},{y:.0}"));
                        Act::Tap(x, y)
                    }
                    Err(e) => {
                        self.bad(n, &format!("tap {name:?}"), &e);
                        self.abort();
                        return None;
                    }
                },
                Step::TapAt(fx, fy) => {
                    self.ok(n, &format!("tap-at {fx},{fy}"));
                    Act::Tap(fx * screen.0, fy * screen.1)
                }
                Step::LongName { name } => match ui_script::find(shown, name, None) {
                    Ok(t) => {
                        let (x, y) = t.centre();
                        self.ok(n, &format!("long-press {name:?}"));
                        Act::Long(x, y)
                    }
                    Err(e) => {
                        self.bad(n, &format!("long-press {name:?}"), &e);
                        self.abort();
                        return None;
                    }
                },
                Step::Swipe { dir, area } => {
                    let (cx, cy) = match area {
                        None => (screen.0 * 0.5, screen.1 * 0.5),
                        Some(a) => match ui_script::find(shown, a, None) {
                            Ok(t) => t.centre(),
                            Err(e) => {
                                self.bad(n, &format!("swipe in {a:?}"), &e);
                                self.abort();
                                return None;
                            }
                        },
                    };
                    let (dx, dy) = match dir {
                        Dir::Up => (0.0, -0.25),
                        Dir::Down => (0.0, 0.25),
                        Dir::Left => (-0.3, 0.0),
                        Dir::Right => (0.3, 0.0),
                    };
                    let (hx, hy) = (screen.0 * dx * 0.5, screen.1 * dy * 0.5);
                    self.ok(n, &format!("swipe {dir:?}"));
                    Act::Swipe { from: (cx - hx, cy - hy), to: (cx + hx, cy + hy) }
                }
                Step::Type { text, submit } => {
                    self.ok(n, &format!("type {text:?}"));
                    Act::Type { text: text.clone(), submit: *submit }
                }
                Step::Back => {
                    self.ok(n, "back");
                    Act::Back
                }
                Step::Shot(name) => {
                    self.ok(n, &format!("shot {name}"));
                    Act::Shot(name.clone())
                }
                Step::Dump(name) => {
                    self.ok(n, &format!("dump {name}"));
                    Act::Dump(name.clone(), ui_script::listing(shown))
                }
                Step::RestoreFile(name) => {
                    self.ok(n, &format!("restore-file {name}"));
                    Act::Restore(name.clone())
                }
                // The older coordinate steps are for `--script=`, not for files.
                _ => {
                    self.steps.pop_front();
                    continue;
                }
            };
            self.steps.pop_front();
            self.ready_at = now + SETTLE;
            self.still_since = now;
            return Some(act);
        }
    }

    fn abort(&mut self) {
        self.steps.clear();
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::parse_file;

    fn on(words: &[&str]) -> Vec<Shown> {
        words.iter().enumerate().map(|(i, w)| Shown { text: w.to_string(), x: i as f32 * 100.0, y: 50.0, w: 80.0, h: 20.0 }).collect()
    }

    fn run(script: &str, shown: &[Shown]) -> (Vec<Act>, Runner) {
        let t0 = Instant::now();
        let mut r = Runner::new(parse_file(script).unwrap(), t0);
        let mut acts = Vec::new();
        for ms in (1600..40_000).step_by(500) {
            if let Some(a) = r.next(t0 + Duration::from_millis(ms), shown, (400.0, 800.0), true) {
                acts.push(a);
            }
            if r.finished {
                break;
            }
        }
        (acts, r)
    }

    #[test]
    fn tap_by_name_touches_the_middle_of_the_words_and_reports() {
        let (acts, r) = run("tap \"Browse\"\nexpect \"Library\"\nexpect-no \"Retry\"", &on(&["Library", "Browse"]));
        assert_eq!(acts, vec![Act::Tap(140.0, 60.0)]);
        assert_eq!((r.pass, r.fail), (3, 0));
        assert!(r.out.last().unwrap().contains("SCRIPT DONE pass=3 fail=0"));
    }

    #[test]
    fn a_tap_on_something_that_is_not_there_fails_loudly_and_stops() {
        let (acts, r) = run("tap \"History\"\ntap \"Library\"", &on(&["Library", "Browse"]));
        assert!(acts.is_empty());
        assert_eq!((r.pass, r.fail), (0, 1));
        assert!(r.out[0].contains("FAIL step 1") && r.out[0].contains("\"Browse\""), "{:?}", r.out);
    }

    #[test]
    fn a_failed_expect_is_recorded_and_the_script_goes_on() {
        let (_, r) = run("expect \"Nope\"\nexpect \"Library\"", &on(&["Library"]));
        assert_eq!((r.pass, r.fail), (1, 1));
    }

    #[test]
    fn wait_for_gives_up_after_its_time() {
        let (_, r) = run("wait-for \"Nope\" 3", &on(&["Library"]));
        assert_eq!(r.fail, 1);
        assert!(r.out[0].contains("not there after 3 s"));
    }

    #[test]
    fn a_swipe_goes_through_the_named_area_in_the_asked_direction() {
        let (acts, _) = run("swipe up in \"Library\"", &on(&["Library"]));
        match &acts[0] {
            Act::Swipe { from, to } => assert!(from.1 > to.1 && (from.0 - to.0).abs() < 0.1 && (from.0 - 40.0).abs() < 0.1),
            a => panic!("{a:?}"),
        }
    }
}
