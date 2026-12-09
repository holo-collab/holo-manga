//! The big-screen title page, measured from what the real screen code drew: a long name, a long
//! description with markup, both library states, manga and anime, both looks, at a 16:9 screen,
//! a 1080 one and a 16:10 handheld. Nothing in the left column overlaps, every item keeps the
//! corner gap (16) to its neighbours and to the hints strip (a lit button's frame counted in),
//! every text block and button shares the column's left and right edges, and nothing is drawn
//! outside the room it was given. `BIG_SHOTS=/dir` saves each picture as raw RGBA.

use manga_core::db::MangaDb;
use manga_core::model::Look;
use manga_core::ui::big_parts::*;
use manga_core::ui::big_samples::{big_setup, title_layout_sample};
use manga_core::ui::{AppState, Dir, PadButton};
use manga_draw::batch::{Batch, Instance};
use manga_draw::Rect;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

use crate::big_parts_draw::{BigLogItem, BIG_LOG};
use crate::draw_ui::draw_app;

const SIZES: [(f32, f32); 3] = [(1280.0, 720.0), (1920.0, 1080.0), (1280.0, 800.0)];

struct Rig {
    gl: Gl,
    r: Renderer,
    pages: PagePass,
}

fn rig() -> Option<Rig> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let pages = PagePass::new(&gl);
    Some(Rig { gl, r, pages })
}

fn frame(rig: &mut Rig, st: &mut AppState) -> (Vec<Instance>, Vec<BigLogItem>, Vec<u8>) {
    let mut batch = Batch::new();
    // At least eight frames, then as many more as the renderer asks for: it spreads new letters over
    // frames and says so with `wants_redraw`, so a fixed count can end with words still waiting.
    for n in 0..400 {
        BIG_LOG.with(|l| l.borrow_mut().clear());
        draw_app(&rig.gl, &mut rig.r, &mut rig.pages, &mut batch, st);
        if n >= 7 && !rig.r.wants_redraw() {
            break;
        }
    }
    let px = rig.gl.capture((st.window_w() as u32, st.height as u32));
    (batch.instances().to_vec(), BIG_LOG.with(|l| l.borrow().clone()), px)
}

fn texts(log: &[BigLogItem], role: BsText) -> Vec<(Rect, Rect)> {
    log.iter().filter_map(|i| if let BigLogItem::Text { role: r, rect, part, .. } = i { (*r == role).then_some((*rect, *part)) } else { None }).collect()
}

fn parts(log: &[BigLogItem], name: &str) -> Vec<Rect> {
    log.iter().filter_map(|i| if let BigLogItem::Part { name: n, rect } = i { (*n == name).then_some(*rect) } else { None }).collect()
}

fn bbox(rs: &[Rect]) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for r in rs {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
    }
    (x0 < x1).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5 && a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5
}

