//! The black cat wallpaper: a kitten as black as the wallpaper, seen only by
//! its light. The moonlight behind it (up and to the right) catches its edge
//! and fur as a rim, and two big round eyes glow, blink and follow what moves.
//! Every half minute it changes pose (sitting, loaf, asleep, stretch): the rim
//! breaks into specks that drift and settle into the new outline while the
//! eyes glide across. Now and then an ear flicks. A faint field of stars.
//!
//! Reactions: a message lights the eyes (and a little of the rim) in the app's
//! colour; a waiting app is a firefly in its colour drifting near the cat,
//! which the eyes follow; rest the cursor on it 0.8 s and it flies off. A
//! flash brightens the rim.
//!
//! Drawn the world map's way: every character cell worked out on the CPU each
//! frame, then the graphics card (worldmap.wgsl) or the CPU (worldmap/cpu.rs)
//! turns the same cells into pixels, over a soft glow (worldmap/glow.rs).
//!
//!   ?tint=nooshie|sylvester|mishka|green (lucky is the default; named after real cats)    ?pose=sitting|loaf|asleep|stretch (only that pose; none = all of them in turn)

mod poses;

use super::worldmap::{cell_texture, cpu, glow};
use super::{Device, Look, Opts, Out, Painter, Target, night};
use crate::apps::Apps;
use crate::cpu::Frame;
use crate::gpu::{Dims, FULL, FontSize, Gpu, Layers, PassSpec};
use crate::noise::{hash, smooth, vnoise};
use poses::{Edge, Eye, Grid, POSES, Place};
use std::f32::consts::{PI, TAU};

type Rgb = [f32; 3];

/// Fine characters: an outline needs every row it can get
const FONT: FontSize = FontSize { rows: 120.0, min: 6.0, max: 10.0, line: 1.1 };
/// The characters by brightness (and the stars' `.` and `+`)
const GLYPHS: &str = ".:-=+*#%@";
/// Towards the moon, on the screen (y down)
const LIGHT: [f32; 2] = [0.62, -0.78];
/// How long the cat holds a pose, and how long a change of pose takes, seconds
const HOLD: f64 = 30.0;
const CHANGE: f64 = 5.5;
const CYCLE: f64 = HOLD + CHANGE;
/// how many outlines a swishing tail is drawn from (the light blends between neighbours)
const TAIL_STEPS: usize = 9;

/// The tail's place (-1 to 1 of its swing) at step f of n
fn sway_of(f: usize, n: usize) -> f32 {
    if n < 2 { 0.0 } else { 2.0 * f as f32 / (n - 1) as f32 - 1.0 }
}
/// How many specks carry the outline from one pose to the next
const SPECKS: usize = 1300;
/// Under this brightness light breaks up into scattered specks
const FAINT: f32 = 0.18;
/// How much of the light's colour the glow behind the characters carries
const WASH: f32 = 0.34;

/// palettes.js BLACKCAT: the rim's colour at the top of the cat and at its feet, and the eyes'
struct Palette {
    a: Rgb,
    b: Rgb,
    eye: Rgb,
}

fn palette(opts: &Opts) -> Palette {
    match opts.get("tint").map_or("", String::as_str) {
        "green" => Palette { a: [0.85, 1.0, 0.93], b: [0.2, 1.0, 0.6], eye: [0.78, 1.0, 0.35] },
        "nooshie" => Palette { a: [0.95, 0.96, 1.0], b: [0.56, 0.6, 0.68], eye: [1.0, 0.56, 0.2] },
        "sylvester" => Palette { a: [1.0, 0.85, 0.55], b: [1.0, 0.42, 0.2], eye: [0.55, 1.0, 0.45] },
        "mishka" => Palette { a: [1.0, 0.86, 0.68], b: [0.74, 0.5, 0.32], eye: [1.0, 0.84, 0.3] },
        // the default, after the friend's cat Lucky: warm lamp light on top, the monitors' blue lower down, amber eyes
        _ => Palette { a: [1.0, 0.7, 0.42], b: [0.35, 0.55, 1.0], eye: [0.95, 0.6, 0.24] },
    }
}

fn mix(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}
fn mix3(a: Rgb, b: Rgb, f: f32) -> Rgb {
    [mix(a[0], b[0], f), mix(a[1], b[1], f), mix(a[2], b[2], f)]
}

