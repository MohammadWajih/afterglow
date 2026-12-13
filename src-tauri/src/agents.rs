// The coding agents besides Claude Code as jobs (jobs.rs): Codex CLI,
// Gemini CLI, Cursor, opencode and Aider. Each has its own connector
// (codex.rs, gemini.rs, cursor.rs, opencode.rs, aider.rs), because each has
// its own way to say what it's doing: hooks in a settings file, a plugin, a
// notification command. Claude Code's (claude.rs) came first and stands on
// its own; what the connectors share is here:
//
//   - the list for Settings → agents (`rows`) and its connect switch
//   - where a report goes once a connector has read it (`hear`): the
//     endpoint's POST /hook/<agent>
//   - the command a hook runs, which hands the agent's event to that
//     endpoint with curl (it comes with Windows and macOS)
//   - adding our hooks to a settings file beside the user's own and taking
//     out exactly those again, as text, so the file comes back byte for
//     byte as it was; never leaving half a file; a copy of the file from
//     before connecting kept beside it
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
#[cfg(test)]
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
#[cfg(test)]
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
#[cfg(test)]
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
#[cfg(test)]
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

/// The new file is written beside the old one and then swapped in, so
/// there's never half a file.
pub fn write_whole(file: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let next = beside(file, ".afterglow-new");
    fs::write(&next, bytes).map_err(|e| e.to_string())?;
    // (a file that links elsewhere stays a link)
    let target = fs::canonicalize(file).unwrap_or(file.to_path_buf());
    keep_permissions(&target, &next);
    if let Err(e) = fs::rename(&next, &target) {
        let _ = fs::remove_file(&next);
        return Err(e.to_string());
    }
    Ok(())
}

/// Where the copy of a settings file from before AfterGlow was in it is kept
pub fn copy_of(file: &Path) -> PathBuf {
    beside(file, ".before-afterglow")
}

/// How a connector changes its agent's settings file. All of it on the
/// file's text: what the user wrote keeps its layout, byte for byte.
pub struct Edit<'a> {
    /// The text with our lines added (twice is once)
    pub with: &'a dyn Fn(&str) -> Result<String, String>,
    /// The text with our lines taken out and nothing else touched
    pub without: &'a dyn Fn(&str) -> String,
    /// Are our lines in this text?
    pub connected: &'a dyn Fn(&str) -> bool,
    /// Do two texts say the same, whatever their layout?
    pub same: &'a dyn Fn(&str, &str) -> bool,
    /// Does this text hold nothing worth a file?
    pub nothing: &'a dyn Fn(&str) -> bool,
}

