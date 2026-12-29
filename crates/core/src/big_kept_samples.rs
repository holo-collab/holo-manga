//! Big-screen mode: one state per kept page, for the highlight tests and the pictures. The
//! `match` over `Screen` below has no catch-all: a new screen does not compile until it says
//! whether it is a kept page and, if so, gets a sample.

use super::modal_samples::{base, SampleSetup};
use super::*;

/// The kept pages: every screen big-screen mode does not give its own page. Settings once
/// for the list and once for each of its sections; the first-start guide once per page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptPage {
    History,
    More,
    PrivateLibrary,
    Extensions,
    Categories,
    MigrateSource,
    MigrateSearch,
    MigrateList,
    MigrateTargets,
    Settings,
    Section(SettingsSection),
    UpdateErrors,
    SourceFilters,
    Languages,
    BulkMigrate,
    Downloads,
    Addons,
    Translations,
    Statistics,
    StatisticsList(crate::stats::StatsListKind),
    TranslationLog,
    TranslateModels,
    TranslateLanguages,
    TrackingLog,
    TrackingLinkLibrary,
    Setup(SetupPage),
}

impl KeptPage {
    pub const ALL: [KeptPage; 41] = [
        KeptPage::History,
        KeptPage::More,
        KeptPage::PrivateLibrary,
        KeptPage::Extensions,
        KeptPage::Categories,
        KeptPage::MigrateSource,
        KeptPage::MigrateSearch,
        KeptPage::MigrateList,
        KeptPage::MigrateTargets,
        KeptPage::Settings,
        KeptPage::Section(SettingsSection::Appearance),
        KeptPage::Section(SettingsSection::Library),
        KeptPage::Section(SettingsSection::Reader),
        KeptPage::Section(SettingsSection::Player),
        KeptPage::Section(SettingsSection::Browse),
        KeptPage::Section(SettingsSection::DataStorage),
        KeptPage::Section(SettingsSection::Translation),
        KeptPage::Section(SettingsSection::AiService),
        KeptPage::Section(SettingsSection::Tracking),
        KeptPage::Section(SettingsSection::Torrentio),
        KeptPage::Section(SettingsSection::About),
        KeptPage::UpdateErrors,
        KeptPage::SourceFilters,
        KeptPage::Languages,
        KeptPage::BulkMigrate,
        KeptPage::Downloads,
        KeptPage::Addons,
        KeptPage::Translations,
        KeptPage::Statistics,
        KeptPage::StatisticsList(crate::stats::StatsListKind::Titles),
        KeptPage::TranslationLog,
        KeptPage::TranslateModels,
        KeptPage::TranslateLanguages,
        KeptPage::TrackingLog,
        KeptPage::TrackingLinkLibrary,
        KeptPage::Setup(SetupPage::Welcome),
        KeptPage::Setup(SetupPage::Storage),
        KeptPage::Setup(SetupPage::Lists),
        KeptPage::Setup(SetupPage::Languages),
        KeptPage::Setup(SetupPage::Done),
        KeptPage::Setup(SetupPage::Restored),
    ];

    pub fn screen(self) -> Screen {
        match self {
            KeptPage::History => Screen::Main(MainTab::History),
            KeptPage::More => Screen::Main(MainTab::More),
            KeptPage::PrivateLibrary => Screen::PrivateLibrary,
            KeptPage::Extensions => Screen::Extensions,
            KeptPage::Categories => Screen::Categories,
            KeptPage::MigrateSource => Screen::MigrateSource,
            KeptPage::MigrateSearch => Screen::MigrateSearch,
            KeptPage::MigrateList => Screen::MigrateList,
            KeptPage::MigrateTargets => Screen::MigrateTargets,
            KeptPage::Settings => Screen::Settings,
            KeptPage::Section(s) => Screen::SettingsSub(s),
            KeptPage::UpdateErrors => Screen::UpdateErrors,
            KeptPage::SourceFilters => Screen::SourceFilters,
            KeptPage::Languages => Screen::Languages,
            KeptPage::BulkMigrate => Screen::BulkMigrate,
            KeptPage::Downloads => Screen::Downloads,
            KeptPage::Addons => Screen::Addons,
            KeptPage::Translations => Screen::Translations,
            KeptPage::Statistics => Screen::Statistics,
            KeptPage::StatisticsList(k) => Screen::StatisticsList(k),
            KeptPage::TranslationLog => Screen::TranslationLog,
            KeptPage::TranslateModels => Screen::TranslateModels,
            KeptPage::TranslateLanguages => Screen::TranslateLanguages,
            KeptPage::TrackingLog => Screen::TrackingLog,
            KeptPage::TrackingLinkLibrary => Screen::TrackingLinkLibrary,
            KeptPage::Setup(p) => Screen::Setup(p),
        }
    }

