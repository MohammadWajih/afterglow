// The wallpaper host: when and where the walls draw. The walls themselves are
// native (nativewall.rs, the `native/` crate: one thread draws every monitor,
// behind the desktop icons); since 0.2.0 there are no webview wallpapers
// (WS8-1: the web ones are in git history, the tag v0.1.25).
//
// Three background loops (plain threads):
//   cursor    every 33 ms: windows behind the icons get no mouse events, so we
//             read the cursor position and tell the walls which monitor it's
//             on and where (CSS px), or that it's gone
//   pause     every 1 s: pause everything when the tray says so, when a fullscreen
//             app or game is in front, or on battery; and any monitor whose
//             desktop is hidden behind app windows: one flag per monitor. With
//             OLED care on, also everything once you've been away a while (an
//             "oled" event tells the walls to go black)
//   monitors  every 3 s: if monitors were added, removed or moved, rebuild

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::platform;
use crate::settings::{self, Settings};

/// What the walls show: the wallpaper and its options.
struct Showing {
    wall: String,
    query: String,
}

impl Showing {
    fn from(s: &Settings) -> Self {
        Showing { wall: s.wallpaper.clone(), query: s.query() }
    }
}

/// A monitor, in physical pixels.
#[derive(Clone, PartialEq, Debug)]
struct Screen {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    scale: f64,
}

/// The walls: the monitors they draw. Pause flags and reasons are kept under
/// its label, which is new each time the walls are made (a rebuild, a wake).
#[derive(Clone)]
struct Wall {
    label: String,
    screens: Vec<Screen>,
}

/// Shared state (Tauri's `manage`): the walls, the saved settings and the
/// tray's Pause switch.
#[derive(Default)]
pub struct Host {
    walls: Mutex<Vec<Wall>>,
    /// The monitors the windows were built for
    screens: Mutex<Vec<Screen>>,
    /// The wallpaper, its options and the pause rules (settings.rs saves them)
    pub settings: Mutex<Settings>,
    /// Paused from the tray menu (not saved: AfterGlow always starts running)
    pub user_paused: AtomicBool,
    /// The tray menu is open or just closing (macOS, see menu_tracking)
    menu_busy: AtomicBool,
    /// Bumped each time the menu opens or closes, so an old delayed resume is ignored
    #[cfg(target_os = "macos")]
    menu_turn: AtomicUsize,
    /// What each window was last told (to log changes)
    pub(crate) last_paused: Mutex<std::collections::HashMap<String, Vec<bool>>>,
    /// Why each window's monitors are paused ("" = running), for Settings → performance
    pub(crate) reasons: Mutex<std::collections::HashMap<String, Vec<&'static str>>>,
    /// Bumped on every rebuild and wake, so the walls get fresh labels
    generation: AtomicUsize,
    /// Since when every monitor of the walls has been out of sight
    unseen_since: Mutex<std::collections::HashMap<String, std::time::Instant>>,
    /// The walls asleep (closed to give their memory back, see sleep_wall)
    asleep: Mutex<std::collections::HashSet<String>>,
}

pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let host = app.state::<Host>();
    *host.settings.lock().unwrap() = settings::load(app);
    build_walls(app)?;

    let a = app.clone();
    thread::spawn(move || cursor_loop(a));
    let a = app.clone();
    thread::spawn(move || pause_loop(a));
    let a = app.clone();
    thread::spawn(move || monitor_loop(a));
    #[cfg(target_os = "macos")]
    {
        let a = app.clone();
        thread::spawn(move || fullscreen_loop(a));
        let _ = MENU_APP.set(app.clone());
        platform::watch_menus(menu_tracking);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
static MENU_APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// macOS: hold the wallpapers still while AfterGlow's menu is open and while
/// it fades out, so drawing them doesn't compete with the menu (opening and
/// closing it stalled the screen for up to 0.9 s).
/// Called on the main thread when the menu opens (true) and closes (false).
#[cfg(target_os = "macos")]
fn menu_tracking(open: bool) {
    let Some(app) = MENU_APP.get() else { return };
    let host = app.state::<Host>();
    let turn = host.menu_turn.fetch_add(1, Ordering::SeqCst) + 1;
    if open {
        host.menu_busy.store(true, Ordering::SeqCst);
        let n = host.screens.lock().unwrap().len();
        crate::nativewall::paused(vec![true; n]);
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(900));
        let host = app.state::<Host>();
        // opened again meanwhile: that menu's own close will resume
        if host.menu_turn.load(Ordering::SeqCst) == turn {
            host.menu_busy.store(false, Ordering::SeqCst);
            apply_pause(&app);
        }
    });
}

pub fn stop(app: &AppHandle) {
    crate::nativewall::close();
    platform::restore_desktop();
    crate::syswall::forget_all(app);
}

/// Each monitor's size in physical px and its scale (syswall.rs draws a
/// still for each size)
pub(crate) fn screen_sizes(app: &AppHandle) -> Vec<(u32, u32, f64)> {
    app.state::<Host>().screens.lock().unwrap().iter().map(|s| (s.w, s.h, s.scale)).collect()
}

