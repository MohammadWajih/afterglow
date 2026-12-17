//! DeskPet above the windows: when a job's question has gone unanswered, the
//! pet steps out of the wallpaper for a moment, so it is seen while app
//! windows hide the desktop. The app decides when and where
//! (src-tauri/src/petpop.rs); this makes the window, draws the pet in it and
//! says when it was clicked.
//!
//! One small see-through window (like the edge strips: a premultiplied
//! picture made on the CPU, no graphics device), always on top and never
//! taking the keyboard. Unlike the strips it takes the mouse: a click on it is
//! the way to that job's terminal. The picture is the wallpaper pet's own
//! (overlay/pet.rs `Party`) on a dark box, so it reads over any window, and
//! the box is what makes the whole of it clickable (a see-through window lets
//! clicks through wherever nothing is drawn).
//!
//! Here: the picture, where it stands and how it comes and goes. The window
//! itself is each system's own: petpop_windows.rs, petpop_macos.rs.

use crate::overlay::draw::{Bitmap, Rgb, Type};
use crate::overlay::layout::sides;
use crate::overlay::pet::{Job, Party, job_at};
use std::sync::Arc;
use std::time::Instant;

#[cfg(target_os = "macos")]
#[path = "petpop_macos.rs"]
mod window;
#[cfg(windows)]
#[path = "petpop_windows.rs"]
mod window;
pub use window::PetPop;

/// The text's box sits this far in from the work area's side and its top or
/// bottom (CSS px): where the wallpaper's pet stands above a taskbar
const SIDE: f32 = 36.0;
const LOW: f32 = 24.0;
/// The dark box reaches this far past the text (CSS px)
const GROW: (f32, f32) = (18.0, 12.0);
/// Seconds to fade in and out
const FADE_IN: f32 = 0.25;
const FADE_OUT: f32 = 0.4;
/// The line round the box, by what the pet came out for: a question (the
/// pet's own amber), a failure, a finish
const AMBER: Rgb = [255.0, 180.0, 50.0];
const RED: Rgb = [255.0, 70.0, 60.0];
const GREEN: Rgb = [51.0, 255.0, 153.0];

/// A monitor's work area: physical px on the virtual screen (on a Mac, as
/// Tauri has it: points times the screen's own scale), and its scale
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
}

/// What to show, where, and for how long
#[derive(Clone, Debug)]
pub struct Show {
    pub area: Rect,
    /// the pet's corner: "bottom-right" ...
    pub corner: String,
    /// cat, duck, blob, robot or aftey
    pub pet: String,
    /// the jobs it comes out for: (id, name, "needs" | "failed" | "done")
    pub jobs: Vec<(String, String, String)>,
    /// the showing wallpaper's two colours (the ground the pets stand on)
    pub colours: [[u8; 3]; 2],
    pub secs: f32,
}

/// Called (on the window's thread) with the job whose pet was clicked
pub type OnClick = Arc<dyn Fn(String) + Send + Sync>;

/// The pet's picture on its dark box, ready for a window
struct Picture {
    bitmap: Bitmap,
    /// where each pet stands (px from the picture's left) and its job
    spans: Vec<(f32, f32, String)>,
    /// from the window's left to the text's, and from its top to the text's
    text_at: (f32, f32),
    /// the text's own size
    text: (f32, f32),
}

/// The line's colour: a question before a failure before a finish
fn line(show: &Show) -> Rgb {
    let has = |state: &str| show.jobs.iter().any(|j| j.2 == state);
    if has("needs") || show.jobs.is_empty() {
        AMBER
    } else if has("failed") {
        RED
    } else {
        GREEN
    }
}

/// The pets it came out with, `clock` seconds into their moves
fn party(show: &Show, clock: f64) -> Party {
    let jobs: Vec<Job> = show.jobs.iter().map(|(id, name, state)| Job::stepping(id, name, state)).collect();
    let waiting = crate::overlay::pet::waiting_of(&[], &jobs, crate::overlay::epoch_ms());
    Party::of(&show.pet, &jobs, &waiting, false, clock)
}

