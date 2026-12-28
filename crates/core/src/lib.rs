pub mod addon_source;
pub mod addons;
pub mod app_update;
pub mod avif;
pub mod backup;
pub mod budget;
pub mod frame_clock;
#[cfg(any(target_os = "ios", test))]
mod ios_scroll;
pub mod hls_audio;
pub mod db;
mod db_settings;
pub mod db_sync;
pub mod db_worker;
pub mod deeplink;
pub mod disk_cache;
pub mod lib_search;
pub mod local;
pub mod motion;
pub mod i18n;
pub mod model;
pub mod novel;
pub mod npu_paths;
pub mod player;
pub mod security;
pub mod sharpen;
pub mod stats;
pub mod time;
pub mod ui;

#[cfg(feature = "translate")]
pub(crate) use ::holo_translate;
#[cfg(not(feature = "translate"))]
pub(crate) mod holo_translate {
    pub mod lines {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Script {
            Japanese,
            Chinese,
            Korean,
            Latin,
        }
        impl Script {
            pub fn from_lang(_lang: &str) -> Option<Script> {
                None
            }
        }
    }
    pub mod chapter {
        use std::path::{Path, PathBuf};
        pub fn translated_dir(dir: &Path) -> PathBuf {
            dir.join(".tl")
        }
        pub fn is_translated(_dir: &Path) -> bool {
            false
        }
    }
    pub mod font {
        pub const LANGUAGES: &[(&str, &str)] = &[("English", "")];
    }
}
