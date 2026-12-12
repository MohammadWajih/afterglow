// Small features of Settings:
//   rotation   every N minutes, the next wallpaper in the chosen list (each
//              keeps its own options); switched in Settings or the tray
//   save_still a still of a wallpaper drawn natively (afterglow_native::offscreen)
//              at the physical size of the screen Settings is on, saved to
//              Pictures/AfterGlow
//   wall_drawing  what draws the native walls now: the graphics card (its
//              name) or the CPU, and why (Settings → performance, WS2-6)

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::host::Host;
use crate::settings::{self, WALLPAPERS};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Rotate {
    pub on: bool,
    pub minutes: u32,
    /// Wallpaper ids to rotate through (empty = all of them)
    pub walls: Vec<String>,
}

impl Default for Rotate {
    fn default() -> Self {
        Rotate { on: false, minutes: 10, walls: Vec::new() }
    }
}

pub const MINUTES: &[u32] = &[5, 10, 30, 60];

static LAST_SWITCH: Mutex<Option<Instant>> = Mutex::new(None);

pub fn start_rotation(app: &AppHandle) {
    *LAST_SWITCH.lock().unwrap() = Some(Instant::now());
    let app = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(15));
        let (rot, current) = {
            let host = app.state::<Host>();
            let s = host.settings.lock().unwrap();
            (s.rotate.clone(), s.wallpaper.clone())
        };
        if !rot.on {
            continue;
        }
        let due = LAST_SWITCH.lock().unwrap().is_none_or(|t| t.elapsed() >= Duration::from_secs(rot.minutes.max(1) as u64 * 60));
        if !due {
            continue;
        }
        let Some(next) = neighbour(&rot.walls, &current, true) else { continue };
        if let Err(e) = settings::choose(&app, &next, None) {
            crate::alog!("afterglow: rotation: {e}");
        }
        *LAST_SWITCH.lock().unwrap() = Some(Instant::now());
    });
}

/// The wallpaper after (or before) the current one in the rotation's list;
/// None when there's no other one to go to.
fn neighbour(walls: &[String], current: &str, forward: bool) -> Option<String> {
    // (a saved list can name a wallpaper that has since been removed: skip those)
    let list: Vec<String> = if walls.is_empty() { WALLPAPERS.iter().map(|(id, _)| id.to_string()).collect() } else { walls.iter().filter(|w| settings::is_known(w)).cloned().collect() };
    let n = list.len();
    match list.iter().position(|w| w == current) {
        Some(_) if n < 2 => None,
        Some(i) => Some(list[if forward { (i + 1) % n } else { (i + n - 1) % n }].clone()),
        None => list.first().cloned(),
    }
}

/// Is there a next wallpaper to go to (the hover corner says so if not)
pub fn has_next(app: &AppHandle) -> bool {
    let host = app.state::<Host>();
    let s = host.settings.lock().unwrap();
    neighbour(&s.rotate.walls, &s.wallpaper, true).is_some()
}

/// Go to the next or previous wallpaper by hand (commands.rs). The rotation's
/// clock starts afresh, so it doesn't switch again a moment later.
pub fn step_wallpaper(app: &AppHandle, forward: bool) -> Result<(), String> {
    let (walls, current) = {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        (s.rotate.walls.clone(), s.wallpaper.clone())
    };
    let next = neighbour(&walls, &current, forward).ok_or("there's only one wallpaper in the rotation's list")?;
    *LAST_SWITCH.lock().unwrap() = Some(Instant::now());
    settings::choose(app, &next, None)
}

/// Settings → rotation (saved). Turning it on starts the clock afresh.
#[tauri::command]
pub fn set_rotation(app: AppHandle, on: bool, minutes: u32, walls: Vec<String>) -> Result<(), String> {
    if !MINUTES.contains(&minutes) {
        return Err(format!("rotate every 5, 10, 30 or 60 minutes (got {minutes})"));
    }
    let walls: Vec<String> = walls.into_iter().filter(|w| settings::is_known(w)).collect();
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        if on && !s.rotate.on {
            *LAST_SWITCH.lock().unwrap() = Some(Instant::now());
        }
        s.rotate = Rotate { on, minutes, walls };
        s.clone()
    };
    settings::save(&app, &snapshot);
    crate::tray::sync(&app);
    Ok(())
}

