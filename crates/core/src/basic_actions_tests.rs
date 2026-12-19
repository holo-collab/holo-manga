//! The basic actions walk: for each everyday action a person must be able to do, this finds the
//! control on the page (or in a menu or sheet that controls on the page open), taps it the way a
//! finger does, and checks the app ends in the state the action promises. It runs in both looks,
//! on a phone and on a computer window. If a control has no way to be reached, the walk fails
//! (a missing Remove button once slipped through; this is the guard). Actions that have no way
//! at all today are listed in `known_gaps` as ignored tests with the reason.

use super::*;
use crate::addons::*;

const LAYOUTS: [(&str, Look, bool); 4] =
    [("Modern phone", Look::Modern, false), ("Classic phone", Look::Classic, false), ("Modern computer", Look::Modern, true), ("Classic computer", Look::Classic, true)];

const PKG: &str = "p.walk";

struct Walk {
    st: AppState,
    db: MangaDb,
    now: u64,
    tag: String,
}

fn walk(tag: &str, look: Look, desktop: bool) -> Walk {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(if desktop { 1.0 } else { 2.0 });
    st.desktop = desktop;
    st.width = if desktop { 1280.0 } else { 780.0 };
    st.height = if desktop { 820.0 } else { 1688.0 };
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.settings.reader_hint_seen = true;
    if desktop {
        st.set_window_width(st.width);
    }
    st.load_from_db(&db);
    st.settings.look = look;
    st.settings.setup_done = true;
    st.settings.new_look_note_seen = true;
    st.fit_frame();
    st.cmds.clear();
    Walk { st, db, now: 1_000, tag: tag.to_string() }
}

impl Walk {
    /// A finger on the middle of `r` (page positions), lifted again.
    fn tap(&mut self, r: Rect, what: &str) {
        assert!(r.w > 0.0 && r.h > 0.0, "{}: {what} has no place on the page", self.tag);
        let (x, y) = (self.st.frame_shift() + r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert!(x >= 0.0 && x <= self.st.width.max(self.st.window_w()) && y >= 0.0 && y <= self.st.height, "{}: {what} is off the screen at ({x}, {y})", self.tag);
        self.now += 5_000;
        self.st.on_touch(0, x, y, self.now, &self.db);
        self.st.on_touch(2, x, y, self.now + 40, &self.db);
    }

    fn cmds(&self, f: impl Fn(&AppCmd) -> bool) -> usize {
        self.st.cmds.iter().filter(|c| f(c)).count()
    }
}

/// The More list's row that opens `item` (the one-column page's row, or the list of the two-column computer page).
fn more_row_rect(st: &AppState, row: MoreRow, section: Option<SettingsSection>) -> Option<Rect> {
    if st.more_two_col() {
        let want = section.map_or(MoreItem::Page(row), MoreItem::Section);
        return st.more_list_rows().into_iter().find(|r| r.item == want).map(|r| r.rect);
    }
    let (y, h) = st.more_row_y(row);
    st.more_infos().iter().find(|i| i.row == row).map(|i| Rect::new(i.fx + 10.0, y, i.fw - 20.0, h))
}

// ---- extensions ----

fn ext(name: &str, pkg: &str, installed: i64, code: i64) -> RepoExtension {
    RepoExtension { name: name.into(), pkg: pkg.into(), code, version: "1.5".into(), installed_code: installed, lang: "en".into(), repo_base_url: "https://repo.example".into(), apk: "x.apk".into(), ..Default::default() }
}

fn extensions_page(w: &mut Walk, list: Vec<RepoExtension>) {
    w.st.repos = vec![ExtensionRepo { url: "https://repo.example/index.min.json".into(), ..Default::default() }];
    w.st.repo_extensions = list;
    w.st.ext_lang_filter = "ALL".into();
    w.st.screen = Screen::Main(MainTab::Browse);
    w.st.browse_subtab = BrowseSubTab::Extensions;
    w.st.fit_frame();
    w.st.cmds.clear();
}

/// (row, text button, more button) of `pkg`, in page positions.
fn ext_row(st: &AppState, pkg: &str) -> (Rect, Rect, Option<Rect>) {
    let filtered = st.filtered_repo_extensions();
    let counts = if st.glass_page() { AppState::ext_group_counts(&st.filtered_repo_extensions_counted()) } else { (0, 0) };
    let i = filtered.iter().position(|e| e.pkg == pkg).unwrap_or_else(|| panic!("{pkg} is not listed"));
    let (fx, fw) = st.ext_item_frame(i, counts);
    let row_top = st.ext_list_start() + st.ext_item_y(i, counts);
    let installed = filtered[i].installed_code > 0;
    let (main, more) = st.ext_row_buttons(fx, fw, row_top, installed);
    let lift = |r: Rect| Rect::new(r.x, r.y + st.ext_body_top(), r.w, r.h);
    (lift(Rect::new(fx, row_top, fw, st.ext_row_dp() * st.density)), lift(main), more.map(lift))
}

fn code_of(st: &AppState, pkg: &str) -> i64 {
    st.repo_extensions.iter().find(|e| e.pkg == pkg).unwrap().installed_code
}

#[test]
fn a_person_can_install_an_extension_from_its_row_and_the_row_then_reads_installed() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Walk Site", PKG, 0, 5)]);
        assert!(ext_row(&w.st, PKG).2.is_none(), "{tag}: a row that is not installed has only its Install button");
        let (_, main, _) = ext_row(&w.st, PKG);
        w.tap(main, "the Install button");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::InstallExtension { .. })), 1, "{tag}: Install asks the app to install");
        w.st.on_extension_installed(PKG, true, "5");
        assert_eq!(code_of(&w.st, PKG), 5, "{tag}: the row reads installed");
        assert!(ext_row(&w.st, PKG).2.is_some(), "{tag}: an installed row gets its three dots");
        assert_eq!(AppState::ext_row_subtitle(&w.st.repo_extensions[0], 0), "v1.5 · English");
    }
}

