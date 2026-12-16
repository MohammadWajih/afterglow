//! A test program for the native wallpapers (the app uses the library).
//!
//!   afterglow-native --still out.png [w h t]   one frame to a PNG, no window
//!   ... --cpu                                  drawn by the CPU renderer instead of the graphics card
//!                                              (a still, a window or the wallpaper)
//!   afterglow-native --compare a.png b.png     light ratio and mean difference over 32x18 boxes
//!   afterglow-native --edge-still out.png [look side w h dpr at grey]
//!                                              an edge strip at a scripted moment, over grey (40)
//!                                              (--jobs: four jobs' segments; --rest x: the cursor resting on one)
//!   afterglow-native --edge [look] [side]      edge strips on every monitor, three apps waiting
//!                                              (--jobs: three jobs instead, two of them running)
//!                                              (rest the cursor on one: seen)
//!   afterglow-native --cpu-cost [w h]          CPU time a frame of each CPU wallpaper, headless [--frames N]
//!   afterglow-native --trails-trial [w h]      an early trial of the black hole trails on the CPU
//!   afterglow-native --window [w h]            an ordinary window (hover works in it)
//!   afterglow-native --wallpaper               behind the desktop icons, every monitor
//!   ... --scene satin|marble|planet|ink        which wallpaper (satin)
//!   ... --seconds N                            stop by itself after N seconds
//!   ... --demo                                 three waiting apps and a message every 8 s;
//!                                              rest the cursor on one to mark it seen
//!   ... --corners [--clock style] [--clock-hover] [--oled]
//!                                              the corner clock, hover corners (quiet top left,
//!                                              the waiting list bottom left) and a sample song
//!
//! Prints frame time and the process's private memory every 5 s.

use afterglow_native::apps::{Apps, Reaction};
use afterglow_native::cpu::Frame;
use afterglow_native::gpu::Gpu;
use afterglow_native::scenes::{self, Look, Opts, Scene, Target};
use afterglow_native::wall::{self, Msg, Options, Rect, Walls};
use std::time::{Duration, Instant};

/// The demo's waiting apps: WhatsApp green, Gmail red, Slack purple
fn demo_apps() -> Vec<(String, [u8; 3])> {
    vec![("whatsapp".into(), [37, 211, 102]), ("gmail".into(), [234, 67, 53]), ("slack".into(), [150, 80, 200])]
}

