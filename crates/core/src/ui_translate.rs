//! Translation settings and readiness.

use super::*;
use super::ui_translate_runs;
use crate::addons::Addon;
use holo_translate::lines::Script;

/// Rows of Settings → Translation, in order. Drawing and taps both use these.
pub const TR_PACK: usize = 0;
pub const TR_JAPANESE: usize = 1;
pub const TR_KOREAN: usize = 2;
pub const TR_CHINESE: usize = 3;
pub const TR_LATIN: usize = 4;
pub const TR_LANGUAGE: usize = 5;
/// One row that opens the AI service page.
pub const TR_SERVICE: usize = 6;
pub const TR_PAGES: usize = 7;
pub const TR_PICTURES: usize = 8;
pub const TR_SHOW: usize = 9;
pub const TR_COUNT: usize = 10;

/// Rows of the AI service page: the settings that only work together.
pub const AI_KIND: usize = 0;
pub const AI_ADDRESS: usize = 1;
pub const AI_KEY: usize = 2;
pub const AI_MODEL: usize = 3;
pub const AI_EFFORT: usize = 4;
pub const AI_CHECK: usize = 5;
pub const AI_COUNT: usize = 6;

pub(super) const PAGES_CHOICES: [u32; 4] = [1, 2, 4, 8];
/// AI service kinds offered in Settings -> Translation -> AI service -> Service.
pub(super) const SERVICE_KINDS: [&str; 3] = ["openai", "anthropic", "gemini"];
/// Reasoning levels in the order a tap steps through them, with their names.
/// Empty leaves it to the service: nothing is sent.
pub(super) const EFFORT_CHOICES: [(&str, &str); 4] = [("", "Default"), ("low", "Low"), ("medium", "Medium"), ("high", "High")];
/// The readers that can be ticked, in the order of their rows: the code the
/// pack download knows them by, and what they are called.
const SOURCES: [(&str, Script, &str); 4] = [
    ("ja", Script::Japanese, "Japanese"),
    ("ko", Script::Korean, "Korean"),
    ("zh", Script::Chinese, "Chinese"),
    ("latin", Script::Latin, "English, Indonesian and more"),
];

/// The scripts a title's pages can be read as, for its "Translate from" list.
pub const FROM_CHOICES: [(&str, Script, &str); 4] =
    [("ja", Script::Japanese, "Japanese"), ("ko", Script::Korean, "Korean"), ("zh", Script::Chinese, "Chinese"), ("latin", Script::Latin, "Latin script")];

/// What the right-hand side of a settings row shows.
#[derive(Clone, Debug, PartialEq)]
pub enum RowEnd {
    Toggle(bool),
    Value(String),
    Action(&'static str),
}

pub fn service_name(kind: &str) -> &'static str {
    match kind {
        "openai" => "OpenAI-compatible",
        "anthropic" => "Anthropic",
        "gemini" => "Google Gemini",
        _ => "Not set",
    }
}

pub fn script_name(s: Script) -> &'static str {
    SOURCES.iter().find(|x| x.1 == s).map_or("", |x| x.2)
}

impl AppState {
    fn source_ticked(&self, code: &str) -> bool {
        self.settings.translate_sources.split(',').any(|c| c.trim() == code)
    }

    /// The rows of Settings → Translation: title, explanation, right-hand side.
    pub fn translation_rows(&self) -> Vec<(String, String, RowEnd)> {
        let s = &self.settings;
        let pack = if self.translate_pack_busy {
            let how_far = match self.addons.run(Addon::TranslationPack) {
                Some(crate::addons::AddonRun::Downloading { done, total }) if *total > 0 => format!("Downloading... {}", crate::addons::progress_words(*done, *total)),
                _ => self.tr("Downloading...").to_string(),
            };
            (how_far, RowEnd::Value("...".into()))
        } else if self.translate_pack.is_empty() {
            (self.tr("Not downloaded").to_string(), RowEnd::Action("Download"))
        } else {
            let names: Vec<&str> = self.translate_pack.iter().map(|x| script_name(*x)).collect();
            (format!("Reads {}", names.join(", ")), RowEnd::Value(self.tr("Ready").into()))
        };
        let tick = |code: &str, name: &str| {
            (format!("Read {name}"), String::new(), RowEnd::Toggle(self.source_ticked(code)))
        };
        let rows = vec![
            ("Translation pack".to_string(), pack.0, pack.1),
            tick("ja", "Japanese"),
            tick("ko", "Korean"),
            tick("zh", "Chinese"),
            tick("latin", "English, Indonesian and more"),
            ("Translate into".into(), String::new(), RowEnd::Value(s.translate_language.clone())),
            ("AI service".into(), self.ai_service_summary(), RowEnd::Value(self.ai_service_state().into())),
            ("Pages sent at once".into(), String::new(), RowEnd::Value(s.translate_pages.to_string())),
            (
                "Send text pictures to the AI service".into(),
                String::new(),
                RowEnd::Toggle(s.translate_pictures),
            ),
            ("Show translated pages".into(), String::new(), RowEnd::Toggle(s.show_translated)),
        ];
        debug_assert_eq!(rows.len(), TR_COUNT);
        rows
    }

