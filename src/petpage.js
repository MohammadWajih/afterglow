// Settings → corners, DeskPet's options (deskpet.rs set_deskpet): which pet
// it is and when it shows (always, or only while the cursor is in its
// corner). Whether it steps out above the windows is the jobs page's choice
// (how a job tells you); this page says which it is. Saved as you click. Where the pet is (and whether it's on at
// all) is the corners page's (cornerspage.js).

import { attempt } from "./powerpage.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
export const PET_DEFAULTS = { on: false, pet: "cat", corner: "bottom-right", show: "always" };

/** changed(prefs): after each change (the corners preview redraws).
 * Returns { show(saved), get(), set(prefs) }. */
export function startPet({ invoke, changed = () => {} }) {
  const page = $('.cn-panel[data-for="pet"]');
  const note = $("#pet-note");
  let cfg = { ...PET_DEFAULTS };
  let changedAt = -Infinity;

  function paint() {
    for (const b of $$("[data-pet]", page)) b.setAttribute("aria-pressed", String(cfg[b.dataset.pet] === b.dataset.v));
    tells();
  }
  // what the jobs page's choice means for this pet (it may have changed
  // since this page was last open)
  document.addEventListener("page-shown", () => tells());
  function tells() {
    Promise.resolve(invoke("jobs_state"))
      .then((s) => {
        const out = s?.tell === "pet" || s?.tell === "both";
        $("#pet-tells").innerHTML = !s?.steps_out ? "" : out ? 'While windows hide it, it steps out above them when a job needs you, failed or is done (<a href="#jobs">jobs</a>).' : 'It stays on the wallpaper: jobs tell you through the edge glow (<a href="#jobs">jobs</a>).';
      })
      .catch(() => {});
  }

  page.addEventListener("click", (e) => {
    const b = e.target.closest("[data-pet]");
    if (!b) return;
    changedAt = performance.now();
    const before = cfg;
    cfg = { ...cfg, [b.dataset.pet]: b.dataset.v };
    paint();
    changed(cfg);
    // on and corner are the corners page's: the app keeps its own
    attempt(invoke("set_deskpet", { deskpet: cfg }), () => ((cfg = before), paint(), changed(cfg)), note);
  });

  return {
    get: () => cfg,
    // the corners page moved it or switched it on or off (already saved)
    set(prefs) {
      cfg = { ...cfg, ...prefs };
    },
    show(saved) {
      // coming to the front reloads settings: not over a change just made
      if (performance.now() - changedAt < 1000) return;
      cfg = { ...PET_DEFAULTS, ...(saved ?? {}) };
      paint();
    },
  };
}
