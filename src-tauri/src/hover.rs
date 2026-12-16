// Corners: each corner of the desktop holds one thing (Settings → corners,
// src/cornerspage.js). The clock, the now-playing card and DeskPet keep
// their own settings (settings.clock, settings.now_playing,
// settings.deskpet: on and corner say where they are); everything else is
// here, in `hover.corners`. `layout` puts them together and `set_corner` changes them as one, so two things never
// share a corner.
//
// The hover corners: rest the cursor in a corner and something happens
// (CORNER_ACTIONS; "list" isn't an action: it shows what's waiting, for as
// long as you stay); host.js draws them and their filling label
// (src/wallpapers/hovercorners.js) and calls hover_action. A corner only
// works while you can see the desktop there (not behind app windows).
//
// Also AfterGlow's own quiet: the wallpaper and nothing else. No lanterns, no
// extra jellies, no pulses or flashes, no edge light, no tray colour. It's
// separate from the system's Do Not Disturb, and it isn't saved: quitting
// ends it. Pulses that arrive while quiet are dropped, not held (whatever is
// still waiting lights up again when quiet ends, as lanterns). Counts still
// update underneath.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::host::{self, Host};
use crate::settings::{self, Settings};
use crate::signals;
use crate::extras::CORNERS;

/// What a corner can do ("" = nothing)
pub const CORNER_ACTIONS: &[&str] = &["", "list", "calendar", "quiet", "seen", "pause", "next", "awake", "screensaver"];
/// What a corner can hold: the clock, the now-playing card, or an action
pub const THINGS: &[&str] = &["clock", "playing", "pet", "list", "calendar", "quiet", "seen", "pause", "next", "awake", "screensaver"];
/// The calendar corner's choices: which meetings, what happens before one,
/// and whether titles show
pub const CAL_RANGES: &[&str] = &["today", "two", "next5"];
pub const CAL_WARNS: &[&str] = &["none", "mark", "pulse"];
pub const CAL_TITLES: &[&str] = &["show", "busy"];
/// The waiting list's choices of lines
pub const LIST_LINES: &[u32] = &[5, 8, 12];
/// How long quiet lasts, in minutes (0 = until you end it)
pub const QUIET_MINUTES: &[u32] = &[30, 60, 120, 0];
/// The corners' look: their colour, the dark haze behind them, and how
/// bright the unlit part of a label is
pub const COLOURS: &[&str] = &["wallpaper", "white", "green"];
pub const HAZES: &[&str] = &["none", "soft", "strong", "dark"];
pub const UNLITS: &[&str] = &["faint", "bright"];

/// Saved in settings.json (`hover`)
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Hover {
    /// Corners on at all: off hides the clock, the now-playing card and every
    /// corner action, and keeps the layout for when they're on again
    pub on: bool,
    /// corner -> action; corners left out do nothing
    pub corners: BTreeMap<String, String>,
    /// How long quiet lasts when a corner or Settings starts it
    pub quiet_minutes: u32,
    /// The waiting list: at most this many lines, and jobs listed too
    pub list_lines: u32,
    pub list_jobs: bool,
    /// Actions fire only while Ctrl (Control on macOS) is held, so resting
    /// in a corner by accident does nothing
    pub hold_ctrl: bool,
    /// The calendar corner (calendar.rs): today | two (today and tomorrow) |
    /// next5; before a meeting none | mark (15 min before) | pulse (and a
    /// pulse when it starts); titles show | busy
    pub cal_range: String,
    pub cal_warn: String,
    pub cal_titles: String,
    /// What the corners are drawn in: wallpaper (its palette, made readable)
    /// | white | green (the brand's). `fade`: the wallpaper's colours top to
    /// bottom like the clock, instead of one. `haze`: a soft dark patch
    /// behind the text (the now-playing card's), none | soft | strong | dark.
    /// `unlit`: the not-yet-lit part of a label and the list's counts, faint |
    /// bright.
    pub colour: String,
    pub fade: bool,
    pub haze: String,
    pub unlit: String,
}

impl Default for Hover {
    fn default() -> Self {
        Hover {
            on: true,
            corners: BTreeMap::new(),
            quiet_minutes: 60,
            list_lines: 8,
            list_jobs: true,
            hold_ctrl: false,
            cal_range: "two".into(),
            cal_warn: "mark".into(),
            cal_titles: "show".into(),
            colour: "wallpaper".into(),
            fade: false,
            haze: "soft".into(),
            unlit: "faint".into(),
        }
    }
}

