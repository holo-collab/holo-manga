//! Some extensions keep notes with each title or chapter they list (a "memo") and need
//! them back when asked about it. The app only keeps the address, so the notes wait
//! here, and in a file so titles in the library still work after a restart.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Memos {
    /// "<source> <url>" to the memo.
    notes: HashMap<String, Value>,
    file: Option<PathBuf>,
    changed: bool,
}

fn key(source: i64, url: &str) -> String {
    format!("{source} {url}")
}

impl Memos {
    /// Reads the notes saved in [file], if any.
    pub fn open(file: &Path) -> Memos {
        let notes = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Memos { notes, file: Some(file.to_path_buf()), changed: false }
    }

    /// Keeps the notes of listed titles, chapters or episodes that have any.
    pub fn remember(&mut self, source: i64, items: &[Value]) {
        for item in items {
            let (Some(url), Some(memo)) = (item["url"].as_str(), item.get("memo").filter(|m| !m.is_null())) else { continue };
            if self.notes.get(&key(source, url)) != Some(memo) {
                self.notes.insert(key(source, url), memo.clone());
                self.changed = true;
            }
        }
    }

    /// What to send the extension about an address: the address and its notes.
    pub fn about(&self, source: i64, url: &str) -> Value {
        match self.notes.get(&key(source, url)) {
            Some(memo) => json!({"url": url, "memo": memo}),
            None => json!({"url": url}),
        }
    }

    /// Writes the notes to the file when they changed.
    pub fn save(&mut self) {
        let Some(file) = self.file.as_ref().filter(|_| self.changed) else { return };
        let tmp = file.with_extension("tmp");
        let ok = serde_json::to_vec(&self.notes).ok().is_some_and(|b| std::fs::write(&tmp, b).is_ok()) && std::fs::rename(&tmp, file).is_ok();
        if ok {
            self.changed = false;
        } else {
            log::warn!("couldn't save the extensions' notes to {}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_items_with_notes_are_kept_and_others_go_back_as_their_address() {
        let mut m = Memos::default();
        m.remember(5, &[json!({"url": "/a", "title": "A", "memo": {"slug": "a"}}), json!({"url": "/b", "title": "B"})]);
        assert_eq!(m.about(5, "/a"), json!({"url": "/a", "memo": {"slug": "a"}}));
        assert_eq!(m.about(5, "/b"), json!({"url": "/b"}));
        assert_eq!(m.about(6, "/a"), json!({"url": "/a"}), "another source's title");
        assert_eq!(m.notes.len(), 1);
    }

    #[test]
    fn notes_survive_a_restart() {
        let file = std::env::temp_dir().join(format!("holo-memos-{}.json", std::process::id()));
        let mut m = Memos::open(&file);
        m.remember(5, &[json!({"url": "/a", "memo": {"slug": "a"}})]);
        m.save();
        let again = Memos::open(&file);
        assert_eq!(again.about(5, "/a"), json!({"url": "/a", "memo": {"slug": "a"}}));
        let _ = std::fs::remove_file(&file);
    }
}
