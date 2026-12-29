//! The thread that owns sending. It keeps its own connection to the app's database, reads the
//! waiting updates, and sends them one title at a time at each site's pace. It also runs the
//! sign-in steps. Nothing here starts by itself: a shell starts it on the first tracking command.

use crate::accounts::{Account, load_accounts, remove_account, save_account};
use crate::api::{Api, Me, Remote, api};
use crate::clients::Client;
use crate::entry::{Found, ListEntry};
use crate::error::{EXTENSION_MISSING, TrackError, sort_reply};
use crate::extras::{self, AiringEntry, DiscoverItem, DiscoverKind, RemoteListItem, TitleMetadata};
use crate::http::{HttpReply, HttpRequest, Net};
use crate::link::TrackLink;
use crate::loopback::{LOOPBACK_PORT, Loopback};
use crate::queue::{Plan, STUCK_AFTER_MS, plan};
use crate::secret::Token;
use crate::signin::{self, RENEW_EARLY_MS, ReturnError, Returned};
use crate::store::{self, Connection, Field, LogResult, LogRow, QueueItem, Wish};
use zeroize::Zeroize;
use crate::trackers::{ANILIST, BANGUMI, HIKKA, KAVITA, MYANIMELIST, Media, Platform, SHIKIMORI, ScoreFormat, self_hosted, status_code, status_of, status_word_on, tracker};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum Job {
    /// Look at the waiting list now.
    Poke,
    SignIn { tracker: i32 },
    /// A name and password typed in the app (Kitsu, MangaUpdates). They are sent once and never kept.
    SignInPassword { tracker: i32, user: Token, password: Token },
    /// The address a sign-in ended on (from the phone's hand-off, the listener, or a paste).
    Returned { address: Token },
    CancelSignIn,
    /// The sign-in listener's time ran out with no return (sent by the listener's own forwarder).
    ListenerGaveUp { tracker: i32 },
    SignOut { tracker: i32 },
    Search { tracker: i32, media: Media, query: String, ticket: u64 },
    Look { manga_id: i64, tracker: i32, media: Media, found: Found },
    RetryNow,
    DropItem { id: i64 },
    MatchLibrary { tracker: i32, media: Media, titles: Vec<(i64, String)> },
    /// Read a self-hosted title from the server it belongs to (by the title's own address).
    MatchExtension { manga_id: i64, tracker: i32 },
    /// Ask a site who the saved sign-in belongs to (after a restore brought it in).
    CheckAccount { tracker: i32 },
    /// Auto cross-link other signed-in trackers using known cross-site IDs:
    /// each target is `(tracker_id, remote_id, via_mal_id_on_anilist)`.
    CrossLink { manga_id: i64, media: Media, targets: Vec<(i32, i64, bool)> },
    /// Pull fresh remote progress for all cloud trackers currently linked to `manga_id`.
    RefreshLinks { manga_id: i64, media: Media },
    /// Fetch a signed-in user's list from `tracker` for Import from tracker.
    FetchUserList { tracker: i32, media: Media, ticket: u64 },
    /// Fetch opt-in Title Detail enrichment (banner, rating, airing, relations, recommendations).
    FetchTitleMeta {
        manga_id: i64,
        media: Media,
        anilist_id: Option<i64>,
        mal_id: Option<i64>,
        title: String,
        alt_titles: Vec<String>,
        ticket: u64,
    },
    /// Lightweight opt-in metadata lookup for migration (title + official synonyms only;
    /// skips secondary multi-site ratings and never cancels Title Info requests).
    FetchMigrateMeta {
        manga_id: i64,
        media: Media,
        title: String,
        alt_titles: Vec<String>,
    },
    /// Fetch opt-in weekly anime airing schedule from AniList.
    FetchAiringSchedule { from_s: i64, to_s: i64, ticket: u64 },
    /// Fetch opt-in Browse discovery chart (Trending / Seasonal / Top Rated) from AniList.
    FetchDiscover { kind: DiscoverKind, media: Media, page: u32, season: Option<(String, i32)>, ticket: u64 },
    Stop,
}

#[derive(Clone, Debug)]
pub enum Event {
    OpenAddress { tracker: i32, address: Token },
    SignedIn { tracker: i32, name: String, score: ScoreFormat },
    SignInFailed { tracker: i32, why: String },
    /// The site said the name or password is wrong (the box asks again).
    SignInRefused { tracker: i32 },
    NeedsSignIn { tracker: i32 },
    SignedOut { tracker: i32, dropped: usize },
    Found { ticket: u64, tracker: i32, results: Result<Vec<Found>, String> },
    Looked { manga_id: i64, tracker: i32, found: Found, entry: Option<ListEntry> },
    /// A `Look` that could not be read (not the same as a title that is not on the list).
    LookFailed { manga_id: i64, tracker: i32, why: String },
    /// Fresh remote entry pulled for an already-linked tracker (two-way progress sync).
    LinkRefreshed { manga_id: i64, tracker: i32, progress: i32, total: i32 },
    Changed { manga_id: i64 },
    Waiting { count: usize },
    Idle,
    Matched { manga_id: i64, results: Vec<Found> },
    MatchDone,
    /// The library check stopped for a reason the person can read (not signed in, no connection).
    MatchFailed { why: String },
    UserList { ticket: u64, tracker: i32, media: Media, results: Result<Vec<RemoteListItem>, String> },
    TitleMeta { ticket: u64, manga_id: i64, result: Result<Option<TitleMetadata>, String> },
    MigrateMeta { manga_id: i64, result: Result<Option<TitleMetadata>, String> },
    AiringSchedule { ticket: u64, result: Result<Vec<AiringEntry>, String> },
    Discover { ticket: u64, kind: DiscoverKind, media: Media, page: u32, result: Result<(Vec<DiscoverItem>, bool), String> },
}

pub struct WorkerConfig {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub on: Platform,
    pub net: Box<dyn Net>,
    pub clients: fn(i32, Platform) -> Option<Client>,
    pub clock: fn() -> i64,
    /// The sign-in listener's port on a computer (the shipped one is `LOOPBACK_PORT`; 0 picks any).
    pub loopback_port: u16,
    /// How long the listener waits for a return (the shipped one is `LOOPBACK_WAIT`).
    pub loopback_wait: Duration,
    /// How requests for self-hosted sites travel (through the extension); None when there is no way yet.
    pub gate: Option<std::sync::Arc<dyn crate::http::SourceGate>>,
}

#[derive(Default)]
struct LatestTickets {
    meta: AtomicU64,
    discover: AtomicU64,
    airing: AtomicU64,
}

pub struct Worker {
    tx: Sender<Job>,
    latest: Arc<LatestTickets>,
}

impl Worker {
    pub fn spawn(cfg: WorkerConfig, events: impl Fn(Event) + Send + 'static) -> Worker {
        Self::spawn_inner(cfg, extras::meta_proxy_config(), events)
    }

    #[cfg(test)]
    pub(crate) fn spawn_with_meta_proxy(
        cfg: WorkerConfig,
        meta_proxy: Option<(String, Option<String>)>,
        events: impl Fn(Event) + Send + 'static,
    ) -> Worker {
        Self::spawn_inner(cfg, meta_proxy, events)
    }

    fn spawn_inner(
        cfg: WorkerConfig,
        meta_proxy: Option<(String, Option<String>)>,
        events: impl Fn(Event) + Send + 'static,
    ) -> Worker {
        let (tx, rx) = channel();
        let own = tx.clone();
        let latest = Arc::new(LatestTickets::default());
        let latest_bg = latest.clone();
        let started = std::thread::Builder::new().name("tracker-worker".into()).spawn(move || {
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            {
                unsafe extern "C" { fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32; }
                unsafe { let _ = pthread_set_qos_class_self_np(0x09, 0); }
            }
            #[cfg(target_os = "android")]
            {
                unsafe extern "C" { fn setpriority(which: i32, who: u32, prio: i32) -> i32; }
                unsafe { let _ = setpriority(0, 0, 10); }
            }
            #[cfg(windows)]
            {
                unsafe extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32; }
                unsafe { let _ = SetThreadPriority(GetCurrentThread(), -1); }
            }
            let mut core = Core::new(cfg, meta_proxy, Box::new(events), own, latest_bg);
            core.run(rx);
        });
        if started.is_err() {
            log::warn!("the tracker worker could not start");
        }
        Worker { tx, latest }
    }

    pub fn send(&self, job: Job) {
        match &job {
            Job::FetchTitleMeta { ticket, .. } => self.latest.meta.store(*ticket, Ordering::Relaxed),
            Job::FetchDiscover { ticket, .. } => self.latest.discover.store(*ticket, Ordering::Relaxed),
            Job::FetchAiringSchedule { ticket, .. } => self.latest.airing.store(*ticket, Ordering::Relaxed),
            _ => {}
        }
        let _ = self.tx.send(job);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Stop);
    }
}

/// Why a step of a send stopped.
enum Halt {
    Fail(TrackError),
    /// The site's pace is used up for now; nothing was changed.
    Rate,
}

impl From<TrackError> for Halt {
    fn from(e: TrackError) -> Halt {
        Halt::Fail(e)
    }
}

enum Outcome {
    Done,
    Rate,
    SignedOut,
}

/// No chain of requests for one action is longer than this.
const MAX_CHAIN: usize = 8;

struct Core {
    cfg: WorkerConfig,
    conn: Option<Connection>,
    events: Box<dyn Fn(Event) + Send>,
    own: Sender<Job>,
    loopback: Option<Loopback>,
    /// The port the listener is really on (the shipped one unless a test asked for another).
    listener_port: u16,
    signing_in: Option<i32>,
    /// When each site was last asked, for its pace.
    window: HashMap<i32, VecDeque<i64>>,
    /// After a database trouble, do not try again before this.
    cool_until: i64,
    /// The library check in progress: the titles still to search, one at a time at the site's pace.
    matching: Option<Matching>,
    /// Looks the site's pace had no place for yet, in the order they were asked.
    looks: VecDeque<LookJob>,
    /// Kavita's tokens by source, kept for the worker's life and never written anywhere.
    kavita_tokens: HashMap<i64, Token>,
    /// Jobs that arrived while a sign-in waited for its reply, to be heard next and in order.
    deferred: VecDeque<Job>,
    /// Latest enqueued tickets for cancellable third-party fetches so superseded jobs skip fast.
    latest: Arc<LatestTickets>,
    /// Per-tracker minimum backoff timestamp when a due queue item could not advance, preventing busy-spins.
    halted_until: HashMap<i32, i64>,
    /// Optional edge cache proxy `(base_url, optional_access_key)` for public third-party metadata.
    meta_proxy: Option<(String, Option<String>)>,
    /// Per-host cooldown timestamps (ms) after HTTP 429 / 5xx / timeout on edge proxy or secondary score hosts.
    extra_host_cool: HashMap<&'static str, i64>,
}

