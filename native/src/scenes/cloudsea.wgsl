// Cloud sea (src/wallpapers/cloudsea-light.js SEA_GLSL and cloudsea-glow.js):
// the glow left after sunset above a rolling sea of cloud.
// x[0] the screen's width in heights, the dusk D, the glow's strength K;
// x[1] the glow's colour; x[2] the shade's; x[3] the look: wash, wexp, wpow,
// lift; x[4] t0, gain, the flash's gain; x[5..9] pulses (rgb, age; < 0: none);
// x[9] their lives. R0, RN, NROWS come from glow.rs.
const HZ = 0.4; // the horizon, as a share of the screen's height
const SUN_X = 0.62; // where the glow is strongest across the screen
const WB = 2.6;
const TRAVEL = 3.0;
const POINT = 2.4;
const FLARE = 0.55; // a point's cross of light (glow.wgsl bloomAt)

struct Sea {
  col: vec3f,
  rim: f32,
  spark: f32,
  up: f32,
  sky: bool,
};

fn profile(j: i32, uu: f32, du: f32) -> f32 {
  let k1 = 1.0 - smoothstep(0.15, 0.45, du * 2.1);
  let n = 0.65 * vn(uu * 0.9, f32(j) * 4.7, 11) + 0.35 * (0.5 + (vn(uu * 2.3 + 5.1, f32(j) * 3.1, 13) - 0.5) * k1);
  return 0.04 + 0.26 * pow(smoothstep(0.2, 0.85, n), 1.1);
}
// the wave and the fading tint a pulse leaves on the crests
fn pulseAt(d: f32, rim: f32) -> vec3f {
  var o = vec3f(0.0);
  for (var i = 0; i < 4; i++) {
    let age = u.x[5 + i].a;
    let life = u.x[9][i];
    if (life <= 0.0 || age < 0.0 || age > life) {
      continue;
    }
    let fade = pow(1.0 - age / life, 1.6);
    let front = min(1.0, age / TRAVEL);
    let dF = R0 * pow(RN / R0, front);
    let lg = log(d / dF) / 0.3;
    let w = exp(-lg * lg) * select(0.6, 1.0, age < TRAVEL + 0.8);
    let v = (w * (0.3 + 1.5 * rim) + rim * 0.2 * smoothstep(0.1, 1.0, front)) * fade;
    o += u.x[5 + i].rgb * v;
  }
  return o;
}
// the sea's light at (x, y); sky = true when the point is above every crest
fn billow(x: f32, y: f32, pix: f32) -> Sea {
  let A = u.x[0].x;
  let D = u.x[0].y;
  let K = u.x[0].z;
  let GC = u.x[1].rgb;
  var o: Sea;
  o.sky = true;
  let dxs = x - A / 2.0;
  let near = exp(-abs(x - A * SUN_X) / 0.55);
  let drift = u.t * 0.12;
  for (var j = NROWS - 1; j >= 0; j--) {
    let d = R0 * pow(RN / R0, f32(j) / f32(NROWS - 1));
    let base = HZ + d;
    let uu = dxs / d * WB + drift + f32(j) * 13.7;
    let du = pix / d * WB;
    let h = profile(j, uu, du) * d;
    let top = base - h;
    if (y < top) {
      continue;
    }
    let s = (base - y) / h; // 1 at the crest, 0 at the foot
    let slope = (profile(j, uu + 0.05, du) - profile(j, uu - 0.05, du)) * 10.0;
    // the flank turned towards the glow catches more of it
    let side = clamp(0.5 - slope * select(1.0, -1.0, x < A * SUN_X) * 0.9, 0.0, 1.0);
    let rim = exp(-(y - top) / (0.006 + 0.05 * d));
    let face = clamp(s, 0.0, 1.0);
    let amb = 0.5 + 0.5 * D;
    let az = 0.25 + 0.9 * near;
    // light running over the crests
    let shimmer = smoothstep(0.55, 0.85, vn(uu * 2.2 - u.t * 0.35, f32(j) * 1.7 + u.t * 0.25, 15)) * rim * (0.1 + 0.4 * near);
    let lit = max(0.0, (0.1 * face + 0.3 * (side - 0.5) * face) * az + rim * (0.3 + 0.9 * near) + shimmer - 0.2 * smoothstep(0.0, -0.6, s));
    // the shade between the crests is cool, the lit parts take the glow's colour
    let cool = 1.0 - (1.0 - near) * (1.0 - rim) * 0.35;
    let c = u.x[2].rgb * amb * cool + GC * K * lit;
    // far rows melt into the glow along the horizon
    let hz = exp(-d / 0.05) * 0.85;
    let hg = min(1.0, 0.3 + 0.7 * near);
    let haze = GC * K * vec3f(0.65, 0.65, 0.4) * hg;
    o.col = c + (haze - c) * hz + pulseAt(d, rim);
    o.rim = rim * (1.0 - hz);
    o.spark = shimmer * (1.0 - hz);
    o.sky = false;
    return o;
  }
  return o;
}
fn seaLight(x: f32, y: f32, pix: f32) -> Sea {
  let A = u.x[0].x;
  let D = u.x[0].y;
  let K = u.x[0].z;
  let GC = u.x[1].rgb;
  var o: Sea;
  o.sky = true;
  if (y > HZ) {
    o = billow(x, y, pix);
  }
  if (o.sky) {
    // sky: the glow along the horizon, fading up to deep blue-black. No sun.
    let toSun = length(vec2f((x - A * SUN_X) * 0.5, (y - HZ) * 2.0)); // wide across, tight up
    let glow = exp(-toSun * 2.6);
    let up = max(0.0, HZ - y) / HZ; // 0 at the horizon, 1 at the top
    let top = vec3f(0.02 + 0.02 * D, 0.025 + 0.02 * D, 0.07 + 0.03 * (1.0 - D));
    let base = mix(GC, top, min(1.0, pow(up, 0.5) * 1.1));
    let band = (0.18 + 1.2 * glow) * K;
    let line = exp(-abs(y - HZ) * 70.0) * glow * 1.5 * K; // the thin bright line where the glow meets the sea
    // streaks of high cloud catching the glow, stronger on the glow's side
    let wide = exp(-abs(x - A * SUN_X) * 0.9);
    let streak = smoothstep(0.55, 0.92, vn(x * 2.2 + u.t * 0.02, y * 34.0, 21)) * exp(-up * 2.4) * wide * K * 0.9;
    o.col = base * band + GC * (line + streak);
    o.rim = 0.0;
    o.spark = 0.0;
    o.up = up;
  }
  // the horizon line takes a pulse's colour too
  if (y <= HZ + 0.02) {
    let line = exp(-abs(y - HZ) * 45.0);
    for (var i = 0; i < 4; i++) {
      let age = u.x[5 + i].a;
      let life = u.x[9][i];
      if (life <= 0.0 || age < 0.0 || age > life) {
        continue;
      }
      o.col += u.x[5 + i].rgb * (line * pow(1.0 - age / life, 1.3) * 0.45 * smoothstep(0.0, 0.6, age));
    }
  }
  o.col += GC * (0.35 * u.flash * u.flash);
  return o;
}

