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

fn audit(look: Look, size: &str, dark: bool) -> Option<Vec<(String, shot::PageAudit)>> {
    let gl = Gl::headless()?;
    let mut r = Renderer::new(&gl, RendererConfig::LAUNCHER);
    r.load_fonts();
    let mut pages = PagePass::new(&gl);
    Some(shot::audit_all_in(&gl, &mut r, &mut pages, look, size, dark))
}

#[test]
fn every_section_label_and_card_keeps_the_shared_spaces() {
    for look in [Look::Modern, Look::Classic] {
        // Classic is dark only; Modern is read in both themes (a button's fill and a card's differ much less in the light one).
        for (size, dark) in ["tall", "tall-iphone", "tall-desktop"].into_iter().flat_map(|s| [(s, true), (s, false)]).filter(|(_, dark)| *dark || look == Look::Modern) {
            let Some(all) = audit(look, size, dark) else { return eprintln!("no graphics card: skipped") };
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
            // No page is flagged: every label, card, row mark and question box keeps the shared spaces.
            let flags = shot::flags(&all);
            assert!(flags.is_empty(), "{look:?} {size} dark {dark}: {flags:?}");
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
                // And in the picture's own pixels: from the buttons' drawn bottom edge to the card's bottom edge, the button inset (clear of the corner curve) within 2 px.
                // (Classic's buttons are square boxes, not pills, and are read by the layout alone.)
                assert!(look == Look::Classic || !a.pixel_feet.is_empty(), "{look:?} {size} {name}: the buttons were found in the picture");
                for f in &a.pixel_feet {
                    assert!((f - manga_core::ui::REPO_BUTTON_INSET_DP * a.density).abs() <= 2.0, "{look:?} {size} dark {dark} {name}: button foot {f} px, want {}", manga_core::ui::REPO_BUTTON_INSET_DP * a.density);
                }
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
    assert_eq!(manga_core::ui::REPO_ROW_H, gp::TEXT_CARD_H_DP + manga_core::ui::REPO_TEXT_DROP_DP, "the row is a text card plus the drop that keeps the foot's padding");
    assert_eq!(manga_core::ui::REPO_LABEL_H, gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP, "the shared label's box");
}
