//! Picture tests (WS10-4): every still in test-references/manifest.json drawn
//! by the native renderer, headless, at the same moment and size, and compared
//! with the 0.1.24 web version's measurements:
//!
//!   light  the total light within 3% (native / reference between 0.97 and 1.03)
//!   grid   the mean difference over the 32 x 18 boxes under 5% (as
//!          tools/references.js at the tag v0.1.25 `compare`: sum |a - b| / sum max(a, b))
//!
//! Each still is drawn on the graphics card, and also on the CPU path (WS1-9)
//! when its wallpaper and look have a CPU version (`offscreen::cpu_can_draw`,
//! so new CPU versions join by themselves). A CPU still is held to the same
//! reference and to the GPU picture of the same still, both within the same
//! limits. The web drew some stills on its canvas: those references are
//! only for the CPU path.
//!
//! A failure gets a side-by-side picture (reference, native, difference) in
//! the report, native/target/pictures/index.html.
//!
//!   bun run test:pictures                  every still
//!   ... -- --only satin                    those whose name has "satin" in it
//!   ... -- --full <dir>                    the full-size reference PNGs (test-references/full,
//!                                          git-ignored; also AFTERGLOW_REFS_FULL): pixel
//!                                          differences in the report, not only boxes
//!   ... -- --renderer gpu|cpu              one native renderer only (default: both); CPU
//!                                          only runs without a graphics card too
//!                                          (no GPU comparison then)
//!   ... -- --known <file>                  stills known to fail, one name a line (# notes):
//!                                          reported, not counted; one that passes again fails
//!                                          the run until it's taken off (CI's lists, one
//!                                          renderer a run: test-references/known-*.txt)
//!   ... -- --lenient                       with --known: a known still that passes is only reported
//!   ... -- --out <dir>                     where the report goes
//!   ... -- --keep                          write every native picture, not only failures'
//!   ... -- --add <id> [--with k=v] [--replace]
//!                                          make the references of a wallpaper born native
//!                                          (no 0.1.24 web version) from its GPU stills, instead
//!                                          of testing: see add_references and
//!                                          test-references/README.md
//!
//! Exit code 1 when any still fails (with --known: any still not on the list).
//! The last line, "N of M stills pass", counts the GPU stills (the CPU's are
//! the line before it). Live stills (test-references/live.json) aren't compared yet.

use afterglow_native::apps::Apps;
use afterglow_native::cpu::{Frame, unpack};
use afterglow_native::headless::{self, Headless, Measure};
use afterglow_native::offscreen::cpu_can_draw;
use afterglow_native::scenes::{self, Opts, clocktime};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Instant;

const LIGHT_WITHIN: f64 = 0.03;
const GRID_UNDER: f64 = 0.05;

/// What the reference itself is known to get wrong or leave out (test-references/README.md)
fn known_gap(wallpaper: &str, render: &str) -> Option<&'static str> {
    match (wallpaper, render) {
        ("startrails", "gpu") => Some("reference drawn by the web's canvas (star trails has one renderer)"),
        ("blackhole", "gpu") => Some("reference drawn by the web's canvas (its still mode uses the canvas version)"),
        _ => None,
    }
}

/// What the web's still mode fixes that native leaves to chance, passed as the
/// wallpaper's own options (a test-only path: the scenes are unchanged)
fn still_hooks(wallpaper: &str, opts: &mut Opts, at: f64) {
    // jellyfish.js: a still's big jelly wears HUES[floor(at * 7.3) % HUES.length]
    // (native: random each start). The scene takes it modulo its own palette:
    // `% 6` here drew grey (5 hues) in warm white where the web drew light grey.
    if wallpaper == "big-jellyfish" && !opts.contains_key("hue") {
        opts.insert("still_hue".into(), ((at * 7.3).floor() as i64).to_string());
    }
    // the dashboard reads this computer: references use its made-up machine instead
    if wallpaper == "dashboard" && !opts.contains_key("data") {
        opts.insert("data".into(), "demo".into());
    }
}

/// The native renderers
#[derive(Clone, Copy, PartialEq)]
enum Renderer {
    Gpu,
    Cpu,
}

impl Renderer {
    fn word(self) -> &'static str {
        match self {
            Renderer::Gpu => "gpu",
            Renderer::Cpu => "cpu",
        }
    }
}

