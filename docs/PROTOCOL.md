# RustBox protocol (v1)

Clean-room contract inspired by the original PhoneBox (same shape: desktop agent + phone panel, `/api/state`,
SSE `/api/stream`, 12x6 grid, pages, templates). Scope: **PC statistics MVP**. All JSON is UTF-8, field names `snake_case`.
Shared types live in `crates/protocol` and are the single source of truth; this document is the contract they implement.

## 1. Listeners

| Listener | Address | Who | Auth |
|---|---|---|---|
| Local | `127.0.0.1:8765` HTTP | editor/settings page, pairing start | none (loopback only) |
| USB | `127.0.0.1:<usb_port>` HTTP on the PC, reached by the phone through `adb reverse tcp:<phone_port> tcp:<usb_port>`; phone connects to `127.0.0.1:<phone_port>` | phone | header `X-RustBox-Key` |
| LAN | `0.0.0.0:8766` HTTPS (self-signed cert, pinned by SHA-256 fingerprint) | phone over Wi-Fi/Tailscale | header `X-RustBox-Key` |

Default `usb_port` = 8767, default `phone_port` = 8767. The LAN listener is off until `lan.enabled = true` in config.
Phone-facing routes (section 2) are served on USB and LAN listeners and also on Local (no key needed on Local).
Routes marked *local* answer only on the Local listener (403 elsewhere).

## 2. HTTP API

All responses `application/json` unless stated. Errors: `{"error": "<message>"}` with a 4xx/5xx status.

| Method & path | Notes |
|---|---|
| `GET /api/info` | `Info` (below) |
| `GET /api/state?ev=<n>` | current `State`; if `ev` equals current event counter returns `304` |
| `GET /api/stream` | SSE, see section 3 |
| `GET /api/config` | `Config` (pages + layout) |
| `PUT /api/config` | *local*. Replaces `Config`; validates; bumps `config_rev`; pushes `config` SSE event |
| `GET /api/templates` | `[Template]` |
| `GET /api/widgets` | `[WidgetDef]` catalogue |
| `GET /api/latency` | `{"t": <unix_ms>}` for ping/RTT |
| `POST /api/pair/start` | *local*. Creates a one-time pairing code (valid 120 s). Returns `PairStart` |
| `POST /api/pair/cancel` | *local*. Body `{"attempt": n}` |
| `GET /api/pair/status` | *local*. `{"claims": n}` |
| `POST /api/pair/claim` | LAN. Body `{"code": "123456", "device": "Pixel 4a"}`. Returns `{"key": "<hex64>", "name": "<pc>"}`; code is single use, 5 wrong attempts invalidate it |
| `GET /api/pair` | USB/Local only. Returns `PairData` so a USB-connected phone can store Wi-Fi details |
| `GET /api/phone-app/lib`, `GET /api/phone-app/apk` | The phone app the agent offers, see "Phone app updates" |
| `GET /` | *local*. Editor web UI (served by `editor` crate) |

### Types

```jsonc
// Info
{ "version": "0.1.0", "os": "windows|linux|macos", "pc": "DESKTOP-X", "config_rev": 3, "usb_port": 8767, "lan_port": 8766 }

// State  (also the payload of SSE "stats")
{
  "ev": 1042,                       // monotonically increasing event counter
  "t": 1760000000000,               // unix ms on the PC
  "cpu": { "total": 23.5, "cores": [12.0, 30.1], "freq_mhz": 3600, "temp_c": null },
  "ram": { "used": 8589934592, "total": 17179869184, "percent": 50.0 },
  "disks": [ { "name": "C:", "mount": "C:\\", "used": 1.0e11, "total": 5.0e11, "percent": 20.0,
               "read_bps": 0, "write_bps": 0 } ],
  "net": { "down_bps": 120000, "up_bps": 8000, "ifaces": [ { "name": "Ethernet", "down_bps": 0, "up_bps": 0 } ] },
  "ping": { "host": "1.1.1.1", "ms": 14.2 },        // ms null when unreachable
  "uptime_s": 12345
}

// Config
{
  "config_rev": 3,
  "grid": { "cols": 12, "rows": 6 },
  "theme": { "bg": "#0b0d12", "fg": "#e8ecf4", "accent": "#4da3ff", "radius": 12, "gap": 6 },
  "ping_host": "1.1.1.1",
  "lan": { "enabled": false },
  "pages": [
    { "id": "home", "title": "Home",
      "widgets": [ { "id": "w1", "type": "stat", "x": 0, "y": 0, "w": 3, "h": 2, "options": { "metric": "cpu" } } ] }
  ]
}

// Template: { "id": "system", "title": "System", "icon": "📊", "desc": "...", "widgets": [ {type,x,y,w,h,options} ] }
// WidgetDef: { "type": "stat", "name": "Stat tile", "w": 3, "h": 2, "options": [ {"key":"metric","kind":"enum","values":["cpu","ram","net_down","net_up","disk","ping"],"default":"cpu"} ] }

// PairStart
{ "enabled": true, "pc": "DESKTOP-X", "hosts": ["192.168.1.20"], "port": 8766, "expires_at": 1760000120000,
  "attempt": 1, "check": "AB-12-CD", "code": "123456", "link": "rustbox://pair?...", "qr": "<svg ...>" }

// PairData (stored by phone after USB handshake)
{ "pc": "DESKTOP-X", "hosts": ["192.168.1.20"], "port": 8766, "fingerprint": "<sha256 hex>", "key": "<hex64>" }
```

