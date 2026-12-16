//! What a wallpaper window shows besides the wallpaper, on every monitor and
//! over any wallpaper (the web version's host.js): the corner clock, the hover
//! corners, the now-playing card and OLED care. Each is a few small pictures
//! made on the CPU (`draw`) and laid over the frame (`quads`).
//!
//! The app sends what the web page hears as events (`event`: "clock", "hover",
//! "nowplaying", "nowplaying-prefs", "oled", each with the same JSON; and
//! "click", a click on the bare desktop, which the walls can't hear), and is
//! asked things through `Calls`. Asking happens on a helper thread, so the
//! drawing thread never waits for the app.
//!
//! Sizes and places are the web version's, in CSS px; `d` (a monitor's scale)
//! turns them into the pixels the pictures are made of.

pub mod draw;
pub mod quads;

mod card;
mod cornerclock;
pub(crate) mod pet;
pub mod layout;
mod corners;

use crate::cpu::Frame;
use crate::gpu::Gpu;
use draw::{Rgb, Type};
use quads::{Item, Quads, Tex};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender};

/// What the walls ask of the app
pub struct Calls {
    /// the cursor rested on a waiting app in the wallpaper
    pub seen: Box<dyn Fn(&str) + Send>,
    /// what the hover corners need to know (the app's hover_state, as JSON)
    pub state: Box<dyn Fn() -> Value + Send>,
    /// run a corner's action; the answer is what to say ("quiet for 1 h")
    pub act: Box<dyn Fn(&str) -> Result<String, String> + Send>,
    /// pause or play the music
    pub toggle: Box<dyn Fn() + Send>,
}

/// A question for the app, and which monitor's which visit asked it (`usize::MAX`: nobody, for the marks)
enum Ask {
    State(usize, u32),
    Act(usize, u32, String),
}
enum Answer {
    State(usize, u32, Value),
    Said(usize, u32, Result<String, String>),
}

/// A monitor as a frame sees it: its size in CSS px and its scale
#[derive(Clone, Copy)]
pub struct View {
    pub w: f32,
    pub h: f32,
    pub d: f32,
}

/// What a part needs to make its pictures
pub struct Tools<'a> {
    /// None: the CPU renderer (pictures stay bitmaps)
    pub gpu: Option<&'a Gpu<'a>>,
    pub quads: &'a Quads,
    pub ty: &'a mut Type,
}

/// A picture with its place: the top-left of what it shows (not of its padding), px of the target
pub struct Placed {
    pub tex: Tex,
    pub pad: f32,
    pub w: f32,
    pub h: f32,
}

impl Placed {
    pub fn new(t: &Tools, written: draw::Written) -> Placed {
        Placed { tex: t.quads.tex(t.gpu, &written.bitmap), pad: written.pad, w: written.w, h: written.h }
    }
    pub fn item(&self, x: f32, y: f32, alpha: f32) -> Item<'_> {
        Item::at(&self.tex, x - self.pad, y - self.pad, alpha)
    }
}

/// A soft dark patch behind a box (made again only when the box's size changes)
#[derive(Default)]
pub struct Haze {
    /// the picture, how far its blur reaches past the box, what it was made for, and how much bigger than the text the box is
    made: Option<(Tex, f32, [i32; 4], (f32, f32))>,
}

impl Haze {
    /// For a box w by h px, grown by (gx, gy) on each side
    pub fn fit(&mut self, t: &Tools, w: f32, h: f32, gx: f32, gy: f32, radius: f32, sigma: f32, alpha: f32) {
        let key = [w as i32, h as i32, sigma as i32, (alpha * 100.0) as i32];
        if self.made.as_ref().is_some_and(|m| m.2 == key) {
            return;
        }
        let (bitmap, pad) = draw::haze(w + gx * 2.0, h + gy * 2.0, radius, sigma, alpha);
        self.made = Some((t.quads.tex(t.gpu, &bitmap), pad, key, (gx, gy)));
    }
    /// Behind the box whose top-left is (x, y)
    pub fn item(&self, x: f32, y: f32, w: f32, h: f32, alpha: f32) -> Option<Item<'_>> {
        let (tex, pad, _, (gx, gy)) = self.made.as_ref()?;
        Some(Item { tex, x: x - gx - pad, y: y - gy - pad, w: w + (gx + pad) * 2.0, h: h + (gy + pad) * 2.0, alpha })
    }
}

/// Move `v` towards `to`, getting there in `secs`. True when it moved.
pub fn ease(v: &mut f32, to: f32, dt: f32, secs: f32) -> bool {
    if *v == to {
        return false;
    }
    let step = if secs > 0.0 { dt / secs } else { 1.0 };
    *v = if *v < to { (*v + step).min(to) } else { (*v - step).max(to) };
    true
}

pub fn epoch_ms() -> f64 {
    crate::scenes::clocktime::epoch_ms()
}

fn text_of(v: &Value, key: &str, into: &mut String) {
    if let Some(s) = v.get(key).and_then(|s| s.as_str()) {
        *into = s.to_string();
    }
}
fn flag_of(v: &Value, key: &str, into: &mut bool) {
    if let Some(b) = v.get(key).and_then(|b| b.as_bool()) {
        *into = b;
    }
}
/// Did the app's state change in anything but DeskPet's jobs? (their
/// seconds differ at every look, and only the pet shows them)
fn changed_but_jobs(old: Option<&Value>, new: &Value) -> bool {
    let (Some(old), Some(new)) = (old.and_then(Value::as_object), new.as_object()) else { return true };
    old.len() != new.len() || new.iter().any(|(key, v)| key != "jobs" && old.get(key) != Some(v))
}

/// Settings → clock (extras.rs Clock)
pub struct ClockCfg {
    pub on: bool,
    pub always: bool,
    pub style: String,
    pub corner: String,
    pub colour: String,
    pub fill: String,
    pub size: String,
    pub hours: String,
    /// the day and date under the time
    pub date: bool,
    /// a soft dark patch behind it (the screensaver: it stands on any wallpaper)
    pub haze: bool,
}

