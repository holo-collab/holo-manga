//! Installed converted extensions, in one folder of the app's data: per extension the module
//! `<pkg>.wasm`, its description `<pkg>.json` (what the list said, and the sources the module
//! itself listed when it was installed) and the settings it saved, `<pkg>.prefs.json`. A new
//! module is downloaded beside the old one, checked, and only then renamed over it.

use crate::index::Entry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One source a module provides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceDesc {
    pub id: i64,
    pub name: String,
    pub lang: String,
    #[serde(default)]
    pub latest: bool,
    #[serde(default)]
    pub site: String,
    /// The module has a preference screen (the sixth field of the line; absent means none).
    #[serde(default)]
    pub settings: bool,
    /// The source lists anime (the seventh field of the line: `anime`; absent means manga).
    #[serde(default)]
    pub anime: bool,
}

/// What is kept about an installed extension.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    pub name: String,
    pub pkg: String,
    pub version: String,
    #[serde(default)]
    pub code: i64,
    pub lang: String,
    #[serde(default)]
    pub nsfw: i32,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub icon: String,
    /// Where the module came from, and the list that named it.
    #[serde(default)]
    pub module_url: String,
    #[serde(default)]
    pub list: String,
    pub sources: Vec<SourceDesc>,
}

impl Description {
    pub fn from_entry(e: &Entry, sources: Vec<SourceDesc>) -> Description {
        Description {
            name: e.name.clone(),
            pkg: e.pkg.clone(),
            version: e.version.clone(),
            code: e.code,
            lang: e.lang.clone(),
            nsfw: e.nsfw,
            sha256: e.sha256.clone(),
            size: e.size,
            icon: e.icon.clone(),
            module_url: e.module.clone(),
            list: e.list.clone(),
            sources,
        }
    }
}

/// Largest module accepted.
pub const MAX_MODULE: u64 = 64 << 20;

pub fn safe(pkg: &str) -> String {
    pkg.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("the list").to_string()
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn module(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.wasm", safe(pkg)))
    }

    fn description(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.json", safe(pkg)))
    }

    pub fn prefs(&self, pkg: &str) -> PathBuf {
        self.dir.join(format!("{}.prefs.json", safe(pkg)))
    }

    /// The installed extensions, by package name. A description without its module is skipped.
    pub fn installed(&self) -> Vec<Description> {
        let mut out: Vec<Description> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json") && !p.to_string_lossy().ends_with(".prefs.json") && p.file_name().is_some_and(|n| n != "lists.json"))
            .filter_map(|p| serde_json::from_slice::<Description>(&std::fs::read(&p).ok()?).ok())
            .filter(|d| self.module(&d.pkg).exists())
            .collect();
        out.sort_by(|a, b| a.pkg.cmp(&b.pkg));
        out
    }

    /// Downloads [e]'s module next to the installed ones and checks its size and checksum.
    /// Returns the downloaded file, which the caller puts in place with [put] or deletes.
    pub fn download(&self, e: &Entry) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|err| err.to_string())?;
        if e.size > MAX_MODULE {
            return Err(format!("the module is too big ({} MB)", e.size >> 20));
        }
        let host = host_of(&e.module);
        let part = self.dir.join(format!("{}.part", safe(&e.pkg)));
        let r = (|| {
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180))).build().into();
            let mut resp = agent.get(&e.module).call().map_err(|err| match err {
                ureq::Error::StatusCode(code) => format!("HTTP {code} from {host}"),
                other => format!("couldn't download from {host}: {other}"),
            })?;
            let mut reader = resp.body_mut().with_config().limit(e.size + 1).reader();
            let mut f = std::fs::File::create(&part).map_err(|err| err.to_string())?;
            let mut sha = Sha256::new();
            let mut got = 0u64;
            let mut buf = vec![0u8; 64 << 10];
            loop {
                let n = reader.read(&mut buf).map_err(|err| format!("the download from {host} broke off: {err}"))?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > e.size {
                    return Err("the download is bigger than the list says".to_string());
                }
                sha.update(&buf[..n]);
                f.write_all(&buf[..n]).map_err(|err| err.to_string())?;
            }
            f.sync_all().map_err(|err| err.to_string())?;
            if got != e.size {
                return Err(format!("the download is {got} bytes, the list says {}", e.size));
            }
            let hex: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if hex != e.sha256 {
                return Err("the download doesn't match the list's checksum".to_string());
            }
            Ok(())
        })();
        match r {
            Ok(()) => Ok(part),
            Err(err) => {
                let _ = std::fs::remove_file(&part);
                Err(err)
            }
        }
    }

    /// Puts a checked download in place with its description.
    pub fn put(&self, part: &Path, d: &Description) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(d).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!("{}.json.tmp", safe(&d.pkg)));
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(part, self.module(&d.pkg)).map_err(|e| format!("couldn't replace the old copy: {e}"))?;
        std::fs::rename(&tmp, self.description(&d.pkg)).map_err(|e| e.to_string())
    }

    /// Removes an extension: its module, description and saved settings.
    pub fn remove(&self, pkg: &str) -> Result<(), String> {
        // The description goes first: without it the extension no longer counts as installed.
        for p in [self.description(pkg), self.module(pkg), self.prefs(pkg)] {
            match std::fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }

    /// The list entries seen last, so an install works after the app was closed in between.
    pub fn known(&self) -> Vec<Entry> {
        std::fs::read(self.dir.join("lists.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn keep_known(&self, entries: &[Entry]) {
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(text) = serde_json::to_vec(entries) {
            let tmp = self.dir.join("lists.json.tmp");
            if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, self.dir.join("lists.json"))).is_err() {
                log::warn!("couldn't keep the extension lists");
            }
        }
    }
}
