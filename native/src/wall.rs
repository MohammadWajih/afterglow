//! The wallpaper windows on Windows: one borderless window per monitor behind
//! the desktop icons (or ordinary windows, for trying things), all drawn by one
//! thread on one graphics device. The app talks to that thread through a
//! channel (`Walls::send`), and is asked things through `Calls` (the cursor
//! rested on a waiting app; what a hover corner would do, and doing it).
//!
//! What sits in a monitor's corners (clock, hover corners, now-playing card,
//! OLED care: `overlay`) is laid over each frame. With none of it switched on
//! a wallpaper is drawn straight to the screen. Otherwise a monitor that is
//! paused, or shifted by OLED care, keeps the wallpaper as a picture of its
//! own, so the corners can change over a wallpaper that stands still.
//!
//! A thread of its own, because a window's messages must be read on the thread
//! that made it, and drawing must not wait for the app's main thread.
//!
//! Never a crash and never a black desktop: whatever stops the walls (no
//! graphics card, a window that can't be made, the device lost, a panic in a
//! wallpaper) ends the thread with a reason in its `Status`, and the app
//! decides what to draw instead (src-tauri/src/nativewall.rs `watch`).
//! `AFTERGLOW_FAIL` forces each of those for testing (`forced`).

use crate::apps::{Apps, Reaction, Rest};
use crate::cover::{self, Cover};
use crate::cpu::Frame;
use crate::gpu::Gpu;
use crate::overlay::{Overlay, View, quads::Tex};
pub use crate::overlay::Calls;
use crate::scenes::{self, Look, Opts, Painter, Scene, Target};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, DIB_RGB_COLORS, FillRect, GetDC, GetStockObject, HBRUSH, HDC, ReleaseDC, ScreenToClient, SetDIBitsToDevice};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// A monitor: where it is on the virtual screen and its size, physical px
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// its display scale (1.0 = 100%): characters keep their size in CSS px
    pub scale: f32,
}

pub enum Msg {
    Reaction(Reaction),
    /// the cursor over the bare desktop: which monitor, CSS px (physical / scale) from its top-left; None = not over it.
    /// And whether Ctrl is held (for corners that need it).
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
    /// monitor, the cursor hidden, ended by input (`behind_icons` is then ignored)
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
    /// drawing; the graphics card's name, or "CPU: " and why the CPU draws
    Running(String),
    /// the thread has ended: why ("" = told to quit), and whether it had been drawing
    Ended { reason: String, ran: bool },
}

/// Which renderer draws the walls
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// the graphics card, or the CPU when there is no usable one
    Auto,
    Gpu,
    Cpu,
}

impl Renderer {
    /// From a wallpaper's options: render=cpu or render=gpu (Settings → Rendering); anything else is Auto
    pub fn from_opts(opts: &Opts) -> Renderer {
        match opts.get("render").map(|s| s.as_str()) {
            Some("cpu") => Renderer::Cpu,
            Some("gpu") => Renderer::Gpu,
            _ => Renderer::Auto,
        }
    }
}

/// What draws the walls, once they draw (`Walls::drawing`), for Settings to show
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// Gpu or Cpu (never Auto)
    pub renderer: Renderer,
    /// the graphics card's name, or "CPU"
    pub on: String,
    /// why the CPU draws ("Rendering is set to CPU", or why the graphics card couldn't); "" on the graphics card
    pub why: String,
    /// on the CPU: the wallpaper's frame rate there, and whether it is slowed
    /// down (DEC-2: a heavy wallpaper draws slower or with less detail), for
    /// Settings to say so on its card; None on the graphics card
    pub cpu_rate: Option<scenes::CpuRate>,
}

/// When the graphics device was lost lately (driver update or crash, card
/// removed). Each loss ends the walls and the app makes them, and so the
/// device, again; once it has been lost twice in a minute the next walls draw
/// on the CPU instead, if the wallpaper can be (WS2-5). Settings and the log
/// say why (`Drawing::why`).
static LOSSES: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
const LOST_TWICE: &str = "the graphics device was lost twice in a minute";

fn device_lost() {
    LOSSES.lock().unwrap_or_else(|p| p.into_inner()).push(Instant::now());
}

/// Lost twice within the last minute?
fn lost_lately() -> bool {
    let mut losses = LOSSES.lock().unwrap_or_else(|p| p.into_inner());
    losses.retain(|t| t.elapsed() < Duration::from_secs(60));
    losses.len() >= 2
}

/// Can this wallpaper, with these options, be drawn on the CPU? (The app asks
/// before choosing native walls when Rendering is set to CPU.)
pub fn cpu_can_draw(scene: &str, opts: &Opts) -> bool {
    scenes::by_name(scene).is_some_and(|s| s.make_cpu(Target { format: CPU_FORMAT, px_w: 64, px_h: 64, dpr: 1.0 }, opts).is_some())
}

/// The format a CPU painter is told it draws in (it only matters to the
/// graphics card; the CPU's frames are always 0x00RRGGBB, see cpu::Frame)
const CPU_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Why the walls ended when Explorer restarted: its desktop windows, and
/// ours inside them, are gone. The app draws them again once the new
/// desktop is there (`desktop_ready`), without counting it as a failure.
pub const DESKTOP_RESTARTED: &str = "the desktop restarted (Explorer)";

/// Is there a desktop to draw behind (Progman and its wallpaper layer)? Asking
/// makes Explorer create the layer if it hasn't yet.
pub fn desktop_ready() -> bool {
    wallpaper_layer().is_some()
}

