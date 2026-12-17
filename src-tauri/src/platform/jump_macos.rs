// Finding and raising a job's app (macOS), for "click the pet to jump to its
// terminal" (jobs.rs).
//
// As on Windows (jump_windows.rs), a job reports over a local connection, and
// while that is open macOS knows which process holds its other end. From
// there it's up through that process's parents (curl, the agent, its shell,
// the terminal) to the nearest one that is an ordinary app, with a Dock icon:
// the job's home. None of it needs a permission.
//
// The app comes forward, not one window or tab of it: macOS tells which
// window is which only with the Accessibility permission. A job inside tmux
// has no home: tmux's server is nobody's child.

use std::process::Command;
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

use super::Home;
use super::macos::{front_process, ns_string};

/// How far up a process's parents to look
const UP: usize = 16;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

/// Is the main mouse button down now? (the wallpaper takes no mouse events:
/// host.rs looks for clicks on the desktop this way)
pub fn main_button_down() -> bool {
    // kCGEventSourceStateCombinedSessionState, kCGMouseButtonLeft
    unsafe { CGEventSourceButtonState(0, 0) }
}

/// The app in front, as `Home` has it: its process (0: none)
pub fn front_window() -> isize {
    front_process().unwrap_or(0) as isize
}

/// The ordinary app that process `pid` is: its identifier and where it is.
/// None for anything without a Dock icon (a shell, a helper, a menu bar app).
fn app_of(pid: i32) -> Option<(String, String)> {
    autoreleasepool(|_| unsafe {
        let app: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
        if app.is_null() {
            return None;
        }
        let policy: isize = msg_send![&*app, activationPolicy];
        if policy != 0 {
            return None; // NSApplicationActivationPolicyRegular is 0
        }
        let id: *mut AnyObject = msg_send![&*app, bundleIdentifier];
        let url: *mut AnyObject = msg_send![&*app, bundleURL];
        if url.is_null() {
            return None;
        }
        let path: *mut AnyObject = msg_send![&*url, path];
        Some((ns_string(id).unwrap_or_default(), ns_string(path)?))
    })
}

/// A number for an app's identifier, kept beside its process: process numbers
/// are used again, and then it would be some other app
fn mark(id: &str) -> u32 {
    id.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

fn said(command: &mut Command) -> String {
    command.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// The process in lsof's answer (`-Fp`: a line "p<process>" each) that isn't us
fn other_end(lsof: &str, me: i32) -> Option<i32> {
    lsof.lines().filter_map(|l| l.strip_prefix('p')?.parse().ok()).find(|&p| p != me)
}

/// `start` and its parents, nearest first, from ps's "process parent" lines
fn family(start: i32, ps: &str) -> Vec<i32> {
    let parent: std::collections::HashMap<i32, i32> = ps.lines().filter_map(|l| {
        let mut n = l.split_whitespace().map(|v| v.parse::<i32>().ok());
        Some((n.next()??, n.next()??))
    }).collect();
    std::iter::successors(Some(start), |p| parent.get(p).copied().filter(|&up| up > 1 && up != *p)).take(UP).collect()
}

/// The app a report to our endpoint came from: `port` is the other end of its
/// connection, still open
pub fn window_of_peer(port: u16, _hint: &str) -> Option<Home> {
    let lsof = said(Command::new("/usr/sbin/lsof").args(["-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:ESTABLISHED", "-Fp"]));
    let peer = other_end(&lsof, std::process::id() as i32)?;
    let ps = said(Command::new("/bin/ps").args(["-axo", "pid=,ppid="]));
    family(peer, &ps).into_iter().find_map(|pid| app_of(pid).map(|(id, _)| (pid as isize, mark(&id))))
}

/// Bring the app forward, its windows out of the Dock and from whichever
/// desktop they are on. False: it has gone, or macOS kept it back.
pub fn bring_forward(home: Home) -> bool {
    let Some((_, path)) = app_of(home.0 as i32).filter(|(id, _)| mark(id) == home.1) else { return false };
    // as a click on its Dock icon would
    if !Command::new("/usr/bin/open").args(["-a", &path]).status().is_ok_and(|s| s.success()) {
        return false;
    }
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_millis(1500) {
        if front_window() == home.0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_end_is_never_us() {
        assert_eq!(other_end("p70\nf12\np4321\nf5\n", 70), Some(4321));
        assert_eq!(other_end("p70\nf12\n", 70), None);
        assert_eq!(other_end("", 70), None);
    }

    #[test]
    fn up_from_curl_to_the_terminal_and_no_further() {
        let ps = "    1     0\n  500     1\n  510   500\n  520   510\n  530   520\n  900     1\n";
        assert_eq!(family(530, ps), [530, 520, 510, 500]);
        // tmux's server belongs to nobody
        assert_eq!(family(900, ps), [900]);
        // a circle (a number used again while we read) ends
        assert_eq!(family(7, "7 8\n8 7\n").len(), UP);
    }

    #[test]
    fn an_app_is_known_by_its_identifier() {
        assert_ne!(mark("com.apple.Terminal"), mark("com.apple.TextEdit"));
        assert_eq!(app_of(1), None, "launchd is no app");
    }
}
