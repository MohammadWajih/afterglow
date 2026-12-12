//! Each character's ink, evened out against Chrome's.
//!
//! The web wallpapers drew their characters in Chrome, which fits a glyph's
//! strokes to the pixel grid: a flat stroke like '-' or '|' lands on whole
//! pixels, while '.' or ':' keep soft edges. Native draws the same font with
//! fontdue, unhinted, and gives every glyph one ink curve (gpu.rs `INK`), so
//! glyph by glyph its ink was x0.84 to x1.19 Chrome's (measured at 10.25 px).
//!
//! `assets/glyph-ink.txt` holds, per weight, size (every 0.05 px up to 16
//! px: Chrome's grid fitting changes a glyph's ink a lot from one size to the
//! next) and character, k and g, or five numbers: k, g and dx, a shift right
//! by dx quarter pixels, and k0 and g0 for no shift. The atlas then holds min(1, g * coverage^k) of the glyph drawn
//! dx/4 px to the right (or k0 and g0 unshifted, where the shift would move
//! ink out of the cell: a cell shows only its first cw x ch pixels). The
//! shift is a little of what Chrome's grid fitting does: at 7.2 px, '|' a
//! quarter pixel over lands on one column of pixels instead of two half-lit
//! ones, and no curve alone can make two soft columns behave like one sharp.
//! They were fitted so that, through the ink curve, each glyph's ink at the
//! 16 brightness levels is as near Chrome's as they get it (Chrome's as
//! headless Edge measures it, scaled to the reference stills: glyphink.rs
//! `CALIBRATE`). The table is generated: `bun scripts/chrome-ink.js` measures
//! Chrome (headless Edge) and runs `cargo run --release --bin glyphink` to fit
//! it. Do not edit it by hand.
//!
//! Both renderers read the atlas from `gpu::atlas_pixels`, so the GPU and the
//! CPU stay equal.

use std::sync::LazyLock;

/// The first and last character in the table (printable ASCII); others are left as they are
pub const FIRST: u32 = 33;
pub const LAST: u32 = 126;
const COUNT: usize = (LAST - FIRST + 1) as usize;
/// The shifts the fit tries, in quarter pixels, no shift first (a glyph moves
/// at most half a pixel)
pub const SHIFTS_TRIED: [i32; 4] = [0, 1, -1, 2];

/// One character's evening out
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    pub k: f32,
    pub g: f32,
    /// quarter pixels to the right
    pub dx: i32,
    /// k and g for the glyph not shifted
    pub k0: f32,
    pub g0: f32,
}

/// One weight and size's line: a `Fix` for each character from `FIRST`
struct Row {
    weight: u32,
    px: f32,
    fixes: Vec<Fix>,
}

static TABLE: LazyLock<Vec<Row>> = LazyLock::new(|| parse(include_str!("../assets/glyph-ink.txt")));

/// "700 10.25 k,g k,g,dx,k0,g0 ..." lines (a character with no shift has
/// just k and g); '#' lines are comments
fn parse(text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() != 2 + COUNT {
            continue;
        }
        let fixes: Vec<Fix> = words[2..]
            .iter()
            .filter_map(|w| {
                let v: Vec<f32> = w.split(',').filter_map(|x| x.parse().ok()).collect();
                match v[..] {
                    [k, g] => Some(Fix { k, g, dx: 0, k0: k, g0: g }),
                    [k, g, dx, k0, g0] => Some(Fix { k, g, dx: dx as i32, k0, g0 }),
                    _ => None,
                }
            })
            .collect();
        if let (Ok(weight), Ok(px), COUNT) = (words[0].parse(), words[1].parse(), fixes.len()) {
            rows.push(Row { weight, px, fixes });
        }
    }
    rows
}

/// The weight of one of the bundled fonts
pub fn weight(font: &[u8]) -> Option<u32> {
    // by its bytes: a `const` can be copied, so its address is not one place
    if font == crate::gpu::FONT_BOLD {
        Some(700)
    } else if font == crate::gpu::FONT_REGULAR {
        Some(400)
    } else {
        None
    }
}

/// The fix for `chr` drawn at `px` device px, or None to leave it as it is
/// (another font, a character outside the table, or a size it doesn't cover)
pub fn correction(font: &[u8], px: f32, chr: char) -> Option<Fix> {
    let w = weight(font)?;
    let code = chr as u32;
    if !(FIRST..=LAST).contains(&code) {
        return None;
    }
    // the nearest size measured (0.05 px apart up to 16 px, a whole px above)
    let row = TABLE.iter().filter(|r| r.weight == w).min_by(|a, b| (a.px - px).abs().total_cmp(&(b.px - px).abs()))?;
    if (row.px - px).abs() > 0.5 {
        return None;
    }
    Some(row.fixes[(code - FIRST) as usize])
}

/// A coverage value (0-255) with k and g applied
pub fn apply(v: u8, k: f32, g: f32) -> u8 {
    if v == 0 {
        return 0;
    }
    ((g * (v as f32 / 255.0).powf(k)).min(1.0) * 255.0).round() as u8
}