impl Hover {
    /// Unknown corners and actions are dropped
    pub fn tidy(mut self) -> Self {
        self.corners.retain(|c, a| CORNERS.contains(&c.as_str()) && CORNER_ACTIONS.contains(&a.as_str()) && !a.is_empty());
        if !QUIET_MINUTES.contains(&self.quiet_minutes) {
            self.quiet_minutes = Hover::default().quiet_minutes;
        }
        let d = Hover::default();
        if !LIST_LINES.contains(&self.list_lines) {
            self.list_lines = d.list_lines;
        }
        if !CAL_RANGES.contains(&self.cal_range.as_str()) {
            self.cal_range = d.cal_range;
        }
        if !CAL_WARNS.contains(&self.cal_warn.as_str()) {
            self.cal_warn = d.cal_warn;
        }
        if !CAL_TITLES.contains(&self.cal_titles.as_str()) {
            self.cal_titles = d.cal_titles;
        }
        if !COLOURS.contains(&self.colour.as_str()) {
            self.colour = d.colour;
        }
        if !HAZES.contains(&self.haze.as_str()) {
            self.haze = d.haze;
        }
        if !UNLITS.contains(&self.unlit.as_str()) {
            self.unlit = d.unlit;
        }
        self
    }
}

/// Quiet now (Tauri's `manage`). Outer None: not quiet; Some(None): until
/// it's ended; Some(Some(t)): until t.
#[derive(Default)]
pub struct Quiet {
    until: Mutex<Option<Option<Instant>>>,
}

/// Is AfterGlow quiet now?
pub fn quiet(app: &AppHandle) -> bool {
    match *app.state::<Quiet>().until.lock().unwrap() {
        None => false,
        Some(None) => true,
        Some(Some(t)) => Instant::now() < t,
    }
}

/// Minutes left, or None when it lasts until ended (or isn't on)
fn minutes_left(app: &AppHandle) -> Option<u64> {
    match *app.state::<Quiet>().until.lock().unwrap() {
        Some(Some(t)) => Some(t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60)),
        _ => None,
    }
}

/// Start (minutes: 0 = until ended) or end quiet, and tell everything
pub fn set_quiet(app: &AppHandle, on: bool, minutes: u32) {
    let next = on.then(|| (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes as u64 * 60)));
    *app.state::<Quiet>().until.lock().unwrap() = next;
    crate::alog!("afterglow: quiet {}", if on { if minutes > 0 { format!("on for {minutes} min") } else { "on".into() } } else { "off".into() });
    changed(app);
}

/// Lanterns, count and edge follow the new state
fn changed(app: &AppHandle) {
    signals::refresh(app);
    crate::tray::sync(app);
}

/// Each second (host's pause loop): a quiet with an end time ends by itself
pub fn tick(app: &AppHandle) {
    let state = app.state::<Quiet>();
    let ended = {
        let mut until = state.until.lock().unwrap();
        let over = matches!(*until, Some(Some(t)) if Instant::now() >= t);
        if over {
            *until = None;
        }
        over
    };
    if ended {
        crate::alog!("afterglow: quiet ended (time's up)");
        changed(app);
    }
}

// ---- what host.js asks ----

/// One line of the "list" corner: something waiting
#[derive(Serialize)]
pub struct Waiting {
    /// the app's source, or "job:<id>": what the pet says was seen
    pub source: String,
    pub name: String,
    /// "#rrggbb"
    pub colour: String,
    /// how many, when the app says (scripts and jobs don't)
    pub count: Option<u32>,
    /// jobs: needs, done, failed; apps: ""
    pub kind: &'static str,
    /// when the app was last heard from (ms since 1970), 0: not known
    pub at: u64,
}

