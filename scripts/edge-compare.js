// WS6-2: the edge light's four looks, web (src/wallpapers/edgelight.js) next
// to native (native/src/edge.rs), at the same scripted moments.
//
//   bun scripts/edge-compare.js [out-dir]
//
// The web side runs edgelight.js in headless Edge with its clock and frames
// driven by hand (30 fps, the same timeline as edge::sample_still: three apps
// waiting from 0 ms, the second popping at 1000 ms). Both are laid over black
// and over dark grey, and compared with `afterglow-native --compare` (light ratio, mean
// difference over 32x18 boxes). Writes the pictures and index.html to out-dir
// (native/target/edge-compare by default). Needs a release build of native.

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";

const root = resolve(import.meta.dir, "..");
const out = resolve(process.argv[2] ?? join(root, "native/target/edge-compare"));
mkdirSync(out, { recursive: true });
const exe = join(root, "native/target/release/afterglow-native.exe");
const edge = ["C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "C:/Program Files/Microsoft/Edge/Application/msedge.exe"].find((p) => {
  try {
    readFileSync(p, { flag: "r" }).length;
    return true;
  } catch {
    return false;
  }
});

const LOOKS = ["thread", "glyphs", "embers", "tide"];
// [look, side, w, h (physical px), dpr, at (ms)]
const CASES = [];
for (const look of LOOKS) {
  CASES.push([look, "bottom", 1600, 130, 1, 2500]);
  CASES.push([look, "left", 130, 900, 1, 2500]);
  CASES.push([look, "bottom", 1500, 195, 1.5, 1200]);
  CASES.push([look, "top", 1600, 130, 1, 6000]);
  CASES.push([look, "right", 130, 900, 1, 6000]);
}
// laid over black (the light alone) and dark grey (the see-through parts too)
const GREYS = [0, 40];
const name = ([look, side, w, h, dpr, at]) => `${look}-${side}-${w}x${h}-${dpr}x-${at}`;

// ---- web ----
const source = readFileSync(join(root, "src/wallpapers/edgelight.js"), "utf8").replace(/^export /m, "");
const font = readFileSync(join(root, "native/assets/JetBrainsMono-Regular.ttf")).toString("base64");
const page = `<!doctype html><meta charset="utf-8">
<style>@font-face { font-family: "JetBrains Mono"; src: url(data:font/ttf;base64,${font}); } body { margin: 0 }</style>
<pre id="out"></pre>
<script>
let clock = 0, pending = null;
performance.now = () => clock;
window.requestAnimationFrame = (f) => { pending = f; return 1; };
window.setTimeout = (f) => { f(); return 1; };
window.matchMedia = () => ({ matches: false });
${source}
const CASES = ${JSON.stringify(CASES)};
const GREYS = ${JSON.stringify(GREYS)};
const ITEMS = [["a", [37, 211, 102]], ["b", [224, 30, 90]], ["c", [66, 133, 244]]].map(([source, colour]) => ({ source, colour }));
(async () => {
  await document.fonts.load('11px "JetBrains Mono"');
  const lines = [];
  for (const [look, side, w, h, dpr, at] of CASES) {
    window.devicePixelRatio = dpr;
    const c = document.createElement("canvas");
    c.style.cssText = "display:block;width:" + w / dpr + "px;height:" + h / dpr + "px";
    document.body.append(c);
    clock = 0; pending = null;
    const e = edgeLights(c);
    e.set({ items: ITEMS, shown: true, look, side, strength: "soft" });
    let popped = false;
    for (let i = 0; ; i++) {
      const t = (i * 1000) / 30;
      if (t > at + 0.001) break;
      clock = t;
      if (!popped && t >= 1000) { e.pop("b"); popped = true; }
      if (pending) { const f = pending; pending = null; f(t); }
    }
    // laid over grey with the same sums as the native side (edge::over), from
    // the canvas's own pixels: drawImage's blending isn't quite the screen's
    const src = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    for (const grey of GREYS) {
      const g = document.createElement("canvas");
      g.width = c.width; g.height = c.height;
      const x = g.getContext("2d");
      const img = x.createImageData(c.width, c.height);
      for (let p = 0; p < src.length; p += 4) {
        const a = src[p + 3] / 255;
        for (let k = 0; k < 3; k++) img.data[p + k] = Math.min(255, Math.round(src[p + k] * a + grey * (1 - a)));
        img.data[p + 3] = 255;
      }
      x.putImageData(img, 0, 0);
      lines.push(g.toDataURL("image/png"));
    }
    c.remove();
  }
  document.getElementById("out").textContent = lines.join("\\n");
})();
</script>`;
const htmlPath = join(out, "web.html");
writeFileSync(htmlPath, page);
const profile = join(tmpdir(), "afterglow-edge-compare-profile");
const run = spawnSync(edge, ["--headless=new", "--disable-gpu", "--hide-scrollbars", `--user-data-dir=${profile}`, "--virtual-time-budget=10000", "--dump-dom", "file:///" + htmlPath.replace(/\\/g, "/")], { encoding: "utf8", maxBuffer: 1 << 28 });
const urls = [...(run.stdout ?? "").matchAll(/data:image\/png;base64,([A-Za-z0-9+/=]+)/g)].map((m) => m[1]);
if (urls.length !== CASES.length * GREYS.length) {
  console.error(`headless Edge gave ${urls.length} pictures, wanted ${CASES.length * GREYS.length}`, run.stderr?.slice(0, 2000));
  process.exit(1);
}

// ---- native, and the comparison ----
const rows = [];
let failed = 0;
CASES.forEach((c, i) => GREYS.forEach((grey, j) => {
  const n = `${name(c)}-on${grey}`;
  writeFileSync(join(out, `${n}-web.png`), Buffer.from(urls[i * GREYS.length + j], "base64"));
  const [look, side, w, h, dpr, at] = c;
  const made = spawnSync(exe, ["--edge-still", join(out, `${n}-native.png`), look, side, w, h, dpr, at, grey].map(String), { encoding: "utf8" });
  if (made.status !== 0) {
    console.error(n, made.stderr);
    process.exit(1);
  }
  const cmp = spawnSync(exe, ["--compare", join(out, `${n}-native.png`), join(out, `${n}-web.png`)], { encoding: "utf8" }).stdout.trim();
  const same = cmp.endsWith("same");
  if (!same) failed++;
  console.log(`${n.padEnd(42)} ${cmp}`);
  rows.push(`<tr class="${same ? "" : "bad"}"><td>${n}<br><small>${cmp}</small></td><td><img src="${n}-web.png"></td><td><img src="${n}-native.png"></td></tr>`);
}));
writeFileSync(
  join(out, "index.html"),
  `<!doctype html><meta charset="utf-8"><title>Edge: web vs native</title>
<style>body{background:#111;color:#ccc;font:13px ui-monospace,monospace}td{vertical-align:top;padding:6px}img{max-width:46vw;max-height:60vh}.bad td:first-child{color:#f66}</style>
<p>left: web (edgelight.js) · right: native (edge.rs) · over black and rgb(40,40,40)</p><table>${rows.join("")}</table>`,
);
console.log(`\n${rows.length - failed} of ${rows.length} the same; pictures in ${out}`);
process.exit(failed ? 1 : 0);
