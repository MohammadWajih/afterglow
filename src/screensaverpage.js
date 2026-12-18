// Settings → screensaver (screensaver.rs: screensaver_state, set_screensaver,
// start_screensaver, open_system_saver_settings). The approved mock is
// docs/ideas/screensaver-settings-v2-mockup.html, layout A.
//
// Your screens on top, as they would be; under them the four moments of a
// screensaver, in order: you step away, the screensaver, the screens off,
// you're back. Picking a moment shows it on the screens, and only its choices.
// "change" beside the wallpaper or the clock opens the picker: the picture
// stays, with every option of what's picked beside it.
//
// In the app the picture is the real thing: previews.rs saver_* draws the
// wallpaper with the screensaver's own clock, list, lights and brightness for
// a screen of your main monitor's size. In a plain browser (bun run dev) there
// is no app to draw: black, with the clock and the list written by this page.

import { WALLPAPERS, TAGS, HUE_NAMES } from "./wallpapers/catalog.js";
import { clockGrid, weightOf } from "./wallpapers/clockstyles.js";
import { clockColours } from "./wallpapers/clockcolours.js";
import { GROUPS, STYLES, drawings } from "./clockpage.js";
import { attempt } from "./powerpage.js";
import { say } from "./terminal.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/** The defaults, as screensaver.rs has them (a browser has no app to ask) */
export const DEFAULTS = {
  on: false, after: 10, lock: true, lock_after: 0,
  show: "same", wallpaper: "", turns: [], turn_minutes: 5, options: {}, brightness: "full", monitors: "all",
  clock: "on", clock_at: "centre", clock_style: "heywajih", clock_size: "large", clock_fill: "gradient", clock_hours: "auto", clock_colour: "wallpaper", clock_date: true,
  waiting: "both", list_at: "top-left", then: "sleep", then_after: 30, ends: "any", oled: false, over_fullscreen: true,
};

// the cursor is hidden while a screensaver runs: what it does to a wallpaper has no place here
const CURSOR = new Set(["fx", "scramble"]);
const MOMENTS = ["away", "saver", "off", "back"];
const TITLES = { away: "you step away", saver: "screensaver", off: "screens off", back: "you're back" };
// with nothing waiting, these stand in on the picture
const sample = () => [
  { name: "WhatsApp", colour: "#25d366", count: 2, kind: "", at: Date.now() - 4 * 60000 },
  { name: "Gmail", colour: "#ea4335", count: 5, kind: "", at: Date.now() - 60 * 60000 },
  { name: "Claude Code", colour: "#ffb340", count: null, kind: "needs", at: Date.now() - 60000 },
];

const cap = (t) => t[0].toUpperCase() + t.slice(1);
const mins = (n) => (n >= 120 ? `${n / 60} h` : `${n} min`);
const info = (id) => WALLPAPERS.find((w) => w.id === id);
const nameOf = (id) => info(id)?.name.toLowerCase() ?? id;

/** What the status line says */
export function statusOf(st) {
  const p = st.prefs;
  if (st.running) return { state: "on", title: "running now", sub: `a key${p.ends === "any" ? ", a click or a mouse move" : " or a click"} ends it` };
  // (a note while it's off: why it switched itself off)
  if (!p.on) return { state: st.note ? "warn" : "", title: "off", sub: st.note || "nothing starts by itself; your choices below are kept" };
  return { state: st.held || st.system === "policy" ? "warn" : "on", title: `on · starts after ${mins(p.after)}`, sub: st.held ? `held back now: ${st.held}` : st.note || "" };
}

/** The wallpaper it shows first */
export function previewWall(p, desktop) {
  if (p.show === "one" && p.wallpaper) return p.wallpaper;
  if (p.show === "turns" && p.turns.length) return p.turns[0];
  return desktop;
}

/** Wallpaper `id`'s options on the screensaver: changed here, else the desktop's */
export function optionsFor(p, id, desktop = {}) {
  return (p.show !== "same" && p.options?.[id]) || desktop[id] || {};
}

/** Option `key` of wallpaper `id` set to `value`: a new set of options, with
 * nothing left over that no longer applies */
export function withOption(id, options, key, value) {
  const o = { ...options, [key]: value };
  if (!value) delete o[key];
  if (o.hue && !HUE_NAMES[o.tint ?? ""]?.[o.hue - 1]) delete o.hue;
  for (const x of info(id)?.options ?? []) {
    if (x.type !== "color") continue;
    const asked = o[x.when[0]] === x.when[1];
    if (!asked) delete o[x.key];
    else o[x.key] ??= x.value.slice(1);
  }
  return o;
}

/** Make `el`'s children what `html` says, keeping the elements that stay the
 * same kind (the focus, a pressed button, a loaded picture aren't lost) */
function fill(el, html) {
  const t = document.createElement("template");
  t.innerHTML = html;
  children(el, t.content);
}
function children(a, b) {
  const want = [...b.childNodes];
  const have = [...a.childNodes];
  want.forEach((n, i) => (have[i] ? morph(have[i], n) : a.append(n)));
  have.slice(want.length).forEach((n) => n.remove());
}
function morph(a, b) {
  if (a.nodeName !== b.nodeName) return a.replaceWith(b);
  if (a.nodeType !== 1) {
    if (a.data !== b.data) a.data = b.data;
    return;
  }
  for (const { name } of [...a.attributes]) if (!b.hasAttribute(name) && !(a.nodeName === "IMG" && name === "src")) a.removeAttribute(name);
  for (const { name, value } of b.attributes) if (a.getAttribute(name) !== value) a.setAttribute(name, value);
  if (a.nodeName === "INPUT") {
    if (a.type === "checkbox") a.checked = b.hasAttribute("checked");
    else if (a !== document.activeElement) a.value = b.getAttribute("value") ?? "";
    return;
  }
  children(a, b);
}

/** A Mac (or Windows' power plan) turns the screen off by itself after some
 * minutes, on battery and on the charger (`off`, null: never). Which of those
 * come within `within` minutes of your last input, in words: "after 2 min on
 * battery"; "" when none. */
