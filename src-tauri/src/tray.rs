// The tray (Windows) / menu bar (macOS) icon and its menu:
//   0.1.2 is ready: restart to update   (only while an update waits, updates.rs)
//   favourites         the favourite wallpapers by name (Settings → wallpaper),
//                      one click each, a line under them; not there when none
//   Wallpaper ▸        every wallpaper (one ticked), and Rotate wallpapers
//   Try a signal ▸     the simulator (development builds only)
//   Pause ▸            pause now (stop every wallpaper, no CPU, until unticked),
//                      and the rules: hidden by windows, an app is
//                      fullscreen, on battery (only with a battery)
//   Keep awake ▸       why it's awake now, then off / 30 minutes / 1 hour /
//                      2 hours / until turned off
//   Settings…          the AfterGlow window
//   Quit AfterGlow
// Only what you'd change on the spot; what you set once (frame rate, Do Not
// Disturb, start at login) is in Settings.
// The tooltip names the wallpaper that's showing and who's waiting; the icon
// takes the waiting apps' colours (set_colour, edge.rs).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_autostart::ManagerExt;

use crate::host::{self, Host};
use crate::settings::{self, Settings, WALLPAPERS};
use crate::signals::{self, Signal};

const TRAY_ID: &str = "afterglow";

/// The menu's radio-style items, kept so their ticks can follow changes made
/// in the Settings window (sync).
#[derive(Default)]
pub struct TrayItems {
    walls: Mutex<Vec<(String, CheckMenuItem<Wry>)>>,
    /// The favourite wallpapers' lines above Wallpaper ▸ (show_favourites)
    favourites: Mutex<Option<Favourites>>,
    awake: Mutex<Vec<(&'static str, CheckMenuItem<Wry>)>>,
    rotate: Mutex<Option<CheckMenuItem<Wry>>>,
    /// Pause ▸, by menu id
    pause: Mutex<Vec<(&'static str, CheckMenuItem<Wry>)>>,
    awake_line: Mutex<Option<AwakeLine>>,
    /// The greyed line on top: what AfterGlow is doing (status_text)
    status: Mutex<Option<MenuItem<Wry>>>,
}

/// The starred wallpapers in the menu itself: one line each and a separator
/// under them, put in before Wallpaper ▸ and made again when the list changes.
struct Favourites {
    menu: Menu<Wry>,
    /// The line they go in before
    before: Submenu<Wry>,
    lines: Vec<(String, CheckMenuItem<Wry>)>,
    separator: Option<PredefinedMenuItem<Wry>>,
}

/// The line on top of Keep awake ▸, only there while there's something to say
struct AwakeLine {
    menu: Submenu<Wry>,
    line: MenuItem<Wry>,
    separator: PredefinedMenuItem<Wry>,
    shown: bool,
}

/// Try a signal ▸: (label, signal). "waiting" adds 3 to the simulator's own
/// count, "nothing waiting" clears it.
const TRIES: &[(&str, &str)] = &[
    ("WhatsApp message", r#"{"source":"whatsapp","kind":"new"}"#),
    ("Gmail email", r#"{"source":"gmail","kind":"new"}"#),
    ("Slack message", r#"{"source":"slack","kind":"new"}"#),
    ("3 more waiting", "waiting+3"),
    ("Nothing waiting", "waiting=0"),
    ("Flash", r#"{"source":"simulator","kind":"flash"}"#),
];
static SIM_WAITING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn try_signal(_app: &AppHandle, what: &str) -> Option<Signal> {
    let n = match what {
        "waiting+3" => SIM_WAITING.fetch_add(3, Ordering::Relaxed) + 3,
        "waiting=0" => {
            SIM_WAITING.store(0, Ordering::Relaxed);
            0
        }
        json => return serde_json::from_str(json).ok(),
    };
    let json = if n == 0 { r#"{"source":"simulator","kind":"clear"}"#.to_string() } else { format!(r#"{{"source":"simulator","kind":"unread","count":{n}}}"#) };
    serde_json::from_str(&json).ok()
}

/// The tray menu's top line (owner, 2026-12-03): the wallpaper, then whether
/// it is paused and why, or how many apps are waiting. Kept fresh by a 2 s
/// thread (status_loop), since a menu can't ask just before it opens.
fn status_text(app: &AppHandle) -> String {
    let host = app.state::<Host>();
    let wallpaper = host.settings.lock().unwrap().wallpaper.clone();
    let name = WALLPAPERS.iter().find(|(id, _)| *id == wallpaper).map(|(_, name)| *name).unwrap_or("AfterGlow");
    // every screen's reason ("" = drawing), from the pause loop
    let reasons: Vec<&'static str> = host.reasons.lock().unwrap().values().flatten().copied().collect();
    let drawing = reasons.iter().any(|r| r.is_empty());
    let paused = if host.user_paused.load(Ordering::Relaxed) {
        Some("paused")
    } else if drawing || reasons.is_empty() {
        None
    } else if reasons.contains(&"fullscreen") {
        Some("paused: an app is fullscreen")
    } else if reasons.contains(&"battery") {
        Some("paused: on battery")
    } else if reasons.contains(&"resting") {
        Some("resting: you're away")
    } else {
        Some("paused: hidden by windows")
    };
    let waiting = crate::signals::all_lanterns(app).len();
    let tail = match (paused, waiting) {
        (Some(p), _) => p.to_string(),
        _ if crate::hover::quiet(app) => "quiet".to_string(),
        (None, 0) => "nothing waiting".to_string(),
        (None, 1) => "1 app waiting".to_string(),
        (None, n) => format!("{n} apps waiting"),
    };
    // in a menu, & underlines the next letter; && is a plain one
    format!("{name} · {tail}").replace('&', "&&")
}

fn status_loop(app: AppHandle) {
    let mut shown = String::new();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let text = status_text(&app);
        if text != shown {
            shown = text.clone();
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(item) = a.try_state::<TrayItems>().and_then(|i| i.status.lock().unwrap().clone()) {
                    let _ = item.set_text(text);
                }
            });
        }
    }
}

fn tooltip(s: &Settings) -> String {
    let name = WALLPAPERS.iter().find(|(id, _)| *id == s.wallpaper).map(|(_, name)| *name).unwrap_or("AfterGlow");
    format!("AfterGlow · {name}")
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let saved = app.state::<Host>().settings.lock().unwrap().clone();

    let walls: Vec<(String, CheckMenuItem<Wry>)> = WALLPAPERS
        .iter()
        .map(|(id, name)| Ok((id.to_string(), CheckMenuItem::with_id(app, format!("wall:{id}"), *name, true, saved.wallpaper == *id, None::<&str>)?)))
        .collect::<tauri::Result<_>>()?;
    let wall_refs: Vec<&dyn IsMenuItem<Wry>> = walls.iter().map(|(_, i)| i as &dyn IsMenuItem<Wry>).collect();
    let wallpaper_menu = Submenu::with_items(app, "Wallpaper", true, &wall_refs)?;
    let rotate = CheckMenuItem::with_id(app, "rotate", "Rotate wallpapers", true, saved.rotate.on, None::<&str>)?;
    wallpaper_menu.append_items(&[&PredefinedMenuItem::separator(app)?, &rotate])?;
    let awake: Vec<(&'static str, CheckMenuItem<Wry>)> = crate::awake::CHOICES
        .iter()
        .map(|(id, name)| Ok((*id, CheckMenuItem::with_id(app, format!("awake:{id}"), *name, true, *id == "off", None::<&str>)?)))
        .collect::<tauri::Result<_>>()?;
    let awake_refs: Vec<&dyn IsMenuItem<Wry>> = awake.iter().map(|(_, i)| i as &dyn IsMenuItem<Wry>).collect();
    let awake_menu = Submenu::with_items(app, "Keep awake", true, &awake_refs)?;
    let awake_line = AwakeLine {
        menu: awake_menu.clone(),
        line: MenuItem::with_id(app, "awake-line", "", false, None::<&str>)?,
        separator: PredefinedMenuItem::separator(app)?,
        shown: false,
    };
    // Try a signal ▸ the simulator, from the tray so nothing covers the wallpaper
    let tries: Vec<MenuItem<Wry>> = TRIES
        .iter()
        .enumerate()
        .map(|(i, (label, _))| MenuItem::with_id(app, format!("try:{i}"), *label, true, None::<&str>))
        .collect::<tauri::Result<_>>()?;
    let try_refs: Vec<&dyn IsMenuItem<Wry>> = tries.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let try_menu = Submenu::with_items(app, "Try a signal", true, &try_refs)?;

    let pause = CheckMenuItem::with_id(app, "pause", "Pause now", true, false, None::<&str>)?;
    let covered = CheckMenuItem::with_id(app, "pause-covered", "When hidden by windows", true, saved.pause_covered, None::<&str>)?;
    let fullscreen = CheckMenuItem::with_id(app, "pause-fullscreen", "When an app is fullscreen", true, saved.pause_fullscreen, None::<&str>)?;
    let on_battery = if cfg!(target_os = "macos") { "On battery or in Low Power Mode" } else { "On battery" };
    let battery = CheckMenuItem::with_id(app, "pause-battery", on_battery, true, saved.pause_on_battery, None::<&str>)?;
    let pause_menu = Submenu::with_items(app, "Pause", true, &[&pause, &PredefinedMenuItem::separator(app)?, &covered, &fullscreen])?;
    if crate::platform::has_battery() {
        pause_menu.append(&battery)?;
    }
    let saver = MenuItem::with_id(app, "screensaver", "Start screensaver", true, None::<&str>)?;
    let open_settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit AfterGlow", true, None::<&str>)?;
    let status = MenuItem::with_id(app, "status", status_text(app), false, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &PredefinedMenuItem::separator(app)?, &wallpaper_menu, &pause_menu, &awake_menu, &saver, &PredefinedMenuItem::separator(app)?, &open_settings, &quit])?;
    if cfg!(debug_assertions) {
        menu.insert(&try_menu, 3)?;
    }

    crate::updates::set_menu(app, menu.clone());
    app.manage(TrayItems {
        walls: Mutex::new(walls),
        favourites: Mutex::new(Some(Favourites { menu: menu.clone(), before: wallpaper_menu.clone(), lines: Vec::new(), separator: None })),
        awake: Mutex::new(awake),
        rotate: Mutex::new(Some(rotate.clone())),
        pause: Mutex::new(vec![("pause", pause.clone()), ("pause-covered", covered.clone()), ("pause-fullscreen", fullscreen.clone()), ("pause-battery", battery.clone())]),
        awake_line: Mutex::new(Some(awake_line)),
        status: Mutex::new(Some(status)),
    });
    let a = app.clone();
    std::thread::spawn(move || status_loop(a));
    sync(app); // Keep awake's "Off" depends on the saved apps

    // Windows: the usual tray manners, right click for the menu and a double
    // click opens Settings (owner, 2026-12-03); a left click on its own does
    // nothing. macOS: a menu bar icon opens its menu on a click.
    let mut tray = TrayIconBuilder::with_id(TRAY_ID).tooltip(tooltip(&saved)).menu(&menu).show_menu_on_left_click(cfg!(target_os = "macos"));
    tray = tray.on_tray_icon_event(|icon, event| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event {
            show_settings(icon.app_handle());
        }
    });
    // The AG logo made for small sizes (scripts/icon.js): green on a black
    // plate on Windows; a black template image on macOS, recoloured by the
    // menu bar for light and dark mode
    #[cfg(target_os = "macos")]
    {
        tray = tray.icon(Image::from_bytes(ICON)?).icon_as_template(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        tray = tray.icon(Image::from_bytes(ICON)?);
    }
    tray.on_menu_event(move |app, event| {
        let id = event.id.as_ref();
        // Wallpaper ▸ <one> or a favourite: switch, keeping that wallpaper's saved options
        if let Some(wall) = id.strip_prefix("wall:").or_else(|| id.strip_prefix("fav:")) {
            if let Err(e) = settings::choose(app, wall, None) {
                crate::alog!("afterglow: {e}");
            }
            sync(app); // also re-ticks the item if it was clicked while already ticked
            return;
        }
        // Try a signal ▸ <one>
        if let Some(i) = id.strip_prefix("try:").and_then(|n| n.parse::<usize>().ok()) {
            if let Some((_, json)) = TRIES.get(i) {
                if let Some(sig) = try_signal(app, json) {
                    if let Err(e) = signals::handle_test(app, sig) {
                        crate::alog!("afterglow: {e}");
                    }
                }
            }
            return;
        }
        // Keep awake ▸ <one>
        if let Some(choice) = id.strip_prefix("awake:") {
            if let Err(e) = crate::awake::choose(app, choice) {
                crate::alog!("afterglow: {e}");
            }
            return;
        }
        match id {
            // check items flip their own tick when clicked; we read it back
            "pause" => {
                app.state::<Host>().user_paused.store(pause.is_checked().unwrap_or(false), Ordering::Relaxed);
                host::apply_pause(app);
            }
            "pause-covered" | "pause-fullscreen" | "pause-battery" => {
                let host = app.state::<Host>();
                let snapshot = {
                    let mut s = host.settings.lock().unwrap();
                    s.pause_covered = covered.is_checked().unwrap_or(true);
                    s.pause_fullscreen = fullscreen.is_checked().unwrap_or(true);
                    s.pause_on_battery = battery.is_checked().unwrap_or(true);
                    s.clone()
                };
                settings::save(app, &snapshot);
                host::apply_pause(app);
            }
            "rotate" => {
                let r = app.state::<Host>().settings.lock().unwrap().rotate.clone();
                if let Err(e) = crate::extras::set_rotation(app.clone(), rotate.is_checked().unwrap_or(false), r.minutes, r.walls) {
                    crate::alog!("afterglow: {e}");
                }
            }
            crate::updates::MENU_ID => crate::updates::install(app),
            "settings" => show_settings(app),
            // Cmd+Q in Settings (app_menu)
            #[cfg(target_os = "macos")]
            CLOSE_ID => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.close();
                }
            }
            "screensaver" => {
                if let Err(e) = crate::screensaver::start(app, crate::screensaver::By::Hand) {
                    crate::alog!("afterglow: screensaver didn't start: {e}");
                }
            }
            "quit" => {
                crate::alog!("afterglow: quit from the tray");
                app.exit(0)
            }
            _ => {}
        }
    })
    .build(app)?;
    Ok(())
}

#[cfg(target_os = "macos")]
const ICON: &[u8] = include_bytes!("../icons/tray/mac/tray.png");
#[cfg(not(target_os = "macos"))]
const ICON: &[u8] = include_bytes!("../icons/tray/win/32x32.png");

/// The icon's pixels in another colour. Windows: green letters on a black
/// plate, so how green a pixel is says how much of the colour it gets (the
/// letters are also a little brighter than the plate's edge: the plate stays
/// black). macOS: black letters on nothing, where only the alpha matters.
fn recolour(rgba: &mut [u8], c: [u8; 3], template: bool) {
    for p in rgba.chunks_exact_mut(4) {
        let much = if template { 255 } else { p[1] as u32 };
        for k in 0..3 {
            p[k] = (c[k] as u32 * much / 255) as u8;
        }
    }
}

/// The icon in a waiting app's colour; None: as it normally is
pub fn set_colour(app: &AppHandle, colour: Option<[u8; 3]>) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = a.tray_by_id(TRAY_ID) else { return };
        let mac = cfg!(target_os = "macos");
        let Ok(icon) = Image::from_bytes(ICON) else { return };
        let icon = match colour {
            None => icon,
            Some(c) => {
                let mut rgba = icon.rgba().to_vec();
                recolour(&mut rgba, c, mac);
                Image::new_owned(rgba, icon.width(), icon.height())
            }
        };
        // macOS: a template image takes the menu bar's colour, so it's one
        // only while nothing waits (set together, or it blinks)
        #[cfg(target_os = "macos")]
        let _ = tray.set_icon_with_as_template(Some(icon), colour.is_none());
        #[cfg(not(target_os = "macos"))]
        let _ = tray.set_icon(Some(icon));
    });
}

