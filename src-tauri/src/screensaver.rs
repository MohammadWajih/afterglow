// The screensaver: the walls above everything, on every monitor, until you're
// back (Settings → screensaver, src/screensaverpage.js; the drawing is the
// native crate's cover mode, native/src/cover.rs).
//
// Who starts it:
//   - Windows: Windows itself. AfterGlow.scr (a copy of AfterGlow's own exe,
//     main.rs) is set as Windows' screensaver; when Windows starts it, it asks
//     the running AfterGlow over the endpoint (`{"do":"screensaver"}`) and
//     waits until it's over. Windows then also locks, if "lock" is on. Under
//     a company policy that sets the screensaver, AfterGlow keeps its own
//     timer instead.
//   - macOS: AfterGlow's own timer (a .saver can't be made without Apple's
//     paid signing). Apple's own screensaver should be set to Never: if it
//     starts anyway, ours steps aside.
//   - By hand: Settings' "start now", the tray, a shortcut, a hover corner.
//
// While it runs the wallpaper behind the icons is paused (host.rs, reason
// "screensaver") and sleeps after a while like a covered one; nothing is
// marked seen; new messages pulse on it or wait for later (`new_messages`).

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

use crate::host::{self, Host};
use crate::settings;

/// What Settings → screensaver saves (`settings.screensaver`)
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// AfterGlow is the screensaver
    pub on: bool,
    /// minutes without input before it starts
    pub after: u32,
    /// lock when it ends (Windows asks for the password; the Mac locks)
    pub lock: bool,
    /// which wallpaper: "same" (as the desktop) | "one" (`wallpaper`) | "turns" (`turns`)
    pub show: String,
    pub wallpaper: String,
    pub turns: Vec<String>,
    /// minutes before the next one when taking turns
    pub turn_minutes: u32,
    /// "desktop" (its options as on the desktop) | "brand" (AfterGlow green) | "own" (its own colours)
    pub colours: String,
    /// "full" | "dimmer" | "dim"
    pub brightness: String,
    /// "all" | "main" (the others black)
    pub monitors: String,
    /// "off" | "corner" | "centre"
    pub clock: String,
    pub clock_style: String,
    pub clock_size: String,
    pub clock_hours: String,
    /// "wallpaper" | "brand" | "#rrggbb"
    pub clock_colour: String,
    pub clock_date: bool,
    /// waiting apps: "lanterns" | "both" (lanterns and a list) | "list" | "none"
    pub waiting: String,
    /// where the list goes: "centre" (under the clock) or a corner
    pub list_at: String,
    /// "small" | "big" (readable from across the room)
    pub list_size: String,
    pub list_count: bool,
    pub list_ago: bool,
    pub list_jobs: bool,
    /// new messages while it runs: "live" (they pulse) | "later" (kept for when you're back)
    pub new_messages: String,
    /// after a while: "keep" (going) | "black" | "sleep" (the screen)
    pub then: String,
    /// ...after this many minutes
    pub then_after: u32,
    /// on battery: "same" | "slow" (a lower frame rate) | "black"
    pub battery: String,
    /// "any" (a key, a click or a move ends it) | "keys" (a key or a click only)
    pub ends: String,
    /// don't start while a video or call keeps the screen on, an app is
    /// fullscreen, the microphone or camera is in use
    pub hold_video: bool,
    pub hold_fullscreen: bool,
    pub hold_calls: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            on: false,
            after: 10,
            lock: true,
            show: "same".into(),
            wallpaper: String::new(),
            turns: Vec::new(),
            turn_minutes: 5,
            colours: "desktop".into(),
            brightness: "full".into(),
            monitors: "all".into(),
            clock: "centre".into(),
            clock_style: "heywajih".into(),
            clock_size: "large".into(),
            clock_hours: "auto".into(),
            clock_colour: "wallpaper".into(),
            clock_date: true,
            waiting: "lanterns".into(),
            list_at: "centre".into(),
            list_size: "big".into(),
            list_count: true,
            list_ago: true,
            list_jobs: true,
            new_messages: "live".into(),
            then: "black".into(),
            then_after: 30,
            battery: "same".into(),
            ends: "any".into(),
            hold_video: true,
            hold_fullscreen: true,
            hold_calls: true,
        }
    }
}

