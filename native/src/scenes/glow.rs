//! The glow renderer's wallpapers: shimmer and pond (src/wallpapers/shimmer.js,
//! pond.js). A light pass works out every cell's light into three cell-sized
//! textures; the screen pass (glow.wgsl) draws the wash, the points' bloom and
//! the characters. Here: the numbers those shaders read each frame.

use super::{Device, Look, Opts, Out, Painter, Target};
use crate::cpu::Frame;
use crate::gpu::{CELLS, Dims, FontSize, Gpu, Layers, PassSpec};
use crate::noise::{hash3, smooth};
use std::collections::HashMap;
use std::f64::consts::TAU;

mod cpu;
mod undersea;
pub use undersea::{undersea, undersea_cpu};

// ---- the water (shimmer.js) ----
const NW: usize = 12;
const NSWELL: usize = 5;
const LAM: [f64; NW] = [9.0, 5.9, 3.3, 2.1, 1.27, 0.83, 0.61, 0.47, 0.36, 0.29, 0.23, 0.18]; // wavelengths
const TH: [f64; NW] = [-0.15, 0.25, -0.42, 0.1, 0.5, 0.9, -1.3, 2.4, -0.4, 1.9, -2.6, 0.3]; // directions
const ST: [f64; NW] = [0.1, 0.1, 0.09, 0.08, 0.07, 0.075, 0.075, 0.07, 0.07, 0.065, 0.065, 0.06]; // steepness
const CAMH: f32 = 6.0;
const FOV: f32 = 0.808;
const MAX_LAMPS: usize = 8;
/// where waiting apps sit, as shares of the screen: in the darker water, clear of the left fifth
const SPOTS: [[f32; 2]; 8] = [[0.36, 0.66], [0.8, 0.7], [0.56, 0.82], [0.26, 0.5], [0.9, 0.52], [0.68, 0.8], [0.44, 0.48], [0.72, 0.56]];

/// The waves' tables as WGSL constants; `steep` scales their steepness
fn wave_tables(steep: f64) -> String {
    let arr = |name: &str, f: &dyn Fn(usize) -> f64| format!("const {name} = array<f32, 12>({});\n", (0..NW).map(|i| format!("{:.6}", f(i))).collect::<Vec<_>>().join(", "));
    [
        arr("LAM", &|i| LAM[i]),
        arr("KK", &|i| TAU / LAM[i]),
        arr("DX", &|i| TH[i].sin()),
        arr("DY", &|i| -TH[i].cos()),
        arr("ST", &|i| ST[i] * steep),
        arr("PX", &|i| (i as f64 * 2.4).cos()),
        arr("PY", &|i| (i as f64 * 2.4).sin()),
    ]
    .concat()
}

/// Each wave's phase at scene time `t`, wrapped here in double precision (the
/// GPU's floats would lose it after an hour), three vec4
fn phases(t: f64, x: &mut [[f32; 4]]) {
    for i in 0..NW {
        let om = (9.8 * TAU / LAM[i]).sqrt() * if i < NSWELL { 0.45 } else { 0.3 };
        x[i / 4][i % 4] = ((om * t) % TAU) as f32;
    }
}

/// A point on the screen (CSS px) -> the water under it, and back
fn to_water(d: &Dims, x: f32, y: f32) -> (f32, f32) {
    let (px, py) = ((x - 0.5 * d.w) / d.h, -(y - 0.5 * d.h) / d.h);
    let th = CAMH / (0.7071 - py * FOV * 0.7071);
    (px * FOV * th, (0.7071 + py * FOV * 0.7071) * th)
}
fn to_screen(d: &Dims, x: f32, z: f32) -> (f32, f32) {
    let a = 0.7071 * (z - CAMH) / (z + CAMH);
    ((x * (0.7071 + a)) / (z * FOV) * d.h + 0.5 * d.w, 0.5 * d.h - a / (FOV * 0.7071) * d.h)
}

/// palettes.js SHIMMER: the water's colour, the light's
fn palette(opts: &Opts) -> ([f32; 3], [f32; 3]) {
    match opts.get("tint").map(String::as_str) {
        Some("warm") => ([0.3, 0.13, 0.08], [1.0, 0.74, 0.38]),
        Some("cool") => ([0.09, 0.15, 0.32], [0.82, 0.9, 1.0]),
        Some("grey") => ([0.15, 0.16, 0.18], [0.95, 0.96, 0.98]),
        Some("green") => ([0.04, 0.28, 0.17], [0.49, 1.0, 0.75]),
        _ => ([0.05, 0.3, 0.4], [1.0, 0.94, 0.8]),
    }
}

