//! The glow renderer on the CPU: shimmer.wgsl, pond.wgsl, cloudsea.wgsl and
//! the shared water.wgsl / glow.wgsl ported line for line. Keep them in step:
//! a change to a .wgsl file needs the same change here (compare `--still`
//! with `--still --cpu`).
//!
//! The light is worked out once per character cell. Two things differ from
//! the shaders in how, not in what:
//!   - a point's bloom: the GPU looks at the 7 x 5 cells round every pixel;
//!     here each bright cell adds its bloom to the pixels round it, and the
//!     bloom is split into parts across times parts down (its round glow and
//!     its cross are both made of such products), so each pixel costs a few
//!     multiplications instead of five `exp`s per neighbour;
//!   - the cloud sea: the GPU tries every row of swells for every cell; here
//!     rows whose highest possible crest is below the cell are skipped
//!     (they would be skipped anyway, after working out their profile).

use super::undersea as us;
use super::{CAMH, FOV, LAM, NSWELL, NW, ST, TH};
use crate::cpu::inkwash::{Glyphs, Ink, ONE, WashCells, blur4};
use crate::cpu::{Frame, in_bands};
use crate::gpu::{Dims, FONT_BOLD, INK, atlas_pixels};
use crate::noise::{hash3, smooth, vn};
use std::f64::consts::TAU;

/// Which wallpaper's light
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Shimmer,
    Pond,
    CloudSea,
    Undersea,
}

/// The waves' tables (glow.rs `wave_tables`, as the shader gets them: six decimals)
pub struct Waves {
    lam: [f32; NW],
    kk: [f32; NW],
    dx: [f32; NW],
    dy: [f32; NW],
    st: [f32; NW],
    px: [f32; NW],
    py: [f32; NW],
}

impl Waves {
    pub fn new(steep: f64) -> Waves {
        let table = |f: &dyn Fn(usize) -> f64| -> [f32; NW] { std::array::from_fn(|i| format!("{:.6}", f(i)).parse().unwrap_or(0.0)) };
        Waves {
            lam: table(&|i| LAM[i]),
            kk: table(&|i| TAU / LAM[i]),
            dx: table(&|i| TH[i].sin()),
            dy: table(&|i| -TH[i].cos()),
            st: table(&|i| ST[i] * steep),
            px: table(&|i| (i as f64 * 2.4).cos()),
            py: table(&|i| (i as f64 * 2.4).sin()),
        }
    }
}

/// The cloud sea's rows of swells: the nearest and farthest distance below the horizon, how many
#[derive(Clone, Copy)]
pub struct SeaRows {
    pub r0: f32,
    pub rn: f32,
    pub n: usize,
}

/// The numbers a frame's cells are worked out from (the shader's `u`)
struct U<'a> {
    x: &'a [[f32; 4]],
    t: f32,
    flash: f32,
    n: usize,
    cell: [f32; 2],
    res: [f32; 2],
    waves: &'a Waves,
    /// the cloud sea's rows' distances, far to near
    rows: &'a [f32],
    r0: f32,
    rn: f32,
}

/// A cell's three outputs (the shaders' L0, L1, L2)
type Cell = [[f32; 4]; 3];

/// A point's bloom, ready to add to the pixels round its cell
struct Bloom {
    /// its colour times its strength
    rgb: [f32; 3],
    /// its cell's middle, CSS px
    mid: [f32; 2],
    size: f32,
    /// the first pixel column it reaches, and where its parts across start in `across`
    x0: usize,
    from: usize,
    len: usize,
}

pub struct GlowCpu {
    dims: Dims,
    kind: Kind,
    waves: Waves,
    rows: Vec<f32>,
    sea: Option<SeaRows>,
    glyphs: Glyphs,
    cells: Vec<Cell>,
    inks: Vec<Ink>,
    /// under the surface: its light shafts, one in every 2 x 2 cells (the
    /// shafts, the waiting apps' beams, which app's beam is strongest)
    shafts: Vec<[f32; 3]>,
}

const POINT: f32 = 2.4;

impl GlowCpu {
    pub fn new(dims: Dims, ramp: &str, kind: Kind, waves: Waves, sea: Option<SeaRows>) -> GlowCpu {
        let atlas = atlas_pixels(&dims, ramp, FONT_BOLD);
        let n = dims.cols as usize * dims.rows as usize;
        // the rows' distances, worked out as the shader does: R0 * (RN / R0)^(j / (NROWS - 1))
        let rows = sea.map_or(Vec::new(), |s| (0..s.n).map(|j| s.r0 * (s.rn / s.r0).powf(j as f32 / (s.n - 1) as f32)).collect());
        GlowCpu { glyphs: Glyphs::new(atlas, *INK, dims.cw, dims.ch, dims.dpr), dims, kind, waves, rows, sea, cells: vec![[[0.0; 4]; 3]; n], inks: vec![Ink::default(); n], shafts: Vec::new() }
    }