/// The main screen's refresh rate in Hz (0 when Windows doesn't say)
fn refresh_hz() -> f64 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: a null device name means the main screen; mode is sized as Windows expects
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) };
    if ok.as_bool() && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency as f64 } else { 0.0 }
}

/// AFTERGLOW_FAIL=<what>[,<what>…] makes one step fail on purpose, to test what
/// the app does then. What can fail:
///   adapter        no graphics adapter at all
///   software-only  only Windows' software adapter (a PC without a graphics card)
///   device         the graphics device can't be made
///   explorer       after 3 s, as if Explorer had restarted (the windows gone)
///   layer          the desktop's wallpaper layer (WorkerW) isn't there
///   window         a wallpaper window can't be made
///   surface        a window can't be drawn into
///   hooks          the screensaver's keyboard and mouse hooks hear nothing
///   hang           drawing hangs 3 s in, for two minutes
///   panic-start    a wallpaper panics while it's being made
///   panic          a wallpaper panics 3 s into drawing
///   lost           the graphics device is lost 3 s into drawing (twice in a
///                  minute: the CPU draws, if the wallpaper has a CPU version)
pub fn forced(what: &str) -> bool {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| std::env::var("AFTERGLOW_FAIL").unwrap_or_default().split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect())
        .iter()
        .any(|w| w == what)
}

pub struct Walls {
    tx: Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
    status: Arc<Mutex<Status>>,
    drawing: Arc<Mutex<Option<Drawing>>>,
}

