//! Drawing for the phone Library in Modern: the column under its one-row header (switch,
//! chips, notes, Continue card, covers, the empty page), the scrolled header's frosted edge,
//! the shrunk tab bar, the tray, the pill with Stop and the hold menu. Every place comes from
//! `manga_core::ui` (see `ui_library.rs`), so a tap lands where a thing is drawn. The pill
//! is also drawn in Classic, square.

use std::fmt::Write;

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{
    badge_str, AppState, CoverAct, EmptyIcon, EmptyLayout, EmptyPage, LibNote, MainTab, TrayAct, EMPTY_TITLE, NAME_GAP_DP, NAME_LINE_DP, PRIVATE_EMPTY_TITLE,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bar_glass, bg, control_glass, draw_category_strip, draw_media_switch, draw_manga_grid, draw_tab_icon_filled_cached, glass_on};
use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::{draw_book_mark, draw_cover_thumb, wrap_two};

/// The shrunk bar's word is the board's 13 dp medium (the full bar's own words are 11).
pub(crate) const MINI_ROLE: Role = Role::Chip;

/// The strip a scrolled header washes: from the top of the screen to 30 dp under the controls.
pub(crate) fn edge_rect(st: &AppState) -> Rect {
    Rect::new(0.0, 0.0, st.width, edge_extent(st).0 * st.density)
}

/// The fade's height and its solid part in dp, for this phone's status area.
pub(crate) fn edge_extent(st: &AppState) -> (f32, f32) {
    manga_draw::glass::fade_extent(status_area(st) / st.density.max(0.01))
}

/// The status area the header's wash must cover (px): the platform's, or none (the design's numbers).
pub(crate) fn status_area(st: &AppState) -> f32 {
    if st.bands_to_screen_edges { st.top_ins } else { 0.0 }
}

/// Where the fade starts to ease, as a share of `edge_rect`'s height.
pub(crate) fn edge_solid(st: &AppState) -> f32 {
    let (h, solid) = edge_extent(st);
    solid / h
}

/// The scrolled header's edge over the covers passing under it (the mockup's 118 dp).
pub(crate) fn draw_edge(batch: &mut Batch, st: &AppState) {
    glass::draw_header_edge(batch, palette(st), edge_rect(st), edge_solid(st), st.header_bottom(), 24.0 * st.density, status_area(st), glass_on(st), bg(st), st.edge_amount());
}

/// The pinned block: while the page has moved under it, a wash behind the title row, the
/// Manga | Anime control and the chips (Frosted glass: the page behind it blurred and washed with
/// its own colour, fading out under the block's last part; off: the page colour, plain), then
/// the control and the chips themselves. Nothing is drawn behind them at rest.
pub(crate) fn draw_pinned(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let amount = st.edge_amount();
    if amount > 0.0 {
        let (x, w, pb) = (st.content_left(), st.content_width(), st.pinned_bottom());
        let page_hex = bg(st);
        let page = Rgba::hex(page_hex);
        if glass_on(st) {
            let tail = PINNED_FADE_DP * st.density;
            let tint = PINNED_TINT * amount.clamp(0.0, 1.0);
            // Smooth solid page wash + analytical cubic fade below the pinned header (no extra
            // backdrop capture pass needed during the 16 dp scroll-start transition).
            batch.rect(Rect::new(x, 0.0, w, pb), page.with_alpha(tint), 0.0);
            glass::draw_edge_fade_at(batch, x, w, pb, pb + tail, page_hex, tint);
        } else {
            batch.rect(Rect::new(x, 0.0, w, pb), page, 0.0);
        }
    }
    if st.shows_media_switch() && st.media_switch_below() {
        draw_media_switch(gl, r, batch, st);
    }
    if st.library_flow() && st.library_flow_layout().is_some_and(|f| f.chips.is_some()) {
        draw_category_strip(gl, r, batch, st);
    }
}

/// How far the frosted wash under the pinned block fades out below its last part (dp).
pub(crate) const PINNED_FADE_DP: f32 = 24.0;
/// The page colour's share over the frosted wash under the block.
const PINNED_TINT: f32 = 1.0;

