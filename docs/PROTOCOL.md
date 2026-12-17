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
| `hello` | `Info` | on connect |
| `stats` | `State` | every 1 s (only while at least one client is connected; sampler runs only then) |
| `config` | `Config` | on connect and whenever the config changes |
| `page` | `{"page": "<id>"}` | agent asks the phone to switch page |

The phone must treat a stream stall > 5 s as a drop, reconnect with backoff 1s, 2s, 4s, max 10s, and fall back to polling
`GET /api/state` every 2 s while the stream is down.

## 4. Auth and pairing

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
