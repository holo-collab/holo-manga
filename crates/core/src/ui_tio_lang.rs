//! The Torrentio add-on's languages: the words on a version's row, hiding versions in languages
//! that were not chosen, the three language settings and their lists, and starting a video on the
//! chosen sound and subtitles. The add-on works the marks out of the listing; the app only reads
//! the three fields it sends (`languages`, `audio_kind`, `sub_languages`). With those absent every
//! rule here does nothing.

use super::*;
use crate::player::{FileTrack, TrackKind, VideoOption};

/// Languages the app can name: (two-letter code, three-letter forms, name). The lists the person
/// chooses from are the first sixteen of `CHOOSABLE`; the rest only give a row its words.
const LANGS: &[(&str, &[&str], &str)] = &[
    ("ar", &["ara"], "Arabic"),
    ("bg", &["bul"], "Bulgarian"),
    ("cs", &["ces", "cze"], "Czech"),
    ("da", &["dan"], "Danish"),
    ("de", &["deu", "ger"], "German"),
    ("el", &["ell", "gre"], "Greek"),
    ("en", &["eng"], "English"),
    ("es", &["spa"], "Spanish"),
    ("fi", &["fin"], "Finnish"),
    ("fr", &["fra", "fre"], "French"),
    ("he", &["heb"], "Hebrew"),
    ("hi", &["hin"], "Hindi"),
    ("hr", &["hrv"], "Croatian"),
    ("hu", &["hun"], "Hungarian"),
    ("id", &["ind"], "Indonesian"),
    ("it", &["ita"], "Italian"),
    ("ja", &["jpn"], "Japanese"),
    ("ko", &["kor"], "Korean"),
    ("ms", &["msa", "may"], "Malay"),
    ("nl", &["nld", "dut"], "Dutch"),
    ("no", &["nor", "nob"], "Norwegian"),
    ("pl", &["pol"], "Polish"),
    ("pt", &["por"], "Portuguese"),
    ("ro", &["ron", "rum"], "Romanian"),
    ("ru", &["rus"], "Russian"),
    ("sr", &["srp"], "Serbian"),
    ("sv", &["swe"], "Swedish"),
    ("th", &["tha"], "Thai"),
    ("tr", &["tur"], "Turkish"),
    ("uk", &["ukr"], "Ukrainian"),
    ("vi", &["vie"], "Vietnamese"),
    ("zh", &["zho", "chi", "cmn"], "Chinese"),
];

/// The big languages the lists offer, in alphabetical order of their names.
pub const CHOOSABLE: [&str; 16] = ["ar", "zh", "en", "fr", "de", "hi", "id", "it", "ja", "ko", "pt", "ru", "es", "th", "tr", "vi"];

/// A row's id for "Show N hidden versions" (not a version).
pub(crate) const SHOW_HIDDEN_IDX: usize = usize::MAX;
pub const OWN_CHOICE: &str = "The video's own choice";
/// The same, as a settings row says it in its narrow value column.
pub const OWN_CHOICE_SHORT: &str = "Video's own";
pub const ALL_LANGUAGES: &str = "All languages";
const NOTE_ALL_SHOWN: &str = "None are in your languages. All are shown.";

/// The language's name in English; a code the app does not know shows in capitals.
pub fn language_words(code: &str) -> String {
    let c = code.trim().to_ascii_lowercase();
    LANGS.iter().find(|l| l.0 == c).map_or_else(|| c.to_ascii_uppercase(), |l| l.2.to_string())
}

/// The two-letter code a file's track tag stands for ("jpn", "ja-JP", "fre"), or None for no
/// tag, "und" and tags the app does not know.
pub fn track_language_code(tag: &str) -> Option<&'static str> {
    let t = tag.trim().to_ascii_lowercase();
    let base = t.split(['-', '_']).next().unwrap_or("");
    let base = if base == "jp" { "ja" } else { base };
    LANGS.iter().find(|l| l.0 == base || l.1.contains(&base)).map(|l| l.0)
}

