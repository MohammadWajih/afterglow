// The system's own wallpaper while AfterGlow runs (settings.system_wallpaper):
//   "still"  (default) a still of the wallpaper showing, drawn natively at
//            each screen's size, made again when the wallpaper or its options
//            change;
//   "black"  plain black;
//   "mine"   left as the user set it.
// Why: macOS draws the system wallpaper on the lock screen, in Mission Control
// and in the Space-switch slide, never AfterGlow's desktop-level windows (with
// "black" the lock screen was black). Windows shows it for a moment whenever
// the walls are closed (asleep under a fullscreen app, starting): a still of
// the same wallpaper reads as a pause, not as another picture. The Windows
// lock screen has its own picture: platform::set_desktop sets it too (and
// leaves Windows spotlight or a slideshow alone).
//
// The platform code backs up the user's own wallpaper first and puts it back
// on quit (platform::set_desktop / restore_desktop); the pictures live in the
// config folder's `desktop/`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::host::Host;
use crate::platform;
use crate::settings;

/// The choices (Settings → general)
pub const MODES: &[&str] = &["still", "black", "mine"];

#[cfg(any(windows, target_os = "macos"))]
const BLACK_PNG: &[u8] = include_bytes!("../assets/black.png");

/// Bumped on every change: a still that's still being drawn for an older
/// wallpaper is thrown away
static TURN: AtomicU64 = AtomicU64::new(0);
/// What the pictures were last made for (mode, wallpaper, options, sizes), so
/// a frame rate change doesn't draw them again
static MADE_FOR: Mutex<String> = Mutex::new(String::new());
/// The user's own has been put back this run (with "mine")
static LEFT_ALONE: AtomicBool = AtomicBool::new(false);

/// At start: tell the platform code where its backup lives (a backup left by
/// a crash is then still put back on quit, whatever the choice is now)
pub fn init(app: &AppHandle) {
    if let Ok(dir) = app.path().app_config_dir() {
        platform::init_desktop(&dir);
    }
}

/// Set the system wallpaper for the wallpaper showing now (called when the
/// walls are built and whenever the wallpaper or its options change)
pub fn apply(app: &AppHandle) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let host = app.state::<Host>();
    let (mode, wall, query) = {
        let s = host.settings.lock().unwrap();
        (s.system_wallpaper.clone(), s.wallpaper.clone(), s.query())
    };
    let Ok(dir) = app.path().app_config_dir() else { return };
    let folder = dir.join("desktop");
    if mode == "mine" || !crate::nativewall::mode() {
        // left alone (or nothing of ours draws): the user's own, as it was
        // (the first time in a run too: a backup left by a crash goes back now)
        let had = std::mem::take(&mut *MADE_FOR.lock().unwrap());
        if !had.is_empty() || !LEFT_ALONE.swap(true, Ordering::SeqCst) {
            platform::restore_desktop();
            forget(&folder, &[]);
            crate::alog!("afterglow: system wallpaper: the user's own");
        }
        return;
    }
    LEFT_ALONE.store(false, Ordering::SeqCst);
    // one picture per screen size (two monitors of one size share it)
    let mut sizes: Vec<(u32, u32, f64)> = Vec::new();
    for s in crate::host::screen_sizes(app) {
        if !sizes.iter().any(|z| z.0 == s.0 && z.1 == s.1) {
            sizes.push(s);
        }
    }
    let key = format!("{mode} {wall} {} {sizes:?}", without_fps(&query));
    if *MADE_FOR.lock().unwrap() == key || sizes.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // Settings sends a few changes in a row while you click through
        // options: draw only the last
        std::thread::sleep(Duration::from_millis(800));
        if TURN.load(Ordering::SeqCst) != turn {
            return;
        }
        let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let mut pictures: Vec<(u32, u32, PathBuf)> = Vec::new();
        for &(w, h, scale) in &sizes {
            let png = if mode == "black" { Ok(black()) } else { draw(&wall, &query, w, h, scale) };
            let png = png.unwrap_or_else(|e| {
                crate::alog!("afterglow: system wallpaper: no still of {wall} ({e}); black instead");
                black()
            });
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            // a new name each time: macOS keeps a picture by its address
            let file = folder.join(format!("{mode}-{w}x{h}-{millis}.png"));
            if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, &png)) {
                crate::alog!("afterglow: system wallpaper: could not write {} ({e})", file.display());
                return;
            }
            pictures.push((w, h, file));
        }
        // Never while the PC is locked: Windows' lock screen (and a Mac's)
        // shows these very pictures, and changing them under it as the
        // monitors came back left it deaf to keys and clicks. Set once unlocked.
        let mut said = false;
        while platform::session_locked() {
            if TURN.load(Ordering::SeqCst) != turn {
                return;
            }
            if !std::mem::replace(&mut said, true) {
                crate::alog!("afterglow: system wallpaper: the PC is locked; set once it's unlocked");
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        if TURN.load(Ordering::SeqCst) != turn {
            return;
        }
        *MADE_FOR.lock().unwrap() = key;
        crate::alog!("afterglow: system wallpaper: {mode} of {wall} for {} screen size(s)", pictures.len());
        let set = pictures.clone();
        #[cfg(target_os = "macos")]
        {
            // NSWorkspace: main thread
            let _ = app.run_on_main_thread(move || platform::set_desktop(&dir, &set));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = &app;
            platform::set_desktop(&dir, &set);
        }
        forget(&folder, &pictures);
    });
}

