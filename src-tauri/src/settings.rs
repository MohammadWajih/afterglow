// What the user picked, saved as JSON in the app's config folder
// (Windows: %APPDATA%\com.wajenaqv.afterglow\settings.json,
//  macOS: ~/Library/Application Support/com.wajenaqv.afterglow/settings.json):
//   wallpaper         which one (an id below)
//   options           per wallpaper, its URL options, e.g. {"jellyfish": {"tint": "cool"}}
//   pause_fullscreen  the pause rules
//   pause_on_battery
//   pause_covered     pause a monitor's wallpaper while app windows hide it
//   quiet_dnd         no pulses or flashes during Do Not Disturb
//   oled             OLED care: slow shift, black when paused or you're away
//   echo             a new message's light swells a few more times, and again when the desktop shows (opt in)
//   awake            keep awake: the apps, screen too, battery, how long after
//   edge             light at a screen edge while windows hide the desktop (edge.rs)
//   now_playing      the now-playing corner (nowplaying.rs)
//   hover            hover corners and how long quiet lasts (hover.rs)
//   jobs             long work that says when it's done (jobs.rs)
//   deskpet          the ASCII pet that mirrors jobs (deskpet.rs)
//   fps              frame rate for every wallpaper: 30 (smooth), 20 (light), 15 (eco)
//   theme            the Settings window's colours: afterglow, dark or light
//
// Also the commands the Settings window calls (get_settings, set_wallpaper, set_fps, set_renderer).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::host::{self, Host};
use crate::tray;

/// The wallpapers: (id, name in the tray). Each is a scene in native/src/scenes.rs.
/// Keep in sync with src/wallpapers/catalog.js.
pub const WALLPAPERS: &[(&str, &str)] = &[("jellyfish", "Jellyfish"), ("big-jellyfish", "Big jellyfish"), ("clock", "Clock"), ("shimmer", "Shimmer"), ("pond", "Pond"), ("undersea", "Under the surface"), ("silk", "Silk"), ("drape", "Drape"), ("marble", "Marble"), ("satin", "Satin"), ("blackcat", "Cat"), ("planet", "Planet"), ("worldmap", "World map"), ("ink", "Ink"), ("currents", "Currents"), ("magnet", "Magnet"), ("paws", "Paw prints"), ("sakura", "Sakura"), ("constellation", "Constellation"), ("silicon", "Stacked chips"), ("silicon-processor", "Processor"), ("silicon-dark", "In the dark"), ("circuit", "Circuit board"), ("attractor", "Attractor"), ("impossible", "Impossible"), ("radar", "Radar"), ("cloudsea", "Cloud sea"), ("startrails", "Star trails"), ("dashboard", "Dashboard"), ("eventhorizon", "Event horizon")];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub wallpaper: String,
    pub options: BTreeMap<String, BTreeMap<String, String>>,
    /// Starred wallpapers, in the order they were starred: first in Settings'
    /// grid and listed in the tray menu (set_favourite)
    pub favourites: Vec<String>,
    pub pause_fullscreen: bool,
    pub pause_on_battery: bool,
    pub pause_covered: bool,
    /// No pulses or flashes while the OS is in Do Not Disturb (counts still update)
    pub quiet_dnd: bool,
    pub fps: u32,
    /// "auto" (GPU when it works, else CPU), "gpu" or "cpu"
    pub renderer: String,
    /// Connectors switched on (connectors/mod.rs), by id
    pub connectors: BTreeMap<String, bool>,
    /// App registrations for the account connectors (client id, secret), by id
    pub clients: BTreeMap<String, crate::connectors::oauth::Client>,
    /// The apps heard from: allowed or blocked, and what they do (apps.rs)
    pub apps: crate::apps::Apps,
    /// Apps not heard from before start blocked
    pub new_apps_blocked: bool,
    /// The apps page's first-time card was finished or skipped
    pub apps_setup_done: bool,
    /// The first-run setup (Settings → welcome) was finished or skipped. New
    /// installs start without it; a settings file from before it existed
    /// counts as done, so people who already use AfterGlow never see it.
    #[serde(default = "setup_done_before_setup")]
    pub setup_done: bool,
    /// What older versions saved instead; load() turns them into apps
    #[serde(skip_serializing)]
    pub rules: Vec<crate::apps::Rule>,
    /// Rotating through wallpapers (extras.rs)
    pub rotate: crate::extras::Rotate,
    /// Steam connector parts and Steam ID (connectors/steam.rs; the key is in the keychain)
    pub steam: crate::connectors::steam::SteamPrefs,
    /// The hover clock (extras.rs, hoverclock.js)
    pub clock: crate::extras::Clock,
    /// What older versions saved: now the jellies' own option (load() moves it)
    #[serde(skip_serializing)]
    pub scramble: bool,
    /// OLED care (src/wallpapers/oled.js; host.rs apply_pause says when to rest)
    pub oled: bool,
    /// ...which rests the screen after this many minutes away
    pub oled_minutes: u32,
    /// Echo: a new message's light on the wallpaper swells a few more times, and once
    /// more when the desktop shows again (src/wallpapers/common.js echoOf). Off by default.
    pub echo: bool,
    /// Keep awake: which apps, screen, battery (awake.rs)
    pub awake: crate::awake::Awake,
    /// Long work that says when it's done (jobs.rs)
    pub jobs: crate::jobs::Prefs,
    /// Light at a screen edge, and the tray icon's colour (edge.rs)
    pub edge: crate::edge::Edge,
    /// What's playing, in a corner of the wallpaper (nowplaying.rs)
    pub now_playing: crate::nowplaying::Prefs,
    /// The DeskPet in a corner, mirroring job state (deskpet.rs)
    pub deskpet: crate::deskpet::Prefs,
    /// Hover corners, and how long quiet lasts (hover.rs)
    pub hover: crate::hover::Hover,
    /// Look for a newer version once a day (updates.rs)
    pub check_updates: bool,
    /// The Settings window's colours (src/themes.css)
    /// New installs start dark; a settings file from before themes stays green
    #[serde(default = "theme_before_themes")]
    pub theme: String,
    /// The system's own wallpaper while AfterGlow runs: "still" (of the wallpaper
    /// showing), "black" or "mine" (syswall.rs)
    pub system_wallpaper: String,
    /// Optional global shortcuts, none until recorded (shortcuts.rs)
    pub shortcuts: crate::shortcuts::Prefs,
    /// Where the Settings window was last left (winstate.rs)
    pub window: crate::winstate::Place,
    /// AfterGlow as the screensaver (screensaver.rs)
    pub screensaver: crate::screensaver::Prefs,
}

