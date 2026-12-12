// Finding and raising a job's window (Windows), for "click the pet to jump
// to its terminal" (jobs.rs).
//
// A job reports with curl or from a plugin, over a local connection. While
// that connection is open, Windows knows which process holds its other end.
// From there it's up through that process's parents (curl, the agent, its
// shell, the terminal) to the nearest one with a window you can see: that
// window is the job's home.
//
// A shell inside Windows Terminal has no window of its own to see, and the
// terminal needn't be its parent (Windows hands a console started from
// Explorer to the terminal by itself). But each such shell has a hidden
// console window, and the terminal makes its own window the owner of it:
// that's how the right terminal window is found, also among several.
//
// A terminal with tabs is one window: the window comes forward, not the tab.

use super::Home;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND};
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_CONNECTIONS};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How far up a process's parents to look
const UP: usize = 16;

/// Is the main mouse button down now? (the wallpaper takes no mouse events:
/// host.rs looks for clicks on the desktop this way). Only "down now", not
/// "pressed since the last look": a press already let go may have closed the
/// menu or window it landed on, and would then look like one on the desktop.
pub fn main_button_down() -> bool {
    unsafe {
        // (left-handed mice swap the buttons)
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        // the top bit: down now
        (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0
    }
}

/// The window in front, as a number (0: none)
pub fn front_window() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// The process at the other end of a local connection to us, by its port
fn peer_process(port: u16) -> Option<u32> {
    const IPV4: u32 = 2;
    // 127.0.0.1 as the table has it: the endpoint only listens there
    const LOOPBACK: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
    let mut size = 0u32;
    unsafe {
        // asked twice: first for how big the table is
        GetExtendedTcpTable(None, &mut size, false, IPV4, TCP_TABLE_OWNER_PID_CONNECTIONS, 0);
        let mut table = vec![0u32; size as usize / 4 + 64];
        size = (table.len() * 4) as u32;
        if GetExtendedTcpTable(Some(table.as_mut_ptr().cast()), &mut size, false, IPV4, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) != 0 {
            return None;
        }
        // a count, then rows of six numbers: state, local address, local port,
        // remote address, remote port, process (ports in network order)
        let me = GetCurrentProcessId();
        let rows = (table[0] as usize).min((table.len() - 1) / 6);
        (0..rows).map(|i| &table[1 + i * 6..7 + i * 6]).find(|row| row[1] == LOOPBACK && u16::from_be(row[2] as u16) == port && row[5] != me && row[5] != 0).map(|row| row[5])
    }
}

/// Every process: (id, parent, program name in lower case)
fn processes() -> Vec<(u32, u32, String)> {
    let mut all = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let n = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..n]).to_lowercase()));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// When a process started (None: it can't be asked)
fn born(pid: u32) -> Option<u64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut start, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(process, &mut start, &mut exit, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| ((start.dwHighDateTime as u64) << 32) | start.dwLowDateTime as u64)
    }
}

/// A process and its parents, nearest first, up to (not including) Explorer,
/// AfterGlow itself or a parent that can't be one. `born`: when a process
/// started: Windows uses process ids again, so a "parent" younger than its
/// child only has its number.
fn family(start: u32, me: u32, all: &[(u32, u32, String)], born: &dyn Fn(u32) -> Option<u64>) -> Vec<u32> {
    let mut line = Vec::new();
    let mut at = start;
    while line.len() < UP {
        let Some((pid, parent, name)) = all.iter().find(|p| p.0 == at) else { break };
        if *pid == 0 || *pid == me || name == "explorer.exe" || line.contains(pid) {
            break;
        }
        line.push(*pid);
        match (born(*pid), born(*parent)) {
            (Some(child), Some(older)) if older <= child => at = *parent,
            _ => break,
        }
    }
    line
}

/// A window you could switch to: (handle, its process, its title)
struct Window {
    handle: isize,
    pid: u32,
    title: String,
}

/// The windows on screen, front to back: visible, with a title, not owned by
/// another window and not a tool window
fn windows_on_screen() -> Vec<Window> {
    let mut found = Vec::new();
    unsafe {
        let mut next = GetTopWindow(None);
        while let Ok(hwnd) = next {
            if hwnd.is_invalid() || found.len() >= 2000 {
                break;
            }
            let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(hwnd).as_bool() && !tool && !owned {
                let mut text = [0u16; 256];
                let n = GetWindowTextW(hwnd, &mut text) as usize;
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if n > 0 && pid != 0 {
                    found.push(Window { handle: hwnd.0 as isize, pid, title: String::from_utf16_lossy(&text[..n]) });
                }
            }
            next = GetWindow(hwnd, GW_HWNDNEXT);
        }
    }
    found
}

