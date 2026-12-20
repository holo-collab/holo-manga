//! A state with each sheet, panel, menu or question the app can open over a page, for the
//! measuring picture test (`crates/ui/src/panel_spacing_tests.rs`). The `match` is exhaustive:
//! a new `ModalKind` does not compile until it has a sample here.

use super::*;

/// How a sample is laid out: look, theme, whether Frosted glass is on, and the screen.
#[derive(Clone, Copy, Debug)]
pub struct SampleSetup {
    pub look: Look,
    pub frosted: bool,
    pub width: f32,
    pub height: f32,
    pub density: f32,
    pub desktop: bool,
}

pub(crate) fn base(s: SampleSetup) -> (MangaDb, AppState) {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(s.density);
    let d = s.density;
    st.width = s.width;
    st.height = s.height;
    st.top_ins = if s.desktop { 0.0 } else { 24.0 * d };
    st.bot_ins = if s.desktop { 0.0 } else { 16.0 * d };
    st.desktop = s.desktop;
    st.settings.look = s.look;
    st.settings.frosted_glass = s.frosted;
    st.settings.setup_done = true;
    st.settings.reader_hint_seen = true;
    st.settings.select_tip_seen = true;
    st.clock_ms = 1_720_000_000_000;
    (db, st)
}

fn chapters(n: i64, anime: bool) -> Vec<ChapterItem> {
    (1..=n)
        .rev()
        .map(|i| ChapterItem {
            url: format!("/c{i}"),
            name: format!("{} {i}", if anime { "Episode" } else { "Chapter" }),
            chapter_number: i as f32,
            scanlator: if i % 3 == 0 { "Team A".into() } else { String::new() },
            date_upload: 1_700_000_000_000 + i * 86_400_000 * 3,
            read: i < 30,
            downloaded_path: if i == 35 { "/dl/35".into() } else { String::new() },
            ..Default::default()
        })
        .collect()
}

pub fn library(s: SampleSetup, n: usize) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    for i in 0..n {
        let m = db
            .upsert_manga(&MangaItem { source_id: 5, url: format!("/m/{i}"), title: format!("Title {i}"), in_library: true, unread_count: 3, ..Default::default() })
            .unwrap();
        db.sync_chapters(m.id, &chapters(3, false), 100).unwrap();
    }
    st.load_from_db(&db);
    st.sources = vec![SourceInfo { id: 5, name: "S".into(), lang: "en".into(), ..Default::default() }];
    st.screen = Screen::Main(MainTab::Library);
    (db, st)
}

fn reader(s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/f".into(), title: "My Girlfriend Was Already Fully Trained".into(), ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(60, false), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Chapter 33").unwrap();
    let url = all[idx].url.clone();
    st.open_reader(m, all, idx);
    let pages = (0..22).map(|i| PageInfo { index: i, url: format!("/p{i}"), image_url: format!("https://x/{i}.jpg") }).collect();
    st.on_page_list_loaded(5, &url, pages, None, 1, &db);
    let r = st.reader.as_mut().unwrap();
    r.mode = ReaderMode::Ltr;
    r.current_page = 2;
    r.hud_visible = true;
    for i in 0..22 {
        r.page_sizes.insert(i, (400, 600));
    }
    (db, st)
}

