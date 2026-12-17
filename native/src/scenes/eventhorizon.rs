//! The event horizon wallpaper: a black hole close up, after the look of a reel
//! by ratscii.art (watched frame by frame; the idea and the method, our own code).
//!
//! One ray per character cell, traced once per screen size round a Schwarzschild
//! hole (u'' = 3u² - u, RK4 in the ray's own plane). Every crossing of the disk
//! plane is kept: radius, angle round the disk and how much the gas's motion
//! brightens it, so the far side arches over the hole by itself. Rays that fall
//! in draw nothing (a clean round hole), and a white crescent hugs it.
//!
//! Each frame, near the hole: streaks in lanes of radius, each lane turning as
//! one piece (so nothing winds up), drawn as strokes along the orbit. Further
//! out: billowing clouds lit from the hole's side, a grid of dots, two drifting
//! copies cross-faded. Over that the reel's busy texture (chips, mottling,
//! colour that varies cell to cell, binary patches, broken strokes, sparkles,
//! dust trails in space), dark gas drifting in front, the hole's light shining
//! out through the gas (a shadow ray behind every clump) and thin threads of
//! light wandering over it.
//!
//! Reactions: a message is a band of its colour drawn in from the rim, then the
//! crescent flares in it; a waiting app is a hot clump in its colour riding a
//! lane near the hole, rest the cursor on it 0.8 s and it fades; a flash
//! brightens everything.
//!
//! Drawn the world map's way: every character cell worked out on the CPU each
//! frame, then the graphics card (worldmap.wgsl) or the CPU (worldmap/cpu.rs)
//! turns the same cells into pixels, over a soft glow (worldmap/glow.rs).
//!
//!   ?tint=fire|cool|teal|green (violet is the default)

use super::worldmap::{cpu, glow};
use super::{Device, Look, Opts, Out, Painter, Target, night};
use crate::cpu::Frame;
use crate::gpu::{Dims, FULL, FontSize, Gpu, HALF, Layers, PassSpec, TexSpec, whole_px};
use crate::noise::{hash, smooth};
use std::f32::consts::{PI, TAU};

type Rgb = [f32; 3];

/// The characters: strokes along the orbit, dots by brightness, the crescent,
/// binary and the reel's odd ones out
const GLYPHS: &str = "-/|\\.·•●=#~01'";
const STROKES: [char; 4] = ['-', '/', '|', '\\'];
const FONT: FontSize = FontSize { rows: 115.0, min: 6.0, max: 11.0, line: 1.12 };

/// The camera: distance (M), height above the disk and roll (radians)
const D: f64 = 16.0;
const EL: f64 = 8.0 * std::f64::consts::PI / 180.0;
const ROLL: f64 = 35.0 * std::f64::consts::PI / 180.0;
/// The shadow's radius as a share of the screen's height (or width, on a tall screen)
const SIZE: f32 = 0.24;
/// The disk's inner and outer edge (M)
const RIN: f32 = 5.0;
const ROUT: f32 = 60.0;
const BC: f64 = 5.196_152_422_706_632; // sqrt(27): the shadow's edge, as an impact parameter
const SPEED: f32 = 2.0;
const GAIN: f32 = 3.2;
/// which side the gas comes towards us from (-1: the left)
const DOP: f64 = -1.0;
/// rows of black between the crescent and the disk
const GAPR: f32 = 1.8;
/// the crescent: brightness, width (rows), how fast it thins away from its middle, where its middle is
const RINGB: f32 = 2.6;
const RINGW: f32 = 3.4;
const RSIDE: f32 = 1.4;
const CRESA: f32 = 235.0 * PI / 180.0;
/// streak lanes over the whole disk, in log radius
const NL: f32 = 46.0;
/// seconds a cloud copy drifts before it starts again
const PERIOD: f32 = 70.0;
/// how much of the reel's busy texture, overall brightness, and the four layers (approved: 1, 0.6, 1, 1, 2, 2)
const CHAOS: f32 = 1.0;
const BR: f32 = 0.6;
const GAS: f32 = 1.0;
const OCC: f32 = 1.0;
const SHAFT: f32 = 2.0;
const THR: f32 = 2.0;
/// pixels of dark gas that dim the hole's light to 1/e
const SHS: f32 = 150.0;

/// palettes.js EVENTHORIZON: colour stops by heat, from the cold outer gas to white-hot
fn stops(opts: &Opts) -> [(f32, Rgb); 5] {
    match opts.get("tint").map_or("", String::as_str) {
        "fire" => [(0.0, [0.25, 0.04, 0.02]), (0.3, [0.7, 0.15, 0.04]), (0.55, [1.0, 0.42, 0.1]), (0.78, [1.0, 0.72, 0.36]), (1.0, [1.0, 0.97, 0.9])],
        "cool" => [(0.0, [0.03, 0.08, 0.25]), (0.3, [0.1, 0.3, 0.8]), (0.55, [0.25, 0.6, 1.0]), (0.78, [0.6, 0.85, 1.0]), (1.0, [0.95, 0.99, 1.0])],
        "teal" => [(0.0, [0.02, 0.1, 0.12]), (0.3, [0.04, 0.36, 0.42]), (0.55, [0.1, 0.76, 0.78]), (0.78, [0.5, 0.95, 0.92]), (1.0, [0.93, 1.0, 1.0])],
        "green" => [(0.0, [0.02, 0.12, 0.08]), (0.3, [0.06, 0.4, 0.26]), (0.55, [0.2, 1.0, 0.6]), (0.78, [0.49, 1.0, 0.75]), (1.0, [0.95, 1.0, 0.97])],
        // violet: magenta to white, the reel's look
        _ => [(0.0, [0.1, 0.06, 0.3]), (0.3, [0.3, 0.2, 0.85]), (0.55, [0.66, 0.22, 0.96]), (0.78, [1.0, 0.36, 0.88]), (1.0, [1.0, 0.93, 1.0])],
    }
}

