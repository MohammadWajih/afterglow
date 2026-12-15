// The screensaver: the walls above everything, on every monitor, until you're
// back (Settings → screensaver, src/screensaverpage.js; the drawing is the
// native crate's cover mode, native/src/cover.rs).
//
// Who starts it:
//   - Windows: Windows itself. AfterGlow.scr (scr.rs, a copy of AfterGlow's own
//     exe beside it) is set as Windows' screensaver and draws by itself, on the
//     desktop Windows gives it; it asks this app only for what's waiting
//     (`live`, over the endpoint). Windows locks. Under a company policy that
//     sets the screensaver, the timer below starts it instead.
//   - macOS: AfterGlow's own timer (start_loop). A .saver can't be made without
//     Apple's paid signing. Apple's own screensaver should be set to Never: if
//     it starts anyway, ours steps aside.
//   - By hand: Settings' "start now", the tray, a shortcut, a hover corner: in
//     this app, on both systems. It doesn't start over the lock screen.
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

/// It runs now, in this app
static RUNNING: AtomicBool = AtomicBool::new(false);

/// How it was started
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    /// our own timer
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
    /// the monitors it covers, and other ones seen at the last look (a monitor
    /// plugged in, taken away, turned, or its size changed): they count once
    /// two looks agree
    screens: Screens,
    changed: Option<Screens>,
    /// times it was put up again after the drawing failed
    again: u32,
    #[cfg(any(windows, target_os = "macos"))]
    walls: afterglow_native::wall::Walls,
}

/// Monitors as host::screens_now says them: x, y, w, h, scale
pub type Screens = Vec<(i32, i32, u32, u32, f64)>;

/// The drawing failed this often in one run: give up (and lock)
pub const MOST_AGAIN: u32 = 3;

/// It has gone black ("then" or on battery)
static BLACK: AtomicBool = AtomicBool::new(false);

static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// RUN, also after some thread panicked holding it (the screensaver must always end)
fn run_now() -> std::sync::MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(|p| p.into_inner())
}

/// Why it didn't start, or why it stopped (for Settings)
static LAST: Mutex<String> = Mutex::new(String::new());

/// It's on the screen: in this app, or as Windows' screensaver
pub fn running() -> bool {
    RUNNING.load(Ordering::Relaxed) || scr_running()
}

/// New messages pulse on it while it runs, so they aren't missed
/// (signals::watching); once it's black they wait for when you're back
pub fn live_pulses(app: &AppHandle) -> bool {
    let black = if scr_running() { &SCR_BLACK } else { &BLACK };
    running() && !black.load(Ordering::Relaxed) && prefs(app).new_messages == "live"
}

fn prefs(app: &AppHandle) -> Prefs {
    app.state::<Host>().settings.lock().unwrap().screensaver.clone()
}

