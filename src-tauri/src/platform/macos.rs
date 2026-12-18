// macOS: the desktop around the walls (the walls' own windows are native:
// native/src/wall_macos.rs), the pause rules, and the menu.

use objc2::msg_send;
use objc2::runtime::AnyObject;

// ---- the app's own menu opening and closing ----
//
// AppKit posts these notifications around every menu this app shows. The
// local CFNotificationCenter is the same centre as AppKit's, and takes a
// plain C callback (no Objective-C class needed).
type NotificationCallback = extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const c_void, *const c_void);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFNotificationCenterGetLocalCenter() -> *mut c_void;
    fn CFNotificationCenterAddObserver(center: *mut c_void, observer: *const c_void, callback: NotificationCallback, name: CFTypeRef, object: *const c_void, behavior: isize);
}

static ON_MENU: std::sync::OnceLock<fn(bool)> = std::sync::OnceLock::new();

/// Call `f(true)` when one of our menus opens and `f(false)` when it closes
/// (on the main thread). Call once, from the main thread.
pub fn watch_menus(f: fn(bool)) {
    extern "C" fn opened(_: *mut c_void, _: *mut c_void, _: *const c_void, _: *const c_void, _: *const c_void) {
        if let Some(f) = ON_MENU.get() {
            f(true);
        }
    }
    extern "C" fn closed(_: *mut c_void, _: *mut c_void, _: *const c_void, _: *const c_void, _: *const c_void) {
        if let Some(f) = ON_MENU.get() {
            f(false);
        }
    }
    const DELIVER_NOW: isize = 4; // CFNotificationSuspensionBehaviorDeliverImmediately
    let _ = ON_MENU.set(f);
    let begin = CfStr::new("NSMenuDidBeginTrackingNotification");
    let end = CfStr::new("NSMenuDidEndTrackingNotification");
    // an observer is told apart by its address; any stable one will do
    let me = &ON_MENU as *const _ as *const c_void;
    unsafe {
        let center = CFNotificationCenterGetLocalCenter();
        CFNotificationCenterAddObserver(center, me, opened, begin.0, std::ptr::null(), DELIVER_NOW);
        CFNotificationCenterAddObserver(center, me, closed, end.0, std::ptr::null(), DELIVER_NOW);
    }
}

// ---- the system wallpaper while AfterGlow runs (syswall.rs) ----
//
// Mission Control, the Space-switch slide and the lock screen draw macOS's
// own system wallpaper, never desktop-level windows like ours. So while
// AfterGlow runs, the system wallpaper is a still of the wallpaper showing
// (or plain black, by choice): the lock screen then shows AfterGlow's
// picture, not black.
//
// Restoring: the public API (desktopImageURLForScreen:) can't describe the
// dynamic / Aerial wallpapers of macOS 14+ (it gives a still placeholder), so
// setting it back that way would turn them into stills. Instead the wallpaper
// store (~/Library/Application Support/com.apple.wallpaper/Store/Index.plist,
// undocumented) is copied aside first and put back on quit, then
// WallpaperAgent is restarted to read it. Tested on macOS 26.6; if a future
// macOS moves the store, set_desktop does nothing rather than risk losing
// the user's wallpaper.
//
// The backup stays in AfterGlow's config folder until quit, so after a crash
// the next launch keeps the original backup instead of backing up our still.
// (A wallpaper picked in System Settings while AfterGlow runs is replaced by
// the backup on quit.)

static BACKUP: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
/// The pictures to show, each for screens of its size in pixels
static PICTURES: std::sync::Mutex<Vec<(u32, u32, String)>> = std::sync::Mutex::new(Vec::new());

/// At start: where the backup lives, so one left by a crash is put back on
/// quit even when nothing is set this time
pub fn init_desktop(dir: &std::path::Path) {
    let _ = BACKUP.set(dir.join("wallpaper-store-backup.plist"));
}

fn wallpaper_store() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let path = std::path::Path::new(&home).join("Library/Application Support/com.apple.wallpaper/Store/Index.plist");
    path.is_file().then_some(path)
}

/// Back up the system wallpaper (once) and show `pictures` on every display:
/// each display gets the one made for its size in pixels (or the first).
/// `dir` is AfterGlow's config folder. Main thread only (NSWorkspace).
pub fn set_desktop(dir: &std::path::Path, pictures: &[(u32, u32, std::path::PathBuf)]) {
    if pictures.is_empty() {
        return;
    }
    let Some(store) = wallpaper_store() else {
        crate::alog!("afterglow: no wallpaper store found; leaving the system wallpaper alone");
        return;
    };
    let backup = dir.join("wallpaper-store-backup.plist");
    if !backup.exists() {
        if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::copy(&store, &backup)) {
            crate::alog!("afterglow: could not back up the wallpaper ({e}); leaving it alone");
            return;
        }
    }
    let _ = BACKUP.set(backup);
    *PICTURES.lock().unwrap() = pictures.iter().map(|(w, h, p)| (*w, *h, p.to_string_lossy().into_owned())).collect();
    set_pictures(false);
    std::thread::spawn(on_every_space);
}

/// Held while the store is written, so quit's restore comes before or after a
/// change of ours, never in the middle
static STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// setDesktopImageURL only changes the Space you're on: Mission Control showed
/// the others with the wallpaper from before. So once macOS has written our
/// picture into its store, put it on every Space there, and have
/// WallpaperAgent read it again (as `restore_desktop` does). Blocks.
fn on_every_space() {
    let names = || -> Vec<String> { PICTURES.lock().unwrap().iter().filter_map(|p| p.2.rsplit('/').next().map(String::from)).collect() };
    let ours = names();
    // macOS writes the store a moment after it was asked
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _one = STORE.lock().unwrap();
        if ours.is_empty() || names() != ours {
            return; // quit, or another wallpaper by now
        }
        let Some(path) = wallpaper_store() else { return };
        let Ok(mut store) = plist::Value::from_file(&path) else { continue };
        match spread(&mut store, &ours) {
            None => continue, // not in there yet
            Some(0) => return,
            Some(n) => {
                // whole or not at all: written beside it, then moved over it
                let new = path.with_extension("afterglow");
                if let Err(e) = store.to_file_binary(&new).map_err(|e| e.to_string()).and_then(|_| std::fs::rename(&new, &path).map_err(|e| e.to_string())) {
                    crate::alog!("afterglow: system wallpaper: the other desktops keep theirs until you visit them ({e})");
                    let _ = std::fs::remove_file(&new);
                    return;
                }
                let _ = std::process::Command::new("/usr/bin/killall").arg("WallpaperAgent").status();
                crate::alog!("afterglow: system wallpaper: on every desktop ({n} places)");
                return;
            }
        }
    }
}

/// In the wallpaper store: put the picture of ours that a display shows on
/// every Space of that display, and everywhere no display is named. `ours`:
/// our pictures' file names. How many places changed; None: not all of ours are in there.
fn spread(store: &mut plist::Value, ours: &[String]) -> Option<usize> {
    // a "Desktop" entry names its picture inside a plist of its own, as bytes
    fn shows(desktop: &plist::Value, ours: &[String]) -> bool {
        let file = desktop.as_dictionary().and_then(|d| d.get("Content")?.as_dictionary()?.get("Choices")?.as_array()?.first()?.as_dictionary()?.get("Configuration")?.as_data());
        file.is_some_and(|f| ours.iter().any(|o| f.windows(o.len()).any(|w| w == o.as_bytes())))
    }
    // every dictionary with a "Desktop", and the display it is for (the key it has under "Displays")
    fn each(v: &mut plist::Value, display: Option<&str>, f: &mut dyn FnMut(Option<&str>, &mut plist::Value)) {
        let Some(d) = v.as_dictionary_mut() else { return };
        if let Some(desktop) = d.get_mut("Desktop") {
            f(display, desktop);
        }
        for (key, inner) in d.iter_mut().filter(|(k, _)| *k != "Desktop" && *k != "Idle") {
            if key == "Displays" {
                for (name, one) in inner.as_dictionary_mut().into_iter().flat_map(|d| d.iter_mut()) {
                    each(one, Some(name), f);
                }
            } else {
                each(inner, display, f);
            }
        }
    }
    let mut found: Vec<(Option<String>, plist::Value)> = Vec::new();
    each(store, None, &mut |display, desktop| {
        if shows(desktop, ours) {
            found.push((display.map(String::from), desktop.clone()));
        }
    });
    // (with two monitors macOS may have written only one's so far)
    if !ours.iter().all(|o| found.iter().any(|(_, p)| shows(p, std::slice::from_ref(o)))) {
        return None;
    }
    let any = found.first()?.1.clone();
    let mut changed = 0;
    each(store, None, &mut |display, desktop| {
        if !shows(desktop, ours) {
            *desktop = found.iter().find(|(d, _)| display.is_some() && d.as_deref() == display).map_or(&any, |(_, p)| p).clone();
            changed += 1;
        }
    });
    Some(changed)
}

