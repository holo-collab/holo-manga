//! More > Downloads: every chapter or episode download started this session, under
//! "Downloading", "Didn't finish" (with the reason, Retry and Dismiss) and "Finished".

use super::*;

/// Where one download is.
#[derive(Clone, Debug, PartialEq)]
pub enum DlState {
    Running,
    Failed(String),
    Finished,
}

/// One download the Downloads page lists.
#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub manga: MangaItem,
    pub chapter: ChapterItem,
    pub state: DlState,
}

/// A line of the Downloads page: a section heading, or a download (its index in `download_jobs`).
#[derive(Clone, Debug, PartialEq)]
pub enum DlRow {
    Header(String),
    Job(usize),
}

/// The buttons at the end of a download's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlButton {
    Cancel,
    Retry,
    Dismiss,
}

impl AppState {
    /// A download was just started for `ch` of `m`: list it (replacing an older line for it).
    pub(crate) fn track_download(&mut self, m: &MangaItem, ch: &ChapterItem) {
        self.download_jobs.retain(|j| j.chapter.id != ch.id);
        self.download_jobs.push(DownloadJob { manga: m.clone(), chapter: ch.clone(), state: DlState::Running });
    }

    /// A download ended: finished, failed with a reason, or cancelled (taken off the page).
    pub(crate) fn download_ended(&mut self, chapter_id: i64, result: Option<Result<(), String>>) {
        match result {
            None => self.download_jobs.retain(|j| j.chapter.id != chapter_id),
            Some(r) => {
                if let Some(j) = self.download_jobs.iter_mut().find(|j| j.chapter.id == chapter_id) {
                    j.state = match r {
                        Ok(()) => DlState::Finished,
                        Err(e) => DlState::Failed(e),
                    };
                }
            }
        }
    }

    pub fn open_downloads(&mut self) {
        self.push_screen(Screen::Downloads);
    }

    /// The More row's second line.
    pub fn downloads_summary(&self) -> String {
        let running = self.download_jobs.iter().filter(|j| j.state == DlState::Running).count();
        let failed = self.download_jobs.iter().filter(|j| matches!(j.state, DlState::Failed(_))).count();
        match (running, failed) {
            (0, 0) => "What's downloading, and any that didn't finish".into(),
            (r, 0) => format!("{r} downloading"),
            (0, f) => format!("{f} didn't finish"),
            (r, f) => format!("{r} downloading · {f} didn't finish"),
        }
    }

    /// The page as drawn, in screen positions: `(y, height, row)`.
    pub fn downloads_layout(&self) -> Vec<(f32, f32, DlRow)> {
        let d = self.density;
        let (hdr_h, row_h) = (36.0 * d, 68.0 * d);
        let mut y = self.header_bottom() - self.scroll_y;
        let mut out = Vec::new();
        let finished: Vec<usize> = (0..self.download_jobs.len()).rev().filter(|&i| self.download_jobs[i].state == DlState::Finished).take(50).collect();
        let sections: [(&str, Vec<usize>); 3] = [
            ("Downloading", (0..self.download_jobs.len()).filter(|&i| self.download_jobs[i].state == DlState::Running).collect()),
            ("Didn't finish", (0..self.download_jobs.len()).filter(|&i| matches!(self.download_jobs[i].state, DlState::Failed(_))).collect()),
            ("Finished", finished),
        ];
        for (title, jobs) in sections {
            if jobs.is_empty() {
                continue;
            }
            out.push((y, hdr_h, DlRow::Header(title.to_string())));
            y += hdr_h;
            for i in jobs {
                out.push((y, row_h, DlRow::Job(i)));
                y += row_h;
            }
        }
        out
    }

    /// The second line of download `i`: how far, why it stopped, or that it's done.
    pub fn download_job_status(&self, i: usize) -> String {
        let Some(j) = self.download_jobs.get(i) else { return String::new() };
        match &j.state {
            DlState::Running => match self.downloading_chapters.get(&j.chapter.id) {
                Some(&(done, total)) if j.manga.kind == 1 && (done, total) != (0, 0) => Self::episode_download_text(done, total).1,
                Some(&(done, total)) if total > 0 => format!("{done} of {total} pages"),
                _ => "Waiting".into(),
            },
            DlState::Failed(e) => e.clone(),
            DlState::Finished => "Downloaded".into(),
        }
    }

    /// The buttons at the end of download `i`'s row, right to left.
    pub fn download_job_buttons(&self, i: usize) -> Vec<(Rect, DlButton)> {
        let Some(j) = self.download_jobs.get(i) else { return Vec::new() };
        let Some((y, h, _)) = self.downloads_layout().into_iter().find(|(_, _, r)| *r == DlRow::Job(i)) else { return Vec::new() };
        let d = self.density;
        let right = self.content_left() + self.history_row_w() - self.card_shift_px();
        let cross = Rect::new(right - 56.0 * d, y + (h - 48.0 * d) * 0.5, 48.0 * d, 48.0 * d);
        match j.state {
            DlState::Running => vec![(cross, DlButton::Cancel)],
            DlState::Failed(_) => vec![(cross, DlButton::Dismiss), (Rect::new(cross.x - 76.0 * d, y + (h - 36.0 * d) * 0.5, 68.0 * d, 36.0 * d), DlButton::Retry)],
            DlState::Finished => Vec::new(),
        }
    }

    pub(crate) fn downloads_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let Some(i) = self.downloads_layout().into_iter().find_map(|(ry, h, r)| match r {
            DlRow::Job(i) if y >= ry && y < ry + h => Some(i),
            _ => None,
        }) else {
            return;
        };
        if let Some(b) = self.download_job_buttons(i).into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, b)| b) {
            let id = self.download_jobs[i].chapter.id;
            match b {
                DlButton::Cancel => self.cancel_download(id, db),
                DlButton::Dismiss => self.download_ended(id, None),
                DlButton::Retry => {
                    let j = self.download_jobs[i].clone();
                    self.restart_download(&j.manga, &j.chapter);
                }
            }
            return;
        }
        if x > self.content_left() + self.history_row_w() {
            return;
        }
        let m = self.download_jobs[i].manga.clone();
        let m = db.get_manga_by_id(m.id).ok().flatten().unwrap_or(m);
        self.open_manga_detail(m, db);
    }

    /// Sends a download off again (Retry).
    fn restart_download(&mut self, m: &MangaItem, ch: &ChapterItem) {
        self.downloading_chapters.insert(ch.id, (0, 0));
        self.track_download(m, ch);
        if m.kind == 1 {
            self.cmds.push(self.episode_download_cmd(m.source_id, m.id, ch));
        } else {
            self.cmds.push(AppCmd::DownloadChapter {
                source_id: m.source_id,
                manga_id: m.id,
                chapter_id: ch.id,
                chapter_url: ch.url.clone(),
                chapter_name: ch.name.clone(),
            });
        }
    }
}
