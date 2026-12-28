//! The app's own UIKit entry: an app delegate, a scene delegate (the scene-based life cycle
//! iOS 27 requires), one view with a Metal layer that the drawing engine draws into, finger
//! events, the safe area, the keyboard through two text fields laid over the app's own boxes,
//! and a display link that paces the frames.
//!
//! Everything UIKit calls back into only puts an `Ev` in a queue (or sets a flag); the frame
//! loop in `app::tick` takes them. That keeps the app's state out of UIKit's call stack.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSSet, NSString, NSTimer, NSValue, ns_string};
use objc2_quartz_core::{CADisplayLink, CAMetalLayer, CAFrameRateRange, CACurrentMediaTime};
use objc2_ui_kit::{
    UIAccessibilityIsReduceMotionEnabled, UIApplication, UIApplicationDelegate, UIColor, UIControlEvents, UIDevice, UIEvent, UIFont, UIKeyboardFrameEndUserInfoKey, UIKeyboardType, UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UIInterfaceOrientationMask, UIKeyboardAppearance, UIKeyboardWillChangeFrameNotification, UIGestureRecognizerState, UIOpenURLContext, UIPasteboard, UIPinchGestureRecognizer, UIRectEdge, UIResponder, UIScreenEdgePanGestureRecognizer, UIReturnKeyType, UIScene,
    UISceneConnectionOptions, UISceneSession, UIScreen, UIStatusBarStyle, UITextAutocapitalizationType, UITextAutocorrectionType, UITextBorderStyle, UITextField, UITextFieldDelegate, UITextSpellCheckingType, UITouch, UITraitCollection,
    UIUserInterfaceIdiom, UIUserInterfaceStyle, UIView, UIViewAutoresizing, UIViewController, UIWindow, UIWindowScene, UIWindowSceneDelegate, UISceneDelegate, UITextInputTraits, UITraitEnvironment, NSValueUIGeometryExtensions,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// What UIKit tells the app.
#[derive(Debug)]
pub enum Ev {
    /// A finger, in points.
    Touch { phase: Phase, id: usize, x: f32, y: f32, ms: u64 },
    /// How far the keyboard rises from the bottom of the screen, in points (0 when it is down).
    Keyboard(f32),
    /// A text field's letters changed (`submit`: the return key was pressed).
    Field { prompt: bool, text: String, submit: bool },
    /// Two fingers pinching: `phase` 0 starts, 1 changes (`scale` is the change since the last one), 2 ends. A point in points.
    Pinch { phase: i32, scale: f32, x: f32, y: f32 },
    /// A swipe in from the left edge: the same as the app's Back.
    EdgeBack,
    /// Files were picked in the Files sheet (copies in the app's own folders).
    Picked { purpose: crate::picker::Purpose, paths: Vec<String> },
    /// The app was opened with a link (a sign-in coming back).
    Url(String),
    /// The web view was closed with Done: the cookies and identity it holds (JSON, see `web::read_closed`).
    WebClosed(String),
    /// Camera QR scanner decoded a code.
    QrScanned(String),
    /// Camera QR scanner completed an offline multi-QR fountain backup stream.
    OfflineQrBackup(Vec<u8>),
    /// Executes the queued offline QR backup restore after the progress modal has painted.
    RunOfflineQrRestore,
    /// User chose manual pairing code entry inside the QR scanner.
    QrManual,
    /// Something that asks for a frame (a look change, an answer from the web).
    Wake,
}

static QUEUE: Mutex<VecDeque<Ev>> = Mutex::new(VecDeque::new());
/// Coalesces cross-thread `wake()` calls so bursts of worker messages trigger one main-queue drain.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
/// The scene is in the foreground and active: only then is anything drawn.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SYSTEM_DIRTY: AtomicBool = AtomicBool::new(true);
/// `UIStatusBarStyle` the view controller answers with.
/// The ways the screen may turn (UIInterfaceOrientationMask bits): upright on iPhone except while
/// the player is open; all four orientations on iPad (and Split View / Stage Manager).
static ORIENTATIONS: AtomicUsize = AtomicUsize::new(PORTRAIT);
static IS_PAD: AtomicBool = AtomicBool::new(false);
static IS_UNFOLDED: AtomicBool = AtomicBool::new(false);
static VERTICAL_BAR_DISABLED: AtomicBool = AtomicBool::new(false);
const PORTRAIT: usize = 2;
const LANDSCAPE: usize = 24;
const PORTRAIT_AND_LANDSCAPE: usize = PORTRAIT | LANDSCAPE;
const ALL_ORIENTATIONS: usize = 30;
static STATUS_STYLE: AtomicIsize = AtomicIsize::new(0);
/// The status bar is hidden (the reader with its bars away).
static STATUS_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// True once after UIKit reports a layout, safe-area, trait, or foreground change.
pub fn take_system_dirty() -> bool {
    SYSTEM_DIRTY.swap(false, Ordering::AcqRel)
}

pub fn drain() -> Vec<Ev> {
    QUEUE.lock().unwrap().drain(..).collect()
}

pub fn has_queued_events() -> bool {
    !QUEUE.lock().unwrap().is_empty()
}

pub fn post(e: Ev) {
    QUEUE.lock().unwrap().push_back(e);
    wake_main();
}

/// Asks the main thread to drain background-worker results, coalescing bursts and only
/// unpausing `CADisplayLink` when an actual visual change or frame needs presenting.
pub fn wake() {
    if WAKE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    extern "C" fn run(_: *mut c_void) {
        WAKE_PENDING.store(false, Ordering::Release);
        if !is_active() {
            return;
        }
        with_ui(|ui| {
            if ui.link.isPaused() {
                crate::app::on_background_wake(ui);
            }
        });
    }
    // Safety: libdispatch's main queue; `run` ignores its argument.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), run) };
}

fn wake_main() {
    if MainThreadMarker::new().is_some() {
        with_ui(|ui| ui.kick());
    } else {
        wake();
    }
}

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn _NSGetArgc() -> *mut c_int;
    fn _NSGetArgv() -> *mut *mut *mut c_char;
    fn holo_ios_video_layer_attach(root_view: *mut c_void, metal_view: *mut c_void);
    fn holo_ios_video_layer_set_active(active: c_int);
}