const PASSES: &[PassSpec] = &[
    PassSpec { entry: "fs_light", uniform: true, out: &[0, 1, 2], ins: &[], atlas: None, sampler: None },
    PassSpec { entry: "fs_screen", uniform: true, out: &[], ins: &[(1, 0), (2, 1), (3, 2)], atlas: Some(4), sampler: Some(5) },
];
const X_LEN: usize = 160;

/// the glow family's characters: about 110 rows a screen
const SIZE: FontSize = FontSize { rows: 110.0, min: 6.0, max: 11.0, line: 1.02 };
/// no - or = in the ramp: rows of them read as scanlines
const RAMP: &str = ".:;+*#@";

/// How a glow wallpaper gets drawn: by its shaders on the graphics card, or by glow/cpu.rs
enum Draws {
    Gpu(Layers),
    Cpu(Box<cpu::GlowCpu>),
}

/// What a frame worked out: the numbers the shaders read, and the waiting app under the cursor
struct Drawn {
    t: f32,
    flash: f32,
    n: f32,
    x: Vec<[f32; 4]>,
    hit: Option<String>,
}

impl Draws {
    /// Draw a worked-out frame wherever it goes; returns the waiting app under the cursor
    fn draw(&mut self, out: Out, f: Drawn) -> Option<String> {
        match (self, out) {
            (Draws::Gpu(layers), Out::Gpu(gpu, target)) => layers.draw(gpu, target, f.t, f.flash, f.n, &f.x),
            (Draws::Cpu(cpu), Out::Cpu(frame)) => cpu.draw(frame, f.t, f.flash, f.n, &f.x),
            _ => {}
        }
        f.hit
    }
}

/// A water wallpaper's drawing (shimmer, pond): `steep` scales the waves' steepness
fn water_draws(gpu: Device, to: Target, name: &str, steep: f64, wgsl: &str, kind: cpu::Kind) -> (Draws, Dims) {
    let dims = Dims::new(to.px_w, to.px_h, to.dpr, SIZE);
    let Some(gpu) = gpu else {
        return (Draws::Cpu(Box::new(cpu::GlowCpu::new(dims, RAMP, kind, cpu::Waves::new(steep), None))), dims);
    };
    let tables = wave_tables(steep);
    let parts = [include_str!("../common.wgsl"), &tables, include_str!("../glow.wgsl"), include_str!("../water.wgsl"), wgsl];
    (Draws::Gpu(Layers::new(gpu, to.format, dims, name, &parts, RAMP, &[CELLS; 3], vec![], PASSES, X_LEN)), dims)
}

/// A waiting app's light or spot this frame
struct Lamp {
    source: Option<String>,
    col: [f32; 3],
    lit: f32,
    wx: f32,
    wy: f32,
    sx: f32,
    sy: f32,
}

/// The cursor resting on a waiting app drains its light: which app, since when
#[derive(Default)]
struct Rest(Option<(String, f64)>);
impl Rest {
    fn drain(&self, source: &str, now: f64) -> f32 {
        match &self.0 {
            Some((s, at)) if s == source => 1.0 - 0.5 * ((now - at) / 0.8).min(1.0) as f32,
            _ => 1.0,
        }
    }
    fn set(&mut self, hit: Option<&str>, now: f64) {
        match (hit, &self.0) {
            (Some(h), Some((s, _))) if h == s => {}
            (Some(h), _) => self.0 = Some((h.to_string(), now)),
            (None, _) => self.0 = None,
        }
    }
}

fn put_lamps(x: &mut [[f32; 4]], lamps: &[Lamp]) {
    for (j, l) in lamps.iter().enumerate() {
        x[10 + j] = [l.wx, l.wy, l.sx, l.sy];
        x[18 + j] = [l.col[0], l.col[1], l.col[2], l.lit];
    }
}

// ---- shimmer ----
struct Shimmer {
    draws: Draws,
    dims: Dims,
    water: [f32; 3],
    glint: [f32; 3],
    water_on: f32,
    rest: Rest,
}

pub fn shimmer(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    make_shimmer(Some(gpu), to, opts)
}
pub fn shimmer_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(make_shimmer(None, to, opts))
}
fn make_shimmer(gpu: Device, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let (water, glint) = palette(opts);
    let water_on = if opts.get("water").is_some_and(|w| w == "black") { 0.0 } else { 1.0 };
    let (draws, dims) = water_draws(gpu, to, "shimmer", 1.0, include_str!("shimmer.wgsl"), cpu::Kind::Shimmer);
    Box::new(Shimmer { draws, dims, water, glint, water_on, rest: Rest::default() })
}

