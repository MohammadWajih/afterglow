// Windows: put a window behind the desktop icons.
//
// The desktop is a window called Progman. Sending it the undocumented message
// 0x052C makes Explorer create a "WorkerW" window that sits between the
// wallpaper and the icons; making our window its child puts it right there.
// Two layouts exist:
//   - before Windows 11 24H2: the new WorkerW is a top-level window, the
//     sibling right after the one that holds the icons (SHELLDLL_DefView)
//   - 24H2 and later: the WorkerW is a child of Progman itself
// We look for the first, then fall back to the second.

use std::ffi::c_void;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetSystemMetrics, GetWindowLongPtrW, SystemParametersInfoW, GWL_EXSTYLE, SPI_GETDESKWALLPAPER,
    SPI_SETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_TOOLWINDOW,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, SendMessageTimeoutW, SMTO_NORMAL};

/// Finds the WorkerW behind the desktop icons, asking Explorer to create it
/// first. (The native walls find it themselves, native/src/wall.rs; a test
/// below still prints it.)
#[cfg(test)]
fn wallpaper_layer() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        let mut _result = 0usize;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut _result));

        // Pre-24H2: the top-level WorkerW after the one holding SHELLDLL_DefView
        let mut found = HWND::default();
        let _ = EnumWindows(Some(find_worker), LPARAM(&mut found as *mut HWND as isize));
        if !found.is_invalid() {
            return Some(found);
        }
        // 24H2+: a WorkerW child of Progman
        FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null()).ok()
    }
}

#[cfg(test)]
unsafe extern "system" fn find_worker(top: HWND, out: LPARAM) -> BOOL {
    unsafe {
        let icons = FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null());
        if icons.is_ok() {
            // the WorkerW right after this window (in z-order) is ours
            if let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), PCWSTR::null()) {
                *(out.0 as *mut HWND) = worker;
            }
        }
    }
    true.into()
}

// ---- the system wallpaper while AfterGlow runs (syswall.rs) ----
//
// Each monitor gets a still of the wallpaper showing through Windows' own
// per-monitor wallpaper interface (IDesktopWallpaper, the one Settings uses),
// so Explorer has it to show whenever our walls are closed. The user's own
// pictures, per monitor, and how they're fitted go to `desktop-backup.json`
// in the config folder first and come back on quit. A slideshow or Windows
// spotlight is left alone (putting one back by hand would lose it). Windows'
// lock screen has its own picture and isn't touched.
//
// The backup stays until it has been put back, so after a crash the next
// start keeps it rather than backing up our still. A picture the user picks
// in Settings while AfterGlow runs becomes the new backup the next time the
// wallpaper changes.

static DESKTOP_DIR: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// At start: where the backup lives (see above)
pub fn init_desktop(dir: &std::path::Path) {
    *DESKTOP_DIR.lock().unwrap() = Some(dir.to_path_buf());
}

fn desktop_wallpaper() -> Option<windows::Win32::UI::Shell::IDesktopWallpaper> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    unsafe {
        // (already set up on the main thread: that answer is fine too)
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        match CoCreateInstance(&windows::Win32::UI::Shell::DesktopWallpaper, None, CLSCTX_ALL) {
            Ok(dw) => Some(dw),
            Err(e) => {
                crate::alog!("afterglow: system wallpaper: Windows' wallpaper interface isn't there ({e})");
                None
            }
        }
    }
}

