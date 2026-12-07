use crate::entry::{Found, ListEntry, Write};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat};

/// One list site as plain data: requests are built, replies are read. Nothing is sent here.
pub trait Api: Sync {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest;
    /// The "id:123" search.
    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest;
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError>;
    fn get_entry(&self, remote_id: i64, m: Media, t: &Token) -> HttpRequest;
    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError>;
    fn save(&self, remote_id: i64, entry_id: i64, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest;
    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError>;
    fn remove(&self, remote_id: i64, entry_id: i64, m: Media, t: &Token) -> HttpRequest;
    fn whoami(&self, t: &Token) -> HttpRequest;
    fn read_whoami(&self, body: &str) -> Result<(String, ScoreFormat), TrackError>;
    fn entry_url(&self, remote_id: i64, m: Media) -> String;
}

/// The site for a tracker id.
pub fn api(id: i32) -> Option<&'static dyn Api> {
    match id {
        crate::trackers::ANILIST => Some(&crate::anilist::AniList),
        crate::trackers::MYANIMELIST => Some(&crate::myanimelist::MyAnimeList),
        _ => None,
    }
}

/// Percent-encodes text for an address or a form (letters, digits and `-._~` stay).
pub(crate) fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A calendar day the site holds (it has no time zone) as a moment. Noon UTC, so the day
/// shows the same in every zone from 12 hours behind to 11 hours ahead.
pub(crate) fn day_noon_utc(y: i32, m: u32, d: u32) -> i64 {
    crate::date::from_ymd(y, m.max(1), d.max(1), 0) + 12 * 3_600_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sites_are_found_and_others_are_not() {
        assert!(api(crate::trackers::ANILIST).is_some() && api(crate::trackers::MYANIMELIST).is_some());
        assert!(api(3).is_none());
    }

    #[test]
    fn text_is_percent_encoded() {
        assert_eq!(pct("a b&é~"), "a%20b%26%C3%A9~");
    }
}
