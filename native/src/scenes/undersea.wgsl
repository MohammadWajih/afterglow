// Under the surface (docs/ideas/glitter/under-compute.js, the approved mock):
// shimmer's water seen from below. Each cell's ray goes up from the eye to the
// surface and bends out through it (Snell): sky where it gets out, a dark
// mirror of the deep past the critical angle; the sun glints where the slope
// sends it into the eye; light shafts are traced along each ray from where the
// ripples focus the sunlight.
//
// Four passes: fs_light (every cell's surface light, into RAW0 / RAW1 / L2),
// fs_shaft (the shafts, one in every 2 x 2 cells), fs_mix (the shafts
// smoothed into the wash, and the net of light: characters only where the
// surface is brighter than round it) and fs_screen (glow.wgsl's screen pass).
// The constants (ETA, DEPTH, ...) and the waves' tables come from undersea.rs.
//
// x[0..3] the waves' phases; x[3..9] sky, sun, haze, deep, dark, ray colours;
// x[9] the sun in the air; x[10] the sun's light in the water (towards it);
// x[11..14] rings on the surface: (x, z, radius, strength); x[14..17] their
// colours; x[17..25] waiting apps (CSS px x, y, how lit); x[25..33] their colours

@group(0) @binding(6) var RAW0: texture_2d<f32>;
@group(0) @binding(7) var RAW1: texture_2d<f32>;
@group(0) @binding(8) var SHAFT: texture_2d<f32>;

const NW = 12;
const NSWELL = 5;

// the eye's ray through a cell's middle (CSS px px)
fn eyeRay(px: vec2f) -> vec3f {
  let p = vec2f((px.x - 0.5 * u.res.x) / u.res.y, -(px.y - 0.5 * u.res.y) / u.res.y);
  return normalize(vec3f(p.x * UFOV, SP + p.y * UFOV * CP, CP - p.y * UFOV * SP));
}