struct Row {
    name: String,
    wallpaper: String,
    variant: String,
    size: (u32, u32),
    /// what the web drew the reference with
    render: String,
    /// what drew this still
    renderer: Renderer,
    ratio: f64,
    diff: f64,
    ok: bool,
    note: String,
    ms: f64,
    picture: Option<String>,
    /// on the --known list: its failure isn't counted
    known: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest_path = after("--manifest").map(PathBuf::from).unwrap_or_else(|| here.join("../test-references/manifest.json"));
    let full = after("--full").or_else(|| std::env::var("AFTERGLOW_REFS_FULL").ok()).map(PathBuf::from).or_else(|| Some(here.join("../test-references/full"))).filter(|p| p.is_dir());
    let out = after("--out").map(PathBuf::from).unwrap_or_else(|| here.join("target/pictures"));
    let only = after("--only");
    let keep = args.iter().any(|a| a == "--keep");
    // a known still passing again is reported but doesn't fail the run (CI: another
    // graphics adapter puts some stills near a limit, on either side of it)
    let lenient = args.iter().any(|a| a == "--lenient");
    // the stills known to fail, by name
    let known: Vec<String> = after("--known")
        .map(|p| std::fs::read_to_string(&p).unwrap_or_else(|e| fail(&format!("{p}: {e}"))))
        .unwrap_or_default()
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let (do_gpu, do_cpu) = match after("--renderer").as_deref() {
        None => (true, true),
        Some("gpu") => (true, false),
        Some("cpu") => (false, true),
        Some(other) => fail(&format!("no renderer called {other}: gpu or cpu")),
    };

