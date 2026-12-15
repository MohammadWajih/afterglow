// The glow renderer's shared part (shimmer.js / pond.js / cloudsea-glow.js
// SCREEN_FS): the screen pass reads three cell-sized textures a wallpaper's light pass filled
//   L0  light for the glyph, the cell's point of light, how far off it is
//   L1  the wash of colour behind the characters
//   L2  the light's colour
// and draws the wash blended between cells, the bloom of the points round each
// pixel, and the cell's character from the ramp . : ; + * # @ by brightness.

struct U {
  cell: vec2f, // one character cell, CSS px
  res: vec2f, // the picture, CSS px
  t: f32,
  flash: f32,
  n: f32,
  dpr: f32,
  atlas: vec2f, // px per glyph slot in the atlas
  ink: vec2f,
  x: array<vec4f, 160>, // the wallpaper's own numbers: see its .wgsl
};
@group(0) @binding(0) var<uniform> u: U;

struct LightOut {
  @location(0) o0: vec4f,
  @location(1) o1: vec4f,
  @location(2) o2: vec4f,
};

@group(0) @binding(1) var L0: texture_2d<f32>;
@group(0) @binding(2) var L1: texture_2d<f32>;
@group(0) @binding(3) var L2: texture_2d<f32>;
@group(0) @binding(4) var atlas: texture_2d<f32>;
@group(0) @binding(5) var samp: sampler;

const REACH_X = 3;
const REACH_Y = 2;

// The bloom of a point `s` bright, `far` (0 near, 1 far off), at offset r (CSS
// px) from its cell's centre: a round glow and a thin cross, faded out before
// the edge of the cells looked at so none is cut off square.
fn bloomAt(s: f32, far: f32, r: vec2f) -> f32 {
  let size = u.cell.y * (0.34 + 0.26 * min(s, 1.6)) * (1.35 - 0.55 * far);
  let round = exp(-dot(r, r) / (size * size));
  let flare = exp(-abs(r.y) / 1.1) * exp(-abs(r.x) / (size * 1.6)) + exp(-abs(r.x) / 1.1) * exp(-abs(r.y) / (size * 1.1));
  let fade = (1.0 - smoothstep(0.55, 1.0, abs(r.x) / (3.5 * u.cell.x))) * (1.0 - smoothstep(0.55, 1.0, abs(r.y) / (2.5 * u.cell.y)));
  return (round + FLARE * flare) * fade;
}

// The wash, the bloom of the points round this pixel, and the cell's character
// for light g: css = the pixel (CSS px), c = its cell
fn screenCol(css: vec2f, c: vec2i, g: f32) -> vec3f {
  let size = vec2i(textureDimensions(L0));
  // behind the characters: the cells' wash, blended smoothly
  var col = textureSampleLevel(L1, samp, css / (u.cell * vec2f(size)), 0.0).rgb;
  // and the bloom of the points in this cell and the cells round it
  for (var dy = -REACH_Y; dy <= REACH_Y; dy++) {
    for (var dx = -REACH_X; dx <= REACH_X; dx++) {
      let n = c + vec2i(dx, dy);
      if (n.x < 0 || n.y < 0 || n.x >= size.x || n.y >= size.y) {
        continue;
      }
      let a = textureLoad(L0, n, 0);
      if (a.y < 0.04) {
        continue;
      }
      let scol = mix(textureLoad(L2, n, 0).rgb, vec3f(1.0), 0.45);
      col += scol * (0.6 * a.y * bloomAt(a.y, a.z, css - (vec2f(n) + 0.5) * u.cell));
    }
  }
  // the cell's character by brightness, so a highlight has a hot middle and a dim rim
  if (g > 0.07) {
    var slot = 6.0;
    if (g < 0.2) {
      slot = 0.0;
    } else if (g < 0.38) {
      slot = 1.0;
    } else if (g < 0.6) {
      slot = 2.0;
    } else if (g < 0.95) {
      slot = 3.0;
    } else if (g < 1.6) {
      slot = 4.0;
    } else if (g < 2.3) {
      slot = 5.0;
    }
    let gcol = textureLoad(L2, c, 0).rgb;
    var ink = gcol * (0.3 + 0.7 * clamp(g * 0.9, 0.0, 1.0));
    ink = mix(ink, vec3f(1.0), clamp((g - 1.2) * 0.6, 0.0, 0.85));
    let q = clamp(floor(ink * 255.0 / 6.0 + 0.5) * 6.0, vec3f(0.0), vec3f(255.0)) / 255.0; // colours in steps of 6, like the web's
    let local = (css - vec2f(c) * u.cell) * u.dpr;
    let raw = textureLoad(atlas, vec2i(i32(slot * u.atlas.x + local.x), i32(local.y)), 0).r;
    col += q * glyphCover(raw, q, u.ink);
  }
  return col;
}
