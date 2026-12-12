// Claude Code as a job (jobs.rs), through its hooks: small commands it runs
// at certain moments. Ours hand the event to the local endpoint
// (POST /hook/claude) with curl, which comes with Windows and macOS.
//
// "connect" in Settings adds them to ~/.claude/settings.json as text, so the
// file keeps its layout (a copy from before is kept beside it, as
// settings.json.before-afterglow); "disconnect" puts the file back byte for
// byte, or takes out exactly ours if something else changed meanwhile. They run in the
// background ("async") and fail silently, so Claude Code never waits for
// AfterGlow nor mentions it when it isn't running. They answer nothing, so
// they can't allow or block anything Claude does. (The other agents'
// connectors are in agents.rs; the hooks' JSON shape is shared with them.)
//
// An event carries the prompt or a tool's output too. Only the fields of
// `Event` are read; the rest is dropped unread.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::AppHandle;

use crate::agents::{self, folder};
use crate::jobs::{self, Report};

/// How our hooks are told apart from others
const MARK: &str = "127.0.0.1:47811/hook/claude";
/// Asking you something happens in these tools too
const ASKING: &str = "AskUserQuestion|ExitPlanMode";
/// (event, matcher)
const EVENTS: &[(&str, &str)] = &[
    ("UserPromptSubmit", ""),
    ("PreToolUse", ASKING),
    ("PermissionRequest", ""),
    ("Notification", ""),
    ("PostToolUse", ""),
    ("PostToolUseFailure", ""),
    ("Stop", ""),
    ("StopFailure", ""),
    ("SessionEnd", ""),
];

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Event {
    session_id: String,
    hook_event_name: String,
    cwd: String,
    notification_type: String,
    background_tasks: Vec<Task>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Task {
    #[serde(rename = "type")]
    kind: String,
    status: String,
}

fn report_of(e: &Event) -> Option<Report> {
    Some(match e.hook_event_name.as_str() {
        "UserPromptSubmit" => Report::Start,
        "PreToolUse" | "PermissionRequest" => Report::Needs,
        "Notification" => match e.notification_type.as_str() {
            "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input" => Report::Needs,
            _ => return None,
        },
        "PostToolUse" | "PostToolUseFailure" => Report::Going,
        // a turn can end while its own agents still work; a server left
        // running in the background doesn't count
        "Stop" if e.background_tasks.iter().any(|t| t.kind.contains("agent") && t.status == "running") => Report::Going,
        "Stop" => Report::Done,
        "StopFailure" => Report::Failed,
        "SessionEnd" => Report::End,
        _ => return None,
    })
}

pub fn handle(app: &AppHandle, e: Event, from: Option<u16>) -> Result<(), String> {
    if !jobs::valid_id(&e.session_id) {
        return Err("no session_id".into());
    }
    if let Some(report) = report_of(&e) {
        let name = jobs::tidy_name(&format!("Claude {}", folder(&e.cwd)));
        jobs::report(app, &e.session_id, &name, true, report, from);
    }
    Ok(())
}

// ---- connecting ----

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Claude Code isn't on this computer
    Missing,
    Off,
    On,
    /// Its settings file can't be read
    Unreadable,
}

fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(d.into());
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude"))
}

fn read(file: &PathBuf) -> Result<Value, String> {
    agents::read_json(file)
}

/// The hooks for one event: no shell (args), so quoting can't go wrong
fn group(event: &str, matcher: &str) -> Value {
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut handler = json!({
        "type": "command",
        "command": curl,
        "args": ["-s", "-m", "2", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }, "-H", "Expect:", "--data-binary", "@-", format!("http://{MARK}")],
        "timeout": 3,
        "async": true
    });
    // the session is going away: a background one would be cut off
    if event == "SessionEnd" {
        handler.as_object_mut().unwrap().remove("async");
    }
    if matcher.is_empty() { json!({ "hooks": [handler] }) } else { json!({ "matcher": matcher, "hooks": [handler] }) }
}

/// Our hooks: one group for each event
fn hooks() -> agents::Hooks<'static> {
    let add = EVENTS.iter().map(|(event, matcher)| (*event, group(event, matcher))).collect();
    agents::Hooks { mark: MARK.into(), shape: agents::Shape::Grouped, add, version: false, keeps_file: false }
}

fn connected(settings: &Value) -> bool {
    agents::grouped_connected(settings, MARK)
}

pub fn status() -> Status {
    match dir() {
        Some(d) if d.is_dir() => match read(&d.join("settings.json")) {
            Ok(v) if connected(&v) => Status::On,
            Ok(_) => Status::Off,
            Err(_) => Status::Unreadable,
        },
        _ => Status::Missing,
    }
}

