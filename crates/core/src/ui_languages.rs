//! Which languages of sources and extensions to show. One list, chosen on its
//! own page from every language in use, saved with the settings. An empty list
//! means every language.

use super::*;

/// Height of one line on the language page.
/// A one-line row: the same height on every list (`ROW_MIN_ONE_DP`).
pub const LANG_ROW_H: f32 = super::glass_parts::ROW_MIN_ONE_DP;

/// One line of the language page. `code` is None for "All languages".
#[derive(Clone, Debug, PartialEq)]
pub struct LangRow {
    pub code: Option<String>,
    pub name: String,
    /// Sources and extensions in that language.
    pub count: usize,
    pub selected: bool,
}

/// The language's name in English, or its code when it is not a common one.
pub fn language_name(code: &str) -> String {
    let name = match code.to_ascii_lowercase().as_str() {
        "all" => "Multiple languages",
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "zh-hans" => "Chinese (Simplified)",
        "zh-hant" => "Chinese (Traditional)",
        "id" => "Indonesian",
        "es" => "Spanish",
        "es-419" => "Spanish (Latin America)",
        "pt" => "Portuguese",
        "pt-br" => "Portuguese (Brazil)",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        "ru" => "Russian",
        "uk" => "Ukrainian",
        "pl" => "Polish",
        "tr" => "Turkish",
        "ar" => "Arabic",
        "th" => "Thai",
        "vi" => "Vietnamese",
        "ms" => "Malay",
        "fil" | "tl" => "Filipino",
        "hi" => "Hindi",
        "bn" => "Bengali",
        "fa" => "Persian",
        "he" => "Hebrew",
        "nl" => "Dutch",
        "sv" => "Swedish",
        "no" | "nb" => "Norwegian",
        "da" => "Danish",
        "fi" => "Finnish",
        "cs" => "Czech",
        "cv" => "Chuvash",
        "hu" => "Hungarian",
        "ro" => "Romanian",
        "bg" => "Bulgarian",
        "el" => "Greek",
        "ca" => "Catalan",
        "my" => "Burmese",
        "mn" => "Mongolian",
        "ka" => "Georgian",
        "kk" => "Kazakh",
        "lt" => "Lithuanian",
        "lv" => "Latvian",
        "et" => "Estonian",
        "sr" => "Serbian",
        "hr" => "Croatian",
        "sk" => "Slovak",
        "sl" => "Slovenian",
        "ta" => "Tamil",
        "te" => "Telugu",
        "ur" => "Urdu",
        "jv" => "Javanese",
        "af" => "Afrikaans",
        "az" => "Azerbaijani",
        "eo" => "Esperanto",
        "eu" => "Basque",
        "gl" => "Galician",
        "hy" => "Armenian",
        "is" => "Icelandic",
        "km" => "Khmer",
        "lo" => "Lao",
        "mk" => "Macedonian",
        "ml" => "Malayalam",
        "mr" => "Marathi",
        "ne" => "Nepali",
        "pa" => "Punjabi",
        "si" => "Sinhala",
        "sq" => "Albanian",
        "sw" => "Swahili",
        "uz" => "Uzbek",
        "be" => "Belarusian",
        "bs" => "Bosnian",
        "ga" => "Irish",
        "cy" => "Welsh",
        "la" => "Latin",
        "ky" => "Kyrgyz",
        "tg" => "Tajik",
        "tk" => "Turkmen",
        "ps" => "Pashto",
        "am" => "Amharic",
        "so" => "Somali",
        "yo" => "Yoruba",
        "zu" => "Zulu",
        "ha" => "Hausa",
        "ig" => "Igbo",
        "kn" => "Kannada",
        "gu" => "Gujarati",
        "or" => "Odia",
        "as" => "Assamese",
        "sd" => "Sindhi",
        "ku" => "Kurdish",
        "ckb" => "Central Kurdish",
        "ti" => "Tigrinya",
        "ceb" => "Cebuano",
        "haw" => "Hawaiian",
        "hmn" => "Hmong",
        "ht" => "Haitian Creole",
        "lb" => "Luxembourgish",
        "mg" => "Malagasy",
        "mi" => "Maori",
        "mt" => "Maltese",
        "ny" => "Chichewa",
        "sm" => "Samoan",
        "sn" => "Shona",
        "st" => "Sesotho",
        "su" => "Sundanese",
        "xh" => "Xhosa",
        "yi" => "Yiddish",
        "fo" => "Faroese",
        "co" => "Corsican",
        "fy" => "Frisian",
        "gd" => "Scottish Gaelic",
        "pt-pt" => "Portuguese (Portugal)",
        "ja-ro" => "Japanese (romanised)",
        "ko-ro" => "Korean (romanised)",
        "zh-ro" => "Chinese (romanised)",
        "es-la" => "Spanish (Latin America)",
        "zh-tw" => "Chinese (Taiwan)",
        "zh-hk" => "Chinese (Hong Kong)",
        "zh-cn" => "Chinese (China)",
        "other" => "Other",
        "none" => "None",
        "local" => "Local",
        _ => return code.to_ascii_uppercase(),
    };
    name.to_string()
}

