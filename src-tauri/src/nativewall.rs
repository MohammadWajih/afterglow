// The wallpapers, drawn natively (the `native/` crate: wgpu or the CPU, no
// webview) on Windows and macOS (native/src/wall.rs and wall_macos.rs: the
// same API). The only way they're drawn since 0.2.0 (WS8-1): the web
// wallpapers 0.1.x drew in webviews are in git history (the tag v0.1.25).
//
// host.rs decides when (build_walls, sleep/wake, pause, the cursor) and calls
// in here; this file only passes things on to the walls' own thread.
//
// When the walls stop (no graphics card, a window that can't be made, the
// device lost, a panic in a wallpaper: native/src/wall.rs `Status`), `watch`
// (every pause tick) draws them again if they had been running, at most three
// times a minute (a lost graphics card comes back on the CPU: wall.rs). A
// failure while starting, or a fourth, stops drawing until AfterGlow
// restarts: the desktop then shows the system's own wallpaper. Never a black
// desktop.
//
// What sits in the corners (the clock, the hover corners, the now-playing card)
// and OLED care are drawn by the crate too (its `overlay`): the app's events
// for them are passed on as they are (`event`), and the walls ask the app
// what a corner would do through `Calls`.

use tauri::AppHandle;

use std::sync::atomic::{AtomicBool, Ordering};

/// The wallpaper showing is a native one (set by host::build_walls). True
/// also while its windows are asleep.
static MODE: AtomicBool = AtomicBool::new(false);

pub fn mode() -> bool {
    MODE.load(Ordering::Relaxed)
}

