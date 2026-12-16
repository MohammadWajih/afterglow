// Jobs: long work on this computer (a build, a render, a coding agent) that
// says when it's done, failed or needs you. Off until switched on
// (Settings → jobs).
//
//   POST /job  {"id":"build-1","name":"cargo","state":"start"}
//   states: start, needs (waiting for you), done, failed, end (forget it)
//   POST /hook/claude   Claude Code's own hook events (claude.rs)
//   POST /hook/<agent>  the other coding agents' (agents.rs)
//
// A running job shows nothing on the wallpaper (on the edge every job has a
// thin segment of its own, dim while it runs: `on_edge`) and can keep the
// computer awake. One that's done, failed or needs
// you becomes a lantern ("job:<id>") with a pulse, like an app with something
// waiting, until it's seen or goes on. Work shorter than `after` seconds ends
// quietly: you were there. Being asked something only lights after GRACE, for
// the same reason.
//
// How a job tells you while windows hide the desktop is one choice
// (Prefs.tell, `tells`): its light at the screen's edge, the desk pet
// stepping out above the windows, or both.
//
// A question nobody answers: after ASK_AFTER the pet steps out above the
// windows for a moment (petpop.rs), at most ASK_TIMES per question.
//
// A job's window: the first reports of a job say which window they came
// from (platform::window_of_peer), so a click on its pet can bring that
// window forward (`open`).
//
// Kept in memory only: an id, a name (a program or folder), a state, a window.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::host::Host;
use crate::platform::{self, Home};
use crate::signals::{self, Lantern};
use crate::settings;

pub const PREFIX: &str = "job:";
/// "Say so only when it took at least" (seconds)
pub const AFTER: &[u32] = &[0, 10, 30, 120];
const GRACE: Duration = Duration::from_secs(4);
/// A coding agent that went silent (interrupted, its window closed)
const AGENT_SILENT: Duration = Duration::from_secs(45 * 60);
/// A job that never reported its end
const FORGET: Duration = Duration::from_secs(12 * 3600);
/// A finished job's green segment leaves the edge by itself after this long
/// (it wants nothing from you). The job itself stays in the waiting list and
/// on the wallpaper until it's seen. Needs you, failed and running stay.
const DONE_ON_EDGE: Duration = Duration::from_secs(10 * 60);
const MAX: usize = 30;
/// A question waits this long before the pet steps out for it, this long
/// between two times, and it steps out this often for one question
/// Edge glow, desk pet, or both: how a job tells you while windows hide the
/// desktop ("" = never chosen: the pet when it's in a corner, else the edge)
pub const TELLS: &[&str] = &["", "edge", "pet", "both"];
/// How long the pet stays out (seconds): for a question, for a failure
/// (longer: something went wrong), for a finish (a quick celebration)
const ASK_STAYS: f32 = 10.0;
const FAILED_STAYS: f32 = 30.0;
const DONE_STAYS: f32 = 5.0;
/// An end older than this isn't worth stepping out for any more (you were
/// away, or the pet wasn't allowed out): as long as its pet stays on the
/// wallpaper
const TELL_WITHIN: Duration = Duration::from_secs(15 * 60);
const ASK_AFTER: Duration = Duration::from_secs(45);
const ASK_AGAIN: Duration = Duration::from_secs(90);
const ASK_TIMES: u8 = 3;
/// How many of a job's reports are asked where they came from
const LOOKS: u8 = 3;

const DONE: [u8; 3] = [0x33, 0xff, 0x99];
const FAILED: [u8; 3] = [0xff, 0x46, 0x3c];
const NEEDS: [u8; 3] = [0xff, 0xb4, 0x32];
const RUNNING: [u8; 3] = [0xbe, 0xe1, 0xff];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Prefs {
    pub on: bool,
    /// A running job keeps the computer awake
    pub awake: bool,
    /// Shorter work than this ends quietly (seconds)
    pub after: u32,
    /// How a job tells you: one of TELLS
    pub tell: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: false, awake: true, after: 30, tell: String::new() }
    }
}

impl Prefs {
    pub fn tidy(mut self) -> Self {
        if !AFTER.contains(&self.after) {
            self.after = 30;
        }
        if !TELLS.contains(&self.tell.as_str()) {
            self.tell = String::new();
        }
        self
    }
}

/// Who tells you of a job while windows hide the desktop
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tells {
    /// its light at the screen's edge (edge.rs)
    pub edge: bool,
    /// the pet, stepping out above the windows (petpop.rs)
    pub pet: bool,
}

/// What the choice comes to. The pet can only speak from a corner
/// (`pet_in_corner`) and where it can step out (`can_step_out`: Windows
/// and macOS); without those the edge does, so a job never goes unsaid.
pub fn tells_of(tell: &str, pet_in_corner: bool, can_step_out: bool) -> Tells {
    let pet = pet_in_corner && can_step_out;
    match tell {
        "edge" => Tells { edge: true, pet: false },
        "both" => Tells { edge: true, pet },
        // "pet", and never chosen
        _ => Tells { edge: !pet, pet },
    }
}

