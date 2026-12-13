//! The black cat's four poses (docs/ideas/blackcat-cats.js in the mock): each
//! is a set of filled shapes (ellipses, rounded ears, legs, a tapering tail)
//! in a 1000 x 1000 box with the floor at y = 950, plus where its eyes are.
//! Kitten proportions: a big round head, wide-set ears, a small body.
//!
//! `outline` turns a pose on the screen into the character cells near its
//! edge, each with how far it is from the edge and which way the edge faces:
//! all the rim light needs.

use crate::noise::smooth;

/// One filled shape, in the pose's 1000 x 1000 box
pub enum Shape {
    /// an ellipse: centre, half width, half height, turned by `rot` radians
    Ell { x: f32, y: f32, rx: f32, ry: f32, rot: f32 },
    /// a triangle with its corners rounded off by `round` (an ear)
    Tri { p: [[f32; 2]; 3], round: f32 },
    /// a stick with round ends (a leg)
    Limb { a: [f32; 2], b: [f32; 2], r: f32 },
}

/// How far (x, y) is from the line segment a-b
fn to_segment(x: f32, y: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let k = (((x - a[0]) * dx + (y - a[1]) * dy) / len2).clamp(0.0, 1.0);
    (x - a[0] - k * dx).hypot(y - a[1] - k * dy)
}

impl Shape {
    /// A box round the shape: x0, y0, x1, y1
    fn bounds(&self) -> [f32; 4] {
        match *self {
            Shape::Ell { x, y, rx, ry, .. } => {
                let r = rx.max(ry);
                [x - r, y - r, x + r, y + r]
            }
            Shape::Tri { p, round } => {
                let xs = [p[0][0], p[1][0], p[2][0]];
                let ys = [p[0][1], p[1][1], p[2][1]];
                let (lo, hi) = (|v: [f32; 3]| v[0].min(v[1]).min(v[2]), |v: [f32; 3]| v[0].max(v[1]).max(v[2]));
                [lo(xs) - round, lo(ys) - round, hi(xs) + round, hi(ys) + round]
            }
            Shape::Limb { a, b, r } => [a[0].min(b[0]) - r, a[1].min(b[1]) - r, a[0].max(b[0]) + r, a[1].max(b[1]) + r],
        }
    }

    fn contains(&self, px: f32, py: f32) -> bool {
        match *self {
            Shape::Ell { x, y, rx, ry, rot } => {
                // turn the point back by the ellipse's own turn
                let (s, c) = rot.sin_cos();
                let (dx, dy) = (px - x, py - y);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                (u / rx).powi(2) + (v / ry).powi(2) <= 1.0
            }
            Shape::Tri { p, round } => {
                // inside: on the same side of all three edges
                let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]);
                let (d0, d1, d2) = (side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0]));
                let inside = (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0);
                inside || to_segment(px, py, p[0], p[1]) <= round || to_segment(px, py, p[1], p[2]) <= round || to_segment(px, py, p[2], p[0]) <= round
            }
            Shape::Limb { a, b, r } => to_segment(px, py, a, b) <= r,
        }
    }
}

fn ell(x: f32, y: f32, rx: f32, ry: f32) -> Shape {
    Shape::Ell { x, y, rx, ry, rot: 0.0 }
}

/// An ear: a wide base centred on (x, y), leaning by `ang` radians (0 = straight up), a rounded tip
fn ear(x: f32, y: f32, ang: f32, h: f32, w: f32) -> Shape {
    let (s, c) = ang.sin_cos();
    Shape::Tri { p: [[x - w / 2.0 * c, y - w / 2.0 * s], [x + s * h, y - c * h], [x + w / 2.0 * c, y + w / 2.0 * s]], round: 15.0 }
}

fn limb(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Shape {
    Shape::Limb { a: [x0, y0], b: [x1, y1], r }
}

fn rot_ell(x: f32, y: f32, rx: f32, ry: f32, rot: f32) -> Shape {
    Shape::Ell { x, y, rx, ry, rot }
}

/// A bent leg: sticks joining the points in turn, thinning from r0 to r1
fn leg(s: &mut Vec<Shape>, p: &[[f32; 2]], r0: f32, r1: f32) {
    let last = (p.len() - 2).max(1) as f32;
    for i in 0..p.len() - 1 {
        let r = r0 + (r1 - r0) * i as f32 / last;
        s.push(limb(p[i][0], p[i][1], p[i + 1][0], p[i + 1][1], r));
    }
}

/// A point turned by `a` radians about a centre
fn turn(p: [f32; 2], c: [f32; 2], a: f32) -> [f32; 2] {
    let (s, co) = a.sin_cos();
    let (x, y) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + x * co - y * s, c[1] + x * s + y * co]
}

