//! Runs a program on a desktop of its own, the way Windows runs its
//! screensaver, without Windows' screensaver, the lock or a password, and
//! always comes back. For testing AfterGlow.scr:
//!
//!   cargo run --example other_desktop -- --seconds 15 --do key@5 -- AfterGlow.scr /s
//!
//! --seconds N   back to the ordinary desktop after N seconds at the latest
//! --unseen      never switch to that desktop (the person at the PC sees nothing)
//! --shell       with a stand-in for the desktop's own windows (Progman, WorkerW),
//!               so AfterGlow itself can draw its wallpapers there
//! --do what@S   at S seconds: key | click | move | bump | kill (the program) |
//!               unplug | plug (the second monitor, not saved) | shot=<file.bmp>
//!
//! Two things bring the desktop back: this program, and a guard (a second copy
//! of it, started first) that does so a few seconds later whatever happened to
//! this one. Says when the program ended and how. Windows only.

#[cfg(not(windows))]
fn main() {
    println!("Windows only");
}

#[cfg(windows)]
fn main() {
    windows_only::main();
}

#[cfg(windows)]
mod windows_only {
    use std::time::{Duration, Instant};
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// GENERIC_ALL, as a desktop access mask
    const ALL: u32 = 0x1000_0000;

    /// The ordinary desktop in front again
    fn back() -> bool {
        unsafe {
            let Ok(desk) = OpenDesktopW(&HSTRING::from("Default"), DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP.0) else { return false };
            let ok = SwitchDesktop(desk).is_ok();
            let _ = CloseDesktop(desk);
            ok
        }
    }

