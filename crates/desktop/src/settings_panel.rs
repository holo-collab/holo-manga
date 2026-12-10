//! A source's own settings (language, image quality, sign-in and so on), which the phone
//! shows on an Android settings screen. Here they're a panel over the app: the helper
//! describes the entries, a click changes one, and the helper is told.

use manga_core::ui::AppState;
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::render::Renderer;
use serde_json::{Value, json};

struct PanelStyle {
    scrim: Rgba,
    panel: Rgba,
    border: Rgba,
    row_div: Rgba,
    text: Rgba,
    disabled: Rgba,
    sub: Rgba,
    heading: Rgba,
    accent: Rgba,
    panel_r: f32,
    box_r: f32,
}

const ROW_H: f32 = 60.0;
const HEADING_H: f32 = 40.0;
const TOP_H: f32 = 56.0;

/// Where a click landed on the panel.
#[derive(Debug, PartialEq)]
pub enum Hit {
    Close,
    Line(usize),
    /// On the panel but on nothing.
    Panel,
    /// Outside it: closes it.
    Outside,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// group (a heading), info, switch, list, multi or text.
    pub kind: String,
    pub key: String,
    pub title: String,
    pub summary: String,
    pub enabled: bool,
    pub value: Value,
    /// For lists: what's shown, and what's stored.
    pub entries: Vec<String>,
    pub values: Vec<String>,
}

/// What a click asks the window to do.
#[derive(Debug, PartialEq)]
pub enum Action {
    Nothing,
    /// Store this value for the setting, and ask for the entries again.
    Set { key: String, value: Value },
    /// Ask for text in a dialog, then store it.
    EditText { key: String, title: String, current: String },
}

pub struct SettingsPanel {
    pub source: i64,
    pub title: String,
    pub rows: Vec<Row>,
    /// The list whose choices are showing instead of the settings, if any.
    pub choosing: Option<usize>,
    pub scroll: f32,
    pub error: String,
    /// Where the room the panel is centred in starts (0 for the whole window; in big-screen mode
    /// the top bar's lower line).
    pub top: f32,
    /// Big-screen mode is on: the whole-line cut of a tall panel applies (the normal interface
    /// keeps its old shape).
    pub big: bool,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The height the panel is centred in: the window, or in big-screen mode the part above the
/// hints strip (the strip is never covered).
pub fn room_h(st: &AppState) -> f32 {
    if st.big_on() { manga_core::ui::big_parts::hints_geom(st.window_w(), st.height).strip.y } else { st.height }
}

impl SettingsPanel {
    /// Puts the panel in the room it has now (see `top`).
    pub fn place(&mut self, st: &AppState) {
        self.big = st.big_on();
        self.top = if st.big_on() { let b = manga_core::ui::big_parts::top_bar_geom(st.window_w(), st.height).bar; b.y + b.h } else { 0.0 };
    }

    pub fn new(source: i64, title: String, json: &str, error: String) -> SettingsPanel {
        let rows = serde_json::from_str::<Value>(json)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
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
            .collect();
        SettingsPanel { source, title, rows, choosing: None, scroll: 0.0, error, top: 0.0, big: false }
    }

    /// Takes fresh entries after a change, keeping the place and an open choice list.
    pub fn refresh(&mut self, json: &str, error: String) {
        let next = SettingsPanel::new(self.source, std::mem::take(&mut self.title), json, error);
        self.title = next.title;
        self.rows = next.rows;
        self.error = next.error;
        if self.choosing.is_some_and(|i| i >= self.rows.len()) {
            self.choosing = None;
        }
    }