/// What the corners need to label themselves
#[derive(Serialize)]
pub struct HoverState {
    pub quiet: bool,
    /// minutes left of quiet, null: until ended
    pub quiet_left: Option<u64>,
    /// paused from the tray or Settings (a corner can unpause it)
    pub paused: bool,
    pub awake: bool,
    pub waiting: usize,
    /// "next wallpaper" has somewhere to go (more than one in the rotation's list)
    pub can_next: bool,
    /// Why each monitor of the asking window is paused ("" = it isn't): a
    /// corner is blocked only behind windows or a fullscreen app, not when
    /// the wallpaper is merely paused (battery, by you, resting)
    pub reasons: Vec<String>,
    /// Everything waiting, also while quiet (that's when you'd peek)
    pub list: Vec<Waiting>,
    /// The calendar corner's meetings (titles already "busy" if chosen), and
    /// why there are none ("" when fine)
    pub meetings: Vec<crate::calendar::Meeting>,
    pub calendar_status: String,
    pub prefs: Hover,
    /// Every job, for DeskPet (overlay/pet.rs)
    pub jobs: Vec<crate::jobs::PetJob>,
}

/// The waiting list is cut off after a few lines ("and 3 more"): jobs that
/// wait for you come first, then those that failed, so neither is cut
fn urgency(kind: &str) -> u8 {
    match kind {
        "needs" => 0,
        "failed" => 1,
        _ => 2,
    }
}

fn waiting_list(app: &AppHandle) -> Vec<Waiting> {
    let unread = app.state::<signals::Bus>().unread();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let jobs = crate::jobs::snapshot(app);
    let mut lanterns = signals::all_lanterns(app);
    lanterns.sort_by_key(|l| urgency(l.kind)); // (the rest keep their order)
    lanterns
        .into_iter()
        .map(|l| {
            let job = l.source.starts_with(crate::jobs::PREFIX);
            // a job: since it got to this state (the pet says how long ago)
            let its = l.source.strip_prefix(crate::jobs::PREFIX).and_then(|id| jobs.iter().find(|j| j.id == id));
            let since = its.map_or(0, |j| now.saturating_sub(j.secs * 1000));
            Waiting {
                // (a job's own name: the list and the pet say its state themselves)
                name: its.map_or_else(|| crate::apps::name_of(app, &l.source), |j| j.name.clone()),
                colour: format!("#{:02x}{:02x}{:02x}", l.colour[0], l.colour[1], l.colour[2]),
                count: if job { None } else { unread.get(&l.source).copied().filter(|n| *n > 0) },
                kind: l.kind,
                at: if job { since } else { crate::apps::get(app, &l.source).seen },
                source: l.source,
            }
        })
        .collect()
}

#[tauri::command]
pub fn hover_state(app: AppHandle, window: tauri::WebviewWindow) -> HoverState {
    state_for(&app, window.label())
}

/// What the corners of one wallpaper window need to know (a native wall has
/// no webview to ask with: nativewall.rs calls this with the wall's label)
pub fn state_for(app: &AppHandle, label: &str) -> HoverState {
    let app = app.clone();
    let prefs = app.state::<Host>().settings.lock().unwrap().hover.clone();
    let (meetings, calendar_status) = crate::calendar::meetings_for_corner(&app);
    HoverState {
        can_next: crate::extras::has_next(&app),
        reasons: host::pause_reasons(&app, label),
        quiet: quiet(&app),
        quiet_left: minutes_left(&app),
        paused: app.state::<Host>().user_paused.load(std::sync::atomic::Ordering::Relaxed),
        awake: crate::awake::by_hand(&app),
        waiting: signals::all_lanterns(&app).len(),
        list: waiting_list(&app),
        meetings,
        calendar_status,
        prefs,
        jobs: crate::jobs::snapshot(&app),
    }
}