/// Settings → corners (hover.rs Hover)
pub struct HoverCfg {
    pub on: bool,
    pub corners: BTreeMap<String, String>,
    pub list_lines: usize,
    pub list_jobs: bool,
    pub hold_ctrl: bool,
    pub cal_range: String,
    pub cal_warn: String,
    pub colour: String,
    pub fade: bool,
    pub haze: String,
    pub unlit: String,
    /// the waiting list's lines say how long ago
    pub list_ago: bool,
    /// the waiting list says how many from each app
    pub list_count: bool,
    /// the waiting list big enough to read from across the room (the screensaver's)
    pub list_big: bool,
}

/// Settings → now playing (nowplaying.rs Prefs)
pub struct MusicCfg {
    pub on: bool,
    pub show: String,
    pub corner: String,
    pub size: String,
    pub rest_to_pause: bool,
}

/// Settings -> jobs -> DeskPet (deskpet.rs Prefs)
pub struct PetCfg {
    pub on: bool,
    /// cat, duck, blob, robot or aftey: the main pet
    pub pet: String,
    pub corner: String,
    /// always, or hover: only while the cursor is in its corner
    pub show: String,
}

/// Everything the parts share
pub struct Shared {
    pub clock: ClockCfg,
    pub hover: HoverCfg,
    pub music: MusicCfg,
    pub pet: PetCfg,
    /// the wallpaper showing and its palette, for "match the wallpaper" colours
    pub wall: String,
    pub tint: String,
    pub oled: bool,
    pub rest: bool,
    /// the screensaver: how much darker everything is (0 = not at all)
    pub dim: f32,
    /// the screensaver: monitors kept black (its "main only")
    pub blank: Vec<bool>,
    /// the screensaver's OLED care: the clock and the list wander round their place
    pub drift: bool,
}

impl Shared {
    /// The corners the clock and the card are in: a hover corner there does nothing
    pub fn taken(&self, corner: &str) -> bool {
        (self.clock.on && self.clock.corner == corner) || (self.music.on && self.music.corner == corner) || (self.pet.on && self.pet.corner == corner)
    }
    /// The showing wallpaper's two colours, top and low (a monitor's big jellyfish may wear a hue of its own)
    pub fn wall_colours(&self, hue: Option<usize>) -> [Rgb; 2] {
        let pair = hue.filter(|_| self.wall == "big-jellyfish").and_then(|h| crate::wallcolours::jelly_hue(&self.tint, h)).unwrap_or_else(|| crate::wallcolours::wall_colours(&self.wall, &self.tint));
        pair.map(|c| c.map(|v| v as f32))
    }
}

use layout::drift;

impl Spot {
    /// How far the screensaver's OLED care has moved what's at `spot`, px
    fn drift_of(&self, spot: &str, d: f32) -> (f32, f32) {
        let i = layout::SPOTS.iter().position(|s| *s == spot);
        i.and_then(|i| self.drifted.get(i)).map_or((0.0, 0.0), |&(x, y)| (x as f32 * d, y as f32 * d))
    }
}

/// One monitor's corners
struct Spot {
    clock: cornerclock::CornerClock,
    corner: corners::Corner,
    /// every corner at once (show_all)
    board: corners::Board,
    card: card::Card,
    pet: pet::Pet,
    /// OLED care's black cover: how dark, and since when the monitor is paused
    dark: f32,
    paused_since: Option<f64>,
    hue: Option<usize>,
    last: f64,
    shift: (i32, i32),
    /// where the screensaver's OLED care has the clock and the list (whole CSS px, by place)
    drifted: Vec<(i32, i32)>,
}

pub struct Overlay {
    quads: Quads,
    ty: Type,
    pub shared: Shared,
    spots: Vec<Spot>,
    music: card::Music,
    ask: Sender<Ask>,
    answers: Receiver<Answer>,
    toggle: Box<dyn Fn() + Send>,
    /// what the app last said (for the marks), and when to look again
    state: Option<Value>,
    look_at: f64,
    /// Settings' corners page arranging: every corner's content at once, still
    show_all: bool,
    /// the screensaver (cover mode): every corner still, and the waiting list kept fresh
    covering: bool,
    /// The cursor is on a desktop icon: the hover corners don't hear it, so
    /// resting on an icon that sits in a corner never runs the corner
    pub on_icon: bool,
}

/// OLED care: the picture wanders this far, slowly (oled.js)
const REACH: f64 = 8.0;
const PERIOD_X: f64 = 1200.0;
const PERIOD_Y: f64 = 1700.0;
const DARK_AFTER: f64 = 60.0;

