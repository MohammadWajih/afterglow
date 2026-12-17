//! The edge strips on macOS (WS6-3): the same as strips.rs on Windows, with
//! the same API, so src-tauri/src/edge.rs drives both alike. lib.rs names
//! this file `strips` on a Mac.
//!
//! Each strip is a borderless, see-through NSWindow above other windows
//! (NSStatusWindowLevel, as the web strips were), on every Space, out of
//! Cmd+Tab, letting every click through. Its picture is drawn on the CPU by
//! `edge::Lights` (premultiplied BGRA, what CoreGraphics takes as it is) and
//! handed to the window's layer as a CGImage: no graphics device and no
//! webview, so a strip costs its picture's memory and nothing else. Without
//! a webview no window needs to be transparent, and so Tauri's
//! `macos-private-api` isn't needed any more.
//!
//! One thread for every strip, which draws; AppKit's part (making, showing,
//! handing over a picture, closing) runs on the main thread. Only making a
//! window waits for it (`Strips::add` waits for the answer, up to 3 s); the
//! rest is left for it to do.

use crate::edge::{Canvas, Lights, Look};
use crate::wall::{CAN_JOIN_ALL_SPACES, CGPoint, CGRect, CGSize, IGNORES_CYCLE, STATIONARY, Window, close_windows, is_main_thread, on_main, on_main_later, primary_height};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Where a strip goes: on the virtual screen in the units of Tauri's monitor
/// list (points times the screen's own scale), and its screen's scale
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
}

/// Called (on the strips' thread) with a light the cursor rested on: seen
pub type OnSeen = Arc<dyn Fn(String) + Send + Sync>;

enum Msg {
    Add(u32, Rect, Sender<Result<(), String>>),
    Remove(u32),
    /// show the window (true), or hide it at once (false; otherwise a strip
    /// told `shown: false` fades out and hides itself)
    Window(u32, bool),
    Look(u32, Look),
    Pop(String),
    Cursor(u32, Option<(f32, f32)>),
    Quit,
}

pub struct Strips {
    tx: Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Strips {
    /// Starts the strips' thread (no windows yet)
    pub fn open(on_seen: OnSeen) -> Result<Strips, String> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("afterglow-edge".into())
            .spawn(move || {
                let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(rx, on_seen)));
                if caught.is_err() {
                    eprintln!("afterglow: the edge strips' thread panicked");
                }
            })
            .map_err(|e| format!("edge strips: {e}"))?;
        Ok(Strips { tx, thread: Some(thread) })
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
    }

    /// Makes a strip's window (hidden until `window(id, true)`)
    pub fn add(&self, id: u32, rect: Rect) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.send(Msg::Add(id, rect, tx));
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_| "the edge strips' thread didn't answer".to_string())?
    }
    pub fn remove(&self, id: u32) {
        self.send(Msg::Remove(id));
    }
    /// Show a strip's window, or hide it at once
    pub fn window(&self, id: u32, show: bool) {
        self.send(Msg::Window(id, show));
    }
    pub fn look(&self, id: u32, look: Look) {
        self.send(Msg::Look(id, look));
    }
    /// Something new: its light swells on every strip
    pub fn pop(&self, source: &str) {
        self.send(Msg::Pop(source.to_string()));
    }
    /// The cursor in CSS px within strip `id` (None: not on it)
    pub fn cursor(&self, id: u32, at: Option<(f32, f32)>) {
        self.send(Msg::Cursor(id, at));
    }
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Strips {
    fn drop(&mut self) {
        self.send(Msg::Quit);
        // not on the main thread: the strips' thread may be waiting for it (making a window)
        if let Some(t) = self.thread.take()
            && !is_main_thread()
        {
            let _ = t.join();
        }
    }
}

/// Does the system ask for less motion? (Accessibility → Display → Reduce motion)
pub fn reduced_motion() -> bool {
    crate::motion::reduced()
}

// ---- CoreGraphics and Core Animation ----

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: *const c_void;
    fn CGColorSpaceCreateWithName(name: *const c_void) -> *mut c_void;
    fn CGColorSpaceRelease(space: *const c_void);
    fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: extern "C" fn(*mut c_void, *const c_void, usize)) -> *mut c_void;
    fn CGDataProviderRelease(provider: *mut c_void);
    fn CGImageCreate(w: usize, h: usize, bits_per_component: usize, bits_per_pixel: usize, bytes_per_row: usize, space: *mut c_void, info: u32, provider: *mut c_void, decode: *const f64, interpolate: bool, intent: i32) -> *mut c_void;
    pub(crate) fn CGImageRelease(image: *mut c_void);
}
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

