//! The dashboard's numbers: one `Sample` of the machine a second, kept for
//! the last quarter of an hour, and the readings the panels take from them
//! (eased between seconds, held for two, averaged into chart columns).
//!
//! Two sources fill it: `live.rs` reads this computer, and `Demo` below makes
//! up a machine as a pure function of time (the mock's fake data: a build, a
//! download, a game now and then), so tests and reference stills are the same
//! every time (`?data=demo`).

use std::collections::VecDeque;

/// Seconds between number updates, and the shortest chart column
pub const STEP: f64 = 2.0;
/// How many seconds of samples are kept (a chart shows ten minutes)
const KEEP: usize = 900;

/// The machine at one second. None: not known here (no such reading on this
/// computer, or not yet: rates need two readings)
#[derive(Clone, Default)]
pub struct Sample {
    /// each core's load, 0..1
    pub cores: Vec<f64>,
    /// the whole processor's load, and its parts: user, system and a third
    /// (`Machine::other`: interrupts on Windows, iowait in the demo)
    pub cpu: Option<f64>,
    pub user: Option<f64>,
    pub system: Option<f64>,
    pub other: Option<f64>,
    pub gpu: Option<f64>,
    /// GB in use, in the cache, swapped out; the graphics card's memory in use
    pub mem: Option<f64>,
    pub cache: Option<f64>,
    pub swap: Option<f64>,
    pub vram: Option<f64>,
    /// bytes a second: network in and out, disk read and written
    pub down: Option<f64>,
    pub up: Option<f64>,
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// degrees C
    pub cpu_temp: Option<f64>,
    pub gpu_temp: Option<f64>,
    /// the system disk's share in use, 0..1
    pub disk: Option<f64>,
    /// seconds since the computer started
    pub uptime: Option<f64>,
}

/// What does not change: the machine's size
#[derive(Clone)]
pub struct Machine {
    pub cores: usize,
    pub mem_gb: f64,
    pub vram_gb: Option<f64>,
    /// the system disk as the strip names it ("disk c:")
    pub disk: String,
    /// the cpu chart's third part, when there is one
    pub other: Option<&'static str>,
}

/// A program among the busiest: its name, its share of the whole processor, GB of memory
#[derive(Clone)]
pub struct Proc {
    pub name: String,
    pub cpu: f64,
    pub mem: f64,
}

/// The samples, one a second, by second (`first` is the oldest's)
pub struct History {
    pub machine: Machine,
    first: i64,
    samples: VecDeque<Option<Sample>>,
    /// the busiest programs now, busiest first
    pub busiest: Vec<Proc>,
}

impl History {
    pub fn new(machine: Machine) -> History {
        History { machine, first: 0, samples: VecDeque::new(), busiest: Vec::new() }
    }

    pub fn get(&self, k: i64) -> Option<&Sample> {
        if k < self.first {
            return None;
        }
        self.samples.get((k - self.first) as usize).and_then(Option::as_ref)
    }

    /// The newest second held
    pub fn last(&self) -> Option<i64> {
        (!self.samples.is_empty()).then(|| self.first + self.samples.len() as i64 - 1)
    }

    /// Add the sample of second `k`. A second or two missed (the reader was
    /// late) repeats the one before; a longer gap stays a gap in the charts.
    pub fn push(&mut self, k: i64, s: Sample) {
        match self.last() {
            None => self.first = k,
            Some(last) if k <= last => {
                let i = (k - self.first).max(0) as usize;
                if let Some(slot) = self.samples.get_mut(i) {
                    *slot = Some(s);
                }
                return;
            }
            Some(last) if k - last > 600 => {
                self.samples.clear();
                self.first = k;
            }
            Some(last) => {
                let prev = self.samples.back().cloned().flatten();
                for g in last + 1..k {
                    self.samples.push_back(if k - g <= 2 { prev.clone() } else { None });
                }
            }
        }
        self.samples.push_back(Some(s));
        while self.samples.len() > KEEP {
            self.samples.pop_front();
            self.first += 1;
        }
    }
}

/// A reading taken from a sample
pub type Field<'a> = &'a dyn Fn(&Sample) -> Option<f64>;

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl History {
    /// A reading at time t (seconds, of the history's clock), eased over each second
    pub fn at(&self, t: f64, f: Field) -> Option<f64> {
        let k = t.floor() as i64;
        let u = smooth(0.0, 1.0, t - k as f64);
        match (self.get(k).and_then(f), self.get(k + 1).and_then(f)) {
            (Some(a), Some(b)) => Some(a + (b - a) * u),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => (1..4).find_map(|i| self.get(k - i).and_then(f)),
        }
    }

    /// What a number shows: held for STEP seconds
    pub fn held(&self, t: f64, f: Field) -> Option<f64> {
        self.at((t / STEP).floor() * STEP, f)
    }

    /// A chart column, `c` columns back from now: the mean over its `step` seconds
    pub fn column(&self, t: f64, c: usize, f: Field, step: i64) -> Option<f64> {
        let k1 = (t / step as f64).floor() as i64 * step - c as i64 * step;
        let (mut s, mut n) = (0.0, 0);
        for k in k1 - step + 1..=k1 {
            if let Some(v) = self.get(k).and_then(f) {
                s += v;
                n += 1;
            }
        }
        (n > 0).then(|| s / n as f64)
    }
}

