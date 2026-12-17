//! More > Downloads: every chapter or episode download started this session, in sections:
//! "Now" (with how far), "Didn't finish" (the reason, Retry, and Clear unfinished and Retry
//! all above them) and "Waiting". A finished download is no longer queued, so it is not listed.

use super::*;
use super::glass_parts as gp;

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

/// A line of the Downloads page: the note line on the glass page, a section heading, or a
/// download (its index in `download_jobs`).
#[derive(Clone, Debug, PartialEq)]
pub enum DlRow {
    Note,
    Header(&'static str),
    Job(usize),
}

/// The buttons at the end of a download's row. Dismiss is Classic's: the glass page clears
/// all that did not finish at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlButton {
    Cancel,
    Retry,
    Dismiss,
}

/// One line of the page as laid out: its top from the top of the page (before scrolling).
#[derive(Clone, Debug, PartialEq)]
pub struct DlRowAt {
    pub y: f32,
    pub h: f32,
    pub row: DlRow,
    /// A job's card across the page `(left, width)` when jobs sit side by side on a wide window.
    pub cell: Option<(f32, f32)>,
}

/// The page's lines, worked out once and kept until what they depend on changes (the
/// downloads and which section each is in, the window, the look). Pages of a download
/// moving along do not change it.
#[derive(Debug, Default)]
pub struct DlView {
    key: u64,
    pub rows: Vec<DlRowAt>,
    /// Where the last row ends.
    pub total_h: f32,
    /// "2 downloading · 5 waiting" (glass look); empty when there is no note.
    pub note: String,
    /// How many are downloading now, waiting, and did not finish.
    pub counts: (usize, usize, usize),
    /// Each listed download's cover key (by its index in `download_jobs`), made once here so
    /// drawing a row does not build it again every frame.
    pub cover_keys: std::collections::HashMap<usize, String>,
}

/// The parts of one glass download row, where the page is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DlJobParts {
    pub row: Rect,
    pub thumb: Rect,
    pub text_x: f32,
    pub text_w: f32,
    pub end: Rect,
}

/// A rough width (dp) of the two header actions' words before the drawing side has measured them.
const CLEAR_W_DP: f32 = 103.0;
const RETRY_ALL_W_DP: f32 = 51.0;
const ACTION_GAP_DP: f32 = 16.0;
const ACTION_PAD_DP: f32 = 8.0;
const CLASSIC_HDR_H: f32 = 36.0;
const CLASSIC_ROW_H: f32 = 68.0;

impl AppState {
    /// A download was just started for `ch` of `m`: list it (replacing an older line for it).
    pub(crate) fn track_download(&mut self, m: &MangaItem, ch: &ChapterItem) {
        // The Downloads queue never receives a title of the add-on (it streams, it keeps no file).
        if !Self::source_keeps_files(m.source_id) {
            return;
        }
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

    /// True when the download has really begun (pages or an episode's bytes are coming in);
    /// a running one that has not is waiting its turn.
    pub fn download_is_now(&self, j: &DownloadJob) -> bool {
        j.state == DlState::Running
            && self.downloading_chapters.get(&j.chapter.id).is_some_and(|&(done, total)| if j.manga.kind == 1 { (done, total) != (0, 0) } else { total > 0 })
    }

    /// How many downloads are going now, are waiting, and did not finish.
    pub fn downloads_counts(&self) -> (usize, usize, usize) {
        let (mut now, mut waiting, mut failed) = (0, 0, 0);
        for j in &self.download_jobs {
            match j.state {
                DlState::Running if self.download_is_now(j) => now += 1,
                DlState::Running => waiting += 1,
                DlState::Failed(_) => failed += 1,
                DlState::Finished => {}
            }
        }
        (now, waiting, failed)
    }

    /// The More row's second line: what is going on, the two most useful parts.
    pub fn downloads_summary(&self) -> String {
        let (now, waiting, failed) = self.downloads_counts();
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if now > 0 {
            parts.push(self.tr("{n} downloading").replace("{n}", &now.to_string()));
        }
        if failed > 0 {
            parts.push(self.tr("{n} didn't finish").replace("{n}", &failed.to_string()));
        }
        if waiting > 0 {
            parts.push(self.tr("{n} waiting").replace("{n}", &waiting.to_string()));
        }
        parts.truncate(2);
        if parts.is_empty() { self.tr("Nothing downloading").into() } else { parts.join(" · ") }
    }

    /// Nothing is downloading, waiting or unfinished: the page shows its empty words.
    pub fn downloads_empty(&self) -> bool {
        self.downloads_counts() == (0, 0, 0)
    }

    pub fn downloads_empty_words(&self) -> (&'static str, &'static str) {
        (self.tr("Nothing downloading"), "")
    }

    fn downloads_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.ui_language().hash(&mut h);
        (self.width.to_bits(), self.density.to_bits(), self.modern(), self.desktop, self.download_jobs.len()).hash(&mut h);
        for j in &self.download_jobs {
            let code = match j.state {
                DlState::Running if self.download_is_now(j) => 1u8,
                DlState::Running => 2,
                DlState::Failed(_) => 3,
                DlState::Finished => 0,
            };
            (j.chapter.id, code).hash(&mut h);
        }
        h.finish()
    }

