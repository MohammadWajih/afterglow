//! The clock in a corner of each monitor (the web version's hoverclock.js):
//! rest the cursor in its corner for half a second and the time fades in, with
//! the day and date underneath; it fades out a second after the cursor leaves.
//! Or it is always there. Every style of clockstyles.rs, in the showing
//! wallpaper's colours, the brand's, or one of your own.

use super::draw::{Canvas, Rgb, Style, mix};
use super::quads::Item;
use super::{Placed, Shared, Tools, View, ease, epoch_ms, layout};
use crate::scenes::clockstyles::{self, clock_grid};
use crate::scenes::clocktime::{BRAND, Moment, parse_hex, twelve_for};

const ZONE_W: f32 = 220.0; // the corner you rest in, CSS px
const ZONE_H: f32 = 140.0;
const EDGE_X: f32 = 36.0; // where the clock sits, from the side
const EDGE_TOP: f32 = 30.0;
const EDGE_BOTTOM: f32 = 72.0; // clear of a taskbar
const SHOW_AFTER: f64 = 0.5;
/// The clock in the middle of the screen (the screensaver's) is this much bigger than in a corner
pub const BIG: f32 = 3.0;
const HIDE_AFTER: f64 = 1.0;

/// A style's font size at medium, CSS px (clockstyles.js `px`)
fn size_of(style: &str) -> f32 {
    match style {
        "text" => 52.0,
        "words" => 24.0,
        "lcd" => 15.0,
        "slant" | "binary" => 14.0,
        "bars" => 13.0,
        "big" | "doom" | "split-flap" => 12.0,
        "constellation" | "circuit" => 11.0,
        "isometric" | "hatch" | "dial" => 10.0,
        "heywajih" => 6.0,
        _ => 9.0, // lean, flip-dot, extruded, rain
    }
}

/// The clock's font size in px: its style's size, zoomed by the size setting, at the monitor's scale
pub fn font_px(style: &str, size: &str, d: f32) -> f32 {
    size_of(style) * zoom(size) * d
}

fn zoom(size: &str) -> f32 {
    match size {
        "small" => 0.75,
        "large" => 1.4,
        "huge" => 2.0,
        _ => 1.0,
    }
}

/// One row's colour (y of n rows); dim cells are faint (clockcolours.js rowColour)
pub fn row_colour(colours: &[Rgb; 2], y: usize, n: usize, dim: bool, solid: bool) -> Rgb {
    let c = mix(colours[0], colours[1], if solid { 0.85 } else if n > 1 { y as f32 / (n - 1) as f32 } else { 0.55 }).map(f32::round);
    if dim { c.map(|v| (v * 0.4).round()) } else { c }
}

#[derive(Default)]
pub struct CornerClock {
    hovered: bool,
    in_since: Option<f64>,
    out_since: Option<f64>,
    a: f32,
    pic: Option<Placed>,
    haze: super::Haze,
    at: (f32, f32),
    text: String,
    drawn: f64,
    stale: bool,
}

impl CornerClock {
    /// Its settings changed: hidden, and shown again by them
    pub fn reset(&mut self) {
        *self = CornerClock::default();
    }
    /// Its colours changed
    pub fn repaint(&mut self) {
        self.stale = true;
    }