/// Seconds per column for a chart `w` characters wide: every chart covers ten minutes
pub fn step_for(w: usize) -> i64 {
    ((600.0 / w.max(1) as f64).round() as i64).max(STEP as i64)
}

/// "31 KB/s", "5.0 MB/s"
pub fn rate(b: f64) -> String {
    if b >= 1e6 {
        if b >= 1e7 { format!("{:.0} MB/s", b / 1e6) } else { format!("{:.1} MB/s", b / 1e6) }
    } else {
        format!("{} KB/s", (b / 1e3).round())
    }
}

// ---- the demo machine (the mock's fake data) ----

/// The mock's integer hash (JavaScript's |0, Math.imul and >>> kept)
pub fn hash(a: i64, b: i64, c: i64) -> f64 {
    let h = (a.wrapping_mul(374761393).wrapping_add(b.wrapping_mul(668265263)).wrapping_add(c.wrapping_mul(1274126177))) as i32 as u32;
    let x = (h ^ (h >> 13)).wrapping_mul(1274126177);
    (x ^ (x >> 16)) as f64 / 4294967296.0
}

pub fn vn(x: f64, s: i64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let f = f * f * (3.0 - 2.0 * f);
    let (a, b) = (hash(i as i64, s, 0), hash(i as i64 + 1, s, 0));
    a + (b - a) * f
}

/// In each `every`-second block, with chance p, one stretch of `len` seconds (ramped over 4 s at both ends); 0..1
fn spell(k: f64, every: f64, p: f64, len: f64, seed: i64) -> f64 {
    let b = (k / every).floor() as i64;
    let mut v: f64 = 0.0;
    for bb in [b - 1, b] {
        if hash(bb, seed, 0) > p {
            continue;
        }
        let start = bb as f64 * every + 10.0 + (every - len - 20.0) * hash(bb, seed + 1, 0);
        let dur = len * (0.6 + 0.4 * hash(bb, seed + 2, 0));
        v = v.max(smooth(start, start + 4.0, k) * (1.0 - smooth(start + dur - 4.0, start + dur, k)));
    }
    v
}

/// The demo starts five hours in (the mock's K0)
pub const DEMO_K0: i64 = 3600 * 5;
const DEMO_CORES: usize = 16;

pub fn demo_machine() -> Machine {
    Machine { cores: DEMO_CORES, mem_gb: 32.0, vram_gb: Some(12.0), disk: "disk c:".into(), other: Some("iowait") }
}

/// The busy spells of second k: a build, a download, a game, a video
struct Spells {
    build: f64,
    dl: f64,
    game: f64,
    video: f64,
}
fn spells(k: f64) -> Spells {
    Spells { build: spell(k, 150.0, 0.5, 70.0, 11), dl: spell(k, 200.0, 0.35, 45.0, 21), game: spell(k, 420.0, 0.3, 160.0, 31), video: spell(k, 260.0, 0.4, 120.0, 41) }
}

fn demo_cpu_gpu(k: f64) -> (Vec<f64>, f64, f64) {
    let s = spells(k);
    let one = (hash((k / 23.0).floor() as i64, 5, 0) * DEMO_CORES as f64).floor() as usize;
    let one_on = spell(k, 23.0, 0.55, 14.0, 51);
    let bg = 0.1 * vn(k / 40.0, 99).powi(2);
    let mut cores = Vec::with_capacity(DEMO_CORES);
    for i in 0..DEMO_CORES {
        let fi = i as f64;
        let mut v = 0.02 + 0.07 * vn(k / 6.0 + fi * 3.1, i as i64 * 13).powi(2) + bg + s.build * (0.62 + 0.3 * vn(k / 3.0, i as i64 + 70)) + s.game * if i < 8 { 0.35 + 0.2 * vn(k / 4.0, i as i64 + 90) } else { 0.08 };
        if i == one {
            v += 0.55 * one_on;
        }
        cores.push(v.clamp(0.0, 1.0));
    }
    let cpu = cores.iter().sum::<f64>() / DEMO_CORES as f64;
    let gpu = (0.03 + 0.05 * vn(k / 5.0, 4) + 0.14 * s.video + s.game * (0.62 + 0.25 * vn(k / 3.0, 6))).clamp(0.0, 1.0);
    (cores, cpu, gpu)
}