pub const AFTER: &[u32] = &[1, 5, 10, 15, 30, 60];
pub const THEN_AFTER: &[u32] = &[10, 30, 60, 120];
pub const TURN_MINUTES: &[u32] = &[2, 5, 10, 30];
const CORNERS: &[&str] = &["top-left", "top-right", "bottom-left", "bottom-right"];

fn one_of(v: &mut String, choices: &[&str]) {
    if !choices.contains(&v.as_str()) {
        *v = choices[0].to_string();
    }
}

impl Prefs {
    /// Anything unknown back to a default (an old or hand-edited file)
    pub fn tidy(&mut self) {
        let d = Prefs::default();
        if !AFTER.contains(&self.after) {
            self.after = d.after;
        }
        if !THEN_AFTER.contains(&self.then_after) {
            self.then_after = d.then_after;
        }
        if !TURN_MINUTES.contains(&self.turn_minutes) {
            self.turn_minutes = d.turn_minutes;
        }
        one_of(&mut self.show, &["same", "one", "turns"]);
        one_of(&mut self.colours, &["desktop", "brand", "own"]);
        one_of(&mut self.brightness, &["full", "dimmer", "dim"]);
        one_of(&mut self.monitors, &["all", "main"]);
        one_of(&mut self.clock, &["centre", "corner", "off"]);
        one_of(&mut self.clock_size, &["large", "medium", "huge"]);
        one_of(&mut self.clock_hours, &["auto", "12", "24"]);
        if !(self.clock_colour == "wallpaper" || self.clock_colour == "brand" || is_hex(&self.clock_colour)) {
            self.clock_colour = d.clock_colour;
        }
        if !crate::extras::CLOCK_STYLES.contains(&self.clock_style.as_str()) {
            self.clock_style = d.clock_style;
        }
        one_of(&mut self.waiting, &["lanterns", "both", "list", "none"]);
        if !(self.list_at == "centre" || CORNERS.contains(&self.list_at.as_str())) {
            self.list_at = d.list_at;
        }
        one_of(&mut self.list_size, &["big", "small"]);
        one_of(&mut self.new_messages, &["live", "later"]);
        one_of(&mut self.then, &["black", "keep", "sleep"]);
        one_of(&mut self.battery, &["same", "slow", "black"]);
        one_of(&mut self.ends, &["any", "keys"]);
        if !self.wallpaper.is_empty() && !settings::is_known(&self.wallpaper) {
            self.wallpaper.clear();
        }
        self.turns.retain(|w| settings::is_known(w));
        self.turns.dedup();
    }

    fn lanterns(&self) -> bool {
        matches!(self.waiting.as_str(), "lanterns" | "both")
    }

    fn list(&self) -> bool {
        matches!(self.waiting.as_str(), "list" | "both")
    }

    /// Where the list goes: not on the clock's corner (the clock wins it)
    fn list_corner(&self) -> &str {
        if self.list_at == "centre" && self.clock != "centre" {
            "top-left"
        } else if self.clock == "corner" && self.list_at == "top-right" {
            "top-left"
        } else {
            &self.list_at
        }
    }
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

// ---- running ----

/// It runs now
static RUNNING: AtomicBool = AtomicBool::new(false);

/// How it was started
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    /// Windows started AfterGlow.scr, which asked us (Windows locks by itself)
    Windows,
    /// our own timer (macOS; Windows under a company policy)
    Timer,
    /// start now: Settings, the tray, a shortcut, a hover corner
    Hand,
}

