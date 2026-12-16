//! Under the surface (id `undersea`): shimmer's water seen from below, after
//! the owner's underwater photos; the approved mock is
//! docs/ideas/glitter/under-compute.js. Drawn by the glow renderer with two
//! passes of its own (undersea.wgsl): the light shafts, traced one in every
//! 2 x 2 cells, and a mix that smooths them into the wash and draws the net of
//! light. glow/cpu.rs does the same on the CPU.
//!
//! A message (for an app with nothing waiting) = a ring of ripples spreading on
//! the surface, lit in the app's colour. A waiting app = a patch of the surface
//! where the water's own light takes its colour, a little brighter, so it moves
//! with the water; rest the cursor on the patch 0.8 s and it is seen.

use super::{Device, Drawn, Draws, Look, Opts, Out, Painter, RAMP, Rest, SIZE, Target, X_LEN, cpu, phases, wave_tables};
use crate::cpu::Frame;
use crate::gpu::{CELLS, Dims, FULL, Gpu, HALF, Layers, PassSpec, TexSpec};
use crate::noise::{hash3, smooth};

// ---- the scene's numbers, shared by undersea.wgsl (as constants) and glow/cpu.rs ----
pub(super) const ETA: f32 = 1.33; // water's refractive index
pub(super) const DEPTH: f32 = 1.5; // the eye's depth under the surface, in shimmer's water units
pub(super) const PITCH: f32 = 0.5; // how far the eye looks up, radians
pub(super) const UFOV: f32 = 1.4; // 2 tan(35 degrees)
pub(super) const CALM: f64 = 1.35; // the waves' steepness, a share of shimmer's
pub(super) const UTOL2: f32 = 0.0025; // the sun's size, as a slope, squared
pub(super) const FOG: f32 = 0.045; // light swallowed per water unit
pub(super) const LOW0: f32 = 0.7; // the bottom strip, where the surface darkens, as shares of the height
pub(super) const LOW1: f32 = 0.88;
pub(super) const MIR: f32 = 0.45; // how bright the far surface's mirror of the deep is
pub(super) const HAZE: f32 = 0.4; // how much of the haze colour fills the far water
pub(super) const CLEAR: f32 = 1.4; // clear water: the shafts keep their bright cores (a power of their light)
pub(super) const NETG: f32 = 12.0; // how strongly the net's bright lines draw characters
pub(super) const RAYG: f32 = 0.65; // how bright the shafts are
pub(super) const FOC: f32 = 0.6; // how strongly a curve of the surface focuses light
pub(super) const STEPS: i32 = 26; // steps along each ray for the shafts
pub(super) const REACH: f32 = 12.0; // how far they look, water units
pub(super) const HRMS: f32 = 0.2; // the swells' typical height, to find their crests
pub(super) const GLX: f32 = 0.16; // a waiting app's band: half-width and half-height, shares of the height
pub(super) const GLY: f32 = 0.04;
pub(super) const BOOST: f32 = 0.45; // a waiting app's patch: how much brighter the water's own light is there
/// The shafts' brightest, typically. The mock scaled the shafts by the
/// brightest on screen each frame (0.39 to 0.69, half the time over 0.48);
/// a graphics card can't cheaply find that, so this fixed value stands in.
pub(super) const AREF: f32 = 0.48;
/// a point's cross of light, beside its round glow (shimmer's is 0.55)
pub(super) const FLARE: f32 = 0.3;
pub(super) const POINT: f32 = 2.4;
pub(super) const SP: f32 = 0.479_425_5; // sin(PITCH)
pub(super) const CP: f32 = 0.877_582_6; // cos(PITCH)
/// where waiting apps' bands sit, as shares of the screen
const SPOTS: [[f32; 2]; 8] = [[0.2, 0.62], [0.8, 0.6], [0.5, 0.68], [0.13, 0.4], [0.88, 0.38], [0.64, 0.5], [0.34, 0.48], [0.76, 0.78]];
const MAX_LAMPS: usize = 8;
const MAX_RINGS: usize = 3;

/// The constants as WGSL, from the numbers above (so both renderers use the same)
fn consts() -> String {
    let f = |name: &str, v: f32| format!("const {name} = {v:?};\n");
    [
        f("ETA", ETA),
        f("DEPTH", DEPTH),
        f("PITCH", PITCH),
        f("UFOV", UFOV),
        f("UTOL2", UTOL2),
        f("FOG", FOG),
        f("LOW0", LOW0),
        f("LOW1", LOW1),
        f("MIR", MIR),
        f("HAZE", HAZE),
        f("CLEAR", CLEAR),
        f("NETG", NETG),
        f("RAYG", RAYG),
        f("FOC", FOC),
        format!("const STEPS = {STEPS};\n"),
        f("REACH", REACH),
        f("HRMS", HRMS),
        f("GLX", GLX),
        f("GLY", GLY),
        f("BOOST", BOOST),
        f("AREF", AREF),
        f("FLARE", FLARE),
        f("POINT", POINT),
        f("SP", SP),
        f("CP", CP),
    ]
    .concat()
}