    // a wallpaper born native: make its references instead of testing
    if let Some(wallpaper) = after("--add") {
        let with: Vec<String> = args.windows(2).filter(|w| w[0] == "--with").map(|w| w[1].clone()).collect();
        add_references(&manifest_path, &wallpaper, &with, args.iter().any(|a| a == "--replace"));
        return;
    }

    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap_or_else(|e| fail(&format!("{}: {e}", manifest_path.display())))).unwrap_or_else(|e| fail(&format!("manifest: {e}")));
    let items = manifest["items"].as_array().cloned().unwrap_or_default();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| fail(&format!("{}: {e}", out.display())));
    // the graphics card: needed for GPU stills; for CPU ones only to compare with (skipped without one)
    let gpu = match Headless::new() {
        Ok(g) => Some(g),
        Err(e) if !do_gpu => {
            println!("no graphics card ({e}): CPU stills are compared with the references only");
            None
        }
        Err(e) => fail(&e),
    };
    let card = gpu.as_ref().map_or("no graphics card".to_string(), |g| format!("{}{}", g.name, if g.software { " (software)" } else { "" }));
    println!("picture tests: {} stills, drawn on {card}{}", items.len(), if do_cpu { " and the CPU" } else { "" });
    println!("full-size references: {}", full.as_ref().map_or("not found (boxes only; pass --full <dir>)".into(), |p| p.display().to_string()));

    // the moment every reference shows as now (test-only: the app never freezes the clock)
    clocktime::freeze(Some(clocktime::reference_moment()));
    let apps = Apps::default();
    let mut rows = Vec::new();
    let (mut skipped, mut no_cpu) = (0, 0);
    for item in &items {
        let name = item["name"].as_str().unwrap_or_default().to_string();
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        let wallpaper = item["wallpaper"].as_str().unwrap_or_default().to_string();
        // live stills (WS10-12: 2x, the black hole on the GPU, reactions) aren't compared yet
        if item["live"].as_bool() == Some(true) {
            continue;
        }
        let render = item["render"].as_str().unwrap_or("gpu").to_string();
        let size = (item["size"][0].as_u64().unwrap_or(1920) as u32, item["size"][1].as_u64().unwrap_or(1080) as u32);
        let at = item["at"].as_f64().unwrap_or(40.0);
        let mut opts: Opts = item["options"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string))).collect()).unwrap_or_default();
        still_hooks(&wallpaper, &mut opts, at);
        let row = |renderer: Renderer| Row { name: name.clone(), wallpaper: wallpaper.clone(), variant: item["variant"].as_str().unwrap_or_default().into(), size, render: render.clone(), renderer, ratio: 0.0, diff: 1.0, ok: false, note: String::new(), ms: 0.0, picture: None, known: known.contains(&name) };
        let Some(scene) = scenes::by_name(&wallpaper) else {
            let mut r = row(Renderer::Gpu);
            r.note = "no native wallpaper by this name".into();
            println!("  FAIL {name}: {}", r.note);
            rows.push(r);
            continue;
        };
        let reference = Measure { light: item["light"].as_f64().unwrap_or(0.0), gw: item["grid"]["w"].as_u64().unwrap_or(32) as usize, gh: item["grid"]["h"].as_u64().unwrap_or(18) as usize, rgb: item["grid"]["rgb"].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default() };
        let gpu_still = || -> Option<Result<(Vec<u8>, f64), ()>> {
            let g = gpu.as_ref()?;
            let began = Instant::now();
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| headless::still(g, scene, &opts, size.0, size.1, 1.0, at, &apps, 10.0)));
            Some(drawn.map(|p| (p, began.elapsed().as_secs_f64() * 1000.0)).map_err(|_| ()))
        };
        // a still the web drew on its canvas has no GPU reference: only the CPU path is held to it
        let mut gpu_px: Option<Vec<u8>> = None;
        let mut drawn_any = false;
        if do_gpu && render == "gpu" {
            drawn_any = true;
            let mut r = row(Renderer::Gpu);
            match gpu_still().expect("the graphics card is there when GPU stills are drawn") {
                Ok((pixels, ms)) => {
                    r.ms = ms;
                    judge(&mut r, &pixels, &reference, None, full.as_deref(), &out, keep);
                    gpu_px = Some(pixels);
                }
                Err(()) => {
                    r.note = "the wallpaper panicked while drawing".into();
                    println!("  FAIL {name}: {}", r.note);
                }
            }
            rows.push(r);
        }
        // the CPU path, for every wallpaper (and look) that has one: held to the
        // reference and to the GPU picture of the same still
        if do_cpu {
            if !cpu_can_draw(&wallpaper, &opts) {
                no_cpu += 1;
            } else {
                drawn_any = true;
                let mut r = row(Renderer::Cpu);
                let began = Instant::now();
                let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cpu_still(scene, &opts, size.0, size.1, at, &apps)));
                r.ms = began.elapsed().as_secs_f64() * 1000.0;
                match drawn {
                    Ok(Some(pixels)) => {
                        if gpu_px.is_none() {
                            gpu_px = gpu_still().and_then(Result::ok).map(|(p, _)| p);
                        }
                        let on_gpu = gpu_px.as_ref().map(|p| headless::measure(p, size.0, size.1));
                        judge(&mut r, &pixels, &reference, on_gpu.as_ref(), full.as_deref(), &out, keep);
                    }
                    Ok(None) => {
                        r.note = "no CPU version with these options".into();
                        println!("  FAIL {name} (CPU): {}", r.note);
                    }
                    Err(_) => {
                        r.note = "the wallpaper panicked while drawing on the CPU".into();
                        println!("  FAIL {name} (CPU): {}", r.note);
                    }
                }
                rows.push(r);
            }
        }
        if !drawn_any {
            skipped += 1;
        }
    }

    write_report(&out, &rows, &card, full.is_some());
    let count = |which: Renderer| {
        let of: Vec<&Row> = rows.iter().filter(|r| r.renderer == which).collect();
        (of.iter().filter(|r| r.ok).count(), of.len())
    };
    let ((gpu_ok, gpu_n), (cpu_ok, cpu_n)) = (count(Renderer::Gpu), count(Renderer::Cpu));
    // (the GPU's line last, and alone in saying "stills pass": scripts read it)
    if do_cpu {
        println!("\nCPU: {cpu_ok} of {cpu_n} pass ({no_cpu} stills of wallpapers without a CPU version yet)");
    }
    let (passed, of) = if do_gpu { (gpu_ok, gpu_n) } else { (cpu_ok, cpu_n) };
    println!("{}{passed} of {of} stills pass ({skipped} skipped: no native renderer for them here); report: {}", if do_gpu { "" } else { "CPU: " }, out.join("index.html").display());
    if !known.is_empty() {
        let new: Vec<&Row> = rows.iter().filter(|r| !r.ok && !r.known).collect();
        // on the list but passing now (only the stills this run drew)
        let passing: Vec<&Row> = rows.iter().filter(|r| r.ok && r.known).collect();
        println!("{} known failures, {} new", rows.iter().filter(|r| !r.ok && r.known).count(), new.len());
        for r in &new {
            println!("  new: {} ({})", r.name, r.renderer.word());
        }
        for r in &passing {
            println!("  passes now, take it off the known list: {} ({})", r.name, r.renderer.word());
        }
        if !new.is_empty() || (!lenient && !passing.is_empty()) {
            std::process::exit(1);
        }
    } else if gpu_ok < gpu_n || cpu_ok < cpu_n {
        std::process::exit(1);
    }
}

