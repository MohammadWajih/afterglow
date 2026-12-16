// Windows: what the screensaver (screensaver.rs) needs from the system.
//
//   lock_screen()            lock the PC (the screensaver's "lock when it ends")
//   mic_or_camera_in_use()   an app is using the microphone or the camera now
//                            (a call: don't start)
//   screen_held_on()         an app asks for the screen to stay on (a video, a
//                            call, keep awake)
//   hold_screen(on)          keep the screen on while the screensaver runs
//                            ("keep going"), apart from keep awake's request
//   screen_off()             the screens off now (its "let the screen sleep")
//   system_saver_running()   Windows' own desktop is in front (the lock screen,
//                            a UAC prompt, its own screensaver): ours keeps out
//   session_locked()         the PC is locked: ours ends
//   end_and_start_again()    give the screen back when the drawing hangs
//   own_desktop_in_front()   the desktop this process is on gets the input
//                            (AfterGlow.scr runs on Windows' screensaver desktop)
//   last_input()             when the last key, click or move was, and the cursor
//   real_pixels()            this process thinks in real pixels on every monitor
//   end_now()                end this process at once, whatever hangs
//   system_saver_minutes()   when Apple's screensaver starts (macOS only: None)
//
// and Windows' own screensaver setting, which makes Windows start AfterGlow.scr:
//   saver_setting()          what's set now (HKCU\Control Panel\Desktop)
//   set_saver(...)           AfterGlow.scr as the screensaver, after N seconds, locking or not
//   put_back_saver(...)      what was set before
//   policy_sets_saver()      a company policy decides the screensaver: ours is ignored

use std::ffi::c_void;

use serde::{Deserialize, Serialize};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
    RRF_RT_REG_QWORD, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_UPDATEINIFILE, SPI_SETSCREENSAVEACTIVE, SPI_SETSCREENSAVESECURE, SPI_SETSCREENSAVETIMEOUT,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Lock the PC now. False if Windows said no.
pub fn lock_screen() -> bool {
    unsafe { windows::Win32::System::Shutdown::LockWorkStation().is_ok() }
}

// ---- the microphone and camera ----

/// Windows keeps, per app, when it last started and stopped using the
/// microphone and the camera (Settings → Privacy shows "in use" from it). An
/// app using one now has a start time and no stop time.
pub fn mic_or_camera_in_use() -> bool {
    const BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
    ["microphone", "webcam"].iter().any(|what| {
        let key = format!(r"{BASE}\{what}");
        // Store apps are listed straight under it, desktop apps under NonPackaged
        subkeys(&key).iter().any(|app| app != "NonPackaged" && in_use(&format!(r"{key}\{app}")))
            || subkeys(&format!(r"{key}\NonPackaged")).iter().any(|app| in_use(&format!(r"{key}\NonPackaged\{app}")))
    })
}

fn in_use(key: &str) -> bool {
    let started = qword(key, "LastUsedTimeStart").unwrap_or(0);
    let stopped = qword(key, "LastUsedTimeStop").unwrap_or(1);
    started > 0 && stopped == 0
}

fn qword(key: &str, name: &str) -> Option<u64> {
    let (key, name) = (wide(key), wide(name));
    let mut value: u64 = 0;
    let mut size = 8u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_QWORD, None, Some(&mut value as *mut u64 as *mut c_void), Some(&mut size))
            .is_ok()
            .then_some(value)
    }
}

/// The names of a key's subkeys (HKCU)
fn subkeys(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let key = wide(key);
    let mut opened = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), None, KEY_READ, &mut opened).is_err() {
            return out;
        }
        for i in 0..512u32 {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(opened, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(opened);
    }
    out
}

/// Some app asks for the screen to stay on: a video playing, a call, keep
/// awake. Windows says that one does, not which (that takes an admin).
pub fn screen_held_on() -> bool {
    use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};
    const ES_DISPLAY_REQUIRED: u32 = 2;
    let mut state = 0u32;
    let status = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(&mut state as *mut u32 as *mut c_void), 4) };
    status.0 == 0 && state & ES_DISPLAY_REQUIRED != 0
}