/// A corner was rested on: do its thing. Returns what to say ("quiet for 1 h").
#[tauri::command]
pub fn hover_action(app: AppHandle, action: String) -> Result<String, String> {
    // DeskPet: the pet was clicked, so its job's window comes forward
    if let Some(id) = action.strip_prefix("job-open:") {
        crate::jobs::open(&app, id);
        return Ok(String::new());
    }
    crate::alog!("afterglow: hover corner: {action}");
    match action.as_str() {
        "quiet" => {
            if quiet(&app) {
                set_quiet(&app, false, 0);
                Ok("quiet off".into())
            } else {
                let minutes = app.state::<Host>().settings.lock().unwrap().hover.quiet_minutes;
                set_quiet(&app, true, minutes);
                Ok(match minutes {
                    0 => "quiet".into(),
                    m if m % 60 == 0 => format!("quiet for {} h", m / 60),
                    m => format!("quiet for {m} min"),
                })
            }
        }
        "seen" => {
            let n = signals::dismiss_all(&app);
            Ok(if n == 0 { "nothing waiting".into() } else { "all seen".into() })
        }
        "pause" => {
            let on = !app.state::<Host>().user_paused.load(std::sync::atomic::Ordering::Relaxed);
            host::set_paused(app.clone(), on);
            Ok(if on { "paused" } else { "playing" }.into())
        }
        "next" => crate::extras::step_wallpaper(&app, true).map(|_| "next wallpaper".into()),
        "awake" => {
            let on = !crate::awake::by_hand(&app);
            crate::awake::choose(&app, if on { "on" } else { "off" })?;
            Ok(if on { "keeping awake" } else { "awake off" }.into())
        }
        "screensaver" => crate::screensaver::start(&app, crate::screensaver::By::Hand).map(|_| "screensaver".into()),
        other => Err(format!("unknown action {other}")),
    }
}

// ---- Settings → corners ----

/// corner -> what it holds, from the clock, the card, DeskPet and the hover corners
pub fn layout(s: &Settings) -> BTreeMap<String, String> {
    let mut m = s.hover.corners.clone();
    if s.deskpet.on {
        // (never over something else: deskpet.rs keep_clear then moves it)
        m.entry(s.deskpet.corner.clone()).or_insert_with(|| "pet".into());
    }
    if s.now_playing.on {
        m.insert(s.now_playing.corner.clone(), "playing".into());
    }
    if s.clock.on {
        m.insert(s.clock.corner.clone(), "clock".into());
    }
    m
}

/// Put `thing` ("" = nothing) in `corner`. A thing that was in another
/// corner moves here, and what was here goes there (a swap).
pub fn place(m: &mut BTreeMap<String, String>, corner: &str, thing: &str) {
    let here = m.get(corner).cloned();
    if !thing.is_empty() {
        let was = m.iter().find(|(c, t)| *t == thing && c.as_str() != corner).map(|(c, _)| c.clone());
        if let Some(was) = was {
            match &here {
                Some(h) => m.insert(was, h.clone()),
                None => m.remove(&was),
            };
        }
        m.insert(corner.to_string(), thing.to_string());
    } else {
        m.remove(corner);
    }
}

/// Write a layout back where each part lives. The clock or card that's in no
/// corner is off, and keeps a corner of its own (set_clock and
/// set_now_playing refuse the other one's corner). So is the pet; where it
/// was last is only where it's looked for first.
fn apply(s: &mut Settings, m: &BTreeMap<String, String>) {
    let at = |thing: &str| m.iter().find(|(_, t)| t.as_str() == thing).map(|(c, _)| c.clone());
    let (clock, card) = (at("clock"), at("playing"));
    s.clock.on = clock.is_some();
    s.now_playing.on = card.is_some();
    if let Some(c) = clock {
        s.clock.corner = c;
    }
    if let Some(c) = card {
        s.now_playing.corner = c;
    }
    let pet = at("pet");
    s.deskpet.on = pet.is_some();
    if let Some(c) = pet {
        s.deskpet.corner = c;
    }
    if s.clock.corner == s.now_playing.corner {
        // one of them is off: it moves to a corner the other doesn't have
        let other = CORNERS.iter().find(|c| **c != s.clock.corner).unwrap().to_string();
        if s.clock.on {
            s.now_playing.corner = other;
        } else {
            s.clock.corner = other;
        }
    }
    s.hover.corners = m.iter().filter(|(_, t)| CORNER_ACTIONS.contains(&t.as_str())).map(|(c, t)| (c.clone(), t.clone())).collect();
}

/// After a change to the corners: if the pet is in none now, jobs that told
/// you through it (Settings → jobs) go back to the edge
/// (the edge is switched on with it, as choosing "edge glow" does: a job
/// must not be left with no way to tell you)
pub fn pet_left(s: &mut Settings) {
    if !s.deskpet.on && matches!(s.jobs.tell.as_str(), "pet" | "both") {
        s.jobs.tell = "edge".into();
        s.edge.on = true;
    }
}

