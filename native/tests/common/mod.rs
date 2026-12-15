//! What the hover and reaction tests share: a wallpaper run headless on a
//! simulated clock, the spot that answers for a waiting app, and how two
//! frames differ.
#![allow(dead_code)]

use afterglow_native::apps::{Apps, Reaction};
use afterglow_native::headless::{FORMAT, Headless};
use afterglow_native::scenes::{self, Look, Opts, Target};

pub const W: u32 = 480;
pub const H: u32 = 270;
/// frames a second of the simulated clock
pub const FPS: f64 = 20.0;

/// A graphics device, or None (the test then says it skipped)
pub fn device() -> Option<Headless> {
    match Headless::new() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

/// The wallpapers to test: all of them, or the ones AFTERGLOW_SCENE names
/// (one name, or several with commas between them: CI names a short list)
pub fn scenes_to_test() -> Vec<&'static scenes::Scene> {
    let Ok(only) = std::env::var("AFTERGLOW_SCENE") else {
        return scenes::ALL.iter().collect();
    };
    let names: Vec<&str> = only.split(',').map(str::trim).collect();
    for name in &names {
        // a misspelt name would quietly test less
        assert!(scenes::ALL.iter().any(|s| s.name == *name), "AFTERGLOW_SCENE names no wallpaper: {name}");
    }
    scenes::ALL.iter().filter(|s| names.contains(&s.name)).collect()
}

/// Options that keep a run repeatable: the big jelly's hue is random otherwise,
/// and the jellies' dice are clock-seeded unless given a seed
pub fn opts_for(scene: &scenes::Scene) -> Opts {
    let mut o = Opts::new();
    if scene.name.contains("jellyfish") {
        o.insert("seed".into(), "1".into());
    }
    if scene.name == "big-jellyfish" {
        o.insert("hue".into(), "2".into());
    }
    if scene.name == "dashboard" {
        // the made-up machine, not this computer, so runs are the same everywhere
        o.insert("data".into(), "demo".into());
    }
    o
}

/// Run `scene` from 0 s at FPS: the reactions in `script` arrive at their
/// times; returns the frames at each of `at` (seconds, rising), RGBA
pub fn run(h: &Headless, scene: &scenes::Scene, script: &[(f64, Reaction)], at: &[f64], cursor: Option<(f32, f32)>) -> Vec<Vec<u8>> {
    // the clocks read a frozen now (test-only), so two runs are the same
    afterglow_native::scenes::clocktime::freeze(Some(afterglow_native::scenes::clocktime::reference_moment()));
    let gpu = h.gpu();
    let mut painter = (scene.make)(&gpu, Target { format: FORMAT, px_w: W, px_h: H, dpr: 1.0 }, &opts_for(scene));
    let picture = h.picture(W, H);
    let mut apps = Apps::default();
    let (mut next, mut out) = (0, Vec::new());
    let last = at.iter().copied().fold(0.0, f64::max);
    let mut k = 0u32;
    loop {
        let now = k as f64 / FPS;
        if now > last + 1e-9 {
            break;
        }
        for (when, r) in script {
            if *when <= now && *when > now - 1.0 / FPS + 1e-9 {
                apps.on(r.clone(), now);
            }
        }
        apps.tidy(now);
        painter.paint(&gpu, &picture.view, &Look { t: now + 20.0, now, apps: &apps, cursor });
        if at.iter().any(|a| (a - now).abs() < 0.5 / FPS) {
            out.push(h.read(&picture));
            next += 1;
        } else if k % 100 == 0 {
            h.settle();
        }
        k += 1;
    }
    assert_eq!(next, at.len(), "every frame asked for was drawn");
    out
}