/// A look that waits for a place in the site's pace.
enum LookJob {
    Title(i64, i32, Media, Found),
    /// A self-hosted title read by its own address.
    Extension(i64, i32),
}

impl LookJob {
    fn tracker(&self) -> i32 {
        match self {
            LookJob::Title(_, t, ..) | LookJob::Extension(_, t) => *t,
        }
    }
}

struct Matching {
    tracker: i32,
    media: Media,
    todo: VecDeque<(i64, String)>,
}

fn plain(e: &TrackError) -> String {
    match e {
        TrackError::SignedOut => "Sign in again.".to_string(),
        other => {
            let mut w = other.words();
            if let Some(c) = w.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            w + "."
        }
    }
}

/// What a wish says in the log: "chapter 43", "status Completed", "added to the list".
pub fn describe(w: &Wish) -> String {
    match w.field {
        Field::Progress => format!("{} {}", if w.media == Media::Anime { "episode" } else { "chapter" }, w.value as i64),
        Field::Status => match status_of(w.tracker, w.value as i32) {
            Some(s) => format!("status {}", status_word_on(w.tracker, s, w.media)),
            None => "status".to_string(),
        },
        Field::Score => format!("score {}", w.value),
        Field::Start => "start date".to_string(),
        Field::Finish => "finish date".to_string(),
        Field::Private => "private".to_string(),
        Field::Add => "added to the list".to_string(),
        Field::Remove => "removed from the list".to_string(),
    }
}

impl Core {
    fn new(
        cfg: WorkerConfig,
        meta_proxy: Option<(String, Option<String>)>,
        events: Box<dyn Fn(Event) + Send>,
        own: Sender<Job>,
        latest: Arc<LatestTickets>,
    ) -> Core {
        let mut c = Core {
            cfg,
            conn: None,
            events,
            own,
            loopback: None,
            listener_port: LOOPBACK_PORT,
            signing_in: None,
            window: HashMap::new(),
            cool_until: 0,
            matching: None,
            looks: VecDeque::new(),
            kavita_tokens: HashMap::new(),
            deferred: VecDeque::new(),
            latest,
            halted_until: HashMap::new(),
            meta_proxy,
            extra_host_cool: HashMap::new(),
        };
        c.open();
        c
    }

    fn open(&mut self) {
        if self.conn.is_some() {
            return;
        }
        match store::open_connection(&self.cfg.db_path) {
            Ok(c) => self.conn = Some(c),
            Err(_) => log::warn!("the tracker worker could not open the database"),
        }
    }

    fn now(&self) -> i64 {
        (self.cfg.clock)()
    }

    fn say(&self, e: Event) {
        (self.events)(e);
    }

    fn run(&mut self, rx: Receiver<Job>) {
        self.round(true);
        loop {
            self.match_step();
            let now = self.now();
            let wait_ms = self.next_wake(now).map_or(60_000, |t| (t - now).clamp(0, 60_000));
            let next = match self.deferred.pop_front() {
                Some(j) => Ok(j),
                None => rx.recv_timeout(Duration::from_millis(wait_ms.max(20) as u64)),
            };
            let notify_round = match next {
                Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(job) => {
                    let is_extra = |j: &Job| {
                        matches!(
                            j,
                            Job::FetchDiscover { .. }
                                | Job::FetchTitleMeta { .. }
                                | Job::FetchMigrateMeta { .. }
                                | Job::FetchAiringSchedule { .. }
                                | Job::FetchUserList { .. }
                        )
                    };
                    let mut wants_round = !is_extra(&job);
                    let mut stop = self.handle(job, &rx);
                    while !stop {
                        let more = match self.deferred.pop_front() {
                            Some(j) => Ok(j),
                            None => rx.try_recv(),
                        };
                        match more {
                            Ok(j) => {
                                wants_round |= !is_extra(&j);
                                stop = self.handle(j, &rx);
                            }
                            Err(_) => break,
                        }
                    }
                    if stop {
                        break;
                    }
                    wants_round
                }
                Err(RecvTimeoutError::Timeout) => false,
            };
            self.round(notify_round);
        }
        self.loopback = None;
    }

    /// Returns true to stop.
    fn handle(&mut self, job: Job, rx: &Receiver<Job>) -> bool {
        match job {
            Job::Stop => return true,
            Job::Poke => {}
            Job::SignIn { tracker } => self.sign_in(tracker),
            Job::SignInPassword { tracker, user, password } => self.sign_in_password(tracker, user, password, rx),
            Job::Returned { address } => self.returned(address),
            Job::CancelSignIn => self.cancel_sign_in(),
            Job::ListenerGaveUp { tracker } => {
                if self.signing_in == Some(tracker) {
                    self.cancel_sign_in();
                    self.say(Event::SignInFailed { tracker, why: "The sign-in took too long. Try again.".into() });
                }
            }
            Job::SignOut { tracker } => self.sign_out(tracker),
            Job::Search { tracker, media, query, ticket } => self.search(tracker, media, &query, ticket),
            Job::Look { manga_id, tracker, media, found } => {
                // One title answers at once; a crowd (a library being linked) waits its turn.
                if self.looks.is_empty() && self.pace_has_room(tracker, self.now()) {
                    self.look(manga_id, tracker, media, found);
                } else {
                    self.looks.push_back(LookJob::Title(manga_id, tracker, media, found));
                }
            }
            Job::MatchExtension { manga_id, tracker } => {
                if self.looks.is_empty() && self.pace_has_room(tracker, self.now()) {
                    self.match_extension(manga_id, tracker);
                } else {
                    self.looks.push_back(LookJob::Extension(manga_id, tracker));
                }
            }
            Job::CheckAccount { tracker } => self.check_account(tracker),
            Job::RetryNow => {
                if let Some(c) = &self.conn {
                    let _ = store::retry_now(c, (self.cfg.clock)());
                }
            }
            Job::DropItem { id } => {
                if let Some(c) = &self.conn {
                    let _ = store::drop_item(c, id);
                }
            }
            Job::MatchLibrary { tracker, media, titles } => {
                // No titles: the check is over and the rest is never searched.
                self.matching = (!titles.is_empty()).then(|| Matching { tracker, media, todo: titles.into() });
            }
            Job::CrossLink { manga_id, media, targets } => self.cross_link(manga_id, media, targets),
            Job::RefreshLinks { manga_id, media } => self.refresh_links(manga_id, media),
            Job::FetchUserList { tracker, media, ticket } => self.fetch_user_list(tracker, media, ticket),
            Job::FetchTitleMeta { manga_id, media, anilist_id, mal_id, title, alt_titles, ticket } => {
                if self.latest.meta.load(Ordering::Relaxed) == ticket {
                    self.fetch_title_meta(manga_id, media, anilist_id, mal_id, &title, &alt_titles, ticket);
                }
            }
            Job::FetchMigrateMeta { manga_id, media, title, alt_titles } => {
                self.fetch_migrate_meta(manga_id, media, &title, &alt_titles);
            }
            Job::FetchAiringSchedule { from_s, to_s, ticket } => {
                if self.latest.airing.load(Ordering::Relaxed) == ticket {
                    self.fetch_airing_schedule(from_s, to_s, ticket);
                }
            }
            Job::FetchDiscover { kind, media, page, season, ticket } => {
                if self.latest.discover.load(Ordering::Relaxed) == ticket {
                    self.fetch_discover(kind, media, page, season, ticket);
                }
            }
        }
        false
    }

    // ---- pace ----

    /// Asks the site, counting the request against its pace. `limited` requests are refused when
    /// the pace is used up; the others (sign-in, search) are counted but never held back.
    fn raw(&mut self, tracker: i32, req: &HttpRequest, limited: bool) -> Result<HttpReply, Halt> {
        // A request for an extension with no gate to send it through is not sent and not counted.
        if req.via_source.is_some() && self.cfg.gate.is_none() {
            return Err(missing_extension());
        }
        let now = self.now();
        let per = tracker_per_minute(tracker);
        let w = self.window.entry(tracker).or_default();
        while w.front().is_some_and(|&t| now - t >= 60_000) {
            w.pop_front();
        }
        if limited && w.len() >= per {
            return Err(Halt::Rate);
        }
        w.push_back(now);
        let sent = match (req.via_source, &self.cfg.gate) {
            (Some(source), Some(gate)) => gate.send(source, req).map_err(|m| if m == EXTENSION_MISSING { m } else { "could not reach the server".to_string() }),
            _ => self.cfg.net.send(req),
        };
        sent.map_err(|m| Halt::Fail(TrackError::Temporary(m)))
    }

    /// Whether this many more requests fit in the site's pace right now.
    fn room(&mut self, tracker: i32, need: usize) -> bool {
        let now = self.now();
        let per = tracker_per_minute(tracker);
        let w = self.window.entry(tracker).or_default();
        while w.front().is_some_and(|&t| now - t >= 60_000) {
            w.pop_front();
        }
        w.len() + need <= per
    }

    /// When the site's pace frees up a place.
    fn release(&self, tracker: i32) -> Option<i64> {
        self.window.get(&tracker).and_then(|w| w.front()).map(|t| t + 60_000)
    }

    // ---- authorised calls ----

    /// Swaps the renewal token for a new access token. It is asked with the registration that
    /// issued the token (the app holds both the phone's and the computer's), so a sign-in
    /// restored from the other kind of device still renews. When that is not known, this
    /// device's own is tried first and, if the site does not know it, the other one once.
    fn renew(&mut self, acct: &mut Account) -> Result<(), Halt> {
        let Some(old) = acct.renew.clone() else { return Err(TrackError::SignedOut.into()) };
        let other = |p: Platform| if p == Platform::Phone { Platform::Desktop } else { Platform::Phone };
        let (first, second) = match acct.client {
            Some(p) => (p, None),
            None => (self.cfg.on, Some(other(self.cfg.on))),
        };
        let mut tried = first;
        let mut reply = self.renew_with(acct.tracker, tried, &old)?;
        if let (true, Some(p)) = (signin::client_refused(&reply.body), second) {
            if (self.cfg.clients)(acct.tracker, p).is_some() {
                tried = p;
                reply = self.renew_with(acct.tracker, tried, &old)?;
            }
        }
        // A site that does not know the client asking to renew can never renew this token: the
        // person signs in again, rather than every call failing for good with no word of it.
        let new = match self.read_token_reply(acct.tracker, &reply) {
            Err(TrackError::Permanent(_)) if signin::client_refused(&reply.body) => return Err(TrackError::SignedOut.into()),
            other => other?,
        };
        acct.token = new.token;
        acct.renew = new.renew.or(Some(old));
        acct.expires_ms = new.expires_ms;
        acct.expired = false;
        acct.client = Some(tried);
        if save_account(&self.cfg.data_dir, acct).is_err() {
            log::warn!("a renewed sign-in could not be saved");
        }
        Ok(())
    }

