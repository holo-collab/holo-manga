//! Hands translation commands to the worker thread, and its reports back to
//! the app as messages. The worker itself lives in `holo_translate::worker`.

use crate::{Msg, send};
use holo_translate::worker::{self, Event, Job, Real, Service, TranslateJob, Worker};
use manga_core::ui::{AppCmd, AppState};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

struct Translator {
    worker: Worker,
    data_dir: PathBuf,
}

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();

/// Models are closed after this long with nothing to translate.
const IDLE: Duration = Duration::from_secs(120);

fn service(state: &AppState) -> Service {
    let s = &state.settings;
    Service {
        kind: s.translate_kind.clone(),
        address: s.translate_address.clone(),
        model: s.translate_model.clone(),
        effort: s.translate_effort.clone(),
    }
}

fn to_msg(e: Event) -> Msg {
    match e {
        Event::Progress { chapter_id, done, total } => Msg::ChapterTranslateProgress { chapter_id, done, total },
        Event::Translated { chapter_id, error, translated } => Msg::ChapterTranslated { chapter_id, error, translated },
        Event::Log { chapter_id, line } => Msg::ChapterTranslateLog { chapter_id, line },
        Event::Checked { ok, message } => Msg::TranslateChecked { ok, message },
        Event::Models { models } => Msg::TranslateModels { models },
        Event::Pack { installed, key_set } => Msg::TranslatePack { installed, key_set },
    }
}

/// Starts the worker once the app knows its folder and settings. The service
/// is looked up now, before any model opens.
pub fn start(data_dir: &Path, state: &AppState) {
    let t = TRANSLATOR.get_or_init(|| Translator {
        worker: Worker::spawn(data_dir.to_path_buf(), Real::new(pack_dir(data_dir)), IDLE, |e| send(to_msg(e))),
        data_dir: data_dir.to_path_buf(),
    });
    if !state.settings.translate_kind.is_empty() {
        t.worker.send(Job::Remember(service(state)));
    }
    t.worker.send(Job::Pack);
}

/// Where the downloaded models live.
pub fn pack_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("translate")
}

/// Asks the worker to report the pack again, after it was downloaded or deleted.
pub fn pack_changed() {
    if let Some(t) = TRANSLATOR.get() {
        t.worker.send(Job::Pack);
    }
}

/// Handles a translation command. False for every other command.
pub fn handle(cmd: &AppCmd, state: &AppState) -> bool {
    let Some(t) = TRANSLATOR.get() else { return false };
    match cmd {
        AppCmd::SetTranslateKey { key } => {
            if let Err(e) = worker::save_key(&t.data_dir, &key.0) {
                log::error!("could not save the service key: {e}");
                send(Msg::Toast(state.tr("Could not save the key").into()));
            }
            if !state.settings.translate_kind.is_empty() {
                t.worker.send(Job::Remember(service(state)));
            }
            t.worker.send(Job::Pack);
        }
        AppCmd::CheckTranslateProvider => t.worker.send(Job::Check(service(state))),
        AppCmd::ListTranslateModels => t.worker.send(Job::Models(service(state))),
        AppCmd::TranslateChapter { chapter_id, dir, script, language, pages, pictures } => t.worker.send(Job::Translate(TranslateJob {
            chapter_id: *chapter_id,
            dir: PathBuf::from(dir),
            script: *script,
            language: language.clone(),
            pages: *pages as usize,
            pictures: *pictures,
            service: service(state),
        })),
        AppCmd::CancelTranslate { chapter_id } => t.worker.cancel(*chapter_id),
        _ => return false,
    }
    true
}