/// One still on the CPU path, as `headless::still` draws it on the graphics
/// card: RGBA bytes, or None if this look has no CPU version
fn cpu_still(scene: &scenes::Scene, opts: &Opts, w: u32, h: u32, at: f64, apps: &Apps) -> Option<Vec<u8>> {
    let mut opts = opts.clone();
    opts.insert("still".into(), "1".into());
    let mut painter = scene.make_cpu(scenes::Target { format: headless::FORMAT, px_w: w, px_h: h, dpr: 1.0 }, &opts)?;
    let mut frame = Frame::new(w as usize, h as usize);
    painter.paint_cpu(&mut frame, &scenes::Look { t: at, now: 10.0, apps, cursor: None });
    Some(frame.px.iter().flat_map(|&p| {
        let [r, g, b] = unpack(p);
        [r, g, b, 255]
    }).collect())
}


/// Measure `pixels`, hold them to the reference, print the line and keep a
/// picture of a failure. On the CPU path (`on_gpu`: the GPU picture of the
/// same still) they must also look as the GPU's, within the same limits; a
/// reference the GPU misses too is the GPU's to meet (its own row says so),
/// so then looking as the GPU's is enough.
fn judge(r: &mut Row, pixels: &[u8], reference: &Measure, on_gpu: Option<&Measure>, full: Option<&Path>, out: &Path, keep: bool) {
    let fine = headless::measure(pixels, r.size.0, r.size.1);
    let fine_reference = reference;
    // a look drawn from random dice: where each character, petal or star falls
    // differs from the web's, so the boxes are compared coarser (the light isn't)
    let random = random_look(&r.wallpaper, &r.variant);
    let grid_under = random.unwrap_or(GRID_UNDER);
    let close = |ratio: f64, diff: f64| (ratio - 1.0).abs() <= LIGHT_WITHIN && diff < grid_under;
    let (native, reference, on_gpu) = if random.is_some() {
        (coarse(&fine), coarse(reference), on_gpu.map(coarse))
    } else {
        (fine.clone(), reference.clone(), on_gpu.cloned())
    };
    let (reference, on_gpu) = (&reference, on_gpu.as_ref());
    (r.ratio, r.diff) = compare(&native, reference);
    r.ok = close(r.ratio, r.diff);
    let mut notes = Vec::new();
    if random.is_some() {
        notes.push(format!("random: {} x {} boxes, grid under {:.0}%", native.gw, native.gh, grid_under * 100.0));
    }
    if let Some(gap) = known_gap(&r.wallpaper, &r.render) {
        notes.push(gap.to_string());
    }
    if let Some(g) = on_gpu {
        // two native pictures: neither is rounded (see `compare_unrounded`)
        let (ratio, diff) = compare_unrounded(&native, g);
        let same = close(ratio, diff);
        let gpu_misses = !close(compare(g, reference).0, compare(g, reference).1);
        r.ok = same && (r.ok || gpu_misses);
        notes.push(format!("{} the GPU: light x{ratio:.3}, grid {:.1}%", if same { "as" } else { "NOT as" }, diff * 100.0));
        if gpu_misses {
            notes.push("the GPU misses the reference too".into());
        }
    }
    r.note = notes.join("; ");
    let shown = if r.renderer == Renderer::Cpu { format!("{} (CPU)", r.name) } else { r.name.clone() };
    if !r.ok || keep {
        let file = format!("{}{}.png", r.name, if r.renderer == Renderer::Cpu { "-cpu" } else { "" });
        let side = side_by_side(pixels, r.size, &fine, fine_reference, full.map(|d| d.join(format!("{}.png", r.name))).as_deref());
        if let Err(e) = headless::save_png(&out.join(&file), side.0, side.1, &side.2) {
            eprintln!("  {e}");
        }
        r.picture = Some(file);
    }
    println!("  {} {shown}: light x{:.3}, grid {:.1}%{}", if r.ok { "ok  " } else if r.known { "known" } else { "FAIL" }, r.ratio, r.diff * 100.0, if r.note.is_empty() { String::new() } else { format!(" ({})", r.note) });
}

