// Settings → corners, the clock's options (extras.rs set_clock,
// src/wallpapers/hoverclock.js): when it shows, the styles, colour, fill,
// size and hours. Saved as you click. Where it is (and whether it's on at
// all) is the corners page's: cornerspage.js puts it in a corner, and its
// preview draws it there.

import { brandColours, clockColours, paintGrid, wallColours } from "./wallpapers/clockcolours.js";
import { clockGrid, weightOf } from "./wallpapers/clockstyles.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

// Every style, in the order they're shown (native clockstyles.rs STYLES, and
// clockstyles.js for a plain browser)
export const STYLES = ["text", "slant", "heywajih", "big", "lcd", "doom", "lean", "isometric", "flip-dot", "split-flap", "constellation", "circuit", "extruded", "hatch", "rain", "binary", "dial", "bars", "words"];
const validStyle = (s) => (STYLES.includes(s) ? s : "slant");

// The tiles' drawings, one moment of each style: in the app, by the corner
// clock's own code (previews.rs clock_styles, WS5-5); in a plain browser (bun
// run dev), by the web's clockstyles.js. id -> { bold, rows of [character, dim] }
export async function drawings(invoke) {
  const native = await invoke("clock_styles", { text: "4:43", at: SAMPLE }).catch(() => []);
  if (native.length) return new Map(native.map((s) => [s.id, { bold: s.bold, rows: s.rows }]));
  return new Map(STYLES.map((id) => [id, { bold: weightOf(id) >= 700, rows: clockGrid(id, "4:43", SAMPLE) }]));
}

// The tabs over the styles. Every style must be in one of them.
export const GROUPS = {
  all: STYLES,
  lettering: ["text", "slant", "big", "doom", "lean", "isometric", "words"],
  digital: ["lcd", "heywajih", "extruded", "hatch", "rain"],
  objects: ["flip-dot", "split-flap", "circuit", "constellation", "dial", "binary", "bars"],
};
const SWATCHES = ["#ffffff", "#33ff99", "#58a6ff", "#8f7bff", "#ff5fa2", "#ff5a4f", "#ffb454"];
export const CLOCK_DEFAULTS = { on: true, always: false, style: "slant", corner: "top-right", colour: "wallpaper", fill: "gradient", size: "medium", hours: "auto" };
const fade = ([a, b]) => `linear-gradient(rgb(${a.join(",")}), rgb(${b.join(",")}))`;
const SAMPLE = new Date(2026, 0, 1, 16, 43, 25).getTime();

/** settings(): main.js's { wallpaper, options }; changed(clock): after each
 * change (the corners preview redraws). Returns { show(saved clock), get(),
 * set(clock), setHue(hue) } */
