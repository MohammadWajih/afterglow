// Settings smoke test: opens the Settings window's page in a headless
// Chrome or Edge, against the browser stand-in (no app needed), and fails if
//   - any page throws a script error or logs one,
//   - a page doesn't show when its link is followed,
//   - a choice (a `.seg` button, a checkbox) doesn't take when clicked,
//   - a choice isn't still there after reloading (it was saved and loaded).
// Run: bun run test:settings. The browser: CHROME_PATH, else Chrome or Edge
// where they're usually installed.

import { existsSync } from "node:fs";
import { createServer } from "vite";
import puppeteer from "puppeteer-core";

const PAGES = ["wallpaper", "screensaver", "corners", "edge", "apps", "agents", "awake", "jobs", "activity", "performance", "general", "welcome"];

function findBrowser() {
  const candidates = [
    process.env.CHROME_PATH,
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
    "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ];
  const found = candidates.find((p) => p && existsSync(p));
  if (!found) throw new Error("no Chrome or Edge found: set CHROME_PATH");
  return found;
}

/** Disabled, or under something switched off (pointer-events: none) */
const locked = (x) => x.disabled || getComputedStyle(x).pointerEvents === "none";

/** Settings → screensaver: every choice of every moment and of both pickers */
async function screensaver(page, settle) {
  const here = "screensaver";
  const prefs = () => page.evaluate(() => JSON.parse(localStorage.getItem("afterglow:settings") ?? "{}").screensaver ?? {});
  await page.click("#ss-act");
  if ((await page.$eval("#ss-act", (x) => x.getAttribute("aria-checked"))) !== "true") fail(`${here}: the switch didn't take`);
  // the page draws its choices again after each click: find each one anew
  const every = async (where, sel) => {
    const what = await page.$$eval(sel, (all) => all.filter((x) => x.offsetParent).map((x) => Object.entries(x.dataset).filter(([k]) => k !== "cmd").map(([k, v]) => `[data-${k.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}="${v}"]`).join("")));
    if (!what.length) fail(`${here}: nothing to choose in ${where}`);
    for (const key of what) {
      const b = await page.$(`#page-screensaver button${key}`);
      if (!b) continue; // it belonged to another choice (fill, when a colour of your own is picked)
      await b.evaluate((x) => x.click());
      await settle(15);
      if ((await page.$eval(`#page-screensaver button${key}`, (x) => x.getAttribute("aria-pressed")).catch(() => "gone")) !== "true") fail(`${here}: ${where} ${key} didn't take when clicked`);
    }
  };
  for (const at of ["away", "saver", "off", "back"]) {
    await page.click(`#sv [data-at="${at}"]`);
    await every(at, "#sv-choices .seg button");
    for (const name of at === "saver" ? ["lights", "names", "oled"] : []) {
      for (let i = 0; i < 2; i++) {
        const was = await page.$eval(`#sv [name="${name}"]`, (x) => x.checked);
        await page.click(`#sv [name="${name}"]`);
        await settle(50);
        if ((await page.$eval(`#sv [name="${name}"]`, (x) => x.checked)) === was) fail(`${here}: the ${name} checkbox didn't change`);
      }
    }
  }
  // a Mac that turns its screen off first: said only when it matters
  {
    const said = await page.evaluate(async () => {
      const { neverSeen, locksSooner } = await import("/src/screensaverpage.js");
      const p = { after: 5, lock: true, lock_after: 5, then: "sleep" };
      return {
        battery: neverSeen(p, [2, 10])?.join(" "),
        both: neverSeen({ ...p, after: 10 }, [2, 10])?.join(" "),
        neither: neverSeen({ ...p, after: 1 }, [2, 10]) ?? neverSeen(p, [null, null]),
        lock: locksSooner(p, [null, 9]),
        fine: locksSooner(p, [null, 10]) + locksSooner({ ...p, lock_after: 0 }, [2, 2]) + locksSooner({ ...p, lock: false }, [2, 2]) + locksSooner({ ...p, then: "keep" }, [null, 9]),
      };
    });
    if (!said.battery?.startsWith("You won't see it on battery.") || !said.both?.includes("2 min on battery and 10 min on power") || !said.lock.includes("9 min on power") || said.neither || said.fine) fail(`${here}: the screen going off first: ${JSON.stringify(said)}`);
  }
  // Windows' power plan the same, in its own words
  {
    const said = await page.evaluate(async () => {
      const { neverSeen } = await import("/src/screensaverpage.js");
      const p = { after: 10, lock: true, lock_after: 15, then: "sleep" };
      return { desk: neverSeen(p, [null, 10], false)?.join(" "), laptop: neverSeen(p, [5, 15], false)?.join(" "), later: neverSeen(p, [null, 15], false) };
    });
    if (said.desk !== "You won't see it. Windows turns the screen off after 10 min plugged in, and the screensaver starts after 10 min." || !said.laptop?.startsWith("You won't see it on battery. Windows turns the screen off after 5 min on battery") || said.later) fail(`${here}: Windows turning the screen off first: ${JSON.stringify(said)}`);
  }
  // OLED care on and the screens never off: the screens-off moment says so
  {
    await page.click('#sv [data-at="saver"]');
    if (!(await page.$eval('#sv [name="oled"]', (x) => x.checked))) await page.click('#sv [name="oled"]');
    await page.click('#sv [data-at="off"]');
    await page.click('#sv [data-set="off"][data-v="0"]');
    await settle(50);
    if (!(await page.$eval("#sv-choices", (x) => x.textContent.includes("best care")))) fail("screensaver: OLED care on and the screens never off, but no note says off is the best care");
    await page.click('#sv [data-set="off"][data-v="30"]');
    await page.click('#sv [data-at="saver"]');
    await page.click('#sv [name="oled"]');
  }
  // the clock: every style, and every option
  await page.click('#sv [data-at="saver"]');
  await page.click('#sv [data-pick="clock"]');
  await every("the clocks", ".sv-tile[data-clock]");
  await every("the clock's options", "#sv-own .sv-pills button");
  await page.click('#sv-own [data-pick=""]');
  // the wallpapers: one, then every option of each; then taking turns
  await page.click('#sv [data-pick="wall"]');
  await page.click('#sv [data-set="show"][data-v="one"]');
  const walls = await page.$$eval("#sv .sv-tile[data-wall]", (all) => all.map((x) => x.dataset.wall));
  if (walls.length < 30) fail(`${here}: only ${walls.length} wallpapers to pick from`);
  for (const id of walls) {
    await page.$eval(`#sv .sv-tile[data-wall="${id}"]`, (x) => x.click());
    if ((await prefs()).wallpaper !== id) fail(`${here}: ${id} wasn't picked`);
    if (await page.$("#sv-own .sv-pills button")) await every(id, "#sv-own .sv-pills button");
  }
  await page.click('#sv [data-set="show"][data-v="turns"]');
  const before = (await prefs()).turns.length;
  await page.$eval('#sv .sv-tick[aria-pressed="false"]', (x) => x.click());
  if ((await prefs()).turns.length !== before + 1) fail(`${here}: a wallpaper wasn't added to the turns`);
  await every("taking turns", '#sv-choices [data-set="turn_minutes"]');
  await page.keyboard.press("Escape");
  // the clock moves with the arrow keys, and swaps with what's in its corner
  await page.focus("#sv-names");
  await page.keyboard.press("ArrowRight");
  const p = await prefs();
  await page.focus("#sv-clock");
  for (const key of ["Home", "ArrowUp", "ArrowLeft"]) await page.keyboard.press(key);
  const q = await prefs();
  if (p.list_at === q.clock_at && q.list_at === q.clock_at) fail(`${here}: the clock and the names are both in ${q.clock_at}`);
  if (q.clock_at !== "top-left") fail(`${here}: the arrow keys left the clock at ${q.clock_at}`);
}

const failures = [];
const fail = (what) => {
  failures.push(what);
  console.log(`  FAIL ${what}`);
};

// only the Settings page itself (docs/ideas holds mocks with their own imports)
const server = await createServer({ server: { port: 0, strictPort: false }, logLevel: "error", optimizeDeps: { entries: ["index.html"] } });
await server.listen();
const url = server.resolvedUrls.local[0];
const browser = await puppeteer.launch({ executablePath: findBrowser(), headless: true, args: ["--no-first-run", "--mute-audio"] });

try {
  const page = await browser.newPage();
  await page.setViewport({ width: 1100, height: 800 });
  let errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    // a failed load is reported below with its address
    if (m.type() === "error" && !m.text().startsWith("Failed to load resource")) errors.push(m.text());
  });
  page.on("response", (r) => {
    // the browser asks for a tab icon by itself; the app never does
    if (r.status() >= 400 && !r.url().endsWith("/favicon.ico")) errors.push(`${r.status()} for ${r.url().replace(url, "/")}`);
  });
  const takeErrors = (where) => {
    for (const e of errors) fail(`${where}: script error: ${e}`);
    errors = [];
  };
  const settle = (ms = 400) => new Promise((r) => setTimeout(r, ms));

  // a fresh stand-in each run
  await page.goto(url, { waitUntil: "load" });
  await page.evaluate(() => localStorage.clear());
  await page.reload({ waitUntil: "load" });
  await settle(800);
  takeErrors("start");

  for (const name of PAGES) {
    console.log(`page ${name}`);
    await page.evaluate((n) => (location.hash = n), name);
    await settle();
    const shown = await page.evaluate((n) => {
      const s = document.querySelector(`#page-${n}`);
      return !!s && !s.hidden && s.getClientRects().length > 0;
    }, name);
    if (!shown) fail(`${name}: the page didn't show`);
    takeErrors(name);
    if (name === "welcome") continue; // its buttons move between steps
    // edge's choices wait until it's on
    if (name === "edge" && (await page.$eval("#edge-act", (x) => x.getAttribute("aria-checked"))) !== "true") {
      await page.click("#edge-act");
      await settle(200);
    }

    // the screensaver shows one moment's choices at a time
    if (name === "screensaver") {
      await screensaver(page, settle);
      takeErrors(`${name} (clicking)`);
      continue;
    }

    // every choice on the page: click each option, it must show as picked
    const segs = await page.$$(`#page-${name} .seg`);
    for (const [i, seg] of segs.entries()) {
      if (!(await seg.isVisible())) continue;
      const buttons = await seg.$$("button[aria-pressed]");
      for (const b of buttons) {
        if (!(await b.isVisible()) || (await b.evaluate(locked))) continue;
        const label = (await b.evaluate((x) => x.textContent.trim())) || "?";
        await b.click();
        // some ask the app and show what it says, a moment later
        const pressed = await b.waitForSelector("xpath/self::*[@aria-pressed='true']", { timeout: 1000 }).then(() => "true", () => "false");
        if (pressed !== "true") fail(`${name}: choice ${i + 1} "${label}" didn't take when clicked`);
      }
    }
    const boxes = await page.$$(`#page-${name} input[type=checkbox]`);
    for (const box of boxes) {
      if (!(await box.isVisible()) || (await box.evaluate(locked))) continue;
      const before = await box.evaluate((x) => x.checked);
      await box.click();
      await settle(150);
      if ((await box.evaluate((x) => x.checked)) === before) fail(`${name}: a checkbox (${await box.evaluate((x) => x.id || x.name || x.closest("label")?.textContent.trim().slice(0, 40))}) didn't change when clicked`);
    }
    takeErrors(`${name} (clicking)`);
  }

  // what was picked must come back after a reload (saved, then loaded)
  console.log("reload");
  await page.evaluate(() => (location.hash = "general"));
  await settle();
  const pick = await page.$("#syswall button[data-v=black]");
  if (pick) await pick.click();
  await settle(300);
  await page.reload({ waitUntil: "load" });
  await settle(800);
  takeErrors("reload");
  const kept = await page.evaluate(() => document.querySelector("#syswall button[data-v=black]")?.getAttribute("aria-pressed"));
  if (kept !== "true") fail(`general: the system wallpaper choice wasn't there after a reload`);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length) {
  console.log(`\n${failures.length} problem(s) in Settings`);
  process.exit(1);
}
console.log("\nSettings: every page shows, every choice takes, no script errors");
