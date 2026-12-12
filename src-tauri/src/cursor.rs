// Cursor as a job (jobs.rs), through its hooks (agents.rs has what the
// connectors share).
//
// "connect" adds ours to ~/.cursor/hooks.json, beside any already there.
// They print nothing and end with 0, and none of them is one of Cursor's
// permission hooks, so they can't allow or block anything.
//
// Cursor has no hook for "waiting for you to approve": a Cursor job is
// running, done or failed, never "needs you".
//
// What happened        Cursor's event          the job
//   a prompt           beforeSubmitPrompt      starts
//   it ran or edited   afterShellExecution,    goes on
//                      afterFileEdit
//   the turn ended     stop: completed         done
//                      stop: error             failed
//                      stop: aborted           forgotten (you stopped it)
//   it closed          sessionEnd              forgotten

use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;

use crate::agents::{self, Heard};
use crate::claude::Status;
use crate::jobs::Report;

pub const NAME: &str = "Cursor";
pub const ABOUT: &str = "Adds hooks to ~/.cursor/hooks.json, beside any you have. Cursor can't say when it waits for your approval, so it only shows running, done and failed.";
const EVENTS: &[&str] = &["beforeSubmitPrompt", "afterShellExecution", "afterFileEdit", "stop", "sessionEnd"];

#[derive(Deserialize, Default)]
#[serde(default)]
struct Event {
    conversation_id: String,
    hook_event_name: String,
    workspace_roots: Vec<String>,
    status: String,
}

fn report_of(e: &Event) -> Option<Report> {
    Some(match (e.hook_event_name.as_str(), e.status.as_str()) {
        ("beforeSubmitPrompt", _) => Report::Start,
        ("afterShellExecution" | "afterFileEdit" | "postToolUse", _) => Report::Going,
        ("stop", "error") => Report::Failed,
        ("stop", "aborted") => Report::End,
        ("stop", _) => Report::Done,
        ("sessionEnd", _) => Report::End,
        _ => return None,
    })
}

pub fn hear(body: &mut dyn Read) -> Result<Heard, String> {
    let e: Event = serde_json::from_reader(body).map_err(|e| e.to_string())?;
    let report = report_of(&e);
    Ok(Heard { session: e.conversation_id, cwd: e.workspace_roots.into_iter().next().unwrap_or_default(), report })
}

fn dir() -> Option<PathBuf> {
    Some(agents::home()?.join(".cursor"))
}

/// Our hooks: one handler for each event
fn hooks() -> agents::Hooks<'static> {
    let handler = json!({ "command": agents::hook_command("cursor"), "timeout": 3 });
    let add = EVENTS.iter().map(|event| (*event, handler.clone())).collect();
    // (a new file says which version of the format it is)
    agents::Hooks { mark: agents::mark("cursor"), shape: agents::Shape::Flat, add, version: true, keeps_file: false }
}

pub fn status() -> Status {
    agents::json_status(dir(), "hooks.json", &|v| agents::flat_connected(v, &agents::mark("cursor")))
}

pub fn connect(on: bool) -> Result<(), String> {
    let dir = dir().filter(|d| d.is_dir()).ok_or("Cursor isn't on this computer")?;
    connect_in(&dir, on)
}

fn connect_in(dir: &std::path::Path, on: bool) -> Result<(), String> {
    // (a hooks file that connecting made is taken away again; one that was
    // there stays, even when all it says is its version)
    agents::connect_hooks(&dir.join("hooks.json"), on, &hooks())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn events_become_reports() {
        let e = |text: &str| hear(&mut text.as_bytes()).unwrap();
        let start = e(r#"{"conversation_id":"9f8e-7d","generation_id":"g1","hook_event_name":"beforeSubmitPrompt","workspace_roots":["/Users/me/site","/Users/me/other"],"prompt":"secret","user_email":"me@example.com"}"#);
        assert_eq!((start.session.as_str(), start.cwd.as_str(), start.report), ("9f8e-7d", "/Users/me/site", Some(Report::Start)));
        assert_eq!(e(r#"{"hook_event_name":"afterFileEdit"}"#).report, Some(Report::Going));
        assert_eq!(e(r#"{"hook_event_name":"stop","status":"completed","loop_count":0}"#).report, Some(Report::Done));
        assert_eq!(e(r#"{"hook_event_name":"stop","status":"error"}"#).report, Some(Report::Failed));
        assert_eq!(e(r#"{"hook_event_name":"stop","status":"aborted"}"#).report, Some(Report::End));
        assert_eq!(e(r#"{"hook_event_name":"sessionEnd","reason":"window_close"}"#).report, Some(Report::End));
        assert_eq!(e(r#"{"hook_event_name":"beforeShellExecution"}"#).report, None);
        assert_eq!(e(r#"{"hook_event_name":"stop"}"#).cwd, "");
    }

    #[test]
    fn connecting_keeps_the_rest_and_disconnecting_undoes_it() {
        let dir = agents::tests::scratch("cursor");
        let file = dir.join("hooks.json");
        // no file yet: ours is made (with its version), and taken away again
        connect_in(&dir, true).unwrap();
        let made = agents::read_json(&file).unwrap();
        assert_eq!(made["version"], 1);
        assert_eq!(made["hooks"].as_object().unwrap().len(), EVENTS.len());
        assert!(made["hooks"]["stop"][0]["command"].as_str().unwrap().contains("/hook/cursor"));
        // none of Cursor's permission hooks: those can block
        for event in ["beforeShellExecution", "beforeMCPExecution", "beforeReadFile", "preToolUse", "subagentStart"] {
            assert!(made["hooks"].get(event).is_none(), "{event}");
        }
        connect_in(&dir, false).unwrap();
        assert!(!file.exists());
        // beside the user's own
        let theirs = json!({ "version": 1, "hooks": { "stop": [{ "command": "./audit.sh" }] } });
        fs::write(&file, theirs.to_string()).unwrap();
        connect_in(&dir, true).unwrap();
        connect_in(&dir, true).unwrap();
        assert_eq!(agents::read_json(&file).unwrap()["hooks"]["stop"].as_array().unwrap().len(), 2);
        connect_in(&dir, false).unwrap();
        assert_eq!(agents::read_json(&file).unwrap().to_string(), theirs.to_string());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("cursor-round");
        let file = dir.join("hooks.json");
        agents::tests::round_trips(&file, agents::tests::JSON_SAMPLES, &|on| connect_in(&dir, on).unwrap());
        // a file with no hooks in it was there before us: it stays, and its
        // copy is the file from before connecting
        let empty = "{\n  \"version\": 1,\n  \"hooks\": {}\n}\n";
        fs::write(&file, empty).unwrap();
        connect_in(&dir, true).unwrap();
        connect_in(&dir, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), empty);
        assert_eq!(fs::read_to_string(agents::copy_of(&file)).unwrap(), empty);
        fs::remove_dir_all(&dir).unwrap();
    }
}