fn clamp1(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Value noise that repeats every p in x (a whole number), so nothing has a seam round the disk
fn vnp(x: f32, y: f32, s: i32, p: i32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (mut fx, mut fy) = (x - ix, y - iy);
    fx = fx * fx * (3.0 - 2.0 * fx);
    fy = fy * fy * (3.0 - 2.0 * fy);
    let (ix, iy) = (ix as i32, iy as i32);
    let i0 = ix.rem_euclid(p);
    let i1 = (i0 + 1) % p;
    let h = |a: i32, b: i32| hash(a, b, s) as f32;
    let (a, b, c, d) = (h(i0, iy), h(i1, iy), h(i0, iy + 1), h(i1, iy + 1));
    a + (b - a) * fx + (c - a) * fy + (a - b - c + d) * fx * fy
}

/// The clouds' texture (x in twelfths of a turn)
fn cloud_tex(x: f32, y: f32, s: i32) -> f32 {
    0.55 * vnp(x, y, s, 12) + 0.3 * vnp(x * 2.0, y * 2.0, s + 7, 24) + 0.15 * vnp(x * 4.0, y * 4.0, s + 13, 48)
}

/// The clouds at one crossing: two drifting copies, cross-faded. Their density, and their light (lit on the hole's side)
fn clouds(r: f32, az: f32, lr: f32, t: f32) -> (f32, f32) {
    if smooth(0.2, 0.5, lr) <= 0.01 {
        return (0.0, 0.0);
    }
    let w = SPEED * r.powf(-1.5);
    let (mut dens, mut lit) = (0.0, 0.0);
    for k in 0..2 {
        let ph = t / PERIOD + k as f32 * 0.5;
        let fp = ph - ph.floor();
        let cyc = ph.floor() as i32;
        let wt = 1.0 - (2.0 * fp - 1.0).abs();
        let ac = az - w * fp * PERIOD;
        let (x, y, s) = ((ac / TAU) * 12.0, r.ln() * 4.2, 31 + k * 17 + cyc * 3);
        let (v0, v1) = (cloud_tex(x, y, s), cloud_tex(x, y - 0.22, s));
        dens += wt * v0;
        lit += wt * (v0 - v1);
    }
    ((0.3 - 0.18 * GAS) + (0.7 + 0.18 * GAS) * smooth(0.36, 0.74, dens), clamp1(0.5 + 3.0 * lit))
}

/// A stroke's slot (0 -, 1 /, 2 |, 3 \) for a direction on the screen
fn stroke_of(a: f32) -> usize {
    let a = a.rem_euclid(PI);
    if !(PI / 8.0..7.0 * PI / 8.0).contains(&a) {
        0
    } else if a < 3.0 * PI / 8.0 {
        3
    } else if a < 5.0 * PI / 8.0 {
        2
    } else {
        1
    }
}

/// What the trace found for one cell
#[derive(Clone, Copy, Default)]
struct Ray {
    /// how many times the ray crossed the disk (up to 3), and each crossing's
    /// radius, angle round the disk, brightening and log radius (0 inner edge, 1 outer)
    hits: u8,
    r: [f32; 3],
    az: [f32; 3],
    g: [f32; 3],
    lr: [f32; 3],
    /// the crescent's light here
    ring: f32,
    /// the ray fell in (or the cell is in the black gap round the crescent)
    hole: bool,
    /// a star on the sky the ray reaches
    star: f32,
    /// the stroke's direction along the orbit, its slot, and how fast the lanes change across the cell
    angf: f32,
    ang: u8,
    lpc: f32,
}

/// Noise round the disk for each lane, worked out once: `n` samples a turn,
/// read back between samples (the lanes' patterns only slide round, so a
/// frame needs no noise of its own for them)
struct Table {
    n: usize,
    lanes: usize,
    v: Vec<f32>,
}

impl Table {
    fn new(lanes: usize, n: usize, f: impl Fn(f32, f32) -> f32) -> Table {
        let mut v = Vec::with_capacity(lanes * n);
        for l in 0..lanes {
            for k in 0..n {
                v.push(f(l as f32, k as f32 / n as f32));
            }
        }
        Table { n, lanes, v }
    }

    /// Lane `lane` at `turn` turns round the disk
    fn at(&self, lane: f32, turn: f32) -> f32 {
        let l = (lane.max(0.0) as usize).min(self.lanes - 1) * self.n;
        let x = turn.rem_euclid(1.0) * self.n as f32;
        let i = (x as usize).min(self.n - 1);
        let f = x - i as f32;
        self.v[l + i] * (1.0 - f) + self.v[l + (i + 1) % self.n] * f
    }
}

/// What never changes about one crossing of the disk, worked out once per size
#[derive(Clone, Copy, Default)]
struct Fixed {
    /// its streak lane and the lane's turning speed
    lane: f32,
    lw: f32,
    /// the dark seam between lanes, the share of streaks and of clouds, the brightening, the heat, the fade at the rim
    gap: f32,
    sz: f32,
    cz: f32,
    beam: f32,
    heat: f32,
    fade: f32,
}

impl Fixed {
    fn of(lr: f32, g: f32, lpc: f32) -> Fixed {
        let lrs = (ROUT / RIN).ln();
        let lf = lr * NL;
        let lane = lf.floor();
        let fr = lf - lane;
        let gap_c = 1.0 - smooth(0.25, 0.9, lpc);
        Fixed {
            lane,
            lw: SPEED * (RIN * (((lane + 0.5) / NL) * lrs).exp()).powf(-1.5),
            gap: 1.0 - gap_c * 0.9 * smooth(0.6, 0.95, (2.0 * fr - 1.0).abs()),
            sz: 1.0 - smooth(0.25, 0.6, lr),
            cz: smooth(0.2, 0.5, lr),
            beam: 0.35 + 0.65 * g.powf(0.9),
            heat: (-lr * 2.6).exp(),
            fade: smooth(0.9, 0.5, lr),
        }
    }
}

/// What never changes about a cell's first crossing, for the busy texture and the dark gas
#[derive(Clone, Copy, Default)]
struct Busy {
    /// the chips' finer lane and its speed, the chips' threshold
    ln: f32,
    lw: f32,
    lo: f32,
    hi: f32,
    /// the gas's own speed there, and its log radius
    w0: f32,
    yl: f32,
}

/// One light of dust drifting through space
struct Trail {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    len: usize,
    v: f32,
    b: f32,
    glint: bool,
    ph: f32,
}

/// A waiting app's clump this frame: a hot patch of gas in its colour, on the screen
struct Clump {
    x: f32,
    y: f32,
    fade: f32,
    bright: f32,
    colour: Rgb,
    /// its place in `waiting` (for the cursor), or none once it is leaving
    k: Option<usize>,
}

/// One crossing of the disk, shaded
struct Hit {
    rgb: Rgb,
    alpha: f32,
    stroke: f32,
    cloud: f32,
}

/// On the graphics card every cell is worked out in eventhorizon.wgsl; the CPU
/// only sends the waiting apps, the messages and this frame's dust. On the CPU
/// (the fallback) the same maths runs here, for half the rows each frame.
enum Draws {
    Gpu { layers: Layers, dust: wgpu::Texture },
    Cpu(cpu::Draw),
}

/// The numbers the shader is written with (the same as the CPU's)
fn consts() -> String {
    format!(
        "const NL: f32 = {NL:?};\nconst RIN: f32 = {RIN:?};\nconst LRS: f32 = {:?};\nconst SPEED: f32 = {SPEED:?};\nconst GAIN: f32 = {GAIN:?};\nconst PERIOD: f32 = {PERIOD:?};\nconst CHAOS: f32 = {CHAOS:?};\nconst BR: f32 = {BR:?};\nconst GAS: f32 = {GAS:?};\nconst OCC: f32 = {OCC:?};\nconst THR: f32 = {THR:?};\nconst SHAFT: f32 = {SHAFT:?};\nconst SHS: f32 = {SHS:?};\nconst PI: f32 = {PI:?};\n",
        (ROUT / RIN).ln()
    )
}

/// A texture of numbers made once (the trace, the noise tables, the palette)
fn data_texture(gpu: &Gpu, w: usize, h: usize, format: wgpu::TextureFormat, bytes: &[u8]) -> wgpu::Texture {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("eventhorizon data"),
        size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let per = bytes.len() / (w * h).max(1);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((w * per) as u32), rows_per_image: None },
        wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
    );
    texture
}

pub struct EventHorizon {
    cols: usize,
    rows: usize,
    cw: f32,
    ch: f32,
    /// the hole's centre (CSS px) and the shadow's radius on the screen
    cx: f32,
    cy: f32,
    rs: f32,
    /// the palette, 256 colours from cold to white-hot
    colours: Vec<Rgb>,
    rays: Vec<Ray>,
    fixed: Vec<Fixed>,
    busy: Vec<Busy>,
    /// the streaks along each lane, and the chips and mottling along each finer lane
    streaks: Table,
    /// each cell's distance from the hole's centre (CSS px), and how much of the hole's light is left that far out
    from_hole: Vec<(f32, f32)>,
    chips: Table,
    mottle: Table,
    /// where the waiting apps' clumps sit (CSS px): just outside the crescent, where gas shows, in order of preference
    spots: Vec<(f32, f32)>,
    /// a clump's size (CSS px)
    blob: f32,
    trails: Vec<Trail>,
    /// this frame, per cell: light, how much of the ink is kept, the stroke's share,
    /// the waiting app shown, binary, dark gas, cloud thickness, threads, shadow clumps
    rgb: Vec<Rgb>,
    keep: Vec<f32>,
    stroke: Vec<f32>,
    /// the same as worked out (for half the rows each frame), before the hole's light is shone through
    lit: Vec<Rgb>,
    keep0: Vec<f32>,
    stroke0: Vec<f32>,
    app: Vec<i32>,
    digits: Vec<f32>,
    dark: Vec<f32>,
    cloud: Vec<f32>,
    threads: Vec<f32>,
    clumps: Vec<f32>,
    /// how much of a waiting app's clump is in the cell (its colour is kept as it is)
    tinted: Vec<f32>,
    /// the slow parts, kept between frames and worked out again for a quarter of
    /// the rows each frame (they barely move in a fifth of a second): each
    /// crossing's cloud density and light, and how much of the hole's light reaches the cell
    slow: Vec<[f32; 6]>,
    reach: Vec<f32>,
    /// frames drawn (which quarter of the rows is due)
    tick: u64,
    /// what goes to the screen: per cell red, green, blue and the glyph's slot (0 blank)
    cell: Vec<u8>,
    wash: Vec<glow::Px>,
    near: Vec<glow::Px>,
    spare: Vec<glow::Px>,
    picture: Vec<[f32; 4]>,
    /// the waiting app the cursor rests on, since when (its clump dims)
    resting: Option<(String, f64)>,
    /// this frame's dust for the graphics card
    dust_px: Vec<u8>,
    draws: Draws,
}

pub fn eventhorizon(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    Box::new(EventHorizon::new(Some(gpu), to, opts))
}
/// The same drawn on the CPU
pub fn eventhorizon_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(Box::new(EventHorizon::new(None, to, opts)))
}