/// Put the pet in a corner that holds nothing (where it was last, if
/// that's free). False when every corner is taken.
pub fn put_pet(s: &mut Settings) -> bool {
    let mut m = layout(s);
    let Some(corner) = crate::deskpet::free_corner(&m, &s.deskpet.corner) else { return false };
    place(&mut m, &corner, "pet");
    apply(s, &m);
    true
}

/// Settings → corners: what one corner holds. Returns the new layout.
#[tauri::command]
pub fn set_corner(app: AppHandle, corner: String, thing: String) -> Result<BTreeMap<String, String>, String> {
    if !CORNERS.contains(&corner.as_str()) || !(thing.is_empty() || THINGS.contains(&thing.as_str())) {
        return Err("unknown corner or thing".into());
    }
    let host = app.state::<Host>();
    let (snapshot, m) = {
        let mut s = host.settings.lock().unwrap();
        let mut m = layout(&s);
        place(&mut m, &corner, &thing);
        apply(&mut s, &m);
        pet_left(&mut s);
        (s.clone(), layout(&s))
    };
    settings::save(&app, &snapshot);
    host::emit_to_walls(&app, "clock", snapshot.clock.clone());
    host::emit_to_walls(&app, "nowplaying-prefs", snapshot.now_playing.clone());
    host::emit_to_walls(&app, "hover", snapshot.hover.clone());
    crate::deskpet::emit(&app);
    crate::nowplaying::nudge(&app);
    crate::calendar::nudge(&app);
    crate::alog!("afterglow: corners: {m:?}");
    Ok(m)
}

/// Settings → corners: quiet's length and the waiting list's choices (the
/// corners themselves go through set_corner)
#[tauri::command]
pub fn set_hover(app: AppHandle, hover: Hover) {
    let host = app.state::<Host>();
    let (snapshot, prefs) = {
        let mut s = host.settings.lock().unwrap();
        let corners = s.hover.corners.clone();
        s.hover = Hover { corners, ..hover }.tidy();
        (s.clone(), s.hover.clone())
    };
    settings::save(&app, &snapshot);
    host::emit_to_walls(&app, "hover", prefs);
}

