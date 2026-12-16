// AfterGlow.scr: AfterGlow as Windows' screensaver. It's a copy of AfterGlow's
// own exe (screensaver.rs makes it and sets it); run under that name the exe
// doesn't start the app, it answers Windows:
//
//   /s         the screensaver: `watch` below
//   /p <hwnd>  the little preview in Windows' screensaver settings: left black
//   /c, none   settings: opens Settings → screensaver
//   /draw      (our own) the drawing half
//
// Windows writes them as "/s", "/S", "/p 1234", "/c:1234".
//
// Windows runs a screensaver on a desktop of its own, where the only way back
// is this program ending. A build that waited there for the running AfterGlow
// froze a PC, so here everything serves one promise: IT ALWAYS ENDS.
//
//   - Two processes. The one Windows started (`watch`) draws nothing and makes
//     no window: it starts the drawing half and watches keys and the mouse.
//     The drawing half (`draw`) can hang or crash in a graphics driver; the
//     watcher then ends it, and itself, and Windows takes over.
//   - The drawing half dies with the watcher (a job object), whatever ends it.
//   - It depends on nothing: the settings are read from their file, and the
//     running AfterGlow is only asked what's waiting (`Live`). Without it,
//     there is simply nothing waiting.
//   - Nothing drawn after 10 s, or a crash: once more on the CPU, then it
//     ends. Twice in a row: it gives Windows its own setting back (`Fails`).
//   - Only Windows' own lock screen ever asks for a password. With "every
//     time" Windows locks by itself when this ends. With "after 5 min" this
//     asks Windows to lock when you're back later than that (`lock`), keeps the
//     picture up until it has, at most a few seconds, and ends either way.

#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

