//! DeskPet above the windows (Windows): when a job's question has gone
//! unanswered, the pet steps out of the wallpaper for a moment, so it is
//! seen while app windows hide the desktop. The app decides when and where
//! (src-tauri/src/petpop.rs); this makes the window, draws the pet in it and
//! says when it was clicked.
//!
//! One small layered window (like the edge strips: a premultiplied picture
//! made on the CPU, no graphics device), always on top and never taking the
//! keyboard. Unlike the strips it takes the mouse: a click on it is the way
//! to that job's terminal. The picture is the wallpaper pet's own
//! (overlay/pet.rs `Party`) on a dark box, so it reads over any window, and
//! the box is what makes the whole of it clickable (a layered window lets
//! clicks through wherever it is fully see-through).
//!
//! One thread, alive only while the app holds a `PetPop`.

use crate::overlay::draw::{Bitmap, Rgb, Type};
use crate::overlay::layout::sides;
use crate::overlay::pet::{Job, Party, job_at};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, SIZE, WAIT_FAILED, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// The text's box sits this far in from the work area's side and its top or
/// bottom (CSS px): where the wallpaper's pet stands above a taskbar
const SIDE: f32 = 36.0;
const LOW: f32 = 24.0;
/// The dark box reaches this far past the text (CSS px)
const GROW: (f32, f32) = (18.0, 12.0);
/// Seconds to fade in and out
const FADE_IN: f32 = 0.25;
const FADE_OUT: f32 = 0.4;
/// The line round the box, by what the pet came out for: a question (the
/// pet's own amber), a failure, a finish
const AMBER: Rgb = [255.0, 180.0, 50.0];
const RED: Rgb = [255.0, 70.0, 60.0];
const GREEN: Rgb = [51.0, 255.0, 153.0];

/// A monitor's work area: physical px on the virtual screen, and its scale
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
}

/// What to show, where, and for how long
#[derive(Clone, Debug)]
pub struct Show {
    pub area: Rect,
    /// the pet's corner: "bottom-right" ...
    pub corner: String,
    /// cat, duck, blob, robot or aftey
    pub pet: String,
    /// the jobs it comes out for: (id, name, "needs" | "failed" | "done")
    pub jobs: Vec<(String, String, String)>,
    /// the showing wallpaper's two colours (the ground the pets stand on)
    pub colours: [[u8; 3]; 2],
    pub secs: f32,
}

/// Called (on the window's thread) with the job whose pet was clicked
pub type OnClick = Arc<dyn Fn(String) + Send + Sync>;

enum Msg {
    Show(Show),
    Hide,
    Quit,
}

/// A Win32 event, set whenever a message is sent, so the thread wakes
struct Bell(HANDLE);
unsafe impl Send for Bell {}
unsafe impl Sync for Bell {}

pub struct PetPop {
    tx: Sender<Msg>,
    bell: Arc<Bell>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PetPop {
    /// Starts the thread (no window yet)
    pub fn open(on_click: OnClick) -> Result<PetPop, String> {
        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| format!("the pet's window: {e}"))?;
        let bell = Arc::new(Bell(event));
        let (tx, rx) = mpsc::channel();
        let b = bell.clone();
        let thread = std::thread::Builder::new()
            .name("afterglow-pet".into())
            .spawn(move || {
                let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(rx, &b, on_click)));
                if caught.is_err() {
                    eprintln!("afterglow: the pet window's thread panicked");
                }
            })
            .map_err(|e| format!("the pet's window: {e}"))?;
        Ok(PetPop { tx, bell, thread: Some(thread) })
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        unsafe {
            let _ = SetEvent(self.bell.0);
        }
    }

    /// The pet comes up (in place of one already there), and leaves by itself after `secs`
    pub fn show(&self, show: Show) {
        self.send(Msg::Show(show));
    }
    /// It leaves now (fading out)
    pub fn hide(&self) {
        self.send(Msg::Hide);
    }
}

impl Drop for PetPop {
    fn drop(&mut self) {
        self.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(self.bell.0);
        }
    }
}

