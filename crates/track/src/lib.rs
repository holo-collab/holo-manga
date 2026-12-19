//! Tracker sites (AniList, MyAnimeList and the ones added after them) as plain request-building and reply-reading functions.
//! Nothing here touches the network except `http::UreqNet`.

pub mod accounts;
pub mod anilist;
pub mod bangumi;
pub mod api;
pub mod clients;
pub mod comick;
pub mod date;
pub mod entry;
pub mod error;
pub mod extras;
#[cfg(any(test, feature = "fakes"))]
pub mod fake_site;
pub mod hikka;
pub mod http;
pub mod ids;
pub mod kavita;
pub mod kitsu;
pub mod komga;
pub mod lazy;
pub mod link;
pub(crate) mod md5;
pub mod loopback;
pub mod mangabaka;
pub mod queue;
pub mod store;
pub mod mangaupdates;
pub mod myanimelist;
pub mod score;
pub mod scramble;
pub mod secret;
pub mod shikimori;
pub mod signin;
pub mod suwayomi;
pub mod trackers;
pub mod worker;

pub use clients::{Client, client, usable};
pub use entry::{CrossIds, Found, ListEntry, Write};
pub use extras::{AiringEntry, DiscoverItem, DiscoverKind, RecommendedTitle, RelatedTitle, RemoteListItem, TitleMetadata};
pub use link::TrackLink;
pub use lazy::Lazy;
pub use worker::{Event, Job, Worker, WorkerConfig};
pub use error::{TrackError, sort_reply};
pub use http::{HttpReply, HttpRequest, Net, UreqNet};
pub use secret::Token;
pub use api::{Me, Remote};
pub use trackers::{
    ANILIST, BANGUMI, KITSU, MANGAUPDATES, MYANIMELIST, Media, Platform, SHIKIMORI, ScoreFormat, SignInKind, Status,
    TrackerInfo, known, self_hosted, status_code, status_of, status_word, status_word_on, statuses, tracker,
};
