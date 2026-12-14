// Hover corners (host.js; hover.rs): rest the cursor in a corner of a
// monitor and its action runs. Nothing happens unseen:
//   - while you rest, an L hugs the very corner and grows and brightens, with
//     a soft light behind it, and a label fades in, "[ quiet ]", lighting up
//     letter by letter;
//   - when it's full the corner flashes and the label says what happened
//     ("quiet for 1 h") for a few seconds;
//   - leave before it's full and it all shrinks away: nothing happened;
//   - an action that leaves something on (quiet, pause, keep awake) keeps a
//     small mark in its corner while it's on ("● quiet · 52 min").
// It runs once per visit: leave and come back to do it again.
//
// With hold_ctrl on, actions only fill while Ctrl (Control on macOS) is held;
// without it the label says "[ hold Ctrl · quiet ]" and nothing happens. The
// waiting list needs no key: it only shows.
//
// "calendar" runs nothing either: resting there shows your meetings
// (calendar.rs), the next one in amber with how long until it starts; with
// hover.cal_warn on, the corner keeps a mark from 15 minutes before one.
//
// "list" is different: it runs nothing. Resting there shows everything
// waiting (the app's colour, its name, how many, how long ago), kept up to
// date while you stay, gone when you leave.
//
// Corners only work while the desktop is showing on that monitor (a corner
// behind app windows never fires; "pause" also works while paused by you, so
// it can unpause), and never in the clock's or the now-playing card's corner
// (taken()). Nothing runs while no corner is set.
//
// Their look (hover.rs Hover: colour, fade, haze, unlit): the showing
// wallpaper's colours made readable (default), white, or the brand's green;
// a soft dark haze behind the text like the now-playing card's, so a
// wallpaper's colours read on that wallpaper. App dots and the calendar's
// amber keep their own colours whatever the choice.
//
// prefs: { corners: { "top-left": "quiet", ... } } (hover.rs Hover)
// state(): what hover_state says; act(action): runs it, resolves to the line
// to show.

const ZONE_W = 110; // CSS px from the side
const ZONE_TOP = 90; // from the top
const ZONE_BOTTOM = 140; // from the bottom (the taskbar or Dock too)
const EDGE_X = 36;
const EDGE_TOP = 30;
const EDGE_BOTTOM = 72; // clear of a taskbar
const WAIT = 300; // ms in the corner before the label shows
const FILL = 1200; // ms for it to fill
const SAID = 2600; // ms the result stays
const ARC_MIN = 10; // the corner's bracket: arm length at the start of a rest (px)
const ARC_MAX = 64; // ...when the action fires
const ARC_BOTTOM = 48; // bottom corners sit this far up (clear of a taskbar or Dock)
const MARK_EVERY = 5000; // ms between looks at quiet / pause / awake for the marks
// actions that leave something on: their corner keeps a mark while it is
const MARKS = {
  quiet: (st) => (st.quiet ? (st.quiet_left != null ? `quiet · ${st.quiet_left} min` : "quiet") : ""),
  pause: (st) => (st.paused ? "paused" : ""),
  awake: (st) => (st.awake ? "keeping awake" : ""),
  calendar: (st) => calendarMark(st.meetings, st.prefs?.cal_warn, Date.now()),
};
const MARK_BEFORE = 15 * 60_000; // the calendar's mark shows this long before a meeting
const SOON = 60 * 60_000; // the agenda counts down to a meeting this close

const pad2 = (n) => String(n).padStart(2, "0");
const hhmm = (ms) => {
  const d = new Date(ms);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
};
const dayKey = (d) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
const inMin = (ms) => {
  const m = Math.max(1, Math.round(ms / 60_000));
  return m < 60 ? `in ${m} min` : `in ${Math.floor(m / 60)} h ${pad2(m % 60)}`;
};

/** The calendar corner's mark: "standup in 12 min", "now: standup" */
export function calendarMark(meetings, warn, now) {
  if (!meetings?.length || !warn || warn === "none") return "";
  const timed = meetings.filter((m) => !m.all_day);
  const starting = timed.find((m) => m.start <= now && now - m.start < 5 * 60_000);
  if (starting) return `now: ${starting.title}`;
  const next = timed.find((m) => m.start > now && m.start - now <= MARK_BEFORE);
  return next ? `${next.title} ${inMin(next.start - now)}` : "";
}