/// Keep the screen on while the screensaver runs ("keep going"). A request
/// of its own, so it never clears keep awake's.
pub fn hold_screen(on: bool) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::{PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerSetRequest};
    use windows::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};
    static REQUEST: std::sync::Mutex<(isize, bool)> = std::sync::Mutex::new((0, false));
    let mut r = REQUEST.lock().unwrap();
    if r.1 == on {
        return;
    }
    unsafe {
        if r.0 == 0 {
            let mut why: Vec<u16> = wide("AfterGlow: screensaver");
            let context = REASON_CONTEXT { Version: 0, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING, Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(why.as_mut_ptr()) } };
            match PowerCreateRequest(&context) {
                Ok(h) => r.0 = h.0 as isize,
                Err(_) => return,
            }
        }
        let handle = HANDLE(r.0 as *mut c_void);
        let done = if on { PowerSetRequest(handle, PowerRequestDisplayRequired) } else { PowerClearRequest(handle, PowerRequestDisplayRequired) };
        if done.is_ok() {
            r.1 = on;
        }
    }
}

/// The screens off now (the screensaver's "let the screen sleep"); input turns them on
pub fn screen_off() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST, SC_MONITORPOWER, WM_SYSCOMMAND};
    unsafe {
        let _ = PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
    }
}

/// The PC is locked, or Windows has a desktop of its own in front: a password
/// or UAC prompt, or a screensaver of its own. (Both are asked: Windows 11's
/// lock screen is on the ordinary desktop until it asks for the password.) AfterGlow's screensaver doesn't
/// start then, and steps aside if it's running: its windows are on the user's
/// desktop and could neither be seen nor hear input from there.
pub fn system_saver_running() -> bool {
    session_locked() || system_desktop()
}

fn system_desktop() -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::StationsAndDesktops::{CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, UOI_NAME};
    unsafe {
        // the lock screen's desktop can't be opened by us at all
        let Ok(desk) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
        let mut name = [0u16; 64];
        let mut needed = 0u32;
        let ok = GetUserObjectInformationW(HANDLE(desk.0), UOI_NAME, Some(name.as_mut_ptr().cast()), (name.len() * 2) as u32, Some(&mut needed)).is_ok();
        let _ = CloseDesktop(desk);
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        ok && !String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case("default")
    }
}

/// Is the PC locked (or another user's session in front)? Unlike
/// system_saver_running, an admin prompt doesn't count.
pub fn session_locked() -> bool {
    use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SESSION};
    // WTS_SESSIONSTATE_LOCK (Windows 10 and 11; Windows 7 had the two the wrong way round)
    const LOCKED: i32 = 0;
    let mut out = PWSTR::null();
    let mut size = 0u32;
    unsafe {
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut out, &mut size).is_err() || out.is_null() {
            return false;
        }
        let locked = size as usize >= std::mem::size_of::<WTSINFOEXW>() && {
            let info = &*(out.0 as *const WTSINFOEXW);
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == LOCKED
        };
        WTSFreeMemory(out.0.cast());
        locked
    }
}

/// Is the desktop this thread is on the one you see? Asked of our own desktop's
/// handle: Windows' others can't always be opened.
pub fn own_desktop_in_front() -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    unsafe {
        let Ok(desk) = GetThreadDesktop(GetCurrentThreadId()) else { return true };
        let mut front = 0i32;
        let asked = GetUserObjectInformationW(HANDLE(desk.0), UOI_IO, Some((&mut front as *mut i32).cast()), 4, None);
        asked.is_err() || front != 0
    }
}

/// When the last input was (Windows' tick count) and where the cursor is
pub fn last_input() -> (u32, (i32, i32)) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let mut at = POINT::default();
    unsafe {
        let _ = GetLastInputInfo(&mut last);
        let _ = GetCursorPos(&mut at);
    }
    (last.dwTime, (at.x, at.y))
}