impl Walls {
    /// Start the walls' thread: it makes the windows and starts drawing.
    /// `calls`: what the walls ask of the app. Returns at once; how it went
    /// shows in `status` (or wait for it with `wait_ready`). Err only when
    /// there is no such wallpaper or no thread could be started.
    pub fn open(options: Options, calls: Calls) -> Result<Walls, String> {
        let scene = scenes::by_name(&options.scene).ok_or_else(|| format!("no native wallpaper called {}", options.scene))?;
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::Starting));
        let shared = status.clone();
        let drawing = Arc::new(Mutex::new(None));
        let said = drawing.clone();
        let thread = std::thread::Builder::new()
            .name("afterglow walls".into())
            .spawn(move || {
                // A panic anywhere in here (a wallpaper's bug) ends only this
                // thread, with its message as the reason: the app carries on.
                // The thread's windows go with it (Windows destroys a thread's
                // windows when it ends).
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(options, scene, rx, calls, &shared, &said)));
                crate::report::ended();
                let reason = match result {
                    Ok(Ok(())) => String::new(),
                    Ok(Err(e)) => e,
                    Err(payload) => format!("panic: {}", panic_text(&payload)),
                };
                let mut st = shared.lock().unwrap_or_else(|p| p.into_inner());
                let ran = matches!(*st, Status::Running(_));
                *st = Status::Ended { reason, ran };
            })
            .map_err(|e| format!("starting the walls' thread: {e}"))?;
        Ok(Walls { tx, thread: Some(thread), status, drawing })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// What draws the walls (once they draw): the graphics card or the CPU, and why the CPU
    pub fn drawing(&self) -> Option<Drawing> {
        self.drawing.lock().unwrap_or_else(|p| p.into_inner()).clone()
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

    /// Close the windows and wait for the thread to end; how it ended
    pub fn close(mut self) -> Status {
        self.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.status()
    }

    /// Still drawing? (false once an ordinary window was closed)
    pub fn is_open(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Wait until the windows are closed (an ordinary window's close button)
    pub fn wait(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A panic's message, as far as it can be read
fn panic_text(payload: &Box<dyn std::any::Any + Send>) -> String {
    payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "(no message)".into())
}

/// One monitor's window and what draws into it
struct Monitor {
    hwnd: HWND,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    target: Target,
    painter: Box<dyn Painter>,
    /// the wallpaper as a picture (while paused with corners on, or with OLED care): what to draw it into, and to lay it into a frame
    picture: Option<(wgpu::TextureView, Tex)>,
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_PAINT {
            // (DefWindowProcW below marks it painted; the walls' loop shows the frame again)
            REPAINT.with(|r| {
                if let Some(list) = r.borrow_mut().as_mut() {
                    list.push(hwnd);
                }
            });
        }
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        // the screensaver's windows are black until their first frame
        if msg == WM_ERASEBKGND && covering() && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            let mut all = Default::default();
            let _ = GetClientRect(hwnd, &mut all);
            FillRect(HDC(wp.0 as *mut _), &all, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            return LRESULT(1);
        }
        // the screensaver hides the cursor over its windows
        if msg == WM_SETCURSOR && covering() {
            SetCursor(None);
            return LRESULT(1);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

// ---- cover mode's input (cover.rs) ----

/// How many screensavers are up: none, one, or for a moment two (a new set of
/// windows goes up for other monitors before the old one comes down; input
/// then counts for both). While one is, its windows hide the cursor and the
/// hooks watch input.
static COVERS: AtomicUsize = AtomicUsize::new(0);

fn covering() -> bool {
    COVERS.load(Ordering::Relaxed) > 0
}
/// Input has ended it
static WOKEN: AtomicBool = AtomicBool::new(false);
/// The windows stay up a moment after that (`stay_when_woken`), and since when
static STAYS: AtomicBool = AtomicBool::new(false);
static WOKEN_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// A mouse move far enough ends it too
static MOVE_WAKES: AtomicBool = AtomicBool::new(true);
/// When it opened, and where the mouse was once the grace was over
static OPENED: Mutex<Option<(Instant, Option<(i32, i32)>)>> = Mutex::new(None);

fn since_opened() -> f64 {
    OPENED.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map_or(0.0, |o| o.0.elapsed().as_secs_f64())
}

/// Has input ended the screensaver? True at once, also while its drawing hangs
/// (AfterGlow.scr asks this instead of waiting for the windows to go)
pub fn woken() -> bool {
    WOKEN.load(Ordering::Relaxed)
}

/// The PC is to lock when input ends the screensaver: its windows then stay up
/// until the app closes them, once it has locked (cover::STAY at most)
pub fn stay_when_woken(stays: bool) {
    STAYS.store(stays, Ordering::Relaxed);
}

/// Input has ended the screensaver, and its windows are to go now
fn windows_go() -> bool {
    let since = woken().then(|| WOKEN_AT.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(Instant::now).elapsed().as_secs_f64());
    cover::goes(since, STAYS.load(Ordering::Relaxed))
}

/// What the app does when input has ended the screensaver but its windows are
/// still up `cover::STUCK` seconds later (the drawing hangs): whatever it
/// takes to give the screen back
static ON_STUCK: Mutex<Option<fn()>> = Mutex::new(None);

pub fn on_stuck(f: fn()) {
    *ON_STUCK.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
}

/// Low-level keyboard and mouse hooks while the screensaver is up: a key or
/// a click (or a far enough move) ends it, and keys and clicks don't reach
/// the app underneath (the way Windows' own screensavers take them).
///
/// They have a thread of their own, which does nothing else: Windows waits for
/// the hooks on every key and move, for the whole PC, and silently drops a
/// hook that keeps it waiting (a slow frame, the graphics device being made).
/// That thread also looks at `cover::Tries`, for when the hooks hear nothing.
struct Input {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The input thread's work, until told to stop
fn watch_input(stop: &AtomicBool, move_wakes: bool) {
    let mut hooks = Vec::new();
    unsafe {
        let module = GetModuleHandleW(None).ok().map(Into::into);
        // AFTERGLOW_FAIL=hooks: as if Windows had dropped them
        if !forced("hooks") {
            hooks.extend(SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), module, 0).ok());
            hooks.extend(SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0).ok());
        }
        let mut tries = cover::Tries::default();
        let mut woken: Option<Instant> = None;
        let mut msg = MSG::default();
        while !stop.load(Ordering::Relaxed) {
            // the hooks are called while this waits and looks
            MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            let mut at = POINT::default();
            if GetLastInputInfo(&mut last).as_bool() && GetCursorPos(&mut at).is_ok() && tries.look(last.dwTime, (at.x, at.y), since_opened(), move_wakes) {
                WOKEN.store(true, Ordering::Relaxed);
            }
            if WOKEN.load(Ordering::Relaxed) {
                let since = *woken.get_or_insert_with(Instant::now);
                if since.elapsed().as_secs_f64() > cover::STUCK {
                    woken = Some(Instant::now());
                    let f = *ON_STUCK.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(f) = f {
                        f();
                    }
                }
            }
        }
        for h in hooks {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

impl Input {
    fn watch(c: Cover) -> Input {
        MOVE_WAKES.store(c.move_wakes, Ordering::Relaxed);
        // a second set carries on with the first one's time and input
        if !covering() {
            WOKEN.store(false, Ordering::Relaxed);
            *WOKEN_AT.lock().unwrap_or_else(|p| p.into_inner()) = None;
            *OPENED.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), None));
        }
        COVERS.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let told = stop.clone();
        let thread = std::thread::Builder::new().name("afterglow screensaver input".into()).spawn(move || watch_input(&told, c.move_wakes)).ok();
        Input { stop, thread }
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let last = COVERS.fetch_sub(1, Ordering::Relaxed) == 1;
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if last {
            *OPENED.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && covering() && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            if cover::counts(since_opened()) {
                WOKEN.store(true, Ordering::Relaxed);
            }
            return LRESULT(1); // kept from the app underneath (its key-up goes through)
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && covering() {
            let counts = cover::counts(since_opened());
            match wp.0 as u32 {
                WM_MOUSEMOVE => {
                    if counts && MOVE_WAKES.load(Ordering::Relaxed) {
                        let pt = (*(lp.0 as *const MSLLHOOKSTRUCT)).pt;
                        let mut opened = OPENED.lock().unwrap_or_else(|p| p.into_inner());
                        if let Some((_, from)) = opened.as_mut() {
                            let from = *from.get_or_insert((pt.x, pt.y));
                            if cover::moved_far((from.0 as f64, from.1 as f64), (pt.x as f64, pt.y as f64)) {
                                WOKEN.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    if counts {
                        WOKEN.store(true, Ordering::Relaxed);
                    }
                    return LRESULT(1);
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => return LRESULT(1),
                _ => {}
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Every 2 s the screensaver's windows go back on top (a notification or
/// another topmost window may have come over them)
fn keep_on_top(hwnds: impl Iterator<Item = HWND>, now: f64) {
    thread_local! { static LAST: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) }; }
    if now - LAST.with(|l| l.get()) < 2.0 {
        return;
    }
    LAST.with(|l| l.set(now));
    for hwnd in hwnds {
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// The WorkerW behind the desktop icons (src-tauri/src/platform/windows.rs)
fn wallpaper_layer() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        let mut result = 0usize;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut result));
        let mut found = HWND::default();
        let _ = EnumWindows(Some(find_worker), LPARAM(&mut found as *mut HWND as isize));
        if !found.is_invalid() {
            return Some(found);
        }
        FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null()).ok()
    }
}
unsafe extern "system" fn find_worker(top: HWND, out: LPARAM) -> BOOL {
    unsafe {
        if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
            if let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), PCWSTR::null()) {
                *(out.0 as *mut HWND) = worker;
            }
        }
    }
    true.into()
}

/// This process's private memory and its memory in RAM right now, MB
pub fn memory_mb() -> (f64, f64) {
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size);
        (c.PrivateUsage as f64 / 1048576.0, c.WorkingSetSize as f64 / 1048576.0)
    }
}

pub fn instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    // Direct3D 12; WGPU_BACKEND=vulkan|dx12|gl to try another
    desc.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
    wgpu::Instance::new(desc)
}

/// The graphics card that drives the main screen. Drawing on another card
/// means every frame is copied across to it (measured: twice the graphics
/// memory and three times the load), so this one is used whatever its power.
/// Windows lists that card first; wgpu's cards are matched to it by their ids.
fn screen_adapter(instance: &wgpu::Instance) -> Option<wgpu::Adapter> {
    let (vendor, device) = unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let desc = factory.EnumAdapters1(0).ok()?.GetDesc1().ok()?;
        (desc.VendorId, desc.DeviceId)
    };
    pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12)).into_iter().find(|a| {
        let info = a.get_info();
        info.vendor == vendor && info.device == device
    })
}

