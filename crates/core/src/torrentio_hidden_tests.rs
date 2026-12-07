//! The Torrentio add-on is optional: while it is not downloaded nothing about playing from
//! torrents shows anywhere but its row on the Add-ons page; once it is, its sources sit under
//! one "Torrentio" heading and are asked like any other.

use super::*;
use crate::addons::*;

fn device(look: Look) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(2.0);
    st.desktop = false;
    st.width = 780.0;
    st.height = 1688.0;
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.media_kind = MediaKind::Anime;
    st.on_sources_loaded(vec![
        SourceInfo { id: 11, name: "AnimeOne".into(), lang: "en".into(), kind: 1, base_url: "https://animeone.example".into(), ..Default::default() },
        SourceInfo { id: 12, name: "AnimeDos".into(), lang: "es".into(), kind: 1, ..Default::default() },
        SourceInfo { id: 13, name: "MangaOne".into(), lang: "en".into(), kind: 0, ..Default::default() },
    ]);
    st.cmds.clear();
    (db, st)
}

fn has_trace(s: &str) -> bool {
    let l = s.to_lowercase();
    ["torrentio", "torrent", "sharers"].iter().any(|w| l.contains(w)) || l.contains("version") && !l.starts_with("version 0.")
}

/// Every word on Browse (both sides), the global search sources and every settings page.
pub(super) fn every_label(st: &mut AppState) -> Vec<String> {
    let mut out = Vec::new();
    for kind in [MediaKind::Manga, MediaKind::Anime] {
        st.settings.media_kind = kind;
        for c in st.source_cells() {
            match c.row {
                SourceRow::Header(t) => out.push(t),
                SourceRow::Site(ids) => {
                    for id in ids {
                        out.push(st.sources.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default());
                        out.push(st.source_second_line(id));
                    }
                    out.push(st.site_second_line(&[]));
                }
                SourceRow::AddMore => {}
            }
        }
        out.extend(st.global_search_sources().into_iter().flat_map(|s| [s.name, s.lang, s.pkg_name, s.base_url]));
        out.extend(st.filtered_sources().into_iter().map(|s| s.name));
    }
    for sec in SettingsSection::HUB.into_iter().chain([SettingsSection::AiService, SettingsSection::Torrentio, SettingsSection::About]) {
        if sec != SettingsSection::Torrentio {
            out.push(sec.title().to_string());
        }
        for (title, desc, _) in st.settings_rows(sec) {
            out.push(title);
            out.push(desc);
        }
    }
    out
}

#[test]
fn without_the_addon_no_torrentio_source_is_listed() {
    let (_, mut st) = device(Look::Modern);
    assert!(!st.torrentio_ready);
    assert!(st.sources.iter().all(|s| !is_torrentio_source(s.id)));
    // Even a host that lists one by mistake: it never gets in.
    let mut list = st.sources.clone();
    list.extend(torrentio_sources());
    st.on_sources_loaded(list);
    assert!(st.sources.iter().all(|s| !is_torrentio_source(s.id)), "{:?}", st.sources);
    assert!(st.filtered_sources().iter().all(|s| !is_torrentio_source(s.id)));
    assert!(st.all_searchable_sources().iter().all(|s| !is_torrentio_source(s.id)));
}

#[test]
fn without_the_addon_browse_global_search_and_settings_show_nothing_of_it() {
    for look in [Look::Modern, Look::Classic] {
        let (_, mut st) = device(look);
        let labels = every_label(&mut st);
        assert!(labels.iter().any(|l| l == "AnimeOne"), "the labels were really collected: {labels:?}");
        assert!(labels.iter().any(|l| l.starts_with("Version 0.")), "the About line is the only 'version', and it is the app's own");
        let bad: Vec<&String> = labels.iter().filter(|l| has_trace(l)).collect();
        assert!(bad.is_empty(), "{look:?}: {bad:?}");
    }
}

#[test]
fn without_the_addon_the_only_trace_is_its_row() {
    let (_, st) = device(Look::Modern);
    let rows = st.addons_listed();
    assert!(rows.contains(&Addon::Torrentio));
    assert_eq!(Addon::Torrentio.name(), "Torrentio");
    assert_eq!(st.addon_state(Addon::Torrentio), AddonState::Missing);
    assert_eq!(st.addon_state(Addon::Torrentio).buttons(), [AddonButton::Download]);
    assert_eq!(Addon::Torrentio.what(), "Watch anime, films and series from torrents: pick a version and it plays while it downloads.");
    assert_eq!(Addon::Torrentio.code(), "torrentio");
    assert_eq!(Addon::from_code("torrentio"), Some(Addon::Torrentio));
    // Nothing else on the page's host side: no torrent command was asked for by looking.
    assert!(!st.cmds.iter().any(|c| matches!(c, AppCmd::GetTorrentio { .. })));
}

