//! Lays the crops out: one picture per part and look, the numbers table, and the list of what
//! could not be drawn.
use super::*;
use std::collections::BTreeMap;

/// Folder of reference pictures to put beside the shots; set `HOLO_KIT_DIR` to use one.
fn kit_dir() -> String {
    std::env::var("HOLO_KIT_DIR").unwrap_or_default()
}
const SHEET_W: usize = 2600;
const GAP: usize = 18;

/// The kit's own pictures of a part (Modern sheets only), dark and light where it has both.
fn kit_files(part: &str, dark: bool) -> Vec<String> {
    let t = if dark { "Dark" } else { "Light" };
    let v: Vec<&str> = match part {
        "card" | "row" | "divider" | "section label" | "tick" => vec![if dark { "Lists_Examples_Lists_Dark_Grouped.png" } else { "Lists_Examples_Lists_Light_Grouped.png" }],
        "button" => vec!["Buttons_Buttons_Dark_Regular_Glass_Default.png", "Buttons_Buttons_Dark_Regular_Glass_Prominent_Default.png", "Buttons_Buttons_Dark_Regular_Glass_Destructive.png", "Buttons_Buttons_Dark_Small_Glass_Default.png"],
        "switch" => vec!["Toggles_Toggles_Dark_On_1_Idle.png", "Toggles_Toggles_Dark_Off_1_Idle.png", "Toggles_Toggles_Dark_On_3_Pressed.png"],
        "segmented switch" => vec!["Segmented_Controls_Segmented_Controls_Glass_Dark.png", "Segmented_Controls_Segmented_Controls_Dark_Large_1_Enabled.png"],
        "menu" => vec![if dark { "Menus_Examples_Menus_Dark.png" } else { "Menus_Examples_Menus_Light.png" }],
        "question box" => vec!["Alerts_Examples_Alert_Dark.png"],
        "text field" => vec!["Text_Fields_Examples_Text_Fields_Dark.png"],
        "tab bar" => vec![if dark { "Tab_Bars_Examples_iPhone_Tab_Bar_Dark_iPhone.png" } else { "Tab_Bars_Examples_iPhone_Tab_Bar_Light_Tabs.png" }],
        "bottom sheet" | "panel / popover" => vec!["Sheets_Examples_Sheet_Dark_iPhone_Duo_Portrait_Inner_Medium_Detent.png"],
        "header control" | "page title" => vec!["Toolbars_Toolbars_Dark_iPhone_Top_Standard_Title.png", "Toolbars_Toolbars_Dark_iPhone_Top_Standard_Large.png"],
        "progress" => vec!["Progress_Indicators_Progress_Indicators_Dark_Indeterminate_Spinner_with_Label.png"],
        "empty state" => vec!["Empty_States_Examples_Empty_State_Symbol_in_Circle.png"],
        "sidebar" => vec![if dark { "sidebars/Examples_Sidebar_Dark.png" } else { "sidebars/Examples_Sidebar_Light.png" }],
        _ => vec![],
    };
    let _ = t;
    v.into_iter().map(|f| format!("{}/{f}", kit_dir())).filter(|p| std::path::Path::new(p).exists()).collect()
}

