use crate::accounts::{Account, accounts_dir, write_private};
use crate::api::pct;
use crate::clients::{Client, Scrambled};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{ANILIST, BANGUMI, COMICK, HIKKA, KITSU, MANGABAKA, MANGAUPDATES, MYANIMELIST, Platform, SHIKIMORI};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::path::{Path, PathBuf};

/// How long a sign-in may wait for the person to come back from the browser.
pub const PENDING_MS: i64 = 600_000;

/// The S256 check value for a verifier: the SHA-256 of its letters, base64url without padding
/// (RFC 7636). Sent when a sign-in starts; the verifier itself goes with the code.
pub fn pkce_s256(verifier: &str) -> String {
    use sha2::{Digest, Sha256};
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// A token that would end within this long is swapped before a request is sent with it.
pub const RENEW_EARLY_MS: i64 = 300_000;

const OAUTH: &str = "https://myanimelist.net/v1/oauth2";

/// What MangaBaka is asked for. The site's registration form had no place for scopes, so they go
/// in the sign-in request.
const MANGABAKA_SCOPES: &str = "library.read library.write offline_access openid";
/// Comick's scopes and the address of its resource server. Also sent in the sign-in request,
/// not fixed at registration.
const COMICK_SCOPES: &str = "library:read library:write offline_access";
const COMICK_RESOURCE: &str = "https://api.comick.dev/integrations/v1";
const COMICK_TOKEN: &str = "https://comick.dev/api/auth/oauth2/token";
const MANGABAKA_TOKEN: &str = "https://mangabaka.org/auth/oauth2/token";

/// What a sign-in return carried.
#[derive(Debug)]
pub enum Returned {
    /// The site handed over a token straight away (AniList). `expires_ms` is 0 when not said.
    Token { tracker: i32, token: Token, expires_ms: i64 },
    /// The site handed over a code to swap for a token (MyAnimeList), with the check value that goes with it.
    Code { tracker: i32, code: Token, verifier: Token, on: Platform },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReturnError {
    NotAReturn,
    NoPending,
    Expired,
    WrongState,
    /// The site's own error word, for example "access_denied".
    Refused(String),
}

struct Pending {
    tracker: i32,
    state: String,
    verifier: String,
    made_ms: i64,
    on: Platform,
}

fn pending_path(data_dir: &Path) -> PathBuf {
    accounts_dir(data_dir).join("pending.json")
}

fn random_text(bytes: usize) -> std::io::Result<String> {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).map_err(|_| std::io::Error::other("no random numbers"))?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

fn save_pending(data_dir: &Path, p: &Pending) -> std::io::Result<()> {
    let v = serde_json::json!({
        "tracker": p.tracker,
        "state": p.state,
        "verifier": p.verifier,
        "made_ms": p.made_ms,
        "on": if p.on == Platform::Phone { "phone" } else { "desktop" },
    });
    write_private(data_dir, &pending_path(data_dir), v.to_string().as_bytes())
}

fn load_pending(data_dir: &Path) -> Option<Pending> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(pending_path(data_dir)).ok()?).ok()?;
    Some(Pending {
        tracker: v["tracker"].as_i64()? as i32,
        state: v["state"].as_str()?.to_string(),
        verifier: v["verifier"].as_str()?.to_string(),
        made_ms: v["made_ms"].as_i64()?,
        on: if v["on"].as_str()? == "phone" { Platform::Phone } else { Platform::Desktop },
    })
}

/// Starts a sign-in: makes a fresh check value for this attempt, keeps it on disk for ten
/// minutes (replacing any older attempt) and gives back the address to open in the browser.
pub fn begin(data_dir: &Path, tracker: i32, on: Platform, c: &Client, now_ms: i64) -> std::io::Result<Token> {
    let address = |p: &Pending| match tracker {
        ANILIST => Some(format!(
            "https://anilist.co/api/v2/oauth/authorize?client_id={}&response_type=token&state={}",
            pct(c.id),
            p.state
        )),
        MYANIMELIST => Some(format!(
            "{OAUTH}/authorize?response_type=code&client_id={}&code_challenge={}&code_challenge_method=plain&state={}&redirect_uri={}",
            pct(c.id),
            p.verifier,
            p.state,
            pct(c.redirect)
        )),
        SHIKIMORI => Some(format!(
            "https://shikimori.io/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&state={}",
            pct(c.id),
            pct(c.redirect),
            p.state
        )),
        BANGUMI => Some(format!(
            "https://bgm.tv/oauth/authorize?client_id={}&response_type=code&redirect_uri={}&state={}",
            pct(c.id),
            pct(c.redirect),
            p.state
        )),
        COMICK => Some(format!(
            "https://comick.dev/api/auth/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&resource={}&state={}&code_challenge={}&code_challenge_method=S256",
            pct(c.id),
            pct(c.redirect),
            pct(COMICK_SCOPES),
            pct(COMICK_RESOURCE),
            p.state,
            pkce_s256(&p.verifier)
        )),
        MANGABAKA => Some(format!(
            "https://mangabaka.org/auth/oauth2/authorize?client_id={}&code_challenge={}&code_challenge_method=S256&response_type=code&scope={}&redirect_uri={}&state={}",
            pct(c.id),
            pkce_s256(&p.verifier),
            pct(MANGABAKA_SCOPES),
            pct(c.redirect),
            p.state
        )),
        HIKKA => Some(format!("https://hikka.io/oauth?reference={}&scope={}&state={}", pct(c.id), pct("readlist,read:user-details"), p.state)),
        _ => None,
    };
    let p = Pending { tracker, state: random_text(32)?, verifier: random_text(64)?, made_ms: now_ms, on };
    let Some(a) = address(&p) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "no sign-in for this tracker"));
    };
    save_pending(data_dir, &p)?;
    Ok(Token::new(a))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `key=value` pairs after `?` and after `#`.
