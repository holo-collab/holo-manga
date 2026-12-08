//! The number forms two sites ask for: Hikka's title numbers (made from each title's name on
//! the site, as Mihon makes them) and Comick's (its 8-letter ids as numbers).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Hikka's number for a title name: the first 8 bytes of the name-based UUID Java's
/// `UUID.nameUUIDFromBytes` makes, as a number that is never negative.
pub fn hikka_id(slug: &str) -> i64 {
    let mut d = crate::md5::md5(slug.as_bytes());
    // Version 3 and the variant bits, as `nameUUIDFromBytes` sets them (they sit in byte 6, in the first 8).
    d[6] = (d[6] & 0x0f) | 0x30;
    d[8] = (d[8] & 0x3f) | 0x80;
    let first = u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
    (first & i64::MAX as u64) as i64
}

/// Comick's 8-letter id as a number (6 bytes, base64url, most significant byte first).
/// None when the text is not 8 letters of that alphabet.
pub fn comick_id(hid: &str) -> Option<i64> {
    if hid.len() != 8 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(hid).ok().filter(|b| b.len() == 6)?;
    Some(bytes.iter().fold(0i64, |acc, b| (acc << 8) | *b as i64))
}

/// The 8-letter id for a Comick number. None when the number does not fit in 48 bits.
pub fn comick_hid(id: i64) -> Option<String> {
    if !(0..1i64 << 48).contains(&id) {
        return None;
    }
    let bytes: Vec<u8> = (0..6).map(|i| (id >> (8 * (5 - i))) as u8).collect();
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hikka_numbers_match_javas_name_uuid() {
        // Made once with Java (jshell, the same code Mihon runs):
        //   System.out.println(java.util.UUID.nameUUIDFromBytes("berserk-5a1e7d".getBytes()).getMostSignificantBits() & Long.MAX_VALUE);
        //   System.out.println(java.util.UUID.nameUUIDFromBytes("x".getBytes()).getMostSignificantBits() & Long.MAX_VALUE);
        assert_eq!(hikka_id("berserk-5a1e7d"), 266_037_069_564_819_277);
        assert_eq!(hikka_id("x"), 2_149_594_028_072_251_444);
        assert!(hikka_id("anything at all") >= 0);
    }

    #[test]
    fn comick_hids_go_both_ways() {
        let n = comick_id("AbCdEfGh").unwrap();
        assert_eq!(comick_hid(n).unwrap(), "AbCdEfGh");
        // 6 bytes, most significant first: "AAAAAAAB" is the bytes 0,0,0,0,0,1.
        assert_eq!(comick_id("AAAAAAAB"), Some(1));
        assert_eq!(comick_hid(1).unwrap(), "AAAAAAAB");
        assert_eq!(comick_id("short"), None);
        assert_eq!(comick_id("toolongtext"), None);
        assert_eq!(comick_id("AbCd+fGh"), None, "not the url-safe alphabet");
        assert_eq!(comick_hid(-1), None);
        assert_eq!(comick_hid(1 << 48), None);
        assert_eq!(comick_hid((1 << 48) - 1).unwrap(), "________");
    }
}