impl EventHorizon {
    fn new(gpu: Device, to: Target, opts: &Opts) -> EventHorizon {
        let mut dims = Dims::new(to.px_w, to.px_h, to.dpr, FONT);
        // spaced a little, like the reel: dots on a near-square grid
        dims.cw = dims.cw.max(whole_px(dims.ch * 0.8, dims.dpr));
        dims.cols = (dims.w / dims.cw).ceil() as u32;
        let (cols, rows) = (dims.cols as usize, dims.rows as usize);
        let (w, h) = (dims.w, dims.h);
        // on a wide screen the hole sits up and to the left, the disk sweeping
        // down to the right; on a tall one it is smaller and nearer the middle
        let wide = w / h >= 1.3;
        let scale = if wide { h.min(w * 0.5625) } else { h.min(w * 0.8) };
        let (cx, cy) = if wide { (0.27 * w, 0.42 * h) } else { (0.42 * w, 0.4 * h) };
        let rs = SIZE * scale;
        let rays = trace(cols, rows, dims.cw, dims.ch, cx, cy, rs);
        let trails = debris(cols, rows);
        // the clumps' places: round the hole just outside the crescent (below left first, where
        // the disk sweeps past), each where there is gas; the disk's far side over the top is too thin
        let gas_at = |x: f32, y: f32| -> bool {
            let (i, j) = ((x / dims.cw).floor(), (y / dims.ch).floor());
            i >= 0.0 && j >= 0.0 && (i as usize) < cols && (j as usize) < rows && rays[j as usize * cols + i as usize].hits > 0
        };
        let round = |deg: f32, k: f32| (cx + rs * k * deg.to_radians().cos(), cy + rs * k * deg.to_radians().sin());
        let mut spots: Vec<(f32, f32)> = [135.0, 165.0, 105.0, 195.0, 75.0, 45.0, 225.0, 15.0]
            .iter()
            .map(|&d| round(d, 1.6))
            .filter(|&(x, y)| gas_at(x, y))
            .collect();
        for d in (0..36).map(|k| k as f32 * 10.0) {
            if spots.len() >= 8 {
                break;
            }
            let p = round(d, 1.9);
            if gas_at(p.0, p.1) && spots.iter().all(|q| (q.0 - p.0).hypot(q.1 - p.1) > rs * 0.5) {
                spots.push(p);
            }
        }
        while spots.len() < 8 {
            spots.push(round(135.0, 1.6));
        }
        let blob = (rs * 0.17).max(dims.ch * 1.6);
        let lrs = (ROUT / RIN).ln();
        let mut fixed = vec![Fixed::default(); rays.len() * 3];
        let mut busy = vec![Busy::default(); rays.len()];
        for (c, r) in rays.iter().enumerate() {
            for k in 0..r.hits as usize {
                fixed[c * 3 + k] = Fixed::of(r.lr[k], r.g[k], if k == 0 { r.lpc } else { 2.0 });
            }
            if r.hits > 0 {
                let ln = (r.lr[0] * NL * 2.0).floor();
                let e3 = (-r.lr[0] * 3.0).exp();
                busy[c] = Busy { ln, lw: SPEED * (RIN * (((ln + 0.5) / (NL * 2.0)) * lrs).exp()).powf(-1.5), lo: 0.6 - 0.1 * e3, hi: 0.78 - 0.08 * e3, w0: SPEED * r.r[0].powf(-1.5), yl: r.r[0].ln() };
            }
        }
        let n = cols * rows;
        let colours: Vec<Rgb> = {
            let st = stops(opts);
            (0..256).map(|k| EventHorizon::pal_of(&st, k as f32 / 255.0)).collect()
        };
        let from_hole: Vec<(f32, f32)> = (0..n)
            .map(|c| {
                let d = (((c % cols) as f32 + 0.5) * dims.cw - cx).hypot(((c / cols) as f32 + 0.5) * dims.ch - cy);
                (d, (-d / (rs * 2.4)).exp())
            })
            .collect();
        let streaks = Table::new(NL as usize + 1, 1024, |l, u| {
            smooth(0.32, 0.82, 0.62 * vnp(u * 36.0 + l * 5.3, l * 1.7, 11, 36) + 0.38 * vnp(u * 90.0 + l * 2.1, l * 3.1, 12, 90))
        });
        let chips = Table::new(2 * NL as usize + 1, 2048, |l, u| vnp(u * 70.0 + l * 3.7, l * 0.61, 41, 70) * 0.6 + vnp(u * 160.0, l * 1.3, 42, 160) * 0.4);
        let mottle = Table::new(2 * NL as usize + 1, 1024, |l, u| vnp(u * 40.0 + l * 1.1, l * 0.33, 44, 40));
        let draws = match gpu {
            Some(gpu) => {
                // the trace: each crossing (radius, angle, brightening, log radius), and what else the cell knows
                let floats = |f: &dyn Fn(&Ray, usize) -> [f32; 4]| -> Vec<u8> { rays.iter().enumerate().flat_map(|(c, r)| f(r, c)).flat_map(f32::to_le_bytes).collect() };
                let hit = |k: usize| floats(&|r: &Ray, _| if (r.hits as usize) > k { [r.r[k], r.az[k], r.g[k], r.lr[k]] } else { [1.0, 0.0, 0.0, 0.0] });
                let info = floats(&|r: &Ray, _| [r.hits as f32, r.ring, r.star, r.angf]);
                let info2 = floats(&|r: &Ray, c| [if r.hole { 1.0 } else { 0.0 }, r.lpc, from_hole[c].0, from_hole[c].1]);
                let table = |t: &Table| -> Vec<u8> { t.v.iter().flat_map(|v| v.to_le_bytes()).collect() };
                let palette: Vec<u8> = colours.iter().flat_map(|c| [c[0], c[1], c[2], 1.0]).flat_map(f32::to_le_bytes).collect();
                let cell_data = |bytes: Vec<u8>| data_texture(gpu, cols, rows, FULL, &bytes).create_view(&Default::default());
                let table_data = |t: &Table| data_texture(gpu, t.n, t.lanes, wgpu::TextureFormat::R32Float, &table(t)).create_view(&Default::default());
                let dust = data_texture(gpu, cols, rows, wgpu::TextureFormat::Rgba8Unorm, &vec![0u8; n * 4]);
                let extra = vec![
                    cell_data(hit(0)),
                    cell_data(hit(1)),
                    cell_data(hit(2)),
                    cell_data(info),
                    cell_data(info2),
                    table_data(&streaks),
                    table_data(&chips),
                    table_data(&mottle),
                    data_texture(gpu, 256, 1, FULL, &palette).create_view(&Default::default()),
                    dust.create_view(&Default::default()),
                ];
                // made: 0 light, 1 dark gas &c, 2 stroke &c, 3 the cells, 4 5 the glow's sources, 6 7 blurred across, 8 the glow
                let cells = |format| TexSpec { size: None, format };
                let made = [cells(FULL), cells(HALF), cells(HALF), cells(wgpu::TextureFormat::Rgba8Unorm), cells(HALF), cells(HALF), cells(HALF), cells(HALF), cells(FULL)];
                let passes = [
                    PassSpec { entry: "fs_light", uniform: true, out: &[0, 1, 2], ins: &[(4, 9), (5, 10), (6, 11), (7, 12), (8, 13), (9, 14), (10, 15), (11, 16), (12, 17)], atlas: None, sampler: None },
                    PassSpec { entry: "fs_cells", uniform: true, out: &[3, 4, 5], ins: &[(7, 12), (8, 13), (12, 17), (13, 0), (14, 1), (15, 2), (16, 18)], atlas: None, sampler: None },
                    PassSpec { entry: "fs_blur_h", uniform: true, out: &[6, 7], ins: &[(17, 4), (18, 5)], atlas: None, sampler: None },
                    PassSpec { entry: "fs_blur_v", uniform: false, out: &[8], ins: &[(19, 6), (20, 7)], atlas: None, sampler: None },
                    // the world map's picture: crisp characters over a soft glow (and no city halos)
                    PassSpec { entry: "fs_map", uniform: true, out: &[], ins: &[(1, 3), (3, 8)], atlas: Some(2), sampler: None },
                ];
                let consts = consts();
                let parts = [include_str!("../common.wgsl"), "const DIRECT = true;\nconst BYTES = true;\nconst SOFT = false;\nconst CRT = false;\n", include_str!("../night.wgsl"), include_str!("worldmap.wgsl"), &consts, include_str!("eventhorizon.wgsl")];
                Draws::Gpu { layers: Layers::new(gpu, to.format, dims, "eventhorizon", &parts, GLYPHS, &made, extra, &passes, night::X_LEN), dust }
            }
            None => Draws::Cpu(cpu::Draw::new(&dims, GLYPHS)),
        };
        EventHorizon {
            cols,
            rows,
            cw: dims.cw,
            ch: dims.ch,
            cx,
            cy,
            rs,
            colours,
            rays,
            fixed,
            busy,
            from_hole,
            streaks,
            chips,
            mottle,
            spots,
            blob,
            trails,
            rgb: vec![[0.0; 3]; n],
            keep: vec![1.0; n],
            stroke: vec![0.0; n],
            lit: vec![[0.0; 3]; n],
            keep0: vec![1.0; n],
            stroke0: vec![0.0; n],
            app: vec![-1; n],
            digits: vec![0.0; n],
            dark: vec![0.0; n],
            cloud: vec![0.0; n],
            threads: vec![0.0; n],
            clumps: vec![0.0; n],
            tinted: vec![0.0; n],
            slow: vec![[0.0; 6]; n],
            reach: vec![1.0; n],
            tick: 0,
            cell: vec![0; n * 4],
            wash: vec![[0.0; 4]; n],
            near: vec![[0.0; 4]; n],
            spare: Vec::new(),
            picture: vec![[0.0; 4]; n],
            resting: None,
            dust_px: Vec::new(),
            draws,
        }
    }

