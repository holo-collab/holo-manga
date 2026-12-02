//! Reads what the app needs to know about an extension straight from its APK:
//! the package name, version, whether it is a manga or anime extension, and the
//! classes to load. The manifest inside an APK is Android's compiled XML format.

use std::collections::HashMap;
use std::io::Read;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtInfo {
    pub pkg: String,
    pub version: String,
    /// The version as a number, which repos list to offer updates.
    pub code: i64,
    pub anime: bool,
    pub nsfw: bool,
    /// Class names as written in the manifest (a leading "." means "inside `pkg`").
    pub classes: Vec<String>,
}

impl ExtInfo {
    /// The full names of the classes to load.
    pub fn class_names(&self) -> Vec<String> {
        self.classes.iter().map(|c| if c.starts_with('.') { format!("{}{c}", self.pkg) } else { c.clone() }).collect()
    }
}

/// Reads an extension APK's details. Fails with a reason a person can read if the file
/// isn't an APK or isn't a Mihon or Aniyomi extension.
pub fn read(apk: &std::path::Path) -> Result<ExtInfo, String> {
    let file = std::fs::File::open(apk).map_err(|e| format!("{}: {e}", apk.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not an APK: {e}"))?;
    let mut bytes = Vec::new();
    zip.by_name("AndroidManifest.xml").map_err(|_| "the APK has no manifest".to_string())?.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    read_manifest(&bytes)
}

/// Reads an extension's details from its compiled `AndroidManifest.xml`.
pub fn read_manifest(bytes: &[u8]) -> Result<ExtInfo, String> {
    let elements = parse(bytes)?;
    let mut pkg = String::new();
    let mut version = String::new();
    let mut code = 0;
    let mut anime = None;
    let mut meta = HashMap::new();
    for (tag, attrs) in &elements {
        match tag.as_str() {
            "manifest" => {
                pkg = attrs.get("package").cloned().unwrap_or_default();
                version = attrs.get("versionName").cloned().unwrap_or_default();
                code = attrs.get("versionCode").and_then(|c| c.parse().ok()).unwrap_or(0);
            }
            "uses-feature" => match attrs.get("name").map(String::as_str) {
                Some("tachiyomi.extension") => anime = Some(false),
                Some("tachiyomi.animeextension") => anime = Some(true),
                _ => {}
            },
            "meta-data" => {
                if let (Some(k), Some(v)) = (attrs.get("name"), attrs.get("value")) {
                    meta.insert(k.clone(), v.clone());
                }
            }
            _ => {}
        }
    }
    let anime = anime.ok_or("not a Mihon or Aniyomi extension")?;
    if pkg.is_empty() {
        return Err("the extension has no package name".into());
    }
    let prefix = if anime { "tachiyomi.animeextension" } else { "tachiyomi.extension" };
    let classes: Vec<String> = meta
        .get(&format!("{prefix}.class"))
        .ok_or("the extension names no classes")?
        .split(';')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    if classes.is_empty() {
        return Err("the extension names no classes".into());
    }
    let nsfw = meta.get(&format!("{prefix}.nsfw")).is_some_and(|v| v == "1" || v == "true");
    Ok(ExtInfo { pkg, version, code, anime, nsfw, classes })
}

fn u16_at(b: &[u8], o: usize) -> Result<u16, String> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "manifest cut short".to_string())
}

fn u32_at(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| "manifest cut short".to_string())
}

/// Every element in the compiled XML, in order, as (tag, attributes by name without namespace).
fn parse(b: &[u8]) -> Result<Vec<(String, HashMap<String, String>)>, String> {
    if b.len() < 8 || u16_at(b, 0)? != 0x0003 {
        return Err("the manifest is not compiled XML".into());
    }
    // The file states its own length: a shorter one was cut off in the download.
    if (u32_at(b, 4)? as usize) > b.len() {
        return Err("manifest cut short".into());
    }
    let mut strings: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut at = u16_at(b, 2)? as usize;
    while at + 8 <= b.len() {
        let kind = u16_at(b, at)?;
        let header = u16_at(b, at + 2)? as usize;
        let size = u32_at(b, at + 4)? as usize;
        if size < 8 {
            return Err("broken manifest chunk".into());
        }
        match kind {
            0x0001 => strings = string_pool(&b[at..(at + size).min(b.len())])?,
            0x0102 => {
                let ext = at + header;
                let name = u32_at(b, ext + 4)? as usize;
                let attr_start = u16_at(b, ext + 8)? as usize;
                let attr_size = u16_at(b, ext + 10)? as usize;
                let count = u16_at(b, ext + 12)? as usize;
                let mut attrs = HashMap::new();
                for i in 0..count {
                    let a = ext + attr_start + i * attr_size;
                    let Some(key) = strings.get(u32_at(b, a + 4)? as usize) else { continue };
                    let raw = u32_at(b, a + 8)?;
                    let data_type = b.get(a + 15).copied().unwrap_or(0);
                    let data = u32_at(b, a + 16)?;
                    let value = match data_type {
                        0x03 => strings.get(data as usize).cloned().unwrap_or_default(),
                        0x12 => (data != 0).to_string(),
                        0x10 | 0x11 => (data as i32).to_string(),
                        _ if raw != u32::MAX => strings.get(raw as usize).cloned().unwrap_or_default(),
                        _ => data.to_string(),
                    };
                    attrs.insert(key.clone(), value);
                }
                out.push((strings.get(name).cloned().unwrap_or_default(), attrs));
            }
            _ => {}
        }
        at += size;
    }
    Ok(out)
}

fn string_pool(c: &[u8]) -> Result<Vec<String>, String> {
    let header = u16_at(c, 2)? as usize;
    let count = u32_at(c, 8)? as usize;
    let utf8 = u32_at(c, 16)? & (1 << 8) != 0;
    let start = u32_at(c, 20)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut o = start + u32_at(c, header + i * 4)? as usize;
        let s = if utf8 {
            // Length in UTF-16 units, then in bytes: one byte each, or two with the top bit set.
            let (_, n) = len8(c, o)?;
            o += n;
            let (len, n) = len8(c, o)?;
            o += n;
            String::from_utf8_lossy(c.get(o..o + len).ok_or("manifest cut short")?).into_owned()
        } else {
            let mut len = u16_at(c, o)? as usize;
            o += 2;
            if len & 0x8000 != 0 {
                len = ((len & 0x7fff) << 16) | u16_at(c, o)? as usize;
                o += 2;
            }
            let units: Vec<u16> = (0..len).map(|k| u16_at(c, o + k * 2)).collect::<Result<_, _>>()?;
            String::from_utf16_lossy(&units)
        };
        out.push(s);
    }
    Ok(out)
}

fn len8(c: &[u8], o: usize) -> Result<(usize, usize), String> {
    let first = *c.get(o).ok_or("manifest cut short")? as usize;
    if first & 0x80 != 0 {
        let second = *c.get(o + 1).ok_or("manifest cut short")? as usize;
        Ok((((first & 0x7f) << 8) | second, 2))
    } else {
        Ok((first, 1))
    }
}