/// A Space made later, or one macOS gave another picture, gets ours when you
/// switch to it: the host calls this about once a second (main thread). (All
/// Spaces are in the one store, so the backup restores them all.)
pub fn keep_desktop() {
    set_pictures(true);
}

/// Set each display's picture; with `only_if_needed`, only where the
/// current picture is something else. Main thread only.
fn set_pictures(only_if_needed: bool) {
    use objc2::class;
    let pictures = PICTURES.lock().unwrap().clone();
    if pictures.is_empty() {
        return;
    }
    unsafe {
        let options: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if options.is_null() || workspace.is_null() || screens.is_null() {
            return;
        }
        let (workspace, screens) = (&*workspace, &*screens);
        let n: usize = msg_send![screens, count];
        for i in 0..n {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let frame: CGRect = msg_send![&*screen, frame];
            let scale: f64 = msg_send![&*screen, backingScaleFactor];
            let (w, h) = ((frame.size.width * scale).round() as u32, (frame.size.height * scale).round() as u32);
            let mine = &pictures.iter().find(|p| p.0 == w && p.1 == h).unwrap_or(&pictures[0]).2;
            if only_if_needed {
                // the current picture's file path, compared with ours
                let current: *mut AnyObject = msg_send![workspace, desktopImageURLForScreen: screen];
                if !current.is_null() {
                    let p: *mut AnyObject = msg_send![&*current, path];
                    if !p.is_null() {
                        let c: *const c_char = msg_send![&*p, UTF8String];
                        if !c.is_null() && std::ffi::CStr::from_ptr(c).to_string_lossy() == *mine {
                            continue;
                        }
                    }
                }
            }
            let Ok(path) = std::ffi::CString::new(mine.as_bytes()) else { continue };
            let ns_path: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: path.as_ptr()];
            let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: ns_path];
            if url.is_null() {
                continue;
            }
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let ok: bool = msg_send![workspace, setDesktopImageURL: url, forScreen: screen, options: options, error: &mut error];
            if !ok {
                crate::alog!("afterglow: could not set the system wallpaper on display {i}");
            }
        }
    }
}

/// On quit, or when AfterGlow should leave it alone: put the user's
/// wallpaper back (see set_desktop).
pub fn restore_desktop() {
    PICTURES.lock().unwrap().clear();
    let _one = STORE.lock().unwrap_or_else(|p| p.into_inner());
    let (Some(backup), Some(store)) = (BACKUP.get(), wallpaper_store()) else { return };
    if !backup.exists() {
        return;
    }
    match std::fs::copy(backup, &store) {
        Ok(_) => {
            // WallpaperAgent only reads the store when it starts; launchd
            // restarts it straight away
            let _ = std::process::Command::new("/usr/bin/killall").arg("WallpaperAgent").status();
            let _ = std::fs::remove_file(backup);
        }
        Err(e) => crate::alog!("afterglow: could not restore the wallpaper ({e}); the backup stays at {}", backup.display()),
    }
}


// ---- the pause rules (parity with Windows) ----
//
// macOS has no "fullscreen app" or "covered desktop" signal of its own, so
// both come from the list of on-screen windows that every app can read
// (CGWindowListCopyWindowInfo; no permission needed, as long as we only read
// window sizes and owners, not titles). Only ordinary app windows count
// (window layer 0): not the menu bar, the Dock, the desktop or overlays.
//
// Units: CoreGraphics measures in points with the origin at the top left of
// the main display, y down. Tauri gives monitors in physical pixels, so they
// are divided by each display's scale.
//
// These are C functions from Apple's frameworks, declared by hand below.

use std::ffi::{c_char, c_void};

type CFTypeRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFStringRef = *const c_void;
type CFNumberRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: CFNumberRef, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFStringGetCString(s: CFStringRef, buffer: *mut c_char, size: isize, encoding: u32) -> bool;
    fn CFRelease(cf: CFTypeRef);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGWindowLevelForKey(key: i32) -> i32;
    static kCGWindowLayer: CFStringRef;
    static kCGWindowBounds: CFStringRef;
    static kCGWindowOwnerPID: CFStringRef;
    static kCGWindowAlpha: CFStringRef;
    static kCGWindowOwnerName: CFStringRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSGetProvidingPowerSourceType(snapshot: CFTypeRef) -> CFStringRef;
}

const ON_SCREEN_ONLY: u32 = 1 << 0; // kCGWindowListOptionOnScreenOnly
const EXCLUDE_DESKTOP: u32 = 1 << 4; // kCGWindowListExcludeDesktopElements
const CF_NUMBER_SINT64: isize = 4; // kCFNumberSInt64Type
const CF_NUMBER_FLOAT64: isize = 6; // kCFNumberFloat64Type
const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
const DOCK_LEVEL_KEY: i32 = 7; // kCGDockWindowLevelKey
const MENU_LEVEL_KEY: i32 = 8; // kCGMainMenuWindowLevelKey
const CURSOR_LEVEL_KEY: i32 = 19; // kCGCursorWindowLevelKey

/// A number from a window's info dictionary (as f64), if present
unsafe fn info_number(info: CFDictionaryRef, key: CFStringRef, ty: isize) -> Option<f64> {
    unsafe {
        let v = CFDictionaryGetValue(info, key);
        if v.is_null() {
            return None;
        }
        if ty == CF_NUMBER_FLOAT64 {
            let mut f = 0f64;
            if CFNumberGetValue(v, ty, &mut f as *mut f64 as *mut c_void) { Some(f) } else { None }
        } else {
            let mut n = 0i64;
            if CFNumberGetValue(v, ty, &mut n as *mut i64 as *mut c_void) { Some(n as f64) } else { None }
        }
    }
}

/// The frames (in points) of other apps' ordinary, visible windows on screen
fn app_window_frames() -> Vec<CGRect> {
    app_windows().into_iter().map(|(_, r)| r).collect()
}

/// app_window_frames, each with its app's process id
fn app_windows() -> Vec<(i32, CGRect)> {
    let mut out = Vec::new();
    let me = std::process::id() as f64;
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
        if list.is_null() {
            return out;
        }
        for i in 0..CFArrayGetCount(list) {
            let info = CFArrayGetValueAtIndex(list, i);
            if info_number(info, kCGWindowLayer, CF_NUMBER_SINT64) != Some(0.0) {
                continue; // menu bar, Dock, overlays, our own desktop-level windows
            }
            let Some(pid) = info_number(info, kCGWindowOwnerPID, CF_NUMBER_SINT64).filter(|&pid| pid != me) else { continue };
            if info_number(info, kCGWindowAlpha, CF_NUMBER_FLOAT64).unwrap_or(1.0) < 0.1 {
                continue; // invisible
            }
            let bounds = CFDictionaryGetValue(info, kCGWindowBounds);
            let mut r = CGRect::default();
            if !bounds.is_null() && CGRectMakeWithDictionaryRepresentation(bounds, &mut r) && r.size.width > 1.0 && r.size.height > 1.0 {
                out.push((pid as i32, r));
            }
        }
        CFRelease(list);
    }
    out
}

fn displays() -> Vec<CGRect> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    unsafe {
        if CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) != 0 {
            return Vec::new();
        }
        ids[..n as usize].iter().map(|&d| CGDisplayBounds(d)).collect()
    }
}