/// The wallpaper `id` with its options for the screensaver
pub fn query_for(s: &settings::Settings, id: &str, colours: &str) -> String {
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
pub fn first_wall(s: &settings::Settings) -> String {
    let p = &s.screensaver;
    match p.show.as_str() {
        "one" if !p.wallpaper.is_empty() => p.wallpaper.clone(),
        "turns" => p.turns.first().cloned().unwrap_or_else(|| s.wallpaper.clone()),
        _ => s.wallpaper.clone(),
    }
}

/// The next one when taking turns
pub fn next_wall(p: &Prefs, now: &str) -> Option<String> {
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

/// What it shows besides the wallpaper and the clock
#[cfg(any(windows, target_os = "macos"))]
pub struct Feed {
    /// asked each second for the waiting list (hover::HoverState as JSON)
    pub state: Box<dyn Fn() -> serde_json::Value + Send>,
    /// the waiting apps and their colours, and how much is waiting in all
    pub waiting: Vec<(String, [u8; 3])>,
    pub count: u32,
}

#[cfg(any(windows, target_os = "macos"))]
fn feed(app: &AppHandle) -> Feed {
    let a = app.clone();
    Feed {
        state: Box::new(move || serde_json::to_value(crate::hover::state_for(&a, "screensaver")).unwrap_or_default()),
        waiting: crate::signals::lanterns(app).into_iter().map(|l| (l.source, l.colour)).collect(),
        count: crate::signals::total(app),
    }
}

/// A wallpaper's options ("tint=cool&size=2") as the native crate takes them
#[cfg(any(windows, target_os = "macos"))]
pub fn opts_of(query: &str) -> afterglow_native::scenes::Opts {
    query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Its windows, on every monitor, showing `wall`
#[cfg(any(windows, target_os = "macos"))]
pub fn put_up(feed: Feed, p: &Prefs, wall: &str, query: &str, fps: u32, screens: &Screens, black: bool) -> Result<afterglow_native::wall::Walls, String> {
    use afterglow_native::apps::Reaction;
    use afterglow_native::cover::Cover;
    use afterglow_native::wall::{Calls, Msg, Options, Rect, Walls};

    let monitors = screens.iter().map(|&(x, y, w, h, scale)| Rect { x, y, w, h, scale: scale as f32 }).collect();
    let options = Options { scene: wall.to_string(), opts: opts_of(query), monitors, behind_icons: false, cover: Some(Cover { move_wakes: p.ends == "any" }), fps: fps.max(1), stats: false };
    // nothing is marked seen or done from the screensaver: it has no cursor
    let calls = Calls { seen: Box::new(|_| {}), state: feed.state, act: Box::new(|_| Ok(String::new())), toggle: Box::new(|| {}) };
    let walls = Walls::open(options, calls)?;
    walls.send(Msg::Event("clock".into(), clock_event(p)));
    walls.send(Msg::Event("hover".into(), hover_event(p)));
    // OLED care's shift keeps a still clock from burning in; its black cover is the "then: black"
    walls.send(Msg::Event("oled".into(), serde_json::json!({ "on": true, "rest": black })));
    walls.send(Msg::Event("cover".into(), cover_event(p, screens, black)));
    walls.send(Msg::Reaction(Reaction::Lanterns(if p.lanterns() { feed.waiting } else { Vec::new() })));
    walls.send(Msg::Reaction(Reaction::Count(if p.lanterns() { feed.count } else { 0 })));
    if black {
        walls.send(Msg::Paused(vec![true; screens.len()]));
    }
    Ok(walls)
}

/// How dim it is, and which monitors are black from the start
#[cfg(any(windows, target_os = "macos"))]
fn cover_event(p: &Prefs, screens: &Screens, black: bool) -> serde_json::Value {
    let blank: Vec<bool> = screens.iter().map(|&(x, y, ..)| black || (p.monitors == "main" && !(x == 0 && y == 0))).collect();
    serde_json::json!({ "on": true, "dim": dim_of(p), "blank": blank })
}

/// Fade it to black, or bring the picture back
#[cfg(any(windows, target_os = "macos"))]
pub fn show_black(walls: &afterglow_native::wall::Walls, p: &Prefs, screens: &Screens, black: bool) {
    use afterglow_native::wall::Msg;
    walls.send(Msg::Event("oled".into(), serde_json::json!({ "on": true, "rest": black })));
    if !black {
        walls.send(Msg::Event("cover".into(), cover_event(p, screens, false)));
    }
    walls.send(Msg::Paused(vec![black; screens.len()]));
}

/// Start it. Err: why not (already running, nothing to draw ...).
pub fn start(app: &AppHandle, by: By) -> Result<(), String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        // it could neither be seen nor end there
        if crate::platform::system_saver_running() {
            return Err("the computer is locked, or the system has a screen of its own in front".into());
        }
        // asked before taking RUN: it waits for the main thread, which may be in here
        let screens = host::screens_now(app);
        let mut run = run_now();
        // (RUNNING without a run: it's being put up again for other monitors)
        if run.is_some() || running() {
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
        if screens.is_empty() {
            return Err("no monitors".into());
        }
        afterglow_native::wall::on_stuck(give_up_the_screen);
        let walls = put_up(feed(app), &p, &wall, &query, fps, &screens, false)?;
        if p.then == "keep" {
            crate::platform::hold_screen(true);
        }
        crate::alog!("afterglow: screensaver on ({by:?}): {wall}");
        BLACK.store(false, Ordering::Relaxed);
        *run = Some(Run { by, started: Instant::now(), wall, since: Instant::now(), screens, changed: None, again: 0, walls });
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

/// Input ended it, but its windows are still up seconds later: the drawing
/// hangs (a graphics driver). Nothing in this process can take a hanging
/// thread's windows down, so AfterGlow ends, which does, and starts again.
#[cfg(any(windows, target_os = "macos"))]
fn give_up_the_screen() {
    crate::alog!("afterglow: screensaver: its windows wouldn't go (the drawing hangs): AfterGlow ends so you get the screen back, and starts again");
    if prefs_lock() {
        crate::platform::lock_screen();
    }
    crate::platform::end_and_start_again();
}

/// Is "lock when it ends" on? Kept apart from the settings for
/// give_up_the_screen, which may not wait for any lock.
static LOCKS: AtomicBool = AtomicBool::new(false);

fn prefs_lock() -> bool {
    LOCKS.load(Ordering::Relaxed)
}

/// Why it ends
#[derive(Clone, Copy, PartialEq, Debug)]
enum Over {
    /// you're back
    Woken,
    /// the drawing failed, and kept failing
    Failed,
    /// the PC is locked, or Apple's own screensaver came up
    SystemInFront,
}

/// Lock now that it's over? Not when the system has locked already, and not
/// when one started by hand never drew anything (you're sitting there).
fn locks(over: Over, lock: bool, by: By, drew: bool) -> bool {
    lock && match over {
        Over::Woken => true,
        Over::Failed => by == By::Timer || drew,
        Over::SystemInFront => false,
    }
}

/// End it: the lock first, then its windows go
fn stop(app: &AppHandle, over: Over, drew: bool) {
    let Some(run) = run_now().take() else { return };
    end(app, run, over, drew);
}

fn end(app: &AppHandle, run: Run, over: Over, drew: bool) {
    let p = prefs(app);
    if locks(over, p.lock, run.by, drew) && !crate::platform::lock_screen() {
        crate::alog!("afterglow: screensaver: couldn't lock");
    }
    #[cfg(any(windows, target_os = "macos"))]
    run.walls.close();
    RUNNING.store(false, Ordering::Relaxed);
    BLACK.store(false, Ordering::Relaxed);
    crate::platform::hold_screen(false);
    let why = match over {
        Over::Woken => "you're back",
        Over::Failed => "the drawing failed",
        Over::SystemInFront => "the lock screen or the system's own screensaver is in front",
    };
    crate::alog!("afterglow: screensaver off after {} s ({why})", run.started.elapsed().as_secs());
    host::apply_pause(app);
}

#[cfg(any(windows, target_os = "macos"))]
fn send(msg: afterglow_native::wall::Msg) {
    if let Some(run) = run_now().as_ref() {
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
        if !pass {
            return;
        }
        if scr_running() {
            let mut said = SAID.lock().unwrap();
            said.0 += 1;
            let n = said.0;
            said.1.push_back((n, value.clone()));
            while said.1.len() > 40 {
                said.1.pop_front();
            }
        } else if let Some(r) = crate::nativewall::parse_reaction(value) {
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
    // (Windows' own timer never starts one then; asking would also find our own hold)
    if p.hold_video && !windows_starts_it() && crate::platform::screen_held_on() {
        return Some("an app keeps the screen on");
    }
    None
}

/// When the timer starts it: after `after` seconds without input, counted
/// from the last time something spoke against it (AfterGlow just started, the
/// PC woke or was unlocked, a film ended), and once per time away.
struct Timer {
    /// nothing has spoken against it since
    clear: Instant,
    armed: bool,
}

impl Timer {
    fn due(&mut self, idle: f64, after: f64, against: bool, now: Instant) -> bool {
        if idle < 2.0 {
            self.armed = true;
        }
        if against {
            self.clear = now;
            return false;
        }
        self.armed && idle.min(now.duration_since(self.clear).as_secs_f64()) >= after
    }
}

/// So many minutes (AFTERGLOW_SAVER_MINUTE: how many seconds a minute lasts, for testing)
pub fn minutes(n: u32) -> Duration {
    let minute: f64 = std::env::var("AFTERGLOW_SAVER_MINUTE").ok().and_then(|v| v.parse().ok()).filter(|s: &f64| s.is_finite() && *s > 0.0).unwrap_or(60.0);
    Duration::from_secs_f64(n as f64 * minute)
}

pub fn start_loop(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut timer = Timer { clear: Instant::now(), armed: true };
        let mut clock = std::time::SystemTime::now();
        let mut looks = 0u32;
        // our "keep the screen on" while Windows mustn't start it
        let mut holding = false;
        loop {
            let p = prefs(&app);
            LOCKS.store(p.lock, Ordering::Relaxed);
            if RUNNING.load(Ordering::Relaxed) {
                // looked at ten times a second, so the lock follows your first key at once
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(100));
                    if let Some((reason, drew)) = ended() {
                        over(&app, &p, &reason, drew);
                        break;
                    }
                }
                tick(&app, &p);
                timer.armed = false;
                timer.clear = Instant::now();
                continue;
            }
            std::thread::sleep(Duration::from_secs(1));
            // the PC slept (or its clock was changed): counted from now
            let slept = clock.elapsed().map_or(true, |d| d > Duration::from_secs(10));
            clock = std::time::SystemTime::now();
            if slept {
                timer.clear = Instant::now();
            }
            looks = looks.wrapping_add(1);
            #[cfg(windows)]
            if looks % 2 == 0 {
                watch_windows(&app, looks % 60 == 0);
            }
            let hold = if p.on { held(&p) } else { None };
            // Windows starts it: a call or a fullscreen app holds it back with a
            // "keep the screen on" of ours (Windows sees to videos by itself)
            let ours = windows_starts_it();
            let hold_back = p.on && ours && hold.is_some();
            if hold_back != holding {
                crate::platform::hold_screen(hold_back);
                holding = hold_back;
            }
            if !p.on || ours {
                timer.clear = Instant::now();
                continue;
            }
            let paused = app.state::<Host>().user_paused.load(Ordering::Relaxed);
            let against = hold.is_some() || paused || crate::platform::system_saver_running();
            if !timer.due(crate::platform::idle_seconds(), minutes(p.after).as_secs_f64(), against, Instant::now()) {
                continue;
            }
            timer.armed = false;
            if let Err(e) = start(&app, By::Timer) {
                crate::alog!("afterglow: screensaver didn't start: {e}");
                *LAST.lock().unwrap() = e;
            }
        }
    });
}

/// Its windows' thread has ended: why, and whether it had been drawing
fn ended() -> Option<(String, bool)> {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(r) = run_now().as_ref() {
        if let afterglow_native::wall::Status::Ended { reason, ran } = r.walls.status() {
            return Some((reason, ran));
        }
    }
    None
}

/// Its windows' thread has ended: you're back, or the drawing failed (a
/// graphics driver restarting): then it goes up again, a few times
fn over(app: &AppHandle, p: &Prefs, reason: &str, drew: bool) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        if reason == afterglow_native::cover::WOKEN {
            stop(app, Over::Woken, drew);
            return;
        }
        crate::alog!("afterglow: screensaver stopped: {reason}");
        let again = run_now().as_ref().map_or(MOST_AGAIN, |r| r.again);
        if again >= MOST_AGAIN {
            *LAST.lock().unwrap() = format!("it stopped: {reason}");
            stop(app, Over::Failed, drew);
            return;
        }
        let screens = host::screens_now(app);
        put_up_again(app, p, screens, true);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, p, reason, drew);
}