export function startClock({ invoke, settings, changed = () => {} }) {
  const page = $('.cn-panel[data-for="clock"]');
  const note = $("#clock-note");
  let cfg = { ...CLOCK_DEFAULTS };
  let group = "all";
  let hue = null; // the big jellyfish's, once the preview says it
  let drawn = new Map(); // drawings(), once they're made
  const rowsOf = (id) => drawn.get(id)?.rows ?? [[[" ", false]]];

  // what's showing; the clock wallpaper has no colours to match: the usual ones
  const wall = () => {
    const { wallpaper, options } = settings();
    return { wall: wallpaper, tint: options?.[wallpaper]?.tint ?? "" };
  };
  const matched = () => {
    const w = wall();
    return w.wall === "clock" ? { wall: "jellyfish", tint: "" } : w;
  };

  // ---- made once ----
  for (const id of STYLES) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "clock-style";
    b.dataset.style = id;
    b.innerHTML = `<span class="art"><pre></pre></span><span class="name"></span>`;
    $(".name", b).textContent = id;
    $("#clock-styles").append(b);
  }
  drawings(invoke).then((made) => {
    drawn = made;
    for (const b of $$(".clock-style", page)) {
      // every style fits the same tile
      const cells = rowsOf(b.dataset.style);
      $("pre", b).style.fontSize = `${Math.min(88 / (cells[0].length * 0.6), 54 / (cells.length * 1.05), 30)}px`;
      $("pre", b).style.fontWeight = drawn.get(b.dataset.style)?.bold === false ? 400 : 700;
    }
    paint();
  });
  $("#clock-tabs").innerHTML = Object.keys(GROUPS).map((g) => `<button type="button" data-group="${g}">${g}</button>`).join("");
  $("#clock-swatches").innerHTML = SWATCHES.map((c) => `<button type="button" class="swatch" data-set="colour" data-v="${c}" style="--c: ${c}" aria-label="colour ${c}"></button>`).join("");
  $("#clock-brand").style.background = fade(brandColours());
  const own = $("#clock-own");

  // ---- drawing ----
  function paint() {
    const w = matched();
    const colours = clockColours(cfg.colour, w.wall, w.tint, hue);
    const picked = cfg.colour.startsWith("#");
    const show = cfg.always ? "always" : "hover";
    for (const b of $$("[data-set]", page)) b.setAttribute("aria-pressed", String((b.dataset.set === "show" ? show : cfg[b.dataset.set]) === b.dataset.v));
    for (const b of $$("[data-group]", page)) b.setAttribute("aria-pressed", String(b.dataset.group === group));
    for (const b of $$(".clock-style", page)) {
      b.setAttribute("aria-pressed", String(b.dataset.style === cfg.style));
      b.hidden = !GROUPS[group].includes(b.dataset.style);
      paintGrid($("pre", b), rowsOf(b.dataset.style), colours, cfg.fill === "solid");
    }
    $("#clock-match").style.background = fade(wallColours(w.wall, w.tint, hue));
    if (picked) own.value = cfg.colour;
    $("#clock-picked").style.background = own.value;
    $("#clock-pick").setAttribute("aria-pressed", String(picked));
    // the same row: gradient or solid, or the colours to pick from
    $("#clock-fill").hidden = picked;
    $("#clock-picks").hidden = !picked;
    $("#clock-fill-label").textContent = picked ? "pick" : "fill";
    $("#clock-hidden").hidden = wall().wall !== "clock";
  }

  // ---- choosing ----
  let saved = { ...cfg };
  function change(next) {
    cfg = { ...cfg, ...next };
    paint();
    changed(cfg);
    const sent = cfg;
    invoke("set_clock", { clock: sent })
      .then(() => {
        saved = sent;
        note.textContent = "";
      })
      .catch((e) => {
        cfg = { ...saved };
        paint();
        changed(cfg);
        note.textContent = `not saved: ${e}`;
      });
  }
  page.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    if (b.dataset.group) {
      group = b.dataset.group;
      paint();
    } else if (b.dataset.style) change({ style: b.dataset.style });
    else if (b.dataset.set === "show") change({ always: b.dataset.v === "always" });
    else if (b.dataset.set) change({ [b.dataset.set]: b.dataset.v });
  });
  $("#clock-pick").addEventListener("click", () => change({ colour: own.value }));
  // live while you choose, saved once you have
  own.addEventListener("input", () => {
    cfg = { ...cfg, colour: own.value };
    paint();
    changed(cfg);
  });
  own.addEventListener("change", () => change({ colour: own.value }));

  return {
    get: () => cfg,
    // the corners page moved it or switched it on or off (already saved)
    set(c) {
      cfg = { ...cfg, ...c };
      saved = { ...cfg };
    },
    show(c = {}) {
      cfg = { ...CLOCK_DEFAULTS, ...c, style: validStyle(c.style) }; // an unknown style falls back to slant
      saved = { ...cfg };
      paint();
    },
    setHue(h) {
      if (hue === h) return;
      hue = h;
      paint();
    },
    paint,
  };
}
