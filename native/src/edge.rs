//! The edge light (src-tauri/src/edge.rs decides when and where): what's
//! waiting, as thin segments along one side of a see-through strip, one per
//! thing waiting (edgejobs.rs draws them): jobs from the left, oldest first,
//! then apps, after a wider gap. Each in the chosen look, with a tag at the
//! cursor. Settings' previews draw the same with src/wallpapers/edgelight.js.
//!
//! Platform-neutral: it draws into a premultiplied BGRA buffer (what a
//! layered window on Windows takes as it is). The strip windows themselves
//! are `strips` (strips.rs on Windows).
//!
//!   let mut l = Lights::new(still)
//!   l.set(look, now)         everything waiting, the look, shown or not
//!   l.pop(source, now)       something new: its segment swells
//!   l.cursor(at, now)        CSS px within the strip (None: not here)
//!   l.due()                  when the next frame is wanted (None: nothing moves)
//!   l.frame(now, &mut c)     draws; returns what was rested on long enough (seen)
//!
//! `now` is in milliseconds from any fixed start (the web's performance.now()).

pub(crate) const RAMP: &[u8] = b" .:-=+*#%@";
/// Frame intervals, ms: moving, and only breathing (the web's 30 and 12 fps)
const BUSY_MS: f64 = 1000.0 / 30.0;
const CALM_MS: f64 = 1000.0 / 12.0;
/// How far in from the edge the cursor can show something (a segment's
/// reach and its tag), CSS px
const BAND: f64 = 64.0;
/// and while a running job's glint travels (edgejobs.rs): soft and slow, so 15 fps
const GLINT_MS: f64 = 1000.0 / 15.0;
/// The glyphs look's font size, CSS px
const GLYPH_PX: f32 = 11.0;

pub const LOOKS: &[&str] = &["thread", "glyphs", "embers", "tide"];

/// Something waiting
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub source: String,
    pub colour: [u8; 3],
    /// jobs: "running", "needs", "failed", "done"; apps: ""
    pub kind: String,
    /// what the tag at the cursor calls it
    pub name: String,
}

/// What a strip is told, every second or so
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub items: Vec<Item>,
    pub shown: bool,
    pub look: String,
    pub side: String,
    pub strength: String,
}

impl Default for Look {
    fn default() -> Self {
        Look { items: Vec::new(), shown: false, look: "thread".into(), side: "bottom".into(), strength: "soft".into() }
    }
}

/// A premultiplied BGRA picture, `w` x `h` physical px; `dpr` physical px per CSS px
pub struct Canvas<'a> {
    pub px: &'a mut [u8],
    pub w: usize,
    pub h: usize,
    pub dpr: f64,
}

pub struct Lights {
    cfg: Look,
    /// the segments
    segs: crate::edgejobs::Segs,
    /// CSS px, set by each frame
    w: f64,
    h: f64,
    mouse: Option<(f64, f64)>,
    shown: f64,
    last: f64,
    /// the next frame, ms
    next: Option<f64>,
    on: bool,
    /// the system asks for less motion
    still: bool,
    glyphs: Option<Glyphs>,
    /// What the last frame drew (physical px, x0 y0 x1 y1): only that much
    /// is cleared and handed to the window
    last_box: [usize; 4],
    dirty: [usize; 4],
    size: (usize, usize),
}

const EMPTY: [usize; 4] = [usize::MAX, usize::MAX, 0, 0];