// --- the classes ---

define_class!(
    #[unsafe(super = UIView)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloView"]
    struct HoloView;

    impl HoloView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, _e: Option<&UIEvent>) {
            self.touches(touches, Phase::Down);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, e: Option<&UIEvent>) {
            let media_now = CACurrentMediaTime();
            let epoch_now = crate::app::now_ms();
            {
                let mut q = QUEUE.lock().unwrap();
                for touch in touches.iter() {
                    let id = Retained::as_ptr(&touch) as usize;
                    if let Some(samples) = e.and_then(|e| e.coalescedTouchesForTouch(&touch)).filter(|s| s.count() > 0) {
                        for sample in samples.iter() {
                            self.push_touch_into(&mut q, &sample, Phase::Move, id, media_now, epoch_now);
                        }
                    } else {
                        self.push_touch_into(&mut q, &touch, Phase::Move, id, media_now, epoch_now);
                    }
                }
            }
            wake_main();
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, _e: Option<&UIEvent>) {
            self.touches(touches, Phase::Up);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, _e: Option<&UIEvent>) {
            self.touches(touches, Phase::Cancel);
        }

        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            SYSTEM_DIRTY.store(true, Ordering::Release);
            post(Ev::Wake);
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            let _: () = unsafe { msg_send![super(self), safeAreaInsetsDidChange] };
            SYSTEM_DIRTY.store(true, Ordering::Release);
            post(Ev::Wake);
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_changed(&self, previous: Option<&UITraitCollection>) {
            let _: () = unsafe { msg_send![super(self), traitCollectionDidChange: previous] };
            SYSTEM_DIRTY.store(true, Ordering::Release);
            post(Ev::Wake);
        }
    }

    unsafe impl NSObjectProtocol for HoloView {}
);

impl HoloView {
    fn push_touch_into(&self, q: &mut VecDeque<Ev>, t: &UITouch, phase: Phase, id: usize, media_now: f64, epoch_now: u64) {
        let p = t.locationInView(Some(self));
        // UIKit stamps samples in uptime seconds. Preserve their spacing when queued events
        // are drained together; the core's timers use epoch milliseconds.
        let age_ms = ((media_now - t.timestamp()).max(0.0) * 1000.0).round() as u64;
        let ms = epoch_now.saturating_sub(age_ms);
        q.push_back(Ev::Touch { phase, id, x: p.x as f32, y: p.y as f32, ms });
    }

    fn touches(&self, touches: &NSSet<UITouch>, phase: Phase) {
        let media_now = CACurrentMediaTime();
        let epoch_now = crate::app::now_ms();
        {
            let mut q = QUEUE.lock().unwrap();
            for t in touches.iter() {
                self.push_touch_into(&mut q, &t, phase, Retained::as_ptr(&t) as usize, media_now, epoch_now);
            }
        }
        wake_main();
    }
}

define_class!(
    #[unsafe(super = UIViewController)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloViewController"]
    struct HoloViewController;

    impl HoloViewController {
        #[unsafe(method(preferredStatusBarStyle))]
        fn status_style(&self) -> UIStatusBarStyle {
            UIStatusBarStyle(STATUS_STYLE.load(Ordering::Relaxed))
        }

        /// Upright, except while the video player is open (see `Ui::turn_for_player`).
        #[unsafe(method(supportedInterfaceOrientations))]
        fn orientations(&self) -> UIInterfaceOrientationMask {
            UIInterfaceOrientationMask(ORIENTATIONS.load(Ordering::Relaxed))
        }

        /// Turns freely on iPad, unfolded iPhone Duo, and on iPhone whenever landscape is allowed (video player).
        #[unsafe(method(shouldAutorotate))]
        fn should_autorotate(&self) -> bool {
            IS_PAD.load(Ordering::Relaxed)
                || IS_UNFOLDED.load(Ordering::Relaxed)
                || ORIENTATIONS.load(Ordering::Relaxed) != PORTRAIT
        }

        /// iOS 27.1+ iPhone Duo: keep Automatic vertical bar for normal browsing/reading,
        /// disable only in fullscreen video player per Apple's HIG.
        #[unsafe(method(preferredVerticalBarBehavior))]
        fn vertical_bar_behavior(&self) -> isize {
            if VERTICAL_BAR_DISABLED.load(Ordering::Relaxed) { 1 } else { 0 }
        }

        #[unsafe(method(prefersStatusBarHidden))]
        fn status_hidden(&self) -> bool {
            STATUS_HIDDEN.load(Ordering::Relaxed)
        }
    }

    unsafe impl NSObjectProtocol for HoloViewController {}
);

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloTicker"]
    struct Ticker;

    impl Ticker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            let target = link.targetTimestamp();
            let period = target - link.timestamp();
            with_ui(|ui| {
                let hz = if period > 0.0 { (1.0 / period).round() as u32 } else { 0 };
                if ui.link_hz.replace(hz) != hz {
                    let (vid_hz, cap_hz) = ui.link_pacing.get();
                    let pref = if vid_hz > 0 { vid_hz } else { cap_hz };
                    log::info!("DISPLAY_LINK actual_hz={hz} period_ms={:.3} preferred_hz={pref}", period * 1000.0);
                }
            });
            crate::app::tick_frame((target * 1e9) as i64, period as f32);
        }

        /// Two fingers pinching.
        #[unsafe(method(pinched:))]
        fn pinched(&self, g: &UIPinchGestureRecognizer) {
            let phase = match g.state() {
                UIGestureRecognizerState::Began => 0,
                UIGestureRecognizerState::Changed => 1,
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled | UIGestureRecognizerState::Failed => 2,
                _ => return,
            };
            let view = g.view();
            let p = g.locationInView(view.as_deref());
            post(Ev::Pinch { phase, scale: g.scale() as f32, x: p.x as f32, y: p.y as f32 });
            if phase == 1 {
                g.setScale(1.0);
            }
        }

        /// A swipe in from the left edge, far enough to mean Back.
        #[unsafe(method(edged:))]
        fn edged(&self, g: &UIScreenEdgePanGestureRecognizer) {
            if g.state() == UIGestureRecognizerState::Ended {
                let view = g.view();
                if g.translationInView(view.as_deref()).x > EDGE_BACK_PT {
                    post(Ev::EdgeBack);
                }
            }
        }

        /// A text field's letters changed.
        #[unsafe(method(changed:))]
        fn changed(&self, field: &UITextField) {
            post(Ev::Field { prompt: field.tag() == PROMPT_TAG, text: field.text().map(|t| t.to_string()).unwrap_or_default(), submit: false });
        }
    }

    unsafe impl NSObjectProtocol for Ticker {}

    unsafe impl UITextFieldDelegate for Ticker {
        #[unsafe(method(textFieldShouldReturn:))]
        fn should_return(&self, field: &UITextField) -> bool {
            post(Ev::Field { prompt: field.tag() == PROMPT_TAG, text: field.text().map(|t| t.to_string()).unwrap_or_default(), submit: true });
            field.resignFirstResponder();
            true
        }
    }
);

