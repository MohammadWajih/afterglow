// Gemini CLI as a job (jobs.rs), through its hooks (agents.rs has what the
// connectors share).
//
// "connect" adds ours to ~/.gemini/settings.json (in $GEMINI_CLI_HOME when
// set), beside any already there. Gemini waits for a hook to finish, so each
// costs it a moment (the time to start curl, longer through PowerShell on
// Windows); they print nothing and end with 0, so Gemini never shows an
// error or takes our output for an answer. In a folder Gemini doesn't trust
// it loads no hooks at all.
//
// What happened      Gemini's event    the job
//   a prompt         BeforeAgent       starts
//   asks to approve  Notification      needs you
//   a tool ran       AfterTool         goes on
//   the turn ended   AfterAgent        done
//   it closed        SessionEnd        forgotten
// A turn you cancel sends nothing: the job stays "running" until the next
// prompt, or is forgotten after 45 minutes of silence (jobs.rs).

use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;

use crate::agents::{self, Heard};
use crate::claude::Status;
use crate::jobs::Report;

pub const NAME: &str = "Gemini";
pub const ABOUT: &str = "Adds hooks to ~/.gemini/settings.json, beside any you have. Gemini waits for each hook, a moment per prompt and per tool.";
const EVENTS: &[&str] = &["BeforeAgent", "Notification", "AfterTool", "AfterAgent", "SessionEnd"];

#[derive(Deserialize, Default)]
#[serde(default)]
struct Event {
    session_id: String,
    hook_event_name: String,
    cwd: String,
}

fn report_of(e: &Event) -> Option<Report> {
    Some(match e.hook_event_name.as_str() {
        "BeforeAgent" => Report::Start,
        // (the only notification there is: a tool asks for permission)
        "Notification" => Report::Needs,
        "BeforeTool" | "AfterTool" => Report::Going,
        "AfterAgent" => Report::Done,
        "SessionEnd" => Report::End,
        _ => return None,
    })
}

pub fn hear(body: &mut dyn Read) -> Result<Heard, String> {
    let e: Event = serde_json::from_reader(body).map_err(|e| e.to_string())?;
    let report = report_of(&e);
    Ok(Heard { session: e.session_id, cwd: e.cwd, report })
}

fn dir() -> Option<PathBuf> {
    Some(agents::env_dir("GEMINI_CLI_HOME").or_else(agents::home)?.join(".gemini"))
}

/// Our hooks: one group for each event
fn hooks() -> agents::Hooks<'static> {
    // (its timeout is in milliseconds)
    let handler = json!({ "name": "afterglow", "type": "command", "command": agents::hook_command("gemini"), "timeout": 3000 });
    let add = EVENTS.iter().map(|event| (*event, json!({ "hooks": [handler.clone()] }))).collect();
    // (its settings file is never taken away, even empty)
    agents::Hooks { mark: agents::mark("gemini"), shape: agents::Shape::Grouped, add, version: false, keeps_file: true }
}

pub fn status() -> Status {
    agents::json_status(dir(), "settings.json", &|v| agents::grouped_connected(v, &agents::mark("gemini")))
}

pub fn connect(on: bool) -> Result<(), String> {
    let dir = dir().filter(|d| d.is_dir()).ok_or("Gemini CLI isn't on this computer")?;
    connect_in(&dir, on)
}

fn connect_in(dir: &std::path::Path, on: bool) -> Result<(), String> {
    agents::connect_hooks(&dir.join("settings.json"), on, &hooks())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn events_become_reports() {
        let e = |text: &str| hear(&mut text.as_bytes()).unwrap();
        let start = e(r#"{"session_id":"0c6f-1","cwd":"C:\\Users\\me\\site","hook_event_name":"BeforeAgent","prompt":"secret","timestamp":"2026-12-12T10:00:00Z"}"#);
        assert_eq!((start.session.as_str(), start.cwd.as_str(), start.report), ("0c6f-1", r"C:\Users\me\site", Some(Report::Start)));
        assert_eq!(e(r#"{"hook_event_name":"Notification","notification_type":"ToolPermission","details":{"type":"exec","command":"rm x"}}"#).report, Some(Report::Needs));
        assert_eq!(e(r#"{"hook_event_name":"AfterTool","tool_response":{"big":"output"}}"#).report, Some(Report::Going));
        assert_eq!(e(r#"{"hook_event_name":"AfterAgent","prompt_response":"..."}"#).report, Some(Report::Done));
        assert_eq!(e(r#"{"hook_event_name":"SessionEnd","reason":"exit"}"#).report, Some(Report::End));
        assert_eq!(e(r#"{"hook_event_name":"AfterModel"}"#).report, None);
    }

    #[test]
    fn connecting_keeps_the_rest_and_disconnecting_undoes_it() {
        let dir = agents::tests::scratch("gemini");
        let file = dir.join("settings.json");
        // Gemini keeps switches of its own among the hooks
        let theirs = json!({ "theme": "dark", "hooks": { "enabled": true, "AfterAgent": [{ "hooks": [{ "name": "mine", "type": "command", "command": "say done" }] }] } });
        fs::write(&file, theirs.to_string()).unwrap();
        connect_in(&dir, true).unwrap();
        let on = agents::read_json(&file).unwrap();
        assert_eq!(on["hooks"]["AfterAgent"].as_array().unwrap().len(), 2);
        assert_eq!(on["hooks"]["Notification"][0]["hooks"][0]["name"], "afterglow");
        assert_eq!(on["hooks"]["enabled"], true);
        assert_eq!(fs::read_to_string(dir.join("settings.json.before-afterglow")).unwrap(), theirs.to_string());
        connect_in(&dir, false).unwrap();
        assert_eq!(agents::read_json(&file).unwrap().to_string(), theirs.to_string());
        // a settings file that was empty stays, as {}
        fs::write(&file, "").unwrap();
        connect_in(&dir, true).unwrap();
        connect_in(&dir, false).unwrap();
        assert_eq!(agents::read_json(&file).unwrap(), json!({}));
        // and one that wasn't there is made, and stays
        fs::remove_file(&file).unwrap();
        connect_in(&dir, true).unwrap();
        connect_in(&dir, false).unwrap();
        assert_eq!(agents::read_json(&file).unwrap(), json!({}));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("gemini-round");
        agents::tests::round_trips(&dir.join("settings.json"), agents::tests::JSON_SAMPLES, &|on| connect_in(&dir, on).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }
}
