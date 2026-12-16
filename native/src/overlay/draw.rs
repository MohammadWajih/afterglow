//! Small pictures made on the CPU for the things in a monitor's corners (the
//! clock, a corner's label, the waiting list, the now-playing card): text in
//! the bundled font, soft glows, rounded patches. They change rarely (a clock
//! once a minute, a label for a second while it fills), so each is drawn here
//! once, sent to the graphics card as a texture, and laid over the wallpaper.
//!
//! Colours are 0..255 like the web version's; pixels are kept as colour times
//! alpha ("premultiplied"), which is what laying pictures over each other needs.

use crate::gpu::{FONT_BOLD, FONT_REGULAR, INK};
use std::collections::HashMap;

pub type Rgb = [f32; 3];

pub const WHITE: Rgb = [255.0, 255.0, 255.0];

pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// A blur at least twice this wide is done on a smaller picture, so that
/// the smaller one's blur is still this wide (`Bitmap::blurred`): a narrower
/// one is drawn as it always was, a wider one within a few hundredths of it.
const WIDE_SIGMA: f32 = 6.0;

/// A picture: 4 numbers a pixel (red, green, blue times alpha, each 0..1, and alpha)
#[derive(Clone)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<f32>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize) -> Bitmap {
        let (w, h) = (w.max(1), h.max(1));
        Bitmap { w, h, px: vec![0.0; w * h * 4] }
    }

    /// Lay `a` of a colour over one pixel
    #[inline]
    pub fn over(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        let keep = 1.0 - a;
        self.px[i] = c[0] / 255.0 * a + self.px[i] * keep;
        self.px[i + 1] = c[1] / 255.0 * a + self.px[i + 1] * keep;
        self.px[i + 2] = c[2] / 255.0 * a + self.px[i + 2] * keep;
        self.px[i + 3] = a + self.px[i + 3] * keep;
    }

    /// A filled rectangle; edges that fall inside a pixel cover it partly
    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) {
        for y in y0.floor() as i32..y1.ceil() as i32 {
            let ky = ((y + 1) as f32).min(y1) - (y as f32).max(y0);
            for x in x0.floor() as i32..x1.ceil() as i32 {
                let kx = ((x + 1) as f32).min(x1) - (x as f32).max(x0);
                self.over(x, y, c, a * kx.clamp(0.0, 1.0) * ky.clamp(0.0, 1.0));
            }
        }
    }

    /// A filled rectangle with round corners
    pub fn round_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, c: Rgb, a: f32) {
        let (cx, cy, hw, hh) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0);
        let r = radius.min(hw).min(hh);
        for y in y0.floor() as i32..y1.ceil() as i32 {
            for x in x0.floor() as i32..x1.ceil() as i32 {
                // how far the pixel's middle is outside the shape
                let (dx, dy) = ((x as f32 + 0.5 - cx).abs() - (hw - r), (y as f32 + 0.5 - cy).abs() - (hh - r));
                let out = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r;
                self.over(x, y, c, a * (0.5 - out).clamp(0.0, 1.0));
            }
        }
    }

    /// This picture blurred (a gaussian of `sigma` pixels). A wide blur is
    /// done on a smaller copy and stretched back: it leaves no detail a few
    /// pixels wide anyway, and at full size its cost grows with the picture
    /// times the width (the screensaver's big clock on a Retina screen took
    /// over half a second, every second).
    pub fn blurred(&self, sigma: f32) -> Bitmap {
        let by = (sigma / WIDE_SIGMA).floor() as usize;
        if by < 2 {
            return self.blurred_whole(sigma);
        }
        self.smaller(by).blurred_whole(sigma / by as f32).larger(self.w, self.h, by)
    }

    /// One pixel for every `by` x `by` of this picture: their mean (past the edge is empty)
    fn smaller(&self, by: usize) -> Bitmap {
        let mut out = Bitmap::new(self.w.div_ceil(by), self.h.div_ceil(by));
        for y in 0..self.h {
            for x in 0..self.w {
                let (from, to) = ((y * self.w + x) * 4, (y / by * out.w + x / by) * 4);
                for c in 0..4 {
                    out.px[to + c] += self.px[from + c];
                }
            }
        }
        let share = 1.0 / (by * by) as f32;
        out.px.iter_mut().for_each(|v| *v *= share);
        out
    }

    /// This picture `by` times as large, cut to `w` x `h`: each pixel between
    /// the four nearest of this one (the opposite of `smaller`)
    fn larger(&self, w: usize, h: usize, by: usize) -> Bitmap {
        // where a large pixel's middle falls among the small ones' middles: the two it is between, and how far along
        let between = |at: usize, n: usize| {
            let v = ((at as f32 + 0.5) / by as f32 - 0.5).clamp(0.0, (n - 1) as f32);
            (v as usize, (v as usize + 1).min(n - 1), v.fract())
        };
        let mut out = Bitmap::new(w, h);
        for y in 0..h {
            let (y0, y1, ky) = between(y, self.h);
            for x in 0..w {
                let (x0, x1, kx) = between(x, self.w);
                let at = |x: usize, y: usize| (y * self.w + x) * 4;
                let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
                let to = (y * w + x) * 4;
                for i in 0..4 {
                    let (top, low) = (self.px[a + i] + (self.px[b + i] - self.px[a + i]) * kx, self.px[c + i] + (self.px[d + i] - self.px[c + i]) * kx);
                    out.px[to + i] = top + (low - top) * ky;
                }
            }
        }
        out
    }

    /// The blur itself, on every pixel
    fn blurred_whole(&self, sigma: f32) -> Bitmap {
        if sigma < 0.3 {
            return self.clone();
        }
        let reach = (sigma * 2.6).ceil() as i32;
        let mut kernel: Vec<f32> = (-reach..=reach).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let (w, h) = (self.w as i32, self.h as i32);
        // across into `mid`, then down into `out`
        let mut mid = vec![0.0f32; self.px.len()];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sx = x + k as i32 - reach;
                    if sx >= 0 && sx < w {
                        let i = ((y * w + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += self.px[i + c] * weight;
                        }
                    }
                }
                mid[((y * w + x) * 4) as usize..][..4].copy_from_slice(&acc);
            }
        }
        let mut out = Bitmap::new(self.w, self.h);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sy = y + k as i32 - reach;
                    if sy >= 0 && sy < h {
                        let i = ((sy * w + x) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += mid[i + c] * weight;
                        }
                    }
                }
                out.px[((y * w + x) * 4) as usize..][..4].copy_from_slice(&acc);
            }
        }
        out
    }

    /// Put `below` under this picture (same size)
    pub fn under(&mut self, below: &Bitmap) {
        for (top, low) in self.px.chunks_exact_mut(4).zip(below.px.chunks_exact(4)) {
            let keep = 1.0 - top[3];
            for c in 0..4 {
                top[c] += low[c] * keep;
            }
        }
    }

    /// Every pixel times `k` (fainter)
    pub fn fade(&mut self, k: f32) {
        self.px.iter_mut().for_each(|v| *v *= k);
    }

    /// As bytes for a texture
    pub fn bytes(&self) -> Vec<u8> {
        self.px.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect()
    }
}

