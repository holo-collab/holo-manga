//! More > Add-ons: every extra download this device can use, one row each, with its size,
//! how far a download is, and the buttons for its state. Also the rule for features that
//! need an add-on: greyed until it is here, and a click on them opens this page.

use super::glass_parts as gp;
use super::*;
use crate::addons::*;

/// A row (a card) is this high, dp: the name, then the state words and the buttons on one line;
/// rows are 12 apart.
pub const ADDON_ROW_DP: f32 = 94.0;
const ADDON_GAP_DP: f32 = 12.0;
const ADDON_SIDE_DP: f32 = 16.0;
const BUTTON_H_DP: f32 = 36.0;
const BUTTON_W_DP: f32 = 108.0;
/// Two buttons on one row stand this far apart.
const ADDON_BTN_GAP_DP: f32 = 8.0;
/// A capsule button (18 dp radius) in the card's corner is concentric with the 26 dp curve at 8 dp.
const CORNER_G_BUTTON_DP: f32 = 8.0;
/// The status words stand at least this far from the button beside them.
const ADDON_STATUS_GAP_DP: f32 = 12.0;
/// Where the bottom band (status words and buttons) starts inside a row, dp from the card's top.
const ADDON_BAND_TOP_DP: f32 = ADDON_ROW_DP - CORNER_G_BUTTON_DP - BUTTON_H_DP;
/// Where the status words' line starts, dp from the card's top, on every card: the line a button
/// beside it is centred on. A card whose buttons stand under the words keeps the words here too,
/// so the gap under the name is the same on every card.
const ADDON_STATUS_TOP_DP: f32 = ADDON_BAND_TOP_DP + (BUTTON_H_DP - gp::ROW_DESC_LINE_DP) * 0.5;

/// What Qualcomm's two files weigh to download (both archives, as Maven Central lists them).
pub const QUALCOMM_DOWNLOAD_BYTES: u64 = 75_957_725;

/// One add-on's row on the page, where it is on screen now.
#[derive(Clone, Debug)]
pub struct AddonRowAt {
    pub addon: Addon,
    pub card: Rect,
    /// The row's one text button on its bottom line.
    pub buttons: Vec<(Rect, AddonButton)>,
    /// The three dots left of it, when the row has more actions than the one button (they open
    /// a menu, see `addon_menu_items`).
    pub more: Option<Rect>,
    /// Where the progress bar goes (a downloading row), full text width.
    pub bar: Rect,
    pub text_x: f32,
    pub text_w: f32,
    /// Where the status words go: one line beside the buttons when they fit there, otherwise
    /// full width above the buttons, which then stand on a line of their own.
    pub status: Rect,
    /// The buttons moved under the status because the words and the buttons do not fit on one line.
    pub stacked: bool,
}

impl AppState {
    /// This device can use the add-on at all (a row that it cannot use is never listed).
    pub fn addon_usable(&self, a: Addon) -> bool {
        if self.addons_unavailable.contains(&a) {
            return false;
        }
        match a {
            Addon::NvidiaRtx => self.desktop && (self.rtx_pages || self.rtx_frames),
            Addon::QualcommAi => !self.desktop && self.addons.qualcomm_chip,
            Addon::TranslationPack | Addon::Torrentio => true,
        }
    }

    /// The add-ons this device can use, in the page's order.
    pub fn addons_listed(&self) -> Vec<Addon> {
        Addon::ALL.into_iter().filter(|a| self.addon_usable(*a)).collect()
    }

    /// The files are on this device (whatever a download is doing).
    pub fn addon_here(&self, a: Addon) -> bool {
        match a {
            Addon::NvidiaRtx => !self.rtx_files_needed,
            Addon::QualcommAi => self.npu_ready,
            Addon::TranslationPack => !self.translate_pack.is_empty(),
            Addon::Torrentio => self.torrentio_ready,
        }
    }

    /// Every language ticked in Settings has its reader in the pack.
    fn translate_pack_complete(&self) -> bool {
        let ticked = self.settings.translate_sources.split(',').map(str::trim).filter(|c| !c.is_empty());
        let have: Vec<&str> = self.translate_pack.iter().map(|s| script_of_code(script_code(*s))).collect();
        ticked.into_iter().all(|c| have.contains(&script_of_code(c)))
    }

    /// What the download of the add-on costs, in bytes (0 when not known yet).
    pub fn addon_download_bytes(&self, a: Addon) -> u64 {
        match a {
            Addon::NvidiaRtx => nvidia_mb() as u64 * 1_000_000,
            Addon::QualcommAi => if self.addons.qualcomm_bytes > 0 { self.addons.qualcomm_bytes } else { QUALCOMM_DOWNLOAD_BYTES },
            Addon::TranslationPack => pack_bytes(&self.addons.pack_parts, &self.settings.translate_sources),
            // From the host's pinned release file (0 until it says: the row then shows only "Not downloaded").
            Addon::Torrentio => self.addons.torrentio_bytes,
        }
    }