/// The cursor: physical px on Windows; points on macOS, which lays its
/// screens out in one space of points (see `local_in`). Tauri reports it on
/// macOS as points times the MAIN screen's scale.
pub(crate) fn cursor_now(app: &AppHandle) -> Option<(f64, f64)> {
    let pos = app.cursor_position().ok()?;
    if !cfg!(target_os = "macos") {
        return Some((pos.x, pos.y));
    }
    let main = app.primary_monitor().ok().flatten().map(|m| m.scale_factor()).unwrap_or(1.0);
    Some((pos.x / main, pos.y / main))
}

/// Where the cursor (from cursor_now) is over a rectangle given in its own
/// monitor's physical px (a wall, an edge strip; see `place`), in CSS px from
/// its top-left; None when it's outside.
pub(crate) fn cursor_in(cursor: (f64, f64), x: i32, y: i32, w: u32, h: u32, scale: f64) -> Option<(f64, f64)> {
    local_in(cfg!(target_os = "macos"), cursor, x, y, w, h, scale)
}

/// macOS (`points`): a monitor's position is points times its OWN scale, so
/// monitors with different scales share no pixel space. A 1x screen to the
/// right of a 2x MacBook starts at x = 1920 while the MacBook's own rectangle
/// runs to 3840: the cursor on the second screen was found "inside" the
/// MacBook's window, and the second screen's clock, card and corners never
/// heard it. There the rectangle is turned into points and compared with the
/// cursor in points.
fn local_in(points: bool, cursor: (f64, f64), x: i32, y: i32, w: u32, h: u32, scale: f64) -> Option<(f64, f64)> {
    local_on(points, cursor, x, y, w, h, scale, false)
}

/// local_in, and with `edge` a cursor ON the far right or bottom edge (one
/// past the last point) counts too, moved just inside. macOS can report a
/// cursor pushed into the bottom-right corner there, which belongs to no
/// screen: the corner heard "gone" and its list went out.
fn local_on(points: bool, (cx, cy): (f64, f64), x: i32, y: i32, w: u32, h: u32, scale: f64, edge: bool) -> Option<(f64, f64)> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let (lx, ly) = if points { (cx - x as f64 / s, cy - y as f64 / s) } else { ((cx - x as f64) / s, (cy - y as f64) / s) };
    let (cw, ch) = (w as f64 / s, h as f64 / s);
    if lx >= 0.0 && ly >= 0.0 && lx < cw && ly < ch {
        return Some((lx, ly));
    }
    (edge && lx >= 0.0 && ly >= 0.0 && lx <= cw && ly <= ch).then(|| (lx.min(cw - 0.5), ly.min(ch - 0.5)))
}

/// Native walls: the monitor the cursor is on (its place in the wall's list)
/// and where on it, CSS px. `points`: macOS (see `local_in`). Each monitor
/// is looked at on its own, not through the one entry's box round them all:
/// on macOS that box mixes scales, and a 1x screen beside a 2x MacBook was
/// never found (WS4). A cursor in no monitor is tried once more on their
/// far edges (`local_on`), so the edge two monitors share stays the next one's.
fn native_at(points: bool, pos: (f64, f64), walls: &[Wall]) -> Option<(usize, f32, f32)> {
    let screens = &walls.first()?.screens;
    let find = |edge: bool| screens.iter().enumerate().find_map(|(i, s)| local_on(points, pos, s.x, s.y, s.w, s.h, s.scale, edge).map(|(x, y)| (i, x as f32, y as f32)));
    find(false).or_else(|| find(true))
}

/// Is this spot of a monitor (CSS px, the monitor w x h) in one of its
/// corners, where a hover corner or the music card could be? More than the
/// corners' own zones (native/src/overlay/corners.rs: 110 wide, 90 at the
/// top, 140 at the bottom) and the largest card's cover (overlay/card.rs).
fn near_corner(x: f64, y: f64, w: f64, h: f64) -> bool {
    const REACH: f64 = 360.0;
    (x < REACH || x >= w - REACH) && (y < REACH || y >= h - REACH)
}

/// The monitors now, in physical pixels (x, y, w, h, scale): the screensaver's
pub fn screens_now(app: &AppHandle) -> Vec<(i32, i32, u32, u32, f64)> {
    current_screens(app).iter().map(|s| (s.x, s.y, s.w, s.h, s.scale)).collect()
}

fn current_screens(app: &AppHandle) -> Vec<Screen> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| Screen { x: m.position().x, y: m.position().y, w: m.size().width, h: m.size().height, scale: m.scale_factor() })
        .collect()
}

/// The walls for these monitors: one entry whatever their scales (one thread
/// draws every monitor). None without monitors.
fn plan_walls(screens: &[Screen], generation: usize) -> Vec<Wall> {
    if screens.is_empty() {
        return Vec::new();
    }
    vec![Wall { label: format!("wall-{generation}-0"), screens: screens.to_vec() }]
}