impl Overlay {
    /// `state`, `act`: asked on a helper thread that lives as long as this does
    /// `gpu`: None for the CPU renderer
    pub fn new(gpu: Option<&Gpu>, format: wgpu::TextureFormat, monitors: usize, state: Box<dyn Fn() -> Value + Send>, act: Box<dyn Fn(&str) -> Result<String, String> + Send>, toggle: Box<dyn Fn() + Send>) -> Overlay {
        let (ask, asked) = std::sync::mpsc::channel::<Ask>();
        let (answer, answers) = std::sync::mpsc::channel::<Answer>();
        // ends by itself when `ask` is dropped
        let _ = std::thread::Builder::new().name("afterglow corners".into()).spawn(move || {
            for a in asked {
                let sent = match a {
                    Ask::State(i, n) => answer.send(Answer::State(i, n, state())),
                    Ask::Act(i, n, action) => answer.send(Answer::Said(i, n, act(&action))),
                };
                if sent.is_err() {
                    break;
                }
            }
        });
        let shared = Shared {
            clock: ClockCfg { on: false, always: false, style: "slant".into(), corner: "top-right".into(), colour: "wallpaper".into(), fill: "gradient".into(), size: "medium".into(), hours: "auto".into(), date: true, haze: false },
            hover: HoverCfg { on: true, corners: BTreeMap::new(), list_lines: 8, list_jobs: true, hold_ctrl: false, cal_range: "two".into(), cal_warn: "mark".into(), colour: "wallpaper".into(), fade: false, haze: "soft".into(), unlit: "faint".into(), list_ago: true, list_count: true, list_big: false },
            music: MusicCfg { on: false, show: "hover".into(), corner: "bottom-right".into(), size: "medium".into(), rest_to_pause: true },
            pet: PetCfg { on: false, pet: "cat".into(), corner: "bottom-right".into(), show: "always".into() },
            wall: String::new(),
            tint: String::new(),
            oled: false,
            rest: false,
            dim: 0.0,
            blank: Vec::new(),
            drift: false,
        };
        let spots = (0..monitors).map(|_| Spot { clock: Default::default(), corner: Default::default(), board: Default::default(), card: Default::default(), pet: Default::default(), dark: 0.0, paused_since: None, hue: None, last: 0.0, shift: (0, 0), drifted: Vec::new() }).collect();
        Overlay { quads: Quads::new(gpu, format), ty: Type::default(), shared, spots, music: Default::default(), ask, answers, toggle, state: None, look_at: 0.6, show_all: false, covering: false, on_icon: false }
    }

    /// Something of the app's changed (the events host.js listens for)
    pub fn event(&mut self, name: &str, v: &Value, now: f64) {
        let s = &mut self.shared;
        match name {
            "clock" => {
                let c = &mut s.clock;
                flag_of(v, "on", &mut c.on);
                flag_of(v, "always", &mut c.always);
                flag_of(v, "date", &mut c.date);
                flag_of(v, "haze", &mut c.haze);
                for (key, into) in [("style", &mut c.style), ("corner", &mut c.corner), ("colour", &mut c.colour), ("fill", &mut c.fill), ("size", &mut c.size), ("hours", &mut c.hours)] {
                    text_of(v, key, into);
                }
                if !crate::scenes::clockstyles::STYLES.contains(&c.style.as_str()) {
                    c.style = "slant".into();
                }
                self.spots.iter_mut().for_each(|sp| sp.clock.reset());
            }
            "hover" => {
                let h = &mut s.hover;
                flag_of(v, "on", &mut h.on);
                flag_of(v, "list_jobs", &mut h.list_jobs);
                flag_of(v, "hold_ctrl", &mut h.hold_ctrl);
                flag_of(v, "fade", &mut h.fade);
                flag_of(v, "list_ago", &mut h.list_ago);
                flag_of(v, "list_count", &mut h.list_count);
                flag_of(v, "list_big", &mut h.list_big);
                for (key, into) in [("cal_range", &mut h.cal_range), ("cal_warn", &mut h.cal_warn), ("colour", &mut h.colour), ("haze", &mut h.haze), ("unlit", &mut h.unlit)] {
                    text_of(v, key, into);
                }
                if let Some(n) = v.get("list_lines").and_then(|n| n.as_u64()) {
                    h.list_lines = n as usize;
                }
                if let Some(map) = v.get("corners").and_then(|c| c.as_object()) {
                    h.corners = map.iter().filter_map(|(k, a)| Some((k.clone(), a.as_str()?.to_string()))).collect();
                }
                self.spots.iter_mut().for_each(|sp| sp.corner.configure());
                self.look_at = now;
            }
            "nowplaying-prefs" => {
                let m = &mut s.music;
                let size = m.size.clone();
                flag_of(v, "on", &mut m.on);
                flag_of(v, "rest_to_pause", &mut m.rest_to_pause);
                for (key, into) in [("show", &mut m.show), ("corner", &mut m.corner), ("size", &mut m.size)] {
                    text_of(v, key, into);
                }
                if size != m.size {
                    self.music.resize(&self.shared.music.size, now);
                }
                self.spots.iter_mut().for_each(|sp| sp.card.stale());
            }
            "nowplaying" => {
                self.music.set_track(v, &self.shared.music, now);
                self.spots.iter_mut().for_each(|sp| sp.card.stale());
            }
            "deskpet" => {
                let p = &mut s.pet;
                flag_of(v, "on", &mut p.on);
                for (key, into) in [("pet", &mut p.pet), ("corner", &mut p.corner), ("show", &mut p.show)] {
                    text_of(v, key, into);
                }
                self.spots.iter_mut().for_each(|sp| sp.pet.repaint());
                self.look_at = now;
            }
            // a click on the bare desktop (the walls take no mouse events: the app's
            // cursor loop saw it). On a pet: the app brings its job's terminal forward.
            "click" => {
                let spot = v["monitor"].as_u64().and_then(|i| self.spots.get(i as usize)).filter(|_| !self.show_all);
                if let (Some(sp), Some(x), Some(y)) = (spot, v["x"].as_f64(), v["y"].as_f64()) {
                    if let Some(id) = sp.pet.clicked((x as f32, y as f32)) {
                        let _ = self.ask.send(Ask::Act(usize::MAX, 0, format!("job-open:{id}")));
                    }
                }
            }
            "oled" => {
                flag_of(v, "on", &mut s.oled);
                flag_of(v, "rest", &mut s.rest);
            }
            // the screensaver (cover mode): its corners are still pictures (no
            // cursor), how dim it is, and which monitors stay black
            "cover" => {
                if let Some(d) = v.get("dim").and_then(|d| d.as_f64()) {
                    s.dim = (d as f32).clamp(0.0, 0.9);
                }
                if let Some(b) = v.get("blank").and_then(|b| b.as_array()) {
                    s.blank = b.iter().map(|x| x.as_bool().unwrap_or(false)).collect();
                }
                flag_of(v, "drift", &mut s.drift);
                if let Some(on) = v.get("on").and_then(|o| o.as_bool()) {
                    // new windows over a screen that's black already (put up again
                    // for other monitors) start black: no flash of the picture
                    if on && !self.covering {
                        for (i, sp) in self.spots.iter_mut().enumerate() {
                            if (s.oled && s.rest) || s.blank.get(i).copied().unwrap_or(false) {
                                sp.dark = 1.0;
                            }
                        }
                    }
                    (self.show_all, self.covering) = (on, on);
                    self.look_at = now;
                    self.spots.iter_mut().for_each(|sp| sp.corner.configure());
                }
            }
            _ => {}
        }
    }