fn player(s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.sources = vec![SourceInfo { id: 9, name: "AnimePahe".into(), kind: 1, ..Default::default() }];
    let m = db.upsert_manga(&MangaItem { source_id: 9, url: "/a".into(), title: "My Girlfriend Was Already Fully Trained".into(), kind: 1, ..Default::default() }).unwrap();
    db.sync_chapters(m.id, &chapters(60, true), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Episode 33").unwrap();
    st.open_reader(m, all, idx);
    let p = st.player.as_mut().unwrap();
    p.loading = false;
    p.buffering = false;
    p.playing = true;
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    p.position_ms = 724_000;
    p.duration_ms = 1_450_000;
    (db, st)
}

/// The marks a sample version has: none, one, two, or many languages in turn.
fn sample_languages(i: usize) -> Vec<String> {
    let l: &[&str] = match i % 6 {
        0 => &["ja"],
        1 => &["ja", "en"],
        2 => &[],
        3 => &["en", "fr", "de", "es"],
        4 => &[],
        _ => &["id", "en"],
    };
    l.iter().map(|c| c.to_string()).collect()
}

/// A player on one of the Torrentio add-on's episodes that has twelve versions on offer, the
/// third of them playing.
pub fn versions_player(s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.torrentio_ready = true;
    // Japanese is ticked: the versions marked only with other languages are hidden behind the last row.
    st.settings.torrentio_show_langs = "ja".into();
    let m = db
        .upsert_manga(&MangaItem { source_id: crate::addons::TORRENTIO_ANIME, url: "kitsu:46474".into(), title: "Sousou no Frieren".into(), kind: 1, ..Default::default() })
        .unwrap();
    db.sync_chapters(m.id, &chapters(28, true), 1).unwrap();
    let all = db.list_chapters(m.id).unwrap();
    let idx = all.iter().position(|c| c.name == "Episode 1").unwrap();
    st.open_player_now(m, all, idx);
    let quality = [("4K", 2160u32), ("1080p", 1080), ("1080p", 1080), ("720p", 720), ("720p", 720), ("480p", 480)];
    let videos: Vec<crate::player::VideoOption> = (0..16)
        .map(|i| {
            let (q, _) = quality[i % quality.len()];
            let sharers = 150 - i as u32 * 8;
            crate::player::VideoOption {
                token: format!("tio|{:040x}|{i}", i + 1),
                title: format!("{q} · {}.{} GB · {sharers} sharers", 1 + (i % 3), i % 10),
                detail: if i % 4 == 0 {
                    format!("[Feibanyama] Sousou no Frieren - 01 [IQIYI WebRip {q} HEVC OPUS Multi-Subs] [{i:08X}].mkv")
                } else {
                    format!("Frieren.Beyond.Journeys.End.S01E01.{q}.WEB-DL.mkv")
                },
                bytes: 1_400_000_000,
                sharers,
                languages: sample_languages(i),
                audio_kind: if i % 5 == 4 { "dual".into() } else { "unknown".into() },
                ..Default::default()
            }
        })
        .collect();
    let p = st.player.as_mut().unwrap();
    p.servers = vec![crate::player::Server { name: "Torrentio".into(), token: "tio|series/kitsu:46474:1".into(), lazy: false, videos }];
    p.current = Some((0, 2));
    p.loading = false;
    p.buffering = false;
    p.playing = true;
    p.started = true;
    p.osd_visible = true;
    p.osd_until = u64::MAX;
    p.position_ms = 724_000;
    p.duration_ms = 1_450_000;
    (db, st)
}

/// The title's page of an add-on film (Big Buck Bunny's shape: one play row), with its play row
/// pressed: the version pick is open over the page, loading, with the versions, or failed.
pub fn pick_page(s: SampleSetup, phase: ModalKind) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.torrentio_ready = true;
    st.settings.torrentio_show_langs = "ja".into();
    let m = db
        .upsert_manga(&MangaItem {
            source_id: crate::addons::TORRENTIO_FILMS,
            url: "tt1254207".into(),
            title: "Big Buck Bunny".into(),
            description: "A large and lovable rabbit deals with three tiny bullies, led by a flying squirrel, who are determined to ruin his day.".into(),
            kind: 1,
            ..Default::default()
        })
        .unwrap();
    db.sync_chapters(m.id, &[ChapterItem { url: "movie/tt1254207".into(), name: "Big Buck Bunny".into(), chapter_number: 1.0, ..Default::default() }], 1).unwrap();
    st.open_manga_detail(m, &db);
    st.detail_loading = false;
    st.fit_frame();
    let (m, chs) = (st.detail_manga.clone().unwrap(), st.detail_chapters.clone());
    st.open_reader(m, chs, 0);
    match phase {
        ModalKind::PickList => {
            let quality = ["4K", "1080p", "1080p", "720p", "720p", "480p"];
            let videos: Vec<crate::player::VideoOption> = (0..16)
                .map(|i| {
                    let (q, sharers) = (quality[i % quality.len()], 150 - i as u32 * 8);
                    crate::player::VideoOption {
                        token: format!("tio|{:040x}|{i}", i + 1),
                        title: format!("{q} · {}.{} GB · {sharers} sharers", 1 + (i % 3), i % 10),
                        detail: format!("Big.Buck.Bunny.2008.{q}.BluRay.x265-GROUP{i}.mkv"),
                        sharers,
                        languages: sample_languages(i),
                        audio_kind: if i % 5 == 4 { "dual".into() } else { "unknown".into() },
                        ..Default::default()
                    }
                })
                .collect();
            let servers = vec![crate::player::Server { name: "Torrentio".into(), token: "tio|movie/tt1254207".into(), lazy: false, videos }];
            st.on_pre_pick_servers_for_sample(servers);
        }
        ModalKind::PickFailed => {
            st.on_videos_loaded("[]", "Nobody answered. Check the connection and try again.");
        }
        _ => {}
    }
    st.cmds.clear();
    (db, st)
}