    /// What's listed now: the settings, or the open list's choices (as rows).
    pub fn shown(&self) -> Vec<(String, String, Option<bool>)> {
        match self.choosing.and_then(|i| self.rows.get(i)) {
            Some(r) => r
                .entries
                .iter()
                .zip(&r.values)
                .map(|(e, v)| (e.clone(), String::new(), Some(self.is_chosen(r, v))))
                .collect(),
            None => self
                .rows
                .iter()
                .map(|r| {
                    let mark = (r.kind == "switch").then(|| r.value.as_bool().unwrap_or(false));
                    let summary = match r.kind.as_str() {
                        "list" => r.values.iter().position(|v| Some(v.as_str()) == r.value.as_str()).and_then(|i| r.entries.get(i)).cloned().unwrap_or_else(|| r.summary.clone()),
                        _ => r.summary.clone(),
                    };
                    (r.title.clone(), summary, mark)
                })
                .collect(),
        }
    }

    fn is_chosen(&self, r: &Row, v: &str) -> bool {
        match r.kind.as_str() {
            "multi" => r.value.as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(v))),
            _ => r.value.as_str() == Some(v),
        }
    }

    /// Whether the line at `i` of [shown] is a heading (drawn smaller, not clickable).
    pub fn is_heading(&self, i: usize) -> bool {
        self.choosing.is_none() && self.rows.get(i).is_some_and(|r| r.kind == "group")
    }

    /// A click on line `i` of [shown].
    pub fn click(&mut self, i: usize) -> Action {
        if let Some(li) = self.choosing {
            let Some(r) = self.rows.get(li) else { return Action::Nothing };
            let Some(v) = r.values.get(i).cloned() else { return Action::Nothing };
            let key = r.key.clone();
            if r.kind == "multi" {
                let mut now = strings(&r.value);
                match now.iter().position(|x| *x == v) {
                    Some(at) => {
                        now.remove(at);
                    }
                    None => now.push(v),
                }
                return Action::Set { key, value: json!(now) };
            }
            self.choosing = None;
            return Action::Set { key, value: json!(v) };
        }
        let Some(r) = self.rows.get(i).filter(|r| r.enabled && !r.key.is_empty()) else { return Action::Nothing };
        match r.kind.as_str() {
            "switch" => Action::Set { key: r.key.clone(), value: json!(!r.value.as_bool().unwrap_or(false)) },
            "list" | "multi" => {
                self.choosing = Some(i);
                Action::Nothing
            }
            "text" => Action::EditText { key: r.key.clone(), title: r.title.clone(), current: r.value.as_str().unwrap_or("").to_string() },
            _ => Action::Nothing,
        }
    }

    fn line_h(&self, i: usize, d: f32) -> f32 {
        if self.is_heading(i) { HEADING_H * d } else { ROW_H * d }
    }

    /// The panel's box in a window `w` × `h`.
    pub fn frame(&self, w: f32, h: f32, d: f32) -> Rect {
        let content: f32 = (0..self.shown().len().max(1)).map(|i| self.line_h(i, d)).sum();
        let pw = (640.0 * d).min(w - 32.0 * d);
        let room = (h - self.top).max(1.0);
        let cap = room - 64.0 * d;
        let ph = if !self.big {
            // The normal interface: as long as its lines, never taller than the window less 64.
            (TOP_H * d + content + 16.0 * d).min(h - 64.0 * d)
        } else if TOP_H * d + content + 16.0 * d <= cap {
            TOP_H * d + content + 16.0 * d
        } else {
            // Too long for the room: the list shows whole lines only, so the box is cut to the
            // lines that fit from the top (nothing half shown, no empty strip under them).
            let (mut fitted, avail) = (0.0, cap - TOP_H * d - 8.0 * d);
            for i in 0..self.shown().len() {
                let lh = self.line_h(i, d);
                if fitted + lh > avail {
                    break;
                }
                fitted += lh;
            }
            TOP_H * d + fitted + 8.0 * d
        };
        Rect::new((w - pw) / 2.0, self.top + (room - ph) / 2.0, pw, ph)
    }

    /// Scrolls the list by `dy` pixels, within its length.
    pub fn scroll_by(&mut self, dy: f32, w: f32, h: f32, d: f32) {
        let f = self.frame(w, h, d);
        let content: f32 = (0..self.shown().len()).map(|i| self.line_h(i, d)).sum();
        let room = f.h - TOP_H * d - if self.big { 8.0 } else { 16.0 } * d;
        self.scroll = (self.scroll + dy).clamp(0.0, (content - room).max(0.0));
    }

    /// Which of the shown lines the controller can light: the ones a click does something to
    /// (headings, plain information and locked entries are skipped). While a choice list is
    /// open, every choice.
    pub fn target_lines(&self) -> Vec<usize> {
        (0..self.shown().len())
            .filter(|&i| self.choosing.is_some() || self.rows.get(i).is_some_and(|r| r.enabled && !r.key.is_empty() && matches!(r.kind.as_str(), "switch" | "list" | "multi" | "text")))
            .collect()
    }

    /// Where line `i` is on screen (its whole width, its own height), scrolled as now.
    fn line_rect(&self, i: usize, w: f32, h: f32, d: f32) -> Rect {
        let f = self.frame(w, h, d);
        let before: f32 = (0..i).map(|k| self.line_h(k, d)).sum();
        Rect::new(f.x, f.y + TOP_H * d - self.scroll + before, f.w, self.line_h(i, d))
    }

    /// The controller's targets: one rectangle per `target_lines` entry.
    pub fn targets(&self, w: f32, h: f32, d: f32) -> Vec<Rect> {
        self.target_lines().into_iter().map(|i| self.line_rect(i, w, h, d)).collect()
    }

    /// Scrolls so the line at `target` (an index into `target_lines`) shows whole.
    pub fn reveal(&mut self, target: usize, w: f32, h: f32, d: f32) {
        let Some(&line) = self.target_lines().get(target) else { return };
        let f = self.frame(w, h, d);
        let visible = f.h - TOP_H * d - 8.0 * d;
        let start = |i: usize| -> f32 { (0..i).map(|k| self.line_h(k, d)).sum() };
        let (a, b) = (start(line), start(line) + self.line_h(line, d));
        if a >= self.scroll - 0.5 && b <= self.scroll + visible + 0.5 {
            return;
        }
        // Scrolls by whole lines, so the list always starts on a line and no half line shows. Of
        // the starts that keep the row inside, the one that leaves the least empty room under the
        // last whole line wins (headings are shorter than rows); then the smallest move.
        let n = self.shown().len();
        let gap = |s: usize| -> f32 {
            let mut end = s;
            while end < n && start(end + 1) - start(s) <= visible + 0.5 {
                end += 1;
            }
            visible - (start(end) - start(s))
        };
        let first = (0..=line)
            .filter(|&s| b - start(s) <= visible + 0.5)
            .min_by(|&x, &y| gap(x).total_cmp(&gap(y)).then((start(x) - self.scroll).abs().total_cmp(&(start(y) - self.scroll).abs())))
            .unwrap_or(line);
        let content: f32 = (0..self.shown().len()).map(|i| self.line_h(i, d)).sum();
        self.scroll = start(first).clamp(0.0, (content - visible).max(0.0));
    }

    /// The empty room left under the last whole line shown now (0 when the lines fill the list).
    #[cfg(test)]
    pub fn empty_foot(&self, w: f32, h: f32, d: f32) -> f32 {
        let f = self.frame(w, h, d);
        let visible = f.h - TOP_H * d - 8.0 * d;
        let (mut y, mut used) = (0.0, 0.0);
        for i in 0..self.shown().len() {
            let lh = self.line_h(i, d);
            if y >= self.scroll - 0.5 && y + lh <= self.scroll + visible + 0.5 {
                used += lh;
            }
            y += lh;
        }
        visible - used
    }

    pub fn hit(&self, x: f32, y: f32, w: f32, h: f32, d: f32) -> Hit {
        let f = self.frame(w, h, d);
        if !f.contains(x, y) {
            return Hit::Outside;
        }
        if y < f.y + TOP_H * d {
            return if x > f.x + f.w - TOP_H * d { Hit::Close } else { Hit::Panel };
        }
        let mut top = f.y + TOP_H * d - self.scroll;
        for i in 0..self.shown().len() {
            let lh = self.line_h(i, d);
            if y >= top && y < top + lh {
                return Hit::Line(i);
            }
            top += lh;
        }
        Hit::Panel
    }

    fn style(st: &AppState) -> PanelStyle {
        let pal = manga_ui::palette::palette(st);
        if !pal.round || pal.square {
            return PanelStyle {
                scrim: Rgba::hex(0x000000).with_alpha(0.6),
                panel: Rgba::hex(0x141414),
                border: Rgba::hex(0x262626),
                row_div: Rgba::hex(0x1C1C1C),
                text: Rgba::hex(0xF5F5F5),
                disabled: Rgba::hex(0x626262),
                sub: Rgba::hex(0x9A9A9A),
                heading: Rgba::hex(0x33B5E5),
                accent: Rgba::hex(0x33B5E5),
                panel_r: 0.0,
                box_r: 0.0,
            };
        }
        let dark = st.dark();
        PanelStyle {
            scrim: Rgba::hex(pal.scrim).with_alpha(pal.scrim_alpha),
            panel: Rgba::hex(pal.menu),
            border: Rgba::hex(pal.div),
            row_div: Rgba::hex(pal.row_div),
            text: Rgba::hex(pal.text),
            disabled: Rgba::hex(if !dark { 0x636366 } else { pal.dim }).with_alpha(0.55),
            sub: Rgba::hex(pal.sub),
            heading: Rgba::hex(pal.sub),
            accent: Rgba::hex(pal.accent),
            panel_r: pal.r_card,
            box_r: 4.0,
        }
    }

    pub fn draw(&self, gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
        let d = st.density;
        let sty = Self::style(st);
        batch.clear();
        batch.rect(Rect::new(0.0, 0.0, st.window_w(), st.height), sty.scrim, 0.0);
        let f = self.frame(st.window_w(), room_h(st), d);
        batch.rect(f, sty.panel, sty.panel_r * d);
        batch.outline(f, sty.border, sty.panel_r * d, 1.0 * d);
        let pad = 20.0 * d;
        let heading = match self.choosing.and_then(|i| self.rows.get(i)) {
            Some(row) => row.title.clone(),
            None => format!("{} settings", self.title),
        };
        r.text(gl, batch, &heading, f.x + pad, f.y + 35.0 * d, 18.0 * d, f.w - 2.0 * pad - TOP_H * d, sty.text, Weight::Regular);
        // The close cross.
        let cw = r.measure("✕", 18.0 * d, 40.0 * d, Weight::Regular);
        r.text(gl, batch, "✕", f.x + f.w - (TOP_H * d + cw) / 2.0, f.y + 35.0 * d, 18.0 * d, 40.0 * d, sty.sub, Weight::Regular);
        batch.rect(Rect::new(f.x, f.y + TOP_H * d - d, f.w, d), sty.border, 0.0);
        let list_top = f.y + TOP_H * d;
        let list_bottom = f.y + f.h - 8.0 * d;
        let shown = self.shown();
        if shown.is_empty() {
            let note = if self.error.is_empty() { "This source has no settings." } else { self.error.as_str() };
            r.text(gl, batch, note, f.x + pad, list_top + 34.0 * d, 14.0 * d, f.w - 2.0 * pad, sty.sub, Weight::Regular);
        }
        let mut top = list_top - self.scroll;
        for (i, (title, summary, mark)) in shown.iter().enumerate() {
            let lh = self.line_h(i, d);
            // Only whole lines: nothing spills past the panel's edges.
            if top >= list_top - 0.5 && top + lh <= list_bottom + 0.5 {
                let enabled = self.choosing.is_some() || self.rows.get(i).is_none_or(|r| r.enabled);
                let ink = if enabled { sty.text } else { sty.disabled };
                if self.is_heading(i) {
                    r.text(gl, batch, &title.to_uppercase(), f.x + pad, top + 26.0 * d, 12.0 * d, f.w - 2.0 * pad, sty.heading, Weight::Bold);
                } else {
                    let right = if mark.is_some() { 56.0 * d } else { 0.0 };
                    let one_line = summary.is_empty();
                    let ty = if one_line { top + lh / 2.0 + 5.0 * d } else { top + 25.0 * d };
                    r.text(gl, batch, title, f.x + pad, ty, 15.0 * d, f.w - 2.0 * pad - right, ink, Weight::Regular);
                    if !one_line {
                        r.text(gl, batch, summary, f.x + pad, top + 45.0 * d, 12.5 * d, f.w - 2.0 * pad - right, sty.sub, Weight::Regular);
                    }
                    if let Some(on) = mark {
                        let b = Rect::new(f.x + f.w - pad - 20.0 * d, top + lh / 2.0 - 10.0 * d, 20.0 * d, 20.0 * d);
                        if *on {
                            batch.rect(b, sty.accent, sty.box_r * d);
                        } else {
                            batch.outline(b, sty.sub, sty.box_r * d, 1.5 * d);
                        }
                    }
                    batch.rect(Rect::new(f.x + pad, top + lh - d, f.w - 2.0 * pad, d), sty.row_div, 0.0);
                }
            }
            top += lh;
        }
        r.draw_layer(gl, batch, (st.window_w() as i32, st.height as i32), false);
    }

    /// Esc: leaves an open choice list; true if the panel itself should close.
    pub fn back(&mut self) -> bool {
        self.choosing.take().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> SettingsPanel {
        let json = json!([
            {"kind": "group", "key": null, "title": "Reading", "summary": "", "enabled": true, "value": null},
            {"kind": "switch", "key": "hd", "title": "High quality", "summary": "", "enabled": true, "value": false},
            {"kind": "list", "key": "lang", "title": "Language", "summary": "%s", "enabled": true, "value": "en",
             "entries": ["English", "Indonesian"], "values": ["en", "id"]},
            {"kind": "multi", "key": "tags", "title": "Hide tags", "summary": "", "enabled": true, "value": ["a"],
             "entries": ["Gore", "Ecchi"], "values": ["a", "b"]},
            {"kind": "text", "key": "token", "title": "Sign-in token", "summary": "", "enabled": true, "value": "xyz"},
            {"kind": "switch", "key": "off", "title": "Locked", "summary": "", "enabled": false, "value": true},
        ]);
        SettingsPanel::new(7, "MangaDex".into(), &json.to_string(), String::new())
    }

    #[test]
    fn the_entries_show_their_current_values() {
        let p = panel();
        let shown = p.shown();
        assert_eq!(shown.len(), 6);
        assert!(p.is_heading(0) && !p.is_heading(1));
        assert_eq!(shown[1].2, Some(false), "the switch is off");
        assert_eq!(shown[2].1, "English", "a list shows its chosen entry");
    }

    #[test]
    fn a_switch_flips() {
        assert_eq!(panel().click(1), Action::Set { key: "hd".into(), value: json!(true) });
    }

    #[test]
    fn a_list_opens_its_choices_and_a_choice_is_stored() {
        let mut p = panel();
        assert_eq!(p.click(2), Action::Nothing);
        assert_eq!(p.choosing, Some(2));
        let shown = p.shown();
        assert_eq!((shown[0].0.as_str(), shown[0].2), ("English", Some(true)));
        assert_eq!(p.click(1), Action::Set { key: "lang".into(), value: json!("id") });
        assert_eq!(p.choosing, None, "back to the settings");
    }

    #[test]
    fn a_several_choice_list_stays_open_and_toggles() {
        let mut p = panel();
        p.click(3);
        assert_eq!(p.click(1), Action::Set { key: "tags".into(), value: json!(["a", "b"]) });
        assert_eq!(p.choosing, Some(3), "still open for more");
        p.rows[3].value = json!(["a", "b"]);
        assert_eq!(p.click(0), Action::Set { key: "tags".into(), value: json!(["b"]) });
    }

    #[test]
    fn text_is_typed_in_a_dialog() {
        assert_eq!(panel().click(4), Action::EditText { key: "token".into(), title: "Sign-in token".into(), current: "xyz".into() });
    }

    #[test]
    fn headings_and_locked_entries_do_nothing() {
        let mut p = panel();
        assert_eq!(p.click(0), Action::Nothing);
        assert_eq!(p.click(5), Action::Nothing);
        assert_eq!(p.click(99), Action::Nothing);
    }

    #[test]
    fn clicks_find_their_line_below_the_title_bar() {
        let p = panel();
        let (w, h, d) = (1280.0, 820.0, 1.0);
        let f = p.frame(w, h, d);
        assert_eq!(p.hit(5.0, 5.0, w, h, d), Hit::Outside);
        assert_eq!(p.hit(f.x + f.w - 10.0, f.y + 10.0, w, h, d), Hit::Close);
        // The heading is 40 tall, then 60 a line: the switch is the second line.
        assert_eq!(p.hit(f.x + 50.0, f.y + TOP_H + 41.0, w, h, d), Hit::Line(1));
        assert_eq!(p.hit(f.x + 50.0, f.y + TOP_H + 39.0, w, h, d), Hit::Line(0));
    }

    #[test]
    fn esc_leaves_the_choices_first() {
        let mut p = panel();
        p.click(2);
        assert!(!p.back());
        assert!(p.back());
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    fn long() -> SettingsPanel {
        let rows: Vec<_> = (0..30).map(|i| json!({"kind": "switch", "key": format!("k{i}"), "title": format!("Setting {i}"), "summary": "", "enabled": true, "value": false})).collect();
        SettingsPanel::new(7, "Sample site".into(), &json!(rows).to_string(), String::new())
    }

    /// The normal interface keeps the panel exactly as it was: as tall as its lines or the window
    /// less 64, centred, and a scroll that runs to the end of the content less 16.
    #[test]
    fn the_normal_interface_keeps_its_old_panel_shape_and_scroll() {
        let (w, h, d) = (1280.0, 700.0, 1.0);
        let mut p = long();
        assert!(!p.big, "the mode is off by default");
        let f = p.frame(w, h, d);
        assert_eq!(f.h, h - 64.0 * d, "as tall as the window less 64");
        assert_eq!(f.y, 32.0 * d, "centred");
        let content: f32 = (0..p.shown().len()).map(|i| p.line_h(i, d)).sum();
        p.scroll_by(100000.0, w, h, d);
        assert_eq!(p.scroll, content - (f.h - TOP_H * d - 16.0 * d), "scrolls to the old end");
    }

    #[test]
    fn big_screen_mode_cuts_the_panel_to_whole_lines() {
        let (w, h, d) = (1280.0, 700.0, 1.0);
        let mut p = long();
        p.big = true;
        let f = p.frame(w, h, d);
        assert!(f.h < h - 64.0 * d, "cut to the lines that fit");
        p.big = false;
        assert_eq!(p.frame(w, h, d).h, h - 64.0 * d);
    }

    #[test]
    fn settings_panel_style_follows_look_and_light_mode() {
        use manga_core::model::{Look, ThemeMode};
        let mut st = AppState::new(1.0);
        st.settings.look = Look::Modern;
        st.settings.theme_mode = ThemeMode::Light;
        let light = SettingsPanel::style(&st);
        let lum = |c: Rgba| 0.299 * c.0[0] + 0.587 * c.0[1] + 0.114 * c.0[2];
        assert!(lum(light.panel) > 0.7, "Modern Light panel must be bright");
        assert!(lum(light.text) < 0.2, "Modern Light text must be dark");
        assert!(lum(light.border) > 0.5, "Modern Light border must not leak dark chrome");
        assert!(light.panel_r > 0.0 && light.box_r > 0.0, "Modern Light panel is rounded");

        st.settings.look = Look::Classic;
        let classic = SettingsPanel::style(&st);
        assert!(lum(classic.panel) < 0.2, "Classic panel stays dark");
        assert_eq!(classic.panel_r, 0.0, "Classic panel stays square");
        assert_eq!(classic.box_r, 0.0, "Classic checkboxes stay square");
    }
}