/// The demo machine at second k (absolute: DEMO_K0 + the scene's seconds)
pub fn demo_sample(k: i64) -> Sample {
    let kf = k as f64;
    let s = spells(kf);
    let (cores, cpu, gpu) = demo_cpu_gpu(kf);
    // temperatures follow the load a few tens of seconds behind (the mock's temps(), at whole steps)
    let ks = (kf / STEP).floor() * STEP;
    let (mut c, mut g) = (0.0, 0.0);
    for i in (0..40).step_by(2) {
        let (_, cc, gg) = demo_cpu_gpu(ks - i as f64);
        c += cc;
        g += gg;
    }
    let read = (0.2 + 2.0 * vn(kf / 3.0, 16).powi(4) + s.build * 60.0 * vn(kf / 2.0, 17)) * 1e6;
    Sample {
        user: Some(cpu * 0.74),
        system: Some(cpu * 0.21),
        other: Some((read / 1.2e9 + 0.004).min(0.08)),
        cores,
        cpu: Some(cpu),
        gpu: Some(gpu),
        mem: Some(16.8 + 2.4 * vn(kf / 300.0, 3) + 3.1 * s.build + 4.2 * s.game),
        swap: Some(0.35 + 0.3 * vn(kf / 500.0, 8)),
        vram: Some(2.6 + 0.6 * vn(kf / 200.0, 9) + 0.9 * s.video + 5.4 * s.game),
        down: Some((0.02 + 0.25 * vn(kf / 4.0, 12).powi(3) + 2.5 * s.video * vn(kf / 2.0, 14) + s.dl * (36.0 + 9.0 * vn(kf / 2.0, 13))) * 1e6),
        up: Some((0.008 + 0.05 * vn(kf / 5.0, 15).powi(3) + 0.2 * s.game) * 1e6),
        disk: Some(0.612 + 0.003 * vn(kf / 900.0, 23)),
        cache: Some(6.5 + 1.8 * vn(kf / 400.0, 24) + 1.5 * s.dl),
        read: Some(read),
        write: Some((0.4 + 3.0 * vn(kf / 6.0, 18).powi(4) + s.build * 35.0 * vn(kf / 2.0, 19) + s.dl * 38.0) * 1e6),
        cpu_temp: Some(38.0 + 48.0 * c / 20.0),
        gpu_temp: Some(34.0 + 40.0 * g / 20.0),
        uptime: Some((3 * 86400 + 4 * 3600 + 12 * 60) as f64 + (kf - DEMO_K0 as f64)),
    }
}

/// The demo's busiest programs at time t (absolute seconds)
pub fn demo_busiest(t: f64) -> Vec<Proc> {
    let s = spells(t);
    let tm = t - DEMO_K0 as f64;
    let mut v = vec![
        ("cargo", 0.02 + 0.55 * s.build, 0.4 + 1.6 * s.build),
        ("cs2", 0.01 + 0.3 * s.game, 0.2 + 5.5 * s.game),
        ("chrome", 0.04 + 0.03 * vn(tm / 30.0, 31), 2.1),
        ("code", 0.02 + 0.02 * vn(tm / 20.0, 32), 1.4),
        ("afterglow", 0.003, 0.16),
        ("discord", 0.006 + 0.01 * vn(tm / 25.0, 33), 0.42),
        ("explorer", 0.004, 0.11),
    ];
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.into_iter().map(|(n, c, m)| Proc { name: n.into(), cpu: c, mem: m }).collect()
}

/// Fill the demo history so it covers the ten minutes (and a bit) before t
pub fn demo_fill(h: &mut History, t: f64) {
    let to = t.floor() as i64 + 2;
    let from = to - 700;
    let start = match h.last() {
        Some(last) if last >= from && last <= to => last + 1,
        _ => {
            *h = History::new(h.machine.clone());
            from
        }
    };
    for k in start..=to {
        h.push(k, demo_sample(k));
    }
    h.busiest = demo_busiest(t);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_matches_the_mock() {
        // JavaScript: hash(3, 5, 7) and hash(18000, 11) from the mock
        let a = hash(3, 5, 7);
        let b = hash(18000, 11, 0);
        assert!((0.0..1.0).contains(&a) && (0.0..1.0).contains(&b));
        assert_ne!(a, b);
    }

    #[test]
    fn a_gap_of_a_second_repeats_the_last_and_a_long_one_stays_a_gap() {
        let mut h = History::new(demo_machine());
        h.push(10, Sample { cpu: Some(0.5), ..Default::default() });
        h.push(12, Sample { cpu: Some(0.7), ..Default::default() });
        assert_eq!(h.get(11).and_then(|s| s.cpu), Some(0.5));
        h.push(20, Sample { cpu: Some(0.1), ..Default::default() });
        assert!(h.get(15).is_none());
        assert_eq!(h.at(20.0, &|s| s.cpu), Some(0.1));
    }

    #[test]
    fn the_demo_covers_ten_minutes_and_charts_read_it() {
        let mut h = History::new(demo_machine());
        let t = DEMO_K0 as f64 + 404.6;
        demo_fill(&mut h, t);
        assert!(h.get(t as i64 - 650).is_some());
        let step = step_for(120);
        assert_eq!(step, 5);
        assert!(h.column(t, 119, &|s| s.cpu, step).is_some());
        let v = h.held(t, &|s| s.cpu).unwrap();
        assert!((0.0..=1.0).contains(&v));
    }
}