fn union(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

impl Lights {
    pub fn new(still: bool) -> Lights {
        Lights { cfg: Look::default(), segs: Default::default(), w: 0.0, h: 0.0, mouse: None, shown: 0.0, last: 0.0, next: None, on: true, still, glyphs: None, last_box: EMPTY, dirty: EMPTY, size: (0, 0) }
    }

    /// When the next frame is wanted, ms (None: nothing to draw until told something)
    pub fn due(&self) -> Option<f64> {
        self.next
    }

    /// The part of the picture the last frame changed (x0, y0, x1, y1 physical px), if any
    pub fn dirty(&self) -> Option<[usize; 4]> {
        let d = self.dirty;
        (d[0] < d[2] && d[1] < d[3]).then_some(d)
    }

    /// Nothing drawn now, and nothing will be until told something: the window can hide
    pub fn faded(&self) -> bool {
        self.next.is_none() && !self.cfg.shown && self.shown < 0.01
    }

    fn power(&self) -> f64 {
        match self.cfg.strength.as_str() {
            "faint" => 0.5,
            "clear" => 1.2,
            _ => 0.8,
        }
    }

    pub fn set(&mut self, next: Look, now: f64) {
        self.cfg = next;
        // jobs first, then apps (each in the order given)
        let (mut all, apps): (Vec<Item>, Vec<Item>) = self.cfg.items.iter().cloned().partition(|i| !i.kind.is_empty());
        all.extend(apps);
        self.segs.set(&all);
        self.kick(now);
    }

    pub fn pop(&mut self, source: &str, now: f64) {
        self.segs.pop(source);
        self.kick(now);
    }

    pub fn cursor(&mut self, at: Option<(f64, f64)>, now: f64) {
        // (also when it leaves: what it lit, a tag, is drawn out)
        let here = at.is_some() || self.mouse.is_some();
        // by the edge, now or just before: a tag may come or go. Further in,
        // a cursor moving about doesn't cut short the wait between two glints.
        let close = at.is_some_and(|p| self.inward(p) < BAND) || self.mouse.is_some_and(|p| self.inward(p) < BAND);
        self.mouse = at;
        if here && self.shown > 0.01 && (close || self.next.is_none()) {
            self.kick(now);
        }
    }

    /// Stop drawing altogether, or start again
    pub fn running(&mut self, yes: bool, now: f64) {
        self.on = yes;
        if yes {
            self.kick(now);
        }
    }

    /// How far in from the edge a point of the strip is (CSS px)
    fn inward(&self, (x, y): (f64, f64)) -> f64 {
        match self.cfg.side.as_str() {
            "bottom" => self.h - y,
            "top" => y,
            "left" => x,
            _ => self.w - x,
        }
    }

    /// Something changed: draw now. A frame that's due soon anyway is left
    /// where it is; the long wait between two glints is cut short (a tag
    /// shows at once, a job's new state doesn't wait for the next glint).
    fn kick(&mut self, now: f64) {
        if !self.on {
            return;
        }
        match self.next {
            Some(due) if due <= now + CALM_MS => return,
            Some(_) => {}
            None => self.last = now,
        }
        self.next = Some(now);
    }

    /// One frame: moves the segments on to `now` and draws them. Returns the
    /// sources rested on long enough to count as seen.
    pub fn frame(&mut self, now: f64, c: &mut Canvas) -> Vec<String> {
        self.next = None;
        let dt = ((now - self.last) / 1000.0).min(0.25);
        self.last = now;
        self.w = c.w as f64 / c.dpr;
        self.h = c.h as f64 / c.dpr;
        let target = if self.cfg.shown { 1.0 } else { 0.0 };
        self.shown += (target - self.shown) * (dt * 4.0).min(1.0);
        let (power, still, shown, mouse, showing) = (self.power(), self.still, self.shown, self.mouse, self.cfg.shown);
        // where the segments are, what the cursor rests on
        let side = self.cfg.side.clone();
        let edge = crate::edgejobs::Frame { side: &side, w: self.w, h: self.h };
        let mut step = self.segs.step(dt, now, &edge, mouse, showing, still);
        let seen = std::mem::take(&mut step.seen);
        let mut busy = step.busy;

        // clear what the last frame drew (all of it, the first time)
        if self.size != (c.w, c.h) {
            c.px.fill(0);
            self.size = (c.w, c.h);
            self.last_box = [0, 0, c.w, c.h];
        } else if self.last_box[0] < self.last_box[2] {
            let [x0, y0, x1, y1] = self.last_box;
            for row in y0..y1 {
                c.px[(row * c.w + x0) * 4..(row * c.w + x1) * 4].fill(0);
            }
        }
        // the segments in the look, and the tag at the cursor
        if self.cfg.look == "glyphs" && self.glyphs.as_ref().is_none_or(|g| g.dpr != c.dpr) {
            self.glyphs = Some(Glyphs::new(c.dpr));
        }
        let drawn = self.segs.draw(c, &edge, &self.cfg.look, self.glyphs.as_ref(), shown * power, shown, now, mouse, still);
        self.dirty = union(self.last_box, drawn);
        self.last_box = drawn;

        // nothing to see: stop until something changes
        if !self.on || (!self.cfg.shown && self.shown < 0.01) || (self.segs.is_empty() && self.cfg.items.is_empty()) {
            return seen;
        }
        busy |= (self.shown - target).abs() > 0.03;
        if still && !busy {
            return seen;
        }
        // only jobs at work on the edge, between two glints: nothing moves
        // until the next one sets off
        let waits = !busy && !step.glint && !step.alive;
        self.next = if waits { step.wake } else { Some(now + if busy { BUSY_MS } else if step.glint { GLINT_MS } else { CALM_MS }) };
        seen
    }
}

// Mostly white, a touch of the light's colour: the bright core
pub(crate) fn white(c: [f64; 3]) -> [f64; 3] {
    c.map(|k| k + (255.0 - k) * 0.85)
}

/// The glyphs look's characters, JetBrains Mono at 11 CSS px
pub(crate) struct Glyphs {
    dpr: f64,
    /// per RAMP character: coverage, its size, and where it sits from the
    /// pen (left, from the baseline up to its top)
    masks: Vec<(Vec<u8>, usize, usize, i32, i32)>,
    advance: f32,
    /// from the middle of the em box down to the baseline, px
    middle: f32,
    /// Chrome's text contrast: coverage after the ink's weight (gpu.rs INK)
    cover: crate::cpu::glyphs::Cover,
}

impl Glyphs {
    pub(crate) fn new(dpr: f64) -> Glyphs {
        let font = fontdue::Font::from_bytes(crate::gpu::FONT_REGULAR, fontdue::FontSettings::default()).expect("the bundled font");
        let size = GLYPH_PX * dpr as f32;
        let masks = RAMP
            .iter()
            .map(|&ch| {
                let (m, bitmap) = font.rasterize(ch as char, size);
                (bitmap, m.width, m.height, m.xmin, m.ymin + m.height as i32)
            })
            .collect();
        let advance = font.metrics('@', size).advance_width;
        let line = font.horizontal_line_metrics(size).expect("the font's line metrics");
        // the canvas's textBaseline "middle": halfway up the em box, which
        // is the font's ascent and descent scaled to add up to the font size
        let over = size * line.ascent / (line.ascent - line.descent);
        let middle = over - size / 2.0;
        Glyphs { dpr, masks, advance, middle, cover: crate::cpu::glyphs::Cover::new(*crate::gpu::INK) }
    }

    /// `ch` centred on (x, y) CSS px, drawn over what's there (source-over)
    pub(crate) fn draw(&self, c: &mut Canvas, ch: u8, x: f64, y: f64, ink: [f64; 3], alpha: f64) {
        let Some(k) = RAMP.iter().position(|&g| g == ch) else { return };
        let (mask, w, h, left, top) = &self.masks[k];
        let pen_x = (x * self.dpr) as f32 - self.advance / 2.0;
        let base_y = (y * self.dpr) as f32 + self.middle;
        // across: placed to a quarter px, as Chrome does (each column shared
        // with its neighbour); down: on whole px
        let at = pen_x + *left as f32;
        let gx = at.floor() as i32;
        let f = ((at - at.floor()) * 4.0).round() / 4.0;
        let gy = (base_y - *top as f32).round() as i32;
        let level = crate::cpu::glyphs::level_u8(ink[0] as u8, ink[1] as u8, ink[2] as u8);
        for row in 0..*h {
            let py = gy + row as i32;
            if py < 0 || py >= c.h as i32 {
                continue;
            }
            for col in 0..=*w {
                let px = gx + col as i32;
                if px < 0 || px >= c.w as i32 {
                    continue;
                }
                let here = if col < *w { mask[row * w + col] as f32 } else { 0.0 };
                let before = if col > 0 { mask[row * w + col - 1] as f32 } else { 0.0 };
                let raw = (here * (1.0 - f) + before * f).round() as u8;
                let cover = self.cover.get(level, raw) as f64 / 255.0;
                if cover <= 0.0 {
                    continue;
                }
                let sa = alpha * cover;
                let i = (py as usize * c.w + px as usize) * 4;
                let p = &mut c.px[i..i + 4];
                let src = [ink[2] * sa, ink[1] * sa, ink[0] * sa, 255.0 * sa];
                for q in 0..4 {
                    p[q] = (src[q] + p[q] as f64 * (1.0 - sa) + 0.5).min(255.0) as u8;
                }
            }
        }
    }
}

/// A strip's picture as straight (not premultiplied) RGBA, for stills and tests
pub fn unpremultiplied(bgra: &[u8]) -> Vec<u8> {
    bgra.chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as f64;
            let un = |v: u8| if a > 0.0 { (v as f64 * 255.0 / a).round().min(255.0) as u8 } else { 0 };
            [un(p[2]), un(p[1]), un(p[0]), p[3]]
        })
        .collect()
}