/// Connect (`on`) or disconnect through `file`.
///
/// Connecting keeps a copy of the file as it was (<name>.before-afterglow);
/// that copy is only ever of a file without us in it, so connecting twice
/// or disconnecting never replaces it. Disconnecting puts that very file
/// back when nothing but our lines changed since; when the user changed
/// something else meanwhile, only our lines are taken out of what's there.
/// A file that was there before connecting is never taken away; one that
/// connecting made is, once nothing of the user's is in it.
pub fn change_file(file: &Path, on: bool, edit: &Edit) -> Result<(), String> {
    let (before, existed) = match fs::read_to_string(file) {
        Ok(text) => (text, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(e.to_string()),
    };
    let copy = copy_of(file);
    if on {
        let after = (edit.with)(&before)?;
        if after == before {
            return Ok(());
        }
        if !(edit.connected)(&before) {
            if existed {
                fs::copy(file, &copy).map_err(|e| e.to_string())?;
                keep_permissions(file, &copy);
            } else {
                // (no file before us: an old copy would say otherwise)
                let _ = fs::remove_file(&copy);
            }
        }
        return write_whole(file, after.as_bytes());
    }
    if !(edit.connected)(&before) {
        return Ok(());
    }
    let after = (edit.without)(&before);
    match fs::read_to_string(&copy) {
        Ok(original) if !(edit.connected)(&original) && (edit.same)(&original, &after) => write_whole(file, original.as_bytes()),
        Ok(_) => write_whole(file, after.as_bytes()),
        Err(_) if (edit.nothing)(&after) => fs::remove_file(file).map_err(|e| e.to_string()),
        Err(_) => write_whole(file, after.as_bytes()),
    }
}

// ---- hooks in a JSON file, changed as text ----
//
// Writing a JSON file out again from what was read would lose the user's
// layout (their indent, their line endings, what they kept on one line).
// So the file is scanned for where each value starts and ends, and our
// hooks go in and come out as pieces of text.

/// One value in a JSON text: where it is and, for an object or a list,
/// what's in it
struct Node {
    start: usize,
    end: usize,
    inside: Inside,
}

enum Inside {
    /// Each member: its key, where the key starts, its value
    Object(Vec<(String, usize, Node)>),
    List(Vec<Node>),
    Other,
}

impl Node {
    fn member(&self, key: &str) -> Option<&Node> {
        match &self.inside {
            Inside::Object(members) => members.iter().find(|m| m.0 == key).map(|m| &m.2),
            _ => None,
        }
    }

    /// Where each thing in an object or a list starts and ends (a member
    /// from its key)
    fn spans(&self) -> Vec<(usize, usize)> {
        match &self.inside {
            Inside::Object(members) => members.iter().map(|m| (m.1, m.2.end)).collect(),
            Inside::List(items) => items.iter().map(|n| (n.start, n.end)).collect(),
            Inside::Other => Vec::new(),
        }
    }
}

fn skip_space(b: &[u8], mut at: usize) -> usize {
    while at < b.len() && matches!(b[at], b' ' | b'\t' | b'\r' | b'\n') {
        at += 1;
    }
    at
}

/// The place after the string that opens at `at`
fn string_end(b: &[u8], at: usize) -> Option<usize> {
    if b.get(at) != Some(&b'"') {
        return None;
    }
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// The value that starts at `at`, which moves past it
fn scan_value(text: &str, at: &mut usize) -> Option<Node> {
    let b = text.as_bytes();
    let start = *at;
    match *b.get(start)? {
        b'{' => {
            let mut members = Vec::new();
            *at = skip_space(b, start + 1);
            if b.get(*at) == Some(&b'}') {
                *at += 1;
                return Some(Node { start, end: *at, inside: Inside::Object(members) });
            }
            loop {
                let key_at = *at;
                let key_end = string_end(b, key_at)?;
                let key: String = serde_json::from_str(&text[key_at..key_end]).ok()?;
                *at = skip_space(b, key_end);
                if b.get(*at) != Some(&b':') {
                    return None;
                }
                *at = skip_space(b, *at + 1);
                let value = scan_value(text, at)?;
                members.push((key, key_at, value));
                *at = skip_space(b, *at);
                match *b.get(*at)? {
                    b',' => *at = skip_space(b, *at + 1),
                    b'}' => {
                        *at += 1;
                        return Some(Node { start, end: *at, inside: Inside::Object(members) });
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            let mut items = Vec::new();
            *at = skip_space(b, start + 1);
            if b.get(*at) == Some(&b']') {
                *at += 1;
                return Some(Node { start, end: *at, inside: Inside::List(items) });
            }
            loop {
                items.push(scan_value(text, at)?);
                *at = skip_space(b, *at);
                match *b.get(*at)? {
                    b',' => *at = skip_space(b, *at + 1),
                    b']' => {
                        *at += 1;
                        return Some(Node { start, end: *at, inside: Inside::List(items) });
                    }
                    _ => return None,
                }
            }
        }
        b'"' => {
            *at = string_end(b, start)?;
            Some(Node { start, end: *at, inside: Inside::Other })
        }
        _ => {
            while *at < b.len() && !matches!(b[*at], b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n') {
                *at += 1;
            }
            (*at > start).then_some(Node { start, end: *at, inside: Inside::Other })
        }
    }
}

/// A whole JSON text (it may start with a byte-order mark)
fn scan(text: &str) -> Option<Node> {
    let b = text.as_bytes();
    let mut at = skip_space(b, if text.starts_with('\u{feff}') { 3 } else { 0 });
    let node = scan_value(text, &mut at)?;
    (skip_space(b, at) == b.len()).then_some(node)
}

/// A JSON text as an object: an empty one is {}, a broken one is None
pub fn json_of(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Some(json!({}));
    }
    match serde_json::from_str(text) {
        Ok(v @ Value::Object(_)) => Some(v),
        _ => None,
    }
}

/// The two shapes a hooks file comes in (see "hooks in a JSON file")
#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Grouped,
    Flat,
}

/// What to take out so that the things marked `gone` leave an object or a
/// list (`whole`: its brackets) together with their commas
fn cut(whole: (usize, usize), things: &[(usize, usize)], gone: &[bool], spans: &mut Vec<(usize, usize)>) {
    if !gone.contains(&true) {
        return;
    }
    let Some(first) = gone.iter().position(|g| !g) else {
        // all of them: everything between the brackets
        spans.push((whole.0 + 1, whole.1 - 1));
        return;
    };
    if first > 0 {
        spans.push((things[0].0, things[first].0));
    }
    for i in first + 1..things.len() {
        if gone[i] {
            spans.push((things[i - 1].1, things[i].1));
        }
    }
}

/// The text without our hooks: the same as `grouped_without` or
/// `flat_without` would leave, but everything else stays as it was typed
pub fn text_without(text: &str, mark: &str, shape: Shape) -> String {
    let mut spans = Vec::new();
    let ours = |n: &Node| serde_json::from_str::<Value>(&text[n.start..n.end]).is_ok_and(|v| is_ours(&v, mark));
    let Some(root) = scan(text) else { return text.to_string() };
    let Some(hooks) = root.member("hooks") else { return text.to_string() };
    let Inside::Object(events) = &hooks.inside else { return text.to_string() };
    let mut touched = false;
    let mut events_gone = Vec::new();
    for (_, _, list) in events {
        let Inside::List(items) = &list.inside else {
            events_gone.push(false);
            continue;
        };
        let mut mine = false;
        let mut items_gone = Vec::new();
        for item in items {
            if shape == Shape::Flat {
                items_gone.push(ours(item));
                continue;
            }
            // a group goes when all its handlers were ours
            let Some(handlers) = item.member("hooks").filter(|h| matches!(h.inside, Inside::List(_))) else {
                items_gone.push(false);
                continue;
            };
            let places = handlers.spans();
            let gone: Vec<bool> = match &handlers.inside {
                Inside::List(h) => h.iter().map(&ours).collect(),
                _ => Vec::new(),
            };
            mine |= gone.contains(&true);
            let all = gone.contains(&true) && !gone.contains(&false);
            if !all {
                cut((handlers.start, handlers.end), &places, &gone, &mut spans);
            }
            items_gone.push(all);
        }
        mine |= items_gone.contains(&true);
        // an event goes when we emptied it
        let all = mine && !items_gone.contains(&false);
        if !all {
            cut((list.start, list.end), &list.spans(), &items_gone, &mut spans);
        }
        touched |= mine;
        events_gone.push(all);
    }
    if shape == Shape::Grouped && touched && !events_gone.contains(&false) {
        // and "hooks" itself, when we emptied that
        let places = root.spans();
        let gone: Vec<bool> = places.iter().map(|p| p.1 == hooks.end).collect();
        cut((root.start, root.end), &places, &gone, &mut spans);
    } else {
        cut((hooks.start, hooks.end), &hooks.spans(), &events_gone, &mut spans);
    }
    spans.sort();
    let mut out = text.to_string();
    for (from, to) in spans.into_iter().rev() {
        out.replace_range(from..to, "");
    }
    out
}

/// The spaces and tabs a line starts with
fn lead(text: &str, at: usize) -> &str {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let rest = &text[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// `value` written out the way the file is: its lines start with `indent`,
/// one level deeper is one more `unit`, lines end with `nl`
fn written(value: &Value, indent: &str, unit: &str, nl: &str) -> String {
    let pretty = serde_json::to_string_pretty(value).unwrap_or_default();
    let mut out = String::new();
    for (i, line) in pretty.lines().enumerate() {
        let body = line.trim_start_matches(' ');
        if i > 0 {
            out.push_str(nl);
            out.push_str(indent);
        }
        // (serde_json indents by two spaces a level)
        out.push_str(&unit.repeat((line.len() - body.len()) / 2));
        out.push_str(body);
    }
    out
}

/// `value` (under `key`, in an object) as the last thing in the object or
/// list `into`, laid out like what's around it
fn text_add(text: &str, into: &Node, key: Option<&str>, value: &Value) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // one level of indent: what the file's first indented line starts with
    let unit = text.lines().map(|l| &l[..l.len() - l.trim_start_matches([' ', '\t']).len()]).find(|l| !l.is_empty()).unwrap_or("  ");
    let name = key.map(|k| format!("{}: ", Value::from(k))).unwrap_or_default();
    let on_one_line = |value: &Value| format!("{name}{value}");
    let mut out = text.to_string();
    match into.spans().last() {
        Some(&(start, end)) => {
            let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let own_line = text[line..start].chars().all(|c| c == ' ' || c == '\t');
            let piece = if own_line {
                let indent = &text[line..start];
                format!(",{nl}{indent}{name}{}", written(value, indent, unit, nl))
            } else {
                // the things here share a line: so does ours
                format!(", {}", on_one_line(value))
            };
            out.insert_str(end, &piece);
        }
        None => {
            // nothing in it yet. A file that is all one line stays one.
            let piece = if !text.trim_end().contains('\n') && text.trim().len() > 2 {
                on_one_line(value)
            } else {
                let base = lead(text, into.start);
                let indent = format!("{base}{unit}");
                format!("{nl}{indent}{name}{}{nl}{base}", written(value, &indent, unit, nl))
            };
            out.replace_range(into.start + 1..into.end - 1, &piece);
        }
    }
    out
}

/// A connector's hooks in a JSON file
pub struct Hooks<'a> {
    pub mark: String,
    pub shape: Shape,
    /// What goes into which event's list: a group (grouped) or a handler (flat)
    pub add: Vec<(&'a str, Value)>,
    /// A file we make starts by saying its format's version
    pub version: bool,
    /// The file stays even with nothing in it (it's the agent's settings file)
    pub keeps_file: bool,
}

/// The text with our hooks added, each to its event (ours taken out first,
/// so twice is once)
pub fn text_with(text: &str, hooks: &Hooks) -> Result<String, String> {
    let odd = "its hooks aren't in the usual form, so they were left alone";
    let was = text;
    let mut text = text_without(text, &hooks.mark, hooks.shape);
    let new = text.trim_start_matches('\u{feff}').trim().is_empty();
    if new {
        text = "{}".to_string();
    }
    let root = scan(&text).ok_or(odd)?;
    let Inside::Object(top) = &root.inside else { return Err(odd.into()) };
    if hooks.version && top.is_empty() {
        text = text_add(&text, &root, Some("version"), &json!(1));
    }
    let root = scan(&text).ok_or(odd)?;
    if root.member("hooks").is_none() {
        text = text_add(&text, &root, Some("hooks"), &json!({}));
    }
    for (event, item) in &hooks.add {
        let root = scan(&text).ok_or(odd)?;
        let list = root.member("hooks").filter(|h| matches!(h.inside, Inside::Object(_))).ok_or(odd)?;
        text = match list.member(event) {
            None => text_add(&text, list, Some(event), &json!([item])),
            Some(items) if matches!(items.inside, Inside::List(_)) => text_add(&text, items, None, item),
            Some(_) => return Err(odd.into()),
        };
    }
    if new {
        text.push('\n');
    }
    // already connected, and just so: the file stays as it is
    if has_ours(was, &hooks.mark, hooks.shape) && json_of(was) == json_of(&text) {
        return Ok(was.to_string());
    }
    Ok(text)
}

/// Is this text nothing but a version and an empty list of hooks?
fn holds_nothing(text: &str) -> bool {
    json_of(text).and_then(|v| v.as_object().map(|o| o.iter().all(|(k, v)| k == "version" || (k == "hooks" && v.as_object().is_some_and(|h| h.is_empty()))))).unwrap_or(false)
}

fn has_ours(text: &str, mark: &str, shape: Shape) -> bool {
    json_of(text).is_some_and(|v| if shape == Shape::Grouped { grouped_connected(&v, mark) } else { flat_connected(&v, mark) })
}

/// Does `after` (a file with our hooks taken out) say what `original` (the
/// file from before connecting) says? Connecting can leave an empty "hooks"
/// behind, and a "version" in a file that had none.
fn same_but_ours(original: &str, after: &str, version: bool) -> bool {
    let (Some(mut a), Some(mut b)) = (json_of(original), json_of(after)) else { return false };
    for v in [&mut a, &mut b] {
        if v["hooks"].as_object().is_some_and(|h| h.is_empty()) {
            v.as_object_mut().unwrap().shift_remove("hooks");
        }
    }
    if version && a.get("version").is_none() {
        b.as_object_mut().unwrap().shift_remove("version");
    }
    a == b
}

/// Connect or disconnect a connector whose hooks live in the JSON `file`
pub fn connect_hooks(file: &Path, on: bool, hooks: &Hooks) -> Result<(), String> {
    // (a broken file is left alone)
    read_json(file)?;
    change_file(
        file,
        on,
        &Edit {
            with: &|text| text_with(text, hooks),
            without: &|text| text_without(text, &hooks.mark, hooks.shape),
            connected: &|text| has_ours(text, &hooks.mark, hooks.shape),
            same: &|original, after| same_but_ours(original, after, hooks.version),
            nothing: &|text| !hooks.keeps_file && holds_nothing(text),
        },
    )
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

// ---- Settings → agents ----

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
    fn a_file_is_swapped_in_whole() {
        let dir = scratch("swap");
        let file = dir.join("deep").join("hooks.json");
        write_whole(&file, b"one").unwrap();
        write_whole(&file, b"two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert!(!dir.join("deep").join("hooks.json.afterglow-new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Settings files as people and tools write them: every layout must
    /// come back byte for byte
    pub const JSON_SAMPLES: &[&str] = &[
        // a file with nothing of its own about hooks
        "{\n  \"theme\": \"Default\"\n}\n",
        // Windows line endings, four spaces, no hooks
        "{\r\n    \"theme\": \"Default\",\r\n    \"selectedAuthType\": \"oauth-personal\"\r\n}\r\n",
        // hooks of the user's own, partly on one line (grouped)
        "{\n  \"hooks\": {\n    \"Stop\": [\n      { \"hooks\": [ { \"type\": \"command\", \"command\": \"echo mine\" } ] }\n    ]\n  }\n}\n",
        // and flat, with tabs and no line at the end
        "{\n\t\"version\": 1,\n\t\"hooks\": {\n\t\t\"stop\": [\n\t\t\t{ \"command\": \"./audit.sh\" }\n\t\t]\n\t}\n}",
        // all on one line
        "{\"version\":1,\"hooks\":{\"stop\":[{\"command\":\"./audit.sh\"}]},\"x\":[1,2]}",
        // an empty list of hooks, spaced oddly, with a byte-order mark
        "\u{feff}{ \"version\" : 1 , \"hooks\" : { } }\n",
        // text that looks like JSON inside strings
        "{\n  \"note\": \"a \\\"quoted\\\" } ] , brace\",\n  \"hooks\": {\n    \"enabled\": true\n  }\n}\n",
        // nothing at all, and nothing but an empty object
        "",
        "{}",
    ];

    /// For each sample: the file holds it, `connect(true)` (twice) then
    /// `connect(false)` and the file is the sample again, byte for byte;
    /// the copy kept beside it is the sample too, never the connected file.
    pub fn round_trips(file: &Path, samples: &[&str], connect: &dyn Fn(bool)) {
        for sample in samples {
            fs::write(file, sample).unwrap();
            connect(true);
            // (read as text: the bytes are compared, and a failure can be read)
            let read = |f: &Path| String::from_utf8(fs::read(f).unwrap()).unwrap();
            let on = read(file);
            assert_ne!(on, *sample, "connecting changed nothing");
            assert_eq!(read(&copy_of(file)), *sample, "the copy");
            connect(true);
            assert_eq!(read(file), on, "connecting twice");
            connect(false);
            assert_eq!(read(file), *sample, "disconnecting");
            assert_eq!(read(&copy_of(file)), *sample, "the copy after disconnecting");
            connect(false);
            assert_eq!(read(file), *sample, "disconnecting twice");
        }
    }

    fn sample_hooks(shape: Shape) -> Hooks<'static> {
        let handler = json!({ "command": hook_command("codex"), "timeout": 3 });
        let item = if shape == Shape::Grouped { json!({ "hooks": [handler] }) } else { handler };
        Hooks { mark: mark("codex"), shape, add: vec![("Stop", item.clone()), ("stop", item.clone()), ("SessionEnd", item)], version: false, keeps_file: false }
    }

    /// Without the copy to go back to (the user changed something else
    /// while connected), taking our text out still leaves every sample as
    /// it was typed, and says what the plain JSON way says.
    #[test]
    fn our_hooks_go_in_and_out_as_text() {
        for shape in [Shape::Grouped, Shape::Flat] {
            let hooks = sample_hooks(shape);
            for sample in JSON_SAMPLES {
                let on = text_with(sample, &hooks).unwrap();
                assert!(has_ours(&on, &hooks.mark, shape), "{sample:?}");
                assert_eq!(text_with(&on, &hooks).unwrap(), on, "twice is once: {sample:?}");
                // the same JSON as adding to the parsed file
                let events: Vec<&str> = hooks.add.iter().map(|a| a.0).collect();
                let (plain, plain_off) = if shape == Shape::Grouped {
                    let on = grouped_with(json_of(sample).unwrap(), &hooks.mark, hooks.add.clone()).unwrap();
                    (on.clone(), grouped_without(on, &hooks.mark))
                } else {
                    let on = flat_with(json_of(sample).unwrap(), &hooks.mark, &events, hooks.add[0].1.clone()).unwrap();
                    (on.clone(), flat_without(on, &hooks.mark))
                };
                assert_eq!(json_of(&on).unwrap(), plain, "{sample:?}");
                // and out again
                let off = text_without(&on, &hooks.mark, shape);
                assert_eq!(json_of(&off).unwrap(), plain_off, "{sample:?}");
                assert!(same_but_ours(sample, &off, false), "{sample:?}");
                // byte for byte the sample, where it had hooks to add to (an
                // empty file, or an empty "hooks", only the copy brings back)
                if sample.contains("\"hooks\"") && !sample.contains("{ }") {
                    assert_eq!(off, *sample);
                }
            }
        }
    }

    #[test]
    fn something_else_changed_while_connected() {
        let dir = scratch("edited");
        let file = dir.join("settings.json");
        let hooks = sample_hooks(Shape::Grouped);
        let theirs = "{\r\n    \"theme\": \"Default\",\r\n    \"hooks\": {\r\n        \"Stop\": [ { \"hooks\": [ { \"command\": \"echo mine\" } ] } ]\r\n    }\r\n}\r\n";
        fs::write(&file, theirs).unwrap();
        connect_hooks(&file, true, &hooks).unwrap();
        // the user changes a setting of their own in the connected file
        let on = fs::read_to_string(&file).unwrap();
        assert!(on.contains("\"theme\": \"Default\""));
        fs::write(&file, on.replace("\"Default\"", "\"Dark\"")).unwrap();
        connect_hooks(&file, false, &hooks).unwrap();
        // their change stays, our lines are gone, the layout is theirs
        assert_eq!(fs::read_to_string(&file).unwrap(), theirs.replace("\"Default\"", "\"Dark\""));
        // the copy is still the file from before connecting
        assert_eq!(fs::read_to_string(copy_of(&file)).unwrap(), theirs);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_file_is_written_the_usual_way() {
        let hooks = Hooks { version: true, ..sample_hooks(Shape::Flat) };
        let made = text_with("", &hooks).unwrap();
        let events: Vec<&str> = hooks.add.iter().map(|a| a.0).collect();
        let plain = flat_with(json!({ "version": 1 }), &hooks.mark, &events, hooks.add[0].1.clone()).unwrap();
        assert_eq!(made, serde_json::to_string_pretty(&plain).unwrap() + "\n");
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
        fs::write(&file, "{}").unwrap();
        connect_hooks(&file, true, &sample_hooks(Shape::Grouped)).unwrap();
        let mode = |f: &Path| fs::metadata(f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&copy_of(&file)), 0o600);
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
