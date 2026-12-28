//! Typing on a phone: the app's own box for every question that wants text (the private
//! library's password, a name, an address, a service key). The box is drawn by the app in the
//! alert's style; the letters are typed into a real text line the phone's keyboard knows about,
//! laid exactly over the box's field (the way the search bar's line is). Here is everything
//! that is not drawing: what is asked, the answer steps, where the box sits above the
//! keyboard, and what the keyboard side is told. A computer's window asks the same things
//! itself (crates/desktop), so there the commands pass through untouched.

use super::glass_parts as gp;
use super::*;
use zeroize::Zeroize;

/// The keyboard a question gets (the number is what the Android side reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputClass {
    /// A name or a word: ordinary text.
    Text = 0,
    /// A web address: the address keyboard.
    Url = 1,
    /// Text the keyboard should not guess at (a model's name).
    Plain = 2,
    /// Hidden letters, no suggestions, nothing kept for the keyboard's learning.
    Password = 3,
    /// A number: the number keyboard (typed scores and counts).
    Number = 4,
    /// An email address: the email keyboard (Kitsu's sign-in name).
    Email = 5,
}

/// One open question.
pub struct PhonePrompt {
    /// The app's number for what is asked (`PROMPT_*`), or 1 setup / 2 unlock / 3 change when
    /// `private`.
    pub kind: i32,
    pub private: bool,
    title: String,
    /// A grey line under the title while there is nothing to complain about.
    subtitle: String,
    pub hint: String,
    class: InputClass,
    /// The letters typed so far (copied from the keyboard side after every change).
    text: String,
    /// Why the last try did not work; shown in red in place of the subtitle.
    error: String,
    /// A password question asked in steps: (title, subtitle) of each, and the answers so far.
    steps: Vec<(&'static str, &'static str)>,
    answers: Vec<String>,
    /// Changes whenever the keyboard side must empty its line and raise the keyboard again.
    turn: u32,
    /// A password site's sign-in box: which site. The two steps are the name (visible) and
    /// the password (hidden).
    sign_in: Option<i32>,
}

impl std::fmt::Debug for PhonePrompt {
    // Never the letters: a password must not reach a log by being printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhonePrompt")
            .field("kind", &self.kind)
            .field("private", &self.private)
            .field("title", &self.title)
            .field("typed", &self.text.chars().count())
            .field("answers", &self.answers.len())
            .field("error", &self.error)
            .finish()
    }
}

impl Drop for PhonePrompt {
    fn drop(&mut self) {
        self.text.zeroize();
        for a in &mut self.answers {
            a.zeroize();
        }
    }
}

/// What an answer step came to.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// More to ask (or a mismatch to try again).
    More,
    Text { kind: i32, text: String },
    Password { kind: i32, p1: String, p2: String },
    SignIn { tracker: i32, user: String, password: String },
}

impl PhonePrompt {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn error(&self) -> &str {
        &self.error
    }

    /// The grey line, or the error when there is one.
    pub fn message(&self) -> &str {
        if self.error.is_empty() { &self.subtitle } else { &self.error }
    }

    pub fn is_error(&self) -> bool {
        !self.error.is_empty()
    }

    pub fn secret(&self) -> bool {
        self.class == InputClass::Password
    }

    pub fn class(&self) -> InputClass {
        self.class
    }

    pub fn text_len(&self) -> usize {
        self.text.chars().count()
    }

    fn text_question(kind: i32, title: String, hint: String, initial: String, turn: u32) -> PhonePrompt {
        let class = match kind {
            PROMPT_TRANSLATE_KEY | PROMPT_TRACK_PASTE | PROMPT_SYNC_PASSPHRASE | PROMPT_SYNC_ACCESS_KEY | PROMPT_LAN_CACHE_KEY => InputClass::Password,
            PROMPT_ADD_REPO | PROMPT_EDIT_REPO | PROMPT_TRANSLATE_ADDRESS | PROMPT_SETUP_MANGA_LIST | PROMPT_SETUP_ANIME_LIST | PROMPT_SETUP_NOVEL_LIST | PROMPT_TORRENTIO_LINK | PROMPT_ADDON_SOURCE | PROMPT_SYNC_URL | PROMPT_SYNC_LAN_URL | PROMPT_SYNC_SETUP_LINK => InputClass::Url,
            PROMPT_TRANSLATE_MODEL | PROMPT_TRACK_DATE | PROMPT_LAN_CODE | PROMPT_LAN_CACHE_PEER => InputClass::Plain,
            PROMPT_TRACK_PROGRESS | PROMPT_TRACK_SCORE => InputClass::Number,
            _ => InputClass::Text,
        };
        // A hidden answer never starts filled in.
        let text = if class == InputClass::Password { String::new() } else { initial };
        PhonePrompt { kind, private: false, title, subtitle: String::new(), hint, class, text, error: String::new(), steps: Vec::new(), answers: Vec::new(), turn, sign_in: None }
    }