/// The same screensaver in new windows: for other monitors, or after the
/// drawing failed. It keeps its time, its wallpaper and its black.
#[cfg(any(windows, target_os = "macos"))]
fn put_up_again(app: &AppHandle, p: &Prefs, screens: Screens, failed: bool) {
    use afterglow_native::wall::Status;
    let Some(mut run) = run_now().take() else { return };
    let (query, fps) = {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        (query_for(&s, &run.wall, &p.colours), s.fps)
    };
    if !screens.is_empty() {
        run.screens = screens;
    }
    run.changed = None;
    run.again += failed as u32;
    // the new windows first, then the old ones go: the desktop never shows between
    let walls = put_up(feed(app), p, &run.wall, &query, fps, &run.screens, BLACK.load(Ordering::Relaxed));
    if let (Ok(walls), false) = (&walls, failed) {
        let _ = walls.wait_ready(Duration::from_secs(3)); // (not ready: ended() finds out why)
    }
    let woken = matches!(run.walls.close(), Status::Ended { reason, .. } if reason == afterglow_native::cover::WOKEN);
    match walls {
        Ok(walls) => {
            crate::alog!("afterglow: screensaver put up again on {} monitor(s){}", run.screens.len(), if failed { " after the drawing failed" } else { "" });
            run.walls = walls;
            if woken {
                end(app, run, Over::Woken, true);
            } else {
                *run_now() = Some(run);
            }
        }
        Err(e) => {
            crate::alog!("afterglow: screensaver couldn't be put up again: {e}");
            gone(app, run.by, if woken { Over::Woken } else { Over::Failed });
        }
    }
}

