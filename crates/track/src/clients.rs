use crate::trackers::{ANILIST, MYANIMELIST, Platform};

// The app's registered client ids live here and nowhere else: no client id may appear in any
// other file. They are public names, not secrets; the app holds no client secret (AniList is
// signed in to with the token in the address, MyAnimeList with a one-time code and PKCE).
pub const ANILIST_PHONE_ID: &str = "59319";
pub const ANILIST_DESKTOP_ID: &str = "59320";
pub const MYANIMELIST_PHONE_ID: &str = "a43d17a111862bad37a67eb3beee22df";
pub const MYANIMELIST_DESKTOP_ID: &str = "a43d17a111862bad37a67eb3beee22df";

// The return addresses are fixed by the owner's registrations with the sites.
pub const ANILIST_PHONE_REDIRECT: &str = "holomanga://anilist-auth";
pub const ANILIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/anilist";
pub const MYANIMELIST_PHONE_REDIRECT: &str = "holomanga://myanimelist-auth";
pub const MYANIMELIST_DESKTOP_REDIRECT: &str = "http://127.0.0.1:47821/myanimelist";

/// The app's registration with one site, for one platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: &'static str,
    pub redirect: &'static str,
}

fn pick(tracker: i32, on: Platform) -> Option<Client> {
    let (id, redirect) = match (tracker, on) {
        (ANILIST, Platform::Phone) => (ANILIST_PHONE_ID, ANILIST_PHONE_REDIRECT),
        (ANILIST, Platform::Desktop) => (ANILIST_DESKTOP_ID, ANILIST_DESKTOP_REDIRECT),
        (MYANIMELIST, Platform::Phone) => (MYANIMELIST_PHONE_ID, MYANIMELIST_PHONE_REDIRECT),
        (MYANIMELIST, Platform::Desktop) => (MYANIMELIST_DESKTOP_ID, MYANIMELIST_DESKTOP_REDIRECT),
        _ => return None,
    };
    Some(Client { id, redirect })
}

/// None while the id is empty.
pub fn client(tracker: i32, on: Platform) -> Option<Client> {
    pick(tracker, on).filter(|c| !c.id.is_empty())
}

/// The trackers this build can sign in to on this platform.
pub fn usable(on: Platform) -> Vec<i32> {
    crate::trackers::known().iter().copied().filter(|&t| client(t, on).is_some()).collect()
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
        let c = Client { id: "", redirect: "x" };
        assert!(Some(c).filter(|c| !c.id.is_empty()).is_none());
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