#[test]
fn a_person_can_update_an_extension_from_its_row_and_the_row_then_reads_the_new_version() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Walk Site", PKG, 3, 5)]);
        assert_eq!(w.st.extension_updates().len(), 1, "{tag}: an update is waiting");
        let (_, main, more) = ext_row(&w.st, PKG);
        assert!(more.is_some(), "{tag}");
        w.tap(main, "the Update button");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::InstallExtension { .. })), 1, "{tag}: Update asks the app to install the new file");
        w.st.on_extension_installed(PKG, true, "5");
        assert_eq!(code_of(&w.st, PKG), 5, "{tag}");
        assert!(w.st.extension_updates().is_empty(), "{tag}: no update is offered after it");
        assert_eq!(AppState::ext_row_subtitle(&w.st.repo_extensions[0], 0), "v1.5 · English", "{tag}: one version, the new one");
    }
}

#[test]
fn a_person_can_remove_an_extension_through_the_dots_menu_and_its_alert_and_the_row_goes_back_to_install() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Walk Site", PKG, 5, 5)]);
        let (_, _, more) = ext_row(&w.st, PKG);
        w.tap(more.unwrap_or_else(|| panic!("{tag}: an installed row has no three dots")), "the three dots");
        let menu = w.st.cover_menu.clone().unwrap_or_else(|| panic!("{tag}: the three dots open no menu"));
        let (at, _) = *menu.layout.items.last().unwrap();
        assert_eq!(menu.entries.last().unwrap().label, "Remove", "{tag}");
        w.tap(at, "Remove in the menu");
        let dialog = w.st.history_dialog.clone().unwrap_or_else(|| panic!("{tag}: Remove asks nothing"));
        assert_eq!(dialog.go, "Remove");
        let (_, [_, go]) = w.st.history_dialog_rects().unwrap();
        w.tap(go, "Remove in the alert");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::RemoveExtension { .. })), 1, "{tag}");
        w.st.on_extension_removed(PKG, true, "");
        assert_eq!(code_of(&w.st, PKG), 0, "{tag}: the row is back to Install");
        assert!(ext_row(&w.st, PKG).2.is_none(), "{tag}: and has no dots");
    }
}

// ---- extension repositories ----

#[test]
fn a_person_can_add_an_extension_repository_and_remove_it_again() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![]);
        w.st.repos.clear();
        // Browse > Extensions > with no list the empty page's Add a list button opens the lists page.
        let b = w.st.extensions_empty_page().expect("no list: the empty page").layout.open;
        w.tap(b, "Add a list");
        assert_eq!(w.st.screen, Screen::Extensions, "{tag}: the button opens the lists page");
        w.st.fit_frame();
        w.st.cmds.clear();
        // Both Modern and Classic place the Add repo (+) button in the header.
        let add = if w.st.modern() {
            w.st.header_rects().boxes[0]
        } else {
            let d = w.st.density;
            Rect::new(w.st.width - 60.0 * d, w.st.header_bottom() - 30.0 * d, 40.0 * d, 20.0 * d)
        };
        w.tap(add, "the add-a-list control");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_ADD_REPO, .. })), 1, "{tag}: it asks for the list's address");
        w.st.on_prompt_result(PROMPT_ADD_REPO, "https://lists.example/index.min.json".into(), &w.db);
        assert_eq!(w.st.repos.len(), 1, "{tag}: the list is added");
        // Edit: asks for the new address initialized to the current one and saves it.
        w.st.cmds.clear();
        w.tap(w.st.repo_edit_rect(0), "the list's Edit button");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_EDIT_REPO, initial, .. } if initial == "https://lists.example/index.min.json")), 1, "{tag}: it asks for the edited address");
        w.st.on_prompt_result(PROMPT_EDIT_REPO, "https://edited.example/index.min.json".into(), &w.db);
        assert_eq!(w.st.repos[0].url, "https://edited.example/index.min.json", "{tag}: the list is updated");
        // Remove: the first tap asks, the second removes.
        w.tap(w.st.repo_remove_rect(0), "the list's Remove button");
        assert_eq!(w.st.repos.len(), 1, "{tag}: the first tap only asks");
        w.tap(w.st.repo_remove_rect(0), "the list's Remove button, again");
        assert!(w.st.repos.is_empty() && w.db.list_repos().unwrap().is_empty(), "{tag}: the list is gone");
    }
}