`check` = first 6 hex chars of the cert fingerprint formatted `AB-12-CD`; shown on PC and on phone, user confirms they match.
`link` = `rustbox://pair?pc=<name>&fp=<fingerprint>&port=<p>&hosts=<h1,h2>&code=<code>`.

### Widget types in the MVP

`clock` (time/date), `stat` (one metric tile with big number), `gauge` (ring), `chart` (rolling line, `metrics: [..]`),
`meters` (cpu/ram/disk bars), `net` (down/up), `ping`. Metrics: `cpu`, `ram`, `disk`, `net_down`, `net_up`, `ping`.
Grid is `cols x rows` (12 x 6); a widget occupies `x,y,w,h` cells, must not overlap on the same page, must fit the grid.

## 3. SSE `/api/stream`

`Content-Type: text/event-stream`. Each message: `event: <name>\ndata: <json>\n\n`. A `: keepalive` comment every 15 s.

| Event | Data | When |
|---|---|---|
| `hello` | `Info` | on connect and when the offered phone app changes |
| `stats` | `State` | every 1 s (only while at least one client is connected; sampler runs only then) |
| `config` | `Config` | on connect and whenever the config changes |
| `page` | `{"page": "<id>"}` | agent asks the phone to switch page |

The phone must treat a stream stall > 5 s as a drop, reconnect with backoff 1s, 2s, 4s, max 10s, and fall back to polling
`GET /api/state` every 2 s while the stream is down.

## 4. Auth and pairing

- The Local listener asks for no key, so it must not answer websites that are open in the PC's browser. Local and USB refuse (403) a request whose `Host` is not `127.0.0.1`, `localhost` or `[::1]` (a site that points its own name at this machine), whose `Origin` is not that host, or that a page of another site sent (`Sec-Fetch-Site`). Programs that send none of these headers are not affected.
- Phone keys: random 32 bytes, hex, stored by the agent (hashed with SHA-256) in `agent.json`; any number of phones.
- USB: the key is exchanged on the first `GET /api/pair` over the tunnel (trusted because USB debugging is authorised).
- Wi-Fi: user clicks "Pair a phone" on the editor -> `POST /api/pair/start` -> QR/code + check string; the phone claims
  with the code over HTTPS (trusting the fingerprint from the QR); then stores `key` + fingerprint and pins it.

## 5. Files

- Agent config dir: `%APPDATA%\RustBox` (Windows), `~/.config/rustbox` (Linux), `~/Library/Application Support/RustBox` (macOS).
- `config.json` (`Config`), `agent.json` (keys, cert, ports), `cert.pem`/`key.pem`.

## 6. Sampling rules

- All `*_bps` fields are **bytes per second** (despite the name); disk `used`/`total` are bytes.

- Sampler runs at 1 Hz only while an SSE client or an editor live-preview is attached.
- CPU/disk/net rates use deltas between samples; first sample reports 0.
- Ping: ICMP not required; TCP connect time to `ping_host:443` is acceptable (document in code).

---

