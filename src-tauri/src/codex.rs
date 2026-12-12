// Codex CLI as a job (jobs.rs), through its hooks (agents.rs has what the
// connectors share).
//
// "connect" adds ours to ~/.codex/hooks.json ($CODEX_HOME when set), beside
// any already there. They run in the background and print nothing, so Codex
// never waits for AfterGlow nor mentions it when it isn't running, and they
// can't allow or block anything.
//
// Codex only runs a hook once you have trusted it: after connecting, open
// /hooks in Codex and trust AfterGlow's. It asks again whenever a hook's
// text changes.
//
// What happened      Codex's event        the job
//   a prompt         UserPromptSubmit     starts
//   asks to approve  PermissionRequest    needs you
//   a tool ran       PostToolUse          goes on
//   the turn ended   Stop                 done
//   you stopped it   Interrupt            forgotten
//   it closed        SessionEnd           forgotten

use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;

use crate::agents::{self, Heard};
use crate::claude::Status;
use crate::jobs::Report;

pub const NAME: &str = "Codex";
pub const ABOUT: &str = "Adds hooks to ~/.codex/hooks.json, beside any you have.";
pub const THEN: &str = "In Codex, open /hooks and trust AfterGlow's hooks: Codex doesn't run them before that.";
const EVENTS: &[&str] = &["UserPromptSubmit", "PermissionRequest", "PostToolUse", "Stop", "Interrupt", "SessionEnd"];

#[derive(Deserialize, Default)]
#[serde(default)]
struct Event {
    session_id: String,
    hook_event_name: String,
    cwd: String,
}

fn report_of(e: &Event) -> Option<Report> {
    Some(match e.hook_event_name.as_str() {
        "UserPromptSubmit" => Report::Start,
        "PermissionRequest" => Report::Needs,
        "PreToolUse" | "PostToolUse" => Report::Going,
        "Stop" => Report::Done,
        "Interrupt" | "SessionEnd" => Report::End,
        _ => return None,
    })
}

pub fn hear(body: &mut dyn Read) -> Result<Heard, String> {
    let e: Event = serde_json::from_reader(body).map_err(|e| e.to_string())?;
    let report = report_of(&e);
    Ok(Heard { session: e.session_id, cwd: e.cwd, report })
}

fn dir() -> Option<PathBuf> {
    agents::env_dir("CODEX_HOME").or_else(|| Some(agents::home()?.join(".codex")))
}

/// Our hooks: one group for each event
fn hooks() -> agents::Hooks<'static> {
    let add = EVENTS
        .iter()
        .map(|event| {
            let mut handler = json!({ "type": "command", "command": agents::hook_command("codex"), "timeout": 3, "async": true });
            // the session is going away: Codex runs this one to its end anyway
            if *event == "SessionEnd" {
                handler.as_object_mut().unwrap().remove("async");
            }
            (*event, json!({ "hooks": [handler] }))
        })
        .collect();
    agents::Hooks { mark: agents::mark("codex"), shape: agents::Shape::Grouped, add, version: false, keeps_file: false }
}

pub fn status() -> Status {
    agents::json_status(dir(), "hooks.json", &|v| agents::grouped_connected(v, &agents::mark("codex")))
}

pub fn connect(on: bool) -> Result<(), String> {
    let dir = dir().filter(|d| d.is_dir()).ok_or("Codex isn't on this computer")?;
    connect_in(&dir, on)
}

fn connect_in(dir: &std::path::Path, on: bool) -> Result<(), String> {
    // (a hooks file that connecting made is taken away again)
    agents::connect_hooks(&dir.join("hooks.json"), on, &hooks())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn events_become_reports() {
        let e = |text: &str| hear(&mut text.as_bytes()).unwrap();
        let prompt = e(r#"{"session_id":"thr_123","cwd":"/work/site","hook_event_name":"UserPromptSubmit","prompt":"secret"}"#);
        assert_eq!((prompt.session.as_str(), prompt.cwd.as_str(), prompt.report), ("thr_123", "/work/site", Some(Report::Start)));
        assert_eq!(e(r#"{"hook_event_name":"PermissionRequest","tool_name":"shell"}"#).report, Some(Report::Needs));
        assert_eq!(e(r#"{"hook_event_name":"PostToolUse"}"#).report, Some(Report::Going));
        assert_eq!(e(r#"{"hook_event_name":"Stop","last_assistant_message":"done"}"#).report, Some(Report::Done));
        assert_eq!(e(r#"{"hook_event_name":"Interrupt"}"#).report, Some(Report::End));
        assert_eq!(e(r#"{"hook_event_name":"SessionEnd","reason":"other"}"#).report, Some(Report::End));
        assert_eq!(e(r#"{"hook_event_name":"PreCompact"}"#).report, None);
    }

    #[test]
    fn connecting_keeps_the_rest_and_disconnecting_undoes_it() {
        let dir = agents::tests::scratch("codex");
        let file = dir.join("hooks.json");
        // no file yet: ours is made, and taken away again
        connect_in(&dir, true).unwrap();
        let made = agents::read_json(&file).unwrap();
        assert_eq!(made["hooks"].as_object().unwrap().len(), EVENTS.len());
        assert_eq!(made["hooks"]["Stop"][0]["hooks"][0]["async"], true);
        assert!(made["hooks"]["SessionEnd"][0]["hooks"][0].get("async").is_none());
        // only the keys Codex knows at the top
        assert_eq!(made.as_object().unwrap().keys().collect::<Vec<_>>(), ["hooks"]);
        connect_in(&dir, false).unwrap();
        assert!(!file.exists());
        // beside the user's own
        let theirs = json!({ "description": "mine", "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] } });
        fs::write(&file, theirs.to_string()).unwrap();
        connect_in(&dir, true).unwrap();
        connect_in(&dir, true).unwrap();
        let on = agents::read_json(&file).unwrap();
        assert_eq!(on["hooks"]["Stop"].as_array().unwrap().len(), 2);
        connect_in(&dir, false).unwrap();
        assert_eq!(agents::read_json(&file).unwrap().to_string(), theirs.to_string());
        // a broken file is left alone
        fs::write(&file, "{ oops").unwrap();
        assert!(connect_in(&dir, true).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ oops");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("codex-round");
        agents::tests::round_trips(&dir.join("hooks.json"), agents::tests::JSON_SAMPLES, &|on| connect_in(&dir, on).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }
}
