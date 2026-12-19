//! Desktop & tablet page setups for `shot`: first-start guide, every settings section,
//! add-ons, tracking, translation, update errors, source browse/filters, and reader/player overlays.
use super::*;
use super::extra::o_with;
use manga_core::addons::Addon;
use manga_core::model::MangaItem;
use manga_core::ui::{BrowseFeed, SetupPage};

pub fn desk_setup(name: &str, o: &Opt) -> (MangaDb, AppState) {
    match name {
        "setup-welcome" | "setup-storage" | "setup-lists" | "setup-languages" | "setup-done" | "setup-restored" => {
            let dv = dev(&o.size);
            let (db, mut st) = base(o, &dv);
            st.settings.setup_done = false;
            st.settings.setup_page = 0;
            let page = match name {
                "setup-welcome" => SetupPage::Welcome,
                "setup-storage" => SetupPage::Storage,
                "setup-lists" => SetupPage::Lists,
                "setup-languages" => SetupPage::Languages,
                "setup-done" => SetupPage::Done,
                _ => SetupPage::Restored,
            };
            st.screen = Screen::Setup(page);
            if page == SetupPage::Restored {
                st.setup_restored = Some(manga_core::ui::SetupRestored {
                    manga: 42,
                    anime: 12,
                    categories: 5,
                    sites: 3,
                    needed: vec![1, 2, 3],
                    status: None,
                    ..Default::default()
                });
            }
            if page == SetupPage::Lists {
                st.repos = vec![ExtensionRepo { id: 1, url: "https://repo.example/index.min.json".into(), name: "Example".into() }];
            }
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "settings-library" | "settings-reader" | "settings-player" | "settings-browse" | "settings-translation" | "settings-tracking" | "settings-ai-service" | "settings-torrentio" | "settings-about" => {
            let (db, mut st) = setup(&o_with(o, "settings"));
            let sec = match name {
                "settings-library" => SettingsSection::Library,
                "settings-reader" => SettingsSection::Reader,
                "settings-player" => SettingsSection::Player,
                "settings-browse" => SettingsSection::Browse,
                "settings-translation" => SettingsSection::Translation,
                "settings-tracking" => SettingsSection::Tracking,
                "settings-ai-service" => SettingsSection::AiService,
                "settings-torrentio" => SettingsSection::Torrentio,
                _ => SettingsSection::About,
            };
            if sec == SettingsSection::Tracking {
                st.tracking.usable = vec![2, 1];
                st.tracking.accounts.push(manga_core::ui::TrackerAccount { tracker: 2, name: "Holo Tester".into(), expired: false });
            }
            if sec == SettingsSection::Torrentio {
                st.on_torrentio_present(true);
            }
            st.push_screen(Screen::SettingsSub(sec));
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "addons" => {
            let dv = dev(&o.size);
            let (db, mut st) = base(o, &dv);
            st.addons.runs = vec![
                (Addon::TranslationPack, manga_core::addons::AddonRun::Downloading { done: 42_000_000, total: 96_000_000 }),
                (Addon::Torrentio, manga_core::addons::AddonRun::Failed("Connection timed out".into())),
            ];
            st.rtx_pages = true;
            st.rtx_frames = true;
            st.rtx_files_needed = false;
            st.addons.disk.insert(Addon::NvidiaRtx, 443_000_000);
            st.addons.qualcomm_chip = true;
            st.screen = Screen::Main(MainTab::More);
            st.push_screen(Screen::Addons);
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "tracking-log" => {
            let dv = dev(&o.size);
            let setup_s = manga_core::ui::modal_samples::SampleSetup {
                look: o.look,
                frosted: o.glass,
                width: dv.w * dv.d,
                height: dv.h * dv.d,
                density: dv.d,
                desktop: dv.desktop,
            };
            let (db, mut st) = manga_core::ui::modal_samples::tracking_page_sample(setup_s, Screen::TrackingLog);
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
        "tracking-link" => {
            let dv = dev(&o.size);
            let setup_s = manga_core::ui::modal_samples::SampleSetup {
                look: o.look,
                frosted: o.glass,
                width: dv.w * dv.d,
                height: dv.h * dv.d,
                density: dv.d,
                desktop: dv.desktop,
            };
            let (db, mut st) = manga_core::ui::modal_samples::tracking_page_sample(setup_s, Screen::TrackingLinkLibrary);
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
        "translations" | "translation-log" => {
            let dv = dev(&o.size);
            let (db, mut st) = base(o, &dv);
            let r1 = db.add_translate_run(101, 1, "Lantern Harbor", "Chapter 106", NOW - 300_000).unwrap();
            let _ = db.log_translate_run(r1, "12:55:00  Starting translation\n12:55:04  Detected 18 speech boxes\n");
            let _ = db.finish_translate_run(r1, "done", "", 18, NOW - 240_000);
            let r2 = db.add_translate_run(102, 2, "The Quiet Cartographer", "Chapter 290", NOW - 120_000).unwrap();
            let _ = db.log_translate_run(r2, "12:58:00  Sending page 1\n12:58:10  HTTP 429 rate limit exceeded\n");
            let _ = db.finish_translate_run(r2, "failed", "HTTP 429 rate limit", 0, NOW - 110_000);
            let _r3 = db.add_translate_run(103, 3, "Salt and Static", "Chapter 117", NOW - 30_000).unwrap();
            st.screen = Screen::Main(MainTab::More);
            st.open_translations(&db);
            if name == "translation-log" {
                st.open_translate_log(r2, &db);
            }
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "translate-models" | "translate-languages" => {
            let (db, mut st) = setup(&o_with(o, "settings-translation"));
            if name == "translate-models" {
                st.push_screen(Screen::TranslateModels);
                st.on_translate_models(Ok(vec![
                    "gemini-2.5-flash".into(),
                    "gemini-2.5-pro".into(),
                    "claude-sonnet-4".into(),
                    "gpt-4.1-mini".into(),
                ]));
            } else {
                st.push_screen(Screen::TranslateLanguages);
            }
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "update-errors" => {
            let (db, mut st) = setup(&o_with(o, "updates"));
            st.push_screen(Screen::UpdateErrors);
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "source-browse" | "source-filters" => {
            let (db, mut st) = setup(&o_with(o, "browse"));
            let src = st.sources[0].clone();
            st.active_source = Some(src.clone());
            st.browse_feed = BrowseFeed::Popular;
            st.browse_items = (0..18)
                .map(|i| MangaItem {
                    id: 500 + i as i64,
                    source_id: src.id,
                    url: format!("/b/{i}"),
                    title: NAMES[i % NAMES.len()].into(),
                    ..Default::default()
                })
                .collect();
            st.browse_loading = false;
            st.push_screen(Screen::SourceBrowse);
            if name == "source-filters" {
                st.open_source_filters();
                st.on_source_filters_loaded(
                    src.id,
                    r#"[{"type":"header","name":"Status"},{"type":"checkbox","name":"Ongoing","state":true},{"type":"checkbox","name":"Completed","state":false},{"type":"sort","name":"Order by","values":["Popular","Latest","Updated"],"index":0,"ascending":false}]"#,
                );
            }
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        "modal-JumpReader" => {
            let (db, mut st) = setup(&o_with(o, "reader"));
            st.open_jump_list();
            st.cmds.clear();
            (db, st)
        }
        "modal-JumpPlayer" => {
            let (db, mut st) = setup(&o_with(o, "player"));
            st.open_jump_list();
            st.cmds.clear();
            (db, st)
        }
        "modal-PlayerMenu" => {
            let (db, mut st) = setup(&o_with(o, "player"));
            if let Some(p) = st.player.as_mut() {
                p.drawer_open = true;
                p.panel = manga_core::player::PlayerPanel::Menu;
            }
            st.cmds.clear();
            (db, st)
        }
        "modal-PlayerSubs" => {
            let dv = dev(&o.size);
            let setup_s = manga_core::ui::modal_samples::SampleSetup {
                look: o.look,
                frosted: o.glass,
                width: dv.w * dv.d,
                height: dv.h * dv.d,
                density: dv.d,
                desktop: dv.desktop,
            };
            let (db, mut st) = manga_core::ui::modal_samples::file_tracks_player(setup_s);
            if dv.desktop || dv.w >= 580.0 {
                st.set_window_width(dv.w * dv.d);
            }
            st.top_ins = dv.top * dv.d;
            st.bot_ins = dv.bot * dv.d;
            apply(&mut st, o);
            st.open_subtitles_list();
            st.fit_frame();
            st.cmds.clear();
            (db, st)
        }
        other => panic!("no such page: {other}"),
    }
}

pub const DESK_SHAPES: [&str; 14] = [
    "desk-720",
    "desktop",
    "desk-768",
    "desk-1080",
    "desk-1080-2x",
    "desk-1440",
    "desk-1440-2x",
    "wide",
    "wide1",
    "desk-narrow",
    "desk-tall-narrow",
    "ipad-port",
    "ipad-land",
    "fold-sq",
];

pub fn run_desk_batch(gl: &Gl, r: &mut Renderer, pages: &mut PagePass, args: &[String]) {
    let dir = args.get(1).expect("shot desk-batch <outdir> [pages] [sizes] [looks]");
    std::fs::create_dir_all(dir).unwrap();
    let page_list: Vec<String> = args
        .get(2)
        .filter(|s| !s.is_empty() && *s != "-")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|| {
            vec![
                "library", "updates", "history", "browse", "extensions", "title", "reader", "reader-settings",
                "player", "video-error", "downloads", "more", "settings", "appearance", "data-and-storage",
                "settings-library", "settings-reader", "settings-player", "settings-browse", "settings-translation",
                "settings-tracking", "settings-ai-service", "settings-torrentio", "settings-about", "categories",
                "repos", "languages", "setup-welcome", "setup-storage", "setup-lists", "setup-languages",
                "setup-done", "setup-restored", "addons", "tracking-log", "tracking-link", "translations",
                "translation-log", "translate-models", "translate-languages", "update-errors", "source-browse",
                "source-filters", "modal-JumpReader", "modal-JumpPlayer", "modal-PlayerMenu", "modal-PlayerSubs",
                "modal-TrackSheet", "alert", "text-question",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        });
    let size_list: Vec<String> = args
        .get(3)
        .filter(|s| !s.is_empty() && *s != "-")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|| DESK_SHAPES.iter().map(|s| (*s).to_string()).collect());
    let look_arg = args.get(4).map(|s| s.as_str()).unwrap_or("dark");
    let variants: Vec<(Look, bool, &str)> = match look_arg {
        "all" => vec![(Look::Modern, true, "dark"), (Look::Modern, false, "light"), (Look::Classic, true, "classic")],
        "light" => vec![(Look::Modern, false, "light")],
        "classic" => vec![(Look::Classic, true, "classic")],
        _ => vec![(Look::Modern, true, "dark")],
    };
    let mut n = 0usize;
    for (look, dark, tag) in variants {
        for size in &size_list {
            for page in &page_list {
                let o = Opt { page: page.clone(), size: size.clone(), look, dark, ..Opt::default() };
                let (_db, mut st) = setup(&o);
                let (w, h, px, _) = render(gl, r, pages, &mut st, &o);
                save_png(&format!("{dir}/{page}-{size}-{tag}.png"), w, h, &px);
                n += 1;
            }
        }
    }
    eprintln!("desk-batch saved {n} PNGs to {dir}");
}