/// The demo apps as the edge is told them, named for their tags
fn demo_app_items() -> Vec<afterglow_native::edge::Item> {
    demo_apps().into_iter().map(|(source, colour)| afterglow_native::edge::Item { name: source[..1].to_uppercase() + &source[1..], source, colour, kind: String::new() }).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, default: f32| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(default);
    let flag = |name: &str| args.iter().any(|a| a == name);
    let name = args.iter().position(|a| a == "--scene").and_then(|i| args.get(i + 1)).map(String::as_str).unwrap_or("satin");
    let Some(scene) = scenes::by_name(name) else {
        return eprintln!("no wallpaper called {name}: {}", scenes::ALL.iter().map(|s| s.name).collect::<Vec<_>>().join(", "));
    };
    // --opt tint=warm (as often as needed): the wallpaper's own options
    let mut opts: Opts = args.windows(2).filter(|p| p[0] == "--opt").filter_map(|p| p[1].split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    // --cpu on a window or the wallpaper: as Settings → Rendering = CPU does it
    if flag("--cpu") && !flag("--still") {
        opts.insert("render".into(), "cpu".into());
    }
    // --frozen: the clocks show the reference stills' moment instead of now
    // (so two stills made a moment apart, on the GPU and the CPU, can be compared)
    if flag("--frozen") {
        scenes::clocktime::freeze(Some(scenes::clocktime::reference_moment()));
    }
    let frames = || args.iter().position(|a| a == "--frames").map_or(90, |i| num(i + 1, 90.0) as u32);
    let seconds = args.iter().position(|a| a == "--seconds").map(|i| num(i + 1, 10.0));
    match args.first().map(String::as_str) {
        Some("--still") if flag("--cpu") => still_cpu(&args[1], num(2, 1600.0) as u32, num(3, 900.0) as u32, num(4, 30.0), scene, &opts, flag("--demo")),
        Some("--cpu-cost") => cpu_cost(num(1, 1920.0) as u32, num(2, 1080.0) as u32, frames(), args.iter().any(|a| a == "--scene").then_some(scene)),
        Some("--trails-trial") => trails_trial(num(1, 1920.0) as u32, num(2, 1080.0) as u32, frames()),
        Some("--compare") if args.len() >= 3 => compare(&args[1], &args[2]),
        Some("--edge-still") if args.len() >= 2 => edge_still(&args[1], args.get(2).map_or("thread", String::as_str), args.get(3).map_or("bottom", String::as_str), num(4, 1600.0) as usize, num(5, 130.0) as usize, num(6, 1.0) as f64, num(7, 2500.0) as f64, num(8, 40.0) as u8, flag("--jobs"), args.iter().position(|a| a == "--rest").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok())),
        #[cfg(windows)]
        Some("--edge") => edge_live(args.get(1).filter(|a| !a.starts_with("--")).map_or("thread", String::as_str), args.get(2).filter(|a| !a.starts_with("--")).map_or("bottom", String::as_str), seconds, flag("--jobs")),
        Some("--still") => still(&args[1], num(2, 1600.0) as u32, num(3, 900.0) as u32, num(4, 30.0), scene, &opts, flag("--demo")),
        Some("--window") => {
            let monitors = vec![Rect { x: 0, y: 0, w: num(1, 1600.0) as u32, h: num(2, 900.0) as u32, scale: 1.0 }];
            let demo = flag("--demo");
            with_windows(move || show(scene, &opts, monitors, false, None, seconds, demo))
        }
        Some("--wallpaper") => {
            let monitors = wall::monitors();
            let demo = flag("--demo");
            with_windows(move || show(scene, &opts, monitors, true, None, seconds, demo))
        }
        // the screensaver: above everything on every monitor until a key, a click or a move (--keys-only: no move)
        Some("--cover") => {
            let monitors = wall::monitors();
            let demo = flag("--demo");
            let cover = afterglow_native::cover::Cover { move_wakes: !flag("--keys-only") };
            with_windows(move || show(scene, &opts, monitors, false, Some(cover), seconds, demo))
        }
        _ => eprintln!("usage: --still out.png [w h t] | --window [w h] | --wallpaper | --cover [--keys-only]   [--scene name] [--seconds N] [--demo] [--corners]"),
    }
}

/// Run `f`, which shows windows. On a Mac, windows need AppKit's event loop
/// on the main thread, so `f` runs on another thread there (wall_macos.rs `run_app`).
#[cfg(target_os = "macos")]
fn with_windows(f: impl FnOnce() + Send + 'static) {
    wall::run_app(f)
}
#[cfg(not(target_os = "macos"))]
fn with_windows(f: impl FnOnce()) {
    f()
}

/// What the app would say to a hover corner, made up (--corners)
fn stand_in_state() -> serde_json::Value {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    let meeting = |mins: f64, title: &str| serde_json::json!({ "start": now + mins * 60_000.0, "end": now + (mins + 30.0) * 60_000.0, "title": title, "all_day": false, "day": "" });
    serde_json::json!({
        "quiet": std::env::args().any(|a| a == "--quiet"), "quiet_left": 52, "paused": false, "awake": false, "waiting": 2, "can_next": true,
        "list": [{ "source": "whatsapp", "name": "WhatsApp", "colour": "#25d366", "count": 3, "kind": "", "at": now - 4.0 * 60_000.0 }, { "source": "gmail", "name": "Gmail", "colour": "#ea4335", "count": 12, "kind": "", "at": now - 70.0 * 60_000.0 }, { "source": "job:site", "name": "build the site", "colour": "#33ff99", "count": null, "kind": "done", "at": now - 2.0 * 60_000.0 }],
        "jobs": [{ "id": "site", "name": "build the site", "state": "done", "secs": 120, "ran": 30 }],
        "meetings": [meeting(-90.0, "standup"), meeting(12.0, "design review"), meeting(200.0, "1:1 with sam")], "calendar_status": "",
    })
}