@fragment
fn fs_light(@builtin(position) pos: vec4f) -> LightOut {
  let c = vec2i(pos.xy);
  let px = (vec2f(c) + 0.5) * u.cell;
  let d = eyeRay(px);
  let H = u.res.y;
  let t = u.t;
  let fl = u.flash;
  let lowF = smoothstep(LOW0, LOW1, px.y / H);
  let sky_c = u.x[3].rgb;
  let sun_c = u.x[4].rgb;
  let haze = u.x[5].rgb;
  let deep = u.x[6].rgb;
  let dark = u.x[7].rgb;
  let ray_c = u.x[8].rgb;
  let sunv = u.x[9].xyz;
  var wash: vec3f;
  var col: vec3f;
  var g = 0.0;
  var s = 0.0;
  var lum = 0.0;
  var up = 0.0;
  if (d.y > 0.004) {
    up = 1.0;
    let tH = DEPTH / d.y;
    let w = d.xz * tH;
    let fog = exp(-tH * FOG);
    let fw = tH * u.cell.y / H * UFOV / d.y; // how much surface one cell covers, the long way
    // shimmer's water, as it is
    let ww = w + 0.7 * vec2f(sin(w.y * 0.31 + t * 0.07), sin(w.x * 0.27 - t * 0.05)) + 0.3 * vec2f(sin(w.y * 0.83 + w.x * 0.4 + 1.3), sin(w.x * 0.71 - w.y * 0.3 + t * 0.04));
    let wr = ww + 0.14 * vec2f(sin(ww.y * 2.3 + ww.x * 0.9 + t * 0.3), sin(ww.x * 2.1 - ww.y * 1.1 - t * 0.25));
    var gr = vec2f(0.0);
    var vr = 0.0;
    var hs = 0.0;
    for (var k = 0; k < NW; k++) {
      let fk = f32(k);
      var st = ST[k];
      var wi = ww;
      if (k >= NSWELL) {
        st *= 0.85 * (0.55 + 0.45 * sin((ww.x * PX[k] + ww.y * PY[k]) * 0.45 + fk * 2.1 + t * 0.05));
        wi = wr;
      }
      let keep = 1.0 - smoothstep(0.25, 0.6, fw / LAM[k]);
      if (keep > 0.0) {
        let a = (DX[k] * wi.x + DY[k] * wi.y) * KK[k] - u.x[k / 4][k % 4] + fk * 1.7;
        let v = st * cos(a) * keep;
        gr += vec2f(DX[k], DY[k]) * v;
        if (k < NSWELL) {
          hs += st * sin(a) * keep / KK[k];
        }
      }
      vr += st * st * 0.5 * (1.0 - keep * keep);
    }
    // message rings: a short train of ripples
    var rk = 0.0;
    var rc = vec3f(0.0);
    for (var j = 0; j < 3; j++) {
      let R = u.x[11 + j];
      if (R.w <= 0.0) {
        continue;
      }
      let e2 = w - R.xy;
      let dd = length(e2) + 1e-6;
      let e = dd - R.z;
      let env = exp(-(e * e) / 0.12) * R.w;
      if (env < 0.01) {
        continue;
      }
      let v = 0.34 * env * cos(e * 9.0);
      gr += v * e2 / dd;
      if (env > rk) {
        rk = env;
        rc = u.x[14 + j].rgb;
      }
    }
    // refract the eye's ray out through the surface
    let n = normalize(vec3f(-gr.x, 1.0, -gr.y));
    let ci = dot(d, n);
    let kk = 1.0 - ETA * ETA * (1.0 - ci * ci);
    var sky = 0.0;
    if (kk <= 0.0) {
      // turned back down: a mirror of the dark deep
      let ry = d.y - 2.0 * ci * n.y;
      sky = MIR * (0.02 + 0.17 * exp(ry * 2.4));
    } else {
      let ct = sqrt(kk);
      let q = ETA * ci - ct;
      let tv = ETA * d - q * n; // the ray in the air
      let r0 = ((ETA - 1.0) / (ETA + 1.0)) * ((ETA - 1.0) / (ETA + 1.0));
      let fres = r0 + (1.0 - r0) * pow(1.0 - ct, 5.0);
      let toSun = 1.0 - dot(tv, sunv);
      let aureole = 0.95 * exp(-toSun / 0.06) + 0.35 * exp(-toSun / 0.35);
      sky = (1.0 - fres) * (0.12 + 0.26 * pow(max(0.0, tv.y), 0.8) + aureole) + fres * 0.14;
    }
    sky += rk * 0.65;
    let rough = smoothstep(0.0, 0.02, vr) * 0.6;
    sky = sky * (1.0 - rough) + 0.14 * rough;
    sky *= 1.0 - 0.6 * lowF;
    // the sun's glint, shimmer's way, and the cell's point of glitter
    var h = ETA * d - sunv;
    if (h.y < 0.0) {
      h = -h;
    }
    let want = vec2f(-h.x, -h.z) / max(1e-3, h.y);
    let dd2 = gr - want;
    let d2 = dot(dd2, dd2);
    let t2 = UTOL2 + vr;
    let th = UTOL2 * 6.0 + vr;
    var glint = 2.4 * (UTOL2 / t2) * exp(-d2 / (2.0 * t2)) + 0.4 * (UTOL2 * 6.0 / th) * exp(-d2 / (2.0 * th));
    let fa = TAU * hash3(c.x, c.y, 1);
    let fr = 0.1 + 0.25 * hash3(c.x, c.y, 3);
    let fm = 0.06 * sqrt(-2.0 * log(max(1e-4, hash3(c.x, c.y, 2)))) * select(1.0, 2.6, hash3(c.x, c.y, 5) > 0.8);
    let hb = hash3(c.x, c.y, 4);
    let fb = 0.45 + 1.55 * hb * hb;
    let ma = fa + t * fr;
    let sd = dd2 + fm * vec2f(cos(ma), sin(ma));
    let s0 = 0.0015;
    let ts = s0 + vr * 0.5;
    s = smoothstep(0.2, 0.9, (s0 / ts) * exp(-dot(sd, sd) / (2.0 * ts))) * fb;
    glint *= fog * (1.0 + 1.2 * fl);
    s *= fog * (1.0 + 0.8 * fl) * (1.0 + 2.0 * rk);
    lum = sky * fog;
    // waiting apps: the swells' crests passing through the app's band light up in its colour
    var lampG = 0.0;
    var lampWash = 0.0;
    var lampCol = vec3f(0.0);
    var hasCol = false;
    var lampW = vec3f(0.0);
    for (var j = 0; j < 8; j++) {
      let L = u.x[17 + j];
      if (L.z <= 0.0) {
        continue;
      }
      let ex = (px.x - L.x) / (GLX * H);
      let ey = (px.y - L.y) / (GLY * H);
      let e2 = ex * ex + ey * ey;
      if (e2 > 1.6) {
        continue;
      }
      // one even strength over the whole patch, softening only at its rim
      let wt = (1.0 - smoothstep(0.45, 1.0, e2)) * L.z;
      let crest = smoothstep(0.15, 0.9, hs / HRMS) * wt;
      let lc = u.x[25 + j].rgb;
      if (crest > 0.02) {
        lampG = max(lampG, crest * LAMP);
        lampCol = lc;
        hasCol = true;
        lampWash += crest * 0.16;
      }
      lampWash += wt * 0.02;
      lampW = lc;
    }
    // the wash: the surface's light, melting into the haze with distance
    wash = haze * (1.0 - fog) * HAZE + deep * fog * 0.7 + sky_c * lum * 0.34 + sun_c * glint * 0.12;
    g = glint;
    col = mix(sky_c, sun_c, clamp(glint * 0.6, 0.0, 1.0));
    if (rk > 0.05) {
      col = mix(col, rc, clamp(rk * 2.2, 0.0, 1.0));
      wash += rc * rk * 0.06;
    }
    g *= 1.0 + 0.5 * fl;
    g = max(g, lampG);
    if (hasCol) {
      col = lampCol;
    }
    wash += lampW * lampWash;
  } else {
    // the deep: the haze at the horizon, dark quickly below it
    let hzY = 0.5 * H + tan(PITCH) / UFOV * H;
    let down = clamp((px.y - hzY) / (H - hzY), 0.0, 1.0);
    wash = mix(haze * 0.9, dark, pow(down, 0.35));
    col = ray_c;
    // specks drifting up
    let rr = f32(c.y) + t * 0.5;
    let pr = i32(floor(rr / 4.0));
    let pc = c.x / 4;
    if (hash3(pc, pr, 21) < 0.04 && c.x % 4 == i32(floor(hash3(pc, pr, 22) * 4.0)) && i32(floor(rr)) % 4 == 0) {
      s = 0.05;
    }
    g *= 1.0 + 0.5 * fl;
  }
  var out: LightOut;
  out.o0 = vec4f(g + POINT * s, s, lum, up);
  out.o1 = vec4f(wash, 1.0);
  out.o2 = vec4f(col, 1.0);
  return out;
}