/// A string Windows allocated for us, read and freed
fn take_string(p: windows::core::PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// The monitors Windows has a wallpaper for: (its id, its rectangle in
/// physical px); monitors that aren't attached have no rectangle and are left out
fn wallpaper_monitors(dw: &windows::Win32::UI::Shell::IDesktopWallpaper) -> Vec<(String, RECT)> {
    let mut out = Vec::new();
    unsafe {
        let n = dw.GetMonitorDevicePathCount().unwrap_or(0);
        for i in 0..n {
            let Ok(id) = dw.GetMonitorDevicePathAt(i) else { continue };
            let id = take_string(id);
            let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
            if let Ok(r) = dw.GetMonitorRECT(PCWSTR(wide.as_ptr())) {
                if r.right > r.left && r.bottom > r.top {
                    out.push((id, r));
                }
            }
        }
    }
    out
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Windows 11's kind of background: 0 picture, 1 solid colour, 2 slideshow,
/// 3 Windows spotlight (as Settings writes it)
fn background_type() -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers"),
            w!("BackgroundType"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
        .is_ok()
        .then_some(value)
    }
}

/// Is this path one of our pictures (in the config folder)?
fn is_ours(path: &str, dir: &std::path::Path) -> bool {
    !path.is_empty() && path.to_lowercase().starts_with(&dir.to_string_lossy().to_lowercase())
}

/// Back up the user's own wallpaper (when it shows) and give each monitor
/// the picture made for its size (or the first); the lock screen gets the
/// biggest.
pub fn set_desktop(dir: &std::path::Path, pictures: &[(u32, u32, std::path::PathBuf)]) {
    if let Some(biggest) = pictures.iter().max_by_key(|p| p.0 as u64 * p.1 as u64) {
        set_desktop_pictures(dir, pictures);
        set_lock_screen(dir, &biggest.2);
    }
}

fn set_desktop_pictures(dir: &std::path::Path, pictures: &[(u32, u32, std::path::PathBuf)]) {
    use windows::Win32::UI::Shell::{DSS_SLIDESHOW, DWPOS_FILL};
    let Some(dw) = desktop_wallpaper() else { return };
    let monitors = wallpaper_monitors(&dw);
    if monitors.is_empty() {
        return;
    }
    let backup = dir.join("desktop-backup.json");
    unsafe {
        let current: Vec<(String, String)> = monitors.iter().map(|(id, _)| (id.clone(), dw.GetWallpaper(PCWSTR(wide(id).as_ptr())).map(take_string).unwrap_or_default())).collect();
        let any_ours = current.iter().any(|(_, p)| is_ours(p, dir));
        // the user's own shows (or nothing was backed up yet): back it up
        if !any_ours || !backup.exists() {
            let kind = background_type().unwrap_or(0);
            let slideshow = dw.GetStatus().is_ok_and(|s| s.0 & DSS_SLIDESHOW.0 != 0);
            if !any_ours && (kind > 1 || slideshow) {
                crate::alog!("afterglow: system wallpaper: the desktop is a slideshow or Windows spotlight; left alone");
                return;
            }
            let saved = serde_json::json!({
                "kind": kind,
                "position": dw.GetPosition().map(|p| p.0).unwrap_or(DWPOS_FILL.0),
                // the one for all monitors, which Explorer paints from while
                // monitors come and go (waking from sleep)
                "all": desktop_picture().filter(|p| !is_ours(p, dir)),
                "monitors": current.iter().filter(|(_, p)| !is_ours(p, dir)).map(|(id, p)| serde_json::json!({ "id": id, "path": p })).collect::<Vec<_>>(),
            });
            if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&backup, saved.to_string())) {
                crate::alog!("afterglow: system wallpaper: could not back up the wallpaper ({e}); left alone");
                return;
            }
        }
        let _ = dw.SetPosition(DWPOS_FILL);
        // the picture for all monitors first (the biggest screen's), then
        // each monitor's own: otherwise Explorer still has the user's picture
        // to paint while monitors come and go
        if let Some(all) = pictures.iter().max_by_key(|p| p.0 as u64 * p.1 as u64) {
            let _ = dw.SetWallpaper(PCWSTR::null(), PCWSTR(wide(&all.2.to_string_lossy()).as_ptr()));
        }
        for (id, r) in &monitors {
            let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
            let picture = &pictures.iter().find(|p| p.0 == w && p.1 == h).unwrap_or(&pictures[0]).2;
            if let Err(e) = dw.SetWallpaper(PCWSTR(wide(id).as_ptr()), PCWSTR(wide(&picture.to_string_lossy()).as_ptr())) {
                crate::alog!("afterglow: system wallpaper: could not set it on a monitor ({e})");
            }
        }
    }
}