/// A tail: circles along a cubic curve, the radius going from r0 to r1
fn tail(s: &mut Vec<Shape>, p: [[f32; 2]; 4], r0: f32, r1: f32) {
    for i in 0..=80 {
        let t = i as f32 / 80.0;
        let u = 1.0 - t;
        let at = |k: usize| u * u * u * p[0][k] + 3.0 * u * u * t * p[1][k] + 3.0 * u * t * t * p[2][k] + t * t * t * p[3][k];
        let r = r0 + (r1 - r0) * t;
        s.push(ell(at(0), at(1), r, r));
    }
}

/// An eye: its centre, half width `a`, half height `b`, and how open it is
/// (0 closed: the lid comes down from the top)
#[derive(Clone, Copy)]
pub struct Eye {
    pub x: f32,
    pub y: f32,
    pub a: f32,
    pub b: f32,
    pub open: f32,
}

pub struct Pose {
    pub name: &'static str,
    /// side on, the second eye is hidden behind the head (open 0)
    pub eyes: [Eye; 2],
    /// its shapes, with one ear flicked back when `twitch` is set and the tail
    /// swung by `sway` (-1 to 1 of its swing)
    pub shapes: fn(bool, f32) -> Vec<Shape>,
    /// how far its tail swings either way, radians at the tip (0: it doesn't)
    pub swing: f32,
}

const fn eye(x: f32, y: f32, a: f32, b: f32, open: f32) -> Eye {
    Eye { x, y, a, b, open }
}

pub const POSES: [Pose; 4] = [
    Pose { name: "sitting", eyes: [eye(432.0, 482.0, 50.0, 46.0, 1.0), eye(568.0, 482.0, 50.0, 46.0, 1.0)], shapes: sitting, swing: 0.16 },
    Pose { name: "loaf", eyes: [eye(278.0, 728.0, 40.0, 36.0, 0.68), eye(278.0, 728.0, 40.0, 36.0, 0.0)], shapes: loaf, swing: 0.3 },
    Pose { name: "asleep", eyes: [eye(296.0, 866.0, 36.0, 32.0, 0.0), eye(296.0, 866.0, 36.0, 32.0, 0.0)], shapes: asleep, swing: 0.22 },
    Pose { name: "stretch", eyes: [eye(248.0, 758.0, 40.0, 34.0, 0.9), eye(248.0, 758.0, 40.0, 34.0, 0.0)], shapes: stretch, swing: 0.22 },
];

/// Sitting, seen from the front
fn sitting(twitch: bool, sway: f32) -> Vec<Shape> {
    let mut s = vec![
        ell(500.0, 884.0, 192.0, 66.0), // haunches
        ell(500.0, 792.0, 162.0, 132.0), // body
        ell(500.0, 655.0, 118.0, 92.0), // chest
        ell(500.0, 466.0, 162.0, 136.0), // head
        ell(500.0, 520.0, 176.0, 96.0), // cheeks
        ell(338.0, 540.0, 32.0, 30.0), // fluff at the jaw
        ell(662.0, 540.0, 32.0, 30.0),
        ell(356.0, 578.0, 22.0, 20.0),
        ell(644.0, 578.0, 22.0, 20.0),
        ear(396.0, 378.0, -0.36, 132.0, 124.0),
        if twitch { ear(604.0, 378.0, 0.72, 112.0, 124.0) } else { ear(604.0, 378.0, 0.36, 132.0, 124.0) },
        ell(448.0, 936.0, 46.0, 21.0), // front paws
        ell(552.0, 936.0, 46.0, 21.0),
    ];
    // the part that curls up the side sways from side to side
    let (root, a) = ([840.0, 940.0], sway * POSES[0].swing);
    tail(&mut s, [[652.0, 912.0], [800.0, 956.0], turn([892.0, 866.0], root, a * 0.5), turn([848.0, 726.0], root, a)], 32.0, 27.0);
    let tip = turn([846.0, 722.0], root, a);
    s.push(ell(tip[0], tip[1], 30.0, 30.0)); // a round, fluffy tip
    s
}