pub fn tells(app: &AppHandle) -> Tells {
    let host = app.state::<Host>();
    let s = host.settings.lock().unwrap();
    tells_of(&s.jobs.tell, s.deskpet.on, crate::petpop::CAN)
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Needs,
    Done,
    Failed,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Needs => "needs",
            State::Done => "done",
            State::Failed => "failed",
        }
    }
    fn colour(self) -> [u8; 3] {
        match self {
            State::Running => RUNNING,
            State::Needs => NEEDS,
            State::Done => DONE,
            State::Failed => FAILED,
        }
    }
}

/// What a job reports
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Report {
    Start,
    /// Still at it: answered, or just working (agents only)
    Going,
    Needs,
    Done,
    Failed,
    End,
}

#[derive(Clone, Debug)]
struct Job {
    id: String,
    name: String,
    state: State,
    /// When it was first heard of: its place on the edge, kept when it runs again
    first: Instant,
    /// When this run started
    started: Instant,
    /// When it last reported something
    heard: Instant,
    /// When it got into this state
    since: Instant,
    /// It's a lantern now
    lit: bool,
    /// Needs you, and its lantern was seen: stays dark
    seen: bool,
    agent: bool,
    /// The window it reports from, and how often that was looked for
    home: Option<Home>,
    looked: u8,
    /// How often the pet stepped out for this question, and when last
    asked: u8,
    asked_at: Option<Instant>,
    /// The pet stepped out for its end (failed, done), or won't any more
    told: bool,
}

#[derive(Default)]
pub struct Jobs {
    list: Mutex<Vec<Job>>,
}

/// Take in a report. True: this job just lit up.
fn apply(list: &mut Vec<Job>, id: &str, name: &str, agent: bool, report: Report, after: Duration, now: Instant) -> bool {
    let at = list.iter().position(|j| j.id == id);
    if report == Report::End {
        if let Some(i) = at {
            list.remove(i);
        }
        return false;
    }
    let known = at.is_some();
    let i = match at {
        Some(i) => i,
        // an agent whose start was never heard: how long it worked isn't known
        None if agent && matches!(report, Report::Done | Report::Failed) => return false,
        None => {
            if list.len() >= MAX {
                list.remove(0);
            }
            list.push(Job { id: id.into(), name: name.into(), state: State::Running, first: now, started: now, heard: now, since: now, lit: false, seen: false, agent, home: None, looked: 0, asked: 0, asked_at: None, told: false });
            list.len() - 1
        }
    };
    let j = &mut list[i];
    j.heard = now;
    if !name.is_empty() {
        j.name = name.into();
    }
    match report {
        Report::Start => {
            (j.state, j.started, j.since, j.lit) = (State::Running, now, now, false);
        }
        // reports can overtake each other: after it ended this is an old one
        Report::Going if j.state == State::Needs => {
            (j.state, j.since, j.lit) = (State::Running, now, false);
        }
        Report::Needs if matches!(j.state, State::Running) => {
            // lights after GRACE (due)
            (j.state, j.since, j.seen) = (State::Needs, now, false);
            (j.asked, j.asked_at) = (0, None);
        }
        Report::Done | Report::Failed if matches!(j.state, State::Running | State::Needs) => {
            // (a job first heard of at its end is meant to be shown)
            if known && now.duration_since(j.started) < after {
                list.remove(i);
                return false;
            }
            j.state = if report == Report::Done { State::Done } else { State::Failed };
            // (told anew: it may have ended before, under the same id)
            (j.since, j.lit, j.told) = (now, true, false);
            return true;
        }
        _ => {}
    }
    false
}

/// As time passes: who has waited for you long enough to light up, and drop
/// what's been forgotten. Returns (ids that lit up, anything dropped).
fn due(list: &mut Vec<Job>, now: Instant) -> (Vec<String>, bool) {
    let before = list.len();
    list.retain(|j| {
        let silent = now.duration_since(j.heard);
        silent < FORGET && !(j.agent && j.state == State::Running && silent >= AGENT_SILENT)
    });
    let mut lit = Vec::new();
    for j in list.iter_mut() {
        if j.state == State::Needs && !j.lit && now.duration_since(j.since) >= GRACE && !j.seen {
            j.lit = true;
            lit.push(j.id.clone());
        }
    }
    (lit, list.len() != before)
}

/// The questions nobody answered, when one has waited long enough for the
/// pet to step out (again): every job that still asks (id, name), each
/// counted as asked. None while nothing is due. A question whose own window
/// is in front (`front`) isn't due: you're looking at it.
fn ask_again(list: &mut [Job], now: Instant, front: isize) -> Vec<(String, String)> {
    let asks = |j: &Job| j.state == State::Needs && !j.seen && j.lit;
    let due = |j: &Job| {
        let waited = match j.asked_at {
            None => now.duration_since(j.since) >= ASK_AFTER,
            Some(at) => now.duration_since(at) >= ASK_AGAIN,
        };
        asks(j) && j.asked < ASK_TIMES && waited && !j.home.is_some_and(|h| h.0 == front)
    };
    if !list.iter().any(due) {
        return Vec::new();
    }
    let mut asking = Vec::new();
    for j in list.iter_mut().filter(|j| asks(j)) {
        // one stepping-out speaks for all of them
        (j.asked, j.asked_at) = (j.asked.saturating_add(1), Some(now));
        asking.push((j.id.clone(), j.name.clone()));
    }
    asking
}