/// A graphics device for drawing wallpapers, able to draw to `surface` if one is given.
///
/// Only a real graphics card counts: Windows' software adapter (WARP) is
/// refused, because drawing a wallpaper on it takes 5 to 13 cores at 1080p
/// (measured); a PC without a card gets the CPU renderer instead.
/// AFTERGLOW_GPU=software picks it anyway, for measuring.
pub fn device(instance: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    const SOFTWARE_ONLY: &str = "no graphics card: only Windows' software adapter";
    let software = std::env::var("AFTERGLOW_GPU").is_ok_and(|v| v == "software");
    let soft = || pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12)).into_iter().find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu);
    if forced("software-only") {
        return Err(format!("{SOFTWARE_ONLY} (AFTERGLOW_FAIL)"));
    }
    let adapter = if forced("adapter") {
        None
    } else if software {
        soft()
    } else {
        screen_adapter(instance).or_else(|| {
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
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu && !software {
        return Err(SOFTWARE_ONLY.into());
    }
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

/// The walls' thread: make the windows, then draw until told to quit. Err:
/// why it can't draw (setup) or stopped drawing (the device lost).
fn run(options: Options, mut scene: &'static Scene, rx: Receiver<Msg>, calls: Calls, status: &Mutex<Status>, drawing: &Mutex<Option<Drawing>>) -> Result<(), String> {
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| format!("module handle: {e}"))?;
        let class = w!("AfterGlowWall");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinstance.into(), lpszClassName: class, ..Default::default() });
        let layer = if options.behind_icons && options.cover.is_none() {
            let found = if forced("layer") { None } else { wallpaper_layer() };
            Some(found.ok_or("the desktop's wallpaper layer (WorkerW) wasn't found")?)
        } else {
            None
        };
        // the layer's own coordinates start at the virtual screen's top-left
        let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));

        // cover mode: input is watched (and keys and clicks kept from the apps
        // underneath) from before the windows show until the walls end
        let _input = options.cover.map(Input::watch);

        // windows made so far: destroyed again if a later step fails
        let mut hwnds: Vec<HWND> = Vec::new();
        let destroy = |hwnds: &[HWND]| {
            for &hwnd in hwnds {
                let _ = DestroyWindow(hwnd);
            }
        };
        for (i, m) in options.monitors.iter().enumerate() {
            let (style, ex) = if options.cover.is_some() {
                (WS_POPUP, WS_EX_TOPMOST | WS_EX_TOOLWINDOW)
            } else if layer.is_some() {
                (WS_POPUP, WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
            } else {
                (WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0))
            };
            // cover windows go straight onto their monitor; ordinary ones are stepped down from the top-left
            let (x, y) = if options.cover.is_some() { (m.x, m.y) } else { (60 + 40 * i as i32, 60 + 40 * i as i32) };
            let made = if forced("window") { Err(windows::core::Error::from_win32()) } else { CreateWindowExW(ex, class, w!("AfterGlow"), style, x, y, m.w as i32, m.h as i32, None, None, Some(hinstance.into()), None) };
            let hwnd = match made {
                Ok(hwnd) => hwnd,
                Err(e) => {
                    destroy(&hwnds);
                    return Err(format!("a wallpaper window couldn't be made{}: {e}", if forced("window") { " (AFTERGLOW_FAIL)" } else { "" }));
                }
            };
            if let Some(layer) = layer {
                let placed = SetParent(hwnd, Some(layer)).map(|_| ()).and_then(|_| SetWindowPos(hwnd, None, m.x - vx, m.y - vy, m.w as i32, m.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW));
                if let Err(e) = placed {
                    let _ = DestroyWindow(hwnd);
                    destroy(&hwnds);
                    return Err(format!("a wallpaper window couldn't be put behind the icons: {e}"));
                }
            } else if options.cover.is_some() {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), m.x, m.y, m.w as i32, m.h as i32, SWP_SHOWWINDOW);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            hwnds.push(hwnd);
        }
        // the screensaver's first window takes the focus if Windows lets it
        if let (Some(_), Some(&first)) = (options.cover, hwnds.first()) {
            let _ = SetForegroundWindow(first);
        }

        // Which renderer: Settings → performance → Rendering comes in the
        // wallpaper's options as render=cpu|gpu (none: automatic)
        let wanted = Renderer::from_opts(&options.opts);
        let can_cpu = scene.make_cpu(Target { format: CPU_FORMAT, px_w: 64, px_h: 64, dpr: 1.0 }, &options.opts).is_some();
        if wanted == Renderer::Cpu {
            if !can_cpu {
                destroy(&hwnds);
                return Err(format!("{} has no CPU renderer yet", scene.name));
            }
            return run_cpu(hwnds, &options, scene, rx, calls, status, drawing, "Rendering is set to CPU".into());
        }
        // a graphics device that keeps getting lost: the CPU draws (Rendering on automatic only)
        if wanted == Renderer::Auto && can_cpu && lost_lately() {
            return run_cpu(hwnds, &options, scene, rx, calls, status, drawing, LOST_TWICE.into());
        }

        let instance = instance();
        // Each window gets a surface (wgpu draws straight into the window: a
        // swap chain on its HWND), then the graphics device is made. A closure
        // so that on any failure its surfaces are dropped together (they must go
        // before their windows), leaving the windows for the CPU to draw in.
        let gpu_setup = || -> Result<(Vec<(HWND, wgpu::Surface<'static>)>, wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
            let mut windows = Vec::new();
            for &hwnd in &hwnds {
                let raw = std::num::NonZeroIsize::new(hwnd.0 as isize).ok_or("a wallpaper window has no handle")?;
                let mut handle = Win32WindowHandle::new(raw);
                handle.hinstance = std::num::NonZeroIsize::new(hinstance.0 as isize);
                let surface = if forced("surface") {
                    Err("AFTERGLOW_FAIL".to_string())
                } else {
                    instance
                        .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                            raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                            raw_window_handle: RawWindowHandle::Win32(handle),
                        })
                        .map_err(|e| e.to_string())
                };
                windows.push((hwnd, surface.map_err(|e| format!("a wallpaper window can't be drawn into: {e}"))?));
            }
            let (adapter, device, queue) = device(&instance, windows.first().map(|w| &w.1))?;
            Ok((windows, adapter, device, queue))
        };
        let (windows, adapter, device, queue) = match gpu_setup() {
            Ok(d) => d,
            // no usable graphics card: the CPU draws, if this wallpaper can be drawn on it
            Err(e) if wanted == Renderer::Auto && can_cpu => return run_cpu(hwnds, &options, scene, rx, calls, status, drawing, e),
            Err(e) => {
                destroy(&hwnds);
                return Err(e);
            }
        };
        // Settings' pictures draw on this device while the walls have it (no second one)
        let _shared = crate::offscreen::ShareWalls::new(crate::headless::Headless::of(&adapter, &device, &queue));
        // the device lost (driver update or crash, card removed): the walls end and the app decides what next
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
        for ((hwnd, surface), m) in windows.into_iter().zip(&options.monitors) {
            // the size we really got to draw in (the monitor's, if Windows won't say)
            let mut rect = Default::default();
            let (w, h) = if GetClientRect(hwnd, &mut rect).is_ok() { ((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32) } else { (m.w.max(1), m.h.max(1)) };
            let caps = surface.get_capabilities(&adapter);
            // plain bytes, not sRGB-encoded on write: the same numbers the web version puts on its canvas
            let Some(format) = caps.formats.iter().copied().find(|f| !f.is_srgb()).or(caps.formats.first().copied()) else {
                return Err("a wallpaper window offers no picture format to draw in".into());
            };
            let Some(mut config) = surface.get_default_config(&adapter, w, h) else {
                return Err("a wallpaper window can't be set up for drawing".into());
            };
            config.format = format;
            config.present_mode = wgpu::PresentMode::Fifo;
            config.desired_maximum_frame_latency = 1;
            surface.configure(&device, &config);
            let target = Target { format, px_w: w, px_h: h, dpr: m.scale.max(0.5) };
            if forced("panic-start") {
                panic!("a wallpaper panicked while being made (AFTERGLOW_FAIL=panic-start)");
            }
            let painter = (scene.make)(&Gpu { device: &device, queue: &queue }, target, &opts);
            monitors.push(Monitor { hwnd, surface, config, target, painter, picture: None });
        }
        let Calls { seen: on_seen, state, act, toggle } = calls;
        let format = monitors.first().map_or(wgpu::TextureFormat::Bgra8Unorm, |m| m.target.format);
        let mut overlay = Overlay::new(Some(&Gpu { device: &device, queue: &queue }), format, monitors.len(), state, act, toggle);
        let tint_of = |opts: &Opts| opts.get("tint").cloned().unwrap_or_default();
        overlay.set_wall(scene.name, &tint_of(&opts));
        if options.stats {
            println!("{} monitor(s) ready: {:?} MB", monitors.len(), memory_mb());
        }
        let card = adapter.get_info().name;
        *drawing.lock().unwrap_or_else(|p| p.into_inner()) = Some(Drawing { renderer: Renderer::Gpu, on: card.clone(), why: String::new(), cpu_rate: None });
        crate::report::drawing(crate::report::Drawing { cpu: false, on: card.clone(), why: String::new(), monitors: monitors.len(), cpu_rate: None });
        *status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running(card);

        let start = Instant::now();
        let mut fps = options.fps;
        // whole screen refreshes of the main screen (Fifo presents on a refresh)
        let hz = refresh_hz();
        let rate = |fps: u32, scene: &Scene| crate::motion::whole_refreshes(fps.clamp(1, scene.fps), hz);
        let mut step = rate(fps, scene);
        let mut apps = Apps::default();
        let mut paused = vec![false; monitors.len()];
        let mut hidden_at = vec![0.0f64; monitors.len()];
        let mut cursor: Option<(usize, f32, f32)> = None;
        let mut ctrl = false;
        // the waiting app the cursor is on, and since when
        let mut resting = Rest::default();
        let (mut next, mut report, mut frames, mut busy) = (Instant::now(), Instant::now(), 0u32, Duration::ZERO);
        let mut msg = MSG::default();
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
            // what Windows has to say
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'run;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if options.cover.is_some() {
                if windows_go() {
                    return Err(cover::WOKEN.into());
                }
                keep_on_top(monitors.iter().map(|m| m.hwnd), start.elapsed().as_secs_f64());
            }
            let began = Instant::now();
            let now = start.elapsed().as_secs_f64();
            if now > 3.0 && forced("hang") {
                std::thread::sleep(Duration::from_secs(120));
            }
            if now > 3.0 && forced("panic") {
                panic!("a wallpaper panicked while drawing (AFTERGLOW_FAIL=panic)");
            }
            if options.behind_icons && (monitors.iter().any(|m| !IsWindow(Some(m.hwnd)).as_bool()) || (now > 3.0 && forced("explorer"))) {
                return Err(DESKTOP_RESTARTED.into());
            }
            if lost.load(Ordering::Relaxed) || (now > 3.0 && forced("lost")) {
                device_lost();
                // the windows go when the thread ends
                return Err(format!("the graphics device was lost{}", if forced("lost") { " (AFTERGLOW_FAIL)" } else { "" }));
            }
            let t = crate::motion::scene_time(now);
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
                let here = if options.cover.is_some() {
                    None
                } else if options.behind_icons {
                    cursor.filter(|c| c.0 == i).map(|c| (c.1, c.2))
                } else {
                    cursor_in(m.hwnd).map(|(x, y)| (x / m.target.dpr, y / m.target.dpr))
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
                match m.surface.get_current_texture() {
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
                    _ => {} // not showing: skip the frame
                }
            }
            // the cursor resting on a waiting app marks it seen
            if let Some(source) = resting.step(over, start.elapsed().as_secs_f64()) {
                on_seen(&source);
            }

            busy += began.elapsed();
            frames += 1;
            if options.stats && report.elapsed() >= Duration::from_secs(5) {
                let (private, in_ram) = memory_mb();
                println!("{:.1} s: {:.2} ms a frame, {private:.0} MB private, {in_ram:.0} MB in RAM", start.elapsed().as_secs_f32(), busy.as_secs_f64() * 1000.0 / frames as f64);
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
        // surfaces go before their windows
        let hwnds: Vec<HWND> = monitors.iter().map(|m| m.hwnd).collect();
        drop(monitors);
        for hwnd in hwnds {
            let _ = DestroyWindow(hwnd);
        }
        // told to quit in the same moment as input came: that still counts
        if options.cover.is_some() && WOKEN.load(Ordering::Relaxed) {
            return Err(cover::WOKEN.into());
        }
    }
    Ok(())
}