fn heading_then_sites(st: &AppState) -> Option<Vec<i64>> {
    let rows = st.source_rows();
    let at = rows.iter().position(|(_, _, r)| matches!(r, SourceRow::Header(t) if t == "Torrentio"))?;
    match &rows.get(at + 1)?.2 {
        SourceRow::Site(ids) => Some(ids.clone()),
        _ => None,
    }
}

#[test]
fn with_the_addon_the_sources_sit_under_one_torrentio_heading() {
    for look in [Look::Modern, Look::Classic] {
        let (_, mut st) = device(look);
        st.on_torrentio_present(true);
        assert_eq!(heading_then_sites(&st), Some(vec![TORRENTIO_ANIME]), "{look:?}");
        let headers = st.source_rows().iter().filter(|(_, _, r)| matches!(r, SourceRow::Header(t) if t == "Torrentio")).count();
        assert_eq!(headers, 1);
        // Only the Anime side.
        st.settings.media_kind = MediaKind::Manga;
        assert_eq!(heading_then_sites(&st), None, "{look:?}");
    }
}

#[test]
fn the_addon_sources_pass_any_language_filter() {
    let (_, mut st) = device(Look::Modern);
    st.on_torrentio_present(true);
    st.settings.source_langs = vec!["fr".into()];
    assert!(st.filtered_sources().iter().any(|s| s.id == TORRENTIO_ANIME));
    assert!(st.all_searchable_sources().iter().any(|s| s.id == TORRENTIO_ANIME));
    assert!(!st.filtered_sources().iter().any(|s| s.id == 11), "the filter still works for the rest");
    let t = &torrentio_sources()[0];
    assert_eq!((t.lang.as_str(), t.kind, t.pkg_name.as_str(), t.base_url.as_str(), t.supports_latest), ("all", 1, "torrentio", "torrentio.strem.fun", true));
}

#[test]
fn downloading_adds_and_deleting_removes_the_sources() {
    let (_, mut st) = device(Look::Modern);
    st.addon_get(Addon::Torrentio);
    assert_eq!(st.cmds.iter().filter(|c| matches!(c, AppCmd::GetTorrentio { .. })).count(), 1);
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Downloading { .. }));
    assert!(!st.sources.iter().any(|s| is_torrentio_source(s.id)), "not before it is here");
    st.on_addon_done(Addon::Torrentio);
    assert!(st.torrentio_ready);
    assert!(st.sources.iter().any(|s| s.id == TORRENTIO_ANIME));
    assert!(matches!(st.addon_state(Addon::Torrentio), AddonState::Ready { .. }));
    // The extensions reporting in again keeps it.
    st.on_sources_loaded(vec![SourceInfo { id: 11, name: "AnimeOne".into(), kind: 1, ..Default::default() }]);
    assert!(st.sources.iter().any(|s| s.id == TORRENTIO_ANIME));
    st.addon_ask_delete(Addon::Torrentio);
    assert_eq!(st.addons.asking_delete, Some(Addon::Torrentio));
    st.addon_delete(Addon::Torrentio);
    assert!(st.cmds.iter().any(|c| matches!(c, AppCmd::DeleteAddon(Addon::Torrentio))));
    st.on_addon_deleted(Addon::Torrentio);
    assert!(!st.torrentio_ready);
    assert!(!st.sources.iter().any(|s| is_torrentio_source(s.id)));
    assert!(st.sources.iter().any(|s| s.id == 11), "the others stay");
    st.on_torrentio_present(true);
    st.on_torrentio_present(true);
    assert_eq!(st.sources.iter().filter(|s| s.id == TORRENTIO_ANIME).count(), 1, "never twice");
}

#[test]
fn migrate_never_asks_an_addon_source() {
    let (_, mut st) = device(Look::Modern);
    st.on_torrentio_present(true);
    st.migrate_manga = Some(MangaItem { source_id: 11, kind: 1, ..Default::default() });
    st.run_migrate_search("frieren".into());
    let asked: Vec<i64> = st.cmds.iter().filter_map(|c| if let AppCmd::FetchGlobalSearch { source_id, .. } = c { Some(*source_id) } else { None }).collect();
    assert!(asked.iter().all(|id| !is_torrentio_source(*id)), "{asked:?}");
}

#[test]
fn with_the_addon_global_search_asks_it() {
    let (_, mut st) = device(Look::Modern);
    st.on_torrentio_present(true);
    st.start_global_search("frieren".into());
    let asked: Vec<i64> = st.cmds.iter().filter_map(|c| if let AppCmd::FetchGlobalSearch { source_id, .. } = c { Some(*source_id) } else { None }).collect();
    assert!(asked.contains(&TORRENTIO_ANIME), "{asked:?}");
}