// ---- titles, chapters, downloads ----

fn title_page(w: &mut Walk, in_library: bool) {
    w.st.sources = vec![SourceInfo { id: 5, name: "Walk Site".into(), lang: "en".into(), pkg_name: PKG.into(), ..Default::default() }];
    let m = w.db.upsert_manga(&MangaItem { source_id: 5, url: "/walk".into(), title: "Walk Title".into(), in_library, ..Default::default() }).unwrap();
    let chs: Vec<ChapterItem> = (1..=3).rev().map(|n| ChapterItem { url: format!("/walk/{n}"), name: format!("Chapter {n}"), chapter_number: n as f32, ..Default::default() }).collect();
    w.db.sync_chapters(m.id, &chs, 100).unwrap();
    w.st.open_manga_detail(m, &w.db);
    w.st.detail_loading = false;
    w.st.fit_frame();
    w.st.cmds.clear();
}

#[test]
fn a_person_can_add_a_title_to_the_library_and_remove_it_again_from_its_page() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        title_page(&mut w, false);
        assert!(!w.st.title_library_on(), "{tag}");
        w.tap(w.st.title_flow().library, "the library button");
        assert!(w.st.title_library_on() && w.st.library.iter().any(|m| m.title == "Walk Title"), "{tag}: the title is in the library");
        w.tap(w.st.title_flow().library, "the library button, again");
        assert!(!w.st.title_library_on() && !w.st.library.iter().any(|m| m.title == "Walk Title"), "{tag}: the title is out again");
    }
}

fn chapter(w: &Walk, name: &str) -> ChapterItem {
    w.db.list_chapters(w.st.detail_manga.as_ref().unwrap().id).unwrap().into_iter().find(|c| c.name == name).unwrap()
}

#[test]
fn a_person_can_mark_a_chapter_read_and_unread_by_picking_it_from_the_download_sheet() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        title_page(&mut w, true);
        // The Download button opens a sheet whose last line is Pick: that starts picking without a hold.
        w.tap(w.st.title_flow().download, "the Download button");
        let sheet = w.st.dl_sheet().unwrap_or_else(|| panic!("{tag}: the Download button opens no sheet"));
        let rows = w.st.dl_rows();
        let pick = rows.iter().position(|r| r.choice == DlChoice::Pick).unwrap_or_else(|| panic!("{tag}: the sheet has no Pick line"));
        w.tap(sheet.rows[pick], "Pick in the sheet");
        assert!(w.st.selecting_chapters(), "{tag}: picking starts");
        let row = w.st.title_row_rect(0).expect("the first chapter is on screen");
        w.tap(row, "a chapter row");
        assert_eq!(w.st.selected_count(), 1, "{tag}: the chapter is ticked");
        let bar = w.st.selection_bar();
        let (at, _) = *bar.iter().find(|(_, a)| *a == SelAction::MarkRead).unwrap_or_else(|| panic!("{tag}: no Mark read control: {bar:?}"));
        w.tap(at, "Mark read");
        assert!(chapter(&w, "Chapter 3").read, "{tag}: the chapter is read");
        // And back: pick it again and Mark unread.
        w.tap(w.st.title_flow().download, "the Download button");
        let sheet = w.st.dl_sheet().unwrap();
        w.tap(sheet.rows[pick], "Pick in the sheet");
        w.tap(w.st.title_row_rect(0).unwrap(), "a chapter row");
        let bar = w.st.selection_bar();
        let (at, _) = *bar.iter().find(|(_, a)| *a == SelAction::MarkUnread).unwrap_or_else(|| panic!("{tag}: no Mark unread control: {bar:?}"));
        w.tap(at, "Mark unread");
        assert!(!chapter(&w, "Chapter 3").read, "{tag}: the chapter is unread again");
    }
}

#[test]
fn a_person_can_download_a_chapter_from_its_row_and_delete_the_download_again() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        title_page(&mut w, true);
        let id = chapter(&w, "Chapter 3").id;
        let end = |w: &Walk| w.st.title_row_geom(0).and_then(|g| g.end).unwrap_or_else(|| panic!("{}: the row has no download button", w.tag));
        w.tap(end(&w), "the row's download button");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::DownloadChapter { .. })), 1, "{tag}: the download starts");
        w.st.on_chapter_download_done(id, "/files/walk/3".into(), None, &w.db);
        assert!(!chapter(&w, "Chapter 3").downloaded_path.is_empty(), "{tag}: it is downloaded");
        w.st.detail_chapters = w.db.list_chapters(w.st.detail_manga.as_ref().unwrap().id).unwrap();
        w.st.cmds.clear();
        // The same button now deletes it: the tap asks, the alert's red button deletes.
        w.tap(end(&w), "the row's tick");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })), 0, "{tag}: the tap only asks");
        let dialog = w.st.history_dialog.clone().unwrap_or_else(|| panic!("{tag}: the tick asks nothing"));
        assert_eq!(dialog.go, "Delete", "{tag}");
        let (_, [_, go]) = w.st.history_dialog_rects().unwrap();
        w.tap(go, "Delete in the alert");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::DeleteDownloadedChapter { .. })), 1, "{tag}: the second deletes");
        assert!(chapter(&w, "Chapter 3").downloaded_path.is_empty(), "{tag}: no download is left");
    }
}