fn params(rest: &str) -> Vec<(String, String)> {
    let rest = rest.trim_start_matches('/');
    let (before, frag) = rest.split_once('#').unwrap_or((rest, ""));
    let query = before.split_once('?').map_or("", |(_, q)| q);
    query
        .split('&')
        .chain(frag.split('&'))
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (percent_decode(k), percent_decode(v)))
        .collect()
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Reads the address the browser ended on (the phone hands it over; on the desktop the listener
/// or a paste does). Anything that is not one of our four return shapes is not a return and
/// leaves the attempt alone. The attempt ends on success, on a wrong check value and when too
/// old. Nothing from the address is put in an error.
pub fn take_return(data_dir: &Path, address: &str, now_ms: i64) -> Result<Returned, ReturnError> {
    let address = address.trim();
    let (tracker, rest) = crate::clients::redirects()
        .iter()
        .find_map(|&(t, prefix)| {
            let rest = address.strip_prefix(prefix)?;
            matches!(rest.chars().next(), None | Some('?' | '#' | '/')).then_some((t, rest))
        })
        .ok_or(ReturnError::NotAReturn)?;
    let p = load_pending(data_dir).ok_or(ReturnError::NoPending)?;
    let end = || {
        let _ = std::fs::remove_file(pending_path(data_dir));
    };
    if now_ms - p.made_ms > PENDING_MS {
        end();
        return Err(ReturnError::Expired);
    }
    let params = params(rest);
    let get = |k: &str| params.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let error = get("error").filter(|e| !e.is_empty());
    let state_ok = match get("state") {
        Some(s) => same(s, &p.state),
        // A refusal may come back without it. So does all of Hikka's: its return carries only the
        // `reference` (its docs give no way to have a check value echoed). That return is taken only
        // for a waiting Hikka attempt (checked just above), once (the attempt ends below), and the
        // reference is worth nothing without this client's secret.
        None => error.is_some() || (tracker == HIKKA && is_reference(get("reference"))),
    };
    if p.tracker != tracker || !state_ok {
        end();
        return Err(ReturnError::WrongState);
    }
    end();
    if let Some(e) = error {
        return Err(ReturnError::Refused(e.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect()));
    }
    match tracker {
        ANILIST => {
            let token = get("access_token").filter(|t| !t.is_empty()).ok_or_else(|| ReturnError::Refused("missing_token".into()))?;
            let expires_ms = get("expires_in").and_then(|s| s.parse::<i64>().ok()).map_or(0, |s| now_ms + s * 1000);
            Ok(Returned::Token { tracker, token: Token::new(token.to_string()), expires_ms })
        }
        _ => {
            // Hikka hands back a reference where the others hand back a code.
            let code = get(if tracker == HIKKA { "reference" } else { "code" }).filter(|t| !t.is_empty()).ok_or_else(|| ReturnError::Refused("missing_code".into()))?;
            Ok(Returned::Code { tracker, code: Token::new(code.to_string()), verifier: Token::new(p.verifier), on: p.on })
        }
    }
}

/// Hikka's reference is a UUID: hex digits and dashes, 36 long. Anything else is not one.
fn is_reference(v: Option<&str>) -> bool {
    v.is_some_and(|r| r.len() == 36 && r.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// Whether a request the desktop listener got belongs to the sign-in waiting now: the path its
/// own site returns on, and the check value of this attempt. Reads only; nothing is ended here
/// (`take_return` does that) and nothing from the address is kept or logged.
pub(crate) fn return_matches(data_dir: &Path, tracker: i32, path_and_query: &str) -> bool {
    // The path this site's desktop return address ends in (AniList's page hands its token on at /token).
    let Some(&(_, address)) = crate::clients::redirects().iter().find(|(t, a)| *t == tracker && a.starts_with("http://")) else { return false };
    let own = address.split_once("://").and_then(|(_, rest)| rest.find('/').map(|i| &rest[i..])).unwrap_or("");
    let want = if tracker == ANILIST { format!("{own}/token") } else { own.to_string() };
    let Some(p) = load_pending(data_dir) else { return false };
    let path = path_and_query.split(['?', '#']).next().unwrap_or("");
    if path != want || p.tracker != tracker {
        return false;
    }
    let ps = params(path_and_query);
    match ps.iter().find(|(k, _)| k == "state") {
        Some((_, v)) => same(v, &p.state),
        // Hikka's return has no check value; see `take_return`.
        None => tracker == HIKKA && is_reference(ps.iter().find(|(k, _)| k == "reference").map(|(_, v)| v.as_str())),
    }
}

/// Drops a waiting sign-in.
pub fn cancel(data_dir: &Path) {
    let _ = std::fs::remove_file(pending_path(data_dir));
}

fn form(url: String, fields: &[(&str, &str)]) -> HttpRequest {
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", pct(v))).collect();
    HttpRequest {
        method: "POST",
        url,
        headers: vec![
            ("Content-Type".into(), "application/x-www-form-urlencoded".into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: Some(body.join("&")),
        ..Default::default()
    }
}

/// Swaps a code for a token (MyAnimeList, Shikimori, Bangumi). The check value is MyAnimeList's; the
/// sites with a secret send the secret instead.
pub fn exchange(tracker: i32, c: &Client, code: &Token, verifier: &Token) -> Option<HttpRequest> {
    let secret = c.secret.reveal();
    match tracker {
        MYANIMELIST => Some(form(
            format!("{OAUTH}/token"),
            &[("client_id", c.id), ("code", code.expose()), ("code_verifier", verifier.expose()), ("grant_type", "authorization_code"), ("redirect_uri", c.redirect)],
        )),
        SHIKIMORI => Some(form(
            "https://shikimori.io/oauth/token".into(),
            &[("grant_type", "authorization_code"), ("client_id", c.id), ("client_secret", secret.expose()), ("code", code.expose()), ("redirect_uri", c.redirect)],
        )),
        BANGUMI => Some(form(
            "https://bgm.tv/oauth/access_token".into(),
            &[("grant_type", "authorization_code"), ("client_id", c.id), ("client_secret", secret.expose()), ("code", code.expose()), ("redirect_uri", c.redirect)],
        )),
        COMICK => Some(form(
            COMICK_TOKEN.into(),
            &[("grant_type", "authorization_code"), ("client_id", c.id), ("code", code.expose()), ("redirect_uri", c.redirect), ("code_verifier", verifier.expose()), ("resource", COMICK_RESOURCE)],
        )),
        MANGABAKA => Some(form(
            MANGABAKA_TOKEN.into(),
            &[
                ("client_id", c.id),
                ("code", code.expose()),
                ("code_verifier", verifier.expose()),
                ("code_challenge_method", "S256"),
                ("grant_type", "authorization_code"),
                ("redirect_uri", c.redirect),
                ("scope", MANGABAKA_SCOPES),
            ],
        )),
        HIKKA => Some(HttpRequest {
            method: "POST",
            url: "https://api.hikka.io/auth/token".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
            body: Some(serde_json::json!({ "request_reference": code.expose(), "client_secret": secret.expose() }).to_string()),
            ..Default::default()
        }),
        _ => None,
    }
}

/// Asks for a new token with the renewal one (MyAnimeList, Shikimori, Bangumi, Kitsu).
pub fn renew(tracker: i32, c: &Client, renew: &Token) -> Option<HttpRequest> {
    let secret = c.secret.reveal();
    match tracker {
        MYANIMELIST => Some(form(format!("{OAUTH}/token"), &[("client_id", c.id), ("refresh_token", renew.expose()), ("grant_type", "refresh_token")])),
        SHIKIMORI => Some(form(
            "https://shikimori.io/oauth/token".into(),
            &[("grant_type", "refresh_token"), ("client_id", c.id), ("client_secret", secret.expose()), ("refresh_token", renew.expose())],
        )),
        KITSU => Some(form(
            "https://kitsu.app/api/oauth/token".into(),
            &[("grant_type", "refresh_token"), ("client_id", c.id), ("client_secret", secret.expose()), ("refresh_token", renew.expose())],
        )),
        COMICK => Some(form(
            COMICK_TOKEN.into(),
            &[("grant_type", "refresh_token"), ("client_id", c.id), ("refresh_token", renew.expose()), ("resource", COMICK_RESOURCE)],
        )),
        MANGABAKA => Some(form(
            MANGABAKA_TOKEN.into(),
            &[("grant_type", "refresh_token"), ("client_id", c.id), ("refresh_token", renew.expose()), ("redirect_uri", c.redirect)],
        )),
        // Bangumi wants the return address again when it renews.
        BANGUMI => Some(form(
            "https://bgm.tv/oauth/access_token".into(),
            &[("grant_type", "refresh_token"), ("client_id", c.id), ("client_secret", secret.expose()), ("refresh_token", renew.expose()), ("redirect_uri", c.redirect)],
        )),
        _ => None,
    }
}

/// The one request of a sign-in with a typed name and password (Kitsu, MangaUpdates). The
/// request holds the password, so it is sent once and dropped; nothing prints it.
pub fn password_request(tracker: i32, c: Option<&Client>, user: &Token, password: &Token) -> Option<HttpRequest> {
    match tracker {
        KITSU => {
            let c = c.filter(|c| !c.id.is_empty() && !c.secret.is_empty())?;
            let secret = c.secret.reveal();
            Some(form(
                "https://kitsu.app/api/oauth/token".into(),
                &[("grant_type", "password"), ("username", user.expose()), ("password", password.expose()), ("client_id", c.id), ("client_secret", secret.expose())],
            ))
        }
        MANGAUPDATES => Some(HttpRequest {
            method: "PUT",
            url: "https://api.mangaupdates.com/v1/account/login".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())],
            body: Some(format!(
                "{{\"username\":{},\"password\":{}}}",
                serde_json::Value::String(user.expose().to_string()),
                serde_json::Value::String(password.expose().to_string())
            )),
            ..Default::default()
        }),
        _ => None,
    }
}

/// Hikka has no renewal token: a token about to end is kept alive by asking the site with it,
/// once to touch it and once for its new end (`read_extension`). None for every other site.
pub fn extend(tracker: i32, token: &Token) -> Option<Vec<HttpRequest>> {
    if tracker != HIKKA {
        return None;
    }
    let get = |url: &str| HttpRequest {
        method: "GET",
        url: url.to_string(),
        headers: vec![("auth".into(), token.expose().to_string()), ("accept".into(), "application/json".into())],
        ..Default::default()
    };
    Some(vec![get("https://api.hikka.io/user/me"), get("https://api.hikka.io/auth/token/info")])
}

/// The new end (in milliseconds) from the reply to `extend`'s last request.
pub fn read_extension(tracker: i32, body: &str) -> Result<i64, TrackError> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    match (tracker, v["expiration"].as_i64()) {
        (HIKKA, Some(secs)) if secs > 0 => Ok(secs * 1000),
        _ => Err(TrackError::Permanent("the reply held no end time".into())),
    }
}

/// Reads the reply to `exchange` or `renew`.
/// Whether a token reply says the site does not know the client it was sent (the registration
/// the token was issued to is not the one that asked to renew it).
pub fn client_refused(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| v["error"].as_str() == Some("invalid_client"))
}

pub fn read_tokens(tracker: i32, body: &str, now_ms: i64) -> Result<Account, TrackError> {
    if tracker == MANGAUPDATES {
        return read_session(body);
    }
    if tracker == HIKKA {
        return read_hikka(body);
    }
    if tracker == MANGABAKA {
        return read_ending_at(tracker, body);
    }
    if tracker == COMICK {
        return read_comick(body);
    }
    if !matches!(tracker, MYANIMELIST | SHIKIMORI | BANGUMI | KITSU) {
        return Err(TrackError::Permanent("this site gives no tokens in a reply".into()));
    }
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    if let Some(e) = v["error"].as_str() {
        return Err(match e {
            "invalid_grant" | "invalid_token" => TrackError::SignedOut,
            _ => TrackError::Permanent("the site refused the sign-in".into()),
        });
    }
    let token = v["access_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no token".into()))?;
    // Shikimori and Kitsu count a token's life from its creation; the others from now.
    let started_ms = if matches!(tracker, SHIKIMORI | KITSU) { v["created_at"].as_i64().map_or(now_ms, |c| c * 1000) } else { now_ms };
    Ok(Account {
        tracker,
        token: Token::new(token.to_string()),
        renew: v["refresh_token"].as_str().filter(|t| !t.is_empty()).map(|t| Token::new(t.to_string())),
        expires_ms: v["expires_in"].as_i64().map_or(0, |s| started_ms + s * 1000),
        expired: false,
        user: String::new(),
        client: None,
    })
}