/// Looks drawn from random dice on both sides, whose pictures can't match box
/// for box (the web's seeded Math.random and native's own dice differ): the
/// clock's default look (with its tints, hours and fill; not the other styles),
/// sakura's falling petals and constellation's stars. Their grid limit, on the
/// coarse boxes: 5% as usual, but 10% for the clock, whose random characters
/// each carry a different amount of ink (two native drawings of the same time,
/// CPU and GPU, are 5-9% apart even on the coarse boxes). None: not random.
fn random_look(wallpaper: &str, variant: &str) -> Option<f64> {
    match wallpaper {
        "clock" if !variant.starts_with("style=") => Some(0.10),
        "sakura" | "constellation" => Some(GRID_UNDER),
        _ => None,
    }
}

/// The boxes merged 4 x 3 (3 x 4 on portrait): 8 x 6 boxes of 32 x 18, each
/// big enough to hold many of the random pieces. A merged box holds the sum of
/// its boxes, each rounded to 0.1 first as the references are: the grid
/// difference is a share, so sums give the same answer as means, and
/// `compare` rounding a sum to 0.1 costs nothing (a mean of a dark picture's
/// boxes is ~0.3, where that rounding alone would be 15%).
fn coarse(m: &Measure) -> Measure {
    let (kx, ky) = if m.gw >= m.gh { (4, 3) } else { (3, 4) };
    let (gw, gh) = (m.gw / kx, m.gh / ky);
    let mut rgb = vec![0.0; gw * gh * 3];
    for y in 0..gh * ky {
        for x in 0..gw * kx {
            for c in 0..3 {
                let v = m.rgb.get((y * m.gw + x) * 3 + c).copied().unwrap_or(0.0);
                rgb[((y / ky) * gw + x / kx) * 3 + c] += (v * 10.0).round() / 10.0;
            }
        }
    }
    Measure { light: m.light, gw, gh, rgb }
}

/// (native light / reference light, grid difference): tools/references.js at the tag v0.1.25 `compare`
fn compare(a: &Measure, b: &Measure) -> (f64, f64) {
    compare_by(a, b, true)
}

/// The same for two native pictures (the CPU's and the GPU's): rounding only
/// one side to 0.1 would count up to 0.05 a box as a difference, which on a
/// nearly black wallpaper (constellation: light 0.16 of 255) is several per cent
fn compare_unrounded(a: &Measure, b: &Measure) -> (f64, f64) {
    compare_by(a, b, false)
}

/// `round`: round `a` to 0.1 first, as the references are
fn compare_by(a: &Measure, b: &Measure, round: bool) -> (f64, f64) {
    let ratio = if b.light > 0.0 { a.light / b.light } else if a.light > 0.0 { f64::INFINITY } else { 1.0 };
    if a.rgb.len() != b.rgb.len() {
        return (ratio, 1.0);
    }
    let (mut d, mut m) = (0.0, 0.0);
    for (x, y) in a.rgb.iter().zip(&b.rgb) {
        // the references are rounded to 0.1
        let x = if round { (x * 10.0).round() / 10.0 } else { *x };
        d += (x - y).abs();
        m += x.max(*y);
    }
    (ratio, if m > 0.0 { d / m } else { 0.0 })
}