// ---- add-ons ----

fn addon_button(w: &Walk, b: AddonButton) -> Rect {
    let row = w.st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).unwrap_or_else(|| panic!("{}: no Torrentio card", w.tag));
    row.buttons.iter().find(|(_, x)| *x == b).map(|(r, _)| *r).unwrap_or_else(|| panic!("{}: the card has no {b:?} button: {:?}", w.tag, row.buttons))
}

#[test]
fn a_person_can_download_update_and_delete_an_add_on_from_the_add_ons_page() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        w.st.screen = Screen::Main(MainTab::More);
        w.st.fit_frame();
        // More > Add-ons.
        let row = more_row_rect(&w.st, MoreRow::Addons, None).unwrap_or_else(|| panic!("{tag}: no Add-ons row on More"));
        w.tap(row, "the Add-ons row");
        assert_eq!(w.st.screen, Screen::Addons, "{tag}: the row opens the page");
        w.st.cmds.clear();
        // Download.
        w.tap(addon_button(&w, AddonButton::Download), "Download");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::GetTorrentio { .. })), 1, "{tag}");
        w.st.on_addon_done(Addon::Torrentio);
        w.st.on_addon_disk(Addon::Torrentio, 11_698_568);
        assert!(matches!(w.st.addon_state(Addon::Torrentio), AddonState::Ready { .. }), "{tag}: ready");
        // Update.
        w.st.on_torrentio_update_checked(r#"{"update":"0.2.0"}"#);
        w.st.cmds.clear();
        w.tap(addon_button(&w, AddonButton::Update), "Update");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::UpdateTorrentio { .. })), 1, "{tag}");
        w.st.on_torrentio_updated("");
        assert_eq!(w.st.addon_state_line(Addon::Torrentio).0, "Ready", "{tag}: ready again with no offer");
        // Delete, through its question.
        w.st.cmds.clear();
        // Delete is behind the card's three dots.
        let dots = w.st.addon_rows().into_iter().find(|r| r.addon == Addon::Torrentio).and_then(|r| r.more).unwrap_or_else(|| panic!("{tag}: the card has no three dots"));
        w.tap(dots, "the card's three dots");
        let (item, _) = w.st.cover_menu_layout().unwrap_or_else(|| panic!("{tag}: the dots opened no menu")).items[0];
        w.tap(item, "Delete in the menu");
        let (_, [_, go]) = w.st.addon_dialog_rects().unwrap_or_else(|| panic!("{tag}: Delete asks nothing"));
        w.tap(go, "Delete in the question");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::DeleteAddon(Addon::Torrentio))), 1, "{tag}");
        w.st.on_addon_deleted(Addon::Torrentio);
        assert_eq!(w.st.addon_state(Addon::Torrentio), AddonState::Missing, "{tag}: gone");
        assert!(w.st.addon_state_line(Addon::Torrentio).0.starts_with("Not downloaded"), "{tag}");
    }
}

// ---- backup and restore ----

#[test]
fn a_person_can_reach_create_backup_and_restore_backup_in_settings() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        // More > Settings > Data and storage; the file work itself belongs to the system pickers.
        w.st.screen = Screen::Main(MainTab::More);
        w.st.fit_frame();
        if w.st.more_two_col() {
            // One page: the list on the left has Data and storage as a row.
            let mut row = more_row_rect(&w.st, MoreRow::Settings, Some(SettingsSection::DataStorage)).unwrap_or_else(|| panic!("{tag}: no Data and storage in the list"));
            if row.y + row.h > w.st.height {
                // The list scrolls: bring the row up the way a finger would.
                w.st.settings_list_scroll += row.y + row.h - w.st.height + 20.0 * w.st.density;
                row = more_row_rect(&w.st, MoreRow::Settings, Some(SettingsSection::DataStorage)).unwrap();
            }
            w.tap(row, "the Data and storage row");
        } else {
            let row = more_row_rect(&w.st, MoreRow::Settings, None).unwrap_or_else(|| panic!("{tag}: no Settings row"));
            w.tap(row, "the Settings row");
            assert_eq!(w.st.screen, Screen::Settings, "{tag}");
            let i = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::DataStorage).unwrap_or_else(|| panic!("{tag}: no Data and storage on the hub"));
            let top = w.st.header_bottom() + w.st.hub_row_top(i) - w.st.scroll_y;
            w.tap(Rect::new(0.0, top, w.st.width, w.st.hub_row_h(i)), "the Data and storage row");
        }
        assert_eq!(w.st.screen, Screen::SettingsSub(SettingsSection::DataStorage), "{tag}");
        w.st.cmds.clear();
        let idx = |r: DataRow| DataRow::ALL.iter().position(|x| *x == r).unwrap();
        // A page this long scrolls: bring the row into view the way a finger would.
        let row_in_view = |w: &mut Walk, r: DataRow| -> Rect {
            let rect = w.st.settings_row_rect(SettingsSection::DataStorage, idx(r));
            if rect.y + rect.h > w.st.height - 20.0 * w.st.density || rect.y < w.st.header_bottom() {
                w.st.scroll_y = (w.st.scroll_y + rect.y - w.st.header_bottom() - 20.0 * w.st.density).max(0.0);
            }
            w.st.settings_row_rect(SettingsSection::DataStorage, idx(r))
        };
        let r = row_in_view(&mut w, DataRow::CreateBackup);
        w.tap(r, "Create backup");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::PickBackupToCreate { is_private: false })), 1, "{tag}: Create backup opens the file picker");
        let r = row_in_view(&mut w, DataRow::RestoreBackup);
        w.tap(r, "Restore backup");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::PickBackupToRestore { .. })), 1, "{tag}: Restore backup opens the file picker");
    }
}

