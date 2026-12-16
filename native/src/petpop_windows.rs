//! petpop.rs's window on Windows: a layered one, on top, with a thread of its
//! own (alive only while the app holds a `PetPop`).

use super::*;
use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use windows::Win32::Foundation::{CloseHandle, COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, SIZE, WAIT_FAILED, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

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
    stay: Stay,
}

impl Pop {
    fn make(ty: &mut Type, show: Show) -> Result<Pop, String> {
        let (made, pic) = picture(ty, &show, 0.0);
        let (w, h) = (pic.bitmap.w, pic.bitmap.h);
        let at = place(show.area, &show.corner, &pic);
        let stay = Stay::new(show.secs);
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
            let mut pop = Pop { hwnd, dc, bitmap, old, bits: bits as *mut u8, at, size: (w, h), show, pic, made, handed: -1.0, stay };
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
        bgra(&self.pic.bitmap, px, w, h);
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

    /// Move along; false when it has gone
    fn frame(&mut self, ty: &mut Type, still: bool) -> bool {
        self.stay.look(still);
        let Some(alpha) = self.stay.alpha(still) else { return false };
        let clock = self.stay.clock(still);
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
            if let Some(p) = pop.as_mut().filter(|p| p.stay.leaving.is_none()) {
                if let Some(id) = job_at(&p.pic.spans, x as f32 - p.pic.text_at.0) {
                    on_click(id);
                }
                p.stay.leave(still);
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
                        p.stay.leave(still);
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
    use super::super::tests::show;
    use super::*;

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
}