/// One picture for a failure, each panel 640 px wide: top the reference (full
/// size if there is one), the native picture and their difference; below, the
/// same three as 32 x 18 boxes (always there: the manifest has them)
fn side_by_side(native: &[u8], (w, h): (u32, u32), nm: &Measure, rm: &Measure, full: Option<&Path>) -> (u32, u32, Vec<u8>) {
    let pw = 640u32;
    let ph = (pw as f64 * h as f64 / w as f64).round() as u32;
    let reference = full.and_then(|p| headless::load_png(p).ok()).filter(|r| (r.0, r.1) == (w, h)).map(|r| r.2);
    let shrink = |px: &[u8]| -> Vec<u8> {
        let mut o = vec![0u8; (pw * ph * 4) as usize];
        for y in 0..ph {
            for x in 0..pw {
                let (sx, sy) = ((x * w / pw) as usize, (y * h / ph) as usize);
                let (ex, ey) = ((((x + 1) * w / pw) as usize).max(sx + 1), (((y + 1) * h / ph) as usize).max(sy + 1));
                let mut acc = [0u32; 3];
                for yy in sy..ey {
                    for xx in sx..ex {
                        let i = (yy * w as usize + xx) * 4;
                        for c in 0..3 {
                            acc[c] += px[i + c] as u32;
                        }
                    }
                }
                let n = ((ex - sx) * (ey - sy)) as u32;
                let o_i = ((y * pw + x) * 4) as usize;
                for c in 0..3 {
                    o[o_i + c] = (acc[c] / n) as u8;
                }
                o[o_i + 3] = 255;
            }
        }
        o
    };
    let diff = |a: &[u8], b: &[u8]| -> Vec<u8> { a.chunks(4).zip(b.chunks(4)).flat_map(|(p, q)| [0, 1, 2].map(|c| ((p[c] as i32 - q[c] as i32).unsigned_abs() * 3).min(255) as u8).into_iter().chain([255])).collect() };
    let boxes = |m: &Measure| -> Vec<u8> {
        let mut o = vec![0u8; (pw * ph * 4) as usize];
        for y in 0..ph {
            for x in 0..pw {
                let k = (y as usize * m.gh / ph as usize) * m.gw + x as usize * m.gw / pw as usize;
                let i = ((y * pw + x) * 4) as usize;
                for c in 0..3 {
                    o[i + c] = m.rgb.get(k * 3 + c).copied().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8;
                }
                o[i + 3] = 255;
            }
        }
        o
    };
    let n_small = shrink(native);
    let blank = vec![0u8; (pw * ph * 4) as usize];
    let (r_small, d_small) = match &reference {
        Some(r) => {
            let r_small = shrink(r);
            let d = shrink(&diff(native, r));
            (r_small, d)
        }
        None => (blank.clone(), blank),
    };
    let (rb, nb) = (boxes(rm), boxes(nm));
    let db = diff(&nb, &rb);
    let panels = [r_small, n_small, d_small, rb, nb, db];
    let (ow, oh) = (pw * 3 + 8, ph * 2 + 4);
    let mut o = vec![40u8; (ow * oh * 4) as usize];
    for (k, p) in panels.iter().enumerate() {
        let (ox, oy) = ((k as u32 % 3) * (pw + 4), (k as u32 / 3) * (ph + 4));
        for y in 0..ph {
            let src = &p[(y * pw * 4) as usize..((y + 1) * pw * 4) as usize];
            let at = (((oy + y) * ow + ox) * 4) as usize;
            o[at..at + src.len()].copy_from_slice(src);
        }
    }
    (ow, oh, o)
}

fn write_report(out: &Path, rows: &[Row], card: &str, full: bool) {
    let mut html = String::from("<!doctype html><meta charset=utf-8><title>Picture tests</title><style>body{background:#0b0d0c;color:#cfe;font:14px ui-monospace,monospace;margin:16px}table{border-collapse:collapse}td,th{padding:3px 10px;border-bottom:1px solid #223;text-align:left}.bad{color:#ff7a6b}.ok{color:#5f9}img{max-width:100%;display:block;margin:6px 0 24px}</style>");
    let failed: Vec<&Row> = rows.iter().filter(|r| !r.ok).collect();
    html += &format!("<h1>Picture tests</h1><p>{} of {} stills pass &middot; drawn on {} &middot; light within {}%, grid under {}% &middot; {}</p>", rows.len() - failed.len(), rows.len(), esc(card), LIGHT_WITHIN * 100.0, GRID_UNDER * 100.0, if full { "full-size references" } else { "boxes only (no full-size references)" });
    html += "<p>Each failure: reference, native, difference (x3); below, the same as 32 x 18 boxes.</p><table><tr><th></th><th>still</th><th>drawn</th><th>light</th><th>grid</th><th>ms</th><th>note</th></tr>";
    for r in rows {
        html += &format!("<tr><td class={}>{}</td><td>{}</td><td>{}</td><td>x{:.3}</td><td>{:.1}%</td><td>{:.0}</td><td>{}</td></tr>", if r.ok { "ok" } else { "bad" }, if r.ok { "ok" } else if r.known { "known" } else { "FAIL" }, r.picture.as_ref().map_or(esc(&r.name), |p| format!("<a href='#{0}'>{1}</a>", esc(p), esc(&r.name))), r.renderer.word(), r.ratio, r.diff * 100.0, r.ms, esc(&r.note));
    }
    html += "</table>";
    for r in rows.iter().filter(|r| r.picture.is_some()) {
        let p = r.picture.as_ref().unwrap();
        html += &format!("<h3 id='{0}'>{1} &middot; light x{2:.3} &middot; grid {3:.1}%</h3><img src='{0}' loading=lazy>", esc(p), esc(&format!("{} ({})", r.name, r.renderer.word())), r.ratio, r.diff * 100.0);
    }
    let _ = std::fs::write(out.join("index.html"), html);
    let json: Vec<Value> = rows.iter().map(|r| serde_json::json!({ "name": r.name, "wallpaper": r.wallpaper, "variant": r.variant, "size": [r.size.0, r.size.1], "render": r.render, "drawn": r.renderer.word(), "light_ratio": r.ratio, "grid_diff": r.diff, "ok": r.ok, "known": r.known, "note": r.note, "ms": r.ms })).collect();
    let _ = std::fs::write(out.join("results.json"), serde_json::to_string_pretty(&json).unwrap_or_default());
}

