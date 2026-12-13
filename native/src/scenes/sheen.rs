//! The sheen renderer (src/wallpapers/sheen.js) and its wallpapers: satin,
//! marble, planet, ink. Three passes over character cells (sheen.wgsl); each
//! wallpaper is a WGSL file (one cell's light, and the look) plus a `frame`
//! function: what the web version's `frame` and `bind` do. It works out the
//! numbers the shader reads this frame and which waiting app the cursor is on.

use super::{Look, Opts, Painter, Target};
use crate::gpu::{CELLS, Dims, FontSize, Gpu, Layers, PassSpec};
use crate::noise::{hash3, smooth, vnq};
use std::f32::consts::TAU;

mod cpu;

/// What a scene hands the shader
#[derive(Default)]
pub struct Out {
    /// `u.p`: the scene's own numbers
    pub p: [[f32; 4]; 8],
    /// `u.at` and `u.c`: the reactions, at most 12
    pub at: Vec<[f32; 4]>,
    pub c: Vec<[f32; 4]>,
    pub flash: f32,
    /// the waiting app under the cursor
    pub over: Option<String>,
}

impl Out {
    fn add(&mut self, max: usize, at: [f32; 4], colour: [f32; 3], strength: f32) {
        if self.at.len() < max && strength >= 0.01 {
            self.at.push(at);
            self.c.push([colour[0], colour[1], colour[2], strength]);
        }
    }
}


