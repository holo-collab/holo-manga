//! GPU-driven retained scroll cache for heavy scrollable screens.
//!
//! Renders the scrollable body plus vertical overscan (`0.65 * screen_h`) into `holo-glass`'s
//! GPU-resident `RetainedUi` slot 0 so 120 Hz scrolling/flinging only updates a vertex-shader
//! `u_offset` uniform and `glScissor` — zero layout, zero text shaping/hashing, and zero VBO
//! uploads on ~11 of every 12 frames.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};

static RETAINED_HITS: AtomicU32 = AtomicU32::new(0);
static RETAINED_BUILDS: AtomicU32 = AtomicU32::new(0);
static RETAINED_MISSES: AtomicU32 = AtomicU32::new(0);

pub fn take_retained_stats() -> (u32, u32, u32) {
    (
        RETAINED_HITS.swap(0, Ordering::Relaxed),
        RETAINED_BUILDS.swap(0, Ordering::Relaxed),
        RETAINED_MISSES.swap(0, Ordering::Relaxed),
    )
}

pub(super) fn record_retained_hit() {
    RETAINED_HITS.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn record_retained_build() {
    RETAINED_BUILDS.fetch_add(1, Ordering::Relaxed);
}

use manga_core::ui::{AppState, BrowseSubTab, MainTab};
use manga_draw::batch::Batch;
use manga_draw::{Rect, Rgba};
use manga_platform::render::Renderer;

use super::{bg, draw_main_content, draw_manga_detail};
use crate::palette::Palette;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ScrollCacheKey {
    screen_tag: u8,
    kind: i32,
    w_bits: u32,
    h_bits: u32,
    d_bits: u32,
    pal_hash: u64,
    atlas_epoch: u64,
    top_pinned: bool,
    data_hash: u64,
}

struct ScrollCache {
    key: ScrollCacheKey,
    base_scroll_y: f32,
    cached_lo: f32,
    cached_hi: f32,
    max_scroll: f32,
    orig_h: f32,
    scissor: Rect,
}

thread_local! {
    static CACHE: RefCell<Option<ScrollCache>> = const { RefCell::new(None) };
    static LAST_SEEN: RefCell<Option<(ScrollCacheKey, f32)>> = const { RefCell::new(None) };
    static BODY_BATCH: RefCell<Batch> = RefCell::new(Batch::new());
}

fn hash_val<H: Hash>(h: &mut u64, v: &H) {
    struct SimpleHasher(u64);
    impl Hasher for SimpleHasher {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            let mut x = self.0;
            for &b in bytes {
                x = x.wrapping_mul(0x1000_0000_01b3) ^ u64::from(b);
            }
            self.0 = x;
        }
    }
    let mut s = SimpleHasher(*h);
    v.hash(&mut s);
    *h = s.finish();
}

fn eligible_common(st: &AppState) -> bool {
    // Bypass during interactive overlays, selection, press highlights, pull-to-refresh,
    // search morph, sidebar/desktop splits, hover, spinners, page/tab slide animations,
    // or automated text logging.
    if manga_platform::render::text_log_active() {
        return false;
    }
    if st.frame_shift() > 0.0 || st.side_frame() > 0.0 || st.page_right_edge() > 0.0 {
        return false;
    }
    if st.pressed.is_some()
        || st.hover.is_some()
        || st.search_morphing()
        || st.pull_fill() > 0.0
        || st.lib_sync.is_some()
        || st.spinner_drawn
        || st.selecting_titles()
        || st.selecting_chapters()
        || st.phone_prompt.is_some()
        || st.browser_check.is_some()
        || st.bottom_bar_hidden_by_keyboard()
        || st.modal_open()
        || st.page_slide_now(st.width).is_some()
    {
        return false;
    }
    true
}

/// Resting Modern animated frames bypass `RetainedUi` so the single settle frame after scrolling
/// renders through `batch` and captures a fresh full-page `page_slide::OLD_PAGE` snapshot.
/// Active dragging/flinging (`touch.active || needs_scroll_frame()`) still hits `RetainedUi`.
fn resting_needs_slide_snapshot(st: &AppState) -> bool {
    st.animate_ui() && !st.reduced_motion() && !st.touch.active && !st.needs_scroll_frame()
}