/// A loaf, side on, facing left, paws tucked in
fn loaf(twitch: bool, sway: f32) -> Vec<Shape> {
    let mut s = vec![
        ell(565.0, 868.0, 186.0, 82.0),
        ell(578.0, 822.0, 160.0, 100.0), // back
        ell(410.0, 852.0, 92.0, 90.0), // chest
        ell(335.0, 734.0, 120.0, 106.0), // head
        ell(262.0, 776.0, 34.0, 30.0), // cheek fluff
        ell(236.0, 758.0, 40.0, 32.0), // muzzle
        ear(298.0, 652.0, -0.34, 112.0, 98.0),
        if twitch { ear(378.0, 646.0, 0.55, 92.0, 92.0) } else { ear(378.0, 646.0, 0.18, 106.0, 92.0) },
    ];
    // the tip lifts off the floor and settles again (never down into it)
    let (root, a) = ([790.0, 955.0], -(0.5 + 0.5 * sway) * POSES[1].swing);
    tail(&mut s, [[728.0, 906.0], [800.0, 958.0], turn([862.0, 960.0], root, a * 0.6), turn([902.0, 930.0], root, a)], 27.0, 23.0);
    s
}

/// Curled up asleep, the head down on its paws in front, the tail round it
fn asleep(twitch: bool, sway: f32) -> Vec<Shape> {
    let mut s = vec![
        ell(600.0, 826.0, 170.0, 132.0), // a round ball of cat
        ell(560.0, 902.0, 210.0, 50.0),
        ell(330.0, 868.0, 112.0, 84.0), // head
        ell(262.0, 892.0, 46.0, 36.0), // muzzle
        ell(420.0, 905.0, 90.0, 40.0), // paws under the chin
        ear(290.0, 800.0, -0.62, 92.0, 86.0),
        if twitch { ear(362.0, 790.0, 0.35, 74.0, 80.0) } else { ear(362.0, 790.0, -0.05, 88.0, 80.0) },
    ];
    // in its sleep only the tip twitches, up off the floor and back
    let (root, a) = ([520.0, 984.0], (0.5 + 0.5 * sway) * POSES[2].swing);
    tail(&mut s, [[740.0, 922.0], [740.0, 978.0], turn([500.0, 986.0], root, a * 0.3), turn([420.0, 952.0], root, a)], 30.0, 22.0);
    s
}

/// A stretch, side on, facing left: a play bow (bow A in
/// docs/ideas/blackcat-stretch-mockup.html). Forelegs flat along the floor,
/// the chest dipped low, the head up, the back one long slope up to high hips,
/// the back legs bent (knee forward, hock back), the tail up.
fn stretch(twitch: bool, sway: f32) -> Vec<Shape> {
    let mut s = vec![
        rot_ell(578.0, 742.0, 226.0, 80.0, -0.6), // the back, sloping up to the hips
        ell(748.0, 640.0, 104.0, 98.0),           // haunch, the highest point
        rot_ell(420.0, 858.0, 98.0, 64.0, -0.15), // chest, low
    ];
    leg(&mut s, &[[738.0, 690.0], [688.0, 810.0], [786.0, 884.0], [776.0, 936.0]], 40.0, 20.0); // near back leg
    s.push(ell(762.0, 942.0, 40.0, 14.0));
    leg(&mut s, &[[778.0, 676.0], [740.0, 800.0], [838.0, 872.0], [832.0, 936.0]], 32.0, 18.0); // far back leg
    s.push(ell(820.0, 942.0, 36.0, 13.0));
    leg(&mut s, &[[410.0, 880.0], [262.0, 918.0], [168.0, 930.0]], 30.0, 24.0); // near foreleg, flat out
    s.push(ell(150.0, 936.0, 46.0, 15.0));
    leg(&mut s, &[[440.0, 892.0], [300.0, 930.0], [214.0, 940.0]], 25.0, 21.0); // far foreleg
    s.push(ell(196.0, 943.0, 40.0, 12.0));
    s.extend([
        rot_ell(470.0, 806.0, 100.0, 76.0, -0.35), // shoulders, so the back flows into the neck
        ell(362.0, 812.0, 84.0, 74.0),             // neck
        ell(292.0, 762.0, 102.0, 90.0),            // head, up
        ell(210.0, 790.0, 44.0, 34.0),             // muzzle
        ear(270.0, 688.0, -0.22, 108.0, 92.0),     // near ear
        // the far ear, shorter, leaning back behind it
        if twitch { ear(336.0, 696.0, 0.9, 64.0, 70.0) } else { ear(336.0, 696.0, 0.66, 74.0, 70.0) },
    ]);
    // the tail turns about its root, the further along the more (the mock's sway)
    let (root, a) = ([826.0, 612.0], sway * POSES[3].swing);
    let tip = turn([890.0, 390.0], root, a * 0.6);
    tail(&mut s, [root, turn([902.0, 560.0], root, a * 0.3), turn([938.0, 452.0], root, a * 0.6), turn([892.0, 392.0], root, a * 0.6)], 30.0, 26.0);
    s.push(ell(tip[0], tip[1], 28.0, 28.0));
    s
}