/// What a wallpaper's options chose, for its `frame`
#[derive(Clone, Copy, Default)]
struct Setup {
    /// the palette: line, highlight, shade (planet: its two colours)
    colours: [[f32; 3]; 3],
    /// planet: how it is lit (0 rim, 1 lantern, 2 crescent), with rings, and how a waiting app shows;
    /// marble: 1 for the hairline look
    look: u8,
    rings: bool,
    lanterns: Lanterns,
    /// ink: violet, magenta, teal, gold, the light inside, the far veil; and whether the light and the veil show
    ink: [[f32; 3]; 6],
    light: bool,
    veil: bool,
    /// planet and ink: ?x= where it sits (share of the width), ?size= its scale; 0 = the default
    place: [f32; 2],
}
/// ?x= and ?size= (0 when not given)
fn place(opts: &Opts) -> [f32; 2] {
    let num = |key: &str| opts.get(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    [num("x"), num("size")]
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Lanterns {
    /// a lane of the rings in the app's colour
    #[default]
    Ringlet,
    /// a small moon going slowly round
    Moon,
    /// a stripe round the globe
    Band,
}

struct Sheen {
    layers: Layers,
    frame: fn(&Dims, &Look, &Setup) -> Out,
    setup: Setup,
}

const PASSES: &[PassSpec] = &[
    PassSpec { entry: "fs_light", uniform: true, out: &[0, 1, 2], ins: &[], atlas: None, sampler: None },
    PassSpec { entry: "fs_blur", uniform: false, out: &[3], ins: &[(1, 1)], atlas: None, sampler: None },
    PassSpec { entry: "fs_screen", uniform: true, out: &[], ins: &[(2, 0), (3, 3), (4, 2)], atlas: Some(5), sampler: Some(6) },
];

/// The CPU version: the same `frame`, the same character size, sheen/cpu.rs drawing
fn make_cpu(to: Target, glyphs: &str, frame: fn(&Dims, &Look, &Setup) -> Out, setup: Setup, scene: cpu::Scene) -> Option<Box<dyn Painter>> {
    let dims = Dims::new(to.px_w, to.px_h, to.dpr, SIZE);
    Some(Box::new(cpu::SheenCpu::new(dims, glyphs, frame, setup, scene)))
}

/// small, dense characters: about 150 rows a screen
const SIZE: FontSize = FontSize { rows: 150.0, min: 6.0, max: 10.0, line: 1.02 };

/// `glyphs`: one atlas slot each: strokes `.-/|=`, or a ramp from faint to bright
fn make(gpu: &Gpu, to: Target, name: &str, wgsl: &str, glyphs: &str, frame: fn(&Dims, &Look, &Setup) -> Out, setup: Setup) -> Box<dyn Painter> {
    let dims = Dims::new(to.px_w, to.px_h, to.dpr, SIZE);
    let parts = [include_str!("../common.wgsl"), include_str!("../sheen.wgsl"), wgsl];
    Box::new(Sheen { layers: Layers::new(gpu, to.format, dims, name, &parts, glyphs, &[CELLS; 4], vec![], PASSES, 32), frame, setup })
}

impl Painter for Sheen {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        let out = (self.frame)(&self.layers.dims, look, &self.setup);
        // the block: the scene's 8 vec4, then the reactions' places and colours, 12 each
        let n = out.at.len().min(12);
        let mut x = [[0.0f32; 4]; 32];
        x[..8].copy_from_slice(&out.p);
        x[8..8 + n].copy_from_slice(&out.at[..n]);
        x[20..20 + n].copy_from_slice(&out.c[..n]);
        self.layers.draw(gpu, target, look.t as f32, out.flash, n as f32, &x);
        out.over
    }
}

const STROKES: &str = r".-/|\=";

/// Satin's and marble's palettes (palettes.js MARBLE, SATIN): line, highlight, shade
fn cloth(opts: &Opts, natural: &str) -> [[f32; 3]; 3] {
    let name = opts.get("tint").map_or("natural", String::as_str);
    match if name == "natural" { natural } else { name } {
        "wine" => [[0.62, 0.07, 0.3], [1.0, 0.42, 0.64], [0.02, 0.13, 0.14]],
        "emerald" => [[0.02, 0.46, 0.28], [0.52, 0.98, 0.74], [0.02, 0.05, 0.1]],
        "cool" => [[0.2, 0.4, 0.95], [0.72, 0.88, 1.0], [0.12, 0.03, 0.16]],
        "warm" => [[0.85, 0.3, 0.08], [1.0, 0.76, 0.42], [0.02, 0.05, 0.12]],
        "grey" => [[0.55, 0.57, 0.62], [0.95, 0.96, 1.0], [0.05, 0.06, 0.08]],
        "green" => [[0.2, 1.0, 0.6], [0.6, 1.0, 0.8], [0.02, 0.06, 0.12]],
        // a name it doesn't know: its own
        _ if natural == "wine" => [[0.62, 0.07, 0.3], [1.0, 0.42, 0.64], [0.02, 0.13, 0.14]],
        _ => [[0.02, 0.46, 0.28], [0.52, 0.98, 0.74], [0.02, 0.05, 0.1]],
    }
}

/// Satin is emerald unless another palette is picked (so it doesn't look like marble)
pub fn satin(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    make(gpu, to, "satin", include_str!("satin.wgsl"), STROKES, satin_frame, Setup { colours: cloth(opts, "emerald"), ..Default::default() })
}
/// ?look=lines: the first look, every crest a hairline with dark between (URL only)
pub fn marble(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let lines = opts.get("look").is_some_and(|v| v == "lines");
    // in front of marble.wgsl: a reaction's reach, base light and glow, then the look (marble.js `look`)
    let head = if lines {
        "const LINES = true;\nconst RW = 1.1;\nconst RB = 0.25;\nconst RG = 0.12;\n\
         const WASH = 0.26;\nconst WEXP = 2.0;\nconst WPOW = 1.6;\nconst LIFT = 0.35;\nconst T0 = 0.01;\nconst GAIN = 3.0;\nconst BASE = 2.4;\n\
         const WHITE = 0.25;\nconst DICE = 0.12;\nconst JSCALE = 1.0;\nconst EQ = 0;\nconst BY_TONE = false;\nconst NR = 6.0;\n"
    } else {
        // satin's, but level strokes always "=" and a short turn (8 degrees of the usual 22);
        // in the sheen look a reaction takes a whole band and stands well clear of the wine
        "const LINES = false;\nconst RW = 2.6;\nconst RB = 0.5;\nconst RG = 0.3;\n\
         const WASH = 0.28;\nconst WEXP = 2.0;\nconst WPOW = 1.5;\nconst LIFT = 0.7;\nconst T0 = 0.01;\nconst GAIN = 5.0;\nconst BASE = 2.2;\n\
         const WHITE = 0.1;\nconst DICE = 0.4;\nconst JSCALE = 0.36363636;\nconst EQ = 2;\nconst BY_TONE = false;\nconst NR = 6.0;\n"
    };
    let wgsl = format!("{head}{}", include_str!("marble.wgsl"));
    make(gpu, to, "marble", &wgsl, STROKES, marble_frame, Setup { colours: cloth(opts, "wine"), look: lines as u8, ..Default::default() })
}
/// What planet's options chose
fn planet_setup(opts: &Opts) -> Setup {
    let is = |key: &str, value: &str| opts.get(key).is_some_and(|v| v == value);
    let look = if is("look", "lantern") { 1 } else if is("look", "crescent") { 2 } else { 0 };
    let rings = !is("rings", "0");
    // palettes.js PLANET: the top of the globe and the rings' rim, then the bottom and the inner rings
    let (a, b) = match opts.get("tint").map_or("natural", String::as_str) {
        "cool" => ([0.85, 0.97, 1.0], [0.25, 0.55, 1.0]),
        "warm" => ([1.0, 0.85, 0.5], [1.0, 0.3, 0.15]),
        "grey" => ([0.97, 0.97, 1.0], [0.5, 0.53, 0.6]),
        "green" => ([0.92, 1.0, 0.96], [0.2, 1.0, 0.6]),
        _ => ([1.0, 0.56, 0.78], [0.5, 0.4, 1.0]),
    };
    // a waiting app: a lane of the rings; moons without rings (or when asked for), or a band
    let lanterns = if is("lanterns", "band") { Lanterns::Band } else if is("lanterns", "moon") || !rings { Lanterns::Moon } else { Lanterns::Ringlet };
    Setup { colours: [a, b, [0.0; 3]], look, rings, lanterns, place: place(opts), ..Default::default() }
}

/// ?look=rim|lantern|crescent ?rings=0 ?tint= ?lanterns=moon|band
pub fn planet(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let Setup { look, rings, .. } = planet_setup(opts);
    // the look's own constants go in front of the shader: where the light comes from, the glow's and the rings' strength
    let (light, aura, ring) = match look {
        1 => ("-0.3, 0.3, 0.9", 0.7, 1.05),
        2 => ("-0.655, 0.702, -0.281", 0.5, 1.3),
        _ => ("-0.56, 0.36, 0.75", 1.0, 1.05),
    };
    let wgsl = format!("const LOOK = {look};\nconst RINGS = {rings};\nconst LIGHT = vec3f({light});\nconst AURA = {aura:?};\nconst RING = {ring:?};\n{}", include_str!("planet.wgsl"));
    make(gpu, to, "planet", &wgsl, PLANET_RAMP, planet_frame, planet_setup(opts))
}
const PLANET_RAMP: &str = ".:-=+*#%@";

pub fn satin_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    make_cpu(to, STROKES, satin_frame, Setup { colours: cloth(opts, "emerald"), ..Default::default() }, cpu::SATIN_SCENE)
}
pub fn marble_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    // the hairline look has no CPU version yet (cpu::MARBLE_SCENE is the sheen look's)
    if opts.get("look").is_some_and(|v| v == "lines") {
        return None;
    }
    make_cpu(to, STROKES, marble_frame, Setup { colours: cloth(opts, "wine"), ..Default::default() }, cpu::MARBLE_SCENE)
}
pub fn planet_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    make_cpu(to, PLANET_RAMP, planet_frame, planet_setup(opts), cpu::PLANET_SCENE)
}

