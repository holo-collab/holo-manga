//! One palette for every colour and shape the screens draw with. Classic is today's look;
//! Modern comes in a dark and a light version.

pub use holo_glass::palette::*;
use manga_core::model::Look;
use manga_core::ui::AppState;

/// The palette of what the reader says on its black page (a page that is loading, Retry, the
/// card between chapters): the look's own. Modern's is the reader's dark palette (no glass: this
/// is content).
pub fn reader_content_palette(st: &AppState) -> &'static Palette {
    if st.shown_look() == Look::Classic { &CLASSIC } else { &READER }
}

/// The palette the screens draw with right now.
pub fn palette(st: &AppState) -> &'static Palette {
    if st.shown_look() == Look::Classic {
        if st.classic_flat() { &CLASSIC_DESK } else { &CLASSIC }
    } else if st.dark() {
        &MODERN_DARK
    } else {
        &MODERN_LIGHT
    }
}

/// The text styles the screens draw with right now.
pub fn type_scale(st: &AppState) -> &'static TypeScale {
    palette(st).ty
}

#[cfg(test)]
mod tests {
    use super::*;
    use Role::*;

    #[test]
    fn the_reader_waiting_and_chapter_card_words_use_the_looks_own_palette() {
        let mut st = AppState::new(3.0);
        st.settings.look = Look::Modern;
        let m = reader_content_palette(&st);
        assert!(m.round, "Modern: round shapes");
        assert_eq!(m.ty.size(Heading), MODERN_DARK.ty.size(Heading), "Modern's type");
        assert_eq!(m.accent, MODERN_DARK.accent, "Modern's accent, not Holo blue");
        st.settings.look = Look::Classic;
        let c = reader_content_palette(&st);
        assert!(!c.round && c.accent == CLASSIC.accent, "Classic keeps its own");
    }

    #[test]
    fn chip_words_pass_4_5_on_their_own_chip_in_every_look() {
        for (name, p) in [("classic", CLASSIC), ("dark", MODERN_DARK), ("light", MODERN_LIGHT)] {
            let chip = over(p.ctl, p.ctl_alpha, p.bg);
            let c = contrast(crate::glass::chip_rest_ink(&p), chip);
            assert!(c >= 4.5, "{name}: chip words {:06X} on {chip:06X} are {c:.2}", crate::glass::chip_rest_ink(&p));
        }
    }

    #[test]
    fn modern_light_text_and_glass_controls_meet_wcag_contrast() {
        let hint = crate::glass::field_hint_ink(&MODERN_LIGHT);
        assert!(contrast(hint, MODERN_LIGHT.bg) >= 4.5, "light field hint {hint:06X} on bg");
        assert!(contrast(hint, MODERN_LIGHT.card) >= 4.5, "light field hint {hint:06X} on card");
        assert!(contrast(MODERN_LIGHT.error_text, MODERN_LIGHT.card) >= 4.5, "light error_text on card");
        assert!(contrast(MODERN_LIGHT.warn_text, MODERN_LIGHT.warn_bg) >= 4.5, "light warn_text on warn_bg");
        let frosted_dark = over(0xF8F8FA, 0.72, 0x000000);
        let g = crate::glass::glass_ink(&MODERN_LIGHT, false);
        let g_rgb = (((g.0[0] * 255.0).round() as u32) << 16) | (((g.0[1] * 255.0).round() as u32) << 8) | ((g.0[2] * 255.0).round() as u32);
        assert!(contrast(g_rgb, frosted_dark) >= 4.5, "glass_ink on light glass over black is {g_rgb:06X} on {frosted_dark:06X}");
    }
}
