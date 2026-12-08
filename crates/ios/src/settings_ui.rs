//! An extension's preference screen on iPhone, as the system's sheets: a sheet with a line per
//! setting (title and value); a tap flips a switch, or opens the list, the ticks or the text box
//! of that setting. A change is saved by the extension's module (see `Host::set_source_setting`);
//! its answer, the screen again, brings the sheet back with the new values.

use crate::settings_rows::{Row, parse};
use crate::sheets;
use crate::uikit::{Ev, post};
use std::cell::RefCell;

struct Open {
    source: i64,
    title: String,
    rows: Vec<Row>,
    /// A multi-choice row (index) whose ticks are being changed: its sheet comes back after each tap.
    again: Option<usize>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The screen arrived (first time, or again after a change).
pub fn show(source: i64, title: &str, json: &str) {
    let rows = parse(json);
    let again = OPEN.with(|o| o.borrow().as_ref().filter(|o| o.source == source).and_then(|o| o.again));
    OPEN.with(|o| *o.borrow_mut() = Some(Open { source, title: title.to_string(), rows, again }));
    present();
}

fn present() {
    let Some((source, title, rows, again)) = OPEN.with(|o| o.borrow().as_ref().map(|o| (o.source, o.title.clone(), o.rows.clone(), o.again))) else { return };
    if let Some(i) = again.filter(|i| rows.get(*i).is_some_and(|r| r.kind == "multi")) {
        return ticks(source, i, rows);
    }
    let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
    for (i, r) in rows.iter().enumerate().filter(|(_, r)| r.is_setting()) {
        let (label, r, key) = (r.label(), r.clone(), r.key.clone());
        let f: Box<dyn Fn()> = match r.kind.as_str() {
            "switch" => Box::new(move || post(Ev::Setting { source, key: key.clone(), value: r.flipped() })),
            "text" => Box::new(move || {
                let key = key.clone();
                sheets::text(&r.title, r.value.as_str().unwrap_or(""), "Save", Box::new(move |t| post(Ev::Setting { source, key: key.clone(), value: Row::typed(&t) })), Some(Box::new(present)));
            }),
            "multi" => Box::new(move || {
                OPEN.with(|o| {
                    if let Some(o) = o.borrow_mut().as_mut() {
                        o.again = Some(i);
                    }
                });
                present();
            }),
            _ => Box::new(move || {
                let items = r.entries.iter().enumerate().map(|(k, e)| {
                    let (key, value) = (key.clone(), r.picked(k).unwrap_or_default());
                    let mark = if r.is_on(k) { "\u{2713} " } else { "" };
                    (format!("{mark}{e}"), Box::new(move || post(Ev::Setting { source, key: key.clone(), value: value.clone() })) as Box<dyn Fn()>)
                });
                sheets::choices(&r.title, items.collect(), "Cancel", Some(Box::new(present)));
            }),
        };
        items.push((label, f));
    }
    if items.is_empty() {
        return;
    }
    sheets::choices(&title, items, "Done", Some(Box::new(|| OPEN.with(|o| *o.borrow_mut() = None))));
}

/// The ticks of one multi-choice row: a tap flips an entry and the sheet comes back.
fn ticks(source: i64, i: usize, rows: Vec<Row>) {
    let r = rows[i].clone();
    let items = r.entries.iter().enumerate().map(|(k, e)| {
        let (key, value) = (r.key.clone(), r.toggled(k).unwrap_or_default());
        let mark = if r.is_on(k) { "\u{2713} " } else { "" };
        (format!("{mark}{e}"), Box::new(move || post(Ev::Setting { source, key: key.clone(), value: value.clone() })) as Box<dyn Fn()>)
    });
    let back: Box<dyn Fn()> = Box::new(|| {
        OPEN.with(|o| {
            if let Some(o) = o.borrow_mut().as_mut() {
                o.again = None;
            }
        });
        present();
    });
    sheets::choices(&r.title, items.collect(), "Done", Some(back));
}