    /// Show what every corner holds at once, still, and no corner reacts to
    /// the cursor (Settings' corners page while arranging, WS5-4)
    pub fn show_all(&mut self, on: bool) {
        self.show_all = on;
        self.spots.iter_mut().for_each(|sp| sp.corner.configure());
    }

    /// What the corners know (the app's hover_state), given rather than asked
    /// for (Settings' corners page gives its own sample when there's nothing)
    pub fn set_state(&mut self, v: Value) {
        self.state = Some(v);
        self.spots.iter_mut().for_each(|sp| sp.corner.marks_stale());
    }

    /// Another wallpaper (or palette) is showing
    pub fn set_wall(&mut self, wall: &str, tint: &str) {
        self.shared.wall = wall.to_string();
        self.shared.tint = tint.to_string();
        for sp in &mut self.spots {
            sp.hue = None;
            sp.clock.repaint();
            sp.corner.repaint();
            sp.pet.repaint();
        }
    }

    /// The big jellyfish's own hue on a monitor
    pub fn set_hue(&mut self, i: usize, hue: Option<usize>) {
        let Some(sp) = self.spots.get_mut(i) else { return };
        if sp.hue != hue {
            sp.hue = hue;
            sp.clock.repaint();
            sp.corner.repaint();
        }
    }

    /// Is there anything to draw or watch for at all? (when not, a wallpaper is drawn straight to the screen)
    pub fn active(&self) -> bool {
        let s = &self.shared;
        s.oled || s.dim > 0.0 || s.blank.iter().any(|&b| b) || s.pet.on || (s.hover.on && ((s.clock.on && s.wall != "clock") || s.music.on || !s.hover.corners.is_empty()))
    }

    pub fn oled(&self) -> bool {
        self.shared.oled
    }

    /// Where OLED care has the picture now: whole CSS px from its place
    pub fn shift(&self) -> (i32, i32) {
        if !self.shared.oled {
            return (0, 0);
        }
        let seconds = epoch_ms() / 1000.0;
        let at = |period: f64| (REACH * (std::f64::consts::TAU * seconds / period).sin()).round() as i32;
        (at(PERIOD_X), at(PERIOD_Y))
    }

    /// Once a frame, before the monitors: the app's answers, the marks' look, the cover's own motion
    pub fn tick(&mut self, now: f64) {
        while let Ok(answer) = self.answers.try_recv() {
            match answer {
                Answer::State(i, n, value) => {
                    if let Some(sp) = self.spots.get_mut(i) {
                        sp.corner.answered(n, &value, i, &self.shared, now);
                    }
                    // DeskPet asks every second: the marks are made again only when
                    // something they show changed, or a paused monitor would be
                    // drawn again each time
                    if changed_but_jobs(self.state.as_ref(), &value) {
                        self.spots.iter_mut().for_each(|sp| sp.corner.marks_stale());
                    }
                    self.state = Some(value);
                }
                Answer::Said(i, n, said) => {
                    if let Some(sp) = self.spots.get_mut(i) {
                        sp.corner.said(n, said, now);
                    }
                    self.look_at = now; // the mark follows (quiet on, paused ...)
                }
            }
        }
        // what's left on (quiet, paused, keeping awake) is looked at every 5 s while a corner could show it
        if now >= self.look_at {
            let h = &self.shared.hover;
            let marks = h.on && h.corners.values().any(|a| corners::has_mark(a));
            let pet = self.shared.pet.on;
            // the screensaver's waiting list is always up: it follows what's waiting
            let listing = self.covering && h.on && h.corners.values().any(|a| a == "list" || a == "calendar");
            if pet || marks || listing {
                let _ = self.ask.send(Ask::State(usize::MAX, 0));
            }
            // DeskPet follows jobs closely while it shows; hidden (show on hover) it can wait, like the marks
            let close = (pet && self.spots.iter().any(|sp| sp.pet.live())) || listing;
            self.look_at = now + if close { 1.0 } else { 5.0 };
        }
        self.music.tick(now);
    }

