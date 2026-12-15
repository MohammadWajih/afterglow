//! Dashboard (docs/ideas/dashboard-mockup.html, the hybrid layout the owner
//! approved): this computer's own numbers as a Grafana / Dynatrace control
//! panel drawn in characters, in the techy wallpapers' phosphor. A header and
//! summary strip; a row of four bead gauges (cpu, ram, gpu, vram), four number
//! tiles and a honeycomb of cores; stacked cpu and memory charts; network and
//! disk mirrored about their middle line; an alert panel; folded rows.
//!
//! Like the circuit board, the structure is dim and light comes from activity:
//! panels are chips (part numbers, pin 1), every chart line is written
//! white-hot at now and cools, cores flare when they get busy.
//!
//! The gauges' beads sit at their true places on a circle, off the grid (a
//! curve on the grid steps); everything else is on the grid. All of it is
//! drawn as sprites (sprites.rs), so the graphics card and the CPU agree.
//!
//! The numbers come from `dashboard/live.rs` (this computer, read once a
//! second while a dashboard draws), or with `?data=demo` from the mock's
//! made-up machine (tests and reference stills).
//!
//! Reactions: a message is a dotted line in its colour on every chart at its
//! moment, tints the cpu gauge, and lights the alert panel's frame; each
//! waiting app is a row in the alert panel with a blinking light, and resting
//! the cursor on the row for 0.8 s marks it seen; a flash brightens everything.

mod data;
mod grid;
mod live;

use super::sprites::{Corner, Kept, Layer, Sprite, Sprites};
use super::techy::{crt, phosphor};
use super::{Device, Look, Opts, Out, Painter, Target};
use crate::apps::{Apps, Fresh};
use crate::cpu::Frame;
use crate::gpu::{Dims, FONT_REGULAR, Gpu};
use data::{DEMO_K0, Field, History, Sample, STEP, rate, step_for};
use grid::{Grid, Hit, Rgb};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

const AMBER: Rgb = [1.0, 0.68, 0.2];
const RED: Rgb = [1.0, 0.38, 0.3];
/// lines at the cpu chart's top (the mock's LINE: where the value sits in the cell)
const LINE: [char; 4] = ['_', '.', '-', '\''];
/// the structure (frames, titles, grid, axes) a little dimmer: the board whispers
const QS: f64 = 0.7;
/// how long a message's dotted line stays bright on the charts (the mock's afterglow)
const MESSAGE_LIGHT: f64 = 12.0;
/// characters on the grid, then the beads
const GLYPHS: &str = "!\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~°·•";

/// Tall seven-segment digits made only of `_` and `|` (the mock's LCD5)
fn lcd(c: char) -> Option<[&'static str; 5]> {
    Some(match c {
        '0' => [" ___  ", "|   | ", "|   | ", "|   | ", "|___| "],
        '1' => ["      ", "    | ", "    | ", "    | ", "    | "],
        '2' => [" ___  ", "    | ", " ___| ", "|     ", "|___  "],
        '3' => [" ___  ", "    | ", " ___| ", "    | ", " ___| "],
        '4' => ["      ", "|   | ", "|___| ", "    | ", "    | "],
        '5' => [" ___  ", "|     ", "|___  ", "    | ", " ___| "],
        '6' => [" ___  ", "|     ", "|___  ", "|   | ", "|___| "],
        '7' => [" ___  ", "    | ", "    | ", "    | ", "    | "],
        '8' => [" ___  ", "|   | ", "|___| ", "|   | ", "|___| "],
        '9' => [" ___  ", "|   | ", "|___| ", "    | ", " ___| "],
        '.' => ["  ", "  ", "  ", "  ", "o "],
        // no reading: a bar
        '-' => ["     ", "     ", " ___ ", "     ", "     "],
        _ => return None,
    })
}
const DH: i32 = 5;

fn digits_w(s: &str) -> i32 {
    s.chars().map(|c| lcd(c).map_or(2, |g| g[0].len() as i32)).sum()
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn tint(a: Rgb, b: Rgb, w: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w, a[2] + (b[2] - a[2]) * w]
}
fn zone(v: f64, warn: f64, crit: f64, ink: Rgb) -> Rgb {
    if v >= crit {
        RED
    } else if v >= warn {
        AMBER
    } else {
        ink
    }
}
fn ago(s: f64) -> String {
    if s < 60.0 {
        format!("{}s", s.max(0.0).floor())
    } else if s < 3600.0 {
        format!("{}m", (s / 60.0).floor())
    } else {
        format!("{}h", (s / 3600.0).floor())
    }
}

/// A panel's inside, in cells
#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// A message on the charts: its colour, how long ago (s), and its afterglow
struct Msg {
    source: String,
    colour: Rgb,
    at: f64,
    tau: f64,
}

/// Where the numbers come from
enum Source {
    Demo(History),
    Live(Arc<live::Shared>),
}

/// What one frame is drawn with
struct F<'a> {
    g: Grid,
    h: &'a History,
    /// now on the history's clock, seconds
    t: f64,
    /// now on the apps' clock (messages, waiting apps)
    now: f64,
    demo: bool,
    /// the local clock's distance from UTC, seconds (live)
    utc: f64,
    ink: Rgb,
    dim: Rgb,
    hot: Rgb,
    cw: f64,
    ch: f64,
    chip: u32,
    /// messages, newest last (the last hour)
    msgs: &'a [Msg],
    /// a message's tint for the cpu reading, and how strong
    msg_tint: Option<(Rgb, f64)>,
}