/** The calendar corner's text: meetings grouped by day, in local time.
 * range: today | two (today and tomorrow) | next5 */
export function calendarHTML(meetings, { range = "two", status = "" } = {}, now = Date.now()) {
  const today = new Date(now);
  const tomorrow = new Date(now + 86_400_000);
  const keyOf = (m) => (m.all_day ? m.day : dayKey(new Date(m.start)));
  let list = (meetings ?? []).filter((m) => {
    const k = keyOf(m);
    if (range === "today") return k === dayKey(today);
    if (range === "next5") return m.all_day ? k >= dayKey(today) : m.end > now;
    return k === dayKey(today) || k === dayKey(tomorrow);
  });
  if (range === "next5") list = list.slice(0, 5);
  if (!list.length) return `<b>[ ${esc(status || (range === "today" ? "no more meetings today" : "no meetings coming up"))} ]</b>`;
  const name = (k) => {
    const [y, mo, d] = k.split("-").map(Number);
    const date = new Date(y, mo - 1, d).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" }).toLowerCase();
    return k === dayKey(today) ? `today · ${date}` : k === dayKey(tomorrow) ? `tomorrow · ${date}` : date;
  };
  const next = list.find((m) => !m.all_day && m.start > now);
  const width = Math.min(26, Math.max(...list.map((m) => m.title.length)));
  let day = "";
  const out = [];
  for (const m of list) {
    const k = keyOf(m);
    if (k !== day) out.push(`<span class="cal-day">${esc(name((day = k)))}</span>`);
    const title = esc(m.title.slice(0, 26).padEnd(width));
    if (m.all_day) out.push(`  <span class="cal-all">all day</span>  ${title}`);
    else if (m.end <= now) out.push(`<span class="cal-past">  ${hhmm(m.start)}  ${title}</span>`);
    else if (m.start <= now) out.push(`<span class="cal-now">▸ ${hhmm(m.start)}  ${title}  now</span>`);
    else if (m === next && m.start - now <= SOON) out.push(`<span class="cal-soon">◆ ${hhmm(m.start)}  ${title}  ${inMin(m.start - now)}</span>`);
    else out.push(`• <b>${hhmm(m.start)}</b>  ${title}`);
  }
  return out.join("\n");
}
const LIST_EVERY = 2000; // ms between looks while the list is up
const LIST_MAX = 8; // lines unless the settings say (list_lines); the rest as "and 3 more"
const JOB_WORDS = { needs: "needs you", done: "done", failed: "failed" };

/** Why a corner's action can't run now, said in its corner instead of
 * doing nothing; null: it can */
export function cannot(action, st) {
  if (action === "seen" && !st.waiting) return "nothing to mark as seen";
  if (action === "next" && st.can_next === false) return "only one wallpaper in the rotation";
  return null;
}

import { wallColours, legible, rowColour } from "./clockcolours.js";

// ---- the look: colour, haze, unlit text ----
const HAZE = { soft: [0.55, 18], strong: [0.74, 16], dark: [0.88, 12] }; // black's alpha, blur px
const WHITE_GLOW = "220,228,224"; // white's glow and unlit text: a touch softer than white

/** The corners' colours for these prefs and the showing wallpaper:
 * null = the brand's green (the page's own --fg and --glow), "white", or
 * [top, low] RGB, readable on black */
export function cornerColours(prefs = {}, wall = "", tint = "", hue = null) {
  const colour = prefs.colour ?? "wallpaper";
  if (colour === "green") return null;
  if (colour === "white") return "white";
  const [top, low] = wallColours(wall, tint, hue);
  return [legible(top), legible(low)];
}