    /// One frame, from the numbers glow.rs worked out for the shaders
    pub fn draw(&mut self, frame: &mut Frame, t: f32, flash: f32, n: f32, x: &[[f32; 4]]) {
        let d = self.dims;
        let (cols, rows) = (d.cols as usize, d.rows as usize);
        let sea = self.sea.unwrap_or(SeaRows { r0: 0.0, rn: 0.0, n: 0 });
        let u = U { x, t, flash, n: n as usize, cell: [d.cw, d.ch], res: [d.w, d.h], waves: &self.waves, rows: &self.rows, r0: sea.r0, rn: sea.rn };
        let kind = self.kind;

        // every cell's light
        in_bands(&mut self.cells, cols, |r0, band| {
            for (i, cell) in band.iter_mut().enumerate() {
                let (c, r) = (i % cols, r0 + i / cols);
                *cell = match kind {
                    Kind::Shimmer => shimmer(&u, c, r),
                    Kind::Pond => pond(&u, c, r),
                    Kind::CloudSea => cloud_sea(&u, c, r),
                    Kind::Undersea => undersea(&u, c, r),
                };
            }
        });
        if kind == Kind::Undersea {
            undersea_mix(&u, &mut self.cells, &mut self.shafts, cols, rows);
        }

        // the wash behind (softened for the cloud sea), and each cell's character light
        let wash: Vec<[f32; 4]> = self.cells.iter().map(|c| c[1]).collect();
        let wash = if kind == Kind::CloudSea { blur4(cols, rows, &wash) } else { wash };
        let cells = &self.cells;
        let soft = &wash;
        in_bands(&mut self.inks, cols, |r0, band| {
            for (j, ink) in band.iter_mut().enumerate() {
                let i = r0 * cols + j;
                let [l0, _, l2] = cells[i];
                let g = if kind == Kind::CloudSea { (l0[3] - x[3][3] * soft[i][3] - x[4][0]).max(0.0) * x[4][1] * l2[3] + l0[0] } else { l0[0] };
                *ink = character(g, [l2[0], l2[1], l2[2]]);
            }
        });

        // the points' blooms, by the row of cells they sit in
        let (cwd, w) = ((d.cw * d.dpr).round() as usize, frame.w);
        // a point's cross of light, beside its round glow (glow.wgsl FLARE)
        let flare = if kind == Kind::Undersea { us::FLARE } else { 0.55 };
        let mut blooms: Vec<Vec<Bloom>> = (0..rows).map(|_| Vec::new()).collect();
        let mut across: Vec<[f32; 3]> = Vec::new();
        for (i, [l0, _, l2]) in self.cells.iter().enumerate() {
            if l0[1] < 0.04 {
                continue;
            }
            let (c, r) = (i % cols, i / cols);
            let (s, far) = (l0[1], l0[2]);
            let size = d.ch * (0.34 + 0.26 * s.min(1.6)) * (1.35 - 0.55 * far);
            let k = 0.6 * s;
            let rgb = [0, 1, 2].map(|j| (l2[j] + (1.0 - l2[j]) * 0.45) * k);
            let mid = [(c as f32 + 0.5) * d.cw, (r as f32 + 0.5) * d.ch];
            // the pixels of the cells 3 either side: the bloom's parts across them
            let x0 = c.saturating_sub(3) * cwd;
            let x1 = ((c + 4) * cwd).min(w);
            let from = across.len();
            for px in x0..x1 {
                let rx = (px as f32 + 0.5) / d.dpr - mid[0];
                let fade = 1.0 - smooth(0.55, 1.0, rx.abs() / (3.5 * d.cw));
                across.push([fade * (-rx * rx / (size * size)).exp(), fade * (-rx.abs() / (size * 1.6)).exp(), fade * (-rx.abs() / 1.1).exp()]);
            }
            blooms[r].push(Bloom { rgb, mid, size, x0, from, len: x1 - x0 });
        }
        let (chd, dpr, ch) = ((d.ch * d.dpr).round() as usize, d.dpr, d.ch);
        let add_blooms = |y: usize, line: &mut [i32]| {
            let row = (y / chd).min(rows - 1);
            let css_y = (y as f32 + 0.5) / dpr;
            for list in &blooms[row.saturating_sub(2)..(row + 3).min(rows)] {
                for b in list {
                    let ry = css_y - b.mid[1];
                    let fade = 1.0 - smooth(0.55, 1.0, ry.abs() / (2.5 * ch));
                    if fade <= 0.0 {
                        continue;
                    }
                    // round = A(x) D(y); the cross = B(x) E(y) + C(x) F(y)
                    let dd = fade * (-ry * ry / (b.size * b.size)).exp();
                    let e = flare * fade * (-ry.abs() / 1.1).exp();
                    let f = flare * fade * (-ry.abs() / (b.size * 1.1)).exp();
                    let k = b.rgb.map(|v| v * ONE);
                    // Away from the bloom's middle row only its upright arm (C(x) F(y), C = e^-|rx|/1.1)
                    // still adds light that shows: keep to the pixels where it is over 1/512 of a level
                    let top = k[0].max(k[1]).max(k[2]);
                    let (mut j0, mut j1) = (0, b.len);
                    if (dd + e) * top < 0.5 {
                        let reach = 1.1 * (2.0 * f * top).max(1.0).ln() * dpr; // device px either side of the middle
                        let mid = b.mid[0] * dpr - b.x0 as f32;
                        j0 = (mid - reach).floor().max(0.0) as usize;
                        j1 = ((mid + reach).ceil().max(0.0) as usize).min(b.len);
                    }
                    for (j, a) in across[b.from..b.from + b.len].iter().enumerate().take(j1).skip(j0) {
                        let v = a[0] * dd + a[1] * e + a[2] * f;
                        let p = &mut line[(b.x0 + j) * 3..(b.x0 + j) * 3 + 3];
                        p[0] += (k[0] * v) as i32;
                        p[1] += (k[1] * v) as i32;
                        p[2] += (k[2] * v) as i32;
                    }
                }
            }
        };

        self.glyphs.draw(frame, &WashCells { rgb: &wash, cols, rows }, &self.inks, add_blooms);
    }
}

/// glow.wgsl `screenCol`'s character: by brightness from the ramp . : ; + * # @, in the light's colour
fn character(g: f32, col: [f32; 3]) -> Ink {
    if g <= 0.07 {
        return Ink::default();
    }
    let slot = match g {
        g if g < 0.2 => 0,
        g if g < 0.38 => 1,
        g if g < 0.6 => 2,
        g if g < 0.95 => 3,
        g if g < 1.6 => 4,
        g if g < 2.3 => 5,
        _ => 6,
    };
    let k = 0.3 + 0.7 * (g * 0.9).clamp(0.0, 1.0);
    let white = ((g - 1.2) * 0.6).clamp(0.0, 0.85);
    // colours in steps of 6, like the web's
    let q = col.map(|v| {
        let ink = v * k + (1.0 - v * k) * white;
        ((ink * 255.0 / 6.0 + 0.5).floor() * 6.0).clamp(0.0, 255.0) as u8
    });
    Ink { slot: slot + 1, rgb: q }
}

// ---- small vector helpers ----
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn mix3(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}
fn rgb(v: [f32; 4]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}

// ---- the water (water.wgsl) ----
struct Water {
    dir: [f32; 3],
    th: f32,
    w: [f32; 2],
    g: [f32; 2],
    vr: f32,
    fw: f32,
    px: [f32; 2],
}

/// The ray through a cell's middle and where it meets the water
fn ray(u: &U, c: usize, r: usize) -> ([f32; 2], [f32; 3]) {
    let px = [(c as f32 + 0.5) * u.cell[0], (r as f32 + 0.5) * u.cell[1]];
    let p = [(px[0] - 0.5 * u.res[0]) / u.res[1], -((px[1] - 0.5 * u.res[1]) / u.res[1])];
    (px, norm3([p[0] * FOV, -0.7071 + p[1] * FOV * 0.7071, 0.7071 + p[1] * FOV * 0.7071]))
}