pub fn real_pixels() {
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// End this process at once, hanging threads and all
pub fn end_now() -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::abort()
}

/// End this process at once, hanging threads and all, and start AfterGlow
/// again a few seconds later (the new one would hand over to this one if it
/// started sooner)
pub fn end_and_start_again() {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new("cmd").raw_arg(format!("/c ping -n 4 127.0.0.1 >nul & start \"\" \"{}\"", exe.display())).creation_flags(CREATE_NO_WINDOW).spawn();
    }
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 1);
    }
}

pub fn system_saver_minutes() -> Option<u32> {
    None
}

/// Minutes without input before the power plan turns the screens off: on
/// battery, and plugged in (None: never; on battery only with a battery).
/// Read without an administrator, from the plan in use.
pub fn display_off_minutes() -> (Option<u32>, Option<u32>) {
    use windows::core::GUID;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex};
    // the "Display" group, and its "turn off display after" (seconds)
    const DISPLAY: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
    const OFF_AFTER: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
    let minutes = |secs: u32| (secs > 0).then(|| secs.div_ceil(60));
    unsafe {
        let mut scheme: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut scheme).is_err() || scheme.is_null() {
            return (None, None);
        }
        let (mut plugged, mut battery) = (0u32, 0u32);
        let plugged_ok = PowerReadACValueIndex(None, Some(scheme), Some(&DISPLAY), Some(&OFF_AFTER), &mut plugged).is_ok();
        let battery_ok = PowerReadDCValueIndex(None, Some(scheme), Some(&DISPLAY), Some(&OFF_AFTER), &mut battery) == 0;
        let _ = LocalFree(Some(HLOCAL(scheme as _)));
        let battery = if battery_ok && crate::platform::has_battery() { minutes(battery) } else { None };
        (battery, if plugged_ok { minutes(plugged) } else { None })
    }
}

/// Settings → screensaver's "open Windows' power settings"
pub fn open_power_settings() -> std::io::Result<()> {
    std::process::Command::new("explorer.exe").arg("ms-settings:powersleep").spawn().map(|_| ())
}

// ---- Windows' screensaver setting ----

const DESKTOP: PCWSTR = w!(r"Control Panel\Desktop");
const POLICY: PCWSTR = w!(r"Software\Policies\Microsoft\Windows\Control Panel\Desktop");

/// Windows' screensaver setting as it is in the registry (None: not there)
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SaverSetting {
    /// SCRNSAVE.EXE: the screensaver's path
    pub exe: Option<String>,
    /// ScreenSaveActive: "1" on, "0" off
    pub active: Option<String>,
    /// ScreenSaveTimeOut: seconds
    pub timeout: Option<String>,
    /// ScreenSaverIsSecure: "1" asks for the password on the way back
    pub secure: Option<String>,
}

fn text(root: HKEY, key: PCWSTR, name: &str) -> Option<String> {
    let name = wide(name);
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(root, key, PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size)).ok().ok()?;
    }
    let n = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn set_text(name: &str, value: Option<&str>) -> Result<(), String> {
    let n = wide(name);
    unsafe {
        match value {
            Some(v) => {
                let v = wide(v);
                RegSetKeyValueW(HKEY_CURRENT_USER, DESKTOP, PCWSTR(n.as_ptr()), REG_SZ.0, Some(v.as_ptr() as *const c_void), (v.len() * 2) as u32).ok().map_err(|e| format!("{name}: {e}"))
            }
            None => {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, DESKTOP, PCWSTR(n.as_ptr()));
                Ok(())
            }
        }
    }
}

pub fn saver_setting() -> SaverSetting {
    SaverSetting {
        exe: text(HKEY_CURRENT_USER, DESKTOP, "SCRNSAVE.EXE"),
        active: text(HKEY_CURRENT_USER, DESKTOP, "ScreenSaveActive"),
        timeout: text(HKEY_CURRENT_USER, DESKTOP, "ScreenSaveTimeOut"),
        secure: text(HKEY_CURRENT_USER, DESKTOP, "ScreenSaverIsSecure"),
    }
}

