// The per-OS part of the wallpaper host. Each OS file provides:
//   init_desktop(dir)            at start: where the wallpaper backup lives
//   set_desktop(dir, pictures)   the system wallpaper while AfterGlow runs
//                                (syswall.rs), the user's own backed up first
//   restore_desktop()            on quit (or when the walls can't draw):
//                                the user's own wallpaper back, repainted
//   fullscreen_app_in_front()    a fullscreen app, game or presentation is up
//   busy_on(screens)             per monitor: the edge stays off (macOS: a game
//                                or a playing video in full screen; elsewhere
//                                fullscreen_app_in_front for every monitor)
//   on_battery()                 running on battery power
//   has_battery()                this computer has a battery at all
//   cpu_seconds()                CPU time of AfterGlow and its webviews so far
//                                (None where that can't be told)
//   do_not_disturb()             the OS is holding notifications back
//   keep_awake(system, screen)   keep the computer (and screen) from sleeping
//   running_apps()               the apps running now, and which is in front
//   covered(screens)             per monitor (x, y, w, h physical px, scale): are app
//                                windows hiding its desktop?
//   desktop_at(x, y)             is the desktop itself under the cursor (not a
//                                window, taskbar, menu bar or Dock)?
//   desktop_icon_at(x, y)        is that spot of the desktop one of its icons?
// and, for "click the pet to jump to its terminal" (jump_windows.rs,
// jump_macos.rs; on a Mac "window" means the app):
//   main_button_down()           is the main mouse button down?
//   front_window()               the window in front (0: none)
//   window_of_peer(port, hint)   the window a report to our endpoint came from
//   bring_forward(home)          bring that window in front
// and, in media_windows.rs / media_macos.rs (nowplaying.rs):
//   media_sessions()             what the players are playing, and sources the
//                                user may need to allow
//   media_cover(handle)          a player's cover, as image bytes
//   media_toggle(handle)         pause or play that player

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;
#[cfg(windows)]
mod jump_windows;
#[cfg(windows)]
pub use self::jump_windows::*;
#[cfg(windows)]
mod media_windows;
#[cfg(windows)]
pub use self::media_windows::*;
// the screensaver (screensaver.rs): lock, calls, the screen held on, Windows' setting
#[cfg(windows)]
mod saver_windows;
#[cfg(windows)]
pub use self::saver_windows::*;
#[cfg(target_os = "macos")]
mod saver_macos;
#[cfg(target_os = "macos")]
pub use self::saver_macos::*;

/// A job's window: its handle and its process; on a Mac its app: the process
/// and a number for its identifier (jobs.rs)
pub type Home = (isize, u32);

#[cfg(target_os = "macos")]
mod jump_macos;
#[cfg(target_os = "macos")]
pub use self::jump_macos::*;
#[cfg(not(any(windows, target_os = "macos")))]
mod jump_none {
    pub fn main_button_down() -> bool {
        false
    }
    pub fn front_window() -> isize {
        0
    }
    pub fn window_of_peer(_port: u16, _hint: &str) -> Option<super::Home> {
        None
    }
    pub fn bring_forward(_home: super::Home) -> bool {
        false
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub use self::jump_none::*;

/// Per monitor: is something in full screen that the edge must stay off?
/// Here Windows' own "busy" answer, which is for every monitor at once.
#[cfg(not(target_os = "macos"))]
pub fn busy_on(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    vec![fullscreen_app_in_front(); screens.len()]
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use self::macos::*;
#[cfg(target_os = "macos")]
mod media_macos;
#[cfg(target_os = "macos")]
pub use self::media_macos::*;

// Anything else (Linux): no desktop integration yet, windows stay normal
#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    pub fn init_desktop(_dir: &std::path::Path) {}
    pub fn set_desktop(_dir: &std::path::Path, _pictures: &[(u32, u32, std::path::PathBuf)]) {}
    pub fn restore_desktop() {}
    pub fn fullscreen_app_in_front() -> bool {
        false
    }
    pub fn on_battery() -> bool {
        false
    }
    pub fn has_battery() -> bool {
        true
    }
    pub fn cpu_seconds() -> Option<f64> {
        None
    }
    pub fn do_not_disturb() -> bool {
        false
    }
    pub fn idle_seconds() -> f64 {
        0.0
    }
    pub fn ctrl_held() -> bool {
        false
    }
    pub fn desktop_at(_: f64, _: f64) -> bool {
        true
    }
    pub fn desktop_icon_at(_: f64, _: f64) -> bool {
        false
    }
    pub fn keep_awake(system: bool, _screen: bool) -> Result<(), String> {
        if system { Err("not supported on this OS yet".into()) } else { Ok(()) }
    }
    pub fn running_apps() -> Vec<crate::awake::RunningApp> {
        Vec::new()
    }
    pub fn covered(screens: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
        vec![false; screens.len()]
    }
    pub fn media_sessions() -> (Vec<crate::nowplaying::Session>, Vec<crate::nowplaying::SourceState>) {
        (Vec::new(), Vec::new())
    }
    pub fn media_cover(_: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn media_toggle(_: &str) -> Result<(), String> {
        Err("not supported on this OS yet".into())
    }
    pub fn lock_screen() -> bool {
        false
    }
    pub fn mic_or_camera_in_use() -> bool {
        false
    }
    pub fn screen_held_on() -> bool {
        false
    }
    pub fn hold_screen(_on: bool) {}
    pub fn screen_off() {}
    pub fn system_saver_running() -> bool {
        false
    }
    pub fn session_locked() -> bool {
        false
    }
    pub fn end_and_start_again() {}
    pub fn system_saver_minutes() -> Option<u32> {
        None
    }
    pub fn policy_sets_saver() -> bool {
        false
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;