/// What ink's options chose
fn ink_setup(opts: &Opts) -> Setup {
    let off = |key: &str| opts.get(key).is_some_and(|v| v == "0");
    // palettes.js INK: violet, magenta, teal, gold, the light's colour, the veil's
    let ink = match opts.get("tint").map_or("natural", String::as_str) {
        "bluegold" => [[0.03, 0.05, 0.22], [0.2, 0.42, 1.0], [0.55, 0.82, 1.0], [1.0, 0.74, 0.32], [1.0, 0.9, 0.7], [0.15, 0.25, 0.6]],
        "red" => [[0.22, 0.02, 0.05], [1.0, 0.14, 0.12], [1.0, 0.42, 0.14], [1.0, 0.82, 0.55], [1.0, 0.85, 0.7], [0.45, 0.08, 0.12]],
        "green" => [[0.02, 0.12, 0.07], [0.2, 1.0, 0.6], [0.49, 1.0, 0.75], [0.8, 1.0, 0.9], [0.85, 1.0, 0.9], [0.1, 0.4, 0.3]],
        _ => [[0.16, 0.04, 0.38], [1.0, 0.22, 0.5], [0.1, 0.75, 0.85], [1.0, 0.72, 0.38], [1.0, 0.9, 0.85], [0.25, 0.2, 0.6]],
    };
    Setup { ink, light: !off("light"), veil: !off("veil"), place: place(opts), ..Default::default() }
}

/// ?tint=natural|bluegold|red|green ?light=0 ?veil=0
pub fn ink(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let set = ink_setup(opts);
    let wgsl = format!("const LIGHT = {};\nconst VEIL = {};\n{}", set.light, set.veil, include_str!("ink.wgsl"));
    make(gpu, to, "ink", &wgsl, PLANET_RAMP, ink_frame, set)
}
pub fn ink_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    make_cpu(to, PLANET_RAMP, ink_frame, ink_setup(opts), cpu::INK_SCENE)
}