/// Close the walls and draw them again for the current monitors. A wallpaper
/// that can't be drawn (nativewall::why_not) leaves the system's own wallpaper.
fn build_walls(app: &AppHandle) -> tauri::Result<()> {
    let host = app.state::<Host>();
    let generation = host.generation.fetch_add(1, Ordering::Relaxed);
    let screens = current_screens(app);
    let showing = Showing::from(&host.settings.lock().unwrap());
    let why_not = crate::nativewall::why_not(&showing.wall, &showing.query);
    let drawn = why_not.is_none();
    crate::nativewall::set_mode(drawn);
    match &why_not {
        None => crate::alog!("afterglow: {} drawn natively", showing.wall),
        Some(why) => crate::alog!("afterglow: {} not drawn ({why}): the system's wallpaper shows", showing.wall),
    }
    let walls = if drawn { plan_walls(&screens, generation) } else { Vec::new() };
    crate::alog!("afterglow: {} monitor(s) {:?}", screens.len(), screens);

    // The new list first, before the walls close or open: the pause loop
    // runs on its own thread, and from here on a wake it asks for on old
    // walls finds them gone from the list and is dropped (wake_wall).
    *host.walls.lock().unwrap() = walls.clone();
    // Pause flags are kept per label and these are new labels: carry over
    // "every monitor paused" (a tray Pause during a rebuild must still hold
    // messages), drop the old labels (signals::watching reads them all, so a
    // stale "showing" made messages count as seen)
    {
        let mut last = host.last_paused.lock().unwrap();
        let all_paused = !last.is_empty() && last.values().all(|f| f.iter().all(|&p| p));
        last.clear();
        if all_paused {
            for w in &walls {
                last.insert(w.label.clone(), vec![true; w.screens.len()]);
            }
        }
        host.reasons.lock().unwrap().clear();
    }
    *host.screens.lock().unwrap() = screens;
    host.unseen_since.lock().unwrap().clear();
    host.asleep.lock().unwrap().clear();

    crate::nativewall::close();
    if !drawn {
        // nothing of ours on the desktop: the system's own wallpaper, as it was
        platform::restore_desktop();
        return Ok(());
    }
    open_native(app);
    // the system wallpaper: a still of this one, also on displays plugged in
    // later (this runs on every rebuild)
    crate::syswall::apply(app);
    Ok(())
}

/// The chosen wallpaper drawn natively on every monitor (nativewall.rs), with
/// the apps waiting right now.
fn open_native(app: &AppHandle) {
    let host = app.state::<Host>();
    let screens: Vec<(i32, i32, u32, u32, f64)> = host.screens.lock().unwrap().iter().map(|s| (s.x, s.y, s.w, s.h, s.scale)).collect();
    let (wall, query, fps, echo, clock, hover, now_playing, deskpet) = {
        let s = host.settings.lock().unwrap();
        (s.wallpaper.clone(), s.query(), s.fps, s.echo, s.clock.clone(), s.hover.clone(), s.now_playing.clone(), s.deskpet.clone())
    };
    let label = host.walls.lock().unwrap().first().map(|w| w.label.clone()).unwrap_or_default();
    if !crate::nativewall::open(app, &label, &screens, &wall, &query, fps) {
        // drawing is off now: made again, the walls leave the system's wallpaper
        rebuild(app);
        return;
    }
    crate::nativewall::reaction(&serde_json::json!({ "type": "echo", "on": echo }));
    // the corners' settings and the song, as the walls start
    let event = |name: &str, value: serde_json::Result<serde_json::Value>| crate::nativewall::event(name, value.unwrap_or_default());
    event("clock", serde_json::to_value(clock));
    event("hover", serde_json::to_value(hover));
    event("nowplaying-prefs", serde_json::to_value(now_playing));
    event("deskpet", serde_json::to_value(deskpet));
    if let Some(track) = crate::nowplaying::now_playing_state(app.clone()).track {
        event("nowplaying", serde_json::to_value(track));
    }
}

/// Every monitor has been covered by app windows (or a fullscreen app) for a
/// while: close the walls, which gives back what they held (their graphics
/// device and pictures). Nothing stands in for them: an extra window of ours
/// in the wallpaper layer made Explorer paint its own picture over everything.
fn sleep_wall(app: &AppHandle, wall: &Wall) {
    let host = app.state::<Host>();
    // a window from before the monitors changed: nothing to put to sleep
    if !host.walls.lock().unwrap().iter().any(|w| w.label == wall.label) {
        return;
    }
    if !host.asleep.lock().unwrap().insert(wall.label.clone()) {
        return;
    }
    crate::alog!("afterglow: {} asleep: covered for {} s", wall.label, unload_secs());
    crate::nativewall::close();
}

