//! Multi-slot LRU GPU texture pass for full-resolution manga pages & webtoon strips.
//! Supports smooth 120Hz paged RTL/LTR, dual-page spreads, and continuous vertical webtoon strips
//! with pinch-to-zoom and automatic VRAM budgeting.

use std::collections::{HashMap, HashSet};

use crate::gpu::{self, Gl};
use manga_draw::Rect;
use manga_draw::tiles::tile_rows;

#[cfg(any(target_os = "android", target_os = "ios"))]
const MAX_CACHED_PAGES: usize = 10;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const MAX_CACHED_PAGES: usize = 24;
/// Graphics memory pages may use; long strips are big, so count bytes too.
/// Mobile caps tightly to avoid 500–600 MB GPU VRAM bloat while keeping ~8–9 webtoon pages hot.
#[cfg(any(target_os = "android", target_os = "ios"))]
const MAX_CACHED_BYTES: usize = 96 << 20;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const MAX_CACHED_BYTES: usize = 384 << 20;
/// Tallest piece of a page in one texture. Long webtoon strips are cut into
/// stacked pieces this tall (or the chip's limit, if lower) and drawn together.
const TILE_ROWS: u32 = 4096;

struct PageTex {
    /// Stacked pieces, top to bottom: texture, first row, rows.
    tiles: Vec<(gpu::PageTile, u32, u32)>,
    w: u32,
    h: u32,
    last_used: u64,
}

impl PageTex {
    fn bytes(&self) -> usize {
        self.w as usize * self.h as usize * 4
    }
}

pub struct PagePass {
    pass: gpu::PageDraw,
    pages: HashMap<String, PageTex>,
    tick: u64,
    tile_rows: u32,
    protected_pages: Vec<String>,
    pending_upload_keys: HashSet<String>,
    max_pages: usize,
    max_bytes: usize,
    #[cfg(feature = "wgpu")]
    video: VideoUp,
    /// Recycled GPU `PageTile` wrappers for `holo-player`'s `OutputRing` (matched via `wgpu::Texture`
    /// identity `PartialEq`) so steady-state 24–60 FPS video playback performs zero per-frame
    /// `TextureView`/`BindGroup` allocations.
    #[cfg(feature = "wgpu")]
    video_ring_cache: Vec<gpu::PageTile>,
    /// The video's frame when it is HDR, by key: drawn as a hole the HDR window fills.
    #[cfg(feature = "wgpu")]
    hdr: Option<(String, gpu::HdrFrame)>,
    /// Where the HDR frame was drawn since `hdr_shown` was last asked.
    #[cfg(feature = "wgpu")]
    hdr_at: Option<Rect>,
    /// Raw planar YUV video frame (`NV12`/`I420`) rendered directly by GLES3 fragment shader.
    #[cfg(feature = "gl-fallback")]
    yuv: Option<(String, gpu::YuvTile)>,
}

/// The video's own upscaler (FSR or NIS, which the app runs rather than mpv): which one,
/// its pipelines once used, and what it last made, so each frame is enlarged once.
#[cfg(feature = "wgpu")]
#[derive(Default)]
struct VideoUp {
    how: Option<gpu::Upscaler>,
    up: Option<gpu::VideoUpscale>,
    /// Counts the frames shown.
    frame: u64,
    /// The frame, size and upscaler of the picture `up` holds.
    made: Option<(u64, (u32, u32), gpu::Upscaler)>,
}

impl PagePass {
    pub fn new(gl: &Gl) -> Self {
        Self::with_budget(gl, MAX_CACHED_PAGES, MAX_CACHED_BYTES)
    }

    /// A bounded cache; the reader's current page is allowed to exceed these targets.
    pub fn with_budget(gl: &Gl, max_pages: usize, max_bytes: usize) -> Self {
        Self {
            pass: gpu::PageDraw::new(gl),
            pages: HashMap::new(),
            tick: 0,
            tile_rows: TILE_ROWS.min(gpu::max_texture_size(gl)),
            protected_pages: Vec::new(),
            pending_upload_keys: HashSet::new(),
            max_pages: max_pages.max(1),
            max_bytes,
            #[cfg(feature = "wgpu")]
            video: VideoUp::default(),
            #[cfg(feature = "wgpu")]
            video_ring_cache: Vec::new(),
            #[cfg(feature = "wgpu")]
            hdr: None,
            #[cfg(feature = "wgpu")]
            hdr_at: None,
            #[cfg(feature = "gl-fallback")]
            yuv: None,
        }
    }

