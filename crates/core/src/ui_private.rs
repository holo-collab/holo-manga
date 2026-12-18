//! More > Private library: the settings of the private library, as a page of rows like the
//! other Settings sections (state, password, fingerprint, back up, restore, lock). The private
//! titles are not here: they are the Library's Private chip.

use super::glass_parts as gp;
use super::*;

/// The rows of the page, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivateRow {
    State,
    Password,
    Fingerprint,
    Backup,
    Restore,
    Lock,
}

impl AppState {
    /// The page's rows: what is shown depends on whether a password exists and the library is
    /// unlocked. Every row that does something is in `private_row_kinds`, in the same order.
    pub fn private_row_kinds(&self) -> Vec<PrivateRow> {
        if !self.private_vault_exists {
            vec![PrivateRow::State, PrivateRow::Password]
        } else if !self.private_unlocked {
            vec![PrivateRow::State]
        } else {
            let mut rows = vec![PrivateRow::State, PrivateRow::Password, PrivateRow::Fingerprint, PrivateRow::Backup, PrivateRow::Restore, PrivateRow::Lock];
            if self.platform_lacks.contains(&crate::ui::Lacks::Biometric) {
                rows.retain(|r| *r != PrivateRow::Fingerprint);
            }
            rows
        }
    }

    /// The rows' words and ends, for the drawing, the layout, the taps and the hover.
    pub fn private_settings_rows(&self) -> Vec<(String, String, SetRowKind)> {
        self.private_row_kinds()
            .into_iter()
            .map(|row| match row {
                PrivateRow::State => (
                    self.tr("Status").to_string(),
                    if !self.private_vault_exists {
                        self.tr("Not set up").to_string()
                    } else if self.private_unlocked {
                        self.tr("Unlocked").to_string()
                    } else {
                        self.tr("Locked").to_string()
                    },
                    SetRowKind::Info,
                ),
                PrivateRow::Password => {
                    if self.private_vault_exists {
                        (self.tr("Password").to_string(), String::new(), SetRowKind::Action(self.tr("Change")))
                    } else {
                        (self.tr("Password").to_string(), String::new(), SetRowKind::Action(self.tr("Set up")))
                    }
                }
                PrivateRow::Fingerprint => {
                    if self.private_has_bio || self.private_can_bio {
                        (self.tr("Fingerprint").to_string(), String::new(), SetRowKind::Toggle(self.private_has_bio))
                    } else {
                        (self.tr("Fingerprint").to_string(), self.tr("Not available on this device").to_string(), SetRowKind::Info)
                    }
                }
                PrivateRow::Backup => (self.tr("Back up").to_string(), String::new(), SetRowKind::Action(self.tr("Save"))),
                PrivateRow::Restore => (self.tr("Restore").to_string(), String::new(), SetRowKind::Action(self.tr("Restore"))),
                PrivateRow::Lock => (self.tr("Lock now").to_string(), String::new(), SetRowKind::Action(self.tr("Lock"))),
            })
            .collect()
    }

    /// Each row's `(top, height, note lines)` on the page.
    pub fn private_settings_layout(&self) -> Vec<(f32, f32, usize)> {
        self.settings_row_layout(&self.private_settings_rows(), 0.0, self.width)
    }

    /// How far the first row is below the header: Modern's card has its top margin.
    pub fn private_settings_head(&self) -> f32 {
        if self.modern() { gp::PAGE_TOP_DP * self.density } else { 0.0 }
    }

    /// The row at `y` on screen, if any.
    pub fn private_row_at(&self, y: f32) -> Option<usize> {
        let rel = y - self.header_bottom() + self.scroll_y - self.private_settings_head();
        if rel < 0.0 {
            return None;
        }
        self.private_settings_layout().iter().position(|&(top, h, _)| rel >= top && rel < top + h)
    }

    /// Where row `i` is on screen (the card's inset in Modern).
    pub fn private_row_rect(&self, i: usize) -> Rect {
        let &(t, h, _) = self.private_settings_layout().get(i).unwrap_or(&(0.0, 0.0, 1));
        let r = Rect::new(self.content_left(), self.header_bottom() - self.scroll_y + self.private_settings_head() + t, self.content_width(), h);
        if self.modern() { self.card_row_rect(r) } else { r }
    }

    /// A tap on row `i`.
    pub(crate) fn private_row_tap(&mut self, i: usize, db: &MangaDb) {
        let Some(row) = self.private_row_kinds().get(i).copied() else { return };
        match row {
            PrivateRow::State => {}
            PrivateRow::Password => {
                if self.private_vault_exists {
                    self.cmds.push(AppCmd::PromptPrivateChangePwd { error: String::new() });
                } else {
                    self.cmds.push(AppCmd::PromptPrivateSetup { error: String::new() });
                }
            }
            PrivateRow::Fingerprint => {
                if self.private_has_bio {
                    self.cmds.push(AppCmd::ClearPrivateBiometric);
                    self.private_has_bio = false;
                    self.toast(self.tr("Fingerprint unlock disabled"));
                } else if self.private_can_bio {
                    if !self.private_bio_busy {
                        if let Some(mk) = self.private_master_key.as_ref() {
                            self.private_bio_busy = true;
                            self.cmds.push(AppCmd::EnrollPrivateBiometric { master_key: mk.as_bytes().to_vec() });
                        }
                    }
                } else {
                    self.toast(self.tr("Fingerprint hardware unavailable"));
                }
            }
            PrivateRow::Backup => self.ask_to_create_private_backup(db),
            PrivateRow::Restore => self.cmds.push(AppCmd::PickBackupToRestore { preset_private: true }),
            PrivateRow::Lock => {
                self.lock_private_library(db);
                self.toast(self.tr("Private Library locked"));
            }
        }
    }

    /// The Lock button in the Library's header: only while the Private chip is chosen.
    pub fn lock_button_shown(&self) -> bool {
        self.screen == Screen::Main(MainTab::Library) && self.private_view() && !self.selecting_titles()
    }

    /// A tap on the Library header's lock button.
    pub(crate) fn header_lock_tap(&mut self, db: &MangaDb) {
        self.lock_private_library(db);
        self.toast(self.tr("Private Library locked"));
    }
}
