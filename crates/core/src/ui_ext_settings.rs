//! An extension's own settings page, as the extension describes it: the rows of its preference
//! screen drawn with the app's own settings rows (a switch, a value with its chevron, a pick
//! list, headings over groups). A platform that runs extensions in the app (iPhone) answers
//! `OpenSourceSettings` with `on_source_settings`; every change goes back as
//! `SetSourceSetting`, and the screen the extension then gives replaces the rows.

use super::*;
use serde_json::{Value, json};

/// The name of the text box asking for a setting's value.
pub const EXT_TEXT_TITLE_FALLBACK: &str = "Value";

#[derive(Clone, Debug, PartialEq)]
pub struct ExtSettingRow {
    /// group, info, switch, list, multi or text.
    pub kind: String,
    pub key: String,
    pub title: String,
    pub summary: String,
    pub enabled: bool,
    pub value: Value,
    /// For lists: what is shown, and what is stored.
    pub entries: Vec<String>,
    pub values: Vec<String>,
}

/// The page that is open: whose settings, the rows, and which multi-choice row is open as its
/// own list of switches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtSettings {
    pub source_id: i64,
    pub title: String,
    pub rows: Vec<ExtSettingRow>,
    pub multi: Option<usize>,
    /// The text row the box on screen is asking about.
    pub typing: Option<usize>,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The rows the extension's `settings` answer holds.
pub fn parse_ext_rows(json: &str) -> Vec<ExtSettingRow> {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    rows.iter()
        .map(|o| ExtSettingRow {
            kind: o["kind"].as_str().unwrap_or("info").to_string(),
            key: o["key"].as_str().unwrap_or("").to_string(),
            title: o["title"].as_str().unwrap_or("").to_string(),
            summary: o["summary"].as_str().unwrap_or("").to_string(),
            enabled: o["enabled"].as_bool().unwrap_or(true),
            value: o["value"].clone(),
            entries: strings(&o["entries"]),
            values: strings(&o["values"]),
        })
        .collect()
}

impl ExtSettingRow {
    /// Whether a tap on the row changes something.
    pub fn is_setting(&self) -> bool {
        self.enabled && !self.key.is_empty() && matches!(self.kind.as_str(), "switch" | "list" | "multi" | "text")
    }

    fn chosen(&self) -> Vec<String> {
        strings(&self.value)
    }

    /// The value as the person reads it at the row's end.
    pub fn shown_value(&self) -> String {
        match self.kind.as_str() {
            "list" => {
                let now = self.value.as_str().unwrap_or("");
                self.values.iter().position(|v| v == now).and_then(|i| self.entries.get(i)).cloned().unwrap_or_else(|| now.to_string())
            }
            "multi" => {
                let on = self.chosen();
                let names: Vec<&str> = self.values.iter().enumerate().filter(|(_, v)| on.contains(v)).filter_map(|(i, _)| self.entries.get(i).map(|e| e.as_str())).collect();
                names.join(", ")
            }
            "text" => self.value.as_str().unwrap_or("").to_string(),
            _ => String::new(),
        }
    }

    /// Whether entry `i` is the one chosen (list) or ticked (multi).
    pub fn is_on(&self, i: usize) -> bool {
        let Some(v) = self.values.get(i) else { return false };
        if self.kind == "multi" { self.chosen().contains(v) } else { self.value.as_str() == Some(v.as_str()) }
    }

    /// The stored values of a multi-choice row once entry `i` is flipped, in the order the
    /// extension listed them, as the new value.
    fn flipped_entry(&self, i: usize) -> Option<Value> {
        let tapped = self.values.get(i)?;
        let on = self.chosen();
        let next: Vec<&String> = self.values.iter().filter(|v| on.contains(v) != (*v == tapped)).collect();
        Some(json!(next))
    }
}

impl AppState {
    /// An extension's settings arrived (the first time, or again after a change). A screen with
    /// no rows opens nothing and says so.
    pub fn on_source_settings(&mut self, source_id: i64, title: &str, json: &str) {
        let rows = parse_ext_rows(json);
        let open = matches!(self.screen, Screen::SettingsSub(SettingsSection::Extension)) && self.ext_settings.as_ref().is_some_and(|e| e.source_id == source_id);
        if open {
            if let Some(e) = self.ext_settings.as_mut() {
                e.multi = e.multi.filter(|i| rows.get(*i).is_some_and(|r| r.kind == "multi"));
                e.rows = rows;
            }
            return;
        }
        if rows.is_empty() {
            self.toast(self.tr("No settings"));
            return;
        }
        self.ext_settings = Some(ExtSettings { source_id, title: title.to_string(), rows, ..Default::default() });
        self.choice_menu = None;
        self.push_screen(Screen::SettingsSub(SettingsSection::Extension));
    }

