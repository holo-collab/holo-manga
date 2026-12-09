//! Drawing for the phone Library in Modern: the column under its one-row header (switch,
//! chips, notes, Continue card, covers, the empty page), the scrolled header's frosted edge,
//! the shrunk tab bar, the tray, the pill with Stop and the hold menu. Every place comes from
//! `manga_core::ui` (see `ui_library.rs`), so a tap lands where a thing is drawn. The pill
//! is also drawn in Classic, square.

use std::fmt::Write;

use manga_core::ui::glass_parts as gp;
use manga_core::ui::ui_parts::{label_baseline, ButtonKind};
use manga_core::ui::{
    badge_str, AppState, CoverAct, EmptyIcon, EmptyLayout, EmptyPage, LibNote, MainTab, MenuFor, TrayAct, EMPTY_TITLE, LIBRARY_PILL_ACTION, NAME_GAP_DP, NAME_LINE_DP, PRIVATE_EMPTY_TITLE,
};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use crate::draw_ui::{bar_glass, bg, control_glass, draw_category_strip, draw_filtered_empty_state, draw_media_switch, draw_manga_grid, draw_tab_icon_filled, glass_on};
use crate::glass::{self, Fill, LineIcon};
use crate::palette::{palette, Palette, Role};
use crate::parts::{draw_book_mark, wrap_two};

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
        let page = Rgba::hex(bg(st));
        if glass_on(st) {
            // Solid down to the block's end, then 24 dp of fade.
            let h = pb + PINNED_FADE_DP * st.density;
            let (band, solid) = (Rect::new(x, 0.0, w, h), pb / h);
            // Twice, so that what is under the title and the chips is soft colour only.
            batch.frost_fade(band, page.with_alpha(amount.clamp(0.02, 1.0)), solid);
            batch.frost_fade(band, page.with_alpha(amount.clamp(0.02, 1.0)), solid);
            // And the page's own colour over it, as strong as the block is tall and easing out
            // with the wash below, so the words and chips on it stay clear of what passes under.
            let tint = PINNED_TINT * amount.clamp(0.0, 1.0);
            batch.rect(Rect::new(x, 0.0, w, pb), page.with_alpha(tint), 0.0);
            let tail = PINNED_FADE_DP * st.density;
            for i in 0..PINNED_TAIL_STEPS {
                let u = (i as f32 + 0.5) / PINNED_TAIL_STEPS as f32;
                let ease = 1.0 - u * u * (3.0 - 2.0 * u);
                batch.rect(Rect::new(x, pb + tail * i as f32 / PINNED_TAIL_STEPS as f32, w, tail / PINNED_TAIL_STEPS as f32 + 0.5), page.with_alpha(tint * ease), 0.0);
            }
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
/// The page colour's share over the frosted wash under the block, and the steps it eases out in.
const PINNED_TINT: f32 = 1.0;
const PINNED_TAIL_STEPS: usize = 24;

/// The words the frame's bars need measured before the frosted strips are captured: the
/// shrunk bar's word and the pill's widest words. Each is measured once per change.
pub(crate) fn measure_words(r: &mut Renderer, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    if st.bar_is_mini() && st.mini_text.get().0 != st.mini_words_key_now() {
        let label = st.home_tab().label();
        let w = r.measure(label, pal.px(MINI_ROLE, d), 200.0 * d, pal.weight(MINI_ROLE));
        st.set_mini_words_w(w);
    }
    if let Some(s) = st.lib_sync.as_ref().filter(|_| st.library_pill_active()) {
        if st.pill_text.get().0 != st.pill_words_key_now() {
            let mut widest = String::new();
            let _ = write!(widest, "Checking {} of {}", s.total, s.total);
            let em = pal.px(Role::Chip, d);
            let (t, a) = (r.measure(&widest, em, 400.0 * d, pal.weight(Role::Chip)), r.measure(LIBRARY_PILL_ACTION, em, 200.0 * d, pal.weight(Role::Button)));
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
    let pal = palette(st);
    let d = st.density;
    let Some(f) = st.library_flow_layout() else { return };
    let items = st.visible_library_shared();
    let top = f.grid_top;
    let view_h = (st.bottom_bar_top() - top).max(1.0);
    // Pinned, the switch and the chips are drawn with the header (see `draw_pinned`).
    let pinned = st.top_pinned();
    if !pinned && f.switch.is_some_and(|s| s.y + s.h > 0.0) {
        draw_media_switch(gl, r, batch, st);
    }
    if !pinned && f.chips.is_some_and(|c| c.y + c.h + 6.0 * d > 0.0) {
        draw_category_strip(gl, r, batch, st);
    }
    for (note, rect) in f.notes.iter().flatten() {
        if rect.y + rect.h > 0.0 {
            draw_note_line(gl, r, batch, st, pal, *note, *rect);
        }
    }
    if let Some(card) = f.continue_card.filter(|c| c.y + c.h > 0.0) {
        draw_continue_card(gl, r, batch, st, pal, card);
    }
    let total = st.lib_titles().len();
    if total == 0 {
        st.max_scroll = 0.0;
        draw_empty(gl, r, batch, st, pal);
    } else if items.is_empty() {
        st.max_scroll = 0.0;
        let (cx, cw) = (st.content_left(), st.content_width());
        // A sheet along the bottom hides the foot of the page: the words and the button stand in the part still showing.
        let room = st.lib_panel().and_then(|p| p.bar.map(|_| p.panel.y)).map_or(view_h, |y| (y - 12.0 * d - top).clamp(1.0, view_h));
        draw_filtered_empty_state(gl, r, batch, pal, cx, cw, top, room, d, total, if st.private_view() { "Private Library" } else { "Library" });
    } else if st.library_is_list() {
        draw_list(gl, r, batch, st, pal, &items, top, view_h);
    } else {
        let comfortable = st.library_comfortable();
        draw_manga_grid(gl, r, batch, st, &items, top, view_h, false, comfortable);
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
    batch.rect(Rect::new(first.row.x, first.row.y, first.row.w, n as f32 * first.row.h), Rgba::hex(pal.card), pal.r_card * d);
    let _ = top;
    let (nem, sem) = (pal.px(Role::RowTitle, d), pal.px(Role::RowDesc, d));
    let picking = st.selecting_titles();
    for (i, item) in items.iter().enumerate() {
        let Some(l) = st.library_list_row(i) else { return };
        if l.row.y + l.row.h < cull_top || l.row.y > clip_bot {
            continue;
        }
        if i > 0 {
            batch.rect(Rect::new(l.text_x, l.row.y, l.row.w - (l.text_x - l.row.x) - 16.0 * d, d), Rgba::hex(pal.div), 0.0);
        }
        batch.rect(l.cover, Rgba::hex(pal.placeholder), 6.0 * d);
        draw_book_mark(batch, pal, l.cover);
        let key = item.cover_key();
        if let Some(uv) = r.icon_uv(&key) {
            batch.image(l.cover, uv, 6.0 * d, 1.0);
        } else {
            st.request_cover_if_needed(item.source_id, &key, &item.thumbnail_url);
        }
        let ty = l.row.y + l.row.h * 0.5;
        r.text(gl, batch, &item.title, l.text_x, ty - 4.0 * d, nem, l.text_w, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
        st.note_buf.clear();
        let _ = write!(st.note_buf, "{} · {} ch", st.source_display_name(item.source_id), item.total_chapters);
        r.text(gl, batch, &st.note_buf, l.text_x, ty + 17.0 * d, sem, l.text_w, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
        if l.badge.w > 0.0 {
            let mut buf = [0u8; 4];
            let text = manga_core::ui::badge_str(item.unread_count, &mut buf);
            let (em, weight) = (pal.px(Role::Badge, d), pal.weight(Role::Badge));
            let tw = st.cached_text_w(text, em, || r.measure(text, em, 80.0 * d, weight));
            batch.rect(l.badge, Rgba::hex(0x000000).with_alpha(0.75), l.badge.h * 0.5);
            r.text(gl, batch, text, l.badge.x + (l.badge.w - tw) * 0.5, label_baseline(l.badge.y, l.badge.h, em), em, l.badge.w, Rgba::hex(0xFFFFFF), weight);
        }
        if picking {
            let (cx, cy) = (l.tick.x + l.tick.w * 0.5, l.tick.y + l.tick.h * 0.5);
            if st.title_selected(item.id) {
                glass::draw_tick(batch, pal, d, cx, cy, true);
            } else {
                batch.outline(l.tick, Rgba::hex(pal.sub), l.tick.h * 0.5, 1.5 * d);
            }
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
    let action = note.action();
    let aw = st.cached_text_w(action, aem, || r.measure(action, aem, 200.0 * d, pal.weight(Role::Meta)));
    let room = (rect.w - 20.0 * d - aw - 12.0 * d).max(8.0);
    let base = label_baseline(rect.y, rect.h, em);
    match note {
        LibNote::Filters => {
            let (shown, all) = (st.visible_library_count(), st.lib_titles().len());
            st.note_buf.clear();
            let _ = write!(st.note_buf, "Showing {shown} of {all} · filters on");
            r.text(gl, batch, &st.note_buf, rect.x + 20.0 * d, base, em, room, col, pal.weight(Role::Meta));
        }
        LibNote::DownloadedOnly => {
            r.text(gl, batch, "Downloaded only is on", rect.x + 20.0 * d, base, em, room, col, pal.weight(Role::Meta));
        }
    }
    r.text(gl, batch, action, rect.x + rect.w - aw, label_baseline(rect.y, rect.h, aem), aem, aw + 4.0 * d, Rgba::hex(pal.accent), pal.weight(Role::Meta));
}

/// The Continue reading card: a row card with the cover, the title, where it carries on and
/// a round play button.
pub(crate) fn draw_continue_card(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, card: Rect) {
    let d = st.density;
    let Some(play) = st.continue_play_rect() else { return };
    batch.rect(card, Rgba::hex(pal.card), pal.r_card * d);
    let Some(item) = st.continue_items.first() else { return };
    let thumb = Rect::new(card.x + 16.0 * d, card.y + (card.h - manga_core::ui::CONTINUE_THUMB_H_DP * d) * 0.5, manga_core::ui::CONTINUE_THUMB_W_DP * d, manga_core::ui::CONTINUE_THUMB_H_DP * d);
    batch.rect(thumb, Rgba::hex(pal.placeholder), gp::INNER_R_DP * d);
    draw_book_mark(batch, pal, thumb);
    let key = item.manga.cover_key();
    if let Some(uv) = r.icon_uv(&key) {
        batch.image(thumb, uv, gp::INNER_R_DP * d, 1.0);
    } else {
        let (sid, url) = (item.manga.source_id, item.manga.thumbnail_url.clone());
        st.request_cover_if_needed(sid, &key, &url);
    }
    let Some(item) = st.continue_items.first() else { return };
    let tx = thumb.x + thumb.w + 12.0 * d;
    let room = (play.x - 12.0 * d - tx).max(8.0);
    let (tb, db) = crate::parts::row_base(pal, card.h / d, 1);
    r.text(gl, batch, &item.title, tx, card.y + tb * d, pal.px(Role::RowTitle, d), room, Rgba::hex(pal.text), pal.weight(Role::RowTitle));
    r.text(gl, batch, &item.label, tx, card.y + db * d, pal.px(Role::RowDesc, d), room, Rgba::hex(pal.sub), pal.weight(Role::RowDesc));
    glass::draw_play_button(batch, pal, d, play);
}

/// The empty library: the shared empty page with its two buttons.
pub(crate) fn draw_empty(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette) {
    let Some(e) = st.empty_library_layout() else { return };
    if st.private_view() {
        // Today's words of the private page, and its one button.
        let kind = if pal.round { ButtonKind::Primary } else { ButtonKind::Quiet };
        draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Lock, PRIVATE_EMPTY_TITLE, "", [Some(("Restore backup", kind)), None]);
        return;
    }
    let second = if st.other_side_count > 0 { st.empty_second_label() } else { "Restore a backup".to_string() };
    draw_empty_parts(gl, r, batch, st, pal, &e, LineIcon::Book, EMPTY_TITLE, "", [Some(("Open Browse", ButtonKind::Primary)), Some((&second, ButtonKind::Quiet))]);
}

/// An empty page of Updates, History or Browse, from its words and rectangles.
pub(crate) fn draw_empty_view(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, p: &EmptyPage) {
    let icon = match p.icon {
        EmptyIcon::Book => LineIcon::Book,
        EmptyIcon::Retry => LineIcon::Retry,
        EmptyIcon::Clock => LineIcon::Clock,
        EmptyIcon::Compass => LineIcon::Compass,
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
/// Classic's is one flat square band.
pub(crate) fn draw_cover_overlay_name(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, title: &str) {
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
        batch.rect(Rect::new(rect.x, bottom - band, rect.w, band), Rgba::hex(0x000000).with_alpha(0.62), 0.0);
    } else {
        // A smooth fade: the foot (as high as two corners, so it keeps the cover's rounded foot) is the
        // full shade, and above it thin strips ease out to nothing over the fade's height. The strips
        // meet on whole pixels (no gap, no double edge), so there are no bands to see.
        let fade = band + COMPACT_FADE_DP * d;
        // (The foot's top edge is on a whole pixel too, or at one pixel to the dp a bright line shows where it meets the strips.)
        let foot_top = (bottom - (2.0 * pal.r_cover * d).min(rect.h)).round();
        let foot = bottom - foot_top;
        batch.rect_tb(Rect::new(rect.x, bottom - foot, rect.w, foot), Rgba::hex(0x000000).with_alpha(COMPACT_FADE_ALPHA), 0.0, pal.r_cover * d);
        let reach = (fade - foot).max(1.0);
        let mut upper = bottom - foot;
        for k in 0..COMPACT_FADE_STEPS {
            let top_edge = (bottom - foot - reach * (k + 1) as f32 / COMPACT_FADE_STEPS as f32).round().max(rect.y.round());
            let t = (k as f32 + 0.5) / COMPACT_FADE_STEPS as f32;
            let ease = 1.0 - t * t * (3.0 - 2.0 * t);
            if upper - top_edge >= 0.5 {
                batch.rect(Rect::new(rect.x, top_edge, rect.w, upper - top_edge), Rgba::hex(0x000000).with_alpha(COMPACT_FADE_ALPHA * ease), 0.0);
            }
            upper = top_edge;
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

/// Compact's name sits this far (dp) in from the cover's sides and foot.
pub(crate) const COMPACT_INSET_DP: f32 = 8.0;
/// The fade climbs this far (dp) above the words, in this many strips, from this alpha at the foot.
pub(crate) const COMPACT_FADE_DP: f32 = 16.0;
pub(crate) const COMPACT_FADE_STEPS: usize = 20;
/// The shade's strength at the foot (it was five layers of 0.15, 0.56 together).
pub(crate) const COMPACT_FADE_ALPHA: f32 = 0.56;

/// The unread badge: a neutral dark pill, 6 in from the corner, 20 high, "99+" past 99.
pub(crate) fn draw_cover_badge(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, pal: &Palette, rect: Rect, count: i32) {
    let d = st.density;
    let mut buf = [0u8; 4];
    let text = badge_str(count, &mut buf);
    let (em, weight) = (pal.px(Role::Badge, d), pal.weight(Role::Badge));
    let tw = st.cached_text_w(text, em, || r.measure(text, em, 80.0 * d, weight));
    let b = Rect::new(rect.x + 6.0 * d, rect.y + 6.0 * d, (tw + 12.0 * d).max(22.0 * d), 20.0 * d);
    batch.rect(b, Rgba::hex(0x000000).with_alpha(0.75), 10.0 * d);
    r.text(gl, batch, text, b.x + (b.w - tw) * 0.5, label_baseline(b.y, b.h, em), em, b.w, Rgba::hex(0xFFFFFF), weight);
}

/// The tick on a cover while several are picked: filled when picked, else a ring on a dim disc.
pub(crate) fn draw_cover_tick(batch: &mut Batch, st: &AppState, pal: &Palette, cover: Rect, picked: bool) {
    let d = st.density;
    let t = st.title_tick_rect(cover);
    let (cx, cy) = (t.x + t.w * 0.5, t.y + t.h * 0.5);
    if picked {
        glass::draw_tick(batch, pal, d, cx, cy, true);
    } else {
        batch.rect(t, Rgba::hex(0x000000).with_alpha(0.35), t.h * 0.5);
        batch.outline(t, Rgba::hex(0xFFFFFF), t.h * 0.5, 1.5 * d);
    }
}

// ---- the header while picking ----

/// Close, "N selected" and "Select all": the skeleton of every opened page.
pub(crate) fn draw_selection_header(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState, scrolled: bool) {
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
    let w = glass::text_capsule_words(r, pal, d, "Select all");
    st.set_header_words_w(w);
    let h = st.header_rects();
    let close = h.lead.unwrap_or_default();
    glass::draw_capsule(batch, pal, d, close, fill, under);
    glass::draw_cross(batch, close.x + close.w * 0.5, close.y + close.h * 0.5, d, glass::glass_ink(pal, false));
    glass::draw_text_capsule(gl, r, batch, pal, d, h.boxes[0], "Select all", fill, under, glass::glass_ink(pal, false));
    let n = st.selected_titles_count();
    st.note_buf.clear();
    let _ = write!(st.note_buf, "{n} selected");
    glass::draw_header_title(gl, r, batch, pal, d, &h, &st.note_buf, Role::SubTitle, pal.px(Role::SubTitle, d), Rgba::hex(pal.text));
}

// ---- the bars ----

fn tray_icon(act: TrayAct) -> LineIcon {
    match act {
        TrayAct::Category => LineIcon::Tag,
        TrayAct::MarkRead => LineIcon::Eye,
        TrayAct::Download => LineIcon::Down,
        TrayAct::Remove => LineIcon::Trash,
    }
}

/// The tray that takes the tab bar's place while covers are picked: four equal actions.
pub(crate) fn draw_tray(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState) {
    let pal = palette(st);
    let d = st.density;
    glass::draw_bar(batch, pal, d, st.full_bar_rect(), bar_glass(st), bg(st));
    let (rects, anime) = (st.tray_item_rects(), st.kind() == 1);
    for (rect, act) in rects.into_iter().zip(st.tray_actions()) {
        glass::draw_bar_item(gl, r, batch, pal, d, rect, act.label(anime), false, act == TrayAct::Remove, |b, cx, cy, col| {
            glass::draw_line_icon(b, tray_icon(act), cx, cy, 22.0 * d, col);
        });
    }
}

/// The tab bar shrunk to the current tab: its icon and its word in a pill 52 high.
pub(crate) fn draw_mini_bar(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab) {
    let pal = palette(st);
    let d = st.density;
    measure_words(r, st);
    draw_mini_pill(gl, r, batch, st, active, st.nav_bar_rect());
}

/// The shrunk bar's pill at `bar`: the icon and the word, the same padding at both ends.
pub(crate) fn draw_mini_pill(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, active: MainTab, bar: Rect) {
    let pal = palette(st);
    let d = st.density;
    glass::draw_bar(batch, pal, d, bar, bar_glass(st), bg(st));
    let col = glass::glass_ink(pal, true);
    draw_tab_icon_filled(batch, active, bar.x + manga_core::ui::mini_icon_cx(d), bar.y + bar.h * 0.5, d, crate::draw_ui::BAR_ICON_FILLED_DP, col);
    let em = pal.px(MINI_ROLE, d);
    r.text(gl, batch, active.label(), bar.x + manga_core::ui::mini_word_x(d), label_baseline(bar.y, bar.h, em), em, bar.w, col, pal.weight(MINI_ROLE));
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
        let _ = write!(st.note_buf, "Checking {} of {}", s.done.min(s.total), s.total);
    }
    let fill = control_glass(st);
    glass::draw_message_pill(gl, r, batch, pal, d, pill, Some(stop), &st.note_buf, LIBRARY_PILL_ACTION, 24.0 * d, pal.round, fill, bg(st));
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
        CoverAct::Remove => LineIcon::Trash,
        CoverAct::Category(_) | CoverAct::OpenBrowser | CoverAct::TechDetails | CoverAct::AddonDo(_) | CoverAct::AddonUseBuiltin | CoverAct::RenameCategory | CoverAct::DeleteCategory => return None,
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
    batch.rect(c, Rgba::hex(pal.card), pal.r_cover * d);
    draw_book_mark(batch, pal, c);
    let key = m.cover_key();
    if let Some(uv) = r.icon_uv(&key) {
        batch.image(c, uv, pal.r_cover * d, 1.0);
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

/// A held cover lifted over a dim page with its menu under it (or the category list over the
/// tray).
pub(crate) fn draw_cover_menu(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &mut AppState) {
    let pal = palette(st);
    let d = st.density;
    // Taken out while it is drawn (the badge needs the state), put back at the end.
    let Some(menu) = st.cover_menu.take() else { return };
    glass::draw_scrim(batch, pal, Rect::new(0.0, 0.0, st.width, st.height));
    let l = &menu.layout;
    if let MenuFor::Title(m) = &menu.target {
        draw_lifted_cover(gl, r, batch, st, &m.clone(), l.cover, l.name, 1.0, 1.0);
    }
    let fill = control_glass(st);
    glass::draw_menu_frame(batch, pal, d, l.menu, fill, bg(st));
    let em = pal.px(Role::RowTitle, d);
    for ((rect, act), entry) in l.items.iter().zip(&menu.entries) {
        if entry.rule_before {
            glass::draw_menu_rule(batch, pal, d, l.menu, rect.y - gp::MENU_RULE_DP * d, 1.0);
        }
        let col = if entry.danger { Rgba::hex(pal.red) } else { Rgba::hex(pal.text) };
        let mut x = rect.x + 16.0 * d;
        if let Some(icon) = menu_icon(*act) {
            glass::draw_line_icon(batch, icon, x + 10.0 * d, rect.y + rect.h * 0.5, 20.0 * d, col);
            x += 32.0 * d;
        }
        r.text(gl, batch, &entry.label, x, label_baseline(rect.y, rect.h, em), em, (rect.x + rect.w - 16.0 * d - x).max(8.0), col, pal.weight(Role::RowTitle));
        if entry.tick {
            glass::draw_check(batch, rect.x + rect.w - 16.0 * d - 9.0 * d, rect.y + rect.h * 0.5, 18.0 * d, 2.0 * d, Rgba::hex(pal.accent));
        }
    }
    st.cover_menu = Some(menu);
}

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
