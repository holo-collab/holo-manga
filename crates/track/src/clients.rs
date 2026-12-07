use crate::trackers::{ANILIST, MYANIMELIST, Platform};

// The owner's registered client ids go here in Task 17 and nowhere else: no client id may
// appear in any other file. Until then they are empty and no tracker can be signed in to.
pub const ANILIST_PHONE_ID: &str = "";
pub const ANILIST_DESKTOP_ID: &str = "";
pub const MYANIMELIST_PHONE_ID: &str = "";
pub const MYANIMELIST_DESKTOP_ID: &str = "";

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
    fn no_client_until_the_owner_fills_the_file() {
        assert!(client(ANILIST, Platform::Phone).is_none());
        assert!(usable(Platform::Desktop).is_empty());
        assert!(client(99, Platform::Phone).is_none());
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
