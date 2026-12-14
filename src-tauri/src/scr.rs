// AfterGlow.scr: what Windows runs as its screensaver (screensaver.rs makes it,
// a copy of AfterGlow's own exe beside it). Run under that name, the exe
// doesn't start the app; it answers Windows instead:
//
//   /s         start the screensaver: ask the running AfterGlow over the
//              endpoint (starting AfterGlow first if it isn't running) and wait
//              until it's over, so Windows knows when you're back (and locks
//              then, if asked to)
//   /p <hwnd>  the little preview in Windows' screensaver settings: left
//              black (AfterGlow's own Settings page shows the real thing)
//   /c, none   settings: opens Settings → screensaver
//
// Windows writes them as "/s", "/S", "/p 1234", "/c:1234".

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Some(exit code) when this run was AfterGlow.scr's; None: start the app as usual
pub fn main() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("scr")) {
        return None;
    }
    let arg = std::env::args().nth(1).unwrap_or_default().to_ascii_lowercase();
    let what = arg.trim_start_matches(['/', '-']).chars().next().unwrap_or('c');
    Some(match what {
        's' => saver(&exe),
        'p' => 0,
        _ => {
            open_settings(&exe);
            0
        }
    })
}

fn port() -> u16 {
    std::env::var("AFTERGLOW_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(crate::endpoint::PORT)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_millis(500)).timeout(Duration::from_secs(5)).build()
}

/// AfterGlow's own exe, beside the .scr
fn app_exe(scr: &std::path::Path) -> Option<PathBuf> {
    let dir = scr.parent()?;
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        name.ends_with(".exe") && name.starts_with("afterglow")
    })
}

fn running(agent: &ureq::Agent) -> bool {
    agent.get(&format!("http://127.0.0.1:{}/", port())).call().is_ok()
}

/// Start the screensaver in the running AfterGlow, and wait until it's over
fn saver(scr: &std::path::Path) -> i32 {
    let agent = agent();
    if !running(&agent) {
        let Some(exe) = app_exe(scr) else { return 1 };
        if std::process::Command::new(exe).spawn().is_err() {
            return 1;
        }
        let until = Instant::now() + Duration::from_secs(30);
        while !running(&agent) {
            if Instant::now() > until {
                return 1;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    let base = format!("http://127.0.0.1:{}", port());
    // refused (held back by a call, a fullscreen app ...): over at once
    if agent.post(&format!("{base}/command")).send_json(serde_json::json!({ "do": "screensaver", "id": "windows" })).is_err() {
        return 0;
    }
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let on = agent.get(&format!("{base}/screensaver")).call().ok().and_then(|r| r.into_json::<serde_json::Value>().ok()).and_then(|v| v["running"].as_bool());
        // AfterGlow gone, or the screensaver over
        if on != Some(true) {
            return 0;
        }
    }
}

/// Settings → screensaver, in the running AfterGlow or a new one
fn open_settings(scr: &std::path::Path) {
    if let Some(exe) = app_exe(scr) {
        let _ = std::process::Command::new(exe).arg("--page=screensaver").spawn();
    }
}

/// The page a launch asks Settings to open ("--page=screensaver"), if any
pub fn page_asked(args: &[String]) -> Option<String> {
    args.iter().find_map(|a| a.strip_prefix("--page=")).filter(|p| p.chars().all(|c| c.is_ascii_lowercase())).map(str::to_string)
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
