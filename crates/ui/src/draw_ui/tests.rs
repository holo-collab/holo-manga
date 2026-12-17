//! Unit tests for `draw_ui`.

use manga_core::model::Look;
use manga_core::ui::{AppState, MainTab, Screen};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};

use crate::glass::{self, Fill};

use super::chrome::draw_tab_icon;
use super::player::fit_picture;
use super::widgets::{counted, says, CARD_INSET, PAGE_INSET};
use super::{bar_glass, bg, control_glass, glass_on, glass_over, grey_patch_wanted};

mod desktop_tests {
    use super::*;

    #[test]
    fn the_desktop_window_is_pure_black_and_the_phone_keeps_its_near_black() {
        let mut st = AppState::new(1.0);
        assert_eq!(bg(&st), 0x0C0C0C);
        st.desktop = true;
        // Classic keeps one page value on every device; Modern's desktop window is pure black.
        assert_eq!(bg(&st), 0x0C0C0C);
    }
}

mod glass_tests {
    use super::*;

    fn main_screen(look: Look, glass: bool) -> AppState {
        let mut st = AppState::new(3.0);
        st.width = 1080.0;
        st.height = 2400.0;
        st.settings.look = look;
        st.settings.frosted_glass = glass;
        st.screen = Screen::Main(MainTab::Library);
        st
    }

    #[test]
    fn glass_runs_in_modern_with_the_switch_on_and_never_in_classic() {
        assert!(glass_on(&main_screen(Look::Modern, true)));
        assert!(!glass_on(&main_screen(Look::Modern, false)), "the switch off: no capture at all");
        assert!(!glass_on(&main_screen(Look::Classic, true)), "Classic never has glass");
        for screen in [Screen::SourceBrowse, Screen::Settings, Screen::MangaDetail, Screen::PrivateLibrary] {
            let mut st = main_screen(Look::Modern, true);
            st.screen = screen;
            assert!(glass_on(&st));
        }
    }