/// The words the frame's bars need measured before the frosted strips are captured: the
/// shrunk bar's word and the pill's widest words. Each is measured once per change.
pub(crate) fn measure_words(r: &mut Renderer, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    if st.bar_is_mini() && st.mini_text.get().0 != st.mini_words_key_now() {
        let label = st.tr(st.mini_tab().label());
        let w = r.measure(label, pal.px(MINI_ROLE, d), 200.0 * d, pal.weight(MINI_ROLE));
        st.set_mini_words_w(w);
    }
    if let Some(s) = st.lib_sync.as_ref().filter(|_| st.library_pill_active()) {
        if st.pill_text.get().0 != st.pill_words_key_now() {
            let widest = manga_core::i18n::interpolate(st.tr("Checking {n} of {total}"), &[("n", &s.total.to_string()), ("total", &s.total.to_string())]);
            let em = pal.px(Role::Chip, d);
            let (t, a) = (r.measure(&widest, em, 400.0 * d, pal.weight(Role::Chip)), r.measure(st.tr("Stop"), em, 200.0 * d, pal.weight(Role::Button)));
            st.set_pill_words_w(st.pill_words_key_now(), t, a);
        }
    }
}

// ---- the pull ----

/// The small spinner in the gap a pull opens above the page: its ring fills as the pull nears
/// the threshold and is solid once letting go would start a check. Round in Modern, square in
/// Classic. Draws nothing, and costs nothing, while the page is at rest.
pub(crate) fn draw_pull_spinner(batch: &mut Batch, st: &AppState) {
    let shown = st.pull_shown();
    if shown <= 0.0 {
        return;
    }
    let (pal, d) = (palette(st), st.density);
    let (cx, cy) = (st.content_left() + st.content_width() * 0.5, st.pull_gap_top() + shown * 0.5);
    // It fades in as the gap opens, so it never shows half hidden.
    let appear = (shown / (32.0 * d)).min(1.0);
    let fill = st.pull_fill();
    let full = fill >= 1.0;
    // The kit's refresh form: the spokes light one by one as the page comes down, fading in with
    // the gap. (The ring is drawn as the page's own colour over the page, so it needs no disc.)
    let _ = (full, appear);
    crate::loading::draw_pull_ring(batch, pal, fill, cx, cy, crate::loading::LARGE_DP * d);
}

// ---- the column ----

/// Everything under the header: the switch, the chips, the notes, the Continue card, and the
/// covers (or the empty page).
pub(crate) fn draw_flow(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    draw_flow_inner(gl, r, batch, st, false);
}

/// Same as `draw_flow`, optionally omitting the scrolling glass switch & category chips so they
/// can be composited live on top of a GPU-resident `RetainedUi` card grid.
pub(crate) fn draw_flow_for_retained(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    draw_flow_inner(gl, r, batch, st, true);
}

/// Draws the scrolling Modern Library switch & category strip outside the retained card grid.
pub(crate) fn draw_flow_glass_overlays(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let d = st.density;
    let Some(f) = st.library_flow_layout() else { return };
    if st.top_pinned() {
        return;
    }
    if f.switch.is_some_and(|s| s.y + s.h > 0.0) {
        draw_media_switch(gl, r, batch, st);
    }
    if f.chips.is_some_and(|c| c.y + c.h + 6.0 * d > 0.0) {
        draw_category_strip(gl, r, batch, st);
    }
}

fn draw_flow_inner(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, skip_flow_glass: bool) {
    let pal = palette(st);
    let d = st.density;
    let Some(f) = st.library_flow_layout() else { return };
    let items = st.visible_library_shared();
    let top = f.grid_top;
    let view_h = (st.bottom_bar_top() - top).max(1.0);
    // Pinned, the switch and the chips are drawn with the header (see `draw_pinned`).
    let pinned = st.top_pinned();
    let total = st.lib_titles().len();
    if total == 0 {
        st.max_scroll = 0.0;
        draw_empty(gl, r, batch, st, pal);
    } else if items.is_empty() {
        st.max_scroll = 0.0;
        if let Some(p) = st.library_filtered_empty_page() {
            draw_empty_view(gl, r, batch, st, pal, &p);
        }
    } else if st.library_is_list() {
        draw_list(gl, r, batch, st, pal, &items, top, view_h);
    } else {
        let comfortable = st.library_comfortable();
        draw_manga_grid(gl, r, batch, st, &items, top, view_h, false, comfortable);
    }
    // Drawn after covers/list so notes, Continue's play button, or frosted category chips never
    // trigger a backdrop capture before the grid renders (otherwise floating bars capture empty bg).
    for (note, rect) in f.notes.iter().flatten() {
        if rect.y + rect.h > 0.0 {
            draw_note_line(gl, r, batch, st, pal, *note, *rect);
        }
    }
    if let Some(card) = f.continue_card.filter(|c| c.y + c.h > 0.0) {
        draw_continue_card(gl, r, batch, st, pal, card);
    }
    if !skip_flow_glass {
        if !pinned && f.switch.is_some_and(|s| s.y + s.h > 0.0) {
            draw_media_switch(gl, r, batch, st);
        }
        if !pinned && f.chips.is_some_and(|c| c.y + c.h + 6.0 * d > 0.0) {
            draw_category_strip(gl, r, batch, st);
        }
    }
}