#[tauri::command]
pub fn connect_claude(on: bool) -> Result<(), String> {
    let dir = dir().filter(|d| d.is_dir()).ok_or("Claude Code isn't on this computer")?;
    connect_in(&dir, on)?;
    crate::alog!("afterglow: Claude Code hooks {}", if on { "added" } else { "removed" });
    Ok(())
}

fn connect_in(dir: &std::path::Path, on: bool) -> Result<(), String> {
    agents::connect_hooks(&dir.join("settings.json"), on, &hooks())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn with(settings: Value) -> Result<Value, String> {
        agents::grouped_with(settings, MARK, EVENTS.iter().map(|(event, matcher)| (*event, group(event, matcher))).collect())
    }

    fn without(settings: Value) -> Value {
        agents::grouped_without(settings, MARK)
    }

    fn theirs() -> Value {
        json!({ "model": "opus", "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }], "Odd": "x" }, "env": {} })
    }

    #[test]
    fn connecting_keeps_the_rest_and_disconnecting_undoes_it() {
        let on = with(theirs()).unwrap();
        assert!(connected(&on) && !connected(&theirs()));
        assert_eq!(on["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(with(on.clone()).unwrap(), on); // twice is once
        let off = without(on);
        assert_eq!(off.to_string(), theirs().to_string()); // the order too
        assert_eq!(without(with(json!({})).unwrap()), json!({}));
    }

    #[test]
    fn the_file_round_trips_and_a_broken_one_is_left_alone() {
        let dir = agents::tests::scratch("claude");
        let file = dir.join("settings.json");
        fs::write(&file, theirs().to_string()).unwrap();
        connect_in(&dir, true).unwrap();
        assert!(connected(&read(&file).unwrap()));
        assert_eq!(fs::read_to_string(dir.join("settings.json.before-afterglow")).unwrap(), theirs().to_string());
        // what the text edit wrote is what the plain JSON way says
        assert_eq!(read(&file).unwrap(), with(theirs()).unwrap());
        connect_in(&dir, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), theirs().to_string());
        // a file that wasn't there is made by connecting and taken away again
        fs::remove_file(&file).unwrap();
        connect_in(&dir, true).unwrap();
        assert!(connected(&read(&file).unwrap()));
        connect_in(&dir, false).unwrap();
        assert!(!file.exists());
        fs::write(&file, "{ oops").unwrap();
        assert!(connect_in(&dir, true).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ oops");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("claude-round");
        agents::tests::round_trips(&dir.join("settings.json"), agents::tests::JSON_SAMPLES, &|on| connect_in(&dir, on).unwrap());
        // a settings file like Claude Code's own: other keys, the user's hooks with a matcher
        let mine = "{\r\n  \"model\": \"opus\",\r\n  \"permissions\": { \"allow\": [\"Bash(ls:*)\"] },\r\n  \"hooks\": {\r\n    \"PreToolUse\": [\r\n      { \"matcher\": \"Bash\", \"hooks\": [{ \"type\": \"command\", \"command\": \"echo hi\" }] }\r\n    ]\r\n  }\r\n}";
        agents::tests::round_trips(&dir.join("settings.json"), &[mine], &|on| connect_in(&dir, on).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odd_hooks_are_left_alone() {
        let dir = agents::tests::scratch("claude-odd");
        for odd in [r#"{ "hooks": [] }"#, r#"{ "hooks": { "Stop": "x" } }"#] {
            fs::write(dir.join("settings.json"), odd).unwrap();
            assert!(connect_in(&dir, true).is_err());
            assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), odd);
        }
        fs::remove_dir_all(&dir).unwrap();
        assert!(with(json!({ "hooks": [] })).is_err());
        assert!(with(json!({ "hooks": { "Stop": "x" } })).is_err());
    }

    #[test]
    fn events_become_reports() {
        let e = |text: &str| report_of(&serde_json::from_str::<Event>(text).unwrap());
        assert_eq!(e(r#"{"hook_event_name":"UserPromptSubmit","prompt":"hi"}"#), Some(Report::Start));
        assert_eq!(e(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#), Some(Report::Needs));
        assert_eq!(e(r#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#), None);
        assert_eq!(e(r#"{"hook_event_name":"Stop","background_tasks":[]}"#), Some(Report::Done));
        assert_eq!(e(r#"{"hook_event_name":"Stop","background_tasks":[{"type":"subagent","status":"running"}]}"#), Some(Report::Going));
        assert_eq!(e(r#"{"hook_event_name":"Stop","background_tasks":[{"type":"shell","status":"running"}]}"#), Some(Report::Done));
    }
}
