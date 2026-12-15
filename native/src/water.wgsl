// Shimmer's and pond's water, and their screen pass.

@fragment
fn fs_screen(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let css = pos.xy / u.dpr;
  let c = clamp(vec2i(floor(css / u.cell)), vec2i(0), vec2i(textureDimensions(L0)) - 1);
  return vec4f(screenCol(css, c, textureLoad(L0, c, 0).x), 1.0);
}

// ---- the water both shimmer and pond look at (the arrays LAM KK DX DY ST PX PY come from glow.rs) ----
// how strong a point's cross of light is, beside its round glow (glow.wgsl bloomAt)
const FLARE = 0.55;
const NW = 12;
const NSWELL = 5;
const FOV = 0.808;
const CAMH = 6.0;

struct Water {
  dir: vec3f, // this cell's ray
  tH: f32, // how far along it the water is
  w: vec2f, // where on the water
  g: vec2f, // the water's slope there
  vr: f32, // roughness: waves finer than a cell
  fw: f32, // how much water one cell covers, the long way
  px: vec2f, // the cell's middle, CSS px
};
// rip: how much the ripples are ruffled (1 = calm)
fn water(c: vec2i, rip: f32) -> Water {
  var o: Water;
  o.px = (vec2f(c) + 0.5) * u.cell;
  var p = (o.px - 0.5 * u.res) / u.res.y;
  p.y = -p.y;
  o.dir = normalize(vec3f(p.x * FOV, -0.7071 + p.y * FOV * 0.7071, 0.7071 + p.y * FOV * 0.7071));
  o.tH = CAMH / -o.dir.y;
  o.w = o.dir.xz * o.tH;
  o.fw = o.tH * u.cell.y / u.res.y * FOV / -o.dir.y;
  let w = o.w;
  let T = u.t;
  let ww = w + 0.7 * vec2f(sin(w.y * 0.31 + T * 0.07), sin(w.x * 0.27 - T * 0.05)) + 0.3 * vec2f(sin(w.y * 0.83 + w.x * 0.4 + 1.3), sin(w.x * 0.71 - w.y * 0.3 + T * 0.04));
  let wr = ww + 0.14 * vec2f(sin(ww.y * 2.3 + ww.x * 0.9 + T * 0.3), sin(ww.x * 2.1 - ww.y * 1.1 - T * 0.25));
  var g = vec2f(0.0);
  var vr = 0.0;
  for (var k = 0; k < NW; k++) {
    let fk = f32(k);
    var st = ST[k];
    var wi = ww;
    if (k >= NSWELL) {
      // ripples come in drifting patches and their lines wander: never a regular weave
      st *= rip * 0.85 * (0.55 + 0.45 * sin((ww.x * PX[k] + ww.y * PY[k]) * 0.45 + fk * 2.1 + T * 0.05));
      wi = wr;
    }
    let keep = 1.0 - smoothstep(0.25, 0.6, o.fw / LAM[k]); // waves finer than a cell become roughness
    let v = st * cos((DX[k] * wi.x + DY[k] * wi.y) * KK[k] - u.x[k / 4][k % 4] + fk * 1.7) * keep;
    g += vec2f(DX[k], DY[k]) * v;
    vr += st * st * 0.5 * (1.0 - keep * keep);
  }
  o.g = g;
  o.vr = vr;
  return o;
}