/// Where the pose's box sits on the screen: CSS px = (x, y) + pose units * s
#[derive(Clone, Copy)]
pub struct Place {
    pub s: f32,
    pub x: f32,
    pub y: f32,
}

/// The character grid, in CSS px
#[derive(Clone, Copy)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub cw: f32,
    pub ch: f32,
    pub w: f32,
    pub h: f32,
}

/// A character cell near a pose's edge
pub struct Edge {
    /// the cell (row * cols + col), and its column and row
    pub i: u32,
    pub c: f32,
    pub r: f32,
    /// how far from the edge, CSS px: below 0 inside the cat
    pub d: f32,
    /// which way the edge faces (outwards), a unit vector
    pub nx: f32,
    pub ny: f32,
    /// how far down the cat it is, 0 at its top to 1 at its feet (the rim's colour runs top to bottom)
    pub q: f32,
}

/// The outline is worked out on a picture of the cat this many CSS px a pixel
const K: f32 = 2.0;

/// Distance to the nearest pixel that is not `want`, for every pixel that is
/// (two chamfer passes, both ways over the picture)
fn chamfer(inside: &[u8], w: usize, h: usize, want: u8) -> Vec<f32> {
    const BIG: f32 = 1e6;
    let r2 = std::f32::consts::SQRT_2;
    let mut d: Vec<f32> = inside.iter().map(|&v| if v == want { BIG } else { 0.0 }).collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + 1.0);
            }
            if y > 0 {
                v = v.min(d[i - w] + 1.0);
                if x > 0 {
                    v = v.min(d[i - w - 1] + r2);
                }
                if x + 1 < w {
                    v = v.min(d[i - w + 1] + r2);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x + 1 < w {
                v = v.min(d[i + 1] + 1.0);
            }
            if y + 1 < h {
                v = v.min(d[i + w] + 1.0);
                if x + 1 < w {
                    v = v.min(d[i + w + 1] + r2);
                }
                if x > 0 {
                    v = v.min(d[i + w - 1] + r2);
                }
            }
            d[i] = v;
        }
    }
    d
}