    /// "Not set up", "Not checked" or "Ready": whether the AI service as a whole works.
    fn ai_service_state(&self) -> &'static str {
        if self.service_filled_in().is_err() {
            self.tr("Not set up")
        } else if !self.settings.translate_checked {
            self.tr("Not checked")
        } else {
            self.tr("Ready")
        }
    }

    fn ai_service_summary(&self) -> String {
        let s = &self.settings;
        if self.service_filled_in().is_err() {
            return String::new();
        }
        format!("{} · {}", service_name(&s.translate_kind), s.translate_model)
    }

    /// The rows of the AI service page, numbered so they read as one setup.
    pub fn ai_service_rows(&self) -> Vec<(String, String, RowEnd)> {
        let s = &self.settings;
        let openai = s.translate_kind == "openai";
        let rows = vec![
            ("1. Service".into(), String::new(), RowEnd::Value(service_name(&s.translate_kind).into())),
            (
                "2. Address".into(),
                if openai { if s.translate_address.is_empty() { self.tr("Not set").into() } else { s.translate_address.clone() } } else { String::new() },
                RowEnd::Action(""),
            ),
            ("3. Key".into(), String::new(), RowEnd::Value(if self.translate_key_set { self.tr("Set") } else { self.tr("Not set") }.into())),
            ("4. Model".into(), if s.translate_model.is_empty() { self.tr("Not set").into() } else { s.translate_model.clone() }, RowEnd::Action("")),
            (
                "5. Reasoning".into(),
                String::new(),
                RowEnd::Value(EFFORT_CHOICES.iter().find(|e| e.0 == s.translate_effort).map_or(self.tr("Default"), |e| e.1).into()),
            ),
            (
                "6. Check connection".into(),
                if self.translate_checking { self.tr("Checking...").into() } else if s.translate_checked { self.tr("Works").into() } else { String::new() },
                RowEnd::Action(""),
            ),
        ];
        debug_assert_eq!(rows.len(), AI_COUNT);
        rows
    }

    /// A tap on row `idx` of Settings → Translation.
    pub fn on_translation_row(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            TR_PACK => self.on_pack_row(),
            TR_JAPANESE | TR_KOREAN | TR_CHINESE | TR_LATIN => {
                let code = SOURCES[idx - TR_JAPANESE].0;
                let mut ticked: Vec<&str> = SOURCES.iter().map(|x| x.0).filter(|c| self.source_ticked(c)).collect();
                if ticked.contains(&code) {
                    ticked.retain(|c| *c != code);
                } else {
                    ticked.push(code);
                }
                // Keep the usual order whatever order they were ticked in.
                let ordered: Vec<&str> = SOURCES.iter().map(|x| x.0).filter(|c| ticked.contains(c)).collect();
                self.settings.translate_sources = ordered.join(",");
                let _ = db.save_settings(&self.settings);
            }
            TR_LANGUAGE => self.push_screen(Screen::TranslateLanguages),
            TR_SERVICE => self.push_screen(Screen::SettingsSub(SettingsSection::AiService)),
            TR_PAGES => {
                let i = PAGES_CHOICES.iter().position(|p| *p == self.settings.translate_pages).unwrap_or(1);
                self.settings.translate_pages = PAGES_CHOICES[(i + 1) % PAGES_CHOICES.len()];
                let _ = db.save_settings(&self.settings);
            }
            TR_PICTURES => {
                self.settings.translate_pictures = !self.settings.translate_pictures;
                let _ = db.save_settings(&self.settings);
            }
            TR_SHOW => self.toggle_show_translated(db),
            _ => {}
        }
    }

    /// A tap on row `idx` of the AI service page.
    pub fn on_ai_service_row(&mut self, idx: usize, db: &MangaDb) {
        match idx {
            AI_KIND => {
                self.settings.translate_kind = match self.settings.translate_kind.as_str() {
                    "openai" => "anthropic",
                    "anthropic" => "gemini",
                    _ => "openai",
                }
                .into();
                self.settings.translate_checked = false;
                let _ = db.save_settings(&self.settings);
            }
            AI_ADDRESS => {
                if self.settings.translate_kind != "openai" {
                    self.toast(self.tr("No address needed"));
                    return;
                }
                self.cmds.push(AppCmd::ShowTextPrompt {
                    kind: PROMPT_TRANSLATE_ADDRESS,
                    title: self.tr("Service address").into(),
                    hint: "https://openrouter.ai/api".into(),
                    initial: self.settings.translate_address.clone(),
                });
            }
            AI_KEY => self.cmds.push(AppCmd::ShowTextPrompt {
                kind: PROMPT_TRANSLATE_KEY,
                title: self.tr("Service key").into(),
                hint: self.tr("Paste the key from your service").into(),
                initial: String::new(),
            }),
            AI_MODEL => self.open_model_picker(),
            AI_CHECK => {
                if let Err(why) = self.service_filled_in() {
                    self.toast(why);
                    return;
                }
                if !self.translate_checking {
                    self.translate_checking = true;
                    self.cmds.push(AppCmd::CheckTranslateProvider);
                    self.toast(self.tr("Checking the connection..."));
                }
            }
            AI_EFFORT => {
                let i = EFFORT_CHOICES.iter().position(|e| e.0 == self.settings.translate_effort).unwrap_or(0);
                self.settings.translate_effort = EFFORT_CHOICES[(i + 1) % EFFORT_CHOICES.len()].0.into();
                let _ = db.save_settings(&self.settings);
            }
            _ => {}
        }
    }

    fn on_pack_row(&mut self) {
        if self.translate_pack_busy {
            self.toast(self.tr("The translation pack is downloading..."));
            return;
        }
        let wanted: Vec<Script> = SOURCES.iter().filter(|x| self.source_ticked(x.0)).map(|x| x.1).collect();
        if wanted.is_empty() {
            self.toast(self.tr("Tick at least one language to read first"));
            return;
        }
        let complete = wanted.iter().all(|s| self.translate_pack.contains(s));
        if complete {
            if self.translate_delete_armed.is_some_and(|t| self.clock_ms.saturating_sub(t) <= 4_000) {
                self.translate_delete_armed = None;
                self.translate_pack_busy = true;
                self.cmds.push(AppCmd::DeleteTranslatePack);
                self.toast(self.tr("Deleting the translation pack..."));
            } else {
                self.translate_delete_armed = Some(self.clock_ms);
                self.toast(self.tr("The pack is ready"));
            }
            return;
        }
        self.addon_get(Addon::TranslationPack);
        self.toast(self.tr("Downloading the translation pack..."));
    }

    pub(super) fn on_translate_prompt(&mut self, kind: i32, text: String, db: &MangaDb) {
        match kind {
            PROMPT_TRANSLATE_ADDRESS => self.settings.translate_address = text,
            PROMPT_TRANSLATE_MODEL => self.settings.translate_model = text,
            PROMPT_TRANSLATE_KEY => {
                self.cmds.push(AppCmd::SetTranslateKey { key: Secret(text) });
                self.translate_key_set = true;
            }
            _ => return,
        }
        self.settings.translate_checked = false;
        let _ = db.save_settings(&self.settings);
        if kind == PROMPT_TRANSLATE_MODEL && self.screen == Screen::TranslateModels {
            // A typed name is a choice too: back to the settings.
            self.close_inline_search();
            self.handle_back(db);
        }
    }

    /// Everything the service needs is filled in.
    fn service_filled_in(&self) -> Result<(), String> {
        let s = &self.settings;
        let missing = s.translate_kind.is_empty()
            || s.translate_model.trim().is_empty()
            || !self.translate_key_set
            || (s.translate_kind == "openai" && s.translate_address.trim().is_empty());
        if missing { Err("Set up a translation service in Settings".into()) } else { Ok(()) }
    }

    /// Whether translate buttons work, or the first thing missing.
    pub fn translate_ready(&self) -> Result<(), String> {
        self.translate_ready_for(false)
    }

    /// Like `translate_ready`, but Light Novels skip the OCR/ONNX model pack requirement.
    pub fn translate_ready_for(&self, is_novel: bool) -> Result<(), String> {
        if !is_novel && self.translate_pack.is_empty() {
            return Err(Addon::TranslationPack.needs_line());
        }
        self.service_filled_in()?;
        if !self.settings.translate_checked {
            return Err("Check the connection in Settings".into());
        }
        Ok(())
    }

    /// Which reader a manga needs, from its source's language. A local folder
    /// says nothing about its language, so it gets the only reader there is.
    pub fn script_for_manga(&self, m: &MangaItem) -> Result<Script, String> {
        // A choice made for this title wins over the source's tag.
        let chosen = self.settings.translate_from.get(&m.id).and_then(|c| SOURCES.iter().find(|(k, _, _)| k == c).map(|(_, s, _)| *s));
        let from_source = if chosen.is_some() {
            chosen
        } else if m.source_id == LOCAL_SOURCE_ID {
            None
        } else {
            self.resolve_source_info(m.source_id).and_then(|s| Script::from_lang(&s.lang))
        };
        match from_source {
            Some(s) if self.translate_pack.contains(&s) => Ok(s),
            Some(s) => Err(format!(
                "Reading {0} isn't downloaded. Tick Read {0} in Settings → Translation and download the pack",
                script_name(s)
            )),
            None if self.translate_pack.len() == 1 => Ok(self.translate_pack[0]),
            None => Err("Translation works on Japanese, Korean, Chinese and Latin-letter sources such as English and Indonesian".into()),
        }
    }

    /// Remembers which script this title's pages are read as (None: follow the source again).
    pub fn set_translate_from(&mut self, manga_id: i64, script: Option<Script>, db: &MangaDb) {
        match script.and_then(|s| SOURCES.iter().find(|(_, k, _)| *k == s).map(|(c, _, _)| c.to_string())) {
            Some(code) => {
                self.settings.translate_from.insert(manga_id, code);
            }
            None => {
                self.settings.translate_from.remove(&manga_id);
            }
        }
        let _ = db.save_settings(&self.settings);
    }

    /// The app finished Check connection.
    pub fn on_translate_checked(&mut self, ok: bool, message: String, db: &MangaDb) {
        self.translate_checking = false;
        self.settings.translate_checked = ok;
        let _ = db.save_settings(&self.settings);
        if ok {
            self.toast(self.tr("The translation service works"));
        } else {
            self.toast(crate::i18n::interpolate(self.tr("Connection failed: {message}"), &[("message", &message)]));
        }
    }

    /// What the downloaded pack reads, and whether a key is saved.
    pub fn on_translate_pack(&mut self, installed: Vec<Script>, key_set: bool) {
        self.translate_pack = installed;
        self.translate_key_set = key_set;
        self.translate_pack_busy = false;
    }

    /// Show translated or original pages; reloads the open chapter's pages.
    pub fn toggle_show_translated(&mut self, db: &MangaDb) {
        self.settings.show_translated = !self.settings.show_translated;
        let _ = db.save_settings(&self.settings);
        self.toast(if self.settings.show_translated { self.tr("Showing translated pages") } else { self.tr("Showing the original pages") });
        self.reload_open_download();
    }

    /// Asks the app to list a downloaded chapter's pages: the translated ones
    /// when the chapter has them and they are switched on.
    pub(super) fn downloaded_pages_cmd(&self, source_id: i64, chapter_url: String, downloaded_path: String) -> AppCmd {
        let translated = self.settings.show_translated && is_translated_dir(&downloaded_path);
        AppCmd::LoadDownloadedPages { source_id, chapter_url, downloaded_path, translated }
    }

    /// Lists the open chapter's pages again, if it reads from its download.
    fn reload_open_download(&mut self) {
        let Some((sid, url, dl, id)) =
            self.reader.as_ref().and_then(|r| r.chapter().map(|c| (r.manga.source_id, c.url.clone(), c.downloaded_path.clone(), c.id)))
        else {
            return;
        };
        if !self.read_from_download(id, &dl) {
            return;
        }
        if let Some(r) = self.reader.as_mut() {
            r.loading_pages = true;
            r.page_list_since = Some(self.clock_ms);
        }
        let cmd = self.downloaded_pages_cmd(sid, url, dl);
        self.cmds.push(cmd);
    }

    /// A chapter has a finished translation on disk.
    pub fn chapter_is_translated(&self, ch: &ChapterItem) -> bool {
        is_translated_dir(&ch.downloaded_path)
    }

    /// The manga a chapter belongs to, from the details page or the reader.
    fn manga_of(&self, ch: &ChapterItem) -> Option<&MangaItem> {
        let detail = self.detail_manga.as_ref().filter(|m| m.id == ch.manga_id);
        let reader = self.reader.as_ref().map(|r| &r.manga).filter(|m| m.id == ch.manga_id);
        detail.or(reader).or(self.detail_manga.as_ref())
    }

    /// The translate button on a chapter row. Waits for a download or
    /// sharpening to finish first; a second tap within 4 s cancels a running
    /// translation, or translates a translated chapter again.
    pub fn on_translate_button(&mut self, ch: &ChapterItem, db: &MangaDb, now_ms: u64) {
        let Some(manga) = self.manga_of(ch).cloned() else { return };
        self.press_translate(ch, &manga, db, now_ms, false);
    }

    /// Queues one chapter for translation as the chapter row's button does (for the phone's self-test).
    pub fn queue_translation(&mut self, ch: &ChapterItem, manga: &MangaItem, db: &MangaDb, now_ms: u64) {
        self.press_translate(ch, manga, db, now_ms, false);
    }

    /// `force` translates again without asking, as "Try again" on a log page does.
    pub(super) fn press_translate(&mut self, ch: &ChapterItem, manga: &MangaItem, db: &MangaDb, now_ms: u64, force: bool) {
        let armed = force || self.translate_armed.is_some_and(|(id, t)| id == ch.id && now_ms.saturating_sub(t) <= 4_000);
        if self.translate_jobs.contains_key(&ch.id) {
            if force {
                self.toast(crate::i18n::interpolate(self.tr("{name} is already being translated"), &[("name", &ch.name)]));
                return;
            }
            if armed {
                self.cancel_translate(ch.id, db);
                return;
            }
            self.translate_armed = Some((ch.id, now_ms));
            let what = match self.translating.get(&ch.id) {
                Some(&(done, total)) if total > 0 => crate::i18n::interpolate(
                    self.tr("Translating {name} ({done}/{total})"),
                    &[("name", &ch.name), ("done", &done.to_string()), ("total", &total.to_string())],
                ),
                Some(_) => crate::i18n::interpolate(self.tr("Translating {name}"), &[("name", &ch.name)]),
                None if self.downloading_chapters.contains_key(&ch.id) => {
                    crate::i18n::interpolate(self.tr("{name} translates after its download"), &[("name", &ch.name)])
                }
                None => crate::i18n::interpolate(self.tr("{name} translates after sharpening"), &[("name", &ch.name)]),
            };
            self.toast(crate::i18n::interpolate(self.tr("{what} · tap again to cancel"), &[("what", &what)]));
            return;
        }
        if let Err(why) = self.translate_ready_for(manga.kind == 2) {
            let action = if manga.kind != 2 && self.translate_pack.is_empty() { ToastAction::Addons } else { ToastAction::TranslateSettings };
            self.toast_with(why, action);
            return;
        }
        let dl = ch.downloaded_path.as_str();
        if !dl.is_empty() && (dl.ends_with(".cbz") || std::path::Path::new(dl).is_file()) {
            self.toast(self.tr("Not downloaded"));
            return;
        }
        let script = match self.script_for_manga(manga) {
            Ok(s) => s,
            Err(why) if why.contains("Settings") => {
                self.toast_with(why, ToastAction::TranslateSettings);
                return;
            }
            Err(why) => {
                self.toast(why);
                return;
            }
        };
        if self.chapter_is_translated(ch) && !armed {
            self.translate_armed = Some((ch.id, now_ms));
            self.toast(self.tr("Already translated"));
            return;
        }
        self.translate_armed = None;
        let run_id = db.add_translate_run(ch.id, manga.id, &manga.title, &ch.name, ui_translate_runs::wall_ms()).unwrap_or(0);
        let title = format!("{} · {}", manga.title, ch.name);
        self.translate_jobs.insert(ch.id, TranslateJob { script, dir: dl.to_string(), sharpen_after: false, run_id, title, started: false });
        if dl.is_empty() {
            if !self.downloading_chapters.contains_key(&ch.id) {
                self.queue_chapter_download(ch);
            }
            if !self.downloading_chapters.contains_key(&ch.id) {
                // Could not download: its toast says why.
                self.translate_jobs.remove(&ch.id);
                self.finish_run(run_id, "failed", "the chapter could not be downloaded", 0, db);
                return;
            }
            self.translate_after.insert(ch.id);
            self.toast(crate::i18n::interpolate(self.tr("Downloading {name}, then translating it"), &[("name", &ch.name)]));
        } else if self.sharpening_chapters.contains(&ch.id) {
            self.translate_after.insert(ch.id);
            self.toast(crate::i18n::interpolate(self.tr("{name} translates after sharpening"), &[("name", &ch.name)]));
        } else {
            self.start_translate(ch.id);
            self.toast(crate::i18n::interpolate(self.tr("Translating {name}..."), &[("name", &ch.name)]));
        }
    }

    /// Sends a pressed chapter to the translation worker.
    pub(super) fn start_translate(&mut self, chapter_id: i64) {
        self.translate_after.remove(&chapter_id);
        let Some(job) = self.translate_jobs.get(&chapter_id) else { return };
        self.cmds.push(AppCmd::TranslateChapter {
            chapter_id,
            dir: job.dir.clone(),
            script: job.script,
            language: self.settings.translate_language.clone(),
            pages: self.settings.translate_pages,
            pictures: self.settings.translate_pictures,
        });
        self.translating.insert(chapter_id, (0, 0));
    }

    /// Forgets a translation still waiting for its download.
    pub(super) fn drop_waiting_translate(&mut self, chapter_id: i64, why: &str, db: &MangaDb) {
        if self.translate_after.remove(&chapter_id)
            && let Some(job) = self.translate_jobs.remove(&chapter_id)
        {
            self.finish_run(job.run_id, "failed", why, 0, db);
        }
    }

    pub fn cancel_translate(&mut self, chapter_id: i64, db: &MangaDb) {
        self.translate_armed = None;
        self.translate_after.remove(&chapter_id);
        if let Some(job) = self.translate_jobs.remove(&chapter_id) {
            self.finish_run(job.run_id, "cancelled", "", 0, db);
        }
        if self.translating.remove(&chapter_id).is_some() {
            self.cmds.push(AppCmd::CancelTranslate { chapter_id });
        }
        self.cmds.push(AppCmd::TranslateNoticeGone { chapter_id });
        self.toast(self.tr("Translation cancelled"));
    }

    pub fn on_chapter_translate_progress(&mut self, chapter_id: i64, done: usize, total: usize) {
        // Only chapters still running: a report can arrive just after a cancel.
        let Some(p) = self.translating.get_mut(&chapter_id) else { return };
        *p = (done, total);
        if let Some(job) = self.translate_jobs.get_mut(&chapter_id) {
            job.started = true;
        }
        if total > 0 {
            let title = crate::i18n::interpolate(self.tr("Translating {title}"), &[("title", &self.notice_title(chapter_id))]);
            self.translate_notice(chapter_id, title, crate::i18n::interpolate(self.tr("Page {done} of {total}"), &[("done", &done.to_string()), ("total", &total.to_string())]), true);
        }
    }

    /// The worker finished a chapter (`translated` boxes lettered), or stopped with `error`.
    pub fn on_chapter_translated(&mut self, chapter_id: i64, error: Option<String>, translated: usize, db: &MangaDb) {
        self.translated_marks.borrow_mut().remove(&chapter_id);
        let was_running = self.translating.remove(&chapter_id).is_some();
        let Some(job) = self.translate_jobs.remove(&chapter_id) else { return };
        let ok = error.is_none();
        match &error {
            Some(e) => self.finish_run_logged(job.run_id, "failed", e, 0, job.started, db),
            None => self.finish_run(job.run_id, "done", "", translated, db),
        }
        match error {
            Some(_) if !was_running => {}
            Some(e) => {
                self.toast(crate::i18n::interpolate(self.tr("Translation stopped: {error}"), &[("error", &e)]));
                let title = crate::i18n::interpolate(self.tr("Translation failed: {title}"), &[("title", &job.title)]);
                self.translate_notice(chapter_id, title, crate::i18n::interpolate(self.tr("{error} · tap to see what happened"), &[("error", &e)]), false);
            }
            None => {
                self.toast(crate::i18n::interpolate(self.tr("Chapter translated · {n} speech boxes"), &[("n", &translated.to_string())]));
                let title = crate::i18n::interpolate(self.tr("Translated: {title}"), &[("title", &job.title)]);
                self.translate_notice(chapter_id, title, crate::i18n::interpolate(self.tr("{n} speech boxes lettered"), &[("n", &translated.to_string())]), false);
            }
        }
        if job.sharpen_after {
            // Sharpening was put off for the translation: do it now, translated pages too.
            let tl = holo_translate::chapter::translated_dir(std::path::Path::new(&job.dir)).to_string_lossy().into_owned();
            let dirs = if ok { vec![job.dir.clone(), tl] } else { vec![job.dir.clone()] };
            self.sharpening_chapters.insert(chapter_id);
            for downloaded_path in dirs {
                self.cmds.push(AppCmd::SharpenChapter { chapter_id, downloaded_path, realesrgan: self.settings.npu_model_realesrgan });
            }
            return;
        }
        if ok && self.reader.as_ref().and_then(|r| r.chapter()).is_some_and(|c| c.id == chapter_id) {
            self.reload_open_download();
        }
        if ok && self.novel_reader.as_ref().and_then(|r| r.chapter()).is_some_and(|c| c.id == chapter_id) {
            self.refresh_open_novel_translation();
        }
    }
}