fn pal_fingerprint(st: &AppState, pal: &Palette) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    hash_val(&mut h, &pal.bg);
    hash_val(&mut h, &pal.card);
    hash_val(&mut h, &pal.text);
    hash_val(&mut h, &pal.accent);
    hash_val(&mut h, &pal.round);
    hash_val(&mut h, &pal.square);
    hash_val(&mut h, &(st.settings.look as u8));
    hash_val(&mut h, &(st.settings.theme_mode as u8));
    h
}

fn main_key(st: &AppState, r: &Renderer, pal: &Palette, tab: MainTab) -> Option<ScrollCacheKey> {
    let screen_tag = match tab {
        MainTab::Library => 1,
        MainTab::Updates => 2,
        MainTab::History => 3,
        MainTab::Browse if st.browse_subtab == BrowseSubTab::Sources => 4,
        MainTab::Browse if st.browse_subtab == BrowseSubTab::Extensions => 6,
        _ => return None,
    };
    let mut dh = 0xcbf2_9ce4_8422_2325u64;
    match tab {
        MainTab::Library => {
            hash_val(&mut dh, &st.library.len());
            hash_val(&mut dh, &st.private_library.len());
            hash_val(&mut dh, &st.private_unlocked);
            hash_val(&mut dh, &st.active_category);
            hash_val(&mut dh, &st.library_query);
            hash_val(&mut dh, &(st.settings.library_display as u8));
            hash_val(&mut dh, &st.settings.library_columns);
            hash_val(&mut dh, &(st.settings.library_sort as u8));
            hash_val(&mut dh, &st.settings.show_unread_badges);
            hash_val(&mut dh, &st.settings.downloaded_only);
            hash_val(&mut dh, &st.settings.incognito_mode);
            hash_val(&mut dh, &st.library_filter.unread_only);
            hash_val(&mut dh, &st.library_filter.started_only);
            hash_val(&mut dh, &st.library_filter.completed_only);
            if let Some(m) = st.library.first() {
                hash_val(&mut dh, &m.id);
                hash_val(&mut dh, &m.unread_count);
            }
            if let Some(m) = st.library.last() {
                hash_val(&mut dh, &m.id);
                hash_val(&mut dh, &m.unread_count);
            }
            hash_val(&mut dh, &st.history.first().map(|e| (e.chapter_id, e.last_page_read)));
            hash_val(&mut dh, &st.continue_items.len());
            hash_val(&mut dh, &st.continue_items.first().map(|c| (c.manga.id, c.chapter_id, c.progress.to_bits())));
        }
        MainTab::Updates => {
            hash_val(&mut dh, &st.updates.len());
            hash_val(&mut dh, &st.updates_note_cache.0);
            hash_val(&mut dh, &st.updates_query);
            hash_val(&mut dh, &st.update_errors.len());
            if let Some(u) = st.updates.first() {
                hash_val(&mut dh, &u.chapter_id);
                hash_val(&mut dh, &u.read);
                hash_val(&mut dh, &u.downloaded);
            }
            if let Some(u) = st.updates.last() {
                hash_val(&mut dh, &u.chapter_id);
                hash_val(&mut dh, &u.read);
            }
        }
        MainTab::History => {
            hash_val(&mut dh, &st.history.len());
            hash_val(&mut dh, &st.history_query);
            if let Some(e) = st.history.first() {
                hash_val(&mut dh, &e.chapter_id);
                hash_val(&mut dh, &e.last_page_read);
                hash_val(&mut dh, &e.last_read_ms);
            }
            if let Some(e) = st.history.last() {
                hash_val(&mut dh, &e.chapter_id);
                hash_val(&mut dh, &e.last_read_ms);
            }
        }
        MainTab::Browse if st.browse_subtab == BrowseSubTab::Extensions => {
            if !st.ext_installing.is_empty() || !st.ext_removing.is_empty() {
                return None;
            }
            hash_val(&mut dh, &st.repo_extensions.len());
            hash_val(&mut dh, &st.repos.len());
            hash_val(&mut dh, &st.sources.len());
            hash_val(&mut dh, &st.library.len());
            hash_val(&mut dh, &st.private_library.len());
            hash_val(&mut dh, &st.ext_query);
            hash_val(&mut dh, &st.ext_lang_filter);
            hash_val(&mut dh, &st.settings.show_nsfw_sources);
            hash_val(&mut dh, &st.settings.source_langs.len());
            hash_val(&mut dh, &st.settings.cloudflare_hosts.len());
            hash_val(&mut dh, &st.ext_meta_cache.as_ref().map(|(k, _)| *k));
            hash_val(&mut dh, &st.ext_sub_cache.0);
            hash_val(&mut dh, &st.ext_meta_cache.as_ref().map(|(_, s)| (s.filtered.len(), s.updates.len(), s.missing.len(), s.installed_count)));
            hash_val(&mut dh, &st.ext_installing.len());
            hash_val(&mut dh, &st.ext_removing.len());
        }
        MainTab::Browse => {
            hash_val(&mut dh, &st.sources.len());
            hash_val(&mut dh, &st.source_query);
            hash_val(&mut dh, &st.settings.pinned_sources.len());
            hash_val(&mut dh, &(st.browse_subtab as u8));
            if let Some(s) = st.sources.first() {
                hash_val(&mut dh, &s.id);
            }
            if let Some(s) = st.sources.last() {
                hash_val(&mut dh, &s.id);
            }
        }
        MainTab::More => return None,
    }
    Some(ScrollCacheKey {
        screen_tag,
        kind: st.kind(),
        w_bits: st.width.to_bits(),
        h_bits: st.height.to_bits(),
        d_bits: st.density.to_bits(),
        pal_hash: pal_fingerprint(st, pal),
        atlas_epoch: r.atlas_epoch(),
        top_pinned: st.top_pinned(),
        data_hash: dh,
    })
}

