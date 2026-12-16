//! The wallpaper windows on macOS: one borderless window per screen at the
//! desktop level (between the system wallpaper and Finder's icons), all drawn
//! by one thread on one Metal device. The same API as Windows' `wall.rs`
//! (`Walls`, `Msg`, `Options`, `Status`, `Calls`), so the app and the test
//! program talk to both the same way; lib.rs names this file `wall` on a Mac.
//!
//! What differs from Windows, and why:
//!
//! - AppKit windows can only be made, changed and closed on the main thread.
//!   So `Walls::open` makes them there (straight away when called on the main
//!   thread, otherwise it waits for the main thread), and the walls' thread
//!   only draws. When it ends it hands its windows back to the main thread to
//!   be closed (`close_windows`), without waiting. The main thread never waits
//!   for the walls' thread either (`close` there returns at once): the walls
//!   call into the app (`Calls`), which may wait for the main thread.
//! - The window rules are those of the web walls (src-tauri/src/platform/macos.rs
//!   `attach`): the desktop level asked of macOS (`CGWindowLevelForKey`, it
//!   moves between releases), every Space, stationary, out of Cmd+Tab, clicks
//!   go through to the desktop.
//! - Retina: each window's view is layer-backed, and wgpu puts its Metal
//!   layer inside it (raw-window-metal), which follows the screen's scale by
//!   itself. The drawing is in the screen's real pixels (`Rect` w and h);
//!   characters keep their size in points (`Target::dpr` = the scale).
//! - Colour: the Metal layer is tagged sRGB (`SurfaceColorSpace::Srgb`), so a
//!   P3 screen shows the same colours as WebKit showed for the web wallpapers,
//!   not stronger ones (WS4-3).
//! - A screen that sleeps (`CGDisplayIsAsleep`) isn't drawn, and a window
//!   nobody can see (a fullscreen app on its Space, the screen locked) is
//!   skipped by wgpu itself (`Occluded`).
//!
//! Never a crash and never a black desktop: as on Windows, whatever stops the
//! walls ends the thread with a reason in its `Status`, and the app decides
//! what to draw instead (src-tauri/src/nativewall.rs `watch`).

use crate::apps::{Apps, Reaction};
use crate::cover::{self, Cover};
use crate::gpu::Gpu;
use crate::overlay::{Overlay, View, quads::Tex};
pub use crate::overlay::Calls;
use crate::scenes::{self, Look, Opts, Painter, Scene, Target};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use raw_window_handle::{AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A monitor: where it is and its size, in the units of Tauri's monitor list
/// (on macOS: points times the screen's OWN scale, so the real pixels)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// its scale (2.0 on a Retina screen): characters keep their size in points
    pub scale: f32,
}

pub enum Msg {
    Reaction(Reaction),
    /// the cursor over the bare desktop: which monitor, points from its top-left; None = not over it.
    /// And whether Control is held (for corners that need it).
    /// Where the cursor is (monitor, x, y), Ctrl held, and whether it's on a
    /// desktop icon (the hover corners don't hear it there)
    Cursor(Option<(usize, f32, f32)>, bool, bool),
    /// something the web version's host page hears as an event: "clock", "hover",
    /// "nowplaying", "nowplaying-prefs", "oled", with the same JSON
    Event(String, serde_json::Value),
    /// per monitor: stop drawing it (covered, fullscreen app, battery ...)
    Paused(Vec<bool>),
    /// show another wallpaper
    Scene(String, Opts),
    Fps(u32),
    Quit,
}

pub struct Options {
    pub scene: String,
    /// the wallpaper's own options (tint ...)
    pub opts: Opts,
    pub monitors: Vec<Rect>,
    /// false: ordinary windows that read the cursor themselves (for trying things)
    pub behind_icons: bool,
    /// Some: cover mode, the screensaver (cover.rs): above everything on every
    /// screen, the cursor hidden, ended by input (`behind_icons` is then ignored)
    pub cover: Option<Cover>,
    pub fps: u32,
    /// print frame time and memory every 5 s
    pub stats: bool,
}

/// How the walls are doing
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// making the windows and the graphics device
    Starting,
    /// drawing; the graphics card's name
    Running(String),
    /// the thread has ended: why ("" = told to quit), and whether it had been drawing
    Ended { reason: String, ran: bool },
}

/// AFTERGLOW_FAIL=<what>[,<what>…] makes one step fail on purpose, to test what
/// the app does then. The same names as on Windows; on a Mac:
///   adapter        no graphics adapter at all
///   software-only  no real graphics card (never happens on a Mac: every one has Metal)
///   device         the graphics device can't be made
///   window         a wallpaper window can't be made
///   surface        a window can't be drawn into
///   panic-start    a wallpaper panics while it's being made
///   panic          a wallpaper panics 3 s into drawing
///   lost           the graphics device is lost 3 s into drawing
pub fn forced(what: &str) -> bool {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| std::env::var("AFTERGLOW_FAIL").unwrap_or_default().split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect())
        .iter()
        .any(|w| w == what)
}

// ---- the main thread ----
//
// `dispatch_sync_f` runs a function on the main thread and waits for it;
// `dispatch_async_f` leaves it there and goes on. The main thread runs them
// from its event loop (Tauri's, or `run_app`'s in the test program).

unsafe extern "C" {
    static _dispatch_main_q: c_void; // what the dispatch_get_main_queue() macro returns
    fn dispatch_sync_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn pthread_main_np() -> i32;
}

pub(crate) fn is_main_thread() -> bool {
    unsafe { pthread_main_np() != 0 }
}

/// Run `f` on the main thread and wait for its answer. None: it panicked
/// (a panic must not cross back through the C call; it's caught there).
pub(crate) fn on_main<R: Send, F: FnOnce() -> R + Send>(f: F) -> Option<R> {
    if is_main_thread() {
        // (a pool for the objects AppKit hands back for a moment, freed when it ends)
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| autoreleasepool(|_| f()))).ok();
    }
    struct Job<F, R> {
        f: Option<F>,
        out: Option<R>,
    }
    extern "C" fn work<F: FnOnce() -> R, R>(context: *mut c_void) {
        // the Job below, alive until dispatch_sync_f returns
        let job = unsafe { &mut *(context as *mut Job<F, R>) };
        if let Some(f) = job.f.take() {
            job.out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| autoreleasepool(|_| f()))).ok();
        }
    }
    let mut job: Job<F, R> = Job { f: Some(f), out: None };
    unsafe { dispatch_sync_f(&raw const _dispatch_main_q, &mut job as *mut Job<F, R> as *mut c_void, work::<F, R>) };
    job.out
}

