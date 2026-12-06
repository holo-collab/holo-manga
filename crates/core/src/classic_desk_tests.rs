//! Classic on a computer's window keeps the layout it had before the Modern desktop work: pages
//! of lists sit in one centred column at most 720 dp wide, nothing flows into columns, Settings
//! is its list of sections, and the cover grid keeps its old rule. Sizes in dp at density 1.

use super::desk_room_tests::room;
use super::*;

fn classic(w: f32, screen: Screen) -> AppState {
    let (_db, mut st) = room(w, Look::Classic, screen);
    st.set_window_width(w);
    st.fit_frame();
    st
}

#[test]
fn classics_list_pages_are_one_centred_column_in_a_computers_window() {
    for w in [1280.0f32, 1920.0] {
        let screens = [
            Screen::Main(MainTab::Updates),
            Screen::Main(MainTab::History),
            Screen::Main(MainTab::Browse),
            Screen::Main(MainTab::More),
            Screen::Settings,
            Screen::Downloads,
            Screen::Categories,
            Screen::Languages,
        ];
        for s in screens {
            let st = classic(w, s.clone());
            let room = w - 232.0;
            let (left, col) = ui_parts::list_column(room, 1.0, false);
            assert_eq!(st.side_frame(), 232.0, "{s:?} at {w}: Classic's side panel");
            assert_eq!(st.col_inset(), left, "{s:?} at {w}: the column is centred");
            assert_eq!(st.width, col, "{s:?} at {w}: the column is at most 720 wide");
            assert!(st.width <= 720.0, "{s:?} at {w}: {}", st.width);
            assert_eq!(st.updates_columns().0, 1, "{s:?} at {w}");
            assert_eq!(st.source_columns().0, 1, "{s:?} at {w}");
            assert_eq!(st.ext_columns().0, 1, "{s:?} at {w}");
            assert_eq!(st.more_columns().0, 1, "{s:?} at {w}");
            assert_eq!(st.deep_columns().0, 1, "{s:?} at {w}");
            assert_eq!(st.history_columns().0, 1, "{s:?} at {w}");
            assert!(st.history_split().is_none(), "{s:?} at {w}: no pick-up column");
        }
    }
}

#[test]
fn classics_settings_stays_the_list_of_sections_and_its_sections_stay_separate_pages() {
    for w in [1280.0f32, 1920.0] {
        let st = classic(w, Screen::Settings);
        assert!(!st.settings_wide(), "at {w}: no one-page Settings in Classic");
        let mut st = classic(w, Screen::Settings);
        st.push_screen(Screen::SettingsSub(SettingsSection::Appearance));
        st.fit_frame();
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Appearance), "at {w}: a section stays its own page");
    }
}

#[test]
fn classics_chapter_list_and_cover_grid_keep_their_old_rules() {
    for w in [1280.0f32, 1920.0] {
        let mut st = classic(w, Screen::MangaDetail);
        st.fit_frame();
        assert_eq!(st.chapter_cols_for(st.width).0, 1, "at {w}: chapters in one column");
        let st = classic(w, Screen::Main(MainTab::Library));
        let (pad, _, gap, _) = st.desktop_grid_spacing();
        let (cols, cover, gap_across) = ui_parts::desktop_grid_classic(st.content_width(), 1.0, pad, gap);
        assert_eq!(st.grid_cols(), cols, "at {w}");
        assert!(cover <= 160.01, "at {w}: covers stay between 140 and 160 ({cover})");
        assert!(gap_across >= gap - 0.01);
    }
}