// The shafts, traced: walk the eye's ray through the water; the sunlight at each
// step came down from a point on the surface, focused by the swells' curvature
// there (a ripple is a lens). One in every 2 x 2 cells.
@fragment
fn fs_shaft(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let c = vec2i(pos.xy) * 2;
  let d = eyeRay((vec2f(c) + 0.5) * u.cell);
  let sl = u.x[10].xyz;
  var tmax = REACH;
  if (d.y > 0.004) {
    tmax = min(DEPTH / d.y, REACH);
  }
  let look = dot(d, sl);
  let forward = 0.06 + exp(-(1.0 - look) / 0.3);
  let jit = hash3(c.x, c.y, 41);
  let dt = tmax / f32(STEPS);
  var sum = 0.0;
  for (var k = 0; k < STEPS; k++) {
    let tt = (f32(k) + jit) * dt;
    let p = d * tt;
    let under = DEPTH - p.y;
    if (under <= 0.02) {
      continue;
    }
    let back = under / sl.y;
    let q = p.xz + sl.xz * back; // where its light came through the surface
    var lap = 0.0;
    for (var w = 2; w < 9; w++) {
      lap -= ST[w] * KK[w] * cos((DX[w] * q.x + DY[w] * q.y) * KK[w] - u.x[w / 4][w % 4] + f32(w) * 1.7);
    }
    let gg = 1.0 + FOC * under * lap;
    let focus = 1.0 / max(0.28, abs(gg));
    let bunch = pow(max(0.0, focus - 1.05), 1.6);
    sum += bunch * exp(-(tt + back) * FOG * 1.4) * dt;
  }
  return vec4f(sum * forward * 0.12, 0.0, 0.0, 1.0);
}

