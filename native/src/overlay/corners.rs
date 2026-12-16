//! Hover corners (the web version's hovercorners.js): rest the cursor in a
//! corner of a monitor and its action runs. Nothing happens unseen: an L grows
//! in the very corner with a soft light behind it while a label, "[ quiet ]",
//! lights up letter by letter; when it's full the corner flashes and the label
//! says what happened. Leave first and nothing happened. "list" and "calendar"
//! run nothing: they show what is waiting, or your meetings, while you stay.
//! An action that leaves something on (quiet, pause, keep awake) keeps a small
//! mark in its corner.
//!
//! The app says what a corner would do (`Wants::State`, answered in
//! `answered`) and runs it (`Wants::Act`, answered in `said`).

use super::cornerclock::row_colour;
use super::draw::{Bitmap, Canvas, Line, Rgb, Run, WHITE};
use super::quads::{Item, Tex};
use super::{Haze, Placed, Shared, Tools, View, ease, epoch_ms};
use crate::scenes::clocktime::Moment;
use serde_json::Value;
use std::collections::BTreeMap;

const ZONE_W: f32 = 110.0; // CSS px from the side
const ZONE_TOP: f32 = 90.0;
const ZONE_BOTTOM: f32 = 140.0; // the taskbar too
const EDGE_X: f32 = 36.0;
const EDGE_TOP: f32 = 30.0;
const EDGE_BOTTOM: f32 = 72.0;
const WAIT: f64 = 0.3; // in the corner before the label shows
const FILL: f32 = 1.2; // for it to fill
const SAID: f64 = 2.6; // the result stays
const ARC_MIN: f32 = 10.0; // the corner's L: arm length at the start of a rest
const ARC_MAX: f32 = 64.0; // ... when the action fires
const ARC_BOTTOM: f32 = 48.0; // bottom corners sit this far up (clear of a taskbar)
const GLOW_BOX: f32 = 220.0;
const LIST_EVERY: f64 = 2.0;
const GRACE: f64 = 0.6; // the cursor gone this long before its corner lets go
const LIST_MIN: (f32, f32) = (180.0, 78.0); // an up list keeps at least this box (a three-entry list's), CSS px
const AMBER: Rgb = [255.0, 179.0, 64.0];
const BRAND: Rgb = [51.0, 255.0, 153.0];

pub enum Wants {
    State(u32),
    Act(u32, String),
}

#[derive(Default)]
pub struct Out {
    pub changed: bool,
    pub ask: Vec<Wants>,
}

/// Actions that leave something on: their corner keeps a mark while it is
pub fn has_mark(action: &str) -> bool {
    matches!(action, "quiet" | "pause" | "awake" | "calendar")
}

/// The colours the corners are drawn in (hover.rs: colour, unlit)
struct Inks {
    fg: Rgb,
    glow: Rgb,
    glow_a: f32,
    unlit: f32,
    /// the wallpaper's two colours made readable, for lists faded top to bottom
    pair: Option<[Rgb; 2]>,
}

fn inks(s: &Shared, wall: [Rgb; 2]) -> Inks {
    let unlit = if s.hover.unlit == "bright" { 0.5 } else { 0.28 };
    match s.hover.colour.as_str() {
        "green" => Inks { fg: BRAND, glow: BRAND, glow_a: 0.45, unlit, pair: None },
        "white" => Inks { fg: WHITE, glow: [220.0, 228.0, 224.0], glow_a: 0.3, unlit, pair: None },
        _ => {
            let pair = wall.map(|c| crate::wallcolours::legible(c.map(|v| v.round() as u8)).map(|v| v as f32));
            Inks { fg: pair[1], glow: pair[1], glow_a: 0.45, unlit, pair: Some(pair) }
        }
    }
}

fn label_for(action: &str, st: &Value) -> Option<&'static str> {
    let on = |key: &str| st[key].as_bool().unwrap_or(false);
    Some(match action {
        "quiet" => if on("quiet") { "end quiet" } else { "quiet" },
        "seen" => "all seen",
        "pause" => if on("paused") { "play wallpaper" } else { "pause wallpaper" },
        "next" => "next wallpaper",
        "awake" => if on("awake") { "stop keeping awake" } else { "keep awake" },
        "screensaver" => "screensaver",
        _ => return None,
    })
}

/// Why a corner's action can't run now, said in its corner instead of doing nothing
fn cannot(action: &str, st: &Value) -> Option<&'static str> {
    if action == "seen" && st["waiting"].as_u64().unwrap_or(0) == 0 {
        return Some("nothing to mark as seen");
    }
    if action == "next" && st["can_next"].as_bool() == Some(false) {
        return Some("only one wallpaper in the rotation");
    }
    None
}

fn in_min(ms: f64) -> String {
    let m = (ms / 60_000.0).round().max(1.0) as i64;
    if m < 60 { format!("in {m} min") } else { format!("in {} h {:02}", m / 60, m % 60) }
}