/// The frame rates on offer (Settings → performance)
pub const FPS_CHOICES: &[u32] = &[30, 20, 15];
/// OLED care's choices of minutes away
pub const OLED_MINUTES: &[u32] = &[2, 5, 10, 30];
/// The rendering choices (Settings → performance)
#[cfg(not(target_os = "macos"))]
pub const RENDERERS: &[&str] = &["auto", "gpu", "cpu"];
/// macOS: no CPU rendering (every Mac AfterGlow runs on has Metal; the 0.2.0
/// plan dropped the Mac's CPU path), so Settings hides the choice and a "cpu"
/// saved by an older version loads as "auto"
#[cfg(target_os = "macos")]
pub const RENDERERS: &[&str] = &["auto", "gpu"];
/// The themes (Settings → general)
pub const THEMES: &[&str] = &["afterglow", "dark", "light"];

fn setup_done_before_setup() -> bool {
    true
}

fn theme_before_themes() -> String {
    "afterglow".into()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wallpaper: "jellyfish".into(),
            options: BTreeMap::new(),
            favourites: Vec::new(),
            pause_fullscreen: true,
            pause_on_battery: true,
            pause_covered: true,
            quiet_dnd: true,
            fps: 30,
            renderer: "auto".into(),
            connectors: BTreeMap::new(),
            clients: BTreeMap::new(),
            apps: Default::default(),
            new_apps_blocked: false,
            apps_setup_done: false,
            setup_done: false,
            rules: Vec::new(),
            rotate: Default::default(),
            steam: Default::default(),
            clock: Default::default(),
            scramble: true,
            oled: false,
            oled_minutes: 5,
            echo: false,
            awake: Default::default(),
            edge: Default::default(),
            now_playing: Default::default(),
            deskpet: Default::default(),
            hover: Default::default(),
            jobs: Default::default(),
            check_updates: true,
            theme: "dark".into(),
            system_wallpaper: "still".into(),
            shortcuts: Default::default(),
            window: Default::default(),
            screensaver: Default::default(),
        }
    }
}

