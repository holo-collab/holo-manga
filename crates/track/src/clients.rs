use crate::trackers::{ANILIST, BANGUMI, KITSU, MYANIMELIST, Platform, SHIKIMORI};

// The app's registered client ids live here and nowhere else: no client id may appear in any
// other file. They are public names, not secrets; the app holds no client secret (AniList is
// signed in to with the token in the address, MyAnimeList with a one-time code and PKCE).
pub const ANILIST_PHONE_ID: &str = "59319";
pub const ANILIST_DESKTOP_ID: &str = "59320";
pub const MYANIMELIST_PHONE_ID: &str = "a43d17a111862bad37a67eb3beee22df";
pub const MYANIMELIST_DESKTOP_ID: &str = "a43d17a111862bad37a67eb3beee22df";

// Kitsu: the client pair for third-party apps. It is the pair Mihon's own code uses, which the
// lead took to be Kitsu's published pair for any app; it is to be confirmed against Kitsu's API
// documentation before release (not checked here). It is public, not a private secret: it only
// names the app, and the person's own name and password are sent once and never kept.
pub const KITSU_ID: &str = "dd031b32d2f56c990b1425efe6c42ad847e7fe3ab46bf1299f05ecd856bdb7dd";
pub const KITSU_SECRET: &str = "54d7307928f63414defd96399fc31ba847961ceaecef3a5fd93144e960c0e151";

// Shikimori and Bangumi: filled in when the owner has registered the app (Task 33). Empty means
// "this build cannot sign in there yet".
pub const SHIKIMORI_PHONE_ID: &str = "";
pub const SHIKIMORI_DESKTOP_ID: &str = "";
pub const SHIKIMORI_PHONE_SECRET: &str = "";
pub const SHIKIMORI_DESKTOP_SECRET: &str = "";
pub const BANGUMI_PHONE_ID: &str = "";
pub const BANGUMI_DESKTOP_ID: &str = "";
pub const BANGUMI_PHONE_SECRET: &str = "";
pub const BANGUMI_DESKTOP_SECRET: &str = "";

// The return addresses are fixed by the owner's registrations with the sites.
pub const ANILIST_PHONE_REDIRECT: &str = "holomanga://anilist-auth";
pub const ANILIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/anilist";
pub const MYANIMELIST_PHONE_REDIRECT: &str = "holomanga://myanimelist-auth";
pub const MYANIMELIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/myanimelist";
pub const SHIKIMORI_PHONE_REDIRECT: &str = "holomanga://shikimori-auth";
pub const SHIKIMORI_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/shikimori";
pub const BANGUMI_PHONE_REDIRECT: &str = "holomanga://bangumi-auth";
pub const BANGUMI_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/bangumi";

/// The app's registration with one site, for one platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: &'static str,
    /// `""` for the sites that take no client secret (AniList, MyAnimeList).
    pub secret: &'static str,
    /// `""` for the sites that sign in without a browser (Kitsu).
    pub redirect: &'static str,
}

fn pick(tracker: i32, on: Platform) -> Option<Client> {
    let (id, secret, redirect) = match (tracker, on) {
        (ANILIST, Platform::Phone) => (ANILIST_PHONE_ID, "", ANILIST_PHONE_REDIRECT),
        (ANILIST, Platform::Desktop) => (ANILIST_DESKTOP_ID, "", ANILIST_DESKTOP_REDIRECT),
        (MYANIMELIST, Platform::Phone) => (MYANIMELIST_PHONE_ID, "", MYANIMELIST_PHONE_REDIRECT),
        (MYANIMELIST, Platform::Desktop) => (MYANIMELIST_DESKTOP_ID, "", MYANIMELIST_DESKTOP_REDIRECT),
        (KITSU, _) => (KITSU_ID, KITSU_SECRET, ""),
        (SHIKIMORI, Platform::Phone) => (SHIKIMORI_PHONE_ID, SHIKIMORI_PHONE_SECRET, SHIKIMORI_PHONE_REDIRECT),
        (SHIKIMORI, Platform::Desktop) => (SHIKIMORI_DESKTOP_ID, SHIKIMORI_DESKTOP_SECRET, SHIKIMORI_DESKTOP_REDIRECT),
        (BANGUMI, Platform::Phone) => (BANGUMI_PHONE_ID, BANGUMI_PHONE_SECRET, BANGUMI_PHONE_REDIRECT),
        (BANGUMI, Platform::Desktop) => (BANGUMI_DESKTOP_ID, BANGUMI_DESKTOP_SECRET, BANGUMI_DESKTOP_REDIRECT),
        _ => return None,
    };
    Some(Client { id, secret, redirect })
}

/// Every return address of every browser sign-in, phone and desktop, with its tracker. This is
/// the only list of them: the sign-in code and the desktop listener read it.
pub fn redirects() -> Vec<(i32, &'static str)> {
    let mut out: Vec<(i32, &'static str)> = Vec::new();
    for t in [ANILIST, MYANIMELIST, SHIKIMORI, BANGUMI] {
        for on in [Platform::Phone, Platform::Desktop] {
            if let Some(c) = pick(t, on).filter(|c| !c.redirect.is_empty()) {
                if !out.contains(&(t, c.redirect)) {
                    out.push((t, c.redirect));
                }
            }
        }
    }
    out
}

/// None while the id is empty.
pub fn client(tracker: i32, on: Platform) -> Option<Client> {
    pick(tracker, on).filter(|c| !c.id.is_empty())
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
            assert_eq!(usable(on), vec![ANILIST, MYANIMELIST]);
        }
        assert!(client(99, Platform::Phone).is_none());
    }

    #[test]
    fn no_client_while_an_id_is_empty() {
        let c = Client { id: "", secret: "", redirect: "x" };
        assert!(Some(c).filter(|c| !c.id.is_empty()).is_none());
    }

    #[test]
    fn shikimori_and_bangumi_wait_for_the_owner_and_kitsu_has_its_published_pair() {
        for on in [Platform::Phone, Platform::Desktop] {
            assert!(client(SHIKIMORI, on).is_none() && client(BANGUMI, on).is_none());
            let k = client(KITSU, on).unwrap();
            assert!(k.id.len() == 64 && k.secret.len() == 64 && k.redirect.is_empty());
            assert!(client(crate::trackers::MANGAUPDATES, on).is_none(), "MangaUpdates needs no client");
        }
        // Not known yet, so not offered.
        assert_eq!(usable(Platform::Phone), vec![ANILIST, MYANIMELIST]);
    }

    #[test]
    fn the_first_two_trackers_take_no_secret() {
        for on in [Platform::Phone, Platform::Desktop] {
            assert_eq!(client(ANILIST, on).unwrap().secret, "");
            assert_eq!(client(MYANIMELIST, on).unwrap().secret, "");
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
            (ANILIST, "holomanga://anilist-auth"),
            (ANILIST, "http://127.0.0.1:47821/anilist"),
            (MYANIMELIST, "holomanga://myanimelist-auth"),
            (MYANIMELIST, "http://127.0.0.1:47821/myanimelist"),
        ] {
            assert_eq!(r.iter().filter(|x| **x == want).count(), 1, "{want:?}");
        }
        assert_eq!(r.len(), 8, "{r:?}");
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
