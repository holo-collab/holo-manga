//! The small icons: Classic's stay exactly as they were, Modern's are the rounded set.
//! `ICON_SHOTS=/path/prefix cargo test -p manga-ui icon_style` saves a sheet of every icon in
//! both manners (`prefix-classic.pgm`, `prefix-modern.pgm`) for a look by eye.

use crate::draw_ui::draw_tab_icon;
use crate::glass::{draw_line_icon, set_round_icons, LineIcon};
use manga_core::ui::MainTab;
use manga_draw::batch::Batch;
use manga_draw::Rgba;

const ICONS: [LineIcon; 40] = [
    LineIcon::Book, LineIcon::Select, LineIcon::Eye, LineIcon::EyeOff, LineIcon::Down, LineIcon::Tag, LineIcon::Trash, LineIcon::PhoneDown,
    LineIcon::Filter, LineIcon::Arc, LineIcon::Clock, LineIcon::Puzzle, LineIcon::Globe, LineIcon::Pin, LineIcon::PinFilled, LineIcon::Retry,
    LineIcon::Alert, LineIcon::Chev, LineIcon::Plus, LineIcon::Search, LineIcon::PlayOutline, LineIcon::Copy, LineIcon::Lock, LineIcon::Gear,
    LineIcon::Info, LineIcon::Palette, LineIcon::Data, LineIcon::Translate, LineIcon::Reader, LineIcon::Player, LineIcon::Compass, LineIcon::Sliders,
    LineIcon::SkipPrev, LineIcon::SkipNext, LineIcon::Pause, LineIcon::Play, LineIcon::List, LineIcon::Expand, LineIcon::Shrink,
    LineIcon::Rotate,
];
const TABS: [MainTab; 5] = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse, MainTab::More];

/// The icons Modern draws its own way; every other one is the same in both looks.
const ROUNDED: [LineIcon; 21] = [
    LineIcon::Book, LineIcon::Tag, LineIcon::Trash, LineIcon::PhoneDown, LineIcon::Puzzle, LineIcon::Pin, LineIcon::PinFilled, LineIcon::PlayOutline,
    LineIcon::Copy, LineIcon::Lock, LineIcon::Gear, LineIcon::Data, LineIcon::Reader, LineIcon::Player, LineIcon::SkipPrev, LineIcon::SkipNext,
    LineIcon::Play, LineIcon::List, LineIcon::Expand, LineIcon::Shrink, LineIcon::Rotate,
];

/// One grid unit in pixels in these tests (a 240 px icon).
const K: f32 = 10.0;