/// Over, with its windows gone already
#[cfg(any(windows, target_os = "macos"))]
fn gone(app: &AppHandle, by: By, why: Over) {
    if locks(why, prefs(app).lock, by, true) {
        crate::platform::lock_screen();
    }
    RUNNING.store(false, Ordering::Relaxed);
    BLACK.store(false, Ordering::Relaxed);
    crate::platform::hold_screen(false);
    host::apply_pause(app);
}

/// Monitors to cover now instead of `now`? Only once two looks in a row agree
/// (plugging one in changes things several times), and never none at all:
/// monitors that went to sleep can be gone for a while.
pub fn other_monitors(now: &Screens, seen: Screens, changed: &mut Option<Screens>) -> Option<Screens> {
    if seen.is_empty() || seen == *now {
        *changed = None;
        return None;
    }
    if changed.as_ref() == Some(&seen) {
        *changed = None;
        return Some(seen);
    }
    *changed = Some(seen);
    None
}

/// Each second while it runs
fn tick(app: &AppHandle, p: &Prefs) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use afterglow_native::wall::Msg;
        // the PC was locked, or Apple's own screensaver came up: ours steps aside
        // (or Windows started AfterGlow.scr, after one started here by hand)
        if crate::platform::session_locked() || scr_running() || (cfg!(target_os = "macos") && crate::platform::system_saver_running()) {
            stop(app, Over::SystemInFront, true);
            return;
        }
        // (asked before taking RUN: this waits for the main thread)
        let screens = host::screens_now(app);
        let mut run = run_now();
        let Some(r) = run.as_mut() else { return };
        if let Some(other) = other_monitors(&r.screens, screens, &mut r.changed) {
            drop(run);
            crate::alog!("afterglow: screensaver: the monitors changed");
            put_up_again(app, p, other, false);
            return;
        }
        // black after a while, or on battery
        let battery = crate::platform::on_battery();
        let late = p.then != "keep" && r.started.elapsed() >= minutes(p.then_after);
        let black = late || (battery && p.battery == "black");
        if black != BLACK.swap(black, Ordering::Relaxed) {
            crate::alog!("afterglow: screensaver {}", if black { "gone black" } else { "showing again" });
            show_black(&r.walls, p, &r.screens, black);
            if black && late && p.then == "sleep" {
                crate::platform::screen_off();
            }
        }
        r.walls.send(Msg::Fps(if battery && p.battery == "slow" { 10 } else { app.state::<Host>().settings.lock().unwrap().fps.max(1) }));
        // taking turns
        if !black && r.since.elapsed() >= minutes(p.turn_minutes) {
            if let Some(next) = next_wall(p, &r.wall) {
                let host = app.state::<Host>();
                let query = query_for(&host.settings.lock().unwrap(), &next, &p.colours);
                if crate::nativewall::why_not(&next, &query).is_none() {
                    r.walls.send(Msg::Scene(next.clone(), opts_of(&query)));
                    r.wall = next;
                }
            }
            r.since = Instant::now();
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, p);
}

