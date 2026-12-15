// AfterGlow.scr: what Windows runs as its screensaver. 0.3.0's first builds
// made it (a copy of AfterGlow's own exe) and set it as Windows' screensaver;
// that froze the PC (Windows runs a screensaver on a desktop of its own, see
// screensaver.rs), so AfterGlow no longer does, and removes the file. Should a
// PC still have the old setting, the exe run under that name answers Windows
// without ever holding the screen:
//
//   /s         over at once (Windows' screensaver ends straight away)
//   /p <hwnd>  the little preview in Windows' screensaver settings: left black
//   /c, none   settings: opens Settings → screensaver
//
// Windows writes them as "/s", "/S", "/p 1234", "/c:1234".

use std::path::PathBuf;

/// Some(exit code) when this run was AfterGlow.scr's; None: start the app as usual
pub fn main() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("scr")) {
        return None;
    }
    let arg = std::env::args().nth(1).unwrap_or_default().to_ascii_lowercase();
    let what = arg.trim_start_matches(['/', '-']).chars().next().unwrap_or('c');
    Some(match what {
        's' => 0,
        'p' => 0,
        _ => {
            open_settings(&exe);
            0
        }
    })
}

/// AfterGlow's own exe, beside the .scr
fn app_exe(scr: &std::path::Path) -> Option<PathBuf> {
    let dir = scr.parent()?;
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        name.ends_with(".exe") && name.starts_with("afterglow")
    })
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
