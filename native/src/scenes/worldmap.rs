//! The world map wallpaper: the Earth's real lights at night (NASA's Black
//! Marble), as characters on black. The lights follow each place's own
//! evening (full at night, specks by day) or are always on. A message's
//! colour spreads from a big city through the lights round it; a waiting app
//! lights up a whole country in its colour, drawn in ring characters.
//!
//! One painter for both renderers: each frame it works out every character
//! cell on the CPU (its light, its character, and a cell-sized picture of the
//! glow behind), then the graphics card (worldmap.wgsl) or the CPU
//! (worldmap/cpu.rs) turns the same cells into pixels.
//!
//!   ?tint=green|cool|warm|grey|pink (green, the brand's, is the default)    ?lights=always

pub(super) mod cpu;
mod data;
mod geo;
pub(super) mod glow;
mod lands;

use super::{Device, Look, Opts, Out, Painter, Target, clocktime, night};
use crate::apps::{Apps, ECHO_LIGHT, Fresh};
use crate::cpu::Frame;
use crate::gpu::{Dims, FULL, FontSize, Gpu, Layers, PassSpec};
use crate::noise::{hash, smooth, vnoise};
use lands::{Ground, LIT, Land, Times};
use std::f32::consts::TAU;

type Rgb = [f32; 3];

/// A fine grid: the map needs every cell it can get
const FONT: FontSize = FontSize { rows: 175.0, min: 5.0, max: 9.0, line: 1.0 };
/// The map's characters by brightness, the faint specks' second character,
/// then a waiting app's rings
const GLYPHS: &str = ".:-=+*#%@'·°oO0";
const RAMP: [char; 9] = ['.', ':', '-', '=', '+', '*', '#', '%', '@'];
/// A waiting app's country is drawn in these instead, by brightness (a level
/// picks one of its characters per cell): it reads as that app's even where
/// its colour is close to the map's own
const RINGS: [&str; 9] = [".", "·°", "°o", "oo", "oO", "OO", "O0", "00", "0@"];
/// The countries waiting apps take, in this order: middle-sized ones, spread
/// over the world. (A country says nothing about where a message is from.)
const COUNTRIES: [&str; 20] = ["SAU", "MEX", "JPN", "ZAF", "ARG", "DEU", "THA", "NGA", "IND", "COL", "TUR", "PHL", "MAR", "PER", "KAZ", "ESP", "TZA", "SWE", "NZL", "GBR"];
/// Under this brightness (0..1) light breaks up into scattered specks
const SPECK: f32 = 0.3;
/// How much of a place's light is left by day
const DAY: f32 = 0.14;
/// How much of the land's glow may fall on water (gulfs and inland seas stay dark)
const SEA_KEEP: f32 = 0.1;
/// Where the land's colour starts turning into a city centre's white
const TO_CITY: f32 = 0.85;
/// How many of the biggest cities get a point of light with a halo
const HALOS: usize = 18;
/// How often the glow behind the characters is worked out again, seconds:
/// while nothing is happening (the lights drift far slower than that), while
/// an app waits (its country breathes over five seconds), and while a
/// reaction runs (a soft halo a frame behind its characters doesn't show)
const GLOW_EVERY: f64 = 1.0;
const GLOW_EVERY_WAITING: f64 = 0.25;
const GLOW_EVERY_BUSY: f64 = 0.12;
/// How long the lights' levels stand before the sun is looked up again, ms
/// (it moves a quarter of a degree a minute)
const SUN_EVERY: f64 = 20_000.0;

/// A palette: the map's dim light and its land light at the top of the map
/// and at the bottom, and a city centre's near-white
struct Palette {
    dim: [Rgb; 2],
    land: [Rgb; 2],
    city: Rgb,
}

/// palettes.js WORLDMAP
fn palette(opts: &Opts) -> Palette {
    // one colour for the whole map
    let flat = |dim: Rgb, land: Rgb, city: Rgb| Palette { dim: [dim, dim], land: [land, land], city };
    // a colour that changes from the top of the map to the bottom, dimmed for the faint light
    let fade = |top: Rgb, bottom: Rgb, city: Rgb| Palette { dim: [top.map(|v| v * 0.55), bottom.map(|v| v * 0.55)], land: [top, bottom], city };
    // the default is the brand's green (`tint=green` asks for it by name)
    match opts.get("tint").map_or("green", String::as_str) {
        "cool" => flat([0.14, 0.14, 0.7], [0.25, 0.85, 1.0], [0.92, 1.0, 1.0]),
        "warm" => flat([0.55, 0.3, 0.08], [1.0, 0.8, 0.4], [1.0, 0.98, 0.9]),
        "grey" => fade([0.9, 0.94, 1.0], [0.62, 0.68, 0.8], [1.0, 1.0, 1.0]),
        "pink" => fade([1.0, 0.5, 0.72], [0.5, 0.36, 1.0], [1.0, 0.9, 0.82]),
        _ => flat([0.3, 0.56, 0.43], [0.2, 1.0, 0.6], [0.92, 1.0, 0.96]),
    }
}