/// Its desktop shows again: the walls drawn afresh, under a new label. The
/// wallpaper starts from black, like at start.
fn wake_wall(app: &AppHandle, wall: &Wall) {
    let host = app.state::<Host>();
    if !host.asleep.lock().unwrap().remove(&wall.label) {
        return;
    }
    let generation = host.generation.fetch_add(1, Ordering::Relaxed);
    let index = wall.label.rsplit('-').next().unwrap_or("0");
    let mut woken = wall.clone();
    woken.label = format!("wall-{generation}-{index}");
    crate::alog!("afterglow: {} awake as {}", wall.label, woken.label);
    for w in host.walls.lock().unwrap().iter_mut().filter(|w| w.label == wall.label) {
        w.label = woken.label.clone();
    }
    // its pause flags move to the new label (the old one would read as a monitor forever)
    {
        let mut last = host.last_paused.lock().unwrap();
        if let Some(flags) = last.remove(&wall.label) {
            last.insert(woken.label.clone(), flags);
        }
        let mut reasons = host.reasons.lock().unwrap();
        if let Some(r) = reasons.remove(&wall.label) {
            reasons.insert(woken.label.clone(), r);
        }
    }
    open_native(app);
}

/// Is the cursor near a corner of the monitor it's on (whatever covers it)?
fn near_any_corner(pos: (f64, f64), walls: &[Wall]) -> bool {
    native_at(cfg!(target_os = "macos"), pos, walls).is_some_and(|(i, x, y)| walls.first().and_then(|w| w.screens.get(i)).is_some_and(|s| near_corner(x as f64, y as f64, s.w as f64 / s.scale, s.h as f64 / s.scale)))
}

/// Another app's window over a screen corner takes the cursor from the
/// corners there: the log names that app, once per app (macOS: the list in
/// the bottom-right corner flickered with nothing to see on screen; this says
/// what was there). Its name only, never a window title.
#[cfg(target_os = "macos")]
fn tell_corner_cover(told: &mut std::collections::HashSet<String>, pos: (f64, f64)) {
    if let Some(name) = platform::covering_app_at(pos.0, pos.1) {
        if told.insert(name.clone()) {
            crate::alog!("afterglow: corners: a window of \"{name}\" is over a screen corner, so the corners there don't hear the cursor");
        }
    }
}

/// (Windows: the taskbar and windows there are plain to see)
#[cfg(not(target_os = "macos"))]
fn tell_corner_cover(_told: &mut std::collections::HashSet<String>, _pos: (f64, f64)) {}

fn cursor_loop(app: AppHandle) {
    let mut last: Option<((f64, f64), bool, bool)> = None;
    let mut was_down = false;
    let mut covers_told = std::collections::HashSet::<String>::new();
    loop {
        thread::sleep(Duration::from_millis(33));
        let Some(pos) = cursor_now(&app) else { continue };
        // A click on the bare desktop: the walls take no mouse events, so the
        // button is watched here (DeskPet: a click on the pet opens its job)
        let down = platform::main_button_down();
        let clicked = down && !was_down;
        was_down = down;
        if clicked && crate::nativewall::mode() && platform::desktop_at(pos.0, pos.1) {
            let walls = app.state::<Host>().walls.lock().unwrap().clone();
            if let Some((monitor, x, y)) = native_at(cfg!(target_os = "macos"), pos, &walls) {
                crate::nativewall::event("click", serde_json::json!({ "monitor": monitor, "x": x, "y": y }));
            }
        }
        // read only when a corner needs it (one cheap call either way)
        let ctrl = app.state::<Host>().settings.lock().unwrap().hover.hold_ctrl && platform::ctrl_held();
        // The wallpaper hears the cursor only where the desktop itself is under
        // it: over a window, a menu, the taskbar or the menu bar it's "gone",
        // so a menu in a screen corner never fires the hover corner behind it
        // (nor marks a lantern seen through a window).
        let desktop = platform::desktop_at(pos.0, pos.1);
        // sent again when Ctrl is pressed or let go, or a window opens or
        // closes under a still cursor
        if last == Some((pos, ctrl, desktop)) {
            continue;
        }
        last = Some((pos, ctrl, desktop));
        crate::edge::cursor(&app, pos);

        if crate::nativewall::mode() {
            // which monitor, and where on it (CSS px)
            let walls = app.state::<Host>().walls.lock().unwrap().clone();
            let at = if desktop { native_at(cfg!(target_os = "macos"), pos, &walls) } else { None };
            if !desktop && near_any_corner(pos, &walls) {
                tell_corner_cover(&mut covers_told, pos);
            }
            // The icons are part of the desktop, so resting on one that sits
            // in a corner used to run that corner. The corners don't hear
            // the cursor while it's on an icon (asked only when the cursor
            // has moved, over the desktop, near a corner: a look takes 2 ms).
            let near = at.is_some_and(|(i, x, y)| walls.first().and_then(|w| w.screens.get(i)).is_some_and(|s| near_corner(x as f64, y as f64, s.w as f64 / s.scale, s.h as f64 / s.scale)));
            let icon = near && platform::desktop_icon_at(pos.0, pos.1);
            crate::nativewall::cursor(at, ctrl, icon);
        }
    }
}

/// Make the walls again (on the main thread), e.g. after they stopped.
pub fn rebuild(app: &AppHandle) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(e) = build_walls(&a) {
            crate::alog!("afterglow: rebuilding wallpapers failed: {e}");
        }
    });
}

