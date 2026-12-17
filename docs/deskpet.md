# DeskPet — design

Status: designed and prototyped in chat (Duck, Cat, Blob, Robot; job
states; dance; multiple concurrent jobs), then built as an overlay
feature. Items marked **open** still need a call.

## The idea

A small ASCII pet living in a corner of the desktop, as an AfterGlow
overlay feature — not a wallpaper scene. It is a living readout of agent
job state: the same states jobs already report. Signals and glows
are elegant but abstract; a pet gives them a face. "Your agent needs you"
is a notification; your cat looking up from its nap is a relationship.

Because it lives in the overlay layer (hover corners, corner clock,
cards), it works over every wallpaper and does not add to the
dual GPU/CPU renderer cost per scene. The state machine already exists:
jobs give working / needs-you / done / failed, signals give waiting
counts, quiet hours and battery state are already tracked. DeskPet is a
new renderer for state AfterGlow already has.

## Pets

- V1 species from the prototype: **Duck, Cat, Blob, Robot**. User picks
  one main pet (and, later, a name). Default species: **open**
  (Cat is the current default: it was the one asked to be made cuter,
  which suggests Cat is what people will choose).
- **Pure ASCII only.** The first cute-cat pass used fancy Unicode
  (blush, omega mouth, hearts) and characters rendered at different
  widths, so the grid wobbled. Every frame is plain ASCII, each line
  padded to the same length before drawing. Same reason AfterGlow turns
  ligatures off on character grids.
- Cuteness the ASCII way, e.g. the cat:

  ```
   /\_/\
  (=o.o=)
   > w <
  ( u u )
  ```

  Blush cheeks `(=o.o=)`, `> w <` mouth, `( u u )` paws, tail curl.
  Possible further cuteness (**open**): whiskers, a bow, a tiny fang.

- Frame sheets: a few lines of text per frame — blink / breathe /
  typing cycles per state. Adding a species should be an afternoon,
  not a project.

## Behaviour: pets are linked to jobs

Jobs are the pet's heartbeat, using the states jobs report:

- **Job starts** -> pet wakes up and starts typing
- **Job needs you** -> pet looks up, `?` appears, bubble names the job
- **Job done** -> brief celebration, then back to idle
- **Job failed** -> droops for a few seconds
- **No jobs** -> idle, blinking, occasionally grooming / looking around
- **Quiet hours** -> pet sleeps, no matter what

Jobs are not the only input: waiting messages and calendar can nudge
the pet (ears perk, the bubble names them), under a strict priority
so it never looks confused:

**needs-you > failed > done > working > waiting > idle**, with sleep
winning only during quiet hours. One clear mood at a time.

Speech bubbles only ever show job and app names, states, and counts —
never message or prompt content. Same privacy rule as the rest of
AfterGlow.

The bubble names what's waiting rather than counting it (picked as C from
`docs/ideas/pet-bubble-mockup.html`, 2026-12-13), each name with a dot in
its colour: "WhatsApp waiting", "deploy finished", or the first two and
"+N". Rest the cursor on the pet and a list of everything waiting opens
beside it (above it in a bottom corner, under it in a top one, so the
pets don't move), with how long ago. Hovering only looks: it never marks anything seen
(owner, 2026-12-14: people hover to check on running work, so dismissing
there was wrong). Things are seen on the edge, in the waiting list, or
when a finished pet's 15 minutes are up.

## Dance

A four-frame dance loop at a faster tempo than other states, with
sparkle notes. Each species dances differently: Blob squash-and-stretch
bounce, Robot arm wave, Duck flaps, Cat paws up.

Ration it — a pet that dances at everything is Clippy. Earned moments:

- Job done after a long run -> full dance break
- Milestones: 10th finished job today, inbox zero, first green build
  after a failure
- Cursor rests in the pet's corner (existing hover-corner detection)
- Later: an `afterglow_pet` MCP tool so an agent can trigger a wave or
  dance when it ships something — rate-limited, or every agent will
  dance constantly

## Multiple jobs running

Decided after playing the side-by-side prototype: **the party grows** — a guest pet per extra job.

- The main pet is always there and takes the first job.
- Each extra concurrent job brings a guest pet (2nd job: Duck joins and
  types; 3rd: Blob). When a job ends, its pet celebrates, waves, leaves.
  The screen edge becomes a readout of work in flight — count pets from
  across the room.
- Each pet mirrors its own job: one typing, one looking up with `?`,
  one drooping. No single mood represents everything.
- The bubble follows priority, not recency: needs you, failed, finished,
  then apps. Two things: both named with their dots. One finishes while
  others run: "build finished. 2 still running."
- Cap the party at 3–4 pets; beyond that, a `+2` badge on the last pet.

Details to decide in the real version:

- **Guest assignment:** fixed order (Cat -> Duck -> Blob -> Robot), or
  remembered per agent (Claude always brings the Duck, Cursor the Cat).
  Preference: per-agent memory — you learn whose pet is whose.
- **Celebration queue:** simultaneous finishes can all dance, but bubble
  messages queue briefly instead of overwriting each other.
- **Needs-you is sticky:** a pet asking for you stays looking up until
  its job state changes; it is never celebrated over.
- **Stale jobs:** a job silent without ending -> its pet naps next to
  its keyboard. A useful signal disguised as cuteness.

Alternative considered: one pet juggling everything (faster typing,
stacked keyboards, queued bubbles). Calmer, but loses the at-a-glance
count of concurrent work.

No new plumbing needed either way: AfterGlow jobs already carry IDs and
states; the job endpoint already carries them.

## Placement and calm rules

- One corner, user's choice; bottom corner by default, clear of the
  taskbar like the existing corner marks. Per-monitor choice in v1 or
  later: **open**.
- The pet is one of the things a corner holds (Settings → corners, with
  the clock, now playing, the waiting list and the actions): put it in a
  corner and it's on, take it out and it's off, and putting it where
  something else is swaps the two. Its options (which pet, always or on
  hover) are listed there.
- A finished or failed job keeps its pet for 15 minutes, or until it is
  seen elsewhere (its light on the edge, the waiting list). Resting on the
  pet only opens the list. It moves for the first few seconds, then holds its pose. After
  the 15 minutes the pet leaves and the job still counts as waiting.
- Show: always, or only while the cursor is in the pet's corner (it comes
  after half a second and goes a second after the cursor leaves, like the
  corner clock).