/// The List display: one rounded card of rows, each with a small 2:3 cover, the name, one grey
/// line, the unread badge and (while picking) a tick. Rows come from `library_list_row`.
fn draw_list(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, items: &[manga_core::model::MangaItem], top: f32, view_h: f32) {
    let d = st.density;
    let n = items.len();
    st.max_scroll = (8.0 * d + n as f32 * manga_core::ui::LIST_ROW_DP * d + 16.0 * d - view_h).max(0.0);
    let Some(first) = st.library_list_row(0) else { return };
    let (cull_top, clip_bot) = (0.0, st.content_bottom());
    crate::parts::draw_card_clipped(batch, pal, d, Rect::new(first.row.x, first.row.y, first.row.w, n as f32 * first.row.h), (cull_top, clip_bot));
    let _ = top;
    let (nem, sem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let picking = st.selecting_titles();
    let row_h = first.row.h.max(1.0);
    let first_i = ((cull_top - first.row.y) / row_h).floor().max(0.0) as usize;
    let last_i = (((clip_bot - first.row.y) / row_h).ceil().max(0.0) as usize + 1).min(n);
    let mut vis: Vec<(usize, manga_core::ui::LibListRow)> = Vec::with_capacity(last_i.saturating_sub(first_i));
    for i in first_i..last_i {
        let Some(l) = st.library_list_row(i) else { break };
        if l.row.y + l.row.h < cull_top || l.row.y > clip_bot {
            continue;
        }
        vis.push((i, l));
    }
    // Layer 1: covers, dividers, badges, ticks
    for &(i, l) in &vis {
        let item = &items[i];
        if i > 0 {
            crate::parts::draw_card_divider_from(batch, pal, d, l.row, l.row.y, l.text_x);
        }
        let key = item.cover_key();
        if !draw_cover_thumb(r, batch, pal, l.cover, 6.0 * d, &key) {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }
        if l.badge.w > 0.0 {
            batch.rect(l.badge, Rgba::hex(0x000000).with_alpha(0.75), l.badge.h * 0.5);
        }
        if picking {
            let (cx, cy) = (l.tick.x + l.tick.w * 0.5, l.tick.y + l.tick.h * 0.5);
            crate::parts::draw_tick(batch, pal, d, cx, cy, st.title_selected(item.id));
        }
    }
    // Layer 2: titles, subtitles, badge numbers
    for &(i, l) in &vis {
        let item = &items[i];
        let ty = l.row.y + l.row.h * 0.5;
        r.text(gl, batch, &item.title, l.text_x, ty - 4.0 * d, nem, l.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        st.note_buf.clear();
        let chs = manga_core::i18n::interpolate(st.tr("{n} ch"), &[("n", &item.total_chapters.to_string())]);
        let _ = write!(st.note_buf, "{} · {chs}", st.source_display_name(item.source_id));
        r.text(gl, batch, &st.note_buf, l.text_x, ty + 17.0 * d, sem, l.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if l.badge.w > 0.0 {
            let mut buf = [0u8; 4];
            let text = manga_core::ui::badge_str(item.unread_count, &mut buf);
            let (em, weight) = (pal.px(Role::Badge, d), pal.weight(Role::Badge));
            let tw = st.cached_text_w(text, em, || r.measure(text, em, 80.0 * d, weight));
            r.text(gl, batch, text, l.badge.x + (l.badge.w - tw) * 0.5, label_baseline(l.badge.y, l.badge.h, em), em, l.badge.w, Rgba::hex(0xFFFFFF), weight);
        }
    }
}

/// One line saying why the covers are what they are: a small icon, 13 grey words, and the
/// word that undoes it at the right end.
fn draw_note_line(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, note: LibNote, rect: Rect) {
    let d = st.density;
    let col = Rgba::hex(pal.sub);
    let icon = match note {
        LibNote::Filters => LineIcon::Filter,
        LibNote::DownloadedOnly => LineIcon::PhoneDown,
    };
    glass::draw_line_icon(batch, icon, rect.x + 7.0 * d, rect.y + rect.h * 0.5, 14.0 * d, col);
    // The word that undoes it is the line's own size and weight, in the link colour.
    let (em, aem) = (pal.px(Role::Meta, d), pal.px(Role::Meta, d));
    let action = st.tr(note.action());
    let aw = st.cached_text_w(action, aem, || r.measure(action, aem, 200.0 * d, pal.weight(Role::Meta)));
    let room = (rect.w - 20.0 * d - aw - 12.0 * d).max(8.0);
    let base = label_baseline(rect.y, rect.h, em);
    match note {
        LibNote::Filters => {
            let (shown, all) = (st.visible_library_count(), st.lib_titles().len());
            st.note_buf.clear();
            st.note_buf = st.tr("Showing {shown} of {all} · filters on").replace("{shown}", &shown.to_string()).replace("{all}", &all.to_string());
            r.text(gl, batch, &st.note_buf, rect.x + 20.0 * d, base, em, room, col, pal.weight(Role::Meta));
        }
        LibNote::DownloadedOnly => {
            r.text(gl, batch, st.tr("Downloaded only is on"), rect.x + 20.0 * d, base, em, room, col, pal.weight(Role::Meta));
        }
    }
    r.text(gl, batch, action, rect.x + rect.w - aw, label_baseline(rect.y, rect.h, aem), aem, aw + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Meta));
}

/// The Continue reading card: a row card with the cover, the title, where it carries on and
/// a round play button.
pub(crate) fn draw_continue_card(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, card: Rect) {
    let d = st.density;
    let Some(play) = st.continue_play_rect() else { return };
    crate::parts::draw_card(batch, pal, d, card);
    let Some(item) = st.continue_items.first() else { return };
    let thumb = Rect::new(card.x + 16.0 * d, card.y + (card.h - manga_core::ui::CONTINUE_THUMB_H_DP * d) * 0.5, manga_core::ui::CONTINUE_THUMB_W_DP * d, manga_core::ui::CONTINUE_THUMB_H_DP * d);
    let key = item.manga.cover_key();
    if !draw_cover_thumb(r, batch, pal, thumb, gp::INNER_R_DP * d, &key) {
        let (sid, url) = (item.manga.source_id, item.manga.thumbnail_url.clone());
        st.request_cover_if_needed(sid, &key, &url);
    }
    let Some(item) = st.continue_items.first() else { return };
    let tx = thumb.x + thumb.w + 12.0 * d;
    let room = (play.x - 12.0 * d - tx).max(8.0);
    let (tb, db) = crate::parts::row_base(pal, card.h / d, 1);
    r.text(gl, batch, &item.title, tx, card.y + tb * d, pal.px(Role::RowTitle, d), room, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    r.text(gl, batch, &item.label, tx, card.y + db * d, pal.px(Role::RowDesc, d), room, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    crate::grow::flat_lenses(|| glass::draw_play_button(batch, pal, d, play));
}

/// The empty library: the shared empty page with its two buttons.
pub(crate) fn draw_empty(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let Some(e) = st.empty_library_layout() else { return };
    if st.private_view() {
        // Today's words of the private page, and its one button.
        let kind = if pal.round { ButtonKind::Primary } else { ButtonKind::Quiet };
        draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Lock, st.tr(PRIVATE_EMPTY_TITLE), "", [Some((st.tr("Restore backup"), kind)), None]);
        return;
    }
    let second = if st.other_side_count > 0 { st.empty_second_label() } else { st.tr("Restore a backup").to_string() };
    draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Book, st.tr(EMPTY_TITLE), "", [Some((st.tr("Open Browse"), ButtonKind::Primary)), Some((&second, ButtonKind::Quiet))]);
    if let Some(b) = st.library_import_button(&e) {
        let label = if cfg!(target_os = "ios") { st.tr("Import CBZ or ZIP") } else { st.tr("Choose comics folder") };
        crate::parts::draw_button(gl, r, batch, pal, st.density, b, label, ButtonKind::Quiet, false);
    }
}

/// An empty page of Updates, History or Browse, from its words and rectangles.
pub(crate) fn draw_empty_view(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, p: &EmptyPage) {
    let icon = match p.icon {
        EmptyIcon::Book => LineIcon::Book,
        EmptyIcon::Retry => LineIcon::Retry,
        EmptyIcon::Clock => LineIcon::Clock,
        EmptyIcon::Compass => LineIcon::Compass,
        EmptyIcon::Filter => LineIcon::Filter,
    };
    // The page's one main action is the kit's wide accent capsule in Modern.
    let button = p.button.as_deref().map(|b| (b, if pal.round { ButtonKind::Primary } else { ButtonKind::Quiet }));
    let second = p.second_button.as_deref().map(|b| (b, ButtonKind::Quiet));
    draw_empty_parts(gl, r, batch, st, pal, &p.layout, icon, &p.title, &p.text, [button, second]);
}

/// The one part every empty page is drawn with: a circle (Classic: a tile) with a line icon, the 17 line, the
/// grey line (at most two lines, centred) and up to two buttons, each in the rectangle
/// `EmptyLayout` gave it. Round in Modern, square in Classic.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_empty_parts(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    e: &EmptyLayout,
    icon: LineIcon,
    title: &str,
    text: &str,
    buttons: [Option<(&str, ButtonKind)>; 2],
) {
    let d = st.density;
    // The kit's empty page puts its symbol in a circle (Classic keeps its square tile).
    batch.rect(e.icon, glass::ctl_fill(pal), if pal.round { e.icon.h * 0.5 } else { 0.0 });
    glass::draw_line_icon(batch, icon, e.icon.x + e.icon.w * 0.5, e.icon.y + e.icon.h * 0.5, 28.0 * d, Rgba::hex(pal.sub));
    let cx = e.title.x + e.title.w * 0.5;
    let (tem, bem) = (pal.px(Role::SubTitle, d), pal.px(Role::Body, d));
    let tw = st.cached_text_w(title, tem, || r.measure(title, tem, e.title.w, pal.weight(Role::SubTitle)));
    r.text(gl, batch, title, cx - tw * 0.5, label_baseline(e.title.y, e.title.h, tem), tem, e.title.w, Rgba::hex(pal.text), pal.weight(Role::SubTitle));
    // The help text, centred, at most two lines of 21 (the count the layout was made from).
    let w = e.text.w;
    let text = if e.lines == 0 { "" } else { text };
    let lines = st.cover_name_lines(text, w, || wrap_two(r, text, bem, w, pal.weight(Role::Body)));
    let (first, second) = if lines.n >= 2 && (lines.split as usize) < text.len() {
        let (a, b) = text.split_at(lines.split as usize);
        (a.trim_end(), Some(b))
    } else {
        (text, None)
    };
    for (i, line) in [Some(first), second].into_iter().flatten().filter(|l| !l.is_empty()).enumerate() {
        let lw = st.cached_text_w(line, bem, || r.measure(line, bem, w, pal.weight(Role::Body)));
        r.text(gl, batch, line, cx - lw * 0.5, label_baseline(e.text.y + i as f32 * 21.0 * d, 21.0 * d, bem), bem, w, Rgba::hex(pal.sub), pal.weight(Role::Body));
    }
    for (rect, button) in [e.open, e.second].into_iter().zip(buttons) {
        if let Some((label, kind)) = button {
            crate::parts::draw_button(gl, r, batch, pal, d, rect, label, kind, false);
        }
    }
}

// ---- covers ----

/// A cover's name: 13 on up to two lines, 6 under the cover, in a fixed 34 dp box.
pub(crate) fn draw_cover_name(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, title: &str) {
    let d = st.density;
    let (em, weight) = (pal.px(Role::CoverTitle, d), pal.weight(Role::CoverTitle));
    let w = rect.w;
    let lines = st.cover_name_lines(title, w, || wrap_two(r, title, em, w, weight));
    let (top, line, col) = (rect.y + rect.h + NAME_GAP_DP * d, NAME_LINE_DP * d, Rgba::hex(pal.text));
    if lines.n >= 2 && (lines.split as usize) < title.len() {
        let (a, b) = title.split_at(lines.split as usize);
        r.text(gl, batch, a.trim_end(), rect.x, label_baseline(top, line, em), em, w, col, weight);
        r.text(gl, batch, b, rect.x, label_baseline(top + line, line, em), em, w, col, weight);
    } else {
        r.text(gl, batch, title, rect.x, label_baseline(top, line, em), em, w, col, weight);
    }
}

/// Compact's name: white on a dark fade that grows up from the cover's foot, two lines of 13
/// kept 8 dp in from the cover's sides and foot (the cover's corner is 12, so the words stay
/// clear of the curve). Modern's fade is a few stacked layers that share the cover's rounded foot;
/// Rounded bottom foot of a Modern compact cover fade (batched in the shape pass).
pub(crate) fn draw_cover_overlay_foot(batch: &mut Batch, st: &AppState, pal: &Palette, rect: Rect) {
    if pal.square {
        return;
    }
    let d = st.density;
    let bottom = rect.y + rect.h;
    let foot_top = (bottom - (2.0 * pal.r_cover * d).min(rect.h)).round();
    let foot = bottom - foot_top;
    batch.rect_tb(Rect::new(rect.x, bottom - foot, rect.w, foot), Rgba::hex(0x000000).with_alpha(COMPACT_FADE_ALPHA), 0.0, pal.r_cover * d);
}

/// Flat fade strips + title glyphs of a compact cover overlay (batched in the fast pass).
pub(crate) fn draw_cover_overlay_fade_and_text(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, title: &str) {
    let d = st.density;
    let (em, weight) = (pal.px(Role::CoverTitle, d), pal.weight(Role::CoverTitle));
    let (inset, line) = (COMPACT_INSET_DP * d, NAME_LINE_DP * d);
    let w = (rect.w - 2.0 * inset).max(1.0);
    let lines = st.cover_name_lines(title, w, || wrap_two(r, title, em, w, weight));
    let two = lines.n >= 2 && (lines.split as usize) < title.len();
    let text_h = if two { 2.0 } else { 1.0 } * line;
    let bottom = rect.y + rect.h;
    let band = text_h + 2.0 * inset;
    if pal.square {
        let band = 2.0 * line + 2.0 * inset;
        batch.rect(Rect::new(rect.x, bottom - band, rect.w, band), Rgba::hex(0x000000).with_alpha(0.62), 0.0);
    } else {
        let fade = band + COMPACT_FADE_DP * d;
        let foot_top = (bottom - (2.0 * pal.r_cover * d).min(rect.h)).round();
        let foot = bottom - foot_top;
        let reach = (fade - foot).max(1.0);
        let top_edge = (bottom - foot - reach).round().max(rect.y.round());
        let fade_h = (bottom - foot) - top_edge;
        if fade_h >= 0.5 {
            batch.fade_y(Rect::new(rect.x, top_edge, rect.w, fade_h), Rgba::hex(0x000000).with_alpha(COMPACT_FADE_ALPHA), false);
        }
    }
    let (top, col) = (bottom - inset - text_h, Rgba::hex(0xFFFFFF));
    if two {
        let (a, b) = title.split_at(lines.split as usize);
        r.text(gl, batch, a.trim_end(), rect.x + inset, label_baseline(top, line, em), em, w, col, weight);
        r.text(gl, batch, b, rect.x + inset, label_baseline(top + line, line, em), em, w, col, weight);
    } else {
        r.text(gl, batch, title, rect.x + inset, label_baseline(top, line, em), em, w, col, weight);
    }
}

/// Classic's is one flat square band.
#[allow(dead_code)]
pub(crate) fn draw_cover_overlay_name(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, title: &str) {
    draw_cover_overlay_foot(batch, st, pal, rect);
    draw_cover_overlay_fade_and_text(gl, r, batch, st, pal, rect, title);
}

/// Compact's name sits this far (dp) in from the cover's sides and foot.
pub(crate) const COMPACT_INSET_DP: f32 = 8.0;
/// The fade climbs this far (dp) above the words, from this alpha at the foot.
pub(crate) const COMPACT_FADE_DP: f32 = 16.0;
/// The shade's strength at the foot (it was five layers of 0.15, 0.56 together).
pub(crate) const COMPACT_FADE_ALPHA: f32 = 0.56;

/// Rounded pill background of the unread badge (batched in the shape pass).
pub(crate) fn draw_cover_badge_bg(r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, count: i32) {
    let d = st.density;
    let mut buf = [0u8; 4];
    let text = badge_str(count, &mut buf);
    let (em, weight) = (pal.px(Role::Badge, d), pal.weight(Role::Badge));
    let tw = st.cached_text_w(text, em, || r.measure(text, em, 80.0 * d, weight));
    let b = Rect::new(rect.x + 6.0 * d, rect.y + 6.0 * d, (tw + 12.0 * d).max(22.0 * d), 20.0 * d);
    batch.rect(b, Rgba::hex(0x000000).with_alpha(0.75), 10.0 * d);
}

/// Text label of the unread badge (batched in the fast pass).
pub(crate) fn draw_cover_badge_text(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, count: i32) {
    let d = st.density;
    let mut buf = [0u8; 4];
    let text = badge_str(count, &mut buf);
    let (em, weight) = (pal.px(Role::Badge, d), pal.weight(Role::Badge));
    let tw = st.cached_text_w(text, em, || r.measure(text, em, 80.0 * d, weight));
    let b = Rect::new(rect.x + 6.0 * d, rect.y + 6.0 * d, (tw + 12.0 * d).max(22.0 * d), 20.0 * d);
    r.text(gl, batch, text, b.x + (b.w - tw) * 0.5, label_baseline(b.y, b.h, em), em, b.w, Rgba::hex(0xFFFFFF), weight);
}

/// The unread badge: a neutral dark pill, 6 in from the corner, 20 high, "99+" past 99.
pub(crate) fn draw_cover_badge(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, count: i32) {
    draw_cover_badge_bg(r, batch, st, pal, rect, count);
    draw_cover_badge_text(gl, r, batch, st, pal, rect, count);
}

/// The tick on a cover while several are picked: filled when picked, else a ring on a dim disc.
pub(crate) fn draw_cover_tick(batch: &mut Batch, st: &AppState, pal: &Palette, cover: Rect, picked: bool) {
    let d = st.density;
    let t = st.title_tick_rect(cover);
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    if picked {
        crate::parts::draw_tick(batch, pal, d, cx, cy, true);
    } else {
        batch.rect(t, Rgba::hex(0x000000).with_alpha(0.35), t.h * 0.5);
        batch.outline(t, Rgba::hex(0xFFFFFF), t.h * 0.5, 1.5 * d);
    }
}

// ---- the header while picking ----

/// Close, title, and "Select all": the shared selection header skeleton for Library and Title.
pub(crate) fn draw_selection_bar_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, title: &str, scrolled: bool) {
    batch.mark_controls();
    let pal = palette(st);
    let d = st.density;
    let (mut fill, under) = (control_glass(st), bg(st));
    if scrolled {
        draw_edge(batch, st);
        if glass_on(st) {
            fill = Fill::Frost;
        }
    }
    let w = glass::text_capsule_words(r, pal, d, st.tr("Select all"));
    st.set_header_words_w(w);
    let h = st.header_rects();
    let close = h.lead.unwrap_or_default();
    glass::draw_capsule(batch, pal, d, close, fill, under);
    glass::draw_cross(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, glass::glass_ink(pal, false));
    glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], st.tr("Select all"), fill, under, glass::glass_ink(pal, false));
    glass::draw_header_title(gl, r, batch, pal, d, &h, title, Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
}

