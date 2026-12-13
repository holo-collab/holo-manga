//! Subtitle and spoken-language tracks inside the playing file. The player's subtitle button lists
//! them with the separate subtitle files a source hands over, and picking one sends it to the
//! player (`AppCmd::SetFileTrack`). The list is the episode list's own panel holding other rows
//! (a sheet on an upright phone, hung under its button on wide screens), so the shared list part
//! draws it and the measuring test walks it as `ModalKind::Subtitles`.
//!
//! The player (mpv on computers, ExoPlayer on the phone) says what the file holds
//! (`on_file_tracks`). On the phone the app draws the subtitle itself: the player hands over the
//! text of the cue on screen (`on_cue_text`) and it goes where a fetched subtitle's text goes.

use super::*;
use crate::player::{FileTrack, TrackKind};

/// The grey line of a subtitle the player cannot draw.
const CANT_SHOW: &str = "Can't be shown";

/// A cue lasts as long as the video: the player says when it ends (an empty cue).
const CUE_FOREVER: &str = "1\n00:00:00,000 --> 99:59:59,000\n";

/// What one line of the list does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SubAct {
    Off,
    /// A subtitle file the source handed over (index into the video's `subtitles`).
    Fetched(usize),
    /// A subtitle track inside the file (index into `file_tracks`).
    FileSub(usize),
    /// A subtitle track inside the file that cannot be drawn (a picture): listed, never chosen.
    FileSubNoShow(usize),
    /// A sound track inside the file (index into `file_tracks`).
    FileSound(usize),
}

/// One line of the subtitle list.
#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleRow {
    pub name: String,
    /// The grey line under the name; empty when the name says it all.
    pub detail: String,
    pub current: bool,
}

/// The language a file tags a track with, in words. None for no tag or "und".
fn language_name(code: &str) -> Option<String> {
    let c = code.trim().to_ascii_lowercase();
    let base = c.split(['-', '_']).next().unwrap_or("");
    let name = match base {
        "" | "und" | "mis" | "zxx" => return None,
        "eng" | "en" => "English",
        "jpn" | "ja" | "jp" => "Japanese",
        "spa" | "es" => "Spanish",
        "fre" | "fra" | "fr" => "French",
        "ger" | "deu" | "de" => "German",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "rus" | "ru" => "Russian",
        "chi" | "zho" | "zh" | "cmn" => "Chinese",
        "kor" | "ko" => "Korean",
        "ara" | "ar" => "Arabic",
        "hin" | "hi" => "Hindi",
        "tha" | "th" => "Thai",
        "ind" | "id" => "Indonesian",
        "may" | "msa" | "ms" => "Malay",
        "vie" | "vi" => "Vietnamese",
        "tur" | "tr" => "Turkish",
        "pol" | "pl" => "Polish",
        "dut" | "nld" | "nl" => "Dutch",
        "swe" | "sv" => "Swedish",
        "fil" | "tl" => "Filipino",
        "ukr" | "uk" => "Ukrainian",
        "cze" | "ces" | "cs" => "Czech",
        "gre" | "ell" | "el" => "Greek",
        "heb" | "he" => "Hebrew",
        "rum" | "ron" | "ro" => "Romanian",
        "hun" | "hu" => "Hungarian",
        // A source that names the language in words ("Japanese") is shown as it wrote it.
        _ if c.len() > 3 && c.chars().all(|ch| ch.is_ascii_alphabetic() || ch == ' ') => {
            return Some(code.trim().chars().next().map(|f| f.to_uppercase().collect::<String>() + &code.trim()[f.len_utf8()..]).unwrap_or_default());
        }
        other => return Some(other.to_ascii_uppercase()),
    };
    Some(name.to_string())
}

impl AppState {
    /// The file holds a choice: a subtitle track, or two or more sound tracks.
    pub(crate) fn player_file_has_choices(&self) -> bool {
        self.player.as_ref().is_some_and(|p| {
            p.file_tracks.iter().any(|t| t.kind == TrackKind::Sub) || p.file_tracks.iter().filter(|t| t.kind == TrackKind::Audio).count() >= 2
        })
    }

