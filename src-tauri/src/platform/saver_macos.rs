// macOS: what the screensaver (screensaver.rs) needs from the system. On a
// Mac AfterGlow is the screensaver itself (no .saver: a screensaver plugin
// can't be made without Apple's paid signing), so it keeps its own timer and
// asks:
//
//   lock_screen()            lock the Mac (SACLockScreenImmediate in the
//                            private login.framework, as the menu bar's
//                            "Lock Screen" does; else the screen goes to sleep,
//                            which locks when "require password" is immediate)
//   mic_or_camera_in_use()   the default microphone is in use by some app (a
//                            call). The camera has no public "in use" flag:
//                            not looked at.
//   screen_held_on()         an app asks for the screen to stay on (a video, a
//                            call, keep awake): IOPMCopyAssertionsStatus
//   hold_screen(on)          keep the screen on while the screensaver runs
//   screen_off()             the screens to sleep now
//   system_saver_running()   Apple's own screensaver or the lock screen is up
//                            (then ours steps aside)
//   session_locked()         the Mac is locked
//   system_saver_minutes()   when Apple's starts (0 / None: never)
//   display_off_minutes()    when macOS turns the screen off by itself

use std::ffi::{c_char, c_void, CString};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, c_str: *const c_char, encoding: u32) -> CFStringRef;
    fn CFDictionaryGetValue(dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFRelease(cf: CFTypeRef);
    fn CFBooleanGetValue(b: *const c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsStatus(out: *mut CFDictionaryRef) -> i32;
    fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(object: u32, address: *const PropertyAddress, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

/// A four-letter code as CoreAudio spells its constants
const fn code(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

struct CfStr(CFStringRef);
impl CfStr {
    fn new(s: &str) -> CfStr {
        let c = CString::new(s).unwrap_or_default();
        CfStr(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), 0x0800_0100) })
    }
}
impl Drop for CfStr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

pub fn lock_screen() -> bool {
    unsafe {
        let path = c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
        let lib = dlopen(path.as_ptr(), 1);
        if !lib.is_null() {
            let f = dlsym(lib, c"SACLockScreenImmediate".as_ptr());
            if !f.is_null() {
                let lock: extern "C" fn() -> i32 = std::mem::transmute(f);
                if lock() == 0 {
                    return true;
                }
            }
        }
    }
    // the screen to sleep: locks when the Mac asks for the password at once
    std::process::Command::new("/usr/bin/pmset").arg("displaysleepnow").status().is_ok_and(|s| s.success())
}

pub fn mic_or_camera_in_use() -> bool {
    const SYSTEM: u32 = 1;
    const GLOBAL: u32 = code(b"glob");
    let mut device: u32 = 0;
    let mut size = 4u32;
    let input = PropertyAddress { selector: code(b"dIn "), scope: GLOBAL, element: 0 };
    unsafe {
        if AudioObjectGetPropertyData(SYSTEM, &input, 0, std::ptr::null(), &mut size, &mut device as *mut u32 as *mut c_void) != 0 || device == 0 {
            return false;
        }
        let mut running: u32 = 0;
        let mut size = 4u32;
        let somewhere = PropertyAddress { selector: code(b"gone"), scope: GLOBAL, element: 0 };
        AudioObjectGetPropertyData(device, &somewhere, 0, std::ptr::null(), &mut size, &mut running as *mut u32 as *mut c_void) == 0 && running != 0
    }
}

pub fn screen_held_on() -> bool {
    let mut status: CFDictionaryRef = std::ptr::null();
    unsafe {
        if IOPMCopyAssertionsStatus(&mut status) != 0 || status.is_null() {
            return false;
        }
        let held = ["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"].iter().any(|k| {
            let key = CfStr::new(k);
            let n = CFDictionaryGetValue(status, key.0);
            let mut v: i32 = 0;
            // 3 = kCFNumberSInt32Type
            !n.is_null() && CFNumberGetValue(n, 3, &mut v as *mut i32 as *mut c_void) && v > 0
        });
        CFRelease(status);
        held
    }
}

pub fn hold_screen(on: bool) {
    static HELD: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);
    let mut held = HELD.lock().unwrap();
    if on == held.is_some() {
        return;
    }
    if let Some(id) = held.take() {
        unsafe { IOPMAssertionRelease(id) };
        return;
    }
    let (kind, name) = (CfStr::new("PreventUserIdleDisplaySleep"), CfStr::new("AfterGlow: screensaver"));
    let mut id = 0u32;
    if unsafe { IOPMAssertionCreateWithName(kind.0, 255, name.0, &mut id) } == 0 {
        *held = Some(id);
    }
}

