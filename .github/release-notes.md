### What's new

- **DeskPet:** a small ASCII pet for a corner of your wallpaper (Settings → corners). It mirrors your long-running jobs: busy while one runs, asking when one needs you, pleased when one finishes, upset when one fails. Its bubble names what's waiting, jobs and apps, each with a dot in its colour. Rest your cursor on it and a list of everything waiting opens, with how long ago; keep resting to mark it all seen. Click it and that job's terminal window comes to the front (Windows).
- **How a job tells you** (Settings → jobs): the edge, the desk pet, or both. With the pet, on Windows it steps out above your windows for a moment when a job has a question, fails or finishes while its corner is hidden.
- **More coding agents:** besides Claude Code, jobs can now come from Codex, Gemini CLI, Cursor, opencode and Aider. Connect each on its own Settings page, agents (next to apps); AfterGlow adds its own lines beside your settings without touching your layout, keeps a copy of the file from before, and disconnecting puts the file back exactly as it was (Claude Code's too).
- **Edge light, one segment for each thing waiting:** every job and every app gets its own stretch of the edge and keeps its place, jobs from the left and apps after a wider gap, so you can tell them apart at a glance. The thread look is a brighter line on a dark band, so it shows over light windows too. A running job is dim with a slow glint; hover a segment to see what it is, rest a second to dismiss just that one (an app is then seen, as on the wallpaper). A finished job's green leaves the edge after ten minutes (it stays in the waiting list). The four looks are four styles for the segments.
- **Favourites:** star a wallpaper on its card. Starred ones come first in Settings and get their own lines in the tray menu.
- **Shortcuts** (Settings → general, off until you record them): one to pause or resume the wallpaper, one to mark all as seen, which clears the edge and sends the desk pet back in while the waiting list keeps everything. Click a field and press the keys; if another app already uses them, AfterGlow says so and keeps your old choice.
- **Settings remembers its place:** the window reopens where you left it, at the same size, on the same screen.
- **First-run setup:** nine wallpapers to pick from, and a test message so you can see a reaction straight away.
- **Fixed:** nothing in a corner reacts while the cursor rests on a desktop icon that sits there: not the hover corners, the clock, the desk pet or the music card (resting on an icon over the card used to pause or play your music). Empty desktop in the corner works as before.

### If 0.2 doesn't suit your PC

0.1.25 stays downloadable and reads the same settings, so going back loses nothing.

1. Quit AfterGlow from its tray icon (on a Mac, its menu bar icon).
2. Download `AfterGlow_0.1.25_x64-setup.exe` (Mac: `AfterGlow_0.1.25_universal.dmg`) from the [0.1.25 release](https://github.com/wajenaqv/afterglow/releases/tag/v0.1.25) and run it over 0.2.5. If it offers to uninstall the newer version first, that's fine: leave "delete the application data" unticked.
3. Start AfterGlow. Your wallpaper, its options, apps, corners, clock and edge light are as you left them.
4. 0.1.25 will offer 0.2.5 again in the tray; nothing installs until you click it. To stop it asking, untick Settings → general → updates → "look for updates".

On a Mac, if the hover corners or the clock stop hearing the cursor after going back, allow AfterGlow again in System Settings → Privacy & Security → Accessibility (remove the old entry and add it again).

**[afterglow.heywajih.com](https://afterglow.heywajih.com)** has the install lines with a Copy button.

### Windows

Easiest: paste this into PowerShell. It downloads the installer below, installs AfterGlow for your user only (no admin) and starts it.

```powershell
irm https://raw.githubusercontent.com/wajenaqv/afterglow/main/install.ps1 | iex
```

Or download `AfterGlow_*_x64-setup.exe` below and run it. It isn't code-signed, so Windows shows "Windows protected your PC": click **More info**, then **Run anyway**. Windows may show this again even if you've let AfterGlow through before. Updating from inside AfterGlow doesn't ask.

### macOS (Apple Silicon and Intel)

Easiest: paste this into Terminal. It downloads the `.dmg` below, puts AfterGlow in Applications and opens it.

```sh
curl -fsSL https://raw.githubusercontent.com/wajenaqv/afterglow/main/install.sh | sh
```

Or download `AfterGlow_*_universal.dmg` below and drag AfterGlow to Applications. It isn't notarized by Apple, so the first time macOS says it can't check it: open **System Settings → Privacy & Security**, scroll down and click **Open Anyway**.

Want it to react to Dock badges? Switch them on in Settings → apps; macOS will ask for permission.

Quit any other live wallpaper app first, or it will cover AfterGlow.
