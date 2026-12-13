//! DeskPet: a small ASCII pet in a corner of the desktop, over any wallpaper
//! (docs/deskpet.md). It is a living readout of job state (jobs.rs): typing
//! while work runs, looking up when a job needs you, celebrating when one
//! finishes, drooping when one fails, sleeping while quiet.
//!
//! A finished or failed job keeps its pet for a quarter of an hour, or until
//! the cursor rests on the pet (0.8 s, like a waiting app on a wallpaper):
//! then the app is told the job is seen. The pet is always there, or (show
//! on hover) only while the cursor is in its corner.
//!
//! A click on a pet brings its job's terminal forward (the app does that:
//! `clicked` only says which job). The party's picture is made by `Party`,
//! which petpop.rs uses too, for the pet that comes above the windows when a
//! question goes unanswered.
//!
//! Multiple jobs: the party grows. The chosen pet is always there and takes
//! the first job; each extra job brings a guest pet, capped, with a `+N`
//! badge beyond the cap. The bubble names what's waiting, jobs and apps
//! alike, each with a dot in its colour (needs-you, then failed, finished,
//! then apps; work in flight when nothing waits), and only ever shows names
//! and counts, never content. Rest the cursor on the pet and a list of
//! everything waiting opens beside it, with how long ago; resting on
//! (`REST`) marks it all seen, except a job that needs you.
//!
//! Frames are pure ASCII in a fixed grid: fancy Unicode renders at different
//! widths and the grid wobbles. The whole party is one small picture made on
//! the CPU (`draw`), redrawn only when the frame or the jobs change, and laid
//! over the frame like the clock and the card — so the GPU and CPU renderers
//! show the same pet.

use super::corners::{ago, cut, hex};
use super::draw::{Line, Rgb, Run, Type, WHITE, Written, mix};
use super::quads::Item;
use super::{PetCfg, Placed, Shared, Tools, View, ease, layout};
use serde_json::Value;

const EDGE_X: f32 = 36.0;
const EDGE_TOP: f32 = 30.0;
const EDGE_BOTTOM: f32 = 72.0; // clear of a taskbar
/// The most pets on show; more jobs than this become a `+N` badge
const CAP: usize = 4;
/// A finished job that ran at least this long earns a dance, not just a cheer
const DANCE_AFTER: u64 = 120;
/// How long a finished or failed job keeps its pet, unless the cursor rests
/// on the pet first
const STAYS: u64 = 15 * 60;
/// How long a finish moves (the dance, the cheer) before its pet holds its
/// pose: it may stand there for a quarter of an hour, and must stay calm
const CHEER: u64 = 6;
/// Rest the cursor on the pet this long and what's waiting is seen (its
/// finished and failed jobs, and the apps): longer than a waiting app on a
/// wallpaper (0.8 s), so the list that opens can be read first
const REST: f64 = 1.6;
/// A name in the bubble or the list, at most this many characters
const NAME: usize = 22;
/// Show on hover: the corner you rest in (CSS px), and how soon the pet
/// comes and goes, as for the corner clock
const ZONE: (f32, f32) = (220.0, 140.0);
const SHOW_AFTER: f64 = 0.5;
const HIDE_AFTER: f64 = 1.0;

const AMBER: Rgb = [255.0, 180.0, 50.0];
const GREEN: Rgb = [51.0, 255.0, 153.0];
const RED: Rgb = [255.0, 70.0, 60.0];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mood {
    Idle,
    Working,
    Needs,
    Done,
    Dance,
    Failed,
    Sleep,
}

impl Mood {
    /// Seconds a frame lasts
    fn tempo(self) -> f64 {
        match self {
            Mood::Dance => 0.26,
            Mood::Working => 0.38,
            Mood::Needs | Mood::Done => 0.65,
            _ => 0.9,
        }
    }
    fn colour(self, wall: Rgb) -> Rgb {
        match self {
            Mood::Needs => AMBER,
            Mood::Done | Mood::Dance => GREEN,
            Mood::Failed => RED,
            _ => wall,
        }
    }
}

/// One job as the app reports it (hover.rs HoverState `jobs`)
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Job {
    /// the app's id for it (jobs.rs), to say which job was seen
    pub(crate) id: String,
    pub(crate) name: String,
    /// running, needs, done or failed
    pub(crate) state: String,
    /// seconds in this state
    pub(crate) secs: u64,
    /// seconds it ran before finishing (done/failed), 0 while running
    pub(crate) ran: u64,
    /// it has news for you right now (the app decides: jobs.rs), so a pet
    /// that only shows on hover shows itself
    pub(crate) wake: bool,
}

impl Job {
    /// A job the pet steps out for (petpop.rs), as it is at that moment:
    /// asking for you, just failed, or just done (which always earns the dance)
    pub(crate) fn stepping(id: &str, name: &str, state: &str) -> Job {
        Job { id: id.into(), name: name.into(), state: state.into(), secs: 0, ran: DANCE_AFTER, wake: false }
    }

    fn mood(&self) -> Mood {
        match self.state.as_str() {
            "needs" => Mood::Needs,
            "failed" => Mood::Failed,
            "done" if self.secs < CHEER && self.ran >= DANCE_AFTER => Mood::Dance,
            "done" => Mood::Done,
            _ => Mood::Working,
        }
    }
    /// Done or failed: over, and waiting to be seen
    fn finished(&self) -> bool {
        self.state == "done" || self.state == "failed"
    }
    /// Has a pet in the party? Work in flight and a job asking for you
    /// always; a finished or failed one for a quarter of an hour, then its
    /// pet leaves (the app keeps such a job until its light is seen, up to
    /// 12 hours). It still counts as waiting.
    fn on_show(&self) -> bool {
        !self.finished() || self.secs < STAYS
    }
    /// Does its pet still move? A finished one only at first
    fn moves(&self) -> bool {
        !self.finished() || self.secs < CHEER
    }
}

