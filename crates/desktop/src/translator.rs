//! Chapter translation on the desktop: the phone's translation worker, fed the app's
//! commands, with its reports handed back as messages. The models come from the desktop
//! pack (tl_pack), which runs on the processor.

use crate::host::{Msg, Sender};
use crate::tl_pack;
use holo_translate::worker::{self, Job, Real, Service, TranslateJob, Worker};
use manga_core::ui::{AppCmd, AppState};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Models are closed after this long with nothing to translate.
const IDLE: Duration = Duration::from_secs(120);

pub struct Translator {
    worker: Worker,
    data: PathBuf,
    send: Sender,
}

fn service(state: &AppState) -> Service {
    let s = &state.settings;
    Service { kind: s.translate_kind.clone(), address: s.translate_address.clone(), model: s.translate_model.clone(), effort: s.translate_effort.clone() }
}

/// Where the downloaded models live.
pub fn pack_dir(data: &Path) -> PathBuf {
    data.join("translate")
}

impl Translator {
    pub fn start(data: &Path, state: &AppState, send: Sender) -> Translator {
        let events = send.clone();
        let worker = Worker::spawn(data.to_path_buf(), Real::new(pack_dir(data)), IDLE, move |e| events(Msg::Translate(e)));
        if !state.settings.translate_kind.is_empty() {
            worker.send(Job::Remember(service(state)));
        }
        worker.send(Job::Pack);
        Translator { worker, data: data.to_path_buf(), send }
    }

    /// Asks the worker to report the pack again, after it was downloaded.
    pub fn pack_changed(&self) {
        self.worker.send(Job::Pack);
    }

    /// Handles a translation command. False for every other command.
    pub fn handle(&self, cmd: &AppCmd, state: &AppState) -> bool {
        match cmd {
            AppCmd::SetTranslateKey { key } => {
                if let Err(e) = worker::save_key(&self.data, &key.0) {
                    log::error!("couldn't save the service key: {e}");
                    (self.send)(Msg::Toast("Couldn't save the key".into()));
                }
                if !state.settings.translate_kind.is_empty() {
                    self.worker.send(Job::Remember(service(state)));
                }
                self.worker.send(Job::Pack);
            }
            AppCmd::CheckTranslateProvider => self.worker.send(Job::Check(service(state))),
            AppCmd::ListTranslateModels => self.worker.send(Job::Models(service(state))),
            AppCmd::TranslateChapter { chapter_id, dir, script, language, pages, pictures } => self.worker.send(Job::Translate(TranslateJob {
                chapter_id: *chapter_id,
                dir: PathBuf::from(dir),
                script: *script,
                language: language.clone(),
                pages: *pages as usize,
                pictures: *pictures,
                service: service(state),
            })),
            AppCmd::CancelTranslate { chapter_id } => self.worker.cancel(*chapter_id),
            AppCmd::DownloadTranslatePack { langs } => {
                let (dir, langs, send) = (pack_dir(&self.data), langs.clone(), self.send.clone());
                std::thread::spawn(move || {
                    let fetch = |name: &str| -> Result<Box<dyn std::io::Read>, String> {
                        let resp = ureq::get(&format!("{}{name}", tl_pack::BASE)).call().map_err(|e| e.to_string())?;
                        Ok(Box::new(resp.into_body().into_reader()))
                    };
                    let say = |t: String| send(Msg::Toast(t));
                    let msg = tl_pack::download(&dir, &langs, &fetch, &say).unwrap_or_else(|e| e);
                    send(Msg::TranslatePackChanged);
                    send(Msg::Toast(msg));
                });
            }
            AppCmd::DeleteTranslatePack => {
                tl_pack::delete(&pack_dir(&self.data));
                self.worker.send(Job::Pack);
                (self.send)(Msg::Toast("Translation pack deleted".into()));
            }
            // The phone shows these in its notification shade; the desktop has the Translations page.
            AppCmd::TranslateNotice { .. } | AppCmd::TranslateNoticeGone { .. } => {}
            _ => return false,
        }
        true
    }
}
