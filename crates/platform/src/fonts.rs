//! The system's own fonts, memory-mapped: only the pages actually read cost memory.
//! On a phone they are Android's; on a computer the usual font folders are searched
//! for the same families (or Noto, Segoe UI and DejaVu in their place).

use manga_draw::font::FontSet;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Light = 0,
    Regular = 1,
    Medium = 2,
    Bold = 3,
}

#[cfg(target_os = "android")]
const FALLBACK: &[(&str, u32)] = &[("NotoSansCJK-Regular.ttc", 0), ("DroidSansFallback.ttf", 0)];
/// Fonts that cover Japanese, Chinese and Korean: Linux's Noto, Windows' own, then Droid.
#[cfg(not(target_os = "android"))]
const FALLBACK: &[(&str, u32)] = &[
    ("NotoSansCJK-Regular.ttc", 0),
    ("NotoSansCJK-VF.ttc", 0),
    ("NotoSansCJKjp-Regular.otf", 0),
    // Noto Sans JP, a single file for Japanese: what the iPhone app packs beside its program.
    ("NotoSansJP-Regular.ttf", 0),
    ("NotoSansJP[wght].ttf", 0),
    ("YuGothR.ttc", 0),
    ("msgothic.ttc", 0),
    ("malgun.ttf", 0),
    ("msyh.ttc", 0),
    ("DroidSansFallbackFull.ttf", 0),
    ("DroidSansFallback.ttf", 0),
    // The Mac's: Hiragino Sans for Japanese, then Korean, Chinese and a broad catch-all.
    ("ヒラギノ角ゴシック W3.ttc", 0),
    ("AppleSDGothicNeo.ttc", 0),
    ("Hiragino Sans GB.ttc", 0),
    ("Arial Unicode.ttf", 0),
];

/// The files to try for [weight], in order: Roboto as on the phone, then (on a computer)
/// Noto Sans, Segoe UI and DejaVu, each in that weight before its regular, the Mac's San
/// Francisco (one file holds every weight), then [FALLBACK].
fn wanted(weight: Weight) -> Vec<(&'static str, u32)> {
    let roboto: &[&str] = match weight {
        Weight::Light => &["Roboto-Light.ttf", "Roboto-Regular.ttf"],
        Weight::Regular => &["Roboto-Regular.ttf"],
        Weight::Medium => &["Roboto-Medium.ttf", "Roboto-Regular.ttf"],
        Weight::Bold => &["Roboto-Bold.ttf", "Roboto-Medium.ttf", "Roboto-Regular.ttf"],
    };
    #[cfg(target_os = "android")]
    let desktop: &[&str] = &[];
    #[cfg(not(target_os = "android"))]
    let desktop: &[&str] = match weight {
        Weight::Light => &["NotoSans-Light.ttf", "NotoSans-Regular.ttf", "NotoSans[wght].ttf", "segoeuil.ttf", "segoeui.ttf", "DejaVuSans.ttf", "SFNS.ttf"],
        Weight::Regular => &["NotoSans-Regular.ttf", "NotoSans[wght].ttf", "segoeui.ttf", "DejaVuSans.ttf", "SFNS.ttf"],
        Weight::Medium => &["NotoSans-Medium.ttf", "NotoSans-Regular.ttf", "NotoSans[wght].ttf", "seguisb.ttf", "segoeui.ttf", "DejaVuSans.ttf", "SFNS.ttf"],
        Weight::Bold => &["NotoSans-Bold.ttf", "NotoSans-Regular.ttf", "NotoSans[wght].ttf", "segoeuib.ttf", "segoeui.ttf", "DejaVuSans-Bold.ttf", "DejaVuSans.ttf", "SFNS.ttf"],
    };
    roboto.iter().chain(desktop).map(|&n| (n, 0)).chain(FALLBACK.iter().copied()).collect()
}

/// The system's fonts for one weight, with lighter or heavier ones and then the
/// wide-coverage fonts behind them for anything missing.
pub fn load_weight(weight: Weight) -> FontSet {
    let wght = match weight {
        Weight::Light => 300.0,
        Weight::Regular => 400.0,
        Weight::Medium => 500.0,
        Weight::Bold => 700.0,
    };
    load(&wanted(weight), &format!("{weight:?}"), wght)
}