/// Run `f` on the main thread later (now, if this is the main thread)
pub(crate) fn on_main_later(f: impl FnOnce() + Send + 'static) {
    if is_main_thread() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        return;
    }
    type Boxed = Box<dyn FnOnce() + Send>;
    extern "C" fn work(context: *mut c_void) {
        // the box made below: this is its only owner now
        let f = unsafe { Box::from_raw(context as *mut Boxed) };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    }
    let boxed: Box<Boxed> = Box::new(Box::new(f));
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(boxed) as *mut c_void, work) };
}

/// The test program's event loop: run `f` on a thread of its own while the
/// main thread runs AppKit (windows need it), then end the program.
/// (In the app, Tauri runs the main thread.)
pub fn run_app(f: impl FnOnce() + Send + 'static) -> ! {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        // NSApplicationActivationPolicyAccessory: no Dock icon, as AfterGlow
        let _: bool = msg_send![app, setActivationPolicy: 1isize];
        std::thread::spawn(move || {
            f();
            std::process::exit(0);
        });
        let _: () = msg_send![app, run];
    }
    std::process::exit(0)
}

// ---- AppKit and CoreGraphics ----

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CGPoint {
    pub x: f64,
    pub y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CGSize {
    pub width: f64,
    pub height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}
// how these look to Objective-C (msg_send! checks it)
unsafe impl objc2::Encode for CGPoint {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGSize {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGRect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsAsleep(display: u32) -> u32;
    /// the Metal device driving a display (+1: ours to release)
    fn CGDirectDisplayCopyCurrentMetalDevice(display: u32) -> *mut AnyObject;
    fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
    fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
    fn CGDisplayModeRelease(mode: *mut c_void);
    /// the level of the screensaver and the lock screen's shield: above every app, the menu bar and the Dock
    fn CGShieldingWindowLevel() -> i32;
    /// seconds since the last event of a kind (state 1: the hardware's, all apps)
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
}
// AppKit itself is linked by objc2's class! lookups at run time; the
// framework must still be loaded, which this does
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

const DESKTOP_WINDOW_LEVEL_KEY: i32 = 2; // kCGDesktopWindowLevelKey
// NSWindowCollectionBehavior bits
pub(crate) const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
pub(crate) const STATIONARY: usize = 1 << 4;
pub(crate) const IGNORES_CYCLE: usize = 1 << 6;
/// shown beside a fullscreen app on its Space too
pub(crate) const FULL_SCREEN_AUXILIARY: usize = 1 << 8;

/// An NSString as a Rust String
unsafe fn rust_string(s: *mut AnyObject) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let utf8: *const c_char = unsafe { msg_send![&*s, UTF8String] };
    if utf8.is_null() { None } else { Some(unsafe { CStr::from_ptr(utf8) }.to_string_lossy().into_owned()) }
}

/// A Rust string as an NSString (autoreleased: use it straight away)
unsafe fn ns_string(s: &CStr) -> *mut AnyObject {
    unsafe { msg_send![class!(NSString), stringWithUTF8String: s.as_ptr()] }
}

/// One of our windows: an NSWindow, kept alive by this. Only ever touched on
/// the main thread (moved there to be closed), which is what makes sending
/// it to other threads all right.
pub(crate) struct Window(pub(crate) Retained<AnyObject>);
unsafe impl Send for Window {}

/// What the main thread made for one monitor: its window, the surface wgpu
/// draws into (in the window's view), and things the walls' thread reads
struct Made {
    window: Window,
    surface: wgpu::Surface<'static>,
    /// the window's frame, AppKit points (y up from the bottom of the main screen)
    frame: CGRect,
    /// its screen's display id (to see whether it sleeps)
    display: u32,
    /// its screen's scale (backingScaleFactor)
    scale: f64,
    /// its screen's refresh rate, Hz (0: unknown)
    hz: f64,
}

/// A screen's refresh rate in Hz, 0 when macOS doesn't say. NSScreen's
/// maximumFramesPerSecond (macOS 12+, 120 on a ProMotion screen), else the
/// display mode's (which is 0 for many built-in screens). Main thread.
unsafe fn refresh_hz(screen: *mut AnyObject, display: u32) -> f64 {
    unsafe {
        if !screen.is_null() {
            let asks: bool = msg_send![&*screen, respondsToSelector: objc2::sel!(maximumFramesPerSecond)];
            if asks {
                let fps: isize = msg_send![&*screen, maximumFramesPerSecond];
                if fps > 1 {
                    return fps as f64;
                }
            }
        }
        let mode = CGDisplayCopyDisplayMode(display);
        if mode.is_null() {
            return 0.0;
        }
        let hz = CGDisplayModeGetRefreshRate(mode);
        CGDisplayModeRelease(mode);
        if hz > 1.0 { hz } else { 0.0 }
    }
}

/// The height of the main screen, points: AppKit's y runs up from its bottom,
/// Tauri's (and CoreGraphics') down from its top. Main thread.
pub(crate) unsafe fn primary_height() -> f64 {
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return 0.0;
        }
        let n: usize = msg_send![&*screens, count];
        if n == 0 {
            return 0.0;
        }
        let first: *mut AnyObject = msg_send![&*screens, objectAtIndex: 0usize];
        let frame: CGRect = msg_send![&*first, frame];
        frame.size.height
    }
}

/// A screen's display id (NSScreenNumber); 0 if it can't be read. Main thread.
unsafe fn display_id(screen: *mut AnyObject) -> u32 {
    unsafe {
        if screen.is_null() {
            return 0;
        }
        let info: *mut AnyObject = msg_send![&*screen, deviceDescription];
        if info.is_null() {
            return 0;
        }
        let number: *mut AnyObject = msg_send![&*info, objectForKey: ns_string(c"NSScreenNumber")];
        if number.is_null() {
            return 0;
        }
        msg_send![&*number, unsignedIntValue]
    }
}

/// A monitor's scale, 1 if it has none
fn scale_of(m: &Rect) -> f64 {
    if m.scale > 0.0 { m.scale as f64 } else { 1.0 }
}

/// Where monitor `i`'s window goes, in AppKit's units: points, y up from the
/// bottom of the main screen (`primary_h` points high). `m` is in Tauri's
/// units, points times that screen's own scale.
fn window_frame(m: &Rect, primary_h: f64, behind: bool, i: usize) -> CGRect {
    let s = scale_of(m);
    // back to points
    let (mut x, mut top, w, h) = (m.x as f64 / s, m.y as f64 / s, m.w as f64 / s, m.h as f64 / s);
    if !behind {
        // ordinary windows, stepped down from the top-left like on Windows
        x += 60.0 + 40.0 * i as f64;
        top += 60.0 + 40.0 * i as f64;
    }
    CGRect { origin: CGPoint { x, y: primary_h - top - h }, size: CGSize { width: w, height: h } }
}

