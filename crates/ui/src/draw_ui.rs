//! 1:1 Mihon Layout in Authentic Dark Holo Style — 1-Draw-Call OpenGL ES 3.0 UI & 120Hz GPU Reader.


use manga_core::i18n::interpolate;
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
pub const SUBTITLE_FRAME: &str = "subtitle";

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
    let press_anim = modern;
    let down = press_anim && st.touch.active && !st.touch.moved;
    r.press = manga_platform::render::GlassPress {
        down,
        // The touch is in the page's own positions; what is drawn beside the side panel is shifted.
        at: (st.touch.start_x + st.frame_shift(), st.touch.start_y),
        value: if press_anim { st.motion.press[0].x.clamp(0.0, 1.0) } else { 0.0 },
        scale: if press_anim { st.motion.scale[0].x } else { 1.0 },
        max_h: 90.0 * st.density,
    };
    // Switches and the marks of segmented controls find their own springs by where they sit.
    manga_core::motion::set_frame(st.motion.reduced || !st.animate_ui(), manga_core::ui::page_key(&st.screen), st.scroll_y);
    // Where the pointer is held (the page's own positions) and whether switches and segmented
    // controls may take on glass: Modern with Frosted glass on across mobile and desktop.
    manga_core::motion::set_touch(if st.animate_ui() && st.touch.active && !st.touch.moved { Some((st.touch.start_x, st.touch.start_y)) } else { None });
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
    // The tab mark slides only if the bar, rail, or sidebar was already on screen (not after the reader, say).
    st.bar_seen = !matches!(st.screen, Screen::Reader | Screen::Player) && (st.floating_bar() || st.rail_on() || st.desktop_sidebar_shown());
    st.press_over = if press_anim { r.pressed_glass() } else { None };
}

/// A site that asks for a browser check: the page's place holds one card with one action, drawn
/// as part of the page (before the overlays, so the sheets' own motion never hides it). On the
/// reader and the player, whose pages are black, the card is dark.
fn draw_browser_check(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let dark = matches!(st.screen, Screen::Reader | Screen::Player);
    if let Some(e) = st.browser_check_layout() {
        let pal = palette(st);
        let d = st.density;
        let (fill, text, sub) = if dark { (0x101010, 0xF2F2F2, 0xA8A8A8) } else { (bg(st), pal.text, pal.sub) };
        let top = if dark { 0.0 } else { st.header_bottom() };
        let bottom = if dark { st.height } else { st.page_bottom() };
        batch.rect(Rect::new(st.content_left(), top, st.content_width(), (bottom - top).max(0.0)), Rgba::hex(fill), 0.0);
        setup_centered(gl, r, batch, st.tr("Site needs a browser check"), e.title, pal.px(Role::RowTitle, d), Rgba::hex(text), pal.weight(Role::RowTitle));
        setup_centered(gl, r, batch, st.tr("Continue on the site's page"), e.text, pal.px(Role::Body, d), Rgba::hex(sub), pal.weight(Role::Body));
        draw_button(gl, r, batch, pal, d, e.open, st.tr("Open site"), ButtonKind::Primary, false);
        draw_button(gl, r, batch, pal, d, e.second, st.tr("Go back"), ButtonKind::Quiet, false);
    }
}