/// The calendar corner's mark: "standup in 12 min", "now: standup"
fn calendar_mark(st: &Value, warn: &str, now: f64) -> String {
    if warn.is_empty() || warn == "none" {
        return String::new();
    }
    let none = Vec::new();
    let timed: Vec<&Value> = st["meetings"].as_array().unwrap_or(&none).iter().filter(|m| m["all_day"].as_bool() != Some(true)).collect();
    let start = |m: &Value| m["start"].as_f64().unwrap_or(0.0);
    let title = |m: &Value| m["title"].as_str().unwrap_or("").to_string();
    if let Some(m) = timed.iter().find(|m| start(m) <= now && now - start(m) < 5.0 * 60_000.0) {
        return format!("now: {}", title(m));
    }
    match timed.iter().find(|m| start(m) > now && start(m) - now <= 15.0 * 60_000.0) {
        Some(m) => format!("{} {}", title(m), in_min(start(m) - now)),
        None => String::new(),
    }
}

/// What a corner's mark says now ("" = no mark)
fn mark_text(action: &str, st: &Value, s: &Shared) -> String {
    let on = |key: &str| st[key].as_bool().unwrap_or(false);
    match action {
        "quiet" if on("quiet") => match st["quiet_left"].as_u64() {
            Some(left) => format!("quiet · {left} min"),
            None => "quiet".into(),
        },
        "pause" if on("paused") => "paused".into(),
        "awake" if on("awake") => "keeping awake".into(),
        "calendar" => calendar_mark(st, &s.hover.cal_warn, epoch_ms()),
        _ => String::new(),
    }
}

pub(super) fn ago(at: f64) -> String {
    if at <= 0.0 {
        return String::new();
    }
    let m = ((epoch_ms() - at) / 60_000.0).round();
    if m < 1.0 {
        "now".into()
    } else if m < 60.0 {
        format!("{m} min")
    } else if m < 1440.0 {
        format!("{} h", (m / 60.0).round())
    } else {
        format!("{} d", (m / 1440.0).round())
    }
}

pub(super) fn hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as f32, (n >> 8 & 255) as f32, (n & 255) as f32])
}

pub(super) fn cut(s: &str, most: usize) -> String {
    s.chars().take(most).collect()
}

/// Text in pieces, each piece `(text, colour, alpha, glows)`; a line is a list of them
type Piece = (String, Rgb, f32, Option<(Rgb, f32)>);

/// The "list" corner: one line per thing waiting, padded into columns
fn list_lines(st: &Value, s: &Shared, ink: &Inks) -> Vec<Vec<Piece>> {
    let none = Vec::new();
    let all: Vec<&Value> = st["list"].as_array().unwrap_or(&none).iter().filter(|w| s.hover.list_jobs || w["kind"].as_str().unwrap_or("").is_empty()).collect();
    let lit = Some((ink.glow, ink.glow_a));
    if all.is_empty() {
        return vec![vec![("[ nothing waiting ]".into(), ink.fg, 1.0, lit)]];
    }
    let rows: Vec<(Option<Rgb>, String, String, String)> = all
        .iter()
        .take(s.hover.list_lines.max(1))
        .map(|w| {
            let what = match w["kind"].as_str().unwrap_or("") {
                "needs" => "needs you".to_string(),
                "done" => "done".to_string(),
                "failed" => "failed".to_string(),
                _ if !s.hover.list_count => String::new(),
                _ => w["count"].as_u64().filter(|n| *n > 0).map_or("new".to_string(), |n| n.to_string()),
            };
            (hex(w["colour"].as_str().unwrap_or("")), cut(w["name"].as_str().unwrap_or(""), 22), what, ago(w["at"].as_f64().unwrap_or(0.0)))
        })
        .collect();
    let name_w = rows.iter().map(|r| r.1.chars().count()).max().unwrap_or(0);
    let what_w = rows.iter().map(|r| r.2.chars().count()).max().unwrap_or(0);
    let mut out = vec![vec![("waiting".to_string(), ink.fg, 1.0, lit), (format!(" {}", all.len()), ink.glow, ink.unlit, None)]];
    for (colour, name, what, when) in &rows {
        let dot = colour.unwrap_or(ink.fg);
        let mut tail = format!("  {what:>what_w$}");
        if s.hover.list_ago && !when.is_empty() {
            tail += &format!("  {when:>6}");
        }
        out.push(vec![("•".into(), dot, 1.0, Some((dot, 1.0))), (" ".into(), ink.glow, ink.unlit, None), (format!("{name:<name_w$}"), ink.fg, 1.0, lit), (tail, ink.glow, ink.unlit, None)]);
    }
    if all.len() > rows.len() {
        out.push(vec![(format!("  and {} more", all.len() - rows.len()), ink.glow, ink.unlit, None)]);
    }
    out
}