/// How a piece of text is drawn. Sizes in pixels of the picture.
#[derive(Clone, Copy)]
pub struct Style {
    pub px: f32,
    pub bold: bool,
    pub colour: Rgb,
    pub alpha: f32,
    /// a soft glow round the letters (a page's text-shadow): its colour and alpha
    pub glow: Option<(Rgb, f32)>,
    /// the colour fades down the letters instead: into this colour, from this y to that one
    pub fade: Option<(Rgb, f32, f32)>,
}

impl Style {
    pub fn new(px: f32, colour: Rgb) -> Style {
        Style { px, bold: false, colour, alpha: 1.0, glow: None, fade: None }
    }
    pub fn bold(mut self) -> Style {
        self.bold = true;
        self
    }
    pub fn alpha(mut self, a: f32) -> Style {
        self.alpha = a;
        self
    }
    pub fn glow(mut self, c: Rgb, a: f32) -> Style {
        self.glow = Some((c, a));
        self
    }
}

/// One character at one size: how much of each pixel it covers
struct Glyph {
    w: usize,
    h: usize,
    /// from the pen to its left edge, and from the baseline to its top (up is negative)
    left: i32,
    top: i32,
    advance: f32,
    cover: Vec<u8>,
}

/// A picture being drawn: the ink, and what glows under it
pub struct Canvas {
    pub ink: Bitmap,
    glow: Bitmap,
    glows: bool,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { ink: Bitmap::new(w, h), glow: Bitmap::new(w, h), glows: false }
    }
    /// The finished picture: the glow, blurred by `sigma` pixels, under the ink
    pub fn finish(mut self, sigma: f32) -> Bitmap {
        if self.glows {
            self.ink.under(&self.glow.blurred(sigma));
        }
        self.ink
    }
    /// A rectangle that glows like text does
    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32, glow: Option<(Rgb, f32)>) {
        self.ink.rect(x0, y0, x1, y1, c, a);
        if let Some((gc, ga)) = glow {
            self.glow.rect(x0, y0, x1, y1, gc, ga);
            self.glows = true;
        }
    }
}