@fragment
fn fs_light(@builtin(position) pos: vec4f) -> LightOut {
  let c = vec2i(pos.xy);
  let P = (vec2f(c) + 0.5) * u.cell / u.res.y;
  let sea = seaLight(P.x, P.y, u.cell.x / u.res.y);
  let o = sea.col;
  let Y = dot(o, vec3f(0.3, 0.59, 0.11));
  var s = 0.0; // only stars are points: clouds do not glitter
  var hue = o / max(max(o.r, max(o.g, o.b)), 1e-3);
  if (sea.sky && sea.up > 0.3 && hash3(c.x, c.y, 9) < 0.0025 + 0.004 * (1.0 - u.x[0].y)) {
    let st = 0.55 * (0.4 + 0.6 * hash3(c.x, c.y, 10)) * (0.6 + 0.4 * sin(u.t * 2.0 + hash3(c.x, c.y, 11) * 6.283));
    if (st > s) {
      s = st;
      hue = vec3f(0.85, 0.88, 1.0);
    }
  }
  s *= 1.0 + 0.8 * u.flash / u.x[4].z;
  var far = 0.6;
  if (!sea.sky) {
    far = clamp(1.0 - (P.y - HZ) / 0.6, 0.0, 1.0);
  }
  let look = u.x[3];
  var out: LightOut;
  out.o0 = vec4f(POINT * s, s, far, Y); // a point's light, the point, far, the cell's light
  out.o1 = vec4f(look.x * pow(1.0 - exp(-look.y * o), vec3f(look.z)), Y); // the wash, the cell's light (softened next)
  out.o2 = vec4f(hue, 0.7 + 0.6 * hash3(c.x, c.y, 8)); // the light's colour, the cell's dice
  return out;
}

// the wash softened (binomial 5 x 5): the crests' outlines are sharp in the
// light, and cell-sized steps in the wash read as pixel art
@group(0) @binding(6) var blurIn: texture_2d<f32>;
@fragment
fn fs_blur(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let w = array<f32, 5>(0.0625, 0.25, 0.375, 0.25, 0.0625);
  let c = vec2i(pos.xy);
  let size = vec2i(textureDimensions(blurIn));
  var s = vec4f(0.0);
  for (var dy = -2; dy <= 2; dy++) {
    for (var dx = -2; dx <= 2; dx++) {
      s += w[dx + 2] * w[dy + 2] * textureLoad(blurIn, clamp(c + vec2i(dx, dy), vec2i(0), size - 1), 0);
    }
  }
  return s;
}

// L1 here is the softened wash. A cell gets a character where its light stands
// above the light round it.
@fragment
fn fs_screen(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let css = pos.xy / u.dpr;
  let c = clamp(vec2i(floor(css / u.cell)), vec2i(0), vec2i(textureDimensions(L0)) - 1);
  let here = textureLoad(L0, c, 0);
  let g = max(here.w - u.x[3].w * textureLoad(L1, c, 0).a - u.x[4].x, 0.0) * u.x[4].y * textureLoad(L2, c, 0).a + here.x;
  return vec4f(screenCol(css, c, g), 1.0);
}