/// Does window `w` look like a fullscreen app on display `d` (both in
/// points)? Full width, down to the bottom edge, and starting at the top or
/// just under it: on a MacBook with a notch, fullscreen apps start below the
/// notch (y = 38 pt) and macOS leaves that strip see-through, so a plain
/// "window == display" test never matched there. `notch` is the display's
/// notch strip (NSScreen.safeAreaInsets.top, 0 without one): only there may
/// the window start lower. Elsewhere a window starting under the menu bar is
/// a zoomed one (Option + green button, with the Dock hidden), not a
/// fullscreen app: counting it hid the edge light exactly when windows
/// cover the desktop. (On a notched display a zoomed window starts at the
/// notch too and still counts; it hides the desktop anyway.)
fn fullscreen_frame(w: &CGRect, d: &CGRect, notch: f64) -> bool {
    let top = w.origin.y - d.origin.y;
    (w.origin.x - d.origin.x).abs() < 1.0
        && (w.size.width - d.size.width).abs() < 1.0
        && ((w.origin.y + w.size.height) - (d.origin.y + d.size.height)).abs() < 1.0
        && (top.abs() < 1.0 || (notch > 0.0 && top > -1.0 && top <= notch + 1.0))
}

/// Is an app in full screen on display `d`? One window that fills it, or one
/// app's full-width windows stacked from top to bottom: a browser in full
/// screen is its tab strip, toolbar and page, and none of them fills it.
fn fullscreen_app(windows: &[(i32, CGRect)], d: &CGRect, notch: f64) -> bool {
    fullscreen_pid(windows, d, notch).is_some()
}

/// fullscreen_app, saying which app (its process id)
fn fullscreen_pid(windows: &[(i32, CGRect)], d: &CGRect, notch: f64) -> Option<i32> {
    if let Some((app, _)) = windows.iter().find(|(_, w)| fullscreen_frame(w, d, notch)) {
        return Some(*app);
    }
    let (top, bottom) = (d.origin.y, d.origin.y + d.size.height);
    let wide = |w: &CGRect| (w.origin.x - d.origin.x).abs() < 1.0 && (w.size.width - d.size.width).abs() < 1.0 && w.origin.y > top - 1.0 && w.origin.y + w.size.height < bottom + 1.0;
    let stacked = |app: &i32| {
        // this app's rows, from the top down: each must start where the ones above end
        let mut rows: Vec<(f64, f64)> = windows.iter().filter(|(pid, w)| pid == app && wide(w)).map(|(_, w)| (w.origin.y, w.origin.y + w.size.height)).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach = top + notch;
        for (from, to) in rows {
            if from > reach + 1.0 {
                break;
            }
            reach = reach.max(to);
        }
        reach > bottom - 1.0
    };
    windows.iter().map(|(app, _)| *app).find(stacked)
}

// ---- busy in full screen (the edge hides there) ----
//
// macOS has no "the user is busy" call like Windows'. Full screen alone is
// how people work on a Mac, so it doesn't count; what counts is a game, or
// anything keeping the display awake (a video, a slideshow, a call).

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(by_pid: *mut CFDictionaryRef) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDictionaryGetCount(dict: CFDictionaryRef) -> isize;
    fn CFDictionaryGetKeysAndValues(dict: CFDictionaryRef, keys: *mut *const c_void, values: *mut *const c_void);
}
unsafe extern "C" {
    fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32; // libproc, in libSystem
}

/// Does a power assertion of this type keep the display awake?
fn keeps_display_awake(kind: &str) -> bool {
    kind == "NoDisplaySleepAssertion" || kind == "PreventUserIdleDisplaySleep"
}

/// Is another app keeping the display awake now (a playing video holds it,
/// and lets go when paused)? None when macOS doesn't say.
fn display_kept_awake() -> Option<bool> {
    let me = std::process::id() as f64;
    let key = CfStr::new("AssertType");
    unsafe {
        let mut by_pid: CFDictionaryRef = std::ptr::null();
        if IOPMCopyAssertionsByProcess(&mut by_pid) != 0 {
            return None;
        }
        if by_pid.is_null() {
            return Some(false); // nobody holds any
        }
        let n = CFDictionaryGetCount(by_pid).max(0) as usize;
        let (mut pids, mut lists) = (vec![std::ptr::null::<c_void>(); n], vec![std::ptr::null::<c_void>(); n]);
        CFDictionaryGetKeysAndValues(by_pid, pids.as_mut_ptr(), lists.as_mut_ptr());
        let mut awake = false;
        for (pid, list) in pids.iter().zip(&lists) {
            let mut id = 0i64;
            if !CFNumberGetValue(*pid, CF_NUMBER_SINT64, &mut id as *mut i64 as *mut c_void) || id as f64 == me || CFGetTypeID(*list) != CFArrayGetTypeID() {
                continue; // (ours: AfterGlow's own "keep awake")
            }
            awake |= (0..CFArrayGetCount(*list)).any(|i| info_string(CFArrayGetValueAtIndex(*list, i), key.0).is_some_and(|kind| keeps_display_awake(&kind)));
        }
        CFRelease(by_pid);
        Some(awake)
    }
}

/// The app bundle a program is in: the nearest folder ending in .app
fn bundle_of(program: &std::path::Path) -> Option<&std::path::Path> {
    program.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))
}

/// Is this app category (LSApplicationCategoryType) a game's?
fn game_category(category: &str) -> bool {
    category.starts_with("public.app-category.") && category.ends_with("games")
}

/// Does this process belong to an app that calls itself a game?
fn is_game(pid: i32) -> bool {
    let mut path = [0u8; 4096];
    let n = unsafe { proc_pidpath(pid, path.as_mut_ptr() as *mut c_void, path.len() as u32) };
    if n <= 0 {
        return false;
    }
    let program = std::path::PathBuf::from(String::from_utf8_lossy(&path[..n as usize]).into_owned());
    let Some(bundle) = bundle_of(&program) else { return false };
    let Ok(info) = plist::Value::from_file(bundle.join("Contents/Info.plist")) else { return false };
    info.as_dictionary().and_then(|d| d.get("LSApplicationCategoryType")).and_then(|c| c.as_string()).is_some_and(game_category)
}

/// A game in full screen on any display: it holds the screensaver back (an
/// ordinary app in full screen doesn't; a video keeps the screen on itself)
pub fn game_in_full_screen() -> bool {
    let (windows, screens) = (app_windows(), visible_frames());
    displays().iter().any(|d| fullscreen_pid(&windows, d, notch_of(d, &screens)).is_some_and(is_game))
}

/// Per display (physical px and scale, as Tauri reports them): is something
/// in full screen there that the edge must stay off? A game, or any app in
/// full screen while the display is kept awake; also when that can't be told.
pub fn busy_on(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    busy_on_by(screens, &app_windows(), &visible_frames(), display_kept_awake().unwrap_or(true), is_game)
}

fn busy_on_by(screens: &[(i32, i32, u32, u32, f64)], windows: &[(i32, CGRect)], frames: &[(CGRect, CGRect, f64)], awake: bool, game: impl Fn(i32) -> bool) -> Vec<bool> {
    screens
        .iter()
        .map(|&(x, y, w, h, scale)| {
            let s = if scale > 0.0 { scale } else { 1.0 };
            let d = CGRect { origin: CGPoint { x: x as f64 / s, y: y as f64 / s }, size: CGSize { width: w as f64 / s, height: h as f64 / s } };
            fullscreen_pid(windows, &d, notch_of(&d, frames)).is_some_and(|app| awake || game(app))
        })
        .collect()
}

/// The notch strip of the display at `d` (0 without one)
fn notch_of(d: &CGRect, screens: &[(CGRect, CGRect, f64)]) -> f64 {
    screens.iter().find(|(f, _, _)| (f.origin.x - d.origin.x).abs() < 1.0 && (f.origin.y - d.origin.y).abs() < 1.0).map_or(0.0, |s| s.2)
}

/// Call `f` each time another Space comes in front: a desktop, or an app's
/// full screen (a swipe, Control + arrow, Mission Control, a window going in
/// or out of full screen). macOS says so itself
/// (NSWorkspaceActiveSpaceDidChangeNotification), on the main thread, so `f`
/// must be quick. Kept for as long as the app runs.
pub fn on_space_change(f: impl Fn() + 'static) {
    use objc2::class;
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let center: *mut AnyObject = msg_send![workspace, notificationCenter];
        let name: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: c"NSWorkspaceActiveSpaceDidChangeNotification".as_ptr()];
        let block = block2::RcBlock::new(move |_note: *mut AnyObject| f());
        let nobody: *mut AnyObject = std::ptr::null_mut();
        let observer: *mut AnyObject = msg_send![center, addObserverForName: name, object: nobody, queue: nobody, usingBlock: &*block];
        // never removed: the center keeps the block, and this keeps what it handed back
        let _: *mut AnyObject = msg_send![observer, retain];
    }
}