// ---- Windows' screensaver ----
//
// While it's on, AfterGlow.scr is Windows' screensaver: HKCU\Control
// Panel\Desktop, what was there before kept in screensaver-backup.json and put
// back when it's switched off, when AfterGlow is uninstalled
// (`--give-back-screensaver`, windows/hooks.nsh) and when AfterGlow.scr
// failed twice (scr.rs gives it back by itself, without this app).
//
// The rule 0.3.0's first builds broke, and froze a PC: Windows runs its
// screensaver on a desktop of its own. Nothing in this app can draw there or
// hear a key from there, so AfterGlow.scr never waits for this app.

/// AfterGlow.scr is set as Windows' screensaver (else our own timer starts it)
static HANDED: AtomicBool = AtomicBool::new(false);

pub fn windows_starts_it() -> bool {
    HANDED.load(Ordering::Relaxed)
}

/// What to do about Windows' setting
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hand {
    /// set AfterGlow.scr (keeping what was there, unless it's ours already)
    Take,
    /// put back what was there before
    GiveBack,
    /// someone chose another screensaver in Windows since: theirs stays, ours goes off
    LetGo,
    Nothing,
}

/// `asked`: by a change in Settings (not at start). `ours`: AfterGlow.scr is
/// what's set now. `taken`: we have set it before and not given it back.
#[cfg_attr(not(windows), allow(dead_code))]
fn hand(on: bool, policy: bool, asked: bool, ours: bool, taken: bool) -> Hand {
    match (on && !policy, ours, taken) {
        (true, false, true) if !asked => Hand::LetGo,
        (true, ..) => Hand::Take,
        (false, false, false) => Hand::Nothing,
        (false, ..) => Hand::GiveBack,
    }
}