/// A token reply that says when the token ends as a moment in seconds (`expires_at`), with a
/// renewal token (MangaBaka, Comick).
fn read_ending_at(tracker: i32, body: &str) -> Result<Account, TrackError> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    if let Some(e) = v["error"].as_str() {
        return Err(match e {
            "invalid_grant" | "invalid_token" => TrackError::SignedOut,
            _ => TrackError::Permanent("the site refused the sign-in".into()),
        });
    }
    let token = v["access_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no token".into()))?;
    Ok(Account {
        tracker,
        token: Token::new(token.to_string()),
        renew: v["refresh_token"].as_str().filter(|t| !t.is_empty()).map(|t| Token::new(t.to_string())),
        expires_ms: v["expires_at"].as_i64().filter(|s| *s > 0).map_or(0, |s| s * 1000),
        expired: false,
        user: String::new(),
        client: None,
    })
}

/// What the error says when Comick's reply lacks a lasting sign-in or the permission to write:
/// the person unticked something on the site's page. `TrackError::words` turns it into a sentence.
pub const PERMISSION_MISSING: &str = "permission missing";

/// Comick's token reply. A reply with no renewal token, or whose scope lacks `library:write`,
/// is a refusal (the person can untick either on the site's page).
fn read_comick(body: &str) -> Result<Account, TrackError> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    if v["error"].is_null() {
        let has_refresh = v["refresh_token"].as_str().is_some_and(|t| !t.is_empty());
        let can_write = v["scope"].as_str().is_some_and(|s| s.split_whitespace().any(|w| w == "library:write"));
        if v["access_token"].as_str().is_some_and(|t| !t.is_empty()) && !(has_refresh && can_write) {
            return Err(TrackError::Permanent(PERMISSION_MISSING.into()));
        }
    }
    read_ending_at(COMICK, body)
}

/// Hikka's token reply: the token (`secret`) and when it ends, in seconds. No renewal token.
fn read_hikka(body: &str) -> Result<Account, TrackError> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    let token = v["secret"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| TrackError::Permanent("the reply held no token".into()))?;
    Ok(Account {
        tracker: HIKKA,
        token: Token::new(token.to_string()),
        renew: None,
        expires_ms: v["expiration"].as_i64().filter(|s| *s > 0).map_or(0, |s| s * 1000),
        expired: false,
        user: String::new(),
        client: None,
    })
}

