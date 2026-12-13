//! The edge's segments (edge.rs): one thin segment per thing waiting along
//! the edge, jobs and apps alike, so several at once can be told apart.
//! Never thick, and no words on the edge itself.
//!
//! The edge's four looks are four ways to draw a segment, all low (LOW px at
//! the most) and all with the same places, glint, fill and tag:
//!   thread   a line at full colour with a tight bloom above it, on a dark
//!            band so it reads over light windows too
//!   glyphs   one row of characters, heavier the brighter
//!   embers   a string of small glowing beads
//!   tide     a low wash rising from the edge, soft at its ends
//!
//! Where they go (CSS px; W the edge's length, m the margin, g the gap):
//!   length  L = (W − 2m − (N−1)·g) / N
//!   start   x = m + i·(L + g)
//! in the order they're given: jobs first (oldest start first), then apps, so
//! nothing changes places with another. Between the last job and the first
//! app the gap is GROUP, wider, so the two kinds read apart (the formula
//! then takes GROUP − g off W). No segment is shorter than MIN: past
//! `most(W)` the last segment, drawn dashed, stands for "+k". When one
//! leaves, the others glide to their new places.
//!
//! A running job's segment is dim, and a glint travels along it, left to
//! right, like light down a wire: it is working. The others (needs you,
//! failed, done) are bright and only breathe.
//!
//! The cursor (the strips take no mouse events; the app tells them where it
//! is): over a segment, a small tag beside the cursor says at once which job
//! it is and its state ("drift · failed"). Resting on it for DWELL seconds
//! dismisses that one segment, a fill running along it for the last part of
//! that second; moving on
//! sooner dismisses nothing, so sweeping along the edge reads them all.

use crate::edge::{white, Canvas, Glyphs, Item, RAMP};
use crate::overlay::draw::{self, Bitmap, Style, Type};

/// From the ends of the edge to the first and last segment
pub const MARGIN: f64 = 24.0;
/// Between two segments
pub const GAP: f64 = 8.0;
/// No segment is shorter
pub const MIN: f64 = 120.0;
/// Between the jobs and the apps
pub const GROUP: f64 = 40.0;
/// thread: the line this thick, how much brighter than the other looks,
/// the dark band under it (how deep, how dark) and the bloom above it (rows)
const THICK: f64 = 2.0;
const THREAD_GAIN: f64 = 1.25;
const BACKING: (f64, f64) = (4.0, 0.55);
const BLOOM: usize = 6;
/// How far in from the edge the cursor still reads a segment
const REACH: f64 = 24.0;
/// Seconds of resting on a segment: dismissed
pub const DWELL: f64 = 1.0;
/// The fill starts this long into a rest, so sweeping past shows only tags
const FILL_AFTER: f64 = 0.3;
/// Resting: the cursor stays within this of where it stopped
const STILL: f64 = 10.0;
/// A running segment's glint: how wide its soft bright stretch is (to each
/// side), how fast it travels (px a second; a pass takes PASS seconds at
/// least and at most, whatever the segment's length) and how long it waits
/// before the next pass
const GLINT: f64 = 34.0;
const GLINT_SPEED: f64 = 300.0;
const PASS: (f64, f64) = (1.4, 4.0);
const GLINT_REST: f64 = 2.0;
/// No look draws a segment further in from the edge than this
pub const LOW: f64 = 17.0;
/// glyphs: from one character to the next (along a level edge, an upright
/// one), and how often a lit segment's characters are picked again, ms
const GLYPH_PITCH: (f64, f64) = (7.0, 12.0);
const SHIMMER: f64 = 1200.0;
/// embers: from one bead to the next, and how far in from the edge they lie
const EMBER_PITCH: f64 = 12.0;
const EMBER_IN: f64 = 4.0;
/// tide: its height at no light, what full light adds, and how long its
/// soft ends are
const TIDE: (f64, f64) = (5.0, 9.0);
const TIDE_END: f64 = 12.0;
/// The tag's text size
const TAG_PX: f32 = 12.0;
/// The tag's name is cut to this width
const TAG_NAME: f32 = 240.0;
const BLACK: draw::Rgb = [0.0, 0.0, 0.0];
/// The tag's words, and the "+k" segment
const PALE: draw::Rgb = [232.0, 238.0, 235.0];

/// How many segments fit along `span`
pub fn most(span: f64) -> usize {
    ((span - 2.0 * MARGIN + GAP) / (MIN + GAP)).floor().max(1.0) as usize
}

/// Where `n` segments go along `span`: each one's start and length
pub fn slots(span: f64, n: usize) -> Vec<(f64, f64)> {
    grouped(span, n, 0)
}

/// The same with the wider GROUP gap before segment `split` (the first
/// app's; none when it is 0 or n: only jobs, or only apps)
pub fn grouped(span: f64, n: usize, split: usize) -> Vec<(f64, f64)> {
    let n = n.max(1);
    let extra = if split > 0 && split < n { GROUP - GAP } else { 0.0 };
    let len = ((span - extra - 2.0 * MARGIN - (n - 1) as f64 * GAP) / n as f64).max(1.0);
    (0..n).map(|i| (MARGIN + i as f64 * (len + GAP) + if i >= split && split > 0 { extra } else { 0.0 }, len)).collect()
}

/// Where the glint is along a running segment `len` long at `now` ms (from
/// its start; it comes in from before the start and leaves past the end),
/// or None in the wait between two passes. `phase` (0..1) sets each
/// segment's own beat, so they don't all run in step.
fn glint(now: f64, len: f64, phase: f64) -> Option<f64> {
    let pass = (len / GLINT_SPEED).clamp(PASS.0, PASS.1);
    let round = pass + GLINT_REST;
    let t = (now / 1000.0 + phase * round) % round;
    (t < pass).then(|| -2.0 * GLINT + (len + 4.0 * GLINT) * t / pass)
}

/// When the next glint sets off along a segment that is waiting for it, ms
fn glint_wake(now: f64, len: f64, phase: f64) -> f64 {
    let pass = (len / GLINT_SPEED).clamp(PASS.0, PASS.1);
    let round = pass + GLINT_REST;
    let t = (now / 1000.0 + phase * round) % round;
    now + (round - t) * 1000.0 + 1.0
}

/// A job's state in the tag's words (an app: waiting)
fn word(kind: &str) -> &str {
    match kind {
        "needs" => "needs you",
        "" => "waiting",
        other => other,
    }
}

/// The strip and the side its light lies on: u runs along the edge, v inward
pub struct Frame<'a> {
    pub side: &'a str,
    /// the strip's size, CSS px
    pub w: f64,
    pub h: f64,
}

impl Frame<'_> {
    fn flat(&self) -> bool {
        self.side == "top" || self.side == "bottom"
    }
    pub fn span(&self) -> f64 {
        if self.flat() { self.w } else { self.h }
    }
    /// A point of the strip as (along, inward)
    fn uv(&self, (x, y): (f64, f64)) -> (f64, f64) {
        match self.side {
            "bottom" => (x, self.h - y),
            "top" => (x, y),
            "left" => (y, x),
            _ => (y, self.w - x),
        }
    }
    /// (along, inward) as a point of the strip
    fn xy(&self, u: f64, v: f64) -> (f64, f64) {
        match self.side {
            "bottom" => (u, self.h - v),
            "top" => (u, v),
            "left" => (v, u),
            _ => (self.w - v, u),
        }
    }
    /// A box along the edge as x0, y0, x1, y1
    fn rect(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> [f64; 4] {
        match self.side {
            "bottom" => [u0, self.h - v1, u1, self.h - v0],
            "top" => [u0, v0, u1, v1],
            "left" => [v0, u0, v1, u1],
            _ => [self.w - v1, u0, self.w - v0, u1],
        }
    }
}

