# Contributing to AfterGlow

Thanks for wanting to help ✨ AfterGlow is a hobby project, so replies can take a few days.

- **Found a bug?** Open an [issue](https://github.com/wajenaqv/afterglow/issues) with your system (Windows or macOS, and its version), what you expected and what happened. **Settings → general → copy details** and **open the log** help.
- **Have an idea?** Open an issue first, before writing a lot of code, so we can agree on it.
- **Made a wallpaper?** Wonderful. Read on.

## Getting set up

You need [Bun](https://bun.sh), [Rust](https://rustup.rs) (stable) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
bun install
bun run tauri dev      # the whole app
bun run sheets compare <id>   # a wallpaper drawn off screen, GPU and CPU side by side
```

How the app fits together: [docs/architecture.md](docs/architecture.md).

Working with a coding agent? The project's rules for it are in [AGENTS.md](AGENTS.md); [CLAUDE.md](CLAUDE.md) brings them into Claude Code. Notes of your own go in a `CLAUDE.local.md` (git-ignored).

### Running the tests

CI runs the first five on every pull request and every push to main (not for changes to docs and markdown alone), without a graphics card. To keep it quick, its hover and reaction tests take a short list of wallpapers, one for each kind of renderer (`AFTERGLOW_SCENE` in `.github/workflows/tests.yml`); run on your own computer, the same commands test every wallpaper. So run `bun run test:logic` and `bun run test:reactions` yourself when you change a wallpaper or anything they share, and before a release.

| Command | What it checks |
|---|---|
| `cargo test --manifest-path src-tauri/Cargo.toml --lib` | the app's unit tests |
| `bun run test:logic` | the wallpapers' logic: waiting apps, hover-to-dismiss on a simulated clock, corners layout, cursor mapping, old settings files |
| `bun run test:pictures` | every wallpaper's stills, GPU and CPU, against the reference pictures ([test-references/README.md](test-references/README.md)) |
| `bun run test:reactions` | messages, waiting apps and flashes drawn where and when they should be |
| `bun run test:settings` | the Settings window in headless Chrome or Edge (`CHROME_PATH` to pick one): every page shows, every choice takes and is still there after a reload, no script errors |
| `bun run test:app -- -Exe <copy> -Identifier <id>` | Windows: a release build driven through the local endpoint (start, every wallpaper, signals, pause, quit) |
| `bun run test:perf -- -Exe <copy> -Identifier <id>` | Windows: memory and CPU per wallpaper, to a CSV |
| `bun run test:soak -- -Exe <copy> -Hours 24` | Windows: a long run, watching memory, handles and the log |

For the last three, build a test copy with an identifier of its own, so it keeps its own settings and never hands over to your installed AfterGlow: `bun run tauri build --no-bundle --config '{"identifier":"com.wajenaqv.afterglow.mytest"}'`, then pass a copy of `src-tauri/target/release/afterglow.exe`. On a Mac, `scripts/macos/native-check.sh` runs the lot.

## Adding a wallpaper

> [!NOTE]
> Since 0.2.0 the wallpapers are drawn natively, in Rust (`native/`), on the graphics card (wgpu) or the CPU. The web versions 0.1.x drew are in git history (the tag `v0.1.25`): start a new wallpaper in `native/`.

### What makes an AfterGlow wallpaper

- **Calm.** It sits behind someone's work all day. One subject on black, few colours, slow motion. If it catches your eye while you're reading, it's too busy.
- **Made of characters.** Glowing text on a grid, in JetBrains Mono with ligatures off. Light fades into scattered specks, not hard outlines.
- **Beautiful as a still.** It looks complete with no cursor and no messages. Hover effects are small extras, at most one.
- **Kind to the icons** (a suggestion, not a rule). If the scene sits to one side, leaving the left fifth of the screen quiet helps desktop icons stay readable.

### What it has to do

- **Two native renderers that look the same:** one on the graphics card (wgpu, WGSL shaders) and one on the CPU (`native/src/cpu/`), the fallback. Settings picks one (Rendering). `bun run sheets compare <id>` shows them side by side, and `bun run test:pictures` checks them against each other. If your idea really only works one way (thin continuous lines, for example), say why in the pull request.
- **Draw the same frame at any frame rate** from the time it's given: the walls pace frames, pause and sleep for you.
- **React to apps** (see below).

### Reactions

A wallpaper's painter gets these in `Apps` (`native/src/apps.rs`), which keeps waiting apps in their places for you, and says which waiting app the cursor is on:

| reaction | what it should look like |
| --- | --- |
| a message (`pulse`) | a gentle brightening in the app's colour that fades. Not a flash bang, popup or text. |
| an app waiting (`lanterns`) | something in the scene stays lit in the app's colour until the cursor rests on it for 0.8 s, then it lets go. |
| `flash` | everything brightens for a moment. |

Try them on the wallpaper's page in Settings (**try it**: a message, a waiting app, a flash), or send a real signal to the local endpoint. Check that resting your cursor on a waiting light really clears it.

### Where it goes

1. `native/src/scenes/<id>.rs` (and its `.wgsl` shader): the wallpaper, a `Scene` in `ALL` in `native/src/scenes.rs`. Start from one close to yours: the sheen scenes (planet, satin) are short and readable.
2. Its CPU version (`cpu` in its `Scene`, built on `native/src/cpu/`), so it draws without a graphics card.
3. `src/wallpapers/catalog.js`: an entry in the list (id, name, a one-line `about`, `tag`, options, `reacts`) and one in `DETAILS` (what it is and how it reacts, in plain words).
4. `src-tauri/src/settings.rs`: the id and name in `WALLPAPERS`, in the same place in the order.
5. Palettes go in `src/wallpapers/palettes.js`, then `bun run colours` makes `native/src/wallcolours.rs` from them. Offer the brand green (`tint=green`) as one of them.
6. Reference stills, once its look is settled: `bun run test:pictures -- --add <id>` draws its stills on your graphics card (1920x1080 at 40 s and 137 s, 1080x1920 at 40 s, and one for the CPU path), adds their measurements to `test-references/manifest.json` and a small copy of each to `test-references/small/`, and says how close the CPU version comes to each. Add `--with <option>=<value>` for each palette or look you want checked too (`--with tint=green`). Look at the small copies: from then on they are what "right" means, and `bun run test:pictures` holds both renderers to them. Commit the manifest lines and the small copies with the wallpaper. Changed the look on purpose later? Make them again with `--replace`.

## Pull requests

- One wallpaper or one fix per pull request.
- Add a short screen recording or a still: what it looks like at rest, with a message and with a waiting app.
- Say what you checked: GPU and CPU side by side, the try-it reactions, hover to clear, a portrait screen if you have one.
- Code: plain and readable, with a comment at the top of each new file saying what it is. Colours come from palettes or the tokens in `src/brand.css`, never hard-coded in the app's own windows.
- Your own work only. Reading another project for ideas is fine; copying its code or art isn't, unless its licence allows it and you say so.

By opening a pull request you agree that your work is released under the [MIT licence](LICENSE), like the rest of AfterGlow.