/// One thing waiting, as the pet names it (hover.rs HoverState `list`): an
/// app with something unread, or a job that needs you, failed or finished
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Waiting {
    /// what is seen: the app's source, or "job:<id>"
    pub(crate) source: String,
    pub(crate) name: String,
    pub(crate) colour: Rgb,
    /// needs, failed or done for a job; "" for an app
    pub(crate) kind: String,
    /// since when (ms since 1970), 0: not known
    pub(crate) at: f64,
}

impl Waiting {
    fn word(&self) -> &'static str {
        match self.kind.as_str() {
            "needs" => "needs you",
            "failed" => "failed",
            "done" => "finished",
            _ => "waiting",
        }
    }
    fn rank(&self) -> u8 {
        match self.kind.as_str() {
            "needs" => 0,
            "failed" => 1,
            "done" => 2,
            _ => 3,
        }
    }
    /// Resting on the pet marks it seen: anything but a job asking for you
    fn dismissable(&self) -> bool {
        self.kind != "needs"
    }
    fn job(&self) -> Option<&str> {
        self.source.strip_prefix("job:")
    }
}

/// What's waiting: the app's list, plus any job of `jobs` that waits and
/// isn't in it (short work that ended quietly still has its pet), in the
/// bubble's order
pub(crate) fn waiting_of(list: &[Waiting], jobs: &[Job], now_ms: f64) -> Vec<Waiting> {
    let mut all = list.to_vec();
    for j in jobs.iter().filter(|j| j.state != "running") {
        let source = format!("job:{}", j.id);
        if !all.iter().any(|w| w.source == source) {
            all.push(Waiting { source, name: j.name.clone(), colour: j.mood().colour(WHITE), kind: j.state.clone(), at: now_ms - j.secs as f64 * 1000.0 });
        }
    }
    all.sort_by_key(Waiting::rank);
    all
}

/// The species, in guest order. The chosen pet leads; guests follow this
/// order, skipping the chosen one (fixed order for now: per-agent memory is
/// an open question in docs/deskpet.md).
const SPECIES: [&str; 5] = ["cat", "duck", "blob", "robot", "aftey"];

/// How strongly a pet's characters glow. Aftey is an orb of light: its
/// halo is real glow as much as characters.
fn glow_of(species: &str) -> f32 {
    if species == "aftey" { 0.85 } else { 0.35 }
}

fn party_order(main: &str) -> Vec<&'static str> {
    let main = if SPECIES.contains(&main) { main } else { "cat" };
    let mut order = vec![*SPECIES.iter().find(|s| **s == main).unwrap()];
    order.extend(SPECIES.iter().copied().filter(|s| *s != main));
    order
}