    /// The page's name: the source's, or the multi-choice row that is open.
    pub fn ext_settings_title(&self) -> String {
        let Some(e) = self.ext_settings.as_ref() else { return "Settings".into() };
        match e.multi.and_then(|i| e.rows.get(i)) {
            Some(r) => r.title.clone(),
            None => e.title.clone(),
        }
    }

    /// The rows of the page as settings rows: the name, the grey line, the end.
    pub(crate) fn ext_settings_rows(&self) -> Vec<(String, String, SetRowKind)> {
        let Some(e) = self.ext_settings.as_ref() else { return Vec::new() };
        if let Some(r) = e.multi.and_then(|i| e.rows.get(i)) {
            return r.entries.iter().enumerate().map(|(i, name)| (name.clone(), String::new(), SetRowKind::Toggle(r.is_on(i)))).collect();
        }
        e.rows
            .iter()
            .map(|r| {
                let kind = match r.kind.as_str() {
                    "group" => SetRowKind::Heading,
                    "switch" => SetRowKind::Toggle(r.value.as_bool() == Some(true)),
                    "list" | "multi" | "text" => SetRowKind::Value(r.shown_value()),
                    _ => SetRowKind::Info,
                };
                (r.title.clone(), if r.kind == "group" { String::new() } else { r.summary.clone() }, kind)
            })
            .collect()
    }

    /// Whether row `idx` does something when tapped.
    pub(crate) fn ext_settings_row_acts(&self, idx: usize) -> bool {
        let Some(e) = self.ext_settings.as_ref() else { return false };
        match e.multi.and_then(|i| e.rows.get(i)) {
            Some(r) => r.enabled && idx < r.entries.len(),
            None => e.rows.get(idx).is_some_and(|r| r.is_setting()),
        }
    }

    /// The list a row opens, if it is a pick list.
    pub(crate) fn ext_settings_choice_at(&self, idx: usize) -> Option<Choice> {
        let e = self.ext_settings.as_ref()?;
        (e.multi.is_none() && e.rows.get(idx).is_some_and(|r| r.kind == "list" && r.is_setting())).then_some(Choice::ExtList(idx))
    }

    pub(crate) fn ext_choice_options(&self, idx: usize) -> (Vec<String>, usize) {
        let Some(r) = self.ext_settings.as_ref().and_then(|e| e.rows.get(idx)) else { return (Vec::new(), usize::MAX) };
        (r.entries.clone(), (0..r.entries.len()).find(|i| r.is_on(*i)).unwrap_or(usize::MAX))
    }

    fn change_ext_setting(&mut self, idx: usize, value: Value) {
        let Some(e) = self.ext_settings.as_mut() else { return };
        let Some(r) = e.rows.get_mut(idx) else { return };
        r.value = value.clone();
        self.cmds.push(AppCmd::SetSourceSetting { source_id: e.source_id, key: r.key.clone(), value_json: value.to_string() });
    }

    /// A pick from a list row.
    pub(crate) fn apply_ext_choice(&mut self, idx: usize, i: usize) {
        let Some(v) = self.ext_settings.as_ref().and_then(|e| e.rows.get(idx)).and_then(|r| r.values.get(i).cloned()) else { return };
        self.change_ext_setting(idx, json!(v));
    }

    /// A tap on row `idx` of the page.
    pub(crate) fn on_ext_setting_row(&mut self, idx: usize) {
        if !self.ext_settings_row_acts(idx) {
            return;
        }
        let Some(e) = self.ext_settings.as_ref() else { return };
        if let Some(open) = e.multi {
            let Some(next) = e.rows.get(open).and_then(|r| r.flipped_entry(idx)) else { return };
            self.change_ext_setting(open, next);
            return;
        }
        let Some(r) = e.rows.get(idx).cloned() else { return };
        match r.kind.as_str() {
            "switch" => self.change_ext_setting(idx, json!(r.value.as_bool() != Some(true))),
            "multi" => {
                if let Some(e) = self.ext_settings.as_mut() {
                    e.multi = Some(idx);
                }
                self.scroll_y = 0.0;
            }
            "text" => {
                if let Some(e) = self.ext_settings.as_mut() {
                    e.typing = Some(idx);
                }
                let title = if r.title.is_empty() { EXT_TEXT_TITLE_FALLBACK.to_string() } else { r.title.clone() };
                self.cmds.push(AppCmd::ShowTextPrompt { kind: PROMPT_EXT_SETTING, title, hint: String::new(), initial: r.value.as_str().unwrap_or("").to_string() });
            }
            _ => {}
        }
    }