/// The cells within five rows of a pose's edge on the screen
pub fn outline(shapes: &[Shape], at: Place, g: Grid) -> Vec<Edge> {
    let reach = 5.0 * g.ch;
    // the picture covers the cat and a margin round it, not the whole screen
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for s in shapes {
        let [x0, y0, x1, y1] = s.bounds();
        b = [b[0].min(x0), b[1].min(y0), b[2].max(x1), b[3].max(y1)];
    }
    let margin = reach + 6.0 * K;
    // on a fixed grid of K px across the screen, so a moving tail doesn't shift
    // where the rest of the cat is sampled
    let x0 = ((at.x + b[0] * at.s - margin).max(0.0) / K).floor() * K;
    let y0 = ((at.y + b[1] * at.s - margin).max(0.0) / K).floor() * K;
    let x1 = (at.x + b[2] * at.s + margin).min(g.w);
    let y1 = (at.y + b[3] * at.s + margin).min(g.h);
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    let (mw, mh) = (((x1 - x0) / K).ceil() as usize, ((y1 - y0) / K).ceil() as usize);
    // the cat as a picture: 1 inside, 0 outside, tested at each pixel's middle
    let mut inside = vec![0u8; mw * mh];
    for s in shapes {
        let [sx0, sy0, sx1, sy1] = s.bounds();
        let px = |u: f32| (((at.x + u * at.s - x0) / K).floor().max(0.0) as usize).min(mw);
        let (i0, i1) = (px(sx0), (px(sx1) + 1).min(mw));
        let py = |u: f32| (((at.y + u * at.s - y0) / K).floor().max(0.0) as usize).min(mh);
        let (j0, j1) = (py(sy0), (py(sy1) + 1).min(mh));
        for j in j0..j1 {
            let uy = (y0 + (j as f32 + 0.5) * K - at.y) / at.s;
            for i in i0..i1 {
                let ux = (x0 + (i as f32 + 0.5) * K - at.x) / at.s;
                if s.contains(ux, uy) {
                    inside[j * mw + i] = 1;
                }
            }
        }
    }
    let d_in = chamfer(&inside, mw, mh, 1);
    let d_out = chamfer(&inside, mw, mh, 0);
    // the signed distance at a point of the picture, CSS px (below 0 inside)
    let sd = |x: f32, y: f32| {
        let (i, j) = ((x.floor().max(0.0) as usize).min(mw - 1), (y.floor().max(0.0) as usize).min(mh - 1));
        let k = j * mw + i;
        (d_out[k] - d_in[k]) * K
    };
    let mut cells = Vec::new();
    let (mut top, mut bottom) = (f32::MAX, f32::MIN);
    let (c0, c1) = ((x0 / g.cw).floor() as usize, ((x1 / g.cw).ceil() as usize).min(g.cols));
    let (r0, r1) = ((y0 / g.ch).floor() as usize, ((y1 / g.ch).ceil() as usize).min(g.rows));
    for r in r0..r1 {
        for c in c0..c1 {
            let (cx, cy) = ((c as f32 + 0.5) * g.cw, (r as f32 + 0.5) * g.ch);
            let (x, y) = ((cx - x0) / K, (cy - y0) / K);
            let d = sd(x, y);
            if d.abs() > reach {
                continue;
            }
            let (nx, ny) = (sd(x + 2.0, y) - sd(x - 2.0, y), sd(x, y + 2.0) - sd(x, y - 2.0));
            let l = nx.hypot(ny);
            let (nx, ny) = if l > 0.0 { (nx / l, ny / l) } else { (0.0, 0.0) };
            if d < 0.0 {
                top = top.min(cy);
                bottom = bottom.max(cy);
            }
            cells.push(Edge { i: (r * g.cols + c) as u32, c: c as f32, r: r as f32, d, nx, ny, q: cy });
        }
    }
    for e in &mut cells {
        e.q = if bottom > top { smooth(top, bottom, e.q) } else { 0.0 };
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pose_has_an_outline_with_a_lit_side() {
        let g = Grid { cols: 200, rows: 82, cw: 8.0, ch: 11.0, w: 1600.0, h: 900.0 };
        let at = Place { s: 0.594, x: 800.0 - 297.0, y: 810.0 - 564.3 };
        for pose in &POSES {
            for twitch in [false, true] {
                let cells = outline(&(pose.shapes)(twitch, 0.0), at, g);
                // cells on both sides of the edge, and edges facing the moon (up and right)
                assert!(cells.iter().filter(|e| e.d < 0.0).count() > 100, "{}", pose.name);
                assert!(cells.iter().filter(|e| e.d > 0.0).count() > 100, "{}", pose.name);
                assert!(cells.iter().any(|e| e.nx > 0.5 && e.ny < -0.5), "{}", pose.name);
            }
        }
    }

    #[test]
    fn a_flicked_ear_changes_the_outline() {
        let g = Grid { cols: 200, rows: 82, cw: 8.0, ch: 11.0, w: 1600.0, h: 900.0 };
        let at = Place { s: 0.594, x: 503.0, y: 245.7 };
        let still = outline(&sitting(false, 0.0), at, g);
        let flicked = outline(&sitting(true, 0.0), at, g);
        let inside = |v: &[Edge]| v.iter().filter(|e| e.d < 0.0).map(|e| e.i).collect::<Vec<_>>();
        assert_ne!(inside(&still), inside(&flicked));
    }

    #[test]
    fn only_the_tail_moves_when_it_swishes() {
        let g = Grid { cols: 200, rows: 82, cw: 8.0, ch: 11.0, w: 1600.0, h: 900.0 };
        let at = Place { s: 0.594, x: 503.0, y: 245.7 };
        let inside = |v: &[Edge]| v.iter().filter(|e| e.d < 0.0).map(|e| e.i).collect::<std::collections::BTreeSet<_>>();
        for pose in &POSES {
            let (a, b) = (inside(&outline(&(pose.shapes)(false, -1.0), at, g)), inside(&outline(&(pose.shapes)(false, 1.0), at, g)));
            assert_ne!(a, b, "{}", pose.name);
            // every cell that changed is where that pose's tail is
            let near_tail = |x: f32, y: f32| match pose.name {
                "sitting" => x > 640.0 && y > 650.0,
                "loaf" => x > 760.0 && y > 860.0,
                "asleep" => x < 620.0 && y > 880.0,
                _ => x > 760.0 && y < 680.0,
            };
            for &i in a.symmetric_difference(&b) {
                let (c, r) = (i as usize % g.cols, i as usize / g.cols);
                let (x, y) = (((c as f32 + 0.5) * g.cw - at.x) / at.s, ((r as f32 + 0.5) * g.ch - at.y) / at.s);
                assert!(near_tail(x, y), "{} changed at ({x}, {y})", pose.name);
            }
        }
    }
}