/// The shells inside a terminal: (the shell's process, its terminal's
/// window). A shell's hidden console window says which window owns it.
fn consoles() -> Vec<(u32, Home)> {
    let mut found = Vec::new();
    unsafe {
        let mut after: Option<HWND> = None;
        while let Ok(hwnd) = FindWindowExW(None, after, windows::core::w!("PseudoConsoleWindow"), None) {
            if hwnd.is_invalid() || found.len() >= 500 {
                break;
            }
            after = Some(hwnd);
            let owner = GetAncestor(hwnd, GA_ROOTOWNER);
            let (mut shell, mut terminal) = (0u32, 0u32);
            GetWindowThreadProcessId(hwnd, Some(&mut shell));
            if !owner.is_invalid() && owner != hwnd && IsWindowVisible(owner).as_bool() && GetWindowThreadProcessId(owner, Some(&mut terminal)) != 0 {
                found.push((shell, (owner.0 as isize, terminal)));
            }
        }
    }
    found
}

/// The window of the nearest process in `line` that has one: its terminal's
/// when it is a shell inside one (`consoles`), else its own. When it has
/// several of its own (an editor with a window per project): the one in
/// front if it is one of them (a prompt was just typed there), else one
/// whose title has `hint` (the project's folder), else its frontmost.
fn pick(line: &[u32], windows: &[Window], consoles: &[(u32, Home)], front: isize, hint: &str) -> Option<Home> {
    let hint = hint.trim().to_lowercase();
    for pid in line {
        if let Some((_, terminal)) = consoles.iter().find(|c| c.0 == *pid) {
            return Some(*terminal);
        }
        let mine: Vec<&Window> = windows.iter().filter(|w| w.pid == *pid).collect();
        if mine.is_empty() {
            continue;
        }
        let w = mine
            .iter()
            .find(|w| w.handle == front)
            .or_else(|| mine.iter().find(|w| !hint.is_empty() && w.title.to_lowercase().contains(&hint)))
            .unwrap_or(&mine[0]);
        return Some((w.handle, w.pid));
    }
    None
}

/// The window a report came from: `port` is the other end's port of its
/// connection to our endpoint, which must still be open. `hint`: a word its
/// title may have (the project's folder).
pub fn window_of_peer(port: u16, hint: &str) -> Option<Home> {
    let start = peer_process(port)?;
    let line = family(start, unsafe { GetCurrentProcessId() }, &processes(), &born);
    pick(&line, &windows_on_screen(), &consoles(), front_window(), hint)
}