    /// The row's state.
    pub fn addon_state(&self, a: Addon) -> AddonState {
        match self.addons.run(a) {
            Some(AddonRun::Downloading { done, total }) => AddonState::Downloading { done: *done, total: *total },
            Some(AddonRun::Failed(why)) if !self.addon_here(a) || a == Addon::TranslationPack => AddonState::Failed(why.clone()),
            _ if self.addon_here(a) && (a != Addon::TranslationPack || self.translate_pack_complete()) => {
                AddonState::Ready { bytes: self.addons.disk.get(&a).copied().unwrap_or(0) }
            }
            _ => AddonState::Missing,
        }
    }

    /// The add-on a feature needs when this device could use the feature but it is not here.
    pub fn feature_blocked(&self, f: Feature) -> Option<Addon> {
        let usable = match f {
            Feature::RtxUpscaler | Feature::RtxFrames | Feature::RtxHdr => self.desktop && self.rtx_frames,
            Feature::RtxPages => self.desktop && self.rtx_pages,
            Feature::Translate => self.addon_usable(Addon::TranslationPack),
        };
        let a = f.addon();
        (usable && !self.addon_here(a)).then_some(a)
    }

    /// The line under a greyed feature.
    pub fn feature_note(&self, f: Feature) -> Option<String> {
        self.feature_blocked(f).map(|a| a.needs_line())
    }

    /// The same for the row LISTED at `idx` (rows the platform leaves out are not counted).
    pub fn listed_row_blocked(&self, sec: SettingsSection, idx: usize) -> Option<Addon> {
        self.settings_row_blocked(sec, self.listed_row_to_real(sec, idx))
    }

    /// A row of a settings page that is greyed for want of an add-on: the add-on it needs. `idx`
    /// is the row's place in the full page.
    pub fn settings_row_blocked(&self, sec: SettingsSection, idx: usize) -> Option<Addon> {
        match sec {
            SettingsSection::Player if self.desktop && self.rtx_hdr && idx == self.player_hdr_row() && !self.settings.player_rtx_hdr => {
                self.feature_blocked(Feature::RtxHdr)
            }
            _ => None,
        }
    }

    /// The feature behind a video upscaler's setting key.
    pub fn upscaler_feature(key: &str) -> Option<Feature> {
        (key == "rtx").then_some(Feature::RtxUpscaler)
    }

    /// The page's second line on More.
    pub fn addons_summary(&self) -> String {
        let listed = self.addons_listed();
        if listed.is_empty() {
            return self.tr("None").to_string();
        }
        let going = listed.iter().filter(|a| matches!(self.addon_state(**a), AddonState::Downloading { .. })).count();
        if going > 0 {
            return self.tr("{n} downloading").replace("{n}", &going.to_string());
        }
        // A pack with some of its languages is what Settings > Translation calls Ready, so it counts here too.
        let ready = listed
            .iter()
            .filter(|a| matches!(self.addon_state(**a), AddonState::Ready { .. }) || (**a == Addon::TranslationPack && !self.translate_pack.is_empty()))
            .count();
        self.tr("{ready} of {total} downloaded").replace("{ready}", &ready.to_string()).replace("{total}", &listed.len().to_string())
    }

    /// The page has nothing to list on this platform.
    pub fn addons_empty(&self) -> bool {
        self.addons_listed().is_empty() && self.addon_source_row().is_none()
    }