    /// One monitor's frame: move everything along. True when its picture changed
    /// (a paused monitor is drawn again only then).
    pub fn frame(&mut self, gpu: Option<&Gpu>, i: usize, view: View, cursor: Option<(f32, f32)>, ctrl: bool, paused: bool, now: f64) -> bool {
        let shift = self.shift();
        let Some(sp) = self.spots.get_mut(i) else { return false };
        let dt = ((now - sp.last) as f32).clamp(0.0, 0.25);
        sp.last = now;
        let s = &self.shared;
        let mut tools = Tools { gpu, quads: &self.quads, ty: &mut self.ty };
        let mut changed = shift != sp.shift;
        sp.shift = shift;
        let mut drifted: Vec<(i32, i32)> = if s.drift { layout::SPOTS.iter().map(|spot| drift(spot, view, epoch_ms() / 1000.0)).collect() } else { Vec::new() };
        // the clock and the list wander apart: where they'd meet, both wander less
        let at = |spot: &str| layout::SPOTS.iter().position(|x| *x == spot);
        if let (false, Some(c), Some(l), Some(i), Some(j)) = (drifted.is_empty(), sp.clock.place(), sp.board.place(), at(&s.clock.corner), sp.board.spot().and_then(at)) {
            if i != j {
                let k = layout::keep_apart(c, drifted[i], l, drifted[j], view.d, 16.0 * view.d);
                for n in [i, j] {
                    drifted[n] = ((drifted[n].0 as f32 * k).round() as i32, (drifted[n].1 as f32 * k).round() as i32);
                }
            }
        }
        changed |= drifted != sp.drifted;
        sp.drifted = drifted;

        // OLED care's cover: dark while resting, or after a minute paused; lifts as soon as the wallpaper runs
        if paused {
            sp.paused_since.get_or_insert(now);
        } else {
            sp.paused_since = None;
        }
        let blank = s.blank.get(i).copied().unwrap_or(false);
        let dark = blank || (s.oled && (s.rest || sp.paused_since.is_some_and(|since| now - since >= DARK_AFTER)));
        changed |= ease(&mut sp.dark, if dark { 1.0 } else { 0.0 }, dt, if dark { 2.0 } else { 0.6 });

        let colours = s.wall_colours(sp.hue);
        // On a desktop icon the cursor is the icon's, not the corner's: the
        // clock, the corners, the pet and the music card don't hear it there
        // (resting on an icon used to fill the card's pause ring).
        let cursor = if self.on_icon { None } else { cursor };
        changed |= sp.clock.frame(&mut tools, s, view, cursor, paused, now, dt, colours);
        let (all, state) = (self.show_all, self.state.as_ref());
        let asks = sp.corner.frame(&mut tools, s, view, if all { None } else { cursor }, ctrl, paused, now, dt, colours, if all { None } else { state });
        changed |= if all { sp.board.frame(&mut tools, s, view, colours, state) } else { sp.board.clear() };
        changed |= asks.changed;
        for a in asks.ask {
            let _ = self.ask.send(match a {
                corners::Wants::State(n) => Ask::State(i, n),
                corners::Wants::Act(n, action) => Ask::Act(i, n, action),
            });
        }
        let was = sp.pet.live();
        let pet = sp.pet.frame(&mut tools, s, view, state, if all { None } else { cursor }, paused, now, dt, colours);
        changed |= pet.changed;
        if !was && sp.pet.live() {
            self.look_at = now; // it's coming into view: what it shows should be fresh
        }
        let card = sp.card.frame(&mut tools, s, &self.music, view, cursor, now, dt);
        changed |= card.changed;
        if card.toggle {
            (self.toggle)();
        }
        changed
    }

    /// Lay a monitor's corners into its frame. `picture`: the wallpaper as a
    /// picture, laid first (shifted by OLED care) onto black; without one the
    /// wallpaper is already in `target`.
    pub fn paint(&self, gpu: &Gpu, target: &wgpu::TextureView, i: usize, view: View, picture: Option<&Tex>) {
        let Some(sp) = self.spots.get(i) else { return };
        let (w, h) = ((view.w * view.d).round(), (view.h * view.d).round());
        let mut items: Vec<Item> = Vec::new();
        let move_by = (sp.shift.0 as f32 * view.d, sp.shift.1 as f32 * view.d);
        if sp.dark < 1.0 {
            if let Some(p) = picture {
                items.push(Item { tex: p, x: move_by.0.round(), y: move_by.1.round(), w, h, alpha: 1.0 });
            }
            // (the clock wanders with the picture; the rest stays put, as on the web)
            let by = |spot: &str| sp.drift_of(spot, view.d);
            // the screensaver's "dim" darkens the wallpaper, not what's on it
            if self.shared.dim > 0.0 {
                items.push(Item { tex: &self.quads.black, x: 0.0, y: 0.0, w, h, alpha: self.shared.dim });
            }
            let c = by(&self.shared.clock.corner);
            sp.clock.items(&mut items, (move_by.0 + c.0, move_by.1 + c.1));
            sp.card.items(&mut items);
            sp.pet.items(&mut items);
            sp.corner.items(&mut items);
            sp.board.items(&mut items, by);
        }
        if sp.dark > 0.0 {
            items.push(Item { tex: &self.quads.black, x: 0.0, y: 0.0, w, h, alpha: sp.dark });
        }
        if picture.is_some() || !items.is_empty() {
            self.quads.draw(gpu, target, w, h, picture.is_some(), &items);
        }
    }

    /// Where the clock and the waiting list are on monitor `i`, while every
    /// corner shows at once (the screensaver): x, y, width, height in px
    pub fn places(&self, i: usize) -> [Option<[f32; 4]>; 2] {
        self.spots.get(i).map_or([None, None], |sp| [sp.clock.place(), sp.board.place()])
    }

    /// A texture the wallpaper can be drawn into, to be laid into frames by `paint`
    pub fn canvas(&self, gpu: &Gpu, format: wgpu::TextureFormat, w: u32, h: u32) -> (wgpu::TextureView, Tex) {
        self.quads.canvas(gpu, format, w, h)
    }
}