impl Painter for Shimmer {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Gpu(gpu, target), f)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Cpu(frame), f)
    }
}

impl Shimmer {
    fn frame(&mut self, look: &Look) -> Drawn {
        const GUST_S: f32 = 5.0; // seconds for a gust to cross
        let (d, apps, now, t) = (self.dims, look.apps, look.now, look.t as f32);
        let mut x = vec![[0.0f32; 4]; X_LEN];
        phases(look.t, &mut x);
        x[3] = [self.glint[0], self.glint[1], self.glint[2], self.water_on];
        x[4] = [self.water[0], self.water[1], self.water[2], 0.0];
        // the sun stands a little to the right, less so on a narrow screen
        let (el, az) = (0.66f32, 0.12 * (d.w / d.h / 1.78).clamp(0.15, 1.0));
        x[5] = [az.sin() * el.cos(), el.sin(), az.cos() * el.cos(), 0.0];
        // gusts: messages for apps that have no light on the water, the newest three
        let gusts: Vec<_> = apps.messages.iter().filter(|m| m.i >= 8).collect();
        for j in 0..3 {
            x[6 + j][3] = -1.0;
        }
        for (j, m) in gusts.iter().rev().take(3).rev().enumerate() {
            let age = (now - m.t0) as f32;
            // after it has crossed, its colour lingers faintly on all the glitter and fades (the afterglow)
            x[9][j] = 0.4 * smooth(1.0, GUST_S, age) * (-(age - GUST_S).max(0.0) / m.tau as f32).exp();
            x[6 + j] = [m.colour[0], m.colour[1], m.colour[2], age];
        }
        // the floating lights
        let place = |i: usize| {
            let k = i % MAX_LAMPS;
            let kf = k as f32;
            let (bx, by) = to_water(&d, SPOTS[k][0] * d.w, SPOTS[k][1] * d.h);
            // it drifts a little, and bobs
            let (wx, wy) = (bx + 0.16 * (t * 0.11 + kf * 2.1).sin(), by + 0.14 * (t * 0.09 + kf * 1.3).sin());
            let (sx, sy) = to_screen(&d, wx, wy);
            (wx, wy, sx, sy + 0.3 * d.ch * (t * 0.7 + kf * 1.9).sin())
        };
        let mut lamps: Vec<Lamp> = Vec::new();
        for a in apps.waiting.iter().take(MAX_LAMPS) {
            let mut lit = apps.lit(a, now);
            // a message for this app: its light flares, and fades over the afterglow
            for m in apps.messages.iter().filter(|m| m.source == a.source && m.i < 8) {
                lit *= 1.0 + 0.6 * apps.glow(m, now);
            }
            lit *= self.rest.drain(&a.source, now);
            let (wx, wy, sx, sy) = place(a.i);
            lamps.push(Lamp { source: Some(a.source.clone()), col: a.colour, lit, wx, wy, sx, sy });
        }
        for l in &apps.leaving {
            if lamps.len() < MAX_LAMPS {
                let (wx, wy, sx, sy) = place(l.i);
                lamps.push(Lamp { source: None, col: l.colour, lit: 0.5 * apps.left(l, now).powi(2), wx, wy, sx, sy });
            }
        }
        put_lamps(&mut x, &lamps);
        // the cursor on a light or on its reflection
        let hit = look.cursor.and_then(|(cx, cy)| {
            lamps.iter().find_map(|l| {
                let (dx, dy) = (cx - l.sx, cy - l.sy);
                let on = dx.hypot(dy) < 0.045 * d.h || (dx.abs() < 0.04 * d.h && dy > 0.0 && dy < 0.15 * d.h);
                l.source.clone().filter(|_| on)
            })
        });
        self.rest.set(hit.as_deref(), now);
        let flash = apps.flash(now);
        Drawn { t, flash: if flash < 0.004 { 0.0 } else { flash }, n: 0.0, x, hit }
    }
}

// ---- pond ----
const LIFE: f64 = 6.0; // seconds a ring lasts
const MAX_DROPS: usize = 40;
const HIT: f32 = 0.24; // seconds the landing's spark lasts
const LAMP_EVERY: f64 = 5.0; // seconds between a waiting app's drops