// ---- tracking (only while signed in) ----

mod tracking_walks {
    use super::*;
    use crate::model::TrackLink;
    use holo_track::store;
    use holo_track::trackers::ANILIST;
    use holo_track::{Event, Found, Job, Status};

    /// A title page of a signed-in person, linked to AniList when `linked`.
    fn signed_in_title(w: &mut Walk, linked: bool) -> i64 {
        title_page(w, true);
        w.st.tracking.usable = vec![ANILIST];
        w.st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
        let id = w.st.detail_manga.as_ref().unwrap().id;
        if linked {
            let l = TrackLink { tracker_id: ANILIST, remote_id: 1001, title: "Sousou no Frieren".into(), last_chapter_read: 2.0, total_chapters: 120, status: 1, tracking_url: "https://anilist.co/manga/1001".into(), ..Default::default() };
            store::save_link(w.db.conn(), id, &l).unwrap();
        }
        id
    }

    /// More > Tracking, tapped the way a finger does.
    fn open_sheet(w: &mut Walk) {
        let button = w.st.title_tracking_button().unwrap_or_else(|| panic!("{}: no Tracking button", w.tag));
        w.tap(button, "the Tracking button");
        assert!(matches!(w.st.modal_shape().map(|s| s.0), Some(ModalKind::TrackSheet | ModalKind::TrackDetail)), "{}: the row opens the sheet", w.tag);
    }

    fn tap_named(w: &mut Walk, name: &str) {
        let i = w.st.tracking_panel().unwrap().rows.iter().position(|r| r.name == name).unwrap_or_else(|| panic!("{}: no row {name}", w.tag));
        let r = w.st.tracking_row_rect(i).unwrap();
        w.tap(r, name);
    }

    fn value(w: &Walk, name: &str) -> String {
        w.st.tracking_panel().unwrap().rows.iter().find(|r| r.name == name).map(|r| r.sub.clone()).unwrap_or_default()
    }

    fn found(i: i64) -> Found {
        Found { remote_id: 2000 + i, title: format!("Sousou no Frieren {i}"), cover_url: String::new(), kind_word: "Manga".into(), year: Some(2020), total: 120, url: String::new(), on_list: false, ..Default::default() }
    }

    fn jobs(w: &mut Walk) -> Vec<Job> {
        w.st.take_cmds().into_iter().filter_map(|c| if let AppCmd::Tracking(j) = c { Some(j) } else { None }).collect()
    }

    #[test]
    fn a_signed_in_person_can_link_a_title_through_search() {
        for (tag, look, desktop) in LAYOUTS {
            let mut w = walk(tag, look, desktop);
            let id = signed_in_title(&mut w, false);
            open_sheet(&mut w);
            tap_named(&mut w, "AniList");
            assert_eq!(w.st.modal_shape().map(|s| s.0), Some(ModalKind::TrackSearch), "{tag}: Link opens the search");
            let ticket = jobs(&mut w).into_iter().find_map(|j| if let Job::Search { ticket, .. } = j { Some(ticket) } else { None }).unwrap_or_else(|| panic!("{tag}: the search asked nothing"));
            w.st.on_tracking_event(Event::Found { ticket, tracker: ANILIST, results: Ok(vec![found(1), found(2)]) }, &w.db);
            // The first result row is the one after the search line.
            let i = w.st.tracking_panel().unwrap().rows.iter().position(|r| r.name == "Sousou no Frieren 2").unwrap_or_else(|| panic!("{tag}: the result is not listed"));
            let r = w.st.tracking_row_rect(i).unwrap();
            w.tap(r, "a result");
            let look_job = jobs(&mut w).into_iter().find_map(|j| if let Job::Look { manga_id, found, .. } = j { Some((manga_id, found.remote_id)) } else { None });
            assert_eq!(look_job, Some((id, 2002)), "{tag}: tapping a result asks the site about it");
            w.st.on_tracking_event(Event::Looked { manga_id: id, tracker: ANILIST, found: found(2), entry: None }, &w.db);
            assert_eq!(store::get_link(w.db.conn(), id, ANILIST).unwrap().map(|l| l.remote_id), Some(2002), "{tag}: the link is saved");
            assert_eq!(w.st.modal_shape().map(|s| s.0), Some(ModalKind::TrackDetail), "{tag}: back on the sheet, on the new link's page");
            assert_eq!(value(&w, "Status").is_empty(), false, "{tag}: the sheet shows the linked entry");
        }
    }