    /// The private library's password questions: 1 choose one, 2 unlock, 3 change it. The
    /// steps and the words for a mismatch are the computer's.
    fn password_question(st: &AppState, kind: i32, error: &str, turn: u32) -> PhonePrompt {
        let steps: Vec<(&'static str, &'static str)> = match kind {
            1 => vec![(st.tr("Choose a password"), st.tr("For your private library")), (st.tr("Type it again"), st.tr("The same password once more"))],
            3 => vec![(st.tr("Current password"), st.tr("For your private library")), (st.tr("New password"), st.tr("At least 4 characters")), (st.tr("Type it again"), st.tr("The new password once more"))],
            _ => vec![(st.tr("Private library"), st.tr("Type your password"))],
        };
        PhonePrompt {
            kind,
            private: true,
            title: steps[0].0.to_string(),
            subtitle: steps[0].1.to_string(),
            hint: st.tr("Password").into(),
            class: InputClass::Password,
            text: String::new(),
            error: error.to_string(),
            steps,
            answers: Vec::new(),
            turn,
            sign_in: None,
        }
    }

    /// The box of a password sign-in: the site's name as the title, no lines under it, the
    /// name first and the password second. `error` is the red line of a wrong try, or empty.
    fn sign_in_question(kind: i32, tracker: i32, name: &str, user_hint: &str, error: &str, turn: u32) -> PhonePrompt {
        let user_class = if user_hint == "Email" { InputClass::Email } else { InputClass::Plain };
        PhonePrompt {
            kind,
            private: false,
            title: name.to_string(),
            subtitle: String::new(),
            hint: user_hint.to_string(),
            class: user_class,
            text: String::new(),
            error: error.to_string(),
            steps: Vec::new(),
            answers: Vec::new(),
            turn,
            sign_in: Some(tracker),
        }
    }

    /// Enter / OK: the answer if this was the last step, else the next question (or the same
    /// again with an error when the two new passwords differ).
    fn submit(&mut self, password: &str, mismatch: &str) -> Step {
        let text = std::mem::take(&mut self.text);
        if let Some(tracker) = self.sign_in {
            // An empty field asks again; nothing is sent.
            if text.is_empty() {
                return Step::More;
            }
            if self.answers.is_empty() {
                self.answers.push(text);
                self.hint = password.into();
                self.class = InputClass::Password;
                self.error.clear();
                self.turn += 1;
                return Step::More;
            }
            let user = std::mem::take(&mut self.answers[0]);
            self.answers.clear();
            return Step::SignIn { tracker, user, password: text };
        }
        if self.steps.is_empty() {
            return Step::Text { kind: self.kind, text };
        }
        self.answers.push(text);
        if self.answers.len() < self.steps.len() {
            let (t, s) = self.steps[self.answers.len()];
            self.title = t.into();
            self.subtitle = s.into();
            self.error.clear();
            self.turn += 1;
            return Step::More;
        }
        let mut a = std::mem::take(&mut self.answers);
        // The last two answers of "choose" and "change" are the new password, twice.
        if self.steps.len() > 1 && a[a.len() - 1] != a[a.len() - 2] {
            for x in &mut a {
                x.zeroize();
            }
            self.title = self.steps[0].0.into();
            self.subtitle = self.steps[0].1.into();
            self.error = mismatch.into();
            self.turn += 1;
            return Step::More;
        }
        let (p1, p2) = match self.kind {
            1 | 3 => (std::mem::take(&mut a[0]), std::mem::take(&mut a[1])),
            _ => (std::mem::take(&mut a[0]), String::new()),
        };
        for x in &mut a {
            x.zeroize();
        }
        Step::Password { kind: self.kind, p1, p2 }
    }
}