/// On quit, or when AfterGlow should leave it alone: the user's own
/// wallpaper back from the backup; with none, the current one painted again
/// (otherwise the last AfterGlow frame stays on the desktop after quitting).
pub fn restore_desktop() {
    let dir = DESKTOP_DIR.lock().unwrap().clone();
    if let Some(d) = &dir {
        restore_lock_screen(d);
    }
    let backup = dir.as_ref().map(|d| d.join("desktop-backup.json"));
    let saved = backup.as_ref().and_then(|b| std::fs::read_to_string(b).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    match saved {
        Some(saved) if put_back(&saved) => {
            if let Some(b) = backup {
                let _ = std::fs::remove_file(b);
            }
        }
        _ => repaint_desktop(),
    }
}

/// The backed-up pictures and fit, back on their monitors
fn put_back(saved: &serde_json::Value) -> bool {
    use windows::Win32::UI::Shell::DESKTOP_WALLPAPER_POSITION;
    use windows::Win32::UI::WindowsAndMessaging::{SPIF_SENDCHANGE, SPIF_UPDATEINIFILE};
    let Some(dw) = desktop_wallpaper() else { return false };
    let paths: Vec<(String, String)> = saved["monitors"].as_array().map(|a| a.iter().map(|m| (m["id"].as_str().unwrap_or_default().to_string(), m["path"].as_str().unwrap_or_default().to_string())).collect()).unwrap_or_default();
    unsafe {
        if let Some(p) = saved["position"].as_i64() {
            let _ = dw.SetPosition(DESKTOP_WALLPAPER_POSITION(p as i32));
        }
        let first = paths.first().map(|p| p.1.clone()).unwrap_or_default();
        if paths.iter().all(|p| p.1 == first) {
            // one picture everywhere (or none: a solid colour): the way
            // Settings sets it, saved
            let mut path = wide(&first);
            if let Err(e) = SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_mut_ptr() as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) {
                crate::alog!("afterglow: system wallpaper: could not put yours back ({e})");
                return false;
            }
        } else {
            let attached: Vec<String> = wallpaper_monitors(&dw).into_iter().map(|m| m.0).collect();
            let all = saved["all"].as_str().map(str::to_string).unwrap_or(first);
            let _ = dw.SetWallpaper(PCWSTR::null(), PCWSTR(wide(&all).as_ptr()));
            for (id, path) in paths.iter().filter(|p| attached.contains(&p.0)) {
                let _ = dw.SetWallpaper(PCWSTR(wide(id).as_ptr()), PCWSTR(wide(path).as_ptr()));
            }
        }
    }
    crate::alog!("afterglow: system wallpaper: yours put back");
    true
}

// ---- the lock screen ----
// Windows keeps the lock screen's picture apart from the desktop's
// (Settings → Personalization → Lock screen). WinRT's LockScreen sets it,
// unpackaged apps included, and says which file it was set from, so the
// user's own can go back on quit. Windows spotlight and a lock screen
// slideshow are left alone: they couldn't be put back.

/// Said once a run, not on every wallpaper switch
static LOCK_LEFT_ALONE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

fn set_lock_screen(dir: &std::path::Path, picture: &std::path::Path) {
    let backup = dir.join("lockscreen-backup.txt");
    if !backup.exists() {
        let spotlight = user_dword(w!(r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager"), w!("RotatingLockScreenEnabled")) == Some(1);
        let slideshow = user_dword(w!(r"Software\Microsoft\Windows\CurrentVersion\Lock Screen"), w!("SlideshowEnabled")) == Some(1);
        let current = lock_screen_file();
        if spotlight || slideshow || current.is_none() {
            if !std::mem::replace(&mut *LOCK_LEFT_ALONE.lock().unwrap(), true) {
                crate::alog!("afterglow: system wallpaper: the lock screen is Windows spotlight, a slideshow or not a picture; left alone");
            }
            return;
        }
        let current = current.unwrap_or_default();
        // ours already (left by a crash whose backup went missing): nothing
        // of the user's to keep
        if !is_ours(&current, dir) {
            if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&backup, &current)) {
                crate::alog!("afterglow: system wallpaper: could not back up the lock screen ({e}); left alone");
                return;
            }
        }
    }
    if let Err(e) = set_lock_file(&picture.to_string_lossy()) {
        crate::alog!("afterglow: system wallpaper: Windows refused the lock screen picture ({e})");
    }
}

/// On quit: the user's lock screen picture back
fn restore_lock_screen(dir: &std::path::Path) {
    let backup = dir.join("lockscreen-backup.txt");
    let Ok(path) = std::fs::read_to_string(&backup) else { return };
    match set_lock_file(path.trim()) {
        Ok(()) => crate::alog!("afterglow: system wallpaper: your lock screen put back"),
        // the picture itself is gone: nothing to put back
        Err(e) if !std::path::Path::new(path.trim()).exists() => crate::alog!("afterglow: system wallpaper: your lock screen picture no longer exists ({e})"),
        Err(e) => {
            crate::alog!("afterglow: system wallpaper: could not put your lock screen back ({e}); trying again at the next quit");
            return;
        }
    }
    let _ = std::fs::remove_file(backup);
}