    /// The page's lines, worked out again only when something they depend on changes.
    pub fn downloads_view(&self) -> std::rc::Rc<DlView> {
        let key = self.downloads_key();
        if let Some(v) = self.dl_cache.borrow().as_ref().filter(|v| v.key == key) {
            return v.clone();
        }
        self.dl_builds.set(self.dl_builds.get() + 1);
        let d = self.density;
        let modern = self.modern();
        let mut view = DlView { key, ..Default::default() };
        let mut sections: [(&'static str, Vec<usize>); 3] = [("Now", Vec::new()), ("Didn't finish", Vec::new()), ("Waiting", Vec::new())];
        for (i, j) in self.download_jobs.iter().enumerate() {
            match j.state {
                DlState::Running if self.download_is_now(j) => sections[0].1.push(i),
                DlState::Running => sections[2].1.push(i),
                DlState::Failed(_) => sections[1].1.push(i),
                DlState::Finished => {}
            }
        }
        view.counts = (sections[0].1.len(), sections[2].1.len(), sections[1].1.len());
        if view.counts != (0, 0, 0) {
            let mut y = 0.0;
            let (hdr_h, row_h) = if modern { ((gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d, gp::THUMB_ROW_DP * d) } else { (CLASSIC_HDR_H * d, CLASSIC_ROW_H * d) };
            if modern {
                // The note line: 12 under the header's controls, 18 high; the first label 16 under it.
                let (now, waiting, _) = view.counts;
                view.note = match (now, waiting) {
                    (0, 0) => self.tr("Nothing downloading").to_string(),
                    (n, 0) => self.tr("{n} downloading").replace("{n}", &n.to_string()),
                    (0, w) => self.tr("{n} waiting").replace("{n}", &w.to_string()),
                    (n, w) => self.tr("{n} downloading · {w} waiting").replace("{n}", &n.to_string()).replace("{w}", &w.to_string()),
                };
                let top = (gp::PAGE_TOP_DP - 4.0) * d;
                view.rows.push(DlRowAt { y: top, h: gp::NOTE_H_DP * d, row: DlRow::Note, cell: None });
                y = top + gp::NOTE_H_DP * d + 16.0 * d;
            }
            let mut first = true;
            for (title, jobs) in sections {
                if jobs.is_empty() {
                    continue;
                }
                if modern && !first {
                    y += gp::LABEL_TOP_DP * d;
                }
                first = false;
                view.rows.push(DlRowAt { y, h: hdr_h, row: DlRow::Header(title), cell: None });
                y += hdr_h;
                let (cols, col_w) = self.deep_columns();
                if cols > 1 {
                    // Side by side: the jobs flow into equal columns, row by row.
                    let gap = self.cols_gap();
                    let inset = ui_parts::card_inset_dp(modern) * d;
                    let n = jobs.len();
                    for (k, i) in jobs.into_iter().enumerate() {
                        view.cover_keys.insert(i, self.download_jobs[i].manga.cover_key());
                        let cell = Some((self.content_left() + inset + ui_flow::col_x(k % cols, col_w, gap), col_w));
                        view.rows.push(DlRowAt { y: y + (k / cols) as f32 * (row_h + gap), h: row_h, row: DlRow::Job(i), cell });
                    }
                    let lines = n.div_ceil(cols);
                    y += lines as f32 * row_h + (lines - 1) as f32 * gap;
                    continue;
                }
                for i in jobs {
                    view.cover_keys.insert(i, self.download_jobs[i].manga.cover_key());
                    view.rows.push(DlRowAt { y, h: row_h, row: DlRow::Job(i), cell: None });
                    y += row_h;
                }
            }
            view.total_h = y;
        }
        let rc = std::rc::Rc::new(view);
        *self.dl_cache.borrow_mut() = Some(rc.clone());
        rc
    }

    /// The glass page's note line: "2 downloading · 5 waiting".
    pub fn downloads_note(&self) -> String {
        self.downloads_view().note.clone()
    }

    /// The page as drawn, in screen positions: `(y, height, row)`.
    pub fn downloads_layout(&self) -> Vec<(f32, f32, DlRow)> {
        let top = self.header_bottom() - self.scroll_y;
        self.downloads_view().rows.iter().map(|r| (top + r.y, r.h, r.row.clone())).collect()
    }

    /// How far the page can scroll: its last row ends above the bar with room (16 dp; Classic 24).
    pub fn downloads_max_scroll(&self) -> f32 {
        self.downloads_max_scroll_of(&self.downloads_view())
    }

    /// As [AppState::downloads_max_scroll] for a view already in hand.
    pub fn downloads_max_scroll_of(&self, view: &DlView) -> f32 {
        let room = if self.modern() { 16.0 } else { 24.0 } * self.density;
        (view.total_h + room - (self.page_bottom() - self.header_bottom())).max(0.0)
    }

    /// The second line of download `i`: how far, why it stopped, or that it's done.
    pub fn download_job_status(&self, i: usize) -> String {
        let Some(j) = self.download_jobs.get(i) else { return String::new() };
        match &j.state {
            DlState::Running => match self.downloading_chapters.get(&j.chapter.id) {
                Some(&(done, total)) if j.manga.kind == 1 && (done, total) != (0, 0) => self.episode_download_text_tr(done, total).1,
                Some(&(done, total)) if total > 0 => self.tr("{done} of {total} pages").replace("{done}", &done.to_string()).replace("{total}", &total.to_string()),
                _ => self.tr("Waiting").into(),
            },
            DlState::Failed(e) => e.clone(),
            DlState::Finished => self.tr("Downloaded").into(),
        }
    }

    /// Under the name on the glass page: "Chapter 106 · 14 of 22 pages", or the reason it
    /// did not finish.
    pub fn download_job_desc(&self, i: usize) -> String {
        let mut s = String::new();
        self.download_job_desc_into(i, &mut s);
        s
    }

    /// As [AppState::download_job_desc], written into `out` (kept between frames, so drawing
    /// a row does not allocate once the buffer is as long as its words).
    pub fn download_job_desc_into(&self, i: usize, out: &mut String) {
        use std::fmt::Write;
        out.clear();
        let Some(j) = self.download_jobs.get(i) else { return };
        let _ = write!(out, "{} · ", j.chapter.name);
        match &j.state {
            DlState::Running => match self.downloading_chapters.get(&j.chapter.id) {
                Some(&(done, total)) if j.manga.kind == 1 && (done, total) != (0, 0) => out.push_str(&self.episode_download_text_tr(done, total).1),
                Some(&(done, total)) if total > 0 => {
                    out.push_str(&self.tr("{done} of {total} pages").replace("{done}", &done.to_string()).replace("{total}", &total.to_string()));
                }
                _ => out.push_str(self.tr("Waiting")),
            },
            DlState::Failed(e) => out.push_str(e.trim_end_matches('.')),
            DlState::Finished => out.push_str(self.tr("Downloaded")),
        }
    }

    /// A row that did not finish says so on two lines: the reason, then how to try again.
    pub fn download_job_two_line(&self, i: usize) -> bool {
        matches!(self.download_jobs.get(i).map(|j| &j.state), Some(DlState::Failed(_)))
    }

    /// How far a downloading chapter is, 0 to 1 (none until its page count is known).
    pub fn download_job_progress(&self, i: usize) -> Option<f32> {
        let j = self.download_jobs.get(i)?;
        if j.state != DlState::Running {
            return None;
        }
        let &(done, total) = self.downloading_chapters.get(&j.chapter.id)?;
        (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0))
    }

    fn download_row_at(&self, i: usize) -> Option<DlRowAt> {
        self.downloads_view().rows.iter().find(|r| r.row == DlRow::Job(i)).cloned()
    }

    /// Glass: where the parts of download `i`'s row are, on screen.
    pub fn download_job_parts(&self, i: usize) -> Option<DlJobParts> {
        let at = self.download_row_at(i)?;
        self.download_job_parts_at(&at)
    }

    /// As [AppState::download_job_parts] for the row's place in a view already in hand (the
    /// drawing walks the view it holds; no lookup, no rebuild).
    pub fn download_job_parts_at(&self, at: &DlRowAt) -> Option<DlJobParts> {
        if !self.modern() {
            return None;
        }
        let d = self.density;
        let (x, w) = at.cell.unwrap_or((self.content_left() + gp::SIDE_DP * d, (self.content_width() - 2.0 * gp::SIDE_DP * d).max(1.0)));
        let row = Rect::new(x, self.header_bottom() - self.scroll_y + at.y, w, at.h);
        let g = gp::row_grid(row, gp::RowLead::Slot, gp::RowEnd::Glyph, d);
        let lead = g.lead.unwrap_or_default();
        let (tw, th) = (44.0 * d, 66.0 * d);
        let thumb = Rect::new(lead.x, row.y + (row.h - th) * 0.5, tw, th);
        Some(DlJobParts { row, thumb, text_x: g.text_x, text_w: g.text_w, end: g.end.unwrap_or_default() })
    }

    /// The drawing side tells how wide the two header actions' words are (pixels).
    pub fn set_dl_action_widths(&self, clear: f32, retry_all: f32) {
        self.dl_action_w.set((clear, retry_all));
    }

    /// "Clear unfinished" and "Retry all" at the end of the Didn't finish heading, as touch
    /// rectangles (44 high, 8 dp roomier than the words), when anything did not finish.
    pub fn downloads_header_actions(&self) -> Option<(Rect, Rect)> {
        let view = self.downloads_view();
        let hdr_idx = view.rows.iter().position(|r| r.row == DlRow::Header("Didn't finish"))?;
        let at = &view.rows[hdr_idx];
        let (y, h) = (self.header_bottom() - self.scroll_y + at.y, at.h);
        let d = self.density;
        let (cw, rw) = match self.dl_action_w.get() {
            (c, r) if c > 0.0 && r > 0.0 => (c, r),
            _ => (CLEAR_W_DP * d, RETRY_ALL_W_DP * d),
        };
        let mut max_card_right: Option<f32> = None;
        for row in &view.rows[hdr_idx + 1..] {
            match row.row {
                DlRow::Header(_) => break,
                DlRow::Job(_) => {
                    if let Some((cx, c_w)) = row.cell {
                        max_card_right = Some(max_card_right.map_or(cx + c_w, |m| m.max(cx + c_w)));
                    }
                }
                DlRow::Note => {}
            }
        }
        let (right, cy) = if self.modern() {
            let full_right = self.content_left() + self.content_width() - gp::LABEL_X_DP * d;
            let right = if let Some(card_r) = max_card_right {
                let aligned = card_r - (gp::LABEL_X_DP - gp::SIDE_DP) * d;
                let min_right = self.content_left() + gp::LABEL_X_DP * d + 120.0 * d + cw + ACTION_GAP_DP * d + rw;
                aligned.max(min_right).min(full_right)
            } else {
                full_right
            };
            (right, y + gp::LABEL_H_DP * d * 0.5)
        } else {
            let full_right = self.content_left() + if self.deep_columns().0 > 1 { self.content_width() } else { self.history_row_w() } - 16.0 * d;
            let right = if let Some(card_r) = max_card_right {
                let aligned = card_r - 16.0 * d;
                let min_right = self.content_left() + 16.0 * d + 120.0 * d + cw + ACTION_GAP_DP * d + rw;
                aligned.max(min_right).min(full_right)
            } else {
                full_right
            };
            (right, y + h * 0.5)
        };
        let (pad, gap, hh) = (ACTION_PAD_DP * d, ACTION_GAP_DP * d, 44.0 * d);
        let retry = Rect::new(right - rw - pad, cy - hh * 0.5, rw + 2.0 * pad, hh);
        let clear = Rect::new(right - rw - gap - cw - pad, cy - hh * 0.5, cw + 2.0 * pad, hh);
        Some((clear, retry))
    }

    /// The buttons at the end of download `i`'s row. Glass: the 44 box at the end is Cancel,
    /// or the red Retry glyph of a row that did not finish. Classic: a cross, and a Retry
    /// pill with a cross for Dismiss.
    pub fn download_job_buttons(&self, i: usize) -> Vec<(Rect, DlButton)> {
        let Some(j) = self.download_jobs.get(i) else { return Vec::new() };
        if let Some(p) = self.download_job_parts(i) {
            return match j.state {
                DlState::Running => vec![(p.end, DlButton::Cancel)],
                DlState::Failed(_) => vec![(p.end, DlButton::Retry)],
                DlState::Finished => Vec::new(),
            };
        }
        let Some(at) = self.download_row_at(i) else { return Vec::new() };
        let y = self.header_bottom() - self.scroll_y + at.y;
        let h = at.h;
        let d = self.density;
        let right = at.cell.map_or(self.content_left() + self.history_row_w() - self.card_shift_px(), |(x, w)| x + w);
        let cross = Rect::new(right - 56.0 * d, y + (h - 48.0 * d) * 0.5, 48.0 * d, 48.0 * d);
        match j.state {
            DlState::Running => vec![(cross, DlButton::Cancel)],
            DlState::Failed(_) => vec![(cross, DlButton::Dismiss), (Rect::new(cross.x - 76.0 * d, y + (h - 36.0 * d) * 0.5, 68.0 * d, 36.0 * d), DlButton::Retry)],
            DlState::Finished => Vec::new(),
        }
    }

    pub(crate) fn downloads_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if let Some((clear, retry_all)) = self.downloads_header_actions() {
            if clear.contains(x, y) {
                self.clear_unfinished_downloads();
                return;
            }
            if retry_all.contains(x, y) {
                self.retry_all_downloads();
                return;
            }
        }
        let modern = self.modern();
        let hb = self.header_bottom() - self.scroll_y;
        let Some(i) = self.downloads_view().rows.iter().find_map(|at| match at.row {
            DlRow::Job(i) if y >= hb + at.y && y < hb + at.y + at.h && at.cell.is_none_or(|(cx, cw)| x >= cx && x < cx + cw) => Some(i),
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
        if modern && self.download_job_two_line(i) {
            // "Tap to try again": the words of a row that did not finish send it off again.
            let j = self.download_jobs[i].clone();
            self.restart_download(&j.manga, &j.chapter);
            return;
        }
        if !modern && self.deep_columns().0 < 2 && x > self.content_left() + self.history_row_w() {
            return;
        }
        let m = self.download_jobs[i].manga.clone();
        let m = db.get_manga_by_id(m.id).ok().flatten().unwrap_or(m);
        self.open_manga_detail(m, db);
    }

    /// Clear unfinished: the ones that did not finish come off the page. Nothing is sent,
    /// cancelled or deleted.
    pub fn clear_unfinished_downloads(&mut self) {
        self.download_jobs.retain(|j| !matches!(j.state, DlState::Failed(_)));
    }

    /// Retry all: every download that did not finish is sent off again.
    pub fn retry_all_downloads(&mut self) {
        let failed: Vec<DownloadJob> = self.download_jobs.iter().filter(|j| matches!(j.state, DlState::Failed(_))).cloned().collect();
        for j in failed {
            self.restart_download(&j.manga, &j.chapter);
        }
    }

    /// Checks whether downloads are permitted for `source_id`, showing a toast if not.
    pub(crate) fn can_download_from(&mut self, source_id: i64) -> bool {
        if source_id == crate::model::LOCAL_SOURCE_ID {
            self.toast(self.tr("Local chapters are already on device"));
            return false;
        }
        // The add-on streams and keeps no files: nothing of it ever reaches the queue.
        if !Self::source_keeps_files(source_id) {
            return false;
        }
        if !self.has_installed_source(source_id) {
            self.toast(self.tr("Extension not installed"));
            return false;
        }
        true
    }

    /// Enqueues a single chapter or episode download and records its job state.
    pub(crate) fn enqueue_download_cmd(&mut self, m: &MangaItem, ch: &ChapterItem) {
        self.downloading_chapters.insert(ch.id, (0, 0));
        self.track_download(m, ch);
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

    /// Sends a download off again (Retry).
    fn restart_download(&mut self, m: &MangaItem, ch: &ChapterItem) {
        self.enqueue_download_cmd(m, ch);
    }
}

impl AppState {
    pub fn queue_chapter_download(&mut self, ch: &ChapterItem) {
        if ch.id <= 0 || !ch.downloaded_path.is_empty() || self.downloading_chapters.contains_key(&ch.id) {
            return;
        }
        let Some(m) = self.detail_manga.clone() else { return };
        if !self.can_download_from(m.source_id) {
            return;
        }
        self.enqueue_download_cmd(&m, ch);
        self.toast(self.tr("Downloading {name}...").replace("{name}", &ch.name));
    }

    /// Downloads the next `limit` unread chapters (oldest first) that aren't downloaded yet.
    pub fn queue_batch_download_unread(&mut self, limit: usize) {
        let Some(m) = self.detail_manga.clone() else { return };
        let anime = m.kind == 1;
        if !self.can_download_from(m.source_id) {
            return;
        }
        let targets: Vec<ChapterItem> = self
            .deduped_detail_chapters()
            .into_iter()
            .rev()
            .filter(|c| c.id > 0 && !c.read && c.downloaded_path.is_empty() && !self.downloading_chapters.contains_key(&c.id))
            .take(limit)
            .collect();
        if targets.is_empty() {
            self.toast(if anime { self.tr("No unwatched episodes left to download") } else { self.tr("No unread chapters left to download") });
            return;
        }
        let n = targets.len();
        for ch in &targets {
            self.enqueue_download_cmd(&m, ch);
        }
        self.toast(match (anime, n) {
            (true, 1) => self.tr("Downloading 1 unwatched episode...").to_string(),
            (true, _) => self.tr("Downloading {n} unwatched episodes...").replace("{n}", &n.to_string()),
            (false, 1) => self.tr("Downloading 1 unread chapter...").to_string(),
            (false, _) => self.tr("Downloading {n} unread chapters...").replace("{n}", &n.to_string()),
        });
    }

    pub fn delete_chapter_download(&mut self, ch: &ChapterItem, db: &MangaDb) {
        if ch.downloaded_path.is_empty() {
            return;
        }
        if self.translate_jobs.contains_key(&ch.id) {
            self.cancel_translate(ch.id, db);
        }
        self.translated_marks.borrow_mut().remove(&ch.id);
        self.cmds.push(AppCmd::DeleteDownloadedChapter {
            downloaded_path: ch.downloaded_path.clone(),
        });
        let _ = db.set_chapter_downloaded(ch.id, "");
        for dc in &mut self.detail_chapters {
            if dc.id == ch.id {
                dc.downloaded_path.clear();
            }
        }
        if let Some(r) = self.reader.as_mut() {
            for rc in &mut r.chapters {
                if rc.id == ch.id {
                    rc.downloaded_path.clear();
                }
            }
        }
        self.downloaded_manga_ids = db.list_downloaded_manga_ids();
        self.toast(self.tr("Deleted download: {name}").replace("{name}", &ch.name));
    }

    pub(super) fn episode_download_cmd(&self, source_id: i64, manga_id: i64, ch: &ChapterItem) -> AppCmd {
        AppCmd::DownloadEpisode {
            source_id,
            manga_id,
            chapter_id: ch.id,
            episode_url: ch.url.clone(),
            episode_name: ch.name.clone(),
            quality: self.settings.player_quality.clone(),
        }
    }

    /// An episode row's download progress, reported in KB: (button label, line under the name).
    /// A negative `total_kb` is a guess (a stream's size is not known up front): it still
    /// gives the percent, but is not printed, since it drifts while the download runs.
    pub fn episode_download_text(done_kb: i32, total_kb: i32) -> (String, String) {
        let mb = |kb: i32| (kb.max(0) as f64 / 1024.0).round() as i64;
        if total_kb < 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / -(total_kb as f64)).floor().min(100.0) as i64;
            (format!("{pct}%"), format!("Downloading · {} MB", mb(done_kb)))
        } else if total_kb > 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / total_kb as f64).floor().min(100.0) as i64;
            (format!("{pct}%"), format!("Downloading · {} of {} MB", mb(done_kb), mb(total_kb)))
        } else if done_kb > 0 {
            ("...".into(), format!("Downloading · {} MB", mb(done_kb)))
        } else {
            ("...".into(), "Downloading".into())
        }
    }