/// The calendar corner: meetings grouped by day, in local time
fn calendar_lines(st: &Value, s: &Shared, ink: &Inks) -> Vec<Vec<Piece>> {
    let now = epoch_ms();
    let range = s.hover.cal_range.as_str();
    let day_key = |m: &Moment| format!("{:04}-{:02}-{:02}", m.year, m.month, m.day);
    let (today, tomorrow) = (day_key(&Moment::at_ms(now)), day_key(&Moment::at_ms(now + 86_400_000.0)));
    let num = |m: &Value, key: &str| m[key].as_f64().unwrap_or(0.0);
    let all_day = |m: &Value| m["all_day"].as_bool() == Some(true);
    let key_of = |m: &Value| if all_day(m) { m["day"].as_str().unwrap_or("").to_string() } else { day_key(&Moment::at_ms(num(m, "start"))) };
    let none = Vec::new();
    let mut list: Vec<&Value> = st["meetings"]
        .as_array()
        .unwrap_or(&none)
        .iter()
        .filter(|m| {
            let k = key_of(m);
            match range {
                "today" => k == today,
                "next5" => if all_day(m) { k >= today } else { num(m, "end") > now },
                _ => k == today || k == tomorrow,
            }
        })
        .collect();
    if range == "next5" {
        list.truncate(5);
    }
    let lit = Some((ink.glow, ink.glow_a));
    if list.is_empty() {
        let status = st["calendar_status"].as_str().unwrap_or("");
        let say = if !status.is_empty() { status } else if range == "today" { "no more meetings today" } else { "no meetings coming up" };
        return vec![vec![(format!("[ {say} ]"), ink.fg, 1.0, lit)]];
    }
    let name = |k: &str| {
        let part: Vec<u32> = k.split('-').filter_map(|p| p.parse().ok()).collect();
        let date = if part.len() == 3 { Moment::of_day(part[0], part[1], part[2]).date_text(false) } else { k.to_string() };
        if k == today { format!("today · {date}") } else if k == tomorrow { format!("tomorrow · {date}") } else { date }
    };
    let hhmm = |ms: f64| {
        let m = Moment::at_ms(ms);
        format!("{:02}:{:02}", m.hour, m.minute)
    };
    let title_of = |m: &Value| m["title"].as_str().unwrap_or("").to_string();
    let next = list.iter().position(|m| !all_day(m) && num(m, "start") > now);
    let width = list.iter().map(|m| title_of(m).chars().count()).max().unwrap_or(0).min(26);
    let base = |text: String| (text, ink.glow, ink.unlit, None);
    let (mut day, mut out) = (String::new(), Vec::new());
    for (i, m) in list.iter().enumerate() {
        let k = key_of(m);
        if k != day {
            out.push(vec![(name(&k), WHITE, 1.0, None)]);
            day = k;
        }
        let title = format!("{:<width$}", cut(&title_of(m), 26));
        let (start, end) = (num(m, "start"), num(m, "end"));
        out.push(if all_day(m) {
            vec![base("  ".into()), ("all day".into(), ink.glow, 0.6, None), base(format!("  {title}"))]
        } else if end <= now {
            vec![(format!("  {}  {title}", hhmm(start)), ink.glow, 0.3, None)]
        } else if start <= now {
            vec![(format!("▸ {}  {title}  now", hhmm(start)), WHITE, 1.0, Some((WHITE, 0.4)))]
        } else if Some(i) == next && start - now <= 60.0 * 60_000.0 {
            vec![(format!("◆ {}  {title}  {}", hhmm(start), in_min(start - now)), AMBER, 1.0, Some((AMBER, 0.5)))]
        } else {
            vec![base("• ".into()), (hhmm(start), ink.fg, 1.0, lit), base(format!("  {title}"))]
        });
    }
    out
}

/// A list's lines faded top to bottom in the wallpaper's colours, like the clock's digits
fn faded(lines: Vec<Vec<Piece>>, ink: &Inks) -> Vec<Vec<Piece>> {
    let Some(pair) = ink.pair else { return lines };
    let n = lines.len();
    lines
        .into_iter()
        .enumerate()
        .map(|(y, line)| {
            let c = row_colour(&pair, y, n, false, false);
            // what was the corners' one colour becomes this line's; app dots, white and amber keep theirs
            line.into_iter().map(|(text, colour, a, glow)| if colour == ink.fg || colour == ink.glow { (text, c, a, glow.map(|g| (c, g.1))) } else { (text, colour, a, glow) }).collect()
        })
        .collect()
}

fn to_lines(pieces: Vec<Vec<Piece>>, px: f32, h: f32) -> Vec<Line> {
    pieces.into_iter().map(|line| Line { px, h, gap: 0.0, bold: false, runs: line.into_iter().map(|(s, c, a, glow)| Run { s, c, a, glow }).collect() }).collect()
}

/// What stays on in a corner ("● quiet · 52 min")
#[derive(Default)]
struct Mark {
    text: String,
    amber: bool,
    a: f32,
    pic: Option<Placed>,
    drawn: String,
    haze: Haze,
    at: (f32, f32),
}