impl F<'_> {
    fn at(&self, t: f64, f: Field) -> Option<f64> {
        self.h.at(t, f)
    }
    fn held(&self, f: Field) -> Option<f64> {
        self.h.held(self.t, f)
    }
    /// hh:mm at `secs` seconds before now on the history's clock
    fn clock(&self, secs: f64) -> String {
        let s = if self.demo { 14.0 * 3600.0 + 20.0 * 60.0 + (self.t - secs - DEMO_K0 as f64).floor() } else { (self.t - secs + self.utc).floor() };
        let s = s.rem_euclid(86400.0) as i64;
        format!("{:02}:{:02}", s / 3600, s / 60 % 60)
    }
    fn msg_tint(&self, base: Rgb) -> Rgb {
        match self.msg_tint {
            Some((c, w)) if w > 0.01 => tint(base, c, 0.75 * w),
            _ => base,
        }
    }
    fn put(&mut self, x: i32, y: i32, c: char, col: Rgb, lv: f64) {
        self.g.put(x, y, c, col, lv);
    }
    fn text(&mut self, x: i32, y: i32, s: &str, col: Rgb, lv: f64) {
        self.g.text(x, y, s, col, lv);
    }
    fn rtext(&mut self, x: i32, y: i32, s: &str, col: Rgb, lv: f64) {
        self.g.rtext(x, y, s, col, lv);
    }

    // ---- building blocks ----

    /// A panel: a faint frame, a chip's part number and the title on its top edge; returns the inside
    fn boxed(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str, right: &str) -> Rect {
        let (dim, ink) = (self.dim, self.ink);
        let l = 0.15 * QS;
        for i in 1..w - 1 {
            self.put(x + i, y, '-', dim, l);
            self.put(x + i, y + h - 1, '-', dim, l);
        }
        for j in 1..h - 1 {
            self.put(x, y + j, '|', dim, l);
            self.put(x + w - 1, y + j, '|', dim, l);
        }
        for (a, b) in [(x, y), (x + w - 1, y), (x, y + h - 1), (x + w - 1, y + h - 1)] {
            self.put(a, b, '+', dim, 0.32 * QS);
        }
        if !title.is_empty() {
            self.chip += 1;
            let pn = format!("U{}", self.chip);
            self.g.label(x + 2, y, &format!(" {pn} {title} "), ink, 0.62);
            self.text(x + 3, y, &pn, dim, 0.42);
            self.put(x + 1, y + 1, 'o', dim, 0.22);
        }
        if !right.is_empty() {
            self.g.label(x + w - 3 - right.chars().count() as i32 - 2, y, &format!(" {right} "), dim, 0.85);
        }
        Rect { x: x + 2, y: y + 1, w: w - 4, h: h - 2 }
    }

    /// An area chart, newest column on the right; f(sample) / max is 0..1
    #[allow(clippy::too_many_arguments)]
    fn chart(&mut self, x: i32, y: i32, w: i32, h: i32, f: Field, col: Rgb, lv: f64, mirror: bool, max: f64, ann: bool) {
        let step = step_for(w as usize);
        let mut prev: Option<i32> = None;
        for c in 0..w {
            let Some(v) = self.h.column(self.t, (w - 1 - c) as usize, f, step) else {
                prev = None;
                continue;
            };
            let v = (v / max).clamp(0.0, 1.0);
            let hh = v * h as f64;
            let full = hh.floor() as i32;
            let frac = hh - full as f64;
            let xx = x + c;
            // the fill fades with depth into scattered specks
            for r in 0..full {
                let depth = full - r;
                let yy = if mirror { y + r } else { y + h - 1 - r };
                let l = match depth {
                    1 => 0.34,
                    2 => 0.2,
                    _ => 0.13,
                };
                if depth > 2 && data::hash(xx as i64, yy as i64, 3) > 0.7 * (-((depth - 2) as f64) / 5.0).exp() {
                    continue;
                }
                self.put(xx, yy, if depth == 1 { ':' } else { '.' }, col, l * lv);
            }
            // the line, written white-hot at now and cooling; a riser where it jumps
            let yl = if mirror { y + full } else { y + h - 1 - full };
            let heat = (-((w - 1 - c) as f64) / 2.2).exp();
            if full < h {
                let ch = if mirror { if frac < 0.5 { '\'' } else { '-' } } else { LINE[((frac * 4.0).floor() as usize).min(3)] };
                self.put(xx, yl, ch, tint(col, self.hot, 0.55 * heat), lv * (1.0 + 0.35 * heat));
            }
            if let Some(p) = prev {
                if (p - yl).abs() > 1 {
                    for yy in p.min(yl) + 1..p.max(yl) {
                        self.put(xx, yy, '|', col, 0.55 * lv);
                    }
                }
            }
            prev = Some(yl);
        }
        if ann {
            self.annotations(x, y, w, h, step);
        }
    }

    /// Grafana's annotations: a message is a dotted line at its moment, in its
    /// colour, bright when it lands, cooling to a faint mark that scrolls away
    fn annotations(&mut self, x: i32, y: i32, w: i32, h: i32, step: i64) {
        for m in self.msgs {
            let age = self.now - m.at;
            if age < 0.0 {
                continue;
            }
            let c = (age / step as f64).floor() as i32;
            if c >= w {
                continue;
            }
            let xx = x + w - 1 - c;
            let fresh = (-age / (m.tau.max(MESSAGE_LIGHT) / 3.0)).exp();
            let l = 0.28 + 0.9 * fresh;
            for yy in y..y + h {
                if fresh > 0.3 || yy % 2 == 0 {
                    let under = self.g.get(xx, yy);
                    if under != '\0' && under != '.' && under != ':' {
                        continue; // the line stays on top
                    }
                    self.g.put(xx, yy, ':', m.colour, l);
                }
            }
        }
    }

    fn axis(&mut self, x: i32, y: i32, w: i32) {
        let dim = self.dim;
        for i in (0..w).step_by(2) {
            self.put(x + i, y, '.', dim, 0.18 * QS);
        }
    }
    fn gridlines(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let dim = self.dim;
        for f in [0.25, 0.5, 0.75] {
            let yy = y + h - 1 - (f * (h - 1) as f64).round() as i32;
            for i in (0..w).step_by(3) {
                self.put(x + i, yy, '.', dim, 0.13 * QS);
            }
        }
    }
    /// Time along the bottom, as clock times
    fn time_axis(&mut self, x: i32, y: i32, w: i32) {
        let span = (step_for(w as usize) * w as i64) as f64;
        let (dim, ql) = (self.dim, 0.45 * QS);
        for f in [0.0, 0.5] {
            let s = self.clock(span * (1.0 - f));
            self.text(x + (f * (w - 5) as f64).round() as i32, y, &s, dim, ql);
        }
        self.rtext(x + w, y, "now", dim, ql);
    }

    /// Stacked areas, bottom series first: (field, fill, colour, fill level, line level, density)
    #[allow(clippy::type_complexity)]
    fn stacked(&mut self, x: i32, y: i32, w: i32, h: i32, series: &[(Field, char, Rgb, f64, f64, f64)], max: f64) {
        let step = step_for(w as usize);
        self.gridlines(x, y, w, h);
        let mut tops = Vec::new();
        for c in 0..w {
            let mut base: f64 = 0.0;
            let xx = x + c;
            for (k, s) in series.iter().enumerate() {
                let Some(v) = self.h.column(self.t, (w - 1 - c) as usize, s.0, step) else { continue };
                let v = (v / max).max(0.0);
                let lo = base.clamp(0.0, 1.0) * h as f64;
                let hi = (base + v).clamp(0.0, 1.0) * h as f64;
                base += v;
                for r in lo.floor() as i32..hi.floor() as i32 {
                    if data::hash(xx as i64, r as i64, k as i64 + 5) < s.5 {
                        self.put(xx, y + h - 1 - r, s.1, s.2, s.3);
                    }
                }
                if hi - lo > 0.08 && (hi.floor() as i32) < h {
                    tops.push((xx, y + h - 1 - hi.floor() as i32, LINE[(((hi - hi.floor()) * 4.0).floor() as usize).min(3)], s.2, s.4));
                }
            }
        }
        for (xx, yy, c, col, lv) in tops {
            let heat = (-((x + w - 1 - xx) as f64) / 2.2).exp();
            self.put(xx, yy, c, tint(col, self.hot, 0.55 * heat), lv * (1.0 + 0.35 * heat));
        }
        self.annotations(x, y, w, h, step);
    }

    fn legend(&mut self, x: i32, y: i32, items: &[(char, &str, String, Rgb)]) {
        let mut xx = x;
        let dim = self.dim;
        for (sw, name, val, col) in items {
            self.put(xx, y, *sw, *col, 1.0);
            self.text(xx + 2, y, name, dim, 0.85);
            if !val.is_empty() {
                self.text(xx + 3 + name.len() as i32, y, val, *col, 0.95);
            }
            xx += 5 + name.len() as i32 + if val.is_empty() { 0 } else { val.len() as i32 + 1 };
        }
    }

    /// A number in the tall digits; a new one fades in over 0.7 s. Returns its width.
    fn digits(&mut self, x: i32, y: i32, f: Field, fmt: &dyn Fn(Option<f64>) -> String, col: Rgb, lv: f64) -> i32 {
        let tt = (self.t / STEP).floor() * STEP;
        let now = fmt(self.at(tt, f));
        let old = fmt(self.at(tt - STEP, f));
        let l = if old == now { lv } else { lv * (0.35 + 0.65 * smooth(0.0, 0.7, self.t - tt)) };
        let mut xx = x;
        for c in now.chars() {
            let Some(g) = lcd(c) else {
                xx += 2;
                continue;
            };
            for (r, row) in g.iter().enumerate() {
                for (i, ch) in row.chars().enumerate() {
                    if ch != ' ' {
                        self.put(xx + i as i32, y + r as i32, ch, col, l);
                    }
                }
            }
            xx += g[0].len() as i32;
        }
        xx - x
    }

    /// How warm a place on a gauge still is, from where the value was in the last 5 s
    fn warmth(&self, f: Field, frac: f64) -> f64 {
        let mut w: f64 = 0.0;
        let mut s = 0.25;
        while s <= 5.0 {
            if self.at(self.t - s, f).is_some_and(|v| v.clamp(0.0, 1.0) >= frac) {
                w = w.max((-s / 1.6).exp());
            }
            s += 0.25;
        }
        w
    }

    /// A gauge of beads: evenly spaced dots on a true circle (240 degrees), lit
    /// up to the value with a hot head; only the 75-100 part amber and red; a
    /// falling reading leaves a cooling glow. The number big in the middle.
    #[allow(clippy::too_many_arguments)]
    fn gauge(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str, f: Field, unit: &str, sub: &str, msg: Option<Rgb>) {
        let p = self.boxed(x, y, w, h, title, "");
        let value = self.at(self.t, f).map(|v| v.clamp(0.0, 1.0));
        let v = value.unwrap_or(-1.0);
        let (cw, ch, ink, dim, hot) = (self.cw, self.ch, self.ink, self.dim, self.hot);
        let r = ((p.w as f64 * cw) / 2.0 - cw * 1.5).min((p.h as f64 * ch - ch * 1.2) / 1.5);
        let (gx, gy) = ((p.x as f64 + p.w as f64 / 2.0) * cw, p.y as f64 * ch + r + ch * 0.35);
        let n = ((r * (240.0f64).to_radians()) / (cw * 1.55)).round().max(16.0) as usize;
        let zcol = |frac: f64| if frac >= 0.9 { RED } else if frac >= 0.75 { AMBER } else { ink };
        for i in 0..n {
            let frac = i as f64 / (n - 1) as f64;
            let a = (210.0 - frac * 240.0).to_radians();
            let zc = zcol(frac);
            let (col, lv, lit) = if frac <= v {
                let head = (-(v - frac) / 0.04).exp();
                let base = match msg {
                    Some(m) if zc == ink => m,
                    _ => zc,
                };
                (tint(base, hot, 0.55 * head), 0.95 * (1.0 + 0.45 * head), true)
            } else {
                let wv = self.warmth(f, frac);
                if wv > 0.05 {
                    (zc, (0.95 * 0.6 * wv).max(0.3), false)
                } else {
                    (if zc == ink { dim } else { zc }, 0.3, false)
                }
            };
            self.g.free(gx + a.cos() * r, gy - a.sin() * r, if lit { '•' } else { '·' }, col, lv);
        }
        // the number, its unit, and what it means
        let fmt = |v: Option<f64>| v.map_or("--".to_string(), |v| (v.clamp(0.0, 1.0) * 100.0).round().to_string());
        let vc = msg.unwrap_or_else(|| if value.is_some() { zone(v, 0.75, 0.9, ink) } else { dim });
        let (cx, cy) = (gx / cw, gy / ch);
        let s = fmt(self.held(f));
        let dw = digits_w(&s);
        let dx = (cx - (dw + 1 + unit.len() as i32) as f64 / 2.0).round() as i32;
        let dy = (cy - DH as f64 / 2.0 - 0.1).round() as i32;
        self.digits(dx, dy, f, &fmt, vc, 0.92);
        self.text(dx + dw + 1, dy + DH - 1, unit, vc, 0.75);
        if !sub.is_empty() {
            self.text((cx - sub.len() as f64 / 2.0).round() as i32, dy + DH + 1, sub, dim, 0.6);
        }
        // the scale's ends
        let cell = |a: f64| (((gx + a.to_radians().cos() * r) / cw).floor() as i32, ((gy - a.to_radians().sin() * r) / ch).floor() as i32);
        let ((x0, y0), (x1, y1)) = (cell(210.0), cell(-30.0));
        self.text(x0 - 1, y0 + 1, "0", dim, 0.35);
        self.rtext(x1 + 2, y1 + 1, "100", dim, 0.35);
    }

    /// Dynatrace's single value: the number big, its unit small, a sparkline in its own range
    #[allow(clippy::too_many_arguments)]
    fn tile(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str, f: Field, rate_unit: bool, unit: &str, col: Rgb, spark: Field) {
        let p = self.boxed(x, y, w, h, title, "");
        let dy = p.y + ((p.h - DH) / 2).max(0);
        let held = self.held(f);
        // a rate is in MB/s from 1 MB/s, else KB/s
        let (fmt, unit): (Box<dyn Fn(Option<f64>) -> String>, &str) = if rate_unit {
            if held.unwrap_or(0.0) >= 1.0 {
                (Box::new(|v: Option<f64>| v.map_or("--".into(), |x| if x >= 10.0 { format!("{x:.0}") } else { format!("{x:.1}") })), "MB/s")
            } else {
                (Box::new(|v: Option<f64>| v.map_or("--".into(), |x| (x * 1000.0).round().to_string())), "KB/s")
            }
        } else {
            (Box::new(|v: Option<f64>| v.map_or("--".into(), |x| format!("{x:.0}"))), unit)
        };
        let col = if held.is_some() { col } else { self.dim };
        let dw = self.digits(p.x, dy, f, &*fmt, col, 0.92);
        self.text(p.x + dw, dy + DH - 1, unit, col, 0.7);
        if held.is_none() {
            let dim = self.dim;
            self.text(p.x + dw + unit.len() as i32 + 3, dy + DH / 2, "no data", dim, 0.45);
            return;
        }
        let sx = p.x + dw + unit.len() as i32 + 3;
        let sw = p.x + p.w - sx;
        if sw >= 6 {
            // its own range over the last ten minutes, so the shape shows (rates keep 0 at the bottom)
            let st = step_for(sw as usize);
            let vals: Vec<f64> = (0..sw as usize).filter_map(|c| self.h.column(self.t, c, spark, st)).collect();
            if vals.is_empty() {
                return;
            }
            let (mut lo, mut hi) = (vals.iter().cloned().fold(f64::MAX, f64::min), vals.iter().cloned().fold(f64::MIN, f64::max));
            let pad = ((hi - lo) * 0.15).max(if rate_unit { 0.05 } else { 2.0 });
            lo = if rate_unit { 0.0 } else { lo - pad };
            hi += pad;
            let shifted = move |s: &Sample| spark(s).map(|v| v - lo);
            let ink = self.ink;
            self.chart(sx, p.y, sw, p.h, &shifted, ink, 0.8, false, hi - lo, false);
        }
    }

    /// Dynatrace's honeycomb: a cell per core, filled by its load; a core flares as it gets busy
    fn honey(&mut self, p: Rect, n: usize) {
        if n == 0 {
            let dim = self.dim;
            self.text(p.x, p.y, "no data", dim, 0.45);
            return;
        }
        let per_row = if n > 16 { 8 } else if p.h >= 8 { 4 } else { 8 };
        let rows_n = n.div_ceil(per_row) as i32;
        let cwid = 5;
        let (total_w, total_h) = (per_row as i32 * cwid + 2, rows_n * 2);
        let ox = p.x + ((p.w - total_w) / 2).max(0);
        let oy = p.y + ((p.h - total_h) / 2).max(0);
        let (ink, hot) = (self.ink, self.hot);
        for i in 0..n {
            let (r, c) = ((i / per_row) as i32, (i % per_row) as i32);
            if oy + r * 2 + 1 >= p.y + p.h + 1 {
                break;
            }
            let (xx, yy) = (ox + c * cwid + (r % 2) * 2, oy + r * 2);
            let core = move |s: &Sample| s.cores.get(i).copied();
            let v = self.at(self.t, &core).unwrap_or(0.0);
            let glyph = ".:-=+*".chars().nth(((v * 6.0).floor() as usize).min(5)).unwrap();
            let mut col = zone(v, 0.85, 0.98, ink);
            let mut fl: f64 = 0.0;
            let mut s = 0.0;
            while s <= 3.0 {
                if let (Some(a), Some(b)) = (self.at(self.t - s, &core), self.at(self.t - s - 1.5, &core)) {
                    if a > b {
                        fl = fl.max((a - b) * 3.0 * (-s / 1.2).exp());
                    }
                }
                s += 0.5;
            }
            let fl = fl.clamp(0.0, 1.0);
            let lv = (0.2 + 0.55 * v) * (1.0 + 0.5 * fl);
            let e = (0.1 + 0.2 * v) * (1.0 + 0.8 * fl);
            if col == ink {
                col = tint(ink, hot, 0.5 * fl);
            }
            self.put(xx, yy, '/', col, e);
            self.put(xx + 1, yy, glyph, col, lv);
            self.put(xx + 2, yy, glyph, col, lv);
            self.put(xx + 3, yy, '\\', col, e);
            self.put(xx, yy + 1, '\\', col, e);
            self.put(xx + 1, yy + 1, glyph, col, lv);
            self.put(xx + 2, yy + 1, glyph, col, lv);
            self.put(xx + 3, yy + 1, '/', col, e);
        }
    }

    /// Two rates about a middle line: one up, the other mirrored down
    fn mirror(&mut self, p: Rect, fa: Field, fb: Field, la: (&str, String), lb: (&str, String)) {
        let half = (p.h - 2) / 2;
        let w = p.w - 6;
        let st = step_for(w as usize);
        let mut max: f64 = 2e5;
        for c in 0..w.max(0) as usize {
            for f in [fa, fb] {
                if let Some(v) = self.h.column(self.t, c, f, st) {
                    max = max.max(v);
                }
            }
        }
        let (dim, ink) = (self.dim, self.ink);
        self.rtext(p.x + 5, p.y, &rate(max).replace("/s", ""), dim, 0.4);
        self.rtext(p.x + 5, p.y + half, "0", dim, 0.4);
        self.chart(p.x + 6, p.y, w, half, fa, ink, 1.0, false, max, true);
        self.axis(p.x + 6, p.y + half, w);
        self.chart(p.x + 6, p.y + half + 1, w, p.h - 3 - half, fb, dim, 1.3, true, max, true);
        self.legend(p.x + 6, p.y + p.h - 1, &[('-', la.0, la.1, ink), ('-', lb.0, lb.1, dim)]);
    }
}