/// Windows' screensaver setting as it should be now. Run at start and on every
/// change in Settings (`asked`).
pub fn sync_windows(app: &AppHandle, asked: bool) {
    #[cfg(windows)]
    {
        use crate::scr;
        let Ok(dir) = app.path().app_config_dir() else { return };
        if asked {
            scr::Fails::clear(&dir); // switched on again after it failed: a fresh start
        } else if scr::Fails::read(&dir).gave_back {
            return; // (watch_windows switches it off)
        }
        let (on, after, lock) = {
            let p = prefs(app);
            (p.on, p.after, p.lock)
        };
        let now = crate::platform::saver_setting();
        let backup = scr::backup_file(&dir);
        let act = hand(on, crate::platform::policy_sets_saver(), asked, scr::is_ours(&now), backup.exists());
        match act {
            Hand::Take => {
                // what was there before is kept first: without that nothing is taken
                let kept = scr::is_ours(&now) || std::fs::write(&backup, serde_json::to_string_pretty(&now).unwrap_or_default()).is_ok();
                let set = if kept { scr::make().and_then(|path| crate::platform::set_saver(&path, (minutes(after).as_secs() as u32).max(1), lock)) } else { Err("the setting before it couldn't be kept".into()) };
                HANDED.store(set.is_ok(), Ordering::Relaxed);
                match set {
                    Ok(()) => crate::alog!("afterglow: screensaver: Windows starts AfterGlow.scr after {after} min{}", if lock { ", and locks" } else { "" }),
                    Err(e) => {
                        scr::give_back(&dir);
                        crate::alog!("afterglow: screensaver: Windows can't start it ({e}): AfterGlow's own timer does");
                    }
                }
            }
            Hand::GiveBack => {
                HANDED.store(false, Ordering::Relaxed);
                scr::give_back(&dir);
                crate::alog!("afterglow: screensaver: Windows' own setting put back");
            }
            Hand::LetGo => {
                let _ = std::fs::remove_file(&backup);
                switch_off(app, "another screensaver was chosen in Windows' settings");
            }
            Hand::Nothing => HANDED.store(false, Ordering::Relaxed),
        }
        if !on {
            scr::remove();
        }
    }
    #[cfg(not(windows))]
    let _ = (app, asked);
}

