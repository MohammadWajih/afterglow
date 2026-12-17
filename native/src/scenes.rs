//! The wallpapers. Each is a `Scene`: a name and how to make its `Painter` for
//! one monitor. A painter works out a frame (the numbers its shaders read, the
//! reactions, which waiting app the cursor is on) and draws it.

use crate::apps::Apps;
use crate::cpu::Frame;
use crate::gpu::Gpu;
use std::collections::HashMap;

/// A wallpaper's options, as its web version takes them in the URL (tint, look ...)
pub type Opts = HashMap<String, String>;

mod attractor;
mod blackcat;
mod blackhole;
mod blackholetrails;
mod circuit;
mod clock;
mod clockfonts;
pub mod clockstyles;
pub mod clocktime;
mod dashboard;
mod eventhorizon;
mod crtclock;
mod glowclock;
mod sysfont;
mod circuitboard;
mod constellation;
mod currents;
mod glow;
mod impossible;
mod jellyfish;
mod magnet;
mod night;
mod paws;
mod points;
mod radar;
mod sakura;
mod sheen;
mod silicon;
mod silk;
mod sprites;
mod startrails;
mod strands;
mod techy;
mod worldmap;

/// What a painter is given each frame
pub struct Look<'a> {
    /// the scene's clock, seconds (starts at 20 like the web versions)
    pub t: f64,
    /// real seconds, the clock the reactions run on
    pub now: f64,
    pub apps: &'a Apps,
    /// the cursor on this monitor, CSS px from its top-left, when it is over the desktop
    pub cursor: Option<(f32, f32)>,
}

/// What a painter draws into: one monitor's picture
#[derive(Clone, Copy)]
pub struct Target {
    pub format: wgpu::TextureFormat,
    pub px_w: u32,
    pub px_h: u32,
    /// the monitor's display scale: characters keep their size in CSS px
    pub dpr: f32,
}

pub trait Painter {
    /// Work out this frame and draw it into `target`. Returns the waiting app under the cursor.
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String>;
    /// The same frame drawn on the CPU into `frame` (a painter made by its
    /// scene's `cpu.make`). Scene state, reactions, waiting apps and the hover
    /// test are the same as `paint`'s; only the drawing differs.
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        let _ = (frame, look);
        None
    }
    /// Which of its palette's hues it wears, when it picks one itself (the big
    /// jellyfish): the corner clock and the hover corners match it
    fn hue(&self) -> Option<usize> {
        None
    }
}

/// Where a frame goes: the graphics card's picture, or a picture in memory
/// (the CPU renderer). A painter that can do both works out its frame once
/// and hands this to its drawing blocks (`night::Grid`, `sprites::Sprites`).
pub enum Out<'a> {
    Gpu(&'a Gpu<'a>, &'a wgpu::TextureView),
    Cpu(&'a mut Frame),
}

impl Out<'_> {
    /// The graphics device, when drawing on it
    pub fn gpu(&self) -> Option<&Gpu<'_>> {
        match self {
            Out::Gpu(gpu, _) => Some(gpu),
            Out::Cpu(_) => None,
        }
    }
}

/// What a painter is made with: the graphics device, or None for the CPU renderer
pub type Device<'a> = Option<&'a Gpu<'a>>;

pub struct Scene {
    pub name: &'static str,
    /// the most frames a second it is worth drawing (the web version's own rate)
    pub fps: u32,
    pub make: fn(&Gpu, Target, &Opts) -> Box<dyn Painter>,
    /// its CPU renderer, for the wallpapers that have one so far
    pub cpu: Option<Cpu>,
}

/// A wallpaper's CPU renderer
#[derive(Clone, Copy)]
pub struct Cpu {
    /// make a painter that draws with `paint_cpu`; None when these options
    /// (a look or a view) have no CPU version yet
    pub make: fn(Target, &Opts) -> Option<Box<dyn Painter>>,
    /// its frame rate on the CPU (lower than on the graphics card)
    pub fps: u32,
    /// slowed down on the CPU (DEC-2): a heavy wallpaper gets a lower frame
    /// rate, or less detail, to keep it near 15% of a core at 1080p
    pub slowed: bool,
    /// when the looks differ (the black hole's views): the rate for these options
    pub by_look: Option<fn(&Opts) -> CpuRate>,
}

