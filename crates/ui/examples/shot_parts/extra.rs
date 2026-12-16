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
        "player-error" => {
            let (db, mut st) = setup(&o_with(o, "video-error"));
            if let Some(p) = st.player.as_mut() {
                p.error = Some("This video player can't show this video's format.".into());
            }
            (db, st)
        }
        "player-slow" => {
            let (db, mut st) = setup(&o_with(o, "video-error"));
            if let Some(p) = st.player.as_mut() {
                p.error = Some("The site stopped answering this video".into());
            }
            (db, st)
        }
        "player-panel-audio" => {
            let dv = dev(&o.size);
            let setup = manga_core::ui::modal_samples::SampleSetup { look: o.look, frosted: o.glass, width: dv.w * dv.d, height: dv.h * dv.d, density: dv.d, desktop: dv.desktop };
            let (db, mut st) = manga_core::ui::modal_samples::file_tracks_player(setup);
            let (_, mut cfg) = base(o, &dv);
            let _ = &mut cfg;
            st.top_ins = dv.top * dv.d;
            st.bot_ins = dv.bot * dv.d;
            st.left_ins = dv.left * dv.d;
            st.right_ins = dv.right * dv.d;
            if dv.iphone {
                st.keyboard_shows_page = true;
                st.bands_to_screen_edges = true;
            }
            apply(&mut st, o);
            if let Some(p) = st.player.as_mut() {
                p.drawer_open = true;
                p.panel = manga_core::player::PlayerPanel::Menu;
            }
            st.cmds.clear();
            (db, st)
        }
        "subtitles-sound" => {
            let dv = dev(&o.size);
            let setup = manga_core::ui::modal_samples::SampleSetup { look: o.look, frosted: o.glass, width: dv.w * dv.d, height: dv.h * dv.d, density: dv.d, desktop: dv.desktop };
            let (db, mut st) = manga_core::ui::modal_samples::modal_sample(manga_core::ui::ModalKind::Subtitles, setup);
            st.top_ins = dv.top * dv.d;
            st.bot_ins = dv.bot * dv.d;
            st.left_ins = dv.left * dv.d;
            st.right_ins = dv.right * dv.d;
            if dv.iphone {
                st.keyboard_shows_page = true;
                st.bands_to_screen_edges = true;
            }
            apply(&mut st, o);
            st.cmds.clear();
            (db, st)
        }
        "title-translate-from" => {
            let (db, mut st) = setup(&o_with(o, "title"));
            st.open_title_menu(TitleMenu::TranslateFrom);
            (db, st)
        }
        "settings-secure-dns" => {
            let (db, mut st) = setup(&o_with(o, "settings"));
            st.push_screen(Screen::SettingsSub(SettingsSection::Library));
            st.scroll_y = 9999.0;
            (db, st)
        }
        "settings-library" | "settings-reader" | "settings-player" | "settings-browse" | "settings-translation" | "settings-ai" | "settings-tracking" | "settings-about" => {
            let sec = match name {
                "settings-library" => SettingsSection::Library,
                "settings-reader" => SettingsSection::Reader,
                "settings-player" => SettingsSection::Player,
                "settings-browse" => SettingsSection::Browse,
                "settings-translation" => SettingsSection::Translation,
                "settings-ai" => SettingsSection::AiService,
                "settings-tracking" => SettingsSection::Tracking,
                _ => SettingsSection::About,
            };
            let (db, mut st) = setup(&o_with(o, "settings"));
            st.push_screen(Screen::SettingsSub(sec));
            (db, st)
        }
        "tracking-log" => {
            let dv = dev(&o.size);
            let setup = manga_core::ui::modal_samples::SampleSetup { look: o.look, frosted: o.glass, width: dv.w * dv.d, height: dv.h * dv.d, density: dv.d, desktop: dv.desktop };
            let (db, mut st) = manga_core::ui::modal_samples::tracking_page_scene(setup, Screen::TrackingLog, 0);
            st.top_ins = dv.top * dv.d;
            st.bot_ins = dv.bot * dv.d;
            st.left_ins = dv.left * dv.d;
            st.right_ins = dv.right * dv.d;
            if dv.iphone {
                st.keyboard_shows_page = true;
                st.bands_to_screen_edges = true;
            }
            apply(&mut st, o);
            st.cmds.clear();
            (db, st)
        }
        "private-library" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            st.private_vault_exists = true;
            st.private_unlocked = true;
            st.private_chip = true;
            st.private_library = st.library.iter().take(4).cloned().map(|mut m| { m.is_private = true; m }).collect();
            st.private_count = st.private_library.len();
            (db, st)
        }
        "private-settings" => {
            let (db, mut st) = setup(&o_with(o, "more"));
            st.private_vault_exists = true;
            st.private_unlocked = true;
            st.private_can_bio = true;
            st.push_screen(Screen::PrivateLibrary);
            (db, st)
        }
        "extensions-offline" => {
            let (db, mut st) = setup(&o_with(o, "extensions-empty"));
            st.sources = vec![
                SourceInfo { id: 1, name: "Northwind Reader".into(), lang: "en".into(), pkg_name: "p.0.0".into(), ..Default::default() },
                SourceInfo { id: 2, name: "Lantern Scans".into(), lang: "en".into(), pkg_name: "p.0.1".into(), ..Default::default() },
                SourceInfo { id: 3, name: "Paper Moon".into(), lang: "all".into(), pkg_name: "p.0.2".into(), ..Default::default() },
            ];
            st.sync_installed_flags();
            (db, st)
        }
        "addons" => {
            let dv = dev(&o.size);
            let (db, mut st) = base(o, &dv);
            if dv.iphone {
                st.addons_unavailable = vec![manga_core::addons::Addon::Torrentio];
            } else {
                st.addons.qualcomm_chip = true;
                st.torrentio_ready = true;
                st.addons.tio_update.offer = Some("1.2.0".into());
                st.on_addon_disk(manga_core::addons::Addon::Torrentio, 42_000_000);
            }
            st.screen = Screen::Main(MainTab::More);
            st.open_addons();
            st.cmds.clear();
            (db, st)
        }
        "reader" => {
            let (db, mut st) = setup(&o_with(o, "reader-settings"));
            st.reader_sheet_open = false;
            (db, st)
        }
        "selection" | "library-tray" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            let id = st.library[0].id;
            let id2 = st.library[2].id;
            st.lib_selection = Some(std::collections::BTreeSet::from([id, id2]));
            (db, st)
        }
        "library-list" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            st.settings.library_display = manga_core::model::LibraryDisplay::List;
            (db, st)
        }
        "library-pill" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            st.start_library_check();
            if let Some(s) = st.lib_sync.as_mut() {
                s.total = 386;
                s.done = 120;
            }
            (db, st)
        }
        "title-tray" => {
            let (db, mut st) = setup(&o_with(o, "title"));
            let ids: std::collections::BTreeSet<i64> = st.detail_chapters.iter().take(2).map(|c| c.id).collect();
            let first = ids.iter().next().copied();
            st.chapter_selection = Some(manga_core::ui::ChapterSelection { ids, anchor: first, ..Default::default() });
            (db, st)
        }
        "source-browse" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            let items = st.library.clone();
            let src = st.sources[0].clone();
            st.screen = Screen::Main(MainTab::Browse);
            st.open_source_with_feed(src, manga_core::ui::BrowseFeed::Popular);
            st.browse_items = items;
            st.browse_loading = false;
            st.browse_has_next = false;
            (db, st)
        }
        "global-search" => {
            let (db, mut st) = setup(&o_with(o, "library"));
            let items = st.library.clone();
            st.screen = Screen::Main(MainTab::Browse);
            st.push_screen(Screen::GlobalSearch);
            st.global_query = "lantern".into();
            st.global_results = (1..=6)
                .map(|sid| manga_core::ui::SearchGroup {
                    source_id: sid,
                    name: format!("Source {sid}"),
                    loading: false,
                    items: items.iter().take(8).cloned().collect(),
                    error: None,
                })
                .collect();
            (db, st)
        }
        "update-errors" => {
            let (db, mut st) = setup(&o_with(o, "updates"));
            st.update_errors = (0..24)
                .map(|k| manga_core::ui::UpdateError {
                    manga_id: k + 1,
                    source_id: (k % 12) + 1,
                    title: NAMES[k as usize % NAMES.len()].into(),
                    source: format!("Example Source {} (EN)", (k % 12) + 1),
                    reason: match k % 2 {
                        0 => "The request timed out".into(),
                        _ => "HTTP 503".into(),
                    },
                    anime: o.anime,
                })
                .collect();
            st.push_screen(Screen::UpdateErrors);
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