fn codes(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in list {
        let c = c.trim().to_ascii_lowercase();
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// What a version's row says about its language: one or two named ("Japanese + English"), three
/// or more "Multi (N)"; none marked but the audio dual or multi: "Dual audio" / "Multi audio";
/// nothing known: nothing.
pub fn row_language_text(langs: &[String], audio_kind: &str) -> String {
    let l = codes(langs);
    match l.len() {
        0 => match audio_kind {
            "dual" => "Dual audio".to_string(),
            "multi" => "Multi audio".to_string(),
            _ => String::new(),
        },
        1 | 2 => l.iter().map(|c| language_words(c)).collect::<Vec<_>>().join(" + "),
        n => format!("Multi ({n})"),
    }
}

/// The two lines of a version's row: the language joins the first line when `fits` says that
/// line stays in the row, otherwise it opens the second line, before the release name.
pub fn place_language(title: &str, lang: &str, detail: &str, fits: &dyn Fn(&str) -> bool) -> (String, String) {
    if lang.is_empty() {
        return (title.to_string(), detail.to_string());
    }
    let joined = format!("{title} · {lang}");
    if fits(&joined) {
        (joined, detail.to_string())
    } else if detail.is_empty() {
        (title.to_string(), lang.to_string())
    } else {
        (title.to_string(), format!("{lang} · {detail}"))
    }
}

/// A version is hidden only when languages are ticked, it has at least one marked spoken
/// language, and none of them is ticked.
pub fn version_hidden(langs: &[String], ticked: &[String]) -> bool {
    if ticked.is_empty() {
        return false;
    }
    let l = codes(langs);
    !l.is_empty() && !l.iter().any(|c| ticked.iter().any(|t| t.eq_ignore_ascii_case(c)))
}

/// The track a video should start on: the first track of `kind` in the language `wanted` (a
/// two-letter code), matched on the track's tag in its two- and three-letter forms. For subtitles
/// a full track beats "Signs and songs" of the same language. None when the file has none.
pub fn start_track(tracks: &[FileTrack], kind: TrackKind, wanted: &str) -> Option<i64> {
    let w = track_language_code(wanted)?;
    let mut found = tracks.iter().filter(|t| t.kind == kind && track_language_code(&t.lang) == Some(w));
    let first = found.next()?;
    let plain = |t: &FileTrack| {
        let l = t.label.to_ascii_lowercase();
        !(l.contains("sign") || l.contains("song"))
    };
    if kind == TrackKind::Sub && !plain(first) {
        return Some(found.find(|t| plain(t)).unwrap_or(first).id);
    }
    Some(first.id)
}

/// Which of the three lists is open over the add-on's settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LangPick {
    Show,
    Sound,
    Subs,
}

impl LangPick {
    fn title(self) -> &'static str {
        match self {
            LangPick::Show => "Show versions in",
            LangPick::Sound => "Sound starts in",
            LangPick::Subs => "Subtitles start in",
        }
    }
}

pub const ROW_SHOW: &str = "Show versions in";
pub(crate) const ROW_SOUND: &str = "Sound starts in";
pub(crate) const ROW_SUBS: &str = "Subtitles start in";

