//! The app state as it is at start-up: what the other platforms' start-ups do before the first screen.

use manga_core::db::MangaDb;
use manga_core::ui::AppState;
use std::path::Path;

/// The state read from the library, with the signed-in trackers read from the account files (the
/// Tracking page lists the trackers this build can sign in to only after this).
pub fn new_state(db: &MangaDb, data_dir: &Path) -> AppState {
    let mut st = AppState::new(3.0);
    st.load_from_db(db);
    st.on_tracking_start(data_dir, holo_track::clients::usable(holo_track::Platform::Phone), db);
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tracking_page_lists_the_trackers_that_can_be_signed_in_to() {
        let db = MangaDb::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join("holo-ios-start-test");
        let _ = std::fs::create_dir_all(&dir);
        let st = new_state(&db, &dir);
        assert!(!st.tracking_rows().is_empty(), "an empty page with nothing on it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