impl AppState {
    fn on_pre_pick_servers_for_sample(&mut self, servers: Vec<crate::player::Server>) {
        let json: Vec<String> = servers
            .iter()
            .map(|s| {
                let vs: Vec<String> = s
                    .videos
                    .iter()
                    .map(|v| {
                        let l: Vec<String> = v.languages.iter().map(|c| format!("\"{c}\"")).collect();
                        format!(r#"{{"token":"{}","title":"{}","detail":"{}","sharers":{},"languages":[{}],"audio_kind":"{}"}}"#, v.token, v.title, v.detail, v.sharers, l.join(","), v.audio_kind)
                    })
                    .collect();
                format!(r#"{{"name":"{}","token":"{}","lazy":false,"videos":[{}]}}"#, s.name, s.token, vs.join(","))
            })
            .collect();
        self.on_videos_loaded(&format!("[{}]", json.join(",")), "");
    }
}

/// A player whose video has a source's subtitle file and, inside the file, two subtitle tracks and
/// two sound tracks (Japanese playing), as a torrent's video usually has.
pub fn file_tracks_player(s: SampleSetup) -> (MangaDb, AppState) {
    use crate::player::{FileTrack, TrackKind};
    let (db, mut st) = player(s);
    let p = st.player.as_mut().unwrap();
    let video = crate::player::VideoOption {
        token: "9|0|0".into(),
        title: "1080p".into(),
        url: "https://v/1080.mkv".into(),
        subtitles: vec![crate::player::Track { url: "https://v/en.vtt".into(), lang: "English".into() }],
        ..Default::default()
    };
    p.servers = vec![crate::player::Server { name: "S".into(), token: "9|0".into(), lazy: false, videos: vec![video] }];
    p.current = Some((0, 0));
    p.started = true;
    let t = |id, kind, lang: &str, label: &str| FileTrack { id, kind, lang: lang.into(), label: label.into(), can_show: true };
    p.file_tracks = vec![
        t(1, TrackKind::Sub, "eng", ""),
        t(2, TrackKind::Sub, "jpn", "Signs and songs"),
        t(1, TrackKind::Audio, "jpn", ""),
        t(2, TrackKind::Audio, "eng", "Dub"),
    ];
    p.file_sub = Some(1);
    p.file_audio = Some(1);
    (db, st)
}

/// The add-on's settings page (downloaded), with two languages ticked in "Show versions in".
pub fn language_settings(s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.settings.media_kind = MediaKind::Anime;
    st.settings.new_look_note_seen = true;
    st.on_torrentio_present(true);
    st.settings.torrentio_show_langs = "en,ja".into();
    st.settings.torrentio_sound_lang = "ja".into();
    st.open_torrentio_settings();
    st.cmds.clear();
    (db, st)
}

/// A state with `kind` open. Reader and player samples are the chapter list over a reader
/// (or the episode list over a player) for `Jump`; the player's own panel is its Speed list.
/// The Extensions page's rows for the samples: one installed and current, one installed with an
/// update waiting, one not installed, and a long name.
pub fn sample_extensions() -> Vec<RepoExtension> {
    let e = |name: &str, pkg: &str, installed: i64, code: i64| RepoExtension {
        name: name.into(),
        pkg: pkg.into(),
        lang: "all".into(),
        code,
        version: format!("1.6.{code}"),
        installed_code: installed,
        repo_base_url: "https://repo.example".into(),
        ..Default::default()
    };
    vec![e("Current Site", "p.current", 5, 5), e("Update Site", "p.update", 4, 6), e("Not Installed Site", "p.fresh", 0, 3), e("A Rather Long Extension Name Here", "p.long", 2, 2)]
}

pub fn modal_sample(kind: ModalKind, s: SampleSetup) -> (MangaDb, AppState) {
    let (db, mut st) = match kind {
        ModalKind::History => {
            let (db, mut st) = library(s, 3);
            st.history_dialog = Some(ui_history::HistoryDialog { count: 3, title: "Clear history".into(), text: "Remove all of it?".into(), go: "Clear".into(), ext_pkg: None, library_id: None, category_id: None, confirm: None });
            (db, st)
        }
        ModalKind::AddonQuestion => {
            let (db, mut st) = library(s, 3);
            st.addons.asking_delete = Some(Addon::NvidiaRtx);
            (db, st)
        }
        ModalKind::AddonSource => {
            let (db, mut st) = library(s, 3);
            st.addons.asking_source = Some("someone/else".into());
            (db, st)
        }
        ModalKind::Notice => {
            let (db, mut st) = library(s, 3);
            st.torrentio_ready = true;
            st.torrentio_notice = true;
            (db, st)
        }
        ModalKind::Jump => {
            let (db, mut st) = if s.width > s.height || s.desktop { player(s) } else { reader(s) };
            st.open_jump_list();
            (db, st)
        }
        ModalKind::Versions => {
            let (db, mut st) = versions_player(s);
            st.open_versions_list();
            (db, st)
        }
        ModalKind::PickLoading | ModalKind::PickList | ModalKind::PickFailed => pick_page(s, kind),
        ModalKind::TrackSignIn | ModalKind::TrackQuestion | ModalKind::TrackSheet | ModalKind::TrackDetail | ModalKind::TrackSearch => tracking_sample(s, kind),
        ModalKind::LanguageList => {
            let (db, mut st) = language_settings(s);
            st.on_language_row(crate::ui::ui_tio_lang::ROW_SHOW);
            (db, st)
        }
        ModalKind::Subtitles => {
            let (db, mut st) = file_tracks_player(s);
            st.open_subtitles_list();
            (db, st)
        }
        ModalKind::PlayerPanel => {
            let (db, mut st) = player(s);
            let p = st.player.as_mut().unwrap();
            p.drawer_open = true;
            p.panel = crate::player::PlayerPanel::Menu;
            (db, st)
        }
        ModalKind::ReaderSheet => {
            let (db, mut st) = reader(s);
            st.open_reader_settings();
            (db, st)
        }
        ModalKind::DownloadSheet | ModalKind::TitleMenu => {
            let (db, mut st) = base(s);
            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "T".into(), in_library: true, ..Default::default() }).unwrap();
            db.sync_chapters(m.id, &chapters(6, false), 100).unwrap();
            st.open_manga_detail(m, &db);
            st.open_title_menu(if kind == ModalKind::TitleMenu { TitleMenu::More } else { TitleMenu::Download });
            (db, st)
        }
        ModalKind::Choice => {
            let (db, mut st) = library(s, 3);
            st.screen = Screen::Settings;
            st.choice_menu = Some((Choice::LibraryDisplay, Rect::new(40.0, s.height * 0.4, s.width - 80.0, 60.0 * s.density)));
            (db, st)
        }
        ModalKind::CoverMenu => {
            let (db, mut st) = library(s, 12);
            st.scroll_y = 0.0;
            let r = st.grid_card_rect(1, st.library_grid_top(), false);
            let m = st.visible_library()[1].clone();
            st.open_cover_menu(m, r);
            (db, st)
        }
        ModalKind::ExtMenu | ModalKind::ExtRemove => {
            let (db, mut st) = base(s);
            st.screen = Screen::Main(MainTab::Browse);
            st.browse_subtab = BrowseSubTab::Extensions;
            st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
            st.ext_lang_filter = "ALL".into();
            st.repo_extensions = sample_extensions();
            st.scroll_y = 0.0;
            let list = st.filtered_repo_extensions();
            // The first installed row that has an update waiting: its menu has both lines.
            let ext = list.iter().find(|e| e.installed_code > 0 && e.code > e.installed_code).cloned().expect("a row with an update");
            let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
            let i = list.iter().position(|e| e.pkg == ext.pkg).unwrap();
            let (fx, fw) = st.ext_item_frame(i, counts);
            let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
            let (_, more) = st.ext_row_buttons(fx, fw, row_top, true);
            let m = more.unwrap();
            let from = Rect::new(m.x, m.y + st.ext_body_top() - st.scroll_y, m.w, m.h);
            if kind == ModalKind::ExtMenu {
                st.open_extension_menu(ext, from);
            } else {
                st.ask_remove_extension(&ext);
            }
            (db, st)
        }
        ModalKind::LibraryPanel => {
            let (db, mut st) = library(s, 12);
            st.lib_sheet_open = true;
            (db, st)
        }
        ModalKind::Migrate => {
            let (db, mut st) = library(s, 3);
            st.migrate_confirm = Some(MigrateConfirmState { from: Rect::new(s.width * 0.5, s.height * 0.6, 300.0, 440.0), ..Default::default() });
            (db, st)
        }
        ModalKind::TitleInfo => {
            let (db, mut st) = base(s);
            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Sousou no Frieren".into(), in_library: true, kind: 1, ..Default::default() }).unwrap();
            db.sync_chapters(m.id, &chapters(6, false), 100).unwrap();
            st.settings.third_party_metadata = true;
            st.open_manga_detail(m, &db);
            st.detail_loading = false;
            st.open_title_info_modal(&db);
            st.detail_meta_loading = false;
            st.detail_meta = Some(std::sync::Arc::new(holo_track::TitleMetadata {
                anilist_id: 154587,
                mal_id: Some(52991),
                title: "Sousou no Frieren".into(),
                native_title: "葬送のフリーレン".into(),
                format: "TV".into(),
                season: "Fall 2023".into(),
                start_year: Some(2023),
                total: 28,
                duration_mins: 24,
                status: "Finished".into(),
                popularity: Some(509_141),
                favourites: Some(58_444),
                studios: vec!["MADHOUSE".into()],
                genres: vec!["Adventure".into(), "Drama".into(), "Fantasy".into()],
                description: "After a ten-year quest to defeat the Demon King, Frieren sets out to understand humanity.".into(),
                scores: vec![
                    holo_track::extras::SiteScore { site: "MyAnimeList".into(), score_x100: 924, votes: Some(961_923), rank: Some(1), url: "https://myanimelist.net/anime/52991".into() },
                    holo_track::extras::SiteScore { site: "AniList".into(), score_x100: 900, votes: None, rank: None, url: "https://anilist.co/anime/154587".into() },
                    holo_track::extras::SiteScore { site: "Kitsu".into(), score_x100: 889, votes: None, rank: None, url: "https://kitsu.app/anime/46474".into() },
                    holo_track::extras::SiteScore { site: "Shikimori".into(), score_x100: 924, votes: None, rank: None, url: "https://shikimori.one/animes/52991".into() },
                ],
                scores_complete: true,
                characters: vec![holo_track::extras::CharacterInfo {
                    anilist_id: 176754,
                    name: "Frieren".into(),
                    role: "Main".into(),
                    voice_actor: "Atsumi Tanezaki".into(),
                    ..Default::default()
                }],
                fetched_at: 1000,
                ..Default::default()
            }));
            (db, st)
        }
        ModalKind::LanQr => {
            let (db, mut st) = base(s);
            st.screen = Screen::SettingsSub(SettingsSection::LanTransfer);
            let uri = "hololan1://192.168.1.50:48213#AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
            let (qr_size, qr_modules) = match holo_sync_client::QrMatrix::encode(uri) {
                Ok(m) => (m.size, m.dark),
                Err(_) => (0, Vec::new()),
            };
            st.lan_qr = Some(LanQrUiState {
                phase: LanQrPhase::Waiting,
                qr_uri: uri.into(),
                manual_code: "192.168.1.50:48213-ABCD1234".into(),
                ips: vec!["192.168.1.50".into()],
                port: 48213,
                qr_size,
                qr_modules,
            });
            (db, st)
        }
    };
    st.cmds.clear();
    (db, st)
}

