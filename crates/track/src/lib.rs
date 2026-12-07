//! Tracker sites (AniList, MyAnimeList) as plain request-building and reply-reading functions.
//! Nothing here touches the network except `http::UreqNet`.

pub mod accounts;
pub mod anilist;
pub mod api;
pub mod clients;
pub mod date;
pub mod entry;
pub mod error;
#[cfg(any(test, feature = "fakes"))]
pub mod fake_site;
pub mod http;
pub mod lazy;
pub mod link;
pub mod loopback;
pub mod queue;
pub mod store;
pub mod myanimelist;
pub mod score;
pub mod secret;
pub mod signin;
pub mod trackers;
pub mod worker;

pub use clients::{Client, client, usable};
pub use entry::{Found, ListEntry, Write};
pub use link::TrackLink;
pub use lazy::Lazy;
pub use worker::{Event, Job, Worker, WorkerConfig};
pub use error::{TrackError, sort_reply};
pub use http::{HttpReply, HttpRequest, Net, UreqNet};
pub use secret::Token;
pub use trackers::{
    ANILIST, MYANIMELIST, Media, Platform, ScoreFormat, SignInKind, Status, TrackerInfo, known, status_code,
    status_of, status_word, statuses, tracker,
};
