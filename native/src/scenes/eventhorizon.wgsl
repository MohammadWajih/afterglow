// Event horizon on the graphics card (after common.wgsl, night.wgsl,
// worldmap.wgsl and the constants eventhorizon.rs writes): the same maths as
// the CPU version in eventhorizon.rs, one texel per character cell.
//
//   fs_light   each cell's light from the trace: streaks, clouds, the busy
//              texture, dark gas, threads, shadow clumps, waiting apps
//   fs_cells   the hole's light shone out through the gas, dust, then the
//              character and its colour (worldmap.wgsl's cells), and what glows
//   fs_blur_h, fs_blur_v   the glow behind the characters
//   fs_map     (worldmap.wgsl) the characters over the glow
//
//   u.x[0]      left empty: fs_map's halos (none)
//   u.x[1]      the hole's centre (CSS px), the shadow's radius, a clump's size
//   u.x[2]      flash, the crescent's flare, how many clumps, how many message bands
//   u.x[3]      the crescent's flare colour
//   u.x[4..20]  the clumps: (x, y, fade, bright), (r, g, b, waiting app's place or -1)
//   u.x[20..24] the message bands: (seconds since, r, g, b)

// once per size: each crossing of the disk (radius, angle, brightening, log radius) ...
@group(0) @binding(4) var hitA: texture_2d<f32>;
@group(0) @binding(5) var hitB: texture_2d<f32>;
@group(0) @binding(6) var hitC: texture_2d<f32>;
// ... (crossings, crescent, star, stroke direction) and (fell in, lanes per cell, distance to the hole, the hole's light left there)
@group(0) @binding(7) var info: texture_2d<f32>;
@group(0) @binding(8) var info2: texture_2d<f32>;
// noise along each lane, a turn wide; the palette
@group(0) @binding(9) var tStreaks: texture_2d<f32>;
@group(0) @binding(10) var tChips: texture_2d<f32>;
@group(0) @binding(11) var tMottle: texture_2d<f32>;
@group(0) @binding(12) var palTex: texture_2d<f32>;
// fs_light's results: light and ink kept; dark gas, cloud, threads, shadow clumps; stroke, binary, waiting app, its tint
@group(0) @binding(13) var litTex: texture_2d<f32>;
@group(0) @binding(14) var auxTex: texture_2d<f32>;
@group(0) @binding(15) var aux2Tex: texture_2d<f32>;
// this frame's dust (strength, glint), from the CPU
@group(0) @binding(16) var dustTex: texture_2d<f32>;
// the glow's two sources, then blurred across
@group(0) @binding(17) var washSrc: texture_2d<f32>;
@group(0) @binding(18) var nearSrc: texture_2d<f32>;
@group(0) @binding(19) var washH: texture_2d<f32>;
@group(0) @binding(20) var nearH: texture_2d<f32>;