/// PNG bytes saved as Pictures/AfterGlow/<name>.png (the name kept to letters,
/// digits, - and _); returns the path
fn write_still(app: &AppHandle, name: &str, bytes: &[u8]) -> Result<String, String> {
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).take(80).collect();
    let dir = app.path().picture_dir().map_err(|e| e.to_string())?.join("AfterGlow");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.png", if safe.is_empty() { "afterglow" } else { &safe }));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// What save_still saved
#[derive(Serialize)]
pub struct Still {
    pub path: Option<String>,
    /// the still's size in pixels, and what drew it (a graphics card's name, or "CPU")
    pub w: u32,
    pub h: u32,
    pub on: String,
}

/// Save a still of wallpaper `id` with its options (`query`, as settings.rs
/// writes them, render=... included) at scene time `at`, drawn natively
/// at the physical size and scale of the screen the Settings window is on.
#[tauri::command]
pub async fn save_still(app: AppHandle, window: tauri::WebviewWindow, id: String, query: String, at: f64) -> Result<Still, String> {
    if let Some(why) = crate::nativewall::why_not(&id, &query) {
        return Err(why);
    }
    let monitor = window.current_monitor().ok().flatten().or_else(|| window.primary_monitor().ok().flatten()).ok_or("no screen found for the still")?;
    let (w, h, scale) = (monitor.size().width, monitor.size().height, monitor.scale_factor() as f32);
    let tint = query.split('&').find_map(|p| p.strip_prefix("tint=")).unwrap_or_default().to_string();
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let name = ["afterglow", &id, &tint, &format!("{w}x{h}"), &base36(millis)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("-");
    // drawing and the PNG take a moment (a 4K still: about a second): off the main thread
    let (png, on) = tauri::async_runtime::spawn_blocking(move || draw_still(&id, &query, w, h, scale, at)).await.map_err(|e| e.to_string())??;
    let path = write_still(&app, &name, &png)?;
    crate::alog!("afterglow: still saved natively ({w}x{h}, {on}): {path}");
    Ok(Still { path: Some(path), w, h, on })
}

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn draw_still(id: &str, query: &str, w: u32, h: u32, scale: f32, at: f64) -> Result<(Vec<u8>, String), String> {
    use afterglow_native::offscreen::{self, Drawn, Offscreen};
    let opts = query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    // on the walls' graphics device (or the CPU) if it can; else a device for this one still
    let shot = Offscreen::on_walls().still(id, &opts, w, h, scale, at).or_else(|_| Offscreen::new().still(id, &opts, w, h, scale, at))?;
    let on = match shot.on {
        Drawn::Gpu(card) => card,
        Drawn::Cpu => "CPU".into(),
    };
    Ok((offscreen::png(shot.w, shot.h, &shot.rgba)?, on))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn draw_still(_id: &str, _query: &str, _w: u32, _h: u32, _scale: f32, _at: f64) -> Result<(Vec<u8>, String), String> {
    Err("no native wallpapers on this system".into())
}

/// What draws the native walls (Settings → performance)
#[derive(Serialize)]
pub struct WallDrawing {
    /// "gpu" or "cpu"
    pub renderer: &'static str,
    /// the graphics card's name, or "CPU"
    on: String,
    /// why the CPU draws; "" on the graphics card
    why: String,
    /// how many monitors the walls draw
    monitors: usize,
}

/// What draws the native walls now; null while they don't draw (web
/// wallpapers, or starting)
#[tauri::command]
pub fn wall_drawing() -> Option<WallDrawing> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        if !crate::nativewall::mode() {
            return None;
        }
        afterglow_native::report::now().map(|d| WallDrawing { renderer: if d.cpu { "cpu" } else { "gpu" }, on: d.on, why: d.why, monitors: d.monitors })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

fn base36(mut n: u64) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// Open the folder the stills are saved in
#[tauri::command]
pub fn open_stills_folder(app: AppHandle) -> Result<(), String> {
    let dir = app.path().picture_dir().map_err(|e| e.to_string())?.join("AfterGlow");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open::that(dir).map_err(|e| e.to_string())
}

/// Pages Settings may open: the project, the developer consoles the apps
/// page's setup guides point to, and the OS settings pages for notification
/// access (Windows) and Accessibility (macOS). Anything else is refused, so
/// a page can't open arbitrary links or programs.
const LINKS: &[&str] = &[
    "https://github.com/wajenaqv/afterglow",
    "https://heywajih.com/", // Settings' "made by" (index.html .made-by)
    "https://console.cloud.google.com/",
    "https://entra.microsoft.com/",
    "https://developer.spotify.com/dashboard",
    "https://steamcommunity.com/dev/apikey",
    "https://steamcommunity.com/my/edit/settings",
    "ms-settings:privacy-notifications",
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation",
];

/// Open one of LINKS in the browser (or the OS settings page)
#[tauri::command]
pub fn open_link(url: String) -> Result<(), String> {
    let ok = LINKS.iter().any(|l| if l.starts_with("https://") { url.starts_with(l) } else { url == *l });
    if !ok {
        return Err("not a link AfterGlow opens".into());
    }
    open::that(url).map_err(|e| e.to_string())
}

// ---- the hover clock (src/wallpapers/hoverclock.js) ----

/// Settings → clock: when it shows, its style, corner, colour, fill, size and
/// hour format (the clock wallpaper uses style, colour, fill and hours too)
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Clock {
    pub on: bool,
    /// true: always shown in its corner; false: only while you hover it
    pub always: bool,
    /// one of CLOCK_STYLES (clockstyles.js STYLES)
    pub style: String,
    /// top-right, top-left, bottom-right or bottom-left
    pub corner: String,
    /// "wallpaper" (the palette of what's showing) or "brand" (white to green) or
    /// a colour of your own, "#rrggbb"
    pub colour: String,
    /// "gradient" (light at the top into the colour) or "solid"
    pub fill: String,
    /// small, medium, large or huge
    pub size: String,
    /// "auto" (the system's setting), "12" or "24" (24-hour, "military" time)
    pub hours: String,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            on: true,
            always: false,
            style: "slant".into(),
            corner: "top-right".into(),
            colour: "wallpaper".into(),
            fill: "gradient".into(),
            size: "medium".into(),
            hours: "auto".into(),
        }
    }
}