/// What the pet steps out with, and for how long
#[derive(Clone, PartialEq, Debug)]
pub struct Stepping {
    /// (id, name, "needs" | "failed" | "done")
    pub jobs: Vec<(String, String, String)>,
    pub secs: f32,
}

/// The jobs that just ended in `state` and the pet hasn't stepped out for:
/// each is told with this, once. One whose own window is in front (you
/// saw it end) or that ended long ago is only ticked off.
fn ended(list: &mut [Job], state: State, now: Instant, front: isize) -> Vec<(String, String, String)> {
    let mut news = Vec::new();
    for j in list.iter_mut().filter(|j| j.state == state && j.lit && !j.told) {
        j.told = true;
        if !j.home.is_some_and(|h| h.0 == front) && now.duration_since(j.since) < TELL_WITHIN {
            news.push((j.id.clone(), j.name.clone(), state.word().to_string()));
        }
    }
    news
}

/// What the pet should step out for now, if anything: unanswered questions
/// first (`ask_again`), then failures (it stays longer), then finishes (a
/// quick celebration). One kind at a time; the next waits its turn.
fn news(list: &mut [Job], now: Instant, front: isize) -> Option<Stepping> {
    let asking = ask_again(list, now, front);
    if !asking.is_empty() {
        return Some(Stepping { jobs: asking.into_iter().map(|(id, name)| (id, name, "needs".to_string())).collect(), secs: ASK_STAYS });
    }
    for (state, secs) in [(State::Failed, FAILED_STAYS), (State::Done, DONE_STAYS)] {
        let jobs = ended(list, state, now, front);
        if !jobs.is_empty() {
            return Some(Stepping { jobs, secs });
        }
    }
    None
}

/// For petpop.rs: see `news`
pub fn pet_news(app: &AppHandle) -> Option<Stepping> {
    if !prefs(app).on {
        return None;
    }
    news(&mut app.state::<Jobs>().list.lock().unwrap(), Instant::now(), platform::front_window())
}

/// Is any of these still news? (A question not yet seen; an end not yet
/// seen: a seen one is gone from the list.)
pub fn still_news(app: &AppHandle, ids: &[String]) -> bool {
    app.state::<Jobs>().list.lock().unwrap().iter().any(|j| ids.contains(&j.id) && (matches!(j.state, State::Done | State::Failed) || (j.state == State::Needs && !j.seen)))
}

/// A word the job's window title may have: an agent is named "Claude
/// <folder>", and editors put the folder in their title
fn hint(name: &str, agent: bool) -> &str {
    if agent { name.split_once(' ').map_or("", |(_, folder)| folder) } else { name }
}

/// Note the window a report came from (`port`: the other end of its
/// connection to the endpoint, still open), unless the job has one
fn find_home(app: &AppHandle, id: &str, port: u16) {
    let jobs = app.state::<Jobs>();
    let hint = {
        let mut list = jobs.list.lock().unwrap();
        let Some(j) = list.iter_mut().find(|j| j.id == id) else { return };
        if j.home.is_some() || j.looked >= LOOKS {
            return;
        }
        j.looked += 1;
        hint(&j.name, j.agent).to_string()
    };
    // (not while holding the list: this asks Windows about every process and window)
    if let Some(home) = platform::window_of_peer(port, &hint) {
        if let Some(j) = jobs.list.lock().unwrap().iter_mut().find(|j| j.id == id) {
            j.home = Some(home);
        }
    }
}

/// Its pet was clicked: bring the job's window forward. A question, or a
/// finished job, is seen with that. False when the window isn't known, has
/// gone, or Windows kept it back (its taskbar button flashes then).
pub fn open(app: &AppHandle, id: &str) -> bool {
    let home = app.state::<Jobs>().list.lock().unwrap().iter().find(|j| j.id == id).and_then(|j| j.home);
    signals::dismiss_lantern(app.clone(), format!("{PREFIX}{id}"));
    let came = home.is_some_and(platform::bring_forward);
    let how = match (home, came) {
        (None, _) => "its window isn't known",
        (Some(_), true) => "its window came forward",
        (Some(_), false) => "its window couldn't come forward",
    };
    crate::alog!("afterglow: job opened: {how}");
    came
}

fn prefs(app: &AppHandle) -> Prefs {
    app.state::<Host>().settings.lock().unwrap().jobs.clone()
}

/// `from`: the port at the other end of the connection the report came over
/// (endpoint.rs), to find the job's window by
pub fn report(app: &AppHandle, id: &str, name: &str, agent: bool, report: Report, from: Option<u16>) {
    let p = prefs(app);
    if !p.on {
        return;
    }
    let after = Duration::from_secs(p.after as u64);
    let lit = apply(&mut app.state::<Jobs>().list.lock().unwrap(), id, name, agent, report, after, Instant::now());
    if let Some(port) = from {
        find_home(app, id, port);
    }
    if lit {
        announce(app, id);
    } else if report != Report::Going {
        crate::alog!("afterglow: job {report:?}");
    }
    signals::emit_lanterns(app);
    crate::awake::nudge(app);
}

fn announce(app: &AppHandle, id: &str) {
    let found = app.state::<Jobs>().list.lock().unwrap().iter().find(|j| j.id == id).cloned();
    if let Some(j) = found {
        signals::announce(app, &format!("{PREFIX}{}", j.id), &label(&j), j.state.colour());
    }
}

