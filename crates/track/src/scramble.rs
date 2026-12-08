// The scrambling of the app's client secrets. The build script (build.rs) includes this file
// too, so the program that scrambles and the program that unscrambles are one piece of code.
// This hides a secret from a plain search of the built file; it is not encryption, because the
// key has to travel in the program for the app to use the secret.
#![allow(dead_code)]


/// The names the secrets file may hold, one `name=value` per line (see build.rs for the list).
/// Pairs: `<site>_phone_id`/`_secret` and `<site>_desktop_id`/`_secret`; a pair needs both halves.
const PAIR_SITES: [&str; 3] = ["bangumi", "shikimori", "hikka"];

fn keystream(key: &[u8], salt: u8, i: usize) -> u8 {
    if key.is_empty() {
        return 0;
    }
    key[i % key.len()] ^ salt.wrapping_add(i as u8).wrapping_mul(167).rotate_left(3)
}

/// Hides `plain` behind the key. `salt` differs per secret so equal secrets look different.
pub fn scramble(plain: &[u8], key: &[u8], salt: u8) -> Vec<u8> {
    plain.iter().enumerate().map(|(i, b)| b ^ keystream(key, salt, i)).collect()
}

/// The reverse of `scramble` (the same operation).
pub fn unscramble(data: &[u8], key: &[u8], salt: u8) -> Vec<u8> {
    scramble(data, key, salt)
}

fn parse(text: &str) -> std::collections::HashMap<String, String> {
    let mut m = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if !k.is_empty() && !v.is_empty() {
                m.insert(k, v.to_string());
            }
        }
    }
    m
}

fn bytes_literal(b: &[u8]) -> String {
    b.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
}

/// The Rust source the build script writes: plain ids, scrambled secrets, and the key in its own
/// constant. A site that has no pair gets empty values, so the app does not offer it.
pub fn generate(file_text: &str, key: &[u8]) -> String {
    let values = parse(file_text);
    let get = |name: &str| values.get(name).cloned().unwrap_or_default();
    let mut out = String::new();
    out.push_str(&format!("pub const KEY: &[u8] = &[{}];\n", bytes_literal(key)));
    let mut salt: u8 = 0;
    let mut emit = |out: &mut String, name: &str, secret: &str| {
        salt = salt.wrapping_add(1);
        out.push_str(&format!(
            "pub const {name}: crate::clients::Scrambled = crate::clients::Scrambled::new(&[{}], KEY, {salt});\n",
            bytes_literal(&scramble(secret.as_bytes(), key, salt))
        ));
    };
    for site in PAIR_SITES {
        let pair = |on: &str| {
            let (id, secret) = (get(&format!("{site}_{on}_id")), get(&format!("{site}_{on}_secret")));
            if id.is_empty() || secret.is_empty() { None } else { Some((id, secret)) }
        };
        let (phone, desktop) = (pair("phone"), pair("desktop"));
        let both = (phone.clone().or(desktop.clone()).unwrap_or_default(), desktop.or(phone).unwrap_or_default());
        let up = site.to_ascii_uppercase();
        out.push_str(&format!("pub const {up}_PHONE_ID: &str = {:?};\n", both.0.0));
        emit(&mut out, &format!("{up}_PHONE_SECRET"), &both.0.1);
        out.push_str(&format!("pub const {up}_DESKTOP_ID: &str = {:?};\n", both.1.0));
        emit(&mut out, &format!("{up}_DESKTOP_SECRET"), &both.1.1);
    }
    emit(&mut out, "KITSU_SECRET", &get("kitsu_secret"));
    // MangaBaka and Comick are public clients: an id and no secret.
    out.push_str(&format!("pub const MANGABAKA_ID: &str = {:?};\n", get("mangabaka_id")));
    out.push_str(&format!("pub const COMICK_ID: &str = {:?};\n", get("comick_id")));
    out.push_str(&format!("pub const TRACKER_MANIFEST: &str = {:?};\n", manifest(file_text)));
    out
}

/// The tracker sites this build holds what they need for, per platform, as one line the
/// check script reads out of the built program (names and yes/no, never a value). It is
/// worked out from the same file text as the constants, so it says what they hold.
pub fn manifest(file_text: &str) -> String {
    let values = parse(file_text);
    let has = |name: &str| values.get(name).is_some_and(|v| !v.is_empty());
    let mut out = String::from("HOLO-TRACKERS");
    for on in ["phone", "desktop"] {
        let other = if on == "phone" { "desktop" } else { "phone" };
        let pair = |site: &str, p: &str| has(&format!("{site}_{p}_id")) && has(&format!("{site}_{p}_secret"));
        let mut sites: Vec<(&str, bool)> = vec![("anilist", true), ("myanimelist", true), ("kitsu", has("kitsu_secret")), ("mangaupdates", true)];
        for site in ["shikimori", "bangumi", "hikka"] {
            sites.push((site, pair(site, on) || pair(site, other)));
        }
        sites.push(("mangabaka", has("mangabaka_id")));
        sites.push(("comick", has("comick_id")));
        let list: Vec<String> = sites.iter().map(|(n, y)| format!("{n}={}", if *y { "yes" } else { "no" })).collect();
        out.push_str(&format!(";{on}:{}", list.join(",")));
    }
    out.push_str(";END");
    out
}

/// What the generated source holds, read back for the tests.
#[cfg(test)]
struct Generated(String);

#[cfg(test)]
fn parse_generated(src: &str) -> Generated {
    Generated(src.to_string())
}