fn rgb(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], 0.0]
}

/// Where waiting apps sit in satin and marble: shares of the width and height
/// (clear of the icons on the left). Returns screen heights.
const SPOTS: [[f32; 2]; 8] = [[0.55, 0.3], [0.78, 0.64], [0.38, 0.7], [0.86, 0.22], [0.66, 0.85], [0.3, 0.38], [0.92, 0.48], [0.48, 0.52]];
fn spot(i: usize, aspect: f32) -> [f32; 2] {
    match SPOTS.get(i) {
        Some(s) => [s[0] * aspect, s[1]],
        None => [(0.3 + 0.62 * hash3(i as i32, 1, 77)) * aspect, 0.15 + 0.7 * hash3(i as i32, 2, 77)],
    }
}

/// The waiting app whose spot the cursor is within `radius` (screen heights) of
fn over_spot(d: &Dims, look: &Look, radius: f32) -> Option<String> {
    let (x, y) = look.cursor?;
    let (x, y, aspect) = (x / d.h, y / d.h, d.w / d.h);
    look.apps.waiting.iter().find(|w| {
        let s = spot(w.i, aspect);
        (x - s[0]).hypot(y - s[1]) < radius
    }).map(|w| w.source.clone())
}

// ---- satin ----
fn satin_frame(d: &Dims, look: &Look, set: &Setup) -> Out {
    const MAX: usize = 8;
    const SWEEP: f32 = 0.35; // how fast a message's sheen crosses the cloth, screen heights a second
    let (apps, now) = (look.apps, look.now);
    let aspect = d.w / d.h;
    let mut o = Out { flash: apps.flash(now), ..Default::default() };
    // across the folds; more sideways on a portrait screen
    let dir = if d.w < d.h { [0.96, 0.28] } else { [0.55, 0.83] };
    o.p[0] = [dir[0], dir[1], 0.0, 0.0];
    o.p[1] = rgb(set.colours[0]);
    o.p[2] = rgb(set.colours[1]);
    o.p[3] = rgb(set.colours[2]);
    // a waiting app: a lit patch at its spot
    for w in &apps.waiting {
        let s = spot(w.i, aspect);
        o.add(MAX, [s[0], s[1], 0.0, 0.0], w.colour, apps.lit(w, now));
    }
    for l in &apps.leaving {
        let s = spot(l.i, aspect);
        o.add(MAX, [s[0], s[1], 0.0, 0.0], l.colour, apps.left(l, now));
    }
    // a message: a sheen sliding across
    for m in &apps.messages {
        o.add(MAX, [0.0, 0.0, 1.0, -0.6 + (now - m.t0) as f32 * SWEEP * aspect], m.colour, apps.glow(m, now));
    }
    o.over = over_spot(d, look, 0.09);
    o
}

// ---- marble ----
fn marble_frame(d: &Dims, look: &Look, set: &Setup) -> Out {
    const MAX: usize = 8;
    const MS: f32 = 0.95;
    let (apps, now, t) = (look.apps, look.now, look.t as f32);
    let aspect = d.w / d.h;
    // bands per screen height: one every 5.5 x 2.6 rows (lines: 1.9 x 2.6)
    let spacing = if set.look == 1 { 1.9 } else { 5.5 };
    let ln = 1.0 / (2.6 * spacing * (d.ch / d.h));
    // the bands' phase at (x, y): the same maths as marble.wgsl `phase`
    let fbm2 = |x: f32, y: f32| 0.84 * vnq(x, y, 1) + 0.16 * vnq(1.97 * x + 17.1, 1.97 * y + 3.7, 2);
    let phase = |x: f32, y: f32| {
        let qx = fbm2(MS * x, MS * y + t * 0.012);
        let qy = fbm2(MS * x + 5.2 - t * 0.01, MS * y + 1.3);
        let r = fbm2(MS * x + 2.4 * qx + 1.7, MS * y + 2.4 * qy + 9.2 + t * 0.006);
        TAU * ln * (0.62 * x + 0.3 * y + 1.6 * r)
    };
    let mut o = Out { flash: apps.flash(now), ..Default::default() };
    o.p[0][0] = ln;
    o.p[1] = rgb(set.colours[0]);
    o.p[2] = rgb(set.colours[1]);
    o.p[3] = rgb(set.colours[2]);
    // a reaction lights the band through its spot: x, y, that band's crest, how far along it reaches
    let at = |i: usize, reach: f32| {
        let s = spot(i, aspect);
        [s[0], s[1], (phase(s[0], s[1]) / TAU).round() * TAU, reach]
    };
    for w in &apps.waiting {
        o.add(MAX, at(w.i, 0.18), w.colour, apps.lit(w, now));
    }
    for l in &apps.leaving {
        o.add(MAX, at(l.i, 0.18), l.colour, apps.left(l, now));
    }
    // a message spreads along its band
    for m in &apps.messages {
        o.add(MAX, at(m.i, 0.06 + 0.55 * smooth(0.0, 6.0, (now - m.t0) as f32)), m.colour, apps.glow(m, now));
    }
    o.over = over_spot(d, look, 0.07);
    o
}