/// A strip's picture laid over a flat background colour, as RGB
pub fn over(bgra: &[u8], under: [u8; 3]) -> Vec<u8> {
    bgra.chunks_exact(4)
        .flat_map(|p| {
            let rest = 1.0 - p[3] as f64 / 255.0;
            let mix = |v: u8, u: u8| (v as f64 + u as f64 * rest).round().min(255.0) as u8;
            [mix(p[2], under[0]), mix(p[1], under[1]), mix(p[0], under[2])]
        })
        .collect()
}


/// The moment the side-by-side pictures show (scripts/edge-compare.js plays
/// the same on the web version): three apps waiting from 0 ms, the second
/// one popping at 1000 ms, frames at 30 fps, the picture at `at` ms.
/// Returns the strip's premultiplied BGRA.
pub fn sample_still(look: &str, side: &str, w: usize, h: usize, dpr: f64, at: f64) -> Vec<u8> {
    let items = [("a", [37, 211, 102]), ("b", [224, 30, 90]), ("c", [66, 133, 244])]
        .iter()
        .map(|(s, c)| Item { source: s.to_string(), colour: *c, kind: String::new(), name: String::new() })
        .collect();
    let mut px = vec![0u8; w * h * 4];
    let mut l = Lights::new(false);
    l.set(Look { items, shown: true, look: look.into(), side: side.into(), strength: "soft".into() }, 0.0);
    let mut popped = false;
    let mut i = 0;
    loop {
        let t = i as f64 * 1000.0 / 30.0;
        if t > at + 0.001 {
            break;
        }
        if !popped && t >= 1000.0 {
            l.pop("b", t);
            popped = true;
        }
        if l.due().is_some() {
            l.frame(t, &mut Canvas { px: &mut px, w, h, dpr });
        }
        i += 1;
    }
    px
}