/// Generic/language-neutral codes (`all`, `none`, `other`, `multi`, `und`, empty)
/// that stay included alongside any chosen languages; only explicit differing
/// languages (e.g. `es`, `fr`) are excluded.
pub fn is_generic_lang(lang: &str) -> bool {
    let l = lang.trim();
    l.is_empty()
        || l.eq_ignore_ascii_case("all")
        || l.eq_ignore_ascii_case("none")
        || l.eq_ignore_ascii_case("other")
        || l.eq_ignore_ascii_case("multi")
        || l.eq_ignore_ascii_case("und")
}

/// Text size (dp) of the language chip in the search header, and how far (dp) its right
/// edge sits from the window's (the magnifier is to its right). Both chip sizes are the
/// Chip size of the text scale (13).
pub const LANG_CHIP_EM: f32 = 13.0;
pub const LANG_CHIP_RIGHT: f32 = 62.0;
/// Text size (dp) of the language chip above the search results.
pub const LANG_RESULTS_CHIP_EM: f32 = 13.0;

impl AppState {
    /// Whether something in language `lang` is shown.
    pub fn lang_ok(&self, lang: &str) -> bool {
        let langs = &self.settings.source_langs;
        langs.is_empty()
            || is_generic_lang(lang)
            || langs.iter().any(|l| l.eq_ignore_ascii_case(lang))
    }

    /// "All", "EN", or "EN +2" for the button that opens the page.
    pub fn lang_label(&self) -> String {
        let langs: Vec<&String> = self.settings.source_langs.iter().filter(|l| *l != "all").collect();
        match langs.as_slice() {
            [] if self.settings.source_langs.is_empty() => self.tr("All").into(),
            [] => self.tr("Multi").into(),
            [one] => one.to_ascii_uppercase(),
            [first, rest @ ..] => format!("{} +{}", first.to_ascii_uppercase(), rest.len()),
        }
    }

    /// "Language: …" as the chips show it.
    pub fn lang_chip_text(&self) -> String {
        crate::i18n::interpolate(self.tr("Language: {languages}"), &[("languages", &self.lang_label())])
    }

    /// About how wide (dp) the language chip is with text `em` dp tall: the chips are
    /// drawn to fit their words, so "EN +2" or "ZH-HANT" grows the chip rather than
    /// being cut. Errs wide; it only decides where a tap lands.
    pub fn lang_chip_dp(&self, em: f32) -> f32 {
        // "Language: " is about five letter-heights wide; the codes are capitals.
        let code = self.lang_label().chars().count() as f32;
        (5.0 + code * 0.72) * em + 20.0
    }

    pub fn open_language_picker(&mut self) {
        self.close_inline_search();
        self.langs_changed = false;
        self.lang_query.clear();
        self.push_screen(Screen::Languages);
    }

