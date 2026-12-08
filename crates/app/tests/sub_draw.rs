//! The subtitle drawing helper, tested on the computer (the app crate itself builds for the phone only).

#[path = "../src/sub_draw.rs"]
mod sub_draw;

use holo_media::ass::SubtitleDoc;
use holo_media::ass_render::AssCompositor;
use sub_draw::render;

/// What the app makes of one cue from the phone's player.
fn one_cue(words: &str) -> SubtitleDoc {
    SubtitleDoc::parse_auto(&format!("1\n00:00:00,000 --> 99:59:59,000\n{words}\n"))
}

#[test]
fn the_next_cue_with_other_words_is_drawn_again() {
    let mut comp = AssCompositor::new();
    let first = one_cue("first words");
    let first_drawn = render(&mut comp, &first, true, 1_000, 640, 360).map(|r| r.3);
    assert_eq!(first_drawn, Some(true), "the first cue is drawn");
    let second = one_cue("other words");
    let second_drawn = render(&mut comp, &second, true, 2_000, 640, 360).map(|r| r.3);
    assert_eq!(second_drawn, Some(true), "a cue with other words must be drawn, not taken for the one before");
}

#[test]
fn the_same_document_is_not_drawn_again_and_again() {
    let mut comp = AssCompositor::new();
    let doc = one_cue("same words");
    assert_eq!(render(&mut comp, &doc, true, 1_000, 640, 360).map(|r| r.3), Some(true));
    assert_eq!(render(&mut comp, &doc, false, 1_100, 640, 360).map(|r| r.3), Some(false));
}
