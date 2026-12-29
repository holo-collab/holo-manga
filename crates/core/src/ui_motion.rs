//! Modern's motion on the app's state: what each spring is aimed at, which parts of the screen
//! it moves (the glass menu growing out of its button, the tab mark and the shrinking bar),
//! reduce motion, and a way to move time by exact steps for testing. The springs themselves are
//! in `motion.rs`. Classic never moves; input never waits on any of this (a tap acts at once,
//! on where things are heading, not where they are in the middle of moving).

use super::*;
use crate::motion::{self, bar_rect, menu_shape, MenuShape, MENU_DRAWN_FROM};

/// The glass menu as drawn: the button it grew from, its finished place, its lines.
#[derive(Clone, Debug)]
pub struct MenuView {
    pub kind: TitleMenu,
    /// The button the menu hangs from.
    pub anchor: Rect,
    /// The finished menu.
    pub rect: Rect,
    pub rows: Vec<(Rect, TitleMenuItem)>,
}

/// How the page change now under way goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageGo {
    /// Leaving a page (the motion plays the other way).
    pub back: bool,
    /// The page left, or the page reached, is a main page (the ones with the tab bar and no
    /// Back button).
    pub from_main: bool,
    pub to_main: bool,
}

impl AppState {
    /// Whether UI springs and transitions animate: Modern look across mobile and desktop.
    /// Classic and Reduce motion settle general UI changes instantly.
    pub fn animate_ui(&self) -> bool {
        self.modern_look()
    }

    /// Whether navbar and segmented-control gliding/scrubbing runs: enabled in Modern AND
    /// Classic, with Frosted glass ON or OFF, whenever Reduce motion is off.
    pub fn nav_glide_ui(&self) -> bool {
        !self.reduced_motion()
    }

    fn finish_page_motion(&mut self) {
        self.motion.page.x = self.motion.page.to;
        self.motion.page.v = 0.0;
        self.motion.tab_enter.finish();
    }

    /// A tab press has already restored its content. Record that page now so a kept
    /// subpage does not also start the ordinary navigation slide on the next draw.
    pub(crate) fn enter_tab_motion(&mut self, from: Option<MainTab>, tab: MainTab) {
        if !self.animate_ui() || (!self.desktop && self.is_unfolded_wide()) || self.big_on() {
            return;
        }
        let seen = self.page_seen.is_some();
        let main = matches!(self.screen, Screen::Main(_));
        self.page_seen = Some((page_key(&self.screen), main, false));
        self.finish_page_motion();
        if seen && self.animate_ui() && !self.reduced_motion() {
            let idx = |t: MainTab| MainTab::ALL.iter().position(|x| *x == t).unwrap_or(0);
            let from_right = from.is_some_and(|f| idx(f) > idx(tab));
            self.motion.tab_enter.start(from_right);
            log::debug!("tab enter motion started: {} slide from {}", tab.label(), if from_right { "right" } else { "left" });
        }
    }

