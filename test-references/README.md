# Reference stills (0.1.24, and wallpapers born native)

What "the same look as 0.1.24" is checked against once the web wallpaper engine is gone (0.2.0; the picture tests compare the native renderer with these).

- `manifest.json`: one line per still: wallpaper, option, size, renderer asked for and the one that drew it, moment, `light` (mean of (r+g+b)/3 per pixel, 0-255) and `grid` (mean r, g, b of each of 32x18 boxes, 18x32 on portrait, row by row). The head says which commit, browser and graphics card made them.
- `small/`: 480 px WebP copies, to look at. Committed.
- `full/`: the full-size PNGs (about 190 MB). Not committed (`.gitignore`); make them again with the tool.

## What's in it

Every wallpaper in `src/wallpapers/catalog.js`, 263 stills:

- defaults: 1920x1080 at 40 s and 137 s, 1080x1920 at 40 s, all on the GPU renderer, plus 1920x1080 at 40 s on the CPU renderer;
- every other choice of every option (palettes, looks, views, boards, shapes, clock styles…), one at a time, the rest at their defaults: 1920x1080, 40 s, GPU. Hover-only options (`fx`, `scramble`) are left out: they don't show in a still.

Ink came in 0.1.25, after these were made: its 9 stills were added on 2026-12-06 from v0.1.25's `ink.js` by the same tool, run in headless Edge on the same card (`?run=all&only=ink`; the `ink` line in the manifest's head). Checked first: planet's 11 stills made that way came out the same as the originals (light x1.000, grid 0.0%).

Every still shows 10:08 on 2026-12-05 (local time) with `Math.random` seeded with 1, so the clock and anything random are the same every time. Checked: drawing the 100 defaults again gives identical pictures (light x1.0000, grid 0.00%).

Known gaps:

- Star trails and the black hole draw their stills on the canvas (CPU) even when the GPU is asked for: star trails has only one renderer, and the black hole's still mode uses its canvas version. Their "gpu" stills are the CPU picture.
- Still mode draws at device pixel ratio 1, the black hole on its canvas, and no reactions: the live stills below cover those. The overlay (corner clock, hover corners, now-playing card) is still missing: it is drawn by `wallpapers/host.html`, which needs the app.

## Making them again

1. `bun x vite --port 5174` (or the "vite-5174" launch config) in a checkout whose `src/wallpapers` matches 0.1.24 (`git diff v0.1.24 -- src wallpapers` is empty).
2. Open http://localhost:5174/tools/references.html in a visible browser window (hidden pages get no animation frames) and press "capture everything" (about 2 minutes), or open it with `?run=all`.
3. "check repeatability" draws the defaults again and compares them with the manifest. "remake small copies" rebuilds `small/` from `full/`.

The frozen clock and seeded random come from the dev server (`vite.config.js`, `referencesTool`), not from the wallpapers: their code is as 0.1.24 shipped it.

## Live stills

`live.json`, made by the tool's "capture live" button (`?run=live`), about 5 minutes. The wallpaper runs as in the app, not in still mode, on a clock the dev server makes virtual (`?__virtual`: animation frames, timers and `performance.now` move only when the tool says), so the pictures are the same every time even in a hidden window:

- every wallpaper at its defaults on a 2x screen (`?__dpr=2`): 1920x1080 CSS px, a 3840x2160 picture, after 3 s;
- the black hole and each of its options on its GPU renderer (its still mode uses the canvas one), after 3 s;
- reactions on eight wallpapers (jellyfish, big jellyfish, satin, radar, sakura, clock, silicon, black hole): nothing (7 s), a WhatsApp-green message at 4 s seen at 5 s, a red waiting app at 4 s seen at 7 s, a flash at 4 s seen at 4.1 s, and on the jellies 30 waiting at 4 s seen at 11 s.

Each entry has `dpr`, `elapsed` (seconds of the virtual clock) and `script` (each reaction with when it arrived, as signals.rs sends it). The scene time is `elapsed` plus the wallpaper's own start (40 s for most, 20 s for the sheens, shimmer, pond, cloud sea and night scenes): a live frame at 0 s is the still at 40. Every canvas in the page is laid into one picture, so DOM text (there is none in the wallpapers) wouldn't show.

