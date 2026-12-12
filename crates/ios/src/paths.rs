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
    /// Persistent cover directory in Application Support that survives iOS Caches purges.
    pub fn persistent_covers(&self) -> PathBuf {
        self.data.join("covers")
    }
    pub fn pages(&self) -> PathBuf {
        self.caches.join("pages")
    }
    pub fn downloads(&self) -> PathBuf {
        self.documents.join("downloads")
    }
    pub fn backups(&self) -> PathBuf {
        self.documents.join("backups")
    }

    /// The manga files the person keeps for the app to read (seen in the Files app).
    pub fn local(&self) -> PathBuf {
        self.documents.join("Local")
    }

    /// Makes the folders the app writes into.
    pub fn create(&self) {
        for d in [&self.data, &self.caches, &self.documents, &self.local(), &self.persistent_covers(), &self.pages()] {
            let _ = std::fs::create_dir_all(d);
        }
    }
}

/// True when `p` is inside `dir`.
pub fn inside(p: &Path, dir: &Path) -> bool {
    p.starts_with(dir)
}

/// A downloaded chapter's folder as the library kept it, found again under the downloads folder as
/// it is now: the app's container moves when the app is updated or restored, and the library keeps
/// the whole path it was given at download time.
pub fn rebase_download(path: &str, downloads: &Path) -> PathBuf {
    let p = PathBuf::from(path);
    if p.starts_with(downloads) {
        return p;
    }
    match path.rsplit_once("/downloads/") {
        Some((_, rest)) => downloads.join(rest),
        None => p,
    }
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
        assert_eq!(p.local(), Path::new("/c/Documents/Local"));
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

    #[test]
    fn a_download_kept_under_an_old_container_path_is_found_under_the_current_one() {
        let now = Path::new("/new/container/Documents/downloads");
        assert_eq!(rebase_download("/old/container/Documents/downloads/s1/m2/c3", now), now.join("s1/m2/c3"));
        assert_eq!(rebase_download("/new/container/Documents/downloads/s1/m2/c3", now), now.join("s1/m2/c3"));
        // Something that is not in a downloads folder at all stays where it is (and is never deleted).
        assert_eq!(rebase_download("/elsewhere/c3", now), PathBuf::from("/elsewhere/c3"));
    }

}