/** Dress one corner element (label, list, mark, bracket or light) */
export function dress(el, prefs = {}, colours, { haze = true } = {}) {
  const set = (k, v) => (v == null ? el.style.removeProperty(k) : el.style.setProperty(k, v));
  const one = colours === "white" ? [255, 255, 255] : colours?.[1];
  set("--fg", one && `rgb(${one})`);
  set("--glow", colours === "white" ? WHITE_GLOW : one && one.join(","));
  set("--glow-a", colours === "white" ? "0.3" : null);
  set("--hc-unlit", prefs.unlit === "bright" ? "0.5" : null);
  const h = haze && HAZE[prefs.haze ?? "soft"];
  el.classList.toggle("hc-haze", !!h);
  set("--haze", h ? String(h[0]) : null);
  set("--haze-blur", h ? `${h[1]}px` : null);
}

/** A list's lines faded top to bottom in the wallpaper's colours (prefs.fade),
 * like the clock's digits; otherwise as it was */
export function fadeLines(html, prefs = {}, colours) {
  if (!prefs.fade || !Array.isArray(colours)) return html;
  const lines = html.split("\n");
  const unlit = prefs.unlit === "bright" ? 0.5 : 0.28;
  return lines
    .map((ln, y) => {
      const c = rowColour(colours, y, lines.length, false, false);
      return `<span style="--fg:rgb(${c});--glow:${c};color:rgba(${c},${unlit})">${ln}</span>`;
    })
    .join("\n");
}

const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
const KEY = /Mac/.test(navigator.userAgent) ? "control" : "Ctrl";

/** What a corner's label says, for the state now */
export function labelFor(action, st) {
  switch (action) {
    case "quiet":
      return st.quiet ? "end quiet" : "quiet";
    case "seen":
      return "all seen";
    case "pause":
      return st.paused ? "play wallpaper" : "pause wallpaper";
    case "next":
      return "next wallpaper";
    case "awake":
      return st.awake ? "stop keeping awake" : "keep awake";
    default:
      return null;
  }
}

function css() {
  const style = document.createElement("style");
  style.textContent = `
    .hover-corner {
      position: absolute; pointer-events: none; z-index: 3; margin: 0;
      font: 400 13px/1.2 "JetBrains Mono", ui-monospace, Consolas, monospace;
      font-variant-ligatures: none; white-space: pre;
      color: rgba(var(--glow), var(--hc-unlit, .28));
      opacity: 0; transition: opacity .35s ease;
    }
    /* the haze: a soft dark patch behind the text, as behind the now-playing card */
    .hc-haze::after { content: ""; position: absolute; z-index: -1; inset: -22px -28px; border-radius: 36px; pointer-events: none;
      background: rgba(0, 0, 0, var(--haze, .55)); filter: blur(var(--haze-blur, 18px)); }
    .hc-mark.hc-haze::after { inset: -12px -18px; }
    .hover-corner.on { opacity: 1; }
    .hover-corner.list { line-height: 1.5; }
    .hover-corner .cal-day { color: var(--bright); }
    .hover-corner .cal-past { color: rgba(var(--glow), .3); }
    .hover-corner .cal-now { color: var(--bright); text-shadow: 0 0 8px rgba(255, 255, 255, .4); }
    .hover-corner .cal-soon { color: #ffb340; text-shadow: 0 0 6px rgba(255, 179, 64, .5); }
    .hover-corner .cal-all { color: rgba(var(--glow), .6); }
    .hc-mark.cal::before { color: #ffb340; text-shadow: 0 0 6px rgba(255, 179, 64, .9); }
    .hover-corner b { font-weight: 400; color: var(--fg); text-shadow: 0 0 6px rgba(var(--glow), var(--glow-a)); }
    .hover-corner b.head { color: var(--bright); }
    .hover-corner.said { font-size: 15px; }
    /* nothing to do here (nothing waiting, one wallpaper): said, not filled */
    .hover-corner.blocked { color: rgba(var(--glow), .6); }
    .hover-corner.said b { color: var(--bright); }
    /* the corner itself: an L that grows and brightens while you rest, a
       soft light behind it, and a flash when the action fires */
    .hc-arc, .hc-glow { position: absolute; pointer-events: none; z-index: 3; opacity: 0; }
    .hc-arc { width: 10px; height: 10px; border: 0 solid var(--fg); filter: drop-shadow(0 0 6px rgba(var(--glow), .9)); transition: opacity .25s ease; }
    .hc-arc.tl { border-width: 3px 0 0 3px; } .hc-arc.tr { border-width: 3px 3px 0 0; }
    .hc-arc.bl { border-width: 0 0 3px 3px; } .hc-arc.br { border-width: 0 3px 3px 0; }
    .hc-glow { width: 220px; height: 220px; transition: opacity .25s ease; }
    .hc-glow.tl { background: radial-gradient(circle at 0 0, rgba(var(--glow), .35), transparent 70%); }
    .hc-glow.tr { background: radial-gradient(circle at 100% 0, rgba(var(--glow), .35), transparent 70%); }
    .hc-glow.bl { background: radial-gradient(circle at 0 100%, rgba(var(--glow), .35), transparent 70%); }
    .hc-glow.br { background: radial-gradient(circle at 100% 100%, rgba(var(--glow), .35), transparent 70%); }
    .hc-arc.fire { border-color: var(--bright); transition: width .18s ease-out, height .18s ease-out, opacity 1.4s ease-in .25s; }
    .hc-glow.fire { transition: opacity 1.6s ease-in .2s; }
    /* what's on (quiet, paused, keeping awake), kept in its corner */
    .hc-mark { position: absolute; pointer-events: none; z-index: 2; margin: 0; white-space: nowrap;
      font: 400 12px/1.2 "JetBrains Mono", ui-monospace, Consolas, monospace; font-variant-ligatures: none;
      color: rgba(var(--glow), .7); opacity: 0; transition: opacity .6s ease; }
    .hc-mark::before { content: "● "; color: var(--fg); text-shadow: 0 0 6px rgba(var(--glow), .9); }
    .hc-mark.on { opacity: 1; }
    @media (prefers-reduced-motion: reduce) { .hover-corner, .hc-arc, .hc-glow, .hc-mark { transition: none !important; } }`;
  document.head.append(style);
}