/// A made-up state with the panel of `kind` open, for the measuring picture test and the
/// pictures.
pub fn tracking_sample(s: SampleSetup, kind: ModalKind) -> (MangaDb, AppState) {
    let (db, mut st) = base(s);
    st.tracking.usable = vec![holo_track::trackers::ANILIST, holo_track::trackers::MYANIMELIST];
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    match kind {
        ModalKind::TrackQuestion => {
            st.tracking.accounts.push(TrackerAccount { tracker: holo_track::trackers::ANILIST, name: "Holo Tester".into(), expired: false });
            st.tracking.question = Some(TrackingQuestion::SignOut { tracker: holo_track::trackers::ANILIST, dropped: 3 });
        }
        ModalKind::TrackSheet | ModalKind::TrackDetail => {
            st.tracking.accounts.push(TrackerAccount { tracker: holo_track::trackers::ANILIST, name: "Holo Tester".into(), expired: false });
            st.tracking.accounts.push(TrackerAccount { tracker: holo_track::trackers::MYANIMELIST, name: "Holo Tester".into(), expired: false });
            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Sousou no Frieren".into(), in_library: true, ..Default::default() }).unwrap();
            db.sync_chapters(m.id, &chapters(6, false), 100).unwrap();
            let link = crate::model::TrackLink {
                tracker_id: holo_track::trackers::ANILIST,
                remote_id: 1001,
                title: "Sousou no Frieren".into(),
                last_chapter_read: 42.0,
                total_chapters: 120,
                status: 1,
                score: 80.0,
                start_date: 1_741_737_600_000,
                tracking_url: "https://anilist.co/manga/1001".into(),
                ..Default::default()
            };
            let _ = holo_track::store::save_link(db.conn(), m.id, &link);
            // A Kitsu block (every field) and a MangaUpdates block (no dates, no private).
            for (t, score, status) in [(holo_track::trackers::KITSU, 14.0, 1), (holo_track::trackers::MANGAUPDATES, 7.5, 0)] {
                st.tracking.usable.push(t);
                st.tracking.accounts.push(TrackerAccount { tracker: t, name: "Holo Tester".into(), expired: false });
                let _ = holo_track::store::save_link(db.conn(), m.id, &crate::model::TrackLink { tracker_id: t, score, status, tracking_url: String::new(), ..link.clone() });
            }
            // A Komga block (status shown, chapters): the title comes from a Komga source.
            st.sources = vec![SourceInfo { id: 5, name: "Komga".into(), lang: "all".into(), pkg_name: "eu.kanade.tachiyomi.extension.all.komga".into(), base_url: "http://komga.local:25600".into(), ..Default::default() }];
            st.tracking.accounts.push(TrackerAccount { tracker: holo_track::trackers::KOMGA, name: String::new(), expired: false });
            let _ = holo_track::store::save_link(
                db.conn(),
                m.id,
                &crate::model::TrackLink { tracker_id: holo_track::trackers::KOMGA, remote_id: 0, title: "Sousou no Frieren".into(), last_chapter_read: 4.0, total_chapters: 6, status: 2, tracking_url: "http://komga.local:25600/api/v1/series/0A1".into(), ..Default::default() },
            );
            st.open_manga_detail(m, &db);
            st.detail_loading = false;
            st.open_tracking_sheet(&db);
            if kind == ModalKind::TrackDetail {
                st.tracking_open_page(holo_track::trackers::ANILIST, &db);
            }
        }
        ModalKind::TrackSearch => {
            let mal = holo_track::trackers::MYANIMELIST;
            st.tracking.accounts.push(TrackerAccount { tracker: mal, name: "Holo Tester".into(), expired: false });
            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/m".into(), title: "Sousou no Frieren".into(), in_library: true, ..Default::default() }).unwrap();
            db.sync_chapters(m.id, &chapters(6, false), 100).unwrap();
            st.open_manga_detail(m, &db);
            st.detail_loading = false;
            st.open_tracking_sheet(&db);
            st.open_tracking_search(mal, &db);
            st.sample_search_answer(0);
        }
        _ => st.tracking.signing_in = Some(holo_track::trackers::ANILIST),
    }
    (db, st)
}