/// Where the cat is in its round of poses
#[derive(Clone, Copy)]
enum Moment {
    /// holding a pose
    Still(usize),
    /// changing from one pose to the next, `s` from 0 to 1
    Changing { from: usize, to: usize, s: f32 },
}

/// One speck carrying the outline from one pose to the next
struct Speck {
    from: [f32; 2],
    to: [f32; 2],
    q0: f32,
    q1: f32,
    /// when it sets off (a share of the change), which way it drifts, how far
    delay: f32,
    drift: f32,
    far: f32,
}

/// The specks of one change of pose, and how bright a speck is in each pose
struct Specks {
    from: usize,
    to: usize,
    specks: Vec<Speck>,
    w_from: f32,
    w_to: f32,
}

/// A faint star: its cell, brightness and twinkle
struct Star {
    i: usize,
    level: f32,
    phase: f32,
}

enum Draws {
    Gpu { layers: Layers, cells: wgpu::Texture, glow: wgpu::Texture },
    Cpu(cpu::Draw),
}

pub struct BlackCat {
    g: Grid,
    pal: Palette,
    /// the pose's box on the screen
    at: Place,
    /// the one pose picked in Settings, held all the time; None = every pose in turn
    only: Option<usize>,
    /// each pose's outline, and the same with an ear flicked back: one for a
    /// pose whose tail stays still, TAIL_STEPS across its swing for one that swishes
    fields: Vec<Vec<Vec<Edge>>>,
    twitched: Vec<Vec<Vec<Edge>>>,
    stars: Vec<Star>,
    specks: Option<Specks>,
    /// each cell's light this frame: how much, and its colour times that
    lum: Vec<f32>,
    rgb: Vec<Rgb>,
    /// what goes to the screen: per cell red, green, blue and the glyph's slot (0 blank)
    cell: Vec<u8>,
    /// the glow behind the characters, before and after it is blurred
    wash: Vec<glow::Px>,
    spare: Vec<glow::Px>,
    picture: Vec<[f32; 4]>,
    /// the waiting app the cursor is resting on, since when (its firefly dims)
    resting: Option<(String, f64)>,
    draws: Draws,
}

pub fn blackcat(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    Box::new(BlackCat::new(Some(gpu), to, opts))
}
/// The same drawn on the CPU
pub fn blackcat_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(Box::new(BlackCat::new(None, to, opts)))
}

impl BlackCat {
    fn new(gpu: Device, to: Target, opts: &Opts) -> BlackCat {
        let dims = Dims::new(to.px_w, to.px_h, to.dpr, FONT);
        let g = Grid { cols: dims.cols as usize, rows: dims.rows as usize, cw: dims.cw, ch: dims.ch, w: dims.w, h: dims.h };
        let n = g.cols * g.rows;
        // the cat stands two thirds of the screen tall, in the middle, its feet a tenth up from the bottom
        let cat_h = (g.h * 0.66).min(g.w * 0.62);
        let s = cat_h / 1000.0;
        let at = Place { s, x: g.w * 0.5 - 500.0 * s, y: g.h * 0.9 - 950.0 * s };
        let steps = |p: &poses::Pose, twitch: bool| -> Vec<Vec<Edge>> {
            let n = if p.swing > 0.0 { TAIL_STEPS } else { 1 };
            (0..n).map(|f| poses::outline(&(p.shapes)(twitch, sway_of(f, n)), at, g)).collect()
        };
        let fields = POSES.iter().map(|p| steps(p, false)).collect();
        let twitched = POSES.iter().map(|p| steps(p, true)).collect();
        let stars = (0..n / 320)
            .map(|k| {
                let k = k as i32;
                let (c, r) = ((hash(k, 1, 900) * g.cols as f64) as usize, (hash(k, 2, 900) * g.rows as f64) as usize);
                Star { i: r.min(g.rows - 1) * g.cols + c.min(g.cols - 1), level: 0.1 + 0.26 * (hash(k, 3, 900) as f32).powi(3), phase: hash(k, 4, 900) as f32 * TAU }
            })
            .collect();
        let draws = match gpu {
            Some(gpu) => {
                let cells = cell_texture(gpu, &dims, wgpu::TextureFormat::Rgba8Unorm);
                let glow = cell_texture(gpu, &dims, FULL);
                // the world map's picture: crisp characters over a soft glow (and no city halos)
                let parts = [include_str!("../common.wgsl"), "const DIRECT = true;\nconst BYTES = true;\nconst SOFT = false;\nconst CRT = false;\n", include_str!("../night.wgsl"), include_str!("worldmap.wgsl")];
                let passes = [PassSpec { entry: "fs_map", uniform: true, out: &[], ins: &[(1, 0), (3, 1)], atlas: Some(2), sampler: None }];
                let views = vec![cells.create_view(&Default::default()), glow.create_view(&Default::default())];
                Draws::Gpu { layers: Layers::new(gpu, to.format, dims, "blackcat", &parts, GLYPHS, &[], views, &passes, night::X_LEN), cells, glow }
            }
            None => Draws::Cpu(cpu::Draw::new(&dims, GLYPHS)),
        };
        let only = opts.get("pose").and_then(|p| POSES.iter().position(|q| q.name == p));
        BlackCat {
            g,
            pal: palette(opts),
            at,
            only,
            fields,
            twitched,
            stars,
            specks: None,
            lum: vec![0.0; n],
            rgb: vec![[0.0; 3]; n],
            cell: vec![0; n * 4],
            wash: vec![[0.0; 4]; n],
            spare: Vec::new(),
            picture: vec![[0.0; 4]; n],
            resting: None,
            draws,
        }
    }

