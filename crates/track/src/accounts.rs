use crate::secret::Token;
use crate::trackers::{self_hosted, tracker, Platform};
use std::path::{Path, PathBuf};

/// A signed-in tracker. `expires_ms` is 0 when the site did not say; `expired` is set when the
/// site refused the token and the person has to sign in again.
pub struct Account {
    pub tracker: i32,
    pub token: Token,
    pub renew: Option<Token>,
    pub expires_ms: i64,
    pub expired: bool,
    /// The site's own id or name for the person (Shikimori and Bangumi need it in their
    /// addresses); `""` when not known.
    pub user: String,
    /// Which of the app's own registrations with the site the token was issued to. A token is
    /// renewed with the registration that issued it, whichever device it is now on. `None` when
    /// not known (a file or backup from before this was kept, or a Mihon backup).
    pub client: Option<Platform>,
}

impl std::fmt::Debug for Account {
    /// No token, ever.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("tracker", &self.tracker)
            .field("token", &"***")
            .field("renew", &self.renew.as_ref().map(|_| "***"))
            .field("expires_ms", &self.expires_ms)
            .field("expired", &self.expired)
            .field("user", &self.user)
            .field("client", &self.client)
            .finish()
    }
}

/// How a platform is written in an account file and in a backup.
pub fn platform_word(p: Platform) -> &'static str {
    if p == Platform::Phone { "phone" } else { "desktop" }
}

pub fn platform_of(word: &str) -> Option<Platform> {
    match word {
        "phone" => Some(Platform::Phone),
        "desktop" => Some(Platform::Desktop),
        _ => None,
    }
}

/// `data_dir/secrets/trackers`, the folder the sign-ins live in.
pub fn accounts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("secrets").join("trackers")
}

fn account_path(data_dir: &Path, tracker: i32) -> PathBuf {
    accounts_dir(data_dir).join(format!("{tracker}.json"))
}

/// Writes a file only this app can read: the folders `0o700`, the file `0o600` (set again after
/// writing, in case an older file kept its mode). It is written beside the real name and moved
/// into place, so a crash never leaves half a file.
pub(crate) fn write_private(data_dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = accounts_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let secrets = dir.parent().unwrap_or(&dir);
        std::fs::set_permissions(secrets, std::fs::Permissions::from_mode(0o700))?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(bytes)?;
    f.sync_all().ok();
    drop(f);
    std::fs::rename(&tmp, path)
}

pub fn save_account(data_dir: &Path, a: &Account) -> std::io::Result<()> {
    let v = serde_json::json!({
        "token": a.token.expose(),
        "renew": a.renew.as_ref().map(|t| t.expose()),
        "expires_ms": a.expires_ms,
        "expired": a.expired,
        "user": a.user,
        "client": a.client.map(platform_word),
    });
    write_private(data_dir, &account_path(data_dir, a.tracker), v.to_string().as_bytes())
}

/// Every readable account of a tracker this build knows. Unreadable files and unknown ids are
/// skipped; nothing from a file is ever logged.
pub fn load_accounts(data_dir: &Path) -> Vec<Account> {
    let Ok(rd) = std::fs::read_dir(accounts_dir(data_dir)) else { return Vec::new() };
    let mut out: Vec<Account> = rd
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? != "json" {
                return None;
            }
            let id: i32 = p.file_stem()?.to_str()?.parse().ok()?;
            tracker(id)?;
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
            // A self-hosted site's switch has no token; for any other site an empty one is no sign-in.
            let token = v["token"].as_str().filter(|t| !t.is_empty() || self_hosted(id))?.to_string();
            Some(Account {
                tracker: id,
                token: Token::new(token),
                renew: v["renew"].as_str().filter(|t| !t.is_empty()).map(|t| Token::new(t.to_string())),
                expires_ms: v["expires_ms"].as_i64().unwrap_or(0),
                expired: v["expired"].as_bool().unwrap_or(false),
                user: v["user"].as_str().unwrap_or("").to_string(),
                client: v["client"].as_str().and_then(platform_of),
            })
        })
        .collect();
    out.sort_by_key(|a| a.tracker);
    out
}

