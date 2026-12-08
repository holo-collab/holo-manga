use crate::entry::{Found, ListEntry, Write};
use crate::error::TrackError;
use crate::http::{HttpReply, HttpRequest};
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat};

/// The person's own place on a site for one title: what a request needs to name it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Remote<'a> {
    /// The site's number for the title.
    pub id: i64,
    /// The list entry's own number (0 when there is none yet or the site has none).
    pub entry_id: i64,
    /// The address the link keeps (some sites read the title from it).
    pub url: &'a str,
    /// The site's own id or name for the person ("" when not known).
    pub user: &'a str,
    /// The extension source a self-hosted title belongs to (0 for none).
    pub source: i64,
    /// The list entry as the worker just read it, so a site that sends whole bodies can fill in
    /// what a change leaves out. None when the title is not on the list.
    pub current: Option<&'a ListEntry>,
}

/// Who the site says the person is.
#[derive(Clone, Debug, PartialEq)]
pub struct Me {
    pub name: String,
    /// The site's own id or name for the person ("" when the site gives none here).
    pub user: String,
    pub score: ScoreFormat,
}

/// One list site as plain data: requests are built, replies are read. Nothing is sent here.
///
/// An action is one request unless the site asks for more: `entry_more` and `save_more` give the
/// next request of a chain (None ends it), and the `_all` readers read every reply of it.
pub trait Api: Sync {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest;
    /// The "id:123" search.
    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest;
    /// The text after "id:" as the site takes it (a number, a slug, base 36). None when it fits
    /// no id of this site. The default takes digits.
    fn by_id_text(&self, text: &str, m: Media, t: &Token) -> Option<HttpRequest> {
        text.trim().parse::<i64>().ok().map(|id| self.by_id(id, m, t))
    }
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError>;
    fn get_entry(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest;
    /// The next request for reading the entry, given the replies so far. None ends the chain.
    fn entry_more(&self, _r: &Remote, _m: Media, _got: &[HttpReply], _t: &Token) -> Option<HttpRequest> {
        None
    }
    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError>;
    /// Reads every reply of the chain. The default reads the first.
    fn read_entry_all(&self, got: &[HttpReply], m: Media) -> Result<Option<ListEntry>, TrackError> {
        match got.first() {
            Some(first) => self.read_entry(&first.body, m),
            None => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }
    fn save(&self, r: &Remote, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest;
    /// The next request for saving, given the replies so far. None ends the chain.
    fn save_more(&self, _r: &Remote, _m: Media, _w: &Write, _tz_offset_ms: i64, _got: &[HttpReply], _t: &Token) -> Option<HttpRequest> {
        None
    }
    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError>;
    /// Reads every reply of a save. The default reads the last.
    fn read_saved_all(&self, got: &[HttpReply], m: Media, _w: &Write, _r: &Remote) -> Result<ListEntry, TrackError> {
        match got.last() {
            Some(last) => self.read_saved(&last.body, m),
            None => Err(TrackError::Permanent("the site gave no reply".into())),
        }
    }
    fn remove(&self, r: &Remote, m: Media, t: &Token) -> HttpRequest;
    /// Whether a reply to a remove means the entry is gone all the same (Kitsu's 500 for one
    /// that was not there).
    fn remove_done(&self, _reply: &HttpReply) -> bool {
        false
    }
    fn whoami(&self, t: &Token) -> HttpRequest;
    fn read_whoami(&self, body: &str) -> Result<Me, TrackError>;
    fn entry_url(&self, remote_id: i64, m: Media) -> String;
    /// Whether a 404 for the entry means "not on the list" (so the title is added) and not an error.
    fn missing_is_404(&self) -> bool {
        false
    }
}

/// The site for a tracker id.
pub fn api(id: i32) -> Option<&'static dyn Api> {
    match id {
        crate::trackers::ANILIST => Some(&crate::anilist::AniList),
        crate::trackers::MYANIMELIST => Some(&crate::myanimelist::MyAnimeList),
        crate::trackers::KITSU => Some(&crate::kitsu::Kitsu),
        crate::trackers::MANGAUPDATES => Some(&crate::mangaupdates::MangaUpdates),
        crate::trackers::SHIKIMORI => Some(&crate::shikimori::Shikimori),
        crate::trackers::BANGUMI => Some(&crate::bangumi::Bangumi),
        crate::trackers::KOMGA => Some(&crate::komga::Komga),
        crate::trackers::KAVITA => Some(&crate::kavita::Kavita),
        crate::trackers::SUWAYOMI => Some(&crate::suwayomi::Suwayomi),
        crate::trackers::HIKKA => Some(&crate::hikka::Hikka),
        crate::trackers::MANGABAKA => Some(&crate::mangabaka::MangaBaka),
        crate::trackers::COMICK => Some(&crate::comick::Comick),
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

/// Text the site wrote with HTML character codes (`&amp;`, `&#39;`, `&#x27;`) as plain text.
pub(crate) fn html_decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let code = &rest[1..e];
            let ch = match code {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => code
                    .strip_prefix('#')
                    .and_then(|n| match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse().ok(),
                    })
                    .and_then(char::from_u32),
            };
            ch.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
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
    use crate::entry::Write;

    #[test]
    fn both_sites_are_found_and_others_are_not() {
        assert!(api(crate::trackers::ANILIST).is_some() && api(crate::trackers::MYANIMELIST).is_some());
        assert!(api(99).is_none());
    }

    fn tok() -> Token {
        Token::new("tok-1".into())
    }

    #[test]
    fn anilist_and_mal_read_a_remote() {
        let r = Remote { id: 1001, ..Default::default() };
        let b = crate::anilist::AniList.get_entry(&r, Media::Manga, &tok()).body.unwrap();
        assert!(b.contains("1001"), "{b}");
        let w = Write { progress: Some(3), ..Default::default() };
        let req = crate::myanimelist::MyAnimeList.save(&r, Media::Anime, &w, 0, &tok());
        assert!(req.url.ends_with("/anime/1001/my_list_status"), "{}", req.url);
        let me = crate::anilist::AniList.read_whoami(include_str!("../testdata/anilist_viewer.json")).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str()), ("Holo Tester", "2001"));
        let me = crate::myanimelist::MyAnimeList.read_whoami(include_str!("../testdata/mal_me.json")).unwrap();
        assert_eq!((me.name.as_str(), me.user.as_str(), me.score), ("Holo Tester", "3001", ScoreFormat::Mal10));
    }