# Protocol v2: widget platform (wave 0)

Everything above stays valid. v2 only adds. `PROTOCOL_VERSION` becomes 2; `Info` gains `"protocol": 2`. A v1 phone keeps working (it ignores `feed` events).

## 7. Widget definitions (catalogue)

`GET /api/widgets` returns `[WidgetDef]`. `WidgetDef` is extended (all new fields optional, defaulted):

```jsonc
{ "type": "weather", "name": "Weather", "category": "Weather & sky", "icon": "🌤", "desc": "...",
  "w": 4, "h": 3, "min_w": 2, "min_h": 2,
  "options": [ OptionDef ],
  "feeds":   ["weather:{location}"],        // feed templates, see section 8
  "actions": ["demo.bump"] }                // actions the widget may invoke, see section 9

// OptionDef
{ "key": "location", "label": "Location", "kind": "string", "default": "", "help": "...",
  "values": ["a","b"],        // enum / multi
  "min": 0, "max": 100, "step": 1,   // number
  "when": {"key":"mode","eq":"custom"} }   // optional: show only when another option equals a value
```

Option kinds: `enum`, `bool`, `multi`, `number`, `string`, `text` (multi-line), `color`, `secret`, `url`, `list` (array of strings), `time` (`HH:MM`), `page` (a page id), `place` (a city name, `lat,lon`, or `<label>@<lat>,<lon>` picked from `GET /api/places?q=<text>&lang=<code>`, a local-only city search). `secret` options store the NAME of a secret (section 11), never the value, in `Widget.options`.
Categories (exact strings, same as the original): `Web & data`, `Time`, `Personal`, `Weather & sky`, `Computer`, `AI & code`, `Layout`, `Control Deck`.
A widget type is valid in `Config` iff it exists in the catalogue returned by `builtin_widget_defs()` (replaces the fixed `KNOWN_WIDGET_TYPES`). Unknown types are rejected by `Config::validate` as before.
Widget `Widget.options` is a JSON object; values are validated against `OptionDef` kind (type only, no range enforcement beyond number min/max). Unknown option keys are kept (forward compatible).

## 8. Feeds (per-widget data, demand-driven)

A *feed* is a named JSON document produced by an agent-side *provider* and pushed to phones when it changes.

- Feed id = `<provider>` or `<provider>:<param>`. `WidgetDef.feeds` are templates: `{key}` is replaced by the widget's option `key` (stringified; empty/missing option -> template skipped). Example: `"weather:{location}"` with `location="Paris"` -> `weather:Paris`.
- The **active set** = union of feeds of all widgets on all pages of the current config. The agent samples a feed only while (a) it is in the active set and (b) at least one SSE client or editor preview is attached. Each provider declares a refresh interval (`min 1 s`), samples are run off the async reactor, and a slow provider never delays others (per-feed timeout 10 s -> `ok:false`).
- SSE event `feed`:
  ```jsonc
  { "id": "weather:Paris", "rev": 12, "t": 1760000000000, "ok": true, "error": null, "data": { ... } }
  ```
  `rev` increases per feed on every change (identical consecutive data does not bump rev and is not re-sent). On connect the agent sends the cached latest event of every active feed right after `config`. When the config changes, feeds leaving the active set stop; entering ones start at once.
- `GET /api/feed/<id>` (URL-encoded) returns the latest `FeedEvent` or 404 (poll fallback, also used by the editor).
- A provider may allow its feed to be asked for while no widget shows it (`Provider::on_request`; today only `sys-procs`). This is for a page of the panel that opens on a tap: it polls `GET /api/feed/<id>` once per interval while it is open. Each request takes at most one sample; nothing is sampled in between, and the result is not sent to the other listeners.
- `GET /api/draft-feed/<id>` (*local*) does the same for any feed: the editor shows a widget with real data before it is saved.
- `GET /api/feeds` (local) lists `[ {id, provider, interval_ms, last_t, ok, error} ]` for diagnostics.
- Built-in demo provider `demo` (feed `demo`): `{ "n": <counter incremented by action demo.bump>, "t": <unix ms> }`, interval 1 s. Widget type `demo-counter` (category `Layout`, hidden from the editor palette unless `?dev=1`) uses it. These exist only to test the platform end to end.

## 9. Actions (phone -> agent)

