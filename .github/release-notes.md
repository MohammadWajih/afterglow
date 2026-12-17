### New in 0.3.3

- **The desk pet steps out on a Mac too.** When a job needs you, fails or finishes while windows hide the desktop, the pet steps out above them, as it does on Windows, and never takes your keyboard. Click it and the job's app comes forward. Settings → jobs offers edge glow, desk pet or both on a Mac now. Swipe to an app's full screen and the pet goes at once.
- The waiting list and the pet's bubble say a job's state once ("tests failed", not "tests: failed failed").
- **Desk pets stand still between moods.** The duck's head jumped one character sideways when a job finished, and two of the blob's frames were a character off. They now line up in every mood.

### Fixed in 0.3.1

- **The lock screen could stop answering** if a job finished (or needed you) while the PC was locked: the desk pet stepped out on top of Windows' lock screen and took your clicks and keys, so typing your password only made Windows' error sound. The pet and the edge light now stay off the lock screen and out of the screensaver's way.
- AfterGlow no longer changes the wallpaper or the lock screen's picture while the PC is locked; it waits until you're back in.
- **A new wallpaper, event horizon:** a black hole close up, its disk drawn as streaks and clouds of light round a clean round shadow. It takes over from the black hole wallpaper, which is retired: if you had black hole showing, starred, in rotation or in your screensaver, event horizon is there instead.

### New in 0.3.0

- **Screensavers.** Step away and your wallpaper fills every monitor, with a big clock in the middle and your waiting apps still lit, so you can see from across the room whether something needs you. A key, a click or a move brings the desktop back. Switch it on in Settings → screensaver (it's off until you do).
  - **See it before it happens.** Settings → screensaver shows your own screens through the four moments of a screensaver: you step away, the screensaver, the screens off, you're back. Pick a moment to see it and change it.
  - **Any wallpaper, any clock.** The same wallpaper as your desktop, another one with its own palette and options, or several taking turns; every clock style, size and colour. Drag the clock and the names of what's waiting to where you want them.
  - **Your password, when you want it.** Every time, only if you've been away for more than 1, 5, 15 or 30 minutes, or never.
  - **Screens off** after 10 minutes to 2 hours of screensaver, or never. A video, a call or a fullscreen game holds the screensaver back. If your computer turns its screens off before the screensaver would start, Settings says so, with a link to where that's set.
  - **OLED care.** The clock and the names of what's waiting drift slowly around where you put them, so no pixel stays lit for hours. It starts on if you already use OLED care for your wallpaper.
  - **On Windows**, AfterGlow is Windows' own screensaver while this is on: Windows starts it and ends it, and it runs even when AfterGlow doesn't (then without your waiting apps). Turning it off, or uninstalling, puts back the screensaver you had. If it ever fails to draw twice in a row, it switches itself off and puts yours back. If your company sets the screensaver on the PC, AfterGlow uses its own timer instead and theirs still comes after.
  - **On a Mac**, AfterGlow is the screensaver: it keeps its own time and locks the Mac when it ends. If Apple's screensaver is set to start sooner, Settings tells you, and AfterGlow steps aside when Apple's starts.
- **Favourites are a `<3` now** on the wallpaper cards, instead of a star. In the tray menu they're just their names.
- **The waiting list puts jobs that need you first**, then failed ones, so they're never among the ones cut off by "and 3 more".
- **Windows:** if AfterGlow starts before the desktop is ready (early at sign-in, or while Explorer restarts), it now waits for it and draws, instead of showing no wallpaper until it was restarted.
- **Mac:**
  - Mission Control shows AfterGlow's picture on every desktop, not only the one you're on.
  - Less memory: pictures AfterGlow has finished with, and closed wallpaper windows, are given back (about 100 MB less after a few wallpaper changes on an M5).
  - The edge light no longer hangs in mid air for a moment after you swipe to an app's full screen.
  - Opening AfterGlow again while it's running opens its Settings.

### If this version doesn't suit your PC

0.2.7 stays downloadable and reads the same settings, so going back loses nothing.

1. If you use the screensaver, switch it off first in Settings → screensaver (0.2.7 has none, and this puts back your old one). Then quit AfterGlow from its tray icon (on a Mac, its menu bar icon).
2. Download `AfterGlow_0.2.7_x64-setup.exe` (Mac: `AfterGlow_0.2.7_universal.dmg`) from the [0.2.7 release](https://github.com/wajenaqv/afterglow/releases/tag/v0.2.7) and run it over 0.3.3. If it offers to uninstall the newer version first, that's fine: leave "delete the application data" unticked.
3. Start AfterGlow. Your wallpaper, its options, apps, corners, clock and edge light are as you left them.
4. 0.2.7 will offer 0.3.3 again in the tray; nothing installs until you click it. To stop it asking, untick Settings → general → updates → "look for updates".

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
