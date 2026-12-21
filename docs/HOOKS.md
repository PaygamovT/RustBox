# Hooks, permission prompts and notifications (wave 5)

Coding-agent tools (Claude Code, Codex, OpenCode, Cursor, Copilot CLI, Pi, Vibe, WorkBuddy, Hermes) can report
their state to the RustBox agent and ask the phone for permission. Code: `crates/agent/src/providers/hooks.rs`
(+ `hooks/adapt.rs`), routes in `server/routes.rs`, helper `crates/agent/src/bin/rustbox-hook.rs`, phone side
`crates/phone/src/ui/attention.rs`.

## How it works

```
tool hook ──stdin JSON──> rustbox-hook ──POST /api/hook/<tool> (127.0.0.1, token)──> agent
                                                                                       │ feed `attention` (SSE)
phone: prompt card  <──────────────────────────────────────────────────────────────────┘
phone taps Allow/Deny/Always ──POST /api/prompt/<id> (phone key)──> agent ──> helper prints the tool's reply
```

* **Receiver:** `POST /api/hook/<tool>?event=<name>&timeout=<s>&on_timeout=deny|ask`, **local listener only**
  (a phone key does not open it), header `X-RustBox-Hook-Token`. The token is created once and kept in
  `<data dir>/hook.json` together with the listener port (`{"port":8765,"token":"..."}`); the helper reads that
  file. Payloads are limited to 64 KiB, `<tool>` must be one of `claude codex opencode cursor copilot pi vibe
  workbuddy hermes`, at most 20 prompts can be open at once (more are denied).
* **Session state:** `SessionStart`, `UserPromptSubmit`, `Notification`, `Stop`, `SessionEnd` (and similar names
  of other tools, matched loosely) update the `ai-sessions` feed, so the `sessions` widget shows exact
  working / waiting / idle (hook data wins over the transcript guesses). `Stop` and `Notification` also raise a
  notice ("Claude Code: app finished") with source = tool name.
* **Permission prompts:** a `PermissionRequest` (or `beforeShellExecution`, `preToolUse`, ... see the snippets)
  creates a *pending request*. The hook command **waits** (default 120 s, `--timeout`, 5-300) for the phone.
  **No answer means deny** (exit reply is a denial) unless the helper was started with `--on-timeout ask`, which
  prints nothing so the tool shows its own prompt. If the agent is not running at all the helper prints nothing
  and exits 0: the tool behaves as if RustBox were not installed.
* **Phone:** a card over every page: tool, folder, the command (first lines), a countdown, buttons
  **Deny / Allow / Always this session**. "Later" hides the card; tapping the `sessions` widget shows it again.
  *Always* allows that **tool in that session** (`agent|session|tool`) until the session ends or the agent
  restarts; it is in memory only. Several prompts queue; the oldest is shown first.
* **Toasts:** new notices (from `POST /api/notify`, finished/needs-you events) pop up as toasts on any page.
  Notices that were already there when the phone connected are not replayed. Every notice is also stored in
  the `inbox` widget's list. Mute a *source* in the editor (`/plugins`, "Notification sources") or with
  `PUT /api/notify/mute {"sources":["claude"]}` (local): muted sources get no toast; `POST /api/notify` accepts
  `"source"` (default `api`).

## `rustbox-hook`

Built with the agent (`cargo build -p rustbox-agent --release` -> `target/release/rustbox-hook[.exe]`).

```text
rustbox-hook <tool> [--event NAME] [--timeout SECS] [--on-timeout deny|ask] [--data-dir DIR]
rustbox-hook snippet <tool> [--exe PATH]        print the config snippet below for <tool>
```

The data dir is `--data-dir`, `RUSTBOX_DATA_DIR`, else the agent's default (`%APPDATA%\RustBox`,
`~/.config/rustbox`, `~/Library/Application Support/RustBox`). The helper uses only `std`, never writes anything
and never touches a tool's configuration. **Installing a hook is your decision:** run `snippet`, read it, and merge it
into the tool's config yourself. RustBox does not edit `~/.claude`, `~/.codex`, `~/.cursor` or anything else.

## Snippets (also printed by `rustbox-hook snippet <tool> --exe <full path>`)

### Claude Code (verified against the documented hook format; not run against a real install here)

Merge into `~/.claude/settings.json` (or a project's `.claude/settings.json`); use the full path of the helper:

```json
{
  "hooks": {
    "SessionStart":      [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude", "timeout": 10 }] }],
    "UserPromptSubmit":  [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude", "timeout": 10 }] }],
    "Notification":      [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude", "timeout": 10 }] }],
    "Stop":              [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude", "timeout": 10 }] }],
    "SessionEnd":        [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude", "timeout": 10 }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "command": "C:\\tools\\rustbox-hook.exe claude --timeout 110", "timeout": 120 }] }]
  }
}
```

The event name comes from the payload (`hook_event_name`). The reply is
`{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"|"deny","message":...}}}`.
Keep the command `timeout` above `--timeout`, otherwise Claude Code kills the helper first (and treats that as no decision).

### Codex (state only)

`~/.codex/config.toml`: `notify = ["C:\\tools\\rustbox-hook.exe", "codex", "--event", "agent-turn-complete"]` (Codex passes the
JSON as the last argument; the helper accepts that). Codex's `notify` cannot answer a permission request, so
no Allow/Deny for Codex from this snippet. *Unverified:* newer Codex builds may have approval hooks; point them at
`rustbox-hook codex --event PermissionRequest` (Claude-style reply).

### Cursor, Copilot CLI (**unverified**), OpenCode, Pi, Vibe, WorkBuddy, Hermes (**unverified, generic**)

`snippet cursor` / `snippet copilot` print a best-effort hooks file in the shape those tools document
(`beforeShellExecution` -> `{"permission":"allow|deny"}`, `preToolUse` -> `{"permissionDecision":...}`). The
other tools get the generic contract: the tool's hook/plugin command runs
`rustbox-hook <tool> --event PermissionRequest` with the event JSON on stdin (`session_id`, `cwd`, `tool_name`,
`tool_input`; other spellings such as `sessionId`, `toolName`, `thread-id` are read too); the helper prints
`{"decision":"allow"|"deny","reason":...}` and exits 2 on deny.

## What is verified, what is not

Verified here: payload parsing and per-tool replies (unit tests), prompt allow/deny/always/timeout/cap logic with
real threads, token file, mute list, the route end to end with a real agent (`hooks_e2e` test: wrong token 401,
state events, a prompt answered through the phone endpoint, default deny on timeout, the helper binary against a
live agent), the phone card and toasts on desktop screenshots.
**Not verified:** any real Claude Code / Codex / Cursor / Copilot / OpenCode / Pi / Vibe / WorkBuddy / Hermes
install, their exact event names and reply formats beyond Claude Code's documented ones, a real phone.