impl Settings {
    /// The chosen wallpaper's options as a URL query ("tint=cool&count=3"),
    /// plus the frame rate and renderer when they aren't the defaults.
    pub fn query(&self) -> String {
        let mut parts: Vec<String> = self
            .options
            .get(&self.wallpaper)
            .map(|opts| opts.iter().filter(|(k, v)| safe(k) && safe(v)).map(|(k, v)| format!("{k}={v}")).collect())
            .unwrap_or_default();
        if self.fps != 30 && FPS_CHOICES.contains(&self.fps) {
            parts.push(format!("fps={}", self.fps));
        }
        if self.renderer != "auto" && RENDERERS.contains(&self.renderer.as_str()) {
            parts.push(format!("render={}", self.renderer));
        }
        parts.join("&")
    }
}

/// Wallpapers taken out of the app, and what shows instead for anyone who had
/// one: showing, starred, in rotation or in the screensaver. Their code stays
/// in native/, so listing one again in WALLPAPERS brings it back. A wallpaper
/// taken out without a replacement here simply drops out of those lists (and
/// the default shows instead).
pub const RETIRED: &[(&str, &str)] = &[("blackhole", "eventhorizon")];

/// A saved wallpaper id as this version knows it: a retired one's replacement
pub fn current(id: &str) -> &str {
    RETIRED.iter().find(|(old, _)| *old == id).map_or(id, |(_, new)| new)
}

/// Every saved mention of a retired wallpaper becomes its replacement
fn retire(s: &mut Settings) {
    fn swap(id: &mut String) {
        let new = current(id);
        if new != id {
            *id = new.to_string();
        }
    }
    swap(&mut s.wallpaper);
    s.favourites.iter_mut().for_each(swap);
    s.rotate.walls.iter_mut().for_each(swap);
    swap(&mut s.screensaver.wallpaper);
    s.screensaver.turns.iter_mut().for_each(swap);
    // rotation: each wallpaper once, and only those this version has
    let mut seen: Vec<String> = Vec::new();
    s.rotate.walls.retain(|w| is_known(w) && !seen.contains(w) && { seen.push(w.clone()); true });
}

pub fn is_known(id: &str) -> bool {
    WALLPAPERS.iter().any(|(w, _)| *w == id)
}

/// Option keys and values are short words or numbers like "cool", "3" or "3.5"
/// (pond's heavy rain: dropped before 0.2.0, so it never showed): anything else
/// is dropped, so nothing odd ever reaches a page URL.
pub fn safe(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join("settings.json"))
}

/// The settings as saved in folder `dir`, without an app to ask and without
/// touching the file (AfterGlow.scr, scr.rs); defaults if it can't be read
#[cfg(windows)]
pub fn load_from(dir: &std::path::Path) -> Settings {
    tidy(fs::read_to_string(dir.join("settings.json")).ok().and_then(|t| parse(&t).ok()).unwrap_or_default())
}

pub fn load(app: &AppHandle) -> Settings {
    // A file that can't be read must not be lost: the next save would write
    // defaults over it. So a byte-order mark (some editors add one) is
    // ignored, and a file that still doesn't parse is copied aside to
    // settings.unreadable.json and logged before starting from defaults.
    let s: Settings = match path(app).and_then(|p| fs::read_to_string(&p).ok().map(|t| (p, t))) {
        None => Settings::default(),
        Some((p, text)) => match parse(&text) {
            Ok(s) => s,
            Err(e) => {
                let aside = p.with_file_name("settings.unreadable.json");
                let _ = fs::copy(&p, &aside);
                crate::alog!("afterglow: settings.json couldn't be read ({e}); kept a copy at {}; starting from defaults", aside.display());
                Settings::default()
            }
        },
    };
    tidy(s)
}

/// A settings file's text (a byte-order mark is ignored), as this or an older version saved it
fn parse(text: &str) -> Result<Settings, serde_json::Error> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
}