    pub fn addons_empty_words(&self) -> &'static str {
        self.tr("No add-ons")
    }

    pub fn open_addons(&mut self) {
        self.addons.asking_delete = None;
        self.addons.tio_room = false;
        self.push_screen(Screen::Addons);
        // Only here, only with the add-on on the device, and once per run: is there a later version?
        if self.torrentio_ready && !self.addons.tio_update.asked && !self.addons.tio_update.updating {
            self.addons.tio_update.asked = true;
            self.addons.tio_room = true;
            self.cmds.push(AppCmd::CheckTorrentioUpdate {
                source: self.addon_source(),
                keys: self.settings.addon_keys.clone(),
                mobile_data: !self.desktop && self.settings.torrentio_mobile_data,
            });
        }
    }

    /// The host read the source's list: `{"update":"<version>"}` when it names a later version, `{}` when
    /// it does not, `{"error":..}` when it could not be used. The row changes only for an update.
    pub fn on_torrentio_update_checked(&mut self, answer: &str) {
        if !self.torrentio_ready {
            return;
        }
        let version = serde_json::from_str::<serde_json::Value>(answer).ok().and_then(|v| v.get("update")?.as_str().map(String::from));
        if let Some(v) = version.filter(|v| !v.is_empty()) {
            self.addons.tio_update.offer = Some(v);
            self.needs_redraw = true;
        }
    }

    /// The host made no check (a metered connection with mobile data off): the next visit may ask again.
    pub fn on_torrentio_update_skipped(&mut self) {
        self.addons.tio_update.asked = false;
    }

    /// Update was pressed: the host fetches the later program and swaps it in, keeping the add-on's data.
    pub fn addon_update(&mut self, a: Addon) {
        let up = &self.addons.tio_update;
        if a != Addon::Torrentio || up.updating || up.offer.is_none() || !matches!(self.addon_state(a), AddonState::Ready { .. }) {
            return;
        }
        if self.player.as_ref().is_some_and(|p| p.torrent_hash.is_some()) {
            self.toast(self.tr("Close the video first: Torrentio can't update while it is playing one."));
            return;
        }
        self.addons.tio_update.updating = true;
        self.cmds.push(AppCmd::UpdateTorrentio { source: self.addon_source(), keys: self.settings.addon_keys.clone() });
        self.addons.set_run(a, AddonRun::Downloading { done: 0, total: 0 });
    }

    /// The update is in place. `note` is "restart" when the add-on was already running in this run of the
    /// app, so the new program starts with the next start of the app.
    pub fn on_torrentio_updated(&mut self, note: &str) {
        self.addons.tio_update = crate::addons::TorrentioUpdate { asked: true, offer: None, updating: false };
        self.addons.clear_run(Addon::Torrentio);
        if note == "restart" {
            self.toast(self.tr("Torrentio updated. Close the app and open it again to run the new version."));
        } else {
            self.toast(self.tr("Torrentio updated"));
        }
    }

    /// A greyed choice was clicked: say what it needs and open the page. Nothing is turned on
    /// and nothing is downloaded.
    pub fn needs_addon(&mut self, a: Addon, db: &MangaDb) {
        if self.screen == Screen::Player {
            // The video stops (its place is kept) so it does not play behind another page.
            self.close_player(db);
        }
        self.toast(a.needs_line());
        self.open_addons();
    }

    // ---- the buttons ----

    /// Download (or Try again): sends the host off, and the row shows the bar at once.
    pub fn addon_get(&mut self, a: Addon) {
        if matches!(self.addon_state(a), AddonState::Downloading { .. }) || !self.addon_usable(a) {
            return;
        }
        match a {
            Addon::NvidiaRtx => self.cmds.push(AppCmd::GetRtxFiles),
            Addon::QualcommAi => {
                self.npu_installing = true;
                self.cmds.push(AppCmd::InstallNpuRuntime);
            }
            Addon::TranslationPack => {
                let langs = self.settings.translate_sources.clone();
                self.translate_pack_busy = true;
                self.cmds.push(AppCmd::DownloadTranslatePack { langs });
            }
            Addon::Torrentio => self.cmds.push(AppCmd::GetTorrentio { source: self.addon_source(), keys: self.settings.addon_keys.clone() }),
        }
        let total = self.addon_download_bytes(a);
        self.addons.set_run(a, AddonRun::Downloading { done: 0, total });
    }

    /// Cancel: stops the transfer and removes what it had saved.
    pub fn addon_cancel(&mut self, a: Addon) {
        if matches!(self.addon_state(a), AddonState::Downloading { .. }) {
            self.cmds.push(AppCmd::CancelAddon(a));
        }
    }

    /// Delete was pressed: asks first.
    pub fn addon_ask_delete(&mut self, a: Addon) {
        if matches!(self.addon_state(a), AddonState::Ready { .. }) {
            self.addons.asking_delete = Some(a);
        }
    }

    /// The question's Delete: takes the files off the device. What needed them turns off.
    pub fn addon_delete(&mut self, a: Addon) {
        self.addons.asking_delete = None;
        match a {
            Addon::TranslationPack => {
                self.translate_pack_busy = true;
                self.cmds.push(AppCmd::DeleteTranslatePack);
            }
            _ => self.cmds.push(AppCmd::DeleteAddon(a)),
        }
    }

    // ---- what the hosts report ----

    /// Bytes arrived. True when the page on screen changes.
    pub fn on_addon_progress(&mut self, a: Addon, done: u64, total: u64) -> bool {
        let new = AddonRun::Downloading { done, total };
        if self.addons.run(a) == Some(&new) {
            return false;
        }
        self.addons.set_run(a, new);
        self.screen == Screen::Addons
    }

    /// The download stopped before the end, and why.
    pub fn on_addon_failed(&mut self, a: Addon, why: String) {
        if a == Addon::Torrentio && self.addons.tio_update.updating {
            // The old program is still there and still works.
            self.addons.tio_update.updating = false;
            self.addons.clear_run(a);
            self.toast(crate::i18n::interpolate(self.tr("Couldn't update {name}: {why}"), &[("name", a.short()), ("why", &why)]));
            return;
        }
        match a {
            Addon::QualcommAi => self.npu_installing = false,
            Addon::TranslationPack => self.translate_pack_busy = false,
            Addon::NvidiaRtx | Addon::Torrentio => {}
        }
        self.addons.set_run(a, AddonRun::Failed(why.clone()));
        self.toast(crate::i18n::interpolate(self.tr("Couldn't download {name}: {why}"), &[("name", a.short()), ("why", &why)]));
    }

    /// Cancel went through: the partial file is gone.
    pub fn on_addon_cancelled(&mut self, a: Addon) {
        if a == Addon::Torrentio && self.addons.tio_update.updating {
            self.addons.tio_update.updating = false;
            self.addons.clear_run(a);
            self.toast(self.tr("Stopped. Torrentio was not changed"));
            return;
        }
        match a {
            Addon::QualcommAi => self.npu_installing = false,
            Addon::TranslationPack => self.translate_pack_busy = false,
            Addon::NvidiaRtx | Addon::Torrentio => {}
        }
        self.addons.clear_run(a);
        let name = capital(a.short());
        let tpl = if a == Addon::TranslationPack { self.tr("Stopped. {name} wasn't kept") } else { self.tr("Stopped. {name} weren't kept") };
        self.toast(crate::i18n::interpolate(tpl, &[("name", &name)]));
    }

    /// The files are all here. The features that waited can be chosen now; none is switched on.
    pub fn on_addon_done(&mut self, a: Addon) {
        self.addons.clear_run(a);
        match a {
            Addon::NvidiaRtx => self.rtx_files_needed = false,
            Addon::QualcommAi => {
                self.npu_installing = false;
                self.npu_ready = true;
            }
            Addon::TranslationPack => self.translate_pack_busy = false,
            Addon::Torrentio => self.on_torrentio_present(true),
        }
        self.toast(crate::i18n::interpolate(self.tr("{name} ready"), &[("name", &capital(a.short()))]));
    }

    /// The files were deleted: what needed them is greyed again.
    pub fn on_addon_deleted(&mut self, a: Addon) {
        self.addons.clear_run(a);
        self.addons.disk.remove(&a);
        match a {
            Addon::NvidiaRtx => self.rtx_files_needed = self.rtx_pages,
            Addon::QualcommAi => {
                self.npu_installing = false;
                self.npu_ready = false;
            }
            Addon::TranslationPack => self.translate_pack_busy = false,
            Addon::Torrentio => {
                self.addons.tio_update.offer = None;
                self.addons.tio_update.updating = false;
                self.torrentio_settings_forgotten();
                self.on_torrentio_present(false);
            }
        }
        self.toast(crate::i18n::interpolate(self.tr("Deleted {name}"), &[("name", a.short())]));
    }

    /// An engine that starts with no window (a library update on a phone) reads the add-on's
    /// presence from the disk itself.
    pub fn on_headless_start(&mut self, data_dir: &std::path::Path) {
        let here = data_dir.join("addons").join("torrentio").join(crate::addons::ANDROID_FILE).is_file();
        self.on_torrentio_present(here);
    }

    /// The host says whether the add-on is on this device. Its sources join the Browse list
    /// when it is and leave it when it is not.
    pub fn on_torrentio_present(&mut self, present: bool) {
        let was = self.torrentio_ready;
        self.torrentio_ready = present;
        if present && !was {
            // The add-on is told what the app shows, whenever it starts.
            self.send_torrentio_settings();
        }
        if !present {
            self.torrentio_gone();
        }
        let list = std::mem::take(&mut self.sources);
        self.on_sources_loaded(list);
    }

    /// The host says how big the add-on's file is (the size it checks the download against).
    pub fn on_addon_size(&mut self, a: Addon, bytes: u64) {
        if a == Addon::Torrentio {
            self.addons.torrentio_bytes = bytes;
        }
    }

    /// What a ready add-on takes on disk.
    pub fn on_addon_disk(&mut self, a: Addon, bytes: u64) {
        self.addons.disk.insert(a, bytes);
    }

    // ---- the page ----

    /// A row's height (dp), whether its buttons stand under the status, and how many lines the
    /// status takes, from what the drawing side measured (nothing measured: one line beside).
    fn addon_row_shape(&self, addon: Addon) -> (f32, bool, usize) {
        let d = self.density;
        let fit = self.addons.status_fit.borrow().get(&addon).copied();
        let (w, lines) = fit.map_or((0.0, 1), |(_, w, n)| (w, n.clamp(1, 2)));
        let (main, menu) = self.addon_row_split(addon);
        if main.is_none() {
            return (ADDON_ROW_DP, false, lines);
        }
        let mut w = w;
        // A ready Torrentio row whose update question is still open is laid out for the answer
        // that needs the most room (its longer words), so the answer, if it is yes, changes
        // nothing in the page: the row has the same shape from the start.
        if addon == Addon::Torrentio && self.addons.tio_room && self.addons.tio_update.offer.is_none() && self.addon_extra_buttons(addon, &self.addon_state(addon)) > 0 {
            let (now, _) = self.addon_state_line(addon);
            let longer = format!("Update available \u{b7} 9.99.9{}", now.strip_prefix("Ready").unwrap_or(""));
            // The extra words, at about what a letter or digit of the row's size takes.
            let extra = longer.chars().count().saturating_sub(now.chars().count()) as f32;
            w += extra * 6.0 * d;
        }
        let dots = if menu.is_empty() { 0.0 } else { crate::ui::EXT_MORE_W_DP + crate::ui::EXT_MORE_GAP_DP };
        let card_w = (self.content_width() - 2.0 * ADDON_SIDE_DP * d).max(1.0);
        let side_room = card_w - (16.0 + CORNER_G_BUTTON_DP + ADDON_STATUS_GAP_DP + BUTTON_W_DP + dots) * d;
        if w > side_room {
            (ADDON_STATUS_TOP_DP + lines as f32 * gp::ROW_DESC_LINE_DP + ADDON_BTN_GAP_DP + BUTTON_H_DP + CORNER_G_BUTTON_DP, true, lines)
        } else {
            (ADDON_ROW_DP, false, 1)
        }
    }

    /// A row's one text button and what goes behind its three dots. A ready Torrentio row's
    /// button is Update when one is offered, else Settings; the rest (Settings, Delete) are in
    /// the menu. A row with one action has just its button.
    pub fn addon_row_split(&self, addon: Addon) -> (Option<AddonButton>, Vec<AddonButton>) {
        let state = self.addon_state(addon);
        let mut all = state.buttons();
        if addon == Addon::Torrentio && matches!(state, AddonState::Ready { .. }) {
            all.insert(0, AddonButton::Settings);
            if self.addons.tio_update.offer.is_some() {
                all.insert(0, AddonButton::Update);
            }
        }
        if all.is_empty() {
            return (None, Vec::new());
        }
        let main = all.remove(0);
        (Some(main), all)
    }

    /// The lines of the menu the dots of a card open.
    pub(crate) fn addon_menu_items(&self, owner: AddonMenuOwner) -> Vec<CoverMenuItem> {
        let item = |label: &str, act: CoverAct, danger: bool, rule_before: bool| CoverMenuItem { label: label.to_string(), act, danger, rule_before, tick: false };
        match owner {
            AddonMenuOwner::Row(addon) => {
                let menu = self.addon_row_split(addon).1;
                menu.iter()
                    .enumerate()
                    .map(|(i, b)| item(b.label(), CoverAct::AddonDo(*b), *b == AddonButton::Delete, *b == AddonButton::Delete && i > 0))
                    .collect()
            }
            AddonMenuOwner::Source => vec![item(AddonSourceButton::UseBuiltin.label(), CoverAct::AddonUseBuiltin, false, false)],
        }
    }

    /// Where the right edge of a card's menu is: the right edge of the card's text button.
    pub(crate) fn addon_menu_right(&self, dots: Rect) -> f32 {
        let d = self.density;
        dots.x + dots.w + crate::ui::EXT_MORE_GAP_DP * d + BUTTON_W_DP * d
    }

    /// Opens the menu from a card's three dots (`dots` as drawn, in screen positions).
    pub fn open_addon_menu(&mut self, owner: AddonMenuOwner, dots: Rect) {
        let mut menu = CoverMenu { target: MenuFor::Addon(owner), from: dots, categories: false, on_page: true, entries: Vec::new(), layout: CoverMenuLayout::default() };
        self.fill_menu(&mut menu);
        self.cover_menu = Some(menu);
    }

    /// A line of a card's menu was tapped.
    pub(crate) fn addon_menu_act(&mut self, owner: AddonMenuOwner, act: CoverAct, db: &MangaDb) {
        match (owner, act) {
            (AddonMenuOwner::Row(a), CoverAct::AddonDo(b)) => self.addon_button_act(a, b),
            (AddonMenuOwner::Source, CoverAct::AddonUseBuiltin) => self.addon_source_set(crate::addon_source::ADDON_SOURCE, db),
            _ => {}
        }
    }

    fn addon_button_act(&mut self, addon: Addon, b: AddonButton) {
        match b {
            AddonButton::Download | AddonButton::TryAgain => self.addon_get(addon),
            AddonButton::Cancel => self.addon_cancel(addon),
            AddonButton::Delete => self.addon_ask_delete(addon),
            AddonButton::Update => self.addon_update(addon),
            AddonButton::Settings => {
                self.open_torrentio_settings();
            }
        }
    }

    /// The touch area round a card's three dots (44 dp at least).
    pub(crate) fn addon_dots_hit(&self, dots: Rect) -> Rect {
        let d = self.density;
        let (px, py) = (((44.0 * d - dots.w) * 0.5).max(0.0), ((44.0 * d - dots.h) * 0.5).max(0.0));
        Rect::new(dots.x - px, dots.y - py, dots.w + 2.0 * px, dots.h + 2.0 * py)
    }

    /// Buttons a ready Torrentio row has besides Delete: Settings, and Update when the source offers one.
    fn addon_extra_buttons(&self, addon: Addon, state: &AddonState) -> usize {
        if addon != Addon::Torrentio || !matches!(state, AddonState::Ready { .. }) {
            return 0;
        }
        1 + usize::from(self.addons.tio_update.offer.is_some())
    }

    fn addon_button_count(&self, addon: Addon) -> usize {
        let state = self.addon_state(addon);
        state.buttons().len() + self.addon_extra_buttons(addon, &state)
    }

    /// The rows as drawn, in screen positions.
    pub fn addon_rows(&self) -> Vec<AddonRowAt> {
        let d = self.density;
        let mut y = self.header_bottom() - self.scroll_y + if self.modern() { gp::PAGE_TOP_DP } else { 12.0 } * d;
        let (x, w) = (self.content_left() + ADDON_SIDE_DP * d, (self.content_width() - 2.0 * ADDON_SIDE_DP * d).max(1.0));
        self.addons_listed()
            .into_iter()
            .map(|addon| {
                let (h_dp, stacked, lines) = self.addon_row_shape(addon);
                let card = Rect::new(x, y, w, h_dp * d);
                y += (h_dp + ADDON_GAP_DP) * d;
                let by = card.y + card.h - (CORNER_G_BUTTON_DP + BUTTON_H_DP) * d;
                // The one text button stands in the card's corner; the dots are left of it.
                let (main, menu) = self.addon_row_split(addon);
                let bw = BUTTON_W_DP * d;
                let buttons: Vec<(Rect, AddonButton)> = main.into_iter().map(|b| (Rect::new(card.x + card.w - CORNER_G_BUTTON_DP * d - bw, by, bw, BUTTON_H_DP * d), b)).collect();
                let more = (!buttons.is_empty() && !menu.is_empty()).then(|| {
                    let b = buttons[0].0;
                    Rect::new(b.x - crate::ui::EXT_MORE_GAP_DP * d - crate::ui::EXT_MORE_W_DP * d, b.y, crate::ui::EXT_MORE_W_DP * d, b.h)
                });
                let text_x = card.x + 16.0 * d;
                let text_w = (card.w - 32.0 * d).max(1.0);
                let block = lines as f32 * gp::ROW_DESC_LINE_DP * d;
                let status = if stacked {
                    Rect::new(text_x, card.y + ADDON_STATUS_TOP_DP * d, text_w, block)
                } else {
                    let right = more.or(buttons.first().map(|(b, _)| *b)).map_or(card.x + card.w - 16.0 * d, |b| b.x - ADDON_STATUS_GAP_DP * d);
                    let h = if buttons.is_empty() { block } else { gp::ROW_DESC_LINE_DP * d };
                    Rect::new(text_x, by + (BUTTON_H_DP * d - h) * 0.5, (right - text_x).max(20.0 * d), h)
                };
                AddonRowAt { addon, card, buttons, more, bar: Rect::new(text_x, card.y + (ADDON_BAND_TOP_DP - 10.0) * d, text_w, 4.0 * d), text_x, text_w, status, stacked }
            })
            .collect()
    }

    /// How far the page scrolls.
    pub fn addons_max_scroll(&self) -> f32 {
        let d = self.density;
        let rows: f32 = self.addons_listed().into_iter().map(|a| self.addon_row_shape(a).0 + ADDON_GAP_DP).sum::<f32>() + self.source_row_dp() + ADDON_GAP_DP;
        let h = (if self.modern() { gp::PAGE_TOP_DP } else { 12.0 } + rows + 16.0) * d;
        (h - (self.page_bottom() - self.header_bottom())).max(0.0)
    }

    /// The drawing side measured a row's status words: `key` says for what (words, size, look),
    /// `width` is the one-line width in pixels, `lines` how many lines they take at full width.
    pub fn note_addon_status(&self, a: Addon, key: u64, width: f32, lines: usize) {
        self.addons.status_fit.borrow_mut().insert(a, (key, width, lines));
    }

    /// The key the status of `a` was last measured for.
    pub fn addon_status_key(&self, a: Addon) -> Option<u64> {
        self.addons.status_fit.borrow().get(&a).map(|f| f.0)
    }

    /// The words on a row's bottom line (left of the button): its size, how far, why it
    /// stopped, or what it takes. Second value: true for a problem (drawn in red).
    pub fn addon_state_line(&self, a: Addon) -> (String, bool) {
        match self.addon_state(a) {
            AddonState::Missing => {
                let bytes = self.addon_download_bytes(a);
                if a == Addon::TranslationPack && !self.translate_pack.is_empty() {
                    (format!("Reads {}", self.translate_pack_names()), false)
                } else {
                    (if bytes > 0 { format!("Not downloaded · {}", size_words(bytes)) } else { "Not downloaded".to_string() }, false)
                }
            }
            AddonState::Downloading { done, total } => (progress_words(done, total), false),
            AddonState::Failed(why) => (why, true),
            AddonState::Ready { bytes } => {
                let mut s = String::from("Ready");
                if let (Addon::Torrentio, Some(v)) = (a, self.addons.tio_update.offer.as_deref()) {
                    s = format!("Update available · {v}");
                }
                if a == Addon::TranslationPack && !self.translate_pack.is_empty() {
                    s = format!("Ready · reads {}", self.translate_pack_names());
                }
                if bytes > 0 {
                    // The Torrentio row has two buttons, so its words get the least room: the
                    // bare size says the same in what fits beside them.
                    let took = if a == Addon::Torrentio { "" } else { "takes " };
                    s.push_str(&format!(" · {took}{}", size_words(bytes)));
                }
                (s, false)
            }
        }
    }

    fn translate_pack_names(&self) -> String {
        self.translate_pack.iter().map(|s| ui_translate::script_name(*s)).collect::<Vec<_>>().join(", ")
    }

    /// 0 to 1 for a downloading row's bar.
    pub fn addon_share(&self, a: Addon) -> Option<f32> {
        match self.addon_state(a) {
            AddonState::Downloading { done, total } => Some(share(done, total)),
            _ => None,
        }
    }

    /// Where the delete question's box and its two buttons are: Cancel, then Delete.
    pub fn addon_dialog_rects(&self) -> Option<(Rect, [Rect; 2])> {
        let (title, text, _) = self.addon_dialog_words()?;
        Some(self.alert_rects_titled(title.as_str(), text.as_str(), 4))
    }

    /// The open question's title, words and the name of its second button.
    pub fn addon_dialog_words(&self) -> Option<(String, String, &'static str)> {
        if let Some(src) = &self.addons.asking_source {
            return Some((SOURCE_TITLE.to_string(), crate::addon_source::add_question(src), "Add"));
        }
        let (title, text) = self.addons.asking_delete?.delete_question();
        Some((title, text.to_string(), "Delete"))
    }

    /// A tap while the question is up: the second button does it, anything else closes it.
    pub(crate) fn addon_dialog_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some((boxr, [cancel, go])) = self.addon_dialog_rects() else { return };
        if boxr.contains(x, y) && !go.contains(x, y) && !cancel.contains(x, y) {
            return;
        }
        if let Some(src) = self.addons.asking_source.take() {
            if go.contains(x, y) {
                self.addon_source_set(&src, db);
            }
            return;
        }
        let Some(a) = self.addons.asking_delete else { return };
        if go.contains(x, y) {
            self.addon_delete(a);
        } else {
            self.addons.asking_delete = None;
        }
    }

    pub(crate) fn addons_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if let Some(row) = self.addon_source_row() {
            if row.card.contains(x, y) {
                if let Some(dots) = row.more.filter(|m| self.addon_dots_hit(*m).contains(x, y)) {
                    self.open_addon_menu(AddonMenuOwner::Source, dots);
                    return;
                }
                if let Some(AddonSourceButton::Change) = row.buttons.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b) {
                    self.cmds.push(AppCmd::ShowTextPrompt {
                        kind: PROMPT_ADDON_SOURCE,
                        title: SOURCE_TITLE.into(),
                        hint: "owner/repo".into(),
                        initial: if self.addon_source_custom() { self.addon_source() } else { String::new() },
                    });
                }
                return;
            }
        }
        let rows = self.addon_rows();
        for row in rows {
            if !row.card.contains(x, y) {
                continue;
            }
            if let Some(dots) = row.more.filter(|m| self.addon_dots_hit(*m).contains(x, y)) {
                self.open_addon_menu(AddonMenuOwner::Row(row.addon), dots);
                return;
            }
            let Some(b) = row.buttons.iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| *b) else { return };
            self.addon_button_act(row.addon, b);
            return;
        }
    }
}

