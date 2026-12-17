//! Reading and writing tracker sign-ins carried inside `.tachibk` backups.

use super::HOLO_SIGN_INS;
use super::wire::{as_str, for_each_field, wire_is_clean, write_bytes, write_i64, write_str};

/// Mihon's text value of one preference: in kotlinx-serialization's polymorphic form
/// (`{1: class name, 2: {1: text}}`) or a plain string. Only called for a key that is wanted.
fn pref_text(value: &[u8]) -> Option<String> {
    let mut inner = None;
    if wire_is_clean(value) {
        for_each_field(value, |n, wt, _, b| {
            if (n, wt) == (2, 2) && inner.is_none() && wire_is_clean(b) {
                for_each_field(b, |n2, wt2, _, t| {
                    if (n2, wt2) == (1, 2) && inner.is_none() {
                        inner = Some(as_str(t));
                    }
                });
            }
        });
    }
    inner.or_else(|| std::str::from_utf8(value).ok().map(str::to_string)).filter(|t| !t.is_empty())
}

/// The sign-ins of a Mihon backup's private preferences (top-level field 104) for the sites
/// `allow` says may be taken, each read from where Mihon keeps it. Every other key and every
/// other site's password is skipped without its value being read.
pub(super) fn read_mihon_sign_ins(pb: &[u8], allow: impl Fn(i32) -> bool) -> Vec<holo_track::accounts::Account> {
    use holo_track::trackers::{KITSU, MANGAUPDATES};
    const TOKEN: &str = "__PRIVATE_track_token_";
    // MangaUpdates keeps its session token and the person's number in the account's "password"
    // and "name" preferences, Kitsu its person's number in the "password" one. Those two keys
    // are read for those two sites only; every other password stays unread.
    const PASSWORD: &str = "__PRIVATE_pref_mangasync_password_";
    const NAME: &str = "__PRIVATE_pref_mangasync_username_";
    let (mut tokens, mut passwords, mut names): (Vec<(i32, String)>, Vec<(i32, String)>, Vec<(i32, String)>) = (Vec::new(), Vec::new(), Vec::new());
    for_each_field(pb, |n, wt, _, b| {
        if (n, wt) != (104, 2) {
            return;
        }
        let (mut key, mut value) = (String::new(), None);
        for_each_field(b, |fn_num, wt, _, fb| match (fn_num, wt) {
            (1, 2) => key = as_str(fb),
            (2, 2) => value = Some(fb),
            _ => {}
        });
        let id_after = |prefix: &str| key.strip_prefix(prefix).and_then(|r| r.parse::<i32>().ok()).filter(|id| allow(*id));
        let (list, id) = if let Some(id) = id_after(TOKEN) {
            (&mut tokens, id)
        } else if let Some(id) = id_after(PASSWORD).filter(|id| matches!(*id, MANGAUPDATES | KITSU)) {
            (&mut passwords, id)
        } else if let Some(id) = id_after(NAME).filter(|id| *id == MANGAUPDATES) {
            (&mut names, id)
        } else {
            return;
        };
        if let Some(text) = value.and_then(pref_text) {
            list.push((id, text));
        }
    });
    let find = |list: &[(i32, String)], id: i32| list.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone());
    let account = |tracker: i32, token: String, renew: Option<String>, expires_ms: i64, user: String| holo_track::accounts::Account {
        tracker,
        token: holo_track::Token::new(token),
        renew: renew.map(holo_track::Token::new),
        expires_ms,
        expired: false,
        user,
        client: None,
    };
    let mut out = Vec::new();
    if let Some(token) = find(&passwords, MANGAUPDATES) {
        out.push(account(MANGAUPDATES, token, None, 0, find(&names, MANGAUPDATES).unwrap_or_default()));
    }
    if let Some(json) = find(&tokens, KITSU) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) {
            if let Some(access) = v["access_token"].as_str().filter(|t| !t.is_empty()) {
                let expires = (v["created_at"].as_i64().unwrap_or(0) + v["expires_in"].as_i64().unwrap_or(0)) * 1000;
                let renew = v["refresh_token"].as_str().filter(|t| !t.is_empty()).map(str::to_string);
                out.push(account(KITSU, access.to_string(), renew, expires, find(&passwords, KITSU).unwrap_or_default()));
            }
        }
    }
    // Any other allowed site keeps a plain token under its own key.
    for (id, token) in tokens.into_iter().filter(|(id, _)| !matches!(*id, MANGAUPDATES | KITSU)) {
        out.push(account(id, token, None, 0, String::new()));
    }
    out
}

/// The sign-ins a restored file brings: a Holo file's own, or, from a Mihon or Aniyomi file,
/// only those of sites that allow it.
pub(super) fn sign_ins_in(pb: &[u8]) -> Vec<holo_track::accounts::Account> {
    let mut holo_file = false;
    for_each_field(pb, |n, wt, _, _| holo_file |= (n, wt) == (HOLO_SIGN_INS, 2));
    if holo_file {
        return holo_sign_ins(pb);
    }
    read_mihon_sign_ins(pb, holo_track::accounts::takes_mihon_sign_in)
}

pub(super) fn holo_sign_ins(pb: &[u8]) -> Vec<holo_track::accounts::Account> {
    let mut out = Vec::new();
    for_each_field(pb, |n, wt, _, b| {
        if (n, wt) != (HOLO_SIGN_INS, 2) {
            return;
        }
        let (mut tracker, mut token, mut renew, mut expires, mut user, mut client) = (0i64, String::new(), String::new(), 0i64, String::new(), None);
        for_each_field(b, |fn_num, wt, v, fb| match (fn_num, wt) {
            (1, 0) => tracker = v as i64,
            (2, 2) => token = as_str(fb),
            (3, 2) => renew = as_str(fb),
            (4, 0) => expires = v as i64,
            (5, 2) => user = as_str(fb),
            // Which of the app's registrations the token was issued to, so it is renewed with it.
            (6, 0) => client = match v {
                1 => Some(holo_track::Platform::Phone),
                2 => Some(holo_track::Platform::Desktop),
                _ => None,
            },
            _ => {}
        });
        // A site this build does not know, or a message with no token, is no sign-in.
        if token.is_empty() || holo_track::trackers::tracker(tracker as i32).is_none() {
            return;
        }
        out.push(holo_track::accounts::Account {
            tracker: tracker as i32,
            token: holo_track::Token::new(token),
            renew: (!renew.is_empty()).then(|| holo_track::Token::new(renew)),
            expires_ms: expires,
            expired: false,
            user,
            client,
        });
    });
    out
}

/// Writes the sign-ins the person asked to carry. A switch (self-hosted site, no token) and a
/// sign-in the site already refused are left out.
pub(super) fn write_sign_ins(pb: &mut Vec<u8>, sign_ins: &[holo_track::accounts::Account]) -> usize {
    let mut n = 0;
    for a in sign_ins.iter().filter(|a| !a.expired && !a.token.expose().is_empty() && !holo_track::trackers::self_hosted(a.tracker)) {
        let mut m = Vec::new();
        write_i64(&mut m, 1, a.tracker as i64);
        write_str(&mut m, 2, a.token.expose());
        if let Some(r) = &a.renew {
            write_str(&mut m, 3, r.expose());
        }
        write_i64(&mut m, 4, a.expires_ms);
        write_str(&mut m, 5, &a.user);
        if let Some(p) = a.client {
            write_i64(&mut m, 6, if p == holo_track::Platform::Phone { 1 } else { 2 });
        }
        write_bytes(pb, HOLO_SIGN_INS, &m);
        n += 1;
    }
    n
}