/// Forgets a sign-in. Forgetting one that is not there is fine.
pub fn remove_account(data_dir: &Path, tracker: i32) -> std::io::Result<()> {
    match std::fs::remove_file(account_path(data_dir, tracker)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Whether a sign-in found in a Mihon backup's private settings may be used: only for a site
/// whose sign-in is not tied to Mihon's own registration. MangaUpdates (a plain account session)
/// and Kitsu when this build holds Kitsu's own client pair. Every other site, AniList and
/// MyAnimeList included, asks the person to sign in again.
pub fn takes_mihon_sign_in(tracker: i32) -> bool {
    takes_mihon_sign_in_with(tracker, |t, on| crate::clients::client(t, on).is_some())
}

/// `takes_mihon_sign_in` with the question "does this build hold a client for that site on that
/// platform" answered by `has_client`.
pub fn takes_mihon_sign_in_with(tracker: i32, has_client: impl Fn(i32, crate::trackers::Platform) -> bool) -> bool {
    use crate::trackers::{KITSU, MANGAUPDATES, Platform};
    match tracker {
        MANGAUPDATES => true,
        KITSU => has_client(KITSU, Platform::Phone) || has_client(KITSU, Platform::Desktop),
        _ => false,
    }
}

#[cfg(test)]
pub(crate) fn test_dir(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("holo-track-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::{ANILIST, MYANIMELIST, Platform};

    fn acct(t: i32) -> Account {
        Account { tracker: t, token: Token::new("tok-1".into()), renew: Some(Token::new("ren-1".into())), expires_ms: 1234, expired: false, user: String::new(), client: None }
    }

    #[test]
    fn an_account_is_kept_where_only_this_app_reads_it() {
        let d = test_dir("acct");
        save_account(&d, &acct(ANILIST)).unwrap();
        let got = load_accounts(&d);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].tracker, got[0].token.expose(), got[0].expires_ms, got[0].expired), (ANILIST, "tok-1", 1234, false));
        assert_eq!(got[0].renew.as_ref().unwrap().expose(), "ren-1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&accounts_dir(&d).join("2.json")), 0o600);
            assert_eq!(mode(&accounts_dir(&d)), 0o700);
            assert_eq!(mode(&d.join("secrets")), 0o700);
        }
        // Saving again over an older, looser file tightens it and leaves no half-written file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(accounts_dir(&d).join("2.json"), std::fs::Permissions::from_mode(0o644)).unwrap();
            save_account(&d, &acct(ANILIST)).unwrap();
            assert_eq!(std::fs::metadata(accounts_dir(&d).join("2.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(std::fs::read_dir(accounts_dir(&d)).unwrap().all(|e| e.unwrap().path().extension().unwrap() == "json"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn removing_an_account_forgets_it() {
        let d = test_dir("rm");
        save_account(&d, &acct(MYANIMELIST)).unwrap();
        remove_account(&d, MYANIMELIST).unwrap();
        assert!(load_accounts(&d).is_empty());
        remove_account(&d, MYANIMELIST).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn odd_files_in_the_folder_are_skipped() {
        let d = test_dir("odd");
        save_account(&d, &acct(ANILIST)).unwrap();
        let dir = accounts_dir(&d);
        std::fs::write(dir.join("pending.json"), "{}").unwrap();
        std::fs::write(dir.join("99.json"), r#"{"token":"x"}"#).unwrap();
        std::fs::write(dir.join("1.json"), "not json").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let got = load_accounts(&d);
        assert_eq!(got.iter().map(|a| a.tracker).collect::<Vec<_>>(), vec![ANILIST]);
        assert!(load_accounts(&d.join("nowhere")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_account_keeps_the_sites_user() {
        let d = test_dir("user");
        let mut a = acct(ANILIST);
        a.user = "4242".into();
        save_account(&d, &a).unwrap();
        assert_eq!(load_accounts(&d)[0].user, "4242");
        // A file written before the user was kept loads with none.
        std::fs::write(accounts_dir(&d).join("1.json"), r#"{"token":"t","renew":null,"expires_ms":0,"expired":false}"#).unwrap();
        let old = load_accounts(&d);
        assert_eq!((old[0].tracker, old[0].user.as_str()), (MYANIMELIST, ""));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_account_keeps_the_registration_it_was_issued_to() {
        let d = test_dir("client");
        let mut a = acct(ANILIST);
        a.client = Some(Platform::Desktop);
        save_account(&d, &a).unwrap();
        assert_eq!(load_accounts(&d)[0].client, Some(Platform::Desktop));
        a.client = Some(Platform::Phone);
        save_account(&d, &a).unwrap();
        assert_eq!(load_accounts(&d)[0].client, Some(Platform::Phone));
        // A file from before it was kept, or one with a word this build does not know, has none.
        std::fs::write(accounts_dir(&d).join("2.json"), r#"{"token":"t","renew":null,"expires_ms":0,"expired":false}"#).unwrap();
        assert_eq!(load_accounts(&d)[0].client, None);
        std::fs::write(accounts_dir(&d).join("2.json"), r#"{"token":"t","client":"toaster"}"#).unwrap();
        assert_eq!(load_accounts(&d)[0].client, None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_account_prints_no_token() {
        let s = format!("{:?}", acct(ANILIST));
        assert!(!s.contains("tok-1") && !s.contains("ren-1"), "{s}");
        assert!(s.contains("***"));
    }

    #[test]
    fn no_stage_one_or_two_tracker_takes_mihon_sign_ins() {
        assert!(!takes_mihon_sign_in(ANILIST) && !takes_mihon_sign_in(MYANIMELIST));
        // Nor does a site this build has never heard of.
        assert!(!takes_mihon_sign_in(987_654));
    }

    #[test]
    fn mangaupdates_takes_a_mihon_sign_in_and_kitsu_only_with_its_pair() {
        use crate::trackers::{KITSU, MANGAUPDATES};
        assert!(takes_mihon_sign_in(MANGAUPDATES));
        assert!(!takes_mihon_sign_in(ANILIST) && !takes_mihon_sign_in(MYANIMELIST));
        // Kitsu follows whether this build holds its client pair.
        assert_eq!(takes_mihon_sign_in(KITSU), crate::clients::client(KITSU, crate::trackers::Platform::Phone).is_some() || crate::clients::client(KITSU, crate::trackers::Platform::Desktop).is_some());
        assert!(takes_mihon_sign_in_with(KITSU, |t, _| t == KITSU));
        assert!(!takes_mihon_sign_in_with(KITSU, |_, _| false));
    }
}