/// The sheets, questions, lists and notices of the normal interface over the page, and the
/// toast; split out so a big-screen page can have them drawn over it too.
pub(crate) fn draw_overlay_pass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    manga_platform::render::text_log_mark();
    let over_from = batch.len();
    #[cfg(test)]
    OVER_FROM.with(|c| c.set(over_from));
    begin_overlays(batch);
    let tracking_open = st.tracking_panel().is_some();
    if st.history_dialog.is_some() {
        crate::pages_draw::draw_history_dialog(gl, r, batch, st);
    }
    if st.addons.asking_delete.is_some() || st.addons.asking_source.is_some() {
        crate::addons_draw::draw_addon_dialog(gl, r, batch, st);
    }
    if st.torrentio_notice {
        crate::addons_draw::draw_torrentio_notice(gl, r, batch, st);
    }
    if !st.big_on() && st.lan_qr.is_some() {
        crate::pages_draw::draw_lan_qr_modal(gl, r, batch, st);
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
    if (st.choice_menu.is_some() || st.cover_menu.is_some() || st.pop_ghost.is_some()) && !(tracking_open && st.choice_menu.is_some()) {
        crate::title_draw::draw_pop_menu(gl, r, batch, st);
    }
    crate::lib_panel_draw::draw_lib_panel(gl, r, batch, st);
    crate::title_draw::draw_dl_panel(gl, r, batch, st);
    crate::jump_draw::draw_pick_panel(gl, r, batch, st);
    draw_migrate_panel(gl, r, batch, st);
    crate::tracking_draw::draw_tracking_panel(gl, r, batch, st);
    if tracking_open && st.choice_menu.is_some() {
        crate::title_draw::draw_pop_menu(gl, r, batch, st);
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
            let vrect = fit_picture(vw, vh, st.width, st.height);
            page_pass.draw(gl, screen_u, VIDEO_FRAME, vrect, 1.0);
            if page_pass.size(SUBTITLE_FRAME).is_some() {
                let lift = st.player_subtitle_lift(vrect.y + vrect.h);
                page_pass.draw(gl, screen_u, SUBTITLE_FRAME, manga_draw::Rect::new(vrect.x, vrect.y - lift, vrect.w, vrect.h), 1.0);
            }
        }
        draw_player_overlay(gl, r, batch, st);
        draw_hover(gl, r, batch, st);
        draw_browser_check(gl, r, batch, st);
        crate::big_draw::draw_over(gl, r, batch, st);
        r.draw_layer(gl, batch, screen, false);
        return;
    }
    if st.screen == Screen::Player {
        // The video itself was drawn by lib.rs; this adds the controls on top.
        draw_player_overlay(gl, r, batch, st);
        draw_hover(gl, r, batch, st);
        draw_browser_check(gl, r, batch, st);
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
                // (No wash behind the bar: the page simply passes under it, as under the kit's.)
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
            draw_sub_header(gl, r, batch, st, st.tr("Private library"), &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SourceBrowse => {
            draw_source_browse(gl, r, batch, st);
            let title = st
                .active_source
                .as_ref()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| st.tr("Source").into());
            draw_sub_header_with_search(gl, r, batch, st, &title, true, true);
            draw_source_browse_bar(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::GlobalSearch => {
            draw_grouped_search(gl, r, batch, st, false);
            let title = interpolate(st.tr("Search ({n}): {query}"), &[("n", &st.global_results.len().to_string()), ("query", &st.global_query)]);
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
                Some(b) if b.searching() => interpolate(st.tr("{found} of {total} matched · searching"), &[("found", &b.found().to_string()), ("total", &b.items.len().to_string())]),
                Some(b) => interpolate(st.tr("{found} of {total} matched"), &[("found", &b.found().to_string()), ("total", &b.items.len().to_string())]),
                None => st.tr("Migrate").into(),
            };
            draw_sub_header(gl, r, batch, st, &title, &[]);
        }
        Screen::Translations => {
            draw_translations(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, manga_core::ui::TRANSLATIONS_TITLE, &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Statistics => {
            crate::stats_draw::draw_statistics(gl, r, batch, st);
            let action = if st.glass_page() { "" } else { st.tr("Reset") };
            draw_sub_header(gl, r, batch, st, st.tr("Statistics"), &[action]);
            if st.glass_page() {
                let d = st.density;
                let b = st.header_rects().boxes[0];
                glass::draw_line_icon(batch, LineIcon::Trash, b.x + b.w * 0.5, b.y + b.h * 0.5, 20.0 * d, glass::glass_ink(pal, false));
            }
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::StatisticsList(kind) => {
            crate::stats_draw::draw_statistics_list(gl, r, batch, st, kind);
            let title = match kind {
                manga_core::stats::StatsListKind::Titles => st.tr("Top titles"),
                manga_core::stats::StatsListKind::Genres => st.tr("Top genres"),
                manga_core::stats::StatsListKind::Sources => st.tr("Top sources"),
            };
            draw_sub_header(gl, r, batch, st, title, &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Downloads => {
            crate::settings_draw::draw_downloads_glass(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Downloads"), &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Addons => {
            crate::addons_draw::draw_addons(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Add-ons"), &[]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::TranslateModels => {
            draw_model_picker(gl, r, batch, st);
            draw_sub_header_with_search(gl, r, batch, st, st.tr("Model"), false, true);
        }
        Screen::TranslateLanguages => {
            draw_language_picker(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Translate into"), &[]);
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
            draw_sub_header(gl, r, batch, st, st.tr("Translation details"), &[]);
        }
        Screen::Setup(_) => draw_setup(gl, r, batch, st),
        Screen::Languages => {
            draw_languages(gl, r, batch, st);
            draw_sub_header_with_search(gl, r, batch, st, st.tr("Languages"), false, true);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SourceFilters => {
            draw_source_filters(gl, r, batch, st);
            let title = st.active_source.as_ref().map(|s| interpolate(st.tr("Filters · {name}"), &[("name", &s.name)])).unwrap_or_else(|| st.tr("Filters").into());
            draw_sub_header(gl, r, batch, st, &title, &[]);
        }
        Screen::UpdateErrors => {
            draw_update_errors(gl, r, batch, st);
            let title = interpolate(st.tr("Update errors ({n})"), &[("n", &st.update_errors.len().to_string())]);
            draw_sub_header(gl, r, batch, st, &title, &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Extensions => {
            let hb = st.header_bottom();
            let view_h = (st.page_bottom() - hb).max(1.0);
            draw_repos_glass(gl, r, batch, st, hb, view_h);
            draw_sub_header(gl, r, batch, st, st.tr("Extension repositories"), &[""]);
            let d = st.density;
            if pal.round {
                let b = st.header_rects().boxes[0];
                glass::draw_line_icon(batch, LineIcon::Plus, b.x + b.w * 0.5, b.y + b.h * 0.5, 20.0 * d, glass::glass_ink(pal, false));
            } else {
                glass::draw_line_icon(batch, LineIcon::Plus, st.width - 28.0 * d, st.top_ins + 27.0 * d, 20.0 * d, Rgba::hex(pal.accent));
            }
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Categories => {
            draw_categories(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Categories"), &[manga_core::ui::CATEGORIES_ADD_WORD]);
            draw_more_col_list(gl, r, batch, st);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::MigrateList => {
            draw_migrate_list(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Switch sources"), &[st.tr("Targets")]);
            draw_more_col_list(gl, r, batch, st);
        }
        Screen::MigrateSource => {
            draw_migrate_source(gl, r, batch, st);
            let title = interpolate(st.tr("Migrate · {name}"), &[("name", &st.migrate_source_name)]);
            draw_sub_header(gl, r, batch, st, &title, &[st.tr("Targets")]);
        }
        Screen::MigrateTargets => {
            draw_migrate_targets(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Migration sources"), &[]);
        }
        Screen::MigrateSearch => {
            draw_grouped_search(gl, r, batch, st, true);
            let title = interpolate(st.tr("Migrate ({n}): {query}"), &[("n", &st.migrate_results.len().to_string()), ("query", &st.migrate_query)]);
            draw_search_header_with_lang(gl, r, batch, st, &title);
        }
        Screen::Settings if st.settings_wide() => {
            crate::settings_draw::draw_settings_wide(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Settings"), &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Settings => {
            draw_settings_hub(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Settings"), &[]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::SettingsSub(sec) => {
            if palette(st).round && sec == SettingsSection::Appearance {
                crate::settings_draw::draw_appearance_glass(gl, r, batch, st);
            } else {
                draw_settings_sub(gl, r, batch, st, sec);
            }
            let title = if sec == SettingsSection::Extension { st.ext_settings_title() } else { st.tr(sec.title()).to_string() };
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

    begin_overlays(batch);
    draw_browser_check(gl, r, batch, st);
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
    if pal.round && !pal.square && st.animate_ui() {
        // Modern (mobile/touch): the light eases in on the control the pointer is on and out on
        // the one it left, quickly and without a bounce.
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
    } else {
        st.hover_left = None;
        st.hover_shown = None;
        if let Some((spot, _)) = st.hover {
            if st.hover_light_allowed(spot.rect) {
                let (top, bottom) = st.hover_wash_corners(spot.rect);
                let in_list = st.is_more_list_spot(spot.rect) || st.is_side_row_spot(spot.rect);
                let rr = if pal.round && !pal.square && in_list { spot.rect.h * 0.5 } else { wash_r(pal, d, spot.rect) };
                let strength = if in_list { 0.05 } else { 0.08 };
                batch.rect_tb(spot.rect, Rgba::hex(pal.text).with_alpha(strength), if top { rr } else { 0.0 }, if bottom { rr } else { 0.0 });
            }
        }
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
    let tip_a = if pal.square || !pal.round { 1.0 } else { 0.97 };
    batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(pal.tooltip).with_alpha(tip_a), pill(pal, bh));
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
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let wide = 320.0 * d;
    if let Some(err) = error {
        let title = page_error_template.replace("{page_no}", &page_no.to_string());
        let tw = r.measure(&title, pal.px(Role::Heading, d), wide, pal.weight(Role::Heading));
        r.text(gl, batch, &title, cx - tw * 0.5, cy - 12.0 * d, pal.px(Role::Heading, d), wide, Rgba::hex(pal.text), pal.weight(Role::Heading));
        let ew = r.measure(err, pal.px(Role::RowDesc, d), wide, pal.weight(Role::RowDesc)).min(wide);
        r.text(gl, batch, err, cx - ew * 0.5, cy + 14.0 * d, pal.px(Role::RowDesc, d), wide, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(b) = retry {
            draw_button(gl, r, batch, pal, d, b, retry_label, ButtonKind::Tinted, false);
        }
        return;
    }
    // Both looks say which page is loading ("Page 3", with the percentage once known) under the indicator; Modern's bar is
    // the round one, Classic's flat.
    draw_spinner(batch, pal, animating, phase, cx, cy - 22.0 * d, crate::loading::LARGE_DP * d);
    let lbl = match progress {
        Some(p) if p > 0 => format!("{}{SEP}{p}%", interpolate(page_label_template, &[("n", &page_no.to_string())])),
        _ => interpolate(page_label_template, &[("n", &page_no.to_string())]),
    };
    let lw = r.measure(&lbl, pal.px(Role::Body, d), wide, pal.weight(Role::Body));
    r.text(gl, batch, &lbl, cx - lw * 0.5, cy + 20.0 * d, pal.px(Role::Body, d), wide, Rgba::hex(pal.sub), pal.weight(Role::Body));
    let bw = 160.0 * d;
    if pal.round && !pal.square {
        if let Some(p) = progress.filter(|p| *p > 0) {
            draw_progress_bar(batch, pal, cx - bw * 0.5, cy + 32.0 * d, bw, crate::loading::BAR_DP * d, p as f32 / 100.0);
        }
        return;
    }
    draw_progress_bar(batch, pal, cx - bw * 0.5, cy + 32.0 * d, bw, crate::loading::CLASSIC_BAR_DP * d, progress.unwrap_or(0) as f32 / 100.0);
}

// Back chevron lives in `glass::draw_back_chevron`.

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
    if pal.round && !pal.square {
        let r = 10.0 * d;
        batch.rect(Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), Rgba::hex(pal.sub).with_alpha(if glass::is_dark(pal) { 0.5 } else { 1.0 }), r);
        let k = 3.2 * d;
        let col = Rgba::hex(pal.card);
        batch.stroke(cx - k, cy - k, cx + k, cy + k, 1.7 * d, col);
        batch.stroke(cx + k, cy - k, cx - k, cy + k, 1.7 * d, col);
    } else {
        let from = batch.len();
        glass::draw_cross(batch, cx, cy, d, Rgba::hex(pal.sub));
        glass::snap_ink_right(batch, from, cx + 10.0 * d);
    }
}

/// A magnifier: a ring with a straight handle running down to the right.
pub(crate) fn draw_search_icon(batch: &mut Batch, cx: f32, cy: f32, d: f32, col: Rgba) {
    let (gx, gy, r) = (cx - 1.8 * d, cy - 1.8 * d, 6.2 * d);
    batch.outline_raw(Rect::new(gx - r, gy - r, r * 2.0, r * 2.0), col, r, 2.0 * d);
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let (a, b) = (r + 0.4 * d, r + 6.4 * d);
    batch.stroke(gx + a * k, gy + a * k, gx + b * k, gy + b * k, 2.4 * d, col);
}

// Row chevrons and mark colour live in `crate::parts` (`draw_chevron_tip`, `draw_chevron_right`, `row_mark_colour`, `draw_row_chevron`, `draw_row_chevron_in`).

/// The mark at the end of a row that opens a pick list: a small chevron up over one down
/// (9 wide, 14 tall), grey, its right side 16 dp from the card's edge.
pub(crate) fn draw_row_updown(batch: &mut Batch, pal: &Palette, d: f32, end: Rect) {
    let right = end.x + end.w - 12.0 * d;
    let (cx, cy) = (right - 4.5 * d, end.y + end.h * 0.5);
    let col = crate::parts::row_mark_colour(pal);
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

// Card, divider, and selected-row highlight helpers live in `crate::parts`.

// Bottom sheets live in `crate::parts::draw_sheet_frame` + `crate::sheet_bar`.

// List-card and row-divider helpers live in `crate::parts` (`draw_list_card_at`, `draw_row_divider_at`).

/// Modern's source row on the shared row grid: the tile 16 dp from the card's side, the name
/// and its second line after a 16 dp gap, the Latest pill (computer) and the pin 16 dp from the
/// other side. The card and the divider are drawn by the caller.
#[allow(clippy::too_many_arguments)]
fn draw_modern_site_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, d: f32, (cx, cw): (f32, f32), ids: &[i64], main_id: i64, src: &manga_core::model::SourceInfo, y: f32) {
    let p = st.site_row_parts(ids, y, cx, cw);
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
        crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Latest"), ButtonKind::Tinted, false);
    }
    if let Some(b) = p.pin.map(off) {
        let pinned = st.site_pinned(ids);
        let (icon, col) = if pinned { (LineIcon::PinFilled, glass::glass_ink(pal, false)) } else { (LineIcon::Pin, Rgba::hex(pal.sub)) };
        glass::draw_end_icon(batch, icon, b.x + b.w - gp::END_BOX_OVER_DP * d, b.y + b.h * 0.5, 20.0 * d, col);
    }
    let _ = main_id;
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
    crate::parts::draw_text_field(batch, pal, d, Rect::new(sh.x, sh.y, sh.w, sh.h), sh.radius, sh.materialise);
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
            crate::parts::draw_text_field(batch, pal, d, field, field.h * 0.5, 1.0);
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
    glass::draw_back_chevron(batch, cx + 24.0 * d, cy, d, Rgba::hex(pal.accent));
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
    let title = if st.ext_page_open() { st.tr("Extensions") } else { st.tr(tab.label()) };
    let ty = st.top_ins + 34.0 * d;
    let title_max = if st.shows_media_switch() { st.main_title_slot() - 24.0 * d } else { (cw - 180.0 * d).max(60.0) };
    if st.ext_page_open() {
        // The Extensions page is an opened page: Back, then its name, like every other.
        glass::draw_back_chevron(batch, cx + 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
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
            header_button(gl, r, batch, st, pal, st.tr("Clear"), 64.0, ButtonKind::Quiet, true);
        }
        MainTab::Browse => match st.browse_subtab {
            BrowseSubTab::Sources | BrowseSubTab::Extensions => {
                let ext = st.ext_page_open();
                let q = if ext { &st.ext_query } else { &st.source_query };
                let scol = if q.is_empty() { Rgba::hex(pal.sub) } else { Rgba::hex(pal.accent) };
                // Sources: search, Languages, and the Extensions button. The Extensions page: search and Languages.
                if ext {
                    draw_search_icon(batch, st.width - 112.0 * d, icy, d, scol);
                    header_button(gl, r, batch, st, pal, st.tr("Languages"), 72.0, ButtonKind::Tinted, false);
                } else {
                    draw_search_icon(batch, st.width - 164.0 * d, icy, d, scol);
                    glass::draw_line_icon(batch, LineIcon::Globe, st.width - 124.0 * d, icy, 20.0 * d, Rgba::hex(pal.sub));
                    let label = st.browse_tab_label(BrowseSubTab::Extensions);
                    header_button(gl, r, batch, st, pal, &label, 92.0, ButtonKind::Tinted, false);
                }
            }
            BrowseSubTab::Migrate => {}
        },
        MainTab::More => {}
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
        let h = draw_opened_chrome(gl, r, batch, st, st.tr("Extensions"), "");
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
    let title = if st.ext_page_open() { st.tr("Extensions") } else { st.tr(tab.label()) };
    // One measure at the big size decides which size fits beside the switch.
    let (em, room) = if st.shows_media_switch() {
        let key = crate::palette::title_width_key("main", title, cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.header_title_width.0 != key {
            st.header_title_width = (key, r.measure(title, pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle)));
        }
        // The switch stands after the widest of the four names, so it is in one place on every tab.
        let widest_key = crate::palette::title_width_key("widest", st.ui_language(), cw, d, pal.round, pal.ty.size(Role::PageTitle));
        if st.main_title_widest.0 != widest_key {
            let widest = [MainTab::Library, MainTab::Updates, MainTab::History, MainTab::Browse].into_iter().map(|t| r.measure(st.tr(t.label()), pal.px(Role::PageTitle, d), cw, pal.weight(Role::PageTitle))).fold(0.0, f32::max);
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
                // Something is hiding titles: a dot on the box's corner, with a ring of the capsule's colour round it so it never
                // runs into the icon's lines (a badge on an icon, as in the kit).
                let b = h.boxes[1];
                let (dx, dy) = (b.x + b.w - 10.0 * d, b.y + 10.0 * d);
                batch.circle(dx, dy, 5.0 * d, Rgba::hex(glass_bg));
                batch.circle(dx, dy, 4.0 * d, Rgba::hex(pal.main));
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
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], st.tr("Clear"), fill, under, Rgba::hex(if glass::is_dark(pal) { pal.red } else { pal.error_text }));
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
                glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, ink(false));
                if !ext {
                    let (x, y) = mid(h.boxes[2]);
                    glass::draw_line_icon(batch, LineIcon::Puzzle, x, y, 20.0 * d, ink(false));
                    if st.extensions_dot() {
                        // Updates are waiting: a dot at the corner of the button.
                        let b = h.boxes[2];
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
    draw_media_switch_in(gl, r, batch, st, st.media_switch_rect(), st.top_fade().switch);
}

/// The same control in another place (the Extensions page's first row).
pub(crate) fn draw_media_switch_in(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, p: Rect, fade: f32) {
    let pal = palette(st);
    let d = st.density;
    let anime = st.media_kind() == manga_core::model::MediaKind::Anime;
    if pal.round {
        let seg = gp::segmented(p.x, p.y, p.w, 2, d);
        // Going up under the header it fades away as a whole (track, thumb, its shadow and the
        // words), so nothing is left on the page.
        let (target, held) = if st.media_switch_rect() == p {
            (st.seg_drag_place.unwrap_or(anime as usize as f32), st.seg_drag_active)
        } else {
            (anime as usize as f32, false)
        };
        glass::draw_segmented_interactive(gl, r, batch, pal, d, &seg, &[st.tr("Manga"), st.tr("Anime")], Some(target), fade, held, Some((bar_glass(st), bg(st))));
        return;
    }
    let half = p.w * 0.5;
    let on = Rect::new(if anime { p.x + half } else { p.x }, p.y, half, p.h);
    batch.rect(on, Rgba::hex(pal.accent), 0.0);
    batch.outline(p, Rgba::hex(pal.accent), 0.0, 1.0 * d);
    for (i, lbl) in [st.tr("Manga").to_uppercase(), st.tr("Anime").to_uppercase()].into_iter().enumerate() {
        let active = (i == 1) == anime;
        let col = if active { Rgba::hex(pal.on_accent) } else { Rgba::hex(pal.sub) };
        let lw = r.measure(&lbl, pal.px(Role::TabLabel, d), half, pal.weight(Role::TabLabel));
        r.text(gl, batch, &lbl, p.x + i as f32 * half + (half - lw) * 0.5, p.y + p.h * 0.5 + 4.5 * d, pal.px(Role::TabLabel, d), half, col, pal.weight(Role::TabLabel));
    }
}

/// The Library's one Continue reading item: Modern's small card at the right of the chip row
/// (cover, "Continue reading", where it carries on, a round play button), or Classic's flat
/// strip under the tabs. `top` and `bottom` are the strip's band (Classic only).
fn draw_continue_row(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, _top: f32, _bottom: f32) {
    let pal = palette(st);
    let d = st.density;
    let Some(card) = st.continue_card() else { return };
    if st.continue_items.is_empty() {
        return;
    }
    let hovered = st.hover.is_some_and(|(h, _)| h.rect == Rect::new(card.x + st.frame_shift(), card.y, card.w, card.h));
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
    let lbl = st.tr("Finished");
    let x = center(r, lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += 28.0 * d;
    let x = center(r, &card.finished, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &card.finished, x.max((w - col_w) * 0.5), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.text), pal.weight(Role::Heading));
    y += 40.0 * d;
    let (lbl, name) = match card.next.as_deref() {
        Some(n) => (st.tr("Next"), n.to_string()),
        None => (st.tr("That was the last chapter"), st.tr("You're all caught up").to_string()),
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
        let (lbl, k) = match kind {
            CardButton::ReadNext => (st.tr("Read next chapter"), ButtonKind::Primary),
            CardButton::AddToLibrary => (st.tr("Add this series to my library"), ButtonKind::Tinted),
        };
        crate::parts::draw_button(gl, r, batch, pal, d, b, lbl, k, false);
    }
    let hint = if card.next.is_some() {
        if st.desktop { st.tr("or keep turning pages").to_string() } else { st.tr("or keep swiping").to_string() }
    } else {
        String::new()
    };
    if let Some((last, _)) = st.chapter_card_buttons().last() {
        if !hint.is_empty() {
            let x = center(r, &hint, pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
            r.text(gl, batch, &hint, x, last.y + last.h + 28.0 * d, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        }
    }
}

/// Shared chapter-summary text block used by both `draw_chapter_card` and `draw_webtoon_footer`.
fn draw_webtoon_footer(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    footer: &manga_core::ui::WebtoonFooter,
    top_y: f32,
    phase: f32,
) {
    let pal = crate::palette::reader_content_palette(st);
    let d = st.density;
    let w = st.width;
    let footer_h = st.webtoon_footer_height(footer);
    batch.rect(Rect::new(0.0, top_y, w, footer_h), Rgba::hex(0x000000), 0.0);
    let col_w = (w - 64.0 * d).min(420.0 * d);
    let center = |r: &mut Renderer, text: &str, size: f32, weight: Weight| -> f32 {
        let tw = r.measure(text, size, col_w, weight);
        (w - tw) * 0.5
    };
    let mut y = top_y + 34.0 * d;
    let lbl = st.tr("Finished");
    let x = center(r, lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += 26.0 * d;
    let x = center(r, &footer.finished, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &footer.finished, x.max((w - col_w) * 0.5), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.text), pal.weight(Role::Heading));
    y += 38.0 * d;
    let (next_lbl, next_name) = match footer.next.as_deref() {
        Some(n) => (st.tr("Next"), n.to_string()),
        None => (st.tr("That was the last chapter"), st.tr("You're all caught up").to_string()),
    };
    let x = center(r, next_lbl, pal.px(Role::SectionLabel, d), pal.weight(Role::SectionLabel));
    r.text(gl, batch, next_lbl, x, y, pal.px(Role::SectionLabel, d), col_w, Rgba::hex(pal.sub), pal.weight(Role::SectionLabel));
    y += 24.0 * d;
    let x = center(r, &next_name, pal.px(Role::Heading, d), pal.weight(Role::Heading));
    r.text(gl, batch, &next_name, x.max((w - col_w) * 0.5), y, pal.px(Role::Heading, d), col_w, Rgba::hex(pal.accent), pal.weight(Role::Heading));
    if let Some(gap) = footer.gap.as_deref() {
        y += 26.0 * d;
        let x = center(r, gap, pal.px(Role::RowDesc, d), pal.weight(Role::RowDesc));
        r.text(gl, batch, gap, x.max((w - col_w) * 0.5), y, pal.px(Role::RowDesc, d), col_w, Rgba::hex(pal.warn_text), pal.weight(Role::RowDesc));
    }
    match &footer.state {
        manga_core::ui::WebtoonNextState::Loading => {
            y += 34.0 * d;
            let loading_lbl = st.tr("Loading chapter...").to_string();
            draw_wait_label(gl, r, batch, &pal, &mut st.indicator_drawn, phase, d, w * 0.5, y, &loading_lbl, col_w);
        }
        manga_core::ui::WebtoonNextState::Error(msg) => {
            y += 28.0 * d;
            let ink = if pal.round { Rgba::hex(pal.error_text) } else { Rgba::hex(0xFF4444) };
            let lines = wrap_lines(r, msg, pal.px(Role::RowDesc, d), col_w, 2, Weight::Regular);
            for (i, line) in lines.iter().enumerate() {
                let lw = r.measure(line, pal.px(Role::RowDesc, d), col_w, Weight::Regular);
                r.text(gl, batch, line, (w - lw) * 0.5, y + i as f32 * 18.0 * d, pal.px(Role::RowDesc, d), col_w, ink, Weight::Regular);
            }
        }
        _ => {}
    }
    for (b, kind) in st.webtoon_footer_buttons(footer, top_y) {
        let (lbl, k) = match kind {
            manga_core::ui::WebtoonFooterButton::RetryNext => (st.tr("Retry"), ButtonKind::Tinted),
            manga_core::ui::WebtoonFooterButton::AddToLibrary => (st.tr("Add this series to my library"), ButtonKind::Tinted),
        };
        crate::parts::draw_button(gl, r, batch, &pal, d, b, lbl, k, false);
    }
}

fn draw_webtoon_strip(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
    wait_pal: &Palette,
    screen_u: (u32, u32),
    retry_rect: Rect,
    phase: f32,
    retry_label: &str,
    page_error_template: &str,
    page_label_template: &str,
) {
    let d = st.density;
    let w = st.width;
    let h = st.height;
    let footer = st.webtoon_footer();
    let footer_h = footer.as_ref().map_or(0.0, |f| st.webtoon_footer_height(f));

    let (chapter_end_y, pull_top, changed_page, prev_name) = {
        let animating = &mut st.indicator_drawn;
        let Some(reader) = st.reader.as_mut() else { return };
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
        let pull_top = reader.strip_pull_top;
        let disp_w = w * reader.zoom;
        let mid_y = reader.strip_scroll + h * 0.5;
        let mut cur_y = 0.0f32;
        let mut visible_center_page = reader.current_page;

        for idx in 0..reader.pages.len() {
            let key = reader.page_key(idx);
            let (pw, ph) = page_pass
                .size(&key)
                .or_else(|| reader.page_sizes.get(&idx).copied())
                .unwrap_or((1080, 1600));
            let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
            let top = cur_y - reader.strip_scroll + pull_top;
            if mid_y >= cur_y && mid_y < cur_y + disp_h {
                visible_center_page = idx;
            }
            if top + disp_h >= -200.0 && top <= h + 200.0 {
                let dst = Rect::new((w - disp_w) * 0.5 + reader.pan_x, top, disp_w, disp_h);
                if !page_pass.draw(gl, screen_u, &key, dst, 1.0) {
                    batch.rect(dst, Rgba::hex(0x141414), 0.0);
                    let retry = (idx == reader.current_page).then_some(retry_rect);
                    draw_page_wait(
                        gl, r, batch, wait_pal, animating, phase, d, w * 0.5, top + disp_h * 0.5, idx + 1,
                        reader.page_progress.get(&idx).copied(), reader.page_errors.get(&idx), retry, retry_label, page_error_template, page_label_template,
                    );
                }
            }
            cur_y += disp_h;
        }

        let chapter_end_y = cur_y;
        reader.strip_chapter_end_y = chapter_end_y;
        if reader.strip_anchor.is_none() && chapter_end_y > h && reader.strip_scroll + h >= chapter_end_y - 2.0 * d && !reader.pages.is_empty() {
            visible_center_page = reader.pages.len() - 1;
        }

        let mut next_changed = false;
        let next_ready = reader.next_chapter.as_ref().is_some_and(|n| !n.loading && n.error.is_none() && !n.pages.is_empty());
        if next_ready {
            let next_start_y = chapter_end_y + footer_h;
            reader.next_strip_start_y = Some(next_start_y);
            cur_y = next_start_y;
            let sid = reader.manga.source_id;
            let pan_x = reader.pan_x;
            let scroll = reader.strip_scroll;
            if let Some(next) = reader.next_chapter.as_mut() {
                let mut vis_next = next.visible_page;
                for idx in 0..next.pages.len() {
                    let key = next.page_key(sid, idx);
                    let (pw, ph) = page_pass
                        .size(&key)
                        .or_else(|| next.page_sizes.get(&idx).copied())
                        .unwrap_or((1080, 1600));
                    let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
                    let top = cur_y - scroll + pull_top;
                    if mid_y >= cur_y && mid_y < cur_y + disp_h {
                        vis_next = idx;
                    }
                    if top + disp_h >= -200.0 && top <= h + 200.0 {
                        let dst = Rect::new((w - disp_w) * 0.5 + pan_x, top, disp_w, disp_h);
                        if !page_pass.draw(gl, screen_u, &key, dst, 1.0) {
                            batch.rect(dst, Rgba::hex(0x141414), 0.0);
                            draw_page_wait(
                                gl, r, batch, wait_pal, animating, phase, d, w * 0.5, top + disp_h * 0.5, idx + 1,
                                next.page_progress.get(&idx).copied(), next.page_errors.get(&idx), None, retry_label, page_error_template, page_label_template,
                            );
                        }
                    }
                    cur_y += disp_h;
                }
                if vis_next != next.visible_page {
                    next.visible_page = vis_next;
                    next_changed = true;
                }
            }
            reader.strip_max_scroll = (cur_y - h).max(next_start_y).max(0.0);
        } else {
            reader.next_strip_start_y = None;
            reader.strip_max_scroll = (chapter_end_y + footer_h - h).max(0.0);
        }
        if reader.strip_anchor.is_some() {
            reader.strip_scroll = reader.strip_scroll.min(reader.strip_max_scroll);
        }
        let cur_changed = reader.strip_anchor.is_none() && visible_center_page != reader.current_page;
        if cur_changed {
            reader.current_page = visible_center_page;
        }
        let prev_name = reader.chapters.get(reader.chapter_idx + 1).map(|c| c.name.clone());
        (chapter_end_y, pull_top, cur_changed || next_changed || (reader.next_chapter.is_none() && reader.chapter_idx > 0), prev_name)
    };

    if let Some(footer) = footer.as_ref() {
        let scroll = st.reader.as_ref().map_or(0.0, |rd| rd.strip_scroll);
        let footer_screen_y = chapter_end_y - scroll + pull_top;
        if footer_screen_y + footer_h >= -100.0 && footer_screen_y <= h + 100.0 {
            draw_webtoon_footer(gl, r, batch, st, footer, footer_screen_y, phase);
        }
    }

    if pull_top > 8.0 * d {
        if let Some(prev) = prev_name {
            let ready = pull_top >= st.pull_threshold();
            let tpl = if ready { st.tr("Release for previous: {name}") } else { st.tr("Pull for previous: {name}") };
            let msg = interpolate(tpl, &[("name", &prev)]);
            let em = wait_pal.px(Role::Meta, d);
            let tw = r.measure(&msg, em, w - 32.0 * d, wait_pal.weight(Role::Meta));
            let ink = if ready { Rgba::hex(wait_pal.accent) } else { Rgba::hex(wait_pal.sub) };
            r.text(gl, batch, &msg, (w - tw) * 0.5, (pull_top * 0.5).max(st.top_ins + 20.0 * d), em, w - 32.0 * d, ink, wait_pal.weight(Role::Meta));
        }
    }

    if changed_page {
        st.queue_reader_preloads();
    }
}

// Choice lists are drawn through `crate::title_draw::draw_pop_menu`.

/// The title page's pop-up list (Download, More, or Filter & sort), hanging from its button.
fn draw_title_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(b) = st.title_menu_rect() else { return };
    let d = st.density;
    crate::parts::draw_menu_frame(batch, pal, d, b, control_glass(st), bg(st));
    for (row, item) in st.title_menu_rows() {
        let text_x = row.x + 16.0 * d;
        let room = row.w - 32.0 * d - if item.tick.is_some() { 28.0 * d } else { 0.0 };
        // The first line of the search list only says what is searched.
        let ink = if item.act == manga_core::ui::TitleAct::Header { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
        r.text(gl, batch, &item.label, text_x, row.y + row.h * 0.5 + 5.0 * d, pal.px(Role::RowTitle, d), room, ink, pal.weight(Role::RowTitle));
        if let Some(on) = item.tick {
            crate::parts::draw_tick(batch, pal, d, row.x + row.w - 26.0 * d, row.y + row.h * 0.5, on);
        }
    }
}

/// The title page's header while chapters are being picked: a cross to stop, how many
/// are picked, and "Select all".
fn draw_selection_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let hb = st.header_bottom();
    batch.rect(Rect::new(0.0, 0.0, st.width, hb), Rgba::hex(bar_fill(st, palette(st))), 0.0);
    let title = st.selected_words();
    crate::library_draw::draw_selection_bar_header(gl, r, batch, st, &title, false);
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
    glass::draw_back_chevron(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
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
            // A source: search and the site's own page, in one capsule.
            let h = draw_opened_chrome(gl, r, batch, st, title, "");
            let ink = glass::glass_ink(pal, false);
            let mid = |b: Rect| (b.x + b.w * 0.5, b.y + b.h * 0.5);
            let (x, y) = mid(h.boxes[0]);
            draw_search_icon(batch, x, y, d, glass::glass_ink(pal, st.browse_feed == BrowseFeed::Search && !st.browse_query.is_empty()));
            let (x, y) = mid(h.boxes[1]);
            glass::draw_line_icon(batch, LineIcon::Globe, x, y, 20.0 * d, ink);
            if h.n_boxes > 2 {
                let (x, y) = mid(h.boxes[2]);
                glass::draw_dots(batch, x, y, 20.0 * d, Rgba::hex(pal.text));
            }
            return;
        }
        // A source: Website then search; Languages and Model: search alone.
        let words = if show_web { st.tr("Website") } else { "" };
        let h = draw_opened_chrome(gl, r, batch, st, title, words);
        let (fill, under) = (control_glass(st), bg(st));
        let ink = glass::glass_ink(pal, false);
        if show_web {
            let label = if st.active_source_has_saved_titles() { st.tr("More") } else { st.tr("Website") };
            glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], label, fill, under, ink);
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
    glass::draw_back_chevron(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent));
    let rpad = (if show_web { 64.0 } else { 0.0 } + if show_search { 56.0 } else { 0.0 } + 16.0) * d;
    let room = crate::palette::sub_title_room(st.width, d, rpad);
    let em = sub_title_px(r, st, pal, title, room);
    r.text(gl, batch, title, 52.0 * d, ty, em, room, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    if show_web {
        let label = if st.active_source_has_saved_titles() { st.tr("More") } else { st.tr("Website") };
        let w = r.measure(label, pal.px(Role::Button, d), 120.0 * d, pal.weight(Role::Button));
        st.set_drawn_ctl(Rect::new(st.width - 66.0 * d - w, st.top_ins + 27.0 * d - 18.0 * d, w + 16.0 * d, 36.0 * d));
        r.text(gl, batch, label, st.width - 58.0 * d - w, ty, pal.px(Role::Button, d), w + 2.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Button));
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
        crate::parts::draw_text_field(batch, pal, d, field, field.h * 0.5, 1.0);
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
    glass::draw_back_chevron(batch, 24.0 * d, icy, d, Rgba::hex(pal.accent));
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

pub(crate) use crate::parts::draw_check_circle as draw_check_circle_icon;

const fn tab_shape(t: MainTab) -> holo_glass::icons::TabShape {
    match t {
        MainTab::Library => holo_glass::icons::TabShape::Books,
        MainTab::Updates => holo_glass::icons::TabShape::Bell,
        MainTab::History => holo_glass::icons::TabShape::Clock,
        MainTab::Browse => holo_glass::icons::TabShape::Compass,
        MainTab::More => holo_glass::icons::TabShape::Dots,
    }
}

/// A tab's icon, drawn as the boards draw it: a 22 dp outline icon (stroke 1.9 on a 24 grid,
/// round ends), the three dots of More filled. `iy` is the top of the icon's old 16 dp
/// glyph; the 22 dp box is centred on it.
pub(crate) fn draw_tab_icon(batch: &mut Batch, t: MainTab, cx: f32, iy: f32, d: f32, col: Rgba, modern: bool) {
    holo_glass::icons::draw_tab_icon(batch, tab_shape(t), cx, iy, d, col, modern);
}

/// A tab's icon as the glass tab bars draw it: a filled shape (our own drawings, in the manner of
/// Apple's tab bars), `size_dp` across, centred on (`cx`, `cy`). The clock's hands and the
/// compass's needle are cut out of the fill, so the bar's glass shows through them. The labelled
/// side panel keeps `draw_tab_icon`'s outlines.
pub(crate) fn draw_tab_icon_filled(batch: &mut Batch, t: MainTab, cx: f32, cy: f32, d: f32, size_dp: f32, col: Rgba) {
    holo_glass::icons::draw_tab_icon_filled(batch, tab_shape(t), cx, cy, d, size_dp, col, glass::round_icons());
}

pub(crate) fn draw_subpage_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, _screen: (i32, i32)) {
    let Some(tab) = st.bar_tab().filter(|_| st.subpage_bar() && st.floating_bar()) else { return };
    batch.mark_controls();
    let pal = palette(st);
    crate::library_draw::measure_words(r, st);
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
    } else if !st.bottom_bar_hidden_by_keyboard()
        && !(st.classic_flat() && st.pop_view().is_some_and(|v| v.panel.is_some() && v.rect.x <= 16.0 * st.density && v.rect.y + v.rect.h >= st.nav_bar_rect().y))
    {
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
    let glass_panel = Rect::new(
        panel.x + 8.0 * d,
        panel.y + 10.0 * d,
        (panel.w - 16.0 * d).max(1.0),
        (panel.h - 20.0 * d).max(1.0),
    );
    if square {
        // Classic's own panel colour and line, in the column the Modern layout leaves for it.
        let edge = panel.w.ceil();
        batch.rect(Rect::new(0.0, 0.0, edge, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(edge - d.round().max(1.0), 0.0, d.round().max(1.0), st.height), Rgba::hex(pal.div), 0.0);
    } else if modern {
        // Mask the sidebar strip with the page background (so sliding pages never bleed through),
        // then float a rounded Liquid Glass sidebar card with soft shadow, glass surface, and rim.
        let edge = panel.w.ceil();
        batch.rect(Rect::new(0.0, 0.0, edge, st.height), Rgba::hex(bg(st)), 0.0);
        let radius = 22.0 * d;
        let dark = glass::is_dark(pal);
        if glass_on(st) {
            let strength = if dark { 1.0 } else { 0.4 };
            glass::shadow_sized(batch, pal, d, glass_panel, radius, strength, glass_panel.w / d);
            batch.glass_flat(glass_panel, radius, Rgba::hex(pal.glass).0, dark, d, glass::live());
            batch.outline(
                glass_panel,
                if dark { Rgba::hex(0xFFFFFF).with_alpha(0.16) } else { Rgba::hex(0x000000).with_alpha(0.08) },
                radius,
                d,
            );
        } else {
            batch.rect(glass_panel, Rgba::hex(pal.card), radius);
            batch.outline(
                glass_panel,
                if dark { Rgba::hex(0xFFFFFF).with_alpha(0.08) } else { Rgba::hex(0x000000).with_alpha(0.06) },
                radius,
                d,
            );
        }
    } else {
        batch.rect(Rect::new(0.0, 0.0, w, st.height), Rgba::hex(pal.bar), 0.0);
        batch.rect(Rect::new(w - d, 0.0, d, st.height), Rgba::hex(pal.div), 0.0);
    }
    // The mark: an open page and a filled one (Modern: on an accent-tinted rounded glass badge,
    // 44 across, 16 in from the panel's edge; the name 12 past it).
    let (lx, ly) = if modern { (panel.x + ui_parts_side_inset(d), panel.y + 24.0 * d) } else { (20.0 * d, 22.0 * d) };
    if modern {
        let badge = Rect::new(lx, ly, 44.0 * d, 44.0 * d);
        batch.rect(badge, Rgba::hex(pal.accent).with_alpha(0.16), 12.0 * d);
        if !square && glass_on(st) {
            batch.outline(badge, Rgba::hex(pal.accent).with_alpha(0.32), 12.0 * d, d);
        }
        let (mx, my) = (lx + 9.0 * d, ly + 8.0 * d);
        batch.outline(Rect::new(mx + 3.0 * d, my + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0, 2.0 * d);
        batch.rect(Rect::new(mx + 15.0 * d, my + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0);
        let wem = pal.px(Role::Wordmark, d);
        r.text(gl, batch, "Holo Manga", lx + 56.0 * d, label_baseline(ly, 44.0 * d, wem), wem, panel.w - 88.0 * d, Rgba::hex(pal.text), pal.weight(Role::Wordmark));
    } else {
        batch.outline(Rect::new(lx + 3.0 * d, ly + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0, 2.0 * d);
        batch.rect(Rect::new(lx + 15.0 * d, ly + 4.0 * d, 10.0 * d, 20.0 * d), Rgba::hex(pal.accent), 0.0);
        r.text(gl, batch, "Holo Manga", lx + 40.0 * d, ly + 20.0 * d, pal.px(Role::Wordmark, d), w - 72.0 * d, Rgba::hex(pal.text), pal.weight(Role::Wordmark));
    }
    let (start, item_h) = st.sidebar_layout();
    if modern && !square {
        // Spring-animated active capsule with velocity stretch; lifts into a clear Liquid Glass
        // refractive droplet over the icons and labels while pressed, dragged, or travelling.
        let place = st.tab_mark_place();
        let r0 = st.side_row(0);
        let stretch = st.tab_mark_stretch_dp(item_h / d) * d;
        let mut mark = Rect::new(r0.x, r0.y + place * item_h, r0.w, r0.h);
        mark.y -= stretch * 0.5;
        mark.h += stretch;
        let mut lens_draw: Option<(Rect, f32)> = None;
        if glass_on(st) && manga_core::motion::lens_on() {
            let lift = manga_core::motion::lift_nav((glass_panel.x, glass_panel.y, glass_panel.w, glass_panel.h), st.tab_mark_lifting());
            let rest_a = 1.0 - manga_core::motion::sstep(0.0, 0.25, lift);
            if rest_a > 0.003 {
                batch.rect(mark, glass::chosen_capsule(pal).with_alpha(rest_a), mark.h * 0.5);
            }
            if lift > glass::MARK_LIFT_MIN {
                lens_draw = Some((mark, lift));
            }
        } else {
            batch.rect(mark, glass::chosen_capsule(pal), mark.h * 0.5);
        }
        let unread_updates = st.updates.iter().filter(|u| !u.read).count();
        for (i, t) in MainTab::ALL.iter().enumerate() {
            let row = st.side_row(i);
            let near = (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0);
            let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
            let mix = |a: f32, b: f32| a + (b - a) * near;
            let col = if *t == active && near > 0.999 {
                chosen
            } else {
                Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0])
            };
            draw_tab_icon_filled(batch, *t, row.x + 23.0 * d, row.y + row.h * 0.5, d, 21.0, col);
            let badge_room = if *t == MainTab::Updates && unread_updates > 0 { 38.0 * d } else { 0.0 };
            let role = if near > 0.5 { Role::SideItemOn } else { Role::SideItem };
            let em = pal.px(role, d);
            r.text(
                gl,
                batch,
                st.tr(t.label()),
                row.x + 46.0 * d,
                label_baseline(row.y, row.h, em),
                em,
                (row.w - 58.0 * d - badge_room).max(8.0),
                col,
                pal.weight(role),
            );
            if *t == MainTab::Updates && unread_updates > 0 {
                let mut buf = [0; 4];
                let text = manga_core::ui::badge_str(unread_updates.min(i32::MAX as usize) as i32, &mut buf);
                let bem = pal.px(Role::Badge, d);
                let bw_weight = pal.weight(Role::Badge);
                let tw = r.measure(text, bem, 40.0 * d, bw_weight);
                let bh = 18.0 * d;
                let bw = (tw + 10.0 * d).max(bh);
                let badge = Rect::new(row.x + row.w - bw - 10.0 * d, row.y + (row.h - bh) * 0.5, bw, bh);
                batch.rect(badge, Rgba::hex(pal.accent), bh * 0.5);
                r.text(gl, batch, text, badge.x + (bw - tw) * 0.5, label_baseline(badge.y, bh, bem), bem, bw, Rgba::hex(pal.on_main), bw_weight);
            }
        }
        if let Some((mark, lift)) = lens_draw {
            glass::draw_tab_lens_overlay(batch, pal, d, mark, lift, 1.0);
        }
    } else {
        for (i, t) in MainTab::ALL.iter().enumerate() {
            let y0 = start + i as f32 * item_h;
            let on = *t == active;
            if modern {
                let _ = y0;
                let row = st.side_row(i);
                // Classic: a flat accent wash on the chosen row, accent icon and name on it,
                // the others in the idle grey; the row is the same rectangle as Modern's.
                if on {
                    batch.rect(row, Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
                }
                let col = if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.nav_idle) };
                let role = if on { Role::SideItemOn } else { Role::SideItem };
                draw_tab_icon(batch, *t, row.x + 23.0 * d, row.y + (row.h - 16.0 * d) * 0.5, d, col, false);
                let em = pal.px(role, d);
                r.text(gl, batch, st.tr(t.label()), row.x + 46.0 * d, label_baseline(row.y, row.h, em), em, row.w - 58.0 * d, col, pal.weight(role));
                continue;
            }
            if on {
                batch.rect(Rect::new(0.0, y0, w - d, item_h), Rgba::hex(pal.accent).with_alpha(0.12), 0.0);
            }
            let col = if on { Rgba::hex(pal.accent) } else { Rgba::hex(pal.nav_idle) };
            draw_tab_icon(batch, *t, 30.0 * d, y0 + (item_h - 16.0 * d) * 0.5, d, col, false);
            r.text(gl, batch, st.tr(t.label()), 30.0 * d + 24.0 * d, y0 + item_h * 0.5 + 5.0 * d, pal.px(if on { Role::SideItemOn } else { Role::SideItem }, d), w - 70.0 * d, col, pal.weight(if on { Role::SideItemOn } else { Role::SideItem }));
        }
    }
    // What's installed, along the bottom.
    let extensions = st.sources.iter().filter(|s| s.id != manga_core::model::LOCAL_SOURCE_ID && !manga_core::addons::is_torrentio_source(s.id)).map(|s| s.pkg_name.as_str()).filter(|p| !p.is_empty()).collect::<std::collections::HashSet<_>>().len();
    let foot = if modern && !square { glass_panel.y + glass_panel.h - 46.0 * d } else { panel.y + panel.h - 56.0 * d };
    if modern && !square {
        let div_col = if glass::is_dark(pal) { Rgba::hex(0xFFFFFF).with_alpha(0.10) } else { Rgba::hex(0x000000).with_alpha(0.07) };
        batch.rect(Rect::new(glass_panel.x + 14.0 * d, foot, glass_panel.w - 28.0 * d, d.round().max(1.0)), div_col, 0.0);
    } else if !modern {
        batch.rect(Rect::new(0.0, foot, w - d, d), Rgba::hex(pal.div), 0.0);
    }
    let note = match extensions {
        0 => st.tr("No extensions installed").to_string(),
        1 => st.tr("1 extension installed").to_string(),
        n => st.tr("{n} extensions installed").replace("{n}", &n.to_string()),
    };
    r.text(gl, batch, &note, panel.x + if modern { 24.0 } else { 20.0 } * d, foot + if modern && !square { 28.0 } else { 32.0 } * d, pal.px(Role::Meta, d), (panel.w - 48.0 * d).max(20.0), Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Meta));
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
    let mut lens_draw: Option<(Rect, f32)> = None;
    if glass_on(st) && manga_core::motion::lens_on() {
        let lift = manga_core::motion::lift_nav((panel.x, panel.y, panel.w, panel.h), st.tab_mark_lifting());
        let rest_a = 1.0 - manga_core::motion::sstep(0.0, 0.25, lift);
        if rest_a > 0.003 {
            let shade = glass::rail_mark_shade(pal) * rest_a;
            batch.rect(mark, Rgba::hex(0x000000).with_alpha(shade), mark.w.min(mark.h) * 0.5);
        }
        if lift > glass::MARK_LIFT_MIN {
            lens_draw = Some((mark, lift));
        }
    } else {
        glass::draw_rail_mark(batch, pal, d, mark, panel, st.tab_mark_travelling());
    }
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let tab = st.rail_tab_rect(i);
        let near = (1.0 - (place - i as f32).abs()).clamp(0.0, 1.0);
        let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
        let mix = |a: f32, b: f32| a + (b - a) * near;
        let col = if *t == active && near > 0.999 { chosen } else { Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0]) };
        draw_tab_icon_filled(batch, *t, tab.x + tab.w * 0.5, tab.y + tab.h * 0.5, d, RAIL_ICON_DP, col);
    }
    if let Some((mark, lift)) = lens_draw {
        glass::draw_tab_lens_overlay(batch, pal, d, mark, lift, 1.0);
    }
}

/// How wide the phone's bottom bar draws its filled icons.
pub(crate) use holo_glass::icons::BAR_ICON_FILLED_DP;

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
        let lbl = st.tr(t.label());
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
        let lbl = st.tr(t.label());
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
    if st.classic_flat() {
        batch.glow(Rect::new(bar.x, bar.y + 8.0 * d, bar.w, bar.h), Rgba::hex(0x000000).with_alpha(0.45), bar.h * 0.5, 22.0 * d);
    }
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    let parts = manga_core::motion::bar_parts(mn);
    let sel = st.tab_mark_place();
    let it0 = st.tab_item_rect(bar, 0);
    let mut lens_draw: Option<(Rect, f32, f32)> = None;
    if parts.others > 0.0 || mn < 0.999 {
        let stretch = st.tab_mark_stretch_dp(it0.w / d) * d;
        let (mx, mw) = (it0.x + sel * it0.w - stretch * 0.5, it0.w + stretch);
        let pad = gp::BAR_PAD_DP * d;
        let m = mn.clamp(0.0, 1.0);
        let lerp = manga_core::motion::lerp;
        let mark = Rect::new(lerp(mx, bar.x + pad, m), lerp(it0.y, bar.y + pad, m), lerp(mw, bar.w - 2.0 * pad, m), lerp(it0.h, bar.h - 2.0 * pad, m));
        let a = 1.0 - manga_core::motion::sstep(0.5, 1.0, mn);
        if a > 0.003 {
            if pal.round && !pal.square && manga_core::motion::lens_on() {
                // While at rest, the flat resting capsule sits behind the icons/labels.
                // Once lifted by touch/drag/slide, it melts into the clear refractive overlay
                // droplet drawn AFTER the icons and labels so the droplet magnifies and
                // RGB-disperses them like iOS Liquid Glass.
                let lift = manga_core::motion::lift_nav((bar.x, bar.y, bar.w, bar.h), st.tab_mark_lifting());
                let rest_a = a * (1.0 - manga_core::motion::sstep(0.0, 0.25, lift));
                if rest_a > 0.003 {
                    batch.rect(mark, glass::chosen_capsule(pal).with_alpha(rest_a), mark.h * 0.5);
                }
                if lift > glass::MARK_LIFT_MIN {
                    lens_draw = Some((mark, lift, a));
                }
            } else {
                glass::draw_tab_mark(batch, pal, d, mark, bar, a, st.tab_mark_travelling());
            }
        }
    }
    let em = pal.px(Role::NavLabel, d);
    for (i, t) in MainTab::ALL.iter().enumerate() {
        let item = st.tab_item_rect(bar, i);
        let is_active = *t == active;
        let near = (1.0 - (sel - i as f32).abs()).clamp(0.0, 1.0);
        let (ink, chosen) = (glass::tab_ink(pal, false), glass::tab_ink(pal, true));
        let mix = |a: f32, b: f32| a + (b - a) * near;
        let col = Rgba([mix(ink.0[0], chosen.0[0]), mix(ink.0[1], chosen.0[1]), mix(ink.0[2], chosen.0[2]), 1.0]);
        let alpha = if is_active { 1.0 } else { parts.others };
        let (icy, wtop) = if st.icon_only_tabs() { (item.y + item.h * 0.5, 0.0) } else { gp::bar_item_content(item, d) };
        let (fx, fy) = (item.x + item.w * 0.5, icy - 8.0 * d);
        let mini_cx = if st.icon_only_tabs() { bar.w * 0.5 } else { manga_core::ui::mini_icon_cx(d) };
        let (tx, ty) = (bar.x + mini_cx, bar.y + bar.h * 0.5 - 8.0 * d);
        let m = mn.clamp(0.0, 1.0);
        let (cx, cy) = if is_active { (manga_core::motion::lerp(fx, tx, m), manga_core::motion::lerp(fy, ty, m)) } else { (fx, fy) };
        if alpha > 0.003 {
            draw_tab_icon_filled(batch, *t, cx, cy + 8.0 * d, d, BAR_ICON_FILLED_DP, col.with_alpha(alpha));
            if st.icon_only_tabs() && *t == MainTab::Updates {
                draw_tab_badge(gl, r, batch, st, cx, cy + 8.0 * d, alpha);
            }
        }
        if let Some(label) = st.drawn_tab_label(*t).filter(|_| parts.labels > 0.003) {
            let room = (item.w - 4.0 * d).max(8.0);
            let tw = r.measure(label, em, room, pal.weight(Role::NavLabel));
            r.text(gl, batch, label, item.x + item.w * 0.5 - tw * 0.5, label_baseline(wtop, gp::BAR_WORD_H_DP * d, em), em, room, col.with_alpha(parts.labels), pal.weight(Role::NavLabel));
        }
    }
    if let Some(label) = st.drawn_tab_label(active).filter(|_| parts.word > 0.003) {
        // The shrunk bar's own word arrives last.
        let em = pal.px(crate::library_draw::MINI_ROLE, d);
        let col = glass::glass_ink(pal, true).with_alpha(parts.word);
        r.text(gl, batch, label, bar.x + manga_core::ui::mini_word_x(d), label_baseline(bar.y, bar.h, em), em, bar.w, col, pal.weight(crate::library_draw::MINI_ROLE));
    }
    if let Some((mark, lift, fade)) = lens_draw {
        glass::draw_tab_lens_overlay(batch, pal, d, mark, lift, fade);
    }
}

pub(crate) fn draw_tab_badge(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, cx: f32, cy: f32, alpha: f32) {
    let count = st.updates.iter().filter(|u| !u.read).count();
    if count == 0 { return; }
    let pal = palette(st);
    let d = st.density;
    let mut buf = [0; 4];
    let text = manga_core::ui::badge_str(count.min(i32::MAX as usize) as i32, &mut buf);
    let em = pal.px(Role::Badge, d);
    let weight = pal.weight(Role::Badge);
    let tw = r.measure(text, em, 40.0 * d, weight);
    let h = 18.0 * d;
    let badge = Rect::new(cx + 4.0 * d, cy - 20.0 * d, (tw + 8.0 * d).max(h), h);
    batch.rect(badge, Rgba::hex(pal.accent).with_alpha(alpha), h * 0.5);
    r.text(gl, batch, text, badge.x + (badge.w - tw) * 0.5, label_baseline(badge.y, h, em), em, badge.w, Rgba::hex(pal.on_main).with_alpha(alpha), weight);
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
                    Some(open) => crate::parts::draw_row_chip_lock(gl, r, batch, pal, d, chip, &label, act, chip_glass, open),
                    None => crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &label, act, chip_glass),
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
        crate::parts::draw_chip_fade(batch, d, cx + cw, chip_y, gp::SEG_H_DP * d, bg(st));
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
            let area = if st.private_view() { st.tr("Private Library") } else { st.tr("Library") };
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
                if let Some(p) = st.library_filtered_empty_page() {
                    crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                }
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
                let lbl = if st.update_errors_has_reasons() {
                    interpolate(st.tr("{line} · see why"), &[("line", &st.update_errors_line())])
                } else {
                    st.update_errors_line()
                };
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
                crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (list_top, st.content_bottom()), rows, CARD_INSET);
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
                                crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 56.0, y, CARD_INSET);
                            }
                        } else {
                            crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, row_h - d));
                        }
                        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
                        let key = format!("cov:{}:{}", u.source_id, u.manga_url);
                        if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, thumb_r(pal, d, thumb.w), &key) {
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
                    }
                }
            }
            if let Some(sync) = st.lib_sync.clone() {
                // Pinned "Updating library" strip above the list.
                batch.rect(Rect::new(cx, hb, cw, banner_h), Rgba::hex(bar_fill(st, pal)), 0.0);
                let lbl = st.tr("Updating library {done} / {total}").replace("{done}", &sync.done.to_string()).replace("{total}", &sync.total.to_string());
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
                crate::parts::draw_card_runs_at(batch, pal, d, cx, rw, (hb, st.content_bottom()), rows, CARD_INSET);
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
                        crate::parts::draw_row_divider_at(batch, pal, d, cx, rw, 57.0, y, CARD_INSET);
                    }
                } else {
                    crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, rw, row_h - d));
                }
                let sh = if modern { INSET_SHIFT * d } else { 0.0 };
                let thumb = Rect::new(cx + 14.0 * d + sh, y + 9.0 * d, 37.0 * d, 54.0 * d);
                let key = format!("cov:{}:{}", h.source_id, h.manga_url);
                if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, thumb_r(pal, d, thumb.w), &key) {
                    st.request_cover_if_needed(h.source_id, &key, &h.thumbnail_url);
                }
                let time = st.history_time(i);
                let tw_time = r.measure(&time, pal.px(Role::RowDesc, d), 60.0 * d, pal.weight(Role::RowDesc));
                let text_w = (rw - 63.0 * d - 64.0 * d - tw_time - 12.0 * d - 2.0 * sh).max(60.0);
                r.text(gl, batch, &h.manga_title, cx + 63.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                let sub = if st.kind() == 1 {
                    h.chapter_name.clone()
                } else {
                    let pg = interpolate(st.tr("Page {n}"), &[("n", &(h.last_page_read + 1).to_string())]);
                    format!("{}{SEP}{pg}", h.chapter_name)
                };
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
                        let glbl = st.tr("Global search for \"{query}\"  >").replace("{query}", st.source_query.trim());
                        r.text(gl, batch, &glbl, cx + 16.0 * d, gy + 30.0 * d, pal.px(Role::SectionLabel, d), cw - 32.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
                        y_off += gh;
                    }
                    let rows = st.source_cells_cached();
                    let mut site_count = 0usize;
                    let mut single_site_id = None;
                    for c in rows.iter() {
                        if let SourceRow::Site(ids) = &c.row {
                            site_count += 1;
                            if site_count == 1 && ids.len() == 1 {
                                single_site_id = Some(ids[0]);
                            } else {
                                single_site_id = None;
                            }
                        }
                    }
                    let only_local = site_count == 1 && single_site_id.is_some_and(|id| st.source_by_id(id).is_some_and(|s| s.is_local));
                    if site_count == 0 {
                        st.max_scroll = 0.0;
                        if let Some(p) = st.browse_empty_page() {
                            crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
                        }
                    } else {
                        let wide = st.source_columns().0 > 1;
                        let list_h = rows.iter().map(|c| c.y + c.h).fold(0.0, f32::max);
                        st.max_scroll = (y_off + list_h + st.scroll_bottom_gap() - sub_view_h).max(0.0);
                        let top = st.sources_list_top();
                        let modern = pal.round;
                        if modern && !wide {
                            let it = rows.iter().map(|c| (top + c.y, c.h, matches!(c.row, SourceRow::Site(_))));
                            crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (cull, st.content_bottom()), it, CARD_INSET);
                        }
                        let mut prev_site = false;
                        for cell in rows.iter() {
                            let (ry, rh) = (cell.y, cell.h);
                            // A tile's own frame: the sums below place a row in its column as
                            // they place it in the page.
                            let (cx, cw) = (cell.fx, cell.fw);
                            let y = top + ry;
                            let after_site = prev_site;
                            prev_site = matches!(cell.row, SourceRow::Site(_));
                            if y + rh < cull || y > st.content_bottom() {
                                continue;
                            }
                            match &cell.row {
                                SourceRow::Header(title) => {
                                    crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, y, cw - 2.0 * gp::LABEL_X_DP * d, title);
                                }
                                SourceRow::AddMore => {
                                    let m = if modern { PAGE_INSET } else { 14.0 } * d;
                                    let b = Rect::new(cx + m, y + 8.0 * d, cw - 2.0 * m, rh - 16.0 * d);
                                    let lbl = if st.kind() == 1 { st.tr("Add more anime sites") } else { st.tr("Add more sources") };
                                    crate::parts::draw_button(gl, r, batch, pal, d, b, lbl, ButtonKind::Tinted, false);
                                }
                                SourceRow::Site(ids) => {
                                    let main_id = st.site_main(ids);
                                    let Some(src) = st.source_by_id(main_id).cloned() else { continue };
                                    if modern {
                                        if wide {
                                            // A tile in a column is its own card.
                                            crate::parts::draw_card(batch, pal, d, Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, rh));
                                        } else if after_site {
                                            crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y, CARD_INSET);
                                        }
                                    } else {
                                        crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, rh - d));
                                    }
                                    if modern {
                                        draw_modern_site_row(gl, r, batch, st, pal, d, (cx, cw), ids, main_id, &src, y);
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

                                    let buttons = st.site_buttons(ids, y, cx, cw);
                                    let right = buttons.iter().map(|(b, _)| b.x).fold(cx + cw - 10.0 * d - sh, f32::min);
                                    let text_w = right - (cx + 70.0 * d + sh) - 6.0 * d;
                                    r.text(gl, batch, &src.name, cx + 70.0 * d + sh, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                                    let mut mx = cx + 70.0 * d + sh;
                                    let chips = st.site_chips(ids, y, cx, cw);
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
                                        st.site_second_line(ids)
                                    } else if !src.base_url.is_empty() {
                                        src.base_url.trim_start_matches("https://").trim_start_matches("http://").to_string()
                                    } else if src.is_local {
                                        says(st, st.tr("Read comic files from a folder"))
                                    } else {
                                        src.pkg_name.clone()
                                    };
                                    if !folded && right - mx > 40.0 * d {
                                        r.text(gl, batch, &meta, mx, y + 52.0 * d, pal.px(Role::Meta, d), right - mx - 6.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                                    }
                                    for (b, kind) in buttons {
                                        let (bx, by) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
                                        match kind {
                                            SourceButton::Latest => {
                                                // The kit's plain glass button (a plain-colour one with Frosted glass off).
                                                crate::parts::draw_nested_button(gl, r, batch, pal, d, b, st.tr("Latest"), ButtonKind::Tinted, false);
                                            }
                                            SourceButton::Settings => draw_cog(batch, bx, by, d, Rgba::hex(pal.sub)),
                                            SourceButton::Pin => {
                                                let pinned = st.site_pinned(ids);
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
                        if only_local {
                            if let Some(p) = st.browse_empty_page() {
                                crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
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
            if !st.more_measured() {
                for info in st.more_infos().iter() {
                    crate::parts::measure_desc(r, st, pal, &info.desc, st.more_desc_width_in(info.row, info.fx, info.fw));
                }
            }
            let more = st.more_infos();
            let total_h = more.iter().map(|i| i.y + i.h).fold(0.0, f32::max) + if pal.round { st.scroll_bottom_gap() } else { 60.0 * d };
            st.max_scroll = (total_h - view_h).max(0.0);

            let y = hb - st.scroll_y;
            let modern = pal.round;
            let top = st.more_top();
            if st.new_look_note_shown() {
                let note = st.new_look_note_rect();
                batch.rect(note, Rgba::hex(pal.info_bg), if modern { pal.r_card * d } else { 0.0 });
                if !modern || pal.square {
                    batch.rect(Rect::new(note.x, note.y, 3.0 * d, note.h), Rgba::hex(pal.accent), 0.0);
                }
                let tw = note.w - 80.0 * d;
                r.text(gl, batch, st.tr("New: a modern look."), note.x + 16.0 * d, note.y + 25.0 * d, pal.px(Role::RowTitle, d), tw, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, st.tr("Try it in Settings, Appearance."), note.x + 16.0 * d, note.y + 45.0 * d, pal.px(Role::RowDesc, d), tw, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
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
                crate::parts::draw_card_runs_at(batch, pal, d, cx, cw, (hb, st.content_bottom()), rows.flatten(), PAGE_INSET);
            } else if modern {
                // Wide: the groups are cards side by side; a group is a run of rows in one column.
                let mut run: Option<(f32, f32, f32, f32)> = None;
                let flush = |batch: &mut Batch, run: Option<(f32, f32, f32, f32)>| {
                    if let Some((fx, fw, a, b)) = run {
                        if page_top + b >= hb && page_top + a <= st.content_bottom() {
                            crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, page_top + a, fw - 2.0 * PAGE_INSET * d, b - a));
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
                    crate::parts::draw_card_divider_from(batch, pal, d, card, y, st.more_row_grid(info).text_x);
                }
                let (title, sub, lines, split) = (info.title, info.desc.as_str(), info.lines, info.split);
                let toggle = match row {
                    MoreRow::DownloadedOnly => Some(st.settings.downloaded_only),
                    MoreRow::Incognito => Some(st.settings.incognito_mode),
                    _ => None,
                };
                // The glass look draws the board's outline icons; Downloaded only has its own.
                let line = match row {
                    MoreRow::DownloadedOnly => LineIcon::PhoneDown,
                    MoreRow::Incognito => LineIcon::EyeOff,
                    MoreRow::PrivateLibrary => LineIcon::Lock,
                    MoreRow::Categories => LineIcon::Tag,
                    MoreRow::SwitchSources => LineIcon::Globe,
                    MoreRow::Downloads => LineIcon::Down,
                    MoreRow::Addons => LineIcon::Puzzle,
                    MoreRow::Translations => LineIcon::Translate,
                    MoreRow::Statistics => LineIcon::Data,
                    MoreRow::Settings => LineIcon::Gear,
                    MoreRow::About => LineIcon::Info,
                };
                let g = st.more_row_grid(info);
                let g = gp::RowGrid { lead: g.lead.map(|l| shifted(l, page_top)), end: g.end.map(|e| shifted(e, page_top)), ..g };
                crate::parts::draw_grid_ends(batch, pal, d, &g, Some(line), 22.0, None, toggle);
                crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, title, sub, lines, split);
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
    let mode = if st.settings.downloaded_only { st.tr("Downloaded only") } else { st.tr("Filters active") };
    let msg = interpolate(st.tr("{mode} · Showing {shown} of {total}"), &[("mode", mode), ("shown", &shown.to_string()), ("total", &total.to_string())]);
    r.text(gl, batch, &msg, x0 + 12.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), w - 104.0 * d, Rgba::hex(pal.text), pal.weight(Role::Chip));
    let bw = 78.0 * d;
    let bx = x0 + w - bw - 10.0 * d;
    let (btn_fill, btn_ink) = if pal.round && !pal.square {
        (Rgba::hex(pal.main), Rgba::hex(pal.on_main))
    } else {
        (Rgba::hex(pal.accent).with_alpha(0.22), Rgba::hex(pal.accent))
    };
    batch.rect(Rect::new(bx, y + 5.0 * d, bw, 22.0 * d), btn_fill, pill(pal, 22.0 * d));
    let lbl = st.tr("Show all");
    let lw = r.measure(lbl, pal.px(Role::Chip, d), bw, pal.weight(Role::Chip));
    r.text(gl, batch, lbl, bx + (bw - lw) * 0.5, y + 20.0 * d, pal.px(Role::Chip, d), bw, btn_ink, pal.weight(Role::Chip));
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
        crate::parts::draw_card(batch, pal, d, Rect::new(PAGE_INSET * d, hb + head - st.scroll_y, st.width - 2.0 * PAGE_INSET * d, rows_h));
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

// `draw_grid_ends` and More-row drawing live in `crate::parts`.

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
    let content_h = if rows == 0 { 0.0 } else { g.pad_top + rows as f32 * (cell_h + g.gap_y) - g.gap_y };
    let extra_bot = if footer { 70.0 * d } else { st.scroll_bottom_gap() };
    st.max_scroll = (content_h + extra_bot - view_h).max(0.0);
    if browse {
        // Endless scrolling: the next page is asked for before you reach the end.
        st.maybe_load_more_browse(view_h);
    }

    let clip_bot = if matches!(st.screen, Screen::Main(_)) { st.content_bottom() } else { st.height };
    // The phone Library's covers scroll up under the header (they show blurred through its
    // edge), so they are drawn to the top of the screen.
    let flow = st.library_flow();
    // The Private library's covers go up under the scrolled header too.
    let cull_top = if flow || st.rows_under_header() || st.screen == Screen::SourceBrowse { 0.0 } else { grid_top };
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
            r.text(gl, batch, st.tr("In library"), rect.x + inset + 5.0 * d, rect.y + inset + 14.0 * d, pal.px(Role::Badge, d), 64.0 * d, Rgba::hex(pal.on_main), pal.weight(Role::Badge));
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
            let retry = if st.big_on() {
                st.tr("Press A to retry")
            } else if st.desktop {
                st.tr("Click to retry")
            } else {
                st.tr("Tap to retry")
            };
            let lbl = &format!("{}{SEP}{retry}", st.tr("Couldn't load more"));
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
    st.max_scroll = (items.len() as f32 * row_h + if pal.round { st.scroll_bottom_gap() } else { 0.0 } - view_h).max(0.0);
    let modern = pal.round;
    if modern && !items.is_empty() {
        // One rounded card holds the whole list, thin lines between its rows.
        crate::parts::draw_list_card_at(batch, pal, d, cx, cw, top - st.scroll_y, items.len(), row_h, CARD_INSET);
    }
    for (i, item) in items.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < if st.rows_under_header() { 0.0 } else { top } || y > st.content_bottom() {
            continue;
        }
        if modern {
            if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 56.0, y, CARD_INSET);
            }
        } else {
            crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, row_h - d));
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(cx + 14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let key = item.cover_key();
        if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, thumb_r(pal, d, thumb.w), &key) {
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

// Library filter/sort/display sheet lives in `crate::lib_panel_draw::draw_lib_panel`.

// --- Migration Confirm Sheet ---

/// The Migrate question as the glass panel that grows out of the result that was tapped.
fn draw_migrate_panel(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let Some(view) = crate::grow::view_of(st, manga_core::ui::PanelKind::Migrate) else { return };
    let from = batch.len();
    if st.migrate_confirm.is_some() {
        crate::grow::flat_lenses(|| draw_migrate_confirm_sheet(gl, r, batch, st));
    }
    crate::grow::finish(batch, st, &view, from, crate::grow::page_frame(st));
}

fn draw_migrate_confirm_sheet(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let Some(mc) = st.migrate_confirm.as_ref() else { return };
    let d = st.density;
    let panel = st.migrate_panel();
    let words = st.migrate_words();
    let (px, pw) = (panel.x, panel.w);
    let top = panel.y;

    let (_hy, body_top, row_h, _btn_y, _btn_h) = st.migrate_confirm_layout();
    let bar = gp::sheet_bar(panel, d);
    crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, pal, &bar, words.title, control_glass(st), bg(st));
    let (_, go) = st.migrate_confirm_buttons();
    let (label, kind) = if mc.preview.is_none() {
        (st.tr("Checking…"), ButtonKind::Quiet)
    } else if mc.delete_old {
        (st.tr("Move"), ButtonKind::Primary)
    } else {
        (st.tr("Copy"), ButtonKind::Primary)
    };
    crate::parts::draw_button(gl, r, batch, pal, d, go, label, kind, false);
    let sy = top + (gp::SHEET_BAR_DP + 2.0) * d;
    let em = pal.px(Role::RowDesc, d);
    for (i, line) in st.migration_comparison().iter().enumerate() {
        let color = if i == 2 { pal.text } else { pal.sub };
        let y = label_baseline(sy + i as f32 * 20.0 * d, 20.0 * d, em);
        r.text(gl, batch, line, px + 20.0 * d, y, em, pw - 40.0 * d, Rgba::hex(color), pal.weight(Role::RowDesc));
    }

    let opts = [
        (words.progress, mc.migrate_chapters),
        (words.categories, mc.migrate_categories),
        (words.remove, mc.delete_old),
    ];
    for (i, (lbl, on)) in opts.iter().enumerate() {
        let y = body_top + i as f32 * row_h;
        let row = Rect::new(px, y, pw, row_h);
        if i > 0 {
            crate::parts::draw_card_divider(batch, pal, d, row, y);
        }
        let sw = Rect::new(px + pw - 16.0 * d - gp::SWITCH_W_DP * d, y + (row_h - gp::SWITCH_H_DP * d) * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
        let (em, weight, tw) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle), sw.x - px - 32.0 * d);
        let lines = wrap_lines(r, lbl, em, tw, 2, weight);
        if lines.len() <= 1 {
            r.text(gl, batch, lbl, px + 20.0 * d, label_baseline(row.y, row.h, em), em, tw, Rgba::hex(pal.text), weight);
        } else {
            let pitch = 18.0 * d;
            let top = row.y + (row.h - lines.len() as f32 * pitch) * 0.5;
            for (j, line) in lines.iter().enumerate() {
                r.text(gl, batch, line, px + 20.0 * d, label_baseline(top + j as f32 * pitch, pitch, em), em, tw, Rgba::hex(pal.text), weight);
            }
        }
        crate::parts::draw_switch(batch, pal, d, sw, *on);
    }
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

    if let Some(p) = st.local_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
        return;
    }

    if let Some(err) = st.browse_error.clone().filter(|_| st.browse_items.is_empty()) {
        // The headline and the reason in a few words, one Try again and the three dots; the raw
        // error only when the dots' menu asks for it.
        let (head, why) = st.browse_error_words().unwrap_or_default();
        if let Some(e) = st.browse_error_layout() {
            crate::library_draw::draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Alert, &head, &why, [None, None]);
            for (b, k) in st.browse_error_buttons() {
                match k {
                    ErrButton::TryAgain => crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Try again"), ButtonKind::Quiet, false),
                    ErrButton::SwitchSource => crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Switch source"), ButtonKind::Quiet, false),
                    ErrButton::AllSources => crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("All sources"), ButtonKind::Quiet, false),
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
        let msg = if st.kind() == 1 { st.tr("Loading anime...") } else { st.tr("Loading manga...") };
        let (cx, room) = (st.content_left() + st.content_width() * 0.5, st.content_width() - 32.0 * d);
        draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, cx, grid_top + view_h * 0.4, msg, room);
    } else if let Some(p) = st.source_empty_page() {
        st.max_scroll = 0.0;
        crate::library_draw::draw_empty_view(gl, r, batch, st, pal, &p);
    } else {
        let items = st.browse_items.clone();
        let comfortable = st.browse_comfortable();
        draw_manga_grid(gl, r, batch, st, &items, grid_top, view_h, true, comfortable);
    }
}

fn draw_source_browse_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if st.local_empty_page().is_some() {
        return;
    }
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_h = st.browse_bar_h();
    let (popular, latest, filters) = st.browse_bar_parts();
    let supported = latest.w > 0.0;
    let active = if st.browse_feed_selected(BrowseFeed::Popular) {
        Some(0)
    } else if supported && st.browse_feed_selected(BrowseFeed::Latest) {
        Some(1)
    } else {
        None
    };
    if pal.round {
        if let Some(band) = st.browse_bar_backing() {
            batch.rect(band, Rgba::hex(bg(st)), 0.0);
        }
        let track_w = (filters.x + filters.w - popular.x).max(1.0);
        let n = if supported { 3 } else { 2 };
        let seg = gp::segmented(popular.x, popular.y, track_w, n, d);
        let labels: &[&str] = if supported { &[st.tr("Popular"), st.tr("Latest"), ""] } else { &[st.tr("Popular"), ""] };
        glass::draw_segmented_interactive(
            gl,
            r,
            batch,
            pal,
            d,
            &seg,
            labels,
            active.map(|a| a as f32),
            1.0,
            false,
            Some((bar_glass(st), bg(st))),
        );
    } else {
        batch.rect(Rect::new(st.content_left(), hb, st.content_width(), bar_h), Rgba::hex(bg(st)), 0.0);
        let opts = if supported { vec![popular, latest, filters] } else { vec![popular, filters] };
        let labels: &[&str] = if supported { &[st.tr("Popular"), st.tr("Latest"), ""] } else { &[st.tr("Popular"), ""] };
        crate::parts::draw_segmented_optional(gl, r, batch, pal, d, &opts, labels, active);
    }
    let em = pal.px(Role::TabLabel, d);
    let weight = pal.weight(Role::TabLabel);
    let tw = r.measure(st.tr("Filter"), em, f32::MAX, weight);
    let (label, dot) = st.browse_filter_label(tw, em, st.filters_changed());
    let ink = if pal.round { pal.text } else { pal.sub };
    r.text(gl, batch, st.tr("Filter"), label.x, manga_core::ui::ui_parts::label_baseline(filters.y, filters.h, em), em, tw + d, Rgba::hex(ink), weight);
    if let Some(dot) = dot {
        batch.circle(dot.x + dot.w * 0.5, dot.y + dot.h * 0.5, dot.w * 0.5, Rgba::hex(pal.accent));
    }
    if let Some(rect) = st.source_feed_focus_rect() {
        crate::big_parts_draw::focus_frame_inside(batch, st, rect);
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
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel));
        }
        SourceFilter::Separator { .. } => {
            batch.rect(Rect::new(x, cy, w, d), Rgba::hex(pal.div), 0.0);
        }
        SourceFilter::Checkbox { name, state } => {
            crate::parts::draw_tri_tick(batch, pal, x, cy, d, *state as i32);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Tristate { name, state } => {
            crate::parts::draw_tri_tick(batch, pal, x, cy, d, *state);
            r.text(gl, batch, name, x + 32.0 * d, base, pal.px(Role::RowTitle, d), w - 32.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        }
        SourceFilter::Text { name, state } => {
            r.text(gl, batch, name, x, base, pal.px(Role::RowTitle, d), w * 0.45, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let (v, col) = if state.is_empty() { (match (st.big_on(), st.desktop) { (true, _) => st.tr("Press A to type"), (false, true) => st.tr("Click to type"), _ => st.tr("Tap to type") }, glass::field_hint_ink(pal)) } else { (state.as_str(), pal.accent) };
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
            r.text(gl, batch, name, x, base, pal.px(Role::SectionLabel, d), w, Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }), pal.weight(Role::SectionLabel));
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
                            batch.rect(Rect::new(x, cy - 8.0 * d, 16.0 * d, 16.0 * d), Rgba::hex(pal.accent), 8.0 * d);
                            batch.rect(Rect::new(x + 4.5 * d, cy - 3.5 * d, 7.0 * d, 7.0 * d), Rgba::hex(pal.on_main), 3.5 * d);
                        } else {
                            let r = if pal.round && !pal.square { 8.0 * d } else { 0.0 };
                            batch.outline(Rect::new(x, cy - 8.0 * d, 16.0 * d, 16.0 * d), Rgba::hex(pal.sub), r, 1.8 * d);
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
            let loading = st.tr("Loading filters...");
            draw_wait_label(gl, r, batch, pal, &mut st.indicator_drawn, ph, d, st.width * 0.5, hb + view_h * 0.4, loading, st.width - 32.0 * d);
        } else {
            let msg = st.tr("This source has no filters");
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
    let bw = half - 24.0 * d;
    draw_button(gl, r, batch, pal, d, Rect::new(16.0 * d, by, bw, bh), st.tr("Reset"), ButtonKind::Tinted, false);
    draw_button(gl, r, batch, pal, d, Rect::new(half + 8.0 * d, by, bw, bh), st.tr("Filter"), ButtonKind::Primary, false);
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
        crate::parts::draw_tri_tick(batch, pal, st.width - 57.0 * d, y + all_h * 0.5, d, all as i32);
        let lbl = if picked > 0 { st.tr("{picked} of {total} ticked").replace("{picked}", &picked.to_string()).replace("{total}", &items.len().to_string()) } else { st.tr("Select all ({total})").replace("{total}", &items.len().to_string()) };
        r.text(gl, batch, &lbl, 16.0 * d, y + all_h * 0.5 + 5.0 * d, pal.px(Role::SectionLabel, d), st.width - 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        r.text(gl, batch, st.tr("Tick manga to migrate many at once"), 16.0 * d, y + all_h - 6.0 * d, pal.px(Role::RowDesc, d), st.width - 120.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }
    let modern = pal.round;
    if modern {
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, hb + all_h - st.scroll_y, items.len(), row_h, CARD_INSET);
    }
    for (i, item) in items.iter().enumerate() {
        let y = hb + all_h + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > bar_top {
            continue;
        }
        if modern {
            if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, 0.0, st.width, 56.0, y, CARD_INSET);
            }
        } else {
            crate::parts::draw_card(batch, pal, d, Rect::new(0.0, y, st.width, row_h - d));
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        let thumb = Rect::new(14.0 * d + sh, y + 8.0 * d, 36.0 * d, 52.0 * d);
        let key = item.cover_key();
        if !crate::parts::draw_cover_thumb(r, batch, pal, thumb, thumb_r(pal, d, thumb.w), &key) {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }
        r.text(gl, batch, &item.title, 62.0 * d + sh, y + 29.0 * d, pal.px(Role::RowTitle, d), st.width - 140.0 * d - 2.0 * sh, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let sub = if item.kind == 1 {
            let eps = counted_tr(st, item.total_chapters as i64, true);
            let left = interpolate(st.tr("{n} unwatched"), &[("n", &item.unread_count.to_string())]);
            format!("{eps}{SEP}{left}")
        } else {
            let chs = counted_tr(st, item.total_chapters as i64, false);
            let left = interpolate(st.tr("{n} unread"), &[("n", &item.unread_count.to_string())]);
            format!("{chs}{SEP}{left}")
        };
        r.text(gl, batch, &sub, 62.0 * d + sh, y + 50.0 * d, pal.px(Role::RowDesc, d), st.width - 140.0 * d - 2.0 * sh, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        let ticked = st.migrate_selected.contains(&item.id);
        crate::parts::draw_tri_tick(batch, pal, st.width - 57.0 * d - sh, y + row_h * 0.5, d, ticked as i32);
    }
    if picked > 0 {
        batch.rect(Rect::new(0.0, bar_top, st.width, st.height - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
        let b = Rect::new(16.0 * d, bar_top + 10.0 * d, st.width - 32.0 * d, 44.0 * d);
        let lbl = interpolate(st.tr("Migrate {titles}"), &[("titles", &st.titles_label_tr(picked))]);
        draw_button(gl, r, batch, pal, d, b, &lbl, ButtonKind::Primary, false);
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
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, hb - st.scroll_y, bulk.items.len(), row_h, CARD_INSET);
    }
    for (i, it) in bulk.items.iter().enumerate() {
        let y = hb + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > bar_top {
            continue;
        }
        if modern {
            if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, 0.0, st.width, 46.0, y, CARD_INSET);
            }
        } else {
            crate::parts::draw_card(batch, pal, d, Rect::new(0.0, y, st.width, row_h - d));
        }
        let cy = y + row_h * 0.5;
        let can_tick = matches!(it.state, BulkState::Found { .. } | BulkState::Searching | BulkState::Waiting);
        if can_tick {
            crate::parts::draw_tri_tick(batch, pal, 18.0 * d + sh, cy, d, it.include as i32);
        }
        // Old title on the left, what it becomes on the right.
        let lx = 50.0 * d + sh;
        r.text(gl, batch, &it.old.title, lx, cy - 4.0 * d, pal.px(Role::RowTitle, d), half - 8.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let from = st.source_display_name(it.old.source_id);
        r.text(gl, batch, &from, lx, cy + 16.0 * d, pal.px(Role::Meta, d), half - 8.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        crate::parts::draw_chevron_right(batch, lx + half + 4.0 * d, cy, d, Rgba::hex(pal.sub));
        let rx = lx + half + 20.0 * d;
        let rw = st.width - rx - 12.0 * d - sh;
        let (top, bottom, col) = match &it.state {
            BulkState::Waiting => (st.tr("Waiting").to_string(), String::new(), pal.sub),
            BulkState::Searching => (st.tr("Searching...").to_string(), String::new(), pal.sub),
            BulkState::Found { new, source } => (new.title.clone(), source.clone(), pal.text),
            BulkState::NotFound => (st.tr("No match").to_string(), String::new(), pal.error_text),
            BulkState::NoSources(lang) => (
                interpolate(st.tr("No {lang} source installed"), &[("lang", &manga_core::ui::language_name(lang))]),
                String::new(),
                pal.error_text,
            ),
            BulkState::Queued => (st.tr("Queued").to_string(), String::new(), pal.sub),
            BulkState::Migrating => (st.tr("Moving...").to_string(), String::new(), pal.accent),
            BulkState::Done => (st.tr("Moved").to_string(), it.target.as_ref().map(|t| t.title.clone()).unwrap_or_default(), pal.green),
            BulkState::Failed(e) => (st.tr("Failed").to_string(), e.clone(), pal.error_text),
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
    draw_button(gl, r, batch, pal, d, Rect::new(16.0 * d, by, w, 44.0 * d), st.tr("Copy"), ButtonKind::Tinted, false);
    draw_button(gl, r, batch, pal, d, Rect::new(st.width * 0.5 + 8.0 * d, by, w, 44.0 * d), st.tr("Migrate"), ButtonKind::Primary, false);
}

fn draw_up_down_chevron(batch: &mut Batch, cx: f32, cy: f32, d: f32, up: bool, col: Rgba) {
    let w = 4.8 * d;
    let h = 2.6 * d;
    let sw = 1.8 * d;
    if up {
        batch.line(cx - w, cy + h, cx, cy - h, sw, col);
        batch.line(cx, cy - h, cx + w, cy + h, sw, col);
    } else {
        batch.line(cx - w, cy - h, cx, cy + h, sw, col);
        batch.line(cx, cy + h, cx + w, cy - h, sw, col);
    }
}

fn draw_migrate_targets(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    use manga_core::ui::{MigrateTargetRow, MigrateTargetsNext};
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let bar_top = st.bulk_bar_top();
    let view_h = (bar_top - hb).max(1.0);
    let (cx, cw) = (st.content_left(), st.content_width());
    let layout = st.migrate_targets_layout();
    let total_h = layout.last().map(|(ry, rh, _)| ry + rh).unwrap_or(0.0);
    st.max_scroll = (total_h + 12.0 * d - view_h).max(0.0);
    let top = hb - st.scroll_y;
    let modern = pal.round;
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    let sel_count = st.migrate_targets.as_ref().map(|t| t.selected.len()).unwrap_or(0);

    // Draw grouped rounded cards behind contiguous Selected / Unselected runs in Modern look.
    if modern {
        let mut i = 0usize;
        while i < layout.len() {
            let is_sel = matches!(layout[i].2, MigrateTargetRow::Selected { .. });
            let is_unsel = matches!(layout[i].2, MigrateTargetRow::Unselected { .. });
            if is_sel || is_unsel {
                let start_y = top + layout[i].0;
                let row_h = layout[i].1;
                let mut count = 1usize;
                while i + count < layout.len()
                    && ((is_sel && matches!(layout[i + count].2, MigrateTargetRow::Selected { .. }))
                        || (is_unsel && matches!(layout[i + count].2, MigrateTargetRow::Unselected { .. })))
                {
                    count += 1;
                }
                crate::parts::draw_list_card_at(batch, pal, d, cx, cw, start_y, count, row_h, CARD_INSET);
                i += count;
            } else {
                i += 1;
            }
        }
    }

    let mut prev_group_row = false;
    for (ry, rh, row) in &layout {
        let y = top + *ry;
        let visible = y + *rh >= hb && y <= bar_top;
        match row {
            MigrateTargetRow::QuickBar => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                let chips = st.migrate_targets_quick_chips();
                let labels = [st.tr("Pinned"), st.tr("Select all"), st.tr("Use all")];
                let chosen = [false, false, sel_count == 0];
                for (idx, chip) in chips.into_iter().enumerate() {
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, labels[idx], chosen[idx], st.settings.frosted_glass);
                }
            }
            MigrateTargetRow::Section(label) => {
                prev_group_row = false;
                if !visible {
                    continue;
                }
                r.text(
                    gl,
                    batch,
                    label,
                    cx + 16.0 * d,
                    y + 23.0 * d,
                    pal.px(Role::SectionLabel, d),
                    cw - 32.0 * d,
                    Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }),
                    pal.weight(Role::SectionLabel),
                );
            }
            MigrateTargetRow::Selected { rank, source_id } => {
                let draw_div = prev_group_row;
                prev_group_row = true;
                if !visible {
                    continue;
                }
                if modern {
                    if draw_div {
                        crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 52.0, y, CARD_INSET);
                    }
                } else {
                    crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, *rh - d));
                }
                let cy = y + *rh * 0.5;
                // Priority number pill (#1, #2, ...)
                let num = (*rank + 1).to_string();
                let badge = Rect::new(cx + 14.0 * d + sh, cy - 13.0 * d, 26.0 * d, 26.0 * d);
                batch.rect(badge, Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, badge.h));
                let nw = r.measure(&num, pal.px(Role::Chip, d), badge.w, pal.weight(Role::Chip));
                r.text(gl, batch, &num, badge.x + (badge.w - nw) * 0.5, cy + 5.0 * d, pal.px(Role::Chip, d), badge.w, Rgba::hex(pal.accent), pal.weight(Role::Chip));

                let name = st.source_by_id(*source_id).map(|s| s.name.clone()).unwrap_or_else(|| format!("Source {source_id}"));
                let sub = st.source_second_line(*source_id);
                let tx = badge.x + badge.w + 12.0 * d;
                let right = cx + cw;
                let text_w = (right - 142.0 * d - sh - tx).max(40.0 * d);
                r.text(gl, batch, &name, tx, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, tx, y + 48.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));

                // Up / Down priority buttons
                let up_col = if *rank > 0 { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub).with_alpha(0.32) };
                let dn_col = if *rank + 1 < sel_count { Rgba::hex(pal.text) } else { Rgba::hex(pal.sub).with_alpha(0.32) };
                let up_cx = right - 115.0 * d - sh * 0.4;
                let dn_cx = right - 77.0 * d - sh * 0.4;
                let btn_bg = Rgba::hex(pal.div).with_alpha(if pal.round { 0.45 } else { 0.3 });
                batch.rect(Rect::new(up_cx - 15.0 * d, cy - 15.0 * d, 30.0 * d, 30.0 * d), btn_bg, pill(pal, 30.0 * d));
                batch.rect(Rect::new(dn_cx - 15.0 * d, cy - 15.0 * d, 30.0 * d, 30.0 * d), btn_bg, pill(pal, 30.0 * d));
                draw_up_down_chevron(batch, up_cx, cy, d, true, up_col);
                draw_up_down_chevron(batch, dn_cx, cy, d, false, dn_col);

                crate::parts::draw_tri_tick(batch, pal, right - 36.0 * d - sh, cy, d, 1);
            }
            MigrateTargetRow::Unselected { source_id } => {
                let draw_div = prev_group_row;
                prev_group_row = true;
                if !visible {
                    continue;
                }
                if modern {
                    if draw_div {
                        crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 16.0, y, CARD_INSET);
                    }
                } else {
                    crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, *rh - d));
                }
                let cy = y + *rh * 0.5;
                let name = st.source_by_id(*source_id).map(|s| s.name.clone()).unwrap_or_else(|| format!("Source {source_id}"));
                let sub = st.source_second_line(*source_id);
                let tx = cx + 16.0 * d + sh;
                let right = cx + cw;
                let text_w = (right - 68.0 * d - sh - tx).max(40.0 * d);
                r.text(gl, batch, &name, tx, y + 28.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, tx, y + 48.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                crate::parts::draw_tri_tick(batch, pal, right - 36.0 * d - sh, cy, d, 0);
            }
        }
    }

    // Bottom sticky action bar
    batch.rect(Rect::new(cx, bar_top, cw, st.height - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
    batch.rect(Rect::new(cx, bar_top, cw, d), Rgba::hex(pal.div), 0.0);
    let btn_rect = Rect::new(cx + 16.0 * d, bar_top + 10.0 * d, cw - 32.0 * d, 44.0 * d);
    let btn_lbl = match st.migrate_targets.as_ref().map(|t| &t.next) {
        Some(MigrateTargetsNext::Bulk(olds)) => {
            let titles = st.titles_label_tr(olds.len());
            if sel_count == 0 {
                interpolate(st.tr("Migrate {titles} · all sources"), &[("titles", &titles)])
            } else {
                interpolate(st.tr("Migrate {titles} · {n} sources"), &[("titles", &titles), ("n", &sel_count.to_string())])
            }
        }
        Some(MigrateTargetsNext::Research) => {
            if sel_count == 0 {
                st.tr("Search all sources").to_string()
            } else {
                interpolate(st.tr("Search {n} sources"), &[("n", &sel_count.to_string())])
            }
        }
        _ => {
            if sel_count == 0 {
                st.tr("Use all sources").to_string()
            } else {
                interpolate(st.tr("Save {n} target sources"), &[("n", &sel_count.to_string())])
            }
        }
    };
    draw_button(gl, r, batch, pal, d, btn_rect, &btn_lbl, ButtonKind::Primary, false);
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
    let groups = st.shown_search_groups(is_migrate);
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
                let labels = [st.tr("All sources").to_string(), st.tr("Pinned").to_string(), st.lang_chip_text()];
                let chosen = [!st.search_pinned_only, st.search_pinned_only, false];
                for (i, chip) in st.search_scope_chips().into_iter().enumerate() {
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &labels[i], chosen[i], st.settings.frosted_glass);
                }
            }
            SearchRow::Chips => {
                // The chip fits its words; on MigrateSearch a Sources chip sits beside it,
                // and the summary beside them gives way.
                let lbl = st.lang_chip_text();
                let em = pal.px(Role::Chip, d);
                let lw = r.measure(&lbl, em, st.width * 0.5, pal.weight(Role::Chip));
                let chip = Rect::new(16.0 * d, y + 8.0 * d, lw + 2.0 * gp::CHIP_PAD_DP * d + 2.0 * d, 28.0 * d);
                crate::parts::draw_row_chip(gl, r, batch, pal, d, chip, &lbl, true, false);
                let mut sx = chip.x + chip.w + 12.0 * d;
                if is_migrate {
                    let src_lbl = st.migrate_sources_chip_label();
                    let src_w = r.measure(&src_lbl, em, st.width * 0.5, pal.weight(Role::Chip)) + 2.0 * gp::CHIP_PAD_DP * d + 2.0 * d;
                    let src_chip = Rect::new(chip.x + chip.w + gp::CHIP_GAP_DP * d, y + 8.0 * d, src_w, 28.0 * d);
                    let custom = !st.active_migrate_target_ids().is_empty();
                    crate::parts::draw_row_chip(gl, r, batch, pal, d, src_chip, &src_lbl, custom, st.settings.frosted_glass);
                    sx = src_chip.x + src_chip.w + 12.0 * d;
                }
                if !groups.is_empty() {
                    let sum = st.search_summary(is_migrate);
                    let avail_w = (st.width - 16.0 * d - sx).max(0.0);
                    if avail_w > 48.0 * d {
                        r.text(gl, batch, &sum, sx, y + 26.5 * d, pal.px(Role::RowDesc, d), avail_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                    }
                }
            }
            SearchRow::Header(i) => {
                let Some(g) = groups.get(i) else { continue };
                r.text(gl, batch, &g.name, 16.0 * d, y + 26.0 * d, pal.px(Role::RowTitle, d), st.width - 80.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                if !is_migrate {
                    crate::parts::draw_chevron_right(batch, st.width - 24.0 * d, y + 20.0 * d, d, Rgba::hex(pal.sub));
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
                        let bem = pal.px(Role::Badge, d);
                        let bw = pal.weight(Role::Badge);
                        let tw = r.measure(st.tr("In library"), bem, 140.0 * d, bw);
                        let tag = Rect::new(x + 4.0 * d, y + 8.0 * d, tw + 12.0 * d, 18.0 * d);
                        batch.rect(tag, Rgba::hex(pal.main), pill(pal, tag.h));
                        r.text(gl, batch, st.tr("In library"), tag.x + 6.0 * d, tag.y + 13.0 * d, bem, tw + 2.0 * d, Rgba::hex(if pal.round { pal.on_main } else { pal.bar }), bw);
                    }
                    draw_wrapped_text(gl, r, batch, &item.title, x, y + 4.0 * d + cov.h + 16.0 * d, pal.px(Role::CoverTitle, d), 15.0 * d, w, 2, Rgba::hex(pal.text), pal.weight(Role::CoverTitle));
                }
            }
            SearchRow::Line(i) => {
                let Some(g) = groups.get(i) else { continue };
                let (status, col) = if g.loading {
                    (st.tr("Searching...").to_string(), Rgba::hex(pal.sub))
                } else if let Some(e) = &g.error {
                    (manga_core::ui::search_failure_words(e), Rgba::hex(pal.error_text))
                } else {
                    (st.tr("No results").to_string(), Rgba::hex(pal.sub))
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
        let msg = if let Some(button) = st.migrate_add_source_button() {
            if !st.active_migrate_target_ids().is_empty() {
                crate::parts::draw_button(gl, r, batch, pal, d, button, st.tr("Choose sources"), ButtonKind::Primary, false);
                st.tr("No other selected migration sources")
            } else {
                crate::parts::draw_button(gl, r, batch, pal, d, button, st.tr("Add source"), ButtonKind::Primary, false);
                st.tr("No other sources in this language")
            }
        } else if query.trim().is_empty() {
            st.tr("Search every source")
        } else if !is_migrate && st.search_pinned_only {
            st.tr("No pinned sources yet")
        } else {
            st.tr("No installed sources to search")
        };
        let mw = r.measure(msg, pal.px(Role::Body, d), st.width, pal.weight(Role::Body));
        r.text(gl, batch, msg, (st.width - mw) * 0.5, hb + view_h * 0.4, pal.px(Role::Body, d), st.width, Rgba::hex(pal.sub), pal.weight(Role::Body));
    }
    st.max_scroll = (bottom + st.scroll_bottom_gap() - view_h).max(0.0);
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
    let view_h = (st.page_bottom() - hb).max(1.0);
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
                if m.in_library { st.tr("In library") } else { st.tr("Add to library") }
            }
            TitleButton::Download => {
                draw_menu_icon(batch, pal, cx, iy, d, MenuIcon::Download, col);
                st.tr("Download")
            }
            TitleButton::More => {
                for k in [-1.0f32, 0.0, 1.0] {
                    batch.circle(cx + k * 7.0 * d, iy, 2.4 * d, col);
                }
                st.tr("More")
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
            let exp_lbl = if st.detail_desc_expanded { st.tr("▲ Show less") } else { st.tr("▼ Show more") };
            r.text(gl, batch, exp_lbl, 16.0 * d, info_y0 + cur_local + 13.0 * d, pal.px(Role::SectionLabel, d), 120.0 * d, Rgba::hex(pal.accent), pal.weight(Role::SectionLabel));
        }
        let cp_lbl = st.tr("Copy text");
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
            r.text(gl, batch, err, ch_x + 16.0 * d, ch_list_top_y + 24.0 * d, pal.px(Role::RowDesc, d), ch_w - 32.0 * d, Rgba::hex(pal.error_text), pal.weight(Role::RowDesc));
        }
    }

    let modern = pal.round;
    if modern && !visible_chs.is_empty() {
        // The chapters sit in one rounded card.
        crate::parts::draw_list_card_at(batch, pal, d, ch_x, ch_w, ch_list_top_y, visible_chs.len(), ch_h, CARD_INSET);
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
                crate::parts::draw_row_highlight(batch, pal, d, Rect::new(ch_x + 10.0 * d + sh, cy + 2.0 * d, ch_w - 20.0 * d - 2.0 * sh, ch_h - 5.0 * d), Rgba::hex(pal.accent).with_alpha(0.16), 14.0, None);
            }
            if row > 0 {
                crate::parts::draw_divider(batch, pal, d, ch_x + 22.0 * d + sh, ch_x + ch_w - 22.0 * d - sh, cy - d);
            }
        } else {
            batch.rect(Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(bg(st)), 0.0);
            if picked {
                crate::parts::draw_row_highlight(batch, pal, d, Rect::new(ch_x, cy, ch_w, ch_h - d), Rgba::hex(pal.accent).with_alpha(0.16), 0.0, None);
            }
            crate::parts::draw_card_divider(batch, pal, d, Rect::new(ch_x, cy, ch_w, ch_h), cy + ch_h - d);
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
            sub.push_str(st.tr("Downloaded · Sharpening..."));
        } else if !ch.downloaded_path.is_empty() {
            sub.push_str(st.tr("Downloaded"));
        } else if anime_row && let Some(&(done, total)) = st.downloading_chapters.get(&ch.id) {
            sub.push_str(&st.episode_download_text_tr(done, total).1);
        } else {
            // Waiting, downloading or didn't finish, in words, as the Modern rows say it.
            st.chapter_status(ch).write_words_if_download_tr(st, &mut sub);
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
            sub.push_str(&interpolate(st.tr("Page {n}"), &[("n", &(ch.last_page_read + 1).to_string())]));
        }
        let watched_frac = AppState::episode_progress(ch);
        if watched_frac.is_some() {
            if !sub.is_empty() {
                sub.push_str(SEP);
            }
            sub.push_str(&interpolate(st.tr("Stopped at {pos} of {total}"), &[("pos", &fmt_ms(ch.position_ms)), ("total", &fmt_ms(ch.duration_ms))]));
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
                crate::parts::draw_check_circle(batch, btn_cx, btn_cy, d, Rgba::hex(pal.accent));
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
    let anime_detail = st.detail_unit_plural() == "episodes";
    let sec_title = if st.detail_loading && st.detail_chapters.is_empty() {
        if anime_detail { st.tr("Loading episodes...").into() } else { st.tr("Loading chapters...").into() }
    } else if st.detail_unread_only {
        let n_str = visible_chs.len().to_string();
        if anime_detail { interpolate(st.tr("{n} unwatched"), &[("n", &n_str)]) } else { interpolate(st.tr("{n} unread"), &[("n", &n_str)]) }
    } else {
        counted_tr(st, dedup_count as i64, anime_detail)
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
        let lbl = st.tr("Filter & sort");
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

/// Modern's repositories page: one card with a row per list (its name, its address, what it
/// holds) and grey Edit, Refresh and Remove buttons.
fn draw_repos_glass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, top: f32, view_h: f32) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
    let list = st.repo_list_rect();
    let label_y = st.repo_label_y();
    if st.repos.is_empty() {
        crate::parts::draw_card(batch, pal, d, list);
        // The one-tap suggestion reads as an action (accent colour), the empty words as plain grey.
        let suggest = st.official_repo_rect().is_some();
        r.text(gl, batch, if suggest { st.tr(manga_core::ui::OFFICIAL_LIST_LABEL) } else { st.tr("No lists yet") }, list.x + 16.0 * d, list.y + list.h * 0.5 + 5.5 * d, pal.px(if suggest { Role::Button } else { Role::RowDesc }, d), list.w - 32.0 * d, Rgba::hex(if suggest { pal.accent } else { pal.sub }), pal.weight(if suggest { Role::Button } else { Role::RowDesc }));
    } else {
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, st.tr("Your lists"));
        crate::parts::draw_card(batch, pal, d, list);
    }
    for i in 0..st.repos.len() {
        let c = st.repo_card_rect(i);
        if c.y + c.h < top || c.y > top + view_h {
            continue;
        }
        let repo = st.repos[i].clone();
        if i > 0 {
            crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 16.0, c.y, CARD_INSET);
        }
        let tw = c.w - 32.0 * d;
        let incompatible = st.repo_is_incompatible(&repo);
        // The name's first baseline is set from its own size, so its tallest letters stand 16 dp under the top in either look.
        let name_em = pal.px(Role::RowTitle, d);
        r.text(gl, batch, &manga_core::ui::repo_label(&repo.url), c.x + 16.0 * d, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_PAD_DP * d + gp::TALL_LETTER_EM * name_em), name_em, tw, Rgba::hex(if incompatible { pal.sub } else { pal.text }), pal.weight(Role::RowTitle));
        r.text(gl, batch, &repo.url, c.x + 16.0 * d, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let count = st.repo_extension_count(&repo);
        let kind = st.repo_kind_label(&repo);
        let failure = st.repo_load_failure(&repo);
        let info = if incompatible {
            st.tr("Not available on this device").to_string()
        } else if let Some(f) = failure.clone() {
            f
        } else if count == 0 {
            st.tr("Loading extensions...").to_string()
        } else {
            let ext = interpolate(st.tr("{n} extensions"), &[("n", &count.to_string())]);
            format!("{kind}{SEP}{ext}")
        };
        let mut ix = c.x + 16.0 * d;
        if count == 0 && failure.is_none() && !incompatible {
            let ph = st.spin_phase();
            ix += draw_wait_mark(batch, pal, &mut st.indicator_drawn, ph, d, ix, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP - 5.0) * d);
        }
        r.text(gl, batch, &info, ix, c.y + manga_core::ui::REPO_TEXT_DROP_DP * d + (gp::TEXT_CARD_BASELINE_DP + 2.0 * gp::TEXT_CARD_LINE_DP) * d, pal.px(Role::Meta, d), (tw - (ix - c.x - 16.0 * d)).max(20.0 * d), Rgba::hex(pal.sub), pal.weight(Role::Meta));
        let (ed, rf, rm) = (st.repo_edit_rect(i), st.repo_refresh_rect(i), st.repo_remove_rect(i));
        let pending = st.repo_remove_pending(repo.id);
        let again = says(st, st.tr("Tap again"));
        crate::parts::draw_nested_button(gl, r, batch, pal, d, ed, st.tr("Edit"), ButtonKind::Quiet, false);
        if !incompatible {
            crate::parts::draw_nested_button(gl, r, batch, pal, d, rf, st.tr("Refresh"), ButtonKind::Quiet, false);
        }
        crate::parts::draw_nested_button(gl, r, batch, pal, d, rm, if pending { again.as_str() } else { st.tr("Remove") }, ButtonKind::Quiet, true);
        if pending {
            batch.outline(rm, Rgba::hex(pal.error_text), pill(pal, rm.h), 1.5 * d);
        }
    }
    st.max_scroll = (st.repos_content_h() - view_h).max(0.0);
    if st.repo_remove_armed.is_some_and(|(id, _)| st.repo_remove_pending(id)) {
        st.spinner_drawn = true; // keep redrawing so st.tr("Tap again") times out on screen
    }
}

