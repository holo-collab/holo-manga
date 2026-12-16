//! The title page: three buttons under the cover (In library, Download, More), a pop-up list
//! for each of the last two, one "Filter & sort" button over a phone's chapter list, and a
//! Continue bar docked at the bottom of a phone that says which chapter it opens.

use super::*;

/// A phone title page for a manga in the library with eight chapters (Ch 8 newest, at the top).
fn title(desktop: bool) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(3.0);
    st.desktop = desktop;
    if desktop {
        st.density = 1.5;
        st.width = 1280.0 * 1.5;
        st.height = 820.0 * 1.5;
    } else {
        st.width = 1080.0;
        st.height = 2400.0;
    }
    st.settings.select_tip_seen = true;
    let m = db
        .upsert_manga(&MangaItem {
            source_id: 5,
            url: "/m".into(),
            title: "Clover".into(),
            description: "A story.".into(),
            in_library: true,
            ..Default::default()
        })
        .unwrap();
    let chs: Vec<ChapterItem> = (1..=8)
        .rev()
        .map(|n| ChapterItem { url: format!("/c{n}"), name: format!("Ch {n}"), chapter_number: n as f32, ..Default::default() })
        .collect();
    db.sync_chapters(m.id, &chs, 100).unwrap();
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), base_url: "https://s.example".into(), ..Default::default() }];
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.cmds.clear();
    st.toast_msg.clear();
    (db, st)
}

fn tap(st: &mut AppState, db: &MangaDb, r: Rect, now: u64) {
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    st.on_touch(0, x, y, now, db);
    st.on_touch(2, x, y, now + 30, db);
}

fn button(st: &AppState, which: TitleButton) -> Rect {
    st.title_action_buttons().into_iter().find(|(_, b)| *b == which).map(|(r, _)| r).unwrap()
}

fn press(st: &mut AppState, db: &MangaDb, which: TitleButton, now: u64) {
    let r = button(st, which);
    tap(st, db, r, now);
}

fn labels(st: &AppState) -> Vec<String> {
    st.title_menu_items().into_iter().map(|i| i.label).collect()
}

fn pick(st: &mut AppState, db: &MangaDb, label: &str, now: u64) {
    let r = st.title_menu_rows().into_iter().find(|(_, i)| i.label == label).map(|(r, _)| r).expect(label);
    tap(st, db, r, now);
}

#[test]
fn a_computer_keeps_the_three_chapter_buttons() {
    let (_db, st) = title(true);
    assert!(st.detail_filter_button().is_none());
}

#[test]
fn shown_scanlator_keeps_code_like_group_names() {
    assert_eq!(shown_scanlator("group.setName(\"temp\")"), "group.setName(\"temp\")");
    assert_eq!(shown_scanlator("barakuda scans"), "barakuda scans");
    assert_eq!(shown_scanlator("Team (EN)"), "Team (EN)");
}