/// Close, "N selected" and "Select all": the skeleton of every opened page.
pub(crate) fn draw_selection_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, scrolled: bool) {
    let n = st.selected_titles_count();
    st.note_buf.clear();
    let _ = write!(st.note_buf, "{n} selected");
    draw_selection_bar_header(gl, r, batch, st, &st.note_buf, scrolled);
}

// ---- the bars ----

fn tray_icon(act: TrayAct) -> LineIcon {
    match act {
        TrayAct::Category => LineIcon::Tag,
        TrayAct::Private => LineIcon::Lock,
        TrayAct::MarkRead => LineIcon::Eye,
        TrayAct::Download => LineIcon::Down,
        TrayAct::Remove => LineIcon::Trash,
    }
}

/// The tray that takes the tab bar's place while covers are picked: five equal actions.
pub(crate) fn draw_tray(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    glass::draw_bar(batch, pal, d, st.full_bar_rect(), bar_glass(st), bg(st));
    let (rects, anime) = (st.tray_item_rects(), st.kind() == 1);
    for (rect, act) in rects.into_iter().zip(st.tray_actions()) {
        glass::draw_bar_item(gl, r, batch, pal, d, rect, st.tr(act.label(anime)), false, act == TrayAct::Remove, |b, cx, cy, col| {
            glass::draw_line_icon(b, tray_icon(act), cx, cy, 22.0 * d, col);
        });
    }
}