/// A screen's frame (AppKit's units) as Tauri's monitor list gives it: top-left
/// origin, y down, then times the screen's own scale. The opposite of `window_frame`.
fn tauri_rect(frame: &CGRect, primary_h: f64, scale: f64) -> Rect {
    let top = primary_h - frame.origin.y - frame.size.height;
    Rect {
        x: (frame.origin.x * scale).round() as i32,
        y: (top * scale).round() as i32,
        w: (frame.size.width * scale).round() as u32,
        h: (frame.size.height * scale).round() as u32,
        scale: scale as f32,
    }
}

/// The picture's size in real pixels, and the scale it is drawn at, for
/// monitor `m` whose window ended up on a screen of `screen_scale`. Behind
/// the icons, `m` is already the screen's real pixels. An ordinary window
/// (the test program) is given at `m.scale`: times the screen's own scale.
fn drawing_size(m: &Rect, screen_scale: f64, behind: bool) -> (u32, u32, f32) {
    let m_scale = m.scale.max(0.5);
    if behind {
        (m.w.max(1), m.h.max(1), m_scale)
    } else {
        let s = screen_scale.max(0.5) as f32 / m_scale;
        (((m.w as f32 * s).round() as u32).max(1), ((m.h as f32 * s).round() as u32).max(1), screen_scale.max(0.5) as f32)
    }
}

/// `p` (AppKit's units) inside `frame`: points from the frame's top-left
fn point_in(frame: &CGRect, p: CGPoint) -> Option<(f32, f32)> {
    let (x, y) = (p.x - frame.origin.x, frame.origin.y + frame.size.height - p.y);
    (x >= 0.0 && y >= 0.0 && x < frame.size.width && y < frame.size.height).then_some((x as f32, y as f32))
}

/// Make one wallpaper window and its surface. Main thread.
unsafe fn make_window(instance: &wgpu::Instance, m: &Rect, primary_h: f64, behind: bool, cover: bool, i: usize) -> Result<Made, String> {
    unsafe {
        let s = scale_of(m);
        // the screensaver's windows take the whole screen, like the walls behind the icons
        let behind = behind || cover;
        let frame = window_frame(m, primary_h, behind, i);
        if forced("window") {
            return Err("a wallpaper window couldn't be made (AFTERGLOW_FAIL)".into());
        }
        // borderless; an ordinary window has a title bar and can be moved and miniaturised
        let style: usize = if behind { 0 } else { 1 | 4 | 8 }; // titled, miniaturizable, resizable
        let alloc: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
        // backing 2: NSBackingStoreBuffered
        let window: Option<Retained<AnyObject>> = msg_send![alloc, initWithContentRect: frame, styleMask: style, backing: 2usize, defer: false];
        let Some(window) = window else {
            return Err("a wallpaper window couldn't be made".into());
        };
        // we hold it and close it ourselves; AppKit mustn't free it on close too
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        // Cmd+H in Settings hides that window, never this one
        let _: () = msg_send![&*window, setCanHide: false];
        if cover {
            // the screensaver: above every app, the menu bar and the Dock, on every
            // Space (fullscreen ones too); input is watched by the walls' thread
            let _: () = msg_send![&*window, setLevel: CGShieldingWindowLevel() as isize];
            let _: () = msg_send![&*window, setCollectionBehavior: CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY];
            let _: () = msg_send![&*window, setIgnoresMouseEvents: true];
            let _: () = msg_send![&*window, setHasShadow: false];
        } else if behind {
            // between the system wallpaper and the icons (see the top of this file)
            let level = CGWindowLevelForKey(DESKTOP_WINDOW_LEVEL_KEY) as isize;
            let _: () = msg_send![&*window, setLevel: level];
            let _: () = msg_send![&*window, setCollectionBehavior: CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE];
            let _: () = msg_send![&*window, setIgnoresMouseEvents: true];
            let _: () = msg_send![&*window, setHasShadow: false];
        } else {
            let _: () = msg_send![&*window, setTitle: ns_string(c"AfterGlow")];
        }
        // black until the first frame, like the scenes' black
        let black: *mut AnyObject = msg_send![class!(NSColor), blackColor];
        let _: () = msg_send![&*window, setBackgroundColor: black];
        let _: () = msg_send![&*window, setOpaque: true];
        // NSWindowAnimationBehaviorNone: no fade in or out
        let _: () = msg_send![&*window, setAnimationBehavior: 2isize];

        // the view's own layer, which wgpu puts its Metal layer into
        let view: *mut AnyObject = msg_send![&*window, contentView];
        let Some(view) = std::ptr::NonNull::new(view as *mut c_void) else {
            return Err("a wallpaper window has no view".into());
        };
        let _: () = msg_send![view.as_ptr() as *mut AnyObject, setWantsLayer: true];
        let _: () = msg_send![&*window, orderFrontRegardless];

        let screen: *mut AnyObject = msg_send![&*window, screen];
        let display = display_id(screen);
        let scale: f64 = if screen.is_null() { s } else { msg_send![&*screen, backingScaleFactor] };
        let hz = refresh_hz(screen, display);
        let surface = if forced("surface") {
            Err("AFTERGLOW_FAIL".to_string())
        } else {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
                    raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(view)),
                })
                .map_err(|e| e.to_string())
        };
        let window = Window(window);
        match surface {
            Ok(surface) => Ok(Made { window, surface, frame, display, scale, hz }),
            Err(e) => {
                close_here(vec![window]);
                Err(format!("a wallpaper window can't be drawn into: {e}"))
            }
        }
    }
}

/// Make every monitor's window. Main thread. Err: the windows made so far are closed again.
fn make_windows(instance: &wgpu::Instance, monitors: &[Rect], behind: bool, cover: bool) -> Result<Vec<Made>, String> {
    let mut made = Vec::new();
    let primary_h = unsafe { primary_height() };
    for (i, m) in monitors.iter().enumerate() {
        match unsafe { make_window(instance, m, primary_h, behind, cover, i) } {
            Ok(one) => made.push(one),
            Err(e) => {
                // surfaces go before their windows
                let windows = made.into_iter().map(|m| m.window).collect();
                close_here(windows);
                return Err(e);
            }
        }
    }
    Ok(made)
}

/// Take windows off the screen and let them go. Main thread.
fn close_here(windows: Vec<Window>) {
    for w in windows {
        unsafe {
            let nil: *const AnyObject = std::ptr::null();
            let _: () = msg_send![&*w.0, orderOut: nil];
            let _: () = msg_send![&*w.0, close];
        }
        // the last hold on it: freed here, on the main thread
        drop(w);
    }
}

/// Close windows from any thread (on the main thread, now or soon)
pub(crate) fn close_windows(windows: Vec<Window>) {
    if !windows.is_empty() {
        on_main_later(move || close_here(windows));
        // a moment later: AppKit is still busy with them right after
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            on_main_later(empty_event);
        });
    }
}