/// Where the cursor is on a waiting app at `now`: the hit nearest the middle
/// of every probe (every `step` px) that answers for it
pub fn find(h: &Headless, scene: &scenes::Scene, apps: &Apps, now: f64, (w, hh): (u32, u32), step: u32) -> Option<(f32, f32)> {
    let gpu = h.gpu();
    let mut painter = (scene.make)(&gpu, Target { format: FORMAT, px_w: w, px_h: hh, dpr: 1.0 }, &opts_for(scene));
    let picture = h.picture(w, hh);
    let mut hits = Vec::new();
    let mut n = 0;
    for y in (step / 2..hh).step_by(step as usize) {
        for x in (step / 2..w).step_by(step as usize) {
            let cursor = Some((x as f32, y as f32));
            if painter.paint(&gpu, &picture.view, &Look { t: now + 20.0, now, apps, cursor }).is_some() {
                hits.push((x as f32, y as f32));
            }
            n += 1;
            if n % 200 == 0 {
                h.settle();
            }
        }
    }
    h.settle();
    if hits.is_empty() {
        return None;
    }
    let (mx, my) = hits.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let m = (mx / hits.len() as f32, my / hits.len() as f32);
    hits.into_iter().min_by(|a, b| (a.0 - m.0).hypot(a.1 - m.1).total_cmp(&(b.0 - m.0).hypot(b.1 - m.1)))
}

/// How one frame differs from another
#[derive(Debug, Clone, Copy)]
pub struct Diff {
    /// mean |a - b| over every pixel and channel, 0-255
    pub size: f64,
    /// what `a` adds over `b`, summed per channel (r, g, b)
    pub added: [f64; 3],
    /// the middle of the change, weighted by it (px)
    pub at: (f64, f64),
    /// how much lighter `a` is than `b`: mean of (r+g+b)/3, signed
    pub light: f64,
}

pub fn diff(a: &[u8], b: &[u8]) -> Diff {
    let (mut size, mut added, mut wx, mut wy, mut wsum, mut light) = (0.0, [0.0; 3], 0.0, 0.0, 0.0, 0.0);
    for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
        let mut here = 0.0;
        for c in 0..3 {
            let d = p[c] as f64 - q[c] as f64;
            size += d.abs();
            here += d.abs();
            light += d / 3.0;
            if d > 0.0 {
                added[c] += d;
            }
        }
        if here > 0.0 {
            let (x, y) = ((i as u32 % W) as f64, (i as u32 / W) as f64);
            wx += x * here;
            wy += y * here;
            wsum += here;
        }
    }
    let n = (a.len() / 4) as f64;
    Diff { size: size / (n * 3.0), added, at: if wsum > 0.0 { (wx / wsum, wy / wsum) } else { (-1.0, -1.0) }, light: light / n }
}

/// Which channel `added` leans to most: 0 red, 1 green, 2 blue
pub fn leans(d: &Diff) -> usize {
    (0..3).max_by(|a, b| d.added[*a].total_cmp(&d.added[*b])).unwrap()
}

/// Keeps a test's problems and its known failures apart
pub struct Problems {
    pub list: Vec<String>,
    pub known: &'static [(&'static str, &'static str)],
    pub seen_known: Vec<String>,
}

impl Problems {
    pub fn new(known: &'static [(&'static str, &'static str)]) -> Problems {
        Problems { list: Vec::new(), known, seen_known: Vec::new() }
    }
    pub fn add(&mut self, scene: &str, what: String) {
        match self.known.iter().find(|k| k.0 == scene) {
            Some(k) => {
                println!("known: {scene}: {what} ({})", k.1);
                self.seen_known.push(scene.into());
            }
            None => self.list.push(format!("{scene}: {what}")),
        }
    }
    /// Fails with every problem; a known failure that no longer fails is one too
    pub fn check(mut self) {
        if std::env::var("AFTERGLOW_SCENE").is_err() {
            for (name, why) in self.known {
                if !self.seen_known.iter().any(|s| s == name) {
                    self.list.push(format!("{name} now passes: take it off the known list ({why})"));
                }
            }
        }
        assert!(self.list.is_empty(), "\n{}", self.list.join("\n"));
    }
}