/// The favourite wallpapers as lines of the menu (just their names), the showing one ticked. The
/// lines are only made again when the list itself changed.
fn show_favourites(app: &AppHandle, f: &mut Favourites, s: &Settings) -> tauri::Result<()> {
    let want: Vec<(&str, &str)> = s.favourites.iter().filter_map(|id| WALLPAPERS.iter().find(|(w, _)| w == id).copied()).collect();
    if !want.iter().map(|(id, _)| *id).eq(f.lines.iter().map(|(id, _)| id.as_str())) {
        for (_, line) in f.lines.drain(..) {
            f.menu.remove(&line)?;
        }
        if let Some(separator) = f.separator.take() {
            f.menu.remove(&separator)?;
        }
        // where Wallpaper ▸ is now (an update's line may sit above it)
        let at = f.menu.items()?.iter().position(|item| item.id() == f.before.id()).unwrap_or(0);
        for (i, (id, name)) in want.iter().enumerate() {
            let line = CheckMenuItem::with_id(app, format!("fav:{id}"), *name, true, false, None::<&str>)?;
            f.menu.insert(&line, at + i)?;
            f.lines.push((id.to_string(), line));
        }
        if !want.is_empty() {
            let separator = PredefinedMenuItem::separator(app)?;
            f.menu.insert(&separator, at + want.len())?;
            f.separator = Some(separator);
        }
    }
    for (id, line) in &f.lines {
        line.set_checked(*id == s.wallpaper)?;
    }
    Ok(())
}