    fn renew_with(&mut self, tracker: i32, on: Platform, old: &Token) -> Result<HttpReply, Halt> {
        let Some(c) = (self.cfg.clients)(tracker, on) else { return Err(TrackError::SignedOut.into()) };
        let Some(req) = signin::renew(tracker, &c, old) else { return Err(TrackError::SignedOut.into()) };
        self.raw(tracker, &req, false)
    }

    /// Keeps a token with no renewal token alive (Hikka): two requests with it, the second says
    /// when it now ends. A refusal means the person has to sign in again.
    fn extend(&mut self, acct: &mut Account) -> Result<(), Halt> {
        let Some(reqs) = signin::extend(acct.tracker, &acct.token) else { return Ok(()) };
        let mut last = None;
        for req in &reqs {
            let reply = self.raw(acct.tracker, req, false)?;
            match reply.status {
                // Any refusal of the token itself is "sign in again".
                400..=428 | 430..=499 => return Err(TrackError::SignedOut.into()),
                _ => sort_reply(&reply)?,
            }
            last = Some(reply);
        }
        let Some(reply) = last else { return Ok(()) };
        acct.expires_ms = signin::read_extension(acct.tracker, &reply.body)?;
        if save_account(&self.cfg.data_dir, acct).is_err() {
            log::warn!("a kept-alive sign-in could not be saved");
        }
        Ok(())
    }

    /// Reads the reply of a token request. A refusal comes with a body that says why.
    fn read_token_reply(&self, tracker: i32, reply: &HttpReply) -> Result<Account, TrackError> {
        match reply.status {
            200..=299 | 400 | 401 => signin::read_tokens(tracker, &reply.body, self.now()),
            _ => Err(sort_reply(reply).err().unwrap_or(TrackError::Temporary("the site answered oddly".into()))),
        }
    }

    /// One request with the account's token. A site that takes renewal tokens gets one renewal
    /// and one more try when it says the token is no good.
    fn authed(&mut self, acct: &mut Account, limited: bool, renewed: &mut bool, build: &dyn Fn(&Token) -> HttpRequest) -> Result<HttpReply, Halt> {
        self.authed_with(acct, limited, renewed, &|_| false, build)
    }