const screenOff = (off, within, mac = true) =>
  [["on battery", off[0]], [mac ? "on power" : "plugged in", off[1]]].filter(([, m]) => m && m <= within).map(([when, m]) => `${m} min ${when}`).join(" and ");

/** The screen goes off before the screensaver starts: [in short, why], or null.
 * `mac`: whose words (Windows: its power plan, which also ends a screensaver) */
export function neverSeen(p, off, mac = true) {
  const when = screenOff(off, p.after, mac);
  if (!when) return null;
  // (with only one of them it's plain: on a PC without a battery, "plugged in" goes without saying)
  const where = when.includes(" and ") ? "like this" : mac || /battery/.test(when) ? when.replace(/^\d+ min /, "") : "";
  const who = mac ? "Your Mac turns" : "Windows turns";
  return [`You won't see it${where ? " " + where : ""}.`, `${who} the screen off after ${when}, and the screensaver starts after ${p.after} min.`];
}

/** The screen goes off, and the Mac may lock, within the minutes without a
 * password: what to say, or "" (a screensaver that keeps the screen on has no
 * such trouble once it runs). A Mac only: Windows asks for nothing then. */
export function locksSooner(p, off) {
  if (!p.lock || !p.lock_after) return "";
  const when = screenOff(off, p.then === "keep" ? p.after : p.after + p.lock_after - 1);
  return when ? `Your Mac turns the screen off after ${when} without input, and may ask for your password from then on.` : "";
}