struct Seg {
    source: String,
    name: String,
    kind: String,
    col: [f64; 3],
    to: [f64; 3],
    /// where it is now (it glides to its place)
    x: f64,
    len: f64,
    placed: bool,
    amp: f64,
    pop: f64,
    /// how far the rest has filled it, 0..1
    fill: f64,
    /// the cursor has been off it since it came, and came to it (not the
    /// segment to a cursor that lay still)
    away: bool,
    /// the cursor was on it in the last frame
    under: bool,
    gone: bool,
    /// one of the "+k": not drawn
    folded: bool,
    /// its glint's own beat, 0..1
    phase: f64,
}

/// The cursor stopped here, on this segment, then
struct Rest {
    source: String,
    at: (f64, f64),
    since: f64,
}

/// What the cursor is over
enum Over {
    Job(usize),
    More,
}

#[derive(Default)]
pub struct Segs {
    segs: Vec<Seg>,
    rest: Option<Rest>,
    /// Dismissed here (source, state): not shown again in that state, even
    /// if the app, a moment behind, still lists it
    dismissed: Vec<(String, String)>,
    /// the "+k" segment: how many it stands for, how lit it is, where it is
    more: usize,
    more_amp: f64,
    more_at: (f64, f64),
    over: Option<Over>,
    /// where the cursor was in the last frame
    cursor: Option<(f64, f64)>,
    /// the tag as last drawn: what it said (and its colour, its scale), and its picture
    tag: Option<(String, Bitmap)>,
    font: Option<Type>,
}

/// What a step found
pub struct Step {
    /// dismissed by resting on them
    pub seen: Vec<String>,
    /// something is moving: draw again soon
    pub busy: bool,
    /// a glint is on its way along a running segment: draw again, less often
    /// (it is soft and slow; in the wait between two passes nothing moves)
    pub glint: bool,
    /// a lit segment (needs you, failed, done) is on view: it breathes
    pub alive: bool,
    /// with nothing else moving: when the next glint sets off, ms
    pub wake: Option<f64>,
}

const NOTHING: [usize; 4] = [usize::MAX, usize::MAX, 0, 0];