/// Give the app an event that means nothing. AppKit holds on to a closed
/// window in the pool of its event loop, which it empties only when an event
/// arrives. Behind the icons none may come for hours, and the window waited
/// there with its Metal layer and that layer's screen buffers (75 to 110 MB
/// on a Retina MacBook). Main thread.
fn empty_event() {
    const APPLICATION_DEFINED: usize = 15; // NSEventTypeApplicationDefined
    unsafe {
        let nil: *mut AnyObject = std::ptr::null_mut();
        let event: *mut AnyObject = msg_send![
            class!(NSEvent),
            otherEventWithType: APPLICATION_DEFINED,
            location: CGPoint { x: 0.0, y: 0.0 },
            modifierFlags: 0usize,
            timestamp: 0.0f64,
            windowNumber: 0isize,
            context: nil,
            subtype: 0i16,
            data1: 0isize,
            data2: 0isize
        ];
        if !event.is_null() {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, postEvent: event, atStart: false];
        }
    }
}

/// Let go of our hold on windows from any thread: the last hold frees an
/// NSWindow, which must happen on the main thread
fn release_windows(windows: Vec<Window>) {
    if !windows.is_empty() {
        on_main_later(move || drop(windows));
    }
}

// ---- the walls ----

pub struct Walls {
    tx: Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
    status: Arc<Mutex<Status>>,
    /// the windows, in the order of the monitors (closed when the walls are)
    windows: Vec<Window>,
}

/// wall.rs's watchdog (the screensaver's windows staying up although input
/// ended it) has no twin here: the windows let every event through, so the Mac
/// stays usable under them.
pub fn on_stuck(_f: fn()) {}

/// Input has ended the screensaver, and whether its windows stay up after that
static WOKEN: AtomicBool = AtomicBool::new(false);
static STAYS: AtomicBool = AtomicBool::new(false);

/// Has input ended the screensaver? (its windows may still be up: `stay_when_woken`)
pub fn woken() -> bool {
    WOKEN.load(Ordering::Relaxed)
}

/// The Mac is to lock when input ends the screensaver: its last picture then
/// stays up until the app closes it, once the lock screen is in front, so the
/// desktop never shows between (cover::STAY seconds at most)
pub fn stay_when_woken(stays: bool) {
    STAYS.store(stays, Ordering::Relaxed);
}

/// Input came. Wait for the app to lock and close the windows, if they are to
/// stay. Nothing is drawn meanwhile: behind the lock screen macOS may never
/// hand out another drawable, and waiting for one would keep them up for good.
fn stay(rx: &Receiver<Msg>) {
    let since = Instant::now();
    WOKEN.store(true, Ordering::Relaxed);
    while !cover::goes(Some(since.elapsed().as_secs_f64()), STAYS.load(Ordering::Relaxed)) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            _ => {}
        }
    }
}