/// The palettes (palettes.js UNDERSEA): sky, sun, haze, deep, dark, ray; the
/// sun's elevation and azimuth (right of ahead); night's moon is a dimmer sun
pub(super) struct Palette {
    pub colours: [[f32; 3]; 6],
    pub sun_e: f32,
    pub sun_a: f32,
}
fn palette(opts: &Opts) -> Palette {
    let p = |colours: [[f32; 3]; 6], sun_e: f32, sun_a: f32, dim: f32| {
        let mut colours = colours;
        for k in [0, 1, 5] {
            colours[k] = colours[k].map(|v| v * dim); // sky, sun and rays
        }
        Palette { colours, sun_e, sun_a }
    };
    match opts.get("tint").map(String::as_str) {
        Some("morning") => p([[1.0, 0.86, 0.7], [1.0, 0.94, 0.8], [0.02, 0.07, 0.14], [0.0, 0.03, 0.07], [0.0, 0.006, 0.016], [1.0, 0.82, 0.62]], 0.3, -0.3, 1.0),
        Some("dusk") => p([[1.0, 0.82, 0.72], [1.0, 0.95, 0.85], [0.12, 0.07, 0.2], [0.04, 0.02, 0.09], [0.008, 0.003, 0.02], [1.0, 0.75, 0.6]], 0.26, 0.32, 1.0),
        Some("night") => p([[0.42, 0.55, 0.85], [0.8, 0.85, 0.95], [0.0, 0.012, 0.05], [0.0, 0.006, 0.03], [0.0, 0.002, 0.01], [0.3, 0.4, 0.7]], 0.42, 0.18, 0.55),
        Some("green") => p([[0.65, 1.0, 0.82], [0.92, 1.0, 0.95], [0.01, 0.17, 0.1], [0.0, 0.06, 0.03], [0.0, 0.008, 0.004], [0.45, 1.0, 0.7]], 0.42, 0.18, 1.0),
        // noon: the default
        _ => p([[0.55, 0.9, 1.0], [0.95, 1.0, 1.0], [0.0, 0.1, 0.2], [0.0, 0.045, 0.11], [0.0, 0.008, 0.024], [0.45, 0.85, 1.0]], 0.62, 0.05, 1.0),
    }
}

// Textures: RAW0 (glyph light, point, surface light, on the surface), RAW1 (wash),
// L2 (colour), the shafts (half size), and the mixed L0 and L1 the screen pass reads
const PASSES: &[PassSpec] = &[
    PassSpec { entry: "fs_light", uniform: true, out: &[0, 1, 2], ins: &[], atlas: None, sampler: None },
    PassSpec { entry: "fs_shaft", uniform: true, out: &[3], ins: &[], atlas: None, sampler: None },
    PassSpec { entry: "fs_mix", uniform: true, out: &[4, 5], ins: &[(6, 0), (7, 1), (8, 3)], atlas: None, sampler: None },
    PassSpec { entry: "fs_screen", uniform: true, out: &[], ins: &[(1, 4), (2, 5), (3, 2)], atlas: Some(4), sampler: Some(5) },
];

/// A waiting app's band this frame
struct Lamp {
    source: Option<String>,
    col: [f32; 3],
    lit: f32,
    sx: f32,
    sy: f32,
}

struct Undersea {
    draws: Draws,
    dims: Dims,
    pal: Palette,
    rest: Rest,
}

pub fn undersea(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    make(Some(gpu), to, opts)
}
pub fn undersea_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(make(None, to, opts))
}
fn make(gpu: Device, to: Target, opts: &Opts) -> Box<dyn Painter> {
    let dims = Dims::new(to.px_w, to.px_h, to.dpr, SIZE);
    let draws = match gpu {
        None => Draws::Cpu(Box::new(cpu::GlowCpu::new(dims, RAMP, cpu::Kind::Undersea, cpu::Waves::new(CALM), None))),
        Some(gpu) => {
            let tables = wave_tables(CALM);
            let consts = consts();
            let parts = [include_str!("../../common.wgsl"), &tables, &consts, include_str!("../../glow.wgsl"), include_str!("../undersea.wgsl")];
            let half = TexSpec { size: Some((dims.cols.div_ceil(2), dims.rows.div_ceil(2))), format: HALF };
            let raw0 = TexSpec { size: None, format: FULL };
            let made = [raw0, CELLS, CELLS, half, CELLS, CELLS];
            Draws::Gpu(Layers::new(gpu, to.format, dims, "undersea", &parts, RAMP, &made, vec![], PASSES, X_LEN))
        }
    };
    Box::new(Undersea { draws, dims, pal: palette(opts), rest: Rest::default() })
}