/// Frame sheets: a few lines of pure ASCII per frame, every line the same
/// width, and one height per species. Adding a species is one more arm here.
fn frames(species: &str, mood: Mood) -> &'static [&'static str] {
    match (species, mood) {
        ("duck", Mood::Idle) => &[
            "        __      \n     <(o )___   \n      ( ._>  /  \n       `----'   ",
            "        __      \n     <(- )___   \n      ( ._>  /  \n       `----'   ",
        ],
        ("duck", Mood::Working) => &[
            "        __      \n     <(o )___   \n[__]  ( ._>  /  \n       `----'   ",
            "        __      \n     <(o )___   \n [__] ( ._>  /  \n       `----'   ",
        ],
        ("duck", Mood::Needs) => &[
            "     ?  __      \n     <(O )___   \n      ( ._>  /  \n       `----'   ",
            "    ?   __      \n     <(O )___   \n      ( ._>  /  \n       `----'   ",
        ],
        ("duck", Mood::Done) => &[
            "    \\  __  /    \n     <(o )___   \n      ( ._>  /  \n       `----'   ",
            "     \\ __ /     \n     <(^ )___   \n      ( ._>  /  \n       `----'   ",
        ],
        ("duck", Mood::Dance) => &[
            "    *  __       \n     <(o )___   \n    \\ ( ._>  /  \n       `----'   ",
            "       __  *    \n     <(^ )___   \n      ( ._>  /\\ \n       `----'   ",
            "    *  __       \n     <(o )___   \n      ( ._>  // \n       `----'   ",
            "       __       \n     <(^ )___ * \n    \\ ( ._>  /  \n       `----'   ",
        ],
        ("duck", Mood::Failed) => &[
            "        __      \n     <(x )___   \n      ( ._.  \\  \n       `----'   ",
        ],
        ("duck", Mood::Sleep) => &[
            "    z   __      \n   z <(- )___   \n      ( ._>  /  \n       `----'   ",
            "   z    __      \n     <(- )___   \n      ( ._>  /  \n       `----'   ",
        ],
        ("blob", Mood::Idle) => &[
            "   .---.      \n  ( o o )     \n  (  _  )     \n   `---'      ",
            "   .---.      \n  ( - - )     \n  (  _  )     \n   `---'      ",
        ],
        ("blob", Mood::Working) => &[
            "   .---.      \n  ( o o )     \n  (  _  )[__] \n   `---'      ",
            "   .---.      \n  ( o o )     \n  (  _  ) [__]\n   `---'      ",
        ],
        ("blob", Mood::Needs) => &[
            "   .---. ?    \n  ( O O )     \n  (  o  )     \n   `---'      ",
            "   .---.  ?   \n  ( O O )     \n  (  o  )     \n   `---'      ",
        ],
        ("blob", Mood::Done) => &[
            " \\.---./      \n  ( ^ ^ )     \n  (  v  )     \n   `---'      ",
            "   .---.      \n \\( ^ ^ )/    \n  (  v  )     \n   `---'      ",
        ],
        ("blob", Mood::Dance) => &[
            " * .---.      \n  ( ^ ^ )     \n\\ (  v  ) /   \n   `---'      ",
            "   .---. *    \n  ( ^ ^ )     \n / (  v  )\\   \n   `---'      ",
            "  .-----.     \n (  ^ ^  )    \n (   v   )    \n  `-----'     ",
            "   .---.      \n  ( ^ ^ ) *   \n\\ (  v  )/    \n   `---'      ",
        ],
        ("blob", Mood::Failed) => &[
            "   .---.      \n  ( x x )     \n  (  ~  )     \n   `---'      ",
        ],
        ("blob", Mood::Sleep) => &[
            "   .---. z    \n  ( - - ) z   \n  (  _  )     \n   `---'      ",
            "   .---.  z   \n  ( - - )     \n  (  _  )     \n   `---'      ",
        ],
        ("robot", Mood::Idle) => &[
            "  [o_o]     \n  /|_|\\     \n   | |      \n  _| |_     ",
            "  [-_-]     \n  /|_|\\     \n   | |      \n  _| |_     ",
        ],
        ("robot", Mood::Working) => &[
            "  [o_o]     \n  /|_|\\     \n   | | [__] \n  _| |_     ",
            "  [o_o]     \n  /|_|\\     \n   | |[__]  \n  _| |_     ",
        ],
        ("robot", Mood::Needs) => &[
            "  [O_O] ?   \n  /|_|\\     \n   | |      \n  _| |_     ",
            "  [O_O]  ?  \n  /|_|\\     \n   | |      \n  _| |_     ",
        ],
        ("robot", Mood::Done) => &[
            " \\[o_o]/    \n   |_|      \n   | |      \n  _| |_     ",
            "  [^_^]     \n \\/|_|\\/    \n   | |      \n  _| |_     ",
        ],
        ("robot", Mood::Dance) => &[
            "*\\[o_o]     \n   |_|\\     \n   | |      \n  _| |_     ",
            "  [o_o]/ *  \n  /|_|      \n   | |      \n  _| |_     ",
            " \\[^_^]/    \n   |_|      \n   | |      \n  _/ \\_     ",
            "  [^_^]   * \n \\/|_|\\/    \n   | |      \n  _| |_     ",
        ],
        ("robot", Mood::Failed) => &[
            "  [x_x]     \n  /|_|\\     \n   | |      \n  _| |_     ",
            "  [x_x]     \n  \\|_|/     \n   | |      \n  _| |_     ",
        ],
        ("robot", Mood::Sleep) => &[
            "  [-_-] z   \n  /|_|\\ z   \n   | |      \n  _| |_     ",
            "  [-_-]  z  \n  /|_|\\     \n   | |      \n  _| |_     ",
        ],
        // aftey, a glowing orb, six rows tall where the others are four: its light breathes between
        // the specks inside it and the halo round it, its middle says how things are (a spinner while
        // working), it floats (the row under it is empty) and comes down to the ground to sleep or fail
        ("aftey", Mood::Idle) => &[
            "     .---.     \n   .' .:. `.   \n . | :(o): | . \n   `. ':' .'   \n     `---'     \n               ",
            " .   .---.   . \n   .'     `.   \n : |  (o)  | : \n   `.     .'   \n '   `---'   ' \n               ",
        ],
        ("aftey", Mood::Working) => &[
            "     .---.     \n   .'  .  `.   \n . |  (-)  | . \n   `.  '  .'   \n     `---'     \n               ",
            "     .---.     \n   .'  .  `.   \n . |  (\\)  | . \n   `.  '  .'   \n     `---'     \n               ",
            "     .---.     \n   .'  .  `.   \n . |  (|)  | . \n   `.  '  .'   \n     `---'     \n               ",
            "     .---.     \n   .'  .  `.   \n . |  (/)  | . \n   `.  '  .'   \n     `---'     \n               ",
        ],
        ("aftey", Mood::Needs) => &[
            " .   .---.   ? \n   .' .:. `.   \n : | :(!): | : \n   `. ':' .'   \n '   `---'   ' \n               ",
            "     .---.    ?\n   .'     `.   \n . |  (!)  | . \n   `.     .'   \n     `---'     \n               ",
        ],
        ("aftey", Mood::Done) => &[
            "  \\  .---.  /  \n   .'     `.   \n - |  (^)  | - \n   `.     .'   \n  /  `---'  \\  \n               ",
            " .   .---.   . \n   .' .:. `.   \n : | :(^): | : \n   `. ':' .'   \n '   `---'   ' \n               ",
        ],
        ("aftey", Mood::Dance) => &[
            " *   .---.     \n   .'     `.   \n \\ |  (^)  | / \n   `.     .'   \n     `---'     \n               ",
            "             * \n     .---.     \n   .'     `.   \n / |  (^)  | \\ \n   `.     .'   \n     `---'     ",
            "     .---.   * \n   .'     `.   \n / |  (^)  | \\ \n   `.     .'   \n     `---'     \n               ",
            " *             \n     .---.     \n   .'     `.   \n \\ |  (^)  | / \n   `.     .'   \n     `---'     ",
        ],
        ("aftey", Mood::Failed) => &[
            "               \n     .---.     \n   .'     `.   \n   |  (x)  |   \n   `.     .'   \n     `---'     ",
        ],
        ("aftey", Mood::Sleep) => &[
            "             z \n     .---.   z \n   .'     `.   \n   |  (-)  |   \n   `.     .'   \n     `---'     ",
            "              z\n     .---.     \n   .'     `.   \n   |  (-)  |   \n   `.     .'   \n     `---'     ",
        ],
        // the cat (and anything unknown): blush cheeks, > w <, ( u u ) paws
        (_, Mood::Working) => &[
            "  /\\_/\\     \n (=o.o=)~   \n  > w <     \n ( n u )[__]",
            "  /\\_/\\     \n (=o.o=)~   \n  > w <     \n ( u n )[__]",
        ],
        (_, Mood::Needs) => &[
            "  /\\_/\\  ?  \n (=O.O=)~   \n  > w <     \n ( u u )    ",
            "  /\\_/\\   ? \n (=O.O=)~   \n  > w <     \n ( u u )    ",
        ],
        (_, Mood::Done) => &[
            "\\ /\\_/\\ /   \n (=^o^=)~   \n  > w <     \n ( u u )    ",
            " \\/\\_/\\/    \n (=^o^=)~   \n  > w <     \n ( u u )    ",
        ],
        (_, Mood::Dance) => &[
            "\\ /\\_/\\  *  \n (=^o^=)~   \n  > w <     \n ( u u )    ",
            "   /\\_/\\ /  \n  (=^o^=)~  \n   > w <    \n  ( u u )   ",
            "  /\\_/\\     \n (=^o^=)~ * \n  > w <     \n (u   u)    ",
            "  /\\_/\\  *  \n (=^o^=)~   \n  > w <     \n ( u u )    ",
        ],
        (_, Mood::Failed) => &[
            "  /\\_/\\     \n (=;.;=)~   \n  > ~ <     \n ( u u )    ",
        ],
        (_, Mood::Sleep) => &[
            "  /\\_/\\  z  \n (=-.-=)~ z \n  > w <     \n ( u u )    ",
            "  /\\_/\\   z \n (=-.-=)~   \n  > w <     \n ( u u )    ",
        ],
        _ => &[
            "  /\\_/\\     \n (=o.o=)~   \n  > w <     \n ( u u )    ",
            "  /\\_/\\     \n (=-.-=)~   \n  > w <     \n ( u u )    ",
        ],
    }
}