impl Overlay {
    /// The CPU renderer's `paint`: the monitor's frame is the wallpaper's
    /// `picture` (moved by OLED care, onto black) with the corners laid over it
    pub fn paint_cpu(&self, out: &mut Frame, i: usize, view: View, picture: &Frame) {
        let Some(sp) = self.spots.get(i) else { return };
        let (w, h) = (out.w as f32, out.h as f32);
        let (dx, dy) = ((sp.shift.0 as f32 * view.d).round() as i64, (sp.shift.1 as f32 * view.d).round() as i64);
        if sp.dark >= 1.0 {
            out.clear();
        } else if dx == 0 && dy == 0 && picture.w == out.w && picture.h == out.h {
            out.px.copy_from_slice(&picture.px);
        } else {
            // the picture moved by (dx, dy), black where it moved away
            out.clear();
            for y in 0..out.h as i64 {
                let sy = y - dy;
                if sy < 0 || sy >= picture.h as i64 {
                    continue;
                }
                for x in 0..out.w as i64 {
                    let sx = x - dx;
                    if sx >= 0 && sx < picture.w as i64 {
                        out.px[y as usize * out.w + x as usize] = picture.px[sy as usize * picture.w + sx as usize];
                    }
                }
            }
        }
        let mut items: Vec<Item> = Vec::new();
        let move_by = (sp.shift.0 as f32 * view.d, sp.shift.1 as f32 * view.d);
        if sp.dark < 1.0 {
            // (the clock wanders with the picture; the rest stays put, as on the web)
            let by = |spot: &str| sp.drift_of(spot, view.d);
            // the screensaver's "dim" darkens the wallpaper, not what's on it
            if self.shared.dim > 0.0 {
                items.push(Item { tex: &self.quads.black, x: 0.0, y: 0.0, w, h, alpha: self.shared.dim });
            }
            let c = by(&self.shared.clock.corner);
            sp.clock.items(&mut items, (move_by.0 + c.0, move_by.1 + c.1));
            sp.card.items(&mut items);
            sp.pet.items(&mut items);
            sp.corner.items(&mut items);
            sp.board.items(&mut items, by);
        }
        if sp.dark > 0.0 && sp.dark < 1.0 {
            items.push(Item { tex: &self.quads.black, x: 0.0, y: 0.0, w, h, alpha: sp.dark });
        }
        self.quads.draw_cpu(out, &items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_jobs_changing_is_no_change_for_the_marks() {
        let a = json!({ "quiet": false, "waiting": 2, "jobs": [{ "name": "build", "state": "running", "secs": 4 }] });
        let later = json!({ "quiet": false, "waiting": 2, "jobs": [{ "name": "build", "state": "running", "secs": 5 }] });
        let quiet = json!({ "quiet": true, "waiting": 2, "jobs": [] });
        assert!(!changed_but_jobs(Some(&a), &later));
        assert!(changed_but_jobs(Some(&a), &quiet));
        // the first answer, and one with a key more, count as changed
        assert!(changed_but_jobs(None, &a));
        assert!(changed_but_jobs(Some(&a), &json!({ "quiet": false, "waiting": 2, "jobs": [], "paused": true })));
    }

    /// DeskPet types and blinks, but not on a paused monitor (behind
    /// windows, or paused by you): that one is drawn again only when a job
    /// changes
    #[test]
    fn a_paused_monitor_is_not_drawn_again_for_the_pets_blinking() {
        let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(|| json!({})), Box::new(|a| Ok(a.to_string())), Box::new(|| {}));
        o.event("deskpet", &json!({ "on": true, "pet": "cat", "corner": "bottom-right" }), 0.0);
        let jobs = |state: &str| json!({ "waiting": 0, "quiet": false, "jobs": [{ "name": "build", "state": state, "secs": 3, "ran": 0 }] });
        o.set_state(jobs("running"));
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let draws = |o: &mut Overlay, from: f64, paused: bool| (1..=20).filter(|k| o.frame(None, 0, view, None, false, paused, from + *k as f64 * 0.1)).count();
        assert!(o.frame(None, 0, view, None, false, false, 10.0), "no pet drawn");
        // running: it types, a new frame every 0.38 s
        assert!(draws(&mut o, 10.0, false) >= 4, "the pet doesn't move");
        // paused: the pose holds for as long as nothing changes
        assert_eq!(draws(&mut o, 12.0, true), 0, "a paused monitor was drawn again");
        // a job that needs you still shows, once
        o.set_state(jobs("needs"));
        assert!(o.frame(None, 0, view, None, false, true, 14.1), "the change didn't show");
        assert_eq!(draws(&mut o, 14.1, true), 0);
        // and it moves again when the monitor shows
        assert!(draws(&mut o, 16.1, false) >= 2);
    }

    fn pet_overlay(show: &str, heard: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> Overlay {
        let act = Box::new(move |a: &str| {
            heard.lock().unwrap().push(a.to_string());
            Ok(String::new())
        });
        let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(|| json!({})), act, Box::new(|| {}));
        o.event("deskpet", &json!({ "on": true, "pet": "aftey", "corner": "bottom-right", "show": show }), 0.0);
        o.set_state(json!({ "waiting": 3, "quiet": false, "list": [
            { "source": "whatsapp", "name": "WhatsApp", "colour": "#25d366", "kind": "", "at": 0 },
        ], "jobs": [
            { "id": "a1", "name": "deploy", "state": "done", "secs": 60, "ran": 300 },
            { "id": "b2", "name": "lint", "state": "failed", "secs": 90, "ran": 20 },
            { "id": "c3", "name": "build", "state": "running", "secs": 60, "ran": 0 },
        ] }));
        o
    }

    /// Hovering on the pet only looks: however long the cursor rests there,
    /// no job or app is marked seen (people hover to check on running work)
    #[test]
    fn resting_the_cursor_on_the_pet_marks_nothing_seen() {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut o = pet_overlay("always", heard.clone());
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let mut run = |from: f64, secs: f64, cursor: Option<(f32, f32)>| (1..=(secs * 10.0) as u32).filter(|k| o.frame(None, 0, view, cursor, false, false, from + *k as f64 * 0.1)).count();
        run(10.0, 1.0, None);
        let on = (560.0, 250.0); // bottom right: 36 px in from the side, 72 up from the bottom
        assert!(run(11.0, 5.0, Some(on)) >= 1, "the list didn't open");
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(heard.lock().unwrap().is_empty(), "hovering marked something seen: {:?}", heard.lock().unwrap());
    }

    /// The music card's cover: resting on it pauses or plays, but not while
    /// the cursor is on a desktop icon there
    #[test]
    fn the_music_card_does_not_hear_the_cursor_on_a_desktop_icon() {
        let toggled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = toggled.clone();
        let toggle = Box::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(|| json!({})), Box::new(|_: &str| Ok(String::new())), toggle);
        o.event("nowplaying-prefs", &json!({ "on": true, "show": "always", "corner": "top-left", "size": "medium", "rest_to_pause": true }), 0.0);
        o.event("nowplaying", &json!({ "player_name": "Spotify", "title": "a song", "artist": "someone", "playing": true, "position_ms": 10000.0, "length_ms": 200000.0, "at": 0.0 }), 0.0);
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let run = |o: &mut Overlay, from: f64, secs: f64, at: Option<(f32, f32)>| {
            for k in 1..=(secs * 20.0) as u32 {
                o.frame(None, 0, view, at, false, false, from + k as f64 * 0.05);
            }
        };
        run(&mut o, 0.0, 2.0, None);
        let cover = Some((70.0, 70.0)); // just inside the cover, from the top-left corner
        o.on_icon = true;
        run(&mut o, 2.0, 4.0, cover);
        assert_eq!(toggled.load(std::sync::atomic::Ordering::SeqCst), 0, "the card paused with the cursor on an icon");
        o.on_icon = false;
        run(&mut o, 6.0, 4.0, cover);
        assert_eq!(toggled.load(std::sync::atomic::Ordering::SeqCst), 1, "resting on the cover off an icon should still pause");
    }

