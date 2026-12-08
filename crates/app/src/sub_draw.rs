//! Drawing the subtitle that is on screen. The picture the compositor makes for a cue is kept
//! under a key made of the cue's size, count, start and end only, never its words. The phone's
//! player hands over one cue at a time and the app makes each one a one-cue document that lasts
//! all along, so every cue has the same start and end: the next cue's words looked like the
//! picture already held and were never drawn.

use holo_media::ass::SubtitleDoc;
use holo_media::ass_render::AssCompositor;

/// The subtitle picture for `time_ms` as the compositor gives it: (width, height, pixels,
/// changed). `new_doc` says the document is not the one drawn last time, so what the compositor
/// holds for the old one is let go first.
pub(crate) fn render<'a>(
    comp: &'a mut AssCompositor,
    doc: &SubtitleDoc,
    new_doc: bool,
    time_ms: i64,
    w: u32,
    h: u32,
) -> Option<(u32, u32, &'a [u8], bool)> {
    if new_doc {
        // Lets go of the kept picture and its key (there are no embedded fonts to keep here).
        comp.clear_embedded_fonts();
    }
    comp.render(doc, time_ms, 0, w, h, 100)
}