/// Waiting apps' rows: drawn by the painter, which remembers names and rests
struct Rows<'a> {
    apps: &'a Apps,
    names: &'a HashMap<usize, String>,
    rested: &'a HashMap<String, f64>,
}

/// A waiting source as the panel names it: an agent's job ("job:<id>") by
/// the start of its id, since a whole session id fills the row
fn panel_name(source: &str) -> String {
    match source.strip_prefix("job:") {
        Some(id) => format!("job {}", id.chars().take(8).collect::<String>()),
        None => source.to_string(),
    }
}

/// The alert panel: waiting apps (Grafana's alert list, Dynatrace's problems), recent messages, the busiest programs
fn problems(f: &mut F, p: Rect, rows: &Rows) {
    let (ink, dim, hot) = (f.ink, f.dim, f.hot);
    let mut y = p.y;
    let mut n = 0;
    // waiting apps and the ones just seen (fading where they were), by their places
    let mut list: Vec<(usize, String, Rgb, f64, f64, bool)> = rows.apps.waiting.iter().map(|w| (w.i, w.source.clone(), [w.colour[0] as f64, w.colour[1] as f64, w.colour[2] as f64], rows.apps.lit(w, f.now) as f64, f.now - w.born, true)).collect();
    for l in &rows.apps.leaving {
        if let Some(name) = rows.names.get(&l.i) {
            list.push((l.i, name.clone(), [l.colour[0] as f64, l.colour[1] as f64, l.colour[2] as f64], rows.apps.left(l, f.now).max(0.0) as f64, 0.0, false));
        }
    }
    list.sort_by_key(|r| r.0);
    for (_, source, colour, life, since, waiting) in list {
        if y >= p.y + p.h - 3 {
            break;
        }
        let drain = 1.0 - 0.6 * (rows.rested.get(&source).copied().unwrap_or(0.0) / 0.8).min(1.0);
        let l = life * drain;
        let name = panel_name(&source);
        let len = name.chars().count() as i32;
        f.g.bg(p.x, y, len + 4, colour, 0.2 * l);
        // its light blinks like a chip's LED
        let on = waiting && (since * 3.8).sin() > -0.2;
        f.put(p.x + 1, y, if on { '*' } else { 'o' }, if on { tint(colour, hot, 0.3) } else { colour }, if on { 1.1 * l } else { 0.35 * life });
        f.text(p.x + 3, y, &name, colour, 0.95 * l);
        f.text(p.x + len + 6, y, "waiting", dim, 0.8 * life);
        if waiting {
            f.rtext(p.x + p.w, y, &ago(since), dim, 0.75 * life);
            f.g.hits.push(Hit { source, x0: p.x, y0: y, x1: p.x + len + 4, y1: y });
        }
        y += 1;
        n += 1;
    }
    if n == 0 {
        f.text(p.x, y, "nothing waiting", dim, 0.45);
        y += 1;
    }
    y += 1;
    f.text(p.x, y, "messages", dim, 0.55);
    y += 1;
    let mut shown = 0;
    for m in f.msgs.iter().rev() {
        let age = f.now - m.at;
        if !(0.0..=3600.0).contains(&age) || shown >= 3 || y >= p.y + p.h {
            continue;
        }
        shown += 1;
        let l = 0.35 + 0.65 * (-age / (MESSAGE_LIGHT / 3.0)).exp();
        let when = f.clock(age);
        f.text(p.x, y, &when, dim, 0.5 + 0.3 * l);
        let (src, col) = (panel_name(&m.source), m.colour);
        f.text(p.x + 7, y, &src, col, l);
        y += 1;
    }
    // the busiest programs, a small table
    let mut y = (y + 1).max(p.y + p.h - 8);
    if y + 2 >= p.y + p.h || f.h.busiest.is_empty() {
        return;
    }
    f.g.bg(p.x, y, p.w, ink, 0.08);
    f.text(p.x, y, "app", dim, 0.7);
    f.rtext(p.x + p.w - 9, y, "cpu", dim, 0.7);
    f.rtext(p.x + p.w, y, "mem", dim, 0.7);
    y += 1;
    let busiest = f.h.busiest.clone();
    for b in busiest {
        if y >= p.y + p.h {
            break;
        }
        let name: String = b.name.chars().take((p.w - 18).max(4) as usize).collect();
        f.text(p.x, y, &name, ink, 0.75);
        f.rtext(p.x + p.w - 9, y, &format!("{:.1}%", b.cpu * 100.0), if b.cpu > 0.3 { AMBER } else { ink }, 0.85);
        f.rtext(p.x + p.w, y, &format!("{:.1}G", b.mem), dim, 0.75);
        y += 1;
    }
}