/// The pet's picture on its dark box, ready for a window
struct Picture {
    bitmap: Bitmap,
    /// where each pet stands (px from the picture's left) and its job
    spans: Vec<(f32, f32, String)>,
    /// from the window's left to the text's, and from its top to the text's
    text_at: (f32, f32),
    /// the text's own size
    text: (f32, f32),
}

/// The line's colour: a question before a failure before a finish
fn line(show: &Show) -> Rgb {
    let has = |state: &str| show.jobs.iter().any(|j| j.2 == state);
    if has("needs") || show.jobs.is_empty() {
        AMBER
    } else if has("failed") {
        RED
    } else {
        GREEN
    }
}

/// The pets it came out with, `clock` seconds into their moves
fn party(show: &Show, clock: f64) -> Party {
    let jobs: Vec<Job> = show.jobs.iter().map(|(id, name, state)| Job::stepping(id, name, state)).collect();
    let waiting = crate::overlay::pet::waiting_of(&[], &jobs, crate::overlay::epoch_ms());
    Party::of(&show.pet, &jobs, &waiting, false, clock)
}

/// Draw the party `clock` seconds into its moves, at the monitor's scale
fn picture(ty: &mut Type, show: &Show, clock: f64) -> (String, Picture) {
    let d = show.area.scale.max(0.5);
    let party = party(show, clock);
    let wall = show.colours.map(|c| c.map(|v| v as f32));
    let (right, bottom) = sides(&show.corner);
    let (written, spans) = party.write(ty, d, wall, 0, right, bottom);
    // the box round the text, and room for the text's glow where it reaches further
    let (gx, gy) = (GROW.0 * d, GROW.1 * d);
    let (ox, oy) = (gx.max(written.pad).ceil() + 2.0, gy.max(written.pad).ceil() + 2.0);
    let (w, h) = ((written.w + ox * 2.0).ceil(), (written.h + oy * 2.0).ceil());
    let mut bitmap = Bitmap::new(w as usize, h as usize);
    let (x0, y0, x1, y1) = (ox - gx, oy - gy, ox + written.w + gx, oy + written.h + gy);
    // a thin amber line round a nearly black box
    bitmap.round_rect(x0, y0, x1, y1, 10.0 * d, line(show), 0.4);
    bitmap.round_rect(x0 + d, y0 + d, x1 - d, y1 - d, 9.0 * d, [0.0; 3], 0.9);
    lay(&mut bitmap, &written.bitmap, (ox - written.pad).round() as i32, (oy - written.pad).round() as i32);
    (party.key(), Picture { bitmap, spans, text_at: (ox, oy), text: (written.w, written.h) })
}

/// Lay `top` over `under` with its top-left at (x, y)
fn lay(under: &mut Bitmap, top: &Bitmap, x: i32, y: i32) {
    for ty in 0..top.h as i32 {
        let uy = y + ty;
        if uy < 0 || uy >= under.h as i32 {
            continue;
        }
        for tx in 0..top.w as i32 {
            let ux = x + tx;
            if ux < 0 || ux >= under.w as i32 {
                continue;
            }
            let (t, u) = ((ty as usize * top.w + tx as usize) * 4, (uy as usize * under.w + ux as usize) * 4);
            let keep = 1.0 - top.px[t + 3];
            for c in 0..4 {
                under.px[u + c] = top.px[t + c] + under.px[u + c] * keep;
            }
        }
    }
}

/// Where the window goes: the text's box in the pet's corner of the work area
fn place(area: Rect, corner: &str, pic: &Picture) -> (i32, i32) {
    let (right, bottom) = sides(corner);
    let d = area.scale.max(0.5);
    let (w, h) = (pic.bitmap.w as f32, pic.bitmap.h as f32);
    // the picture's margins round the text
    let (after_x, after_y) = (w - pic.text_at.0 - pic.text.0, h - pic.text_at.1 - pic.text.1);
    let x = if right { area.x as f32 + area.w as f32 - SIDE * d + after_x - w } else { area.x as f32 + SIDE * d - pic.text_at.0 };
    let y = if bottom { area.y as f32 + area.h as f32 - LOW * d + after_y - h } else { area.y as f32 + LOW * d - pic.text_at.1 };
    // never off its monitor
    let x = x.clamp(area.x as f32, (area.x as f32 + area.w as f32 - w).max(area.x as f32));
    let y = y.clamp(area.y as f32, (area.y as f32 + area.h as f32 - h).max(area.y as f32));
    (x.round() as i32, y.round() as i32)
}

