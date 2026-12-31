//! The reader's settings: one button in the top bar opens a list with every reading mode
//! (for this series), "Use for every series", and switches for sharpening and keeping the
//! screen on. The list sits along the bottom, where a thumb reaches.

use super::*;

/// One line in the reader's settings list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRow {
    GroupLayout,
    Mode(ReaderMode),
    MakeDefault,
    GroupDisplay,
    Sharpen,
    KeepAwake,
    SavePage,
    CropPage,
    AllSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropHandle {
    Move,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    NewBox,
}

#[derive(Clone, Debug)]
pub struct ReaderCropState {
    pub page_idx: usize,
    /// Full page rectangle in screen pixels.
    pub page_rect: Rect,
    /// Allowed interactive bounds (intersection of `page_rect` and screen).
    pub visible_rect: Rect,
    /// Active crop rectangle in screen pixels.
    pub box_rect: Rect,
    pub drag_handle: Option<CropHandle>,
    pub drag_start_x: f32,
    pub drag_start_y: f32,
    pub drag_start_box: Rect,
}

#[derive(Clone, Copy, Debug)]
pub struct CropBarRects {
    pub bar: Rect,
    pub cancel: Rect,
    pub reset: Rect,
    pub save: Rect,
}

const MODES: [ReaderMode; 4] = [ReaderMode::Rtl, ReaderMode::Ltr, ReaderMode::Webtoon, ReaderMode::DualPage];

impl AppState {
    /// The settings button at the right end of the reader's top bar.
    pub fn reader_settings_button(&self) -> Rect {
        self.reader_top_buttons(false).settings
    }

    fn reader_sheet_rows_list(&self) -> Vec<SheetRow> {
        let Some(r) = self.reader.as_ref() else { return Vec::new() };
        let mut rows: Vec<SheetRow> = vec![SheetRow::GroupLayout];
        rows.extend(MODES.iter().map(|&m| SheetRow::Mode(m)));
        if r.mode != self.settings.default_reader_mode {
            rows.push(SheetRow::MakeDefault);
        }
        rows.push(SheetRow::GroupDisplay);
        if !self.platform_lacks.contains(&crate::ui::Lacks::PageSharpening) {
            rows.push(SheetRow::Sharpen);
        }
        rows.push(SheetRow::KeepAwake);
        if r.pages.get(r.current_page).is_some() {
            rows.push(SheetRow::SavePage);
            rows.push(SheetRow::CropPage);
        }
        rows.push(SheetRow::AllSettings);
        rows
    }

    fn sheet_row_h_raw(&self, row: SheetRow) -> f32 {
        (match row {
            SheetRow::GroupLayout | SheetRow::GroupDisplay => 30.0,
            SheetRow::MakeDefault => 48.0,
            SheetRow::SavePage | SheetRow::CropPage | SheetRow::AllSettings => 52.0,
            _ => 56.0,
        }) * self.density
    }

    /// On a short computer window, scales row heights slightly so the popover clears the bottom
    /// bar with every row visible and reachable.
    fn reader_sheet_row_scale(&self) -> f32 {
        if !self.desktop {
            return 1.0;
        }
        let d = self.density;
        let head = self.reader_sheet_head();
        let rows_sum: f32 = self.reader_sheet_rows_list().iter().map(|&r| self.sheet_row_h_raw(r)).sum();
        if rows_sum <= 0.0 {
            return 1.0;
        }
        let b = self.reader_settings_button();
        let top = b.y + b.h + 8.0 * d;
        let avail_rows = self.reader_bottom_bar().y - 8.0 * d - top - head - 20.0 * d;
        if avail_rows >= rows_sum { 1.0 } else { (avail_rows / rows_sum).clamp(0.65, 1.0) }
    }

    fn sheet_row_h(&self, row: SheetRow) -> f32 {
        self.sheet_row_h_raw(row) * self.reader_sheet_row_scale()
    }

    /// The whole list's panel, title included.
    /// The height of the sheet's header: Modern's is the kit's (grabber, round X, title), Classic's
    /// one line of words.
    pub fn reader_sheet_head(&self) -> f32 {
        if self.modern() { glass_parts::SHEET_BAR_DP * self.density } else { 44.0 * self.density }
    }