/// The whole dashboard (the mock's layoutHybrid)
fn layout(f: &mut F, rows: &Rows) {
    let (cols, nrows) = (f.g.cols, f.g.rows);
    let (x0, x1, y0, y1) = (3, cols - 3, 2, nrows - 3);
    // Grafana's 24-column grid
    let span = |from: i32, n: i32| -> (i32, i32) {
        let u = (x1 - x0 + 1) as f64 / 24.0;
        let x = x0 + (from as f64 * u).round() as i32;
        (x, x0 + ((from + n) as f64 * u).round() as i32 - 1 - x)
    };
    let (ink, dim) = (f.ink, f.dim);
    let m = f.h.machine.clone();
    let last = f.h.last().and_then(|k| f.h.get(k)).cloned();
    let held = |f: &F, g: Field| f.held(g);

    // the top bar: name, variables, time range, refresh
    let mut y = y0;
    f.text(x0, y, "[=]", dim, 0.6);
    f.text(x0 + 4, y, "afterglow / this pc", ink, 0.85);
    f.text(x0 + 24, y, "v", dim, 0.5);
    f.text(x0 + 29, y, "host", dim, 0.6);
    f.text(x0 + 34, y, "[ this-pc v ]", dim, 0.75);
    f.text(x0 + 50, y, "cores", dim, 0.6);
    f.text(x0 + 56, y, "[ all v ]", dim, 0.75);
    if x1 - 40 > x0 + 66 {
        f.rtext(x1, y, "( refresh 2s v )", dim, 0.75);
        f.rtext(x1 - 18, y, "( last 10 minutes v )", dim, 0.75);
    }

    // Dynatrace's summary strip (what this computer can't tell is left out)
    y += 1;
    let n_wait = rows.apps.waiting.len();
    let n_msg = f.msgs.iter().filter(|m| f.now - m.at < 3600.0 && f.now >= m.at).count();
    let mut strip: Vec<(String, String)> = Vec::new();
    if let Some(up) = last.as_ref().and_then(|s| s.uptime) {
        strip.push(("up".into(), format!("{}d {}h", (up / 86400.0).floor(), (up / 3600.0).floor() as i64 % 24)));
    }
    strip.push(("cores".into(), m.cores.to_string()));
    if m.mem_gb > 0.0 {
        strip.push(("ram".into(), format!("{:.0} GB", m.mem_gb)));
    }
    if let Some(v) = m.vram_gb {
        strip.push(("vram".into(), format!("{v:.0} GB")));
    }
    if let Some(c) = held(f, &|s| s.cpu_temp) {
        strip.push(("cpu".into(), format!("{c:.0}°")));
    }
    if let Some(g) = held(f, &|s| s.gpu_temp) {
        strip.push(("gpu".into(), format!("{g:.0}°")));
    }
    if let Some(d) = held(f, &|s| s.disk) {
        strip.push((m.disk.clone(), format!("{}%", (d * 100.0).round())));
    }
    strip.push(("waiting".into(), n_wait.to_string()));
    strip.push(("messages 1h".into(), n_msg.to_string()));
    let mut x = x0;
    for (k, v) in &strip {
        if x + (k.chars().count() + v.chars().count()) as i32 + 1 > x1 {
            break;
        }
        f.text(x, y, k, dim, 0.6);
        f.text(x + k.len() as i32 + 1, y, v, if k == "waiting" && n_wait > 0 { AMBER } else { ink }, 0.9);
        x += (k.chars().count() + v.chars().count()) as i32 + 5;
    }

    // row: quick. A tall screen (a monitor on its side) stacks the panels
    // two rows deep, so each keeps the width it has on a wide one.
    let tall = nrows as f64 * f.ch > cols as f64 * f.cw;
    y += 2;
    f.text(x0, y, "v  quick cpu / mem / gpu", dim, 0.75);
    y += 1;
    let h_a = ((nrows as f64 * 0.19).round() as i32).clamp(12, 16).max(2 * (DH + 2));
    let mem_gb = m.mem_gb.max(0.001);
    let vram_gb = m.vram_gb.unwrap_or(0.0).max(0.001);
    let cores_sub = format!("{} cores", m.cores);
    let ram_sub = held(f, &|s| s.mem).map_or(String::new(), |v| format!("{v:.1} / {:.0} GB", m.mem_gb));
    let gpu_sub = held(f, &|s| s.gpu_temp).map_or(String::new(), |v| format!("{v:.0} C"));
    let vram_sub = held(f, &|s| s.vram).map_or(String::new(), |v| format!("{v:.1} / {:.0} GB", vram_gb));
    let msg = f.msg_tint.filter(|m| m.1 > 0.01).map(|_| f.msg_tint(ink));
    let has_vram = m.vram_gb.is_some();
    let gauges: [(&str, Field, String, Option<Rgb>); 4] = [
        ("cpu busy", &|s| s.cpu, cores_sub, msg),
        ("ram used", &move |s: &Sample| s.mem.map(|v| v / mem_gb), ram_sub, None),
        ("gpu busy", &|s| s.gpu, gpu_sub, None),
        ("vram used", &move |s: &Sample| if has_vram { s.vram.map(|v| v / vram_gb) } else { None }, vram_sub, None),
    ];
    for (i, (title, g, sub, tint_)) in gauges.iter().enumerate() {
        let (gx, gw) = if tall { span(i as i32 * 6, 6) } else { span(i as i32 * 3, 3) };
        f.gauge(gx, y, gw, h_a, title, *g, "%", sub, *tint_);
    }
    let ty = if tall { y + h_a } else { y };
    // Dynatrace single values, two by two
    {
        let (sx, sw) = if tall { span(0, 16) } else { span(12, 8) };
        let (hw, hh) = ((sw - 1) / 2, h_a / 2);
        let cpu_t = held(f, &|s| s.cpu_temp).unwrap_or(0.0);
        f.tile(sx, ty, hw, hh, "cpu temp", &|s| s.cpu_temp, false, "C", zone(cpu_t / 100.0, 0.8, 0.9, ink), &|s| s.cpu_temp);
        f.tile(sx + hw + 1, ty, sw - hw - 1, hh, "gpu temp", &|s| s.gpu_temp, false, "C", ink, &|s| s.gpu_temp);
        f.tile(sx, ty + hh, hw, h_a - hh, "net in", &|s| s.down.map(|v| v / 1e6), true, "", ink, &|s| s.down.map(|v| v / 1e6));
        f.tile(sx + hw + 1, ty + hh, sw - hw - 1, h_a - hh, "disk write", &|s| s.write.map(|v| v / 1e6), true, "", ink, &|s| s.write.map(|v| v / 1e6));
    }
    {
        let (hx, hw) = if tall { span(16, 8) } else { span(20, 4) };
        let p = f.boxed(hx, ty, hw, h_a, "cores", "load");
        let n = last.as_ref().map_or(0, |s| s.cores.len());
        f.honey(p, n);
    }

    // row: basic
    y = ty + h_a + 1;
    f.text(x0, y, "v  basic cpu / mem / net / disk", dim, 0.75);
    y += 1;
    let avail = y1 - y - 2;
    let (alerts, end) = if tall {
        // cpu, memory, network beside disk, then the alerts: one above the other
        let h_b = (avail as f64 * 0.27).floor() as i32;
        let h_c = (avail as f64 * 0.24).floor() as i32;
        let (bx, bw) = span(0, 24);
        cpu_panel(f, bx, y, bw, h_b, m.other);
        memory_panel(f, bx, y + h_b, bw, h_b, m.mem_gb);
        let yc = y + 2 * h_b;
        let ((nx, nw), (dx, dw)) = (span(0, 12), span(12, 12));
        rate_panels(f, (nx, nw), (dx, dw), yc, h_c);
        ((bx, yc + h_c, bw, avail - 2 * h_b - h_c), y + avail)
    } else {
        let h_b = (avail as f64 * 0.56).floor() as i32;
        let h_c = avail - h_b;
        let ((cx, cw), (mx, mw)) = (span(0, 12), span(12, 12));
        cpu_panel(f, cx, y, cw, h_b, m.other);
        memory_panel(f, mx, y, mw, h_b, m.mem_gb);
        rate_panels(f, span(0, 8), span(8, 8), y + h_b, h_c);
        let (ax, aw) = span(16, 8);
        ((ax, y + h_b, aw, h_c), y + avail)
    };
    let (ax, ay, aw, ah) = alerts;
    {
        let p = f.boxed(ax, ay, aw, ah, &format!("waiting  {n_wait}"), "alerts");
        problems(f, p, rows);
    }
    // a message lights the alert panel's frame in its colour
    let lights: Vec<(Rgb, f64)> = f.msgs.iter().map(|m| (m.colour, f.now - m.at)).filter(|(_, age)| (0.0..8.0).contains(age)).collect();
    for (colour, age) in lights {
        let k = 1.4 * (-age / 1.2).exp() * smooth(0.0, 0.4, age);
        f.g.lift(ax, ay, ax + aw - 1, ay, k, Some(colour));
        f.g.lift(ax, ay + ah - 1, ax + aw - 1, ay + ah - 1, k, Some(colour));
        f.g.lift(ax, ay, ax, ay + ah - 1, k, Some(colour));
        f.g.lift(ax + aw - 1, ay, ax + aw - 1, ay + ah - 1, k, Some(colour));
    }

    // rows folded away, like Grafana's
    f.text(x0, end, ">  temperatures  (3 panels)", dim, 0.5);
    f.text(x0 + 34, end, ">  gpu engines  (4 panels)", dim, 0.5);
    f.text(x0 + 66, end, ">  per core  (16 panels)", dim, 0.5);
}

