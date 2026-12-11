// How much ink Chrome gives each character, the way the web wallpapers drew
// them (src/wallpapers/glyph-atlas.js): light on black, at 16 brightness
// levels, read back as min(1, red / grey) per pixel. The native renderer
// draws the same font unhinted with one ink curve (native/src/gpu.rs INK);
// Chrome's ink differs glyph by glyph (it fits strokes to the pixel grid),
// so native/src/ink.rs evens each glyph out against it.
//
//   bun scripts/chrome-ink.js
//
// (Run it from PowerShell or cmd: from Git Bash, Edge prints nothing.)
// Runs headless Edge (Chrome's engine, as the 0.1.24 references were made)
// on the bundled fonts (the same outlines as @fontsource/jetbrains-mono) at
// both weights and a range of sizes and writes Chrome's ink to
// native/target/chrome-ink.txt (1 MB, not kept in git):
//
//   # comment lines
//   w <weight> <px>                         a weight and size (device px)
//   <code> <ink at level 0> ... <level 15>  one line per character, the ink
//                                           summed over its pixels
//
// Characters are written as their code point (decimal), so the table never
// has to escape a backslash or a quote. Then it runs the glyphink fit
// (native/src/bin/glyphink.rs), which writes the small table native uses:
// native/assets/glyph-ink.txt (kept in git).

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";

const root = resolve(import.meta.dir, "..");
const out = join(root, "native/target/chrome-ink.txt");
const table = join(root, "native/assets/glyph-ink.txt");
const edge = ["C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "C:/Program Files/Microsoft/Edge/Application/msedge.exe"].find((p) => {
  try {
    return readFileSync(p, { flag: "r" }).length > 0;
  } catch {
    return false;
  }
});
if (!edge) throw new Error("headless Edge is needed (msedge.exe not found)");

// every printable ASCII character (the wallpapers' glyph sets are all in it;
// the shading blocks are drawn by native itself)
const GLYPHS = Array.from({ length: 94 }, (_, i) => 33 + i);
const WEIGHTS = [400, 700];
// device px: every 0.05 px over the grid sizes (Chrome's grid fitting changes
// a glyph's ink a lot from one size to the next: '|' bold is 5.6 at 7 px, 6.9
// at 7.25 px and 5.8 at 7.5 px), then whole px for bigger text
const SIZES = [];
for (let i = 100; i <= 320; i++) SIZES.push(i / 20);
for (let p = 17; p <= 32; p++) SIZES.push(p);
const LEVELS = 16;

const fonts = { 400: "JetBrainsMono-Regular.ttf", 700: "JetBrainsMono-Bold.ttf" };
const faces = WEIGHTS.map((w) => `@font-face { font-family: "JetBrains Mono"; font-weight: ${w}; src: url(data:font/ttf;base64,${readFileSync(join(root, "native/assets", fonts[w])).toString("base64")}); }`).join("\n");

const html = `<!doctype html><html><head><style>${faces}</style></head><body><pre id="out">waiting</pre><script>
const GLYPHS = ${JSON.stringify(GLYPHS)}, WEIGHTS = ${JSON.stringify(WEIGHTS)}, SIZES = ${JSON.stringify(SIZES)}, LEVELS = ${LEVELS};
const levelGrey = (level) => Math.round(((level + 0.5) / LEVELS) * 255);
async function main() {
  for (const w of WEIGHTS) await document.fonts.load(w + ' 20px "JetBrains Mono"');
  const lines = [];
  for (const w of WEIGHTS) {
    if (!document.fonts.check(w + ' 10px "JetBrains Mono"')) throw new Error("font " + w + " not loaded");
    for (const px of SIZES) {
      // one slot a character, one row a level; room around the ink
      const sw = Math.ceil(px) + 6, sh = Math.ceil(px * 1.5) + 6;
      const c = document.createElement("canvas");
      c.width = sw * GLYPHS.length;
      c.height = sh * LEVELS;
      const g = c.getContext("2d", { alpha: false, willReadFrequently: true });
      g.fillStyle = "#000";
      g.fillRect(0, 0, c.width, c.height);
      g.font = w + " " + px + 'px "JetBrains Mono"';
      g.textBaseline = "top";
      for (let level = 0; level < LEVELS; level++) {
        const v = levelGrey(level);
        g.fillStyle = "rgb(" + v + "," + v + "," + v + ")";
        GLYPHS.forEach((code, i) => g.fillText(String.fromCodePoint(code), i * sw + 3, level * sh + 3));
      }
      const d = g.getImageData(0, 0, c.width, c.height).data;
      lines.push("w " + w + " " + px);
      GLYPHS.forEach((code, i) => {
        const ink = [];
        for (let level = 0; level < LEVELS; level++) {
          const grey = levelGrey(level);
          let s = 0;
          for (let y = level * sh; y < (level + 1) * sh; y++)
            for (let x = i * sw; x < (i + 1) * sw; x++) s += Math.min(1, d[(y * c.width + x) * 4] / grey);
          ink.push(s.toFixed(2));
        }
        lines.push(code + " " + ink.join(" "));
      });
    }
  }
  document.getElementById("out").textContent = lines.join("\\n");
}
main().catch((e) => (document.getElementById("out").textContent = "ERROR " + e));
</script></body></html>`;

const dir = join(tmpdir(), "afterglow-chrome-ink");
mkdirSync(dir, { recursive: true });
const page = join(dir, "ink.html");
writeFileSync(page, html);
const run = spawnSync(edge, ["--headless=new", "--disable-gpu", `--user-data-dir=${join(dir, "profile")}`, "--virtual-time-budget=60000", "--dump-dom", "file:///" + page.replace(/\\/g, "/")], { encoding: "utf8", maxBuffer: 1 << 28 });
const text = (run.stdout ?? "").match(/<pre id="out">([\s\S]*?)<\/pre>/)?.[1] ?? "";
if (!text.startsWith("w ")) throw new Error("Edge gave no table: " + (text.slice(0, 200) || run.stderr?.slice(0, 400)));
const head = [
  "# Chrome's ink per character: made by scripts/chrome-ink.js, do not edit by hand",
  `# ${new Date().toISOString().slice(0, 10)}, ${spawnSync(edge, ["--version"], { encoding: "utf8" }).stdout?.trim() || "Edge"}`,
  "# w <weight> <device px>, then <code point> <ink at levels 0..15> (pixels' min(1, red / grey), summed)",
];
writeFileSync(out, head.join("\n") + "\n" + text.replace(/&amp;/g, "&") + "\n");
console.log(`wrote ${out}: ${WEIGHTS.length} weights x ${SIZES.length} sizes x ${GLYPHS.length} characters`);
const fit = spawnSync("cargo", ["run", "--release", "--manifest-path", join(root, "native/Cargo.toml"), "--bin", "glyphink", "--", out, table], { encoding: "utf8", stdio: ["ignore", "inherit", "inherit"] });
if (fit.status !== 0) throw new Error("the glyphink fit failed");
