//! Names for the things on screen, for the test script (`tap "Settings"`, `tap "back"`): the
//! host collects the words the page drew (with their places) and this finds the one a script
//! means. Buttons without words get fixed names from the same rectangles the taps use.

use super::*;

/// One thing a script can name: its words (or fixed name) and its box, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Shown {
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// What is on screen, one name per line (what a failed lookup prints).
pub fn listing(shown: &[Shown]) -> String {
    let mut out = String::new();
    for (i, s) in shown.iter().enumerate() {
        out.push_str(&format!("  {i}: {:?} at {:.0},{:.0} {:.0}x{:.0}\n", s.text, s.x, s.y, s.w, s.h));
    }
    out
}

/// The thing a script names. Whole words first (ignoring case and spacing), then words that
/// only contain the name. Several matches are an error unless `nth` (from 0, in drawing
/// order) says which; no match is an error that lists everything there is.
pub fn find<'a>(shown: &'a [Shown], name: &str, nth: Option<usize>) -> Result<&'a Shown, String> {
    let want = norm(name);
    let exact: Vec<&Shown> = shown.iter().filter(|s| norm(&s.text) == want).collect();
    let hits = if exact.is_empty() { shown.iter().filter(|s| norm(&s.text).contains(&want)).collect() } else { exact };
    match (hits.len(), nth) {
        (0, _) => Err(format!("nothing on screen is named {name:?}; on screen:\n{}", listing(shown))),
        (1, None) => Ok(hits[0]),
        (n, Some(i)) if i < n => Ok(hits[i]),
        (n, Some(i)) => Err(format!("{name:?} has {n} matches, no number {i}:\n{}", listing(&hits.iter().map(|s| (*s).clone()).collect::<Vec<_>>()))),
        (n, None) => Err(format!("{name:?} matches {n} things (use tap-nth):\n{}", listing(&hits.iter().map(|s| (*s).clone()).collect::<Vec<_>>()))),
    }
}

impl AppState {
    /// The fixed names of the controls that have no words: `back`, and `header:1`, `header:2`
    /// ... for the header's trailing boxes in their documented order (see `header_spec`).
    /// From the same rectangles the taps use.
    pub fn script_targets(&self) -> Vec<Shown> {
        let mut v = Vec::new();
        let mut add = |name: String, r: Rect| v.push(Shown { text: name, x: r.x, y: r.y, w: r.w, h: r.h });
        if let Some(r) = self.back_rect() {
            add("back".to_string(), r);
        }
        if self.header_spec().is_some() {
            let h = self.header_rects();
            for i in 0..h.n_boxes {
                add(format!("header:{}", i + 1), h.boxes[i]);
            }
        }
        if self.icon_only_tabs() && !self.tab_switch_blocked() {
            let bar = self.nav_bar_rect();
            for (i, tab) in MainTab::ALL.iter().enumerate() {
                let rect = if self.bar_is_mini() { bar } else { glass_parts::bar_column(bar, i, MainTab::ALL.len(), self.density) };
                add(tab.label().to_string(), rect);
            }
        }
        v
    }