    /// Enlarges video frames with `how` from now on (None: plain smoothing).
    #[cfg(feature = "wgpu")]
    pub fn set_video_upscaler(&mut self, how: Option<gpu::Upscaler>) {
        if self.video.how == how {
            return;
        }
        self.video.how = how;
        self.video.made = None;
    }

    /// Protect a single reading position before handling uploads, including between frames.
    pub fn set_reader_page(&mut self, key: Option<String>) {
        self.protected_pages.clear();
        if let Some(k) = key {
            self.protected_pages.push(k);
        }
    }

    /// Protect all currently visible reader pages (e.g. both pages of a DualPage spread or the
    /// visible Webtoon strip window) from LRU eviction.
    pub fn set_reader_pages(&mut self, keys: Vec<String>) {
        self.protected_pages = keys;
    }

    fn is_protected(&self, key: &str) -> bool {
        self.protected_pages.iter().any(|k| k == key)
    }

    pub fn set_pending_upload_keys<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>) {
        self.pending_upload_keys.clear();
        for k in keys {
            self.pending_upload_keys.insert(k.to_string());
        }
    }

    pub fn clear_pending_upload_keys(&mut self) {
        self.pending_upload_keys.clear();
    }

    pub fn has(&self, key: &str) -> bool {
        self.pages.contains_key(key) || self.hdr_size(key).is_some() || self.yuv_size(key).is_some()
    }

    /// True if `key` is already uploaded to the GPU OR queued in the host's `pending_pages`
    /// upload buffer for the next frame (prevents `reconcile_reader_pictures` from re-fetching it).
    pub fn has_or_pending(&self, key: &str) -> bool {
        self.has(key) || self.pending_upload_keys.contains(key)
    }

    pub fn size(&self, key: &str) -> Option<(u32, u32)> {
        self.pages.get(key).map(|p| (p.w, p.h)).or_else(|| self.hdr_size(key)).or_else(|| self.yuv_size(key))
    }

    #[cfg(feature = "gl-fallback")]
    fn yuv_size(&self, key: &str) -> Option<(u32, u32)> {
        self.yuv.as_ref().filter(|(k, gpu::YuvTile::Gl(_))| k == key).map(|(_, gpu::YuvTile::Gl(t))| (t.w, t.h))
    }

    #[cfg(not(feature = "gl-fallback"))]
    fn yuv_size(&self, _: &str) -> Option<(u32, u32)> {
        None
    }

    #[cfg(feature = "wgpu")]
    fn hdr_size(&self, key: &str) -> Option<(u32, u32)> {
        self.hdr.as_ref().filter(|(k, _)| k == key).map(|(_, f)| (f.w, f.h))
    }

    #[cfg(not(feature = "wgpu"))]
    fn hdr_size(&self, _: &str) -> Option<(u32, u32)> {
        None
    }

    /// A video frame in HDR10 words (see `gpu::HdrFrame`), in place of an ordinary one.
    #[cfg(feature = "wgpu")]
    pub fn hdr_frame(&mut self, gl: &Gl, key: &str, w: u32, h: u32, words: &[u8]) {
        if w == 0 || h == 0 || words.len() < (w * h * 4) as usize {
            return;
        }
        if let Some(old) = self.pages.remove(key) {
            Self::delete(gl, old);
        }
        if self.hdr.as_ref().is_none_or(|(k, f)| k != key || (f.w, f.h) != (w, h)) {
            self.hdr = Some((key.to_string(), gpu::HdrFrame::new(gl, w, h)));
        }
        self.hdr.as_ref().unwrap().1.write(gl, words);
    }

    /// The HDR frame and where it was drawn, if it was drawn since the last time this
    /// was asked: for the HDR window to show it there.
    #[cfg(feature = "wgpu")]
    pub fn hdr_shown(&mut self) -> Option<(&gpu::HdrFrame, Rect)> {
        let at = self.hdr_at.take()?;
        self.hdr.as_ref().map(|(_, f)| (f, at))
    }

    pub fn upload_rgba(&mut self, gl: &Gl, key: String, w: u32, h: u32, rgba: &[u8]) {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return;
        }
        let need = w as usize * h as usize * 4;
        if !self.is_protected(&key) {
            let protected_bytes: usize = self
                .protected_pages
                .iter()
                .filter_map(|k| self.pages.get(k))
                .map(PageTex::bytes)
                .sum();
            let protected_count = self.protected_pages.iter().filter(|k| self.pages.contains_key(*k)).count();
            if protected_count > 0
                && (protected_count >= self.max_pages || protected_bytes.saturating_add(need) > self.max_bytes)
            {
                return;
            }
        }
        #[cfg(feature = "gl-fallback")]
        if self.yuv.as_ref().is_some_and(|(k, _)| k == &key)
            && let Some((_, old)) = self.yuv.take()
        {
            gpu::delete_yuv_tile(gl, old);
        }
        self.tick += 1;
        if let Some(old) = self.pages.remove(&key) {
            Self::delete(gl, old);
        }
        // Evict only unprotected pages. Protected visible pages may temporarily exceed budget together.
        while !self.pages.is_empty()
            && (self.pages.len() >= self.max_pages
                || self.pages.values().map(PageTex::bytes).sum::<usize>().saturating_add(need) > self.max_bytes)
        {
            let Some(oldest) = self
                .pages
                .iter()
                .filter(|(k, _)| !self.is_protected(k))
                .min_by_key(|(_, p)| p.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(evicted) = self.pages.remove(&oldest) {
                Self::delete(gl, evicted);
            }
        }

        let row_bytes = w as usize * 4;
        let tiles = tile_rows(h, self.tile_rows)
            .into_iter()
            .map(|(y0, rows)| {
                let from = y0 as usize * row_bytes;
                let to = from + rows as usize * row_bytes;
                (gpu::page_tile(gl, w, rows, &rgba[from..to]), y0, rows)
            })
            .collect();
        self.pages.insert(key, PageTex { tiles, w, h, last_used: self.tick });
    }

    /// Shows a video frame under `key`: the same picture written over while the size
    /// stays the same, so playing costs one copy a frame.
    pub fn video_frame(&mut self, gl: &Gl, key: &str, w: u32, h: u32, rgba: &[u8]) {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return;
        }
        #[cfg(feature = "wgpu")]
        if self.hdr.as_ref().is_some_and(|(k, _)| k == key) {
            self.hdr = None;
        }
        #[cfg(feature = "gl-fallback")]
        if self.yuv.as_ref().is_some_and(|(k, _)| k == key)
            && let Some((_, old)) = self.yuv.take()
        {
            gpu::delete_yuv_tile(gl, old);
        }
        self.tick += 1;
        match self.pages.get_mut(key) {
            Some(p) if (p.w, p.h) == (w, h) && p.tiles.len() == 1 => p.last_used = self.tick,
            _ => {
                if let Some(old) = self.pages.remove(key) {
                    Self::delete(gl, old);
                }
                let tile = gpu::frame_tile(gl, w, h);
                self.pages.insert(key.to_string(), PageTex { tiles: vec![(tile, 0, h)], w, h, last_used: self.tick });
            }
        }
        gpu::write_frame(gl, &self.pages[key].tiles[0].0, w, h, rgba);
        #[cfg(feature = "wgpu")]
        {
            self.video.frame += 1;
        }
    }

    /// Shows an already-rendered GPU video texture under `key` with zero CPU copy.
    #[cfg(feature = "wgpu")]
    pub fn video_texture(&mut self, gl: &Gl, key: &str, w: u32, h: u32, tex: wgpu::Texture) {
        if w == 0 || h == 0 {
            return;
        }
        if self.hdr.as_ref().is_some_and(|(k, _)| k == key) {
            self.hdr = None;
        }
        #[cfg(feature = "gl-fallback")]
        if self.yuv.as_ref().is_some_and(|(k, _)| k == key)
            && let Some((_, old)) = self.yuv.take()
        {
            gpu::delete_yuv_tile(gl, old);
        }
        self.tick += 1;
        if let Some(old) = self.pages.remove(key) {
            let mut old_tiles = old.tiles;
            if old_tiles.len() == 1
                && let Some((old_tile, _, _)) = old_tiles.pop()
            {
                if let Some(old_tex) = old_tile.texture() {
                    if !self.video_ring_cache.iter().any(|t| t.texture() == Some(old_tex)) {
                        if self.video_ring_cache.len() >= 4 {
                            let evicted = self.video_ring_cache.remove(0);
                            gpu::delete_tile(gl, evicted);
                        }
                        self.video_ring_cache.push(old_tile);
                    } else {
                        gpu::delete_tile(gl, old_tile);
                    }
                } else {
                    gpu::delete_tile(gl, old_tile);
                }
            } else {
                for (t, _, _) in old_tiles {
                    gpu::delete_tile(gl, t);
                }
            }
        }
        let tile = if let Some(pos) = self.video_ring_cache.iter().position(|t| t.texture() == Some(&tex)) {
            let cached = self.video_ring_cache.swap_remove(pos);
            drop(tex);
            cached
        } else {
            gpu::PageTile::from_texture(gl, tex)
        };
        self.pages.insert(key.to_string(), PageTex { tiles: vec![(tile, 0, h)], w, h, last_used: self.tick });
        self.video.frame += 1;
    }

    /// Uploads an 8-bit planar YUV (`NV12` / `I420`) video frame directly to GLES3 textures
    /// (zero CPU color conversion, 2.67× smaller upload bandwidth).
    #[cfg(feature = "gl-fallback")]
    #[allow(clippy::too_many_arguments)]
    pub fn video_yuv(
        &mut self,
        gl: &Gl,
        key: &str,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        y_stride: u32,
        uv_stride: u32,
        color_space: u8,
        full_range: bool,
        semiplanar: bool,
        y: &[u8],
        u: &[u8],
        v: &[u8],
    ) {
        if w == 0 || h == 0 || uv_w == 0 || uv_h == 0 {
            return;
        }
        if let Some(old) = self.pages.remove(key) {
            Self::delete(gl, old);
        }
        if self.hdr.as_ref().is_some_and(|(k, _)| k == key) {
            self.hdr = None;
        }
        let matches = self.yuv.as_ref().is_some_and(|(k, gpu::YuvTile::Gl(t))| {
            k == key && (t.w, t.h, t.uv_w, t.uv_h, t.semiplanar) == (w, h, uv_w, uv_h, semiplanar)
        });
        if !matches {
            if let Some((_, old)) = self.yuv.take() {
                gpu::delete_yuv_tile(gl, old);
            }
            if let Some(tile) = gpu::yuv_tile(gl, w, h, uv_w, uv_h, semiplanar) {
                self.yuv = Some((key.to_string(), tile));
            } else {
                return;
            }
        }
        if let Some((_, tile)) = self.yuv.as_mut() {
            gpu::write_yuv_frame(gl, tile, y_stride, uv_stride, color_space, full_range, y, u, v);
        }
        self.video.frame += 1;
    }

    /// Lets go of one picture.
    pub fn remove(&mut self, gl: &Gl, key: &str) {
        if let Some(p) = self.pages.remove(key) {
            Self::delete(gl, p);
        }
        #[cfg(feature = "wgpu")]
        if self.hdr.as_ref().is_some_and(|(k, _)| k == key) {
            self.hdr = None;
        }
        #[cfg(feature = "gl-fallback")]
        if self.yuv.as_ref().is_some_and(|(k, _)| k == key)
            && let Some((_, old)) = self.yuv.take()
        {
            gpu::delete_yuv_tile(gl, old);
        }
    }

    fn delete(gl: &Gl, p: PageTex) {
        for (tile, _, _) in p.tiles {
            gpu::delete_tile(gl, tile);
        }
    }

    pub fn is_empty(&self) -> bool {
        let mut empty = self.pages.is_empty();
        #[cfg(feature = "wgpu")]
        {
            empty = empty && self.hdr.is_none() && self.video.up.is_none() && self.video_ring_cache.is_empty();
        }
        #[cfg(feature = "gl-fallback")]
        {
            empty = empty && self.yuv.is_none();
        }
        empty
    }

    pub fn clear_all(&mut self, gl: &Gl) {
        for (_, p) in self.pages.drain() {
            Self::delete(gl, p);
        }
        self.protected_pages.clear();
        #[cfg(feature = "wgpu")]
        {
            self.video.up = None;
            self.video.made = None;
            self.hdr = None;
            self.hdr_at = None;
            for tile in self.video_ring_cache.drain(..) {
                gpu::delete_tile(gl, tile);
            }
        }
        #[cfg(feature = "gl-fallback")]
        if let Some((_, old)) = self.yuv.take() {
            gpu::delete_yuv_tile(gl, old);
        }
    }

    pub fn draw(&mut self, gl: &Gl, screen: (u32, u32), key: &str, dst: Rect, alpha: f32) -> bool {
        if dst.w <= 0.0 || dst.h <= 0.0 || alpha <= 0.0 {
            return false;
        }
        self.tick += 1;
        #[cfg(feature = "wgpu")]
        if self.hdr.as_ref().is_some_and(|(k, _)| k == key) {
            gl.hole(dst);
            self.hdr_at = Some(dst);
            return true;
        }
        #[cfg(feature = "gl-fallback")]
        if let Some((k, tile)) = self.yuv.as_ref()
            && k == key
        {
            self.pass.draw_yuv(gl, screen, tile, dst, alpha);
            return true;
        }
        let Some(entry) = self.pages.get_mut(key) else {
            return false;
        };
        entry.last_used = self.tick;
        #[cfg(feature = "wgpu")]
        if let Some(how) = self.video.how
            && let [(frame, _, _)] = entry.tiles.as_slice()
            && frame.is_frame()
        {
            // Enlarged only when drawn bigger than it is, and once per frame and size.
            let to = (dst.w.round() as u32, dst.h.round() as u32);
            if to.0 > entry.w || to.1 > entry.h {
                let v = &mut self.video;
                let up = v.up.get_or_insert_with(|| gpu::VideoUpscale::new(gl));
                let want = (v.frame, to, how);
                let tile = if v.made == Some(want) { up.last() } else { None };
                let tile = match tile {
                    Some(t) => t,
                    None => {
                        v.made = Some(want);
                        up.run(gl, frame, (entry.w, entry.h), to, how)
                    }
                };
                self.pass.draw(gl, screen, &[(tile, dst)], alpha);
                return true;
            }
        }
        let page_h = entry.h.max(1) as f32;
        let sh = screen.1 as f32;
        // Each piece in its own slice of the page's rectangle; skip ones off screen.
        // Fast stack path for normal 1–8 tile pages (zero per-frame heap alloc at 120 Hz).
        if entry.tiles.len() <= 8 {
            let mut stack: [Option<(&gpu::PageTile, Rect)>; 8] = [None; 8];
            let mut n = 0usize;
            for (tile, y0, rows) in &entry.tiles {
                let ty = dst.y + dst.h * (*y0 as f32 / page_h);
                let th = dst.h * (*rows as f32 / page_h);
                if ty + th >= 0.0 && ty <= sh {
                    stack[n] = Some((tile, Rect::new(dst.x, ty, dst.w, th)));
                    n += 1;
                }
            }
            if n > 0 {
                let mut slice_buf: [(&gpu::PageTile, Rect); 8] = [stack[0].unwrap(); 8];
                for i in 1..n {
                    slice_buf[i] = stack[i].unwrap();
                }
                self.pass.draw(gl, screen, &slice_buf[..n], alpha);
            }
        } else {
            let tiles: Vec<(&gpu::PageTile, Rect)> = entry
                .tiles
                .iter()
                .filter_map(|(tile, y0, rows)| {
                    let ty = dst.y + dst.h * (*y0 as f32 / page_h);
                    let th = dst.h * (*rows as f32 / page_h);
                    (ty + th >= 0.0 && ty <= sh).then_some((tile, Rect::new(dst.x, ty, dst.w, th)))
                })
                .collect();
            self.pass.draw(gl, screen, &tiles, alpha);
        }
        true
    }
}