/// Every other second: has AfterGlow.scr given up? And once a minute: is it
/// still there (an antivirus may have taken it), and still the one chosen in
/// Windows' own settings?
#[cfg(windows)]
fn watch_windows(app: &AppHandle, look_around: bool) {
    use crate::scr;
    let Ok(dir) = app.path().app_config_dir() else { return };
    let fails = scr::Fails::read(&dir);
    if fails.gave_back {
        scr::Fails::clear(&dir);
        switch_off(app, &format!("it couldn't draw twice in a row ({}), so Windows has its own setting back", fails.why));
    } else if look_around && windows_starts_it() {
        if !scr::is_ours(&crate::platform::saver_setting()) {
            let _ = std::fs::remove_file(scr::backup_file(&dir));
            switch_off(app, "another screensaver was chosen in Windows' settings");
        } else if !scr::path().is_some_and(|p| p.exists()) {
            crate::alog!("afterglow: screensaver: AfterGlow.scr is gone: AfterGlow's own timer starts it");
            HANDED.store(false, Ordering::Relaxed);
            scr::give_back(&dir);
        }
    }
}

/// The screensaver off, as if in Settings, and why
#[cfg(windows)]
fn switch_off(app: &AppHandle, why: &str) {
    crate::alog!("afterglow: screensaver switched off: {why}");
    HANDED.store(false, Ordering::Relaxed);
    *LAST.lock().unwrap() = format!("switched off: {why}");
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.screensaver.on = false;
        s.clone()
    };
    settings::save(app, &snapshot);
    crate::tray::sync(app);
}

// ---- what AfterGlow.scr asks for while it runs (endpoint.rs) ----

/// When AfterGlow.scr last asked
static SCR_ASKED: Mutex<Option<Instant>> = Mutex::new(None);
static SCR_BLACK: AtomicBool = AtomicBool::new(false);
/// Reactions since then, numbered, for it to fetch
static SAID: Mutex<(u64, std::collections::VecDeque<(u64, serde_json::Value)>)> = Mutex::new((0, std::collections::VecDeque::new()));

/// AfterGlow.scr is on the screen (it asks every second)
fn scr_running() -> bool {
    SCR_ASKED.lock().unwrap_or_else(|p| p.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_millis(3500))
}

/// What's waiting, and the reactions after number `since`
#[cfg(windows)]
pub fn live(app: &AppHandle, since: Option<u64>, black: bool) -> serde_json::Value {
    let first = !scr_running();
    SCR_BLACK.store(black, Ordering::Relaxed);
    *SCR_ASKED.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
    if first {
        crate::alog!("afterglow: screensaver on (Windows')");
        host::apply_pause(app);
    }
    let said = SAID.lock().unwrap();
    let since = since.unwrap_or(said.0);
    let reactions: Vec<&serde_json::Value> = said.1.iter().filter(|(n, _)| *n > since).map(|(_, v)| v).collect();
    let reply = serde_json::json!({ "seq": said.0, "reactions": reactions });
    drop(said);
    let mut reply = reply;
    reply["state"] = serde_json::to_value(crate::hover::state_for(app, "screensaver")).unwrap_or_default();
    reply["waiting"] = crate::signals::lanterns(app).into_iter().map(|l| serde_json::json!([l.source, l.colour])).collect();
    reply["count"] = crate::signals::total(app).into();
    reply
}

// ---- Settings ----

