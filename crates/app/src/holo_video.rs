//! Android native `holo-player` (`wgpu` Vulkan + FFmpeg MediaCodec + rav1d AV1 + AAudio + libass).

#![cfg(target_os = "android")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use holo_rtx_player::engine::{
    Ctl, Engine as HoloEngine, Frame, GiveWay, GlHost, LookCtl, Note, Options, TrackInfo, TrackKind,
    WgpuHost,
};
use jni::objects::JObject;
use jni::refs::Global;
use serde_json::{Value, json};

pub struct HoloAndroidVideo {
    engine: HoloEngine,
    source_url: String,
    audio_urls: Vec<String>,
    audio_names: Vec<String>,
    tracks: Arc<Mutex<Vec<TrackInfo>>>,
    sub_dir: PathBuf,
    sub_gen: u64,
    had_ext_sub: bool,
    last_look: (bool, bool),
    osd_visible: Arc<AtomicBool>,
    /// Kept alive across the engine's lifetime so `holo_ff_open_with_surface` always sees a valid
    /// JNI `android.view.Surface` object before taking its own GlobalRef.
    _video_surface: Option<Global<JObject<'static>>>,
}

fn language_name(code: &str) -> Option<&'static str> {
    Some(match code.to_lowercase().as_str() {
        "ja" | "jpn" | "jp" => "Japanese",
        "en" | "eng" => "English",
        "it" | "ita" => "Italian",
        "es" | "spa" => "Spanish",
        "fr" | "fre" | "fra" => "French",
        "de" | "ger" | "deu" => "German",
        "pt" | "por" => "Portuguese",
        "id" | "ind" => "Indonesian",
        "ru" | "rus" => "Russian",
        "ko" | "kor" => "Korean",
        "zh" | "chi" | "zho" => "Chinese",
        "ar" | "ara" => "Arabic",
        _ => return None,
    })
}

fn code_for_name(name: &str) -> &'static str {
    ["ja", "en", "es", "pt", "fr", "de", "it", "ru", "ar", "ko", "zh", "id", "th", "vi", "tr", "pl"]
        .into_iter()
        .find(|c| language_name(c).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .unwrap_or("")
}

fn format_tracks_json(list: &[TrackInfo], external_names: &[String]) -> String {
    let (mut tracks, mut audio, mut sub) = (Vec::new(), Value::Null, Value::Null);
    let (mut ai, mut si, mut ext) = (0i64, 0i64, 0usize);
    for t in list {
        let (id, k) = match t.kind {
            TrackKind::Audio => {
                ai += 1;
                (1000 + ai - 1, "audio")
            }
            TrackKind::Sub => {
                if t.external {
                    continue;
                }
                si += 1;
                (2000 + si - 1, "sub")
            }
        };
        let mut lang = t.lang.clone();
        let named = (k == "audio" && t.external).then(|| {
            ext += 1;
            external_names.get(ext - 1).filter(|n| !n.is_empty()).cloned()
        });
        let label = if let Some(Some(n)) = named {
            if lang.is_empty() {
                lang = code_for_name(&n).to_string();
            }
            n
        } else {
            match ((!t.title.is_empty()).then_some(t.title.as_str()), language_name(&lang)) {
                (Some(title), _) => title.to_string(),
                (None, Some(name)) => name.to_string(),
                (None, None) => format!("Track {}", if k == "audio" { ai } else { si }),
            }
        };
        if t.selected {
            if k == "audio" {
                audio = json!(id);
            } else {
                sub = json!(id);
            }
        }
        tracks.push(json!({"id": id, "kind": k, "lang": lang, "label": label}));
    }
    json!({"sub": sub, "audio": audio, "tracks": tracks}).to_string()
}

fn map_track_id(list: &[TrackInfo], subtitles: bool, app_id: i64) -> Option<i64> {
    let want = if subtitles { TrackKind::Sub } else { TrackKind::Audio };
    let base = if subtitles { 2000 } else { 1000 };
    if app_id < base {
        return None;
    }
    let pos = (app_id - base) as usize;
    list.iter()
        .filter(|t| t.kind == want && !(subtitles && t.external))
        .nth(pos)
        .map(|t| t.id)
}