#[derive(Default)]
pub struct Corner {
    /// the corner the cursor rests in, and what it does
    corner: Option<String>,
    action: String,
    /// where the label and the L are (the last corner entered)
    place: String,
    since: f64,
    /// since when the cursor has been gone from its corner (it holds GRACE)
    away: Option<f64>,
    p: f32,
    label: Option<String>,
    blocked: Option<String>,
    done: bool,
    big: bool,
    ask: u32,
    ctrl: bool,
    paused: bool,
    // the label (or list): shown, how strong, its picture
    on: bool,
    a: f32,
    hide_at: Option<f64>,
    listing: Option<Value>,
    list_due: Option<f64>,
    list_ask: Option<f64>,
    list_shown: bool,
    pic: Option<Placed>,
    at: (f32, f32),
    key: String,
    haze: Haze,
    // the L in the corner and the light behind it
    arc: f32,
    arc_a: f32,
    arc_to: f32,
    light_a: f32,
    light_to: f32,
    fired: Option<f64>,
    /// where the L's and the light's boxes are: x, y and size, px
    arc_view: (f32, f32, f32),
    light_view: (f32, f32, f32),
    arc_pic: Option<(Tex, String)>,
    light_pic: Option<(Tex, String)>,
    marks: BTreeMap<String, Mark>,
    stale: bool,
}

impl Corner {
    /// The settings changed: whatever was going on in a corner ends
    pub fn configure(&mut self) {
        if self.corner.is_some() {
            self.leave();
        }
        self.repaint();
    }
    pub fn repaint(&mut self) {
        self.stale = true;
    }
    pub fn marks_stale(&mut self) {
        self.stale = true;
    }

    fn grow(&mut self, p: f32) {
        self.arc = ARC_MIN + (ARC_MAX - ARC_MIN) * p;
        self.arc_to = if p > 0.0 { 0.35 + 0.65 * p } else { 0.0 };
        self.light_to = 0.8 * p;
    }

    fn enter(&mut self, corner: &str, action: &str, now: f64) -> Wants {
        self.corner = Some(corner.to_string());
        self.place = corner.to_string();
        self.action = action.to_string();
        (self.since, self.p, self.done, self.big, self.on) = (now, 0.0, false, false, false);
        (self.label, self.blocked, self.hide_at, self.fired) = (None, None, None, None);
        (self.listing, self.list_due, self.list_ask, self.list_shown) = (None, None, None, false);
        self.grow(0.0);
        self.ask += 1;
        Wants::State(self.ask)
    }

    /// Is a list showing (or a label)? For tests.
    #[cfg(test)]
    pub fn showing(&self) -> bool {
        self.on
    }

    /// Is this spot (CSS px) on the list that's up? A short list counts as
    /// big as one with a few things in it (LIST_MIN), grown away from its
    /// corner: "[ nothing waiting ]" is one line, and the cursor resting by
    /// it lost the list where a list with entries stayed.
    fn on_list(&self, (x, y): (f32, f32), d: f32) -> bool {
        let Some(pic) = &self.pic else { return false };
        let (x, y) = (x * d, y * d);
        let (w, h) = (pic.w.max(LIST_MIN.0 * d), pic.h.max(LIST_MIN.1 * d));
        // the list sits against its corner's sides: it grows from the other two
        let left = if self.place.ends_with("right") { self.at.0 + pic.w - w } else { self.at.0 };
        let top = if self.place.starts_with("bottom") { self.at.1 + pic.h - h } else { self.at.1 };
        x >= left && x < left + w && y >= top && y < top + h
    }

    fn leave(&mut self) {
        self.away = None;
        let listed = matches!(self.action.as_str(), "list" | "calendar");
        (self.list_due, self.list_ask) = (None, None);
        self.ask += 1;
        self.corner = None;
        self.action.clear();
        if listed || !self.done {
            self.on = false; // a result stays its moment
        }
        if !self.done {
            self.grow(0.0); // nothing happened: the corner lets go
        }
    }

    /// The app said what the corner would do now (asked on entering it, and again while a list is up)
    pub fn answered(&mut self, n: u32, st: &Value, i: usize, _s: &Shared, now: f64) {
        if n != self.ask || self.corner.is_none() {
            return;
        }
        // behind app windows or a fullscreen app it can't be seen: it stays out of the way.
        // Paused for any other reason the desktop still shows, so corners still work.
        let hidden = match st["reasons"][i].as_str() {
            Some(why) => why == "covered" || why == "fullscreen",
            None => self.paused && !(self.action == "pause" && st["paused"].as_bool() == Some(true)),
        };
        if hidden {
            return;
        }
        if matches!(self.action.as_str(), "list" | "calendar") {
            self.listing = Some(st.clone());
            self.list_due = Some(now.max(self.since + WAIT));
            return;
        }
        self.label = label_for(&self.action, st).map(String::from);
        self.blocked = cannot(&self.action, st).map(String::from);
    }

    /// The app ran the action (or couldn't)
    pub fn said(&mut self, _n: u32, said: Result<String, String>, now: f64) {
        if !self.done {
            return; // left and came back since: another visit
        }
        let ok = said.is_ok();
        match said {
            Ok(text) if !text.is_empty() => self.label = Some(text),
            Ok(_) => {}
            // it failed: say so, in a few words, instead of the label vanishing
            Err(e) => self.label = Some(format!("couldn't: {}", cut(&e, 48))),
        }
        (self.on, self.big, self.hide_at) = (true, true, Some(now + SAID));
        if ok {
            self.fired = Some(now); // a flash, then it all fades
        } else {
            self.grow(0.0);
        }
    }