pub fn set_mode(on: bool) {
    MODE.store(on, Ordering::Relaxed);
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use super::*;
    use afterglow_native::apps::Reaction;
    use afterglow_native::wall::{Calls, Msg, Options, Rect, Status, Walls};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// The native windows and their thread, while they're open
    static WALLS: Mutex<Option<Walls>> = Mutex::new(None);
    /// Why native drawing is off until AfterGlow restarts (None: it isn't)
    static OFF: Mutex<Option<String>> = Mutex::new(None);
    /// When the walls stopped after running, the last minute's worth
    static FAILURES: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
    /// A running wall that stops this often in a minute isn't drawn natively again
    const MAX_FAILURES: usize = 3;
    /// The card the walls draw on has been logged (once per open)
    static LOGGED: AtomicBool = AtomicBool::new(false);
    /// The wallpaper the walls show now
    static SHOWING: Mutex<String> = Mutex::new(String::new());
    /// Explorer restarted and took the walls' windows with it: draw them again
    /// once its new desktop is there (not a failure)
    static DESKTOP_GONE: AtomicBool = AtomicBool::new(false);
    /// The walls have found no usable graphics card and draw on the CPU
    /// (Rendering on automatic). Kept until AfterGlow restarts: a wallpaper
    /// with no CPU version is then not drawn, which isn't a failure.
    static NO_GPU: AtomicBool = AtomicBool::new(false);

    /// Can `wall` be drawn? `query`: its options and the Rendering setting
    /// (Settings → performance).
    pub fn wanted(wall: &str, query: &str) -> bool {
        why_not(wall, query).is_none()
    }

    /// Can the native CPU renderer draw it? (Windows; the Mac has no CPU path)
    fn cpu_can_draw(wall: &str, query: &str) -> bool {
        #[cfg(windows)]
        return afterglow_native::wall::cpu_can_draw(wall, &options(query));
        #[cfg(not(windows))]
        {
            let _ = (wall, query);
            false
        }
    }

    /// Why `wall` can't be drawn now (None: it can)
    pub fn why_not(wall: &str, query: &str) -> Option<String> {
        if afterglow_native::scenes::by_name(wall).is_none() {
            return Some(format!("no wallpaper called {wall}"));
        }
        if query.split('&').any(|part| part == "render=cpu") && !cpu_can_draw(wall, query) {
            return Some(format!("Rendering is set to CPU and {wall} has no CPU version"));
        }
        if NO_GPU.load(Ordering::Relaxed) && !query.split('&').any(|part| part == "render=gpu") && !cpu_can_draw(wall, query) {
            return Some(format!("no usable graphics card and {wall} has no CPU version"));
        }
        OFF.lock().unwrap().as_ref().map(|why| format!("drawing off: {why}"))
    }

    /// Every pause tick: have the walls stopped by themselves? Then draw them
    /// again, or (after repeats, or a failure while starting) stop drawing
    /// until AfterGlow restarts. `rebuild` makes the walls again.
    pub fn watch(rebuild: impl FnOnce()) {
        #[cfg(windows)]
        if DESKTOP_GONE.load(Ordering::Relaxed) {
            if afterglow_native::wall::desktop_ready() {
                DESKTOP_GONE.store(false, Ordering::Relaxed);
                crate::alog!("afterglow: the desktop is back: drawing the walls again");
                rebuild();
            }
            return;
        }
        let ended = {
            let mut walls = WALLS.lock().unwrap();
            match walls.as_ref().map(|w| w.status()) {
                Some(Status::Running(card)) => {
                    if !LOGGED.swap(true, Ordering::Relaxed) {
                        log_drawing(walls.as_ref(), &card);
                    }
                    None
                }
                Some(Status::Ended { reason, ran }) => {
                    walls.take();
                    Some((reason, ran))
                }
                _ => None,
            }
        };
        let Some((reason, ran)) = ended else { return };
        let reason = if reason.is_empty() { "closed".to_string() } else { reason };
        #[cfg(windows)]
        // (Explorer restarted, or not there yet: AfterGlow started before it, at
        // sign-in or while it restarts: nothing to hold against the drawing)
        if reason == afterglow_native::wall::DESKTOP_RESTARTED || !afterglow_native::wall::desktop_ready() {
            crate::alog!("afterglow: native wall stopped ({reason}): drawing again once the desktop is back");
            DESKTOP_GONE.store(true, Ordering::Relaxed);
            return;
        }
        let again = ran && {
            let mut failures = FAILURES.lock().unwrap();
            failures.retain(|t| t.elapsed() < Duration::from_secs(60));
            failures.push(Instant::now());
            failures.len() < MAX_FAILURES
        };
        if again {
            crate::alog!("afterglow: native wall stopped ({reason}): drawing it again");
        } else {
            let why = if ran { format!("{reason}, {MAX_FAILURES} times in a minute") } else { format!("{reason}, while starting") };
            crate::alog!("afterglow: native wall stopped ({why}): not drawn until AfterGlow restarts");
            *OFF.lock().unwrap() = Some(why);
        }
        rebuild();
    }


    /// Once the walls draw: on what, and why the CPU if it is
    fn log_drawing(walls: Option<&Walls>, card: &str) {
        #[cfg(windows)]
        if let Some(d) = walls.and_then(|w| w.drawing()) {
            if d.renderer == afterglow_native::wall::Renderer::Cpu {
                // only the automatic fallback counts as "no GPU": Rendering = CPU is a choice
                if !d.why.starts_with("Rendering is set to CPU") {
                    NO_GPU.store(true, Ordering::Relaxed);
                }
                crate::alog!("afterglow: native wall drawing on the CPU ({})", d.why);
                return;
            }
        }
        let _ = walls;
        crate::alog!("afterglow: native wall drawing on {card}");
    }

    /// The wallpaper's options as settings.rs writes them ("tint=cool&size=2"), as a map
    fn options(query: &str) -> afterglow_native::scenes::Opts {
        query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// `label`: the wall's name in host.rs's list (its pause reasons are kept under it).
    /// False: the walls couldn't even start, and drawing is now off until
    /// AfterGlow restarts.
    pub fn open(app: &AppHandle, label: &str, screens: &[(i32, i32, u32, u32, f64)], wall: &str, query: &str, fps: u32) -> bool {
        close();
        *SHOWING.lock().unwrap() = wall.to_string();
        let monitors = screens.iter().map(|&(x, y, w, h, scale)| Rect { x, y, w, h, scale: scale as f32 }).collect();
        let options = Options { scene: wall.to_string(), opts: options(query), monitors, behind_icons: true, cover: None, fps: fps.max(1), stats: false };
        // the walls' thread calls this when the cursor has rested on a waiting app
        let a = app.clone();
        let on_seen = Box::new(move |source: &str| {
            crate::alog!("afterglow: native wall: {source} seen (the cursor rested on it)");
            crate::signals::dismiss_lantern(a.clone(), source.to_string());
        });
        // the hover corners and the now-playing card ask these (on a helper thread of the walls')
        let (a, label) = (app.clone(), label.to_string());
        let state = Box::new(move || serde_json::to_value(crate::hover::state_for(&a, &label)).unwrap_or_default());
        let a = app.clone();
        let act = Box::new(move |action: &str| crate::hover::hover_action(a.clone(), action.to_string()));
        let a = app.clone();
        let toggle = Box::new(move || crate::nowplaying::now_playing_toggle(a.clone()));
        let walls = match Walls::open(options, Calls { seen: on_seen, state, act, toggle }) {
            Ok(walls) => walls,
            Err(e) => {
                // `watch` never hears of this one: drawing goes off here, and the caller's rebuild finds it off
                crate::alog!("afterglow: native wall couldn't start ({e}): not drawn until AfterGlow restarts");
                *OFF.lock().unwrap() = Some(e);
                return false;
            }
        };
        crate::alog!("afterglow: {wall} drawn natively on {} monitor(s)", screens.len());
        LOGGED.store(false, Ordering::Relaxed);
        // the apps waiting right now
        let waiting = crate::signals::lanterns(app).into_iter().map(|l| (l.source, l.colour)).collect();
        walls.send(Msg::Reaction(Reaction::Lanterns(waiting)));
        walls.send(Msg::Reaction(Reaction::Count(crate::signals::total(app))));
        *WALLS.lock().unwrap() = Some(walls);
        true
    }

    pub fn close() {
        // taken out first, so the lock isn't held while the thread ends
        let walls = WALLS.lock().unwrap().take();
        if let Some(walls) = walls {
            walls.close();
        }
    }

    fn send(msg: Msg) {
        if let Some(walls) = WALLS.lock().unwrap().as_ref() {
            walls.send(msg);
        }
    }

    /// A reaction as JSON (signals.rs `Reaction`; Settings' "try it" sends the same)
    pub fn parse_reaction(value: &serde_json::Value) -> Option<Reaction> {
        let colour = |v: &serde_json::Value| -> Option<[u8; 3]> {
            let c = v.get("colour")?.as_array()?;
            Some([c.first()?.as_u64()? as u8, c.get(1)?.as_u64()? as u8, c.get(2)?.as_u64()? as u8])
        };
        Some(match value.get("type").and_then(|t| t.as_str()) {
            Some("pulse") => {
                let colour = colour(value)?;
                let source = value.get("source").and_then(|s| s.as_str()).unwrap_or("").to_string();
                let afterglow = value.get("afterglow").and_then(|a| a.as_f64()).unwrap_or(6.0) as f32;
                Reaction::Pulse { source, colour, afterglow }
            }
            Some("flash") => Reaction::Flash,
            Some("lanterns") => {
                let items = value.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
                Reaction::Lanterns(items.iter().filter_map(|l| Some((l.get("source")?.as_str()?.to_string(), colour(l)?))).collect())
            }
            Some("echo") => Reaction::Echo(value.get("on").and_then(|on| on.as_bool()).unwrap_or(false)),
            Some("count") => Reaction::Count(value.get("n").and_then(|n| n.as_u64()).unwrap_or(0) as u32),
            _ => return None,
        })
    }

    /// A reaction as JSON (signals.rs `Reaction`), for the walls
    pub fn reaction(value: &serde_json::Value) {
        if let Some(reaction) = parse_reaction(value) {
            send(Msg::Reaction(reaction));
        }
    }

    /// `icon`: the cursor is on a desktop icon (the hover corners ignore it there)
    pub fn cursor(at: Option<(usize, f32, f32)>, ctrl: bool, icon: bool) {
        send(Msg::Cursor(at, ctrl, icon));
    }

    /// One of the app's events for the corners and OLED care: "clock", "hover", "nowplaying", "nowplaying-prefs", "oled"
    pub fn event(name: &str, value: serde_json::Value) {
        send(Msg::Event(name.to_string(), value));
    }

    pub fn paused(flags: Vec<bool>) {
        send(Msg::Paused(flags));
    }

    /// macOS: show or hide each monitor's window (hidden under a fullscreen
    /// app on a notched Mac: host.rs `fullscreen_loop`)
    #[cfg(target_os = "macos")]
    pub fn show(shown: Vec<bool>) {
        if let Some(walls) = WALLS.lock().unwrap().as_ref() {
            walls.show(&shown);
        }
    }

    /// Switch the walls to `wall`. False when it must not be done in place:
    /// leaving a wallpaper whose graphics memory the device would keep (the
    /// black hole: ~400 MB that every later wallpaper then carries, WS7-5); the
    /// caller then opens the walls afresh (a new device), which isn't a failure.
    pub fn scene(wall: &str, query: &str, fps: u32) -> bool {
        let leaving = std::mem::replace(&mut *SHOWING.lock().unwrap(), wall.to_string());
        if leaving != wall && fresh_device_after(&leaving) {
            crate::alog!("afterglow: native wall switched from {leaving} to {wall}: on a fresh graphics device");
            return false;
        }
        crate::alog!("afterglow: native wall switched to {wall}");
        send(Msg::Scene(wall.to_string(), options(query)));
        send(Msg::Fps(fps.max(1)));
        true
    }

    /// Wallpapers that leave memory behind on the device (multisampled targets)
    fn fresh_device_after(wall: &str) -> bool {
        wall == "blackhole"
    }
}

// other systems: no native walls, so nothing ever asks for them
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::*;
    pub fn wanted(_wall: &str, _query: &str) -> bool {
        false
    }
    pub fn watch(_rebuild: impl FnOnce()) {}
    pub fn why_not(_wall: &str, _query: &str) -> Option<String> {
        Some("no wallpapers on this system yet".into())
    }
    pub fn open(_app: &AppHandle, _label: &str, _screens: &[(i32, i32, u32, u32, f64)], _wall: &str, _query: &str, _fps: u32) -> bool {
        false
    }
    pub fn event(_name: &str, _value: serde_json::Value) {}
    pub fn close() {}
    pub fn reaction(_value: &serde_json::Value) {}
    pub fn cursor(_at: Option<(usize, f32, f32)>, _ctrl: bool, _icon: bool) {}
    pub fn paused(_flags: Vec<bool>) {}
    pub fn scene(_wall: &str, _query: &str, _fps: u32) -> bool {
        true
    }
}

pub use imp::*;