/// Draw the party `clock` seconds into its moves, at the monitor's scale
fn picture(ty: &mut Type, show: &Show, clock: f64) -> (String, Picture) {
    let d = show.area.scale.max(0.5);
    let party = party(show, clock);
    let wall = show.colours.map(|c| c.map(|v| v as f32));
    let (right, bottom) = sides(&show.corner);
    let (written, spans) = party.write(ty, d, wall, right, bottom);
    // the box round the text, and room for the text's glow where it reaches further
    let (gx, gy) = (GROW.0 * d, GROW.1 * d);
    let (ox, oy) = (gx.max(written.pad).ceil() + 2.0, gy.max(written.pad).ceil() + 2.0);
    let (w, h) = ((written.w + ox * 2.0).ceil(), (written.h + oy * 2.0).ceil());
    let mut bitmap = Bitmap::new(w as usize, h as usize);
    let (x0, y0, x1, y1) = (ox - gx, oy - gy, ox + written.w + gx, oy + written.h + gy);
    // a thin amber line round a nearly black box
    bitmap.round_rect(x0, y0, x1, y1, 10.0 * d, line(show), 0.4);
    bitmap.round_rect(x0 + d, y0 + d, x1 - d, y1 - d, 9.0 * d, [0.0; 3], 0.9);
    lay(&mut bitmap, &written.bitmap, (ox - written.pad).round() as i32, (oy - written.pad).round() as i32);
    (party.key(), Picture { bitmap, spans, text_at: (ox, oy), text: (written.w, written.h) })
}

/// Lay `top` over `under` with its top-left at (x, y)
fn lay(under: &mut Bitmap, top: &Bitmap, x: i32, y: i32) {
    for ty in 0..top.h as i32 {
        let uy = y + ty;
        if uy < 0 || uy >= under.h as i32 {
            continue;
        }
        for tx in 0..top.w as i32 {
            let ux = x + tx;
            if ux < 0 || ux >= under.w as i32 {
                continue;
            }
            let (t, u) = ((ty as usize * top.w + tx as usize) * 4, (uy as usize * under.w + ux as usize) * 4);
            let keep = 1.0 - top.px[t + 3];
            for c in 0..4 {
                under.px[u + c] = top.px[t + c] + under.px[u + c] * keep;
            }
        }
    }
}

/// Where the window goes: the text's box in the pet's corner of the work area
fn place(area: Rect, corner: &str, pic: &Picture) -> (i32, i32) {
    let (right, bottom) = sides(corner);
    let d = area.scale.max(0.5);
    let (w, h) = (pic.bitmap.w as f32, pic.bitmap.h as f32);
    // the picture's margins round the text
    let (after_x, after_y) = (w - pic.text_at.0 - pic.text.0, h - pic.text_at.1 - pic.text.1);
    let x = if right { area.x as f32 + area.w as f32 - SIDE * d + after_x - w } else { area.x as f32 + SIDE * d - pic.text_at.0 };
    let y = if bottom { area.y as f32 + area.h as f32 - LOW * d + after_y - h } else { area.y as f32 + LOW * d - pic.text_at.1 };
    // never off its monitor
    let x = x.clamp(area.x as f32, (area.x as f32 + area.w as f32 - w).max(area.x as f32));
    let y = y.clamp(area.y as f32, (area.y as f32 + area.h as f32 - h).max(area.y as f32));
    (x.round() as i32, y.round() as i32)
}

/// How it comes and goes: it fades in, stays its time and fades out
struct Stay {
    secs: f32,
    since: Instant,
    /// leaving since then, and how much of it showed
    leaving: Option<(Instant, f32)>,
}

impl Stay {
    fn new(secs: f32) -> Stay {
        Stay { secs, since: Instant::now(), leaving: None }
    }

    /// Seconds into its moves (`still`: the system asks for less motion)
    fn clock(&self, still: bool) -> f64 {
        if still { 0.0 } else { self.since.elapsed().as_secs_f64() }
    }

    /// How much of it shows now (None: it has left)
    fn alpha(&self, still: bool) -> Option<f32> {
        let shown = if still { 1.0 } else { (self.since.elapsed().as_secs_f32() / FADE_IN).min(1.0) };
        match self.leaving {
            None => Some(shown),
            // (less motion: no fade, it is gone at once)
            Some(_) if still => None,
            Some((at, from)) => {
                let a = from * (1.0 - at.elapsed().as_secs_f32() / FADE_OUT);
                (a > 0.0).then_some(a)
            }
        }
    }

    fn leave(&mut self, still: bool) {
        if self.leaving.is_none() {
            let now = self.alpha(still).unwrap_or(0.0);
            self.leaving = Some((Instant::now(), now));
        }
    }

    /// Its time is up: it leaves
    fn look(&mut self, still: bool) {
        if self.since.elapsed().as_secs_f32() >= self.secs {
            self.leave(still);
        }
    }
}