impl AppState {
    /// The languages ticked in "Show versions in", as codes.
    pub(crate) fn ticked_languages(&self) -> Vec<String> {
        self.settings.torrentio_show_langs.split(',').map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()).collect()
    }

    /// The three rows of the settings page: the name, the grey line, the value.
    pub(crate) fn tio_language_rows(&self) -> Vec<(&'static str, String, SetRowKind)> {
        let s = &self.settings;
        let ticked = self.ticked_languages();
        let show = match ticked.len() {
            0 => ALL_LANGUAGES.to_string(),
            // The value column is narrow: one name fits, more are counted (the list names them).
            1 => language_words(&ticked[0]),
            n => format!("{n} languages"),
        };
        let one = |code: &str, off: bool| {
            if code.is_empty() {
                OWN_CHOICE_SHORT.to_string()
            } else if off && code == "off" {
                "Off".to_string()
            } else {
                language_words(code)
            }
        };
        vec![
            (ROW_SHOW, "Versions with no language marked always show.".to_string(), SetRowKind::Value(show)),
            (ROW_SOUND, "Only when the video has a sound track in it.".to_string(), SetRowKind::Value(one(&s.torrentio_sound_lang, false))),
            (ROW_SUBS, "Only when the video has subtitles in it.".to_string(), SetRowKind::Value(one(&s.torrentio_sub_lang, true))),
        ]
    }

    /// The rows of the list that is open, with the title and the count line.
    fn lang_pick_list(&self, which: LangPick) -> JumpList {
        let s = &self.settings;
        let row = |idx: usize, name: String, on: bool| JumpRow { idx, name, sub: String::new(), read: false, current: on, downloaded: false, heading: false, lang: String::new() };
        let ticked = self.ticked_languages();
        let mut rows = Vec::new();
        let mut count = String::new();
        match which {
            LangPick::Show => {
                rows.push(row(0, ALL_LANGUAGES.into(), ticked.is_empty()));
                for (i, c) in CHOOSABLE.iter().enumerate() {
                    rows.push(row(i + 1, language_words(c), ticked.iter().any(|t| t == c)));
                }
                if !ticked.is_empty() {
                    count = format!("{} chosen", ticked.len());
                }
            }
            LangPick::Sound | LangPick::Subs => {
                let cur = if which == LangPick::Sound { &s.torrentio_sound_lang } else { &s.torrentio_sub_lang };
                rows.push(row(0, OWN_CHOICE.into(), cur.is_empty()));
                let mut at = 1;
                if which == LangPick::Subs {
                    rows.push(row(1, "Off".into(), cur == "off"));
                    at = 2;
                }
                for (i, c) in CHOOSABLE.iter().enumerate() {
                    rows.push(row(i + at, language_words(c), cur == c));
                }
            }
        }
        // Only a list with one choice marks its row as "the open one" (the scroll goes to it);
        // the ticks of the many-choice list are plain marks.
        let current = if which == LangPick::Show { None } else { rows.iter().position(|r| r.current) };
        JumpList { rows, title: which.title(), count, current, versions: false, subs: false, waiting: None, note: false }
    }

    /// A row of the settings page that opens one of the lists. True when it was one.
    pub fn on_language_row(&mut self, title: &str) -> bool {
        let which = match title {
            ROW_SHOW => LangPick::Show,
            ROW_SOUND => LangPick::Sound,
            ROW_SUBS => LangPick::Subs,
            _ => return false,
        };
        self.close_jump_list();
        self.lang_pick = Some(which);
        let list = self.lang_pick_list(which);
        self.open_jump_with(list);
        self.needs_redraw = true;
        true
    }

    /// A tap on a row of the open language list. Many-choice list: ticks or unticks and stays;
    /// the others set the one language and close.
    pub(crate) fn lang_pick_row(&mut self, idx: usize, db: &MangaDb) {
        let Some(which) = self.lang_pick else { return };
        match which {
            LangPick::Show => {
                if idx == 0 {
                    self.settings.torrentio_show_langs.clear();
                } else if let Some(c) = CHOOSABLE.get(idx - 1) {
                    let mut t = self.ticked_languages();
                    if let Some(p) = t.iter().position(|x| x == c) {
                        t.remove(p);
                    } else {
                        t.push(c.to_string());
                    }
                    // Kept in the list's order.
                    let order: Vec<&str> = CHOOSABLE.to_vec();
                    t.sort_by_key(|x| order.iter().position(|o| o == x).unwrap_or(usize::MAX));
                    self.settings.torrentio_show_langs = t.join(",");
                }
                let _ = db.save_settings(&self.settings);
                let keep = self.jump_scroll;
                let list = self.lang_pick_list(which);
                self.open_jump_with(list);
                self.jump_scroll = keep.clamp(0.0, self.jump_max_scroll());
            }
            LangPick::Sound | LangPick::Subs => {
                let subs = which == LangPick::Subs;
                let at = if subs { 2 } else { 1 };
                let value = match idx {
                    0 => String::new(),
                    1 if subs => "off".to_string(),
                    i => CHOOSABLE.get(i - at).map(|c| c.to_string()).unwrap_or_default(),
                };
                if subs { self.settings.torrentio_sub_lang = value } else { self.settings.torrentio_sound_lang = value }
                let _ = db.save_settings(&self.settings);
                self.close_jump_list();
            }
        }
        self.needs_redraw = true;
    }

    /// The rows, the count line and the hidden count for a list of versions: `items` are
    /// (place in the whole list, version, is it the playing one). Hidden ones are left out,
    /// and a last row offers them; the playing one is never hidden. Nothing left to show: every
    /// version, under a one-line note.
    pub(crate) fn version_rows_for(&self, items: &[(usize, &VideoOption, bool)]) -> (Vec<JumpRow>, String) {
        let ticked = self.ticked_languages();
        let hide = |v: &VideoOption, cur: bool| !self.versions_show_all && !cur && version_hidden(&v.languages, &ticked);
        let hidden = items.iter().filter(|(_, v, c)| hide(v, *c)).count();
        let total = items.len();
        let all_gone = total > 0 && hidden == total;
        let row = |(idx, v, cur): &(usize, &VideoOption, bool)| JumpRow {
            idx: *idx,
            name: v.title.clone(),
            sub: v.detail.clone(),
            read: false,
            current: *cur,
            downloaded: false,
            heading: false,
            lang: row_language_text(&v.languages, &v.audio_kind),
        };
        let mut rows: Vec<JumpRow> = Vec::new();
        let unit = |n: usize| format!("{n} version{}", if n == 1 { "" } else { "s" });
        let mut count = unit(total);
        if all_gone {
            rows.push(JumpRow { idx: 0, name: NOTE_ALL_SHOWN.into(), sub: String::new(), read: false, current: false, downloaded: false, heading: true, lang: String::new() });
            rows.extend(items.iter().map(row));
        } else {
            rows.extend(items.iter().filter(|(_, v, c)| !hide(v, *c)).map(row));
            if hidden > 0 {
                count = format!("{count} · {hidden} hidden");
                rows.push(JumpRow {
                    idx: SHOW_HIDDEN_IDX,
                    name: format!("Show {hidden} hidden version{}", if hidden == 1 { "" } else { "s" }),
                    sub: String::new(),
                    read: false,
                    current: false,
                    downloaded: false,
                    heading: false,
                    lang: String::new(),
                });
            }
        }
        (rows, count)
    }

    /// "Show N hidden versions" was pressed: they all show, in their places, until the panel
    /// is put away.
    pub(crate) fn show_hidden_versions(&mut self) {
        let keep = self.jump_scroll;
        self.versions_show_all = true;
        if self.pre_pick.is_some() {
            self.show_pre_pick();
        } else {
            self.open_versions_list();
        }
        self.jump_scroll = keep.clamp(0.0, self.jump_max_scroll());
        self.needs_redraw = true;
    }

    /// The panel is the one over the page for a pick or a language list (not the player's own).
    pub(crate) fn over_page_pick(&self) -> bool {
        self.pre_pick.is_some() || self.lang_pick.is_some()
    }

    /// The video's tracks became known: an add-on video starts on the chosen sound and
    /// subtitles, once; what the person picks by hand is never changed. (sound, subtitles) as
    /// the settings hold them, or empty for an ordinary site's video.
    pub(crate) fn start_languages(&self) -> (String, String) {
        let addon = self.player.as_ref().is_some_and(|p| p.torrent_hash.is_some() || p.current_video().is_some_and(|v| Self::is_addon_token(&v.token)));
        if addon { (self.settings.torrentio_sound_lang.clone(), self.settings.torrentio_sub_lang.clone()) } else { Default::default() }
    }
}