/// A drop that landed on a waiting app's spot
struct Ring {
    x: f32,
    y: f32,
    t0: f64,
    col: [f32; 3],
    amp: f32,
}

struct Pond {
    draws: Draws,
    dims: Dims,
    water: [f32; 3],
    glint: [f32; 3],
    water_on: f32,
    /// drops a second
    rain: f64,
    rest: Rest,
    rings: Vec<Ring>,
    /// when each waiting app's next drop is due
    next: HashMap<String, f64>,
    /// the messages (by their time) that have had their drop
    sent: Vec<u64>,
}

pub fn pond(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    make_pond(Some(gpu), to, opts)
}
pub fn pond_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(make_pond(None, to, opts))
}
fn make_pond(gpu: Device, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let (water, glint) = palette(opts);
    let water_on = if opts.get("water").is_some_and(|w| w == "black") { 0.0 } else { 1.0 };
    let rain = opts.get("rain").and_then(|r| r.parse::<f64>().ok()).unwrap_or(2.0).clamp(0.0, 4.0);
    let (draws, dims) = water_draws(gpu, to, "pond", 0.35, include_str!("pond.wgsl"), cpu::Kind::Pond);
    Box::new(Pond {
        draws,
        dims,
        water,
        glint,
        water_on,
        rain,
        rest: Rest::default(),
        rings: Vec::new(),
        next: HashMap::new(),
        sent: Vec::new(),
    })
}

impl Painter for Pond {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Gpu(gpu, target), f)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Cpu(frame), f)
    }
}

impl Pond {
    fn frame(&mut self, look: &Look) -> Drawn {
        let (d, apps, now, t) = (self.dims, look.apps, look.now, look.t);
        let mut x = vec![[0.0f32; 4]; X_LEN];
        phases(t, &mut x);
        x[3] = [self.glint[0], self.glint[1], self.glint[2], self.water_on];
        x[4] = [self.water[0], self.water[1], self.water[2], 0.0];

        // the drops whose rings are on the water now
        let mut n = 0;
        let mut add = |x: &mut Vec<[f32; 4]>, sx: f32, sy: f32, age: f64, amp: f32, col: [f32; 3], msg: f32| {
            if age < 0.0 || age > LIFE || n >= MAX_DROPS {
                return;
            }
            let age = age as f32;
            let (wx, wz) = to_water(&d, sx, sy);
            let r = 1.15 * age;
            // how strong the ring is now (it fades as it widens)
            let k = amp * (-age / 2.3).exp() * smooth(0.0, 0.2, age) / (0.5 + r).sqrt();
            let hit = if age < HIT { (1.0 - age / HIT) * (0.6 + 0.6 * amp).min(1.5) } else { 0.0 };
            x[26 + n] = [wx, wz, r, 0.34 + 0.2 * age];
            x[66 + n] = [col[0], col[1], col[2], msg];
            // the cell it lands in: that cell's middle
            x[106 + n] = [((sx / d.cw).floor() + 0.5) * d.cw, ((sy / d.ch).floor() + 0.5) * d.ch, k, hit];
            n += 1;
        };
        // the waiting apps' drops first, so rain never crowds them out
        self.rings.retain(|r| now - r.t0 <= LIFE);
        for r in &self.rings {
            add(&mut x, r.x, r.y, now - r.t0, r.amp, r.col, 1.0);
        }
        // a message: one bigger drop in its colour (one for a waiting app lands on that app's spot, below)
        for m in apps.messages.iter().filter(|m| m.i >= 8) {
            let h = ((m.t0 * 1000.0).floor() as i64 % 100000) as i32;
            add(&mut x, (0.3 + 0.5 * hash3(h, 1, 11)) * d.w, (0.35 + 0.4 * hash3(h, 2, 11)) * d.h, now - m.t0, 2.0, m.colour, 1.0);
        }
        // rain: drop number k lands at a moment and a place hashed from k
        if self.rain > 0.0 {
            let (first, last) = (((t - LIFE) * self.rain).floor() as i64 - 1, (t * self.rain).floor() as i64);
            for k in first..=last {
                let h = k as i32;
                let at = (k as f64 + hash3(h, 1, 7) as f64) / self.rain;
                add(&mut x, hash3(h, 2, 7) * d.w, (0.02 + 0.98 * hash3(h, 3, 7)) * d.h, t - at, 0.5 + 0.65 * hash3(h, 4, 7), self.glint, 0.0);
            }
        }

        // the waiting apps' spots
        let place = |i: usize| {
            let sp = SPOTS[i % MAX_LAMPS];
            let (wx, wy) = to_water(&d, sp[0] * d.w, sp[1] * d.h);
            (wx, wy, sp[0] * d.w, sp[1] * d.h)
        };
        let mut lamps: Vec<Lamp> = Vec::new();
        for a in apps.waiting.iter().take(MAX_LAMPS) {
            let mut lit = apps.lit(a, now);
            let (wx, wy, sx, sy) = place(a.i);
            // a message for this app: a bigger drop on its spot, and its tint is stronger over the afterglow
            for m in apps.messages.iter().filter(|m| m.source == a.source && m.i < 8) {
                lit *= 1.0 + 0.6 * apps.glow(m, now);
                if !self.sent.contains(&m.t0.to_bits()) {
                    self.sent.push(m.t0.to_bits());
                    self.rings.push(Ring { x: sx, y: sy, t0: now, col: m.colour, amp: 1.8 });
                    self.next.insert(a.source.clone(), now + LAMP_EVERY);
                }
            }
            // its drop, every few seconds while it waits
            let due = self.next.get(&a.source).copied().unwrap_or(a.born + 0.3);
            if now >= due {
                if now - due < 2.0 {
                    self.rings.push(Ring { x: sx, y: sy, t0: now, col: a.colour, amp: 0.9 });
                }
                self.next.insert(a.source.clone(), now + LAMP_EVERY);
            }
            lit *= self.rest.drain(&a.source, now);
            lamps.push(Lamp { source: Some(a.source.clone()), col: a.colour, lit, wx, wy, sx, sy });
        }
        self.next.retain(|source, _| apps.waiting.iter().any(|a| a.source == *source));
        self.sent.retain(|bits| apps.messages.iter().any(|m| m.t0.to_bits() == *bits));
        for l in &apps.leaving {
            if lamps.len() < MAX_LAMPS {
                let (wx, wy, sx, sy) = place(l.i);
                lamps.push(Lamp { source: None, col: l.colour, lit: 0.5 * apps.left(l, now).powi(2), wx, wy, sx, sy });
            }
        }
        put_lamps(&mut x, &lamps);
        // the cursor on a spot
        let hit = look.cursor.and_then(|(cx, cy)| lamps.iter().find_map(|l| l.source.clone().filter(|_| (cx - l.sx).hypot(cy - l.sy) < 0.045 * d.h)));
        self.rest.set(hit.as_deref(), now);
        let flash = apps.flash(now);
        Drawn { t: t as f32, flash: if flash < 0.004 { 0.0 } else { flash }, n: n as f32, x, hit }
    }
}

