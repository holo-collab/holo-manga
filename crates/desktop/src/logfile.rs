//! The log file: `log.txt` in the data folder, on every system. It is made new at each start (the
//! last run's is replaced), and a run that talks a great deal stops at a size limit rather than
//! filling the disk. A Mac app started from Finder, and a Windows program, have no terminal to
//! print to, so this is where a person (or we) find out what happened.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The most one run writes. Normal runs write a few kilobytes; debug runs more.
pub const CAP_BYTES: u64 = 4 * 1024 * 1024;

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("log.txt")
}

/// A file that takes lines until it holds `cap` bytes, then one last line saying so, then nothing.
pub struct Capped<W: Write> {
    out: W,
    written: u64,
    cap: u64,
    full: bool,
}

impl<W: Write> Capped<W> {
    pub fn new(out: W, cap: u64) -> Self {
        Capped { out, written: 0, cap, full: false }
    }

    /// Writes one line (the end of line is added). Returns whether it was written.
    pub fn line(&mut self, text: &str) -> bool {
        if self.full {
            return false;
        }
        let bytes = text.len() as u64 + 1;
        if self.written + bytes > self.cap {
            self.full = true;
            let _ = writeln!(self.out, "The log reached its size limit; the rest of this run is not kept.");
            return false;
        }
        self.written += bytes;
        let _ = writeln!(self.out, "{text}");
        true
    }
}

/// Opens a new log in the data folder (made if need be); `None` if it can't be.
pub fn open(data_dir: &Path) -> Option<Capped<File>> {
    std::fs::create_dir_all(data_dir).ok()?;
    File::create(path(data_dir)).ok().map(|f| Capped::new(f, CAP_BYTES))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-logfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_log_is_log_txt_in_the_data_folder() {
        assert_eq!(path(Path::new("/data/Holo Manga")), Path::new("/data/Holo Manga/log.txt"));
    }

    #[test]
    fn opening_makes_the_folder_and_replaces_the_last_runs_log() {
        let d = temp("replace");
        let mut a = open(&d.join("nested")).expect("made the folder and the file");
        assert!(a.line("first run"));
        drop(a);
        let mut b = open(&d.join("nested")).unwrap();
        assert!(b.line("second run"));
        drop(b);
        let text = std::fs::read_to_string(path(&d.join("nested"))).unwrap();
        assert_eq!(text, "second run\n", "each start begins a new log");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_log_that_cannot_be_made_is_none() {
        let d = temp("blocked");
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert!(open(&file.join("inside")).is_none(), "a folder cannot be made under a file");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_log_stops_at_its_size_limit_with_one_closing_line() {
        let mut out = Vec::new();
        {
            let mut c = Capped::new(&mut out, 20);
            assert!(c.line("0123456789")); // 11 bytes
            assert!(!c.line("0123456789"), "the second would pass 20 bytes");
            assert!(!c.line("x"), "nothing more after that");
        }
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("0123456789\nThe log reached its size limit"), "{text}");
        assert_eq!(text.matches("size limit").count(), 1, "said once");
        assert!(text.len() < 20 + 100);
    }

    #[test]
    fn a_line_that_fits_exactly_is_kept() {
        let mut out = Vec::new();
        let mut c = Capped::new(&mut out, 5);
        assert!(c.line("abcd")); // 4 + newline = 5
        assert!(!c.line(""), "one more byte does not fit");
    }
}
