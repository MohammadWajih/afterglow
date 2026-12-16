// Optional global shortcuts (Settings → general → shortcuts): key
// combinations that work whatever app is in front. Off until you record
// one; both start empty (settings.json `shortcuts`).
//
//   pause  the wallpaper freezes, or runs again (the tray's Pause)
//   seen   every light on the edge goes out and the desk pet goes back in,
//          as if you had rested the cursor on each. The waiting list keeps
//          everything: nothing is marked seen (edge::clear).
//
// Nothing else happens when one is used: no sound, no popup.
//
// Keys are written the way the page records them: modifiers, then one key
// by its place on the keyboard, e.g. "Ctrl+Alt+KeyP". A combination another
// app already holds can't be taken (Windows says so; macOS doesn't tell):
// set_shortcut refuses it and the old choice stays.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::host::Host;

/// The shortcuts there are
pub const WHICH: &[&str] = &["pause", "seen", "screensaver"];

/// The keys for each ("" = none)
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub pause: String,
    pub seen: String,
    pub screensaver: String,
}

impl Prefs {
    fn get(&self, which: &str) -> &str {
        match which {
            "pause" => &self.pause,
            "screensaver" => &self.screensaver,
            _ => &self.seen,
        }
    }

    fn set(&mut self, which: &str, keys: &str) {
        let slot = match which {
            "pause" => &mut self.pause,
            "screensaver" => &mut self.screensaver,
            _ => &mut self.seen,
        };
        *slot = keys.to_string();
    }

    /// Keys that can't be a shortcut are dropped, and so is the second of two alike
    pub fn tidy(mut self) -> Self {
        for which in WHICH {
            if parse(self.get(which)).is_err() {
                self.set(which, "");
            }
        }
        // a later one with an earlier one's keys is dropped
        for (i, which) in WHICH.iter().enumerate() {
            if WHICH[..i].iter().any(|earlier| same(self.get(earlier), self.get(which))) {
                self.set(which, "");
            }
        }
        self
    }
}

/// The ones registered with the system now
#[derive(Default)]
pub struct Shortcuts {
    active: Mutex<Vec<(&'static str, Shortcut)>>,
    /// Let go of while Settings records keys (`shortcuts_listen`), to be taken back after
    let_go: Mutex<Vec<(&'static str, Shortcut)>>,
}

/// Keys as a shortcut: one key with Ctrl, Alt or the Windows / Command key
/// (Shift alone would take a letter away from typing)
pub fn parse(keys: &str) -> Result<Shortcut, String> {
    let shortcut: Shortcut = keys.parse().map_err(|_| "those keys can't be a shortcut".to_string())?;
    if !shortcut.mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER) {
        return Err("a shortcut needs Ctrl, Alt or the Windows / Command key".into());
    }
    Ok(shortcut)
}

fn same(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// The plugin, with what a shortcut does when it's pressed
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            let which = app.state::<Shortcuts>().active.lock().unwrap().iter().find(|(_, s)| s == shortcut).map(|(which, _)| *which);
            if let Some(which) = which {
                run(app, which);
            }
        })
        .build()
}

/// A shortcut was pressed
fn run(app: &AppHandle, which: &str) {
    // keys held down repeat: one press, one change
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|at| at.elapsed() < Duration::from_millis(300)) {
            return;
        }
        *last = Some(Instant::now());
    }
    crate::alog!("afterglow: shortcut: {which}");
    match which {
        "pause" => {
            let on = !app.state::<Host>().user_paused.load(std::sync::atomic::Ordering::Relaxed);
            crate::host::set_paused(app.clone(), on);
        }
        "screensaver" => {
            if let Err(e) = crate::screensaver::start(app, crate::screensaver::By::Hand) {
                crate::alog!("afterglow: screensaver didn't start: {e}");
            }
        }
        _ => {
            crate::edge::clear(app);
            crate::jobs::hush(app);
            crate::petpop::go_in(app);
        }
    }
}

/// At start: register the saved ones. One that another app holds now stays
/// saved and is tried again at the next start; Settings says so meanwhile.
pub fn start(app: &AppHandle) {
    let prefs = app.state::<Host>().settings.lock().unwrap().shortcuts.clone();
    for which in WHICH {
        let Ok(shortcut) = parse(prefs.get(which)) else { continue };
        match app.global_shortcut().register(shortcut) {
            Ok(()) => app.state::<Shortcuts>().active.lock().unwrap().push((which, shortcut)),
            Err(e) => crate::alog!("afterglow: shortcut {which}: its keys are taken ({e})"),
        }
    }
}

/// Settings is recording keys (`on`), or has finished. While it records,
/// AfterGlow lets go of its own shortcuts: held, their keys would never
/// reach the page (and would pause the wallpaper instead).
#[tauri::command]
pub fn shortcuts_listen(app: AppHandle, on: bool) {
    listen(&app, on);
}