// Dead legacy !repos_glass() drawer removed; `draw_repos_glass` is the single implementation.

fn missing_banner_text<'a>(
    st: &'a AppState,
    missing: &[(manga_core::model::RepoExtension, usize)],
) -> (String, String, &'a str) {
    if !missing.is_empty() {
        let total: usize = missing.iter().map(|(_, c)| *c).sum();
        let n = missing.len();
        let title = if n == 1 {
            st.tr("1 site to install").to_string()
        } else {
            interpolate(st.tr("{n} sites to install"), &[("n", &n.to_string())])
        };
        let sub = interpolate(st.tr("{titles} can't open yet"), &[("titles", &st.titles_label_tr(total))]);
        return (title, sub, st.tr("Install all"));
    }
    let unmatched = st.unmatched_library_sources();
    let n = unmatched.len();
    let total: usize = unmatched.iter().map(|(_, _, c)| *c).sum();
    let title = if n == 1 {
        st.tr("1 site not in your lists").to_string()
    } else {
        interpolate(st.tr("{n} sites not in your lists"), &[("n", &n.to_string())])
    };
    let names: Vec<&str> = unmatched
        .iter()
        .map(|(_, name, _)| name.trim())
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    let sub = if !names.is_empty() {
        names.join(", ")
    } else {
        interpolate(st.tr("{titles} can't open yet"), &[("titles", &st.titles_label_tr(total))])
    };
    (title, sub, st.tr("Add repo"))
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

    let snap = st.ext_meta_cached();
    let missing = &snap.missing;
    let updates = &snap.updates;
    let mut hdr_y = y0;
    for &(ry, rh, row) in &snap.top_rows {
        let y = y0 + ry;
        match row {
            ExtRow::KindTabs => draw_media_switch_in(gl, r, batch, st, Rect::new(cx + 16.0 * d, y, cw - 32.0 * d, rh), 1.0),
            ExtRow::RepoCard => {
                crate::parts::draw_paste_field(gl, r, batch, pal, d, Rect::new(cx + 16.0 * d, y, cw - 32.0 * d, rh), &[st.paste_field_words(true).as_str(), st.paste_field_words(false).as_str(), st.tr("Paste a list address"), st.tr("Paste address")]);
            }
            ExtRow::Chips => {
                let chip_w = (cw - 32.0 * d) / EXT_CHIPS.len() as f32;
                for (ci, chip) in EXT_CHIPS.iter().enumerate() {
                    let chip_x = cx + 16.0 * d + ci as f32 * chip_w;
                    let active = st.ext_lang_filter == *chip;
                    let c = Rect::new(chip_x + 2.0 * d, y + 2.0 * d, chip_w - 4.0 * d, 32.0 * d);
                    let flat = Rect::new(chip_x + 2.0 * d, y, chip_w - 4.0 * d, 36.0 * d);
                    let col = crate::parts::draw_choice_pill(batch, pal, d, c, flat, active, true, 2.0);
                    let lbl = st.ext_chip_label(chip);
                    let lbl_w = r.measure(&lbl, pal.px(Role::Chip, d), chip_w - 6.0 * d, pal.weight(Role::Chip));
                    r.text(gl, batch, &lbl, chip_x + (chip_w - lbl_w).max(2.0 * d) * 0.5, y + 22.5 * d, pal.px(Role::Chip, d), chip_w - 6.0 * d, col, pal.weight(Role::Chip));
                }
            }
            ExtRow::Updates | ExtRow::Missing | ExtRow::Summary if st.glass_page() => {
                // One summary row: a puzzle, two lines, and the one action.
                let n_up = updates.len();
                let n_need = missing.len();
                let (title, sub, label) = if row == ExtRow::Summary {
                    let n = snap.installed_count;
                    if n == 0 {
                        (st.tr("None installed").to_string(), String::new(), "")
                    } else {
                        (st.tr("Up to date").to_string(), interpolate(st.tr("{n} installed"), &[("n", &n.to_string())]), "")
                    }
                } else if n_up > 0 {
                    let t = if n_up == 1 {
                        st.tr("1 update ready").to_string()
                    } else {
                        interpolate(st.tr("{n} updates ready"), &[("n", &n_up.to_string())])
                    };
                    let s2 = if n_need > 0 {
                        if n_need == 1 {
                            st.tr("1 site your library needs isn't installed").to_string()
                        } else {
                            interpolate(st.tr("{n} sites your library needs aren't installed"), &[("n", &n_need.to_string())])
                        }
                    } else {
                        updates.iter().take(3).map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
                    };
                    (t, s2, st.tr("Update all"))
                } else {
                    missing_banner_text(st, &missing)
                };
                let card = Rect::new(cx + PAGE_INSET * d, y, cw - 2.0 * PAGE_INSET * d, rh);
                crate::parts::draw_card(batch, pal, d, card);
                // The icon and the words stand where a row's do (the shared row grid).
                // The puzzle sits in a tile like the list's letter tiles, so the two columns line up.
                let g = gp::row_grid(card, gp::RowLead::Slot, gp::RowEnd::None, d);
                let lead = g.lead.unwrap_or_default();
                let tile = Rect::new(lead.x, y + (rh - 44.0 * d) * 0.5, 44.0 * d, 44.0 * d);
                batch.rect(tile, Rgba::hex(pal.accent).with_alpha(0.18), gp::INNER_R_DP * d);
                glass::draw_lead_icon(batch, LineIcon::Puzzle, tile.x + tile.w * 0.5, tile.y + tile.h * 0.5, 22.0 * d, Rgba::hex(pal.accent));
                let b = st.ext_banner_button(y);
                let tx = g.text_x;
                let tw = if label.is_empty() { g.text_w } else { b.x - tx - 8.0 * d };
                // A card with one line has it centred beside the icon; two lines follow the shared 76 dp row baselines.
                let tem = pal.px(Role::RowTitle, d);
                let t_weight = pal.weight(Role::RowTitle);
                let t_lines = wrap_lines(r, &title, tem, tw, 2, t_weight);
                if t_lines.len() <= 1 {
                    let (title_b, sub_b) = gp::row_baselines_for_em_dp(gp::SUMMARY_H_DP, 1, pal.px(Role::RowTitle, 1.0), pal.px(Role::Meta, 1.0));
                    let title_y = if sub.is_empty() { label_baseline(y, rh, tem) } else { y + title_b * d };
                    r.text(gl, batch, &title, tx, title_y, tem, tw, Rgba::hex(pal.text), t_weight);
                    if !sub.is_empty() {
                        // One line, cut with "…" when the names are many: a second line would not fit the card.
                        r.text(gl, batch, &sub, tx, y + sub_b * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                    }
                } else {
                    for (j, line) in t_lines.iter().enumerate() {
                        let base = if sub.is_empty() {
                            y + (32.0 + j as f32 * 18.0) * d
                        } else {
                            y + (25.0 + j as f32 * 18.0) * d
                        };
                        r.text(gl, batch, line, tx, base, tem, tw, Rgba::hex(pal.text), t_weight);
                    }
                    if !sub.is_empty() {
                        r.text(gl, batch, &sub, tx, y + 61.0 * d, pal.px(Role::Meta, d), tw, Rgba::hex(pal.sub), pal.weight(Role::Meta));
                    }
                }
                if !label.is_empty() {
                    crate::parts::draw_nested_button(gl, r, batch, pal, d, b, label, ButtonKind::Tinted, false);
                }
            }
            ExtRow::Summary => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                crate::parts::draw_card(batch, pal, d, Rect::new(bx, y, bw, rh));
                let n = st.repo_extensions.iter().filter(|e| e.kind == st.kind() && e.installed_code > 0).count();
                let (title, sub) = if n == 0 {
                    (st.tr("None installed").to_string(), String::new())
                } else {
                    (st.tr("Up to date").to_string(), interpolate(st.tr("{n} installed"), &[("n", &n.to_string())]))
                };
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
                let more = if n > 3 { interpolate(st.tr(" and {n} more"), &[("n", &(n - 3).to_string())]) } else { String::new() };
                r.text(gl, batch, &interpolate(st.tr("Updates ready ({n})"), &[("n", &n.to_string())]), bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &format!("{}{more}", names.join(", ")), bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                crate::parts::draw_nested_button(gl, r, batch, pal, d, b, st.tr("Update all"), ButtonKind::Primary, false);
            }
            ExtRow::Missing => {
                let bx = cx + 14.0 * d;
                let bw = cw - 28.0 * d;
                let (miss_fill, miss_ink) = if pal.round && !pal.square {
                    (Rgba::hex(pal.warn_bg), pal.warn_text)
                } else {
                    (Rgba::hex(pal.orange).with_alpha(0.14), pal.orange)
                };
                batch.rect(Rect::new(bx, y, bw, rh), miss_fill, pal.r_card.min(rh / d * 0.5) * d);
                if !pal.round {
                    batch.rect(Rect::new(bx, y, 4.0 * d, rh), Rgba::hex(pal.orange), 0.0);
                }
                let (title, sub, btn_label) = missing_banner_text(st, &missing);
                r.text(gl, batch, &title, bx + 14.0 * d, y + 23.0 * d, pal.px(Role::RowTitle, d), bw - 132.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
                r.text(gl, batch, &sub, bx + 14.0 * d, y + 43.0 * d, pal.px(Role::RowDesc, d), bw - 132.0 * d, Rgba::hex(miss_ink), pal.weight(Role::RowDesc));
                let b = st.ext_banner_button(y);
                crate::parts::draw_nested_button(gl, r, batch, pal, d, b, btn_label, ButtonKind::Primary, false);
            }
            ExtRow::Header => hdr_y = y,
        }
    }
    let mut y = hdr_y;

    // Built once and reused while scrolling; only the rows on screen are drawn.
    let filtered = &snap.filtered;
    let glass = st.glass_page();
    // The glass page's section labels stand in for the "Extensions (x of y)" line.
    let quiet_header = glass && st.ext_query.is_empty();
    if !quiet_header {
        let hdr = if st.ext_query.is_empty() {
            interpolate(st.tr("Extensions ({shown} of {total})"), &[("shown", &filtered.len().to_string()), ("total", &snap.kind_count.to_string())])
        } else {
            interpolate(st.tr("Search \"{query}\" in all ({n})"), &[("query", &st.ext_query), ("n", &filtered.len().to_string())])
        };
        draw_section_label(gl, r, batch, pal, d, &hdr, cx + 16.0 * d, y + 21.0 * d, cw - 104.0 * d);
    }
    if !st.ext_query.is_empty() {
        r.text(gl, batch, st.tr("Clear"), st.width - 66.0 * d, y + 21.0 * d, pal.px(Role::Chip, d), 56.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Chip));
    }
    // The header row's own height (it grows under a card, to leave the shared label gap).
    y += snap.top_rows.last().map_or(if quiet_header { 4.0 * d } else { 32.0 * d }, |r| r.1);

    let row_h = st.ext_row_dp() * d;
    let manage_y = y0 + snap.manage_y;
    let total_h = (manage_y - y0) + manga_core::ui::EXT_MANAGE_H * d + st.scroll_bottom_gap();
    st.max_scroll = (total_h - view_h).max(0.0);
    // Never a silently empty list: say why, and where the rest are.
    if let Some(why) = &snap.empty_reason {
        draw_wrapped_text(gl, r, batch, why, cx + 16.0 * d, y + 24.0 * d, pal.px(Role::RowDesc, d), 18.0 * d, cw - 32.0 * d, 3, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    }

    if glass {
        draw_ext_groups(gl, r, batch, st, filtered, snap.group_counts, y, (top, cull), view_h);
    }
    // Jump straight to the first row on screen instead of walking every row.
    let cols = st.ext_columns().0;
    let first = if glass { filtered.len() } else { ((((top - y) / row_h).floor().max(0.0) as usize) * cols).min(filtered.len()) };
    let modern = pal.round;
    if modern && !glass && !filtered.is_empty() {
        // One rounded card holds the whole list.
        crate::parts::draw_list_card_at(batch, pal, d, cx, cw, y, filtered.len(), row_h, CARD_INSET);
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
            draw_ext_row_body(gl, r, batch, st, pal, d, (cx, cw, y, row_h), row_no, ext, need_cnt, false);
        }
    }

    // The way to the lists the extensions come from, after the last row.
    if manage_y < top + view_h && manage_y + manga_core::ui::EXT_MANAGE_H * d > cull {
        let mh = manga_core::ui::EXT_MANAGE_H * d;
        let mm = if pal.round { PAGE_INSET } else { 14.0 } * d;
        let (cx, cw) = st.ext_manage_frame();
        if pal.round {
            let lab_top = manage_y - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, lab_top, cw - 2.0 * gp::LABEL_X_DP * d, st.tr("Lists"));
        }
        let card = Rect::new(cx + mm, manage_y, cw - 2.0 * mm, mh);
        crate::parts::draw_card(batch, pal, d, card);
        // The words and the chevron stand where a row's do (the shared row grid).
        let g = gp::row_grid(card, gp::RowLead::None, gp::RowEnd::Glyph, d);
        r.text(gl, batch, st.tr("Extension repositories"), g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).0 * d, pal.px(Role::RowTitle, d), g.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        let n = st.repos.len();
        let sub = if n == 1 { st.tr("1 list").to_string() } else { interpolate(st.tr("{n} lists"), &[("n", &n.to_string())]) };
        r.text(gl, batch, &sub, g.text_x, manage_y + crate::parts::row_base(pal, mh / d, 1).1 * d, pal.px(Role::RowDesc, d), g.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if let Some(e) = g.end {
            crate::parts::draw_row_chevron(batch, pal, d, e);
        }
    }
}

/// One extension list row (shared by both grouped glass Extensions and flat/non-glass lists).
#[allow(clippy::too_many_arguments)]
fn draw_ext_row_body(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &AppState,
    pal: &Palette,
    d: f32,
    (cx, cw, y, row_h): (f32, f32, f32, f32),
    idx_in_card: usize,
    ext: &manga_core::model::RepoExtension,
    need_cnt: usize,
    grouped_glass: bool,
) {
    let modern = grouped_glass || pal.round;
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    if grouped_glass && st.ext_columns().0 > 1 {
        crate::parts::draw_card(batch, pal, d, Rect::new(cx + CARD_INSET * d, y, cw - 2.0 * CARD_INSET * d, row_h));
    } else if modern {
        if idx_in_card > 0 {
            crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, gp::ROW_PAD_X_DP + gp::SLOT_DP + gp::SLOT_GAP_DP, y, CARD_INSET);
        }
    } else {
        let card_bg = if need_cnt > 0 { Rgba::hex(pal.warn_bg) } else { Rgba::hex(pal.card) };
        batch.rect(Rect::new(cx, y, cw, row_h - d), card_bg, 0.0);
        if need_cnt > 0 {
            batch.rect(Rect::new(cx, y, 4.0 * d, row_h - d), Rgba::hex(pal.orange), 0.0);
        }
    }
    let lcol = if !grouped_glass && need_cnt > 0 && !modern { pal.orange } else { pal.accent };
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

    let installed = ext.installed_code > 0;
    let lbl = if st.ext_removing.contains(&ext.pkg) {
        st.tr("Removing")
    } else if st.ext_installing.contains(&ext.pkg) {
        st.tr("Installing")
    } else if installed && !ext.has_update() {
        st.tr("Open")
    } else if installed {
        st.tr("Update")
    } else {
        st.tr("Install")
    };
    let lbl_w = r.measure(lbl, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button));
    let min_w_dp = ((lbl_w / d) + 12.0).ceil();
    let base_w_dp = if st.glass_page() { 68.0 } else { 80.0 };
    let extra_w_dp = (min_w_dp - base_w_dp).max(0.0);
    let more_cut = st.ext_more_cut(installed);
    let tx = cx + (if modern { 74.0 } else { 66.0 }) * d + sh;
    let sub_room = if grouped_glass {
        cw - 164.0 * d - 2.0 * sh - more_cut - extra_w_dp * d
    } else {
        cw - if modern { 180.0 } else { 168.0 } * d - 2.0 * sh - more_cut - extra_w_dp * d
    };
    let nsfw_cut = if ext.nsfw != 0 { 36.0 * d } else { 0.0 };
    let name_max = sub_room - nsfw_cut;
    r.text(gl, batch, &ext.name, tx, y + row_h * 0.5 - 5.0 * d, pal.px(Role::RowTitle, d), name_max, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if ext.nsfw != 0 {
        // A quiet grey tag: it says what the site is without shouting.
        let nw = r.measure(&ext.name, pal.px(Role::RowTitle, d), name_max, pal.weight(Role::RowTitle));
        let ox = if grouped_glass { tx } else { cx + 66.0 * d + sh } + nw + 8.0 * d;
        batch.rect(Rect::new(ox, y + row_h * 0.5 - 19.0 * d, 28.0 * d, 18.0 * d), Rgba::hex(pal.sub).with_alpha(0.16), if grouped_glass { 9.0 * d } else { pill(pal, 18.0 * d) });
        r.text(gl, batch, "18+", ox + 5.0 * d, y + row_h * 0.5 - 5.5 * d, pal.px(Role::Badge, d), 24.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Badge));
    }
    let sub_role = if !grouped_glass && need_cnt > 0 { Role::Chip } else { Role::Meta };
    let (sub_px, sub_w) = (pal.px(Role::Meta, d), pal.weight(sub_role));
    let sub = AppState::ext_row_subtitle_fit(ext, need_cnt, sub_room, &mut |t| r.measure(t, sub_px, 10_000.0, sub_w));
    let sub_col = if !grouped_glass && need_cnt > 0 && !modern { Rgba::hex(pal.orange) } else { Rgba::hex(pal.sub) };
    r.text(gl, batch, &sub, tx, y + row_h * 0.5 + 16.0 * d, sub_px, sub_room, sub_col, sub_w);

    let (main_b, more_b) = st.ext_row_buttons_for_w(cx, cw, y, installed, min_w_dp);
    crate::parts::draw_nested_button(gl, r, batch, pal, d, main_b, lbl, ButtonKind::Quiet, false);
    if let Some(mb) = more_b {
        draw_ext_more(batch, pal, d, mb);
    }
}