    /// Where a swishing tail is at scene time t, -1 to 1 of its swing: a slow
    /// lazy swish, bigger and smaller by turns, still at the start and end of a
    /// held pose so it changes pose with its tail at rest
    fn swish(&self, t: f64) -> f32 {
        let calm = match self.only {
            Some(_) => 1.0,
            None => {
                let p = (t - 20.0).max(0.0) % CYCLE;
                smooth(0.0, 2.0, p as f32) * smooth(HOLD as f32, HOLD as f32 - 2.0, p as f32)
            }
        };
        ((t * TAU as f64 / 5.2).sin() * (0.6 + 0.4 * (t * 0.37).sin())) as f32 * calm
    }

    /// Where the cat is in its round of poses at scene time t (the clock starts at 20)
    fn moment(&self, t: f64) -> Moment {
        if let Some(p) = self.only {
            return Moment::Still(p);
        }
        let u = (t - 20.0).max(0.0);
        let k = (u / CYCLE).floor();
        let (p, cur) = (u - k * CYCLE, k as usize % POSES.len());
        if p < HOLD { Moment::Still(cur) } else { Moment::Changing { from: cur, to: (cur + 1) % POSES.len(), s: ((p - HOLD) / CHANGE) as f32 } }
    }

    /// How bright a cell near the outline is: a rim just inside the edge facing
    /// the moon and a faint halo outside, the fur making the rim's width uneven
    /// (stirring slowly)
    fn rim(&self, e: &Edge, t: f64) -> f32 {
        let facing = 0.2 + 0.8 * smooth(-0.35, 0.85, e.nx * LIGHT[0] + e.ny * LIGHT[1]);
        let fur = vnoise(e.c as f64 * 0.55 + t * 0.15, e.r as f64 * 0.9 - t * 0.1, 3) as f32;
        let ch = self.g.ch;
        if e.d < 0.0 { 1.5 * facing * (e.d / (ch * (0.55 + 1.1 * fur))).exp() } else { 0.3 * facing * (-e.d / (0.55 * ch)).exp() * (0.4 + 0.6 * fur) }
    }

    fn add(&mut self, i: usize, w: f32, c: Rgb) {
        self.lum[i] += w;
        let l = &mut self.rgb[i];
        *l = [l[0] + w * c[0], l[1] + w * c[1], l[2] + w * c[2]];
    }

    /// Light spread over the four cells round a point (CSS px)
    fn splat(&mut self, x: f32, y: f32, w: f32, c: Rgb) {
        let (fx, fy) = (x / self.g.cw - 0.5, y / self.g.ch - 0.5);
        let (c0, r0) = (fx.floor(), fy.floor());
        if c0 < 0.0 || r0 < 0.0 || c0 as usize + 1 >= self.g.cols || r0 as usize + 1 >= self.g.rows {
            return;
        }
        let (ux, uy) = (fx - c0, fy - r0);
        let i = r0 as usize * self.g.cols + c0 as usize;
        let cols = self.g.cols;
        self.add(i, w * (1.0 - ux) * (1.0 - uy), c);
        self.add(i + 1, w * ux * (1.0 - uy), c);
        self.add(i + cols, w * (1.0 - ux) * uy, c);
        self.add(i + cols + 1, w * ux * uy, c);
    }

