//! An extension's preference screen as the module describes it (see `Engine::settings`): the rows,
//! the words each is shown with, and the value a tap on it stores. UIKit-free so it is tested on
//! any machine; `settings_ui` shows it.

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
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

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

pub fn parse(json: &str) -> Vec<Row> {
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    rows.iter()
        .map(|o| Row {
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

impl Row {
    /// Whether a tap on the row changes something.
    pub fn is_setting(&self) -> bool {
        self.enabled && !self.key.is_empty() && matches!(self.kind.as_str(), "switch" | "list" | "multi" | "text")
    }

    /// The value as the person reads it: On/Off, the chosen entry, the chosen entries, the text.
    pub fn shown_value(&self) -> String {
        match self.kind.as_str() {
            "switch" => if self.value.as_bool() == Some(true) { "On" } else { "Off" }.to_string(),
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
            _ => self.summary.clone(),
        }
    }

    /// The line a row has in the sheet: its title, then its value.
    pub fn label(&self) -> String {
        let v = self.shown_value();
        if v.is_empty() { self.title.clone() } else { format!("{}: {}", self.title, v) }
    }

    /// The stored values of a multi-choice row that are on now.
    pub fn chosen(&self) -> Vec<String> {
        strings(&self.value)
    }

    /// What to store when the switch is tapped: the opposite, as JSON.
    pub fn flipped(&self) -> String {
        json!(self.value.as_bool() != Some(true)).to_string()
    }

    /// What to store when entry `i` of a list is picked.
    pub fn picked(&self, i: usize) -> Option<String> {
        self.values.get(i).map(|v| json!(v).to_string())
    }

    /// What to store when entry `i` of a multi-choice row is ticked or unticked: the stored values
    /// in the order the module listed them.
    pub fn toggled(&self, i: usize) -> Option<String> {
        let tapped = self.values.get(i)?;
        let on = self.chosen();
        let next: Vec<&String> = self.values.iter().filter(|v| on.contains(v) != (*v == tapped)).collect();
        Some(json!(next).to_string())
    }

    /// Whether entry `i` is the one chosen (list) or ticked (multi).
    pub fn is_on(&self, i: usize) -> bool {
        let Some(v) = self.values.get(i) else { return false };
        if self.kind == "multi" { self.chosen().contains(v) } else { self.value.as_str() == Some(v.as_str()) }
    }

    /// What to store for text the person typed.
    pub fn typed(text: &str) -> String {
        json!(text).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: &str = r#"[{"kind":"group","title":"Images"},{"kind":"switch","key":"saver","title":"Data saver","value":true},{"kind":"list","key":"q","title":"Quality","value":"low","entries":["High","Low"],"values":["high","low"]},{"kind":"text","key":"u","title":"Name","value":"ann"},{"kind":"multi","key":"l","title":"Languages","value":["ja"],"entries":["English","Japanese","French"],"values":["en","ja","fr"]},{"kind":"switch","key":"x","title":"Locked","enabled":false,"value":false}]"#;

    #[test]
    fn every_kind_shows_its_value_and_stores_what_a_tap_means() {
        let rows = parse(SCREEN);
        assert_eq!(rows.len(), 6);
        assert!(!rows[0].is_setting(), "a heading is not a setting");
        assert!(!rows[5].is_setting(), "a disabled row is not changed");
        assert_eq!(rows[1].label(), "Data saver: On");
        assert_eq!(rows[1].flipped(), "false");
        assert_eq!(rows[2].label(), "Quality: Low");
        assert_eq!(rows[2].picked(0).as_deref(), Some("\"high\""));
        assert!(rows[2].is_on(1) && !rows[2].is_on(0));
        assert_eq!(rows[3].label(), "Name: ann");
        assert_eq!(Row::typed("a \"b\""), r#""a \"b\"""#);
        assert_eq!(rows[4].label(), "Languages: Japanese");
        assert_eq!(rows[4].toggled(0).as_deref(), Some(r#"["en","ja"]"#), "ticked, in the module's order");
        assert_eq!(rows[4].toggled(1).as_deref(), Some("[]"), "unticked");
        assert!(rows[4].is_on(1) && !rows[4].is_on(2));
    }

    #[test]
    fn a_screen_that_is_not_a_list_of_rows_is_empty() {
        assert!(parse("not json").is_empty());
        assert!(parse("{}").is_empty());
    }
}
