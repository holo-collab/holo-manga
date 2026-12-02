//! The sources each installed extension gave when last loaded, kept in a file so the app
//! can list them at start without starting Java. Only used while it matches exactly the
//! extensions installed now (same packages, same versions).

use manga_ext_host::extensions::Source;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
pub struct Loaded {
    pub pkg: String,
    pub code: i64,
    pub nsfw: bool,
    pub sources: Vec<Source>,
}

pub struct SourceList {
    file: PathBuf,
}

impl SourceList {
    pub fn new(file: &Path) -> SourceList {
        SourceList { file: file.to_path_buf() }
    }

    /// The kept list, if it was made from exactly these installed (package, version) pairs.
    pub fn matching(&self, installed: &[(String, i64)]) -> Option<Vec<Loaded>> {
        if installed.is_empty() {
            return Some(Vec::new());
        }
        let kept: Vec<Loaded> = serde_json::from_slice(&std::fs::read(&self.file).ok()?).ok()?;
        let mut have: Vec<(&str, i64)> = kept.iter().map(|l| (l.pkg.as_str(), l.code)).collect();
        let mut want: Vec<(&str, i64)> = installed.iter().map(|(p, c)| (p.as_str(), *c)).collect();
        have.sort();
        want.sort();
        (have == want).then_some(kept)
    }

    pub fn save(&self, loaded: &[Loaded]) {
        let r = serde_json::to_vec(loaded).map_err(|e| e.to_string()).and_then(|b| {
            let tmp = self.file.with_extension("tmp");
            std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, &self.file)).map_err(|e| e.to_string())
        });
        if let Err(e) = r {
            log::warn!("couldn't keep the source list: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(id: i64) -> Source {
        Source { id, name: format!("S{id}"), lang: "en".into(), anime: false, settings: false, latest: true, site: "https://s".into() }
    }

    fn file(name: &str) -> PathBuf {
        let f = std::env::temp_dir().join(format!("holo-sources-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        f
    }

    #[test]
    fn a_saved_list_comes_back_while_the_same_extensions_are_installed() {
        let f = file("same");
        let list = SourceList::new(&f);
        list.save(&[Loaded { pkg: "a".into(), code: 3, nsfw: true, sources: vec![src(1), src(2)] }]);
        let got = SourceList::new(&f).matching(&[("a".into(), 3)]).expect("kept");
        assert_eq!((got.len(), got[0].pkg.as_str(), got[0].code, got[0].nsfw), (1, "a", 3, true));
        assert_eq!(got[0].sources, vec![src(1), src(2)]);
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn an_update_an_install_or_a_removal_makes_it_stale() {
        let f = file("stale");
        let list = SourceList::new(&f);
        list.save(&[
            Loaded { pkg: "a".into(), code: 3, nsfw: false, sources: vec![src(1)] },
            Loaded { pkg: "b".into(), code: 1, nsfw: false, sources: vec![src(2)] },
        ]);
        assert!(list.matching(&[("b".into(), 1), ("a".into(), 3)]).is_some(), "same, in another order");
        assert!(list.matching(&[("a".into(), 4), ("b".into(), 1)]).is_none(), "updated");
        assert!(list.matching(&[("a".into(), 3), ("b".into(), 1), ("c".into(), 1)]).is_none(), "one more installed");
        assert!(list.matching(&[("a".into(), 3)]).is_none(), "one removed");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn nothing_installed_needs_no_saved_list() {
        let got = SourceList::new(&file("none")).matching(&[]).expect("an empty list");
        assert!(got.is_empty());
    }

    #[test]
    fn a_damaged_file_is_treated_as_missing() {
        let f = file("bad");
        std::fs::write(&f, b"{not json").unwrap();
        assert!(SourceList::new(&f).matching(&[("a".into(), 1)]).is_none());
        let _ = std::fs::remove_file(&f);
    }
}
