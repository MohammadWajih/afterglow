// Makes native/src/wallcolours.rs from src/wallpapers/clockcolours.js + palettes.js
// (palettes.js is the one place for wallpaper colours; the Rust file is made from it).
//
//   bun run colours             write it again (after a palette changes)
//   bun run colours -- --check  fail if it's out of date (CI runs this on every build)
//
// (node works too: node native/wallcolours.mjs [--check])
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const check = process.argv.includes("--check");
const { wallColours } = await import("../src/wallpapers/clockcolours.js");

const WALLS = ["jellyfish", "big-jellyfish", "blackcat", "paws", "cloudsea", "shimmer", "pond", "undersea", "sakura", "constellation", "blackhole", "eventhorizon", "planet", "worldmap", "ink", "startrails", "currents", "magnet", "attractor", "silk", "drape", "marble", "satin", "radar", "dashboard", "circuit", "silicon", "silicon-processor", "silicon-dark", "impossible"];
const TINTS = ["cool", "warm", "grey", "green", "amber", "ice", "white", "fire", "spectrum", "colour", "pink", "emerald", "wine", "violet", "bluegold", "red", "nooshie", "sylvester", "mishka", "morning", "dusk", "night", "teal"];
const lit = (c) => `[[${c[0].join(", ")}], [${c[1].join(", ")}]]`;
let arms = "";
for (const wall of WALLS) {
  const base = lit(wallColours(wall, "natural"));
  for (const tint of TINTS) {
    let c;
    try { c = lit(wallColours(wall, tint)); } catch { continue; }
    if (c !== base) arms += `        ("${wall}", "${tint}") => ${c},\n`;
  }
  arms += `        ("${wall}", _) => ${base},\n`;
}
// the big jellyfish says which of its palette's hues it wears
let hues = "";
for (const tint of ["natural", "cool", "warm", "grey", "green"]) {
  for (let h = 0; h < 8; h++) {
    const c = lit(wallColours("big-jellyfish", tint, h));
    if (h > 0 && c === lit(wallColours("big-jellyfish", tint, 0))) break;
    hues += `        ("${tint}", ${h}) => Some(${c}),\n`;
  }
}
const fallback = lit(wallColours("no such wallpaper", "natural"));
const out = `//! What each wallpaper is drawn in, as the corner clock's two colours [top,
//! low] (0..255): light at the top of the digits into the colour at the bottom.
//! Made from src/wallpapers/clockcolours.js and palettes.js (the wallpapers'
//! own palettes) by native/wallcolours.mjs: don't edit it by hand, run
//! bun run colours when a palette changes (CI fails while it's out of date).

pub type Pair = [[u8; 3]; 2];

/// The colours for a wallpaper and its ?tint= ("" or "natural": its own)
pub fn wall_colours(wall: &str, tint: &str) -> Pair {
    match (wall, tint) {
${arms}        _ => ${fallback},
    }
}

/// The big jellyfish in one of its palette's hues
pub fn jelly_hue(tint: &str, hue: usize) -> Option<Pair> {
    match (if tint.is_empty() { "natural" } else { tint }, hue) {
${hues}        _ => None,
    }
}

/// Small text in this colour reads on black: the hue kept, brightened to a
/// floor of lightness (a palette's dark end, like marble's wine or the black
/// hole's embers, would be lost otherwise)
pub fn legible(c: [u8; 3]) -> [u8; 3] {
    let c = c.map(|v| v as f64);
    let k = 215.0 / c[0].max(c[1]).max(c[2]).max(1.0);
    let mut out = if k > 1.0 { c.map(|v| v * k) } else { c };
    let lum = (0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2]) / 255.0;
    if lum < 0.45 {
        out = out.map(|v| v + (255.0 - v) * ((0.45 - lum) / (1.0 - lum)));
    }
    out.map(|v| v.round().clamp(0.0, 255.0) as u8)
}
`;
const file = path.join(root, "native/src/wallcolours.rs");
if (check) {
  // line endings as git may have checked them out
  const now = fs.existsSync(file) ? fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n") : "";
  if (now !== out) {
    console.error("native/src/wallcolours.rs is out of date with src/wallpapers/palettes.js: run `bun run colours` and commit it");
    process.exit(1);
  }
  console.log("native/src/wallcolours.rs is up to date");
} else {
  fs.writeFileSync(file, out);
  console.log(out.split("\n").length, "lines");
}
