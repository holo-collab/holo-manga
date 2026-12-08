use crate::http::HttpReply;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackError {
    SignedOut,
    TooMany { wait_s: u64 },
    NotFound,
    Temporary(String),
    Permanent(String),
}

/// The words for a send that could not go because the extension (or the helper that hosts it)
/// is not there. A `Temporary` error carrying exactly this text is shown as such in the log.
pub const EXTENSION_MISSING: &str = "extension not available";

/// Sorts a reply into fine or one of the five kinds of trouble.
pub fn sort_reply(r: &HttpReply) -> Result<(), TrackError> {
    match r.status {
        200..=299 => Ok(()),
        401 | 403 => Err(TrackError::SignedOut),
        429 => Err(TrackError::TooMany { wait_s: r.retry_after_s.unwrap_or(60) }),
        404 => Err(TrackError::NotFound),
        500..=599 => Err(TrackError::Temporary(format!("the site answered {}", r.status))),
        s => Err(TrackError::Permanent(format!("the site answered {s}"))),
    }
}

impl TrackError {
    /// The plain reason the log shows.
    pub fn words(&self) -> String {
        match self {
            TrackError::SignedOut => "sign in again",
            TrackError::TooMany { .. } => "the site asked to slow down",
            TrackError::NotFound => "not found on the site",
            TrackError::Temporary(m) if m == EXTENSION_MISSING => EXTENSION_MISSING,
            TrackError::Temporary(_) => "no connection or the site had a problem",
            TrackError::Permanent(m) if m == crate::signin::PERMISSION_MISSING => "Allow every permission and try again",
            TrackError::Permanent(_) => "the site refused it",
        }
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u16, retry: Option<u64>) -> HttpReply {
        HttpReply { status, retry_after_s: retry, body: String::new() }
    }

    #[test]
    fn replies_sort_into_five_kinds() {
        assert_eq!(sort_reply(&reply(401, None)), Err(TrackError::SignedOut));
        assert_eq!(sort_reply(&reply(403, None)), Err(TrackError::SignedOut));
        assert_eq!(sort_reply(&reply(429, Some(42))), Err(TrackError::TooMany { wait_s: 42 }));
        assert_eq!(sort_reply(&reply(429, None)), Err(TrackError::TooMany { wait_s: 60 }));
        assert_eq!(sort_reply(&reply(404, None)), Err(TrackError::NotFound));
        assert!(matches!(sort_reply(&reply(502, None)), Err(TrackError::Temporary(_))));
        assert!(matches!(sort_reply(&reply(400, None)), Err(TrackError::Permanent(_))));
        assert_eq!(sort_reply(&reply(200, None)), Ok(()));
        assert_eq!(sort_reply(&reply(204, None)), Ok(()));
    }

    #[test]
    fn the_reason_is_in_plain_words() {
        assert_eq!(TrackError::SignedOut.words(), "sign in again");
        assert_eq!(TrackError::TooMany { wait_s: 3 }.words(), "the site asked to slow down");
        assert_eq!(TrackError::NotFound.words(), "not found on the site");
        assert_eq!(TrackError::Temporary("x".into()).words(), "no connection or the site had a problem");
        assert_eq!(TrackError::Permanent("x".into()).words(), "the site refused it");
        assert_eq!(TrackError::Temporary(EXTENSION_MISSING.into()).words(), "extension not available");
    }
}