/// Stacked cpu: user, system and the third part when there is one
fn cpu_panel(f: &mut F, x: i32, y: i32, w: i32, h: i32, other: Option<&'static str>) {
    let (ink, dim, hot) = (f.ink, f.dim, f.hot);
    let cpu_now = f.held(&|s| s.cpu).map_or("--".to_string(), |v| format!("{:.1}%", v * 100.0));
    let p = f.boxed(x, y, w, h, "cpu", &cpu_now);
    let ch_ = p.h - 2;
    f.rtext(p.x + 4, p.y, "100%", dim, 0.4);
    f.rtext(p.x + 4, p.y + ch_ / 2, "50%", dim, 0.4);
    f.rtext(p.x + 4, p.y + ch_ - 1, "0%", dim, 0.4);
    let cpu_t = f.msg_tint(ink);
    let mut series: Vec<(Field, char, Rgb, f64, f64, f64)> = vec![(&|s| s.user, ':', cpu_t, 0.24, 1.0, 0.75), (&|s| s.system, '.', hot, 0.22, 0.75, 0.8)];
    if other.is_some() {
        series.push((&|s| s.other, '.', AMBER, 0.25, 0.6, 0.8));
    }
    f.stacked(p.x + 5, p.y, p.w - 5, ch_, &series, 1.0);
    f.time_axis(p.x + 5, p.y + ch_, p.w - 5);
    let pc = |v: Option<f64>| v.map_or("--".to_string(), |v| format!("{:.1}%", v * 100.0));
    let mut items = vec![(':', "user", pc(f.held(&|s| s.user)), ink), ('.', "system", pc(f.held(&|s| s.system)), hot)];
    if let Some(name) = other {
        items.push(('.', name, pc(f.held(&|s| s.other)), AMBER));
    }
    f.legend(p.x + 5, p.y + p.h - 1, &items);
}