/// A fullscreen app or game on any display
pub fn fullscreen_app_in_front() -> bool {
    let shown = displays();
    let screens = visible_frames();
    let windows = app_windows();
    shown.iter().any(|d| fullscreen_app(&windows, d, notch_of(d, &screens)))
}

/// Per display (physical px and scale, as Tauri reports them): is a
/// fullscreen app showing on it? Our window joins every Space, fullscreen
/// ones included, and would show through the strip beside the notch, so the
/// host hides it there (set_visible).
pub fn fullscreen_on(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    fullscreen_on_by(screens, &app_windows(), &visible_frames())
}

fn fullscreen_on_by(screens: &[(i32, i32, u32, u32, f64)], windows: &[(i32, CGRect)], frames: &[(CGRect, CGRect, f64)]) -> Vec<bool> {
    screens
        .iter()
        .map(|&(x, y, w, h, scale)| {
            let s = if scale > 0.0 { scale } else { 1.0 };
            let d = CGRect {
                origin: CGPoint { x: x as f64 / s, y: y as f64 / s },
                size: CGSize { width: w as f64 / s, height: h as f64 / s },
            };
            let notch = notch_of(&d, frames);
            fullscreen_app(windows, &d, notch)
        })
        .collect()
}

/// On battery power, or in Low Power Mode (which can be on while plugged in):
/// both mean "save power" for the "Pause on battery" rule
pub fn on_battery() -> bool {
    let mut battery = false;
    unsafe {
        let snapshot = IOPSCopyPowerSourcesInfo();
        if !snapshot.is_null() {
            let source = IOPSGetProvidingPowerSourceType(snapshot); // not ours to release
            if !source.is_null() {
                let mut buf = [0 as c_char; 64];
                if CFStringGetCString(source, buf.as_mut_ptr(), buf.len() as isize, UTF8) {
                    let name = std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy();
                    battery = name == "Battery Power";
                }
            }
            CFRelease(snapshot);
        }
    }
    battery || low_power_mode()
}

/// Always shown: the battery rule covers Low Power Mode too
pub fn has_battery() -> bool {
    true
}

/// Not known: macOS runs the webviews as its own services, not our children
pub fn cpu_seconds() -> Option<f64> {
    None
}

/// NSProcessInfo.processInfo.isLowPowerModeEnabled (macOS 12 and later)
fn low_power_mode() -> bool {
    use objc2::{class, sel};
    unsafe {
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        if info.is_null() {
            return false;
        }
        let info: &AnyObject = &*info;
        let has: bool = msg_send![info, respondsToSelector: sel!(isLowPowerModeEnabled)];
        if !has {
            return false;
        }
        let low: bool = msg_send![info, isLowPowerModeEnabled];
        low
    }
}

// ---- each display's visible area (NSScreen.visibleFrame) ----
//
// AppKit wants NSScreen read on the main thread, and the pause loop runs on
// its own thread, so the read hops to the main thread with libdispatch
// (dispatch_sync_f, part of libSystem: no extra crate). The tray calls
// apply_pause on the main thread itself, where a dispatch_sync to the main
// queue would wait for itself forever, so there it reads directly.

// Let msg_send! return these structs (it checks the Objective-C type
// encoding); the field encodings say "two doubles", as on 64-bit macOS.
unsafe impl objc2::Encode for CGPoint {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGSize {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
/// NSScreen.safeAreaInsets
#[repr(C)]
struct NSEdgeInsets {
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
}
unsafe impl objc2::Encode for NSEdgeInsets {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("NSEdgeInsets", &[f64::ENCODING, f64::ENCODING, f64::ENCODING, f64::ENCODING]);
}
unsafe impl objc2::Encode for CGRect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

unsafe extern "C" {
    static _dispatch_main_q: c_void; // what the dispatch_get_main_queue() macro returns
    fn dispatch_sync_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn pthread_main_np() -> i32;
}

/// (frame, visible frame, notch strip) of every display, in CoreGraphics
/// points (top-left origin, y down; AppKit's are bottom-left, y up, so
/// they're flipped here). The notch strip is safeAreaInsets.top, 0 without one.
fn visible_frames() -> Vec<(CGRect, CGRect, f64)> {
    extern "C" fn work(out: *mut c_void) {
        let out = unsafe { &mut *(out as *mut Vec<(CGRect, CGRect, f64)>) };
        *out = visible_frames_here();
    }
    let mut out: Vec<(CGRect, CGRect, f64)> = Vec::new();
    unsafe {
        // as in running_apps: no main queue to hop to in a test
        if cfg!(test) || pthread_main_np() != 0 {
            return visible_frames_here();
        }
        dispatch_sync_f(&_dispatch_main_q, &mut out as *mut _ as *mut c_void, work);
    }
    out
}

/// visible_frames' body; main thread only
fn visible_frames_here() -> Vec<(CGRect, CGRect, f64)> {
    use objc2::class;
    let mut out = Vec::new();
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return out;
        }
        let screens: &AnyObject = &*screens;
        let n: usize = msg_send![screens, count];
        // AppKit's y is measured up from the bottom of the primary display
        // (the first screen); CoreGraphics' y down from its top
        let mut primary_h = 0.0;
        for i in 0..n {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let screen: &AnyObject = &*screen;
            let frame: CGRect = msg_send![screen, frame];
            let visible: CGRect = msg_send![screen, visibleFrame];
            // macOS 12 and later
            let has: bool = msg_send![screen, respondsToSelector: objc2::sel!(safeAreaInsets)];
            let notch = if has {
                let insets: NSEdgeInsets = msg_send![screen, safeAreaInsets];
                insets.top
            } else {
                0.0
            };
            if i == 0 {
                primary_h = frame.size.height;
            }
            let flip = |r: CGRect| CGRect {
                origin: CGPoint { x: r.origin.x, y: primary_h - (r.origin.y + r.size.height) },
                size: r.size,
            };
            out.push((flip(frame), flip(visible), notch));
        }
    }
    out
}

/// Is the menu bar on screen on display `d` now, and the Dock? Each is a
/// window at its own level; in an app's full screen, or tucked away, it's gone.
fn bars_on(d: &CGRect) -> (bool, bool) {
    let (menu_level, dock_level) = unsafe { (CGWindowLevelForKey(MENU_LEVEL_KEY) as f64, CGWindowLevelForKey(DOCK_LEVEL_KEY) as f64) };
    let (mut menu, mut dock) = (false, false);
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
        if list.is_null() {
            return (true, true); // not known: as NSScreen says
        }
        for i in 0..CFArrayGetCount(list) {
            let info = CFArrayGetValueAtIndex(list, i);
            let Some(layer) = info_number(info, kCGWindowLayer, CF_NUMBER_SINT64) else { continue };
            if layer != menu_level && layer != dock_level {
                continue;
            }
            let bounds = CFDictionaryGetValue(info, kCGWindowBounds);
            let mut r = CGRect::default();
            if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut r) {
                continue;
            }
            // on this display: its middle is
            let (mx, my) = (r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0);
            if mx < d.origin.x || mx >= d.origin.x + d.size.width || my < d.origin.y || my >= d.origin.y + d.size.height {
                continue;
            }
            if layer == menu_level {
                menu = true;
            } else {
                dock = true;
            }
        }
        CFRelease(list);
    }
    (menu, dock)
}

/// A display's area for the edge strips: NSScreen's visible frame, but out to
/// the screen's edge where the menu bar or Dock isn't on screen (NSScreen
/// keeps their room in an app's full screen). Under a notch: below it.
fn area_by(frame: &CGRect, visible: &CGRect, notch: f64, menu: bool, dock: bool) -> CGRect {
    let top = if menu { visible.origin.y } else { frame.origin.y + notch };
    let (left, right, bottom) = if dock {
        (visible.origin.x, visible.origin.x + visible.size.width, visible.origin.y + visible.size.height)
    } else {
        (frame.origin.x, frame.origin.x + frame.size.width, frame.origin.y + frame.size.height)
    };
    CGRect { origin: CGPoint { x: left, y: top }, size: CGSize { width: right - left, height: bottom - top } }
}