impl Walls {
    /// Make the windows (on the main thread) and start the walls' thread,
    /// which starts drawing. `calls`: what the walls ask of the app. Returns
    /// once the windows are made; how it went shows in `status` (or wait for
    /// it with `wait_ready`). Err only when there is no such wallpaper or no
    /// thread could be started.
    pub fn open(options: Options, calls: Calls) -> Result<Walls, String> {
        let scene = scenes::by_name(&options.scene).ok_or_else(|| format!("no native wallpaper called {}", options.scene))?;
        let (tx, rx) = mpsc::channel();
        let ended = |reason: String| {
            let status = Arc::new(Mutex::new(Status::Ended { reason, ran: false }));
            Ok(Walls { tx: tx.clone(), thread: None, status, windows: Vec::new() })
        };
        if options.monitors.is_empty() {
            return ended("no screens".into());
        }
        let instance = instance();
        let behind = options.behind_icons;
        let cover = options.cover.is_some();
        if cover {
            WOKEN.store(false, Ordering::Relaxed);
        }
        let made = match on_main(|| {
            let made = make_windows(&instance, &options.monitors, behind, cover);
            if cover && made.is_ok() {
                hide_cursor(true);
            }
            made
        }) {
            Some(Ok(made)) => made,
            Some(Err(e)) => return ended(e),
            None => return ended("making the windows panicked".into()),
        };
        // The walls' thread draws into the windows and closes them when it
        // ends; this keeps a hold on them too, to show and hide them (`show`).
        let mut windows = Vec::new();
        let mut theirs = Vec::new();
        let mut parts = Vec::new();
        for m in made {
            windows.push(Window(m.window.0.clone()));
            theirs.push(m.window);
            parts.push(Part { surface: m.surface, frame: m.frame, display: m.display, scale: m.scale, hz: m.hz });
        }
        let status = Arc::new(Mutex::new(Status::Starting));
        let shared = status.clone();
        let started = std::thread::Builder::new().name("afterglow walls".into()).spawn(move || {
            // A panic anywhere in here (a wallpaper's bug) ends only this
            // thread, with its message as the reason: the app carries on.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(options, scene, rx, calls, &shared, instance, parts)));
            // (the surfaces are gone by now: they were run's)
            close_windows(theirs);
            if cover {
                on_main_later(|| hide_cursor(false));
            }
            crate::report::ended();
            let reason = match result {
                Ok(Ok(())) => String::new(),
                Ok(Err(e)) => e,
                Err(payload) => format!("panic: {}", panic_text(&payload)),
            };
            let mut st = shared.lock().unwrap_or_else(|p| p.into_inner());
            let ran = matches!(*st, Status::Running(_));
            *st = Status::Ended { reason, ran };
        });
        match started {
            Ok(thread) => Ok(Walls { tx, thread: Some(thread), status, windows }),
            // (the surfaces and the thread's holds went with the closure that
            // never ran; ours is the last, let go of on the main thread)
            Err(e) => {
                close_windows(windows);
                Err(format!("starting the walls' thread: {e}"))
            }
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Wait (at most `timeout`) until the walls draw or have failed. Ok: the graphics card's name
    pub fn wait_ready(&self, timeout: Duration) -> Result<String, String> {
        let until = Instant::now() + timeout;
        loop {
            match self.status() {
                Status::Running(card) => return Ok(card),
                Status::Ended { reason, .. } => return Err(if reason.is_empty() { "closed".into() } else { reason }),
                Status::Starting if Instant::now() >= until => return Err("timed out starting".into()),
                Status::Starting => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    pub fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg); // the thread is gone: nothing to tell
    }

    /// Show or hide each monitor's window (alpha 0 keeps it on its Spaces, so
    /// it's back at once). For a fullscreen app on a notched Mac: it starts
    /// below the notch, and the strip beside the notch is see-through, so a
    /// window on every Space would show there (src-tauri/src/host.rs `fullscreen_loop`).
    pub fn show(&self, shown: &[bool]) {
        let each: Vec<(Window, bool)> = self.windows.iter().zip(shown).map(|(w, &on)| (Window(w.0.clone()), on)).collect();
        on_main_later(move || {
            for (w, on) in each {
                let alpha: f64 = if on { 1.0 } else { 0.0 };
                unsafe {
                    let _: () = msg_send![&*w.0, setAlphaValue: alpha];
                }
            }
        });
    }

    /// Close the windows: the thread ends and closes them. Off the main
    /// thread this waits for that; on it, it doesn't (see the top of this file).
    /// How it ended (as far as it has).
    pub fn close(self) -> Status {
        let status = self.status.clone();
        drop(self); // see Drop
        let status = status.lock().unwrap_or_else(|p| p.into_inner());
        status.clone()
    }

    /// Still drawing? (false once the thread has ended)
    pub fn is_open(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Wait until the walls stop (an error, or the test program's time is up)
    pub fn wait(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Walls {
    /// Tell the thread to end (it drops the surfaces, then has the windows
    /// closed on the main thread). Waited for, except on the main thread,
    /// which must stay free for what the walls may be asking of the app.
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            if !is_main_thread() {
                let _ = t.join();
            }
        }
        release_windows(std::mem::take(&mut self.windows));
    }
}

/// A panic's message, as far as it can be read
fn panic_text(payload: &Box<dyn std::any::Any + Send>) -> String {
    payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "(no message)".into())
}

/// How long the cursor rests on a waiting app before it counts as seen
const REST: Duration = Duration::from_millis(800);

/// What the walls' thread gets for each monitor from the main thread
struct Part {
    surface: wgpu::Surface<'static>,
    frame: CGRect,
    display: u32,
    scale: f64,
    hz: f64,
}

/// One monitor's window and what draws into it
struct Monitor {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    target: Target,
    painter: Box<dyn Painter>,
    /// the wallpaper as a picture (while paused with corners on, or with OLED care): what to draw it into, and to lay it into a frame
    picture: Option<(wgpu::TextureView, Tex)>,
    frame: CGRect,
    display: u32,
}

/// This process's memory: its footprint (what Activity Monitor shows as
/// Memory) and its memory in RAM right now, MB
pub fn memory_mb() -> (f64, f64) {
    // task_vm_info, as far as phys_footprint (<mach/task_info.h>)
    #[repr(C)]
    #[derive(Default)]
    struct TaskVmInfo {
        virtual_size: u64,
        region_count: i32,
        page_size: i32,
        resident_size: u64,
        resident_size_peak: u64,
        device: u64,
        device_peak: u64,
        internal: u64,
        internal_peak: u64,
        external: u64,
        external_peak: u64,
        reusable: u64,
        reusable_peak: u64,
        purgeable_volatile_pmap: u64,
        purgeable_volatile_resident: u64,
        purgeable_volatile_virtual: u64,
        compressed: u64,
        compressed_peak: u64,
        compressed_lifetime: u64,
        phys_footprint: u64,
    }
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }
    const TASK_VM_INFO: i32 = 22;
    let mut info = TaskVmInfo::default();
    // counted in 32-bit words
    let mut count = (std::mem::size_of::<TaskVmInfo>() / 4) as u32;
    let ok = unsafe { task_info(mach_task_self_, TASK_VM_INFO, &mut info as *mut TaskVmInfo as *mut i32, &mut count) } == 0;
    if !ok {
        return (0.0, 0.0);
    }
    (info.phys_footprint as f64 / 1048576.0, info.resident_size as f64 / 1048576.0)
}

/// CPU time this process has used so far (every thread, user and kernel), seconds
pub fn cpu_seconds() -> f64 {
    // <sys/resource.h>: struct timeval is a 64-bit second count and a 32-bit
    // microsecond count (then padding); struct rusage starts with two of them
    #[repr(C)]
    #[derive(Default)]
    struct TimeVal {
        sec: i64,
        usec: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct RUsage {
        user: TimeVal,
        system: TimeVal,
        rest: [i64; 14],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut RUsage) -> i32;
    }
    const RUSAGE_SELF: i32 = 0;
    let mut usage = RUsage::default();
    if unsafe { getrusage(RUSAGE_SELF, &mut usage) } != 0 {
        return 0.0;
    }
    let secs = |t: &TimeVal| t.sec as f64 + t.usec as f64 / 1e6;
    secs(&usage.user) + secs(&usage.system)
}

pub fn instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::METAL;
    wgpu::Instance::new(desc)
}

/// The name of the graphics card driving the main screen. On a Mac with two
/// (an Intel MacBook Pro with a Radeon) drawing on the other one means every
/// frame is copied across, as on Windows; so this one is used (WS4-6).
fn screen_card() -> Option<String> {
    // (the name is handed back for a moment: a pool to free it in)
    autoreleasepool(|_| unsafe {
        let device = CGDirectDisplayCopyCurrentMetalDevice(CGMainDisplayID());
        // +1 from a Copy function: Retained releases it when dropped
        let device: Retained<AnyObject> = Retained::from_raw(device)?;
        let name: *mut AnyObject = msg_send![&*device, name];
        rust_string(name)
    })
}

/// A graphics device for drawing wallpapers, able to draw to `surface` if one is given
pub fn device(instance: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    if forced("software-only") {
        return Err("no graphics card (AFTERGLOW_FAIL)".into());
    }
    let adapter = if forced("adapter") {
        None
    } else {
        let card = screen_card();
        let all = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::METAL));
        all.into_iter().find(|a| card.as_deref() == Some(a.get_info().name.as_str())).or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::None,
                compatible_surface: surface,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
            .ok()
        })
    };
    let Some(adapter) = adapter else {
        return Err(if forced("adapter") { "no graphics adapter (AFTERGLOW_FAIL)".into() } else { "no graphics adapter".into() });
    };
    if forced("device") {
        return Err("the graphics device couldn't be made (AFTERGLOW_FAIL)".into());
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("afterglow"),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    }))
    .map_err(|e| format!("the graphics device couldn't be made: {e}"))?;
    Ok((adapter, device, queue))
}