`POST /api/action` (USB/LAN with key, or Local):

```jsonc
{ "page": "home", "widget": "w3", "action": "demo.bump", "args": { } }
// 200 { "ok": true,  "data": <any json or null> }
// 400 unknown page/widget, action not listed in the widget's WidgetDef.actions, bad args
// 404 no handler registered for the action,   500/200 {"ok":false,"error":"..."} handler failure
```

The agent resolves the widget from the current config and refuses actions not declared by its `WidgetDef.actions`. Handlers are registered by exact action name (`namespace.verb`) with a trait `ActionHandler`; each handler gets `(widget: &Widget, args: &Value) -> Result<Value>`, runs off-reactor with a 10 s timeout, and must not run shell commands unless the widget options explicitly define the command (wave-specific rule). Rate limit: 20 actions/s per key.

## 10. Widget data (user-editable state)

For widgets that store user data (notes, checklists, counters): `GET /api/widget-data/<page>/<widget>` -> JSON (default `{}`), `PUT` same path with a JSON body (<= 64 KiB, 413 otherwise). Persisted under `<data_dir>/widget-data/<page>__<widget>.json`; deleted when the widget disappears from the config. A `PUT` pushes SSE event `widget_data` `{ "page": "...", "widget": "...", "rev": n, "data": {...} }` to every client (so phone edits show in the editor and vice versa).

## 11. Secrets

API keys/tokens never travel in `Config` or to the phone. `<data_dir>/secrets.json` (plain JSON, file permissions restricted where the OS supports it). Local listener only:
`GET /api/secrets` -> `{ "keys": ["slack_token", ...] }` (names only), `PUT /api/secrets` body `{ "name": "slack_token", "value": "xoxb-..." }` (value `null` deletes). Providers read secrets through the `SecretStore` trait; the editor shows `secret` options as a dropdown of existing names plus an inline "set value" field that calls `PUT /api/secrets`. Secret values must never be logged or included in errors/feeds.

## 12. SSE additions

| Event | Data | When |
|---|---|---|
| `feed` | `FeedEvent` | section 8 |
| `widget_data` | `WidgetDataEvent` | section 10 |

Both are ignored by unknown clients. The 15 s keepalive and stall rules are unchanged.

## 13. Phone-side widget contract

The phone keeps a registry `type -> WidgetImpl` and draws unknown types as a placeholder card ("<type>: not supported on this phone"). A widget implementation declares which `State` parts and feeds it reads, draws into a rect with the Theme, and may emit actions (taps) and widget-data writes. The phone sends actions via `POST /api/action` with its key and shows failures as a toast.

## 14. System feeds and actions (group `system`)

All feeds are demand driven (section 8) and need no `State` change. Memory sizes are bytes, `null` = not available on this PC.

| Feed | Interval | `data` |
|---|---|---|
| `sys-x` | 1 s | `{ swap: {used,total}\|null, cpu: {name, temp, power}, gpus: [Gpu], hist: { gpu, vram, swap, gputemp, hotspot, gpupower, gpuclock, cputemp, cpupower: [number] (<= 90 samples, oldest first, absent when the PC has no reading) } }` |
| `sys-procs` | 2 s | `{ total, group_count, groups: [ {name, title, cpu, mem_mb, count, locked, inst: [ {pid, start, cpu, mem_mb} ]} ] }` (top 24 groups by CPU and top 24 by memory, CPU 0..100 of the whole machine; `title` is the name the maker gave the file on Windows; memory there is the private working set, as in the task manager). May be asked for without a widget (section 8): the page behind `stat`, `gauge`, `chart` and `meters` |
| `sys-docker` | 4 s | `{ available, error, containers: [ {id, name, image, project, state, health, status, cpu, mem, mem_bytes} ] }` |
| `sys-battery` | 20 s | `{ devices: [ {name, kind, level, charging} ] }` |
| `sys-apps` | 60 s | `{ supported, can_open, apps: [ {id, name} ] }` |
| `sys-ctime` | 30 s | `{ supported, enabled, today: {sec, apps: [{name, sec}]}, week: {...}, days: [ {date, sec} x7 ] }` |