    /// Resting in a corner runs its action, but not while the cursor is on
    /// a desktop icon there; off the icon the corner works as before
    #[test]
    fn a_corner_does_not_hear_the_cursor_on_a_desktop_icon() {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let said = heard.clone();
        let act = Box::new(move |a: &str| {
            said.lock().unwrap().push(a.to_string());
            Ok(String::new())
        });
        let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(|| json!({})), act, Box::new(|| {}));
        o.event("hover", &json!({ "on": true, "corners": { "top-left": "pause" } }), 0.0);
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let rest = |o: &mut Overlay, from: f64, secs: f64, at: Option<(f32, f32)>| {
            for k in 1..=(secs * 20.0) as u32 {
                let now = from + k as f64 * 0.05;
                o.tick(now); // the app's answers (asked on another thread)
                o.frame(None, 0, view, at, false, false, now);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let corner = Some((40.0, 40.0));
        o.on_icon = true;
        rest(&mut o, 10.0, 4.0, corner);
        assert!(heard.lock().unwrap().is_empty(), "the corner ran with the cursor on an icon");
        // the cursor moves off the icon, still in the corner
        o.on_icon = false;
        rest(&mut o, 14.0, 4.0, corner);
        assert_eq!(*heard.lock().unwrap(), vec!["pause"]);
        // back on the icon after leaving the corner: nothing more
        rest(&mut o, 18.0, 1.0, None);
        o.on_icon = true;
        rest(&mut o, 19.0, 4.0, corner);
        assert_eq!(heard.lock().unwrap().len(), 1);
    }

    /// The screensaver put up again while it's black (a monitor came or went)
    /// is black from its first frame; one that goes black later fades to it.
    #[test]
    fn the_screensaver_starts_black_where_the_screen_already_was() {
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let new = || Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 2, Box::new(|| json!({})), Box::new(|_| Ok(String::new())), Box::new(|| {}));
        let cover = |blank: [bool; 2]| json!({ "on": true, "dim": 0.0, "blank": blank });
        let mut o = new();
        o.event("oled", &json!({ "on": true, "rest": true }), 0.0);
        o.event("cover", &cover([true, true]), 0.0);
        o.frame(None, 0, view, None, false, true, 0.1);
        assert_eq!(o.spots[0].dark, 1.0);
        // the main monitor only: the other one is black from the start
        let mut o = new();
        o.event("oled", &json!({ "on": true, "rest": false }), 0.0);
        o.event("cover", &cover([false, true]), 0.0);
        assert_eq!((o.spots[0].dark, o.spots[1].dark), (0.0, 1.0));
        // going black while it runs fades
        o.frame(None, 0, view, None, false, false, 0.1);
        o.event("oled", &json!({ "on": true, "rest": true }), 0.2);
        o.event("cover", &cover([true, true]), 0.2);
        o.frame(None, 0, view, None, false, false, 0.3);
        assert!(o.spots[0].dark > 0.0 && o.spots[0].dark < 0.5);
    }

    /// The waiting list stays up while the cursor rests in its corner, even
    /// when the cursor drops out for a moment again and again (macOS: the
    /// list in the bottom-right corner showed and went every half second),
    /// and while the cursor is on the list itself; it goes once the cursor
    /// has really left
    #[test]
    fn the_waiting_list_stays_while_the_cursor_rests_in_its_corner() {
        let state = || json!({ "waiting": 1, "quiet": false, "reasons": [null], "list": [{ "source": "slack", "name": "Slack workspace", "colour": "#e01e5a", "kind": "", "count": 1, "at": 0 }], "jobs": [] });
        let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(state), Box::new(|a: &str| Ok(a.to_string())), Box::new(|| {}));
        o.event("hover", &json!({ "on": true, "corners": { "bottom-right": "list" } }), 0.0);
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        // one frame every 50 ms; how many of them showed the list
        let rest = |o: &mut Overlay, from: f64, secs: f64, at: &dyn Fn(f64) -> Option<(f32, f32)>| {
            let mut shown = 0;
            let n = (secs * 20.0) as u32;
            for k in 1..=n {
                let now = from + k as f64 * 0.05;
                o.tick(now);
                o.frame(None, 0, view, at(now), false, false, now);
                shown += o.spots[0].corner.showing() as u32;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            (shown, n)
        };
        let corner = Some((630.0, 350.0));
        let (shown, _) = rest(&mut o, 10.0, 2.0, &|_| corner);
        assert!(shown > 0, "the list never opened");
        // the cursor drops out for a quarter second every half second
        let (shown, n) = rest(&mut o, 12.0, 4.0, &|now| if now.fract() % 0.5 < 0.25 { None } else { corner });
        assert_eq!(shown, n, "the list went while the cursor rested in its corner");
        // the cursor on the list itself, left of the corner's zone (it starts 110 in; the list is wider)
        let (shown, n) = rest(&mut o, 16.0, 2.0, &|_| Some((480.0, 280.0)));
        assert_eq!(shown, n, "the list went with the cursor on it");
        // gone for good: the list goes
        let (shown, n) = rest(&mut o, 18.0, 2.0, &|_| None);
        assert!(shown < n / 2, "the list stayed after the cursor left");
        assert!(!o.spots[0].corner.showing());
    }