/// Bring the menu and the tooltip in step with what's set. Always on the main
/// thread: menu changes from another thread wait for it, so two threads here
/// at once could wait for each other.
pub fn sync(app: &AppHandle) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || sync_here(&a));
}

fn sync_here(app: &AppHandle) {
    let s = app.state::<Host>().settings.lock().unwrap().clone();
    if let Some(items) = app.try_state::<TrayItems>() {
        for (id, item) in items.walls.lock().unwrap().iter() {
            let _ = item.set_checked(*id == s.wallpaper);
        }
        if let Some(item) = items.rotate.lock().unwrap().as_ref() {
            let _ = item.set_checked(s.rotate.on);
        }
        if let Some(f) = items.favourites.lock().unwrap().as_mut() {
            if let Err(e) = show_favourites(app, f, &s) {
                crate::alog!("afterglow: the tray's favourites: {e}");
            }
        }
        let choice = app.state::<crate::awake::Keeper>().choice();
        for (id, item) in items.awake.lock().unwrap().iter() {
            let _ = item.set_checked(*id == choice);
        }
        for (id, item) in items.pause.lock().unwrap().iter() {
            let on = match *id {
                "pause-covered" => s.pause_covered,
                "pause-fullscreen" => s.pause_fullscreen,
                "pause-battery" => s.pause_on_battery,
                _ => app.state::<Host>().user_paused.load(Ordering::Relaxed),
            };
            let _ = item.set_checked(on);
        }
        if let Some((_, off)) = items.awake.lock().unwrap().first() {
            let _ = off.set_text(if s.awake.apps.is_empty() { "Off" } else { "Only for chosen apps" });
        }
        if let Some(l) = items.awake_line.lock().unwrap().as_mut() {
            let text = app.state::<crate::awake::Keeper>().line();
            if let Some(text) = &text {
                // in a menu, & underlines the next letter; && is a plain one
                let _ = l.line.set_text(text.replace('&', "&&"));
            }
            if text.is_some() && !l.shown {
                let _ = l.menu.insert_items(&[&l.line, &l.separator], 0);
            } else if text.is_none() && l.shown {
                let _ = l.menu.remove(&l.line);
                let _ = l.menu.remove(&l.separator);
            }
            l.shown = text.is_some();
        }
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let text = match crate::edge::waiting_line(app) {
            _ if crate::hover::quiet(app) => format!("{}\nquiet: wallpaper only", tooltip(&s)),
            Some(line) => format!("{}\n{line}", tooltip(&s)),
            None => tooltip(&s),
        };
        let _ = tray.set_tooltip(Some(text));
    }
}