    /// The lines of the list, each with what picking it does. A grey second line is there only
    /// when it tells something: where a subtitle comes from while the list holds both the
    /// source's files and the file's own tracks, and a track's own title.
    fn subtitle_acts(&self) -> Vec<(SubAct, SubtitleRow)> {
        let Some(p) = self.player.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        let fetched_on = p.sub_track.is_some();
        let fetched: &[crate::player::Track] = p.current_video().map_or(&[], |v| v.subtitles.as_slice());
        let own = p.file_tracks.iter().filter(|t| t.kind == TrackKind::Sub).count();
        let both = !fetched.is_empty() && own > 0;
        out.push((SubAct::Off, SubtitleRow { name: "Off".into(), detail: String::new(), current: !fetched_on && p.file_sub.is_none() }));
        for (i, t) in fetched.iter().enumerate() {
            let name = if t.lang.is_empty() { format!("Track {}", i + 1) } else { t.lang.clone() };
            let detail = if both { "Subtitle file".to_string() } else { String::new() };
            out.push((SubAct::Fetched(i), SubtitleRow { name, detail, current: p.sub_track == Some(i) }));
        }
        let mut nth = 0;
        for (i, t) in p.file_tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Sub) {
            nth += 1;
            let name = language_name(&t.lang).unwrap_or_else(|| format!("Track {nth}"));
            if !t.can_show {
                let detail = if t.label.is_empty() { CANT_SHOW.to_string() } else { format!("{CANT_SHOW} · {}", t.label) };
                out.push((SubAct::FileSubNoShow(i), SubtitleRow { name, detail, current: false }));
                continue;
            }
            let detail = match (both, t.label.is_empty()) {
                (true, true) => "In the video".to_string(),
                (true, false) => format!("In the video · {}", t.label),
                (false, _) => t.label.clone(),
            };
            out.push((SubAct::FileSub(i), SubtitleRow { name, detail, current: !fetched_on && p.file_sub == Some(t.id) }));
        }
        let sounds = p.file_tracks.iter().filter(|t| t.kind == TrackKind::Audio).count();
        if sounds >= 2 {
            let mut nth = 0;
            for (i, t) in p.file_tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Audio) {
                nth += 1;
                let name = language_name(&t.lang).unwrap_or_else(|| format!("Sound {nth}"));
                out.push((SubAct::FileSound(i), SubtitleRow { name, detail: t.label.clone(), current: p.file_audio == Some(t.id) }));
            }
        }
        out
    }

    /// The lines of the subtitle list in order: Off, the source's own files, the file's subtitle
    /// tracks, then the file's spoken languages (only when it has two or more).
    pub fn subtitle_rows(&self) -> Vec<SubtitleRow> {
        self.subtitle_acts().into_iter().map(|(_, r)| r).collect()
    }

    /// Opens the subtitle list (the playing choice in view).
    pub fn open_subtitles_list(&mut self) {
        let acts = self.subtitle_acts();
        let (subs, hidden, sounds) = (
            acts.iter().filter(|(a, _)| matches!(a, SubAct::Fetched(_) | SubAct::FileSub(_))).count(),
            acts.iter().filter(|(a, _)| matches!(a, SubAct::FileSubNoShow(_))).count(),
            acts.iter().filter(|(a, _)| matches!(a, SubAct::FileSound(_))).count(),
        );
        // Nothing to choose from: say so on the video (the player draws no toast), rather than open a list that holds only "Off".
        if subs + hidden + sounds == 0 {
            self.on_player_note("This video has no subtitles");
            return;
        }
        // Two sections (subtitles, spoken languages) get a heading each; a list of subtitles
        // alone is already titled by the panel. A heading is a row that is not a choice.
        let two = sounds > 0;
        let heading = |name: &str| JumpRow { idx: 0, name: name.into(), sub: String::new(), read: false, current: false, downloaded: false, heading: true, lang: String::new() };
        let mut rows = Vec::new();
        if two {
            rows.push(heading("Subtitles"));
        }
        let mut sound_started = false;
        for (i, (act, r)) in acts.into_iter().enumerate() {
            if two && !sound_started && matches!(act, SubAct::FileSound(_)) {
                sound_started = true;
                rows.push(heading("Spoken language"));
            }
            rows.push(JumpRow { idx: i, name: r.name, sub: r.detail, read: false, current: r.current, downloaded: false, heading: false, lang: String::new() });
        }
        let current = rows.iter().position(|r| r.current);
        let mut count = match (subs, hidden) {
            (0, 0) => "No subtitles".to_string(),
            (0, _) => "None can be shown".to_string(),
            (1, _) => "1 subtitle".to_string(),
            (n, _) => format!("{n} subtitles"),
        };
        if sounds > 0 {
            count.push_str(&format!(" · {sounds} languages"));
        }
        // With two sections the panel's title says both; its first heading is then not a twin of it.
        let title = if two { "Subtitles and sound" } else { "Subtitles" };
        self.open_jump_with(JumpList { rows, title, count, current, versions: false, subs: true, waiting: None, note: false });
    }

    /// The subtitle list is what is open.
    pub fn subtitles_open(&self) -> bool {
        self.jump_rows().is_some_and(|l| l.subs)
    }

    /// A line of the list was picked.
    pub fn pick_subtitle_row(&mut self, i: usize) {
        let Some((act, row)) = self.subtitle_acts().into_iter().nth(i) else { return };
        let now = self.clock_ms;
        match act {
            SubAct::Off => {
                self.file_sub_choice(None);
                self.player_set_subs(None, now);
            }
            SubAct::Fetched(t) => {
                self.file_sub_choice(None);
                self.player_set_subs(Some(t), now);
            }
            SubAct::FileSubNoShow(_) => {
                self.on_player_note(&format!("The {} subtitle can't be shown: it is a picture or a kind this phone cannot read", row.name));
            }
            SubAct::FileSub(ix) => {
                let Some(id) = self.player.as_ref().and_then(|p| p.file_tracks.get(ix)).map(|t| t.id) else { return };
                // The source's own file gives way: its text is taken off the picture.
                if let Some(p) = self.player.as_mut() {
                    if p.sub_track.is_some() || p.sub_text.is_some() {
                        p.sub_track = None;
                        p.sub_text = None;
                        p.sub_gen += 1;
                    }
                    p.osd_until = now + 3_500;
                }
                self.file_sub_choice(Some(id));
                self.toast(&crate::i18n::interpolate(self.tr("Subtitles: {name}"), &[("name", &row.name)]));
            }
            SubAct::FileSound(ix) => {
                let Some(p) = self.player.as_mut() else { return };
                let Some(id) = p.file_tracks.get(ix).map(|t| t.id) else { return };
                p.file_audio = Some(id);
                p.file_audio_decided = true;
                p.osd_until = now + 3_500;
                self.cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Audio, id: Some(id) });
                self.toast(&crate::i18n::interpolate(self.tr("Language: {name}"), &[("name", &row.name)]));
            }
        }
        self.needs_redraw = true;
    }

    /// The file's subtitle track now shown (None = none of its own): the player is told when that
    /// is a change, and the cue on screen goes with the track that was.
    fn file_sub_choice(&mut self, id: Option<i64>) {
        let Some(p) = self.player.as_mut() else { return };
        let was = p.file_sub;
        p.file_sub = id;
        p.file_sub_decided = true;
        if was != id {
            self.cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Sub, id });
        }
        if id.is_none()
            && was.is_some()
            && let Some(p) = self.player.as_mut()
            && p.sub_text.take().is_some()
        {
            p.sub_gen += 1;
        }
    }

    /// The player says what the file holds, and which of those it shows and plays now.
    pub fn on_file_tracks(&mut self, tracks: Vec<FileTrack>, sub: Option<i64>, audio: Option<i64>) {
        let setting_on = self.settings.player_subs_on;
        let (want_sound, want_subs) = self.start_languages();
        let Some(p) = self.player.as_mut() else { return };
        let had = p.file_tracks.clone();
        let (had_sub, had_audio) = (p.file_sub, p.file_audio);
        p.file_tracks = tracks;
        // A subtitle that cannot be drawn is never the one on, even when the player picked it.
        let has = |p: &crate::player::PlayerState, kind, id: Option<i64>| id.is_some_and(|id| p.file_tracks.iter().any(|t| t.kind == kind && t.id == id && t.can_show));
        // Until the person chooses, what the player picked by itself stands.
        if !p.file_sub_decided {
            p.file_sub = sub.filter(|&id| has(p, TrackKind::Sub, Some(id)));
        } else if !has(p, TrackKind::Sub, p.file_sub) {
            p.file_sub = None;
        }
        if !p.file_audio_decided {
            p.file_audio = audio.filter(|&id| has(p, TrackKind::Audio, Some(id)));
        } else if !has(p, TrackKind::Audio, p.file_audio) {
            p.file_audio = None;
        }
        let mut cmds = Vec::new();
        // A file the source handed over, chosen, is the one shown: the player lets go of its own.
        if p.sub_track.is_some() && p.file_sub.is_some() {
            p.file_sub = None;
            cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Sub, id: None });
        }
        // An add-on video starts on the chosen sound and subtitles, once (the person's own pick
        // is never undone: a pick by hand sets "decided"). A language the file lacks changes nothing.
        if !p.file_audio_decided
            && !want_sound.is_empty()
            && let Some(id) = crate::ui::start_track(&p.file_tracks, TrackKind::Audio, &want_sound)
        {
            p.file_audio = Some(id);
            p.file_audio_decided = true;
            if audio != Some(id) {
                cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Audio, id: Some(id) });
            }
        }
        if !p.file_sub_decided && p.sub_track.is_none() && !p.file_tracks.is_empty() && !want_subs.is_empty() {
            let shown: Vec<FileTrack> = p.file_tracks.iter().filter(|t| t.can_show).cloned().collect();
            let pick = if want_subs == "off" { Some(None) } else { crate::ui::start_track(&shown, TrackKind::Sub, &want_subs).map(Some) };
            if let Some(id) = pick {
                p.file_sub_decided = true;
                if p.file_sub != id || sub != id {
                    cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Sub, id });
                }
                p.file_sub = id;
            }
        }
        // The setting "Subtitles by default": a full track in the language before a forced (signs
        // only) one, once. The player's own pick stands unless it is none or a signs-only track.
        if setting_on && !p.file_sub_decided && p.sub_track.is_none() {
            let signs = |p: &crate::player::PlayerState, id: Option<i64>| id.is_none_or(|id| p.file_tracks.iter().any(|t| t.kind == TrackKind::Sub && t.id == id && crate::player::is_signs_only(&format!("{} {}", t.label, t.lang))));
            let audio_lang = p.file_audio.and_then(|id| p.file_tracks.iter().find(|t| t.kind == TrackKind::Audio && t.id == id)).map(|t| t.lang.clone());
            let wanted = if want_subs == "off" { String::new() } else { want_subs.clone() };
            if signs(p, p.file_sub)
                && let Some(pick) = crate::player::default_file_sub(&p.file_tracks, &wanted, audio_lang.as_deref())
                && p.file_sub != Some(pick)
            {
                p.file_sub = Some(pick);
                p.file_sub_decided = true;
                cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Sub, id: Some(pick) });
            }
        }
        // A player that started again (another picture setting) comes back with its own picks:
        // what the person chose is put back. The same call is harmless when it is already so.
        if p.file_sub_decided && sub != p.file_sub && !(p.file_sub.is_none() && sub.is_none()) && !cmds.iter().any(|c| matches!(c, AppCmd::SetFileTrack { kind: TrackKind::Sub, .. })) {
            cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Sub, id: p.file_sub });
        }
        if p.file_audio_decided && p.file_audio.is_some() && audio != p.file_audio {
            cmds.push(AppCmd::SetFileTrack { kind: TrackKind::Audio, id: p.file_audio });
        }
        if p.file_sub.is_none() && had_sub.is_some() && p.sub_text.take().is_some() {
            p.sub_gen += 1;
        }
        let changed = had != p.file_tracks || had_sub != p.file_sub || had_audio != p.file_audio;
        self.cmds.extend(cmds);
        if changed {
            self.needs_redraw = true;
        }
    }

    /// The phone's player says it as JSON: `{"sub":id|null,"audio":id|null,"tracks":[{"id","kind"
    /// ("sub"|"audio"),"lang","label"}]}`. Anything else is read as a file with no tracks.
    pub fn on_file_tracks_json(&mut self, json: &str) {
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let tracks = v["tracks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let kind = match t["kind"].as_str()? {
                            "sub" => TrackKind::Sub,
                            "audio" => TrackKind::Audio,
                            _ => return None,
                        };
                        Some(FileTrack {
                            id: t["id"].as_i64()?,
                            kind,
                            lang: t["lang"].as_str().unwrap_or("").to_string(),
                            label: t["label"].as_str().unwrap_or("").to_string(),
                            can_show: t["show"].as_bool().unwrap_or(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.on_file_tracks(tracks, v["sub"].as_i64(), v["audio"].as_i64());
    }

    /// The phone's player hands over the cue on screen (None when there is none). It is drawn by
    /// the same code that draws a fetched subtitle: its text is made into a one-cue subtitle that
    /// lasts until the next call.
    pub fn on_cue_text(&mut self, text: Option<String>) {
        let Some(p) = self.player.as_mut() else { return };
        let wanted = text
            .filter(|_| p.file_sub.is_some() && p.sub_track.is_none())
            .and_then(|t| {
                if t.starts_with("[Script Info]") {
                    Some(t)
                } else {
                    let cleaned = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
                    (!cleaned.is_empty()).then(|| format!("{CUE_FOREVER}{cleaned}\n"))
                }
            });
        if p.sub_text != wanted {
            p.sub_text = wanted;
            p.sub_gen += 1;
            self.needs_redraw = true;
        }
    }
}