/// The file the lock screen picture was set from (None for spotlight or
/// Windows' own default, which aren't files we could set again)
fn lock_screen_file() -> Option<String> {
    use windows::Foundation::Uri;
    use windows::System::UserProfile::LockScreen;
    let uri = LockScreen::OriginalImageFile().ok()?;
    if uri.SchemeName().ok()?.to_string() != "file" {
        return None;
    }
    // file:///C:/Users/... -> C:\Users\...
    let raw = uri.AbsoluteUri().ok()?.to_string();
    let rest = raw.strip_prefix("file:///")?;
    let path = Uri::UnescapeComponent(&windows::core::HSTRING::from(rest)).ok()?.to_string().replace('/', "\\");
    std::path::Path::new(&path).exists().then_some(path)
}

fn set_lock_file(path: &str) -> windows::core::Result<()> {
    use windows::Storage::StorageFile;
    use windows::System::UserProfile::LockScreen;
    let file = StorageFile::GetFileFromPathAsync(&windows::core::HSTRING::from(path))?.get()?;
    LockScreen::SetImageFileAsync(&file)?.get()
}

/// A number from the user's registry
fn user_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut c_void), Some(&mut size)).is_ok().then_some(value) }
}

/// The desktop picture for all monitors, as Settings last set it
fn desktop_picture() -> Option<String> {
    let mut path = [0u16; 260];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr() as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..n]))
}

/// Re-applies the current desktop wallpaper so Explorer repaints it.
/// (Same image, not saved to the user's settings.)
fn repaint_desktop() {
    unsafe {
        let mut path = [0u16; 260];
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(path.as_mut_ptr() as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
    }
}

/// Windows' own "do not disturb" signal: a fullscreen app, a DirectX game or
/// presentation mode is running.
pub fn fullscreen_app_in_front() -> bool {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE,
        Err(_) => false,
    }
}

pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // ACLineStatus: 0 = on battery, 1 = plugged in, 255 = unknown (desktops)
    unsafe { GetSystemPowerStatus(&mut status).is_ok() && status.ACLineStatus == 0 }
}

pub fn has_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // BatteryFlag: 128 = no battery, 255 = unknown (then say there is one)
    unsafe { GetSystemPowerStatus(&mut status).is_err() || status.BatteryFlag == 255 || status.BatteryFlag & 128 == 0 }
}

/// CPU time used so far by AfterGlow and its webview processes (they're our
/// child processes). A child must be younger than its parent: Windows reuses
/// process ids, so an older one only looks like ours.
pub fn cpu_seconds() -> Option<f64> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64; // 100 ns
    // when a process started, and the CPU time it has used
    let times = |pid: u32| -> Option<(u64, u64)> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let (mut start, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            let ok = GetProcessTimes(process, &mut start, &mut exit, &mut kernel, &mut user).is_ok();
            let _ = CloseHandle(process);
            ok.then(|| (ticks(start), ticks(kernel) + ticks(user)))
        }
    };
    let mut all: Vec<(u32, u32)> = Vec::new(); // (pid, parent)
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            all.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    let me = unsafe { GetCurrentProcessId() };
    let (start, mut total) = times(me)?;
    let mut ours = vec![(me, start)];
    let mut i = 0;
    while i < ours.len() {
        let (parent, born) = ours[i];
        for &(pid, p) in &all {
            if p == parent && pid != parent && !ours.iter().any(|(o, _)| *o == pid) {
                if let Some((start, used)) = times(pid) {
                    if start >= born {
                        ours.push((pid, start));
                        total += used;
                    }
                }
            }
        }
        i += 1;
    }
    Some(total as f64 / 1e7)
}

// ---- which monitors are covered by app windows ----
//
// For each monitor (physical px, as Tauri reports them), whether app windows
// hide its desktop: a 12 x 12 grid of points across the monitor, covered when
// at least 95% of them fall inside some visible window. A single maximized
// window does it, and so do two windows snapped side by side.
// Ignored: minimized and cloaked windows (other virtual desktops, suspended
// UWP apps), our own windows, the desktop and taskbars, tool windows and
// click-through overlays (game and recording overlays span the screen but
// are see-through).