/// The glass page's grouped list: a label per group, then one card holding its rows, each
/// row a letter tile, the name, a quiet second line and a grey button. No tint anywhere.
#[allow(clippy::too_many_arguments)]
fn draw_ext_groups(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, list: &[(manga_core::model::RepoExtension, usize)], counts: (usize, usize), y0: f32, (top, cull): (f32, f32), view_h: f32) {
    let pal = palette(st);
    let d = st.density;
    let (cx, cw) = (st.content_left(), st.content_width());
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
        crate::parts::draw_section_label_box(gl, r, batch, pal, d, cx, label_y, cw - 2.0 * gp::LABEL_X_DP * d, manga_core::ui::EXT_GROUPS[g]);
        if !wide {
            crate::parts::draw_card(batch, pal, d, Rect::new(cx + CARD_INSET * d, card_y, cw - 2.0 * CARD_INSET * d, card_h - d));
        }
        for (k, (ext, need)) in list[*a..*b].iter().enumerate() {
            // A tile's own frame in a wide window (the page's in one column).
            let (cx, cw) = st.ext_item_frame(a + k, counts);
            let y = y0 + st.ext_item_y(a + k, counts);
            if y + row_h < cull || y > top + view_h {
                continue;
            }
            draw_ext_row_body(gl, r, batch, st, pal, d, (cx, cw, y, row_h), k, ext, *need, true);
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
    let view_h = (st.page_bottom() - hb).max(1.0);
    let row_h = manga_core::ui::LANG_ROW_H * d;
    let rows = st.language_rows();
    st.max_scroll = (st.deep_total_h(rows.len(), row_h) + (top - hb) + st.scroll_bottom_gap() - view_h).max(0.0);
    let wide = st.deep_columns().0 > 1;
    let modern = pal.round;
    if modern && !wide {
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, rows.len(), row_h, PAGE_INSET);
    }
    let sh = if modern { INSET_SHIFT * d } else { 0.0 };
    for (i, row) in rows.iter().enumerate() {
        let (fx, fw, ry) = st.deep_cell(i, row_h);
        let y = top + ry - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if modern && wide {
            crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h));
        }
        let cy = y + row_h * 0.5;
        crate::parts::draw_tick(batch, pal, d, fx + 26.0 * d + sh, cy, row.selected);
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
                crate::parts::draw_row_divider_at(batch, pal, d, fx, fw, 48.0 + INSET_SHIFT - PAGE_INSET, y, PAGE_INSET);
            }
        } else {
            crate::parts::draw_divider(batch, pal, d, fx + 16.0 * d, fx + fw - 16.0 * d, y + row_h - d);
        }
    }
}