    /// The palette's colour at a heat (0 cold .. 1 white-hot), from the table
    fn pal(&self, k: f32) -> Rgb {
        self.colours[(clamp1(k) * 255.0) as usize]
    }

    /// The palette's colour at a heat, worked out (for the table)
    fn pal_of(stops: &[(f32, Rgb); 5], k: f32) -> Rgb {
        let k = clamp1(k);
        let p = stops;
        for i in 1..p.len() {
            if k <= p[i].0 {
                let ((a, ca), (b, cb)) = (p[i - 1], p[i]);
                let f = (k - a) / (b - a);
                return [ca[0] + (cb[0] - ca[0]) * f, ca[1] + (cb[1] - ca[1]) * f, ca[2] + (cb[2] - ca[2]) * f];
            }
        }
        p[p.len() - 1].1
    }

    /// One crossing of the disk at radius r, angle az, brightening g, log radius lr
    #[allow(clippy::too_many_arguments)]
    fn shade(&self, x: &Fixed, az: f32, g: f32, lr: f32, t: f32, clouds: (f32, f32), band: &[(f32, Rgb)], flash: f32) -> Hit {
        let Fixed { lane, lw, gap, sz, cz, beam, heat, fade, .. } = *x;
        // streaks: lanes of radius, each turning as one piece
        let a = az - lw * t;
        let li = lane as i32;
        let streak = self.streaks.at(lane, a / TAU);
        let (dens, lit) = clouds;
        let is = beam * sz * (0.12 + 2.0 * heat) * (0.12 + 1.1 * streak) * gap;
        let gk = 0.6 * GAS;
        let lit_f = (0.1 + 1.3 * lit) * (1.0 - gk) + gk * (0.03 + 1.9 * lit * lit);
        let ic = beam * cz * (0.3 + 0.6 * heat) * dens * lit_f;
        let mut i = is + ic;
        let temp = 0.12 + 0.6 * heat + 0.3 * (i * GAIN * 0.5).min(1.0) + 0.1 * (g - 1.0) + 0.15 * cz * (lit - 0.5);
        let alpha = clamp1(sz * 0.95 + cz * dens * 0.95) * fade;
        // fine grains: rare white specks riding the streaks
        let gb = ((a / TAU) * 220.0 + lane * 13.0).floor() as i32;
        let grain = if hash(gb, li, 5) > 0.985 { sz * 0.8 } else { 0.0 };
        let mut add = [0.0f32; 3];
        // a message: a band of its colour drawn in from the rim
        for (e, col) in band {
            let lm = 0.75 * (1.0 - e / 4.0).powf(1.3);
            let b = (-((lr - lm) / 0.035).powi(2)).exp() * (0.6 + 0.4 * streak) * smooth(0.0, 0.4, *e) * 1.3;
            add = [add[0] + col[0] * b, add[1] + col[1] * b, add[2] + col[2] * b];
        }
        i *= GAIN * (1.0 + flash);
        let c = self.pal(temp);
        let wh = smooth(0.6, 1.5, is * GAIN * (0.3 + heat)) + 0.25 * smooth(0.6, 1.0, lit) * ic * GAIN;
        let ch = |k: usize| (c[k] + (1.0 - c[k]) * wh) * i + grain + add[k];
        let rgb = [ch(0), ch(1), ch(2)];
        Hit {
            rgb,
            alpha: alpha.max(clamp1(add[0] + add[1] + add[2])),
            stroke: sz * smooth(0.05, 0.25, is * GAIN) * (0.55 + 0.45 * streak),
            cloud: cz * dens,
        }
    }

    /// The waiting apps' clumps this frame: each in its place, drifting a little
    /// round it (slowly: the cursor must be able to rest on one); seen ones fading where they were
    fn clumps_now(&self, t: f32, now: f64, apps: &crate::apps::Apps) -> Vec<Clump> {
        let at_of = |i: usize| {
            let (x, y) = self.spots[i % 8];
            let k = i as f32 * 1.7;
            (x + self.blob * 0.5 * (0.07 * t + k).sin(), y + self.blob * 0.35 * (0.05 * t + k * 1.3).cos())
        };
        let mut clumps = Vec::new();
        for (k, a) in apps.waiting.iter().enumerate() {
            let rest = match &self.resting {
                Some((s, since)) if *s == a.source => ((now - since) / 0.8).min(1.0) as f32,
                _ => 0.0,
            };
            let (x, y) = at_of(a.i);
            clumps.push(Clump { x, y, fade: apps.lit(a, now), bright: (1.0 - 0.6 * rest) * (0.85 + 0.15 * (t * 1.6).sin()), colour: a.colour, k: Some(k) });
        }
        for l in &apps.leaving {
            let (x, y) = at_of(l.i);
            clumps.push(Clump { x, y, fade: apps.left(l, now).max(0.0), bright: 1.0, colour: l.colour, k: None });
        }
        clumps
    }