impl Painter for Undersea {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Gpu(gpu, target), f)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        let f = self.frame(look);
        self.draws.draw(Out::Cpu(frame), f)
    }
}

/// The sun in the air, and its light's direction in the water (towards it)
pub(super) fn sun(pal: &Palette) -> ([f32; 3], [f32; 3]) {
    let (e, a) = (pal.sun_e, pal.sun_a);
    let v = [a.sin() * e.cos(), e.sin(), a.cos() * e.cos()];
    let (x, z) = (v[0] / ETA, v[2] / ETA);
    (v, [x, (1.0 - x * x - z * z).sqrt(), z])
}

impl Undersea {
    fn frame(&mut self, look: &Look) -> Drawn {
        let (d, apps, now, t) = (self.dims, look.apps, look.now, look.t as f32);
        let mut x = vec![[0.0f32; 4]; X_LEN];
        phases(look.t, &mut x);
        for (k, c) in self.pal.colours.iter().enumerate() {
            x[3 + k] = [c[0], c[1], c[2], 0.0];
        }
        let (sunv, sl) = sun(&self.pal);
        x[9] = [sunv[0], sunv[1], sunv[2], 0.0];
        x[10] = [sl[0], sl[1], sl[2], 0.0];
        // rings: messages for apps with nothing waiting, the newest three
        let rings: Vec<_> = apps.messages.iter().filter(|m| m.i >= 8).collect();
        for (j, m) in rings.iter().rev().take(MAX_RINGS).rev().enumerate() {
            let age = (now - m.t0) as f32;
            let k = (hash3((m.t0 * 1000.0).floor() as i64 as i32, 5, 1) * 1000.0).floor() as i32;
            let on = smooth(0.0, 0.3, age) * (-age / 2.6).exp();
            x[11 + j] = [(hash3(k, 1, 2) - 0.5) * 3.0, 3.5 + 3.0 * hash3(k, 3, 4), 0.2 + 1.1 * age, on];
            x[14 + j] = [m.colour[0], m.colour[1], m.colour[2], 0.0];
        }
        // waiting apps' bands, drifting a little
        let place = |i: usize| {
            let k = i % MAX_LAMPS;
            let kf = k as f32;
            let sx = (SPOTS[k][0] + 0.008 * (t * 0.21 + kf * 2.3).sin()) * d.w;
            let sy = (SPOTS[k][1] + 0.012 * (t * 0.33 + kf * 1.7).sin()) * d.h + 0.3 * d.ch * (t * 0.7 + kf * 1.9).sin();
            (sx, sy)
        };
        let mut lamps: Vec<Lamp> = Vec::new();
        for a in apps.waiting.iter().take(MAX_LAMPS) {
            let mut lit = apps.lit(a, now);
            // a message for this app: its band flares, and fades over the afterglow
            for m in apps.messages.iter().filter(|m| m.source == a.source && m.i < 8) {
                lit *= 1.0 + 0.6 * apps.glow(m, now);
            }
            lit *= self.rest.drain(&a.source, now);
            let (sx, sy) = place(a.i);
            lamps.push(Lamp { source: Some(a.source.clone()), col: a.colour, lit, sx, sy });
        }
        for l in &apps.leaving {
            if lamps.len() < MAX_LAMPS {
                let (sx, sy) = place(l.i);
                lamps.push(Lamp { source: None, col: l.colour, lit: 0.5 * apps.left(l, now).powi(2), sx, sy });
            }
        }
        for (j, l) in lamps.iter().enumerate() {
            x[17 + j] = [l.sx, l.sy, l.lit, 0.0];
            x[25 + j] = [l.col[0], l.col[1], l.col[2], 0.0];
        }
        // the cursor anywhere on a band
        let hit = look.cursor.and_then(|(cx, cy)| {
            lamps.iter().find_map(|l| {
                let (ex, ey) = ((cx - l.sx) / (GLX * d.h), (cy - l.sy) / (GLY * d.h));
                l.source.clone().filter(|_| ex * ex + ey * ey < 1.0)
            })
        });
        self.rest.set(hit.as_deref(), now);
        let flash = apps.flash(now);
        Drawn { t, flash: if flash < 0.004 { 0.0 } else { flash }, n: 0.0, x, hit }
    }
}
