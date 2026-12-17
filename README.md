<p align="center"><img src="assets/readme/banner.svg" alt="AfterGlow: live ASCII wallpapers that glow with what's waiting for you" width="100%"></p>

<p align="center">
  <a href="https://github.com/wajenaqv/afterglow/releases/latest"><img alt="latest release" src="https://img.shields.io/github/v/release/wajenaqv/afterglow?style=flat-square&label=release&labelColor=000000&color=33ff99"></a>
  <img alt="macOS and Windows" src="https://img.shields.io/badge/macos%20%7C%20windows-33ff99?style=flat-square&labelColor=000000&label=runs%20on">
  <img alt="Tauri v2" src="https://img.shields.io/badge/tauri%20v2-7dffc0?style=flat-square&labelColor=000000&label=built%20with">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/MIT-4d8f6e?style=flat-square&labelColor=000000&label=license"></a>
</p>

<p align="center">
  <b><a href="https://afterglow.heywajih.com">Website</a></b> ·
  <a href="#-install">Install</a> ·
  <a href="#-what-it-does">What it does</a> ·
  <a href="#-screensaver">Screensaver</a> ·
  <a href="#-make-it-yours">Make it yours</a> ·
  <a href="#-for-developers">For developers</a> ·
  <a href="#-build-from-source">Build</a>
</p>

<br>

### Your desktop, quietly aware.

**Something is waiting for you.** Your wallpaper knows.

**AfterGlow** is a live ASCII wallpaper that notices your apps.

- A message arrives → it lights up in that app's colour. *That's the afterglow.*
- It stays lit until you've seen it → rest your cursor on it and it fades.
- You start a game → it pauses.

No popups. No badges. No sounds.<br>
You just ***see*** that something is waiting.

<p align="center">
  <a href="https://afterglow.heywajih.com"><img src="assets/readme/reaction.gif" alt="Five wallpapers, each lit by a waiting app: Claude turns the big jellyfish red, WhatsApp a ring round the planet green, Slack puts a purple light on the water, Gmail a red streak down the drape, Discord turns a chip blue" width="100%"></a>
</p>

## ↓ Install

**macOS** (Apple Silicon and Intel): paste into Terminal

```sh
curl -fsSL https://raw.githubusercontent.com/wajenaqv/afterglow/main/install.sh | sh
```

**Windows**: paste into PowerShell

```powershell
irm https://raw.githubusercontent.com/wajenaqv/afterglow/main/install.ps1 | iex
```

Free, no admin needed. Updates arrive in its menu; nothing installs until you click. Read [install.sh](install.sh) or [install.ps1](install.ps1) first if you like.

> [!IMPORTANT]
> Quit other live wallpaper apps first, or they cover AfterGlow.

<details>
<summary>Download by hand instead</summary>
<br>

