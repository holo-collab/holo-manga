//! Chapter translation on iPhone: the shared worker (`holo_translate::worker`), fed the app's
//! commands, its reports handed back as messages. The models are the desktop pack (ONNX files
//! downloaded into the app's data folder) and run on the phone's graphics chip through
//! holo-infer, as on the desktop. Translation only runs while the app is in front: the
//! graphics chip is not the app's to use in the background.

use crate::host::{AddonNews, Msg};
use holo_packfile::{self as tl_pack, Stop};
use holo_translate::worker::{self, Job, Real, Service, TranslateJob, Worker};
use manga_core::addons::Addon;
use manga_core::ui::{AppCmd, AppState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Models are closed after this long with nothing to translate.
const IDLE: Duration = Duration::from_secs(120);

pub type Say = Arc<dyn Fn(Msg) + Send + Sync>;

pub struct Translator {
    worker: Worker,
    data: PathBuf,
    downloads: PathBuf,
    send: Say,
    /// Cancel for the pack download going now.
    stop: Arc<Stop>,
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
    pub fn new(data: &Path, downloads: &Path, send: Say) -> Translator {
        let events = send.clone();
        let worker = Worker::spawn(data.to_path_buf(), Real::new(pack_dir(data)), IDLE, move |e| events(Msg::Translate(e)));
        Translator { worker, data: data.to_path_buf(), downloads: downloads.to_path_buf(), send, stop: Arc::new(Stop::default()) }
    }

    /// Once the settings are known: the service is looked up now, the pack reported, and what
    /// the pack takes on disk told.
    pub fn start(&self, state: &AppState) {
        if !state.settings.translate_kind.is_empty() {
            self.worker.send(Job::Remember(service(state)));
        }
        self.worker.send(Job::Pack);
        let (data, send) = (self.data.clone(), self.send.clone());
        let _ = std::thread::Builder::new().name("tl-disk".into()).spawn(move || {
            holo_ext_js::stream::set_thread_qos(true);
            send(Msg::Addon(AddonNews::Disk(Addon::TranslationPack, tl_pack::dir_bytes(&pack_dir(&data)))));
        });
    }

    pub fn pack_changed(&self) {
        self.worker.send(Job::Pack);
    }

    /// Handles a translation command. False for every other command.
    pub fn handle(&self, cmd: &AppCmd, state: &AppState) -> bool {
        match cmd {
            AppCmd::SetTranslateKey { key } => {
                if let Err(e) = worker::save_key(&self.data, &key.0) {
                    log::error!("couldn't save the service key: {e}");
                    (self.send)(Msg::Toast(state.tr("Couldn't save the key").into()));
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
                // The app's container moves when it is updated: the chapter is found again under the downloads folder as it is now.
                dir: crate::paths::rebase_download(dir, &self.downloads),
                script: *script,
                language: language.clone(),
                pages: *pages as usize,
                pictures: *pictures,
                service: service(state),
            })),
            AppCmd::CancelTranslate { chapter_id } => self.worker.cancel(*chapter_id),
            AppCmd::DownloadTranslatePack { langs } => {
                let (data, langs, send, stop) = (self.data.clone(), langs.clone(), self.send.clone(), self.stop.clone());
                stop.clear();
                let _ = std::thread::Builder::new().name("tl-pack".into()).spawn(move || {
                    holo_ext_js::stream::set_thread_qos(true);
                    let fetch = |name: &str| -> Result<Box<dyn std::io::Read>, String> {
                        let resp = ureq::get(&format!("{}{name}", tl_pack::BASE)).call().map_err(|e| e.to_string())?;
                        Ok(Box::new(resp.into_body().into_reader()))
                    };
                    let say = |done: u64, total: u64| send(Msg::Addon(AddonNews::Progress { addon: Addon::TranslationPack, done, total }));
                    let news = match tl_pack::download(&pack_dir(&data), &langs, &fetch, &say, &stop) {
                        Ok(_) => AddonNews::Done(Addon::TranslationPack),
                        Err(e) if e == tl_pack::CANCELLED => AddonNews::Cancelled(Addon::TranslationPack),
                        Err(e) => AddonNews::Failed(Addon::TranslationPack, e),
                    };
                    send(Msg::TranslatePackChanged);
                    send(Msg::Addon(news));
                    send(Msg::Addon(AddonNews::Disk(Addon::TranslationPack, tl_pack::dir_bytes(&pack_dir(&data)))));
                });
            }
            AppCmd::CancelAddon(Addon::TranslationPack) => self.stop.press(),
            AppCmd::DeleteTranslatePack => {
                tl_pack::delete(&pack_dir(&self.data));
                self.worker.send(Job::Pack);
                (self.send)(Msg::Addon(AddonNews::Deleted(Addon::TranslationPack)));
            }
            // The phone cannot show a notice while it is not in front.
            AppCmd::TranslateNotice { .. } | AppCmd::TranslateNoticeGone { .. } => {}
            _ => return false,
        }
        true
    }
}
