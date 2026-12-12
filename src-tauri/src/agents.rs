// The coding agents besides Claude Code as jobs (jobs.rs): Codex CLI,
// Gemini CLI, Cursor, opencode and Aider. Each has its own connector
// (codex.rs, gemini.rs, cursor.rs, opencode.rs, aider.rs), because each has
// its own way to say what it's doing: hooks in a settings file, a plugin, a
// notification command. Claude Code's (claude.rs) came first and stands on
// its own; what the connectors share is here:
//
//   - the list for Settings → jobs (`rows`) and its connect switch
//   - where a report goes once a connector has read it (`hear`): the
//     endpoint's POST /hook/<agent>
//   - the command a hook runs, which hands the agent's event to that
//     endpoint with curl (it comes with Windows and macOS)
//   - adding our hooks to a JSON file beside the user's own and taking out
//     exactly those again, and changing a file without ever leaving half
//     of one (a copy of the file as it was is kept beside it)
//
// A hook's event can carry a prompt or a tool's output. Each connector
// reads only the fields of its `Event` (which session, which folder, what
// happened); the rest is dropped unread, and nothing is logged.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use tauri::AppHandle;

use crate::claude::Status;
use crate::jobs::{self, Report};
use crate::{aider, codex, cursor, gemini, opencode};

/// What a connector made of an event
pub struct Heard {
    /// The agent's own id for the session
    pub session: String,
    /// The folder it works in (its name names the job)
    pub cwd: String,
    /// None: nothing a job needs to know
    pub report: Option<Report>,
}

/// An agent's event arrived at POST /hook/<agent>. `from`: the port at the
/// other end of the connection (jobs.rs finds the session's window by it).
pub fn hear(app: &AppHandle, agent: &str, body: &mut dyn Read, from: Option<u16>) -> Result<(), String> {
    // (an agent's Done counts only if its start was heard; Aider never says
    // it starts, so it's taken as plain work)
    let (name, heard, is_agent) = match agent {
        "claude" => return crate::claude::handle(app, serde_json::from_reader(body).map_err(|e| e.to_string())?, from),
        "codex" => (codex::NAME, codex::hear(body)?, true),
        "gemini" => (gemini::NAME, gemini::hear(body)?, true),
        "cursor" => (cursor::NAME, cursor::hear(body)?, true),
        "opencode" => (opencode::NAME, opencode::hear(body)?, true),
        "aider" => (aider::NAME, aider::hear(body)?, false),
        _ => return Err("POST /hook/claude, codex, gemini, cursor, opencode or aider".into()),
    };
    let Some(report) = heard.report else { return Ok(()) };
    let id = job_id(agent, &heard.session).ok_or("no session id")?;
    let label = jobs::tidy_name(&format!("{name} {}", folder(&heard.cwd)));
    jobs::report(app, &id, &label, is_agent, report, from);
    Ok(())
}

/// A job's id from an agent's session id: "<agent>-<session>", only the
/// characters a job id may have, never longer than one may be
pub fn job_id(agent: &str, session: &str) -> Option<String> {
    let clean: String = session.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(64 - agent.len() - 1).collect();
    (!clean.is_empty()).then(|| format!("{agent}-{clean}"))
}

/// The folder's name, from a Windows or Unix path
pub fn folder(cwd: &str) -> &str {
    cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("")
}

/// The user's home folder
pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// A folder named by an environment variable, when it's set
pub fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// How our hooks are told apart from the user's own: the address they post to
pub fn mark(agent: &str) -> String {
    format!("127.0.0.1:{}/hook/{agent}", crate::endpoint::PORT)
}

/// The command a hook runs: the event (JSON on its standard input) goes to
/// the endpoint. Whatever happens it prints nothing and ends with 0, so the
/// agent never shows an error or takes our output for an answer when
/// AfterGlow isn't running.
///
/// On Windows these agents run a hook through PowerShell, where `curl`
/// alone is another command and a bare `@-` doesn't parse; elsewhere
/// through sh, bash, zsh or fish.
pub fn hook_command(agent: &str) -> String {
    let to = format!("http://{}", mark(agent));
    if cfg!(windows) {
        format!("curl.exe -s -m 2 -o NUL -H 'Expect:' --data-binary '@-' {to}; exit 0")
    } else {
        format!("curl -s -m 2 -o /dev/null -H 'Expect:' --data-binary @- {to} >/dev/null 2>&1 || true")
    }
}

// ---- hooks in a JSON file ----
//
// Two shapes. Grouped (Claude Code's; Codex and Gemini use it too):
//   "hooks": { "<Event>": [ { "matcher": "...", "hooks": [ handler, ... ] }, ... ] }
// Flat (Cursor):
//   "hooks": { "<event>": [ handler, ... ] }
// A handler is ours when its command (or one of its args) has our mark.