    /// Like `authed`, but a reply `accept` likes is handed back as it is instead of being sorted
    /// into trouble (a 404 inside a chain, Kitsu's 500 for an entry already gone).
    fn authed_with(
        &mut self,
        acct: &mut Account,
        limited: bool,
        renewed: &mut bool,
        accept: &dyn Fn(&HttpReply) -> bool,
        build: &dyn Fn(&Token) -> HttpRequest,
    ) -> Result<HttpReply, Halt> {
        let tracker = acct.tracker;
        // A token about to end is swapped before it does, so no request is wasted on a refusal.
        if !*renewed && acct.renew.is_some() && acct.expires_ms != 0 && acct.expires_ms - RENEW_EARLY_MS <= self.now() {
            *renewed = true;
            self.renew(acct)?;
        }
        if !*renewed && acct.renew.is_none() && tracker == HIKKA && acct.expires_ms != 0 && acct.expires_ms - RENEW_EARLY_MS <= self.now() {
            *renewed = true;
            self.extend(acct)?;
        }
        let first = self.raw(tracker, &build(&acct.token), limited)?;
        if accept(&first) {
            return Ok(first);
        }
        match sort_reply(&first) {
            Ok(()) => Ok(first),
            Err(TrackError::SignedOut) if !*renewed && acct.renew.is_some() => {
                *renewed = true;
                self.renew(acct)?;
                let again = self.raw(tracker, &build(&acct.token), limited)?;
                if accept(&again) {
                    return Ok(again);
                }
                sort_reply(&again)?;
                Ok(again)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Reads the list entry: the first request, then each the site asks for after it. A 404 on
    /// the first means "not on the list" when the site says so; a 404 later is the site's to read.
    fn fetch_entry(&mut self, acct: &mut Account, site: &dyn Api, r: &Remote, media: Media, limited: bool, renewed: &mut bool) -> Result<Option<ListEntry>, Halt> {
        let missing_ok = site.missing_is_404();
        let first = self.authed_with(acct, limited, renewed, &|x| missing_ok && x.status == 404, &|t| site.get_entry(r, media, t))?;
        if first.status == 404 {
            return Ok(None);
        }
        let mut got = vec![first];
        while got.len() < MAX_CHAIN && site.entry_more(r, media, &got, &acct.token).is_some() {
            let step = self.authed_with(acct, limited, renewed, &|x| x.status == 404, &|t| site.entry_more(r, media, &got, t).unwrap_or_default())?;
            got.push(step);
        }
        Ok(site.read_entry_all(&got, media)?)
    }

    /// Kavita's token for a source: the one kept, or a new one asked for with the key and address
    /// the extension saved. The key rides in the request's address, which is wiped once sent.
    fn kavita_token(&mut self, tracker: i32, source: i64) -> Result<Token, Halt> {
        if let Some(t) = self.kavita_tokens.get(&source) {
            return Ok(t.clone());
        }
        let Some(gate) = self.cfg.gate.clone() else { return Err(missing_extension()) };
        let (Some(api_url), Some(key)) = (gate.setting(source, "APIURL"), gate.setting(source, "APIKEY")) else { return Err(missing_extension()) };
        let mut req = crate::kavita::authenticate(api_url.expose(), &key);
        drop(key);
        let sent = self.raw(tracker, &req, false);
        req.url.zeroize();
        drop(req);
        let reply = sent?;
        sort_reply(&reply)?;
        let token = crate::kavita::read_token(&reply.body)?;
        self.kavita_tokens.insert(source, token.clone());
        Ok(token)
    }

    /// Runs a call for a self-hosted title with a stand-in account (no sign-in; Kavita's token
    /// as the token). A refused Kavita token is dropped and asked for once more; a refusal after
    /// that is a trouble that passes, never "sign in again".
    fn hosted_run<T>(&mut self, tracker: i32, source: i64, run: &mut dyn FnMut(&mut Self, &mut Account) -> Result<T, Halt>) -> Result<T, Halt> {
        let mut second = false;
        loop {
            let token = if tracker == KAVITA { self.kavita_token(tracker, source).map_err(|h| match h {
                Halt::Fail(e) => Halt::Fail(hosted_trouble(e)),
                other => other,
            })? } else { Token::new(String::new()) };
            let mut acct = Account { tracker, token, renew: None, expires_ms: 0, expired: false, user: String::new(), client: None };
            match run(self, &mut acct) {
                Err(Halt::Fail(TrackError::SignedOut)) => {
                    if tracker == KAVITA {
                        self.kavita_tokens.remove(&source);
                        if !second {
                            second = true;
                            continue;
                        }
                    }
                    return Err(Halt::Fail(hosted_trouble(TrackError::SignedOut)));
                }
                other => return other,
            }
        }
    }

    fn mark_signed_out(&mut self, acct: &mut Account) {
        acct.expired = true;
        let _ = save_account(&self.cfg.data_dir, acct);
        self.say(Event::NeedsSignIn { tracker: acct.tracker });
    }

    // ---- the waiting list ----

    fn round(&mut self, notify_if_empty: bool) {
        self.open();
        let Some(conn) = self.conn.take() else {
            if notify_if_empty {
                self.say(Event::Idle);
            }
            return;
        };
        let now = self.now();
        let (ok, ran_due) = self.send_due(&conn, now);
        if !ok {
            self.cool_until = now + 5_000;
        }
        if notify_if_empty || ran_due || !ok {
            if let Ok(n) = store::waiting(&conn) {
                self.say(Event::Waiting { count: n });
            }
            self.say(Event::Idle);
        }
        self.conn = Some(conn);
    }

    /// Sends what is due. Returns `(db_ok, ran_any_due)`.
    fn send_due(&mut self, conn: &Connection, now: i64) -> (bool, bool) {
        let Ok(due) = store::due(conn, now) else { return (false, false) };
        if due.is_empty() {
            self.halted_until.clear();
            return (true, false);
        }
        let mut accounts = load_accounts(&self.cfg.data_dir);
        // One group per title per site, in the order of the oldest wish in it.
        let mut groups: Vec<((i32, i64), Vec<QueueItem>)> = Vec::new();
        for it in due {
            let key = (it.wish.tracker, it.wish.manga_id);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(it),
                None => groups.push((key, vec![it])),
            }
        }
        let mut halted: Vec<i32> = Vec::new();
        let mut ran_any = false;
        for ((tracker, _), items) in groups {
            if halted.contains(&tracker) {
                continue;
            }
            let Some(acct) = accounts.iter_mut().find(|a| a.tracker == tracker && !a.expired) else { continue };
            ran_any = true;
            match self.send_group(conn, acct, &items, now) {
                Ok(Outcome::Done) => {
                    self.halted_until.remove(&tracker);
                }
                Ok(Outcome::Rate) => {
                    let until = self.release(tracker).filter(|&t| t > now).unwrap_or(now + 5_000);
                    self.halted_until.insert(tracker, until);
                    halted.push(tracker);
                }
                Ok(Outcome::SignedOut) => {
                    self.halted_until.remove(&tracker);
                    halted.push(tracker);
                }
                Err(_) => return (false, ran_any),
            }
        }
        (true, ran_any)
    }

    /// When the worker should next wake by itself, or None for no hurry. Sites with no usable
    /// sign-in and items that are stuck or paused never wake it.
    fn next_wake(&self, now: i64) -> Option<i64> {
        if let Some(tracker) = self.looks.front().map(LookJob::tracker) {
            return Some(if self.pace_has_room(tracker, now) { now } else { self.release(tracker).unwrap_or(now + 1_000) });
        }
        if let Some(m) = &self.matching {
            // A title waits for a place in the site's pace.
            let at = if self.pace_has_room(m.tracker, now) { now } else { self.release(m.tracker).unwrap_or(now + 1_000) };
            return Some(at);
        }
        if now < self.cool_until {
            return Some(self.cool_until);
        }
        let conn = self.conn.as_ref()?;
        let wakes = store::wake_by_tracker(conn).ok()?;
        if wakes.is_empty() {
            return None;
        }
        let accounts = load_accounts(&self.cfg.data_dir);
        wakes
            .into_iter()
            .filter(|(t, _)| accounts.iter().any(|a| a.tracker == *t && !a.expired))
            .map(|(t, at)| {
                if at <= now {
                    let pace_wait = self.release(t).filter(|&r| r > now && self.pace_full(t, now));
                    let halt_wait = self.halted_until.get(&t).copied().filter(|&h| h > now);
                    pace_wait.or(halt_wait).unwrap_or(at)
                } else {
                    at
                }
            })
            .min()
    }

    fn pace_has_room(&self, tracker: i32, now: i64) -> bool {
        self.window.get(&tracker).map_or(0, |w| w.iter().filter(|&&t| now - t < 60_000).count()) < tracker_per_minute(tracker)
    }

    fn pace_full(&self, tracker: i32, now: i64) -> bool {
        self.window.get(&tracker).is_some_and(|w| w.iter().filter(|&&t| now - t < 60_000).count() + 2 > tracker_per_minute(tracker))
    }

    fn log(&self, conn: &Connection, tracker: i32, w: &Wish, result: LogResult, why: &str) {
        let row = LogRow { at_ms: self.now(), tracker, title: w.title.clone(), what: describe(w), result, why: why.to_string() };
        let _ = store::log(conn, &row);
    }

    /// Sends everything waiting for one title on one site.
    fn send_group(&mut self, conn: &Connection, acct: &mut Account, items: &[QueueItem], now: i64) -> Result<Outcome, rusqlite::Error> {
        let tracker = acct.tracker;
        let manga_id = items[0].wish.manga_id;
        let media = items[0].wish.media;
        let Some(site) = api(tracker) else { return Ok(Outcome::Done) };
        let hosted_site = self_hosted(tracker);
        // A self-hosted server keeps progress only: every other wish is logged and let go.
        let kept: Vec<QueueItem>;
        let items = if hosted_site {
            kept = items.iter().filter(|i| i.wish.field == Field::Progress).cloned().collect();
            for it in items.iter().filter(|i| i.wish.field != Field::Progress) {
                store::done(conn, it.id)?;
                self.log(conn, tracker, &it.wish, LogResult::Skipped, "this site keeps progress only");
            }
            if kept.is_empty() {
                return Ok(Outcome::Done);
            }
            &kept[..]
        } else {
            items
        };
        let wishes: Vec<Wish> = items.iter().map(|i| i.wish.clone()).collect();
        let link = store::get_link(conn, manga_id, tracker)?;
        let removing = wishes.iter().find(|w| w.field == Field::Remove);
        let remote_id = match (&link, removing) {
            (Some(l), _) => l.remote_id,
            // A remove carries the site's own number, so it still works once the link is gone.
            (None, Some(r)) => r.value as i64,
            (None, None) => {
                for it in items {
                    store::done(conn, it.id)?;
                    self.log(conn, tracker, &it.wish, LogResult::Skipped, "the title is not linked to this site any more");
                }
                return Ok(Outcome::Done);
            }
        };
        // A self-hosted title is read where it is kept: its source and its address there.
        let hosted: Option<(i64, String)> = if hosted_site {
            match store::title_source(conn, manga_id)?.filter(|(source, url)| *source != 0 && !url.is_empty()) {
                Some(own) => Some(own),
                None => {
                    for it in items {
                        store::done(conn, it.id)?;
                        self.log(conn, tracker, &it.wish, LogResult::Skipped, "the title has no address on its source");
                    }
                    return Ok(Outcome::Done);
                }
            }
        } else {
            None
        };
        if !self.room(tracker, 2) {
            return Ok(Outcome::Rate);
        }
        if let Err(h) = self.ensure_user(acct, site) {
            return self.after_halt(conn, acct, items, h, now);
        }
        let ran = match &hosted {
            Some((source, _)) => {
                let source = *source;
                self.hosted_run(tracker, source, &mut |me, a| me.group_requests(conn, a, site, &wishes, link.as_ref(), remote_id, media, now, hosted.as_ref())).map(|mut done| {
                    if done.error == Some(TrackError::SignedOut) && tracker == KAVITA {
                        self.kavita_tokens.remove(&source);
                    }
                    done.error = done.error.take().map(hosted_trouble);
                    done
                })
            }
            None => self.group_requests(conn, acct, site, &wishes, link.as_ref(), remote_id, media, now, None),
        };
        match ran {
            Ok(done) => {
                for (i, it) in items.iter().enumerate() {
                    if done.unsent.contains(&i) {
                        // Left waiting: a trouble that will pass hurts only itself.
                        if let Some(e) = &done.error {
                            store::failed(conn, it.id, e, now)?;
                        }
                    } else {
                        store::done(conn, it.id)?;
                    }
                }
                for (w, result, why) in done.log {
                    self.log(conn, tracker, &w, result, &why);
                }
                if done.changed {
                    self.say(Event::Changed { manga_id });
                }
                if let Some(e) = done.error {
                    if e == TrackError::SignedOut {
                        self.mark_signed_out(acct);
                        return Ok(Outcome::SignedOut);
                    }
                }
                Ok(if done.rate { Outcome::Rate } else { Outcome::Done })
            }
            Err(h) => self.after_halt(conn, acct, items, h, now),
        }
    }

    /// What a halt before or during a group means for its waiting items.
    fn after_halt(&mut self, conn: &Connection, acct: &mut Account, items: &[QueueItem], h: Halt, now: i64) -> Result<Outcome, rusqlite::Error> {
        let tracker = acct.tracker;
        match h {
            Halt::Rate => Ok(Outcome::Rate),
            Halt::Fail(e) => {
                for it in items {
                    store::failed(conn, it.id, &e, now)?;
                    let stuck = now - it.made_ms >= STUCK_AFTER_MS;
                    self.log(conn, tracker, &it.wish, if stuck { LogResult::Stuck } else { LogResult::Waiting }, &e.words());
                }
                if e == TrackError::SignedOut {
                    self.mark_signed_out(acct);
                    return Ok(Outcome::SignedOut);
                }
                Ok(Outcome::Done)
            }
        }
    }

    /// Shikimori and Bangumi name the person in their addresses. An account that lacks it (one
    /// taken from a backup) asks the site once before the first send and keeps the answer.
    fn ensure_user(&mut self, acct: &mut Account, site: &dyn Api) -> Result<(), Halt> {
        if !acct.user.is_empty() || !matches!(acct.tracker, SHIKIMORI | BANGUMI) {
            return Ok(());
        }
        let mut renewed = false;
        let reply = self.authed(acct, true, &mut renewed, &|t| site.whoami(t))?;
        let me = site.read_whoami(&reply.body)?;
        acct.user = me.user;
        if save_account(&self.cfg.data_dir, acct).is_err() {
            log::warn!("the site's user could not be saved");
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn group_requests(
        &mut self,
        conn: &Connection,
        acct: &mut Account,
        site: &dyn Api,
        wishes: &[Wish],
        link: Option<&TrackLink>,
        remote_id: i64,
        media: Media,
        now: i64,
        hosted: Option<&(i64, String)>,
    ) -> Result<GroupDone, Halt> {
        let tracker = acct.tracker;
        let mut renewed = false;
        let user = acct.user.clone();
        // A link's own address wins; a self-hosted title with none is read at its address on the source.
        let link_url = link.map_or("", |l| l.tracking_url.as_str());
        let url = if link_url.is_empty() { hosted.map_or("", |h| h.1.as_str()) } else { link_url };
        let base = Remote {
            id: remote_id,
            entry_id: link.map_or(0, |l| l.library_id),
            url,
            user: &user,
            source: hosted.map_or(0, |h| h.0),
            current: None,
        };
        let entry = self.fetch_entry(acct, site, &base, media, true, &mut renewed)?;
        let mut out = GroupDone { log: Vec::new(), changed: false, refused: Vec::new(), unsent: Vec::new(), rate: false, error: None };

        if wishes.iter().any(|w| w.field == Field::Remove) {
            match &entry {
                None => {
                    for w in wishes {
                        out.log.push((w.clone(), LogResult::Skipped, "it was not on the list".into()));
                    }
                }
                Some(e) => {
                    let gone = Remote { entry_id: e.entry_id, current: Some(e), ..base };
                    self.authed_with(acct, true, &mut renewed, &|x| site.remove_done(x), &|t| site.remove(&gone, media, t))?;
                    for w in wishes {
                        let (r, why) = if w.field == Field::Remove { (LogResult::Sent, "") } else { (LogResult::Skipped, "the entry was removed") };
                        out.log.push((w.clone(), r, why.to_string()));
                    }
                }
            }
            return Ok(out);
        }

        let link = link.cloned().unwrap_or_default();
        let tz = wishes[0].tz_offset_ms;
        match self.write_wishes(conn, acct, site, wishes, &link, entry.as_ref(), &base, media, tz, now, &mut renewed) {
            Ok(Written { log, changed }) => {
                out.log.extend(log);
                out.changed |= changed;
            }
            // The site refused the whole write for good. With several changes in it, try them one
            // at a time: the refused one is failed and the others still go out.
            Err(Halt::Fail(TrackError::Permanent(why))) if wishes.len() == 1 => {
                log::info!("a {} change was refused for good: {why}", describe(&wishes[0]));
                out.log.push((wishes[0].clone(), LogResult::Failed, TrackError::Permanent(why).words()));
                out.refused.push(0);
            }
            Err(Halt::Fail(TrackError::Permanent(_))) => {
                let mut link = link;
                let mut entry = entry;
                for (i, w) in wishes.iter().enumerate() {
                    let one = std::slice::from_ref(w);
                    match self.write_wishes(conn, acct, site, one, &link, entry.as_ref(), &base, media, tz, now, &mut renewed) {
                        Ok(Written { log, changed }) => {
                            out.log.extend(log);
                            out.changed |= changed;
                            if let Ok(Some(l)) = store::get_link(conn, w.manga_id, tracker) {
                                link = l;
                            }
                            if let Some(e) = entry.as_mut().filter(|_| changed) {
                                e.progress = link.last_chapter_read as i32;
                            }
                        }
                        Err(Halt::Fail(TrackError::Permanent(why))) => {
                            log::info!("a {} change was refused for good: {why}", describe(w));
                            out.log.push((w.clone(), LogResult::Failed, TrackError::Permanent(why).words()));
                            out.refused.push(i);
                        }
                        Err(Halt::Rate) => {
                            out.unsent.extend(i..wishes.len());
                            out.rate = true;
                            break;
                        }
                        Err(Halt::Fail(e)) => {
                            out.unsent.extend(i..wishes.len());
                            out.error = Some(e);
                            break;
                        }
                    }
                }
            }
            Err(h) => return Err(h),
        }
        Ok(out)
    }

    /// Plans and sends one set of changes for a title that is on the list or about to be.
    #[allow(clippy::too_many_arguments)]
    fn write_wishes(
        &mut self,
        conn: &Connection,
        acct: &mut Account,
        site: &dyn Api,
        wishes: &[Wish],
        link: &TrackLink,
        entry: Option<&ListEntry>,
        base: &Remote,
        media: Media,
        tz: i64,
        now: i64,
        renewed: &mut bool,
    ) -> Result<Written, Halt> {
        let tracker = acct.tracker;
        let mut out = Written { log: Vec::new(), changed: false };
        let (write, adding) = match plan(wishes, link, entry, now) {
            Plan::Nothing(reason) => {
                if let Some(e) = entry {
                    let fresh = refreshed(link, e, tracker, false, now);
                    if fresh != *link && store::save_link(conn, wishes[0].manga_id, &fresh).is_ok() {
                        out.changed = true;
                    }
                }
                for w in wishes {
                    out.log.push((w.clone(), LogResult::Skipped, reason.into()));
                }
                return Ok(out);
            }
            Plan::Send(w) => (w, false),
            Plan::Add(w) => (w, true),
        };
        let here = if adding { None } else { entry };
        let rem = Remote { entry_id: here.map_or(0, |e| e.entry_id), current: here, ..*base };
        let first = self.authed(acct, true, renewed, &|t| site.save(&rem, media, &write, tz, t))?;
        let mut got = vec![first];
        // The rest of a change that takes several requests goes out once the first has: it is
        // counted against the pace but never held back, so a change is not left half done.
        while got.len() < MAX_CHAIN && site.save_more(&rem, media, &write, tz, &got, &acct.token).is_some() {
            let step = self.authed_with(acct, false, renewed, &|x| x.status == 404, &|t| site.save_more(&rem, media, &write, tz, &got, t).unwrap_or_default())?;
            got.push(step);
        }
        let saved = site.read_saved_all(&got, media, &write, &rem)?;
        let fresh = refreshed(link, &saved, tracker, true, now);
        if store::save_link(conn, wishes[0].manga_id, &fresh).is_ok() {
            out.changed = true;
        }
        for w in wishes {
            let held_back = w.field == Field::Progress && write.progress.is_none();
            if held_back {
                out.log.push((w.clone(), LogResult::Skipped, "the list is already further".into()));
            } else {
                out.log.push((w.clone(), LogResult::Sent, String::new()));
            }
        }
        Ok(out)
    }

    // ---- signing in and out ----

    fn sign_in(&mut self, tracker: i32) {
        self.loopback = None;
        let Some(client) = (self.cfg.clients)(tracker, self.cfg.on) else {
            self.say(Event::SignInFailed { tracker, why: "This build cannot sign in to that site yet.".into() });
            return;
        };
        let address = match signin::begin(&self.cfg.data_dir, tracker, self.cfg.on, &client, self.now()) {
            Ok(a) => a,
            Err(_) => {
                self.say(Event::SignInFailed { tracker, why: "The sign-in could not be started.".into() });
                return;
            }
        };
        self.signing_in = Some(tracker);
        if self.cfg.on == Platform::Desktop {
            let dir = self.cfg.data_dir.clone();
            let accept = Box::new(move |p: &str| signin::return_matches(&dir, tracker, p));
            match Loopback::start(self.cfg.loopback_port, self.cfg.loopback_wait, accept) {
                Ok((lb, rx)) => {
                    self.listener_port = lb.port();
                    let gave_up = lb.gave_up_flag();
                    self.loopback = Some(lb);
                    let own = self.own.clone();
                    let _ = std::thread::Builder::new().name("tracker-signin-forward".into()).spawn(move || {
                        for t in rx {
                            if own.send(Job::Returned { address: t }).is_err() {
                                return;
                            }
                        }
                        if gave_up.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = own.send(Job::ListenerGaveUp { tracker });
                        }
                    });
                }
                // Nothing would bring the browser's return back, so say so now instead of waiting for nothing.
                Err(e) => {
                    log::warn!("the sign-in listener could not open on port {}: {}", self.cfg.loopback_port, e.kind());
                    signin::cancel(&self.cfg.data_dir);
                    self.signing_in = None;
                    let why = format!("Port {} is in use by another program, so the browser cannot hand the sign-in back. Close that program and try again.", self.cfg.loopback_port);
                    self.say(Event::SignInFailed { tracker, why });
                    return;
                }
            }
        }
        self.say(Event::OpenAddress { tracker, address });
    }

    fn cancel_sign_in(&mut self) {
        signin::cancel(&self.cfg.data_dir);
        self.loopback = None;
        self.signing_in = None;
    }

    /// Whether the person gave up while the site was answering. Every job that came meanwhile is
    /// read: a cancel is carried out, the others wait their turn in order.
    fn cancel_arrived(&mut self, rx: &Receiver<Job>) -> bool {
        let mut cancelled = false;
        while let Ok(j) = rx.try_recv() {
            match j {
                Job::CancelSignIn => {
                    cancelled = true;
                    self.cancel_sign_in();
                }
                other => self.deferred.push_back(other),
            }
        }
        cancelled
    }

    /// A sign-in with a typed name and password: one login request (no browser, no listener, no
    /// waiting file), then who-am-I, then the account is saved with the token alone. The typed
    /// name and password are wiped as soon as the request has been built, and the request's own
    /// copy as soon as it has been sent. Nothing about them is logged.
    fn sign_in_password(&mut self, tracker: i32, user: Token, password: Token, rx: &Receiver<Job>) {
        let client = (self.cfg.clients)(tracker, self.cfg.on);
        let built = signin::password_request(tracker, client.as_ref(), &user, &password);
        drop(user);
        drop(password);
        let (Some(mut req), Some(site)) = (built, api(tracker)) else {
            self.say(Event::SignInFailed { tracker, why: "This build cannot sign in to that site yet.".into() });
            return;
        };
        self.signing_in = Some(tracker);
        let sent = self.raw(tracker, &req, false);
        if let Some(mut body) = req.body.take() {
            body.zeroize();
        }
        drop(req);
        let reply = match sent {
            Ok(r) => r,
            Err(Halt::Fail(e)) => return self.fail_sign_in(&plain(&e)),
            Err(Halt::Rate) => return,
        };
        if self.cancel_arrived(rx) {
            return;
        }
        // A wrong name or password is its own answer: the box asks again.
        let refused = |me: &mut Core| {
            me.signing_in = None;
            me.say(Event::SignInRefused { tracker });
        };
        if matches!(reply.status, 400 | 401) {
            return refused(self);
        }
        let mut account = match self.read_token_reply(tracker, &reply) {
            Ok(a) => a,
            Err(TrackError::SignedOut) => return refused(self),
            Err(e) => return self.fail_sign_in(&plain(&e)),
        };
        let who = match self.raw(tracker, &site.whoami(&account.token), false) {
            Ok(r) => sort_reply(&r).and_then(|_| site.read_whoami(&r.body)),
            Err(Halt::Fail(e)) => Err(e),
            Err(Halt::Rate) => return,
        };
        if self.cancel_arrived(rx) {
            return;
        }
        let Me { name, user, score } = match who {
            Ok(w) => w,
            Err(e) => return self.fail_sign_in(&plain(&e)),
        };
        // The login may already have given the person's number (MangaUpdates); the site's own answer fills a gap.
        if account.user.is_empty() {
            account.user = user;
        }
        account.client = Some(self.cfg.on);
        if save_account(&self.cfg.data_dir, &account).is_err() {
            return self.fail_sign_in("The sign-in could not be saved.");
        }
        self.signing_in = None;
        let now = self.now();
        if let Some(c) = &self.conn {
            let _ = store::resume_tracker(c, tracker, now);
        }
        self.say(Event::SignedIn { tracker, name, score });
    }

    fn fail_sign_in(&mut self, why: &str) {
        let tracker = self.signing_in.take().unwrap_or(0);
        self.loopback = None;
        self.say(Event::SignInFailed { tracker, why: why.to_string() });
    }

    fn returned(&mut self, address: Token) {
        let now = self.now();
        // The listener's own address carries the port it is on; the registered address has the shipped one.
        let own = format!("http://127.0.0.1:{}/", self.listener_port);
        let text = match address.expose().trim().strip_prefix(own.as_str()) {
            Some(rest) if self.listener_port != LOOPBACK_PORT => Token::new(format!("http://127.0.0.1:{LOOPBACK_PORT}/{rest}")),
            _ => address,
        };
        let got = match signin::take_return(&self.cfg.data_dir, text.expose(), now) {
            Ok(g) => g,
            Err(e) => {
                let why = match e {
                    ReturnError::NotAReturn => "That is not the address the sign-in ended on.".to_string(),
                    ReturnError::NoPending => "No sign-in is waiting. Start again.".to_string(),
                    ReturnError::Expired => "The sign-in took too long. Start again.".to_string(),
                    ReturnError::WrongState => "That sign-in did not match. Start again.".to_string(),
                    ReturnError::Refused(w) => format!("The site did not allow it ({w})."),
                };
                self.fail_sign_in(&why);
                return;
            }
        };
        let mut signed_with = self.cfg.on;
        let (tracker, mut account) = match got {
            Returned::Token { tracker, token, expires_ms } => (tracker, Account { tracker, token, renew: None, expires_ms, expired: false, user: String::new(), client: None }),
            Returned::Code { tracker, code, verifier, on } => {
                signed_with = on;
                let Some(client) = (self.cfg.clients)(tracker, on) else {
                    self.fail_sign_in("This build cannot sign in to that site yet.");
                    return;
                };
                let Some(req) = signin::exchange(tracker, &client, &code, &verifier) else {
                    self.fail_sign_in("The sign-in could not be finished.");
                    return;
                };
                let reply = match self.raw(tracker, &req, false) {
                    Ok(r) => r,
                    Err(Halt::Fail(e)) => {
                        self.fail_sign_in(&plain(&e));
                        return;
                    }
                    Err(Halt::Rate) => return,
                };
                match self.read_token_reply(tracker, &reply) {
                    Ok(a) => (tracker, a),
                    Err(e) => {
                        self.fail_sign_in(&plain(&e));
                        return;
                    }
                }
            }
        };
        let Some(site) = api(tracker) else {
            self.fail_sign_in("The sign-in could not be finished.");
            return;
        };
        let who = match self.raw(tracker, &site.whoami(&account.token), false) {
            Ok(r) => sort_reply(&r).and_then(|_| site.read_whoami(&r.body)),
            Err(Halt::Fail(e)) => Err(e),
            Err(Halt::Rate) => return,
        };
        let Me { name, user, score } = match who {
            Ok(w) => w,
            Err(e) => {
                self.fail_sign_in(&plain(&e));
                return;
            }
        };
        account.user = user;
        account.client = Some(signed_with);
        if save_account(&self.cfg.data_dir, &account).is_err() {
            self.fail_sign_in("The sign-in could not be saved.");
            return;
        }
        self.signing_in = None;
        self.loopback = None;
        if let Some(c) = &self.conn {
            let _ = store::resume_tracker(c, tracker, now);
        }
        self.say(Event::SignedIn { tracker, name, score });
    }

    /// Asks the site who a saved sign-in belongs to (one a restore brought in), so the name and
    /// score format fill in. A refusal asks for a new sign-in; any other trouble leaves it be.
    fn check_account(&mut self, tracker: i32) {
        let res = self.with_account(tracker, &mut |me, acct, site, renewed| {
            let reply = me.authed(acct, false, renewed, &|t| site.whoami(t))?;
            let who = site.read_whoami(&reply.body)?;
            // The person's number a backup gave stays; the site's own fills it only when none.
            if acct.user.is_empty() && !who.user.is_empty() {
                acct.user = who.user.clone();
                let _ = save_account(&me.cfg.data_dir, acct);
            }
            Ok(who)
        });
        match res {
            Ok(Me { name, score, .. }) => self.say(Event::SignedIn { tracker, name, score }),
            // `with_account` already marked a refused sign-in and said so.
            Err(e) => log::info!("checking the sign-in of site {tracker}: {}", plain(&e)),
        }
    }

    fn sign_out(&mut self, tracker: i32) {
        let _ = remove_account(&self.cfg.data_dir, tracker);
        let dropped = self.conn.as_ref().and_then(|c| store::drop_tracker(c, tracker).ok()).unwrap_or(0);
        self.say(Event::SignedOut { tracker, dropped });
    }

    // ---- search and look ----

    /// Searches the next title of the library check when the site's pace has a place. One title
    /// per call, so a new job is heard between two searches.
    fn match_step(&mut self) {
        // Looks waiting for a place come first: a person is waiting for each.
        if let Some(tracker) = self.looks.front().map(LookJob::tracker) {
            if self.pace_has_room(tracker, self.now()) {
                match self.looks.pop_front() {
                    Some(LookJob::Title(manga_id, tracker, media, found)) => self.look(manga_id, tracker, media, found),
                    Some(LookJob::Extension(manga_id, tracker)) => self.match_extension(manga_id, tracker),
                    None => {}
                }
            }
            return;
        }
        let Some((tracker, media)) = self.matching.as_ref().map(|m| (m.tracker, m.media)) else { return };
        let now = self.now();
        if !self.pace_has_room(tracker, now) {
            return;
        }
        let Some((manga_id, title)) = self.matching.as_mut().and_then(|m| m.todo.pop_front()) else {
            self.matching = None;
            self.say(Event::MatchDone);
            return;
        };
        let q = title.trim().to_string();
        let res = self.asked(tracker, &|s, t| s.search(&q, media, t));
        match res.and_then(|(r, s)| s.read_found(&r.body, media)) {
            Ok(results) => {
                self.say(Event::Matched { manga_id, results });
                if self.matching.as_ref().is_some_and(|m| m.todo.is_empty()) {
                    self.matching = None;
                    self.say(Event::MatchDone);
                }
            }
            Err(e) => {
                // Not signed in, no connection or the site refused: the check stops here.
                self.matching = None;
                self.say(Event::MatchFailed { why: plain(&e) });
            }
        }
    }

    /// Runs a call for the sheet with the tracker's account. A refused sign-in marks the account
    /// and asks for a new one.
    fn with_account<T>(
        &mut self,
        tracker: i32,
        run: &mut dyn FnMut(&mut Self, &mut Account, &'static dyn Api, &mut bool) -> Result<T, Halt>,
    ) -> Result<T, TrackError> {
        let Some(site) = api(tracker) else { return Err(TrackError::Permanent("no such site".into())) };
        let mut accounts = load_accounts(&self.cfg.data_dir);
        let Some(i) = accounts.iter().position(|a| a.tracker == tracker && !a.expired) else { return Err(TrackError::SignedOut) };
        let mut renewed = false;
        match run(self, &mut accounts[i], site, &mut renewed) {
            Ok(v) => Ok(v),
            Err(Halt::Fail(e)) => {
                if e == TrackError::SignedOut {
                    self.mark_signed_out(&mut accounts[i]);
                }
                Err(e)
            }
            Err(Halt::Rate) => Err(TrackError::Temporary("slow down".into())),
        }
    }

    /// One call for the sheet.
    fn asked(&mut self, tracker: i32, build: &dyn Fn(&dyn Api, &Token) -> HttpRequest) -> Result<(HttpReply, &'static dyn Api), TrackError> {
        self.with_account(tracker, &mut |me, acct, site, renewed| me.authed(acct, false, renewed, &|t| build(site, t)).map(|r| (r, site)))
    }

    fn search(&mut self, tracker: i32, media: Media, query: &str, ticket: u64) {
        let q = query.trim().to_string();
        let by_id = q.strip_prefix("id:").map(|d| d.trim().to_string());
        let res = self.asked(tracker, &|s, t| match by_id.as_deref().and_then(|text| s.by_id_text(text, media, t)) {
            Some(r) => r,
            None => s.search(&q, media, t),
        });
        let results = res.and_then(|(r, s)| s.read_found(&r.body, media)).map_err(|e| plain(&e));
        self.say(Event::Found { ticket, tracker, results });
    }

    /// Reads a self-hosted title where it is kept, by the title's own address.
    fn match_extension(&mut self, manga_id: i64, tracker: i32) {
        match self.extension_look(manga_id, tracker) {
            Ok((found, entry)) => self.say(Event::Looked { manga_id, tracker, found, entry }),
            Err(e) => self.say(Event::LookFailed { manga_id, tracker, why: plain(&e) }),
        }
    }

    fn extension_look(&mut self, manga_id: i64, tracker: i32) -> Result<(Found, Option<ListEntry>), TrackError> {
        let Some(site) = api(tracker).filter(|_| self_hosted(tracker)) else { return Err(TrackError::Permanent("no such site".into())) };
        if !load_accounts(&self.cfg.data_dir).iter().any(|a| a.tracker == tracker && !a.expired) {
            return Err(TrackError::Permanent("the switch is off".into()));
        }
        let (own, name) = match &self.conn {
            Some(c) => (store::title_source(c, manga_id).ok().flatten(), store::title_name(c, manga_id).ok().flatten().unwrap_or_default()),
            None => (None, String::new()),
        };
        let Some((source, url)) = own.filter(|(source, url)| *source != 0 && !url.is_empty()) else {
            return Err(TrackError::Permanent("the title has no address on its source".into()));
        };
        let got = self.hosted_run(tracker, source, &mut |me, acct| {
            let remote = Remote { url: &url, source, ..Default::default() };
            let mut renewed = false;
            me.fetch_entry(acct, site, &remote, Media::Manga, false, &mut renewed)
        });
        let entry = match got {
            Ok(e) => e,
            Err(Halt::Fail(e)) => return Err(hosted_trouble(e)),
            Err(Halt::Rate) => return Err(TrackError::Temporary("slow down".into())),
        };
        let total = entry.as_ref().map_or(0, |e| e.total);
        Ok((Found { title: name, url, total, ..Default::default() }, entry))
    }

    fn look(&mut self, manga_id: i64, tracker: i32, media: Media, found: Found) {
        let res = self.with_account(tracker, &mut |me, acct, site, renewed| {
            let user = acct.user.clone();
            let remote = Remote { id: found.remote_id, url: &found.url, user: &user, ..Default::default() };
            me.fetch_entry(acct, site, &remote, media, false, renewed)
        });
        match res {
            Ok(entry) => self.say(Event::Looked { manga_id, tracker, found, entry }),
            Err(e) => self.say(Event::LookFailed { manga_id, tracker, why: plain(&e) }),
        }
    }

    /// Resolves other signed-in trackers by known cross-site IDs and looks up their list entries.
    fn cross_link(&mut self, manga_id: i64, media: Media, targets: Vec<(i32, i64, bool)>) {
        for (tracker, remote_id, via_mal) in targets {
            let found_res = self.asked(tracker, &|s, t| {
                if tracker == ANILIST && via_mal {
                    crate::anilist::by_mal_id(remote_id, media, t)
                } else {
                    s.by_id(remote_id, media, t)
                }
            });
            let Ok((reply, site)) = found_res else { continue };
            let Ok(mut list) = site.read_found(&reply.body, media) else { continue };
            let Some(found) = list.drain(..).next() else { continue };
            let entry_res = self.with_account(tracker, &mut |me, acct, site, renewed| {
                let user = acct.user.clone();
                let remote = Remote { id: found.remote_id, url: &found.url, user: &user, ..Default::default() };
                me.fetch_entry(acct, site, &remote, media, false, renewed)
            });
            if let Ok(entry) = entry_res {
                self.say(Event::Looked { manga_id, tracker, found, entry });
            }
        }
    }

    /// Pulls fresh remote progress for all signed-in cloud trackers linked to `manga_id`.
    fn refresh_links(&mut self, manga_id: i64, media: Media) {
        let links = match &self.conn {
            Some(c) => store::list_links(c, manga_id).unwrap_or_default(),
            None => return,
        };
        let now = self.now();
        for mut l in links {
            if self_hosted(l.tracker_id) {
                continue;
            }
            let tracker = l.tracker_id;
            let res = self.with_account(tracker, &mut |me, acct, site, renewed| {
                let user = acct.user.clone();
                let remote = Remote { id: l.remote_id, entry_id: l.library_id, url: &l.tracking_url, user: &user, ..Default::default() };
                me.fetch_entry(acct, site, &remote, media, false, renewed)
            });
            if let Ok(Some(e)) = res {
                l.library_id = if e.entry_id != 0 { e.entry_id } else { l.library_id };
                if e.total > 0 {
                    l.total_chapters = e.total;
                }
                if e.progress as f32 > l.last_chapter_read {
                    l.last_chapter_read = e.progress as f32;
                }
                if let Some(st) = e.status.and_then(|s| status_code(tracker, s)) {
                    l.status = st;
                }
                if e.score > 0.0 {
                    l.score = e.score;
                }
                if e.start_ms != 0 {
                    l.start_date = e.start_ms;
                }
                if e.finish_ms != 0 {
                    l.finish_date = e.finish_ms;
                }
                l.private = e.private;
                l.synced_at = now;
                if let Some(c) = &self.conn {
                    let _ = store::save_link(c, manga_id, &l);
                }
                self.say(Event::LinkRefreshed { manga_id, tracker, progress: e.progress, total: l.total_chapters });
                self.say(Event::Changed { manga_id });
            }
        }
    }

    fn fetch_user_list(&mut self, tracker: i32, media: Media, ticket: u64) {
        let res = self.with_account(tracker, &mut |me, acct, _site, renewed| {
            let user = acct.user.clone();
            let reply = me.authed(acct, false, renewed, &|t| {
                extras::user_list_request(tracker, media, &user, t)
                    .unwrap_or_else(|| HttpRequest { method: "GET", url: String::new(), ..Default::default() })
            })?;
            extras::read_user_list(tracker, media, &reply.body).map_err(Halt::Fail)
        });
        let results = res.map_err(|e| plain(&e));
        self.say(Event::UserList { ticket, tracker, media, results });
    }

    /// Runs an AniList GraphQL query authenticated when signed in, or public unauthenticated otherwise.
    fn anilist_public_or_authed(&mut self, build: &dyn Fn(Option<&Token>) -> HttpRequest) -> Result<HttpReply, TrackError> {
        let has_acct = load_accounts(&self.cfg.data_dir).iter().any(|a| a.tracker == ANILIST && !a.expired);
        if has_acct {
            return self.with_account(ANILIST, &mut |me, acct, _site, renewed| {
                me.authed(acct, false, renewed, &|t| build(Some(t)))
            });
        }
        let req = build(None);
        match self.raw(ANILIST, &req, false) {
            Ok(reply) => {
                sort_reply(&reply)?;
                Ok(reply)
            }
            Err(Halt::Fail(e)) => Err(e),
            Err(Halt::Rate) => Err(TrackError::Temporary("slow down".into())),
        }
    }

    fn extra_host_cooling(&self, host: &'static str, now: i64) -> bool {
        self.extra_host_cool.get(host).is_some_and(|&until| now < until)
    }

    fn note_extra_host_status(&mut self, host: &'static str, status: u16, now: i64) {
        if status == 429 {
            // 5-minute cooldown on 429 so we stop hammering rate-limited community APIs.
            self.extra_host_cool.insert(host, now + 5 * 60 * 1000);
        } else if status >= 500 || status == 0 {
            // 2-minute cooldown on 5xx / connection errors.
            self.extra_host_cool.insert(host, now + 2 * 60 * 1000);
        }
    }

    /// Tries the configured edge cache proxy (`holo-meta-proxy`) first. Returns `Some(reply_body)`
    /// on HTTP 200; on error/timeout/non-200 sets a 2-minute proxy cooldown so subsequent calls fall
    /// back instantaneously to direct upstream requests without waiting on a down proxy.
    fn try_meta_proxy(&mut self, build_req: impl FnOnce(&str, Option<&str>) -> HttpRequest) -> Option<String> {
        let now = self.now();
        if self.extra_host_cooling("proxy", now) {
            return None;
        }
        let (base, key) = self.meta_proxy.clone()?;
        let req = build_req(&base, key.as_deref());
        match self.cfg.net.send(&req) {
            Ok(r) if r.status == 200 => Some(r.body),
            Ok(r) => {
                log::warn!("meta proxy returned HTTP {}; falling back to direct API", r.status);
                self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
                None
            }
            Err(_) => {
                log::warn!("meta proxy unreachable; falling back to direct API");
                self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// Lightweight metadata lookup used during migration: fetches canonical title + synonyms
    /// from the edge proxy / AniList / MangaUpdates without running secondary multi-site ratings
    /// or interfering with `self.latest.meta`.
    fn fetch_migrate_meta(&mut self, manga_id: i64, media: Media, title: &str, alt_titles: &[String]) {
        let now = self.now();
        let candidates = extras::title_search_candidates(title, alt_titles);
        let primary_query = candidates.first().map(String::as_str).unwrap_or(title);
        if media != Media::Novel {
            if let Some(body) = self.try_meta_proxy(|b, k| extras::proxy_title_req(b, k, media, None, None, primary_query)) {
                match extras::read_proxy_title(&body, now) {
                    Ok(Some(meta)) => {
                        self.say(Event::MigrateMeta { manga_id, result: Ok(Some(meta)) });
                        return;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
                    }
                }
            }
        }
        let mut res: Result<Option<extras::TitleMetadata>, String> = Ok(None);
        for cand in candidates.iter().take(2) {
            let attempt = self
                .anilist_public_or_authed(&|t| extras::title_meta_req(media, None, None, cand, t))
                .and_then(|r| extras::read_title_meta_for(&r.body, media, now, cand))
                .map_err(|e| plain(&e));
            match attempt {
                Ok(Some(found)) => {
                    res = Ok(Some(found));
                    break;
                }
                Ok(None) => continue,
                Err(e) => {
                    res = Err(e);
                    break;
                }
            }
        }
        if matches!(res, Ok(None)) && media == Media::Novel {
            for cand in candidates.iter().take(2) {
                let adapted = self
                    .anilist_public_or_authed(&|t| extras::title_meta_req_unfiltered_manga(cand, t))
                    .and_then(|r| extras::read_title_meta_for(&r.body, Media::Novel, now, cand));
                if let Ok(Some(mut cand_meta)) = adapted {
                    if cand_meta.format == "Novel" {
                        if !cand.is_empty() && !cand_meta.alt_titles.iter().any(|x| x.eq_ignore_ascii_case(cand)) {
                            cand_meta.alt_titles.push(cand.clone());
                        }
                        res = Ok(Some(cand_meta));
                        break;
                    } else if let Some(rel) = cand_meta.relations.iter().find(|r| r.media == 2 && r.anilist_id > 0) {
                        let novel_res = self
                            .anilist_public_or_authed(&|t| extras::title_meta_req(Media::Novel, Some(rel.anilist_id), None, cand, t))
                            .and_then(|r| extras::read_title_meta_for(&r.body, Media::Novel, now, cand))
                            .map_err(|e| plain(&e));
                        if let Ok(Some(mut novel_meta)) = novel_res {
                            if !cand.is_empty()
                                && !novel_meta.title.eq_ignore_ascii_case(cand)
                                && !novel_meta.alt_titles.iter().any(|x| x.eq_ignore_ascii_case(cand))
                            {
                                novel_meta.alt_titles.push(cand.clone());
                            }
                            res = Ok(Some(novel_meta));
                            break;
                        }
                    }
                }
            }
        }
        if matches!(res, Ok(None)) && matches!(media, Media::Manga | Media::Novel) && !self.extra_host_cooling("mangaupdates", now) {
            let net = &*self.cfg.net;
            for cand in candidates.iter().take(2) {
                let mut req = extras::mangaupdates_score_req(cand);
                req.timeout_s = Some(6);
                match net.send(&req) {
                    Ok(r) if r.status == 200 => {
                        if let Some(mu_meta) = extras::read_mangaupdates_fallback_meta_for(&r.body, &candidates, media, now) {
                            res = Ok(Some(mu_meta));
                            break;
                        }
                    }
                    Ok(r) if r.status == 429 || r.status >= 500 => {
                        self.note_extra_host_status("mangaupdates", r.status, now);
                        break;
                    }
                    Err(_) => {
                        self.note_extra_host_status("mangaupdates", 0, now);
                        break;
                    }
                    _ => {}
                }
            }
        }
        self.say(Event::MigrateMeta { manga_id, result: res });
    }

    fn fetch_title_meta(
        &mut self,
        manga_id: i64,
        media: Media,
        anilist_id: Option<i64>,
        mal_id: Option<i64>,
        title: &str,
        alt_titles: &[String],
        ticket: u64,
    ) {
        let now = self.now();
        let candidates = extras::title_search_candidates(title, alt_titles);
        let primary_query = candidates.first().map(String::as_str).unwrap_or(title);
        // 1. Try edge cache proxy first (single ~30-80 ms request returning complete TitleMetadata + multi-site ratings).
        // Skip proxy for Media::Novel until the edge proxy supports `?media=novel`.
        if media != Media::Novel {
            if let Some(body) = self.try_meta_proxy(|b, k| extras::proxy_title_req(b, k, media, anilist_id, mal_id, primary_query)) {
                match extras::read_proxy_title(&body, now) {
                    Ok(Some(meta)) => {
                        self.say(Event::TitleMeta { ticket, manga_id, result: Ok(Some(meta)) });
                        return;
                    }
                    Ok(None) => {
                        // Proxy missed on the primary query — fall through so alternate titles & MangaUpdates
                        // fallback can still find manga/manhwa titles cleanly.
                    }
                    Err(_) => {
                        self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
                    }
                }
            }
        }

        // 2. Direct fallback (AniList primary: exact ID first if known, then cleaned/alt-title candidates).
        let mut res: Result<Option<extras::TitleMetadata>, String> = Ok(None);
        if anilist_id.is_some_and(|n| n > 0) || mal_id.is_some_and(|n| n > 0) {
            res = self
                .anilist_public_or_authed(&|t| extras::title_meta_req(media, anilist_id, mal_id, primary_query, t))
                .and_then(|r| extras::read_title_meta_for(&r.body, media, now, primary_query))
                .map_err(|e| plain(&e));
        }
        if matches!(res, Ok(None)) {
            for cand in &candidates {
                if self.latest.meta.load(Ordering::Relaxed) != ticket {
                    return;
                }
                let attempt = self
                    .anilist_public_or_authed(&|t| extras::title_meta_req(media, None, None, cand, t))
                    .and_then(|r| extras::read_title_meta_for(&r.body, media, now, cand))
                    .map_err(|e| plain(&e));
                match attempt {
                    Ok(Some(found)) => {
                        res = Ok(Some(found));
                        break;
                    }
                    Ok(None) => continue,
                    Err(e) => {
                        res = Err(e);
                        break;
                    }
                }
            }
        }
        // 2b. For Light Novels whose English title only matches a Manga adaptation on AniList,
        // run unfiltered MANGA searches and follow any `NOVEL` relation edge to its Light Novel entry.
        if matches!(res, Ok(None)) && media == Media::Novel && self.latest.meta.load(Ordering::Relaxed) == ticket {
            for cand in candidates.iter().take(2) {
                if self.latest.meta.load(Ordering::Relaxed) != ticket {
                    return;
                }
                let adapted = self
                    .anilist_public_or_authed(&|t| extras::title_meta_req_unfiltered_manga(cand, t))
                    .and_then(|r| extras::read_title_meta_for(&r.body, Media::Novel, now, cand));
                if let Ok(Some(mut cand_meta)) = adapted {
                    if cand_meta.format == "Novel" {
                        if !cand.is_empty() && !cand_meta.alt_titles.iter().any(|x| x.eq_ignore_ascii_case(cand)) {
                            cand_meta.alt_titles.push(cand.clone());
                        }
                        res = Ok(Some(cand_meta));
                        break;
                    } else if let Some(rel) = cand_meta.relations.iter().find(|r| r.media == 2 && r.anilist_id > 0) {
                        if self.latest.meta.load(Ordering::Relaxed) == ticket {
                            let novel_res = self
                                .anilist_public_or_authed(&|t| extras::title_meta_req(Media::Novel, Some(rel.anilist_id), None, cand, t))
                                .and_then(|r| extras::read_title_meta_for(&r.body, Media::Novel, now, cand))
                                .map_err(|e| plain(&e));
                            if let Ok(Some(mut novel_meta)) = novel_res {
                                if !cand.is_empty()
                                    && !novel_meta.title.eq_ignore_ascii_case(cand)
                                    && !novel_meta.alt_titles.iter().any(|x| x.eq_ignore_ascii_case(cand))
                                {
                                    novel_meta.alt_titles.push(cand.clone());
                                }
                                res = Ok(Some(novel_meta));
                                break;
                            }
                        }
                    }
                }
            }
        }
        // 3. Manga/manhwa/webtoon/novel fallback via MangaUpdates when AniList has no entry.
        if matches!(res, Ok(None)) && matches!(media, Media::Manga | Media::Novel) && !self.extra_host_cooling("mangaupdates", now) {
            let net = &*self.cfg.net;
            for cand in candidates.iter().take(2) {
                if self.latest.meta.load(Ordering::Relaxed) != ticket {
                    return;
                }
                let mut req = extras::mangaupdates_score_req(cand);
                req.timeout_s = Some(6);
                match net.send(&req) {
                    Ok(r) if r.status == 200 => {
                        if let Some(mu_meta) = extras::read_mangaupdates_fallback_meta_for(&r.body, &candidates, media, now) {
                            self.say(Event::TitleMeta { ticket, manga_id, result: Ok(Some(mu_meta)) });
                            return;
                        }
                    }
                    Ok(r) if r.status == 429 || r.status >= 500 => {
                        self.note_extra_host_status("mangaupdates", r.status, now);
                        break;
                    }
                    Err(_) => {
                        self.note_extra_host_status("mangaupdates", 0, now);
                        break;
                    }
                    _ => {}
                }
            }
        }
        let mut meta = match res {
            Ok(Some(m)) => m,
            other => {
                self.say(Event::TitleMeta { ticket, manga_id, result: other });
                return;
            }
        };
        // Emit immediately after AniList returns so the modal renders details, characters,
        // related, and recommendations in ~250ms while secondary site scores stream in parallel.
        self.say(Event::TitleMeta { ticket, manga_id, result: Ok(Some(meta.clone())) });
        if self.latest.meta.load(Ordering::Relaxed) != ticket {
            return;
        }

        let net = &*self.cfg.net;
        let mal_client_id = (self.cfg.clients)(MYANIMELIST, self.cfg.on).map(|c| c.id).unwrap_or("");
        let al_id = meta.anilist_id;
        let m_id = meta.mal_id.or(mal_id).filter(|n| *n > 0);
        let title_owned = if !meta.title.is_empty() { meta.title.clone() } else { title.to_string() };
        let native_owned = meta.native_title.clone();
        let bgm_query = if !native_owned.is_empty() { native_owned.clone() } else { title_owned.clone() };
        // Best-effort secondary score lookups share the 6 s fast agent so a blocked/slow site
        // never stalls the tracker worker or keeps spinners animating for 30 s.
        let fast = |mut req: HttpRequest| -> HttpRequest {
            req.timeout_s = Some(6);
            req
        };

        let cool_mal = self.extra_host_cooling("myanimelist", now);
        let cool_kitsu = self.extra_host_cooling("kitsu", now);
        let cool_shiki = self.extra_host_cooling("shikimori", now);
        let cool_bgm = self.extra_host_cooling("bangumi", now);
        let cool_mb = self.extra_host_cooling("mangabaka", now);
        let cool_mu = self.extra_host_cooling("mangaupdates", now);
        let cool_hikka = self.extra_host_cooling("hikka", now);

        let mut extra_scores: Vec<extras::SiteScore> = Vec::new();
        let mut statuses: Vec<(&'static str, u16)> = Vec::new();
        let mut mb_covered_kitsu = false;
        let mut mb_covered_shiki = false;

        // On Manga & Light Novels, MangaBaka bundles MangaBaka + MangaUpdates + MAL + Kitsu + Shikimori scores in
        // one GET call; querying it alongside the rank/votes sources avoids redundant Kitsu/Shikimori hits.
        if matches!(media, Media::Manga | Media::Novel) && al_id > 0 && !cool_mb {
            let req = fast(extras::mangabaka_scores_req(al_id));
            match net.send(&req) {
                Ok(r) if r.status == 200 => {
                    let list = extras::read_mangabaka_scores(&r.body);
                    mb_covered_kitsu = list.iter().any(|s| s.site == "Kitsu");
                    mb_covered_shiki = list.iter().any(|s| s.site == "Shikimori");
                    extra_scores.extend(list);
                }
                Ok(r) => statuses.push(("mangabaka", r.status)),
                Err(_) => statuses.push(("mangabaka", 0)),
            }
        }

        std::thread::scope(|scope| {
            let h_mal = m_id.filter(|_| !mal_client_id.is_empty() && !cool_mal).map(|mid| {
                scope.spawn(move || {
                    let req = fast(extras::mal_score_req(media, mid, mal_client_id));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_mal_score_for(media, mid, &r.body)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });
            let h_kitsu = (al_id > 0 && !cool_kitsu && !mb_covered_kitsu).then(|| {
                scope.spawn(move || {
                    let req = fast(extras::kitsu_score_req(media, al_id));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_kitsu_score_for(media, &r.body)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });
            let h_shiki = m_id.filter(|_| !cool_shiki && !mb_covered_shiki).map(|mid| {
                scope.spawn(move || {
                    let req = fast(extras::shikimori_score_req(media, mid));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_shikimori_score(media, &r.body)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });
            let h_bgm = (!bgm_query.is_empty() && !cool_bgm).then(|| {
                let q = bgm_query.clone();
                let nat = native_owned.clone();
                let ttl = title_owned.clone();
                scope.spawn(move || {
                    let req = fast(extras::bangumi_score_req(media, &q));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_bangumi_score(&r.body, &nat, &ttl)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });
            let h_mu = (matches!(media, Media::Manga | Media::Novel) && !title_owned.is_empty() && !cool_mu).then(|| {
                let ttl = title_owned.clone();
                scope.spawn(move || {
                    let req = fast(extras::mangaupdates_score_req(&ttl));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_mangaupdates_score_for(&r.body, &ttl, media)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });
            let h_hikka = m_id.filter(|_| !title_owned.is_empty() && !cool_hikka).map(|mid| {
                let ttl = title_owned.clone();
                scope.spawn(move || {
                    let req = fast(extras::hikka_score_req(media, &ttl));
                    match net.send(&req) {
                        Ok(r) if r.status == 200 => (200, extras::read_hikka_score_for(media, &r.body, mid)),
                        Ok(r) => (r.status, None),
                        Err(_) => (0, None),
                    }
                })
            });

            for (host, handle) in [
                ("myanimelist", h_mal),
                ("kitsu", h_kitsu),
                ("shikimori", h_shiki),
                ("bangumi", h_bgm),
                ("mangaupdates", h_mu),
                ("hikka", h_hikka),
            ] {
                if let Some(h) = handle {
                    if let Ok((st_code, opt)) = h.join() {
                        if let Some(sc) = opt {
                            extra_scores.push(sc);
                        } else if st_code == 429 || st_code >= 500 || st_code == 0 {
                            statuses.push((host, st_code));
                        }
                    }
                }
            }
        });

        for (host, st_code) in statuses {
            self.note_extra_host_status(host, st_code, now);
        }

        extras::merge_site_scores(&mut meta.scores, extra_scores);
        meta.scores_complete = true;
        self.say(Event::TitleMeta { ticket, manga_id, result: Ok(Some(meta)) });
    }

    fn fetch_airing_schedule(&mut self, from_s: i64, to_s: i64, ticket: u64) {
        if let Some(body) = self.try_meta_proxy(extras::proxy_airing_req) {
            if let Ok(entries) = extras::read_proxy_airing(&body) {
                self.say(Event::AiringSchedule { ticket, result: Ok(entries) });
                return;
            }
            let now = self.now();
            self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
        }
        let res = self
            .anilist_public_or_authed(&|t| extras::airing_schedule_req(from_s, to_s, t))
            .and_then(|r| extras::read_airing_schedule(&r.body))
            .map_err(|e| plain(&e));
        self.say(Event::AiringSchedule { ticket, result: res });
    }

    fn fetch_discover(&mut self, kind: DiscoverKind, media: Media, page: u32, season: Option<(String, i32)>, ticket: u64) {
        let s_ref = season.as_ref().map(|(s, y)| (s.as_str(), *y));
        // Skip proxy for Media::Novel and Popular until the edge proxy supports `?media=novel` & `kind=popular`.
        if media != Media::Novel && kind != DiscoverKind::Popular {
            if let Some(body) = self.try_meta_proxy(|b, k| extras::proxy_discover_req(b, k, kind, media, page, s_ref)) {
                if let Ok(parsed) = extras::read_proxy_discover(&body) {
                    self.say(Event::Discover { ticket, kind, media, page, result: Ok(parsed) });
                    return;
                }
                let now = self.now();
                self.extra_host_cool.insert("proxy", now + 2 * 60 * 1000);
            }
        }
        let res = self
            .anilist_public_or_authed(&|t| extras::discover_req(kind, media, page, s_ref, t))
            .and_then(|r| extras::read_discover(&r.body, media))
            .map_err(|e| plain(&e));
        self.say(Event::Discover { ticket, kind, media, page, result: res });
    }
}

struct GroupDone {
    log: Vec<(Wish, LogResult, String)>,
    changed: bool,
    /// Wishes (by place in the group) the site refused for good: failed in the log, never retried.
    refused: Vec<usize>,
    /// Wishes that could not be sent one by one because of a temporary trouble: still waiting.
    unsent: Vec<usize>,
    /// The site's pace ran out during the one-by-one sending.
    rate: bool,
    error: Option<TrackError>,
}

struct Written {
    log: Vec<(Wish, LogResult, String)>,
    changed: bool,
}

fn missing_extension() -> Halt {
    Halt::Fail(TrackError::Temporary(EXTENSION_MISSING.into()))
}

/// A refusal from a self-hosted server is never "sign in again": there is no sign-in to redo.
fn hosted_trouble(e: TrackError) -> TrackError {
    if e == TrackError::SignedOut { TrackError::Temporary("the server refused the request".into()) } else { e }
}

fn tracker_per_minute(id: i32) -> usize {
    tracker(id).map_or(30, |t| t.per_minute as usize)
}

/// The link as the list now holds it. `sent` also stamps the time of the send.
fn refreshed(link: &TrackLink, e: &ListEntry, tracker: i32, sent: bool, now: i64) -> TrackLink {
    let mut l = link.clone();
    l.last_chapter_read = e.progress as f32;
    if let Some(code) = e.status.and_then(|s| status_code(tracker, s)) {
        l.status = code;
    }
    l.score = e.score;
    l.start_date = e.start_ms;
    l.finish_date = e.finish_ms;
    l.private = e.private;
    if e.total > 0 {
        l.total_chapters = e.total;
    }
    if tracker != MYANIMELIST && e.entry_id != 0 {
        l.library_id = e.entry_id;
    }
    if sent {
        l.synced_at = now;
    }
    l
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