#[derive(Serialize)]
pub struct State {
    pub prefs: Prefs,
    pub running: bool,
    /// "windows" (Windows starts it) | "policy" (a company sets the
    /// screensaver: AfterGlow's own timer) | "timer" (Windows couldn't be
    /// given it: the same) | "mac" | "other"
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
        if crate::platform::policy_sets_saver() {
            "policy"
        } else if windows_starts_it() || !p.on {
            "windows"
        } else {
            "timer"
        }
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
        if prefs.on {
            LAST.lock().unwrap().clear();
        }
        sync_windows(&app, true);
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
    fn windows_setting_is_taken_and_given_back_at_the_right_times() {
        // on: taken, at start and when asked, whether it's ours already or not
        assert_eq!(hand(true, false, true, false, false), Hand::Take);
        assert_eq!(hand(true, false, false, false, false), Hand::Take);
        assert_eq!(hand(true, false, false, true, true), Hand::Take);
        // another one chosen in Windows since: theirs stays, until ours is asked for again
        assert_eq!(hand(true, false, false, false, true), Hand::LetGo);
        assert_eq!(hand(true, false, true, false, true), Hand::Take);
        // off, or a company decides: given back if it was ever ours
        for (on, policy) in [(false, false), (true, true)] {
            for asked in [true, false] {
                assert_eq!(hand(on, policy, asked, true, true), Hand::GiveBack);
                assert_eq!(hand(on, policy, asked, true, false), Hand::GiveBack);
                assert_eq!(hand(on, policy, asked, false, true), Hand::GiveBack);
                assert_eq!(hand(on, policy, asked, false, false), Hand::Nothing);
            }
        }
    }

    #[test]
    fn the_timer_waits_its_whole_time_after_anything_spoke_against_it() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut t = Timer { clear: t0, armed: true };
        // AfterGlow started on a PC idle for an hour: a whole minute first
        assert!(!t.due(3600.0, 60.0, false, at(1)));
        assert!(!t.due(3659.0, 60.0, false, at(59)));
        assert!(t.due(3660.0, 60.0, false, at(60)));
        // a film ran for two hours and ended: not at once
        assert!(!t.due(7200.0, 60.0, true, at(7200)));
        assert!(!t.due(7230.0, 60.0, false, at(7230)));
        assert!(t.due(7260.0, 60.0, false, at(7260)));
        // input counts from the input
        assert!(!t.due(10.0, 60.0, false, at(9000)));
    }

    #[test]
    fn the_timer_starts_it_once_per_time_away() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut t = Timer { clear: t0, armed: false };
        assert!(!t.due(500.0, 60.0, false, at(500)));
        assert!(!t.due(0.5, 60.0, false, at(501)));
        assert!(t.due(60.0, 60.0, false, at(561)));
    }

    #[test]
    fn other_monitors_count_once_two_looks_agree() {
        let one: Screens = vec![(0, 0, 2560, 1440, 1.0)];
        let two: Screens = vec![(0, 0, 2560, 1440, 1.0), (2560, -487, 1080, 1920, 1.0)];
        let odd: Screens = vec![(0, 0, 1024, 768, 1.0)];
        let mut changed = None;
        assert_eq!(other_monitors(&two, two.clone(), &mut changed), None);
        // unplugged: seen twice
        assert_eq!(other_monitors(&two, one.clone(), &mut changed), None);
        assert_eq!(other_monitors(&two, one.clone(), &mut changed), Some(one.clone()));
        // a moment's odd size on the way doesn't count, nor does going back
        assert_eq!(other_monitors(&one, odd, &mut changed), None);
        assert_eq!(other_monitors(&one, two.clone(), &mut changed), None);
        assert_eq!(other_monitors(&one, one.clone(), &mut changed), None);
        assert_eq!(other_monitors(&one, two.clone(), &mut changed), None);
        // every monitor asleep: what's there stays
        assert_eq!(other_monitors(&one, Vec::new(), &mut changed), None);
        assert_eq!(changed, None);
        // the same size at another place, or another scale, is a change
        for moved in [vec![(0, 40, 2560, 1440, 1.0)], vec![(0, 0, 2560, 1440, 1.5)]] {
            assert_eq!(other_monitors(&one, moved.clone(), &mut changed), None);
            assert_eq!(other_monitors(&one, moved.clone(), &mut changed), Some(moved));
        }
    }

    #[test]
    fn it_locks_unless_the_system_has_or_you_are_sitting_there() {
        for by in [By::Timer, By::Hand] {
            assert!(locks(Over::Woken, true, by, true));
            assert!(!locks(Over::Woken, false, by, true));
            assert!(!locks(Over::SystemInFront, true, by, true));
            assert!(locks(Over::Failed, true, by, true));
        }
        assert!(locks(Over::Failed, true, By::Timer, false));
        assert!(!locks(Over::Failed, true, By::Hand, false));
    }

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