    /// One pose's rim (its tail at `step` of its swing), `amount` of it, the
    /// colour pulled `tint` of the way to `towards`
    fn add_field(&mut self, pose: usize, flicked: bool, step: usize, amount: f32, t: f64, tint: f32, towards: Rgb) {
        let field = std::mem::take(if flicked { &mut self.twitched[pose][step] } else { &mut self.fields[pose][step] });
        for e in &field {
            let w = self.rim(e, t) * amount;
            if w < 0.004 {
                continue;
            }
            let c = mix3(mix3(self.pal.a, self.pal.b, e.q), towards, tint);
            self.add(e.i as usize, w, c);
        }
        *(if flicked { &mut self.twitched[pose][step] } else { &mut self.fields[pose][step] }) = field;
    }

    /// Points on a pose's lit outline, more where it is brighter, and how bright each is
    fn sample(&self, pose: usize, seed: i32) -> (Vec<([f32; 2], f32)>, f32) {
        let (cw, ch) = (self.g.cw, self.g.ch);
        let lit: Vec<(&Edge, f32)> = self.fields[pose][self.fields[pose].len() / 2].iter().filter(|e| e.d < 0.5 * ch).map(|e| (e, self.rim(e, 0.0))).collect();
        let sum: f32 = lit.iter().map(|x| x.1).sum();
        let mut out = Vec::with_capacity(SPECKS);
        let (mut acc, mut k) = (0.0, 0);
        for (e, w) in lit {
            acc += w;
            while k < SPECKS && (k as f32 + hash(k as i32, seed, 5) as f32) / SPECKS as f32 * sum <= acc {
                out.push(([(e.c + 0.5) * cw, (e.r + 0.5) * ch], e.q));
                k += 1;
            }
        }
        let last = out.last().copied().unwrap_or(([self.g.w / 2.0, self.g.h / 2.0], 0.0));
        out.resize(SPECKS, last);
        (out, sum / SPECKS as f32)
    }

    /// The specks for a change from one pose to the next: both outlines sampled,
    /// each sorted round its middle, paired in that order
    fn make_specks(&self, from: usize, to: usize) -> Specks {
        let (mut a, w_from) = self.sample(from, 1);
        let (mut b, w_to) = self.sample(to, 2);
        let centre = |p: &[([f32; 2], f32)]| {
            let n = p.len() as f32;
            p.iter().fold([0.0, 0.0], |s, v| [s[0] + v.0[0] / n, s[1] + v.0[1] / n])
        };
        let (ca, cb) = (centre(&a), centre(&b));
        let angle = |v: &([f32; 2], f32), c: [f32; 2]| (v.0[1] - c[1]).atan2(v.0[0] - c[0]);
        a.sort_by(|u, v| angle(u, ca).total_cmp(&angle(v, ca)));
        b.sort_by(|u, v| angle(u, cb).total_cmp(&angle(v, cb)));
        let specks = a
            .iter()
            .zip(&b)
            .enumerate()
            .map(|(i, (p, o))| {
                let k = i as i32;
                Speck {
                    from: p.0,
                    to: o.0,
                    q0: p.1,
                    q1: o.1,
                    delay: 0.28 * smooth(-1.0, 1.0, (i as f32 / SPECKS as f32 * TAU).sin()) + 0.06 * hash(k, 3, 7) as f32,
                    drift: hash(k, 4, 7) as f32 * TAU,
                    far: 0.5 + hash(k, 5, 7) as f32,
                }
            })
            .collect();
        Specks { from, to, specks, w_from, w_to }
    }