/// The fonts and every character drawn so far
pub struct Type {
    fonts: [fontdue::Font; 2],
    glyphs: HashMap<(char, u32, bool), Glyph>,
}

impl Default for Type {
    fn default() -> Type {
        let load = |bytes| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).expect("the bundled font");
        Type { fonts: [load(FONT_REGULAR), load(FONT_BOLD)], glyphs: HashMap::new() }
    }
}

impl Type {
    fn glyph(&mut self, c: char, px: f32, bold: bool) -> &Glyph {
        let key = (c, (px * 8.0).round() as u32, bold);
        if self.glyphs.len() > 6000 {
            self.glyphs.clear(); // many sizes over a long time: start again
        }
        let font = &self.fonts[bold as usize];
        self.glyphs.entry(key).or_insert_with(|| {
            if font.lookup_glyph_index(c) != 0 || c == ' ' {
                let (m, cover) = font.rasterize(c, px);
                Glyph { w: m.width, h: m.height, left: m.xmin, top: -(m.ymin + m.height as i32), advance: m.advance_width, cover }
            } else {
                // not in the bundled font (other scripts): the system draws it
                system_glyph(c, px, bold)
            }
        })
    }

    /// How wide `s` is
    pub fn width(&mut self, s: &str, px: f32, bold: bool) -> f32 {
        s.chars().map(|c| self.glyph(c, px, bold).advance).sum()
    }

    /// A character's width in the bundled font (every one is as wide)
    pub fn cell(&self, px: f32, bold: bool) -> f32 {
        self.fonts[bold as usize].metrics('M', px).advance_width
    }

    /// Where the baseline of a line sits whose top is at 0 and which is `line` tall (as a browser lays it out)
    pub fn baseline(&self, px: f32, bold: bool, line: f32) -> f32 {
        let m = self.fonts[bold as usize].horizontal_line_metrics(px).expect("line metrics");
        (line - (m.ascent - m.descent)) / 2.0 + m.ascent
    }

    /// Write `s` with its line's top-left at (x, top). Returns where it ends.
    pub fn text(&mut self, to: &mut Canvas, s: &str, x: f32, top: f32, line: f32, st: &Style) -> f32 {
        let base = (top + self.baseline(st.px, st.bold, line)).round() as i32;
        let mut pen = x;
        for c in s.chars() {
            let g = self.glyph(c, st.px, st.bold);
            let (gx, gy) = ((pen + g.left as f32).round() as i32, base + g.top);
            for r in 0..g.h {
                let y = gy + r as i32;
                let colour = match st.fade {
                    Some((low, y0, y1)) => mix(st.colour, low, ((y as f32 - y0) / (y1 - y0).max(1.0)).clamp(0.0, 1.0)),
                    None => st.colour,
                };
                // Chrome draws bright text heavier than dim text (see gpu.rs INK)
                let lum = (0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2]) / 255.0;
                let power = INK[0] + (INK[1] - INK[0]) * lum;
                for q in 0..g.w {
                    let raw = g.cover[r * g.w + q];
                    if raw == 0 {
                        continue;
                    }
                    let cover = (raw as f32 / 255.0).powf(power);
                    to.ink.over(gx + q as i32, y, colour, cover * st.alpha);
                    if let Some((gc, ga)) = st.glow {
                        to.glow.over(gx + q as i32, y, gc, cover * ga);
                    }
                }
            }
            if st.glow.is_some() {
                to.glows = true;
            }
            pen += g.advance;
        }
        pen
    }

    /// `s` cut to fit `max` wide, with "…" where it was cut
    pub fn fitted(&mut self, s: &str, px: f32, bold: bool, max: f32) -> String {
        if self.width(s, px, bold) <= max {
            return s.to_string();
        }
        let dots = self.width("…", px, bold);
        let (mut out, mut wide) = (String::new(), 0.0);
        for c in s.chars() {
            let w = self.glyph(c, px, bold).advance;
            if wide + w + dots > max {
                break;
            }
            out.push(c);
            wide += w;
        }
        out.push('…');
        out
    }
}