    #[test]
    fn linking_a_part_read_title_brings_the_site_up_to_what_was_read() {
        for (tag, look, desktop) in LAYOUTS {
            let mut w = walk(tag, look, desktop);
            let id = signed_in_title(&mut w, false);
            let ids: Vec<i64> = w.db.list_chapters(id).unwrap().into_iter().map(|c| c.id).collect();
            w.db.set_chapters_read(&ids, true).unwrap();
            open_sheet(&mut w);
            tap_named(&mut w, "AniList");
            let ticket = jobs(&mut w).into_iter().find_map(|j| if let Job::Search { ticket, .. } = j { Some(ticket) } else { None }).unwrap_or_else(|| panic!("{tag}: no search"));
            w.st.on_tracking_event(Event::Found { ticket, tracker: ANILIST, results: Ok(vec![found(1)]) }, &w.db);
            let i = w.st.tracking_panel().unwrap().rows.iter().position(|r| r.name == "Sousou no Frieren 1").unwrap();
            let r = w.st.tracking_row_rect(i).unwrap();
            w.tap(r, "a result");
            // The site has the title at chapter 1 and Plan to read.
            let entry = holo_track::ListEntry { entry_id: 5, progress: 1, total: 120, status: Some(Status::Planned), ..Default::default() };
            w.st.on_tracking_event(Event::Looked { manga_id: id, tracker: ANILIST, found: found(1), entry: Some(entry.clone()) }, &w.db);
            assert_eq!(value(&w, "Chapters"), "3 / 120", "{tag}: the sheet shows what waits");
            assert_eq!(value(&w, "Status"), "Reading", "{tag}: and the status that follows");
            // What the worker would send for what is waiting: the site ends at the local progress.
            let waiting: Vec<_> = store::queue_items(w.db.conn()).unwrap().into_iter().map(|i| i.wish).collect();
            let link = store::get_link(w.db.conn(), id, ANILIST).unwrap().unwrap();
            match holo_track::queue::plan(&waiting, &link, Some(&entry), 1_700_000_000_000) {
                holo_track::queue::Plan::Send(out) => assert_eq!((out.progress, out.status), (Some(3), Some(Status::Reading)), "{tag}"),
                other => panic!("{tag}: {other:?}"),
            }
            // Reading on afterwards raises it again: chapter 4 turns up and is read.
            let more = ChapterItem { url: "/walk/4".into(), name: "Vol.2 Ch.4".into(), chapter_number: -1.0, ..Default::default() };
            let mut all = w.db.list_chapters(id).unwrap();
            all.insert(0, more.clone());
            w.db.sync_chapters(id, &all, 200).unwrap();
            let m = w.st.detail_manga.clone().unwrap();
            let ch = w.db.list_chapters(id).unwrap().into_iter().find(|c| c.url == "/walk/4").unwrap();
            w.st.tracking_read(&m, AppState::tracking_number(&ch), &w.db);
            let top = store::queue_items(w.db.conn()).unwrap().into_iter().map(|i| i.wish).filter(|x| x.field == store::Field::Progress).map(|x| x.value).fold(0.0, f64::max);
            assert_eq!(top, 4.0, "{tag}: reading a name-numbered chapter raises the site");
        }
    }

    #[test]
    fn a_signed_in_person_can_change_the_status_from_the_sheet() {
        for (tag, look, desktop) in LAYOUTS {
            let mut w = walk(tag, look, desktop);
            let id = signed_in_title(&mut w, true);
            open_sheet(&mut w);
            let before = value(&w, "Status");
            tap_named(&mut w, "Status");
            let (labels, _) = w.st.choice_options(w.st.choice_menu.unwrap_or_else(|| panic!("{tag}: Status opens no list")).0);
            let want = labels.iter().position(|l| *l != before && l == "Completed").unwrap_or_else(|| panic!("{tag}: no Completed in {labels:?}"));
            let r = w.st.choice_rows()[want].0;
            w.tap(r, "Completed");
            assert_eq!(value(&w, "Status"), "Completed", "{tag}: the sheet shows the new status");
            let wishes: Vec<_> = store::queue_items(w.db.conn()).unwrap().into_iter().filter(|i| i.wish.manga_id == id).collect();
            assert!(wishes.iter().any(|i| i.wish.field == store::Field::Status && i.wish.by_hand), "{tag}: the change waits in the queue: {wishes:?}");
            let _ = Status::Completed;
        }
    }