    /// The kept page a screen is, or None for the screens that have their own big-screen page.
    /// No catch-all arm: a new `Screen` must be named here.
    pub fn of(screen: &Screen) -> Option<KeptPage> {
        Some(match screen {
            Screen::Main(MainTab::Library | MainTab::Updates | MainTab::Browse) => return None,
            Screen::SourceBrowse | Screen::GlobalSearch | Screen::MangaDetail | Screen::Reader | Screen::NovelReader | Screen::Player | Screen::TrackingImport | Screen::AiringSchedule | Screen::Discover => return None,
            Screen::Main(MainTab::History) => KeptPage::History,
            Screen::Main(MainTab::More) => KeptPage::More,
            Screen::PrivateLibrary => KeptPage::PrivateLibrary,
            Screen::Extensions => KeptPage::Extensions,
            Screen::Categories => KeptPage::Categories,
            Screen::MigrateSource => KeptPage::MigrateSource,
            Screen::MigrateSearch => KeptPage::MigrateSearch,
            Screen::MigrateList => KeptPage::MigrateList,
            Screen::MigrateTargets => KeptPage::MigrateTargets,
            Screen::Settings => KeptPage::Settings,
            Screen::SettingsSub(s) => KeptPage::Section(*s),
            Screen::UpdateErrors => KeptPage::UpdateErrors,
            Screen::SourceFilters => KeptPage::SourceFilters,
            Screen::Languages => KeptPage::Languages,
            Screen::BulkMigrate => KeptPage::BulkMigrate,
            Screen::Downloads => KeptPage::Downloads,
            Screen::Addons => KeptPage::Addons,
            Screen::Translations => KeptPage::Translations,
            Screen::Statistics => KeptPage::Statistics,
            Screen::StatisticsList(k) => KeptPage::StatisticsList(*k),
            Screen::TranslationLog => KeptPage::TranslationLog,
            Screen::TranslateModels => KeptPage::TranslateModels,
            Screen::TranslateLanguages => KeptPage::TranslateLanguages,
            Screen::TrackingLog => KeptPage::TrackingLog,
            Screen::TrackingLinkLibrary => KeptPage::TrackingLinkLibrary,
            Screen::Setup(p) => KeptPage::Setup(*p),
        })
    }
}

fn manga(i: usize) -> MangaItem {
    MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title number {i}"), in_library: true, unread_count: 2, ..Default::default() }
}

fn sources() -> Vec<SourceInfo> {
    vec![
        SourceInfo { id: 5, name: "Site One".into(), lang: "en".into(), supports_latest: true, ..Default::default() },
        SourceInfo { id: 6, name: "Site Two".into(), lang: "en".into(), ..Default::default() },
        SourceInfo { id: 7, name: "Site Three".into(), lang: "ja".into(), ..Default::default() },
    ]
}

