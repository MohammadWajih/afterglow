//! Fits `assets/glyph-ink.txt` (see src/ink.rs) from Chrome's ink, measured by
//! scripts/chrome-ink.js (which runs this when it's done):
//!
//!   cargo run --release --bin glyphink -- <chrome-ink.txt> <glyph-ink.txt>
//!
//! For each weight, size and character: rasterise it as the atlas does, and
//! find the shift (ink::SHIFTS_TRIED) and the k and g that bring its ink at
//! the 16 levels nearest Chrome's.

use afterglow_native::gpu::{FONT_BOLD, FONT_REGULAR};
use afterglow_native::ink::{self, FIRST, LAST};
use std::collections::HashMap;

/// Headless Edge draws a little heavier than the WebView2 the 0.1.24 reference
/// stills were made in (WS4 saw it on the points family). So its ink is
/// scaled by this before the fit, chosen on the reference pictures themselves:
/// over the GPU picture suite, 1.0 left the stills x1.009 bright on average
/// (195 pass), 0.99 x1.003 (204), 0.985 x0.998 with the least difference
/// (204; light off by 0.89% on average, boxes 1.77%). Clocks and sakura left out.
const CALIBRATE: f32 = 0.985;

/// A shift is taken only where its fit's error is under this share of the
/// unshifted fit's: it pays off for stems ('|' at 7.2 px: 0.003 against 0.114),
/// while small gains only moved the dim points family's glyphs about.
const SHIFT_WINS: f32 = 0.5;

/// One weight and size of Chrome's table: each character's ink at the 16 levels
struct Measured {
    weight: u32,
    px: f32,
    ink: HashMap<u32, Vec<f32>>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(from), Some(to)) = (args.first(), args.get(1)) else {
        return eprintln!("usage: glyphink <chrome-ink.txt> <glyph-ink.txt>");
    };
    let text = std::fs::read_to_string(from).unwrap_or_else(|e| panic!("{from}: {e}"));
    let mut sizes: Vec<Measured> = Vec::new();
    let mut source = String::new();
    for line in text.lines() {
        if let Some(c) = line.strip_prefix('#') {
            source += &format!("#   {}\n", c.trim());
            continue;
        }
        let v: Vec<f32> = line.split_whitespace().skip(if line.starts_with("w ") { 1 } else { 0 }).filter_map(|x| x.parse().ok()).collect();
        if line.starts_with("w ") {
            sizes.push(Measured { weight: v[0] as u32, px: v[1], ink: HashMap::new() });
        } else if let Some(m) = sizes.last_mut() {
            m.ink.insert(v[0] as u32, v[1..].to_vec());
        }
    }
    // each size on its own thread (the fit is a few thousand tries a character)
    let lines: Vec<String> = std::thread::scope(|s| {
        let jobs: Vec<_> = sizes
            .iter()
            .map(|m| {
                s.spawn(move || {
                    let font = fontdue::Font::from_bytes(if m.weight == 700 { FONT_BOLD } else { FONT_REGULAR }, fontdue::FontSettings::default()).expect("the bundled font");
                    let mut line = format!("{} {}", m.weight, m.px);
                    for code in FIRST..=LAST {
                        let chr = char::from_u32(code).unwrap();
                        let chrome = m.ink.get(&code).map(|c| c.iter().map(|v| v * CALIBRATE).collect::<Vec<f32>>());
                        // each shift with its best k and g; a shift wins only if it fits
                        // much nearer than no shift (SHIFT_WINS); the unshifted fit is kept
                        // too, for cells too narrow for the shift
                        let (mut best, mut plain) = ((1.0, 1.0, 0, f32::MAX), (1.0, 1.0, f32::MAX));
                        if let Some(c) = &chrome {
                            for dx in ink::SHIFTS_TRIED {
                                let (.., raw) = ink::shifted(&font, chr, m.px, dx);
                                let (k, g, e) = ink::fit(&raw, c);
                                if dx == 0 {
                                    plain = (k, g, e);
                                    best = (k, g, 0, e);
                                } else if e < best.3 && e < plain.2 * SHIFT_WINS {
                                    best = (k, g, dx, e);
                                }
                            }
                        }
                        let (k, g, dx, _) = best;
                        // "k,g" for no shift, "k,g,dx,k0,g0" with one
                        line += &if dx == 0 { format!(" {k:.2},{g:.3}") } else { format!(" {k:.2},{g:.3},{dx},{:.2},{:.3}", plain.0, plain.1) };
                    }
                    line
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().expect("a fit")).collect()
    });
    let head = format!(
        "# Each character's ink against Chrome's (src/ink.rs): made by `bun scripts/chrome-ink.js`, do not edit by hand.\n\
         # <weight> <device px>, then for each character from code {FIRST} to {LAST} k,g or k,g,dx,k0,g0; the atlas holds min(1, g * coverage^k) of the glyph drawn dx/4 px right (k0, g0: not shifted).\n\
         # Fitted for the ink curve {:?}, to Chrome's ink x{CALIBRATE} (glyphink.rs CALIBRATE), from its table:\n{source}",
        *afterglow_native::gpu::INK
    );
    std::fs::write(to, head + &lines.join("\n") + "\n").unwrap_or_else(|e| panic!("{to}: {e}"));
    println!("wrote {to}: {} sizes", lines.len());
}
