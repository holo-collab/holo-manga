//! The sources each installed extension gave when last loaded, kept in a file so the app
//! can list them at start without starting Java. Only used while it matches exactly the
//! extensions installed now (same packages, same versions).

use manga_ext_host::extensions::Source;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize)]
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

    /// What the kept list can still give for these installed (package, version) pairs, and the
    /// packages it cannot (those need the helper to read them).
    pub fn reusable(&self, installed: &[(String, i64)]) -> (Vec<Loaded>, Vec<String>) {
        let kept: Vec<Loaded> = std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut got: Vec<Loaded> = Vec::new();
        let mut missing = Vec::new();
        for (pkg, code) in installed {
            match kept.iter().find(|l| l.pkg == *pkg && l.code == *code) {
                Some(l) => got.push(l.clone()),
                None => missing.push(pkg.clone()),
            }
        }
        (got, missing)
    }

    /// What the helper read, completed from the kept list for every installed extension the
    /// helper did not give (it was stopped, still starting, or one failed to read). None when
    /// that still leaves nothing though files are installed: an empty answer is not "nothing
    /// installed" and must not replace the kept record.
    pub fn settled(&self, mut loaded: Vec<Loaded>, installed: &[(String, i64)]) -> Option<Vec<Loaded>> {
        let (kept, _) = self.reusable(installed);
        for k in kept {
            if !loaded.iter().any(|l| l.pkg == k.pkg) {
                loaded.push(k);
            }
        }
        (!loaded.is_empty() || installed.is_empty()).then_some(loaded)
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

    /// One extension going or changing must not make the others forgotten: each kept entry is
    /// judged on its own file and version.
    #[test]
    fn a_removal_or_an_update_keeps_every_other_extensions_entry() {
        let f = file("others");
        let list = SourceList::new(&f);
        list.save(&[
            Loaded { pkg: "a".into(), code: 3, nsfw: false, sources: vec![src(1)] },
            Loaded { pkg: "b".into(), code: 1, nsfw: false, sources: vec![src(2)] },
            Loaded { pkg: "c".into(), code: 7, nsfw: false, sources: vec![src(3)] },
        ]);
        // b was removed from disk.
        let (kept, missing) = list.reusable(&[("a".into(), 3), ("c".into(), 7)]);
        let pkgs: Vec<&str> = kept.iter().map(|l| l.pkg.as_str()).collect();
        assert_eq!((pkgs, missing.len()), (vec!["a", "c"], 0), "a and c are still installed and still known");
        // a was replaced by a newer file: only a needs the helper.
        let (kept, missing) = list.reusable(&[("a".into(), 4), ("b".into(), 1), ("c".into(), 7)]);
        assert_eq!((kept.len(), missing), (2, vec!["a".to_string()]));
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn an_empty_or_partial_answer_from_the_helper_never_replaces_what_is_kept() {
        let f = file("settled");
        let list = SourceList::new(&f);
        list.save(&[
            Loaded { pkg: "a".into(), code: 3, nsfw: false, sources: vec![src(1)] },
            Loaded { pkg: "b".into(), code: 1, nsfw: false, sources: vec![src(2)] },
        ]);
        let disk = [("a".to_string(), 3), ("b".to_string(), 1)];
        assert!(list.settled(Vec::new(), &disk).is_some_and(|l| l.len() == 2), "nothing read: the kept two stand");
        let one = vec![Loaded { pkg: "a".into(), code: 3, nsfw: false, sources: vec![src(1)] }];
        assert_eq!(list.settled(one, &disk).map(|l| l.len()), Some(2), "one read: the other is completed from the record");
        let none_kept = SourceList::new(&file("settled-none"));
        assert!(none_kept.settled(Vec::new(), &disk).is_none(), "nothing read and nothing kept while files exist: no answer, nothing written");
        assert_eq!(none_kept.settled(Vec::new(), &[]).map(|l| l.len()), Some(0), "no files: really nothing installed");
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