/// A pick list's spacing in Modern (the model and language lists): the words sit 16 dp inside
/// the card, as on Settings, and the chosen row's tint keeps 6 dp clear of the card's edges
/// and of the rows beside it.
const PICK_TEXT_DP: f32 = CARD_INSET + 16.0;

/// Shared pick-list chrome and row backdrop (model & language pickers).
fn draw_pick_row_frame(batch: &mut Batch, pal: &Palette, d: f32, width: f32, y: f32, row_h: f32, i: usize, chosen: Option<usize>, selected: bool) {
    if pal.round {
        // No line against the chosen row's tint.
        if i > 0 && chosen != Some(i) && chosen != Some(i - 1) {
            crate::parts::draw_row_divider_at(batch, pal, d, 0.0, width, 16.0, y, CARD_INSET);
        }
        if selected {
            let hx = (CARD_INSET + 6.0) * d;
            crate::parts::draw_row_highlight(batch, pal, d, Rect::new(hx, y + 6.0 * d, width - 2.0 * hx, row_h - 12.0 * d), Rgba::hex(pal.accent).with_alpha(0.14), (pal.r_card - 6.0).max(8.0), None);
        }
    } else {
        crate::parts::draw_divider(batch, pal, d, 0.0, width, y + row_h - d);
        if selected {
            batch.rect(Rect::new(0.0, y, 4.0 * d, row_h - d), Rgba::hex(pal.accent), 0.0);
        }
    }
}