Get the `.dmg` or `.exe` from the [latest release](https://github.com/wajenaqv/afterglow/releases/latest). AfterGlow is a hobby project without paid signing, so both show a warning: on macOS use **System Settings → Privacy & Security → Open Anyway** (maybe twice), on Windows **More info → Run anyway**.

</details>

## ✦ What it does

| when… | your wallpaper… |
| --- | --- |
| a message arrives | lights up in that app's colour |
| it's still waiting | stays lit until you've seen it |
| you step away | becomes your screensaver, with what's waiting still lit |
| a coding agent needs you | your desk pet asks, from its corner |
| you were away | replays what you missed when you're back |
| Do Not Disturb is on (Windows) | stays calm, and replays after |
| a game goes fullscreen, windows cover it, or you're on battery | pauses |

Each wallpaper reacts in its own way. Every app starts switched off; you choose what AfterGlow listens to in **Settings → apps**.

## ☾ Screensaver

<p align="center"><img src="assets/readme/screensaver.gif" alt="The screensaver: shimmer with the waiting list and three coloured lights, then the clock and the list moved around on satin, then planet and marble with only a small clock" width="100%"></p>

Step away and your wallpaper fills every monitor. Whatever is waiting stays lit, so you can tell from across the room if something needs you. A key, a click or a move brings your desktop back.

- **Your layout**: put the clock and the waiting list in any corner and size them, or switch them off and just enjoy the view
- **Any wallpaper, any clock**, or a different wallpaper each time
- **Screens off** after a while, and your password when you come back, if you want it
- **On Windows** it's Windows' own screensaver; **on a Mac** AfterGlow keeps the time itself

Switch it on in **Settings → screensaver**. It shows your own screens through the four moments: you step away, the screensaver, the screens off, you're back.

## ⚙ Make it yours

<p align="center"><img src="assets/readme/reel.gif" alt="AfterGlow's wallpapers, one after another" width="100%"></p>

- **Wallpapers** with their own palettes and options, and more on the way
- **Rotation**: a different one every 5, 10, 30 or 60 minutes
- **Stills**: save any wallpaper as a PNG at your screen's size
- **Frame rate** and rendering, to suit your machine
- **OLED care**: an option that lowers the risk of burn-in

<p align="center"><img src="assets/readme/settings-0.3-wide.png" alt="AfterGlow Settings on the wallpaper page: favourites first, every wallpaper with a live preview, grouped into creatures, nature, abstract, sky, tech and clock; the sidebar lists wallpaper, screensaver, corners, edge, apps, agents, awake and jobs" width="100%"></p>

## ✧ More it does

<table>
<tr><td width="50%" valign="top"><img src="assets/readme/tile-edge.gif" alt="Under an app window, a row of coloured segments lines the bottom edge of the screen; the cursor rests on the amber one and a tag says: notes · needs you" width="100%"><br><b>Edge</b><br>Windows in the way? Each app or job waiting gets its own line of light along the edge of the screen. Rest the cursor on one to see what it is.</td><td width="50%" valign="top"><img src="assets/readme/tile-awake.gif" alt="The jellyfish dim as the screen starts to sleep, then brighten again, marked awake" width="100%"><br><b>Keep awake</b><br>Keeps your computer awake while the apps you pick are running, or until you say stop.</td></tr>
<tr><td width="50%" valign="top"><img src="assets/readme/tile-jobs.gif" alt="A Claude Code session works through a task and finishes" width="100%"><br><b>Jobs</b><br>A build or a coding agent lights up when it's done.</td><td width="50%" valign="top"><img src="assets/readme/tile-deskpet.gif" alt="The cat in the corner of the wallpaper types while Claude runs, then turns amber and asks: claude needs you" width="100%"><br><b>Desk pet</b><br>A tiny ASCII cat, duck, blob, robot or aftey in a corner that watches your coding agents: it types while they work and asks when one needs you. Pick one in <b>Settings → corners → desk pet</b>.</td></tr>
<tr><td width="50%" valign="top"><img src="assets/readme/tile-nowplaying.gif" alt="A music card in the corner of the wallpaper: the cover drawn in coloured characters, the title, the artist and a progress bar; the next song decodes in" width="100%"><br><b>Now playing</b><br>What's playing, from any player, as a card in a corner: the cover in glowing characters. Rest the cursor on it to pause or play.</td><td width="50%" valign="top"><img src="assets/readme/tile-corners.gif" alt="The cursor rests in a corner: a bracket grows, [ quiet ] lights up letter by letter, then says quiet for 1 h" width="100%"><br><b>Corners</b><br>Rest the cursor in a corner: see the time, what's waiting or your calendar, or go quiet. No app to open.</td></tr>
</table>

## ⌥ For developers

### How it works

```text
  your apps                 AfterGlow                   your wallpaper
 ───────────           ──────────────────            ──────────────────
  notifications  ──►    something new          ──►    lights up
  dock badges    ──►    14 waiting             ──►    stays lit
  your accounts  ──►    your rules per app     ──►    your colour, or nothing
  your scripts   ──►    POST 127.0.0.1:47811/signal
```

- **Two signals.** Every app comes down to two things: something new, and how many are waiting.
- **Your rules.** For each app: allow or block it, light up or flash, in its own colour or one you pick.
- **Easy on your computer.** Drawn on the graphics card, and paused when you can't see it.

### Jobs and agents

A build, a render, a coding agent: it lights up green when it's done, red when it failed and amber when it needs you. Connect Claude Code, Codex, Gemini CLI, Cursor, opencode or Aider with one click in **Settings → agents** ([what each can say](docs/agents.md)), or copy the small helper in **Settings → jobs** into your terminal and put `aglow` in front of anything long:

```sh
aglow cargo build
```

A job can tell you through the edge light, the desk pet or both (**Settings → jobs**). On Windows the pet steps out above your windows when a job needs you. While a job runs, AfterGlow can keep the computer awake.

### Send your own signals

A build finished, the laundry's done, the doorbell rang:

```sh
curl -X POST http://127.0.0.1:47811/signal -d '{"source":"build","kind":"new"}'
```

On Windows, in PowerShell:

```powershell
irm -Method Post http://127.0.0.1:47811/signal -Body '{"source":"build","kind":"new"}'
```

AfterGlow listens on your own computer only, and refuses requests from web pages. [All the options](docs/signals.md).

## ⚿ Private by design

- No server, no account and no telemetry.
- AfterGlow keeps *which app* and *how many*, never what a message says. For jobs: a program's or folder's name and how it ended, never prompts or output.
- It only goes online to look for updates on GitHub once a day (you can switch that off), and for the accounts you connect yourself.
- Sign-in tokens stay in your OS keychain.

## ⌘ Build from source

How it fits together: [docs/architecture.md](docs/architecture.md). Fonts: [third-party notices](public/third-party.txt).

You need [Bun](https://bun.sh), [Rust](https://rustup.rs) (stable) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
bun install
bun run tauri dev      # run with hot reload
bun run tauri build    # build an installer / app bundle
```

Ideas and bugs are welcome in [issues](https://github.com/wajenaqv/afterglow/issues), and new wallpapers in pull requests: see [CONTRIBUTING.md](CONTRIBUTING.md).

<br>

<p align="center">
  <sub>Wears the colours of <a href="https://heywajih.com">heywajih.com</a> · built with <a href="https://tauri.app">Tauri</a> · <a href="LICENSE">MIT</a></sub>
</p>
