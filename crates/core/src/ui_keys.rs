//! The reader's keyboard, for the desktop: arrows, Page Up/Down, Space, Home and End.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Space,
    Home,
    End,
}

/// Keys that work across the app on a keyboard: Ctrl+F, F5, Ctrl+1 to Ctrl+5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Opens the search of the screen showing.
    Search,
    /// Loads the screen's content again.
    Refresh,
    /// Goes to a main tab, counting from 0 (Library).
    Tab(usize),
}

impl AppState {
    /// Runs a keyboard shortcut; false when it does nothing on this screen.
    pub fn shortcut(&mut self, s: Shortcut, db: &MangaDb) -> bool {
        let d = self.density;
        match s {
            Shortcut::Tab(i) => {
                let Some(&tab) = MainTab::ALL.get(i) else { return false };
                self.switch_main_tab(tab, db);
                true
            }
            Shortcut::Search => {
                if self.search_active {
                    return true;
                }
                // The same as clicking the screen's magnifier.
                let from_right = match &self.screen {
                    Screen::Main(MainTab::Library) => 132.0,
                    Screen::Main(MainTab::Browse) => match self.browse_subtab {
                        BrowseSubTab::Sources => 112.0,
                        BrowseSubTab::Extensions => 106.0,
                        BrowseSubTab::Migrate => return false,
                    },
                    Screen::SourceBrowse | Screen::Languages => 30.0,
                    _ => return false,
                };
                self.handle_tap(self.width - from_right * d, self.top_ins + 27.0 * d, 0, db);
                self.search_active
            }
            Shortcut::Refresh => match &self.screen {
                Screen::Main(MainTab::Library) | Screen::Main(MainTab::Updates) => {
                    let n = self.queue_library_sync();
                    let msg = self.library_sync_message(n);
                    self.toast(msg);
                    true
                }
                Screen::MangaDetail => {
                    self.refresh_detail_manga();
                    true
                }
                Screen::SourceBrowse => {
                    let (feed, query) = (self.browse_feed, self.browse_query.clone());
                    self.set_browse_feed(feed, query);
                    true
                }
                Screen::Main(MainTab::Browse) if self.browse_subtab == BrowseSubTab::Extensions => {
                    for repo in self.repos.clone() {
                        self.request_repo_list(repo.url);
                    }
                    true
                }
                _ => false,
            },
        }
    }

