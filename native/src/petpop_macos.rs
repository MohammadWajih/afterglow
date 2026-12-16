//! petpop.rs's window on a Mac: a borderless panel above other windows, on
//! every Space, whose picture is a CGImage as the edge strips' is
//! (strips_macos.rs). It takes clicks without making AfterGlow the active app
//! (a non-activating panel), so the app you work in keeps the keyboard.
//!
//! A thread of its own draws, alive only while the app holds a `PetPop`;
//! AppKit's part runs on the main thread.

use super::*;
use crate::strips::{CGImageRelease, NS_STATUS_WINDOW_LEVEL, image};
use crate::wall::{CAN_JOIN_ALL_SPACES, CGPoint, CGRect, CGSize, IGNORES_CYCLE, STATIONARY, Window, close_windows, is_main_thread, on_main, on_main_later, primary_height};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, sel};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

enum Msg {
    Show(Show),
    /// fading out, or (true) at once
    Hide(bool),
    /// a click this far from the window's left (points)
    Click(f64),
    Quit,
}

pub struct PetPop {
    tx: Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PetPop {
    /// Starts the thread (no window yet)
    pub fn open(on_click: OnClick) -> Result<PetPop, String> {
        let (tx, rx) = mpsc::channel();
        *CLICKS.lock().unwrap() = Some(tx.clone());
        let thread = std::thread::Builder::new()
            .name("afterglow-pet".into())
            .spawn(move || {
                let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(rx, on_click)));
                if caught.is_err() {
                    eprintln!("afterglow: the pet window's thread panicked");
                }
            })
            .map_err(|e| format!("the pet's window: {e}"))?;
        Ok(PetPop { tx, thread: Some(thread) })
    }

    /// The pet comes up (in place of one already there), and leaves by itself after `secs`
    pub fn show(&self, show: Show) {
        let _ = self.tx.send(Msg::Show(show));
    }
    /// It leaves now (fading out)
    pub fn hide(&self) {
        let _ = self.tx.send(Msg::Hide(false));
    }
    /// It is gone at once: an app's full screen came in front, where there is
    /// no Dock to stand on
    pub fn vanish(&self) {
        let _ = self.tx.send(Msg::Hide(true));
    }
}

impl Drop for PetPop {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        // not on the main thread: the pet's may be waiting for it (making the window)
        if let Some(t) = self.thread.take()
            && !is_main_thread()
        {
            let _ = t.join();
        }
    }
}

/// Where the view sends its clicks: the one `PetPop` there is
static CLICKS: Mutex<Option<Sender<Msg>>> = Mutex::new(None);

/// The window's view: a click is ours, also the first one while another app is active
fn view_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    extern "C-unwind" fn mouse_down(_this: *mut AnyObject, _: Sel, event: *mut AnyObject) {
        if event.is_null() {
            return;
        }
        let at: CGPoint = unsafe { msg_send![&*event, locationInWindow] };
        if let Some(tx) = CLICKS.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            let _ = tx.send(Msg::Click(at.x));
        }
    }
    extern "C-unwind" fn first_mouse(_this: *mut AnyObject, _: Sel, _event: *mut AnyObject) -> Bool {
        Bool::YES
    }
    CLASS.get_or_init(|| {
        let mut made = ClassBuilder::new(c"AfterGlowPetView", class!(NSView)).expect("one class of this name");
        unsafe {
            made.add_method(sel!(mouseDown:), mouse_down as extern "C-unwind" fn(_, _, _));
            made.add_method(sel!(acceptsFirstMouse:), first_mouse as extern "C-unwind" fn(_, _, _) -> _);
        }
        made.register()
    })
}

/// Make the window, see-through until its first picture, in front. Main thread.
unsafe fn make_window(at: (i32, i32), size: (usize, usize), scale: f32) -> Result<(Window, Window), String> {
    const NON_ACTIVATING_PANEL: usize = 1 << 7; // NSWindowStyleMaskNonactivatingPanel (borderless: 0)
    let failed = || "the pet's window couldn't be made".to_string();
    unsafe {
        // Tauri's units to AppKit's: points, y up from the bottom of the main screen
        let s = scale.max(0.5) as f64;
        let (w, h) = (size.0 as f64 / s, size.1 as f64 / s);
        let frame = CGRect { origin: CGPoint { x: at.0 as f64 / s, y: primary_height() - at.1 as f64 / s - h }, size: CGSize { width: w, height: h } };
        let alloc: Allocated<AnyObject> = msg_send![class!(NSPanel), alloc];
        let window: Option<Retained<AnyObject>> = msg_send![alloc, initWithContentRect: frame, styleMask: NON_ACTIVATING_PANEL, backing: 2usize, defer: false];
        let window = window.ok_or_else(failed)?;
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        let _: () = msg_send![&*window, setLevel: NS_STATUS_WINDOW_LEVEL];
        let _: () = msg_send![&*window, setCollectionBehavior: CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE];
        let _: () = msg_send![&*window, setHidesOnDeactivate: false]; // (a panel's default is to)
        let _: () = msg_send![&*window, setBecomesKeyOnlyIfNeeded: true];
        let _: () = msg_send![&*window, setHasShadow: false];
        let _: () = msg_send![&*window, setOpaque: false];
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![&*window, setBackgroundColor: clear];
        let _: () = msg_send![&*window, setAnimationBehavior: 2isize]; // NSWindowAnimationBehaviorNone
        let _: () = msg_send![&*window, setAlphaValue: 0.0f64];

        let alloc: Allocated<AnyObject> = msg_send![view_class(), alloc];
        let bounds = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: frame.size };
        let view: Option<Retained<AnyObject>> = msg_send![alloc, initWithFrame: bounds];
        let view = view.ok_or_else(failed)?;
        let _: () = msg_send![&*window, setContentView: &*view];
        let _: () = msg_send![&*view, setWantsLayer: true];
        let backing: *mut AnyObject = msg_send![&*view, layer];
        // (a layer of our own inside the view's: see strips_macos.rs)
        let layer: *mut AnyObject = msg_send![class!(CALayer), layer];
        let (false, Some(layer)) = (backing.is_null(), Retained::retain(layer)) else { return Err(failed()) };
        let _: () = msg_send![&*layer, setFrame: bounds];
        let _: () = msg_send![&*layer, setContentsScale: s];
        let _: () = msg_send![&*backing, addSublayer: &*layer];
        // in front without making AfterGlow the active app
        let _: () = msg_send![&*window, orderFrontRegardless];
        Ok((Window(window), Window(layer)))
    }
}