/// --corners: the clock top right, hover corners on the left, a sample song bottom right.
/// --clock style, --clock-hover, --corner-look white|green, --list calendar, --oled, --quiet,
/// --pet corner: the desk pet there (the sample song then stays away)
fn corner_events() -> Vec<(&'static str, serde_json::Value)> {
    let args: Vec<String> = std::env::args().collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let after = |name: &str, or: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or(or.into());
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    let mut events = vec![
        ("clock", serde_json::json!({ "on": true, "always": !has("--clock-hover"), "style": after("--clock", "slant"), "size": after("--clock-size", "medium"), "colour": after("--clock-colour", "wallpaper") })),
        ("hover", serde_json::json!({ "on": true, "corners": { "top-left": "quiet", "bottom-left": after("--list", "list") }, "colour": after("--corner-look", "wallpaper"), "fade": has("--fade") })),
        ("nowplaying-prefs", serde_json::json!({ "on": true, "show": "always" })),
        ("nowplaying", serde_json::json!({ "player_name": "Sample", "title": "Low Tide", "artist": "Harbour Lights", "playing": !has("--song-paused"), "position_ms": 30000, "length_ms": 214000, "at": at, "cover": "", "song": "sample" })),
    ];
    if has("--oled") {
        events.push(("oled", serde_json::json!({ "on": true, "rest": false })));
    }
    if has("--pet") {
        events.retain(|(name, _)| !name.starts_with("nowplaying"));
        events.push(("deskpet", serde_json::json!({ "on": true, "pet": "blob", "corner": after("--pet", "bottom-right"), "show": "always" })));
    }
    events
}

/// Windows (ordinary or behind the icons) until closed or `seconds` are over.
fn show(scene: &'static Scene, opts: &Opts, monitors: Vec<Rect>, behind_icons: bool, cover: Option<afterglow_native::cover::Cover>, seconds: Option<f32>, demo: bool) {
    let corners = std::env::args().any(|a| a == "--corners");
    // the walls' thread tells this one which app was seen through a channel
    let (seen_tx, seen_rx) = std::sync::mpsc::channel::<String>();
    let options = Options { scene: scene.name.into(), opts: opts.clone(), monitors, behind_icons, cover, fps: 20, stats: true };
    let calls = wall::Calls { seen: Box::new(move |source| drop(seen_tx.send(source.to_string()))), state: Box::new(stand_in_state), act: Box::new(|action| { println!("act: {action}"); Ok(action.to_string()) }), toggle: Box::new(|| println!("pause / play")) };
    let walls = Walls::open(options, calls).unwrap_or_else(|e| fail(&e));
    match walls.wait_ready(Duration::from_secs(20)) {
        Ok(card) => println!("drawing on {card}"),
        Err(e) => fail(&e),
    }
    if corners {
        for (name, value) in corner_events() {
            walls.send(Msg::Event(name.into(), value));
        }
    }
    // the screensaver as the app sets it up (screensaver.rs): a big clock, the waiting list under it
    if cover.is_some() {
        walls.send(Msg::Event("clock".into(), serde_json::json!({ "on": true, "always": true, "style": "heywajih", "corner": "centre", "size": "large", "colour": "wallpaper", "date": true })));
        walls.send(Msg::Event("hover".into(), serde_json::json!({ "on": true, "corners": { "centre": "list" }, "list_big": true, "list_lines": 6 })));
        walls.send(Msg::Event("oled".into(), serde_json::json!({ "on": true, "rest": false })));
        walls.send(Msg::Event("cover".into(), serde_json::json!({ "on": true, "dim": 0.0 })));
    }
    let start = Instant::now();
    let mut waiting = if demo { demo_apps() } else { Vec::new() };
    let (mut lit, mut pulses) = (false, 0);
    while matches!(walls.status(), wall::Status::Running(_)) && !seconds.is_some_and(|s| start.elapsed().as_secs_f32() >= s) {
        std::thread::sleep(Duration::from_millis(100));
        if !demo {
            continue;
        }
        let s = start.elapsed().as_secs_f32();
        if !lit && s > 2.0 {
            lit = true;
            walls.send(Msg::Reaction(Reaction::Lanterns(waiting.clone())));
        }
        if s > 5.0 + 8.0 * pulses as f32 {
            pulses += 1;
            walls.send(Msg::Reaction(Reaction::Pulse { source: "discord".into(), colour: [88, 101, 242], afterglow: 6.0 }));
        }
        for source in seen_rx.try_iter() {
            println!("{:.1} s: seen {source}", s);
            waiting.retain(|w| w.0 != source);
            walls.send(Msg::Reaction(Reaction::Lanterns(waiting.clone())));
        }
    }
    if let wall::Status::Ended { reason, .. } = walls.status() {
        if reason == afterglow_native::cover::WOKEN {
            println!("{:.1} s: woken", start.elapsed().as_secs_f32());
        } else if !reason.is_empty() {
            fail(&reason);
        }
    }
    walls.close();
}

