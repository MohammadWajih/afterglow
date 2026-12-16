// Settings → general → shortcuts (shortcuts.rs: shortcuts_state,
// set_shortcut, shortcuts_listen): three optional global shortcuts, pause the
// wallpaper, mark all as seen and start the screensaver. All start empty. Click a field, then
// press the keys: they're recorded as modifiers plus one key by its place on
// the keyboard ("Ctrl+Alt+KeyP") and shown in the words of this computer
// (Cmd and Option on a Mac). Keys another app already holds are refused and
// the old choice stays; so are the other shortcut's keys.

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

/** The keys a shortcut may end in (KeyboardEvent.code) */
const KEY = /^(Key[A-Z]|Digit\d|F([1-9]|1\d|2[0-4])|Arrow(Up|Down|Left|Right)|Numpad\d|Space|Comma|Period|Minus|Equal|Slash|Semicolon|Quote|Backquote|BracketLeft|BracketRight|Backslash|Home|End|PageUp|PageDown|Insert|Delete)$/;
const MODIFIERS = ["Control", "Alt", "Shift", "Meta", "AltGraph", "OS"];
const SUGGESTED = { pause: "Ctrl+Alt+KeyP", seen: "Ctrl+Alt+KeyM", screensaver: "Ctrl+Alt+KeyL" };
const SUGGESTED_MAC = { pause: "Super+Alt+KeyP", seen: "Super+Alt+KeyM", screensaver: "Super+Alt+KeyL" };

/** What's held down, as shortcuts.rs reads it: "Ctrl+Alt+KeyP" ("" for a modifier alone) */
export function keysOf(e) {
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
  if (MODIFIERS.includes(e.key)) return { mods, keys: "" };
  return { mods, keys: [...mods, e.code].join("+"), ok: KEY.test(e.code) && mods.some((m) => m !== "Shift") };
}

/** "Ctrl+Alt+KeyP" -> "Ctrl+Alt+P" (a Mac: "Ctrl+Option+P", "Cmd+…") */
export function words(keys, mac) {
  const word = (k) => {
    if (k === "Alt") return mac ? "Option" : "Alt";
    if (k === "Super") return mac ? "Cmd" : "Win";
    return k.replace(/^(Key|Digit|Arrow)/, "");
  };
  // on a Mac, Cmd is said first
  const parts = keys.split("+").filter(Boolean);
  if (mac) parts.sort((a, b) => (b === "Super") - (a === "Super"));
  return parts.map(word).join("+");
}

export function startShortcuts({ invoke }) {
  const box = $("#shortcuts");
  const note = $("#shortcuts-note");
  let state = { pause: { keys: "", active: false }, seen: { keys: "", active: false }, screensaver: { keys: "", active: false }, mac: /Mac/.test(navigator.userAgent) };
  let recording = ""; // which shortcut is being recorded
  let held = []; // the modifiers held down while recording

  const say = (text) => {
    if (note.textContent !== text) note.textContent = text;
  };

  function paint() {
    for (const row of $$("[data-shortcut]", box)) {
      const which = row.dataset.shortcut;
      const { keys, active } = state[which];
      const field = $(".keys-field", row);
      const suggested = words((state.mac ? SUGGESTED_MAC : SUGGESTED)[which], state.mac);
      let text = keys ? words(keys, state.mac) : `not set · e.g. ${suggested}`;
      if (recording === which) text = held.length ? `${words(held.join("+"), state.mac)}+…` : "press the keys… (Esc: leave it)";
      if (field.textContent !== text) field.textContent = text;
      field.classList.toggle("set", !!keys && recording !== which);
      field.classList.toggle("recording", recording === which);
      // saved, but another app holds the keys right now
      row.classList.toggle("held-back", !!keys && !active && recording !== which);
      $(".keys-clear", row).hidden = !keys || recording === which;
    }
  }

  async function load() {
    try {
      state = (await invoke("shortcuts_state")) ?? state;
    } catch {}
    paint();
    const back = ["pause", "seen", "screensaver"].filter((w) => state[w].keys && !state[w].active);
    if (back.length && !recording && !note.textContent) say(`${back.map((w) => words(state[w].keys, state.mac)).join(" and ")}: used by another app right now, so not working. Record other keys, or close that app and restart AfterGlow.`);
  }

  // While a field records, AfterGlow lets go of its own shortcuts, so their
  // keys reach this page like any others.
  function listen(on) {
    return Promise.resolve(invoke("shortcuts_listen", { on })).catch(() => {});
  }

  function begin(which) {
    if (recording) return;
    recording = which;
    held = [];
    say("");
    listen(true);
    paint();
  }

  async function end(keys) {
    const which = recording;
    if (!which) return;
    recording = "";
    held = [];
    await listen(false);
    if (keys !== undefined) await set(which, keys);
    paint();
  }

  async function set(which, keys) {
    const old = state[which].keys;
    const kept = old ? `kept ${words(old, state.mac)}` : "left empty";
    try {
      state = (await invoke("set_shortcut", { which, keys })) ?? state;
      say("");
    } catch (e) {
      const shown = words(keys, state.mac);
      if (String(e) === "taken") say(`${shown} is already used by another app: ${kept}.`);
      else if (String(e) === "same") say(`${shown} is another shortcut's keys: ${kept}.`);
      else say(`${shown}: ${e}: ${kept}.`);
    }
  }

  box.addEventListener("click", (e) => {
    const row = e.target.closest("[data-shortcut]");
    if (!row) return;
    if (e.target.closest(".keys-clear")) set(row.dataset.shortcut, "").then(paint);
    else if (e.target.closest(".keys-field")) begin(row.dataset.shortcut);
  });

  // (capture: before the page's own keys, e.g. the terminal's)
  addEventListener(
    "keydown",
    (e) => {
      if (!recording) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return void end();
      const { mods, keys, ok } = keysOf(e);
      if (!keys) {
        held = mods;
        return paint();
      }
      if (!ok) {
        held = [];
        paint();
        return say("A shortcut is one key together with Ctrl, Alt or the " + (state.mac ? "Command" : "Windows") + " key.");
      }
      end(keys);
    },
    true,
  );
  addEventListener(
    "keyup",
    (e) => {
      if (!recording) return;
      held = keysOf(e).mods;
      paint();
    },
    true,
  );
  // clicking elsewhere, or leaving the window, leaves it as it was
  addEventListener("blur", () => end());
  document.addEventListener("pointerdown", (e) => recording && !e.target.closest(".keys-field") && end());
  document.addEventListener("page-shown", () => {
    if (!$("#page-general").hidden) load();
    else end();
  });

  load();
  return { load };
}