/// A character the bundled font lacks, drawn by Windows (which finds a font that has it)
#[cfg(windows)]
fn system_glyph(c: char, px: f32, bold: bool) -> Glyph {
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::w;
    let size = px.round().max(4.0) as i32;
    // room above and below the baseline
    let (up, h) = (size + size / 4, size * 2);
    let mut text = [0u16; 2];
    let wide = c.encode_utf16(&mut text);
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(-size, 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
        let old_font = SelectObject(dc, font.into());
        let mut extent = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, wide, &mut extent);
        let w = (extent.cx.max(1) + 2) as usize;
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let mut cover = vec![0u8; w * h as usize];
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old_bitmap = SelectObject(dc, bitmap.into());
            SetTextColor(dc, COLORREF(0x00ff_ffff));
            SetBkColor(dc, COLORREF(0));
            SetTextAlign(dc, TA_BASELINE | TA_LEFT);
            let _ = TextOutW(dc, 1, up, wide);
            let _ = GdiFlush();
            if !bits.is_null() {
                let px = std::slice::from_raw_parts(bits as *const u8, w * h as usize * 4);
                for (i, v) in cover.iter_mut().enumerate() {
                    *v = px[i * 4 + 1];
                }
            }
            SelectObject(dc, old_bitmap);
            let _ = DeleteObject(bitmap.into());
        }
        SelectObject(dc, old_font);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        Glyph { w, h: h as usize, left: -1, top: -up, advance: extent.cx as f32, cover }
    }
}

/// A character the bundled font lacks, drawn by macOS (Core Text finds a font
/// that has it), in the same box as on Windows
#[cfg(target_os = "macos")]
fn system_glyph(c: char, px: f32, bold: bool) -> Glyph {
    let size = px.round().max(4.0) as i32;
    // room above and below the baseline
    let (up, h) = (size + size / 4, size * 2);
    let mut text = [0u8; 4];
    let text = c.encode_utf8(&mut text);
    let weight = if bold { 700 } else { 400 };
    let advance = crate::mac::text_width(text, weight, size as f32);
    let w = advance.ceil().max(1.0) as usize + 2;
    let (cover, _) = crate::mac::draw_text(text, weight, size as f32, 1.0, up as f32, w, h as usize);
    Glyph { w, h: h as usize, left: -1, top: -up, advance, cover }
}

// (neither Windows nor macOS: a gap as wide as a letter)
#[cfg(not(any(windows, target_os = "macos")))]
fn system_glyph(_c: char, px: f32, _bold: bool) -> Glyph {
    Glyph { w: 0, h: 0, left: 0, top: 0, advance: px * 0.6, cover: Vec::new() }
}

/// A piece of a line of text, in one colour
pub struct Run {
    pub s: String,
    pub c: Rgb,
    pub a: f32,
    pub glow: Option<(Rgb, f32)>,
}

impl Run {
    pub fn new(s: impl Into<String>, c: Rgb, a: f32) -> Run {
        Run { s: s.into(), c, a, glow: None }
    }
    pub fn glow(mut self, c: Rgb, a: f32) -> Run {
        self.glow = Some((c, a));
        self
    }
}

/// A line of text: its size, how tall the line is, and its pieces
pub struct Line {
    pub px: f32,
    pub h: f32,
    /// room under it
    pub gap: f32,
    pub bold: bool,
    pub runs: Vec<Run>,
}

/// A finished picture of some text: the text's own box is `w` by `h`, and the
/// picture has `pad` more on every side (room for the glow)
pub struct Written {
    pub bitmap: Bitmap,
    pub pad: f32,
    pub w: f32,
    pub h: f32,
}