    /// The text typed for the row that asked (an empty answer is a real one).
    pub(crate) fn on_ext_setting_typed(&mut self, text: &str) {
        let Some(idx) = self.ext_settings.as_mut().and_then(|e| e.typing.take()) else { return };
        self.change_ext_setting(idx, json!(text));
    }

    /// Back from an open multi-choice list to the page. True when it did.
    pub(crate) fn ext_settings_back(&mut self) -> bool {
        if !matches!(self.screen, Screen::SettingsSub(SettingsSection::Extension)) {
            return false;
        }
        match self.ext_settings.as_mut() {
            Some(e) if e.multi.is_some() => {
                e.multi = None;
                self.scroll_y = 0.0;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MangaDb;

    const D: f32 = 3.0;
    const SCREEN: &str = r#"[{"kind":"group","title":"Images"},{"kind":"switch","key":"saver","title":"Data saver","value":false},{"kind":"list","key":"q","title":"Quality","value":"high","entries":["High","Low"],"values":["high","low"]},{"kind":"group","title":"Account"},{"kind":"text","key":"u","title":"Name","value":"ann"},{"kind":"multi","key":"l","title":"Languages","value":["en"],"entries":["English","Japanese","French"],"values":["en","ja","fr"]},{"kind":"info","title":"Version","summary":"1.2"},{"kind":"switch","key":"x","title":"Locked","enabled":false,"value":false}]"#;

    fn open(look: Look) -> (MangaDb, AppState) {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(D);
        st.width = 360.0 * D;
        st.height = 2400.0;
        st.settings.look = look;
        st.settings.setup_done = true;
        st.settings.new_look_note_seen = true;
        st.screen = Screen::Main(MainTab::More);
        st.on_source_settings(5, "Stub", SCREEN);
        st.cmds.clear();
        (db, st)
    }

    fn tap_row(st: &mut AppState, db: &MangaDb, i: usize, t: u64) {
        let sec = SettingsSection::Extension;
        let r = st.settings_row_rect(sec, i);
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        st.on_touch(0, x, y, t, db);
        st.on_touch(2, x, y, t + 40, db);
    }

    fn sent(st: &AppState) -> Vec<(String, String)> {
        st.cmds.iter().filter_map(|c| if let AppCmd::SetSourceSetting { key, value_json, .. } = c { Some((key.clone(), value_json.clone())) } else { None }).collect()
    }

    #[test]
    fn the_page_is_the_apps_own_settings_rows_with_the_groups_as_headings() {
        for look in [Look::Modern, Look::Classic] {
            let (_db, st) = open(look);
            assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Extension));
            assert_eq!(st.ext_settings_title(), "Stub");
            let rows = st.settings_rows(SettingsSection::Extension);
            let kinds: Vec<&SetRowKind> = rows.iter().map(|r| &r.2).collect();
            assert!(matches!(kinds[0], SetRowKind::Heading) && matches!(kinds[3], SetRowKind::Heading));
            assert_eq!(*kinds[1], SetRowKind::Toggle(false), "a real switch for on/off");
            assert_eq!(*kinds[2], SetRowKind::Value("High".into()), "the value, with the chevron");
            assert_eq!(*kinds[5], SetRowKind::Value("English".into()));
            assert_eq!(*kinds[6], SetRowKind::Info);
            assert_eq!(rows[0].0, "Images");
            // The heading is a label, not a row: it never acts, and a switch that is off for good does not either.
            let sec = SettingsSection::Extension;
            assert!(!st.settings_row_acts(sec, 0) && !st.settings_row_acts(sec, 6) && !st.settings_row_acts(sec, 7));
            assert!(st.settings_row_acts(sec, 1) && st.settings_row_acts(sec, 2) && st.settings_row_acts(sec, 4));
            // Layout: the heading has room for its label, and the rows after it are lower than the page's top.
            let lay = st.settings_sub_layout(sec);
            assert!(lay[0].1 > 0.0 && lay[1].0 == lay[0].1 && lay[3].1 > lay[0].1, "a later heading has a gap above it, the first none: {lay:?}");
        }
    }

    #[test]
    fn a_switch_flips_on_a_tap_and_goes_to_the_module() {
        let (db, mut st) = open(Look::Modern);
        tap_row(&mut st, &db, 1, 1000);
        assert_eq!(sent(&st), vec![("saver".to_string(), "true".to_string())]);
        assert_eq!(st.settings_rows(SettingsSection::Extension)[1].2, SetRowKind::Toggle(true), "drawn on at once");
        // The module's answer (the screen again) replaces the rows.
        st.on_source_settings(5, "Stub", &SCREEN.replace(r#""value":false},{"kind":"list""#, r#""value":true},{"kind":"list""#));
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Extension), "the page stays, it is not opened twice");
        assert_eq!(st.back_stack.len(), 1);
    }

    #[test]
    fn a_list_row_opens_its_choices_and_a_pick_is_sent() {
        let (db, mut st) = open(Look::Modern);
        tap_row(&mut st, &db, 2, 2000);
        assert!(matches!(st.choice_menu, Some((Choice::ExtList(2), _))), "{:?}", st.choice_menu.map(|c| c.0));
        let (labels, cur) = st.choice_options(Choice::ExtList(2));
        assert_eq!(labels, ["High", "Low"]);
        assert_eq!(cur, 0);
        st.apply_choice(Choice::ExtList(2), 1, &db);
        assert_eq!(sent(&st), vec![("q".to_string(), "\"low\"".to_string())]);
        assert_eq!(st.settings_rows(SettingsSection::Extension)[2].2, SetRowKind::Value("Low".into()));
    }

    #[test]
    fn a_multi_choice_row_opens_a_list_of_switches_and_back_returns() {
        let (db, mut st) = open(Look::Modern);
        tap_row(&mut st, &db, 5, 3000);
        assert_eq!(st.ext_settings_title(), "Languages");
        let rows = st.settings_rows(SettingsSection::Extension);
        assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["English", "Japanese", "French"]);
        assert_eq!(rows[0].2, SetRowKind::Toggle(true));
        assert_eq!(rows[1].2, SetRowKind::Toggle(false));
        tap_row(&mut st, &db, 2, 3500);
        assert_eq!(sent(&st), vec![("l".to_string(), r#"["en","fr"]"#.to_string())], "in the module's order");
        tap_row(&mut st, &db, 0, 4000);
        assert_eq!(sent(&st).last().unwrap(), &("l".to_string(), r#"["fr"]"#.to_string()));
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::Extension));
        assert_eq!(st.ext_settings_title(), "Stub", "Back from the list lands on the page");
        assert_eq!(st.settings_rows(SettingsSection::Extension)[5].2, SetRowKind::Value("French".into()));
        st.handle_back(&db);
        assert_eq!(st.screen, Screen::Main(MainTab::More), "the next Back leaves the page");
    }

    #[test]
    fn a_text_row_asks_in_the_apps_box_and_an_empty_answer_is_sent_too() {
        let (db, mut st) = open(Look::Classic);
        tap_row(&mut st, &db, 4, 5000);
        let asked = st.cmds.iter().find_map(|c| if let AppCmd::ShowTextPrompt { kind, title, initial, .. } = c { Some((*kind, title.clone(), initial.clone())) } else { None });
        assert_eq!(asked, Some((PROMPT_EXT_SETTING, "Name".to_string(), "ann".to_string())));
        st.on_prompt_result(PROMPT_EXT_SETTING, "bob".into(), &db);
        assert_eq!(sent(&st), vec![("u".to_string(), "\"bob\"".to_string())]);
        assert_eq!(st.settings_rows(SettingsSection::Extension)[4].2, SetRowKind::Value("bob".into()));
        tap_row(&mut st, &db, 4, 6000);
        st.on_prompt_result(PROMPT_EXT_SETTING, String::new(), &db);
        assert_eq!(sent(&st).last().unwrap(), &("u".to_string(), "\"\"".to_string()));
    }

    #[test]
    fn a_screen_with_no_rows_opens_nothing() {
        let db = MangaDb::open_in_memory().unwrap();
        let _ = db;
        let mut st = AppState::new(D);
        st.screen = Screen::Main(MainTab::More);
        st.on_source_settings(5, "Stub", "[]");
        assert_eq!(st.screen, Screen::Main(MainTab::More));
        assert!(st.ext_settings.is_none());
    }
}