fn is_ours(handler: &Value, mark: &str) -> bool {
    let said = |v: &Value| v.as_str().is_some_and(|s| s.contains(mark));
    said(&handler["command"]) || handler["args"].as_array().is_some_and(|a| a.iter().any(said))
}

/// Take our hooks out of a grouped file, leaving everything else as it was
pub fn grouped_without(mut settings: Value, mark: &str) -> Value {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return settings };
    let mut emptied = Vec::new();
    let mut touched = false;
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else { continue };
        let mut mine = false;
        groups.retain_mut(|g| {
            let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let before = list.len();
            list.retain(|h| !is_ours(h, mark));
            mine |= list.len() != before;
            !(list.is_empty() && before > 0)
        });
        touched |= mine;
        if mine && groups.is_empty() {
            emptied.push(event.clone());
        }
    }
    for event in emptied {
        hooks.shift_remove(&event);
    }
    if touched && hooks.is_empty() {
        settings.as_object_mut().unwrap().shift_remove("hooks");
    }
    settings
}

/// Add our groups, each to its event (ours taken out first, so twice is once)
pub fn grouped_with(settings: Value, mark: &str, groups: Vec<(&str, Value)>) -> Result<Value, String> {
    let mut settings = grouped_without(settings, mark);
    let odd = "its hooks aren't in the usual form, so they were left alone";
    let hooks = settings.as_object_mut().ok_or(odd)?.entry("hooks").or_insert(json!({})).as_object_mut().ok_or(odd)?;
    for (event, group) in groups {
        hooks.entry(event).or_insert(json!([])).as_array_mut().ok_or(odd)?.push(group);
    }
    Ok(settings)
}

pub fn grouped_connected(settings: &Value, mark: &str) -> bool {
    settings["hooks"].as_object().is_some_and(|h| h.values().filter_map(Value::as_array).flatten().filter_map(|g| g["hooks"].as_array()).flatten().any(|h| is_ours(h, mark)))
}

/// Take our hooks out of a flat file
pub fn flat_without(mut settings: Value, mark: &str) -> Value {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else { return settings };
    let mut emptied = Vec::new();
    for (event, list) in hooks.iter_mut() {
        let Some(list) = list.as_array_mut() else { continue };
        let before = list.len();
        list.retain(|h| !is_ours(h, mark));
        if list.is_empty() && before > 0 {
            emptied.push(event.clone());
        }
    }
    for event in emptied {
        hooks.shift_remove(&event);
    }
    settings
}

/// Add `handler` to each of `events` in a flat file
pub fn flat_with(settings: Value, mark: &str, events: &[&str], handler: Value) -> Result<Value, String> {
    let mut settings = flat_without(settings, mark);
    let odd = "its hooks aren't in the usual form, so they were left alone";
    let hooks = settings.as_object_mut().ok_or(odd)?.entry("hooks").or_insert(json!({})).as_object_mut().ok_or(odd)?;
    for event in events {
        hooks.entry(*event).or_insert(json!([])).as_array_mut().ok_or(odd)?.push(handler.clone());
    }
    Ok(settings)
}

pub fn flat_connected(settings: &Value, mark: &str) -> bool {
    settings["hooks"].as_object().is_some_and(|h| h.values().filter_map(Value::as_array).flatten().any(|h| is_ours(h, mark)))
}

// ---- files ----

/// A JSON file as an object: a missing or empty one is {}, a broken one is
/// an error (it's left alone)
pub fn read_json(file: &Path) -> Result<Value, String> {
    match fs::read_to_string(file) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(v @ Value::Object(_)) => Ok(v),
            _ => Err(format!("{} isn't valid JSON, so it was left alone", file.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.to_string()),
    }
}

/// `file` with something added to its name: beside it
fn beside(file: &Path, added: &str) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(added);
    file.with_file_name(name)
}

/// The new file gets who may read the old one: a settings file kept private
/// (it can hold keys) stays private when a new one takes its place.
pub fn keep_permissions(of: &Path, on: &Path) {
    if let Ok(meta) = fs::metadata(of) {
        let _ = fs::set_permissions(on, meta.permissions());
    }
}

/// Put `text` in `file` (None: take the file away). A copy of the file as it
/// was before this change is kept beside it (<name>.before-afterglow); the
/// new one is written beside it and then swapped in, so there's never half a file.
pub fn swap_in(file: &Path, text: Option<&str>) -> Result<(), String> {
    if file.exists() {
        let copy = beside(file, ".before-afterglow");
        fs::copy(file, &copy).map_err(|e| e.to_string())?;
        keep_permissions(file, &copy);
    }
    let Some(text) = text else {
        return match fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    };
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let next = beside(file, ".afterglow-new");
    fs::write(&next, text).map_err(|e| e.to_string())?;
    // (a file that links elsewhere stays a link)
    let target = fs::canonicalize(file).unwrap_or(file.to_path_buf());
    keep_permissions(&target, &next);
    if let Err(e) = fs::rename(&next, &target) {
        let _ = fs::remove_file(&next);
        return Err(e.to_string());
    }
    Ok(())
}