/// `wght` picks the weight inside fonts that hold them all in one file
/// (Roboto from Android 12 on); single-weight files ignore it.
fn load(files: &[(&str, u32)], what: &str, wght: f32) -> FontSet {
    let mut fonts = Vec::new();
    let mut names = Vec::new();
    for &(name, index) in files {
        let Some(bytes) = map(name) else { continue };
        match ab_glyph::FontRef::try_from_slice_and_index(bytes, index) {
            Ok(mut f) => {
                use ab_glyph::VariableFont;
                f.set_variation(b"wght", wght);
                fonts.push(f);
                names.push(name);
            }
            Err(e) => log::warn!("fonts: {name} unreadable: {e}"),
        }
    }
    if names.is_empty() {
        log::warn!("fonts ({what}): none found");
    } else {
        log::info!("fonts ({what}): loaded {names:?}");
    }
    FontSet::new(fonts)
}

/// The folders fonts are looked for in, most specific first.
fn font_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    return vec![PathBuf::from("/system/fonts")];
    #[cfg(not(target_os = "android"))]
    {
        let mut dirs = Vec::new();
        if let Some(d) = std::env::var_os("HOLO_FONT_DIR") {
            dirs.push(PathBuf::from(d));
        }
        // Fonts shipped with the app, beside it.
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("fonts"))) {
            dirs.push(d);
        }
        if cfg!(windows) {
            for var in ["LOCALAPPDATA", "WINDIR"] {
                if let Some(v) = std::env::var_os(var) {
                    let base = PathBuf::from(v);
                    dirs.push(if var == "WINDIR" { base.join("Fonts") } else { base.join("Microsoft/Windows/Fonts") });
                }
            }
        } else if cfg!(target_os = "macos") {
            if let Some(h) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(h).join("Library/Fonts"));
            }
            dirs.push(PathBuf::from("/Library/Fonts"));
            dirs.push(PathBuf::from("/System/Library/Fonts"));
        } else {
            if let Some(h) = std::env::var_os("HOME") {
                dirs.push(PathBuf::from(&h).join(".local/share/fonts"));
                dirs.push(PathBuf::from(&h).join(".fonts"));
            }
            dirs.push(PathBuf::from("/usr/local/share/fonts"));
            dirs.push(PathBuf::from("/usr/share/fonts"));
        }
        dirs
    }
}

/// How a font file's name is looked up: lower case, with Japanese sound marks that the Mac
/// keeps apart ("キ" + mark) joined to the one letter ("ギ") as the names here are written.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn file_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.to_lowercase().chars() {
        let add = match c {
            '\u{3099}' => 1,
            '\u{309A}' => 2,
            _ => {
                out.push(c);
                continue;
            }
        };
        let joined = match out.chars().last() {
            Some('ウ') if add == 1 => Some('ヴ'),
            Some('う') if add == 1 => Some('ゔ'),
            Some(b) if ('\u{3041}'..='\u{30FA}').contains(&b) => char::from_u32(b as u32 + add),
            _ => None,
        };
        match joined {
            Some(j) => {
                out.pop();
                out.push(j);
            }
            None => out.push(c),
        }
    }
    out
}

/// Every font file under [dirs] (a few folders deep), by lower-case file name; the first one found wins.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn index_dirs(dirs: &[PathBuf]) -> HashMap<String, PathBuf> {
    fn walk(dir: &std::path::Path, depth: u32, out: &mut HashMap<String, PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if depth < 4 {
                    walk(&p, depth + 1, out);
                }
            } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                out.entry(file_key(name)).or_insert(p);
            }
        }
    }
    let mut out = HashMap::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    out
}

/// Where the font file [name] is, if the system has it.
fn find(name: &str) -> Option<PathBuf> {
    static INDEX: std::sync::OnceLock<HashMap<String, PathBuf>> = std::sync::OnceLock::new();
    #[cfg(target_os = "android")]
    {
        let _ = &INDEX;
        let p = font_dirs()[0].join(name);
        return p.exists().then_some(p);
    }
    #[cfg(not(target_os = "android"))]
    INDEX.get_or_init(|| index_dirs(&font_dirs())).get(&file_key(name)).cloned()
}