    /// An empty list ("[ nothing waiting ]", one line) keeps the cursor
    /// resting by it as a list with a few entries does: on a 1440 x 900
    /// screen a three-entry list in the bottom-right corner covers x 1232 to
    /// 1404, y 750 to 828; the empty one only 1255 to 1404, 808 to 828
    #[test]
    fn an_empty_list_keeps_the_area_of_a_list_with_entries() {
        let three = json!([
            { "source": "slack", "name": "Slack", "colour": "#e01e5a", "kind": "", "count": 1, "at": 0 },
            { "source": "whatsapp", "name": "WhatsApp", "colour": "#25d366", "kind": "", "count": 3, "at": 0 },
            { "source": "gmail", "name": "Gmail", "colour": "#ea4335", "kind": "", "count": 12, "at": 0 },
        ]);
        for list in [json!([]), three] {
            let entries = list.as_array().unwrap().len();
            let mut o = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(move || json!({ "waiting": entries, "quiet": false, "reasons": [null], "list": list, "jobs": [] })), Box::new(|a: &str| Ok(a.to_string())), Box::new(|| {}));
            o.event("hover", &json!({ "on": true, "corners": { "bottom-right": "list" } }), 0.0);
            let view = View { w: 1440.0, h: 900.0, d: 1.0 };
            let rest = |o: &mut Overlay, from: f64, secs: f64, at: (f32, f32)| {
                let mut shown = 0;
                let n = (secs * 20.0) as u32;
                for k in 1..=n {
                    let now = from + k as f64 * 0.05;
                    o.tick(now);
                    o.frame(None, 0, view, Some(at), false, false, now);
                    shown += o.spots[0].corner.showing() as u32;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                (shown, n)
            };
            assert!(rest(&mut o, 10.0, 2.0, (1430.0, 890.0)).0 > 0, "{entries}: the list never opened");
            // up and left of the empty line, outside the corner's own zone (x from 1330, y from 760)
            let (shown, n) = rest(&mut o, 12.0, 2.0, (1240.0, 765.0));
            assert_eq!(shown, n, "{entries}: the list went with the cursor by it");
            // past that box: it goes
            let (shown, n) = rest(&mut o, 14.0, 2.0, (1150.0, 700.0));
            assert!(shown < n / 2, "{entries}: the list stayed with the cursor away from it");
        }
    }

    /// A click on a pet asks the app to open that pet's job; a click
    /// anywhere else, or on a pet with no job, asks nothing
    #[test]
    fn a_click_on_a_pet_opens_its_job() {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut o = pet_overlay("always", heard.clone());
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        for k in 1..=10 {
            o.frame(None, 0, view, None, false, false, 10.0 + k as f64 * 0.1);
        }
        let click = |o: &mut Overlay, x: f32, y: f32| o.event("click", &json!({ "monitor": 0, "x": x, "y": y }), 11.0);
        click(&mut o, 100.0, 100.0);
        // three pets end 36 px in from the right: the last is the running build
        click(&mut o, 560.0, 250.0);
        click(&mut o, 1.0e6, 250.0);
        o.event("click", &json!({ "monitor": 7, "x": 560.0, "y": 250.0 }), 11.0);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(*heard.lock().unwrap(), vec!["job-open:c3"]);
    }

    /// Show on hover: nothing until the cursor has been in the pet's corner
    /// for half a second; gone a second after it leaves
    #[test]
    fn shown_on_hover_the_pet_comes_and_goes_with_the_cursor() {
        let mut o = pet_overlay("hover", Default::default());
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let run = |o: &mut Overlay, from: f64, secs: f64, cursor: Option<(f32, f32)>| (1..=(secs * 10.0) as u32).filter(|k| o.frame(None, 0, view, cursor, false, false, from + *k as f64 * 0.1)).count();
        assert_eq!(run(&mut o, 10.0, 2.0, None), 0, "drawn with no cursor");
        assert_eq!(run(&mut o, 12.0, 2.0, Some((100.0, 100.0))), 0, "drawn with the cursor elsewhere");
        assert!(!o.spots[0].pet.live());
        assert!(run(&mut o, 14.0, 1.5, Some((620.0, 340.0))) >= 3, "it didn't come");
        assert!(o.spots[0].pet.live());
        run(&mut o, 15.5, 3.0, None);
        assert!(!o.spots[0].pet.live(), "it didn't go");
        assert_eq!(run(&mut o, 18.5, 2.0, None), 0);
    }

    /// Show on hover: a job with news (the app says which) wakes the pet with
    /// no cursor near, and it goes again once the news is over
    #[test]
    fn shown_on_hover_the_pet_wakes_for_a_job_with_news() {
        let mut o = pet_overlay("hover", Default::default());
        let view = View { w: 640.0, h: 360.0, d: 1.0 };
        let run = |o: &mut Overlay, from: f64, secs: f64| (1..=(secs * 10.0) as u32).filter(|k| o.frame(None, 0, view, None, false, false, from + *k as f64 * 0.1)).count();
        assert_eq!(run(&mut o, 10.0, 2.0), 0);
        let jobs = |wake: bool| json!({ "waiting": 0, "quiet": false, "jobs": [{ "id": "c3", "name": "build", "state": "needs", "secs": 5, "ran": 0, "wake": wake }] });
        o.set_state(jobs(true));
        assert!(run(&mut o, 12.0, 1.5) >= 3, "it didn't wake");
        assert!(o.spots[0].pet.live());
        // seen: still needs you, but no news
        o.set_state(jobs(false));
        run(&mut o, 13.5, 3.0);
        assert!(!o.spots[0].pet.live(), "it didn't go back");
    }
}
