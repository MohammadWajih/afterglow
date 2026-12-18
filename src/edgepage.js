// Settings → edge (edge.rs set_edge, try_edge): on or off, the four looks as
// live previews (three jobs' and two apps' segments in each), side, strength, what it shows (all or jobs), on a Mac whether it shows
// over apps in full screen, and the tray icon's colour. Saved as you
// click. The previews only draw while this page is open and in front.

import { edgeLights } from "./wallpapers/edgelight.js";
import { attempt } from "./powerpage.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const DEFAULTS = { on: false, look: "thread", side: "bottom", strength: "soft", show: "all", tray: false, fullscreen: false };
// sample apps (WhatsApp's and Slack's own colours, apps.rs)
const SAMPLE = [
  { source: "whatsapp", colour: [37, 211, 102] },
  { source: "slack", colour: [224, 30, 90] },
];

// sample jobs, oldest first: one failed, one at work, one done (their
// colours as jobs.rs sends them)
const SAMPLE_JOBS = [
  { source: "job:drift", colour: [255, 70, 60], kind: "failed" },
  { source: "job:render", colour: [190, 225, 255], kind: "running" },
  { source: "job:build", colour: [51, 255, 153], kind: "done" },
];

/** Returns { show(saved) } */
export function startEdge({ invoke }) {
  const page = $("#page-edge");
  const note = $("#edge-note");
  let cfg = { ...DEFAULTS };
  // how jobs tell you (jobs.rs tells): with "pet" they don't light the edge
  let tell = "edge";
  let changedAt = -Infinity;
  const previews = $$(".edge-look", page).map((b) => ({ look: b.dataset.v, lights: edgeLights($("canvas", b), { scale: 0.6 }) }));
  if (/Mac/.test(navigator.userAgent)) $("#edge-tray-label").textContent = "colour the menu bar icon too";
  // (Windows says itself when you're busy in full screen: nothing to choose there)
  $("#edge-fullscreen-part").hidden = !/Mac/.test(navigator.userAgent);

  function paint() {
    // the status line: on or off, and one button
    $("#edge-status").dataset.state = cfg.on ? "on" : "off";
    $("#edge-title").textContent = cfg.on ? `On · ${cfg.look} at the ${cfg.side}` : "Off";
    $("#edge-sub").textContent = cfg.on ? (cfg.show === "jobs" ? "shows long work while windows hide the desktop" : "shows what's waiting while windows hide the desktop") : "nothing shows at the screen's edge";
    $("#edge-act").setAttribute("aria-checked", String(cfg.on));
    $("#edge-act .sw-word").textContent = cfg.on ? "on" : "off";
    // the line under "shows" says what the picked option does
    const toPet = tell === "pet";
    $("#edge-show-hint").innerHTML = toPet
      ? cfg.show === "jobs"
        ? 'Jobs tell you through the desk pet now (<a href="#jobs">jobs</a>), so with this the edge shows nothing.'
        : 'Every app with something waiting lights the edge. Jobs tell you through the desk pet (<a href="#jobs">jobs</a>).'
      : cfg.show === "jobs"
        ? "Only long work lights the edge: done, failed, needs you or still running. Messages stay on the wallpaper."
        : "Every app with something waiting, and every job, lights the edge.";
    $('[data-set="show"][data-v="jobs"]', page).disabled = toPet && cfg.show !== "jobs";
    $("#edge-tray").checked = cfg.tray;
    $("#edge-fullscreen").checked = cfg.fullscreen;
    for (const b of $$("[data-set]", page)) b.setAttribute("aria-pressed", String(cfg[b.dataset.set] === b.dataset.v));
    $("#edge-choices").classList.toggle("off", !cfg.on);
    // what the edge would show: apps unless it's jobs only, jobs unless they go to the pet
    const items = [...(cfg.show === "jobs" ? [] : SAMPLE), ...(toPet ? [] : SAMPLE_JOBS)];
    for (const p of previews) p.lights.set({ items, shown: true, look: p.look, side: "bottom", strength: cfg.strength }); // the side stays the bottom: the tiles are wide
  }
  const live = () => previews.forEach((p) => p.lights.running(!page.hidden && !document.hidden && document.hasFocus()));

  function change(next) {
    changedAt = performance.now();
    const before = cfg;
    cfg = { ...cfg, ...next };
    paint();
    attempt(invoke("set_edge", { edge: cfg }), () => ((cfg = before), paint()), note);
  }
  $("#edge-act").addEventListener("click", () => change({ on: !cfg.on }));
  $("#edge-tray").addEventListener("change", (e) => change({ tray: e.target.checked }));
  $("#edge-fullscreen").addEventListener("change", (e) => change({ fullscreen: e.target.checked }));
  page.addEventListener("click", (e) => {
    const b = e.target.closest("[data-set]");
    if (!b) return;
    // picking a look means you want it
    change({ [b.dataset.set]: b.dataset.v, ...(b.dataset.set === "look" ? { on: true } : {}) });
  });
  $("#edge-try").addEventListener("click", () => attempt(invoke("try_edge"), () => {}, note));
  // the jobs page's choice may have changed since this page was last open
  function tells() {
    Promise.resolve(invoke("jobs_state"))
      .then((s) => {
        tell = s?.tell ?? "edge";
        paint();
      })
      .catch(() => {});
  }
  document.addEventListener("page-shown", () => !page.hidden && tells());
  for (const type of ["focus", "blur"]) addEventListener(type, live);
  document.addEventListener("visibilitychange", live);
  document.addEventListener("page-shown", live);

  return {
    show(saved) {
      // coming to the front reloads settings: not over a change just made
      if (performance.now() - changedAt < 1000) return;
      cfg = { ...DEFAULTS, ...(saved ?? {}) };
      paint();
      live();
      tells();
    },
  };
}