fn mix3(a: Rgb, b: Rgb, f: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// One of the biggest cities
struct City {
    /// its cell, and the cell's middle in CSS px
    i: usize,
    x: f32,
    y: f32,
    /// how big it is, 0..1
    size: f32,
    /// where in its slow breathing it is
    phase: f32,
}

/// The map on one screen: everything that only changes with the screen's size
struct World {
    cols: usize,
    rows: usize,
    /// a cell and the screen, CSS px
    cw: f32,
    ch: f32,
    w: f32,
    h: f32,
    /// the whole world (else a crop round the time zone)
    whole: bool,
    /// where the map's top is and how tall it is, CSS px
    map_y: f32,
    map_h: f32,
    // ---- per cell ----
    /// on the map (not in the black round it)
    on: Vec<bool>,
    /// latitude and longitude, radians
    lat: Vec<f32>,
    lon: Vec<f32>,
    /// its light: 0 dark, 1 and a little over at a city centre
    data: Vec<f32>,
    /// how much of a big city it is
    core: Vec<f32>,
    /// under 0.5: water (or off the map)
    land: Vec<f32>,
    /// its own phase, 0..TAU: cells twinkle, and come and go, each at its own moment
    phase: Vec<f32>,
    /// its country's number (0: none)
    country: Vec<u8>,
    /// how much of the land's glow and of a halo it lets through
    mask: Vec<f32>,
    // ---- lists ----
    /// the cells with any light
    lit: Vec<u32>,
    /// each row's dim and land colours
    row_dim: Vec<Rgb>,
    row_land: Vec<Rgb>,
    /// the biggest cities, brightest first
    cities: Vec<City>,
    /// the countries waiting apps take, in order
    lands: Vec<Land>,
    /// sizes given in rows keep their size on screen when the grid is finer
    scale: f32,
    spot_scale: f32,
}

impl World {
    fn new(d: &Dims, pal: &Palette, lon_here: f64) -> World {
        let earth = data::Earth::load();
        let mut world = World::laid_out(d, &earth, lon_here, 0.0);
        // a crop is moved up or down so its lit part sits in the middle of the screen
        if !world.whole {
            let dy = world.off_centre();
            if dy != 0.0 {
                world = World::laid_out(d, &earth, lon_here, dy);
            }
        }
        let down = |r: usize| ((r as f32 * world.ch - world.map_y) / world.map_h).clamp(0.0, 1.0);
        world.row_land = (0..world.rows).map(|r| mix3(pal.land[0], pal.land[1], down(r))).collect();
        world.row_dim = (0..world.rows).map(|r| mix3(pal.dim[0], pal.dim[1], down(r))).collect();
        world.find_cities();
        world.find_countries(&earth);
        world.find_lands();
        world.find_mask();
        world
    }

    /// Every cell's place on the Earth and what it sees there
    fn laid_out(d: &Dims, earth: &data::Earth, lon_here: f64, dy: f64) -> World {
        let (cols, rows) = (d.cols as usize, d.rows as usize);
        let n = cols * rows;
        let (cw, ch) = (d.cw as f64, d.ch as f64);
        let map = geo::Map::new(d.w as f64, d.h as f64, lon_here, dy);
        let mut world = World {
            cols,
            rows,
            cw: d.cw,
            ch: d.ch,
            w: d.w,
            h: d.h,
            whole: map.whole,
            map_y: map.y as f32,
            map_h: map.h as f32,
            on: vec![false; n],
            lat: vec![0.0; n],
            lon: vec![0.0; n],
            data: vec![0.0; n],
            core: vec![0.0; n],
            land: vec![0.0; n],
            phase: vec![0.0; n],
            country: vec![0; n],
            mask: Vec::new(),
            lit: Vec::new(),
            row_dim: Vec::new(),
            row_land: Vec::new(),
            cities: Vec::new(),
            lands: Vec::new(),
            scale: (d.h / (d.ch * 90.0)).max(1.0),
            spot_scale: ((d.w * d.h).sqrt() / (d.ch * 120.0)).max(1.0) * if map.whole { 1.0 } else { 1.25 },
        };
        for r in 0..rows {
            for c in 0..cols {
                let Some((lat, lon)) = map.place((c as f64 + 0.5) * cw, (r as f64 + 0.5) * ch) else { continue };
                let i = r * cols + c;
                let (wx, wy) = map.footprint(cw, ch, lat);
                let seen = earth.see(lat, lon, wx, wy);
                world.on[i] = true;
                world.lat[i] = lat.to_radians() as f32;
                world.lon[i] = lon.to_radians() as f32;
                world.land[i] = smooth(8.6, 12.0, seen.ground);
                // dim light on a log curve (towns and roads count), how much
                // of the cell is lit at all, and its brightest point
                let level = (1.0 + seen.mean / 255.0 * 80.0).ln() / 81f32.ln();
                world.data[i] = (0.75 * level + 0.35 * seen.lit.powf(0.8) + 0.25 * ((seen.peak - 40.0) / 215.0).max(0.0)).min(1.4);
                // a bright point in bright surroundings: a big city
                world.core[i] = seen.peak / 255.0 * (seen.mean / 70.0).min(1.0);
                world.phase[i] = hash(c as i32, r as i32, 7) as f32 * TAU;
                if world.data[i] > 0.0 {
                    world.lit.push(i as u32);
                }
            }
        }
        world
    }

    /// How far (CSS px, whole rows) the lit rows of a crop are from the middle of the screen
    fn off_centre(&self) -> f64 {
        let lit_row = |r: usize| (0..self.cols).filter(|c| self.data[r * self.cols + c] > 0.3).count() as f32 > self.cols as f32 * 0.01;
        let (Some(first), Some(last)) = ((0..self.rows).find(|&r| lit_row(r)), (0..self.rows).rev().find(|&r| lit_row(r))) else { return 0.0 };
        let ch = self.ch as f64;
        ((self.h as f64 / 2.0 - (first + last + 1) as f64 / 2.0 * ch) / ch).round() * ch
    }

    /// The biggest cities, brightest first, none closer than 5 rows to a brighter one
    fn find_cities(&mut self) {
        let mut found: Vec<usize> = (0..self.core.len()).filter(|&i| self.core[i] > 0.42).collect();
        found.sort_by(|&a, &b| self.core[b].total_cmp(&self.core[a]));
        for i in found {
            let (x, y) = self.middle(i);
            if self.cities.iter().any(|k| (k.x - x).hypot(k.y - y) < self.ch * 5.0) {
                continue;
            }
            self.cities.push(City { i, x, y, size: ((self.core[i] - 0.42) / 0.5).min(1.0), phase: hash(i as i32, 9, 2) as f32 * TAU });
            if self.cities.len() == 70 {
                break;
            }
        }
    }

    /// The middle of a cell, CSS px
    fn middle(&self, i: usize) -> (f32, f32) {
        (((i % self.cols) as f32 + 0.5) * self.cw, ((i / self.cols) as f32 + 0.5) * self.ch)
    }

    fn find_countries(&mut self, earth: &data::Earth) {
        for i in 0..self.country.len() {
            if self.on[i] && (self.land[i] >= 0.5 || self.data[i] >= LIT) {
                self.country[i] = earth.country(self.lat[i].to_degrees() as f64, self.lon[i].to_degrees() as f64);
            }
        }
        // the borders are coarse: a lit cell just off a coast belongs to the country beside it
        for _ in 0..2 {
            let before = self.country.clone();
            for i in 0..before.len() {
                if before[i] != 0 || self.data[i] < LIT {
                    continue;
                }
                let (c, r) = ((i % self.cols) as i32, (i / self.cols) as i32);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                    let (x, y) = (c + dx, r + dy);
                    if x >= 0 && y >= 0 && x < self.cols as i32 && y < self.rows as i32 && before[y as usize * self.cols + x as usize] != 0 {
                        self.country[i] = before[y as usize * self.cols + x as usize];
                        break;
                    }
                }
            }
        }
    }

    fn ground(&self) -> Ground<'_> {
        Ground { cols: self.cols, rows: self.rows, aspect: self.cw / self.ch, data: &self.data }
    }

    /// The countries waiting apps take: the listed ones that show. A crop
    /// shows few of them, so there the best-lit other countries in view fill
    /// the list up to ten.
    fn find_lands(&mut self) {
        let make = |id: u8| lands::land(&self.ground(), &self.country, &self.core, id, self.cw, self.ch);
        let in_view = |l: &Land| self.whole || (l.x > self.w * 0.08 && l.x < self.w * 0.92 && l.y > self.h * 0.06 && l.y < self.h * 0.88);
        let mut found: Vec<Land> = COUNTRIES.iter().filter_map(|code| data::number(code)).filter_map(make).filter(in_view).collect();
        if !self.whole && found.len() < 10 {
            let mut others: Vec<Land> = (1..=data::countries() as u8).filter(|id| !found.iter().any(|l| l.id == *id)).filter_map(make).collect();
            others.sort_by(|a, b| b.cells.len().cmp(&a.cells.len()));
            // (with nothing in view at all, any country on the screen will do)
            let any_will_do = found.is_empty() && !others.iter().any(in_view);
            for l in others {
                if found.len() >= 10 {
                    break;
                }
                if any_will_do || in_view(&l) {
                    found.push(l);
                }
            }
        }
        self.lands = found;
    }

    /// The land lets all of a glow through, the sea a tenth; softened a
    /// little (a Gaussian of 0.45 rows), so coasts are not stair steps
    fn find_mask(&mut self) {
        let (cols, rows) = (self.cols, self.rows);
        let hard: Vec<f32> = (0..cols * rows).map(|i| if self.on[i] && self.land[i] < 0.5 { SEA_KEEP } else { 1.0 }).collect();
        // the weight of a neighbouring cell, `step` rows away
        let side = |step: f32| (-step * step / (2.0 * 0.45 * 0.45)).exp();
        let (wx, wy) = (side(self.cw / self.ch), side(1.0));
        let mut across = vec![0.0; cols * rows];
        for r in 0..rows {
            for c in 0..cols {
                let at = |c: usize| hard[r * cols + c];
                across[r * cols + c] = (at(c) + wx * (at(c.saturating_sub(1)) + at((c + 1).min(cols - 1)))) / (1.0 + 2.0 * wx);
            }
        }
        self.mask = (0..cols * rows)
            .map(|i| {
                let (c, r) = (i % cols, i / cols);
                let at = |r: usize| across[r * cols + c];
                (at(r) + wy * (at(r.saturating_sub(1)) + at((r + 1).min(rows - 1)))) / (1.0 + 2.0 * wy)
            })
            .collect();
    }

    /// Travel times for a message's colour from the cell (c, r): as far as 15 rows of lit cells
    fn spread_from(&self, c: usize, r: usize) -> (Times, f32) {
        let reach = 15.0 * self.scale;
        let rows = (reach / 0.9).ceil() as usize;
        let cols = (rows as f32 * self.ch / self.cw).ceil() as usize;
        let (x0, y0) = (c.saturating_sub(cols), r.saturating_sub(rows));
        let (x1, y1) = ((c + cols).min(self.cols - 1), (r + rows).min(self.rows - 1));
        (lands::travel(&self.ground(), (x0, y0, x1 - x0 + 1, y1 - y0 + 1), (c, r), reach, |_| true), reach)
    }
}