impl AppState {
    /// Scrolls the open panel's list to `frac` (0 = start, 1 = end) where it has one: the
    /// chapter and episode list, the player's panel. Other panels do not scroll.
    pub fn sample_scroll(&mut self, frac: f32) {
        if self.jump_open {
            self.jump_scroll = self.jump_max_scroll() * frac;
        } else if self.player.as_ref().is_some_and(|p| p.drawer_open) {
            let m = self.player_drawer_max_scroll();
            if let Some(p) = self.player.as_mut() {
                p.drawer_scroll = m * frac;
            }
        }
    }
}

impl AppState {
    /// The site's answer to the open search, made up: 0 six results (long titles, one already on
    /// the list), 1 nothing found, 2 a failure.
    pub fn sample_search_answer(&mut self, which: u8) {
        let Some((tracker, ticket)) = self.tracking.search.as_ref().map(|s| (s.tracker, s.ticket)) else { return };
        let titles = ["Sousou no Frieren", "Sousou no Frieren: Anime Official Guide Book", "Frieren at the Funeral", "Sousou no Frieren Gaiden: Beyond Journey's End Special", "Frieren", "Sousou no Frieren: Short Stories"];
        let results = match which {
            0 => Ok(titles
                .iter()
                .enumerate()
                .map(|(i, t)| holo_track::Found {
                    remote_id: 100 + i as i64,
                    title: (*t).into(),
                    cover_url: format!("https://img.example/{i}.jpg"),
                    kind_word: "Manga".into(),
                    year: Some(2020 + i as i32),
                    total: if i == 4 { 0 } else { 120 },
                    url: format!("https://myanimelist.net/manga/{}", 100 + i),
                    on_list: i == 0,
                    ..Default::default()
                })
                .collect()),
            1 => Ok(Vec::new()),
            _ => Err("the site did not answer".to_string()),
        };
        self.on_tracking_found(ticket, tracker, results);
    }