/// Show the chosen wallpaper (after Settings or the tray changed it): in
/// place when the walls are drawing, else the walls made again.
pub fn show_wallpaper(app: &AppHandle) {
    let showing = Showing::from(&app.state::<Host>().settings.lock().unwrap());
    let drawable = crate::nativewall::wanted(&showing.wall, &showing.query);
    if drawable != crate::nativewall::mode() {
        // drawn to not drawn or back: the walls open or close
        rebuild(app);
        return;
    }
    if drawable {
        let fps = app.state::<Host>().settings.lock().unwrap().fps;
        if !crate::nativewall::scene(&showing.wall, &showing.query, fps) {
            rebuild(app);
        } else {
            crate::syswall::apply(app);
        }
    } else {
        let why = crate::nativewall::why_not(&showing.wall, &showing.query).unwrap_or_default();
        crate::alog!("afterglow: {} not drawn ({why}): the system's wallpaper shows", showing.wall);
    }
}

/// Send one of the app's events to the walls: a reaction, the echo switch,
/// the corners' settings, the song, OLED care.
pub fn emit_to_walls<S: Serialize>(_app: &AppHandle, event: &str, payload: S) {
    if !crate::nativewall::mode() {
        return;
    }
    if let Ok(value) = serde_json::to_value(&payload) {
        crate::screensaver::forward(_app, event, &value);
        match event {
            "reaction" => crate::nativewall::reaction(&value),
            // the "echo new messages" switch: its payload is just on or off
            "echo" => crate::nativewall::reaction(&serde_json::json!({ "type": "echo", "on": value })),
            // the corners and OLED care: the same events, the same JSON
            "clock" | "hover" | "nowplaying" | "nowplaying-prefs" | "deskpet" | "oled" => crate::nativewall::event(event, value),
            _ => {}
        }
    }
}

/// OLED care, for the walls (their overlay goes black while it rests).
#[derive(Serialize, Clone)]
struct Oled {
    on: bool,
    rest: bool,
}

