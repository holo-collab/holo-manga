use crate::trackers::{ANILIST, KITSU, MANGAUPDATES, MYANIMELIST, SHIKIMORI, Status};
use serde::{Deserialize, Serialize};

/// Cross-tracker IDs returned by a tracker search or series lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossIds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anilist: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kitsu: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mangaupdates: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shikimori: Option<i64>,
}

impl CrossIds {
    pub fn is_empty(&self) -> bool {
        self.anilist.is_none()
            && self.mal.is_none()
            && self.kitsu.is_none()
            && self.mangaupdates.is_none()
            && self.shikimori.is_none()
    }

    pub fn merge(&mut self, other: &CrossIds) {
        if self.anilist.is_none() {
            self.anilist = other.anilist.filter(|id| *id > 0);
        }
        if self.mal.is_none() {
            self.mal = other.mal.filter(|id| *id > 0);
        }
        if self.kitsu.is_none() {
            self.kitsu = other.kitsu.filter(|id| *id > 0);
        }
        if self.mangaupdates.is_none() {
            self.mangaupdates = other.mangaupdates.filter(|id| *id > 0);
        }
        if self.shikimori.is_none() {
            self.shikimori = other.shikimori.filter(|id| *id > 0);
        }
    }

    pub fn set_for_tracker(&mut self, tracker: i32, remote_id: i64) {
        if remote_id <= 0 {
            return;
        }
        match tracker {
            ANILIST if self.anilist.is_none() => self.anilist = Some(remote_id),
            MYANIMELIST if self.mal.is_none() => self.mal = Some(remote_id),
            KITSU if self.kitsu.is_none() => self.kitsu = Some(remote_id),
            MANGAUPDATES if self.mangaupdates.is_none() => self.mangaupdates = Some(remote_id),
            SHIKIMORI if self.shikimori.is_none() => self.shikimori = Some(remote_id),
            _ => {}
        }
    }

    /// Lookup target for `tracker`: `(remote_id, via_mal_id_on_anilist)`.
    pub fn target_for(&self, tracker: i32) -> Option<(i64, bool)> {
        match tracker {
            ANILIST => self.anilist.map(|id| (id, false)).or_else(|| self.mal.map(|id| (id, true))),
            MYANIMELIST => self.mal.or(self.shikimori).map(|id| (id, false)),
            KITSU => self.kitsu.map(|id| (id, false)),
            MANGAUPDATES => self.mangaupdates.map(|id| (id, false)),
            // Shikimori IDs mirror MAL IDs.
            SHIKIMORI => self.shikimori.or(self.mal).map(|id| (id, false)),
            _ => None,
        }
    }
}

/// Deduplicates alternate titles, excluding empty strings and the primary title (case-insensitive).
pub fn dedup_alt_titles(primary: &str, raw: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let p_low = primary.trim().to_lowercase();
    let mut out = Vec::new();
    for s in raw {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_lowercase();
        if low == p_low || seen.contains(&low) {
            continue;
        }
        seen.push(low);
        out.push(trimmed.to_string());
    }
    out
}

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
    pub alt_titles: Vec<String>,
    pub cross_ids: CrossIds,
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