/// Map a font file for the life of the app (fonts are never unloaded).
fn map(name: &str) -> Option<&'static [u8]> {
    static MAPS: std::sync::Mutex<Vec<(&'static str, &'static [u8])>> = std::sync::Mutex::new(Vec::new());
    let mut maps = MAPS.lock().unwrap();
    if let Some(&(_, b)) = maps.iter().find(|(n, _)| *n == name) {
        return Some(b);
    }
    let file = std::fs::File::open(find(name)?).ok()?;
    // Safety: system font files are read-only and never change while we run.
    let mmap = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let bytes: &'static [u8] = &Box::leak(Box::new(mmap))[..];
    let name: &'static str = Box::leak(name.to_string().into_boxed_str());
    maps.push((name, bytes));
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn noto_sans_jp_is_a_wide_coverage_font_for_every_weight() {
        for w in [Weight::Light, Weight::Regular, Weight::Medium, Weight::Bold] {
            let names: Vec<&str> = wanted(w).iter().map(|(n, _)| *n).collect();
            assert!(names.contains(&"NotoSansJP-Regular.ttf"), "{w:?}");
        }
    }

    #[test]
    fn font_files_are_found_by_name_whatever_their_case_and_folder() {
        let dir = std::env::temp_dir().join(format!("fonts-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("google-noto")).unwrap();
        std::fs::write(dir.join("google-noto/NotoSans-Regular.ttf"), b"x").unwrap();
        std::fs::write(dir.join("YuGothR.ttc"), b"x").unwrap();
        let index = index_dirs(&[dir.clone(), PathBuf::from("/no/such/folder")]);
        assert_eq!(index.get("notosans-regular.ttf"), Some(&dir.join("google-noto/NotoSans-Regular.ttf")));
        assert_eq!(index.get("yugothr.ttc"), Some(&dir.join("YuGothR.ttc")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_weight_tries_its_own_file_first_then_regular_then_wide_coverage_fonts() {
        let bold = wanted(Weight::Bold);
        let names: Vec<&str> = bold.iter().map(|(n, _)| *n).collect();
        let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
        assert!(at("Roboto-Bold.ttf") < at("Roboto-Regular.ttf"));
        assert!(at("Roboto-Regular.ttf") < at(FALLBACK[0].0));
        #[cfg(not(target_os = "android"))]
        {
            assert!(at("NotoSans-Bold.ttf") < at("NotoSans-Regular.ttf"));
            assert!(at("segoeuib.ttf") < at("segoeui.ttf"));
            assert!(names.contains(&"NotoSansCJK-VF.ttc") && names.contains(&"YuGothR.ttc"));
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_mac_uses_san_francisco_then_hiragino_for_japanese() {
        for w in [Weight::Light, Weight::Regular, Weight::Medium, Weight::Bold] {
            let names: Vec<&str> = wanted(w).iter().map(|(n, _)| *n).collect();
            let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
            assert!(at("SFNS.ttf") < at(FALLBACK[0].0), "the Mac's own font before the wide-coverage ones");
            assert!(names.contains(&"ヒラギノ角ゴシック W3.ttc") && names.contains(&"AppleSDGothicNeo.ttc"));
        }
    }

    #[test]
    fn a_name_with_split_japanese_marks_matches_the_joined_one() {
        // The Mac stores "ギ" as "キ" plus a separate mark in file names.
        assert_eq!(file_key("ヒラキ\u{3099}ノ角コ\u{3099}シック W3.ttc"), file_key("ヒラギノ角ゴシック W3.ttc"));
        assert_eq!(file_key("ハ\u{309A}ウ\u{3099}"), "パヴ");
        assert_eq!(file_key("SFNS.TTF"), "sfns.ttf");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_finds_its_system_fonts() {
        assert!(find("SFNS.ttf").is_some());
    }
}