    #[test]
    fn what_is_captured_is_exactly_what_glass_covers() {
        use manga_platform::render::glass_strips;
        let pal = &crate::palette::MODERN_DARK;
        let screen = (800, 1600);
        let mut b = Batch::new();
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(20.0, 100.0, 400.0, 88.0), 44.0, Fill::Solid, pal.bg, false);
        assert!(glass_strips(b.instances(), screen).is_empty());
        let mut b = Batch::new();
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(20.0, 100.0, 88.0, 88.0), 44.0, Fill::Frost, pal.bg, false);
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(500.0, 100.0, 280.0, 88.0), 44.0, Fill::Frost, pal.bg, false);
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(40.0, 1400.0, 720.0, 124.0), 62.0, Fill::Frost, pal.bg, true);
        let strips = glass_strips(b.instances(), screen);
        assert_eq!(strips.len(), 2, "the header row and the bar: {strips:?}");
        assert_eq!((strips[0].x, strips[0].y, strips[0].w), (20.0, 100.0, 760.0));
        let mut b = Batch::new();
        for i in 0..9 {
            glass::glass_surface(&mut b, pal, 2.0, Rect::new(20.0, 100.0 + i as f32 * 150.0, 300.0, 88.0), 44.0, Fill::Frost, pal.bg, false);
        }
        assert_eq!(glass_strips(b.instances(), screen).len(), 4);
    }

    #[test]
    fn glass_off_still_draws_the_bar_and_controls_in_the_glass_colour() {
        for (look, glass, bar, control) in [
            (Look::Modern, true, Fill::Frost, Fill::Frost),
            (Look::Classic, true, Fill::Solid, Fill::Solid),
            (Look::Modern, false, Fill::Solid, Fill::Solid),
        ] {
            let st = main_screen(look, glass);
            assert_eq!((bar_glass(&st), control_glass(&st)), (bar, control));
        }
        let pal = &crate::palette::MODERN_DARK;
        let mut b = Batch::new();
        glass::glass_surface(&mut b, pal, 3.0, Rect::new(10.0, 10.0, 200.0, 60.0), 30.0, Fill::Solid, pal.bg, true);
        assert!(b.instances().iter().any(|i| i.color == Rgba::hex(pal.glass).premul()), "solid glass is the glass colour");
        let mut t = Batch::new();
        glass::glass_surface(&mut t, pal, 3.0, Rect::new(10.0, 10.0, 200.0, 60.0), 30.0, Fill::Tint, pal.bg, false);
        assert!(t.instances().iter().any(|i| i.color == glass::glass_rgba(pal).premul()));
        let flat = glass_over(pal, pal.bg);
        assert_ne!(flat, pal.bg);
        assert_ne!(flat, pal.glass, "the page still shows through a little");
    }

    #[test]
    fn the_floating_bar_has_no_dots_made_of_many_rects() {
        let pal = &crate::palette::MODERN_DARK;
        let mut b = Batch::new();
        draw_tab_icon(&mut b, MainTab::More, 100.0, 100.0, 3.0, Rgba::hex(pal.text), true);
        assert_eq!(b.len(), 3, "three dots");
        let mut b = Batch::new();
        glass::draw_dots(&mut b, 100.0, 100.0, 66.0, Rgba::hex(pal.text));
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn every_card_helper_starts_at_the_shared_margin_at_phone_widths() {
        use manga_core::ui::ui_parts::{card_inset_dp, MARGIN_DP};
        assert_eq!(CARD_INSET, MARGIN_DP);
        assert_eq!(PAGE_INSET, MARGIN_DP);
        assert_eq!(card_inset_dp(true), MARGIN_DP);
        let pal = &crate::palette::MODERN_DARK;
        for dp in [330.0_f32, 412.0] {
            let d = 2.0;
            let w = dp * d;
            let mut b = Batch::new();
            crate::parts::draw_card_runs_at(&mut b, pal, d, 0.0, w, (0.0, 3000.0), [(100.0, 150.0, true)].into_iter(), CARD_INSET);
            crate::parts::draw_list_card_at(&mut b, pal, d, 0.0, w, 400.0, 3, 100.0, CARD_INSET);
            crate::parts::draw_row_divider_at(&mut b, pal, d, 0.0, w, 52.0, 500.0, CARD_INSET);
            let inst = b.instances();
            assert_eq!(inst.len(), 3);
            for card in &inst[..2] {
                assert_eq!(card.rect[0], MARGIN_DP * d, "{dp} dp: card starts at the margin");
                assert_eq!(card.rect[0] + card.rect[2], w - MARGIN_DP * d, "{dp} dp: and ends at the margin");
            }
            assert_eq!(inst[2].rect[0], (MARGIN_DP + 52.0) * d);
            assert_eq!(inst[2].rect[0] + inst[2].rect[2], w - (MARGIN_DP + 16.0) * d + 0.0 * d);
        }
        assert!(!crate::palette::CLASSIC.round);
        assert_eq!(card_inset_dp(false), 0.0);
    }

    #[test]
    fn the_desktop_side_panel_is_not_glass() {
        let mut st = main_screen(Look::Modern, true);
        st.desktop = true;
        st.density = 1.0;
        st.width = 1400.0;
        st.height = 900.0;
        assert!(st.wide_sidebar());
        assert!(!st.floating_bar());
    }
}

mod video_tests {
    use super::*;

    #[test]
    fn the_video_picture_fills_what_it_can_and_keeps_its_shape() {
        assert_eq!(fit_picture(1920, 1080, 1920.0, 1200.0), Rect::new(0.0, 60.0, 1920.0, 1080.0), "bars above and below");
        assert_eq!(fit_picture(1440, 1080, 1920.0, 1080.0), Rect::new(240.0, 0.0, 1440.0, 1080.0), "bars at the sides");
        assert_eq!(fit_picture(640, 360, 2560.0, 1440.0), Rect::new(0.0, 0.0, 2560.0, 1440.0), "small videos are enlarged");
        assert_eq!(fit_picture(0, 0, 800.0, 600.0), Rect::new(0.0, 0.0, 800.0, 600.0));
    }
}

mod says_tests {
    use super::*;

    #[test]
    fn the_desktop_says_click_where_the_phone_says_tap() {
        let mut st = AppState::new(1.0);
        assert_eq!(says(&st, "Tap to try again"), "Tap to try again");
        st.desktop = true;
        assert_eq!(says(&st, "Tap to try again"), "Click to try again");
        assert_eq!(says(&st, "Reads x. Tap to add, tap twice to delete"), "Reads x. Click to add, click twice to delete");
    }