fn label(j: &Job) -> String {
    match j.state {
        State::Running => format!("{}: running", j.name),
        State::Needs => format!("{}: needs you", j.name),
        State::Done => format!("{}: done", j.name),
        State::Failed => format!("{}: failed", j.name),
    }
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(1));
            let (lit, dropped) = due(&mut app.state::<Jobs>().list.lock().unwrap(), Instant::now());
            for id in &lit {
                announce(&app, id);
            }
            if dropped || !lit.is_empty() {
                signals::emit_lanterns(&app);
                crate::awake::nudge(&app);
            }
            crate::petpop::tick(&app);
        }
    });
}

/// The lanterns of jobs (signals::lanterns adds them to the apps')
pub fn lanterns(app: &AppHandle) -> Vec<Lantern> {
    let list = app.state::<Jobs>().list.lock().unwrap().clone();
    list.iter().filter(|j| j.lit).map(|j| Lantern { source: format!("{PREFIX}{}", j.id), colour: j.state.colour(), kind: j.state.word() }).collect()
}

/// Every job, oldest first, for DeskPet (overlay/pet.rs): name, state,
/// seconds in this state, and seconds it ran before finishing
#[derive(Serialize)]
pub struct PetJob {
    /// which job, so the pet can say it was seen
    pub id: String,
    pub name: String,
    pub state: State,
    pub secs: u64,
    pub ran: u64,
    /// It has news right now, so a pet that only shows on hover shows
    /// itself: what it would step out for above the windows, for as long
    pub wake: bool,
}

/// Does a job in this state, for this long, wake a hover-only pet?
fn wakes(j: &Job, now: Instant) -> bool {
    let for_secs = now.duration_since(j.since).as_secs_f32();
    match j.state {
        State::Needs => j.lit && !j.seen,
        State::Failed => for_secs < FAILED_STAYS,
        State::Done => for_secs < DONE_STAYS,
        State::Running => false,
    }
}

pub fn snapshot(app: &AppHandle) -> Vec<PetJob> {
    if !prefs(app).on {
        return Vec::new();
    }
    let pet = tells(app).pet;
    let now = Instant::now();
    app.state::<Jobs>()
        .list
        .lock()
        .unwrap()
        .iter()
        .map(|j| PetJob {
            id: j.id.clone(),
            name: j.name.clone(),
            state: j.state,
            secs: now.duration_since(j.since).as_secs(),
            ran: if j.state == State::Running { 0 } else { j.since.duration_since(j.started).as_secs() },
            wake: pet && wakes(j, now),
        })
        .collect()
}

/// A job as the edge shows it (edge.rs): a segment of its own
#[derive(Clone, PartialEq, Debug)]
pub struct EdgeJob {
    /// job:<id>
    pub source: String,
    /// what the tag at the cursor calls it
    pub name: String,
    /// running, needs, failed, done
    pub kind: &'static str,
    pub colour: [u8; 3],
}

/// The jobs with a segment on the edge, the one first heard of first, so a
/// job never changes places with another (an agent's session keeps its place
/// from one piece of work to the next): every lit one (needs you, failed, done) and
/// every one that has been at work for `after` (shorter work ends quietly,
/// so it never shows). A question that hasn't lit yet still counts as
/// running; one you've seen on the wallpaper has no segment. A finished one
/// leaves after DONE_ON_EDGE; the others stay as long as they are so.
fn on_edge(list: &[Job], after: Duration, now: Instant) -> Vec<EdgeJob> {
    let shows = |j: &&Job| j.lit || (now.duration_since(j.started) >= after && (j.state == State::Running || (j.state == State::Needs && !j.seen)));
    let stale = |j: &&Job| j.state == State::Done && now.duration_since(j.since) >= DONE_ON_EDGE;
    let mut jobs: Vec<&Job> = list.iter().filter(|j| shows(j) && !stale(j)).collect();
    jobs.sort_by_key(|j| j.first);
    jobs.iter()
        .map(|j| {
            let state = if j.lit { j.state } else { State::Running };
            EdgeJob { source: format!("{PREFIX}{}", j.id), name: j.name.clone(), kind: state.word(), colour: state.colour() }
        })
        .collect()
}

pub fn edge_jobs(app: &AppHandle) -> Vec<EdgeJob> {
    let p = prefs(app);
    if !p.on {
        return Vec::new();
    }
    on_edge(&app.state::<Jobs>().list.lock().unwrap(), Duration::from_secs(p.after as u64), Instant::now())
}

/// Sample jobs for the edge's "try it": one in each state
pub fn sample_jobs() -> Vec<EdgeJob> {
    [("drift", State::Failed), ("render", State::Running), ("notes", State::Needs), ("build", State::Done)]
        .iter()
        .map(|(name, state)| EdgeJob { source: format!("{PREFIX}sample-{name}"), name: name.to_string(), kind: state.word(), colour: state.colour() })
        .collect()
}

/// For the tray tooltip
pub fn name_of(app: &AppHandle, source: &str) -> Option<String> {
    let id = source.strip_prefix(PREFIX)?;
    app.state::<Jobs>().list.lock().unwrap().iter().find(|j| j.id == id).map(label)
}