    /// The header's parts in Modern (the round X closes the sheet).
    pub fn reader_sheet_bar(&self) -> glass_parts::SheetBar {
        let mut bar = glass_parts::sheet_bar(self.reader_sheet_rect(), self.density);
        if self.desktop {
            // No drag handle on a computer: nothing there drags.
            bar.grab.w = 0.0;
        }
        bar
    }

    fn reader_sheet_natural_h(&self) -> f32 {
        let d = self.density;
        let rows = self.reader_sheet_rows_list();
        self.reader_sheet_head() + rows.iter().map(|&r| self.sheet_row_h(r)).sum::<f32>() + 12.0 * d + 8.0 * d
    }

    pub fn reader_sheet_rect(&self) -> Rect {
        let d = self.density;
        let nat_h = self.reader_sheet_natural_h();
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let w = (avail - 16.0 * d).min(440.0 * d);
        if self.desktop {
            // A computer's panel hangs from the settings button, its right edge on the button's.
            let b = self.reader_settings_button();
            let x = (b.x + b.w - w).clamp(8.0 * d, (self.width - w - 8.0 * d).max(8.0 * d));
            let y = b.y + b.h + 8.0 * d;
            let max_h = (self.height - self.bot_ins - 8.0 * d - y).max(self.reader_sheet_head() + 44.0 * d);
            return Rect::new(x, y, w, nat_h.min(max_h));
        }
        let bottom = self.height - self.bot_ins - 8.0 * d;
        let max_h = (bottom - (self.top_ins + 8.0 * d)).max(self.reader_sheet_head() + 44.0 * d);
        let h = nat_h.min(max_h);
        let drag = self.sheet_drag_offset(ModalKind::ReaderSheet);
        Rect::new(self.left_ins + (avail - w) * 0.5, bottom - h + drag, w, h)
    }

    pub fn reader_sheet_max_scroll(&self) -> f32 {
        (self.reader_sheet_natural_h() - self.reader_sheet_rect().h).max(0.0)
    }

    pub fn reader_sheet_list_bounds(&self) -> (f32, f32) {
        let p = self.reader_sheet_rect();
        let d = self.density;
        (p.y + self.reader_sheet_head(), p.y + p.h - 8.0 * d)
    }

    /// Group labels separate the controls. Only the action footer needs a divider.
    pub fn reader_sheet_gap_before(&self, row: SheetRow) -> bool {
        let has_save = self.reader.as_ref().is_some_and(|r| r.pages.get(r.current_page).is_some());
        if has_save { row == SheetRow::SavePage } else { row == SheetRow::AllSettings }
    }

    pub fn reader_sheet_rows(&self) -> Vec<(Rect, SheetRow)> {
        let d = self.density;
        let p = self.reader_sheet_rect();
        let scroll = self.reader_sheet_scroll.clamp(0.0, self.reader_sheet_max_scroll());
        let mut y = p.y + self.reader_sheet_head() - scroll;
        let mut out = Vec::new();
        for row in self.reader_sheet_rows_list() {
            if self.reader_sheet_gap_before(row) {
                y += 12.0 * d;
            }
            let h = self.sheet_row_h(row);
            out.push((Rect::new(p.x, y, p.w, h), row));
            y += h;
        }
        out
    }

    pub fn open_reader_settings(&mut self) {
        self.reader_sheet_open = true;
        self.reader_sheet_scroll = 0.0;
    }