    /// Splits what the page drew into what a script can reach and what is covered: with a sheet,
    /// menu or question open only its own words count; otherwise words under the tab bar do not
    /// (the bar's own labels stay). Returns `(reachable, covered)`.
    pub fn script_split(&self, shown: Vec<Shown>, overlay_from: Option<usize>) -> (Vec<Shown>, Vec<Shown>) {
        const TABS: [&str; 5] = ["library", "updates", "history", "browse", "more"];
        let inside = |r: Rect, s: &Shown| {
            let (cx, cy) = s.centre();
            r.contains(cx, cy)
        };
        let modal = self.modal_rect();
        let bar = (modal.is_none() && self.bar_tab().is_some()).then(|| self.nav_bar_rect());
        let fixed = |s: &Shown| s.text == "back" || s.text.starts_with("header:");
        // `overlay_from`: the place in `shown` where the sheets and menus began to be drawn, when the
        // host knows it. Words before it are the page behind, even where the sheet lies over them.
        let mut i = 0usize;
        shown.into_iter().partition(|s| { i += 1; let idx = i - 1; match (modal, bar) {
            (Some(m), _) => inside(m, s) && overlay_from.is_none_or(|o| idx >= o),
            (None, Some(b)) => !inside(b, s) || TABS.contains(&norm(&s.text).as_str()) || fixed(s),
            (None, None) => true,
        } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str, x: f32) -> Shown {
        Shown { text: t.to_string(), x, y: 10.0, w: 40.0, h: 20.0 }
    }

    #[test]
    fn a_name_finds_its_words_ignoring_case_and_spacing() {
        let on = vec![s("Library", 0.0), s("Updates", 50.0), s("More  Settings", 100.0)];
        assert_eq!(find(&on, "library", None).unwrap().x, 0.0);
        assert_eq!(find(&on, " More Settings ", None).unwrap().x, 100.0);
        assert_eq!(find(&on, "library", None).unwrap().centre(), (20.0, 20.0));
    }

    #[test]
    fn whole_words_beat_words_that_only_contain_the_name() {
        let on = vec![s("Download all 8", 0.0), s("Download", 50.0)];
        assert_eq!(find(&on, "Download", None).unwrap().x, 50.0);
        assert_eq!(find(&on, "all 8", None).unwrap().x, 0.0);
    }

    #[test]
    fn two_matches_fail_loudly_unless_a_number_is_given() {
        let on = vec![s("Ch.1", 0.0), s("Ch.1", 50.0), s("Ch.2", 100.0)];
        let e = find(&on, "Ch.1", None).unwrap_err();
        assert!(e.contains("matches 2 things") && e.contains("tap-nth"), "{e}");
        assert_eq!(find(&on, "Ch.1", Some(1)).unwrap().x, 50.0);
        assert!(find(&on, "Ch.1", Some(2)).unwrap_err().contains("no number 2"));
    }

    #[test]
    fn words_under_the_bar_or_behind_a_sheet_are_not_reachable() {
        use crate::ui::modal_samples::{library, modal_sample, SampleSetup};
        use crate::ui::ModalKind;
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: false };
        let (_db, st) = library(setup, 5);
        let bar = st.nav_bar_rect();
        let at = |t: &str, r: Rect| Shown { text: t.to_string(), x: r.x + 5.0, y: r.y + 5.0, w: 20.0, h: 20.0 };
        let on = vec![at("Library", bar), at("A row under the bar", bar), at("A row above", Rect::new(100.0, 400.0, 10.0, 10.0))];
        let (ok, hid) = st.script_split(on, None);
        assert_eq!(ok.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["Library", "A row above"]);
        assert_eq!(hid.len(), 1);
        let (_db, st) = modal_sample(ModalKind::LibraryPanel, setup);
        let m = st.modal_rect().expect("a panel is open");
        let on = vec![at("In the panel", m), Shown { text: "Behind".into(), x: 10.0, y: 10.0, w: 20.0, h: 20.0 }];
        let (ok, hid) = st.script_split(on, None);
        assert_eq!((ok.len(), hid.len()), (1, 1));
        assert_eq!(ok[0].text, "In the panel");
        // A page word that lies under the panel is behind it when the host says the overlay began later.
        let on = vec![at("Page word under the panel", m), at("In the panel", m)];
        let (ok, _) = st.script_split(on, Some(1));
        assert_eq!(ok.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["In the panel"]);
    }

    #[test]
    fn nothing_found_lists_what_is_there() {
        let on = vec![s("Library", 0.0), s("Browse", 50.0)];
        let e = find(&on, "History", None).unwrap_err();
        assert!(e.contains("\"Library\"") && e.contains("\"Browse\""), "{e}");
    }
}

#[cfg(test)]
mod repo_tests {
    use crate::model::ExtensionRepo;
    use crate::ui::modal_samples::{library, SampleSetup};

    #[test]
    fn a_list_that_could_not_be_reached_says_so_instead_of_loading_for_ever() {
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: false };
        let (_db, mut st) = library(setup, 1);
        let repo = ExtensionRepo { id: 1, url: "http://127.0.0.1:8765/index.json".into(), name: String::new() };
        st.repos = vec![repo.clone()];
        assert_eq!(st.repo_load_failure(&repo), None, "still loading: nothing to say yet");
        st.on_setup_repo_loaded(&repo.url, Some("http://127.0.0.1:8765/index.json: io: Connection refused (os error 61)".into()));
        let said = st.repo_load_failure(&repo).expect("a failure is shown");
        assert!(said.contains("Connection refused") && said.contains("Refresh") && !said.contains("127.0.0.1"), "{said}");
        st.on_setup_repo_loaded(&repo.url, None);
        assert_eq!(st.repo_load_failure(&repo), None, "an answer clears it");
    }