    /// An update waiting to be sent for the open title on `tracker`, made up for the pictures.
    pub fn sample_tracking_waiting(&mut self, db: &MangaDb, tracker: i32) {
        let Some(m) = self.detail_manga.clone() else { return };
        let w = holo_track::store::Wish {
            manga_id: m.id,
            tracker,
            media: if m.kind == 1 { holo_track::Media::Anime } else { holo_track::Media::Manga },
            field: holo_track::store::Field::Progress,
            value: 43.0,
            by_hand: false,
            title: m.title.clone(),
            not_before_ms: 0,
            first_read_ms: 0,
            tz_offset_ms: 0,
        };
        let _ = holo_track::store::put_wish(db.conn(), &w, 1);
        self.rebuild_tracking_sheet(db);
    }

    /// The open summary's rows replaced by made-up ones (more sites than this build lists), for
    /// the pictures of a long sheet.
    pub fn sample_tracking_rows(&mut self, rows: Vec<TrackingRow>) {
        if let Some(s) = self.tracking.sheet.as_mut() {
            let mut p = (*s.panel).clone();
            p.rows = rows;
            s.panel = std::rc::Rc::new(p);
        }
    }

    /// Puts away whatever the samples open (the page as it is behind a panel).
    pub fn close_modals_for_sample(&mut self) {
        self.close_jump_list();
        self.history_dialog = None;
        self.lan_qr = None;
        self.addons.asking_delete = None;
        self.addons.asking_source = None;
        self.torrentio_notice = false;
        self.reader_sheet_open = false;
        self.title_menu = None;
        self.choice_menu = None;
        self.cover_menu = None;
        self.lib_sheet_open = false;
        self.migrate_confirm = None;
        self.tracking.signing_in = None;
        self.tracking.sign_in_failed = None;
        self.tracking.question = None;
        self.tracking.sheet = None;
        self.tracking.search = None;
    }
}