/// The walls' thread: set up drawing into the windows, then draw until told
/// to quit. Err: why it can't draw (setup) or stopped drawing (the device lost).
/// Never waits for the main thread (see the top of this file).
fn run(options: Options, mut scene: &'static Scene, rx: Receiver<Msg>, calls: Calls, status: &Mutex<Status>, instance: wgpu::Instance, parts: Vec<Part>) -> Result<(), String> {
    let Calls { seen: on_seen, state, act, toggle } = calls;
    let (adapter, device, queue) = device(&instance, parts.first().map(|p| &p.surface))?;
    // the main screen's refresh rate, as on Windows (the first screen's if it isn't one of ours)
    let main = unsafe { CGMainDisplayID() };
    let main_hz = parts.iter().find(|p| p.display == main).or(parts.first()).map_or(0.0, |p| p.hz);
    // Settings' pictures draw on this device while the walls have it (no second one)
    let _shared = crate::offscreen::ShareWalls::new(crate::headless::Headless::of(&adapter, &device, &queue));
    // the device lost (a GPU unplugged, a driver crash): the walls end and the app decides what next
    let lost = Arc::new(AtomicBool::new(false));
    let flag = lost.clone();
    device.set_device_lost_callback(move |reason, _| {
        if reason != wgpu::DeviceLostReason::Destroyed {
            flag.store(true, Ordering::Relaxed);
        }
    });
    if options.stats {
        let info = adapter.get_info();
        println!("drawing {} on: {} ({:?}); device made: {:?} MB", scene.name, info.name, info.backend, memory_mb());
    }
    let mut opts = options.opts.clone();
    let mut monitors = Vec::new();
    for (part, m) in parts.into_iter().zip(&options.monitors) {
        // the screen's real pixels (its points times its scale)
        let (w, h, scale) = drawing_size(m, part.scale, options.behind_icons || options.cover.is_some());
        let caps = part.surface.get_capabilities(&adapter);
        // plain bytes, not sRGB-encoded on write: the same numbers the web version puts on its canvas
        let Some(format) = caps.formats.iter().copied().find(|f| !f.is_srgb()).or(caps.formats.first().copied()) else {
            return Err("a wallpaper window offers no picture format to draw in".into());
        };
        let Some(mut config) = part.surface.get_default_config(&adapter, w, h) else {
            return Err("a wallpaper window can't be set up for drawing".into());
        };
        config.format = format;
        // Those numbers mean sRGB colours. Tagging the layer sRGB has macOS
        // convert them for a P3 screen, as WebKit did for the web
        // wallpapers; untagged they'd be shown as P3 and look stronger (WS4-3).
        config.color_space = wgpu::SurfaceColorSpace::Srgb;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        part.surface.configure(&device, &config);
        let target = Target { format, px_w: w, px_h: h, dpr: scale };
        if forced("panic-start") {
            panic!("a wallpaper panicked while being made (AFTERGLOW_FAIL=panic-start)");
        }
        let painter = (scene.make)(&Gpu { device: &device, queue: &queue }, target, &opts);
        monitors.push(Monitor { surface: part.surface, config, target, painter, picture: None, frame: part.frame, display: part.display });
    }
    let format = monitors.first().map_or(wgpu::TextureFormat::Bgra8Unorm, |m| m.target.format);
    let mut overlay = Overlay::new(Some(&Gpu { device: &device, queue: &queue }), format, monitors.len(), state, act, toggle);
    let tint_of = |opts: &Opts| opts.get("tint").cloned().unwrap_or_default();
    overlay.set_wall(scene.name, &tint_of(&opts));
    if options.stats {
        println!("{} monitor(s) ready: {:?} MB", monitors.len(), memory_mb());
    }
    crate::report::drawing(crate::report::Drawing { cpu: false, on: adapter.get_info().name, why: String::new(), monitors: monitors.len(), cpu_rate: None });
    *status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running(adapter.get_info().name);

    let start = Instant::now();
    let mut fps = options.fps;
    // frames a whole number of the main screen's refreshes apart (motion.rs)
    let hz = main_hz;
    let rate = |fps: u32, scene: &Scene| crate::motion::whole_refreshes(fps.clamp(1, scene.fps), hz);
    let mut step = rate(fps, scene);
    let mut apps = Apps::default();
    let mut paused = vec![false; monitors.len()];
    let mut hidden_at = vec![0.0f64; monitors.len()];
    // a screen that sleeps (looked at about once a second)
    let mut asleep = vec![false; monitors.len()];
    let mut looked = Instant::now() - Duration::from_secs(2);
    // cover mode: watching for the input that ends it
    let mut input = options.cover.map(Input::new);
    let mut cursor: Option<(usize, f32, f32)> = None;
    let mut ctrl = false;
    // the waiting app the cursor is on, and since when
    let mut resting: Option<(String, Instant)> = None;
    let (mut next, mut report, mut frames, mut busy) = (Instant::now(), Instant::now(), 0u32, Duration::ZERO);
    // The scenes' own clock. macOS hands out no drawable while it slides
    // between Spaces (a few hundred ms), so a frame can stall; on real time
    // the scene then leapt ahead. This clock moves on at most 0.1 s a frame,
    // so the picture carries on from where it stopped. Reactions keep real time.
    let (mut clock, mut clock_at) = (0.0f64, 0.0f64);
    // AFTERGLOW_SLOW=1: print frames that stall (to stderr), for looking into lag
    let slow = std::env::var_os("AFTERGLOW_SLOW").is_some();
    'run: loop {
        // what the app has to say
        loop {
            match rx.try_recv() {
                Ok(Msg::Reaction(r)) => apps.on(r, start.elapsed().as_secs_f64()),
                Ok(Msg::Cursor(c, held, icon)) => (cursor, ctrl, overlay.on_icon) = (c, held, icon),
                Ok(Msg::Event(name, value)) => overlay.event(&name, &value, start.elapsed().as_secs_f64()),
                Ok(Msg::Paused(p)) => {
                    let now = start.elapsed().as_secs_f64();
                    for i in 0..monitors.len() {
                        let hide = p.get(i).copied().unwrap_or(false);
                        if hide && !paused[i] {
                            hidden_at[i] = now;
                        } else if !hide && paused[i] && now - hidden_at[i] >= 2.0 {
                            // the desktop is showing again: you're likely looking (echo)
                            apps.back(now);
                        }
                        paused[i] = hide;
                    }
                }
                Ok(Msg::Fps(f)) => {
                    fps = f;
                    step = rate(fps, scene);
                }
                Ok(Msg::Scene(name, new_opts)) => {
                    if let Some(s) = scenes::by_name(&name) {
                        scene = s;
                        opts = new_opts;
                        step = rate(fps, scene);
                        overlay.set_wall(scene.name, &tint_of(&opts));
                        for m in &mut monitors {
                            m.painter = (scene.make)(&Gpu { device: &device, queue: &queue }, m.target, &opts);
                            m.picture = None;
                        }
                    }
                }
                Ok(Msg::Quit) | Err(TryRecvError::Disconnected) => break 'run,
                Err(TryRecvError::Empty) => break,
            }
        }
        if looked.elapsed() >= Duration::from_secs(1) {
            looked = Instant::now();
            for (i, m) in monitors.iter().enumerate() {
                asleep[i] = m.display != 0 && unsafe { CGDisplayIsAsleep(m.display) } != 0;
            }
        }

        if input.as_mut().is_some_and(|i| i.woke()) {
            stay(&rx);
            return Err(cover::WOKEN.into());
        }
        let began = Instant::now();
        let now = start.elapsed().as_secs_f64();
        if now > 3.0 && forced("panic") {
            panic!("a wallpaper panicked while drawing (AFTERGLOW_FAIL=panic)");
        }
        if lost.load(Ordering::Relaxed) || (now > 3.0 && forced("lost")) {
            return Err(format!("the graphics device was lost{}", if forced("lost") { " (AFTERGLOW_FAIL)" } else { "" }));
        }
        clock += (now - clock_at).min(0.1);
        clock_at = now;
        let t = crate::motion::scene_time(clock);
        apps.quiet = crate::motion::reduced();
        apps.tidy(now);
        let mut over = None;
        let gpu = Gpu { device: &device, queue: &queue };
        let corners = overlay.active();
        if corners {
            overlay.tick(now);
        }
        let shift = overlay.shift();
        for (i, m) in monitors.iter_mut().enumerate() {
            if asleep[i] {
                continue; // nobody can see it, and the drawable might never come
            }
            let here = if options.cover.is_some() {
                None
            } else if options.behind_icons {
                cursor.filter(|c| c.0 == i).map(|c| (c.1, c.2))
            } else {
                cursor_in(&m.frame)
            };
            let view = View { w: m.target.px_w as f32 / m.target.dpr, h: m.target.px_h as f32 / m.target.dpr, d: m.target.dpr };
            // the corners move along even over a paused wallpaper
            let changed = corners && overlay.frame(Some(&gpu), i, view, here, ctrl, paused[i], now);
            // a picture of the wallpaper is kept while it stands still under the corners, or is shifted
            let keep = corners && (paused[i] || overlay.oled());
            if !keep {
                m.picture = None;
            }
            let fresh = keep && m.picture.is_none();
            if paused[i] && !changed && !fresh {
                continue; // a paused monitor keeps its last picture and costs nothing
            }
            if fresh {
                m.picture = Some(overlay.canvas(&gpu, m.target.format, m.target.px_w, m.target.px_h));
            }
            // the wallpaper hears the cursor where its own picture is (OLED care may have moved it)
            let look = Look { t, now, apps: &apps, cursor: here.map(|(x, y)| (x - shift.0 as f32, y - shift.1 as f32)) };
            let waited = Instant::now();
            let got = m.surface.get_current_texture();
            if slow && waited.elapsed() > Duration::from_millis(20) {
                eprintln!("slow: {:.0} ms waiting for monitor {i}'s drawable at {now:.2} s", waited.elapsed().as_secs_f64() * 1000.0);
            }
            match got {
                wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    let screen = frame.texture.create_view(&Default::default());
                    // a paused wallpaper is drawn once more, into its picture, and then left alone
                    if !paused[i] || fresh {
                        if let Some(source) = m.painter.paint(&gpu, m.picture.as_ref().map_or(&screen, |p| &p.0), &look) {
                            over = Some(source);
                        }
                    }
                    if corners {
                        overlay.set_hue(i, m.painter.hue());
                        overlay.paint(&gpu, &screen, i, view, m.picture.as_ref().map(|p| &p.1));
                    }
                    queue.present(frame);
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => m.surface.configure(&device, &m.config),
                _ => {} // not showing (a fullscreen app on its Space, the screen locked): skip the frame
            }
        }
        // the cursor resting on a waiting app marks it seen
        match (over, &resting) {
            (Some(source), Some((old, since))) if source == *old => {
                if since.elapsed() >= REST {
                    on_seen(&source);
                    resting = None;
                }
            }
            (Some(source), _) => resting = Some((source, Instant::now())),
            (None, _) => resting = None,
        }

        if slow && began.elapsed() > Duration::from_millis(40) {
            eprintln!("slow: frame took {:.0} ms at {now:.2} s", began.elapsed().as_secs_f64() * 1000.0);
        }
        busy += began.elapsed();
        frames += 1;
        if options.stats && report.elapsed() >= Duration::from_secs(5) {
            let (footprint, in_ram) = memory_mb();
            println!("{:.1} s: {:.2} ms a frame, {footprint:.0} MB footprint, {in_ram:.0} MB in RAM", start.elapsed().as_secs_f32(), busy.as_secs_f64() * 1000.0 / frames as f64);
            (report, frames, busy) = (Instant::now(), 0, Duration::ZERO);
        }
        next += crate::motion::frame_step(step);
        let after = Instant::now();
        if next > after {
            std::thread::sleep(next - after);
        } else {
            next = after;
        }
    }
    // the surfaces go here, on this thread; Walls closes the windows on the main thread
    drop(monitors);
    Ok(())
}

