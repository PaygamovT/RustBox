# Plugins and the browser panel (wave 5)

Code: `crates/agent/src/providers/plugins.rs`, routes `server/plugin_routes.rs`, catalogue widget `plugin`
(`crates/protocol/catalogue/plugins.json`), phone widget `crates/phone/src/widgets/plugin.rs`, editor page `/plugins`.

**No code is loaded into RustBox.** A plugin is data plus *external commands* that run in their own process with a
timeout and an output cap.

## Layout and approval

`<data dir>/plugins/<id>/plugin.json` (id = folder name, `a-z 0-9 - _`, max 40) and any files it needs.
Plugins start **disabled**. The editor (`http://127.0.0.1:8765/plugins`, button **Plugins**) lists them with
everything they would run; **Approve and enable** stores the SHA-256 of the *whole folder* (every file name and byte,
max 200 files of 2 MiB, 3 levels, no symlinks) in `plugins-approved.json`. Approval is a local-only API
(`POST /api/plugins/<id>/approve {"hash"}`) that must name the hash currently on disk, so you approve what you saw.
Any change to any file in the folder turns the plugin into **changed**: feeds and actions refuse to run until you approve again.

## Manifest

```json
{
  "id": "disk-alert", "name": "Disk alert", "version": "1.0", "description": "Free space of D:",
  "widgets": [ { "id": "main", "name": "Free space", "feed": "free", "tap": "refresh", "w": 3, "h": 2 } ],
  "feeds":   [ { "id": "free", "command": ["python", "free.py"], "interval_s": 30, "timeout_s": 8 },
               { "id": "api",  "http": "http://192.168.1.5:8080/status.json" } ],
  "actions": [ { "id": "refresh", "command": ["python", "refresh.py"], "timeout_s": 8 } ]
}
```

* **Commands** run with the plugin folder as working directory, a **cleared environment** (only `PATH`,
  `SystemRoot`, `TEMP`, `TMP`, `HOME`, `USERPROFILE`, `LANG`, plus `RUSTBOX_PLUGIN_ID`; no secrets), no console
  window, stderr discarded. The program must be **one of** `python python3 py node bash sh pwsh powershell deno ruby
  perl` **or a relative file inside the plugin folder**; absolute paths and `..` are rejected. At most 12 words of
  300 characters (no shell is involved, so no injection through arguments).
* Output: JSON on stdout (anything else becomes `{"text": "..."}`), at most **256 KiB** (more kills the command),
  deadline `timeout_s` (default 8, max 30; then the process is killed).
* **HTTP feeds**: `http(s)` URL, GET only, JSON answer <= 256 KiB, same address rules as the web-accounts
  widgets (LAN allowed, link-local/metadata refused, no redirects).
* **Actions** run on a tap (`tap` of the widget) with the action's `args` as JSON on stdin; the answer is shown as a toast on failure.
* Validation errors (unknown feed/action, both `command` and `http`, bad ids, ...) mark the plugin **invalid**
  (shown in the editor, never run).

## Showing a plugin

Add the widget **Plugin widget** and set `plugin` = id, `widget` = the widget id (the editor page prints both). It
draws the feed JSON by its keys: `value` (+`unit`, `sub`, `label`), `percent` (+`text`), `items`
(`[{"text","sub","level":"ok|warn|error"}]` or strings), `text`, `error`, or `html`.

## Browser panel (`html` widget and plugins)

The phone app has **no web view**. The "browser panel" is a full-page, scrollable **text** view:

* the `html` widget: **tap** opens its HTML (own markup or the snapshot of the `url`) in the panel, **long press**
  reloads; the existing page-text feed (`html:<url>`, <= 1 MiB, refreshed every 10 min) is the snapshot;
* a plugin whose feed returns `{"html": "..."}` gets the same panel on tap; `{"url": "https://..."}` makes the
  agent fetch a snapshot (<= 1 MiB, 8 s, same address rules) and fill `html`.

Safe subset: `<script>`, `<style>`, comments and every unknown tag are dropped; what remains is headings,
paragraphs, list items, line breaks, table cells (flattened to lines) and entities. **Not supported:** JavaScript,
CSS, images, forms, frames, cookies/login, links (shown as text, not followable), live pages, page layout.
It is a reading view of a page's text, not a browser.

## Verified / not verified

Unit tests: manifest validation, approval and re-approval after changes to any file, command whitelist, running a
real command (PowerShell/sh) and reading its JSON, timeout kill, output cap kill, descriptions. Phone: widget
and panel on desktop screenshots. **Not verified:** other platforms' interpreters, a phone, plugins written by
others, `http` feeds against a real device.