/// The work area of a display (physical px and scale, as Tauri reports them)
/// by the menu bar and Dock on screen on it now, in the same units. None
/// when NSScreen doesn't know the display.
pub fn work_area_now((x, y, w, h, scale): (i32, i32, u32, u32, f64)) -> Option<(i32, i32, u32, u32)> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let d = CGRect { origin: CGPoint { x: x as f64 / s, y: y as f64 / s }, size: CGSize { width: w as f64 / s, height: h as f64 / s } };
    let same = |f: &CGRect| (f.origin.x - d.origin.x).abs() < 1.0 && (f.origin.y - d.origin.y).abs() < 1.0 && (f.size.width - d.size.width).abs() < 1.0 && (f.size.height - d.size.height).abs() < 1.0;
    let (frame, visible, notch) = visible_frames().into_iter().find(|(f, _, _)| same(f))?;
    let (menu, dock) = bars_on(&frame);
    let a = area_by(&frame, &visible, notch, menu, dock);
    Some(((a.origin.x * s).round() as i32, (a.origin.y * s).round() as i32, (a.size.width * s).round() as u32, (a.size.height * s).round() as u32))
}

/// Per display (physical px and scale, as Tauri reports them): do other
/// apps' windows hide its desktop? The same test as on Windows: a 12 x 12
/// grid of points, covered when 95% of them are inside some window.
///
/// The grid covers the display's *visible* area (without the menu bar and
/// the Dock, NSScreen.visibleFrame): a zoomed window stops at the Dock, which
/// on a MacBook is ~6% of the height, so measured over the whole display a
/// zoomed window never reached 95%.
pub fn covered(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    let frames: Vec<(CGRect, CGRect)> = visible_frames().into_iter().map(|(f, v, _)| (f, v)).collect();
    covered_by(screens, &app_window_frames(), &frames)
}

fn covered_by(screens: &[(i32, i32, u32, u32, f64)], windows: &[CGRect], visible: &[(CGRect, CGRect)]) -> Vec<bool> {
    screens
        .iter()
        .map(|&(x, y, w, h, scale)| {
            let s = if scale > 0.0 { scale } else { 1.0 };
            let (x, y, w, h) = (x as f64 / s, y as f64 / s, w as f64 / s, h as f64 / s);
            // this display's visible area, if NSScreen knows it
            let same = |f: &CGRect| (f.origin.x - x).abs() < 1.0 && (f.origin.y - y).abs() < 1.0 && (f.size.width - w).abs() < 1.0 && (f.size.height - h).abs() < 1.0;
            let (x, y, w, h) = match visible.iter().find(|(frame, _)| same(frame)) {
                Some((_, v)) => (v.origin.x, v.origin.y, v.size.width, v.size.height),
                None => (x, y, w, h),
            };
            const N: i32 = 12;
            let mut hit = 0;
            for i in 0..N {
                for j in 0..N {
                    let px = x + (2 * i + 1) as f64 * w / (2 * N) as f64;
                    let py = y + (2 * j + 1) as f64 * h / (2 * N) as f64;
                    let inside = |r: &CGRect| px >= r.origin.x && px < r.origin.x + r.size.width && py >= r.origin.y && py < r.origin.y + r.size.height;
                    if windows.iter().any(inside) {
                        hit += 1;
                    }
                }
            }
            hit * 100 >= N * N * 95
        })
        .collect()
}

// ---- Dock badges (the "dock" connector, connectors/mod.rs) ----
//
// The red badges on Dock icons ("3", or a dot for apps that don't count),
// read through the Accessibility API: the Dock is an app like any other, and
// its icons are elements with a title (the app's name) and a status label
// (the badge). Needs the Accessibility permission (System Settings →
// Privacy & Security → Accessibility). macOS ties that permission to the
// app's code signature, so unsigned test builds need it again after each
// update.

type AXUIElementRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(element: AXUIElementRef, attribute: CFStringRef, value: *mut CFTypeRef) -> i32;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCopyElementAtPosition(application: AXUIElementRef, x: f32, y: f32, element: *mut AXUIElementRef) -> i32;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> i32;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, c_str: *const c_char, encoding: u32) -> CFStringRef;
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: [u8; 0];
    static kCFTypeDictionaryValueCallBacks: [u8; 0];
}

/// Is AfterGlow allowed to use Accessibility? With prompt = true, macOS
/// shows its "allow in System Settings" prompt if not (once per launch).
pub fn accessibility_trusted(prompt: bool) -> bool {
    unsafe {
        if !prompt {
            return AXIsProcessTrusted();
        }
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let opts = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const [u8; 0] as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const [u8; 0] as *const c_void,
        );
        let ok = AXIsProcessTrustedWithOptions(opts);
        if !opts.is_null() {
            CFRelease(opts);
        }
        ok
    }
}

/// A CFString we own, released when dropped
struct CfStr(CFStringRef);
impl CfStr {
    fn new(s: &str) -> Self {
        let c = std::ffi::CString::new(s).unwrap();
        CfStr(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
    }
}
impl Drop for CfStr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

/// An attribute of an Accessibility element; the caller releases it
unsafe fn ax_attr(el: AXUIElementRef, name: &str) -> Option<CFTypeRef> {
    let key = CfStr::new(name);
    let mut v: CFTypeRef = std::ptr::null();
    unsafe {
        if AXUIElementCopyAttributeValue(el, key.0, &mut v) == 0 && !v.is_null() { Some(v) } else { None }
    }
}

/// A string attribute as a Rust String (None if missing or not a string)
unsafe fn ax_string(el: AXUIElementRef, name: &str) -> Option<String> {
    unsafe {
        let v = ax_attr(el, name)?;
        let out = if CFGetTypeID(v) == CFStringGetTypeID() {
            let mut buf = [0 as c_char; 256];
            if CFStringGetCString(v, buf.as_mut_ptr(), buf.len() as isize, UTF8) {
                Some(std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
            } else {
                None
            }
        } else {
            None
        };
        CFRelease(v);
        out
    }
}

/// The Dock's process id (via NSRunningApplication)
fn dock_pid() -> Option<i32> {
    use objc2::class;
    unsafe {
        let id = std::ffi::CString::new("com.apple.dock").unwrap();
        let ns_id: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: id.as_ptr()];
        if ns_id.is_null() {
            return None;
        }
        let apps: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: ns_id];
        if apps.is_null() {
            return None;
        }
        let apps: &AnyObject = &*apps;
        let first: *mut AnyObject = msg_send![apps, firstObject];
        if first.is_null() {
            return None;
        }
        let first: &AnyObject = &*first;
        let pid: i32 = msg_send![first, processIdentifier];
        Some(pid)
    }
}

/// Every Dock icon with a badge: (app name, count). A badge that isn't a
/// number (a dot) counts as 1.
pub fn dock_badges() -> Result<Vec<(String, u32)>, String> {
    let pid = dock_pid().ok_or("the Dock isn't running")?;
    let mut out = Vec::new();
    unsafe {
        let dock = AXUIElementCreateApplication(pid);
        if dock.is_null() {
            return Err("couldn't reach the Dock".into());
        }
        // Dock app -> its list (AXList) -> the icons in it
        if let Some(lists) = ax_attr(dock, "AXChildren") {
            if CFGetTypeID(lists) == CFArrayGetTypeID() {
                for i in 0..CFArrayGetCount(lists) {
                    let list = CFArrayGetValueAtIndex(lists, i);
                    if ax_string(list, "AXRole").as_deref() != Some("AXList") {
                        continue;
                    }
                    let Some(items) = ax_attr(list, "AXChildren") else { continue };
                    if CFGetTypeID(items) == CFArrayGetTypeID() {
                        for k in 0..CFArrayGetCount(items) {
                            let item = CFArrayGetValueAtIndex(items, k);
                            let Some(badge) = ax_string(item, "AXStatusLabel") else { continue };
                            let badge = badge.trim();
                            if badge.is_empty() {
                                continue;
                            }
                            let name = ax_string(item, "AXTitle").unwrap_or_else(|| "app".into());
                            let n = badge.trim_end_matches('+').parse::<u32>().unwrap_or(1).max(1);
                            out.push((name, n));
                        }
                    }
                    CFRelease(items);
                }
            }
            CFRelease(lists);
        }
        CFRelease(dock);
    }
    Ok(out)
}

