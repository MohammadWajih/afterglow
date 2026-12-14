// Commands from the local endpoint (endpoint.rs, POST /command), for buttons
// such as a Stream Deck's:
//
//   {"do":"pause"}   {"do":"resume"}   {"do":"toggle-pause"}
//   {"do":"next"}    {"do":"previous"} {"do":"wallpaper","id":"sakura"}
//   {"do":"screensaver"}  (AfterGlow.scr sends it with "id":"windows" when Windows starts it)
//
// next and previous go through the rotation's list (every wallpaper when it
// names none), whether or not rotation is on.

use std::sync::atomic::Ordering;

use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::host::{self, Host};
use crate::{extras, settings};

#[derive(Deserialize)]
pub struct Command {
    /// `do` is a Rust keyword, so the field has another name here
    #[serde(rename = "do")]
    pub action: String,
    /// "wallpaper" only: which one
    #[serde(default)]
    pub id: Option<String>,
}

pub fn handle(app: &AppHandle, cmd: Command) -> Result<(), String> {
    match cmd.action.as_str() {
        "pause" => host::set_paused(app.clone(), true),
        "resume" => host::set_paused(app.clone(), false),
        "toggle-pause" => {
            let on = app.state::<Host>().user_paused.load(Ordering::Relaxed);
            host::set_paused(app.clone(), !on);
        }
        "next" => extras::step_wallpaper(app, true)?,
        "previous" => extras::step_wallpaper(app, false)?,
        "wallpaper" => settings::choose(app, &cmd.id.unwrap_or_default(), None)?,
        "screensaver" => {
            let by = if cmd.id.as_deref() == Some("windows") { crate::screensaver::By::Windows } else { crate::screensaver::By::Hand };
            crate::screensaver::start(app, by)?
        }
        _ => return Err("do: pause, resume, toggle-pause, next, previous, wallpaper (with id) or screensaver".into()),
    }
    crate::alog!("afterglow: command {}", cmd.action);
    Ok(())
}