/// Settings → performance and apps: the pause rules (also in the tray), quiet
#[tauri::command]
pub fn set_pausing(app: AppHandle, covered: bool, fullscreen: bool, battery: bool, quiet_dnd: bool) {
    let host = app.state::<Host>();
    let snapshot = {
        let mut s = host.settings.lock().unwrap();
        s.pause_covered = covered;
        s.pause_fullscreen = fullscreen;
        s.pause_on_battery = battery;
        s.quiet_dnd = quiet_dnd;
        s.clone()
    };
    settings::save(&app, &snapshot);
    host::apply_pause(&app);
    sync(&app);
}

/// Settings → general: start at login (read and set)
#[tauri::command]
pub fn autostart_state(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, on: bool) -> Result<bool, String> {
    if !owns_autostart(&app) {
        return Err("Start at login is set from the installed app, not from a development build or a test copy".into());
    }
    let result = if on { app.autolaunch().enable() } else { app.autolaunch().disable() };
    result.map_err(|e| e.to_string())?;
    Ok(app.autolaunch().is_enabled().unwrap_or(on))
}

/// The start-at-login entry is the app's name and the path of the copy that
/// turned it on, and "is it on" only asks whether the name is there. So a
/// development build or a test copy (same name) that turned it on left login
/// starting target\debug\afterglow.exe while the installed app said "on".
/// Only the installed app writes it.
fn owns_autostart(app: &AppHandle) -> bool {
    !cfg!(debug_assertions) && app.config().identifier == "com.wajenaqv.afterglow"
}