pub fn listen(app: &AppHandle, on: bool) {
    let shortcuts = app.state::<Shortcuts>();
    let mut let_go = shortcuts.let_go.lock().unwrap();
    let mut active = shortcuts.active.lock().unwrap();
    if on {
        for (which, shortcut) in active.drain(..) {
            let _ = app.global_shortcut().unregister(shortcut);
            let_go.push((which, shortcut));
        }
        return;
    }
    for (which, shortcut) in let_go.drain(..) {
        match app.global_shortcut().register(shortcut) {
            Ok(()) => active.push((which, shortcut)),
            Err(e) => crate::alog!("afterglow: shortcut {which}: its keys are taken ({e})"),
        }
    }
}

#[derive(Serialize)]
pub struct Line {
    /// "" = none
    keys: String,
    /// Registered with the system (false with keys: another app holds them now)
    active: bool,
}

#[derive(Serialize)]
pub struct State {
    pause: Line,
    seen: Line,
    screensaver: Line,
    mac: bool,
}

#[tauri::command]
pub fn shortcuts_state(app: AppHandle) -> State {
    let prefs = app.state::<Host>().settings.lock().unwrap().shortcuts.clone();
    let active: Vec<&str> = app.state::<Shortcuts>().active.lock().unwrap().iter().map(|(which, _)| *which).collect();
    let line = |which: &str| Line { keys: prefs.get(which).to_string(), active: active.contains(&which) };
    State { pause: line("pause"), seen: line("seen"), screensaver: line("screensaver"), mac: cfg!(target_os = "macos") }
}

/// Settings: record keys for a shortcut, or clear it (`keys` ""). Refused,
/// with the old choice kept: keys that can't be a shortcut, the other
/// shortcut's keys ("same"), keys another app holds ("taken").
#[tauri::command]
pub fn set_shortcut(app: AppHandle, which: String, keys: String) -> Result<State, String> {
    let Some(which) = WHICH.iter().copied().find(|w| *w == which) else { return Err(format!("unknown shortcut {which}")) };
    let before = app.state::<Host>().settings.lock().unwrap().shortcuts.clone();
    let new = if keys.is_empty() { None } else { Some(parse(&keys)?) };
    if new.is_some() && WHICH.iter().any(|other| *other != which && same(&keys, before.get(other))) {
        return Err("same".into());
    }
    let shortcuts = app.state::<Shortcuts>();
    let old = shortcuts.active.lock().unwrap().iter().find(|(w, _)| *w == which).map(|(_, s)| *s);
    if new != old {
        // the new one first: if it can't be had, the old one is still there
        if let Some(shortcut) = new {
            if app.global_shortcut().register(shortcut).is_err() {
                return Err("taken".into());
            }
        }
        if let Some(shortcut) = old {
            let _ = app.global_shortcut().unregister(shortcut);
        }
        let mut active = shortcuts.active.lock().unwrap();
        active.retain(|(w, _)| *w != which);
        if let Some(shortcut) = new {
            active.push((which, shortcut));
        }
    }
    {
        let host = app.state::<Host>();
        let mut s = host.settings.lock().unwrap();
        s.shortcuts.set(which, &keys);
        crate::settings::save(&app, &s);
    }
    crate::alog!("afterglow: shortcut {which} {}", if keys.is_empty() { "cleared" } else { "set" });
    Ok(shortcuts_state(app.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_one_key_with_ctrl_alt_or_the_system_key() {
        assert!(parse("Ctrl+Alt+KeyP").is_ok());
        assert!(parse("Super+Alt+KeyM").is_ok());
        assert!(parse("Ctrl+Shift+F5").is_ok());
        // typing keys stay typing keys
        assert!(parse("KeyP").is_err());
        assert!(parse("Shift+KeyP").is_err());
        // no key, or nothing at all
        assert!(parse("Ctrl+Alt").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn both_start_empty_and_bad_or_doubled_keys_are_dropped() {
        let s: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.shortcuts, Prefs::default());
        assert_eq!(Prefs::default().pause, "");
        let tidied = Prefs { pause: "Ctrl+Alt+KeyP".into(), seen: "Alt+Ctrl+KeyP".into(), ..Prefs::default() }.tidy();
        assert_eq!(tidied, Prefs { pause: "Ctrl+Alt+KeyP".into(), ..Prefs::default() });
        let tidied = Prefs { pause: "KeyP".into(), seen: "Ctrl+Alt+KeyM".into(), screensaver: "Ctrl+Alt+KeyM".into() }.tidy();
        assert_eq!(tidied, Prefs { seen: "Ctrl+Alt+KeyM".into(), ..Prefs::default() });
    }
}