    pub fn frame(&mut self, t: &mut Tools, s: &Shared, view: View, cursor: Option<(f32, f32)>, ctrl: bool, paused: bool, now: f64, dt: f32, wall: [Rgb; 2], state: Option<&Value>) -> Out {
        let mut out = Out::default();
        let h = &s.hover;
        (self.ctrl, self.paused) = (ctrl, paused);
        let d = view.d;
        let ink = inks(s, wall);

        // which corner the cursor is in, if it has an action and isn't the clock's or the card's
        let mut here = cursor.filter(|_| h.on && !h.corners.is_empty()).and_then(|at| {
            let corner = super::layout::corner_at(view, at, (ZONE_W, ZONE_TOP, ZONE_BOTTOM))?;
            (h.corners.contains_key(&corner) && !s.taken(&corner)).then_some(corner)
        });
        // a list that's up belongs to its corner: the cursor on it stays there
        if here.is_none() && self.list_shown && cursor.is_some_and(|at| self.on_list(at, d)) {
            here = self.corner.clone();
        }
        // The cursor can drop out for a moment while it rests (on macOS a
        // window coming and going over the corner, or the cursor pushed onto
        // the screen's edge): the corner holds through that instead of
        // closing and opening again (the list flickered every half second)
        if here.is_none() && cursor.is_none() && self.corner.is_some() && h.on {
            let since = *self.away.get_or_insert(now);
            if now - since < GRACE {
                here = self.corner.clone();
            }
        } else {
            self.away = None;
        }
        if here != self.corner {
            if self.corner.is_some() {
                self.leave();
            }
            if let Some(corner) = &here {
                out.ask.push(self.enter(corner, &h.corners[corner], now));
            }
            self.stale = true; // a mark hides while you rest in its corner
        }

        // the label filling
        let needs_key = h.hold_ctrl && !ctrl && !self.done;
        if self.corner.is_some() && self.away.is_none() && !self.done && self.label.is_some() && now - self.since > WAIT {
            self.on = true;
            if self.blocked.is_none() {
                // without the key held it doesn't fill (and lets go of what it had)
                self.p = if needs_key { (self.p - dt * 3.0 / FILL).max(0.0) } else { (self.p + dt / FILL).min(1.0) };
                self.grow(self.p);
                if self.p >= 1.0 {
                    self.done = true; // once per visit
                    out.ask.push(Wants::Act(self.ask, self.action.clone()));
                }
            }
        }
        // a list: shown while you stay, looked at again every so often
        if self.list_due.is_some_and(|due| now >= due) && self.corner.is_some() {
            (self.list_due, self.list_shown, self.on, self.hide_at) = (None, true, true, None);
            self.list_ask = Some(now + LIST_EVERY);
        }
        if self.list_ask.is_some_and(|at| now >= at) && self.corner.is_some() {
            self.list_ask = None;
            out.ask.push(Wants::State(self.ask)); // its answer shows the list again
        }
        if self.hide_at.is_some_and(|at| now >= at) {
            (self.hide_at, self.on) = (None, false);
        }
        out.changed |= ease(&mut self.a, if self.on { 1.0 } else { 0.0 }, dt, 0.35);

        // the label's picture, made again when what it says changes
        if self.a > 0.0 || self.on {
            let listed = matches!(self.action.as_str(), "list" | "calendar") && self.list_shown;
            let (px, line) = if listed { (13.0 * d, 19.5 * d) } else if self.big { (15.0 * d, 18.0 * d) } else { (13.0 * d, 15.6 * d) };
            let pieces: Option<Vec<Vec<Piece>>> = if listed {
                self.listing.as_ref().map(|st| {
                    let lines = if self.action == "calendar" { calendar_lines(st, s, &ink) } else { list_lines(st, s, &ink) };
                    if h.fade { faded(lines, &ink) } else { lines }
                })
            } else if let Some(why) = &self.blocked {
                Some(vec![vec![(format!("[ {why} ]"), ink.glow, 0.6, None)]])
            } else {
                self.label.as_ref().map(|label| {
                    let text: Vec<char> = if needs_key { format!("[ hold Ctrl · {label} ]") } else { format!("[ {label} ]") }.chars().collect();
                    let n = if self.done { text.len() } else { (self.p * text.len() as f32).round() as usize };
                    // the first n letters lit, the leading one brightest
                    let head = !self.done && n > 0 && n < text.len();
                    let lit = Some((ink.glow, ink.glow_a));
                    let body: String = text[..n - head as usize].iter().collect();
                    let mut line = vec![(body, if self.big { WHITE } else { ink.fg }, 1.0, lit)];
                    if head {
                        line.push((text[n - 1].to_string(), WHITE, 1.0, lit));
                    }
                    line.push((text[n..].iter().collect(), ink.glow, ink.unlit, None));
                    vec![line]
                })
            };
            if let Some(pieces) = pieces {
                let key = format!("{pieces:?}{px}{}", self.place);
                if key != self.key || self.pic.is_none() {
                    self.key = key;
                    let written = t.ty.write(&to_lines(pieces, px, line), 3.0 * d, false);
                    let (w, hgt) = (written.w, written.h);
                    self.pic = Some(Placed::new(t, written));
                    let (right, bottom) = (self.place.ends_with("right"), self.place.starts_with("bottom"));
                    self.at = (if right { (view.w - EDGE_X) * d - w } else { EDGE_X * d }, if bottom { (view.h - EDGE_BOTTOM) * d - hgt } else { EDGE_TOP * d });
                    match haze_of(&h.haze) {
                        Some((alpha, blur)) => self.haze.fit(t, w, hgt, 28.0 * d, 22.0 * d, 36.0 * d, blur * d, alpha),
                        None => self.haze = Haze::default(),
                    }
                    out.changed = true;
                }
            }
        } else if self.pic.is_some() {
            (self.pic, self.list_shown) = (None, false);
            self.key.clear();
        }

        // the L and its light
        let bright = match self.fired {
            Some(at) => {
                let f = (now - at) as f32;
                // out to 1.6 times its size at once, then fading
                self.arc = ARC_MAX * (1.0 + 0.6 * (1.0 - (1.0 - (f / 0.18).min(1.0)).powi(2)));
                self.arc_a = 1.0 - ((f - 0.25) / 1.4).clamp(0.0, 1.0).powi(2);
                self.light_a = 1.0 - ((f - 0.2) / 1.6).clamp(0.0, 1.0).powi(2);
                (self.arc_to, self.light_to) = (0.0, 0.0);
                out.changed = true;
                if f >= 2.0 {
                    self.fired = None;
                }
                true
            }
            None => {
                out.changed |= ease(&mut self.arc_a, self.arc_to, dt, 0.25);
                out.changed |= ease(&mut self.light_a, self.light_to, dt, 0.25);
                false
            }
        };
        if self.arc_a > 0.0 {
            let colour = if bright { WHITE } else { ink.fg };
            let key = format!("{:.0}{colour:?}{:?}{}", self.arc * d, ink.glow, self.place);
            if self.arc_pic.as_ref().is_none_or(|p| p.1 != key) {
                self.arc_pic = Some((t.quads.tex(t.gpu, &arc_bitmap(self.arc * d, 3.0 * d, &self.place, colour, ink.glow)), key));
                out.changed = true;
            }
        }
        if self.light_a > 0.0 {
            let key = format!("{:?}{}{d}", ink.glow, self.place);
            if self.light_pic.as_ref().is_none_or(|p| p.1 != key) {
                self.light_pic = Some((t.quads.tex(t.gpu, &light_bitmap(GLOW_BOX * d, &self.place, ink.glow)), key));
            }
        }

        // the marks: what's left on, each in its corner; hidden while you rest there (its label says it)
        for (corner, action) in &h.corners {
            let text = match state {
                Some(st) if h.on && has_mark(action) && !s.taken(corner) => mark_text(action, st, s),
                _ => String::new(),
            };
            if text.is_empty() && !self.marks.contains_key(corner) {
                continue;
            }
            let m = self.marks.entry(corner.clone()).or_default();
            let show = !text.is_empty() && self.corner.as_deref() != Some(corner);
            if !text.is_empty() {
                (m.text, m.amber) = (text, action == "calendar");
            }
            out.changed |= ease(&mut m.a, if show { 1.0 } else { 0.0 }, dt, 0.6);
            if m.a > 0.0 {
                let dot = if m.amber { AMBER } else { ink.fg };
                let key = format!("{}{dot:?}{:?}{d}", m.text, ink.glow);
                if m.drawn != key || m.pic.is_none() || self.stale {
                    m.drawn = key;
                    let line = Line { px: 12.0 * d, h: 14.4 * d, gap: 0.0, bold: false, runs: vec![Run::new("● ", dot, 1.0).glow(if m.amber { AMBER } else { ink.glow }, 0.9), Run::new(m.text.clone(), ink.glow, 0.7)] };
                    let written = t.ty.write(&[line], 3.0 * d, false);
                    let (w, hgt) = (written.w, written.h);
                    m.pic = Some(Placed::new(t, written));
                    m.at = (if corner.ends_with("right") { (view.w - EDGE_X) * d - w } else { EDGE_X * d }, if corner.starts_with("bottom") { (view.h - EDGE_BOTTOM) * d - hgt } else { EDGE_TOP * d });
                    match haze_of(&h.haze) {
                        Some((alpha, blur)) => m.haze.fit(t, w, hgt, 18.0 * d, 12.0 * d, 36.0 * d, blur * d, alpha),
                        None => m.haze = Haze::default(),
                    }
                    out.changed = true;
                }
            } else if !show {
                m.pic = None;
            }
        }
        self.marks.retain(|corner, m| m.a > 0.0 || h.corners.get(corner).is_some_and(|a| has_mark(a)));
        self.stale = false;
        (self.arc_view, self.light_view) = (arc_place(view, &self.place, self.arc), arc_place(view, &self.place, GLOW_BOX));
        out
    }

