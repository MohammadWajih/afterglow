# AGENTS.md

For coding agents working in this repository. People: start with [CONTRIBUTING.md](CONTRIBUTING.md); this file points there and adds what an agent needs to be told.

AfterGlow is a desktop app for Windows and macOS: live wallpapers made of glowing characters, drawn behind the desktop icons, that react to activity in other apps (a message, a waiting inbox, a finished job). Tauri v2, Rust, vanilla JS, Bun. MIT.

## Setup

```sh
bun install
bun run tauri dev               # the whole app (Vite on localhost:5173 plus the app)
bun run sheets compare <id>     # one wallpaper drawn off screen, GPU and CPU side by side
```

Needs Bun, stable Rust and the [Tauri prerequisites](https://tauri.app/start/prerequisites/). API client ids go in `.env` (copy `.env.example`; never commit `.env`).

## Where things are

| Path | What |
|---|---|
| `native/` | Every wallpaper, the corners over it and the edge light, drawn natively: wgpu (GPU) and a CPU renderer. One file per wallpaper in `native/src/scenes/`, listed in `ALL` in `native/src/scenes.rs`. |
| `src-tauri/` | The app: windows behind the icons, tray, settings, signals, connectors, the local endpoint. |
| `src/` | The Settings window only (vanilla JS, no framework). `src/wallpapers/` holds what Settings shows: the catalog, palettes, clock styles. |
| `test-references/` | Reference pictures for `bun run test:pictures`. |

More: [docs/architecture.md](docs/architecture.md).

## Before you call something done

Run what your change touches ([the full list](CONTRIBUTING.md#running-the-tests)):

- `cargo test --manifest-path src-tauri/Cargo.toml --lib`
- `bun run test:logic`
- `bun run test:pictures` and `bun run test:reactions` for anything that draws
- `bun run test:settings` for anything in the Settings window (`index.html`, `src/`)

CI runs these on every pull request and every push to main without a graphics card (Windows' software adapter and the CPU renderer), but its hover and reaction tests take only a short list of wallpapers: every wallpaper is tested only when you run them here. Say what you could not check (a real cursor behind the icons, a Mac, a second monitor) instead of claiming it.

## Rules

- **Two renderers per wallpaper.** A GPU one and a CPU one that look the same: `test:pictures` holds them to the same reference. A new wallpaper gets its references with `bun run test:pictures -- --add <id>`, only once its look is approved. Never `--replace` the references of a wallpaper from 0.1.24.
- **Adding a wallpaper:** the steps in [CONTRIBUTING.md](CONTRIBUTING.md#where-it-goes). Palettes go in `src/wallpapers/palettes.js`, then `bun run colours` (CI fails if `native/src/wallcolours.rs` is out of date).
- **Colours:** from palettes or the tokens in `src/brand.css`, never hard-coded. Don't parse theme colours as hex (minifiers shorten them); let the browser resolve them.
- **Characters:** JetBrains Mono, ligatures off on every character grid (it merges `==`, `!=`, `|=`).
- **Every wallpaper** draws a frame for the time it's given (the app paces, pauses and sleeps it), reacts through `Apps`, looks complete without the cursor, and lets a waiting app be dismissed by resting the cursor on it for 0.8 s.
- **Rust:** plain and readable. A struct and a function before a generic or a macro. Each new file starts with a comment saying what it is.
- **Privacy:** everything runs locally. No server, no telemetry. Connectors keep metadata only (which app, how many, at most a sender name), never message content, and titles never go to the log. Tokens live in the OS keychain.
- **Never:** commit secrets, certificates or `.env`; use unofficial WhatsApp clients (against WhatsApp's terms); copy code or art from projects whose licence doesn't allow it (Lively Wallpaper is GPL: read for ideas only).
- **Names:** "AfterGlow" wherever people read it; lowercase `afterglow` only in technical ids.

## Taste

A wallpaper sits behind someone's work all day, so it must be calm: one subject on black, few colours, slow motion, light that fades into scattered specks rather than hard outlines. A reaction is a gentle brightening that fades (its afterglow), never a flash bang, popup or text. When unsure, simpler. More in [CONTRIBUTING.md](CONTRIBUTING.md#what-makes-an-afterglow-wallpaper).