/// macOS has no public way to read Focus / Do Not Disturb, so the "quiet
/// during Do Not Disturb" rule does nothing on Mac for now.
pub fn do_not_disturb() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } }
    }

    // A MacBook with a notch: 1920 x 1243 pt at 2x, notch strip 38 pt tall
    const BUILT_IN: (i32, i32, u32, u32, f64) = (0, 0, 3840, 2486, 2.0);
    // An external display to the left, 1x, at a negative origin
    const LEFT: (i32, i32, u32, u32, f64) = (-2560, 0, 2560, 1440, 1.0);

    /// What NSScreen says about BUILT_IN and LEFT
    fn frames() -> Vec<(CGRect, CGRect, f64)> {
        vec![(rect(0.0, 0.0, 1920.0, 1243.0), rect(0.0, 38.0, 1920.0, 1205.0), 38.0), (rect(-2560.0, 0.0, 2560.0, 1440.0), rect(-2560.0, 25.0, 2560.0, 1415.0), 0.0)]
    }

    #[test]
    fn our_picture_goes_on_every_space_of_its_display() {
        use plist::{Dictionary, Value};
        fn dict(of: Vec<(&str, Value)>) -> Value {
            Value::Dictionary(of.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Dictionary>())
        }
        let shows = |file: &str| {
            let choice = dict(vec![("Configuration", Value::Data(format!("..file:///x/{file}..").into_bytes()))]);
            dict(vec![("Desktop", dict(vec![("Content", dict(vec![("Choices", Value::Array(vec![choice]))]))])), ("Idle", dict(vec![("Desktop", "left alone".into())]))])
        };
        let space = |a: &str, b: &str| dict(vec![("Default", shows(a)), ("Displays", dict(vec![("A", shows(a)), ("B", shows(b))]))]);
        let of = |two: Value| dict(vec![("SystemDefault", shows("a.png")), ("Spaces", dict(vec![("1", space("a.png", "b.png")), ("2", two)]))]);
        let ours = ["a.png".to_string(), "b.png".to_string()];

        let mut store = of(space("holiday.heic", "holiday.heic"));
        assert_eq!(spread(&mut store, &ours), Some(3));
        assert_eq!(store, of(space("a.png", "b.png")), "each display its own, the screensaver's part as it was");
        assert_eq!(spread(&mut store, &ours), Some(0), "nothing left to do");
        assert_eq!(spread(&mut shows("holiday.heic"), &ours), None, "ours isn't in there yet");
        assert_eq!(spread(&mut shows("a.png"), &ours), None, "only one monitor's is");
        assert_eq!(spread(&mut "not a store".into(), &ours), None);
    }

    #[test]
    fn fullscreen_under_the_notch() {
        let app = rect(0.0, 38.0, 1920.0, 1205.0); // as measured on a real one
        assert_eq!(fullscreen_on_by(&[BUILT_IN, LEFT], &[(1, app)], &frames()), vec![true, false]);
    }

    #[test]
    fn fullscreen_without_a_notch() {
        let app = rect(-2560.0, 0.0, 2560.0, 1440.0);
        assert_eq!(fullscreen_on_by(&[BUILT_IN, LEFT], &[(1, app)], &frames()), vec![false, true]);
    }

    #[test]
    fn a_zoomed_window_without_a_notch_is_not_fullscreen() {
        // Option + green button with the Dock hidden: under the 25 pt menu bar, down to the bottom
        let zoomed = rect(-2560.0, 25.0, 2560.0, 1415.0);
        assert_eq!(fullscreen_on_by(&[BUILT_IN, LEFT], &[(1, zoomed)], &frames()), vec![false, false]);
    }

    #[test]
    fn ordinary_windows_are_not_fullscreen() {
        let half = rect(0.0, 38.0, 960.0, 1205.0); // tiled left half
        let above_dock = rect(0.0, 38.0, 1920.0, 1100.0); // zoomed, Dock showing
        let small = rect(200.0, 200.0, 800.0, 600.0);
        assert_eq!(fullscreen_on_by(&[BUILT_IN], &[(1, half), (1, above_dock), (2, small)], &frames()), vec![false]);
    }

    // A 2560 x 1440 display without a notch, 1x
    const DESK: (i32, i32, u32, u32, f64) = (0, 0, 2560, 1440, 1.0);

    #[test]
    fn a_browser_in_full_screen_is_several_windows() {
        let no_notch = [(rect(0.0, 0.0, 2560.0, 1440.0), rect(0.0, 30.0, 2560.0, 1410.0), 0.0)];
        // Chrome on macOS 26, as measured: tab strip, toolbar, page (and one more over the top)
        let chrome = [(7, rect(0.0, 0.0, 2560.0, 41.0)), (7, rect(0.0, 41.0, 2560.0, 81.0)), (7, rect(0.0, 0.0, 2560.0, 158.0)), (7, rect(0.0, 122.0, 2560.0, 1318.0))];
        assert_eq!(fullscreen_on_by(&[DESK], &chrome, &no_notch), vec![true]);
        // the page alone starts too low; so does a zoomed window under the menu bar
        assert_eq!(fullscreen_on_by(&[DESK], &chrome[3..], &no_notch), vec![false]);
        // two apps' windows that happen to stack are not one app in full screen
        let two = [(7, rect(0.0, 0.0, 2560.0, 122.0)), (8, rect(0.0, 122.0, 2560.0, 1318.0))];
        assert_eq!(fullscreen_on_by(&[DESK], &two, &no_notch), vec![false]);
        // a gap between the rows, or rows that stop short of the bottom
        let gap = [(7, rect(0.0, 0.0, 2560.0, 41.0)), (7, rect(0.0, 122.0, 2560.0, 1318.0))];
        assert_eq!(fullscreen_on_by(&[DESK], &gap, &no_notch), vec![false]);
        let short = [(7, rect(0.0, 0.0, 2560.0, 41.0)), (7, rect(0.0, 41.0, 2560.0, 1300.0))];
        assert_eq!(fullscreen_on_by(&[DESK], &short, &no_notch), vec![false]);
        // side by side halves stacked the same way are not as wide as the display
        let halves = [(7, rect(0.0, 0.0, 1280.0, 41.0)), (7, rect(0.0, 41.0, 1280.0, 1399.0))];
        assert_eq!(fullscreen_on_by(&[DESK], &halves, &no_notch), vec![false]);
        // under a notch the rows start below it
        let under = [(7, rect(0.0, 38.0, 1920.0, 41.0)), (7, rect(0.0, 79.0, 1920.0, 1164.0))];
        assert_eq!(fullscreen_on_by(&[BUILT_IN], &under, &frames()), vec![true]);
    }

    #[test]
    fn the_edge_stays_off_a_game_and_a_playing_video_only() {
        let no_notch = [(rect(0.0, 0.0, 2560.0, 1440.0), rect(0.0, 30.0, 2560.0, 1410.0), 0.0), (rect(-2560.0, 0.0, 2560.0, 1440.0), rect(-2560.0, 25.0, 2560.0, 1415.0), 0.0)];
        // a browser in full screen on DESK (three rows), an ordinary window on LEFT
        let browser = [(7, rect(0.0, 0.0, 2560.0, 41.0)), (7, rect(0.0, 41.0, 2560.0, 81.0)), (7, rect(0.0, 122.0, 2560.0, 1318.0)), (9, rect(-2000.0, 200.0, 800.0, 600.0))];
        let no_game = |_| false;
        // working in it: not busy; a video playing: busy, on its own display only
        assert_eq!(busy_on_by(&[DESK, LEFT], &browser, &no_notch, false, no_game), vec![false, false]);
        assert_eq!(busy_on_by(&[DESK, LEFT], &browser, &no_notch, true, no_game), vec![true, false]);
        // a game is busy whatever the display's state
        assert_eq!(busy_on_by(&[DESK, LEFT], &browser, &no_notch, false, |app| app == 7), vec![true, false]);
        // nothing in full screen: a video in a window doesn't make a display busy
        assert_eq!(busy_on_by(&[DESK, LEFT], &browser[3..], &no_notch, true, no_game), vec![false, false]);

        assert!(keeps_display_awake("NoDisplaySleepAssertion"), "Chrome's video wake lock, as measured");
        assert!(keeps_display_awake("PreventUserIdleDisplaySleep"));
        assert!(!keeps_display_awake("PreventUserIdleSystemSleep"), "the computer kept awake, not the display");
        assert!(!keeps_display_awake("InternalPreventDisplaySleep"), "powerd's own, after any input");

        assert!(game_category("public.app-category.games"));
        assert!(game_category("public.app-category.action-games"));
        assert!(!game_category("public.app-category.productivity"));
        let program = std::path::Path::new("/Applications/Steam/steamapps/common/Game/Game.app/Contents/MacOS/Game");
        assert_eq!(bundle_of(program), Some(std::path::Path::new("/Applications/Steam/steamapps/common/Game/Game.app")));
        assert_eq!(bundle_of(std::path::Path::new("/usr/bin/true")), None);
    }

    #[test]
    fn the_strips_area_follows_the_menu_bar_and_dock_on_screen() {
        let frame = rect(0.0, 0.0, 2560.0, 1440.0);
        // a 30 pt menu bar and a 70 pt Dock at the bottom
        let visible = rect(0.0, 30.0, 2560.0, 1340.0);
        let same = |a: CGRect, b: CGRect| a.origin.x == b.origin.x && a.origin.y == b.origin.y && a.size.width == b.size.width && a.size.height == b.size.height;
        assert!(same(area_by(&frame, &visible, 0.0, true, true), visible), "both on screen: as NSScreen says");
        assert!(same(area_by(&frame, &visible, 0.0, false, false), frame), "an app's full screen: out to the screen's edges");
        assert!(same(area_by(&frame, &visible, 0.0, false, true), rect(0.0, 0.0, 2560.0, 1370.0)), "no menu bar: up to the top");
        assert!(same(area_by(&frame, &visible, 0.0, true, false), rect(0.0, 30.0, 2560.0, 1410.0)), "no Dock: down to the bottom");
        // a Dock on the left
        let left = rect(70.0, 30.0, 2490.0, 1410.0);
        assert!(same(area_by(&frame, &left, 0.0, true, false), rect(0.0, 30.0, 2560.0, 1410.0)));
        // under a notch the top stays below it
        let notched = rect(0.0, 0.0, 1920.0, 1243.0);
        assert!(same(area_by(&notched, &rect(0.0, 38.0, 1920.0, 1125.0), 38.0, false, false), rect(0.0, 38.0, 1920.0, 1205.0)));
    }

    #[test]
    fn the_pointers_own_window_covers_nothing() {
        let pointer = 2147483630.0; // kCGCursorWindowLevel, as measured
        assert!(can_cover(0.0, pointer), "an app's window");
        assert!(can_cover(24.0, pointer), "the menu bar");
        assert!(can_cover(101.0, pointer), "a menu");
        assert!(!can_cover(-2147483623.0, pointer), "the desktop's own");
        assert!(!can_cover(pointer, pointer), "the pointer's window under a resting cursor");
    }

    #[test]
    fn covered_per_display() {
        // 38 pt menu bar and a default-size Dock (~80 pt)
        let visible = [
            (rect(0.0, 0.0, 1920.0, 1243.0), rect(0.0, 38.0, 1920.0, 1125.0)),
            (rect(-2560.0, 0.0, 2560.0, 1440.0), rect(-2560.0, 25.0, 2560.0, 1415.0)),
        ];
        let zoomed = rect(0.0, 38.0, 1920.0, 1125.0); // stops at the Dock
        assert_eq!(covered_by(&[BUILT_IN, LEFT], &[zoomed], &visible), vec![true, false]);
        // the bug this fixes: measured over the whole display it never counted
        assert_eq!(covered_by(&[BUILT_IN], &[zoomed], &[]), vec![false]);
        let small = rect(200.0, 200.0, 800.0, 600.0);
        assert_eq!(covered_by(&[BUILT_IN, LEFT], &[small], &visible), vec![false, false]);
        let halves = [rect(0.0, 38.0, 960.0, 1125.0), rect(960.0, 38.0, 960.0, 1125.0)];
        assert_eq!(covered_by(&[BUILT_IN], &halves, &visible), vec![true]);
    }

    /// Live values from this Mac: `cargo test live_power -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_power() {
        println!("on_battery (incl. Low Power Mode): {}", on_battery());
        println!("low_power_mode: {}", low_power_mode());
        println!("fullscreen_app_in_front: {}", fullscreen_app_in_front());
        println!("display kept awake by another app: {:?}", display_kept_awake());
        for d in displays() {
            let app = fullscreen_pid(&app_windows(), &d, notch_of(&d, &visible_frames_here()));
            println!("display {:?}: in full screen {app:?}, a game {:?}", (d.origin.x, d.origin.y), app.map(is_game));
        }
        for d in displays() {
            println!("display {:?}: menu bar and Dock on screen {:?}", (d.origin.x, d.origin.y, d.size.width, d.size.height), bars_on(&d));
            // (1x displays: points are px)
            println!("  the edge's area {:?}", work_area_now((d.origin.x as i32, d.origin.y as i32, d.size.width as u32, d.size.height as u32, 1.0)));
        }
        println!("accessibility_trusted: {}", accessibility_trusted(false));
        // visible_frames() would wait for the main thread, which cargo test
        // doesn't run a loop on; read directly (fine for a one-off check)
        for (f, v, notch) in visible_frames_here() {
            println!("display {:?} visible {:?} notch {notch}", (f.origin.x, f.origin.y, f.size.width, f.size.height), (v.origin.x, v.origin.y, v.size.width, v.size.height));
        }
    }

    /// Rest the cursor on the bare desktop, then: `cargo test live_rest -- --ignored --nocapture`.
    /// Three seconds under the cursor: the desktop must stay under it.
    #[test]
    #[ignore]
    fn live_rest() {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreate(source: *const c_void) -> *const c_void;
            fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        }
        let mut lost = 0;
        for i in 0..100 {
            let at = unsafe {
                let e = CGEventCreate(std::ptr::null());
                let at = CGEventGetLocation(e);
                CFRelease(e);
                at
            };
            let cover = covering_app_at(at.x, at.y);
            if i % 10 == 0 || cover.is_some() {
                println!("{:.2} s at {:?}: {}", i as f64 * 0.03, (at.x, at.y), cover.as_deref().map_or("the desktop".to_string(), |app| format!("a window of {app:?}")));
            }
            lost += cover.is_some() as u32;
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(lost, 0, "the desktop was lost under a resting cursor");
    }
}