fn union(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

impl Segs {
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty() && self.more_amp < 0.01
    }

    /// The sources on the edge, in their order (not those leaving or folded)
    #[cfg(test)]
    pub(crate) fn order(&self) -> Vec<&str> {
        self.segs.iter().filter(|s| !s.gone && !s.folded).map(|s| s.source.as_str()).collect()
    }

    /// What to show: jobs (oldest start first), then apps
    pub fn set(&mut self, jobs: &[Item]) {
        self.dismissed.retain(|(source, kind)| jobs.iter().any(|j| j.source == *source && j.kind == *kind));
        let mut old = std::mem::take(&mut self.segs);
        for j in jobs {
            if self.dismissed.iter().any(|(source, kind)| *source == j.source && *kind == j.kind) {
                continue;
            }
            let to = j.colour.map(f64::from);
            match old.iter().position(|s| s.source == j.source && !s.gone) {
                Some(i) => {
                    let mut s = old.remove(i);
                    (s.to, s.name) = (to, j.name.clone());
                    if s.kind != j.kind {
                        // news: it swells, and a cursor parked on it isn't looking at it
                        (s.kind, s.pop, s.fill, s.away) = (j.kind.clone(), 1.0, 0.0, false);
                    }
                    self.segs.push(s);
                }
                None => self.segs.push(Seg { phase: j.source.bytes().map(|b| b as u32).sum::<u32>() as f64 * 0.37 % 1.0, source: j.source.clone(), name: j.name.clone(), kind: j.kind.clone(), col: to, to, x: 0.0, len: 0.0, placed: false, amp: 0.0, pop: 1.0, fill: 0.0, away: false, under: false, gone: false, folded: false }),
            }
        }
        // the rest have left: they fade where they are
        for mut s in old {
            s.gone = true;
            self.segs.push(s);
        }
    }

    pub fn pop(&mut self, source: &str) {
        for s in self.segs.iter_mut().filter(|s| s.source == source && !s.gone) {
            s.pop = 1.0;
        }
    }

    /// Moves everything on by `dt` seconds to `now` (ms). `mouse` is the
    /// cursor in the strip (CSS px), `showing` whether the strip is on view.
    pub fn step(&mut self, dt: f64, now: f64, f: &Frame, mouse: Option<(f64, f64)>, showing: bool, still: bool) -> Step {
        let mut busy = false;
        // where each goes
        let live: Vec<usize> = (0..self.segs.len()).filter(|&i| !self.segs[i].gone).collect();
        // (jobs come first: the first app's place)
        let split = live.iter().take_while(|&&i| !self.segs[i].kind.is_empty()).count();
        let both = split > 0 && split < live.len();
        let cap = most(f.span() - if both { GROUP - GAP } else { 0.0 });
        let shown = if live.len() > cap { cap - 1 } else { live.len() };
        // (the wider gap only between a job and an app: not before a "+k")
        let places = grouped(f.span(), live.len().min(cap), if split < shown { split } else { 0 });
        for (k, &i) in live.iter().enumerate() {
            let s = &mut self.segs[i];
            let (x, len) = places[k.min(places.len() - 1)];
            s.folded = k >= shown;
            if !s.placed || still {
                (s.x, s.len, s.placed) = (x, len, true);
            } else {
                let ease = (dt * 8.0).min(1.0);
                s.x += (x - s.x) * ease;
                s.len += (len - s.len) * ease;
            }
            busy |= (x - s.x).abs() > 0.5 || (len - s.len).abs() > 0.5;
        }
        self.more = live.len() - shown;
        if self.more > 0 {
            self.more_at = places[places.len() - 1];
        }
        let more_goal = if self.more > 0 { 1.0 } else { 0.0 };
        self.more_amp += (more_goal - self.more_amp) * (dt * 4.0).min(1.0);
        busy |= (more_goal - self.more_amp).abs() > 0.03;

        // the cursor
        let at = mouse.map(|m| f.uv(m)).filter(|&(_, v)| showing && (0.0..REACH).contains(&v));
        let on = |x: f64, len: f64| at.is_some_and(|(u, _)| u >= x - GAP / 2.0 && u < x + len + GAP / 2.0);
        let mut rest = self.rest.take();
        let mut seen = Vec::new();
        let mut glinting = false;
        let (mut alive, mut wake) = (false, None::<f64>);
        // did the cursor move since the last frame?
        let lay_still = match (mouse, self.cursor) {
            (Some(a), Some(b)) => (a.0 - b.0).hypot(a.1 - b.1) < 0.5,
            _ => false,
        };
        self.cursor = mouse;
        for s in self.segs.iter_mut() {
            for k in 0..3 {
                s.col[k] += (s.to[k] - s.col[k]) * (dt * 3.0).min(1.0);
            }
            let goal = if s.gone || s.folded { 0.0 } else { 1.0 };
            s.amp += (goal - s.amp) * (dt * if s.gone { 5.0 } else { 3.0 }).min(1.0);
            s.pop *= (-dt / 1.6).exp();
            let under = !s.gone && !s.folded && on(s.x, s.len);
            if !under {
                s.away = true;
            } else if !s.under && lay_still {
                // the segment came to the cursor (the others closed up, or
                // it is new), not the cursor to it: that isn't looking at it
                s.away = false;
            }
            s.under = under;
            if !(under && s.amp > 0.5) {
                s.fill = (s.fill - dt * 4.0).max(0.0);
            } else {
                if s.away {
                    let here = mouse.unwrap_or_default();
                    let resting = rest.as_ref().is_some_and(|r| r.source == s.source && (r.at.0 - here.0).hypot(r.at.1 - here.1) <= STILL);
                    if !resting {
                        rest = Some(Rest { source: s.source.clone(), at: here, since: now });
                    }
                    let since = rest.as_ref().map_or(now, |r| r.since);
                    s.fill = (((now - since) / 1000.0 - FILL_AFTER) / (DWELL - FILL_AFTER)).clamp(0.0, 1.0);
                    if s.fill >= 1.0 {
                        s.gone = true;
                        seen.push(s.source.clone());
                        self.dismissed.push((s.source.clone(), s.kind.clone()));
                    }
                }
            }
            busy |= s.pop > 0.05 || s.fill > 0.0 || (goal - s.amp).abs() > 0.03;
            if still || !showing || s.amp <= 0.01 {
                continue;
            }
            if s.kind != "running" {
                alive = true;
            } else if glint(now, s.len, s.phase).is_some() {
                glinting = true;
            } else {
                let at = glint_wake(now, s.len, s.phase);
                wake = Some(wake.map_or(at, |w| w.min(at)));
            }
        }
        self.segs.retain(|s| !(s.gone && s.amp < 0.01));
        // (indexes moved if any were dropped: look again)
        self.over = self.segs.iter().position(|s| !s.gone && !s.folded && s.amp > 0.5 && on(s.x, s.len)).map(Over::Job);
        if self.over.is_none() && self.more_amp > 0.5 && on(self.more_at.0, self.more_at.1) {
            self.over = Some(Over::More);
        }
        // only a rest on a segment counts on
        // (not one whose state changed under the cursor: that isn't being
        // looked at, and timing it would keep frames coming for nothing)
        self.rest = rest.filter(|r| self.segs.iter().any(|s| s.source == r.source && !s.gone && s.away && on(s.x, s.len)));
        // (a rest is being timed: its fill starts in a moment)
        busy |= self.rest.is_some();
        Step { seen, busy, glint: glinting, alive, wake }
    }

    /// Draws the segments in the edge's `look` (`glyphs`: its characters,
    /// for that look) and the tag. `level` is how strong the edge is (its
    /// setting, and its fading in and out), `shown` the fading alone.
    /// Returns the box it drew in (physical px: x0, y0, x1, y1).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &mut Canvas, f: &Frame, look: &str, glyphs: Option<&Glyphs>, level: f64, shown: f64, now: f64, mouse: Option<(f64, f64)>, still: bool) -> [usize; 4] {
        let mut drawn = NOTHING;
        let look = if look == "glyphs" && glyphs.is_none() { "thread" } else { look };
        for s in &self.segs {
            if s.amp < 0.01 {
                continue;
            }
            // running: dim and steady; the rest breathe slowly
            let glow = match s.kind.as_str() {
                "running" => 0.42,
                _ if still => 0.85,
                _ => 0.82 + 0.1 * (now / 1000.0 * (std::f64::consts::TAU / 6.0) + s.x * 0.01).sin() + s.pop * 0.25,
            };
            let a = (s.amp * level * glow).min(1.0);
            if matches!(look, "glyphs" | "embers" | "tide") {
                let spark = if s.kind == "running" && !still { glint(now, s.len, s.phase) } else { None };
                let (peak, full, filled) = ((s.amp * level).min(1.0), (s.amp * shown).min(1.0), s.len * s.fill);
                // how lit it is `u` px along, and how white: the fill, the glint, its own light
                let tone = |u: f64| -> (f64, f64) {
                    if u < filled {
                        return (full, 1.0);
                    }
                    let near = spark.map_or(0.0, |at| (-(u - at).powi(2) / (GLINT * GLINT)).exp());
                    (a + (peak - a).max(0.0) * near, near)
                };
                let line = Line { x: s.x, len: s.len, col: s.col, alive: s.kind != "running" && !still, now };
                drawn = union(drawn, line.draw(c, f, look, glyphs, &tone));
                continue;
            }
            // thread: a dark band, the line on it at full colour, a tight bloom above
            let a = (a * THREAD_GAIN).min(1.0);
            drawn = union(drawn, bar(c, f, s.x - 1.0, s.x + s.len + 1.0, 0.0, BACKING.0, BLACK.map(f64::from), (s.amp * shown * BACKING.1).min(1.0)));
            drawn = union(drawn, bar(c, f, s.x, s.x + s.len, 0.0, THICK, s.col, a));
            for row in 0..BLOOM {
                let v = THICK + row as f64;
                drawn = union(drawn, bar(c, f, s.x, s.x + s.len, v, v + 1.0, s.col, a * 0.5 * (-(row as f64) / 1.6).exp()));
            }
            if let (true, false, Some(at)) = (s.kind == "running", still, glint(now, s.len, s.phase)) {
                // a soft bright stretch, in steps of 3 px
                let (from, to) = ((at - 2.0 * GLINT).max(0.0), (at + 2.0 * GLINT).min(s.len));
                let mut u = from;
                while u < to {
                    let next = (u + 3.0).min(to);
                    let near = (-((u + next) / 2.0 - at).powi(2) / (GLINT * GLINT)).exp();
                    let k = (s.amp * level * near).min(1.0);
                    drawn = union(drawn, bar(c, f, s.x + u, s.x + next, 0.0, THICK, white(s.col), k));
                    // (and the bloom above it lights up with it)
                    for row in 0..3 {
                        let v = THICK + row as f64;
                        drawn = union(drawn, bar(c, f, s.x + u, s.x + next, v, v + 1.0, white(s.col), k * 0.45 * (-(row as f64) / 1.2).exp()));
                    }
                    u = next;
                }
            }
            if s.fill > 0.0 {
                drawn = union(drawn, bar(c, f, s.x, s.x + s.len * s.fill, 0.0, THICK, white(s.col), (s.amp * shown).min(1.0)));
            }
        }
        if self.more_amp > 0.01 {
            // "+k": dashes, in no job's colour
            let (x, len) = self.more_at;
            let a = (self.more_amp * level * 0.6).min(1.0);
            let mut u = x;
            if matches!(look, "glyphs" | "embers" | "tide") {
                // every other character or bead, or dashes of wash
                let dash = match look {
                    "glyphs" if f.flat() => GLYPH_PITCH.0,
                    "glyphs" => GLYPH_PITCH.1,
                    "embers" => EMBER_PITCH,
                    _ => 6.0,
                };
                let tone = |u: f64| if ((x + u) / dash).floor() as i64 % 2 == 0 { (a, 0.0) } else { (0.0, 0.0) };
                let line = Line { x, len, col: PALE.map(f64::from), alive: false, now };
                drawn = union(drawn, line.draw(c, f, look, glyphs, &tone));
                u = x + len;
            }
            if u < x + len {
                drawn = union(drawn, bar(c, f, x - 1.0, x + len + 1.0, 0.0, BACKING.0, BLACK.map(f64::from), (self.more_amp * shown * BACKING.1).min(1.0)));
            }
            while u < x + len {
                drawn = union(drawn, bar(c, f, u, (u + 6.0).min(x + len), 0.0, THICK, PALE.map(f64::from), a));
                u += 12.0;
            }
        }
        let said = match (&self.over, mouse) {
            (Some(Over::Job(i)), Some(m)) => self.segs.get(*i).map(|s| (s.name.clone(), word(&s.kind).to_string(), s.col, m)),
            (Some(Over::More), Some(m)) => Some((format!("+{}", self.more), "more".to_string(), PALE.map(f64::from), m)),
            _ => None,
        };
        if let Some((name, state, col, m)) = said {
            drawn = union(drawn, self.tag(c, f, &name, &state, col, m, shown.min(1.0)));
        }
        drawn
    }

    /// The tag beside the cursor: "name · state" in a small dark box with a
    /// line round it in the job's colour
    #[allow(clippy::too_many_arguments)]
    fn tag(&mut self, c: &mut Canvas, f: &Frame, name: &str, state: &str, col: [f64; 3], mouse: (f64, f64), alpha: f64) -> [usize; 4] {
        let dpr = c.dpr as f32;
        let colour = col.map(|k| k.round() as f32);
        let key = format!("{name}\n{state}\n{colour:?}\n{dpr}");
        if !self.tag.as_ref().is_some_and(|(k, _)| *k == key) {
            let font = self.font.get_or_insert_with(Type::default);
            let px = TAG_PX * dpr;
            let line = (px * 1.6).round();
            let pad = (7.0 * dpr).round();
            let name = font.fitted(name, px, false, TAG_NAME * dpr);
            let left = format!("{name} · ");
            let wide = font.width(&left, px, false) + font.width(state, px, false);
            let (w, h) = ((wide + pad * 2.0).ceil() + 2.0, line + (4.0 * dpr).round() + 2.0);
            let mut cv = draw::Canvas::new(w as usize, h as usize);
            cv.ink.round_rect(0.0, 0.0, w, h, 4.0 * dpr, colour, 0.6);
            cv.ink.round_rect(1.0, 1.0, w - 1.0, h - 1.0, 3.0 * dpr, BLACK, 1.0);
            let top = 1.0 + (2.0 * dpr).round();
            let pen = font.text(&mut cv, &left, 1.0 + pad, top, line, &Style::new(px, PALE));
            font.text(&mut cv, state, pen, top, line, &Style::new(px, draw::mix(colour, draw::WHITE, 0.25)));
            self.tag = Some((key, cv.finish(0.0)));
        }
        let Some((_, picture)) = self.tag.as_ref() else { return NOTHING };
        // beside the cursor, on the side away from the edge, and inside the strip
        let (w, h) = (picture.w as f64 / c.dpr, picture.h as f64 / c.dpr);
        let (x, y) = match f.side {
            "bottom" => (mouse.0 + 12.0, mouse.1 - 12.0 - h),
            "top" => (mouse.0 + 12.0, mouse.1 + 20.0),
            "left" => (mouse.0 + 18.0, mouse.1 - h - 6.0),
            _ => (mouse.0 - 18.0 - w, mouse.1 - h - 6.0),
        };
        let x = x.min(f.w - w - 2.0).max(2.0);
        let y = y.min(f.h - h - 2.0).max(2.0);
        blit(c, picture, (x * c.dpr).round() as i64, (y * c.dpr).round() as i64, alpha)
    }
}