// a smoothstep that also runs downhill (a > b), like noise.rs smooth()
fn sm(a: f32, b: f32, v: f32) -> f32 {
  let t = clamp((v - a) / (b - a), 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}

// value noise repeating every p in x (eventhorizon.rs vnp)
fn vnp(x: f32, y: f32, s: i32, p: i32) -> f32 {
  let ix = floor(x);
  let iy = floor(y);
  var fx = x - ix;
  var fy = y - iy;
  fx = fx * fx * (3.0 - 2.0 * fx);
  fy = fy * fy * (3.0 - 2.0 * fy);
  let i0 = ((i32(ix) % p) + p) % p;
  let i1 = (i0 + 1) % p;
  let j = i32(iy);
  let a = hash3(i0, j, s);
  let b = hash3(i1, j, s);
  let c = hash3(i0, j + 1, s);
  let d = hash3(i1, j + 1, s);
  return a + (b - a) * fx + (c - a) * fy + (a - b - c + d) * fx * fy;
}

fn cloudTex(x: f32, y: f32, s: i32) -> f32 {
  return 0.55 * vnp(x, y, s, 12) + 0.3 * vnp(x * 2.0, y * 2.0, s + 7, 24) + 0.15 * vnp(x * 4.0, y * 4.0, s + 13, 48);
}

// a lane's noise `turn` turns round (eventhorizon.rs Table::at)
fn tab(tx: texture_2d<f32>, lane: f32, turn: f32) -> f32 {
  let size = vec2i(textureDimensions(tx));
  let l = min(i32(max(lane, 0.0)), size.y - 1);
  let x = (turn - floor(turn)) * f32(size.x);
  let i = min(i32(x), size.x - 1);
  let f = x - f32(i);
  return mix(textureLoad(tx, vec2i(i, l), 0).r, textureLoad(tx, vec2i((i + 1) % size.x, l), 0).r, f);
}

fn pal(k: f32) -> vec3f {
  return textureLoad(palTex, vec2i(i32(clamp(k, 0.0, 1.0) * 255.0), 0), 0).rgb;
}

// Rust's f32::round: halves away from zero
fn rnd(x: f32) -> f32 {
  return sign(x) * floor(abs(x) + 0.5);
}

// the clouds at one crossing: density and light
fn clouds(r: f32, az: f32, lr: f32, t: f32) -> vec2f {
  if (sm(0.2, 0.5, lr) <= 0.01) {
    return vec2f(0.0);
  }
  let w = SPEED * pow(r, -1.5);
  var dens = 0.0;
  var lit = 0.0;
  for (var k = 0; k < 2; k++) {
    let ph = t / PERIOD + f32(k) * 0.5;
    let fp = ph - floor(ph);
    let cyc = i32(floor(ph));
    let wt = 1.0 - abs(2.0 * fp - 1.0);
    let ac = az - w * fp * PERIOD;
    let x = (ac / TAU) * 12.0;
    let y = log(r) * 4.2;
    let s = 31 + k * 17 + cyc * 3;
    let v0 = cloudTex(x, y, s);
    let v1 = cloudTex(x, y - 0.22, s);
    dens += wt * v0;
    lit += wt * (v0 - v1);
  }
  return vec2f((0.3 - 0.18 * GAS) + (0.7 + 0.18 * GAS) * sm(0.36, 0.74, dens), clamp(0.5 + 3.0 * lit, 0.0, 1.0));
}

struct Hit {
  rgb: vec3f,
  alpha: f32,
  stroke: f32,
  cloud: f32,
};

// one crossing (eventhorizon.rs Fixed::of + shade)
fn shade(r: f32, az: f32, g: f32, lr: f32, lpc: f32, t: f32, flash: f32) -> Hit {
  let lf = lr * NL;
  let lane = floor(lf);
  let fr = lf - lane;
  let lw = SPEED * pow(RIN * exp(((lane + 0.5) / NL) * LRS), -1.5);
  let gapC = 1.0 - sm(0.25, 0.9, lpc);
  let gap = 1.0 - gapC * 0.9 * sm(0.6, 0.95, abs(2.0 * fr - 1.0));
  let sz = 1.0 - sm(0.25, 0.6, lr);
  let cz = sm(0.2, 0.5, lr);
  let beam = 0.35 + 0.65 * pow(g, 0.9);
  let heat = exp(-lr * 2.6);
  let fade = sm(0.9, 0.5, lr);
  let a = az - lw * t;
  let streak = tab(tStreaks, lane, a / TAU);
  let cl = clouds(r, az, lr, t);
  let dens = cl.x;
  let lit = cl.y;
  let is = beam * sz * (0.12 + 2.0 * heat) * (0.12 + 1.1 * streak) * gap;
  let gk = 0.6 * GAS;
  let litF = (0.1 + 1.3 * lit) * (1.0 - gk) + gk * (0.03 + 1.9 * lit * lit);
  let ic = beam * cz * (0.3 + 0.6 * heat) * dens * litF;
  var i = is + ic;
  let temp = 0.12 + 0.6 * heat + 0.3 * min(i * GAIN * 0.5, 1.0) + 0.1 * (g - 1.0) + 0.15 * cz * (lit - 0.5);
  let alpha = clamp(sz * 0.95 + cz * dens * 0.95, 0.0, 1.0) * fade;
  let gb = i32(floor((a / TAU) * 220.0 + lane * 13.0));
  var grain = 0.0;
  if (hash3(gb, i32(lane), 5) > 0.985) {
    grain = sz * 0.8;
  }
  var add = vec3f(0.0);
  let bands = i32(u.x[2].w);
  for (var k = 0; k < bands; k++) {
    let m = u.x[20 + k];
    let e = m.x;
    let lm = 0.75 * pow(1.0 - e / 4.0, 1.3);
    let d = (lr - lm) / 0.035;
    add += m.yzw * (exp(-d * d) * (0.6 + 0.4 * streak) * sm(0.0, 0.4, e) * 1.3);
  }
  i *= GAIN * (1.0 + flash);
  let c = pal(temp);
  let wh = sm(0.6, 1.5, is * GAIN * (0.3 + heat)) + 0.25 * sm(0.6, 1.0, lit) * ic * GAIN;
  var h: Hit;
  h.rgb = (c + (1.0 - c) * wh) * i + grain + add;
  h.alpha = max(alpha, clamp(add.x + add.y + add.z, 0.0, 1.0));
  h.stroke = sz * sm(0.05, 0.25, is * GAIN) * (0.55 + 0.45 * streak);
  h.cloud = cz * dens;
  return h;
}

struct Light {
  @location(0) lit: vec4f,
  @location(1) aux: vec4f,
  @location(2) aux2: vec4f,
};

@fragment
fn fs_light(@builtin(position) pos: vec4f) -> Light {
  let cell = vec2i(pos.xy);
  let cols = i32(textureDimensions(info).x);
  let c = cell.y * cols + cell.x;
  let t = u.t;
  let inf = textureLoad(info, cell, 0);
  let hits = i32(inf.x + 0.5);
  let ring = inf.y;
  let star = inf.z;
  let lpc = textureLoad(info2, cell, 0).y;
  let flash = u.x[2].x;
  var hs = array<vec4f, 3>(textureLoad(hitA, cell, 0), textureLoad(hitB, cell, 0), textureLoad(hitC, cell, 0));
  var rgb = vec3f(0.0);
  var tr = 1.0;
  var st = 0.0;
  var cl0 = 0.0;
  for (var k = 0; k < hits; k++) {
    let hh = hs[k];
    let h = shade(hh.x, hh.y, hh.z, hh.w, select(2.0, lpc, k == 0), t, flash);
    rgb += tr * h.rgb * h.alpha;
    if (k == 0) {
      st = h.stroke;
      cl0 = h.cloud;
    }
    tr *= 1.0 - h.alpha * 0.88;
    if (tr < 0.03) {
      break;
    }
  }
  // waiting apps' clumps
  var ap = -1.0;
  var tint = 0.0;
  let nc = i32(u.x[2].z);
  if (hits > 0 && nc > 0) {
    let p = (vec2f(cell) + 0.5) * u.cell;
    let blob = u.x[1].w;
    var add = vec3f(0.0);
    var cm = 0.0;
    for (var k = 0; k < nc; k++) {
      let a = u.x[4 + 2 * k];
      let b = u.x[5 + 2 * k];
      let d = (p - a.xy) / vec2f(blob, blob * 0.8);
      let d2 = dot(d, d);
      if (d2 > 9.0) {
        continue;
      }
      let v = exp(-d2) * a.z;
      cm = max(cm, v);
      add += b.xyz * (2.6 * v * a.w);
      if (v > 0.35 && b.w >= 0.0) {
        ap = b.w;
      }
    }
    let keep = 1.0 - 0.96 * clamp(cm * 1.6, 0.0, 1.0);
    rgb = rgb * keep + add;
    let m = max(rgb.x, max(rgb.y, rgb.z));
    if (cm > 0.05 && m > 1.0) {
      rgb /= m;
    }
    tint = cm;
  }
  // the crescent
  if (ring > 0.02) {
    let rr = ring * (0.75 + 0.25 * sin(t * 0.7 + f32(c))) * 0.9;
    let ringA = u.x[2].y;
    let ringC = u.x[3].xyz;
    rgb += rr * (vec3f(0.95, 0.9, 1.0) + ringA * (ringC - vec3f(0.95, 0.9, 1.0)) * 1.5);
  }
  if (star > 0.0 && tr > 0.5) {
    let tw = star * tr * (0.6 + 0.4 * sin(t * (0.5 + star) + f32(c)));
    rgb += vec3f(tw * 0.85, tw * 0.85, tw);
  }
  var keep = 1.0;
  var dg = 0.0;
  var oc = 0.0;
  var th = 0.0;
  var bk = 0.0;
  if (hits > 0) {
    let h0 = hs[0];
    let r0 = h0.x;
    let lr0 = h0.w;
    let ln = floor(lr0 * NL * 2.0);
    let e3 = exp(-lr0 * 3.0);
    let lw = SPEED * pow(RIN * exp(((ln + 0.5) / (NL * 2.0)) * LRS), -1.5);
    let w0 = SPEED * pow(r0, -1.5);
    let yl = log(r0);
    let u0 = (h0.y - lw * t) / TAU;
    let ch2 = sm(0.6 - 0.1 * e3, 0.78 - 0.08 * e3, tab(tChips, ln, u0)) * CHAOS;
    if (lr0 > 0.25) {
      dg = sm(0.58, 0.66, vnp(u0 * 10.0 + lr0 * 3.0, lr0 * 14.0, 43, 10)) * sm(0.25, 0.4, lr0);
    }
    keep = 1.0 - 0.9 * ch2;
    let m = 0.65 * tab(tMottle, ln, u0) + 0.35 * hash3(c, i32(floor(t * 2.5 + hash3(c, 1, 45) * 9.0)), 46);
    keep *= 1.0 + CHAOS * (0.25 + 1.15 * m * sqrt(sqrt(m)) - 0.75);
    if (tint > 0.05) {
      keep = min(keep, 1.0);
    }
    if (hash3(c, i32(floor(t * 3.0 + hash3(c, 2, 47) * 11.0)), 48) > 0.992) {
      rgb += vec3f(0.9, 0.85, 0.95);
    }
    for (var k = 0; k < 2; k++) {
      let ph = t / PERIOD + f32(k) * 0.5;
      let fp = ph - floor(ph);
      let cyc = i32(floor(ph));
      let wt = 1.0 - abs(2.0 * fp - 1.0);
      let uu = (h0.y - w0 * fp * PERIOD) / TAU;
      let sd = k * 5 + cyc * 3;
      let lanes = 0.7 * vnp(uu * 7.0 + yl * 2.2, yl * 5.0, 61 + sd, 7) + 0.3 * vnp(uu * 14.0 + yl * 4.0, yl * 10.0, 63 + sd, 14);
      let fil = 1.0 - abs(2.0 * vnp(uu * 18.0 + yl * 4.0, yl * 11.0, 62 + sd, 18) - 1.0);
      oc += wt * max(sm(0.56, 0.74, lanes), 0.85 * sm(0.86, 0.97, fil));
      if (lr0 <= 0.04 || lr0 >= 0.85) {
        continue;
      }
      let n1 = vnp(uu * 14.0 + yl * 3.0 + 0.5 * sin(t * 0.5 + yl * 7.0 + f32(k)), yl * 8.0 + t * 0.12, 71 + sd, 14);
      let z = (n1 - 0.5) / 0.028;
      if (abs(z) < 3.5) {
        th += wt * exp(-z * z);
      }
    }
    oc = min(oc * OCC, 1.0) * sm(0.03, 0.16, lr0);
    th *= THR * sm(0.04, 0.18, lr0) * (1.0 - sm(0.55, 0.85, lr0));
    // small round clumps circling the hole: each casts a shadow ray
    let p = (vec2f(cell) + 0.5) * u.cell - u.x[1].xy;
    let th0 = atan2(p.y, p.x);
    let rl = log(max(length(p), 1.0) / u.x[1].z);
    let x = ((th0 + 0.025 * t) / TAU) * 70.0;
    let y = (rl * 70.0) / TAU;
    bk = sm(0.7, 0.8, 0.7 * vnp(x, y, 81, 70) + 0.3 * vnp(x * 2.0, y * 2.0, 82, 140)) * sm(0.03, 0.12, lr0);
  }
  var stroke = 0.0;
  if (hits > 0) {
    stroke = st;
  } else if (ring > 0.15) {
    stroke = 1.0;
  }
  var o: Light;
  o.lit = vec4f(rgb * min(keep, 1.0), keep);
  o.aux = vec4f(oc, cl0, th, bk);
  o.aux2 = vec4f(stroke, dg, ap, tint);
  return o;
}

// how much of its cell each character inks (eventhorizon.rs ink_of), by slot
fn inkOf(slot: i32) -> f32 {
  switch slot {
    case 5: { return 0.06; }
    case 6: { return 0.05; }
    case 7: { return 0.14; }
    case 8: { return 0.33; }
    case 9: { return 0.16; }
    case 10: { return 0.3; }
    case 12, 13: { return 0.2; }
    case 11: { return 0.1; }
    case 14: { return 0.05; }
    default: { return 0.11; }
  }
}

fn strokeOf(a0: f32) -> i32 {
  let a = a0 - floor(a0 / PI) * PI;
  if (a < PI / 8.0 || a >= 7.0 * PI / 8.0) {
    return 0;
  }
  if (a < 3.0 * PI / 8.0) {
    return 3;
  }
  if (a < 5.0 * PI / 8.0) {
    return 2;
  }
  return 1;
}

struct Cells {
  @location(0) cell: vec4f,
  @location(1) wash: vec4f,
  @location(2) near: vec4f,
};

@fragment
fn fs_cells(@builtin(position) pos: vec4f) -> Cells {
  let cell = vec2i(pos.xy);
  let size = vec2i(textureDimensions(info));
  let cols = size.x;
  let c = cell.y * cols + cell.x;
  let t = u.t;
  let inf = textureLoad(info, cell, 0);
  let inf2 = textureLoad(info2, cell, 0);
  let hits = i32(inf.x + 0.5);
  let lit = textureLoad(litTex, cell, 0);
  let aux = textureLoad(auxTex, cell, 0);
  let aux2 = textureLoad(aux2Tex, cell, 0);
  var rgb = lit.rgb;
  var keep = lit.a;
  var stroke = aux2.x;
  // the hole's light through the gas
  if (hits > 0 && aux2.z < 0.0) {
    let hole = (u.x[1].xy / u.cell) - 0.5;
    let dd = hole - vec2f(cell);
    var tau = 0.0;
    for (var s = 1; s <= 20; s++) {
      let fr = (f32(s) / 20.0) * 0.92;
      let q = vec2f(rnd(f32(cell.x) + dd.x * fr), rnd(f32(cell.y) + dd.y * fr));
      if (q.x < 0.0 || q.y < 0.0 || q.x >= f32(size.x) || q.y >= f32(size.y)) {
        continue;
      }
      let qi = vec2i(q);
      if (textureLoad(info2, qi, 0).x > 0.5 && textureLoad(info, qi, 0).x < 0.5) {
        break;
      }
      let a = textureLoad(auxTex, qi, 0);
      tau += a.x * 0.5 + a.w * 5.0 + GAS * 1.2 * max(a.y - 0.72, 0.0);
    }
    tau *= (inf2.z * 0.92) / 20.0 / SHS;
    let tr = exp(-tau);
    let own = 1.0 - 0.9 * aux.x;
    let shadeF = 1.0 - min(SHAFT * 0.75 * (1.0 - tr), 0.9);
    let f = own * shadeF;
    let add = SHAFT * 0.3 * tr * inf2.w * own * sm(0.02, 0.15, max(rgb.x, max(rgb.y, rgb.z)));
    var tw = 0.0;
    if (aux.z > 0.002) {
      tw = 1.5 * aux.z * own * (0.7 + 0.3 * tr) * (0.75 + 0.25 * sin(t * 2.3 + f32(c) * 0.37));
    }
    rgb = rgb * f + add * pal(0.82) + vec3f(tw * 0.95, tw * 0.9, tw);
    keep *= max(f + (add + tw) * 2.0, 0.05);
    if (tw > 0.25) {
      stroke = 0.0;
    }
  }
  // dust, where nothing else shines
  let dust = textureLoad(dustTex, cell, 0);
  if ((dust.r > 0.0 || dust.g > 0.0) && max(rgb.x, max(rgb.y, rgb.z)) <= 0.06) {
    let fell = hits == 0 && inf.z == 0.0 && inf.y == 0.0 && inf2.x > 0.5;
    if (!(hits == 0 && inf.y > 0.05) && !fell) {
      let f = dust.r * 0.4;
      let v = dust.g * 1.3;
      rgb += vec3f(f * 0.62 + v, f * 0.3 + v * 0.95, f + v);
    }
  }
  // colour jitter, re-rolled now and then
  if (hits > 0 && aux2.w < 0.05) {
    let roll = i32(floor(t * 1.7 + hash3(cell.x, cell.y, 9) * 7.0));
    let hj = hash3(cell.x, cell.y, roll) - 0.5;
    let bj = 1.0 + (hash3(cell.y, cell.x, roll + 3) - 0.5) * 0.7 * CHAOS;
    let sh = hj * 0.5 * CHAOS;
    rgb = vec3f(rgb.x * bj * (1.0 + sh), rgb.y * bj * (1.0 - abs(sh) * 0.5), rgb.z * bj * (1.0 - sh * 0.6));
  }
  let y = max(rgb.x, max(rgb.y, rgb.z));
  let soft = min(rgb * 0.353, vec3f(1.0));
  var o: Cells;
  o.cell = vec4f(0.0);
  o.wash = vec4f(soft, 0.0);
  o.near = vec4f(0.0);
  if (y < 0.035 || (y < 0.09 && hash3(cell.x, cell.y, 3) > y / 0.09)) {
    return o;
  }
  var slot = 0;
  if (hits == 0 && inf.y > 0.15) {
    slot = select(9, 10, y > 0.9);
  } else if (aux2.y > 0.5 && y > 0.14) {
    slot = select(12, 13, hash3(cell.x, cell.y, i32(floor(t * 0.8 + hash3(cell.y, cell.x, 2) * 5.0))) > 0.45);
  } else if (stroke > 0.4 && y > 0.16) {
    let roll = i32(floor(t * 0.9 + hash3(cell.x, cell.y, 14) * 5.0));
    let k = strokeOf(inf.w + (hash3(cell.x, cell.y, roll + 20) - 0.5) * 1.1 * CHAOS);
    if (k == 0 && hash3(cell.x, cell.y, 13) > 0.6) {
      slot = 11;
    } else if (k == 2 && hash3(cell.x, cell.y, 15) > 0.55) {
      slot = 14;
    } else {
      slot = k + 1;
    }
  } else if (y < 0.1) {
    slot = 5;
  } else if (y < 0.2) {
    slot = 6;
  } else if (y < 0.42) {
    slot = 7;
  } else {
    slot = 8;
  }
  var mot = 1.0;
  if (hits > 0) {
    mot = max(keep, 0.08);
  }
  let sc = (min(0.5 * BR * BR + y * (0.4 + 0.6 * BR), 1.6) / y) * mot;
  let ink = min(rgb * sc, vec3f(1.0));
  // as the CPU stores it: whole bytes
  let bytes = round(ink * 255.0) / 255.0;
  o.cell = vec4f(bytes, f32(slot) / 255.0);
  let k = inkOf(slot) * (0.36 + 0.25) * BR * BR / 0.225;
  o.near = vec4f(bytes * k + soft * 0.06 * BR, 0.0);
  return o;
}

// the glow: a Gaussian across, then down (sigmas in cells)
fn gauss(tx: texture_2d<f32>, cell: vec2i, dir: vec2i, sigma: f32) -> vec4f {
  let size = vec2i(textureDimensions(tx));
  let reach = i32(ceil(sigma * 3.0));
  var sum = vec4f(0.0);
  var wsum = 0.0;
  for (var k = -reach; k <= reach; k++) {
    let w = exp(-0.5 * f32(k * k) / (sigma * sigma));
    wsum += w;
    let q = cell + dir * k;
    if (q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y) {
      continue;
    }
    sum += textureLoad(tx, q, 0) * w;
  }
  return sum / wsum;
}

struct Blurred {
  @location(0) wash: vec4f,
  @location(1) near: vec4f,
};

@fragment
fn fs_blur_h(@builtin(position) pos: vec4f) -> Blurred {
  let cell = vec2i(pos.xy);
  let across = u.cell.y / u.cell.x;
  var o: Blurred;
  o.wash = gauss(washSrc, cell, vec2i(1, 0), 2.2 * across);
  o.near = gauss(nearSrc, cell, vec2i(1, 0), 0.5 * across);
  return o;
}

@fragment
fn fs_blur_v(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let cell = vec2i(pos.xy);
  let a = (0.13 + 0.1 * CHAOS) * BR;
  return vec4f(gauss(washH, cell, vec2i(0, 1), 2.2).rgb * a + gauss(nearH, cell, vec2i(0, 1), 0.5).rgb, 0.0);
}