struct Run {
    by: By,
    started: Instant,
    /// the wallpaper on show, and when it came on
    wall: String,
    since: Instant,
    /// gone black ("then" or on battery)
    black: bool,
    #[cfg(any(windows, target_os = "macos"))]
    walls: afterglow_native::wall::Walls,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);
/// Why it didn't start, or why it stopped (for Settings)
static LAST: Mutex<String> = Mutex::new(String::new());

pub fn running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// New messages pulse on it while it runs, so they aren't missed (signals::watching)
pub fn live_pulses(app: &AppHandle) -> bool {
    running() && prefs(app).new_messages == "live"
}

fn prefs(app: &AppHandle) -> Prefs {
    app.state::<Host>().settings.lock().unwrap().screensaver.clone()
}

/// The wallpaper `id` with its options for the screensaver
fn query_for(s: &settings::Settings, id: &str, colours: &str) -> String {
    let mut opts: Vec<(String, String)> = match colours {
        "own" => Vec::new(),
        _ => s.options.get(id).map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
    };
    if colours == "brand" {
        opts.retain(|(k, _)| k != "tint");
        opts.push(("tint".into(), "green".into()));
    }
    if s.renderer != "auto" {
        opts.push(("render".into(), s.renderer.clone()));
    }
    opts.iter().filter(|(k, v)| settings::safe(k) && settings::safe(v)).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// Which wallpaper shows first
fn first_wall(s: &settings::Settings) -> String {
    let p = &s.screensaver;
    match p.show.as_str() {
        "one" if !p.wallpaper.is_empty() => p.wallpaper.clone(),
        "turns" => p.turns.first().cloned().unwrap_or_else(|| s.wallpaper.clone()),
        _ => s.wallpaper.clone(),
    }
}

/// The next one when taking turns
fn next_wall(p: &Prefs, now: &str) -> Option<String> {
    if p.show != "turns" || p.turns.len() < 2 {
        return None;
    }
    let i = p.turns.iter().position(|w| w == now).map_or(0, |i| (i + 1) % p.turns.len());
    Some(p.turns[i].clone())
}

/// What the clock shows on the screensaver (the overlay's "clock" event)
fn clock_event(p: &Prefs) -> serde_json::Value {
    serde_json::json!({
        "on": p.clock != "off", "always": true, "style": p.clock_style,
        "corner": if p.clock == "centre" { "centre" } else { "top-right" },
        "colour": p.clock_colour, "fill": "gradient", "size": p.clock_size, "hours": p.clock_hours, "date": p.clock_date,
    })
}

/// The waiting list (the overlay's "hover" event: one corner, shown still)
fn hover_event(p: &Prefs) -> serde_json::Value {
    let corners = if p.list() { serde_json::json!({ p.list_corner(): "list" }) } else { serde_json::json!({}) };
    serde_json::json!({
        "on": true, "corners": corners, "list_lines": if p.list_size == "big" { 6 } else { 8 }, "list_jobs": p.list_jobs,
        "list_ago": p.list_ago, "list_count": p.list_count, "list_big": p.list_size == "big",
        "hold_ctrl": false, "colour": "wallpaper", "fade": false, "haze": "soft", "unlit": "faint",
    })
}

fn dim_of(p: &Prefs) -> f64 {
    match p.brightness.as_str() {
        "dimmer" => 0.3,
        "dim" => 0.55,
        _ => 0.0,
    }
}

/// Start it. Err: why not (already running, nothing to draw ...).
pub fn start(app: &AppHandle, by: By) -> Result<(), String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use afterglow_native::apps::Reaction;
        use afterglow_native::cover::Cover;
        use afterglow_native::wall::{Calls, Msg, Options, Rect, Walls};

        let mut run = RUN.lock().unwrap();
        if run.is_some() {
            return Err("it's already running".into());
        }
        let (p, wall, query, fps) = {
            let host = app.state::<Host>();
            let s = host.settings.lock().unwrap();
            let wall = first_wall(&s);
            (s.screensaver.clone(), wall.clone(), query_for(&s, &wall, &s.screensaver.colours), s.fps)
        };
        if let Some(why) = crate::nativewall::why_not(&wall, &query) {
            return Err(why);
        }
        let screens = host::screens_now(app);
        if screens.is_empty() {
            return Err("no monitors".into());
        }
        let monitors = screens.iter().map(|&(x, y, w, h, scale)| Rect { x, y, w, h, scale: scale as f32 }).collect();
        let opts = query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let options = Options { scene: wall.clone(), opts, monitors, behind_icons: false, cover: Some(Cover { move_wakes: p.ends == "any" }), fps: fps.max(1), stats: false };
        let a = app.clone();
        let state = Box::new(move || serde_json::to_value(crate::hover::state_for(&a, "screensaver")).unwrap_or_default());
        // nothing is marked seen or done from the screensaver: it has no cursor
        let calls = Calls { seen: Box::new(|_| {}), state, act: Box::new(|_| Ok(String::new())), toggle: Box::new(|| {}) };
        let walls = Walls::open(options, calls)?;
        walls.send(Msg::Event("clock".into(), clock_event(&p)));
        walls.send(Msg::Event("hover".into(), hover_event(&p)));
        // OLED care's shift keeps a still clock from burning in; its black cover is the "then: black"
        walls.send(Msg::Event("oled".into(), serde_json::json!({ "on": true, "rest": false })));
        let blank: Vec<bool> = screens.iter().map(|&(x, y, ..)| p.monitors == "main" && !(x == 0 && y == 0)).collect();
        walls.send(Msg::Event("cover".into(), serde_json::json!({ "on": true, "dim": dim_of(&p), "blank": blank })));
        let waiting = if p.lanterns() { crate::signals::lanterns(app).into_iter().map(|l| (l.source, l.colour)).collect() } else { Vec::new() };
        walls.send(Msg::Reaction(Reaction::Lanterns(waiting)));
        walls.send(Msg::Reaction(Reaction::Count(if p.lanterns() { crate::signals::total(app) } else { 0 })));
        if p.then == "keep" {
            crate::platform::hold_screen(true);
        }
        crate::alog!("afterglow: screensaver on ({by:?}): {wall}");
        *run = Some(Run { by, started: Instant::now(), wall: wall.clone(), since: Instant::now(), black: false, walls });
        RUNNING.store(true, Ordering::Relaxed);
        LAST.lock().unwrap().clear();
        drop(run);
        host::apply_pause(app);
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (app, by);
        Err("not on this system".into())
    }
}