/// A segment to draw in one of the looks other than thread
struct Line {
    /// where it starts along the edge, and its length
    x: f64,
    len: f64,
    col: [f64; 3],
    /// lit (not at work) and free to move: it shimmers, flickers, laps
    alive: bool,
    now: f64,
}

/// How lit a segment is `u` px along it (0..1), and how white (0..1)
type Tone<'a> = &'a dyn Fn(f64) -> (f64, f64);

/// `col`, whitened by `w`
fn whiter(col: [f64; 3], w: f64) -> [f64; 3] {
    let to = white(col);
    [0, 1, 2].map(|k| col[k] + (to[k] - col[k]) * w)
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Line {
    fn draw(&self, c: &mut Canvas, f: &Frame, look: &str, glyphs: Option<&Glyphs>, tone: Tone) -> [usize; 4] {
        match (look, glyphs) {
            ("glyphs", Some(g)) => self.glyphs(c, f, g, tone),
            ("embers", _) => self.embers(c, f, tone),
            _ => self.tide(c, f, tone),
        }
    }

    /// One row of characters, on a grid fixed to the edge (so they stay
    /// put while a segment glides): the brighter, the heavier the character
    fn glyphs(&self, c: &mut Canvas, f: &Frame, g: &Glyphs, tone: Tone) -> [usize; 4] {
        let (pitch, v) = if f.flat() { (GLYPH_PITCH.0, 6.0) } else { (GLYPH_PITCH.1, 5.0) };
        let tick = if self.alive { (self.now / SHIMMER).floor() } else { 0.0 };
        let mut i = (self.x / pitch - 0.5).ceil().max(0.0);
        let mut any = false;
        loop {
            let u = (i + 0.5) * pitch;
            if u > self.x + self.len {
                break;
            }
            let (lit, w) = tone(u - self.x);
            let n = (i * 127.1 + tick * 0.9).sin() * 0.5 + 0.5;
            let k = ((lit * (0.85 + 0.3 * n) * 9.0).floor() as usize).min(RAMP.len() - 1);
            // (dim, not gone: a segment never has holes)
            let k = if lit > 0.08 { k.max(1) } else { 0 };
            i += 1.0;
            if k == 0 {
                continue;
            }
            // its cell is its own: an app's character lit there (the same
            // grid) would be drawn through it
            let [x0, y0, x1, y1] = boxed(c, f, u - pitch / 2.0, u + pitch / 2.0, 0.0, 2.0 * v);
            for row in y0..y1.max(y0) {
                c.px[(row * c.w + x0) * 4..(row * c.w + x1) * 4].fill(0);
            }
            let (x, y) = f.xy(u, v);
            g.draw(c, RAMP[k], x, y, whiter(self.col, w).map(|q| q.round().clamp(0.0, 255.0)), (0.3 + lit).min(1.0));
            any = true;
        }
        if any { boxed(c, f, self.x - pitch, self.x + self.len + pitch, 0.0, 14.0) } else { NOTHING }
    }

    /// A string of small glowing beads, on a grid fixed to the edge
    fn embers(&self, c: &mut Canvas, f: &Frame, tone: Tone) -> [usize; 4] {
        let mut drawn = NOTHING;
        let mut i = ((self.x + 2.0) / EMBER_PITCH - 0.5).ceil().max(0.0);
        loop {
            let u = (i + 0.5) * EMBER_PITCH;
            if u > self.x + self.len - 2.0 {
                break;
            }
            let (lit, w) = tone(u - self.x);
            // each flickers a little, to its own beat
            let flicker = if self.alive { 0.8 + 0.2 * (self.now / 1000.0 * (0.6 + 0.5 * (i * 0.618).fract()) + i * 2.4).sin() } else { 1.0 };
            let a = lit * flicker;
            i += 1.0;
            if a <= 0.003 {
                continue;
            }
            let (core, glow) = (whiter(self.col, w.max(0.45)), whiter(self.col, w));
            drawn = union(
                drawn,
                paint(c, f, u - 5.0, u + 5.0, 0.0, EMBER_IN + 5.0, |pu, pv| {
                    let d = (pu - u).hypot(pv - EMBER_IN);
                    if d <= 1.3 {
                        Some((core, a))
                    } else if d < 5.0 {
                        Some((glow, a * (-((d - 1.3) / 1.7).powi(2)).exp()))
                    } else {
                        None
                    }
                }),
            );
        }
        drawn
    }

    /// A low wash rising from the edge: brightest at the edge, higher the
    /// brighter, soft at both ends
    fn tide(&self, c: &mut Canvas, f: &Frame, tone: Tone) -> [usize; 4] {
        let n = self.len.ceil() as usize;
        if n == 0 {
            return NOTHING;
        }
        // per px along it: its colour, its light at the edge, its height
        let cols: Vec<([f64; 3], f64, f64)> = (0..n)
            .map(|k| {
                let u = k as f64 + 0.5;
                let (lit, w) = tone(u);
                let end = smooth(u / TIDE_END) * smooth((self.len - u) / TIDE_END);
                let lap = if self.alive { 1.0 + 0.12 * (self.now / 1000.0 * 0.9 + (self.x + u) * 0.045).sin() } else { 1.0 };
                (whiter(self.col, w), lit * end, (TIDE.0 + TIDE.1 * lit) * lap * (0.5 + 0.5 * end))
            })
            .collect();
        paint(c, f, self.x, self.x + self.len, 0.0, LOW - 0.5, |u, v| {
            let (col, a, h) = cols[((u - self.x).max(0.0) as usize).min(n - 1)];
            (v < h && a > 0.003).then(|| (col, a * (1.0 - v / h).powi(2)))
        })
    }
}

/// The box (u0..u1 along the edge, v0..v1 inward) in physical px, inside the picture
fn boxed(c: &Canvas, f: &Frame, u0: f64, u1: f64, v0: f64, v1: f64) -> [usize; 4] {
    let [x0, y0, x1, y1] = f.rect(u0, u1, v0, v1).map(|k| k * c.dpr);
    let (x0, y0) = (x0.max(0.0).floor() as usize, y0.max(0.0).floor() as usize);
    let (x1, y1) = ((x1.ceil().max(0.0) as usize).min(c.w), (y1.ceil().max(0.0) as usize).min(c.h));
    if x0 < x1 && y0 < y1 { [x0, y0, x1, y1] } else { NOTHING }
}

/// Lays light over that box, pixel by pixel: `light(u, v)` gives a pixel's
/// colour and how much of it (None: nothing). Returns the box.
fn paint(c: &mut Canvas, f: &Frame, u0: f64, u1: f64, v0: f64, v1: f64, light: impl Fn(f64, f64) -> Option<([f64; 3], f64)>) -> [usize; 4] {
    let [x0, y0, x1, y1] = boxed(c, f, u0, u1, v0, v1);
    if x0 >= x1 {
        return NOTHING;
    }
    let (flat, far) = (f.flat(), f.side == "bottom" || f.side == "right");
    let deep = if flat { f.h } else { f.w };
    for py in y0..y1 {
        for px in x0..x1 {
            let (x, y) = ((px as f64 + 0.5) / c.dpr, (py as f64 + 0.5) / c.dpr);
            let (u, v) = if flat { (x, y) } else { (y, x) };
            let Some((col, a)) = light(u, if far { deep - v } else { v }) else { continue };
            let sa = a.min(1.0);
            if sa <= 0.003 {
                continue;
            }
            let p = &mut c.px[(py * c.w + px) * 4..(py * c.w + px) * 4 + 4];
            let src = [col[2] * sa, col[1] * sa, col[0] * sa, 255.0 * sa];
            for k in 0..4 {
                p[k] = (src[k] + p[k] as f64 * (1.0 - sa) + 0.5).min(255.0) as u8;
            }
        }
    }
    [x0, y0, x1, y1]
}

/// A box along the edge in one colour, laid over what's there; its ends
/// cover the pixels they fall in partly. Returns the box it touched.
#[allow(clippy::too_many_arguments)]
fn bar(c: &mut Canvas, f: &Frame, u0: f64, u1: f64, v0: f64, v1: f64, col: [f64; 3], a: f64) -> [usize; 4] {
    if a <= 0.003 || u1 <= u0 {
        return NOTHING;
    }
    let [x0, y0, x1, y1] = f.rect(u0, u1, v0, v1).map(|k| k * c.dpr);
    let (x0, y0) = (x0.max(0.0), y0.max(0.0));
    let (x1, y1) = (x1.min(c.w as f64), y1.min(c.h as f64));
    if x1 <= x0 || y1 <= y0 {
        return NOTHING;
    }
    let (px0, py0, px1, py1) = (x0.floor() as usize, y0.floor() as usize, x1.ceil() as usize, y1.ceil() as usize);
    for py in py0..py1 {
        let ky = ((py + 1) as f64).min(y1) - (py as f64).max(y0);
        for px in px0..px1 {
            let kx = ((px + 1) as f64).min(x1) - (px as f64).max(x0);
            let sa = a * kx.clamp(0.0, 1.0) * ky.clamp(0.0, 1.0);
            let p = &mut c.px[(py * c.w + px) * 4..(py * c.w + px) * 4 + 4];
            let src = [col[2] * sa, col[1] * sa, col[0] * sa, 255.0 * sa];
            for k in 0..4 {
                p[k] = (src[k] + p[k] as f64 * (1.0 - sa) + 0.5).min(255.0) as u8;
            }
        }
    }
    [px0, py0, px1, py1]
}

/// A picture laid over the strip with its top-left at (x, y) physical px
fn blit(c: &mut Canvas, picture: &Bitmap, x: i64, y: i64, alpha: f64) -> [usize; 4] {
    let mut drawn = NOTHING;
    for row in 0..picture.h {
        let py = y + row as i64;
        if py < 0 || py >= c.h as i64 {
            continue;
        }
        for col in 0..picture.w {
            let px = x + col as i64;
            if px < 0 || px >= c.w as i64 {
                continue;
            }
            let s = &picture.px[(row * picture.w + col) * 4..(row * picture.w + col) * 4 + 4];
            let sa = s[3] as f64 * alpha;
            if sa <= 0.0 {
                continue;
            }
            let i = (py as usize * c.w + px as usize) * 4;
            let p = &mut c.px[i..i + 4];
            // (the picture's colours are already times its alpha)
            let src = [s[2] as f64 * alpha, s[1] as f64 * alpha, s[0] as f64 * alpha, sa];
            for k in 0..4 {
                p[k] = (src[k] * 255.0 + p[k] as f64 * (1.0 - sa) + 0.5).min(255.0) as u8;
            }
            drawn = union(drawn, [px as usize, py as usize, px as usize + 1, py as usize + 1]);
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 1000;
    const H: usize = 130;

    fn job(id: &str, kind: &str) -> Item {
        let colour = match kind {
            "failed" => [255, 70, 60],
            "needs" => [255, 190, 60],
            "running" => [190, 225, 255],
            _ => [51, 255, 153],
        };
        Item { source: format!("job:{id}"), colour, kind: kind.into(), name: id.into() }
    }

    struct Edge {
        segs: Segs,
        px: Vec<u8>,
        now: f64,
        mouse: Option<(f64, f64)>,
        look: &'static str,
        glyphs: Glyphs,
    }

    impl Edge {
        fn new(jobs: &[Item]) -> Edge {
            Edge::in_look("thread", jobs)
        }
        fn in_look(look: &'static str, jobs: &[Item]) -> Edge {
            let mut e = Edge { segs: Segs::default(), px: vec![0; W * H * 4], now: 0.0, mouse: None, look, glyphs: Glyphs::new(1.0) };
            e.segs.set(jobs);
            e.run(1.0);
            e
        }
        /// Frames at 30 fps for `secs`; returns what was dismissed
        fn run(&mut self, secs: f64) -> Vec<String> {
            let f = Frame { side: "bottom", w: W as f64, h: H as f64 };
            let mut seen = Vec::new();
            for _ in 0..(secs * 30.0).round() as usize {
                self.now += 1000.0 / 30.0;
                seen.extend(self.segs.step(1.0 / 30.0, self.now, &f, self.mouse, true, false).seen);
                self.px.fill(0);
                self.segs.draw(&mut Canvas { px: &mut self.px, w: W, h: H, dpr: 1.0 }, &f, self.look, Some(&self.glyphs), 0.8, 1.0, self.now, self.mouse, false);
            }
            seen
        }
        /// Where each job's segment is now: (name, start, length), left to right
        fn places(&self) -> Vec<(String, i64, i64)> {
            self.segs.segs.iter().filter(|s| !s.gone && !s.folded).map(|s| (s.name.clone(), s.x.round() as i64, s.len.round() as i64)).collect()
        }
        /// Is anything drawn above the hairline (the tag)?
        fn tag_shows(&self) -> bool {
            (0..H - 12).any(|y| (0..W).any(|x| self.px[(y * W + x) * 4 + 3] > 0))
        }
        fn alpha(&self, x: usize, y: usize) -> u8 {
            self.px[(y * W + x) * 4 + 3]
        }
    }

    #[test]
    fn segments_share_the_edge_by_the_formula() {
        // L = (W − 2m − (N−1)·g)/N, x = m + i·(L + g)
        assert_eq!(slots(1000.0, 1), vec![(24.0, 952.0)]);
        assert_eq!(slots(1000.0, 3), vec![(24.0, 312.0), (344.0, 312.0), (664.0, 312.0)]);
        // N_max = floor((W − 2m + g)/(Lmin + g))
        assert_eq!(most(1000.0), 7);
        assert_eq!(most(2560.0), 19);
        assert_eq!(most(1080.0), 8);
        assert_eq!(most(100.0), 1);
        // at the most, none is shorter than the least
        assert!(slots(1000.0, 7).iter().all(|&(_, len)| len >= MIN));
    }

    #[test]
    fn each_job_has_its_own_hairline_in_its_own_colour() {
        let e = Edge::new(&[job("a", "needs"), job("b", "failed"), job("c", "done")]);
        assert_eq!(e.places(), vec![("a".to_string(), 24, 312), ("b".to_string(), 344, 312), ("c".to_string(), 664, 312)]);
        // a hairline at the very edge: lit in each segment, dark in the gaps and above
        for x in [100, 500, 800] {
            assert!(e.alpha(x, H - 1) > 100, "lit at {x}");
            assert_eq!(e.alpha(x, H - 11), 0, "never thick");
        }
        assert_eq!(e.alpha(340, H - 1), 0, "a gap between two");
        assert_eq!(e.alpha(10, H - 1), 0, "the margin");
        // amber, red, green (BGRA, times alpha): the strongest channel says which
        let strongest = |x: usize| {
            let p = &e.px[((H - 1) * W + x) * 4..];
            if p[2] > p[1] && p[1] > p[0] * 2 { "amber" } else if p[2] > p[1] { "red" } else { "green" }
        };
        assert_eq!([strongest(100), strongest(500), strongest(800)], ["amber", "red", "green"]);
        assert!(!e.tag_shows(), "no words on the edge");
    }

    #[test]
    fn apps_follow_the_jobs_after_a_wider_gap_and_say_waiting() {
        let app = |name: &str| Item { source: name.to_lowercase(), colour: [37, 211, 102], kind: String::new(), name: name.into() };
        // two jobs, two apps: the gap between the kinds is GROUP, the others GAP
        let mut e = Edge::new(&[job("a", "needs"), job("b", "failed"), app("WhatsApp"), app("Discord")]);
        let p = e.places();
        assert_eq!(p.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["a", "b", "WhatsApp", "Discord"]);
        let len = (1000.0 - (GROUP - GAP) - 2.0 * MARGIN - 3.0 * GAP) / 4.0;
        assert_eq!(p[1].1 + p[1].2 + GROUP as i64, p[2].1, "{p:?}");
        assert_eq!(p[0].1 + p[0].2 + GAP as i64, p[1].1);
        assert_eq!(p[2].1 + p[2].2 + GAP as i64, p[3].1);
        assert_eq!(p[0].2, len.round() as i64);
        assert_eq!(p[3].1 + p[3].2, 1000 - MARGIN as i64, "the last ends at the margin");
        // only apps, or only jobs: no wider gap
        assert_eq!(grouped(1000.0, 3, 0), slots(1000.0, 3));
        assert_eq!(grouped(1000.0, 3, 3), slots(1000.0, 3));
        // an app's tag says it is waiting, and resting on it dismisses it like a job
        e.mouse = Some((p[2].1 as f64 + 40.0, H as f64 - 4.0));
        assert!(e.run(0.5).is_empty());
        assert!(e.tag_shows());
        assert_eq!(word(""), "waiting");
        assert_eq!(e.run(0.7), vec!["whatsapp".to_string()]);
    }

    #[test]
    fn the_thread_has_a_dark_band_under_it_so_it_shows_on_light_windows() {
        let e = Edge::new(&[job("render", "running")]);
        // just past the line, still on the band: dark but not see-through
        let p = &e.px[((H - 3) * W + 500) * 4..((H - 3) * W + 500) * 4 + 4];
        assert!(p[3] > 90, "the band: {p:?}");
        // a pixel one past each end is band only (no colour)
        let q = &e.px[((H - 1) * W + 23) * 4..((H - 1) * W + 23) * 4 + 4];
        assert!(q[3] > 60 && q[0] < 5 && q[1] < 5 && q[2] < 5, "{q:?}");
        // the line itself is nearly opaque even while it runs (dim)
        assert!(e.alpha(500, H - 1) > 150, "{}", e.alpha(500, H - 1));
    }

    #[test]
    fn a_job_never_changes_places_and_the_others_close_up_when_one_leaves() {
        let all = [job("a", "running"), job("b", "running"), job("c", "running"), job("d", "running")];
        let mut e = Edge::new(&all);
        let order = |e: &Edge| e.places().iter().map(|p| p.0.clone()).collect::<Vec<_>>().join("");
        assert_eq!(order(&e), "abcd");
        // b ends and lights up: nobody moves
        let before = e.places();
        e.segs.set(&[job("a", "running"), job("b", "done"), job("c", "running"), job("d", "running")]);
        e.run(1.0);
        assert_eq!(e.places(), before);
        // b leaves: the others keep their order and glide, not jump, to wider places
        e.segs.set(&[all[0].clone(), all[2].clone(), all[3].clone()]);
        e.run(1.0 / 30.0);
        let c_at = e.places()[1].1;
        assert!(c_at < 502 && c_at > 344, "c is on its way from 502 to 344: {c_at}");
        e.run(2.0);
        assert_eq!(e.places(), vec![("a".to_string(), 24, 312), ("c".to_string(), 344, 312), ("d".to_string(), 664, 312)]);
        // a new one joins at the end
        e.segs.set(&[all[0].clone(), all[2].clone(), all[3].clone(), job("e", "running")]);
        e.run(2.0);
        assert_eq!(order(&e), "acde");
    }

    #[test]
    fn past_the_most_the_last_segment_stands_for_the_rest() {
        let jobs: Vec<Item> = (0..10).map(|i| job(&format!("j{i}"), "running")).collect();
        let mut e = Edge::new(&jobs);
        // 7 fit: six jobs, and one segment for the other four
        assert_eq!(e.places().len(), 6);
        assert_eq!(e.segs.more, 4);
        assert_eq!(e.segs.more_at, slots(1000.0, 7)[6]);
        // it is dashed: lit and dark by turns
        let x0 = e.segs.more_at.0 as usize;
        // (on the dark band: between two dashes there's no colour)
        let colour = |x: usize| e.px[((H - 1) * W + x) * 4..((H - 1) * W + x) * 4 + 3].iter().map(|&k| k as u32).max().unwrap();
        assert!(colour(x0 + 2) > 50 && colour(x0 + 9) == 0);
        // hovering it says how many, and resting on it dismisses nothing
        e.mouse = Some((e.segs.more_at.0 + 40.0, H as f64 - 4.0));
        assert!(e.run(3.0).is_empty());
        assert!(e.tag_shows());
        // enough leave: everyone has a segment again
        e.segs.set(&jobs[..7]);
        e.run(2.0);
        assert_eq!((e.places().len(), e.segs.more), (7, 0));
    }

    #[test]
    fn hovering_shows_the_tag_at_once_and_resting_a_second_dismisses_only_that_one() {
        let mut e = Edge::new(&[job("drift", "failed"), job("render", "running"), job("docs", "done")]);
        // onto the first segment: the tag is there in the very next frame
        e.mouse = Some((150.0, H as f64 - 6.0));
        assert!(e.run(1.0 / 30.0).is_empty());
        assert!(e.tag_shows());
        // resting: nothing before a second, then only that one
        assert!(e.run(0.8).is_empty(), "not before a second");
        assert_eq!(e.run(0.4), vec!["job:drift".to_string()]);
        e.run(1.0);
        assert_eq!(e.places().iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["render", "docs"]);
        // the app, a moment behind, still lists it: it stays dismissed
        e.mouse = None;
        e.segs.set(&[job("drift", "failed"), job("render", "running"), job("docs", "done")]);
        e.run(1.0);
        assert_eq!(e.places().len(), 2);
        assert!(!e.tag_shows(), "the cursor left: no tag");
        // its state changes: that's news, it's back, in its old place
        e.segs.set(&[job("drift", "running"), job("render", "running"), job("docs", "done")]);
        e.run(1.0);
        assert_eq!(e.places()[0].0, "drift");
    }

    #[test]
    fn sweeping_along_the_edge_reads_them_all_and_dismisses_none() {
        let mut e = Edge::new(&[job("a", "needs"), job("b", "failed"), job("c", "done")]);
        // 0.7 s on each, then on; and back again
        for x in [150.0, 500.0, 800.0, 500.0, 150.0] {
            e.mouse = Some((x, H as f64 - 6.0));
            // passing: the tag, and no fill yet
            e.run(0.2);
            assert!(e.tag_shows());
            assert!(e.segs.segs.iter().all(|s| s.fill == 0.0));
            assert!(e.run(0.5).is_empty());
            assert!(e.segs.segs.iter().any(|s| s.fill > 0.3), "resting on: it fills");
        }
        // moving about within one segment isn't resting either
        for step in 0..40 {
            e.mouse = Some((60.0 + step as f64 * 6.0, H as f64 - 6.0));
            assert!(e.run(0.1).is_empty());
        }
        // away from the edge: no tag, and nothing dismissed
        e.mouse = Some((150.0, 40.0));
        assert!(e.run(2.0).is_empty());
        assert!(!e.tag_shows());
        assert_eq!(e.places().len(), 3);
    }

    #[test]
    fn a_cursor_parked_where_a_segment_appears_is_not_looking_at_it() {
        let mut e = Edge::new(&[]);
        e.mouse = Some((500.0, H as f64 - 6.0));
        e.segs.set(&[job("a", "done")]);
        assert!(e.run(3.0).is_empty());
        assert!(e.tag_shows(), "but it can read it");
        // nor at news in a segment it is parked on
        let mut e = Edge::new(&[job("a", "running")]);
        e.mouse = Some((500.0, H as f64 - 6.0));
        e.run(0.5);
        e.segs.set(&[job("a", "failed")]);
        assert!(e.run(3.0).is_empty());
    }

    #[test]
    fn it_works_on_every_side() {
        for side in ["bottom", "top", "left", "right"] {
            let (w, h) = if side == "bottom" || side == "top" { (800usize, 130usize) } else { (130, 800) };
            let f = Frame { side, w: w as f64, h: h as f64 };
            let mut px = vec![0u8; w * h * 4];
            let mut segs = Segs::default();
            segs.set(&[job("a", "done"), job("b", "failed")]);
            // the cursor comes to rest on the first, 5 px in from the edge
            let resting = Some(match side {
                "bottom" => (100.0, h as f64 - 5.0),
                "top" => (100.0, 5.0),
                "left" => (5.0, 100.0),
                _ => (w as f64 - 5.0, 100.0),
            });
            let mut seen = Vec::new();
            for i in 1..=60 {
                let now = i as f64 * 1000.0 / 30.0;
                let mouse = if i > 15 { resting } else { None };
                seen.extend(segs.step(1.0 / 30.0, now, &f, mouse, true, false).seen);
                px.fill(0);
                segs.draw(&mut Canvas { px: &mut px, w, h, dpr: 1.0 }, &f, "thread", None, 0.8, 1.0, now, mouse, false);
            }
            assert_eq!(seen, vec!["job:a".to_string()], "{side}");
            // the second one's hairline lies on that side
            let at = |x: usize, y: usize| px[(y * w + x) * 4 + 3];
            let lit = match side {
                "bottom" => at(600, h - 1),
                "top" => at(600, 0),
                "left" => at(0, 600),
                _ => at(w - 1, 600),
            };
            assert!(lit > 100, "{side}: {lit}");
        }
    }
    #[test]
    fn a_running_job_has_a_glint_travelling_along_it_and_the_others_do_not() {
        let mut e = Edge::new(&[job("render", "running"), job("docs", "done")]);
        // the brightest point of the running segment (24..496), frame by frame
        let brightest = |e: &Edge| (24..496).max_by_key(|&x| e.alpha(x, H - 1)).map(|x| (x, e.alpha(x, H - 1))).unwrap();
        let (mut passes, mut last, mut dim) = (0, None::<usize>, false);
        for _ in 0..(8.0 * 30.0) as usize {
            e.run(1.0 / 30.0);
            let (x, a) = brightest(&e);
            // (its dim level, taken where the glint isn't)
            let resting = (24..496).map(|x| e.alpha(x, H - 1)).min().unwrap();
            if a as u32 > resting as u32 + 40 {
                // it only ever moves to the right; starting again at the left is a new pass
                match last {
                    Some(before) if x + 60 < before => passes += 1,
                    Some(before) => assert!(x + 3 >= before, "it went back: {before} -> {x}"),
                    None => passes += 1,
                }
                last = Some(x);
            } else {
                dim = true;
            }
            // the finished job's segment is as it was: no glint
            let done: Vec<u8> = (520..960).map(|x| e.alpha(x, H - 1)).collect();
            assert!(done.iter().max().unwrap() - done.iter().min().unwrap() < 6);
        }
        assert!((2..=4).contains(&passes), "{passes} passes in 8 s");
        assert!(dim, "and it waits between two");
        // the glint's place: in from the left, out at the right, then a wait
        assert!(glint(0.0, 472.0, 0.0).unwrap() < 0.0);
        assert!(glint(1500.0, 472.0, 0.0).unwrap() > 472.0);
        assert_eq!(glint(2000.0, 472.0, 0.0), None);
        assert_eq!(glint(3500.0, 472.0, 0.0), None);
        assert!(glint(3600.0, 472.0, 0.0).is_some(), "the next pass");
        // when the system asks for less motion it stays still, and nothing keeps drawing
        let f = Frame { side: "bottom", w: W as f64, h: H as f64 };
        let mut segs = Segs::default();
        segs.set(&[job("render", "running")]);
        // (once it has settled in: a new segment swells for a few seconds)
        for i in 1..=240 {
            segs.step(1.0 / 30.0, i as f64 * 33.3, &f, None, true, true);
        }
        let resting = segs.step(1.0 / 30.0, 8100.0, &f, None, true, true);
        assert!(!resting.busy && !resting.glint);
        // moving: it wants frames while a glint is on its way, and none for it in the wait between
        let wants: Vec<bool> = (0..120).map(|i| segs.step(1.0 / 30.0, 8133.0 + i as f64 * 33.3, &f, None, true, false)).map(|s| s.glint && !s.busy).collect();
        assert!(wants.contains(&true) && wants.contains(&false));
    }

    /// Light in the columns x0..x1 of the rows a segment may use
    fn light(e: &Edge, x0: usize, x1: usize) -> u32 {
        (H - LOW as usize..H).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| e.alpha(x, y) as u32).sum()
    }

    /// Its colour, not how covered it is: thread's dark band covers without adding light
    fn glow(e: &Edge, x0: usize, x1: usize) -> u32 {
        (H - LOW as usize..H).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| e.px[(y * W + x) * 4..(y * W + x) * 4 + 3].iter().map(|&k| k as u32).max().unwrap()).sum()
    }

    #[test]
    fn every_look_draws_each_job_low_in_its_own_span_and_colour() {
        for look in crate::edge::LOOKS {
            let e = Edge::in_look(look, &[job("a", "needs"), job("b", "failed"), job("c", "done")]);
            // (the same places in every look)
            assert_eq!(e.places(), vec![("a".to_string(), 24, 312), ("b".to_string(), 344, 312), ("c".to_string(), 664, 312)]);
            // each segment is lit all along, in its job's colour
            for (from, strongest) in [(24usize, 2usize), (344, 2), (664, 1)] {
                for part in 0..6 {
                    let x0 = from + 6 + part * 50;
                    assert!(light(&e, x0, x0 + 50) > 400, "{look}: lit from {x0}");
                }
                // premultiplied BGRA: amber and red are strongest in red, green in green
                let mut sum = [0u32; 3];
                for y in H - LOW as usize..H {
                    for x in from..from + 312 {
                        for k in 0..3 {
                            sum[k] += e.px[(y * W + x) * 4 + k] as u32;
                        }
                    }
                }
                assert!(sum[strongest] > sum[0] && sum[strongest] >= sum[1] && sum[strongest] >= sum[2], "{look}: {sum:?}");
            }
            // the gaps between them and the margins are dark
            for x in [5usize, 340, 660, 990] {
                assert!((0..H).all(|y| e.alpha(x, y) < 40), "{look}: dark at {x}");
            }
            // never thick: nothing further in than LOW
            assert!((0..H - LOW as usize).all(|y| (0..W).all(|x| e.alpha(x, y) == 0)), "{look}: low");
        }
    }

    #[test]
    fn in_every_look_the_glint_travels_the_rest_fills_and_the_fold_is_dashed() {
        for look in crate::edge::LOOKS {
            // a job at work: its light is heavier at the left, later at the right
            let mut e = Edge::in_look(look, &[job("render", "running")]);
            let (mut left, mut then_right) = (false, false);
            for _ in 0..(7.0 * 30.0) as usize {
                e.run(1.0 / 30.0);
                let (l, r) = (glow(&e, 24, 341) as f64, glow(&e, 659, 976) as f64);
                assert!(l > 0.0 && r > 0.0, "{look}: lit all along while it runs");
                left |= l > r * 1.12;
                then_right |= left && r > l * 1.12;
            }
            assert!(left && then_right, "{look}: the glint goes from left to right");

            // resting on one: it fills in white from its start, then only that one goes
            let mut e = Edge::in_look(look, &[job("a", "failed"), job("b", "done")]);
            e.mouse = Some((150.0, H as f64 - 6.0));
            assert!(e.run(0.7).is_empty());
            assert!(e.tag_shows(), "{look}: the tag");
            // (red has little blue in it; the fill is nearly white)
            let blue = |e: &Edge, x0: usize, x1: usize| (H - LOW as usize..H).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| e.px[(y * W + x) * 4]).max().unwrap();
            assert!(blue(&e, 30, 100) > 150, "{look}: filled at its start");
            assert!(blue(&e, 380, 480) < 110, "{look}: not at its end yet");
            assert_eq!(e.run(0.5), vec!["job:a".to_string()], "{look}");
            assert_eq!(e.places().len(), 1);

            // more jobs than fit: the last segment, dashed, is lighter than a job's
            let jobs: Vec<Item> = (0..9).map(|i| job(&format!("j{i}"), "failed")).collect();
            let e = Edge::in_look(look, &jobs);
            assert_eq!(e.places().len(), 6);
            let (a_job, more) = (glow(&e, 30, 140), glow(&e, 30 + 6 * 136, 140 + 6 * 136));
            assert!(more > 0 && more * 3 < a_job * 2, "{look}: {more} against {a_job}");
        }
    }
}