    /// A tap anywhere while the list is open: a line does its thing, outside closes it.
    pub(crate) fn reader_sheet_tap(&mut self, x: f32, y: f32, db: &MangaDb) {
        if !self.reader_sheet_rect().contains(x, y) || (self.modern() && self.reader_sheet_bar().close.contains(x, y)) {
            self.reader_sheet_open = false;
            return;
        }
        let (top, foot) = self.reader_sheet_list_bounds();
        if y < top || y > foot {
            return;
        }
        let Some(row) = self.reader_sheet_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, r)| r) else {
            return;
        };
        match row {
            SheetRow::GroupLayout | SheetRow::GroupDisplay => {}
            SheetRow::Mode(m) => self.set_reader_mode(m, db),
            SheetRow::MakeDefault => {
                let Some(m) = self.reader.as_ref().map(|r| r.mode) else { return };
                self.settings.default_reader_mode = m;
                let _ = db.save_settings(&self.settings);
                self.toast(crate::i18n::interpolate(self.tr("New series now open in {mode}"), &[("mode", self.tr(m.label()))]));
            }
            SheetRow::Sharpen => self.toggle_npu_upscale(db),
            SheetRow::KeepAwake => {
                self.settings.keep_screen_on = !self.settings.keep_screen_on;
                let _ = db.save_settings(&self.settings);
                self.cmds.push(AppCmd::SetKeepScreenOn(self.settings.keep_screen_on));
            }
            SheetRow::SavePage => {
                self.reader_sheet_open = false;
                self.save_current_reader_page();
            }
            SheetRow::CropPage => {
                self.reader_sheet_open = false;
                self.open_reader_crop();
            }
            SheetRow::AllSettings => {
                self.reader_sheet_open = false;
                self.push_screen(Screen::SettingsSub(SettingsSection::Reader));
            }
        }
    }

    /// Builds a filesystem-safe filename stem (`{prefix}_p{page:03}`) for a saved reader page.
    pub fn page_save_name(title: &str, chapter: &str, page_num_1based: usize) -> String {
        fn clean_part(s: &str) -> String {
            let mut out = String::new();
            let mut prev_sep = false;
            for ch in s.chars() {
                let illegal = ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
                if illegal || ch.is_whitespace() {
                    if !prev_sep && !out.is_empty() {
                        out.push('_');
                    }
                    prev_sep = true;
                } else {
                    out.push(ch);
                    prev_sep = false;
                }
            }
            out.trim_matches(|c: char| c == '.' || c == '_' || c.is_whitespace()).to_string()
        }
        let t = clean_part(title);
        let c = clean_part(chapter);
        let combined = match (t.is_empty(), c.is_empty()) {
            (false, false) => format!("{t}_{c}"),
            (false, true) => t,
            (true, false) => c,
            (true, true) => String::new(),
        };
        let mut prefix: String = combined.chars().take(80).collect();
        prefix = prefix.trim_matches(|ch: char| ch == '.' || ch == '_').to_string();
        if prefix.is_empty() {
            prefix = "holo_manga".to_string();
        }
        format!("{prefix}_p{:03}", page_num_1based.max(1))
    }

    /// Emits `AppCmd::SavePageImage` for the reader's current page (or toasts if none is open).
    pub fn save_current_reader_page(&mut self) {
        let Some(r) = self.reader.as_ref() else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let Some(p) = r.pages.get(r.current_page) else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let chapter = r.chapter().map(|c| c.name.as_str()).unwrap_or("");
        let suggested_name = Self::page_save_name(&r.manga.title, chapter, r.current_page + 1);
        self.cmds.push(AppCmd::SavePageImage {
            source_id: r.manga.source_id,
            page_index: r.current_page as i32,
            page_url: p.url.clone(),
            image_url: p.image_url.clone(),
            suggested_name,
            crop: None,
        });
    }

    /// Computes the active page's on-screen `(page_idx, page_rect)` using the same transform as the renderer.
    pub fn reader_current_page_rect(&self) -> Option<(usize, Rect)> {
        let r = self.reader.as_ref()?;
        let idx = r.current_page;
        if idx >= r.pages.len() {
            return None;
        }
        let (w, h) = (self.width.max(1.0), self.height.max(1.0));
        let (pw, ph) = r.page_sizes.get(&idx).copied().unwrap_or((1080, 1600));
        let dual_active = self.is_dual_page_active();
        let rect = if r.mode == ReaderMode::Webtoon {
            let disp_w = w * r.zoom;
            let mut cur_y = 0.0f32;
            for i in 0..idx {
                let (iw, ih) = r.page_sizes.get(&i).copied().unwrap_or((1080, 1600));
                cur_y += disp_w * (ih as f32 / iw.max(1) as f32);
            }
            let disp_h = disp_w * (ph as f32 / pw.max(1) as f32);
            let dx = (w - disp_w) * 0.5 + r.pan_x;
            let dy = cur_y - r.strip_scroll + r.strip_pull_top;
            Rect::new(dx, dy, disp_w, disp_h)
        } else if dual_active {
            let half_w = w * 0.5;
            let is_rtl = r.mode != ReaderMode::Ltr;
            let scale = (half_w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
            let (dw, dh) = (pw as f32 * scale, ph as f32 * scale);
            let dx = if is_rtl { half_w + r.pan_x } else { half_w - dw + r.pan_x };
            let dy = (h - dh) * 0.5 + r.pan_y;
            Rect::new(dx, dy, dw, dh)
        } else {
            let scale = (w / pw.max(1) as f32).min(h / ph.max(1) as f32) * r.zoom;
            let (dw, dh) = (pw as f32 * scale, ph as f32 * scale);
            let dx = (w - dw) * 0.5 + r.pan_x;
            let dy = (h - dh) * 0.5 + r.pan_y;
            Rect::new(dx, dy, dw, dh)
        };
        Some((idx, rect))
    }

    fn intersect_rect(a: Rect, b: Rect) -> Rect {
        let x0 = a.x.max(b.x);
        let y0 = a.y.max(b.y);
        let x1 = (a.x + a.w).min(b.x + b.w);
        let y1 = (a.y + a.h).min(b.y + b.h);
        Rect::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0))
    }

    /// Enters interactive manga panel crop mode for the currently displayed page.
    pub fn open_reader_crop(&mut self) {
        let Some((page_idx, page_rect)) = self.reader_current_page_rect() else {
            self.toast(self.tr("No page to save"));
            return;
        };
        if let Some(r) = self.reader.as_mut() {
            r.hud_visible = false;
        }
        let d = self.density;
        let bar = self.reader_crop_bar();
        let screen_safe = Rect::new(
            self.left_ins,
            self.top_ins,
            (self.width - self.left_ins - self.right_ins).max(1.0),
            (bar.bar.y - 8.0 * d - self.top_ins).max(40.0 * d),
        );
        let visible_rect = Self::intersect_rect(page_rect, screen_safe);
        let inset_x = (visible_rect.w * 0.10).min(28.0 * d);
        let inset_y = (visible_rect.h * 0.12).min(36.0 * d);
        let box_rect = Rect::new(
            visible_rect.x + inset_x,
            visible_rect.y + inset_y,
            (visible_rect.w - 2.0 * inset_x).max(40.0 * d).min(visible_rect.w),
            (visible_rect.h - 2.0 * inset_y).max(40.0 * d).min(visible_rect.h),
        );
        self.reader_crop = Some(ReaderCropState {
            page_idx,
            page_rect,
            visible_rect,
            box_rect,
            drag_handle: None,
            drag_start_x: 0.0,
            drag_start_y: 0.0,
            drag_start_box: box_rect,
        });
        self.needs_redraw = true;
    }

    pub fn close_reader_crop(&mut self) {
        if self.reader_crop.take().is_some() {
            self.needs_redraw = true;
        }
    }

    /// Bottom floating action bar for crop mode: `Cancel`, `Reset`, `Save`.
    pub fn reader_crop_bar(&self) -> CropBarRects {
        let d = self.density;
        let avail = (self.width - self.left_ins - self.right_ins).max(1.0);
        let bar_w = (avail - 24.0 * d).min(360.0 * d).max(240.0 * d);
        let bar_h = 56.0 * d;
        let bar_x = self.left_ins + (avail - bar_w) * 0.5;
        let bar_y = self.height - self.bot_ins - 14.0 * d - bar_h;
        let bar = Rect::new(bar_x, bar_y, bar_w, bar_h);
        let pad = 8.0 * d;
        let gap = 8.0 * d;
        let btn_h = bar_h - 2.0 * pad;
        let btn_w = ((bar_w - 2.0 * pad - 2.0 * gap) / 3.0).max(52.0 * d);
        let cancel = Rect::new(bar_x + pad, bar_y + pad, btn_w, btn_h);
        let reset = Rect::new(cancel.x + btn_w + gap, bar_y + pad, btn_w, btn_h);
        let save = Rect::new(reset.x + btn_w + gap, bar_y + pad, btn_w, btn_h);
        CropBarRects { bar, cancel, reset, save }
    }

    /// Handles touch/pointer input while crop mode is active (`kind`: 0 down, 1 move, 2 up, 3 cancel).
    pub(crate) fn reader_crop_touch(&mut self, kind: i32, x: f32, y: f32) {
        let bar = self.reader_crop_bar();
        let d = self.density;
        if kind == 3 {
            if let Some(c) = self.reader_crop.as_mut() {
                c.drag_handle = None;
            }
            return;
        }
        if kind == 0 {
            if bar.bar.contains(x, y) {
                if let Some(c) = self.reader_crop.as_mut() {
                    c.drag_handle = None;
                    c.drag_start_x = x;
                    c.drag_start_y = y;
                }
                return;
            }
            let Some(c) = self.reader_crop.as_mut() else { return };
            let b = c.box_rect;
            let hit_r = 28.0 * d;
            let near = |cx: f32, cy: f32| (x - cx).hypot(y - cy) <= hit_r;
            let handle = if near(b.x, b.y) {
                CropHandle::TopLeft
            } else if near(b.x + b.w, b.y) {
                CropHandle::TopRight
            } else if near(b.x, b.y + b.h) {
                CropHandle::BottomLeft
            } else if near(b.x + b.w, b.y + b.h) {
                CropHandle::BottomRight
            } else if b.contains(x, y) {
                CropHandle::Move
            } else if c.visible_rect.contains(x, y) {
                CropHandle::NewBox
            } else {
                return;
            };
            c.drag_handle = Some(handle);
            c.drag_start_x = x;
            c.drag_start_y = y;
            c.drag_start_box = b;
            self.needs_redraw = true;
            return;
        }
        if kind == 1 {
            let Some(c) = self.reader_crop.as_mut() else { return };
            let Some(handle) = c.drag_handle else { return };
            let bounds = c.visible_rect;
            let min_s = (36.0 * d).min(bounds.w).min(bounds.h);
            let dx = x - c.drag_start_x;
            let dy = y - c.drag_start_y;
            let sb = c.drag_start_box;
            let bx0 = bounds.x;
            let by0 = bounds.y;
            let bx1 = bounds.x + bounds.w;
            let by1 = bounds.y + bounds.h;
            c.box_rect = match handle {
                CropHandle::Move => {
                    let nx = (sb.x + dx).clamp(bx0, (bx1 - sb.w).max(bx0));
                    let ny = (sb.y + dy).clamp(by0, (by1 - sb.h).max(by0));
                    Rect::new(nx, ny, sb.w, sb.h)
                }
                CropHandle::TopLeft => {
                    let x1 = sb.x + sb.w;
                    let y1 = sb.y + sb.h;
                    let nx = (sb.x + dx).clamp(bx0, (x1 - min_s).max(bx0));
                    let ny = (sb.y + dy).clamp(by0, (y1 - min_s).max(by0));
                    Rect::new(nx, ny, x1 - nx, y1 - ny)
                }
                CropHandle::TopRight => {
                    let x0 = sb.x;
                    let y1 = sb.y + sb.h;
                    let nx1 = (sb.x + sb.w + dx).clamp((x0 + min_s).min(bx1), bx1);
                    let ny = (sb.y + dy).clamp(by0, (y1 - min_s).max(by0));
                    Rect::new(x0, ny, nx1 - x0, y1 - ny)
                }
                CropHandle::BottomLeft => {
                    let x1 = sb.x + sb.w;
                    let y0 = sb.y;
                    let nx = (sb.x + dx).clamp(bx0, (x1 - min_s).max(bx0));
                    let ny1 = (sb.y + sb.h + dy).clamp((y0 + min_s).min(by1), by1);
                    Rect::new(nx, y0, x1 - nx, ny1 - y0)
                }
                CropHandle::BottomRight => {
                    let x0 = sb.x;
                    let y0 = sb.y;
                    let nx1 = (sb.x + sb.w + dx).clamp((x0 + min_s).min(bx1), bx1);
                    let ny1 = (sb.y + sb.h + dy).clamp((y0 + min_s).min(by1), by1);
                    Rect::new(x0, y0, nx1 - x0, ny1 - y0)
                }
                CropHandle::NewBox => {
                    let sx = c.drag_start_x.clamp(bx0, bx1);
                    let sy = c.drag_start_y.clamp(by0, by1);
                    let cx = x.clamp(bx0, bx1);
                    let cy = y.clamp(by0, by1);
                    let x0 = sx.min(cx);
                    let y0 = sy.min(cy);
                    let w = (sx.max(cx) - x0).max(min_s).min(bx1 - x0);
                    let h = (sy.max(cy) - y0).max(min_s).min(by1 - y0);
                    Rect::new(x0, y0, w, h)
                }
            };
            self.needs_redraw = true;
            return;
        }
        if kind == 2 {
            let had_drag = self.reader_crop.as_mut().and_then(|c| c.drag_handle.take()).is_some();
            if had_drag {
                self.needs_redraw = true;
                return;
            }
            if bar.cancel.contains(x, y) {
                self.close_reader_crop();
            } else if bar.reset.contains(x, y) {
                if let Some(c) = self.reader_crop.as_mut() {
                    c.box_rect = c.visible_rect;
                    self.needs_redraw = true;
                }
            } else if bar.save.contains(x, y) {
                self.save_cropped_reader_page();
            }
        }
    }

    /// Emits `AppCmd::SavePageImage` with normalized `[x, y, w, h]` crop bounds and exits crop mode.
    pub fn save_cropped_reader_page(&mut self) {
        let Some(crop_state) = self.reader_crop.take() else { return };
        let Some(r) = self.reader.as_ref() else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let Some(p) = r.pages.get(crop_state.page_idx) else {
            self.toast(self.tr("No page to save"));
            return;
        };
        let pr = crop_state.page_rect;
        let br = crop_state.box_rect;
        let pw = pr.w.max(1.0);
        let ph = pr.h.max(1.0);
        let u0 = ((br.x - pr.x) / pw).clamp(0.0, 1.0);
        let v0 = ((br.y - pr.y) / ph).clamp(0.0, 1.0);
        let u1 = (((br.x + br.w) - pr.x) / pw).clamp(0.0, 1.0);
        let v1 = (((br.y + br.h) - pr.y) / ph).clamp(0.0, 1.0);
        let uw = (u1 - u0).max(0.01).min(1.0 - u0);
        let vh = (v1 - v0).max(0.01).min(1.0 - v0);
        let chapter = r.chapter().map(|c| c.name.as_str()).unwrap_or("");
        let suggested_name = format!("{}_crop", Self::page_save_name(&r.manga.title, chapter, crop_state.page_idx + 1));
        self.cmds.push(AppCmd::SavePageImage {
            source_id: r.manga.source_id,
            page_index: crop_state.page_idx as i32,
            page_url: p.url.clone(),
            image_url: p.image_url.clone(),
            suggested_name,
            crop: Some([u0, v0, uw, vh]),
        });
        self.needs_redraw = true;
    }

    /// Shows the confirmation or failure toast after saving a page image finishes.
    pub fn on_page_saved(&mut self, place: Option<&str>, error: Option<&str>) {
        if let Some(e) = error.filter(|s| !s.is_empty()) {
            self.toast(crate::i18n::interpolate(self.tr("Couldn't save page: {error}"), &[("error", e)]));
        } else if let Some(p) = place.filter(|s| !s.is_empty()) {
            self.toast(crate::i18n::interpolate(self.tr("Saved page to {place}"), &[("place", p)]));
        } else {
            self.toast(self.tr("Saved page image"));
        }
    }

    /// Reads this series in `mode` from now on, staying on the same page.
    pub fn set_reader_mode(&mut self, mode: ReaderMode, db: &MangaDb) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.mode == mode {
            return;
        }
        r.mode = mode;
        r.zoom = 1.0;
        r.pan_x = 0.0;
        r.pan_y = 0.0;
        // The strip is scrolled, not paged: have it open at the page that was showing.
        r.strip_scroll = 0.0;
        r.strip_max_scroll = 0.0;
        r.strip_vel = 0.0;
        r.next_chapter = None;
        r.strip_chapter_end_y = 0.0;
        r.next_strip_start_y = None;
        r.strip_pull_top = 0.0;
        r.strip_anchor = (mode == ReaderMode::Webtoon && r.current_page > 0).then_some(r.current_page);
        let manga_id = r.manga.id;
        let _ = db.set_manga_reader_mode(manga_id, Some(mode));
        self.maybe_auto_sync(db);
        if mode == ReaderMode::Webtoon {
            self.queue_reader_preloads();
        }
    }
}