/// A state on `p` with the big-screen mode on, back stack one deep (the home page), and enough
/// on the page that it has things to press. `s.desktop` should be true and `s.density` the
/// kept-page density (use `kept_setup`).
pub fn kept_sample(p: KeptPage, s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.sources = sources();
    st.torrentio_ready = true;
    st.screen = Screen::Main(MainTab::Library);
    st.set_big_screen(true, true, &db);
    st.set_window_width(s.width);
    st.take_cmds();
    st.history = (0..14)
        .map(|i| HistoryEntry {
            manga_id: i,
            source_id: 5,
            manga_url: format!("/m/{i}"),
            manga_title: format!("Title number {i}"),
            chapter_id: i,
            chapter_url: format!("/c{i}"),
            chapter_name: format!("Chapter {i}"),
            last_read_ms: 1_720_000_000_000 - i * 3_600_000,
            ..Default::default()
        })
        .collect();
    let jobs = |state: DlState, n: usize| {
        (0..n).map(move |i| DownloadJob { manga: manga(i), chapter: ChapterItem { url: format!("/c{i}"), name: format!("Chapter {i}"), chapter_number: i as f32, ..Default::default() }, state: state.clone() })
    };
    match p {
        KeptPage::Downloads => {
            st.download_jobs = jobs(DlState::Running, 2).chain(jobs(DlState::Failed("No connection".into()), 3)).collect();
        }
        KeptPage::UpdateErrors => {
            st.update_errors = (0..6)
                .map(|i| UpdateError { manga_id: i, source_id: 5, title: format!("Title number {i}"), source: "Site One (EN)".into(), reason: "Timed out".into(), anime: false })
                .collect();
        }
        KeptPage::Translations | KeptPage::TranslationLog => {
            for i in 0..8 {
                let id = db.add_translate_run(i, i, &format!("Title number {i}"), &format!("Chapter {i}"), 1_720_000_000_000).unwrap();
                let _ = db.log_translate_run(id, "12:00 started\n12:01 done\n");
                let _ = db.finish_translate_run(id, "done", "", 12, 1_720_000_060_000);
            }
            st.translate_runs = db.list_translate_runs(8).unwrap_or_default();
            st.translate_runs_checked = true;
            st.translate_log_run = st.translate_runs.first().cloned();
        }
        KeptPage::TranslateModels => {
            st.translate_models = Some(Ok((0..12).map(|i| format!("model-{i}")).collect()));
        }
        KeptPage::MigrateSearch => {
            st.migrate_results = (0..3)
                .map(|g| SearchGroup { source_id: 5 + g, name: format!("Site {g} (EN)"), loading: false, items: (0..4).map(manga).collect(), error: None })
                .collect();
        }
        KeptPage::MigrateTargets => {
            st.migrate_targets = Some(MigrateTargetsState {
                selected: vec![5],
                next: MigrateTargetsNext::Configure,
            });
        }
        KeptPage::BulkMigrate => {
            st.bulk = Some(BulkMigrate {
                items: (0..6).map(|i| BulkItem { old: manga(i), state: if i % 2 == 0 { BulkState::Found { new: manga(i + 20), source: "Site Two (EN)".into() } } else { BulkState::NotFound }, include: i % 2 == 0, target: None, targets: Vec::new() }).collect(),
                ..Default::default()
            });
        }
        KeptPage::Extensions => {
            let _ = db.add_repo("https://example.org/repo/index.min.json", "Example repo");
            let _ = db.add_repo("https://example.net/other/index.min.json", "Other repo");
            st.repos = db.list_repos().unwrap_or_default();
        }
        KeptPage::Categories => {
            for n in ["Reading", "Later", "Favourites"] {
                let _ = db.add_category(n);
            }
        }
        KeptPage::MigrateSource => st.migrate_source_id = 5,
        // The sites the page lists are the ones this build can sign in to.
        KeptPage::Section(SettingsSection::Tracking) | KeptPage::TrackingLog | KeptPage::TrackingLinkLibrary => {
            st.tracking.usable = vec![holo_track::trackers::ANILIST, holo_track::trackers::MYANIMELIST, holo_track::trackers::KITSU];
        }
        KeptPage::SourceFilters => {
            st.browse_filters = vec![
                SourceFilter::Header { name: "Filters".into() },
                SourceFilter::Checkbox { name: "Completed".into(), state: false },
                SourceFilter::Checkbox { name: "Ongoing".into(), state: true },
                SourceFilter::Tristate { name: "Action".into(), state: 0 },
                SourceFilter::Tristate { name: "Drama".into(), state: 1 },
            ];
        }
        _ => {}
    }
    for i in 0..14 {
        let _ = db.upsert_manga(&manga(i));
    }
    st.load_from_db_keep_mode(&db);
    st.push_screen(p.screen());
    st.fit_frame();
    st.estimate_page_room();
    st.cmds.clear();
    (db, st)
}