Known: the constellation at 3 s shows only its stars (the cat draws itself in later), so its 2x still says little; the 2x stills of the clock, circuit and impossible differ most from their 1x stills (x1.2-1.5 light), as expected when characters keep their CSS size on a finer grid.

The picture tests don't compare them yet: that needs each wallpaper's start time on the native side, and the native runner to play the script on its own clock (`apps::Apps`), as the reaction tests do.

## Wallpapers born native

A wallpaper added after 0.2.0 has no web version to take its references from, so they are drawn by the native renderer itself once its look is approved:

```sh
bun run test:pictures -- --add <id> [--with tint=green ...] [--replace]
```

It draws the same stills as every other wallpaper's defaults on the graphics card (1920x1080 at 40 s and 137 s, 1080x1920 at 40 s, and a 1920x1080 40 s entry for the CPU path, whose reference is the GPU's picture), plus one 1920x1080 40 s still per `--with`, at the same frozen moment. Their measurements go into `manifest.json`, one line each, with `"made"` saying which card drew them and when (the 0.1.24 lines have no `made`); their small copies go into `small/` as 480 px PNGs. It also draws each on the CPU and prints how close it comes (light and grid, with "not the same look yet" past the limits), so a mismatch shows before CI. It refuses a wallpaper that already has references unless `--replace` is given; never use `--replace` on a wallpaper from 0.1.24, whose references are the web's look. These references only say "nothing changed by accident" and "GPU and CPU look the same"; whether the look is right is judged on the small copies before committing them. CI draws on a software adapter: if one of the new stills fails there, add its name to `known-gpu-software.txt` with a note.

## Picture tests

`bun run test:pictures` draws every still in `manifest.json` with the native renderer, headless, at the same size and moment, and checks it against the reference: total light within 3% and the 32x18 grid difference under 5% (`sum |a - b| / sum max(a, b)`, as `tools/references.js at the tag v0.1.25` compares). About 20 s with a recent graphics card. Failures get the reference, the native picture and their difference side by side (top: pixels, when the full-size PNGs are there; bottom: the 32x18 boxes, always) in `native/target/pictures/index.html`, with `results.json` next to it.

- `-- --full <dir>` (or `AFTERGLOW_REFS_FULL`): where `full/` is, for pixel differences. In a worktree, point it at the main checkout's `test-references/full`.
- `-- --only <text>`: only the stills whose name has it.
- With no `--renderer`, both renderers draw. `-- --renderer cpu` draws only on the native CPU renderer: every still whose wallpaper and options have a CPU version, against every reference including the web's canvas (`cpu`) ones, which the GPU path skips. A CPU still must also look as the GPU picture of the same still, within the same limits; where the GPU misses the reference too, looking as the GPU's is enough. Without a graphics card it is held to the reference only. About 20 s.
- `-- --known <file>`: stills known to fail, one name a line (`#` starts a note). They are reported as known and don't fail the run; a new failure does, and so does a known one that passes again (take it off the list). CI runs one renderer a run, on the software adapter: `known-gpu-software.txt` and `known-cpu.txt`, with `--lenient` (a known still that passes is only reported). `known-gpu.txt` is the list for a real graphics card (made on an RTX 5070).

Test-only hooks (the app never uses them): the clock is frozen at the references' 10:08 on Saturday 5 December 2026 in Dubai (`clocktime::freeze`), and the big jelly gets the hue the web's still mode picks (`floor(at * 7.3)`), passed as `?hue`.

Known gaps of the comparison:

- Star trails and the black hole: their "gpu" references are the web's canvas pictures (see above). Both pass anyway.
- Random looks: the clock's default look (with its tints, hours and fill), sakura's petals and constellation's stars are drawn from dice on both sides. The web's are `Math.random` (seeded), native's are its own (the clock's even in `HashMap` order, so not the same twice), and the two can't be made to match without changing the scenes. So these are compared on coarse boxes, 8 x 6 (6 x 8 portrait: each 4 x 3 of the 32 x 18), which hold many pieces each. The light limit stays at 3%; the grid limit is 5%, or 10% for the clock, whose characters each carry a different amount of ink (two native drawings of one time are 5-9% apart even on the coarse boxes). Constellation passes that way; the clock and sakura still differ from 0.1.24 in light (the clock's time is laid out a little wider, sakura's petals are a little brighter), and are on the known lists.