fn hash(b: &Batch) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for i in b.instances() {
        for v in i.rect.iter().chain(&i.color).chain(&i.params).chain(&i.extra) {
            for byte in v.to_bits().to_le_bytes() {
                h = (h ^ byte as u64).wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

/// A line icon on a 240 px box from (0, 0): grid point (x, y) is at pixel (10x, 10y).
fn line_icon(icon: LineIcon, round: bool) -> Batch {
    set_round_icons(round);
    let mut b = Batch::new();
    draw_line_icon(&mut b, icon, 120.0, 120.0, 240.0, Rgba::hex(0x101214));
    set_round_icons(true);
    b
}

/// The pinned drawing of Classic's tab icons (density 10, as first recorded).
fn tab_icon_pinned(t: MainTab) -> Batch {
    let mut b = Batch::new();
    draw_tab_icon(&mut b, t, 120.0, 40.0, 10.0, Rgba::hex(0x101214), false);
    b
}

/// A tab icon on a 240 px box from (0, 0), like `line_icon`: the bar draws it 22 dp across, so
/// the density is chosen to make one grid unit 10 px.
fn tab_icon(t: MainTab, modern: bool) -> Batch {
    let d = 240.0 / 22.0;
    let mut b = Batch::new();
    draw_tab_icon(&mut b, t, 11.0 * d, 3.0 * d, d, Rgba::hex(0x101214), modern);
    b
}

/// Whether the drawing covers pixel (`x`, `y`).
fn inked(b: &Batch, x: f32, y: f32) -> bool {
    b.instances().iter().any(|i| {
        let [rx, ry, rw, rh] = i.rect;
        let (radius, width) = (i.params[0].min(rw * 0.5).min(rh * 0.5), i.params[1]);
        let (qx, qy) = ((x - rx - rw * 0.5).abs() - (rw * 0.5 - radius), (y - ry - rh * 0.5).abs() - (rh * 0.5 - radius));
        let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
        dist <= 0.0 && (width <= 0.0 || dist >= -width)
    })
}

/// At grid point (`gx`, `gy`).
fn at(b: &Batch, gx: f32, gy: f32) -> bool {
    inked(b, gx * K, gy * K)
}

/// How many separate stretches of ink a level line across the icon meets at grid height `gy`.
fn runs(b: &Batch, gy: f32) -> usize {
    let (mut n, mut on) = (0, false);
    for px in 0..240 {
        let now = inked(b, px as f32 + 0.5, gy * K);
        if now && !on {
            n += 1;
        }
        on = now;
    }
    n
}

/// The box the drawing fills, in grid units: (left, top, right, bottom).
fn extent(b: &Batch) -> (f32, f32, f32, f32) {
    b.instances().iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |e, i| {
        (e.0.min(i.rect[0] / K), e.1.min(i.rect[1] / K), e.2.max((i.rect[0] + i.rect[2]) / K), e.3.max((i.rect[1] + i.rect[3]) / K))
    })
}

#[test]
fn classic_icons_are_drawn_exactly_as_before() {
    let pins: [(LineIcon, u64); 40] = [
        (LineIcon::Book, 0x0bbffc4cf8b5ed9c),
        (LineIcon::Select, 0x4ac02c50c8eff9a2),
        (LineIcon::Eye, 0xfc2d194d2ecf8572),
        (LineIcon::EyeOff, 0x66db02f2eab029e2),
        (LineIcon::Down, 0x97cf0c8765dc118a),
        (LineIcon::Tag, 0xdba360240d006085),
        (LineIcon::Trash, 0xa05d045ebe8c94a6),
        (LineIcon::PhoneDown, 0x297099a8420d239a),
        (LineIcon::Filter, 0xf7e846a797ae70f9),
        (LineIcon::Arc, 0x42a8503aad78f704),
        (LineIcon::Clock, 0xdce4c611118fb347),
        (LineIcon::Puzzle, 0xe53c8ac4d0fc38e9),
        (LineIcon::Globe, 0x90494dee0f0f62f3),
        (LineIcon::Pin, 0xd184757a49ca12aa),
        (LineIcon::PinFilled, 0xcbbbbe133600bc82),
        (LineIcon::Retry, 0xc4ba1b0c940d8189),
        (LineIcon::Alert, 0xc0913c5030512776),
        (LineIcon::Chev, 0xbb94ae548c6d75c4),
        (LineIcon::Plus, 0x4d6d854b510127a5),
        (LineIcon::Search, 0xecfc88e9616ac2a7),
        (LineIcon::PlayOutline, 0x32aa6b58e67abfdf),
        (LineIcon::Copy, 0x486da0ef72a33270),
        (LineIcon::Lock, 0x3d370bc49860df60),
        (LineIcon::Gear, 0xdf1cf102d39eed76),
        (LineIcon::Info, 0xecdad7845906abd6),
        (LineIcon::Palette, 0xf681df20fdf1308d),
        (LineIcon::Data, 0x4faa293807555151),
        (LineIcon::Translate, 0xc6408e10a2160cd9),
        (LineIcon::Reader, 0x7e28a78043bb3a41),
        (LineIcon::Player, 0x0d278eecad46ac55),
        (LineIcon::Compass, 0x1edf892eaeece2c6),
        (LineIcon::Sliders, 0x91287f96388a6d30),
        (LineIcon::SkipPrev, 0xdeff2d06eb831fce),
        (LineIcon::SkipNext, 0x0b4479975cfaec9a),
        (LineIcon::Pause, 0x687d1d257a277cf5),
        (LineIcon::Play, 0x32aa6b58e67abfdf),
        (LineIcon::List, 0x5a821140c7cfb886),
        (LineIcon::Expand, 0xa356c16e52691dcd),
        (LineIcon::Shrink, 0xbbcbd335572d1a11),
        (LineIcon::Rotate, 0x66bacfb1bd6956b1),
    ];
    for (icon, pin) in pins {
        assert_eq!(hash(&line_icon(icon, false)), pin, "Classic's {icon:?} changed");
    }
    let tabs: [(MainTab, u64); 5] = [
        (MainTab::Library, 0xfe3aca8db112433f),
        (MainTab::Updates, 0x512ed2b135c278f4),
        (MainTab::History, 0xc171ca9f7995af85),
        (MainTab::Browse, 0x7b3f6ea9d0d4dc7a),
        (MainTab::More, 0xbeadc866812018ce),
    ];
    for (t, pin) in tabs {
        assert_eq!(hash(&tab_icon_pinned(t)), pin, "Classic's {t:?} tab icon changed");
    }
}

#[test]
fn the_library_tab_is_three_books_with_no_stray_tick() {
    let (classic, modern) = (tab_icon(MainTab::Library, false), tab_icon(MainTab::Library, true));
    // The tick Classic draws under the book's corner: the "dot" at tab size.
    assert!(at(&classic, 5.0, 21.3), "Classic's tick is where this test looks for it");
    // Nothing hangs below the feet of Modern's books.
    for gx in 1..=23 {
        assert!(!at(&modern, gx as f32, 21.3), "ink under the books at x {gx}");
    }
    // Half way up: two standing books and a leaning one, each crossed at both of its sides.
    assert_eq!(runs(&modern, 12.0), 6, "three separate books");
    // The standing books share a foot line and the leaning one rests on it.
    let e = extent(&modern);
    assert!((e.3 - 20.45).abs() < 0.2, "the books stand on one line: {e:?}");
    assert!((e.0 + e.2 - 24.0).abs() < 0.4, "the three sit in the middle of the box: {e:?}");
}

#[test]
fn every_icon_stays_inside_its_box() {
    for round in [false, true] {
        for icon in ICONS {
            let e = extent(&line_icon(icon, round));
            assert!(e.0 >= 0.5 && e.1 >= 0.5 && e.2 <= 23.5 && e.3 <= 23.5, "{icon:?} (round {round}) spills: {e:?}");
        }
    }
    for t in TABS {
        let e = extent(&tab_icon(t, true));
        assert!(e.0 >= 0.5 && e.1 >= 0.5 && e.2 <= 23.5 && e.3 <= 23.5, "{t:?} tab spills: {e:?}");
    }
}

#[test]
fn modern_redraws_the_angular_icons_and_leaves_the_rest() {
    for icon in ICONS {
        let same = hash(&line_icon(icon, false)) == hash(&line_icon(icon, true));
        assert_eq!(same, !ROUNDED.contains(&icon), "{icon:?}");
    }
    // The tabs: the Library and the bell are Modern's own; the clock and the compass are shared.
    for t in [MainTab::Library, MainTab::Updates] {
        assert_ne!(hash(&tab_icon(t, false)), hash(&tab_icon(t, true)), "{t:?}");
    }
    for t in [MainTab::History, MainTab::Browse] {
        assert_eq!(hash(&tab_icon(t, false)), hash(&tab_icon(t, true)), "{t:?}");
    }
}

#[test]
fn the_rounded_shapes_are_what_they_claim() {
    // Settings: a toothed wheel, closed all the way round (Classic's rays leave gaps between).
    let (classic, modern) = (line_icon(LineIcon::Gear, false), line_icon(LineIcon::Gear, true));
    let rim = |b: &Batch, deg: f32| (60..=103).any(|r| at(b, 12.0 + r as f32 * 0.1 * deg.to_radians().cos(), 12.0 + r as f32 * 0.1 * deg.to_radians().sin()));
    for i in 0..16 {
        assert!(rim(&modern, i as f32 * 22.5), "the wheel is open at {} degrees", i as f32 * 22.5);
    }
    assert!(!rim(&classic, 22.5));
    // Delete: two ribs on the can, clear between them.
    let bin = line_icon(LineIcon::Trash, true);
    assert!(at(&bin, 10.1, 13.5) && at(&bin, 13.9, 13.5) && !at(&bin, 12.0, 13.5));
    // The lock has a keyhole.
    assert!(at(&line_icon(LineIcon::Lock, true), 12.0, 15.8) && !at(&line_icon(LineIcon::Lock, false), 12.0, 15.8));
    // Play's point and the captions box's corner are rounded off.
    assert!(at(&line_icon(LineIcon::Play, false), 19.7, 12.0) && !at(&line_icon(LineIcon::Play, true), 19.7, 12.0));
    assert!(at(&line_icon(LineIcon::List, false), 3.3, 5.3) && !at(&line_icon(LineIcon::List, true), 3.3, 5.3));
    // The full-screen corners bend instead of meeting at a point.
    assert!(at(&line_icon(LineIcon::Expand, false), 3.4, 3.4) && !at(&line_icon(LineIcon::Expand, true), 3.4, 3.4));
}

/// A sheet of every icon, large and at 24 px, for a look by eye.
#[test]
fn icon_sheet() {
    let Ok(prefix) = std::env::var("ICON_SHOTS") else { return };
    for (name, round) in [("classic", false), ("modern", true)] {
        let (cols, cell) = (8usize, 300usize);
        let rows = (ICONS.len() + TABS.len() + cols - 1) / cols + 1;
        let (w, h) = (cols * cell, rows * cell);
        let mut px = vec![244u8; w * h];
        let mut put = |b: &Batch, cx: usize, cy: usize, scale: f32| {
            for i in b.instances() {
                let [rx, ry, rw, rh] = i.rect;
                for y in (ry * scale).floor() as i32..=((ry + rh) * scale).ceil() as i32 {
                    for x in (rx * scale).floor() as i32..=((rx + rw) * scale).ceil() as i32 {
                        let mut hit = 0;
                        for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                            let (fx, fy) = ((x as f32 + sx) / scale, (y as f32 + sy) / scale);
                            let (radius, width) = (i.params[0].min(rw * 0.5).min(rh * 0.5), i.params[1]);
                            let (qx, qy) = ((fx - rx - rw * 0.5).abs() - (rw * 0.5 - radius), (fy - ry - rh * 0.5).abs() - (rh * 0.5 - radius));
                            let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
                            if dist <= 0.0 && (width <= 0.0 || dist >= -width) {
                                hit += 1;
                            }
                        }
                        let (ux, uy) = (cx as i32 + x, cy as i32 + y);
                        if hit > 0 && ux >= 0 && uy >= 0 && (ux as usize) < w && (uy as usize) < h {
                            let p = &mut px[uy as usize * w + ux as usize];
                            *p = (*p).min(244 - (224 * hit / 4) as u8);
                        }
                    }
                }
            }
        };
        let mut slot = 0;
        for t in TABS {
            let b = tab_icon(t, round);
            put(&b, slot % cols * cell + 20, slot / cols * cell + 20, 0.8);
            put(&b, slot % cols * cell + 240, slot / cols * cell + 30, 0.1);
            put(&b, slot % cols * cell + 240, slot / cols * cell + 80, 0.2);
            slot += 1;
        }
        slot = cols;
        for icon in ICONS {
            let b = line_icon(icon, round);
            put(&b, slot % cols * cell + 20, slot / cols * cell + 20, 0.8);
            put(&b, slot % cols * cell + 240, slot / cols * cell + 30, 0.1);
            put(&b, slot % cols * cell + 240, slot / cols * cell + 80, 0.2);
            slot += 1;
        }
        let mut out = format!("P5\n{w} {h}\n255\n").into_bytes();
        out.extend(px);
        std::fs::write(format!("{prefix}-{name}.pgm"), out).unwrap();
    }
}

/// Classic on a Modern layout draws in square mode, but its clock and compass are still circles.
#[test]
fn classics_clock_and_compass_stay_round_in_square_mode() {
    manga_draw::batch::set_square(true);
    for t in [MainTab::History, MainTab::Browse] {
        let b = tab_icon_pinned(t);
        let ring = b.instances().iter().any(|i| i.params[0] > 5.0 && (i.rect[2] - i.rect[3]).abs() < 0.5 && i.params[1] > 0.0);
        assert!(ring, "{t:?}: the ring is square in square mode");
    }
    manga_draw::batch::set_square(false);
}

#[test]
fn the_chapter_list_icon_has_round_bullets_in_modern_and_square_ones_in_classic() {
    let (classic, modern) = (line_icon(LineIcon::Chapters, false), line_icon(LineIcon::Chapters, true));
    assert_ne!(hash(&classic), hash(&modern), "Modern draws its own");
    // The corner of the first bullet's box: Classic's square has it, Modern's round dot does not.
    assert!(at(&classic, 3.4, 5.0) && !at(&modern, 3.4, 5.0));
    // Both are solid at the bullet's middle.
    assert!(at(&classic, 4.9, 6.5) && at(&modern, 4.8, 6.5));
    for b in [&classic, &modern] {
        for y in [6.5, 12.0, 17.5] {
            assert!(at(b, 15.0, y), "a line for each bullet at {y}");
        }
        let (x0, y0, x1, y1) = extent(b);
        assert!(x0 >= 2.0 && x1 <= 22.0 && y0 >= 3.0 && y1 <= 21.0, "inside the 24 grid: {:?}", (x0, y0, x1, y1));
    }
}

#[test]
fn more_lead_icons_share_one_vertical_centreline() {
    let more_icons = [
        LineIcon::PhoneDown,
        LineIcon::EyeOff,
        LineIcon::Lock,
        LineIcon::Tag,
        LineIcon::Globe,
        LineIcon::Down,
        LineIcon::Puzzle,
        LineIcon::Translate,
        LineIcon::Gear,
        LineIcon::Info,
    ];
    let d = 3.0_f32;
    let cx = 28.0 * d;
    let cy = 100.0 * d;
    for round in [false, true] {
        set_round_icons(round);
        for icon in more_icons {
            let mut b = Batch::new();
            crate::glass::draw_lead_icon(&mut b, icon, cx, cy, 22.0 * d, Rgba::hex(0x101214));
            let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
            for inst in b.instances() {
                min_x = min_x.min(inst.rect[0]);
                max_x = max_x.max(inst.rect[0] + inst.rect[2]);
            }
            let mid_x = (min_x + max_x) * 0.5;
            assert!((mid_x - cx).abs() < 0.01, "{icon:?} (round={round}): mid_x={mid_x} != cx={cx}");
            assert!(min_x >= cx - 12.0 * d - 0.01 && max_x <= cx + 12.0 * d + 0.01, "{icon:?} (round={round}): overflows 24dp lead slot [{min_x}, {max_x}] around {cx}");
        }
    }
    set_round_icons(true);
}