/// The pet was sent back in (the "mark all as seen" shortcut): it doesn't
/// step out again for what it has to tell now. A question isn't asked again
/// and an end counts as told; a new question or a new end is news again.
/// The jobs stay in the waiting list.
pub fn hush(app: &AppHandle) {
    for j in app.state::<Jobs>().list.lock().unwrap().iter_mut() {
        match j.state {
            State::Needs => j.asked = ASK_TIMES,
            State::Done | State::Failed => j.told = true,
            _ => {}
        }
    }
}

/// The cursor rested on its lantern
pub fn seen(app: &AppHandle, source: &str) {
    let Some(id) = source.strip_prefix(PREFIX) else { return };
    see(&mut app.state::<Jobs>().list.lock().unwrap(), id);
}

fn see(list: &mut Vec<Job>, id: &str) {
    if let Some(i) = list.iter().position(|j| j.id == id) {
        if list[i].state == State::Needs {
            // still waiting, but you know
            list[i].lit = false;
            list[i].seen = true;
        } else if list[i].state != State::Running {
            list.remove(i);
        }
    }
}

fn running(app: &AppHandle) -> Option<String> {
    if !prefs(app).on {
        return None;
    }
    app.state::<Jobs>().list.lock().unwrap().iter().find(|j| j.state == State::Running).map(|j| j.name.clone())
}

/// Why the computer should stay awake (awake.rs)
pub fn awake_reason(app: &AppHandle) -> Option<String> {
    if !prefs(app).awake {
        return None;
    }
    running(app).map(|name| format!("{name} is working"))
}

// ---- the endpoint ----

#[derive(Deserialize)]
pub struct JobPost {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub state: String,
}

/// A name for people: short, no control characters
pub fn tidy_name(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    s.trim().to_string()
}

pub fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

pub fn handle(app: &AppHandle, post: JobPost, from: Option<u16>) -> Result<(), String> {
    if !valid_id(&post.id) {
        return Err("id: 1-64 letters, digits, - _ .".into());
    }
    let what = match post.state.as_str() {
        "start" => Report::Start,
        "needs" => Report::Needs,
        "done" => Report::Done,
        "failed" => Report::Failed,
        "end" => Report::End,
        _ => return Err("state: start, needs, done, failed or end".into()),
    };
    if !prefs(app).on {
        return Err("jobs are off (Settings → jobs)".into());
    }
    let mut name = tidy_name(post.name.as_deref().unwrap_or(""));
    if name.is_empty() {
        name = post.id.clone();
    }
    report(app, &post.id, &name, false, what, from);
    Ok(())
}

// ---- Settings → jobs ----

#[derive(Serialize)]
pub struct JobRow {
    id: String,
    name: String,
    state: State,
    /// Seconds in this state (running: since it started)
    secs: u64,
}

#[derive(Serialize)]
pub struct JobsState {
    jobs: Vec<JobRow>,
    claude: crate::claude::Status,
    /// The other coding agents (agents.rs)
    agents: Vec<crate::agents::Row>,
    /// How a job tells you, as it comes out (`tells`): edge, pet or both
    tell: &'static str,
    /// The pet can step out above windows on this system
    steps_out: bool,
}

#[tauri::command]
pub fn jobs_state(app: AppHandle) -> JobsState {
    let now = Instant::now();
    let list = app.state::<Jobs>().list.lock().unwrap().clone();
    let jobs = list
        .iter()
        .rev()
        .map(|j| {
            let from = if j.state == State::Running { j.started } else { j.since };
            JobRow { id: j.id.clone(), name: j.name.clone(), state: j.state, secs: now.duration_since(from).as_secs() }
        })
        .collect();
    let tell = match tells(&app) {
        Tells { pet: true, edge: true } => "both",
        Tells { pet: true, edge: false } => "pet",
        _ => "edge",
    };
    JobsState { jobs, claude: crate::claude::status(), agents: crate::agents::rows(), tell, steps_out: crate::petpop::CAN }
}

#[tauri::command]
pub fn set_jobs(app: AppHandle, jobs: Prefs) {
    let jobs = jobs.tidy();
    if !jobs.on {
        app.state::<Jobs>().list.lock().unwrap().clear();
    }
    let snapshot = {
        let host = app.state::<Host>();
        let mut s = host.settings.lock().unwrap();
        // (how a job tells you has its own command, set_job_tell)
        s.jobs = Prefs { tell: s.jobs.tell.clone(), ..jobs };
        s.clone()
    };
    settings::save(&app, &snapshot);
    signals::emit_lanterns(&app);
    crate::awake::nudge(&app);
}

/// Settings → jobs: how a job tells you (edge, pet or both). Choosing the
/// pet puts it in a free corner if it isn't in one; choosing the edge
/// switches the edge on.
#[tauri::command]
pub fn set_job_tell(app: AppHandle, tell: String) -> Result<(), String> {
    if tell.is_empty() || !TELLS.contains(&tell.as_str()) {
        return Err("unknown choice".into());
    }
    let snapshot = {
        let host = app.state::<Host>();
        let mut s = host.settings.lock().unwrap();
        if tell != "edge" && !s.deskpet.on && !crate::hover::put_pet(&mut s) {
            return Err("Every corner holds something already: free one in Settings → corners, then choose the desk pet.".into());
        }
        if tell != "pet" {
            s.edge.on = true;
        }
        s.jobs.tell = tell;
        s.clone()
    };
    settings::save(&app, &snapshot);
    crate::host::emit_to_walls(&app, "hover", snapshot.hover.clone());
    crate::deskpet::emit(&app);
    crate::edge::nudge(&app);
    signals::emit_lanterns(&app);
    Ok(())
}

