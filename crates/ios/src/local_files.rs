//! "Read my own files": manga archives the person picks (or drops into the app's folder in the
//! Files app) are kept under `Documents/Local`, one folder per title, which the shared local
//! source reads (it lists folders of .cbz/.zip archives and of pictures).

use std::path::{Path, PathBuf};

fn is_archive(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cbz") || e.eq_ignore_ascii_case("zip"))
}

/// A folder name from a file's name: no path marks, not empty.
fn folder_name(stem: &str) -> String {
    let s: String = stem.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '\0') { '_' } else { c }).collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() { "Untitled".to_string() } else { s }
}

/// Moves each archive in `files` to `root/<its name>/<file>`. Returns how many were kept; files that
/// are not .cbz or .zip are left alone and not counted. A name that is already there gets a number.
pub fn import(files: &[PathBuf], root: &Path) -> usize {
    let mut kept = 0;
    for f in files.iter().filter(|f| is_archive(f)) {
        let Some(name) = f.file_name().and_then(|n| n.to_str()) else { continue };
        let stem = f.file_stem().and_then(|n| n.to_str()).unwrap_or("Untitled");
        let mut dir = root.join(folder_name(stem));
        let mut n = 2;
        while dir.join(name).exists() {
            dir = root.join(format!("{} {n}", folder_name(stem)));
            n += 1;
        }
        if std::fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let to = dir.join(name);
        // A rename can fail across volumes: copy then remove.
        if std::fs::rename(f, &to).is_ok() || (std::fs::copy(f, &to).is_ok() && std::fs::remove_file(f).is_ok()) {
            kept += 1;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("holo-ios-local-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn archives_are_kept_one_folder_per_title_and_other_files_are_left() {
        let d = temp("import");
        let (inbox, root) = (d.join("in"), d.join("Local"));
        std::fs::create_dir_all(&inbox).unwrap();
        for n in ["Berserk v01.cbz", "Notes.txt", "Other.ZIP"] {
            std::fs::write(inbox.join(n), b"x").unwrap();
        }
        let files: Vec<PathBuf> = ["Berserk v01.cbz", "Notes.txt", "Other.ZIP"].iter().map(|n| inbox.join(n)).collect();
        assert_eq!(import(&files, &root), 2);
        assert!(root.join("Berserk v01/Berserk v01.cbz").is_file() && root.join("Other/Other.ZIP").is_file());
        assert!(inbox.join("Notes.txt").is_file(), "not an archive: left where it was");
        // The same name again gets its own folder.
        std::fs::write(inbox.join("Berserk v01.cbz"), b"y").unwrap();
        assert_eq!(import(&[inbox.join("Berserk v01.cbz")], &root), 1);
        assert!(root.join("Berserk v01 2/Berserk v01.cbz").is_file());
        // The shared local source lists them as titles.
        let titles: Vec<String> = manga_core::local::scan_local_manga(&root).into_iter().map(|m| m.title).collect();
        assert_eq!(titles.len(), 3, "{titles:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_with_path_marks_stays_inside_the_folder() {
        assert_eq!(folder_name("../../etc"), "_.._etc");
        assert!(!folder_name("a/b").contains('/'));
        assert_eq!(folder_name("  "), "Untitled");
    }
}