    #[test]
    fn a_signed_in_person_can_remove_a_link_through_the_dots_menu_and_its_alert() {
        for (tag, look, desktop) in LAYOUTS {
            let mut w = walk(tag, look, desktop);
            let id = signed_in_title(&mut w, true);
            open_sheet(&mut w);
            let dots = w.st.tracking_dots_rect().unwrap_or_else(|| panic!("{tag}: the block has no three dots"));
            w.tap(dots, "the three dots");
            let (labels, _) = w.st.choice_options(w.st.choice_menu.unwrap_or_else(|| panic!("{tag}: the dots open no menu")).0);
            let i = labels.iter().position(|l| l == "Remove").unwrap_or_else(|| panic!("{tag}: no Remove in {labels:?}"));
            let r = w.st.choice_rows()[i].0;
            w.tap(r, "Remove in the menu");
            let a = w.st.tracking_alert().unwrap_or_else(|| panic!("{tag}: Remove asks nothing"));
            assert_eq!(a.go, "Remove", "{tag}");
            let (_, [_, go]) = w.st.tracking_alert_rects().unwrap();
            w.tap(go, "Remove in the alert");
            assert!(store::get_link(w.db.conn(), id, ANILIST).unwrap().is_none(), "{tag}: the link is gone");
            assert_eq!(w.st.tracking_panel().unwrap().rows[0].end, TrackEnd::Button("Link"), "{tag}: the sheet offers Link again");
        }
    }

    #[test]
    fn a_signed_in_person_can_sign_out_from_settings() {
        for (tag, look, desktop) in LAYOUTS {
            let mut w = walk(tag, look, desktop);
            w.st.tracking.usable = vec![ANILIST];
            w.st.tracking.accounts.push(TrackerAccount { tracker: ANILIST, name: "Holo Tester".into(), expired: false });
            w.st.screen = Screen::Main(MainTab::More);
            w.st.fit_frame();
            if w.st.more_two_col() {
                let mut row = more_row_rect(&w.st, MoreRow::Settings, Some(SettingsSection::Tracking)).unwrap_or_else(|| panic!("{tag}: no Tracking in the list"));
                if row.y + row.h > w.st.height {
                    w.st.settings_list_scroll += row.y + row.h - w.st.height + 20.0 * w.st.density;
                    row = more_row_rect(&w.st, MoreRow::Settings, Some(SettingsSection::Tracking)).unwrap();
                }
                w.tap(row, "the Tracking row");
            } else {
                let row = more_row_rect(&w.st, MoreRow::Settings, None).unwrap_or_else(|| panic!("{tag}: no Settings row"));
                w.tap(row, "the Settings row");
                let i = SettingsSection::HUB.iter().position(|s| *s == SettingsSection::Tracking).unwrap();
                let top = w.st.header_bottom() + w.st.hub_row_top(i) - w.st.scroll_y;
                w.tap(Rect::new(0.0, top, w.st.width, w.st.hub_row_h(i)), "the Tracking row");
            }
            assert_eq!(w.st.screen, Screen::SettingsSub(SettingsSection::Tracking), "{tag}");
            w.st.cmds.clear();
            let rect = w.st.settings_row_rect(SettingsSection::Tracking, 0);
            w.tap(rect, "the AniList row");
            let a = w.st.tracking_alert().unwrap_or_else(|| panic!("{tag}: Sign out asks nothing"));
            assert_eq!(a.go, "Sign out", "{tag}");
            let (_, [_, go]) = w.st.tracking_alert_rects().unwrap();
            w.tap(go, "Sign out in the alert");
            assert!(matches!(jobs(&mut w).as_slice(), [Job::SignOut { tracker: 2 }]), "{tag}: the worker is asked to sign out");
        }
    }
}

// ---- the others stay as they are ----

/// A row's place in window positions.
fn window_rect(st: &AppState, r: Rect) -> Rect {
    Rect::new(r.x + st.frame_shift(), r.y, r.w, r.h)
}

#[test]
fn installing_or_removing_one_extension_leaves_the_others_reading_installed() {
    let versions = |pairs: &[(&str, i64)]| -> std::collections::HashMap<String, i64> { pairs.iter().map(|(p, c)| (p.to_string(), *c)).collect() };
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Alpha", "p.alpha", 3, 3), ext("Beta", "p.beta", 4, 4), ext("Gamma", PKG, 0, 5)]);
        w.st.on_installed_versions(versions(&[("p.alpha", 3), ("p.beta", 4)]));
        // Install Gamma: the app answers with what is really installed, all three.
        let (_, main, _) = ext_row(&w.st, PKG);
        w.tap(main, "the Install button");
        w.st.on_extension_installed(PKG, true, "5");
        w.st.on_installed_versions(versions(&[("p.alpha", 3), ("p.beta", 4), (PKG, 5)]));
        assert_eq!((code_of(&w.st, "p.alpha"), code_of(&w.st, "p.beta"), code_of(&w.st, PKG)), (3, 4, 5), "{tag}: installing one leaves the others installed, at their versions");
        assert_eq!(w.st.ext_chip_label("INST"), "Installed (3)", "{tag}");
        // Remove Beta.
        w.st.on_extension_removed("p.beta", true, "");
        w.st.on_installed_versions(versions(&[("p.alpha", 3), (PKG, 5)]));
        assert_eq!((code_of(&w.st, "p.alpha"), code_of(&w.st, "p.beta"), code_of(&w.st, PKG)), (3, 0, 5), "{tag}: removing one leaves the others installed");
        assert_eq!(w.st.ext_chip_label("INST"), "Installed (2)", "{tag}");
    }
}