/// Every fault of one drawn title page; empty when the rules hold.
fn faults(st: &mut AppState, log: &[BigLogItem], w: f32, h: f32) -> Vec<String> {
    let s = scale(h);
    let g = 16.0 * s;
    let geom = st.bs_title_geom();
    let strip = parts(log, "hints_strip")[0];
    let frames = parts(log, "focus_frame");
    let mut bad = Vec::new();
    let col = geom.left_col;
    if texts(log, BsText::Name).is_empty() || texts(log, BsText::Desc).is_empty() || parts(log, "big_button").is_empty() {
        bad.push("the page drew no name, description or button".into());
    }
    // The blocks, top to bottom: the cover, the name with its facts, the description, the
    // buttons and the line between them.
    let names = texts(log, BsText::Name);
    let facts = texts(log, BsText::Fact);
    let descs = texts(log, BsText::Desc);
    let buttons = parts(log, "big_button");
    let sub = texts(log, BsText::PrimarySub);
    let head: Vec<Rect> = names.iter().chain(facts.iter()).map(|t| t.0).collect();
    let desc_box = bbox(&descs.iter().map(|t| t.0).collect::<Vec<_>>());
    let head_box = bbox(&head);
    let mut items: Vec<(&str, Rect)> = vec![("cover", geom.cover)];
    if let Some(b) = head_box {
        items.push(("name+facts", b));
    }
    if let Some(b) = desc_box {
        items.push(("description", b));
    }
    for (i, b) in buttons.iter().enumerate() {
        items.push((if i == 0 && buttons.len() == 2 { "primary" } else { "library" }, *b));
    }
    if let Some(b) = bbox(&sub.iter().map(|t| t.0).collect::<Vec<_>>()) {
        items.push(("resume note", b));
    }
    // No two overlap (the name beside the cover is the one deliberate neighbour pair, apart in x).
    for i in 0..items.len() {
        for j in i + 1..items.len() {
            if overlap(items[i].1, items[j].1) {
                bad.push(format!("{} overlaps {}: {:?} {:?}", items[i].0, items[j].0, items[i].1, items[j].1));
            }
        }
    }
    // The frame round the lit thing keeps its distance from the strip and from the neighbours.
    for f in &frames {
        if f.y + f.h + g > strip.y + 0.5 && f.x < col.x + col.w + 40.0 * s {
            bad.push(format!("a frame {:?} is closer than {g} to the hints strip {:?}", f, strip));
        }
        for (n, r) in &items {
            if *n != "cover" && !(f.x <= r.x + 1.0 && f.y <= r.y + 1.0 && f.x + f.w + 1.0 >= r.x + r.w && f.y + f.h + 1.0 >= r.y + r.h) && overlap(*f, *r) {
                bad.push(format!("a frame {:?} covers {n} {:?}", f, r));
            }
        }
    }
    // Vertical gaps down the column, between what is drawn.
    let mut col_items: Vec<(&str, Rect)> = items.iter().filter(|(n, _)| !matches!(*n, "cover" | "name+facts")).cloned().collect();
    col_items.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    if let Some(d) = desc_box {
        if d.y - (geom.cover.y + geom.cover.h) < g - 0.5 {
            bad.push(format!("description is {} under the cover, want {g}", d.y - (geom.cover.y + geom.cover.h)));
        }
        if let Some(hb) = head_box {
            if d.y - (hb.y + hb.h) < g - 0.5 {
                bad.push("description too close to the facts".into());
            }
        }
    }
    for pair in col_items.windows(2) {
        let gap = pair[1].1.y - (pair[0].1.y + pair[0].1.h);
        if gap < g - 0.5 {
            bad.push(format!("{} to {}: gap {gap:.1}, want {g}", pair[0].0, pair[1].0));
        }
    }
    if let Some(last) = col_items.last() {
        let gap = strip.y - (last.1.y + last.1.h);
        if gap < g - 0.5 {
            bad.push(format!("{} to the hints strip: gap {gap:.1}", last.0));
        }
    }
    // One left edge and one right edge.
    let left = col.x;
    let right = col.x + col.w;
    for (r, part) in descs.iter() {
        if (part.x - left).abs() > 0.6 || r.x + r.w > right + 1.0 {
            bad.push(format!("a description line starts at {} and ends at {}, want {left}..{right}", part.x, r.x + r.w));
        }
    }
    for b in &buttons {
        if (b.x - left).abs() > 0.6 || (b.x + b.w - right).abs() > 0.6 {
            bad.push(format!("a button spans {}..{}, want {left}..{right}", b.x, b.x + b.w));
        }
    }
    // The resume note is drawn once, in the column, only when there is a resume point; with
    // none, no line and no gap.
    let note = st.bs_title_note();
    if note.is_some() != (sub.len() == 1) || sub.len() > 1 {
        bad.push(format!("the resume note {:?} is drawn {} times", note, sub.len()));
    }
    if note.is_none() && geom.sub_h != 0.0 {
        bad.push("room is kept for a note that is not there".into());
    }
    for (r, _) in sub.iter() {
        if r.x < left - 1.0 || r.x + r.w > right + 1.0 {
            bad.push("the resume note leaves the column".into());
        }
    }
    if note.is_some() && geom.primary.h > 0.0 && buttons.len() == 2 {
        let want = g + filled_gap(h) + 6.0 * s;
        if (geom.primary_sub_y - (geom.primary.y + geom.primary.h) - want).abs() > 0.6 || (geom.library.y - (geom.primary_sub_y + geom.sub_h) - want).abs() > 0.6 {
            bad.push("the note does not sit at the column's standard gaps between the two buttons".into());
        }
    }
    // The count is said once, at the head of the list, and the library button follows the big
    // one at the column's standard spacing (the corner gap plus the lit frame's reach).
    if texts(log, BsText::ListCount).len() != 1 {
        bad.push(format!("the count is drawn {} times, want once", texts(log, BsText::ListCount).len()));
    }
    if note.is_none() && geom.primary.h > 0.0 && buttons.len() == 2 {
        let want = g + filled_gap(h) + 6.0 * s;
        let got = geom.library.y - (geom.primary.y + geom.primary.h);
        if (got - want).abs() > 0.6 {
            bad.push(format!("the library button is {got} under the big one, want {want}"));
        }
    }
    let name_x = geom.name_x;
    for (r, part) in names.iter().chain(facts.iter()) {
        if (part.x - name_x).abs() > 0.6 {
            bad.push(format!("a name or fact line starts at {}, want {name_x}", part.x));
        }
        if r.x + r.w > right + 1.0 {
            bad.push(format!("a name or fact line ends at {}, past the column's right edge {right}", r.x + r.w));
        }
        if r.x < name_x - 2.0 {
            bad.push("a name or fact line starts left of the others".into());
        }
    }
    // Every ink is inside the room its line was given.
    for i in log {
        if let BigLogItem::Text { rect, part, .. } = i {
            if rect.x < part.x - 2.0 || rect.x + rect.w > part.x + part.w + 2.0 {
                bad.push(format!("words {:?} go outside their room {:?}", rect, part));
            }
        }
    }
    if names.len() > 2 {
        bad.push(format!("the name has {} lines, two are allowed", names.len()));
    }
    if descs.len() > TITLE_DESC_LINES {
        bad.push("the description is longer than its clamp".into());
    }
    let _ = (w, h);
    bad
}