// ---- planet ----
fn planet_frame(d: &Dims, look: &Look, set: &Setup) -> Out {
    const MAX: usize = 12;
    const RR: f32 = 0.9; // the globe's radius, in units of `base`
    const SPIN: f32 = 0.045; // the globe's turning, rad/s
    const RINGLETS: [f32; 8] = [1.99, 1.4, 1.72, 2.15, 1.58, 1.86, 2.24, 1.32]; // waiting apps' lanes, globe radii
    const BANDS: [f32; 8] = [0.3, -0.15, 0.7, -0.5, 0.05, 0.95, -0.8, 0.5]; // or their latitudes, rad
    const MOON: f32 = 0.02; // the moons: slow, so a cursor can rest on one
    let (apps, now, t) = (look.apps, look.now, look.t as f32);
    let aspect = d.w / d.h;
    let cx = if set.place[0] > 0.0 { aspect * set.place[0] } else { aspect / 2.0 };
    let cy = 0.46;
    let base = if set.place[1] > 0.0 { 0.25 * set.place[1] } else { 0.25 * (aspect * 0.9).min(1.15) };
    let specks = (RR * base * d.h / d.ch) * 1.3;
    let turn = (t * SPIN) % TAU;
    // planet space to the screen's: tilt 22 degrees about x, then roll -16 about z
    let (incl, roll) = (22f32.to_radians(), (-16f32).to_radians());
    let (ca, sa, cb, sb) = (incl.cos(), incl.sin(), roll.cos(), roll.sin());
    let m = [cb, -sb * ca, sb * sa, sb, cb * ca, -cb * sa, 0.0, sa, ca];
    // moon i's place on the screen (screen heights): orbits wide enough never to pass behind
    // the globe. On a tall screen the orbit stands upright, or it would leave at both sides
    let moon = |i: usize| {
        let rr = RR * (2.75 + 0.22 * (i % 4) as f32);
        let a = 1.0 + i as f32 * 2.4 + t * MOON * (1.0 - 0.12 * (i % 4) as f32);
        let (x, z) = (rr * a.cos(), rr * a.sin());
        let (cb, sb) = if aspect < 1.0 { ((roll + TAU / 4.0).cos(), (roll + TAU / 4.0).sin()) } else { (cb, sb) };
        [cx + (cb * x + sb * sa * z) * base, cy - (sb * x - cb * sa * z) * base]
    };
    // a waiting app's light, by the way chosen: at = x, y, kind, radius or latitude
    let place = |i: usize| match set.lanterns {
        Lanterns::Ringlet => [0.0, 0.0, 2.0, RINGLETS[i % 8]],
        Lanterns::Band => [0.0, 0.0, 3.0, BANDS[i % 8]],
        Lanterns::Moon => {
            let at = moon(i);
            [at[0], at[1], 0.0, 0.0]
        }
    };
    let mut o = Out { flash: apps.flash(now), ..Default::default() };
    o.p[0] = [cx, cy, base, specks];
    o.p[1] = [turn.cos(), turn.sin(), t % 4096.0, 0.0];
    o.p[3] = rgb(set.colours[0]);
    o.p[4] = rgb(set.colours[1]);
    o.p[5] = [m[0], m[1], m[2], 0.0];
    o.p[6] = [m[3], m[4], m[5], 0.0];
    o.p[7] = [m[6], m[7], m[8], 0.0];
    for w in &apps.waiting {
        o.add(MAX, place(w.i), w.colour, apps.lit(w, now));
    }
    for l in &apps.leaving {
        o.add(MAX, place(l.i), l.colour, apps.left(l, now));
    }
    // a message runs outward through the rings (kind 1) while the glow round the globe takes its colour
    for msg in &apps.messages {
        let u = (now - msg.t0) as f32 / 3.2;
        if u < 1.3 && set.rings {
            o.add(MAX, [0.0, 0.0, 1.0, 1.0 + 1.5 * u], msg.colour, 1.0);
        }
        let k = 0.4 * apps.glow(msg, now);
        if k > o.p[2][3] {
            o.p[2] = [msg.colour[0], msg.colour[1], msg.colour[2], k];
        }
    }
    // the cursor on a waiting app's lane: where its ray crosses the ring plane (planet.js cursorOn)
    if let Some((px, py)) = look.cursor {
        let (qx, qy) = ((px / d.h - cx) / base, (cy - py / d.h) / base);
        let d2 = qx * qx + qy * qy;
        let z = -(m[1] * qx + m[4] * qy) / m[7];
        let behind_globe = z < 0.0 && d2 < 0.97 * RR * RR;
        let on = |i: usize| match set.lanterns {
            Lanterns::Ringlet => !behind_globe && ((m[0] * qx + m[3] * qy + m[6] * z).hypot(m[2] * qx + m[5] * qy + m[8] * z) / RR - RINGLETS[i % 8]).abs() < 0.09,
            Lanterns::Band => {
                // the latitude of the point of the globe under the cursor
                let (nx, ny, nz) = (qx / RR, qy / RR, (1.0 - d2 / (RR * RR)).max(0.0).sqrt());
                d2 < RR * RR && ((m[1] * nx + m[4] * ny + m[7] * nz).asin() - BANDS[i % 8]).abs() < 0.14
            }
            Lanterns::Moon => {
                let at = moon(i);
                (px / d.h - at[0]).hypot(py / d.h - at[1]) < 0.05
            }
        };
        o.over = apps.waiting.iter().find(|w| on(w.i)).map(|w| w.source.clone());
    }
    o
}