// ---- away ----

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// Is the Control key held right now? (hover corners that fire only with it)
/// No permission needed: it reads the modifier flags, not the keys typed.
pub fn ctrl_held() -> bool {
    // kCGEventSourceStateCombinedSessionState, kCGEventFlagMaskControl
    unsafe { CGEventSourceFlagsState(0) & 0x0004_0000 != 0 }
}

/// Is the desktop itself under this point (points, the cursor's space), not a
/// window, the menu bar or the Dock? Hover corners, lanterns and the
/// wallpaper's hover only hear the cursor there (an app's menu in a screen
/// corner used to fire the corner behind it). Any on-screen window of
/// another app at or above the normal level counts, except ones as big as a
/// whole display above it (system overlays that take no clicks).
pub fn desktop_at(x: f64, y: f64) -> bool {
    cover_at(x, y, false).is_none()
}

/// The process of the app in front: the one with the topmost ordinary window
/// (ours left out: the Settings window)
pub(super) fn front_process() -> Option<i32> {
    let me = std::process::id() as f64;
    unsafe {
        // (front to back)
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
        if list.is_null() {
            return None;
        }
        let front = (0..CFArrayGetCount(list)).find_map(|i| {
            let info = CFArrayGetValueAtIndex(list, i);
            let layer = info_number(info, kCGWindowLayer, CF_NUMBER_SINT64)?;
            info_number(info, kCGWindowOwnerPID, CF_NUMBER_SINT64).filter(|&pid| layer == 0.0 && pid != me)
        });
        CFRelease(list);
        front.map(|pid| pid as i32)
    }
}

