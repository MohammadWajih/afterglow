// The edge (edge.rs) for the previews in Settings (edgepage.js): what's
// waiting, as thin segments along one side, in one of the four looks. The
// app's own edge is native (native/src/edge.rs, edgejobs.rs) and this follows
// it, without the cursor's tag and fill. Colours come with the items; nothing
// here picks one.
//
//   const e = edgeLights(canvas)
//   e.set({ items: [{ source, colour, kind }], shown, look, side, strength })
//     (one segment each: jobs first, in the order given, then apps (no
//     kind) after a wider gap. A job's kind is "running", "needs", "failed"
//     or "done"; a glint travels along a running one.)
//   e.pop(source)          something new: its segment swells
//   e.cursor([x, y]|null)  kept for the same calls as before; draws nothing
//   e.running(bool)        stop drawing altogether (previews out of sight)

const POWER = { faint: 0.5, soft: 0.8, clear: 1.2 };
const RAMP = " .:-=+*#%@";
// the segments (edgejobs.rs): margin, gap, the gap between jobs and apps,
// thread's line, how much brighter it is, its dark band (depth, darkness) and
// bloom rows, the glint's half-width, its speed (px a second), a pass's least
// and most seconds, the wait between two
const SEG = { margin: 24, gap: 8, group: 40, thick: 2, gain: 1.25, backing: [4, 0.55], bloom: 6, glint: 34, speed: 300, pass: [1.4, 4], rest: 2 };
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;