fn title_classic_key(st: &AppState, r: &Renderer, pal: &Palette) -> Option<ScrollCacheKey> {
    if st.title_flow_on() || st.width >= 720.0 * st.density {
        return None;
    }
    let m = st.detail_manga.as_ref()?;
    let mut dh = 0xcbf2_9ce4_8422_2325u64;
    hash_val(&mut dh, &m.id);
    hash_val(&mut dh, &m.in_library);
    hash_val(&mut dh, &st.detail_chapters.len());
    hash_val(&mut dh, &st.detail_desc_expanded);
    hash_val(&mut dh, &st.detail_chapters_asc);
    hash_val(&mut dh, &st.detail_unread_only);
    hash_val(&mut dh, &st.detail_error.is_some());
    hash_val(&mut dh, &st.downloading_chapters.len());
    hash_val(&mut dh, &st.sharpening_chapters.len());
    if let Some(c) = st.detail_chapters.first() {
        hash_val(&mut dh, &c.id);
        hash_val(&mut dh, &c.read);
        hash_val(&mut dh, &c.last_page_read);
        hash_val(&mut dh, &c.downloaded_path.len());
    }
    if let Some(c) = st.detail_chapters.last() {
        hash_val(&mut dh, &c.id);
        hash_val(&mut dh, &c.read);
    }
    Some(ScrollCacheKey {
        screen_tag: 5,
        kind: m.kind,
        w_bits: st.width.to_bits(),
        h_bits: st.height.to_bits(),
        d_bits: st.density.to_bits(),
        pal_hash: pal_fingerprint(st, pal),
        atlas_epoch: r.atlas_epoch(),
        top_pinned: false,
        data_hash: dh,
    })
}

fn bg_rgba_arr(st: &AppState) -> [f32; 4] {
    let c = Rgba::hex(bg(st));
    [c.0[0], c.0[1], c.0[2], 1.0]
}

