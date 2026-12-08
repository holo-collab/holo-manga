//! Where the app keeps its files inside its own container.
//!
//! - `data`: the library, settings and anything that must survive (Library/Application Support).
//! - `caches`: what can be fetched again, like cover pictures (Library/Caches); the system may empty it.
//! - `documents`: only what the person should see in the Files app: downloads and backups.
//!
//! `HOLO_DATA`, the folder setting the other platforms read, moves all three under it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub data: PathBuf,
    pub caches: PathBuf,
    pub documents: PathBuf,
}

impl Paths {
    pub fn from_env(env: &dyn Fn(&str) -> Option<OsString>) -> Paths {
        if let Some(d) = env("HOLO_DATA") {
            let d = PathBuf::from(d);
            return Paths { caches: d.join("Caches"), documents: d.join("Documents"), data: d };
        }
        let home = env("HOME").map(PathBuf::from).unwrap_or_default();
        Paths { data: home.join("Library/Application Support/Holo Manga"), caches: home.join("Library/Caches/Holo Manga"), documents: home.join("Documents") }
    }

    pub fn db(&self) -> PathBuf {
        self.data.join("manga.db")
    }
    pub fn covers(&self) -> PathBuf {
        self.caches.join("covers")
    }
    pub fn downloads(&self) -> PathBuf {
        self.documents.join("downloads")
    }
    pub fn backups(&self) -> PathBuf {
        self.documents.join("backups")
    }

    /// Makes the folders the app writes into.
    pub fn create(&self) {
        for d in [&self.data, &self.caches, &self.documents] {
            let _ = std::fs::create_dir_all(d);
        }
    }
}

/// True when `p` is inside `dir`.
pub fn inside(p: &Path, dir: &Path) -> bool {
    p.starts_with(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(*v))
    }

    #[test]
    fn the_container_is_split_into_data_caches_and_files() {
        let p = Paths::from_env(&env(&[("HOME", "/c")]));
        assert_eq!(p.db(), Path::new("/c/Library/Application Support/Holo Manga/manga.db"));
        assert_eq!(p.covers(), Path::new("/c/Library/Caches/Holo Manga/covers"));
        assert_eq!(p.downloads(), Path::new("/c/Documents/downloads"));
        assert_eq!(p.backups(), Path::new("/c/Documents/backups"));
    }

    #[test]
    fn only_downloads_and_backups_are_in_the_files_app_folder() {
        let p = Paths::from_env(&env(&[("HOME", "/c")]));
        assert!(!inside(&p.db(), &p.documents));
        assert!(!inside(&p.covers(), &p.documents));
        assert!(inside(&p.downloads(), &p.documents) && inside(&p.backups(), &p.documents));
    }

    #[test]
    fn the_data_folder_setting_moves_everything_under_it() {
        let p = Paths::from_env(&env(&[("HOME", "/c"), ("HOLO_DATA", "/x")]));
        assert_eq!(p.db(), Path::new("/x/manga.db"));
        assert_eq!(p.covers(), Path::new("/x/Caches/covers"));
        assert_eq!(p.downloads(), Path::new("/x/Documents/downloads"));
    }
}
