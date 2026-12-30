//! 1:1 Mihon Layout in Authentic Dark Holo Style — 1-Draw-Call OpenGL ES 3.0 UI & 120Hz GPU Reader.

mod browse;
mod chrome;
mod migrate;
mod novel_reader;
mod player;
mod reader;
mod scroll_cache;
mod settings;
mod setup;
mod tabs;
mod title_classic;
mod widgets;

#[cfg(test)]
mod tests;

use manga_core::i18n::interpolate;
use manga_core::model::Look;
use manga_core::ui::ui_parts::ButtonKind;
use manga_core::ui::{AppState, MainTab, Screen, SettingsSection};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::page_pass::PagePass;
use manga_platform::render::Renderer;

use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::draw_button;

pub use player::fit_picture;
pub use scroll_cache::take_retained_stats;

pub(crate) use chrome::{
    draw_media_switch, draw_subpage_bar, draw_tab_badge, draw_tab_icon_filled_cached, sub_title_px,
    BAR_ICON_FILLED_DP,
};
pub(crate) use chrome::draw_tab_icon;
#[cfg(test)]
pub(crate) use chrome::draw_tab_icon_filled;
pub(crate) use player::fmt_ms;
pub(crate) use settings::{
    draw_settings_row, settings_row_grid, settings_value_w, share_action_width,
};
pub(crate) use tabs::{draw_category_strip, draw_manga_grid};
pub(crate) use widgets::{
    draw_clear_mark, draw_look_card, draw_refresh_icon, draw_row_updown, draw_spinner,
    draw_sync_icon, draw_translate_circle, draw_wait_label, row_value_right, wrap_lines,
};

use browse::{
    draw_grouped_search, draw_languages, draw_repos_glass, draw_source_browse,
    draw_source_browse_bar, draw_source_filters,
};
use chrome::{
    draw_glass_rail, draw_inline_field, draw_main_header, draw_more_col_list, draw_navigation,
    draw_search_header_with_lang, draw_sidebar, draw_sub_header, draw_sub_header_with_search,
};
use migrate::{
    draw_bulk_migrate, draw_migrate_list, draw_migrate_panel, draw_migrate_source,
    draw_migrate_targets,
};
use novel_reader::draw_novel_reader_screen;
use player::draw_player_overlay;
use reader::draw_reader_screen;
use settings::{
    draw_categories, draw_language_picker, draw_model_picker, draw_private_settings,
    draw_settings_hub, draw_settings_sub, draw_translation_log, draw_translations,
    draw_update_errors,
};
use setup::{draw_setup, setup_centered};
use tabs::draw_main_content;
use title_classic::{draw_manga_detail, draw_selection_header};
use widgets::{bar_fill, draw_progress_bar, pill, rect_center, wash_r};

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