    unsafe extern "system" fn plain(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(w, m, a, b) }
    }

    /// Windows named like the desktop's: Progman with a WorkerW in it, as on
    /// Windows 11 since 24H2
    unsafe fn stand_in() {
        unsafe {
            let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| GetSystemMetrics(m));
            let mut above = None;
            for (name, style) in [("Progman", WS_POPUP), ("SHELLDLL_DefView", WS_CHILD), ("WorkerW", WS_CHILD)] {
                let name = HSTRING::from(name);
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: PCWSTR(name.as_ptr()), ..Default::default() });
                let made = CreateWindowExW(WINDOW_EX_STYLE(0), &name, PCWSTR::null(), style | WS_VISIBLE, if above.is_none() { x } else { 0 }, if above.is_none() { y } else { 0 }, w, h, above, None, None, None).expect("a stand-in window");
                above = above.or(Some(made));
            }
        }
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--guard") {
            let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20.0);
            std::thread::sleep(Duration::from_secs_f64(secs));
            back();
            return;
        }
        let split = args.iter().position(|a| a == "--").expect("-- and the program to run");
        let (ours, program) = (&args[..split], &args[split + 1..]);
        let mut seconds = 15.0f64;
        let mut todo: Vec<(f64, String)> = Vec::new();
        let mut unseen = false;
        let mut shell = false;
        let mut it = ours.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--seconds" => seconds = it.next().and_then(|s| s.parse().ok()).expect("--seconds N"),
                "--unseen" => unseen = true,
                "--shell" => shell = true,
                "--do" => {
                    let (what, at) = it.next().and_then(|s| s.rsplit_once('@')).expect("--do what@seconds");
                    todo.push((at.parse().expect("seconds"), what.to_string()));
                }
                other => panic!("what is {other}?"),
            }
        }
        assert!(seconds <= 120.0, "two minutes at most");
        todo.sort_by(|a, b| a.0.total_cmp(&b.0));

        // the guard first: nothing is switched without it
        if !unseen {
            let exe = std::env::current_exe().unwrap();
            std::process::Command::new(exe).args(["--guard", &format!("{}", seconds + 4.0)]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().expect("the guard");
        }

        unsafe {
            let name = HSTRING::from("AfterGlowTest");
            let desk = CreateDesktopW(&name, PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), ALL, None).expect("a desktop");
            // this thread joins that desktop (its input goes there)
            SetThreadDesktop(desk).expect("joining the desktop");
            if shell {
                stand_in();
            }
            let mut desktop: Vec<u16> = "WinSta0\\AfterGlowTest\0".encode_utf16().collect();
            let line = program.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" ");
            let mut wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
            let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
            let mut info = PROCESS_INFORMATION::default();
            CreateProcessW(PCWSTR::null(), Some(PWSTR(wide.as_mut_ptr())), None, None, true, PROCESS_CREATION_FLAGS(0), None, PCWSTR::null(), &start, &mut info).expect("the program");
            if !unseen {
                if let Err(e) = SwitchDesktop(desk) {
                    let _ = TerminateProcess(info.hProcess, 97);
                    println!("not switched ({e}): the PC is locked?");
                    std::process::exit(2);
                }
            }
            let t0 = Instant::now();
            let mut ended = None;
            let mut unplugged = false;
            while t0.elapsed().as_secs_f64() < seconds {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                if WaitForSingleObject(info.hProcess, 20) == WAIT_OBJECT_0 {
                    let mut code = 0u32;
                    let _ = GetExitCodeProcess(info.hProcess, &mut code);
                    ended = Some((t0.elapsed().as_secs_f64(), code));
                    break;
                }
                while todo.first().is_some_and(|(at, _)| t0.elapsed().as_secs_f64() >= *at) {
                    let (_, what) = todo.remove(0);
                    println!("{:6.2} s  {what}", t0.elapsed().as_secs_f64());
                    unplugged |= what == "unplug";
                    act(&what, info.hProcess);
                }
            }
            let switched = unseen || back();
            println!("{:6.2} s  back on the ordinary desktop: {switched}", t0.elapsed().as_secs_f64());
            if unplugged {
                plug();
            }
            match ended {
                Some((s, code)) => println!("the program ended by itself after {s:.2} s, code {code}"),
                None => {
                    println!("STILL RUNNING after {seconds} s: killed");
                    let _ = TerminateProcess(info.hProcess, 99);
                }
            }
            let _ = CloseHandle(info.hProcess);
            let _ = CloseHandle(info.hThread);
            std::process::exit(if ended.is_some() && switched { 0 } else { 1 });
        }
    }

    unsafe fn act(what: &str, program: windows::Win32::Foundation::HANDLE) {
        unsafe {
            match what {
                // F15: a key nothing uses
                "key" => {
                    for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
                        send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F15, dwFlags: flags, ..Default::default() } } });
                    }
                }
                "click" => {
                    for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
                        mouse(0, flags);
                    }
                }
                "move" => mouse(60, MOUSEEVENTF_MOVE),
                "bump" => mouse(4, MOUSEEVENTF_MOVE),
                "kill" => {
                    let _ = TerminateProcess(program, 98);
                }
                "unplug" => unplug(),
                "plug" => plug(),
                other => match other.strip_prefix("shot=") {
                    Some(file) => shot(file),
                    None => panic!("do what? {other}"),
                },
            }
        }
    }

    fn send(input: INPUT) {
        let n = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        if n != 1 {
            println!("          (the input didn't go through)");
        }
    }

    fn mouse(dx: i32, flags: MOUSE_EVENT_FLAGS) {
        send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dwFlags: flags, ..Default::default() } } });
    }

    /// The second monitor off, for now only (nothing is saved)
    unsafe fn unplug() {
        unsafe {
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmFields: DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT, ..Default::default() };
            mode.dmPelsWidth = 0;
            mode.dmPelsHeight = 0;
            let r = ChangeDisplaySettingsExW(&HSTRING::from(r"\\.\DISPLAY2"), Some(&mode), None, CDS_TYPE(0), None);
            println!("          (unplugged: {})", r.0);
        }
    }

    /// Every monitor as Windows has it saved
    fn plug() {
        unsafe {
            ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
        }
    }

    /// What's on every monitor now, as a .bmp, and how bright it is
    unsafe fn shot(file: &str) {
        unsafe {
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(dc, bmp.into());
            let copied = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
            SelectObject(dc, old);
            let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut info = BITMAPINFO { bmiHeader: head, ..Default::default() };
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            let light: u64 = px.chunks(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum();
            println!("          (copied: {copied}, {w}x{h}, light {:.2})", light as f64 / (w * h) as f64);
            let mut out = Vec::with_capacity(px.len() + 54);
            out.extend(b"BM");
            out.extend((px.len() as u32 + 54).to_le_bytes());
            out.extend([0u8; 4]);
            out.extend(54u32.to_le_bytes());
            out.extend(40u32.to_le_bytes());
            out.extend(w.to_le_bytes());
            out.extend(h.to_le_bytes());
            out.extend(1u16.to_le_bytes());
            out.extend(32u16.to_le_bytes());
            out.extend([0u8; 24]);
            out.extend(px);
            if let Err(e) = std::fs::write(file, out) {
                println!("          (couldn't write {file}: {e})");
            }
        }
    }
}