const ago = (ms) => {
  if (!ms) return "";
  const m = Math.round((Date.now() - ms) / 60000);
  return m < 1 ? "now" : m < 60 ? `${m} min` : m < 1440 ? `${Math.round(m / 60)} h` : `${Math.round(m / 1440)} d`;
};

/** The "list" corner's text: one line per thing waiting, padded into
 * columns. opts: { lines, jobs } (hover.rs list_lines, list_jobs) */
export function listHTML(all, { lines = LIST_MAX, jobs = true } = {}) {
  const list = jobs ? all ?? [] : (all ?? []).filter((w) => !w.kind);
  if (!list?.length) return `<b>[ nothing waiting ]</b>`;
  const rows = list.slice(0, lines).map((w) => ({
    colour: /^#[0-9a-f]{6}$/i.test(w.colour) ? w.colour : "",
    name: String(w.name ?? "").slice(0, 22),
    what: JOB_WORDS[w.kind] ?? (w.count ? String(w.count) : "new"),
    when: ago(w.at),
  }));
  const nameW = Math.max(...rows.map((r) => r.name.length));
  const whatW = Math.max(...rows.map((r) => r.what.length));
  const out = rows.map((r) => {
    const dot = `<span style="color:${r.colour || "var(--fg)"};text-shadow:0 0 6px ${r.colour || "var(--fg)"}">•</span>`;
    return `${dot} <b>${esc(r.name.padEnd(nameW))}</b>  ${esc(r.what.padStart(whatW))}${r.when ? "  " + esc(r.when.padStart(6)) : ""}`;
  });
  if (list.length > lines) out.push(esc(`  and ${list.length - lines} more`));
  const head = `<b>waiting</b> ${list.length}`;
  return [head, ...out].join("\n");
}

const esc = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/**
 * frames: [{ x, y, w, h, paused }] in CSS px (host.js).
 * wall: { wall, tint }, the wallpaper showing (for its colours).
 * Returns { cursor(p | null), configure(prefs), setWall({ wall, tint }),
 * setHue(i, hue) }.
 */