fn capture_modern_chrome(gl: &manga_platform::Gl, r: &mut Renderer, batch: &mut Batch, st: &AppState, pal: &Palette, screen: (i32, i32)) {
    let _ = pal;
    if !super::glass_on(st) || r.glass_tier == manga_platform::GlassTier::Fake {
        return;
    }
    let mut top_h = st.header_bottom().max(st.page_top());
    if st.screen == manga_core::ui::Screen::Main(MainTab::Library) && st.library_flow() && !st.top_pinned() {
        if let Some(f) = st.library_flow_layout() {
            if let Some(sw) = f.switch.filter(|s| s.y + s.h > 0.0) {
                top_h = top_h.max(sw.y + sw.h);
            }
            if let Some(ch) = f.chips.filter(|c| c.y + c.h > 0.0) {
                top_h = top_h.max(ch.y + ch.h);
            }
        }
    }
    let bar_top = st.bottom_bar_top();
    let header = Rect::new(0.0, 0.0, st.width, (top_h + 12.0 * st.density).min(st.height));
    let bottom = Rect::new(0.0, (bar_top - 16.0 * st.density).max(0.0), st.width, (st.height - (bar_top - 16.0 * st.density).max(0.0)).max(0.0));
    r.capture_backdrop(gl, batch, screen, &[header, bottom]);
}

/// First-seen frame for a key draws immediate (exact `max_scroll` & hit rects); once a
/// subsequent frame arrives with the same key and exact `max_scroll` recorded, we build
/// the overscanned GPU `RetainedUi` buffer and serve all frames inside the overscan window
/// with zero layout, zero text hashing, and zero VBO uploads.
#[allow(clippy::too_many_arguments)]
fn try_retained_impl(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    screen: (i32, i32),
    key: ScrollCacheKey,
    clip_top: f32,
    draw_fn: impl FnOnce(&manga_platform::Gl, &mut Renderer, &mut Batch, &mut AppState),
) -> bool {
    let orig_h = st.height;
    let orig_scroll = st.scroll_y.max(0.0);
    let overscan = (0.65 * orig_h).round().max(240.0);
    let scissor = Rect::new(0.0, clip_top, st.width, (orig_h - clip_top).max(1.0));

    let hit = CACHE.with(|cell| {
        let borrow = cell.borrow();
        let Some(c) = borrow.as_ref() else { return None };
        if c.key == key
            && (c.orig_h - orig_h).abs() < 0.5
            && orig_scroll >= c.cached_lo
            && orig_scroll + orig_h <= c.cached_hi
        {
            Some((c.base_scroll_y, c.max_scroll, c.scissor))
        } else {
            None
        }
    });

    if let Some((base_scroll_y, max_scroll, sc)) = hit {
        RETAINED_HITS.fetch_add(1, Ordering::Relaxed);
        st.max_scroll = max_scroll;
        batch.clear();
        r.retained_draw(gl, 0, screen, (0.0, base_scroll_y - orig_scroll), Some(sc), Some(bg_rgba_arr(st)));
        capture_modern_chrome(gl, r, batch, st, pal, screen);
        return true;
    }

    // Only build retained overscan once we have already seen this key with an exact `max_scroll`
    // AND the user is actually scrolling/moving (avoids cold-start overscan cost & keeps static
    // screen-test geometry 100% bit-exact!).
    let known_max = LAST_SEEN.with(|c| {
        c.borrow().and_then(|(k, m)| (k == key).then_some(m))
    });
    let Some(exact_max) = known_max.filter(|&m| m > 1.0 && (st.needs_scroll_frame() || st.scroll_y > 0.5)) else {
        RETAINED_MISSES.fetch_add(1, Ordering::Relaxed);
        // Immediate draw this frame; record exact `max_scroll` afterwards via `record_seen`.
        return false;
    };
    RETAINED_BUILDS.fetch_add(1, Ordering::Relaxed);

    let base_scroll_y = (orig_scroll - overscan).max(0.0);
    let extra_h = (orig_scroll - base_scroll_y) + overscan;
    let saved_scroll = st.scroll_y;
    let saved_max = st.max_scroll;
    let epoch_before = r.atlas_epoch();
    let mut drew_spinner = false;

    BODY_BATCH.with(|bcell| {
        let mut body = bcell.borrow_mut();
        body.clear();
        st.scroll_y = base_scroll_y;
        st.height = orig_h + extra_h;
        draw_fn(gl, r, &mut body, st);
        drew_spinner = st.spinner_drawn;
        st.scroll_y = saved_scroll;
        st.height = orig_h;
        if !drew_spinner {
            r.retained_upload(gl, 0, &body);
        }
    });

    if drew_spinner {
        st.max_scroll = saved_max;
        CACHE.with(|c| *c.borrow_mut() = None);
        return false;
    }

    st.max_scroll = exact_max;
    if r.atlas_epoch() == epoch_before && !r.wants_redraw() {
        CACHE.with(|c| {
            *c.borrow_mut() = Some(ScrollCache {
                key,
                base_scroll_y,
                cached_lo: base_scroll_y,
                cached_hi: base_scroll_y + orig_h + extra_h,
                max_scroll: exact_max,
                orig_h,
                scissor,
            });
        });
    } else {
        CACHE.with(|c| *c.borrow_mut() = None);
    }

    batch.clear();
    r.retained_draw(gl, 0, screen, (0.0, base_scroll_y - orig_scroll), Some(scissor), Some(bg_rgba_arr(st)));
    capture_modern_chrome(gl, r, batch, st, pal, screen);
    true
}