    /// The rim this frame: a pose held (an ear flicking now and then), or the
    /// specks carrying it to the next
    fn light_rim(&mut self, moment: Moment, t: f64, bright: f32, tint: f32, towards: Rgb) {
        match moment {
            Moment::Still(cur) => {
                self.specks = None;
                let p = (t + 4.0) % 9.5;
                let k = if p < 0.08 {
                    p / 0.08
                } else if p < 0.3 {
                    1.0
                } else if p < 0.5 {
                    1.0 - (p - 0.3) / 0.2
                } else {
                    0.0
                } as f32;
                let amount = (0.94 + 0.06 * (t * 0.7).sin() as f32) * bright;
                // the tail between two of its steps, the light shared between them
                let n = self.fields[cur].len();
                let x = (self.swish(t) + 1.0) * 0.5 * (n - 1) as f32;
                let s0 = (x.floor() as usize).min(n - 1);
                let s1 = (s0 + 1).min(n - 1);
                let b = x - s0 as f32;
                for (flicked, share) in [(false, 1.0 - k), (true, k)] {
                    if share > 0.0 {
                        self.add_field(cur, flicked, s0, amount * share * (1.0 - b), t, tint, towards);
                        if b > 0.0 {
                            self.add_field(cur, flicked, s1, amount * share * b, t, tint, towards);
                        }
                    }
                }
            }
            Moment::Changing { from, to, s } => {
                let (rf, rt) = (self.fields[from].len() / 2, self.fields[to].len() / 2); // tails at rest
                self.add_field(from, false, rf, (1.0 - smooth(0.0, 0.12, s)) * bright, t, tint, towards);
                self.add_field(to, false, rt, smooth(0.86, 1.0, s) * bright, t, tint, towards);
                if !self.specks.as_ref().is_some_and(|k| k.from == from && k.to == to) {
                    self.specks = Some(self.make_specks(from, to));
                }
                let shown = smooth(0.0, 0.12, s) * (1.0 - smooth(0.86, 1.0, s)) * bright;
                if shown <= 0.0 {
                    return;
                }
                let specks = self.specks.take().unwrap();
                let h = self.g.h;
                for p in &specks.specks {
                    let lp = ((s - p.delay) / 0.62).clamp(0.0, 1.0);
                    let e = lp * lp * (3.0 - 2.0 * lp);
                    let lift = (PI * lp).sin();
                    // (wrapped, so the sines keep their precision after days)
                    let wt = (t % 10_000.0) as f32;
                    let dx = (p.drift + wt * 0.5).cos() * p.far * 0.045 * h;
                    let dy = ((p.drift + wt * 0.4).sin() * 0.5 - 0.9) * p.far * 0.04 * h;
                    let (x, y) = (mix(p.from[0], p.to[0], e) + dx * lift, mix(p.from[1], p.to[1], e) + dy * lift);
                    let w = shown * mix(specks.w_from, specks.w_to, e) * (1.0 - 0.3 * lift);
                    // one cell each: a speck, not a fog
                    let (c, r) = ((x / self.g.cw).floor(), (y / self.g.ch).floor());
                    if c >= 0.0 && r >= 0.0 && (c as usize) < self.g.cols && (r as usize) < self.g.rows {
                        let colour = mix3(self.pal.a, self.pal.b, mix(p.q0, p.q1, e));
                        self.add(r as usize * self.g.cols + c as usize, w, colour);
                    }
                }
                self.specks = Some(specks);
            }
        }
    }

    /// Where the eyes are and how open, through a blink or a change of pose
    fn eyes_at(moment: Moment, t: f64) -> [Eye; 2] {
        match moment {
            Moment::Still(cur) => {
                let p = t % 7.3;
                let blink = if p < 0.22 { ((p - 0.11).abs() / 0.11) as f32 } else { 1.0 };
                POSES[cur].eyes.map(|e| Eye { open: e.open * blink, ..e })
            }
            Moment::Changing { from, to, s } => {
                let s = smooth(0.0, 1.0, s);
                let lid = 1.0 - 0.6 * (PI * s).sin();
                let (a, b) = (POSES[from].eyes, POSES[to].eyes);
                [0, 1].map(|k| {
                    let (e, o) = (a[k], b[k]);
                    // an eye not seen in one of the two poses fades where it is
                    // rather than sliding onto the other eye
                    if o.open == 0.0 && k > 0 {
                        Eye { open: e.open * lid * (1.0 - smooth(0.0, 0.35, s)), ..e }
                    } else if e.open == 0.0 && k > 0 {
                        Eye { open: o.open * lid * smooth(0.65, 1.0, s), ..o }
                    } else {
                        Eye { x: mix(e.x, o.x, s), y: mix(e.y, o.y, s), a: mix(e.a, o.a, s), b: mix(e.b, o.b, s), open: mix(e.open, o.open, s) * lid }
                    }
                })
            }
        }
    }