/// What the keyboard side was last told about the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptSent {
    turn: u32,
    rect: (i32, i32, i32, i32),
    ink: (u32, u32),
    class: i32,
}

impl AppState {
    /// A phone asks its questions itself: turns the commands that would open a system dialog
    /// into the app's own box. A computer's window answers them (crates/desktop).
    fn adopt_prompt_cmds(&mut self) {
        if self.desktop || !self.cmds.iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { .. } | AppCmd::PromptPrivateSetup { .. } | AppCmd::PromptPrivateUnlock { .. } | AppCmd::PromptPrivateChangePwd { .. } | AppCmd::PromptTrackerSignIn { .. })) {
            return;
        }
        let cmds = std::mem::take(&mut self.cmds);
        for cmd in cmds {
            let turn = self.prompt_gen + 1;
            let opened = match cmd {
                AppCmd::ShowTextPrompt { kind, title, hint, initial } => Some(PhonePrompt::text_question(kind, title, hint, initial, turn)),
                AppCmd::PromptPrivateSetup { error } => Some(PhonePrompt::password_question(self, 1, &error, turn)),
                AppCmd::PromptPrivateUnlock { error, .. } => Some(PhonePrompt::password_question(self, 2, &error, turn)),
                AppCmd::PromptPrivateChangePwd { error } => Some(PhonePrompt::password_question(self, 3, &error, turn)),
                AppCmd::PromptTrackerSignIn { tracker, name, user_hint, error } => Some(PhonePrompt::sign_in_question(PROMPT_TRACK_SIGN_IN, tracker, &name, &user_hint, &error, turn)),
                other => {
                    self.cmds.push(other);
                    None
                }
            };
            if let Some(p) = opened {
                self.prompt_gen = turn;
                self.phone_prompt = Some(p);
            }
        }
    }

    /// Once per turn: opens the box for a question just asked, and tells the keyboard side
    /// where the typing line is (and its keyboard) when that changed. Costs a comparison when
    /// nothing moved.
    pub fn sync_prompt(&mut self) {
        self.adopt_prompt_cmds();
        let Some(p) = self.phone_prompt.as_ref() else {
            if self.prompt_sent.take().is_some() {
                self.cmds.push(AppCmd::ShowPromptInput { show: false, focus: false, reset: false, class: 0, initial: String::new(), hint: String::new(), x: 0, y: 0, w: 0, h: 0, text: 0, hint_ink: 0 });
            }
            return;
        };
        let Some(t) = self.phone_prompt_rects() else { return };
        let f = t.field;
        let rect = (f.x.round() as i32, f.y.round() as i32, f.w.round() as i32, f.h.round() as i32);
        let ink = self.search_ink();
        let now = PromptSent { turn: p.turn, rect, ink, class: p.class as i32 };
        if self.prompt_sent == Some(now) {
            return;
        }
        let fresh = self.prompt_sent.is_none_or(|s| s.turn != p.turn);
        let cmd = AppCmd::ShowPromptInput {
            show: true,
            focus: fresh,
            reset: fresh,
            class: p.class as i32,
            // Only a question that starts filled in sends its letters, and never a hidden one.
            initial: if fresh && !p.secret() { p.text.clone() } else { String::new() },
            hint: p.hint.clone(),
            x: rect.0,
            y: rect.1,
            w: rect.2,
            h: rect.3,
            text: ink.0,
            hint_ink: ink.1,
        };
        self.prompt_sent = Some(now);
        self.cmds.push(cmd);
    }

    /// The most lines of message a text box gives room for (the alert's).
    pub const TEXT_BOX_MAX_LINES: usize = 4;

    /// The same, sized for a 1- or 2-line `title`.
    pub fn text_box_rects_titled(&self, title: &str, message: &str, height: f32) -> gp::TextDialog {
        let d = self.density;
        let w = (self.window_w() - self.left_ins - self.right_ins).max(1.0);
        let room_dp = (w - 2.0 * gp::DIALOG_SIDE_DP * d).min(gp::TEXT_DIALOG_W_DP * d) / d - 2.0 * gp::DIALOG_PAD_DP;
        let title_lines = self.dialog_title_lines(title, room_dp);
        let lines = if message.is_empty() { 0 } else { self.dialog_lines(message, room_dp, Self::TEXT_BOX_MAX_LINES) };
        let mut t = gp::text_dialog_lines_in_titled(w, height, title_lines, lines, d, self.box_btn_pad_dp());
        if self.left_ins > 0.0 {
            t.panel.x += self.left_ins;
            t.field.x += self.left_ins;
            t.cancel.x += self.left_ins;
            t.ok.x += self.left_ins;
        }
        t
    }

    /// Where the box and its parts are: the alert's own places, kept clear of the status bar
    /// and always above the keyboard (the box moves up when the keyboard opens).
    pub fn phone_prompt_rects(&self) -> Option<gp::TextDialog> {
        let p = self.phone_prompt.as_ref()?;
        let d = self.density;
        let w = self.window_w();
        let _ = w;
        let kb = self.keyboard_h.max(0.0);
        // The box is centred in the free area: from under the top safe area down to the keyboard (or the bottom safe area).
        let (top, bottom) = (self.top_ins.max(0.0), if kb > 0.0 { self.height - kb } else { self.height - self.bot_ins.max(0.0) });
        let t = self.text_box_rects_titled(p.title(), p.message(), (bottom - top).max(1.0)).moved(top);
        // Where the room is too small for the box, it keeps clear of the top and the keyboard wins.
        let mut dy = 0.0;
        let top_min = top + 8.0 * d;
        if t.panel.y < top_min {
            dy = top_min - t.panel.y;
        }
        let bottom_max = if kb > 0.0 { bottom - 8.0 * d } else { bottom };
        if t.panel.y + t.panel.h + dy > bottom_max {
            dy = bottom_max - (t.panel.y + t.panel.h);
        }
        let t = t.moved(dy);
        Some(if t.panel.y < 0.0 { t.moved(-t.panel.y) } else { t })
    }

    /// The keyboard's height in pixels (0 when it is down), as the window reports it.
    pub fn set_keyboard_height(&mut self, h: f32) {
        self.keyboard_h = h.max(0.0);
    }

    /// The keyboard side's line changed: the letters now are `text`.
    pub fn on_prompt_text(&mut self, text: String) {
        if let Some(p) = self.phone_prompt.as_mut() {
            p.text.zeroize();
            p.text = text;
        }
    }

    /// A touch while the box is open: it keeps every touch to itself. Its two buttons
    /// answer; a tap anywhere else does nothing (as on a computer).
    pub(crate) fn prompt_touch(&mut self, kind: i32, x: f32, y: f32, db: &MangaDb) {
        if kind != 2 {
            return;
        }
        let Some(t) = self.phone_prompt_rects() else { return };
        if t.ok.contains(x, y) {
            self.prompt_confirm(db);
        } else if t.cancel.contains(x, y) {
            self.prompt_cancel();
        }
    }

    /// OK, or the keyboard's Done.
    pub fn prompt_confirm(&mut self, db: &MangaDb) {
        let password = self.tr("Password");
        let mismatch = self.tr("The two passwords didn't match. Try again.");
        let Some(p) = self.phone_prompt.as_mut() else { return };
        match p.submit(password, mismatch) {
            Step::More => {}
            Step::Text { kind, text } => {
                self.phone_prompt = None;
                self.on_prompt_result(kind, text, db);
            }
            Step::SignIn { tracker, user, password } => {
                self.phone_prompt = None;
                self.on_tracker_sign_in_answer(tracker, user, password);
            }
            Step::Password { kind, p1, p2 } => {
                self.phone_prompt = None;
                // The library works it out where it has the phone's services (see the app).
                self.private_submit = Some((kind, p1, p2));
            }
        }
    }

    /// Cancel, or the phone's Back: the box closes unanswered, and what a password was asked
    /// for does not happen later by surprise.
    pub fn prompt_cancel(&mut self) {
        if let Some(p) = self.phone_prompt.take()
            && p.private
        {
            self.pending_private_action = None;
        }
    }

    /// A new window took over: it has to be told about the typing line again.
    pub(crate) fn forget_prompt_input(&mut self) {
        self.prompt_sent = None;
    }
}
