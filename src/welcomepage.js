// Settings → welcome: the first-run setup (apps.rs finish_setup). The first
// time AfterGlow starts after installing, Settings opens here (tray.rs
// show_settings_on, lib.rs). Five steps, each one optional:
//   welcome     what AfterGlow is
//   wallpaper   nine to start with (3 by 3), live; a click shows it at once
//   your apps   switch on the notification listener (or the Dock on a Mac)
//               and send a test message to check it works (the simulator,
//               signals.rs send_signal); a real message heard ticks it too
//   corners     the clock, what's waiting and quiet, and "only with Ctrl"
//   done        where the tray icon is, and start at login
// "skip setup" jumps to the last step. Finishing marks the setup done and
// opens the wallpaper page. The sidebar is hidden while it's open.

import { WALLPAPERS } from "./wallpapers/catalog.js";
import sidebarSvg from "../assets/icon/mark.svg?raw";

// The sidebar has the same AG inline, and url(#ag-fade) finds the first
// element with that id: the sidebar's, hidden on this page, so its fade drew
// nothing and only the blurred glow showed. This copy gets its own ids.
const markSvg = sidebarSvg.replace(/ag-(fade|glow)/g, "wl-ag-$1");

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const STEPS = ["welcome", "wallpaper", "your apps", "corners", "done"];
// The picks (owner, 2026-12-12): exactly these nine, three by three, and no
// grid of all of them here. Never radar or the black hole in picks.
const STARTERS = ["jellyfish", "shimmer", "planet", "drape", "worldmap", "clock", "circuit", "pond", "ink"];
const LISTENER_NAMES = { notifications: "Windows notifications", dock: "Dock badges" };
const KEY = /Mac/.test(navigator.userAgent) ? "Control" : "Ctrl";
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** choose(id): main.js's, shows a wallpaper; settings(): main.js's settings;
 * done(): after finishing (reloads the pages). Returns { show() } */