/// Browse's Extensions page (where an extension is installed): a kept page of its own that
/// is a tab of Browse, so it is not in `KeptPage::ALL`.
pub fn extensions_tab_sample(setup: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = kept_sample(KeptPage::More, setup);
    st.repo_extensions = vec![
        RepoExtension { name: "MangaDex".into(), pkg: "eu.kanade.mangadex".into(), lang: "all".into(), version: "1.6.6".into(), code: 6, repo_base_url: "https://example.org/repo".into(), ..Default::default() },
        RepoExtension { name: "Other Site".into(), pkg: "eu.kanade.other".into(), lang: "en".into(), version: "1.2.0".into(), code: 2, repo_base_url: "https://example.org/repo".into(), ..Default::default() },
    ];
    st.back_stack.clear();
    st.screen = Screen::Main(MainTab::Browse);
    st.browse_subtab = BrowseSubTab::Extensions;
    st.fit_frame();
    st.estimate_page_room();
    (db, st)
}

/// The layout the kept pages are tested at: the computer app, Classic, the big-screen density.
pub fn kept_setup(width: f32, height: f32) -> SampleSetup {
    SampleSetup { look: Look::Classic, frosted: false, width, height, density: (height / 800.0).max(0.5) * KEPT_DP_AT_800, desktop: true }
}

impl AppState {
    /// Reloads what the sample put in the database without touching the saved mode.
    fn load_from_db_keep_mode(&mut self, db: &MangaDb) {
        let (history, jobs, errors) = (self.history.clone(), self.download_jobs.clone(), self.update_errors.clone());
        let (runs, models, mig, bulk, log) = (self.translate_runs.clone(), self.translate_models.clone(), self.migrate_results.clone(), self.bulk.take(), self.translate_log_run.clone());
        self.reload_library(db);
        self.categories = db.list_categories().unwrap_or_default();
        self.history = history;
        self.download_jobs = jobs;
        self.update_errors = errors;
        self.translate_runs = runs;
        self.translate_models = models;
        self.migrate_results = mig;
        self.bulk = bulk;
        self.translate_log_run = log;
    }

    /// The drawing normally says how far a page scrolls; a state that was never drawn finds
    /// it by scrolling until no control touches the bottom of the band.
    pub(crate) fn estimate_page_room(&mut self) {
        let (top, bottom) = self.kept_band();
        let mut content_bottom = 0.0f32;
        let mut at = 0.0f32;
        // A bar fixed to the bottom does not move with the page: ignore what holds still.
        self.scroll_y = 0.0;
        let rest: Vec<Rect> = self.kept_spot_targets().iter().map(|t| t.rect).collect();
        self.scroll_y = 10.0;
        let pinned: Vec<Rect> = self.kept_spot_targets().iter().map(|t| t.rect).filter(|r| rest.contains(r)).collect();
        for _ in 0..400 {
            self.scroll_y = at;
            let touching = self.kept_spot_targets().iter().fold(false, |any, t| {
                if t.rect.y > top && !pinned.contains(&t.rect) {
                    content_bottom = content_bottom.max(t.rect.y + t.rect.h + at);
                }
                any || (t.rect.y > top && !pinned.contains(&t.rect) && t.rect.y + t.rect.h >= bottom - 0.5)
            });
            if !touching {
                break;
            }
            at += (bottom - top) * 0.4;
        }
        self.scroll_y = 0.0;
        self.max_scroll = (content_bottom + 16.0 * self.density - bottom).max(0.0);
        // The first-start guide's drawing sets its own room: what is under its band and above
        // its buttons.
        if matches!(self.screen, Screen::Setup(_)) {
            let l = self.setup_layout();
            self.max_scroll = (l.content_bottom - l.view_bottom).max(0.0);
        }
    }
}