    /// Big round eyes: the lid comes down from the top, a wide pupil that
    /// follows `look` (-0.45..0.45), a white catchlight, a little glow round them
    fn light_eyes(&mut self, moment: Moment, t: f64, colour: Rgb, lit: f32, message: f32, look: f32) {
        let (cw, ch, at) = (self.g.cw, self.g.ch, self.at);
        for e in Self::eyes_at(moment, t) {
            if e.open < 0.03 {
                continue;
            }
            let (ex, ey, a, b) = (at.x + e.x * at.s, at.y + e.y * at.s, e.a * at.s, e.b * at.s);
            let c0 = ((ex - a) / cw).floor() as i32;
            let c1 = ((ex + a) / cw).ceil() as i32;
            let r0 = ((ey - b) / ch).floor() as i32 - 1;
            let r1 = ((ey + b) / ch).ceil() as i32 + 1;
            let lid_y = 1.0 - 2.0 * e.open;
            for r in r0..=r1 {
                for c in c0..=c1 {
                    if c < 0 || r < 0 || c as usize >= self.g.cols || r as usize >= self.g.rows {
                        continue;
                    }
                    let (u, v) = (((c as f32 + 0.5) * cw - ex) / a, ((r as f32 + 0.5) * ch - ey) / b);
                    let inside = smooth(1.08, 0.84, u.hypot(v)) * smooth(lid_y - 0.14, lid_y + 0.14, v);
                    if inside <= 0.0 {
                        continue;
                    }
                    let pupil = 0.16 + 0.84 * smooth(0.42, 0.56, ((u - look * 0.7) * 1.05).hypot(v - 0.06));
                    let glint = smooth(0.26, 0.12, (u - look * 0.7 + 0.2).hypot((v + 0.28) * 0.9)) * smooth(lid_y + 0.05, lid_y + 0.3, -0.28);
                    let w = lit * inside * pupil * (0.65 + 0.35 * (v + 1.0) / 2.0);
                    let i = r as usize * self.g.cols + c as usize;
                    self.add(i, w, colour);
                    self.add(i, 2.4 * glint, [1.0; 3]);
                }
            }
            for k in 0..18 {
                let an = hash(k, 1, 77) as f32 * TAU;
                let d = 1.0 + hash(k, 2, 77) as f32 * 2.2;
                self.splat(ex + an.cos() * a * d, ey + an.sin() * a * d * 0.6, 0.05 * e.open * (1.0 + message), colour);
            }
        }
    }

    /// Where a waiting app's firefly is at scene time t: drifting slowly across
    /// the screen at about the height of the cat's head (in the pose's units,
    /// so on a tall screen it stays near the cat)
    fn firefly_at(&self, i: usize, t: f64) -> (f32, f32) {
        let k = i as f64;
        let x = self.g.w * (0.5 + 0.28 * (t * 0.04 + 1.0 + k * 2.4).sin()) as f32;
        let y = self.at.y + self.at.s * (223.0 + 121.0 * (t * 0.07 + k * 1.7).sin() as f32);
        (x, y)
    }

    /// A firefly: a small cloud of light at (x, y)
    fn firefly(&mut self, x: f32, y: f32, i: usize, w: f32, colour: Rgb) {
        let (cw, ch) = (self.g.cw, self.g.ch);
        for k in 0..26 {
            let an = hash(k, 1, 55 + i as i32) as f32 * TAU;
            let d = (hash(k, 2, 55 + i as i32) as f32).powf(1.5) * 3.6;
            self.splat(x + an.cos() * d * cw, y + an.sin() * d * ch * 0.6, 0.75 * w, colour);
        }
    }