/// End it (`woken`: by input; else from Settings, a monitor change ...)
pub fn stop(app: &AppHandle, woken: bool) {
    let Some(run) = RUN.lock().unwrap().take() else { return };
    RUNNING.store(false, Ordering::Relaxed);
    #[cfg(any(windows, target_os = "macos"))]
    run.walls.close();
    crate::platform::hold_screen(false);
    let p = prefs(app);
    crate::alog!("afterglow: screensaver off after {} s{}", run.started.elapsed().as_secs(), if woken { " (you're back)" } else { "" });
    // Windows locks by itself when it started AfterGlow.scr with "lock" on
    if woken && p.lock && run.by != By::Windows && !crate::platform::lock_screen() {
        crate::alog!("afterglow: screensaver: couldn't lock");
    }
    host::apply_pause(app);
}

#[cfg(any(windows, target_os = "macos"))]
fn send(msg: afterglow_native::wall::Msg) {
    if let Some(run) = RUN.lock().unwrap().as_ref() {
        run.walls.send(msg);
    }
}

/// host::emit_to_walls: the walls behind the icons' reactions, also for the
/// screensaver, as far as it shows them
pub fn forward(app: &AppHandle, event: &str, value: &serde_json::Value) {
    if !running() || event != "reaction" {
        return;
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        let p = prefs(app);
        let kind = value.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let pass = match kind {
            "lanterns" | "count" => p.lanterns(),
            "pulse" | "flash" => p.new_messages == "live",
            "echo" => true,
            _ => false,
        };
        if let (true, Some(r)) = (pass, crate::nativewall::parse_reaction(value)) {
            send(afterglow_native::wall::Msg::Reaction(r));
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, value);
}

// ---- the timer ----

/// Something keeps the screensaver from starting now (None: nothing does)
fn held(p: &Prefs) -> Option<&'static str> {
    if p.hold_fullscreen && crate::platform::fullscreen_app_in_front() {
        return Some("an app is fullscreen");
    }
    if p.hold_calls && crate::platform::mic_or_camera_in_use() {
        return Some("the microphone or camera is in use");
    }
    if p.hold_video && crate::platform::screen_held_on() {
        return Some("an app keeps the screen on");
    }
    None
}

