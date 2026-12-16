// Settings' wallpaper pictures drawn natively (WS5-3; DEC-3: stills that
// animate on hover, frames copied into the page).
//
//   card_still       one still of a wallpaper with its options, as PNG bytes
//   card_live        start drawing one wallpaper at card size (the card under
//                    the cursor); one at a time, a new one replaces it
//   card_frame       its next frame, as RGBA bytes (the page puts them on a canvas)
//   card_live_stop   stop it (any of the live pictures below too)
//   wall_live        a wallpaper's own page (wallpage.js): one wallpaper big,
//                    with the cursor (hover) and "try it"'s reactions
//   wall_react       one of those reactions (the walls' JSON)
//   wall_frame       its next frame, the cursor passed in; a waiting app the
//                    cursor rested on comes back after the pixels
//   corners_*        the corners page: the wallpaper with the walls' corners
//   saver_*          the screensaver page: the wallpaper with the screensaver's
//                    own clock, waiting list, lights and brightness on it
//
// They draw on the walls' graphics device, or on the CPU when the walls
// don't have one: never on a device of their own, which costs ~300 MB
// (afterglow_native::offscreen::Offscreen::on_walls, WS5-1's numbers).
// A wallpaper that can't be drawn now is an error saying why.

use crate::screensaver::Prefs as Saver;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use tauri::ipc::Response;

/// What the preview thread is asked. A wallpaper's painter stays on the
/// thread that made it (painters aren't Send), so the live picture lives
/// there: one at a time, a card's or the corners page's.
enum Job {
    Live { id: String, query: String, w: u32, h: u32, dpr: f32, reply: Sender<Result<Option<usize>, String>> },
    Frame(Sender<Result<Vec<u8>, String>>),
    Stop,
    /// the corners page: the wallpaper with the walls' corners on it
    Corners { id: String, query: String, w: u32, h: u32, reply: Sender<Result<Option<usize>, String>> },
    /// one of the walls' events for its corners ("clock", "hover", ...)
    CornersEvent(String, serde_json::Value),
    /// what the corners know (hover_state, or the page's sample), and what
    /// trying an action says (`try_labels`: action -> text)
    CornersState(serde_json::Value),
    /// arranging: every corner at once, and the wallpaper held still
    CornersArrange(bool),
    /// the next frame, the cursor in CSS px of the 1920 x 1080 screen, Ctrl held
    CornersFrame { cursor: Option<(f32, f32)>, ctrl: bool, reply: Sender<Result<Vec<u8>, String>> },
    /// the screensaver page: the screensaver as it would be on one screen
    Saver { shot: Shot, reply: Sender<Result<Option<usize>, String>> },
    /// other choices, or other apps waiting: the same wallpaper carries on
    SaverIs(Box<Saver>, serde_json::Value),
    SaverFrame(Sender<Result<Vec<u8>, String>>),
    SaverPlaces(Sender<[Option<[f32; 4]>; 2]>),
    /// a wallpaper's own page: one wallpaper, laid out as a screen `w / dpr`
    /// CSS px wide, that hears the cursor and reactions
    Wall { id: String, query: String, w: u32, h: u32, dpr: f32, reply: Sender<Result<Option<usize>, String>> },
    /// a reaction for it (the walls' JSON: pulse, lanterns, count, flash)
    WallReact(serde_json::Value),
    /// its next frame, the cursor in CSS px of its screen
    WallFrame { cursor: Option<(f32, f32)>, reply: Sender<Result<Vec<u8>, String>> },
}

/// A picture of the screensaver: wallpaper `id` with its options at `w` x `h`
/// px, for a screen of `screen` CSS px, what's chosen for it, and what's
/// waiting (`list` as in hover::HoverState)
#[derive(serde::Deserialize, Clone)]
pub struct Shot {
    id: String,
    query: String,
    w: u32,
    h: u32,
    screen: (f32, f32),
    prefs: Saver,
    list: serde_json::Value,
}