    pub fn episode_download_text_tr(&self, done_kb: i32, total_kb: i32) -> (String, String) {
        let mb = |kb: i32| (kb.max(0) as f64 / 1024.0).round() as i64;
        let done_mb = mb(done_kb).to_string();
        if total_kb < 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / -(total_kb as f64)).floor().min(100.0) as i64;
            (format!("{pct}%"), crate::i18n::interpolate(self.tr("Downloading · {mb} MB"), &[("mb", &done_mb)]))
        } else if total_kb > 0 {
            let pct = (done_kb.max(0) as f64 * 100.0 / total_kb as f64).floor().min(100.0) as i64;
            (
                format!("{pct}%"),
                crate::i18n::interpolate(self.tr("Downloading · {done} of {total} MB"), &[("done", &done_mb), ("total", &mb(total_kb).to_string())]),
            )
        } else if done_kb > 0 {
            ("...".into(), crate::i18n::interpolate(self.tr("Downloading · {mb} MB"), &[("mb", &done_mb)]))
        } else {
            ("...".into(), self.tr("Downloading").into())
        }
    }

    /// The download button at the end of a chapter / episode row: download, delete, or
    /// for a running download show its progress, and cancel it on a second tap within 4 s.
    pub fn on_download_button(&mut self, ch: &ChapterItem, db: &MangaDb, now_ms: u64) {
        if !ch.downloaded_path.is_empty() {
            let question = if self.detail_unit_plural() == "episodes" { self.tr("Delete this downloaded episode?") } else { self.tr("Delete this downloaded chapter?") };
            self.ask_wipe(question.into(), ch.name.clone(), self.tr("Delete"), ui_history::Confirm::DeleteDownload(ch.id));
            return;
        }
        let Some(&(done, total)) = self.downloading_chapters.get(&ch.id) else {
            self.download_cancel_armed = None;
            self.queue_chapter_download(ch);
            return;
        };
        if let Some((id, t)) = self.download_cancel_armed
            && id == ch.id
            && now_ms.saturating_sub(t) <= 4_000
        {
            self.cancel_download(ch.id, db);
            return;
        }
        self.download_cancel_armed = Some((ch.id, now_ms));
        let progress = if self.detail_manga.as_ref().is_some_and(|m| m.kind == 1) {
            format!("{}: {}", ch.name, self.episode_download_text_tr(done, total).1)
        } else if total > 0 {
            crate::i18n::interpolate(self.tr("Downloading {name} ({done}/{total})"), &[("name", &ch.name), ("done", &done.to_string()), ("total", &total.to_string())])
        } else {
            crate::i18n::interpolate(self.tr("Downloading {name}"), &[("name", &ch.name)])
        };
        self.toast(self.tr("{progress} · tap again to cancel").replace("{progress}", &progress));
    }

    pub fn cancel_download(&mut self, chapter_id: i64, db: &MangaDb) {
        self.download_cancel_armed = None;
        self.drop_waiting_translate(chapter_id, "the download was cancelled", db);
        self.download_ended(chapter_id, None);
        if self.downloading_chapters.remove(&chapter_id).is_some() {
            self.cmds.push(AppCmd::CancelDownload { chapter_id });
            self.toast(self.tr("Download cancelled"));
        }
    }

    /// A download's progress. True when what is on screen changes: the percent a row shows
    /// (or the Downloads page's count), so a report that changes nothing draws nothing.
    pub fn on_chapter_download_progress(&mut self, chapter_id: i64, done: i32, total: i32) -> bool {
        // Only rows still downloading: a report can arrive just after a cancel.
        let Some(p) = self.downloading_chapters.get_mut(&chapter_id) else { return false };
        let before = *p;
        *p = (done, total);
        let (a, b) = (title_pct(before), title_pct(*p));
        a != b || (self.screen == Screen::Downloads && before != *p)
    }

    pub fn on_chapter_download_done(&mut self, chapter_id: i64, local_dir: String, error: Option<String>, db: &MangaDb) {
        let was_running = self.downloading_chapters.remove(&chapter_id).is_some();
        if let Some(err) = error {
            self.drop_waiting_translate(chapter_id, &format!("the download failed: {err}"), db);
            if !was_running {
                return; // cancelled: the user already saw "Download cancelled"
            }
            self.download_ended(chapter_id, Some(Err(err.clone())));
            self.toast(self.tr("Download failed: {error}. See More > Downloads").replace("{error}", &err));
            return;
        }
        self.download_ended(chapter_id, Some(Ok(())));
        let _ = db.set_chapter_downloaded(chapter_id, &local_dir);
        for u in self.updates.iter_mut().filter(|u| u.chapter_id == chapter_id) {
            u.downloaded = true;
        }
        self.updates_generation += 1;
        self.translated_marks.borrow_mut().remove(&chapter_id);
        self.downloaded_manga_ids = db.list_downloaded_manga_ids();
        for dc in &mut self.detail_chapters {
            if dc.id == chapter_id {
                dc.downloaded_path = local_dir.clone();
            }
        }
        if let Some(m) = self.detail_manga.as_ref() {
            self.detail_chapters = db.list_chapters(m.id).unwrap_or_else(|_| self.detail_chapters.clone());
        }
        if let Some(r) = self.reader.as_mut() {
            for rc in &mut r.chapters {
                if rc.id == chapter_id {
                    rc.downloaded_path = local_dir.clone();
                }
            }
        }
        let anime = self.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        if self.translate_after.contains(&chapter_id) {
            // Translate first, then sharpen the original and translated pages together.
            if let Some(job) = self.translate_jobs.get_mut(&chapter_id) {
                job.dir = local_dir;
                job.sharpen_after = !anime && self.settings.download_sharpen;
            }
            self.start_translate(chapter_id);
            self.toast(self.tr("Chapter downloaded. Translating it..."));
            return;
        }
        if !anime && self.settings.download_sharpen {
            self.sharpening_chapters.insert(chapter_id);
            self.cmds.push(AppCmd::SharpenChapter {
                chapter_id,
                downloaded_path: local_dir,
                realesrgan: self.settings.npu_model_realesrgan,
            });
            self.toast(self.tr("Sharpening pages"));
            return;
        }
        self.toast(if anime { self.tr("Episode downloaded for offline viewing") } else { self.tr("Chapter downloaded for offline reading") });
    }

    /// A downloaded chapter finished sharpening (`pages` changed), or stopped with `error`.
    pub fn on_chapter_sharpened(&mut self, chapter_id: i64, pages: usize, error: Option<String>) {
        self.sharpening_chapters.remove(&chapter_id);
        match error {
            None => self.toast(self.tr("Sharpened {pages} pages").replace("{pages}", &pages.to_string())),
            Some(e) => self.toast(self.tr("Sharpening stopped: {error}").replace("{error}", &e)),
        }
        if self.translate_after.contains(&chapter_id) {
            self.start_translate(chapter_id);
        }
    }
}