    #[test]
    fn moving_a_title_to_another_source_also_searches_the_persons_own_folders() {
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: false };
        let (_db, mut st) = library(setup, 1);
        st.settings.local_dir = "/folders".into();
        st.on_sources_loaded(vec![crate::model::SourceInfo { id: 11, name: "Site".into(), lang: "en".into(), ..Default::default() }]);
        assert!(st.sources.iter().any(|s| s.is_local), "the folders are a source");
        st.migrate_manga = Some(crate::model::MangaItem { source_id: 11, ..Default::default() });
        st.run_migrate_search("berserk".into());
        let asked: Vec<i64> = st.cmds.iter().filter_map(|c| if let crate::ui::AppCmd::FetchGlobalSearch { source_id, .. } = c { Some(*source_id) } else { None }).collect();
        assert!(asked.contains(&crate::model::LOCAL_SOURCE_ID), "the folders are searched: {asked:?}");
        assert!(!asked.contains(&11), "the title's own source is not");
        // A title that lives in the folders goes to the other sources, not back to itself.
        st.cmds.clear();
        st.migrate_manga = Some(crate::model::MangaItem { source_id: crate::model::LOCAL_SOURCE_ID, ..Default::default() });
        st.run_migrate_search("berserk".into());
        let asked: Vec<i64> = st.cmds.iter().filter_map(|c| if let crate::ui::AppCmd::FetchGlobalSearch { source_id, .. } = c { Some(*source_id) } else { None }).collect();
        assert_eq!(asked, vec![11]);
    }

    #[test]
    fn after_a_move_the_page_shows_the_title_that_is_there_now() {
        use crate::model::{ChapterItem, MangaItem};
        use crate::ui::{MigrateConfirmState, Screen};
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: false };
        let (db, mut st) = library(setup, 1);
        let old = st.library[0].clone();
        st.open_manga_detail(old.clone(), &db);
        st.push_screen(Screen::MigrateSearch);
        let new = MangaItem { source_id: 6, url: "/n/1".into(), title: "Moved".into(), ..Default::default() };
        st.migrate_confirm = Some(MigrateConfirmState { old_manga: old.clone(), new_manga: new.clone(), migrate_chapters: true, migrate_categories: true, delete_old: true, ..Default::default() });
        let ch = ChapterItem { url: "/n/1/c1".into(), name: "Chapter 1".into(), chapter_number: 1.0, ..Default::default() };
        st.on_chapters_loaded(6, "/n/1", vec![ch], None, 1000, &db);
        assert!(db.get_manga_by_id(old.id).unwrap().unwrap().in_library);
        let (_, go) = st.migrate_confirm_buttons();
        st.handle_tap(go.x + go.w * 0.5, go.y + go.h * 0.5, 1100, &db);
        assert_eq!(st.library.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), vec!["Moved"], "the old entry is gone");
        assert_eq!(st.screen, Screen::MangaDetail);
        assert_eq!(st.detail_manga.as_ref().map(|m| m.title.as_str()), Some("Moved"), "the page shows the new title, not the removed one");
        assert_eq!(st.detail_chapters.len(), 1);
    }
}

#[cfg(test)]
mod sample_backup {
    use crate::ui::modal_samples::{library, SampleSetup};

    /// Not a test: writes a backup of the sample library (what a computer's Create backup writes, from the same
    /// shared code) to the file named in HOLO_SAMPLE_BACKUP, for trying "restore a backup from another app" on a phone.
    #[test]
    #[ignore]
    fn write_a_sample_backup_for_the_restore_sweep() {
        let Ok(path) = std::env::var("HOLO_SAMPLE_BACKUP") else { return };
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: true };
        let (db, _st) = library(setup, 5);
        let stats = crate::backup::create_tachibk_file(&db, std::path::Path::new(&path)).expect("backup written");
        eprintln!("wrote {path}: {stats:?}");
    }
}

#[cfg(test)]
mod offline_extensions {
    use crate::model::SourceInfo;
    use crate::ui::modal_samples::{library, SampleSetup};

    #[test]
    fn installed_extensions_are_listed_even_when_no_list_could_be_loaded_and_leave_with_their_source() {
        let setup = SampleSetup { look: crate::model::Look::Modern, frosted: true, width: 1170.0, height: 2532.0, density: 3.0, desktop: false };
        let (_db, mut st) = library(setup, 1);
        st.repo_extensions.clear();
        st.sources = vec![SourceInfo { id: 7, name: "Site A".into(), lang: "en".into(), pkg_name: "pkg.a".into(), ..Default::default() }];
        st.sync_installed_flags();
        let e = st.repo_extensions.iter().find(|e| e.pkg == "pkg.a").expect("the installed extension is listed with no list loaded");
        assert!(e.installed_code > 0 && e.name == "Site A" && e.stand_in);
        // A list that does load brings the real entry in its place.
        st.merge_repo_extensions(vec![crate::model::RepoExtension { name: "Site A".into(), pkg: "pkg.a".into(), apk: "a.apk".into(), code: 3, repo_base_url: "https://r.example".into(), ..Default::default() }]);
        assert_eq!(st.repo_extensions.iter().filter(|e| e.pkg == "pkg.a").count(), 1);
        assert_eq!(st.repo_extensions[0].apk, "a.apk");
        // A removed extension that was only a stand-in is not offered as installable.
        let (_db, mut st) = library(setup, 1);
        st.repo_extensions.clear();
        st.sources = vec![SourceInfo { id: 7, name: "Site A".into(), lang: "en".into(), pkg_name: "pkg.a".into(), ..Default::default() }];
        st.sync_installed_flags();
        st.sources.clear();
        st.sync_installed_flags();
        assert!(st.repo_extensions.is_empty(), "{:?}", st.repo_extensions.len());
    }
}