/// Change a JSON file of hooks: read it, `change` it, and save it if that
/// changed anything. A file that then holds nothing (`nothing` says so) is
/// taken away instead.
pub fn change_json(file: &Path, change: &dyn Fn(Value) -> Result<Value, String>, nothing: &dyn Fn(&Value) -> bool) -> Result<(), String> {
    let before = read_json(file)?;
    let after = change(before.clone())?;
    if after == before {
        return Ok(());
    }
    if nothing(&after) {
        return swap_in(file, None);
    }
    let text = serde_json::to_string_pretty(&after).map_err(|e| e.to_string())? + "\n";
    swap_in(file, Some(&text))
}

/// The state of a connector whose hooks live in a JSON file in `dir`
pub fn json_status(dir: Option<PathBuf>, file: &str, connected: &dyn Fn(&Value) -> bool) -> Status {
    match dir {
        Some(d) if d.is_dir() => match read_json(&d.join(file)) {
            Ok(v) if connected(&v) => Status::On,
            Ok(_) => Status::Off,
            Err(_) => Status::Unreadable,
        },
        _ => Status::Missing,
    }
}

// ---- Settings → jobs ----

#[derive(Serialize)]
pub struct Row {
    id: &'static str,
    name: &'static str,
    status: Status,
    /// What connecting changes, and what to know about it
    about: &'static str,
    /// What's left to do in the agent itself once connected ("" for nothing)
    then: &'static str,
}

pub fn rows() -> Vec<Row> {
    vec![
        Row { id: "codex", name: codex::NAME, status: codex::status(), about: codex::ABOUT, then: codex::THEN },
        Row { id: "gemini", name: gemini::NAME, status: gemini::status(), about: gemini::ABOUT, then: "" },
        Row { id: "cursor", name: cursor::NAME, status: cursor::status(), about: cursor::ABOUT, then: "" },
        Row { id: "opencode", name: opencode::NAME, status: opencode::status(), about: opencode::ABOUT, then: opencode::THEN },
        Row { id: "aider", name: aider::NAME, status: aider::status(), about: aider::ABOUT, then: aider::THEN },
    ]
}