impl Shot {
    fn tidy(mut self) -> Shot {
        (self.w, self.h) = (self.w.clamp(16, 1920), self.h.clamp(9, 1920));
        self.screen = (self.screen.0.clamp(320.0, 8000.0), self.screen.1.clamp(200.0, 8000.0));
        self.prefs.tidy();
        self
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use super::{Job, Saver, Shot};
    use afterglow_native::apps::{Reaction, Rest};
    use afterglow_native::offscreen::{self, Corners, Offscreen, Preview};
    use afterglow_native::scenes::Opts;
    use serde_json::Value;
    use std::sync::mpsc::{Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    fn opts(query: &str) -> Opts {
        query.split('&').filter_map(|part| part.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    pub fn still(id: &str, query: &str, w: u32, h: u32, dpr: f32, at: f64) -> Result<Vec<u8>, String> {
        let shot = Offscreen::on_walls().still(id, &opts(query), w, h, dpr, at)?;
        offscreen::png(shot.w, shot.h, &shot.rgba)
    }

    /// The screensaver's picture: what it has been told (each event is sent
    /// again only when it changed: the clock would fade in anew each time)
    #[derive(Default)]
    struct Told(std::collections::HashMap<&'static str, Value>);

    impl Told {
        fn all(&mut self, c: &mut Corners, p: &Saver, list: &Value) {
            let mut new = |what: &'static str, v: &Value| self.0.insert(what, v.clone()).as_ref() != Some(v);
            for (name, v) in crate::screensaver::events(p) {
                if new(name, &v) {
                    c.event(name, &v);
                }
            }
            let state = serde_json::json!({ "list": list });
            if new("state", &state) {
                c.set_state(state);
            }
            let apps = list.as_array().filter(|_| p.lanterns()).into_iter().flatten();
            let lit: Vec<(String, [u8; 3])> = apps.filter_map(|a| Some((a["name"].as_str()?.to_string(), crate::apps::parse_colour(a["colour"].as_str()?)?))).collect();
            if new("lit", &serde_json::json!(lit)) {
                c.react(Reaction::Count(lit.len() as u32));
                c.react(Reaction::Lanterns(lit));
            }
        }
    }

    fn saver(off: &mut Offscreen, s: &Shot) -> Result<(Corners, Told), String> {
        let mut c = off.corners_on(&s.id, &opts(&s.query), s.w, s.h, s.screen, Box::new(|_| Ok(String::new())))?;
        let mut told = Told::default();
        told.all(&mut c, &s.prefs, &s.list);
        Ok((c, told))
    }

    pub fn saver_still(s: &Shot) -> Result<Vec<u8>, String> {
        offscreen::png(s.w, s.h, &saver_rgba(s)?)
    }

    pub fn saver_rgba(s: &Shot) -> Result<Vec<u8>, String> {
        let mut off = Offscreen::on_walls();
        let (mut c, _) = saver(&mut off, s)?;
        let mut rgba = Vec::new();
        guarded(|| c.settle(&mut off, 40.0, &mut rgba))?;
        Ok(rgba)
    }

    enum Showing {
        Card(Preview),
        /// with the moment the wallpaper is held at while arranging
        Corners(Box<Corners>, Option<f64>),
        Saver(Box<Corners>, Told),
        /// with the cursor resting on a waiting app (rest it to mark it seen)
        Wall(Preview, Rest),
    }

    /// A wallpaper that panics ends the preview, not the app
    fn guarded(f: impl FnOnce()) -> Result<(), String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| "the wallpaper stopped".to_string())
    }

    /// The preview thread: one live picture at a time
    pub fn serve(jobs: Receiver<Job>) {
        let mut live: Option<(Offscreen, Showing, Instant)> = None;
        let mut rgba = Vec::new();
        // what trying a corner's action says, from the page (CornersState's try_labels)
        let labels = Arc::new(Mutex::new(Value::Null));
        let frame_out = |r: Result<(), String>, rgba: &Vec<u8>, live: &mut Option<_>, reply: Sender<Result<Vec<u8>, String>>| {
            if r.is_err() {
                *live = None;
            }
            let _ = reply.send(r.map(|()| rgba.clone()));
        };
        for job in jobs {
            match job {
                Job::Live { id, query, w, h, dpr, reply } => {
                    live = None; // the last one's memory goes first
                    let mut off = Offscreen::on_walls();
                    let made = off.preview(&id, &opts(&query), w, h, dpr);
                    let _ = reply.send(made.map(|p| {
                        let hue = p.hue();
                        live = Some((off, Showing::Card(p), Instant::now()));
                        hue
                    }));
                }
                Job::Corners { id, query, w, h, reply } => {
                    live = None;
                    let mut off = Offscreen::on_walls();
                    let said = labels.clone();
                    let act = Box::new(move |action: &str| Ok(said.lock().ok().and_then(|l| l[action].as_str().map(String::from)).unwrap_or_else(|| format!("{action} (just trying)"))));
                    let made = off.corners(&id, &opts(&query), w, h, act);
                    let _ = reply.send(made.map(|c| {
                        let hue = c.hue();
                        live = Some((off, Showing::Corners(Box::new(c), None), Instant::now()));
                        hue
                    }));
                }
                Job::CornersEvent(name, v) => {
                    if let Some((_, Showing::Corners(c, _), _)) = live.as_mut() {
                        c.event(&name, &v);
                    }
                }
                Job::CornersState(v) => {
                    if let Ok(mut l) = labels.lock() {
                        *l = v["try_labels"].clone();
                    }
                    if let Some((_, Showing::Corners(c, _), _)) = live.as_mut() {
                        c.set_state(v);
                    }
                }
                Job::CornersArrange(on) => {
                    if let Some((_, Showing::Corners(c, held), start)) = live.as_mut() {
                        c.overlay.show_all(on);
                        *held = on.then(|| 20.0 + start.elapsed().as_secs_f64());
                    }
                }
                Job::Frame(reply) => match live.as_mut() {
                    Some((off, Showing::Card(preview), start)) => {
                        // the wallpaper's time runs from 20 s, as on the walls
                        let t = 20.0 + start.elapsed().as_secs_f64();
                        let r = guarded(|| preview.frame(off, t, &mut rgba));
                        frame_out(r, &rgba, &mut live, reply);
                    }
                    _ => drop(reply.send(Err("no card is live".into()))),
                },
                Job::CornersFrame { cursor, ctrl, reply } => match live.as_mut() {
                    Some((off, Showing::Corners(c, held), start)) => {
                        let t = held.unwrap_or_else(|| 20.0 + start.elapsed().as_secs_f64());
                        let r = guarded(|| c.frame(off, t, cursor, ctrl, &mut rgba));
                        frame_out(r, &rgba, &mut live, reply);
                    }
                    _ => drop(reply.send(Err("the corners page isn't live".into()))),
                },
                Job::Saver { shot, reply } => {
                    live = None;
                    let mut off = Offscreen::on_walls();
                    let made = saver(&mut off, &shot);
                    let _ = reply.send(made.map(|(c, told)| {
                        let hue = c.hue();
                        live = Some((off, Showing::Saver(Box::new(c), told), Instant::now()));
                        hue
                    }));
                }
                Job::SaverIs(p, list) => {
                    if let Some((_, Showing::Saver(c, told), _)) = live.as_mut() {
                        told.all(c, &p, &list);
                    }
                }
                Job::SaverFrame(reply) => match live.as_mut() {
                    Some((off, Showing::Saver(c, _), start)) => {
                        let t = 20.0 + start.elapsed().as_secs_f64();
                        let r = guarded(|| c.frame(off, t, None, false, &mut rgba));
                        frame_out(r, &rgba, &mut live, reply);
                    }
                    _ => drop(reply.send(Err("the screensaver page isn't live".into()))),
                },
                Job::SaverPlaces(reply) => {
                    let at = if let Some((_, Showing::Saver(c, _), _)) = live.as_ref() { c.places() } else { [None, None] };
                    let _ = reply.send(at);
                }
                Job::Wall { id, query, w, h, dpr, reply } => {
                    live = None;
                    let mut off = Offscreen::on_walls();
                    let made = off.preview(&id, &opts(&query), w, h, dpr);
                    let _ = reply.send(made.map(|p| {
                        let hue = p.hue();
                        live = Some((off, Showing::Wall(p, Rest::default()), Instant::now()));
                        hue
                    }));
                }
                Job::WallReact(v) => {
                    if let (Some((_, Showing::Wall(p, _), start)), Some(r)) = (live.as_mut(), crate::nativewall::parse_reaction(&v)) {
                        // the reactions run on real seconds since it started (Look::now)
                        p.apps.on(r, start.elapsed().as_secs_f64());
                    }
                }
                Job::WallFrame { cursor, reply } => match live.as_mut() {
                    Some((off, Showing::Wall(p, rest), start)) => {
                        let now = start.elapsed().as_secs_f64();
                        p.apps.tidy(now);
                        p.cursor = cursor;
                        let r = guarded(|| p.frame(off, 20.0 + now, &mut rgba));
                        // a waiting app the cursor has rested on: its name after the pixels
                        let seen = rest.step(p.over.clone(), now);
                        if r.is_err() {
                            live = None;
                        }
                        let _ = reply.send(r.map(|()| {
                            let mut out = rgba.clone();
                            out.extend_from_slice(seen.unwrap_or_default().as_bytes());
                            out
                        }));
                    }
                    _ => drop(reply.send(Err("the wallpaper page isn't live".into()))),
                },
                Job::Stop => live = None,
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::{Job, Shot};
    pub fn saver_still(_s: &Shot) -> Result<Vec<u8>, String> {
        Err("no wallpapers on this system".into())
    }
    pub fn still(_id: &str, _query: &str, _w: u32, _h: u32, _dpr: f32, _at: f64) -> Result<Vec<u8>, String> {
        Err("no wallpapers on this system".into())
    }
    pub fn serve(jobs: std::sync::mpsc::Receiver<Job>) {
        const NONE: &str = "no wallpapers on this system";
        for job in jobs {
            match job {
                Job::Live { reply, .. } | Job::Corners { reply, .. } | Job::Wall { reply, .. } | Job::Saver { reply, .. } => drop(reply.send(Err(NONE.into()))),
                Job::SaverPlaces(reply) => drop(reply.send([None, None])),
                Job::Frame(reply) | Job::SaverFrame(reply) | Job::CornersFrame { reply, .. } | Job::WallFrame { reply, .. } => drop(reply.send(Err(NONE.into()))),
                Job::Stop | Job::CornersEvent(..) | Job::CornersState(_) | Job::CornersArrange(_) | Job::WallReact(_) | Job::SaverIs(..) => {}
            }
        }
    }
}

/// Hand a job to the preview thread (started the first time)
fn ask(job: Job) {
    static JOBS: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("afterglow previews".into()).spawn(move || imp::serve(rx));
        Mutex::new(tx)
    });
    let _ = jobs.lock().unwrap_or_else(|e| e.into_inner()).send(job);
}

/// Wallpaper `id` with its options (`query`, as settings.rs writes them) at
/// `w` x `h` px, display scale `dpr`, scene time `at`: PNG bytes
#[tauri::command]
pub async fn card_still(id: String, query: String, w: u32, h: u32, dpr: f32, at: f64) -> Result<Response, String> {
    if let Some(why) = crate::nativewall::why_not(&id, &query) {
        return Err(why);
    }
    let started = std::time::Instant::now();
    let name = id.clone();
    let png = tauri::async_runtime::spawn_blocking(move || imp::still(&id, &query, w.clamp(1, 4096), h.clamp(1, 4096), dpr, at)).await.map_err(|e| e.to_string())?;
    let png = png.inspect_err(|e| crate::alog!("afterglow: preview: no still of {name} ({e})"))?;
    if started.elapsed().as_secs() >= 5 {
        crate::alog!("afterglow: preview: {name} took {:.1} s", started.elapsed().as_secs_f32());
    }
    Ok(Response::new(png))
}

/// Start drawing wallpaper `id` at card size; `card_frame` gives its frames.
/// Returns the wallpaper's own hue, if it picks one (the corners page's clock matches it).
#[tauri::command]
pub async fn card_live(id: String, query: String, w: u32, h: u32, dpr: f32) -> Result<Option<usize>, String> {
    if let Some(why) = crate::nativewall::why_not(&id, &query) {
        ask(Job::Stop);
        return Err(why);
    }
    let (reply, answer) = mpsc::channel();
    ask(Job::Live { id, query, w: w.clamp(1, 1920), h: h.clamp(1, 1080), dpr, reply });
    tauri::async_runtime::spawn_blocking(move || answer.recv().unwrap_or_else(|_| Err("the previews stopped".into()))).await.map_err(|e| e.to_string())?
}

/// The live card's next frame: w x h x 4 bytes, red, green, blue, alpha
#[tauri::command]
pub async fn card_frame() -> Result<Response, String> {
    let (reply, answer) = mpsc::channel();
    ask(Job::Frame(reply));
    let rgba = tauri::async_runtime::spawn_blocking(move || answer.recv().unwrap_or_else(|_| Err("the previews stopped".into()))).await.map_err(|e| e.to_string())??;
    Ok(Response::new(rgba))
}

#[tauri::command]
pub fn card_live_stop() {
    ask(Job::Stop);
}

/// Wait for the preview thread's answer, off the async runtime
async fn answer<T: Send + 'static>(rx: mpsc::Receiver<Result<T, String>>) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or_else(|_| Err("the previews stopped".into()))).await.map_err(|e| e.to_string())?
}

/// Settings' corners page (WS5-4): start drawing wallpaper `id` with the
/// walls' own corners on it, `w` x `h` px for a 1920 x 1080 screen. Tell the
/// corners what to show with corners_event / corners_state, then take frames
/// with corners_frame. Returns the wallpaper's own hue, if it picks one.
#[tauri::command]
pub async fn corners_live(id: String, query: String, w: u32, h: u32) -> Result<Option<usize>, String> {
    if let Some(why) = crate::nativewall::why_not(&id, &query) {
        ask(Job::Stop);
        return Err(why);
    }
    let (reply, rx) = mpsc::channel();
    ask(Job::Corners { id, query, w: w.clamp(16, 1920), h: h.clamp(9, 1080), reply });
    answer(rx).await
}

/// One of the walls' events for the corners page's corners: "clock",
/// "hover", "nowplaying-prefs", "nowplaying" (the same JSON as the walls get)
#[tauri::command]
pub fn corners_event(name: String, value: serde_json::Value) {
    ask(Job::CornersEvent(name, value));
}

/// What the corners know (hover_state, or the page's sample), with
/// `try_labels`: what trying each action says
#[tauri::command]
pub fn corners_state(value: serde_json::Value) {
    ask(Job::CornersState(value));
}

/// Arranging: every corner shown at once, still, and the wallpaper held
#[tauri::command]
pub fn corners_arrange(on: bool) {
    ask(Job::CornersArrange(on));
}

/// The corners page's next frame (RGBA). `cursor`: [x, y] in CSS px of the
/// 1920 x 1080 screen, or null; `ctrl`: Ctrl held
#[tauri::command]
pub async fn corners_frame(cursor: Option<(f32, f32)>, ctrl: bool) -> Result<Response, String> {
    let (reply, rx) = mpsc::channel();
    ask(Job::CornersFrame { cursor, ctrl, reply });
    Ok(Response::new(answer(rx).await?))
}

/// Settings → screensaver (screensaverpage.js): a still of the screensaver, PNG
#[tauri::command]
pub async fn saver_still(shot: Shot) -> Result<Response, String> {
    if let Some(why) = crate::nativewall::why_not(&shot.id, &shot.query) {
        return Err(why);
    }
    let shot = shot.tidy();
    let png = tauri::async_runtime::spawn_blocking(move || imp::saver_still(&shot)).await.map_err(|e| e.to_string())?;
    Ok(Response::new(png.inspect_err(|e| crate::alog!("afterglow: preview: no still of the screensaver ({e})"))?))
}

/// The same, live: take its frames with saver_frame, change what's chosen
/// with saver_is; card_live_stop stops it. Returns the wallpaper's own hue.
#[tauri::command]
pub async fn saver_live(shot: Shot) -> Result<Option<usize>, String> {
    if let Some(why) = crate::nativewall::why_not(&shot.id, &shot.query) {
        ask(Job::Stop);
        return Err(why);
    }
    let (reply, rx) = mpsc::channel();
    ask(Job::Saver { shot: shot.tidy(), reply });
    answer(rx).await
}

#[tauri::command]
pub fn saver_is(prefs: Saver, list: serde_json::Value) {
    let mut prefs = prefs;
    prefs.tidy();
    ask(Job::SaverIs(Box::new(prefs), list));
}

/// Its next frame: w x h x 4 bytes (RGBA)
#[tauri::command]
pub async fn saver_frame() -> Result<Response, String> {
    let (reply, rx) = mpsc::channel();
    ask(Job::SaverFrame(reply));
    Ok(Response::new(answer(rx).await?))
}

/// Where its clock and its list are, as shares of the picture: x, y, width, height
#[tauri::command]
pub async fn saver_places() -> Result<[Option<[f32; 4]>; 2], String> {
    let (reply, rx) = mpsc::channel();
    ask(Job::SaverPlaces(reply));
    tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or([None, None])).await.map_err(|e| e.to_string())
}

/// A wallpaper's own page (wallpage.js): start drawing wallpaper `id` at
/// `w` x `h` px, laid out as a screen `w / dpr` CSS px wide. Take its
/// frames with wall_frame, send it reactions with wall_react; card_live_stop
/// stops it. Returns the wallpaper's own hue, if it picks one.
#[tauri::command]
pub async fn wall_live(id: String, query: String, w: u32, h: u32, dpr: f32) -> Result<Option<usize>, String> {
    if let Some(why) = crate::nativewall::why_not(&id, &query) {
        ask(Job::Stop);
        return Err(why);
    }
    let (reply, rx) = mpsc::channel();
    ask(Job::Wall { id, query, w: w.clamp(16, 1920), h: h.clamp(9, 1200), dpr: dpr.clamp(0.25, 4.0), reply });
    answer(rx).await
}

/// A reaction for the wallpaper page's wallpaper, as the walls get them:
/// { type: "pulse", source, colour, afterglow } | "lanterns" | "count" | "flash"
#[tauri::command]
pub fn wall_react(reaction: serde_json::Value) {
    ask(Job::WallReact(reaction));
}

/// The wallpaper page's next frame: w x h x 4 bytes (RGBA), then the name of
/// a waiting app the cursor has rested on long enough to mark it seen (UTF-8;
/// usually nothing). `cursor`: [x, y] in CSS px of its screen, or null.
#[tauri::command]
pub async fn wall_frame(cursor: Option<(f32, f32)>) -> Result<Response, String> {
    let (reply, rx) = mpsc::channel();
    ask(Job::WallFrame { cursor, reply });
    Ok(Response::new(answer(rx).await?))
}

/// One clock style drawn for the clock page's tiles (WS5-5)
#[derive(serde::Serialize)]
pub struct ClockStyle {
    pub id: String,
    /// drawn in bold (all but the plain time)
    pub bold: bool,
    /// rows of [character, dim]
    pub rows: Vec<Vec<(char, bool)>>,
}

/// Every clock style, in Settings' order, showing `text` ("4:43") at `at`
/// (ms since 1970; the moving styles' moment), drawn by the corner clock's
/// own code (native clockstyles.rs). Empty where there is no native code:
/// the page draws them itself then.
#[tauri::command]
pub fn clock_styles(text: String, at: f64) -> Vec<ClockStyle> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use afterglow_native::scenes::clockstyles::{STYLES, bold, clock_grid};
        use afterglow_native::scenes::clocktime::Moment;
        let m = Moment::at_ms(at);
        STYLES.iter().map(|&id| ClockStyle { id: id.into(), bold: bold(id), rows: clock_grid(id, &text, at, &m, true) }).collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (text, at);
        Vec::new()
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    fn shot(id: &str, (w, h): (u32, u32), screen: (f32, f32), prefs: Saver) -> Shot {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let list = serde_json::json!([
            { "name": "WhatsApp", "colour": "#25d366", "count": 2, "kind": "", "at": now - 240_000 },
            { "name": "Gmail", "colour": "#ea4335", "count": 5, "kind": "", "at": now - 3_600_000 },
            { "name": "Claude Code", "colour": "#ffb340", "count": 0, "kind": "needs", "at": now - 60_000 },
        ]);
        Shot { id: id.into(), query: "render=cpu".into(), w, h, screen, prefs, list }.tidy()
    }

    /// Settings' picture of the screensaver: something is drawn, and "dim" and
    /// no clock make it darker. AFTERGLOW_SHOTS=folder keeps a few as PNGs.
    #[test]
    fn the_screensavers_picture_shows_whats_chosen() {
        let light = |s: &Shot| imp::saver_rgba(s).unwrap().chunks(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum::<u64>();
        let with = |p: Saver| light(&shot("satin", (480, 270), (1920.0, 1080.0), p));
        let full = with(Saver::default());
        let bare = with(Saver { clock: "off".into(), waiting: "none".into(), ..Saver::default() });
        let dim = with(Saver { brightness: "dim".into(), ..Saver::default() });
        assert!(full > bare && bare > 0 && dim < full * 6 / 10, "{full} {bare} {dim}");

        if let Ok(dir) = std::env::var("AFTERGLOW_SHOTS") {
            for (name, id, size, screen, p) in [
                ("satin", "satin", (1280, 720), (2560.0, 1440.0), Saver::default()),
                ("tall", "satin", (540, 960), (1080.0, 1920.0), Saver { clock_size: "huge".into(), list_at: "centre".into(), ..Saver::default() }),
                ("words", "undersea", (540, 960), (1080.0, 1920.0), Saver { clock_size: "huge".into(), clock_style: "words".into(), clock_fill: "solid".into(), ..Saver::default() }),
                ("corner", "ink", (1280, 720), (2560.0, 1440.0), Saver { clock_at: "bottom-right".into(), clock_size: "small".into(), list_at: "centre".into(), ..Saver::default() }),
                ("clock", "clock", (1280, 720), (2560.0, 1440.0), Saver { list_at: "bottom-left".into(), ..Saver::default() }),
            ] {
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), imp::saver_still(&shot(id, size, screen, p)).unwrap()).unwrap();
            }
        }
    }
}