// premultiplied BGRA in memory: alpha first, 32-bit little-endian
const PREMULTIPLIED_FIRST: u32 = 2; // kCGImageAlphaPremultipliedFirst
const BYTE_ORDER_32_LITTLE: u32 = 2 << 12; // kCGBitmapByteOrder32Little
pub(crate) const NS_STATUS_WINDOW_LEVEL: isize = 25;

/// A CGImage made on the strips' thread, handed to the main thread
pub(crate) struct Image(pub(crate) *mut c_void);
unsafe impl Send for Image {}

/// The picture's bytes, freed by CoreGraphics when the image is done with them
extern "C" fn free_bytes(info: *mut c_void, _data: *const c_void, _size: usize) {
    // the box made in `image`: this is its only owner now
    drop(unsafe { Box::from_raw(info as *mut Vec<u8>) });
}

/// `px` (premultiplied BGRA, w x h) as an sRGB CGImage; None if it can't be made
pub(crate) fn image(px: &[u8], w: usize, h: usize) -> Option<Image> {
    let bytes = Box::new(px.to_vec());
    let (data, size) = (bytes.as_ptr() as *const c_void, bytes.len());
    let info = Box::into_raw(bytes) as *mut c_void;
    unsafe {
        let provider = CGDataProviderCreateWithData(info, data, size, free_bytes);
        if provider.is_null() {
            free_bytes(info, data, size);
            return None;
        }
        let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        let image = CGImageCreate(w, h, 8, 32, w * 4, space, PREMULTIPLIED_FIRST | BYTE_ORDER_32_LITTLE, provider, std::ptr::null(), false, 0);
        CGColorSpaceRelease(space);
        CGDataProviderRelease(provider); // the image holds it now
        (!image.is_null()).then_some(Image(image))
    }
}

// ---- one strip ----

struct Strip {
    window: Window,
    /// the window's view's layer, which shows the picture
    layer: Window,
    rect: Rect,
    px: Vec<u8>,
    lights: Lights,
    visible: bool,
}

/// Make a strip's window, hidden. Main thread.
unsafe fn make_window(rect: Rect) -> Result<(Window, Window), String> {
    unsafe {
        // Tauri's units to AppKit's: points, y up from the bottom of the main screen
        let s = rect.scale.max(0.5) as f64;
        let (x, top, w, h) = (rect.x as f64 / s, rect.y as f64 / s, rect.w as f64 / s, rect.h as f64 / s);
        let frame = CGRect { origin: CGPoint { x, y: primary_height() - top - h }, size: CGSize { width: w, height: h } };
        let alloc: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
        // borderless (0), NSBackingStoreBuffered (2)
        let window: Option<Retained<AnyObject>> = msg_send![alloc, initWithContentRect: frame, styleMask: 0usize, backing: 2usize, defer: false];
        let Some(window) = window else {
            return Err("an edge window couldn't be made".into());
        };
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        // Cmd+H in Settings hides that window, never this one
        let _: () = msg_send![&*window, setCanHide: false];
        let _: () = msg_send![&*window, setLevel: NS_STATUS_WINDOW_LEVEL];
        let _: () = msg_send![&*window, setCollectionBehavior: CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE];
        let _: () = msg_send![&*window, setIgnoresMouseEvents: true];
        let _: () = msg_send![&*window, setHasShadow: false];
        let _: () = msg_send![&*window, setOpaque: false];
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![&*window, setBackgroundColor: clear];
        // NSWindowAnimationBehaviorNone: no fade in or out
        let _: () = msg_send![&*window, setAnimationBehavior: 2isize];
        let view: *mut AnyObject = msg_send![&*window, contentView];
        if view.is_null() {
            return Err("an edge window has no view".into());
        }
        let _: () = msg_send![&*view, setWantsLayer: true];
        let backing: *mut AnyObject = msg_send![&*view, layer];
        if backing.is_null() {
            return Err("an edge window has no layer".into());
        }
        // A layer of our own inside the view's, as wgpu does for the walls:
        // AppKit redraws the view's own layer when the window comes on screen
        // (the view draws nothing), which wiped a picture put there; on the
        // owner's Mac the edge light never showed.
        let layer: *mut AnyObject = msg_send![class!(CALayer), layer];
        let Some(layer) = Retained::retain(layer) else {
            return Err("an edge window's layer couldn't be made".into());
        };
        let bounds: CGRect = msg_send![&*view, bounds];
        let _: () = msg_send![&*layer, setFrame: bounds];
        // kCALayerWidthSizable | kCALayerHeightSizable
        let _: () = msg_send![&*layer, setAutoresizingMask: 18u32];
        let _: () = msg_send![&*backing, addSublayer: &*layer];
        // the picture is in real pixels
        let _: () = msg_send![&*layer, setContentsScale: s];
        Ok((Window(window), Window(layer)))
    }
}