#[cfg(test)]
impl Generated {
    fn line(&self, name: &str) -> &str {
        let head = format!("pub const {name}:");
        self.0.lines().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("no {name}"))
    }
    fn text(&self, name: &str) -> String {
        let l = self.line(name);
        l.split('"').nth(1).unwrap_or("").to_string()
    }
    fn secret(&self, name: &str, key: &[u8]) -> String {
        let l = self.line(name);
        let inner = l.split("&[").nth(1).unwrap().split(']').next().unwrap();
        let data: Vec<u8> = inner.split(',').filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
        let salt: u8 = l.rsplit(", ").next().unwrap().trim_end_matches(");").parse().unwrap();
        String::from_utf8(unscramble(&data, key, salt)).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [
        0x91, 0x13, 0xe7, 0x5a, 0x0c, 0xd4, 0x38, 0x6f, 0xa2, 0x4b, 0x77, 0x01, 0xfe, 0x29, 0xc5, 0x8d, 0x60, 0x3a, 0xb9, 0x15, 0xee, 0x42, 0x07,
        0xdc, 0x74, 0xa8, 0x2f, 0x93, 0x58, 0xcb, 0x10, 0x6e,
    ];

    #[test]
    fn scrambling_then_unscrambling_gives_the_secret_back() {
        for plain in ["zz-fake-secret-for-scan-1", "a", "", "héllo wörld 日本"] {
            let data = scramble(plain.as_bytes(), &KEY, 3);
            assert_eq!(data.len(), plain.len());
            assert_eq!(unscramble(&data, &KEY, 3), plain.as_bytes());
        }
    }

    #[test]
    fn the_scrambled_bytes_do_not_hold_the_plain_letters() {
        let plain = b"zz-fake-secret-for-scan-1";
        let data = scramble(plain, &KEY, 0);
        assert!(!data.windows(4).any(|w| plain.windows(4).any(|p| p == w)), "no four plain letters in a row");
        // A different slot gives different bytes for the same secret.
        assert_ne!(data, scramble(plain, &KEY, 1));
    }

    #[test]
    fn an_empty_key_leaves_the_bytes_alone_for_tests() {
        assert_eq!(unscramble(b"abc", &[], 0), b"abc");
    }

    #[test]
    fn the_secrets_file_is_read_by_name_and_a_single_pair_serves_both_platforms() {
        let text = "# comment\n\nbangumi_phone_id = bp-id\nbangumi_phone_secret=bp-secret\nshikimori_desktop_id=sd-id\nshikimori_desktop_secret=sd-secret\nkitsu_secret=ks\nunknown_name=zzz\nbroken line\nhikka_phone_id=only-id\n";
        let src = generate(text, &KEY);
        let g = parse_generated(&src);
        // Phone and desktop apps each have their own pair for Bangumi: desktop has none, so it falls back to phone.
        assert_eq!(g.text("BANGUMI_PHONE_ID"), "bp-id");
        assert_eq!(g.text("BANGUMI_DESKTOP_ID"), "bp-id");
        assert_eq!(g.secret("BANGUMI_PHONE_SECRET", &KEY), "bp-secret");
        assert_eq!(g.secret("BANGUMI_DESKTOP_SECRET", &KEY), "bp-secret");
        assert_eq!(g.text("SHIKIMORI_PHONE_ID"), "sd-id");
        assert_eq!(g.secret("SHIKIMORI_PHONE_SECRET", &KEY), "sd-secret");
        assert_eq!(g.secret("KITSU_SECRET", &KEY), "ks");
        // A pair needs both halves; an id alone is not a pair.
        assert_eq!(g.text("HIKKA_PHONE_ID"), "");
        assert_eq!(g.secret("HIKKA_PHONE_SECRET", &KEY), "");
        assert!(!src.contains("bp-secret") && !src.contains("sd-secret") && !src.contains("zzz"));
    }

    #[test]
    fn the_two_public_clients_need_only_an_id() {
        let g = parse_generated(&generate("mangabaka_id = baka-id\ncomick_id=comick-id\n", &KEY));
        assert_eq!(g.text("MANGABAKA_ID"), "baka-id");
        assert_eq!(g.text("COMICK_ID"), "comick-id");
        let none = parse_generated(&generate("", &KEY));
        assert_eq!((none.text("MANGABAKA_ID"), none.text("COMICK_ID")), (String::new(), String::new()));
    }

    #[test]
    fn no_file_text_gives_empty_everything() {
        let g = parse_generated(&generate("", &KEY));
        assert_eq!(g.text("BANGUMI_PHONE_ID"), "");
        assert_eq!(g.secret("KITSU_SECRET", &KEY), "");
    }

    #[test]
    fn the_manifest_names_what_each_platform_has_and_holds_no_value() {
        let text = "bangumi_phone_id=bp-id\nbangumi_phone_secret=bp-secret\nshikimori_desktop_id=sd-id\nkitsu_secret=ks\nhikka_desktop_id=h\nhikka_desktop_secret=hs\ncomick_id=c\n";
        let m = manifest(text);
        assert!(m.starts_with("HOLO-TRACKERS;phone:anilist=yes,myanimelist=yes,kitsu=yes,mangaupdates=yes,shikimori=no,bangumi=yes,hikka=yes,mangabaka=no,comick=yes;desktop:"), "{m}");
        assert!(m.ends_with(";END") && m.contains("desktop:anilist=yes"), "{m}");
        assert!(!m.contains("bp-secret") && !m.contains("sd-id") && !m.contains("ks,"), "no value in it: {m}");
        assert!(manifest("").contains("kitsu=no,mangaupdates=yes,shikimori=no,bangumi=no,hikka=no,mangabaka=no,comick=no"));
    }
}