// ---- cloud sea (cloudsea-light.js, cloudsea-glow.js) ----
struct CloudSea {
    draws: Draws,
    dims: Dims,
    /// the glow's colour at night, in the middle and when bright; the shade in the valleys
    glow: [[f32; 3]; 3],
    amb: [f32; 3],
    /// the look: wash, wexp, wpow, lift, t0, gain
    look: [f32; 6],
    /// a fixed moment of the dusk (1 bright, 0 night), or None: the slow cycle
    fixed: Option<f32>,
    cycle: f64,
}

const SEA_PASSES: &[PassSpec] = &[
    PassSpec { entry: "fs_light", uniform: true, out: &[0, 1, 2], ins: &[], atlas: None, sampler: None },
    PassSpec { entry: "fs_blur", uniform: false, out: &[3], ins: &[(6, 1)], atlas: None, sampler: None },
    PassSpec { entry: "fs_screen", uniform: true, out: &[], ins: &[(1, 0), (2, 3), (3, 2)], atlas: Some(4), sampler: Some(5) },
];

pub fn cloudsea(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    make_cloudsea(Some(gpu), to, opts)
}
pub fn cloudsea_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(make_cloudsea(None, to, opts))
}
fn make_cloudsea(gpu: Device, to: Target, opts: &Opts) -> Box<dyn Painter> {
    // palettes.js CLOUDS
    let (glow, amb) = match opts.get("tint").map(String::as_str) {
        Some("cool") => ([[0.1, 0.3, 0.75], [0.2, 0.7, 0.9], [0.45, 0.92, 1.0]], [0.05, 0.09, 0.17]),
        Some("grey") => ([[0.5, 0.53, 0.6], [0.76, 0.78, 0.83], [0.96, 0.96, 0.98]], [0.09, 0.095, 0.11]),
        Some("warm") => ([[0.65, 0.2, 0.3], [1.0, 0.4, 0.34], [1.0, 0.62, 0.22]], [0.15, 0.08, 0.09]),
        _ => ([[0.22, 0.26, 0.7], [0.95, 0.33, 0.5], [1.0, 0.52, 0.14]], [0.1, 0.09, 0.17]),
    };
    // "ink" (default: a dimmer wash, more characters) or "glow"
    let look = if opts.get("look").is_some_and(|l| l == "glow") { [0.7, 2.0, 1.6, 1.0, 0.015, 7.0] } else { [0.4, 2.0, 1.8, 0.85, 0.01, 8.0] };
    let num = |name: &str| opts.get(name).and_then(|v| v.parse::<f64>().ok());
    let cycle = num("cycle").unwrap_or(1500.0).max(20.0);
    // the violet night holds still unless a cycle is asked for
    let fixed = match (num("dusk"), num("cycle")) {
        (Some(d), _) => Some(d.clamp(0.0, 1.0) as f32),
        (None, Some(_)) => None,
        (None, None) => Some(0.15),
    };
    // the rows of swells, far to near: their distances below the horizon
    let mut rows = vec![0.006f64];
    while rows[rows.len() - 1] * 1.07 < 0.62 {
        rows.push(rows[rows.len() - 1] * 1.07);
    }
    // (rounded as the shader gets them, so both renderers draw the same rows)
    let (r0, rn) = (format!("{:.5}", rows[0]), format!("{:.5}", rows[rows.len() - 1]));
    let dims = Dims::new(to.px_w, to.px_h, to.dpr, SIZE);
    let draws = match gpu {
        Some(gpu) => {
            let consts = format!("const R0 = {r0};\nconst RN = {rn};\nconst NROWS = {};\n", rows.len());
            let parts = [include_str!("../common.wgsl"), &consts, include_str!("../glow.wgsl"), include_str!("cloudsea.wgsl")];
            Draws::Gpu(Layers::new(gpu, to.format, dims, "cloudsea", &parts, RAMP, &[CELLS; 4], vec![], SEA_PASSES, X_LEN))
        }
        None => {
            let sea = cpu::SeaRows { r0: r0.parse().unwrap_or(0.006), rn: rn.parse().unwrap_or(0.6), n: rows.len() };
            Draws::Cpu(Box::new(cpu::GlowCpu::new(dims, RAMP, cpu::Kind::CloudSea, cpu::Waves::new(1.0), Some(sea))))
        }
    };
    Box::new(CloudSea { draws, dims, glow, amb, look, fixed, cycle })
}

