//! What Settings' previews would cost drawn natively (WS5-1, open decision 3):
//! a quick prototype on the off-screen renderer (`offscreen.rs`), headless,
//! measured in this process (CPU time of every thread, private memory).
//!
//!   A  live previews: every card on screen draws at 10 fps
//!   B  stills, and only the card under the cursor draws (at 20 fps)
//!
//! each two ways:
//!
//!   frames   read back from the graphics card and copied (as Settings would
//!            get them through a custom address, into a canvas)
//!   windows  drawn and left on the card (as native windows over the cards
//!            would be; presenting them is not counted)
//!
//!   cargo run --release --bin previewcost -- [cards] [w h] [seconds]
//!   (default 8 cards on screen of 25, 480 x 270 px each, 8 s a case)

#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use afterglow_native::offscreen::{Offscreen, Preview};
    use afterglow_native::scenes::Opts;
    use afterglow_native::wall::{cpu_seconds, memory_mb};
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: u32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (cards, w, h, secs) = (num(0, 8) as usize, num(1, 480), num(2, 270), num(3, 8) as f64);
    // a mix of the heavier and lighter wallpapers, as a page of cards would show
    const WALLS: [&str; 31] = ["eventhorizon", "blackcat", "jellyfish", "satin", "radar", "dashboard", "clock", "silk", "constellation", "attractor", "pond", "undersea", "big-jellyfish", "marble", "planet", "shimmer", "cloudsea", "paws", "impossible", "silicon", "silicon-processor", "silicon-dark", "circuit", "currents", "magnet", "sakura", "blackhole", "startrails", "drape", "ink", "worldmap"];

    let (mem0, ws0) = memory_mb();
    let made = Instant::now();
    let mut off = Offscreen::new();
    let name = off.headless().map(|g| g.name.clone()).unwrap_or_else(|e| panic!("{e}"));
    let (mem_device, ws_device) = memory_mb();
    println!("preview cost on {name}: {cards} cards on screen, {w}x{h} px each, {secs} s a case");
    println!("graphics device of its own: {:.0} MB private, {:.0} MB in RAM, {:.0} ms to make", mem_device - mem0, ws_device - ws0, made.elapsed().as_secs_f64() * 1000.0);

    // run `draw` at `fps` for `secs`: % of one core (all threads), ms a round, memory added
    let mut run = |label: &str, off: &mut Offscreen, previews: &mut Vec<Preview>, fps: f64, read: bool| {
        let (m0, _) = memory_mb();
        let (c0, t0) = (cpu_seconds(), Instant::now());
        let mut out = vec![Vec::new(); previews.len()];
        let mut page = vec![Vec::<u8>::new(); previews.len()];
        let (mut rounds, mut busy) = (0u32, 0.0);
        let mut t = 30.0;
        while t0.elapsed().as_secs_f64() < secs {
            let r0 = Instant::now();
            for (i, p) in previews.iter_mut().enumerate() {
                if read {
                    p.frame(off, t, &mut out[i]);
                    // the copy out to the page (what a custom address hands the webview)
                    page[i].clear();
                    page[i].extend_from_slice(&out[i]);
                } else {
                    p.draw(off, t);
                }
            }
            if !read {
                off.headless().unwrap().settle();
            }
            busy += r0.elapsed().as_secs_f64();
            rounds += 1;
            t += 1.0 / fps;
            let next = t0 + Duration::from_secs_f64(rounds as f64 / fps);
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
        let took = t0.elapsed().as_secs_f64();
        let cpu = (cpu_seconds() - c0) / took * 100.0;
        let (m1, _) = memory_mb();
        println!("{label:<44} {cpu:5.1}% of one core  {:6.1} ms a round  +{:.0} MB", busy / rounds as f64 * 1000.0, m1 - m0);
        cpu
    };

    let make = |off: &mut Offscreen, names: &[&str]| -> Vec<Preview> { names.iter().map(|n| off.preview(n, &Opts::new(), w, h, 1.0).unwrap()).collect() };
    // memory the cards' painters and pictures take
    let (m0, _) = memory_mb();
    let mut live = make(&mut off, &WALLS[..cards]);
    let (m1, _) = memory_mb();
    println!("{cards} previews made: +{:.0} MB", m1 - m0);
    println!();
    run(&format!("A frames:  {cards} live at 10 fps, copied to the page"), &mut off, &mut live, 10.0, true);
    run(&format!("A windows: {cards} live at 10 fps, no copies"), &mut off, &mut live, 10.0, false);
    let mut one = live.drain(..1).collect::<Vec<_>>();
    drop(live);
    run("B frames:  1 card (hovered) at 20 fps, copied", &mut off, &mut one, 20.0, true);
    run("B windows: 1 card (hovered) at 20 fps, no copies", &mut off, &mut one, 20.0, false);
    run("B idle:    nothing hovered", &mut off, &mut Vec::new(), 1.0, true);

    // B's stills: every card once (made again only when a wallpaper's options or the build change)
    let (c0, t0) = (cpu_seconds(), Instant::now());
    let mut kept = 0usize;
    for name in WALLS {
        let shot = off.still(name, &Opts::new(), w, h, 1.0, 40.0).unwrap();
        kept += afterglow_native::offscreen::png(shot.w, shot.h, &shot.rgba).unwrap().len();
    }
    println!("B stills:  all 25 made once: {:.0} ms ({:.0} ms CPU), {:.1} MB as PNGs", t0.elapsed().as_secs_f64() * 1000.0, (cpu_seconds() - c0) * 1000.0, kept as f64 / 1048576.0);
    let (m2, ws2) = memory_mb();
    println!("process memory at the end: {:.0} MB private, {:.0} MB in RAM (start {:.0} / {:.0})", m2, ws2, mem0, ws0);
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("previewcost measures on Windows and macOS only");
}
