//! What the computer's add-ons share: reporting how far a download is (a few times a second,
//! from the bytes that really arrived), stopping one, and measuring what an add-on takes.

use crate::host::{AddonNews, Msg, Sender};
use manga_core::addons::{Addon, PackPart};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The reason a download stopped because the person pressed Cancel.
pub const CANCELLED: &str = "cancelled";

/// How often a download says how far it is.
const EVERY: Duration = Duration::from_millis(120);

/// Lets a download report bytes no more than a few times a second, and the last count always.
pub struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    pub fn new() -> Throttle {
        Throttle { last: None }
    }

    /// True when it is time to report (the first count, then every 120 ms), or when `done`
    /// is the whole.
    pub fn due(&mut self, done: u64, total: u64) -> bool {
        let now = Instant::now();
        let end = total > 0 && done >= total;
        if end || self.last.is_none_or(|t| now.duration_since(t) >= EVERY) {
            self.last = Some(now);
            return true;
        }
        false
    }
}

/// A stop button for one download.
#[derive(Default)]
pub struct Stop(AtomicBool);

impl Stop {
    pub fn press(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn clear(&self) {
        self.0.store(false, Ordering::SeqCst);
    }

    pub fn pressed(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What a folder takes, in bytes (0 if it isn't there).
pub fn dir_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Says what each add-on takes on disk (on a thread: a folder of hundreds of MB is walked).
pub fn report_disk(data: &Path, send: &Sender) {
    let (data, send) = (data.to_path_buf(), send.clone());
    std::thread::spawn(move || {
        #[cfg(any(target_os = "linux", windows))]
        {
            // What a delete left behind because a video still had the files loaded (see
            // delete_rtx_files): they can go now that nothing holds them.
            let _ = std::fs::remove_dir_all(crate::rtx_files::dir(&data).with_extension("deleting"));
            send(Msg::Addon(AddonNews::Disk(Addon::NvidiaRtx, dir_bytes(&crate::rtx_files::dir(&data)))));
        }
        send(Msg::Addon(AddonNews::Disk(Addon::TranslationPack, dir_bytes(&crate::translator::pack_dir(&data)))));
        // The Torrentio add-on, if it was downloaded before: the app lists its sources from now on.
        if crate::torrentio::present(&data, &crate::torrentio::pinned_in(&data, crate::torrentio::pinned())) {
            send(Msg::Addon(AddonNews::Here(Addon::Torrentio)));
            send(Msg::Addon(AddonNews::Disk(Addon::Torrentio, dir_bytes(&crate::torrentio::dir(&data)))));
        }
    });
}

/// The translation pack's files for the Add-ons page, by the languages that need them.
pub fn pack_parts() -> Vec<PackPart> {
    use crate::tl_pack;
    let mut out: Vec<PackPart> = tl_pack::CORE.iter().map(|f| PackPart { name: f.name.to_string(), bytes: f.size, langs: Vec::new() }).collect();
    for code in ["ja", "ko", "zh", "latin"] {
        for f in tl_pack::language(code).into_iter().flatten() {
            match out.iter_mut().find(|p| p.name == f.name) {
                Some(p) => p.langs.push(code.to_string()),
                None => out.push(PackPart { name: f.name.to_string(), bytes: f.size, langs: vec![code.to_string()] }),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_reports_first_then_now_and_then_and_always_at_the_end() {
        let mut t = Throttle::new();
        assert!(t.due(1, 1000), "the first count goes at once");
        assert!(!t.due(2, 1000), "the next one right behind it waits");
        assert!(t.due(1000, 1000), "the whole is always told");
        std::thread::sleep(EVERY + Duration::from_millis(20));
        let mut t2 = Throttle::new();
        t2.due(1, 1000);
        std::thread::sleep(EVERY + Duration::from_millis(20));
        assert!(t2.due(500, 1000), "after a moment, the next count goes");
    }

    #[test]
    fn stop_is_pressed_and_cleared() {
        let s = Stop::default();
        assert!(!s.pressed());
        s.press();
        assert!(s.pressed());
        s.clear();
        assert!(!s.pressed());
    }

    #[test]
    fn a_folder_is_measured_with_what_is_in_its_folders() {
        let d = std::env::temp_dir().join(format!("holo-addon-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("x"), [0u8; 10]).unwrap();
        std::fs::write(d.join("a/b/y"), [0u8; 32]).unwrap();
        assert_eq!(dir_bytes(&d), 42);
        assert_eq!(dir_bytes(&d.join("nothing")), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_pack_parts_cost_what_the_download_costs() {
        let parts = pack_parts();
        for langs in ["ja", "ko,zh", "latin", "ja,ko,zh,latin"] {
            let want: u64 = crate::tl_pack::files_for(langs).iter().map(|f| f.size).sum();
            assert_eq!(manga_core::addons::pack_bytes(&parts, langs), want, "{langs}");
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn nvidias_size_comes_from_one_place() {
        assert_eq!(crate::rtx_files::PACKAGE_MB, manga_core::addons::nvidia_mb());
    }
}