/// rip: how much the ripples are ruffled (1 = calm)
fn water(u: &U, c: usize, r: usize, rip: f32) -> Water {
    let wv = u.waves;
    let (px, dir) = ray(u, c, r);
    let th = CAMH / -dir[1];
    let w = [dir[0] * th, dir[2] * th];
    let fw = th * u.cell[1] / u.res[1] * FOV / -dir[1];
    let t = u.t;
    let ww = [
        w[0] + 0.7 * (w[1] * 0.31 + t * 0.07).sin() + 0.3 * (w[1] * 0.83 + w[0] * 0.4 + 1.3).sin(),
        w[1] + 0.7 * (w[0] * 0.27 - t * 0.05).sin() + 0.3 * (w[0] * 0.71 - w[1] * 0.3 + t * 0.04).sin(),
    ];
    let wr = [ww[0] + 0.14 * (ww[1] * 2.3 + ww[0] * 0.9 + t * 0.3).sin(), ww[1] + 0.14 * (ww[0] * 2.1 - ww[1] * 1.1 - t * 0.25).sin()];
    let (mut g, mut vr) = ([0.0f32; 2], 0.0f32);
    for k in 0..NW {
        let fk = k as f32;
        let mut st = wv.st[k];
        let mut wi = ww;
        if k >= NSWELL {
            // ripples come in drifting patches and their lines wander: never a regular weave
            st *= rip * 0.85 * (0.55 + 0.45 * ((ww[0] * wv.px[k] + ww[1] * wv.py[k]) * 0.45 + fk * 2.1 + t * 0.05).sin());
            wi = wr;
        }
        let keep = 1.0 - smooth(0.25, 0.6, fw / wv.lam[k]); // waves finer than a cell become roughness
        let v = st * ((wv.dx[k] * wi[0] + wv.dy[k] * wi[1]) * wv.kk[k] - u.x[k / 4][k % 4] + fk * 1.7).cos() * keep;
        g[0] += wv.dx[k] * v;
        g[1] += wv.dy[k] * v;
        vr += st * st * 0.5 * (1.0 - keep * keep);
    }
    Water { dir, th, w, g, vr, fw, px }
}

/// e^-a, or 0 where it is too small to show
#[inline]
fn gauss(a: f32) -> f32 {
    if a > 18.0 { 0.0 } else { (-a).exp() }
}

// ---- shimmer (shimmer.wgsl) ----
fn shimmer(u: &U, c: usize, r: usize) -> Cell {
    const TOL2: f32 = 0.002116;
    const GUST_S: f32 = 5.0;
    const STREAK: f32 = 1.6;
    let x = u.x;
    let (ci, ri) = (c as i32, r as i32);
    // gusts: bands of ruffled water crossing from far to near, in the app's colour
    let (_, dir0) = ray(u, c, r);
    let th0 = CAMH / -dir0[1];
    let w0 = [dir0[0] * th0, dir0[2] * th0];
    let mut band = 0.0f32;
    let mut gcol = rgb(x[3]);
    for j in 0..3 {
        let age = x[6 + j][3];
        if age < 0.0 {
            continue;
        }
        let z_f = 17.0 - 16.0 * age / GUST_S;
        let patchy = 0.55 + 0.45 * (w0[0] * 0.9 + (w0[1] * 0.7).sin() * 1.5 + 2.0).sin();
        let e = (w0[1] - z_f) / 1.3;
        let b = (-e * e).exp() * patchy * smooth(0.0, 0.5, age);
        band = band.max(b);
        gcol = mix3(gcol, rgb(x[6 + j]), (b * 1.6 + x[9][j]).clamp(0.0, 1.0));
    }
    let wt = water(u, c, r, 1.0 + 0.9 * band);
    let (dir, th, w, g, vr, px) = (wt.dir, wt.th, wt.w, wt.g, wt.vr, wt.px);
    let h = norm3([x[5][0] - dir[0], x[5][1] - dir[1], x[5][2] - dir[2]]);
    let dd = [g[0] + h[0] / h[1], g[1] + h[2] / h[1]];
    let d2 = dot2(dd, dd);
    let far = smooth(9.0, 13.5, th);
    let t2 = TOL2 + vr;
    let thh = TOL2 * 7.0 + vr;
    let mut glint = 3.2 * (0.1 + 0.9 * far) * (TOL2 / t2) * (-d2 / (2.0 * t2)).exp() + 0.45 * (0.55 + 0.45 * far) * (TOL2 * 7.0 / thh) * (-d2 / (2.0 * thh)).exp();
    let sheen = (-d2 / (2.0 * (0.03 + vr))).exp();
    let wat = (0.5 + 1.7 * (g[0] * 0.25 - g[1])).clamp(0.0, 1.0).powf(2.2) * (0.4 + 0.4 * smooth(3.0, 14.0, th)) + 0.9 * sheen;
    // the cell's point of glitter: a facet with a tilt of its own
    let ma = 6.2831853 * hash3(ci, ri, 1) + u.t * (0.1 + 0.25 * hash3(ci, ri, 3));
    let mr = 0.06 * (-2.0 * hash3(ci, ri, 2).max(1e-4).ln()).sqrt() * if hash3(ci, ri, 5) > 0.8 { 2.6 } else { 1.0 };
    let (mc, ms) = (ma.cos(), ma.sin());
    let sd = [dd[0] + mr * mc, dd[1] + mr * ms];
    let s0 = 0.001 * (2.0 - far);
    let ts = s0 + vr * 0.5;
    let hb = hash3(ci, ri, 4);
    let mut s = smooth(0.2, 0.9, (s0 / ts) * gauss(dot2(sd, sd) / (2.0 * ts))) * (0.45 + 1.55 * hb * hb);
    glint *= 1.0 + 1.2 * u.flash;
    s *= 1.0 + 0.8 * u.flash;
    // the floating lights: the light itself, and its reflection where the water tilts right for it
    let (mut lg, mut ls, mut wsum) = (0.0f32, 0.0f32, 0.0f32);
    let (mut lc, mut lh) = ([0.0f32; 3], [0.0f32; 3]);
    for j in 0..8 {
        let lit = x[18 + j][3];
        if lit <= 0.0 {
            continue;
        }
        let e = [w[0] - x[10 + j][0], w[1] - x[10 + j][1]];
        if e[0].abs() > 1.5 || e[1] > 1.0 || e[1] < -(STREAK + 0.6) {
            continue;
        }
        let q = e[0] / 0.4;
        let env = (-q * q).exp() * smooth(-STREAK, -STREAK * 0.55, e[1]) * (1.0 - smooth(-0.1, 0.12, e[1])) * (1.0 + 0.5 * e[1] / STREAK);
        let l = [g[0] - e[0] * 0.7, (g[1] + 0.03) * 0.6];
        let tl = 0.0012 + vr;
        let mut gj = 1.1 * env * (0.0012 / tl) * gauss(dot2(l, l) / (2.0 * tl));
        let fd = [l[0] + 0.6 * mr * mc, l[1] + 0.6 * mr * ms];
        let t3 = ts * 3.0;
        let mut sj = smooth(0.2, 0.9, (s0 * 3.0 / t3) * gauss(dot2(fd, fd) / (2.0 * t3))) * (0.45 + 1.55 * hb * hb) * env;
        let rr = [px[0] - x[10 + j][2], px[1] - x[10 + j][3]];
        let d = dot2(rr, rr) / (u.cell[1] * u.cell[1]);
        if rr[0].abs() < u.cell[0] * 0.5 && rr[1].abs() < u.cell[1] * 0.5 {
            sj += 1.6;
        }
        gj = (gj + 3.0 * gauss(d / 0.3)) * lit;
        sj *= lit;
        let halo = gauss(d / 14.0) * lit;
        let wj = gj + POINT * sj + 0.5 * halo;
        lg += gj + POINT * sj;
        ls += sj;
        wsum += wj;
        for k in 0..3 {
            lc[k] += x[18 + j][k] * wj;
            lh[k] += x[18 + j][k] * (0.16 * gj.min(2.6) + 0.3 * halo);
        }
    }
    let sun = glint + POINT * s;
    let o0 = [sun + lg, s + ls, far, 1.0];
    let o1 = [0, 1, 2].map(|k| x[4][k] * (0.04 + 0.34 * wat) * x[3][3] + gcol[k] * 0.16 * glint.min(2.6) + lh[k]);
    if wsum > 1e-4 {
        gcol = mix3(gcol, lc.map(|v| v / wsum), wsum / (wsum + sun + 0.02));
    }
    [o0, [o1[0], o1[1], o1[2], 1.0], [gcol[0], gcol[1], gcol[2], 1.0]]
}