/// The screens to sleep now (the screensaver's "let the screen sleep")
pub fn screen_off() {
    let _ = std::process::Command::new("/usr/bin/pmset").arg("displaysleepnow").status();
}

/// The Mac is locked (its lock screen is in front)
pub fn session_locked() -> bool {
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            return false; // no window server session: nobody's desktop
        }
        let key = CfStr::new("CGSSessionScreenIsLocked");
        let v = CFDictionaryGetValue(session, key.0);
        // a CFBoolean, there only while it's locked
        let locked = !v.is_null() && CFBooleanGetValue(v);
        CFRelease(session);
        locked
    }
}

/// End at once and start again. (Not needed on a Mac so far: wall_macos.rs
/// has no watchdog, its windows let every event through.)
pub fn end_and_start_again() {
    std::process::exit(1);
}

pub fn system_saver_running() -> bool {
    session_locked() || super::running_apps().iter().any(|a| a.id == "com.apple.ScreenSaver.Engine" || a.name == "ScreenSaverEngine")
}

/// Minutes before Apple's screensaver starts (None: never)
pub fn system_saver_minutes() -> Option<u32> {
    let out = std::process::Command::new("/usr/bin/defaults").args(["-currentHost", "read", "com.apple.screensaver", "idleTime"]).output().ok()?;
    if !out.status.success() {
        // never set: macOS's default, 20 minutes on recent versions
        return Some(20);
    }
    let secs: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    (secs > 0).then_some(secs.div_ceil(60))
}

/// Windows only: a company policy that decides the screensaver. Never on a Mac.
pub fn policy_sets_saver() -> bool {
    false
}

/// Minutes without input before macOS turns the screen off: on battery, and
/// on the charger (None: never, or a Mac without a battery)
pub fn display_off_minutes() -> (Option<u32>, Option<u32>) {
    let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "custom"]).output();
    out.map_or((None, None), |o| display_off_of(&String::from_utf8_lossy(&o.stdout)))
}

/// What `pmset -g custom` says: a heading for each power source, its settings under it
fn display_off_of(text: &str) -> (Option<u32>, Option<u32>) {
    let (mut battery, mut power) = (None, None);
    let mut on_battery = false;
    for line in text.lines() {
        if line.ends_with(':') {
            on_battery = line.starts_with("Battery");
        } else if let Some(v) = line.trim().strip_prefix("displaysleep") {
            let minutes = v.split_whitespace().next().and_then(|n| n.parse().ok()).filter(|&n: &u32| n > 0);
            *(if on_battery { &mut battery } else { &mut power }) = minutes;
        }
    }
    (battery, power)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_the_screen_goes_off_on_battery_and_on_the_charger() {
        let both = "Battery Power:\n Sleep On Power Button 1\n displaysleep         2\n sleep                1\nAC Power:\n displaysleep         10\n disksleep            10\n";
        assert_eq!(display_off_of(both), (Some(2), Some(10)));
        // never, and a Mac mini: no battery
        assert_eq!(display_off_of("AC Power:\n displaysleep         0\n"), (None, None));
        assert_eq!(display_off_of("AC Power:\n displaysleep         15 (sleep prevented by caffeinate)\n"), (None, Some(15)));
        assert_eq!(display_off_of(""), (None, None));
    }

    #[test]
    fn four_letter_codes() {
        assert_eq!(code(b"glob"), 0x676c_6f62);
    }

    /// What this Mac says now (prints only)
    #[test]
    #[ignore]
    fn live_saver() {
        println!("mic in use: {}", mic_or_camera_in_use());
        println!("screen held on: {}", screen_held_on());
        println!("locked: {}", session_locked());
        println!("Apple's screensaver after: {:?} min", system_saver_minutes());
    }
}