    /// Told by the drawing at the start of every frame: has the page changed since the last
    /// one? If a slide is due, starts it and says which way. Tab presses start their own
    /// slide after restoring content (`enter_tab_motion`). Not for the reader, the player
    /// or the first-start pages, and never on Desktop, in Classic, or with Reduce motion.
    pub fn page_change_seen(&mut self) -> Option<PageGo> {
        let no_anim = !self.animate_ui() || self.reduced_motion();
        if no_anim {
            self.finish_page_motion();
        }
        let key = page_key(&self.screen);
        let main = matches!(self.screen, Screen::Main(_));
        let plain = matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player | Screen::Setup(_));
        let hint = std::mem::take(&mut self.page_back_hint);
        let prev = self.page_seen.replace((key, main, plain))?;
        if prev.0 != key {
            self.motion.tab_enter.finish();
        }
        if prev.0 == key || no_anim || prev.2 || plain || (prev.1 && main) {
            return None;
        }
        let back = if main { true } else if prev.1 { false } else { hint };
        self.page_going = PageGo { back, from_main: prev.1, to_main: main };
        self.motion.reduced = self.reduced_motion();
        self.motion.page.x = 0.0;
        self.motion.page.v = 0.0;
        self.motion.page.go(1.0);
        log::debug!("page motion started: {}", if self.page_going.back { "back" } else { "forward" });
        Some(self.page_going)
    }

    /// Where the two pages are while one replaces the other, for a page `w` wide; None when no
    /// slide is under way.
    pub fn page_slide_now(&self, w: f32) -> Option<motion::PageSlide> {
        if !self.animate_ui() || self.reduced_motion() {
            return None;
        }
        if self.motion.tab_enter.is_moving() {
            return Some(self.motion.tab_enter.frame(w));
        }
        if !self.motion.page.is_moving() {
            return None;
        }
        Some(motion::page_slide(self.motion.page.x, self.page_going.back, self.motion.reduced, w))
    }

    /// How far the page change has come (0 just begun, 1 done), for what moves with it; 1 when
    /// no change is under way or Reduce motion asks for a plain swap.
    pub fn page_change_progress(&self) -> f32 {
        if !self.animate_ui() || !self.motion.page.is_moving() || self.reduced_motion() {
            return 1.0;
        }
        self.motion.page.x.clamp(0.0, 1.0)
    }

    /// How formed the header's Back button is: it forms in place as a page opens from a main
    /// page and dissolves as it goes back to one (the page keeps its own button otherwise).
    pub fn back_form(&self) -> f32 {
        if !self.animate_ui() || self.reduced_motion() || !self.motion.page.is_moving() {
            return 1.0;
        }
        let q = self.motion.page.x.clamp(0.0, 1.0);
        let g = self.page_going;
        if g.back && g.to_main {
            1.0 - q
        } else if !g.back && g.from_main {
            q
        } else {
            1.0
        }
    }

    /// Reduce motion is on: by the person's own switch once they have set it, otherwise by the
    /// device's setting (`system_reduced`, told by the host).
    pub fn reduced_motion(&self) -> bool {
        if self.settings.reduce_chosen { self.settings.reduce_motion } else { self.system_reduced }
    }

    pub fn toggle_reduce_motion(&mut self, db: &MangaDb) {
        self.settings.reduce_motion = !self.reduced_motion();
        self.settings.reduce_chosen = true;
        if self.reduced_motion() {
            self.finish_page_motion();
        }
        let _ = db.save_settings(&self.settings);
    }

    /// The device's own reduce-motion setting changed.
    pub fn set_system_reduced(&mut self, on: bool) {
        self.system_reduced = on;
        if self.reduced_motion() {
            self.finish_page_motion();
        }
    }

    /// Where the glass menu is heading: open (1) or not (0). Only Modern's glass menus move; in
    /// Classic the spring is put on this at once (`aim_motion`), so its menu stands open.
    pub(crate) fn menu_goal(&self) -> f32 {
        let open = self.title_flow_on() && matches!(self.title_menu, Some(TitleMenu::More | TitleMenu::TranslateFrom | TitleMenu::Filter | TitleMenu::Search));
        if open { 1.0 } else { 0.0 }
    }

    /// A sheet or dialog is open over the page (the ones that rise or form: the Library's sheet,
    /// the question sheet, the choice list, the hold menu on a cover, the Download list, the
    /// History and Add-ons questions).
    pub fn overlay_open(&self) -> bool {
        (self.lib_sheet_open && !self.pop_glass())
            || (self.migrate_confirm.is_some() && !self.pop_glass())
            || ((self.choice_menu.is_some() || self.cover_menu.is_some()) && !self.pop_glass())
            || self.history_dialog.is_some()
            || self.addons.asking_delete.is_some()
            || self.addons.asking_source.is_some()
            || self.torrentio_notice
            || (self.lan_qr.is_some() && !self.big_on())
            || (self.offline_qr.is_some() && !self.big_on())
            || (self.offline_qr_restore.is_some() && !self.big_on())
            || self.restore_dest.is_some()
            || (self.ble_nearby.is_some() && !self.big_on())
            || (self.dl_sheet().is_some() && !self.pop_glass())
    }

    /// How far the sheet or dialog has come (0 gone, 1 whole). Reduced motion's spring has no
    /// bounce, and the drawing only fades.
    pub fn overlay_form(&self) -> f32 {
        if !self.animate_ui() { return self.overlay_goal() }
        self.motion.sheet.x.clamp(0.0, 1.0)
    }

    /// How far the message pill has formed (0 gone, 1 whole).
    pub fn toast_form(&self) -> f32 {
        if !self.animate_ui() { return self.toast_goal() }
        self.motion.toast.x.clamp(0.0, 1.0)
    }

    /// How far the reader's or the player's bars have formed (0 gone, 1 whole). Classic and Desktop cut.
    pub fn bars_form(&self) -> f32 {
        if !self.animate_ui() { return self.bars_goal() }
        self.motion.bars.x.clamp(0.0, 1.0)
    }

    /// How far the "Checking N of M" pill has formed (0 gone, 1 whole). Classic and Desktop cut.
    pub fn library_pill_form(&self) -> f32 {
        if !self.animate_ui() { return self.lib_pill_goal() }
        self.motion.lib_pill.x.clamp(0.0, 1.0)
    }

    fn lib_pill_goal(&self) -> f32 {
        if self.library_pill_active() { 1.0 } else { 0.0 }
    }

    /// How formed the reader's small page count in the corner is: it takes over from the bars as
    /// they leave and gives way as they form, so the two never swap in one frame.
    pub fn corner_count_form(&self) -> f32 {
        1.0 - self.bars_form()
    }

    /// 1 while the bars of the page on screen are meant to show.
    fn bars_goal(&self) -> f32 {
        let on = match self.screen {
            Screen::Reader => self.reader.as_ref().is_some_and(|r| r.hud_visible),
            Screen::NovelReader => self.novel_reader.as_ref().is_some_and(|r| r.hud_visible),
            Screen::Player => self.player.as_ref().is_some_and(|p| p.osd_visible && !p.locked),
            _ => false,
        };
        if on { 1.0 } else { 0.0 }
    }

    fn overlay_goal(&self) -> f32 {
        if self.overlay_open() { 1.0 } else { 0.0 }
    }

    fn toast_goal(&self) -> f32 {
        if self.active_toast().is_some() { 1.0 } else { 0.0 }
    }

    /// The tab the bar's mark is on, as a place (0 for the first tab).
    fn tab_goal(&self) -> Option<f32> {
        if let Some(p) = self.nav_drag_place {
            return Some(p);
        }
        // The rail or desktop sidebar mark is on the tab the page was opened from, on every page beside it.
        let t = self.bar_tab().or_else(|| (self.rail_on() || self.desktop_sidebar_shown()).then(|| self.home_tab()))?;
        MainTab::ALL.iter().position(|x| *x == t).map(|i| i as f32)
    }

    /// The inline search's glass field is open (1) or closed (0).
    fn search_goal(&self) -> f32 {
        if self.search_active && self.inline_field_rect().is_some() { 1.0 } else { 0.0 }
    }

    fn mini_goal(&self) -> f32 {
        if self.bar_is_mini() { 1.0 } else { 0.0 }
    }

    /// Points every spring at where it should be heading. Called each frame before the springs
    /// are stepped; cheap and idempotent. In Classic every spring is put on its target at once.
    pub(crate) fn aim_motion(&mut self) {
        self.motion.reduced = self.reduced_motion();
        let live = self.animate_ui();
        if self.motion.reduced {
            self.finish_page_motion();
        }
        if !live || self.motion.reduced || (!self.desktop && self.is_unfolded_wide()) || self.big_on() {
            self.motion.tab_enter.finish();
        }
        if live {
            self.keep_pop_ghost();
        }
        self.note_panel_list();
        let pg = self.pop_goal();
        if pg != self.motion.pop.to {
            self.motion.pop.go(pg);
        }
        let goal = self.menu_goal();
        if goal != self.motion.menu.to {
            self.motion.menu.go(goal);
        }
        let pg2 = if self.tray_on() { 1.0 } else { 0.0 };
        if pg2 != self.motion.pick.to {
            self.motion.pick.go(pg2);
        }
        let sg = self.search_goal();
        if sg != self.motion.search.to {
            self.motion.search.go(sg);
        }
        let (og, tg) = (self.overlay_goal(), self.toast_goal());
        if og != self.motion.sheet.to {
            self.motion.sheet.go(og);
        }
        if tg != self.motion.toast.to {
            self.motion.toast.go(tg);
        }
        // The bars of the reader and the player form and fade; on any other page they are not
        // there, so there is nothing to fade out slowly.
        let bg = self.bars_goal();
        if !matches!(self.screen, Screen::Reader | Screen::NovelReader | Screen::Player) {
            self.motion.bars.x = bg;
            self.motion.bars.to = bg;
            self.motion.bars.v = 0.0;
        } else if bg != self.motion.bars.to {
            self.motion.bars.go(bg);
        }
        let lg = self.lib_pill_goal();
        if lg != self.motion.lib_pill.to {
            self.motion.lib_pill.go(lg);
        }
        // The mark slides only while the bar/rail/sidebar is on screen; coming back to a screen with it,
        // it is already on its tab.
        if let Some(g) = self.tab_goal() {
            if (self.floating_bar() || self.rail_on() || self.desktop_sidebar_shown()) && self.bar_seen {
                if g != self.motion.tab_x.to {
                    self.motion.tab_x.go(g);
                }
            } else {
                self.motion.tab_x.x = g;
                self.motion.tab_x.to = g;
                self.motion.tab_x.v = 0.0;
            }
        }
        let mg = self.mini_goal();
        if !self.floating_bar() {
            self.motion.mini.x = mg;
            self.motion.mini.to = mg;
            self.motion.mini.v = 0.0;
        } else if mg != self.motion.mini.to {
            self.motion.mini.go(mg);
        }
        // Classic keeps menus/sheets/pages instant, while letting tab_x glide when Reduce motion is off.
        if !live {
            let glide = self.nav_glide_ui();
            let m = &mut self.motion;
            m.swap.to = 1.0;
            for sp in [&mut m.menu, &mut m.pop, &mut m.swap, &mut m.mini, &mut m.sheet, &mut m.toast, &mut m.bars, &mut m.lib_pill, &mut m.search, &mut m.pick, &mut m.page] {
                sp.x = sp.to;
                sp.v = 0.0;
            }
            if !glide {
                m.tab_x.x = m.tab_x.to;
                m.tab_x.v = 0.0;
            }
            for sp in [&mut m.hover_in, &mut m.hover_out].into_iter().chain(m.press.iter_mut()) {
                sp.x = 0.0;
                sp.to = 0.0;
                sp.v = 0.0;
            }
            for sp in m.scale.iter_mut() {
                sp.x = 1.0;
                sp.to = 1.0;
                sp.v = 0.0;
            }
            self.menu_ghost = None;
            self.pop_ghost = None;
            self.pop_swap_prev = None;
            self.pick_h = None;
            self.hover_left = None;
            self.hover_shown = None;
        }
        if self.search_wait.is_some() && (!live || self.motion.search.x >= 0.55 || self.motion.reduced || !self.search_active) {
            if let Some(c) = self.search_wait.take().filter(|_| self.search_active) {
                self.cmds.push(c);
            }
        }
    }

    /// Called by the drawing before each frame: in Classic and on Desktop nothing moves between
    /// two states, so every spring is put on its target now (one pass, no further frame asked for).
    /// Mobile Modern's springs are stepped by the host's frames as before.
    pub fn settle_instantly(&mut self) {
        if !self.animate_ui() {
            self.aim_motion();
        }
    }

    /// The shrinking menu is gone once its spring has come home.
    pub(crate) fn drop_settled_ghost(&mut self) {
        if self.menu_ghost.is_some() && self.title_menu.is_none() && (!self.motion.menu.is_moving() || self.motion.menu.x < 0.02) {
            self.menu_ghost = None;
        }
    }

    /// Some spring is not yet aimed at where it should go, so a frame is due to start it.
    pub(crate) fn motion_goals_pending(&self) -> bool {
        let nav_pending = self.nav_glide_ui()
            && (self.floating_bar() || self.rail_on() || self.desktop_sidebar_shown())
            && self.tab_goal().is_some_and(|g| g != self.motion.tab_x.to);
        if !self.animate_ui() {
            return nav_pending;
        }
        self.menu_goal() != self.motion.menu.to
            || self.pop_goal() != self.motion.pop.to
            || self.overlay_goal() != self.motion.sheet.to
            || self.toast_goal() != self.motion.toast.to
            || self.bars_goal() != self.motion.bars.to
            || self.lib_pill_goal() != self.motion.lib_pill.to
            || self.mini_goal() != self.motion.mini.to
            || self.search_goal() != self.motion.search.to
            || self.search_wait.is_some()
            || (if self.tray_on() { 1.0 } else { 0.0 }) != self.motion.pick.to
            || nav_pending
    }

    /// Testing: moves everything on by exactly `ms` milliseconds, however long the frames
    /// really take, and draws nothing. Time stays still between calls (`motion.frozen`).
    pub fn advance_motion_ms(&mut self, ms: f32) {
        self.motion.frozen = true;
        self.aim_press();
        self.aim_motion();
        self.motion.advance(ms);
        self.drop_settled_ghost();
        self.drop_settled_pop();
    }

    // ---- the glass menu ----

    /// The button a glass title menu hangs from.
    fn title_menu_anchor_glass(&self) -> Option<Rect> {
        match self.title_menu? {
            TitleMenu::More | TitleMenu::TranslateFrom => {
                let hr = self.header_rects();
                // The whole capsule (Refresh and More on a computer) turns into the menu.
                hr.trailing
            }
            TitleMenu::Filter => Some(self.title_flow().filter),
            // The tag or the author's name that was tapped.
            TitleMenu::Search => self.title_search.as_ref().map(|s| s.anchor),
            TitleMenu::Download => None,
        }
    }

    /// The menu to draw: the open one, or the one that is closing.
    pub fn title_menu_view(&self) -> Option<MenuView> {
        if self.title_menu.is_some() {
            let rect = self.title_menu_rect()?;
            let anchor = self.title_menu_anchor_glass().unwrap_or(Rect::new(rect.x + rect.w - 44.0 * self.density, rect.y, 44.0 * self.density, 44.0 * self.density));
            return Some(MenuView { kind: self.title_menu?, anchor, rect, rows: self.title_menu_rows() });
        }
        self.menu_ghost.clone()
    }

    /// The menu's shape right now (see `motion::menu_shape`).
    pub fn title_menu_shape(&self, v: &MenuView) -> MenuShape {
        let d = self.density;
        let a = [v.anchor.x, v.anchor.y, v.anchor.w, v.anchor.h];
        let t = [v.rect.x, v.rect.y, v.rect.w, v.rect.h];
        let m = if self.animate_ui() { self.motion.menu.x } else { self.menu_goal() };
        menu_shape(m, self.motion.reduced, a, v.anchor.h * 0.5, t, glass_parts::MENU_GROWN_R_DP * d)
    }

    /// The mouse light on a line of the glass menu: where it is drawn and how strongly. It
    /// travels with the line (carried along with the glass's top left corner, as the words are)
    /// and shows only once the whole line is inside the glass as it is at that moment, so it is
    /// never drawn outside the shape, opening or closing. Anything that is not a line of that
    /// menu is returned as it is, at full strength.
    pub fn menu_light(&self, rect: Rect) -> (Rect, f32) {
        if let Some(lit) = self.pop_light(rect) {
            return lit;
        }
        let Some(v) = self.title_menu_view() else { return (rect, 1.0) };
        if !self.animate_ui() || self.motion.reduced || !v.rows.iter().any(|(r, _)| *r == rect) {
            return (rect, 1.0);
        }
        let sh = self.title_menu_shape(&v);
        let moved = Rect::new(rect.x + (sh.x - v.rect.x), rect.y + (sh.y - v.rect.y), rect.w, rect.h);
        // Cut to the glass's box; it fades in as the line's height comes under the glass.
        let (x0, y0) = (moved.x.max(sh.x), moved.y.max(sh.y));
        let (x1, y1) = ((moved.x + moved.w).min(sh.x + sh.w), (moved.y + moved.h).min(sh.y + sh.h));
        if x1 <= x0 || y1 <= y0 {
            return (Rect::new(moved.x, moved.y, 0.0, 0.0), 0.0);
        }
        let inside = (y1 - y0) / moved.h.max(1.0);
        (Rect::new(x0, y0, x1 - x0, y1 - y0), motion::sstep(0.9, 1.0, inside) * motion::sstep(0.55, 1.0, self.motion.menu.x))
    }

    /// Whether the mouse light may be on `rect` (window positions) now. While a page slides in
    /// or out, or a sheet or dialog is rising or forming, its content is not in its place yet, so
    /// nothing on it is lit; the controls that stay still (the side panel, the header, the tab
    /// bar) are lit throughout. Once everything has settled the light eases in as usual.
    pub fn hover_light_allowed(&self, rect: Rect) -> bool {
        if !self.animate_ui() {
            return true;
        }
        let sliding = self.page_slide_now(self.width).is_some();
        let rising = self.overlay_open() && self.overlay_form() < 0.999;
        if !sliding && !rising {
            return true;
        }
        if rect.x + rect.w <= self.side_frame() + 0.5 {
            return true;
        }
        if rising {
            return false;
        }
        let r = Rect::new(rect.x - self.frame_shift(), rect.y, rect.w, rect.h);
        let in_header = r.y + r.h <= self.header_bottom() + 1.0;
        let in_bar = self.floating_bar() && self.nav_bar_rect().contains(r.x + r.w * 0.5, r.y + r.h * 0.5);
        in_header || in_bar
    }

    /// True while the menu that grew out of the header's capsule is drawn as glass: the capsule's
    /// own glass is not drawn then (the menu is that glass), so nothing empty is left behind.
    pub fn more_capsule_is_menu(&self) -> bool {
        if !self.modern_look() {
            return false;
        }
        let Some(v) = self.title_menu_view() else { return false };
        matches!(v.kind, TitleMenu::More | TitleMenu::TranslateFrom) && self.title_menu_shape(&v).materialise >= MENU_DRAWN_FROM
    }

    /// How visible the header's More button (its dots) is: it gives way to the menu growing out
    /// of it, over the first third of the growth.
    pub fn more_button_ink(&self) -> f32 {
        let from_more = matches!(self.title_menu, Some(TitleMenu::More | TitleMenu::TranslateFrom)) || self.menu_ghost.as_ref().is_some_and(|g| matches!(g.kind, TitleMenu::More | TitleMenu::TranslateFrom));
        if !self.modern_look() || !from_more {
            return 1.0;
        }
        let m = if self.animate_ui() { self.motion.menu.x } else { self.menu_goal() };
        1.0 - motion::sstep(0.0, 0.35, m)
    }

    /// Closes the open list, keeping its picture so it can shrink back into its button.
    pub(crate) fn close_title_menu_animated(&mut self) {
        if self.animate_ui() && self.menu_goal() > 0.5 {
            self.menu_ghost = self.title_menu_view();
        }
        self.title_menu = None;
        self.title_search = None;
        self.dl_snapshot = None;
    }

    // ---- the tab bar ----

    /// How far the bar has shrunk (0 whole, 1 to the current tab). Reduced motion has none in
    /// between.
    pub fn bar_morph(&self) -> f32 {
        if !self.animate_ui() || self.motion.reduced { self.mini_goal() } else { self.motion.mini.x.clamp(-0.05, 1.05) }
    }

    /// The bar as drawn this frame, between the whole bar and the shrunk one.
    pub fn nav_bar_drawn_rect(&self) -> Rect {
        let (f, m) = (self.full_bar_rect(), self.mini_bar_rect());
        let r = bar_rect(self.bar_morph(), [f.x, f.y, f.w, f.h], [m.x, m.y, m.w, m.h], !self.animate_ui() || self.motion.reduced);
        Rect::new(r[0], r[1], r[2], r[3])
    }

    /// Where the tab mark is, as a place between tabs (1.5 is halfway from the second to the
    /// third). Reduced motion has it on its tab.
    pub fn tab_mark_place(&self) -> f32 {
        match self.tab_goal() {
            Some(_) if self.nav_glide_ui() => self.motion.tab_x.x,
            Some(g) => g,
            None => 0.0,
        }
    }

    /// The mark is on its way to another tab (or actively held/scrubbed on the bar).
    pub fn tab_mark_travelling(&self) -> bool {
        self.nav_glide_ui() && (self.nav_drag_active || self.motion.tab_x.is_moving())
    }

    /// True while the bar/rail droplet or gliding capsule should stay lifted (finger
    /// down/dragging, or still >8% of a tab away from its landing destination).
    pub fn tab_mark_lifting(&self) -> bool {
        self.nav_glide_ui()
            && (self.nav_drag_active || (self.motion.tab_x.x - self.motion.tab_x.to).abs() > 0.08)
    }

    /// How far the mark is stretched while it travels, in dp (`item_w` is a tab's width in
    /// dp).
    pub fn tab_mark_stretch_dp(&self, item_w_dp: f32) -> f32 {
        if !self.nav_glide_ui() { 0.0 } else { motion::tab_stretch(self.motion.tab_x.v * item_w_dp, self.motion.reduced) }
    }

    // ---- a mouse ----

    /// A mouse is calmer than a finger: its press grows the glass half as much.
    pub(crate) fn pointer_calm(&self) -> f32 {
        if self.desktop { 0.5 } else { 1.0 }
    }
}

/// A short key for the page being drawn, so a switch's spring is its own on each page.
pub fn page_key(screen: &Screen) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match screen {
        Screen::Main(t) => (0u8, *t as u8).hash(&mut h),
        Screen::SettingsSub(s) => (1u8, std::mem::discriminant(s)).hash(&mut h),
        other => (2u8, std::mem::discriminant(other)).hash(&mut h),
    }
    h.finish()
}