// ---- pond (pond.wgsl) ----
fn pond(u: &U, c: usize, r: usize) -> Cell {
    const F0: f32 = 0.03;
    const SKY: f32 = 4.0;
    const LIFT: f32 = 1.2;
    const GAIN: f32 = 2.4;
    const RING_L: f32 = 0.62;
    const RING_K: f32 = 10.134170;
    let x = u.x;
    let (ci, ri) = (c as i32, r as i32);
    let wt = water(u, c, r, 1.0);
    let (dir, w, px) = (wt.dir, wt.w, wt.px);
    let mut g = wt.g; // (pond.wgsl also adds the rings to the roughness, which it never reads)
    let mut gcol = rgb(x[3]);
    let mut wcol = rgb(x[4]);
    // rain: each drop a short train of ripples running outwards, fading as it widens
    let (mut splash, mut splash_msg, mut splash_c) = (0.0f32, 0.0f32, [1.0f32; 3]);
    let keep = 1.0 - smooth(0.25, 0.6, wt.fw / RING_L);
    let (mut csum, mut msum) = ([0.0f32; 3], 0.0f32);
    for j in 0..u.n {
        let (d, dc, ds) = (x[26 + j], x[66 + j], x[106 + j]);
        if ds[2] <= 0.0 && ds[3] <= 0.0 {
            continue;
        }
        // the landing's spark, in the cell it lands in
        let rr = [px[0] - ds[0], px[1] - ds[1]];
        if ds[3] > splash && rr[0].abs() < u.cell[0] * 0.5 && rr[1].abs() < u.cell[1] * 0.5 {
            splash = ds[3];
            splash_msg = dc[3];
            splash_c = rgb(dc);
        }
        let v = [w[0] - d[0], w[1] - d[1]];
        // not near its ring: first on squared distances (no square root for the many far ones)
        let (lo, hi) = ((d[2] - 3.0 * d[3]).max(0.0), d[2] + 3.0 * d[3] + 1e-3);
        let v2 = dot2(v, v);
        if v2 > hi * hi || v2 < lo * lo * 0.999 {
            continue;
        }
        let rad = v2.sqrt() + 1e-4;
        if (rad - d[2]).abs() > 3.0 * d[3] {
            continue;
        }
        let uu = (rad - d[2]) / d[3];
        let env = (-uu * uu).exp() * ds[2];
        let k = env * 0.6 * (RING_K * (rad - d[2])).cos() * keep / rad;
        g[0] += v[0] * k;
        g[1] += v[1] * k;
        for i in 0..3 {
            csum[i] += dc[i] * env * dc[3];
        }
        msum += env * dc[3];
    }
    // a coloured ring: its light is in the app's colour, and so, more softly, is the water it lifts
    if msum > 1e-4 {
        let avg = csum.map(|v| v / msum);
        gcol = mix3(gcol, avg, (msum * 5.0).clamp(0.0, 1.0));
        wcol = mix3(wcol, avg, 0.5 * (msum * 1.3).clamp(0.0, 1.0));
    }
    // the light: how much sky this bit of water mirrors, and how bright the sky is where its mirrored ray points
    let cloud = |p: [f32; 2]| 0.6 + 0.4 * (p[0] * 1.3 + 0.8 * (p[1] * 0.9 + u.t * 0.01).sin()).sin() * (p[1] * 1.1 + 1.0).sin();
    let nrm = norm3([-g[0], 1.0, -g[1]]);
    let dn = dir[0] * nrm[0] + dir[1] * nrm[1] + dir[2] * nrm[2];
    let fr = F0 + (1.0 - F0) * (1.0 - (-dn).clamp(0.0, 1.0)).powi(3);
    let fr0 = F0 + (1.0 - F0) * (1.0 + dir[1]).powi(3); // still water
    let rd = [dir[0] - 2.0 * dn * nrm[0], dir[1] - 2.0 * dn * nrm[1], dir[2] - 2.0 * dn * nrm[2]];
    let l = fr * cloud([rd[0] / rd[1].max(0.15), rd[2] / rd[1].max(0.15)]) * SKY;
    let l0 = fr0 * cloud([dir[0] / (-dir[1]).max(0.15), dir[2] / (-dir[1]).max(0.15)]) * SKY;
    let hb = hash3(ci, ri, 4);
    let h5 = hash3(ci, ri, 5);
    let mut glint = (l - LIFT * l0).max(0.0) * GAIN * (0.7 + 0.6 * hash3(ci, ri, 9));
    let wat = l * 4.0;
    // a small spark only on the steepest fresh crests
    let mut s = smooth(0.8, 1.7, glint) * if h5 > 0.55 { 0.3 + 1.2 * hb * hb } else { 0.0 };
    // the landing's spark: white for rain, the app's colour for a message's drop
    if splash > 0.0 {
        s = s.max(1.5 * splash);
        gcol = mix3([1.0; 3], splash_c, splash_msg * 0.85);
    }
    glint *= 1.0 + 1.2 * u.flash;
    s *= 1.0 + 0.8 * u.flash;
    // waiting apps: a very faint tint of the app's colour in the water where its drops keep landing
    let far = smooth(9.0, 13.5, wt.th);
    let mut lh = [0.0f32; 3];
    for j in 0..8 {
        let lit = x[18 + j][3];
        if lit <= 0.0 {
            continue;
        }
        let rr = [px[0] - x[10 + j][2], px[1] - x[10 + j][3]];
        let d = dot2(rr, rr) / (u.cell[1] * u.cell[1]);
        if d > 200.0 {
            continue;
        }
        for k in 0..3 {
            lh[k] += x[18 + j][k] * (0.1 * (-d / 40.0).exp() * lit);
        }
    }
    let sky = glint + POINT * s;
    let o1 = [0, 1, 2].map(|k| wcol[k] * (0.04 + 0.34 * wat) * x[3][3] + gcol[k] * 0.16 * glint.min(2.6) + lh[k]);
    [[sky, s, far, 1.0], [o1[0], o1[1], o1[2], 1.0], [gcol[0], gcol[1], gcol[2], 1.0]]
}