/// The titles of the Link library sample: (name, best match, whether the match is sure).
const LIBRARY_SAMPLE: [(&str, &str, bool); 8] = [
    ("Sousou no Frieren", "Sousou No Frieren!", true),
    ("Berserk", "Berserk", true),
    ("Dungeon Meshi", "Dungeon Meshi: Delicious in Dungeon", false),
    ("Frieren at the Funeral", "Frieren", false),
    ("Kaiju No. 8", "Kaiju No. 8", true),
    ("Kimi no Todoke: From Me to You, the Complete Edition With Every Side Story", "Kimi ni Todoke: From Me to You", false),
    ("Obscure Title", "", false),
    ("Blue Period", "Blue Period", true),
];

/// A made-up Sync log or Link library, for the pictures and the measuring tests. `scene`: for
/// the log 0 is a mix of sent, failed, waiting and stuck lines (long titles), 1 is empty, 2 has
/// Komga updates waiting with the extension gone; for the
/// library 0 is choosing, 1 checking, 2 the review list, 3 choosing another result for a row,
/// 4 after linking.
pub fn tracking_page_scene(s: SampleSetup, screen: Screen, scene: u8) -> (MangaDb, AppState) {
    use holo_track::store::{self, Field, LogResult, LogRow, Wish};
    use holo_track::trackers::{ANILIST, MYANIMELIST};
    let (db, mut st) = base(s);
    if s.desktop {
        st.set_window_width(s.width);
    }
    st.tracking.usable = vec![ANILIST, MYANIMELIST];
    st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
    st.tracking.accounts.push(TrackerAccount { tracker: MYANIMELIST, name: "Holo Tester".into(), expired: false });
    st.screen = Screen::SettingsSub(SettingsSection::Tracking);
    let now = st.clock_ms as i64;
    if screen == Screen::TrackingLog {
        if scene == 0 {
            let m = db.upsert_manga(&MangaItem { source_id: 5, url: "/f".into(), title: "Sousou no Frieren".into(), in_library: true, ..Default::default() }).unwrap();
            let log = |at: i64, tracker: i32, title: &str, what: &str, result: LogResult, why: &str| {
                let _ = store::log(db.conn(), &LogRow { at_ms: now - at, tracker, title: title.into(), what: what.into(), result, why: why.into() });
            };
            log(3_600_000 * 30, MYANIMELIST, "Berserk", "status Completed", LogResult::Sent, "");
            log(3_600_000 * 6, ANILIST, "Sousou no Frieren: Beyond Journey's End, the Complete Collected Edition", "chapter 1200", LogResult::Sent, "");
            log(3_600_000 * 5, ANILIST, "Dungeon Meshi", "episode 14", LogResult::Skipped, "the list is already further");
            log(1_200_000, MYANIMELIST, "Kaiju No. 8", "score 8.5", LogResult::Failed, "no connection or the site had a problem");
            log(600_000, ANILIST, "Blue Period", "added to the list", LogResult::Sent, "");
            log(120_000, ANILIST, "Sousou no Frieren", "chapter 43", LogResult::Sent, "");
            let wish = |title: &str, tracker: i32, value: f64, at: i64| {
                let w = Wish { manga_id: m.id, tracker, media: holo_track::Media::Manga, field: Field::Progress, value, by_hand: false, title: title.into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
                let _ = store::put_wish(db.conn(), &w, at);
            };
            wish("Kaiju No. 8", MYANIMELIST, 44.0, now - 1_200_000);
            wish("Sousou no Frieren", ANILIST, 44.0, now - 30_000);
            wish("Dungeon Meshi", ANILIST, 9.0, now - 20 * 86_400_000);
            for (n, it) in store::queue_items(db.conn()).unwrap_or_default().into_iter().enumerate() {
                let at = if it.wish.title == "Dungeon Meshi" { now } else { now - 1_000 };
                let _ = store::failed(db.conn(), it.id, &holo_track::TrackError::Temporary("x".into()), at);
                let _ = n;
            }
        }
        if scene == 2 {
            // A Komga switch whose extension is gone: its updates wait and say why.
            let komga = holo_track::trackers::KOMGA;
            st.tracking.accounts.push(TrackerAccount { tracker: komga, name: String::new(), expired: false });
            let _ = store::log(db.conn(), &LogRow { at_ms: now - 3_600_000, tracker: ANILIST, title: "Sousou no Frieren".into(), what: "chapter 43".into(), result: LogResult::Sent, why: String::new() });
            for (n, (title, value)) in [("Berserk", 364.0), ("Vagabond: The Complete Collected Edition With Every Side Story", 327.0)].into_iter().enumerate() {
                let m = db.upsert_manga(&MangaItem { source_id: 42, url: format!("/api/v1/series/{n}"), title: title.into(), in_library: true, ..Default::default() }).unwrap();
                let w = Wish { manga_id: m.id, tracker: komga, media: holo_track::Media::Manga, field: Field::Progress, value, by_hand: false, title: title.into(), not_before_ms: 0, first_read_ms: 0, tz_offset_ms: 0 };
                let _ = store::put_wish(db.conn(), &w, now - 600_000);
                let _ = store::log(db.conn(), &LogRow { at_ms: now - 300_000 - n as i64 * 1_000, tracker: komga, title: title.into(), what: format!("chapter {value}"), result: LogResult::Failed, why: holo_track::error::EXTENSION_MISSING.into() });
            }
            for it in store::queue_items(db.conn()).unwrap_or_default() {
                let _ = store::failed(db.conn(), it.id, &holo_track::TrackError::Temporary(holo_track::error::EXTENSION_MISSING.into()), now);
            }
        }
        st.refresh_tracking_log(&db);
        st.push_screen(Screen::TrackingLog);
        st.cmds.clear();
        return (db, st);
    }
    let ids: Vec<i64> = LIBRARY_SAMPLE
        .iter()
        .map(|(t, _, _)| db.upsert_manga(&MangaItem { source_id: 5, url: format!("/l/{t}"), title: (*t).into(), in_library: true, ..Default::default() }).unwrap().id)
        .collect();
    let extra = if scene == 1 { 381 } else { 0 };
    for i in 0..extra {
        let _ = db.upsert_manga(&MangaItem { source_id: 5, url: format!("/x/{i}"), title: format!("Extra title {i}"), in_library: true, ..Default::default() });
    }
    st.open_tracking_link_library(&db);
    if scene >= 1 {
        st.tracking_page_press(PageAct::Find, &db);
        let upto = if scene == 1 { 5 } else { LIBRARY_SAMPLE.len() };
        for (i, (_, best, _)) in LIBRARY_SAMPLE.iter().enumerate().take(upto) {
            let results = if best.is_empty() {
                Vec::new()
            } else {
                vec![holo_track::Found { remote_id: 900 + i as i64, title: (*best).into(), cover_url: String::new(), kind_word: "Manga".into(), year: Some(2020), total: 120, url: String::new(), on_list: false, ..Default::default() }]
            };
            st.on_tracking_event(holo_track::Event::Matched { manga_id: ids[i], results }, &db);
        }
        if scene == 1 {
            if let Some(l) = st.tracking.library.as_mut() {
                l.checked = 120;
            }
        } else {
            st.on_tracking_event(holo_track::Event::MatchDone, &db);
        }
    }
    if scene == 3 {
        st.tracking_page_press(PageAct::Review(2), &db);
        let titles = ["Dungeon Meshi", "Dungeon Meshi: Delicious in Dungeon", "Dungeon Meshi Official Guide Book", "Dungeon Meshi Anthology: Tales of the Dungeon Gourmets", "Delicious in Dungeon Short Stories"];
        let ticket = st.tracking.search.as_ref().map_or(0, |s| s.ticket);
        let results = titles
            .iter()
            .enumerate()
            .map(|(i, t)| holo_track::Found { remote_id: 300 + i as i64, title: (*t).into(), cover_url: String::new(), kind_word: "Manga".into(), year: Some(2014 + i as i32), total: 97, url: String::new(), on_list: false, ..Default::default() })
            .collect();
        st.on_tracking_event(holo_track::Event::Found { ticket, tracker: ANILIST, results: Ok(results) }, &db);
    }
    if scene == 4 {
        st.tracking_page_press(PageAct::Link, &db);
        for (i, id) in ids.iter().enumerate() {
            if LIBRARY_SAMPLE[i].2 {
                let f = holo_track::Found { remote_id: 900 + i as i64, title: LIBRARY_SAMPLE[i].1.into(), ..Default::default() };
                st.on_tracking_event(holo_track::Event::Looked { manga_id: *id, tracker: ANILIST, found: f, entry: None }, &db);
            }
        }
    }
    st.cmds.clear();
    (db, st)
}

/// The page sample with its richest scene (the log with every kind of line, the library's review).
pub fn tracking_page_sample(s: SampleSetup, screen: Screen) -> (MangaDb, AppState) {
    tracking_page_scene(s, screen.clone(), if screen == Screen::TrackingLog { 0 } else { 2 })
}

impl AppState {
    /// Presses the first row that does `act` (the made-up pages go through the same taps).
    fn tracking_page_press(&mut self, act: PageAct, db: &MangaDb) {
        let Some(i) = self.tracking_page_rows().iter().position(|r| r.act == act) else { return };
        let Some(r) = self.tracking_page_row_rect(i) else { return };
        self.tracking_page_tap(r.x + r.w * 0.3, r.y + r.h * 0.5, db);
    }
}
