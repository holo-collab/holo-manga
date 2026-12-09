//! The spaces of every card and label, read off the drawn frames of every page (the picture
//! tool's audit, `tools/shot.sh audit`), must follow the shared ones.
#![cfg(feature = "wgpu")]

#[allow(dead_code)]
#[path = "../examples/shot.rs"]
mod shot;

use manga_core::model::Look;
use manga_platform::gpu::Gl;
use manga_platform::page_pass::PagePass;
use manga_platform::render::{Renderer, RendererConfig};

fn audit(look: Look, size: &str) -> Option<Vec<(String, shot::PageAudit)>> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    Some(shot::audit_all(&gl, &mut r, &mut pages, look, size))
}

/// What the audit still flags, each with its reason, per look and size (page, kind):
/// - Modern "appearance" (phone, iPhone): the card's first row is two lines of words (ink 11.6 from the top) and its last a one-line row ending in a switch (14.0 from the foot): rows of one height hold different things.
/// - Modern, on a computer: the same mixed first and last rows in the side lists.
/// - Classic "browse": its group headers are Classic's own bars, not the shared label.
fn known(look: Look, size: &str) -> &'static [(&'static str, &'static str)] {
    match (look, size) {
        (Look::Modern, "tall") | (Look::Modern, "tall-iphone") => &[("appearance", "top differs from bottom")],
        (Look::Modern, _) => &[("extensions", "top differs from bottom"), ("more", "top differs from bottom"), ("settings", "top differs from bottom"), ("appearance", "top differs from bottom"), ("extensions-empty", "top differs from bottom"), ("extensions-updates", "top differs from bottom")],
        (Look::Classic, "tall-desktop") => &[("browse", "label to card"), ("browse", "card to label"), ("extensions", "label to card"), ("extensions", "card to label"), ("extensions-updates", "label to card"), ("extensions-updates", "card to label")],
        (Look::Classic, _) => &[("browse", "card to label")],
    }
}

#[test]
fn every_section_label_and_card_keeps_the_shared_spaces() {
    for look in [Look::Modern, Look::Classic] {
        for size in ["tall", "tall-iphone", "tall-desktop"] {
            let Some(all) = audit(look, size) else { return eprintln!("no graphics card: skipped") };
            assert!(all.iter().filter(|(_, a)| !a.cards.is_empty()).count() >= 15, "the pages with cards were read");
            let m = shot::majority(&all);
            if size == "tall" {
                // A label's baseline stands at one distance over its card, and a card at one distance over the next label.
                let want = if look == Look::Modern { (14.5, 45.5) } else { (16.5, 43.5) };
                assert!((m[0] - want.0).abs() <= 1.0, "{look:?}: label to card {} (want {})", m[0], want.0);
                assert!((m[5] - want.1).abs() <= 1.0, "{look:?}: card to label {} (want {})", m[5], want.1);
            }
            // The marks start and end on the card's 16 dp inset.
            assert!((m[3] - 16.0).abs() <= 1.0 && (m[4] - 16.0).abs() <= 1.0, "{look:?} {size}: sides {} {}", m[3], m[4]);
            for (page, kind, x, majority) in shot::flags(&all) {
                assert!(known(look, size).contains(&(page.as_str(), kind)), "{look:?} {size} {page}: {kind} is {x}, the others {majority}");
            }
            // The boxes over a page: title, field and buttons on one line, the same padding on four sides.
            for name in ["alert", "text-question", "add-category"] {
                let (_, a) = all.iter().find(|(n, _)| n == name).unwrap();
                assert!(a.boxed.is_some(), "{look:?} {size}: the {name} box was read");
            }
            // The repositories page: the same padding at the top and the foot of its card.
            for name in ["repos", "repos-updates"] {
                let (_, a) = all.iter().find(|(n, _)| n == name).unwrap();
                let c = &a.cards[0];
                assert!((c.top.unwrap() - c.bottom.unwrap()).abs() <= 1.0, "{look:?} {size} {name}: {c:?}");
            }
        }
    }
}

#[test]
fn the_text_card_constants_make_equal_padding() {
    use manga_core::ui::glass_parts as gp;
    // Padding, three lines of the shared pitch, the named gap, the buttons, padding.
    let h = gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP + gp::TEXT_TO_BUTTONS_DP + gp::TEXT_CARD_BUTTON_DP + gp::TEXT_CARD_PAD_DP;
    assert!((h - gp::TEXT_CARD_H_DP).abs() < 0.001);
    assert_eq!(gp::TEXT_CARD_PAD_DP, gp::THUMB_PAD_Y_DP, "the same padding as a picture row");
    assert_eq!(gp::TEXT_TO_BUTTONS_DP, gp::TEXT_GAP_DP + gp::TEXT_HANG_DP);
    assert_eq!(manga_core::ui::REPO_ROW_H, gp::TEXT_CARD_H_DP);
    assert_eq!(manga_core::ui::REPO_LABEL_H, gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP, "the shared label's box");
}
