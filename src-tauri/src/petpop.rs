// DeskPet above the windows: the pet as a kind of edge light. While
// windows hide its corner of the desktop, the pet steps out of the
// wallpaper above them when a job has news (jobs.rs `news`):
//   - a question nobody answered: 45 s after it was asked, for 10 s, then
//     every 90 s, three times at most;
//   - a job that failed: once, and it stays longer (30 s);
//   - a job that finished: once, a quick celebration (5 s), and it leaves.
// It stands in its own corner of the monitor the cursor is on. A click on
// it brings that job's window forward (jobs::open).
//
// Only when the pet is how jobs tell you (Settings → jobs: desk pet, or
// both; jobs::tells), and never over the lock screen, a screensaver or a
// fullscreen app (as the edge: edge::off_in_full_screen), while AfterGlow is
// paused by hand or quiet, in Do Not Disturb (with its switch on), while
// OLED care rests the screen, or while nobody is at the computer: news
// from meanwhile steps out once you're back. Where the desktop shows in
// its corner the pet on the wallpaper is in plain view, so it stays there.
//
// The window is native/src/petpop.rs, on Windows and macOS.

#[cfg(any(windows, target_os = "macos"))]
use std::sync::Mutex;
#[cfg(any(windows, target_os = "macos"))]
use std::time::{Duration, Instant};

use tauri::AppHandle;
#[cfg(any(windows, target_os = "macos"))]
use tauri::Manager;

#[cfg(any(windows, target_os = "macos"))]
use crate::host::Host;
#[cfg(any(windows, target_os = "macos"))]
use crate::jobs::Stepping;

/// "try it" shows a sample for this long (seconds)
#[cfg(any(windows, target_os = "macos"))]
const TRY_STAYS: f32 = 6.0;
/// Where the pet stands, in from its corner of the work area (CSS px): the
/// point that says whether the desktop shows there
#[cfg(any(windows, target_os = "macos"))]
const STANDS: (f64, f64) = (120.0, 70.0);

/// Can it step out on this system?
pub const CAN: bool = cfg!(any(windows, target_os = "macos"));

#[derive(Default)]
pub struct Pops {
    #[cfg(any(windows, target_os = "macos"))]
    window: Mutex<Option<afterglow_native::petpop::PetPop>>,
    /// The jobs the pet is out for, and until when
    #[cfg(any(windows, target_os = "macos"))]
    out: Mutex<Option<(Vec<String>, Instant)>>,
}

/// May the pet step out now?
#[cfg(any(windows, target_os = "macos"))]
fn allowed(app: &AppHandle) -> bool {
    let host = app.state::<Host>();
    let quiet_dnd = host.settings.lock().unwrap().quiet_dnd;
    crate::jobs::tells(app).pet
        // never over the lock screen or a screensaver: on Windows 11 the lock
        // screen is an app on the ordinary desktop, and the pet, always on top,
        // stood over it and took the clicks and keys meant for it
        && !crate::platform::session_locked()
        && !crate::platform::system_saver_running()
        && !off_in_full_screen(app)
        && !host.user_paused.load(std::sync::atomic::Ordering::Relaxed)
        && !crate::host::resting_now(app)
        && !(quiet_dnd && crate::platform::do_not_disturb())
        && !crate::hover::quiet(app)
        && crate::platform::idle_seconds() < crate::signals::away_secs()
}

/// The monitor the cursor is on (the first, when it's on none)
#[cfg(any(windows, target_os = "macos"))]
fn monitor_now(app: &AppHandle) -> Option<tauri::Monitor> {
    let monitors = app.available_monitors().unwrap_or_default();
    let cursor = crate::host::cursor_now(app);
    let under = |m: &&tauri::Monitor| cursor.is_some_and(|c| crate::host::cursor_in(c, m.position().x, m.position().y, m.size().width, m.size().height, m.scale_factor()).is_some());
    monitors.iter().find(under).or(monitors.first()).cloned()
}

/// Is something in full screen where it would stand that keeps it in? The
/// edge's rule, for the monitor the cursor is on.
#[cfg(any(windows, target_os = "macos"))]
fn off_in_full_screen(app: &AppHandle) -> bool {
    monitor_now(app).is_none_or(|m| crate::edge::off_in_full_screen(app, &m))
}

/// Where it would stand: the work area (no taskbar) of the monitor the
/// cursor is on, its scale, and whether windows hide the desktop where the
/// pet stands in `corner`
#[cfg(any(windows, target_os = "macos"))]
fn stage(app: &AppHandle, corner: &str) -> Option<(afterglow_native::petpop::Rect, bool)> {
    let monitor = monitor_now(app)?;
    // (as the edge's strips: by the menu bar and Dock on screen now)
    let (ax, ay, aw, ah) = crate::edge::work_area_of(&monitor);
    let scale = monitor.scale_factor();
    let (x0, y0, w, h) = (ax as f64, ay as f64, aw as f64, ah as f64);
    let x = if corner.ends_with("-right") { x0 + w - STANDS.0 * scale } else { x0 + STANDS.0 * scale };
    let y = if corner.starts_with("bottom") { y0 + h - STANDS.1 * scale } else { y0 + STANDS.1 * scale };
    // (desktop_at counts in the cursor's units: points on a Mac)
    let unit = if cfg!(target_os = "macos") { scale } else { 1.0 };
    let hidden = !crate::platform::desktop_at(x / unit, y / unit);
    Some((afterglow_native::petpop::Rect { x: ax, y: ay, w: aw, h: ah, scale: scale as f32 }, hidden))
}