/// Stacked memory: used, then the cache on top
fn memory_panel(f: &mut F, x: i32, y: i32, w: i32, h: i32, total: f64) {
    let (ink, dim, hot) = (f.ink, f.dim, f.hot);
    let mem_now = f.held(&|s| s.mem).map_or("--".to_string(), |v| format!("{v:.1} GB"));
    let p = f.boxed(x, y, w, h, "memory", &mem_now);
    let ch_ = p.h - 2;
    f.rtext(p.x + 4, p.y, &format!("{total:.0}G"), dim, 0.4);
    f.rtext(p.x + 4, p.y + ch_ / 2, &format!("{:.0}G", total / 2.0), dim, 0.4);
    f.rtext(p.x + 4, p.y + ch_ - 1, "0", dim, 0.4);
    let cache = move |s: &Sample| s.cache.map(|c| c.min((total - s.mem.unwrap_or(0.0)).max(0.0)));
    f.stacked(p.x + 5, p.y, p.w - 5, ch_, &[(&|s| s.mem, ':', ink, 0.24, 1.0, 0.75), (&cache, '.', hot, 0.2, 0.6, 0.6)], total.max(0.001));
    f.time_axis(p.x + 5, p.y + ch_, p.w - 5);
    let gb = |v: Option<f64>, d: usize| v.map_or("--".to_string(), |v| format!("{v:.d$}G"));
    let (used, cached) = (f.held(&|s| s.mem), f.held(&cache));
    let free = used.map(|u| (total - u - cached.unwrap_or(0.0)).max(0.0));
    let mut items = vec![(':', "used", gb(used, 1), ink), ('.', "cache", gb(cached, 1), hot), (' ', "free", gb(free, 1), dim)];
    if let Some(sw) = f.held(&|s| s.swap) {
        items.push((' ', "swap", gb(Some(sw), 2), dim));
    }
    f.legend(p.x + 5, p.y + p.h - 1, &items);
}