export function hoverCorners(frames, prefs = {}, { state, act, taken = () => [], root = document.body, wall = {} }) {
  css();
  let cfg = { corners: {}, ...prefs };
  let showing = { wall: "", tint: "", ...wall };

  const make = (tag, cls) => {
    const el = document.createElement(tag);
    el.className = cls;
    el.setAttribute("aria-hidden", "true");
    root.append(el);
    return el;
  };
  const spots = frames.map((fr, i) => ({
    i,
    fr,
    el: make("pre", "hover-corner"),
    arc: make("div", "hc-arc"),
    glow: make("div", "hc-glow"),
    marks: {}, // corner -> its mark
    listTimer: 0,
    corner: null,
    since: 0,
    p: 0,
    label: null,
    action: null,
    done: false,
    raf: 0,
    last: 0,
    ask: 0,
    hideTimer: 0,
    fadeTimer: 0,
    hue: null, // the big jellyfish's own hue on this monitor
  }));
  // each monitor's corners in the look the prefs ask for
  const coloursOf = (s) => cornerColours(cfg, showing.wall, showing.tint, s.hue);
  function paint(s) {
    const c = coloursOf(s);
    dress(s.el, cfg, c);
    dress(s.arc, cfg, c, { haze: false });
    dress(s.glow, cfg, c, { haze: false });
    for (const m of Object.values(s.marks)) dress(m, cfg, c);
  }
  spots.forEach(paint);
  const short = (corner) => corner.split("-").map((w) => w[0]).join(""); // "top-left" -> "tl"
  const boxW = () => (root === document.body ? innerWidth : root.clientWidth);
  const boxH = () => (root === document.body ? innerHeight : root.clientHeight);

  /** The corner of this frame the cursor is in, if it has an action */
  function cornerAt(fr, p) {
    if (!p) return null;
    const left = p.x >= fr.x && p.x < fr.x + ZONE_W;
    const right = p.x >= fr.x + fr.w - ZONE_W && p.x < fr.x + fr.w;
    const side = left ? "left" : right ? "right" : "";
    // a list's corner reaches as far down in the top row as a bottom corner
    // does up (as on the desktop: "nothing waiting" is one short line)
    const listy = ["list", "calendar"].includes(cfg.corners?.["top-" + side]);
    const top = p.y >= fr.y && p.y < fr.y + (listy ? ZONE_BOTTOM : ZONE_TOP);
    const bottom = p.y >= fr.y + fr.h - ZONE_BOTTOM && p.y < fr.y + fr.h;
    const corner = (top ? "top" : bottom ? "bottom" : "") + "-" + side;
    if (!cfg.corners?.[corner] || taken().includes(corner)) return null;
    return corner;
  }

  // right and bottom are measured from the box the labels are in: the window
  // on the desktop, Settings' 1920 x 1080 picture on the corners page
  // where something sits in a corner of a frame: dx, dy in from its edges
  function at(fr, corner, dx, dy) {
    const { x, y, w, h } = fr;
    const right = corner.endsWith("right");
    const bottom = corner.startsWith("bottom");
    return {
      left: right ? "" : `${x + dx}px`,
      right: right ? `${boxW() - (x + w) + dx}px` : "",
      top: bottom ? "" : `${y + dy}px`,
      bottom: bottom ? `${boxH() - (y + h) + dy}px` : "",
    };
  }
  function place(s) {
    const bottom = s.corner.startsWith("bottom");
    Object.assign(s.el.style, at(s.fr, s.corner, EDGE_X, bottom ? EDGE_BOTTOM : EDGE_TOP));
    s.el.classList.remove("said");
    const c = short(s.corner);
    const edge = bottom ? ARC_BOTTOM : 0;
    s.arc.className = `hc-arc ${c}`;
    s.glow.className = `hc-glow ${c}`;
    Object.assign(s.arc.style, at(s.fr, s.corner, 0, edge));
    Object.assign(s.glow.style, at(s.fr, s.corner, 0, edge));
    clearTimeout(s.fadeTimer);
    grow(s, 0);
  }
  // the corner's L and light for a rest that's p of the way
  function grow(s, p) {
    const size = `${ARC_MIN + (ARC_MAX - ARC_MIN) * p}px`;
    s.arc.style.width = s.arc.style.height = size;
    s.arc.style.opacity = String(p > 0 ? 0.35 + 0.65 * p : 0);
    s.glow.style.opacity = String(0.8 * p);
  }
  // the action ran: a flash, then it all fades
  function fire(s) {
    s.arc.classList.add("fire");
    s.glow.classList.add("fire");
    s.arc.style.width = s.arc.style.height = `${ARC_MAX * 1.6}px`;
    s.arc.style.opacity = "1";
    s.glow.style.opacity = "1";
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        s.arc.style.opacity = "0";
        s.glow.style.opacity = "0";
      }),
    );
    clearTimeout(s.fadeTimer);
    s.fadeTimer = setTimeout(() => {
      s.arc.classList.remove("fire");
      s.glow.classList.remove("fire");
    }, 2000);
  }

  // ---- marks: what's left on, in its corner ----
  let lastState = null;
  function marks(st) {
    if (st) lastState = st;
    st = lastState;
    for (const s of spots) {
      for (const [corner, action] of Object.entries(cfg.corners ?? {})) {
        const text = cfg.on !== false && MARKS[action] && st && !taken().includes(corner) ? MARKS[action](st) : "";
        let m = s.marks[corner];
        if (!m && text) {
          m = s.marks[corner] = make("pre", "hc-mark");
          dress(m, cfg, coloursOf(s));
        }
        if (!m) continue;
        if (text) {
          m.textContent = text;
          m.classList.toggle("cal", action === "calendar");
          Object.assign(m.style, at(s.fr, corner, EDGE_X, corner.startsWith("bottom") ? EDGE_BOTTOM : EDGE_TOP));
        }
        // hidden while you're resting in that corner (its label says it)
        m.classList.toggle("on", !!text && s.corner !== corner);
      }
      for (const [corner, m] of Object.entries(s.marks)) if (!MARKS[cfg.corners?.[corner]]) m.classList.remove("on");
    }
  }
  const markable = () => Object.values(cfg.corners ?? {}).some((a) => MARKS[a]);
  const lookAgain = () =>
    markable() &&
    Promise.resolve(state())
      .then((st) => st && marks(st))
      .catch(() => {});
  setInterval(lookAgain, MARK_EVERY);
  setTimeout(lookAgain, 600);

  // the key it needs, if any, and whether it's held now
  const waiting = (s) => cfg.hold_ctrl && !s.ctrl && !s.done;
  // "[ quiet ]" with the first p of it lit, the leading letter brightest
  function draw(s) {
    if (s.blocked) return void (s.el.textContent = `[ ${s.blocked} ]`);
    const text = waiting(s) ? `[ hold ${KEY} · ${s.label} ]` : `[ ${s.label} ]`;
    const n = s.done ? text.length : Math.round(s.p * text.length);
    const lit = text.slice(0, n);
    const head = !s.done && n > 0 && n < text.length;
    s.el.innerHTML = head ? `<b>${esc(lit.slice(0, -1))}</b><b class="head">${esc(lit.slice(-1))}</b>${esc(text.slice(n))}` : `<b>${esc(lit)}</b>${esc(text.slice(n))}`;
  }

  function hide(s) {
    s.el.classList.remove("on");
    cancelAnimationFrame(s.raf);
    s.raf = 0;
  }

  function loop(s, now) {
    const dt = now - s.last;
    s.last = now;
    if (s.done) return void (s.raf = 0);
    if (now - s.since > WAIT && s.label) {
      s.el.classList.add("on");
      // nothing to do: it says why, and stays put while you're here
      if (s.blocked) {
        draw(s);
        s.raf = 0;
        return;
      }
      // without the key held it doesn't fill (and lets go of what it had)
      s.p = waiting(s) ? Math.max(0, s.p - (dt * 3) / FILL) : reduced ? 1 : Math.min(1, s.p + dt / FILL);
      draw(s);
      grow(s, s.p);
    }
    if (s.p >= 1) {
      s.done = true; // once per visit
      const action = s.action;
      const say = (text, ok) => {
        s.label = text;
        draw(s);
        s.el.classList.add("on", "said");
        clearTimeout(s.hideTimer);
        s.hideTimer = setTimeout(() => s.el.classList.remove("on"), SAID);
        if (ok) fire(s);
        else grow(s, 0); // it didn't happen: no flash, the corner lets go
      };
      Promise.resolve(act(action))
        .then((said) => {
          if (!s.done) return;
          say(typeof said === "string" && said ? said : s.label, true);
          lookAgain(); // the mark follows (quiet on, paused, ...)
        })
        // it failed: say so, in a few words, instead of the label vanishing
        .catch((e) => s.done && say(`couldn't: ${String(e?.message ?? e).slice(0, 48)}`, false));
      s.raf = 0;
      return;
    }
    s.raf = requestAnimationFrame((t) => loop(s, t));
  }

  function enter(s, corner) {
    s.corner = corner;
    s.action = cfg.corners[corner];
    s.since = performance.now();
    s.p = 0;
    s.done = false;
    s.label = null;
    s.blocked = null;
    s.el.classList.remove("blocked", "said");
    clearTimeout(s.hideTimer);
    place(s);
    marks();
    // ask what the action would do now, and whether it may run here
    const ask = ++s.ask;
    Promise.resolve(state())
      .then((st) => {
        if (ask !== s.ask || !st) return;
        // behind app windows or a fullscreen app it can't be seen: it stays
        // out of the way. Paused for any other reason (by you, on battery,
        // resting) the desktop still shows, so corners still work.
        const why = st.reasons?.[s.i];
        const hidden = why !== undefined ? why === "covered" || why === "fullscreen" : s.fr.paused && !(s.action === "pause" && st.paused);
        if (hidden) return;
        if (s.action === "list" || s.action === "calendar") {
          s.listTimer = setTimeout(() => ask === s.ask && showList(s, st), Math.max(0, WAIT - (performance.now() - s.since)));
          return;
        }
        s.el.classList.remove("list");
        s.label = labelFor(s.action, st);
        if (!s.label) return;
        s.blocked = cannot(s.action, st);
        s.el.classList.toggle("blocked", !!s.blocked);
        s.last = performance.now();
        if (!s.raf) s.raf = requestAnimationFrame((t) => loop(s, t));
      })
      .catch(() => {});
  }

  // the "list" corner: shown while you stay, looked at again every so often
  function showList(s, st) {
    s.el.classList.add("list");
    const html = s.action === "calendar" ? calendarHTML(st.meetings, { range: cfg.cal_range, status: st.calendar_status }) : listHTML(st.list, { lines: cfg.list_lines, jobs: cfg.list_jobs });
    s.el.innerHTML = fadeLines(html, cfg, coloursOf(s));
    clearTimeout(s.hideTimer);
    s.el.classList.add("on");
    clearTimeout(s.listTimer);
    const ask = s.ask;
    s.listTimer = setTimeout(() => {
      if (ask !== s.ask) return;
      Promise.resolve(state())
        .then((next) => ask === s.ask && next && showList(s, next))
        .catch(() => {});
    }, LIST_EVERY);
  }

  function leave(s) {
    clearTimeout(s.listTimer);
    if (s.action === "list" || s.action === "calendar") {
      s.el.classList.remove("on");
      setTimeout(() => !s.corner && s.el.classList.remove("list"), 400);
    }
    s.ask++;
    s.corner = null;
    s.action = null;
    if (!s.done) {
      hide(s); // a result stays its moment
      grow(s, 0); // nothing happened: the corner lets go
    } else s.raf = 0;
    marks();
  }

  return {
    cursor(p) {
      for (const s of spots) {
        s.ctrl = !!p?.ctrl;
        const corner = cfg.on !== false && Object.keys(cfg.corners ?? {}).length ? cornerAt(s.fr, p) : null;
        if (corner === s.corner) continue;
        if (s.corner) leave(s);
        if (corner) enter(s, corner);
      }
    },
    configure(next) {
      cfg = { corners: {}, ...cfg, ...next };
      spots.forEach((s) => s.corner && leave(s));
      spots.forEach(paint);
      marks();
      lookAgain();
    },
    // another wallpaper (or palette) is showing: its colours
    setWall(next) {
      showing = { wall: "", tint: "", ...next };
      for (const s of spots) {
        s.hue = null; // the new wallpaper says its own
        paint(s);
      }
    },
    // the big jellyfish's own hue on monitor i
    setHue(i, hue) {
      const s = spots[i];
      if (!s || s.hue === hue) return;
      s.hue = hue;
      paint(s);
    },
  };
}