// ---- cloud sea (cloudsea.wgsl) ----
const HZ: f32 = 0.4;
const SUN_X: f32 = 0.62;
const WB: f32 = 2.6;
const TRAVEL: f32 = 3.0;

struct Sea {
    col: [f32; 3],
    up: f32,
    sky: bool,
}

fn profile(j: usize, uu: f32, du: f32) -> f32 {
    let k1 = 1.0 - smooth(0.15, 0.45, du * 2.1);
    let n = 0.65 * vn(uu * 0.9, j as f32 * 4.7, 11) + 0.35 * (0.5 + (vn(uu * 2.3 + 5.1, j as f32 * 3.1, 13) - 0.5) * k1);
    0.04 + 0.26 * smooth(0.2, 0.85, n).powf(1.1)
}

/// the wave and the fading tint a pulse leaves on the crests
fn pulse_at(u: &U, d: f32, rim: f32) -> [f32; 3] {
    let mut o = [0.0f32; 3];
    for i in 0..4 {
        let (age, life) = (u.x[5 + i][3], u.x[9][i]);
        if life <= 0.0 || age < 0.0 || age > life {
            continue;
        }
        let fade = (1.0 - age / life).powf(1.6);
        let front = (age / TRAVEL).min(1.0);
        let d_f = u.r0 * (u.rn / u.r0).powf(front);
        let lg = (d / d_f).ln() / 0.3;
        let w = (-lg * lg).exp() * if age < TRAVEL + 0.8 { 1.0 } else { 0.6 };
        let v = (w * (0.3 + 1.5 * rim) + rim * 0.2 * smooth(0.1, 1.0, front)) * fade;
        for k in 0..3 {
            o[k] += u.x[5 + i][k] * v;
        }
    }
    o
}

/// the sea's light at (x, y); `sky` when the point is above every crest
fn billow(u: &U, x: f32, y: f32, pix: f32) -> Sea {
    let (a, dk, k) = (u.x[0][0], u.x[0][1], u.x[0][2]);
    let gc = rgb(u.x[1]);
    let dxs = x - a / 2.0;
    let near = (-(x - a * SUN_X).abs() / 0.55).exp();
    let drift = u.t * 0.12;
    for (j, &d) in u.rows.iter().enumerate().rev() {
        let base = HZ + d;
        // (a crest is at most 0.3 d high: a row whose highest crest is below this point is skipped)
        if y < base - 0.31 * d {
            continue;
        }
        let uu = dxs / d * WB + drift + j as f32 * 13.7;
        let du = pix / d * WB;
        let h = profile(j, uu, du) * d;
        let top = base - h;
        if y < top {
            continue;
        }
        let s = (base - y) / h;
        let slope = (profile(j, uu + 0.05, du) - profile(j, uu - 0.05, du)) * 10.0;
        let side = (0.5 - slope * if x < a * SUN_X { -1.0 } else { 1.0 } * 0.9).clamp(0.0, 1.0);
        let rim = (-(y - top) / (0.006 + 0.05 * d)).exp();
        let face = s.clamp(0.0, 1.0);
        let amb = 0.5 + 0.5 * dk;
        let az = 0.25 + 0.9 * near;
        let shimmer = smooth(0.55, 0.85, vn(uu * 2.2 - u.t * 0.35, j as f32 * 1.7 + u.t * 0.25, 15)) * rim * (0.1 + 0.4 * near);
        let lit = ((0.1 * face + 0.3 * (side - 0.5) * face) * az + rim * (0.3 + 0.9 * near) + shimmer - 0.2 * smooth(0.0, -0.6, s)).max(0.0);
        let cool = 1.0 - (1.0 - near) * (1.0 - rim) * 0.35;
        let c = [0, 1, 2].map(|i| u.x[2][i] * amb * cool + gc[i] * k * lit);
        let hz = (-d / 0.05).exp() * 0.85;
        let hg = (0.3 + 0.7 * near).min(1.0);
        let haze = [gc[0] * k * 0.65 * hg, gc[1] * k * 0.65 * hg, gc[2] * k * 0.4 * hg];
        let p = pulse_at(u, d, rim);
        return Sea { col: [0, 1, 2].map(|i| c[i] + (haze[i] - c[i]) * hz + p[i]), up: 0.0, sky: false };
    }
    Sea { col: [0.0; 3], up: 0.0, sky: true }
}