/// A glyph's coverage drawn `dx` quarter pixels to the right: rasterised four
/// times larger and each 4 x 4 block averaged. Returns (left, top, width,
/// height, coverage): the bitmap's top-left pixel relative to the pen, with
/// `top` counted down from the baseline (negative: above it).
pub fn shifted(font: &fontdue::Font, chr: char, px: f32, dx: i32) -> (i32, i32, usize, usize, Vec<u8>) {
    let (m, big) = font.rasterize(chr, px * 4.0);
    if m.width == 0 || m.height == 0 {
        return (0, 0, 0, 0, Vec::new());
    }
    // the big bitmap's top-left corner in quarter pixels: x right of the pen, y down from the baseline
    let (x4, y4) = (m.xmin + dx, -(m.ymin + m.height as i32));
    // the pixels it covers (div_euclid: rounds down, also for negative numbers)
    let (left, top) = (x4.div_euclid(4), y4.div_euclid(4));
    let w = ((x4 + m.width as i32 + 3).div_euclid(4) - left) as usize;
    let h = ((y4 + m.height as i32 + 3).div_euclid(4) - top) as usize;
    let mut sum = vec![0u32; w * h];
    for y in 0..m.height {
        let row = ((y4 + y as i32).div_euclid(4) - top) as usize;
        for x in 0..m.width {
            let col = ((x4 + x as i32).div_euclid(4) - left) as usize;
            sum[row * w + col] += big[y * m.width + x] as u32;
        }
    }
    (left, top, w, h, sum.iter().map(|&s| ((s as f32 / 16.0).round().min(255.0)) as u8).collect())
}

/// The ink power at brightness level `l` of 16 (the middle of the level), as
/// the shaders' `glyphCover` works it out
fn power(l: usize) -> f32 {
    let lum = (l as f32 + 0.5) / 16.0;
    let ink = *crate::gpu::INK;
    ink[0] + (ink[1] - ink[0]) * lum
}

/// The k and g that bring a glyph's ink nearest `chrome` (its ink at the 16
/// levels): least squares of the relative difference, which it also returns.
/// `raw` is its coverage.
pub fn fit(raw: &[u8], chrome: &[f32]) -> (f32, f32, f32) {
    // each coverage value once, with how many pixels have it
    let mut count = [0u32; 256];
    for &v in raw {
        count[v as usize] += 1;
    }
    let values: Vec<(f32, f32)> = (1..256).filter(|&v| count[v] > 0).map(|v| (v as f32 / 255.0, count[v] as f32)).collect();
    if values.is_empty() || chrome.iter().any(|&c| c < 0.5) {
        return (1.0, 1.0, f32::MAX);
    }
    let err = |k: f32, g: f32| -> f32 {
        let mut e = 0.0;
        for (l, &c) in chrome.iter().enumerate() {
            let p = power(l);
            let n: f32 = values.iter().map(|&(r, m)| (g * r.powf(k)).min(1.0).powf(p) * m).sum();
            e += ((n - c) / c).powi(2);
        }
        e
    };
    // a coarse search, then a fine one around the best
    let mut best = (1.0, 1.0, err(1.0, 1.0));
    let look = |ks: &[f32], gs: &[f32], best: &mut (f32, f32, f32)| {
        for &k in ks {
            for &g in gs {
                let e = err(k, g);
                if e < best.2 {
                    *best = (k, g, e);
                }
            }
        }
    };
    let steps = |from: f32, to: f32, by: f32| -> Vec<f32> { (0..=((to - from) / by).round() as i32).map(|i| from + i as f32 * by).collect() };
    look(&steps(0.3, 3.0, 0.1), &steps(0.5, 2.0, 0.05), &mut best);
    let (k0, g0) = (best.0, best.1);
    look(&steps((k0 - 0.1).max(0.2), k0 + 0.1, 0.01), &steps((g0 - 0.05).max(0.3), g0 + 0.05, 0.005), &mut best);
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_covers_both_weights() {
        assert!(TABLE.iter().any(|r| r.weight == 700));
        assert!(TABLE.iter().any(|r| r.weight == 400));
        assert!(correction(crate::gpu::FONT_BOLD, 10.29, '-').is_some());
        assert!(correction(crate::gpu::FONT_BOLD, 10.29, '░').is_none());
        assert!(correction(crate::gpu::FONT_BOLD, 80.0, '-').is_none());
    }

    #[test]
    fn apply_keeps_the_ends() {
        assert_eq!(apply(0, 1.4, 1.5), 0);
        assert_eq!(apply(255, 0.8, 1.2), 255);
        assert_eq!(apply(128, 1.0, 1.0), 128);
    }

    #[test]
    fn a_shift_keeps_the_ink_and_moves_it() {
        let font = fontdue::Font::from_bytes(crate::gpu::FONT_BOLD, fontdue::FontSettings::default()).unwrap();
        let ink = |b: &[u8]| b.iter().map(|&v| v as u32).sum::<u32>() as f32;
        let (l0, _, _, _, b0) = shifted(&font, '|', 10.0, 0);
        let (_, _, _, _, b4) = shifted(&font, '|', 10.0, 4);
        let (l4, ..) = shifted(&font, '|', 10.0, 4);
        // a whole pixel over: the same ink, one column to the right
        assert_eq!(l4, l0 + 1);
        assert!((ink(&b0) - ink(&b4)).abs() < 1.0);
        // and about the ink fontdue gives it at its own size
        let (_, plain) = font.rasterize('|', 10.0);
        assert!((ink(&b0) / ink(&plain) - 1.0).abs() < 0.03, "{} vs {}", ink(&b0), ink(&plain));
    }
}