    pub fn items<'a>(&'a self, items: &mut Vec<Item<'a>>) {
        for m in self.marks.values() {
            if let (Some(pic), true) = (&m.pic, m.a > 0.0) {
                items.extend(m.haze.item(m.at.0, m.at.1, pic.w, pic.h, m.a));
                items.push(pic.item(m.at.0, m.at.1, m.a));
            }
        }
        if let (Some((tex, _)), true) = (&self.light_pic, self.light_a > 0.0) {
            items.push(Item::at(tex, self.light_view.0, self.light_view.1, self.light_a));
        }
        if let (Some((tex, _)), true) = (&self.arc_pic, self.arc_a > 0.0) {
            // the picture has room for the glow round the L: its own corner sits in the screen's
            let extra = (tex.w as f32 - self.arc_view.2) / 2.0;
            items.push(Item::at(tex, self.arc_view.0 - extra, self.arc_view.1 - extra, self.arc_a));
        }
        if let (Some(pic), true) = (&self.pic, self.a > 0.0) {
            items.extend(self.haze.item(self.at.0, self.at.1, pic.w, pic.h, self.a));
            items.push(pic.item(self.at.0, self.at.1, self.a));
        }
    }
}

/// Settings' corners page while arranging (WS5-4): what every corner holds,
/// all at once and still: the waiting list and the meetings as lists, an
/// action as its label (the web page's .cn-still)
#[derive(Default)]
pub struct Board {
    shown: Vec<(Placed, Haze, (f32, f32), String)>,
    key: String,
}