/// Attempts to draw the scrollable main tab body via GPU-resident `RetainedUi` slot 0.
pub(super) fn try_draw_retained_main(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    screen: (i32, i32),
    tab: MainTab,
) -> bool {
    if !eligible_common(st) || resting_needs_slide_snapshot(st) || (st.scroll_y > st.max_scroll.max(0.0) + 0.5 && !st.touch.active) {
        return false;
    }
    let Some(key) = main_key(st, r, pal, tab) else {
        return false;
    };
    let modern_flow = tab == MainTab::Library && st.library_flow() && !st.top_pinned() && super::glass_on(st);
    let clip_top = if st.rows_under_header() { 0.0 } else { st.page_top() };
    let drew = try_retained_impl(gl, r, batch, st, pal, screen, key, clip_top, |gl, r, b, st| {
        if modern_flow {
            crate::library_draw::draw_flow_for_retained(gl, r, b, st);
        } else {
            draw_main_content(gl, r, b, st, tab);
        }
    });
    if drew && modern_flow {
        crate::library_draw::draw_flow_glass_overlays(gl, r, batch, st);
    }
    drew
}

/// Records the exact `max_scroll` computed by an immediate main-tab draw so the next scroll frame
/// can safely cache into GPU `RetainedUi`.
pub(super) fn record_main_seen(st: &AppState, r: &Renderer, pal: &Palette, tab: MainTab) {
    if !eligible_common(st) {
        return;
    }
    if let Some(key) = main_key(st, r, pal, tab) {
        LAST_SEEN.with(|c| *c.borrow_mut() = Some((key, st.max_scroll)));
    }
}

/// Attempts to draw Classic Title Details scrollable body via GPU-resident `RetainedUi` slot 0.
pub(super) fn try_draw_retained_title_classic(
    gl: &manga_platform::Gl,
    r: &mut Renderer,
    batch: &mut Batch,
    st: &mut AppState,
    pal: &Palette,
    screen: (i32, i32),
) -> bool {
    if !eligible_common(st) || resting_needs_slide_snapshot(st) || st.scroll_y < 1.0 {
        return false;
    }
    let Some(key) = title_classic_key(st, r, pal) else {
        return false;
    };
    let clip_top = st.header_bottom();
    try_retained_impl(gl, r, batch, st, pal, screen, key, clip_top, |gl, r, b, st| {
        draw_manga_detail(gl, r, b, st);
    })
}

/// Records the exact `max_scroll` computed by an immediate Classic Title Details draw.
pub(super) fn record_title_seen(st: &AppState, r: &Renderer, pal: &Palette) {
    if !eligible_common(st) {
        return;
    }
    if let Some(key) = title_classic_key(st, r, pal) {
        LAST_SEEN.with(|c| *c.borrow_mut() = Some((key, st.max_scroll)));
    }
}