/// Keep in step with clockstyles.js STYLES. A saved style that isn't
/// listed shows slant, and the next save from Settings replaces it.
pub const CLOCK_STYLES: &[&str] = &[
    "text", "slant", "heywajih", "big", "lcd", "doom", "lean", "isometric", "flip-dot", "split-flap", "constellation", "circuit", "extruded", "hatch", "rain", "binary", "dial", "bars", "words",
];
pub const CORNERS: &[&str] = &["top-right", "top-left", "bottom-right", "bottom-left"];

/// Save the clock's settings and tell the wallpapers straight away
#[tauri::command]
pub fn set_clock(app: AppHandle, clock: Clock) -> Result<(), String> {
    let ok = CLOCK_STYLES.contains(&clock.style.as_str())
        && CORNERS.contains(&clock.corner.as_str())
        && (["wallpaper", "brand"].contains(&clock.colour.as_str()) || crate::apps::parse_colour(&clock.colour).is_some())
        && ["gradient", "solid"].contains(&clock.fill.as_str())
        && ["small", "medium", "large", "huge"].contains(&clock.size.as_str())
        && ["auto", "12", "24"].contains(&clock.hours.as_str());
    if !ok {
        return Err("unknown clock option".into());
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        // the clock and the now-playing card never share a corner
        if clock.corner == s.now_playing.corner {
            return Err("now playing is in that corner".into());
        }
        s.clock = clock.clone();
        // DeskPet makes room for the clock
        crate::deskpet::keep_clear(&mut s);
        s.clone()
    };
    settings::save(&app, &snapshot);
    crate::host::emit_to_walls(&app, "clock", clock);
    crate::deskpet::emit(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn steps_through_the_list_both_ways() {
        let list: Vec<String> = ["radar", "gone", "sakura", "silk"].iter().map(|s| s.to_string()).collect();
        assert_eq!(neighbour(&list, "radar", true).as_deref(), Some("sakura"));
        assert_eq!(neighbour(&list, "silk", true).as_deref(), Some("radar"));
        assert_eq!(neighbour(&list, "radar", false).as_deref(), Some("silk"));
        assert_eq!(neighbour(&list, "paws", true).as_deref(), Some("radar"));
        assert_eq!(neighbour(&list[..1], "radar", true), None);
        assert_eq!(neighbour(&[], "jellyfish", true).as_deref(), Some("big-jellyfish"));
    }
}