/// At start: if start at login is on, point it at this copy, so it follows
/// the installed app (an update, a reinstall somewhere else, an entry left by
/// a development build)
pub fn repoint_autostart(app: &AppHandle) {
    if owns_autostart(app) && app.autolaunch().is_enabled().unwrap_or(false) {
        if let Err(e) = app.autolaunch().enable() {
            crate::alog!("afterglow: start at login not pointed at this copy: {e}");
        }
    }
}

#[cfg(target_os = "macos")]
const CLOSE_ID: &str = "close-settings";

/// macOS: the menu whose shortcuts Settings answers to (it is never seen:
/// AfterGlow has no Dock icon). Tauri's own, but Cmd+Q closes Settings: in it
/// was Quit, and the wallpaper went too when someone only meant the window.
/// AfterGlow itself quits from its menu bar icon.
#[cfg(target_os = "macos")]
pub fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    if let Some(tauri::menu::MenuItemKind::Submenu(first)) = menu.items()?.first() {
        // (Quit is its last item)
        if let Some(last) = first.items()?.len().checked_sub(1) {
            first.remove_at(last)?;
        }
        first.append(&MenuItem::with_id(app, CLOSE_ID, "Close Settings", true, Some("Cmd+Q"))?)?;
    }
    Ok(menu)
}