// ---- the "Torrentio source" row ----

/// The source row is as high as an add-on card: the title, then one line with the state words on the left and the button on the right.
pub const SOURCE_ROW_DP: f32 = ADDON_ROW_DP;
/// The row's name. Only the Torrentio add-on is downloaded from it (the AI chip files and the translation pack come from elsewhere).
pub const SOURCE_TITLE: &str = "Torrentio source";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonSourceButton {
    Change,
    UseBuiltin,
}

impl AddonSourceButton {
    pub fn label(self) -> &'static str {
        match self {
            AddonSourceButton::Change => "Change",
            AddonSourceButton::UseBuiltin => "Use built-in",
        }
    }
}

/// The source row, where it is on screen now.
#[derive(Clone, Debug)]
pub struct AddonSourceRowAt {
    pub card: Rect,
    /// The one text button: Change.
    pub buttons: Vec<(Rect, AddonSourceButton)>,
    /// The three dots left of it when a page was added (Use built-in is behind them).
    pub more: Option<Rect>,
    pub text_x: f32,
    pub text_w: f32,
    /// The source's own line.
    pub status: Rect,
}

impl AppState {
    /// A page was added: both buttons need the room, so the words stand on a line above them (as on an add-on card whose words do not fit).
    fn source_words_above(&self) -> bool {
        self.addon_source_custom()
    }