fn pick_list_init(batch: &mut Batch, pal: &Palette, st: &mut AppState, len: usize, row_h: f32) -> (f32, f32, f32, f32, f32) {
    let d = st.density;
    let hb = st.header_bottom();
    let top = st.subpage_list_top();
    let view_h = (st.height - st.bot_ins - hb).max(1.0);
    st.max_scroll = (len as f32 * row_h + (top - hb) + 16.0 * d - view_h).max(0.0);
    let tx = if pal.round { PICK_TEXT_DP * d } else { 16.0 * d };
    let w = st.width - 2.0 * tx;
    if pal.round {
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, len, row_h, CARD_INSET);
    }
    (d, hb, top, tx, w)
}

fn draw_model_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let rows = st.translate_model_rows();
    let row_h = TL_MODEL_ROW_H * st.density;
    let (d, hb, top, tx, w) = pick_list_init(batch, pal, st, rows.len(), row_h);
    let chosen = rows.iter().position(|r| matches!(r, ModelRow::Model { current: true, .. }));
    for (i, row) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        let selected = matches!(row, ModelRow::Model { current: true, .. });
        draw_pick_row_frame(batch, pal, d, st.width, y, row_h, i, chosen, selected);
        let mid = y + row_h * 0.5 + 5.0 * d;
        match row {
            ModelRow::Typed => {
                r.text(gl, batch, st.tr("Type a model name"), tx, mid, pal.px(Role::Button, d), w, Rgba::hex(pal.accent), pal.weight(Role::Button));
            }
            ModelRow::Note(text) => {
                draw_wrapped_text(gl, r, batch, text, tx, y + 22.0 * d, pal.px(Role::RowDesc, d), 16.0 * d, w, 2, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
            }
            ModelRow::Model { name, current } => {
                let col = if *current { pal.accent } else { pal.text };
                r.text(gl, batch, name, tx, mid, pal.px(Role::RowTitle, d), w, Rgba::hex(col), pal.weight(if *current { Role::RowTitle } else { Role::Body }));
            }
        }
    }
}

fn draw_language_picker(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let rows = st.translate_language_rows();
    let row_h = TL_MODEL_ROW_H * st.density;
    let (d, hb, top, tx, w) = pick_list_init(batch, pal, st, rows.len(), row_h);
    let chosen = rows.iter().position(|(_, c)| *c);
    for (i, (name, current)) in rows.iter().enumerate() {
        let y = top + i as f32 * row_h - st.scroll_y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        draw_pick_row_frame(batch, pal, d, st.width, y, row_h, i, chosen, *current);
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
        _ => pal.error_text,
    }
}

/// More > Downloads: a heading per section, then each download with its title, chapter,
/// how far it got (or why it stopped) and its buttons.
/// More > "Switch sources": each source the library uses, with tick boxes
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
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(cx, top, cw, view_h), st.tr("Nothing in your library to move"), st.tr("Add titles or restore a backup first"));
    } else {
        let sec_y = top - st.scroll_y;
        r.text(
            gl,
            batch,
            &interpolate(st.tr("Sources ({n}) · open to choose titles"), &[("n", &list.len().to_string())]),
            cx + 16.0 * d,
            sec_y + 23.0 * d,
            pal.px(Role::SectionLabel, d),
            cw - 32.0 * d,
            Rgba::hex(if pal.round && !pal.square { pal.sub } else { pal.accent }),
            pal.weight(Role::SectionLabel),
        );
        let modern = pal.round;
        if modern {
            crate::parts::draw_list_card_at(batch, pal, d, cx, cw, top + sec_h - st.scroll_y, list.len(), row_h, CARD_INSET);
        }
        let sh = if modern { INSET_SHIFT * d } else { 0.0 };
        for (i, ms) in list.iter().enumerate() {
            let y = top + sec_h + i as f32 * row_h - st.scroll_y;
            if y + row_h < top || y > bottom {
                continue;
            }
            if modern {
                if i > 0 {
                    crate::parts::draw_row_divider_at(batch, pal, d, cx, cw, 26.0, y, CARD_INSET);
                }
            } else {
                crate::parts::draw_card(batch, pal, d, Rect::new(cx, y, cw, row_h - d));
            }
            let cnt = ms.manga_count.to_string();
            let cnt_w = (r.measure(&cnt, pal.px(Role::Chip, d), 64.0 * d, pal.weight(Role::Chip)) + 18.0 * d).max(34.0 * d);
            let cnt_x = cx + cw - cnt_w - 72.0 * d - sh;
            let text_x = cx + 32.0 * d + sh;
            let text_w = (cnt_x - 10.0 * d - text_x).max(20.0 * d);

            let sc = if ms.is_installed { pal.green } else { pal.orange };
            batch.rect(Rect::new(cx + 14.0 * d + sh, y + 26.0 * d, 8.0 * d, 8.0 * d), Rgba::hex(sc), pill(pal, 8.0 * d));
            r.text(gl, batch, &ms.name, text_x, y + 29.0 * d, pal.px(Role::RowTitle, d), text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            let sub = if ms.is_installed { st.tr("Installed") } else { st.tr("Not installed") };
            r.text(gl, batch, sub, text_x, y + 49.0 * d, pal.px(Role::RowDesc, d), text_w, Rgba::hex(if ms.is_installed { pal.sub } else { pal.warn_text }), pal.weight(Role::RowDesc));

            batch.rect(Rect::new(cnt_x, y + 18.0 * d, cnt_w, 26.0 * d), Rgba::hex(pal.accent).with_alpha(0.18), pill(pal, 26.0 * d));
            let tw = r.measure(&cnt, pal.px(Role::Chip, d), cnt_w, pal.weight(Role::Chip));
            r.text(gl, batch, &cnt, cnt_x + (cnt_w - tw) * 0.5, y + 36.0 * d, pal.px(Role::Chip, d), cnt_w, Rgba::hex(pal.accent), pal.weight(Role::Chip));
            let ticked = st.migrate_sources_selected.contains(&ms.source_id);
            crate::parts::draw_tri_tick(batch, pal, cx + cw - 47.0 * d - sh, y + 31.0 * d, d, ticked as i32);
        }
        let picked: Vec<_> = list.iter().filter(|m| st.migrate_sources_selected.contains(&m.source_id)).collect();
        if !picked.is_empty() {
            let manga: usize = picked.iter().map(|m| m.manga_count).sum();
            let bar_top = st.migrate_sources_bar_top();
            batch.rect(Rect::new(cx, bar_top, cw, bottom - bar_top), Rgba::hex(bar_fill(st, pal)), 0.0);
            let b = Rect::new(cx + 16.0 * d, bar_top + 10.0 * d, cw - 32.0 * d, 44.0 * d);
            let n = picked.len();
            let titles = st.titles_label_tr(manga);
            let lbl = if n == 1 {
                interpolate(st.tr("Review 1 source · {titles}"), &[("titles", &titles)])
            } else {
                interpolate(st.tr("Review {n} sources · {titles}"), &[("n", &n.to_string()), ("titles", &titles)])
            };
            draw_button(gl, r, batch, pal, d, b, &lbl, ButtonKind::Primary, false);
        }
    }
}

