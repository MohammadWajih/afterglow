# Send signals from your own scripts

While AfterGlow runs, it listens on your own computer only.

macOS:

```sh
curl -X POST http://127.0.0.1:47811/signal -d '{"source":"build","kind":"new"}'
```

Windows PowerShell:

```powershell
Invoke-RestMethod http://127.0.0.1:47811/signal -Method Post -Body '{"source":"build","kind":"new"}'
```

Windows Command Prompt:

```bat
curl -X POST http://127.0.0.1:47811/signal -d "{\"source\":\"build\",\"kind\":\"new\"}"
```

| field | |
| --- | --- |
| `source` | a name: `whatsapp`, `gmail`, `build`, … (known apps light up in their own colour) |
| `kind` | `new` (something happened), `unread` (how many are waiting, with `count`), `clear`, `flash` |
| `count` | for `unread` |
| `colour` | optional `#rrggbb` |
| `afterglow` | optional seconds the glow takes to fade (default 4) |

Requests from web pages are refused, so a website can't set your wallpaper off. To try it without writing anything, use the test signals in Settings → apps → advanced.

## Commands

For buttons such as a Stream Deck's: POST to `/command` instead.

| JSON | |
| --- | --- |
| `{"do":"pause"}`, `{"do":"resume"}`, `{"do":"toggle-pause"}` | the Pause switch |
| `{"do":"next"}`, `{"do":"previous"}` | another wallpaper, from the rotation's list (all of them when none are picked) |
| `{"do":"wallpaper","id":"sakura"}` | one wallpaper |

## Jobs

For long work (switch it on in Settings → jobs): POST to `/job` when it starts and when it ends, with the same id. Coding agents (Claude Code, Codex, Gemini, Cursor, opencode, Aider) have connectors of their own, in Settings → agents: [agents.md](agents.md).

```sh
curl -X POST http://127.0.0.1:47811/job -d '{"id":"render-1","name":"render","state":"start"}'
curl -X POST http://127.0.0.1:47811/job -d '{"id":"render-1","name":"render","state":"done"}'
```

| `state` | |
| --- | --- |
| `start` | it's running |
| `needs` | it's waiting for you (amber) |
| `done`, `failed` | how it ended (green, red) |
| `end` | forget it, quietly |

On the screen's edge (while windows hide the desktop) each job has a thin segment of its own, oldest first, so several at once can be told apart. Apps with something waiting get one too, after the jobs past a wider gap, so the two kinds read apart; an app's tag says it is waiting, and resting on it marks the app seen, as on the wallpaper. It is drawn in the edge's look (Settings → edge): thread is a line at full colour with a tight bloom, on a dark band so it shows over light windows too, glyphs a row of characters, embers a string of small beads, tide a low wash; none is taller than 17 px. In every look it is dim while it runs, with a soft glint travelling along it every few seconds (so you can see it is working), then amber, red or green, which only breathe. The glint is drawn 15 times a second while it travels and not at all in between, and stays still when the system asks for less motion. Hover a segment and a tag beside the cursor says which job it is ("render · failed"); rest on it for a second and that one segment is dismissed. A finished job's green segment leaves the edge by itself after ten minutes; amber, red and running ones stay as long as they are so. Either way that only clears the edge: the job stays in the waiting-list corner until it's answered or finished, and its segment is back when its state changes. A job gets its segment once it has run as long as "light up after" (shorter work ends quietly), or as soon as it needs you. With more than fit (a segment is never shorter than 120 px), the last segment is dashed and stands for the rest.