/// A message on its way out from a city
struct Spread {
    /// which message: its arrival time's bits
    key: u64,
    /// the city's cell
    c: usize,
    r: usize,
    times: Times,
    reach: f32,
}

/// The glow behind the characters, at the size of the character grid
struct GlowLayer {
    /// what the cells give it: the land's and the sea's wash, and the bloom twice (it is blurred two ways)
    wash_land: Vec<glow::Px>,
    wash_sea: Vec<glow::Px>,
    bloom: Vec<glow::Px>,
    bloom_wide: Vec<glow::Px>,
    spare: Vec<glow::Px>,
    /// the finished glow, and in alpha the cell's mask
    picture: Vec<[f32; 4]>,
    /// when it was last worked out, and whether that was this frame
    at: f64,
    fresh: bool,
}

enum Draws {
    Gpu { layers: Layers, cells: wgpu::Texture, glow: wgpu::Texture },
    Cpu(cpu::Draw),
}

pub struct WorldMap {
    world: World,
    pal: Palette,
    /// every city lit at once, whatever the hour
    always: bool,
    /// each cell's light this frame
    light: Vec<Rgb>,
    /// the cells of a waiting app's country this frame (drawn in rings)
    ringed: Vec<bool>,
    /// how much of each cell's light the hour leaves it, and when that was worked out (ms since 1970)
    level: Vec<f32>,
    level_at: f64,
    /// what goes to the screen: per cell red, green, blue and the glyph's slot (0 blank)
    cell: Vec<u8>,
    glow: GlowLayer,
    spreads: Vec<Spread>,
    fresh: Fresh,
    draws: Draws,
}