/// `--add <wallpaper>`: references for a wallpaper that had no 0.1.24 web
/// version to take them from. Its stills are drawn on the graphics card, at the
/// same sizes and moments as every other wallpaper's (the defaults at 1920x1080
/// 40 s and 137 s, 1080x1920 40 s, and a 1920x1080 40 s still for the CPU path;
/// each `--with key=value` one more at 1920x1080 40 s), and their measurements
/// go into the manifest with a small PNG of each in test-references/small. From
/// then on test:pictures holds the GPU to them (nothing changed by accident)
/// and the CPU path to them and to the GPU (the two look the same). Look at the
/// small copies before committing them: they are what "right" means now.
fn add_references(manifest_path: &Path, wallpaper: &str, with: &[String], replace: bool) {
    let Some(scene) = scenes::by_name(wallpaper) else { fail(&format!("no native wallpaper called {wallpaper} (its Scene must be in ALL in native/src/scenes.rs)")) };
    let text = std::fs::read_to_string(manifest_path).unwrap_or_else(|e| fail(&format!("{}: {e}", manifest_path.display())));
    let manifest: Value = serde_json::from_str(&text).unwrap_or_else(|e| fail(&format!("manifest: {e}")));
    let had = manifest["items"].as_array().map_or(0, |a| a.iter().filter(|i| i["wallpaper"] == wallpaper).count());
    if had > 0 && !replace {
        fail(&format!("{wallpaper} already has {had} references; --replace makes them again (only for a wallpaper born native: the others are 0.1.24's look)"));
    }
    let g = Headless::new().unwrap_or_else(|e| fail(&format!("references are drawn on the graphics card: {e}")));
    if g.software {
        println!("note: {} is a software adapter; references are better made on a real graphics card", g.name);
    }
    clocktime::freeze(Some(clocktime::reference_moment()));
    let apps = Apps::default();
    let small_dir = manifest_path.parent().unwrap_or(Path::new(".")).join("small");
    let _ = std::fs::create_dir_all(&small_dir);

    // (variant, options, size, what it's the reference for, moment)
    let mut stills: Vec<(String, Opts, (u32, u32), &str, f64)> = vec![
        ("default".into(), Opts::new(), (1920, 1080), "gpu", 40.0),
        ("default".into(), Opts::new(), (1920, 1080), "gpu", 137.0),
        ("default".into(), Opts::new(), (1080, 1920), "gpu", 40.0),
        ("default".into(), Opts::new(), (1920, 1080), "cpu", 40.0),
    ];
    for kv in with {
        let Some((k, v)) = kv.split_once('=') else { fail(&format!("--with {kv}: give it as key=value")) };
        let mut o = Opts::new();
        o.insert(k.into(), v.into());
        stills.push((kv.clone(), o, (1920, 1080), "gpu", 40.0));
    }

    let made = format!("native GPU ({}), {}", g.name, today());
    let mut lines = Vec::new();
    for (variant, opts, (w, h), render, at) in &stills {
        let name = format!("{wallpaper}__{variant}__{w}x{h}__{render}__t{at}");
        let mut hooked = opts.clone();
        still_hooks(wallpaper, &mut hooked, *at);
        let px = headless::still(&g, scene, &hooked, *w, *h, 1.0, *at, &apps, 10.0);
        let m = headless::measure(&px, *w, *h);
        let round1 = |v: f64| (v * 10.0).round() / 10.0;
        let item = serde_json::json!({
            "name": name, "wallpaper": wallpaper, "variant": variant, "options": opts, "size": [w, h],
            "render": render, "renderer": "gpu", "at": if at.fract() == 0.0 { serde_json::json!(*at as u64) } else { serde_json::json!(at) }, "light": (m.light * 1000.0).round() / 1000.0,
            "grid": { "w": m.gw, "h": m.gh, "rgb": m.rgb.iter().map(|&v| round1(v)).collect::<Vec<f64>>() },
            "made": made,
        });
        lines.push(format!("  {}", serde_json::to_string(&item).unwrap_or_default()));
        let (sw, sh, small) = shrink_to(&px, *w, *h, 480);
        let file = small_dir.join(format!("{name}.png"));
        if let Err(e) = headless::save_png(&file, sw, sh, &small) {
            println!("  (no small copy: {e})");
        }
        // how its CPU version does against it, so a mismatch shows now and not in CI
        let cpu = cpu_still(scene, &hooked, *w, *h, *at, &apps).map(|p| headless::measure(&p, *w, *h));
        let against = cpu.map_or("no CPU version for this still".to_string(), |c| {
            let (ratio, diff) = compare_unrounded(&c, &m);
            format!("CPU light x{ratio:.3}, grid {:.1}%{}", diff * 100.0, if (ratio - 1.0).abs() <= LIGHT_WITHIN && diff < GRID_UNDER { "" } else { "  <- not the same look yet" })
        });
        println!("  {name}: light {:.2}  ({against})", m.light);
    }

    // into the manifest's text: one item a line, as the tool that made the
    // others wrote them, so the file's diff is only these lines
    let keep: Vec<&str> = text.lines().filter(|l| !(replace && l.contains(&format!("\"wallpaper\":\"{wallpaper}\"")))).collect();
    let mut kept = keep.join("\n");
    let end = kept.rfind("\n ]").unwrap_or_else(|| fail("manifest: no end of the items list"));
    let before = kept[..end].trim_end_matches(',').to_string();
    kept = format!("{before},\n{}{}", lines.join(",\n"), &kept[end..]);
    if !kept.ends_with('\n') {
        kept.push('\n');
    }
    std::fs::write(manifest_path, kept).unwrap_or_else(|e| fail(&format!("{}: {e}", manifest_path.display())));
    println!("{} references for {wallpaper} in {} ({made}); small copies in {}. Look at them, then commit both.", stills.len(), manifest_path.display(), small_dir.display());
}

