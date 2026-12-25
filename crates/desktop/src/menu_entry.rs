//! Linux: a menu entry for the single-file build, so the launcher and task bar show the
//! app's name and icon. Rewritten only when the program has moved.

use std::path::Path;

/// The menu entry's text for the program at `exe` with its icon at `icon`.
pub fn text(exe: &Path, icon: &Path) -> String {
    // Quoted, with the characters the menu format treats specially escaped.
    let exe = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    format!(
        "[Desktop Entry]\nType=Application\nName=Holo Manga\nComment=Read manga and watch anime from Mihon and Aniyomi extensions\n\
         Exec=\"{exe}\" %u\nIcon={}\nTerminal=false\nCategories=Graphics;Viewer;\nStartupWMClass=holo-manga\nMimeType=x-scheme-handler/holomanga;\n",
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
        Ok(()) => {
            let _ = std::process::Command::new("xdg-mime")
                .args(["default", "holo-manga.desktop", "x-scheme-handler/holomanga"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            true
        }
        Err(e) => {
            log::warn!("couldn't add the menu entry: {e}");
            false
        }
    }
}

/// Whether the program at `exe` should add its own menu entry: only the loose file, and
/// only while no .deb or .rpm package has put an entry of the same name under
/// `system_share` (normally /usr/share). A personal entry would hide the package's and
/// keep starting the loose file.
pub fn adds_entry(exe: &Path, system_share: &Path) -> bool {
    // /usr: a .deb, .rpm or Arch package; /app: a Flatpak. Both bring their own entry.
    !exe.starts_with("/usr") && !exe.starts_with("/app") && !system_share.join("applications/holo-manga.desktop").exists()
}

/// Removes the entry and icon the loose file wrote, once a package has taken over, so
/// the menu doesn't list the app twice. An entry someone wrote themselves stays. True
/// when something was removed.
pub fn remove_own(share: &Path) -> bool {
    let entry = share.join("applications/holo-manga.desktop");
    let ours = std::fs::read_to_string(&entry).is_ok_and(|t| t.contains("\nName=Holo Manga\n") && t.contains("\nStartupWMClass=holo-manga\n"));
    if !ours {
        return false;
    }
    let _ = std::fs::remove_file(share.join("icons/hicolor/128x128/apps/holo-manga.png"));
    std::fs::remove_file(&entry).is_ok()
}

/// The menu entry and icons a .deb or .rpm package installs, written under `root`
/// (as `root/usr/share/...`). Used by tools/package-linux.sh through `--package-files`.
pub fn package_files(root: &Path) -> Result<(), String> {
    let share = root.join("usr/share");
    for size in [64u32, 128, 256, 512] {
        let png = share.join(format!("icons/hicolor/{size}x{size}/apps/holo-manga.png"));
        std::fs::create_dir_all(png.parent().unwrap()).map_err(|e| e.to_string())?;
        image::RgbaImage::from_raw(size, size, crate::icon::rgba(size)).ok_or("icon size")?.save(&png).map_err(|e| e.to_string())?;
    }
    let entry = share.join("applications/holo-manga.desktop");
    std::fs::create_dir_all(entry.parent().unwrap()).map_err(|e| e.to_string())?;
    let text = "[Desktop Entry]\nType=Application\nName=Holo Manga\nComment=Read manga and watch anime from Mihon and Aniyomi extensions\n\
                Exec=holo-manga %u\nIcon=holo-manga\nTerminal=false\nCategories=Graphics;Viewer;\nStartupWMClass=holo-manga\nMimeType=x-scheme-handler/holomanga;\n";
    std::fs::write(&entry, text).map_err(|e| e.to_string())?;
    // What software centres show for the package: name, summary, description and icon.
    let info = share.join("metainfo/io.github.holo_collab.HoloManga.metainfo.xml");
    std::fs::create_dir_all(info.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&info, metainfo()).map_err(|e| e.to_string())
}

fn metainfo() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>io.github.holo_collab.HoloManga</id>
  <name>Holo Manga</name>
  <summary>Read manga and watch anime from Mihon and Aniyomi extensions</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>Apache-2.0</project_license>
  <developer id="io.github.holo_collab">
    <name>holo-collab</name>
  </developer>
  <description>
    <p>Holo Manga keeps your manga and anime library, reads chapters, plays episodes inside the
    app, and can translate downloaded chapters. Sources come from Mihon and Aniyomi extensions.</p>
  </description>
  <launchable type="desktop-id">holo-manga.desktop</launchable>
  <icon type="stock">holo-manga</icon>
  <categories>
    <category>Graphics</category>
    <category>Viewer</category>
  </categories>
  <url type="homepage">https://github.com/holo-collab/holo-manga</url>
  <content_rating type="oars-1.1"/>
  <releases>
    <release version="{}"/>
  </releases>
</component>
"#,
        env!("CARGO_PKG_VERSION")
    )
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
        assert!(t.contains("\nExec=\"/home/a/Apps/holo manga\" %u\n"), "{t}");
        assert!(t.contains("\nMimeType=x-scheme-handler/holomanga;\n"), "{t}");
        assert!(t.contains("\nIcon=/home/a/.local/share/icons/hicolor/128x128/apps/holo-manga.png\n"));
        assert!(t.contains("\nStartupWMClass=holo-manga\n"));
        assert!(t.contains("\nType=Application\n"));
    }

    #[test]
    fn the_loose_file_steps_aside_once_the_package_is_installed() {
        let system = dir("system");
        let loose = Path::new("/home/a/Downloads/holo-manga-linux-x64");
        assert!(adds_entry(loose, &system), "no package: the loose file adds its entry");
        std::fs::create_dir_all(system.join("applications")).unwrap();
        std::fs::write(system.join("applications/holo-manga.desktop"), "[Desktop Entry]\n").unwrap();
        assert!(!adds_entry(loose, &system), "the package's entry has the same name, so the loose one would hide it");
        assert!(!adds_entry(Path::new("/usr/bin/holo-manga"), &system));
        let empty = dir("empty");
        assert!(!adds_entry(Path::new("/app/bin/holo-manga"), &empty), "a Flatpak brings its own entry");
        let _ = std::fs::remove_dir_all(&system);
    }

    #[test]
    fn the_entry_the_loose_file_wrote_goes_when_the_package_takes_over() {
        let share = dir("handover");
        assert!(install(&share, Path::new("/home/a/Downloads/holo-manga-linux-x64")));
        assert!(remove_own(&share), "its own entry and icon go");
        assert!(!share.join("applications/holo-manga.desktop").exists());
        assert!(!share.join("icons/hicolor/128x128/apps/holo-manga.png").exists());
        assert!(!remove_own(&share), "nothing left to remove");
        // An entry the person wrote themselves stays.
        std::fs::create_dir_all(share.join("applications")).unwrap();
        std::fs::write(share.join("applications/holo-manga.desktop"), "[Desktop Entry]\nName=Mine\nExec=/opt/x\n").unwrap();
        assert!(!remove_own(&share));
        assert!(share.join("applications/holo-manga.desktop").exists());
        let _ = std::fs::remove_dir_all(&share);
    }

    #[test]
    fn a_package_gets_its_menu_entry_and_icons() {
        let root = dir("package");
        package_files(&root).unwrap();
        let entry = std::fs::read_to_string(root.join("usr/share/applications/holo-manga.desktop")).unwrap();
        assert!(entry.contains("\nExec=holo-manga %u\n"), "{entry}");
        assert!(entry.contains("\nMimeType=x-scheme-handler/holomanga;\n"), "{entry}");
        assert!(entry.contains("\nIcon=holo-manga\n"), "{entry}");
        assert!(entry.contains("\nStartupWMClass=holo-manga\n"));
        for size in [64, 128, 256, 512] {
            let png = root.join(format!("usr/share/icons/hicolor/{size}x{size}/apps/holo-manga.png"));
            assert_eq!(image::image_dimensions(&png).unwrap(), (size, size));
        }
        // Software centres (GNOME Software, Discover) show the name, summary and icon from this.
        let info = std::fs::read_to_string(root.join("usr/share/metainfo/io.github.holo_collab.HoloManga.metainfo.xml")).unwrap();
        assert!(info.contains("<name>Holo Manga</name>"), "{info}");
        assert!(info.contains("<project_license>Apache-2.0</project_license>"), "{info}");
        assert!(info.contains("<launchable type=\"desktop-id\">holo-manga.desktop</launchable>"), "{info}");
        assert!(info.contains("<icon type=\"stock\">holo-manga</icon>"), "{info}");
        assert!(info.contains(&format!("<release version=\"{}\"", env!("CARGO_PKG_VERSION"))), "{info}");
        let _ = std::fs::remove_dir_all(&root);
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