    pub fn frame(&mut self, t: &mut Tools, s: &Shared, view: View, cursor: Option<(f32, f32)>, paused: bool, now: f64, dt: f32, wall: [Rgb; 2]) -> bool {
        let c = &s.clock;
        // never while the clock wallpaper shows (one clock is enough), nor with corners switched off
        let allowed = c.on && s.wall != "clock" && s.hover.on;
        let right = c.corner.ends_with("right");
        if allowed && !c.always {
            let inside = cursor.is_some_and(|at| layout::in_zone(view, &c.corner, (ZONE_W, ZONE_H), at));
            if inside {
                self.out_since = None;
                if !self.hovered && now - *self.in_since.get_or_insert(now) >= SHOW_AFTER {
                    (self.hovered, self.in_since) = (true, None);
                }
            } else {
                self.in_since = None;
                if self.hovered && now - *self.out_since.get_or_insert(now) >= HIDE_AFTER {
                    (self.hovered, self.out_since) = (false, None);
                }
            }
        } else {
            (self.hovered, self.in_since, self.out_since) = (false, None, None);
        }
        let want = allowed && (c.always || self.hovered);
        let mut changed = ease(&mut self.a, if want { 1.0 } else { 0.0 }, dt, 0.6);
        if !want {
            if self.a == 0.0 {
                self.pic = None; // costs nothing while hidden
            }
            return changed;
        }

        // drawn again when the minute turns; moving styles also in between, unless the wallpaper is paused
        let m = Moment::now();
        let twelve = twelve_for(&c.hours);
        let text = m.time_text(twelve);
        let every = clockstyles::every(&c.style);
        if self.pic.is_some() && !self.stale && text == self.text && !(every > 0.0 && !paused && now - self.drawn >= every) {
            return changed;
        }
        changed = true;
        (self.text, self.drawn, self.stale) = (text, now, false);

        let colours: [Rgb; 2] = match parse_hex(Some(&c.colour)) {
            Some(own) => [own.map(|v| v as f32); 2],
            None if c.colour == "brand" => BRAND.map(|c| c.map(|v| v as f32)),
            None => wall,
        };
        // in the middle (the screensaver) it is a big clock, three times a corner's
        let centre = c.corner == layout::CENTRE;
        let mut big = if centre { BIG } else { 1.0 };
        if c.haze {
            // the screensaver's takes the same share of a bigger screen
            let wide = view.w.min(view.h * 16.0 / 9.0) / 1920.0;
            big *= if centre { wide } else { wide * 1.25 }.max(1.0);
        }
        let (d, bold) = (view.d, clockstyles::bold(&c.style));
        let grid = clock_grid(&c.style, &self.text, epoch_ms(), &m, twelve);
        let (n, cols) = (grid.len(), grid.iter().map(Vec::len).max().unwrap_or(0));
        if centre {
            // a huge one still fits the screen (a portrait monitor is narrow)
            let px = font_px(&c.style, &c.size, d) * big;
            let (wide, tall) = (cols as f32 * t.ty.cell(px, bold), n as f32 * px * 1.05);
            big *= (view.w * d * 0.9 / wide.max(1.0)).min(view.h * d * 0.4 / tall.max(1.0)).min(1.0);
        }
        let (px, z) = (font_px(&c.style, &c.size, d) * big, zoom(&c.size) * big);
        let (cw, line) = (t.ty.cell(px, bold), px * 1.05);
        let solid = c.fill == "solid";
        // one line of text has no rows to fade over: the fade is inside the letters
        let inside = n == 1 && !solid && colours[0] != colours[1];
        let sigma = if inside { 3.0 } else { 4.0 } * z * d;
        let date = if c.date { m.date_text(twelve) } else { String::new() };
        let (date_px, gap) = (13.0 * z * d, 10.0 * z * d);
        let (grid_w, grid_h, date_w) = (cols as f32 * cw, n as f32 * line, t.ty.width(&date, date_px, false));
        let (w, h) = (grid_w.max(date_w).ceil(), if c.date { grid_h + gap + date_px * 1.2 } else { grid_h }.ceil());
        let pad = (sigma * 3.0).ceil() + 2.0;
        let mut canvas = Canvas::new((w + pad * 2.0) as usize, (h + pad * 2.0) as usize);
        let mut one = [0u8; 4];
        for (y, row) in grid.iter().enumerate() {
            for (x, &(ch, dim)) in row.iter().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let mut st = Style::new(px, row_colour(&colours, y, n, dim, solid));
                st.bold = bold;
                if inside {
                    // from 15% to 85% of the letters' own height (about 1.32 of the font's size)
                    let top = pad + (line - px * 1.32) / 2.0;
                    st.colour = colours[0];
                    st.fade = Some((colours[1], top + px * 1.32 * 0.15, top + px * 1.32 * 0.85));
                    st.glow = Some((colours[1], 0.5));
                } else {
                    st.glow = Some((colours[1], 0.6));
                }
                t.ty.text(&mut canvas, ch.encode_utf8(&mut one), pad + x as f32 * cw, pad + y as f32 * line, line, &st);
            }
        }
        // the day and date under it, dimmer, at the corner's side
        if c.date {
            let date_x = if centre { pad + (w - date_w) / 2.0 } else if right { pad + w - date_w } else { pad };
            t.ty.text(&mut canvas, &date, date_x, pad + grid_h + gap, date_px * 1.2, &Style::new(date_px, colours[1].map(|v| v * 0.65)));
        }
        self.pic = Some(Placed::new(t, super::draw::Written { bitmap: canvas.finish(sigma), pad, w, h }));
        self.at = layout::place(view, &c.corner, w, h, (EDGE_X, EDGE_TOP, EDGE_BOTTOM));
        if c.haze {
            self.haze.fit(t, w, h, 26.0 * d, 20.0 * d, 40.0 * d, 24.0 * d, 0.62);
        }
        changed
    }

    /// Where it is while it shows: x, y, width, height in px
    pub fn place(&self) -> Option<[f32; 4]> {
        self.pic.as_ref().map(|p| [self.at.0, self.at.1, p.w, p.h])
    }

    /// `shift`: how far OLED care has moved the picture, px
    pub fn items<'a>(&'a self, items: &mut Vec<Item<'a>>, shift: (f32, f32)) {
        if let (Some(pic), true) = (&self.pic, self.a > 0.0) {
            let (x, y) = (self.at.0 + shift.0, self.at.1 + shift.1);
            items.extend(self.haze.item(x, y, pic.w, pic.h, self.a));
            items.push(pic.item(x, y, self.a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{View, layout};
    use super::*;

    #[test]
    fn the_clock_grows_with_its_size_and_the_monitors_scale() {
        for style in ["slant", "text", "lcd", "heywajih", "rain"] {
            let medium = font_px(style, "medium", 1.0);
            assert_eq!(font_px(style, "small", 1.0), medium * 0.75);
            assert_eq!(font_px(style, "large", 1.0), medium * 1.4);
            assert_eq!(font_px(style, "huge", 1.0), medium * 2.0);
            // an unknown size is medium; a 150% monitor draws it 1.5 times as many px
            assert_eq!(font_px(style, "giant", 1.0), medium);
            assert_eq!(font_px(style, "medium", 1.5), medium * 1.5);
        }
        assert_eq!(font_px("text", "medium", 1.0), 52.0);
        assert_eq!(font_px("slant", "medium", 1.0), 14.0);
    }

    #[test]
    fn the_clock_shows_in_its_own_corner_and_sits_clear_of_the_taskbar() {
        let v = View { w: 1920.0, h: 1080.0, d: 1.0 };
        // resting in the top right shows a top-right clock, not a bottom-right one
        assert!(layout::in_zone(v, "top-right", (ZONE_W, ZONE_H), (1900.0, 20.0)));
        assert!(!layout::in_zone(v, "bottom-right", (ZONE_W, ZONE_H), (1900.0, 20.0)));
        // a 200 x 80 px clock: 36 px from the side; 30 from the top or 72 from the bottom
        assert_eq!(layout::place(v, "top-right", 200.0, 80.0, (EDGE_X, EDGE_TOP, EDGE_BOTTOM)), (1920.0 - 36.0 - 200.0, 30.0));
        assert_eq!(layout::place(v, "bottom-left", 200.0, 80.0, (EDGE_X, EDGE_TOP, EDGE_BOTTOM)), (36.0, 1080.0 - 72.0 - 80.0));
        // at 200% the gaps are twice as many px
        let v2 = View { w: 1920.0, h: 1080.0, d: 2.0 };
        assert_eq!(layout::place(v2, "bottom-right", 400.0, 160.0, (EDGE_X, EDGE_TOP, EDGE_BOTTOM)), (3840.0 - 72.0 - 400.0, 2160.0 - 144.0 - 160.0));
    }
}