pub fn worldmap(gpu: &Gpu, to: Target, opts: &Opts) -> Box<dyn Painter> {
    Box::new(WorldMap::new(Some(gpu), to, opts))
}
/// The same drawn on the CPU
pub fn worldmap_cpu(to: Target, opts: &Opts) -> Option<Box<dyn Painter>> {
    Some(Box::new(WorldMap::new(None, to, opts)))
}

/// A texture the size of the character grid that the painter fills each frame
pub(super) fn cell_texture(gpu: &Gpu, d: &Dims, format: wgpu::TextureFormat) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("worldmap cells"),
        size: wgpu::Extent3d { width: d.cols, height: d.rows, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

impl WorldMap {
    fn new(gpu: Device, to: Target, opts: &Opts) -> WorldMap {
        let dims = Dims::new(to.px_w, to.px_h, to.dpr, FONT);
        let pal = palette(opts);
        // a crop is centred on the longitude the local clock belongs to (15 degrees an hour)
        let world = World::new(&dims, &pal, clocktime::utc_offset_minutes() / 4.0);
        let n = world.cols * world.rows;
        let draws = match gpu {
            Some(gpu) => {
                let cells = cell_texture(gpu, &dims, wgpu::TextureFormat::Rgba8Unorm);
                let glow = cell_texture(gpu, &dims, FULL);
                // night.wgsl draws a grid the scene laid out itself with these four set so
                let parts = [include_str!("../common.wgsl"), "const DIRECT = true;\nconst BYTES = true;\nconst SOFT = false;\nconst CRT = false;\n", include_str!("../night.wgsl"), include_str!("worldmap.wgsl")];
                let passes = [PassSpec { entry: "fs_map", uniform: true, out: &[], ins: &[(1, 0), (3, 1)], atlas: Some(2), sampler: None }];
                let views = vec![cells.create_view(&Default::default()), glow.create_view(&Default::default())];
                Draws::Gpu { layers: Layers::new(gpu, to.format, dims, "worldmap", &parts, GLYPHS, &[], views, &passes, night::X_LEN), cells, glow }
            }
            None => Draws::Cpu(cpu::Draw::new(&dims, GLYPHS)),
        };
        let glow = GlowLayer { wash_land: vec![[0.0; 4]; n], wash_sea: vec![[0.0; 4]; n], bloom: vec![[0.0; 4]; n], bloom_wide: Vec::new(), spare: Vec::new(), picture: vec![[0.0; 4]; n], at: f64::NEG_INFINITY, fresh: false };
        WorldMap {
            world,
            pal,
            always: opts.get("lights").is_some_and(|v| v == "always"),
            light: vec![[0.0; 3]; n],
            ringed: vec![false; n],
            level: vec![1.0; n],
            level_at: f64::NEG_INFINITY,
            cell: vec![0; n * 4],
            glow,
            spreads: Vec::new(),
            fresh: Fresh::default(),
            draws,
        }
    }

    /// Lights follow the evening: full at night, a little brighter in the
    /// hours after dusk, and by day only a trace. The change is spread over
    /// two hours of the sun's travel, so there is no line across the map.
    fn follow_the_sun(&mut self) {
        let ms = clocktime::epoch_ms();
        if self.always || (ms - self.level_at).abs() < SUN_EVERY {
            return;
        }
        self.level_at = ms;
        let (w, sun) = (&self.world, geo::sun(ms));
        for &i in &w.lit {
            let i = i as usize;
            let (lat, lon) = (w.lat[i] as f64, w.lon[i] as f64);
            let night = smooth(8.0, -18.0, sun.height(lat, lon) as f32);
            // east of the sun it is afternoon to midnight
            let late = (lon - sun.lon).sin().max(0.0) as f32;
            self.level[i] = DAY + (1.0 - DAY) * night * (0.8 + 0.2 * late);
        }
    }

    /// A new message starts at a big city: one where it is night if there is
    /// one, and not one inside or beside a waiting app's country. (A message
    /// for an app that is waiting runs through its country instead.)
    fn start_messages(&mut self, apps: &Apps) {
        for m in self.fresh.messages(apps) {
            let w = &self.world;
            if w.cities.is_empty() || (!w.lands.is_empty() && apps.waiting.iter().any(|a| a.source == m.source)) {
                continue;
            }
            let taken: Vec<&Land> = if w.lands.is_empty() { Vec::new() } else { apps.waiting.iter().map(|a| &w.lands[a.i % w.lands.len()]).collect() };
            let far = w.w.min(w.h) * 0.12;
            let free: Vec<&City> = w.cities.iter().take(40).filter(|k| !taken.iter().any(|l| l.id == w.country[k.i] || (l.x - k.x).hypot(l.y - k.y) < far)).collect();
            let sun = geo::sun(clocktime::epoch_ms());
            let dark: Vec<&City> = free.iter().copied().filter(|k| self.always || sun.height(w.lat[k.i] as f64, w.lon[k.i] as f64) < -6.0).collect();
            let pool = if dark.is_empty() { free } else { dark };
            if pool.is_empty() {
                continue;
            }
            // which of them: by the message's arrival time, so a test's message always starts at the same city
            let key = m.t0.to_bits();
            let city = pool[((hash(key as i32, (key >> 32) as i32, 11) * pool.len() as f64) as usize).min(pool.len() - 1)];
            let (c, r) = (city.i % w.cols, city.i / w.cols);
            let (times, reach) = w.spread_from(c, r);
            self.spreads.push(Spread { key, c, r, times, reach });
        }
        self.spreads.retain(|s| apps.messages.iter().any(|m| m.t0.to_bits() == s.key));
    }

    /// Each cell's light this frame
    fn light_up(&mut self, look: &Look) {
        let (t, now, apps) = (look.t, look.now, look.apps);
        let flash = apps.flash(now);
        self.light.fill([0.0; 3]);
        self.ringed.fill(false);
        let WorldMap { world: w, light, ringed, level, spreads, pal, .. } = self;

        // ---- the map: the light data itself, in the palette's colour ----
        let (cw, ch) = (w.cw as f64, w.ch as f64);
        for &i in &w.lit {
            let i = i as usize;
            let (c, r) = (i % w.cols, i / w.cols);
            // the light drifts a little, in slow patches, and every cell twinkles on its own
            let drift = vnoise(c as f64 * cw / 90.0 + t * 0.05, r as f64 * ch / 90.0 - t * 0.02, 3) as f32;
            let twinkle = 1.0 + 0.06 * (t * 0.8 + w.phase[i] as f64).sin() as f32;
            let strength = w.data[i] * level[i] * (0.85 + 0.3 * drift) * twinkle * (1.0 + 0.8 * flash) * 0.78;
            // dim light in the dim colour, more in the land's, a city's centre going white
            let k = (w.data[i] * level[i]).min(1.0);
            let colour = if k < TO_CITY { mix3(w.row_dim[r], w.row_land[r], k / TO_CITY) } else { mix3(w.row_land[r], pal.city, ((k - TO_CITY) / (1.0 - TO_CITY)).powi(2)) };
            // light that spills onto a water cell from the coast beside it: water stays water
            let wet = if w.land[i] < 0.5 { 0.4 } else { 1.0 };
            light[i] = colour.map(|v| v * strength * wet);
        }

        // ---- waiting apps: a country's own lights take the app's colour ----
        if !w.lands.is_empty() {
            for a in &apps.waiting {
                // a new message for it runs the colour through the country again
                let again = apps.messages.iter().filter(|m| m.source == a.source).map(|m| (now - m.t0) as f32).fold(f32::INFINITY, f32::min);
                let breath = (0.86 + 0.14 * (now * 1.2 + a.i as f64).sin() as f32) * (1.0 + ECHO_LIGHT * apps.echo(&a.source, now));
                country_light(w, light, ringed, &w.lands[a.i % w.lands.len()], a.colour, (now - a.born) as f32, 1.0, breath, again);
            }
            // seen: it goes out cell by cell
            for l in &apps.leaving {
                country_light(w, light, ringed, &w.lands[l.i % w.lands.len()], l.colour, 99.0, apps.left(l, now).max(0.0), 1.0, f32::INFINITY);
            }
        }

        // ---- messages: the colour runs out through the lights round a city
        // (about 3 s), holds, then goes out cell by cell into scattered specks ----
        for s in spreads.iter() {
            let Some(m) = apps.messages.iter().find(|m| m.t0.to_bits() == s.key) else { continue };
            let age = (now - m.t0) as f32;
            let front = s.reach * smooth(0.0, 3.4, age);
            // (the afterglow setting: 8 s gives the 2.4 s this was tuned at)
            let fade = if age < 3.5 { 1.0 } else { (-(age - 3.5) / (0.3 * m.tau as f32)).exp() };
            let running = 1.0 - smooth(2.5, 4.5, age);
            for y in 0..s.times.h {
                for x in 0..s.times.w {
                    let time = s.times.t[y * s.times.w + x];
                    let i = (s.times.y0 + y) * w.cols + s.times.x0 + x;
                    let d = w.data[i].min(1.0);
                    if time >= front || d < LIT {
                        continue;
                    }
                    let weight = (1.0 - smooth(0.7, 1.0, time / s.reach)) * ((fade - w.phase[i] / TAU * 0.8) / 0.2).clamp(0.0, 1.0);
                    if weight <= 0.0 {
                        continue;
                    }
                    // the bright leading edge
                    let lead = (-(front - time) / 2.0).exp() * running;
                    // the map's own light and dark stay: it changes colour, it is not painted over
                    let strength = (0.16 + 0.7 * d * d) * (0.75 + 1.1 * lead) * weight;
                    let keep = 1.0 - weight * 0.92;
                    for k in 0..3 {
                        light[i][k] = light[i][k] * keep + m.colour[k] * strength;
                    }
                }
            }
            // it starts as a point at the city
            let (x, y) = w.middle(s.r * w.cols + s.c);
            spot(w, light, x, y, 0.7, 1.4 * (-age / 0.9).exp(), m.colour, true);
        }
    }

    /// Each cell's character and colour, and (when due) the glow behind them
    fn characters_and_glow(&mut self, look: &Look) {
        let apps = look.apps;
        // something is happening: the glow keeps up with it frame by frame
        let busy = !apps.messages.is_empty() || !apps.leaving.is_empty() || apps.flash(look.now) > 0.01 || apps.waiting.iter().any(|a| look.now - a.born < 4.5 || apps.echo(&a.source, look.now) > 0.0);
        let WorldMap { world: w, light, ringed, cell, glow, .. } = self;
        let age = look.now - glow.at;
        let every = if busy {
            GLOW_EVERY_BUSY
        } else if apps.waiting.is_empty() {
            GLOW_EVERY
        } else {
            GLOW_EVERY_WAITING
        };
        glow.fresh = !(0.0..every).contains(&age);
        if glow.fresh {
            glow.at = look.now;
            glow.wash_land.fill([0.0; 4]);
            glow.wash_sea.fill([0.0; 4]);
            glow.bloom.fill([0.0; 4]);
        }
        // the box round every cell with light: the glow is only worked out there
        let (mut x0, mut y0, mut x1, mut y1) = (w.cols, w.rows, 0, 0);
        cell.fill(0);
        let slot = |g: char| GLYPHS.chars().position(|c| c == g).map_or(0, |k| k as u8 + 1);
        let ramp = RAMP.map(slot);
        let rings: Vec<Vec<u8>> = RINGS.iter().map(|level| level.chars().map(slot).collect()).collect();
        let (dot, tick) = (slot('.'), slot('\''));
        for i in 0..light.len() {
            let l = light[i];
            let m = l[0].max(l[1]).max(l[2]);
            if m <= 0.0 {
                continue;
            }
            // the light's brightness on the screen
            let tone = 1.0 - (-2.2 * m).exp();
            if glow.fresh {
                let (c, r) = (i % w.cols, i / w.cols);
                (x0, y0, x1, y1) = (x0.min(c), y0.min(r), x1.max(c + 1), y1.max(r + 1));
                let (wash, bloom) = glow::sources(l, m, tone);
                if w.land[i] < 0.5 {
                    glow.wash_sea[i] = wash;
                } else {
                    glow.wash_land[i] = wash;
                }
                glow.bloom[i] = bloom;
            }
            if m < 0.03 {
                continue;
            }
            let seed = i as i32;
            let glyph = if tone < SPECK {
                // faint light breaks up into scattered specks (solid rows of
                // faint characters read as scanlines): fewer the fainter, in a
                // fixed even pattern
                let (c, r) = ((i % w.cols) as f64, (i / w.cols) as f64);
                let dither = ((c * 0.7548776662 + r * 0.5698402910) % 1.0) as f32;
                if dither > (tone / SPECK).powf(1.3) {
                    continue;
                }
                if ringed[i] || hash(seed, 5, 13) < 0.75 { dot } else { tick }
            } else {
                // a little grain, so a row of equal cells is not a row of one character
                let level = (1.0 + (((tone - SPECK) / (1.0 - SPECK)).powf(0.8) * 8.0 + (hash(seed, 7, 17) as f32 - 0.5) * 1.3).floor()).clamp(1.0, 8.0) as usize;
                if ringed[i] {
                    let choice = &rings[level];
                    choice[((hash(seed, 3, 29) * choice.len() as f64) as usize).min(choice.len() - 1)]
                } else {
                    ramp[level]
                }
            };
            // the colour carries the hue at a brightness that follows the tone, in steps of 6
            let k = (0.35 + 0.65 * tone) / m * 255.0;
            let byte = |v: f32| ((v * k / 6.0).round() * 6.0).min(255.0) as u8;
            cell[i * 4..i * 4 + 4].copy_from_slice(&[byte(l[0]), byte(l[1]), byte(l[2]), glyph]);
        }
        if !glow.fresh {
            return;
        }
        // the wash spreads 1.4 rows, the bloom 1.8 rows and again 5 (sizes in
        // whole CSS px; a cell is narrower than it is tall, so it is more cells across)
        let (cols, rows) = (w.cols, w.rows);
        let px = |rows_wide: f32| (w.ch * rows_wide).round();
        // the lit cells' box, and round it as far as the widest blur carries light
        let (rx, ry) = (glow::reach(px(5.0) / w.cw), glow::reach(px(5.0) / w.ch));
        let part = glow::Part { x0: x0.saturating_sub(rx), y0: y0.saturating_sub(ry), x1: (x1 + rx).min(cols), y1: (y1 + ry).min(rows) };
        let GlowLayer { wash_land, wash_sea, bloom, bloom_wide, spare, picture, .. } = glow;
        let mut blur = |layer: &mut Vec<glow::Px>, by: f32| glow::blur(layer, spare, cols, part, px(by) / w.cw, px(by) / w.ch);
        blur(wash_land, 1.4);
        blur(wash_sea, 1.4);
        bloom_wide.clone_from(bloom);
        blur(bloom, 1.8);
        blur(bloom_wide, 5.0);
        // the land's glow goes through the mask of the land, so it stays off
        // the water; the little light on the water itself glows as it is
        for i in 0..picture.len() {
            let (land, sea, near, wide, mask) = (wash_land[i], wash_sea[i], bloom[i], bloom_wide[i], w.mask[i]);
            let at = |k: usize| mask * (0.38 * land[k] + 0.4 * near[k] + 0.12 * wide[k]) + 0.38 * sea[k];
            picture[i] = [at(0), at(1), at(2), mask];
        }
    }

    /// The biggest cities' halos this frame: where (CSS px), radius, strength
    fn halos(&self, look: &Look) -> Vec<[f32; 4]> {
        let (w, apps) = (&self.world, look.apps);
        let flash = apps.flash(look.now);
        // a waiting app's country glows in its own colour: no white points in it
        let taken: Vec<&Land> = if w.lands.is_empty() { Vec::new() } else { apps.waiting.iter().map(|a| a.i).chain(apps.leaving.iter().map(|l| l.i)).map(|i| &w.lands[i % w.lands.len()]).collect() };
        let near = w.ch * 2.5 * w.spot_scale;
        w.cities
            .iter()
            .take(HALOS)
            .filter(|k| !taken.iter().any(|l| l.id == w.country[k.i] || (l.x - k.x).hypot(l.y - k.y) < near))
            .map(|k| {
                let breath = 0.82 + 0.18 * (look.t * 0.45 + k.phase as f64).sin() as f32;
                let strength = (0.3 + 0.45 * k.size) * breath * (1.0 + 0.8 * flash) * self.level[k.i].powi(2);
                [k.x, k.y, w.ch * (1.1 + 1.5 * k.size), (0.8 * strength).min(1.0)]
            })
            .collect()
    }

    /// The waiting app whose country the cursor is on: on, or a couple of
    /// cells from, one of its lit cells, or near the middle of its lights
    fn over(&self, look: &Look) -> Option<String> {
        let (w, (mx, my)) = (&self.world, look.cursor?);
        if w.lands.is_empty() {
            return None;
        }
        let (mc, mr) = ((mx / w.cw).floor() as i32, (my / w.ch).floor() as i32);
        let on_lights = |id: u8| {
            (-2..=2).any(|dy| {
                (-3..=3).any(|dx| {
                    let (x, y) = (mc + dx, mr + dy);
                    x >= 0 && y >= 0 && x < w.cols as i32 && y < w.rows as i32 && {
                        let i = y as usize * w.cols + x as usize;
                        w.country[i] == id && w.data[i] >= 0.1
                    }
                })
            })
        };
        let reach = (w.ch * 2.2 * w.spot_scale).max(16.0) * 0.8;
        look.apps
            .waiting
            .iter()
            .find(|a| {
                let land = &w.lands[a.i % w.lands.len()];
                on_lights(land.id) || (land.x - mx).hypot(land.y - my) < reach
            })
            .map(|a| a.source.clone())
    }

    fn frame(&mut self, out: &mut Out, look: &Look) -> Option<String> {
        self.follow_the_sun();
        self.start_messages(look.apps);
        self.light_up(look);
        self.characters_and_glow(look);
        let halos = self.halos(look);
        let halo_colour = self.pal.land[0];
        let w = &self.world;
        match (&mut self.draws, out) {
            (Draws::Gpu { layers, cells, glow }, Out::Gpu(gpu, target)) => {
                let size = wgpu::Extent3d { width: w.cols as u32, height: w.rows as u32, depth_or_array_layers: 1 };
                let rows_of = |bytes: usize| wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((w.cols * bytes) as u32), rows_per_image: None };
                gpu.queue.write_texture(cells.as_image_copy(), &self.cell, rows_of(4), size);
                if self.glow.fresh {
                    gpu.queue.write_texture(glow.as_image_copy(), bytemuck::cast_slice(&self.glow.picture), rows_of(16), size);
                }
                let mut x = vec![[halo_colour[0], halo_colour[1], halo_colour[2], halos.len() as f32]];
                x.extend(&halos);
                layers.draw(gpu, target, look.t as f32, 0.0, 0.0, &x);
            }
            (Draws::Cpu(draw), Out::Cpu(frame)) => draw.draw(frame, &self.cell, &self.glow.picture, &halos, halo_colour),
            _ => {}
        }
        self.over(look)
    }
}

