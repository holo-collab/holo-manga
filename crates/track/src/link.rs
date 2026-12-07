/// One tracking link of a title: every field Mihon's backup carries for one, plus the two
/// that are Holo Manga's own. A tracker id this app does not know is kept as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackLink {
    pub tracker_id: i32,
    pub remote_id: i64,
    pub library_id: i64,
    pub title: String,
    pub last_chapter_read: f32,
    pub total_chapters: i32,
    pub score: f32,
    pub status: i32,
    pub start_date: i64,
    pub finish_date: i64,
    pub tracking_url: String,
    pub private: bool,
    /// How many to take off a source's episode number to get the site's (a second season
    /// numbered 13-24 by the source is 1-12 on the site). Never in a Mihon backup.
    pub episode_offset: i32,
    /// When an update last went through (milliseconds), 0 for never.
    pub synced_at: i64,
}