    #[test]
    fn a_chain_ends_at_once_by_default() {
        let r = Remote { id: 1001, entry_id: 5001, ..Default::default() };
        let w = Write { progress: Some(3), ..Default::default() };
        let reply = HttpReply { status: 200, retry_after_s: None, body: include_str!("../testdata/anilist_entry.json").into() };
        for site in [&crate::anilist::AniList as &dyn Api, &crate::myanimelist::MyAnimeList] {
            assert!(site.entry_more(&r, Media::Manga, std::slice::from_ref(&reply), &tok()).is_none());
            assert!(site.save_more(&r, Media::Manga, &w, 0, std::slice::from_ref(&reply), &tok()).is_none());
            assert!(!site.missing_is_404() && !site.remove_done(&reply));
        }
        let one = crate::anilist::AniList.read_entry_all(std::slice::from_ref(&reply), Media::Manga).unwrap();
        assert_eq!(one, crate::anilist::AniList.read_entry(&reply.body, Media::Manga).unwrap());
        assert!(one.is_some());
    }

    #[test]
    fn an_id_search_takes_digits_by_default() {
        let r = crate::anilist::AniList.by_id_text("1001", Media::Manga, &tok()).unwrap();
        assert!(r.body.unwrap().contains("\"id\":1001"));
        assert!(crate::anilist::AniList.by_id_text("x y", Media::Manga, &tok()).is_none());
    }

    #[test]
    fn html_character_codes_become_text() {
        assert_eq!(html_decode("Frieren &amp; Co"), "Frieren & Co");
        assert_eq!(html_decode("a &lt;b&gt; &quot;c&quot; it&#39;s it&#x27;s &apos;x&apos;"), "a <b> \"c\" it's it's 'x'");
        assert_eq!(html_decode("&amp;amp; &unknown; & alone &#xZZ; &#99999999999;"), "&amp; &unknown; & alone &#xZZ; &#99999999999;");
        assert_eq!(html_decode("plain"), "plain");
        assert_eq!(html_decode("caf\u{e9} &#233;"), "caf\u{e9} \u{e9}");
    }

    #[test]
    fn text_is_percent_encoded() {
        assert_eq!(pct("a b&é~"), "a%20b%26%C3%A9~");
    }
}
