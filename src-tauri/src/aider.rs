// Aider as a job (jobs.rs), through its notification command (agents.rs has
// what the connectors share).
//
// Aider has no hooks. It can run one command each time it has finished
// answering and waits for you. "connect" sets that in ~/.aider.conf.yml
// (three lines of our own at its end; the rest is never rewritten); the
// command tells the endpoint (POST /hook/aider) which folder Aider is in.
//
// So an Aider job only ever says "done": there's no running state, nothing
// to measure "took at least 30 s" by, and a yes/no question looks the same
// as a finished answer. It lights up once and stays until it's seen.
//
// Aider waits for the command, which takes a moment (up to 2 s when
// AfterGlow isn't running). A config file in a project's own folder may
// set its own notifications and win over this one.

use std::fs;
use std::io::Read;
use std::path::PathBuf;

use crate::agents::{self, Heard};
use crate::claude::Status;
use crate::jobs::Report;

pub const NAME: &str = "Aider";
pub const ABOUT: &str = "Adds its notification command to ~/.aider.conf.yml. Aider only says when it has finished and waits for you: no running or failed state, and every answer counts as done.";
pub const THEN: &str = "Start Aider again: it reads its settings when it starts.";
const FILE: &str = ".aider.conf.yml";
const COMMENT: &str = "# AfterGlow: lights up when Aider has finished and waits for you (Settings > jobs)";
const SWITCH: &str = "notifications: true";
const KEY: &str = "notifications-command:";
/// The most of a body that is read
const MAX: u64 = 4096;

