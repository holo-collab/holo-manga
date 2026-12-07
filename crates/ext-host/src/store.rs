//! The installed extensions: one `<package>.apk` each in a folder, plus the desktop
//! code converted from it, `<package>-<version>.jar`. Like the phone app, a new
//! version is downloaded next to the old one, checked, and only then swapped in, so a
//! failed or junk download leaves the installed one working.

use crate::apk::{self, ExtInfo};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Store {
    dir: PathBuf,
    /// How a file is deleted (a test swaps in one that refuses, as Windows does for a file in use).
    delete: fn(&Path) -> std::io::Result<()>,
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).unwrap_or("the repo").to_string()
}

fn safe(pkg: &str) -> String {
    pkg.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into(), delete: |p| std::fs::remove_file(p) }
    }

    /// A store that deletes files the given way.
    pub fn with_delete(mut self, delete: fn(&Path) -> std::io::Result<()>) -> Store {
        self.delete = delete;
        self
    }

    /// A note that this extension was removed but a file of it could not be deleted yet.
    fn gone_note(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.gone", safe(pkg)))
    }

    /// Deletes the converted code and the APK of [pkg]; true when nothing is left.
    fn delete_files(&self, pkg: &str) -> bool {
        let mut clean = self.remove_code(pkg, None);
        let apk = self.apk_path(pkg);
        if apk.exists() {
            clean &= (self.delete)(&apk).is_ok();
        }
        clean
    }

    /// Finishes removals that were refused earlier (a file in use). Runs before anything is
    /// read, so a leftover file never brings an extension back.
    pub fn finish_removals(&self) {
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "gone") {
                let pkg = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                if self.delete_files(&pkg) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn apk_path(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.apk", safe(pkg)))
    }

    /// Where the code converted from this version of an extension by this version of
    /// the helper's converter goes. A converter fix means a fresh conversion.
    pub fn jar_for(&self, info: &ExtInfo, converter: u32) -> PathBuf {
        self.dir.join(format!("{}-{}-c{converter}.jar", safe(&info.pkg), safe(&info.version)))
    }

    /// Downloads the extension at [url], checks it is [pkg], and installs it.
    pub fn install_from(&self, url: &str, pkg: &str) -> Result<ExtInfo, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let part = self.dir.join(format!("{}.part", safe(pkg)));
        let result = self.download(url, &part).and_then(|()| self.add(&part, pkg, &host_of(url)));
        let _ = std::fs::remove_file(&part);
        result
    }

    fn download(&self, url: &str, to: &Path) -> Result<(), String> {
        let host = host_of(url);
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).build().into();
        let mut resp = agent.get(url).call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("HTTP {code} from {host}"),
            other => format!("couldn't download from {host}: {other}"),
        })?;
        let bytes = resp.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| format!("the download from {host} broke off: {e}"))?;
        let mut f = std::fs::File::create(to).map_err(|e| e.to_string())?;
        f.write_all(&bytes).and_then(|()| f.sync_all()).map_err(|e| e.to_string())
    }

    /// Checks the APK at [path] is the extension [pkg] and moves it into place.
    fn add(&self, path: &Path, pkg: &str, from: &str) -> Result<ExtInfo, String> {
        let info = apk::read(path).map_err(|e| format!("the download from {from} is not an extension ({e})"))?;
        if info.pkg != pkg {
            return Err(format!("the download is {}, not {pkg}", info.pkg));
        }
        std::fs::rename(path, self.apk_path(pkg)).map_err(|e| format!("couldn't replace the old copy: {e}"))?;
        // Installed again: an earlier removal note no longer applies.
        let _ = std::fs::remove_file(self.gone_note(pkg));
        Ok(info)
    }

    /// Removes converted code of [info]'s extension other than the current one: from
    /// other versions of it, or from an older converter.
    pub fn remove_other_code(&self, info: &ExtInfo, converter: u32) {
        self.remove_code(&info.pkg, Some(self.jar_for(info, converter)));
    }

    /// Package names can't contain '-', so "<pkg>-*.jar" belongs to that package alone.
    fn remove_code(&self, pkg: &str, keep: Option<PathBuf>) -> bool {
        let mut clean = true;
        let prefix = format!("{}-", safe(pkg));
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) && name.ends_with(".jar") && Some(e.path()) != keep {
                clean &= (self.delete)(&e.path()).is_ok();
            }
        }
        clean
    }

    /// The installed extensions and their APKs. Files that aren't readable extensions are
    /// skipped, and so is one that was removed but whose file could not be deleted yet.
    pub fn installed(&self) -> Vec<(ExtInfo, PathBuf)> {
        self.finish_removals();
        let mut out: Vec<(ExtInfo, PathBuf)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "apk"))
            .filter_map(|p| apk::read(&p).ok().map(|i| (i, p)))
            .filter(|(i, _)| !self.gone_note(&i.pkg).exists())
            .collect();
        out.sort_by(|a, b| a.0.pkg.cmp(&b.0.pkg));
        out
    }

    /// Uninstalls [pkg] and its converted code. If a file is in use and cannot be deleted now,
    /// the extension still counts as removed and the file goes at the next look.
    pub fn remove(&self, pkg: &str) -> Result<(), String> {
        let note = self.gone_note(pkg);
        let _ = std::fs::create_dir_all(&self.dir);
        std::fs::write(&note, b"removed").map_err(|e| e.to_string())?;
        if self.delete_files(pkg) {
            let _ = std::fs::remove_file(&note);
        }
        Ok(())
    }
}