export function edgeLights(canvas, { scale = 1 } = {}) {
  const ctx = canvas.getContext("2d");
  let cfg = { items: [], shown: false, look: "thread", side: "bottom", strength: "soft" };
  const pops = new Map(); // source -> how swollen, 0..1
  let W = 0;
  let H = 0;
  let shown = 0;
  let last = 0;
  let timer = 0;
  let on = true;
  const api = { onSeen: () => {}, set, pop, cursor, running };

  const flat = () => cfg.side === "top" || cfg.side === "bottom";
  const span = () => (flat() ? W : H);
  // u along the edge, v inward -> canvas px
  const xy = (u, v) => (cfg.side === "bottom" ? [u, H - v] : cfg.side === "top" ? [u, v] : cfg.side === "left" ? [v, u] : [W - v, u]);
  const rgba = (c, a) => `rgba(${c.map(Math.round)},${Math.max(0, Math.min(1, a))})`;
  const white = (c) => c.map((k) => k + (255 - k) * 0.85);
  const mix = (c, w) => c.map((k, i) => k + (white(c)[i] - k) * w);

  function set(next) {
    cfg = { ...cfg, ...next };
    kick();
  }
  function pop(source) {
    pops.set(source, 1);
    kick();
  }
  function cursor() {}
  function running(yes) {
    on = yes;
    if (on) kick();
  }
  function kick() {
    if (timer || !on) return;
    last = performance.now();
    timer = requestAnimationFrame(frame);
  }

  // What to show, jobs first, and where each goes (as edgejobs.rs grouped())
  function places() {
    const jobs = cfg.items.filter((i) => i.kind);
    const items = [...jobs, ...cfg.items.filter((i) => !i.kind)];
    const n = Math.max(1, items.length);
    const split = jobs.length;
    const [m, g] = [SEG.margin * scale, SEG.gap * scale];
    const extra = split > 0 && split < n ? (SEG.group - SEG.gap) * scale : 0;
    const len = Math.max(1, (span() - extra - 2 * m - (n - 1) * g) / n);
    return items.map((item, i) => ({ item, i, x: m + i * (len + g) + (i >= split && split > 0 ? extra : 0), len }));
  }

  // One segment, drawn in the look
  function segment({ item, i, x, len }, now, level) {
    const box = (u0, u1, v0, v1) => {
      const [x0, y0] = xy(u0, v0);
      const [x1, y1] = xy(u1, v1);
      ctx.fillRect(Math.min(x0, x1), Math.min(y0, y1), Math.abs(x1 - x0), Math.abs(y1 - y0));
    };
    const runs = item.kind === "running";
    const alive = !runs && !still;
    const swell = pops.get(item.source) ?? 0;
    const glow = runs ? 0.42 : still ? 0.85 : 0.82 + 0.1 * Math.sin((now / 1000) * ((Math.PI * 2) / 6) + i * 2) + swell * 0.25;
    const a = Math.min(1, level * glow);
    // the glint: where it is along a running segment (null: between two passes)
    let spark = null;
    if (runs && !still) {
      const pass = Math.min(SEG.pass[1], Math.max(SEG.pass[0], len / (SEG.speed * scale)));
      const t = (now / 1000 + i * 0.37 * (pass + SEG.rest)) % (pass + SEG.rest);
      if (t < pass) spark = -2 * SEG.glint * scale + ((len + 4 * SEG.glint * scale) * t) / pass;
    }
    // how lit it is u px along, and how white
    const tone = (u) => {
      const near = spark === null ? 0 : Math.exp(-((u - spark) ** 2) / (SEG.glint * scale) ** 2);
      return [a + Math.max(0, Math.min(1, level) - a) * near, near];
    };
    if (cfg.look === "glyphs") {
      const pitch = (flat() ? 7 : 12) * scale;
      ctx.font = `${11 * scale}px "JetBrains Mono", ui-monospace, Consolas, monospace`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      const tick = alive ? Math.floor(now / 1200) : 0;
      for (let k = Math.ceil(x / pitch - 0.5); (k + 0.5) * pitch <= x + len; k++) {
        const u = (k + 0.5) * pitch;
        const [lit, w] = tone(u - x);
        const noise = Math.sin(k * 127.1 + tick * 0.9) * 0.5 + 0.5;
        const ch = RAMP[Math.max(1, Math.min(9, Math.floor(lit * (0.85 + 0.3 * noise) * 9)))];
        ctx.fillStyle = rgba(mix(item.colour, w), 0.3 + lit);
        ctx.fillText(ch, ...xy(u, (flat() ? 6 : 5) * scale));
      }
    } else if (cfg.look === "embers") {
      const pitch = 12 * scale;
      for (let k = Math.ceil((x + 2) / pitch - 0.5); (k + 0.5) * pitch <= x + len - 2; k++) {
        const u = (k + 0.5) * pitch;
        const [lit, w] = tone(u - x);
        const flicker = alive ? 0.8 + 0.2 * Math.sin((now / 1000) * (0.6 + 0.5 * ((k * 0.618) % 1)) + k * 2.4) : 1;
        const [cx, cy] = xy(u, 4 * scale);
        for (const [r, col, k2] of [[4.5 * scale, mix(item.colour, w), 0.3], [1.5 * scale, mix(item.colour, Math.max(w, 0.45)), 1]]) {
          ctx.fillStyle = rgba(col, lit * flicker * k2);
          ctx.beginPath();
          ctx.arc(cx, cy, r, 0, Math.PI * 2);
          ctx.fill();
        }
      }
    } else if (cfg.look === "tide") {
      const end = (t) => ((t = Math.max(0, Math.min(1, t))), t * t * (3 - 2 * t));
      for (let u = 0; u < len; u += 2) {
        const [lit, w] = tone(u + 1);
        const soft = end((u + 1) / (12 * scale)) * end((len - u - 1) / (12 * scale));
        const lap = alive ? 1 + 0.12 * Math.sin((now / 1000) * 0.9 + ((x + u) / scale) * 0.045) : 1;
        const h = (5 + 9 * lit) * scale * lap * (0.5 + 0.5 * soft);
        // brightest at the edge, in four steps up
        for (let s = 0; s < 4; s++) {
          ctx.fillStyle = rgba(mix(item.colour, w), lit * soft * (1 - (s + 0.5) / 4) ** 2);
          box(x + u, x + Math.min(len, u + 2), (h * s) / 4, (h * (s + 1)) / 4);
        }
      }
    } else {
      // thread: a dark band, the line on it at full colour, a tight bloom above
      const line = Math.min(1, a * SEG.gain);
      const px = Math.max(1, scale);
      ctx.fillStyle = rgba([0, 0, 0], shown * SEG.backing[1]);
      box(x - px, x + len + px, 0, SEG.backing[0] * scale);
      ctx.fillStyle = rgba(item.colour, line);
      box(x, x + len, 0, SEG.thick * scale);
      for (let r = 0; r < SEG.bloom; r++) {
        ctx.fillStyle = rgba(item.colour, line * 0.5 * Math.exp(-r / 1.6));
        box(x, x + len, (SEG.thick + r) * scale, (SEG.thick + r + 1) * scale);
      }
      if (spark !== null)
        for (let u = Math.max(0, spark - 2 * SEG.glint * scale); u < Math.min(len, spark + 2 * SEG.glint * scale); u += 2) {
          const [, near] = tone(u + 1);
          const k = Math.min(1, level) * near;
          ctx.fillStyle = rgba(white(item.colour), k);
          box(x + u, x + Math.min(len, u + 2), 0, SEG.thick * scale);
          for (let r = 0; r < 3; r++) {
            ctx.fillStyle = rgba(white(item.colour), k * 0.45 * Math.exp(-r / 1.2));
            box(x + u, x + Math.min(len, u + 2), (SEG.thick + r) * scale, (SEG.thick + r + 1) * scale);
          }
        }
    }
  }

  function frame(now) {
    timer = 0;
    const dt = Math.min(0.25, (now - last) / 1000);
    last = now;
    const dpr = devicePixelRatio || 1;
    W = canvas.clientWidth;
    H = canvas.clientHeight;
    const [pw, ph] = [Math.round(W * dpr), Math.round(H * dpr)];
    if (canvas.width !== pw || canvas.height !== ph) [canvas.width, canvas.height] = [pw, ph];
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    shown += ((cfg.shown ? 1 : 0) - shown) * Math.min(1, dt * 4);
    let busy = Math.abs(shown - (cfg.shown ? 1 : 0)) > 0.03; // moving enough to want the faster rate
    for (const [source, p] of pops) {
      const next = p * Math.exp(-dt / 1.6);
      if (next < 0.01) pops.delete(source);
      else pops.set(source, next);
      busy ||= next > 0.05;
    }
    ctx.clearRect(0, 0, W, H);
    const level = shown * (POWER[cfg.strength] ?? 0.8);
    for (const p of places()) segment(p, now, level);

    // nothing to see: stop until something changes
    if (!on || (!cfg.shown && shown < 0.01) || !cfg.items.length) return;
    if (still && !busy) return;
    // (a glint travels: a little smoother than breathing needs)
    const glints = !still && cfg.items.some((j) => j.kind === "running");
    timer = setTimeout(() => (timer = requestAnimationFrame(frame)), busy ? 1000 / 30 - 8 : glints ? 1000 / 15 - 8 : 1000 / 12 - 8);
  }
  return api;
}
