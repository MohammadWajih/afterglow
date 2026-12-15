// Settings → screensaver (screensaver.rs: screensaver_state, set_screensaver,
// start_screensaver, open_system_saver_settings). The approved mock is
// docs/ideas/screensaver-settings-mockup.html. Every choice saves the whole
// set at once; the preview is a still of the wallpaper with the clock, the
// list and two sample lanterns laid over it (start now shows the real thing).

import { WALLPAPERS } from "./wallpapers/catalog.js";
import { attempt } from "./powerpage.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** The defaults, as screensaver.rs has them (a browser has no app to ask) */
export const DEFAULTS = {
  on: false, after: 10, lock: true, show: "same", wallpaper: "", turns: [], turn_minutes: 5,
  colours: "desktop", brightness: "full", monitors: "all",
  clock: "centre", clock_style: "heywajih", clock_size: "large", clock_hours: "auto", clock_colour: "wallpaper", clock_date: true,
  waiting: "lanterns", list_at: "centre", list_size: "big", list_count: true, list_ago: true, list_jobs: true, new_messages: "live",
  then: "black", then_after: 30, battery: "same", ends: "any", hold_video: true, hold_fullscreen: true, hold_calls: true,
};

/** What the status line says */
export function statusOf(st) {
  const p = st.prefs;
  if (st.running) return { state: "on", title: "running now", sub: "a key, a click" + (p.ends === "any" ? " or a move" : "") + " ends it" };
  // (a note while it's off: why it switched itself off)
  if (!p.on) return { state: st.note ? "warn" : "", title: "off", sub: st.note || "the screen goes dark the way it always has" };
  const sub = st.held ? `held back now: ${st.held}` : st.note || "";
  return { state: st.held ? "warn" : "on", title: `on · starts after ${p.after} min without input`, sub };
}

/** Who starts it, said under the status */
export function whoStarts(system) {
  return {
    windows: "Started by Windows: it's Windows' screensaver while this is on.",
    timer: "Started by AfterGlow's own timer while AfterGlow runs (Windows couldn't be given it).",
    policy: "Started by AfterGlow's own timer (your company's screensaver can't be changed).",
    mac: "Started by AfterGlow's own timer.",
  }[system] ?? "";
}

/** The wallpaper the preview shows */
export function previewWall(p, desktop) {
  if (p.show === "one" && p.wallpaper) return p.wallpaper;
  if (p.show === "turns" && p.turns.length) return p.turns[0];
  return desktop;
}