    /// The waiting apps' fireflies; a seen one flies off up and fades
    fn light_fireflies(&mut self, look: &Look) {
        let (t, now, apps) = (look.t, look.now, look.apps);
        for k in 0..apps.waiting.len() {
            let a = &apps.waiting[k];
            let (x, y) = self.firefly_at(a.i, t);
            // the cursor resting on it dims it, as it is being seen
            let rest = match &self.resting {
                Some((s, since)) if *s == a.source => ((now - since) / 0.8).min(1.0) as f32,
                _ => 0.0,
            };
            // a new message for it makes it flare
            let flare = apps.messages.iter().filter(|m| m.source == a.source).map(|m| apps.glow(m, now)).fold(0.0, f32::max);
            let w = apps.lit(a, now) * (0.75 + 0.25 * (t * 2.1 + a.i as f64).sin() as f32) * (1.0 - 0.6 * rest) * (1.0 + 0.8 * flare);
            self.firefly(x, y, a.i, w, a.colour);
        }
        let s = self.g.h / 900.0;
        for l in &apps.leaving {
            let gone = (now - l.t0) as f32;
            let (x, y) = self.firefly_at(l.i, t - gone as f64);
            let w = apps.left(l, now).max(0.0) * 0.8;
            self.firefly(x + 24.0 * s * gone, y - 72.0 * s * gone, l.i, w, l.colour);
        }
    }

    /// Each cell's character and colour, the stars, and the glow behind
    fn characters_and_glow(&mut self, t: f64) {
        let (cols, rows) = (self.g.cols, self.g.rows);
        self.cell.fill(0);
        self.wash.fill([0.0; 4]);
        let slot = |g: char| GLYPHS.chars().position(|c| c == g).map_or(0, |k| k as u8 + 1);
        let ramp: Vec<u8> = GLYPHS.chars().map(slot).collect();
        // the box round every lit cell: the glow is only worked out there
        let (mut x0, mut y0, mut x1, mut y1) = (cols, rows, 0, 0);
        for i in 0..self.lum.len() {
            let l = self.lum[i];
            if l <= 0.0 {
                continue;
            }
            let (c, r) = (i % cols, i / cols);
            (x0, y0, x1, y1) = (x0.min(c), y0.min(r), x1.max(c + 1), y1.max(r + 1));
            let rgb = self.rgb[i];
            let k = (1.0 - (-1.5 * l).exp()) / l;
            self.wash[i] = [(rgb[0] * k).min(1.0), (rgb[1] * k).min(1.0), (rgb[2] * k).min(1.0), 0.0];
            if l < 0.03 {
                continue;
            }
            let v = 1.0 - (-1.7 * l).exp();
            // faint light breaks up into scattered specks
            if v < FAINT && hash(c as i32, r as i32, 11) as f32 > (v / FAINT).powf(1.3) {
                continue;
            }
            let level = ((v.powf(0.85) * 9.0) as usize).min(8);
            let k = (0.12 + 1.05 * v.powf(1.4)) / l;
            let white = 0.3 * smooth(0.78, 1.0, v);
            let byte = |x: f32| ((x * k + white) * 255.0).round().clamp(0.0, 255.0) as u8;
            self.cell[i * 4..i * 4 + 4].copy_from_slice(&[byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), ramp[level]]);
        }
        // the stars, where nothing else shines
        let (dot, plus) = (slot('.'), slot('+'));
        let sky_rows = self.floor_row();
        for s in &self.stars {
            if self.lum[s.i] > 0.01 || s.i / cols >= sky_rows {
                continue;
            }
            let g = 255.0 * s.level * (0.75 + 0.25 * ((t % 10_000.0) as f32 * 0.4 + s.phase).sin());
            let (v, b) = (g.round() as u8, (g.round() + 14.0).min(255.0) as u8);
            self.cell[s.i * 4..s.i * 4 + 4].copy_from_slice(&[v, v, b, if s.level > 0.28 { plus } else { dot }]);
        }
        // the glow: the wash blurred 1.6 rows (in whole CSS px; a cell is
        // narrower than it is tall, so it is more cells across)
        let (cw, ch) = (self.g.cw, self.g.ch);
        let px = (ch * 1.6).round();
        if x1 > x0 {
            let (rx, ry) = (glow::reach(px / cw), glow::reach(px / ch));
            let part = glow::Part { x0: x0.saturating_sub(rx), y0: y0.saturating_sub(ry), x1: (x1 + rx).min(cols), y1: (y1 + ry).min(rows) };
            glow::blur(&mut self.wash, &mut self.spare, cols, part, px / cw, px / ch);
        }
        for (p, w) in self.picture.iter_mut().zip(&self.wash) {
            *p = [w[0] * WASH, w[1] * WASH, w[2] * WASH, 0.0];
        }
    }

    /// The waiting app whose firefly the cursor is on
    fn over(&self, look: &Look) -> Option<String> {
        let (mx, my) = look.cursor?;
        let reach = (2.2 * self.g.ch).max(16.0);
        look.apps
            .waiting
            .iter()
            .map(|a| {
                let (x, y) = self.firefly_at(a.i, look.t);
                (a, (mx - x).hypot((my - y) * 1.4))
            })
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(a, _)| a.source.clone())
    }

    fn frame(&mut self, out: &mut Out, look: &Look) -> Option<String> {
        let (t, now, apps) = (look.t, look.now, look.apps);
        let over = self.over(look);
        match (&over, &self.resting) {
            (Some(s), Some((r, _))) if s == r => {}
            (Some(s), _) => self.resting = Some((s.clone(), now)),
            (None, _) => self.resting = None,
        }
        self.lum.fill(0.0);
        self.rgb.fill([0.0; 3]);
        let moment = self.moment(t);
        // the newest message: it lights the eyes and tints the rim
        let (glow, colour) = apps.messages.iter().map(|m| (apps.glow(m, now), m.colour)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, [0.0; 3]));
        let flash = apps.flash(now);
        self.light_rim(moment, t, 1.0 + 0.9 * flash, 0.35 * glow, colour);
        // the eyes follow the newest firefly
        let look_at = newest(apps).map_or(0.0, |i| ((self.firefly_at(i, t).0 - self.g.w / 2.0) / (self.g.w * 0.3)).clamp(-0.45, 0.45));
        self.light_eyes(moment, t, mix3(self.pal.eye, colour, glow), (1.5 + 0.8 * glow) * (1.0 + 0.5 * flash), glow, look_at);
        self.light_ground(t, 1.0 + 0.9 * flash);
        self.light_fireflies(look);
        self.characters_and_glow(t);
        let g = self.g;
        match (&mut self.draws, out) {
            (Draws::Gpu { layers, cells, glow }, Out::Gpu(gpu, target)) => {
                let size = wgpu::Extent3d { width: g.cols as u32, height: g.rows as u32, depth_or_array_layers: 1 };
                let rows_of = |bytes: usize| wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((g.cols * bytes) as u32), rows_per_image: None };
                gpu.queue.write_texture(cells.as_image_copy(), &self.cell, rows_of(4), size);
                gpu.queue.write_texture(glow.as_image_copy(), bytemuck::cast_slice(&self.picture), rows_of(16), size);
                // no halos (worldmap.wgsl's city lights)
                layers.draw(gpu, target, t as f32, 0.0, 0.0, &[[0.0; 4]]);
            }
            (Draws::Cpu(draw), Out::Cpu(frame)) => draw.draw(frame, &self.cell, &self.picture, &[], [0.0; 3]),
            _ => {}
        }
        over
    }
}

