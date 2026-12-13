//! Choosing the translation model from the list the service gives, with a
//! row to type a name for anything the list leaves out.

use super::*;

/// Height of one row on the model page.
pub const TL_MODEL_ROW_H: f32 = super::glass_parts::ROW_MIN_ONE_DP;

#[derive(Clone, Debug, PartialEq)]
pub enum ModelRow {
    /// "Type a model name": opens a text box.
    Typed,
    /// Waiting for the list, or why there is none.
    Note(String),
    Model { name: String, current: bool },
}

impl AppState {
    /// The Model row in Settings → Translation. With somewhere to ask, opens the
    /// list; without (no address for an OpenAI-compatible service yet), the text box.
    pub(super) fn open_model_picker(&mut self) {
        let s = &self.settings;
        let can_ask = match s.translate_kind.as_str() {
            "openai" => !s.translate_address.trim().is_empty(),
            "anthropic" | "gemini" => true,
            _ => false,
        };
        if !can_ask {
            self.type_model_name();
            return;
        }
        self.translate_models = None;
        self.translate_model_query.clear();
        self.push_screen(Screen::TranslateModels);
        self.cmds.push(AppCmd::ListTranslateModels);
    }

    fn type_model_name(&mut self) {
        self.cmds.push(AppCmd::ShowTextPrompt {
            kind: PROMPT_TRANSLATE_MODEL,
            title: self.tr("Model").into(),
            hint: self.tr("The model name your service uses").into(),
            initial: self.settings.translate_model.clone(),
        });
    }

    /// The service answered with its models, or with why it could not.
    pub fn on_translate_models(&mut self, models: Result<Vec<String>, String>) {
        self.translate_models = Some(models);
    }

    pub fn translate_model_rows(&self) -> Vec<ModelRow> {
        let mut rows = vec![ModelRow::Typed];
        match &self.translate_models {
            None => rows.push(ModelRow::Note("Asking the service for its models...".into())),
            Some(Err(why)) => rows.push(ModelRow::Note(format!("Could not get the list: {why}"))),
            Some(Ok(list)) => {
                let q = self.translate_model_query.trim().to_lowercase();
                let found: Vec<ModelRow> = list
                    .iter()
                    .filter(|m| q.is_empty() || m.to_lowercase().contains(&q))
                    .map(|m| ModelRow::Model { name: m.clone(), current: *m == self.settings.translate_model })
                    .collect();
                if found.is_empty() {
                    let why = if list.is_empty() { "The service listed no models" } else { "No model matches" };
                    rows.push(ModelRow::Note(why.into()));
                }
                rows.extend(found);
            }
        }
        rows
    }

    /// Every language a chapter can be translated into, with the current one
    /// marked. A language set by an older version that is not in the list is
    /// shown first, so it can still be seen and changed.
    pub fn translate_language_rows(&self) -> Vec<(String, bool)> {
        let cur = &self.settings.translate_language;
        let mut rows: Vec<(String, bool)> = holo_translate::font::LANGUAGES.iter().map(|l| (l.0.to_string(), l.0 == cur)).collect();
        if !rows.iter().any(|r| r.1) && !cur.is_empty() {
            rows.insert(0, (cur.clone(), true));
        }
        rows
    }

    pub(super) fn handle_language_picker_tap(&mut self, y: f32, db: &MangaDb) {
        let rel = y - self.subpage_list_top() + self.scroll_y;
        if rel < 0.0 {
            return;
        }
        let i = (rel / (TL_MODEL_ROW_H * self.density)) as usize;
        if let Some((name, _)) = self.translate_language_rows().get(i).cloned() {
            self.settings.translate_language = name;
            let _ = db.save_settings(&self.settings);
            self.handle_back(db);
        }
    }

    pub(super) fn handle_model_picker_tap(&mut self, y: f32, db: &MangaDb) {
        let rel = y - self.subpage_list_top() + self.scroll_y;
        if rel < 0.0 {
            return;
        }
        let i = (rel / (TL_MODEL_ROW_H * self.density)) as usize;
        match self.translate_model_rows().get(i).cloned() {
            Some(ModelRow::Typed) => self.type_model_name(),
            Some(ModelRow::Model { name, .. }) => {
                self.settings.translate_model = name;
                self.settings.translate_checked = false;
                let _ = db.save_settings(&self.settings);
                self.close_inline_search();
                self.handle_back(db);
            }
            _ => {}
        }
    }
}
