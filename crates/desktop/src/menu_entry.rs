//! Linux: a menu entry for the single-file build, so the launcher and task bar show the
//! app's name and icon. Rewritten only when the program has moved.

use std::path::Path;

/// The menu entry's text for the program at `exe` with its icon at `icon`.
pub fn text(exe: &Path, icon: &Path) -> String {
    // Quoted, with the characters the menu format treats specially escaped.
    let exe = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    format!(
        "[Desktop Entry]\nType=Application\nName=Holo Manga\nComment=Read manga and watch anime from Mihon and Aniyomi extensions\n\
         Exec=\"{exe}\"\nIcon={}\nTerminal=false\nCategories=Graphics;Viewer;\nStartupWMClass=holo-manga\n",
        icon.display()
    )
}

/// Writes the icon and the entry under `share` (normally ~/.local/share) when they're
/// missing or point somewhere else. True when something was written.
pub fn install(share: &Path, exe: &Path) -> bool {
    let icon = share.join("icons/hicolor/128x128/apps/holo-manga.png");
    let entry = share.join("applications/holo-manga.desktop");
    let want = text(exe, &icon);
    if icon.exists() && std::fs::read_to_string(&entry).is_ok_and(|t| t == want) {
        return false;
    }
    let write = || -> Result<(), String> {
        std::fs::create_dir_all(icon.parent().unwrap()).map_err(|e| e.to_string())?;
        image::RgbaImage::from_raw(128, 128, crate::icon::rgba(128))
            .ok_or("icon size")?
            .save(&icon)
            .map_err(|e| e.to_string())?;
        std::fs::create_dir_all(entry.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&entry, &want).map_err(|e| e.to_string())
    };
    match write() {
        Ok(()) => true,
        Err(e) => {
            log::warn!("couldn't add the menu entry: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("holo-menu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_entry_starts_the_program_and_names_its_icon() {
        let t = text(Path::new("/home/a/Apps/holo manga"), Path::new("/home/a/.local/share/icons/hicolor/128x128/apps/holo-manga.png"));
        assert!(t.starts_with("[Desktop Entry]\n"), "{t}");
        assert!(t.contains("\nName=Holo Manga\n"));
        assert!(t.contains("\nExec=\"/home/a/Apps/holo manga\"\n"), "{t}");
        assert!(t.contains("\nIcon=/home/a/.local/share/icons/hicolor/128x128/apps/holo-manga.png\n"));
        assert!(t.contains("\nStartupWMClass=holo-manga\n"));
        assert!(t.contains("\nType=Application\n"));
    }

    #[test]
    fn it_is_written_once_and_again_only_when_the_program_moves() {
        let share = dir("once");
        assert!(install(&share, Path::new("/opt/holo")));
        let entry = share.join("applications/holo-manga.desktop");
        assert!(std::fs::read_to_string(&entry).unwrap().contains("Exec=\"/opt/holo\""));
        assert!(share.join("icons/hicolor/128x128/apps/holo-manga.png").exists());
        assert!(!install(&share, Path::new("/opt/holo")), "nothing changed");
        assert!(install(&share, Path::new("/home/a/holo")), "moved");
        assert!(std::fs::read_to_string(&entry).unwrap().contains("Exec=\"/home/a/holo\""));
        let _ = std::fs::remove_dir_all(&share);
    }
}