/// A Mac's window is on every Space. Swiped to an app's full screen, where
/// there is no Dock to stand on and the pet may not be out, it goes at once:
/// as the Space changes, and once more when the swipe is over.
#[cfg(target_os = "macos")]
pub fn start(app: &AppHandle) {
    let app = app.clone();
    crate::platform::on_space_change(move || {
        if app.state::<Pops>().out.lock().unwrap().is_none() {
            return;
        }
        let app = app.clone();
        std::thread::spawn(move || {
            for wait in [0, 350] {
                std::thread::sleep(Duration::from_millis(wait));
                let pops = app.state::<Pops>();
                if off_in_full_screen(&app) && pops.out.lock().unwrap().take().is_some() {
                    if let Some(w) = pops.window.lock().unwrap().as_ref() {
                        w.vanish();
                    }
                }
            }
        });
    });
}

/// The pet goes back in now, if it's out (the "mark all as seen" shortcut)
#[cfg(not(any(windows, target_os = "macos")))]
pub fn go_in(_app: &AppHandle) {}

#[cfg(any(windows, target_os = "macos"))]
pub fn go_in(app: &AppHandle) {
    let was_out = app.state::<Pops>().out.lock().unwrap().take().is_some();
    if was_out {
        hide(app);
    }
}

/// Each second (from jobs.rs): the pet goes back in once its news is seen,
/// and steps out when there is some
#[cfg(not(any(windows, target_os = "macos")))]
pub fn tick(_app: &AppHandle) {}

#[cfg(any(windows, target_os = "macos"))]
pub fn tick(app: &AppHandle) {
    let pops = app.state::<Pops>();
    // nothing out and no job to tell of: nothing to look at (most seconds)
    if pops.out.lock().unwrap().is_none() && !crate::jobs::any(app) {
        return;
    }
    // (decided with `out` locked, acted on after: `show` takes the window first, then `out`)
    let seen = {
        let mut out = pops.out.lock().unwrap();
        match out.as_ref() {
            Some((ids, until)) => {
                let early = Instant::now() < *until;
                // a sample ("try it") runs its time; for real news the pet
                // goes back in at once when it may no longer be out (a game
                // started, quiet, paused)
                let stays = ids.is_empty() || (crate::jobs::still_news(app, ids) && allowed(app));
                if early && stays {
                    return;
                }
                *out = None;
                early
            }
            None => false,
        }
    };
    if seen {
        hide(app);
    }
    if !allowed(app) {
        return;
    }
    let corner = app.state::<Host>().settings.lock().unwrap().deskpet.corner.clone();
    // (asked before the news is taken: news nobody could see stays news)
    if !stage(app, &corner).is_some_and(|(_, hidden)| hidden) {
        return;
    }
    if let Some(news) = crate::jobs::pet_news(app) {
        let what = news.jobs.first().map_or("", |j| j.2.as_str());
        crate::alog!("afterglow: the pet steps out: {} job(s), {what}", news.jobs.len());
        show(app, news);
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn show(app: &AppHandle, news: Stepping) {
    use afterglow_native::petpop::{PetPop, Show};
    let (pet, wall, tint) = {
        let host = app.state::<Host>();
        let s = host.settings.lock().unwrap();
        let tint = s.options.get(&s.wallpaper).and_then(|o| o.get("tint")).cloned().unwrap_or_default();
        (s.deskpet.clone(), s.wallpaper.clone(), tint)
    };
    let Some((area, _)) = stage(app, &pet.corner) else { return };
    let colours = afterglow_native::wallcolours::wall_colours(&wall, &tint);
    let pops = app.state::<Pops>();
    let mut window = pops.window.lock().unwrap();
    if window.is_none() {
        let app = app.clone();
        // a click on a pet: its job's window comes forward
        match PetPop::open(std::sync::Arc::new(move |id: String| {
            crate::jobs::open(&app, &id);
        })) {
            Ok(w) => *window = Some(w),
            Err(e) => {
                crate::alog!("afterglow: {e}");
                return;
            }
        }
    }
    // (a sample has no id: nothing to wait on, it just runs its time)
    let ids = news.jobs.iter().map(|j| j.0.clone()).filter(|id| !id.is_empty()).collect();
    *pops.out.lock().unwrap() = Some((ids, Instant::now() + Duration::from_secs_f32(news.secs)));
    if let Some(w) = window.as_ref() {
        w.show(Show { area, corner: pet.corner, pet: pet.pet, jobs: news.jobs, colours, secs: news.secs });
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn hide(app: &AppHandle) {
    if let Some(w) = app.state::<Pops>().window.lock().unwrap().as_ref() {
        w.hide();
    }
}

/// "try it" (Settings → jobs): the pet steps out once, as it would for a
/// question
#[cfg(any(windows, target_os = "macos"))]
#[tauri::command]
pub fn try_petpop(app: AppHandle) -> Result<(), String> {
    // (no job of that id: a click on it opens nothing)
    show(&app, Stepping { jobs: vec![(String::new(), "your agent".into(), "needs".into())], secs: TRY_STAYS });
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
#[tauri::command]
pub fn try_petpop(_app: AppHandle) -> Result<(), String> {
    Err("the pet can't step out on this system".into())
}