#[test]
fn the_reserved_ids_and_token() {
    assert_eq!((TORRENTIO_ANIME, TORRENTIO_FILMS, TORRENTIO_SERIES), (7_340_000_001, 7_340_000_002, 7_340_000_003));
    assert!(is_torrentio_source(7_340_000_000) && is_torrentio_source(7_340_000_099));
    assert!(!is_torrentio_source(7_339_999_999) && !is_torrentio_source(7_340_000_100) && !is_torrentio_source(0));
    assert_eq!(TORRENTIO_TOKEN, "tio|");
}

fn heading_rows(st: &AppState) -> Vec<Vec<i64>> {
    let rows = st.source_rows();
    let Some(at) = rows.iter().position(|(_, _, r)| matches!(r, SourceRow::Header(t) if t == "Torrentio")) else { return Vec::new() };
    rows[at + 1..].iter().map_while(|(_, _, r)| if let SourceRow::Site(ids) = r { Some(ids.clone()) } else { None }).collect()
}

#[test]
fn films_and_series_join_anime_under_the_heading() {
    for look in [Look::Modern, Look::Classic] {
        let (_, mut st) = device(look);
        st.on_torrentio_present(true);
        assert_eq!(heading_rows(&st), vec![vec![TORRENTIO_ANIME], vec![TORRENTIO_FILMS], vec![TORRENTIO_SERIES]], "{look:?}");
        let names: Vec<String> = torrentio_sources().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Anime", "Films", "Series"]);
        let headers = st.source_rows().iter().filter(|(_, _, r)| matches!(r, SourceRow::Header(t) if t == "Torrentio")).count();
        assert_eq!(headers, 1, "one heading for all three");
        // All three are asked by global search and pass a language filter.
        st.settings.source_langs = vec!["fr".into()];
        for id in [TORRENTIO_ANIME, TORRENTIO_FILMS, TORRENTIO_SERIES] {
            assert!(st.filtered_sources().iter().any(|s| s.id == id), "{id}");
            assert!(st.all_searchable_sources().iter().any(|s| s.id == id), "{id}");
        }
        assert!(torrentio_sources().iter().all(|s| s.kind == 1 && is_torrentio_source(s.id)));
        // Deleting the add-on takes all three away again.
        st.on_torrentio_present(false);
        assert!(st.sources.iter().all(|s| !is_torrentio_source(s.id)), "{look:?}");
        assert!(heading_rows(&st).is_empty());
    }
}

#[test]
fn without_the_addon_films_and_series_are_not_listed_either() {
    for look in [Look::Modern, Look::Classic] {
        let (_, mut st) = device(look);
        let mut list = st.sources.clone();
        list.extend(torrentio_sources());
        st.on_sources_loaded(list);
        let labels = every_label(&mut st);
        assert!(!labels.iter().any(|l| l == "Films" || l == "Series"), "{look:?}: {labels:?}");
        assert!(st.all_searchable_sources().iter().all(|s| !is_torrentio_source(s.id)));
    }
}

#[test]
fn the_row_and_the_delete_question_name_all_three_kinds() {
    assert!(Addon::Torrentio.what().contains("anime, films and series"));
    assert!(Addon::Torrentio.delete_question().1.contains("anime, films and series"));
}

#[test]
fn without_the_addon_the_settings_the_notice_and_the_lists_cannot_be_opened() {
    for look in [Look::Modern, Look::Classic] {
        let (db, mut st) = device(look);
        assert!(!st.open_torrentio_settings());
        assert!(st.settings_rows(SettingsSection::Torrentio).is_empty());
        assert!(!st.settings_row_choice(SettingsSection::Torrentio, 0));
        st.settings_row_tap(SettingsSection::Torrentio, 0, &db);
        assert!(st.choice_menu.is_none());
        assert!(st.cmds.is_empty(), "{:?}", st.cmds);
        // A reserved source cannot be opened into the notice, and no question or panel shows.
        st.open_source(torrentio_sources().remove(0));
        assert!(!st.torrentio_notice && st.torrentio_notice_rects().is_none());
        assert!(st.modal_shape().is_none());
        // Words of the page and the notice never come from any list the page can show.
        let all = every_label(&mut st);
        assert!(all.iter().all(|l| !l.contains("Use mobile data") && !l.contains("Video storage") && !l.contains("Upload speed")), "{all:?}");
        // The Add-ons row's own question is the one place that names it.
        assert_eq!(st.addon_state(Addon::Torrentio).buttons(), [AddonButton::Download]);
    }
}
