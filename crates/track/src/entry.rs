use crate::trackers::Status;

/// One search result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub remote_id: i64,
    pub title: String,
    pub cover_url: String,
    pub kind_word: String,
    pub year: Option<i32>,
    pub total: i32,
    pub url: String,
    pub on_list: bool,
}

/// What the site holds for the person's list entry. Score and status keep the site's own meaning.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListEntry {
    pub entry_id: i64,
    pub progress: i32,
    pub total: i32,
    pub status: Option<Status>,
    pub score: f32,
    pub start_ms: i64,
    pub finish_ms: i64,
    pub private: bool,
    /// Hikka's count of rereads; 0 on every other site.
    pub repeats: i32,
}

/// What to change. `None` leaves a field alone; `Some(0)` on a date clears it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Write {
    pub progress: Option<i32>,
    pub status: Option<Status>,
    pub score: Option<f32>,
    pub start_ms: Option<i64>,
    pub finish_ms: Option<i64>,
    pub private: Option<bool>,
}
