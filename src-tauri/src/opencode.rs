// opencode as a job (jobs.rs), through a plugin (agents.rs has what the
// connectors share).
//
// opencode has no hooks file: it loads every .js file in its plugins
// folder. "connect" puts ours there (opencode-plugin.js, as
// ~/.config/opencode/plugins/afterglow.js, or in $OPENCODE_CONFIG_DIR or
// $XDG_CONFIG_HOME when set), "disconnect" takes it away. One file serves
// opencode 2 and opencode 1 (1.18.29 or newer). opencode reads its plugins
// when it starts, so a session already open has to be started again.
//
// The plugin listens to opencode's own events and tells the endpoint
// (POST /hook/opencode) which session, what happened and in which folder:
// start, needs (a permission is asked), going (it was answered), done,
// failed, end. Sessions of subagents are left out.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::agents::{self, Heard};
use crate::claude::Status;
use crate::jobs::Report;

pub const NAME: &str = "opencode";
pub const ABOUT: &str = "Puts a small plugin in ~/.config/opencode/plugins (afterglow.js). For opencode 2, or 1.18.29 and newer.";
pub const THEN: &str = "Start opencode again: it reads its plugins when it starts.";
const PLUGIN: &str = include_str!("opencode-plugin.js");
const FILE: &str = "afterglow.js";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Event {
    session_id: String,
    event: String,
    cwd: String,
}

fn report_of(e: &Event) -> Option<Report> {
    Some(match e.event.as_str() {
        "start" => Report::Start,
        "going" => Report::Going,
        "needs" => Report::Needs,
        "done" => Report::Done,
        "failed" => Report::Failed,
        "end" => Report::End,
        _ => return None,
    })
}

pub fn hear(body: &mut dyn Read) -> Result<Heard, String> {
    let e: Event = serde_json::from_reader(body).map_err(|e| e.to_string())?;
    let report = report_of(&e);
    Ok(Heard { session: e.session_id, cwd: e.cwd, report })
}

/// opencode's settings folder
fn dir() -> Option<PathBuf> {
    if let Some(d) = agents::env_dir("OPENCODE_CONFIG_DIR") {
        return Some(d);
    }
    let config = agents::env_dir("XDG_CONFIG_HOME").or_else(|| Some(agents::home()?.join(".config")))?;
    Some(config.join("opencode"))
}

fn is_ours(file: &Path) -> bool {
    fs::read_to_string(file).is_ok_and(|text| text.contains(&agents::mark("opencode")))
}

pub fn status() -> Status {
    match dir() {
        Some(d) if d.is_dir() => {
            if is_ours(&d.join("plugins").join(FILE)) { Status::On } else { Status::Off }
        }
        _ => Status::Missing,
    }
}

pub fn connect(on: bool) -> Result<(), String> {
    let dir = dir().filter(|d| d.is_dir()).ok_or("opencode isn't on this computer")?;
    connect_in(&dir, on)
}