/// How a control that sits on plain page (a header capsule, a sheet, a menu) is filled.
pub(crate) fn control_glass(st: &AppState) -> Fill {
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
/// thumbs and knobs.
pub(crate) fn begin_overlays(batch: &mut Batch) {
    batch.controls_no_later_than(batch.len());
}

#[cfg(test)]
thread_local! {
    /// Where the overlays began in the last frame `draw_app` made (tests only).
    pub(crate) static OVER_FROM: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn tier_to_quality(t: manga_platform::GlassTier) -> manga_core::model::GlassQuality {
    match t {
        manga_platform::GlassTier::Fake => manga_core::model::GlassQuality::Fast,
        manga_platform::GlassTier::Lite => manga_core::model::GlassQuality::Lite,
        manga_platform::GlassTier::Full => manga_core::model::GlassQuality::Full,
    }
}

pub fn quality_to_tier(q: manga_core::model::GlassQuality) -> manga_platform::GlassTier {
    match q {
        manga_core::model::GlassQuality::Fast => manga_platform::GlassTier::Fake,
        manga_core::model::GlassQuality::Lite => manga_platform::GlassTier::Lite,
        manga_core::model::GlassQuality::Full | manga_core::model::GlassQuality::Auto => manga_platform::GlassTier::Full,
    }
}

pub fn draw_app(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
) {
    r.glass_tier = quality_to_tier(st.effective_glass_quality());
    let modern = palette(st).round && !palette(st).square;
    let press_anim = modern;
    let down = press_anim && st.touch.active && !st.touch.moved;
    r.press = manga_platform::render::GlassPress {
        down,
        at: (st.touch.start_x + st.frame_shift(), st.touch.start_y),
        value: if press_anim { st.motion.press[0].x.clamp(0.0, 1.0) } else { 0.0 },
        scale: if press_anim { st.motion.scale[0].x } else { 1.0 },
        max_h: 90.0 * st.density,
    };
    manga_core::motion::set_frame(st.motion.reduced, manga_core::ui::page_key(&st.screen), st.scroll_y);
    manga_core::motion::set_touch(if !st.motion.reduced && st.touch.active && !st.touch.moved { Some((st.touch.start_x, st.touch.start_y)) } else { None });
    manga_core::motion::set_lens(glass_on(st));
    glass::set_round_icons(modern);
    manga_draw::batch::set_square(palette(st).square);
    st.settle_instantly();
    st.page_change_seen();
    draw_app_frame(gl, r, page_pass, batch, st);
    if st.past_end_of_subpage() {
        st.scroll_y = st.max_scroll.max(0.0);
        st.fling_vel = 0.0;
        draw_app_frame(gl, r, page_pass, batch, st);
    }
    manga_draw::batch::set_square(false);
    crate::grow::idle(st);
    st.bar_seen = !matches!(st.screen, Screen::Reader | Screen::NovelReader | Screen::Player) && (st.floating_bar() || st.rail_on() || st.desktop_sidebar_shown());
    st.press_over = if press_anim { r.pressed_glass() } else { None };
}

/// A site that asks for a browser check: one card with one action, drawn as part of the page.
pub(super) fn draw_browser_check(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let dark = matches!(st.screen, Screen::Reader | Screen::NovelReader | Screen::Player);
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

pub(super) fn draw_toast(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    crate::pages_draw::draw_message_pill(gl, r, batch, st);
}

/// The sheets, questions, lists and notices of the normal interface over the page, and the toast.
pub(crate) fn draw_overlay_pass(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, page_in_batch: bool) {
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
    if !st.big_on() && st.offline_qr.is_some() {
        crate::pages_draw::draw_offline_qr_modal(gl, r, batch, st);
    }
    if !st.big_on() && st.offline_qr_restore.is_some() {
        crate::pages_draw::draw_offline_qr_restore_modal(gl, r, batch, st);
    }
    if st.restore_dest.is_some() {
        crate::pages_draw::draw_restore_dest_dialog(gl, r, batch, st);
    }
    if !st.big_on() && st.ble_nearby.is_some() {
        crate::pages_draw::draw_ble_nearby_modal(gl, r, batch, st);
    }
    let mut over_to = batch.len();
    if st.screen == Screen::MangaDetail {
        crate::title_draw::draw_title_overlays(gl, r, batch, st);
        if st.dl_sheet().is_some() {
            over_to = batch.len();
        }
    }
    if (st.choice_menu.is_some() || st.cover_menu.is_some() || st.pop_ghost.is_some()) && !(tracking_open && st.choice_menu.is_some()) {
        crate::title_draw::draw_pop_menu(gl, r, batch, st);
    }
    crate::lib_panel_draw::draw_lib_panel(gl, r, batch, st);
    crate::title_draw::draw_dl_panel(gl, r, batch, st);
    crate::jump_draw::draw_pick_panel(gl, r, batch, st);
    draw_migrate_panel(gl, r, batch, st);
    crate::tracking_draw::draw_tracking_panel(gl, r, batch, st);
    // When the opaque full-width mobile Title Info sheet is open, collapse strictly-occluded background
    // instances inside the sheet's solid body so hidden Title Detail buttons/cards/text neither trigger
    // offscreen glass captures nor burn mobile GPU fill rate behind the opaque modal.
    if let Some(f) = st.title_info_frame().filter(|f| !f.hung && f.panel.x <= 1.0 && f.panel.w >= st.width - 1.0) {
        let r_sheet = manga_core::ui::glass_parts::SHEET_R_DP * st.density;
        let occ_top = f.panel.y + r_sheet + 2.0;
        let occ_bot = f.panel.y + f.panel.h - r_sheet - 2.0;
        if occ_bot > occ_top {
            let upto = batch.len();
            batch.map_range(0, upto, |mut i| {
                let top = i.rect[1];
                let bot = i.rect[1] + i.rect[3];
                if top >= occ_top && bot <= occ_bot && i.rect[3] > 0.0 {
                    i.rect = [0.0; 4];
                    i.color = [0.0; 4];
                    i.params = [0.0; 4];
                    i.extra = [0.0; 4];
                }
                i
            });
        }
    }
    crate::third_party_draw::draw_title_info_modal(gl, r, batch, st);
    if tracking_open && st.choice_menu.is_some() {
        crate::title_draw::draw_pop_menu(gl, r, batch, st);
    }
    crate::tracking_draw::draw_tracking_alert(gl, r, batch, st);
    let pill_from = batch.len();
    draw_toast(gl, r, batch, st);
    let pill_to = batch.len();
    crate::overlay_motion::finish(batch, st, (over_from, over_to), (pill_from, pill_to));
    crate::pick_dissolve::finish(batch, st);
    crate::page_slide::finish_with(batch, st, page_in_batch);
}

fn draw_app_frame(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    page_pass: &mut PagePass,
    batch: &mut Batch,
    st: &mut AppState,
) {
    let pal = palette(st);
    st.fit_frame();
    r.page_shift = if matches!(st.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_)) { 0.0 } else { st.frame_shift() };
    let screen = (st.window_w() as i32, st.height as i32);
    let screen_u = (st.window_w() as u32, st.height as u32);

    r.begin_frame();
    batch.clear();
    if crate::big_draw::owns_frame(st) {
        if st.big_kept_panel_over_page() {
            crate::big_draw::draw_page_behind_panel(gl, r, batch, st);
            draw_overlay_pass(gl, r, batch, st, true);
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
    if st.screen == Screen::NovelReader {
        draw_novel_reader_screen(gl, r, page_pass, batch, st, screen, screen_u);
        return;
    }
    if st.screen == Screen::Player {
        if st.desktop || st.video_as_pictures {
            manga_platform::gpu::clear(gl, screen);
            if let Some((vw, vh)) = page_pass.size(VIDEO_FRAME) {
                let vrect = fit_picture(vw, vh, st.width, st.height);
                page_pass.draw(gl, screen_u, VIDEO_FRAME, vrect, 1.0);
                if page_pass.size(SUBTITLE_FRAME).is_some() {
                    let lift = st.player_subtitle_lift(vrect.y + vrect.h);
                    // Subtitles are transparent RGBA overlays: keep alpha < 0.999 so GPU selects the alpha-blended page pipeline.
                    page_pass.draw(gl, screen_u, SUBTITLE_FRAME, Rect::new(vrect.x, vrect.y - lift, vrect.w, vrect.h), 0.998);
                }
            }
        } else {
            manga_platform::gpu::clear_transparent(gl, screen);
            let (vw, vh) = st.hw_video_size;
            let vrect = if vw > 0 && vh > 0 {
                fit_picture(vw, vh, st.width, st.height)
            } else {
                Rect::new(0.0, 0.0, st.width, st.height)
            };
            if vw > 0 && vh > 0 {
                let black = Rgba::hex(0x000000);
                if vrect.x > 0.5 {
                    let lx = vrect.x.floor();
                    let rx = (vrect.x + vrect.w).ceil();
                    batch.rect(Rect::new(0.0, 0.0, lx, st.height), black, 0.0);
                    if rx < st.width {
                        batch.rect(Rect::new(rx, 0.0, st.width - rx, st.height), black, 0.0);
                    }
                }
                if vrect.y > 0.5 {
                    let ty = vrect.y.floor();
                    let by = (vrect.y + vrect.h).ceil();
                    batch.rect(Rect::new(0.0, 0.0, st.width, ty), black, 0.0);
                    if by < st.height {
                        batch.rect(Rect::new(0.0, by, st.width, st.height - by), black, 0.0);
                    }
                }
            }
            if page_pass.size(SUBTITLE_FRAME).is_some() {
                let lift = st.player_subtitle_lift(vrect.y + vrect.h);
                let srect = if let Some([nx, ny, nw, nh]) = st.sub_overlay_rect {
                    Rect::new(
                        vrect.x + nx * vrect.w,
                        vrect.y + ny * vrect.h - lift,
                        nw * vrect.w,
                        nh * vrect.h,
                    )
                } else {
                    Rect::new(vrect.x, vrect.y - lift, vrect.w, vrect.h)
                };
                // Subtitles are transparent RGBA overlays: keep alpha < 0.999 so GPU selects the alpha-blended page pipeline.
                page_pass.draw(gl, screen_u, SUBTITLE_FRAME, srect, 0.998);
            }
        }
        draw_player_overlay(gl, r, batch, st);
        draw_hover(gl, r, batch, st);
        draw_browser_check(gl, r, batch, st);
        crate::big_draw::draw_over(gl, r, batch, st);
        r.draw_layer(gl, batch, screen, false);
        return;
    }

    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(bg(st)), 0.0);
    let used_retained = draw_screen_body(gl, r, batch, st, pal, screen);

    if st.search_morphing() {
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
    draw_overlay_pass(gl, r, batch, st, !used_retained);
    let over_to = batch.len();
    let side = st.side_frame();
    let shift = st.frame_shift();
    let right_edge = st.page_right_edge();
    if side > 0.0 || shift > 0.0 || right_edge > 0.0 {
        if shift > 0.0 {
            batch.shift_x(0, shift);
        }
        fill_gutters(batch, st, shift);
        if side > 0.0 {
            if st.desktop {
                draw_sidebar(gl, r, batch, st, st.home_tab(), side);
            } else {
                draw_glass_rail(gl, r, batch, st, st.bar_tab().unwrap_or_else(|| st.home_tab()));
            }
        }
        batch.move_to_end(over, over_to);
    }
    draw_hover(gl, r, batch, st);
    if let Some(p) = st.pressed && grey_patch_wanted(batch, st) {
        batch.rect(p, Rgba::hex(pal.text).with_alpha(0.12), wash_r(pal, st.density, p));
    }
    if st.phone_prompt.is_some() && !st.desktop {
        crate::text_dialog::draw_phone_prompt(gl, r, batch, st);
    }
    crate::big_draw::draw_over(gl, r, batch, st);
    r.draw(gl, batch, screen);
}

fn draw_screen_body(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    screen: (i32, i32),
) -> bool {
    let mut used_retained = false;
    match st.screen.clone() {
        Screen::Main(tab) => {
            if scroll_cache::try_draw_retained_main(gl, r, batch, st, pal, screen, tab) {
                used_retained = true;
            } else {
                draw_main_content(gl, r, batch, st, tab);
                if st.scroll_y > st.max_scroll.max(0.0) + 0.5 && !st.touch.active {
                    st.scroll_y = st.max_scroll.max(0.0);
                    batch.clear();
                    batch.rect(Rect::new(0.0, 0.0, st.width, st.height), Rgba::hex(bg(st)), 0.0);
                    draw_main_content(gl, r, batch, st, tab);
                }
                scroll_cache::record_main_seen(st, r, pal, tab);
            }
            if tab == MainTab::Library {
                tabs::draw_library_pinned_overlays(gl, r, batch, st);
            }
            if matches!(tab, MainTab::Library | MainTab::Updates) {
                crate::library_draw::draw_pull_spinner(batch, st);
            }
            crate::library_draw::measure_words(r, st);
            if st.floating_bar() && !st.bottom_bar_hidden_by_keyboard() {
                batch.mark_controls();
            }
            draw_main_header(gl, r, batch, st, tab);
            if tab == MainTab::Library && !st.library_flow() {
                if let Some(sync) = st.lib_sync.as_ref() {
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
            let title = st.active_source.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| st.tr("Source").into());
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
            if scroll_cache::try_draw_retained_title_classic(gl, r, batch, st, pal, screen) {
                used_retained = true;
            } else {
                draw_manga_detail(gl, r, batch, st);
                scroll_cache::record_title_seen(st, r, pal);
            }
            let title = st.detail_manga.as_ref().map(|m| m.title.clone()).unwrap_or_else(|| "Title".into());
            if st.selecting_chapters() {
                draw_selection_header(gl, r, batch, st);
            } else {
                draw_sub_header(gl, r, batch, st, &title, &[""]);
                let d = st.density;
                if pal.round {
                    let (bx, by) = rect_center(st.header_rects().boxes[0]);
                    let glass_bg = glass_over(pal, bg(st));
                    draw_refresh_icon(batch, pal, bx, by, d, glass::glass_ink(pal, false), Rgba::hex(glass_bg));
                } else {
                    draw_sync_icon(batch, st.width - 28.0 * d, st.top_ins + 27.0 * d, d, Rgba::hex(pal.accent), Rgba::hex(pal.bar));
                    if st.detail_airing_bell_shown() {
                        let (cx, cy) = (st.width - 78.0 * d, st.top_ins + 27.0 * d);
                        if st.detail_airing_bell_on() {
                            draw_tab_icon_filled_cached(gl, r, batch, MainTab::Updates, cx, cy, d, 19.0, Rgba::hex(pal.accent));
                        } else {
                            draw_tab_icon(batch, MainTab::Updates, cx, cy - 8.0 * d, d, Rgba::hex(pal.sub), false);
                        }
                    }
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
                let (bx, by) = rect_center(st.header_rects().boxes[0]);
                glass::draw_line_icon(batch, LineIcon::Trash, bx, by, 20.0 * st.density, glass::glass_ink(pal, false));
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
        Screen::TrackingLog | Screen::TrackingLinkLibrary | Screen::TrackingImport => {
            crate::tracking_draw::draw_tracking_page(gl, r, batch, st);
            let title = st.tracking_page_title();
            let word = if st.screen == Screen::TrackingLinkLibrary { st.library_header_word() } else { "" };
            draw_sub_header(gl, r, batch, st, title, &[word]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::AiringSchedule => {
            crate::third_party_draw::draw_airing_schedule(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Airing schedule"), &[st.tr("Refresh")]);
            draw_subpage_bar(gl, r, batch, st, screen);
        }
        Screen::Discover => {
            crate::third_party_draw::draw_discover(gl, r, batch, st);
            draw_sub_header(gl, r, batch, st, st.tr("Discover"), &[]);
            crate::third_party_draw::draw_discover_bar(gl, r, batch, st);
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
                let (bx, by) = rect_center(st.header_rects().boxes[0]);
                glass::draw_line_icon(batch, LineIcon::Plus, bx, by, 20.0 * d, glass::glass_ink(pal, false));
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
            draw_sub_header_with_search(gl, r, batch, st, st.tr("Migration sources"), false, false);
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
        Screen::Reader | Screen::NovelReader | Screen::Player => {}
    }
    used_retained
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

/// A list page is narrower than the room beside the sidebar, or has horizontal safe areas /
/// trailing vertical bar strip: the strips left and right of its column get the page colour and
/// (in Classic) the header band's colour and line.
fn fill_gutters(batch: &mut Batch, st: &AppState, shift: f32) {
    let pal = palette(st);
    let d = st.density;
    let ww = st.window_w();
    let hb = st.header_bottom();
    let left_end = (shift - st.pane_left()).max(0.0);
    let right = shift + st.width;
    for (x, w) in [(0.0, left_end), (right, ww - right)] {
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

/// Desktop: a light wash over the button under the mouse, and after a moment, for an icon-only
/// button, a tip saying what it does.
pub(super) fn draw_hover(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    if pal.round && !pal.square && st.animate_ui() {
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
            let in_list = st.is_more_list_spot(rect) || st.is_side_row_spot(rect);
            let rr = if in_list { rect.h * 0.5 } else { wash_r(pal, d, rect) };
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
        st.spinner_drawn = true;
    }
    let Some((tip, at)) = st.hover_tip(now) else { return };
    let ww = st.window_w();
    let em = pal.px(Role::Meta, d);
    let tw = r.measure(tip, em, ww, pal.weight(Role::Meta));
    let (bw, bh) = (tw + 20.0 * d, 28.0 * d);
    let avoid = st.tip_avoid_rects();
    let tb = manga_core::ui::tip_box(at, (bw, bh), (ww, st.height), d, &avoid);
    let (bx, by) = (tb.x, tb.y);
    let tip_a = if pal.square || !pal.round { 1.0 } else { 0.97 };
    batch.rect(Rect::new(bx, by, bw, bh), Rgba::hex(pal.tooltip).with_alpha(tip_a), pill(pal, bh));
    batch.outline(Rect::new(bx, by, bw, bh), Rgba::hex(pal.div), pill(pal, bh), 1.0 * d);
    r.text(gl, batch, tip, bx + 10.0 * d, by + 18.5 * d, em, tw + 4.0 * d, Rgba::hex(pal.text), pal.weight(Role::Meta));
}