`Gpu` = `{ name, vendor, integrated, util, vram_used, vram_total, shared_used, shared_total, temp, hot_spot, mem_temp, power, power_limit, clock, mem_clock, fan, fan_rpm, driver, source }`.

Actions (all declared in the widgets' `actions`; handlers re-check everything):

| Action | Widget types | Args | Rules |
|---|---|---|---|
| `sys.kill` | `processes` | `{pid, start, all}` | `allowKill` must not be `false`; `(pid, start)` must be in the last `sys-procs` snapshot and match the live process; never the agent itself, never a protected system process; `all` ends every listed instance of the group |
| `sys.docker` | `docker` | `{id, op: start\|stop\|restart}` | widget option `control` must be `true`; `id` must be in the last container list |
| `sys.open` | `apps` | `{id}` | `id` must come from the agent's own app scan |
| `sys.ctime` | `computer-time` | `{enable}` | switches tracking on/off, persisted in `<data_dir>/computer-time.json` |

`State` is unchanged (no additive fields were needed). The catalogue entries of `stat`, `gauge`, `chart`, `meters` moved from the core definitions to `catalogue/system.json` (full option sets; the MVP metric names `disk`, `net_down`, `net_up` stay valid).

---

# Phone audio (voice link)

`GET /api/voice` with `Connection: Upgrade`, `Upgrade: rustbox-voice` and the usual key (USB and LAN) answers `101` and turns the
connection into a two-way stream of frames: `kind: u8`, `len: u16 LE`, `payload` (`crates/protocol/src/voice.rs`).

| Kind | From | Payload |
|---|---|---|
| 1 `AUDIO` | both | PCM, 48 kHz mono signed 16-bit LE, 10 ms per frame. Phone to PC = microphone, PC to phone = what the PC plays |
| 2 `PING` / 3 `PONG` | phone / agent | 8 bytes sent back unchanged, once a second. 6 s of silence ends the call |
| 4 `FLAGS` | phone | one byte: 1 speaker, 2 microphone, 4 play the microphone on the PC's speakers, 8 record it, 16 mute the PC's own output |
| 5 `STATUS` | agent | JSON `{ "cable": bool, "recording": "<file>"\|null, "error": "..."\|null }`, after every ping |

- The agent captures only while flag 1 is set, and everything except its own process (Windows 10 2004+), so the phone never hears itself.
- The microphone goes to the "CABLE Input" output when VB-CABLE is installed (other programs then see it as the microphone "CABLE Output"), to the default output
  with flag 4 and to `<data_dir>/recordings/phone-<date>.wav` with flag 8. Without any of these it is received and dropped.
- Both ends play from a jitter buffer (50 to 180 ms, grows after dropouts); a backlog is cut instead of becoming delay.
- Flag 16 mutes the default output for the time of the call and restores it. An agent that is killed meanwhile leaves it muted.

## Phone app updates

The phone app updates itself from the agent, over the same connection as everything else.

- `android/build.ps1` puts `librustbox_phone.so`, `rustbox-phone.apk` and `phone.json` into the folder `phone` next to the agent's program
  (`RUSTBOX_PHONE_DIR` names another one). The agent notices a new `phone.json` within a second while a phone is connected.
- `Info.phone_app` = `{abi, shell, apk_shell, lib_sha256, lib_size, apk_sha256, apk_size}`, absent without that folder. The download routes need the
  phone's key and answer 404 when the file does not match its checksum.
- A phone whose library has another checksum downloads `/api/phone-app/lib`, checks it, keeps it in its private folder and restarts as soon as
  nobody has touched it for 6 s and no call is on. After 4 s of running the new version is confirmed; one that fails to start twice is given up and never
  fetched again, and the version inside the installed package runs instead.
- `shell` counts changes of the Java part and the manifest: the oldest one the library runs in (`NEEDS_SHELL` in `core/engine.rs`). Only a phone with
  an older shell downloads the whole APK by itself, and Android asks the user to confirm. `apk_shell` is the one inside the APK (`Engine.SHELL`); when it
  is newer than the phone's, the widgets that need it offer to install it.
- `POST /api/phone/report` carries `"app"`, the checksum that runs; `GET /api/phones` returns it for every phone and the offered one as `app`.
- The report also carries `"screen": [w, h]` (size in the panel's own units) and `"lang"` (the language it shows); the editor previews the panel with them.