/// How long without keyboard or mouse before OLED care rests the screen, in
/// seconds (AFTERGLOW_REST_SECS overrides it for testing).
fn rest_secs(minutes: u32) -> f64 {
    std::env::var("AFTERGLOW_REST_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(minutes as f64 * 60.0)
}

fn resting(oled: bool, idle: f64, after: f64) -> bool {
    oled && idle >= after
}

/// OLED care has the screen resting right now
pub fn resting_now(app: &AppHandle) -> bool {
    // the screensaver is up: no edge light or desk pet over it either
    if crate::screensaver::running() {
        return true;
    }
    let (oled, minutes) = {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        (s.oled, s.oled_minutes)
    };
    resting(oled, platform::idle_seconds(), rest_secs(minutes))
}

/// Per monitor: is a fullscreen app showing on it? macOS only; on Windows
/// the fullscreen rule pauses every monitor (see apply_pause).
fn fullscreen_each(rects: &[(i32, i32, u32, u32, f64)]) -> Vec<bool> {
    #[cfg(target_os = "macos")]
    return platform::fullscreen_on(rects);
    #[cfg(not(target_os = "macos"))]
    return vec![false; rects.len()];
}

/// How long the walls stay open while every monitor is covered (they sleep
/// after that, to give the memory back). 5 minutes; `AFTERGLOW_UNLOAD_SECS`
/// overrides it for testing (negative = never).
fn unload_secs() -> i64 {
    std::env::var("AFTERGLOW_UNLOAD_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(300)
}

/// Work out whether wallpapers should be paused and tell them. Also called
/// straight away from the tray when Pause is toggled.
pub fn apply_pause(app: &AppHandle) {
    let host = app.state::<Host>();
    let (rule_fullscreen, rule_battery, rule_covered, oled, oled_minutes) = {
        let s = host.settings.lock().unwrap();
        (s.pause_fullscreen, s.pause_on_battery, s.pause_covered, s.oled, s.oled_minutes)
    };
    // OLED care: away long enough, so the screen goes black (and pauses).
    // Sent every time, like "paused" below, so new windows learn it too
    let rest = resting(oled, platform::idle_seconds(), rest_secs(oled_minutes));
    emit_to_walls(app, "oled", Oled { on: oled, rest });
    // Everything pauses (and why)...
    // the screensaver covers every monitor: the walls behind it rest (and
    // sleep after a while, like covered ones)
    let saver = crate::screensaver::running();
    let why = if saver {
        "screensaver"
    } else if host.user_paused.load(Ordering::Relaxed) {
        "you"
    } else if rule_fullscreen && !cfg!(target_os = "macos") && platform::fullscreen_app_in_front() {
        // Windows only says "something is fullscreen", not where
        "fullscreen"
    } else if rule_battery && platform::on_battery() {
        "battery"
    } else if rest {
        "resting"
    } else {
        ""
    };
    let all = !why.is_empty();
    // ...or just the monitors with a fullscreen app (macOS can tell which
    // display it's on) or whose desktop is hidden behind app windows
    let walls = host.walls.lock().unwrap().clone();
    // only the windows that exist now (a label left behind would count as a monitor)
    host.last_paused.lock().unwrap().retain(|label, _| walls.iter().any(|w| &w.label == label));
    host.reasons.lock().unwrap().retain(|label, _| walls.iter().any(|w| &w.label == label));
    for wall in walls {
        let rects: Vec<(i32, i32, u32, u32, f64)> = wall.screens.iter().map(|s| (s.x, s.y, s.w, s.h, s.scale)).collect();
        let full = if rule_fullscreen && !all { fullscreen_each(&rects) } else { vec![false; rects.len()] };
        // looked at even while everything is paused: a game in front pauses
        // every monitor, but only the one it covers is out of sight
        let covered_now = if rule_covered { platform::covered(&rects) } else { vec![false; rects.len()] };
        let covered = if all { vec![false; rects.len()] } else { covered_now.clone() };
        let hidden: Vec<Option<&'static str>> =
            full.iter().zip(&covered).map(|(&f, &c)| if f { Some("fullscreen") } else if c { Some("covered") } else { None }).collect();
        // one flag per monitor, in the walls' order.
        // Sent every time (not only on change): a window that just loaded
        // learns the current state within one tick
        let flags: Vec<bool> = hidden.iter().map(|h| all || h.is_some()).collect();
        let reasons = hidden.iter().map(|h| if all { why } else { h.unwrap_or("") }).collect();
        host.reasons.lock().unwrap().insert(wall.label.clone(), reasons);
        {
            let mut last = host.last_paused.lock().unwrap();
            if last.get(&wall.label) != Some(&flags) {
                crate::alog!("afterglow: {} paused per monitor: {:?}", wall.label, flags);
                last.insert(wall.label.clone(), flags.clone());
            }
        }
        // the menu's hold isn't in last_paused: you're still watching, so
        // messages must not count as missed
        let menu = host.menu_busy.load(Ordering::SeqCst);
        let told: Vec<bool> = flags.iter().map(|&f| f || menu).collect();
        crate::nativewall::paused(told);
        // every monitor covered by windows or a fullscreen app (not OLED
        // care resting: closed walls would show Windows' own picture there,
        // not its black) long enough: the walls sleep; any of them back: they wake
        let covered_all = saver || full.iter().zip(&covered_now).all(|(&f, &c)| f || c);
        if covered_all {
            let since = *host.unseen_since.lock().unwrap().entry(wall.label.clone()).or_insert_with(std::time::Instant::now);
            if unload_secs() >= 0 && since.elapsed().as_secs() as i64 >= unload_secs() {
                sleep_wall(app, &wall);
            }
        } else {
            host.unseen_since.lock().unwrap().remove(&wall.label);
            wake_wall(app, &wall);
        }
    }
}

// ---- Settings → performance ----

/// Why each monitor of the walls is paused, in their order
/// ("" = running): "you", "fullscreen", "battery", "resting" or "covered"
pub fn pause_reasons(app: &AppHandle, label: &str) -> Vec<String> {
    app.state::<Host>().reasons.lock().unwrap().get(label).map(|r| r.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

/// The Pause switch (the tray's and Settings')
#[tauri::command]
pub fn set_paused(app: AppHandle, on: bool) {
    app.state::<Host>().user_paused.store(on, Ordering::Relaxed);
    apply_pause(&app);
    crate::tray::sync(&app);
}

#[derive(Serialize)]
pub struct PowerScreen {
    w: u32,
    h: u32,
    /// "" running, else you, fullscreen, battery, covered or resting
    reason: &'static str,
    /// "gpu", "cpu" or "" (not reported)
    renderer: String,
}

#[derive(Serialize)]
pub struct PowerState {
    paused: bool,
    screens: Vec<PowerScreen>,
    has_battery: bool,
    os: &'static str,
    /// AfterGlow's share of the whole CPU, percent (None: not known here)
    cpu: Option<f64>,
}

#[tauri::command]
pub fn power_state(app: AppHandle) -> PowerState {
    let host = app.state::<Host>();
    let walls = host.walls.lock().unwrap().clone();
    let reasons = host.reasons.lock().unwrap().clone();
    // what the walls draw on, as they report it (one renderer for every monitor)
    let renderer = crate::extras::wall_drawing().map(|d| d.renderer.to_string()).unwrap_or_default();
    let mut screens = Vec::new();
    for wall in &walls {
        for (i, s) in wall.screens.iter().enumerate() {
            screens.push(PowerScreen { w: s.w, h: s.h, reason: reasons.get(&wall.label).and_then(|r| r.get(i)).copied().unwrap_or(""), renderer: renderer.clone() });
        }
    }
    PowerState {
        paused: host.user_paused.load(Ordering::Relaxed),
        screens,
        has_battery: platform::has_battery(),
        os: std::env::consts::OS,
        cpu: cpu_percent(),
    }
}

/// The CPU used since the last call (Settings asks every 2 s)
fn cpu_percent() -> Option<f64> {
    static LAST: Mutex<Option<(std::time::Instant, f64)>> = Mutex::new(None);
    let total = platform::cpu_seconds()?;
    let now = std::time::Instant::now();
    let before = LAST.lock().unwrap().replace((now, total));
    let (at, used) = before?;
    let secs = now.duration_since(at).as_secs_f64();
    // too close together, or so long ago that it's another visit to the page
    if !(0.5..30.0).contains(&secs) {
        return None;
    }
    let cores = thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    Some(((total - used).max(0.0) / secs / cores * 100.0).min(100.0))
}

/// macOS: hide a display's wall window while a fullscreen app is in front of
/// it. The window is on every Space, fullscreen ones included, and showed
/// through the see-through strip beside the notch. Checked every 250 ms so
/// the jellies are back soon after swiping out of fullscreen.
#[cfg(target_os = "macos")]
fn fullscreen_loop(app: AppHandle) {
    // what the walls' windows were last told, under the walls' label (a new
    // label after a rebuild or a wake: new windows, shown, told again)
    let mut native_shown: Option<(String, Vec<bool>)> = None;
    let mut tick = 0u32;
    loop {
        thread::sleep(Duration::from_millis(250));
        // about once a second: black system wallpaper on the Space we're on
        tick += 1;
        // (not while the menu is open: the check waits on the window server)
        if tick % 4 == 0 && !app.state::<Host>().menu_busy.load(Ordering::SeqCst) {
            let _ = app.run_on_main_thread(platform::keep_desktop);
        }
        let walls = app.state::<Host>().walls.lock().unwrap().clone();
        for wall in walls {
            let rects: Vec<(i32, i32, u32, u32, f64)> = wall.screens.iter().map(|s| (s.x, s.y, s.w, s.h, s.scale)).collect();
            let full = platform::fullscreen_on(&rects);
            // one entry, but a window per monitor, each hidden on its own
            let each: Vec<bool> = full.iter().map(|&f| !f).collect();
            // (a hidden one is told again each time: windows still opening miss it)
            let hidden = each.iter().any(|&on| !on);
            if hidden || native_shown.as_ref() != Some(&(wall.label.clone(), each.clone())) {
                // logged on a change only (the Mac kit reads it: numbers
                // taken under a fullscreen app measure a hidden wall)
                if native_shown.as_ref().map(|(_, was)| was) != Some(&each) {
                    crate::alog!("afterglow: native wall shown per monitor: {each:?} (false: hidden under a fullscreen app)");
                }
                crate::nativewall::show(each.clone());
                native_shown = Some((wall.label.clone(), each));
            }
        }
    }
}

fn pause_loop(app: AppHandle) {
    loop {
        apply_pause(&app);
        // native walls that stopped by themselves are drawn again (nativewall.rs)
        crate::nativewall::watch(|| rebuild(&app));
        crate::hover::tick(&app);
        crate::signals::replay_missed(&app);
        crate::tray::close_idle_settings(&app);
        // a sleeping window wakes as soon as its desktop shows: look again
        // every quarter second until the next full tick
        for _ in 0..4 {
            thread::sleep(Duration::from_millis(250));
            if !app.state::<Host>().asleep.lock().unwrap().is_empty() {
                apply_pause(&app);
            }
        }
    }
}

fn monitor_loop(app: AppHandle) {
    loop {
        thread::sleep(Duration::from_secs(3));
        let now = current_screens(&app);
        let known = app.state::<Host>().screens.lock().unwrap().clone();
        if now != known && !now.is_empty() {
            // windows are created and attached on the main thread (required on macOS)
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(e) = build_walls(&a) {
                    crate::alog!("afterglow: rebuilding wallpapers failed: {e}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_are_looked_for_only_in_the_corners() {
        use super::near_corner;
        let (w, h) = (2560.0, 1440.0);
        // every hover corner zone is inside
        for (x, y) in [(0.0, 0.0), (109.0, 89.0), (2451.0, 89.0), (109.0, 1301.0), (2559.0, 1439.0)] {
            assert!(near_corner(x, y, w, h), "{x}, {y}");
        }
        // the middle, and the middle of each side, are not
        for (x, y) in [(1280.0, 720.0), (1280.0, 10.0), (10.0, 720.0), (2550.0, 720.0), (1280.0, 1430.0)] {
            assert!(!near_corner(x, y, w, h), "{x}, {y}");
        }
    }

    use super::local_in;

    #[test]
    fn a_second_mac_screen_with_another_scale_gets_its_own_cursor() {
        // a 2x MacBook (1920 x 1243 pt) and a 1x screen to its right
        let book = (0, 0, 3840, 2486, 2.0);
        let ext = (1920, 0, 2560, 1440, 1.0);
        let on_ext = (2500.0, 300.0); // points
        let hit = |r: (i32, i32, u32, u32, f64)| local_in(true, on_ext, r.0, r.1, r.2, r.3, r.4);
        assert_eq!(hit(book), None);
        assert_eq!(hit(ext), Some((580.0, 300.0)));
        // on the MacBook: CSS px are points
        assert_eq!(local_in(true, (100.0, 50.0), book.0, book.1, book.2, book.3, book.4), Some((100.0, 50.0)));
    }

    #[test]
    fn windows_stays_in_physical_px() {
        // 150% monitor at x = -1080: CSS px = physical / scale
        assert_eq!(local_in(false, (-930.0, 300.0), -1080, 0, 1620, 2880, 1.5), Some((100.0, 200.0)));
        assert_eq!(local_in(false, (600.0, 300.0), -1080, 0, 1620, 2880, 1.5), None);
    }

    use super::{Screen, native_at, plan_walls};

    fn screen(x: i32, y: i32, w: u32, h: u32, scale: f64) -> Screen {
        Screen { x, y, w, h, scale }
    }

    #[test]
    fn native_cursor_finds_its_monitor_on_windows_with_mixed_scales() {
        // a 4K monitor at 150% on the left, a 1080p one at 100% on the right, a
        // portrait one at 125% above the right one (physical px, as Windows lays them)
        let screens = [screen(-3840, 0, 3840, 2160, 1.5), screen(0, 0, 1920, 1080, 1.0), screen(0, -1920, 1080, 1920, 1.25)];
        let walls = plan_walls(&screens, 0);
        assert_eq!(walls.len(), 1, "native: one wall over every monitor");
        // CSS px = physical px from the monitor's top-left / its scale
        assert_eq!(native_at(false, (-3840.0 + 300.0, 150.0), &walls), Some((0, 200.0, 100.0)));
        assert_eq!(native_at(false, (100.0, 50.0), &walls), Some((1, 100.0, 50.0)));
        assert_eq!(native_at(false, (500.0, -1920.0 + 250.0), &walls), Some((2, 400.0, 200.0)));
        // the last pixel of a monitor and the first of the next
        assert_eq!(native_at(false, (-1.0, 0.0), &walls).map(|a| a.0), Some(0));
        assert_eq!(native_at(false, (0.0, 0.0), &walls).map(|a| a.0), Some(1));
        // inside the walls' box but on no monitor (the gap left of the portrait one's top)
        assert_eq!(native_at(false, (-100.0, -100.0), &walls), None);
        assert_eq!(native_at(false, (5000.0, 0.0), &walls), None);
    }

    #[test]
    fn native_cursor_on_one_monitor_is_its_css_px() {
        let walls = plan_walls(&[screen(0, 0, 2880, 1800, 2.0)], 0);
        assert_eq!(native_at(false, (2878.0, 1798.0), &walls), Some((0, 1439.0, 899.0)));
        // on the far edge itself (one past the last pixel) it's still this monitor's; past it, nobody's
        assert_eq!(native_at(false, (2880.0, 10.0), &walls), Some((0, 1439.5, 5.0)));
        assert_eq!(native_at(false, (2881.0, 10.0), &walls), None);
    }

    /// macOS: a cursor pushed into a screen's bottom-right corner can be
    /// reported on the edge itself, one point past the screen; it was found
    /// on no screen, so the corner there heard "gone". It counts as the
    /// corner now, and an edge two screens share stays the next one's.
    #[test]
    fn a_cursor_on_a_macs_far_edge_is_still_on_its_screen() {
        let walls = plan_walls(&[screen(0, 0, 2880, 1800, 2.0), screen(1440, 0, 1920, 1080, 1.0)], 0);
        // the MacBook alone: 1440 x 900 points
        let alone = plan_walls(&[screen(0, 0, 2880, 1800, 2.0)], 0);
        assert_eq!(native_at(true, (1440.0, 900.0), &alone), Some((0, 1439.5, 899.5)));
        assert_eq!(native_at(true, (1439.5, 899.5), &alone), Some((0, 1439.5, 899.5)));
        assert_eq!(native_at(true, (1441.0, 900.0), &alone), None);
        // beside a 1x screen (it starts at 1440 points): the shared edge is the second's
        assert_eq!(native_at(true, (1440.0, 500.0), &walls).map(|a| a.0), Some(1));
        // the MacBook's bottom edge, below which there is no screen
        assert_eq!(native_at(true, (1400.0, 900.0), &walls), Some((0, 1400.0, 899.5)));
    }

    #[test]
    fn native_cursor_on_a_second_mac_screen_with_another_scale() {
        // macOS: positions are points times each screen's own scale; the cursor is in points.
        // A 2x MacBook (1920 x 1243 pt) and a 1x screen to its right at x = 1920 pt.
        let screens = [screen(0, 0, 3840, 2486, 2.0), screen(1920, 0, 2560, 1440, 1.0)];
        let walls = plan_walls(&screens, 0);
        assert_eq!(native_at(true, (100.0, 50.0), &walls), Some((0, 100.0, 50.0)));
        assert_eq!(native_at(true, (2500.0, 300.0), &walls), Some((1, 580.0, 300.0)));
    }

    use super::resting;

    #[test]
    fn rests_only_with_oled_care_on_and_after_the_wait() {
        assert!(!resting(false, 9999.0, 300.0));
        assert!(!resting(true, 299.0, 300.0));
        assert!(resting(true, 300.0, 300.0));
    }
}