/// MangaUpdates' login reply: a session token (kept as the token, it has no end and no renewal)
/// and the person's number. A reply with no session is the site refusing the name or password;
/// what it says is never copied.
fn read_session(body: &str) -> Result<Account, TrackError> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| TrackError::Permanent("the reply could not be read".into()))?;
    let ctx = &v["context"];
    let token = ctx["session_token"].as_str().filter(|t| !t.is_empty()).ok_or(TrackError::SignedOut)?;
    let user = ctx["uid"].as_i64().map(|n| n.to_string()).or_else(|| ctx["uid"].as_str().map(str::to_string)).unwrap_or_default();
    Ok(Account { tracker: MANGAUPDATES, token: Token::new(token.to_string()), renew: None, expires_ms: 0, expired: false, user, client: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_dir;
    use crate::trackers::{BANGUMI, COMICK, HIKKA, KITSU, MANGABAKA, MANGAUPDATES, SHIKIMORI};

    const T0: i64 = 1_700_000_000_000;

    fn ani() -> Client {
        Client { id: "test-client", secret: Scrambled::plain(""), redirect: "holomanga://anilist-auth" }
    }
    fn mal() -> Client {
        Client { id: "test-client", secret: Scrambled::plain(""), redirect: "holomanga://myanimelist-auth" }
    }
    fn state_of(address: &str) -> String {
        address.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string()
    }

    fn hikka() -> Client {
        Client { id: "test-ref", secret: Scrambled::plain("test-secret"), redirect: "holomanga://hikka-auth" }
    }

    #[test]
    fn hikka_sign_in_asks_with_the_reference_and_scope() {
        let d = test_dir("hik-begin");
        let a = begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap();
        assert!(a.expose().starts_with("https://hikka.io/oauth?reference=test-ref&scope=readlist%2Cread%3Auser-details&state="), "{}", a.expose());
        assert!(!a.expose().contains("redirect_uri"), "Hikka's return address is fixed per client");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_hikka_return_carries_a_reference() {
        let d = test_dir("hik-return");
        let st = state_of(begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap().expose());
        match take_return(&d, &format!("holomanga://hikka-auth?reference=r-1&state={st}"), T0 + 5).unwrap() {
            Returned::Code { tracker, code, on, .. } => assert_eq!((tracker, code.expose(), on), (HIKKA, "r-1", Platform::Phone)),
            _ => panic!("expected a code"),
        }
        // A return with a code word instead of a reference is no return of Hikka's.
        let st = state_of(begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap().expose());
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?code=c-1&state={st}"), T0 + 5).unwrap_err(), ReturnError::Refused("missing_code".into()));
        let _ = std::fs::remove_dir_all(&d);
    }

    const HK_REF: &str = "5f1c1f0e-8d3a-4c52-9a53-0c8f2f6f9a11";

    #[test]
    fn a_hikka_return_without_state_is_taken_once_while_its_sign_in_waits() {
        // Hikka's return carries only `reference`: that is how it really comes back.
        let d = test_dir("hik-nostate");
        begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap();
        match take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}"), T0 + 5).unwrap() {
            Returned::Code { tracker, code, .. } => assert_eq!((tracker, code.expose()), (HIKKA, HK_REF)),
            _ => panic!("expected a code"),
        }
        // once: the attempt ended, a second return finds nothing waiting
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}"), T0 + 6).unwrap_err(), ReturnError::NoPending);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_hikka_return_is_not_taken_for_another_sites_attempt_or_when_old_or_odd() {
        let d = test_dir("hik-nostate2");
        // another site's attempt is waiting
        pending_for(&d, COMICK, Platform::Phone);
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}"), T0 + 1).unwrap_err(), ReturnError::WrongState);
        // too old
        begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap();
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}"), T0 + PENDING_MS + 1).unwrap_err(), ReturnError::Expired);
        // not shaped like a reference, and a state that is given but wrong
        begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap();
        assert_eq!(take_return(&d, "holomanga://hikka-auth?reference=r-1", T0 + 5).unwrap_err(), ReturnError::WrongState);
        begin(&d, HIKKA, Platform::Phone, &hikka(), T0).unwrap();
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}&state=nope"), T0 + 5).unwrap_err(), ReturnError::WrongState);
        // no attempt at all
        assert_eq!(take_return(&d, &format!("holomanga://hikka-auth?reference={HK_REF}"), T0 + 5).unwrap_err(), ReturnError::NoPending);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_hikka_may_come_back_without_state() {
        let d = test_dir("hik-only");
        pending_for(&d, COMICK, Platform::Desktop);
        assert!(!return_matches(&d, COMICK, "/comick?code=c"));
        assert_eq!(take_return(&d, "dev.mangareader.app:/comick-auth?code=c", T0 + 1).unwrap_err(), ReturnError::WrongState);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_listener_takes_hikkas_path() {
        let d = test_dir("hik-lm");
        let c = Client { redirect: "http://127.0.0.1:47821/hikka", ..hikka() };
        let st = state_of(begin(&d, HIKKA, Platform::Desktop, &c, T0).unwrap().expose());
        assert!(return_matches(&d, HIKKA, &format!("/hikka?reference=r&state={st}")));
        assert!(!return_matches(&d, HIKKA, &format!("/comick?reference=r&state={st}")));
        // Hikka's real return has no state; the path, the waiting attempt and a reference shape stand in for it.
        assert!(return_matches(&d, HIKKA, &format!("/hikka?reference={HK_REF}")));
        assert!(!return_matches(&d, HIKKA, "/hikka?reference=r"));
        assert!(!return_matches(&d, HIKKA, &format!("/hikka?reference={HK_REF}&state=nope")));
        assert!(!return_matches(&d, HIKKA, "/hikka"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hikka_swaps_the_reference_with_its_secret() {
        let req = exchange(HIKKA, &hikka(), &Token::new("r-1".into()), &Token::new("unused".into())).unwrap();
        assert_eq!((req.method, req.url.as_str()), ("POST", "https://api.hikka.io/auth/token"));
        let b: serde_json::Value = serde_json::from_str(req.body.as_ref().unwrap()).unwrap();
        assert_eq!((b["request_reference"].as_str(), b["client_secret"].as_str()), (Some("r-1"), Some("test-secret")));
        assert!(req.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v == "application/json"));
        assert!(!format!("{req:?}").contains("test-secret"), "no secret in a printout");
        assert!(renew(HIKKA, &hikka(), &Token::new("x".into())).is_none(), "Hikka has no renewal token");
    }

    #[test]
    fn hikka_tokens_say_when_they_end() {
        let a = read_tokens(HIKKA, include_str!("../testdata/hikka_token.json"), T0).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.expires_ms, a.renew.is_none(), a.expired), (HIKKA, "tok-hk-1", 1_700_086_400_000, true, false));
        assert!(read_tokens(HIKKA, "{}", T0).is_err());
        assert!(read_tokens(HIKKA, "nope", T0).is_err());
        assert!(!format!("{a:?}").contains("tok-hk-1"));
    }

    #[test]
    fn hikka_is_kept_alive_by_two_requests_with_its_token() {
        let reqs = extend(HIKKA, &Token::new("tok-1".into())).unwrap();
        let shown: Vec<(&str, &str)> = reqs.iter().map(|r| (r.method, r.url.as_str())).collect();
        assert_eq!(shown, vec![("GET", "https://api.hikka.io/user/me"), ("GET", "https://api.hikka.io/auth/token/info")]);
        assert!(reqs.iter().all(|r| r.headers.iter().any(|(k, v)| k == "auth" && v == "tok-1")));
        assert!(extend(MYANIMELIST, &Token::new("t".into())).is_none());
        assert_eq!(read_extension(HIKKA, include_str!("../testdata/hikka_token_info.json")).unwrap(), 1_741_867_200_000);
        assert!(read_extension(HIKKA, "{}").is_err());
    }

    fn baka() -> Client {
        Client { id: "test-client", secret: Scrambled::NONE, redirect: "holomanga://mangabaka-auth" }
    }

    #[test]
    fn mangabaka_sign_in_uses_s256_and_state() {
        let d = test_dir("baka-begin");
        let a = begin(&d, MANGABAKA, Platform::Phone, &baka(), T0).unwrap();
        let s = a.expose().to_string();
        assert!(s.starts_with("https://mangabaka.org/auth/oauth2/authorize?client_id=test-client&"), "{s}");
        assert!(s.contains("code_challenge_method=S256") && s.contains("response_type=code"), "{s}");
        assert!(s.contains("scope=library.read%20library.write%20offline_access%20openid"), "{s}");
        assert!(s.contains("redirect_uri=holomanga%3A%2F%2Fmangabaka-auth") && s.contains("&state="), "{s}");
        // The challenge is the S256 of the verifier kept in the waiting file.
        let challenge = s.split("code_challenge=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let verifier = load_pending(&d).unwrap().verifier;
        assert_eq!(challenge, pkce_s256(&verifier));
        assert!(verifier.len() >= 43 && verifier.len() <= 128);
        assert!(!s.contains(&verifier), "the verifier itself is not in the address");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_mangabaka_return_gives_a_code_and_the_verifier() {
        let d = test_dir("baka-return");
        let st = state_of(begin(&d, MANGABAKA, Platform::Phone, &baka(), T0).unwrap().expose());
        let verifier = load_pending(&d).unwrap().verifier;
        match take_return(&d, &format!("holomanga://mangabaka-auth?code=c-1&state={st}"), T0 + 5).unwrap() {
            Returned::Code { tracker, code, verifier: v, on } => assert_eq!((tracker, code.expose(), v.expose(), on), (MANGABAKA, "c-1", verifier.as_str(), Platform::Phone)),
            _ => panic!("expected a code"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mangabaka_exchange_sends_the_verifier() {
        let req = exchange(MANGABAKA, &baka(), &Token::new("c-1".into()), &Token::new("ver-1".into())).unwrap();
        assert_eq!((req.method, req.url.as_str()), ("POST", "https://mangabaka.org/auth/oauth2/token"));
        let b = req.body.clone().unwrap();
        for want in ["client_id=test-client", "code=c-1", "code_verifier=ver-1", "grant_type=authorization_code", "code_challenge_method=S256", "redirect_uri=holomanga%3A%2F%2Fmangabaka-auth"] {
            assert!(b.contains(want), "{want} missing from {b}");
        }
        assert!(!b.contains("client_secret"), "a public client has no secret");
        assert!(!format!("{req:?}").contains("ver-1"), "no verifier in a printout");
    }

    #[test]
    fn mangabaka_renews_without_a_secret() {
        let req = renew(MANGABAKA, &baka(), &Token::new("ren-1".into())).unwrap();
        assert_eq!((req.method, req.url.as_str()), ("POST", "https://mangabaka.org/auth/oauth2/token"));
        let b = req.body.unwrap();
        assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=ren-1") && b.contains("client_id=test-client") && b.contains("redirect_uri="), "{b}");
        assert!(!b.contains("secret"));
    }

    #[test]
    fn mangabaka_tokens_say_when_they_end() {
        let a = read_tokens(MANGABAKA, include_str!("../testdata/baka_tokens.json"), T0).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.renew.as_ref().map(|t| t.expose()), a.expires_ms), (MANGABAKA, "tok-baka-1", Some("ren-baka-1"), 1_741_867_200_000));
        assert!(matches!(read_tokens(MANGABAKA, r#"{"error":"invalid_grant"}"#, T0), Err(TrackError::SignedOut)));
        assert!(read_tokens(MANGABAKA, "{}", T0).is_err());
        assert!(!format!("{a:?}").contains("tok-baka-1"));
    }

    fn comick() -> Client {
        Client { id: "test-client", secret: Scrambled::NONE, redirect: "dev.mangareader.app:/comick-auth" }
    }

    #[test]
    fn comick_sign_in_names_its_resource_and_uses_s256() {
        let d = test_dir("comick-begin");
        let a = begin(&d, COMICK, Platform::Phone, &comick(), T0).unwrap();
        let s = a.expose().to_string();
        assert!(s.starts_with("https://comick.dev/api/auth/oauth2/authorize?response_type=code&client_id=test-client&"), "{s}");
        for want in [
            "resource=https%3A%2F%2Fapi.comick.dev%2Fintegrations%2Fv1",
            "scope=library%3Aread%20library%3Awrite%20offline_access",
            "code_challenge_method=S256",
            "redirect_uri=dev.mangareader.app%3A%2Fcomick-auth",
            "&state=",
        ] {
            assert!(s.contains(want), "{want} missing from {s}");
        }
        let challenge = s.split("code_challenge=").nth(1).unwrap().split('&').next().unwrap().to_string();
        assert_eq!(challenge, pkce_s256(&load_pending(&d).unwrap().verifier));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_reverse_domain_return_is_recognised() {
        // One slash, as registered with the site; a form with two is not this return.
        let d = test_dir("comick-return");
        let st = state_of(begin(&d, COMICK, Platform::Phone, &comick(), T0).unwrap().expose());
        match take_return(&d, &format!("dev.mangareader.app:/comick-auth?code=c&state={st}"), T0 + 5).unwrap() {
            Returned::Code { tracker, code, on, .. } => assert_eq!((tracker, code.expose(), on), (COMICK, "c", Platform::Phone)),
            _ => panic!("expected a code"),
        }
        let st = state_of(begin(&d, COMICK, Platform::Phone, &comick(), T0).unwrap().expose());
        assert_eq!(take_return(&d, &format!("dev.mangareader.app://comick-auth?code=c&state={st}"), T0 + 5).unwrap_err(), ReturnError::NotAReturn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn comick_exchange_and_renewal_carry_the_resource() {
        let req = exchange(COMICK, &comick(), &Token::new("c-1".into()), &Token::new("ver-1".into())).unwrap();
        assert_eq!((req.method, req.url.as_str()), ("POST", "https://comick.dev/api/auth/oauth2/token"));
        let b = req.body.clone().unwrap();
        for want in ["grant_type=authorization_code", "client_id=test-client", "code=c-1", "code_verifier=ver-1", "redirect_uri=dev.mangareader.app%3A%2Fcomick-auth", "resource=https%3A%2F%2Fapi.comick.dev%2Fintegrations%2Fv1"] {
            assert!(b.contains(want), "{want} missing from {b}");
        }
        assert!(!format!("{req:?}").contains("ver-1"));
        let r = renew(COMICK, &comick(), &Token::new("ren-1".into())).unwrap();
        let b = r.body.unwrap();
        assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=ren-1") && b.contains("resource=") && b.contains("client_id=test-client"), "{b}");
    }

    #[test]
    fn comick_refuses_a_sign_in_without_lasting_or_write_permission() {
        let ok = read_tokens(COMICK, include_str!("../testdata/comick_tokens.json"), T0).unwrap();
        assert_eq!((ok.token.expose(), ok.renew.as_ref().map(|t| t.expose()), ok.expires_ms), ("tok-comick-1", Some("ren-comick-1"), 1_741_867_200_000));
        for file in [include_str!("../testdata/comick_tokens_no_refresh.json"), include_str!("../testdata/comick_tokens_no_write.json")] {
            let e = read_tokens(COMICK, file, T0).unwrap_err();
            assert!(matches!(e, TrackError::Permanent(_)), "{e:?}");
            assert_eq!(e.words(), "Allow every permission and try again");
        }
        assert!(matches!(read_tokens(COMICK, r#"{"error":"invalid_grant"}"#, T0), Err(TrackError::SignedOut)));
    }

    #[test]
    fn pkce_s256_matches_the_rfc_example() {
        // RFC 7636, appendix B (the plan had a typo in the verifier: it is "r_wW", not "r7wW").
        assert_eq!(pkce_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn anilist_sign_in_comes_back_with_its_token() {
        let d = test_dir("ani");
        let a = begin(&d, ANILIST, Platform::Phone, &ani(), T0).unwrap();
        assert!(a.expose().starts_with("https://anilist.co/api/v2/oauth/authorize?client_id=test-client&response_type=token&state="));
        let st = state_of(a.expose());
        let back = format!("holomanga://anilist-auth#access_token=tok-9&token_type=Bearer&expires_in=31536000&state={st}");
        match take_return(&d, &back, T0 + 1000).unwrap() {
            Returned::Token { tracker, token, expires_ms } => {
                assert_eq!(tracker, ANILIST);
                assert_eq!(token.expose(), "tok-9");
                assert_eq!(expires_ms, T0 + 1000 + 31_536_000_000);
            }
            _ => panic!("expected a token"),
        }
        assert!(!pending_path(&d).exists(), "the attempt ends on success");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mal_sign_in_asks_with_its_verifier_and_comes_back_with_a_code() {
        let d = test_dir("mal");
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let s = a.expose().to_string();
        assert!(s.starts_with("https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id=test-client&code_challenge="));
        assert!(s.contains("code_challenge_method=plain") && s.contains("redirect_uri=holomanga%3A%2F%2Fmyanimelist-auth"));
        let verifier = s.split("code_challenge=").nth(1).unwrap().split('&').next().unwrap().to_string();
        assert!(verifier.len() >= 43 && verifier.len() <= 128, "PKCE wants 43 to 128 characters");
        let st = state_of(&s);
        assert_ne!(st, verifier);
        match take_return(&d, &format!("holomanga://myanimelist-auth?code=c-1&state={st}"), T0 + 5).unwrap() {
            Returned::Code { tracker, code, verifier: v, on } => {
                assert_eq!((tracker, code.expose(), v.expose(), on), (MYANIMELIST, "c-1", verifier.as_str(), Platform::Phone));
            }
            _ => panic!("expected a code"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_attempt_gets_its_own_check_values_and_a_new_one_replaces_the_old() {
        let d = test_dir("fresh");
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let b = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0 + 1).unwrap();
        assert_ne!(state_of(a.expose()), state_of(b.expose()));
        let old = format!("holomanga://myanimelist-auth?code=c&state={}", state_of(a.expose()));
        assert_eq!(take_return(&d, &old, T0 + 2).unwrap_err(), ReturnError::WrongState);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_wrong_state_is_refused_and_ends_the_attempt() {
        let d = test_dir("wrong");
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let st = state_of(a.expose());
        let bad = "holomanga://myanimelist-auth?code=c-1&state=other";
        assert_eq!(take_return(&d, bad, T0 + 1).unwrap_err(), ReturnError::WrongState);
        let good = format!("holomanga://myanimelist-auth?code=c-1&state={st}");
        assert_eq!(take_return(&d, &good, T0 + 2).unwrap_err(), ReturnError::NoPending);
        // A return for the other site does not match either.
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let st = state_of(a.expose());
        let cross = format!("holomanga://anilist-auth#access_token=t&state={st}");
        assert_eq!(take_return(&d, &cross, T0 + 1).unwrap_err(), ReturnError::WrongState);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_return_after_ten_minutes_is_refused() {
        let d = test_dir("late");
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let back = format!("holomanga://myanimelist-auth?code=c&state={}", state_of(a.expose()));
        assert_eq!(take_return(&d, &back, T0 + PENDING_MS + 1).unwrap_err(), ReturnError::Expired);
        assert!(!pending_path(&d).exists());
        let b = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let back = format!("holomanga://myanimelist-auth?code=c&state={}", state_of(b.expose()));
        assert!(take_return(&d, &back, T0 + PENDING_MS).is_ok(), "exactly ten minutes is still fine");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_sign_in_survives_a_restart_within_ten_minutes() {
        let d = test_dir("restart");
        let st = state_of(begin(&d, ANILIST, Platform::Phone, &ani(), T0).unwrap().expose());
        // Nothing is kept in memory: a later call with only the folder finds the attempt.
        let back = format!("holomanga://anilist-auth#access_token=tok-9&expires_in=60&state={st}");
        assert!(take_return(&d, &back, T0 + 9 * 60_000).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_listener_only_takes_this_attempts_return() {
        let d = test_dir("lm");
        let c = Client { id: "test-client", secret: Scrambled::plain(""), redirect: "http://127.0.0.1:47821/myanimelist" };
        let st = state_of(begin(&d, MYANIMELIST, Platform::Desktop, &c, T0).unwrap().expose());
        assert!(return_matches(&d, MYANIMELIST, &format!("/myanimelist?code=c&state={st}")));
        assert!(!return_matches(&d, MYANIMELIST, "/myanimelist?code=c&state=nope"));
        assert!(!return_matches(&d, MYANIMELIST, "/myanimelist?code=c"));
        assert!(!return_matches(&d, MYANIMELIST, &format!("/anilist/token?access_token=t&state={st}")));
        assert!(!return_matches(&d, ANILIST, &format!("/myanimelist?code=c&state={st}")));
        assert!(!return_matches(&d, 99, &format!("/myanimelist?state={st}")));
        // reading does not end the attempt
        assert!(return_matches(&d, MYANIMELIST, &format!("/myanimelist?code=c&state={st}")));
        cancel(&d);
        assert!(!return_matches(&d, MYANIMELIST, &format!("/myanimelist?code=c&state={st}")));
    }

    fn pending_for(d: &Path, tracker: i32, on: Platform) -> String {
        let p = Pending { tracker, state: "st-1".into(), verifier: "v-1".into(), made_ms: T0, on };
        save_pending(d, &p).unwrap();
        p.state
    }

    #[test]
    fn returns_are_recognised_from_the_registered_addresses() {
        let d = test_dir("reg");
        let st = pending_for(&d, SHIKIMORI, Platform::Phone);
        match take_return(&d, &format!("holomanga://shikimori-auth?code=c-1&state={st}"), T0 + 1).unwrap() {
            Returned::Code { tracker, code, on, .. } => assert_eq!((tracker, code.expose(), on), (SHIKIMORI, "c-1", Platform::Phone)),
            _ => panic!("expected a code"),
        }
        let st = pending_for(&d, BANGUMI, Platform::Desktop);
        match take_return(&d, &format!("http://127.0.0.1:47821/bangumi?code=c-2&state={st}"), T0 + 1).unwrap() {
            Returned::Code { tracker, .. } => assert_eq!(tracker, BANGUMI),
            _ => panic!("expected a code"),
        }
        // The two Stage 1 shapes are still returns, and a site's address does not take another's attempt.
        let st = pending_for(&d, ANILIST, Platform::Desktop);
        assert!(matches!(take_return(&d, &format!("http://127.0.0.1:47821/anilist#access_token=t&state={st}"), T0 + 1), Ok(Returned::Token { tracker: ANILIST, .. })));
        let st = pending_for(&d, SHIKIMORI, Platform::Phone);
        assert_eq!(take_return(&d, &format!("holomanga://bangumi-auth?code=c&state={st}"), T0 + 1).unwrap_err(), ReturnError::WrongState);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_listener_takes_the_new_sites_paths_too() {
        let d = test_dir("lm3");
        let st = pending_for(&d, SHIKIMORI, Platform::Desktop);
        assert!(return_matches(&d, SHIKIMORI, &format!("/shikimori?code=c&state={st}")));
        assert!(!return_matches(&d, SHIKIMORI, &format!("/bangumi?code=c&state={st}")));
        let st = pending_for(&d, BANGUMI, Platform::Desktop);
        assert!(return_matches(&d, BANGUMI, &format!("/bangumi?code=c&state={st}")));
        assert!(!return_matches(&d, KITSU, &format!("/bangumi?code=c&state={st}")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_pasted_desktop_address_is_read() {
        let d = test_dir("paste");
        let c = Client { id: "test-client", secret: Scrambled::plain(""), redirect: "http://127.0.0.1:47821/myanimelist" };
        let st = state_of(begin(&d, MYANIMELIST, Platform::Desktop, &c, T0).unwrap().expose());
        let pasted = format!("  http://127.0.0.1:47821/myanimelist?code=c-2&state={st}\n");
        match take_return(&d, &pasted, T0 + 1).unwrap() {
            Returned::Code { code, on, .. } => assert_eq!((code.expose(), on), ("c-2", Platform::Desktop)),
            _ => panic!("expected a code"),
        }
        let c = Client { id: "test-client", secret: Scrambled::plain(""), redirect: "http://127.0.0.1:47821/anilist" };
        let st = state_of(begin(&d, ANILIST, Platform::Desktop, &c, T0).unwrap().expose());
        let pasted = format!("http://127.0.0.1:47821/anilist#access_token=tok%2B2&expires_in=10&state={st}");
        match take_return(&d, &pasted, T0).unwrap() {
            Returned::Token { token, .. } => assert_eq!(token.expose(), "tok+2", "addresses are percent-decoded"),
            _ => panic!("expected a token"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn something_else_pasted_is_not_a_return() {
        let d = test_dir("other");
        let a = begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap();
        let st = state_of(a.expose());
        for bad in [
            "https://example.com/?code=x",
            "",
            "holomanga://anilist-authx?state=1",
            "http://127.0.0.1:47821/anilistfoo?state=1",
            "http://127.0.0.1:47822/anilist?state=1",
            "http://localhost:47821/anilist?state=1",
        ] {
            assert_eq!(take_return(&d, bad, T0 + 1).unwrap_err(), ReturnError::NotAReturn, "{bad}");
        }
        let good = format!("holomanga://myanimelist-auth?code=c-1&state={st}");
        assert!(take_return(&d, &good, T0 + 2).is_ok(), "the attempt was kept");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_refusal_says_the_sites_word() {
        let d = test_dir("refused");
        let st = state_of(begin(&d, MYANIMELIST, Platform::Phone, &mal(), T0).unwrap().expose());
        let back = format!("holomanga://myanimelist-auth?error=access_denied&state={st}");
        assert_eq!(take_return(&d, &back, T0 + 1).unwrap_err(), ReturnError::Refused("access_denied".into()));
        assert!(!pending_path(&d).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_pending_file_is_kept_where_only_this_app_reads_it() {
        let d = test_dir("rights");
        begin(&d, ANILIST, Platform::Phone, &ani(), T0).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(pending_path(&d)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        cancel(&d);
        assert!(!pending_path(&d).exists());
        cancel(&d);
        assert!(begin(&d, 99, Platform::Phone, &ani(), T0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mal_exchange_and_renew_are_forms() {
        let c = mal();
        let e = exchange(MYANIMELIST, &c, &Token::new("c-1".into()), &Token::new("v-1".into())).unwrap();
        assert_eq!((e.method, e.url.as_str()), ("POST", "https://myanimelist.net/v1/oauth2/token"));
        let b = e.body.clone().unwrap();
        assert!(b.contains("grant_type=authorization_code") && b.contains("code_verifier=v-1") && b.contains("code=c-1"), "{b}");
        assert!(b.contains("client_id=test-client") && b.contains("redirect_uri=holomanga%3A%2F%2Fmyanimelist-auth"), "{b}");
        assert!(!format!("{e:?}").contains("v-1"), "the request prints no secret");
        let r = renew(MYANIMELIST, &c, &Token::new("r-1".into())).unwrap();
        let b = r.body.unwrap();
        assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=r-1"), "{b}");
        assert!(exchange(ANILIST, &ani(), &Token::new("c".into()), &Token::new("v".into())).is_none());
        assert!(renew(ANILIST, &ani(), &Token::new("r".into())).is_none());
    }

    fn shiki() -> Client {
        Client { id: "test-client", secret: Scrambled::plain("test-secret"), redirect: "holomanga://shikimori-auth" }
    }

    #[test]
    fn shikimori_sign_in_asks_for_a_code_with_state() {
        let d = test_dir("shiki");
        let a = begin(&d, SHIKIMORI, Platform::Phone, &shiki(), T0).unwrap();
        assert!(
            a.expose().starts_with("https://shikimori.io/oauth/authorize?client_id=test-client&redirect_uri=holomanga%3A%2F%2Fshikimori-auth&response_type=code&state="),
            "{}",
            a.expose()
        );
        let st = state_of(a.expose());
        match take_return(&d, &format!("holomanga://shikimori-auth?code=c-1&state={st}"), T0 + 1).unwrap() {
            Returned::Code { tracker, code, .. } => assert_eq!((tracker, code.expose()), (SHIKIMORI, "c-1")),
            _ => panic!("expected a code"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn shikimori_exchange_and_renew_carry_the_secret() {
        let c = shiki();
        let e = exchange(SHIKIMORI, &c, &Token::new("c-1".into()), &Token::new("unused".into())).unwrap();
        assert_eq!((e.method, e.url.as_str()), ("POST", "https://shikimori.io/oauth/token"));
        let b = e.body.clone().unwrap();
        assert!(b.contains("grant_type=authorization_code") && b.contains("client_secret=test-secret") && b.contains("code=c-1"), "{b}");
        assert!(b.contains("client_id=test-client") && b.contains("redirect_uri=holomanga%3A%2F%2Fshikimori-auth"), "{b}");
        assert!(!b.contains("unused"), "no check value is sent: {b}");
        assert!(!format!("{e:?}").contains("test-secret") && !format!("{e:?}").contains("c-1"));
        let r = renew(SHIKIMORI, &c, &Token::new("r-1".into())).unwrap();
        assert_eq!(r.url, "https://shikimori.io/oauth/token");
        let b = r.body.unwrap();
        assert!(b.contains("grant_type=refresh_token") && b.contains("client_secret=test-secret") && b.contains("refresh_token=r-1") && b.contains("client_id=test-client"), "{b}");
    }

    #[test]
    fn shikimori_tokens_expire_from_their_creation() {
        let a = read_tokens(SHIKIMORI, include_str!("../testdata/shiki_tokens.json"), T0 + 5_000_000).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.expired), (SHIKIMORI, "tok-shiki-1", false));
        assert_eq!(a.expires_ms, 1_700_086_400_000, "created_at plus expires_in, not now plus expires_in");
        assert_eq!(a.renew.as_ref().unwrap().expose(), "ref-shiki-1");
        assert_eq!(read_tokens(SHIKIMORI, r#"{"error":"invalid_grant"}"#, T0).unwrap_err(), TrackError::SignedOut);
    }

    fn bgm() -> Client {
        Client { id: "test-client", secret: Scrambled::plain("test-secret"), redirect: "holomanga://bangumi-auth" }
    }

    #[test]
    fn bangumi_sign_in_asks_for_a_code_with_state() {
        let d = test_dir("bgm");
        let a = begin(&d, BANGUMI, Platform::Phone, &bgm(), T0).unwrap();
        assert!(
            a.expose().starts_with("https://bgm.tv/oauth/authorize?client_id=test-client&response_type=code&redirect_uri=holomanga%3A%2F%2Fbangumi-auth"),
            "{}",
            a.expose()
        );
        assert!(a.expose().contains("&state="));
        let st = state_of(a.expose());
        match take_return(&d, &format!("holomanga://bangumi-auth?code=c-1&state={st}"), T0 + 1).unwrap() {
            Returned::Code { tracker, code, .. } => assert_eq!((tracker, code.expose()), (BANGUMI, "c-1")),
            _ => panic!("expected a code"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bangumi_exchange_posts_to_its_own_token_address() {
        let e = exchange(BANGUMI, &bgm(), &Token::new("c-1".into()), &Token::new("unused".into())).unwrap();
        assert_eq!((e.method, e.url.as_str()), ("POST", "https://bgm.tv/oauth/access_token"));
        let b = e.body.unwrap();
        assert!(b.contains("grant_type=authorization_code") && b.contains("client_secret=test-secret") && b.contains("code=c-1"), "{b}");
        assert!(b.contains("client_id=test-client") && b.contains("redirect_uri=holomanga%3A%2F%2Fbangumi-auth") && !b.contains("unused"), "{b}");
    }

    #[test]
    fn bangumi_renewal_also_sends_the_return_address() {
        let r = renew(BANGUMI, &bgm(), &Token::new("r-1".into())).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://bgm.tv/oauth/access_token"));
        let b = r.body.unwrap();
        assert!(b.contains("redirect_uri=holomanga%3A%2F%2Fbangumi-auth") && b.contains("client_secret=test-secret"), "{b}");
        assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=r-1") && b.contains("client_id=test-client"), "{b}");
    }

    #[test]
    fn bangumi_tokens_expire_from_now() {
        let a = read_tokens(BANGUMI, include_str!("../testdata/bgm_tokens.json"), T0).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.expired), (BANGUMI, "tok-bgm-1", false));
        assert_eq!(a.expires_ms, T0 + 604_800_000);
        assert_eq!(a.renew.as_ref().unwrap().expose(), "ref-bgm-1");
        assert_eq!(read_tokens(BANGUMI, r#"{"error":"invalid_grant"}"#, T0).unwrap_err(), TrackError::SignedOut);
    }

    fn kit() -> Client {
        Client { id: "test-client", secret: Scrambled::plain("test-secret"), redirect: "" }
    }

    #[test]
    fn kitsu_password_request_is_a_form_with_the_pair() {
        let r = password_request(KITSU, Some(&kit()), &Token::new("a@b.test".into()), &Token::new("pw-secret-1".into())).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://kitsu.app/api/oauth/token"));
        let b = r.body.clone().unwrap();
        assert!(b.contains("grant_type=password") && b.contains("username=a%40b.test") && b.contains("password=pw-secret-1"), "{b}");
        assert!(b.contains("client_id=test-client") && b.contains("client_secret=test-secret"), "{b}");
        assert!(r.headers.iter().any(|(k, v)| k == "Content-Type" && v == "application/x-www-form-urlencoded"));
        let shown = format!("{r:?}");
        assert!(!shown.contains("pw-secret") && !shown.contains("a@b.test") && !shown.contains("test-secret"), "{shown}");
        assert!(password_request(KITSU, None, &Token::new("a".into()), &Token::new("b".into())).is_none(), "no pair, no request");
    }

    #[test]
    fn mu_password_request_is_json_to_login() {
        let r = password_request(MANGAUPDATES, None, &Token::new("holo".into()), &Token::new("pw-secret-1".into())).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("PUT", "https://api.mangaupdates.com/v1/account/login"));
        assert_eq!(r.body.as_deref(), Some(r#"{"username":"holo","password":"pw-secret-1"}"#));
        assert!(r.headers.iter().any(|(k, v)| k == "Content-Type" && v == "application/json"));
        assert!(r.headers.iter().all(|(k, _)| !k.eq_ignore_ascii_case("authorization")), "no token yet");
        assert!(!format!("{r:?}").contains("pw-secret"));
        // A quote in the password stays a quote.
        let r = password_request(MANGAUPDATES, None, &Token::new("a\"b".into()), &Token::new("p\\q".into())).unwrap();
        let v: serde_json::Value = serde_json::from_str(r.body.as_ref().unwrap()).unwrap();
        assert_eq!((v["username"].as_str(), v["password"].as_str()), (Some("a\"b"), Some("p\\q")));
    }

    #[test]
    fn the_other_sites_have_no_password_request() {
        for t in [ANILIST, MYANIMELIST, SHIKIMORI, BANGUMI, 99] {
            assert!(password_request(t, Some(&kit()), &Token::new("a".into()), &Token::new("b".into())).is_none(), "{t}");
        }
    }

    #[test]
    fn mu_login_reply_gives_the_session_and_user() {
        let a = read_tokens(MANGAUPDATES, include_str!("../testdata/mu_login.json"), T0).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.user.as_str(), a.expires_ms, a.expired), (MANGAUPDATES, "tok-mu-1", "4242", 0, false));
        assert!(a.renew.is_none());
        // No session in the reply is a refusal, and its words are not copied.
        let e = read_tokens(MANGAUPDATES, r#"{"status":"exception","reason":"Invalid password pw-leak","context":{}}"#, T0).unwrap_err();
        assert_eq!(e, TrackError::SignedOut);
        assert!(read_tokens(MANGAUPDATES, "not json", T0).is_err());
    }

    #[test]
    fn kitsu_tokens_expire_from_their_creation() {
        let a = read_tokens(KITSU, include_str!("../testdata/kitsu_tokens.json"), T0 + 9_000_000).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.renew.as_ref().map(|t| t.expose().to_string())), (KITSU, "tok-kitsu-1", Some("ref-kitsu-1".to_string())));
        assert_eq!(a.expires_ms, (1_741_780_800 + 2_592_000) * 1000);
        assert_eq!(read_tokens(KITSU, r#"{"error":"invalid_grant","error_description":"pw-leak"}"#, T0).unwrap_err(), TrackError::SignedOut);
    }

    #[test]
    fn kitsu_renews_with_its_pair_at_its_own_address() {
        let r = renew(KITSU, &kit(), &Token::new("r-1".into())).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://kitsu.app/api/oauth/token"));
        let b = r.body.unwrap();
        assert!(b.contains("grant_type=refresh_token") && b.contains("refresh_token=r-1") && b.contains("client_id=test-client") && b.contains("client_secret=test-secret"), "{b}");
        assert!(exchange(KITSU, &kit(), &Token::new("c".into()), &Token::new("v".into())).is_none(), "Kitsu has no code step");
    }

    #[test]
    fn mal_tokens_are_read_with_their_expiry() {
        let a = read_tokens(MYANIMELIST, include_str!("../testdata/mal_tokens.json"), T0).unwrap();
        assert_eq!((a.tracker, a.token.expose(), a.expired), (MYANIMELIST, "tok-mal-1", false));
        assert_eq!(a.renew.as_ref().unwrap().expose(), "ref-mal-1");
        assert_eq!(a.expires_ms, T0 + 2_678_400_000);
        assert_eq!(read_tokens(MYANIMELIST, r#"{"error":"invalid_grant"}"#, T0).unwrap_err(), TrackError::SignedOut);
        assert!(matches!(read_tokens(MYANIMELIST, r#"{"error":"x","hint":"tok-leak"}"#, T0), Err(TrackError::Permanent(m)) if !m.contains("tok-leak")));
        assert!(read_tokens(ANILIST, "{}", T0).is_err());
    }
}