pub fn covered(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    let mut rects: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect_window), LPARAM(&mut rects as *mut Vec<RECT> as isize));
    }
    screens
        .iter()
        .map(|&(x, y, w, h, _scale)| {
            const N: i32 = 12;
            let mut hit = 0;
            for i in 0..N {
                for j in 0..N {
                    let px = x + ((2 * i + 1) * w as i32) / (2 * N);
                    let py = y + ((2 * j + 1) * h as i32) / (2 * N);
                    if rects.iter().any(|r| px >= r.left && px < r.right && py >= r.top && py < r.bottom) {
                        hit += 1;
                    }
                }
            }
            hit * 100 >= N * N * 95
        })
        .collect()
}

unsafe extern "system" fn collect_window(hwnd: HWND, out: LPARAM) -> BOOL {
    unsafe {
        let rects = &mut *(out.0 as *mut Vec<RECT>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0) != 0 {
            return true.into();
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4).is_ok() && cloaked != 0 {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return true.into();
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return true.into();
        }
        // the visible frame (without the invisible resize borders)
        let mut r = RECT::default();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32).is_ok()
            && r.right > r.left
            && r.bottom > r.top
        {
            rects.push(r);
        }
    }
    true.into()
}

// ---- Do Not Disturb ----

/// Windows' Do Not Disturb (Focus assist on Windows 10): notifications are
/// held back. Read from the setting Windows itself flips
/// (Notifications\Settings NOC_GLOBAL_SETTING_TOASTS_ENABLED = 0), or the
/// shell's "quiet time" state.
pub fn do_not_disturb() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use windows::Win32::UI::Shell::QUNS_QUIET_TIME;
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let toasts_off = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"),
            w!("NOC_GLOBAL_SETTING_TOASTS_ENABLED"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
        .is_ok()
            && value == 0
    };
    toasts_off || matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_QUIET_TIME)
}

// ---- the taskbar icon ----

/// Give a window the big icon the taskbar shows. Tauri only sets the small
/// (title bar) icon, so the Settings window's taskbar button was blank. The
/// app icon is in the exe's resources (tauri-build embeds icon.ico as
/// resource 32512).
pub fn set_taskbar_icon(window: &tauri::WebviewWindow) {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{LoadImageW, SendMessageW, ICON_BIG, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CYICON, WM_SETICON};
    let Ok(raw) = window.hwnd() else { return };
    let hwnd = HWND(raw.0);
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let icon = LoadImageW(
            Some(module.into()),
            PCWSTR(32512 as *const u16), // MAKEINTRESOURCE(32512)
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_DEFAULTCOLOR,
        );
        if let Ok(icon) = icon {
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

// ---- away ----

/// Seconds since the last keyboard or mouse input (signals.rs uses it to
/// tell whether you're at the computer)
pub fn idle_seconds() -> f64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0.0;
        }
        GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0
    }
}

/// Is a Ctrl key held right now? (hover corners that fire only with Ctrl)
pub fn ctrl_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
    // the top bit: the key is down now
    unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

/// Is the desktop itself under this point (physical px), not a window, the
/// taskbar or a menu? Hover corners, lanterns and the wallpaper's hover only
/// hear the cursor there: a browser's menu in a screen corner used to fire
/// the corner behind it. The desktop's windows are Progman and WorkerW (our
/// wallpaper windows and the icons are children of one of them).
pub fn desktop_at(x: f64, y: f64) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    unsafe {
        let hit = WindowFromPoint(POINT { x: x.round() as i32, y: y.round() as i32 });
        if hit.is_invalid() {
            return false;
        }
        let root = GetAncestor(hit, GA_ROOT);
        let mut name = [0u16; 32];
        let n = GetClassNameW(if root.is_invalid() { hit } else { root }, &mut name) as usize;
        let class = String::from_utf16_lossy(&name[..n]);
        class == "Progman" || class == "WorkerW"
    }
}