/// How fast a wallpaper draws on the CPU, and whether that is slowed down
/// from what it would be (DEC-2), for Settings to say so on its card
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuRate {
    pub fps: u32,
    pub slowed: bool,
}

impl Scene {
    /// Its frame rate on the CPU for these options (never more than on the
    /// graphics card); None when it has no CPU version
    pub fn cpu_rate(&self, opts: &Opts) -> Option<CpuRate> {
        let c = self.cpu?;
        let rate = c.by_look.map_or(CpuRate { fps: c.fps, slowed: c.slowed }, |f| f(opts));
        Some(CpuRate { fps: rate.fps.min(self.fps), ..rate })
    }

    /// A CPU painter for these options, if there is one
    pub fn make_cpu(&self, to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
        (self.cpu?.make)(to, opts)
    }
}

pub const ALL: &[Scene] = &[
    Scene { name: "jellyfish", fps: 30, make: jellyfish::jellyfish, cpu: Some(Cpu { make: jellyfish::jellyfish_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "big-jellyfish", fps: 30, make: jellyfish::big_jellyfish, cpu: Some(Cpu { make: jellyfish::big_jellyfish_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "satin", fps: 20, make: sheen::satin, cpu: Some(Cpu { make: sheen::satin_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "marble", fps: 20, make: sheen::marble, cpu: Some(Cpu { make: sheen::marble_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "planet", fps: 20, make: sheen::planet, cpu: Some(Cpu { make: sheen::planet_cpu, fps: 10, slowed: false, by_look: None }) },
    Scene { name: "blackcat", fps: 20, make: blackcat::blackcat, cpu: Some(Cpu { make: blackcat::blackcat_cpu, fps: 10, slowed: false, by_look: None }) },
    Scene { name: "worldmap", fps: 15, make: worldmap::worldmap, cpu: Some(Cpu { make: worldmap::worldmap_cpu, fps: 10, slowed: false, by_look: None }) },
    Scene { name: "ink", fps: 20, make: sheen::ink, cpu: Some(Cpu { make: sheen::ink_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "shimmer", fps: 20, make: glow::shimmer, cpu: Some(Cpu { make: glow::shimmer_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "pond", fps: 20, make: glow::pond, cpu: Some(Cpu { make: glow::pond_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "undersea", fps: 20, make: glow::undersea, cpu: Some(Cpu { make: glow::undersea_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "cloudsea", fps: 20, make: glow::cloudsea, cpu: Some(Cpu { make: glow::cloudsea_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "paws", fps: 15, make: paws::paws, cpu: Some(Cpu { make: paws::paws_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "radar", fps: 20, make: radar::radar, cpu: Some(Cpu { make: radar::radar_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "dashboard", fps: 15, make: dashboard::dashboard, cpu: Some(Cpu { make: dashboard::dashboard_cpu, fps: 10, slowed: false, by_look: None }) },
    Scene { name: "impossible", fps: 20, make: impossible::impossible, cpu: Some(Cpu { make: impossible::impossible_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "silicon", fps: 20, make: silicon::stacked_chips, cpu: Some(Cpu { make: silicon::stacked_chips_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "silicon-processor", fps: 20, make: silicon::processor_chip, cpu: Some(Cpu { make: silicon::processor_chip_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "silicon-dark", fps: 20, make: silicon::in_the_dark, cpu: Some(Cpu { make: silicon::in_the_dark_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "circuit", fps: 20, make: circuit::circuit, cpu: Some(Cpu { make: circuit::circuit_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "currents", fps: 20, make: currents::currents, cpu: Some(Cpu { make: currents::currents_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "magnet", fps: 20, make: magnet::magnet, cpu: Some(Cpu { make: magnet::magnet_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "sakura", fps: 20, make: sakura::sakura, cpu: Some(Cpu { make: sakura::sakura_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "constellation", fps: 15, make: constellation::constellation, cpu: Some(Cpu { make: constellation::constellation_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "eventhorizon", fps: 20, make: eventhorizon::eventhorizon, cpu: Some(Cpu { make: eventhorizon::eventhorizon_cpu, fps: 10, slowed: false, by_look: None }) },
    Scene { name: "blackhole", fps: 20, make: black_hole, cpu: Some(Cpu { make: black_hole_cpu, fps: 15, slowed: false, by_look: Some(black_hole_cpu_rate) }) },
    Scene { name: "startrails", fps: 20, make: startrails::startrails, cpu: Some(Cpu { make: startrails::startrails_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "clock", fps: 30, make: clock::clock, cpu: Some(Cpu { make: clock::clock_cpu, fps: 15, slowed: false, by_look: None }) },
    Scene { name: "attractor", fps: 20, make: attractor::attractor, cpu: Some(Cpu { make: attractor::attractor_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "silk", fps: 20, make: silk::silk, cpu: Some(Cpu { make: silk::silk_cpu, fps: 6, slowed: true, by_look: None }) },
    Scene { name: "drape", fps: 20, make: silk::drape, cpu: Some(Cpu { make: silk::drape_cpu, fps: 6, slowed: true, by_look: None }) },
];

pub fn by_name(name: &str) -> Option<&'static Scene> {
    ALL.iter().find(|s| s.name == name)
}

/// The black hole's views: trails (the default) and sweep are lines, gargantua is characters
fn black_hole(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    if opts.get("view").is_some_and(|v| v == "gargantua") { blackhole::gargantua(gpu, to, opts) } else { blackholetrails::trails(gpu, to, opts) }
}

/// The same on the CPU: trails and sweep as added-up lines (blackholetrails/cpu.rs), gargantua as characters
fn black_hole_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    if opts.get("view").is_some_and(|v| v == "gargantua") { blackhole::gargantua_cpu(to, opts) } else { blackholetrails::trails_cpu(to, opts) }
}

/// The black hole's CPU rate by view: gargantua (characters) is light; trails
/// and sweep (lines) are slowed and draw less (blackholetrails.rs `View::cpu_*`)
fn black_hole_cpu_rate(opts: &Opts) -> CpuRate {
    match opts.get("view").map(String::as_str) {
        Some("gargantua") => CpuRate { fps: 15, slowed: false },
        Some("sweep") => CpuRate { fps: 6, slowed: true },
        _ => CpuRate { fps: 5, slowed: true },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::Reaction;

    /// Every wallpaper with a CPU renderer draws something, with waiting apps and a
    /// message, at a landscape, a portrait and a 2x size. Needs no graphics card.
    #[test]
    fn cpu_wallpapers_draw() {
        let mut apps = Apps::default();
        apps.on(Reaction::Lanterns(vec![("whatsapp".into(), [37, 211, 102]), ("gmail".into(), [234, 67, 53])]), 0.0);
        apps.on(Reaction::Pulse { source: "discord".into(), colour: [88, 101, 242], afterglow: 6.0 }, 8.0);
        let mut drawn = 0;
        for scene in ALL.iter().filter(|s| s.cpu.is_some()) {
            for (w, h, dpr) in [(480, 270, 1.0), (270, 480, 1.0), (640, 360, 2.0)] {
                // (a still: a wallpaper that fades in shows its whole picture at once)
                let mut opts = Opts::from([("still".to_string(), "1".to_string())]);
                if scene.name == "blackhole" {
                    opts.insert("view".into(), "gargantua".into());
                }
                let to = Target { format: wgpu::TextureFormat::Rgba8Unorm, px_w: w, px_h: h, dpr };
                let mut painter = scene.make_cpu(to, &opts).unwrap_or_else(|| panic!("{} has no CPU painter", scene.name));
                let mut frame = Frame::new(w as usize, h as usize);
                for t in [20.0, 30.0] {
                    painter.paint_cpu(&mut frame, &Look { t, now: 10.0, apps: &apps, cursor: Some((10.0, 10.0)) });
                }
                assert!(frame.px.iter().any(|&p| p != 0), "{} drew nothing at {w}x{h}", scene.name);
                drawn += 1;
            }
        }
        assert!(drawn >= 30);
    }

    #[test]
    fn every_black_hole_view_has_a_cpu_version() {
        let to = Target { format: wgpu::TextureFormat::Rgba8Unorm, px_w: 64, px_h: 64, dpr: 1.0 };
        for view in ["trails", "sweep", "gargantua"] {
            let opts: Opts = [("view".to_string(), view.to_string())].into();
            assert!(by_name("blackhole").and_then(|s| s.make_cpu(to, &opts)).is_some(), "{view}");
        }
    }
}