/// A piece of the bubble: a dot in this colour (none: plain), then the text
type Said = (Option<Rgb>, String);

/// What the bubble says: what's waiting by name, in priority order (`items`
/// is sorted), each with a dot in its colour; work in flight when nothing
/// waits. Names and counts only.
fn bubble(items: &[Waiting], jobs: &[Job], quiet: bool) -> Vec<Said> {
    if quiet {
        return vec![(None, "quiet".into())];
    }
    let running: Vec<&str> = jobs.iter().filter(|j| j.state == "running").map(|j| j.name.as_str()).collect();
    match items {
        [] => {}
        [one] => {
            let mut text = format!("{} {}", cut(&one.name, NAME), one.word());
            if !running.is_empty() {
                text += &format!(". {} still running", running.len());
            }
            return vec![(Some(one.colour), text)];
        }
        [a, b, rest @ ..] => {
            let mut out = vec![(Some(a.colour), cut(&a.name, NAME)), (Some(b.colour), cut(&b.name, NAME))];
            if !rest.is_empty() {
                out.push((None, format!("+{}", rest.len())));
            }
            return out;
        }
    }
    let text = match running.as_slice() {
        [] => "all quiet".to_string(),
        [one] => format!("{one} running"),
        many => format!("{} jobs running", many.len()),
    };
    vec![(None, text)]
}

/// The list that opens on hover: one row per thing waiting (dot colour,
/// name, what, how long ago)
fn rows_of(items: &[Waiting]) -> Vec<(Rgb, String, String, String)> {
    items.iter().map(|w| (w.colour, cut(&w.name, NAME), w.word().to_string(), ago(w.at))).collect()
}

/// A party as it is drawn: who is in it, what each is doing, and what the
/// bubble says
pub(crate) struct Party {
    say: Vec<Said>,
    /// the list that opens on hover (empty: closed)
    list: Vec<(Rgb, String, String, String)>,
    /// (species, mood, moving, draining, its job's id: none for a pet with no job)
    pets: Vec<(&'static str, Mood, bool, bool, String)>,
    /// which frame each pet is on
    steps: Vec<usize>,
    /// jobs beyond the cap: the `+N` badge
    extra: usize,
}

impl Party {
    /// One pet per job, the main pet alone when there are none, `clock`
    /// seconds into their moves
    pub(crate) fn of(main: &str, jobs: &[Job], items: &[Waiting], quiet: bool, clock: f64) -> Party {
        let order = party_order(main);
        let shown = jobs.len().clamp(1, CAP);
        let mut pets = Vec::new();
        for i in 0..shown {
            let (mood, moves, drains) = if quiet {
                (Mood::Sleep, true, false)
            } else if jobs.is_empty() {
                (Mood::Idle, true, false)
            } else {
                (jobs[i].mood(), jobs[i].moves(), jobs[i].finished())
            };
            pets.push((order[i % order.len()], mood, moves, drains, jobs.get(i).map(|j| j.id.clone()).unwrap_or_default()));
        }
        // each pet steps through its frames at its own tempo; one that has settled holds its first
        let steps = pets.iter().map(|(_, m, moves, ..)| if *moves { (clock / m.tempo()) as usize } else { 0 }).collect();
        Party { say: bubble(items, jobs, quiet), list: Vec::new(), pets, steps, extra: jobs.len().saturating_sub(CAP) }
    }