/// Is one of the desktop's icons under this point (physical px)? The icons
/// are a list in Explorer's own window, which counts as the desktop
/// (`desktop_at`), so the list is asked through accessibility what is at the
/// point: an icon is one of its items, the empty desktop is the list
/// itself. False when it can't be asked.
pub fn desktop_icon_at(x: f64, y: f64) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Variant::{VARIANT, VT_I4};
    use windows::Win32::UI::Accessibility::{AccessibleObjectFromPoint, IAccessible, ROLE_SYSTEM_LISTITEM};

    // accessibility answers through COM: once for each thread that asks
    thread_local! {
        static COM: () = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        };
    }
    COM.with(|_| {});
    unsafe {
        let mut found: Option<IAccessible> = None;
        let mut child = VARIANT::default();
        if AccessibleObjectFromPoint(POINT { x: x.round() as i32, y: y.round() as i32 }, &mut found, &mut child).is_err() {
            return false;
        }
        let Some(found) = found else { return false };
        let Ok(role) = found.get_accRole(&child) else { return false };
        let role = &role.Anonymous.Anonymous;
        role.vt == VT_I4 && role.Anonymous.lVal as u32 == ROLE_SYSTEM_LISTITEM
    }
}

// ---- keep awake (awake.rs) ----

/// Keep the computer (and the screen) from going to sleep, or let it. Windows
/// lists the request under `powercfg /requests` and drops it when we end.
pub fn keep_awake(system: bool, screen: bool) -> Result<(), String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::{PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest};
    use windows::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};

    // the request (a HANDLE as a number, so it can sit in a static; 0: not
    // made yet), and what's set on it
    static REQUEST: std::sync::Mutex<(isize, bool, bool)> = std::sync::Mutex::new((0, false, false));
    let mut r = REQUEST.lock().unwrap();
    if (r.1, r.2) == (system, screen) {
        return Ok(());
    }
    unsafe {
        if r.0 == 0 {
            let mut why: Vec<u16> = "AfterGlow: keep awake\0".encode_utf16().collect();
            let context = REASON_CONTEXT {
                Version: 0, // POWER_REQUEST_CONTEXT_VERSION
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(why.as_mut_ptr()) },
            };
            r.0 = PowerCreateRequest(&context).map_err(|e| e.to_string())?.0 as isize;
        }
        let handle = HANDLE(r.0 as *mut c_void);
        let change = |on: bool, kind| if on { PowerSetRequest(handle, kind) } else { PowerClearRequest(handle, kind) };
        if r.1 != system {
            change(system, PowerRequestSystemRequired).map_err(|e| e.to_string())?;
            r.1 = system;
        }
        if r.2 != screen {
            change(screen, PowerRequestDisplayRequired).map_err(|e| e.to_string())?;
            r.2 = screen;
        }
    }
    Ok(())
}