/// One monitor drawn by the CPU
struct CpuMonitor {
    hwnd: HWND,
    target: Target,
    painter: Box<dyn Painter>,
    /// the wallpaper's own picture. Kept between frames: a paused monitor shows
    /// it under the corners, and a window asked to repaint shows it again.
    wall: Frame,
    /// the wallpaper with the corners laid over it (empty while there are no corners)
    screen: Frame,
    /// the wall has been drawn at least once
    drawn: bool,
}

impl CpuMonitor {
    /// What the window shows: the frame with the corners, or the wall itself
    fn shown(&self) -> &Frame {
        if self.screen.px.is_empty() { &self.wall } else { &self.screen }
    }
}

thread_local! {
    /// Windows that Windows asked to paint again (WM_PAINT: uncovered, moved,
    /// the desktop redrawn). While the CPU draws, they get their last frame
    /// again at once instead of waiting for the next one (a paused monitor may
    /// not draw again for a long time). None: not collecting (the graphics
    /// card's swap chain repaints by itself).
    ///
    /// (`thread_local!` makes one per thread: the window procedure has no other
    /// way to reach the walls' loop, and both run on the walls' thread.)
    static REPAINT: RefCell<Option<Vec<HWND>>> = const { RefCell::new(None) };
}

/// The walls drawn by the CPU: each monitor's frame is worked out in memory
/// (rows shared out over a few threads, cpu::in_bands) and copied into its
/// window with GDI (`present`). No graphics device at all.
///
/// `hwnds`: the windows, already made and placed. `why`: why the CPU draws
/// (shown in Settings). Same messages, corners and waiting apps as the
/// graphics card's loop in `run`, at the wallpaper's CPU frame rate.
#[allow(clippy::too_many_arguments)]
fn run_cpu(hwnds: Vec<HWND>, options: &Options, mut scene: &'static Scene, rx: Receiver<Msg>, calls: Calls, status: &Mutex<Status>, drawing: &Mutex<Option<Drawing>>, why: String) -> Result<(), String> {
    // The windows go when this function ends, however it ends: `Drop` on a
    // value runs when it goes out of scope (Go's `defer`, tied to a value)
    struct Windows(Vec<HWND>);
    impl Drop for Windows {
        fn drop(&mut self) {
            REPAINT.with(|r| *r.borrow_mut() = None);
            for &hwnd in &self.0 {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
    let _windows = Windows(hwnds.clone());
    REPAINT.with(|r| *r.borrow_mut() = Some(Vec::new()));

    let cpu_fps = |scene: &Scene, opts: &Opts| scene.cpu_rate(opts).map_or(scene.fps, |r| r.fps);
    let no_cpu = |scene: &Scene| format!("{} has no CPU renderer yet", scene.name);
    let mut opts = options.opts.clone();
    let mut monitors = Vec::new();
    for (&hwnd, m) in hwnds.iter().zip(&options.monitors) {
        let (w, h) = client_size(hwnd).unwrap_or((m.w.max(1), m.h.max(1)));
        let target = Target { format: CPU_FORMAT, px_w: w, px_h: h, dpr: m.scale.max(0.5) };
        if forced("panic-start") {
            panic!("a wallpaper panicked while being made (AFTERGLOW_FAIL=panic-start)");
        }
        let painter = scene.make_cpu(target, &opts).ok_or_else(|| no_cpu(scene))?;
        monitors.push(CpuMonitor { hwnd, target, painter, wall: Frame::new(w as usize, h as usize), screen: Frame::new(0, 0), drawn: false });
    }
    let Calls { seen: on_seen, state, act, toggle } = calls;
    let mut overlay = Overlay::new(None, CPU_FORMAT, monitors.len(), state, act, toggle);
    let tint_of = |opts: &Opts| opts.get("tint").cloned().unwrap_or_default();
    overlay.set_wall(scene.name, &tint_of(&opts));
    if options.stats {
        println!("drawing {} on the CPU ({} threads a monitor, {} fps): {why}; {} monitor(s) ready: {:?} MB", scene.name, crate::cpu::threads(), cpu_fps(scene, &opts), monitors.len(), memory_mb());
    }
    *drawing.lock().unwrap_or_else(|p| p.into_inner()) = Some(Drawing { renderer: Renderer::Cpu, on: "CPU".into(), why: why.clone(), cpu_rate: scene.cpu_rate(&opts) });
    crate::report::drawing(crate::report::Drawing { cpu: true, on: "CPU".into(), why: why.clone(), monitors: monitors.len(), cpu_rate: scene.cpu_rate(&opts) });
    *status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running(format!("CPU: {why}"));

    let start = Instant::now();
    let mut fps = options.fps;
    let hz = refresh_hz();
    let rate = |fps: u32, scene: &Scene, opts: &Opts| crate::motion::whole_refreshes(fps.clamp(1, cpu_fps(scene, opts)), hz);
    let mut step = rate(fps, scene, &opts);
    let mut apps = Apps::default();
    let mut paused = vec![false; monitors.len()];
    let mut hidden_at = vec![0.0f64; monitors.len()];
    let mut cursor: Option<(usize, f32, f32)> = None;
    let mut ctrl = false;
    let mut resting = Rest::default();
    let (mut next, mut report, mut frames, mut busy, mut cpu_then) = (Instant::now(), Instant::now(), 0u32, Duration::ZERO, cpu_seconds());
    let mut msg = MSG::default();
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
                            apps.back(now);
                        }
                        paused[i] = hide;
                    }
                }
                Ok(Msg::Fps(f)) => {
                    fps = f;
                    step = rate(fps, scene, &opts);
                }
                Ok(Msg::Scene(name, new_opts)) => {
                    if let Some(s) = scenes::by_name(&name) {
                        // a wallpaper without a CPU version ends the walls: the
                        // app shows it some other way (its web version)
                        for m in &mut monitors {
                            m.painter = s.make_cpu(m.target, &new_opts).ok_or_else(|| no_cpu(s))?;
                            m.drawn = false;
                        }
                        scene = s;
                        opts = new_opts;
                        step = rate(fps, scene, &opts);
                        overlay.set_wall(scene.name, &tint_of(&opts));
                        // Settings shows the new wallpaper's rate (slowed or not)
                        if let Some(d) = drawing.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
                            d.cpu_rate = scene.cpu_rate(&opts);
                        }
                        crate::report::rate(scene.cpu_rate(&opts));
                    }
                }
                Ok(Msg::Quit) | Err(TryRecvError::Disconnected) => break 'run,
                Err(TryRecvError::Empty) => break,
            }
        }
        // what Windows has to say
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'run;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // windows that lost their picture get it back
        let again = REPAINT.with(|r| r.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default());
        for m in monitors.iter().filter(|m| m.drawn && again.contains(&m.hwnd)) {
            present(m.hwnd, m.shown());
        }

        if options.cover.is_some() {
            if windows_go() {
                return Err(cover::WOKEN.into());
            }
            keep_on_top(monitors.iter().map(|m| m.hwnd), start.elapsed().as_secs_f64());
        }
        let began = Instant::now();
        let now = start.elapsed().as_secs_f64();
        if now > 3.0 && forced("panic") {
            panic!("a wallpaper panicked while drawing (AFTERGLOW_FAIL=panic)");
        }
        // SAFETY: IsWindow only looks the handle up
        if options.behind_icons && (monitors.iter().any(|m| !unsafe { IsWindow(Some(m.hwnd)) }.as_bool()) || (now > 3.0 && forced("explorer"))) {
            return Err(DESKTOP_RESTARTED.into());
        }
        let t = crate::motion::scene_time(now);
        apps.quiet = crate::motion::reduced();
        apps.tidy(now);
        let mut over = None;
        let corners = overlay.active();
        if corners {
            overlay.tick(now);
        }
        let shift = overlay.shift();
        for (i, m) in monitors.iter_mut().enumerate() {
            let here = if options.cover.is_some() {
                    None
                } else if options.behind_icons {
                    cursor.filter(|c| c.0 == i).map(|c| (c.1, c.2))
                } else {
                    cursor_in(m.hwnd).map(|(x, y)| (x / m.target.dpr, y / m.target.dpr))
                };
            let view = View { w: m.target.px_w as f32 / m.target.dpr, h: m.target.px_h as f32 / m.target.dpr, d: m.target.dpr };
            // the corners move along even over a paused wallpaper
            let changed = corners && overlay.frame(None, i, view, here, ctrl, paused[i], now);
            if paused[i] && !changed && m.drawn {
                continue; // a paused monitor keeps its last picture and costs nothing
            }
            // a paused wallpaper is drawn once (so there is a picture), and then left alone
            if !paused[i] || !m.drawn {
                let look = Look { t, now, apps: &apps, cursor: here.map(|(x, y)| (x - shift.0 as f32, y - shift.1 as f32)) };
                if let Some(source) = m.painter.paint_cpu(&mut m.wall, &look) {
                    over = Some(source);
                }
                m.drawn = true;
            }
            if corners {
                if m.screen.w != m.wall.w || m.screen.h != m.wall.h {
                    m.screen = Frame::new(m.wall.w, m.wall.h);
                }
                overlay.set_hue(i, m.painter.hue());
                overlay.paint_cpu(&mut m.screen, i, view, &m.wall);
            } else if !m.screen.px.is_empty() {
                m.screen = Frame::new(0, 0); // no corners: its memory goes back
            }
            present(m.hwnd, m.shown());
        }
        // the cursor resting on a waiting app marks it seen
        if let Some(source) = resting.step(over, start.elapsed().as_secs_f64()) {
            on_seen(&source);
        }

        busy += began.elapsed();
        frames += 1;
        if options.stats && report.elapsed() >= Duration::from_secs(5) {
            let (private, in_ram) = memory_mb();
            let used = cpu_seconds();
            // the whole process's CPU time over the time passed: 100% = one core busy
            let load = (used - cpu_then) / report.elapsed().as_secs_f64() * 100.0;
            println!("{:.1} s: {:.2} ms a frame, CPU {load:.1}% of one core, {private:.0} MB private, {in_ram:.0} MB in RAM", start.elapsed().as_secs_f32(), busy.as_secs_f64() * 1000.0 / frames as f64);
            (report, frames, busy, cpu_then) = (Instant::now(), 0, Duration::ZERO, used);
        }
        next += crate::motion::frame_step(step);
        let after = Instant::now();
        if next > after {
            std::thread::sleep(next - after);
        } else {
            next = after;
        }
    }
    Ok(())
}