/// --cpu-cost [w h] [--frames N] [--scene name]: what drawing on the CPU costs,
/// headless (no window, no presenting, no corners): each CPU wallpaper (or
/// just --scene's) draws N frames with three waiting apps and a message, and
/// the process's CPU time (all threads) is shared out per frame. % of one core
/// = CPU time a frame x the wallpaper's CPU frame rate. Indicative only: run
/// it alone, nothing else busy (scripts/windows/bench.ps1 measures the real thing).
fn cpu_cost(w: u32, h: u32, frames: u32, only: Option<&'static Scene>) {
    let mut cases: Vec<(String, &'static Scene, Opts)> = Vec::new();
    for scene in scenes::ALL.iter().filter(|s| s.cpu.is_some() && only.is_none_or(|o| o.name == s.name)) {
        match scene.name {
            "blackhole" => {
                for view in ["trails", "sweep", "gargantua"] {
                    cases.push((format!("blackhole {view}"), scene, Opts::from([("view".to_string(), view.to_string())])));
                }
            }
            "clock" => {
                // the text styles, the CRT ones and the glowing ones
                for style in scenes::clockstyles::STYLES.iter().chain(&["radar", "scope", "tube", "jelly", "eclipse"]) {
                    cases.push((format!("clock {style}"), scene, Opts::from([("style".to_string(), style.to_string())])));
                }
            }
            _ => cases.push((scene.name.into(), scene, Opts::new())),
        }
    }
    println!("{w}x{h}, {frames} frames each, {} threads; CPU ms a frame (all threads), wall ms a frame, % of one core at the CPU frame rate", afterglow_native::cpu::threads());
    let mut apps = Apps::default();
    apps.on(Reaction::Lanterns(demo_apps()), 0.0);
    for (label, scene, opts) in cases {
        let target = Target { format: wgpu::TextureFormat::Bgra8Unorm, px_w: w, px_h: h, dpr: scale_arg() };
        let Some(mut painter) = scene.make_cpu(target, &opts) else { continue };
        let fps = scene.cpu_rate(&opts).map_or(15, |r| r.fps);
        let mut frame = Frame::new(w as usize, h as usize);
        let mut paint = |k: u32| {
            let t = 20.0 + k as f64 / fps as f64;
            if k % 120 == 0 {
                apps.on(Reaction::Pulse { source: "discord".into(), colour: [88, 101, 242], afterglow: 6.0 }, t - 20.0);
            }
            painter.paint_cpu(&mut frame, &Look { t, now: t - 20.0, apps: &apps, cursor: None });
        };
        // a few frames first: whatever a wallpaper works out once is not a frame's cost
        for k in 0..5 {
            paint(k);
        }
        let (cpu0, wall0) = (wall::cpu_seconds(), Instant::now());
        for k in 5..5 + frames {
            paint(k);
        }
        let cpu = (wall::cpu_seconds() - cpu0) / frames as f64;
        let took = wall0.elapsed().as_secs_f64() / frames as f64;
        println!("{label:<22} {:6.2} ms CPU {:6.2} ms wall  {:5.1}% of one core at {fps} fps", cpu * 1000.0, took * 1000.0, cpu * fps as f64 * 100.0);
    }
}

/// --trails-trial [w h] [--frames N]: an early trial of the black hole's
/// trails on the CPU (before WS1-18 built the real one, blackholetrails/cpu.rs): 1700 orbits of 320 one-pixel
/// lines added up as light (cpu::lines, on one thread), then turned into
/// pixels. Roughly the trails view's geometry; no glow, no lens.
fn trails_trial(w: u32, h: u32, frames: u32) {
    use afterglow_native::cpu::{Light, byte, lines, pack};
    let (wf, hf) = (w as f32, h as f32);
    let mut light = Light::new(w as usize, h as usize);
    let mut frame = Frame::new(w as usize, h as usize);
    let (cx, cy) = (wf * 0.5, hf * 0.5);
    let tilt = 9f32.to_radians().sin(); // seen 9 degrees above the disc
    let mut draw = |k: u32| {
        light.clear();
        let t = k as f32 / 15.0;
        for o in 0..1700 {
            let f = o as f32 / 1700.0;
            let r = hf * (0.08 + 0.9 * f * f); // inner orbits close together, like the real ones
            let spin = t * 0.35 / (0.2 + f) + o as f32 * 2.399;
            let c = [1.0 * (1.0 - 0.4 * f), 0.75 * (1.0 - 0.5 * f), 0.45, ];
            let k_light = 0.04;
            let mut prev = None;
            for s in 0..=320 {
                let a = spin + s as f32 / 320.0 * std::f32::consts::TAU;
                let p = (cx + r * a.cos(), cy + r * tilt * a.sin());
                if let Some((x0, y0)) = prev {
                    let fade = s as f32 / 320.0 * k_light;
                    lines::add(&mut light, x0, y0, p.0, p.1, [c[0] * fade, c[1] * fade, c[2] * fade], [c[0] * fade, c[1] * fade, c[2] * fade]);
                }
                prev = Some(p);
            }
        }
        for (px, l) in frame.px.iter_mut().zip(&light.rgb) {
            *px = pack(byte(l[0]), byte(l[1]), byte(l[2]));
        }
    };
    for k in 0..3 {
        draw(k);
    }
    let (cpu0, wall0) = (wall::cpu_seconds(), Instant::now());
    for k in 3..3 + frames {
        draw(k);
    }
    let cpu = (wall::cpu_seconds() - cpu0) / frames as f64;
    println!("trails trial {w}x{h}: {:.2} ms CPU, {:.2} ms wall a frame; {:.1}% of one core at 15 fps, {:.1}% at 10 fps", cpu * 1000.0, wall0.elapsed().as_secs_f64() * 1000.0 / frames as f64, cpu * 1500.0, cpu * 1000.0);
    if let Some(path) = std::env::args().skip_while(|a| a != "--save").nth(1) {
        save_png(&path, w, h, 0.0, &frame.rgba());
    }
}

/// One frame at time `t` into a PNG.
fn still(path: &str, w: u32, h: u32, t: f32, scene: &'static Scene, opts: &Opts, demo: bool) {
    let instance = wall::instance();
    let (_, device, queue) = wall::device(&instance, None).unwrap_or_else(|e| fail(&e));
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let gpu = Gpu { device: &device, queue: &queue };
    // (like the web's ?still: a wallpaper that fades in when it starts shows its whole picture at once)
    let mut opts = opts.clone();
    opts.insert("still".into(), "1".into());
    let mut painter = (scene.make)(&gpu, Target { format, px_w: w, px_h: h, dpr: scale_arg() }, &opts);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("still"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    // the demo: three apps waiting for 10 s, a message 2 s old
    let (mut apps, now) = (Apps::default(), 10.0);
    if demo {
        apps.on(Reaction::Lanterns(demo_apps()), 0.0);
        apps.on(Reaction::Pulse { source: "discord".into(), colour: [88, 101, 242], afterglow: 6.0 }, now - 2.0);
    }
    let view = texture.create_view(&Default::default());
    painter.paint(&gpu, &view, &Look { t: t as f64, now, apps: &apps, cursor: None });
    // --corners: what sits in the corners, after 4 s with the cursor at --cursor x y (CSS px) from 1 s on
    if std::env::args().any(|a| a == "--corners") {
        use afterglow_native::overlay::{Overlay, View};
        let args: Vec<String> = std::env::args().collect();
        let cursor = args.iter().position(|a| a == "--cursor").and_then(|i| Some((args.get(i + 1)?.parse::<f32>().ok()?, args.get(i + 2)?.parse::<f32>().ok()?)));
        let stop = args.iter().position(|a| a == "--at").and_then(|i| args.get(i + 1)?.parse::<f64>().ok()).unwrap_or(4.0);
        let scale = args.iter().position(|a| a == "--scale").and_then(|i| args.get(i + 1)?.parse::<f32>().ok()).unwrap_or(1.0);
        let mut overlay = Overlay::new(Some(&gpu), format, 1, Box::new(stand_in_state), Box::new(|action| Ok(action.to_string())), Box::new(|| {}));
        overlay.set_wall(scene.name, opts.get("tint").map_or("", String::as_str));
        for (name, value) in corner_events() {
            overlay.event(name, &value, 0.0);
        }
        let v = View { w: w as f32 / scale, h: h as f32 / scale, d: scale };
        let mut at = 0.0;
        while at < stop {
            overlay.tick(at);
            overlay.frame(Some(&gpu), 0, v, cursor.filter(|_| at >= 1.0), false, false, at);
            std::thread::sleep(Duration::from_millis(3)); // the stand-in app answers on its own thread
            at += 0.05;
        }
        overlay.paint(&gpu, &view, 0, v, None);
    }

    // copy it out: rows in a buffer are padded to a multiple of 256 bytes
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("still"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("reading the still back"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("waiting for the still");
    let data = buffer.slice(..).get_mapped_range().expect("the still's bytes");
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let start = (y * row) as usize;
        pixels.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    save_png(path, w, h, t, &pixels);
}

/// The walls couldn't start or stopped: say why and exit with an error
fn fail(why: &str) -> ! {
    eprintln!("afterglow-native: {why}");
    std::process::exit(1)
}

/// Red, green, blue, alpha bytes to a PNG, and its total light printed
fn save_png(path: &str, w: u32, h: u32, t: f32, pixels: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("creating the PNG"));
    let mut encoder = png::Encoder::new(file, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut wr| wr.write_image_data(pixels)).expect("writing the PNG");
    // every pixel's red + green + blue added up: the number to compare with the web version's
    let total: u64 = pixels.chunks(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum();
    println!("{path}: {w}x{h} at t = {t}, total light {total}");
}

/// The same moment drawn by the CPU renderer (no graphics card used at all)
fn still_cpu(path: &str, w: u32, h: u32, t: f32, scene: &'static Scene, opts: &Opts, demo: bool) {
    let mut opts = opts.clone();
    opts.insert("still".into(), "1".into());
    let target = Target { format: wgpu::TextureFormat::Rgba8Unorm, px_w: w, px_h: h, dpr: scale_arg() };
    let Some(mut painter) = scene.make_cpu(target, &opts) else { fail(&format!("{} has no CPU renderer yet (with these options)", scene.name)) };
    let (mut apps, now) = (Apps::default(), 10.0);
    if demo {
        apps.on(Reaction::Lanterns(demo_apps()), 0.0);
        apps.on(Reaction::Pulse { source: "discord".into(), colour: [88, 101, 242], afterglow: 6.0 }, now - 2.0);
    }
    let mut frame = Frame::new(w as usize, h as usize);
    // --run-in s: first draw the s seconds before t at the CPU frame rate, as
    // the wallpaper does live (what a painter keeps between frames shows)
    let args: Vec<String> = std::env::args().collect();
    let run_in = args.iter().position(|a| a == "--run-in").and_then(|i| args.get(i + 1)?.parse::<f64>().ok()).unwrap_or(0.0);
    let fps = scene.cpu_rate(&opts).map_or(15, |r| r.fps) as f64;
    for k in (1..=(run_in * fps) as u32).rev() {
        painter.paint_cpu(&mut frame, &Look { t: t as f64 - k as f64 / fps, now, apps: &apps, cursor: None });
    }
    painter.paint_cpu(&mut frame, &Look { t: t as f64, now, apps: &apps, cursor: None });
    if std::env::args().any(|a| a == "--corners") {
        corners_cpu(&mut frame, scene, &opts);
    }
    save_png(path, w, h, t, &frame.rgba());
}

/// --scale s: the monitor's display scale for a still (1 by default)
fn scale_arg() -> f32 {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == "--scale").and_then(|i| args.get(i + 1)?.parse::<f32>().ok()).unwrap_or(1.0)
}

/// What a still measures for comparing (tools/references.js at the tag v0.1.25 measure): its
/// light (mean of (r + g + b) / 3 over every pixel, 0..255) and the mean red,
/// green and blue of each of 32 x 18 boxes (18 x 32 on a portrait picture)
pub struct Measure {
    pub light: f64,
    pub grid: Vec<f64>,
    /// every pixel's red, green and blue
    pub px: Vec<u8>,
}

fn measure(path: &str) -> Measure {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")))));
    let mut reader = decoder.read_info().unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    let (w, h) = (info.width as usize, info.height as usize);
    let n = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => fail(&format!("{path}: only RGB or RGBA pictures")),
    };
    let (gx, gy) = if h > w { (18, 32) } else { (32, 18) };
    let mut total = 0.0;
    let mut sums = vec![0.0f64; gx * gy * 3];
    let mut counts = vec![0.0f64; gx * gy];
    for y in 0..h {
        for x in 0..w {
            let p = &buf[(y * w + x) * n..(y * w + x) * n + 3];
            total += p[0] as f64 + p[1] as f64 + p[2] as f64;
            let b = (y * gy / h) * gx + x * gx / w;
            for k in 0..3 {
                sums[b * 3 + k] += p[k] as f64;
            }
            counts[b] += 1.0;
        }
    }
    let grid = sums.iter().enumerate().map(|(i, s)| (s / counts[i / 3].max(1.0)).round()).collect();
    let px = buf.chunks(n).take(w * h).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Measure { light: total / (w * h * 3) as f64, grid, px }
}

/// How far two stills are apart (tools/references.js at the tag v0.1.25 compare): the light
/// ratio a / b, and the mean difference over the boxes as a share of the brighter one
fn compare(a: &str, b: &str) {
    let (ma, mb) = (measure(a), measure(b));
    let ratio = if mb.light > 0.0 { ma.light / mb.light } else if ma.light > 0.0 { f64::INFINITY } else { 1.0 };
    let (mut d, mut m) = (0.0, 0.0);
    for (x, y) in ma.grid.iter().zip(&mb.grid) {
        d += (x - y).abs();
        m += x.max(*y);
    }
    let diff = if m > 0.0 { d / m } else { 0.0 };
    // and pixel by pixel (not part of the pass mark: glyph edges may differ by a level)
    let (mut pd, mut pm) = (0.0, 0.0);
    for (x, y) in ma.px.iter().zip(&mb.px) {
        pd += (*x as f64 - *y as f64).abs();
        pm += (*x).max(*y) as f64;
    }
    let pass = (ratio - 1.0).abs() <= 0.03 && diff < 0.05;
    println!("light {:.3} vs {:.3}: ratio {ratio:.3}, mean difference {:.1}%, per pixel {:.1}%  {}", ma.light, mb.light, diff * 100.0, if pm > 0.0 { pd / pm * 100.0 } else { 0.0 }, if pass { "same" } else { "DIFFERENT" });
}

/// --corners on a CPU still: the same as the graphics card's, laid over in memory
fn corners_cpu(frame: &mut Frame, scene: &'static Scene, opts: &Opts) {
    use afterglow_native::overlay::{Overlay, View};
    let args: Vec<String> = std::env::args().collect();
    let cursor = args.iter().position(|a| a == "--cursor").and_then(|i| Some((args.get(i + 1)?.parse::<f32>().ok()?, args.get(i + 2)?.parse::<f32>().ok()?)));
    let stop = args.iter().position(|a| a == "--at").and_then(|i| args.get(i + 1)?.parse::<f64>().ok()).unwrap_or(4.0);
    let scale = scale_arg();
    let mut overlay = Overlay::new(None, wgpu::TextureFormat::Rgba8Unorm, 1, Box::new(stand_in_state), Box::new(|action| Ok(action.to_string())), Box::new(|| {}));
    overlay.set_wall(scene.name, opts.get("tint").map_or("", String::as_str));
    for (name, value) in corner_events() {
        overlay.event(name, &value, 0.0);
    }
    let v = View { w: frame.w as f32 / scale, h: frame.h as f32 / scale, d: scale };
    let mut at = 0.0;
    while at < stop {
        overlay.tick(at);
        overlay.frame(None, 0, v, cursor.filter(|_| at >= 1.0), false, false, at);
        std::thread::sleep(Duration::from_millis(3)); // the stand-in app answers on its own thread
        at += 0.05;
    }
    let wall = Frame { w: frame.w, h: frame.h, px: frame.px.clone() };
    overlay.paint_cpu(frame, 0, v, &wall);
}

/// --edge-still: an edge strip at the scripted moment (edge::sample_still),
/// laid over dark grey, so both its light and its see-through parts show
fn edge_still(path: &str, look: &str, side: &str, w: usize, h: usize, dpr: f64, at: f64, grey: u8, jobs: bool, rest: Option<f64>) {
    use afterglow_native::edge;
    // (--rest x: the cursor rests x px along a bottom edge, 6 px in)
    let rest = rest.map(|x| (x, h as f64 / dpr - 6.0));
    let px = if jobs { edge::sample_jobs_still(look, side, w, h, dpr, at, rest) } else { edge::sample_still(look, side, w, h, dpr, at) };
    let rgba: Vec<u8> = edge::over(&px, [grey; 3]).chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    afterglow_native::headless::save_png(std::path::Path::new(path), w as u32, h as u32, &rgba).unwrap_or_else(|e| fail(&e));
}

/// --edge: a strip along `side` of every monitor with three apps waiting, as
/// the app shows them; rest the cursor on one to mark it seen
#[cfg(windows)]
fn edge_live(look: &str, side: &str, seconds: Option<f32>, jobs: bool) {
    use afterglow_native::edge::{Item, Look};
    use afterglow_native::strips::{self, Strips};
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let told = seen.clone();
    let on_seen = std::sync::Arc::new(move |source: String| {
        println!("seen: {source}");
        told.lock().unwrap().push(source);
    });
    let strips = Strips::open(on_seen).unwrap_or_else(|e| fail(&e));
    let mut items: Vec<Item> = demo_app_items();
    if jobs {
        // one failed and two at work, as the app sends them (jobs.rs), and the apps after them
        items = [("drift", "failed", [255, 70, 60]), ("render", "running", [190, 225, 255]), ("notes", "running", [190, 225, 255])]
            .iter()
            .map(|(name, kind, colour)| Item { source: format!("job:{name}"), colour: *colour, kind: kind.to_string(), name: name.to_string() })
            .chain(demo_app_items())
            .collect();
    }
    let mut placed = Vec::new();
    for (i, m) in wall::monitors().iter().enumerate() {
        let deep = (130.0 * m.scale).round() as u32;
        let r = match side {
            "top" => strips::Rect { x: m.x, y: m.y, w: m.w, h: deep, scale: m.scale },
            "left" => strips::Rect { x: m.x, y: m.y, w: deep, h: m.h, scale: m.scale },
            "right" => strips::Rect { x: m.x + (m.w - deep) as i32, y: m.y, w: deep, h: m.h, scale: m.scale },
            // above a 48 px taskbar
            _ => strips::Rect { x: m.x, y: m.y + m.h as i32 - deep as i32 - (48.0 * m.scale) as i32, w: m.w, h: deep, scale: m.scale },
        };
        strips.add(i as u32, r).unwrap_or_else(|e| fail(&e));
        strips.window(i as u32, true);
        placed.push((i as u32, r));
    }
    println!("{} strip(s), {look} at the {side}; reduced motion: {}", placed.len(), strips::reduced_motion());
    let start = Instant::now();
    let mut last_stats = Instant::now();
    while seconds.is_none_or(|s| start.elapsed().as_secs_f32() < s) {
        for (id, _) in &placed {
            strips.look(*id, Look { items: items.clone(), shown: true, look: look.into(), side: side.into(), strength: "soft".into() });
        }
        // the cursor, as the app's cursor loop tells it (CSS px within each strip)
        for _ in 0..20 {
            let mut p = windows::Win32::Foundation::POINT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
            }
            for (id, r) in &placed {
                let inside = p.x >= r.x && p.y >= r.y && p.x < r.x + r.w as i32 && p.y < r.y + r.h as i32;
                strips.cursor(*id, inside.then(|| ((p.x - r.x) as f32 / r.scale, (p.y - r.y) as f32 / r.scale)));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if start.elapsed().as_secs() % 8 == 0 && !jobs {
            strips.pop(&items[0].source);
        }
        if last_stats.elapsed() >= Duration::from_secs(5) {
            let (private, ws) = wall::memory_mb();
            println!("private {private:.1} MB, working set {ws:.1} MB, CPU {:.2} s", wall::cpu_seconds());
            last_stats = Instant::now();
        }
        items.retain(|i| !seen.lock().unwrap().contains(&i.source));
        // seen ones come back after a while, so there's always something to try
        if items.len() < 3 && start.elapsed().as_secs() % 20 == 0 && !jobs {
            seen.lock().unwrap().clear();
            items = demo_app_items();
        }
    }
}
