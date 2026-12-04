//! Updates: new chapters of one series on one day share one card ("3 new chapters ·
//! Ch 5 to Ch 7") with a Read button for the oldest unread one and a Download-all button.
//! A series with one new chapter keeps the plain row that opens that chapter.

use super::*;

/// A button on a card that holds several chapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdButton {
    Read,
    Download,
}

/// A plain row, and a card with its button line.
const ROW_H: f32 = 68.0;
const CARD_H: f32 = 112.0;

impl AppState {
    /// The updates as drawn, in list order: each day's label with its series groups
    /// (indexes into `updates`, newest chapter first).
    fn updates_groups(&self) -> Vec<(String, Vec<Vec<usize>>)> {
        let now = self.clock_ms as i64;
        let mut days: Vec<(String, Vec<Vec<usize>>)> = Vec::new();
        for (i, u) in self.updates.iter().enumerate() {
            let label = day_label(u.date_fetch_ms, now, self.tz_offset_ms);
            if days.last().map_or(true, |(l, _)| *l != label) {
                days.push((label, Vec::new()));
            }
            let groups = &mut days.last_mut().unwrap().1;
            match groups.iter_mut().find(|g| self.updates[g[0]].manga_id == u.manga_id) {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        days
    }

    /// The Updates list as drawn: `(y, height, row)` from the list top `top` (before
    /// scrolling), a day heading before each new local day, one row per series per day.
    pub fn updates_layout(&self, top: f32) -> Vec<(f32, f32, UpdatesRow)> {
        let d = self.density;
        let hdr_h = 36.0 * d;
        let mut out = Vec::with_capacity(self.updates.len() + 8);
        let mut y = top;
        for (label, groups) in self.updates_groups() {
            out.push((y, hdr_h, UpdatesRow::Header(label)));
            y += hdr_h;
            for g in groups {
                let h = if g.len() > 1 { CARD_H } else { ROW_H } * d;
                out.push((y, h, UpdatesRow::Item(g[0])));
                y += h;
            }
        }
        out
    }

    /// Every update in the same card as update `i`, newest first.
    pub fn updates_group(&self, i: usize) -> Vec<usize> {
        self.updates_groups().into_iter().flat_map(|(_, g)| g).find(|g| g.contains(&i)).unwrap_or_else(|| vec![i])
    }

    /// The line under the title: the chapter's name, or "3 new chapters · Ch 5 to Ch 7".
    pub fn updates_summary(&self, i: usize) -> String {
        let g = self.updates_group(i);
        let (Some(&newest), Some(&oldest)) = (g.first(), g.last()) else { return String::new() };
        if g.len() == 1 {
            return self.updates[newest].chapter_name.clone();
        }
        let what = if self.kind() == 1 { "episodes" } else { "chapters" };
        let short = |j: usize| {
            let n = &self.updates[j].chapter_name;
            n.split(" - ").next().unwrap_or(n).trim().to_string()
        };
        format!("{} new {what} · {} to {}", g.len(), short(oldest), short(newest))
    }

    /// The button line of a card that holds several chapters (none on a plain row), on screen.
    pub fn updates_buttons(&self, i: usize) -> Vec<(Rect, UpdButton)> {
        self.updates_layout(0.0)
            .into_iter()
            .find(|(_, _, r)| *r == UpdatesRow::Item(i))
            .map_or_else(Vec::new, |(ry, rh, _)| self.updates_buttons_at(ry, rh))
    }

    /// The buttons of the row at list position `ry` with height `rh` (none on a plain row).
    pub(crate) fn updates_buttons_at(&self, ry: f32, rh: f32) -> Vec<(Rect, UpdButton)> {
        let d = self.density;
        if rh < CARD_H * d {
            return Vec::new();
        }
        let y = self.header_bottom() + self.updates_banner_h() + ry - self.scroll_y + 66.0 * d;
        let x = self.content_left() + 62.0 * d + self.card_shift_px();
        vec![
            (Rect::new(x, y, 104.0 * d, 36.0 * d), UpdButton::Read),
            (Rect::new(x + 112.0 * d, y, 132.0 * d, 36.0 * d), UpdButton::Download),
        ]
    }

    /// What a card's button says.
    pub fn updates_button_label(&self, i: usize, b: UpdButton) -> String {
        match b {
            UpdButton::Read if self.kind() == 1 => "Watch".into(),
            UpdButton::Read => "Read".into(),
            UpdButton::Download => format!("Download all {}", self.updates_group(i).len()),
        }
    }

    /// A tap on the Updates list at screen `(x, y)`.
    pub(crate) fn updates_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let rel_y = y - self.header_bottom() + self.scroll_y - self.updates_banner_h();
        let hit = self.updates_layout(0.0).into_iter().find_map(|(ry, rh, row)| match row {
            UpdatesRow::Item(i) if rel_y >= ry && rel_y < ry + rh => Some(i),
            _ => None,
        });
        let Some(idx) = hit else { return };
        let Some(u) = self.updates.get(idx).cloned() else { return };
        if let Some((_, b)) = self.updates_buttons(idx).into_iter().find(|(r, _)| r.contains(x, y)) {
            match b {
                UpdButton::Read => self.read_update_group(idx, db),
                UpdButton::Download => self.download_update_group(idx, db),
            }
            return;
        }
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        // A card opens the title page; on a plain row only the cover does, the rest reads.
        let on_cover = x < self.content_left() + 56.0 * self.density;
        if on_cover || self.updates_group(idx).len() > 1 {
            self.open_manga_detail(m, db);
            return;
        }
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        match chapters.iter().position(|c| c.id == u.chapter_id) {
            Some(ci) => self.open_reader(m, chapters, ci),
            None => self.open_manga_detail(m, db),
        }
    }

    /// Opens the oldest unread chapter of the card (the oldest one if all are read).
    fn read_update_group(&mut self, i: usize, db: &MangaDb) {
        let g = self.updates_group(i);
        let pick = g.iter().rev().find(|&&j| !self.updates[j].read).or(g.last()).copied();
        let Some(u) = pick.map(|j| self.updates[j].clone()) else { return };
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        match chapters.iter().position(|c| c.id == u.chapter_id) {
            Some(ci) => self.open_reader(m, chapters, ci),
            None => self.open_manga_detail(m, db),
        }
    }

    /// Downloads every chapter of the card that isn't downloaded or downloading, oldest first.
    fn download_update_group(&mut self, i: usize, db: &MangaDb) {
        let Some(u) = self.updates.get(i).cloned() else { return };
        let Ok(Some(m)) = db.get_manga_by_id(u.manga_id) else { return };
        if !self.has_installed_source(m.source_id) {
            self.toast(self.site_error(m.source_id, "Extension not installed".into()));
            return;
        }
        let ids: Vec<i64> = self.updates_group(i).iter().rev().map(|&j| self.updates[j].chapter_id).collect();
        let chapters = db.list_chapters(m.id).unwrap_or_default();
        let targets: Vec<ChapterItem> = ids
            .iter()
            .filter_map(|id| chapters.iter().find(|c| c.id == *id))
            .filter(|c| c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id))
            .cloned()
            .collect();
        let what = if m.kind == 1 { "episodes" } else { "chapters" };
        if targets.is_empty() {
            self.toast(format!("These {what} are already downloaded"));
            return;
        }
        for ch in &targets {
            self.downloading_chapters.insert(ch.id, (0, 0));
            self.track_download(&m, ch);
            let cmd = if m.kind == 1 {
                self.episode_download_cmd(m.source_id, m.id, ch)
            } else {
                AppCmd::DownloadChapter {
                    source_id: m.source_id,
                    manga_id: m.id,
                    chapter_id: ch.id,
                    chapter_url: ch.url.clone(),
                    chapter_name: ch.name.clone(),
                }
            };
            self.cmds.push(cmd);
        }
        let n = targets.len();
        self.toast(if n == 1 { format!("Downloading {}...", targets[0].name) } else { format!("Downloading {n} {what} of {}", m.title) });
    }
}