/// Opens the Settings window. It only exists while open: created here and
/// destroyed when closed, so it costs no memory the rest of the time
/// (a hidden webview still holds ~100 MB).
pub fn show_settings(app: &AppHandle) {
    show_settings_on(app, "");
}

/// The app has finished starting (set at the end of setup in lib.rs)
pub static READY: AtomicBool = AtomicBool::new(false);
/// A window with a webview is being made right now. WebView2 handles other
/// window messages while it makes one, so a request that arrives as a message
/// (a second launch of the app) can land in the middle of it; making a second
/// webview there froze the app for good (2026-12-05: a double-click on the
/// app's icon, two launches in one second).
pub static BUILDING: AtomicBool = AtomicBool::new(false);

/// Open Settings as soon as it is safe: once the app has started and no
/// window is being made. For requests that can arrive at any moment.
pub fn show_settings_soon(app: &AppHandle, page: &str) {
    let (app, page) = (app.clone(), page.to_string());
    std::thread::spawn(move || {
        // at most 30 s: a start that takes longer has other problems
        for _ in 0..150 {
            if READY.load(Ordering::SeqCst) && !BUILDING.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let a = app.clone();
        let _ = app.run_on_main_thread(move || show_settings_on(&a, &page));
    });
}

/// Open Settings on a page ("" = where it would open anyway). The first start
/// after installing opens it on "welcome", the first-run setup.
pub fn show_settings_on(app: &AppHandle, page: &str) {
    // hidden with Cmd+H, its windows stay hidden until the app is shown again
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    // in the middle of making another window: afterwards
    if BUILDING.swap(true, Ordering::SeqCst) {
        show_settings_soon(app, page);
        return;
    }
    let (theme, place) = {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        (s.theme.clone(), s.window)
    };
    // where it was last left, when that screen is still there (winstate.rs);
    // else its usual size, where the system puts it
    let restore = crate::winstate::fits(&place, &crate::winstate::screens(app));
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("AfterGlow")
        .inner_size(1040.0, 760.0)
        // (hidden until it has been put in its place)
        .visible(!restore)
        .min_inner_size(640.0, 480.0)
        // one of settings.rs THEMES, so it needs no escaping; read by index.html
        .initialization_script(format!("window.__AFTERGLOW_THEME__ = \"{theme}\"; window.__AFTERGLOW_PAGE__ = \"{}\";", if page.chars().all(|c| c.is_ascii_lowercase()) { page } else { "" }))
        .background_color(settings_background(&theme))
        .build();
    BUILDING.store(false, Ordering::SeqCst);
    match built {
        Ok(window) => {
            // Windows: the taskbar button needs the big icon too
            #[cfg(windows)]
            crate::platform::set_taskbar_icon(&window);
            if restore {
                crate::winstate::restore(&window, &place);
            }
            // remembered as it's moved and resized, written down when it closes
            let app = app.clone();
            window.on_window_event(move |event| match event {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => crate::winstate::note(&app),
                tauri::WindowEvent::CloseRequested { .. } => crate::winstate::save(&app),
                tauri::WindowEvent::Destroyed => {
                    crate::winstate::save(&app);
                    // (closed while a shortcut's keys were being recorded)
                    crate::shortcuts::listen(&app, false);
                }
                _ => {}
            });
        }
        Err(e) => crate::alog!("afterglow: could not open settings: {e}"),
    }
}

/// A Settings window left minimised is closed after this long. Minimised, it
/// still held its page and previews (measured on the owner's PC: 123 MB for
/// the page, and about 150 MB of the graphics process) for as long as it sat
/// in the taskbar: overnight, once. Opening it again makes a fresh one.
const MINIMISED_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// Called every second (host.rs pause_loop): close Settings once it has been
/// minimised for MINIMISED_FOR. Not during the first-run setup, which would
/// lose its place.
pub fn close_idle_settings(app: &AppHandle) {
    // since when it has been minimised (None: it isn't, or there's no window)
    static SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let minimised = app.get_webview_window("main").is_some_and(|w| w.is_minimized().unwrap_or(false));
    let mut since = SINCE.lock().unwrap();
    if !minimised || !app.state::<Host>().settings.lock().unwrap().setup_done {
        *since = None;
        return;
    }
    if since.get_or_insert_with(std::time::Instant::now).elapsed() < MINIMISED_FOR {
        return;
    }
    *since = None;
    crate::alog!("afterglow: settings closed: minimised for {} s", MINIMISED_FOR.as_secs());
    let a = app.clone();
    // windows belong to the main thread
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = a.get_webview_window("main") {
            let _ = window.destroy();
        }
    });
}

/// The Settings window's background before its page has drawn, per theme
pub fn settings_background(theme: &str) -> Color {
    if theme == "light" {
        Color(255, 255, 255, 255)
    } else {
        Color(0, 0, 0, 255)
    }
}