    /// The messages' bands drawn in from the rim (seconds since, colour), and the crescent's flare after one
    fn messages_now(now: f64, apps: &crate::apps::Apps) -> (Vec<(f32, Rgb)>, f32, Rgb) {
        let band: Vec<(f32, Rgb)> = apps.messages.iter().map(|m| ((now - m.t0) as f32, m.colour)).filter(|(e, _)| *e < 4.0).collect();
        let (ring_a, ring_c) = apps
            .messages
            .iter()
            .map(|m| ((now - m.t0) as f32 - 3.6, m.colour))
            .filter(|(e, _)| *e > 0.0 && *e < 2.4)
            .map(|(e, c)| ((e * 5.0).min(1.0) * (-e * 1.4).exp(), c))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, [1.0; 3]));
        (band, ring_a, ring_c)
    }

    /// The waiting app whose clump is at cell c (as the shader decides it: the last one strong enough there)
    fn app_at(&self, c: usize, clumps: &[Clump]) -> Option<usize> {
        if self.rays[c].hits == 0 {
            return None;
        }
        let (px, py) = (((c % self.cols) as f32 + 0.5) * self.cw, ((c / self.cols) as f32 + 0.5) * self.ch);
        let mut found = None;
        for cl in clumps {
            let (dx, dy) = ((px - cl.x) / self.blob, (py - cl.y) / (self.blob * 0.8));
            if let (true, Some(k)) = ((-(dx * dx + dy * dy)).exp() * cl.fade > 0.35, cl.k) {
                found = Some(k);
            }
        }
        found
    }

    /// The light of every cell this frame, before the hole's light is shone through it
    fn light(&mut self, t: f32, now: f64, look: &Look, flash: f32, clumps: &[Clump]) {
        let (band, ring_a, ring_c) = Self::messages_now(now, look.apps);
        let (cols, cw, ch) = (self.cols, self.cw, self.ch);
        let eighth = (self.tick % 8) as usize;
        let all = self.tick == 0;
        for c in 0..self.rays.len() {
            let ray = self.rays[c];
            // every other row each frame (a character's light changes 7 or 8 times a second,
            // faster than the streaks cross it); the slow parts every eighth row
            let half = all || (c / cols) % 2 == (self.tick % 2) as usize;
            if !half {
                continue;
            }
            let due = all || (c / cols) % 8 == eighth;
            if due {
                for k in 0..ray.hits as usize {
                    let (d, l) = clouds(ray.r[k], ray.az[k], ray.lr[k], t);
                    self.slow[c][2 * k] = d;
                    self.slow[c][2 * k + 1] = l;
                }
            }
            let (mut r, mut g, mut b, mut tr, mut st, mut ap, mut cl0) = (0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, -1i32, 0.0f32);
            let mut tint = 0.0f32;
            for k in 0..ray.hits as usize {
                let cl = (self.slow[c][2 * k], self.slow[c][2 * k + 1]);
                let hit = self.shade(&self.fixed[c * 3 + k], ray.az[k], ray.g[k], ray.lr[k], t, cl, &band, flash);
                let a = hit.alpha;
                r += tr * hit.rgb[0] * a;
                g += tr * hit.rgb[1] * a;
                b += tr * hit.rgb[2] * a;
                if k == 0 {
                    st = hit.stroke;
                    cl0 = hit.cloud;
                }
                tr *= 1.0 - a * 0.88;
                if tr < 0.03 {
                    break;
                }
            }
            // waiting apps: a hot clump in each one's colour takes the place of the gas, so white streaks can't wash it out
            if ray.hits > 0 && !clumps.is_empty() {
                let (px, py) = (((c % cols) as f32 + 0.5) * cw, ((c / cols) as f32 + 0.5) * ch);
                let (mut add, mut cm) = ([0.0f32; 3], 0.0f32);
                for cl in clumps {
                    let (dx, dy) = ((px - cl.x) / self.blob, (py - cl.y) / (self.blob * 0.8));
                    let d2 = dx * dx + dy * dy;
                    if d2 > 9.0 {
                        continue;
                    }
                    let v = (-d2).exp() * cl.fade;
                    cm = cm.max(v);
                    let br = 2.6 * v * cl.bright;
                    add = [add[0] + cl.colour[0] * br, add[1] + cl.colour[1] * br, add[2] + cl.colour[2] * br];
                    if let (true, Some(k)) = (v > 0.35, cl.k) {
                        ap = k as i32;
                    }
                }
                let keep = 1.0 - 0.96 * clamp1(cm * 1.6);
                r = r * keep + add[0];
                g = g * keep + add[1];
                b = b * keep + add[2];
                // never past full brightness, or its colour goes white
                let m = r.max(g).max(b);
                if cm > 0.05 && m > 1.0 {
                    (r, g, b) = (r / m, g / m, b / m);
                }
                tint = cm;
            }
            // the crescent round the hole
            if ray.ring > 0.02 {
                let rr = ray.ring * (0.75 + 0.25 * (t * 0.7 + c as f32).sin()) * 0.9;
                r += rr * (0.95 + ring_a * (ring_c[0] - 0.95) * 1.5);
                g += rr * (0.9 + ring_a * (ring_c[1] - 0.9) * 1.5);
                b += rr * (1.0 + ring_a * (ring_c[2] - 1.0) * 1.5);
            }
            if ray.star > 0.0 && tr > 0.5 {
                let tw = ray.star * tr * (0.6 + 0.4 * (t * (0.5 + ray.star) + c as f32).sin());
                r += tw * 0.85;
                g += tw * 0.85;
                b += tw;
            }
            let (mut keep, mut dg) = (1.0f32, if half { 0.0f32 } else { self.digits[c] });
            let (mut oc, mut th, mut bk) = (self.dark[c], if half { 0.0f32 } else { self.threads[c] }, self.clumps[c]);
            if ray.hits > 0 {
                let lr0 = ray.lr[0];
                let Busy { ln, lw, lo, hi, w0, yl } = self.busy[c];
                let u = (ray.az[0] - lw * t) / TAU;
                // chips: small clusters of missing cells, carried round with their lane
                let ch2 = smooth(lo, hi, self.chips.at(ln, u)) * CHAOS;
                // binary: patches of the outer gas show 0s and 1s
                if half && lr0 > 0.25 {
                    dg = smooth(0.58, 0.66, vnp(u * 10.0 + lr0 * 3.0, lr0 * 14.0, 43, 10)) * smooth(0.25, 0.4, lr0);
                }
                keep = 1.0 - 0.9 * ch2;
                // mottling: the surface breaks into bright and dark patches, and single cells flicker
                let ci = c as i32;
                let m = 0.65 * self.mottle.at(ln, u) + 0.35 * hash(ci, (t * 2.5 + hash(ci, 1, 45) as f32 * 9.0).floor() as i32, 46) as f32;
                keep *= 1.0 + CHAOS * (0.25 + 1.15 * m * m.sqrt().sqrt() - 0.75);
                // a waiting app's clump keeps its colour: no brightening patches over it
                if tint > 0.05 {
                    keep = keep.min(1.0);
                }
                if hash(ci, (t * 3.0 + hash(ci, 2, 47) as f32 * 11.0).floor() as i32, 48) > 0.992 {
                    r += 0.9;
                    g += 0.85;
                    b += 0.95;
                }
                // dark gas in front and threads of light, riding the disk (two drifting copies, cross-faded)
                let a0 = ray.az[0];
                if due {
                    oc = 0.0;
                }
                for k in 0..2 {
                    let ph = t / PERIOD + k as f32 * 0.5;
                    let fp = ph - ph.floor();
                    let cyc = ph.floor() as i32;
                    let wt = 1.0 - (2.0 * fp - 1.0).abs();
                    let u = (a0 - w0 * fp * PERIOD) / TAU;
                    let sd = k * 5 + cyc * 3;
                    if due {
                        let lanes = 0.7 * vnp(u * 7.0 + yl * 2.2, yl * 5.0, 61 + sd, 7) + 0.3 * vnp(u * 14.0 + yl * 4.0, yl * 10.0, 63 + sd, 14);
                        let fil = 1.0 - (2.0 * vnp(u * 18.0 + yl * 4.0, yl * 11.0, 62 + sd, 18) - 1.0).abs();
                        oc += wt * smooth(0.56, 0.74, lanes).max(0.85 * smooth(0.86, 0.97, fil));
                    }
                    if !half || lr0 <= 0.04 || lr0 >= 0.85 {
                        continue; // no threads there (and the dark gas is done above)
                    }
                    let n1 = vnp(u * 14.0 + yl * 3.0 + 0.5 * (t * 0.5 + yl * 7.0 + k as f32).sin(), yl * 8.0 + t * 0.12, 71 + sd, 14);
                    let z = (n1 - 0.5) / 0.028;
                    if z.abs() < 3.5 {
                        th += wt * (-z * z).exp();
                    }
                }
                if due {
                    oc = (oc * OCC).min(1.0) * smooth(0.03, 0.16, lr0); // never over the hot inner edge
                }
                if half {
                    th *= THR * smooth(0.04, 0.18, lr0) * (1.0 - smooth(0.55, 0.85, lr0));
                }
                // small round clumps on screen, slowly circling the hole: each casts a long shadow straight out from it
                let (ci, cj) = (c % cols, c / cols);
                if due {
                let (px, py) = ((ci as f32 + 0.5) * cw - self.cx, (cj as f32 + 0.5) * ch - self.cy);
                let th0 = py.atan2(px);
                let rl = (px.hypot(py).max(1.0) / self.rs).ln();
                let nc = 70.0;
                let (x, y) = (((th0 + 0.025 * t) / TAU) * nc, (rl * nc) / TAU);
                bk = smooth(0.7, 0.8, 0.7 * vnp(x, y, 81, 70) + 0.3 * vnp(x * 2.0, y * 2.0, 82, 140)) * smooth(0.03, 0.12, lr0);
                }
            }
            self.lit[c] = [r * keep.min(1.0), g * keep.min(1.0), b * keep.min(1.0)];
            self.keep0[c] = keep;
            self.stroke0[c] = if ray.hits > 0 { st } else if ray.ring > 0.15 { 1.0 } else { 0.0 };
            self.app[c] = ap;
            self.tinted[c] = tint;
            self.digits[c] = dg;
            self.dark[c] = oc;
            self.cloud[c] = cl0;
            self.threads[c] = th;
            self.clumps[c] = bk;
        }
    }

    /// The hole's light shining out through the gas: from each gas cell, a march
    /// towards the hole; dark gas, thick clouds and clumps on the way block it
    /// (a shadow ray behind every clump), what gets through lights the cell
    fn shafts(&mut self, t: f32) {
        let (cols, rows, cw, ch) = (self.cols, self.rows, self.cw, self.ch);
        let (hx, hy) = (self.cx / cw - 0.5, self.cy / ch - 0.5);
        const K: usize = 20;
        let sc = self.pal(0.82);
        self.rgb.copy_from_slice(&self.lit);
        self.keep.copy_from_slice(&self.keep0);
        self.stroke.copy_from_slice(&self.stroke0);
        for j in 0..rows {
            for i in 0..cols {
                let c = j * cols + i;
                if self.rays[c].hits == 0 || self.app[c] >= 0 {
                    continue;
                }
                let (dx, dy) = (hx - i as f32, hy - j as f32);
                let (dpx, falloff) = self.from_hole[c];
                if self.tick == 0 || j % 8 == (self.tick % 8) as usize {
                let mut tau = 0.0;
                for s in 1..=K {
                    let fr = (s as f32 / K as f32) * 0.92;
                    let (ii, jj) = ((i as f32 + dx * fr).round(), (j as f32 + dy * fr).round());
                    if ii < 0.0 || jj < 0.0 || ii >= cols as f32 || jj >= rows as f32 {
                        continue;
                    }
                    let cc = jj as usize * cols + ii as usize;
                    if self.rays[cc].hole && self.rays[cc].hits == 0 {
                        break; // reached the light round the hole
                    }
                    tau += self.dark[cc] * 0.5 + self.clumps[cc] * 5.0 + GAS * 1.2 * (self.cloud[cc] - 0.72).max(0.0);
                }
                tau *= (dpx * 0.92) / K as f32 / SHS;
                self.reach[c] = (-tau).exp();
                }
                let tr = self.reach[c];
                let own = 1.0 - 0.9 * self.dark[c]; // the dark gas itself
                let shade = 1.0 - (SHAFT * 0.75 * (1.0 - tr)).min(0.9);
                let f = own * shade;
                let [r, g, b] = self.rgb[c];
                let add = SHAFT * 0.3 * tr * falloff * own * smooth(0.02, 0.15, r.max(g).max(b));
                let tw = if self.threads[c] > 0.002 { 1.5 * self.threads[c] * own * (0.7 + 0.3 * tr) * (0.75 + 0.25 * (t * 2.3 + c as f32 * 0.37).sin()) } else { 0.0 };
                self.rgb[c] = [r * f + add * sc[0] + tw * 0.95, g * f + add * sc[1] + tw * 0.9, b * f + add * sc[2] + tw];
                self.keep[c] *= (f + (add + tw) * 2.0).max(0.05);
                if tw > 0.25 {
                    self.stroke[c] = 0.0; // threads print as dots of light, not strokes
                }
            }
        }
    }

    /// Dust drifting through space: dotted violet trails and a few white glints
    fn dust(&mut self, t: f32) {
        let (cols, rows, cw, ch) = (self.cols, self.rows, self.cw, self.ch);
        let (wp, hp) = (cols as f32 * cw, rows as f32 * ch);
        for tr in &self.trails {
            let s = t * tr.v;
            for k in 0..tr.len {
                let x = (tr.x * wp + tr.dx * (s - k as f32 * cw * 1.6)).rem_euclid(wp);
                let y = (tr.y * hp + tr.dy * (s - k as f32 * ch * 1.3)).rem_euclid(hp);
                let c = (y / ch) as usize * cols + (x / cw) as usize;
                if c >= self.rgb.len() {
                    continue;
                }
                let ray = &self.rays[c];
                let [r, g, b] = self.rgb[c];
                if r.max(g).max(b) > 0.06 || (ray.hits == 0 && ray.ring > 0.05) || (ray.hits == 0 && ray.star == 0.0 && ray.ring == 0.0 && ray.hole) {
                    continue;
                }
                if k == 0 && tr.glint {
                    let v = 0.9 + 0.3 * (t * 2.0 + tr.ph).sin();
                    self.rgb[c] = [r + v, g + v * 0.95, b + v];
                } else {
                    let f = tr.b * (1.0 - k as f32 / tr.len as f32) * (0.7 + 0.3 * (t * 1.3 + tr.ph + k as f32).sin());
                    self.rgb[c] = [r + f * 0.62, g + f * 0.3, b + f];
                }
            }
        }
    }

    /// This frame's dust for the graphics card: per cell its strength (red, / 0.4) and a glint (green, / 1.3);
    /// the shader adds it where nothing else shines
    fn dust_cells(&self, t: f32, into: &mut Vec<u8>) {
        let (cols, rows, cw, ch) = (self.cols, self.rows, self.cw, self.ch);
        let (wp, hp) = (cols as f32 * cw, rows as f32 * ch);
        into.clear();
        into.resize(cols * rows * 4, 0);
        for tr in &self.trails {
            let s = t * tr.v;
            for k in 0..tr.len {
                let x = (tr.x * wp + tr.dx * (s - k as f32 * cw * 1.6)).rem_euclid(wp);
                let y = (tr.y * hp + tr.dy * (s - k as f32 * ch * 1.3)).rem_euclid(hp);
                let c = (y / ch) as usize * cols + (x / cw) as usize;
                if c >= cols * rows {
                    continue;
                }
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                if k == 0 && tr.glint {
                    into[c * 4 + 1] = into[c * 4 + 1].max(byte((0.9 + 0.3 * (t * 2.0 + tr.ph).sin()) / 1.3));
                } else {
                    let f = tr.b * (1.0 - k as f32 / tr.len as f32) * (0.7 + 0.3 * (t * 1.3 + tr.ph + k as f32).sin());
                    into[c * 4] = into[c * 4].max(byte(f / 0.4));
                }
            }
        }
    }

    /// Each cell's character and colour, and the glow behind
    fn characters_and_glow(&mut self, t: f32) {
        let (cols, rows) = (self.cols, self.rows);
        let slot = |g: char| GLYPHS.chars().position(|c| c == g).map_or(0, |k| k as u8 + 1);
        // how much of its cell each character inks, for the glow round it
        let ink_of = |g: char| match g {
            '.' => 0.06,
            '·' => 0.05,
            '•' => 0.14,
            '●' => 0.33,
            '=' => 0.16,
            '#' => 0.3,
            '0' | '1' => 0.2,
            '~' => 0.1,
            '\'' => 0.05,
            _ => 0.11,
        };
        self.cell.fill(0);
        for j in 0..rows {
            for i in 0..cols {
                let c = j * cols + i;
                let ray = &self.rays[c];
                let (ii, jj) = (i as i32, j as i32);
                let [mut r, mut g, mut b] = self.rgb[c];
                if ray.hits > 0 && self.tinted[c] < 0.05 {
                    // colour jitter, re-rolled now and then: white, pink, violet and blue side by side
                    let roll = (t * 1.7 + hash(ii, jj, 9) as f32 * 7.0).floor() as i32;
                    let hj = hash(ii, jj, roll) as f32 - 0.5;
                    let bj = 1.0 + (hash(jj, ii, roll + 3) as f32 - 0.5) * 0.7 * CHAOS;
                    let sh = hj * 0.5 * CHAOS;
                    r *= bj * (1.0 + sh);
                    b *= bj * (1.0 - sh * 0.6);
                    g *= bj * (1.0 - sh.abs() * 0.5);
                }
                let y = r.max(g).max(b);
                let soft = [(r * 0.353).min(1.0), (g * 0.353).min(1.0), (b * 0.353).min(1.0), 0.0];
                self.wash[c] = soft;
                self.near[c] = [0.0; 4];
                if y < 0.035 {
                    continue;
                }
                // faint cells break up into specks, fixed to the cell
                if y < 0.09 && hash(ii, jj, 3) as f32 > y / 0.09 {
                    continue;
                }
                let glyph = if ray.hits == 0 && ray.ring > 0.15 {
                    if y > 0.9 { '#' } else { '=' }
                } else if self.digits[c] > 0.5 && y > 0.14 {
                    if hash(ii, jj, (t * 0.8 + hash(jj, ii, 2) as f32 * 5.0).floor() as i32) > 0.45 { '1' } else { '0' }
                } else if self.stroke[c] > 0.4 && y > 0.16 {
                    // a stroke's tilt wanders a little and is re-rolled now and then: broken, mixed dashes like the reel
                    let roll = (t * 0.9 + hash(ii, jj, 14) as f32 * 5.0).floor() as i32;
                    let a = ray.angf + (hash(ii, jj, roll + 20) as f32 - 0.5) * 1.1 * CHAOS;
                    let k = stroke_of(a);
                    if k == 0 && hash(ii, jj, 13) > 0.6 {
                        '~'
                    } else if k == 2 && hash(ii, jj, 15) > 0.55 {
                        '\''
                    } else {
                        STROKES[k]
                    }
                } else if y < 0.1 {
                    '.'
                } else if y < 0.2 {
                    '·'
                } else if y < 0.42 {
                    '•'
                } else {
                    '●'
                };
                // the ink: bright enough to read, the colour kept
                let mot = if ray.hits > 0 { self.keep[c].max(0.08) } else { 1.0 };
                let sc = ((0.5 * BR * BR + y * (0.4 + 0.6 * BR)).min(1.6) / y) * mot;
                let ink = [(r * sc).min(1.0), (g * sc).min(1.0), (b * sc).min(1.0)];
                let byte = |x: f32| (x * 255.0).round() as u8;
                self.cell[c * 4..c * 4 + 4].copy_from_slice(&[byte(ink[0]), byte(ink[1]), byte(ink[2]), slot(glyph)]);
                // each character glows a little round itself
                let k = ink_of(glyph) * (0.36 + 0.25) * BR * BR / 0.225;
                self.near[c] = [ink[0] * k + soft[0] * 0.06 * BR, ink[1] * k + soft[1] * 0.06 * BR, ink[2] * k + soft[2] * 0.06 * BR, 0.0];
            }
        }
        // the glow: the soft light blurred 2.2 rows, the characters' own glow half a row
        let (cw, ch) = (self.cw, self.ch);
        let all = glow::Part { x0: 0, y0: 0, x1: cols, y1: rows };
        let far = ch * 2.2;
        glow::blur(&mut self.wash, &mut self.spare, cols, all, far / cw, far / ch);
        let near = ch * 0.5;
        glow::blur(&mut self.near, &mut self.spare, cols, all, near / cw, near / ch);
        let a = (0.13 + 0.1 * CHAOS) * BR;
        for ((p, w), n) in self.picture.iter_mut().zip(&self.wash).zip(&self.near) {
            *p = [w[0] * a + n[0], w[1] * a + n[1], w[2] * a + n[2], 0.0];
        }
    }

    fn frame(&mut self, out: &mut Out, look: &Look) -> Option<String> {
        let (t, now) = (look.t as f32, look.now);
        let flash = look.apps.flash(now);
        let clumps = self.clumps_now(t, now, look.apps);
        let on_cpu = matches!(self.draws, Draws::Cpu(_));
        if on_cpu {
            self.light(t, now, look, flash, &clumps);
            self.shafts(t);
            self.dust(t);
            self.characters_and_glow(t);
        }
        self.tick += 1;
        // the waiting app under the cursor: its clump in the cell there, or the
        // nearest one within a row or so (a clump can be thin where the disk is squeezed)
        let over = look.cursor.and_then(|(x, y)| {
            let (ci, cj) = ((x / self.cw).floor() as i32, (y / self.ch).floor() as i32);
            let reach = (1.4 * self.ch).max(12.0);
            let (ri, rj) = ((reach / self.cw).ceil() as i32, (reach / self.ch).ceil() as i32);
            let mut best: Option<(f32, usize)> = None;
            for j in (cj - rj)..=(cj + rj) {
                for i in (ci - ri)..=(ci + ri) {
                    if i < 0 || j < 0 || i >= self.cols as i32 || j >= self.rows as i32 {
                        continue;
                    }
                    let Some(k) = self.app_at(j as usize * self.cols + i as usize, &clumps) else { continue };
                    let d = ((i as f32 + 0.5) * self.cw - x).hypot((j as f32 + 0.5) * self.ch - y);
                    if d <= reach && best.is_none_or(|b| d < b.0) {
                        best = Some((d, k));
                    }
                }
            }
            best.and_then(|(_, k)| look.apps.waiting.get(k).map(|a| a.source.clone()))
        });
        match (&over, &self.resting) {
            (Some(s), Some((r, _))) if s == r => {}
            (Some(s), _) => self.resting = Some((s.clone(), now)),
            (None, _) => self.resting = None,
        }
        if !on_cpu {
            let mut px = std::mem::take(&mut self.dust_px);
            self.dust_cells(t, &mut px);
            self.dust_px = px;
        }
        let (cols, rows) = (self.cols, self.rows);
        match (&mut self.draws, out) {
            (Draws::Gpu { layers, dust }, Out::Gpu(gpu, target)) => {
                // the numbers for the shader (eventhorizon.wgsl's u.x)
                let mut x = vec![[0.0f32; 4]; 24];
                x[1] = [self.cx, self.cy, self.rs, self.blob];
                let (band, ring_a, ring_c) = Self::messages_now(now, look.apps);
                let clumps = &clumps[..clumps.len().min(8)];
                let band = &band[..band.len().min(4)];
                x[2] = [flash, ring_a, clumps.len() as f32, band.len() as f32];
                x[3] = [ring_c[0], ring_c[1], ring_c[2], 0.0];
                for (k, cl) in clumps.iter().enumerate() {
                    x[4 + 2 * k] = [cl.x, cl.y, cl.fade, cl.bright];
                    x[5 + 2 * k] = [cl.colour[0], cl.colour[1], cl.colour[2], cl.k.map_or(-1.0, |k| k as f32)];
                }
                for (k, (e, c)) in band.iter().enumerate() {
                    x[20 + k] = [*e, c[0], c[1], c[2]];
                }
                let size = wgpu::Extent3d { width: cols as u32, height: rows as u32, depth_or_array_layers: 1 };
                let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((cols * 4) as u32), rows_per_image: None };
                gpu.queue.write_texture(dust.as_image_copy(), &self.dust_px, layout, size);
                layers.draw(gpu, target, t, 0.0, 0.0, &x);
            }
            (Draws::Cpu(draw), Out::Cpu(frame)) => draw.draw(frame, &self.cell, &self.picture, &[], [0.0; 3]),
            _ => {}
        }
        over
    }
}