/// Show a frame in its window: GDI copies its pixels in (no graphics device)
fn present(hwnd: HWND, frame: &Frame) {
    if frame.px.is_empty() {
        return;
    }
    unsafe {
        let hdc = GetDC(Some(hwnd));
        if hdc.is_invalid() {
            return;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: frame.w as i32,
                // negative: rows from the top down, as a Frame keeps them
                biHeight: -(frame.h as i32),
                biPlanes: 1,
                // 32 bits a pixel, uncompressed: in memory blue, green, red, unused,
                // which is a Frame's 0x00RRGGBB read as a little-endian u32
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        SetDIBitsToDevice(hdc, 0, 0, frame.w as u32, frame.h as u32, 0, 0, 0, frame.h as u32, frame.px.as_ptr() as *const std::ffi::c_void, &info, DIB_RGB_COLORS);
        ReleaseDC(Some(hwnd), hdc);
    }
}

/// The size a window has to draw in, px
fn client_size(hwnd: HWND) -> Option<(u32, u32)> {
    let mut rect = Default::default();
    unsafe { GetClientRect(hwnd, &mut rect).ok()? };
    Some(((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32))
}

/// CPU time this process has used so far (every thread, user and kernel), seconds
pub fn cpu_seconds() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    let (mut made, mut ended, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user).is_err() {
            return 0.0;
        }
    }
    // a FILETIME counts 100 ns steps, in two 32-bit halves
    let secs = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    secs(kernel) + secs(user)
}

/// The cursor inside an ordinary window, px from its top-left
fn cursor_in(hwnd: HWND) -> Option<(f32, f32)> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok()?;
        let _ = ScreenToClient(hwnd, &mut p);
        let mut rect = Default::default();
        GetClientRect(hwnd, &mut rect).ok()?;
        (p.x >= 0 && p.y >= 0 && p.x < rect.right && p.y < rect.bottom).then_some((p.x as f32, p.y as f32))
    }
}

/// Every monitor's rectangle on the virtual screen and its scale (for the test
/// program and AfterGlow.scr; the app has its own list)
pub fn monitors() -> Vec<Rect> {
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, r: *mut windows::Win32::Foundation::RECT, out: LPARAM) -> BOOL {
        unsafe {
            let r = *r;
            // (96 for a process that isn't DPI aware)
            let (mut dpi, mut y) = (96u32, 96u32);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            (*(out.0 as *mut Vec<Rect>)).push(Rect { x: r.left, y: r.top, w: (r.right - r.left) as u32, h: (r.bottom - r.top) as u32, scale: dpi.max(96) as f32 / 96.0 });
        }
        true.into()
    }
    let mut found: Vec<Rect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut Vec<Rect> as isize));
    }
    found
}