    /// What tells one drawing of it from the next
    pub(crate) fn key(&self) -> String {
        format!("{:?}|{:?}|{:?}|{:?}|{}", self.say, self.list, self.pets, self.steps, self.extra)
    }

    /// Its picture at scale `d`: the bubble, the pets side by side, the
    /// ground they stand on, and the list when it's open (above in a bottom
    /// corner, under the ground in a top one, so the pets stay put). `drained` (0..4): how far a finished pet's
    /// colour has gone under a resting cursor. Also where each pet stands:
    /// from, to (px from the picture's left) and its job.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write(&self, ty: &mut Type, d: f32, wall: [Rgb; 2], drained: u8, right: bool, bottom: bool) -> (Written, Vec<(f32, f32, String)>) {
        let px = 15.0 * d;
        let line_h = 18.0 * d;
        let mut lines: Vec<Line> = Vec::new();
        if bottom {
            lines.extend(self.list_lines(d));
        }
        let badge = if self.extra > 0 { format!("  +{}", self.extra) } else { String::new() };
        let mut said = vec![Run::new("(", WHITE, 0.92)];
        for (i, (dot, text)) in self.say.iter().enumerate() {
            if i > 0 {
                said.push(Run::new(" ", WHITE, 0.92));
            }
            if let Some(c) = dot {
                said.push(Run::new("• ", *c, 1.0).glow(*c, 0.8));
            }
            said.push(Run::new(text.clone(), WHITE, 0.92));
        }
        said.push(Run::new(format!("){badge}"), WHITE, 0.92));
        lines.push(Line { px: 13.0 * d, h: line_h, gap: 2.0 * d, bold: false, runs: said });
        let rows: Vec<Vec<&str>> = self
            .pets
            .iter()
            .zip(&self.steps)
            .map(|((species, mood, ..), step)| {
                let sheet = frames(species, *mood);
                sheet[step % sheet.len()].lines().collect()
            })
            .collect();
        // they stand on the same ground: a shorter pet has empty rows above it
        let tall = rows.iter().map(Vec::len).max().unwrap_or(0);
        for r in 0..tall {
            let mut runs = Vec::new();
            for (i, pet_rows) in rows.iter().enumerate() {
                if i > 0 {
                    runs.push(Run::new("  ", wall[0], 1.0));
                }
                let (species, mood, _, drains, _) = &self.pets[i];
                // under a resting cursor a finished pet's colour drains into the wallpaper's
                let colour = if *drains { mix(mood.colour(wall[0]), wall[0], drained as f32 / 4.0) } else { mood.colour(wall[0]) };
                let above = tall - pet_rows.len();
                let text = if r >= above { pet_rows[r - above].to_string() } else { " ".repeat(pet_rows.first().map_or(0, |row| row.len())) };
                runs.push(Run::new(text, colour, 0.95).glow(colour, glow_of(species)));
            }
            lines.push(Line { px, h: line_h, gap: 0.0, bold: false, runs });
        }
        let ground: String = std::iter::repeat(". ").take(24).collect();
        lines.push(Line { px: 11.0 * d, h: 13.0 * d, gap: if bottom || self.list.is_empty() { 0.0 } else { 6.0 * d }, bold: false, runs: vec![Run::new(ground, wall[1], 0.5)] });
        if !bottom {
            lines.extend(self.list_lines(d));
        }
        let written = ty.write(&lines, 6.0 * d, right);

        // every character is as wide: a pet's place follows from its columns
        let cell = ty.cell(px, false);
        let widths: Vec<f32> = rows.iter().map(|r| r.first().map_or(0, |row| row.len()) as f32 * cell).collect();
        let line: f32 = widths.iter().sum::<f32>() + 2.0 * cell * widths.len().saturating_sub(1) as f32;
        let mut x = if right { written.w - line } else { 0.0 };
        let mut spans = Vec::new();
        for (w, pet) in widths.iter().zip(&self.pets) {
            spans.push((x, x + w, pet.4.clone()));
            x += w + 2.0 * cell;
        }
        (written, spans)
    }
}

impl Party {
    /// Open the list (on hover): one row per thing waiting
    pub(crate) fn with_list(mut self, items: &[Waiting]) -> Party {
        self.list = rows_of(items);
        self
    }

    /// The list's lines, padded into columns
    fn list_lines(&self, d: f32) -> Vec<Line> {
        let name_w = self.list.iter().map(|r| r.1.chars().count()).max().unwrap_or(0);
        let what_w = self.list.iter().map(|r| r.2.chars().count()).max().unwrap_or(0);
        let last = self.list.len().saturating_sub(1);
        self.list
            .iter()
            .enumerate()
            .map(|(i, (colour, name, what, when))| {
                let mut tail = format!("  {what:<what_w$}");
                if !when.is_empty() {
                    tail += &format!("  {when:>6}");
                }
                Line {
                    px: 12.0 * d,
                    h: 15.0 * d,
                    gap: if i == last { 6.0 * d } else { 0.0 },
                    bold: false,
                    runs: vec![Run::new("• ", *colour, 1.0).glow(*colour, 0.8), Run::new(format!("{name:<name_w$}"), WHITE, 0.92), Run::new(tail, WHITE, 0.55)],
                }
            })
            .collect()
    }
}