impl Painter for EventHorizon {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        self.frame(&mut Out::Gpu(gpu, target), look)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        self.frame(&mut Out::Cpu(frame), look)
    }
}

/// The dust trails, placed once per size
fn debris(cols: usize, rows: usize) -> Vec<Trail> {
    let n = ((cols * rows) as f32 / 900.0 * CHAOS).round() as i32;
    (0..n)
        .map(|i| {
            let h = |k: i32| hash(i, k, 61) as f32;
            // mostly down-right diagonals, some the other way
            let ang = (0.55 + (h(1) - 0.5) * 0.7) * if h(7) > 0.5 { 1.0 } else { -1.0 };
            Trail { x: h(2), y: h(3), dx: ang.cos(), dy: ang.sin(), len: 4 + (h(4) * 10.0) as usize, v: 3.0 + h(5) * 7.0, b: 0.08 + 0.22 * h(6).powi(2), glint: h(8) > 0.82, ph: h(9) * TAU }
        })
        .collect()
}

/// The trace, once per screen size: one ray per cell, spread over the CPU's cores
fn trace(cols: usize, rows: usize, cw: f32, ch: f32, cx: f32, cy: f32, rs: f32) -> Vec<Ray> {
    let mut rays = vec![Ray::default(); cols * rows];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let per = rows.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (k, part) in rays.chunks_mut(per * cols).enumerate() {
            s.spawn(move || {
                for (n, ray) in part.iter_mut().enumerate() {
                    let c = k * per * cols + n;
                    *ray = trace_one(c % cols, c / cols, cw, ch, cx, cy, rs);
                }
            });
        }
    });
    directions(&mut rays, cols, rows, cw, ch);
    rays
}