/// Jobs are on and there is at least one
pub fn any(app: &AppHandle) -> bool {
    // (one lock at a time)
    let on = app.state::<Host>().settings.lock().unwrap().jobs.on;
    on && !app.state::<Jobs>().list.lock().unwrap().is_empty()
}

#[tauri::command]
pub fn forget_job(app: AppHandle, id: String) {
    report(&app, &id, "", false, Report::End, None);
}

/// "try it": a sample that's over at once
#[tauri::command]
pub fn try_job(app: AppHandle, state: String) -> Result<(), String> {
    let post = |state: &str| JobPost { id: "try-it".into(), name: Some("try it".into()), state: state.into() };
    handle(&app, post("end"), None)?;
    handle(&app, post(&state), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER30: Duration = Duration::from_secs(30);
    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }
    fn send(list: &mut Vec<Job>, agent: bool, r: Report, now: Instant) -> bool {
        apply(list, "a", "a", agent, r, AFTER30, now)
    }

    #[test]
    fn long_work_lights_up_and_short_work_ends_quietly() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, false, Report::Start, t);
        assert!(!send(&mut l, false, Report::Done, t + s(29)));
        assert!(l.is_empty());
        send(&mut l, false, Report::Start, t);
        assert!(send(&mut l, false, Report::Failed, t + s(30)));
        assert_eq!((l[0].state, l[0].lit), (State::Failed, true));
    }

    #[test]
    fn a_job_first_heard_of_at_its_end_is_shown_unless_an_agent() {
        let (mut l, t) = (Vec::new(), Instant::now());
        assert!(!send(&mut l, true, Report::Done, t) && l.is_empty());
        assert!(send(&mut l, false, Report::Done, t));
    }

    #[test]
    fn needing_you_lights_after_a_moment_and_goes_out_when_answered() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, true, Report::Start, t);
        send(&mut l, true, Report::Needs, t + s(5));
        // Claude Code says it twice (PermissionRequest, then Notification)
        send(&mut l, true, Report::Needs, t + s(6));
        assert!(due(&mut l, t + s(8)).0.is_empty());
        assert_eq!(due(&mut l, t + s(9)).0, vec!["a"]);
        send(&mut l, true, Report::Going, t + s(20));
        assert_eq!((l[0].state, l[0].lit), (State::Running, false));
    }

    #[test]
    fn a_late_report_does_not_restart_what_ended() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, true, Report::Start, t);
        send(&mut l, true, Report::Done, t + s(60));
        send(&mut l, true, Report::Going, t + s(61));
        assert_eq!(l[0].state, State::Done);
        // the next prompt does
        send(&mut l, true, Report::Start, t + s(90));
        assert_eq!((l[0].state, l[0].lit), (State::Running, false));
    }

    #[test]
    fn an_unanswered_question_is_asked_again_three_times() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, true, Report::Start, t);
        send(&mut l, true, Report::Needs, t + s(10));
        due(&mut l, t + s(15));
        // 45 s after it was asked, then every 90 s, three times in all
        assert!(ask_again(&mut l, t + s(54), 0).is_empty());
        assert_eq!(ask_again(&mut l, t + s(55), 0), vec![("a".to_string(), "a".to_string())]);
        assert!(ask_again(&mut l, t + s(144), 0).is_empty());
        assert_eq!(ask_again(&mut l, t + s(145), 0).len(), 1);
        assert_eq!(ask_again(&mut l, t + s(235), 0).len(), 1);
        assert!(ask_again(&mut l, t + s(2000), 0).is_empty());
        // answered and asked anew: it starts over
        send(&mut l, true, Report::Going, t + s(2001));
        send(&mut l, true, Report::Needs, t + s(2002));
        due(&mut l, t + s(2010));
        assert_eq!(ask_again(&mut l, t + s(2050), 0).len(), 1);
    }

    #[test]
    fn a_question_you_know_of_is_not_asked_again() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, true, Report::Start, t);
        send(&mut l, true, Report::Needs, t);
        due(&mut l, t + s(5));
        // its own window is in front: you're looking at it
        l[0].home = Some((77, 1));
        assert!(ask_again(&mut l, t + s(60), 77).is_empty());
        // you switched away: now it's due, and nothing was used up meanwhile
        assert_eq!(ask_again(&mut l, t + s(61), 12).len(), 1);
        assert_eq!(l[0].asked, 1);
        // its lantern was seen
        see(&mut l, "a");
        assert!(ask_again(&mut l, t + s(600), 0).is_empty());
        // one that held the pet back from the start: a job that waited while
        // nothing was due is shown along, and counted
        apply(&mut l, "b", "b", true, Report::Start, AFTER30, t + s(700));
        apply(&mut l, "c", "c", true, Report::Start, AFTER30, t + s(700));
        apply(&mut l, "b", "b", true, Report::Needs, AFTER30, t + s(700));
        apply(&mut l, "c", "c", true, Report::Needs, AFTER30, t + s(730));
        due(&mut l, t + s(740));
        assert_eq!(ask_again(&mut l, t + s(745), 0).len(), 2);
        assert!(ask_again(&mut l, t + s(776), 0).is_empty());
    }

    #[test]
    fn the_folder_is_the_hint_for_an_agents_window() {
        assert_eq!(hint("Claude afterglow", true), "afterglow");
        assert_eq!(hint("Codex my site", true), "my site");
        assert_eq!(hint("Claude", true), "");
        assert_eq!(hint("cargo build", false), "cargo build");
    }

    #[test]
    fn seen_goes_dark_and_stays_dark() {
        let (mut l, t) = (Vec::new(), Instant::now());
        send(&mut l, true, Report::Start, t);
        send(&mut l, true, Report::Needs, t + s(1));
        due(&mut l, t + s(6));
        see(&mut l, "a");
        assert!(!l[0].lit && due(&mut l, t + s(20)).0.is_empty());
        send(&mut l, true, Report::Done, t + s(60));
        see(&mut l, "a");
        assert!(l.is_empty());
    }

    #[test]
    fn a_silent_agent_is_forgotten_but_a_long_build_is_not() {
        let (mut l, t) = (Vec::new(), Instant::now());
        apply(&mut l, "a", "a", true, Report::Start, AFTER30, t);
        apply(&mut l, "b", "b", false, Report::Start, AFTER30, t);
        assert!(due(&mut l, t + AGENT_SILENT).1);
        assert_eq!(l.len(), 1);
        assert!(due(&mut l, t + FORGET).1 && l.is_empty());
    }

    #[test]
    fn off_in_older_settings() {
        let s: settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(!s.jobs.on);
    }
    #[test]
    fn one_choice_says_who_tells_you() {
        let (edge, pet, both) = (Tells { edge: true, pet: false }, Tells { edge: false, pet: true }, Tells { edge: true, pet: true });
        assert_eq!(tells_of("edge", true, true), edge);
        assert_eq!(tells_of("pet", true, true), pet);
        assert_eq!(tells_of("both", true, true), both);
        // never chosen: the pet when it's in a corner, else the edge
        assert_eq!(tells_of("", true, true), pet);
        assert_eq!(tells_of("", false, true), edge);
        // the pet isn't in a corner, or can't step out here: the edge says it
        for tell in ["pet", "both", ""] {
            assert_eq!(tells_of(tell, false, true), edge);
            assert_eq!(tells_of(tell, true, false), edge);
        }
        // settings from before the choice, and a wrong word, are "never chosen"
        let old: Prefs = serde_json::from_str(r#"{"on":true,"awake":false,"after":30}"#).unwrap();
        assert_eq!(old.tell, "");
        assert_eq!(Prefs { tell: "loudly".into(), ..Prefs::default() }.tidy().tell, "");
    }

    #[test]
    fn the_pet_steps_out_once_for_a_failure_and_once_for_a_finish() {
        let (mut l, t) = (Vec::new(), Instant::now());
        let after = Duration::from_secs(5);
        for id in ["build", "tests"] {
            apply(&mut l, id, id, false, Report::Start, after, t);
        }
        assert_eq!(news(&mut l, t + s(20), 0), None);
        apply(&mut l, "build", "", false, Report::Done, after, t + s(60));
        apply(&mut l, "tests", "", false, Report::Failed, after, t + s(60));
        // the failure first, and it stays longer; then the finish, briefly; each once
        let failed = news(&mut l, t + s(61), 0).unwrap();
        assert_eq!((failed.jobs, failed.secs), (vec![("tests".to_string(), "tests".to_string(), "failed".to_string())], FAILED_STAYS));
        let done = news(&mut l, t + s(62), 0).unwrap();
        assert_eq!((done.jobs, done.secs), (vec![("build".to_string(), "build".to_string(), "done".to_string())], DONE_STAYS));
        assert!(FAILED_STAYS > ASK_STAYS && DONE_STAYS < ASK_STAYS);
        assert_eq!(news(&mut l, t + s(63), 0), None);
        // the same job runs again and ends again: told again
        apply(&mut l, "build", "", false, Report::Start, after, t + s(100));
        assert_eq!(news(&mut l, t + s(101), 0), None);
        apply(&mut l, "build", "", false, Report::Failed, after, t + s(160));
        assert_eq!(news(&mut l, t + s(161), 0).unwrap().jobs[0], ("build".to_string(), "build".to_string(), "failed".to_string()));
    }

    #[test]
    fn an_end_you_saw_or_an_old_one_is_not_stepped_out_for() {
        let (mut l, t) = (Vec::new(), Instant::now());
        let after = Duration::from_secs(5);
        apply(&mut l, "a", "a", false, Report::Start, after, t);
        apply(&mut l, "a", "", false, Report::Done, after, t + s(60));
        // its own window is in front: you watched it end
        l[0].home = Some((77, 1));
        assert_eq!(news(&mut l, t + s(61), 77), None);
        assert_eq!(news(&mut l, t + s(62), 12), None, "ticked off for good");
        // ended while you were away, long ago
        apply(&mut l, "b", "b", false, Report::Start, after, t);
        apply(&mut l, "b", "", false, Report::Failed, after, t + s(60));
        assert_eq!(news(&mut l, t + s(60) + TELL_WITHIN, 0), None);
        // a question comes before an end
        apply(&mut l, "c", "c", false, Report::Start, after, t);
        apply(&mut l, "c", "", false, Report::Failed, after, t + s(100));
        apply(&mut l, "d", "d", false, Report::Start, after, t);
        apply(&mut l, "d", "", false, Report::Needs, after, t + s(100));
        due(&mut l, t + s(110));
        assert_eq!(news(&mut l, t + s(150), 0).unwrap().jobs[0].2, "needs");
        assert_eq!(news(&mut l, t + s(151), 0).unwrap().jobs[0].2, "failed");
    }

    #[test]
    fn news_wakes_a_pet_that_only_shows_on_hover() {
        let (mut l, t) = (Vec::new(), Instant::now());
        let after = Duration::from_secs(5);
        apply(&mut l, "a", "a", false, Report::Start, after, t);
        assert!(!wakes(&l[0], t + s(30)));
        apply(&mut l, "a", "", false, Report::Needs, after, t + s(60));
        assert!(!wakes(&l[0], t + s(61)), "not before it lights");
        due(&mut l, t + s(70));
        assert!(wakes(&l[0], t + s(500)), "until it's seen");
        see(&mut l, "a");
        assert!(!wakes(&l[0], t + s(501)));
        apply(&mut l, "a", "", false, Report::Failed, after, t + s(600));
        assert!(wakes(&l[0], t + s(629)) && !wakes(&l[0], t + s(631)));
        apply(&mut l, "b", "b", false, Report::Start, after, t);
        apply(&mut l, "b", "", false, Report::Done, after, t + s(600));
        assert!(wakes(&l[1], t + s(604)) && !wakes(&l[1], t + s(606)));
    }
    #[test]
    fn the_edge_has_a_segment_for_each_job_oldest_first() {
        let (mut l, t) = (Vec::new(), Instant::now());
        let after = Duration::from_secs(30);
        let on = |l: &[Job], now: Instant| on_edge(l, after, now).iter().map(|j| format!("{} {}", j.name, j.kind)).collect::<Vec<_>>().join(", ");
        apply(&mut l, "a", "a", false, Report::Start, after, t);
        apply(&mut l, "b", "b", false, Report::Start, after, t + s(10));
        apply(&mut l, "c", "c", false, Report::Start, after, t + s(20));
        // not before it has worked long enough to light up at its end
        assert_eq!(on(&l, t + s(29)), "");
        assert_eq!(on(&l, t + s(35)), "a running");
        assert_eq!(on(&l, t + s(60)), "a running, b running, c running");
        // the middle one fails, the first one asks: nobody changes places
        apply(&mut l, "b", "", false, Report::Failed, after, t + s(70));
        apply(&mut l, "a", "", false, Report::Needs, after, t + s(70));
        assert_eq!(on(&l, t + s(71)), "a running, b failed, c running", "a question lights after a moment");
        due(&mut l, t + s(75));
        assert_eq!(on(&l, t + s(76)), "a needs, b failed, c running");
        // short work that needs you shows as soon as it lights
        apply(&mut l, "d", "d", false, Report::Start, after, t + s(80));
        apply(&mut l, "d", "", false, Report::Needs, after, t + s(81));
        due(&mut l, t + s(86));
        assert_eq!(on(&l, t + s(87)), "a needs, b failed, c running, d needs");
        // seen on the wallpaper: a question you know of has no segment, an end is gone
        see(&mut l, "a");
        see(&mut l, "b");
        assert_eq!(on(&l, t + s(88)), "c running, d needs");
        // answered: it runs on, in its old place
        apply(&mut l, "a", "", false, Report::Going, after, t + s(90));
        assert_eq!(on(&l, t + s(91)), "a running, c running, d needs");
        // a finished one's green leaves the edge after ten minutes; a failed one,
        // a question and one at work stay however long
        apply(&mut l, "a", "", false, Report::Done, after, t + s(100));
        apply(&mut l, "e", "e", false, Report::Start, after, t + s(100));
        apply(&mut l, "e", "", false, Report::Failed, after, t + s(140));
        assert_eq!(on(&l, t + s(100 + 599)), "a done, c running, d needs, e failed");
        assert_eq!(on(&l, t + s(100 + 600)), "c running, d needs, e failed");
        assert_eq!(on(&l, t + s(6 * 3600)), "c running, d needs, e failed");
        // it is still a job that waits to be seen (the waiting list, the wallpaper)
        assert!(l.iter().any(|j| j.id == "a" && j.lit));
        // and it shows again when it ends again, in its old place
        apply(&mut l, "a", "", false, Report::Start, after, t + s(7 * 3600));
        assert_eq!(on(&l, t + s(7 * 3600 + 40)), "a running, c running, d needs, e failed");
        apply(&mut l, "a", "", false, Report::Done, after, t + s(7 * 3600 + 60));
        assert_eq!(on(&l, t + s(7 * 3600 + 61)), "a done, c running, d needs, e failed");
    }
}