/// Does Windows start it (AfterGlow.scr set as Windows' screensaver)? Else our own timer does.
pub fn windows_starts_it() -> bool {
    #[cfg(windows)]
    return !crate::platform::policy_sets_saver();
    #[cfg(not(windows))]
    false
}

pub fn start_loop(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        // the timer starts it once per time away: input again re-arms it
        let mut armed = true;
        let mut was_held = false;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let p = prefs(&app);
            if running() {
                tick(&app, &p);
                armed = false;
                continue;
            }
            let idle = crate::platform::idle_seconds();
            if idle < 2.0 {
                armed = true;
            }
            let hold = if p.on { held(&p) } else { None };
            // On Windows, Windows' timer starts it: hold it back from there
            // with a "keep the screen on" request of our own while something
            // says not to (Windows' own screensavers don't start then either)
            if windows_starts_it() {
                if hold.is_some() != was_held {
                    crate::platform::hold_screen(hold.is_some());
                    was_held = hold.is_some();
                }
                continue;
            }
            if !p.on || !armed || idle < p.after as f64 * 60.0 || app.state::<Host>().user_paused.load(Ordering::Relaxed) {
                continue;
            }
            if crate::platform::system_saver_running() {
                continue;
            }
            if let Some(why) = hold {
                *LAST.lock().unwrap() = format!("held: {why}");
                continue;
            }
            armed = false;
            if let Err(e) = start(&app, By::Timer) {
                crate::alog!("afterglow: screensaver didn't start: {e}");
                *LAST.lock().unwrap() = e;
            }
        }
    });
}

/// Each second while it runs
fn tick(app: &AppHandle, p: &Prefs) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use afterglow_native::wall::{Msg, Status};
        let mut run = RUN.lock().unwrap();
        let Some(r) = run.as_mut() else { return };
        // ended by input (or failed)?
        if let Status::Ended { reason, .. } = r.walls.status() {
            drop(run);
            let woken = reason == afterglow_native::cover::WOKEN;
            if !woken {
                crate::alog!("afterglow: screensaver stopped: {reason}");
            }
            stop(app, woken);
            return;
        }
        // Apple's own screensaver came up: ours steps aside
        if crate::platform::system_saver_running() {
            drop(run);
            stop(app, false);
            return;
        }
        // black after a while, or on battery
        let battery = crate::platform::on_battery();
        let late = p.then != "keep" && r.started.elapsed() >= Duration::from_secs(p.then_after as u64 * 60);
        let black = late || (battery && p.battery == "black");
        if black != r.black {
            r.black = black;
            r.walls.send(Msg::Event("oled".into(), serde_json::json!({ "on": true, "rest": black })));
            r.walls.send(Msg::Paused(vec![black; 16]));
            if black && late && p.then == "sleep" {
                crate::platform::screen_off();
            }
        }
        r.walls.send(Msg::Fps(if battery && p.battery == "slow" { 10 } else { app.state::<Host>().settings.lock().unwrap().fps.max(1) }));
        // taking turns
        if !r.black && r.since.elapsed() >= Duration::from_secs(p.turn_minutes as u64 * 60) {
            if let Some(next) = next_wall(p, &r.wall) {
                let host = app.state::<Host>();
                let query = query_for(&host.settings.lock().unwrap(), &next, &p.colours);
                if crate::nativewall::why_not(&next, &query).is_none() {
                    let opts = query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
                    r.walls.send(Msg::Scene(next.clone(), opts));
                    r.wall = next;
                }
            }
            r.since = Instant::now();
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, p);
}