    /// Every language the installed sources and the repo's extensions use.
    pub fn language_rows(&self) -> Vec<LangRow> {
        let kind = self.kind();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for s in self.sources.iter().filter(|s| s.kind == kind && !s.is_local) {
            *counts.entry(s.lang.to_ascii_lowercase()).or_default() += 1;
        }
        for e in self.repo_extensions.iter().filter(|e| e.kind == kind && e.installed_code == 0) {
            *counts.entry(e.lang.to_ascii_lowercase()).or_default() += 1;
        }
        // The first choice and the ones ticked before All stay listed whatever is installed, so ticking
        // All never takes a language off the page.
        let always = ["en", "all"].map(String::from);
        for l in self.settings.source_langs.iter().chain(&self.settings.source_langs_before_all).chain(&always) {
            counts.entry(l.clone()).or_default();
        }
        let mut rows: Vec<LangRow> = counts
            .into_iter()
            .filter(|(code, _)| !code.is_empty())
            .map(|(code, count)| LangRow {
                // With All ticked every language is covered by it.
                selected: self.settings.source_langs.is_empty() || self.settings.source_langs.contains(&code),
                name: language_name(&code),
                code: Some(code),
                count,
            })
            .collect();
        rows.sort_by(|a, b| b.selected.cmp(&a.selected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        let q = self.lang_query.trim().to_lowercase();
        if !q.is_empty() {
            rows.retain(|r| r.name.to_lowercase().contains(&q) || r.code.as_deref().is_some_and(|c| c == q));
            rows.sort_by_key(|r| r.code.as_deref() != Some(q.as_str()));
            return rows;
        }
        let total = self.sources.iter().filter(|s| s.kind == kind && !s.is_local).count();
        rows.insert(
            0,
            LangRow { code: None, name: "All languages".into(), count: total, selected: self.settings.source_langs.is_empty() },
        );
        rows
    }

    /// Tick or untick a language; None is "All languages" (ticking it again unticks it).
    pub fn toggle_language(&mut self, code: Option<&str>, db: &MangaDb) {
        let langs = &mut self.settings.source_langs;
        match code {
            None if langs.is_empty() => {
                // Unticking All: the languages ticked before it, or the first choice.
                let before = std::mem::take(&mut self.settings.source_langs_before_all);
                *langs = if before.is_empty() { vec!["en".into(), "all".into()] } else { before };
            }
            None => {
                self.settings.source_langs_before_all = std::mem::take(langs);
            }
            Some(c) => {
                let c = c.to_ascii_lowercase();
                if let Some(i) = langs.iter().position(|l| *l == c) {
                    langs.remove(i);
                    if langs.is_empty() {
                        // Unticking the last one would silently mean "all"; keep it.
                        langs.push(c);
                        return;
                    }
                } else {
                    langs.push(c);
                }
            }
        }
        self.langs_changed = true;
        self.ext_view_cache = None;
        let _ = db.save_settings(&self.settings);
    }

    pub(super) fn handle_languages_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        let rel = y - self.subpage_list_top() + self.scroll_y;
        let rows = self.language_rows();
        let Some(i) = self.deep_hit(x, rel, rows.len(), LANG_ROW_H * self.density) else { return };
        if let Some(row) = rows.get(i).cloned() {
            self.toggle_language(row.code.as_deref(), db);
        }
    }

    /// Back from the language page: a search underneath runs again.
    pub(super) fn after_languages_closed(&mut self) {
        if !std::mem::take(&mut self.langs_changed) {
            return;
        }
        self.scroll_y = 0.0;
        match self.screen {
            Screen::GlobalSearch if !self.global_query.is_empty() => {
                let q = self.global_query.clone();
                self.start_global_search(q);
            }
            Screen::MigrateSearch if !self.migrate_query.is_empty() => {
                let q = self.migrate_query.clone();
                self.run_migrate_search(q);
            }
            _ => {}
        }
    }
}
