//! The filled tab icons of the glass tab bars: inside the 24 box, not the outline drawings, solid
//! where they should be and open where something is cut out of them.

use crate::draw_ui::{draw_tab_icon, draw_tab_icon_filled};
use manga_core::ui::MainTab;
use manga_draw::batch::Batch;
use manga_draw::Rgba;

const TABS: [MainTab; 5] = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse, MainTab::More];
/// One grid unit in pixels (a 240 px icon).
const K: f32 = 10.0;
const INK: u32 = 0x101214;

/// The filled icon on a 240 px box from (0, 0).
fn filled(t: MainTab) -> Batch {
    let mut b = Batch::new();
    draw_tab_icon_filled(&mut b, t, 120.0, 120.0, 10.0, 24.0, Rgba::hex(INK));
    b
}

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

fn inked(b: &Batch, x: f32, y: f32) -> bool {
    b.instances().iter().any(|i| {
        let [rx, ry, rw, rh] = i.rect;
        let (radius, width) = (i.params[0].min(rw * 0.5).min(rh * 0.5), i.params[1]);
        let (qx, qy) = ((x - rx - rw * 0.5).abs() - (rw * 0.5 - radius), (y - ry - rh * 0.5).abs() - (rh * 0.5 - radius));
        let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
        dist <= 0.0 && (width <= 0.0 || dist >= -width)
    })
}

fn at(b: &Batch, gx: f32, gy: f32) -> bool {
    inked(b, gx * K, gy * K)
}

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

fn extent(b: &Batch) -> (f32, f32, f32, f32) {
    b.instances().iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |e, i| {
        (e.0.min(i.rect[0] / K), e.1.min(i.rect[1] / K), e.2.max((i.rect[0] + i.rect[2]) / K), e.3.max((i.rect[1] + i.rect[3]) / K))
    })
}

#[test]
fn every_filled_icon_stays_inside_the_24_box_and_sits_in_its_middle() {
    for t in TABS {
        let b = filled(t);
        assert!(!b.instances().is_empty(), "{t:?} draws nothing");
        let e = extent(&b);
        assert!(e.0 >= 0.5 && e.1 >= 0.5 && e.2 <= 23.5 && e.3 <= 23.5, "{t:?} spills: {e:?}");
        assert!(((e.0 + e.2) - 24.0).abs() < 0.8 && ((e.1 + e.3) - 24.0).abs() < 1.6, "{t:?} is off centre: {e:?}");
        // Big enough to read as a filled shape beside Apple's 23 to 25 point ones.
        assert!(e.2 - e.0 >= 18.0 || t == MainTab::More, "{t:?} is {} grid units across", e.2 - e.0);
    }
}

#[test]
fn the_filled_icons_are_not_the_outline_ones() {
    for t in TABS {
        let mut modern = Batch::new();
        draw_tab_icon(&mut modern, t, 11.0 * 240.0 / 22.0, 3.0 * 240.0 / 22.0, 240.0 / 22.0, Rgba::hex(INK), true);
        let mut classic = Batch::new();
        draw_tab_icon(&mut classic, t, 11.0 * 240.0 / 22.0, 3.0 * 240.0 / 22.0, 240.0 / 22.0, Rgba::hex(INK), false);
        assert_ne!(hash(&filled(t)), hash(&modern), "{t:?} is Modern's outline");
        assert_ne!(hash(&filled(t)), hash(&classic), "{t:?} is Classic's outline");
    }
}

#[test]
fn the_filled_icons_are_solid_where_they_are_filled() {
    // Three books, each one solid across (an outline would cross each twice).
    let lib = filled(MainTab::Library);
    assert_eq!(runs(&lib, 12.0), 3, "three solid books");
    assert!(at(&lib, 4.7, 12.0) && at(&lib, 10.7, 12.0), "the standing books are filled in");
    // The bell: one solid body, and the clapper apart under it.
    let bell = filled(MainTab::Updates);
    assert_eq!(runs(&bell, 12.0), 1, "one solid body");
    assert!(at(&bell, 12.0, 10.0) && at(&bell, 6.0, 15.0), "the body is filled in");
    assert!(runs(&bell, 20.3) == 1 && !at(&bell, 12.0, 17.9), "the clapper hangs clear of the rim");
    // The dots.
    let more = filled(MainTab::More);
    assert_eq!(runs(&more, 12.0), 3);
    // A face: filled to near its edge.
    let clock = filled(MainTab::History);
    assert!(at(&clock, 4.0, 12.0) && at(&clock, 20.0, 12.0) && at(&clock, 12.0, 19.5) && !at(&clock, 1.0, 1.0));
    let compass = filled(MainTab::Browse);
    assert!(at(&compass, 4.0, 12.0) && at(&compass, 20.0, 12.0) && at(&compass, 12.0, 19.5) && !at(&compass, 1.0, 1.0));
}

#[test]
fn the_clocks_hands_and_the_compass_needle_are_holes_in_the_fill_not_paint_over_it() {
    let clock = filled(MainTab::History);
    assert!(!at(&clock, 12.0, 8.5), "the long hand is open");
    assert!(!at(&clock, 12.0, 12.0), "the hands meet in an opening");
    assert!(!at(&clock, 14.5, 13.6), "the short hand is open");
    assert!(at(&clock, 17.5, 8.5) && at(&clock, 7.0, 16.0), "the face is solid between the hands");
    let compass = filled(MainTab::Browse);
    assert!(!at(&compass, 9.0, 15.0), "the needle's south half is open");
    assert!(at(&compass, 9.0, 8.5) && at(&compass, 15.5, 15.5), "the face is solid beside the needle");
    // One colour only: nothing is drawn in a stand-in for the glass.
    for t in [MainTab::History, MainTab::Browse] {
        let b = filled(t);
        // Premultiplied colours: the same colour whatever the share of the pixel covered.
        let hue = |c: [f32; 4]| [c[0] / c[3], c[1] / c[3], c[2] / c[3]];
        let first = hue(b.instances()[0].color);
        assert!(b.instances().iter().all(|i| hue(i.color).iter().zip(first).all(|(a, b)| (a - b).abs() < 0.01)), "{t:?} is drawn in one colour only");
    }
}

#[test]
fn a_filled_icon_is_a_modest_number_of_shapes() {
    // At the rail's real size: 26 dp at 1.5625.
    for t in TABS {
        let mut b = Batch::new();
        draw_tab_icon_filled(&mut b, t, 40.0, 40.0, 1.5625, 26.0, Rgba::hex(INK));
        let n = b.instances().len();
        assert!(n < 400, "{t:?} is {n} shapes");
    }
}
