# Coding agents as jobs

A coding agent can report to AfterGlow as a [job](signals.md): running, needs you, done, failed. That lights its lantern, the edge light and the [desk pet](deskpet.md). Each agent has its own connector, because each has its own way to say what it's doing. Connect and disconnect them in **Settings → jobs**.

| Agent | How it's connected | Running | Needs you | Done | Failed |
|---|---|---|---|---|---|
| Claude Code | hooks in `~/.claude/settings.json` | yes | yes | yes | yes |
| Codex CLI | hooks in `~/.codex/hooks.json` | yes | yes | yes | no |
| Gemini CLI | hooks in `~/.gemini/settings.json` | yes | yes | yes | no |
| Cursor | hooks in `~/.cursor/hooks.json` | yes | no | yes | yes |
| opencode | a plugin, `~/.config/opencode/plugins/afterglow.js` | yes | yes | yes | yes |
| Aider | its notification command, in `~/.aider.conf.yml` | no | no | yes | no |

What every connector has in common:

- **It adds, beside your own.** Connect puts AfterGlow's entries next to whatever is in the file. Disconnect takes out exactly those and leaves the rest as it was. For Codex, Gemini CLI, Cursor and Aider the file is changed as text, never written out afresh, so your own layout stays, and a copy of the file from before connecting is kept next to it (`<name>.before-afterglow`): disconnecting puts the file back byte for byte, or, if you changed something else in it meanwhile, takes out only AfterGlow's lines. A file that was there before connecting is never deleted; one that connecting made is removed again. (Claude Code's settings are written out again as JSON, with a copy of the file before the last change in `settings.before-afterglow.json`.) A file that can't be read as what it should be is left alone.
- **It only reads three things:** which session, the name of its folder, and what happened. A hook's event can carry your prompt or a tool's output; those fields are never read, and nothing is logged.
- **It can't change what the agent does.** The hooks answer nothing, so they can't allow or block anything, and none of them is one of an agent's permission hooks.
- **It's quiet when AfterGlow isn't running.** A hook is one `curl` to `http://127.0.0.1:47811/hook/<agent>`, which prints nothing and always ends with 0.

The code: `src-tauri/src/agents.rs` (what they share), then one file per agent.

## Codex CLI

`codex.rs`. Hooks for `UserPromptSubmit` (starts), `PermissionRequest` (needs you), `PostToolUse` (goes on), `Stop` (done), `Interrupt` and `SessionEnd` (forgotten). They run in the background (`async`), so Codex doesn't wait for them. `$CODEX_HOME` is used when set.

**After connecting, trust the hooks in Codex:** open `/hooks` there, select AfterGlow's and press `t`. Codex doesn't run a hook before you've reviewed it, and asks again whenever a hook's text changes.

Written against Codex 0.177 (hooks need 0.124 or newer; `Interrupt` 0.150).

## Gemini CLI

`gemini.rs`. Hooks named `afterglow` for `BeforeAgent` (starts), `Notification` (needs you: a tool asks for permission), `AfterTool` (goes on), `AfterAgent` (done) and `SessionEnd` (forgotten). `$GEMINI_CLI_HOME` is used when set.

- Gemini waits for each hook: a moment per prompt and per tool call (the time to start `curl`; longer on Windows, where it goes through PowerShell).
- A turn you cancel sends nothing. The job stays "running" until your next prompt, or is forgotten after 45 minutes of silence.
- In a folder Gemini doesn't trust it loads no hooks at all.

Written against Gemini CLI 0.73.

## Cursor

`cursor.rs`. Hooks for `beforeSubmitPrompt` (starts), `afterShellExecution` and `afterFileEdit` (goes on), `stop` (done, or failed when its status is `error`; forgotten when you aborted it) and `sessionEnd` (forgotten).

- **No "needs you".** Cursor has no hook for "waiting for you to approve a command", so a Cursor job is only ever running, done or failed. The pet steps out for its end, never for a question.
- Cursor's own notes say hooks on Windows and user-level hooks in its CLI have open problems; if nothing lights up, look at the Hooks tab in Cursor.

## opencode

`opencode.rs` and `opencode-plugin.js`. opencode has no hooks file; it loads the `.js` files in its plugins folder, so connect puts one there (`$OPENCODE_CONFIG_DIR` or `$XDG_CONFIG_HOME` when set). The plugin listens to opencode's own events and tells AfterGlow: started, a permission is asked (needs you), it was answered, succeeded, failed, interrupted, deleted. Sessions of subagents are left out.

- One file serves opencode 2 and opencode 1 (1.18.29 or newer).
- opencode reads its plugins when it starts: **start it again after connecting.**

## Aider

`aider.rs`. Aider has no hooks. It can run one command whenever it has finished answering and waits for you; connect sets that (`notifications: true` and `notifications-command`) at the end of `~/.aider.conf.yml`.

- **Only "done".** There's no running state, so nothing to measure "took at least 30 seconds" by: every answer counts, and a yes/no question looks the same as a finished answer. It lights up once and stays until it's seen.
- One job per folder (Aider has no session id).
- Aider waits for the command: a moment each time, up to 2 s when AfterGlow isn't running.
- If your `.aider.conf.yml` already has notification settings, it's left alone; Settings shows the command to add to yours. A config file in a project's own folder may win over the one in your home folder.
- **Start Aider again after connecting.**

## Anything else

Any tool can report a job itself: [POST /job](signals.md).

## What has been tried

The connectors were written from each agent's documentation and source (December 2026) and are tested here without the agents: the files they write (connect then disconnect leaves each file byte for byte as it was), the events they read, the hook command through PowerShell and cmd, and the plugin against sample events.

Run with the real agent so far: **opencode** (1.19.6, Windows, one of its free models): a job started, asked for a permission (needs you), went on and finished, and AfterGlow showed each. Codex CLI, Gemini CLI, Cursor's CLI and Aider were installed but need a sign-in or an API key before they run anything, so their connectors have not been run with the real agent yet.