thread_local! {
    /// A click on the window: how far from its left (px). Set by `wndproc`, taken by `run`.
    static CLICK: Cell<Option<i32>> = const { Cell::new(None) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // a click never takes the keyboard from the window you're working in
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        WM_LBUTTONDOWN => {
            CLICK.with(|c| c.set(Some((lp.0 & 0xffff) as i16 as i32)));
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The window and the picture it shows
struct Pop {
    hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    at: (i32, i32),
    size: (usize, usize),
    show: Show,
    pic: Picture,
    /// what the picture was drawn for, and how much of it was last shown
    made: String,
    handed: f32,
    since: Instant,
    /// leaving since then, and how see-through it was
    leaving: Option<(Instant, f32)>,
}

impl Pop {
    fn make(ty: &mut Type, show: Show) -> Result<Pop, String> {
        let (made, pic) = picture(ty, &show, 0.0);
        let (w, h) = (pic.bitmap.w, pic.bitmap.h);
        let at = place(show.area, &show.corner, &pic);
        unsafe {
            let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let class = w!("AfterGlowPet");
            let hand = LoadCursorW(None, IDC_HAND).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinstance.into(), lpszClassName: class, hCursor: hand, ..Default::default() });
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, w!("AfterGlow pet"), WS_POPUP, at.0, at.1, w as i32, h as i32, None, None, Some(hinstance.into()), None).map_err(|e| format!("the pet's window couldn't be made: {e}"))?;
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => b,
                _ => {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(hwnd);
                    return Err("the pet's picture couldn't be made".into());
                }
            };
            let old = SelectObject(dc, bitmap.into());
            let mut pop = Pop { hwnd, dc, bitmap, old, bits: bits as *mut u8, at, size: (w, h), show, pic, made, handed: -1.0, since: Instant::now(), leaving: None };
            pop.fill();
            pop.hand(0.0);
            // on top of other topmost windows too, never taking focus
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            Ok(pop)
        }
    }

    /// The picture into the window's own pixels (blue, green, red, alpha)
    fn fill(&mut self) {
        let (w, h) = self.size;
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, w * h * 4) };
        px.fill(0);
        let b = &self.pic.bitmap;
        for y in 0..h.min(b.h) {
            for x in 0..w.min(b.w) {
                let (from, to) = ((y * b.w + x) * 4, (y * w + x) * 4);
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                px[to] = byte(b.px[from + 2]);
                px[to + 1] = byte(b.px[from + 1]);
                px[to + 2] = byte(b.px[from]);
                px[to + 3] = byte(b.px[from + 3]);
            }
        }
    }

    /// Hands the picture to the window, `alpha` (0..1) of it showing
    fn hand(&mut self, alpha: f32) {
        self.handed = alpha;
        unsafe {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            let at = POINT { x: self.at.0, y: self.at.1 };
            let size = SIZE { cx: self.size.0 as i32, cy: self.size.1 as i32 };
            let from = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// How much of it shows now (None: it has left)
    fn alpha(&self, still: bool) -> Option<f32> {
        let shown = if still { 1.0 } else { (self.since.elapsed().as_secs_f32() / FADE_IN).min(1.0) };
        match self.leaving {
            None => Some(shown),
            // (less motion: no fade, it is gone at once)
            Some(_) if still => None,
            Some((at, from)) => {
                let a = from * (1.0 - at.elapsed().as_secs_f32() / FADE_OUT);
                (a > 0.0).then_some(a)
            }
        }
    }

    fn leave(&mut self, still: bool) {
        if self.leaving.is_none() {
            let now = self.alpha(still).unwrap_or(0.0);
            self.leaving = Some((Instant::now(), now));
        }
    }

    /// Move along; false when it has gone
    fn frame(&mut self, ty: &mut Type, still: bool) -> bool {
        if self.since.elapsed().as_secs_f32() >= self.show.secs {
            self.leave(still);
        }
        let Some(alpha) = self.alpha(still) else { return false };
        let clock = if still { 0.0 } else { self.since.elapsed().as_secs_f64() };
        // drawn again only when a pet has moved on to its next frame
        let mut changed = false;
        if party(&self.show, clock).key() != self.made {
            let (key, pic) = picture(ty, &self.show, clock);
            self.made = key;
            if (pic.bitmap.w, pic.bitmap.h) == self.size {
                self.pic = pic;
                self.fill();
                changed = true;
            }
        }
        if changed || alpha != self.handed {
            self.hand(alpha);
        }
        true
    }
}

impl Drop for Pop {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn run(rx: Receiver<Msg>, bell: &Bell, on_click: OnClick) {
    let still = crate::strips::reduced_motion();
    let mut ty = Type::default();
    let mut pop: Option<Pop> = None;
    loop {
        // the window's own messages
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        if let Some(x) = CLICK.with(|c| c.take()) {
            if let Some(p) = pop.as_mut().filter(|p| p.leaving.is_none()) {
                if let Some(id) = job_at(&p.pic.spans, x as f32 - p.pic.text_at.0) {
                    on_click(id);
                }
                p.leave(still);
            }
        }
        // the app's
        loop {
            match rx.try_recv() {
                Ok(Msg::Show(show)) => {
                    pop = None; // (the old window goes first)
                    match Pop::make(&mut ty, show) {
                        Ok(p) => pop = Some(p),
                        Err(e) => eprintln!("afterglow: {e}"),
                    }
                }
                Ok(Msg::Hide) => {
                    if let Some(p) = pop.as_mut() {
                        p.leave(still);
                    }
                }
                Ok(Msg::Quit) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        if pop.as_mut().is_some_and(|p| !p.frame(&mut ty, still)) {
            pop = None;
        }
        // a frame every 33 ms while it shows (it fades and moves); else until the app says something
        let wait = if pop.is_some() { 33 } else { u32::MAX };
        unsafe {
            if MsgWaitForMultipleObjects(Some(&[bell.0]), false, wait, QS_ALLINPUT) == WAIT_FAILED {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(corner: &str, jobs: &[&str]) -> Show {
        Show {
            area: Rect { x: 2560, y: -487, w: 1080, h: 1872, scale: 1.0 },
            corner: corner.into(),
            pet: "aftey".into(),
            jobs: jobs.iter().map(|j| (j.to_string(), format!("Claude {j}"), "needs".to_string())).collect(),
            colours: [[255, 160, 200], [150, 120, 255]],
            secs: 10.0,
        }
    }

    /// The picture is a dark box with the pet on it: nothing of it is fully
    /// see-through inside the box (a click anywhere on it lands), and it
    /// names the job
    #[test]
    fn the_whole_box_takes_a_click() {
        let mut ty = Type::default();
        let (_, pic) = picture(&mut ty, &show("bottom-right", &["afterglow"]), 0.0);
        let b = &pic.bitmap;
        let alpha = |x: f32, y: f32| b.px[(y as usize * b.w + x as usize) * 4 + 3];
        let (x0, y0) = pic.text_at;
        for (x, y) in [(x0, y0), (x0 + pic.text.0 - 1.0, y0 + pic.text.1 - 1.0), (x0 + pic.text.0 / 2.0, y0 + pic.text.1 / 2.0)] {
            assert!(alpha(x, y) > 0.8, "see-through at {x}, {y}");
        }
        assert_eq!(alpha(0.0, 0.0), 0.0, "the corner outside the round box");
        assert_eq!(job_at(&pic.spans, pic.text.0 / 2.0).as_deref(), Some("afterglow"));
    }

    /// It stands in the pet's corner of the work area, on its own monitor
    #[test]
    fn it_stands_in_the_pets_corner() {
        let mut ty = Type::default();
        for corner in ["top-left", "top-right", "bottom-left", "bottom-right"] {
            let s = show(corner, &["afterglow", "site"]);
            let (_, pic) = picture(&mut ty, &s, 0.0);
            let (x, y) = place(s.area, corner, &pic);
            let (w, h) = (pic.bitmap.w as i32, pic.bitmap.h as i32);
            assert!(x >= s.area.x && x + w <= s.area.x + s.area.w as i32, "{corner}: x {x}");
            assert!(y >= s.area.y && y + h <= s.area.y + s.area.h as i32, "{corner}: y {y}");
            let (right, bottom) = sides(corner);
            // the text is 36 px in from its side and 24 from its top or bottom
            let text_x = x as f32 + pic.text_at.0;
            let side = if right { (s.area.x + s.area.w as i32) as f32 - (text_x + pic.text.0) } else { text_x - s.area.x as f32 };
            assert!((side - SIDE).abs() <= 1.0, "{corner}: {side} from its side");
            let text_y = y as f32 + pic.text_at.1;
            let low = if bottom { (s.area.y + s.area.h as i32) as f32 - (text_y + pic.text.1) } else { text_y - s.area.y as f32 };
            assert!((low - LOW).abs() <= 1.0, "{corner}: {low} from its edge");
        }
    }

    /// Its moves never change the picture's size (the window is made once)
    #[test]
    fn the_picture_keeps_its_size_as_the_pet_moves() {
        let mut ty = Type::default();
        for pet in ["cat", "duck", "blob", "robot", "aftey"] {
            let s = Show { pet: pet.into(), ..show("bottom-left", &["afterglow"]) };
            let sizes: Vec<(usize, usize)> = (0..8).map(|k| picture(&mut ty, &s, k as f64 * 0.4).1.bitmap).map(|b| (b.w, b.h)).collect();
            assert!(sizes.iter().all(|z| *z == sizes[0]), "{pet}: {sizes:?}");
        }
    }

    /// On this PC: `cargo test --lib live_pet_window -- --ignored --nocapture`
    /// (the pet shows bottom right of the main screen for 4 s; click it)
    #[test]
    #[ignore]
    fn live_pet_window() {
        let clicked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = clicked.clone();
        let pop = PetPop::open(Arc::new(move |id| heard.lock().unwrap().push(id))).unwrap();
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        pop.show(Show { area: Rect { x: 0, y: 0, w: w as u32, h: (h - 48) as u32, scale: 1.0 }, secs: 4.0, ..show("bottom-right", &["afterglow"]) });
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let hwnd = unsafe { FindWindowW(w!("AfterGlowPet"), None) }.unwrap_or_default();
        let mut r = windows::Win32::Foundation::RECT::default();
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
        println!("window visible: {visible}, at {}, {} size {} x {}", r.left, r.top, r.right - r.left, r.bottom - r.top);
        assert!(visible);
        // (a debug build takes a while to draw it)
        let mut gone = false;
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            gone = unsafe { FindWindowW(w!("AfterGlowPet"), None) }.map_or(true, |h| h.is_invalid());
            if gone {
                break;
            }
        }
        println!("gone after its time: {gone}; clicked: {:?}", clicked.lock().unwrap());
        assert!(gone);
    }

    /// The line round the box says what it came out for
    #[test]
    fn the_line_is_amber_for_a_question_red_for_a_failure_green_for_a_finish() {
        let with = |states: &[&str]| {
            let mut s = show("bottom-right", &["a", "b"]);
            for (job, state) in s.jobs.iter_mut().zip(states) {
                job.2 = state.to_string();
            }
            line(&s)
        };
        assert_eq!(with(&["done", "done"]), GREEN);
        assert_eq!(with(&["done", "failed"]), RED);
        assert_eq!(with(&["failed", "needs"]), AMBER);
    }
}