/// After quit's restore: our pictures are no longer shown anywhere
pub fn forget_all(app: &AppHandle) {
    if let Ok(dir) = app.path().app_config_dir() {
        forget(&dir.join("desktop"), &[]);
    }
}

/// Settings → general: what the system wallpaper is while AfterGlow runs
#[tauri::command]
pub fn set_system_wallpaper(app: AppHandle, mode: String) -> Result<(), String> {
    if !MODES.contains(&mode.as_str()) {
        return Err(format!("unknown system wallpaper choice {mode}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.system_wallpaper = mode;
        s.clone()
    };
    settings::save(&app, &snapshot);
    apply(&app);
    Ok(())
}

/// Remove our older pictures. Ones made in the last two minutes stay: a
/// Space you haven't been back to may still show one until you visit it.
fn forget(folder: &Path, keep: &[(u32, u32, PathBuf)]) {
    let Ok(files) = std::fs::read_dir(folder) else { return };
    for f in files.flatten() {
        let path = f.path();
        if keep.iter().any(|k| k.2 == path) || path.extension().is_none_or(|e| e != "png") {
            continue;
        }
        let fresh = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(120));
        if keep.is_empty() || !fresh {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The options without the frame rate (it doesn't change the picture)
fn without_fps(query: &str) -> String {
    query.split('&').filter(|p| !p.starts_with("fps=")).collect::<Vec<_>>().join("&")
}

#[cfg(any(windows, target_os = "macos"))]
fn black() -> Vec<u8> {
    BLACK_PNG.to_vec()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn black() -> Vec<u8> {
    Vec::new()
}

/// The wallpaper at the moment the reference stills show (40 s in), with no
/// corners or clock: a frozen clock on the lock screen would read as the time
fn draw(wall: &str, query: &str, w: u32, h: u32, scale: f64) -> Result<Vec<u8>, String> {
    crate::extras::draw_still(wall, query, w, h, scale as f32, 40.0).map(|(png, _)| png)
}

#[cfg(test)]
mod tests {
    use super::without_fps;

    #[test]
    fn the_frame_rate_does_not_make_a_new_picture() {
        assert_eq!(without_fps("tint=cool&fps=20&render=cpu"), "tint=cool&render=cpu");
        assert_eq!(without_fps("fps=15"), "");
    }
}