/// A waiting app's country: its own lights in the app's colour. The colour
/// runs through the country from its brightest city (3 s) and then breathes;
/// a new message (`again` seconds ago) runs through it once more; seen, it
/// goes out cell by cell (`showing` from 1 to 0). It shows at full strength by
/// day as well: something waiting is not a city light.
#[allow(clippy::too_many_arguments)]
fn country_light(w: &World, light: &mut [Rgb], ringed: &mut [bool], land: &Land, colour: Rgb, age: f32, showing: f32, breath: f32, again: f32) {
    let front = land.tmax * smooth(0.0, 3.0, age) + 0.01;
    let front_again = land.tmax * smooth(0.0, 3.0, again);
    // how wide the bright leading edge is, and how much of it is left
    let width = land.tmax * 0.07 + 1.0;
    let (edge, edge_again) = (1.0 - smooth(2.6, 4.0, age), 1.0 - smooth(2.6, 4.0, again));
    for (&cell, &time) in land.cells.iter().zip(&land.t) {
        if time > front {
            continue;
        }
        let i = cell as usize;
        let weight = ((showing - w.phase[i] / TAU * 0.8) / 0.2).clamp(0.0, 1.0);
        if weight <= 0.0 {
            continue;
        }
        let mut lead = if edge > 0.0 { (-(front - time) / width).exp() * edge } else { 0.0 };
        if edge_again > 0.0 && time <= front_again {
            lead = lead.max((-(front_again - time) / width).exp() * edge_again);
        }
        ringed[i] = weight > 0.5;
        let d = w.data[i].min(1.0);
        let strength = (0.3 + 0.9 * d * d) * breath * (0.8 + 1.1 * lead) * weight;
        // its big cities stay white-hot at the centre
        let hot = 0.65 * d.powi(6);
        let keep = 1.0 - weight * 0.92;
        for k in 0..3 {
            light[i][k] = light[i][k] * keep + (colour[k] + (1.0 - colour[k]) * hot) * strength;
        }
    }
    // a small country gets a little halo, so it can be found
    if land.cells.len() < 40 {
        spot(w, light, land.x, land.y, 1.5, 0.3 * showing * breath, colour, false);
    }
}