impl Type {
    /// Lines of text under each other, each starting at the left (or ending at the right)
    pub fn write(&mut self, lines: &[Line], sigma: f32, right: bool) -> Written {
        let widths: Vec<f32> = lines.iter().map(|l| l.runs.iter().map(|r| self.width(&r.s, l.px, l.bold)).sum()).collect();
        let w = widths.iter().copied().fold(1.0f32, f32::max).ceil();
        let h = lines.iter().map(|l| l.h + l.gap).sum::<f32>().ceil();
        let pad = (sigma * 3.0).ceil() + 2.0;
        let mut canvas = Canvas::new((w + pad * 2.0) as usize, (h + pad * 2.0) as usize);
        let mut top = pad;
        for (line, wide) in lines.iter().zip(&widths) {
            let mut x = if right { pad + w - wide } else { pad };
            for r in &line.runs {
                let st = Style { px: line.px, bold: line.bold, colour: r.c, alpha: r.a, glow: r.glow, fade: None };
                x = self.text(&mut canvas, &r.s, x, top, line.h, &st);
            }
            top += line.h + line.gap;
        }
        Written { bitmap: canvas.finish(sigma), pad, w, h }
    }
}

/// A soft dark patch to put behind text so it reads on any wallpaper: a black
/// rounded box `w` by `h`, blurred by `sigma`. Drawn at a quarter of the size
/// (it has no detail); `pad` is how far the blur reaches past the box, at full size.
pub fn haze(w: f32, h: f32, radius: f32, sigma: f32, alpha: f32) -> (Bitmap, f32) {
    let k = 4.0;
    let pad = (sigma * 2.6 / k).ceil() * k;
    let mut b = Bitmap::new(((w + pad * 2.0) / k).ceil() as usize, ((h + pad * 2.0) / k).ceil() as usize);
    b.round_rect(pad / k, pad / k, (pad + w) / k, (pad + h) / k, radius / k, [0.0; 3], alpha);
    (b.blurred(sigma / k), pad)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters the bundled font lacks are drawn by the system (GDI on
    /// Windows, Core Text on macOS) in the same box: something covered, an
    /// advance, room above and below the baseline. Needs no screen.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn missing_characters_come_from_the_system() {
        let mut t = Type::default();
        for c in ['中', 'ع', 'あ'] {
            assert_eq!(t.fonts[0].lookup_glyph_index(c), 0, "{c} is in the bundled font now: pick another");
            for bold in [false, true] {
                let g = t.glyph(c, 24.0, bold);
                let lit = g.cover.iter().filter(|&&v| v > 0).count();
                assert!(lit > 0 && g.advance > 0.0, "{c} (bold {bold}) wasn't drawn: advance {}, {lit} lit", g.advance);
                assert_eq!((g.h, g.top, g.left), (48, -30, -1), "{c}: the box both systems share");
                assert_eq!(g.cover.len(), g.w * g.h);
            }
        }
    }

    /// A wide blur done on a smaller picture looks like the one done on
    /// every pixel, and a narrow one is still done on every pixel
    #[test]
    fn a_wide_blur_on_a_smaller_picture_looks_the_same() {
        // letters' strokes: bars and a box, off the grid of any smaller picture
        let mut b = Bitmap::new(403, 229);
        b.rect(151.0, 60.0, 163.0, 170.0, WHITE, 1.0);
        b.rect(151.0, 60.0, 250.0, 71.0, [255.0, 60.0, 0.0], 0.6);
        b.rect(238.0, 60.0, 251.0, 171.0, WHITE, 1.0);
        for sigma in [12.0f32, 24.0, 33.0] {
            let (quick, whole) = (b.blurred(sigma), b.blurred_whole(sigma));
            assert_eq!((quick.w, quick.h), (whole.w, whole.h));
            let peak = whole.px.iter().fold(0.0f32, |m, v| m.max(*v));
            let off = quick.px.iter().zip(&whole.px).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(off < peak * 0.03, "sigma {sigma}: off by {off} of a peak of {peak}");
            // as much light in all
            let (sum, all): (f32, f32) = (quick.px.iter().sum(), whole.px.iter().sum());
            assert!((sum - all).abs() < all * 0.01, "sigma {sigma}: {sum} of {all}");
        }
        for sigma in [2.0f32, 8.0, 11.9] {
            assert!(b.blurred(sigma).px == b.blurred_whole(sigma).px, "sigma {sigma} is drawn as before");
        }
    }

    /// The bundled font's own characters never go to the system
    #[test]
    fn bundled_characters_stay_bundled() {
        let mut t = Type::default();
        let cell = t.cell(24.0, false);
        for c in ['a', 'M', '3', ':'] {
            assert!((t.glyph(c, 24.0, false).advance - cell).abs() < 0.01, "{c}");
        }
    }
}
