//! Only app-owned messages go through this API. Never translate rendered content,
//! extension data, user input, or a string used as an action identifier.
use crate::ui::AppState;
include!(concat!(env!("OUT_DIR"), "/languages.rs"));

/// Resolve an app-owned message outside a view, for example in a background task.
pub fn translate<'a>(lang: &str, english: &'a str) -> &'a str {
    lookup(lang, english).unwrap_or(english)
}

/// Substitute named slots once. A title or query can itself contain braces.
pub fn interpolate(mut template: &str, values: &[(&str, &str)]) -> String {
    let mut text = String::with_capacity(template.len());
    while let Some((prefix, rest)) = template.split_once('{') {
        let Some((key, tail)) = rest.split_once('}') else { break };
        text.push_str(prefix);
        if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
            text.push_str(value);
        } else {
            text.push_str(&template[prefix.len()..template.len() - tail.len()]);
        }
        template = tail;
    }
    text.push_str(template);
    text
}

impl AppState {
    pub fn ui_language(&self) -> &str {
        if self.settings.app_language.is_empty() {
            &self.system_lang
        } else {
            &self.settings.app_language
        }
    }

    pub fn tr<'a>(&self, english: &'a str) -> &'a str {
        translate(self.ui_language(), english)
    }

    pub fn language_label(&self) -> &str {
        LANGUAGES
            .iter()
            .find(|(code, _)| *code == self.settings.app_language)
            .map_or_else(|| self.tr("System default"), |(_, name)| *name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MangaDb;
    use crate::model::Look;
    use crate::ui::{AppearanceRow, Choice, MainTab, MoreRow, SettingsSection};

    #[test]
    fn native_dialogs_receive_the_active_catalog_without_metadata() {
        let messages: serde_json::Value = serde_json::from_str(native_messages("id")).unwrap();
        for key in ["Couldn't load this chapter", "The site did not answer in time."] {
            assert_eq!(messages[key], lookup("id", key).unwrap());
        }
        assert!(messages.get("@name").is_none());
        assert_eq!(native_messages("en"), "{}");
        assert_eq!(native_messages("zz"), "{}");
    }

    #[test]
    fn formatting_does_not_rewrite_user_text() {
        assert_eq!(
            interpolate("{query} · {site} {other}", &[("query", "{site}"), ("site", "Manga")]),
            "{site} · Manga {other}"
        );
    }

    #[test]
    fn follows_device_and_falls_back_per_message() {
        let mut st = AppState::new(1.0);
        for locale in ["id_ID.UTF-8", "ID-id", "in"] {
            st.on_system_look(false, locale);
            assert_eq!(st.drawn_tab_label(MainTab::Library), Some("Koleksi"));
            assert_eq!(st.setup_step_text(2, 5), "Langkah 2 dari 5");
            assert_eq!(st.tr("Untranslated"), "Untranslated");
        }
        st.on_system_look(false, "zz-ZZ");
        assert_eq!(st.drawn_tab_label(MainTab::Library), Some("Library"));
    }

    #[test]
    fn appearance_choice_persists_and_refreshes_cached_rows() {
        let db = MangaDb::open_in_memory().unwrap();
        for (desktop, look) in [
            (false, Look::Classic),
            (false, Look::Modern),
            (true, Look::Classic),
            (true, Look::Modern),
        ] {
            let mut st = AppState::new(1.0);
            st.desktop = desktop;
            st.settings.look = look;
            let sources = st.settings.source_langs.clone();
            let row = st
                .appearance_rows()
                .iter()
                .position(|r| *r == AppearanceRow::Language)
                .unwrap();
            assert_eq!(
                st.setting_choice_at(SettingsSection::Appearance, row),
                Some(Choice::Language)
            );
            let settings = |st: &AppState| {
                st.more_infos()
                    .iter()
                    .find(|r| r.row == MoreRow::Settings)
                    .unwrap()
                    .title
            };
            assert_eq!(settings(&st), "Settings");
            let (names, selected) = st.choice_options(Choice::Language);
            assert_eq!(selected, 0);
            let index = names
                .iter()
                .position(|name| name == "Bahasa Indonesia")
                .unwrap();
            st.apply_choice(Choice::Language, index, &db);
            st.settings = db.load_settings();
            assert_eq!(st.settings.app_language, "id");
            assert_eq!(st.appearance_row_words(row).0, "Bahasa aplikasi");
            assert_eq!(
                st.settings_rows(SettingsSection::Appearance)[row].0,
                "Bahasa aplikasi"
            );
            assert_eq!(settings(&st), "Pengaturan");
            assert_eq!(st.settings.source_langs, sources);
            st.on_system_look(true, "id-ID");
            st.apply_choice(Choice::Language, 1, &db);
            assert_eq!(settings(&st), "Settings");
            st.apply_choice(Choice::Language, 0, &db);
            assert!(db.load_settings().app_language.is_empty());
            assert_eq!(settings(&st), "Pengaturan");
        }
    }
}