/// The window and the picture it shows
struct Pop {
    window: Window,
    layer: Window,
    size: (usize, usize),
    show: Show,
    pic: Picture,
    /// what the picture was drawn for, and how much of it was last shown
    made: String,
    handed: f32,
    stay: Stay,
}

impl Pop {
    fn make(ty: &mut Type, show: Show) -> Result<Pop, String> {
        let (made, pic) = picture(ty, &show, 0.0);
        let size = (pic.bitmap.w, pic.bitmap.h);
        let (at, scale) = (place(show.area, &show.corner, &pic), show.area.scale);
        let (window, layer) = on_main(move || unsafe { make_window(at, size, scale) }).unwrap_or_else(|| Err("making the pet's window panicked".into()))?;
        let pop = Pop { window, layer, size, stay: Stay::new(show.secs), show, pic, made, handed: -1.0 };
        pop.fill();
        Ok(pop)
    }

    /// The picture into the window
    fn fill(&self) {
        let (w, h) = self.size;
        let mut px = vec![0; w * h * 4];
        bgra(&self.pic.bitmap, &mut px, w, h);
        let Some(picture) = image(&px, w, h) else { return };
        let layer = Window(self.layer.0.clone());
        on_main_later(move || unsafe {
            let (layer, picture) = (layer, picture);
            // straight away, without Core Animation's fade between pictures
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![&*layer.0, setContents: picture.0 as *mut AnyObject];
            let _: () = msg_send![class!(CATransaction), commit];
            CGImageRelease(picture.0); // the layer holds it now
        });
    }

    /// `alpha` (0..1) of it showing
    fn hand(&mut self, alpha: f32) {
        self.handed = alpha;
        let window = Window(self.window.0.clone());
        on_main_later(move || unsafe {
            let window = window;
            let _: () = msg_send![&*window.0, setAlphaValue: alpha as f64];
        });
    }

    /// Move along; false when it has gone
    fn frame(&mut self, ty: &mut Type, still: bool) -> bool {
        self.stay.look(still);
        let Some(alpha) = self.stay.alpha(still) else { return false };
        let clock = self.stay.clock(still);
        // drawn again only when a pet has moved on to its next frame
        if party(&self.show, clock).key() != self.made {
            let (key, pic) = picture(ty, &self.show, clock);
            self.made = key;
            if (pic.bitmap.w, pic.bitmap.h) == self.size {
                self.pic = pic;
                self.fill();
            }
        }
        if alpha != self.handed {
            self.hand(alpha);
        }
        true
    }
}

impl Drop for Pop {
    fn drop(&mut self) {
        let (window, layer) = (Window(self.window.0.clone()), Window(self.layer.0.clone()));
        // closed and let go of on the main thread
        on_main_later(move || drop(layer));
        close_windows(vec![window]);
    }
}

fn run(rx: Receiver<Msg>, on_click: OnClick) {
    let still = crate::strips::reduced_motion();
    let mut ty = Type::default();
    let mut pop: Option<Pop> = None;
    loop {
        // a frame every 33 ms while it shows (it fades and moves); else until the app says something
        let first = match &pop {
            Some(_) => match rx.recv_timeout(Duration::from_millis(33)) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
        };
        for msg in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            match msg {
                Msg::Show(show) => {
                    pop = None; // (the old window goes first)
                    match Pop::make(&mut ty, show) {
                        Ok(p) => pop = Some(p),
                        Err(e) => eprintln!("afterglow: {e}"),
                    }
                }
                Msg::Hide(true) => pop = None,
                Msg::Hide(false) => {
                    if let Some(p) = pop.as_mut() {
                        p.stay.leave(still);
                    }
                }
                Msg::Click(x) => {
                    if let Some(p) = pop.as_mut().filter(|p| p.stay.leaving.is_none()) {
                        if let Some(id) = job_at(&p.pic.spans, x as f32 * p.show.area.scale.max(0.5) - p.pic.text_at.0) {
                            on_click(id);
                        }
                        p.stay.leave(still);
                    }
                }
                Msg::Quit => return,
            }
        }
        if pop.as_mut().is_some_and(|p| !p.frame(&mut ty, still)) {
            pop = None;
        }
    }
}