    /// The source row's height, dp.
    pub fn source_row_dp(&self) -> f32 {
        if self.source_words_above() { ADDON_STATUS_TOP_DP + gp::ROW_DESC_LINE_DP + ADDON_BTN_GAP_DP + BUTTON_H_DP + CORNER_G_BUTTON_DP } else { SOURCE_ROW_DP }
    }

    /// The page the Torrentio add-on comes from now, as "owner/repo".
    pub fn addon_source(&self) -> String {
        if self.settings.addon_source.is_empty() { crate::addon_source::ADDON_SOURCE.to_string() } else { self.settings.addon_source.clone() }
    }

    pub fn addon_source_custom(&self) -> bool {
        !self.settings.addon_source.is_empty()
    }

    /// The source's own line on the row.
    pub fn addon_source_words(&self) -> String {
        if self.addon_source_custom() { self.settings.addon_source.clone() } else { "Built-in".to_string() }
    }

    /// The row, below the add-ons.
    pub fn addon_source_row(&self) -> Option<AddonSourceRowAt> {
        if !self.addon_usable(Addon::Torrentio) {
            return None;
        }
        let d = self.density;
        let (x, w) = (self.content_left() + ADDON_SIDE_DP * d, (self.content_width() - 2.0 * ADDON_SIDE_DP * d).max(1.0));
        let above: f32 = self.addons_listed().into_iter().map(|a| self.addon_row_shape(a).0 + ADDON_GAP_DP).sum();
        let top = self.header_bottom() - self.scroll_y + (if self.modern() { gp::PAGE_TOP_DP } else { 12.0 } + above) * d;
        let card = Rect::new(x, top, w, self.source_row_dp() * d);
        let by = card.y + card.h - (CORNER_G_BUTTON_DP + BUTTON_H_DP) * d;
        let right = card.x + card.w - CORNER_G_BUTTON_DP * d;
        let change = Rect::new(right - BUTTON_W_DP * d, by, BUTTON_W_DP * d, BUTTON_H_DP * d);
        let buttons = vec![(change, AddonSourceButton::Change)];
        let more = self.addon_source_custom().then(|| Rect::new(change.x - crate::ui::EXT_MORE_GAP_DP * d - crate::ui::EXT_MORE_W_DP * d, by, crate::ui::EXT_MORE_W_DP * d, BUTTON_H_DP * d));
        let text_x = card.x + 16.0 * d;
        let text_w = (card.w - 32.0 * d).max(1.0);
        let status = if self.source_words_above() {
            Rect::new(text_x, card.y + ADDON_STATUS_TOP_DP * d, text_w, gp::ROW_DESC_LINE_DP * d)
        } else {
            let h = gp::ROW_DESC_LINE_DP * d;
            let right = more.map_or(change.x, |m| m.x);
            Rect::new(text_x, by + (BUTTON_H_DP * d - h) * 0.5, (right - ADDON_STATUS_GAP_DP * d - text_x).max(20.0 * d), h)
        };
        Some(AddonSourceRowAt { card, buttons, more, text_x, text_w, status })
    }

