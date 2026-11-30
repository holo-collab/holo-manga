//! Shared domain models for Holo Manga (`manga-reader-rs`).

use serde::{Deserialize, Serialize};

pub const LOCAL_SOURCE_ID: i64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReaderMode {
    /// Right-to-left paged (classic manga default)
    Rtl,
    /// Left-to-right paged
    Ltr,
    /// Continuous vertical webtoon strip
    Webtoon,
    /// Two-page spread (great on Galaxy Z Fold / tablets)
    DualPage,
}

impl ReaderMode {
    pub fn label(self) -> &'static str {
        match self {
            ReaderMode::Rtl => "Paged (RTL)",
            ReaderMode::Ltr => "Paged (LTR)",
            ReaderMode::Webtoon => "Webtoon",
            ReaderMode::DualPage => "Dual Page",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ReaderMode::Rtl => ReaderMode::Ltr,
            ReaderMode::Ltr => ReaderMode::Webtoon,
            ReaderMode::Webtoon => ReaderMode::DualPage,
            ReaderMode::DualPage => ReaderMode::Rtl,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ReaderMode::Rtl => "rtl",
            ReaderMode::Ltr => "ltr",
            ReaderMode::Webtoon => "webtoon",
            ReaderMode::DualPage => "dual",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "ltr" => ReaderMode::Ltr,
            "webtoon" => ReaderMode::Webtoon,
            "dual" => ReaderMode::DualPage,
            _ => ReaderMode::Rtl,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SourceInfo {
    pub id: i64,
    pub name: String,
    pub lang: String,
    pub pkg_name: String,
    pub supports_latest: bool,
    pub is_nsfw: bool,
    pub is_local: bool,
    pub base_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MangaItem {
    #[serde(default)]
    pub id: i64,
    pub source_id: i64,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub thumbnail_url: String,
    #[serde(default)]
    pub in_library: bool,
    #[serde(default)]
    pub category_id: i64,
    #[serde(default)]
    pub unread_count: i32,
    #[serde(default)]
    pub total_chapters: i32,
    #[serde(default)]
    pub reader_mode: Option<String>,
}

impl MangaItem {
    pub fn status_label(&self) -> &'static str {
        match self.status {
            1 => "Ongoing",
            2 => "Completed",
            3 => "Licensed",
            4 => "Finished",
            5 => "Cancelled",
            6 => "Hiatus",
            _ => "Unknown",
        }
    }

    pub fn cover_key(&self) -> String {
        format!("cov:{}:{}", self.source_id, self.url)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChapterItem {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub manga_id: i64,
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub scanlator: String,
    #[serde(default)]
    pub chapter_number: f32,
    #[serde(default)]
    pub date_upload: i64,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub last_page_read: i32,
    #[serde(default)]
    pub total_pages: i32,
    #[serde(default)]
    pub downloaded_path: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PageInfo {
    pub index: i32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub image_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub sort_order: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub manga_id: i64,
    pub source_id: i64,
    pub manga_url: String,
    pub manga_title: String,
    pub thumbnail_url: String,
    pub chapter_id: i64,
    pub chapter_url: String,
    pub chapter_name: String,
    pub last_page_read: i32,
    pub last_read_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateEntry {
    pub manga_id: i64,
    pub source_id: i64,
    pub manga_url: String,
    pub manga_title: String,
    pub thumbnail_url: String,
    pub chapter_id: i64,
    pub chapter_url: String,
    pub chapter_name: String,
    pub date_fetch_ms: i64,
    pub read: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExtensionRepo {
    pub id: i64,
    pub url: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RepoExtension {
    pub name: String,
    pub pkg: String,
    pub apk: String,
    pub lang: String,
    pub code: i64,
    pub version: String,
    pub nsfw: i32,
    pub repo_base_url: String,
    pub installed_code: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    pub default_reader_mode: ReaderMode,
    pub show_nsfw_sources: bool,
    pub local_dir: String,
    pub library_columns: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_reader_mode: ReaderMode::Rtl,
            show_nsfw_sources: true,
            local_dir: String::new(),
            library_columns: 3,
        }
    }
}
