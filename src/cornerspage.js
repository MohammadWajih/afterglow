// Settings → corners (hover.rs set_corner, set_hover, set_quiet_now): each
// corner of the desktop holds one thing: the clock, the now-playing card,
// DeskPet, the waiting list, or an action that runs after a rest. The page is built round
// one big picture, the showing wallpaper with the four corners on it; click
// a corner (or use the arrow keys) and what it holds is listed under it, with
// that thing's options beside the list (the clock's are clockpage.js's, now
// playing's nowplayingpage.js's, the pet's petpage.js's).
//
// The picture draws the real things on a 1920 x 1080 screen (a real
// monitor, so they keep their desktop proportions) scaled to fit: in the app
// the wallpaper with the walls' own native corners drawn off screen
// (previews.rs corners_*); for the clock wallpaper, or where the app can't
// draw it, the page's own corners (hoverclock.js, nowplaying.js,
// hovercorners.js) on black. "arrange" shows
// everything at once and a click picks a corner; "try it" behaves like the
// desktop: rest the cursor in a corner. Trying an action only says what it
// would do. The wallpaper only runs while this page is open and in front.

import { hoverClock } from "./wallpapers/hoverclock.js";
import { nowPlaying } from "./wallpapers/nowplaying.js";
import { hoverCorners, labelFor, listHTML, calendarHTML, cornerColours, dress, fadeLines } from "./wallpapers/hovercorners.js";
import { queryFor } from "./wallpapers/catalog.js";
import { attempt } from "./powerpage.js";
import { CLOCK_DEFAULTS } from "./clockpage.js";
import { NP_DEFAULTS } from "./nowplayingpage.js";
import { PET_DEFAULTS } from "./petpage.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const SCREEN = { x: 0, y: 0, w: 1920, h: 1080 };
const NAMES = { "top-left": "top left", "top-right": "top right", "bottom-left": "bottom left", "bottom-right": "bottom right" };
// hover.rs THINGS, in the order they're listed
export const THINGS = {
  clock: { name: "clock", kind: "shows" },
  playing: { name: "now playing", kind: "shows" },
  list: { name: "waiting list", kind: "shows" },
  calendar: { name: "calendar", kind: "shows" },
  pet: { name: "desk pet", kind: "shows" },
  quiet: { name: "quiet", kind: "does" },
  seen: { name: "all seen", kind: "does", about: "Everything waiting counts as seen: the lanterns go out." },
  pause: { name: "pause", kind: "does", about: "Pauses the wallpaper, or plays it again." },
  next: { name: "next wallpaper", kind: "does", about: "Switches to the next wallpaper in the rotation's list." },
  awake: { name: "keep awake", kind: "does", about: "Keeps the computer awake until you rest here again." },
  screensaver: { name: "screensaver", kind: "does", about: "Starts the screensaver now. A key, a click or a move ends it." },
};
const HOVER_DEFAULTS = { on: true, corners: {}, quiet_minutes: 60, list_lines: 8, list_jobs: true, hold_ctrl: false, cal_range: "two", cal_warn: "mark", cal_titles: "show", colour: "wallpaper", fade: false, haze: "soft", unlit: "faint" };
// a song for the picture when nothing plays
const SAMPLE = { player: "sample", player_name: "Sample", title: "Low Tide", artist: "Harbour Lights", album: "", playing: true, position_ms: 72000, length_ms: 214000, at: Date.now(), cover: "", song: "sample" };
// a day of meetings for the picture when the calendar has none yet
function sampleMeetings(now = Date.now()) {
  const at = (h, m, days = 0) => {
    const d = new Date(now + days * 86_400_000);
    d.setHours(h, m, 0, 0);
    return d.getTime();
  };
  const soon = now + 12 * 60_000;
  return [
    { start: at(8, 30), end: at(9, 0), title: "inbox zero", all_day: false, day: "" },
    { start: soon, end: soon + 15 * 60_000, title: "standup", all_day: false, day: "" },
    { start: soon + 90 * 60_000, end: soon + 150 * 60_000, title: "design review", all_day: false, day: "" },
    { start: at(9, 30, 1), end: at(10, 30, 1), title: "planning", all_day: false, day: "" },
  ].sort((a, b) => a.start - b.start);
}
const GOOGLE_CALENDAR_API = "https://console.cloud.google.com/apis/library/calendar-json.googleapis.com";
const SAMPLE_LIST = [
  { name: "WhatsApp", colour: "#25d366", count: 3, kind: "", at: Date.now() - 4 * 60000 },
  { name: "Slack", colour: "#e01e5a", count: 1, kind: "", at: Date.now() - 22 * 60000 },
];