/// The tab bar shrunk to the current tab: its icon and its word in a pill 52 high.
pub(crate) fn draw_mini_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    measure_words(r, st);
    draw_mini_pill(gl, r, batch, st, active, st.nav_bar_rect());
}

/// The shrunk bar's circular icon-only pill at `bar`: shows only the active tab's logo, centred.
pub(crate) fn draw_mini_pill(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab, bar: Rect) {
    let pal = palette(st);
    let d = st.density;
    if st.classic_flat() {
        batch.glow(Rect::new(bar.x, bar.y + 8.0 * d, bar.w, bar.h), Rgba::hex(0x000000).with_alpha(0.45), bar.h * 0.5, 22.0 * d);
    }
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    if pal.round && !pal.square && !glass::is_dark(pal) {
        let pad = manga_core::ui::glass_parts::BAR_PAD_DP * d;
        let inset = Rect::new(bar.x + pad, bar.y + pad, (bar.w - 2.0 * pad).max(0.0), (bar.h - 2.0 * pad).max(0.0));
        batch.rect(inset, glass::chosen_capsule(pal), inset.h * 0.5);
    }
    let col = glass::glass_ink(pal, true);
    draw_tab_icon_filled_cached(gl, r, batch, active, bar.x + bar.w * 0.5, bar.y + bar.h * 0.5, d, crate::draw_ui::BAR_ICON_FILLED_DP, col);
    if st.icon_only_tabs() && active == MainTab::Updates {
        crate::draw_ui::draw_tab_badge(gl, r, batch, st, bar.x + bar.w * 0.5, bar.y + bar.h * 0.5, 1.0);
    }
}

