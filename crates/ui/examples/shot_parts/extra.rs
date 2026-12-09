//! Sample states the page list lacks, so the parts sweep can draw every part somewhere. They
//! only set up app state (the way a tap or a typed word would); nothing here draws.
use super::*;
use manga_core::ui::TitleMenu;

/// (state name, page to ask `setup` for, anime side, scroll in dp). Names that are not pages are
/// built by `extra_setup`.
pub const EXTRA: [(&str, &str, bool, f32); 20] = [
    ("library-mid", "library", false, 700.0),
    ("library-anime", "library", true, 0.0),
    ("library-anime-mid", "library", true, 700.0),
    ("updates-mid", "updates", false, 500.0),
    ("history-mid", "history", false, 500.0),
    ("updates-anime", "updates", true, 0.0),
    ("history-anime", "history", true, 0.0),
    ("title-mid", "title", false, 420.0),
    ("title-anime", "title", true, 0.0),
    ("data-and-storage-mid", "data-and-storage", false, 500.0),
    ("extensions-mid", "extensions", false, 600.0),
    ("title-menu-filter", "title-menu-filter", false, 0.0),
    ("add-category-typed", "add-category-typed", false, 0.0),
    ("search-typed", "search-typed", false, 0.0),
    ("browse-search-typed", "browse-search-typed", false, 0.0),
    ("library-sort", "library-sort", false, 0.0),
    ("library-display", "library-display", false, 0.0),
    ("player", "player", false, 0.0),
    ("reader", "reader", false, 0.0),
    ("selection", "selection", false, 0.0),
];

/// Every sheet, panel, menu and question the app can open: the app's own list of them.
pub fn modal_states() -> Vec<(String, String, bool, f32)> {
    manga_core::ui::ModalKind::ALL.iter().map(|k| (format!("modal-{k:?}"), format!("modal-{k:?}"), false, 0.0)).collect()
}

pub(super) fn o_with(o: &Opt, page: &str) -> Opt {
    let mut n = o.clone();
    n.page = page.into();
    n
}

/// Builds the state for a name `setup` does not know. Panics (the sweep catches it and lists the
/// state as not drawn) when the app state cannot be put there.
pub fn extra_setup(name: &str, o: &Opt) -> (MangaDb, AppState) {
    match name {
        "title-menu-more" | "title-menu-download" | "title-menu-filter" => {
            let (db, mut st) = setup(&o_with(o, "title"));
            let m = match name { "title-menu-more" => TitleMenu::More, "title-menu-download" => TitleMenu::Download, _ => TitleMenu::Filter };
            st.open_title_menu(m);
            (db, st)
        }
        "add-category-typed" => {
            let (db, mut st) = setup(&o_with(o, "add-category"));
            st.on_prompt_text("Weekend reads".into());
            (db, st)
        }
        "search-typed" | "browse-search-typed" => {
            let (db, mut st) = setup(&o_with(o, if name == "search-typed" { "library" } else { "browse" }));
            st.open_inline_search("lantern".into(), "Search");
            (db, st)
        }
        "library-sort" | "library-display" => {
            let (db, mut st) = setup(&o_with(o, "library-filter"));
            st.lib_sheet_tab = if name == "library-sort" { LibSheetTab::Sort } else { LibSheetTab::Display };
            (db, st)
        }
        "cover-menu-unused" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            let d = st.density;
            let (x, y) = (70.0 * d, st.header_bottom() + 90.0 * d);
            let t = 1_000_000u64;
            st.on_touch(0, x, y, t, &db);
            st.on_touch(1, x, y, t + 900, &db);
            assert!(st.cover_menu.is_some(), "a long press did not open the cover menu");
            (db, st)
        }
        "player" => {
            let (db, mut st) = setup(&o_with(o, "video-error"));
            if let Some(p) = st.player.as_mut() {
                p.error = None;
                p.playing = true;
                p.position_ms = 15_000;
                p.duration_ms = 1_380_000;
            }
            (db, st)
        }
        "reader" => {
            let (db, mut st) = setup(&o_with(o, "reader-settings"));
            st.reader_sheet_open = false;
            (db, st)
        }
        "selection" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            let id = st.library[0].id;
            let id2 = st.library[2].id;
            st.lib_selection = Some(std::collections::BTreeSet::from([id, id2]));
            (db, st)
        }
        other if other.starts_with("modal-") => {
            if matches!(other, "modal-JumpReader" | "modal-JumpPlayer" | "modal-PlayerMenu" | "modal-PlayerSubs") {
                return super::desk::desk_setup(other, o);
            }
            let dv = dev(&o.size);
            let kind = manga_core::ui::ModalKind::ALL.into_iter().find(|k| format!("modal-{k:?}") == other).expect("a modal kind");
            let setup = manga_core::ui::modal_samples::SampleSetup { look: o.look, frosted: o.glass, width: dv.w * dv.d, height: dv.h * dv.d, density: dv.d, desktop: dv.desktop };
            let (db, mut st) = manga_core::ui::modal_samples::modal_sample(kind, setup);
            if dv.desktop || dv.w >= 580.0 {
                st.set_window_width(dv.w * dv.d);
            }
            st.top_ins = dv.top * dv.d;
            st.bot_ins = dv.bot * dv.d;
            apply(&mut st, o);
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        other => super::desk::desk_setup(other, o),
    }
}