impl Painter for CloudSea {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Gpu(gpu, target), f)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Cpu(frame), f)
    }
}

impl CloudSea {
    fn frame(&mut self, look: &Look) -> Drawn {
        const FLASH_GAIN: f32 = 0.65;
        let (d, apps, now) = (self.dims, look.apps, look.now);
        let mix = |a: [f32; 3], b: [f32; 3], k: f32| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
        // the dusk: never fully dark, even the night end keeps a faint glow
        let dusk = self.fixed.unwrap_or_else(|| (0.25 + 0.75 * (0.5 + 0.5 * (look.t * TAU / self.cycle).cos())) as f32);
        let gc = if dusk < 0.5 { mix(self.glow[0], self.glow[1], dusk / 0.5) } else { mix(self.glow[1], self.glow[2], (dusk - 0.5) / 0.5) };
        let mut x = vec![[0.0f32; 4]; X_LEN];
        x[0] = [d.w / d.h, dusk, 0.5 + 0.8 * dusk, 0.0];
        x[1] = [gc[0], gc[1], gc[2], 0.0];
        x[2] = [self.amb[0], self.amb[1], self.amb[2], 0.0];
        x[3] = [self.look[0], self.look[1], self.look[2], self.look[3]];
        x[4] = [self.look[4], self.look[5], FLASH_GAIN, 0.0];
        // a message: a wave of its colour rolling in from the horizon, then fading
        x[9] = [1.0; 4];
        for i in 0..4 {
            x[5 + i][3] = -1.0;
        }
        for (i, m) in apps.messages.iter().rev().take(4).enumerate() {
            x[5 + i] = [m.colour[0], m.colour[1], m.colour[2], (now - m.t0) as f32];
            x[9][i] = (m.tau as f32 + 3.0).max(5.0);
        }
        let flash = (1.0 - apps.flash_age(now) / 0.7).max(0.0) as f32 * FLASH_GAIN;
        Drawn { t: look.t as f32, flash, n: 0.0, x, hit: None } // no waiting apps on the cloud sea yet
    }
}