export function startWelcome({ invoke, pics = null, query = () => "", choose, settings, done }) {
  const page = $("#page-welcome");
  const body = $("#wl-body");
  const S = { step: 0, listener: null, listenedAt: 0, heard: "", tested: false, testNote: "", corners: { clock: true, list: true, quiet: true }, ctrl: false, login: true };
  let poll = 0;

  function paint() {
    $("#wl-steps").innerHTML = STEPS.map((s, i) => `<span class="${i < S.step ? "done" : i === S.step ? "now" : "todo"}">${s}</span>`).join("");
    $("#wl-back").hidden = S.step === 0;
    $("#wl-skip").hidden = S.step === STEPS.length - 1;
    $("#wl-next").textContent = S.step === 0 ? "start" : S.step === STEPS.length - 1 ? "done" : S.step === 2 && !S.listener?.on ? "not now" : "next";
    $("#cmd").textContent = `setup ${STEPS[S.step].replace(" ", "-")}`;
    clearInterval(poll);
    S.appsHtml = ""; // another step's page is in the body now
    pics?.stop(); // a live tile goes with the step
    if (S.step === 0) body.innerHTML = welcome();
    if (S.step === 1) wallpaper();
    if (S.step === 2) apps();
    if (S.step === 3) body.innerHTML = corners();
    if (S.step === 4) body.innerHTML = finish();
  }

  const welcome = () => `<div class="wl-mark">${markSvg}</div>
    <h2>Welcome to AfterGlow</h2>
    <p class="wl-lede">A live wallpaper that lights up when something's waiting for you. A minute to set up; you can change everything later in Settings.</p>
    <ul class="wl-list"><li>pick a wallpaper</li><li>let your apps light it up</li><li>put the clock and quiet in your corners</li></ul>`;

  // ---- wallpaper: a still per tile, the one under the cursor live (WS5-5,
  // DEC-3), drawn by the app (livepics.js); one it can't draw stays black.
  // Only while this step shows.
  function wallpaper() {
    const showing = settings().wallpaper;
    body.innerHTML = `<h2>Pick a wallpaper</h2>
      <p class="wl-lede">It shows on every monitor as soon as you pick it. There are ${WALLPAPERS.length} in Settings; here are a few to start.</p>
      <div class="wl-tiles">${STARTERS.map((id) => {
        const w = WALLPAPERS.find((x) => x.id === id);
        return `<button type="button" class="wl-tile" data-wall="${id}" aria-pressed="${id === showing}"><span class="wl-pic"><img alt="" /><canvas></canvas></span><span class="wl-name"><span>${esc(w?.name.toLowerCase() ?? id)}</span><span class="wl-on">${id === showing ? "● showing" : ""}</span></span></button>`;
      }).join("")}</div>`;
    for (const tile of $$(".wl-tile", body)) {
      const pic = $(".wl-pic", tile);
      const w = Math.max(16, Math.min(960, Math.round(pic.getBoundingClientRect().width * devicePixelRatio)));
      const h = Math.round((w * 10) / 16);
      if (!pics) continue;
      pics
        .still(tile.dataset.wall, query(), w, h)
        .then((blob) => {
          const img = $("img", pic);
          if (img) img.src = URL.createObjectURL(blob);
        })
        .catch((e) => console.warn(`afterglow: no still for ${tile.dataset.wall}: ${e}`));
      const canvas = $("canvas", pic);
      canvas.width = w;
      canvas.height = h;
      tile.addEventListener("pointerenter", () => pics.live(canvas, tile.dataset.wall, query(), () => tile.classList.add("live")));
      tile.addEventListener("pointerleave", () => {
        tile.classList.remove("live");
        pics.stop();
      });
    }
  }

  // ---- your apps: the notification listener, and a test message to check ----
  async function loadListener() {
    const list = await invoke("connectors_state").catch(() => []);
    S.listener = list.find((c) => c.id === "notifications" || c.id === "dock") ?? null;
  }
  async function apps() {
    await loadListener();
    paintApps();
    // a message heard after switching on = it works
    poll = setInterval(async () => {
      await loadListener();
      if (S.listener?.on && !S.heard) {
        const st = await invoke("apps_state").catch(() => null);
        const heard = st?.apps?.filter((a) => a.seen >= S.listenedAt).sort((a, b) => b.seen - a.seen)[0];
        if (heard) S.heard = heard.name;
      }
      if (S.step === 2) paintApps();
    }, 2000);
  }
  function paintApps() {
    const l = S.listener;
    $("#wl-next").textContent = l?.on ? "next" : "not now";
    if (!l) {
      S.appsHtml = "";
      body.innerHTML = `<h2>Let your apps light it up</h2><p class="wl-lede">This computer can't share its notifications with AfterGlow. Gmail, Outlook, Steam and Spotify can still light it up: connect them later on the apps page.</p>`;
      return;
    }
    const name = LISTENER_NAMES[l.id] ?? l.name;
    const working = l.on && l.status?.state === "ok";
    const problem = l.on && !working && l.status?.state && l.status.state !== "off" ? l.status.text : "";
    // (every 2 s from the poll: only put in when it changed, so a button
    // keeps the keyboard's focus and a click isn't lost half way)
    const html = `<h2>Let your apps light it up</h2>
      <p class="wl-lede">AfterGlow sees which app has a message and how many, never what it says.</p>
      <div class="status-line" id="wl-listen" data-state="${working ? "on" : problem ? "warn" : "off"}">
        <span class="sl-dot"></span>
        <div class="sl-what"><b>${l.on ? (working ? `Listening to ${esc(name)}` : "Starting…") : "Not listening"}</b><span>${l.on ? esc(problem || (working ? "it lights up when an app gets a message" : "")) : `click to turn it on${l.id === "dock" ? "; macOS asks for Accessibility once" : "; Windows asks you once"}`}</span></div>
        <button type="button" class="sl-switch" role="switch" aria-checked="${l.on}"><span class="sw-word">${l.on ? "on" : "off"}</span></button>
      </div>
      ${working ? check() : ""}
      ${S.heard ? `<p class="dim">Apps appear in Settings → apps the first time they notify you; untick any you don't want lighting up.</p>` : ""}`;
    if (html !== S.appsHtml) body.innerHTML = S.appsHtml = html;
  }

  // The check: the built-in test message (a pulse on the wallpaper, nothing
  // left waiting); a real message heard while this step shows ticks it too.
  const check = () => {
    const done = S.heard || S.tested;
    const said = S.heard ? `a message from <b>${esc(S.heard)}</b> was heard: it works` : S.tested ? "test message sent: your wallpaper lights up for a moment (when it's hidden or paused, as soon as it shows)" : "check it works: send a test message and watch your wallpaper";
    return `<p class="wl-check"><span class="${done ? "ok" : ""}">${done ? "[x]" : "[>]"}</span> ${said}</p>
      <p class="wl-test"><button type="button" id="wl-test">${S.tested ? "send another" : "send a test message"}</button> <span class="dim" role="status">${esc(S.testNote || (done ? "" : "or wait for a real one: it counts too"))}</span></p>`;
  };
  async function test() {
    try {
      await invoke("send_signal", { signal: { source: "simulator", kind: "new", linger: false } });
      S.tested = true;
      S.testNote = "";
    } catch (e) {
      S.testNote = String(e);
    }
    if (S.step === 2) paintApps();
  }

  // ---- corners ----
  const corners = () => {
    const c = S.corners;
    const row = (k, on, label, note) => `<label class="wl-opt" data-c="${k}"><span class="wl-x ${on ? "on" : ""}">${on ? "[x]" : "[ ]"}</span><span>${label} <small>${note}</small></span></label>`;
    return `<h2>Your corners</h2>
      <p class="wl-lede">Each corner of your desktop can hold one thing. Rest the cursor there to see it or set it off. Here's a start; move things later on the corners page.</p>
      <div class="wl-corners">
        <div class="wl-mini"><span class="tl ${c.list ? "" : "off"}">waiting 2\n• WhatsApp  2\n• Slack     1</span><span class="tr ${c.clock ? "" : "off"}">10:02</span><span class="bl ${c.quiet ? "" : "off"}">[ quiet ]</span></div>
        <div class="wl-opts">
          ${row("clock", c.clock, "the clock", "top right")}
          ${row("list", c.list, "what's waiting", "top left · a list of apps with messages")}
          ${row("quiet", c.quiet, "quiet", "bottom left · just the wallpaper for an hour")}
          <div class="wl-gap"></div>
          ${row("ctrl", S.ctrl, `only while holding ${KEY}`, "so passing by never sets anything off")}
        </div>
      </div>`;
  };
  // put the picked things in their corners (and take out the ones unticked)
  async function saveCorners() {
    const s = await invoke("get_settings").catch(() => ({}));
    const want = [
      ["top-right", "clock", S.corners.clock],
      ["top-left", "list", S.corners.list],
      ["bottom-left", "quiet", S.corners.quiet],
    ];
    for (const [corner, thing, on] of want) await invoke("set_corner", { corner, thing: on ? thing : "" }).catch(() => {});
    await invoke("set_hover", { hover: { ...(s.hover ?? {}), hold_ctrl: S.ctrl } }).catch(() => {});
  }

  // ---- done ----
  const finish = () => `<h2>You're set</h2>
    <p class="wl-lede">AfterGlow lives in the ${/Mac/.test(navigator.userAgent) ? "menu bar" : "tray, by the clock on your taskbar"}. Click its AG for your wallpapers, pause, keep awake and Settings.</p>
    <div class="wl-opts"><label class="wl-opt" data-c="login"><span class="wl-x ${S.login ? "on" : ""}">${S.login ? "[x]" : "[ ]"}</span><span>start AfterGlow when I log in</span></label></div>
    <p class="dim wl-after">Settings opens on the wallpaper page next. Close it any time: AfterGlow keeps running.</p>`;

  async function next() {
    if (S.step === 3) await saveCorners();
    if (S.step < STEPS.length - 1) {
      S.step++;
      return paint();
    }
    await invoke("set_autostart", { on: S.login }).catch(() => {});
    await invoke("finish_setup").catch(() => {});
    done();
  }

  page.addEventListener("click", async (e) => {
    if (e.target.closest("#wl-next")) return next();
    if (e.target.closest("#wl-back")) {
      S.step = Math.max(0, S.step - 1);
      return paint();
    }
    if (e.target.closest("#wl-skip")) {
      S.step = STEPS.length - 1;
      return paint();
    }
    const tile = e.target.closest(".wl-tile");
    if (tile) {
      await choose(tile.dataset.wall);
      for (const t of $$(".wl-tile", page)) {
        t.setAttribute("aria-pressed", String(t === tile));
        $(".wl-on", t).textContent = t === tile ? "● showing" : "";
      }
      return;
    }
    if (e.target.closest("#wl-test")) return test();
    // the switch (a click anywhere on its box reaches it through main.js)
    if (e.target.closest("#wl-listen .sl-switch") && S.listener) {
      const on = !S.listener.on;
      if (on) S.listenedAt = Date.now();
      S.heard = "";
      S.tested = false;
      await invoke("set_connector", { id: S.listener.id, on }).catch(() => {});
      await loadListener();
      return paintApps();
    }
    const opt = e.target.closest("[data-c]");
    if (opt) {
      const k = opt.dataset.c;
      if (k === "ctrl") S.ctrl = !S.ctrl;
      else if (k === "login") S.login = !S.login;
      else S.corners[k] = !S.corners[k];
      body.innerHTML = S.step === 3 ? corners() : finish();
    }
  });

  return {
    show() {
      S.step = 0;
      S.heard = "";
      S.tested = false;
      S.testNote = "";
      paint();
    },
    leave() {
      clearInterval(poll);
      pics?.stop();
      body.innerHTML = ""; // the live previews go with it
    },
  };
}