/// Settings' quiet switch (minutes: 0 = until ended)
#[tauri::command]
pub fn set_quiet_now(app: AppHandle, on: bool, minutes: u32) {
    set_quiet(&app, on, if QUIET_MINUTES.contains(&minutes) { minutes } else { 60 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_that_want_you_lead_the_waiting_list() {
        // apps come first, then the jobs, as signals.rs lists them
        let mut kinds = ["", "", "done", "failed", "needs", "failed"];
        kinds.sort_by_key(|k| urgency(k));
        assert_eq!(kinds, ["needs", "failed", "failed", "", "", "done"]);
    }

    #[test]
    fn unknown_corners_and_actions_are_dropped() {
        let mut corners = BTreeMap::new();
        corners.insert("top-left".to_string(), "quiet".to_string());
        corners.insert("middle".to_string(), "quiet".to_string());
        corners.insert("top-right".to_string(), "explode".to_string());
        corners.insert("bottom-left".to_string(), "".to_string());
        let h = Hover { corners, quiet_minutes: 7, list_lines: 3, cal_range: "week".into(), colour: "pink".into(), haze: "fog".into(), unlit: "x".into(), ..Hover::default() }.tidy();
        assert_eq!(h.cal_range, "two");
        assert_eq!((h.colour.as_str(), h.haze.as_str(), h.unlit.as_str()), ("wallpaper", "soft", "faint"));
        assert_eq!(h.list_lines, 8);
        assert_eq!(h.corners.len(), 1);
        assert_eq!(h.corners["top-left"], "quiet");
        assert_eq!(h.quiet_minutes, 60);
    }

    fn corners(s: &Settings) -> Vec<(String, String)> {
        layout(s).into_iter().collect()
    }

    #[test]
    fn a_thing_moved_to_a_taken_corner_swaps_with_it() {
        let mut s = Settings::default(); // the clock top right, the card off
        s.now_playing.on = true;
        s.now_playing.corner = "bottom-right".into();
        s.hover.corners.insert("top-left".into(), "quiet".into());
        let mut m = layout(&s);
        place(&mut m, "top-left", "clock");
        apply(&mut s, &m);
        assert_eq!(corners(&s), [("bottom-right".into(), "playing".into()), ("top-left".into(), "clock".into()), ("top-right".into(), "quiet".into())]);
        assert!(s.clock.on && s.clock.corner == "top-left");
    }

    /// DeskPet is one of the things a corner holds: put there like the rest
    #[test]
    fn the_pet_is_put_in_a_corner_like_anything_else() {
        let mut s = Settings::default(); // the clock top right, no pet
        s.hover.corners.insert("bottom-left".into(), "list".into());
        assert!(!layout(&s).values().any(|t| t == "pet"));
        // into an empty corner: it's on, there
        let mut m = layout(&s);
        place(&mut m, "bottom-right", "pet");
        apply(&mut s, &m);
        assert!(s.deskpet.on && s.deskpet.corner == "bottom-right");
        assert_eq!(layout(&s).get("bottom-right").map(String::as_str), Some("pet"));
        // onto the waiting list's corner: they swap
        let mut m = layout(&s);
        place(&mut m, "bottom-left", "pet");
        apply(&mut s, &m);
        assert_eq!(corners(&s), [("bottom-left".into(), "pet".into()), ("bottom-right".into(), "list".into()), ("top-right".into(), "clock".into())]);
        assert!(!s.hover.corners.values().any(|t| t == "pet"), "the pet is no hover corner");
        // the clock put where the pet is: the pet goes where the clock was
        let mut m = layout(&s);
        place(&mut m, "bottom-left", "clock");
        apply(&mut s, &m);
        assert!(s.deskpet.on && s.deskpet.corner == "top-right" && s.clock.corner == "bottom-left");
        // taken out of its corner: off
        let mut m = layout(&s);
        place(&mut m, "top-right", "");
        apply(&mut s, &m);
        assert!(!s.deskpet.on);
    }

    #[test]
    fn taking_the_clock_out_turns_it_off_and_keeps_corners_apart() {
        let mut s = Settings::default();
        s.now_playing.on = true;
        s.now_playing.corner = "bottom-right".into();
        let mut m = layout(&s);
        place(&mut m, "top-right", "");
        apply(&mut s, &m);
        assert!(!s.clock.on);
        // then the card moves to where the clock was: the clock (off) must move away
        let mut m = layout(&s);
        place(&mut m, "top-right", "playing");
        apply(&mut s, &m);
        assert!(s.now_playing.on && s.now_playing.corner == "top-right");
        assert_ne!(s.clock.corner, s.now_playing.corner);
        assert_eq!(corners(&s), [("top-right".into(), "playing".into())]);
    }

    #[test]
    fn nothing_in_older_settings() {
        let s: settings::Settings = serde_json::from_str(r#"{"wallpaper": "paws"}"#).unwrap();
        assert!(s.hover.corners.is_empty());
        assert!(s.hover.on);
        assert_eq!(s.hover.quiet_minutes, 60);
    }
    #[test]
    fn the_pet_takes_a_free_corner_and_leaving_hands_jobs_to_the_edge() {
        // (defaults: the clock top right; the pet was last bottom right)
        let mut s = Settings::default();
        s.now_playing.on = true;
        s.now_playing.corner = "bottom-right".into();
        assert!(put_pet(&mut s));
        assert!(s.deskpet.on);
        assert_eq!(layout(&s).get(&s.deskpet.corner).map(String::as_str), Some("pet"));
        assert_ne!(s.deskpet.corner, "bottom-right", "the card keeps its corner");
        // the pet tells you of jobs; then it's taken out of its corner
        s.jobs.tell = "pet".into();
        pet_left(&mut s);
        assert_eq!(s.jobs.tell, "pet", "still in its corner: nothing changes");
        let mut m = layout(&s);
        let corner = s.deskpet.corner.clone();
        place(&mut m, &corner, "");
        apply(&mut s, &m);
        pet_left(&mut s);
        assert!(!s.deskpet.on);
        assert_eq!(s.jobs.tell, "edge");
        // every corner taken: no room for it
        for (c, thing) in [("top-left", "list"), ("bottom-left", "quiet")] {
            s.hover.corners.insert(c.into(), thing.into());
        }
        assert!(!put_pet(&mut s));
        assert!(!s.deskpet.on);
    }
}