/// The picture's pixels as windows take them (premultiplied blue, green, red,
/// alpha), into `px` of `w` x `h`
fn bgra(b: &Bitmap, px: &mut [u8], w: usize, h: usize) {
    px.fill(0);
    for y in 0..h.min(b.h) {
        for x in 0..w.min(b.w) {
            let (from, to) = ((y * b.w + x) * 4, (y * w + x) * 4);
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[to] = byte(b.px[from + 2]);
            px[to + 1] = byte(b.px[from + 1]);
            px[to + 2] = byte(b.px[from]);
            px[to + 3] = byte(b.px[from + 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn show(corner: &str, jobs: &[&str]) -> Show {
        Show {
            area: Rect { x: 2560, y: -487, w: 1080, h: 1872, scale: 1.0 },
            corner: corner.into(),
            pet: "aftey".into(),
            jobs: jobs.iter().map(|j| (j.to_string(), format!("Claude {j}"), "needs".to_string())).collect(),
            colours: [[255, 160, 200], [150, 120, 255]],
            secs: 10.0,
        }
    }

    /// The picture is a dark box with the pet on it: nothing of it is fully
    /// see-through inside the box (a click anywhere on it lands), and it
    /// names the job
    #[test]
    fn the_whole_box_takes_a_click() {
        let mut ty = Type::default();
        let (_, pic) = picture(&mut ty, &show("bottom-right", &["afterglow"]), 0.0);
        let b = &pic.bitmap;
        let alpha = |x: f32, y: f32| b.px[(y as usize * b.w + x as usize) * 4 + 3];
        let (x0, y0) = pic.text_at;
        for (x, y) in [(x0, y0), (x0 + pic.text.0 - 1.0, y0 + pic.text.1 - 1.0), (x0 + pic.text.0 / 2.0, y0 + pic.text.1 / 2.0)] {
            assert!(alpha(x, y) > 0.8, "see-through at {x}, {y}");
        }
        assert_eq!(alpha(0.0, 0.0), 0.0, "the corner outside the round box");
        assert_eq!(job_at(&pic.spans, pic.text.0 / 2.0).as_deref(), Some("afterglow"));
    }

    /// It stands in the pet's corner of the work area, on its own monitor
    #[test]
    fn it_stands_in_the_pets_corner() {
        let mut ty = Type::default();
        for corner in ["top-left", "top-right", "bottom-left", "bottom-right"] {
            let s = show(corner, &["afterglow", "site"]);
            let (_, pic) = picture(&mut ty, &s, 0.0);
            let (x, y) = place(s.area, corner, &pic);
            let (w, h) = (pic.bitmap.w as i32, pic.bitmap.h as i32);
            assert!(x >= s.area.x && x + w <= s.area.x + s.area.w as i32, "{corner}: x {x}");
            assert!(y >= s.area.y && y + h <= s.area.y + s.area.h as i32, "{corner}: y {y}");
            let (right, bottom) = sides(corner);
            // the text is 36 px in from its side and 24 from its top or bottom
            let text_x = x as f32 + pic.text_at.0;
            let side = if right { (s.area.x + s.area.w as i32) as f32 - (text_x + pic.text.0) } else { text_x - s.area.x as f32 };
            assert!((side - SIDE).abs() <= 1.0, "{corner}: {side} from its side");
            let text_y = y as f32 + pic.text_at.1;
            let low = if bottom { (s.area.y + s.area.h as i32) as f32 - (text_y + pic.text.1) } else { text_y - s.area.y as f32 };
            assert!((low - LOW).abs() <= 1.0, "{corner}: {low} from its edge");
        }
    }

    /// Its moves never change the picture's size (the window is made once)
    #[test]
    fn the_picture_keeps_its_size_as_the_pet_moves() {
        let mut ty = Type::default();
        for pet in ["cat", "duck", "blob", "robot", "aftey"] {
            let s = Show { pet: pet.into(), ..show("bottom-left", &["afterglow"]) };
            let sizes: Vec<(usize, usize)> = (0..8).map(|k| picture(&mut ty, &s, k as f64 * 0.4).1.bitmap).map(|b| (b.w, b.h)).collect();
            assert!(sizes.iter().all(|z| *z == sizes[0]), "{pet}: {sizes:?}");
        }
    }

    /// The line round the box says what it came out for
    #[test]
    fn the_line_is_amber_for_a_question_red_for_a_failure_green_for_a_finish() {
        let with = |states: &[&str]| {
            let mut s = show("bottom-right", &["a", "b"]);
            for (job, state) in s.jobs.iter_mut().zip(states) {
                job.2 = state.to_string();
            }
            line(&s)
        };
        assert_eq!(with(&["done", "done"]), GREEN);
        assert_eq!(with(&["done", "failed"]), RED);
        assert_eq!(with(&["failed", "needs"]), AMBER);
    }
}