#[tauri::command]
pub fn connect_agent(agent: String, on: bool) -> Result<(), String> {
    let name = match agent.as_str() {
        "codex" => codex::connect(on).map(|_| codex::NAME),
        "gemini" => gemini::connect(on).map(|_| gemini::NAME),
        "cursor" => cursor::connect(on).map(|_| cursor::NAME),
        "opencode" => opencode::connect(on).map(|_| opencode::NAME),
        "aider" => aider::connect(on).map(|_| aider::NAME),
        _ => Err("no such agent".to_string()),
    }?;
    crate::alog!("afterglow: {name} {}", if on { "connected" } else { "disconnected" });
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder for one test's files
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("afterglow-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_job_id_is_the_agent_and_its_session() {
        assert_eq!(job_id("codex", "thr_123").as_deref(), Some("codex-thr_123"));
        assert_eq!(job_id("cursor", "9f8e/../x y").as_deref(), Some("cursor-9f8e..xy"));
        assert_eq!(job_id("gemini", ""), None);
        let long = job_id("opencode", &"a".repeat(200)).unwrap();
        assert!(jobs::valid_id(&long) && long.len() == 64, "{long}");
    }

    #[test]
    fn the_folder_names_it() {
        assert_eq!(folder(r"C:\Users\me\Projects\afterglow"), "afterglow");
        assert_eq!(folder("/home/me/site/"), "site");
        assert_eq!(folder(""), "");
    }

    #[test]
    fn the_hook_command_is_quiet_and_never_fails() {
        let c = hook_command("gemini");
        assert!(c.contains(&mark("gemini")) && c.contains("-s "));
        if cfg!(windows) {
            // PowerShell: curl.exe (curl alone is Invoke-WebRequest), '@-' quoted, always 0
            assert!(c.starts_with("curl.exe ") && c.contains("'@-'") && c.ends_with("; exit 0"));
        } else {
            assert!(c.ends_with("|| true"));
        }
    }

    #[test]
    fn flat_hooks_keep_the_rest_and_undo() {
        let theirs = json!({ "version": 1, "hooks": { "stop": [{ "command": "./audit.sh" }], "odd": "x" } });
        let m = mark("cursor");
        let ours = json!({ "command": hook_command("cursor"), "timeout": 3 });
        let on = flat_with(theirs.clone(), &m, &["beforeSubmitPrompt", "stop"], ours.clone()).unwrap();
        assert!(flat_connected(&on, &m) && !flat_connected(&theirs, &m));
        assert_eq!(on["hooks"]["stop"].as_array().unwrap().len(), 2);
        assert_eq!(flat_with(on.clone(), &m, &["beforeSubmitPrompt", "stop"], ours).unwrap(), on);
        assert_eq!(flat_without(on, &m).to_string(), theirs.to_string());
        assert!(flat_with(json!({ "hooks": { "stop": "x" } }), &m, &["stop"], json!({})).is_err());
    }

    #[test]
    fn a_file_is_swapped_in_whole_with_a_copy_kept() {
        let dir = scratch("swap");
        let file = dir.join("hooks.json");
        swap_in(&file, Some("one")).unwrap();
        assert!(!dir.join("hooks.json.before-afterglow").exists());
        swap_in(&file, Some("two")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(fs::read_to_string(dir.join("hooks.json.before-afterglow")).unwrap(), "one");
        assert!(!dir.join("hooks.json.afterglow-new").exists());
        swap_in(&file, None).unwrap();
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(dir.join("hooks.json.before-afterglow")).unwrap(), "two");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A settings file only its owner may read stays that way, and so does its copy
    #[cfg(unix)]
    #[test]
    fn a_private_file_stays_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("private");
        let file = dir.join("settings.json");
        fs::write(&file, "one").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        swap_in(&file, Some("two")).unwrap();
        let mode = |f: &Path| fs::metadata(f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&dir.join("settings.json.before-afterglow")), 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// What a local listener hears from one command: the bodies posted to
    /// it, in order, until nothing more comes for `quiet` ms
    pub fn listen(listener: &std::net::TcpListener, quiet: u64) -> Vec<String> {
        use std::io::{Read, Write};
        listener.set_nonblocking(true).unwrap();
        let mut bodies = Vec::new();
        let mut last = std::time::Instant::now();
        while last.elapsed().as_millis() < quiet as u128 {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
            let mut all = Vec::new();
            let mut buf = [0u8; 4096];
            // the head, then as much body as it says
            loop {
                let Ok(n) = stream.read(&mut buf) else { break };
                if n == 0 {
                    break;
                }
                all.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&all).to_string();
                if let Some(head) = text.find("\r\n\r\n") {
                    let length = text[..head].lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if all.len() >= head + 4 + length {
                        bodies.push(String::from_utf8_lossy(&all[head + 4..head + 4 + length]).to_string());
                        break;
                    }
                }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            last = std::time::Instant::now();
        }
        bodies
    }

    /// Run a command line the way these agents run a hook (PowerShell on
    /// Windows, sh elsewhere) with `input` on its standard input:
    /// (exit code, what it printed)
    pub fn run_hook(command: &str, input: &str) -> (Option<i32>, String) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut shell = if cfg!(windows) { Command::new("powershell.exe") } else { Command::new("sh") };
        if cfg!(windows) {
            shell.args(["-NoProfile", "-NonInteractive", "-Command", command]);
        } else {
            shell.args(["-c", command]);
        }
        let mut child = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    /// On this computer: `cargo test --lib live_hook_command -- --ignored --nocapture`
    /// The hook's command, run through the real shell: the event arrives as
    /// it was sent, and nothing is printed and nothing fails, also with
    /// nobody listening.
    #[test]
    #[ignore]
    fn live_hook_command() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let event = r#"{"session_id":"thr_1","cwd":"C:\\Users\\me\\caf\u00e9 \u4e2d","hook_event_name":"Stop","last_assistant_message":"it's \"done\" & 100% $HOME"}"#;
        let command = hook_command("codex").replace(&format!(":{}/", crate::endpoint::PORT), &format!(":{port}/"));
        let heard = std::thread::spawn(move || listen(&listener, 1500));
        let took = std::time::Instant::now();
        let (code, printed) = run_hook(&command, event);
        println!("listening: exit {code:?}, printed {printed:?}, {} ms", took.elapsed().as_millis());
        assert_eq!((code, printed.as_str()), (Some(0), ""));
        assert_eq!(heard.join().unwrap(), vec![event.to_string()]);
        // nobody listening (the listener is gone): still quiet, still 0
        let took = std::time::Instant::now();
        let (code, printed) = run_hook(&command, event);
        println!("nobody listening: exit {code:?}, printed {printed:?}, {} ms", took.elapsed().as_millis());
        assert_eq!((code, printed.as_str()), (Some(0), ""));
    }
}