/// Which job a click at `x` (px from the picture's left) means: the pet it
/// is on, else the nearest pet that has a job
pub(crate) fn job_at(spans: &[(f32, f32, String)], x: f32) -> Option<String> {
    let gap = |s: &(f32, f32, String)| if x < s.0 { s.0 - x } else if x > s.1 { x - s.1 } else { 0.0 };
    spans.iter().filter(|s| !s.2.is_empty()).min_by(|a, b| gap(a).total_cmp(&gap(b))).map(|s| s.2.clone())
}

/// What a frame did
#[derive(Default)]
pub struct Step {
    /// the picture changed
    pub changed: bool,
    /// the cursor rested on the pet: these jobs (their ids) are seen
    pub seen: Vec<String>,
    /// and these apps (their sources)
    pub seen_apps: Vec<String>,
}

/// One monitor's pet party
#[derive(Default)]
pub struct Pet {
    pic: Option<Placed>,
    /// where the picture sits (px), and its size
    at: (f32, f32),
    size: (f32, f32),
    /// what the picture was made for: redrawn only when this changes
    made: String,
    /// the animation's own time: it stands still while the monitor is paused
    clock: f64,
    /// how much of it shows (show on hover fades it in and out)
    a: f32,
    /// show on hover: the cursor is in the pet's corner, and since when it came or left
    hovered: bool,
    in_since: Option<f64>,
    out_since: Option<f64>,
    /// since when the cursor rests on a pet with something to dismiss
    rest_since: Option<f64>,
    /// jobs seen here, until the app's own list has dropped them
    gone: Vec<String>,
    /// apps seen here (their sources), likewise
    gone_apps: Vec<String>,
    /// where each pet stands in the picture (px from its left) and its job, and the scale it was made at
    spans: Vec<(f32, f32, String)>,
    d: f32,
}

impl Pet {
    pub fn repaint(&mut self) {
        self.made.clear();
    }

    /// Showing, or about to (the cursor is in its corner)? Only then is the app asked about the jobs.
    pub fn live(&self) -> bool {
        self.a > 0.0 || self.hovered || self.in_since.is_some()
    }

    /// Is the cursor (CSS px) on the party's picture?
    fn under(&self, view: View, (x, y): (f32, f32)) -> bool {
        let (x, y, pad) = (x * view.d, y * view.d, 8.0 * view.d);
        self.pic.is_some() && x >= self.at.0 - pad && x < self.at.0 + self.size.0 + pad && y >= self.at.1 - pad && y < self.at.1 + self.size.1 + pad
    }

    /// A click at `at` (CSS px) on a party that shows: the job of the pet it
    /// landed on (None: not on the party, or no pet there has a job)
    pub fn clicked(&self, at: (f32, f32)) -> Option<String> {
        if self.a < 0.5 || self.d <= 0.0 || !self.under(View { w: 0.0, h: 0.0, d: self.d }, at) {
            return None;
        }
        job_at(&self.spans, at.0 * self.d - self.at.0)
    }

    /// Move along. `state` is the app's hover state (jobs, waiting, quiet).
    /// On a paused monitor (behind windows, or paused by you) the pet holds
    /// its pose, so the monitor is drawn again only when a job changes, not
    /// for every blink.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, t: &mut Tools, s: &Shared, view: View, state: Option<&Value>, cursor: Option<(f32, f32)>, paused: bool, now: f64, dt: f32, wall: [Rgb; 2]) -> Step {
        let cfg: &PetCfg = &s.pet;
        if !cfg.on {
            let had = self.pic.take().is_some();
            *self = Pet::default();
            return Step { changed: had, ..Step::default() };
        }
        let (jobs, list, quiet) = read_state(state);
        // always there, or only while the cursor is in its corner (the corner
        // clock's way); a job with news wakes it meanwhile
        let wake = jobs.iter().any(|j| j.wake);
        let always = cfg.show != "hover";
        if always {
            (self.hovered, self.in_since, self.out_since) = (false, None, None);
        } else {
            let inside = cursor.is_some_and(|at| layout::in_zone(view, &cfg.corner, ZONE, at) || self.under(view, at));
            if inside {
                self.out_since = None;
                if !self.hovered && now - *self.in_since.get_or_insert(now) >= SHOW_AFTER {
                    (self.hovered, self.in_since) = (true, None);
                }
            } else {
                self.in_since = None;
                if self.hovered && now - *self.out_since.get_or_insert(now) >= HIDE_AFTER {
                    (self.hovered, self.out_since) = (false, None);
                }
            }
        }
        let want = always || self.hovered || wake;
        let mut step = Step { changed: ease(&mut self.a, if want { 1.0 } else { 0.0 }, dt, 0.6), ..Step::default() };
        if !want {
            self.rest_since = None;
            if self.a == 0.0 {
                self.pic = None; // costs nothing while hidden
                self.made.clear();
            }
            return step;
        }
        if !paused {
            self.clock = now;
        }