- Aftey: a fifth pet, a glowing orb, six rows tall where the others are
  four (the others stand beside it on the same ground). It floats with a halo of specks that
  breathes, its middle says how things are (a spinner while working, !
  when a job needs you, ^ done, x failed), and it comes down to the
  ground to sleep or fail.
- On a paused monitor (behind windows, or paused by you) the pet holds its
  pose: it is drawn again only when a job changes.
- **The pet as a kind of edge** (ideas from Dot Buddy). How a job tells
  you while windows hide the desktop is one choice, Settings → jobs: the
  edge glow, the desk pet, or both. With the pet, a job no longer lights
  the edge; the pet steps out of the wallpaper instead, above your
  windows, in its own corner of the monitor the cursor is on, in a dark
  box so it reads over anything:
  - **needs you:** 45 seconds after the question, for 10 seconds; again
    every 90 seconds, three times at most for one question, then it gives
    up. It goes back in as soon as the question is answered.
  - **failed:** once, and it stays half a minute.
  - **done:** once, a quick celebration (5 seconds), and it leaves.
  - **running:** nothing. The pet on the wallpaper types; nothing shows
    above your windows.

  Not while that job's own window is in front (you're looking at it),
  over a fullscreen app, while AfterGlow is paused by hand or quiet, in Do
  Not Disturb (with its switch on), while OLED care rests the screen, or
  while nobody is at the computer; news from meanwhile steps out when
  you're back (an end only within a quarter of an hour). Where the
  desktop shows in its corner the pet is in plain view on the wallpaper,
  so it stays there; a pet set to show on hover shows itself for the same
  news, for as long. The choice starts as the pet when it's in a corner,
  else the edge. Choosing the pet puts it in a free corner; taking it out
  of its corner hands jobs back to the edge. The same on Windows and
  macOS; on a Mac it goes at once when you swipe to an app's full screen.
- **Click a pet** (on the desktop, or when it has stepped out) and its
  job's window comes forward, un-minimised; a question or a finished job
  then counts as seen. AfterGlow learns the window from the job's first
  reports: which process sent them, then up through its parents to the
  terminal or editor (a shell inside Windows Terminal is found through
  the terminal window that holds it). The window comes forward, not the
  tab inside it. If Windows keeps a window back, its taskbar button
  flashes instead. On a Mac the app comes forward, with whichever of its
  windows was last in front: telling its windows apart needs a permission.
  A job inside tmux has no window there (tmux's server belongs to no app).
- Alive but calm: occasional idle animation, reacts to cursor resting
  nearby, respects quiet mode by actually going quiet. The "no flash
  bang" rule applies double. Animation budget matters for battery.
- Clippy syndrome is the main risk: delightful at a glance, invisible
  the rest of the time. That is the bar for every behaviour above.

## Scope guardrails

- Ship 3–4 pets and a name field. Accessories (species -> colours ->
  hats -> moods) are a rabbit hole; if they come, earn them with
  finished jobs — a retention mechanic disguised as a hat.
- DeskPet is the demo that sells job signals: nobody shares a
  screenshot of a glow; everybody shares their cat celebrating a
  finished build.

## Open questions

1. Default species: Duck or Cat?
2. Cat cuteness: whiskers, bow, tiny fang — how far?
3. Guest assignment: fixed order or per-agent memory?
4. Per-monitor corner choice in v1, or single corner first?

Decided: growing party over one pet juggling.