// The shafts smoothed and added to the wash, and the net of light
struct MixOut {
  @location(0) l0: vec4f,
  @location(1) l1: vec4f,
};
@fragment
fn fs_mix(@builtin(position) pos: vec4f) -> MixOut {
  let c = vec2i(pos.xy);
  let size = vec2i(textureDimensions(RAW0));
  let half = vec2i(textureDimensions(SHAFT));
  let raw = textureLoad(RAW0, c, 0);
  // the shafts: each cell takes its 2 x 2 block's value, smoothed (5 x 3 boxes, twice)
  var a = 0.0;
  // the net: the light round the cell (a 9 x 5 box)
  var b = 0.0;
  for (var dy = -2; dy <= 2; dy++) {
    let ry = clamp(c.y + dy, 0, size.y - 1);
    let wy = f32(3 - abs(dy)) / 9.0;
    for (var dx = -4; dx <= 4; dx++) {
      let rx = clamp(c.x + dx, 0, size.x - 1);
      let wx = f32(5 - abs(dx)) / 25.0;
      a += wx * wy * textureLoad(SHAFT, min(vec2i(rx, ry) / 2, half - 1), 0).x;
      b += textureLoad(RAW0, vec2i(rx, ry), 0).z;
    }
  }
  b /= 45.0;
  let px = (vec2f(c) + 0.5) * u.cell;
  let d = eyeRay(px);
  var side = 0.35 + 0.65 * smoothstep(0.02, 0.3, d.y);
  if (d.y < 0.0) {
    side = exp(d.y * 5.0) * 0.35;
  }
  let v = AREF * pow(max(a, 0.0) / AREF, 1.0 + CLEAR) * RAYG * 1.6 * side * (1.0 - 0.8 * smoothstep(0.66, 0.86, px.y / u.res.y));
  var g = raw.x;
  if (raw.w > 0.5) {
    g += min(0.9, max(0.0, raw.z - b) * NETG / (1.0 + 1.5 * b)) * (1.0 + 0.5 * u.flash);
  }
  // how far off the cell is, the way shimmer's points size their bloom
  let pp = vec2f((px.x - 0.5 * u.res.x) / u.res.y, -(px.y - 0.5 * u.res.y) / u.res.y);
  let sd = normalize(vec3f(pp.x * 0.808, -0.7071 + pp.y * 0.808 * 0.7071, 0.7071 + pp.y * 0.808 * 0.7071));
  let far = smoothstep(9.0, 13.5, 6.0 / -sd.y);
  var out: MixOut;
  out.l0 = vec4f(g, raw.y, far, 1.0);
  out.l1 = vec4f(textureLoad(RAW1, c, 0).rgb + u.x[8].rgb * v, 1.0);
  return out;
}

@fragment
fn fs_screen(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let css = pos.xy / u.dpr;
  let c = clamp(vec2i(floor(css / u.cell)), vec2i(0), vec2i(textureDimensions(L0)) - 1);
  return vec4f(screenCol(css, c, textureLoad(L0, c, 0).x), 1.0);
}