/// Is this window in front within a moment? (Windows switches a little
/// after it's asked to, and says "none" in between)
fn arrives(hwnd: HWND) -> bool {
    for _ in 0..15 {
        if unsafe { GetForegroundWindow() } == hwnd {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// Bring a job's window in front (un-minimised). False when it has gone, or
/// when Windows wouldn't let it take the front: then its taskbar button
/// flashes instead.
pub fn bring_forward(home: Home) -> bool {
    let hwnd = HWND(home.0 as *mut core::ffi::c_void);
    unsafe {
        let mut pid = 0u32;
        // (window numbers are used again too: it must still be that process's)
        if !IsWindow(Some(hwnd)).as_bool() || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid != home.1 {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            // (not ShowWindow: that waits for the window, and one that hangs would hang us)
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd).as_bool() && arrives(hwnd) {
            return true;
        }
        // Windows only lets the app you're using change what's in front:
        // join the front window's input for a moment, as task switchers do
        let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        if front != 0 && front != me {
            let _ = AttachThreadInput(me, front, true);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(me, front, false);
            if arrives(hwnd) {
                return true;
            }
        }
        let flash = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 3, dwTimeout: 0 };
        let _ = FlashWindowEx(&flash);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<(u32, u32, String)> {
        [(4, 0, "system"), (20, 4, "explorer.exe"), (100, 20, "windowsterminal.exe"), (110, 100, "pwsh.exe"), (120, 110, "claude.exe"), (130, 120, "curl.exe"), (50, 20, "afterglow.exe"), (60, 50, "curl.exe")]
            .into_iter()
            .map(|(pid, parent, name)| (pid, parent, name.to_string()))
            .collect()
    }
    /// (older processes have smaller numbers here)
    fn age(pid: u32) -> Option<u64> {
        Some(1000 - pid as u64).filter(|_| pid != 0)
    }
    fn young(pid: u32) -> Option<u64> {
        Some(pid as u64)
    }
    fn window(handle: isize, pid: u32, title: &str) -> Window {
        Window { handle, pid, title: title.into() }
    }

    #[test]
    fn up_from_curl_to_the_terminal_and_no_further() {
        // curl, the agent, its shell, the terminal; not Explorer
        assert_eq!(family(130, 50, &all(), &young), vec![130, 120, 110, 100]);
        // our own process ends the line (a test from inside AfterGlow)
        assert_eq!(family(60, 50, &all(), &young), vec![60]);
        // a parent younger than its child only has its number
        assert_eq!(family(130, 50, &all(), &age), vec![130]);
        // a process that has gone
        assert!(family(7, 50, &all(), &young).is_empty());
    }

    #[test]
    fn the_nearest_process_with_a_window_is_home() {
        let line = [130, 120, 110, 100];
        let windows = [window(1, 20, "Documents"), window(2, 100, "PowerShell"), window(3, 100, "afterglow - cargo test")];
        // its frontmost window
        assert_eq!(pick(&line, &windows, &[], 0, ""), Some((2, 100)));
        // the one named after the project
        assert_eq!(pick(&line, &windows, &[], 0, "AfterGlow"), Some((3, 100)));
        // the one in front wins: the prompt was just typed there
        assert_eq!(pick(&line, &windows, &[], 2, "afterglow"), Some((2, 100)));
        // someone else's window in front changes nothing
        assert_eq!(pick(&line, &windows, &[], 1, ""), Some((2, 100)));
        // an old console window belongs to the shell itself: nearer than the terminal
        let console = [window(2, 100, "Terminal"), window(9, 110, "pwsh")];
        assert_eq!(pick(&line, &console, &[], 0, ""), Some((9, 110)));
        assert_eq!(pick(&line, &[window(1, 20, "Documents")], &[], 1, ""), None);
        // a shell inside a terminal: the terminal window that holds it, whichever is in front,
        // and also when the terminal isn't one of its parents
        let inside = [(110, (3, 100)), (555, (2, 100))];
        assert_eq!(pick(&line, &windows, &inside, 2, ""), Some((3, 100)));
        assert_eq!(pick(&[130, 120, 110], &[], &[(110, (7, 300))], 0, ""), Some((7, 300)));
    }

    /// On this PC: `cargo test --lib live_jump -- --ignored --nocapture`
    /// (opens a console window as you would, which connects to a local port;
    /// finds that window from the connection and brings it forward)
    #[test]
    #[ignore]
    fn live_jump() {
        use std::io::Read;
        use std::os::windows::process::CommandExt;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "start", "afterglow jump test", "cmd.exe", "/c", &format!("curl.exe -s -m 6 http://127.0.0.1:{port}/x")])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        let (mut stream, peer) = listener.accept().unwrap();
        let mut head = [0u8; 64];
        let _ = stream.read(&mut head);
        // (give the new window a moment to show)
        std::thread::sleep(std::time::Duration::from_millis(800));
        let took = std::time::Instant::now();
        let pid = peer_process(peer.port());
        let line = pid.map(|p| family(p, unsafe { GetCurrentProcessId() }, &processes(), &born)).unwrap_or_default();
        let home = window_of_peer(peer.port(), "jump test");
        println!("peer process {pid:?}, family {line:?}, home {home:?}, in {} ms", took.elapsed().as_millis());
        let names: Vec<String> = processes().into_iter().filter(|p| line.contains(&p.0)).map(|p| p.2).collect();
        println!("family names: {names:?}");
        if let Some(home) = home {
            let title = windows_on_screen().into_iter().find(|w| w.handle == home.0).map(|w| w.title);
            println!("its window: {title:?}");
            // something else in front first, so coming forward shows; and back as it was after
            let was = windows_on_screen().into_iter().find(|w| w.handle != home.0).map(|w| (w.handle, w.pid));
            if let Some(was) = was {
                bring_forward(was);
            }
            println!("in front before: {}", front_window() == home.0);
            let came = bring_forward(home);
            println!("came forward: {came}");
            if let Some(was) = was {
                bring_forward(was);
            }
            assert!(came, "its window didn't come forward");
        }
        drop(stream);
        let _ = child.wait();
        assert!(pid.is_some(), "the peer's process wasn't found");
        assert!(home.is_some(), "its window wasn't found");
    }
}
