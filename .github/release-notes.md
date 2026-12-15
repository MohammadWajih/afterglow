### What's new

- **Screensavers.** Step away and your wallpaper fills every monitor, with a big clock in the middle and your waiting apps still lit, so you can see from across the room whether something needs you. A key, a click or a move brings the desktop back. Switch it on in Settings → screensaver (it's off until you do).
  - **Start after** 1 to 60 minutes without the keyboard or mouse, or start it now from the tray, a shortcut (Settings → general → shortcuts) or a hover corner.
  - **Lock when it ends**, like your system's own screensaver (on by default).
  - **What it shows:** the same wallpaper as the desktop, one you pick for it, or several taking turns (it starts with your favourites). Dimmer if you like, and on the main monitor only with the others black.
  - **The clock** big and centred or in a corner, in six clock styles, three sizes and the colour you like, with or without the date.
  - **Waiting apps** as lights in the wallpaper, a list readable from the sofa, both, or nothing. New messages can pulse while it runs, or wait until you're back.
  - **After a while** it can keep going, go black, or let the screen sleep; on battery it can slow down or go black. The picture shifts a few pixels now and then so nothing burns in.
  - **It holds off** while a video or call keeps the screen on, while an app is fullscreen (games, presentations) and while the microphone or camera is in use (on a Mac, the microphone).
  - **On Windows**, AfterGlow is Windows' own screensaver while this is on: Windows starts it, ends it and asks for your password, and it runs even when AfterGlow doesn't (then without your waiting apps). Turning it off, or uninstalling, puts back the screensaver you had. If it ever fails to draw twice in a row, it switches itself off and puts yours back. If your company sets the screensaver on the PC, AfterGlow uses its own timer instead and theirs still comes after.
  - **On a Mac**, AfterGlow is the screensaver: it keeps its own time and locks the Mac when it ends. If Apple's screensaver is set to start sooner, Settings tells you, and AfterGlow steps aside when Apple's starts.
- **Favourites are a `<3` now** on the wallpaper cards, instead of a star. In the tray menu they're just their names.

### If this version doesn't suit your PC

0.1.25 stays downloadable and reads the same settings, so going back loses nothing.

1. If you use the screensaver, switch it off first in Settings → screensaver (0.1.25 has none, and this puts back your old one). Then quit AfterGlow from its tray icon (on a Mac, its menu bar icon).
2. Download `AfterGlow_0.1.25_x64-setup.exe` (Mac: `AfterGlow_0.1.25_universal.dmg`) from the [0.1.25 release](https://github.com/wajenaqv/afterglow/releases/tag/v0.1.25) and run it over 0.3.0. If it offers to uninstall the newer version first, that's fine: leave "delete the application data" unticked.
3. Start AfterGlow. Your wallpaper, its options, apps, corners, clock and edge light are as you left them.
4. 0.1.25 will offer 0.3.0 again in the tray; nothing installs until you click it. To stop it asking, untick Settings → general → updates → "look for updates".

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
