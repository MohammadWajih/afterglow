// Settings → jobs and Settings → agents (jobs.rs, claude.rs, agents.rs): what's
// running and what it does (jobs), and the coding agents that report to it
// (agents: Claude Code and five others). One state for both pages.
// Refreshed every 2 s while the page is open.

import { esc } from "./appspage.js";
import { attempt } from "./powerpage.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const DEFAULTS = { on: false, awake: true, after: 30 };
const WORDS = { running: "● running", needs: "◆ needs you", done: "✓ done", failed: "× failed" };
const CLAUDE = {
  on: "connected",
  off: "not connected",
  missing: "Claude Code isn't on this computer",
  unreadable: "its settings file can't be read, so AfterGlow leaves it alone",
};
// how a job tells you while windows hide the desktop (jobs.rs tells)
const TELLS = {
  edge: 'A thin segment at the screen\'s edge for each job: dim while it runs, with a glint travelling along it, then green, red or amber. Hover one to read which job it is; rest a second on it to dismiss it. Its look, side and strength are in <a href="#edge">edge</a>.',
  pet: 'The pet steps out of its corner, above your windows: when a job needs you (after 45 s, three times at most), when one failed (it stays half a minute) and for a quick celebration when one is done. Click it to go to that job\'s ' + (/Mac/.test(navigator.userAgent) ? "app" : "window") + '. Nothing shows while work runs. Its corner and look are in <a href="#corners">corners</a>.',
  both: 'The edge lights up and the pet steps out: see <a href="#edge">edge</a> and <a href="#corners">corners</a>.',
};
// the other agents' rows (agents.rs rows)
const AGENT = { ...CLAUDE, missing: "not on this computer" };
const span = (s) => (s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`);

// aglow <command>: run it, and say how it ended. Only the program's name is
// sent. (Not "glow": that's a popular Markdown reader.)
export const HELPERS = {
  powershell: `function aglow {
  $id = [guid]::NewGuid().ToString('N'); $name = Split-Path "$($args[0])" -Leaf
  $say = { param($s) try { $null = Invoke-RestMethod http://127.0.0.1:47811/job -Method Post -TimeoutSec 2 -Body (@{ id = $id; name = $name; state = $s } | ConvertTo-Json -Compress) } catch {} }
  $cmd = $args[0]; $rest = @($args | Select-Object -Skip 1); $end = 'failed'
  & $say start
  try { $global:LASTEXITCODE = 0; & $cmd @rest; if ($? -and $LASTEXITCODE -eq 0) { $end = 'done' } } finally { & $say $end }
}`,
  sh: `aglow() (
  id="$$-$(date +%s)"; name=$(basename "$1" | tr -cd 'A-Za-z0-9._-')
  say() { curl -s -m 2 -o /dev/null -d "{\\"id\\":\\"$id\\",\\"name\\":\\"$name\\",\\"state\\":\\"$1\\"}" http://127.0.0.1:47811/job; }
  trap : INT
  say start; "$@"; code=$?
  if [ $code -eq 0 ]; then say done; else say failed; fi
  exit $code
)`,
};

/** Returns { show(saved) } */
export function startJobs({ invoke, inApp }) {
  const page = $("#page-jobs");
  const agentsPage = $("#page-agents");
  // a message goes on the page that's showing
  const notes = { jobs: $("#jobs-note"), agents: $("#agents-note") };
  const here = () => (agentsPage.hidden ? notes.jobs : notes.agents);
  const note = {
    get textContent() {
      return here().textContent;
    },
    set textContent(t) {
      here().textContent = t;
    },
  };
  const helper = /Mac/.test(navigator.userAgent) ? HELPERS.sh : HELPERS.powershell;
  let cfg = { ...DEFAULTS };
  let claude = "off";
  let changedAt = -Infinity;
  let drawn = "";
  let drawnAgents = "";
  let tell = "edge";
  let jobs = [];
  let agents = [];
  $("#jobs-helper").textContent = helper;
  $("#jobs-where").textContent = /Mac/.test(navigator.userAgent) ? "to ~/.zshrc" : "to your PowerShell profile (notepad $PROFILE)";

  function paint() {
    $("#jobs-awake").checked = cfg.awake;
    $("#jobs-after").value = String(cfg.after);
    $("#jobs-more").hidden = !cfg.on;
    $("#agents-off").hidden = cfg.on;
    paintStatus();
  }
  // the status line: off, or the most urgent job (needs you, failed, running, done)
  function paintStatus() {
    const n = (state) => jobs.filter((j) => j.state === state);
    const lead = n("needs")[0] ?? n("failed")[0] ?? n("running")[0] ?? n("done")[0];
    let title = "Off";
    let sub = "long work doesn't light up";
    let state = "off";
    if (cfg.on) {
      state = "on";
      title = "On";
      sub = "nothing running";
      if (lead) {
        title = lead.state === "needs" ? `${lead.name} needs you` : lead.state === "failed" ? `${lead.name} failed` : lead.state === "running" ? `${lead.name} is running` : `${lead.name} is done`;
        sub = [`${lead.state === "done" ? "took" : "for"} ${span(lead.secs)}`, ...["needs", "failed", "running", "done"].map((st) => n(st).length - (st === lead.state ? 1 : 0)).map((k, i) => (k ? `${k} ${["need you", "failed", "running", "done"][i]}` : ""))].filter(Boolean).join(" · ");
        if (lead.state === "needs" || lead.state === "failed") state = "warn";
      }
    }
    $("#jobs-title").textContent = title;
    $("#jobs-sub").textContent = sub;
    $("#jobs-status").dataset.state = state;
    $("#jobs-act").setAttribute("aria-checked", String(cfg.on));
    $("#jobs-act .sw-word").textContent = cfg.on ? "on" : "off";
  }
  function change(next) {
    changedAt = performance.now();
    const before = cfg;
    cfg = { ...cfg, ...next };
    paint();
    attempt(invoke("set_jobs", { jobs: cfg }), () => ((cfg = before), paint()), note).then(refresh);
  }
  $("#jobs-act").addEventListener("click", () => change({ on: !cfg.on }));
  $("#agents-jobs-on").addEventListener("click", () => change({ on: true }));
  $("#jobs-awake").addEventListener("change", (e) => change({ awake: e.target.checked }));
  $("#jobs-after").addEventListener("change", (e) => change({ after: Number(e.target.value) }));
  for (const b of page.querySelectorAll("[data-try]")) b.addEventListener("click", () => attempt(invoke("try_job", { state: b.dataset.try }), () => {}, note).then(refresh));
  $("#jobs-claude").addEventListener("click", () => attempt(invoke("connect_claude", { on: claude !== "on" }), () => {}, note).then(refresh));
  // one choice; the app says what it comes to (the pet needs a corner)
  function paintTell(s) {
    $("#jobs-tell-block").hidden = !s.steps_out;
    $("#jobs-pet-block").hidden = !!s.steps_out;
    tell = s.tell ?? "edge";
    for (const b of $$("[data-tell]", page)) b.setAttribute("aria-pressed", String(b.dataset.tell === tell));
    $("#jobs-tell-hint").innerHTML = TELLS[tell] ?? "";
  }
  $("#jobs-tell").addEventListener("click", (e) => {
    const b = e.target.closest("[data-tell]");
    if (b) attempt(invoke("set_job_tell", { tell: b.dataset.tell }), () => {}, note).then(refresh);
  });
  $("#jobs-tell-try").addEventListener("click", () => {
    if (tell !== "pet") attempt(invoke("try_edge"), () => {}, note);
    if (tell !== "edge") attempt(invoke("try_petpop"), () => {}, note);
  });
  $("#jobs-agents").addEventListener("click", (e) => {
    const b = e.target.closest("[data-agent]");
    const row = b && agents.find((a) => a.id === b.dataset.agent);
    if (row) attempt(invoke("connect_agent", { agent: row.id, on: row.status !== "on" }), () => {}, note).then(refresh);
  });
  // one row per agent; under a connected one, what's left to do in the agent itself
  function paintAgents() {
    const rows = agents.map((a) => {
      const word = a.status === "on" ? "disconnect" : "connect";
      const button = a.status === "on" || a.status === "off" ? `<button type="button" data-agent="${esc(a.id)}" aria-label="${word} ${esc(a.name)}">${word}</button>` : "";
      const then = a.status === "on" && a.then ? `<p class="dim hint conn-then">${esc(a.then)}</p>` : "";
      return `<div class="conn-row"><b>${esc(a.name)}</b> <span class="dim" role="status">${AGENT[a.status] ?? ""}</span> ${button}</div>${then}`;
    });
    const html = rows.join("");
    // (only when it changed, so a button doesn't vanish under the cursor)
    if (html === drawnAgents) return;
    $("#jobs-agents").innerHTML = drawnAgents = html;
    $("#jobs-agents-about").innerHTML = agents.map((a) => `<p class="dim hint"><b>${esc(a.name)}</b>: ${esc(a.about)}</p>`).join("");
  }
  $("#jobs-copy").addEventListener("click", async (e) => {
    await navigator.clipboard.writeText(helper);
    e.target.textContent = "copied";
    setTimeout(() => (e.target.textContent = "copy"), 1500);
  });
  $("#jobs-list").addEventListener("click", (e) => {
    const b = e.target.closest("[data-job]");
    if (b) attempt(invoke("forget_job", { id: b.dataset.job }), () => {}, note).then(refresh);
  });

  async function refresh() {
    if (page.hidden && agentsPage.hidden) return;
    try {
      const s = await invoke("jobs_state");
      claude = s.claude;
      $("#jobs-claude-state").textContent = CLAUDE[claude];
      const button = $("#jobs-claude");
      button.hidden = claude === "missing" || claude === "unreadable";
      const word = claude === "on" ? "disconnect" : "connect";
      if (button.textContent !== word) button.textContent = word;
      const html = s.jobs.map((j) => `<div class="awake-row"><span>${esc(j.name)}</span><span class="dim">${WORDS[j.state]}, ${span(j.secs)}</span><button type="button" data-job="${esc(j.id)}" aria-label="forget ${esc(j.name)}">forget</button></div>`).join("");
      // (only when it changed, so a button doesn't vanish under the cursor)
      if (html !== drawn) $("#jobs-list").innerHTML = drawn = html;
      agents = s.agents ?? [];
      paintAgents();
      paintTell(s);
      $("#jobs-none").hidden = s.jobs.length > 0;
      jobs = s.jobs;
      paintStatus();
    } catch (e) {
      if (inApp) note.textContent = String(e);
    }
  }
  setInterval(refresh, 2000);
  document.addEventListener("page-shown", refresh);

  return {
    show(saved) {
      if (performance.now() - changedAt < 1000) return;
      cfg = { ...DEFAULTS, ...(saved ?? {}) };
      paint();
      refresh();
    },
  };
}