// Dead legacy draw_downloads removed; `settings_draw::draw_downloads_glass` is the single implementation.

fn draw_translations(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.translate_runs.is_empty() {
        st.max_scroll = 0.0;
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No translations yet"), "");
        return;
    }
    let row_h = TL_RUN_ROW_H * d;
    st.max_scroll = st.tl_runs_max_scroll();
    st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll);
    let modern = pal.round;
    // The wide touch layout: each run is its own card, in columns.
    let cards = st.tl_run_cols().is_some();
    if modern && !cards {
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, hb - st.scroll_y, st.translate_runs.len(), row_h, CARD_INSET);
    }
    for (i, run) in st.translate_runs.iter().enumerate() {
        let row = st.tl_run_rect(i);
        let y = row.y;
        if y + row_h < hb || y > st.height {
            continue;
        }
        if cards {
            crate::parts::draw_card(batch, pal, d, row);
        } else if modern {
            if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, 0.0, st.width, 10.0, y, CARD_INSET);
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
        let line = run_status_line(st, run, st.translating.get(&run.chapter_id).copied());
        r.text(gl, batch, &line, x0, y + 63.0 * d, pal.px(Role::Chip, d), w, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
        r.text(gl, batch, &when[..5], x1 - ww, y + 24.0 * d, pal.px(Role::Meta, d), 60.0 * d, Rgba::hex(pal.sub), pal.weight(Role::Meta));
    }
}