/// The page a launch asks Settings to open ("--page=screensaver"), if any
pub fn page_asked(args: &[String]) -> Option<String> {
    args.iter().find_map(|a| a.strip_prefix("--page=")).filter(|p| p.chars().all(|c| c.is_ascii_lowercase())).map(str::to_string)
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::*;
    use afterglow_native::cover;
    use afterglow_native::wall::{self, Msg, Status};
    use serde::{Deserialize, Serialize};
    use std::io::{BufRead, Write};
    use std::sync::mpsc::{self, Receiver, TryRecvError};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use crate::platform::SaverSetting;
    use crate::screensaver::{self, Screens};

    /// The drawing half must show its first picture within this
    const FIRST_PICTURE: Duration = Duration::from_secs(10);
    /// Input seen, and the drawing half still hasn't ended: it's ended for it
    const PATIENCE: Duration = Duration::from_millis(1500);
    /// The drawing half says "." every second: silent this long, it hangs
    const SILENT: Duration = Duration::from_millis(2500);
    /// Failed this often in a row: Windows gets its own setting back
    const MOST_FAILS: u32 = 2;

    /// Some(exit code) when this run wasn't the app's; None: start the app as usual
    pub fn main() -> Option<i32> {
        let exe = std::env::current_exe().ok()?;
        let arg = std::env::args().nth(1).unwrap_or_default().to_ascii_lowercase();
        if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("scr")) {
            // the uninstaller (windows/hooks.nsh)
            if arg == "--give-back-screensaver" {
                if let Some(dir) = folder() {
                    give_back(&dir);
                }
                return Some(0);
            }
            return None;
        }
        Some(match arg.trim_start_matches(['/', '-']) {
            "draw" => draw(),
            a if a.starts_with('s') => watch(&exe),
            a if a.starts_with('p') => 0,
            _ => {
                open_settings(&exe);
                0
            }
        })
    }

    fn identifier() -> String {
        crate::context().config().identifier.clone()
    }

    /// The settings folder
    fn folder() -> Option<PathBuf> {
        crate::logfile::folder(&identifier())
    }

    // ---- the file, and Windows' setting ----

    /// AfterGlow.scr, beside AfterGlow's exe
    pub fn path() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|e| e.with_file_name("AfterGlow.scr"))
    }

    /// AfterGlow.scr, made (again) if it isn't a copy of this exe (an update)
    pub fn make() -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let scr = path().ok_or("no folder for it")?;
        let same = match (std::fs::metadata(&exe), std::fs::metadata(&scr)) {
            // (a copy keeps the time it was last written)
            (Ok(e), Ok(s)) => e.len() == s.len() && e.modified().ok() == s.modified().ok(),
            _ => false,
        };
        if !same {
            // beside it first, then in its place: never half a file where Windows looks
            let new = scr.with_extension("new");
            std::fs::copy(&exe, &new).and_then(|_| std::fs::rename(&new, &scr)).map_err(|e| {
                let _ = std::fs::remove_file(&new);
                format!("couldn't make {}: {e}", scr.display())
            })?;
        }
        Ok(scr)
    }

    /// `make`, but a copy that's there and can't be replaced now (it's on the
    /// screen: an update or a restart while you're away) stays and does the
    /// job until `make` can renew it (screensaver.rs looks once a minute)
    pub fn make_or_keep() -> Result<PathBuf, String> {
        make().or_else(|e| match path() {
            Some(scr) if scr.exists() => {
                crate::alog!("afterglow: screensaver: AfterGlow.scr is in use ({e}): it stays until it can be renewed");
                Ok(scr)
            }
            _ => Err(e),
        })
    }

    pub fn remove() {
        if let Some(scr) = path() {
            let _ = std::fs::remove_file(scr);
        }
    }

    pub fn backup_file(dir: &Path) -> PathBuf {
        dir.join("screensaver-backup.json")
    }

    /// Is AfterGlow.scr what's set? (the path may be in its short form)
    pub fn is_ours(s: &SaverSetting) -> bool {
        s.exe.as_deref().map(str::to_ascii_lowercase).is_some_and(|e| {
            let name = e.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            name == "afterglow.scr" || (name.starts_with("afterg~") && name.ends_with(".scr"))
        })
    }

    /// Windows' setting as it was before AfterGlow. A screensaver someone has
    /// chosen since is left alone.
    pub fn give_back(dir: &Path) {
        let backup = backup_file(dir);
        if is_ours(&crate::platform::saver_setting()) {
            let before = std::fs::read_to_string(&backup).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            crate::platform::put_back_saver(&before);
        }
        let _ = std::fs::remove_file(backup);
    }

    /// How often in a row it couldn't draw (screensaver-failed.json)
    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    pub struct Fails {
        pub times: u32,
        pub why: String,
        /// Windows has its own setting back (screensaver.rs then switches it off)
        pub gave_back: bool,
    }

    impl Fails {
        fn file(dir: &Path) -> PathBuf {
            dir.join("screensaver-failed.json")
        }

        pub fn read(dir: &Path) -> Fails {
            std::fs::read_to_string(Self::file(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
        }

        pub fn clear(dir: &Path) {
            let _ = std::fs::remove_file(Self::file(dir));
        }

        /// One more. True: that's enough, give Windows its setting back
        fn add(dir: &Path, why: &str) -> bool {
            let mut f = Self::read(dir);
            f.times += 1;
            f.why = why.to_string();
            f.gave_back = f.times >= MOST_FAILS;
            let _ = std::fs::write(Self::file(dir), serde_json::to_string(&f).unwrap_or_default());
            f.gave_back
        }
    }

    /// AfterGlow's own exe, beside the .scr
    fn app_exe(scr: &Path) -> Option<PathBuf> {
        let dir = scr.parent()?;
        std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            name.ends_with(".exe") && name.starts_with("afterglow")
        })
    }

    /// Settings → screensaver, in the running AfterGlow or a new one
    fn open_settings(scr: &Path) {
        if let Some(exe) = app_exe(scr) {
            let _ = std::process::Command::new(exe).arg("--page=screensaver").spawn();
        }
    }

    // ---- /s: the watcher ----

    /// How one go of the drawing half went
    #[derive(Debug, PartialEq)]
    enum End {
        /// you're back (or Windows has gone elsewhere)
        Back,
        /// you're back, but it hung: ended for it
        Hung,
        Failed(String),
    }

    fn watch(exe: &Path) -> i32 {
        let Some(dir) = folder() else { return 0 };
        crate::logfile::join(&identifier());
        if Fails::read(&dir).gave_back {
            return 0; // AfterGlow isn't Windows' screensaver any more; Windows hasn't noticed
        }
        let started = Instant::now();
        crate::alog!("AfterGlow.scr: on");
        // the password only after some minutes: that lock is ours to ask for
        let p = crate::settings::load_from(&dir).screensaver;
        let lock_if_due = || {
            if !p.system_locks() && p.lock_due(started.elapsed()) {
                // said first: Windows may end this process as the lock comes
                crate::alog!("AfterGlow.scr: off after {} s, locking (the password after {} min)", started.elapsed().as_secs(), p.lock_after);
                if !lock(&dir) {
                    crate::alog!("AfterGlow.scr: couldn't lock");
                }
            }
        };
        let mut why = String::new();
        for cpu in [false, true] {
            // (failed on the graphics card: it goes on, on the CPU)
            let end = one_go(exe, cpu, |end| if cpu || !matches!(end, End::Failed(_)) { lock_if_due() });
            match end {
                End::Back => {
                    Fails::clear(&dir);
                    crate::alog!("AfterGlow.scr: off after {} s (you're back)", started.elapsed().as_secs());
                    return 0;
                }
                End::Hung => {
                    why = "it hung".into();
                    break;
                }
                End::Failed(w) => {
                    crate::alog!("AfterGlow.scr: {w}{}", if cpu { "" } else { ": once more, on the CPU" });
                    why = w;
                }
            }
        }
        let enough = Fails::add(&dir, &why);
        crate::alog!("AfterGlow.scr: off after {} s ({why}){}", started.elapsed().as_secs(), if enough { ": Windows gets its own setting back" } else { "" });
        if enough {
            give_back(&dir);
        }
        0
    }

    /// Lock the PC, or have the running AfterGlow do it (it's on your own
    /// desktop, where Windows certainly takes it from)
    fn lock(dir: &Path) -> bool {
        if screensaver::lock_now() {
            return true;
        }
        let Some(door) = Door::read(dir) else { return false };
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_millis(300)).timeout(Duration::from_secs(4)).build();
        let asks = Asks { key: door.key, since: None, black: false, lock: true };
        agent.post(&format!("http://127.0.0.1:{}/screensaver", door.port)).send_json(asks).is_ok() && crate::platform::session_locked()
    }

    /// Start the drawing half and watch over it until it, or you, end it.
    /// It's gone when this returns (its job object closes); `before` runs
    /// while its picture is still up.
    fn one_go(exe: &Path, cpu: bool, before: impl Fn(&End)) -> End {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let Some(job) = Job::new() else { return End::Failed("no job object".into()) };
        let mut command = Command::new(exe);
        command.arg("/draw").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        if cpu {
            command.arg("cpu");
        }
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => return End::Failed(format!("the drawing half couldn't start: {e}")),
        };
        if !job.add(child.as_raw_handle()) {
            let _ = child.kill();
            return End::Failed("the drawing half couldn't be held".into());
        }
        let (tx, rx) = mpsc::channel::<String>();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            });
        }
        let end = supervise(&rx, Instant::now());
        before(&end);
        drop(job); // ends it, at once, however stuck it is
        let _ = child.kill();
        end
    }

    /// What the drawing half says, what you do, and the clock, until one of them ends it
    fn supervise(rx: &Receiver<String>, started: Instant) -> End {
        let mut input = Input::new(started);
        let mut ready = false;
        let mut beat = started;
        let mut touched: Option<Instant> = None;
        let mut elsewhere: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_millis(25));
            loop {
                match rx.try_recv() {
                    Ok(line) if line == "ready" => (ready, beat) = (true, Instant::now()),
                    Ok(line) if line == "." => beat = Instant::now(),
                    Ok(line) if line == "woken" => return End::Back,
                    Ok(line) => return End::Failed(line.strip_prefix("failed ").unwrap_or(&line).to_string()),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) if touched.is_some() => return End::Back,
                    Err(TryRecvError::Disconnected) => return End::Failed("the drawing half crashed".into()),
                }
            }
            // the drawing half gone quiet: its hooks may still be taking the keys
            let quiet = ready && beat.elapsed() > SILENT;
            if input.look(quiet) {
                touched.get_or_insert_with(Instant::now);
            }
            if touched.is_some_and(|t| t.elapsed() > PATIENCE) {
                // (well, but didn't hear it: nothing to hold against it)
                return if ready && beat.elapsed() > SILENT { End::Hung } else { End::Back };
            }
            if !ready && started.elapsed() > FIRST_PICTURE {
                return End::Failed("nothing drawn within 10 s".into());
            }
            // Windows has put another desktop in front (the lock screen, Ctrl+Alt+Del)
            if crate::platform::own_desktop_in_front() {
                elsewhere = None;
            } else if elsewhere.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
                return End::Back;
            }
        }
    }

    /// The watcher's own eyes on the keyboard and mouse: coarser than the
    /// drawing half's (cover.rs), which decides; this is for when that one
    /// doesn't answer. A key or a button pressed, or cover::Tries.
    struct Input {
        started: Instant,
        tries: cover::Tries,
        last: Option<u32>,
    }

    impl Input {
        fn new(started: Instant) -> Input {
            pressed(); // (forget what was pressed before)
            Input { started, tries: cover::Tries::default(), last: None }
        }

        /// `quiet`: the drawing half has stopped answering. Its key hook may
        /// still be taking the keys (so `pressed` never sees them), and nobody
        /// else will end it: then any input at all is you.
        fn look(&mut self, quiet: bool) -> bool {
            let secs = self.started.elapsed().as_secs_f64();
            let down = pressed() && cover::counts(secs);
            let (last, at) = crate::platform::last_input();
            let before = self.last.replace(last);
            let any = quiet && cover::counts(secs) && before.is_some_and(|b| b != last);
            // a mouse move only counts here when it goes on (keys-only may be on)
            self.tries.look(last, at, secs, false) || down || any
        }
    }

    /// Any key or mouse button down now, or pressed since the last call
    fn pressed() -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        (1..255).filter(|&vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8001 != 0).count() > 0
    }

    /// A job object that ends its processes when it's closed, which also
    /// happens when this process ends in any way at all
    struct Job(windows::Win32::Foundation::HANDLE);

    impl Job {
        fn new() -> Option<Job> {
            use windows::Win32::System::JobObjects::*;
            unsafe {
                let job = Job(CreateJobObjectW(None, None).ok()?);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, std::mem::size_of_val(&limits) as u32).ok()?;
                Some(job)
            }
        }

        fn add(&self, process: std::os::windows::io::RawHandle) -> bool {
            unsafe { windows::Win32::System::JobObjects::AssignProcessToJobObject(self.0, windows::Win32::Foundation::HANDLE(process)).is_ok() }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }

    // ---- /draw: the drawing half ----

    /// Tell the watcher. Nobody listening any more: end at once (the job
    /// object sees to that as well).
    fn say(line: &str) {
        let mut to = std::io::stdout();
        if writeln!(to, "{line}").and_then(|_| to.flush()).is_err() {
            crate::platform::end_now();
        }
    }

    /// Say it and end at once. Not the ordinary way out: that can wait on a
    /// graphics driver.
    fn out(line: &str) -> ! {
        say(line);
        crate::platform::end_now()
    }

    fn monitors() -> Screens {
        wall::monitors().into_iter().map(|m| (m.x, m.y, m.w, m.h, m.scale as f64)).collect()
    }

    fn draw() -> i32 {
        crate::platform::real_pixels();
        // for testing the watcher: AFTERGLOW_SCR=crash|silent|deaf|hang
        let broken = std::env::var("AFTERGLOW_SCR").unwrap_or_default();
        if broken == "crash" {
            return 1;
        }
        if broken == "silent" {
            std::thread::sleep(Duration::from_secs(600));
        }
        let Some(dir) = folder() else { out("failed no settings folder") };
        crate::logfile::join(&identifier());
        let s = crate::settings::load_from(&dir);
        let p = s.screensaver.clone();
        let cpu = std::env::args().nth(2).is_some_and(|a| a == "cpu");
        let query = |wall: &str| {
            let q = screensaver::query_for(&s, wall);
            if cpu {
                let rest: Vec<&str> = q.split('&').filter(|o| !o.is_empty() && !o.starts_with("render=")).chain(["render=cpu"]).collect();
                return rest.join("&");
            }
            q
        };
        let can = |w: &str| crate::nativewall::why_not(w, &query(w)).is_none();
        let mut now = screensaver::first_wall(&s);
        if !can(&now) {
            now = crate::settings::Settings::default().wallpaper;
        }
        let live = Live::start(&dir, matches!(p.waiting.as_str(), "lanterns" | "both"));
        if p.then == "keep" {
            crate::platform::hold_screen(true);
        }

        // the way out has a thread of its own: below can wait on a graphics driver
        // (the watcher may lock the PC first: the picture stays up until it ends this)
        let stays = p.lock && !p.system_locks();
        wall::stay_when_woken(stays);
        let deaf = broken == "deaf" || broken == "hang";
        if !deaf {
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(15));
                if wall::woken() {
                    if stays {
                        say("woken");
                        std::thread::sleep(Duration::from_secs_f64(cover::STAY));
                    }
                    out("woken");
                }
            });
        }

        let started = Instant::now();
        let (mut since, mut looked) = (Instant::now(), Instant::now());
        let (mut black, mut again) = (false, 0u32);
        let mut changed: Option<Screens> = None;
        let mut screens = monitors();
        let put_up = |wall: &str, screens: &Screens, black: bool| screensaver::put_up(live.feed(), &p, wall, &query(wall), s.fps, screens, black);
        // no monitor at all (asleep, unplugged): nothing to draw yet
        let mut walls = if screens.is_empty() { None } else { Some(put_up(&now, &screens, false).unwrap_or_else(|e| out(&format!("failed {e}")))) };
        let mut said = false;
        loop {
            std::thread::sleep(Duration::from_millis(20));
            match walls.as_ref().map(|w| w.status()) {
                Some(Status::Running(card)) if !said => {
                    said = true;
                    let n = screens.len();
                    crate::alog!("AfterGlow.scr: {now} on {n} monitor(s), {}", if walls.as_ref().and_then(|w| w.drawing()).is_some_and(|d| d.renderer == wall::Renderer::Cpu) { "drawn by the CPU".to_string() } else { card });
                    say("ready");
                }
                None if !said => {
                    said = true;
                    say("ready");
                }
                Some(Status::Ended { reason, .. }) if !deaf => {
                    if reason == cover::WOKEN {
                        out("woken");
                    }
                    again += 1;
                    if again > screensaver::MOST_AGAIN {
                        out(&format!("failed {}", reason.replace(['\r', '\n'], " ")));
                    }
                    crate::alog!("AfterGlow.scr: the drawing stopped ({reason}): again");
                    walls = Some(put_up(&now, &screens, black).unwrap_or_else(|e| out(&format!("failed {e}"))));
                }
                _ => {}
            }
            if let Some(w) = &walls {
                for r in live.reactions() {
                    w.send(Msg::Reaction(r));
                }
            }
            if looked.elapsed() < Duration::from_secs(1) {
                continue;
            }
            looked = Instant::now();
            if broken == "hang" {
                std::thread::sleep(Duration::from_secs(600));
            }
            say(".");

            // monitors come and gone: new windows first, then the old ones go
            if let Some(other) = screensaver::other_monitors(&screens, monitors(), &mut changed) {
                crate::alog!("AfterGlow.scr: now {} monitor(s)", other.len());
                screens = other;
                match put_up(&now, &screens, black) {
                    Ok(new) => {
                        let _ = new.wait_ready(Duration::from_secs(3));
                        if let Some(old) = walls.replace(new) {
                            old.close();
                        }
                    }
                    Err(e) => out(&format!("failed {e}")),
                }
            }
            let Some(w) = &walls else { continue };

            // the screens off after a while (black first, for a screen that stays on)
            let dark = p.then != "keep" && started.elapsed() >= screensaver::minutes(p.then_after);
            if dark != black {
                black = dark;
                live.black(black);
                crate::alog!("AfterGlow.scr: {}", if black { "gone black" } else { "showing again" });
                screensaver::show_black(w, &p, &screens, black);
                if black {
                    crate::platform::screen_off();
                }
            }
            // (fewer frames on battery)
            w.send(Msg::Fps(if crate::platform::on_battery() { 10 } else { s.fps.max(1) }));
            // taking turns
            if !black && since.elapsed() >= screensaver::minutes(p.turn_minutes) {
                since = Instant::now();
                if let Some(next) = screensaver::next_wall(&p, &now).filter(|n| can(n)) {
                    w.send(Msg::Scene(next.clone(), screensaver::opts_of(&query(&next))));
                    now = next;
                }
            }
        }
    }

    // ---- what's waiting, from the running AfterGlow ----

    /// Where the running AfterGlow answers, and the key it wants (screensaver-live.json)
    #[derive(Serialize, Deserialize)]
    pub struct Door {
        port: u16,
        key: String,
    }

    impl Door {
        fn file(dir: &Path) -> PathBuf {
            dir.join("screensaver-live.json")
        }

        fn read(dir: &Path) -> Option<Door> {
            serde_json::from_str(&std::fs::read_to_string(Self::file(dir)).ok()?).ok()
        }

        /// The app's side, at each start: a new key, written where only this user reads
        pub fn open(dir: &Path, port: u16) -> String {
            use rand::Rng;
            let key: String = rand::thread_rng().sample_iter(&rand::distributions::Alphanumeric).take(32).map(char::from).collect();
            let _ = std::fs::write(Self::file(dir), serde_json::to_string(&Door { port, key: key.clone() }).unwrap_or_default());
            key
        }
    }

    /// What AfterGlow.scr sends (endpoint.rs `POST /screensaver`)
    #[derive(Serialize, Deserialize)]
    pub struct Asks {
        pub key: String,
        /// the last reaction it has had (None: it has only just started)
        pub since: Option<u64>,
        pub black: bool,
        /// lock the PC (Windows wouldn't take it from AfterGlow.scr)
        #[serde(default)]
        pub lock: bool,
    }

    #[derive(Deserialize, Default, Clone)]
    #[serde(default)]
    struct Said {
        seq: u64,
        reactions: Vec<serde_json::Value>,
        state: serde_json::Value,
        waiting: Vec<(String, [u8; 3])>,
        count: u32,
    }

    #[derive(Default)]
    struct Shared {
        last: Said,
        /// not shown yet
        new: Vec<serde_json::Value>,
        black: bool,
    }

    /// Asks every second on a thread of its own, so nothing here ever waits for it
    struct Live(Arc<Mutex<Shared>>);

    impl Live {
        fn start(dir: &Path, lanterns: bool) -> Live {
            let shared = Arc::new(Mutex::new(Shared::default()));
            let (mine, dir) = (shared.clone(), dir.to_path_buf());
            let (tx, first) = mpsc::channel::<()>();
            std::thread::spawn(move || {
                let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_millis(300)).timeout(Duration::from_secs(2)).build();
                let mut since = None;
                loop {
                    // (read each time: AfterGlow may start, or start again, meanwhile)
                    let door = Door::read(&dir);
                    let black = mine.lock().unwrap_or_else(|p| p.into_inner()).black;
                    let said = door.and_then(|d| agent.post(&format!("http://127.0.0.1:{}/screensaver", d.port)).send_json(Asks { key: d.key, since, black, lock: false }).ok()).and_then(|r| r.into_json::<Said>().ok());
                    if let Some(said) = said {
                        // its first answer (it may have started after this did): the apps waiting
                        let new = since.is_none() && lanterns;
                        since = Some(said.seq);
                        let mut s = mine.lock().unwrap_or_else(|p| p.into_inner());
                        s.new.extend(said.reactions.iter().cloned());
                        if new {
                            let items: Vec<_> = said.waiting.iter().map(|(source, colour)| serde_json::json!({ "source": source, "colour": colour })).collect();
                            s.new.push(serde_json::json!({ "type": "lanterns", "items": items }));
                        }
                        s.last = said;
                    } else {
                        since = None;
                    }
                    let _ = tx.send(());
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
            // what's waiting from the first picture on, if it answers quickly
            let _ = first.recv_timeout(Duration::from_millis(700));
            Live(shared)
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
            self.0.lock().unwrap_or_else(|p| p.into_inner())
        }

        fn feed(&self) -> screensaver::Feed {
            let state = self.0.clone();
            let last = self.lock().last.clone();
            screensaver::Feed { state: Box::new(move || state.lock().unwrap_or_else(|p| p.into_inner()).last.state.clone()), waiting: last.waiting, count: last.count }
        }

        fn reactions(&self) -> Vec<afterglow_native::apps::Reaction> {
            std::mem::take(&mut self.lock().new).iter().filter_map(crate::nativewall::parse_reaction).collect()
        }

        fn black(&self, black: bool) {
            self.lock().black = black;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn set(exe: &str) -> SaverSetting {
            SaverSetting { exe: Some(exe.into()), ..Default::default() }
        }

        #[test]
        fn ours_is_known_by_its_name_long_or_short() {
            assert!(is_ours(&set(r"C:\Users\Jo Bo\AppData\Local\AfterGlow\AfterGlow.scr")));
            assert!(is_ours(&set(r"C:\Users\JOBO~1\AppData\Local\AFTERG~1\AFTERG~1.SCR")));
            assert!(!is_ours(&set(r"C:\Windows\System32\Mystify.scr")));
            // another program that happens to live in our folder
            assert!(!is_ours(&set(r"C:\AFTERG~1\other.scr")));
            assert!(!is_ours(&SaverSetting::default()));
        }

        #[test]
        fn two_failures_in_a_row_give_it_back() {
            let dir = std::env::temp_dir().join(format!("afterglow-fails-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            assert_eq!(Fails::read(&dir), Fails::default());
            assert!(!Fails::add(&dir, "crashed"));
            // a good go in between starts the count again
            Fails::clear(&dir);
            assert!(!Fails::add(&dir, "crashed"));
            assert!(Fails::add(&dir, "hung"));
            assert_eq!(Fails::read(&dir), Fails { times: 2, why: "hung".into(), gave_back: true });
            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn the_drawing_halfs_words_end_it() {
            let says = |lines: &[&str]| {
                let (tx, rx) = mpsc::channel();
                for l in lines {
                    tx.send(l.to_string()).unwrap();
                }
                drop(tx);
                supervise(&rx, Instant::now())
            };
            assert_eq!(says(&["ready", "woken"]), End::Back);
            assert_eq!(says(&["woken"]), End::Back);
            assert_eq!(says(&["failed no surface"]), End::Failed("no surface".into()));
            assert_eq!(says(&["ready"]), End::Failed("the drawing half crashed".into()));
        }

        #[test]
        fn what_the_app_says_is_understood() {
            let said: Said = serde_json::from_str(r#"{"seq":3,"reactions":[{"type":"flash"}],"state":{"list":[]},"waiting":[["slack",[224,30,90]]],"count":2}"#).unwrap();
            assert_eq!((said.seq, said.reactions.len(), said.count), (3, 1, 2));
            assert_eq!(said.waiting, vec![("slack".to_string(), [224, 30, 90])]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_asked_for_by_name_only() {
        assert_eq!(page_asked(&["afterglow.exe".into(), "--page=screensaver".into()]).as_deref(), Some("screensaver"));
        assert_eq!(page_asked(&["afterglow.exe".into()]), None);
        assert_eq!(page_asked(&["--page=../x".into()]), None);
    }
}
