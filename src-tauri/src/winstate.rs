// Where the Settings window was last left: its place, size and whether it
// filled the screen, so it opens there again, on the same screen
// (settings.json `window`). Only the Settings window: the wallpapers and the
// edge strips are placed by the app itself.
//
// Kept in memory while the window is moved and resized (`note`), written to
// the settings file when it closes (`save`). When the screen it was on is
// gone, or nothing was saved yet, it opens at its usual size where the
// system puts it (`fits`).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::host::Host;

/// In physical pixels: the window's top-left corner (with its frame) and the
/// size of its inside. `w` 0: never saved.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
}

/// A screen: where it is and how big (physical pixels)
pub type Screen = (i32, i32, u32, u32);

/// Changed since it was last written to the settings file
static DIRTY: AtomicBool = AtomicBool::new(false);

/// Can the window open at `place`? Only when the middle of its title bar
/// would be on one of the screens: then it can be seen and dragged.
pub fn fits(place: &Place, screens: &[Screen]) -> bool {
    if place.w == 0 || place.h == 0 {
        return false;
    }
    let (px, py) = (place.x as i64 + place.w as i64 / 2, place.y as i64 + 16);
    screens.iter().any(|&(x, y, w, h)| px >= x as i64 && px < x as i64 + w as i64 && py >= y as i64 && py < y as i64 + h as i64)
}

/// The screens there are now
pub fn screens(app: &AppHandle) -> Vec<Screen> {
    app.available_monitors().unwrap_or_default().iter().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height)).collect()
}

/// Put a window just made (still hidden) where it was left, and show it
pub fn restore(window: &WebviewWindow, place: &Place) {
    // the place first: on another screen the scale may differ, and the size
    // is in that screen's pixels
    let _ = window.set_position(PhysicalPosition::new(place.x, place.y));
    let _ = window.set_size(PhysicalSize::new(place.w, place.h));
    if place.maximized {
        let _ = window.maximize();
    }
    let _ = window.show();
    let _ = window.set_focus();
}

/// The Settings window was moved or resized: remember where it is now
pub fn note(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    // minimised: Windows reports a place far off every screen
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let host = app.state::<Host>();
    let mut s = host.settings.lock().unwrap();
    let before = s.window;
    if window.is_maximized().unwrap_or(false) {
        // keep the place and size it goes back to
        s.window.maximized = true;
    } else if let (Ok(at), Ok(size)) = (window.outer_position(), window.inner_size()) {
        if size.width > 0 && size.height > 0 {
            s.window = Place { x: at.x, y: at.y, w: size.width, h: size.height, maximized: false };
        }
    }
    if s.window != before {
        DIRTY.store(true, Ordering::Relaxed);
    }
}

/// The window closed (or AfterGlow is quitting): write the place down
pub fn save(app: &AppHandle) {
    if DIRTY.swap(false, Ordering::Relaxed) {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        crate::settings::save(app, &s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Screen = (0, 0, 2560, 1440);
    const SIDE: Screen = (2560, -487, 1080, 1920);

    #[test]
    fn opens_where_it_was_left_only_on_a_screen_that_is_there() {
        let on_main = Place { x: 300, y: 200, w: 1040, h: 760, maximized: false };
        let on_side = Place { x: 2600, y: 100, w: 1000, h: 900, maximized: false };
        assert!(fits(&on_main, &[MAIN, SIDE]));
        assert!(fits(&on_side, &[MAIN, SIDE]));
        // the second screen was unplugged: the usual size and place
        assert!(!fits(&on_side, &[MAIN]));
        // nothing saved yet
        assert!(!fits(&Place::default(), &[MAIN, SIDE]));
        // its title bar above the top of the screen: it couldn't be dragged back
        assert!(!fits(&Place { y: -200, ..on_main }, &[MAIN]));
        // partly off the side is fine while the middle of the title bar shows
        assert!(fits(&Place { x: -400, ..on_main }, &[MAIN]));
    }

    #[test]
    fn a_settings_file_from_before_has_no_place() {
        let s: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.window, Place::default());
    }
}