fn sea_light(u: &U, x: f32, y: f32, pix: f32) -> Sea {
    let (a, dk, k) = (u.x[0][0], u.x[0][1], u.x[0][2]);
    let gc = rgb(u.x[1]);
    let mut o = if y > HZ { billow(u, x, y, pix) } else { Sea { col: [0.0; 3], up: 0.0, sky: true } };
    if o.sky {
        // sky: the glow along the horizon, fading up to deep blue-black
        let to_sun = ((x - a * SUN_X) * 0.5).hypot((y - HZ) * 2.0);
        let glow = (-to_sun * 2.6).exp();
        let up = (HZ - y).max(0.0) / HZ;
        let top = [0.02 + 0.02 * dk, 0.025 + 0.02 * dk, 0.07 + 0.03 * (1.0 - dk)];
        let base = mix3(gc, top, (up.powf(0.5) * 1.1).min(1.0));
        let band = (0.18 + 1.2 * glow) * k;
        let line = (-(y - HZ).abs() * 70.0).exp() * glow * 1.5 * k;
        let wide = (-(x - a * SUN_X).abs() * 0.9).exp();
        let streak = smooth(0.55, 0.92, vn(x * 2.2 + u.t * 0.02, y * 34.0, 21)) * (-up * 2.4).exp() * wide * k * 0.9;
        o.col = [0, 1, 2].map(|i| base[i] * band + gc[i] * (line + streak));
        o.up = up;
    }
    // the horizon line takes a pulse's colour too
    if y <= HZ + 0.02 {
        let line = (-(y - HZ).abs() * 45.0).exp();
        for i in 0..4 {
            let (age, life) = (u.x[5 + i][3], u.x[9][i]);
            if life <= 0.0 || age < 0.0 || age > life {
                continue;
            }
            let v = line * (1.0 - age / life).powf(1.3) * 0.45 * smooth(0.0, 0.6, age);
            for j in 0..3 {
                o.col[j] += u.x[5 + i][j] * v;
            }
        }
    }
    let f = 0.35 * u.flash * u.flash;
    for j in 0..3 {
        o.col[j] += gc[j] * f;
    }
    o
}

fn cloud_sea(u: &U, c: usize, r: usize) -> Cell {
    let (ci, ri) = (c as i32, r as i32);
    let p = [(c as f32 + 0.5) * u.cell[0] / u.res[1], (r as f32 + 0.5) * u.cell[1] / u.res[1]];
    let sea = sea_light(u, p[0], p[1], u.cell[0] / u.res[1]);
    let o = sea.col;
    let y = 0.3 * o[0] + 0.59 * o[1] + 0.11 * o[2];
    let mut s = 0.0f32; // only stars are points: clouds do not glitter
    let m = o[0].max(o[1]).max(o[2]).max(1e-3);
    let mut hue = o.map(|v| v / m);
    if sea.sky && sea.up > 0.3 && hash3(ci, ri, 9) < 0.0025 + 0.004 * (1.0 - u.x[0][1]) {
        let st = 0.55 * (0.4 + 0.6 * hash3(ci, ri, 10)) * (0.6 + 0.4 * (u.t * 2.0 + hash3(ci, ri, 11) * 6.283).sin());
        if st > s {
            s = st;
            hue = [0.85, 0.88, 1.0];
        }
    }
    s *= 1.0 + 0.8 * u.flash / u.x[4][2];
    let far = if sea.sky { 0.6 } else { (1.0 - (p[1] - HZ) / 0.6).clamp(0.0, 1.0) };
    let look = u.x[3];
    let wash = o.map(|v| look[0] * (1.0 - (-look[1] * v).exp()).powf(look[2]));
    [[POINT * s, s, far, y], [wash[0], wash[1], wash[2], y], [hue[0], hue[1], hue[2], 0.7 + 0.6 * hash3(ci, ri, 8)]]
}

// ---- under the surface (undersea.wgsl) ----

