//! Why titles failed in the last library update, as Mihon's update errors page.

use super::*;

/// One title the last library update could not check.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateError {
    pub manga_id: i64,
    pub title: String,
    /// "Source (LANG)".
    pub source: String,
    pub reason: String,
}

/// A line of the update errors page.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateErrorRow {
    /// A reason and how many titles failed with it.
    Reason(String, usize),
    Item(UpdateError),
}

impl AppState {
    /// Failures of the last update, grouped by reason, most common first.
    pub fn update_error_groups(&self) -> Vec<(String, Vec<UpdateError>)> {
        let mut groups: Vec<(String, Vec<UpdateError>)> = Vec::new();
        for e in &self.update_errors {
            match groups.iter_mut().find(|g| g.0 == e.reason) {
                Some(g) => g.1.push(e.clone()),
                None => groups.push((e.reason.clone(), vec![e.clone()])),
            }
        }
        for g in &mut groups {
            g.1.sort_by_key(|e| e.title.to_lowercase());
        }
        groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        groups
    }

    /// The page as drawn: `(y, height, row)` from the top of the list.
    pub fn update_error_rows(&self) -> Vec<(f32, f32, UpdateErrorRow)> {
        let d = self.density;
        let (head_h, item_h) = (48.0 * d, 56.0 * d);
        let mut y = 0.0;
        let mut out = Vec::new();
        for (reason, items) in self.update_error_groups() {
            out.push((y, head_h, UpdateErrorRow::Reason(reason, items.len())));
            y += head_h;
            for e in items {
                out.push((y, item_h, UpdateErrorRow::Item(e)));
                y += item_h;
            }
        }
        out
    }

    /// "Source (LANG)" for a source id, as the error list shows it.
    pub(super) fn source_label(&self, source_id: i64) -> String {
        match self.resolve_source_info(source_id) {
            Some(s) if s.lang.is_empty() => s.name.clone(),
            Some(s) => format!("{} ({})", s.name, s.lang.to_ascii_uppercase()),
            None => format!("Source {source_id}"),
        }
    }

    /// The strip on Updates that leads here: shown when the last update had failures.
    pub fn shows_update_errors_strip(&self) -> bool {
        self.lib_sync.is_none() && !self.update_errors.is_empty()
    }

    /// A tap on the update errors page: a title opens its page.
    pub(super) fn handle_update_errors_tap(&mut self, y: f32, db: &MangaDb) {
        let rel = y - self.header_bottom() + self.scroll_y;
        let hit = self.update_error_rows().into_iter().find_map(|(ry, rh, row)| match row {
            UpdateErrorRow::Item(e) if rel >= ry && rel < ry + rh => Some(e),
            _ => None,
        });
        if let Some(e) = hit
            && let Ok(Some(m)) = db.get_manga_by_id(e.manga_id)
        {
            self.open_manga_detail(m, db);
        }
    }
}