/// Cover mode's input: the windows let every event through (a Mac app can't
/// take keys without being the active app), so the walls' thread looks each
/// frame at when the last key, click or scroll happened anywhere, and where
/// the mouse is. (The key that ends it still reaches the app in front.)
struct Input {
    opened: Instant,
    from: Option<CGPoint>,
    move_wakes: bool,
}

impl Input {
    fn new(c: Cover) -> Input {
        Input { opened: Instant::now(), from: None, move_wakes: c.move_wakes }
    }

    fn woke(&mut self) -> bool {
        let secs = self.opened.elapsed().as_secs_f64();
        if !cover::counts(secs) {
            return false;
        }
        // keyDown, flagsChanged, left / right / other mouse down, scroll
        const KINDS: [u32; 6] = [10, 12, 1, 3, 25, 22];
        if KINDS.iter().any(|&k| unsafe { CGEventSourceSecondsSinceLastEventType(1, k) } < secs - cover::GRACE) {
            return true;
        }
        if !self.move_wakes {
            return false;
        }
        let p: CGPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
        let from = *self.from.get_or_insert(p);
        cover::moved_far((from.x, from.y), (p.x, p.y))
    }
}

/// The screensaver hides the cursor (it asks to be the active app first:
/// macOS only hides it for the app in front). Main thread.
fn hide_cursor(hide: bool) {
    unsafe {
        if hide {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
            let _: () = msg_send![class!(NSCursor), hide];
        } else {
            let _: () = msg_send![class!(NSCursor), unhide];
        }
    }
}

/// The cursor inside an ordinary window (its frame, AppKit points), points
/// from its top-left. (The test program's windows; they aren't moved while
/// it runs, so the frame they were made with is used.)
fn cursor_in(frame: &CGRect) -> Option<(f32, f32)> {
    // y up from the bottom of the main screen, like the frame
    let p: CGPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    point_in(frame, p)
}

/// Every screen, in the units of Tauri's monitor list (for the test program;
/// the app has its own list). Waits for the main thread.
pub fn monitors() -> Vec<Rect> {
    on_main(|| unsafe { screens_here() }).unwrap_or_default()
}