/// How far in from the left edge a swipe must go to count as Back, in points.
const EDGE_BACK_PT: f64 = 60.0;
const SEARCH_TAG: isize = 1;
const PROMPT_TAG: isize = 2;

define_class!(
    #[unsafe(super = UIResponder)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloAppDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl UIApplicationDelegate for AppDelegate {
        /// The system's background tasks are named here, before the launch ends.
        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn did_finish_launching(&self, _app: &UIApplication, _options: *const objc2::runtime::AnyObject) -> bool {
            crate::bg::register();
            true
        }

        /// The system woke the app because a download in its background session has news.
        #[unsafe(method(application:handleEventsForBackgroundURLSession:completionHandler:))]
        fn handle_background_session(&self, _app: &UIApplication, _id: &NSString, done: &block2::DynBlock<dyn Fn()>) {
            crate::app::hls_relaunch(done as *const _ as *mut std::ffi::c_void);
        }
    }
);

define_class!(
    #[unsafe(super = UIResponder)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloSceneDelegate"]
    struct SceneDelegate;

    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn will_connect(&self, scene: &UIScene, _session: &UISceneSession, options: &UISceneConnectionOptions) {
            let Some(scene) = scene.downcast_ref::<UIWindowScene>() else { return };
            connect(self.mtm(), scene);
            // Opened by a link (a sign-in coming back while the app was not running).
            // (the binding assumes the set is never nil, but it is when nothing opened the app)
            let contexts: Option<Retained<NSSet<UIOpenURLContext>>> = unsafe { msg_send![options, URLContexts] };
            if let Some(c) = contexts {
                post_urls(&c);
            }
        }

        /// A link opened the running app.
        #[unsafe(method(scene:openURLContexts:))]
        fn open_urls(&self, _scene: &UIScene, contexts: &NSSet<UIOpenURLContext>) {
            post_urls(contexts);
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn did_become_active(&self, _scene: &UIScene) {
            ACTIVE.store(true, Ordering::Relaxed);
            SYSTEM_DIRTY.store(true, Ordering::Release);
            with_ui(|ui| ui.resume_timers());
            crate::app::activity(true);
            post(Ev::Wake);
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn will_resign_active(&self, _scene: &UIScene) {
            ACTIVE.store(false, Ordering::Relaxed);
            crate::app::activity(false);
            with_ui(|ui| {
                ui.stop();
                ui.pause_timers();
            });
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn did_enter_background(&self, _scene: &UIScene) {
            ACTIVE.store(false, Ordering::Relaxed);
            crate::app::background();
            with_ui(|ui| {
                ui.stop();
                ui.pause_timers();
            });
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn will_enter_foreground(&self, _scene: &UIScene) {
            SYSTEM_DIRTY.store(true, Ordering::Release);
            crate::app::foreground();
        }
    }

    unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

fn post_urls(contexts: &NSSet<UIOpenURLContext>) {
    for c in contexts.iter() {
        if let Some(s) = c.URL().absoluteString() {
            post(Ev::Url(s.to_string()));
        }
    }
}

// --- the live UIKit objects ---

/// What the app needs from the live UIKit objects, kept for the life of the process.
pub struct Ui {
    #[allow(dead_code)]
    root_view: Retained<UIView>,
    view: Retained<HoloView>,
    video_overlay_active: std::cell::Cell<bool>,
    vc: Retained<HoloViewController>,
    search: Retained<UITextField>,
    prompt: Retained<UITextField>,
    /// The typing lines' text and hint colours, and each line's hint words.
    ink: std::cell::Cell<(u32, u32)>,
    hints: RefCell<(String, String)>,
    ticker: Retained<Ticker>,
    link: Retained<CADisplayLink>,
    link_hz: std::cell::Cell<u32>,
    /// Current `(video_target_hz, max_cap_hz)` applied to `CADisplayLink` (`video_target_hz == 0` for interactive UI).
    link_pacing: std::cell::Cell<(u32, u32)>,
    #[allow(dead_code)]
    window: Retained<UIWindow>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    timer_fast: std::cell::Cell<bool>,
    /// One-shot exact deadline timer for pending taps, long presses, and short HUD timeouts.
    deadline_timer: RefCell<Option<Retained<NSTimer>>>,
    deadline_target_ms: std::cell::Cell<u64>,
    #[allow(dead_code)]
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

/// Runs `f` with the live objects, if the scene has connected.
pub fn with_ui<R>(f: impl FnOnce(&Ui) -> R) -> Option<R> {
    let ui = UI.with(|u| u.borrow().clone())?;
    Some(f(&ui))
}

/// The view's size, scale, safe area in points, and iPhone Duo vertical-bar / hinge state.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Geometry {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    /// `UITraitCollection.verticalBarEdge`: 0 = Unspecified, 1 = Leading, 2 = Trailing.
    pub vertical_bar_edge: u8,
    pub hinge: crate::hinge::HingeStatus,
}

extern "C" fn on_hinge_or_vertical_bar_change() {
    SYSTEM_DIRTY.store(true, Ordering::Release);
    post(Ev::Wake);
}

fn color(rgb: u32) -> Retained<UIColor> {
    let c = |shift: u32| ((rgb >> shift) & 0xFF) as f64 / 255.0;
    UIColor::colorWithRed_green_blue_alpha(c(16), c(8), c(0), 1.0)
}

/// The keyboard matches the page: light writing means a dark page, so a dark keyboard (the system's
/// own look may be the other one).
fn keyboard_for(text: u32) -> UIKeyboardAppearance {
    let lum = (((text >> 16) & 0xFF) * 3 + ((text >> 8) & 0xFF) * 6 + (text & 0xFF)) / 10;
    if lum > 127 { UIKeyboardAppearance::Dark } else { UIKeyboardAppearance::Light }
}

fn make_field(mtm: MainThreadMarker, tag: isize, ticker: &Ticker) -> Retained<UITextField> {
    let f = UITextField::new(mtm);
    f.setTag(tag);
    f.setBorderStyle(UITextBorderStyle::None);
    f.setBackgroundColor(Some(&UIColor::clearColor()));
    f.setFont(Some(&UIFont::systemFontOfSize(16.0)));
    f.setAutocapitalizationType(UITextAutocapitalizationType::None);
    f.setHidden(true);
    f.setDelegate(Some(ProtocolObject::from_ref(ticker)));
    // Safety: `changed:` is a method of the ticker taking the field.
    unsafe { f.addTarget_action_forControlEvents(Some(ticker), sel!(changed:), UIControlEvents::EditingChanged) };
    f
}

fn connect(mtm: MainThreadMarker, scene: &UIWindowScene) {
    let is_pad = UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad;
    IS_PAD.store(is_pad, Ordering::Relaxed);
    if is_pad {
        ORIENTATIONS.store(ALL_ORIENTATIONS, Ordering::Relaxed);
    }
    let window = UIWindow::initWithWindowScene(UIWindow::alloc(mtm), scene);
    let vc: Retained<HoloViewController> = unsafe { msg_send![HoloViewController::alloc(mtm), init] };
    let root_view = UIView::initWithFrame(UIView::alloc(mtm), window.bounds());
    root_view.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    root_view.setBackgroundColor(Some(&UIColor::blackColor()));
    let view: Retained<HoloView> = unsafe { msg_send![HoloView::alloc(mtm), initWithFrame: root_view.bounds()] };
    view.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    // The app follows one finger; the pinch is read by its own recognizer.
    view.setMultipleTouchEnabled(true);
    view.setBackgroundColor(Some(&UIColor::blackColor()));
    root_view.addSubview(&view);
    unsafe {
        holo_ios_video_layer_attach(
            Retained::as_ptr(&root_view) as *mut c_void,
            Retained::as_ptr(&view) as *mut c_void,
        );
    }
    vc.setView(Some(&root_view));
    let ticker: Retained<Ticker> = unsafe { msg_send![super(Ticker::alloc(mtm).set_ivars(())), init] };
    let search = make_field(mtm, SEARCH_TAG, &ticker);
    search.setReturnKeyType(UIReturnKeyType::Search);
    let prompt = make_field(mtm, PROMPT_TAG, &ticker);
    prompt.setReturnKeyType(UIReturnKeyType::Done);
    // The words start 16 dp inside the drawn field, as on the other phones (the field itself has
    // no inset), and the end of the line keeps the same room.
    for left in [true, false] {
        let gap = UIView::initWithFrame(UIView::alloc(mtm), objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(16.0, 1.0)));
        // Safety: both are UITextField methods taking a view and the "always" mode (3).
        unsafe {
            if left {
                let _: () = msg_send![&*prompt, setLeftView: &*gap];
                let _: () = msg_send![&*prompt, setLeftViewMode: 3isize];
            } else {
                let _: () = msg_send![&*prompt, setRightView: &*gap];
                let _: () = msg_send![&*prompt, setRightViewMode: 3isize];
            }
        }
    }
    view.addSubview(&search);
    view.addSubview(&prompt);
    let pinch = unsafe { UIPinchGestureRecognizer::initWithTarget_action(UIPinchGestureRecognizer::alloc(mtm), Some(&ticker), Some(sel!(pinched:))) };
    view.addGestureRecognizer(&pinch);
    let edge = unsafe { UIScreenEdgePanGestureRecognizer::initWithTarget_action(UIScreenEdgePanGestureRecognizer::alloc(mtm), Some(&ticker), Some(sel!(edged:))) };
    edge.setEdges(UIRectEdge::Left);
    view.addGestureRecognizer(&edge);
    crate::hinge::attach(Retained::as_ptr(&view) as *mut c_void, on_hinge_or_vertical_bar_change);
    window.setRootViewController(Some(&vc));
    window.makeKeyAndVisible();

    // The frame clock. It runs only while something moves; the timer looks in while paused.
    let screen = UIScreen::mainScreen(mtm);
    let max_fps: isize = unsafe { msg_send![&*screen, maximumFramesPerSecond] };
    let initial_max = if max_fps > 0 { (max_fps as f32).clamp(60.0, 120.0) } else { 60.0 };
    let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(&ticker, sel!(tick:)) };
    link.setPreferredFrameRateRange(CAFrameRateRange::new(30.0, initial_max, initial_max));
    unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
    link.setPaused(true);
    let timer = make_idle_timer(false);

    // The keyboard rises and falls, memory warnings, and thermal / Low Power Mode changes.
    let center = NSNotificationCenter::defaultCenter();
    let on_keyboard = block2::RcBlock::new(|n: NonNull<NSNotification>| {
        let n = unsafe { n.as_ref() };
        let Some(info) = n.userInfo() else { return };
        let Some(value) = info.objectForKey(unsafe { UIKeyboardFrameEndUserInfoKey }) else { return };
        let Some(value) = value.downcast_ref::<NSValue>() else { return };
        let frame = unsafe { value.CGRectValue() };
        let overlap = with_ui(|ui| {
            let local = ui.view.convertRect_fromView(frame, None);
            let vh = ui.view.bounds().size.height;
            (vh - local.origin.y).max(0.0) as f32
        })
        .unwrap_or_else(|| {
            let screen_h = UIScreen::mainScreen(MainThreadMarker::new().expect("main thread")).bounds().size.height;
            (screen_h - frame.origin.y).max(0.0) as f32
        });
        post(Ev::Keyboard(overlap));
    });
    let on_mem_warn = block2::RcBlock::new(|_n: NonNull<NSNotification>| {
        crate::app::memory_warning();
    });
    let on_power_or_thermal = block2::RcBlock::new(|_n: NonNull<NSNotification>| {
        SYSTEM_DIRTY.store(true, Ordering::Release);
        post(Ev::Wake);
    });
    let mut observers = Vec::new();
    observers.push(unsafe { center.addObserverForName_object_queue_usingBlock(Some(UIKeyboardWillChangeFrameNotification), None, None, &on_keyboard) });
    observers.push(unsafe { center.addObserverForName_object_queue_usingBlock(Some(ns_string!("UIApplicationDidReceiveMemoryWarningNotification")), None, None, &on_mem_warn) });
    observers.push(unsafe { center.addObserverForName_object_queue_usingBlock(Some(ns_string!("NSProcessInfoPowerStateDidChangeNotification")), None, None, &on_power_or_thermal) });
    observers.push(unsafe { center.addObserverForName_object_queue_usingBlock(Some(ns_string!("NSProcessInfoThermalStateDidChangeNotification")), None, None, &on_power_or_thermal) });

    // Light on dark until the app says otherwise (the first pages are dark).
    let ui = Rc::new(Ui {
        root_view,
        view,
        video_overlay_active: std::cell::Cell::new(false),
        vc,
        search,
        prompt,
        ink: std::cell::Cell::new((0xF5F5F5, 0x7A7A7A)),
        hints: RefCell::default(),
        ticker,
        link,
        link_hz: std::cell::Cell::new(0),
        link_pacing: std::cell::Cell::new((0, initial_max.round() as u32)),
        window,
        timer: RefCell::new(Some(timer)),
        timer_fast: std::cell::Cell::new(false),
        deadline_timer: RefCell::new(None),
        deadline_target_ms: std::cell::Cell::new(0),
        observers,
    });
    UI.with(|u| *u.borrow_mut() = Some(ui));
    crate::app::start();
    log::info!("DISPLAY_LINK requested min_hz=30 max_hz={} preferred_hz={} idle=paused", initial_max as u32, initial_max as u32);
}

fn make_idle_timer(fast: bool) -> Retained<NSTimer> {
    let block = block2::RcBlock::new(|_t: NonNull<NSTimer>| {
        // The display link owns active frames. This fallback only wakes idle work.
        with_ui(|ui| {
            if ui.link.isPaused() {
                crate::app::tick();
            }
        });
    });
    let (interval, tol) = if fast { (0.15f64, 0.05f64) } else { (5.0f64, 2.0f64) };
    let t = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(interval, true, &block) };
    let _: () = unsafe { msg_send![&*t, setTolerance: tol] };
    t
}

impl Ui {
    /// The app's own view controller (sheets are shown from it).
    pub fn root_controller(&self) -> Retained<UIViewController> {
        Retained::into_super(self.vc.clone())
    }

    pub fn geometry(&self) -> Geometry {
        let b = self.view.bounds();
        let i = self.view.safeAreaInsets();
        // A view with its own kind of layer starts at scale 1: give it the screen's.
        let scale = unsafe { self.view.traitCollection().displayScale() };
        let scale = if scale >= 1.0 { scale } else { 1.0 };
        if self.view.contentScaleFactor() != scale {
            self.view.setContentScaleFactor(scale);
        }
        let vertical_bar_edge = crate::hinge::vertical_bar_edge(Retained::as_ptr(&self.view) as *mut c_void);
        let (hinge, _) = crate::hinge::state();
        Geometry { w: b.size.width as f32, h: b.size.height as f32, scale: scale as f32, top: i.top as f32, bottom: i.bottom as f32, left: i.left as f32, right: i.right as f32, vertical_bar_edge, hinge }
    }

    pub fn is_pad(&self) -> bool {
        IS_PAD.load(Ordering::Relaxed)
    }

    /// Updates supported orientations when an iPhone Duo folds or unfolds outside the video player.
    pub fn set_unfolded_rotation(&self, unfolded: bool, in_player: bool) {
        let prev = IS_UNFOLDED.swap(unfolded, Ordering::Relaxed);
        if IS_PAD.load(Ordering::Relaxed) || in_player || prev == unfolded {
            return;
        }
        let mask = if unfolded { PORTRAIT_AND_LANDSCAPE } else { PORTRAIT };
        ORIENTATIONS.store(mask, Ordering::Relaxed);
        let _: () = unsafe { msg_send![&*self.vc, setNeedsUpdateOfSupportedInterfaceOrientations] };
        if !unfolded {
            self.request_orientations(PORTRAIT);
        }
    }

    /// Toggles `UIVerticalBarBehaviorDisabled` on iPhone Duo (used for fullscreen video player).
    pub fn set_vertical_bar_disabled(&self, disabled: bool) {
        if VERTICAL_BAR_DISABLED.swap(disabled, Ordering::Relaxed) != disabled {
            crate::hinge::update_vertical_bar_config(Retained::as_ptr(&self.vc) as *mut c_void);
        }
    }

    fn request_orientations(&self, want: usize) {
        let window: Option<Retained<AnyObject>> = unsafe { msg_send![&*self.view, window] };
        let scene: Option<Retained<AnyObject>> = window.and_then(|w| unsafe { msg_send![&*w, windowScene] });
        let (Some(scene), Some(class)) = (scene, AnyClass::get(c"UIWindowSceneGeometryPreferencesIOS")) else { return };
        let prefs: Retained<AnyObject> = unsafe {
            let a: *mut AnyObject = msg_send![class, alloc];
            let o: *mut AnyObject = msg_send![a, initWithInterfaceOrientations: want];
            Retained::from_raw(o).expect("preferences")
        };
        let handler = block2::RcBlock::new(|e: *mut AnyObject| log::info!("turning the screen was refused: {}", !e.is_null()));
        let _: () = unsafe { msg_send![&*scene, requestGeometryUpdateWithPreferences: &*prefs, errorHandler: &*handler] };
    }

    /// The layer the drawing engine draws into.
    pub fn layer(&self) -> *mut c_void {
        Retained::as_ptr(&self.view.layer()) as *mut c_void
    }

    /// Tells the layer how many pixels a point is.
    pub fn set_scale(&self, scale: f64) {
        self.view.layer().setContentsScale(scale);
    }

    /// Shows or hides the hardware `AVSampleBufferDisplayLayer` behind `HoloView`'s `CAMetalLayer`,
    /// toggling Metal layer opacity only while direct hardware video overlay is active.
    pub fn set_video_overlay_active(&self, active: bool) {
        if self.video_overlay_active.replace(active) != active {
            unsafe { holo_ios_video_layer_set_active(active as c_int) };
        }
    }

    pub fn dark(&self) -> bool {
        let style = unsafe { self.view.traitCollection().userInterfaceStyle() };
        style == UIUserInterfaceStyle::Dark
    }

    /// The phone's text size setting (Dynamic Type) as a factor: 1.0 at its default size. The
    /// app's "Automatic" interface size follows it, as it follows the text size on Android.
    pub fn text_scale(&self) -> f32 {
        // Safety: UIFontMetrics.defaultMetrics and scaledValueForValue: take and return plain numbers.
        unsafe {
            let m: Option<Retained<AnyObject>> = msg_send![objc2::class!(UIFontMetrics), defaultMetrics];
            let Some(m) = m else { return 1.0 };
            let v: f64 = msg_send![&*m, scaledValueForValue: 100.0f64];
            (v / 100.0) as f32
        }
    }

    /// How far the phone's own clock is from UTC now, in milliseconds.
    pub fn utc_offset_ms(&self) -> i64 {
        objc2_foundation::NSTimeZone::localTimeZone().secondsFromGMT() as i64 * 1000
    }

    pub fn reduce_motion(&self) -> bool {
        UIAccessibilityIsReduceMotionEnabled()
    }

    pub fn language(&self) -> String {
        objc2_foundation::NSLocale::preferredLanguages().firstObject().map(|l| l.to_string()).unwrap_or_else(|| "en".into())
    }

    /// Maximum panel refresh rate reported by `UIScreen.mainScreen.maximumFramesPerSecond` (60 or 120 Hz).
    pub fn max_refresh_hz(&self) -> f32 {
        let screen = UIScreen::mainScreen(MainThreadMarker::new().expect("main thread"));
        let max_fps: isize = unsafe { msg_send![&*screen, maximumFramesPerSecond] };
        if max_fps > 0 {
            (max_fps as f32).clamp(60.0, 120.0)
        } else {
            60.0
        }
    }

    /// Frames at the screen's pace.
    pub fn kick(&self) {
        if is_active() && self.link.isPaused() {
            self.link.setPaused(false);
        }
    }

    pub fn stop(&self) {
        if !self.link.isPaused() {
            self.link.setPaused(true);
        }
    }

    pub fn set_running(&self, on: bool) {
        let want_paused = !on || !is_active();
        if self.link.isPaused() != want_paused {
            self.link.setPaused(want_paused);
        }
    }

    /// Invalidates all main-thread UI timers on resign-active/background so iOS runs zero idle timers while suspended.
    pub fn pause_timers(&self) {
        if let Some(old) = self.timer.borrow_mut().take() {
            old.invalidate();
        }
        self.deadline_target_ms.set(0);
        if let Some(old) = self.deadline_timer.borrow_mut().take() {
            old.invalidate();
        }
    }

    /// Restores the idle timer when the scene becomes active again.
    pub fn resume_timers(&self) {
        if self.timer.borrow().is_none() {
            *self.timer.borrow_mut() = Some(make_idle_timer(self.timer_fast.get()));
        }
    }

    /// Schedules a single exact one-shot wakeup at `target_ms` (e.g. double-tap window, long-press
    /// hold, or player OSD auto-hide) so static screens draw 0 frames while waiting.
    pub fn schedule_deadline_ms(&self, target_ms: Option<u64>, now_ms: u64) {
        let Some(at) = target_ms.filter(|_| is_active()) else {
            self.deadline_target_ms.set(0);
            if let Some(old) = self.deadline_timer.borrow_mut().take() {
                old.invalidate();
            }
            return;
        };
        if self.deadline_target_ms.get() == at && self.deadline_timer.borrow().is_some() {
            return;
        }
        let delay_s = (at.saturating_sub(now_ms).max(1) as f64) / 1000.0;
        let block = block2::RcBlock::new(|_t: NonNull<NSTimer>| {
            with_ui(|ui| {
                ui.deadline_target_ms.set(0);
                *ui.deadline_timer.borrow_mut() = None;
                if ui.link.isPaused() {
                    crate::app::tick();
                }
            });
        });
        let next = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(delay_s, false, &block) };
        let _: () = unsafe { msg_send![&*next, setTolerance: 0.01f64] };
        self.deadline_target_ms.set(at);
        if let Some(old) = self.deadline_timer.borrow_mut().replace(next) {
            old.invalidate();
        }
    }

    /// Adapts the idle fallback `NSTimer` so static reading/idle screens coalesce to 0.2 Hz
    /// (`5.0s` + `2.0s` tolerance) instead of waking the CPU 4x/sec forever, while active
    /// indicators/BLE step smoothly at `0.15s`.
    pub fn set_idle_timer(&self, fast: bool) {
        if self.timer_fast.replace(fast) == fast && self.timer.borrow().is_some() {
            return;
        }
        if !is_active() {
            return;
        }
        let next = make_idle_timer(fast);
        if let Some(old) = self.timer.borrow_mut().replace(next) {
            old.invalidate();
        }
    }

    /// Switches ProMotion pacing between native-cadence passive video playback (locking LTPO cleanly
    /// to exact 24/30/48/60 Hz without spiking the OLED to 120 Hz on every anime frame) and full
    /// native-Hz interactive UI/touch/scrolling (120 Hz on ProMotion unless capped to 60 Hz by LPM/thermals).
    pub fn set_pacing(&self, video_fps: Option<f32>, cap_max_hz: f32) {
        let cap = cap_max_hz.clamp(60.0, self.max_refresh_hz());
        let (min_hz, max_hz, pref_hz, key) = match video_fps {
            Some(fps) if (23.0..=24.3).contains(&fps) => (24.0, 24.0, 24.0, (24u32, cap.round() as u32)),
            Some(fps) if fps > 24.3 && fps <= 25.5 => (24.0, 48.0f32.min(cap), 25.0, (25, cap.round() as u32)),
            Some(fps) if (29.0..=30.5).contains(&fps) => (30.0, 30.0, 30.0, (30, cap.round() as u32)),
            Some(fps) if fps > 30.5 && fps <= 50.5 => (48.0f32.min(cap), 48.0f32.min(cap), 48.0f32.min(cap), (48, cap.round() as u32)),
            Some(_) => (60.0f32.min(cap), 60.0f32.min(cap), 60.0f32.min(cap), (60, cap.round() as u32)),
            None => (30.0, cap, cap, (0, cap.round() as u32)),
        };
        if self.link_pacing.replace(key) == key {
            return;
        }
        self.link.setPreferredFrameRateRange(CAFrameRateRange::new(min_hz, max_hz, pref_hz));
        log::info!(
            "DISPLAY_LINK pacing={}({:.0}-{:.0},pref={:.0})",
            if key.0 > 0 { "video" } else { "ui" },
            min_hz,
            max_hz,
            pref_hz
        );
    }

    /// The status bar: light writing on a dark page, and gone or not.
    pub fn set_status_bar(&self, light: bool, hidden: bool) {
        // 1 light content, 3 dark content.
        STATUS_STYLE.store(if light { 1 } else { 3 }, Ordering::Relaxed);
        STATUS_HIDDEN.store(hidden, Ordering::Relaxed);
        self.vc.setNeedsStatusBarAppearanceUpdate();
    }

    /// Turns the screen for the video player as Android's `PlayerOrientation` does:
    /// - On folded iPhone: player opens in landscape, rotate button toggles portrait/landscape, closing returns upright.
    /// - On iPad / unfolded iPhone Duo: opening/closing keeps all orientations freely unless the user taps the explicit rotate button.
    pub fn turn_for_player(&self, sideways: Option<bool>, explicit_lock: bool) {
        let is_pad = IS_PAD.load(Ordering::Relaxed);
        let is_unfolded = IS_UNFOLDED.load(Ordering::Relaxed);
        let free_rot = is_pad || is_unfolded;
        let free_mask = if is_pad { ALL_ORIENTATIONS } else { PORTRAIT_AND_LANDSCAPE };
        if free_rot && !explicit_lock {
            if sideways.is_none() {
                ORIENTATIONS.store(free_mask, Ordering::Relaxed);
                let _: () = unsafe { msg_send![&*self.vc, setNeedsUpdateOfSupportedInterfaceOrientations] };
            }
            return;
        }
        let (mask, want) = if sideways == Some(true) {
            (LANDSCAPE, LANDSCAPE)
        } else if free_rot && sideways.is_none() {
            (free_mask, free_mask)
        } else {
            (PORTRAIT, PORTRAIT)
        };
        ORIENTATIONS.store(mask, Ordering::Relaxed);
        let _: () = unsafe { msg_send![&*self.vc, setNeedsUpdateOfSupportedInterfaceOrientations] };
        if free_rot && sideways.is_none() {
            return;
        }
        self.request_orientations(want);
    }

    /// Puts text on the pasteboard.
    pub fn copy(&self, text: &str) {
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(text))) };
    }

    /// Opens a web address in the browser (nothing else is opened).
    pub fn open_url(&self, url: &str) {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return;
        }
        let Some(u) = objc2_foundation::NSURL::URLWithString(&NSString::from_str(url)) else { return };
        let app = UIApplication::sharedApplication(MainThreadMarker::new().expect("main thread"));
        unsafe { app.openURL_options_completionHandler(&u, &objc2_foundation::NSDictionary::new(), None) };
    }

    /// A light tap on the phone.
    pub fn haptic(&self) {
        let g = UIImpactFeedbackGenerator::initWithStyle(UIImpactFeedbackGenerator::alloc(MainThreadMarker::new().expect("main thread")), UIImpactFeedbackStyle::Light);
        g.impactOccurred();
    }

    pub fn keep_awake(&self, on: bool) {
        UIApplication::sharedApplication(MainThreadMarker::new().expect("main thread")).setIdleTimerDisabled(on);
    }

    /// What the system says the idle timer is (true: the screen is kept awake).
    pub fn keeps_awake(&self) -> bool {
        UIApplication::sharedApplication(MainThreadMarker::new().expect("main thread")).isIdleTimerDisabled()
    }

    /// Lays the search line over the app's box (pixels from the view's edges) and shows it; `focus`
    /// brings the keyboard up into it, otherwise the keyboard goes down and the line stays.
    pub fn show_search(&self, scale: f32, (left, top, right, height): (i32, i32, i32, i32), initial: &str, hint: &str, focus: bool) {
        let f = &self.search;
        self.place(f, scale, left, top, right, height);
        if self.hints.borrow().0 != hint {
            self.hints.borrow_mut().0 = hint.to_string();
            self.set_hint(f, hint);
        }
        if f.text().map(|t| t.to_string()).unwrap_or_default() != initial {
            f.setText(Some(&NSString::from_str(initial)));
        }
        f.setHidden(false);
        if focus {
            f.becomeFirstResponder();
        } else {
            f.resignFirstResponder();
        }
    }

    pub fn hide_search(&self) {
        self.search.resignFirstResponder();
        self.search.setHidden(true);
    }

    /// The typing line of the app's own question box (`class` as in `AppCmd::ShowPromptInput`).
    #[allow(clippy::too_many_arguments)]
    pub fn show_prompt(&self, scale: f32, rect: (i32, i32, i32, i32), class: i32, reset: bool, initial: &str, hint: &str, focus: bool) {
        let f = &self.prompt;
        let was_hidden = f.isHidden();
        f.setFrame(objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(rect.0 as f64 / scale as f64, rect.1 as f64 / scale as f64),
            objc2_foundation::NSSize::new(rect.2 as f64 / scale as f64, rect.3 as f64 / scale as f64),
        ));
        if reset || was_hidden {
            self.hints.borrow_mut().1 = hint.to_string();
            self.set_hint(f, hint);
            f.setText(Some(&NSString::from_str(initial)));
            f.setSecureTextEntry(class == 3);
            f.setKeyboardType(match class {
                1 => UIKeyboardType::URL,
                4 => UIKeyboardType::DecimalPad,
                5 => UIKeyboardType::EmailAddress,
                _ => UIKeyboardType::Default,
            });
            let plain = class != 0;
            f.setAutocorrectionType(if plain { UITextAutocorrectionType::No } else { UITextAutocorrectionType::Default });
            f.setSpellCheckingType(if plain { UITextSpellCheckingType::No } else { UITextSpellCheckingType::Default });
            f.setAutocapitalizationType(if class == 0 { UITextAutocapitalizationType::Sentences } else { UITextAutocapitalizationType::None });
            // Disable iOS smart punctuation (-- -> em-dash, ' -> curly apostrophe, " -> curly quote,
            // smart space insertion) for passphrases, URLs, keys, numbers, and emails so secrets never
            // silently diverge from what the user typed on Desktop.
            // Safety: UITextSmart*Type enums are NSInteger (0 = Default, 1 = No) on iOS 11+.
            let smart: isize = if plain { 1 } else { 0 };
            unsafe {
                let _: () = msg_send![&**f, setSmartDashesType: smart];
                let _: () = msg_send![&**f, setSmartQuotesType: smart];
                let _: () = msg_send![&**f, setSmartInsertDeleteType: smart];
            }
        }
        f.setHidden(false);
        if focus {
            f.becomeFirstResponder();
        }
    }

    /// Reads the live text currently inside the prompt `UITextField` (so tapping OK never misses
    /// text inserted by paste, AutoFill, or IME commit right before touch-up).
    pub fn prompt_text(&self) -> String {
        self.prompt.text().map(|t| t.to_string()).unwrap_or_default()
    }

    pub fn hide_prompt(&self) {
        self.prompt.resignFirstResponder();
        self.prompt.setText(Some(ns_string!("")));
        self.prompt.setHidden(true);
    }

    /// The typing lines' ink (0xRRGGBB).
    pub fn set_ink(&self, text: u32, hint: u32) {
        self.ink.set((text, hint));
        for f in [&self.search, &self.prompt] {
            f.setKeyboardAppearance(keyboard_for(text));
            f.setTextColor(Some(&color(text)));
            unsafe { f.setTintColor(Some(&color(text))) };
        }
        let (a, b) = self.hints.borrow().clone();
        self.set_hint(&self.search, &a);
        self.set_hint(&self.prompt, &b);
    }

    pub fn set_prompt_ink(&self, text: u32) {
        self.prompt.setKeyboardAppearance(keyboard_for(text));
        self.prompt.setTextColor(Some(&color(text)));
        unsafe { self.prompt.setTintColor(Some(&color(text))) };
    }

    /// The hint shown in an empty line, in the app's hint colour (the system's own grey is meant
    /// for the system's look, which may be light while the app's page is dark).
    fn set_hint(&self, f: &UITextField, hint: &str) {
        let c = color(self.ink.get().1);
        let obj: &AnyObject = &c;
        let key: &NSString = unsafe { objc2_ui_kit::NSForegroundColorAttributeName };
        let attrs = objc2_foundation::NSDictionary::from_slices(&[key], &[obj]);
        let text = unsafe { objc2_foundation::NSAttributedString::new_with_attributes(&NSString::from_str(hint), &attrs) };
        f.setAttributedPlaceholder(Some(&text));
    }

    fn place(&self, f: &UITextField, scale: f32, left: i32, top: i32, right: i32, height: i32) {
        let s = scale as f64;
        let w = self.view.bounds().size.width - (left + right) as f64 / s;
        f.setFrame(objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(left as f64 / s, top as f64 / s), objc2_foundation::NSSize::new(w.max(1.0), height as f64 / s)));
    }

    /// True while a typing line has the keyboard.
    pub fn typing(&self) -> bool {
        self.search.isFirstResponder() || self.prompt.isFirstResponder()
    }

    #[allow(dead_code)]
    fn keep(&self) -> &Ticker {
        &self.ticker
    }
}

/// UIKit's entry. Never returns.
pub fn main() {
    // The classes the Info.plist names must exist before UIKit looks for them.
    let _ = (SceneDelegate::class(), AppDelegate::class(), HoloView::class(), HoloViewController::class(), Ticker::class());
    let mtm = MainThreadMarker::new().expect("main thread");
    let _ = mtm;
    // Safety: the process's own argument list.
    let code = unsafe {
        #[allow(deprecated)]
        objc2_ui_kit::UIApplicationMain(*_NSGetArgc(), NonNull::new(*_NSGetArgv()).expect("argv"), None, Some(ns_string!("HoloAppDelegate")))
    };
    std::process::exit(code);
}