/// The eye's ray through a cell's middle (CSS px), looking up at the surface
fn eye_ray(u: &U, px: [f32; 2]) -> [f32; 3] {
    let p = [(px[0] - 0.5 * u.res[0]) / u.res[1], -(px[1] - 0.5 * u.res[1]) / u.res[1]];
    norm3([p[0] * us::UFOV, us::SP + p[1] * us::UFOV * us::CP, us::CP - p[1] * us::UFOV * us::SP])
}
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn add3(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

/// fs_light: a cell's surface light: [glyph light + point, point, surface light, on the surface], wash, colour
fn undersea(u: &U, c: usize, r: usize) -> Cell {
    let (x, wv, t, fl, h) = (u.x, u.waves, u.t, u.flash, u.res[1]);
    let (ci, ri) = (c as i32, r as i32);
    let px = [(c as f32 + 0.5) * u.cell[0], (r as f32 + 0.5) * u.cell[1]];
    let d = eye_ray(u, px);
    let low_f = smooth(us::LOW0, us::LOW1, px[1] / h);
    let [sky_c, sun_c, haze, deep, dark, ray_c] = [3, 4, 5, 6, 7, 8].map(|k| rgb(x[k]));
    let sunv = rgb(x[9]);
    let (mut g, mut s, mut lum, mut up) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut wash, mut col);
    if d[1] > 0.004 {
        up = 1.0;
        let th = us::DEPTH / d[1];
        let w = [d[0] * th, d[2] * th];
        let fog = (-th * us::FOG).exp();
        let fw = th * u.cell[1] / h * us::UFOV / d[1];
        // shimmer's water, as it is
        let ww = [
            w[0] + 0.7 * (w[1] * 0.31 + t * 0.07).sin() + 0.3 * (w[1] * 0.83 + w[0] * 0.4 + 1.3).sin(),
            w[1] + 0.7 * (w[0] * 0.27 - t * 0.05).sin() + 0.3 * (w[0] * 0.71 - w[1] * 0.3 + t * 0.04).sin(),
        ];
        let wr = [ww[0] + 0.14 * (ww[1] * 2.3 + ww[0] * 0.9 + t * 0.3).sin(), ww[1] + 0.14 * (ww[0] * 2.1 - ww[1] * 1.1 - t * 0.25).sin()];
        let (mut gr, mut vr) = ([0.0f32; 2], 0.0f32);
        for k in 0..NW {
            let fk = k as f32;
            let mut st = wv.st[k];
            let mut wi = ww;
            if k >= NSWELL {
                st *= 0.85 * (0.55 + 0.45 * ((ww[0] * wv.px[k] + ww[1] * wv.py[k]) * 0.45 + fk * 2.1 + t * 0.05).sin());
                wi = wr;
            }
            let keep = 1.0 - smooth(0.25, 0.6, fw / wv.lam[k]);
            if keep > 0.0 {
                let a = (wv.dx[k] * wi[0] + wv.dy[k] * wi[1]) * wv.kk[k] - x[k / 4][k % 4] + fk * 1.7;
                let v = st * a.cos() * keep;
                gr[0] += wv.dx[k] * v;
                gr[1] += wv.dy[k] * v;
            }
            vr += st * st * 0.5 * (1.0 - keep * keep);
        }
        // message rings: a short train of ripples
        let (mut rk, mut rc) = (0.0f32, [0.0f32; 3]);
        for j in 0..3 {
            let ring = x[11 + j];
            if ring[3] <= 0.0 {
                continue;
            }
            let e2 = [w[0] - ring[0], w[1] - ring[1]];
            let dd = (e2[0] * e2[0] + e2[1] * e2[1]).sqrt() + 1e-6;
            let e = dd - ring[2];
            let env = (-(e * e) / 0.12).exp() * ring[3];
            if env < 0.01 {
                continue;
            }
            let v = 0.34 * env * (e * 9.0).cos();
            gr[0] += v * e2[0] / dd;
            gr[1] += v * e2[1] / dd;
            if env > rk {
                rk = env;
                rc = rgb(x[14 + j]);
            }
        }
        // refract the eye's ray out through the surface
        let n = norm3([-gr[0], 1.0, -gr[1]]);
        let cin = dot3(d, n);
        let kk = 1.0 - us::ETA * us::ETA * (1.0 - cin * cin);
        let mut sky = if kk <= 0.0 {
            // turned back down: a mirror of the dark deep
            let ry = d[1] - 2.0 * cin * n[1];
            us::MIR * (0.02 + 0.17 * (ry * 2.4).exp())
        } else {
            let ct = kk.sqrt();
            let q = us::ETA * cin - ct;
            let tv = add3(d.map(|v| v * us::ETA), n, -q);
            let r0 = ((us::ETA - 1.0) / (us::ETA + 1.0)).powi(2);
            let fres = r0 + (1.0 - r0) * (1.0 - ct).powi(5);
            let to_sun = 1.0 - dot3(tv, sunv);
            let aureole = 0.95 * (-to_sun / 0.06).exp() + 0.35 * (-to_sun / 0.35).exp();
            (1.0 - fres) * (0.12 + 0.26 * tv[1].max(0.0).powf(0.8) + aureole) + fres * 0.14
        };
        sky += rk * 0.65;
        let rough = smooth(0.0, 0.02, vr) * 0.6;
        sky = sky * (1.0 - rough) + 0.14 * rough;
        sky *= 1.0 - 0.6 * low_f;
        // the sun's glint, shimmer's way, and the cell's point of glitter
        let mut hv = add3(d.map(|v| v * us::ETA), sunv, -1.0);
        if hv[1] < 0.0 {
            hv = hv.map(|v| -v);
        }
        let want = [-hv[0] / hv[1].max(1e-3), -hv[2] / hv[1].max(1e-3)];
        let dd2 = [gr[0] - want[0], gr[1] - want[1]];
        let d2 = dot2(dd2, dd2);
        let (t2, thh) = (us::UTOL2 + vr, us::UTOL2 * 6.0 + vr);
        let mut glint = 2.4 * (us::UTOL2 / t2) * (-d2 / (2.0 * t2)).exp() + 0.4 * (us::UTOL2 * 6.0 / thh) * (-d2 / (2.0 * thh)).exp();
        let fa = std::f32::consts::TAU * hash3(ci, ri, 1);
        let fr = 0.1 + 0.25 * hash3(ci, ri, 3);
        let fm = 0.06 * (-2.0 * hash3(ci, ri, 2).max(1e-4).ln()).sqrt() * if hash3(ci, ri, 5) > 0.8 { 2.6 } else { 1.0 };
        let hb = hash3(ci, ri, 4);
        let fb = 0.45 + 1.55 * hb * hb;
        let ma = fa + t * fr;
        let sd = [dd2[0] + fm * ma.cos(), dd2[1] + fm * ma.sin()];
        let (s0, ts) = (0.0015f32, 0.0015 + vr * 0.5);
        s = smooth(0.2, 0.9, (s0 / ts) * (-dot2(sd, sd) / (2.0 * ts)).exp()) * fb;
        glint *= fog * (1.0 + 1.2 * fl);
        s *= fog * (1.0 + 0.8 * fl) * (1.0 + 2.0 * rk);
        lum = sky * fog;
        // the wash: the surface's light, melting into the haze with distance
        wash = [0, 1, 2].map(|k| haze[k] * (1.0 - fog) * us::HAZE + deep[k] * fog * 0.7 + sky_c[k] * lum * 0.34 + sun_c[k] * glint * 0.12);
        g = glint;
        col = mix3(sky_c, sun_c, (glint * 0.6).clamp(0.0, 1.0));
        if rk > 0.05 {
            col = mix3(col, rc, (rk * 2.2).clamp(0.0, 1.0));
            wash = add3(wash, rc, rk * 0.06);
        }
        g *= 1.0 + 0.5 * fl;
    } else {
        // the deep: the haze at the horizon, dark quickly below it
        let hz_y = 0.5 * h + us::PITCH.tan() / us::UFOV * h;
        let down = ((px[1] - hz_y) / (h - hz_y)).clamp(0.0, 1.0);
        wash = mix3(haze.map(|v| v * 0.9), dark, down.powf(0.35));
        col = ray_c;
        // specks drifting up
        let rr = r as f32 + t * 0.5;
        let (pr, pc) = ((rr / 4.0).floor() as i32, ci / 4);
        if hash3(pc, pr, 21) < 0.04 && ci % 4 == (hash3(pc, pr, 22) * 4.0).floor() as i32 && (rr.floor() as i32) % 4 == 0 {
            s = 0.05;
        }
    }
    [[g + us::POINT * s, s, lum, up], [wash[0], wash[1], wash[2], 1.0], [col[0], col[1], col[2], 1.0]]
}

