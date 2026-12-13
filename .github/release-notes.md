### What's new

- **Cat**, a new wallpaper: a kitten drawn only by the light on its rim, sitting in a small pool of light under a few stars. Every half minute it changes pose (sitting, a loaf, curled up asleep, a play bow), its outline carried across by drifting specks; it blinks, flicks an ear now and then and its tail sways. Or pick one pose in Settings and it keeps it. Five palettes named after real cats: Lucky (warm lamp light and monitor blue, amber eyes), Nooshie, Sylvester, Mishka and AfterGlow green. A new message lights its eyes in the app's colour; each waiting app is a firefly it watches, and resting the cursor on a firefly marks it seen.
- **Desk pets keep still:** a pet no longer jumps sideways in its corner when its job changes state. The cat taps one paw at a time as it types, and the duck types at a laptop in front of it.
- **Resting on the desk pet only looks:** it opens the list of what's waiting and no longer marks everything seen, so you can check on running work without dismissing it. Things are still marked seen on the edge or in the waiting list.
- **Fixed:** with Rendering set to GPU, wallpaper cards in Settings could stay blank while the wallpaper slept (the desktop hidden for a while). They are drawn on the CPU then.

### If 0.2 doesn't suit your PC

0.1.25 stays downloadable and reads the same settings, so going back loses nothing.

1. Quit AfterGlow from its tray icon (on a Mac, its menu bar icon).
2. Download `AfterGlow_0.1.25_x64-setup.exe` (Mac: `AfterGlow_0.1.25_universal.dmg`) from the [0.1.25 release](https://github.com/wajenaqv/afterglow/releases/tag/v0.1.25) and run it over 0.2.6. If it offers to uninstall the newer version first, that's fine: leave "delete the application data" unticked.
3. Start AfterGlow. Your wallpaper, its options, apps, corners, clock and edge light are as you left them.
4. 0.1.25 will offer 0.2.6 again in the tray; nothing installs until you click it. To stop it asking, untick Settings → general → updates → "look for updates".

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