/// The command Aider runs (through cmd on Windows, sh elsewhere): the folder
/// it's in, as a form field
fn command() -> String {
    let to = format!("http://{}", agents::mark("aider"));
    if cfg!(windows) {
        format!(r#"curl.exe -s -m 2 -o NUL --data-urlencode "dir=%CD%" {to}"#)
    } else {
        format!(r#"curl -s -m 2 -o /dev/null --data-urlencode "dir=$PWD" {to}"#)
    }
}

/// "dir=C%3A%5CUsers%5Cme%5Csite" as text
fn unescape(form: &str) -> String {
    let bytes = form.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len() && hex(bytes[i + 1]).is_some() && hex(bytes[i + 2]).is_some() => {
                out.push((hex(bytes[i + 1]).unwrap() * 16 + hex(bytes[i + 2]).unwrap()) as u8);
                i += 2;
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn hear(body: &mut dyn Read) -> Result<Heard, String> {
    let mut form = String::new();
    body.take(MAX).read_to_string(&mut form).map_err(|e| e.to_string())?;
    let dir = form.split('&').find_map(|field| field.strip_prefix("dir=")).map(unescape).unwrap_or_default();
    // Aider has no session id: one job per folder. The whole path as a
    // number comes first, so two folders never share a job and a name with
    // no ASCII letters ("проект") still has an id.
    let name = agents::folder(dir.trim());
    let session = if name.is_empty() { "here".to_string() } else { format!("{:08x}-{name}", path_number(dir.trim())) };
    Ok(Heard { session, cwd: dir.trim().to_string(), report: Some(Report::Done) })
}

/// A folder's path as a short number (FNV-1a), the same every time
fn path_number(path: &str) -> u32 {
    path.bytes().fold(0x811c_9dc5u32, |n, b| (n ^ b as u32).wrapping_mul(0x0100_0193))
}

fn file() -> Option<PathBuf> {
    Some(agents::home()?.join(FILE))
}

/// Is this line of the file (not a comment, not indented) a setting named `key`?
fn sets(line: &str, key: &str) -> bool {
    line.starts_with(key)
}

/// Only the line we write, whole: a command of the user's own that also
/// runs ours (what `with` suggests) is theirs, and is never taken out.
fn is_ours(line: &str) -> bool {
    line.trim_end() == format!("{KEY} '{}'", command())
}

fn connected(text: &str) -> bool {
    text.lines().any(is_ours)
}

/// The file without our three lines
fn without(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let bare = |i: usize| lines[i].trim_end_matches(['\r', '\n']);
    let mut out = String::new();
    for i in 0..lines.len() {
        // our switch is the one between our comment and our command
        let our_switch = bare(i) == SWITCH && ((i > 0 && bare(i - 1) == COMMENT) || (i + 1 < lines.len() && is_ours(bare(i + 1))));
        if bare(i) == COMMENT || is_ours(bare(i)) || our_switch {
            continue;
        }
        out.push_str(lines[i]);
    }
    out
}

/// The file with our three lines at its end. Not when it has notification
/// settings of its own: a key can only be there once.
fn with(text: &str) -> Result<String, String> {
    let mut text = without(text);
    if text.lines().any(|l| sets(l, KEY) || sets(l, "notifications:") || sets(l, "notifications_command:")) {
        return Err(format!("your {FILE} has notification settings of its own, so it was left alone. To use both, make its command also run: {}", command()));
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(end);
    }
    // (single quotes: YAML takes what's inside as it is)
    text.push_str(&format!("{COMMENT}{end}{SWITCH}{end}{KEY} '{}'{end}", command()));
    Ok(text)
}

/// Is a program of this name somewhere on the PATH?
fn on_path(name: &str) -> bool {
    let names = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd"), format!("{name}.bat")] } else { vec![name.to_string()] };
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| names.iter().any(|n| dir.join(n).is_file())))
}

pub fn status() -> Status {
    let Some(file) = file() else { return Status::Missing };
    match fs::read_to_string(&file) {
        Ok(text) if connected(&text) => Status::On,
        Ok(_) => Status::Off,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if on_path("aider") { Status::Off } else { Status::Missing }
        }
        Err(_) => Status::Unreadable,
    }
}

pub fn connect(on: bool) -> Result<(), String> {
    connect_in(&file().ok_or("no home folder")?, on)
}

fn connect_in(file: &std::path::Path, on: bool) -> Result<(), String> {
    agents::change_file(
        file,
        on,
        &agents::Edit {
            with: &with,
            without: &without,
            connected: &connected,
            // (our lines start on a new line: one may have been added at the end)
            same: &|a, b| a.trim_end() == b.trim_end(),
            // (a file that connecting made is taken away again)
            nothing: &|text| text.trim().is_empty(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_arrives_as_a_form_field() {
        let h = hear(&mut "dir=C%3A%5CUsers%5Cme%5CProjects%5Cmy+site%0D%0A".as_bytes()).unwrap();
        assert_eq!((h.cwd.as_str(), h.report), (r"C:\Users\me\Projects\my site", Some(Report::Done)));
        assert!(h.session.ends_with("-my site"), "{}", h.session);
        let id = agents::job_id("aider", &h.session).unwrap();
        assert!(id.starts_with("aider-") && id.ends_with("-mysite") && crate::jobs::valid_id(&id), "{id}");
        // "mysite" beside it is another job
        let other = hear(&mut "dir=C%3A%5CUsers%5Cme%5CProjects%5Cmysite".as_bytes()).unwrap();
        assert_ne!(agents::job_id("aider", &other.session), Some(id));
        // a name with no ASCII letters still has an id
        let h = hear(&mut "dir=%2Fhome%2Fme%2F%D0%BF%D1%80%D0%BE%D0%B5%D0%BA%D1%82".as_bytes()).unwrap();
        assert!(h.session.ends_with("-проект"), "{}", h.session);
        assert!(agents::job_id("aider", &h.session).is_some());
        // no folder told: still a job
        let h = hear(&mut "".as_bytes()).unwrap();
        assert_eq!((h.session.as_str(), h.report), ("here", Some(Report::Done)));
        assert_eq!(unescape("100%25+a%2"), "100% a%2");
    }

    #[test]
    fn our_lines_come_and_go_and_the_rest_stays_as_it_was() {
        let theirs = "# my settings\r\nmodel: sonnet\r\ndark-mode: true";
        let on = with(theirs).unwrap();
        assert!(connected(&on) && !connected(theirs));
        assert!(on.starts_with("# my settings\r\nmodel: sonnet\r\ndark-mode: true\r\n# AfterGlow"));
        assert!(on.ends_with("/hook/aider'\r\n"));
        assert_eq!(with(&on).unwrap(), on); // twice is once
        assert_eq!(without(&on), "# my settings\r\nmodel: sonnet\r\ndark-mode: true\r\n");
        assert_eq!(without(&with("").unwrap()), "");
        // the command is one YAML string: no single quote inside it
        assert!(!command().contains('\''));
    }

    #[test]
    fn notification_settings_of_their_own_are_left_alone() {
        assert!(with("notifications: true\n").is_err());
        assert!(with("model: x\nnotifications-command: say done\n").is_err());
        // a commented or nested one doesn't count
        assert!(with("# notifications: true\nalias:\n  notifications: x\n").is_ok());
        // their own switch stays when ours go
        let mixed = format!("notifications: true\n{COMMENT}\n{SWITCH}\n{KEY} '{}'\n", command());
        assert_eq!(without(&mixed), "notifications: true\n");
    }

    #[test]
    fn the_file_comes_and_goes() {
        let dir = agents::tests::scratch("aider");
        let file = dir.join(FILE);
        connect_in(&file, true).unwrap();
        assert!(connected(&fs::read_to_string(&file).unwrap()));
        connect_in(&file, false).unwrap();
        assert!(!file.exists());
        fs::write(&file, "model: sonnet\n").unwrap();
        connect_in(&file, true).unwrap();
        connect_in(&file, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "model: sonnet\n");
        // the copy is the file from before connecting
        assert_eq!(fs::read_to_string(agents::copy_of(&file)).unwrap(), "model: sonnet\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("aider-round");
        let file = dir.join(FILE);
        let samples = ["# mine\nmodel: sonnet\ndark-mode: true\n", "model: sonnet\r\ndark-mode: true", "model: sonnet\n\n\n", "\u{feff}model: sonnet\n", "# only a comment"];
        agents::tests::round_trips(&file, &samples, &|on| connect_in(&file, on).unwrap());
        // something else changed while connected: only our lines go
        fs::write(&file, "model: sonnet\n").unwrap();
        connect_in(&file, true).unwrap();
        let on = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{on}dark-mode: true\n")).unwrap();
        connect_in(&file, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "model: sonnet\ndark-mode: true\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// On this computer: `cargo test --lib live_aider_command -- --ignored --nocapture`
    /// Aider's command, run the way Aider runs it (cmd on Windows, sh
    /// elsewhere) from a folder with a space in its name: the folder arrives.
    #[test]
    #[ignore]
    fn live_aider_command() {
        use std::process::{Command, Stdio};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = agents::tests::scratch("aider live").join("my site & co");
        fs::create_dir_all(&dir).unwrap();
        let line = command().replace(&format!(":{}/", crate::endpoint::PORT), &format!(":{port}/"));
        let heard = std::thread::spawn(move || agents::tests::listen(&listener, 1500));
        let mut shell = if cfg!(windows) { Command::new("cmd.exe") } else { Command::new("sh") };
        // `#[cfg]`, not `cfg!`: the Windows half must not be compiled on a Mac
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // as Python's shell=True does: cmd /c "<the line>"
            shell.raw_arg(format!("/c \"{line}\""));
        }
        #[cfg(not(windows))]
        shell.args(["-c", &line]);
        let out = shell.current_dir(&dir).stdin(Stdio::null()).output().unwrap();
        println!("exit {:?}, printed {:?}", out.status.code(), String::from_utf8_lossy(&out.stdout));
        let bodies = heard.join().unwrap();
        println!("heard {bodies:?}");
        let h = hear(&mut bodies[0].as_bytes()).unwrap();
        assert!(h.session.ends_with("-my site & co"), "{}", h.session);
        assert!(h.cwd.ends_with("my site & co"), "{}", h.cwd);
        assert!(out.status.success() && out.stdout.is_empty());
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }
}