/// fs_shaft: the light shaft seen along cell (c, r)'s ray, traced from where the swells focus the sunlight
/// A waiting app's place on the surface (its spot: CSS px on the screen)
fn app_at(u: &U, l: [f32; 4]) -> [f32; 2] {
    let d = eye_ray(u, [l[0], l[1]]);
    let k = us::DEPTH / d[1].max(0.05);
    [d[0] * k, d[2] * k]
}

/// fs_shaft: the shafts, the waiting apps' beams, and the strongest beam's app
fn undersea_shaft(u: &U, c: usize, r: usize) -> [f32; 3] {
    let (x, wv) = (u.x, u.waves);
    let d = eye_ray(u, [(c as f32 + 0.5) * u.cell[0], (r as f32 + 0.5) * u.cell[1]]);
    let jit = hash3(c as i32, r as i32, 41);
    let sl = rgb(x[10]);
    let tmax = if d[1] > 0.004 { (us::DEPTH / d[1]).min(us::REACH) } else { us::REACH };
    let look = dot3(d, sl);
    let forward = 0.06 + (-(1.0 - look) / 0.3).exp();
    let dt = tmax / us::STEPS as f32;
    let (mut sum, mut beam, mut best, mut which) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let places: Vec<(usize, [f32; 2], f32)> = (0..8).filter(|&j| x[17 + j][2] > 0.0).map(|j| (j, app_at(u, x[17 + j]), x[17 + j][2])).collect();
    for k in 0..us::STEPS {
        let tt = (k as f32 + jit) * dt;
        let p = d.map(|v| v * tt);
        let under = us::DEPTH - p[1];
        if under <= 0.02 {
            continue;
        }
        let back = under / sl[1];
        let q = [p[0] + sl[0] * back, p[2] + sl[2] * back];
        let mut lap = 0.0f32;
        for w in 2..9 {
            lap -= wv.st[w] * wv.kk[w] * ((wv.dx[w] * q[0] + wv.dy[w] * q[1]) * wv.kk[w] - x[w / 4][w % 4] + w as f32 * 1.7).cos();
        }
        let gg = 1.0 + us::FOC * under * lap;
        let focus = 1.0 / gg.abs().max(0.28);
        let bunch = (focus - 1.05).max(0.0).powf(1.6);
        let fade = (-(tt + back) * us::FOG * 1.4).exp() * dt;
        sum += bunch * fade;
        for &(j, at, lit) in &places {
            let dq = [q[0] - at[0], q[1] - at[1]];
            let near = (-(dq[0] * dq[0] + dq[1] * dq[1]) / us::BEAMR).exp() * lit;
            if near > 0.02 {
                let add = near * (1.0 + bunch) * fade;
                beam += add;
                if add > best {
                    (best, which) = (add, j as f32);
                }
            }
        }
    }
    [sum * forward * 0.12, beam * (0.3 + forward) * 0.12, which]
}


/// fs_mix: the shafts smoothed into the wash, and the net of light (characters
/// only where the surface is brighter than round it)
fn undersea_mix(u: &U, cells: &mut [Cell], shafts: &mut Vec<[f32; 3]>, cols: usize, rows: usize) {
    let (hc, hr) = (cols.div_ceil(2), rows.div_ceil(2));
    shafts.resize(hc * hr, [0.0; 3]);
    in_bands(shafts, hc, |r0, band| {
        for (i, v) in band.iter_mut().enumerate() {
            *v = undersea_shaft(u, (i % hc) * 2, (r0 + i / hc) * 2);
        }
    });
    let lum: Vec<f32> = cells.iter().map(|c| c[0][2]).collect();
    let (shafts, lum) = (&*shafts, &lum);
    in_bands(cells, cols, |r0, band| {
        for (i, cell) in band.iter_mut().enumerate() {
            let (c, r) = (i % cols, r0 + i / cols);
            let (mut a, mut ab, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for dy in -2i32..=2 {
                let ry = (r as i32 + dy).clamp(0, rows as i32 - 1) as usize;
                let wy = (3 - dy.abs()) as f32 / 9.0;
                for dx in -4i32..=4 {
                    let rx = (c as i32 + dx).clamp(0, cols as i32 - 1) as usize;
                    let wx = (5 - dx.abs()) as f32 / 25.0;
                    let sh = shafts[(ry / 2).min(hr - 1) * hc + (rx / 2).min(hc - 1)];
                    a += wx * wy * sh[0];
                    ab += wx * wy * sh[1];
                    b += lum[ry * cols + rx];
                }
            }
            b /= 45.0;
            let px = [(c as f32 + 0.5) * u.cell[0], (r as f32 + 0.5) * u.cell[1]];
            let d = eye_ray(u, px);
            let side = if d[1] < 0.0 { (d[1] * 5.0).exp() * 0.35 } else { 0.35 + 0.65 * smooth(0.02, 0.3, d[1]) };
            let low = side * (1.0 - 0.8 * smooth(0.66, 0.86, px[1] / u.res[1]));
            let v = us::AREF * (a.max(0.0) / us::AREF).powf(1.0 + us::CLEAR) * us::RAYG * 1.6 * low;
            let vb = ab.max(0.0) * us::BEAM * low;
            let which = (shafts[(r / 2).min(hr - 1) * hc + (c / 2).min(hc - 1)][2] + 0.5) as usize;
            let beam = rgb(u.x[25 + which.min(7)]);
            let raw = cell[0];
            let mut g = raw[0];
            if raw[3] > 0.5 {
                g += ((raw[2] - b).max(0.0) * us::NETG / (1.0 + 1.5 * b)).min(0.9) * (1.0 + 0.5 * u.flash);
            }
            // how far off the cell is, the way shimmer's points size their bloom
            let pp = [(px[0] - 0.5 * u.res[0]) / u.res[1], -(px[1] - 0.5 * u.res[1]) / u.res[1]];
            let sd = norm3([pp[0] * FOV, -0.7071 + pp[1] * FOV * 0.7071, 0.7071 + pp[1] * FOV * 0.7071]);
            let far = smooth(9.0, 13.5, CAMH / -sd[1]);
            cell[0] = [g, raw[1], far, 1.0];
            let ray = rgb(u.x[8]);
            for k in 0..3 {
                cell[1][k] += ray[k] * v + beam[k] * vb;
            }
        }
    });
}