    /// The player's keyboard on the desktop: Space pauses, Left and Right skip by the skip
    /// setting, Up and Down change the volume. False when it isn't the player's key.
    pub fn player_key(&mut self, key: ReaderKey, now: u64) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        if self.jump_open {
            return self.jump_key(key);
        }
        let skip_ms = self.settings.player_skip_s.max(1) as i64 * 1000;
        let Some(p) = self.player.as_mut() else { return false };
        if p.locked {
            return false;
        }
        match key {
            ReaderKey::Space => {
                p.osd_visible = true;
                p.osd_until = now + super::ui_player::OSD_MS;
                self.player_toggle_play();
            }
            ReaderKey::Left | ReaderKey::Right => {
                let s = if key == ReaderKey::Left { -1 } else { 1 };
                let target = (p.position_ms + s * skip_ms).clamp(0, p.duration_ms.max(0));
                p.position_ms = target;
                p.hud = Some((crate::player::Hud::Seek { target_ms: target, delta_ms: s * skip_ms }, now + 800));
                self.cmds.push(AppCmd::SeekPlayer { ms: target });
            }
            ReaderKey::Up | ReaderKey::Down => {
                let step = if key == ReaderKey::Up { 0.05 } else { -0.05 };
                p.volume = (p.volume + step).clamp(0.0, 1.0);
                p.hud = Some((crate::player::Hud::Volume(p.volume), now + 900));
                let frac = p.volume;
                self.cmds.push(AppCmd::SetVolume { frac });
            }
            _ => return false,
        }
        true
    }

    /// M in the player: sound off, and on again at the level it had.
    pub fn player_toggle_mute(&mut self, now: u64) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let Some(p) = self.player.as_mut() else { return false };
        let frac = if p.volume > 0.0 {
            self.unmute_volume = p.volume;
            0.0
        } else if self.unmute_volume > 0.0 {
            self.unmute_volume
        } else {
            1.0
        };
        p.volume = frac;
        p.hud = Some((crate::player::Hud::Volume(frac), now + 900));
        self.cmds.push(AppCmd::SetVolume { frac });
        true
    }

    /// The mouse wheel in a page-by-page reader: a notch (60 points) down is the next page,
    /// up the previous one. False when the wheel should scroll or pan instead (the strip,
    /// a zoomed page) or it isn't the reader.
    pub fn reader_wheel(&mut self, dy: f32, now_ms: i64, db: &MangaDb) -> bool {
        if self.screen == Screen::NovelReader {
            return self.novel_wheel(dy, now_ms, db);
        }
        if self.screen != Screen::Reader {
            return false;
        }
        if self.jump_open {
            return self.jump_wheel(dy);
        }
        // The settings list is open over the page: the wheel does not turn it.
        if self.reader_sheet_open {
            return true;
        }
        self.dismiss_reader_hint(db);
        let Some(r) = self.reader.as_ref() else { return false };
        if r.mode == ReaderMode::Webtoon || r.zoom > 1.01 || r.pages.is_empty() {
            self.reader_wheel_acc = 0.0;
            return false;
        }
        let notch = 60.0 * self.density;
        if self.reader_wheel_acc.signum() != dy.signum() {
            self.reader_wheel_acc = 0.0;
        }
        self.reader_wheel_acc += dy;
        if self.reader_wheel_acc.abs() + 0.01 >= notch {
            let forward = self.reader_wheel_acc < 0.0;
            self.reader_wheel_acc = 0.0;
            self.reader_step_page(if forward { 1 } else { -1 }, now_ms, db);
        }
        true
    }

    /// Turns the page or scrolls the strip for a key. False when it isn't the reader's.
    pub fn reader_key(&mut self, key: ReaderKey, now_ms: i64, db: &MangaDb) -> bool {
        if self.screen == Screen::NovelReader {
            return self.novel_key(key, now_ms, db);
        }
        if self.screen != Screen::Reader {
            return false;
        }
        if self.jump_open {
            return self.jump_key(key);
        }
        // Someone using keys knows where they're going: the guide goes, the key still works.
        self.dismiss_reader_hint(db);
        let Some(r) = self.reader.as_mut() else { return false };
        if r.pages.is_empty() {
            return false;
        }
        use ReaderKey::*;
        if r.mode == ReaderMode::Webtoon {
            let step = self.height * 0.85;
            let max = r.strip_max_scroll.max(0.0);
            let old_scroll = r.strip_scroll;
            r.strip_anchor = None;
            r.strip_pull_top = 0.0;
            r.strip_scroll = match key {
                Down | PageDown | Space | Right => r.strip_scroll + step,
                Up | PageUp | Left => r.strip_scroll - step,
                Home => 0.0,
                End => max,
            }
            .clamp(0.0, max);
            if matches!(key, Down | PageDown | Space | Right) {
                let stalled_err = old_scroll >= max - 1.0
                    && r.next_chapter.as_ref().is_some_and(|n| !n.loading && (n.error.is_some() || n.pages.is_empty()));
                if stalled_err {
                    self.retry_webtoon_next_chapter();
                } else if self.maybe_promote_webtoon_next_chapter() {
                    self.flush_reader_progress(now_ms, db);
                } else {
                    self.queue_reader_preloads();
                }
            }
            return true;
        }
        let last = r.pages.len() - 1;
        let jump = match key {
            Home => Some(0),
            End => Some(last),
            _ => None,
        };
        if let Some(to) = jump {
            r.current_page = to;
            r.end_card = false;
            r.zoom = 1.0;
            r.pan_x = 0.0;
            r.pan_y = 0.0;
            self.save_reader_progress(now_ms, db);
            self.queue_reader_preloads();
            return true;
        }
        let rtl = r.mode.reads_rtl();
        let forward = match key {
            Right => !rtl,
            Left => rtl,
            Down | PageDown | Space => true,
            _ => false,
        };
        self.reader_step_page(if forward { 1 } else { -1 }, now_ms, db);
        true
    }
}
