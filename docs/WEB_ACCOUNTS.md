# Web accounts widgets (wave 2, group `web-accounts`)

Feeds, intervals and actions are listed in the header of `crates/agent/src/providers/web_accounts.rs`;
widget options are in `crates/protocol/catalogue/web-accounts.json`. This page is the user-facing setup guide.

## Credentials

Every password, token or key is stored with `PUT /api/secrets` (editor: the `secret` option's "set value" field).
A widget option holds only the **name** of the secret. Values never go to the phone, the feeds, the config or logs.

## Address rules

Addresses typed into options (Home Assistant, Jellyfin, printers, cameras, brokers) may point to the LAN or this
PC. Link-local (`169.254.0.0/16`, `fe80::/10`), unspecified, multicast and cloud-metadata addresses/names are
refused before any connection. Redirects are not followed; answers are size limited (4 MiB JSON, 2 MiB pictures).
HTTPS with a self-signed certificate is not accepted (use http on the LAN); Bambu printers (self-signed by design)
are the one exception, they are reached on port 8883 with the access code.

## Per widget

| Widget | Setup |
|---|---|
| `mail` | `accounts`, one per line: `name\|host[:port]\|user\|secret\|folders\|tls`. Example `Home\|imap.gmail.com\|me@gmail.com\|gmail_app\|INBOX,Work`. Use an **app password**. Only `STATUS` counts are read; nothing is opened, fetched or marked. Plain IMAP (`tls` = `0`) only for localhost. |
| `inbox` | `curl -X POST http://127.0.0.1:8765/api/notify -d '{"title":"Build","text":"passed","level":"info"}'` (`level`: info, warn, error; with the phone key on USB/LAN). Hold the widget to clear. |
| `slack` | Slack app user token (`xoxp-...`, scopes `search:read`, `im:read`, `im:history`, `users:read`) in a secret. |
| `trello` | API key and token in two secrets. `open` lets a tap open the card in this PC's browser. |
| `ha` | URL, long-lived token secret, `items` one entity per line `light.kitchen\|Kitchen`. Tap = toggle (lights, switches, fans, automations, locks, covers), run (scenes, scripts), press (buttons). `control` off = read only. |
| `ha-voice` | Same URL/token. `control` must be on. Type text or tap a quick phrase; the reply is shown. |
| `hadash` | Reachability card only. |
| `mqtt` | `broker` `[user@]host[:port]` (TLS), `mqtt://localhost` for plain; `topics` `key=topic/filter`; `actions` `id\|label\|topic\|payload\|retain`; `control` on to allow them. |
| `jellyfin` | URL and API key secret (Dashboard > API keys). Uses the first enabled user for Continue/Latest. |
| `camera` | Snapshot or MJPEG URL, or `secret:NAME` when the URL holds credentials. JPEG only. |
| `klipper` / `octoprint` | URL (`http://printer.local:7125`, `http://octopi.local`) and key secret (Klipper's is optional). |
| `bambu` | LAN mode on, printer IP, serial number, access code secret. |
