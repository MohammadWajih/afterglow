### What's new

- **Under the surface**, a new wallpaper: you look up at the sea from below. Light comes through the moving surface, bends at its edge, and falls in shafts that sway with the waves. A thin strip of deep water sits at the bottom. Palettes are times of day: noon, morning, dusk, night (moonlight) and AfterGlow green, and the sun moves with each. A message spreads rings across the surface in the app's colour. Each waiting app is a band of water whose wave crests glow in its colour; rest the cursor on it to mark it seen.
- **Dashboard**, a new wallpaper: this computer's own numbers as a control panel. It shows gauges for CPU, memory, graphics and video memory, plus temperatures, network and disk, a honeycomb of cores, and charts of the last minutes. An alert panel lists waiting apps and recent messages; rest the cursor on a row to mark it seen. Everything is read on this computer and never leaves it. On a Mac it shows less for now: processor, memory, disk and uptime.
- **Hover corners hold steady:** on a Mac, the waiting list in a corner no longer flickers on and off while the cursor rests there. An empty list ("nothing waiting") is as easy to stay on as one with entries.

### If 0.2 doesn't suit your PC

0.1.25 stays downloadable and reads the same settings, so going back loses nothing.

1. Quit AfterGlow from its tray icon (on a Mac, its menu bar icon).
2. Download `AfterGlow_0.1.25_x64-setup.exe` (Mac: `AfterGlow_0.1.25_universal.dmg`) from the [0.1.25 release](https://github.com/wajenaqv/afterglow/releases/tag/v0.1.25) and run it over 0.2.7. If it offers to uninstall the newer version first, that's fine: leave "delete the application data" unticked.
3. Start AfterGlow. Your wallpaper, its options, apps, corners, clock and edge light are as you left them.
4. 0.1.25 will offer 0.2.7 again in the tray; nothing installs until you click it. To stop it asking, untick Settings → general → updates → "look for updates".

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