fn connect_in(dir: &Path, on: bool) -> Result<(), String> {
    let file = dir.join("plugins").join(FILE);
    if file.exists() && !is_ours(&file) {
        return Err(format!("{} is not AfterGlow's, so it was left alone", file.display()));
    }
    if on {
        fs::create_dir_all(dir.join("plugins")).map_err(|e| e.to_string())?;
        fs::write(&file, PLUGIN).map_err(|e| e.to_string())
    } else if file.exists() {
        fs::remove_file(&file).map_err(|e| e.to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_reports() {
        let e = |text: &str| hear(&mut text.as_bytes()).unwrap();
        let start = e(r#"{"session_id":"ses_01","event":"start","cwd":"/home/me/site"}"#);
        assert_eq!((start.session.as_str(), start.cwd.as_str(), start.report), ("ses_01", "/home/me/site", Some(Report::Start)));
        for (word, report) in [("going", Report::Going), ("needs", Report::Needs), ("done", Report::Done), ("failed", Report::Failed), ("end", Report::End)] {
            assert_eq!(e(&format!(r#"{{"session_id":"s","event":"{word}"}}"#)).report, Some(report));
        }
        assert_eq!(e(r#"{"session_id":"s","event":"else"}"#).report, None);
    }

    #[test]
    fn the_plugin_posts_to_our_endpoint_and_says_every_word() {
        assert!(PLUGIN.contains(&format!("http://{}", agents::mark("opencode"))));
        for word in ["start", "going", "needs", "done", "failed", "end"] {
            assert!(PLUGIN.contains(&format!("\"{word}\"")), "{word}");
        }
        // one default export and nothing else: opencode 1 takes every other export for a plugin
        assert_eq!(PLUGIN.matches("export ").count(), 1);
    }

    #[test]
    fn connect_then_disconnect_is_byte_identical() {
        let dir = agents::tests::scratch("opencode-round");
        // opencode's own settings, and a plugin of the user's
        let theirs = [("opencode.json", "{\r\n\t\"$schema\": \"https://opencode.ai/config.json\"\r\n}"), ("plugins/mine.js", "export default async () => ({})\n")];
        fs::create_dir_all(dir.join("plugins")).unwrap();
        for (name, text) in theirs {
            fs::write(dir.join(name), text).unwrap();
        }
        connect_in(&dir, true).unwrap();
        assert!(is_ours(&dir.join("plugins").join(FILE)));
        connect_in(&dir, true).unwrap();
        connect_in(&dir, false).unwrap();
        for (name, text) in theirs {
            assert_eq!(fs::read(dir.join(name)).unwrap(), text.as_bytes(), "{name}");
        }
        // and nothing of ours is left
        let left: Vec<_> = fs::read_dir(dir.join("plugins")).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(left, ["mine.js"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_plugin_comes_and_goes_and_another_file_is_left_alone() {
        let dir = agents::tests::scratch("opencode");
        let file = dir.join("plugins").join(FILE);
        connect_in(&dir, true).unwrap();
        assert!(is_ours(&file));
        connect_in(&dir, true).unwrap();
        connect_in(&dir, false).unwrap();
        assert!(!file.exists());
        connect_in(&dir, false).unwrap();
        // someone else's afterglow.js
        fs::write(&file, "export default {}").unwrap();
        assert!(connect_in(&dir, true).is_err() && connect_in(&dir, false).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "export default {}");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// On this computer (needs node): `cargo test --lib live_opencode_plugin -- --ignored --nocapture`
    /// The plugin itself, loaded as opencode 1 and as opencode 2 would and
    /// fed their events: it tells the right things, once each, and leaves
    /// subagents out.
    #[test]
    #[ignore]
    fn live_opencode_plugin() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = agents::tests::scratch("opencode-live");
        fs::write(dir.join("plugin.mjs"), PLUGIN.replace(&format!(":{}/", crate::endpoint::PORT), &format!(":{port}/"))).unwrap();
        let driver = r#"
import plugin from "./plugin.mjs";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
// opencode 1: server() gives an event hook; events carry properties
const one = await plugin.server({ directory: "/work/one" });
const v1 = (type, properties) => one.event({ event: { type, properties } });
await v1("session.created", { sessionID: "kid", info: { id: "kid", parentID: "main" } });
await v1("session.status", { sessionID: "main", status: { type: "busy" } });
await wait(60);
await v1("session.status", { sessionID: "main", status: { type: "busy" } });
await v1("session.status", { sessionID: "kid", status: { type: "busy" } });
await v1("permission.asked", { id: "p", sessionID: "main", permission: "bash" });
await wait(60);
await v1("permission.replied", { sessionID: "main", requestID: "p", reply: "once" });
await wait(60);
await v1("session.idle", { sessionID: "kid" });
await v1("session.idle", { sessionID: "main" });
await wait(60);
await v1("session.idle", { sessionID: "main" });
// opencode 2: setup() subscribes; events carry data
const queue = [
  { type: "session.execution.started", data: { sessionID: "two" } },
  { type: "session.execution.failed", data: { sessionID: "two", error: { type: "x", message: "secret" } } },
  { type: "session.deleted", data: { sessionID: "two" } },
];
const ctx = { location: { directory: "C:\\work\\two" }, event: { subscribe: () => (async function* () { for (const e of queue) { yield e; await wait(60); } })() } };
const stop = await plugin.setup(ctx);
await wait(400);
stop();
"#;
        fs::write(dir.join("driver.mjs"), driver).unwrap();
        let heard = std::thread::spawn(move || agents::tests::listen(&listener, 2500));
        let out = std::process::Command::new("node").arg(dir.join("driver.mjs")).output().expect("node");
        println!("node: exit {:?} {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
        let told: Vec<(String, String, String)> = heard
            .join()
            .unwrap()
            .iter()
            .map(|body| {
                let e: Event = serde_json::from_str(body).unwrap();
                (e.session_id, e.event, e.cwd)
            })
            .collect();
        println!("{told:?}");
        let t = |s: &str, e: &str, d: &str| (s.to_string(), e.to_string(), d.to_string());
        assert_eq!(
            told,
            vec![
                t("main", "start", "/work/one"),
                t("main", "needs", "/work/one"),
                t("main", "going", "/work/one"),
                t("main", "done", "/work/one"),
                t("two", "start", r"C:\work\two"),
                t("two", "failed", r"C:\work\two"),
                t("two", "end", r"C:\work\two"),
            ]
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
