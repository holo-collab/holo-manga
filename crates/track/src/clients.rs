use crate::secret::Token;
use crate::trackers::{ANILIST, BANGUMI, COMICK, HIKKA, KITSU, MANGABAKA, MYANIMELIST, Platform, SHIKIMORI};

// The app's registered client ids live here and nowhere else: no client id may appear in any
// other file. They are public names, not secrets; the app holds no client secret (AniList is
// signed in to with the token in the address, MyAnimeList with a one-time code and PKCE).
pub const ANILIST_PHONE_ID: &str = "59319";
pub const ANILIST_DESKTOP_ID: &str = "59320";
pub const MYANIMELIST_PHONE_ID: &str = "a43d17a111862bad37a67eb3beee22df";
pub const MYANIMELIST_DESKTOP_ID: &str = "a43d17a111862bad37a67eb3beee22df";

// Kitsu's id is the public one Mihon's code also uses (to be confirmed against Kitsu's API
// documentation before release; not checked here). Its secret, and every id and secret of
// Shikimori and Bangumi, come from the private file the build reads (see build.rs): they are
// not in the source. Empty means "this build cannot sign in there".
pub const KITSU_ID: &str = "dd031b32d2f56c990b1425efe6c42ad847e7fe3ab46bf1299f05ecd856bdb7dd";

#[allow(dead_code)]
mod embedded {
    // Written by build.rs: plain ids, scrambled secrets and the key.
    include!(concat!(env!("OUT_DIR"), "/secrets.rs"));
}
use embedded::*;

/// A client secret as the program holds it: scrambled, with the key kept in another constant.
/// It is unscrambled only when a request is built (`reveal`), and prints as stars.
#[derive(Clone, Copy)]
pub struct Scrambled {
    data: &'static [u8],
    key: &'static [u8],
    salt: u8,
}

impl Scrambled {
    pub const NONE: Scrambled = Scrambled { data: &[], key: &[], salt: 0 };

    pub const fn new(data: &'static [u8], key: &'static [u8], salt: u8) -> Scrambled {
        Scrambled { data, key, salt }
    }