impl Board {
    /// Make the pictures again if what they say changed. True when they did.
    pub fn frame(&mut self, t: &mut Tools, s: &Shared, view: View, wall: [Rgb; 2], state: Option<&Value>) -> bool {
        let none = Value::Null;
        let st = state.unwrap_or(&none);
        let (h, ink, d) = (&s.hover, inks(s, wall), view.d);
        let mut parts = Vec::new();
        // (the middle is the screensaver's: its list sits under the clock there)
        for (corner, action) in h.corners.iter().filter(|(c, _)| *c == super::layout::CENTRE || !s.taken(c)) {
            let listed = matches!(action.as_str(), "list" | "calendar");
            let pieces = if listed {
                let lines = if action == "calendar" { calendar_lines(st, s, &ink) } else { list_lines(st, s, &ink) };
                if h.fade { faded(lines, &ink) } else { lines }
            } else {
                let label = label_for(action, st).map_or_else(|| action.clone(), String::from);
                vec![vec![(format!("[ {label} ]"), ink.fg, 1.0, Some((ink.glow, ink.glow_a)))]]
            };
            parts.push((corner.clone(), listed, pieces));
        }
        // the screensaver's list in the middle: under its big clock, when there is one
        let under = (s.clock.on && s.clock.corner == super::layout::CENTRE) || s.wall == "clock";
        let key = format!("{parts:?}{d}{}{under}", h.haze);
        if key == self.key {
            return false;
        }
        self.key = key;
        self.shown = parts
            .into_iter()
            .map(|(corner, listed, pieces)| {
                // the screensaver's list can be read from across the room,
                // whatever the size of the screen
                let big = if listed && h.list_big { LIST_BIG } else { 1.0 };
                let (px, line) = if listed { (13.0 * d * big, 19.5 * d * big) } else { (13.0 * d, 15.6 * d) };
                let written = t.ty.write(&to_lines(pieces, px, line), 3.0 * d * big, false);
                let (w, hgt) = (written.w, written.h);
                let at = if corner == super::layout::CENTRE {
                    (((view.w * d - w) / 2.0).round(), if under { view.h * 0.66 * d } else { (view.h * d - hgt) / 2.0 }.round())
                } else {
                    (if corner.ends_with("right") { (view.w - EDGE_X) * d - w } else { EDGE_X * d }, if corner.starts_with("bottom") { (view.h - EDGE_BOTTOM) * d - hgt } else { EDGE_TOP * d })
                };
                let mut haze = Haze::default();
                if let Some((alpha, blur)) = haze_of(&h.haze) {
                    haze.fit(t, w, hgt, 28.0 * d, 22.0 * d, 36.0 * d, blur * d, alpha);
                }
                (Placed::new(t, written), haze, at, corner)
            })
            .collect();
        true
    }

    /// Where the first of them is: x, y, width, height in px
    pub fn place(&self) -> Option<[f32; 4]> {
        self.shown.first().map(|(p, _, at, _)| [at.0, at.1, p.w, p.h])
    }

    /// Where the first of them is ("centre" or a corner)
    pub fn spot(&self) -> Option<&str> {
        self.shown.first().map(|x| x.3.as_str())
    }

    /// Nothing shown any more. True when something was.
    pub fn clear(&mut self) -> bool {
        self.key.clear();
        !std::mem::take(&mut self.shown).is_empty()
    }