/// The programs running now, one entry per program file, without us
pub fn running_apps() -> Vec<crate::awake::RunningApp> {
    use crate::awake::RunningApp;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let mut windowed: Vec<u32> = Vec::new();
    let mut front = 0u32;
    let mut out: Vec<RunningApp> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect_window_pid), LPARAM(&mut windowed as *mut _ as isize));
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front));
        let me = GetCurrentProcessId();
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let file = String::from_utf16_lossy(&entry.szExeFile[..len]);
            let id = file.to_lowercase();
            let pid = entry.th32ProcessID;
            // without .exe: the kernel's own ("System", "Registry");
            // ApplicationFrameHost owns the windows of every Store app
            if pid != me && id.ends_with(".exe") && id != "applicationframehost.exe" {
                let (w, f) = (windowed.contains(&pid), front != 0 && pid == front);
                match out.iter_mut().find(|a| a.id == id) {
                    Some(a) => {
                        a.windowed |= w;
                        a.front |= f;
                    }
                    None => out.push(RunningApp { name: file[..file.len() - 4].to_string(), id, windowed: w, front: f }),
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// EnumWindows callback: the owner of every visible window with a title
unsafe extern "system" fn collect_window_pid(hwnd: HWND, out: LPARAM) -> BOOL {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW;
    unsafe {
        let pids = &mut *(out.0 as *mut Vec<u32>);
        let tool = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if IsWindowVisible(hwnd).as_bool() && !tool && GetWindowTextLengthW(hwnd) > 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            pids.push(pid);
        }
    }
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows itself says is being kept awake (ES_* bits): (system, screen)
    fn execution_state() -> (bool, bool) {
        use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};
        let mut state = 0u32;
        let status = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(&mut state as *mut u32 as *mut c_void), 4) };
        assert_eq!(status.0, 0);
        (state & 1 != 0, state & 2 != 0)
    }

    /// On this PC: `cargo test --lib live_desktop_icon_at -- --ignored --nocapture`
    /// Says whether the cursor is on a desktop icon right now, and how long
    /// asking takes (put the cursor on an icon, then on empty desktop).
    #[test]
    #[ignore]
    fn live_desktop_icon_at() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p).unwrap() };
        let (x, y) = (p.x as f64, p.y as f64);
        let t = std::time::Instant::now();
        let mut icon = false;
        for _ in 0..100 {
            icon = desktop_icon_at(x, y);
        }
        println!("cursor ({}, {}) desktop: {} icon: {icon} ({:.2} ms a look)", p.x, p.y, desktop_at(x, y), t.elapsed().as_secs_f64() * 10.0);
        // a map of the screen's top-left corner, a character for every 8 px:
        // # an icon, . the desktop, a space something else
        for row in 0..40 {
            let line: String = (0..60).map(|col| {
                let (x, y) = (col as f64 * 8.0 + 4.0, row as f64 * 8.0 + 4.0);
                if !desktop_at(x, y) { ' ' } else if desktop_icon_at(x, y) { '#' } else { '.' }
            }).collect();
            println!("{line}");
        }
    }

    /// On this PC: `cargo test --lib live_desktop_at -- --ignored --nocapture`
    /// The taskbar's corner is never the desktop; the cursor's spot is
    /// printed (hover it over the desktop, then a window, and run again).
    #[test]
    #[ignore]
    fn live_desktop_at() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SM_CXSCREEN, SM_CYSCREEN};
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let taskbar = desktop_at((w - 5) as f64, (h - 5) as f64);
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p).unwrap() };
        println!("taskbar corner desktop: {taskbar}; cursor ({}, {}) desktop: {}", p.x, p.y, desktop_at(p.x as f64, p.y as f64));
        assert!(!taskbar);

        // the icons' list (what the cursor hits over the bare desktop) and our
        // wallpaper layer both have Progman or WorkerW as their top window
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
        let mut found = HWND::default();
        unsafe extern "system" fn icons(top: HWND, out: LPARAM) -> BOOL {
            unsafe {
                if let Ok(view) = FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
                    if let Ok(list) = FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null()) {
                        *(out.0 as *mut HWND) = list;
                    }
                }
            }
            true.into()
        }
        unsafe {
            let _ = EnumWindows(Some(icons), LPARAM(&mut found as *mut HWND as isize));
            let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap();
            if found.is_invalid() {
                if let Ok(view) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
                    found = FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null()).unwrap_or_default();
                }
            }
            assert!(!found.is_invalid(), "no desktop icon list");
            let mut name = [0u16; 32];
            let n = GetClassNameW(GetAncestor(found, GA_ROOT), &mut name) as usize;
            let class = String::from_utf16_lossy(&name[..n]);
            println!("icon list's top window: {class}");
            assert!(class == "Progman" || class == "WorkerW");
            let layer = wallpaper_layer().unwrap();
            let n = GetClassNameW(GetAncestor(layer, GA_ROOT), &mut name) as usize;
            println!("wallpaper layer's top window: {}", String::from_utf16_lossy(&name[..n]));
        }
    }

    /// On this PC: `cargo test --lib live_awake -- --ignored --nocapture`
    /// (other programs' requests show too, so quit video players first)
    #[test]
    #[ignore]
    fn live_awake() {
        println!("before: {:?}", execution_state());
        keep_awake(true, false).unwrap();
        println!("system: {:?}", execution_state());
        keep_awake(true, true).unwrap();
        println!("system + screen: {:?}", execution_state());
        keep_awake(false, false).unwrap();
        println!("released: {:?}", execution_state());
        let t = std::time::Instant::now();
        let apps = running_apps();
        println!("{} programs in {:?}, {} with windows", apps.len(), t.elapsed(), apps.iter().filter(|a| a.windowed).count());
        println!("something in front: {}", apps.iter().any(|a| a.front));

        // a program starting and ending is noticed
        let has = || running_apps().iter().any(|a| a.id == "ping.exe");
        let already = has();
        let mut child = std::process::Command::new("ping").args(["-n", "20", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        println!("ping.exe before {already}, started {}", has());
        child.kill().unwrap();
        child.wait().unwrap();
        println!("ended {}", has());
    }
}