fn look_options(anime4k: bool, smooth: bool, display_hz: f32) -> (Vec<(String, String)>, Vec<(String, String, String)>) {
    let mut set = Vec::new();
    let mut lists = Vec::new();
    if smooth {
        set.push(("interpolation".into(), "yes".into()));
        set.push(("video-sync".into(), "display-resample".into()));
        if display_hz > 1.0 {
            set.push(("display-fps-override".into(), format!("{display_hz:.1}")));
        }
    } else {
        set.push(("interpolation".into(), "no".into()));
        set.push(("video-sync".into(), "audio".into()));
    }
    if anime4k {
        lists.push(("glsl-shaders".into(), "set".into(), "Anime4K_Restore_CNN_S.glsl".into()));
    } else {
        lists.push(("glsl-shaders".into(), "clr".into(), String::new()));
    }
    (set, lists)
}

impl HoloAndroidVideo {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        wgpu: Option<WgpuHost>,
        video_surface: Option<Global<JObject<'static>>>,
        url: String,
        resume_ms: i64,
        audio_urls: Vec<String>,
        audio_names: Vec<String>,
        size: (u32, u32),
        sub_dir: PathBuf,
        anime4k: bool,
        smooth: bool,
        display_hz: f32,
        on_note: impl Fn(Note, Option<String>) + Send + 'static,
    ) -> Self {
        let (set, mut lists) = look_options(anime4k, smooth, display_hz);
        let kept_audio_urls: Vec<String> = audio_urls
            .into_iter()
            .map(|a| a.replace(['\n', '\r', '\0'], ""))
            .filter(|clean| !clean.is_empty())
            .collect();
        for clean in &kept_audio_urls {
            lists.push(("audio-files".into(), "append".into(), clean.clone()));
        }
        let source_url = url.clone();
        let saved_audio_names = audio_names.clone();
        let tracks = Arc::new(Mutex::new(Vec::<TrackInfo>::new()));
        let audio_names_arc = Arc::new(Mutex::new(audio_names));
        let tracks_cb = tracks.clone();
        let names_cb = audio_names_arc.clone();
        let android_surface = video_surface.as_ref().map(|g| g.as_raw() as usize);
        let osd_visible = Arc::new(AtomicBool::new(true));
        let osd_cb = osd_visible.clone();
        let direct_active_cb = Arc::new(AtomicBool::new(false));
        let last_state = Arc::new(Mutex::new((false, true, 0u32, 0u32, Instant::now() - Duration::from_secs(60))));

        let opts = Options {
            url,
            title: String::new(),
            start_ms: resume_ms.max(0),
            set,
            lists,
            rtx: None,
            quality: 0,
            vsr: false,
            hdr: None,
            frames: 0,
            mpv_lib: None,
            holo_ffmpeg_lib: None,
            size: (size.0.max(1), size.1.max(1)),
            app_scales: !anime4k,
            give_way: GiveWay::default(),
            host: GlHost {},
            wgpu,
            android_surface,
            direct_presenter: None,
        };

        let engine = HoloEngine::start(opts, move |note| {
            match &note {
                Note::DirectOverlay { active, .. } => {
                    direct_active_cb.store(*active, Ordering::Release);
                }
                Note::State { playing, buffering, w, h, .. } => {
                    let mut st = last_state.lock().unwrap();
                    let status_changed = st.0 != *playing || st.1 != *buffering || st.2 != *w || st.3 != *h;
                    let direct = direct_active_cb.load(Ordering::Acquire);
                    let osd = osd_cb.load(Ordering::Acquire);
                    if direct && *playing && !*buffering && !osd && !status_changed {
                        // In passive direct-overlay mode with OSD hidden, avoid waking the
                        // `nice=-8` render thread 5x/sec; forward once every 15s for DB resume save.
                        if st.4.elapsed() < Duration::from_secs(15) {
                            return;
                        }
                    }
                    *st = (*playing, *buffering, *w, *h, Instant::now());
                }
                _ => {}
            }
            let tracks_json = if let Note::Tracks(ref list) = note {
                *tracks_cb.lock().unwrap() = list.clone();
                let names = names_cb.lock().unwrap();
                Some(format_tracks_json(list, &names))
            } else {
                None
            };
            on_note(note, tracks_json);
        });

        Self {
            engine,
            source_url,
            audio_urls: kept_audio_urls,
            audio_names: saved_audio_names,
            tracks,
            sub_dir,
            sub_gen: u64::MAX,
            had_ext_sub: false,
            last_look: (anime4k, smooth),
            osd_visible,
            _video_surface: video_surface,
        }
    }

    pub fn set_osd_visible(&self, visible: bool) {
        self.osd_visible.store(visible, Ordering::Release);
    }

    pub fn uses_direct_surface(&self) -> bool {
        self._video_surface.is_some()
    }

    pub fn audio_names(&self) -> &[String] {
        &self.audio_names
    }

    pub fn source_url(&self) -> &str {
        &self.source_url
    }

    /// Source video frame rate in Hz (e.g. 23.976, 30.0, 60.0), or 0.0 until known.
    pub fn fps(&self) -> f32 {
        self.engine.fps()
    }

    pub fn audio_urls(&self) -> &[String] {
        &self.audio_urls
    }

    pub fn take_frame(&self) -> Option<Frame> {
        self.engine.take_frame()
    }

    pub fn give_back(&self, rgba: Vec<u8>) {
        self.engine.give_back(rgba);
    }

    pub fn give_back_yuv(&self, yuv: std::sync::Arc<holo_rtx_player::engine::YuvFrame>) {
        self.engine.give_back_yuv(yuv);
    }

    pub fn pause(&self, paused: bool) {
        self.engine.send(Ctl::Pause(paused));
    }

    pub fn seek(&self, ms: i64) {
        self.engine.send(Ctl::Seek(ms.max(0)));
    }

    pub fn speed(&self, speed: f32) {
        self.engine.send(Ctl::Speed(speed));
    }

    pub fn volume(&self, volume: f32) {
        self.engine.send(Ctl::Volume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_background(&self, bg: bool) {
        self.engine.send(Ctl::Background(bg));
    }

    pub fn set_size(&self, w: u32, h: u32) {
        self.engine.send(Ctl::Size(w.max(1), h.max(1)));
    }

    pub fn select_track(&self, subtitles: bool, id: Option<i64>) {
        let kind = if subtitles { TrackKind::Sub } else { TrackKind::Audio };
        let eng_id = id.and_then(|app_id| {
            let list = self.tracks.lock().unwrap();
            map_track_id(&list, subtitles, app_id)
        });
        self.engine.send(Ctl::Track(kind, eng_id));
    }

    pub fn sync_look(&mut self, anime4k: bool, smooth: bool, display_hz: f32) {
        if self.last_look == (anime4k, smooth) {
            return;
        }
        self.last_look = (anime4k, smooth);
        let (set, lists) = look_options(anime4k, smooth, display_hz);
        self.engine.send(Ctl::Look(LookCtl {
            set,
            lists,
            vsr: false,
            frames: 0,
            hdr: None,
            app_scales: !anime4k,
        }));
    }

    pub fn sync_subtitle(&mut self, sub_gen: u64, text: Option<&str>) {
        if self.sub_gen == sub_gen {
            return;
        }
        self.sub_gen = sub_gen;
        match text {
            Some(txt) if !txt.trim().is_empty() => {
                if let Ok(path) = write_sub_file(&self.sub_dir, txt, sub_gen) {
                    self.had_ext_sub = true;
                    self.engine.send(Ctl::Subtitle(Some(path)));
                }
            }
            _ => {
                if self.had_ext_sub {
                    self.had_ext_sub = false;
                    self.engine.send(Ctl::Subtitle(None));
                }
            }
        }
    }
}

fn write_sub_file(dir: &Path, text: &str, sub_gen: u64) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let start = text.trim_start_matches('\u{feff}').trim_start();
    let ext = if start.contains("[Script Info]") || start.contains("[V4+ Styles]") {
        "ass"
    } else if start.starts_with("WEBVTT") {
        "vtt"
    } else {
        "srt"
    };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with("holo-sub-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let path = dir.join(format!("holo-sub-{sub_gen}.{ext}"));
    std::fs::write(&path, text)?;
    Ok(path)
}

impl Drop for HoloAndroidVideo {
    fn drop(&mut self) {
        self.engine.send(Ctl::Stop);
    }
}