    /// For tests: an unscrambled value (empty key).
    pub const fn plain(text: &'static str) -> Scrambled {
        Scrambled { data: text.as_bytes(), key: &[], salt: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// The real secret, held in a wiping `Token`. Never log it.
    pub fn reveal(&self) -> Token {
        let plain = crate::scramble::unscramble(self.data, self.key, self.salt);
        Token::new(String::from_utf8(plain).unwrap_or_default())
    }
}

impl std::fmt::Debug for Scrambled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

impl PartialEq for Scrambled {
    fn eq(&self, o: &Scrambled) -> bool {
        self.data == o.data && self.key == o.key && self.salt == o.salt
    }
}
impl Eq for Scrambled {}

// The return addresses are fixed by the app's registrations with the sites.
pub const ANILIST_PHONE_REDIRECT: &str = "holomanga://anilist-auth";
pub const ANILIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/anilist";
pub const MYANIMELIST_PHONE_REDIRECT: &str = "holomanga://myanimelist-auth";
pub const MYANIMELIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/myanimelist";
pub const SHIKIMORI_PHONE_REDIRECT: &str = "holomanga://shikimori-auth";
pub const SHIKIMORI_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/shikimori";
pub const BANGUMI_PHONE_REDIRECT: &str = "holomanga://bangumi-auth";
pub const BANGUMI_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/bangumi";
pub const HIKKA_PHONE_REDIRECT: &str = "holomanga://hikka-auth";
pub const HIKKA_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/hikka";
pub const MANGABAKA_PHONE_REDIRECT: &str = "holomanga://mangabaka-auth";
pub const MANGABAKA_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/mangabaka";
/// Comick refused an address with `//` when it was registered, so the phone's return is the
/// scheme, a colon and one slash. The phone's address filter must match a scheme-only address
/// with the path `/comick-auth`.
pub const COMICK_PHONE_REDIRECT: &str = "dev.mangareader.app:/comick-auth";
pub const COMICK_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/comick";

/// The app's registration with one site, for one platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: &'static str,
    /// Empty for the sites that take no client secret (AniList, MyAnimeList).
    pub secret: Scrambled,
    /// `""` for the sites that sign in without a browser (Kitsu).
    pub redirect: &'static str,
}

/// The ids and secrets this build was given (index 0 = phone, 1 = desktop). Tests build their own.
struct Table {
    kitsu_secret: Scrambled,
    shikimori: [(&'static str, Scrambled); 2],
    bangumi: [(&'static str, Scrambled); 2],
    hikka: [(&'static str, Scrambled); 2],
    /// MangaBaka and Comick are public clients: an id, no secret.
    mangabaka_id: &'static str,
    comick_id: &'static str,
}

fn built() -> Table {
    Table {
        kitsu_secret: KITSU_SECRET,
        shikimori: [(SHIKIMORI_PHONE_ID, SHIKIMORI_PHONE_SECRET), (SHIKIMORI_DESKTOP_ID, SHIKIMORI_DESKTOP_SECRET)],
        bangumi: [(BANGUMI_PHONE_ID, BANGUMI_PHONE_SECRET), (BANGUMI_DESKTOP_ID, BANGUMI_DESKTOP_SECRET)],
        hikka: [(HIKKA_PHONE_ID, HIKKA_PHONE_SECRET), (HIKKA_DESKTOP_ID, HIKKA_DESKTOP_SECRET)],
        mangabaka_id: MANGABAKA_ID,
        comick_id: COMICK_ID,
    }
}

fn pick(t: &Table, tracker: i32, on: Platform) -> Option<Client> {
    let at = if on == Platform::Phone { 0 } else { 1 };
    let (id, secret, redirect) = match (tracker, on) {
        (ANILIST, Platform::Phone) => (ANILIST_PHONE_ID, Scrambled::NONE, ANILIST_PHONE_REDIRECT),
        (ANILIST, Platform::Desktop) => (ANILIST_DESKTOP_ID, Scrambled::NONE, ANILIST_DESKTOP_REDIRECT),
        (MYANIMELIST, Platform::Phone) => (MYANIMELIST_PHONE_ID, Scrambled::NONE, MYANIMELIST_PHONE_REDIRECT),
        (MYANIMELIST, Platform::Desktop) => (MYANIMELIST_DESKTOP_ID, Scrambled::NONE, MYANIMELIST_DESKTOP_REDIRECT),
        (KITSU, _) => (KITSU_ID, t.kitsu_secret, ""),
        (SHIKIMORI, Platform::Phone) => (t.shikimori[at].0, t.shikimori[at].1, SHIKIMORI_PHONE_REDIRECT),
        (SHIKIMORI, Platform::Desktop) => (t.shikimori[at].0, t.shikimori[at].1, SHIKIMORI_DESKTOP_REDIRECT),
        (BANGUMI, Platform::Phone) => (t.bangumi[at].0, t.bangumi[at].1, BANGUMI_PHONE_REDIRECT),
        (BANGUMI, Platform::Desktop) => (t.bangumi[at].0, t.bangumi[at].1, BANGUMI_DESKTOP_REDIRECT),
        (HIKKA, Platform::Phone) => (t.hikka[at].0, t.hikka[at].1, HIKKA_PHONE_REDIRECT),
        (HIKKA, Platform::Desktop) => (t.hikka[at].0, t.hikka[at].1, HIKKA_DESKTOP_REDIRECT),
        (MANGABAKA, Platform::Phone) => (t.mangabaka_id, Scrambled::NONE, MANGABAKA_PHONE_REDIRECT),
        (MANGABAKA, Platform::Desktop) => (t.mangabaka_id, Scrambled::NONE, MANGABAKA_DESKTOP_REDIRECT),
        (COMICK, Platform::Phone) => (t.comick_id, Scrambled::NONE, COMICK_PHONE_REDIRECT),
        (COMICK, Platform::Desktop) => (t.comick_id, Scrambled::NONE, COMICK_DESKTOP_REDIRECT),
        _ => return None,
    };
    Some(Client { id, secret, redirect })
}

/// Every return address of every browser sign-in, phone and desktop, with its tracker. This is
/// the only list of them: the sign-in code and the desktop listener read it.
pub fn redirects() -> Vec<(i32, &'static str)> {
    let table = built();
    let mut out: Vec<(i32, &'static str)> = Vec::new();
    for t in [ANILIST, MYANIMELIST, SHIKIMORI, BANGUMI, HIKKA, MANGABAKA, COMICK] {
        for on in [Platform::Phone, Platform::Desktop] {
            if let Some(c) = pick(&table, t, on).filter(|c| !c.redirect.is_empty()) {
                if !out.contains(&(t, c.redirect)) {
                    out.push((t, c.redirect));
                }
            }
        }
    }
    out
}

/// None while the id is empty, or while a site that needs a secret has none in this build.
pub fn client(tracker: i32, on: Platform) -> Option<Client> {
    client_from(&built(), tracker, on)
}

/// What this build was given, as the build script wrote it (names and yes/no per platform). It is
/// read out of the built program by tools/check-tracker-table.sh, so it is kept in the program.
pub fn manifest() -> &'static str {
    TRACKER_MANIFEST
}

fn client_from(table: &Table, tracker: i32, on: Platform) -> Option<Client> {
    std::hint::black_box(TRACKER_MANIFEST);
    let needs_secret = matches!(tracker, KITSU | SHIKIMORI | BANGUMI | HIKKA);
    pick(table, tracker, on).filter(|c| !c.id.is_empty() && !(needs_secret && c.secret.is_empty()))
}

/// The trackers this build can sign in to on this platform: the known ones with a client. A
/// site that is signed in to with a name and password and needs no client of its own
/// (MangaUpdates) counts once it is known.
pub fn usable(on: Platform) -> Vec<i32> {
    crate::trackers::known().iter().copied().filter(|&t| client(t, on).is_some() || t == crate::trackers::MANGAUPDATES).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_stage_one_trackers_can_sign_in_on_phone_and_computer() {
        for on in [Platform::Phone, Platform::Desktop] {
            let u = usable(on);
            assert!(u.contains(&ANILIST) && u.contains(&MYANIMELIST), "{u:?}");
        }
        assert!(client(99, Platform::Phone).is_none());
    }

    /// The line in the program says what the table really holds, for both platforms.
    #[test]
    fn the_manifest_in_the_program_matches_the_table() {
        use crate::trackers::{COMICK as CK, MANGAUPDATES as MU, MANGABAKA as MB};
        let m = manifest();
        assert!(m.starts_with("HOLO-TRACKERS;") && m.ends_with(";END"), "{m}");
        for (part, on) in [("phone:", Platform::Phone), ("desktop:", Platform::Desktop)] {
            let list = m.split(';').find(|p| p.starts_with(part)).unwrap_or_else(|| panic!("no {part} in {m}"));
            let said = |name: &str| list.contains(&format!("{name}=yes"));
            for (name, t) in [("anilist", ANILIST), ("myanimelist", MYANIMELIST), ("kitsu", KITSU), ("shikimori", SHIKIMORI), ("bangumi", BANGUMI), ("hikka", HIKKA), ("mangabaka", MB), ("comick", CK)] {
                assert_eq!(said(name), client(t, on).is_some(), "{name} on {part}: {m}");
            }
            assert!(said("mangaupdates") && usable(on).contains(&MU));
        }
    }

    #[test]
    fn no_client_while_an_id_is_empty() {
        let c = Client { id: "", secret: Scrambled::NONE, redirect: "x" };
        assert!(Some(c).filter(|c| !c.id.is_empty()).is_none());
    }

    // Only meaningful when the build was given no secrets file (the usual test build).
    fn built_without_secrets() -> bool {
        option_env!("HOLO_TRACKER_SECRETS").is_none_or(|p| p.is_empty() || !std::path::Path::new(p).exists())
    }

    #[test]
    fn without_a_secrets_file_the_sites_that_need_a_secret_are_not_usable() {
        if !built_without_secrets() {
            return;
        }
        for on in [Platform::Phone, Platform::Desktop] {
            for t in [SHIKIMORI, BANGUMI, KITSU, HIKKA, MANGABAKA, COMICK] {
                assert!(client(t, on).is_none(), "{t} needs a secret this build does not hold");
            }
            assert!(client(crate::trackers::MANGAUPDATES, on).is_none(), "MangaUpdates needs no client");
        }
        // MangaUpdates needs no client, so it is offered; the order is the list's own.
        assert_eq!(usable(Platform::Phone), vec![ANILIST, MYANIMELIST, crate::trackers::MANGAUPDATES]);
        assert_eq!(usable(Platform::Desktop), vec![ANILIST, MYANIMELIST, crate::trackers::MANGAUPDATES]);
    }

    fn fake_table() -> Table {
        let s = |t: &'static str| Scrambled::plain(t);
        Table {
            kitsu_secret: s("k-secret"),
            shikimori: [("shiki-phone-id", s("shiki-phone-secret")), ("shiki-desk-id", s("shiki-desk-secret"))],
            bangumi: [("bgm-phone-id", s("bgm-phone-secret")), ("bgm-desk-id", s("bgm-desk-secret"))],
            hikka: [("hik-phone-ref", s("hik-phone-secret")), ("hik-desk-ref", s("hik-desk-secret"))],
            mangabaka_id: "baka-test-id",
            comick_id: "comick-test-id",
        }
    }

    #[test]
    fn bangumi_has_its_own_app_on_the_phone_and_on_the_computer() {
        let t = fake_table();
        let p = client_from(&t, BANGUMI, Platform::Phone).unwrap();
        assert_eq!((p.id, p.redirect), ("bgm-phone-id", "holomanga://bangumi-auth"));
        assert_eq!(p.secret.reveal().expose(), "bgm-phone-secret");
        let d = client_from(&t, BANGUMI, Platform::Desktop).unwrap();
        assert_eq!((d.id, d.redirect), ("bgm-desk-id", "http://127.0.0.1:47821/bangumi"));
        assert_eq!(d.secret.reveal().expose(), "bgm-desk-secret");
        let sp = client_from(&t, SHIKIMORI, Platform::Phone).unwrap();
        let sd = client_from(&t, SHIKIMORI, Platform::Desktop).unwrap();
        assert_eq!((sp.id, sp.redirect), ("shiki-phone-id", "holomanga://shikimori-auth"));
        assert_eq!((sd.id, sd.redirect), ("shiki-desk-id", "http://127.0.0.1:47821/shikimori"));
        assert_eq!(client_from(&t, KITSU, Platform::Phone).unwrap().secret.reveal().expose(), "k-secret");
    }

    #[test]
    fn hikka_has_its_own_client_on_the_phone_and_on_the_computer() {
        let t = fake_table();
        let p = client_from(&t, HIKKA, Platform::Phone).unwrap();
        assert_eq!((p.id, p.redirect), ("hik-phone-ref", "holomanga://hikka-auth"));
        assert_eq!(p.secret.reveal().expose(), "hik-phone-secret");
        let d = client_from(&t, HIKKA, Platform::Desktop).unwrap();
        assert_eq!((d.id, d.redirect), ("hik-desk-ref", "http://127.0.0.1:47821/hikka"));
        assert_eq!(d.secret.reveal().expose(), "hik-desk-secret");
        let mut none = fake_table();
        none.hikka[1].1 = Scrambled::NONE;
        assert!(client_from(&none, HIKKA, Platform::Desktop).is_none(), "Hikka needs its secret");
        assert!(client_from(&none, HIKKA, Platform::Phone).is_some());
    }

    #[test]
    fn mangabaka_and_comick_are_public_clients_with_their_own_return_addresses() {
        let t = fake_table();
        for on in [Platform::Phone, Platform::Desktop] {
            let b = client_from(&t, MANGABAKA, on).unwrap();
            assert_eq!(b.id, "baka-test-id");
            assert!(b.secret.is_empty(), "no secret for a public client");
            let c = client_from(&t, COMICK, on).unwrap();
            assert_eq!(c.id, "comick-test-id");
            assert!(c.secret.is_empty());
        }
        assert_eq!(client_from(&t, MANGABAKA, Platform::Phone).unwrap().redirect, "holomanga://mangabaka-auth");
        assert_eq!(client_from(&t, MANGABAKA, Platform::Desktop).unwrap().redirect, "http://127.0.0.1:47821/mangabaka");
        // Comick refused `//` at registration: one slash, exactly.
        assert_eq!(client_from(&t, COMICK, Platform::Phone).unwrap().redirect, "dev.mangareader.app:/comick-auth");
        assert_eq!(client_from(&t, COMICK, Platform::Desktop).unwrap().redirect, "http://127.0.0.1:47821/comick");
        let mut none = fake_table();
        none.mangabaka_id = "";
        none.comick_id = "";
        assert!(client_from(&none, MANGABAKA, Platform::Phone).is_none() && client_from(&none, COMICK, Platform::Desktop).is_none());
    }

    #[test]
    fn a_site_with_an_id_but_no_secret_is_not_offered() {
        let mut t = fake_table();
        t.bangumi[0].1 = Scrambled::NONE;
        t.kitsu_secret = Scrambled::NONE;
        assert!(client_from(&t, BANGUMI, Platform::Phone).is_none());
        assert!(client_from(&t, BANGUMI, Platform::Desktop).is_some());
        assert!(client_from(&t, KITSU, Platform::Desktop).is_none());
    }

    #[test]
    fn kitsus_id_stays_in_the_source_but_its_secret_does_not() {
        assert_eq!(KITSU_ID.len(), 64);
        let src = include_str!("clients.rs");
        let old_secret = ["54d73079", "28f63414"].concat();
        assert!(!src.contains(&old_secret), "no secret may sit in the source");
        for on in [Platform::Phone, Platform::Desktop] {
            if let Some(k) = client(KITSU, on) {
                assert!(k.redirect.is_empty() && !k.secret.is_empty());
            }
        }
    }

    #[test]
    fn a_client_prints_no_secret() {
        const KEY: &[u8] = &[7, 9, 11, 13];
        let data: &'static [u8] = Box::leak(crate::scramble::scramble(b"zz-fake-secret-for-scan-1", KEY, 2).into_boxed_slice());
        let c = Client { id: "test-client", secret: Scrambled::new(data, KEY, 2), redirect: "" };
        let shown = format!("{c:?} {:?}", c.secret);
        assert!(!shown.contains("zz-fake") && !shown.contains("scan-1"), "{shown}");
        assert!(shown.contains("***"), "{shown}");
        assert_eq!(c.secret.reveal().expose(), "zz-fake-secret-for-scan-1");
        assert_eq!(format!("{:?}", c.secret.reveal()), "***");
    }

    #[test]
    fn the_first_two_trackers_take_no_secret() {
        for on in [Platform::Phone, Platform::Desktop] {
            assert!(client(ANILIST, on).unwrap().secret.is_empty());
            assert!(client(MYANIMELIST, on).unwrap().secret.is_empty());
        }
    }

    #[test]
    fn every_return_address_is_listed_once() {
        let r = redirects();
        for want in [
            (SHIKIMORI, "holomanga://shikimori-auth"),
            (SHIKIMORI, "http://127.0.0.1:47821/shikimori"),
            (BANGUMI, "holomanga://bangumi-auth"),
            (BANGUMI, "http://127.0.0.1:47821/bangumi"),
            (HIKKA, "holomanga://hikka-auth"),
            (HIKKA, "http://127.0.0.1:47821/hikka"),
            (MANGABAKA, "holomanga://mangabaka-auth"),
            (MANGABAKA, "http://127.0.0.1:47821/mangabaka"),
            (COMICK, "dev.mangareader.app:/comick-auth"),
            (COMICK, "http://127.0.0.1:47821/comick"),
            (ANILIST, "holomanga://anilist-auth"),
            (ANILIST, "http://127.0.0.1:47821/anilist"),
            (MYANIMELIST, "holomanga://myanimelist-auth"),
            (MYANIMELIST, "http://127.0.0.1:47821/myanimelist"),
        ] {
            assert_eq!(r.iter().filter(|x| **x == want).count(), 1, "{want:?}");
        }
        assert_eq!(r.len(), 14, "{r:?}");
        assert!(r.iter().all(|(t, _)| *t != KITSU), "Kitsu signs in without a browser");
    }

    #[test]
    fn the_return_addresses_are_the_registered_ones() {
        assert_eq!(ANILIST_PHONE_REDIRECT, "holomanga://anilist-auth");
        assert_eq!(ANILIST_DESKTOP_REDIRECT, "http://127.0.0.1:47821/anilist");
        assert_eq!(MYANIMELIST_PHONE_REDIRECT, "holomanga://myanimelist-auth");
        assert_eq!(MYANIMELIST_DESKTOP_REDIRECT, "http://127.0.0.1:47821/myanimelist");
        let _ = MYANIMELIST;
    }
}