        self.gone.retain(|id| jobs.iter().any(|j| &j.id == id) || list.iter().any(|w| w.job() == Some(id)));
        self.gone_apps.retain(|source| list.iter().any(|w| &w.source == source));
        // what's waiting: everything not seen here yet
        let mut items: Vec<Waiting> = waiting_of(&list, &jobs, super::epoch_ms()).into_iter().filter(|w| !self.gone_apps.contains(&w.source) && w.job().is_none_or(|id| !self.gone.iter().any(|g| g == id))).collect();
        let mut jobs: Vec<Job> = jobs.into_iter().filter(|j| j.on_show() && !self.gone.contains(&j.id)).collect();
        // rest the cursor on the pet: the list opens, finished pets drain, then what's waiting is seen
        let mut drain = 0.0;
        let on_pet = self.a >= 0.9 && cursor.is_some_and(|at| self.under(view, at));
        if on_pet && items.iter().any(Waiting::dismissable) {
            drain = ((now - *self.rest_since.get_or_insert(now)) / REST).min(1.0) as f32;
            if drain >= 1.0 {
                for w in items.iter().filter(|w| w.dismissable()) {
                    match w.job() {
                        Some(id) => step.seen.push(id.to_string()),
                        None => step.seen_apps.push(w.source.clone()),
                    }
                }
                self.gone.extend(step.seen.iter().cloned());
                self.gone_apps.extend(step.seen_apps.iter().cloned());
                jobs.retain(|j| !j.finished());
                items.retain(|w| !w.dismissable());
                (self.rest_since, drain) = (None, 0.0);
            }
        } else {
            self.rest_since = None;
        }

        let mut party = Party::of(&cfg.pet, &jobs, &items, quiet, self.clock);
        if on_pet && !items.is_empty() {
            party = party.with_list(&items);
        }
        let drained = (drain * 4.0) as u8;
        let key = format!("{}|{}|{}|{}|{}", cfg.pet, cfg.corner, party.key(), view.d, drained);
        if key == self.made && self.pic.is_some() {
            return step;
        }
        self.made = key;
        step.changed = true;

        let (right, bottom) = layout::sides(&cfg.corner);
        let (written, spans) = party.write(t.ty, view.d, wall, drained, right, bottom);
        self.size = (written.w, written.h);
        (self.spans, self.d) = (spans, view.d);
        self.pic = Some(Placed::new(t, written));
        self.at = layout::place(view, &cfg.corner, self.size.0, self.size.1, (EDGE_X, EDGE_TOP, EDGE_BOTTOM));
        step
    }

    pub fn items<'a>(&'a self, items: &mut Vec<Item<'a>>) {
        if let (Some(pic), true) = (&self.pic, self.a > 0.0) {
            items.push(pic.item(self.at.0, self.at.1, self.a));
        }
    }
}