/// One cell's ray
fn trace_one(i: usize, j: usize, cw: f32, ch: f32, cx: f32, cy: f32, rs: f32) -> Ray {
    let mut ray = Ray::default();
    let e1 = [0.0, EL.sin(), -EL.cos()];
    let f = [-e1[0], -e1[1], -e1[2]];
    // camera up: world y without its forward part; right = up x forward
    let mut up = [-f[1] * f[0], 1.0 - f[1] * f[1], -f[1] * f[2]];
    let ul = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
    up = [up[0] / ul, up[1] / ul, up[2] / ul];
    let right = [up[1] * f[2] - up[2] * f[1], up[2] * f[0] - up[0] * f[2], up[0] * f[1] - up[1] * f[0]];
    let kpx = (BC / D) / rs as f64; // tangent per pixel
    let lapse = (1.0 - 2.0 / D).sqrt();
    let h = 0.012;
    let acc = |u: f64| 3.0 * u * u - u;
    let (cr, sr) = (ROLL.cos(), ROLL.sin());
    let x0 = (i as f64 + 0.5) * cw as f64 - cx as f64;
    let y0 = cy as f64 - (j as f64 + 0.5) * ch as f64;
    let (x, y) = (x0 * cr - y0 * sr, x0 * sr + y0 * cr);
    let mut d = [0.0; 3];
    for k in 0..3 {
        d[k] = f[k] + kpx * (x * right[k] + y * up[k]);
    }
    let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let d = [d[0] / dl, d[1] / dl, d[2] / dl];
    let nn = [e1[1] * d[2] - e1[2] * d[1], e1[2] * d[0] - e1[0] * d[2], e1[0] * d[1] - e1[1] * d[0]];
    let sn = (nn[0] * nn[0] + nn[1] * nn[1] + nn[2] * nn[2]).sqrt();
    if sn < 1e-7 {
        ray.hole = true;
        return ray; // straight in
    }
    let nn = [nn[0] / sn, nn[1] / sn, nn[2] / sn];
    let e2 = [nn[1] * e1[2] - nn[2] * e1[1], nn[2] * e1[0] - nn[0] * e1[2], nn[0] * e1[1] - nn[1] * e1[0]];
    let b = (D * sn) / lapse;
    // the crescent: just outside the shadow's edge, thick and white, brightest at
    // the lower left; measured in rows (in M it is thinner than a row)
    let side = ((0.5 + 0.5 * ((y0.atan2(x0)) as f32 - CRESA).cos()).powf(RSIDE)) as f64;
    let b_row = (ch as f64 * BC) / rs as f64;
    let w_rows = RINGW as f64 * (0.35 + 0.65 * side * side);
    let off = (b - BC) / b_row - 0.3 - 0.5 * w_rows;
    ray.ring = (RINGB as f64 * side.powf(1.5) * (-(off / (0.5 * w_rows).max(0.5)).powi(6)).exp()) as f32;
    // the dark round the crescent: the disk starts only past it
    let clear = (b - BC) / b_row < 0.3 + w_rows + GAPR as f64 * (0.4 + side);
    let mut u = 1.0 / D;
    let mut v = (1.0 / (b * b) - u * u * (1.0 - 2.0 * u)).max(0.0).sqrt();
    let mut phi = 0.0f64;
    let mut pk = (-e1[1]).atan2(e2[1]);
    if pk < 1e-4 {
        pk += std::f64::consts::PI;
    }
    let lrs = (ROUT as f64 / RIN as f64).ln();
    let (mut hits, mut fate) = (0usize, 0);
    let mut hr = [0.0f32; 3];
    let mut ha = [0.0f32; 3];
    let mut hg = [0.0f32; 3];
    let mut hl = [0.0f32; 3];
    for _ in 0..3000 {
        let k1 = acc(u);
        let k2 = acc(u + 0.5 * h * v + 0.125 * h * h * k1);
        let k3 = acc(u + h * v + 0.5 * h * h * k2);
        let un = u + h * v + (h * h * (k1 + 2.0 * k2)) / 6.0;
        let vn = v + (h * (k1 + 4.0 * k2 + k3)) / 6.0;
        while phi + h >= pk && hits < 3 {
            let uc = u + ((pk - phi) / h) * (un - u);
            if uc > 0.0 {
                let r = 1.0 / uc;
                if r > RIN as f64 && r < ROUT as f64 {
                    let (cp, sp) = (pk.cos(), pk.sin());
                    let p = [e1[0] * cp + e2[0] * sp, e1[1] * cp + e2[1] * sp, e1[2] * cp + e2[2] * sp];
                    let (w, lz) = (r.powf(-1.5), b * nn[1]);
                    let g = (1.0 - 3.0 / r).sqrt().max(0.55) / (1.0 + DOP * w * lz).max(0.25);
                    hr[hits] = r as f32;
                    ha[hits] = p[2].atan2(p[0]) as f32;
                    hg[hits] = g.clamp(0.2, 2.2) as f32;
                    hl[hits] = ((r / RIN as f64).ln() / lrs) as f32;
                    hits += 1;
                }
            }
            pk += std::f64::consts::PI;
            if uc <= 0.0 {
                break;
            }
        }
        u = un;
        v = vn;
        phi += h;
        if u >= 0.5 {
            fate = 1;
            break;
        }
        if u <= 0.0 {
            fate = 2;
            break;
        }
        if phi > 5.0 * std::f64::consts::PI {
            fate = 1;
            break;
        }
    }
    // like the reel: the shadow is a clean round hole, never covered by the disk in front of it
    let fell = fate == 1 || clear;
    ray.hits = if fell { 0 } else { hits as u8 };
    ray.hole = fell;
    ray.r = hr;
    ray.az = ha;
    ray.g = hg;
    ray.lr = hl;
    if fate == 2 {
        // stars on the sky the ray reaches
        let (cp, sp) = (phi.cos(), phi.sin());
        let p = [e1[0] * cp + e2[0] * sp, e1[1] * cp + e2[1] * sp, e1[2] * cp + e2[2] * sp];
        let (lon, lat) = (p[2].atan2(p[0]), p[1].clamp(-1.0, 1.0).asin());
        let gs = 1.3 * cw as f64 * kpx;
        let (gi, gj) = ((lon / gs).floor() as i32, (lat / gs).floor() as i32);
        if hash(gi, gj, 77) > 0.9965 {
            ray.star = (0.25 + 0.75 * hash(gi, gj, 78).powi(3)) as f32;
        }
    }
    ray
}