export function startScreensaver({ invoke, pics, settings, query }) {
  const page = $("#page-screensaver");
  const note = $("#ss-note");
  let st = { prefs: { ...DEFAULTS }, running: false, system: /Mac/.test(navigator.userAgent) ? "mac" : "windows", apple_minutes: null, note: "", held: "" };
  let changedAt = -Infinity;
  let shownWall = "";

  async function load() {
    try {
      const got = await invoke("screensaver_state");
      if (got && performance.now() - changedAt > 1000) st = got;
    } catch {}
    paint();
  }

  function save(change) {
    changedAt = performance.now();
    const before = st.prefs;
    st = { ...st, prefs: { ...st.prefs, ...change } };
    paint();
    return attempt(invoke("set_screensaver", { prefs: st.prefs }), () => {
      st = { ...st, prefs: before };
      paint();
    }, note).then(() => setTimeout(load, 300));
  }

  function paint() {
    const p = st.prefs;
    const s = statusOf(st);
    $("#ss-status").dataset.state = s.state;
    $("#ss-title").textContent = s.title;
    $("#ss-sub").textContent = s.sub;
    $("#ss-act").setAttribute("aria-checked", String(p.on));
    $("#ss-act .sw-word").textContent = p.on ? "on" : "off";
    $("#ss-who").textContent = p.on ? whoStarts(st.system) : "";
    $("#ss-start").disabled = st.running;
    $("#ss-lock-what").textContent = st.system === "mac" ? "asks for your Mac password, like Apple's screensaver" : "asks for your Windows password, like Windows' own screensaver";
    for (const id of ["#ss-opts1", "#ss-opts2"]) $(id).classList.toggle("ss-off", !p.on);

    for (const seg of $$("[data-ss]", page)) {
      const key = seg.dataset.ss;
      if (seg.matches("input[type=checkbox]")) {
        seg.checked = !!p[key];
        continue;
      }
      let v = String(p[key]);
      if (key === "clock_colour" && v.startsWith("#")) v = "own";
      for (const b of $$("button", seg)) b.setAttribute("aria-pressed", String(b.dataset.v === v));
    }
    if (p.clock_colour.startsWith("#")) $("#ss-own-colour").value = p.clock_colour;
    $("#ss-own-colour").hidden = !p.clock_colour.startsWith("#");
    $("#ss-clock-opts").hidden = p.clock === "off";
    const listed = p.waiting === "list" || p.waiting === "both";
    $("#ss-list-opts").hidden = !listed;
    // "under the clock" only means something with a big clock
    const under = $('[data-ss="list_at"] [data-v="centre"]');
    under.disabled = p.clock !== "centre";

    $("#ss-pick").hidden = p.show === "same";
    $("#ss-turns").hidden = p.show !== "turns";
    $("#ss-pick-hint").innerHTML = p.show === "turns" ? `Tick the ones to take turns. It starts with your favourites (<span class="ss-fav">&lt;3</span>).` : `Pick the wallpaper for the screensaver. <span class="ss-fav">&lt;3</span> = a favourite.`;
    if (!$("#ss-pick").hidden) cards();

    $("#ss-windows").hidden = st.system !== "windows";
    $("#ss-policy").hidden = st.system !== "policy";
    $("#ss-mac").hidden = st.system !== "mac";
    const apple = $("#ss-apple");
    const early = st.apple_minutes && p.on && st.apple_minutes <= p.after;
    apple.hidden = !early;
    if (early) apple.innerHTML = `<b>Apple's screensaver starts after ${st.apple_minutes} min</b>, before ours. Set it to Never (or longer than ${p.after} min) so AfterGlow shows. If Apple's starts anyway, AfterGlow steps aside.`;
    preview();
  }

  // ---- the cards (pick one / take turns) ----
  let cardsFor = "";
  function cards() {
    const p = st.prefs;
    const favs = settings()?.favourites ?? [];
    const turns = p.show === "turns";
    const key = `${p.show}|${p.wallpaper}|${p.turns.join(",")}`;
    const box = $("#ss-cards");
    if (cardsFor === key && box.children.length) return;
    const first = !box.children.length;
    cardsFor = key;
    if (first) {
      box.innerHTML = WALLPAPERS.map((w) => `<button type="button" class="ss-card" data-wall="${w.id}"><span class="ss-card-pic"><img alt="" /></span><span class="ss-card-name"><span class="ss-tick"></span><span>${esc(w.name.toLowerCase())}</span><span class="ss-fav">${favs.includes(w.id) ? "&lt;3" : ""}</span></span></button>`).join("");
      for (const card of $$(".ss-card", box)) {
        card.addEventListener("click", () => pickCard(card.dataset.wall));
        if (!pics) continue;
        const w = 192, h = 120;
        pics.still(card.dataset.wall, query(card.dataset.wall), w, h).then((blob) => ($("img", card).src = URL.createObjectURL(blob))).catch(() => {});
      }
    }
    for (const card of $$(".ss-card", box)) {
      const id = card.dataset.wall;
      const on = turns ? p.turns.includes(id) : id === (p.wallpaper || settings()?.wallpaper);
      card.setAttribute("aria-pressed", String(on));
      $(".ss-tick", card).textContent = turns ? (on ? "[x]" : "[ ]") : "";
    }
  }

  function pickCard(id) {
    const p = st.prefs;
    if (p.show === "turns") save({ turns: p.turns.includes(id) ? p.turns.filter((t) => t !== id) : [...p.turns, id] });
    else save({ wallpaper: id });
  }

  // ---- the preview ----
  function preview() {
    const p = st.prefs;
    const wall = previewWall(p, settings()?.wallpaper ?? "jellyfish");
    const box = $("#ss-preview");
    if (wall !== shownWall && pics) {
      shownWall = wall;
      pics.still(wall, query(wall), 640, 360).then((blob) => ($("#ss-pic").src = URL.createObjectURL(blob))).catch(() => {});
    }
    box.dataset.bright = p.brightness;
    const now = new Date();
    const twelve = p.clock_hours === "12";
    const time = now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: p.clock_hours === "auto" ? undefined : twelve });
    const clock = $("#ss-pv-clock");
    clock.dataset.at = p.clock;
    clock.dataset.size = p.clock_size;
    $("b", clock).textContent = time;
    $("span", clock).textContent = p.clock_date ? now.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }).toLowerCase() : "";
    clock.style.setProperty("--c", p.clock_colour.startsWith("#") ? p.clock_colour : "");
    const listed = p.waiting === "list" || p.waiting === "both";
    const list = $("#ss-pv-list");
    list.hidden = !listed;
    list.dataset.at = p.list_at === "centre" && p.clock !== "centre" ? "top-left" : p.list_at;
    list.dataset.size = p.list_size;
    const line = (c, name, n, ago) => `<div><i style="--c:${c}"></i> ${name}${p.list_count && n ? ` ${n}` : ""}${p.list_ago ? ` <small>${ago}</small>` : ""}</div>`;
    list.innerHTML = line("#25d366", "whatsapp", 2, "4 min") + line("#ea4335", "gmail", 5, "1 h") + (p.list_jobs ? `<div><i style="--c:#ffbe3c"></i> build · needs you</div>` : "");
    for (const l of $$(".ss-pv-lantern", box)) l.hidden = !(p.waiting === "lanterns" || p.waiting === "both");
    const name = (id) => WALLPAPERS.find((w) => w.id === id)?.name.toLowerCase() ?? id;
    $("#ss-pv-cap").textContent = `preview · ${p.show === "turns" && p.turns.length > 1 ? `${p.turns.length} taking turns` : name(wall)}`;
  }

  // ---- what changes them ----
  // (a click anywhere on the status line clicks the switch: main.js)
  $("#ss-act").addEventListener("click", () => save({ on: !st.prefs.on }));
  $("#ss-start").addEventListener("click", () =>
    attempt(invoke("start_screensaver"), () => {}, note).then(() => setTimeout(load, 500)),
  );
  for (const el of $$("[data-ss]", page)) {
    const key = el.dataset.ss;
    if (el.matches("input[type=checkbox]")) {
      el.addEventListener("change", () => save({ [key]: el.checked }));
      continue;
    }
    el.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-v]");
      if (!b || b.disabled) return;
      let v = b.dataset.v;
      if (typeof DEFAULTS[key] === "number") v = Number(v);
      if (key === "clock_colour" && v === "own") v = $("#ss-own-colour").value;
      const change = { [key]: v };
      // take turns starts with the favourites
      if (key === "show" && v === "turns" && !st.prefs.turns.length) change.turns = [...(settings()?.favourites ?? [])].slice(0, 8);
      if (key === "show" && v === "one" && !st.prefs.wallpaper) change.wallpaper = settings()?.wallpaper ?? "";
      if (key === "clock" && v !== "centre" && st.prefs.list_at === "centre") change.list_at = "top-left";
      save(change);
    });
  }
  $("#ss-own-colour").addEventListener("change", (e) => save({ clock_colour: e.target.value }));
  for (const b of $$(".ss-open-system", page)) b.addEventListener("click", () => attempt(invoke("open_system_saver_settings"), () => {}, note));

  // read again while the page shows (the status says when it's held back)
  let timer = 0;
  function watch() {
    clearInterval(timer);
    if (location.hash !== "#screensaver") return;
    load();
    timer = setInterval(() => !document.hidden && load(), 3000);
  }
  addEventListener("hashchange", watch);
  watch();
  return { load };
}