/// The app whose window is over this point where `desktop_at` says no (its
/// name, as the window list gives it; "" when it has none). For the log only:
/// the hover corners' cursor drops out there.
pub fn covering_app_at(x: f64, y: f64) -> Option<String> {
    cover_at(x, y, true)
}

/// Can a window at this level cover the desktop? Not the pointer's own:
/// macOS 26 puts one under a cursor that has rested half a second, and a
/// hover corner let go while the cursor still rested in it.
fn can_cover(layer: f64, pointer: f64) -> bool {
    layer >= 0.0 && layer < pointer
}

/// desktop_at's body: Some (with the owner's name when `name`) when another
/// app's window is over the point
fn cover_at(x: f64, y: f64, name: bool) -> Option<String> {
    let me = std::process::id() as f64;
    let shown = displays();
    let pointer = unsafe { CGWindowLevelForKey(CURSOR_LEVEL_KEY) } as f64;
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
        if list.is_null() {
            return None;
        }
        let mut cover = None;
        for i in 0..CFArrayGetCount(list) {
            let info = CFArrayGetValueAtIndex(list, i);
            let Some(layer) = info_number(info, kCGWindowLayer, CF_NUMBER_SINT64) else { continue };
            if !can_cover(layer, pointer) || info_number(info, kCGWindowOwnerPID, CF_NUMBER_SINT64) == Some(me) {
                continue;
            }
            if info_number(info, kCGWindowAlpha, CF_NUMBER_FLOAT64).unwrap_or(1.0) < 0.1 {
                continue;
            }
            let bounds = CFDictionaryGetValue(info, kCGWindowBounds);
            let mut r = CGRect::default();
            if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut r) {
                continue;
            }
            let whole = shown.iter().any(|d| (r.size.width - d.size.width).abs() < 1.0 && (r.size.height - d.size.height).abs() < 1.0);
            if layer > 0.0 && whole {
                continue;
            }
            if x >= r.origin.x && x < r.origin.x + r.size.width && y >= r.origin.y && y < r.origin.y + r.size.height {
                cover = Some(if name { info_string(info, kCGWindowOwnerName).unwrap_or_default() } else { String::new() });
                break;
            }
        }
        CFRelease(list);
        cover
    }
}

/// A string from a window's info dictionary, if present
unsafe fn info_string(info: CFDictionaryRef, key: CFStringRef) -> Option<String> {
    unsafe {
        let v = CFDictionaryGetValue(info, key);
        if v.is_null() || CFGetTypeID(v) != CFStringGetTypeID() {
            return None;
        }
        let mut buf = [0 as c_char; 256];
        if !CFStringGetCString(v, buf.as_mut_ptr(), buf.len() as isize, UTF8) {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }
}

/// Is one of Finder's desktop icons under this point (points, the cursor's
/// space)? Finder's desktop is one window under every other, so its icons
/// count as the desktop (`desktop_at`). Asked through accessibility: on the
/// desktop an icon is an image, the empty desktop a group or scroll area.
/// False without the Accessibility permission (macOS tells us nothing
/// then), so the corners behave as before.
pub fn desktop_icon_at(x: f64, y: f64) -> bool {
    if !accessibility_trusted(false) {
        return false;
    }
    unsafe {
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return false;
        }
        // a busy Finder must not hold up the cursor: give up after a quarter second
        AXUIElementSetMessagingTimeout(system, 0.25);
        let mut found: AXUIElementRef = std::ptr::null();
        let ok = AXUIElementCopyElementAtPosition(system, x as f32, y as f32, &mut found) == 0 && !found.is_null();
        let icon = ok && ax_string(found, "AXRole").as_deref() == Some("AXImage");
        if !found.is_null() {
            CFRelease(found);
        }
        CFRelease(system);
        icon
    }
}

/// Seconds since the last keyboard or mouse input (signals.rs uses it to
/// tell whether you're at the computer)
pub fn idle_seconds() -> f64 {
    // kCGEventSourceStateCombinedSessionState, kCGAnyInputEventType
    unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) }
}

// ---- keep awake (awake.rs) ----

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

/// Keep the computer (and the screen) from going to sleep, or let it. macOS
/// lists it under `pmset -g assertions` and drops it when we end.
pub fn keep_awake(system: bool, screen: bool) -> Result<(), String> {
    // the assertions held: (computer, screen); None: not held
    static HELD: std::sync::Mutex<(Option<u32>, Option<u32>)> = std::sync::Mutex::new((None, None));
    let mut held = HELD.lock().unwrap();
    hold_assertion(&mut held.0, system, "PreventUserIdleSystemSleep")?;
    hold_assertion(&mut held.1, screen, "PreventUserIdleDisplaySleep")
}

fn hold_assertion(held: &mut Option<u32>, on: bool, kind: &str) -> Result<(), String> {
    if on == held.is_some() {
        return Ok(());
    }
    if let Some(id) = held.take() {
        unsafe { IOPMAssertionRelease(id) };
        return Ok(());
    }
    let (kind, name) = (CfStr::new(kind), CfStr::new("AfterGlow: keep awake"));
    let mut id = 0u32;
    // 255 = kIOPMAssertionLevelOn
    let status = unsafe { IOPMAssertionCreateWithName(kind.0, 255, name.0, &mut id) };
    if status != 0 {
        return Err(format!("macOS said no ({status:#x})"));
    }
    *held = Some(id);
    Ok(())
}

/// The apps running now, without us. NSWorkspace only brings its list up to
/// date on the main thread, so this hops there (as visible_frames does).
pub fn running_apps() -> Vec<crate::awake::RunningApp> {
    extern "C" fn work(out: *mut c_void) {
        let out = unsafe { &mut *(out as *mut Vec<crate::awake::RunningApp>) };
        *out = running_apps_here();
    }
    let mut out: Vec<crate::awake::RunningApp> = Vec::new();
    unsafe {
        // In a test nothing runs the main queue (libtest parks the main
        // thread), so a hop there would wait forever: read here instead.
        if cfg!(test) || pthread_main_np() != 0 {
            return running_apps_here();
        }
        dispatch_sync_f(&_dispatch_main_q, &mut out as *mut _ as *mut c_void, work);
    }
    out
}

/// An NSString as a Rust String
pub(super) unsafe fn ns_string(s: *mut AnyObject) -> Option<String> {
    unsafe {
        if s.is_null() {
            return None;
        }
        let s: &AnyObject = &*s;
        let utf8: *const c_char = msg_send![s, UTF8String];
        if utf8.is_null() { None } else { Some(std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned()) }
    }
}

/// running_apps' body; main thread only
fn running_apps_here() -> Vec<crate::awake::RunningApp> {
    use crate::awake::RunningApp;
    use objc2::class;
    let mut out: Vec<RunningApp> = Vec::new();
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if workspace.is_null() {
            return out;
        }
        let workspace: &AnyObject = &*workspace;
        let apps: *mut AnyObject = msg_send![workspace, runningApplications];
        if apps.is_null() {
            return out;
        }
        let apps: &AnyObject = &*apps;
        let n: usize = msg_send![apps, count];
        for i in 0..n {
            let app: *mut AnyObject = msg_send![apps, objectAtIndex: i];
            let app: &AnyObject = &*app;
            let pid: i32 = msg_send![app, processIdentifier];
            if pid == std::process::id() as i32 {
                continue;
            }
            let id: *mut AnyObject = msg_send![app, bundleIdentifier];
            let Some(id) = ns_string(id) else { continue };
            let name: *mut AnyObject = msg_send![app, localizedName];
            let name = ns_string(name).unwrap_or_else(|| id.clone());
            // NSApplicationActivationPolicyRegular (0): it has a Dock icon
            let policy: isize = msg_send![app, activationPolicy];
            let front: bool = msg_send![app, isActive];
            match out.iter_mut().find(|a| a.id == id) {
                Some(a) => {
                    a.windowed |= policy == 0;
                    a.front |= front;
                }
                None => out.push(RunningApp { id, name, windowed: policy == 0, front }),
            }
        }
    }
    out
}