impl AppState {
    /// Chapter rows get a translate circle once the pack is downloaded (or immediately for Light
    /// Novels, which use LLM text translation directly without OCR model packs).
    pub fn shows_translate_circle(&self) -> bool {
        let Some(m) = self.detail_manga.as_ref() else { return false };
        if m.kind == 1 {
            return false;
        }
        if m.kind == 2 {
            return self.translate_key_set || !self.settings.translate_kind.is_empty() || !self.translate_pack.is_empty();
        }
        !self.translate_pack.is_empty()
    }

    /// `chapter_is_translated`, remembered so drawing a list doesn't read the disk every frame.
    pub fn translated_mark(&self, ch: &ChapterItem) -> bool {
        if ch.downloaded_path.is_empty() {
            return false;
        }
        *self.translated_marks.borrow_mut().entry(ch.id).or_insert_with(|| self.chapter_is_translated(ch))
    }

    /// The chapter row's word on translation, if any.
    pub fn chapter_translate_text(&self, ch: &ChapterItem) -> Option<String> {
        if let Some(&(done, total)) = self.translating.get(&ch.id) {
            let started = self.translate_jobs.get(&ch.id).is_some_and(|j| j.started);
            return Some(match (started, total) {
                (false, _) => "Waiting to translate".into(),
                (true, 0) => "Translating...".into(),
                (true, _) => format!("Translating {done}/{total}"),
            });
        }
        if self.translate_after.contains(&ch.id) {
            return Some("Waiting to translate".into());
        }
        self.translated_mark(ch).then(|| "Translated".into())
    }

    /// The reader's "translated pages" switch in its top bar: only for a
    /// chapter read from its download that has a translation.
    pub fn reader_translate_switch(&self) -> Option<Rect> {
        let r = self.reader.as_ref()?;
        let ch = r.chapter()?;
        if !self.read_from_download(ch.id, &ch.downloaded_path) || !self.translated_mark(ch) {
            return None;
        }
        self.reader_top_buttons(true).translate
    }
}

/// What a pressed translate button will run with.
#[derive(Clone, Debug)]
pub struct TranslateJob {
    pub script: Script,
    /// The chapter's download folder; empty until its download finishes.
    pub dir: String,
    /// Sharpening was put off until the translation is done.
    pub sharpen_after: bool,
    /// Its row on the Translations page.
    pub run_id: i64,
    /// "Manga · Chapter", for the notification.
    pub title: String,
    /// The worker has begun on it (it may wait behind another chapter).
    pub started: bool,
}

fn is_translated_dir(dl: &str) -> bool {
    !dl.is_empty() && !dl.ends_with(".cbz") && holo_translate::chapter::is_translated(std::path::Path::new(dl))
}