/// The same with jobs: four at once (one failed, one at work, one that needs
/// you, one done) and two apps after them, frames at 30 fps, the picture at
/// `at` ms. `rest`: the cursor comes to rest there (CSS px in the strip)
/// 700 ms before the picture.
pub fn sample_jobs_still(look: &str, side: &str, w: usize, h: usize, dpr: f64, at: f64, rest: Option<(f64, f64)>) -> Vec<u8> {
    let items = [("drift", "failed", [0xff, 0x46, 0x3c]), ("render", "running", [0xbe, 0xe1, 0xff]), ("notes", "needs", [0xff, 0xb4, 0x32]), ("build", "done", [0x33, 0xff, 0x99])]
        .iter()
        .map(|(name, kind, colour)| Item { source: format!("job:{name}"), colour: *colour, kind: kind.to_string(), name: name.to_string() })
        .chain([("WhatsApp", [37, 211, 102]), ("Discord", [88, 101, 242])].iter().map(|(name, colour)| Item { source: name.to_lowercase(), colour: *colour, kind: String::new(), name: name.to_string() }))
        .collect();
    let mut px = vec![0u8; w * h * 4];
    let mut l = Lights::new(false);
    l.set(Look { items, shown: true, look: look.into(), side: side.into(), strength: "soft".into() }, 0.0);
    let mut i = 0;
    loop {
        let t = i as f64 * 1000.0 / 30.0;
        if t > at + 0.001 {
            break;
        }
        if t >= at - 700.0 {
            l.cursor(rest, t);
        }
        if l.due().is_some_and(|d| d <= t + 1.0) {
            l.frame(t, &mut Canvas { px: &mut px, w, h, dpr });
        }
        i += 1;
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(s: &str, kind: &str) -> Item {
        Item { source: s.into(), colour: [37, 211, 102], kind: kind.into(), name: s.into() }
    }
    fn look(items: Vec<Item>, shown: bool, which: &str) -> Look {
        Look { items, shown, look: which.into(), ..Look::default() }
    }

    /// Runs frames at 30 fps from `from` to `to` ms; returns what was seen
    fn run(l: &mut Lights, from: f64, to: f64, px: &mut Vec<u8>, w: usize, h: usize) -> Vec<String> {
        let mut seen = Vec::new();
        let mut t = from;
        while t <= to {
            if l.due().is_some() {
                seen.extend(l.frame(t, &mut Canvas { px, w, h, dpr: 1.0 }));
            }
            t += 1000.0 / 30.0;
        }
        seen
    }

    #[test]
    fn every_look_draws_light_at_its_side() {
        for which in LOOKS {
            for side in ["bottom", "top", "left", "right"] {
                let (w, h) = if side == "bottom" || side == "top" { (800, 130) } else { (130, 800) };
                let mut px = vec![0u8; w * h * 4];
                let mut l = Lights::new(false);
                l.set(Look { side: side.into(), ..look(vec![item("a", "")], true, which) }, 0.0);
                run(&mut l, 0.0, 2000.0, &mut px, w, h);
                // the most light is at the chosen side, in the middle of it:
                // the brightest alpha within 20 px of each side, over the middle fifth
                let alpha = |x: usize, y: usize| px[(y * w + x) * 4 + 3] as u32;
                let band = |near_x: bool, from: usize| -> u32 {
                    let mut most = 0;
                    for a in 0..20 {
                        for b in 0..(if near_x { h } else { w }) / 5 {
                            let (x, y) = if near_x { (from.abs_diff(a), (h * 2) / 5 + b) } else { ((w * 2) / 5 + b, from.abs_diff(a)) };
                            most = most.max(alpha(x, y));
                        }
                    }
                    most
                };
                let (near, far) = match side {
                    "bottom" => (band(false, h - 1), band(false, 0)),
                    "top" => (band(false, 0), band(false, h - 1)),
                    "left" => (band(true, 0), band(true, w - 1)),
                    _ => (band(true, w - 1), band(true, 0)),
                };
                assert!(near > 20 && near > far, "{which} at {side}: {near} near, {far} far");
            }
        }
    }

    #[test]
    fn resting_on_an_apps_segment_marks_it_seen_but_a_parked_cursor_does_not() {
        let (w, h) = (800, 130);
        let mut px = vec![0u8; w * h * 4];
        // parked on the spot before it came: never seen
        let mut l = Lights::new(true);
        l.cursor(Some((400.0, 128.0)), 0.0);
        l.set(look(vec![item("a", "")], true, "thread"), 0.0);
        assert!(run(&mut l, 0.0, 3000.0, &mut px, w, h).is_empty());
        // moved off and back on: seen after a second of resting
        l.cursor(Some((100.0, 10.0)), 3000.0);
        run(&mut l, 3000.0, 3100.0, &mut px, w, h);
        l.cursor(Some((400.0, 128.0)), 3100.0);
        l.set(look(vec![item("a", "")], true, "thread"), 3100.0);
        assert!(run(&mut l, 3100.0, 3900.0, &mut px, w, h).is_empty(), "not before a second");
        assert_eq!(run(&mut l, 3900.0, 4500.0, &mut px, w, h), vec!["a".to_string()]);
    }

    #[test]
    fn it_stops_drawing_when_hidden_and_faded() {
        let (w, h) = (400, 130);
        let mut px = vec![0u8; w * h * 4];
        let mut l = Lights::new(false);
        l.set(look(vec![item("a", "")], true, "embers"), 0.0);
        run(&mut l, 0.0, 1000.0, &mut px, w, h);
        assert!(l.due().is_some());
        l.set(look(vec![item("a", "")], false, "embers"), 1000.0);
        run(&mut l, 1000.0, 3000.0, &mut px, w, h);
        assert!(l.faded());
        assert!(px.chunks(4).all(|p| p[3] < 8), "faded out");
    }

    #[test]
    fn apps_come_after_the_jobs_whatever_order_they_are_given_in() {
        let (w, h) = (1000, 130);
        let mut px = vec![0u8; w * h * 4];
        let mut l = Lights::new(true);
        l.set(look(vec![item("app", ""), item("job:a", "needs"), item("job:b", "done")], true, "thread"), 0.0);
        run(&mut l, 0.0, 500.0, &mut px, w, h);
        assert_eq!(l.segs.order(), ["job:a", "job:b", "app"]);
    }

    #[test]
    fn jobs_at_work_ask_for_no_frames_between_two_glints() {
        let job = |name: &str, kind: &str| Item { source: format!("job:{name}"), colour: [190, 225, 255], kind: kind.into(), name: name.into() };
        // the gaps between frames over 9 s, drawing exactly when asked to
        let gaps = |items: Vec<Item>, which: &str| {
            let (w, h) = (1000usize, 130usize);
            let mut px = vec![0u8; w * h * 4];
            let mut l = Lights::new(false);
            l.set(look(items, true, which), 0.0);
            let (mut t, mut gaps) = (0.0, Vec::new());
            while let Some(due) = l.due() {
                if due > 15000.0 {
                    break;
                }
                // (once it has settled in: a new segment swells for some seconds)
                if due > 6000.0 {
                    gaps.push(due - t);
                }
                t = due;
                l.frame(t, &mut Canvas { px: &mut px, w, h, dpr: 1.0 });
            }
            gaps
        };
        for which in LOOKS {
            let at_work = gaps(vec![job("render", "running")], which);
            assert!(at_work.iter().any(|&g| g > 1900.0), "{which}: it waits out the time between two glints");
            assert!(at_work.iter().filter(|&&g| g < 100.0).count() > 20, "{which}: and draws while one travels");
            // (a glint is drawn at 15 fps; one wait of 2 s saves 30 of those)
            assert!(at_work.len() <= 9 * 15 - 25, "{which}: {} frames in 9 s", at_work.len());
            // a lit one breathes: frames all the while
            let lit = gaps(vec![job("render", "running"), job("drift", "failed")], which);
            assert!(lit.iter().all(|&g| g < 100.0), "{which}");
        }
    }

    /// Between two glints nothing is drawn for 2 s: a cursor that comes to the
    /// edge, or a job's new state, must not wait that out
    #[test]
    fn the_wait_between_glints_ends_when_something_changes() {
        let job = |kind: &str| Item { source: "job:render".into(), colour: [190, 225, 255], kind: kind.into(), name: "render".into() };
        let (w, h) = (1000usize, 130usize);
        let mut px = vec![0u8; w * h * 4];
        let mut l = Lights::new(false);
        l.set(look(vec![job("running")], true, "thread"), 0.0);
        // draw as asked until it waits out a rest between glints
        let mut t = 0.0;
        let mut rest = |l: &mut Lights, px: &mut Vec<u8>, from: f64| loop {
            let due = l.due().unwrap();
            if due - t > 1500.0 && t > from + 6000.0 {
                return t;
            }
            t = due;
            l.frame(t, &mut Canvas { px, w, h, dpr: 1.0 });
        };
        let at = rest(&mut l, &mut px, 0.0);
        // a cursor moving about far from the edge: still waiting
        l.cursor(Some((500.0, 20.0)), at + 50.0);
        assert!(l.due().unwrap() > at + 1500.0);
        // onto the segment: a frame at once (its tag)
        l.cursor(Some((500.0, 126.0)), at + 100.0);
        assert!(l.due().unwrap() <= at + 100.0);
        l.cursor(None, at + 120.0);
        let at = rest(&mut l, &mut px, at);
        // the job fails: shown at once
        l.set(look(vec![job("failed")], true, "thread"), at + 50.0);
        assert!(l.due().unwrap() <= at + 50.0);
    }
}