/// "Checking 120 of 386" with Stop, floating above the bar while the library is checked.
pub(crate) fn draw_pill(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    if !st.library_pill_active() {
        return;
    }
    measure_words(r, st);
    let Some((pill, stop)) = st.library_pill_rects() else { return };
    let pal = palette(st);
    let d = st.density;
    st.note_buf.clear();
    if let Some(s) = st.lib_sync.as_ref() {
        st.note_buf.push_str(&manga_core::i18n::interpolate(st.tr("Checking {n} of {total}"), &[("n", &s.done.min(s.total).to_string()), ("total", &s.total.to_string())]));
    }
    let fill = control_glass(st);
    glass::draw_message_pill(gl, r, batch, pal, d, pill, Some(stop), &st.note_buf, st.tr("Stop"), 24.0 * d, pal.round, fill, bg(st));
    // The kit's small indicator turns where the arc icon stood.
    let ph = st.spin_phase();
    crate::draw_ui::draw_spinner(batch, pal, &mut st.indicator_drawn, ph, pill.x + 24.0 * d, pill.y + pill.h * 0.5, crate::loading::SMALL_DP * d);
}

// ---- the hold menu ----

pub(crate) fn menu_icon(act: CoverAct) -> Option<LineIcon> {
    Some(match act {
        CoverAct::Open => LineIcon::Book,
        CoverAct::Select => LineIcon::Select,
        CoverAct::MarkRead => LineIcon::Eye,
        CoverAct::DownloadUnread => LineIcon::Down,
        CoverAct::MoveToCategory => LineIcon::Tag,
        CoverAct::SwitchSource => LineIcon::Globe,
        CoverAct::Settings => LineIcon::Gear,
        CoverAct::OpenBrowser => LineIcon::Globe,
        CoverAct::TechDetails => LineIcon::Info,
        CoverAct::Remove => LineIcon::Trash,
        CoverAct::Category(_) | CoverAct::AddonDo(_) | CoverAct::AddonUseBuiltin | CoverAct::RenameCategory | CoverAct::DeleteCategory => return None,
    })
}