struct Cell {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

fn blank(w: usize, h: usize, bg: [u8; 3]) -> Cell {
    let mut rgba = vec![255u8; w * h * 4];
    for p in rgba.chunks_mut(4) { p[0] = bg[0]; p[1] = bg[1]; p[2] = bg[2]; }
    Cell { w, h, rgba }
}

/// Words on a plain strip, drawn with the app's own letters.
fn strip(gl: &Gl, r: &mut Renderer, lines: &[String], w: usize, em: f32, bg: u32, ink: u32) -> Cell {
    let lh = em * 1.45;
    let h = (lines.len() as f32 * lh + em * 0.6).ceil().max(em * 2.0) as usize;
    let mut px = Vec::new();
    manga_platform::render::settle_frames(2, |_| {
        let mut b = Batch::new();
        r.begin_frame();
        b.rect(Rect::new(0.0, 0.0, w as f32, h as f32), Rgba::hex(bg), 0.0);
        for (i, l) in lines.iter().enumerate() {
            r.text(gl, &mut b, l, 6.0, em * 0.3 + lh * (i as f32 + 0.8), em, w as f32 - 8.0, Rgba::hex(ink), Weight::Regular);
        }
        r.draw(gl, &b, (w as i32, h as i32));
        px = gl.capture((w as u32, h as u32));
        r.wants_redraw()
    });
    Cell { w, h, rgba: px }
}

fn wrap(r: &mut Renderer, text: &str, em: f32, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split("  ") {
        let t = if cur.is_empty() { word.to_string() } else { format!("{cur}  {word}") };
        if r.measure(&t, em, f32::MAX, Weight::Regular) > w && !cur.is_empty() { out.push(std::mem::take(&mut cur)); cur = word.to_string(); } else { cur = t; }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn blend(px: &mut [u8], i: usize, c: [u8; 3], a: f32) {
    for k in 0..3 { px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8; }
}

/// The crop of a frame, with guide lines laid over it.
fn crop(f: &Frame, x: &Found, pad_bg: [u8; 3]) -> Cell {
    let d = f.d;
    let x0 = (x.rect[0] * d).floor().max(0.0) as usize;
    let y0 = (x.rect[1] * d).floor().max(0.0) as usize;
    let x1 = (((x.rect[0] + x.rect[2]) * d).ceil() as usize).min(f.w as usize);
    let y1 = (((x.rect[1] + x.rect[3]) * d).ceil() as usize).min(f.h as usize);
    let (w, h) = (x1.saturating_sub(x0).max(8), y1.saturating_sub(y0).max(8));
    let mut c = blank(w, h, pad_bg);
    for yy in 0..h {
        for xx in 0..w {
            let (sx, sy) = (x0 + xx, y0 + yy);
            if sx < f.w as usize && sy < f.h as usize {
                let s = (sy * f.w as usize + sx) * 4;
                c.rgba[(yy * w + xx) * 4..][..4].copy_from_slice(&[f.px[s], f.px[s + 1], f.px[s + 2], 255]);
            }
        }
    }
    for (vert, pos) in &x.guides {
        let p = (pos * d).round() as i64;
        if *vert {
            let xx = p - x0 as i64;
            if xx >= 0 && (xx as usize) < w { for yy in 0..h { if yy % 6 < 4 { blend(&mut c.rgba, (yy * w + xx as usize) * 4, [255, 0, 170], 0.85); } } }
        } else {
            let yy = p - y0 as i64;
            if yy >= 0 && (yy as usize) < h { for xx in 0..w { if xx % 6 < 4 { blend(&mut c.rgba, (yy as usize * w + xx) * 4, [0, 220, 255], 0.85); } } }
        }
    }
    // A hairline frame so the crop's edge is visible against the sheet.
    for xx in 0..w { for &yy in &[0, h - 1] { c.rgba[(yy * w + xx) * 4..][..3].copy_from_slice(&[90, 90, 90]); } }
    for yy in 0..h { for &xx in &[0, w - 1] { c.rgba[(yy * w + xx) * 4..][..3].copy_from_slice(&[90, 90, 90]); } }
    c
}

fn stack(cells: Vec<Cell>, gap: usize, bg: [u8; 3]) -> Cell {
    let w = cells.iter().map(|c| c.w).max().unwrap_or(1);
    let h = cells.iter().map(|c| c.h).sum::<usize>() + gap * cells.len().saturating_sub(1);
    let mut out = blank(w, h, bg);
    let mut y = 0;
    for c in cells {
        for yy in 0..c.h { out.rgba[((y + yy) * w) * 4..][..c.w * 4].copy_from_slice(&c.rgba[yy * c.w * 4..][..c.w * 4]); }
        y += c.h + gap;
    }
    out
}

fn kit_cell(path: &str, scale: f32, bg: [u8; 3]) -> Option<Cell> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = (img.width() as f32 * scale, img.height() as f32 * scale);
    let img = image::imageops::resize(&img, w.round().max(1.0) as u32, h.round().max(1.0) as u32, image::imageops::FilterType::Lanczos3);
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut c = blank(w, h, bg);
    for (i, p) in img.pixels().enumerate() {
        let a = p[3] as f32 / 255.0;
        for k in 0..3 { c.rgba[i * 4 + k] = (p[k] as f32 * a + bg[k] as f32 * (1.0 - a)) as u8; }
    }
    // Trim the empty rows under the picture (the kit pictures are cut from tall frames).
    let corner = [c.rgba[0], c.rgba[1], c.rgba[2]];
    let row_has_ink = |y: usize| (0..w).any(|x| { let i = (y * w + x) * 4; (0..3).any(|k| (c.rgba[i + k] as i32 - corner[k] as i32).abs() > 14) });
    let mut last = h;
    while last > 8 && !row_has_ink(last - 1) { last -= 1; }
    let keep = (last + 24).min(h);
    c.rgba.truncate(keep * w * 4);
    c.h = keep;
    Some(c)
}

/// Crops left to right, wrapping at `width`; each line of them is one cell.
fn flow_rows(cells: Vec<Cell>, width: usize, bg: [u8; 3]) -> Vec<Cell> {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut cur: Vec<Cell> = Vec::new();
    let mut used = 0;
    for c in cells {
        if used + c.w > width && !cur.is_empty() { rows.push(std::mem::take(&mut cur)); used = 0; }
        used += c.w + GAP;
        cur.push(c);
    }
    if !cur.is_empty() { rows.push(cur); }
    rows.into_iter().map(|r| {
        let w = width.max(r.iter().map(|c| c.w + GAP).sum::<usize>());
        let h = r.iter().map(|c| c.h).max().unwrap_or(1) + GAP;
        let mut out = blank(w, h, bg);
        let mut x = 0;
        for c in r {
            for yy in 0..c.h { out.rgba[(yy * w + x) * 4..][..c.w * 4].copy_from_slice(&c.rgba[yy * c.w * 4..][..c.w * 4]); }
            x += c.w + GAP;
        }
        out
    }).collect()
}

fn median(v: &mut Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// The most common value (within 0.75) of each number, per kind of the part, and per part as a fallback.
struct Majority(BTreeMap<(String, String, &'static str), (f32, usize)>, BTreeMap<(String, &'static str), (f32, usize)>);

fn majority(items: &[(&Frame, &Found)]) -> Majority {
    let mut by_variant: BTreeMap<(String, String, &'static str), Vec<f32>> = BTreeMap::new();
    let mut by_part: BTreeMap<(String, &'static str), Vec<f32>> = BTreeMap::new();
    for (_, x) in items {
        for (n, v) in &x.nums {
            if v.is_nan() { continue; }
            by_variant.entry((x.part.to_string(), x.variant.clone(), n)).or_default().push(*v);
            by_part.entry((x.part.to_string(), n)).or_default().push(*v);
        }
    }
    let mode = |v: &Vec<f32>| -> (f32, usize) {
        let mut best = (v[0], 0);
        for a in v { let c = v.iter().filter(|b| (**b - a).abs() <= 0.75).count(); if c > best.1 { best = (*a, c); } }
        (best.0, v.len())
    };
    Majority(by_variant.iter().map(|(k, v)| (k.clone(), mode(v))).collect(), by_part.iter().map(|(k, v)| (k.clone(), mode(v))).collect())
}

fn flagged(m: &Majority, x: &Found, n: &'static str, v: f32) -> bool {
    if v.is_nan() { return false; }
    if let Some((mv, c)) = m.0.get(&(x.part.to_string(), x.variant.clone(), n)) { if *c >= 3 { return (v - mv).abs() > 0.75; } }
    false
}

fn fmt_nums(m: &Majority, x: &Found) -> String {
    x.nums.iter().map(|(n, v)| format!("{n} {}{}", if v.is_nan() { "-".to_string() } else { format!("{v}") }, if flagged(m, x, n, *v) { " *" } else { "" })).collect::<Vec<_>>().join("  ")
}

pub fn build(gl: &Gl, r: &mut Renderer, frames: &[Frame], outdir: &str, failed: &[String]) {
    let looks = [(Look::Modern, true), (Look::Modern, false), (Look::Classic, true)];
    let mut parts: Vec<&'static str> = frames.iter().flat_map(|f| f.found.iter().map(|x| x.part)).collect();
    parts.sort();
    parts.dedup();
    let mut md = String::from("# Parts: key distances per instance (dp)\n\nOne section per part and look. `*` marks a number more than 0.75 dp from the most common value among instances of the same kind of that part (needs 3 or more of that kind). Phone and iPhone numbers are in dp (density 3); desktop in dp (density 1).\n\n");
    let mut written: Vec<String> = Vec::new();
    for part in &parts {
        for (look, dark) in looks {
            let items: Vec<(&Frame, &Found)> = frames.iter().filter(|f| f.look == look && f.dark == dark).flat_map(|f| f.found.iter().filter(|x| x.part == *part).map(move |x| (f, x))).collect();
            if items.is_empty() { continue; }
            let lname = look_name(look, dark);
            let maj = majority(&items);
            let page_bg = if dark { [14, 14, 16] } else { [236, 236, 240] };
            let ink = if dark { 0xE8E8EE } else { 0x101014 };
            let bgc = if dark { 0x1A1A1E } else { 0xDADADF };
            let mut groups: Vec<Cell> = Vec::new();
            md.push_str(&format!("\n## {part} | {lname}\n\n"));
            for (gname, phone) in [("phone density (3x): phone and iPhone", true), ("desktop (1x)", false)] {
                let mut gi: Vec<&(&Frame, &Found)> = items.iter().filter(|(f, _)| (f.size != "desktop") == phone).collect();
                if gi.is_empty() { continue; }
                gi.sort_by(|a, b| a.1.variant.cmp(&b.1.variant).then(a.0.state.cmp(&b.0.state)).then(a.0.size.cmp(&b.0.size)));
                // The same look of the same part twice in one picture adds nothing: keep distinct ones.
                let mut seen: Vec<String> = Vec::new();
                let mut cells: Vec<Cell> = Vec::new();
                md.push_str(&format!("### {gname}\n\n| state | size | kind | numbers |\n|---|---|---|---|\n"));
                for (f, x) in gi {
                    // Two instances with the same kind, size and numbers look the same by measure: show two (from
                    // different pages) and list the rest in the table.
                    let key = format!("{}|{}|{:?}", f.size, x.variant, x.nums);
                    let twin = format!("{}|{}|{}|{:?}", f.state, f.size, x.variant, x.nums);
                    let shown = seen.iter().filter(|k| k.starts_with(&key)).count();
                    if seen.contains(&twin) || shown >= 2 { md.push_str(&format!("| {} | {} | {} | (same as above) |\n", f.state, f.size, x.variant)); continue; }
                    seen.push(format!("{key}||{twin}"));
                    seen.push(twin);
                    md.push_str(&format!("| {} | {} | {} | {} |\n", f.state, f.size, x.variant, fmt_nums(&maj, x)));
                    if cells.len() >= 90 { continue; }
                    let c = crop(f, x, page_bg);
                    if cells.len() >= 60 { continue; }
                    let em = 20.0;
                    let width = c.w.max(if phone { 560 } else { 460 });
                    let mut cap = vec![format!("{} | {} | {}", f.state, f.size, x.variant)];
                    cap.extend(wrap(r, &fmt_nums(&maj, x), em, width as f32 - 12.0));
                    let s = strip(gl, r, &cap, width, em, bgc, ink);
                    let mut pic = blank(width, c.h, page_bg);
                    for yy in 0..c.h { pic.rgba[yy * width * 4..][..c.w * 4].copy_from_slice(&c.rgba[yy * c.w * 4..][..c.w * 4]); }
                    cells.push(stack(vec![pic, s], 4, page_bg));
                }
                let title = strip(gl, r, &[format!("{part} | {lname} | {gname} | {} shown", cells.len())], SHEET_W, 30.0, if dark { 0x2A2A40 } else { 0xB8B8D0 }, ink);
                groups.push(title.clone_cell());
                groups.extend(flow_rows(cells, SHEET_W, page_bg));
                md.push('\n');
            }
            // The kit's version, Modern only, at the phone's scale (the kit is drawn at 2 px a point; the phone at 3).
            let mut sheet_cells = Vec::new();
            if look == Look::Modern {
                let kits: Vec<Cell> = kit_files(part, dark).iter().filter_map(|p| kit_cell(p, 1.5, page_bg)).collect();
                if !kits.is_empty() {
                    sheet_cells.push(strip(gl, r, &[format!("Apple kit: {part} (at 3 px a point, as the phone)")], SHEET_W, 30.0, 0x203A20, ink));
                    sheet_cells.extend(flow_rows(kits, SHEET_W, page_bg));
                }
            }
            sheet_cells.extend(groups);
            // Pages of at most 6500 px, cut between lines of crops.
            let mut pages: Vec<Vec<Cell>> = vec![Vec::new()];
            let mut h = 0;
            for c in sheet_cells {
                if h + c.h > 6500 && h > 0 { pages.push(Vec::new()); h = 0; }
                h += c.h + 14;
                pages.last_mut().unwrap().push(c);
            }
            let total = pages.len();
            for (n, mut cells) in pages.into_iter().enumerate() {
                if n > 0 { cells.insert(0, strip(gl, r, &[format!("{part} | {lname} | page {} of {total}", n + 1)], SHEET_W, 30.0, if dark { 0x2A2A40 } else { 0xB8B8D0 }, ink)); }
                let sheet = stack(cells, 14, page_bg);
                let name = format!("{outdir}/{}-{lname}{}.png", part.replace([' ', '/'], "-").replace("--", "-"), if total > 1 { format!("-p{}", n + 1) } else { String::new() });
                let mut rgb = Vec::with_capacity(sheet.w * sheet.h * 3);
                for p in sheet.rgba.chunks(4) { rgb.extend_from_slice(&p[..3]); }
                let _ = std::fs::create_dir_all(outdir);
                image::save_buffer(&name, &rgb, sheet.w as u32, sheet.h as u32, image::ColorType::Rgb8).unwrap();
                written.push(name);
            }
        }
    }
    std::fs::write(format!("{outdir}/parts-numbers.md"), md).unwrap();
    let mut nf = String::from("# States that could not be drawn\n\n");
    for f in failed { nf.push_str(&format!("- {f}\n")); }
    std::fs::write(format!("{outdir}/not-drawn.md"), nf).unwrap();
    println!("{} sheets", written.len());
}

impl Cell {
    fn clone_cell(&self) -> Cell { Cell { w: self.w, h: self.h, rgba: self.rgba.clone() } }
}