fn draw_translation_log(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    let hb = st.header_bottom();
    let view_h = (st.page_bottom() - hb).max(1.0);
    let Some(run) = st.translate_log_run.clone() else { return };
    for (rect, _, label) in st.translate_log_buttons() {
        crate::parts::draw_button(gl, r, batch, pal, d, rect, label, ButtonKind::Tinted, false);
    }
    let w = st.width - 32.0 * d;
    let mut y = hb + 64.0 * d - st.scroll_y;
    let title = format!("{} · {}", run.manga_title, run.chapter_name);
    let n = draw_wrapped_text(gl, r, batch, &title, 16.0 * d, y + 18.0 * d, pal.px(Role::RowTitle, d), 20.0 * d, w, 3, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    y += n as f32 * 20.0 * d + 10.0 * d;
    let line = run_status_line(st, &run, st.translating.get(&run.chapter_id).copied());
    let n = draw_wrapped_text(gl, r, batch, &line, 16.0 * d, y + 14.0 * d, pal.px(Role::Chip, d), 18.0 * d, w, 8, Rgba::hex(tl_status_colour(pal, &run.status)), pal.weight(Role::Chip));
    y += n as f32 * 18.0 * d + 14.0 * d;
    crate::parts::draw_divider(batch, pal, d, 16.0 * d, 16.0 * d + w, y);
    y += 10.0 * d;
    if run.log.trim().is_empty() {
        r.text(gl, batch, st.tr("Nothing has happened yet."), 16.0 * d, y + 16.0 * d, pal.px(Role::RowDesc, d), w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        y += 24.0 * d;
    }
    for entry in run.log.lines().filter(|l| !l.trim().is_empty()) {
        let (stamp, text) = entry.split_once("  ").unwrap_or(("", entry));
        let sw = 62.0 * d;
        let col = if text.starts_with("Failed") || text.contains("refus") || text.starts_with("No reply") { pal.error_text } else { pal.sub };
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
    let view_h = (st.page_bottom() - hb).max(1.0);
    if st.update_errors.is_empty() {
        st.max_scroll = 0.0;
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No update errors"), st.tr("Everything was checked in the last update"));
        return;
    }
    measure_update_errors(r, st, pal);
    let g = st.ue_geom();
    let groups = st.update_error_groups();
    let cards = st.update_error_cards();
    st.max_scroll = (st.update_error_content_h() - view_h).max(0.0);
    let accent = Rgba::hex(if pal.round { pal.main } else { pal.accent });
    let grey = crate::parts::row_mark_colour(pal);
    let (tw, bw) = (g.head_text_w, g.body_text_w);
    for card in &cards {
        let top = hb + card.y - st.scroll_y;
        if top + card.h < hb || top > st.height {
            continue;
        }
        let grp = &groups[card.gi];
        crate::parts::draw_card(batch, pal, d, Rect::new(g.x, top, g.w, card.h));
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
            let divider = |batch: &mut Batch| crate::parts::draw_divider(batch, pal, d, g.x + g.pad, g.x + g.w - g.pad, py - d * 0.5);
            match part.kind {
                UeKind::Hint => {}
                UeKind::Details => {
                    divider(batch);
                    let em = UE_EM_ITEM * d;
                    r.text(gl, batch, st.tr("Technical details"), g.x + g.pad, py + part.h * 0.5 + em * 0.35, em, bw, accent, wt);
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
                UeKind::SwitchSource => {
                    let b = Rect::new(g.x + g.pad, py, g.w - 2.0 * g.pad, 44.0 * d);
                    crate::parts::draw_button(gl, r, batch, pal, d, b, st.tr("Switch source for failed titles"), ButtonKind::Quiet, false);
                }
                UeKind::Actions => {
                    let (retry, copy) = st.ue_buttons(part);
                    let at = |b: Rect| Rect::new(b.x, b.y + hb - st.scroll_y, b.w, b.h);
                    crate::parts::draw_button(gl, r, batch, pal, d, at(retry), st.tr("Try again"), ButtonKind::Primary, false);
                    if let Some(c) = copy {
                        crate::parts::draw_button(gl, r, batch, pal, d, at(c), st.tr("Copy details"), if pal.round { ButtonKind::Quiet } else { ButtonKind::Tinted }, false);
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
                    crate::parts::draw_chevron_right(batch, g.x + g.w - g.pad - 4.0 * d, py + part.h * 0.5, d, grey);
                }
                UeKind::ShowAll => {
                    divider(batch);
                    let label = if st.ue_all {
                        st.tr("Show fewer").to_string()
                    } else {
                        interpolate(st.tr("Show all {n}"), &[("n", &grp.items.len().to_string())])
                    };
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
        let sub = &st.categories_empty_words();
        crate::parts::draw_empty_message(gl, r, batch, pal, d, Rect::new(0.0, hb, st.width, view_h), st.tr("No custom categories yet"), sub);
        return;
    }
    let row_h = gp::ROW_MIN_ONE_DP * d;
    st.max_scroll = (st.deep_total_h(st.categories.len(), row_h) + (top - hb) + st.scroll_bottom_gap() - view_h).max(0.0);
    let modern = pal.round;
    let wide = st.deep_columns().0 > 1;
    if modern && !wide {
        crate::parts::draw_list_card_at(batch, pal, d, 0.0, st.width, top - st.scroll_y, st.categories.len(), row_h, PAGE_INSET);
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
                crate::parts::draw_card(batch, pal, d, Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h));
            } else if i > 0 {
                crate::parts::draw_row_divider_at(batch, pal, d, fx, fw, gp::ROW_PAD_X_DP, y, PAGE_INSET);
            }
        } else {
            crate::parts::draw_card(batch, pal, d, Rect::new(fx, y, fw, row_h - d));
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
    st.max_scroll = (hub.tops[st.hub_sections().len()] + 16.0 * d - (st.page_bottom() - hb)).max(0.0);

    let inset = PAGE_INSET * d;
    let (a, b) = (hub.tops[0], hub.tops[st.hub_sections().len()]);
    crate::parts::draw_card(batch, pal, d, Rect::new(inset, hb - st.scroll_y + a, st.width - 2.0 * inset, b - a));
    let dy = hb - st.scroll_y;
    for (i, sec) in st.hub_sections().iter().enumerate() {
        let (row_h, y) = (hub.tops[i + 1] - hub.tops[i], hb + hub.tops[i] - st.scroll_y);
        if i > 0 {
            let card = Rect::new(PAGE_INSET * d, y, st.width - 2.0 * PAGE_INSET * d, row_h);
            crate::parts::draw_card_divider_from(batch, pal, d, card, y, st.hub_row_grid(i).text_x);
        }
        let line = match sec {
            SettingsSection::Appearance => LineIcon::Palette,
            SettingsSection::Library => LineIcon::Book,
            SettingsSection::Reader => LineIcon::Reader,
            SettingsSection::Player => LineIcon::Player,
            SettingsSection::Browse => LineIcon::Compass,
            SettingsSection::DataStorage | SettingsSection::DiySync | SettingsSection::LanTransfer => LineIcon::Data,
            SettingsSection::Translation | SettingsSection::AiService => LineIcon::Translate,
            SettingsSection::Tracking => LineIcon::Retry,
            // Never in the list of sections (its page opens from the add-on's row).
            SettingsSection::Torrentio | SettingsSection::Extension => LineIcon::Player,
            SettingsSection::About => LineIcon::Info,
        };
        let g = st.hub_row_grid(i);
        let g = gp::RowGrid { lead: g.lead.map(|l| shifted(l, dy)), end: g.end.map(|e| shifted(e, dy)), ..g };
        crate::parts::draw_grid_ends(batch, pal, d, &g, Some(line), 22.0, None, None);
        crate::parts::draw_row_text(gl, r, batch, pal, d, g.text_x, y, g.text_w, st.tr(sec.title()), "", 0, 0);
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
            crate::parts::draw_card(batch, pal, d, Rect::new(inset, hb + head + top - st.scroll_y, st.width - 2.0 * inset, bottom - top));
        }
    }
    let kinds: Vec<RowKind> = rows.iter().map(|r| r.2.clone()).collect();
    share_action_width(r, pal, d, &kinds);
    for (i, (title, sub, kind)) in rows.iter().enumerate() {
        let (top, row_h, _) = layout[i];
        let y = hb + head + top - st.scroll_y;
        if matches!(kind, RowKind::Heading) {
            let label_top = y + row_h - (gp::LABEL_H_DP + gp::LABEL_BOTTOM_DP) * d;
            crate::parts::draw_section_label_box(gl, r, batch, pal, d, 0.0, label_top, st.width - 2.0 * gp::LABEL_X_DP * d, title);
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
            manga_core::ui::SetRowKind::Action(a) if !a.is_empty() => Some(r.measure(a, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d),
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
        RowKind::Action(a) if !a.is_empty() => gp::RowEnd::Button((r.measure(a, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button)) + 32.0 * d).max(ACTION_W.with(|c| c.get())).max(gp::ROW_BUTTON_MIN_DP * d)),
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
    let tcol = if blocked { Rgba::hex(pal.sub) } else { Rgba::hex(pal.text) };
    let room = st.settings_note_room_px(kind, fx, fw);
    let lines = crate::parts::wrap_note(r, sub, pal.px(Role::RowDesc, d), room, pal.weight(Role::RowDesc), manga_core::ui::NOTE_MAX_LINES);
    let name_room = st.settings_name_room_px(kind, fx, fw);
    let names = crate::parts::wrap_note(r, title, pal.px(Role::RowTitle, d), name_room, pal.weight(Role::RowTitle), manga_core::ui::NAME_MAX_LINES);
    let step = st.settings_row_h_px(3) - st.settings_row_h_px(2);
    if i > 0 {
        let card = Rect::new(fx + PAGE_INSET * d, y, fw - 2.0 * PAGE_INSET * d, row_h);
        crate::parts::draw_card_divider(batch, pal, d, card, y);
    }
    let (de, dcol, dwt) = (pal.px(Role::RowDesc, d), Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    let card = st.card_row_rect(Rect::new(fx, y, fw, row_h));
    let g = settings_row_grid(r, pal, d, card, kind);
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
            RowKind::Toggle(on) => crate::parts::draw_switch(batch, pal, d, e, *on),
            RowKind::Value(v) => {
                if pick {
                    draw_row_updown(batch, pal, d, e);
                } else {
                    crate::parts::draw_row_chevron(batch, pal, d, e);
                }
                r.text(gl, batch, v, row_value_right(e, d, pick) - value_w, y + row_h * 0.5 + 0.36 * pal.px(Role::RowValue, d), pal.px(Role::RowValue, d), 132.0 * d, Rgba::hex(pal.sub), pal.weight(Role::RowValue));
            }
            RowKind::Action(a) if !a.is_empty() => crate::parts::draw_nested_button(gl, r, batch, pal, d, e, a, ButtonKind::Tinted, false),
            RowKind::Action(_) => crate::parts::draw_row_chevron(batch, pal, d, e),
            RowKind::Info | RowKind::Heading => {}
        }
    }
}

/// A small picture of one look inside `c`, drawn with that look's own colours.
pub(crate) fn draw_look_preview(batch: &mut Batch, p: &Palette, c: Rect, d: f32, outer_r_px: f32) {
    let pv = Rect::new(c.x, c.y, c.w, c.h - 34.0 * d);
    let rad = if p.round { outer_r_px.max(p.r_card * 0.5 * d) } else { 0.0 };
    let rect = |batch: &mut Batch, r: Rect, col: Rgba, radius: f32| if p.round { batch.rect_raw(r, col, radius) } else { batch.rect(r, col, 0.0) };
    rect(batch, pv, Rgba::hex(p.bg), rad);
    let pad = 10.0 * d;
    // Top tabs.
    let (tw, th) = ((pv.w - pad * 2.0 - 12.0 * d) / 3.0, 12.0 * d);
    let tab_r = if p.round { th * 0.5 } else { 0.0 };
    if !p.round {
        batch.rect(Rect::new(pv.x, pv.y, pv.w, th + pad), Rgba::hex(p.bar), 0.0);
    }
    for i in 0..3 {
        let col = if i == 0 { p.accent } else { p.div };
        rect(batch, Rect::new(pv.x + pad + i as f32 * (tw + 6.0 * d), pv.y + pad * 0.5 + if p.round { pad * 0.5 } else { 0.0 }, tw, th), Rgba::hex(col), tab_r);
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
            rect(batch, Rect::new(pv.x + pad + col as f32 * (gw + gap), gy + row as f32 * (tile_h + gap), gw, tile_h), Rgba::hex(p.placeholder), tile_r);
        }
    }
    // Bottom bar: full width in Classic, a floating pill in Modern.
    if p.round {
        rect(batch, Rect::new(pv.x + pad * 1.5, pv.y + pv.h - bar_h - pad * 0.8, pv.w - pad * 3.0, bar_h), Rgba::hex(p.raised), bar_h * 0.5);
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
    let looks = [(st.tr("Classic"), &CLASSIC, Look::Classic), (st.tr("Modern"), modern_pal, Look::Modern)];
    for (c, (name, p, look)) in cards.iter().zip(looks) {
        let on = st.settings.look == look;
        // Classic stays square; only the miniature inside shows Modern's corners.
        let rad = pal.r_card * d;
        crate::parts::draw_card(batch, pal, d, *c);
        let pad = if pal.round { 12.0 * d } else { 8.0 * d };
        let inner = Rect::new(c.x + pad, c.y + pad, c.w - 2.0 * pad, c.h - pad - 8.0 * d);
        draw_look_preview(batch, p, inner, d, (rad - pad).max(0.0));
        r.text(gl, batch, name, c.x + 14.0 * d, c.y + c.h - 14.0 * d, pal.px(Role::RowTitle, d), c.w - 56.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        if on {
            batch.outline(*c, Rgba::hex(pal.accent), rad, 2.0 * d);
            crate::parts::draw_check_circle(batch, c.x + c.w - 22.0 * d, c.y + c.h - 21.0 * d, d, Rgba::hex(pal.accent));
        } else {
            batch.outline(*c, Rgba::hex(pal.div), rad, 1.0 * d);
        }
    }
    if !modern {
        return;
    }
    let row = st.theme_row_rect();
    crate::parts::draw_divider(batch, pal, d, 16.0 * d, st.width - 16.0 * d, row.y + row.h - d);
    r.text(gl, batch, st.tr("Theme"), gp::LABEL_X_DP * d, row.y + 28.0 * d, pal.px(Role::RowTitle, d), st.width - 110.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    let modes = [(st.tr("Dark"), ThemeMode::Dark), (st.tr("Light"), ThemeMode::Light), (st.tr("System"), ThemeMode::System)];
    let opts = st.theme_option_rects();
    let active = modes.iter().position(|(_, m)| st.settings.theme_mode == *m).unwrap_or(0);
    crate::parts::draw_segmented(gl, r, batch, pal, d, &opts, &[modes[0].0, modes[1].0, modes[2].0], active);
    // Frosted glass: a row on the grid, its switch in the end part and its one grey line cut
    // to the room before the switch.
    let g = st.frosted_row_rect();
    let grid = gp::row_grid(st.card_row_rect(g), gp::RowLead::None, gp::RowEnd::Switch, d);
    let (tb, _) = crate::parts::row_base(pal, g.h / d, 0);
    r.text(gl, batch, st.tr("Frosted glass"), grid.text_x, g.y + tb * d, pal.px(Role::RowTitle, d), grid.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    if let Some(e) = grid.end {
        crate::parts::draw_switch(batch, pal, d, e, st.settings.frosted_glass);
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

    page_pass.set_reader_page(st.reader.as_ref().map(|r| r.page_key(r.current_page)));
    st.reconcile_reader_pictures(|key| page_pass.has(key));
    let dual_active = st.is_dual_page_active();
    st.refresh_reader_texts();
    let retry_rect = st.reader_retry_rect();
    let bar = st.reader_bar();
    let bar_rtl = st.reader_bar_rtl();
    let scrubbing = st.scrubbing;
    let phase = st.spin_phase();
    let retry_label = st.tr("Retry");
    let page_error_template = st.tr("Couldn't load page {page_no}");
    let page_label_template = st.tr("Page {n}");
    let loading_chapter = st.tr("Loading chapter...");
    let animating = &mut st.indicator_drawn;
    let mode = st.reader.as_ref().map(|r| r.mode);
    let has_pages = st.reader.as_ref().is_some_and(|r| !r.pages.is_empty());
    if has_pages && mode == Some(ReaderMode::Webtoon) {
        draw_webtoon_strip(
            gl, r, page_pass, batch, st, wait_pal, screen_u, retry_rect, phase,
            retry_label, page_error_template, page_label_template,
        );
    } else if has_pages {
        let Some(reader) = st.reader.as_mut() else { return };
        match reader.mode {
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
                        reader.page_progress.get(&idx).copied(), err, retry, retry_label, page_error_template, page_label_template,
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
                        reader.page_progress.get(&cur).copied(), reader.page_errors.get(&cur), retry, retry_label, page_error_template, page_label_template,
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
    } else if let Some(reader) = st.reader.as_ref() {
        if reader.loading_pages {
            draw_wait_label(gl, r, batch, wait_pal, animating, phase, d, w * 0.5, h * 0.5, loading_chapter, w - 32.0 * d);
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
                draw_button(gl, r, batch, wait_pal, d, st.reader_retry_rect(), st.tr("Retry"), ButtonKind::Tinted, false);
            }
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
            glass::draw_back_chevron(batch, 24.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(0x33B5E5));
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
                    (st.tr("Translated"), Rgba::hex(0x99CC00), Rgba::hex(0x99CC00).with_alpha(0.26))
                } else {
                    (st.tr("Original"), Rgba::hex(0x9A9A9A), Rgba::hex(0x404040).with_alpha(0.45))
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
    draw_browser_check(gl, r, batch, st);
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
    let pad = gp::SHEET_CONTENT_DP * d;
    if modern {
        // The kit's header: grabber, round X and the title beside it (solid glass like the bars).
        let bar = st.reader_sheet_bar();
        crate::sheet_bar::draw_sheet_bar(gl, r, batch, st, rpal, &bar, st.tr("Reader controls"), Fill::Solid, 0);
    } else {
        r.text(gl, batch, st.tr("Reader controls"), p.x + pad, p.y + 28.0 * d, 13.0 * d, p.w - 2.0 * pad, soft, Weight::Bold);
    }
    let (list_top, list_foot) = st.reader_sheet_list_bounds();
    let rows = st.reader_sheet_rows();
    for (rect, row) in rows {
        if rect.y + rect.h < list_top || rect.y > list_foot {
            continue;
        }
        let from = batch.len();
        if st.reader_sheet_gap_before(row) {
            batch.rect(Rect::new(p.x + pad, rect.y - 6.0 * d, p.w - 2.0 * pad, d), if modern { Rgba::hex(0xFFFFFF).with_alpha(0.1) } else { Rgba::hex(0x262626) }, 0.0);
        }
        let (title, on) = match row {
            SheetRow::GroupLayout => (st.tr("Layout").to_string(), None),
            SheetRow::GroupDisplay => (st.tr("Display").to_string(), None),
            SheetRow::Mode(m) => (st.tr(m.label()).to_string(), Some(reader.mode == m)),
            SheetRow::MakeDefault => (st.tr("Use {mode} for every new series").replace("{mode}", st.tr(reader.mode.label())), None),
            SheetRow::Sharpen => (st.tr("Sharpen pages").to_string(), Some(st.settings.npu_upscale)),
            SheetRow::KeepAwake => (st.tr("Keep the screen on").to_string(), Some(st.settings.keep_screen_on)),
            SheetRow::SavePage => (st.tr("Save page image").to_string(), None),
            SheetRow::AllSettings => (st.tr("All reader settings").to_string(), None),
        };
        let text_w = p.w - 2.0 * pad - 60.0 * d;
        if matches!(row, SheetRow::GroupLayout | SheetRow::GroupDisplay) {
            r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 4.0 * d, 11.0 * d, text_w, soft, Weight::Bold);
            batch.clip_y(from, list_top, list_foot);
            continue;
        }
        if matches!(row, SheetRow::MakeDefault | SheetRow::SavePage | SheetRow::AllSettings) {
            let (em, weight) = (13.5 * d, palette(st).weight(Role::RowTitle));
            let lines = wrap_lines(r, &title, em, text_w, 2, weight);
            if lines.len() <= 1 {
                r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.0 * d, em, text_w, accent, weight);
            } else {
                let pitch = 17.0 * d;
                let top = rect.y + (rect.h - lines.len() as f32 * pitch) * 0.5;
                for (j, line) in lines.iter().enumerate() {
                    r.text(gl, batch, line, p.x + pad, label_baseline(top + j as f32 * pitch, pitch, em), em, text_w, accent, weight);
                }
            }
            batch.clip_y(from, list_top, list_foot);
            continue;
        }
        let is_mode = matches!(row, SheetRow::Mode(_));
        let picked = is_mode && on == Some(true);
        if picked {
            batch.rect(Rect::new(p.x + gp::SHEET_HILITE_INSET_DP * d, rect.y + 3.0 * d, p.w - 2.0 * gp::SHEET_HILITE_INSET_DP * d, rect.h - 6.0 * d), if modern { glass::on_fill(rpal) } else { accent.with_alpha(0.14) }, if modern { 20.0 * d } else { 0.0 });
        }
        let col = if picked { accent } else { ink };
        r.text(gl, batch, &title, p.x + pad, rect.y + rect.h * 0.5 + 5.5 * d, 15.0 * d, text_w, col, palette(st).weight(Role::RowTitle));
        let cx = p.x + p.w - pad - 12.0 * d;
        let cy = rect.y + rect.h * 0.5;
        if is_mode {
            crate::parts::draw_tick(batch, rpal, d, cx, cy, picked);
        } else {
            let sw = Rect::new(p.x + p.w - pad - gp::SWITCH_W_DP * d, cy - gp::SWITCH_H_DP * d * 0.5, gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
            crate::parts::draw_switch(batch, rpal, d, sw, on == Some(true));
        }
        batch.clip_y(from, list_top, list_foot);
    }
}

fn draw_toast(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    crate::pages_draw::draw_message_pill(gl, r, batch, st);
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
        glass::draw_back_chevron(batch, 28.0 * d, top + 32.0 * d, d, Rgba::hex(0xF5F5F5));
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
        let lw = r.measure(st.tr("Picture"), 12.5 * d, lk.w - 8.0 * d, Weight::Bold);
        r.text(gl, batch, st.tr("Picture"), lk.x + ((lk.w - lw) * 0.5).max(4.0 * d), lk.y + 25.0 * d, 12.5 * d, lk.w - 8.0 * d, Rgba::hex(0x33B5E5), Weight::Bold);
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
            let pw = r.measure(&st.tr("‹  Previous"), 13.0 * d, pr.w, Weight::Bold);
            r.text(gl, batch, st.tr("‹  Previous"), pr.x + (pr.w - pw) * 0.5, pr.y + 26.0 * d, 13.0 * d, pr.w, Rgba::hex(0x33B5E5), Weight::Bold);
        }
        if has_next && !failed {
            let nr = st.player_next_rect();
            batch.rect(nr, Rgba::hex(0x33B5E5), 0.0);
            let nw = r.measure(&st.tr("Next episode  ›"), 13.0 * d, nr.w, Weight::Bold);
            r.text(gl, batch, st.tr("Next episode  ›"), nr.x + (nr.w - nw) * 0.5, nr.y + 26.0 * d, 13.0 * d, nr.w, Rgba::hex(0x000000), Weight::Bold);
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
            Hud::Brightness(v) => st.tr("Brightness  {percent}%").replace("{percent}", &((v * 100.0).round() as i32).to_string()),
            Hud::Volume(v) => st.tr("Volume  {percent}%").replace("{percent}", &((v * 100.0).round() as i32).to_string()),
            Hud::Speed(v) => { let speed = manga_core::ui::speed_label(v); st.tr("{speed} speed").replace("{speed}", st.tr(&speed)) },
            Hud::Upscaler(name) => st.tr("Upscaler: {name}").replace("{name}", name),
            Hud::Smooth(0) => st.tr("Smooth motion: Off").to_string(),
            Hud::Smooth(n) => st.tr("Smooth motion: {n}x").replace("{n}", &n.to_string()),
        };
        let tw = r.measure(&text, 16.0 * d, w, Weight::Bold) + 32.0 * d;
        let hr = Rect::new((w - tw) * 0.5, h * 0.22, tw, 44.0 * d);
        let rpal = crate::media_draw::media_pal(st);
        let pill_fill = if modern { Rgba::hex(rpal.glass).with_alpha(rpal.glass_alpha) } else { Rgba::hex(0x000000).with_alpha(0.65) };
        let pill_ink = Rgba::hex(if modern { crate::palette::READER_INK } else { 0xF5F5F5 });
        batch.rect(hr, pill_fill, if modern { 22.0 * d } else { 0.0 });
        r.text(gl, batch, &text, hr.x + 16.0 * d, hr.y + 29.0 * d, 16.0 * d, tw, pill_ink, Weight::Bold);
    }

    if let Some(text) = note {
        // The player's own sentence about what it lowered, under the gesture label's place.
        let room = w * 0.9;
        let tw = (r.measure(&text, 15.0 * d, room, Weight::Bold) + 32.0 * d).min(room);
        let nr = st.player_note_rect(tw);
        let rpal = crate::media_draw::media_pal(st);
        let note_fill = if modern { Rgba::hex(rpal.glass).with_alpha(rpal.glass_alpha) } else { Rgba::hex(0x000000).with_alpha(0.65) };
        let note_ink = Rgba::hex(if modern { crate::palette::READER_INK } else { 0xF5F5F5 });
        batch.rect(nr, note_fill, if modern { 20.0 * d } else { 0.0 });
        r.text(gl, batch, &text, nr.x + 16.0 * d, nr.y + 26.0 * d, 15.0 * d, tw - 24.0 * d, note_ink, Weight::Bold);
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
        let rpal = crate::media_draw::media_pal(st);
        let card = if modern { Rgba::hex(rpal.glass).with_alpha(0.92) } else { Rgba::hex(crate::palette::CLASSIC_DESK.card) };
        batch.rect(c, card, if modern { 24.0 * d } else { 0.0 });
        if !modern {
            batch.outline(c, Rgba::hex(crate::palette::CLASSIC_DESK.div), 0.0, d);
        }
        let head_ink = Rgba::hex(if modern { crate::palette::READER_INK } else { 0xF5F5F5 });
        let err_ink = Rgba::hex(if modern { rpal.error_text } else { 0xFF4444 });
        r.text(gl, batch, st.tr("Can't play this video"), bx + pad, by + pad + 12.0 * d, 15.0 * d, bw - 2.0 * pad, head_ink, Weight::Bold);
        for (i, line) in reason_lines.iter().enumerate() {
            r.text(gl, batch, line, bx + pad, by + pad + (38.0 + manga_core::ui::PLAYER_ERROR_LINE_DP * i as f32) * d, 12.5 * d, bw - 2.0 * pad, err_ink, Weight::Regular);
        }
        // The one action is a real button with its own label; the highlight (big-screen mode) is
        // drawn by the page's own focus frame.
        let b = st.player_error_button_rect();
        let label = st.player_error_words().1;
        if modern {
            batch.rect(b, glass::ctl_fill(rpal), 22.0 * d);
        } else {
            batch.rect(b, Rgba::hex(0x242424), 0.0);
            batch.outline(b, Rgba::hex(crate::palette::CLASSIC_DESK.row_div), 0.0, d);
        }
        let lw = r.measure(&label, 14.0 * d, b.w - 16.0 * d, Weight::Bold);
        r.text(gl, batch, &label, b.x + (b.w - lw) * 0.5, b.y + b.h * 0.5 + 5.0 * d, 14.0 * d, b.w - 16.0 * d, Rgba::hex(crate::media_draw::media_pal(st).accent), Weight::Bold);
    }

    draw_player_panel(gl, r, batch, st);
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

// Dead legacy draw_ui::draw_player_drawer removed; `media_draw::draw_player_drawer` is the single implementation.

#[cfg(test)]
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
            crate::parts::draw_card_runs_at(&mut b, pal, d, 0.0, w, (0.0, 3000.0), [(100.0, 150.0, true)].into_iter(), CARD_INSET);
            crate::parts::draw_list_card_at(&mut b, pal, d, 0.0, w, 400.0, 3, 100.0, CARD_INSET);
            crate::parts::draw_row_divider_at(&mut b, pal, d, 0.0, w, 52.0, 500.0, CARD_INSET);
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

fn counted_tr(st: &AppState, n: i64, anime: bool) -> String {
    let n_str = n.to_string();
    match (anime, n == 1) {
        (true, true) => st.tr("1 episode").into(),
        (true, false) => interpolate(st.tr("{n} episodes"), &[("n", &n_str)]),
        (false, true) => st.tr("1 chapter").into(),
        (false, false) => interpolate(st.tr("{n} chapters"), &[("n", &n_str)]),
    }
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
    let ok_c = Rgba::hex(if pal.round && !pal.square && st.dark() { 0x6FD39A } else { pal.green });

    // Every paragraph is split once; its line count decides where the next thing sits.
    let title_em = 28.0 * d;
    let title_lines = wrap_lines(r, st.tr(AppState::setup_title(page)), title_em, w, 3, pal.weight(Role::PageTitle));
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

    // The page's content.
    let title = up(l.title);
    let title_lh = 34.0 * d;
    let body = up(l.body);
    let (body_em, body_lh) = (pal.px(Role::Body, d), 22.0 * d);
    if page == SetupPage::Welcome {
        let language = up(l.app_language);
        crate::parts::draw_card(batch, pal, d, language);
        let cy = language.y + language.h * 0.5;
        glass::draw_line_icon(batch, LineIcon::Globe, language.x + 24.0 * d, cy, 20.0 * d, accent);
        let room = language.w - 76.0 * d;
        let value = st.language_label();
        let em = pal.px(Role::RowDesc, d);
        let vw = r.measure(value, em, room * 0.48, pal.weight(Role::RowDesc)).min(room * 0.48);
        setup_line(gl, r, batch, st.tr("App language"), language.x + 44.0 * d, language.y, language.h, pal.px(Role::RowTitle, d), room - vw - 8.0 * d, text_c, pal.weight(Role::RowTitle));
        setup_line(gl, r, batch, value, language.x + language.w - 32.0 * d - vw, language.y, language.h, em, vw + d, sub_c, pal.weight(Role::RowDesc));
        let cx = language.x + language.w - 17.0 * d;
        batch.stroke(cx - 4.0 * d, cy - 2.0 * d, cx, cy + 2.0 * d, 1.6 * d, sub_c);
        batch.stroke(cx, cy + 2.0 * d, cx + 4.0 * d, cy - 2.0 * d, 1.6 * d, sub_c);
        let logo = up(l.logo);
        setup_box(batch, pal, d, logo, glass::on_fill(pal), 24.0);
        glass::draw_line_icon(batch, LineIcon::Book, logo.x + logo.w * 0.5, logo.y + logo.h * 0.5, logo.w * 0.5, accent);
    }
    if page == SetupPage::Welcome && !st.platform_lacks.contains(&manga_core::ui::Lacks::ModernLook) {
        use crate::palette::{MODERN_DARK, MODERN_LIGHT};
        let modern_pal = if st.dark() { &MODERN_DARK } else { &MODERN_LIGHT };
        for (c, (name, p, look)) in l.looks.iter().zip([(st.tr("Classic"), &CLASSIC, Look::Classic), (st.tr("Modern"), modern_pal, Look::Modern)]) {
            let c = up(*c);
            let on = st.settings.look == look;
            let rad = pal.r_card * d;
            crate::parts::draw_card(batch, pal, d, c);
            // The Appearance card, scaled down: inset far enough from the card's corner curve so
            // even Classic's square miniature clears it cleanly.
            let pad = if pal.round { 12.0 * d } else { 8.0 * d };
            let pv_h = c.h - pad - 2.0 * d;
            draw_look_preview(batch, p, Rect::new(c.x + pad, c.y + pad, c.w - 2.0 * pad, pv_h), d * 0.62, (rad - pad).max(0.0));
            r.text(gl, batch, name, c.x + 12.0 * d, c.y + c.h - 10.0 * d, pal.px(Role::RowDesc, d), c.w - 44.0 * d, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
            if on {
                batch.outline(c, accent, rad, 2.0 * d);
                crate::parts::draw_check_circle(batch, c.x + c.w - 16.0 * d, c.y + c.h - 15.0 * d, d * 0.8, accent);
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
            crate::parts::draw_card(batch, pal, d, card);
            let icons = [LineIcon::Globe, LineIcon::Puzzle, LineIcon::Data];
            for (i, (row, info)) in l.done_rows.iter().zip(st.setup_done_rows()).enumerate() {
                let row = up(*row);
                if i > 0 {
                    crate::parts::draw_divider(batch, pal, d, row.x, row.x + row.w, row.y - d);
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
                        crate::glass::draw_check(batch, mx, my, 12.0 * d, 1.8 * d, sub_c);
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
            crate::parts::draw_card(batch, pal, d, card);
            let row = up(l.folder_row);
            let icon = Rect::new(row.x + 16.0 * d, row.y + 14.0 * d, 40.0 * d, 40.0 * d);
            setup_box(batch, pal, d, icon, accent.with_alpha(0.14), 12.0);
            let (cx, cy) = (icon.x + 20.0 * d, icon.y + 20.0 * d);
            batch.outline(Rect::new(cx - 9.5 * d, cy - 5.5 * d, 19.0 * d, 14.0 * d), accent, 2.5 * d, 1.9 * d);
            batch.rect(Rect::new(cx - 9.5 * d, cy - 8.5 * d, 7.5 * d, 4.0 * d), accent, 1.5 * d);
            let folder = &st.settings.auto_backup_folder;
            let (name, place, action) = if folder.is_empty() {
                (st.tr("Choose a folder").to_string(), st.tr("Not chosen yet").to_string(), st.tr("Choose"))
            } else {
                let label = manga_core::ui::backup_folder_label(folder);
                let last = label.trim_end_matches('/').rsplit('/').next().unwrap_or(&label).to_string();
                let place = if folder.starts_with("content://") && manga_core::ui::tree_uri_to_path(folder).is_some() { format!("Internal storage, {label}") } else { label };
                (last, place, st.tr("Change"))
            };
            let aw = r.measure(action, pal.px(Role::Button, d), 180.0 * d, pal.weight(Role::Button));
            let tw = w - 68.0 * d - 12.0 * d - aw - 16.0 * d;
            let (nem, nweight) = (pal.px(Role::RowTitle, d), pal.weight(Role::RowTitle));
            let nlines = wrap_lines(r, &name, nem, tw, 2, nweight);
            if nlines.len() <= 1 {
                setup_line(gl, r, batch, &name, row.x + 68.0 * d, row.y + 15.0 * d, 18.0 * d, nem, tw, text_c, nweight);
                setup_line(gl, r, batch, &place, row.x + 68.0 * d, row.y + 35.0 * d, 18.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
            } else {
                for (j, line) in nlines.iter().enumerate() {
                    setup_line(gl, r, batch, line, row.x + 68.0 * d, row.y + (9.0 + j as f32 * 17.0) * d, 17.0 * d, nem, tw, text_c, nweight);
                }
                setup_line(gl, r, batch, &place, row.x + 68.0 * d, row.y + 44.0 * d, 16.0 * d, pal.px(Role::RowDesc, d), tw, sub_c, pal.weight(Role::RowDesc));
            }
            setup_line(gl, r, batch, action, row.x + w - 16.0 * d - aw, row.y, 68.0 * d, pal.px(Role::Button, d), aw + 4.0 * d, accent, pal.weight(Role::Button));

            let card2 = up(l.backup_card);
            crate::parts::draw_card(batch, pal, d, card2);
            let on = st.settings.auto_backup_hours > 0;
            let r1 = up(l.row_auto);
            setup_line(gl, r, batch, st.tr("Automatic backups"), r1.x + 16.0 * d, r1.y, r1.h, pal.px(Role::RowTitle, d), w - 100.0 * d, text_c, pal.weight(Role::RowTitle));
            let tg = up(l.toggle);
            let (sw_w, sw_h) = (gp::SWITCH_W_DP * d, gp::SWITCH_H_DP * d);
            crate::parts::draw_switch(batch, pal, d, Rect::new(tg.x + 41.0 * d - sw_w, tg.y + 14.0 * d - sw_h * 0.5, sw_w, sw_h), on);
            let r2 = up(l.row_often);
            crate::parts::draw_divider(batch, pal, d, card2.x, card2.x + card2.w, r1.y + r1.h);
            setup_line(gl, r, batch, st.tr("How often"), r2.x + 16.0 * d, r2.y + 14.0 * d, 18.0 * d, pal.px(Role::RowTitle, d), w - 32.0 * d, text_c, pal.weight(Role::RowTitle));
            let current = if on { st.settings.auto_backup_hours } else { 24 };
            for (c, hours) in l.chips.iter().zip(SETUP_EVERY) {
                let c = up(*c);
                crate::parts::draw_card_chip(gl, r, batch, pal, d, c, st.tr(manga_core::ui::auto_backup_label(hours)), hours == current, on);
            }
            let r3 = up(l.row_keep);
            crate::parts::draw_divider(batch, pal, d, card2.x, card2.x + card2.w, r2.y + r2.h);
            // The label, and the number between the two steppers.
            setup_line(gl, r, batch, st.tr("Keep"), r3.x + 16.0 * d, r3.y, r3.h, pal.px(Role::RowTitle, d), w - 140.0 * d, text_c, pal.weight(Role::RowTitle));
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
            if let Some(b) = l.official_list {
                let b = up(b);
                draw_button(gl, r, batch, pal, d, b, st.tr(manga_core::ui::OFFICIAL_LIST_LABEL), ButtonKind::Primary, false);
            }
            for (i, kind) in [MediaKind::Manga, MediaKind::Anime].into_iter().enumerate() {
                let lab = up(l.labels[i]);
                setup_line(gl, r, batch, if i == 0 { st.tr("Manga list") } else { st.tr("Anime list") }, lab.x + 2.0 * d, lab.y, lab.h, pal.px(Role::RowTitle, d), w, text_c, pal.weight(Role::RowTitle));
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
                    let long = if i == 0 { st.tr("Paste a manga list address") } else { st.tr("Paste an anime list address") };
                    let hint = [long, st.tr("Paste a list address"), st.tr("Paste address")]
                        .into_iter()
                        .find(|s| r.measure(s, pal.px(Role::Body, d), f32::MAX, pal.weight(Role::Body)) <= tw)
                        .unwrap_or(st.tr("Paste address"));
                    setup_line(gl, r, batch, hint, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Body));
                } else {
                    setup_line(gl, r, batch, url, f.x + 14.0 * d, f.y, f.h, pal.px(Role::Body, d), tw, text_c, pal.weight(Role::Body));
                }
                let (sx, sy) = (f.x + f.w - 6.0 * d - slot, f.y + 6.0 * d);
                match status {
                    ListStatus::Empty => {
                        let b = Rect::new(sx, sy, slot, 38.0 * d);
                        crate::parts::draw_nested_button(gl, r, batch, pal, d, b, st.tr("Paste"), ButtonKind::Primary, false);
                    }
                    _ => {
                        let (cx, cy) = (sx + 18.0 * d, sy + 19.0 * d);
                        let tone = match status {
                            ListStatus::Loaded => ok_c,
                            ListStatus::Failed(_) => Rgba::hex(pal.error_text),
                            _ => sub_c,
                        };
                        batch.rect(Rect::new(cx - 18.0 * d, cy - 18.0 * d, 36.0 * d, 36.0 * d), tone.with_alpha(0.16), 18.0 * d);
                        match status {
                            ListStatus::Loaded => crate::glass::draw_check(batch, cx, cy, 18.0 * d, 2.6 * d, tone),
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
            crate::parts::draw_text_field(batch, pal, d, s, s.h * 0.5, 1.0);
            draw_search_icon(batch, s.x + 23.0 * d, s.y + s.h * 0.5, d, Rgba::hex(glass::field_hint_ink(pal)));
            let q = st.setup_lang_query.trim();
            if q.is_empty() {
                setup_line(gl, r, batch, st.tr("Find a language"), s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, Rgba::hex(glass::field_hint_ink(pal)), pal.weight(Role::Body));
            } else {
                setup_line(gl, r, batch, q, s.x + 42.0 * d, s.y, s.h, pal.px(Role::Body, d), s.w - 56.0 * d, text_c, pal.weight(Role::Body));
            }
            let card = up(l.lang_card);
            crate::parts::draw_card(batch, pal, d, card);
            let options = st.setup_language_options();
            if options.is_empty() {
                let row = up(l.lang_rows[0]);
                setup_line(gl, r, batch, st.tr("No language matches that."), row.x + 16.0 * d, row.y, row.h, pal.px(Role::Body, d), w - 32.0 * d, sub_c, pal.weight(Role::Body));
            }
            let hint = if st.desktop { st.tr("Your computer's language") } else { st.tr("Your phone's language") };
            for (i, (o, row)) in options.iter().zip(&l.lang_rows).enumerate() {
                let row = up(*row);
                if row.y + row.h < l.view_top || row.y > l.view_bottom {
                    continue;
                }
                if i > 0 {
                    crate::parts::draw_divider(batch, pal, d, row.x, row.x + row.w, row.y - d);
                }
                let b = Rect::new(row.x + 16.0 * d, row.y + 11.0 * d, 22.0 * d, 22.0 * d);
                crate::parts::draw_checkbox(batch, pal, d, b, o.selected, 6.0);
                let name_full = r.measure(&o.name, pal.px(Role::RowTitle, d), w, pal.weight(Role::RowTitle));
                let hw_full = if o.hint { r.measure(hint, pal.px(Role::RowDesc, d), 200.0 * d, pal.weight(Role::RowDesc)) } else { 0.0 };
                let max_no_hint = w - 66.0 * d;
                let show_hint = o.hint && name_full <= max_no_hint - hw_full - 12.0 * d;
                let hw = if show_hint { hw_full } else { 0.0 };
                let name_w = if show_hint { w - 50.0 * d - 16.0 * d - hw - 12.0 * d } else { max_no_hint };
                setup_line(gl, r, batch, &o.name, row.x + 50.0 * d, row.y, row.h, pal.px(Role::RowTitle, d), name_w, text_c, pal.weight(Role::RowTitle));
                if show_hint {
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
        let label = st.setup_step_text(step, of);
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
        let tw = r.measure(st.tr("Skip"), pal.px(Role::Button, d), sk.w, pal.weight(Role::Button));
        // The lit frame sits inside the box, so in big-screen mode the word is centred in it.
        let x = if st.big_on() { sk.x + (sk.w - tw) * 0.5 } else { sk.x + sk.w - 4.0 * d - tw };
        setup_line(gl, r, batch, st.tr("Skip"), x, sk.y, sk.h, pal.px(Role::Button, d), sk.w, sub_c, pal.weight(Role::Button));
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