// ---- Windows' screensaver setting ----

/// AfterGlow.scr beside AfterGlow's exe: a copy of the exe (main.rs answers
/// Windows' /s, /p, /c), made again when the exe has changed (an update)
#[cfg(windows)]
fn scr_path() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let scr = exe.with_file_name("AfterGlow.scr");
    let stale = match (std::fs::metadata(&exe), std::fs::metadata(&scr)) {
        (Ok(e), Ok(s)) => e.len() != s.len() || e.modified().ok() > s.modified().ok(),
        _ => true,
    };
    if stale {
        std::fs::copy(&exe, &scr).map_err(|e| format!("couldn't make {}: {e}", scr.display()))?;
    }
    Ok(scr)
}

/// Windows' setting before AfterGlow took it, kept in the config folder
#[cfg(windows)]
fn backup_file(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("screensaver-backup.json"))
}

/// Make Windows' screensaver setting match ours: AfterGlow.scr while on (and
/// no policy decides it), what was there before when off
pub fn sync_windows(app: &AppHandle) {
    #[cfg(windows)]
    {
        let p = prefs(app);
        let Some(backup) = backup_file(app) else { return };
        let ours = |s: &crate::platform::SaverSetting| s.exe.as_deref().is_some_and(|e| e.to_ascii_lowercase().ends_with("afterglow.scr") || e.to_ascii_lowercase().contains("afterg~"));
        if p.on && windows_starts_it() {
            let now = crate::platform::saver_setting();
            if !backup.exists() && !ours(&now) {
                let _ = std::fs::write(&backup, serde_json::to_string_pretty(&now).unwrap_or_default());
            }
            match scr_path().and_then(|scr| crate::platform::set_saver(&scr, p.after * 60, p.lock)) {
                Ok(()) => crate::alog!("afterglow: screensaver: Windows starts AfterGlow after {} min", p.after),
                Err(e) => {
                    crate::alog!("afterglow: screensaver: couldn't set Windows' screensaver ({e})");
                    *LAST.lock().unwrap() = e;
                }
            }
        } else if let Ok(text) = std::fs::read_to_string(&backup) {
            if let Ok(before) = serde_json::from_str::<crate::platform::SaverSetting>(&text) {
                crate::platform::put_back_saver(&before);
                crate::alog!("afterglow: screensaver: Windows' own setting put back");
            }
            let _ = std::fs::remove_file(&backup);
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

// ---- Settings ----

#[derive(Serialize)]
pub struct State {
    pub prefs: Prefs,
    pub running: bool,
    /// "windows" (Windows starts it) | "policy" (a company sets the
    /// screensaver: AfterGlow's own timer) | "mac" | "other"
    pub system: &'static str,
    /// Apple's own screensaver starts after this many minutes (macOS; None: never)
    pub apple_minutes: Option<u32>,
    /// why it didn't start or stopped ("" when fine)
    pub note: String,
    /// what holds it back right now ("" when nothing)
    pub held: String,
}

#[tauri::command]
pub fn screensaver_state(app: AppHandle) -> State {
    let p = prefs(&app);
    let system = if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        if windows_starts_it() { "windows" } else { "policy" }
    } else {
        "other"
    };
    State {
        held: if p.on { held(&p).unwrap_or("").to_string() } else { String::new() },
        apple_minutes: crate::platform::system_saver_minutes(),
        prefs: p,
        running: running(),
        system,
        note: LAST.lock().unwrap().clone(),
    }
}

#[tauri::command]
pub fn set_screensaver(app: AppHandle, prefs: Prefs) -> Result<(), String> {
    let mut prefs = prefs;
    prefs.tidy();
    let host = app.state::<Host>();
    let (snapshot, was) = {
        let mut s = host.settings.lock().unwrap();
        let was = s.screensaver.clone();
        s.screensaver = prefs.clone();
        (s.clone(), was)
    };
    settings::save(&app, &snapshot);
    if (was.on, was.after, was.lock) != (prefs.on, prefs.after, prefs.lock) {
        sync_windows(&app);
    }
    crate::tray::sync(&app);
    Ok(())
}

#[tauri::command]
pub fn start_screensaver(app: AppHandle) -> Result<(), String> {
    start(&app, By::Hand)
}

/// Settings → screensaver's "open Windows' screensaver settings" / "open Lock Screen settings"
#[tauri::command]
pub fn open_system_saver_settings() -> Result<(), String> {
    #[cfg(windows)]
    let r = std::process::Command::new("control.exe").args(["desk.cpl,,@screensaver"]).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.Lock-Screen-Settings.extension").spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let r: std::io::Result<()> = Err(std::io::Error::other("not on this system"));
    r.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_puts_unknown_choices_back() {
        let mut p = Prefs { after: 7, show: "weird".into(), clock_colour: "#12345g".into(), list_at: "middle".into(), turns: vec!["jellyfish".into(), "nope".into(), "jellyfish".into()], ..Prefs::default() };
        p.tidy();
        assert_eq!(p.after, 10);
        assert_eq!(p.show, "same");
        assert_eq!(p.clock_colour, "wallpaper");
        assert_eq!(p.list_at, "centre");
        assert_eq!(p.turns, vec!["jellyfish".to_string()]);
        let mut own = Prefs { clock_colour: "#33ff99".into(), ..Prefs::default() };
        own.tidy();
        assert_eq!(own.clock_colour, "#33ff99");
    }

    #[test]
    fn turns_go_round() {
        let p = Prefs { show: "turns".into(), turns: vec!["a".into(), "b".into(), "c".into()], ..Prefs::default() };
        assert_eq!(next_wall(&p, "a").as_deref(), Some("b"));
        assert_eq!(next_wall(&p, "c").as_deref(), Some("a"));
        // one that isn't in the list (the desktop's) goes to the first
        assert_eq!(next_wall(&p, "z").as_deref(), Some("a"));
        assert_eq!(next_wall(&Prefs { turns: vec!["a".into()], ..p.clone() }, "a"), None);
    }

    #[test]
    fn the_list_never_shares_the_clocks_place() {
        let centre = Prefs { waiting: "list".into(), ..Prefs::default() };
        assert_eq!(centre.list_corner(), "centre");
        let no_big_clock = Prefs { clock: "corner".into(), ..centre.clone() };
        assert_eq!(no_big_clock.list_corner(), "top-left");
        let same_corner = Prefs { clock: "corner".into(), list_at: "top-right".into(), ..centre };
        assert_eq!(same_corner.list_corner(), "top-left");
    }

    #[test]
    fn colours_choose_the_options() {
        let mut s = settings::Settings::default();
        s.options.insert("shimmer".into(), [("tint".to_string(), "cool".to_string()), ("water".to_string(), "black".to_string())].into_iter().collect());
        assert_eq!(query_for(&s, "shimmer", "desktop"), "tint=cool&water=black");
        assert_eq!(query_for(&s, "shimmer", "brand"), "water=black&tint=green");
        assert_eq!(query_for(&s, "shimmer", "own"), "");
    }
}