    /// `by`: how far each place's things have been moved (the screensaver's OLED care), px
    pub fn items<'a>(&'a self, items: &mut Vec<Item<'a>>, by: impl Fn(&str) -> (f32, f32)) {
        for (pic, haze, at, corner) in &self.shown {
            let (dx, dy) = by(corner);
            let (x, y) = ((at.0 + dx).round(), (at.1 + dy).round());
            items.extend(haze.item(x, y, pic.w, pic.h, 1.0));
            items.push(pic.item(x, y, 1.0));
        }
    }
}

/// The haze setting: black's alpha and its blur, CSS px (none: no patch)
/// The screensaver's waiting list next to the desktop's: readable from your
/// chair, the same on every screen (a share of the screen made it 3.4 times
/// on a 2560 px monitor, bigger than the clock it sits beside)
const LIST_BIG: f32 = 1.6;

fn haze_of(name: &str) -> Option<(f32, f32)> {
    match name {
        "none" => None,
        "strong" => Some((0.74, 16.0)),
        "dark" => Some((0.88, 12.0)),
        _ => Some((0.55, 18.0)),
    }
}

/// Where a square of `size` CSS px sits in a corner (bottom corners a little up, clear of a taskbar): x, y, size in px
fn arc_place(view: View, corner: &str, size: f32) -> (f32, f32, f32) {
    let d = view.d;
    let x = if corner.ends_with("right") { (view.w - size) * d } else { 0.0 };
    let y = if corner.starts_with("bottom") { (view.h - ARC_BOTTOM - size) * d } else { 0.0 };
    (x.round(), y.round(), (size * d).round())
}

/// The corner's L: two bars `thick` wide along the screen's edges, `size` long, glowing
fn arc_bitmap(size: f32, thick: f32, corner: &str, colour: Rgb, glow: Rgb) -> Bitmap {
    let size = size.round();
    let pad = (thick * 3.0).ceil() + 2.0;
    let mut canvas = Canvas::new((size + pad * 2.0) as usize, (size + pad * 2.0) as usize);
    let (right, bottom) = (corner.ends_with("right"), corner.starts_with("bottom"));
    let (x0, x1, y0, y1) = (pad, pad + size, pad, pad + size);
    let lit = Some((glow, 0.9));
    // along the top or bottom edge, and along the side
    if bottom { canvas.rect(x0, y1 - thick, x1, y1, colour, 1.0, lit) } else { canvas.rect(x0, y0, x1, y0 + thick, colour, 1.0, lit) }
    if right { canvas.rect(x1 - thick, y0, x1, y1, colour, 1.0, lit) } else { canvas.rect(x0, y0, x0 + thick, y1, colour, 1.0, lit) }
    canvas.finish(thick)
}

/// The soft light behind the L: strongest in the very corner, gone 70% of the way to the far one
fn light_bitmap(size: f32, corner: &str, glow: Rgb) -> Bitmap {
    let n = size.round().max(1.0) as usize;
    let mut b = Bitmap::new(n, n);
    let (right, bottom) = (corner.ends_with("right"), corner.starts_with("bottom"));
    let reach = 0.7 * size * std::f32::consts::SQRT_2;
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (if right { size - x as f32 - 0.5 } else { x as f32 + 0.5 }, if bottom { size - y as f32 - 0.5 } else { y as f32 + 0.5 });
            b.over(x as i32, y as i32, glow, 0.35 * (1.0 - (dx * dx + dy * dy).sqrt() / reach).max(0.0));
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corner_light_sits_in_its_corner_clear_of_the_taskbar() {
        let v = View { w: 1920.0, h: 1080.0, d: 1.0 };
        assert_eq!(arc_place(v, "top-left", 60.0), (0.0, 0.0, 60.0));
        assert_eq!(arc_place(v, "top-right", 60.0), (1860.0, 0.0, 60.0));
        assert_eq!(arc_place(v, "bottom-left", 60.0), (0.0, 1080.0 - ARC_BOTTOM - 60.0, 60.0));
        // 150%: the same CSS px, 1.5 times the px, rounded
        let v15 = View { w: 2560.0, h: 1440.0, d: 1.5 };
        assert_eq!(arc_place(v15, "bottom-right", 61.0), (((2560.0f32 - 61.0) * 1.5).round(), ((1440.0f32 - ARC_BOTTOM - 61.0) * 1.5).round(), (61.0f32 * 1.5).round()));
    }

    #[test]
    fn hover_zones_match_the_web_version() {
        // hovercorners.js: 110 px from the side, 90 from the top, 140 from the bottom
        let v = View { w: 1920.0, h: 1080.0, d: 1.0 };
        let zone = (ZONE_W, ZONE_TOP, ZONE_BOTTOM);
        assert_eq!(zone, (110.0, 90.0, 140.0));
        assert_eq!(super::super::layout::corner_at(v, (109.0, 89.0), zone).as_deref(), Some("top-left"));
        assert_eq!(super::super::layout::corner_at(v, (1811.0, 941.0), zone).as_deref(), Some("bottom-right"));
    }

    #[test]
    fn haze_choices() {
        assert_eq!(haze_of("none"), None);
        assert_eq!(haze_of("soft"), Some((0.55, 18.0)));
        assert_eq!(haze_of("dark"), Some((0.88, 12.0)));
    }
}