impl Strip {
    fn make(rect: Rect, still: bool) -> Result<Strip, String> {
        let (window, layer) = on_main(move || unsafe { make_window(rect) }).unwrap_or_else(|| Err("an edge window couldn't be made".into()))?;
        let px = vec![0; rect.w as usize * rect.h as usize * 4];
        Ok(Strip { window, layer, rect, px, lights: Lights::new(still), visible: false })
    }

    /// Draws a frame and hands it to the window; returns what was seen
    fn frame(&mut self, now: f64) -> Vec<String> {
        let (w, h, dpr) = (self.rect.w as usize, self.rect.h as usize, self.rect.scale as f64);
        let seen = self.lights.frame(now, &mut Canvas { px: &mut self.px, w, h, dpr });
        if self.lights.dirty().is_some() {
            self.present();
        }
        if self.lights.faded() {
            self.show(false);
        }
        seen
    }

    /// Hands the whole picture to the window's layer
    fn present(&self) {
        let Some(picture) = image(&self.px, self.rect.w as usize, self.rect.h as usize) else { return };
        let layer = Window(self.layer.0.clone());
        on_main_later(move || unsafe {
            // (taken whole: the closure must hold the Send wrappers, not their pointers)
            let (layer, picture) = (layer, picture);
            // straight away, without Core Animation's fade between pictures
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![&*layer.0, setContents: picture.0 as *mut AnyObject];
            let _: () = msg_send![class!(CATransaction), commit];
            CGImageRelease(picture.0); // the layer holds it now
        });
    }

    fn show(&mut self, on: bool) {
        if on == self.visible {
            return;
        }
        self.visible = on;
        let window = Window(self.window.0.clone());
        on_main_later(move || unsafe {
            let window = window;
            if on {
                // in front without making AfterGlow the active app
                let _: () = msg_send![&*window.0, orderFrontRegardless];
            } else {
                let nil: *const AnyObject = std::ptr::null();
                let _: () = msg_send![&*window.0, orderOut: nil];
            }
        });
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        let window = Window(self.window.0.clone());
        let layer = Window(self.layer.0.clone());
        // closed and let go of on the main thread
        on_main_later(move || drop(layer));
        close_windows(vec![window]);
    }
}

fn run(rx: Receiver<Msg>, on_seen: OnSeen) {
    let start = Instant::now();
    let ms = || start.elapsed().as_secs_f64() * 1000.0;
    let still = reduced_motion();
    let mut strips: HashMap<u32, Strip> = HashMap::new();
    let mut wait: Option<Duration> = None;
    loop {
        // the app's messages: wait for one (or the next frame), then take the rest
        let first = match wait {
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
            Some(d) => match rx.recv_timeout(d) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        for msg in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            let now = ms();
            match msg {
                Msg::Add(id, rect, reply) => {
                    let made = Strip::make(rect, still).map(|s| {
                        strips.insert(id, s);
                    });
                    let _ = reply.send(made);
                }
                Msg::Remove(id) => {
                    strips.remove(&id);
                }
                Msg::Window(id, show) => {
                    if let Some(s) = strips.get_mut(&id) {
                        if show {
                            s.lights.running(true, now);
                        } else {
                            // clear it, so it doesn't flash its last frame when shown again
                            s.px.fill(0);
                            s.present();
                        }
                        s.show(show);
                    }
                }
                Msg::Look(id, look) => {
                    if let Some(s) = strips.get_mut(&id) {
                        if look.shown && !s.visible {
                            s.show(true);
                        }
                        s.lights.set(look, now);
                    }
                }
                Msg::Pop(source) => {
                    for s in strips.values_mut() {
                        s.lights.pop(&source, now);
                    }
                }
                Msg::Cursor(id, at) => {
                    if let Some(s) = strips.get_mut(&id) {
                        s.lights.cursor(at.map(|(x, y)| (x as f64, y as f64)), now);
                    }
                }
                Msg::Quit => return,
            }
        }
        // frames that are due
        let now = ms();
        let mut next: Option<f64> = None;
        for s in strips.values_mut() {
            if s.lights.due().is_some_and(|t| t <= now + 1.0) {
                for source in s.frame(now) {
                    on_seen(source);
                }
            }
            if let Some(t) = s.lights.due() {
                next = Some(next.map_or(t, |n: f64| n.min(t)));
            }
        }
        wait = next.map(|t| Duration::from_secs_f64(((t - ms()) / 1000.0).clamp(0.0, 1.0)));
    }
}