/** query(options): main.js's, the options as the app takes them */
export function startScreensaver({ invoke, pics, settings, query }) {
  const page = $("#page-screensaver");
  const root = $("#sv");
  const note = $("#ss-note");
  const mac = /Mac/.test(navigator.userAgent);
  let st = { prefs: { ...DEFAULTS }, running: false, system: mac ? "mac" : "windows", apple_minutes: null, display_off: [null, null], note: "", held: "", screens: [] };
  let waiting = []; // what's really waiting now (hover.rs)
  let at = "away";
  let picking = ""; // "" | wall | clock
  let wallTab = "all";
  let clockTab = "all";
  let late = true; // you're back: after the minutes without a password, or within them
  let looking = ""; // taking turns: the one whose options are open
  let playing = 0;
  let changedAt = -Infinity;
  let drawn = new Map(); // the clock styles, drawn by the app
  drawings(invoke).then((made) => {
    drawn = made;
    if (shown()) paint();
  });

  const shown = () => !page.hidden;
  const desktop = () => settings()?.wallpaper ?? "jellyfish";
  const favourites = () => (settings()?.favourites ?? []).filter(info);
  const list = () => (waiting.length ? waiting : sample());
  const inTurn = () => st.prefs.show === "turns" && st.prefs.turns.length > 1;
  const lights = () => ["lanterns", "both"].includes(st.prefs.waiting);
  const names = () => ["list", "both"].includes(st.prefs.waiting);
  const clockOn = () => st.prefs.clock !== "off";
  const wall = () => (picking === "wall" && st.prefs.show === "turns" && st.prefs.turns.includes(looking) ? looking : previewWall(st.prefs, desktop()));
  const optsOf = (id) => optionsFor(st.prefs, id, settings()?.options);
  const os = () => (st.system === "mac" ? "your Mac" : "Windows");
  const lockKeys = () => (st.system === "mac" ? "Control + Command + Q" : "Windows + L");

  // ---- choices with a name of their own here ----
  // data-set on a button: how it reads from the prefs, what it changes, the
  // moment it belongs to
  const CHOICE = {
    off: { now: (p) => (p.then === "keep" ? 0 : p.then_after), change: (v) => (v ? { then: "sleep", then_after: v } : { then: "keep" }), at: "off" },
    password: { now: (p) => (p.lock ? p.lock_after : -1), change: (v) => (v < 0 ? { lock: false } : { lock: true, lock_after: v }), at: "back" },
    after: { at: "away" },
    ends: { at: "back" },
  };
  const now = (key) => (CHOICE[key]?.now ?? ((p) => p[key]))(st.prefs);

  // ---- what each moment says ----
  const asks = () => st.prefs.lock && (st.prefs.lock_after === 0 || late);
  const SUB = {
    away: (p) => `${mins(p.after)} without input`,
    saver: (p) => (inTurn() ? `${p.turns.length} in turn` : nameOf(previewWall(p, desktop()))),
    off: (p) => (p.then === "keep" ? "never" : `${mins(p.then_after)} later`),
    back: (p) => (!p.lock ? "no password" : p.lock_after ? `password after ${p.lock_after} min` : "asks for password"),
  };
  const standIns = () => (waiting.length ? `${waiting.length === 1 ? "One app is" : `${waiting.length} apps are`} waiting for you now.` : "WhatsApp, Gmail and a job stand in for what's waiting.");
  const SAYS = {
    away: (p) => `Nothing happens for ${mins(p.after)}. A video, call or fullscreen game holds it back.`,
    saver: (p) => `${inTurn() ? `${p.turns.length} wallpapers take turns, ${p.turn_minutes} min each. ` : ""}${p.waiting === "none" ? "Nothing shows if an app is waiting for you." : standIns()}${moving() ? ` Drag ${moving().replace(" and ", " or ")} to move.` : ""}`,
    off: (p) => (p.then === "keep" ? "The screens stay on: the screensaver runs until you're back." : `After ${mins(p.then_after)} of screensaver the screens turn off. Any key wakes them.`),
    back: (p) => {
      const how = p.ends === "any" ? "a key or a mouse move" : "a key or a click";
      const when = p.lock && p.lock_after ? (late ? `Back after more than ${p.lock_after} min of screensaver: ` : `Back within ${p.lock_after} min of it starting: `) : "";
      return cap(`${when}${how}, and ${asks() ? `${os()} asks for your password.` : "you're on your desktop."}`);
    },
  };

  // ---- the parts ----
  const seg = (key, options, label) =>
    `<div class="seg" role="group" aria-label="${label}">${options.map(([v, t]) => `<button type="button" data-set="${key}" data-v="${v}" aria-pressed="${String(now(key)) === String(v)}">${t}</button>`).join("")}</div>`;
  const row = (label, body) => `<div class="sv-row"><span class="sv-lab">${label}</span><div>${body}</div></div>`;
  const two = (a, b) => `<div class="sv-two">${a}${b}</div>`;
  // what OLED care moves: whatever would otherwise stay in one place for hours
  const moving = () => (names() && clockOn() ? "the clock and names" : clockOn() ? "the clock" : names() ? "the names" : "");
  const pic = (id) => `<img alt="" data-pic="${esc(id)}" />`;
  const gridText = (rows) => rows.map((r) => r.map(([c, dim]) => (dim ? `<span class="faint">${esc(c)}</span>` : esc(c))).join("")).join("\n");
  const art = (id, w, h) => {
    const d = drawn.get(id);
    if (!d) return "";
    const px = Math.min(w / (d.rows[0].length * 0.6), h / (d.rows.length * 1.05), 26);
    return `<pre style="font-size:${px.toFixed(2)}px;font-weight:${d.bold ? 700 : 400}">${gridText(d.rows)}</pre>`;
  };
  const wallWords = () => (st.prefs.show === "same" ? "the same as my desktop" : inTurn() ? `${st.prefs.turns.length} in turn` : nameOf(wall()));
  const lockSettings = (text) => `<button type="button" class="sv-link" data-open="system">${text}</button>`;
  const powerSettings = (text) => `<button type="button" class="sv-link" data-open="power">${text}</button>`;
  const sooner = (p) => {
    if (st.system !== "mac") return "";
    const say = locksSooner(p, st.display_off);
    return say && `<p class="sv-foot warn">${say} ${lockSettings("open Lock Screen settings")}</p>`;
  };
  const lockNote = (p) =>
    p.lock && !p.lock_after ? ""
    : p.lock ? `<p class="sv-note">For the first ${p.lock_after} min anyone can get in, as if you'd just stepped away. ${lockKeys()} locks at once.</p>`
    : `<p class="sv-note">The screensaver never locks it, so anyone can get in. ${lockKeys()} still does.</p>`;
  const foot = () => {
    const open = lockSettings;
    if (st.system === "policy") return `<p class="sv-foot warn"><b>Your company sets the screensaver on this PC.</b> AfterGlow shows until theirs starts; their lock stays as it is.</p>`;
    const mac = st.system === "mac";
    const dark = neverSeen(st.prefs, st.display_off, mac);
    if (dark) return `<p class="sv-foot warn"><b>${dark[0]}</b> ${dark[1]} Start it sooner, or keep the screen on for longer. ${mac ? open("open Lock Screen settings") : powerSettings("open Windows' power settings")}</p>`;
    if (st.system === "mac") return `<p class="sv-foot">${st.apple_minutes ? `Apple's own screensaver starts after ${st.apple_minutes} min. Set it to Never, or it may start first.` : "Apple's own screensaver is set to Never, so AfterGlow's is the one you see."} ${open("open Lock Screen settings")}</p>`;
    if (st.system === "timer") return `<p class="sv-foot">Windows couldn't be given AfterGlow as its screensaver, so AfterGlow starts it by itself while it's running. ${open("open Windows' settings")}</p>`;
    return `<p class="sv-foot">While this is on, AfterGlow is the screensaver in Windows' own settings too. Turning it off puts back what you had. ${open("open Windows' settings")}</p>`;
  };
  const PANEL = {
    away: (p) =>
      row("start after", seg("after", [[1, "1"], [5, "5"], [10, "10"], [15, "15"], [30, "30"], [60, "60 min"]], "start after")) +
      // (Windows says itself when you're busy in full screen: nothing to choose there)
      (st.system === "mac" ? row("full screen", `<label><input type="checkbox" name="over_fullscreen" ${p.over_fullscreen ? "checked" : ""} /> start over an app in full screen too <span class="dim">not over a game, or while a video plays</span></label>`) : "") +
      foot(),
    saver: (p) =>
      row("wallpaper", `<div class="sv-now">${pic(previewWall(p, desktop()))}<b>${wallWords()}</b><button type="button" data-pick="wall" data-cmd="wallpaper">change</button></div>`) +
      row("clock", `<div class="sv-now">${clockOn() ? `<span class="sv-art">${art(p.clock_style, 46, 22)}</span>` : `<span class="sv-none"></span>`}<b>${clockOn() ? p.clock_style : "none"}</b><button type="button" data-pick="clock" data-cmd="clock">change</button></div>`) +
      two(
        row("what's waiting", `<label><input type="checkbox" name="lights" ${lights() ? "checked" : ""} /> as lights</label><label><input type="checkbox" name="names" ${names() ? "checked" : ""} /> by name</label>`),
        row("OLED care", moving() ? `<label title="They wander a little round where you put them, one slow round every half hour, so no pixel stays lit for hours."><input type="checkbox" name="oled" ${p.oled ? "checked" : ""} /> move ${moving()}</label>` : `<small>nothing here stays still</small>`),
      ) +
      two(
        row("brightness", seg("brightness", [["full", "full"], ["dimmer", "dimmer"], ["dim", "dim"]], "brightness")),
        st.screens.length > 1 ? row("other screens", seg("monitors", [["all", "wallpaper too"], ["main", "black"]], "other screens")) : "",
      ),
    off: (p) =>
      row("screens off after", seg("off", [[10, "10"], [30, "30"], [60, "60 min"], [120, "2 h"], [0, "never"]], "screens off after")) +
      (p.oled && p.then === "keep" ? `<p class="sv-note">On an OLED, screens off is the best care: with "never" the picture stays lit for as long as you're away.</p>` : ""),
    back: (p) =>
      row("ask for password", seg("password", [[0, "every time"], [1, "after 1"], [5, "5"], [15, "15"], [30, "30 min"], [-1, "never"]], "ask for my password")) +
      lockNote(p) +
      row("ends with", seg("ends", [["any", "key, click or mouse move"], ["keys", "key or click only"]], "ends with")) +
      sooner(p),
  };

  // ---- the pickers ----
  const pills = (label, attr, choices, value) => `<div class="sv-opt"><span class="sv-lab">${label}</span><div class="sv-pills" role="group" aria-label="${label}">${choices.map(([v, t]) => `<button type="button" ${attr}="${v}" aria-pressed="${String(value) === String(v)}">${t}</button>`).join("")}</div></div>`;
  const colourBox = (label, attr, value) => `<div class="sv-opt"><span class="sv-lab">${label}</span><input type="color" ${attr} value="${value}" aria-label="${label}" /></div>`;
  // beside the picture: what's picked, and all its options
  function own() {
    const p = st.prefs;
    const top = (name, text) => `<div class="sv-own-top"><b>${name}</b><button type="button" data-pick="" data-cmd="">done</button></div>${text ? `<p class="sv-hint">${text}</p>` : ""}`;
    if (picking === "clock") {
      if (!clockOn()) return top("no clock", "Pick a style below to show one.");
      const mine = p.clock_colour.startsWith("#");
      return (
        top(`${p.clock_style} clock`, wall() === "clock" ? "Hidden while the wallpaper is the clock itself." : "") +
        pills("size", 'data-set="clock_size" data-v', [["small", "small"], ["medium", "medium"], ["large", "large"], ["huge", "huge"]], p.clock_size) +
        pills("colour", 'data-cmd="clock-colour" data-colour', [["wallpaper", "match the wallpaper"], ["brand", "AfterGlow"], ["own", "my own"]], mine ? "own" : p.clock_colour) +
        (mine ? colourBox("my colour", "data-mine", p.clock_colour) : pills("fill", 'data-set="clock_fill" data-v', [["gradient", "gradient"], ["solid", "solid"]], p.clock_fill)) +
        pills("hours", 'data-set="clock_hours" data-v', [["auto", "like my system"], ["12", "12"], ["24", "24"]], p.clock_hours) +
        pills("date", 'data-set="clock_date" data-v', [[true, "under it"], [false, "no date"]], p.clock_date)
      );
    }
    const id = wall();
    if (p.show === "same") return top(nameOf(id), "Follows your desktop, with its palette and options. Pick another below to change them here.");
    const o = optsOf(id);
    const all = (info(id)?.options ?? []).filter((x) => !CURSOR.has(x.key) && (!x.when || o[x.when[0]] === x.when[1]));
    return (
      top(nameOf(id), esc(info(id)?.about ?? "")) +
      all
        .map((x) => {
          if (x.type === "color") return colourBox(x.label, `data-opt-colour="${x.key}"`, `#${o[x.key] ?? x.value.slice(1)}`);
          const hues = x.hues ? HUE_NAMES[o.tint ?? ""] : null;
          const choices = hues ? [["", "random"], ...hues.map((n, i) => [String(i + 1), n])] : x.choices;
          return pills(x.label, `data-opt="${x.key}" data-v`, choices, o[x.key] ?? "");
        })
        .join("")
    );
  }
  const tabs = (which, all, on) => `<div class="seg sv-tabs" role="group" aria-label="show">${all.map((t) => `<button type="button" data-tab="${which}" data-v="${t}" aria-pressed="${t === on}">${t}</button>`).join("")}</div>`;
  function picker() {
    const p = st.prefs;
    if (picking === "clock")
      return `${tabs("clock", Object.keys(GROUPS), clockTab)}<div class="sv-grid">
        <button type="button" class="sv-tile" data-clock="" data-cmd="clock none" aria-pressed="${!clockOn()}"><span class="sv-art word">no clock</span><span class="sv-name">none</span></button>
        ${GROUPS[clockTab].map((x) => `<button type="button" class="sv-tile" data-clock="${x}" data-cmd="clock ${x}" aria-pressed="${clockOn() && p.clock_style === x}"><span class="sv-art">${art(x, 92, 46)}</span><span class="sv-name">${x}</span></button>`).join("")}</div>`;
    const favs = favourites();
    const ids = [...favs, ...WALLPAPERS.map((w) => w.id).filter((id) => !favs.includes(id))].filter((id) => wallTab === "all" || info(id).tag === wallTab);
    const turns = p.show === "turns";
    const lit = (id) => (turns ? p.turns.includes(id) : id === previewWall(p, desktop()));
    const slug = (id) => nameOf(id).replaceAll(" ", "-");
    return `${row("show", seg("show", [["same", "the same as my desktop"], ["one", "pick one"], ["turns", "take turns"]], "which wallpaper"))}
      ${turns ? row("a new one every", seg("turn_minutes", [[2, "2"], [5, "5"], [10, "10"], [30, "30 min"]], "a new one every")) : ""}
      ${tabs("wall", ["all", ...TAGS], wallTab)}
      <div class="sv-grid">${ids.map((id) => `<div class="sv-cell"><button type="button" class="sv-tile${turns && id === wall() && lit(id) ? " open" : ""}" data-wall="${id}" data-cmd="wallpaper ${slug(id)}" aria-pressed="${lit(id)}">${pic(id)}<span class="sv-name">${esc(nameOf(id))}${favs.includes(id) ? " <i>&lt;3</i>" : ""}</span></button>${turns ? `<button type="button" class="sv-tick" data-tick="${id}" data-cmd="${lit(id) ? "skip" : "add"} ${slug(id)}" aria-pressed="${lit(id)}" aria-label="${esc(nameOf(id))} takes a turn">${lit(id) ? "[x]" : "[ ]"}</button>` : ""}</div>`).join("")}</div>`;
  }

  // ---- the page, once ----
  const SPOTS = { "top-left": [0, 0], "top-right": [1, 0], "bottom-left": [0, 1], "bottom-right": [1, 1], centre: [0.5, 0.5] };
  root.innerHTML = `<div class="sv-top">
      <div class="sv-screens" id="sv-screens">
        <div class="sv-mon main" id="sv-mon"><img alt="" id="sv-pic" /><canvas id="sv-live" hidden></canvas><div class="sv-shade"></div>
          <div class="sv-desk"><i class="w1"></i><i class="w2"></i><i class="bar"></i></div>
          ${Object.keys(SPOTS).map((s) => `<span class="sv-spot" data-spot="${s}"></span>`).join("")}
          <button type="button" class="sv-piece clock" id="sv-clock" data-cmd="clock" aria-label="the clock: arrow keys move it" hidden></button>
          <button type="button" class="sv-piece names" id="sv-names" data-cmd="names" aria-label="what's waiting, by name: arrow keys move it" hidden></button>
          <div class="sv-signin"><span class="face"></span><span>you</span><span class="pin">${mac ? "Enter Password" : "PIN"}</span><small>${mac ? "macOS" : "Windows"} draws this, not AfterGlow</small></div>
          <div class="sv-black"></div>
          <div class="sv-which" id="sv-which" hidden><button type="button" data-late="0"></button><button type="button" data-late="1"></button></div>
        </div>
      </div>
      <div class="sv-own" id="sv-own" hidden></div>
    </div>
    <div class="sv-say"><p id="sv-say" role="status"></p><button type="button" class="sv-link" id="sv-play" data-cmd="play">play it through</button></div>
    <div class="sv-time" role="tablist" aria-label="what happens, in order">${MOMENTS.map((m) => `<button type="button" role="tab" data-at="${m}" data-cmd="${TITLES[m].replace(/\W+/g, "-")}"><i class="run"></i><b>${TITLES[m]}</b><span></span></button>`).join("")}</div>
    <div class="sv-panel" id="sv-choices"></div>`;
  const screens = $("#sv-screens");
  const mon = $("#sv-mon");
  const canvas = $("#sv-live");
  const pieces = { clock: $("#sv-clock"), list: $("#sv-names") };

  /** Your monitors, the main one first, in their own shapes */
  function monitors() {
    const all = (st.screens?.length ? st.screens : [[1920, 1080]]).slice(0, 4);
    const key = JSON.stringify(all);
    if (screens.dataset.key === key) return;
    screens.dataset.key = key;
    for (const x of $$(".sv-mon.other", screens)) x.remove();
    const shape = (el, [w, h], share) => {
      el.style.aspectRatio = `${w} / ${h}`;
      el.style.flexBasis = `calc(var(--h) * ${((w / h) * share).toFixed(3)})`;
    };
    shape(mon, all[0], 1);
    for (const s of all.slice(1)) {
      const el = document.createElement("div");
      el.className = "sv-mon other";
      el.innerHTML = `<img alt="" /><div class="sv-shade"></div><div class="sv-desk"><i class="w1"></i></div><div class="sv-black"></div>`;
      shape(el, s, s[0] < s[1] ? 0.75 : 0.55);
      screens.append(el);
    }
  }
  const mainScreen = () => st.screens?.[0] ?? [1920, 1080];

  // ---- painting ----
  function paint() {
    const p = st.prefs;
    monitors();
    const s = statusOf(st);
    $("#ss-status").dataset.state = s.state;
    $("#ss-title").textContent = s.title;
    $("#ss-sub").textContent = s.sub;
    const act = $("#ss-act");
    act.setAttribute("aria-checked", String(p.on));
    $(".sw-word", act).textContent = p.on ? "on" : "off";
    $("#ss-start").disabled = st.running;
    for (const b of $$("button[data-at]", root)) {
      b.setAttribute("aria-selected", String(b.dataset.at === at));
      b.tabIndex = b.dataset.at === at ? 0 : -1;
      $("span", b).textContent = SUB[b.dataset.at](p);
    }
    $("#sv-say").textContent = SAYS[at](p);
    $("#sv-play").textContent = playing ? "stop" : "play it through";
    root.classList.toggle("playing", !!playing);
    root.classList.toggle("picking", !!picking);
    $("#sv-own").hidden = !picking;
    fill($("#sv-own"), picking ? own() : "");
    fill($("#sv-choices"), picking ? picker() : PANEL[at](p));
    paintScreens();
    thumbs();
  }

  function paintScreens() {
    const p = st.prefs;
    const saver = at === "saver" || (at === "off" && p.then === "keep");
    const off = at === "off" && !saver;
    const desk = at === "away" || (at === "back" && !asks());
    const sign = at === "back" && asks();
    const which = $("#sv-which");
    which.hidden = !(at === "back" && p.lock && p.lock_after > 0);
    for (const b of which.children) {
      const after = b.dataset.late === "1";
      b.setAttribute("aria-pressed", String(after === late));
      b.textContent = `back ${after ? "after" : "within"} ${p.lock_after} min`;
    }
    for (const x of $$(".sv-desk", screens)) x.style.opacity = desk ? 1 : 0;
    $(".sv-black", mon).style.opacity = off ? 1 : 0;
    for (const x of $$(".sv-mon.other .sv-black", screens)) x.style.opacity = off || sign || (saver && p.monitors === "main") ? 1 : 0;
    $(".sv-signin", mon).style.opacity = sign ? 1 : 0;
    // (in the app the picture is dimmed already)
    const shade = !pics && saver ? { full: 0, dimmer: 0.3, dim: 0.55 }[p.brightness] : 0;
    for (const x of $$(".sv-shade", screens)) x.style.opacity = shade;
    // (a drag ends in a click: the prompt line says where it went)
    pieces.clock.dataset.cmd = `--clock ${p.clock_at}`;
    pieces.list.dataset.cmd = `--names ${p.list_at}`;
    pieces.clock.hidden = !(saver && clockOn() && wall() !== "clock");
    pieces.list.hidden = !(saver && names());
    if (pics) picture(saver || off);
    else written();
  }

  // ---- in a plain browser: the clock and the list in this page's own hand ----
  function written() {
    const p = st.prefs;
    const M = 2.4;
    const place = (el, spot, top) => {
      el.style.cssText = "";
      if (spot === "centre") Object.assign(el.style, { left: "50%", top, textAlign: el === pieces.clock ? "center" : "left", transform: `translate(-50%, ${top === "72%" ? "0" : "-50%"})` });
      else {
        const [right, bottom] = SPOTS[spot];
        Object.assign(el.style, { [bottom ? "bottom" : "top"]: `${M}cqw`, [right ? "right" : "left"]: `${M}cqw`, textAlign: right ? "right" : "left" });
      }
    };
    if (clockOn()) {
      const t = new Date();
      const twelve = p.clock_hours !== "24";
      const h = t.getHours();
      const rows = clockGrid(p.clock_style, `${twelve ? h % 12 || 12 : h}:${String(t.getMinutes()).padStart(2, "0")}`, t.getTime(), twelve);
      const big = p.clock_at === "centre";
      const px = Math.min((big ? 42 : 19) / (rows[0].length * 0.6), (big ? 18 : 9) / (rows.length * 1.05)) * { small: 0.55, medium: 0.77, large: 1, huge: 1.35 }[p.clock_size];
      const [a, b] = clockColours(p.clock_colour, wall(), optsOf(wall()).tint ?? "", null).map((c) => `rgb(${c.map(Math.round)})`);
      pieces.clock.innerHTML = `<pre style="font-size:${px.toFixed(3)}cqw;font-weight:${weightOf(p.clock_style)};background-image:linear-gradient(${p.clock_fill === "solid" ? b : a},${b})">${gridText(rows)}</pre>${p.clock_date ? `<span class="date">${t.toLocaleDateString("en", { weekday: "short", month: "short", day: "numeric" }).toLowerCase()}</span>` : ""}`;
      place(pieces.clock, p.clock_at, names() && p.list_at.startsWith("top") ? "55%" : "50%");
    }
    pieces.list.innerHTML = list().slice(0, 6).map((a) => `<span><b style="color:${esc(a.colour)}">●</b> ${esc(a.name)} ${a.kind === "needs" ? "<small>needs you</small>" : (a.count ?? "")}</span>`).join("");
    place(pieces.list, p.list_at, clockOn() && p.clock_at === "centre" ? "72%" : "50%");
  }

  // ---- in the app: the real picture ----
  const PLAIN = { ...DEFAULTS, clock: "off", waiting: "lanterns" }; // your desktop: the wallpaper and its lights
  const shotOf = (el, screen, id, options, prefs) => {
    const w = Math.round(Math.max(el.clientWidth, 120) * devicePixelRatio);
    return { id, query: query(options), w, h: Math.round((w * screen[1]) / screen[0]), screen, prefs, list: list() };
  };
  const keyOf = ({ list: apps, ...rest }) => JSON.stringify([rest, apps.map((a) => [a.name, a.count, a.kind])]);
  // a still on a monitor: the newest one asked for wins, one at a time
  let stillsDue = new Map();
  let stillBusy = false;
  async function stills() {
    if (stillBusy) return;
    stillBusy = true;
    while (stillsDue.size) {
      const [img, shot] = stillsDue.entries().next().value;
      stillsDue.delete(img);
      try {
        const url = URL.createObjectURL(new Blob([await invoke("saver_still", { shot })], { type: "image/png" }));
        if (img.src.startsWith("blob:")) URL.revokeObjectURL(img.src);
        img.src = url;
      } catch {
        img.removeAttribute("src"); // black: it can't be drawn here
      }
    }
    stillBusy = false;
  }
  const showStill = (img, shot) => {
    const key = keyOf(shot);
    if (img.saverKey === key) return;
    img.saverKey = key;
    stillsDue.delete(img);
    stillsDue.set(img, shot);
    stills();
  };

  let held = ""; // the piece being dragged: not on the picture meanwhile
  const asDrawn = () => {
    const p = st.prefs;
    return { ...p, clock: held === "clock" ? "off" : p.clock, waiting: held === "list" ? (lights() ? "lanterns" : "none") : p.waiting };
  };
  function picture(saver) {
    const all = st.screens?.length ? st.screens : [[1920, 1080]];
    const imgs = [$("#sv-pic"), ...$$(".sv-mon.other img", screens)];
    const id = saver ? wall() : desktop();
    const options = saver ? optsOf(id) : (settings()?.options?.[id] ?? {});
    imgs.forEach((img, i) => {
      if (!img.parentElement.clientWidth) return; // not showing (the picker keeps only the main one)
      showStill(img, shotOf(img.parentElement, all[i], id, options, saver ? st.prefs : PLAIN));
    });
    const moving = saver && !$(".sv-black", mon).matches('[style*="opacity: 1"]');
    if (!moving) stopLive();
    else goLive(shotOf(mon, mainScreen(), id, options, asDrawn()));
  }
  let live = null; // { wall: what it was started with, shot: what's drawn, ready }
  const wallKey = (s) => JSON.stringify([s.id, s.query, s.w, s.h, s.screen]);
  function goLive(shot) {
    if (live && live.wall === wallKey(shot)) {
      if (keyOf(live.shot) !== keyOf(shot)) {
        live.shot = shot;
        if (live.ready) tell(live);
      }
      return;
    }
    const me = (live = { wall: wallKey(shot), shot, ready: false });
    run(me);
  }
  function tell(me) {
    invoke("saver_is", { prefs: me.shot.prefs, list: me.shot.list }).catch(() => {});
    me.placed = 0; // where things are: asked again with the next frame
  }
  async function run(me) {
    const asked = me.shot;
    try {
      await invoke("saver_live", { shot: asked });
    } catch {
      if (live === me) stopLive(false);
      return;
    }
    if (live !== me) return;
    me.ready = true;
    if (me.shot !== asked) tell(me);
    const { w, h } = asked;
    const ctx = canvas.getContext("2d");
    while (live === me) {
      const t0 = performance.now();
      if (document.hidden) {
        await new Promise((r) => setTimeout(r, 300));
        continue;
      }
      try {
        const bytes = await invoke("saver_frame");
        if (live !== me) return;
        if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
        ctx.putImageData(new ImageData(new Uint8ClampedArray(bytes), w, h), 0, 0);
        canvas.hidden = false;
        if (!me.placed || t0 - me.placed > 500) {
          me.placed = t0;
          const [clock, names] = await invoke("saver_places");
          if (live !== me) return;
          put(pieces.clock, clock);
          put(pieces.list, names);
        }
      } catch {
        // another page's picture took the app's preview: start again if we're still here
        if (live !== me) return;
        live = null;
        if (shown()) setTimeout(() => shown() && !live && paintScreens(), 500);
        return;
      }
      await new Promise((r) => setTimeout(r, Math.max(0, 50 - (performance.now() - t0))));
    }
  }
  // the handle over a piece the app has drawn
  function put(el, box) {
    if (el.classList.contains("held")) return;
    el.style.cssText = box ? `left:${box[0] * 100}%;top:${box[1] * 100}%;width:${box[2] * 100}%;height:${box[3] * 100}%` : "display:none";
  }
  function stopLive(tellApp = true) {
    if (!live && canvas.hidden) return;
    if (live && tellApp) invoke("card_live_stop").catch(() => {});
    live = null;
    canvas.hidden = true;
    for (const el of Object.values(pieces)) el.style.cssText = "display:none";
  }

  // ---- the small pictures ----
  const thumbUrls = new Map(); // id?query -> blob address (a promise)
  let thumbing = false;
  async function thumbs() {
    if (!pics || thumbing) return;
    thumbing = true;
    for (;;) {
      const img = $$("img[data-pic]", root).find((i) => i.thumb !== thumbKey(i) && i.offsetParent);
      if (!img) break;
      const key = thumbKey(img);
      const id = img.dataset.pic;
      if (!thumbUrls.has(key)) thumbUrls.set(key, await pics.still(id, query(optsOf(id)), 288, 162).then((b) => URL.createObjectURL(b), () => ""));
      if (thumbKey(img) !== key) continue; // it shows another one by now
      img.thumb = key;
      if (thumbUrls.get(key)) img.src = thumbUrls.get(key);
      else img.removeAttribute("src");
    }
    thumbing = false;
  }
  const thumbKey = (img) => `${img.dataset.pic}?${query(optsOf(img.dataset.pic))}`;

  // ---- changing ----
  async function load() {
    try {
      const [got, hover] = await Promise.all([invoke("screensaver_state"), invoke("hover_state").catch(() => null)]);
      waiting = hover?.list ?? [];
      if (got && performance.now() - changedAt > 1000) st = { ...got, prefs: { ...DEFAULTS, ...got.prefs } };
    } catch {}
    if (shown()) paint();
  }
  function save(next, quiet) {
    const before = st.prefs;
    st = { ...st, prefs: { ...before, ...next } };
    changedAt = performance.now();
    if (quiet) paintScreens();
    else paint();
    return attempt(
      invoke("set_screensaver", { prefs: st.prefs }),
      () => {
        st = { ...st, prefs: before };
        paint();
      },
      note,
    );
  }
  function change(next, moment = "saver") {
    stopPlay();
    at = moment;
    return save(next);
  }
  function setOpt(key, v) {
    const id = wall();
    change({ options: { ...st.prefs.options, [id]: withOption(id, optsOf(id), key, v) } });
  }
  function pickShow(show) {
    const p = st.prefs;
    const next = { show };
    if (show === "one" && !p.wallpaper) next.wallpaper = desktop();
    if (show === "turns" && !p.turns.length) {
      const favs = favourites();
      next.turns = favs.length > 1 ? favs.slice(0, 8) : [...new Set([desktop(), "satin", "planet"])];
    }
    change(next);
  }
  function stopPlay() {
    clearTimeout(playing);
    playing = 0;
  }
  function play() {
    if (playing) {
      stopPlay();
      return paint();
    }
    picking = "";
    const step = (i) => {
      playing = setTimeout(() => {
        if (i < MOMENTS.length - 1) return step(i + 1);
        stopPlay();
        paint();
      }, 2600);
      at = MOMENTS[i];
      paint();
    };
    step(0);
  }

  root.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    const d = b.dataset;
    if (b.id === "sv-play") return play();
    if (d.open) return attempt(invoke(d.open === "power" ? "open_power_settings" : "open_system_saver_settings"), () => {}, note);
    if (d.late) {
      stopPlay();
      late = d.late === "1";
      return paint();
    }
    if (d.at) {
      stopPlay();
      [at, picking] = [d.at, ""];
      return paint();
    }
    if ("pick" in d) {
      stopPlay();
      [at, picking] = ["saver", d.pick];
      paint();
      $("main").scrollTop = 0;
      return $(picking ? '#sv-own [data-pick=""]' : "#sv-choices button", root)?.focus({ preventScroll: true });
    }
    if (d.set === "show") return pickShow(d.v);
    if (d.set) {
      const v = d.v === "true" ? true : d.v === "false" ? false : typeof now(d.set) === "number" ? Number(d.v) : d.v;
      return change(CHOICE[d.set]?.change?.(v) ?? { [d.set]: v }, CHOICE[d.set]?.at);
    }
    if (d.tab) {
      if (d.tab === "wall") wallTab = d.v;
      else clockTab = d.v;
      return paint();
    }
    if ("clock" in d) return change(d.clock ? { clock: "on", clock_style: d.clock } : { clock: "off" });
    if (d.wall) {
      const p = st.prefs;
      if (p.show !== "turns") return change({ show: "one", wallpaper: d.wall });
      looking = d.wall;
      return change(p.turns.includes(d.wall) ? {} : { turns: [...p.turns, d.wall] });
    }
    if (d.tick) {
      const { turns } = st.prefs;
      const has = turns.includes(d.tick);
      if (!has) looking = d.tick;
      return change({ turns: has ? turns.filter((x) => x !== d.tick) : [...turns, d.tick] });
    }
    if (d.opt) return setOpt(d.opt, d.v);
    if (d.colour) return change({ clock_colour: d.colour === "own" ? "#ffb454" : d.colour });
  });
  root.addEventListener("change", (e) => {
    const { name, checked, dataset: d, value } = e.target;
    if (name === "lights" || name === "names") {
      const [a, b] = name === "lights" ? [checked, names()] : [lights(), checked];
      change({ waiting: a && b ? "both" : a ? "lanterns" : b ? "list" : "none" });
    } else if (name === "oled") change({ oled: checked });
    else if (name === "over_fullscreen") change({ over_fullscreen: checked });
    else if (d.optColour) setOpt(d.optColour, value.slice(1));
    else if ("mine" in d) change({ clock_colour: value });
  });
  // the picture follows while you choose a colour; it's saved once you have
  root.addEventListener("input", (e) => {
    if (!("mine" in e.target.dataset)) return;
    st = { ...st, prefs: { ...st.prefs, clock_colour: e.target.value } };
    changedAt = performance.now();
    paintScreens();
  });
  root.addEventListener("keydown", (e) => {
    const tab = e.target.closest('[role="tab"]');
    if (tab && /Arrow(Left|Right|Up|Down)/.test(e.key)) {
      e.preventDefault();
      stopPlay();
      at = MOMENTS[(MOMENTS.indexOf(at) + (/Right|Down/.test(e.key) ? 1 : 3)) % 4];
      paint();
      $(`button[data-at="${at}"]`, root).focus();
    }
    if (e.key === "Escape" && picking) {
      picking = "";
      paint();
    }
  });
  // (a click anywhere on the status line clicks the switch: main.js)
  $("#ss-act").addEventListener("click", () => save({ on: !st.prefs.on }));
  $("#ss-start").addEventListener("click", () => attempt(invoke("start_screensaver"), () => {}, note).then(() => setTimeout(load, 500)));

  // ---- the clock and the names: drag them, or arrow keys ----
  function moveTo(which, spot) {
    const p = st.prefs;
    const [mine, theirs] = which === "clock" ? ["clock_at", "list_at"] : ["list_at", "clock_at"];
    const next = { [mine]: spot };
    // a corner holds one thing: they swap (the names may sit under a centred clock)
    if (p[theirs] === spot && spot !== "centre") next[theirs] = p[mine];
    say(`screensaver --${which === "clock" ? "clock" : "names"} ${spot}`);
    change(next, at);
  }
  const spotEls = Object.fromEntries($$(".sv-spot", mon).map((x) => [x.dataset.spot, x]));
  for (const [which, el] of Object.entries(pieces)) {
    const key = which === "clock" ? "clock_at" : "list_at";
    let from = null;
    const near = (e) => {
      const r = mon.getBoundingClientRect();
      const [x, y] = [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height];
      const far = ([, [a, b]]) => Math.hypot(((x - (a * 0.7 + 0.15)) * r.width) / r.height, y - (b * 0.7 + 0.15));
      return Object.entries(SPOTS).sort((a, b) => far(a) - far(b))[0][0];
    };
    el.addEventListener("pointerdown", (e) => {
      stopPlay();
      from = [e.clientX, e.clientY];
      el.setPointerCapture(e.pointerId);
    });
    el.addEventListener("pointermove", (e) => {
      if (!from) return;
      const [dx, dy] = [e.clientX - from[0], e.clientY - from[1]];
      if (!el.classList.contains("held")) {
        if (Math.hypot(dx, dy) < 4) return;
        el.classList.add("held");
        screens.classList.add("moving");
        if (pics) {
          // pick it up: a piece of the picture comes along, the app leaves it out meanwhile
          const [a, m] = [el.getBoundingClientRect(), canvas.getBoundingClientRect()];
          const k = canvas.width / m.width;
          const c = document.createElement("canvas");
          [c.width, c.height] = [Math.max(1, Math.round(a.width * k)), Math.max(1, Math.round(a.height * k))];
          c.getContext("2d").drawImage(canvas, (a.left - m.left) * k, (a.top - m.top) * k, c.width, c.height, 0, 0, c.width, c.height);
          el.replaceChildren(c);
          held = which;
          paintScreens();
        }
      }
      el.style.translate = `${dx}px ${dy}px`;
      const n = near(e);
      for (const [s, x] of Object.entries(spotEls)) x.classList.toggle("near", s === n);
    });
    const end = (e) => {
      const moved = el.classList.contains("held");
      el.classList.remove("held");
      screens.classList.remove("moving");
      el.style.translate = "";
      from = null;
      if (!moved) return;
      if (pics) el.replaceChildren();
      held = "";
      if (e.type === "pointerup") moveTo(which, near(e));
      else paintScreens();
    };
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
    el.addEventListener("keydown", (e) => {
      const spot = st.prefs[key];
      const [x, y] = SPOTS[spot];
      const to = { ArrowLeft: [0, y], ArrowRight: [1, y], ArrowUp: [x, 0], ArrowDown: [x, 1], Home: [0.5, 0.5] }[e.key];
      if (!to) return;
      e.preventDefault();
      // out of the middle: the corner on that side
      const out = { ArrowLeft: "bottom-left", ArrowRight: "bottom-right", ArrowUp: "top-right", ArrowDown: "bottom-right" };
      const next = spot === "centre" && e.key !== "Home" ? out[e.key] : Object.keys(SPOTS).find((s) => SPOTS[s][0] === to[0] && SPOTS[s][1] === to[1]);
      if (next && next !== spot) moveTo(which, next);
    });
  }

  // ---- while the page shows ----
  new ResizeObserver(() => shown() && paintScreens()).observe(mon);
  let timer = 0;
  let open = false;
  function watch() {
    const here = location.hash === "#screensaver";
    if (here === open) return;
    open = here;
    clearInterval(timer);
    if (!here) {
      stopPlay();
      [at, picking] = ["away", ""];
      return stopLive();
    }
    load();
    // read again now and then: what holds it back, what's waiting, the monitors
    timer = setInterval(() => !document.hidden && load(), 3000);
  }
  document.addEventListener("page-shown", watch);
  watch();
  return { load };
}