/// Network and disk, each mirrored about its middle line
fn rate_panels(f: &mut F, (nx, nw): (i32, i32), (dx, dw): (i32, i32), y: i32, h: i32) {
    let r = |v: Option<f64>| v.map_or("--".to_string(), rate);
    let p = f.boxed(nx, y, nw, h, "network", "");
    let (a, b) = (r(f.held(&|s| s.down)), r(f.held(&|s| s.up)));
    f.mirror(p, &|s| s.down, &|s| s.up, ("in", a), ("out", b));
    let p = f.boxed(dx, y, dw, h, "disk", "");
    let (a, b) = (r(f.held(&|s| s.read)), r(f.held(&|s| s.write)));
    f.mirror(p, &|s| s.read, &|s| s.write, ("read", a), ("write", b));
}

/// The CRT: every third CSS row a little darker, and a vignette (the mock's multiply layer)
fn crt_layer(w: f64, h: f64) -> Vec<Corner> {
    let mut out = Vec::new();
    let dark = |x: f64, y: f64, a: f64| Corner { p: [x as f32, y as f32], col: [0.0, 0.0, 0.0, a as f32] };
    let line = 1.0 - 189.0 / 255.0;
    let mut y = 2.0;
    while y < h {
        out.extend([dark(0.0, y, line), dark(w, y, line), dark(0.0, y + 1.0, line), dark(0.0, y + 1.0, line), dark(w, y, line), dark(w, y + 1.0, line)]);
        y += 3.0;
    }
    // the vignette: clear inside 0.35 of the short side, 0.55 black at 0.62 of the diagonal
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (r0, r1) = (w.min(h) * 0.35, w.hypot(h) * 0.62);
    let rmax = w.hypot(h) / 2.0 + 2.0;
    let alpha = |r: f64| 0.55 * ((r - r0) / (r1 - r0)).clamp(0.0, 1.0);
    const RINGS: usize = 12;
    const SEGS: usize = 72;
    for k in 0..RINGS {
        let (ra, rb) = (r0 + (rmax - r0) * k as f64 / RINGS as f64, r0 + (rmax - r0) * (k + 1) as f64 / RINGS as f64);
        for s in 0..SEGS {
            let (a0, a1) = (s as f64 / SEGS as f64 * 2.0 * PI, (s + 1) as f64 / SEGS as f64 * 2.0 * PI);
            let at = |r: f64, a: f64| dark(cx + r * a.cos(), cy + r * a.sin(), alpha(r));
            out.extend([at(ra, a0), at(rb, a0), at(rb, a1), at(ra, a0), at(rb, a1), at(ra, a1)]);
        }
    }
    out
}

struct Dashboard {
    sprites: Sprites,
    crt: Option<Kept<Corner>>,
    crt_len: u32,
    source: Source,
    grid: Grid,
    ink: Rgb,
    dim: Rgb,
    hot: Rgb,
    fresh: Fresh,
    msgs: Vec<Msg>,
    /// waiting apps' names by place, for the rows of apps just seen
    names: HashMap<usize, String>,
    /// how long the cursor has rested on each app's row (it dims while you rest)
    rested: HashMap<String, f64>,
    /// where each row was last frame: a row that slides under a resting cursor
    /// isn't being looked at, so it waits for the cursor to leave
    row_at: HashMap<String, (i32, i32)>,
    blocked: Option<String>,
    last_now: Option<f64>,
}

pub fn dashboard(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    Box::new(dashboard_on(Some(gpu), to, opts))
}
/// The same drawn on the CPU
pub fn dashboard_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(Box::new(dashboard_on(None, to, opts)))
}

fn dashboard_on(gpu: Device, to: Target, opts: &Opts) -> Dashboard {
    let (w, h) = (to.px_w as f32 / to.dpr, to.px_h as f32 / to.dpr);
    // the mock's "mid" size: a character a 92nd of the height, up to 14 px; a line 1.18 of it in whole px.
    // The mock stops at 8 px; small pictures (previews) go down to 5 so the whole board still fits.
    let px = (h / 92.0).round().clamp(5.0, 14.0);
    let (cw, ch) = (px * 0.6, (px * 1.18).round());
    let dims = Dims { w, h, dpr: to.dpr, font_px: px, cw, ch, cols: (w / cw).floor() as u32, rows: (h / ch).floor() as u32, fill: false };
    let most = (dims.cols * dims.rows) as usize * 2 + 4000;
    // the glow: the characters blurred by 0.6 of the font's size (a canvas blur is the gaussian's sigma)
    let sprites = Sprites::new(gpu, to, dims, GLYPHS, FONT_REGULAR, most).with_glow(gpu, to, 2.0 * (px * 0.6).round());
    let p = phosphor(opts);
    let c = crt(opts).then(|| crt_layer(w as f64, h as f64));
    let source = if opts.get("data").is_some_and(|d| d == "demo") { Source::Demo(History::new(data::demo_machine())) } else { Source::Live(live::open()) };
    Dashboard {
        crt_len: c.as_ref().map_or(0, |c| c.len() as u32),
        crt: c.map(|c| sprites.keep_triangles(gpu, &c)),
        grid: Grid::new(dims.cols as i32, dims.rows as i32),
        sprites,
        source,
        ink: p.ink,
        dim: p.dim,
        hot: p.flash,
        fresh: Fresh::default(),
        msgs: Vec::new(),
        names: HashMap::new(),
        rested: HashMap::new(),
        row_at: HashMap::new(),
        blocked: None,
        last_now: None,
    }
}

impl Painter for Dashboard {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        self.frame(&mut Out::Gpu(gpu, target), look)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        self.frame(&mut Out::Cpu(frame), look)
    }
}

fn f4(c: Rgb, a: f64) -> [f32; 4] {
    // a canvas colour: whole bytes, clipped
    let q = |v: f64| ((v.clamp(0.0, 1.0) * 255.0).round() / 255.0) as f32;
    [q(c[0]), q(c[1]), q(c[2]), a as f32]
}