/// monitors' body; main thread only
unsafe fn screens_here() -> Vec<Rect> {
    let mut out = Vec::new();
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return out;
        }
        let n: usize = msg_send![&*screens, count];
        let primary_h = primary_height();
        for i in 0..n {
            let screen: *mut AnyObject = msg_send![&*screens, objectAtIndex: i];
            let frame: CGRect = msg_send![&*screen, frame];
            let scale: f64 = msg_send![&*screen, backingScaleFactor];
            out.push(tauri_rect(&frame, primary_h, scale));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fake screens: a 2x MacBook (1512 x 982 points) as the main screen, a 1x
    // screen to its right with the tops lined up, and a 2x screen above it.
    // AppKit's frames: points, y up from the bottom of the main screen.
    const MAIN_H: f64 = 982.0;
    fn frame(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } }
    }
    fn macbook() -> CGRect {
        frame(0.0, 0.0, 1512.0, 982.0)
    }
    fn right_1x() -> CGRect {
        frame(1512.0, 982.0 - 1440.0, 2560.0, 1440.0)
    }
    fn above_2x() -> CGRect {
        frame(0.0, 982.0, 2560.0, 1440.0)
    }

    #[test]
    fn screens_in_tauris_units() {
        // points times each screen's own scale, top-left origin, y down
        assert_eq!(tauri_rect(&macbook(), MAIN_H, 2.0), Rect { x: 0, y: 0, w: 3024, h: 1964, scale: 2.0 });
        assert_eq!(tauri_rect(&right_1x(), MAIN_H, 1.0), Rect { x: 1512, y: 0, w: 2560, h: 1440, scale: 1.0 });
        assert_eq!(tauri_rect(&above_2x(), MAIN_H, 2.0), Rect { x: 0, y: -2880, w: 5120, h: 2880, scale: 2.0 });
    }

    /// The screensaver's last picture stays until the app closes it, and goes
    /// by itself when nobody does: never a Mac behind a picture that won't go
    #[test]
    fn the_last_picture_stays_for_the_lock_but_never_for_good() {
        let took = |stays: bool, quit: bool| {
            let (tx, rx) = mpsc::channel();
            stay_when_woken(stays);
            if quit {
                let _ = tx.send(Msg::Quit);
            }
            let began = Instant::now();
            stay(&rx);
            drop(tx);
            began.elapsed().as_secs_f64()
        };
        assert!(took(false, false) < 0.5, "no lock: gone at once");
        assert!(took(true, true) < 0.5, "closed by the app: gone at once");
        let alone = took(true, false);
        assert!((cover::STAY..cover::STAY + 1.0).contains(&alone), "nobody closes it: {alone} s");
    }

    #[test]
    fn each_window_covers_its_own_screen_whatever_the_scales() {
        for (f, scale) in [(macbook(), 2.0), (right_1x(), 1.0), (above_2x(), 2.0)] {
            let m = tauri_rect(&f, MAIN_H, scale);
            assert_eq!(window_frame(&m, MAIN_H, true, 0), f, "{m:?}");
        }
        // no scale given: taken as 1
        let m = Rect { x: 1512, y: 0, w: 2560, h: 1440, scale: 0.0 };
        assert_eq!(window_frame(&m, MAIN_H, true, 0), right_1x());
    }

    #[test]
    fn ordinary_windows_step_down_from_the_top_left() {
        let m = Rect { x: 0, y: 0, w: 1600, h: 900, scale: 1.0 };
        assert_eq!(window_frame(&m, MAIN_H, false, 0), frame(60.0, MAIN_H - 60.0 - 900.0, 1600.0, 900.0));
        assert_eq!(window_frame(&m, MAIN_H, false, 1), frame(100.0, MAIN_H - 100.0 - 900.0, 1600.0, 900.0));
    }

    #[test]
    fn drawn_at_each_screens_real_pixels() {
        // behind the icons: the monitor list is already in real pixels
        assert_eq!(drawing_size(&tauri_rect(&macbook(), MAIN_H, 2.0), 2.0, true), (3024, 1964, 2.0));
        assert_eq!(drawing_size(&tauri_rect(&right_1x(), MAIN_H, 1.0), 1.0, true), (2560, 1440, 1.0));
        // the test program's 1600 x 900 point window: on a 2x screen twice the pixels, on 1x the same
        let m = Rect { x: 0, y: 0, w: 1600, h: 900, scale: 1.0 };
        assert_eq!(drawing_size(&m, 2.0, false), (3200, 1800, 2.0));
        assert_eq!(drawing_size(&m, 1.0, false), (1600, 900, 1.0));
        // never empty, never a scale of 0
        let empty = Rect { x: 0, y: 0, w: 0, h: 0, scale: 0.0 };
        assert_eq!(drawing_size(&empty, 0.0, true), (1, 1, 0.5));
    }

    #[test]
    fn the_cursor_on_a_second_screen_with_another_scale() {
        // 100 points in from the 1x screen's left and 50 down from its top
        let p = CGPoint { x: 1512.0 + 100.0, y: 982.0 - 50.0 };
        assert_eq!(point_in(&right_1x(), p), Some((100.0, 50.0)));
        assert_eq!(point_in(&macbook(), p), None);
        // the MacBook's bottom-right corner, and just past its right edge
        assert_eq!(point_in(&macbook(), CGPoint { x: 1511.0, y: 1.0 }), Some((1511.0, 981.0)));
        assert_eq!(point_in(&macbook(), CGPoint { x: 1512.0, y: 1.0 }), None);
        assert_eq!(point_in(&right_1x(), CGPoint { x: 1512.0, y: 1.0 }), Some((0.0, 981.0)));
        // the screen above
        assert_eq!(point_in(&above_2x(), CGPoint { x: 10.0, y: 982.0 + 1440.0 - 20.0 }), Some((10.0, 20.0)));
    }

    #[test]
    fn cpu_time_counts() {
        let before = cpu_seconds();
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed().as_millis() < 60 {
            x = x.wrapping_mul(31).wrapping_add(7);
        }
        std::hint::black_box(x);
        assert!(before >= 0.0 && cpu_seconds() > before);
    }

    /// This Mac's values: `cargo test --lib live_mac_walls -- --ignored --nocapture`
    /// (The windows themselves need the main thread's event loop: try them
    /// with the test program, `cargo run --release -- --wallpaper --demo`.)
    #[test]
    #[ignore]
    fn live_mac_walls() {
        println!("card driving the main screen: {:?}", super::screen_card());
        let instance = super::instance();
        for a in pollster::block_on(instance.enumerate_adapters(wgpu::Backends::METAL)) {
            println!("adapter: {:?}", a.get_info());
        }
        match super::device(&instance, None) {
            Ok((adapter, _, _)) => println!("would draw on: {}", adapter.get_info().name),
            Err(e) => println!("no device: {e}"),
        }
        println!("memory (footprint, in RAM) MB: {:?}", super::memory_mb());
        // NSScreen wants the main thread; read directly for a one-off look
        for r in unsafe { super::screens_here() } {
            println!("screen {r:?}");
        }
    }
}