/// Today's date as yyyy-mm-dd (UTC), for the manifest's "made"
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    // days since 1970-01-01 to a calendar date (Howard Hinnant's civil_from_days)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// A smaller copy, `width` across, each pixel the mean of the ones it covers
fn shrink_to(px: &[u8], w: u32, h: u32, width: u32) -> (u32, u32, Vec<u8>) {
    let (sw, sh) = (width.min(w), (h as u64 * width.min(w) as u64 / w as u64).max(1) as u32);
    let mut o = vec![0u8; (sw * sh * 4) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let (x0, x1) = (x * w / sw, ((x + 1) * w / sw).max(x * w / sw + 1));
            let (y0, y1) = (y * h / sh, ((y + 1) * h / sh).max(y * h / sh + 1));
            let mut sum = [0u32; 3];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = ((yy * w + xx) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += px[i + c] as u32;
                    }
                }
            }
            let n = (x1 - x0) * (y1 - y0);
            let i = ((y * sw + x) * 4) as usize;
            for c in 0..3 {
                o[i + c] = (sum[c] / n) as u8;
            }
            o[i + 3] = 255;
        }
    }
    (sw, sh, o)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&#39;")
}

fn fail(why: &str) -> ! {
    eprintln!("pictures: {why}");
    std::process::exit(2)
}