/** The corners from the saved parts (hover.rs layout) */
export function layoutOf(s = {}) {
  const m = { ...(s.hover?.corners ?? {}) };
  const pet = { ...PET_DEFAULTS, ...(s.deskpet ?? {}) };
  if (pet.on && !m[pet.corner]) m[pet.corner] = "pet";
  const np = { ...NP_DEFAULTS, ...(s.now_playing ?? {}) };
  const clock = { ...CLOCK_DEFAULTS, ...(s.clock ?? {}) };
  if (np.on) m[np.corner] = "playing";
  if (clock.on) m[clock.corner] = "clock";
  return m;
}

/** settings(): main.js's { wallpaper, options }; clockPage, playingPage, petPage:
 * their pages. Returns { show(saved settings) } */
export function startCorners({ invoke, pics = null, query = queryFor, settings, clockPage, playingPage, petPage }) {
  const page = $("#page-corners");
  const screen = $("#corners-screen");
  const canvas = $("canvas.cn-wall", screen);
  canvas.hidden = true;
  const face = $(".face", screen);
  const note = $("#cn-note");
  let layout = {};
  let hover = { ...HOVER_DEFAULTS };
  let sel = "top-right";
  let mode = "edit";
  let st = { quiet: false, quiet_left: null, paused: false, awake: false, waiting: 0, list: [] };
  let track = null;
  let cal = { accounts: [], status: "", count: 0 }; // calendar_state, for its panel
  let calHTML = "";
  // the calendar panel's buttons: an account's guide on the apps page, or Google's console
  page.addEventListener("click", (e) => {
    const guide = e.target.closest("[data-cal-guide]");
    if (guide) {
      document.dispatchEvent(new CustomEvent("open-connection", { detail: guide.dataset.calGuide }));
      location.hash = "#apps";
    }
    const link = e.target.closest("[data-cal-open]");
    if (link) invoke("open_link", { url: link.dataset.calOpen }).catch(() => window.open(link.dataset.calOpen, "_blank", "noopener"));
  });
  let shownSong = "";
  const told = {}; // what each part of the picture was last told (drawPicture)

  // ---- the picture ----
  const wall = () => {
    const { wallpaper, options } = settings();
    return { wall: wallpaper, tint: options?.[wallpaper]?.tint ?? "", options: options?.[wallpaper] ?? {} };
  };
  const clock = hoverClock([SCREEN], { on: false }, wall(), face);
  const music = nowPlaying([SCREEN], { on: false }, { toggle: () => {}, root: face });
  const where = (thing) => Object.keys(layout).find((c) => layout[c] === thing);
  const tryCorners = hoverCorners([SCREEN], { corners: {} }, {
    state: async () => ({ ...st, ...(await invoke("hover_state").catch(() => ({}))) }),
    // trying only says what it would do
    act: async (action) => `${labelFor(action, st)} (just trying)`,
    taken: () => [where("clock"), where("playing"), where("pet")].filter(Boolean),
    root: face,
  });
  // arrange: the list and the actions' labels drawn still, one per corner
  const still = document.createElement("div");
  still.className = "cn-still";
  face.append(still);

  function drawPicture() {
    const c = { ...CLOCK_DEFAULTS, ...clockPage.get() };
    const np = { ...NP_DEFAULTS, ...playingPage.get() };
    const clockAt = where("clock");
    const cardAt = where("playing");
    const petAt = where("pet");
    const arranging = mode === "edit";
    // each part is told again only when its settings changed: configuring
    // resets it, which would cut short a rest in "try it"
    const once = (part, value, tell) => {
      const key = JSON.stringify(value);
      if (told[part] === key) return;
      told[part] = key;
      tell(value);
    };
    once("wall", wall(), (w) => {
      clock.setWall(w);
      tryCorners.setWall(w);
    });
    const clockCfg = { ...c, on: !!clockAt, corner: clockAt ?? c.corner, always: arranging || c.always };
    once("clock", clockCfg, (v) => clock.configure(v));
    // the card only hears about a new song (it decodes the cover again)
    const song = track?.title ? track : SAMPLE;
    const key = `${song.song}|${song.playing}|${song.cover.length}`;
    if (key !== shownSong) {
      shownSong = key;
      music.setTrack({ ...song, at: song === SAMPLE ? Date.now() : song.at });
    }
    const musicCfg = { ...np, on: !!cardAt, corner: cardAt ?? np.corner, show: arranging ? "always" : np.show };
    once("music", musicCfg, (v) => music.configure(v));
    const actions = Object.fromEntries(Object.entries(layout).filter(([, t]) => t !== "clock" && t !== "playing" && t !== "pet"));
    // the pet is only drawn by the app (there is no web pet): the page's own picture names it
    const petCfg = { ...PET_DEFAULTS, ...petPage.get(), on: !!petAt, corner: petAt ?? "bottom-right", show: arranging ? "always" : petPage.get().show };
    once("corners", { ...hover, corners: arranging ? {} : actions }, (v) => tryCorners.configure(v));
    // drawn by the app: the walls' own corners hear the same, and arranging shows them all at once
    if (nativeWall) {
      tellNative("clock", clockCfg);
      tellNative("nowplaying-prefs", musicCfg);
      tellNative("nowplaying", { ...song, at: song === SAMPLE ? sampleAt : song.at });
      tellNative("hover", { ...hover, corners: actions });
      tellNative("deskpet", petCfg);
      tellNative("state", {
        ...st,
        list: st.list?.length ? st.list : SAMPLE_LIST,
        meetings: st.meetings?.length ? st.meetings : sampleMeetings(sampleAt),
        try_labels: Object.fromEntries(Object.values(actions).map((a) => [a, `${labelFor(a, st) ?? THINGS[a]?.name ?? a} (just trying)`])),
      });
      tellNative("arrange", arranging);
    }
    still.hidden = !arranging;
    const colours = cornerColours(hover, wall().wall, wall().tint);
    still.innerHTML = [...Object.entries(actions), ...(petAt ? [[petAt, "pet"]] : [])]
      .map(([corner, thing]) => {
        const right = corner.endsWith("right");
        const bottom = corner.startsWith("bottom");
        const pos = `${right ? "right" : "left"}:36px;${bottom ? "bottom:72px" : "top:30px"}`;
        const text =
          thing === "list"
            ? listHTML(st.list?.length ? st.list : SAMPLE_LIST, { lines: hover.list_lines, jobs: hover.list_jobs })
            : thing === "calendar"
              ? calendarHTML(st.meetings?.length ? st.meetings : sampleMeetings(), { range: hover.cal_range })
              : `[ ${labelFor(thing, st) ?? THINGS[thing].name} ]`;
        return `<pre class="hover-corner on cn-label" style="${pos}">${thing === "list" || thing === "calendar" ? fadeLines(text, hover, colours) : esc(text)}</pre>`;
      })
      .join("");
    for (const el of still.children) dress(el, hover, colours);
  }

  // The preview wallpaper is the page's real cost: it's loaded a moment after
  // the page opens (so switching doesn't stall), drawn for a moment and then
  // held still while arranging (live only in "try it"), paused when you leave
  // the page and unloaded a minute later (so coming back is instant).
  // In the app it's drawn natively onto the canvas with the walls' own corners
  // on it (WS5-4, previews.rs corners_*): 20 frames a second in "try it",
  // twice a second while arranging (the wallpaper held, the clock still
  // moving), none while the page is away. The page's own corners (.face) are
  // hidden then; the slots over the corners still take the clicks. The
  // clock wallpaper (a clock already), or one the app can't draw here, is
  // black with the page's own corners.
  let loadTimer = 0;
  let unloadTimer = 0;
  let nativeWall = ""; // what the canvas shows ("wall?query"), if anything
  function load() {
    clearTimeout(loadTimer);
    clearTimeout(unloadTimer);
    if (page.hidden) {
      tell();
      unloadTimer = setTimeout(() => {
        if (nativeWall) invoke("card_live_stop");
        nativeWall = "";
        canvas.hidden = true;
        face.hidden = false;
      }, 60000);
      return;
    }
    const w = wall();
    if (pics && w.wall !== "clock") {
      const key = `${w.wall}?${query(w.options)}`;
      if (nativeWall === key) return tell();
      loadTimer = setTimeout(async () => {
        if (!(await drawNative(w, key))) blank();
      }, 120);
      return;
    }
    blank();
  }
  // no wallpaper drawn: the page's own corners on black
  function blank() {
    if (nativeWall) invoke("card_live_stop");
    nativeWall = "";
    canvas.hidden = true;
    face.hidden = false;
    clock.setHue(0, null);
    clockPage.setHue(null);
  }
  // start drawing the wallpaper and the corners natively; false when it can't be
  async function drawNative(w, key) {
    const width = Math.min(1920, Math.max(64, Math.round(screen.clientWidth * devicePixelRatio)));
    canvas.width = width;
    canvas.height = Math.round((width * 9) / 16);
    let hue;
    try {
      hue = await invoke("corners_live", { id: w.wall, query: query(w.options), w: canvas.width, h: canvas.height });
    } catch {
      nativeWall = "";
      canvas.hidden = true;
      face.hidden = false;
      return false;
    }
    nativeWall = key;
    canvas.hidden = false;
    face.hidden = true;
    clock.setHue(0, hue);
    clockPage.setHue(hue);
    for (const k of Object.keys(toldNative)) delete toldNative[k];
    drawPicture(); // tells the new corners everything
    loop();
    return true;
  }
  // what the app's corners were last told, each sent again only when it changes
  // (telling the clock or the corners again resets them, cutting a rest short)
  const toldNative = {};
  const sampleAt = Date.now();
  function tellNative(name, value) {
    const key = JSON.stringify(value);
    if (toldNative[name] === key) return;
    toldNative[name] = key;
    if (name === "arrange") invoke("corners_arrange", { on: value });
    else if (name === "state") invoke("corners_state", { value });
    else invoke("corners_event", { name, value });
  }
  let looping = false;
  async function loop() {
    if (looping) return;
    looping = true;
    const ctx = canvas.getContext("2d");
    try {
      while (nativeWall && !page.hidden && !document.hidden) {
        const t0 = performance.now();
        const p = mode === "try" ? lastP : null;
        let bytes;
        try {
          bytes = await invoke("corners_frame", { cursor: p ? [p.x, p.y] : null, ctrl: !!p?.ctrl });
        } catch {
          // another picture took the app's preview (a card): start again
          nativeWall = "";
          load();
          break;
        }
        if (!nativeWall) break;
        ctx.putImageData(new ImageData(new Uint8ClampedArray(bytes), canvas.width, canvas.height), 0, 0);
        const every = mode === "try" && document.hasFocus() ? 50 : 500;
        await new Promise((r) => setTimeout(r, Math.max(0, every - (performance.now() - t0))));
      }
    } finally {
      looping = false;
    }
  }
  // the page came back, or "try it" began: the native picture carries on
  const tell = () => {
    if (nativeWall) loop();
  };
  for (const type of ["focus", "blur"]) addEventListener(type, tell);
  document.addEventListener("visibilitychange", tell);
  new ResizeObserver(([e]) => screen.style.setProperty("--k", String(e.contentRect.width / SCREEN.w))).observe(screen);

  // "try it": the cursor over the picture, in the screen's own px
  const scaled = (e) => {
    const r = screen.getBoundingClientRect();
    return { x: ((e.clientX - r.left) / r.width) * SCREEN.w, y: ((e.clientY - r.top) / r.height) * SCREEN.h };
  };
  if (/Mac/.test(navigator.userAgent)) $(".key-name", page).textContent = "only while holding control";
  let lastP = null;
  // Ctrl pressed or let go with the cursor still: the corners hear it
  for (const type of ["keydown", "keyup"])
    addEventListener(type, (e) => {
      if (e.key !== "Control" || mode !== "try" || !lastP) return;
      lastP = { ...lastP, ctrl: e.type === "keydown" };
      tryCorners.cursor(lastP);
    });
  screen.addEventListener("pointermove", (e) => {
    if (mode !== "try") return;
    const p = (lastP = { ...scaled(e), ctrl: e.ctrlKey });
    clock.cursor(p);
    music.cursor(p);
    tryCorners.cursor(p);
  });
  screen.addEventListener("pointerleave", () => {
    lastP = null;
    clock.cursor(null);
    music.cursor(null);
    tryCorners.cursor(null);
  });

  // ---- the inspector ----
  // the status line: on or off; off greys out everything under it, kept
  function paintStatus() {
    const n = Object.keys(layout).length;
    const on = hover.on !== false;
    // the line under "actions fire" says what the picked option does
    const key = /Mac/.test(navigator.userAgent) ? "control" : "Ctrl";
    $("#cn-ctrl-hint").textContent = hover.hold_ctrl
      ? `Hold ${key} while resting in a corner to fire it, so passing by does nothing. The clock, now playing and the waiting list still show without it.`
      : "A corner's action fires once the cursor has rested there for about a second.";
    $("#corners-status").dataset.state = on ? "on" : "off";
    $("#corners-title").textContent = on ? (n ? `On · ${n} corner${n === 1 ? "" : "s"} set` : "On · no corners set") : "Off";
    $("#corners-sub").textContent = on ? (hover.hold_ctrl ? "actions fire only while you hold Ctrl" : "rest in a corner to see it or set it off") : "the clock, now playing and corner actions are hidden; your layout is kept";
    $("#corners-act").setAttribute("aria-checked", String(on));
    $("#corners-act .sw-word").textContent = on ? "on" : "off";
    $("#corners-body").classList.toggle("off", !on);
    $("#corners-body").inert = !on;
  }
  function paint() {
    paintStatus();
    const here = layout[sel] ?? "";
    for (const b of $$(".cn-slot", screen)) {
      const thing = layout[b.dataset.corner];
      $(".chip", b).textContent = thing ? THINGS[thing].name : "empty";
      b.classList.toggle("sel", b.dataset.corner === sel);
      b.setAttribute("aria-pressed", String(b.dataset.corner === sel));
      b.setAttribute("aria-label", `${NAMES[b.dataset.corner]}: ${thing ? THINGS[thing].name : "empty"}`);
    }
    $("#cn-name").innerHTML = `${NAMES[sel]} <em>· ${here ? THINGS[here].name : "empty"}</em>`;
    let html = "";
    for (const [kind, title] of [["shows", "shows something"], ["does", "does something, after a rest"]]) {
      html += `<p class="cn-group">${title}</p>`;
      for (const [k, th] of Object.entries(THINGS).filter(([, th]) => th.kind === kind)) {
        const other = Object.keys(layout).find((c) => layout[c] === k && c !== sel);
        html += choice(k, th.name, other ? `in ${NAMES[other]}` : "", here === k);
      }
    }
    html += `<p class="cn-group">&nbsp;</p>` + choice("", "nothing", "", !here);
    $("#cn-choices").innerHTML = html;
    // the options of what's here
    const panel = here === "" ? "" : THINGS[here]?.about ? "action" : here;
    for (const p of $$(".cn-panel", page)) p.hidden = p.dataset.for !== panel;
    if (panel === "action") {
      $("#cn-action-name").textContent = THINGS[here].name;
      $("#cn-action-about").textContent = THINGS[here].about;
    }
    for (const b of $$("[data-hover]", page)) b.setAttribute("aria-pressed", String(String(hover[b.dataset.hover]) === b.dataset.v));
    // one colour or a fade: only for the wallpaper's colours
    for (const el of $$(".cn-fade-row", page)) el.hidden = hover.colour !== "wallpaper";
    // the calendar's panel: which accounts it reads, and what each choice does
    if (here === "calendar") {
      // one line per account, each with the one thing that gets it reading
      const line = (a) => {
        const [mark, text, act] = !a.set_up
          ? ["[ ]", "not connected", `<button type="button" data-cal-guide="${a.id}">set up ${a.name}</button>`]
          : !a.signed_in
            ? ["[ ]", "signed out", `<button type="button" data-cal-guide="${a.id}">sign in</button>`]
            : a.problem === "sign_in_again"
              ? ["[!]", "signed in before AfterGlow asked for the calendar: sign in once more to allow it", `<button type="button" data-cal-guide="${a.id}">sign in again</button>`]
              : a.problem === "turn_on_api"
                ? ["[!]", "the Google Calendar API is off in your AfterGlow project", `<button type="button" data-cal-open="${GOOGLE_CALENDAR_API}">turn it on ↗</button>`]
                : a.problem
                  ? ["[!]", esc(a.problem), `<button type="button" data-cal-guide="${a.id}">open the guide</button>`]
                  : ["[x]", "reading your calendar", ""];
        return `<span class="cal-acct"><span class="${mark === "[x]" ? "cal-ok" : mark === "[!]" ? "cal-bad" : "dim"}">${mark}</span> <b>${a.name}</b> <span class="dim">${text}</span> ${act}</span>`;
      };
      const accts = cal.accounts ?? [];
      const reading = accts.filter((a) => a.signed_in && !a.problem).length;
      const html =
        accts.map(line).join("") +
        (reading
          ? `<span class="dim cal-sum">${cal.count} meeting${cal.count === 1 ? "" : "s"} in the next two days</span>`
          : `<span class="dim cal-sum">Never done this? The guide on the apps page walks you through it: Google takes about 5 minutes, Outlook about 3, once. Either one is enough.</span>`);
      // rewritten only when it changes: a rewrite between press and release loses the click
      if (calHTML !== html) $("#cal-accounts").innerHTML = calHTML = html;
      $("#cal-range-hint").textContent = { today: "Today's meetings, past ones dimmed.", two: "Today's meetings, then tomorrow's.", next5: "The next five meetings, whatever day they're on." }[hover.cal_range] ?? "";
      $("#cal-warn-hint").textContent = { none: "Nothing shows until you rest in the corner.", mark: "From 15 minutes before a meeting, its corner keeps a small amber mark: \"standup in 12 min\".", pulse: "The mark, and the wallpaper pulses once in amber when a meeting starts." }[hover.cal_warn] ?? "";
      $("#cal-titles-hint").textContent = { show: "Meeting titles as your calendar has them.", busy: "Times only: every meeting reads \"busy\", for screen shares and shared rooms. Titles never reach the wallpaper." }[hover.cal_titles] ?? "";
    }
    $("#quiet-now").textContent = st.quiet ? "end quiet" : "be quiet now";
    $("#quiet-state").textContent = !st.quiet ? "" : st.quiet_left == null ? "quiet until you end it" : `${st.quiet_left} min left`;
    $("#cmd").textContent = `corners ${sel}`;
    drawPicture();
    if (here === "playing") playingPage.refresh();
  }
  const choice = (k, name, other, on) =>
    `<button type="button" class="cn-choice" data-thing="${k}" aria-pressed="${on}"><span class="dot"></span><span>${esc(name)}</span><small>${esc(other)}</small></button>`;

  function select(corner, byHand = true) {
    if (byHand) endIntro();
    sel = corner;
    paint();
  }

  // the first time: the corners light up in turn and a note says what to do
  function endIntro() {
    screen.classList.remove("intro");
    localStorage.setItem("afterglow:corners-intro", "seen");
  }
  if (!localStorage.getItem("afterglow:corners-intro")) {
    screen.classList.add("intro");
    setTimeout(endIntro, 9000);
  }

  // put something in this corner: Rust swaps it with where it was
  async function put(thing) {
    const before = layout;
    layout = { ...layout };
    // what the swap will be, so the page answers at once
    const was = Object.keys(layout).find((c) => layout[c] === thing && c !== sel);
    if (thing && was) {
      if (layout[sel]) layout[was] = layout[sel];
      else delete layout[was];
    }
    if (thing) layout[sel] = thing;
    else delete layout[sel];
    paint();
    try {
      // how jobs told you while the pet was there (only asked when it was)
      const told = Object.values(before).includes("pet") ? (await invoke("get_settings").catch(() => null))?.jobs?.tell ?? "edge" : "edge";
      layout = await invoke("set_corner", { corner: sel, thing });
      const saved = await invoke("get_settings");
      clockPage.set({ on: saved.clock?.on, corner: saved.clock?.corner });
      playingPage.set({ on: saved.now_playing?.on, corner: saved.now_playing?.corner });
      petPage.set({ on: !!saved.deskpet?.on, corner: saved.deskpet?.corner ?? PET_DEFAULTS.corner });
      // the pet left: jobs that told you through it go back to the edge (hover.rs set_corner)
      const petLeft = told !== "edge" && !saved.deskpet?.on && saved.jobs?.on;
      note.textContent = petLeft ? "The pet left its corner, so jobs tell you through the edge glow again (jobs)." : "";
    } catch (e) {
      layout = before;
      note.textContent = `not saved: ${e}`;
    }
    paint();
  }

  page.addEventListener("click", (e) => {
    const slot = e.target.closest(".cn-slot");
    if (slot && mode === "edit") return select(slot.dataset.corner);
    const c = e.target.closest("[data-thing]");
    if (c) return put(c.dataset.thing);
    const h = e.target.closest("[data-hover]");
    if (h) {
      const before = hover;
      const raw = h.dataset.v;
      const v = raw === "true" ? true : raw === "false" ? false : /^\d+$/.test(raw) ? Number(raw) : raw;
      hover = { ...hover, [h.dataset.hover]: v };
      paint();
      return attempt(invoke("set_hover", { hover }), () => ((hover = before), paint()), note);
    }
    const m = e.target.closest("[data-mode]");
    if (m) {
      mode = m.dataset.mode;
      for (const b of $$("[data-mode]", page)) b.setAttribute("aria-pressed", String(b === m));
      screen.classList.toggle("edit", mode === "edit");
      screen.classList.toggle("try", mode === "try");
      $("#cn-foot").textContent = mode === "edit" ? "click a corner to change it · arrow keys move between them" : "like on your desktop: rest the cursor in a corner (actions only say what they'd do)";
      if (mode === "try") endIntro();
      tell(); // live in "try it", still while arranging
      drawPicture();
    }
  });
  $("#corners-act").addEventListener("click", () => {
    const before = hover;
    hover = { ...hover, on: hover.on === false };
    paint();
    attempt(invoke("set_hover", { hover }), () => ((hover = before), paint()), note);
  });
  $("#quiet-now").addEventListener("click", () => attempt(invoke("set_quiet_now", { on: !st.quiet, minutes: hover.quiet_minutes }).then(refresh), () => {}, note));
  // arrow keys move between corners while arranging
  addEventListener("keydown", (e) => {
    const k = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "top", ArrowDown: "bottom" }[e.key];
    if (!k || page.hidden || mode !== "edit" || e.target.closest("input, select, textarea")) return;
    let [v, h] = sel.split("-");
    if (k === "left" || k === "right") h = k;
    else v = k;
    e.preventDefault();
    select(`${v}-${h}`);
    $(`.cn-slot[data-corner="${sel}"]`, screen).focus();
  });

  // quiet's state, the waiting list
  async function refresh() {
    if (page.hidden || document.hidden) return;
    const next = await invoke("hover_state").catch(() => null);
    if (next) st = next;
    cal = (await invoke("calendar_state").catch(() => null)) ?? cal;
    paint();
  }
  setInterval(refresh, 5000);
  document.addEventListener("page-shown", () => {
    load();
    if (!page.hidden) refresh();
  });

  return {
    // after a change on the clock's or now playing's options: redraw the picture
    redraw: drawPicture,
    setTrack(t) {
      track = t;
      if (!page.hidden) drawPicture();
    },
    show(saved = {}) {
      layout = layoutOf(saved);
      hover = { ...HOVER_DEFAULTS, ...(saved.hover ?? {}) };
      load();
      if (!page.hidden) paint();
    },
    // an old link (#clock, #playing, #hover) opens with that corner picked
    pick(thing) {
      const c = Object.keys(layout).find((k) => layout[k] === thing);
      if (c) sel = c;
    },
  };
}

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