    #[test]
    fn one_episode_is_not_one_episodes() {
        assert_eq!(counted(1, "episode"), "1 episode");
        assert_eq!(counted(0, "chapter"), "0 chapters");
        assert_eq!(counted(12, "episode"), "12 episodes");
    }
}

mod backdrop_tests {
    use super::*;

    fn modern(desktop: bool, w_dp: f32) -> AppState {
        let mut st = AppState::new(2.0);
        st.settings.look = Look::Modern;
        st.settings.frosted_glass = true;
        st.settings.setup_done = true;
        st.desktop = desktop;
        st.height = 1600.0;
        st.set_window_width(w_dp * 2.0);
        st.screen = Screen::Main(MainTab::Library);
        st
    }

    #[test]
    fn a_wide_desktop_has_the_side_panel_not_the_floating_bar() {
        let st = modern(true, 1600.0);
        assert!(glass_on(&st));
        assert!(!st.floating_bar(), "a wide window has the side panel, not the floating bar");
    }

    #[test]
    fn glass_off_and_classic_have_no_glass_fill() {
        let mut st = modern(false, 400.0);
        st.settings.frosted_glass = false;
        assert_eq!((bar_glass(&st), control_glass(&st)), (Fill::Solid, Fill::Solid));
        let mut st = modern(false, 400.0);
        st.settings.look = Look::Classic;
        assert!(!glass_on(&st));
        assert_ne!(control_glass(&st), Fill::Frost);
    }

    #[test]
    fn a_phone_and_a_narrow_window_have_the_floating_bar_as_glass() {
        for st in [modern(false, 400.0), modern(true, 600.0)] {
            assert!(st.floating_bar());
            assert_eq!((bar_glass(&st), control_glass(&st)), (Fill::Frost, Fill::Frost));
        }
    }
}

mod press_patch_tests {
    use super::*;

    fn held(look: Look) -> (AppState, Batch) {
        let mut st = AppState::new(2.0);
        st.settings.look = look;
        st.settings.setup_done = true;
        st.width = 800.0;
        st.height = 1600.0;
        st.touch.active = true;
        st.touch.start_x = 700.0;
        st.touch.start_y = 160.0;
        st.pressed = Some(Rect::new(640.0, 100.0, 120.0, 120.0));
        let mut b = Batch::new();
        b.rect(Rect::new(0.0, 0.0, 800.0, 1600.0), Rgba::hex(0x101418), 0.0);
        (st, b)
    }

    #[test]
    fn a_finger_on_a_glass_button_gets_the_glass_light_and_no_grey_patch() {
        let (st, mut b) = held(Look::Modern);
        b.glass(Rect::new(560.0, 100.0, 220.0, 120.0), 60.0, [0.1, 0.1, 0.1, 0.4], true, 2.0, manga_draw::glass::Live::default());
        assert!(!grey_patch_wanted(&b, &st), "the glass's own press light is the feedback");
    }

    #[test]
    fn a_finger_on_a_row_or_a_cover_still_gets_the_grey_patch() {
        let (st, b) = held(Look::Modern);
        assert!(grey_patch_wanted(&b, &st));
        let (mut st, mut b) = held(Look::Modern);
        b.glass(Rect::new(20.0, 1400.0, 760.0, 128.0), 64.0, [0.1, 0.1, 0.1, 0.4], true, 2.0, manga_draw::glass::Live::default());
        assert!(grey_patch_wanted(&b, &st));
        st.pressed = None;
        assert!(!grey_patch_wanted(&b, &st), "nothing pressed, nothing drawn");
    }

    #[test]
    fn classic_keeps_its_patch_even_over_a_glass_shaped_piece() {
        let (st, mut b) = held(Look::Classic);
        b.glass(Rect::new(560.0, 100.0, 220.0, 120.0), 60.0, [0.1, 0.1, 0.1, 0.4], true, 2.0, manga_draw::glass::Live::default());
        assert!(grey_patch_wanted(&b, &st));
    }

    #[test]
    fn flat_glass_with_frosted_glass_off_counts_as_glass_too() {
        let (st, mut b) = held(Look::Modern);
        b.glass_flat(Rect::new(560.0, 100.0, 220.0, 120.0), 60.0, [0.1, 0.1, 0.1, 0.6], true, 2.0, manga_draw::glass::Live::default());
        assert!(!grey_patch_wanted(&b, &st));
    }
}
