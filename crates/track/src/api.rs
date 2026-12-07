use crate::entry::{Found, ListEntry, Write};
use crate::error::TrackError;
use crate::http::HttpRequest;
use crate::secret::Token;
use crate::trackers::{Media, ScoreFormat};

/// One list site as plain data: requests are built, replies are read. Nothing is sent here.
pub trait Api: Sync {
    fn search(&self, q: &str, m: Media, t: &Token) -> HttpRequest;
    /// The "id:123" search.
    fn by_id(&self, id: i64, m: Media, t: &Token) -> HttpRequest;
    fn read_found(&self, body: &str, m: Media) -> Result<Vec<Found>, TrackError>;
    fn get_entry(&self, remote_id: i64, m: Media, t: &Token) -> HttpRequest;
    fn read_entry(&self, body: &str, m: Media) -> Result<Option<ListEntry>, TrackError>;
    fn save(&self, remote_id: i64, entry_id: i64, m: Media, w: &Write, tz_offset_ms: i64, t: &Token) -> HttpRequest;
    fn read_saved(&self, body: &str, m: Media) -> Result<ListEntry, TrackError>;
    fn remove(&self, remote_id: i64, entry_id: i64, m: Media, t: &Token) -> HttpRequest;
    fn whoami(&self, t: &Token) -> HttpRequest;
    fn read_whoami(&self, body: &str) -> Result<(String, ScoreFormat), TrackError>;
    fn entry_url(&self, remote_id: i64, m: Media) -> String;
}

/// The site for a tracker id. None until its file exists.
pub fn api(_id: i32) -> Option<&'static dyn Api> {
    None
}