// ---- ink ----
/// Where waiting apps' stains sit: from the plume's centre, in screen heights
const INK_SPOTS: [[f32; 2]; 8] = [[-0.24, -0.2], [0.26, 0.08], [-0.04, 0.29], [0.18, -0.26], [-0.3, 0.12], [0.05, -0.05], [0.32, 0.25], [-0.12, -0.34]];

fn ink_frame(d: &Dims, look: &Look, set: &Setup) -> Out {
    const MAX: usize = 8;
    let (apps, now) = (look.apps, look.now);
    let aspect = d.w / d.h;
    // the plume at 0.6 of the width; on a portrait screen centred and smaller, so it fits the width
    let cx = if set.place[0] > 0.0 { aspect * set.place[0] } else if aspect < 1.0 { aspect * 0.5 } else { aspect * 0.6 };
    let sc = if set.place[1] > 0.0 { 1.35 / set.place[1] } else { 1.35 * (0.85 / aspect).max(1.0) };
    let spot = |i: usize| {
        let s = INK_SPOTS.get(i).copied().unwrap_or_else(|| [0.5 * (hash3(i as i32, 1, 41) - 0.5), 0.5 * (hash3(i as i32, 2, 41) - 0.5)]);
        let k = 1.35 / sc;
        [(cx + s[0] * k).clamp(aspect * 0.08, aspect * 0.92), 0.5 + s[1] * k]
    };
    let mut o = Out { flash: apps.flash(now), ..Default::default() };
    o.p[0] = [cx, sc, 0.0, 0.0];
    for (k, c) in set.ink.iter().enumerate() {
        o.p[k + 1] = rgb(*c);
    }
    // a waiting app: a small stain of its colour
    for w in &apps.waiting {
        let s = spot(w.i);
        o.add(MAX, [s[0], s[1], 0.0, 0.0], w.colour, apps.lit(w, now));
    }
    for l in &apps.leaving {
        let s = spot(l.i);
        o.add(MAX, [s[0], s[1], 0.0, 0.0], l.colour, apps.left(l, now));
    }
    // a message: a drop of its colour blooming in the folds
    for m in &apps.messages {
        let s = spot(m.i);
        o.add(MAX, [s[0], s[1], 1.0, (now - m.t0) as f32], m.colour, apps.glow(m, now));
    }
    if let Some((x, y)) = look.cursor {
        let (x, y) = (x / d.h, y / d.h);
        o.over = apps.waiting.iter().find(|w| {
            let s = spot(w.i);
            (x - s[0]).hypot(y - s[1]) < 0.05
        }).map(|w| w.source.clone());
    }
    o
}