    /// The typed address of a page.
    pub(crate) fn on_addon_source_typed(&mut self, text: &str, db: &MangaDb) {
        match crate::addon_source::read_source(text) {
            Err(why) => self.toast(why),
            Ok(src) if crate::addon_source::is_builtin(&src) => self.addon_source_set(crate::addon_source::ADDON_SOURCE, db),
            Ok(src) if src.eq_ignore_ascii_case(&self.addon_source()) => {}
            // Asked once, when the page is added.
            Ok(src) => self.addons.asking_source = Some(src),
        }
    }

    /// Makes `src` the source. A page set (or set again) is new to the app: what it said about its key is forgotten.
    pub(crate) fn addon_source_set(&mut self, src: &str, db: &MangaDb) {
        let builtin = crate::addon_source::is_builtin(src);
        self.settings.addon_keys = crate::addon_source::without_key(&self.settings.addon_keys, src);
        self.settings.addon_source = if builtin { String::new() } else { src.to_string() };
        let _ = db.save_settings(&self.settings);
    }

    /// The host met a page for the first time: the key it offered (empty: none) is kept.
    pub fn on_addon_source_key(&mut self, source: &str, key: &str, db: &MangaDb) {
        self.settings.addon_keys = crate::addon_source::with_key(&self.settings.addon_keys, source, key);
        let _ = db.save_settings(&self.settings);
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn script_code(s: holo_translate::lines::Script) -> &'static str {
    use holo_translate::lines::Script;
    match s {
        Script::Japanese => "ja",
        Script::Korean => "ko",
        Script::Chinese => "zh",
        Script::Latin => "latin",
    }
}

/// zh and latin share one reader, so ticking either is met by either.
fn script_of_code(c: &str) -> &str {
    if c == "latin" { "zh" } else { c }
}