/// A company policy (Group Policy, for the user or the whole PC) sets the
/// screensaver, its timeout or whether it's on: then Windows ignores ours.
pub fn policy_sets_saver() -> bool {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|&root| ["SCRNSAVE.EXE", "ScreenSaveActive", "ScreenSaveTimeOut"].iter().any(|v| text(root, POLICY, v).is_some()))
}

/// The short (8.3) form of a path, which Windows starts without trouble even
/// with spaces in it (falls back to the path as it is)
fn short_path(path: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    let long = wide(path);
    let mut buf = [0u16; 1024];
    let n = unsafe { GetShortPathNameW(PCWSTR(long.as_ptr()), Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() { path.to_string() } else { String::from_utf16_lossy(&buf[..n]) }
}

/// Make `scr` Windows' screensaver, starting after `seconds`, locking on the
/// way back or not. Windows hears it at once.
pub fn set_saver(scr: &std::path::Path, seconds: u32, secure: bool) -> Result<(), String> {
    set_text("SCRNSAVE.EXE", Some(&short_path(&scr.to_string_lossy())))?;
    apply(&SaverSetting { exe: None, active: Some("1".into()), timeout: Some(seconds.to_string()), secure: Some(if secure { "1" } else { "0" }.into()) });
    Ok(())
}

/// Put back what was set before AfterGlow (values that weren't there are taken away again)
pub fn put_back_saver(before: &SaverSetting) {
    let _ = set_text("SCRNSAVE.EXE", before.exe.as_deref());
    let _ = set_text("ScreenSaveTimeOut", before.timeout.as_deref());
    let _ = set_text("ScreenSaverIsSecure", before.secure.as_deref());
    apply(&SaverSetting { exe: None, active: Some(before.active.clone().unwrap_or_else(|| "0".into())), timeout: before.timeout.clone(), secure: before.secure.clone() });
    if before.active.is_none() {
        let _ = set_text("ScreenSaveActive", None);
    }
}

/// On, timeout and lock through SystemParametersInfo, which saves them (and
/// sets them at once). Every app is told once afterwards, without waiting on
/// any: SPIF_SENDCHANGE told them for each value and waited for every window
/// to answer, a second or more each on a PC with many apps open, and Settings
/// froze meanwhile.
fn apply(s: &SaverSetting) {
    let flags = SPIF_UPDATEINIFILE;
    unsafe {
        if let Some(t) = s.timeout.as_deref().and_then(|t| t.parse::<u32>().ok()) {
            let _ = SystemParametersInfoW(SPI_SETSCREENSAVETIMEOUT, t, None, flags);
        }
        if let Some(secure) = &s.secure {
            let _ = SystemParametersInfoW(SPI_SETSCREENSAVESECURE, (secure == "1") as u32, None, flags);
        }
        if let Some(active) = &s.active {
            let _ = SystemParametersInfoW(SPI_SETSCREENSAVEACTIVE, (active == "1") as u32, None, flags);
        }
    }
    std::thread::spawn(|| unsafe {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(SPI_SETSCREENSAVETIMEOUT.0 as usize), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's set on this PC, and whether a policy decides it (prints only)
    #[test]
    #[ignore]
    fn live_screen_held_on() {
        println!("held before: {}", screen_held_on());
        hold_screen(true);
        println!("while we hold it: {}", screen_held_on());
        hold_screen(false);
        println!("released: {}", screen_held_on());
    }

    #[test]
    #[ignore]
    fn live_system_desktop() {
        println!("locked: {}", session_locked());
        println!("Windows' own desktop in front: {}", system_desktop());
    }

    #[test]
    #[ignore]
    fn live_saver_setting() {
        println!("setting: {:?}", saver_setting());
        println!("policy sets it: {}", policy_sets_saver());
        println!("mic or camera in use: {}", mic_or_camera_in_use());
    }
}