/// Each cell's stroke direction: along lines of one radius, from its neighbours' first crossings
fn directions(rays: &mut [Ray], cols: usize, rows: usize, cw: f32, ch: f32) {
    let lr_at = |rays: &[Ray], i: isize, j: isize| -> Option<f32> {
        if i < 0 || j < 0 || i >= cols as isize || j >= rows as isize {
            return None;
        }
        let r = &rays[j as usize * cols + i as usize];
        (r.hits > 0).then_some(r.lr[0])
    };
    let mut out = Vec::with_capacity(rays.len());
    for j in 0..rows as isize {
        for i in 0..cols as isize {
            let c = j as usize * cols + i as usize;
            if rays[c].hits == 0 {
                out.push((0.0, 0u8, 0.0));
                continue;
            }
            let l0 = rays[c].lr[0];
            let at = |ii, jj| lr_at(rays, ii, jj).unwrap_or(l0);
            let gx = at(i + 1, j) - at(i - 1, j);
            let gy = at(i, j + 1) - at(i, j - 1);
            let (gxp, gyp) = (gx / (2.0 * cw), gy / (2.0 * ch));
            // a jump between images: keep level
            let big = gxp.abs() + gyp.abs() > 0.02;
            let a = gxp.atan2(-gyp).rem_euclid(PI);
            out.push(if big { (0.0, 0, 2.0) } else { (a, stroke_of(a) as u8, (gxp * cw).hypot(gyp * ch) * NL) });
        }
    }
    for (r, (a, k, l)) in rays.iter_mut().zip(out) {
        r.angf = a;
        r.ang = k;
        r.lpc = l;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_a_crescent_and_a_disk() {
        // at 1600x900: the middle of the hole falls in, the crescent shows, the disk crosses below it
        let (cw, ch) = (8.0, 10.0);
        let (cols, rows) = (200, 90);
        let (cx, cy, rs) = (0.27 * 1600.0, 0.42 * 900.0, SIZE * 900.0);
        let rays = trace(cols, rows, cw, ch, cx, cy, rs);
        let at = |x: f32, y: f32| rays[(y / ch) as usize * cols + (x / cw) as usize];
        assert!(at(cx, cy).hole && at(cx, cy).hits == 0);
        assert!(rays.iter().any(|r| r.ring > 1.0));
        let below = at(cx, cy + rs * 1.6);
        assert!(below.hits > 0, "the disk passes under the hole");
        assert!(rays.iter().filter(|r| r.hits > 0).count() > cols * rows / 5);
    }

    #[test]
    fn noise_repeats_round_the_disk() {
        for k in 0..20 {
            let y = k as f32 * 0.37;
            assert!((vnp(0.3, y, 5, 12) - vnp(12.3, y, 5, 12)).abs() < 1e-6);
        }
    }
}