/// The held cover lifted at `c` with its name under it. `shadow` and `words` (0 to 1) fade its
/// shadow and its name in or out while it moves.
pub(crate) fn draw_lifted_cover(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, m: &manga_core::model::MangaItem, c: Rect, name: Rect, shadow: f32, words: f32) {
    let pal = palette(st);
    let d = st.density;
    let (down, soft, strength) = crate::glass::lifted_shadow(crate::glass::is_dark(pal));
    if !pal.square {
        batch.glow(Rect::new(c.x, c.y + down * d, c.w, c.h), Rgba::hex(0x000000).with_alpha(strength * shadow), 12.0 * d, soft * d);
    }
    let key = m.cover_key();
    if let Some(uv) = r.icon_uv(&key) {
        batch.image(c, uv, pal.r_cover * d, 1.0);
    } else {
        batch.rect(c, Rgba::hex(pal.card), pal.r_cover * d);
        draw_book_mark(batch, pal, c);
    }
    if st.settings.show_unread_badges && m.unread_count > 0 {
        draw_cover_badge(gl, r, batch, st, pal, c, m.unread_count);
    }
    if words <= 0.004 {
        return;
    }
    let l = name;
    let em = pal.px(Role::RowTitle, d);
    if pal.name_plate > 0.0 {
        // On a light page the dimmed page and the cover's shadow are too pale for white words:
        // a plate in the scrim's colour sits behind them.
        let tw = r.measure(&m.title, em, l.w, pal.weight(Role::RowTitle));
        let pad = 8.0 * d;
        batch.rect(Rect::new(l.x - pad, l.y, tw + 2.0 * pad, l.h), Rgba::hex(pal.scrim).with_alpha(pal.name_plate * words), l.h * 0.5);
    }
    let ink = Rgba::hex(pal.cover_menu_name());
    r.text(gl, batch, &m.title, l.x, label_baseline(l.y, l.h, em), em, l.w, ink.with_alpha(ink.0[3] * words), pal.weight(Role::RowTitle));
}

// Cover long-press menu is drawn through `crate::title_draw::draw_pop_menu`.

#[cfg(test)]
mod edge_tests {
    use super::*;
    use manga_core::ui::AppState;

    /// The header's fade must still be at full strength over the whole status area on a phone
    /// whose status area is taller than the design's, and reach down past the bar's row.
    #[test]
    fn the_header_fade_covers_a_tall_status_area_and_the_bar_row() {
        for (top_dp, d) in [(24.0f32, 3.0f32), (47.0, 3.0), (62.0, 3.0), (62.0, 2.0)] {
            let mut st = AppState::new(d);
            st.top_ins = top_dp * d;
            st.bands_to_screen_edges = true;
            let e = edge_rect(&st);
            assert!(e.h >= st.header_bottom(), "{top_dp} dp: the fade ends above the bar row's bottom");
            let solid_px = edge_solid(&st) * e.h;
            assert!(solid_px >= st.header_bottom() - 0.5, "{top_dp} dp: the full-strength part ({solid_px}) stops above the bar row's bottom ({})", st.header_bottom());
        }
    }
}