impl BlackCat {
    /// The first row of the ground: the one the cat's feet stand in
    fn floor_row(&self) -> usize {
        (((self.at.y + 940.0 * self.at.s) / self.g.ch).floor().max(0.0) as usize).min(self.g.rows)
    }

    /// The pool of light it sits in, so it doesn't float in the dark
    fn light_ground(&mut self, t: f64, bright: f32) {
        let (g, rf) = (self.g, self.floor_row());
        let colour = mix3(self.pal.a, self.pal.b, 0.6);
        let xc = g.w * 0.5;
        for r in rf..g.rows {
            let k = (r - rf) as f32;
            for c in 0..g.cols {
                let x = (c as f32 + 0.5) * g.cw;
                // a soft pool of moonlight round its paws, grainy, the grain drifting slowly
                let (dx, dy) = ((x - xc) / (420.0 * self.at.s), k / 3.5);
                let grain = vnoise(c as f64 * 0.35 + t * 0.02, r as f64 * 1.3, 7) as f32;
                let w = 0.8 * (-dx * dx - dy * dy).exp() * (0.75 + 0.5 * grain);
                if w > 0.004 {
                    self.add(r * g.cols + c, w * bright, colour);
                }
            }
        }
    }
}

/// The place of the app that started waiting last
fn newest(apps: &Apps) -> Option<usize> {
    apps.waiting.iter().max_by(|a, b| a.born.total_cmp(&b.born)).map(|a| a.i)
}

impl Painter for BlackCat {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        self.frame(&mut Out::Gpu(gpu, target), look)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        self.frame(&mut Out::Cpu(frame), look)
    }
}
