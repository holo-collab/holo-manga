//! Holo Manga's screens, drawn from the shared app state. Used by the phone app and the
//! desktop app alike; each gives it a GL context and passes in input.

pub mod draw_ui;
pub mod palette;
pub mod text_dialog;
mod page_slide;
pub mod big_draw;
pub(crate) mod big_parts_draw;
mod big_grid_draw;
mod big_updates_draw;
mod big_browse_draw;
mod big_title_draw;
mod big_menu_draw;
mod big_search_draw;
mod big_keyboard_draw;
pub(crate) mod loading;
#[cfg(test)]
mod loading_tests;
#[cfg(test)]
mod shared_marks_tests;
mod sheet_bar;
mod list_part;
mod tracking_draw;
mod jump_draw;
#[cfg(all(test, feature = "wgpu"))]
mod title_boards_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod jump_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod fix15_boards_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod panel_spacing_tests;
#[cfg(all(test, feature = "wgpu"))]
mod versions_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_spacing_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_title_layout_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_site_error_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_tracking_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod big_media_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod pick_page_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tio_lang_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod file_tracks_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod ext_row_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod late_rows_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod site_error_screen_tests;
mod overlay_motion;
pub(crate) mod grow;
pub(crate) mod lib_panel_draw;
pub(crate) mod glass;
pub(crate) mod media_draw;
pub(crate) mod parts;
pub(crate) mod pick_dissolve;
pub(crate) mod library_draw;
pub(crate) mod pages_draw;
pub(crate) mod title_draw;
pub(crate) mod settings_draw;
pub(crate) mod addons_draw;
pub(crate) mod stats_draw;
pub(crate) mod third_party_draw;
#[cfg(all(test, feature = "wgpu"))]
mod third_party_screen_tests;
pub mod covers;
#[cfg(all(test, feature = "wgpu"))]
mod cover_store_tests;
#[cfg(all(test, feature = "wgpu"))]
mod library_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod private_chip_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod media_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod reader_hover_tests;
#[cfg(all(test, feature = "wgpu"))]
mod pages_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod pinned_header_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod scroll_look_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod stress_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod mini_bar_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod subpage_gap_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod update_errors_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod reader_message_tests;
#[cfg(all(test, feature = "wgpu"))]
mod setup_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod title_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod desktop_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod glass_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod message_pill_screen_tests;
#[cfg(test)]
mod motion_draw_tests;
#[cfg(test)]
mod glass_lens_tests;
#[cfg(all(test, feature = "wgpu"))]
mod settings_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod addons_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod question_dim_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod torrentio_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod pop_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod overlay_order_tests;
#[cfg(all(test, feature = "wgpu"))]
mod search_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod pick_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tab_mark_contrast_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tab_mark_motion_tests;
#[cfg(all(test, feature = "wgpu"))]
mod bar_clearance_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod fold_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod wide_screen_tests;
#[cfg(test)]
mod icon_style_tests;
#[cfg(test)]
mod kit_a_tests;
#[cfg(test)]
mod filled_icon_tests;
#[cfg(all(test, feature = "wgpu"))]
mod rail_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod more_two_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod chip_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod desk2_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod desk_pinned_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod kitb_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod classic_layout_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod classic_media_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod chapter_row_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod frostless_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod corner_gap_tests;
#[cfg(all(test, feature = "wgpu"))]
mod prompt_phone_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod nested_button_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_sheet_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_boards_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_stage5_boards_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_hidden_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod tracking_pages_screen_tests;
#[cfg(all(test, feature = "wgpu"))]
mod screen_shape_tests;
#[cfg(all(test, feature = "wgpu"))]
mod truncation_tests;
#[cfg(all(test, feature = "wgpu"))]
mod desk_shape_screen_tests;