/// What older versions saved turned into what this one uses; anything unknown back to its default
fn tidy(mut s: Settings) -> Settings {
    crate::apps::migrate(&mut s);
    move_scramble(&mut s);
    split_listings(&mut s);
    retire(&mut s);
    s.edge = s.edge.tidy();
    s.jobs = s.jobs.tidy();
    s.now_playing = s.now_playing.clone().tidy(&s.clock.corner);
    s.deskpet = s.deskpet.clone().tidy();
    s.shortcuts = s.shortcuts.clone().tidy();
    s.screensaver.tidy();
    // the screensaver's OLED care starts as the desktop's is
    s.screensaver.oled.get_or_insert(s.oled);
    crate::deskpet::keep_clear(&mut s);
    crate::hover::pet_left(&mut s); // (no corner was free for it)
    if !is_known(&s.wallpaper) {
        s.wallpaper = Settings::default().wallpaper;
    }
    // each favourite once, and only wallpapers this version has
    s.favourites = std::mem::take(&mut s.favourites).into_iter().fold(Vec::new(), |list, id| starred(list, &id, true));
    if !FPS_CHOICES.contains(&s.fps) {
        s.fps = 30;
    }
    if !OLED_MINUTES.contains(&s.oled_minutes) {
        s.oled_minutes = 5;
    }
    if !RENDERERS.contains(&s.renderer.as_str()) {
        s.renderer = "auto".into();
    }
    if !crate::syswall::MODES.contains(&s.system_wallpaper.as_str()) {
        s.system_wallpaper = "still".into();
    }
    if !THEMES.contains(&s.theme.as_str()) {
        s.theme = "dark".into();
    }
    s
}

/// Silk's shape and silicon's board used to be options of one wallpaper; each
/// is its own listing now (owner, 2026-12-03), and silicon's memory bus is
/// gone. A saved choice moves to its listing, taking the other options along.
fn split_listings(s: &mut Settings) {
    split_option(s, "silk", "shape", &[("drape", "drape")]);
    split_option(s, "silicon", "board", &[("processor", "silicon-processor"), ("dark", "silicon-dark")]);
}

/// Takes `key` out of wallpaper `from`'s saved options. Where its value names a
/// listing in `to` (value, listing id), the other options are copied to that
/// listing, and if `from` is showing, that listing shows instead.
fn split_option(s: &mut Settings, from: &str, key: &str, to: &[(&str, &str)]) {
    let Some(opts) = s.options.get_mut(from) else { return };
    let Some(value) = opts.remove(key) else { return };
    let Some((_, id)) = to.iter().find(|(v, _)| *v == value) else { return };
    let rest = opts.clone();
    s.options.entry(id.to_string()).or_default().extend(rest);
    if s.wallpaper == from {
        s.wallpaper = id.to_string();
    }
}

/// The hover scramble was one switch for everything; only the jellies have it,
/// so switched off it becomes their own option.
fn move_scramble(s: &mut Settings) {
    if s.scramble {
        return;
    }
    s.scramble = true;
    for id in ["jellyfish", "big-jellyfish"] {
        s.options.entry(id.into()).or_default().insert("scramble".into(), "0".into());
    }
}

pub fn save(app: &AppHandle, s: &Settings) {
    let Some(p) = path(app) else { return };
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(s) {
        if let Err(e) = fs::write(&p, text) {
            crate::alog!("afterglow: could not save settings to {}: {e}", p.display());
        }
    }
}