#[test]
fn the_hover_light_never_stays_where_a_row_used_to_be() {
    for (tag, look, desktop) in LAYOUTS.into_iter().filter(|l| l.2) {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Alpha", "p.alpha", 3, 3), ext("Beta", "p.beta", 4, 4), ext("Gamma", PKG, 0, 5)]);
        let (row, _, _) = ext_row(&w.st, "p.beta");
        let row = window_rect(&w.st, row);
        assert!(w.st.on_pointer_hover(row.x + 20.0, row.y + row.h * 0.5, 10), "{tag}: the pointer is on Beta's row");
        let lit = w.st.hover.expect("lit").0.rect;
        w.st.on_extension_removed("p.beta", true, "");
        w.st.fit_frame();
        w.st.drop_stale_hover();
        if let Some((s, _)) = w.st.hover {
            let c = (s.rect.x + s.rect.w * 0.5, s.rect.y + s.rect.h * 0.5);
            assert_eq!(w.st.hover_spot_at(c.0, c.1).map(|n| n.rect), Some(s.rect), "{tag}: a light is drawn at {:?} where the page has no spot any more (it was {lit:?})", s.rect);
        }
    }
}

#[test]
fn an_updates_row_that_appears_late_does_not_take_a_tap_meant_for_the_row_it_pushed_down() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Alpha", "p.alpha", 3, 3), ext("Beta", "p.beta", 4, 4)]);
        // The update check finishes after the page is up: Alpha has a newer version.
        w.st.merge_repo_extensions(vec![ext("Alpha", "p.alpha", 3, 9)]);
        w.st.fit_frame();
        w.st.cmds.clear();
        let (_, top, _) = w.st.ext_top_rows().into_iter().find(|r| r.2 == ExtRow::Updates).map(|r| (r.0, r.1, r.2)).expect("the updates row is there");
        let banner = Rect::new(w.st.content_left(), w.st.ext_body_top() + top, w.st.content_width(), 10.0);
        // The pointer was on a row's button; the row moved down and the updates row is under it.
        w.tap(Rect::new(banner.x + banner.w - 40.0, banner.y - 5.0, 20.0, 20.0), "where the Update all button now is");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::InstallExtension { .. })), 0, "{tag}: a tap just after the row appeared is not taken for Update all");
        // A moment later it works.
        w.st.ext_banner_since = None;
        w.tap(Rect::new(banner.x + banner.w - 40.0, banner.y - 5.0, 20.0, 20.0), "Update all");
        assert_eq!(w.cmds(|c| matches!(c, AppCmd::InstallExtension { .. })), 1, "{tag}: Update all works once things have settled");
    }
}

#[test]
fn a_first_install_says_installed_even_when_the_app_already_knows_the_file_is_there() {
    for (tag, look, desktop) in LAYOUTS {
        let mut w = walk(tag, look, desktop);
        extensions_page(&mut w, vec![ext("Walk Site", PKG, 0, 5)]);
        let (_, main, _) = ext_row(&w.st, PKG);
        w.tap(main, "the Install button");
        // The helper's list of what is installed can arrive before the answer to Install.
        w.st.on_installed_versions([(PKG.to_string(), 5)].into_iter().collect());
        w.st.on_extension_installed(PKG, true, "5");
        assert_eq!(w.st.toast_msg, "Walk Site installed", "{tag}");
    }
}

#[test]
fn text_from_an_extension_is_plain_by_the_time_the_app_holds_it() {
    let mut w = walk("Modern computer", Look::Modern, true);
    let mut m = MangaItem { source_id: 9, url: "/m".into(), title: "Tom &amp; Jerry".into(), description: "It&#x2019;s &quot;fine&quot; & more".into(), ..Default::default() };
    w.st.on_manga_details_loaded(MangaItem { ..m.clone() }, None, &w.db);
    m.decode_site_text();
    assert_eq!((m.title.as_str(), m.description.as_str()), ("Tom & Jerry", "It\u{2019}s \"fine\" & more"));
    let mut c = ChapterItem { name: "Ch &#39;1&#39;".into(), scanlator: "A &amp; B".into(), ..Default::default() };
    c.decode_site_text();
    assert_eq!((c.name.as_str(), c.scanlator.as_str()), ("Ch '1'", "A & B"));
}

#[test]
fn an_update_row_shows_the_installed_version_read_from_the_file_next_to_the_new_one() {
    let mut e = ext("Walk Site", PKG, 4, 9);
    e.version = "2.0 beta".into();
    e.installed_version = "1.9".into();
    assert_eq!(AppState::ext_row_subtitle(&e, 0), "v1.9 → v2.0 beta · English");
}
