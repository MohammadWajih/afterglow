// Settings → awake: keep awake (awake.rs). The switch by hand, the apps that
// keep the computer awake while they run or are in front, and when not to.

import { attempt } from "./powerpage.js";

const $ = (sel, root = document) => root.querySelector(sel);

/** "42 min", "3 h 5 min" */
const span = (m) => (m < 60 ? `${m} min` : `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`);

/** Returns { show(saved) }: fill the section from settings.awake */
export function startAwake({ invoke, inApp }) {
  const page = $("#page-awake");
  const note = $("#awake-note");
  const hand = [...document.querySelectorAll("#awake-now button")];
  const screen = $("#awake-screen");
  const battery = $("#awake-battery");
  const saver = $("#awake-saver");
  const linger = $("#awake-linger");
  const list = $("#awake-apps");
  const find = $("#awake-find");
  let saved = { screen: false, screensaver: true, on_battery: false, linger: 1, apps: [] };
  let running = [];
  let changedAt = -Infinity;

  function show(a) {
    saved = { screen: false, screensaver: true, on_battery: false, linger: 1, apps: [], ...(a ?? {}) };
    screen.checked = saved.screen;
    saver.checked = saved.screensaver;
    paintSaver();
    battery.checked = saved.on_battery;
    linger.value = String(saved.linger);
    $("#awake-linger-row").hidden = !saved.apps.length;
    paintApps();
    paintPicker();
  }

  // Clicking the window also brings it to the front, which reloads every
  // setting: what it read just before a change must not undo the change
  function showSaved(a) {
    if (performance.now() - changedAt > 1000) show(a);
  }

  function save(change) {
    changedAt = performance.now();
    const before = saved;
    const next = { ...saved, ...change };
    show(next);
    return attempt(invoke("set_awake", { awake: next }), () => show(before), note).then(soon);
  }

  function paintApps() {
    list.replaceChildren(
      ...saved.apps.map((app) => {
        const row = document.createElement("div");
        row.className = "awake-row";
        const name = document.createElement("span");
        name.textContent = app.name;
        name.title = app.id;
        const when = document.createElement("select");
        when.name = "while";
        when.setAttribute("aria-label", `${app.name} keeps the computer awake`);
        when.append(new Option("while running", "running"), new Option("while in front", "front"));
        when.value = app.front ? "front" : "running";
        when.addEventListener("change", () => save({ apps: saved.apps.map((a) => (a.id === app.id ? { ...a, front: when.value === "front" } : a)) }));
        const remove = document.createElement("button");
        remove.type = "button";
        remove.textContent = "remove";
        remove.setAttribute("aria-label", `remove ${app.name}`);
        remove.addEventListener("click", () => save({ apps: saved.apps.filter((a) => a.id !== app.id) }));
        row.append(name, when, remove);
        return row;
      }),
    );
  }

  // the running apps not chosen yet, matching what's typed: open ones first,
  // then those in the background (only when searched for)
  function paintPicker() {
    const q = find.value.trim().toLowerCase();
    const free = running.filter((r) => !saved.apps.some((a) => a.id === r.id));
    const hit = (r) => !q || r.name.toLowerCase().includes(q) || r.id.toLowerCase().includes(q);
    const shown = [...free.filter((r) => r.windowed && hit(r)), ...(q ? free.filter((r) => !r.windowed && hit(r)) : [])].slice(0, 8);
    const box = $("#awake-found");
    box.replaceChildren(
      ...shown.map((r) => {
        const row = document.createElement("div");
        row.className = "awake-found-row";
        row.setAttribute("role", "listitem");
        const name = document.createElement("span");
        name.textContent = r.name;
        const where = document.createElement("span");
        where.className = "dim";
        where.textContent = r.windowed ? "" : "in the background";
        const add = document.createElement("button");
        add.type = "button";
        add.textContent = "+ add";
        add.setAttribute("aria-label", `add ${r.name}`);
        add.addEventListener("click", () => {
          find.value = "";
          save({ apps: [...saved.apps, { id: r.id, name: r.name, front: false }] });
        });
        row.append(name, where, add);
        return row;
      }),
    );
    if (!shown.length) {
      const none = document.createElement("p");
      none.className = "dim hint";
      none.textContent = q ? "no running app by that name" : "no apps with a window are open";
      box.append(none);
    }
  }

  async function loadRunning() {
    if (page.hidden) return;
    try {
      running = await invoke("awake_apps");
      paintPicker();
    } catch (e) {
      if (inApp) note.textContent = String(e);
    }
  }

  async function refresh() {
    if (page.hidden) return;
    try {
      const s = await invoke("awake_state");
      for (const b of hand) b.setAttribute("aria-pressed", String(b.dataset.v === s.choice));
      // the status line
      let title = "The computer can go to sleep";
      let sub = "nothing is keeping it awake";
      let state = "off";
      if (s.error) [title, sub, state] = ["Couldn't keep it awake", s.error, "warn"];
      else if (s.battery) [title, sub, state] = ["Not keeping it awake", `on battery or saving power (${s.reason})`, "warn"];
      else if (s.held) {
        // how long it lasts first, then how long so far ("for 0 min" read as a duration)
        const since = s.minutes > 0 ? `on for ${span(s.minutes)}` : "just turned on";
        const lasts = s.left != null ? `${span(s.left)} left · ` : s.choice === "on" ? "until you turn it off · " : "";
        [title, sub, state] = [`Staying awake: ${s.reason}`, lasts + since, "on"];
      }
      if ($("#awake-title").textContent !== title) $("#awake-title").textContent = title;
      if ($("#awake-sub").textContent !== sub) $("#awake-sub").textContent = sub;
      $("#awake-status").dataset.state = state;
    } catch (e) {
      if (inApp) note.textContent = String(e);
    }
  }
  // a change takes effect in the next look, a moment later
  const soon = () => setTimeout(refresh, 150);

  for (const b of hand) b.addEventListener("click", () => attempt(invoke("set_awake_now", { choice: b.dataset.v }), refresh, note).then(soon));
  // under "keep the screen on": whether the screensaver can still start, and a
  // warning when it can't
  function paintSaver() {
    $("#awake-saver-row").hidden = !screen.checked;
    $("#awake-saver-note").textContent = saver.checked ? "when you step away" : "no screensaver while this keeps the screen on";
    $("#awake-saver-note").classList.toggle("warn", !saver.checked);
  }
  screen.addEventListener("change", () => {
    paintSaver();
    save({ screen: screen.checked });
  });
  saver.addEventListener("change", () => {
    paintSaver();
    save({ screensaver: saver.checked });
  });
  battery.addEventListener("change", () => save({ on_battery: battery.checked }));
  linger.addEventListener("change", () => save({ linger: Number(linger.value) }));
  find.addEventListener("input", paintPicker);

  const shown = () => {
    refresh();
    loadRunning();
  };
  setInterval(refresh, 2000);
  document.addEventListener("page-shown", shown);
  addEventListener("focus", loadRunning);
  shown();
  return { show: showSaved };
}