/// Switch every monitor to wallpaper `id`. `options` replaces that
/// wallpaper's saved options; None keeps them (the tray's quick switch).
pub fn choose(app: &AppHandle, id: &str, options: Option<BTreeMap<String, String>>) -> Result<(), String> {
    if !is_known(id) {
        return Err(format!("unknown wallpaper {id}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.wallpaper = id.to_string();
        if let Some(opts) = options {
            let clean = opts.into_iter().filter(|(k, v)| safe(k) && safe(v)).collect();
            s.options.insert(id.to_string(), clean);
        }
        s.clone()
    };
    save(app, &snapshot);
    host::show_wallpaper(app);
    tray::sync(app);
    Ok(())
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Settings {
    app.state::<Host>().settings.lock().unwrap().clone()
}

#[tauri::command]
pub fn set_wallpaper(app: AppHandle, id: String, options: BTreeMap<String, String>) -> Result<(), String> {
    choose(&app, &id, Some(options))
}

/// The list of starred wallpapers with one starred (at the end) or unstarred.
/// Starring one twice keeps its place.
fn starred(mut list: Vec<String>, id: &str, on: bool) -> Vec<String> {
    list.retain(|w| is_known(w) && (on || w != id));
    if on && is_known(id) && !list.iter().any(|w| w == id) {
        list.push(id.to_string());
    }
    list
}

/// Settings → wallpaper: the star on a tile. Gives back the new list.
#[tauri::command]
pub fn set_favourite(app: AppHandle, id: String, on: bool) -> Result<Vec<String>, String> {
    if !is_known(&id) {
        return Err(format!("unknown wallpaper {id}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.favourites = starred(std::mem::take(&mut s.favourites), &id, on);
        s.clone()
    };
    save(&app, &snapshot);
    tray::sync(&app);
    Ok(snapshot.favourites)
}

/// The frame rate for every wallpaper (reloads them with the new rate).
#[tauri::command]
pub fn set_fps(app: AppHandle, fps: u32) -> Result<(), String> {
    if !FPS_CHOICES.contains(&fps) {
        return Err(format!("unsupported frame rate {fps}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.fps = fps;
        s.clone()
    };
    save(&app, &snapshot);
    host::show_wallpaper(&app);
    Ok(())
}

/// Settings → general: the window's colours. The page recolours itself; only
/// the window's own background (seen while resizing) is set from here.
#[tauri::command]
pub fn set_theme(app: AppHandle, theme: String) -> Result<(), String> {
    if !THEMES.contains(&theme.as_str()) {
        return Err(format!("unknown theme {theme}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.theme = theme;
        s.clone()
    };
    save(&app, &snapshot);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_background_color(Some(tray::settings_background(&snapshot.theme)));
    }
    Ok(())
}

/// Settings → performance: OLED care on or off (no reload needed)
#[tauri::command]
pub fn set_oled(app: AppHandle, on: bool, minutes: u32) -> Result<(), String> {
    if !OLED_MINUTES.contains(&minutes) {
        return Err(format!("unsupported number of minutes {minutes}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.oled = on;
        s.oled_minutes = minutes;
        s.clone()
    };
    save(&app, &snapshot);
    host::apply_pause(&app);
    Ok(())
}

/// Settings → apps: echo on or off (the walls hear it at once, no reload)
#[tauri::command]
pub fn set_echo(app: AppHandle, on: bool) -> Result<(), String> {
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.echo = on;
        s.clone()
    };
    save(&app, &snapshot);
    host::emit_to_walls(&app, "echo", on);
    Ok(())
}

/// How wallpapers are drawn: "auto", "gpu" or "cpu" (reloads them).
#[tauri::command]
pub fn set_renderer(app: AppHandle, renderer: String) -> Result<(), String> {
    if !RENDERERS.contains(&renderer.as_str()) {
        return Err(format!("unknown renderer {renderer}"));
    }
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.renderer = renderer;
        s.clone()
    };
    save(&app, &snapshot);
    host::show_wallpaper(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn favourites_keep_the_order_they_were_starred_in() {
        let s = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let list = super::starred(Vec::new(), "pond", true);
        let list = super::starred(list, "ink", true);
        let list = super::starred(list, "pond", true); // again: stays first
        assert_eq!(list, s(&["pond", "ink"]));
        let list = super::starred(list, "clock", true);
        assert_eq!(super::starred(list.clone(), "ink", false), s(&["pond", "clock"]));
        // one this version doesn't have (a removed wallpaper) drops out
        assert_eq!(super::starred(s(&["whirlpool", "pond"]), "ink", true), s(&["pond", "ink"]));
    }

    /// Someone whose wallpaper was taken out of the app: it moves to its
    /// replacement wherever it was named, and nothing is left pointing at it
    #[test]
    fn a_retired_wallpaper_moves_to_its_replacement_everywhere() {
        let mut s = Settings { wallpaper: "blackhole".into(), favourites: vec!["blackhole".into(), "eventhorizon".into(), "satin".into()], ..Settings::default() };
        s.rotate.walls = vec!["blackhole".into(), "satin".into(), "eventhorizon".into(), "gone".into()];
        s.screensaver.wallpaper = "blackhole".into();
        s.screensaver.turns = vec!["blackhole".into(), "eventhorizon".into(), "ink".into()];
        let s = tidy(s);
        assert_eq!(s.wallpaper, "eventhorizon");
        assert_eq!(s.favourites, vec!["eventhorizon".to_string(), "satin".to_string()]);
        assert_eq!(s.rotate.walls, vec!["eventhorizon".to_string(), "satin".to_string()]);
        assert_eq!(s.screensaver.wallpaper, "eventhorizon");
        assert_eq!(s.screensaver.turns, vec!["eventhorizon".to_string(), "ink".to_string()]);
        // one taken out with no replacement: the default
        assert_eq!(tidy(Settings { wallpaper: "gone".into(), ..Settings::default() }).wallpaper, Settings::default().wallpaper);
        assert!(!is_known("blackhole") && is_known("eventhorizon"));
    }

    #[test]
    fn split_listings_moves_saved_choices() {
        let mut s = super::Settings::default();
        s.wallpaper = "silicon".into();
        s.options.entry("silicon".into()).or_default().insert("board".into(), "dark".into());
        s.options.entry("silicon".into()).or_default().insert("tint".into(), "amber".into());
        s.options.entry("silk".into()).or_default().insert("shape".into(), "drape".into());
        super::split_listings(&mut s);
        assert_eq!(s.wallpaper, "silicon-dark");
        assert_eq!(s.options["silicon-dark"]["tint"], "amber");
        assert!(!s.options["silicon"].contains_key("board"));
        assert!(!s.options["silk"].contains_key("shape"));
        assert!(s.options.contains_key("drape"));
        // the memory bus is gone: stacked chips
        let mut b = super::Settings::default();
        b.wallpaper = "silicon".into();
        b.options.entry("silicon".into()).or_default().insert("board".into(), "bus".into());
        super::split_listings(&mut b);
        assert_eq!(b.wallpaper, "silicon");
    }

    use super::*;

    #[test]
    fn only_new_installs_get_the_first_run_setup() {
        // a settings file from an earlier version: no setup
        let old: Settings = serde_json::from_str(r#"{"wallpaper": "paws"}"#).unwrap();
        assert!(old.setup_done);
        // no file yet (a new install): the setup opens
        assert!(!Settings::default().setup_done);
    }

    #[test]
    fn scramble_off_moves_to_the_jellies() {
        let mut s: Settings = serde_json::from_str(r#"{"scramble": false, "options": {"jellyfish": {"tint": "cool"}}}"#).unwrap();
        move_scramble(&mut s);
        assert_eq!(s.options["jellyfish"]["scramble"], "0");
        assert_eq!(s.options["jellyfish"]["tint"], "cool");
        assert_eq!(s.options["big-jellyfish"]["scramble"], "0");
        assert!(!serde_json::to_string(&s).unwrap().contains("\"scramble\":false"));
        // and stays as it is once moved
        let mut again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        again.options.clear();
        move_scramble(&mut again);
        assert!(again.options.is_empty());
    }

    #[test]
    fn only_new_installs_start_dark() {
        assert_eq!(Settings::default().theme, "dark");
        let old: Settings = serde_json::from_str(r#"{"wallpaper": "paws"}"#).unwrap();
        assert_eq!(old.theme, "afterglow");
        let picked: Settings = serde_json::from_str(r#"{"theme": "light"}"#).unwrap();
        assert_eq!(picked.theme, "light");
    }
}

/// Settings files from 0.1.24 and earlier (WS10-3): what people already have
/// must load with every choice kept, and save back the same.
#[cfg(test)]
mod migration {
    use super::*;

    const V0_1_24: &str = include_str!("../tests/fixtures/settings-0.1.24.json");

    fn load_text(text: &str) -> Settings {
        tidy(parse(text).expect("parses"))
    }

    #[test]
    fn a_0_1_24_file_keeps_every_choice() {
        let s = load_text(V0_1_24);
        assert_eq!(s.wallpaper, "satin");
        assert_eq!(s.options["satin"]["tint"], "warm");
        assert_eq!(s.options["satin"]["look"], "lines");
        assert_eq!(s.options["jellyfish"]["scramble"], "0");
        assert_eq!((s.fps, s.renderer.as_str(), s.theme.as_str()), (20, "gpu", "afterglow"));
        assert!(!s.pause_on_battery && !s.quiet_dnd && s.pause_covered);
        assert!(s.oled && s.echo && !s.check_updates && s.setup_done && s.apps_setup_done && s.new_apps_blocked);
        assert_eq!(s.oled_minutes, 10);
        // the three it had, and Gmail (connected) stays allowed
        assert_eq!(s.apps.len(), 4);
        assert!(!s.apps["gmail"].blocked);
        assert!(s.apps["teams"].blocked);
        assert_eq!((s.apps["slack"].on_new.as_str(), s.apps["slack"].colour.as_str(), s.apps["slack"].count), ("flash", "#9650c8", false));
        assert_eq!(s.apps["whatsapp"].seen, 1764900000000);
        assert_eq!((s.clock.corner.as_str(), s.clock.colour.as_str(), s.clock.size.as_str(), s.clock.hours.as_str()), ("bottom-left", "brand", "large", "24"));
        assert!(s.clock.always);
        assert_eq!((s.now_playing.show.as_str(), s.now_playing.corner.as_str(), s.now_playing.size.as_str()), ("always", "bottom-right", "small"));
        assert_eq!(s.hover.corners.get("top-left").map(String::as_str), Some("quiet"));
        assert_eq!((s.hover.haze.as_str(), s.hover.colour.as_str()), ("strong", "white"));
        assert!(s.hover.fade && s.hover.hold_ctrl);
        assert!(s.rotate.on);
        assert_eq!(s.rotate.walls, ["satin", "marble", "pond"]);
        assert!(s.edge.on && s.jobs.on);
        // what the wallpaper is told
        assert_eq!(s.query(), "look=lines&tint=warm&fps=20&render=gpu");
    }

    #[test]
    fn a_0_1_24_file_saves_back_the_same() {
        let s = load_text(V0_1_24);
        let saved = serde_json::to_value(&s).unwrap();
        let again = serde_json::to_value(load_text(&saved.to_string())).unwrap();
        assert_eq!(saved, again);
        // and every key the file had is still there
        let file: serde_json::Value = serde_json::from_str(V0_1_24).unwrap();
        for key in file.as_object().unwrap().keys() {
            assert!(saved.get(key).is_some(), "{key} was dropped");
        }
    }

    #[test]
    fn a_byte_order_mark_and_keys_from_a_newer_version_are_fine() {
        let text = format!("\u{feff}{}", V0_1_24.replacen('{', r#"{"made_by_0_3": {"x": 1}, "#, 1));
        let s = load_text(&text);
        assert_eq!(s.wallpaper, "satin");
    }

    #[test]
    fn a_file_that_does_not_parse_is_an_error_not_defaults() {
        // load() then keeps a copy aside before starting from defaults
        assert!(parse("{\"wallpaper\": \"satin\",").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn older_files_are_brought_up_to_date() {
        // before apps, listings and themes: rules, the scramble switch, silicon's board
        let old = r#"{
            "wallpaper": "silicon",
            "options": { "silicon": { "board": "processor", "tint": "amber" } },
            "rules": [
                { "source": "*", "on_new": "nothing", "colour": "", "count": true },
                { "source": "whatsapp", "on_new": "flash", "colour": "", "count": true },
                { "source": "slack", "on_new": "pulse", "colour": "", "count": true }
            ],
            "scramble": false,
            "fps": 24,
            "renderer": "webgl",
            "oled_minutes": 7
        }"#;
        let s = load_text(old);
        assert_eq!(s.wallpaper, "silicon-processor");
        assert_eq!(s.options["silicon-processor"]["tint"], "amber");
        assert!(s.new_apps_blocked, "the * rule said nothing for new apps");
        assert_eq!(s.apps["whatsapp"].on_new, "flash");
        assert!(s.apps.contains_key("slack"));
        assert!(s.rules.is_empty());
        assert!(s.apps_setup_done);
        assert_eq!(s.options["jellyfish"]["scramble"], "0");
        assert_eq!(s.options["big-jellyfish"]["scramble"], "0");
        // values no version offers go back to their defaults
        assert_eq!((s.fps, s.renderer.as_str(), s.oled_minutes), (30, "auto", 5));
        // a file from before setup and themes: no first-run setup, the green theme
        assert!(s.setup_done);
        assert_eq!(s.theme, "afterglow");
        // rules are never written back
        assert!(!serde_json::to_string(&s).unwrap().contains("\"rules\""));
    }

    #[test]
    fn an_unknown_wallpaper_falls_back_to_the_default() {
        let s = load_text(r#"{"wallpaper": "aurora"}"#);
        assert_eq!(s.wallpaper, "jellyfish");
    }

    // ---- what 0.2.0 renamed or dropped (WS9-2) ----

    /// Every wallpaper and option choice Settings offered in 0.1.24 (its
    /// src/wallpapers/catalog.js), as [wallpaper, option, value]; "" = defaults
    const CHOICES_0_1_24: &str = include_str!("../tests/fixtures/choices-0.1.24.json");

    fn choices() -> Vec<[String; 3]> {
        serde_json::from_str(CHOICES_0_1_24).expect("the 0.1.24 choices")
    }

    #[test]
    fn every_0_1_24_wallpaper_is_still_offered() {
        let mut walls: Vec<String> = choices().into_iter().map(|[w, _, _]| w).collect();
        walls.dedup();
        assert_eq!(walls.len(), 25);
        for w in &walls {
            // still offered, or taken out with a replacement that shows instead
            let now = current(w);
            assert!(is_known(now), "0.1.24's {w} is gone with no replacement: a saved choice of it would fall back to jellyfish");
            let s = load_text(&format!(r#"{{"wallpaper": "{w}"}}"#));
            assert_eq!(s.wallpaper, now);
        }
    }

    #[test]
    fn every_0_1_24_option_choice_is_kept() {
        for [w, key, value] in choices().into_iter().filter(|c| !c[1].is_empty()) {
            let text = serde_json::json!({ "wallpaper": w, "options": { &w: { &key: &value } } }).to_string();
            let s = load_text(&text);
            // silk's shape and silicon's board became listings of their own
            let moved = (w == "silk" && key == "shape") || (w == "silicon" && key == "board");
            // a retired wallpaper keeps its saved options (it can come back), but
            // what shows is its replacement, with that one's own
            if !moved && is_known(&w) {
                assert_eq!(s.options[&w].get(&key), Some(&value), "{w} {key}={value}");
                assert!(s.query().contains(&format!("{key}={value}")), "{w} {key}={value} isn't told to the wallpaper");
            }
        }
    }

    #[test]
    fn every_renderer_0_1_24_saved_loads() {
        for r in ["auto", "gpu", "cpu"] {
            let s = load_text(&format!(r#"{{"renderer": "{r}"}}"#));
            // the Mac has no CPU path in 0.2.0: "cpu" loads as "auto" there
            let want = if cfg!(target_os = "macos") && r == "cpu" { "auto" } else { r };
            assert_eq!(s.renderer, want);
        }
    }

    /// 0.2.0 draws every wallpaper natively: each one 0.1.24 offered has a native
    /// scene, and each hover-clock style a native style
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn every_0_1_24_wallpaper_and_clock_style_is_drawn_natively() {
        for [w, _, _] in choices() {
            assert!(afterglow_native::scenes::by_name(&w).is_some(), "no native {w}");
        }
        assert_eq!(crate::extras::CLOCK_STYLES, &afterglow_native::scenes::clockstyles::STYLES[..]);
    }

    /// Not a pass/fail test (WS1 is still adding CPU versions): which saved
    /// 0.1.24 choices have no native CPU version, so with Rendering = CPU they
    /// are still drawn by the web engine. Workstream 8 removes that engine.
    ///   cargo test --lib cpu_gaps -- --ignored --nocapture
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn cpu_gaps_in_0_1_24_choices() {
        let mut gaps = Vec::new();
        let all = choices();
        for [w, key, value] in &all {
            let mut opts = afterglow_native::scenes::Opts::new();
            if !key.is_empty() {
                opts.insert(key.clone(), value.clone());
            }
            if !afterglow_native::wall::cpu_can_draw(w, &opts) {
                gaps.push(if key.is_empty() { w.clone() } else { format!("{w} {key}={value}") });
            }
        }
        println!("{} of {} 0.1.24 choices have no native CPU version:\n  {}", gaps.len(), all.len(), gaps.join("\n  "));
    }
}