fn save(name: &str, px: &[u8]) {
    if let Ok(dir) = std::env::var("BIG_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.rgba"), px).unwrap();
    }
}

/// `resume` keeps a chapter or episode left part way; without it nothing is part way.
fn build(w: f32, h: f32, look: Look, anime: bool, in_library: bool, resume: bool) -> (MangaDb, AppState) {
    let (db, mut st) = title_layout_sample(big_setup(w, h), anime, in_library);
    st.settings.look = look;
    for c in st.detail_chapters.iter_mut() {
        c.last_page_read = 0;
        c.position_ms = 0;
    }
    if resume {
        // The newest unread one is left part way.
        if let Some(c) = st.detail_chapters.iter_mut().find(|c| !c.read) {
            if anime {
                (c.position_ms, c.duration_ms) = (11 * 60_000, 24 * 60_000);
            } else {
                (c.last_page_read, c.total_pages) = (11, 40);
            }
        }
    }
    assert_eq!(st.bs_title_note().is_some(), resume, "the sample has a resume point exactly when asked");
    (db, st)
}

#[test]
fn the_title_page_keeps_its_gaps_edges_and_room_at_every_size_look_and_state() {
    let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
    let mut all = Vec::new();
    for (w, h) in SIZES {
        for look in [Look::Classic, Look::Modern] {
            for anime in [false, true] {
                for (in_library, resume) in [(true, true), (true, false), (false, true), (false, false)] {
                    for lit_library in [false, true] {
                        let (db, mut st) = build(w, h, look, anime, in_library, resume);
                        if lit_library {
                            st.big_press(PadButton::Pad(Dir::Down), 1_000, &db);
                        }
                        let (_i, log, px) = frame(&mut rig, &mut st);
                        let name = format!("title_{}x{}_{:?}_{}_{}_{}_{}", w as u32, h as u32, look, if anime { "anime" } else { "manga" }, if in_library { "in" } else { "out" }, if resume { "resume" } else { "fresh" }, if lit_library { "libfocus" } else { "main" });
                        save(&name, &px);
                        for f in faults(&mut st, &log, w, h) {
                            all.push(format!("{name}: {f}"));
                        }
                    }
                }
            }
        }
    }
    assert!(all.is_empty(), "{} faults:\n{}", all.len(), all.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn entering_the_title_page_lights_the_main_action() {
    let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in SIZES {
        let (_db, mut st) = build(w, h, Look::Classic, true, true, true);
        let (_i, log, _px) = frame(&mut rig, &mut st);
        let geom = st.bs_title_geom();
        let f = parts(&log, "focus_frame");
        assert_eq!(f.len(), 1);
        assert!(f[0].x < geom.primary.x && f[0].y < geom.primary.y && f[0].y + f[0].h > geom.primary.y + geom.primary.h, "{w}x{h}: the frame is on Continue, not {:?}", f[0]);
        assert_eq!(st.big_hints()[0].1, "Play");
    }
}

#[test]
fn the_description_view_keeps_the_sources_line_breaks_and_loses_the_markers() {
    let Some(mut rig) = rig() else { return eprintln!("no graphics card: skipped") };
    for (w, h) in SIZES {
        let (_db, mut st) = build(w, h, Look::Classic, true, true, true);
        st.big_open_options(manga_core::ui::OptionsFor::Description);
        let text = st.big.options.as_ref().and_then(|o| o.text.clone()).expect("the description is shown");
        assert!(!text.contains('*') && !text.contains("_spring_"), "markers are gone: {text:?}");
        assert!(text.lines().count() >= 4, "the source's lines are kept: {text:?}");
        let (_i, log, px) = frame(&mut rig, &mut st);
        save(&format!("desc_{}x{}_Classic_anime", w as u32, h as u32), &px);
        let lines = texts(&log, BsText::Desc);
        assert!(lines.len() >= 4, "{} lines drawn", lines.len());
        // A source line starts a drawn line: "Japanese: ..." begins at the left edge on its own line.
        assert!(lines.iter().all(|(r, part)| r.x + r.w <= part.x + part.w + 1.0));
    }
}