/// A soft round spot of light at (x, y) CSS px, `radius` rows wide. `swap`:
/// it takes the place of the map's light instead of adding to it (a bright
/// map would drown it).
#[allow(clippy::too_many_arguments)]
fn spot(w: &World, light: &mut [Rgb], x: f32, y: f32, radius: f32, strength: f32, colour: Rgb, swap: bool) {
    if strength < 0.002 {
        return;
    }
    let radius = radius * w.spot_scale;
    let (c0, r0) = ((x / w.cw).floor() as i32, (y / w.ch).floor() as i32);
    let rows = (radius * 2.2).ceil() as i32;
    let cols = (rows as f32 * w.ch / w.cw).ceil() as i32;
    for r in (r0 - rows).max(0)..=(r0 + rows).min(w.rows as i32 - 1) {
        for c in (c0 - cols).max(0)..=(c0 + cols).min(w.cols as i32 - 1) {
            // how far from the middle, in rows
            let (dx, dy) = (((c as f32 + 0.5) * w.cw - x) / w.ch, ((r as f32 + 0.5) * w.ch - y) / w.ch);
            let amount = strength * (-(dx * dx + dy * dy) / (radius * radius)).exp();
            let l = &mut light[r as usize * w.cols + c as usize];
            let keep = if swap { 1.0 - (amount * 1.5).min(1.0) * 0.92 } else { 1.0 };
            for k in 0..3 {
                l[k] = l[k] * keep + colour[k] * amount;
            }
        }
    }
}

impl Painter for WorldMap {
    fn paint(&mut self, gpu: &Gpu, target: &wgpu::TextureView, look: &Look) -> Option<String> {
        self.frame(&mut Out::Gpu(gpu, target), look)
    }
    fn paint_cpu(&mut self, frame: &mut Frame, look: &Look) -> Option<String> {
        self.frame(&mut Out::Cpu(frame), look)
    }
}