impl Dashboard {
    fn frame(&mut self, out: &mut Out, look: &Look) -> Option<String> {
        let (now, apps) = (look.now, look.apps);
        let dt = self.last_now.map_or(0.0, |l| (now - l).clamp(0.0, 0.2));
        self.last_now = Some(now);
        // messages: kept for an hour (the charts show the last ten minutes, the strip counts the hour)
        for m in self.fresh.messages(apps) {
            self.msgs.push(Msg { source: m.source.clone(), colour: [m.colour[0] as f64, m.colour[1] as f64, m.colour[2] as f64], at: m.t0, tau: m.tau });
        }
        self.msgs.retain(|m| now - m.at < 3600.0);
        if self.msgs.len() > 60 {
            self.msgs.drain(..self.msgs.len() - 60);
        }
        for w in &apps.waiting {
            self.names.insert(w.i, w.source.clone());
        }
        // a message tints the cpu reading for its afterglow
        let msg_tint = apps.messages.iter().map(|m| ([m.colour[0] as f64, m.colour[1] as f64, m.colour[2] as f64], apps.glow(m, now) as f64)).max_by(|a, b| a.1.total_cmp(&b.1));

        let d = self.sprites.dims;
        let demo = matches!(self.source, Source::Demo(_));
        // live: a second behind, so the newest sample is always there to ease towards
        let t = if demo { DEMO_K0 as f64 + look.t } else { live::epoch() - 1.0 };
        if let Source::Demo(h) = &mut self.source {
            data::demo_fill(h, t);
        }
        let guard = match &self.source {
            Source::Live(shared) => Some(shared.look()),
            Source::Demo(_) => None,
        };
        let h: &History = match (&self.source, &guard) {
            (_, Some(g)) => g,
            (Source::Demo(h), None) => h,
            _ => unreachable!(),
        };
        let mut grid = std::mem::replace(&mut self.grid, Grid::new(0, 0));
        grid.clear();
        grid.gain = 1.0 + 0.7 * (-apps.flash_age(now).max(0.0) / 0.5).exp() * if apps.flash_age(now) >= 0.0 { 1.0 } else { 0.0 };
        let mut f = F {
            g: grid,
            h,
            t,
            now,
            demo,
            utc: super::clocktime::utc_offset_minutes() * 60.0,
            ink: self.ink,
            dim: self.dim,
            hot: self.hot,
            cw: d.cw as f64,
            ch: d.ch as f64,
            chip: 0,
            msgs: &self.msgs,
            msg_tint,
        };
        let rows = Rows { apps, names: &self.names, rested: &self.rested };
        layout(&mut f, &rows);
        let grid = f.g;
        drop(guard);

        // the waiting app under the cursor (in a row's cells, a cell of slack either side)
        let cell = look.cursor.map(|(x, y)| ((x / d.cw).floor() as i32, (y / d.ch).floor() as i32));
        // a row answers on its own line and on the empty line above or below
        // it (never on another app's row): small rows are small targets
        let taken = |y: i32| grid.hits.iter().any(|h| h.y0 <= y && y <= h.y1);
        let on_row = |h: &Hit| {
            let (top, bottom) = (if taken(h.y0 - 1) { h.y0 } else { h.y0 - 1 }, if taken(h.y1 + 1) { h.y1 } else { h.y1 + 1 });
            cell.is_some_and(|(cx, cy)| cx >= h.x0 - 1 && cx <= h.x1 + 1 && cy >= top && cy <= bottom && (cy == h.y0 || !taken(cy)))
        };
        let mut over = None;
        for hit in &grid.hits {
            let on = on_row(hit);
            let moved = self.row_at.get(&hit.source).is_some_and(|p| *p != (hit.x0, hit.y0));
            if on && moved {
                self.blocked = Some(hit.source.clone());
            }
            if on && self.blocked.as_deref() != Some(hit.source.as_str()) {
                over = Some(hit.source.clone());
            }
        }
        if self.blocked.as_ref().is_some_and(|b| !grid.hits.iter().any(|h| h.source == *b && on_row(h))) {
            self.blocked = None;
        }
        self.row_at = grid.hits.iter().map(|h| (h.source.clone(), (h.x0, h.y0))).collect();
        for (source, r) in self.rested.iter_mut() {
            if over.as_deref() != Some(source.as_str()) {
                *r = (*r - dt * 2.0).max(0.0);
            }
        }
        if let Some(o) = &over {
            *self.rested.entry(o.clone()).or_default() += dt;
        }
        self.rested.retain(|s, r| *r > 0.0 || apps.waiting.iter().any(|w| w.source == *s));

        // into sprites: the glow, the row backgrounds, the characters, the beads, the CRT
        // the mock draws each character with its em box centred in the row (textBaseline middle)
        let drop = (d.ch - d.font_px) / 2.0;
        let mut chars: Vec<Sprite> = Vec::with_capacity(8000);
        let mut glow: Vec<Sprite> = Vec::with_capacity(8000);
        for y in 0..grid.rows {
            for x in 0..grid.cols {
                let i = (y * grid.cols + x) as usize;
                let c = grid.chr[i];
                if c == '\0' {
                    continue;
                }
                let (px, py) = (x as f32 * d.cw, y as f32 * d.ch + drop);
                chars.push(self.sprites.at(px, py, c, f4(grid.col[i], 1.0)));
                glow.push(self.sprites.at(px, py, c, f4(grid.col[i], 0.55)));
            }
        }
        for &(x, y, c, col) in &grid.free {
            chars.push(self.sprites.centred(x as f32, y as f32, c, f4(col, 1.0)));
            glow.push(self.sprites.centred(x as f32, y as f32, c, f4(col, 0.55)));
        }
        let mut rects: Vec<Corner> = Vec::new();
        for &(x, y, w, col, a) in &grid.rects {
            let (x0, y0, x1, y1) = (x as f32 * d.cw, y as f32 * d.ch, (x + w) as f32 * d.cw, (y + 1) as f32 * d.ch);
            let c = [(col[0] * a).min(1.0) as f32, (col[1] * a).min(1.0) as f32, (col[2] * a).min(1.0) as f32, a as f32];
            let k = |x: f32, y: f32| Corner { p: [x, y], col: c };
            rects.extend([k(x0, y0), k(x1, y0), k(x0, y1), k(x0, y1), k(x1, y0), k(x1, y1)]);
        }
        let mut layers = vec![Layer::Glow(&glow), Layer::Flat(&rects), Layer::Chars(&chars)];
        if let Some(c) = &self.crt {
            layers.push(Layer::KeptFlat(c, 0..self.crt_len));
        }
        self.sprites.paint_to(out, Some([0.0; 3]), &layers);
        self.grid = grid;
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::Reaction;

    fn demo_frame(w: u32, h: u32, apps: &Apps, t: f64, cursor: Option<(f32, f32)>) -> (Frame, Option<String>, Vec<(String, (i32, i32, i32, i32))>, Dims) {
        let to = Target { format: wgpu::TextureFormat::Rgba8Unorm, px_w: w, px_h: h, dpr: 1.0 };
        let opts: Opts = [("data".to_string(), "demo".to_string())].into();
        let mut d = dashboard_on(None, to, &opts);
        let mut frame = Frame::new(w as usize, h as usize);
        let over = d.frame(&mut Out::Cpu(&mut frame), &Look { t, now: t, apps, cursor });
        let hits = d.row_at.iter().map(|(s, p)| (s.clone(), (p.0, p.1, 0, 0))).collect();
        (frame, over, hits, d.sprites.dims)
    }

    #[test]
    fn it_draws_and_a_waiting_app_has_a_row_under_the_cursor() {
        let mut apps = Apps::default();
        apps.on(Reaction::Lanterns(vec![("gmail".into(), [234, 67, 53])]), 0.0);
        apps.tidy(3.0);
        let (frame, over, hits, dims) = demo_frame(1600, 900, &apps, 3.0, None);
        assert!(frame.px.iter().any(|&p| p != 0));
        assert!(over.is_none());
        let (_, (x, y, _, _)) = hits.iter().find(|h| h.0 == "gmail").expect("gmail's row").clone();
        let at = ((x as f32 + 2.5) * dims.cw, (y as f32 + 0.5) * dims.ch);
        let (_, over, _, _) = demo_frame(1600, 900, &apps, 3.0, Some(at));
        assert_eq!(over.as_deref(), Some("gmail"));
        // a chart is not a row
        let (_, over, _, _) = demo_frame(1600, 900, &apps, 3.0, Some((300.0, 500.0)));
        assert!(over.is_none());
    }

    #[test]
    fn small_and_tall_screens_draw_without_panicking() {
        let apps = Apps::default();
        for (w, h) in [(320, 180), (1080, 1920), (3840, 2160)] {
            let (frame, ..) = demo_frame(w, h, &apps, 30.0, Some((10.0, 10.0)));
            assert!(frame.px.iter().any(|&p| p != 0), "{w}x{h}");
        }
    }
}

