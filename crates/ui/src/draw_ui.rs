//! 1:1 Mihon Layout in Authentic Dark Holo Style — 1-Draw-Call OpenGL ES 3.0 UI & 120Hz GPU Reader.


use manga_core::model::{Look, ThemeMode, LibraryDisplay, LibrarySort, MangaItem, MediaKind, ReaderMode};
use manga_core::ui::{DoneMark, SetupPage, ListStatus, SETUP_EVERY, LANG_CHIP_RIGHT, ExtRow, EXT_CHIPS, CardButton, UpdButton, SourceButton, SourceRow, MoreRow, ErrButton, DlButton, DlRow, DlState, HistoryRow, TitleButton, TitleMenu, FilterRow, SourceFilter, clock_hms, run_status_line, TL_RUN_ROW_H, ModelRow, TL_MODEL_ROW_H, 
    AppState, BrowseFeed, BrowseSubTab, LibSheetTab, MainTab, Screen,
    SettingsSection, UpdatesRow,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::fonts::Weight;
use manga_platform::page_pass::PagePass;
use manga_platform::render::Renderer;

use crate::palette::{palette, Palette, Role, CLASSIC, READER, READER_INK, READER_INK_SOFT};
use crate::glass::{self, Fill, LineIcon};
use crate::parts::{draw_button, draw_section_label};
use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{button_h_dp, button_rect, button_width, label_baseline, ButtonKind, ButtonSize};

/// The screen's background: the palette's page colour, or its desktop one in the desktop window.
pub(crate) fn bg(st: &AppState) -> u32 {
    let pal = palette(st);
    if st.desktop { pal.bg_desktop } else { pal.bg }
}

/// Frosted glass is drawn on the main screens (the ones with the bars), in Modern with the
/// switch on. Anywhere else, and in Classic, nothing about it runs.
pub(crate) fn glass_on(st: &AppState) -> bool {
    st.settings.frosted_glass && st.shown_look() == Look::Modern
}

/// How a bar the page scrolls under (the tab bar, the desktop's sidebar) is filled: frosted
/// where the backdrop is captured, else solid in the glass colour.
pub(crate) fn bar_glass(st: &AppState) -> Fill {
    if glass_on(st) { Fill::Frost } else { Fill::Solid }
}

/// How a control that sits on plain page (a header capsule, a sheet, a menu) is filled: the
/// glass colour over the page, or solid in the glass colour when glass is off. (Nothing
/// passes under a header any more: it is plain page and only its controls are glass.)
pub(crate) fn control_glass(st: &AppState) -> Fill {
    // Classic on a computer is plain colour whatever Frosted glass says.
    if st.classic_flat() {
        return Fill::Solid;
    }
    match (st.settings.frosted_glass, st.shown_look()) {
        (true, Look::Modern) => Fill::Frost,
        (true, _) => Fill::Tint,
        (false, _) => Fill::Solid,
    }
}

/// What a solid copy of the glass looks like over `under`, for drawing icon gaps in it.
pub(crate) fn glass_over(pal: &Palette, under: u32) -> u32 {
    let a = pal.glass_alpha;
    let mix = |sh: u32| (((pal.glass >> sh) & 0xFF) as f32 * a + ((under >> sh) & 0xFF) as f32 * (1.0 - a)).round() as u32;
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

/// The page pass's name for the desktop's current video picture.
pub const VIDEO_FRAME: &str = "video";

/// Everything drawn from here on opens over the page: it is painted over the page's glass
/// thumbs and knobs, which are painted after the page at the place its controls begin. The one
/// place this is said for every overlay (dialogs, menus, lists, panels, messages).
pub(crate) fn begin_overlays(batch: &mut Batch) {
    batch.controls_no_later_than(batch.len());
}

#[cfg(test)]
thread_local! {
    /// Where the overlays began in the last frame `draw_app` made (tests only).
    pub(crate) static OVER_FROM: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn draw_app(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
) {
    // Modern: a press on a small piece of glass lights it and grows it (the springs are in
    // `st.motion`; the renderer finds which glass the pointer is on).
    // (Classic in a computer's window has no glass to press: nothing grows or lights.)
    let modern = palette(st).round && !palette(st).square;
    let down = modern && st.touch.active && !st.touch.moved;
    r.press = manga_platform::render::GlassPress {
        down,
        // The touch is in the page's own positions; what is drawn beside the side panel is shifted.
        at: (st.touch.start_x + st.frame_shift(), st.touch.start_y),
        value: if modern { st.motion.press[0].x.clamp(0.0, 1.0) } else { 0.0 },
        scale: if modern { st.motion.scale[0].x } else { 1.0 },
        max_h: 90.0 * st.density,
    };
    // Switches and the marks of segmented controls find their own springs by where they sit.
    manga_core::motion::set_frame(st.motion.reduced || !st.modern_look(), manga_core::ui::page_key(&st.screen), st.scroll_y);
    // Where the pointer is held (the page's own positions) and whether switches and segmented
    // controls may take on glass: Modern with Frosted glass on only.
    manga_core::motion::set_touch(if st.touch.active && !st.touch.moved { Some((st.touch.start_x, st.touch.start_y)) } else { None });
    manga_core::motion::set_lens(glass_on(st));
    // Modern draws its small icons rounded; Classic keeps its own.
    glass::set_round_icons(modern);
    manga_draw::batch::set_square(palette(st).square);
    // A new page may have just been opened: its slide starts with this frame.
    st.settle_instantly();
    st.page_change_seen();
    draw_app_frame(gl, r, page_pass, batch, st);
    if st.past_end_of_subpage() {
        // The page got shorter under a remembered place (a window made smaller, a list that
        // emptied): drawn again at its end rather than left as a blank page until the next touch.
        st.scroll_y = st.max_scroll.max(0.0);
        st.fling_vel = 0.0;
        draw_app_frame(gl, r, page_pass, batch, st);
    }
    manga_draw::batch::set_square(false);
    crate::grow::idle(st);
    // The tab mark slides only if the bar was already on screen (not after the reader, say).
    st.bar_seen = !matches!(st.screen, Screen::Reader | Screen::Player) && (st.floating_bar() || st.rail_on());
    st.press_over = if modern { r.pressed_glass() } else { None };
}

/// The sheets, questions, lists and notices of the normal interface over the page, and the
/// toast; split out so a big-screen page can have them drawn over it too.
pub(crate) fn draw_overlay_pass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let over_from = batch.len();
    #[cfg(test)]
    OVER_FROM.with(|c| c.set(over_from));
    begin_overlays(batch);
    if st.lib_sheet_open && !st.pop_glass() {
        draw_lib_sheet(gl, r, batch, st);
    }
    if st.migrate_confirm.is_some() && !st.pop_glass() {
        draw_migrate_confirm_sheet(gl, r, batch, st, false);
    }

    // A list opened from the tracking sheet stands above the sheet: it is drawn after it.
    let tracking_open = st.tracking_panel().is_some();
    if st.choice_menu.is_some() && !st.pop_glass() && !tracking_open {
        draw_choice_list(gl, r, batch, st);
    }
    if st.cover_menu.is_some() && !st.pop_glass() {
        crate::library_draw::draw_cover_menu(gl, r, batch, st);
    }
    if st.history_dialog.is_some() {
        crate::pages_draw::draw_history_dialog(gl, r, batch, st);
    }
    if st.addons.asking_delete.is_some() || st.addons.asking_source.is_some() {
        crate::addons_draw::draw_addon_dialog(gl, r, batch, st);
    }
    if st.torrentio_notice {
        crate::addons_draw::draw_torrentio_notice(gl, r, batch, st);
    }
    // The Download list is a sheet like the others; the title's glass menus move on their own.
    let mut over_to = batch.len();
    if st.screen == Screen::MangaDetail {
        crate::title_draw::draw_title_overlays(gl, r, batch, st);
        if st.dl_sheet().is_some() {
            over_to = batch.len();
        }
    }
    // A glass list from a control moves on its own (it is not part of the rising sheets).
    if st.pop_glass() && (st.choice_menu.is_some() || st.cover_menu.is_some() || st.pop_ghost.is_some()) && !(tracking_open && st.choice_menu.is_some()) {
        crate::title_draw::draw_pop_menu(gl, r, batch, st);
    }
    crate::lib_panel_draw::draw_lib_panel(gl, r, batch, st);
    crate::title_draw::draw_dl_panel(gl, r, batch, st);
    crate::jump_draw::draw_pick_panel(gl, r, batch, st);
    draw_migrate_panel(gl, r, batch, st);
    crate::tracking_draw::draw_tracking_panel(gl, r, batch, st);
    if tracking_open && st.choice_menu.is_some() {
        if st.pop_glass() {
            crate::title_draw::draw_pop_menu(gl, r, batch, st);
        } else {
            draw_choice_list(gl, r, batch, st);
        }
    }
    crate::tracking_draw::draw_tracking_alert(gl, r, batch, st);
    let pill_from = batch.len();
    draw_toast(gl, r, batch, st);
    let pill_to = batch.len();
    crate::overlay_motion::finish(batch, st, (over_from, over_to), (pill_from, pill_to));
    crate::pick_dissolve::finish(batch, st);
    crate::page_slide::finish(batch, st);
}

fn draw_app_frame(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    // A page beside the desktop's sidebar is laid out in the narrower width it leaves.
    st.fit_frame();
    // Reader, player and first-start pages keep the whole window; every other page is moved
    // beside the side panel at the end of the frame, and a capture along the way moves it too.
    r.page_shift = if matches!(st.screen, Screen::Reader | Screen::Player | Screen::Setup(_)) { 0.0 } else { st.frame_shift() };
    let screen = (st.window_w() as i32, st.height as i32);
    let screen_u = (st.window_w() as u32, st.height as u32);

    r.begin_frame();
    batch.clear();
    if crate::big_draw::owns_frame(st) {
        if st.big_kept_panel_over_page() {
            // A panel of the normal interface over a big page: the page as it was, under a
            // flat dark layer, then the panel, then the highlight and the hints.
            crate::big_draw::draw_page_behind_panel(gl, r, batch, st);
            draw_overlay_pass(gl, r, batch, st);
            crate::big_draw::draw_over(gl, r, batch, st);
            r.draw(gl, batch, screen);
        } else {
            crate::big_draw::draw_big(gl, r, batch, st, screen);
        }
        return;
    }
    st.spinner_drawn = false;
    st.indicator_drawn = false;

    if st.screen == Screen::Reader {
        draw_reader_screen(gl, r, page_pass, batch, st, screen, screen_u);
        return;
    }
    if st.screen == Screen::Player && (st.desktop || st.video_as_pictures) {
        // The desktop's video comes as pictures in the page pass; the phone's controls go on top.
        manga_platform::gpu::clear(gl, screen);
        if let Some((vw, vh)) = page_pass.size(VIDEO_FRAME) {
            page_pass.draw(gl, screen_u, VIDEO_FRAME, fit_picture(vw, vh, st.width, st.height), 1.0);
        }
        draw_player_overlay(gl, r, batch, st);
        draw_hover(gl, r, batch, st);
        crate::big_draw::draw_over(gl, r, batch, st);
        r.draw_layer(gl, batch, screen, false);
        return;
    }
    if st.screen == Screen::Player {
        // The video itself was drawn by lib.rs; this adds the controls on top.
        draw_player_overlay(gl, r, batch, st);
        draw_hover(gl, r, batch, st);
        crate::big_draw::draw_over(gl, r, batch, st);
        r.draw_layer(gl, batch, screen, false);
        return;
    }

    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(bg(st)), 0.0);

    match st.screen.clone() {
        Screen::Main(tab) => {
            draw_main_content(gl, r, batch, st, tab);
            if st.scroll_y > st.max_scroll.max(0.0) + 0.5 && !st.touch.active {
                // A remembered place past the end of a list that has since got shorter:
                // draw the page again at its end rather than show empty space.
                st.scroll_y = st.max_scroll.max(0.0);
                batch.clear();
                batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(bg(st)), 0.0);
                draw_main_content(gl, r, batch, st, tab);
            }
            if matches!(tab, MainTab::Library | MainTab::Updates) {
                crate::library_draw::draw_pull_spinner(batch, st);
            }
            // The shrunk bar's and the pill's words are measured before the frosted strips are
            // captured, so the strips are the size the bars will be.
            crate::library_draw::measure_words(r, st);
            if st.floating_bar() && !st.bottom_bar_hidden_by_keyboard() {
                batch.mark_controls();
                // The page colour washed up behind the bar (it is part of what the bar blurs).
                let (w, h, fade_h) = (st.width, st.height, 130.0 * st.density);
                glass::draw_bottom_fade(batch, pal, st.density, w, h, fade_h, bg(st));
                draw_strip_under_bar(batch, st);
            }
            draw_main_header(gl, r, batch, st, tab);
            if tab == MainTab::Library && !st.library_flow() {
                if let Some(sync) = st.lib_sync.as_ref() {
                    // Library update progress along the bottom edge of the header.
                    let frac = sync.done as f32 / sync.total.max(1) as f32;
                    let d = st.density;
                    let h = if pal.round && !pal.square { crate::loading::BAR_DP } else { crate::loading::CLASSIC_BAR_DP } * d;
                    draw_progress_bar(batch, pal, st.content_left(), st.header_bottom() - h, st.content_width(), h, frac);
                }
            }
            draw_navigation(gl, r, batch, st, tab);
            if matches!(tab, MainTab::Library | MainTab::Updates) {
                let from = batch.len();
                crate::library_draw::draw_pill(gl, r, batch, st);
                let to = batch.len();
                crate::overlay_motion::finish_library_pill(batch, st, from, to);
            }
        }
        Screen::PrivateLibrary => {
            draw_private_settings(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Private library", &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SourceBrowse => {
            draw_source_browse(gl, r, batch, st);
            let title = st
                .active_source
                .as_ref()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Source".into());
            draw_sub_header_with_search(gl, r, batch, st, &title, true, true);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::GlobalSearch => {
            draw_grouped_search(gl, r, batch, st, false);
            let title = format!("Search ({}): {}", st.global_results.len(), st.global_query);
            draw_search_header_with_lang(gl, r, batch, st, &title);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::MangaDetail if st.title_flow_on() => crate::title_draw::draw_title_glass(gl, r, batch, st, screen),
        Screen::MangaDetail => {
            draw_manga_detail(gl, r, batch, st);
            let title = st
                .detail_manga
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_else(|| "Manga".into());
            if st.selecting_chapters() {
                draw_selection_header(gl, r, batch, st);
            } else {
                draw_sub_header(gl, r, batch, st, &title, &[""]);
                let d = st.density;
                if pal.round {
                    // The refresh button is the one control in the header: a round glass button.
                    let b = st.header_rects().boxes[0];
                    let glass_bg = glass_over(pal, bg(st));
                    draw_refresh_icon(batch, pal, b.x + b.w * 0.5, b.y + b.h * 0.5, d, glass::glass_ink(pal, false), Rgba::hex(glass_bg));
                } else {
                    draw_sync_icon(batch, st.width - 28.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
                }
            }
        }
        Screen::BulkMigrate => {
            draw_bulk_migrate(gl, r, batch, st);
            let title = match st.bulk.as_ref() {
                Some(b) if b.searching() => format!("{} of {} matched · searching", b.found(), b.items.len()),
                Some(b) => format!("{} of {} matched", b.found(), b.items.len()),
                None => "Migrate".into(),
            };
            draw_sub_header(gl, r, batch, st, &title, &[]);
        }
        Screen::Translations => {
            draw_translations(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, manga_core::ui::TRANSLATIONS_TITLE, &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Downloads => {
            if palette(st).round {
                crate::settings_draw::draw_downloads_glass(gl, r, batch, st);
            } else {
                draw_downloads(gl, r, batch, st);
            }
            draw_sub_header(gl, r, batch, st, "Downloads", &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Addons => {
            crate::addons_draw::draw_addons(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Add-ons", &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::TranslateModels => {
            draw_model_picker(gl, r, batch, st);
            draw_sub_header_with_search(gl, r, batch, st, "Model", false, true);
        }
        Screen::TranslateLanguages => {
            draw_language_picker(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Translate into", &[]);
        }
        Screen::TrackingLog | Screen::TrackingLinkLibrary => {
            crate::tracking_draw::draw_tracking_page(gl, r, batch, st);
            let title = st.tracking_page_title();
            let word = if st.screen == Screen::TrackingLinkLibrary { st.library_header_word() } else { "" };
            draw_sub_header(gl, r, batch, st, title, &[word]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::TranslationLog => {
            draw_translation_log(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Translation details", &[]);
        }
        Screen::Setup(_) => draw_setup(gl, r, batch, st),
        Screen::Languages => {
            draw_languages(gl, r, batch, st);
            draw_sub_header_with_search(gl, r, batch, st, "Languages", false, true);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SourceFilters => {
            draw_source_filters(gl, r, batch, st);
            let title = st.active_source.as_ref().map(|s| format!("Filters · {}", s.name)).unwrap_or_else(|| "Filters".into());
            draw_sub_header(gl, r, batch, st, &title, &[]);
        }
        Screen::UpdateErrors => {
            draw_update_errors(gl, r, batch, st);
            let title = format!("Update errors ({})", st.update_errors.len());
            draw_sub_header(gl, r, batch, st, &title, &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Extensions => {
            let hb = st.header_bottom();
            let view_h = (st.page_bottom() - hb).max(1.0);
            draw_repos_body(gl, r, batch, st, hb, view_h);
            draw_sub_header(gl, r, batch, st, "Extension repositories", &["Add repo"]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Categories => {
            draw_categories(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Categories", &[manga_core::ui::CATEGORIES_ADD_WORD]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::MigrateList => {
            draw_migrate_list(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Move library to another source", &[]);
        }
        Screen::MigrateSource => {
            draw_migrate_source(gl, r, batch, st);
            let title = format!("Migrate · {}", st.migrate_source_name);
            draw_sub_header(gl, r, batch, st, &title, &[]);
        }
        Screen::MigrateSearch => {
            draw_grouped_search(gl, r, batch, st, true);
            let title = format!("Migrate ({}): {}", st.migrate_results.len(), st.migrate_query);
            draw_search_header_with_lang(gl, r, batch, st, &title);
        }
        Screen::Settings if st.settings_wide() => {
            crate::settings_draw::draw_settings_wide(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Settings", &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Settings => {
            draw_settings_hub(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, "Settings", &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SettingsSub(sec) => {
            if palette(st).round && sec == SettingsSection::Appearance {
                crate::settings_draw::draw_appearance_glass(gl, r, batch, st);
            } else {
                draw_settings_sub(gl, r, batch, st, sec);
            }
            let title = if sec == SettingsSection::Extension { st.ext_settings_title() } else { sec.title().to_string() };
            draw_sub_header(gl, r, batch, st, &title, &[]);
            if st.more_two_col() {
                crate::settings_draw::draw_more_list(gl, r, batch, st);
            } else if st.settings_two_pane() {
                crate::settings_draw::draw_settings_list(gl, r, batch, st);
            }
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Reader | Screen::Player => {}
    }

    if st.search_morphing() {
        // The old header's words and controls leave as the field grows (and return as it
        // shrinks), before the glass field samples the page under it.
        let keep = 1.0 - st.search_cover();
        let band = Rect::new(st.content_left(), 0.0, st.content_width(), st.header_bottom());
        let from = batch.controls_from();
        let n = batch.len();
        batch.map_range(from, n, |mut i| {
            let (cx, cy) = (i.rect[0] + i.rect[2] * 0.5, i.rect[1] + i.rect[3] * 0.5);
            if cx >= band.x && cx <= band.x + band.w && cy >= 0.0 && cy <= band.y + band.h {
                for c in &mut i.color {
                    *c *= keep;
                }
            }
            i
        });
        draw_inline_field(batch, st, st.search_morph());
    }

    let over = batch.len();
    draw_overlay_pass(gl, r, batch, st);
    let over_to = batch.len();
    let side = st.side_frame();
    if side > 0.0 {
        // Everything above was laid out beside the sidebar, in the column: move it there,
        // fill the gutters of the header and the page, then draw the sidebar.
        let shift = st.frame_shift();
        batch.shift_x(0, shift);
        fill_gutters(batch, st, side, shift - side);
        if st.desktop {
            draw_sidebar(gl, r, batch, st, st.home_tab(), side);
        } else {
            draw_glass_rail(gl, r, batch, st, st.bar_tab().unwrap_or_else(|| st.home_tab()));
        }
        // The sheets, questions and lists go over the sidebar and the gutters too (a question
        // dims and is centred in the whole window): they were drawn with the page, in its own
        // positions, and are painted last.
        batch.move_to_end(over, over_to);
    }
    draw_hover(gl, r, batch, st);
    // Phone: a light over whatever the finger is on.
    if let Some(p) = st.pressed && grey_patch_wanted(batch, st) {
        batch.rect(p, Rgba::hex(pal.text).with_alpha(0.12), wash_r(pal, st.density, p));
    }
    // The phone's own question box is over everything, the finger's light included.
    if st.phone_prompt.is_some() && !st.desktop {
        crate::text_dialog::draw_phone_prompt(gl, r, batch, st);
    }
    crate::big_draw::draw_over(gl, r, batch, st);
    r.draw(gl, batch, screen);
}

/// The finger's grey light over what it is on (the phone's feedback for rows, covers and the
/// like). Modern's glass lights itself from the finger, so a patch on top of that is left out.
fn grey_patch_wanted(batch: &Batch, st: &AppState) -> bool {
    if st.pressed.is_none() {
        return false;
    }
    let pal = palette(st);
    if !pal.round || pal.square {
        return true;
    }
    let at = (st.touch.start_x + st.frame_shift(), st.touch.start_y);
    manga_platform::render::glass_under(batch.instances(), at, 90.0 * st.density).is_none()
}

/// A list page is narrower than the room beside the sidebar: the strips left and right of its
/// column get the page colour and the header band's colour and line, so the header runs the
/// whole way across.
fn fill_gutters(batch: &mut Batch, st: &AppState, side: f32, inset: f32) {
    let pal = palette(st);
    let d = st.density;
    let ww = st.window_w();
    let hb = st.header_bottom();
    // The strip left of the column (past the sidebar) and the one right of it, which also holds
    // Modern's 16 dp right margin.
    let right = side + inset + st.width;
    // Settings' list of sections lies in the strip left of the page: not covered.
    for (x, w) in [(side, inset - st.pane_left()), (right, ww - right)] {
        if w <= 0.5 {
            continue;
        }
        batch.rect(Rect::new(x, 0.0, w, st.height), Rgba::hex(bg(st)), 0.0);
        if st.shown_look() == Look::Classic && !pal.round {
            batch.rect(Rect::new(x, 0.0, w, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
            if st.framed_main() {
                batch.rect(Rect::new(x, hb - d, w, d), Rgba::hex(pal.div), 0.0);
            } else {
                batch.rect(Rect::new(x, hb - 2.0 * d, w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
            }
        }
    }
}

/// Desktop: a light wash over the button under the mouse, and after a moment, for a
/// button that is only an icon, a tip saying what it does. In window positions.
fn draw_hover(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    if pal.round && !pal.square {
        // Modern: the light eases in on the control the mouse is on and out on the one it left,
        // quickly and without a bounce (a mouse is calmer than a finger).
        let cur = st.hover.filter(|(s, _)| st.hover_light_allowed(s.rect)).map(|(s, _)| {
            let (t, b) = st.hover_wash_corners(s.rect);
            (s.rect, t, b)
        });
        if cur.map(|c| c.0) != st.hover_shown.map(|c| c.0) {
            if st.hover_shown.is_some() {
                st.hover_left = st.hover_shown;
                st.motion.hover_out.x = st.motion.hover_in.x;
                st.motion.hover_out.v = 0.0;
                st.motion.hover_out.go(0.0);
            }
            st.hover_shown = cur;
            st.motion.hover_in.x = 0.0;
            st.motion.hover_in.v = 0.0;
            st.motion.hover_in.go(if cur.is_some() { 1.0 } else { 0.0 });
        }
        for (light, a) in [(st.hover_left, st.motion.hover_out.x), (st.hover_shown, st.motion.hover_in.x)] {
            let Some((rect, top, bottom)) = light else { continue };
            if !st.hover_light_allowed(rect) {
                continue;
            }
            // A row of the two-column page's list is lit as a capsule, more faintly than the
            // chosen one.
            let in_list = st.is_more_list_spot(rect) || st.is_side_row_spot(rect);
            let rr = if in_list { rect.h * 0.5 } else { wash_r(pal, d, rect) };
            // The light is in window positions; the menu's lines are in the page's own.
            let shift = st.frame_shift();
            let (page_rect, gate) = st.menu_light(Rect::new(rect.x - shift, rect.y, rect.w, rect.h));
            let rect = Rect::new(page_rect.x + shift, page_rect.y, page_rect.w, page_rect.h);
            let a = a * gate;
            if a > 0.003 {
                let strength = if in_list { 0.05 } else { 0.08 };
                batch.rect_tb(rect, Rgba::hex(pal.text).with_alpha(strength * a.clamp(0.0, 1.0)), if top { rr } else { 0.0 }, if bottom { rr } else { 0.0 });
            }
        }
        if !st.motion.hover_out.is_moving() {
            st.hover_left = None;
        }
    } else if let Some((spot, _)) = st.hover {
        let (top, bottom) = st.hover_wash_corners(spot.rect);
        let rr = wash_r(pal, d, spot.rect);
        batch.rect_tb(spot.rect, Rgba::hex(pal.text).with_alpha(0.08), if top { rr } else { 0.0 }, if bottom { rr } else { 0.0 });
    }
    if st.hover.is_none() {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_millis() as u64).unwrap_or(0);
    if st.hover_tip_pending(now) {
        st.spinner_drawn = true; // keep drawing until the tip is due
    }
    let Some((tip, at)) = st.hover_tip(now) else { return };
    let ww = st.window_w();
    let em = pal.px(Role::Meta, d);
    let tw = r.measure(tip, em, ww, pal.weight(Role::Meta));
    let (bw, bh) = (tw + 20.0 * d, 28.0 * d);
    // Under the button, but never over another control (the chips under Back, say).
    let avoid = st.tip_avoid_rects();
    let tb = manga_core::ui::tip_box(at, (bw, bh), (ww, st.height), d, &avoid);
    let (bx, by) = (tb.x, tb.y);
    batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(pal.tooltip).with_alpha(0.97), pill(pal, bh));
    batch.outline(Rect::new(bx, by, bw, bh), Rgba::hex(pal.div), pill(pal, bh), 1.0 * d);
    r.text(gl, batch, tip, bx + 10.0 * d, by + 18.5 * d, em, tw + 4.0 * d, Rgba::hex(pal.text), pal.weight(Role::Meta));
}

// --- Geometric Dark Holo Icons & Controls ---

/// The loading spinner, in the kit's form in Modern and Classic's flat squares (see `loading`).
/// `diameter` is the outer size in px, `phase` the app's indicator clock (`AppState::spin_phase`,
/// moved by the frame clock). Marks the frame as animated so the host keeps drawing while it is
/// shown.
pub(crate) fn draw_spinner(batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, cx: f32, cy: f32, diameter: f32) {
    *animating = true;
    crate::loading::draw_activity(batch, pal, phase, cx, cy, diameter);
}

/// A progress bar, `frac` 0..1: the kit's thin rounded bar in Modern, a flat square one in
/// Classic. `h` is its height in px.
fn draw_progress_bar(batch: &mut Batch, pal: &Palette, x: f32, y: f32, w: f32, h: f32, frac: f32) {
    crate::loading::draw_bar(batch, pal, Rect::new(x, y, w, h), frac);
}

/// A small indicator whose left edge is at `x`, centred on `cy`, to stand before words that say
/// something is loading. Returns how far the words move right to make room.
pub(crate) fn draw_wait_mark(batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, d: f32, x: f32, cy: f32) -> f32 {
    let dia = crate::loading::SMALL_DP * d;
    draw_spinner(batch, pal, animating, phase, x + dia * 0.5, cy, dia);
    dia + 8.0 * d
}

/// The kit's "spinner with a label": a regular indicator and grey words beside it, the pair
/// centred on (`cx`, `cy`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_wait_label(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, animating: &mut bool, phase: f32, d: f32, cx: f32, cy: f32, text: &str, room: f32) {
    let (em, weight) = (pal.px(Role::Body, d), pal.weight(Role::Body));
    let (dia, gap) = (crate::loading::REGULAR_DP * d, 8.0 * d);
    let tw = r.measure(text, em, (room - dia - gap).max(1.0), weight).min((room - dia - gap).max(1.0));
    let x0 = cx - (dia + gap + tw) * 0.5;
    draw_spinner(batch, pal, animating, phase, x0 + dia * 0.5, cy, dia);
    r.text(gl, batch, text, x0 + dia + gap, label_baseline(cy - 11.0 * d, 22.0 * d, em), em, tw + 2.0 * d, Rgba::hex(pal.sub), weight);
}

/// The reader's Retry button, for a failed page or a failed chapter.
fn draw_retry_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, pal: &Palette, d: f32, b: Rect) {
    if pal.round {
        // Modern: its own tinted pill (content, so no glass).
        crate::parts::draw_button(gl, r, batch, pal, d, b, "Retry", ButtonKind::Tinted, false);
    } else {
        batch.rect(b, Rgba::hex(pal.accent).with_alpha(0.22), 0.0);
        batch.outline(b, Rgba::hex(pal.accent), 0.0, 1.5 * d);
        let lw = r.measure("Retry", pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
        r.text(gl, batch, "Retry", b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
}

/// A page that isn't on screen yet: spinner, "Page 3 · 45%" and a bar, or the
/// error with a Retry button (at `retry`, when given).
#[allow(clippy::too_many_arguments)]
fn draw_page_wait(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    animating: &mut bool,
    phase: f32,
    d: f32,
    cx: f32,
    cy: f32,
    page_no: usize,
    progress: Option<u8>,
    error: Option<&String>,
    retry: Option<Rect>,
) {
    let wide = 320.0 * d;
    if let Some(err) = error {
        let title = format!("Couldn't load page {page_no}");
        let tw = r.measure(&title, pal.px(Role::Heading, d), wide, pal.weight(Role::Heading));
        r.text(gl, batch, &title, cx - tw * 0.5, cy - 12.0 * d, pal.px(Role::Heading, d), wide, Rgba::hex(pal.text), pal.weight(Role::Heading));
        let ew = r.measure(err, pal.px(Role::RowDesc, d), wide, pal.weight(Role::RowDesc)).min(wide);
        r.text(gl, batch, err, cx - ew * 0.5, cy + 14.0 * d, pal.px(Role::RowDesc, d), wide, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(b) = retry {
            draw_retry_button(gl, r, batch, pal, d, b);
        }
        return;
    }
    // Modern's loading page is quiet, as the kit's are: the large indicator in the middle of the
    // screen and, once the download's progress is known, the thin bar under it. The page's
    // number is in the corner count already, so no words. Classic keeps its words and a flat bar.
    if pal.round && !pal.square {
        draw_spinner(batch, pal, animating, phase, cx, cy, crate::loading::LARGE_DP * d);
        if let Some(p) = progress.filter(|p| *p > 0) {
            let bw = 140.0 * d;
            draw_progress_bar(batch, pal, cx - bw * 0.5, cy + (crate::loading::LARGE_DP * 0.5 + 20.0) * d, bw, crate::loading::BAR_DP * d, p as f32 / 100.0);
        }
        return;
    }
    draw_spinner(batch, pal, animating, phase, cx, cy - 22.0 * d, crate::loading::LARGE_DP * d);
    let lbl = match progress {
        Some(p) if p > 0 => format!("Page {page_no}{SEP}{p}%"),
        _ => format!("Page {page_no}"),
    };
    let lw = r.measure(&lbl, pal.px(Role::Body, d), wide, pal.weight(Role::Body));
    r.text(gl, batch, &lbl, cx - lw * 0.5, cy + 20.0 * d, pal.px(Role::Body, d), wide, Rgba::hex(pal.sub), pal.weight(Role::Body));
    let bw = 160.0 * d;
    draw_progress_bar(batch, pal, cx - bw * 0.5, cy + 32.0 * d, bw, crate::loading::CLASSIC_BAR_DP * d, progress.unwrap_or(0) as f32 / 100.0);
}

/// A left arrow drawn with three smooth strokes: a shaft and a two-armed head.
fn draw_back_arrow(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let w = 2.2 * d;
    batch.stroke(cx - 6.5 * d, cy, cx + 7.5 * d, cy, w, col);
    batch.stroke(cx - 6.5 * d, cy, cx - 0.5 * d, cy - 6.0 * d, w, col);
    batch.stroke(cx - 6.5 * d, cy, cx - 0.5 * d, cy + 6.0 * d, w, col);
}

fn draw_close_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    for step in -4..=4 {
        let s = step as f32 * 1.35 * d;
        batch.rect(Rect::new(cx + s - 1.1 * d, cy + s - 1.1 * d, 2.2 * d, 2.2 * d), col, 0.6 * d);
        batch.rect(Rect::new(cx + s - 1.1 * d, cy - s - 1.1 * d, 2.2 * d, 2.2 * d), col, 0.6 * d);
    }
}

/// The mark that removes or clears one thing in Modern, as the kit draws it: a round grey disc
/// (20 dp) with a small cross cut out of it. Classic keeps its bare cross.
pub(crate) fn draw_clear_mark(batch: &mut Batch, pal: &Palette, d: f32, cx: f32, cy: f32) {
    let r = 10.0 * d;
    batch.rect(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), Rgba::hex(pal.sub).with_alpha(0.5), r);
    let k = 3.2 * d;
    let col = Rgba::hex(pal.card);
    batch.stroke(cx - k, cy - k, cx + k, cy + k, 1.7 * d, col);
    batch.stroke(cx + k, cy - k, cx - k, cy + k, 1.7 * d, col);
}

/// A magnifier: a ring with a straight handle running down to the right.
pub(crate) fn draw_search_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let (gx, gy, r) = (cx - 1.8 * d, cy - 1.8 * d, 6.2 * d);
    batch.outline_raw(Rect::new(gx - r, gy - r, r * 2.0, r * 2.0), col, r, 2.0 * d);
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let (a, b) = (r + 0.4 * d, r + 6.4 * d);
    batch.stroke(gx + a * k, gy + a * k, gx + b * k, gy + b * k, 2.4 * d, col);
}

/// The one chevron of the app: a thin `>` 6.5 wide and 11.5 tall whose tip is at `tip_x`.
pub(crate) fn draw_chevron_tip(batch: &mut Batch, tip_x: f32, cy: f32, d: f32, col: Rgba) {
    batch.stroke(tip_x - 6.5 * d + 0.9 * d, cy - 5.75 * d + 0.9 * d, tip_x - 0.9 * d, cy, 1.8 * d, col);
    batch.stroke(tip_x - 0.9 * d, cy, tip_x - 6.5 * d + 0.9 * d, cy + 5.75 * d - 0.9 * d, 1.8 * d, col);
}

/// The same chevron centred on (cx, cy) (the places that have no row grid).
pub(crate) fn draw_chevron_right(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    draw_chevron_tip(batch, cx + 3.25 * d, cy, d, col);
}

/// The grey of the end marks of a row (`>` and the pop-up arrows): Apple's `#5A5A5E` on a dark
/// page and `#C4C4C6` on a light one.
pub(crate) fn row_mark_colour(pal: &Palette) -> Rgba {
    Rgba::hex(if glass::is_dark(pal) { 0x5A5A5E } else { 0xC4C4C6 })
}

/// The mark at the end of a row that opens a page, as Apple draws it: a thin `>` 6.5 wide and
/// 11.5 tall in grey, its tip 16 dp from the card's edge. `end` is the row grid's end box
/// (its right side is 4 dp inside the card).
pub(crate) fn draw_row_chevron(batch: &mut Batch, pal: &Palette, d: f32, end: Rect) {
    draw_row_chevron_in(batch, d, end, row_mark_colour(pal));
}

/// The same mark in a colour of the caller's (Classic's rows use their own grey).
pub(crate) fn draw_row_chevron_in(batch: &mut Batch, d: f32, end: Rect, col: Rgba) {
    draw_chevron_tip(batch, end.x + end.w - 12.0 * d, end.y + end.h * 0.5, d, col);
}

/// The mark at the end of a row that opens a pick list: a small chevron up over one down
/// (9 wide, 14 tall), grey, its right side 16 dp from the card's edge.
pub(crate) fn draw_row_updown(batch: &mut Batch, pal: &Palette, d: f32, end: Rect) {
    let right = end.x + end.w - 12.0 * d;
    let (cx, cy) = (right - 4.5 * d, end.y + end.h * 0.5);
    let col = row_mark_colour(pal);
    for s in [-1.0f32, 1.0] {
        let (tip_y, base_y) = (cy + s * 6.2 * d, cy + s * 2.0 * d);
        batch.stroke(cx - 3.6 * d, base_y, cx, tip_y, 1.8 * d, col);
        batch.stroke(cx, tip_y, cx + 3.6 * d, base_y, 1.8 * d, col);
    }
}

/// The x where a row's grey value ends: 8 dp before the mark that follows it.
pub(crate) fn row_value_right(end: Rect, d: f32, updown: bool) -> f32 {
    end.x + end.w - 12.0 * d - (if updown { 9.0 } else { 6.5 } + 8.0) * d
}

pub(crate) fn draw_filter_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 8.5 * d, cy - 5.5 * d, 17.0 * d, 2.0 * d), col, 0.8 * d);
    batch.rect(Rect::new(cx - 5.5 * d, cy - 0.5 * d, 11.0 * d, 2.0 * d), col, 0.8 * d);
    batch.rect(Rect::new(cx - 2.5 * d, cy + 4.5 * d, 5.0 * d, 2.0 * d), col, 0.8 * d);
}

/// The refresh mark on Modern's glass: a stroked arrow round a circle. (The ring-and-patches
/// icon below needs a flat colour behind it to cut its gaps, which glass does not have.)
pub(crate) fn draw_refresh_icon(batch: &mut Batch, pal: &Palette, cx: f32, cy: f32, d: f32, col: Rgba, bg: Rgba) {
    if pal.round {
        glass::draw_line_icon(batch, glass::LineIcon::Retry, cx, cy, 20.0 * d, col);
    } else {
        draw_sync_icon(batch, cx, cy, d, col, bg);
    }
}

pub(crate) fn draw_sync_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba, bg: Rgba) {
    // Classic Dark Holo dual-arc circular sync/refresh icon
    let r = 7.4 * d;
    batch.outline_raw(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), col, r, 1.9 * d);
    // Cleanly break the ring into two opposing clockwise arcs
    batch.rect(Rect::new(cx + 4.2 * d, cy - 1.5 * d, 4.8 * d, 4.2 * d), bg, 0.0);
    batch.rect(Rect::new(cx - 9.0 * d, cy - 2.7 * d, 4.8 * d, 4.2 * d), bg, 0.0);
    // Top-right clockwise arrowhead (┘)
    batch.rect(Rect::new(cx + 2.2 * d, cy - 3.6 * d, 5.8 * d, 1.9 * d), col, 0.5 * d);
    batch.rect(Rect::new(cx + 6.1 * d, cy - 8.0 * d, 1.9 * d, 5.8 * d), col, 0.5 * d);
    // Bottom-left opposing arrowhead (┌)
    batch.rect(Rect::new(cx - 8.0 * d, cy + 1.7 * d, 5.8 * d, 1.9 * d), col, 0.5 * d);
    batch.rect(Rect::new(cx - 8.0 * d, cy + 2.2 * d, 1.9 * d, 5.8 * d), col, 0.5 * d);
}

#[derive(Clone, Copy)]
enum MenuIcon {
    Download,
    Incognito,
    Lock,
    Categories,
    Storage,
    Settings,
    About,
    Appearance,
    Library,
    Reader,
    Browse,
    Player,
    Translate,
    Tracking,
}

/// The translate circle on a chapter row: "TL" in a ring, its progress while
/// translating, green once translated.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_translate_circle(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, ch: &manga_core::model::ChapterItem, cx: f32, cy: f32, d: f32, text: Option<&str>) {
    let pal = palette(st);
    if let Some(&(done, total)) = st.translating.get(&ch.id) {
        let lbl = if total > 0 { format!("{done}/{total}") } else { "...".to_string() };
        let pill = Rect::new(cx - 22.0 * d, cy - 13.0 * d, 44.0 * d, 26.0 * d);
        let pr = if pal.round { pill.h * 0.5 } else { 0.0 };
        batch.rect(pill, Rgba::hex(pal.accent).with_alpha(0.20), pr);
        batch.outline(pill, Rgba::hex(pal.accent), pr, 1.0 * d);
        let lw = r.measure(&lbl, pal.px(Role::Badge, d), 40.0 * d, pal.weight(Role::Badge));
        r.text(gl, batch, &lbl, cx - lw * 0.5, cy + 4.0 * d, pal.px(Role::Badge, d), 40.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Badge));
        return;
    }
    let col = match text {
        Some("Translated") => Rgba::hex(pal.green),
        Some(_) => Rgba::hex(pal.accent),
        None => Rgba::hex(pal.sub),
    };
    let ring = Rect::new(cx - 12.0 * d, cy - 12.0 * d, 24.0 * d, 24.0 * d);
    let ring_r = if pal.round { ring.h * 0.5 } else { 0.0 };
    if text == Some("Translated") {
        batch.rect(ring, col.with_alpha(0.22), ring_r);
    }
    batch.outline(ring, col, ring_r, 1.6 * d);
    let lw = r.measure("TL", pal.px(Role::Badge, d), 22.0 * d, pal.weight(Role::Badge));
    r.text(gl, batch, "TL", cx - lw * 0.5, cy + 3.6 * d, pal.px(Role::Badge, d), 22.0 * d, col, pal.weight(Role::Badge));
}

/// A cog: a ring with eight short teeth and a hole in the middle.
fn draw_cog(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let (c, s) = (a.cos(), a.sin());
        batch.stroke(cx + c * 5.5 * d, cy + s * 5.5 * d, cx + c * 8.6 * d, cy + s * 8.6 * d, 3.0 * d, col);
    }
    batch.outline(Rect::new(cx - 6.4 * d, cy - 6.4 * d, 12.8 * d, 12.8 * d), col, 6.4 * d, 3.6 * d);
}

/// A push pin, filled in `col`.
fn draw_pin(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 3.6 * d, cy - 9.0 * d, 7.2 * d, 2.4 * d), col, 1.0 * d);
    batch.rect(Rect::new(cx - 2.4 * d, cy - 7.0 * d, 4.8 * d, 6.4 * d), col, 0.6 * d);
    batch.rect(Rect::new(cx - 5.6 * d, cy - 1.2 * d, 11.2 * d, 2.6 * d), col, 1.0 * d);
    batch.rect(Rect::new(cx - 0.8 * d, cy + 1.2 * d, 1.6 * d, 7.6 * d), col, 0.8 * d);
}

fn draw_menu_icon(batch: &mut Batch, pal: &Palette, cx: f32, cy: f32, d: f32, kind: MenuIcon, col: Rgba) {
    match kind {
        MenuIcon::Download => {
            // Downward arrow into Holo tray
            batch.rect(Rect::new(cx - 1.3 * d, cy - 8.0 * d, 2.6 * d, 9.5 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 4.8 * d, cy - 0.5 * d, 9.6 * d, 2.2 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 2.6 * d, cy + 1.4 * d, 5.2 * d, 2.0 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx - 8.0 * d, cy + 6.2 * d, 16.0 * d, 2.2 * d), col, 0.8 * d);
            batch.rect(Rect::new(cx - 8.0 * d, cy + 3.0 * d, 2.2 * d, 5.2 * d), col, 0.6 * d);
            batch.rect(Rect::new(cx + 5.8 * d, cy + 3.0 * d, 2.2 * d, 5.2 * d), col, 0.6 * d);
        }
        MenuIcon::Incognito => {
            // Classic incognito hat brim + crown + dual circular glasses
            batch.rect(Rect::new(cx - 5.2 * d, cy - 8.5 * d, 10.4 * d, 5.5 * d), col, 1.5 * d);
            batch.rect(Rect::new(cx - 9.5 * d, cy - 3.2 * d, 19.0 * d, 2.2 * d), col, 0.8 * d);
            batch.outline_raw(Rect::new(cx - 8.2 * d, cy + 1.0 * d, 6.8 * d, 6.8 * d), col, 3.4 * d, 1.7 * d);
            batch.outline_raw(Rect::new(cx + 1.4 * d, cy + 1.0 * d, 6.8 * d, 6.8 * d), col, 3.4 * d, 1.7 * d);
            batch.rect(Rect::new(cx - 1.6 * d, cy + 3.4 * d, 3.2 * d, 1.8 * d), col, 0.5 * d);
        }
        MenuIcon::Lock => {
            // Crisp Dark Holo padlock: shackle arch + rectangular lock body + keyhole
            batch.outline_raw(Rect::new(cx - 4.8 * d, cy - 8.5 * d, 9.6 * d, 9.5 * d), col, 4.8 * d, 1.8 * d);
            batch.rect(Rect::new(cx - 7.5 * d, cy - 1.5 * d, 15.0 * d, 10.5 * d), Rgba::hex(pal.bg), 2.0 * d);
            batch.outline_raw(Rect::new(cx - 7.5 * d, cy - 1.5 * d, 15.0 * d, 10.5 * d), col, 2.0 * d, 1.8 * d);
            batch.circle(cx, cy + 3.0 * d, 1.6 * d, col);
            batch.rect(Rect::new(cx - 0.9 * d, cy + 3.8 * d, 1.8 * d, 2.8 * d), col, 0.4 * d);
        }
        MenuIcon::Categories => {
            // Tag / stacked category tabs
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy - 7.5 * d, 17.0 * d, 15.0 * d), col, 2.5 * d, 1.8 * d);
            batch.rect(Rect::new(cx - 8.5 * d, cy - 2.5 * d, 17.0 * d, 1.8 * d), col, 0.0);
            batch.rect(Rect::new(cx - 5.0 * d, cy + 2.0 * d, 10.0 * d, 2.0 * d), col, 0.6 * d);
        }
        MenuIcon::Storage => {
            // Dual stacked drive / backup trays
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy - 7.5 * d, 17.0 * d, 6.8 * d), col, 2.0 * d, 1.7 * d);
            batch.rect(Rect::new(cx + 3.5 * d, cy - 5.0 * d, 2.4 * d, 2.0 * d), col, 0.8 * d);
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy + 1.2 * d, 17.0 * d, 6.8 * d), col, 2.0 * d, 1.7 * d);
            batch.rect(Rect::new(cx + 3.5 * d, cy + 3.6 * d, 2.4 * d, 2.0 * d), col, 0.8 * d);
        }
        MenuIcon::Settings => draw_cog(batch, cx, cy, d, col),
        MenuIcon::About => {
            // Info circle with dot & stem
            batch.outline_raw(Rect::new(cx - 8.2 * d, cy - 8.2 * d, 16.4 * d, 16.4 * d), col, 8.2 * d, 1.8 * d);
            batch.circle(cx, cy - 3.6 * d, 1.3 * d, col);
            batch.rect(Rect::new(cx - 1.1 * d, cy - 0.8 * d, 2.2 * d, 5.8 * d), col, 0.6 * d);
        }
        MenuIcon::Appearance => {
            // Color swatch / display frame icon
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy - 7.5 * d, 17.0 * d, 15.0 * d), col, 2.5 * d, 1.8 * d);
            batch.rect(Rect::new(cx - 5.2 * d, cy - 4.2 * d, 4.4 * d, 4.4 * d), col, 1.0 * d);
            batch.rect(Rect::new(cx + 0.8 * d, cy - 4.2 * d, 4.4 * d, 4.4 * d), col.with_alpha(0.55), 1.0 * d);
            batch.rect(Rect::new(cx - 5.2 * d, cy + 1.8 * d, 10.4 * d, 2.4 * d), col, 0.8 * d);
        }
        MenuIcon::Library => {
            // 3 vertical books on shelf
            batch.rect(Rect::new(cx - 8.0 * d, cy - 6.0 * d, 4.0 * d, 13.0 * d), col, 0.8 * d);
            batch.rect(Rect::new(cx - 2.0 * d, cy - 7.5 * d, 4.0 * d, 14.5 * d), col, 0.8 * d);
            batch.rect(Rect::new(cx + 4.0 * d, cy - 4.5 * d, 4.0 * d, 11.5 * d), col, 0.8 * d);
        }
        MenuIcon::Reader => {
            // Open dual-page book icon
            batch.outline_raw(Rect::new(cx - 9.0 * d, cy - 6.8 * d, 9.5 * d, 13.6 * d), col, 1.5 * d, 1.7 * d);
            batch.outline_raw(Rect::new(cx - 0.5 * d, cy - 6.8 * d, 9.5 * d, 13.6 * d), col, 1.5 * d, 1.7 * d);
        }
        MenuIcon::Player => {
            // A screen with a play arrow in it.
            batch.outline_raw(Rect::new(cx - 9.5 * d, cy - 7.0 * d, 19.0 * d, 14.0 * d), col, 2.0 * d, 1.7 * d);
            for k in 0..6 {
                let t = k as f32 / 5.0;
                let half = 4.2 * d * (1.0 - t);
                let x = cx - 2.6 * d + t * 7.0 * d;
                batch.rect(Rect::new(x, cy - half, 1.6 * d, half * 2.0), col, 0.3 * d);
            }
        }
        MenuIcon::Translate => {
            // Two speech bubbles, one over the other.
            batch.outline_raw(Rect::new(cx - 9.5 * d, cy - 8.0 * d, 12.0 * d, 9.0 * d), col, 2.0 * d, 1.7 * d);
            batch.rect(Rect::new(cx - 1.5 * d, cy - 2.0 * d, 11.0 * d, 9.0 * d), col, 2.0 * d);
            batch.rect(Rect::new(cx + 5.0 * d, cy + 6.5 * d, 2.4 * d, 2.6 * d), col, 0.4 * d);
        }
        MenuIcon::Tracking => {
            // A list with a tick on its first line.
            batch.rect(Rect::new(cx - 8.5 * d, cy - 6.0 * d, 3.6 * d, 3.6 * d), col, 1.0 * d);
            batch.rect(Rect::new(cx - 2.5 * d, cy - 5.4 * d, 10.5 * d, 2.4 * d), col, 0.8 * d);
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy + 0.0 * d, 3.6 * d, 3.6 * d), col, 1.0 * d, 1.5 * d);
            batch.rect(Rect::new(cx - 2.5 * d, cy + 0.6 * d, 10.5 * d, 2.4 * d), col, 0.8 * d);
            batch.outline_raw(Rect::new(cx - 8.5 * d, cy + 6.0 * d, 3.6 * d, 3.6 * d), col, 1.0 * d, 1.5 * d);
            batch.rect(Rect::new(cx - 2.5 * d, cy + 6.6 * d, 7.0 * d, 2.4 * d), col, 0.8 * d);
        }
        MenuIcon::Browse => {
            // 2x2 source catalog grid
            batch.rect(Rect::new(cx - 7.5 * d, cy - 7.5 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
            batch.rect(Rect::new(cx + 1.3 * d, cy - 7.5 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
            batch.rect(Rect::new(cx - 7.5 * d, cy + 1.3 * d, 6.2 * d, 6.2 * d), col, 1.2 * d);
            batch.outline_raw(Rect::new(cx + 1.3 * d, cy + 1.3 * d, 6.2 * d, 6.2 * d), col, 1.2 * d, 1.6 * d);
        }
    }
}

/// The colour of a header or a bar along the edge. Classic has its own bar colour; Modern's
/// bars are the page itself (on the desktop, the window's own page colour).
fn bar_fill(st: &AppState, pal: &Palette) -> u32 {
    if pal.round { bg(st) } else { pal.bar }
}

/// The light laid over a pressed or hovered button: square in Classic; in Modern as round as
/// the button is, up to a card's corner.
fn wash_r(pal: &Palette, d: f32, r: Rect) -> f32 {
    if !pal.round {
        return 0.0;
    }
    // A square button is a round one (the player's play and skip buttons): its light is a circle.
    let half = r.h.min(r.w) * 0.5;
    if (r.w - r.h).abs() < 1.5 * d { half } else { half.min(pal.r_card * d) }
}

/// A pill (or, in Classic, a plain box) for something `h` high.
fn pill(pal: &Palette, h: f32) -> f32 {
    if pal.round { h * 0.5 } else { 0.0 }
}

/// Modern: a thumbnail's corner radius, the grid cover's radius scaled down to a thumbnail
/// `w` wide (a cover is about 90 dp across). Classic stays square.
fn thumb_r(pal: &Palette, d: f32, w: f32) -> f32 {
    pal.r_cover * d * (w / (90.0 * d)).min(1.0)
}

/// How far in from the page's sides Modern's grouped row cards sit.
use manga_core::ui::ui_parts::SEP;
const PAGE_INSET: f32 = manga_core::ui::ui_parts::MARGIN_DP;
const CARD_INSET: f32 = PAGE_INSET;
/// The page margin of the screens that have moved to the shared value (More, Settings,
/// Categories); their rows' content sits this much further in than the old inset left it.
const INSET_SHIFT: f32 = manga_core::ui::ui_parts::OLD_ROW_SHIFT_DP;

/// Modern: draws one rounded card behind each run of consecutive item rows
/// (the dividers: see [draw_row_divider]). `rows` are `(top, height, is_item)` in screen
/// positions; a row that is not an item (a heading) ends the run. `x`/`w` is the rows'
/// full width. Nothing is allocated, and runs wholly off screen are skipped.
#[allow(clippy::too_many_arguments)]
fn draw_row_cards(batch: &mut Batch, pal: &Palette, d: f32, x: f32, w: f32, clip: (f32, f32), rows: impl Iterator<Item = (f32, f32, bool)>) {
    draw_row_cards_at(batch, pal, d, x, w, clip, rows, CARD_INSET, 0.0);
}

/// As [draw_row_cards] with the card `inset_dp` in from each side (the shared page margin
/// on the screens that have moved to it).
#[allow(clippy::too_many_arguments)]
fn draw_row_cards_at(
    batch: &mut Batch,
    pal: &Palette,
    d: f32,
    x: f32,
    w: f32,
    clip: (f32, f32),
    rows: impl Iterator<Item = (f32, f32, bool)>,
    inset_dp: f32,
    // How much shorter than its rows the card is drawn (px): the More page's rows sit a little high in their boxes.
    trim: f32,
) {
    let (cx, cw) = (x + inset_dp * d, w - 2.0 * inset_dp * d);
    let mut run: Option<(f32, f32)> = None;
    let flush = |batch: &mut Batch, run: Option<(f32, f32)>| {
        if let Some((a, b)) = run {
            if b >= clip.0 && a <= clip.1 {
                batch.rect(Rect::new(cx, a, cw, b - a), Rgba::hex(pal.card), pal.r_card * d);
            }
        }
    };
    for (y, h, item) in rows {
        if item {
            run = Some(match run {
                Some((a, _)) => (a, y + h - trim),
                None => (y, y + h - trim),
            });
        } else {
            flush(batch, run.take());
        }
    }
    flush(batch, run);
}

/// A pop-up list's panel: Classic is a square box with an accent edge; Modern a rounded dialog
/// (`r_sheet`) with a soft shadow and a faint edge.
fn draw_popup_panel(batch: &mut Batch, pal: &Palette, d: f32, b: Rect) {
    if pal.round {
        let r = pal.r_sheet * d;
        if !pal.square {
            batch.glow(b, Rgba::hex(0x000000).with_alpha(0.30), r, 14.0 * d);
        }
        batch.rect(b, Rgba::hex(pal.menu), r);
        batch.outline(b, Rgba::hex(pal.text).with_alpha(0.08), r, d);
    } else {
        batch.rect(Rect::new(b.x + 2.0 * d, b.y + 4.0 * d, b.w, b.h), Rgba::hex(0x000000).with_alpha(0.5), 0.0);
        batch.rect(b, Rgba::hex(pal.menu), 0.0);
        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.55), 0.0, 1.0 * d);
    }
}

/// A bottom sheet: Classic is a flat panel with an accent line on top; Modern rounds the top
/// corners (`r_sheet`) and shows a small grab handle.
fn draw_sheet_panel(batch: &mut Batch, pal: &Palette, d: f32, w: f32, top: f32, h: f32) {
    if pal.round {
        let r = pal.r_sheet * d;
        if !pal.square {
            batch.glow(Rect::new(0.0, top, w, h), Rgba::hex(0x000000).with_alpha(0.25), r, 14.0 * d);
        }
        // Drawn taller than the screen so only the top corners show as round.
        batch.rect(Rect::new(0.0, top, w, h + r), Rgba::hex(pal.bar), r);
        batch.rect(Rect::new((w - 36.0 * d) * 0.5, top + 8.0 * d, 36.0 * d, 4.0 * d), Rgba::hex(pal.dim).with_alpha(0.6), 2.0 * d);
    } else {
        batch.rect(Rect::new(0.0, top, w, h), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(0.0, top, w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    }
}

/// Modern: one rounded card behind `n` equal rows that run from `top` (screen position).
fn draw_list_card(batch: &mut Batch, pal: &Palette, d: f32, w: f32, top: f32, n: usize, row_h: f32) {
    draw_list_card_at(batch, pal, d, w, top, n, row_h, CARD_INSET);
}

#[allow(clippy::too_many_arguments)]
fn draw_list_card_at(batch: &mut Batch, pal: &Palette, d: f32, w: f32, top: f32, n: usize, row_h: f32, inset_dp: f32) {
    if n > 0 {
        let inset = inset_dp * d;
        batch.rect(Rect::new(inset, top, w - 2.0 * inset, n as f32 * row_h - d), Rgba::hex(pal.card), pal.r_card * d);
    }
}

/// The thin lines between the rows of a Modern card; call once per item row after the first
/// of its run, at the row's top `y`.
fn draw_row_divider(batch: &mut Batch, pal: &Palette, d: f32, x: f32, w: f32, div_x: f32, y: f32) {
    draw_row_divider_at(batch, pal, d, x, w, div_x, y, CARD_INSET);
}

/// A divider that starts at the text (`div_x` from the card's edge) and stops 16 dp short of
/// the card's right edge.
#[allow(clippy::too_many_arguments)]
fn draw_row_divider_at(batch: &mut Batch, pal: &Palette, d: f32, x: f32, w: f32, div_x: f32, y: f32, inset_dp: f32) {
    batch.rect(Rect::new(x + (inset_dp + div_x) * d, y - d, w - (2.0 * inset_dp + div_x + 16.0) * d, d), Rgba::hex(pal.row_div), 0.0);
}

/// Modern's source row on the shared row grid: the tile 16 dp from the card's side, the name
/// and its second line after a 16 dp gap, the Latest pill (computer) and the pin 16 dp from the
/// other side. The card and the divider are drawn by the caller.
#[allow(clippy::too_many_arguments)]
fn draw_modern_site_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, d: f32, i: usize, ids: &[i64], main_id: i64, src: &manga_core::model::SourceInfo, y: f32) {
    let Some(p) = st.source_row_parts(i) else { return };
    let dy = y - p.card.y;
    let off = |b: Rect| Rect::new(b.x, b.y + dy, b.w, b.h);
    let av = off(p.tile);
    let pill_col = if src.is_local { pal.green } else { pal.accent };
    batch.rect(av, Rgba::hex(pill_col).with_alpha(0.18), gp::INNER_R_DP * d);
    let letter: String = src.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let lw = r.measure(&letter, pal.px(Role::Heading, d), av.w, pal.weight(Role::Heading));
    r.text(gl, batch, &letter, av.x + (av.w - lw) * 0.5, av.y + av.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), av.w, Rgba::hex(pill_col), pal.weight(Role::Heading));
    let cy = y + p.card.h * 0.5;
    r.text(gl, batch, &src.name, p.text_x, cy - 3.0 * d, pal.px(Role::RowTitle, d), p.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let meta = st.site_second_line(ids);
    r.text(gl, batch, &meta, p.text_x, cy + 19.0 * d, pal.px(Role::Meta, d), p.text_w, Rgba::hex(pal.sub), pal.weight(Role::Meta));
    if let Some(b) = p.latest.map(off) {
        // The same rimmed capsule with Frosted glass on or off.
        glass::draw_button(gl, r, batch, pal, d, b, "Latest", ButtonKind::Tinted, false);
    }
    if let Some(b) = p.pin.map(off) {
        let pinned = st.site_pinned(ids);
        let (icon, col) = if pinned { (LineIcon::PinFilled, glass::glass_ink(pal, false)) } else { (LineIcon::Pin, Rgba::hex(pal.sub)) };
        glass::draw_end_icon(batch, icon, b.x + b.w - gp::END_BOX_OVER_DP * d, b.y + b.h * 0.5, 20.0 * d, col);
    }
    let _ = main_id;
}

/// A switch. `x`, `y` are the top left of the 44 by 22 box Classic draws in. Modern draws
/// its 51 by 31 switch on the same centre line with its right edge 4 dp inside that box's
/// (the callers' boxes end 18 dp from the card's content edge, the board has 16 from the
/// card, so this lands 16 from the card).
fn draw_holo_switch(batch: &mut Batch, pal: &Palette, x: f32, y: f32, d: f32, on: bool) {
    if pal.round {
        let (w, h) = (gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
        glass::draw_switch(batch, pal, d, Rect::new(x + 40.0 * d - w, y + 11.0 * d - h * 0.5, w, h), on);
        return;
    }
    let w = 44.0 * d;
    let h = 22.0 * d;
    batch.rect(Rect::new(x, y, w, h), Rgba::hex(pal.placeholder), 0.0);
    batch.outline(Rect::new(x, y, w, h), Rgba::hex(if on { pal.accent } else { pal.switch_off }), 0.0, 1.2 * d);
    let tx = if on { x + w * 0.5 } else { x + 2.0 * d };
    batch.rect(
        Rect::new(tx, y + 2.0 * d, w * 0.5 - 2.0 * d, h - 4.0 * d),
        Rgba::hex(if on { pal.accent } else { pal.switch_off_knob }),
        0.0,
    );
}

fn draw_holo_checkbox(batch: &mut Batch, pal: &Palette, x: f32, y: f32, d: f32, checked: bool) {
    let s = 20.0 * d;
    if pal.round {
        // Modern: the 24 dp tick, on the same centre. Selected is the main fill with a
        // white check, empty is a ring.
        glass::draw_tick(batch, pal, d, x + s * 0.5, y + s * 0.5, checked);
        return;
    }
    // Classic keeps its square: a chosen one is the accent filled right through with the shared white
    // check, so it reads as chosen at a glance; an empty one is the grey outline.
    if checked {
        batch.rect(Rect::new(x, y, s, s), Rgba::hex(pal.accent), 0.0);
        glass::draw_check(batch, x + s * 0.5, y + s * 0.5, 14.0 * d, 2.1 * d, Rgba::hex(0xFFFFFF));
    } else {
        batch.outline(Rect::new(x, y, s, s), Rgba::hex(pal.sub), 0.0, 1.8 * d);
    }
}

/// Modern with Frosted glass on: the inline search's one glass field from Back to the cross,
/// `m` of the way open (1 is whole). It grows out of the search button it was opened from
/// (`motion::menu_shape`: place, size and corner move together, the glass forming in the first
/// part, the chevron and cross arriving last); the page colour covers the old header as it
/// grows. Reduced motion: the whole field fades in place.
fn draw_inline_field(batch: &mut Batch, st: &AppState, m: f32) {
    batch.mark_controls();
    let (pal, d) = (palette(st), st.density);
    let Some(f) = st.inline_field_rect() else { return };
    let from = st.search_from.unwrap_or(f);
    let sh = manga_core::motion::menu_shape(m, st.motion.reduced, [from.x, from.y, from.w, from.h], from.h * 0.5, [f.x, f.y, f.w, f.h], f.h * 0.5);
    let cover = st.search_cover();
    let band = Rect::new(st.content_left(), 0.0, st.content_width(), st.header_bottom());
    batch.rect(band, Rgba::hex(bar_fill(st, pal)).with_alpha(cover), 0.0);
    let live = manga_draw::glass::Live { materialise: sh.materialise, thickness: sh.thickness, ..Default::default() };
    let _ = live;
    // The kit's search field: a plain filled capsule (it still grows out of its button).
    glass::draw_search_field(batch, pal, d, Rect::new(sh.x, sh.y, sh.w, sh.h), sh.radius, sh.materialise);
    if sh.words > 0.01 {
        let ink = glass::glass_ink(pal, false).with_alpha(sh.words);
        let cy = f.y + f.h * 0.5;
        glass::draw_back_chevron(batch, f.x + 22.0 * d, cy, d, ink);
        if sh.words > 0.6 {
            glass::draw_clear_disc(batch, pal, d, f.x + f.w - 22.0 * d, cy);
        }
    }
}

fn draw_inline_search_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    batch.mark_controls();
    let pal = palette(st);
    let _ = (gl, r);
    let d = st.density;
    let hb = st.header_bottom();
    let cx = st.content_left();
    let cw = st.content_width();
    batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    let cy = gp::header_cy(st.top_ins, d);
    if st.inline_field_rect().is_some() {
        draw_inline_field(batch, st, 1.0);
        return;
    }
    if pal.round {
        // Back and Clear are round glass buttons at the margins; the field's underline runs
        // between them where the system's text box sits.
        let (fill, under) = (control_glass(st), bg(st));
        let back = gp::round_button(cx + gp::SIDE_DP * d, cy, d);
        let clear = gp::capsule(cx + cw - gp::SIDE_DP * d, cy, 1, d).rect;
        if st.search_field_rect().is_none() {
            for b in [back, clear] {
                glass::draw_capsule(batch, pal, d, b, fill, under);
            }
            glass::draw_back_chevron(batch, back.x + back.w * 0.5, cy, d, glass::glass_ink(pal, false));
            glass::draw_cross(batch, clear.x + clear.w * 0.5, cy, d, glass::glass_ink(pal, false));
        }
        if let (Some(field), Some(cross)) = (st.search_field_rect(), st.search_clear_rect()) {
            // The Search page: the field is a pill with a magnifier, the cross inside its right
            // end; the system's text box sits over the middle. (Back is drawn above; the
            // second round button is not wanted here.)
            batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(under), 0.0);
            glass::draw_capsule(batch, pal, d, back, fill, under);
            glass::draw_back_chevron(batch, back.x + back.w * 0.5, cy, d, glass::glass_ink(pal, false));
            glass::draw_search_field(batch, pal, d, field, field.h * 0.5, 1.0);
            let ink = glass::glass_ink(pal, false);
            draw_search_icon(batch, field.x + 26.0 * d, field.y + field.h * 0.5, d, ink);
            glass::draw_clear_disc(batch, pal, d, cross.x + cross.w * 0.5 - 4.0 * d, cross.y + cross.h * 0.5);
            return;
        }
        let (x0, x1) = (back.x + back.w + 12.0 * d, clear.x - 12.0 * d);
        batch.rect(Rect::new(x0, cy + 14.0 * d, (x1 - x0).max(20.0), 1.5 * d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
        return;
    }
    batch.rect(Rect::new(cx, hb - 2.0 * d, cw, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    draw_back_arrow(batch, cx + 24.0 * d, cy, d, Rgba::hex(pal.accent));
    // Subtle Holo text-field underline where native Android EditText sits cleanly
    batch.rect(Rect::new(cx + 48.0 * d, hb - 8.0 * d, (cw - 96.0 * d).max(20.0), 1.5 * d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
    draw_close_icon(batch, st.width - 26.0 * d, cy, d, Rgba::hex(pal.sub));
}

fn draw_main_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, tab: MainTab) {
    let pal = palette(st);
    if pal.round && st.top_pinned() {
        // The block that stays at the top: its wash first (once the page has moved under it),
        // then the control and the chips on it. The title row's own parts come after.
        batch.mark_controls();
        crate::library_draw::draw_pinned(gl, r, batch, st);
    }
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    if pal.round {
        draw_main_header_modern(gl, r, batch, st, tab);
        return;
    }
    let d = st.density;
    let hb = st.header_bottom();
    let cx = st.content_left();
    let cw = st.content_width();
    batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(cx, hb - d, cw, d), Rgba::hex(pal.div), 0.0);
    let title = if st.ext_page_open() { "Extensions" } else { main_tab_title(tab) };
    let ty = st.top_ins + 34.0 * d;
    let title_max = if st.shows_media_switch() { st.main_title_slot() - 24.0 * d } else { (cw - 180.0 * d).max(60.0) };
    if st.ext_page_open() {
        // The Extensions page is an opened page: Back, then its name, like every other.
        draw_back_arrow(batch, cx + 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
        let room = (cw - 52.0 * d - 190.0 * d).max(60.0);
        let em = sub_title_px(r, st, pal, title, room);
        r.text(gl, batch, title, cx + 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    } else if !(st.shows_media_switch() && st.main_title_slot() == 0.0) {
        // A longer name ("Extensions") shrinks to fit beside the switch rather than being cut.
        let em = pal.px(Role::PageTitle, d);
        let w = st.cached_text_w(title, em, || r.measure(title, em, 4000.0 * d, pal.weight(Role::PageTitle)));
        let em = if w > title_max { (em * title_max / w).max(em * 0.5) } else { em };
        r.text(gl, batch, title, cx + 16.0 * d, ty, em, title_max, Rgba::hex(pal.text), pal.weight(Role::PageTitle));
    }
    if st.shows_media_switch() {
        draw_media_switch(gl, r, batch, st);
    }
    let icy = st.top_ins + 27.0 * d;
    match tab {
        MainTab::Library => {
            let cnt_val = st.visible_library_count();
            let lock = st.lock_button_shown();
            // The count goes after the switch where there's room for it (not on a phone).
            let sw = st.media_switch_rect();
            let cnt = manga_core::ui::titles_label(cnt_val);
            let cw_pill = (r.measure(&cnt, pal.px(Role::Badge, d), 100.0 * d, pal.weight(Role::Badge)) + 14.0 * d).max(24.0 * d);
            // A phone's header has two buttons now (search, filter); a computer's three.
            let right_w = if st.desktop || lock { 146.0 } else { 94.0 };
            if !st.desktop && (cnt_val > 0 || !st.lib_titles().is_empty()) && sw.x + sw.w + 8.0 * d + cw_pill < st.width - right_w * d {
                let px = sw.x + sw.w + 8.0 * d;
                batch.rect(Rect::new(px, st.top_ins + 16.0 * d, cw_pill, 20.0 * d), Rgba::hex(pal.accent).with_alpha(0.22), 0.0);
                r.text(gl, batch, &cnt, px + 7.0 * d, st.top_ins + 30.0 * d, pal.px(Role::Badge, d), cw_pill, Rgba::hex(pal.accent), pal.weight(Role::Badge));
            }
            let search_col = if st.library_query.is_empty() { Rgba::hex(pal.sub) } else { Rgba::hex(pal.accent) };
            let filt_col = if st.library_filter.any_active() { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
            if st.desktop || lock {
                draw_search_icon(batch, st.width - 132.0 * d, icy, d, search_col);
                draw_filter_icon(batch, st.width - 80.0 * d, icy, d, filt_col);
                if lock {
                    // The Private chip is chosen: a padlock takes the refresh button's place.
                    glass::draw_line_icon(batch, LineIcon::Lock, st.width - 28.0 * d, icy, 22.0 * d, Rgba::hex(pal.accent));
                } else {
                    draw_sync_icon(batch, st.width - 28.0 * d, icy, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
                }
            } else {
                // The refresh button is gone: pulling the page down checks for new chapters.
                draw_search_icon(batch, st.width - 80.0 * d, icy, d, search_col);
                draw_filter_icon(batch, st.width - 28.0 * d, icy, d, filt_col);
            }
        }
        MainTab::Updates => {
            // A phone has no refresh button: pulling the page down checks. A computer keeps it.
            if st.desktop {
                draw_sync_icon(batch, st.width - 28.0 * d, icy, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
            }
        }
        MainTab::History => {
            header_button(gl, r, batch, st, pal, "Clear", 64.0, ButtonKind::Quiet, true);
        }
        MainTab::Browse => match st.browse_subtab {
            BrowseSubTab::Sources | BrowseSubTab::Extensions => {
                let ext = st.ext_page_open();
                let q = if ext { &st.ext_query } else { &st.source_query };
                let scol = if q.is_empty() { Rgba::hex(pal.sub) } else { Rgba::hex(pal.accent) };
                // Sources: search and the Extensions button. The Extensions page: search and Languages.
                draw_search_icon(batch, st.width - if ext { 112.0 } else { 124.0 } * d, icy, d, scol);
                let label = if ext { "Languages".to_string() } else { st.browse_tab_label(BrowseSubTab::Extensions) };
                header_button(gl, r, batch, st, pal, &label, if ext { 72.0 } else { 92.0 }, ButtonKind::Tinted, false);
            }
            BrowseSubTab::Migrate => {}
        },
        MainTab::More => {}
    }
}

fn main_tab_title(tab: MainTab) -> &'static str {
    match tab {
        MainTab::Library => "Library",
        MainTab::Updates => "Updates",
        MainTab::History => "History",
        MainTab::Browse => "Browse",
        MainTab::More => "More",
    }
}

/// Modern's tab header: plain page, the title at 16, the Manga | Anime track beside the
/// controls, and the controls as glass (a capsule of icons, a round button, or words).
fn draw_main_header_modern(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, tab: MainTab) {
    batch.mark_controls();
    let pal = palette(st);
    let d = st.density;
    let (cx, cw, hb) = (st.content_left(), st.content_width(), st.header_bottom());
    let (mut fill, under) = (control_glass(st), bg(st));
    if st.ext_has_back() {
        // The Extensions page: an opened page (Back, title) with search and Languages.
        let h = draw_opened_chrome(gl, r, batch, st, "Extensions", "");
        let ink = glass::glass_ink(pal, !st.ext_query.is_empty());
        let mid = |b: Rect| (b.x + b.w * 0.5, b.y + b.h * 0.5);
        let (x, y) = mid(h.boxes[0]);
        draw_search_icon(batch, x, y, d, ink);
        let (x, y) = mid(h.boxes[1]);
        glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, glass::glass_ink(pal, false));
        return;
    }
    // The phone Library is one column under a one-row header: nothing is drawn behind the
    // header until the page scrolls under it, and then its edge washes and blurs the covers.
    // The other glass tab pages are the same: the big title, the switch and what is under it
    // scroll with the page, and the header washes once they are under it.
    let flow = st.library_flow();
    let top_scrolls = st.title_scrolls();
    let scrolled = st.header_edge_on();
    if flow && st.selecting_titles() {
        crate::library_draw::draw_selection_header(gl, r, batch, st, scrolled);
        return;
    }
    // The words of a text capsule are measured first: the capsule is as wide as they are.
    if !st.header_words().is_empty() {
        let w = glass::text_capsule_words(r, pal, d, st.header_words());
        st.set_header_words_w(w);
    }
    let h = st.header_rects();
    let title = if st.ext_page_open() { "Extensions" } else { main_tab_title(tab) };
    // One measure at the big size decides which size fits beside the switch.
    let (em, room) = if st.shows_media_switch() {
        let key = crate::palette::title_width_key("main", title, cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.header_title_width.0 != key {
            st.header_title_width = (key, r.measure(title, pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle)));
        }
        // The switch stands after the widest of the four names, so it is in one place on every tab.
        let widest_key = crate::palette::title_width_key("widest", "", cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.main_title_widest.0 != widest_key {
            let widest = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse].into_iter().map(|t| r.measure(main_tab_title(t), pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle))).fold(0.0, f32::max);
            st.main_title_widest = (widest_key, widest);
        }
        (st.header_title_dp(st.header_title_width.1), (st.main_title_slot() - 28.0 * d).max(20.0 * d))
    } else if matches!(st.screen, Screen::Main(_)) && !st.ext_page_open() {
        // A main tab with no switch (More) sets its title at the size the others have (26 unless it is
        // squeezed), so the title does not change when the tab does.
        (gp::MAIN_TITLE_DP, h.title_room)
    } else {
        (pal.ty.size(Role::PageTitle), h.title_room)
    };
    // Without Frosted glass the header's edge is a plain band. The big title and the control are
    // page content, so the band goes down first and they go up over it (and off the top of the
    // screen) instead of being wiped at the first pixel of scroll. What is under the band's lower
    // edge, the covers, the chips, the part of the control that is still below it, passes under it.
    let pinned = st.top_pinned();
    let solid_band = scrolled && !glass_on(st) && (top_scrolls || st.desk_under_glass()) && !pinned;
    if solid_band {
        crate::library_draw::draw_edge(batch, st);
    }
    // The big title is page content (the mockup's): it goes up with the page and is drawn before
    // the header's fade, so the fade takes it. Only glass stays at the top.
    if top_scrolls {
        let hh = gp::HeaderRects { title_room: room, cy: h.cy + st.big_title_dy(), ..h };
        glass::draw_header_title(gl, r, batch, pal, d, &hh, title, Role::PageTitle, em * d, Rgba::hex(pal.text));
        if st.shows_media_switch() && !st.top_scrolls() {
            draw_media_switch(gl, r, batch, st);
        }
    }
    if top_scrolls || st.desk_under_glass() {
        if scrolled {
            if !solid_band && !pinned {
                crate::library_draw::draw_edge(batch, st);
            }
            if glass_on(st) {
                fill = Fill::Frost;
            }
        }
    } else {
        batch.rect(Rect::new(cx, 0.0, cw, hb), Rgba::hex(under), 0.0);
        glass::draw_header_title(gl, r, batch, pal, d, &gp::HeaderRects { title_room: room, ..h }, title, Role::PageTitle, em * d, Rgba::hex(pal.text));
        if st.shows_media_switch() {
            draw_media_switch(gl, r, batch, st);
        }
    }
    let ink = |on: bool| glass::glass_ink(pal, on);
    let glass_bg = glass_over(pal, under);
    let mid = |b: Rect| (b.x + b.w * 0.5, b.y + b.h * 0.5);
    match tab {
        MainTab::Library => {
            if let Some(t) = h.trailing {
                glass::draw_capsule(batch, pal, d, t, fill, under);
            }
            let (x, y) = mid(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.library_query.is_empty()));
            let (x, y) = mid(h.boxes[1]);
            draw_filter_icon(batch, x, y, d, ink(st.library_filter.any_active()));
            if st.filter_dot() {
                // Something is hiding titles: a dot, 9 from the corner, 8 across.
                let b = h.boxes[1];
                batch.circle(b.x + b.w - 13.0 * d, b.y + 13.0 * d, 4.0 * d, Rgba::hex(pal.main));
            }
            if h.n_boxes > 2 {
                let (x, y) = mid(h.boxes[2]);
                if st.lock_button_shown() {
                    // The Private chip is chosen: a padlock (it locks at once) where the
                    // computer's refresh button is.
                    glass::draw_line_icon(batch, LineIcon::Lock, x, y, 20.0 * d, ink(false));
                } else {
                    // A computer keeps its refresh button.
                    draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
                }
            }
        }
        MainTab::Updates if st.glass_page() => {
            // Search and mark all read, in one capsule (pulling the page down checks).
            if let Some(t) = h.trailing {
                glass::draw_capsule(batch, pal, d, t, fill, under);
            }
            let (x, y) = mid(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.updates_query.is_empty()));
            let (x, y) = mid(h.boxes[1]);
            glass::draw_line_icon(batch, LineIcon::Select, x, y, 20.0 * d, ink(false));
            if h.n_boxes > 2 {
                // A computer cannot pull the page down: refresh is the third button.
                let (x, y) = mid(h.boxes[2]);
                draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
            }
        }
        MainTab::Updates => {
            // A phone has no refresh button (pulling the page down checks); a computer has.
            if h.n_boxes > 0 {
                glass::draw_capsule(batch, pal, d, h.boxes[0], fill, under);
                let (x, y) = mid(h.boxes[0]);
                draw_refresh_icon(batch, pal, x, y, d, ink(false), Rgba::hex(glass_bg));
            }
        }
        MainTab::History if st.glass_page() => {
            // Search and a bin (which asks before it clears), in one capsule.
            if let Some(t) = h.trailing {
                glass::draw_capsule(batch, pal, d, t, fill, under);
            }
            let (x, y) = mid(h.boxes[0]);
            draw_search_icon(batch, x, y, d, ink(!st.history_query.is_empty()));
            let (x, y) = mid(h.boxes[1]);
            glass::draw_line_icon(batch, LineIcon::Trash, x, y, 20.0 * d, ink(false));
        }
        MainTab::History => {
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], "Clear", fill, under, Rgba::hex(pal.red));
        }
        MainTab::Browse => {
            if st.browse_subtab != BrowseSubTab::Migrate {
                let ext = st.ext_page_open();
                let q = if ext { &st.ext_query } else { &st.source_query };
                if let Some(t) = h.trailing {
                    glass::draw_capsule(batch, pal, d, t, fill, under);
                }
                let (x, y) = mid(h.boxes[0]);
                draw_search_icon(batch, x, y, d, ink(!q.is_empty()));
                let (x, y) = mid(h.boxes[1]);
                if ext {
                    glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, ink(false));
                } else {
                    glass::draw_line_icon(batch, LineIcon::Puzzle, x, y, 20.0 * d, ink(false));
                    if st.extensions_dot() {
                        // Updates are waiting: a dot at the corner of the button.
                        let b = h.boxes[1];
                        batch.circle(b.x + b.w - 13.0 * d, b.y + 13.0 * d, 4.0 * d, Rgba::hex(pal.main));
                    }
                }
            }
        }
        MainTab::More => {}
    }
}

/// A button at the right end of a main header: a standard button high, as wide as its
/// words plus 8 dp each side (at least `min_dp`), its label centred. The hit area is the
/// header's right end, so this only decides what is drawn.
#[allow(clippy::too_many_arguments)]
fn header_button(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, label: &str, min_dp: f32, kind: ButtonKind, danger: bool) {
    let d = st.density;
    let lw = r.measure(label, pal.px(Role::Button, d), 200.0 * d, pal.weight(Role::Button));
    let w = button_width(lw, min_dp, d);
    let rect = button_rect(st.width - 12.0 * d, st.top_ins + 27.0 * d, w, button_h_dp(ButtonSize::Standard, pal.round), d);
    st.set_drawn_ctl(rect);
    draw_button(gl, r, batch, pal, d, rect, label, kind, danger);
}

/// The Manga | Anime switch. Modern: a segmented control on a plain track with a raised
/// thumb; Classic: the outlined box with the chosen half filled Holo blue.
pub(crate) fn draw_media_switch(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    let p = st.media_switch_rect();
    let anime = st.media_kind() == manga_core::model::MediaKind::Anime;
    if pal.round {
        let seg = gp::segmented(p.x, p.y, p.w, 2, d);
        // Going up under the header it fades away as a whole (track, thumb, its shadow and the
        // words), so nothing is left on the page.
        glass::draw_segmented_faded(gl, r, batch, pal, d, &seg, &["Manga", "Anime"], anime as usize, st.top_fade().switch);
        return;
    }
    let half = p.w * 0.5;
    let on = Rect::new(if anime { p.x + half } else { p.x }, p.y, half, p.h);
    batch.rect(on, Rgba::hex(pal.accent), 0.0);
    batch.outline(p, Rgba::hex(pal.accent), 0.0, 1.0 * d);
    for (i, lbl) in ["MANGA", "ANIME"].into_iter().enumerate() {
        let active = (i == 1) == anime;
        let col = if active { Rgba::hex(pal.on_accent) } else { Rgba::hex(pal.sub) };
        let lw = r.measure(lbl, pal.px(Role::TabLabel, d), half, pal.weight(Role::TabLabel));
        r.text(gl, batch, lbl, p.x + i as f32 * half + (half - lw) * 0.5, p.y + p.h * 0.5 + 4.5 * d, pal.px(Role::TabLabel, d), half, col, pal.weight(Role::TabLabel));
    }
}

/// The Library's one Continue reading item: Modern's small card at the right of the chip row
/// (cover, "Continue reading", where it carries on, a round play button), or Classic's flat
/// strip under the tabs. `top` and `bottom` are the strip's band (Classic only).
fn draw_continue_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, top: f32, bottom: f32) {
    let pal = palette(st);
    let d = st.density;
    let classic = st.shown_look() == Look::Classic;
    let Some(card) = st.continue_card() else { return };
    let Some(item) = st.continue_items.first() else { return };
    let hovered = st.hover.is_some_and(|(h, _)| h.rect == Rect::new(card.x + st.frame_shift(), card.y, card.w, card.h));
    if classic {
        // The board's flat strip: a lighter band, a line under it, "CONTINUE" in accent, the
        // title and place in one line, and a bare play mark at the right.
        batch.rect(Rect::new(st.content_left(), top, st.content_width(), bottom - top), Rgba::hex(pal.card), 0.0);
        batch.rect(Rect::new(st.content_left(), bottom - d, st.content_width(), d), Rgba::hex(pal.div), 0.0);
        if hovered {
            batch.rect(card, Rgba::hex(pal.text).with_alpha(0.05), 0.0);
        }
        let cy = card.y + card.h * 0.5;
        let lead = pal.px(Role::SectionLabel, d);
        let tx = card.x + 20.0 * d;
        let head = "CONTINUE";
        if st.continue_head_w.0 != d {
            st.continue_head_w = (d, r.measure(head, lead, 200.0 * d, pal.weight(Role::SectionLabel)));
        }
        let hw = st.continue_head_w.1;
        r.text(gl, batch, head, tx, cy + 4.5 * d, lead, hw + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        let lx = tx + hw + 14.0 * d;
        let room = (card.x + card.w - 64.0 * d - lx).max(40.0);
        r.text(gl, batch, &item.line, lx, cy + 5.0 * d, pal.px(Role::Body, d), room, Rgba::hex(pal.text), pal.weight(Role::Body));
        draw_play_triangle(batch, card.x + card.w - 32.0 * d, cy, d * 1.5, Rgba::hex(pal.accent));
        return;
    }
    // Modern: the same card as the phone's (cover, name, where it carries on, a round play
    // button), a computer's hover outlined.
    crate::library_draw::draw_continue_card(gl, r, batch, st, pal, card);
    if hovered {
        batch.outline(card, Rgba::hex(pal.accent).with_alpha(0.6), pal.r_card * d, 1.0 * d);
    }
}

/// A right-pointing triangle centred on (cx, cy), drawn as thin vertical slices.
pub(crate) fn draw_play_triangle(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let (w, h) = (11.0 * d, 14.0 * d);
    let x0 = cx - w * 0.4;
    let steps = 11;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let hh = h * (1.0 - t);
        batch.rect(Rect::new(x0 + w * i as f32 / steps as f32, cy - hh * 0.5, w / steps as f32 + 0.5, hh), col, 0.0);
    }
}

/// The card between chapters: what was finished, what's next, a skipped-chapter warning,
/// and its buttons, on the reader's black.
fn draw_chapter_card(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    // On the reader's black, in the look's own palette (Modern's round buttons and type; no glass).
    let pal = crate::palette::reader_content_palette(st);
    let Some(card) = st.chapter_card() else { return };
    let d = st.density;
    let (w, h) = (st.width, st.height);
    batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000), 0.0);
    let col_w = (w - 64.0 * d).min(420.0 * d);
    let center = |r: &mut Renderer, text: &str, size: f32, weight: Weight| -> f32 {
        let tw = r.measure(text, size, col_w, weight);
        (w - tw) * 0.5
    };
    let mut y = h * 0.5 - 120.0 * d;
    let lbl = "Finished";
    let x = center(r, lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += 28.0 * d;
    let x = center(r, &card.finished, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &card.finished, x.max((w - col_w) * 0.5), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.text), pal.weight(Role::Heading));
    y += 40.0 * d;
    let (lbl, name) = match card.next.as_deref() {
        Some(n) => ("Next", n.to_string()),
        None => ("That was the last chapter", "You're all caught up".to_string()),
    };
    let x = center(r, lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += 26.0 * d;
    let x = center(r, &name, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &name, x.max((w - col_w) * 0.5), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.accent), pal.weight(Role::Heading));
    if let Some(gap) = card.gap.as_deref() {
        y += 26.0 * d;
        let x = center(r, gap, pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        r.text(gl, batch, gap, x.max((w - col_w) * 0.5), y, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.warn_text), pal.weight(Role::RowDesc));
    }
    for (b, kind) in st.chapter_card_buttons() {
        if pal.round {
            let (lbl, k) = match kind {
                CardButton::ReadNext => ("Read next chapter", ButtonKind::Primary),
                CardButton::AddToLibrary => ("Add this series to my library", ButtonKind::Tinted),
            };
            crate::parts::draw_button(gl, r, batch, pal, d, b, lbl, k, false);
            continue;
        }
        let (lbl, fill, fg) = match kind {
            CardButton::ReadNext => ("Read next chapter", Rgba::hex(pal.main), Rgba::hex(pal.on_main)),
            CardButton::AddToLibrary => ("Add this series to my library", Rgba::hex(pal.accent).with_alpha(0.16), Rgba::hex(pal.accent)),
        };
        batch.rect(b, fill, 0.0);
        let lw = r.measure(lbl, pal.px(Role::Button, d), b.w - 16.0 * d, pal.weight(Role::Button));
        r.text(gl, batch, lbl, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), b.w - 16.0 * d, fg, pal.weight(Role::Button));
    }
    let hint = if card.next.is_some() { format!("or keep {}", if st.desktop { "turning pages" } else { "swiping" }) } else { String::new() };
    if let Some((last, _)) = st.chapter_card_buttons().last() {
        if !hint.is_empty() {
            let x = center(r, &hint, pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
            r.text(gl, batch, &hint, x, last.y + last.h + 28.0 * d, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
    }
}

/// A settings row's list of values, the current one ticked, over a dimmed page.
fn draw_choice_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(b) = st.choice_rect() else { return };
    let d = st.density;
    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.35), 0.0);
    draw_popup_panel(batch, pal, d, b);
    let lines_from = batch.len();
    let kind = st.choice_menu.map(|(c, _)| c);
    for (i, (row, label, on)) in st.choice_rows().into_iter().enumerate() {
        // A line that needs an add-on that is not here: grey, its note under it.
        let blocked = kind.and_then(|c| st.choice_blocked(c, i));
        if let Some(a) = blocked {
            let line_h = 48.0 * d;
            r.text(gl, batch, &label, row.x + 16.0 * d, row.y + line_h * 0.5 + 5.0 * d, pal.px(Role::RowTitle, d), row.w - 32.0 * d, Rgba::hex(pal.sub).with_alpha(0.6), pal.weight(Role::RowTitle));
            let em = pal.px(Role::Meta, d);
            let note = a.needs_line();
            let lines = wrap_lines(r, &note, em, row.w - 32.0 * d, 2, pal.weight(Role::Meta));
            for (k, line) in lines.iter().enumerate() {
                r.text(gl, batch, line, row.x + 16.0 * d, row.y + line_h + 2.0 * d + k as f32 * 14.0 * d, em, row.w - 32.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
            }
            continue;
        }
        let danger = kind.is_some_and(|c| st.choice_danger(c, i));
        let col = if danger { Rgba::hex(pal.error_text) } else if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.text) };
        r.text(gl, batch, &label, row.x + 16.0 * d, row.y + row.h * 0.5 + 5.0 * d, pal.px(Role::RowTitle, d), row.w - 60.0 * d, col, pal.weight(Role::RowTitle));
        if on {
            draw_check_circle_icon(batch, row.x + row.w - 26.0 * d, row.y + row.h * 0.5, d, Rgba::hex(pal.accent));
        }
    }
    // A list that scrolls inside its box shows only what is inside it.
    if st.choice_scroll_max() > 0.0 {
        batch.clip_y(lines_from, b.y + 4.0 * d, b.y + b.h - 4.0 * d);
    }
}

/// The title page's pop-up list (Download, More, or Filter & sort), hanging from its button.
fn draw_title_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(b) = st.title_menu_rect() else { return };
    let d = st.density;
    draw_popup_panel(batch, pal, d, b);
    for (row, item) in st.title_menu_rows() {
        let text_x = row.x + 16.0 * d;
        let room = row.w - 32.0 * d - if item.tick.is_some() { 28.0 * d } else { 0.0 };
        // The first line of the search list only says what is searched.
        let ink = if item.act == manga_core::ui::TitleAct::Header { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
        r.text(gl, batch, &item.label, text_x, row.y + row.h * 0.5 + 5.0 * d, pal.px(Role::RowTitle, d), room, ink, pal.weight(Role::RowTitle));
        if let Some(on) = item.tick {
            draw_holo_checkbox(batch, pal, row.x + row.w - 36.0 * d, row.y + (row.h - 20.0 * d) * 0.5, d, on);
        }
    }
}

/// The title page's header while chapters are being picked: a cross to stop, how many
/// are picked, and "Select all".
fn draw_selection_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    batch.mark_controls();
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    let title = st.selected_words();
    if pal.round {
        // The same skeleton as every opened page: Close in the round button, the title, and
        // "Select all" in a text capsule.
        let (fill, under) = (control_glass(st), bg(st));
        let w = glass::text_capsule_words(r, pal, d, "Select all");
        st.set_header_words_w(w);
        let h = st.header_rects();
        let close = h.lead.unwrap_or_default();
        glass::draw_capsule(batch, pal, d, close, fill, under);
        glass::draw_cross(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, glass::glass_ink(pal, false));
        glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], "Select all", fill, under, glass::glass_ink(pal, false));
        glass::draw_header_title(gl, r, batch, pal, d, &h, &title, Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
        return;
    }
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    let (close, all) = st.selection_header_rects();
    draw_close_icon(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, Rgba::hex(pal.accent));
    let ty = st.top_ins + 34.0 * d;
    r.text(gl, batch, &title, 52.0 * d, ty, pal.px(Role::SubTitle, d), (all.x - 60.0 * d).max(60.0), Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    let lbl = "Select all";
    let w = r.measure(lbl, pal.px(Role::Button, d), all.w, pal.weight(Role::Button));
    let right = all.x + all.w - 4.0 * d;
    batch.rect(Rect::new(right - w - 7.0 * d, st.top_ins + 9.0 * d, w + 14.0 * d, 36.0 * d), Rgba::hex(pal.accent).with_alpha(0.14), 0.0);
    r.text(gl, batch, lbl, right - w, ty, pal.px(Role::Button, d), all.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
}

/// The bar along the bottom while chapters are picked: one button per action. A label
/// too wide for its slot goes on two lines.
fn draw_selection_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let bar = st.selection_bar();
    let Some(&(first, _)) = bar.first() else { return };
    let d = st.density;
    batch.rect(Rect::new(0.0, first.y, st.width, first.h + st.bot_ins), Rgba::hex(bar_fill(st, pal)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(0.0, first.y, st.width, d), Rgba::hex(pal.accent).with_alpha(0.6), 0.0);
    }
    let size = pal.px(Role::Chip, d);
    for (rect, action) in bar {
        let lbl = action.label(st.desktop);
        let room = rect.w - 10.0 * d;
        let lines: Vec<&str> = if r.measure(lbl, size, rect.w * 2.0, pal.weight(Role::Chip)) > room {
            match lbl.split_once(' ') {
                Some((a, b)) => vec![a, b],
                None => vec![lbl],
            }
        } else {
            vec![lbl]
        };
        let line_h = 16.0 * d;
        let top = rect.y + rect.h * 0.5 - line_h * lines.len() as f32 * 0.5 + 12.0 * d;
        for (i, line) in lines.iter().enumerate() {
            let lw = r.measure(line, size, room, pal.weight(Role::Chip));
            let alpha = if st.selection_enabled(action) { 1.0 } else { 0.4 };
            r.text(gl, batch, line, rect.x + (rect.w - lw) * 0.5, top + i as f32 * line_h, size, room, Rgba::hex(pal.accent).with_alpha(alpha), pal.weight(Role::Chip));
        }
    }
}

/// The size (pixels) of a sub-page title: 22 dp, stepping down when the controls beside it
/// leave too little room. Measured once per title, room and density, then remembered.
pub(crate) fn sub_title_px(r: &mut Renderer, st: &mut AppState, pal: &Palette, title: &str, room: f32) -> f32 {
    let d = st.density;
    let key = crate::palette::title_width_key("sub", title, room, d, pal.round, pal.ty.size(Role::SubTitle));
    if st.header_title_width.0 != key {
        st.header_title_width = (key, r.measure(title, pal.px(Role::SubTitle, d), f32::MAX, pal.weight(Role::SubTitle)));
    }
    crate::palette::sub_title_dp(pal.ty.size(Role::SubTitle), st.header_title_width.1, room) * d
}

/// Modern, every opened page: the glass Back button, the title (17, left aligned, taking
/// all the room the controls leave) and the glass pieces at the right, drawn empty. Returns
/// where they are so the caller puts its icon or words in the boxes. `words` are the text
/// capsule's words, if the page has one.
fn draw_opened_chrome(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, title: &str, words: &str) -> gp::HeaderRects {
    let pal = palette(st);
    let d = st.density;
    batch.mark_controls();
    let (mut fill, under) = (control_glass(st), bg(st));
    if st.rows_under_header() {
        // A page that scrolls its top (the Extensions page, the Private library) or a computer's
        // page: plain until the page is under the header, then the header's edge.
        if st.header_edge_on() {
            crate::library_draw::draw_edge(batch, st);
            if glass_on(st) {
                fill = Fill::Frost;
            }
        }
    } else {
        let hb = st.header_bottom();
        // Rows that have scrolled under the header fade out over a short distance below it, so a
        // card is never cut flat with a lone divider at the cut (Modern; Classic's header is solid).
        if pal.round && !pal.square && st.scroll_y > 0.5 {
            glass::draw_edge_fade(batch, st.width, hb, hb + glass::EDGE_FADE_DP * d, under);
        }
        batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(under), 0.0);
    }
    if !words.is_empty() {
        let w = glass::text_capsule_words(r, pal, d, words);
        st.set_header_words_w(w);
    }
    let h = st.header_rects();
    // A page with its Back button elsewhere (Settings' two panes) has none here.
    if let Some(back) = h.lead {
        // The Back button forms in place as a page opens from a main page (and dissolves going back).
        let form = st.back_form();
        glass::draw_capsule_formed(batch, pal, d, back, fill, under, form);
        glass::draw_back_chevron(batch, back.x + back.w * 0.5, back.y + back.h * 0.5, d, glass::glass_ink(pal, false).with_alpha(form));
    }
    if let (Some(t), Some((_, gp::Trailing::Icons(_)))) = (h.trailing, st.header_spec()) {
        glass::draw_capsule(batch, pal, d, t, fill, under);
    }
    // The page's name goes as content comes under it and is back at the top (the mockup has no
    // pinned names): blurred covers and words beside a name would make it hard to read.
    let shown = 1.0 - st.edge_amount();
    if shown > 0.0 {
        let em = sub_title_px(r, st, pal, title, h.title_room);
        glass::draw_header_title(gl, r, batch, pal, d, &h, title, Role::SubTitle, em, Rgba::hex(pal.text).with_alpha(shown));
    }
    h
}

/// The two-column More page's list, beside one of the pages it opens on the right.
fn draw_more_col_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if st.more_two_col() {
        crate::settings_draw::draw_more_list(gl, r, batch, st);
    }
}

fn draw_sub_header(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
    actions: &[&str],
) {
    let pal = palette(st);
    let d = st.density;
    if pal.round {
        let words = st.header_words();
        let h = draw_opened_chrome(gl, r, batch, st, title, words);
        let (fill, under) = (control_glass(st), bg(st));
        if !words.is_empty() {
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], words, fill, under, glass::glass_ink(pal, false));
        }
        return;
    }
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(pal.accent), 0.0);

    let ty = st.top_ins + 34.0 * d;
    draw_back_arrow(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
    let right_pad = (actions.len() as f32) * 68.0 * d + 16.0 * d;
    let room = crate::palette::sub_title_room(st.width, d, right_pad);
    let em = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));

    // Each action's words end at the right of its 68-point slot; the rightmost may reach
    // further left (its click area is wider).
    for (i, act) in actions.iter().rev().enumerate() {
        let right = st.width - (i as f32) * 68.0 * d - 12.0 * d;
        let room = if i == 0 { 80.0 * d } else { 64.0 * d };
        if act.is_empty() {
            continue;
        }
        // A tinted button, header height, its words centred.
        let w = r.measure(act, pal.px(Role::Button, d), room, pal.weight(Role::Button));
        let rect = button_rect(right + 8.0 * d, st.top_ins + 27.0 * d, w + 16.0 * d, button_h_dp(ButtonSize::Standard, pal.round), d);
        st.set_drawn_ctl(rect);
        draw_button(gl, r, batch, pal, d, rect, act, ButtonKind::Tinted, false);
    }
}

fn draw_sub_header_with_search(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
    show_web: bool,
    show_search: bool,
) {
    let pal = palette(st);
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    let d = st.density;
    if pal.round {
        if show_web && st.glass_page() {
            // A source on the glass phone: search, filter and the site's own page, in one capsule.
            let h = draw_opened_chrome(gl, r, batch, st, title, "");
            let ink = glass::glass_ink(pal, false);
            let mid = |b: Rect| (b.x + b.w * 0.5, b.y + b.h * 0.5);
            let (x, y) = mid(h.boxes[0]);
            draw_search_icon(batch, x, y, d, glass::glass_ink(pal, st.browse_feed == BrowseFeed::Search && !st.browse_query.is_empty()));
            let filtering = st.browse_feed == BrowseFeed::Search && st.filters_changed();
            let (x, y) = mid(h.boxes[1]);
            draw_filter_icon(batch, x, y, d, glass::glass_ink(pal, filtering));
            let (x, y) = mid(h.boxes[2]);
            glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, ink);
            return;
        }
        // A source: Website then search; Languages and Model: search alone.
        let words = if show_web { "Website" } else { "" };
        let h = draw_opened_chrome(gl, r, batch, st, title, words);
        let (fill, under) = (control_glass(st), bg(st));
        let ink = glass::glass_ink(pal, false);
        if show_web {
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], "Website", fill, under, ink);
            glass::draw_capsule(batch, pal, d, h.boxes[1], fill, under);
            draw_search_icon(batch, h.boxes[1].x + h.boxes[1].w * 0.5, h.cy, d, ink);
        } else if show_search {
            draw_search_icon(batch, h.boxes[0].x + h.boxes[0].w * 0.5, h.cy, d, ink);
        }
        return;
    }
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    let ty = st.top_ins + 34.0 * d;
    draw_back_arrow(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
    let rpad = (if show_web { 64.0 } else { 0.0 } + if show_search { 56.0 } else { 0.0 } + 16.0) * d;
    let room = crate::palette::sub_title_room(st.width, d, rpad);
    let em = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    if show_web {
        let w = r.measure("Website", pal.px(Role::Button, d), 54.0 * d, pal.weight(Role::Button));
        st.set_drawn_ctl(Rect::new(st.width - 66.0 * d - w, st.top_ins + 27.0 * d - 18.0 * d, w + 16.0 * d, 36.0 * d));
        r.text(gl, batch, "Website", st.width - 58.0 * d - w, ty, pal.px(Role::Button, d), 54.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
    if show_search {
        draw_search_icon(batch, st.width - 32.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
    }
}

fn draw_search_header_with_lang(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    title: &str,
) {
    batch.mark_controls();
    let pal = palette(st);
    if st.search_whole() {
        draw_inline_search_header(gl, r, batch, st);
        return;
    }
    let d = st.density;
    // The chip fits its words ("Language: EN +2"); the title gives way.
    let lbl = st.lang_chip_text();
    if let (true, Some(field), Some(cross)) = (st.glass_page(), st.search_field_rect(), st.search_clear_rect()) {
        // The glass phone: Back, then the field with the words searched and a cross.
        let (fill, under) = (control_glass(st), bg(st));
        batch.rect(Rect::new(0.0, 0.0, st.width, st.header_bottom()), Rgba::hex(under), 0.0);
        let h = st.header_rects();
        let back = h.lead.unwrap_or_default();
        glass::draw_capsule(batch, pal, d, back, fill, under);
        glass::draw_back_chevron(batch, back.x + back.w * 0.5, back.y + back.h * 0.5, d, glass::glass_ink(pal, false));
        glass::draw_search_field(batch, pal, d, field, field.h * 0.5, 1.0);
        let ink = glass::glass_ink(pal, false);
        draw_search_icon(batch, field.x + 26.0 * d, field.y + field.h * 0.5, d, ink);
        let em = pal.px(Role::Body, d);
        let room = (cross.x - field.x - 50.0 * d).max(20.0 * d);
        let base = manga_core::ui::ui_parts::label_baseline(field.y, field.h, em);
        r.text(gl, batch, &st.global_query, field.x + 50.0 * d, base, em, room, Rgba::hex(pal.text), pal.weight(Role::Body));
        glass::draw_clear_disc(batch, pal, d, cross.x + cross.w * 0.5 - 4.0 * d, cross.y + cross.h * 0.5);
        return;
    }
    if pal.round {
        let em = pal.px(Role::Button, d);
        let w = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Button));
        st.set_header_words_w(w);
        let h = draw_opened_chrome(gl, r, batch, st, title, "");
        let (fill, under) = (control_glass(st), bg(st));
        let ink = glass::glass_ink(pal, false);
        glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], &lbl, fill, under, ink);
        glass::draw_capsule(batch, pal, d, h.boxes[1], fill, under);
        draw_search_icon(batch, h.boxes[1].x + h.boxes[1].w * 0.5, h.cy, d, ink);
        return;
    }
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, pal)), 0.0);
    let ty = st.top_ins + 34.0 * d;
    let icy = st.top_ins + 27.0 * d;
    batch.rect(Rect::new(0.0, hb - 2.0 * d, st.width, 2.0 * d), Rgba::hex(pal.accent), 0.0);
    draw_back_arrow(batch, 24.0 * d, icy, d, Rgba::hex(pal.accent));
    let em = pal.px(Role::Chip, d);
    let lw = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Chip));
    let cw = lw + 16.0 * d;
    let px = st.width - LANG_CHIP_RIGHT * d - cw;
    let room = (px - 60.0 * d).max(60.0);
    let em_title = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em_title, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    st.set_drawn_ctl(Rect::new(px, st.top_ins + 14.0 * d, cw, 26.0 * d));
    batch.rect(Rect::new(px, st.top_ins + 14.0 * d, cw, 26.0 * d), Rgba::hex(pal.accent).with_alpha(0.18), 0.0);
    r.text(gl, batch, &lbl, px + 8.0 * d, st.top_ins + 31.0 * d, em, lw + d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
    draw_search_icon(batch, st.width - 30.0 * d, icy, d, Rgba::hex(pal.accent));
}

fn draw_heart_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba, filled: bool) {
    if filled {
        batch.circle(cx - 4.0 * d, cy - 2.6 * d, 4.4 * d, col);
        batch.circle(cx + 4.0 * d, cy - 2.6 * d, 4.4 * d, col);
        for step in 0..6 {
            let s = step as f32;
            let hw = (8.2 - s * 1.35).max(1.2) * d;
            batch.rect(Rect::new(cx - hw, cy - 1.2 * d + s * 1.55 * d, hw * 2.0, 2.0 * d), col, 0.5 * d);
        }
    } else {
        batch.outline_raw(Rect::new(cx - 8.4 * d, cy - 7.0 * d, 8.8 * d, 8.8 * d), col, 4.4 * d, 1.7 * d);
        batch.outline_raw(Rect::new(cx - 0.4 * d, cy - 7.0 * d, 8.8 * d, 8.8 * d), col, 4.4 * d, 1.7 * d);
        for step in 0..5 {
            let s = step as f32 * 1.45 * d;
            batch.rect(Rect::new(cx - 7.0 * d + s, cy + 0.5 * d + s, 2.1 * d, 2.1 * d), col, 0.5 * d);
            batch.rect(Rect::new(cx + 4.9 * d - s, cy + 0.5 * d + s, 2.1 * d, 2.1 * d), col, 0.5 * d);
        }
    }
}

fn draw_person_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.circle(cx, cy - 2.6 * d, 2.4 * d, col);
    batch.rect(Rect::new(cx - 4.2 * d, cy + 1.0 * d, 8.4 * d, 3.6 * d), col, 2.0 * d);
}

pub(crate) fn draw_check_circle_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    batch.rect(Rect::new(cx - 10.5 * d, cy - 10.5 * d, 21.0 * d, 21.0 * d), col.with_alpha(0.18), 10.5 * d);
    batch.outline_raw(Rect::new(cx - 10.5 * d, cy - 10.5 * d, 21.0 * d, 21.0 * d), col, 10.5 * d, 1.6 * d);
    // Crisp Dark Holo checkmark
    for step in 0..4 {
        let s = step as f32 * 1.1 * d;
        batch.rect(Rect::new(cx - 5.2 * d + s, cy - 0.3 * d + s, 2.1 * d, 2.1 * d), col, 0.5 * d);
    }
    for step in 0..7 {
        let s = step as f32 * 1.15 * d;
        batch.rect(Rect::new(cx - 2.0 * d + s, cy + 2.8 * d - s, 2.1 * d, 2.1 * d), col, 0.5 * d);
    }
}

/// A tab's icon, drawn as the boards draw it: a 22 dp outline icon (stroke 1.9 on a 24 grid,
/// round ends), the three dots of More filled. `iy` is the top of the icon's old 16 dp
/// glyph; the 22 dp box is centred on it.
pub(crate) fn draw_tab_icon(batch: &mut Batch, t: MainTab, cx: f32, iy: f32, d: f32, col: Rgba, modern: bool) {
    let k = 22.0 * d / 24.0;
    let (ox, oy) = (cx - 11.0 * d, iy - 3.0 * d);
    let w = 1.9 * k;
    // Polyline through points on the 24 grid.
    let line = |batch: &mut Batch, pts: &[(f32, f32)]| {
        for p in pts.windows(2) {
            batch.stroke(ox + p[0].0 * k, oy + p[0].1 * k, ox + p[1].0 * k, oy + p[1].1 * k, w, col);
        }
    };
    // An arc of a circle (angles in degrees, y down), as short strokes.
    let arc = |batch: &mut Batch, (cx_, cy_, r): (f32, f32, f32), a0: f32, a1: f32| {
        let n = 10;
        let mut prev = None;
        for i in 0..=n {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            let p = (cx_ + r * a.cos(), cy_ + r * a.sin());
            if let Some(q) = prev {
                line(batch, &[q, p]);
            }
            prev = Some(p);
        }
    };
    match t {
        // Modern: books on a shelf, and a bell with a soft rim.
        MainTab::Library if modern => crate::round_icons::library_tab(&mut crate::round_icons::Pen { batch, ox, oy, k, w, col }),
        MainTab::Updates if modern => crate::round_icons::bell_tab(&mut crate::round_icons::Pen { batch, ox, oy, k, w, col }),
        MainTab::Library => {
            // The book: its page block and the foot of its cover.
            batch.outline_raw(Rect::new(ox + 4.0 * k, oy + 3.0 * k, 15.0 * k, 16.0 * k), col, 2.0 * k, w);
            line(batch, &[(4.0, 19.5), (5.0, 21.3), (6.6, 19.2)]);
            line(batch, &[(8.0, 7.0), (15.0, 7.0)]);
        }
        MainTab::Updates => {
            // The bell: dome, flared sides, rim, and the clapper.
            arc(batch, (12.0, 8.0, 6.0), 180.0, 360.0);
            line(batch, &[(18.0, 8.0), (18.6, 11.5), (19.6, 14.8), (21.0, 17.0), (3.0, 17.0), (4.4, 14.8), (5.4, 11.5), (6.0, 8.0)]);
            arc(batch, (12.0, 19.1, 1.9), 180.0, 0.0);
        }
        MainTab::History => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(12.0, 7.0), (12.0, 12.0), (15.0, 14.0)]);
        }
        MainTab::Browse => {
            batch.outline_raw(Rect::new(ox + 3.0 * k, oy + 3.0 * k, 18.0 * k, 18.0 * k), col, 9.0 * k, w);
            line(batch, &[(15.5, 8.5), (13.5, 13.5), (8.5, 15.5), (10.5, 10.5), (15.5, 8.5)]);
        }
        // Three filled dots. Modern's are the glass icons' (radius 1.8); Classic keeps its 1.7.
        MainTab::More if modern => glass::draw_dots(batch, cx, iy + 8.0 * d, 22.0 * d, col),
        MainTab::More => {
            for x in [5.0, 12.0, 19.0] {
                batch.circle(ox + x * k, oy + 12.0 * k, 1.7 * k, col);
            }
        }
    }
}

/// A tab's icon as the glass tab bars draw it: a filled shape (our own drawings, in the manner of
/// Apple's tab bars), `size_dp` across, centred on (`cx`, `cy`). The clock's hands and the
/// compass's needle are cut out of the fill, so the bar's glass shows through them. The labelled
/// side panel keeps `draw_tab_icon`'s outlines.
pub(crate) fn draw_tab_icon_filled(batch: &mut Batch, t: MainTab, cx: f32, cy: f32, d: f32, size_dp: f32, col: Rgba) {
    if !glass::round_icons() {
        // Classic: its own outline icons (a few strokes each), not the filled drawings.
        let dd = d * size_dp / BAR_ICON_FILLED_DP;
        draw_tab_icon(batch, t, cx, cy - 8.0 * dd, dd, col, false);
        return;
    }
    crate::filled_icons::draw(batch, t, cx, cy, size_dp * d, col);
}

/// The floating bar on the pages under Browse and More (the glass phone): the page colour washed
/// up behind it, the page frosted into it, then the bar itself with the page's tab lit.
/// The page colour under the floating bar, down to the screen's edge, on every page that has the bar.
fn draw_strip_under_bar(batch: &mut Batch, st: &AppState) {
    if !st.floating_bar() || st.bottom_bar_hidden_by_keyboard() {
        return;
    }
    let bar = st.nav_bar_rect();
    // Content fades out over a short distance before the bar (the same on every page and both phone
    // sizes), so the last row is never cut flat at the bar's top; the bar then lies on page colour.
    glass::draw_edge_fade(batch, st.width, bar.y, bar.y - glass::EDGE_FADE_DP * st.density, bg(st));
    batch.rect(Rect::new(0.0, bar.y, st.width, st.height - bar.y), Rgba::hex(bg(st)), 0.0);
    if !st.bands_to_screen_edges {
        return;
    }
    // The wash grows over the bar's whole height (and a little above it), so the row of covers
    // behind the bar's rounded ends fades out with the bar instead of ending in a hard edge.
    glass::draw_bottom_strip(batch, st.width, bar.y + bar.h, st.height, bar.h + 20.0 * st.density, bg(st));
    // Beside the bar's ends nothing may show (a cover sticking out as a sliver): the page colour
    // is full there, from the bar's top, easing in over the 8 dp above it; the bar's round ends
    // get the same in the corners the capsule leaves empty.
    let (ease, page) = (8.0 * st.density, Rgba::hex(bg(st)));
    const STEPS: usize = 4;
    for (x, w) in [(0.0, bar.x), (bar.x + bar.w, st.width - bar.x - bar.w)] {
        if w <= 0.5 {
            continue;
        }
        for i in 0..STEPS {
            let a = (i as f32 + 0.5) / STEPS as f32;
            batch.rect(Rect::new(x, bar.y - ease + i as f32 * ease / STEPS as f32, w, ease / STEPS as f32 + 0.5), page.with_alpha(a), 0.0);
        }
        batch.rect(Rect::new(x, bar.y, w, bar.h), page, 0.0);
    }
    let pal = palette(st);
    if pal.round && !pal.square {
        let (r, cy) = (bar.h * 0.5, bar.y + bar.h * 0.5);
        const SLICES: usize = 48;
        let sw = r / SLICES as f32;
        for i in 0..SLICES {
            // The slice's distance from the cap's tip, taken at its inner side so the capsule's rim covers the rest.
            let dx = (i as f32 + 1.0) * sw;
            let hh = (r * r - (r - dx) * (r - dx)).max(0.0).sqrt();
            for x in [bar.x + i as f32 * sw, bar.x + bar.w - (i as f32 + 1.0) * sw] {
                batch.rect(Rect::new(x, bar.y, sw + 0.5, cy - hh - bar.y), page, 0.0);
                batch.rect(Rect::new(x, cy + hh, sw + 0.5, bar.y + bar.h - cy - hh), page, 0.0);
            }
        }
    }
}

pub(crate) fn draw_subpage_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, _screen: (i32, i32)) {
    let Some(tab) = st.bar_tab().filter(|_| st.subpage_bar() && st.floating_bar()) else { return };
    batch.mark_controls();
    let pal = palette(st);
    crate::library_draw::measure_words(r, st);
    if !st.bottom_bar_hidden_by_keyboard() {
        glass::draw_bottom_fade(batch, pal, st.density, st.width, st.height, 130.0 * st.density, bg(st));
        draw_strip_under_bar(batch, st);
    }
    draw_navigation(gl, r, batch, st, tab);
}

fn draw_navigation(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    // Big-screen mode has no side panel, rail or tab bar on its kept pages.
    if st.big_on() {
        return;
    }
    if st.framed_main() {
        // The sidebar is drawn beside the page, after it is moved into place. Picking covers
        // still gets its glass tray, in the middle of the page and clear of the panel.
        if st.library_tray_drawn() {
            batch.mark_controls();
            crate::library_draw::draw_tray(gl, r, batch, st);
        }
        return;
    }
    if st.wide_sidebar() {
        draw_sidebar(gl, r, batch, st, active, st.nav_rail_width());
    } else if st.use_nav_rail() {
        draw_nav_rail(gl, r, batch, st, active);
        // Picking covers: the tray, in the page's room beside the rail.
        if st.rail_glass() && st.library_tray_drawn() {
            batch.mark_controls();
            crate::library_draw::draw_tray(gl, r, batch, st);
        }
    } else if !st.bottom_bar_hidden_by_keyboard() {
        draw_bottom_tabs(gl, r, batch, st, active);
    }
}

/// The desktop's sidebar: the app's name, then each tab with its icon and name.
/// How far in from the column's left edge the app's mark sits: the rows' own inset.
fn ui_parts_side_inset(d: f32) -> f32 {
    manga_core::ui::ui_parts::SIDE_ROW_INSET_DP * d
}

fn draw_sidebar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab, w: f32) {
    let pal = palette(st);
    let d = st.density;
    // The Modern places (Classic in a computer's window has them too, drawn square and flat).
    let modern = pal.round;
    let square = pal.square;
    let panel = st.sidebar_rect();
    if square {
        // Classic's own panel colour and line, in the column the Modern layout leaves for it.
        let edge = panel.w.ceil();
        batch.rect(Rect::new(0.0, 0.0, edge, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(edge - d.round().max(1.0), 0.0, d.round().max(1.0), st.height), Rgba::hex(pal.div), 0.0);
    } else if modern {
        // Apple's sidebar: a flat column from the top of the window to the bottom in its own
        // tone, a hairline where it meets the page. No card, no rounded corners, no shadow, no
        // glass. It runs to the next whole pixel (the page starts at a fraction of one on most
        // screens) and the hairline is the last whole pixel of it.
        let tone = crate::settings_draw::side_tone(pal, bg(st));
        let edge = panel.w.ceil();
        let line_w = d.round().max(1.0);
        batch.rect(Rect::new(0.0, 0.0, edge, st.height), Rgba::hex(tone), 0.0);
        batch.rect(Rect::new(edge - line_w, 0.0, line_w, st.height), Rgba::hex(crate::settings_draw::side_hairline(pal, tone)), 0.0);
    } else {
        batch.rect(Rect::new(0.0, 0.0, w, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(w - d, 0.0, d, st.height), Rgba::hex(pal.div), 0.0);
    }
    // The mark: an open page and a filled one (Modern: on an accent-tinted rounded square, 44
    // across, 16 in from the panel's edge; the name 12 past it).
    let (lx, ly) = if modern { (panel.x + ui_parts_side_inset(d), panel.y + 20.0 * d) } else { (20.0 * d, 22.0 * d) };
    if modern {
        if !square {
            batch.rect(Rect::new(lx, ly, 44.0 * d, 44.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), 12.0 * d);
        }
        let (mx, my) = (lx + 9.0 * d, ly + 8.0 * d);
        batch.outline(Rect::new(mx + 3.0 * d, my + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0, 2.0 * d);
        batch.rect(Rect::new(mx + 15.0 * d, my + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0);
        let wem = pal.px(Role::Wordmark, d);
        // (Classic has no tile round its mark, so its name sits closer.)
        let name_x = if square { lx + 49.0 * d } else { lx + 56.0 * d };
        r.text(gl, batch, "Holo Manga", name_x, label_baseline(ly, 44.0 * d, wem), wem, panel.w - 88.0 * d, Rgba::hex(pal.text), pal.weight(Role::Wordmark));
    } else {
        batch.outline(Rect::new(lx + 3.0 * d, ly + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0, 2.0 * d);
        batch.rect(Rect::new(lx + 15.0 * d, ly + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0);
        r.text(gl, batch, "Holo Manga", lx + 40.0 * d, ly + 20.0 * d, pal.px(Role::Wordmark, d), w - 72.0 * d, Rgba::hex(pal.text), pal.weight(Role::Wordmark));
    }
    let (start, item_h) = st.sidebar_layout();
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let y0 = start + i as f32 * item_h;
        let on = *t == active;
        if modern {
            // Rows are 44 high capsules inset in the column; the chosen one is a neutral capsule
            // with round ends. The icon is the accent colour whichever row it is, and the name
            // stays the normal text colour (Apple's sidebar).
            let _ = y0;
            let row = st.side_row(i);
            if square {
                // Classic: a flat accent wash on the chosen row, accent icon and name on it,
                // the others in the idle grey; the row is the same rectangle as Modern's.
                if on {
                    batch.rect(row, Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
                }
                let col = if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.nav_idle) };
                let role = if on { Role::SideItemOn } else { Role::SideItem };
                draw_tab_icon(batch, *t, row.x + 23.0 * d, row.y + (row.h - 16.0 * d) * 0.5, d, col, false);
                let em = pal.px(role, d);
                r.text(gl, batch, t.label(), row.x + 46.0 * d, label_baseline(row.y, row.h, em), em, row.w - 58.0 * d, col, pal.weight(role));
                continue;
            }
            if on {
                let tone = crate::settings_draw::side_tone(pal, bg(st));
                batch.rect(row, Rgba::hex(crate::settings_draw::side_capsule(pal, tone)), row.h * 0.5);
            }
            draw_tab_icon(batch, *t, row.x + 23.0 * d, row.y + (row.h - 16.0 * d) * 0.5, d, Rgba::hex(pal.accent), true);
            let em = pal.px(Role::SideItem, d);
            r.text(gl, batch, t.label(), row.x + 46.0 * d, label_baseline(row.y, row.h, em), em, row.w - 58.0 * d, Rgba::hex(pal.text), pal.weight(Role::SideItem));
            continue;
        }
        if on {
            batch.rect(Rect::new(0.0, y0, w - d, item_h), Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
        }
        let col = if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.nav_idle) };
        draw_tab_icon(batch, *t, 30.0 * d, y0 + (item_h - 16.0 * d) * 0.5, d, col, false);
        r.text(gl, batch, t.label(), 30.0 * d + 24.0 * d, y0 + item_h * 0.5 + 5.0 * d, pal.px(if on { Role::SideItemOn } else { Role::SideItem }, d), w - 70.0 * d, col, pal.weight(if on { Role::SideItemOn } else { Role::SideItem }));
    }
    // What's installed, along the bottom.
    let extensions = st.sources.iter().filter(|s| !manga_core::addons::is_torrentio_source(s.id)).map(|s| s.pkg_name.as_str()).filter(|p| !p.is_empty()).collect::<std::collections::HashSet<_>>().len();
    let foot = panel.y + panel.h - 56.0 * d;
    if !modern {
        batch.rect(Rect::new(0.0, foot, w - d, d), Rgba::hex(pal.div), 0.0);
    }
    let note = match extensions {
        0 => "No extensions installed".to_string(),
        1 => "1 extension installed".to_string(),
        n => format!("{n} extensions installed"),
    };
    r.text(gl, batch, &note, panel.x + if modern { 28.0 } else { 20.0 } * d, foot + 32.0 * d, pal.px(Role::Meta, d), w - 40.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
}

/// Modern's rail on an unfolded phone: Apple's upright tab bar. One capsule (glass with Frosted
/// glass on, the plain card without), filled icons and no words, the chosen tab's icon in the
/// accent colour inside a capsule of its own that travels down the bar from tab to tab.
fn draw_glass_rail(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let _ = (gl, r);
    let pal = palette(st);
    let d = st.density;
    let rail_w = st.side_frame().max(st.nav_rail_width());
    let panel = st.rail_panel_rect();
    // The strip round the bar is the page's own colour (a page beside the rail is shifted
    // right and this strip would otherwise show what is behind it).
    // It runs to the next whole pixel: the page starts at a fraction of one on most screens and
    // the two edges would leave a hairline of the screen's clear colour between them.
    batch.rect(Rect::new(0.0, 0.0, rail_w.ceil(), st.height), Rgba::hex(bg(st)), 0.0);
    let radius = panel.w * 0.5;
    if glass_on(st) {
        // Sized by its narrow side, and on a pale page fainter again: a straight edge as long as the
        // screen shows a shadow far more than a small control's rounded one does.
        let strength = if glass::is_dark(pal) { 1.0 } else { 0.4 };
        glass::shadow_sized(batch, pal, d, panel, radius, strength, panel.w / d);
        // Nothing scrolls under the rail (pages start beside it), so it has nothing to blur or
        // bend: the glass colour itself, flat, with the panel's thin line, as the bottom bar looks
        // over a plain page. (Real glass here saw the empty screen behind the strip and came out
        // grey and shaded on a light page.)
        let dark = glass::is_dark(pal);
        batch.glass_flat(panel, radius, Rgba::hex(pal.glass).0, dark, d, glass::live());
        batch.outline(panel, if dark { Rgba::hex(0xFFFFFF).with_alpha(0.16) } else { Rgba::hex(0x000000).with_alpha(0.06) }, radius, d);
    } else {
        batch.rect(panel, Rgba::hex(pal.card), radius);
    }
    // The chosen tab's own capsule: a shade darker than the bar (a clear one in dark, a faint one
    // in light, as in Apple's drawing), stretched a little while it travels.
    let place = st.tab_mark_place();
    let item_h = st.rail_tab_rect(0).h;
    let mut mark = st.rail_mark_rect(place);
    let stretch = st.tab_mark_stretch_dp(item_h / d) * d;
    mark.y -= stretch * 0.5;
    mark.h += stretch;
    glass::draw_rail_mark(batch, pal, d, mark, panel, st.tab_mark_travelling());
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let tab = st.rail_tab_rect(i);
        let near = (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0);
        let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
        let mix = |a: f32, b: f32| a + (b - a) * near;
        let col = if *t == active && near > 0.999 { chosen } else { Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0]) };
        draw_tab_icon_filled(batch, *t, tab.x + tab.w * 0.5, tab.y + tab.h * 0.5, d, RAIL_ICON_DP, col);
    }
}

/// How wide the phone's bottom bar draws its filled icons.
pub(crate) const BAR_ICON_FILLED_DP: f32 = 26.0;

/// How wide the rail's filled icons are drawn: a round one is about 23 dp across, like Apple's.
const RAIL_ICON_DP: f32 = 27.0;

fn draw_nav_rail(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    if st.rail_glass() {
        return draw_glass_rail(gl, r, batch, st, active);
    }
    let pal = palette(st);
    let d = st.density;
    let rail_w = st.nav_rail_width();
    batch.rect(Rect::new(0.0, 0.0, rail_w, st.height), Rgba::hex(pal.bar), 0.0);
    batch.rect(Rect::new(rail_w - d, 0.0, d, st.height), Rgba::hex(pal.div), 0.0);

    let (start_y, item_h) = st.nav_rail_layout();
    let cx = rail_w * 0.5;
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let y0 = start_y + i as f32 * item_h;
        let is_act = *t == active;
        if is_act {
            // Authentic Dark Holo left accent bar + soft pill around icon
            batch.rect(Rect::new(0.0, y0 + 10.0 * d, 3.0 * d, item_h - 20.0 * d), Rgba::hex(pal.accent), 0.0);
            batch.rect(
                Rect::new(cx - 26.0 * d, y0 + 11.0 * d, 52.0 * d, 28.0 * d),
                Rgba::hex(pal.accent).with_alpha(0.16),
                14.0 * d,
            );
        }
        let col = if is_act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
        draw_tab_icon(batch, *t, cx, y0 + 16.0 * d, d, col, pal.round);
        let lbl = t.label();
        let tw = r.measure(lbl, pal.px(Role::NavLabel, d), rail_w - 8.0 * d, pal.weight(Role::NavLabel));
        r.text(gl, batch, lbl, (rail_w - tw) * 0.5, y0 + 55.0 * d, pal.px(Role::NavLabel, d), rail_w - 8.0 * d, col, pal.weight(Role::NavLabel));
    }
}

fn draw_bottom_tabs(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    if st.floating_bar() {
        draw_floating_bar(gl, r, batch, st, active);
        return;
    }
    let top = st.bottom_bar_top();
    let h = st.height - top;
    batch.rect(Rect::new(0.0, top, st.width, h), Rgba::hex(pal.bar), 0.0);
    batch.rect(Rect::new(0.0, top, st.width, 1.0 * d), Rgba::hex(pal.div), 0.0);

    let tab_w = st.width / MainTab::ALL.len() as f32;
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let x0 = i as f32 * tab_w;
        let cx = x0 + tab_w * 0.5;
        let is_act = *t == active;
        if is_act {
            // Flat: a 2 dp accent line across the top of the active tab, no bubble.
            batch.rect(Rect::new(x0, top, tab_w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
        }
        let col = if is_act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
        draw_tab_icon(batch, *t, cx, top + 12.0 * d, d, col, pal.round);
        let lbl = t.label();
        let tw = r.measure(lbl, pal.px(Role::NavLabel, d), tab_w - 4.0 * d, pal.weight(Role::NavLabel));
        r.text(gl, batch, lbl, x0 + (tab_w - tw) * 0.5, top + 47.0 * d, pal.px(Role::NavLabel, d), tab_w - 4.0 * d, col, pal.weight(Role::NavLabel));
    }
}

/// Modern, phone: a glass bar floating over the page (radius 32, a hairline edge, a soft
/// shadow). Five equal columns; each item fills its column, 52 high, and the chosen one is
/// tinted ([gp] holds the geometry, taps use the same columns).
fn draw_floating_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    if st.library_flow() && st.selecting_titles() {
        crate::library_draw::draw_tray(gl, r, batch, st);
        return;
    }
    if st.title_tray_on() {
        crate::title_draw::draw_title_tray(gl, r, batch, st);
        return;
    }
    let mn = st.bar_morph();
    if st.bar_is_mini() && mn >= 1.0 - 1e-4 {
        crate::library_draw::draw_mini_bar(gl, r, batch, st, active);
        return;
    }
    // The bar as it is this frame: whole, shrunk, or between (it eases with a spring), with the
    // selected mark sliding to the current tab as one piece.
    let bar = st.nav_bar_drawn_rect();
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    let n = MainTab::ALL.len();
    let parts = manga_core::motion::bar_parts(mn);
    let sel = st.tab_mark_place();
    let it0 = gp::bar_item(bar, 0, n, d);
    if parts.others > 0.0 || mn < 0.999 {
        let stretch = st.tab_mark_stretch_dp(it0.w / d) * d;
        let (mx, mw) = (it0.x + sel * it0.w - stretch * 0.5, it0.w + stretch);
        let pad = gp::BAR_PAD_DP * d;
        let m = mn.clamp(0.0, 1.0);
        let lerp = manga_core::motion::lerp;
        let mark = Rect::new(lerp(mx, bar.x + pad, m), lerp(it0.y, bar.y + pad, m), lerp(mw, bar.w - 2.0 * pad, m), lerp(it0.h, bar.h - 2.0 * pad, m));
        let a = 1.0 - manga_core::motion::sstep(0.5, 1.0, mn);
        if a > 0.003 {
            glass::draw_tab_mark(batch, pal, d, mark, bar, a, st.tab_mark_travelling());
        }
    }
    let em = pal.px(Role::NavLabel, d);
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let item = gp::bar_item(bar, i, n, d);
        let is_active = *t == active;
        let near = (1.0 - (sel - i as f32).abs()).clamp(0.0, 1.0);
        let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
        let mix = |a: f32, b: f32| a + (b - a) * near;
        let col = Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0]);
        let alpha = if is_active { 1.0 } else { parts.others };
        let (icy, wtop) = gp::bar_item_content(item, d);
        let (fx, fy) = (item.x + item.w * 0.5, icy - 8.0 * d);
        let (tx, ty) = (bar.x + manga_core::ui::mini_icon_cx(d), bar.y + bar.h * 0.5 - 8.0 * d);
        let m = mn.clamp(0.0, 1.0);
        let (cx, cy) = if is_active { (manga_core::motion::lerp(fx, tx, m), manga_core::motion::lerp(fy, ty, m)) } else { (fx, fy) };
        if alpha > 0.003 {
            draw_tab_icon_filled(batch, *t, cx, cy + 8.0 * d, d, BAR_ICON_FILLED_DP, col.with_alpha(alpha));
        }
        if parts.labels > 0.003 {
            let room = (item.w - 4.0 * d).max(8.0);
            let label = t.label();
            let tw = r.measure(label, em, room, pal.weight(Role::NavLabel));
            r.text(gl, batch, label, item.x + item.w * 0.5 - tw * 0.5, label_baseline(wtop, gp::BAR_WORD_H_DP * d, em), em, room, col.with_alpha(parts.labels), pal.weight(Role::NavLabel));
        }
    }
    if parts.word > 0.003 {
        // The shrunk bar's own word arrives last.
        let em = pal.px(crate::library_draw::MINI_ROLE, d);
        let col = glass::glass_ink(pal, true).with_alpha(parts.word);
        r.text(gl, batch, active.label(), bar.x + manga_core::ui::mini_word_x(d), label_baseline(bar.y, bar.h, em), em, bar.w, col, pal.weight(crate::library_draw::MINI_ROLE));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wrapped_text(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    text: &str,
    x: f32,
    y_first_baseline: f32,
    em_px: f32,
    line_h: f32,
    max_w: f32,
    max_lines: usize,
    color: Rgba,
    weight: Weight,
) -> usize {
    let lines = wrap_lines(r, text, em_px, max_w, max_lines, weight);
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line, x, y_first_baseline + i as f32 * line_h, em_px, max_w, color, weight);
    }
    lines.len()
}

/// Splits text into at most `max_lines` lines that fit `max_w`; the last line keeps the rest.
pub(crate) fn wrap_lines(r: &mut Renderer, text: &str, em_px: f32, max_w: f32, max_lines: usize, weight: Weight) -> Vec<String> {
    if text.is_empty() || max_lines == 0 || max_w <= 4.0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut cur = String::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if r.measure(&candidate, em_px, max_w * 4.0, weight) <= max_w || cur.is_empty() {
            cur = candidate;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                cur = String::new();
                break;
            }
            cur = word.to_string();
        }
        if lines.len() + 1 == max_lines && words.peek().is_some() {
            while let Some(rem) = words.next() {
                cur.push(' ');
                cur.push_str(rem);
            }
            break;
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

/// The library's pinned category row, in the header's second strip.
pub(crate) fn draw_category_strip(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    // The phone Library's chips scroll with the page: their band is wherever the page has them.
    let flow = st.library_flow();
    let hb = st.flow_strip_top().unwrap_or_else(|| st.header_bottom());
    let cx = st.content_left();
    let full_w = st.content_width();
    // The chips have the row less the Continue card (and its gaps) at the right.
    let cw = full_w - st.continue_reserve();
    let cat_h = st.cat_strip_h();
    // Classic's underline tabs (capitals, a line under the chosen one), on the phone's old strip
    // or, in a computer's window, in the row where Modern's chips sit.
    let underline = st.shown_look() == Look::Classic;
    let classic = underline && !pal.round;
    if classic {
        batch.rect(Rect::new(cx, hb, full_w, cat_h), Rgba::hex(bar_fill(st, pal)), 0.0);
        batch.rect(Rect::new(cx, hb + cat_h - d, full_w, d), Rgba::hex(pal.div), 0.0);
    } else if !flow {
        batch.rect(Rect::new(cx, hb, full_w, cat_h), Rgba::hex(bg(st)), 0.0);
    }
    if !st.has_category_tabs() {
        // No chips, only the Continue card at the right of the row.
        st.cat_total_w = 0.0;
        st.cat_scroll = 0.0;
        draw_continue_row(gl, r, batch, st, 0.0, 0.0);
        return;
    }
    // The chips: All, Default and the categories, then Private once a password exists.
    let n_tabs = st.chip_count();
    let private_at = (0..n_tabs).find(|&i| st.chip_kind(i) == Some(manga_core::ui::LibChip::Private));
    let strip = st.category_strip();
    let chip_glass = st.settings.frosted_glass;
    // The chips sit in the middle of the row under the header (the row is the Continue card's
    // height when the card is on it).
    let chip_y = if flow { hb + (cat_h - gp::SEG_H_DP * d) * 0.5 } else { hb + st.strip_top_pad() + (st.strip_row_h() - gp::SEG_H_DP * d) * 0.5 };
    let chip_y = if classic { hb + (cat_h - gp::SEG_H_DP * d) * 0.5 } else { chip_y };
    let arrow_w = 36.0 * d;
    let (pad, gap, margin, em) = if classic { (28.0 * d, 0.0, 0.0, pal.px(Role::TabLabel, d)) } else if underline { (28.0 * d, 0.0, 16.0 * d, pal.px(Role::TabLabel, d)) } else { (28.0 * d, 8.0 * d, 16.0 * d, pal.px(Role::Chip, d)) };
    let mut label = String::new();
    // The Private chip carries a small padlock before its word.
    let (lock_w, lock_gap) = if classic { (14.0 * d, 5.0 * d) } else { (16.0 * d, 6.0 * d) };
    let lead = |i: usize| if Some(i) == private_at { lock_w + lock_gap } else { 0.0 };
    let upper = |dst: &mut String, src: &str| {
        dst.clear();
        if underline {
            dst.extend(src.chars().flat_map(char::to_uppercase));
        } else {
            dst.push_str(src);
        }
    };
    // Each label's width is measured once, and again only when the names, the
    // width, the density or the look change.
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for i in 0..n_tabs {
            st.chip_name(i).hash(&mut h);
        }
        (cw.to_bits(), d.to_bits(), underline, classic).hash(&mut h);
        h.finish()
    };
    if st.cat_label_widths.0 != key || st.cat_label_widths.1.len() != n_tabs {
        let mut widths = Vec::with_capacity(n_tabs);
        for i in 0..n_tabs {
            upper(&mut label, st.chip_name(i).unwrap_or(""));
            widths.push(r.measure(&label, em, cw, pal.weight(if underline { Role::TabLabel } else { Role::Chip })) + lead(i));
        }
        st.cat_label_widths = (key, widths);
    }
    let widths = std::mem::take(&mut st.cat_label_widths.1);
    // Classic tabs are as wide as their words; arrows only when they don't all fit.
    let total: f32 = widths.iter().map(|w| w + pad).sum::<f32>() + gap * (n_tabs - 1) as f32 + margin * 2.0;
    // Modern has no arrows: the chips slide sideways under a finger (or the wheel).
    let overflow = total > cw + 0.5 && !pal.round;
    if pal.round {
        st.cat_total_w = total;
        st.cat_scroll = st.cat_scroll.clamp(0.0, (total - cw).max(0.0));
    } else {
        st.cat_total_w = 0.0;
        st.cat_scroll = 0.0;
    }
    let mut first = if pal.round { 0 } else { st.cat_first.min(n_tabs - 1) };
    if overflow {
        // Never scroll past the point where the last tab is fully shown.
        let avail = cw - 2.0 * arrow_w;
        let mut used = 0.0;
        let mut max_first = n_tabs - 1;
        for ti in (0..n_tabs).rev() {
            used += widths[ti] + pad + if ti < n_tabs - 1 { gap } else { 0.0 };
            if used > avail + 0.5 && ti < n_tabs - 1 {
                break;
            }
            max_first = ti;
        }
        first = first.min(max_first);
    } else {
        first = 0;
    }
    st.cat_first = first;
    let mut hits = std::mem::take(&mut st.cat_tab_hits);
    hits.clear();
    hits.resize(n_tabs, Rect::new(0.0, 0.0, 0.0, 0.0));
    st.cat_strip_overflow = overflow;
    if underline && pal.round {
        // The line the tabs stand on, along the row's foot between the page's margins.
        batch.rect(Rect::new(cx + 16.0 * d, chip_y + gp::SEG_H_DP * d - d, (cw - 32.0 * d).max(1.0), d), Rgba::hex(pal.div), 0.0);
    }
    {
        // Classic: capitals, each tab as wide as its word, with a 2 dp accent
        // line under the active one. Modern: pill chips, 8 dp apart.
        let limit = if pal.round { strip.right } else if overflow { strip.right - arrow_w } else { strip.right - margin };
        let mut x = if pal.round { cx + margin - st.cat_scroll } else if overflow { cx + arrow_w } else { cx + margin };
        let mut spans = std::mem::take(&mut st.cat_chip_spans);
        spans.clear();
        for ti in first..n_tabs {
            upper(&mut label, st.chip_name(ti).unwrap_or(""));
            let lw = if pal.round { widths[ti] } else { widths[ti].min((limit - x).max(8.0)) };
            let w = lw + pad;
            if pal.round {
                // Where the chip is with the strip at rest, for scrolling it into view.
                spans.push((x + st.cat_scroll - cx, w));
                if x + w < cx || x > limit {
                    // Wholly off to one side: not drawn, but its place is kept.
                    x += w + gap;
                    continue;
                }
            } else if ti > first && x + w > limit + 0.5 {
                break;
            }
            let act = st.chip_chosen(ti);
            let lock = (Some(ti) == private_at).then_some(st.private_unlocked);
            if classic {
                if act {
                    batch.rect(Rect::new(x, hb + cat_h - 2.0 * d, w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
                }
                let col = if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
                let mut tx = x + 14.0 * d;
                if let Some(open) = lock {
                    // A small padlock before the word, in the tab's own colour.
                    glass::draw_line_icon(batch, if open { LineIcon::LockOpen } else { LineIcon::Lock }, tx + lock_w * 0.5, hb + cat_h * 0.5 - 1.0 * d, lock_w, col);
                    tx += lock_w + lock_gap;
                }
                r.text(gl, batch, &label, tx, hb + 24.0 * d, em, (limit - tx).max(8.0), col, pal.weight(Role::TabLabel));
            } else if underline {
                // A computer's window: the same box the chip has, the tab's words in it and the
                // line under them along the foot of the box.
                let tab = Rect::new(x, chip_y, w, gp::SEG_H_DP * d);
                if act {
                    batch.rect(Rect::new(tab.x, tab.y + tab.h - 2.0 * d, tab.w, 2.0 * d), Rgba::hex(pal.accent), 0.0);
                }
                let col = if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) };
                let mut tx = x + 14.0 * d;
                if let Some(open) = lock {
                    glass::draw_line_icon(batch, if open { LineIcon::LockOpen } else { LineIcon::Lock }, tx + lock_w * 0.5, tab.y + tab.h * 0.5 - 1.0 * d, lock_w, col);
                    tx += lock_w + lock_gap;
                }
                r.text(gl, batch, &label, tx, label_baseline(tab.y, tab.h, em), em, (x + w - tx).max(8.0), col, pal.weight(Role::TabLabel));
            } else {
                // 36 high, grey on its track fill or tinted when chosen.
                let chip = Rect::new(x, chip_y, w, gp::SEG_H_DP * d);
                match lock {
                    Some(open) => glass::draw_row_chip_lock(gl, r, batch, pal, d, chip, &label, act, chip_glass, open),
                    None => glass::draw_row_chip(gl, r, batch, pal, d, chip, &label, act, chip_glass),
                }
            }
            hits[ti] = Rect::new(x, hb, w, cat_h);
            x += w + gap;
        }
        st.cat_chip_spans = spans;
        if pal.round {
            // The chosen chip is brought fully into view when the choice changes.
            let chosen = st.chosen_chip_index();
            let marker = if st.private_chip { Some(i64::MIN) } else { st.active_category };
            if st.cat_revealed != Some(marker) {
                st.cat_revealed = Some(marker);
                if let Some((l, w)) = st.cat_chip_spans.get(chosen).copied() {
                    st.cat_scroll = manga_core::ui::ui_parts::reveal_scroll(st.cat_scroll, cw, l, l + w, 16.0 * d, (total - cw).max(0.0));
                }
            }
        }
    }
    if pal.round && st.cat_scroll < (total - cw).max(0.0) - 0.5 {
        // More chips lie off to the right: the row fades out over its last 40 dp.
        glass::draw_chip_fade(batch, d, cx + cw, chip_y, gp::SEG_H_DP * d, bg(st));
    }
    if overflow {
        // ‹ and › scroll the tabs; dimmed at either end.
        let mid = hb + cat_h / 2.0;
        let at_start = first == 0;
        let at_end = hits.last().is_some_and(|h| h.w > 0.0);
        let right_x = strip.right - arrow_w / 2.0;
        for (ax, dir, dim) in [(cx + arrow_w / 2.0, -1.0f32, at_start), (right_x, 1.0, at_end)] {
            let col = Rgba::hex(if dim { pal.div } else { pal.accent });
            if pal.round {
                // Modern: a round icon button like the ones in the header, not bare marks.
                batch.circle(ax, mid, 14.0 * d, Rgba::hex(pal.raised));
            }
            let (w, h) = if pal.round { (4.0 * d, 6.0 * d) } else { (5.0 * d, 8.0 * d) };
            batch.stroke(ax - dir * w / 2.0, mid - h, ax + dir * w / 2.0, mid, 2.0 * d, col);
            batch.stroke(ax + dir * w / 2.0, mid, ax - dir * w / 2.0, mid + h, 2.0 * d, col);
        }
    }
    st.cat_label_widths.1 = widths;
    st.cat_tab_hits = hits;
    if st.continue_on_strip() {
        // Chips that slide under the card's side are hidden by the page colour.
        if let Some(card) = st.continue_card() {
            let gap = manga_core::ui::ui_parts::MARGIN_DP * d;
            batch.rect(Rect::new(card.x - gap, hb, full_w - (card.x - gap - cx), cat_h), Rgba::hex(bg(st)), 0.0);
        }
        draw_continue_row(gl, r, batch, st, 0.0, 0.0);
    }
}

// --- Main 5 Mihon Tabs ---

fn draw_main_content(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    tab: MainTab,
) {
    let pal = palette(st);
    let d = st.density;
    // Where the page starts at its top: on the glass phone's tab pages, under the control that
    // scrolls with the page. Rows go up under the scrolled header (it washes them), so they
    // are drawn to the top of the screen.
    let hb = st.page_top();
    let cull = if st.rows_under_header() { 0.0 } else { hb };
    let view_h = (st.bottom_bar_top() - hb).max(1.0);
    let cx = st.content_left();
    let cw = st.content_width();

    if tab == MainTab::Library && st.library_flow() {
        crate::library_draw::draw_flow(gl, r, batch, st);
        return;
    }
    if st.top_scrolls() && !st.top_pinned() && st.media_switch_rect().y + st.media_switch_rect().h > 0.0 {
        draw_media_switch(gl, r, batch, st);
    }
    // The glass pages: rows and cards as the boards have them.
    if st.glass_page() {
        match tab {
            MainTab::Updates => return crate::pages_draw::draw_updates(gl, r, batch, st),
            MainTab::History => return crate::pages_draw::draw_history(gl, r, batch, st),
            _ => {}
        }
    }
    match tab {
        MainTab::Library => {
            let mut content_top = hb;
            let mut content_h = view_h;
            let show_cats = st.library_strip();
            if show_cats {
                content_top += st.cat_strip_h();
                content_h = (view_h - st.cat_strip_h()).max(1.0);
            }
            let items = st.visible_library_shared();
            let total = st.lib_titles().len();
            let area = if st.private_view() { "Private Library" } else { "Library" };
            let show_banner = st.has_library_banner() && total > 0;
            let banner_y = content_top;
            if show_banner {
                content_top += 32.0 * d;
                content_h = (content_h - 32.0 * d).max(1.0);
            }
            let continue_top = content_top;
            if st.shows_continue_row() {
                let grid_top = st.library_grid_top();
                content_h = (content_h - (grid_top - content_top)).max(1.0);
                content_top = grid_top;
            }

            if total == 0 {
                st.max_scroll = 0.0;
                crate::library_draw::draw_empty(gl, r, batch, st, pal);
            } else if items.is_empty() {
                st.max_scroll = 0.0;
                draw_filtered_empty_state(gl, r, batch, pal, cx, cw, content_top, content_h, d, total, area);
            } else if st.settings.library_display == LibraryDisplay::List {
                draw_manga_list(gl, r, batch, st, &items, content_top, content_h);
            } else {
                let comfortable = st.settings.library_display == LibraryDisplay::ComfortableGrid;
                draw_manga_grid(gl, r, batch, st, &items, content_top, content_h, false, comfortable);
            }

            if st.shows_continue_row() && !pal.round {
                draw_continue_row(gl, r, batch, st, continue_top, content_top);
            }

            if show_banner {
                draw_library_filter_banner(gl, r, batch, st, cx, cw, banner_y, items.len(), total);
            }

            // Draw pinned Category tabs strip on top of scrolled grid. Under the glass header
            // it is drawn after the glass instead (see draw_app).
            if show_cats {
                draw_category_strip(gl, r, batch, st);
            }
        }
        MainTab::Updates => {
            let banner_h = st.updates_banner_h();
            let list_top = hb + banner_h;
            let cells = st.updates_cells(0.0);
            let content_h = cells.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
            st.max_scroll = (content_h + 16.0 * d - (view_h - banner_h)).max(0.0);
            if st.shows_update_errors_strip() {
                // "N failed to update · see why", opening the update errors page.
                batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(pal.red).with_alpha(0.16), 0.0);
                let lbl = if st.update_errors_has_reasons() { format!("{} · see why", st.update_errors_line()) } else { st.update_errors_line() };
                r.text(gl, batch, &lbl, cx + 16.0 * d, hb + 27.0 * d, pal.px(Role::SectionLabel, d), cw - 48.0 * d, Rgba::hex(pal.text), pal.weight(Role::SectionLabel));
            } else if banner_h > 0.0 && st.lib_sync.is_none() {
                // The strip's place is always there: at rest it says when the last check ran.
                batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(bar_fill(st, pal)), 0.0);
                let (em, w) = (pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
                let note = st.updates_note();
                r.text(gl, batch, note, cx + 16.0 * d, hb + 27.0 * d, em, cw - 32.0 * d, Rgba::hex(pal.sub), w);
            }
            if let Some(p) = st.updates_empty_page() {
                crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                return;
            }
            let updates = st.updates.clone();
            let modern = pal.round;
            if modern {
                let shift = list_top - st.scroll_y;
                let rows = cells.iter().map(|c| (shift + c.y, c.h, matches!(c.row, UpdatesRow::Item(_))));
                draw_row_cards(batch, pal, d, cx, cw, (list_top, st.content_bottom()), rows);
            }
            let mut prev_item = false;
            for cell in cells {
                let (ry, rh, row) = (cell.y, cell.h, cell.row.clone());
                let (cx, cw) = (cell.x, cell.w);
                let y = list_top + ry - st.scroll_y;
                let after_item = prev_item;
                prev_item = matches!(row, UpdatesRow::Item(_));
                if y + rh < list_top || y > st.content_bottom() {
                    continue;
                }
                match row {
                    // Only the glass page has these; it is drawn by pages_draw.
                    UpdatesRow::Note | UpdatesRow::Errors => {}
                    UpdatesRow::Header(label) => {
                        draw_section_label(gl, r, batch, pal, d, &label, cx + 16.0 * d, y + 25.0 * d, cw - 32.0 * d);
                        if !modern {
                            batch.rect(Rect::new(cx + 16.0 * d, y + rh - 2.0 * d, cw - 32.0 * d, d), Rgba::hex(pal.accent).with_alpha(0.35), 0.0);
                        }
                    }
                    UpdatesRow::Item(i) => {
                        let u = &updates[i];
                        let row_h = rh;
                        if modern {
                            if after_item {
                                draw_row_divider(batch, pal, d, cx, cw, 56.0, y);
                            }
                        } else {
                            batch.rect(Rect::new(cx, y, cw, row_h - d), Rgba::hex(pal.card), 0.0);
                        }
                        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
                        let thumb_r = thumb_r(pal, d, thumb.w);
                        batch.rect(thumb, Rgba::hex(pal.placeholder), thumb_r);
        if pal.round {
            crate::parts::draw_book_mark(batch, pal, thumb);
        }
                        let key = format!("cov:{}:{}", u.source_id, u.manga_url);
                        if let Some(uv) = r.icon_uv(&key) {
                            batch.image(thumb, uv, thumb_r, 1.0);
                        } else {
                            st.request_cover_if_needed(u.source_id, &key, &u.thumbnail_url);
                        }
                        let unread = st.updates_group(i).iter().any(|&j| !updates[j].read);
                        let tc = if unread { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub) };
                        r.text(gl, batch, &u.manga_title, cx + 62.0 * d + sh, y + 28.0 * d, pal.px(Role::RowTitle, d), cw - 96.0 * d - 2.0 * sh, tc, pal.weight(Role::RowTitle));
                        let summary = st.updates_summary(i);
                        r.text(gl, batch, &summary, cx + 62.0 * d + sh, y + 50.0 * d, pal.px(Role::RowDesc, d), cw - 96.0 * d - 2.0 * sh, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                        if unread {
                            batch.rect(Rect::new(cx + cw - 24.0 * d - sh, y + 29.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(pal.accent), pill(pal, 8.0 * d));
                        }
                        // A card of several chapters: Read the oldest new one, or download them all.
                        for (b, kind) in st.updates_buttons(i) {
                            let (fill, fg) = match kind {
                                UpdButton::Read => (Rgba::hex(pal.main), Rgba::hex(pal.on_main)),
                                UpdButton::Download if pal.round => (Rgba::hex(pal.main), Rgba::hex(pal.text)),
                                UpdButton::Download => (Rgba::hex(pal.accent).with_alpha(0.16), Rgba::hex(pal.accent)),
                            };
                            let lbl = st.updates_button_label(i, kind);
                            if pal.round {
                                // Glass capsules with the light rim: Read is the main action (filled), Download is plain glass.
                                glass::draw_nested_body(batch, pal, d, b, (kind == UpdButton::Read).then_some(pal.main));
                            } else {
                                batch.rect(b, fill, pill(pal, b.h));
                            }
                            let lw = r.measure(&lbl, pal.px(Role::Button, d), b.w - 12.0 * d, pal.weight(Role::Button));
                            r.text(gl, batch, &lbl, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), b.w - 12.0 * d, fg, pal.weight(Role::Button));
                        }
                    }
                }
            }
            if let Some(sync) = st.lib_sync.clone() {
                // Pinned "Updating library" strip above the list.
                batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(bar_fill(st, pal)), 0.0);
                let lbl = format!("Updating library  {} / {}", sync.done, sync.total);
                r.text(gl, batch, &lbl, cx + 16.0 * d, hb + 22.0 * d, pal.px(Role::Button, d), cw * 0.5, Rgba::hex(pal.text), pal.weight(Role::Button));
                if !sync.last_title.is_empty() {
                    let tw = cw * 0.45;
                    let w = r.measure(&sync.last_title, pal.px(Role::RowDesc, d), tw, pal.weight(Role::RowDesc)).min(tw);
                    r.text(gl, batch, &sync.last_title, cx + cw - 16.0 * d - w, hb + 22.0 * d, pal.px(Role::RowDesc, d), tw, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
                let frac = sync.done as f32 / sync.total.max(1) as f32;
                draw_progress_bar(batch, pal, cx + 16.0 * d, hb + 34.0 * d, cw - 32.0 * d, 4.0 * d, frac);
            }
        }
        MainTab::History => {
            if let Some(p) = st.history_empty_page() {
                st.max_scroll = 0.0;
                crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                return;
            }
            let layout = st.history_layout();
            let side_end = st.history_pickup_layout().map_or(0.0, |p| p.bottom + st.scroll_y - hb);
            if let Some(&(ly, lh, _)) = layout.last() {
                st.max_scroll = ((ly + lh + st.scroll_y - hb).max(side_end) - view_h).max(0.0);
            }
            let rw = st.history_row_w();
            let hist = st.history.clone();
            let modern = pal.round;
            if modern {
                let rows = layout.iter().map(|(y, h, row)| (*y, *h, matches!(row, HistoryRow::Item(_))));
                draw_row_cards(batch, pal, d, cx, rw, (hb, st.content_bottom()), rows);
            }
            let mut prev_item = false;
            for (y, row_h, row) in layout {
                let after_item = prev_item;
                prev_item = matches!(row, HistoryRow::Item(_));
                if y + row_h < hb || y > st.content_bottom() {
                    continue;
                }
                let i = match row {
                    HistoryRow::Header(label) => {
                        draw_section_label(gl, r, batch, pal, d, &label, cx + 16.0 * d, y + 25.0 * d, rw - 32.0 * d);
                        continue;
                    }
                    HistoryRow::Item(i) => i,
                };
                let h = &hist[i];
                if modern {
                    if after_item {
                        draw_row_divider(batch, pal, d, cx, rw, 57.0, y);
                    }
                } else {
                    batch.rect(Rect::new(cx, y, rw, row_h - d), Rgba::hex(pal.card), 0.0);
                }
                let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                let thumb = Rect::new(cx + 14.0 * d + sh, y + 9.0 * d, 37.0 * d, 54.0 * d);
                let thumb_r = thumb_r(pal, d, thumb.w);
                batch.rect(thumb, Rgba::hex(pal.placeholder), thumb_r);
        if pal.round {
            crate::parts::draw_book_mark(batch, pal, thumb);
        }
                let key = format!("cov:{}:{}", h.source_id, h.manga_url);
                if let Some(uv) = r.icon_uv(&key) {
                    batch.image(thumb, uv, thumb_r, 1.0);
                } else {
                    st.request_cover_if_needed(h.source_id, &key, &h.thumbnail_url);
                }
                let time = st.history_time(i);
                let tw_time = r.measure(&time, pal.px(Role::RowDesc, d), 60.0 * d, pal.weight(Role::RowDesc));
                let text_w = (rw - 63.0 * d - 64.0 * d - tw_time - 12.0 * d - 2.0 * sh).max(60.0);
                r.text(gl, batch, &h.manga_title, cx + 63.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                let sub = if st.kind() == 1 { h.chapter_name.clone() } else { format!("{}{SEP}Page {}", h.chapter_name, h.last_page_read + 1) };
                r.text(gl, batch, &sub, cx + 63.0 * d + sh, y + 51.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(pal.accent), pal.weight(Role::RowDesc));
                if let Some(xr) = st.history_remove_rect(i) {
                    r.text(gl, batch, &time, xr.x - tw_time - 4.0 * d, y + 40.0 * d, pal.px(Role::RowDesc, d), 60.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                    if pal.round {
                        draw_clear_mark(batch, pal, d, xr.x + xr.w * 0.5, xr.y + xr.h * 0.5);
                    } else {
                        draw_close_icon(batch, xr.x + xr.w * 0.5, xr.y + xr.h * 0.5, d, Rgba::hex(pal.sub));
                    }
                }
            }
            let bottom = st.content_bottom();
            crate::pages_draw::draw_pickups(gl, r, batch, st, pal, d, hb, bottom);
        }
        MainTab::Browse => {
            // Sources only: no strip above the list (the Extensions page opens from the header).
            let content_top = hb;
            let sub_view_h = (st.bottom_bar_top() - content_top).max(1.0);

            match st.browse_subtab {
                BrowseSubTab::Sources => {
                    let mut y_off = 0.0f32;
                    if !st.source_query.trim().is_empty() {
                        let gy = content_top - st.scroll_y;
                        let gh = 48.0 * d;
                        if pal.round {
                            batch.rect(Rect::new(cx + 14.0 * d, gy + 4.0 * d, cw - 28.0 * d, gh - 8.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), (gh - 8.0 * d) * 0.5);
                        } else {
                            batch.rect(Rect::new(cx, gy, cw, gh - d), Rgba::hex(pal.accent).with_alpha(0.16), 0.0);
                        }
                        let glbl = format!("Global search for \"{}\"  >", st.source_query.trim());
                        r.text(gl, batch, &glbl, cx + 16.0 * d, gy + 30.0 * d, pal.px(Role::SectionLabel, d), cw - 32.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                        y_off += gh;
                    }
                    let visible = st.filtered_sources();
                    if visible.is_empty() {
                        st.max_scroll = 0.0;
                        if let Some(p) = st.browse_empty_page() {
                            crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                        }
                    } else {
                        let rows = st.source_cells();
                        let wide = st.source_columns().0 > 1;
                        let list_h = rows.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
                        st.max_scroll = (y_off + list_h + 16.0 * d - sub_view_h).max(0.0);
                        let top = st.sources_list_top();
                        let modern = pal.round;
                        if modern && !wide {
                            let it = rows.iter().map(|c| (top + c.y, c.h, matches!(c.row, SourceRow::Site(_))));
                            draw_row_cards(batch, pal, d, cx, cw, (cull, st.content_bottom()), it);
                        }
                        let mut prev_site = false;
                        for (i, cell) in rows.into_iter().enumerate() {
                            let (ry, rh, row) = (cell.y, cell.h, cell.row.clone());
                            // A tile's own frame: the sums below place a row in its column as
                            // they place it in the page.
                            let (cx, cw) = (cell.fx, cell.fw);
                            let y = top + ry;
                            let after_site = prev_site;
                            prev_site = matches!(row, SourceRow::Site(_));
                            if y + rh < cull || y > st.content_bottom() {
                                continue;
                            }
                            match row {
                                SourceRow::Header(title) => {
                                    if modern {
                                        // The same label as History's and Settings': on the card's text line.
                                        glass::draw_label(gl, r, batch, pal, d, cx, y, cw - 2.0 * gp::LABEL_X_DP * d, &title);
                                    } else {
                                        draw_section_label(gl, r, batch, pal, d, &title, cx + 16.0 * d, y + 21.0 * d, cw - 32.0 * d);
                                    }
                                }
                                SourceRow::AddMore => {
                                    let m = if modern { PAGE_INSET } else { 14.0 } * d;
                                    let b = Rect::new(cx + m, y + 8.0 * d, cw - 2.0 * m, rh - 16.0 * d);
                                    let lbl = if st.kind() == 1 { "Add more anime sites" } else { "Add more sources" };
                                    if modern {
                                        glass::draw_button(gl, r, batch, pal, d, b, lbl, ButtonKind::Tinted, false);
                                    } else {
                                        batch.outline(b, Rgba::hex(pal.accent).with_alpha(0.5), pill(pal, b.h), d);
                                        let lw = r.measure(lbl, pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
                                        r.text(gl, batch, lbl, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
                                    }
                                }
                                SourceRow::Site(ids) => {
                                    let main_id = st.site_main(&ids);
                                    let Some(src) = st.sources.iter().find(|s| s.id == main_id).cloned() else { continue };
                                    if modern {
                                        if wide {
                                            // A tile in a column is its own card.
                                            batch.rect(Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, rh), Rgba::hex(pal.card), pal.r_card * d);
                                        } else if after_site {
                                            draw_row_divider(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y);
                                        }
                                    } else {
                                        batch.rect(Rect::new(cx, y, cw, rh - d), Rgba::hex(pal.card), 0.0);
                                    }
                                    if modern {
                                        draw_modern_site_row(gl, r, batch, st, pal, d, i, &ids, main_id, &src, y);
                                        continue;
                                    }
                                    // First letter of the site in a square (Modern: a rounded one).
                                    let pill_col = if src.is_local { pal.green } else { pal.accent };
                                    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                                    let tile = if modern { 44.0 } else { 38.0 };
                                    let av = Rect::new(cx + 14.0 * d + sh, y + (rh - tile * d) * 0.5, tile * d, tile * d);
                                    batch.rect(av, Rgba::hex(pill_col).with_alpha(0.18), if modern { 12.0 * d } else { 0.0 });
                                    let letter: String = src.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
                                    let lw = r.measure(&letter, pal.px(Role::Heading, d), av.w, pal.weight(Role::Heading));
                                    r.text(gl, batch, &letter, av.x + (av.w - lw) * 0.5, av.y + av.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), av.w, Rgba::hex(pill_col), pal.weight(Role::Heading));

                                    let buttons = st.source_buttons(i);
                                    let right = buttons.iter().map(|(b, _)| b.x).fold(cx + cw - 10.0 * d - sh, f32::min);
                                    let text_w = right - (cx + 70.0 * d + sh) - 6.0 * d;
                                    r.text(gl, batch, &src.name, cx + 70.0 * d + sh, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                                    let mut mx = cx + 70.0 * d + sh;
                                    let chips = st.source_chips(i);
                                    let folded = chips.iter().any(|(_, _, id)| id.is_none());
                                    for (c, lang, id) in chips {
                                        let on = ids.len() > 1 && id == Some(main_id);
                                        batch.rect(c, Rgba::hex(pal.accent).with_alpha(if on { 0.32 } else { 0.14 }), pill(pal, c.h));
                                        let lw = r.measure(&lang, pal.px(Role::Badge, d), c.w, pal.weight(Role::Badge));
                                        r.text(gl, batch, &lang, c.x + (c.w - lw) * 0.5, c.y + 14.5 * d, pal.px(Role::Badge, d), c.w, Rgba::hex(pal.accent), pal.weight(Role::Badge));
                                        mx = c.x + c.w + 8.0 * d;
                                    }
                                    let meta = if modern {
                                        // Modern: the languages first, in words, then the address.
                                        st.site_second_line(&ids)
                                    } else if !src.base_url.is_empty() {
                                        src.base_url.trim_start_matches("https://").trim_start_matches("http://").to_string()
                                    } else if src.is_local {
                                        says(st, "Read comic files from a folder")
                                    } else {
                                        src.pkg_name.clone()
                                    };
                                    if !folded && right - mx > 40.0 * d {
                                        r.text(gl, batch, &meta, mx, y + 52.0 * d, pal.px(Role::Meta, d), right - mx - 6.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                                    }
                                    for (b, kind) in buttons {
                                        let (bx, by) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
                                        match kind {
                                            SourceButton::Latest if modern => {
                                                // The kit's plain glass button (a plain-colour one with Frosted glass off).
                                                crate::parts::draw_nested_button(gl, r, batch, pal, d, b, "Latest", ButtonKind::Tinted, false);
                                            }
                                            SourceButton::Latest => {
                                                batch.rect(b, Rgba::hex(pal.accent).with_alpha(0.14), pill(pal, b.h));
                                                let lw = r.measure("Latest", pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
                                                r.text(gl, batch, "Latest", bx - lw * 0.5, by + 5.0 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
                                            }
                                            SourceButton::Settings => draw_cog(batch, bx, by, d, Rgba::hex(pal.sub)),
                                            SourceButton::Pin => {
                                                let pinned = st.site_pinned(&ids);
                                                if modern {
                                                    // Filled while pinned; the outline is quiet grey.
                                                    let (icon, col) = if pinned { (LineIcon::PinFilled, glass::glass_ink(pal, false)) } else { (LineIcon::Pin, Rgba::hex(pal.sub)) };
                                                    glass::draw_line_icon(batch, icon, bx, by, 20.0 * d, col);
                                                } else {
                                                    let col = if pinned { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub).with_alpha(0.6) };
                                                    draw_pin(batch, bx, by, d, col);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                BrowseSubTab::Extensions => {
                    if let Some(p) = st.extensions_empty_page() {
                        st.max_scroll = 0.0;
                        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                    } else {
                        draw_extensions_body(gl, r, batch, st, content_top, sub_view_h);
                    }
                }
                BrowseSubTab::Migrate => {}
            }
        }
        MainTab::More => {
            // 1:1 Mihon More tab in clean Dark Holo style!
            let header_h = 92.0 * d;
            if !st.more_measured() {
                for info in st.more_infos().iter() {
                    crate::parts::measure_desc(r, st, pal, &info.desc, st.more_desc_width_in(info.row, info.fx, info.fw));
                }
            }
            let more = st.more_infos();
            let total_h = more.iter().map(|i| i.y + i.h).fold(0.0, f32::max).max(if more.is_empty() { header_h } else { 0.0 }) + 60.0 * d;
            st.max_scroll = (total_h - view_h).max(0.0);

            let y = hb - st.scroll_y;
            let modern = pal.round;
            let wide_more = st.more_columns().0 > 1;
            if modern {
                // The glass look: the app row, a card with an icon tile, the name and the count.
                crate::settings_draw::draw_more_app_row(gl, r, batch, st, pal);
            } else if !wide_more {
                // Clean centered emblem header
                let title = "Holo Manga";
                let tw = r.measure(title, pal.px(Role::Heading, d), cw, pal.weight(Role::Heading));
                r.text(gl, batch, title, cx + (cw - tw) * 0.5, y + 44.0 * d, pal.px(Role::Heading, d), cw, Rgba::hex(pal.accent), pal.weight(Role::Heading));
                let sub = st.library_summary_words();
                let sw = r.measure(&sub, pal.px(Role::RowDesc, d), cw - 32.0 * d, pal.weight(Role::RowDesc));
                r.text(gl, batch, &sub, cx + (cw - sw) * 0.5, y + 68.0 * d, pal.px(Role::RowDesc, d), cw - 32.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
            }
            if !modern && !wide_more {
                batch.rect(Rect::new(cx, y + header_h - d, cw, d), Rgba::hex(pal.div), 0.0);
            }
            let top = st.more_top();
            if st.new_look_note_shown() {
                let note = st.new_look_note_rect();
                batch.rect(note, Rgba::hex(pal.info_bg), if modern { pal.r_card * d } else { 0.0 });
                if !modern || pal.square {
                    batch.rect(Rect::new(note.x, note.y, 3.0 * d, note.h), Rgba::hex(pal.accent), 0.0);
                }
                let tw = note.w - 80.0 * d;
                r.text(gl, batch, "New: a modern look.", note.x + 16.0 * d, note.y + 25.0 * d, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, "Try it in Settings, Appearance.", note.x + 16.0 * d, note.y + 45.0 * d, pal.px(Role::RowDesc, d), tw, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                let close = st.new_look_note_close_rect();
                draw_close_icon(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, Rgba::hex(pal.sub));
            }

            let page_top = y;
            let wide = st.more_columns().0 > 1;
            if modern && !wide {
                // Each group of rows is one rounded card.
                let mut end = top;
                let rows = more.iter().flat_map(|i| {
                    let (ry, rh) = (i.y, i.h);
                    let gap = ry > end + 0.5;
                    end = ry + rh;
                    [gap.then_some((0.0, 0.0, false)), Some((page_top + ry, rh, true))]
                });
                draw_row_cards_at(batch, pal, d, cx, cw, (hb, st.content_bottom()), rows.flatten(), PAGE_INSET, 0.0);
            } else if modern {
                // Wide: the groups are cards side by side; a group is a run of rows in one column.
                let mut run: Option<(f32, f32, f32, f32)> = None;
                let flush = |batch: &mut Batch, run: Option<(f32, f32, f32, f32)>| {
                    if let Some((fx, fw, a, b)) = run {
                        if page_top + b >= hb && page_top + a <= st.content_bottom() {
                            batch.rect(Rect::new(fx + PAGE_INSET * d, page_top + a, fw - 2.0 * PAGE_INSET * d, b - a), Rgba::hex(pal.card), pal.r_card * d);
                        }
                    }
                };
                for i in more.iter() {
                    run = match run {
                        Some((fx, fw, a, b)) if fx == i.fx && (i.y - b).abs() < 0.5 => Some((fx, fw, a, i.y + i.h)),
                        other => {
                            flush(batch, other);
                            Some((i.fx, i.fw, i.y, i.y + i.h))
                        }
                    };
                }
                flush(batch, run);
            }
            let (mut prev_end, mut prev_fx) = (top, 0.0_f32);
            for info in more.iter() {
                let (ry, rh, row) = (info.y, info.h, info.row);
                // A new group: the row does not carry on from the one before it in its column.
                let new_group = if wide { (ry - prev_end).abs() > 0.5 || info.fx != prev_fx } else { ry > prev_end + 0.5 };
                let (cx, cw) = (info.fx, info.fw);
                if new_group && !modern && !wide {
                    // A new group: a line in the gap.
                    batch.rect(Rect::new(cx, page_top + prev_end + 5.0 * d, cw, d), Rgba::hex(pal.div), 0.0);
                }
                prev_end = ry + rh;
                prev_fx = info.fx;
                let y = page_top + ry;
                if modern && !new_group && ry > top + 0.5 {
                    let card = Rect::new(cx + PAGE_INSET * d, y, cw - 2.0 * PAGE_INSET * d, rh);
                    // From the row's words (after its icon), not from the card's edge.
                    crate::settings_draw::rule_from(batch, pal, d, card, y, st.more_row_grid(info).text_x);
                }
                let (title, sub, lines, split) = (info.title, info.desc.as_str(), info.lines, info.split);
                let toggle = match row {
                    MoreRow::DownloadedOnly => Some(st.settings.downloaded_only),
                    MoreRow::Incognito => Some(st.settings.incognito_mode),
                    _ => None,
                };
                let icon = match row {
                    MoreRow::DownloadedOnly | MoreRow::Downloads => MenuIcon::Download,
                    MoreRow::Addons => MenuIcon::Storage,
                    MoreRow::Incognito => MenuIcon::Incognito,
                    MoreRow::PrivateLibrary => MenuIcon::Lock,
                    MoreRow::Categories => MenuIcon::Categories,
                    MoreRow::Translations => MenuIcon::Translate,
                    MoreRow::Settings => MenuIcon::Settings,
                    MoreRow::About => MenuIcon::About,
                };
                // The glass look draws the board's outline icons; Downloaded only has its own.
                let line = match row {
                    MoreRow::DownloadedOnly => LineIcon::PhoneDown,
                    MoreRow::Incognito => LineIcon::EyeOff,
                    MoreRow::PrivateLibrary => LineIcon::Lock,
                    MoreRow::Categories => LineIcon::Tag,
                    MoreRow::Downloads => LineIcon::Down,
                    MoreRow::Addons => LineIcon::Puzzle,
                    MoreRow::Translations => LineIcon::Translate,
                    MoreRow::Settings => LineIcon::Gear,
                    MoreRow::About => LineIcon::Info,
                };
                let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                let grid = modern.then(|| {
                    let g = st.more_row_grid(info);
                    gp::RowGrid { lead: g.lead.map(|l| shifted(l, page_top)), end: g.end.map(|e| shifted(e, page_top)), ..g }
                });
                draw_more_row(gl, r, batch, pal, cx + sh, cw - 2.0 * sh, y, rh, d, (icon, line), title, sub, (lines, split), toggle, grid);
            }
        }
    }
}

fn draw_library_filter_banner(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    x0: f32,
    w: f32,
    y: f32,
    shown: usize,
    total: usize,
) {
    let pal = palette(st);
    let d = st.density;
    let bh = 32.0 * d;
    if pal.round {
        batch.rect(Rect::new(x0 + 10.0 * d, y + 2.0 * d, w - 20.0 * d, bh - 4.0 * d), Rgba::hex(pal.info_bg), (bh - 4.0 * d) * 0.5);
    } else {
        batch.rect(Rect::new(x0, y, w, bh), Rgba::hex(pal.info_bg), 0.0);
        batch.rect(Rect::new(x0, y + bh - d, w, d), Rgba::hex(pal.accent).with_alpha(0.55), 0.0);
    }
    let mode = if st.settings.downloaded_only { "Downloaded only" } else { "Filters active" };
    let msg = format!("{mode} · Showing {shown} of {total}");
    r.text(gl, batch, &msg, x0 + 12.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), w - 104.0 * d, Rgba::hex(pal.text), pal.weight(Role::Chip));
    let bw = 78.0 * d;
    let bx = x0 + w - bw - 10.0 * d;
    batch.rect(Rect::new(bx, y + 5.0 * d, bw, 22.0 * d), Rgba::hex(pal.accent).with_alpha(0.22), pill(pal, 22.0 * d));
    let lbl = "Show all";
    let lw = r.measure(lbl, pal.px(Role::Chip, d), bw, pal.weight(Role::Chip));
    r.text(gl, batch, lbl, bx + (bw - lw) * 0.5, y + 20.0 * d, pal.px(Role::Chip, d), bw, Rgba::hex(pal.accent), pal.weight(Role::Chip));
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_filtered_empty_state(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    x0: f32,
    w: f32,
    top: f32,
    view_h: f32,
    d: f32,
    total: usize,
    area: &str,
) {
    let cy = top + view_h * 0.42;
    let msg = format!("No matching manga in {area}");
    let sub = format!("{total} manga hidden by active search or filters");
    let mw = r.measure(&msg, pal.px(Role::Heading, d), w - 24.0 * d, pal.weight(Role::Heading));
    let sw = r.measure(&sub, pal.px(Role::RowDesc, d), w - 32.0 * d, pal.weight(Role::RowDesc));
    r.text(gl, batch, &msg, x0 + (w - mw) * 0.5, cy, pal.px(Role::Heading, d), w - 24.0 * d, Rgba::hex(pal.text), pal.weight(Role::Heading));
    r.text(gl, batch, &sub, x0 + (w - sw) * 0.5, cy + 22.0 * d, pal.px(Role::RowDesc, d), w - 32.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    let bw = 148.0 * d;
    let bx = x0 + (w - bw) * 0.5;
    let by = cy + 44.0 * d;
    batch.rect(Rect::new(bx, by, bw, 40.0 * d), Rgba::hex(pal.accent).with_alpha(0.20), pill(pal, 40.0 * d));
    batch.outline(Rect::new(bx, by, bw, 40.0 * d), Rgba::hex(pal.accent), pill(pal, 40.0 * d), 1.4 * d);
    let lbl = "Show all";
    let lw = r.measure(lbl, pal.px(Role::Button, d), bw, pal.weight(Role::Button));
    r.text(gl, batch, lbl, bx + (bw - lw) * 0.5, by + 25.0 * d, pal.px(Role::Button, d), bw, Rgba::hex(pal.accent), pal.weight(Role::Button));
}

/// More > Private library: the settings of the private library as rows, like another Settings
/// section (Modern: one card of rows; Classic: full-width rows). The private titles are the
/// Library's Private chip, not here.
fn draw_private_settings(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let rows = st.private_settings_rows();
    crate::parts::measure_notes(r, st, pal, &rows, 0.0, st.width);
    let layout = st.settings_row_layout(&rows, 0.0, st.width);
    let rows_h = layout.last().map_or(0.0, |&(t, h, _)| t + h);
    let head = st.private_settings_head();
    let tail = if pal.round { 16.0 * d } else { 0.0 };
    st.max_scroll = (head + rows_h + tail - (st.page_bottom() - hb)).max(0.0);
    if pal.round {
        let inset = PAGE_INSET * d;
        batch.rect(Rect::new(inset, hb + head - st.scroll_y, st.width - 2.0 * inset, rows_h), Rgba::hex(pal.card), pal.r_card * d);
    }
    for (i, (title, sub, kind)) in rows.iter().enumerate() {
        let (top, row_h, _) = layout[i];
        let y = hb + head + top - st.scroll_y;
        draw_settings_row(gl, r, batch, st, pal, d, (0.0, st.width), y, row_h, i, title, sub, kind, false, false);
    }
}

/// `r` moved down by `dy`.
fn shifted(r: Rect, dy: f32) -> Rect {
    Rect::new(r.x, r.y + dy, r.w, r.h)
}

/// Draws the parts of a Modern row that the grid places: the icon in its 24 dp box, then,
/// in the end part, a switch (`switch` is its state) or a chevron. The words are the
/// caller's (they start at `g.text_x` and are `g.text_w` wide). Taps use the same grid.
pub(crate) fn draw_grid_ends(batch: &mut Batch, pal: &Palette, d: f32, g: &gp::RowGrid, icon: Option<LineIcon>, switch: Option<bool>) {
    if let (Some(l), Some(icon)) = (g.lead, icon) {
        // Classic's rows keep their old colours: accent icons, grey for a switch that is off.
        let ink = if !pal.square { pal.text } else if switch == Some(false) { pal.sub } else { pal.accent };
        glass::draw_lead_icon(batch, icon, l.x, l.y + l.h * 0.5, 22.0 * d, Rgba::hex(ink));
    }
    let Some(e) = g.end else { return };
    match switch {
        Some(on) => glass::draw_switch(batch, pal, d, e, on),
        None if pal.round => draw_row_chevron(batch, pal, d, e),
        None => draw_row_chevron_in(batch, d, e, Rgba::hex(pal.sub)),
    }
}

/// One row of the More page: icon, name, a description on up to two lines, and a switch
/// when `toggle` is set. The row's height already follows the description's lines.
#[allow(clippy::too_many_arguments)]
fn draw_more_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    pal: &Palette,
    x0: f32,
    width: f32,
    y: f32,
    h: f32,
    d: f32,
    (icon, line): (MenuIcon, LineIcon),
    title: &str,
    sub: &str,
    lines: (usize, usize),
    toggle: Option<bool>,
    grid: Option<gp::RowGrid>,
) {
    if let Some(g) = grid {
        // Modern: the row grid places the icon, the words and the end part.
        draw_grid_ends(batch, pal, d, &g, Some(line), toggle);
        crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, title, sub, lines.0, lines.1);
        return;
    }
    let on = toggle == Some(true);
    draw_menu_icon(batch, pal, x0 + if pal.round { 34.0 } else { 30.0 } * d, y + h * 0.5, d, icon, Rgba::hex(if pal.round { pal.text } else if toggle.is_some() && !on { pal.sub } else { pal.accent }));
    let tw = width - if toggle.is_some() { 130.0 } else { 92.0 } * d;
    crate::parts::draw_row_text(gl, r, batch, pal, d, x0 + 58.0 * d, y, tw, title, sub, lines.0, lines.1);
    if let Some(on) = toggle {
        draw_holo_switch(batch, pal, x0 + width - 62.0 * d, y + (h - 22.0 * d) * 0.5, d, on);
    }
}

// --- Library Grid & List Renderers ---

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_manga_grid(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    items: &[MangaItem],
    grid_top: f32,
    view_h: f32,
    show_in_lib_badge: bool,
    comfortable: bool,
) {
    let pal = palette(st);
    let d = st.density;
    let cols = st.grid_cols();
    let g = st.grid_metrics(comfortable);
    let cell_h = g.cover_h + g.below;
    let rows = items.len().div_ceil(cols);
    let browse = st.screen == Screen::SourceBrowse;
    let footer = browse && (st.browse_has_next || st.browse_loading || st.browse_error.is_some());
    let extra_bot = if footer { 70.0 * d } else { 16.0 * d };
    let total_h = g.pad_top * 2.0 + rows as f32 * (cell_h + g.gap_y) + extra_bot;
    st.max_scroll = (total_h - view_h).max(0.0);
    if browse {
        // Endless scrolling: the next page is asked for before you reach the end.
        st.maybe_load_more_browse(view_h);
    }

    let clip_bot = if matches!(st.screen, Screen::Main(_)) { st.content_bottom() } else { st.height };
    // The phone Library's covers scroll up under the header (they show blurred through its
    // edge), so they are drawn to the top of the screen.
    let flow = st.library_flow();
    // The Private library's covers go up under the scrolled header too.
    let cull_top = if flow || st.rows_under_header() || (st.screen == Screen::SourceBrowse && st.glass_page()) { 0.0 } else { grid_top };
    // Modern's phone grid: names 13 on two lines in a fixed box under the cover; the badge a
    // neutral dark pill; a tick on every cover while several are being picked.
    let phone_modern = pal.round;
    let picking = flow && st.selecting_titles();

    for (i, item) in items.iter().enumerate() {
        let rect = st.grid_card_rect(i, grid_top, comfortable);
        if rect.y + cell_h < cull_top || rect.y > clip_bot {
            continue;
        }
        let cov_r = pal.r_cover * d;
        batch.rect(rect, Rgba::hex(pal.card), cov_r);
        if pal.round {
            crate::parts::draw_book_mark(batch, pal, rect);
        }

        let key = item.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(rect, uv, cov_r, 1.0);
        } else {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }

        if show_in_lib_badge && item.in_library {
            batch.rect(rect, Rgba::hex(0x000000).with_alpha(0.45), cov_r);
        }

        let title_role = if st.desktop { Role::CoverTitleWide } else { Role::CoverTitle };
        if phone_modern && !comfortable {
            // Compact: the name on the cover's foot, over a dark fade.
            crate::library_draw::draw_cover_overlay_name(gl, r, batch, st, pal, rect, &item.title);
        } else if phone_modern {
            crate::library_draw::draw_cover_name(gl, r, batch, st, pal, rect, &item.title);
        } else if comfortable {
            // Clean cover with a two-line title below: the phone's 12.5 text under 14.5 lines,
            // the computer's board 13 text under 17 lines, a little further from the cover.
            let (first, line) = if st.desktop { (21.0, 17.0) } else { (14.0, 14.5) };
            draw_wrapped_text(
                gl,
                r,
                batch,
                &item.title,
                rect.x + if st.desktop { 0.0 } else { 2.0 * d },
                rect.y + rect.h + first * d,
                pal.px(title_role, d),
                line * d,
                rect.w - if st.desktop { 0.0 } else { 4.0 * d },
                2,
                Rgba::hex(pal.text),
                pal.weight(title_role),
            );
        } else {
            // Mihon Compact Grid: 2-line title over dark bottom scrim
            let scrim_h = 48.0 * d;
            batch.rect(
                Rect::new(rect.x, rect.y + rect.h - scrim_h, rect.w, scrim_h),
                Rgba::hex(0x000000).with_alpha(0.78),
                0.0,
            );
            draw_wrapped_text(
                gl,
                r,
                batch,
                &item.title,
                rect.x + 6.0 * d,
                rect.y + rect.h - 28.0 * d,
                pal.px(title_role, d),
                15.0 * d,
                rect.w - 12.0 * d,
                2,
                Rgba::hex(pal.text),
                pal.weight(title_role),
            );
        }

        if phone_modern && st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            crate::library_draw::draw_cover_badge(gl, r, batch, st, pal, rect, item.unread_count);
        } else if st.settings.show_unread_badges && item.unread_count > 0 && !show_in_lib_badge {
            let badge = item.unread_count.to_string();
            let bw = (r.measure(&badge, pal.px(Role::Badge, d), 48.0 * d, pal.weight(Role::Badge)) + 12.0 * d).max(22.0 * d);
            // Classic: flush in the cover's top-left corner.
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            batch.rect(Rect::new(rect.x + inset, rect.y + inset, bw, 20.0 * d), Rgba::hex(pal.main), if pal.round { 10.0 * d } else { 0.0 });
            r.text(gl, batch, &badge, rect.x + inset + 6.0 * d, rect.y + inset + 14.0 * d, pal.px(Role::Badge, d), bw, Rgba::hex(pal.on_main), pal.weight(Role::Badge));
        } else if show_in_lib_badge && item.in_library {
            let inset = if pal.round { 7.0 * d } else { 0.0 };
            batch.rect(Rect::new(rect.x + inset, rect.y + inset, 72.0 * d, 20.0 * d), Rgba::hex(pal.main), if pal.round { 10.0 * d } else { 0.0 });
            r.text(gl, batch, "In library", rect.x + inset + 5.0 * d, rect.y + inset + 14.0 * d, pal.px(Role::Badge, d), 64.0 * d, Rgba::hex(pal.on_main), pal.weight(Role::Badge));
        }
        if picking {
            crate::library_draw::draw_cover_tick(batch, st, pal, rect, st.title_selected(item.id));
        }
    }

    if browse && !items.is_empty() {
        let fy = st.browse_footer_y(grid_top) - st.scroll_y;
        let cx = st.content_left() + st.content_width() * 0.5;
        if st.browse_loading {
            let ph = st.spin_phase();
            draw_spinner(batch, pal, &mut st.indicator_drawn, ph, cx, fy + 28.0 * d, crate::loading::REGULAR_DP * d);
        } else if st.browse_error.is_some() {
            let lbl = &says(st, &format!("Couldn't load more{SEP}Tap to retry"));
            let lw = r.measure(lbl, pal.px(Role::Button, d), st.width, pal.weight(Role::Button));
            r.text(gl, batch, lbl, cx - lw * 0.5, fy + 33.0 * d, pal.px(Role::Button, d), st.width, Rgba::hex(pal.accent), pal.weight(Role::Button));
        }
    }
}

fn draw_manga_list(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    items: &[MangaItem],
    top: f32,
    view_h: f32,
) {
    let pal = palette(st);
    let d = st.density;
    let cx = st.content_left();
    let cw = st.content_width();
    let row_h = 68.0 * d;
    st.max_scroll = (items.len() as f32 * row_h - view_h).max(0.0);
    let modern = pal.round;
    if modern && !items.is_empty() {
        // One rounded card holds the whole list, thin lines between its rows.
        let inset = CARD_INSET * d;
        batch.rect(Rect::new(cx + inset, top - st.scroll_y, cw - 2.0 * inset, items.len() as f32 * row_h - d), Rgba::hex(pal.card), pal.r_card * d);
    }
    for (i, item) in items.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < if st.rows_under_header() { 0.0 } else { top } || y > st.content_bottom() {
            continue;
        }
        if modern {
            if i > 0 {
                draw_row_divider(batch, pal, d, cx, cw, 56.0, y);
            }
        } else {
            batch.rect(Rect::new(cx, y, cw, row_h - d), Rgba::hex(pal.card), 0.0);
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let thumb_r = thumb_r(pal, d, thumb.w);
        batch.rect(thumb, Rgba::hex(pal.placeholder), thumb_r);
        if pal.round {
            crate::parts::draw_book_mark(batch, pal, thumb);
        }
        let key = item.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(thumb, uv, thumb_r, 1.0);
        } else {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }
        r.text(gl, batch, &item.title, cx + 62.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), cw - 120.0 * d - 2.0 * sh, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let sub = format!("{}{SEP}{} ch", st.source_display_name(item.source_id), item.total_chapters);
        r.text(gl, batch, &sub, cx + 62.0 * d + sh, y + 50.0 * d, pal.px(Role::RowDesc, d), cw - 120.0 * d - 2.0 * sh, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if st.settings.show_unread_badges && item.unread_count > 0 {
            let badge = item.unread_count.to_string();
            let bw = (r.measure(&badge, pal.px(Role::Badge, d), 48.0 * d, pal.weight(Role::Badge)) + 14.0 * d).max(26.0 * d);
            batch.rect(Rect::new(st.width - bw - 14.0 * d - sh, y + 22.0 * d, bw, 22.0 * d), Rgba::hex(pal.main), pill(pal, 22.0 * d));
            let tw = r.measure(&badge, pal.px(Role::Badge, d), bw, pal.weight(Role::Badge));
            r.text(gl, batch, &badge, st.width - bw - 14.0 * d - sh + (bw - tw) * 0.5, y + 37.0 * d, pal.px(Role::Badge, d), bw, Rgba::hex(pal.on_main), pal.weight(Role::Badge));
        }
    }
}

// --- Mihon Filter / Sort / Display Bottom Sheet ---

fn draw_lib_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.62), 0.0);

    let sheet_h = 372.0 * d + st.bot_ins;
    let top = st.height - sheet_h;
    draw_sheet_panel(batch, pal, d, st.width, top, sheet_h);

    // 3 Tabs: FILTER | SORT | DISPLAY
    let tab_h = 44.0 * d;
    let third = st.width / 3.0;
    for (i, t) in LibSheetTab::ALL.iter().enumerate() {
        let x0 = i as f32 * third;
        let act = st.lib_sheet_tab == *t;
        if pal.round {
            let chip = Rect::new(x0 + 8.0 * d, top + 16.0 * d, third - 16.0 * d, 30.0 * d);
            batch.rect(chip, if act { glass::on_fill(pal) } else { glass::ctl_fill(pal) }, chip.h * 0.5);
        } else if act {
            batch.rect(Rect::new(x0 + 12.0 * d, top + tab_h - 3.0 * d, third - 24.0 * d, 3.0 * d), Rgba::hex(pal.accent), 0.0);
        }
        let lbl = t.label();
        let lw = r.measure(lbl, pal.px(Role::TabLabel, d), third, pal.weight(Role::TabLabel));
        let (ty, tcol) = if pal.round { (top + 36.0 * d, if act { pal.accent } else { pal.sub }) } else { (top + 28.0 * d, if act { pal.accent } else { pal.sub }) };
        r.text(gl, batch, lbl, x0 + (third - lw) * 0.5, ty, pal.px(Role::TabLabel, d), third, Rgba::hex(tcol), pal.weight(Role::TabLabel));
    }
    if !pal.round {
        batch.rect(Rect::new(0.0, top + tab_h, st.width, d), Rgba::hex(pal.div), 0.0);
    }

    let body_top = top + st.lib_sheet_offsets().1;
    let row_h = 48.0 * d;
    let words = st.lib_words();
    match st.lib_sheet_tab {
        LibSheetTab::Filter => {
            let filters = [
                (words.unread, st.library_filter.unread_only),
                ("Started", st.library_filter.started_only),
                ("Completed", st.library_filter.completed_only),
            ];
            for (i, (lbl, on)) in filters.iter().enumerate() {
                let y = body_top + i as f32 * row_h;
                draw_holo_checkbox(batch, pal, 20.0 * d, y + 14.0 * d, d, *on);
                r.text(gl, batch, lbl, 54.0 * d, y + 30.0 * d, pal.px(Role::RowTitle, d), st.width - 74.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            }
            let ry = body_top + 3.0 * row_h;
            r.text(gl, batch, "Reset filters", 20.0 * d, ry + 30.0 * d, pal.px(Role::Button, d), st.width - 40.0 * d, Rgba::hex(pal.orange), pal.weight(Role::Button));
        }
        LibSheetTab::Sort => {
            for (i, s) in LibrarySort::ALL.iter().enumerate() {
                let y = body_top + i as f32 * row_h;
                let act = st.settings.library_sort == *s;
                if act {
                    let arrow = if st.settings.library_sort_asc { "▲" } else { "▼" };
                    r.text(gl, batch, arrow, 20.0 * d, y + 30.0 * d, pal.px(Role::Button, d), 24.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
                }
                let col = if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.text) };
                r.text(gl, batch, words.sort[i], 52.0 * d, y + 30.0 * d, pal.px(Role::RowTitle, d), st.width - 72.0 * d, col, pal.weight(Role::RowTitle));
            }
        }
        LibSheetTab::Display => {
            // Row 0: Display mode 3 chips
            let y0 = body_top;
            let cw = (st.width - 32.0 * d) / 3.0;
            for (i, mode) in LibraryDisplay::ALL.iter().enumerate() {
                let cx = 16.0 * d + i as f32 * cw;
                let act = st.settings.library_display == *mode;
                batch.rect(Rect::new(cx + 3.0 * d, y0 + 6.0 * d, cw - 6.0 * d, 36.0 * d), Rgba::hex(if act { pal.accent } else { pal.card }).with_alpha(if act { 0.24 } else { 1.0 }), pill(pal, 36.0 * d));
                if act {
                    batch.outline(Rect::new(cx + 3.0 * d, y0 + 6.0 * d, cw - 6.0 * d, 36.0 * d), Rgba::hex(pal.accent), pill(pal, 36.0 * d), 1.2 * d);
                }
                let lbl = match mode {
                    LibraryDisplay::CompactGrid => "Compact",
                    LibraryDisplay::ComfortableGrid => "Comfort",
                    LibraryDisplay::List => "List",
                };
                let lw = r.measure(lbl, pal.px(Role::TabLabel, d), cw - 10.0 * d, pal.weight(Role::TabLabel));
                r.text(gl, batch, lbl, cx + (cw - lw) * 0.5, y0 + 29.0 * d, pal.px(Role::TabLabel, d), cw - 10.0 * d, Rgba::hex(if act { pal.accent } else { pal.text }), pal.weight(Role::TabLabel));
            }
            // Row 1: Columns
            let y1 = body_top + row_h;
            r.text(gl, batch, "Grid columns", 20.0 * d, y1 + 30.0 * d, pal.px(Role::RowTitle, d), st.width - 120.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            r.text(gl, batch, &format!("{} per row", st.settings.library_columns), st.width - 96.0 * d, y1 + 30.0 * d, pal.px(Role::RowValue, d), 84.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
            // Row 2: Unread badges
            let y2 = body_top + row_h * 2.0;
            draw_holo_checkbox(batch, pal, 20.0 * d, y2 + 14.0 * d, d, st.settings.show_unread_badges);
            r.text(gl, batch, words.badge, 54.0 * d, y2 + 30.0 * d, pal.px(Role::RowTitle, d), st.width - 74.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            // Row 3: Category tabs
            let y3 = body_top + row_h * 3.0;
            draw_holo_checkbox(batch, pal, 20.0 * d, y3 + 14.0 * d, d, st.settings.show_category_tabs);
            r.text(gl, batch, "Show category tabs", 54.0 * d, y3 + 30.0 * d, pal.px(Role::RowTitle, d), st.width - 74.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
    }
}

// --- Migration Confirm Sheet ---

/// The Migrate question as the glass panel that grows out of the result that was tapped.
fn draw_migrate_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::Migrate) else { return };
    let from = batch.len();
    if st.migrate_confirm.is_some() {
        crate::grow::flat_lenses(|| draw_migrate_confirm_sheet(gl, r, batch, st, true));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::page_frame(st));
}

fn draw_migrate_confirm_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, grown: bool) {
    let pal = palette(st);
    let Some(mc) = st.migrate_confirm.as_ref() else { return };
    let d = st.density;
    let panel = st.migrate_panel();
    let words = st.migrate_words();
    let (px, pw) = (panel.x, panel.w);
    if !grown {
        batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.65), 0.0);
        draw_sheet_panel(batch, pal, d, st.width, panel.y, panel.h);
    }
    let top = panel.y;

    let (hy, body_top, row_h, btn_y, btn_h) = st.migrate_confirm_layout();
    let sub = format!("To {}{SEP}{}", mc.new_source_name, mc.new_manga.title);
    if grown {
        // The kit's sheet: grabber, round X (Cancel), the title, Migrate at the top right, then
        // the line saying where to.
        let bar = gp::sheet_bar(panel, d);
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, &bar, words.title, control_glass(st), bg(st));
        let (_, go) = st.migrate_confirm_buttons();
        let mlbl = if mc.migrating { "Migrating…" } else { "Migrate" };
        crate::parts::draw_button(gl, r, batch, pal, d, go, mlbl, ButtonKind::Primary, false);
        let sy = top + (gp::SHEET_BAR_DP + 2.0) * d;
        r.text(gl, batch, &sub, px + 20.0 * d, label_baseline(sy, 22.0 * d, pal.px(Role::RowDesc, d)), pal.px(Role::RowDesc, d), pw - 40.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    } else {
        r.text(gl, batch, words.title, px + 20.0 * d, top + 30.0 * d + hy, pal.px(Role::Heading, d), pw - 40.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Heading));
        r.text(gl, batch, &sub, px + 20.0 * d, top + 52.0 * d + hy, pal.px(Role::RowDesc, d), pw - 40.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }

    let opts = [
        (words.progress, mc.migrate_chapters),
        (words.categories, mc.migrate_categories),
        (words.remove, mc.delete_old),
    ];
    for (i, (lbl, on)) in opts.iter().enumerate() {
        let y = body_top + i as f32 * row_h;
        if grown {
            // The glass look: the words, and a switch at the end of the line.
            let row = Rect::new(px, y, pw, row_h);
            if i > 0 {
                crate::settings_draw::rule(batch, pal, d, row, y);
            }
            let sw = Rect::new(px + pw - 16.0 * d - gp::SWITCH_W_DP * d, y + (row_h - gp::SWITCH_H_DP * d) * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
            r.text(gl, batch, lbl, px + 20.0 * d, label_baseline(row.y, row.h, pal.px(Role::RowTitle, d)), pal.px(Role::RowTitle, d), sw.x - px - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            glass::draw_switch(batch, pal, d, sw, *on);
            continue;
        }
        draw_holo_checkbox(batch, pal, 20.0 * d, y + 13.0 * d, d, *on);
        r.text(gl, batch, lbl, 54.0 * d, y + 29.0 * d, pal.px(Role::RowTitle, d), st.width - 74.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    }

    let bw = (pw - 44.0 * d) * 0.5;
    let btn_h = btn_h.min(44.0 * d);
    let mlbl = if mc.migrating { "Migrating…" } else { "Migrate" };
    if grown {
        return;
    }
    let btn_r = (pal.r_button * d).min(22.0 * d);
    batch.rect(Rect::new(16.0 * d, btn_y, bw, btn_h), Rgba::hex(if pal.round { pal.raised } else { pal.card }), btn_r);
    let cw = r.measure("Cancel", pal.px(Role::Button, d), bw, pal.weight(Role::Button));
    r.text(gl, batch, "Cancel", 16.0 * d + (bw - cw) * 0.5, btn_y + 27.0 * d, pal.px(Role::Button, d), bw, Rgba::hex(pal.sub), pal.weight(Role::Button));

    let rx = 28.0 * d + bw;
    batch.rect(Rect::new(rx, btn_y, bw, 44.0 * d), Rgba::hex(pal.main), btn_r);
    let mw = r.measure(mlbl, pal.px(Role::Button, d), bw, pal.weight(Role::Button));
    r.text(gl, batch, mlbl, rx + (bw - mw) * 0.5, btn_y + 27.0 * d, pal.px(Role::Button, d), bw, Rgba::hex(pal.on_main), pal.weight(Role::Button));
}

// --- Sub-Screens: SourceBrowse, GlobalSearch, MigrateSource, MigrateSearch, MangaDetail, Categories, Settings ---

fn draw_source_browse(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_h = st.browse_bar_h();

    let grid_top = hb + bar_h;
    let view_h = (st.page_bottom() - grid_top).max(1.0);

    if let Some(err) = st.browse_error.clone().filter(|_| st.browse_items.is_empty()) {
        // The headline and the reason in a few words, one Try again and the three dots; the raw
        // error only when the dots' menu asks for it.
        let (head, why) = st.browse_error_words().unwrap_or_default();
        if let Some(e) = st.browse_error_layout() {
            crate::library_draw::draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Alert, &head, &why, [None, None]);
            for (b, k) in st.browse_error_buttons() {
                match k {
                    ErrButton::TryAgain => crate::parts::draw_button(gl, r, batch, pal, d, b, "Try again", ButtonKind::Quiet, false),
                    ErrButton::More => {
                        crate::parts::draw_button(gl, r, batch, pal, d, b, "", ButtonKind::Quiet, false);
                        glass::draw_dots(batch, b.x + b.w * 0.5, b.y + b.h * 0.5, 20.0 * d, Rgba::hex(pal.text));
                    }
                }
            }
            if st.browse_error_details_open {
                if let Some(b) = st.browse_error_details_rect() {
                    draw_wrapped_text(gl, r, batch, &err, b.x, b.y + 14.0 * d, pal.px(Role::RowDesc, d), 17.0 * d, b.w, 8, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
            }
        }
    }
    if st.browse_loading && st.browse_items.is_empty() {
        let ph = st.spin_phase();
        let msg = if st.kind() == 1 { "Loading anime..." } else { "Loading manga..." };
        let (cx, room) = (st.content_left() + st.content_width() * 0.5, st.content_width() - 32.0 * d);
        draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, cx, grid_top + view_h * 0.4, msg, room);
    } else {
        let items = st.browse_items.clone();
        let comfortable = st.browse_comfortable();
        draw_manga_grid(gl, r, batch, st, &items, grid_top, view_h, true, comfortable);
    }

    // Pinned Popular / Latest / Search sub-bar
    if st.glass_page() {
        // One segmented control under the header; the filter is a button in the header.
        // No band behind it: it goes up with the page and the covers pass under it and the header.
        let (popular, latest, _) = st.browse_bar_parts();
        if popular.y + popular.h < hb {
            return;
        }
        let seg = gp::segmented(popular.x, popular.y, latest.x + latest.w - popular.x, 2, d);
        glass::draw_segmented(gl, r, batch, pal, d, &seg, &["Popular", "Latest"], if st.browse_feed == BrowseFeed::Latest { 1 } else { 0 });
        return;
    }
    batch.rect(Rect::new(0.0, hb, st.width, bar_h), Rgba::hex(bar_fill(st, pal)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(0.0, hb + bar_h - d, st.width, d), Rgba::hex(pal.div), 0.0);
    }
    let filtering = st.browse_feed == BrowseFeed::Search && st.filters_changed();
    let (popular, latest, filter) = st.browse_bar_parts();
    for (tab, feed, label) in [(popular, BrowseFeed::Popular, "Popular"), (latest, BrowseFeed::Latest, "Latest")] {
        let act = st.browse_feed == feed;
        let mut pill_ink = None;
        if pal.round {
            // Modern: each tab a small glass pill, the open one filled with the accent.
            let chip = Rect::new(tab.x + 4.0 * d, tab.y + 5.0 * d, tab.w - 8.0 * d, tab.h - 10.0 * d);
            pill_ink = Some(glass::draw_choice_pill(batch, pal, d, chip, act));
        } else if act {
            batch.rect(Rect::new(tab.x + 8.0 * d, tab.y + tab.h - 3.0 * d, tab.w - 16.0 * d, 3.0 * d), Rgba::hex(pal.accent), 0.0);
        }
        let col = pill_ink.unwrap_or(if act { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) });
        let lw = r.measure(label, pal.px(Role::TabLabel, d), tab.w - 12.0 * d, pal.weight(Role::TabLabel));
        r.text(gl, batch, label, tab.x + (tab.w - lw).max(6.0 * d) * 0.5, tab.y + 27.0 * d, pal.px(Role::TabLabel, d), tab.w - 12.0 * d, col, pal.weight(Role::TabLabel));
    }
    // Filter is a button, not a third tab: it opens choices instead of switching lists.
    let fcol = if filtering { Rgba::hex(pal.accent) } else { Rgba::hex(pal.text) };
    if filtering {
        batch.rect(filter, Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, filter.h));
    }
    batch.outline(filter, if filtering { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub).with_alpha(0.5) }, pill(pal, filter.h), 1.2 * d);
    let lw = r.measure("Filter", pal.px(Role::Chip, d), filter.w, pal.weight(Role::Chip));
    let fx = filter.x + (filter.w - lw - 20.0 * d) * 0.5;
    draw_filter_icon(batch, fx + 6.0 * d, filter.y + filter.h * 0.5, d * 0.8, fcol);
    r.text(gl, batch, "Filter", fx + 20.0 * d, filter.y + filter.h * 0.5 + 5.0 * d, pal.px(Role::Chip, d), filter.w, fcol, pal.weight(Role::Chip));
}

/// A tick box: empty, ticked, or (for a genre left out) crossed in red.
fn draw_filter_box(batch: &mut Batch, pal: &Palette, x: f32, cy: f32, d: f32, state: i32) {
    let b = Rect::new(x, cy - 9.0 * d, 18.0 * d, 18.0 * d);
    // One tick style: a circle in Modern, a square in Classic (no rounding at all).
    let rad = if pal.round { 9.0 * d } else { 0.0 };
    match state {
        1 => {
            batch.rect(b, Rgba::hex(pal.accent), rad);
            batch.stroke(x + 4.0 * d, cy, x + 7.5 * d, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.bar));
            batch.stroke(x + 7.5 * d, cy + 4.0 * d, x + 14.0 * d, cy - 4.5 * d, 2.2 * d, Rgba::hex(pal.bar));
        }
        2 => {
            batch.rect(b, Rgba::hex(pal.error_text), rad);
            batch.stroke(x + 5.0 * d, cy - 4.0 * d, x + 13.0 * d, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.bar));
            batch.stroke(x + 13.0 * d, cy - 4.0 * d, x + 5.0 * d, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.bar));
        }
        _ => batch.outline(b, Rgba::hex(pal.sub), rad, 1.8 * d),
    }
}

/// One filter's line: its name, and its tick box or value.
fn draw_filter_line(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, f: &SourceFilter, x: f32, y: f32, h: f32, open: bool) {
    let pal = palette(st);
    let d = st.density;
    let cy = y + h * 0.5;
    let base = cy + 5.0 * d;
    let w = st.width - x - 16.0 * d;
    match f {
        SourceFilter::Header { name } => {
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        }
        SourceFilter::Separator { .. } => {
            batch.rect(Rect::new(x, cy, w, d), Rgba::hex(pal.div), 0.0);
        }
        SourceFilter::Checkbox { name, state } => {
            draw_filter_box(batch, pal, x, cy, d, *state as i32);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Tristate { name, state } => {
            draw_filter_box(batch, pal, x, cy, d, *state);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Text { name, state } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.45, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let (v, col) = if state.is_empty() { (if st.big_on() { "Press A to type" } else if st.desktop { "Click to type" } else { "Tap to type" }, pal.dim) } else { (state.as_str(), pal.accent) };
            let vw = r.measure(v, pal.px(Role::RowValue, d), w * 0.5, pal.weight(Role::RowValue));
            r.text(gl, batch, v, x + w - vw, base, pal.px(Role::RowValue, d), w * 0.5, Rgba::hex(col), pal.weight(Role::RowValue));
        }
        SourceFilter::Select { name, values, state } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.45, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let v = values.get(*state).map(String::as_str).unwrap_or("");
            let vw = r.measure(v, pal.px(Role::RowValue, d), w * 0.5 - 22.0 * d, pal.weight(Role::RowValue));
            r.text(gl, batch, v, x + w - 22.0 * d - vw, base, pal.px(Role::RowValue, d), w * 0.5 - 22.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
            draw_open_chevron(batch, pal, x + w - 8.0 * d, cy, d, open);
        }
        SourceFilter::Sort { name, .. } => {
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        }
        SourceFilter::Group { name, filters } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.6, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let on = filters
                .iter()
                .filter(|c| matches!(c, SourceFilter::Checkbox { state: true, .. } | SourceFilter::Tristate { state: 1 | 2, .. }))
                .count();
            if on > 0 {
                let t = format!("{on} on");
                let tw = r.measure(&t, pal.px(Role::Button, d), 80.0 * d, pal.weight(Role::Button));
                r.text(gl, batch, &t, x + w - 26.0 * d - tw, base, pal.px(Role::Button, d), 80.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
            }
            draw_open_chevron(batch, pal, x + w - 8.0 * d, cy, d, open);
        }
    }
}

/// A small "v" (closed) or "^" (open).
fn draw_open_chevron(batch: &mut Batch, pal: &Palette, cx: f32, cy: f32, d: f32, open: bool) {
    let s = if open { -1.0 } else { 1.0 };
    let col = Rgba::hex(pal.sub);
    batch.stroke(cx - 5.5 * d, cy - 2.5 * d * s, cx, cy + 3.0 * d * s, 2.0 * d, col);
    batch.stroke(cx, cy + 3.0 * d * s, cx + 5.5 * d, cy - 2.5 * d * s, 2.0 * d, col);
}

fn draw_source_filters(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_top = st.filters_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let top = hb - st.scroll_y;
    let filters = st.browse_filters.clone();
    let rows = st.filter_rows();
    let mut bottom = 0.0f32;
    for (ry, rh, row) in rows {
        bottom = ry + rh;
        let y = top + ry;
        if y + rh < hb || y > bar_top {
            continue;
        }
        match row {
            FilterRow::Item(i) => {
                if let Some(f) = filters.get(i) {
                    draw_filter_line(gl, r, batch, st, f, 16.0 * d, y, rh, st.filters_open.contains(&i));
                }
            }
            FilterRow::Group(i) => {
                if let Some(f) = filters.get(i) {
                    draw_filter_line(gl, r, batch, st, f, 16.0 * d, y, rh, st.filters_open.contains(&i));
                }
            }
            FilterRow::Child(i, j) => {
                if let Some(SourceFilter::Group { filters: kids, .. }) = filters.get(i) {
                    if let Some(f) = kids.get(j) {
                        draw_filter_line(gl, r, batch, st, f, 36.0 * d, y, rh, false);
                    }
                }
            }
            FilterRow::Choice(i, k) => {
                let cy = y + rh * 0.5;
                let x = 36.0 * d;
                match filters.get(i) {
                    Some(SourceFilter::Select { values, state, .. }) => {
                        let on = *state == k;
                        if on {
                            batch.circle(x + 8.0 * d, cy, 8.0 * d, Rgba::hex(pal.accent));
                            batch.circle(x + 8.0 * d, cy, 3.5 * d, Rgba::hex(pal.bar));
                        } else {
                            batch.outline(Rect::new(x, cy - 8.0 * d, 16.0 * d, 16.0 * d), Rgba::hex(pal.sub), 0.0, 1.8 * d);
                        }
                        let v = values.get(k).map(String::as_str).unwrap_or("");
                        let col = if on { pal.accent } else { pal.text };
                        r.text(gl, batch, v, x + 28.0 * d, cy + 5.0 * d, pal.px(Role::RowTitle, d), st.width - x - 44.0 * d, Rgba::hex(col), pal.weight(Role::RowTitle));
                    }
                    Some(SourceFilter::Sort { values, index, ascending, .. }) => {
                        let on = *index == Some(k);
                        if on {
                            // An arrow: up for A to Z, down for Z to A.
                            let s = if *ascending { -1.0 } else { 1.0 };
                            let ax = x + 8.0 * d;
                            batch.stroke(ax, cy - 7.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                            batch.stroke(ax - 5.0 * d, cy + 2.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                            batch.stroke(ax + 5.0 * d, cy + 2.0 * d * s, ax, cy + 7.0 * d * s, 2.2 * d, Rgba::hex(pal.accent));
                        }
                        let v = values.get(k).map(String::as_str).unwrap_or("");
                        let col = if on { pal.accent } else { pal.text };
                        r.text(gl, batch, v, x + 28.0 * d, cy + 5.0 * d, pal.px(Role::RowTitle, d), st.width - x - 44.0 * d, Rgba::hex(col), pal.weight(Role::RowTitle));
                    }
                    _ => {}
                }
            }
        }
    }
    if filters.is_empty() {
        if st.filters_loading {
            let ph = st.spin_phase();
            draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, st.width * 0.5, hb + view_h * 0.4, "Loading filters...", st.width - 32.0 * d);
        } else {
            let msg = "This source has no filters";
            let mw = r.measure(msg, pal.px(Role::Body, d), st.width, pal.weight(Role::Body));
            r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.4, pal.px(Role::Body, d), st.width, Rgba::hex(pal.sub), pal.weight(Role::Body));
        }
    }
    st.max_scroll = (bottom + 16.0 * d - view_h).max(0.0);

    // Reset | Filter
    batch.rect(Rect::new(0.0, bar_top, st.width, st.height - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(0.0, bar_top, st.width, d), Rgba::hex(pal.div), 0.0);
    }
    let half = st.width * 0.5;
    let by = bar_top + 10.0 * d;
    let bh = 44.0 * d;
    batch.outline(Rect::new(16.0 * d, by, half - 24.0 * d, bh), Rgba::hex(pal.accent), pill(pal, bh), 1.5 * d);
    batch.rect(Rect::new(half + 8.0 * d, by, half - 24.0 * d, bh), Rgba::hex(pal.main), pill(pal, bh));
    for (label, x0, col) in [("Reset", 16.0 * d, pal.accent), ("Filter", half + 8.0 * d, if pal.round { pal.on_main } else { pal.bar })] {
        let bw = half - 24.0 * d;
        let lw = r.measure(label, pal.px(Role::Button, d), bw, pal.weight(Role::Button));
        r.text(gl, batch, label, x0 + (bw - lw) * 0.5, by + 27.0 * d, pal.px(Role::Button, d), bw, Rgba::hex(col), pal.weight(Role::Button));
    }
}

fn draw_migrate_source(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let items = st.migrate_source_mangas();
    let picked = st.migrate_selected.len();
    let bar_top = if picked > 0 { st.bulk_bar_top() } else { st.height - st.bot_ins };
    let view_h = (bar_top - hb).max(1.0);
    let row_h = 68.0 * d;
    let all_h = manga_core::ui::MIGRATE_ALL_ROW_H * d;
    st.max_scroll = (all_h + items.len() as f32 * row_h - view_h).max(0.0);

    // "Select all"
    let y = hb - st.scroll_y;
    if y + all_h >= hb {
        let all = !items.is_empty() && items.iter().all(|m| st.migrate_selected.contains(&m.id));
        draw_filter_box(batch, pal, st.width - 57.0 * d, y + all_h * 0.5, d, all as i32);
        let lbl = if picked > 0 { format!("{picked} of {} ticked", items.len()) } else { format!("Select all ({})", items.len()) };
        r.text(gl, batch, &lbl, 16.0 * d, y + all_h * 0.5 + 5.0 * d, pal.px(Role::SectionLabel, d), st.width - 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        r.text(gl, batch, "Tick manga to migrate many at once", 16.0 * d, y + all_h - 6.0 * d, pal.px(Role::RowDesc, d), st.width - 120.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
    let modern = pal.round;
    if modern {
        draw_list_card(batch, pal, d, st.width, hb + all_h - st.scroll_y, items.len(), row_h);
    }
    for (i, item) in items.iter().enumerate() {
        let y = hb + all_h + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > bar_top {
            continue;
        }
        if modern {
            if i > 0 {
                draw_row_divider(batch, pal, d, 0.0, st.width, 56.0, y);
            }
        } else {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(pal.card), 0.0);
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let thumb_r = thumb_r(pal, d, thumb.w);
        batch.rect(thumb, Rgba::hex(pal.placeholder), thumb_r);
        if pal.round {
            crate::parts::draw_book_mark(batch, pal, thumb);
        }
        let key = item.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(thumb, uv, thumb_r, 1.0);
        } else {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }
        r.text(gl, batch, &item.title, 62.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), st.width - 140.0 * d - 2.0 * sh, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let sub = if item.kind == 1 {
            format!("{}{SEP}{} unwatched", counted(item.total_chapters as i64, "episode"), item.unread_count)
        } else {
            format!("{}{SEP}{} unread", counted(item.total_chapters as i64, "chapter"), item.unread_count)
        };
        r.text(gl, batch, &sub, 62.0 * d + sh, y + 50.0 * d, pal.px(Role::RowDesc, d), st.width - 140.0 * d - 2.0 * sh, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        let ticked = st.migrate_selected.contains(&item.id);
        draw_filter_box(batch, pal, st.width - 57.0 * d - sh, y + row_h * 0.5, d, ticked as i32);
    }
    if picked > 0 {
        batch.rect(Rect::new(0.0, bar_top, st.width, st.height - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
        let b = Rect::new(16.0 * d, bar_top + 10.0 * d, st.width - 32.0 * d, 44.0 * d);
        batch.rect(b, Rgba::hex(pal.accent), pill(pal, b.h));
        let lbl = format!("Migrate {}", manga_core::ui::titles_label(picked));
        let lw = r.measure(&lbl, pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
        r.text(gl, batch, &lbl, b.x + (b.w - lw) * 0.5, b.y + 28.0 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.bar), pal.weight(Role::Button));
    }
}

fn draw_bulk_migrate(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    use manga_core::ui::{BulkState, BULK_ROW_H};
    let d = st.density;
    let hb = st.header_bottom();
    let bar_top = st.bulk_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let Some(bulk) = st.bulk.clone() else { return };
    let row_h = BULK_ROW_H * d;
    st.max_scroll = (bulk.items.len() as f32 * row_h - view_h).max(0.0);
    let sh = if pal.round { INSET_SHIFT * d } else { 0.0 };
    let half = (st.width - 72.0 * d - 2.0 * sh) * 0.5;
    let modern = pal.round;
    if modern {
        draw_list_card(batch, pal, d, st.width, hb - st.scroll_y, bulk.items.len(), row_h);
    }
    for (i, it) in bulk.items.iter().enumerate() {
        let y = hb + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > bar_top {
            continue;
        }
        if modern {
            if i > 0 {
                draw_row_divider(batch, pal, d, 0.0, st.width, 46.0, y);
            }
        } else {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(pal.card), 0.0);
        }
        let cy = y + row_h * 0.5;
        let can_tick = matches!(it.state, BulkState::Found { .. } | BulkState::Searching | BulkState::Waiting);
        if can_tick {
            draw_filter_box(batch, pal, 18.0 * d + sh, cy, d, it.include as i32);
        }
        // Old title on the left, what it becomes on the right.
        let lx = 50.0 * d + sh;
        r.text(gl, batch, &it.old.title, lx, cy - 4.0 * d, pal.px(Role::RowTitle, d), half - 8.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let from = st.source_display_name(it.old.source_id);
        r.text(gl, batch, &from, lx, cy + 16.0 * d, pal.px(Role::Meta, d), half - 8.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        draw_chevron_right(batch, lx + half + 4.0 * d, cy, d, Rgba::hex(pal.sub));
        let rx = lx + half + 20.0 * d;
        let rw = st.width - rx - 12.0 * d - sh;
        let (top, bottom, col) = match &it.state {
            BulkState::Waiting => ("Waiting".to_string(), String::new(), pal.sub),
            BulkState::Searching => ("Searching...".to_string(), String::new(), pal.sub),
            BulkState::Found { new, source } => (new.title.clone(), source.clone(), pal.text),
            BulkState::NotFound => ("No match".to_string(), String::new(), pal.error_text),
            BulkState::NoSources(lang) => (
                format!("No {} source installed", manga_core::ui::language_name(lang)),
                String::new(),
                pal.error_text,
            ),
            BulkState::Migrating => ("Moving...".to_string(), String::new(), pal.accent),
            BulkState::Done => ("Moved".to_string(), it.target.as_ref().map(|t| t.title.clone()).unwrap_or_default(), pal.green),
            BulkState::Failed(e) => ("Failed".to_string(), e.clone(), pal.error_text),
        };
        let mut tx = rx;
        if matches!(it.state, BulkState::Searching | BulkState::Migrating) {
            let ph = st.spin_phase();
            tx += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, rx, cy - 9.0 * d);
        }
        r.text(gl, batch, &top, tx, cy - 4.0 * d, pal.px(Role::RowTitle, d), (rw - (tx - rx)).max(20.0 * d), Rgba::hex(col), pal.weight(Role::RowTitle));
        if !bottom.is_empty() {
            r.text(gl, batch, &bottom, rx, cy + 16.0 * d, pal.px(Role::Meta, d), rw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        }
    }

    // Copy | Migrate
    batch.rect(Rect::new(0.0, bar_top, st.width, st.height - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(0.0, bar_top, st.width, d), Rgba::hex(pal.div), 0.0);
    let w = st.width * 0.5 - 24.0 * d;
    let by = bar_top + 10.0 * d;
    batch.outline(Rect::new(16.0 * d, by, w, 44.0 * d), Rgba::hex(pal.accent), pill(pal, 44.0 * d), 1.5 * d);
    batch.rect(Rect::new(st.width * 0.5 + 8.0 * d, by, w, 44.0 * d), Rgba::hex(pal.main), pill(pal, 44.0 * d));
    for (label, x0, col) in [("Copy", 16.0 * d, pal.accent), ("Migrate", st.width * 0.5 + 8.0 * d, if pal.round { pal.on_main } else { pal.bar })] {
        let lw = r.measure(label, pal.px(Role::Button, d), w, pal.weight(Role::Button));
        r.text(gl, batch, label, x0 + (w - lw) * 0.5, by + 27.0 * d, pal.px(Role::Button, d), w, Rgba::hex(col), pal.weight(Role::Button));
    }
}

fn draw_grouped_search(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    is_migrate: bool,
) {
    let pal = palette(st);
    use manga_core::ui::SearchRow;
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    let groups = if is_migrate { st.migrate_results.clone() } else { st.global_results.clone() };
    let query = if is_migrate { st.migrate_query.clone() } else { st.global_query.clone() };
    let top = hb - st.scroll_y;

    let layout = st.search_page_layout(is_migrate);
    let mut bottom = 0.0f32;
    for (ry, rh, row) in layout {
        bottom = ry + rh;
        let y = top + ry;
        if y + rh < hb || y > st.height {
            continue;
        }
        match row {
            SearchRow::Chips if !is_migrate && st.glass_page() => {
                // All sources, Pinned, then the language: grey chips, the chosen scope tinted.
                let labels = ["All sources".to_string(), "Pinned".to_string(), st.lang_chip_text()];
                let chosen = [!st.search_pinned_only, st.search_pinned_only, false];
                for (i, chip) in st.search_scope_chips().into_iter().enumerate() {
                    glass::draw_row_chip(gl, r, batch, pal, d, chip, &labels[i], chosen[i], st.settings.frosted_glass);
                }
            }
            SearchRow::Chips => {
                // The chip fits its words; the summary beside it gives way.
                let lbl = st.lang_chip_text();
                let em = pal.px(Role::Chip, d);
                let lw = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Chip));
                let chip = Rect::new(16.0 * d, y + 8.0 * d, lw + 24.0 * d, 28.0 * d);
                batch.rect(chip, Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, chip.h));
                r.text(gl, batch, &lbl, chip.x + 12.0 * d, y + 26.5 * d, em, lw + d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
                if !groups.is_empty() {
                    let sum = st.search_summary(is_migrate);
                    let sx = chip.x + chip.w + 12.0 * d;
                    r.text(gl, batch, &sum, sx, y + 26.5 * d, pal.px(Role::RowDesc, d), (st.width - 16.0 * d - sx).max(0.0), Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
            }
            SearchRow::Header(i) => {
                let Some(g) = groups.get(i) else { continue };
                r.text(gl, batch, &g.name, 16.0 * d, y + 26.0 * d, pal.px(Role::RowTitle, d), st.width - 80.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !is_migrate {
                    draw_chevron_right(batch, st.width - 24.0 * d, y + 20.0 * d, d, Rgba::hex(pal.sub));
                }
            }
            SearchRow::Carousel(i) => {
                let Some(g) = groups.get(i) else { continue };
                let off = st.search_row_offset(g.source_id);
                for (k, item) in g.items.iter().enumerate() {
                    let x = st.search_card_x(k) - off;
                    let w = st.search_card_w();
                    if x + w < 0.0 || x > st.width {
                        continue;
                    }
                    let cov = Rect::new(x, y + 4.0 * d, w, st.search_cover_h());
                    let cov_r = thumb_r(pal, d, cov.w);
                    batch.rect(cov, Rgba::hex(pal.card), cov_r);
                    let key = item.cover_key();
                    if let Some(uv) = r.icon_uv(&key) {
                        batch.image(cov, uv, cov_r, 1.0);
                    } else {
                        st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
                    }
                    if item.in_library {
                        let tag = Rect::new(x + 4.0 * d, y + 8.0 * d, 62.0 * d, 18.0 * d);
                        batch.rect(tag, Rgba::hex(pal.main), pill(pal, tag.h));
                        r.text(gl, batch, "In library", tag.x + 5.0 * d, tag.y + 13.0 * d, pal.px(Role::Badge, d), tag.w - 8.0 * d, Rgba::hex(if pal.round { pal.on_main } else { pal.bar }), pal.weight(Role::Badge));
                    }
                    draw_wrapped_text(gl, r, batch, &item.title, x, y + 4.0 * d + cov.h + 16.0 * d, pal.px(Role::CoverTitle, d), 15.0 * d, w, 2, Rgba::hex(pal.text), pal.weight(Role::CoverTitle));
                }
            }
            SearchRow::Line(i) => {
                let Some(g) = groups.get(i) else { continue };
                let (status, col) = if g.loading {
                    ("Searching...".to_string(), Rgba::hex(pal.sub))
                } else if let Some(e) = &g.error {
                    (manga_core::ui::search_failure_words(e), Rgba::hex(pal.error_text))
                } else {
                    ("No results".to_string(), Rgba::hex(pal.sub))
                };
                let name_w = (st.width * 0.45).min(220.0 * d);
                r.text(gl, batch, &g.name, 16.0 * d, y + 25.0 * d, pal.px(Role::SectionLabel, d), name_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
                let mut sx = 28.0 * d + name_w;
                if g.loading {
                    let ph = st.spin_phase();
                    sx += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, sx, y + 20.0 * d);
                }
                r.text(gl, batch, &status, sx, y + 25.0 * d, pal.px(Role::RowDesc, d), (st.width - sx - 16.0 * d).max(20.0 * d), col, pal.weight(Role::RowDesc));
            }
        }
    }

    if groups.is_empty() {
        let msg = if query.trim().is_empty() {
            "Search every source"
        } else if !is_migrate && st.search_pinned_only {
            "No pinned sources yet"
        } else {
            "No installed sources to search"
        };
        let mw = r.measure(msg, pal.px(Role::Body, d), st.width, pal.weight(Role::Body));
        r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.4, pal.px(Role::Body, d), st.width, Rgba::hex(pal.sub), pal.weight(Role::Body));
    }
    st.max_scroll = (bottom + 24.0 * d - view_h).max(0.0);
}

fn draw_manga_detail(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let Some(m) = st.detail_manga.clone() else { return };
    let visible_chs = st.visible_detail_chapters();
    let two_pane = st.detail_is_two_pane();
    let left_w = if two_pane { st.detail_left_pane_w() } else { st.width };

    // Helper to draw the 1:1 Mihon Manga Info section (Cover + Copyable Title/Author + 4-Icon Action Bar + Synopsis + Genre Chips)
    // Returns the bottom Y (in local un-scrolled info coordinates) of the info block.
    let info_y0 = if two_pane { hb } else { hb - st.scroll_y };

    // Subtle Dark Holo backdrop behind hero header
    if !pal.round {
        batch.rect(Rect::new(0.0, info_y0, left_w, 174.0 * d), Rgba::hex(pal.surface_lo), 0.0);
    }

    let cov = Rect::new(16.0 * d, info_y0 + 14.0 * d, 102.0 * d, 150.0 * d);
    let cov_r = pal.r_cover * d;
    batch.rect(cov, Rgba::hex(pal.card), cov_r);
    let key = m.cover_key();
    if let Some(uv) = r.icon_uv(&key) {
        batch.image(cov, uv, cov_r, 1.0);
    } else {
        st.request_cover_if_needed(m.source_id, &key, &m.thumbnail_url);
    }

    let tx = 132.0 * d;
    let tw = (left_w - tx - 16.0 * d).max(60.0);
    let title_lines = draw_wrapped_text(gl, r, batch, &m.title, tx, info_y0 + 34.0 * d, pal.px(Role::Heading, d), 21.0 * d, tw, 3, Rgba::hex(pal.text), pal.weight(Role::Heading));
    let mut meta_y = info_y0 + 38.0 * d + title_lines as f32 * 21.0 * d;
    // The author's names: each opens the "search for this" list.
    st.detail_author_names.clear();
    let names = manga_core::ui::author_names(&m.author);
    if !names.is_empty() {
        draw_person_icon(batch, tx + 5.0 * d, meta_y - 4.0 * d, d, Rgba::hex(pal.sub));
        let (em, weight) = (pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        let (nx, room) = (tx + 15.0 * d, (tw - 15.0 * d).max(30.0));
        let sep = r.measure(", ", em, room, weight);
        let spans = manga_core::ui::lay_out_names(&names, &mut |t| r.measure(t, em, room, weight), sep, room);
        for (i, sp) in spans.iter().enumerate() {
            r.text(gl, batch, &sp.name, nx + sp.x, meta_y, em, sp.w, Rgba::hex(pal.accent), weight);
            if i + 1 < spans.len() {
                r.text(gl, batch, ",", nx + sp.x + sp.w, meta_y, em, 12.0, Rgba::hex(pal.sub), weight);
            }
            st.detail_author_names.push((Rect::new(nx + sp.x, meta_y - 15.0 * d, sp.w, 22.0 * d), sp.name.clone()));
        }
        meta_y += 20.0 * d;
    }
    let src_name = st.source_display_name(m.source_id);
    let status = m.status_line(&src_name, SEP);
    r.text(gl, batch, &status, tx, meta_y, pal.px(Role::Chip, d), tw, Rgba::hex(pal.accent), pal.weight(Role::Chip));
    let _ = meta_y;

    // In library | Download | More
    let act_y = info_y0 + 180.0 * d;
    let act_h = 58.0 * d;
    for (b, kind) in st.title_action_buttons() {
        let cx = b.x + b.w * 0.5;
        let iy = b.y + 20.0 * d;
        let open = match kind {
            TitleButton::Download => st.title_menu == Some(TitleMenu::Download),
            TitleButton::More => st.title_menu == Some(TitleMenu::More),
            TitleButton::Library => false,
        };
        let col = match kind {
            TitleButton::Library if !m.in_library => Rgba::hex(pal.sub),
            _ => Rgba::hex(pal.accent),
        };
        if open {
            batch.rect(Rect::new(b.x + 6.0 * d, b.y, b.w - 12.0 * d, b.h), Rgba::hex(pal.accent).with_alpha(0.14), if pal.round { 16.0 * d } else { 0.0 });
        }
        let lbl = match kind {
            TitleButton::Library => {
                draw_heart_icon(batch, cx, iy, d, col, m.in_library);
                if m.in_library { "In library" } else { "Add to library" }
            }
            TitleButton::Download => {
                draw_menu_icon(batch, pal, cx, iy, d, MenuIcon::Download, col);
                "Download"
            }
            TitleButton::More => {
                for k in [-1.0f32, 0.0, 1.0] {
                    batch.circle(cx + k * 7.0 * d, iy, 2.4 * d, col);
                }
                "More"
            }
        };
        let lw = r.measure(lbl, pal.px(Role::Button, d), b.w - 4.0 * d, pal.weight(Role::Button));
        r.text(gl, batch, lbl, cx - lw * 0.5, b.y + 46.0 * d, pal.px(Role::Button, d), b.w - 4.0 * d, col, pal.weight(Role::Button));
    }

    batch.rect(Rect::new(16.0 * d, act_y + act_h, left_w - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);

    // Expandable + Copyable Synopsis / Description
    let mut cur_local = 248.0 * d;
    if !m.description.trim().is_empty() {
        let max_lines = if two_pane { 12 } else if st.detail_desc_expanded { 14 } else { 3 };
        let desc_lines = draw_wrapped_text(
            gl,
            r,
            batch,
            m.description.trim(),
            16.0 * d,
            info_y0 + cur_local + 14.0 * d,
            pal.px(Role::RowDesc, d),
            17.0 * d,
            left_w - 32.0 * d,
            max_lines,
            Rgba::hex(pal.sub),
            pal.weight(Role::RowDesc),
        );
        cur_local += desc_lines as f32 * 17.0 * d + 10.0 * d;
        // Show More/Less (folded) + Copy Synopsis pill
        if !two_pane {
            let exp_lbl = if st.detail_desc_expanded { "▲ Show less" } else { "▼ Show more" };
            r.text(gl, batch, exp_lbl, 16.0 * d, info_y0 + cur_local + 13.0 * d, pal.px(Role::SectionLabel, d), 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        }
        let cp_lbl = "Copy text";
        let cp_w = r.measure(cp_lbl, pal.px(Role::Chip, d), 118.0 * d, pal.weight(Role::Chip)) + 14.0 * d;
        let cp_x = left_w - cp_w - 16.0 * d;
        batch.rect(Rect::new(cp_x, info_y0 + cur_local - 1.0 * d, cp_w, 22.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), pill(pal, 22.0 * d));
        r.text(gl, batch, cp_lbl, cp_x + 7.0 * d, info_y0 + cur_local + 14.0 * d, pal.px(Role::Chip, d), cp_w - 8.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
        cur_local += 28.0 * d;
    }
    st.detail_desc_bottom_y = cur_local;

    // The tags: the first row while the description is folded (two on a computer's wide page)
    // with "+N" for the rest; every tag once it is open. Each opens the "search for this" list.
    st.detail_genre_chips.clear();
    st.detail_genre_more = None;
    st.detail_genre_less = None;
    let tags = manga_core::ui::tag_words(&m.genre);
    if !tags.is_empty() {
        let (em, weight) = (pal.px(Role::Chip, d), pal.weight(Role::Chip));
        let area_w = (left_w - 32.0 * d).max(1.0);
        let widths: Vec<f32> = tags.iter().map(|t| r.measure(t, em, 140.0 * d, weight) + 16.0 * d).collect();
        let max_rows = if st.detail_desc_expanded { usize::MAX } else if two_pane && st.desktop { 2 } else { 1 };
        let plus_w = |n: usize, r: &mut Renderer| r.measure(&format!("+{n}"), em, 140.0 * d, weight) + 16.0 * d;
        let (mut rects, plus, mut rows) = manga_core::ui::fold_chips(&widths, area_w, max_rows, &mut |n| plus_w(n, r), d);
        // Open, after a fold: "Show less" follows the last tag.
        let was_folded = st.detail_desc_expanded && manga_core::ui::fold_chips(&widths, area_w, if two_pane && st.desktop { 2 } else { 1 }, &mut |n| plus_w(n, r), d).1.is_some();
        let mut less_rel = None;
        if was_folded {
            let mut w2 = widths.clone();
            w2.push(r.measure(manga_core::ui::SHOW_LESS, em, 140.0 * d, weight) + 16.0 * d);
            let (all2, _, rows2) = manga_core::ui::fold_chips(&w2, area_w, usize::MAX, &mut |n| plus_w(n, r), d);
            less_rel = all2.last().copied();
            rows = rows2;
            rects.truncate(widths.len());
        }
        let gy0 = cur_local + 4.0 * d;
        let row_step = manga_core::ui::GENRE_ROW_DP * d;
        let place = |rel: Rect| Rect::new(16.0 * d + rel.x, info_y0 + gy0 + (rel.y / row_step).round() * 30.0 * d, rel.w, 24.0 * d);
        let chip = |rect: Rect, label: &str, r: &mut Renderer, batch: &mut Batch| {
            batch.rect(rect, Rgba::hex(pal.card), pill(pal, rect.h));
            batch.outline(rect, Rgba::hex(pal.accent).with_alpha(0.32), pill(pal, rect.h), 1.0 * d);
            r.text(gl, batch, label, rect.x + 8.0 * d, rect.y + 16.0 * d, em, rect.w - 10.0 * d, Rgba::hex(pal.text), weight);
        };
        for (rel, tag) in rects.iter().zip(&tags) {
            let rect = place(*rel);
            chip(rect, tag, r, batch);
            st.detail_genre_chips.push((rect, tag.clone()));
        }
        if let Some((rel, n)) = plus {
            let rect = place(rel);
            chip(rect, &format!("+{n}"), r, batch);
            st.detail_genre_more = Some((rect, n));
        }
        if let Some(rel) = less_rel {
            let rect = place(rel);
            chip(rect, manga_core::ui::SHOW_LESS, r, batch);
            st.detail_genre_less = Some(rect);
        }
        cur_local = gy0 + (rows.saturating_sub(1)) as f32 * 30.0 * d + 34.0 * d;
    }

    // Chapters Pane (Right pane on unfolded Fold, stacked below info on folded phone!)
    let ch_h = 60.0 * d;
    let (ch_x, ch_w, ch_hdr_screen_y, ch_list_top_y, ch_clip_top) = if two_pane {
        batch.rect(Rect::new(left_w, hb, d, view_h + st.bot_ins), Rgba::hex(pal.div), 0.0);
        let list_view_h = (view_h - 48.0 * d).max(1.0);
        let lines = visible_chs.len().div_ceil(st.title_cols().0.max(1));
        st.max_scroll = (lines as f32 * ch_h + 96.0 * d - list_view_h).max(0.0);
        (left_w + d, st.width - left_w - d, hb, hb + 48.0 * d - st.scroll_y, hb + 48.0 * d)
    } else {
        let hdr_local = cur_local.max(manga_core::ui::DETAIL_CH_HDR_MIN * d);
        st.detail_ch_hdr_y = hdr_local;
        let total_h = hdr_local + 48.0 * d + visible_chs.len() as f32 * ch_h + 96.0 * d;
        st.max_scroll = (total_h - view_h).max(0.0);
        (0.0, st.width, info_y0 + hdr_local, info_y0 + hdr_local + 48.0 * d, hb)
    };

    if let Some(err) = st.detail_error.as_ref() {
        if st.detail_chapters.is_empty() {
            r.text(gl, batch, err, ch_x + 16.0 * d, ch_list_top_y + 24.0 * d, pal.px(Role::RowDesc, d), ch_w - 32.0 * d, Rgba::hex(pal.red), pal.weight(Role::RowDesc));
        }
    }

    let modern = pal.round;
    if modern && !visible_chs.is_empty() {
        // The chapters sit in one rounded card.
        let inset = CARD_INSET * d;
        batch.rect(Rect::new(ch_x + inset, ch_list_top_y, ch_w - 2.0 * inset, visible_chs.len() as f32 * ch_h - d), Rgba::hex(pal.card), pal.r_card * d);
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    // A computer's right pane flows the rows into columns: row `row` has a cell of its own.
    let wide_cols = two_pane && st.title_cols().0 > 1;
    for (row, ch) in visible_chs.iter().enumerate() {
        let (ch_x, ch_w, rel) = if wide_cols { st.classic_chapter_cell(row) } else { (ch_x, ch_w, row as f32 * ch_h) };
        let cy = ch_list_top_y + rel;
        if cy + ch_h < ch_clip_top || cy > st.height {
            continue;
        }
        let picked = st.chapter_is_selected(ch.id);
        if modern {
            if picked {
                batch.rect(Rect::new(ch_x + 10.0 * d + sh, cy + 2.0 * d, ch_w - 20.0 * d - 2.0 * sh, ch_h - 5.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), 14.0 * d);
            }
            if row > 0 {
                batch.rect(Rect::new(ch_x + 22.0 * d + sh, cy - d, ch_w - 44.0 * d - 2.0 * sh, d), Rgba::hex(pal.row_div), 0.0);
            }
        } else {
            batch.rect(Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(bg(st)), 0.0);
            if picked {
                batch.rect(Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(pal.accent).with_alpha(0.16), 0.0);
            }
            batch.rect(Rect::new(ch_x + 16.0 * d, cy + ch_h - d, ch_w - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
        }
        if !ch.read {
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + 20.0 * d, 6.0 * d, 6.0 * d), Rgba::hex(pal.accent), pill(pal, 6.0 * d));
        }
        let tc = if ch.read { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
        let nx = if ch.read { ch_x + 16.0 * d + sh } else { ch_x + 28.0 * d + sh };
        let selecting = st.selecting_chapters();
        let tl_circle = st.shows_translate_circle() && !selecting;
        let text_max_w = ((ch_x + ch_w) - nx - if tl_circle { 112.0 } else { 64.0 } * d).max(60.0);
        r.text(gl, batch, &ch.name, nx, cy + 27.0 * d, pal.px(Role::RowTitle, d), text_max_w, tc, pal.weight(Role::RowTitle));
        let mut sub = String::new();
        let anime_row = st.detail_manga.as_ref().is_some_and(|m| m.kind == 1);
        if st.sharpening_chapters.contains(&ch.id) {
            sub.push_str("Downloaded · Sharpening...");
        } else if !ch.downloaded_path.is_empty() {
            sub.push_str("Downloaded");
        } else if anime_row && let Some(&(done, total)) = st.downloading_chapters.get(&ch.id) {
            sub.push_str(&AppState::episode_download_text(done, total).1);
        } else {
            // Waiting, downloading or didn't finish, in words, as the Modern rows say it.
            st.chapter_status(ch).write_words_if_download(&mut sub);
        }
        let tl_text = if tl_circle { st.chapter_translate_text(ch) } else { None };
        if let Some(t) = tl_text.as_deref() {
            if !sub.is_empty() {
                sub.push_str(SEP);
            }
            sub.push_str(t);
        }
        let group = manga_core::ui::shown_scanlator(&ch.scanlator);
        if !group.is_empty() {
            if !sub.is_empty() {
                sub.push_str(SEP);
            }
            sub.push_str(group);
        }
        if ch.last_page_read > 0 && !ch.read {
            if !sub.is_empty() {
                sub.push_str(SEP);
            }
            sub.push_str(&format!("Page {}", ch.last_page_read + 1));
        }
        let watched_frac = AppState::episode_progress(ch);
        if watched_frac.is_some() {
            if !sub.is_empty() {
                sub.push_str(SEP);
            }
            sub.push_str(&format!("Stopped at {} of {}", fmt_ms(ch.position_ms), fmt_ms(ch.duration_ms)));
        }
        if let Some(frac) = watched_frac {
            let bw = ch_w - 32.0 * d - 2.0 * sh;
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + ch_h - 3.0 * d, bw, 2.5 * d), Rgba::hex(pal.track).with_alpha(pal.track_alpha), 0.0);
            batch.rect(Rect::new(ch_x + 16.0 * d + sh, cy + ch_h - 3.0 * d, bw * frac.max(0.02), 2.5 * d), Rgba::hex(pal.accent), 0.0);
        }
        if !sub.is_empty() {
            let sub_col = if !ch.downloaded_path.is_empty() { Rgba::hex(pal.green) } else { Rgba::hex(pal.sub) };
            r.text(gl, batch, &sub, nx, cy + 47.0 * d, pal.px(Role::RowDesc, d), text_max_w, sub_col, pal.weight(Role::RowDesc));
        }

        let btn_cx = ch_x + ch_w - 30.0 * d;
        let btn_cy = cy + ch_h * 0.5;
        if selecting {
            // A tick box in place of the download button.
            if picked {
                draw_check_circle_icon(batch, btn_cx, btn_cy, d, Rgba::hex(pal.accent));
            } else {
                let b = Rect::new(btn_cx - 10.5 * d, btn_cy - 10.5 * d, 21.0 * d, 21.0 * d);
                batch.outline(b, Rgba::hex(pal.sub), 10.5 * d, 1.6 * d);
            }
        } else {
            // One end glyph for the chapter's download state, as the Modern rows have.
            crate::title_draw::draw_end_glyph(batch, pal, d, st.chapter_end(ch), btn_cx, btn_cy);
            if let Some(&(done, total)) = st.downloading_chapters.get(&ch.id)
                && total > 0
            {
                let frac = (done as f32 / total as f32).clamp(0.05, 1.0);
                batch.rect(Rect::new(ch_x + 16.0 * d, cy + ch_h - 3.0 * d, (ch_w - 32.0 * d) * frac, 2.5 * d), Rgba::hex(pal.accent), 0.0);
            }
        }
        if tl_circle {
            draw_translate_circle(gl, r, batch, st, ch, btn_cx - 48.0 * d, btn_cy, d, tl_text.as_deref());
        }
    }

    // Draw Chapters Header bar (pinned at top of right pane on unfolded Fold!)
    batch.rect(Rect::new(ch_x, ch_hdr_screen_y, ch_w, 48.0 * d), Rgba::hex(bg(st)), 0.0);
    if !pal.round {
        batch.rect(Rect::new(ch_x, ch_hdr_screen_y + 47.0 * d, ch_w, d), Rgba::hex(pal.div), 0.0);
    }
    let dedup_count = if st.settings.dedup_chapters {
        st.deduped_detail_chapters().len()
    } else {
        st.detail_chapters.len()
    };
    let sec_title = if st.detail_loading && st.detail_chapters.is_empty() {
        format!("Loading {}...", st.detail_unit_plural())
    } else if st.detail_unread_only {
        format!("{} {}", visible_chs.len(), if st.detail_unit_plural() == "episodes" { "unwatched" } else { "unread" })
    } else {
        counted(dedup_count as i64, st.detail_unit_plural().trim_end_matches('s'))
    };
    if let Some(fb) = st.detail_filter_button() {
        // A phone: one "Filter & sort" button, lit when something isn't the usual.
        let fb = Rect::new(fb.x, ch_hdr_screen_y + 6.0 * d, fb.w, fb.h);
        r.text(gl, batch, &sec_title, ch_x + 16.0 * d, ch_hdr_screen_y + 30.0 * d, pal.px(Role::RowTitle, d), (fb.x - ch_x - 24.0 * d).max(60.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if st.detail_loading && st.detail_chapters.is_empty() {
            // The words say it is loading: the small indicator turns after them.
            let room = (fb.x - ch_x - 24.0 * d).max(60.0);
            let tw = r.measure(&sec_title, pal.px(Role::RowTitle, d), room, pal.weight(Role::RowTitle)).min(room);
            let ph = st.spin_phase();
            draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ch_x + 16.0 * d + tw + 8.0 * d, ch_hdr_screen_y + 24.0 * d);
        }
        let lit = st.detail_filter_active() || st.title_menu == Some(TitleMenu::Filter);
        let col = if lit { pal.accent } else { pal.sub };
        batch.rect(fb, Rgba::hex(col).with_alpha(if lit { 0.22 } else { 0.10 }), pill(pal, fb.h));
        let lbl = "Filter & sort";
        let lw = r.measure(lbl, pal.px(Role::Button, d), fb.w - 4.0 * d, pal.weight(Role::Button));
        r.text(gl, batch, lbl, fb.x + (fb.w - lw) * 0.5, ch_hdr_screen_y + 28.5 * d, pal.px(Role::Button, d), fb.w - 4.0 * d, Rgba::hex(col), pal.weight(Role::Button));
    } else {
        let chips_left = st.detail_chip(0).0;
        r.text(gl, batch, &sec_title, ch_x + 16.0 * d, ch_hdr_screen_y + 30.0 * d, pal.px(Role::RowTitle, d), (chips_left - ch_x - 24.0 * d).max(60.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if st.detail_loading && st.detail_chapters.is_empty() {
            // The words say it is loading: the small indicator turns after them.
            let room = (chips_left - ch_x - 24.0 * d).max(60.0);
            let tw = r.measure(&sec_title, pal.px(Role::RowTitle, d), room, pal.weight(Role::RowTitle)).min(room);
            let ph = st.spin_phase();
            draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ch_x + 16.0 * d + tw + 8.0 * d, ch_hdr_screen_y + 24.0 * d);
        }
        // Hide repeats, unread only, sort: lit while on.
        let on = [st.settings.dedup_chapters, st.detail_unread_only, true];
        for (i, lit) in on.into_iter().enumerate() {
            let (cx, cw) = st.detail_chip(i);
            let col = if lit { pal.accent } else { pal.sub };
            let alpha = if i == 2 { 0.16 } else if lit { 0.22 } else { 0.10 };
            batch.rect(Rect::new(cx, ch_hdr_screen_y + 6.0 * d, cw, 36.0 * d), Rgba::hex(col).with_alpha(alpha), pill(pal, 36.0 * d));
            let lbl = st.detail_chip_label(i);
            let lw = r.measure(lbl, pal.px(Role::Button, d), cw - 4.0 * d, pal.weight(Role::Button));
            r.text(gl, batch, lbl, cx + (cw - lw) * 0.5, ch_hdr_screen_y + 28.5 * d, pal.px(Role::Button, d), cw - 4.0 * d, Rgba::hex(col), pal.weight(Role::Button));
        }
    }

    // Floating Dark Holo RESUME / START Action Button
    if let Some(fab) = st.detail_fab_rect() {
        if two_pane {
            // Under the cover, on a strip of the panel's own colour so long text above stops short of it.
            let strip = Rect::new(0.0, fab.y - 12.0 * d, left_w, st.height - fab.y + 12.0 * d);
            batch.rect(strip, Rgba::hex(bg(st)), 0.0);
        }
        if !two_pane {
            // A phone: docked along the bottom, the list stops above it.
            batch.rect(Rect::new(0.0, fab.y, st.width, st.height - fab.y), Rgba::hex(bg(st)), 0.0);
        }
        let b = if two_pane { fab } else { Rect::new(12.0 * d, fab.y + 4.0 * d, fab.w - 24.0 * d, fab.h - 8.0 * d) };
        batch.rect(b, Rgba::hex(pal.accent), (pal.r_button * d).min(b.h * 0.5));
        let (start, end) = st.detail_fab_label_parts();
        let room = b.w - 24.0 * d;
        let flbl = r.shorten_keeping_end(&start, &end, pal.px(Role::Button, d), room, pal.weight(Role::Button));
        let flw = r.measure(&flbl, pal.px(Role::Button, d), room, pal.weight(Role::Button));
        r.text(gl, batch, &flbl, b.x + (b.w - flw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), room, Rgba::hex(pal.on_main), pal.weight(Role::Button));
    }

    match st.title_body() {
        manga_core::ui::TitleBody::Loading => {
            // Grey bars where the chapters will be, while they load.
            let t = Rgba::hex(pal.track).with_alpha(pal.track_alpha);
            for k in 0..4 {
                let y = ch_list_top_y + k as f32 * ch_h;
                batch.rect(Rect::new(ch_x + 16.0 * d, y + 14.0 * d, ch_w * 0.5, 14.0 * d), t, 0.0);
                batch.rect(Rect::new(ch_x + 16.0 * d, y + 36.0 * d, ch_w * 0.3, 10.0 * d), t, 0.0);
            }
        }
        manga_core::ui::TitleBody::Failed => {
            batch.rect(Rect::new(0.0, hb, st.width, (st.height - hb).max(0.0)), Rgba::hex(bg(st)), 0.0);
            crate::title_draw::draw_failed(gl, r, batch, st, pal);
        }
        manga_core::ui::TitleBody::Content => {}
    }

    if st.title_menu.is_some() && st.dl_sheet().is_none() {
        draw_title_menu(gl, r, batch, st);
    }

    draw_selection_bar(gl, r, batch, st);

    // Pull to refresh: a circle follows the finger, filling as it nears the
    // point where letting go refreshes, then spins while the refresh runs.
    let pull = st.pull_dist;
    if pull > 0.0 || st.detail_loading {
        let hb = st.header_bottom();
        let thr = st.pull_threshold();
        let cx = st.width * 0.5;
        let cy = if pull > 0.0 { hb + pull.min(thr * 1.5) - 4.0 * d } else { hb + 36.0 * d };
        let dia = crate::loading::LARGE_DP * d;
        if pull > 0.0 {
            crate::loading::draw_pull_ring(batch, pal, pull / thr, cx, cy, dia);
        } else {
            let ph = st.spin_phase();
            draw_spinner(batch, pal, &mut st.indicator_drawn, ph, cx, cy, dia);
        }
    }
}

/// Modern's repositories page: a field row to paste an address into, then one card with a row
/// per list (its name, its address, what it holds) and grey Refresh and Remove buttons.
fn draw_repos_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, top: f32, view_h: f32) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
    if let Some(p) = st.repo_paste_rect() {
        glass::draw_paste_field(gl, r, batch, pal, d, p, &[st.paste_field_words(false).as_str()]);
    }
    let list = st.repo_list_rect();
    let label_y = st.repo_label_y();
    if st.repos.is_empty() {
        batch.rect(list, Rgba::hex(pal.card), pal.r_card * d);
        r.text(gl, batch, "No lists yet", list.x + 16.0 * d, list.y + list.h * 0.5 + 5.5 * d, pal.px(Role::RowDesc, d), list.w - 32.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    } else {
        glass::draw_label(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, "Your lists");
        batch.rect(list, Rgba::hex(pal.card), pal.r_card * d);
    }
    for i in 0..st.repos.len() {
        let c = st.repo_card_rect(i);
        if c.y + c.h < top || c.y > top + view_h {
            continue;
        }
        let repo = st.repos[i].clone();
        if i > 0 {
            draw_row_divider(batch, pal, d, cx, cw, 16.0, c.y);
        }
        let tw = c.w - 32.0 * d;
        // The name's first baseline is set from its own size, so its tallest letters stand 16 dp under the top in either look.
        let name_em = pal.px(Role::RowTitle, d);
        r.text(gl, batch, &manga_core::ui::repo_label(&repo.url), c.x + 16.0 * d, c.y + (gp::TEXT_CARD_PAD_DP * d + gp::TALL_LETTER_EM * name_em), name_em, tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &repo.url, c.x + 16.0 * d, c.y + (gp::TEXT_CARD_BASELINE_DP + gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let count = st.repo_extension_count(&repo);
        let kind = st.repo_kind_label(&repo);
        let info = if count == 0 { "Loading extensions...".to_string() } else { format!("{kind}{SEP}{count} extensions") };
        let mut ix = c.x + 16.0 * d;
        if count == 0 {
            let ph = st.spin_phase();
            ix += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ix, c.y + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP - 5.0) * d);
        }
        r.text(gl, batch, &info, ix, c.y + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), (tw - (ix - c.x - 16.0 * d)).max(20.0 * d), Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let (rf, rm) = (st.repo_refresh_rect(i), st.repo_remove_rect(i));
        let pending = st.repo_remove_pending(repo.id);
        let again = says(st, "Tap again");
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rf, "Refresh", ButtonKind::Quiet, false);
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rm, if pending { again.as_str() } else { "Remove" }, ButtonKind::Quiet, true);
        if pending {
            batch.outline(rm, Rgba::hex(pal.error_text), pill(pal, rm.h), 1.5 * d);
        }
    }
    st.max_scroll = (st.repos_content_h() - view_h).max(0.0);
    if st.repo_remove_armed.is_some_and(|(id, _)| st.repo_remove_pending(id)) {
        st.spinner_drawn = true; // keep redrawing so "Tap again" times out on screen
    }
}

/// Settings > Browse > Extension repositories: one card per repo with its address,
/// how many extensions it lists, and Refresh / Remove (Remove needs a second tap).
fn draw_repos_body(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, top: f32, view_h: f32) {
    if st.repos_glass() {
        return draw_repos_glass(gl, r, batch, st, top, view_h);
    }
    let pal = palette(st);
    let d = st.density;
    if st.repos.is_empty() {
        let c = st.repo_card_rect(0);
        batch.rect(Rect::new(c.x, c.y, c.w, 56.0 * d), Rgba::hex(pal.card), pal.r_card * d);
        r.text(gl, batch, &says(st, "No repositories yet"), c.x + 12.0 * d, c.y + 33.0 * d, pal.px(Role::RowDesc, d), c.w - 24.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        st.max_scroll = 0.0;
        return;
    }
    let n = st.repos.len();
    for i in 0..n {
        let c = st.repo_card_rect(i);
        if c.y + c.h < top || c.y > top + view_h {
            continue;
        }
        let repo = st.repos[i].clone();
        batch.rect(c, Rgba::hex(pal.card), pal.r_card * d);
        let tw = c.w - 24.0 * d;
        r.text(gl, batch, &manga_core::ui::repo_label(&repo.url), c.x + 12.0 * d, c.y + 24.0 * d, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &repo.url, c.x + 12.0 * d, c.y + 44.0 * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let count = st.repo_extension_count(&repo);
        let kind = st.repo_kind_label(&repo);
        let info = if count == 0 { "Loading extensions...".to_string() } else { format!("{kind}{SEP}{count} extensions") };
        let rf = st.repo_refresh_rect(i);
        // The status has the whole width of the card, on its own line.
        let mut ix = c.x + 12.0 * d;
        if count == 0 {
            let ph = st.spin_phase();
            ix += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ix, c.y + 61.0 * d);
        }
        r.text(gl, batch, &info, ix, c.y + 66.0 * d, pal.px(Role::Chip, d), (tw - (ix - c.x - 12.0 * d)).max(20.0 * d), Rgba::hex(pal.sub), pal.weight(Role::Chip));
        let rm = st.repo_remove_rect(i);
        let pending = st.repo_remove_pending(repo.id);
        let again = says(st, "Tap again");
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rf, "Refresh", ButtonKind::Tinted, false);
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rm, if pending { again.as_str() } else { "Remove" }, ButtonKind::Quiet, true);
        if pending {
            batch.outline(rm, Rgba::hex(pal.error_text), pill(pal, rm.h), 1.5 * d);
        }
    }
    let last = st.repo_card_rect(n - 1);
    let content_h = last.y + last.h + st.scroll_y - top + 16.0 * d;
    st.max_scroll = (content_h - view_h).max(0.0);
    if st.repo_remove_armed.is_some_and(|(id, _)| st.repo_remove_pending(id)) {
        st.spinner_drawn = true; // keep redrawing so "TAP AGAIN" times out on screen
    }
}

fn draw_extensions_body(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    top: f32,
    view_h: f32,
) {
    let pal = palette(st);
    let d = st.density;
    let cx = st.content_left();
    let cw = st.content_width();
    let y0 = top - st.scroll_y;
    // Rows may go up under the scrolled header.
    let cull = if st.rows_under_header() { 0.0 } else { top };

    let missing = st.missing_extensions();
    let updates = st.extension_updates();
    let mut hdr_y = y0;
    for (ry, rh, row) in st.ext_top_rows() {
        let y = y0 + ry;
        match row {
            ExtRow::RepoCard => {
                glass::draw_paste_field(gl, r, batch, pal, d, Rect::new(cx + 16.0 * d, y, cw - 32.0 * d, rh), &[st.paste_field_words(true).as_str(), st.paste_field_words(false).as_str()]);
            }
            ExtRow::Chips => {
                let chip_w = (cw - 32.0 * d) / EXT_CHIPS.len() as f32;
                for (ci, chip) in EXT_CHIPS.iter().enumerate() {
                    let chip_x = cx + 16.0 * d + ci as f32 * chip_w;
                    let active = st.ext_lang_filter == *chip;
                    let mut pill_ink = None;
                    if pal.round {
                        // Modern: a pill each, the chosen one filled.
                        let c = Rect::new(chip_x + 2.0 * d, y + 2.0 * d, chip_w - 4.0 * d, 32.0 * d);
                        pill_ink = Some(glass::draw_choice_pill(batch, pal, d, c, active));
                    } else {
                        let bg = if active { Rgba::hex(pal.accent).with_alpha(0.24) } else { Rgba::hex(pal.card) };
                        batch.rect(Rect::new(chip_x + 2.0 * d, y, chip_w - 4.0 * d, 36.0 * d), bg, 0.0);
                        if active {
                            batch.rect(Rect::new(chip_x + 2.0 * d, y + 34.0 * d, chip_w - 4.0 * d, 2.0 * d), Rgba::hex(pal.accent), 0.0);
                        }
                    }
                    let lbl = st.ext_chip_label(chip);
                    let lbl_w = r.measure(&lbl, pal.px(Role::Chip, d), chip_w - 6.0 * d, pal.weight(Role::Chip));
                    let col = pill_ink.unwrap_or(if active { Rgba::hex(pal.accent) } else { Rgba::hex(pal.sub) });
                    r.text(gl, batch, &lbl, chip_x + (chip_w - lbl_w).max(2.0 * d) * 0.5, y + 22.5 * d, pal.px(Role::Chip, d), chip_w - 6.0 * d, col, pal.weight(Role::Chip));
                }
            }
            ExtRow::Updates | ExtRow::Missing | ExtRow::Summary if st.glass_page() => {
                // One summary row: a puzzle, two lines, and the one action.
                let n_up = updates.len();
                let n_need = missing.len();
                let (title, sub, label) = if row == ExtRow::Summary {
                    let n = st.repo_extensions.iter().filter(|e| e.kind == st.kind() && e.installed_code > 0).count();
                    if n == 0 { ("None installed".to_string(), String::new(), "") } else { ("Up to date".to_string(), format!("{n} installed"), "") }
                } else if n_up > 0 {
                    let t = format!("{n_up} update{} ready", if n_up == 1 { "" } else { "s" });
                    let s2 = if n_need > 0 {
                        format!("{n_need} site{} your library needs {} installed", if n_need == 1 { "" } else { "s" }, if n_need == 1 { "isn't" } else { "aren't" })
                    } else {
                        updates.iter().take(3).map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
                    };
                    (t, s2, "Update all")
                } else {
                    let total: usize = missing.iter().map(|(_, c)| *c).sum();
                    (
                        format!("{n_need} site{} to install", if n_need == 1 { "" } else { "s" }),
                        format!("{} can't open yet", manga_core::ui::titles_label(total)),
                        "Install all",
                    )
                };
                let card = Rect::new(cx + PAGE_INSET * d, y, cw - 2.0 * PAGE_INSET * d, rh);
                batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
                // The icon and the words stand where a row's do (the shared row grid).
                // The puzzle sits in a tile like the list's letter tiles, so the two columns line up.
                let g = gp::row_grid(card, gp::RowLead::Slot, gp::RowEnd::None, d);
                let lead = g.lead.unwrap_or_default();
                let tile = Rect::new(lead.x, y + (rh - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
                batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.18), gp::INNER_R_DP * d);
                glass::draw_lead_icon(batch, LineIcon::Puzzle, tile.x + tile.w * 0.5 - 11.0 * d, tile.y + tile.h * 0.5, 22.0 * d, Rgba::hex(pal.accent));
                let b = st.ext_banner_button(y);
                let tx = g.text_x;
                let tw = b.x - tx - 10.0 * d;
                // A card with one line has it centred beside the icon.
                // The name's tallest letters stand 16 dp under the top in either look (its size sets the baseline).
                let title_y = if sub.is_empty() { label_baseline(y, rh, pal.px(Role::RowTitle, d)) } else { y + gp::TEXT_CARD_PAD_DP * d + gp::TALL_LETTER_EM * pal.px(Role::RowTitle, d) };
                r.text(gl, batch, &title, tx, title_y, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !sub.is_empty() {
                    // One line, cut with "…" when the names are many: a second line would not fit the card.
                    r.text(gl, batch, &sub, tx, y + gp::SUMMARY_SUB_BASE_DP * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                }
                if !label.is_empty() {
                    crate::parts::draw_nested_button(gl, r, batch, pal, d, b, label, ButtonKind::Tinted, false);
                }
            }
            ExtRow::Summary => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                batch.rect(Rect::new(bx, y, bw, rh), Rgba::hex(pal.card), pal.r_card.min(rh / d * 0.5) * d);
                let n = st.repo_extensions.iter().filter(|e| e.kind == st.kind() && e.installed_code > 0).count();
                let (title, sub) = if n == 0 { ("None installed".to_string(), String::new()) } else { ("Up to date".to_string(), format!("{n} installed")) };
                let title_y = if sub.is_empty() { label_baseline(y, rh, pal.px(Role::RowTitle, d)) } else { y + 23.0 * d };
                r.text(gl, batch, &title, bx + 14.0 * d, title_y, pal.px(Role::RowTitle, d), bw - 28.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !sub.is_empty() {
                    r.text(gl, batch, &sub, bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 28.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                }
            }
            ExtRow::Updates => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                batch.rect(Rect::new(bx, y, bw, rh), Rgba::hex(pal.accent).with_alpha(0.12), pal.r_card.min(rh / d * 0.5) * d);
                if !pal.round {
                    batch.rect(Rect::new(bx, y, 4.0 * d, rh), Rgba::hex(pal.accent), 0.0);
                }
                let n = updates.len();
                let names: Vec<&str> = updates.iter().take(3).map(|e| e.name.as_str()).collect();
                let more = if n > 3 { format!(" and {} more", n - 3) } else { String::new() };
                r.text(gl, batch, &format!("Updates ready ({n})"), bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &format!("{}{more}", names.join(", ")), bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                if pal.round { glass::draw_nested_body(batch, pal, d, b, Some(pal.main)) } else { batch.rect(b, Rgba::hex(pal.main), pill(pal, b.h)) }
                let lw = r.measure("Update all", pal.px(Role::Chip, d), b.w - 6.0 * d, pal.weight(Role::Chip));
                r.text(gl, batch, "Update all", b.x + (b.w - lw) * 0.5, b.y + 20.0 * d, pal.px(Role::Chip, d), b.w - 6.0 * d, Rgba::hex(pal.on_main), pal.weight(Role::Chip));
            }
            ExtRow::Missing => {
                let total_manga: usize = missing.iter().map(|(_, c)| *c).sum();
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                batch.rect(Rect::new(bx, y, bw, rh), Rgba::hex(pal.orange).with_alpha(0.14), pal.r_card.min(rh / d * 0.5) * d);
                if !pal.round {
                    batch.rect(Rect::new(bx, y, 4.0 * d, rh), Rgba::hex(pal.orange), 0.0);
                }
                let n = missing.len();
                let title = format!("{n} site{} to install", if n == 1 { "" } else { "s" });
                let sub = format!("{} can't open yet", manga_core::ui::titles_label(total_manga));
                r.text(gl, batch, &title, bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(pal.orange), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                if pal.round { glass::draw_nested_body(batch, pal, d, b, Some(pal.main)) } else { batch.rect(b, Rgba::hex(pal.main), pill(pal, b.h)) }
                let lw = r.measure("Install all", pal.px(Role::Chip, d), b.w - 6.0 * d, pal.weight(Role::Chip));
                r.text(gl, batch, "Install all", b.x + (b.w - lw) * 0.5, b.y + 20.0 * d, pal.px(Role::Chip, d), b.w - 6.0 * d, Rgba::hex(pal.on_main), pal.weight(Role::Chip));
            }
            ExtRow::Header => hdr_y = y,
        }
    }
    let mut y = hdr_y;

    // Built once and reused while scrolling; only the rows on screen are drawn.
    let filtered = st.extensions_view();
    let glass = st.glass_page();
    // The glass page's section labels stand in for the "Extensions (x of y)" line.
    let quiet_header = glass && st.ext_query.is_empty();
    if !quiet_header {
        let hdr = if st.ext_query.is_empty() {
            format!("Extensions ({} of {})", filtered.len(), st.repo_extensions.iter().filter(|e| e.kind == st.kind()).count())
        } else {
            format!("Search \"{}\" in all ({})", st.ext_query, filtered.len())
        };
        draw_section_label(gl, r, batch, pal, d, &hdr, cx + 16.0 * d, y + 21.0 * d, cw - 104.0 * d);
    }
    if !st.ext_query.is_empty() {
        r.text(gl, batch, "Clear", st.width - 66.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), 56.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
    }
    // The header row's own height (it grows under a card, to leave the shared label gap).
    y += st.ext_top_rows().last().map_or(if quiet_header { 4.0 * d } else { 32.0 * d }, |r| r.1);

    let row_h = st.ext_row_dp() * d;
    let manage_y = y0 + st.ext_manage_row_y(filtered.len());
    let total_h = (manage_y - y0) + manga_core::ui::EXT_MANAGE_H * d + 24.0 * d;
    st.max_scroll = (total_h - view_h).max(0.0);
    // Never a silently empty list: say why, and where the rest are.
    if let Some(why) = st.ext_empty_reason() {
        draw_wrapped_text(gl, r, batch, &why, cx + 16.0 * d, y + 24.0 * d, pal.px(Role::RowDesc, d), 18.0 * d, cw - 32.0 * d, 3, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }

    if glass {
        draw_ext_groups(gl, r, batch, st, &filtered, y, (top, cull), view_h);
    }
    // Jump straight to the first row on screen instead of walking every row.
    let cols = st.ext_columns().0;
    let first = if glass { filtered.len() } else { ((((top - y) / row_h).floor().max(0.0) as usize) * cols).min(filtered.len()) };
    let modern = pal.round;
    if modern && !glass && !filtered.is_empty() {
        // One rounded card holds the whole list.
        batch.rect(Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, filtered.len() as f32 * row_h - d), Rgba::hex(pal.card), pal.r_card * d);
    }
    let list_y = y;
    for (k, (ext, need_cnt)) in filtered[first..].iter().enumerate() {
        let row_no = first + k;
        let y = list_y + st.ext_item_y(row_no, (0, 0));
        if y > top + view_h + row_h {
            break;
        }
        let (cx, cw) = st.ext_item_frame(row_no, (0, 0));
        let need_cnt = *need_cnt;
        {
            let sh = if modern { INSET_SHIFT * d } else { 0.0 };
            if modern {
                if row_no > 0 {
                    draw_row_divider(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y);
                }
            } else {
                let card_bg = if need_cnt > 0 { Rgba::hex(pal.warn_bg) } else { Rgba::hex(pal.card) };
                batch.rect(Rect::new(cx, y, cw, row_h - d), card_bg, 0.0);
                if need_cnt > 0 {
                    batch.rect(Rect::new(cx, y, 4.0 * d, row_h - d), Rgba::hex(pal.orange), 0.0);
                }
            }
            let lcol = if need_cnt > 0 && !modern { pal.orange } else { pal.accent };
            if modern {
                // The first letter of the site on a rounded tile, as on the Sources page.
                let tile = Rect::new(cx + 14.0 * d + sh, y + (row_h - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
                batch.rect(tile, Rgba::hex(lcol).with_alpha(0.18), gp::INNER_R_DP * d);
                let letter: String = ext.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
                let lw = r.measure(&letter, pal.px(Role::Heading, d), tile.w, pal.weight(Role::Heading));
                r.text(gl, batch, &letter, tile.x + (tile.w - lw) * 0.5, tile.y + tile.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), tile.w, Rgba::hex(lcol), pal.weight(Role::Heading));
            } else {
                let lang = ext.lang.to_ascii_uppercase();
                batch.rect(Rect::new(cx + 14.0 * d + sh, y + 18.0 * d, 42.0 * d, 26.0 * d), Rgba::hex(lcol).with_alpha(0.16), pill(pal, 26.0 * d));
                r.text(gl, batch, &lang, cx + 19.0 * d + sh, y + 36.0 * d, pal.px(Role::Badge, d), 34.0 * d, Rgba::hex(lcol), pal.weight(Role::Badge));
            }

            let name_max = cw - if modern { 180.0 } else { 168.0 } * d - 2.0 * sh - if ext.nsfw != 0 { 36.0 * d } else { 0.0 } - st.ext_more_cut(ext.installed_code > 0);
            r.text(gl, batch, &ext.name, cx + (if modern { 74.0 } else { 66.0 }) * d + sh, y + row_h * 0.5 - 5.0 * d, pal.px(Role::RowTitle, d), name_max, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            if ext.nsfw != 0 {
                // A quiet grey tag: it says what the site is without shouting.
                let nw = r.measure(&ext.name, pal.px(Role::RowTitle, d), name_max, pal.weight(Role::RowTitle));
                let tx = cx + 66.0 * d + sh + nw + 8.0 * d;
                batch.rect(Rect::new(tx, y + row_h * 0.5 - 19.0 * d, 28.0 * d, 18.0 * d), Rgba::hex(pal.sub).with_alpha(0.16), pill(pal, 18.0 * d));
                r.text(gl, batch, "18+", tx + 5.0 * d, y + row_h * 0.5 - 5.5 * d, pal.px(Role::Badge, d), 24.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Badge));
            }
            let sub_room = cw - if modern { 180.0 } else { 168.0 } * d - 2.0 * sh - st.ext_more_cut(ext.installed_code > 0);
            let (sub_px, sub_w) = (pal.px(Role::Meta, d), pal.weight(if need_cnt > 0 { Role::Chip } else { Role::Meta }));
            let sub = AppState::ext_row_subtitle_fit(ext, need_cnt, sub_room, &mut |t| r.measure(t, sub_px, 10_000.0, sub_w));
            let sub_col = if need_cnt > 0 && !modern { Rgba::hex(pal.orange) } else { Rgba::hex(pal.sub) };
            r.text(gl, batch, &sub, cx + (if modern { 74.0 } else { 66.0 }) * d + sh, y + row_h * 0.5 + 16.0 * d, pal.px(Role::Meta, d), cw - if modern { 180.0 } else { 168.0 } * d - 2.0 * sh - st.ext_more_cut(ext.installed_code > 0), sub_col, pal.weight(if need_cnt > 0 { Role::Chip } else { Role::Meta }));

            let installed = ext.installed_code > 0;
            let (lbl, col) = if st.ext_removing.contains(&ext.pkg) {
                ("Removing", pal.sub)
            } else if st.ext_installing.contains(&ext.pkg) {
                ("Installing", pal.sub)
            } else if ext.installed_code >= ext.code && ext.installed_code > 0 {
                ("Open", pal.green)
            } else if ext.installed_code > 0 {
                ("Update", pal.orange)
            } else {
                ("Install", pal.accent)
            };
            let (main_b, more_b) = st.ext_row_buttons(cx, cw, y, installed);
            if modern {
                // Grey buttons: Update, Install and Open all read the same, as on the board.
                crate::parts::draw_nested_button(gl, r, batch, pal, d, main_b, lbl, ButtonKind::Quiet, false);
                if let Some(mb) = more_b {
                    draw_ext_more(batch, pal, d, mb);
                }
            } else {
                let mut one = |b: Rect, lbl: &str, col: u32| {
                    batch.rect(b, Rgba::hex(col).with_alpha(0.20), pill(pal, b.h));
                    let lw = r.measure(lbl, pal.px(Role::Chip, d), b.w - 4.0 * d, pal.weight(Role::Chip));
                    r.text(gl, batch, lbl, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, pal.px(Role::Chip, d), b.w - 4.0 * d, Rgba::hex(col), pal.weight(Role::Chip));
                };
                one(main_b, lbl, col);
                if let Some(mb) = more_b {
                    draw_ext_more(batch, pal, d, mb);
                }
            }
        }
    }

    // The way to the lists the extensions come from, after the last row.
    if manage_y < top + view_h && manage_y + manga_core::ui::EXT_MANAGE_H * d > cull {
        let mh = manga_core::ui::EXT_MANAGE_H * d;
        let mm = if pal.round { PAGE_INSET } else { 14.0 } * d;
        let (cx, cw) = st.ext_manage_frame();
        let card = Rect::new(cx + mm, manage_y, cw - 2.0 * mm, mh);
        batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
        // The words and the chevron stand where a row's do (the shared row grid).
        let g = gp::row_grid(card, gp::RowLead::None, gp::RowEnd::Glyph, d);
        r.text(gl, batch, "Extension repositories", g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).0 * d, pal.px(Role::RowTitle, d), g.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let n = st.repos.len();
        let sub = format!("{n} list{}", if n == 1 { "" } else { "s" });
        r.text(gl, batch, &sub, g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).1 * d, pal.px(Role::RowDesc, d), g.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(e) = g.end {
            if pal.round { draw_row_chevron(batch, pal, d, e) } else { draw_row_chevron_in(batch, d, e, Rgba::hex(pal.sub)) }
        }
    }
}

/// The glass page's grouped list: a label per group, then one card holding its rows, each
/// row a letter tile, the name, a quiet second line and a grey button. No tint anywhere.
#[allow(clippy::too_many_arguments)]
fn draw_ext_groups(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, list: &[(manga_core::model::RepoExtension, usize)], y0: f32, (top, cull): (f32, f32), view_h: f32) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
    let counts = AppState::ext_group_counts(list);
    let wide = st.ext_columns().0 > 1;
    let row_h = st.ext_row_dp() * d;
    let bounds = [(0, counts.0), (counts.0, counts.0 + counts.1), (counts.0 + counts.1, list.len())];
    for (g, (a, b)) in bounds.iter().enumerate() {
        let Some(ly) = st.ext_label_y(g, counts, list.len()) else { continue };
        let (label_y, card_y) = (y0 + ly, y0 + ly + st.ext_label_dp() * d);
        let card_h = if b > a { st.ext_item_y(b - 1, counts) + row_h - st.ext_item_y(*a, counts) } else { 0.0 };
        if card_y + card_h < cull || label_y > top + view_h + row_h {
            continue;
        }
        glass::draw_label(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, manga_core::ui::EXT_GROUPS[g]);
        if !wide {
            batch.rect(Rect::new(cx + CARD_INSET * d, card_y, cw - 2.0 * CARD_INSET * d, card_h - d), Rgba::hex(pal.card), pal.r_card * d);
        }
        for (k, (ext, need)) in list[*a..*b].iter().enumerate() {
            // A tile's own frame in a wide window (the page's in one column).
            let (cx, cw) = st.ext_item_frame(a + k, counts);
            let y = y0 + st.ext_item_y(a + k, counts);
            if y + row_h < cull || y > top + view_h {
                continue;
            }
            let sh = INSET_SHIFT * d;
            if wide {
                batch.rect(Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, row_h), Rgba::hex(pal.card), pal.r_card * d);
            } else if k > 0 {
                draw_row_divider(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y);
            }
            let tile = Rect::new(cx + 14.0 * d + sh, y + (row_h - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
            batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.18), gp::INNER_R_DP * d);
            let letter: String = ext.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            let lw = r.measure(&letter, pal.px(Role::Heading, d), tile.w, pal.weight(Role::Heading));
            r.text(gl, batch, &letter, tile.x + (tile.w - lw) * 0.5, tile.y + tile.h * 0.5 + 7.0 * d, pal.px(Role::Heading, d), tile.w, Rgba::hex(pal.accent), pal.weight(Role::Heading));
            let tx = cx + 74.0 * d + sh;
            let tw = cw - 164.0 * d - 2.0 * sh - st.ext_more_cut(ext.installed_code > 0);
            r.text(gl, batch, &ext.name, tx, y + row_h * 0.5 - 5.0 * d, pal.px(Role::RowTitle, d), tw - if ext.nsfw != 0 { 36.0 * d } else { 0.0 }, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            if ext.nsfw != 0 {
                let nw = r.measure(&ext.name, pal.px(Role::RowTitle, d), tw - 36.0 * d, pal.weight(Role::RowTitle));
                let ox = tx + nw + 8.0 * d;
                batch.rect(Rect::new(ox, y + row_h * 0.5 - 19.0 * d, 28.0 * d, 18.0 * d), Rgba::hex(pal.sub).with_alpha(0.16), 9.0 * d);
                r.text(gl, batch, "18+", ox + 5.0 * d, y + row_h * 0.5 - 5.5 * d, pal.px(Role::Badge, d), 24.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Badge));
            }
            let (sub_px, sub_w) = (pal.px(Role::Meta, d), pal.weight(Role::Meta));
            let sub = AppState::ext_row_subtitle_fit(ext, *need, tw, &mut |t| r.measure(t, sub_px, 10_000.0, sub_w));
            r.text(gl, batch, &sub, tx, y + row_h * 0.5 + 16.0 * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
            let lbl = if st.ext_removing.contains(&ext.pkg) {
                "Removing"
            } else if st.ext_installing.contains(&ext.pkg) {
                "Installing"
            } else if ext.installed_code >= ext.code && ext.installed_code > 0 {
                "Open"
            } else if ext.installed_code > 0 {
                "Update"
            } else {
                "Install"
            };
            let (main_b, more_b) = st.ext_row_buttons(cx, cw, y, ext.installed_code > 0);
            crate::parts::draw_nested_button(gl, r, batch, pal, d, main_b, lbl, ButtonKind::Quiet, false);
            if let Some(mb) = more_b {
                draw_ext_more(batch, pal, d, mb);
            }
        }
    }
}

/// An installed extension row's more button: just three dots, centred in their box (the touch
/// area round them is larger).
fn draw_ext_more(batch: &mut Batch, pal: &Palette, d: f32, b: Rect) {
    glass::draw_dots(batch, b.x + b.w * 0.5, b.y + b.h * 0.5, 20.0 * d, Rgba::hex(pal.text));
}

/// Why titles failed in the last library update: a reason, then its titles.
fn draw_languages(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let row_h = manga_core::ui::LANG_ROW_H * d;
    let rows = st.language_rows();
    st.max_scroll = (st.deep_total_h(rows.len(), row_h) + (top - hb) + 16.0 * d - view_h).max(0.0);
    let wide = st.deep_columns().0 > 1;
    let modern = pal.round;
    if modern && !wide {
        draw_list_card_at(batch, pal, d, st.width, top - st.scroll_y, rows.len(), row_h, PAGE_INSET);
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    for (i, row) in rows.iter().enumerate() {
        let (fx, fw, ry) = st.deep_cell(i, row_h);
        let y = top + ry - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if modern && wide {
            batch.rect(Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h), Rgba::hex(pal.card), pal.r_card * d);
        }
        let cy = y + row_h * 0.5;
        if modern {
            // The shared tick: the main colour's circle with a white check, or the ring.
            glass::draw_tick(batch, pal, d, fx + 26.0 * d + sh, cy, row.selected);
        } else if row.selected {
            batch.rect(Rect::new(fx + 14.0 * d + sh, cy - 9.0 * d, 18.0 * d, 18.0 * d), Rgba::hex(pal.accent), 0.0);
            batch.stroke(fx + 18.0 * d + sh, cy, fx + 21.5 * d + sh, cy + 4.0 * d, 2.2 * d, Rgba::hex(pal.bar));
            batch.stroke(fx + 21.5 * d + sh, cy + 4.0 * d, fx + 28.0 * d + sh, cy - 4.5 * d, 2.2 * d, Rgba::hex(pal.bar));
        } else {
            batch.outline(Rect::new(fx + 14.0 * d + sh, cy - 9.0 * d, 18.0 * d, 18.0 * d), Rgba::hex(pal.sub), 0.0, 1.8 * d);
        }
        let weight = pal.weight(if row.code.is_none() { Role::RowTitle } else { Role::Body });
        r.text(gl, batch, &row.name, fx + 48.0 * d + sh, cy + 5.5 * d, pal.px(Role::RowTitle, d), fw - 150.0 * d - 2.0 * sh, Rgba::hex(pal.text), weight);
        let meta = match &row.code {
            Some(c) => format!("{}{SEP}{}", c.to_ascii_uppercase(), row.count),
            None => String::new(),
        };
        let mw = r.measure(&meta, pal.px(Role::Meta, d), 120.0 * d, pal.weight(Role::Meta));
        r.text(gl, batch, &meta, fx + fw - 14.0 * d - sh - mw, cy + 5.0 * d, pal.px(Role::Meta, d), 120.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        if modern {
            if i > 0 && !wide {
                draw_row_divider_at(batch, pal, d, fx, fw, 48.0 + INSET_SHIFT - PAGE_INSET, y, PAGE_INSET);
            }
        } else {
            batch.rect(Rect::new(fx + 16.0 * d, y + row_h - d, fw - 32.0 * d, d), Rgba::hex(pal.div), 0.0);
        }
    }
}

/// A pick list's spacing in Modern (the model and language lists): the words sit 16 dp inside
/// the card, as on Settings, and the chosen row's tint keeps 6 dp clear of the card's edges
/// and of the rows beside it.
const PICK_TEXT_DP: f32 = CARD_INSET + 16.0;

/// The tint behind a pick list's chosen row at `y`.
fn draw_pick_chosen(batch: &mut Batch, pal: &Palette, d: f32, width: f32, y: f32, row_h: f32) {
    let x = (CARD_INSET + 6.0) * d;
    batch.rect(Rect::new(x, y + 6.0 * d, width - 2.0 * x, row_h - 12.0 * d), Rgba::hex(pal.accent).with_alpha(0.14), (pal.r_card - 6.0).max(8.0) * d);
}

fn draw_model_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let rows = st.translate_model_rows();
    let row_h = TL_MODEL_ROW_H * d;
    st.max_scroll = (rows.len() as f32 * row_h + (top - hb) + 16.0 * d - view_h).max(0.0);
    let modern = pal.round;
    let tx = if modern { PICK_TEXT_DP * d } else { 16.0 * d };
    let w = st.width - 2.0 * tx;
    let chosen = rows.iter().position(|r| matches!(r, ModelRow::Model { current: true, .. }));
    if modern {
        draw_list_card(batch, pal, d, st.width, top - st.scroll_y, rows.len(), row_h);
    }
    for (i, row) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if modern {
            // No line against the chosen row's tint.
            if i > 0 && chosen != Some(i) && chosen != Some(i - 1) {
                draw_row_divider(batch, pal, d, 0.0, st.width, 16.0, y);
            }
        } else {
            batch.rect(Rect::new(0.0, y + row_h - d, st.width, d), Rgba::hex(pal.div), 0.0);
        }
        let mid = y + row_h * 0.5 + 5.0 * d;
        match row {
            ModelRow::Typed => {
                r.text(gl, batch, "Type a model name", tx, mid, pal.px(Role::Button, d), w, Rgba::hex(pal.accent), pal.weight(Role::Button));
            }
            ModelRow::Note(text) => {
                draw_wrapped_text(gl, r, batch, text, tx, y + 22.0 * d, pal.px(Role::RowDesc, d), 16.0 * d, w, 2, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
            }
            ModelRow::Model { name, current } => {
                if *current {
                    if modern {
                        draw_pick_chosen(batch, pal, d, st.width, y, row_h);
                    } else {
                        batch.rect(Rect::new(0.0, y, 4.0 * d, row_h - d), Rgba::hex(pal.accent), 0.0);
                    }
                }
                let col = if *current { pal.accent } else { pal.text };
                r.text(gl, batch, name, tx, mid, pal.px(Role::RowTitle, d), w, Rgba::hex(col), pal.weight(if *current { Role::RowTitle } else { Role::Body }));
            }
        }
    }
}

fn draw_language_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let rows = st.translate_language_rows();
    let row_h = TL_MODEL_ROW_H * d;
    st.max_scroll = (rows.len() as f32 * row_h + (top - hb) + 16.0 * d - view_h).max(0.0);
    let modern = pal.round;
    let tx = if modern { PICK_TEXT_DP * d } else { 16.0 * d };
    let w = st.width - 2.0 * tx;
    let chosen = rows.iter().position(|(_, c)| *c);
    if modern {
        draw_list_card(batch, pal, d, st.width, top - st.scroll_y, rows.len(), row_h);
    }
    for (i, (name, current)) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if modern {
            // No line against the chosen row's tint.
            if i > 0 && chosen != Some(i) && chosen != Some(i - 1) {
                draw_row_divider(batch, pal, d, 0.0, st.width, 16.0, y);
            }
            if *current {
                draw_pick_chosen(batch, pal, d, st.width, y, row_h);
            }
        } else {
            batch.rect(Rect::new(0.0, y + row_h - d, st.width, d), Rgba::hex(pal.div), 0.0);
            if *current {
                batch.rect(Rect::new(0.0, y, 4.0 * d, row_h - d), Rgba::hex(pal.accent), 0.0);
            }
        }
        let col = if *current { pal.accent } else { pal.text };
        let mid = y + row_h * 0.5 + 5.0 * d;
        r.text(gl, batch, name, tx, mid, pal.px(Role::RowTitle, d), w, Rgba::hex(col), pal.weight(if *current { Role::RowTitle } else { Role::Body }));
    }
}

fn tl_status_colour(pal: &Palette, status: &str) -> u32 {
    match status {
        "done" => pal.green,
        "running" => pal.accent,
        "waiting" | "cancelled" => pal.sub,
        _ => pal.red,
    }
}

/// More > Downloads: a heading per section, then each download with its title, chapter,
/// how far it got (or why it stopped) and its buttons.
/// More > "Move library to another source": each source the library uses, with tick boxes
/// to move all of a source's titles at once.
fn draw_migrate_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let top = st.header_bottom();
    let (cx, cw) = (st.content_left(), st.content_width());
    let bottom = st.height - st.bot_ins;
    let view_h = (bottom - top).max(1.0);
    let list = st.migrate_sources();
    let sec_h = 34.0 * d;
    let row_h = 64.0 * d;
    st.max_scroll = (sec_h + list.len() as f32 * row_h - view_h).max(0.0);
    if list.is_empty() {
        let msg = "Nothing in your library to move";
        let sub = "Add titles or restore a backup first";
        let mw = r.measure(msg, pal.px(Role::Heading, d), cw, pal.weight(Role::Heading));
        let sw = r.measure(sub, pal.px(Role::RowDesc, d), cw - 36.0 * d, pal.weight(Role::RowDesc));
        r.text(gl, batch, msg, cx + (cw - mw) * 0.5, top + view_h * 0.40, pal.px(Role::Heading, d), cw, Rgba::hex(pal.text), pal.weight(Role::Heading));
        r.text(gl, batch, sub, cx + (cw - sw) * 0.5, top + view_h * 0.40 + 24.0 * d, pal.px(Role::RowDesc, d), cw - 36.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    } else {
        let sec_y = top - st.scroll_y;
        r.text(
            gl,
            batch,
            &format!("Sources ({}) · tick one to move all its titles", list.len()),
            cx + 16.0 * d,
            sec_y + 23.0 * d,
            pal.px(Role::SectionLabel, d),
            cw - 32.0 * d,
            Rgba::hex(pal.accent),
            pal.weight(Role::SectionLabel),
        );
        let modern = pal.round;
        if modern {
            let inset = CARD_INSET * d;
            batch.rect(Rect::new(cx + inset, top + sec_h - st.scroll_y, cw - 2.0 * inset, list.len() as f32 * row_h - d), Rgba::hex(pal.card), pal.r_card * d);
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        for (i, ms) in list.iter().enumerate() {
            let y = top + sec_h + i as f32 * row_h - st.scroll_y;
            if y + row_h < top || y > bottom {
                continue;
            }
            if modern {
                if i > 0 {
                    draw_row_divider(batch, pal, d, cx, cw, 26.0, y);
                }
            } else {
                batch.rect(Rect::new(cx, y, cw, row_h - d), Rgba::hex(pal.card), 0.0);
            }
            let sc = if ms.is_installed { pal.green } else { pal.orange };
            batch.rect(Rect::new(cx + 14.0 * d + sh, y + 26.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(sc), pill(pal, 8.0 * d));
            r.text(gl, batch, &ms.name, cx + 32.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), cw - 110.0 * d - 2.0 * sh, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let sub = if ms.is_installed { "Installed" } else { "Not installed" };
            r.text(gl, batch, sub, cx + 32.0 * d + sh, y + 49.0 * d, pal.px(Role::RowDesc, d), cw - 110.0 * d - 2.0 * sh, Rgba::hex(if ms.is_installed { pal.sub } else { pal.orange }), pal.weight(Role::RowDesc));

            let cnt = ms.manga_count.to_string();
            let cnt_w = (r.measure(&cnt, pal.px(Role::Chip, d), 64.0 * d, pal.weight(Role::Chip)) + 18.0 * d).max(34.0 * d);
            let cnt_x = st.width - cnt_w - 72.0 * d - sh;
            batch.rect(Rect::new(cnt_x, y + 18.0 * d, cnt_w, 26.0 * d), Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, 26.0 * d));
            let tw = r.measure(&cnt, pal.px(Role::Chip, d), cnt_w, pal.weight(Role::Chip));
            r.text(gl, batch, &cnt, cnt_x + (cnt_w - tw) * 0.5, y + 36.0 * d, pal.px(Role::Chip, d), cnt_w, Rgba::hex(pal.accent), pal.weight(Role::Chip));
            let ticked = st.migrate_sources_selected.contains(&ms.source_id);
            draw_filter_box(batch, pal, st.width - 47.0 * d - sh, y + 31.0 * d, d, ticked as i32);
        }
        let picked: Vec<_> = list.iter().filter(|m| st.migrate_sources_selected.contains(&m.source_id)).collect();
        if !picked.is_empty() {
            let manga: usize = picked.iter().map(|m| m.manga_count).sum();
            let bar_top = st.migrate_sources_bar_top();
            batch.rect(Rect::new(cx, bar_top, cw, bottom - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
            let b = Rect::new(cx + 16.0 * d, bar_top + 10.0 * d, cw - 32.0 * d, 44.0 * d);
            batch.rect(b, Rgba::hex(pal.accent), pill(pal, b.h));
            let n = picked.len();
            let lbl = format!("Move {n} source{} · {}", if n == 1 { "" } else { "s" }, manga_core::ui::titles_label(manga));
            let lw = r.measure(&lbl, pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
            r.text(gl, batch, &lbl, b.x + (b.w - lw) * 0.5, b.y + 28.0 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.bar), pal.weight(Role::Button));
        }
    }
}

/// The Downloads page in Classic: Now, Didn't finish (with Clear unfinished and Retry all)
/// and Waiting. (The glass look has its own, in `settings_draw`.)
fn draw_downloads(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let (cx, cw) = (st.content_left(), st.content_width());
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    if st.downloads_empty() {
        st.max_scroll = 0.0;
        let (msg, sub) = st.downloads_empty_words();
        let mw = r.measure(msg, pal.px(Role::Heading, d), cw, pal.weight(Role::Heading));
        r.text(gl, batch, msg, cx + (cw - mw) * 0.5, hb + view_h * 0.42, pal.px(Role::Heading, d), cw, Rgba::hex(pal.text), pal.weight(Role::Heading));
        // The grey line (when there is one) is centred under the heading, line by line.
        let (em, w) = (pal.px(Role::RowDesc, d), cw - 64.0 * d);
        let lines = if sub.is_empty() { Vec::new() } else { crate::parts::wrap_note(r, sub, em, w, pal.weight(Role::RowDesc), 3) };
        for (k, &(a, b)) in lines.iter().enumerate() {
            let line = sub[a..b].trim_end();
            let lw = r.measure(line, em, w, pal.weight(Role::RowDesc)).min(w);
            r.text(gl, batch, line, cx + (cw - lw) * 0.5, hb + view_h * 0.42 + 28.0 * d + k as f32 * 18.0 * d, em, w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
        return;
    }
    st.max_scroll = st.downloads_max_scroll();
    let layout = st.downloads_layout();
    let rw = st.history_row_w();
    let jobs = st.download_jobs.clone();
    let view = st.downloads_view();
    for (n, (y, row_h, row)) in layout.into_iter().enumerate() {
        // Side by side, a job's card is its own column cell.
        let (cx, rw) = view.rows.get(n).and_then(|a| a.cell).unwrap_or((cx, rw));
        if y + row_h < hb || y > st.height {
            continue;
        }
        let i = match row {
            DlRow::Note => continue,
            DlRow::Header(label) => {
                draw_section_label(gl, r, batch, pal, d, label, cx + 16.0 * d, y + 25.0 * d, rw - 32.0 * d);
                if label == "Didn't finish" {
                    // Clear unfinished and Retry all, as words on the heading's right.
                    let em = pal.px(Role::SectionLabel, d);
                    let (clear, retry) = ("Clear unfinished", "Retry all");
                    let cwid = st.cached_text_w(clear, em, || r.measure(clear, em, 400.0 * d, pal.weight(Role::SectionLabel)));
                    let rwid = st.cached_text_w(retry, em, || r.measure(retry, em, 400.0 * d, pal.weight(Role::SectionLabel)));
                    st.set_dl_action_widths(cwid, rwid);
                    if let Some((c, rt)) = st.downloads_header_actions() {
                        let (rx, clx) = (rt.x + rt.w - 8.0 * d - rwid, c.x + c.w - 8.0 * d - cwid);
                        r.text(gl, batch, clear, clx, y + 25.0 * d, em, cwid + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                        r.text(gl, batch, retry, rx, y + 25.0 * d, em, rwid + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                    }
                }
                continue;
            }
            DlRow::Job(i) => i,
        };
        let j = &jobs[i];
        batch.rect(Rect::new(cx, y, rw, row_h - d), Rgba::hex(pal.card), 0.0);
        let thumb = Rect::new(cx + 14.0 * d, y + 8.0 * d, 36.0 * d, 52.0 * d);
        batch.rect(thumb, Rgba::hex(pal.placeholder), 0.0);
        let key = j.manga.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(thumb, uv, 0.0, 1.0);
        } else {
            st.request_cover_if_needed(j.manga.source_id, &key, &j.manga.thumbnail_url);
        }
        let buttons = st.download_job_buttons(i);
        let text_right = buttons.iter().map(|(b, _)| b.x).fold(cx + rw - 12.0 * d, f32::min);
        let tx = cx + 62.0 * d;
        let tw = (text_right - tx - 8.0 * d).max(60.0);
        let line1 = format!("{} · {}", j.manga.title, j.chapter.name);
        r.text(gl, batch, &line1, tx, y + 27.0 * d, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let status = st.download_job_status(i);
        let col = match j.state {
            DlState::Failed(_) => Rgba::hex(pal.red),
            DlState::Finished => Rgba::hex(pal.green),
            DlState::Running => Rgba::hex(pal.accent),
        };
        r.text(gl, batch, &status, tx, y + 49.0 * d, pal.px(Role::RowDesc, d), tw, col, pal.weight(Role::RowDesc));
        if j.state == DlState::Running {
            if let Some(&(done, total)) = st.downloading_chapters.get(&j.chapter.id).filter(|p| p.1 > 0) {
                let bar = Rect::new(tx, y + row_h - 8.0 * d, tw, 3.0 * d);
                batch.rect(bar, Rgba::hex(pal.track).with_alpha(pal.track_alpha), 1.5 * d);
                batch.rect(Rect::new(bar.x, bar.y, bar.w * (done as f32 / total as f32).clamp(0.02, 1.0), bar.h), Rgba::hex(pal.accent), 1.5 * d);
            }
        }
        for (b, kind) in buttons {
            match kind {
                DlButton::Cancel | DlButton::Dismiss => draw_close_icon(batch, b.x + b.w * 0.5, b.y + b.h * 0.5, d, Rgba::hex(pal.sub)),
                DlButton::Retry => {
                    batch.rect(b, Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, b.h));
                    let lw = r.measure("Retry", pal.px(Role::Button, d), b.w, pal.weight(Role::Button));
                    r.text(gl, batch, "Retry", b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 4.5 * d, pal.px(Role::Button, d), b.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
                }
            }
        }
    }
}

fn draw_translations(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.translate_runs.is_empty() {
        st.max_scroll = 0.0;
        let msg = "No translations yet";
        let mw = r.measure(msg, pal.px(Role::Heading, d), st.width, pal.weight(Role::Heading));
        r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.40, pal.px(Role::Heading, d), st.width, Rgba::hex(pal.text), pal.weight(Role::Heading));
        return;
    }
    let row_h = TL_RUN_ROW_H * d;
    st.max_scroll = st.tl_runs_max_scroll();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let modern = pal.round;
    // The wide touch layout: each run is its own card, in columns.
    let cards = st.tl_run_cols().is_some();
    if modern && !cards {
        draw_list_card(batch, pal, d, st.width, hb - st.scroll_y, st.translate_runs.len(), row_h);
    }
    for (i, run) in st.translate_runs.iter().enumerate() {
        let row = st.tl_run_rect(i);
        let y = row.y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if cards {
            batch.rect(row, Rgba::hex(pal.card), pal.r_card * d);
        } else if modern {
            if i > 0 {
                draw_row_divider(batch, pal, d, 0.0, st.width, 10.0, y);
            }
        } else {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(bg(st)), 0.0);
        }
        // The words start 16 dp into the row (a card's own edge, or the list card's inset).
        let sh = if cards { 0.0 } else if modern { INSET_SHIFT * d } else { 0.0 };
        let (x0, x1) = (row.x + 16.0 * d + sh, row.x + row.w - if cards { 16.0 * d } else { 32.0 * d + sh });
        let when = clock_hms(run.created_ms, st.tz_offset_ms);
        let ww = r.measure(&when[..5], pal.px(Role::Meta, d), 60.0 * d, pal.weight(Role::Meta));
        // The name stops short of the time; the two lines under it may run the row's width.
        let w = (x1 - x0).max(8.0);
        r.text(gl, batch, &run.manga_title, x0, y + 24.0 * d, pal.px(Role::RowTitle, d), (w - ww - 12.0 * d).max(8.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        r.text(gl, batch, &run.chapter_name, x0, y + 43.0 * d, pal.px(Role::RowDesc, d), w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        let line = run_status_line(run, st.translating.get(&run.chapter_id).copied());
        r.text(gl, batch, &line, x0, y + 63.0 * d, pal.px(Role::Chip, d), w, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
        r.text(gl, batch, &when[..5], x1 - ww, y + 24.0 * d, pal.px(Role::Meta, d), 60.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
    }
}

fn draw_translation_log(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    let Some(run) = st.translate_log_run.clone() else { return };
    for (rect, _, label) in st.translate_log_buttons() {
        batch.rect(rect, Rgba::hex(pal.accent).with_alpha(0.16), pill(pal, rect.h));
        let lw = r.measure(label, pal.px(Role::Button, d), rect.w, pal.weight(Role::Button));
        r.text(gl, batch, label, rect.x + (rect.w - lw) * 0.5, rect.y + rect.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), rect.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
    }
    let w = st.width - 32.0 * d;
    let mut y = hb + 64.0 * d - st.scroll_y;
    let title = format!("{} · {}", run.manga_title, run.chapter_name);
    let n = draw_wrapped_text(gl, r, batch, &title, 16.0 * d, y + 18.0 * d, pal.px(Role::RowTitle, d), 20.0 * d, w, 3, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    y += n as f32 * 20.0 * d + 10.0 * d;
    let line = run_status_line(&run, st.translating.get(&run.chapter_id).copied());
    let n = draw_wrapped_text(gl, r, batch, &line, 16.0 * d, y + 14.0 * d, pal.px(Role::Chip, d), 18.0 * d, w, 8, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
    y += n as f32 * 18.0 * d + 14.0 * d;
    batch.rect(Rect::new(16.0 * d, y, w, d), Rgba::hex(pal.div), 0.0);
    y += 10.0 * d;
    if run.log.trim().is_empty() {
        r.text(gl, batch, "Nothing has happened yet.", 16.0 * d, y + 16.0 * d, pal.px(Role::RowDesc, d), w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        y += 24.0 * d;
    }
    for entry in run.log.lines().filter(|l| !l.trim().is_empty()) {
        let (stamp, text) = entry.split_once("  ").unwrap_or(("", entry));
        let sw = 62.0 * d;
        let col = if text.starts_with("Failed") || text.contains("refus") || text.starts_with("No reply") { pal.red } else { pal.sub };
        r.text(gl, batch, stamp, 16.0 * d, y + 15.0 * d, pal.px(Role::Meta, d), sw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let n = draw_wrapped_text(gl, r, batch, text, 16.0 * d + sw, y + 15.0 * d, pal.px(Role::RowDesc, d), 17.0 * d, w - sw, 40, Rgba::hex(col), pal.weight(Role::RowDesc));
        y += n.max(1) as f32 * 17.0 * d + 6.0 * d;
    }
    let content_h = y + st.scroll_y - hb + 24.0 * d;
    st.max_scroll = (content_h - view_h).max(0.0);
}

/// Wraps `text` to `max_w` without ever cutting it: a word longer than the line is broken by letter.
pub(crate) fn wrap_all(r: &mut Renderer, text: &str, em_px: f32, max_w: f32, weight: Weight) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if r.measure(&cand, em_px, max_w * 4.0, weight) <= max_w {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            // A long word: take letters while they fit.
            let mut piece = String::new();
            for ch in word.chars() {
                let mut t = piece.clone();
                t.push(ch);
                if r.measure(&t, em_px, max_w * 4.0, weight) > max_w && !piece.is_empty() {
                    out.push(std::mem::take(&mut piece));
                }
                piece.push(ch);
            }
            cur = piece;
        }
        out.push(cur);
    }
    while out.len() > 1 && out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// Measures every text the page's layout depends on once, so the tap boxes match what is drawn.
fn measure_update_errors(r: &mut Renderer, st: &AppState, pal: &Palette) {
    use manga_core::ui::{UE_EM_ITEM, UE_EM_RAW, UE_EM_SMALL, UE_EM_TITLE};
    let d = st.density;
    let g = st.ue_geom();
    let groups = st.update_error_groups();
    let mut need = |r: &mut Renderer, text: &str, em: f32, w: f32, weight: Weight| {
        if !st.ue_measured(text, em, w) {
            let n = wrap_all(r, text, em, w, weight).len();
            st.set_ue_lines(text, em, w, n);
        }
    };
    for grp in &groups {
        need(r, grp.cause.title(), UE_EM_TITLE * d, g.head_text_w, pal.weight(Role::RowTitle));
        need(r, &grp.site_line(), UE_EM_SMALL * d, g.head_text_w, pal.weight(Role::RowDesc));
    }
    // Opening changes the heights of the cards below; measure the open one's parts too.
    for card in st.update_error_cards().iter().filter(|c| c.open) {
        let grp = &groups[card.gi];
        need(r, &grp.raw, UE_EM_RAW * d, g.body_text_w, pal.weight(Role::RowDesc));
        let shown = if st.ue_all { grp.items.len() } else { grp.items.len().min(manga_core::ui::UE_TITLES_SHOWN) };
        for e in grp.items.iter().take(shown) {
            need(r, &e.title, UE_EM_ITEM * d, g.body_text_w - 24.0 * d, pal.weight(Role::RowTitle));
        }
    }
}

fn draw_update_errors(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::{UeKind, UE_EM_ITEM, UE_EM_RAW, UE_EM_SMALL, UE_EM_TITLE};
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    if st.update_errors.is_empty() {
        st.max_scroll = 0.0;
        let msg = "No update errors";
        let sub = "Everything was checked in the last update";
        let mw = r.measure(msg, pal.px(Role::Heading, d), st.width, pal.weight(Role::Heading));
        let sw = r.measure(sub, pal.px(Role::RowDesc, d), st.width - 36.0 * d, pal.weight(Role::RowDesc));
        r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.40, pal.px(Role::Heading, d), st.width, Rgba::hex(pal.text), pal.weight(Role::Heading));
        r.text(gl, batch, sub, (st.width - sw) * 0.5, hb + view_h * 0.40 + 26.0 * d, pal.px(Role::RowDesc, d), st.width - 36.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        return;
    }
    measure_update_errors(r, st, pal);
    let g = st.ue_geom();
    let groups = st.update_error_groups();
    let cards = st.update_error_cards();
    st.max_scroll = (st.update_error_content_h() - view_h).max(0.0);
    let accent = Rgba::hex(if pal.round { pal.main } else { pal.accent });
    let grey = row_mark_colour(pal);
    let (tw, bw) = (g.head_text_w, g.body_text_w);
    for card in &cards {
        let top = hb + card.y - st.scroll_y;
        if top + card.h < hb || top > st.height {
            continue;
        }
        let grp = &groups[card.gi];
        batch.rect(Rect::new(g.x, top, g.w, card.h), Rgba::hex(pal.card), pal.r_card * d);
        // The header: the cause in plain words, the site and the count, an arrow.
        let (wt, wd) = (pal.weight(Role::RowTitle), pal.weight(Role::RowDesc));
        let mut ly = top + g.pad;
        for line in wrap_all(r, grp.cause.title(), UE_EM_TITLE * d, tw, wt) {
            r.text(gl, batch, &line, g.x + g.pad, ly + UE_EM_TITLE * d * 0.82, UE_EM_TITLE * d, tw * 1.2, Rgba::hex(pal.text), wt);
            ly += 21.0 * d;
        }
        ly += 3.0 * d;
        for line in wrap_all(r, &grp.site_line(), UE_EM_SMALL * d, tw, wd) {
            r.text(gl, batch, &line, g.x + g.pad, ly + UE_EM_SMALL * d * 0.82, UE_EM_SMALL * d, tw * 1.2, Rgba::hex(pal.sub), wd);
            ly += 17.0 * d;
        }
        let (ax, ay) = (g.x + g.w - g.pad - 6.0 * d, top + card.head_h * 0.5);
        if card.open {
            batch.stroke(ax - 5.0 * d, ay + 2.5 * d, ax, ay - 2.5 * d, 1.8 * d, grey);
            batch.stroke(ax, ay - 2.5 * d, ax + 5.0 * d, ay + 2.5 * d, 1.8 * d, grey);
        } else {
            batch.stroke(ax - 5.0 * d, ay - 2.5 * d, ax, ay + 2.5 * d, 1.8 * d, grey);
            batch.stroke(ax, ay + 2.5 * d, ax + 5.0 * d, ay - 2.5 * d, 1.8 * d, grey);
        }
        for part in &card.parts {
            let py = hb + part.y - st.scroll_y;
            let divider = |batch: &mut Batch| batch.rect(Rect::new(g.x + g.pad, py - d * 0.5, g.w - 2.0 * g.pad, d), Rgba::hex(pal.row_div), 0.0);
            match part.kind {
                UeKind::Hint => {}
                UeKind::Details => {
                    divider(batch);
                    let em = UE_EM_ITEM * d;
                    r.text(gl, batch, "Technical details", g.x + g.pad, py + part.h * 0.5 + em * 0.35, em, bw, accent, wt);
                    let (cx, cy) = (g.x + g.w - g.pad - 6.0 * d, py + part.h * 0.5);
                    let dir = if st.ue_details { -1.0 } else { 1.0 };
                    batch.stroke(cx - 5.0 * d, cy - 2.5 * d * dir, cx, cy + 2.5 * d * dir, 1.8 * d, grey);
                    batch.stroke(cx, cy + 2.5 * d * dir, cx + 5.0 * d, cy - 2.5 * d * dir, 1.8 * d, grey);
                }
                UeKind::Raw => {
                    let mut y = py + 2.0 * d;
                    for line in wrap_all(r, &grp.raw, UE_EM_RAW * d, bw, wd) {
                        r.text(gl, batch, &line, g.x + g.pad, y + UE_EM_RAW * d * 0.85, UE_EM_RAW * d, bw * 1.2, Rgba::hex(pal.sub), wd);
                        y += 16.0 * d;
                    }
                }
                UeKind::Actions => {
                    let (retry, copy) = st.ue_buttons(part);
                    let at = |b: Rect| Rect::new(b.x, b.y + hb - st.scroll_y, b.w, b.h);
                    crate::parts::draw_button(gl, r, batch, pal, d, at(retry), "Try again", ButtonKind::Primary, false);
                    if let Some(c) = copy {
                        crate::parts::draw_button(gl, r, batch, pal, d, at(c), "Copy details", if pal.round { ButtonKind::Quiet } else { ButtonKind::Tinted }, false);
                    }
                }
                UeKind::Title(i) => {
                    divider(batch);
                    let Some(e) = grp.items.get(i) else { continue };
                    let em = UE_EM_ITEM * d;
                    let mut y = py + 12.0 * d;
                    for line in wrap_all(r, &e.title, em, bw - 24.0 * d, wt) {
                        r.text(gl, batch, &line, g.x + g.pad, y + em * 0.82, em, bw, Rgba::hex(pal.text), wt);
                        y += 19.0 * d;
                    }
                    draw_chevron_right(batch, g.x + g.w - g.pad - 4.0 * d, py + part.h * 0.5, d, grey);
                }
                UeKind::ShowAll => {
                    divider(batch);
                    let label = if st.ue_all { "Show fewer".to_string() } else { format!("Show all {}", grp.items.len()) };
                    let em = UE_EM_ITEM * d;
                    r.text(gl, batch, &label, g.x + g.pad, py + part.h * 0.5 + em * 0.35, em, bw, accent, wt);
                }
            }
        }
    }
}

fn draw_categories(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.categories.is_empty() {
        st.max_scroll = 0.0;
        let msg = "No custom categories yet";
        let sub = &st.categories_empty_words();
        let mw = r.measure(msg, pal.px(Role::Heading, d), st.width, pal.weight(Role::Heading));
        let sw = r.measure(sub, pal.px(Role::RowDesc, d), st.width - 36.0 * d, pal.weight(Role::RowDesc));
        r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.40, pal.px(Role::Heading, d), st.width, Rgba::hex(pal.text), pal.weight(Role::Heading));
        r.text(gl, batch, sub, (st.width - sw) * 0.5, hb + view_h * 0.40 + 26.0 * d, pal.px(Role::RowDesc, d), st.width - 36.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        return;
    }
    let row_h = gp::ROW_MIN_ONE_DP * d;
    st.max_scroll = (st.deep_total_h(st.categories.len(), row_h) + (top - hb) - view_h).max(0.0);
    let modern = pal.round;
    let wide = st.deep_columns().0 > 1;
    if modern && !wide {
        draw_list_card_at(batch, pal, d, st.width, top - st.scroll_y, st.categories.len(), row_h, PAGE_INSET);
    }
    for (i, cat) in st.categories.iter().enumerate() {
        let (fx, fw, ry) = st.deep_cell(i, row_h);
        let y = top + ry - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if modern {
            if wide {
                // A tile in a column is its own card.
                batch.rect(Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h), Rgba::hex(pal.card), pal.r_card * d);
            } else if i > 0 {
                draw_row_divider_at(batch, pal, d, fx, fw, gp::ROW_PAD_X_DP, y, PAGE_INSET);
            }
        } else {
            batch.rect(Rect::new(fx, y, fw, row_h - d), Rgba::hex(pal.card), 0.0);
        }
        // The words and the cross stand where every row's do (the shared row grid).
        let row = if modern { Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h) } else { Rect::new(fx, y, fw, row_h - d) };
        let g = gp::row_grid(row, gp::RowLead::None, gp::RowEnd::Glyph, d);
        let end = g.end.unwrap_or_default();
        let (ex, ey) = (end.x + end.w * 0.5, end.y + end.h * 0.5);
        r.text(gl, batch, &cat.name, g.text_x, label_baseline(row.y, row.h, pal.px(Role::RowTitle, d)), pal.px(Role::RowTitle, d), (end.x - g.text_x).max(1.0), Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        // The row's three dots; its menu has Rename and Delete.
        // The dots end where the divider ends, so the row's right edge is one line.
        let _ = ex;
        crate::glass::draw_dots(batch, row.x + row.w - (g.text_x - row.x) - 8.8 * 20.0 / 24.0 * d, ey, 20.0 * d, Rgba::hex(pal.text));
    }
}

fn draw_settings_hub(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let hub = st.hub_info();
    st.max_scroll = (hub.tops[st.hub_sections().len()] + if pal.round { 16.0 * d } else { 0.0 } - (st.page_bottom() - hb)).max(0.0);

    let modern = pal.round;
    if modern {
        let inset = PAGE_INSET * d;
        let (a, b) = (hub.tops[0], hub.tops[st.hub_sections().len()]);
        batch.rect(Rect::new(inset, hb - st.scroll_y + a, st.width - 2.0 * inset, b - a), Rgba::hex(pal.card), pal.r_card * d);
    }
    for (i, sec) in st.hub_sections().iter().enumerate() {
        let (row_h, y) = (hub.tops[i + 1] - hub.tops[i], hb + hub.tops[i] - st.scroll_y);
        if modern {
            if i > 0 {
                let card = Rect::new(PAGE_INSET * d, y, st.width - 2.0 * PAGE_INSET * d, row_h);
                crate::settings_draw::rule_from(batch, pal, d, card, y, st.hub_row_grid(i).text_x);
            }
        } else {
            batch.rect(Rect::new(0.0, y, st.width, row_h - d), Rgba::hex(bg(st)), 0.0);
            batch.rect(Rect::new(16.0 * d, y + row_h - d, st.width - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let line = match sec {
            SettingsSection::Appearance => LineIcon::Palette,
            SettingsSection::Library => LineIcon::Book,
            SettingsSection::Reader => LineIcon::Reader,
            SettingsSection::Player => LineIcon::Player,
            SettingsSection::Browse => LineIcon::Compass,
            SettingsSection::DataStorage => LineIcon::Data,
            SettingsSection::Translation | SettingsSection::AiService => LineIcon::Translate,
            SettingsSection::Tracking => LineIcon::Retry,
            // Never in the list of sections (its page opens from the add-on's row).
            SettingsSection::Torrentio | SettingsSection::Extension => LineIcon::Player,
            SettingsSection::About => LineIcon::Info,
        };
        let icon = match sec {
            SettingsSection::Appearance => MenuIcon::Appearance,
            SettingsSection::Library => MenuIcon::Library,
            SettingsSection::Reader => MenuIcon::Reader,
            SettingsSection::Player => MenuIcon::Player,
            SettingsSection::Browse => MenuIcon::Browse,
            SettingsSection::DataStorage => MenuIcon::Storage,
            SettingsSection::Translation | SettingsSection::AiService => MenuIcon::Translate,
            SettingsSection::Tracking => MenuIcon::Tracking,
            SettingsSection::Torrentio | SettingsSection::Extension => MenuIcon::Player,
            SettingsSection::About => MenuIcon::About,
        };
        if modern {
            // The row grid: icon, words, then the chevron's 44 dp box.
            let g = st.hub_row_grid(i);
            let dy = hb - st.scroll_y;
            let g = gp::RowGrid { lead: g.lead.map(|l| shifted(l, dy)), end: g.end.map(|e| shifted(e, dy)), ..g };
            draw_grid_ends(batch, pal, d, &g, Some(line), None);
            crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, sec.title(), "", 0, 0);
            continue;
        }
        draw_menu_icon(batch, pal, 30.0 * d + sh, y + row_h * 0.5, d, icon, Rgba::hex(pal.accent));
        crate::parts::draw_row_text(gl, r, batch, pal, d, 58.0 * d + sh, y, st.width - 82.0 * d - 2.0 * sh, sec.title(), "", 0, 0);
    }
}

fn draw_settings_sub(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    sec: SettingsSection,
) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();

    use manga_core::ui::SetRowKind as RowKind;

    let rows: Vec<(String, String, RowKind)> = st.settings_rows(sec);
    // Measure every note first, so the rows below are laid out from the real line counts in
    // this very frame (a note that wraps makes its row taller).
    crate::parts::measure_notes(r, st, pal, &rows, 0.0, st.width);
    let layout = st.settings_row_layout(&rows, 0.0, st.width);
    let rows_h = layout.last().map_or(0.0, |&(t, h, _)| t + h);

    // Appearance starts with the look cards (and under Modern, the Theme and Frosted glass rows).
    let modern = pal.round;
    let head = if modern {
        gp::PAGE_TOP_DP * d
    } else if sec == SettingsSection::Appearance {
        st.appearance_head_h()
    } else {
        0.0
    };
    // Modern's card ends with a little room under it, above the bar.
    let tail = if pal.round { 16.0 * d } else { 0.0 };
    st.max_scroll = (head + rows_h + tail - (st.page_bottom() - hb)).max(0.0);
    if sec == SettingsSection::Appearance && !modern {
        draw_appearance_head(gl, r, batch, st, pal);
    }
    // Headings split the rows into groups; each group is its own card (one card when there are none).
    let is_heading = |i: usize| matches!(rows[i].2, RowKind::Heading);
    let mut run_start = vec![false; rows.len()];
    if modern {
        let inset = PAGE_INSET * d;
        let mut i = 0;
        while i < rows.len() {
            if is_heading(i) {
                i += 1;
                continue;
            }
            let a = i;
            run_start[a] = true;
            while i < rows.len() && !is_heading(i) {
                i += 1;
            }
            let (top, bottom) = (layout[a].0, layout[i - 1].0 + layout[i - 1].1);
            batch.rect(Rect::new(inset, hb + head + top - st.scroll_y, st.width - 2.0 * inset, bottom - top), Rgba::hex(pal.card), pal.r_card * d);
        }
    }
    let kinds: Vec<RowKind> = rows.iter().map(|r| r.2.clone()).collect();
    share_action_width(r, pal, d, &kinds);
    for (i, (title, sub, kind)) in rows.iter().enumerate() {
        let (top, row_h, _) = layout[i];
        let y = hb + head + top - st.scroll_y;
        if matches!(kind, RowKind::Heading) {
            // The group's name sits just above its card.
            if modern {
                let label_top = y + row_h - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
                glass::draw_label(gl, r, batch, pal, d, 0.0, label_top, st.width - 2.0 * gp::LABEL_X_DP * d, title);
            } else {
                r.text(gl, batch, title, 18.0 * d, y + row_h - 12.0 * d, pal.px(Role::SectionLabel, d), st.width - 36.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
            }
            continue;
        }
        // The first row of a group has no rule above it.
        let shown_i = if run_start[i] || (!modern && (i == 0 || is_heading(i - 1))) { 0 } else { i.max(1) };
        draw_settings_row(gl, r, batch, st, pal, d, (0.0, st.width), y, row_h, shown_i, title, sub, kind, st.listed_row_blocked(sec, i).is_some(), st.listed_choice_at(sec, i).is_some());
    }
}

pub(crate) fn settings_value_w(r: &mut Renderer, pal: &Palette, d: f32, kind: &manga_core::ui::SetRowKind) -> f32 {
    match kind {
        manga_core::ui::SetRowKind::Value(v) => r.measure(v, pal.px(Role::RowValue, d), 132.0 * d, pal.weight(Role::RowValue)),
        _ => 0.0,
    }
}

thread_local! {
    /// The width every row-end text button of the page being drawn shares (0: each is as wide as its word).
    static ACTION_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Sets the shared width of a page's row-end text buttons from the widest of `rows`' labels (0 for none).
pub(crate) fn share_action_width(r: &mut Renderer, pal: &Palette, d: f32, rows: &[manga_core::ui::SetRowKind]) {
    let w = rows
        .iter()
        .filter_map(|k| match k {
            manga_core::ui::SetRowKind::Action(a) if !a.is_empty() => Some(r.measure(a, pal.px(Role::Button, d), 84.0 * d, pal.weight(Role::Button)) + 32.0 * d),
            _ => None,
        })
        .fold(0.0, f32::max);
    ACTION_W.with(|c| c.set(w));
}

/// A Modern row's grid: the words from 16 in, the end part (switch, chevron or a button as
/// wide as its word) in its own box. A words-only row has no end part.
pub(crate) fn settings_row_grid(r: &mut Renderer, pal: &Palette, d: f32, card: Rect, kind: &manga_core::ui::SetRowKind) -> gp::RowGrid {
    use manga_core::ui::SetRowKind as RowKind;
    let end = match kind {
        RowKind::Toggle(_) => gp::RowEnd::Switch,
        RowKind::Action(a) if !a.is_empty() => gp::RowEnd::Button((r.measure(a, pal.px(Role::Button, d), 84.0 * d, pal.weight(Role::Button)) + 32.0 * d).max(ACTION_W.with(|c| c.get()))),
        RowKind::Info | RowKind::Heading => gp::RowEnd::None,
        _ => gp::RowEnd::Glyph,
    };
    gp::row_grid(card, gp::RowLead::None, end, d)
}

/// One row of a settings page: a name, a grey note (wrapped to as many as three lines, the
/// row `row_h` high as tall as they need) and the end part (a value, a switch or a button),
/// in the frame `fx`, `fw` wide with its top at `y`. A section's own page and the wide
/// Settings page draw their rows with this.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_settings_row(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    d: f32,
    (fx, fw): (f32, f32),
    y: f32,
    row_h: f32,
    i: usize,
    title: &str,
    sub: &str,
    kind: &manga_core::ui::SetRowKind,
    blocked: bool,
    pick: bool,
) {
    use manga_core::ui::SetRowKind as RowKind;
    let modern = pal.round;
    let tcol = if blocked { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    // The room the note has before the end part: the same number the layout used to count
    // its lines, and the drawing wraps in.
    let room = st.settings_note_room_px(kind, fx, fw);
    let lines = crate::parts::wrap_note(r, sub, pal.px(Role::RowDesc, d), room, pal.weight(Role::RowDesc), manga_core::ui::NOTE_MAX_LINES);
    let name_room = st.settings_name_room_px(kind, fx, fw);
    let names = crate::parts::wrap_note(r, title, pal.px(Role::RowTitle, d), name_room, pal.weight(Role::RowTitle), manga_core::ui::NAME_MAX_LINES);
    let step = st.settings_row_h_px(3) - st.settings_row_h_px(2);
    if modern {
        if i > 0 {
            let card = Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h);
            crate::settings_draw::rule(batch, pal, d, card, y);
        }
    } else {
        batch.rect(Rect::new(fx, y, fw, row_h - d), Rgba::hex(bg(st)), 0.0);
        batch.rect(Rect::new(fx + 16.0 * d, y + row_h - d, fw - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
    }
    let (de, dcol, dwt) = (pal.px(Role::RowDesc, d), Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    if modern {
        // The row grid: the words from 16 in from the card, the grey lines, and the end
        // part (switch, chevron or a 36 dp button) in its own box; the words stop before it.
        let card = st.card_row_rect(Rect::new(fx, y, fw, row_h));
        let g = settings_row_grid(r, pal, d, card, kind);
        // The block of name lines and note lines is centred in the row.
        let (nn, nl) = (names.len().max(1) as f32, lines.len() as f32);
        let block = nn * gp::ROW_NAME_LINE_DP + if nl > 0.0 { 1.0 + nl * gp::ROW_DESC_LINE_DP } else { 0.0 };
        let off = (row_h / d - block) * 0.5;
        let tb = off + gp::ROW_NAME_LINE_DP * 0.5 + 0.36 * 17.0;
        let db = off + nn * gp::ROW_NAME_LINE_DP + 1.0 + gp::ROW_DESC_LINE_DP * 0.5 + 0.36 * 13.0;
        for (k, &(a, b)) in names.iter().enumerate() {
            r.text(gl, batch, title[a..b].trim_end(), g.text_x, y + (tb + k as f32 * gp::ROW_NAME_LINE_DP) * d, pal.px(Role::RowTitle, d), name_room, tcol, pal.weight(Role::RowTitle));
        }
        for (k, &(a, b)) in lines.iter().enumerate() {
            r.text(gl, batch, sub[a..b].trim_end(), g.text_x, y + db * d + k as f32 * step, de, room, dcol, dwt);
        }
        if let Some(e) = g.end {
            let value_w = settings_value_w(r, pal, d, kind);
            match kind {
                RowKind::Toggle(on) => glass::draw_switch(batch, pal, d, e, *on),
                RowKind::Value(v) => {
                    // A pick list ends in the pop-up arrows, a page in `>`; the value is grey.
                    if pick {
                        draw_row_updown(batch, pal, d, e);
                    } else {
                        draw_row_chevron(batch, pal, d, e);
                    }
                    r.text(gl, batch, v, row_value_right(e, d, pick) - value_w, y + row_h * 0.5 + 0.36 * pal.px(Role::RowValue, d), pal.px(Role::RowValue, d), 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowValue));
                }
                RowKind::Action(a) if !a.is_empty() => crate::parts::draw_nested_button(gl, r, batch, pal, d, e, a, ButtonKind::Tinted, false),
                RowKind::Action(_) => draw_row_chevron(batch, pal, d, e),
                RowKind::Info | RowKind::Heading => {}
            }
        }
        return;
    }
    // The text on the left stops short of a long value on the right.
    let value_w = settings_value_w(r, pal, d, kind);
    let name_step = manga_core::ui::CLASSIC_NAME_LINE_DP * d;
    // With no grey note the name block stands in the middle of the row.
    let first_name = if lines.is_empty() {
        y + (row_h - names.len().max(1) as f32 * name_step) * 0.5 + name_step * 0.5 + 0.36 * pal.px(Role::RowTitle, d)
    } else {
        y + 28.0 * d
    };
    for (k, &(a, b)) in names.iter().enumerate() {
        r.text(gl, batch, title[a..b].trim_end(), fx + 18.0 * d + sh, first_name + k as f32 * name_step, pal.px(Role::RowTitle, d), name_room, tcol, pal.weight(Role::RowTitle));
    }
    let note_top = y + 49.0 * d + names.len().saturating_sub(1) as f32 * name_step;
    for (k, &(a, b)) in lines.iter().enumerate() {
        r.text(gl, batch, sub[a..b].trim_end(), fx + 18.0 * d + sh, note_top + k as f32 * step, de, room, dcol, dwt);
    }
    // The end part sits in the middle of the row, however tall it is.
    let mid = y + row_h * 0.5 + 4.0 * d;
    match kind {
        RowKind::Toggle(on) => draw_holo_switch(batch, pal, fx + fw - 62.0 * d - sh, y + (row_h - 22.0 * d) * 0.5, d, *on),
        RowKind::Value(v) => {
            r.text(gl, batch, v, fx + fw - value_w - 18.0 * d - sh, mid, pal.px(Role::RowValue, d), 132.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
        }
        RowKind::Action(a) if !a.is_empty() => {
            let aw = r.measure(a, pal.px(Role::RowValue, d), 84.0 * d, pal.weight(Role::RowValue));
            r.text(gl, batch, a, fx + fw - aw - 18.0 * d, mid, pal.px(Role::RowValue, d), 84.0 * d, Rgba::hex(pal.accent), pal.weight(Role::RowValue));
        }
        _ => {}
    }
}

/// A small picture of one look inside `c`, drawn with that look's own colours.
pub(crate) fn draw_look_preview(batch: &mut Batch, p: &Palette, c: Rect, d: f32) {
    let pv = Rect::new(c.x, c.y, c.w, c.h - 34.0 * d);
    let rad = p.r_card * 0.5 * d;
    batch.rect(pv, Rgba::hex(p.bg), rad);
    let pad = 10.0 * d;
    // Top tabs.
    let (tw, th) = ((pv.w - pad * 2.0 - 12.0 * d) / 3.0, 12.0 * d);
    let tab_r = if p.round { th * 0.5 } else { 0.0 };
    if !p.round {
        batch.rect(Rect::new(pv.x, pv.y, pv.w, th + pad), Rgba::hex(p.bar), 0.0);
    }
    for i in 0..3 {
        let col = if i == 0 { p.accent } else { p.div };
        batch.rect(Rect::new(pv.x + pad + i as f32 * (tw + 6.0 * d), pv.y + pad * 0.5 + if p.round { pad * 0.5 } else { 0.0 }, tw, th), Rgba::hex(col), tab_r);
    }
    // A 3 by 2 grid of tiles.
    let gy = pv.y + pad + th + pad * 1.3;
    let bar_h = 14.0 * d;
    let gh = pv.y + pv.h - bar_h - pad * 1.6 - gy;
    let (gw, gap) = ((pv.w - pad * 2.0 - 12.0 * d) / 3.0, 6.0 * d);
    let tile_h = ((gh - gap) * 0.5).max(1.0);
    let tile_r = if p.round { p.r_cover * 0.35 * d } else { 0.0 };
    for row in 0..2 {
        for col in 0..3 {
            batch.rect(Rect::new(pv.x + pad + col as f32 * (gw + gap), gy + row as f32 * (tile_h + gap), gw, tile_h), Rgba::hex(p.placeholder), tile_r);
        }
    }
    // Bottom bar: full width in Classic, a floating pill in Modern.
    if p.round {
        batch.rect(Rect::new(pv.x + pad * 1.5, pv.y + pv.h - bar_h - pad * 0.8, pv.w - pad * 3.0, bar_h), Rgba::hex(p.raised), bar_h * 0.5);
    } else {
        batch.rect(Rect::new(pv.x, pv.y + pv.h - bar_h, pv.w, bar_h), Rgba::hex(p.bar), 0.0);
    }
}

/// The look cards and, under Modern, the Theme and Frosted glass rows at the top of Appearance.
fn draw_appearance_head(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette) {
    use crate::palette::{MODERN_DARK, MODERN_LIGHT};
    let d = st.density;
    let top = st.header_bottom() - st.scroll_y;
    batch.rect(Rect::new(0.0, top, st.width, st.appearance_head_h()), Rgba::hex(bg(st)), 0.0);
    let modern = st.settings.look == Look::Modern;
    let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
    let cards = st.look_card_rects();
    let looks = [("Classic", &CLASSIC, Look::Classic), ("Modern", modern_pal, Look::Modern)];
    for (c, (name, p, look)) in cards.iter().zip(looks) {
        let on = st.settings.look == look;
        // Classic stays square; only the miniature inside shows Modern's corners.
        let rad = pal.r_card * d;
        batch.rect(*c, Rgba::hex(pal.card), rad);
        let inner = Rect::new(c.x + 8.0 * d, c.y + 8.0 * d, c.w - 16.0 * d, c.h - 16.0 * d);
        draw_look_preview(batch, p, inner, d);
        r.text(gl, batch, name, c.x + 14.0 * d, c.y + c.h - 14.0 * d, pal.px(Role::RowTitle, d), c.w - 56.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if on {
            batch.outline(*c, Rgba::hex(pal.accent), rad, 2.0 * d);
            draw_check_circle_icon(batch, c.x + c.w - 22.0 * d, c.y + c.h - 21.0 * d, d, Rgba::hex(pal.accent));
        } else {
            batch.outline(*c, Rgba::hex(pal.div), rad, 1.0 * d);
        }
    }
    if !modern {
        return;
    }
    let row = st.theme_row_rect();
    batch.rect(Rect::new(16.0 * d, row.y + row.h - d, st.width - 32.0 * d, d), Rgba::hex(pal.row_div), 0.0);
    r.text(gl, batch, "Theme", gp::LABEL_X_DP * d, row.y + 28.0 * d, pal.px(Role::RowTitle, d), st.width - 110.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let modes = [("Dark", ThemeMode::Dark), ("Light", ThemeMode::Light), ("System", ThemeMode::System)];
    let opts = st.theme_option_rects();
    let active = modes.iter().position(|(_, m)| st.settings.theme_mode == *m).unwrap_or(0);
    crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &[modes[0].0, modes[1].0, modes[2].0], active);
    // Frosted glass: a row on the grid, its switch in the end part and its one grey line cut
    // to the room before the switch.
    let g = st.frosted_row_rect();
    let grid = gp::row_grid(st.card_row_rect(g), gp::RowLead::None, gp::RowEnd::Switch, d);
    let (tb, _) = crate::parts::row_base(pal, g.h / d, 0);
    r.text(gl, batch, "Frosted glass", grid.text_x, g.y + tb * d, pal.px(Role::RowTitle, d), grid.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if let Some(e) = grid.end {
        glass::draw_switch(batch, pal, d, e, st.settings.frosted_glass);
    }
}

// --- 120Hz Full-Resolution GPU Manga Reader ---

fn draw_reader_screen(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    screen: (i32, i32),
    screen_u: (u32, u32),
) {
    manga_platform::gpu::clear(gl, screen);

    // What the reader says on its black page wears the look's own palette (loading, Retry, the
    // card between chapters).
    let wait_pal: &'static Palette = crate::palette::reader_content_palette(st);
    let d = st.density;
    let w = st.width;
    let h = st.height;

    let dual_active = st.is_dual_page_active();
    st.refresh_reader_texts();
    let retry_rect = st.reader_retry_rect();
    let bar = st.reader_bar();
    let bar_rtl = st.reader_bar_rtl();
    let scrubbing = st.scrubbing;
    let phase = st.spin_phase();
    let animating = &mut st.indicator_drawn;
    let Some(reader) = st.reader.as_mut() else { return };
    if !reader.pages.is_empty() {
        match reader.mode {
            ReaderMode::Webtoon => {
                // Resuming, or just switched here: hold the saved page at the top
                // while the pages above it are still being measured.
                if let Some(anchor) = reader.strip_anchor {
                    let mut y = 0.0f32;
                    for idx in 0..anchor.min(reader.pages.len()) {
                        let (pw, ph) = page_pass
                            .size(&reader.page_key(idx))
                            .or_else(|| reader.page_sizes.get(&idx).copied())
                            .unwrap_or((1080, 1600));
                        y += w * reader.zoom * (ph as f32 / pw.max(1) as f32);
                    }
                    reader.strip_scroll = y;
                }
                let mut cur_y = 0.0f32;
                let mut visible_center_page = reader.current_page;
                let mid_y = reader.strip_scroll + h * 0.5;
                for idx in 0..reader.pages.len() {
                    let key = reader.page_key(idx);
                    let (pw, ph) = page_pass
                        .size(&key)
                        .or_else(|| reader.page_sizes.get(&idx).copied())
                        .unwrap_or((1080, 1600));
                    let disp_w = w * reader.zoom;
                    let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
                    let top = cur_y - reader.strip_scroll;
                    if mid_y >= cur_y && mid_y < cur_y + disp_h {
                        visible_center_page = idx;
                    }
                    if top + disp_h >= -200.0 && top <= h + 200.0 {
                        let dst = Rect::new((w - disp_w) * 0.5 + reader.pan_x, top, disp_w, disp_h);
                        let drawn = page_pass.draw(gl, screen_u, &key, dst, 1.0);
                        if !drawn {
                            batch.rect(dst, Rgba::hex(0x141414), 0.0);
                            let retry = (idx == reader.current_page).then_some(retry_rect);
                            draw_page_wait(
                                gl, r, batch, wait_pal, animating, phase, d, w * 0.5, top + disp_h * 0.5, idx + 1,
                                reader.page_progress.get(&idx).copied(), reader.page_errors.get(&idx), retry,
                            );
                        }
                    }
                    cur_y += disp_h;
                }
                reader.strip_max_scroll = (cur_y - h).max(0.0);
                if reader.strip_anchor.is_none() && visible_center_page != reader.current_page {
                    reader.current_page = visible_center_page;
                    st.queue_reader_preloads();
                }
            }
            _ if dual_active => {
                // Auto Dual-Page on unfolded Fold / tablet (RTL: current on right, next on left; LTR: current on left, next on right)
                let half_w = w * 0.5;
                let is_rtl = reader.mode != ReaderMode::Ltr;
                let drag = if reader.zoom <= 1.01 { reader.page_drag_x } else { 0.0 };
                let step_w = w + 16.0 * d;

                let draw_pair = |page_pass: &mut PagePass, base_idx: usize, off_x: f32, zoom: f32, px: f32, py: f32| {
                    let i0 = base_idx;
                    let i1 = base_idx + 1;
                    // Check if next page is a wide spread — if so, don't squish it into half width
                    let next_is_wide = reader
                        .page_sizes
                        .get(&i1)
                        .is_some_and(|&(pw, ph)| pw as f32 > ph.max(1) as f32 * 1.15);
                    let slots: [(f32, usize); 2] = if is_rtl {
                        [(half_w, i0), (0.0, i1)]
                    } else {
                        [(0.0, i0), (half_w, i1)]
                    };
                    for (slot_x, idx) in slots {
                        if idx >= reader.pages.len() || (idx == i1 && next_is_wide) {
                            continue;
                        }
                        let key = reader.page_key(idx);
                        if let Some((pw, ph)) = page_pass.size(&key) {
                            let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * zoom;
                            let dw = pw as f32 * scale;
                            let dh = ph as f32 * scale;
                            // Hug the center spine seamlessly just like an open manga tankobon!
                            let dx = if slot_x < 1.0 {
                                half_w - dw + px + off_x
                            } else {
                                half_w + px + off_x
                            };
                            let dy = (h - dh) * 0.5 + py;
                            page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0);
                        }
                    }
                };

                draw_pair(page_pass, reader.current_page, drag, reader.zoom, reader.pan_x, reader.pan_y);
                // Halves still loading (or failed): spinner / error in their place.
                let base = reader.current_page;
                let halves: [(f32, usize); 2] = if is_rtl { [(half_w, base), (0.0, base + 1)] } else { [(0.0, base), (half_w, base + 1)] };
                let mut retry_shown = false;
                for (slot_x, idx) in halves {
                    if idx >= reader.pages.len() || page_pass.size(&reader.page_key(idx)).is_some() {
                        continue;
                    }
                    let err = reader.page_errors.get(&idx);
                    let retry = (err.is_some() && !retry_shown && drag.abs() < 1.0).then_some(retry_rect);
                    retry_shown |= retry.is_some();
                    draw_page_wait(
                        gl, r, batch, wait_pal, animating, phase, d, slot_x + half_w * 0.5 + drag, h * 0.5, idx + 1,
                        reader.page_progress.get(&idx).copied(), err, retry,
                    );
                }
                if drag.abs() > 0.5 {
                    let (neighbor_delta, neighbor_off): (isize, f32) = if drag > 0.0 {
                        (if is_rtl { 2 } else { -2 }, drag - step_w)
                    } else {
                        (if is_rtl { -2 } else { 2 }, drag + step_w)
                    };
                    let n_idx = reader.current_page as isize + neighbor_delta;
                    if n_idx >= 0 && (n_idx as usize) < reader.pages.len() {
                        draw_pair(page_pass, n_idx as usize, neighbor_off, 1.0, 0.0, 0.0);
                    }
                }
            }
            _ => {
                // 120Hz ViewPager-style Paged RTL / LTR with live neighbor slide!
                let cur = reader.current_page;
                let drag = if reader.zoom <= 1.01 { reader.page_drag_x } else { 0.0 };
                let step_w = w + 16.0 * d;
                let is_rtl = reader.mode == ReaderMode::Rtl;

                let draw_single = |page_pass: &mut PagePass, idx: usize, off_x: f32, zoom: f32, px: f32, py: f32| -> bool {
                    let key = reader.page_key(idx);
                    if let Some((pw, ph)) = page_pass.size(&key) {
                        let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * zoom;
                        let dw = pw as f32 * scale;
                        let dh = ph as f32 * scale;
                        let dx = (w - dw) * 0.5 + px + off_x;
                        let dy = (h - dh) * 0.5 + py;
                        page_pass.draw(gl, screen_u, &key, Rect::new(dx, dy, dw, dh), 1.0)
                    } else {
                        false
                    }
                };

                if !draw_single(page_pass, cur, drag, reader.zoom, reader.pan_x, reader.pan_y) {
                    let retry = (drag.abs() < 1.0).then_some(retry_rect);
                    draw_page_wait(
                        gl, r, batch, wait_pal, animating, phase, d, w * 0.5 + drag, h * 0.5, cur + 1,
                        reader.page_progress.get(&cur).copied(), reader.page_errors.get(&cur), retry,
                    );
                }

                // Draw adjacent page sliding in seamlessly alongside the finger!
                if drag.abs() > 0.5 {
                    let (neighbor_delta, neighbor_off): (isize, f32) = if drag > 0.0 {
                        // Dragging right reveals page on the left (next in RTL, prev in LTR)
                        (if is_rtl { 1 } else { -1 }, drag - step_w)
                    } else {
                        // Dragging left reveals page on the right (prev in RTL, next in LTR)
                        (if is_rtl { -1 } else { 1 }, drag + step_w)
                    };
                    let n_idx = cur as isize + neighbor_delta;
                    if n_idx >= 0 && (n_idx as usize) < reader.pages.len() {
                        draw_single(page_pass, n_idx as usize, neighbor_off, 1.0, 0.0, 0.0);
                    }
                }
            }
        }
    } else if reader.loading_pages {
        draw_wait_label(gl, r, batch, wait_pal, animating, phase, d, w * 0.5, h * 0.5, "Loading chapter...", w - 32.0 * d);
    } else if let Some(fail) = st.reader_chapter_failure() {
        // A chapter that would not load: a title, the fault in plain words (wrapped, never
        // cut; Classic keeps its red, Modern uses its own error colour), and Retry where
        // asking again can help. All of it centred on the screen.
        let ink = if wait_pal.round { Rgba::hex(wait_pal.error_text) } else { Rgba::hex(0xFF4444) };
        let (cx, cy) = (w * 0.5, h * 0.5);
        let wide = (w - 40.0 * d).min(360.0 * d);
        let (em, line_h) = (14.0 * d, 20.0 * d);
        let lines = wrap_lines(r, &fail.detail, em, wide, 4, Weight::Regular);
        // The block ends just above the Retry button, however many lines it takes.
        let first = cy + 26.0 * d - (lines.len().max(1) - 1) as f32 * line_h;
        let head = wait_pal.px(Role::Heading, d);
        let tw = r.measure(fail.title, head, w, wait_pal.weight(Role::Heading));
        let title_ink = if wait_pal.round { Rgba::hex(wait_pal.text) } else { Rgba::hex(0xE0E0E0) };
        r.text(gl, batch, fail.title, cx - tw * 0.5, first - 28.0 * d, head, w, title_ink, wait_pal.weight(Role::Heading));
        for (i, line) in lines.iter().enumerate() {
            let lw = r.measure(line, em, w, Weight::Regular);
            r.text(gl, batch, line, cx - lw * 0.5, first + i as f32 * line_h, em, w, ink, Weight::Regular);
        }
        if fail.retry {
            draw_retry_button(gl, r, batch, wait_pal, d, st.reader_retry_rect());
        }
    }

    if st.chapter_card().is_some() {
        draw_chapter_card(gl, r, batch, st);
    }

    let modern = st.modern();
    if let Some(reader) = st.reader.as_ref() {
        let form = st.bars_form();
        if modern && (reader.hud_visible || form > 0.003) {
            // The bars form and leave over a short spring (glass by its own materialise).
            let from = batch.len();
            crate::media_draw::draw_reader_hud(gl, r, batch, st);
            let to = batch.len();
            crate::overlay_motion::fade_range(batch, from, to, form);
            // The small page count in the corner takes over as the bars leave and gives way as
            // they form.
            if !reader.pages.is_empty() && !reader.hint && form < 0.997 {
                let from = batch.len();
                crate::media_draw::draw_reader_corner_count(gl, r, batch, st);
                let to = batch.len();
                crate::overlay_motion::fade_range(batch, from, to, st.corner_count_form());
            }
        } else if reader.hud_visible {
            let top_h = st.top_ins + 54.0 * d;
            batch.rect(Rect::new(0.0, 0.0, w, top_h), Rgba::hex(0x141414), 0.0);
            batch.rect(Rect::new(0.0, top_h - 2.0 * d, w, 2.0 * d), Rgba::hex(0x33B5E5), 0.0);
            let ty = st.top_ins + 34.0 * d;
            draw_back_arrow(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(0x33B5E5));
            let ch_title = reader.chapter().map(|c| c.name.as_str()).unwrap_or(&reader.manga.title);
            // One settings button (a gear) at the right: modes, sharpening, screen on.
            let gear = st.reader_settings_button();
            let gear_on = st.reader_sheet_open;
            if gear_on {
                batch.rect(gear, Rgba::hex(0x33B5E5).with_alpha(0.22), 0.0);
            }
            draw_menu_icon(batch, &CLASSIC, gear.x + gear.w * 0.5, gear.y + gear.h * 0.5, d, MenuIcon::Settings, Rgba::hex(0x33B5E5));
            let npu_left = gear.x - 8.0 * d;

            let tl_switch = st.reader_translate_switch();
            let title_right = tl_switch.map_or(npu_left, |s| s.x);
            if let Some(sw) = tl_switch {
                let on = st.settings.show_translated;
                let (lbl, fg, bg) = if on {
                    ("Translated", Rgba::hex(0x99CC00), Rgba::hex(0x99CC00).with_alpha(0.26))
                } else {
                    ("Original", Rgba::hex(0x9A9A9A), Rgba::hex(0x404040).with_alpha(0.45))
                };
                batch.rect(sw, bg, 0.0);
                let lw = r.measure(lbl, 13.0 * d, sw.w, Weight::Bold);
                r.text(gl, batch, lbl, sw.x + (sw.w - lw) * 0.5, ty - 1.0 * d, 13.0 * d, sw.w, fg, Weight::Bold);
            }
            let title_max_w = (title_right - 60.0 * d).max(40.0 * d);
            r.text(gl, batch, ch_title, 52.0 * d, ty, 15.0 * d, title_max_w, Rgba::hex(0xF5F5F5), Weight::Bold);


            let bot_h = 74.0 * d + st.bot_ins;
            let bot_top = h - bot_h;
            batch.rect(Rect::new(0.0, bot_top, w, bot_h), Rgba::hex(0x141414), 0.0);
            // Right-to-left: "Next chapter" on the left, page 1 at the right end of the bar. The
            // glyphs are the same either way (an arrow against a bar); the words are gone.
            let (lcol, rcol) = if bar_rtl { (0x33B5E5, 0x9A9A9A) } else { (0x9A9A9A, 0x33B5E5) };
            let side = bar.x;
            let gy = bot_top + 26.0 * d;
            glass::draw_line_icon(batch, LineIcon::SkipPrev, side * 0.5, gy, 24.0 * d, Rgba::hex(lcol));
            glass::draw_line_icon(batch, LineIcon::SkipNext, w - side * 0.5, gy, 24.0 * d, Rgba::hex(rcol));

            let bar_x = bar.x;
            let bar_w = bar.w;
            let bar_y = bot_top + 24.0 * d;
            batch.rect(Rect::new(bar_x, bar_y, bar_w, 6.0 * d), Rgba::hex(0x303030), 0.0);
            let total = reader.pages.len().max(1);
            let frac = if total > 1 { reader.current_page as f32 / (total - 1) as f32 } else { 1.0 };
            let fill = (bar_w * frac).max(8.0 * d);
            let fill_x = if bar_rtl { bar_x + bar_w - fill } else { bar_x };
            batch.rect(Rect::new(fill_x, bar_y, fill, 6.0 * d), Rgba::hex(0x33B5E5), 0.0);
            // A handle to grab, bigger while dragging, with the page number above it.
            let knob_x = if bar_rtl { bar_x + bar_w * (1.0 - frac) } else { bar_x + bar_w * frac };
            let knob_r = if scrubbing { 11.0 * d } else { 8.0 * d };
            batch.circle(knob_x, bar_y + 3.0 * d, knob_r, Rgba::hex(0x33B5E5));
            if scrubbing {
                let lbl = format!("{}", reader.current_page + 1);
                let lw = r.measure(&lbl, 16.0 * d, w, Weight::Bold);
                let bw = (lw + 24.0 * d).max(44.0 * d);
                let bx = (knob_x - bw * 0.5).clamp(4.0 * d, w - bw - 4.0 * d);
                let by = bar_y - 52.0 * d;
                batch.rect(Rect::new(bx, by, bw, 36.0 * d), Rgba::hex(0x33B5E5), 0.0);
                r.text(gl, batch, &lbl, bx + (bw - lw) * 0.5, by + 25.0 * d, 16.0 * d, bw, Rgba::hex(0x000000), Weight::Bold);
            }

            let pg_lbl = &st.reader_texts.0;
            let pw = r.measure(pg_lbl, 13.0 * d, w, Weight::Bold);
            r.text(gl, batch, pg_lbl, (w - pw) * 0.5, bot_top + 56.0 * d, 13.0 * d, w, Rgba::hex(0xF5F5F5), Weight::Bold);
        } else if !reader.pages.is_empty() && !reader.hint && modern {
            crate::media_draw::draw_reader_corner_count(gl, r, batch, st);
        } else if !reader.pages.is_empty() && !reader.hint && !st.reader_sheet_open {
            // With the bars hidden, a small page count stays in the bottom corner (not under the settings list).
            let lbl = &st.reader_texts.1;
            let lw = r.measure(lbl, 12.5 * d, w, Weight::Bold);
            let (bw, bh) = (lw + 16.0 * d, 24.0 * d);
            let bx = w - bw - 10.0 * d;
            let by = h - st.bot_ins - bh - 8.0 * d;
            batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(0x000000).with_alpha(0.55), 0.0);
            r.text(gl, batch, lbl, bx + 8.0 * d, by + 17.0 * d, 12.5 * d, bw, Rgba::hex(0xF5F5F5).with_alpha(0.85), Weight::Bold);
        }
        let zones = st.reader_hint_zones();
        if !zones.is_empty() {
            // Modern: the reader palette (its dark bar colour, soft white words) and round
            // pills, no glass; Classic keeps its black boxes and blue lines.
            let rp = crate::media_draw::media_pal(st);
            let (hint_ink_c, hint_soft_c) = crate::media_draw::media_inks(st);
            let hint_fill = |a: f32| if modern { Rgba::hex(rp.glass).with_alpha(a) } else { Rgba::hex(0x000000).with_alpha(a) };
            let hint_radius = |h: f32| if modern { h * 0.5 } else { 0.0 };
            let hint_line = if modern { hint_soft_c.with_alpha(0.35) } else { Rgba::hex(0x33B5E5).with_alpha(0.6) };
            let hint_edge = if modern { hint_soft_c.with_alpha(0.4) } else { Rgba::hex(0x33B5E5) };
            let (hint_ink, hint_weight) = if modern { (hint_ink_c, rp.weight(Role::Chip)) } else { (Rgba::hex(0xF5F5F5), Weight::Bold) };
            batch.rect(Rect::new(0.0, 0.0, w, h), Rgba::hex(0x000000).with_alpha(0.6), 0.0);
            for (i, (z, lbl)) in zones.iter().enumerate() {
                if i > 0 {
                    batch.rect(Rect::new(z.x, 0.0, 1.0 * d, h), hint_line, 0.0);
                }
                let max = z.w - 16.0 * d;
                let em = 15.0 * d;
                // A narrow phone zone: one word per line rather than a cut-off label.
                let lines: Vec<&str> = if r.measure(lbl, em, w, hint_weight) > max {
                    lbl.split(' ').collect()
                } else {
                    vec![lbl.as_str()]
                };
                let top = h * 0.5 - (lines.len() as f32 - 1.0) * 10.0 * d;
                // A dark pill behind the words, so they read over bright pages.
                let widest = lines.iter().map(|l| r.measure(l, em, max, hint_weight)).fold(0.0, f32::max);
                let pill = Rect::new(z.x + (z.w - widest) * 0.5 - 12.0 * d, top - 22.0 * d, widest + 24.0 * d, lines.len() as f32 * 20.0 * d + 16.0 * d);
                batch.rect(pill, hint_fill(0.8), hint_radius(pill.h));
                for (k, line) in lines.iter().enumerate() {
                    let lw = r.measure(line, em, max, hint_weight);
                    let y = top + k as f32 * 20.0 * d;
                    r.text(gl, batch, line, z.x + (z.w - lw) * 0.5, y, em, max, hint_ink, hint_weight);
                }
            }
            // A state label only: how the title reads.
            let more = st.reader_hint_state().to_string();
            // In a dark pill like the zone names, so it isn't missed.
            let mw = r.measure(&more, 13.0 * d, w - 32.0 * d, hint_weight);
            let pill = Rect::new((w - mw) * 0.5 - 14.0 * d, h - st.bot_ins - 62.0 * d, mw + 28.0 * d, 34.0 * d);
            batch.rect(pill, hint_fill(0.85), hint_radius(pill.h));
            batch.outline(pill, hint_edge, hint_radius(pill.h), 1.0 * d);
            r.text(gl, batch, &more, (w - mw) * 0.5, pill.y + 22.0 * d, 13.0 * d, w - 32.0 * d, hint_ink, hint_weight);
        }
    }

    if st.pop_glass() {
        draw_reader_panel(gl, r, batch, st);
    } else if st.reader_sheet_open {
        draw_reader_sheet(gl, r, batch, st, false);
    }
    crate::jump_draw::draw_jump_panel(gl, r, batch, st);

    draw_hover(gl, r, batch, st);
    // A message forms and leaves here as it does on the other pages.
    let pill_from = batch.len();
    draw_toast(gl, r, batch, st);
    let pill_to = batch.len();
    crate::overlay_motion::finish(batch, st, (pill_from, pill_from), (pill_from, pill_to));
    crate::big_draw::draw_over(gl, r, batch, st);
    r.draw_layer(gl, batch, screen, false);
}

/// The reader's settings list along the bottom: the four reading modes with the current one
/// ticked, "Use for every series" when this series differs, then two switches.
/// The reader's settings as the glass panel that grows out of the settings button (Modern with
/// Frosted glass on): the reader's dark glass, no dim over the page.
fn draw_reader_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::ReaderSettings) else { return };
    let from = batch.len();
    if st.reader_sheet_open {
        crate::grow::flat_lenses(|| draw_reader_sheet(gl, r, batch, st, true));
    }
    // Solid: the bars are still drawn behind it and must not show through the words.
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: crate::media_draw::media_pal(st), fill: Fill::Solid, under: 0 });
}

fn draw_reader_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, grown: bool) {
    use manga_core::ui::SheetRow;
    let Some(reader) = st.reader.as_ref() else { return };
    let d = st.density;
    // Dim the page so the list reads as on top of it (the grown panel hangs from a button: no dim).
    if !grown {
        batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(0x000000).with_alpha(0.45), 0.0);
    }
    let p = st.reader_sheet_rect();
    // Modern: the reader's dark glass, like its bars. Classic: the square dark panel.
    let modern = st.modern();
    let rpal = crate::media_draw::media_pal(st);
    let (accent, ink, soft) = if modern {
        let (i, so) = crate::media_draw::media_inks(st);
        (Rgba::hex(rpal.accent), i, so)
    } else {
        (Rgba::hex(0x33B5E5), Rgba::hex(0xF5F5F5), Rgba::hex(0x9A9A9A))
    };
    if grown {
        // The glass is drawn by `grow`.
    } else if modern {
        // Solid: the bars are still drawn behind it and must not show through the words.
        glass::glass_surface(batch, rpal, d, p, gp::SHEET_R_DP * d, Fill::Solid, 0, true);
    } else {
        batch.rect(p, Rgba::hex(0x141414), 0.0);
        batch.outline(p, Rgba::hex(0x33B5E5).with_alpha(0.5), 0.0, 1.0 * d);
    }
    let pad = 18.0 * d;
    if modern {
        // The kit's header: grabber, round X and the title beside it (solid glass like the bars).
        let bar = st.reader_sheet_bar();
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, rpal, &bar, "Reading mode", Fill::Solid, 0);
    } else {
        r.text(gl, batch, "Reading mode for this series", p.x + pad, p.y + 28.0 * d, 13.0 * d, p.w - 2.0 * pad, soft, Weight::Bold);
    }
    let rows = st.reader_sheet_rows();
    for (rect, row) in rows {
        if st.reader_sheet_gap_before(row) {
            batch.rect(Rect::new(p.x + pad, rect.y - 6.0 * d, p.w - 2.0 * pad, d), if modern { Rgba::hex(0xFFFFFF).with_alpha(0.1) } else { Rgba::hex(0x262626) }, 0.0);
        }
        let (title, on) = match row {
            SheetRow::Mode(m) => (m.label().to_string(), Some(reader.mode == m)),
            SheetRow::MakeDefault => (format!("Use {} for every new series", reader.mode.label()), None),
            SheetRow::Sharpen => ("Sharpen pages".to_string(), Some(st.settings.npu_upscale)),
            SheetRow::KeepAwake => ("Keep the screen on".to_string(), Some(st.settings.keep_screen_on)),
        };
        let text_w = p.w - 2.0 * pad - 60.0 * d;
        if row == SheetRow::MakeDefault {
            r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.0 * d, 13.5 * d, text_w, accent, palette(st).weight(Role::RowTitle));
            continue;
        }
        let is_mode = matches!(row, SheetRow::Mode(_));
        let picked = is_mode && on == Some(true);
        if picked {
            batch.rect(Rect::new(p.x + 6.0 * d, rect.y + 3.0 * d, p.w - 12.0 * d, rect.h - 6.0 * d), if modern { glass::on_fill(rpal) } else { accent.with_alpha(0.14) }, if modern { 20.0 * d } else { 0.0 });
        }
        let col = if picked { accent } else { ink };
        r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.5 * d, 15.0 * d, text_w, col, palette(st).weight(Role::RowTitle));
        let cx = p.x + p.w - pad - 12.0 * d;
        let cy = rect.y + rect.h * 0.5;
        if modern {
            if is_mode {
                glass::draw_tick(batch, rpal, d, cx, cy, picked);
            } else {
                let sw = Rect::new(p.x + p.w - pad - gp::SWITCH_W_DP * d, cy - gp::SWITCH_H_DP * d * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
                glass::draw_switch(batch, rpal, d, sw, on == Some(true));
            }
        } else if is_mode {
            // Classic's chosen mode: the shared square, filled with a white check.
            draw_holo_checkbox(batch, &CLASSIC, cx - 10.0 * d, cy - 10.0 * d, d, picked);
        } else {
            draw_holo_switch(batch, &CLASSIC, p.x + p.w - pad - 44.0 * d, cy - 11.0 * d, d, on == Some(true));
        }
    }
}

fn draw_toast(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(msg) = st.active_toast() else { return };
    // The glass page's messages with a button are the Message board's pill.
    if crate::pages_draw::draw_message_pill(gl, r, batch, st) {
        return;
    }
    let d = st.density;
    if let Some((bx, btn)) = st.toast_action_rects() {
        // A message with a button: full width, the button on the right.
        let rad = if pal.round { (pal.r_card * d).min(bx.h * 0.5) } else { 0.0 };
        batch.rect(bx, Rgba::hex(pal.toast).with_alpha(0.97), rad);
        batch.outline(bx, if pal.round { Rgba::hex(pal.text).with_alpha(0.10) } else { Rgba::hex(pal.accent) }, rad, 1.0 * d);
        batch.line(btn.x, btn.y + 10.0 * d, btn.x, btn.y + btn.h - 10.0 * d, 1.0 * d, Rgba::hex(pal.accent).with_alpha(0.5));
        let text_w = btn.x - bx.x - 24.0 * d;
        let (em, lh) = (pal.px(Role::Chip, d), 17.0 * d);
        let full = r.measure(msg, em, text_w * 8.0, pal.weight(Role::Chip));
        let lines = ((full / text_w).ceil() as usize).clamp(1, 3);
        let first = bx.y + (bx.h - lines as f32 * lh) * 0.5 + 12.5 * d;
        draw_wrapped_text(gl, r, batch, msg, bx.x + 14.0 * d, first, em, lh, text_w, 3, Rgba::hex(pal.text), pal.weight(Role::Chip));
        let label = st.toast_action().map_or("", |a| a.label());
        let lw = r.measure(label, pal.px(Role::Button, d), btn.w, pal.weight(Role::Button));
        r.text(gl, batch, label, btn.x + (btn.w - lw) * 0.5, btn.y + btn.h * 0.5 + 5.0 * d, pal.px(Role::Button, d), btn.w, Rgba::hex(pal.accent), pal.weight(Role::Button));
        return;
    }
    let cx = st.content_left();
    let cw = st.content_width();
    let (em, lh) = (pal.px(Role::Chip, d), 18.0 * d);
    let text_max = (cw - 60.0 * d).min(560.0 * d);
    let lines = wrap_lines(r, msg, em, text_max, 3, pal.weight(Role::Chip));
    let tw = lines.iter().map(|l| r.measure(l, em, text_max, pal.weight(Role::Chip))).fold(0.0, f32::max);
    let bw = tw + 28.0 * d;
    let bh = 18.0 * d + lines.len() as f32 * lh;
    let bx = cx + (cw - bw) * 0.5;
    let by = st.toast_bottom() - bh;
    let rad = if pal.round { (pal.r_card * d).min(bh * 0.5) } else { 0.0 };
    if pal.round && !pal.square {
        batch.glow(Rect::new(bx, by + 3.0 * d, bw, bh), Rgba::hex(0x000000).with_alpha(0.22), rad, 10.0 * d);
    }
    batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(pal.toast).with_alpha(0.95), rad);
    batch.outline(Rect::new(bx, by, bw, bh), if pal.round { Rgba::hex(pal.text).with_alpha(0.10) } else { Rgba::hex(pal.accent) }, rad, 1.0 * d);
    for (i, line) in lines.iter().enumerate() {
        r.text(gl, batch, line, bx + 14.0 * d, by + 22.0 * d + i as f32 * lh, em, text_max, Rgba::hex(pal.text), pal.weight(Role::Chip));
    }
}

/// Where the video goes: as large as fits, keeping its shape, centred.
pub fn video_rect(w: f32, h: f32, vw: i32, vh: i32) -> (f32, f32, f32, f32) {
    let ar = if vw > 0 && vh > 0 { vw as f32 / vh as f32 } else { 16.0 / 9.0 };
    if ar > w / h.max(1.0) {
        let th = w / ar;
        (0.0, (h - th) * 0.5, w, th)
    } else {
        let tw = h * ar;
        ((w - tw) * 0.5, 0.0, tw, h)
    }
}

/// On the desktop, videos play in mpv or VLC: the app's window says so and follows along.
/// Where the desktop's video picture goes: as large as fits, kept in shape, centred.
pub fn fit_picture(w: u32, h: u32, area_w: f32, area_h: f32) -> Rect {
    if w == 0 || h == 0 {
        return Rect::new(0.0, 0.0, area_w, area_h);
    }
    let s = (area_w / w as f32).min(area_h / h as f32);
    let (dw, dh) = ((w as f32 * s).round(), (h as f32 * s).round());
    Rect::new(((area_w - dw) / 2.0).floor(), ((area_h - dh) / 2.0).floor(), dw, dh)
}

pub(crate) fn fmt_ms(ms: i64) -> String {
    let t = ms.max(0) / 1000;
    let (h, m, sec) = (t / 3600, (t / 60) % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
}

/// A filled play triangle pointing right, drawn as thin lines.
fn draw_play_icon(batch: &mut Batch, cx: f32, cy: f32, size: f32, col: Rgba) {
    let n = (size * 1.2) as i32;
    for i in 0..=n {
        let t = i as f32 / n.max(1) as f32;
        let x = cx - size * 0.4 + t * size * 0.85;
        let half = size * 0.5 * (1.0 - t);
        batch.line(x, cy - half, x, cy + half, 1.6, col);
    }
}

/// Player controls drawn over the video.
fn draw_player_overlay(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::player::Hud;
    let d = st.density;
    let (w, h) = (st.width, st.height);
    let now = st.clock_ms;
    let Some(p) = st.player.as_ref() else { return };
    let title = p.manga.title.clone();
    let ep = p.episode().name.clone();
    let busy = p.error.is_none() && (p.loading || p.buffering);
    let error = p.error.clone();
    let osd = p.osd_visible && !p.locked;
    let locked = p.locked;
    let lock_hint = p.locked && now < p.lock_hint_until;
    let playing = p.playing;
    let (pos, dur) = (p.position_ms, p.duration_ms);
    let hud = p.hud.map(|(h, _)| h);
    let note = p.note.as_ref().filter(|(_, until)| now < *until).map(|(t, _)| t.clone());
    let mut quality = p.current_video().map(|v| v.title.clone()).unwrap_or_else(|| "Server".into());
    if st.player_narrow_bar() {
        quality = quality.split_whitespace().next().unwrap_or("Server").to_string();
    }
    let has_next = p.has_next_episode();
    let has_prev = p.has_prev_episode();
    let drawer = p.drawer_open;
    let skip_s = st.settings.player_skip_s;
    let drag_target = match p.hud {
        Some((Hud::Seek { target_ms, .. }, _)) if p.down.is_some() => Some(target_ms),
        _ => None,
    };

    let modern = st.modern();
    let form = st.bars_form();
    if modern && (osd || (form > 0.003 && !locked)) {
        let shown = drag_target.unwrap_or(pos);
        st.refresh_player_clock(shown);
        let from = batch.len();
        crate::media_draw::draw_player_controls(gl, r, batch, st, &title, &ep, busy, error.is_some(), playing, shown);
        let to = batch.len();
        crate::overlay_motion::fade_range(batch, from, to, form);
    } else if osd {
        let top = st.top_ins;
        batch.rect(Rect::new(0.0, 0.0, w, top + 64.0 * d), Rgba::hex(0x000000).with_alpha(0.55), 0.0);
        draw_back_arrow(batch, 28.0 * d, top + 32.0 * d, d, Rgba::hex(0xF5F5F5));
        let subs_shown = st.player_shows_subs_button();
        let right_edge = if st.player_shows_rotate() { st.player_rotate_rect().x } else { st.player_look_rect().x };
        let tw = (right_edge - 72.0 * d).max(60.0 * d);
        r.text(gl, batch, &title, 60.0 * d, top + 28.0 * d, 15.0 * d, tw, Rgba::hex(0xF5F5F5), Weight::Bold);
        r.text(gl, batch, &ep, 60.0 * d, top + 50.0 * d, 12.5 * d, tw, Rgba::hex(0x33B5E5), Weight::Regular);
        let q = st.player_quality_rect();
        batch.rect(q, Rgba::hex(0x33B5E5).with_alpha(0.18), 0.0);
        let qw = r.measure(&quality, 12.5 * d, q.w - 12.0 * d, Weight::Bold);
        r.text(gl, batch, &quality, q.x + ((q.w - qw) * 0.5).max(6.0 * d), q.y + 25.0 * d, 12.5 * d, q.w - 12.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
        if st.player_shows_lock() {
            let l = st.player_lock_rect();
            draw_menu_icon(batch, &CLASSIC, l.x + l.w * 0.5, l.y + l.h * 0.5, d, MenuIcon::Lock, Rgba::hex(0xF5F5F5));
        }
        if st.desktop {
            let f = st.player_fullscreen_rect();
            let ic = if st.window_full { crate::glass::LineIcon::Shrink } else { crate::glass::LineIcon::Expand };
            crate::glass::draw_line_icon(batch, ic, f.x + f.w * 0.5, f.y + f.h * 0.5, 22.0 * d, Rgba::hex(0xF5F5F5));
        }
        // Speed ("1x", lit when not normal) and the episode list.
        let sp = st.player_speed_rect();
        let fast = st.player.as_ref().is_some_and(|p| (p.speed - 1.0).abs() > 0.01);
        batch.rect(sp, Rgba::hex(0x33B5E5).with_alpha(if fast { 0.32 } else { 0.18 }), 0.0);
        let sl = st.player_speed_label();
        let sw = r.measure(&sl, 12.5 * d, sp.w, Weight::Bold);
        r.text(gl, batch, &sl, sp.x + (sp.w - sw) * 0.5, sp.y + 25.0 * d, 12.5 * d, sp.w, Rgba::hex(0x33B5E5), Weight::Bold);
        // Picture: the upscaler and smooth motion, lit while either is on.
        let lk = st.player_look_rect();
        let lit = st.settings.player_upscaler != "off" || st.settings.player_smooth > 0;
        batch.rect(lk, Rgba::hex(0x33B5E5).with_alpha(if lit { 0.32 } else { 0.18 }), 0.0);
        let lw = r.measure("Picture", 12.5 * d, lk.w - 8.0 * d, Weight::Bold);
        r.text(gl, batch, "Picture", lk.x + ((lk.w - lw) * 0.5).max(4.0 * d), lk.y + 25.0 * d, 12.5 * d, lk.w - 8.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
        if st.player_shows_rotate() {
            // Like its neighbours: a flat tinted chip, the icon in the accent.
            let rr = st.player_rotate_rect();
            batch.rect(rr, Rgba::hex(0x33B5E5).with_alpha(0.18), 0.0);
            crate::glass::draw_line_icon(batch, crate::glass::LineIcon::Rotate, rr.x + rr.w * 0.5, rr.y + rr.h * 0.5, 22.0 * d, Rgba::hex(0x33B5E5));
        }
        if st.player_shows_episodes_button() {
            let e = st.player_episodes_rect();
            let (ex, ey) = (e.x + e.w * 0.5, e.y + e.h * 0.5);
            for k in 0..3 {
                let ly = ey - 6.0 * d + k as f32 * 6.0 * d;
                batch.rect(Rect::new(ex - 9.0 * d, ly - d, 2.5 * d, 2.5 * d), Rgba::hex(0xF5F5F5), 1.2 * d);
                batch.rect(Rect::new(ex - 4.5 * d, ly - d, 13.0 * d, 2.2 * d), Rgba::hex(0xF5F5F5), 1.0 * d);
            }
        }
        if subs_shown {
            let c = st.player_subs_rect();
            let on = st.player.as_ref().is_some_and(|p| p.sub_track.is_some() || p.file_sub.is_some());
            let col = if on { Rgba::hex(0x33B5E5) } else { Rgba::hex(0x9A9A9A) };
            batch.outline(Rect::new(c.x + 6.0 * d, c.y + 8.0 * d, c.w - 12.0 * d, c.h - 16.0 * d), col, 0.0, 1.5 * d);
            let cw = r.measure("CC", 12.0 * d, c.w, Weight::Bold);
            r.text(gl, batch, "CC", c.x + (c.w - cw) * 0.5, c.y + 25.0 * d, 12.0 * d, c.w, col, Weight::Bold);
            if !on {
                // A dark edge under a white slash reads over any picture.
                let (x0, y0, x1, y1) = (c.x + 7.0 * d, c.y + c.h - 7.0 * d, c.x + c.w - 7.0 * d, c.y + 7.0 * d);
                batch.stroke(x0, y0, x1, y1, 5.0 * d, Rgba::hex(0x111111));
                batch.stroke(x0, y0, x1, y1, 2.5 * d, Rgba::hex(0xF5F5F5));
            }
        }

        // Centre: −skip, play / pause, +skip (none of it once the video failed).
        let failed = error.is_some();
        if !busy && !failed {
            let pr = st.player_play_rect();
            batch.rect(pr, Rgba::hex(0x000000).with_alpha(0.5), 0.0);
            let (cx, cy) = (pr.x + pr.w * 0.5, pr.y + pr.h * 0.5);
            if playing {
                batch.rect(Rect::new(cx - 11.0 * d, cy - 14.0 * d, 7.0 * d, 28.0 * d), Rgba::hex(0xF5F5F5), 1.5 * d);
                batch.rect(Rect::new(cx + 4.0 * d, cy - 14.0 * d, 7.0 * d, 28.0 * d), Rgba::hex(0xF5F5F5), 1.5 * d);
            } else {
                draw_play_icon(batch, cx + 3.0 * d, cy, 30.0 * d, Rgba::hex(0xF5F5F5));
            }
        }
        for dir in [-1, 1].into_iter().filter(|_| !failed) {
            let sr = st.player_skip_rect(dir);
            batch.rect(sr, Rgba::hex(0x000000).with_alpha(0.45), 0.0);
            let lbl = format!("{}{}", if dir < 0 { "−" } else { "+" }, skip_s);
            let lw = r.measure(&lbl, 14.0 * d, sr.w, Weight::Bold);
            r.text(gl, batch, &lbl, sr.x + (sr.w - lw) * 0.5, sr.y + sr.h * 0.5 + 5.0 * d, 14.0 * d, sr.w, Rgba::hex(0xF5F5F5), Weight::Bold);
        }

        // Bottom: seek bar with times, next episode.
        let bar = st.player_seekbar_rect();
        batch.rect(Rect::new(0.0, bar.y - 36.0 * d, w, h - bar.y + 36.0 * d), Rgba::hex(0x000000).with_alpha(0.5), 0.0);
        let shown = drag_target.unwrap_or(pos);
        let frac = if dur > 0 { (shown as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 };
        let ly = bar.y + bar.h * 0.5;
        batch.rect(Rect::new(bar.x, ly - 2.0 * d, bar.w, 4.0 * d), Rgba::hex(0xFFFFFF).with_alpha(0.25), 0.0);
        batch.rect(Rect::new(bar.x, ly - 2.0 * d, bar.w * frac, 4.0 * d), Rgba::hex(0x33B5E5), 0.0);
        batch.circle(bar.x + bar.w * frac, ly, 8.0 * d, Rgba::hex(0x33B5E5));
        r.text(gl, batch, &fmt_ms(shown), bar.x, bar.y - 6.0 * d, 12.5 * d, 120.0 * d, Rgba::hex(0xF5F5F5), Weight::Bold);
        let dl = fmt_ms(dur);
        let dw = r.measure(&dl, 12.5 * d, 120.0 * d, Weight::Regular);
        r.text(gl, batch, &dl, bar.x + bar.w - dw, bar.y - 6.0 * d, 12.5 * d, 120.0 * d, Rgba::hex(0x9A9A9A), Weight::Regular);
        if has_prev && !failed {
            let pr = st.player_prev_rect();
            batch.rect(pr, Rgba::hex(0x000000).with_alpha(0.55), 0.0);
            batch.outline(pr, Rgba::hex(0x33B5E5), 0.0, 1.5 * d);
            let pw = r.measure("‹  Previous", 13.0 * d, pr.w, Weight::Bold);
            r.text(gl, batch, "‹  Previous", pr.x + (pr.w - pw) * 0.5, pr.y + 26.0 * d, 13.0 * d, pr.w, Rgba::hex(0x33B5E5), Weight::Bold);
        }
        if has_next && !failed {
            let nr = st.player_next_rect();
            batch.rect(nr, Rgba::hex(0x33B5E5), 0.0);
            let nw = r.measure("Next episode  ›", 13.0 * d, nr.w, Weight::Bold);
            r.text(gl, batch, "Next episode  ›", nr.x + (nr.w - nw) * 0.5, nr.y + 26.0 * d, 13.0 * d, nr.w, Rgba::hex(0x000000), Weight::Bold);
        }
    }

    if locked && lock_hint && modern {
        crate::media_draw::draw_unlock_hint(batch, st);
    } else if locked && lock_hint {
        let l = st.player_lock_rect();
        batch.rect(Rect::new(l.x - l.w * 0.1, l.y - l.h * 0.1, l.w * 1.2, l.h * 1.2), Rgba::hex(0x33B5E5).with_alpha(0.85), 0.0);
        draw_menu_icon(batch, &CLASSIC, l.x + l.w * 0.5, l.y + l.h * 0.5, d, MenuIcon::Lock, Rgba::hex(0x000000));
    }

    if let Some(hd) = hud {
        let text = match hd {
            Hud::Seek { target_ms, delta_ms } => {
                let sign = if delta_ms >= 0 { "+" } else { "−" };
                format!("{}  ({}{}s)", fmt_ms(target_ms), sign, delta_ms.abs() / 1000)
            }
            Hud::Brightness(v) => format!("Brightness  {}%", (v * 100.0).round() as i32),
            Hud::Volume(v) => format!("Volume  {}%", (v * 100.0).round() as i32),
            Hud::Speed(v) => format!("{} speed", manga_core::ui::speed_label(v)),
            Hud::Upscaler(name) => format!("Upscaler: {name}"),
            Hud::Smooth(0) => "Smooth motion: Off".to_string(),
            Hud::Smooth(n) => format!("Smooth motion: {n}x"),
        };
        let tw = r.measure(&text, 16.0 * d, w, Weight::Bold) + 32.0 * d;
        let hr = Rect::new((w - tw) * 0.5, h * 0.22, tw, 44.0 * d);
        batch.rect(hr, Rgba::hex(0x000000).with_alpha(0.65), if modern { 22.0 * d } else { 0.0 });
        r.text(gl, batch, &text, hr.x + 16.0 * d, hr.y + 29.0 * d, 16.0 * d, tw, Rgba::hex(0xF5F5F5), Weight::Bold);
    }

    if let Some(text) = note {
        // The player's own sentence about what it lowered, under the gesture label's place.
        let room = w * 0.9;
        let tw = (r.measure(&text, 15.0 * d, room, Weight::Bold) + 32.0 * d).min(room);
        let nr = st.player_note_rect(tw);
        batch.rect(nr, Rgba::hex(0x000000).with_alpha(0.65), if modern { 20.0 * d } else { 0.0 });
        r.text(gl, batch, &text, nr.x + 16.0 * d, nr.y + 26.0 * d, 15.0 * d, tw - 24.0 * d, Rgba::hex(0xF5F5F5), Weight::Bold);
    }

    if busy {
        let ph = st.spin_phase();
        if !st.player_torrent_replaces() {
            draw_spinner(batch, crate::palette::reader_content_palette(st), &mut st.indicator_drawn, ph, w * 0.5, h * 0.5, crate::loading::LARGE_DP * d);
        }
        crate::media_draw::draw_torrent_status(gl, r, batch, st);
    }
    if let Some(err) = error {
        // The reason wraps inside the card, and the card is as high as the words need.
        let pad = st.player_error_pad();
        let reason = capitalised(&err);
        let inner_w = ((st.width - 32.0 * d).min(320.0 * d) - 2.0 * pad).max(1.0);
        let reason_lines = wrap_lines(r, &reason, 12.5 * d, inner_w, manga_core::ui::PLAYER_ERROR_LINES_MAX, Weight::Regular);
        st.note_player_error_lines(reason_lines.len().max(1));
        let c = st.player_error_rect();
        let (bx, by, bw) = (c.x, c.y, c.w);
        let card = if modern { Rgba::hex(crate::media_draw::media_pal(st).glass).with_alpha(0.92) } else { Rgba::hex(0x181818).with_alpha(0.92) };
        batch.rect(c, card, if modern { 24.0 * d } else { 0.0 });
        r.text(gl, batch, "Can't play this video", bx + pad, by + pad + 12.0 * d, 15.0 * d, bw - 2.0 * pad, Rgba::hex(0xF5F5F5), Weight::Bold);
        for (i, line) in reason_lines.iter().enumerate() {
            r.text(gl, batch, line, bx + pad, by + pad + (38.0 + manga_core::ui::PLAYER_ERROR_LINE_DP * i as f32) * d, 12.5 * d, bw - 2.0 * pad, Rgba::hex(0xFF4444), Weight::Regular);
        }
        // The one action is a real button with its own label; the highlight (big-screen mode) is
        // drawn by the page's own focus frame.
        let b = st.player_error_button_rect();
        let label = st.player_error_words().1;
        batch.rect(b, Rgba::hex(0xFFFFFF).with_alpha(0.10), if modern { 22.0 * d } else { 0.0 });
        let lw = r.measure(&label, 14.0 * d, b.w - 16.0 * d, Weight::Bold);
        r.text(gl, batch, &label, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, 14.0 * d, b.w - 16.0 * d, Rgba::hex(crate::media_draw::media_pal(st).accent), Weight::Bold);
    }

    if st.pop_glass() {
        draw_player_panel(gl, r, batch, st);
    } else if drawer {
        draw_player_drawer(gl, r, batch, st);
    }
    crate::jump_draw::draw_jump_panel(gl, r, batch, st);
}

/// The player's settings as the glass panel that grows out of the button that opened it (Modern
/// with Frosted glass on); the lists inside cross-fade.
fn draw_player_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::PlayerSettings) else { return };
    let from = batch.len();
    if let Some(p) = st.player.as_ref().filter(|p| p.drawer_open) {
        let mut q = p.current_video().map(|v| v.title.clone()).unwrap_or_else(|| "Server".into());
        if st.player_narrow_bar() {
            q = q.split_whitespace().next().unwrap_or("Server").to_string();
        }
        crate::grow::flat_lenses(|| crate::media_draw::draw_player_drawer(gl, r, batch, st, &q, true));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::Frame { pal: crate::media_draw::media_pal(st), fill: Fill::Solid, under: 0 });
}

/// The server / quality list on the right.
fn draw_player_drawer(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let d = st.density;
    let Some(p) = st.player.as_ref() else { return };
    if st.modern() {
        let mut q = p.current_video().map(|v| v.title.clone()).unwrap_or_else(|| "Server".into());
        if st.player_narrow_bar() {
            q = q.split_whitespace().next().unwrap_or("Server").to_string();
        }
        crate::media_draw::draw_player_drawer(gl, r, batch, st, &q, false);
        return;
    }
    let dr = st.player_drawer_rect();
    batch.rect(dr, Rgba::hex(0x141414).with_alpha(0.97), 0.0);
    batch.rect(Rect::new(dr.x, 0.0, 2.0 * d, dr.h), Rgba::hex(0x33B5E5), 0.0);
    let items = st.player_panel_items();
    if !items.is_empty() {
        // Subtitles, speed or episodes: a title, then one line each, the current one lit.
        for (i, (label, on, act)) in items.into_iter().enumerate() {
            let row = st.player_drawer_row_rect(i);
            if row.y + row.h < 0.0 || row.y > st.height {
                continue;
            }
            if act.is_none() {
                r.text(gl, batch, &label, row.x + 20.0 * d, row.y + 32.0 * d, 13.0 * d, row.w - 32.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
                continue;
            }
            if let Some(manga_core::ui::PanelAct::NeedsAddon(_)) = act {
                // The line under a greyed choice: what it needs, small and grey.
                let em = 11.0 * d;
                for (k, line) in wrap_lines(r, &label, em, row.w - 64.0 * d, 2, Weight::Regular).iter().enumerate() {
                    r.text(gl, batch, line, row.x + 32.0 * d, row.y + 14.0 * d + k as f32 * 15.0 * d, em, row.w - 64.0 * d, Rgba::hex(0x9A9A9A), Weight::Regular);
                }
                continue;
            }
            let blocked = act.is_some_and(|a| st.panel_act_blocked(a));
            if on {
                batch.rect(Rect::new(row.x + 8.0 * d, row.y + 4.0 * d, row.w - 16.0 * d, row.h - 8.0 * d), Rgba::hex(0x33B5E5).with_alpha(0.2), 0.0);
            }
            let value = act.and_then(|a| st.player_panel_value(a));
            let vw = value.as_ref().map_or(0.0, |v| r.measure(v, 13.0 * d, row.w * 0.4, Weight::Regular));
            if let Some(v) = &value {
                r.text(gl, batch, v, row.x + row.w - 20.0 * d - vw, row.y + 32.0 * d, 13.0 * d, vw + 2.0, Rgba::hex(0x33B5E5), Weight::Regular);
            }
            let label_col = if blocked { 0x8A8A8A } else if on { 0x33B5E5 } else { 0xF5F5F5 };
            r.text(gl, batch, &label, row.x + 32.0 * d, row.y + 32.0 * d, 14.0 * d, row.w - 64.0 * d - vw, Rgba::hex(label_col), Weight::Regular);
        }
        return;
    }
    for (i, (si, vi)) in p.drawer_rows().into_iter().enumerate() {
        let row = st.player_drawer_row_rect(i);
        if row.y + row.h < 0.0 || row.y > st.height {
            continue;
        }
        let server = &p.servers[si];
        match vi {
            None => {
                let name = if server.name.is_empty() { "Videos".to_string() } else { server.name.clone() };
                let lbl = if server.lazy { st.neutral_words(&format!("{name}   (tap to load)")) } else { name };
                r.text(gl, batch, &lbl, row.x + 20.0 * d, row.y + 32.0 * d, 13.0 * d, row.w - 32.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
            }
            Some(v) => {
                let on = p.current == Some((si, v));
                if on {
                    batch.rect(Rect::new(row.x + 8.0 * d, row.y + 4.0 * d, row.w - 16.0 * d, row.h - 8.0 * d), Rgba::hex(0x33B5E5).with_alpha(0.2), 0.0);
                }
                let title = &server.videos[v].title;
                r.text(gl, batch, title, row.x + 32.0 * d, row.y + 32.0 * d, 14.0 * d, row.w - 44.0 * d, Rgba::hex(if on { 0x33B5E5 } else { 0xF5F5F5 }), Weight::Regular);
            }
        }
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;

    #[test]
    fn the_desktop_window_is_pure_black_and_the_phone_keeps_its_near_black() {
        let mut st = AppState::new(1.0);
        assert_eq!(bg(&st), 0x0C0C0C);
        st.desktop = true;
        assert_eq!(bg(&st), 0x000000);
    }
}

#[cfg(test)]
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
        // Real glass is on every page that has controls floating over the page (the reader and
        // the player choose their own: still page, picture, or solid).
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
        // Glass off draws no glass shape, so there is nothing to capture.
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(20.0, 100.0, 400.0, 88.0), 44.0, Fill::Solid, pal.bg, false);
        assert!(glass_strips(b.instances(), screen).is_empty());
        // A capsule and a round button on the same row share one strip.
        let mut b = Batch::new();
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(20.0, 100.0, 88.0, 88.0), 44.0, Fill::Frost, pal.bg, false);
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(500.0, 100.0, 280.0, 88.0), 44.0, Fill::Frost, pal.bg, false);
        glass::glass_surface(&mut b, pal, 2.0, Rect::new(40.0, 1400.0, 720.0, 124.0), 62.0, Fill::Frost, pal.bg, true);
        let strips = glass_strips(b.instances(), screen);
        assert_eq!(strips.len(), 2, "the header row and the bar: {strips:?}");
        assert_eq!((strips[0].x, strips[0].y, strips[0].w), (20.0, 100.0, 760.0));
        // Many rows are joined down to the most one capture takes.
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
        // A solid bar is the glass colour at full strength; a tinted control lies on the page.
        let pal = &crate::palette::MODERN_DARK;
        let mut b = Batch::new();
        glass::glass_surface(&mut b, pal, 3.0, Rect::new(10.0, 10.0, 200.0, 60.0), 30.0, Fill::Solid, pal.bg, true);
        assert!(b.instances().iter().any(|i| i.color == Rgba::hex(pal.glass).premul()), "solid glass is the glass colour");
        let mut t = Batch::new();
        glass::glass_surface(&mut t, pal, 3.0, Rect::new(10.0, 10.0, 200.0, 60.0), 30.0, Fill::Tint, pal.bg, false);
        assert!(t.instances().iter().any(|i| i.color == glass::glass_rgba(pal).premul()));
        // What a tinted control looks like, flattened (for the gaps of an icon drawn in it).
        let flat = glass_over(pal, pal.bg);
        assert_ne!(flat, pal.bg);
        assert_ne!(flat, pal.glass, "the page still shows through a little");
    }

    #[test]
    fn the_floating_bar_has_no_dots_made_of_many_rects() {
        // More's three dots are three filled circles (one shape each), not a row of specks.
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
        // One margin: the default inset of every card, list card and divider is the shared 16 dp.
        assert_eq!(CARD_INSET, MARGIN_DP);
        assert_eq!(PAGE_INSET, MARGIN_DP);
        assert_eq!(card_inset_dp(true), MARGIN_DP);
        let pal = &crate::palette::MODERN_DARK;
        for dp in [330.0_f32, 412.0] {
            let d = 2.0;
            let w = dp * d;
            let mut b = Batch::new();
            draw_row_cards(&mut b, pal, d, 0.0, w, (0.0, 3000.0), [(100.0, 150.0, true)].into_iter());
            draw_list_card(&mut b, pal, d, w, 400.0, 3, 100.0);
            draw_row_divider(&mut b, pal, d, 0.0, w, 52.0, 500.0);
            let inst = b.instances();
            assert_eq!(inst.len(), 3);
            for card in &inst[..2] {
                assert_eq!(card.rect[0], MARGIN_DP * d, "{dp} dp: card starts at the margin");
                assert_eq!(card.rect[0] + card.rect[2], w - MARGIN_DP * d, "{dp} dp: and ends at the margin");
            }
            // The divider starts at the text, 52 dp after the card's edge, and stops 16 dp short.
            assert_eq!(inst[2].rect[0], (MARGIN_DP + 52.0) * d);
            assert_eq!(inst[2].rect[0] + inst[2].rect[2], w - (MARGIN_DP + 16.0) * d + 0.0 * d);
        }
        // Classic draws no card at all: its rows run edge to edge.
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
        // The panel is a big panel: near-solid with an edge and a shadow, drawn flat (see
        // `draw_sidebar`), so no bend and no blur is made for it.
        assert!(!st.floating_bar());
    }
}

#[cfg(test)]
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

/// "1 episode", "2 episodes".
fn counted(n: i64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Phone wording for a mouse: "Tap" becomes "Click" on the desktop.
/// A reason in a few plain words starts with a capital.
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn says(st: &AppState, phone: &str) -> String {
    if st.big_on() {
        st.neutral_words(phone)
    } else if st.desktop {
        phone.replace("Tap ", "Click ").replace("tap ", "click ")
    } else {
        phone.to_string()
    }
}

#[cfg(test)]
mod says_tests {
    #[test]
    fn the_desktop_says_click_where_the_phone_says_tap() {
        let mut st = manga_core::ui::AppState::new(1.0);
        assert_eq!(super::says(&st, "Tap to try again"), "Tap to try again");
        st.desktop = true;
        assert_eq!(super::says(&st, "Tap to try again"), "Click to try again");
        assert_eq!(super::says(&st, "Reads x. Tap to add, tap twice to delete"), "Reads x. Click to add, click twice to delete");
    }

    #[test]
    fn one_episode_is_not_one_episodes() {
        assert_eq!(super::counted(1, "episode"), "1 episode");
        assert_eq!(super::counted(0, "chapter"), "0 chapters");
        assert_eq!(super::counted(12, "episode"), "12 episodes");
    }
}


// --- The first-start guide ---

/// One line of text centred vertically in a line box `lh` tall starting at `top`.
#[allow(clippy::too_many_arguments)]
fn setup_line(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, text: &str, x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    r.text(gl, batch, text, x, top + lh * 0.5 + em * 0.36, em, w, col, weight);
}

/// Text split into lines once (so the height it takes is known), then drawn line by line.
fn setup_paragraph(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, lines: &[String], x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    for (i, line) in lines.iter().enumerate() {
        setup_line(gl, r, batch, line, x, top + i as f32 * lh, lh, em, w, col, weight);
    }
}

/// Lines each centred in the column `x`..`x + w`.
#[allow(clippy::too_many_arguments)]
fn setup_paragraph_centered(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, lines: &[String], x: f32, top: f32, lh: f32, em: f32, w: f32, col: Rgba, weight: Weight) {
    for (i, line) in lines.iter().enumerate() {
        let lw = r.measure(line, em, w, weight).min(w);
        setup_line(gl, r, batch, line, x + (w - lw) * 0.5, top + i as f32 * lh, lh, em, w, col, weight);
    }
}

fn setup_centered(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, text: &str, b: Rect, em: f32, col: Rgba, weight: Weight) {
    let tw = r.measure(text, em, b.w, weight);
    r.text(gl, batch, text, b.x + (b.w - tw) * 0.5, b.y + b.h * 0.5 + em * 0.36, em, b.w, col, weight);
}

fn setup_tick(batch: &mut Batch, cx: f32, cy: f32, size: f32, width: f32, col: Rgba) {
    batch.stroke(cx - 0.32 * size, cy + 0.02 * size, cx - 0.08 * size, cy + 0.26 * size, width, col);
    batch.stroke(cx - 0.08 * size, cy + 0.26 * size, cx + 0.36 * size, cy - 0.24 * size, width, col);
}

/// A round-cornered box in Modern, a square one in Classic.
fn setup_box(batch: &mut Batch, pal: &Palette, d: f32, r: Rect, fill: Rgba, radius_dp: f32) {
    batch.rect(r, fill, if pal.round { radius_dp * d } else { 0.0 });
}

fn draw_setup(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let Screen::Setup(page) = st.screen else { return };
    let pal = palette(st);
    let d = st.density;
    let (_, w) = st.setup_column();
    let centred = page == SetupPage::Welcome;
    let band = matches!(page, SetupPage::Storage | SetupPage::Lists | SetupPage::Languages);
    let (text_c, sub_c, accent, on_accent) = (Rgba::hex(pal.text), Rgba::hex(pal.sub), Rgba::hex(pal.accent), Rgba::hex(pal.on_accent));
    let ok_c = Rgba::hex(if pal.round && st.dark() { 0x6FD39A } else { pal.green });

    // Every paragraph is split once; its line count decides where the next thing sits.
    let title_em = 28.0 * d;
    let title_lines = wrap_lines(r, AppState::setup_title(page), title_em, w, 3, pal.weight(Role::PageTitle));
    let body_text = st.setup_body(page);
    let body_lines = match body_text.split_once(" · ").filter(|_| page == SetupPage::Restored) {
        // What came back, then (on its own line) what needs installing.
        Some((came_back, needs)) => {
            let mut v = wrap_lines(r, came_back, pal.px(Role::Body, d), w, 3, pal.weight(Role::Body));
            v.extend(wrap_lines(r, needs, pal.px(Role::Body, d), w, 2, pal.weight(Role::Body)));
            if let Some(done) = st.setup_restored_status() {
                v.extend(wrap_lines(r, &done, pal.px(Role::Body, d), w, 3, pal.weight(Role::Body)));
            }
            v
        }
        None => wrap_lines(r, &body_text, pal.px(Role::Body, d), w, 6, pal.weight(Role::Body)),
    };
    let done_note = if page == SetupPage::Done { st.setup_done_note() } else { None };
    let note1 = match page {
        SetupPage::Done => done_note.as_deref().map(|t| wrap_lines(r, t, pal.px(Role::RowDesc, d), w - 32.0 * d, 3, pal.weight(Role::RowDesc))).unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut notes: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    if page == SetupPage::Lists {
        for (i, kind) in [MediaKind::Manga, MediaKind::Anime].into_iter().enumerate() {
            if let Some((text, _)) = st.setup_list_note(kind) {
                notes[i] = wrap_lines(r, &text, pal.px(Role::RowDesc, d), w - 4.0 * d, 3, pal.weight(Role::RowDesc));
            }
        }
    }
    let counts = [title_lines.len(), body_lines.len(), note1.len(), notes[0].len().max(notes[1].len())];
    st.setup_lines = counts.map(|c| c.clamp(1, 6) as u8);
    let l = st.setup_layout();
    st.max_scroll = (l.content_bottom - l.view_bottom).max(0.0);
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let dy = -st.scroll_y;
    let up = |b: Rect| Rect::new(b.x, b.y + dy, b.w, b.h);
    let card_r = pal.r_card * d;

    // The page's content.
    let title = up(l.title);
    let title_lh = 34.0 * d;
    let body = up(l.body);
    let (body_em, body_lh) = (pal.px(Role::Body, d), 22.0 * d);
    if page == SetupPage::Welcome {
        let logo = up(l.logo);
        setup_box(batch, pal, d, logo, glass::on_fill(pal), 24.0);
        glass::draw_line_icon(batch, LineIcon::Book, logo.x + logo.w * 0.5, logo.y + logo.h * 0.5, logo.w * 0.5, accent);
    }
    if page == SetupPage::Welcome {
        use crate::palette::{MODERN_DARK, MODERN_LIGHT};
        let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
        for (c, (name, p, look)) in l.looks.iter().zip([("Classic", &CLASSIC, Look::Classic), ("Modern", modern_pal, Look::Modern)]) {
            let c = up(*c);
            let on = st.settings.look == look;
            let rad = pal.r_card * d;
            batch.rect(c, Rgba::hex(pal.card), rad);
            // The Appearance card, scaled down: the miniature on top, the name under it.
            draw_look_preview(batch, p, Rect::new(c.x + 6.0 * d, c.y + 6.0 * d, c.w - 12.0 * d, c.h - 12.0 * d - 2.0 * d), d * 0.62);
            r.text(gl, batch, name, c.x + 10.0 * d, c.y + c.h - 10.0 * d, pal.px(Role::RowDesc, d), c.w - 44.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            if on {
                batch.outline(c, accent, rad, 2.0 * d);
                draw_check_circle_icon(batch, c.x + c.w - 16.0 * d, c.y + c.h - 15.0 * d, d * 0.8, accent);
            } else {
                batch.outline(c, Rgba::hex(pal.div), rad, d);
            }
        }
    }
    if centred {
        setup_paragraph_centered(gl, r, batch, &title_lines, title.x, title.y, title_lh, title_em, w, text_c, pal.weight(Role::PageTitle));
        setup_paragraph_centered(gl, r, batch, &body_lines, body.x, body.y, body_lh, body_em, w, sub_c, pal.weight(Role::Body));
    } else {
        setup_paragraph(gl, r, batch, &title_lines, title.x, title.y, title_lh, title_em, w, text_c, pal.weight(Role::PageTitle));
        setup_paragraph(gl, r, batch, &body_lines, body.x, body.y, body_lh, body_em, w, sub_c, pal.weight(Role::Body));
    }

    match page {
        SetupPage::Welcome | SetupPage::Restored => {}
        SetupPage::Done => {
            let card = up(l.done_card);
            batch.rect(card, Rgba::hex(pal.card), card_r);
            let icons = [LineIcon::Globe, LineIcon::Puzzle, LineIcon::Data];
            for (i, (row, info)) in l.done_rows.iter().zip(st.setup_done_rows()).enumerate() {
                let row = up(*row);
                if i > 0 {
                    batch.rect(Rect::new(row.x, row.y - d, row.w, d), Rgba::hex(pal.div), 0.0);
                }
                let cy = row.y + row.h * 0.5;
                glass::draw_line_icon(batch, icons[i], row.x + 16.0 * d + 11.0 * d, cy, 22.0 * d, text_c);
                let tw = row.w - 52.0 * d - 56.0 * d;
                setup_line(gl, r, batch, info.title, row.x + 52.0 * d, row.y + 9.0 * d, 22.0 * d, pal.px(Role::RowTitle, d), tw, text_c, pal.weight(Role::RowTitle));
                setup_line(gl, r, batch, &info.desc, row.x + 52.0 * d, row.y + 31.0 * d, 20.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
                let (mx, my) = (row.x + row.w - 16.0 * d - 10.0 * d, cy);
                match info.mark {
                    DoneMark::Check => {
                        batch.outline(Rect::new(mx - 10.0 * d, my - 10.0 * d, 20.0 * d, 20.0 * d), sub_c, 10.0 * d, 1.8 * d);
                        setup_tick(batch, mx, my, 14.0 * d, 1.8 * d, sub_c);
                    }
                    DoneMark::Spinner => {
                        let ph = st.spin_phase();
                        draw_spinner(batch, pal, &mut st.indicator_drawn, ph, mx, my, crate::loading::SMALL_DP * d)
                    }
                    DoneMark::Empty => batch.outline(Rect::new(mx - 10.0 * d, my - 10.0 * d, 20.0 * d, 20.0 * d), sub_c.with_alpha(0.5), 10.0 * d, 1.8 * d),
                }
            }
            let n = up(l.done_note);
            setup_paragraph(gl, r, batch, &note1, n.x, n.y, 16.0 * d, pal.px(Role::RowDesc, d), n.w, sub_c, pal.weight(Role::RowDesc));
        }
        SetupPage::Storage => {
            let card = up(l.folder_card);
            batch.rect(card, Rgba::hex(pal.card), card_r);
            let row = up(l.folder_row);
            let icon = Rect::new(row.x + 16.0 * d, row.y + 14.0 * d, 40.0 * d, 40.0 * d);
            setup_box(batch, pal, d, icon, accent.with_alpha(0.14), 12.0);
            let (cx, cy) = (icon.x + 20.0 * d, icon.y + 20.0 * d);
            batch.outline(Rect::new(cx - 9.5 * d, cy - 5.5 * d, 19.0 * d, 14.0 * d), accent, 2.5 * d, 1.9 * d);
            batch.rect(Rect::new(cx - 9.5 * d, cy - 8.5 * d, 7.5 * d, 4.0 * d), accent, 1.5 * d);
            let folder = &st.settings.auto_backup_folder;
            let (name, place, action) = if folder.is_empty() {
                ("Choose a folder".to_string(), "Not chosen yet".to_string(), "Choose")
            } else {
                let label = manga_core::ui::backup_folder_label(folder);
                let last = label.trim_end_matches('/').rsplit('/').next().unwrap_or(&label).to_string();
                let place = if folder.starts_with("content://") && manga_core::ui::tree_uri_to_path(folder).is_some() { format!("Internal storage, {label}") } else { label };
                (last, place, "Change")
            };
            let aw = r.measure(action, pal.px(Role::Button, d), 100.0 * d, pal.weight(Role::Button));
            let tw = w - 68.0 * d - 16.0 * d - aw - 18.0 * d;
            setup_line(gl, r, batch, &name, row.x + 68.0 * d, row.y + 15.0 * d, 18.0 * d, pal.px(Role::RowTitle, d), tw, text_c, pal.weight(Role::RowTitle));
            setup_line(gl, r, batch, &place, row.x + 68.0 * d, row.y + 35.0 * d, 18.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
            setup_line(gl, r, batch, action, row.x + w - 18.0 * d - aw, row.y, 68.0 * d, pal.px(Role::Button, d), aw + 4.0 * d, accent, pal.weight(Role::Button));

            let card2 = up(l.backup_card);
            batch.rect(card2, Rgba::hex(pal.card), card_r);
            let on = st.settings.auto_backup_hours > 0;
            let r1 = up(l.row_auto);
            setup_line(gl, r, batch, "Automatic backups", r1.x + 16.0 * d, r1.y, r1.h, pal.px(Role::RowTitle, d), w - 100.0 * d, text_c, pal.weight(Role::RowTitle));
            let tg = up(l.toggle);
            draw_holo_switch(batch, pal, tg.x + if pal.round { d } else { 0.0 }, tg.y + 3.0 * d, d, on);
            let r2 = up(l.row_often);
            batch.rect(Rect::new(card2.x, r1.y + r1.h, card2.w, d), Rgba::hex(pal.div), 0.0);
            setup_line(gl, r, batch, "How often", r2.x + 16.0 * d, r2.y + 14.0 * d, 18.0 * d, pal.px(Role::RowTitle, d), w - 32.0 * d, text_c, pal.weight(Role::RowTitle));
            let current = if on { st.settings.auto_backup_hours } else { 24 };
            for (c, hours) in l.chips.iter().zip(SETUP_EVERY) {
                let c = up(*c);
                let sel = hours == current;
                let fade = if on { 1.0 } else { 0.5 };
                batch.rect(c, if sel { accent.with_alpha(fade) } else { Rgba::hex(pal.placeholder) }, pill(pal, c.h));
                let col = if sel { on_accent } else { Rgba::hex(pal.nav_idle) };
                setup_centered(gl, r, batch, manga_core::ui::auto_backup_label(hours), c, pal.px(Role::Chip, d), col, pal.weight(Role::Chip));
            }
            let r3 = up(l.row_keep);
            batch.rect(Rect::new(card2.x, r2.y + r2.h, card2.w, d), Rgba::hex(pal.div), 0.0);
            // The label, and the number between the two steppers.
            setup_line(gl, r, batch, "Keep", r3.x + 16.0 * d, r3.y, r3.h, pal.px(Role::RowTitle, d), w - 140.0 * d, text_c, pal.weight(Role::RowTitle));
            let keep = st.settings.auto_backup_keep;
            for (b, plus) in [(l.keep_less, false), (l.keep_more, true)] {
                let b = up(b);
                batch.rect(b, Rgba::hex(pal.placeholder), pill(pal, b.h));
                let (cx, cy) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
                batch.stroke(cx - 5.0 * d, cy, cx + 5.0 * d, cy, 2.0 * d, text_c);
                if plus {
                    batch.stroke(cx, cy - 5.0 * d, cx, cy + 5.0 * d, 2.0 * d, text_c);
                }
            }
            let kl = up(l.keep_less);
            setup_centered(gl, r, batch, &keep.to_string(), Rect::new(kl.x + 34.0 * d + 6.0 * d, kl.y, 22.0 * d, kl.h), pal.px(Role::RowTitle, d), text_c, pal.weight(Role::RowTitle));
        }
        SetupPage::Lists => {
            for (i, kind) in [MediaKind::Manga, MediaKind::Anime].into_iter().enumerate() {
                let lab = up(l.labels[i]);
                setup_line(gl, r, batch, if i == 0 { "Manga list" } else { "Anime list" }, lab.x + 2.0 * d, lab.y, lab.h, pal.px(Role::RowTitle, d), w, text_c, pal.weight(Role::RowTitle));
                let f = up(l.fields[i]);
                let status = st.setup_list_status(kind);
                let fr = if pal.round { 16.0 * d } else { 0.0 };
                batch.rect(f, Rgba::hex(pal.card), fr);
                let border = match status {
                    ListStatus::Loaded => ok_c.with_alpha(0.5),
                    ListStatus::Failed(_) => Rgba::hex(pal.error_text).with_alpha(0.6),
                    _ => Rgba::hex(pal.div),
                };
                batch.outline(f, border, fr, d);
                let slot = if matches!(status, ListStatus::Empty) { 72.0 * d } else { 36.0 * d };
                let tw = f.w - 14.0 * d - slot - 6.0 * d - 8.0 * d;
                let url = st.setup_list_url(kind);
                if url.is_empty() {
                    let hint = if i == 0 { "Paste a manga list address" } else { "Paste an anime list address" };
                    setup_line(gl, r, batch, hint, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, Rgba::hex(pal.dim), pal.weight(Role::Body));
                } else {
                    setup_line(gl, r, batch, url, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, text_c, pal.weight(Role::Body));
                }
                let (sx, sy) = (f.x + f.w - 6.0 * d - slot, f.y + 6.0 * d);
                match status {
                    ListStatus::Empty => {
                        let b = Rect::new(sx, sy, slot, 38.0 * d);
                        setup_box(batch, pal, d, b, accent, 12.0);
                        setup_centered(gl, r, batch, "Paste", b, pal.px(Role::Button, d), on_accent, pal.weight(Role::Button));
                    }
                    _ => {
                        let (cx, cy) = (sx + 18.0 * d, sy + 19.0 * d);
                        let tone = match status {
                            ListStatus::Loaded => ok_c,
                            ListStatus::Failed(_) => Rgba::hex(pal.error_text),
                            _ => sub_c,
                        };
                        batch.circle(cx, cy, 18.0 * d, tone.with_alpha(0.16));
                        match status {
                            ListStatus::Loaded => setup_tick(batch, cx, cy, 20.0 * d, 2.6 * d, tone),
                            ListStatus::Failed(_) => {
                                batch.stroke(cx, cy - 6.0 * d, cx, cy + 1.5 * d, 2.4 * d, tone);
                                batch.circle(cx, cy + 6.0 * d, 1.5 * d, tone);
                            }
                            _ => {
                                for k in -1..=1 {
                                    batch.circle(cx + k as f32 * 6.0 * d, cy, 1.6 * d, tone);
                                }
                            }
                        }
                    }
                }
                let n = up(l.notes[i]);
                if n.h > 0.0 {
                    let col = match status {
                        ListStatus::Loaded => ok_c,
                        ListStatus::Failed(_) => Rgba::hex(pal.error_text),
                        _ => sub_c,
                    };
                    setup_paragraph(gl, r, batch, &notes[i], n.x + 2.0 * d, n.y, 16.0 * d, pal.px(Role::RowDesc, d), w - 4.0 * d, col, pal.weight(Role::RowDesc));
                }
            }
        }
        SetupPage::Languages => {
            let s = up(l.search);
            batch.rect(s, Rgba::hex(pal.card), if pal.round { 14.0 * d } else { 0.0 });
            draw_search_icon(batch, s.x + 23.0 * d, s.y + s.h * 0.5, d, Rgba::hex(pal.dim));
            let q = st.setup_lang_query.trim();
            if q.is_empty() {
                setup_line(gl, r, batch, "Find a language", s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, Rgba::hex(pal.dim), pal.weight(Role::Body));
            } else {
                setup_line(gl, r, batch, q, s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, text_c, pal.weight(Role::Body));
            }
            let card = up(l.lang_card);
            batch.rect(card, Rgba::hex(pal.card), card_r);
            let options = st.setup_language_options();
            if options.is_empty() {
                let row = up(l.lang_rows[0]);
                setup_line(gl, r, batch, "No language matches that.", row.x + 16.0 * d, row.y, row.h, pal.px(Role::Body, d), w - 32.0 * d, sub_c, pal.weight(Role::Body));
            }
            let hint = if st.desktop { "Your computer's language" } else { "Your phone's language" };
            for (i, (o, row)) in options.iter().zip(&l.lang_rows).enumerate() {
                let row = up(*row);
                if row.y + row.h < l.view_top || row.y > l.view_bottom {
                    continue;
                }
                if i > 0 {
                    batch.rect(Rect::new(row.x, row.y - d, row.w, d), Rgba::hex(pal.div), 0.0);
                }
                let b = Rect::new(row.x + 16.0 * d, row.y + 11.0 * d, 22.0 * d, 22.0 * d);
                if o.selected {
                    batch.rect(b, accent, if pal.round { 6.0 * d } else { 0.0 });
                    setup_tick(batch, b.x + 11.0 * d, b.y + 11.0 * d, 18.0 * d, 2.2 * d, on_accent);
                } else {
                    batch.outline(b, sub_c, if pal.round { 6.0 * d } else { 0.0 }, 1.8 * d);
                }
                let hw = if o.hint { r.measure(hint, pal.px(Role::RowDesc, d), 200.0 * d, pal.weight(Role::RowDesc)) } else { 0.0 };
                setup_line(gl, r, batch, &o.name, row.x + 50.0 * d, row.y, row.h, pal.px(Role::RowTitle, d), w - 50.0 * d - 16.0 * d - hw - 12.0 * d, text_c, pal.weight(Role::RowTitle));
                if o.hint {
                    setup_line(gl, r, batch, hint, row.x + row.w - 16.0 * d - hw, row.y, row.h, pal.px(Role::RowDesc, d), hw + 4.0 * d, sub_c, pal.weight(Role::RowDesc));
                }
            }
        }
    }

    // The top band and the buttons stay put while the content scrolls under them.
    let page_bg = Rgba::hex(bg(st));
    batch.rect(Rect::new(0.0, 0.0, st.width, l.view_top), page_bg, 0.0);
    batch.rect(Rect::new(0.0, l.view_bottom, st.width, st.height - l.view_bottom), page_bg, 0.0);
    // "Step N of 5" over the dots: the active dot is the long one. On Welcome and the last
    // page they sit under the words and scroll with them.
    if let Some((step, of)) = st.setup_step_of(page) {
        // Big-screen mode keeps the step line in the band on every page that has one.
        let head = band || st.big_on();
        let (counter, dots) = if head { (l.counter, l.dots) } else { (up(l.counter), up(l.dots)) };
        let label = format!("Step {step} of {of}");
        setup_centered(gl, r, batch, &label, counter, pal.px(Role::RowDesc, d), sub_c, pal.weight(Role::RowDesc));
        let mut dx = dots.x;
        for i in 0..of {
            let on = i + 1 == step;
            let dw = if on { 18.0 * d } else { 6.0 * d };
            batch.rect(Rect::new(dx, dots.y, dw, dots.h), if on { accent } else { sub_c.with_alpha(0.45) }, 3.0 * d);
            dx += dw + 6.0 * d;
        }
    }
    // Big-screen mode: a chevron at the edge that has more page beyond it (the buttons are fixed
    // under the content, so a cut row needs a sign that the page goes on).
    if st.big_on() && st.max_scroll > 1.0 {
        let (_, col_w) = st.setup_column();
        // Beside the column, so it never sits on a row's words.
        let (cx, s, w) = ((st.width + col_w) * 0.5 + 24.0 * d, 9.0 * d, 2.5 * d);
        if st.scroll_y < st.max_scroll - 1.0 {
            let cy = l.view_bottom - 14.0 * d;
            batch.stroke(cx - s, cy - s * 0.5, cx, cy + s * 0.5, w, accent);
            batch.stroke(cx, cy + s * 0.5, cx + s, cy - s * 0.5, w, accent);
        }
        if st.scroll_y > 1.0 {
            let cy = l.view_top + 14.0 * d;
            batch.stroke(cx - s, cy + s * 0.5, cx, cy - s * 0.5, w, accent);
            batch.stroke(cx, cy - s * 0.5, cx + s, cy + s * 0.5, w, accent);
        }
    }
    if let Some(sk) = l.skip {
        let tw = r.measure("Skip", pal.px(Role::Button, d), sk.w, pal.weight(Role::Button));
        // The lit frame sits inside the box, so in big-screen mode the word is centred in it.
        let x = if st.big_on() { sk.x + (sk.w - tw) * 0.5 } else { sk.x + sk.w - 4.0 * d - tw };
        setup_line(gl, r, batch, "Skip", x, sk.y, sk.h, pal.px(Role::Button, d), sk.w, sub_c, pal.weight(Role::Button));
    }
    crate::parts::draw_button(gl, r, batch, pal, d, l.primary, &st.setup_primary_label(page), ButtonKind::Primary, false);
    if let (Some(b), Some(label)) = (l.secondary, st.setup_secondary_label(page)) {
        crate::parts::draw_button(gl, r, batch, pal, d, b, &label, ButtonKind::Quiet, false);
    }
    if let (Some(b), Some(label)) = (l.tertiary, st.setup_tertiary_label(page)) {
        crate::parts::draw_button(gl, r, batch, pal, d, b, &label, ButtonKind::Quiet, false);
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::*;
    use manga_core::model::Look;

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

#[cfg(test)]
mod press_patch_tests {
    use super::*;
    use manga_core::model::Look;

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
        // Glass elsewhere on the screen does not count.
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