/// The jobs, what's waiting and the quiet flag out of the app's hover state
fn read_state(state: Option<&Value>) -> (Vec<Job>, Vec<Waiting>, bool) {
    let Some(state) = state else { return (Vec::new(), Vec::new(), false) };
    let jobs = state["jobs"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|j| {
                    Some(Job {
                        id: j["id"].as_str().unwrap_or("").to_string(),
                        name: j["name"].as_str()?.to_string(),
                        state: j["state"].as_str()?.to_string(),
                        secs: j["secs"].as_u64().unwrap_or(0),
                        ran: j["ran"].as_u64().unwrap_or(0),
                        wake: j["wake"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let list = state["list"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|w| {
                    Some(Waiting {
                        source: w["source"].as_str()?.to_string(),
                        name: w["name"].as_str()?.to_string(),
                        colour: hex(w["colour"].as_str().unwrap_or("")).unwrap_or(WHITE),
                        kind: w["kind"].as_str().unwrap_or("").to_string(),
                        at: w["at"].as_f64().unwrap_or(0.0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (jobs, list, state["quiet"].as_bool().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(name: &str, state: &str, secs: u64, ran: u64) -> Job {
        Job { id: name.into(), name: name.into(), state: state.into(), secs, ran, wake: false }
    }

    #[test]
    fn every_frame_is_pure_ascii_in_a_fixed_grid() {
        for species in SPECIES {
            for mood in [Mood::Idle, Mood::Working, Mood::Needs, Mood::Done, Mood::Dance, Mood::Failed, Mood::Sleep] {
                let sheet = frames(species, mood);
                for frame in sheet {
                    assert!(frame.is_ascii(), "{species} {mood:?} has non-ASCII: {frame:?}");
                    let widths: Vec<usize> = frame.lines().map(|l| l.len()).collect();
                    let tall = if species == "aftey" { 6 } else { 4 };
                    assert_eq!(widths.len(), tall, "{species} {mood:?} is not {tall} rows");
                    assert!(widths.iter().all(|w| *w == widths[0]), "{species} {mood:?} rows differ: {widths:?}");
                }
                // and one width for every frame of a mood: in a right-hand
                // corner a wider frame would push the pet sideways as it moves
                let wide: Vec<usize> = sheet.iter().map(|f| f.lines().next().map_or(0, |l| l.len())).collect();
                assert!(wide.iter().all(|w| *w == wide[0]), "{species} {mood:?} frames differ in width: {wide:?}");
            }
            // and one width for every mood of a species, or the pet jumps
            // sideways in a right-hand corner when its job changes state
            let wide = frames(species, Mood::Idle)[0].lines().next().unwrap().len();
            for mood in [Mood::Working, Mood::Needs, Mood::Done, Mood::Dance, Mood::Failed, Mood::Sleep] {
                for frame in frames(species, mood) {
                    assert_eq!(frame.lines().next().unwrap().len(), wide, "{species} {mood:?} is not as wide as its idle");
                }
            }
        }
    }

    #[test]
    fn the_chosen_pet_leads_and_guests_follow() {
        assert_eq!(party_order("cat"), ["cat", "duck", "blob", "robot", "aftey"]);
        assert_eq!(party_order("duck"), ["duck", "cat", "blob", "robot", "aftey"]);
        assert_eq!(party_order("nonsense"), ["cat", "duck", "blob", "robot", "aftey"]);
        assert_eq!(party_order("aftey"), ["aftey", "cat", "duck", "blob", "robot"]);
    }

    fn app(name: &str) -> Waiting {
        Waiting { source: name.to_lowercase(), name: name.into(), colour: [37.0, 211.0, 102.0], kind: String::new(), at: 0.0 }
    }
    /// The bubble's text without its dots
    fn says(items: &[Waiting], jobs: &[Job]) -> String {
        bubble(&waiting_of(items, jobs, 0.0), jobs, false).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_bubble_names_what_waits_in_priority_order() {
        let jobs = [job("build", "running", 9, 0), job("tests", "needs", 3, 0), job("deploy", "done", 1, 60)];
        assert_eq!(says(&[], &jobs), "tests deploy");
        let jobs = [job("build", "running", 9, 0), job("deploy", "done", 1, 60)];
        assert_eq!(says(&[], &jobs), "deploy finished. 1 still running");
        // an app is named too, after the jobs; never just "1 waiting"
        assert_eq!(says(&[app("WhatsApp")], &[]), "WhatsApp waiting");
        assert_eq!(says(&[app("WhatsApp"), app("Slack"), app("Gmail")], &[job("deploy", "failed", 1, 9)]), "deploy WhatsApp +2");
        // each named thing has a dot in its colour
        let said = bubble(&waiting_of(&[app("WhatsApp")], &[], 0.0), &[], false);
        assert_eq!(said[0].0, Some([37.0, 211.0, 102.0]));
        // nothing waiting: what's running, then all quiet
        assert_eq!(says(&[], &[job("build", "running", 9, 0)]), "build running");
        assert_eq!(says(&[], &[]), "all quiet");
        assert_eq!(bubble(&[app("WhatsApp")], &[], true), vec![(None, "quiet".to_string())]);
        // a job already in the app's list is named once
        let listed = Waiting { source: "job:deploy".into(), name: "deploy".into(), colour: GREEN, kind: "done".into(), at: 0.0 };
        assert_eq!(waiting_of(&[listed], &[job("deploy", "done", 1, 60)], 0.0).len(), 1);
    }

    #[test]
    fn a_click_means_the_pet_it_lands_on() {
        let jobs = [job("build", "running", 9, 0), job("tests", "needs", 3, 0)];
        let party = Party::of("cat", &jobs, &[], false, 0.0);
        let (written, spans) = party.write(&mut Type::default(), 1.0, [WHITE, WHITE], 0, false, false);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].0 == 0.0 && spans[0].1 < spans[1].0 && spans[1].1 <= written.w + 0.5, "{spans:?} in {}", written.w);
        let mid = |i: usize| (spans[i].0 + spans[i].1) / 2.0;
        assert_eq!(job_at(&spans, mid(0)).as_deref(), Some("build"));
        assert_eq!(job_at(&spans, mid(1)).as_deref(), Some("tests"));
        // between them or past the end: the nearest
        assert_eq!(job_at(&spans, spans[1].1 + 40.0).as_deref(), Some("tests"));
        // in a right-hand corner the pets end at the picture's right edge
        let (written, spans) = party.write(&mut Type::default(), 1.0, [WHITE, WHITE], 0, true, false);
        assert!((spans[1].1 - written.w).abs() < 0.5, "{spans:?} in {}", written.w);
        // a pet with no job has nothing to open
        let (_, idle) = Party::of("cat", &[], &[], false, 0.0).write(&mut Type::default(), 1.0, [WHITE, WHITE], 0, false, false);
        // the list on hover doesn't move the pets: below them in a top corner
        let (_, listed) = Party::of("cat", &jobs, &[], false, 0.0).with_list(&[app("WhatsApp")]).write(&mut Type::default(), 1.0, [WHITE, WHITE], 0, false, false);
        assert_eq!(listed, spans_left(&party));
        assert_eq!(job_at(&idle, 10.0), None);
    }

    fn spans_left(party: &Party) -> Vec<(f32, f32, String)> {
        party.write(&mut Type::default(), 1.0, [WHITE, WHITE], 0, false, false).1
    }

    #[test]
    fn a_long_finish_dances_and_a_short_one_cheers() {
        assert_eq!(job("build", "done", 1, 300).mood(), Mood::Dance);
        assert_eq!(job("build", "done", 1, 30).mood(), Mood::Done);
        // the dance is rationed: it settles after the cheer window
        assert_eq!(job("build", "done", CHEER, 300).mood(), Mood::Done);
        assert_eq!(job("build", "needs", 99, 0).mood(), Mood::Needs);
    }

    #[test]
    fn a_finished_or_failed_job_stays_a_quarter_of_an_hour() {
        // the app keeps a finished job until its light is seen, for hours
        for state in ["done", "failed"] {
            assert!(job("deploy", state, 0, 300).on_show());
            assert!(job("deploy", state, STAYS - 1, 300).on_show());
            assert!(!job("deploy", state, STAYS, 300).on_show());
            // it moves at first, then holds its pose
            assert!(job("deploy", state, CHEER - 1, 300).moves());
            assert!(!job("deploy", state, CHEER, 300).moves());
        }
        // work in flight and a job asking for you stay and move, however long
        for state in ["running", "needs"] {
            assert!(job("build", state, 7200, 0).on_show() && job("build", state, 7200, 0).moves());
        }
    }
}
