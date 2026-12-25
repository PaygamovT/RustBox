# Parity with PhoneBox

Source of truth for "everything in the original". Status values: `todo`, `wip`, `done`, `done (basic)` (exists but options/behaviour are a subset).
Update this file in the same commit that changes a status. Original checked at `eeaffbce4cec1e5434988eeb20da86428805c5fa` (2026-12-22): 167 widgets, 36 templates. Catalogue coverage does not imply complete option or behaviour parity.

## Status log

- 2026-12-22: enabled/sub pages, home page, idle return, wrap-around navigation, grid editor mode, classic card appearance and theme presets implemented. Added Numpad and NAS, Weather and TrueNAS templates. The catalogue and templates now cover all upstream types and template IDs (with the existing renamed home and system templates). NAS is a basic read-only implementation with per-widget server settings, system trust or an explicit certificate fingerprint. Global server settings, certificate discovery, live CPU/network/temperature graphs, full pool detail, and end-to-end testing against NAS hardware remain pending.
- Wave 0 (platform) **done and verified**: protocol v2, agent platform (providers/feeds/actions/widget-data/secrets), phone widget registry + drawing toolkit, editor schema-driven options + secrets. Verified end to end on a real phone (Flip 3): tap on `demo-counter` -> `demo.bump` action -> agent feed -> SSE -> counter shows 3. 271 tests green.
- Group `system` (Computer): stat/gauge/chart/meters full options, gpu, topprocs, processes (guarded kill), docker, computer-time, apps, batteries, chargecare implemented; see "System group notes" below for what is verified and what is not.
- Wave 1 in preparation: groups `time`, `weather-personal`, `system`, `media-input`, then `layout` (stack, pagebuttons) + templates.

## Waves

| Wave | Content | Depends on |
|---|---|---|
| 0 | Platform: generic widget registry + per-widget data feeds, actions (`POST /api/action`), option schema, secrets store, demand-driven providers, phone widget API, editor generic options | - |
| 1 | System, Time, Weather, Personal, Layout widgets (offline or simple public APIs): GPU, processes, media/volume, shortcuts, clipboard, docker, clocks/timers/calendar, weather, notes/checklist, stack, page buttons | 0 |
| 2 | Web & data integrations: stocks, crypto, feeds, mail, Slack, Discord, Steam, MQTT, Home Assistant, printers, Jellyfin, websites, Trello, GitHub/Gitea... plus remaining Computer widgets | 0 |
| 3 | AI & code: quotas (Claude/Codex/Grok/...), local sessions, hooks, permission prompts, llama-swap, GitHub reviews/CI | 0, 2 (GitHub) |
| 4 | Control Deck (65 widgets): audio mixer/routing, media, OBS, hotkeys/macros, power, window layouts, soundboard, MIDI/OSC | 0, 1 |
| 5 | Platform: Linux/macOS agent, tray/menu bar, installers (setup.ps1/sh, winget/scoop), updates, 13+ UI languages, plugins, browser panel, appearance (fonts/wallpaper/presets), multi-phone, rules engine, notifications, pairing extras, iOS companion (optional) | 0 |

Templates (36) are added with the widgets they need; each wave lists the templates it unlocks.

### Latest catalogue option audit (2026-12-22)

The upstream catalogue has an option key absent from the RustBox catalogue for each of the following 37 widget types. Some capabilities have different RustBox settings or a partial implementation, so this is a checklist for reviewing behaviour, beyond the existing widget status rows.

| Type | Upstream option keys absent from RustBox |
|---|---|
| `stat`, `gauge`, `chart` | `drive`, `cpuCore` |
| `processes` | `groupByApp` |
| `media` | `source`, `volume`, `listen`, `keepPlaying`, `lyrics`, `silenceSpeakers`, `localFileArt` |
| `lyrics` | `style`, `giveTo` |
| `codexbar` | `showOverview` |
| `hadash` | `kiosk`, `transparent` |
| `hermes-office` | `tasks` |
| `dictate` | `language`, `offline` |
| `pet` (more) | `sprites`, `reactCi`, `reactQuota` |
| `games` | `covers`, `totals`, `period`, `picker` |
| `spectrum` | `source` |
| `shortcuts`, `app-dock`, `hotkeys`, `macro-pad`, `project-launcher`, `snippets`, `script-pad` | `ids` |
| `button` | `id`, `cover` |
| `trackpad` | `inertialScroll`, `haptics`, `scrollHaptics` |
| `steam-library` | `games`, `storeCovers`, `allowLaunchOthers` |
| `command` | `commandUnix` |
| `html` | `swipe`, `spectrum` |
| `quotas`, `codexbar` | `showRemaining` |
| `quotaring` | `layout`, `limit2`, `limit3`, `showRemaining` |
| `sessions` | `workBuddyHistory`, `workBuddyApprovals`, `vibeApprovals` |
| `github` | `countToReview`, `countMyPrs`, `countNeedsMe`, `countCiFailed`, `countMentions`, `layout` |
| `pet` | `look`, `screenColor`, `faceColor`, `tap`, `diskHigh` |
| `phoneapps` | `badges` |
| `ha-voice` | `offline`, `tts` |
| `bambu` | `camera` |
| `feeds` | `category` |
| `exchange` | `bcra`, `banrep` |
| `camera` | `camera`, `control` |
| `audio-mixer` | `routeOutput` |
| `pc-listen` | `keepPlaying` |

## Widgets
| Wave | Category | Type | Name | Status |
|---|---|---|---|---|
| 1 | Computer | `app-console` | App console | done (basic): keys and dial from per-app profile lines in the widget options (the original keeps them in global settings); the dial is two tap halves, not a rotary; Windows only |
| 1 | Computer | `apps` | All apps | done (basic): pages, pinned names first, search (panel keyboard); letter tiles instead of icons |
| 1 | Computer | `batteries` | Device batteries | done (basic) |
| 1 | Computer | `button` | Big button | done (basic): one `keys:`/`run:`/`ps:`/`open:` action from the options; no uploaded picture |
| 1 | Computer | `chargecare` | Battery care | placeholder, not offered in the editor: nothing here controls the charging |
| 1 | Computer | `clipboard` | Clipboard history | done: opt-in recording, memory only, private copies skipped, tap copies again (+ optional paste); not verified live |
| 1 | Computer | `command` | Command | done (basic): PowerShell on Windows, `sh` elsewhere, one command field (no separate Linux/macOS command) |
| 1 | Computer | `computer-time` | Computer time | done |
| 1 | Computer | `docker` | Docker | done |
| 1 | Computer | `gpu` | GPU details | done |
| 1 | Computer | `lyrics` | Synced lyrics | done (basic): LRCLIB lookup (opt-in), synced/plain lines, offset and per-player offsets; no `giveTo` option (a neighbour above, below or beside takes the place); not verified live |
| 1 | Computer | `media` | Now playing | done (basic): Windows SMTC title/artist/cover/progress, play/pause/prev/next, optional 10 s back/forward and volume row; no phone-only source, listen-to-PC-audio, per-app volume or keep-playing; not verified live |
| 1 | Computer | `processes` | Processes | done |
| 1 | Computer | `shortcuts` | Shortcut grid | done (basic): shortcuts are lines in the widget options (key combos, programs, PowerShell, open); no global shortcut store or uploaded pictures |
| 1 | Computer | `spectrum` | Spectrum bars | done (basic): WASAPI loopback FFT, frames streamed in 1 s batches (about 1 s latency); source is always everything, album style uses the accent; not verified live |
| 1 | Computer | `topprocs` | Top processes | done |
| 1 | Computer | `trackpad` | Trackpad | done (basic): move/tap/hold-drag/two-finger right-click and scroll, edge scroll bar, batched at 10/s; no inertia, haptics or double-tap drag; not verified live |
| 1 | Computer | `numpad` | Numpad | done (basic): 17 physical keypad virtual keys, control per widget, extended Enter and rate limiting; Windows only; live input not verified |
| 1 | Computer | `volume` | Volume | done: master volume slider (drag), mute; not verified live |
| 1 | Layout | `pagebuttons` | Page buttons | done (basic): `ids`, `labels`, `title`; auto grid of buttons, current page highlighted, tap opens the page; editor has a page picker |
| 1 | Layout | `stack` | Smart Stack | done (basic): vertical swipe / dots / `interval` rotation with slide animation, `showDots`; children get taps, long-press, actions (`<stack>.<n>`) and data (inside the stack's document); no nested stacks; the editor shows each child's own settings form |
| 1 | Personal | `agenda` | Agenda | done (basic): ICS files/URLs only (option `source`), no Windows/macOS system calendar; not verified live against Google/Outlook URLs |
| 1 | Personal | `battery` | Phone battery | basic: reads `/sys/class/power_supply`, which Android normally hides from apps, so expect "Battery unavailable" until it goes through `BatteryManager` (JNI); never seen working on a phone |
| 1 | Personal | `breathe` | Breathe | done |
| 1 | Personal | `checklist` | Checklist | done |
| 1 | Personal | `counter` | Counter | done |
| 1 | Personal | `label` | Title | done |
| 1 | Personal | `note` | Note | done |
| 1 | Personal | `pcswitch` | Computers | placeholder, not offered in the editor (needs multi-PC pairing in the phone manager) |
| 1 | Personal | `pet` | Pet | done (basic): own slime; reacts to taps, AI sessions (waiting, working), load and music, optional sounds; no sprite folders, no CI and quota reactions |
| 1 | Personal | `phoneapps` | Apps (this device) | done (basic): the launcher's apps with icons, search, filter, launch (`android/java/Apps.java`, shell 2: an older installed APK offers the new one on a tap); no badges; not verified on a phone yet |
| 1 | Personal | `photos` | Photo frame | done (PC folder + Immich; not verified live against Immich) |
| 1 | Personal | `quote` | Quote | done |
| 1 | Time | `alarm` | Next alarm | done (basic): own alarms stored in widget data (add/toggle/delete on the phone, daily repeat); rings (sound, vibration, pulsing widget, its page comes to the front) until tapped, while the app is open; the original reads Android's next alarm |
| 1 | Time | `analog` | Analog clock | done |
| 1 | Time | `calendar` | Calendar | done (month grid, ‹ › browse, week number, Monday-first; no locale/week-start setting) |
| 1 | Time | `clock` | Clock | done (status line = CPU/RAM/uptime plus the quota line `Claude 62% · Codex 38%` of the `providers` option from the ai-code feed `quotas:<providers>|<status>`; weather line needs a `weather:{location}` feed from the weather group, not verified live) |
| 1 | Time | `countdown` | Countdown | done |
| 1 | Time | `focushistory` | Focus history | done (basic): minutes arrive via action `focus.add` from Pomodoro taps, shown from feed `focus`; steps that end unattended are credited on the next tap of that Pomodoro |
| 1 | Time | `nextup` | Next up | done (basic): same ICS source as agenda |
| 1 | Time | `pomodoro` | Pomodoro | done (basic): full plan/sequence/rounds/tapToStart/long-break logic, state in widget data; vibration and optional sound at the end of a step |
| 1 | Time | `prayer-times` | Prayer times | done: offline calculation, 6 methods, Hanafi, high-latitude rule, corrections by minutes; the day as a ring or a list; pulses at prayer time until tapped (`blink`, `blinkMinutes`), optional sound, a message on other pages; Ramadan check for Umm al-Qura is tabular; compared with aladhan.com for Seoul |
| 1 | Time | `progress` | Time progress | done |
| 1 | Time | `stopwatch` | Stopwatch | done |
| 1 | Time | `timer` | Quick timer | done (basic): presets, run/pause/clear; at the end sound, vibration and a full-widget alert until dismissed, its page comes to the front |
| 1 | Time | `water-intake` | Water intake | done (basic): +250/+500/undo (original has a free amount field), reminder in the widget, a message on other pages, vibration and optional sound (8:00-22:00) |
| 1 | Time | `wordclock` | Word clock | done |
| 1 | Time | `worldclock` | World clocks | done (compiled-in tz database via chrono-tz) |
| 1 | Weather & sky | `air` | Air quality | done |
| 1 | Weather & sky | `forecast` | Forecast | done |
| 1 | Weather & sky | `moon` | Moon | done |
| 1 | Weather & sky | `sun` | Sun & moon | done |
| 1 | Weather & sky | `weather` | Weather | done; a tap on it or on `forecast` opens a full-screen page: next hours, 7 days, wind, humidity, UV, pressure, visibility, dew point, air, sun, moon |
| 2 | Computer | `chart` | Chart | done (basic) |
| 2 | Computer | `dictate` | Dictation | done (basic): the phone has no speech recognizer in this build, so the text is written in the widget's own field on the on-screen keyboard and typed on the PC (Windows `SendInput`, behind `control`, optional Enter, key row behind `keys`); no elevation check; not verified live |
| 2 | Computer | `discord` | Discord | done (basic): voice channel, members (no speaking indicator), mute/deafen/leave, join, notifications, `list`/`focus` layouts (no server icons, no screen share / soundboard / chat of the voice channel); needs your own Discord application (client id + secret) and one approval in Discord; tested against a stub IPC only, not verified live |
| 2 | Computer | `discord-bar` | Discord current channel | done (basic): bar with channel, members and Mute/Deafen/Leave (compact letters when narrow, stacked on portrait); no screen-share/chat buttons; not verified live |
| 2 | Computer | `discord-chat` | Discord quick view | done (basic): shows the DMs/mentions Discord notifies about (the local IPC does not carry the chat of a voice channel), tap opens the channel when `control` is on; not verified live |
| 2 | Computer | `discord-pings` | Discord ping ticker | done (basic): cycling ticker with Next/Clear (clear is agent-side), text option; not verified live |
| 2 | Computer | `games` | Games | basic: draws FPS, frame time, lows, 2-minute chart and hardware lines from `<data dir>/games-live.json` written by an external collector (like the original, which also relies on a collector); no covers, picker, play-time board or per-game sessions |
| 2 | Computer | `gauge` | Gauge | done |
| 2 | Computer | `meters` | Memory & disks | done |
| 2 | Computer | `obs` | OBS Studio | done: obs-websocket 5 (password from the secret store), LIVE/REC timers, pause, scene buttons, mic mute, record/pause/stream/scene/mic behind `control` (default on like the original), scenes validated against OBS's live list; tested against a stub server, not verified against real OBS |
| 2 | Computer | `onair` | On air | done (basic): microphone/camera in use from the Windows consent store (mic also from ALSA on Linux), OBS recording/streaming, or a value a rule pushed; no HTTP push endpoint (the original's `push` source is fed by rules only), no macOS; not verified live |
| 2 | Computer | `rules` | Rules | done (basic): rules text `name | condition | action` in the widget, evaluated by the agent while the widget is on a page and a phone/editor is connected (the original runs always); signals mic, camera, cpu, ram, time, push.<key>; `for N` hold, 4 s release, notify cooldown; actions only `push <key> on|off` and `notify <text>`; Pause 1 h button; no page switching, calendar/battery/media signals or settings-page editor |
| 2 | Computer | `stat` | Metric tile | done; a tap on CPU or memory (also on `gauge`, `chart`, `meters`) opens a full-screen page: load of every thread, last minute, the top 24 programs by CPU or memory. The PC counts them only while the page is open |
| 2 | Computer | `steam` | Steam friends | done (basic): friends from the Steam Web API (key in the secret store, vanity names resolved), status, game, last seen; initials instead of avatars; friends list must be public; tested against a stub API only |
| 2 | Computer | `steam-activity` | Steam friend activity | done (basic): online/offline/started/stopped playing alerts from diffing the friends list every 30 s, last 30 kept in memory; no chat; tested against a stub API only |
| 2 | Computer | `steam-library` | Game library | done (basic): installed Steam games from the local appmanifests (all library folders), favorites first, limit, tap twice to start `steam://rungameid` behind `allowLaunch`; no Epic/EA/GOG/Ubisoft/other games, covers, or shortcuts list; not verified against a real Steam install |
| 2 | Web & data | `bambu` | Bambu Lab printer | done (basic): MQTT/TLS LAN report (state, %, time left, layer, temperatures); host/serial/access-code secret are widget options (the original keeps printers in global settings); no camera; not verified on a real printer |
| 2 | Web & data | `camera` | Camera | done (basic): snapshot or MJPEG URL (`secret:NAME` keeps credentials hidden), 1 picture per 1-60 s (the feed platform minimum is 1 s, the original does 5 fps RTSP through ffmpeg; no RTSP); tap toggles whole picture; not verified on a real camera |
| 2 | Web & data | `crypto` | Crypto prices | done (basic): CoinGecko prices, 24 h change, 7-day trend; coins are a comma-separated string (feed templates cannot use list options); CoinGecko rate limits apply (5 min refresh); verified live |
| 2 | Web & data | `exchange` | Exchange rates | done (basic): ECB rates via Frankfurter (daily change, 30-day trend) + optional Bank of Russia RUB; BCRA (ARS) and Banrep (COP) missing; currencies are a comma-separated string; verified live |
| 2 | Web & data | `feeds` | News feeds | done (basic): RSS 1.0/2.0 and Atom, merged newest first, `Name=url` naming, feed filter, lines/source/time options, swipe pages, tap opens the article on the PC (`open`, only links of the last snapshot); no feed categories (the original keeps feeds in global settings); verified live (BBC, hnrss) |
| 2 | Web & data | `guba` | Stock forum | done (basic): East Money list page with JSON API fallback, count option; the bundled phone font has no CJK glyphs (Chinese titles show as boxes); verified live |
| 2 | Web & data | `ha` | Home Assistant | done: entity tiles, tap toggles lights/switches/fans/automations/locks/covers, runs scenes/scripts/buttons; entities and token secret are widget options; `control` re-checked by the agent; not verified against a real Home Assistant |
| 2 | Web & data | `truenas` | NAS | done (basic): read-only TrueNAS JSON-RPC and Unraid GraphQL, overview/pools/alerts/disks plus Unraid Docker, verified TLS or explicit certificate pin; per-widget settings, partial metrics, hardware not verified |
| 2 | Web & data | `ha-voice` | Home Assistant voice | done (basic): typed text or quick phrases to the conversation API, reply shown; no speech recognition or TTS on the phone (macroquad has none), no offline option; not verified against a real Home Assistant |
| 2 | Web & data | `hackernews` | Hacker News | done: front page via HN Algolia (one request; the original walks the Firebase API), rank/points/comments/domain/age, swipe pages; verified live |
| 2 | Web & data | `hadash` | Home Assistant dashboard | done (basic): status card only (online/unreachable, address, dashboard path); the panel cannot embed web pages, so no kiosk/transparent options |
| 2 | Web & data | `html` | Custom HTML | done (basic): HTML is shown as formatted text (headings, paragraphs, lists, tables flattened; no CSS, scripts or `phonebox` bridge) from the option or from the text of a web page; `swipe` option missing; editor preview is a script-less sandboxed iframe |
| 2 | Web & data | `image` | Image | done: PNG/JPEG from a URL, shrunk by the agent to 720 px, reload minutes, fit, caption; no GIF/WebP/MJPEG; SSRF-guarded fetch; verified live (picsum) |
| 2 | Web & data | `inbox` | Notifications | done (basic): `POST /api/notify` (title, text, level) feeds a 50-item list, hold to clear |
| 2 | Web & data | `jellyfin` | Jellyfin | done (basic): now playing, continue watching, latest with posters (API key secret, first enabled user); read-only; HTTPS with a self-signed certificate is refused; not verified against a real server |
| 2 | Web & data | `klipper` | Klipper printer | done (basic): Moonraker progress, ETA, layers, tool/bed temperatures for one printer per widget (the original lists several); not verified on a real printer |
| 2 | Web & data | `mail` | Mail | done (basic): IMAP STATUS counts per account/folder (TLS, app password as secret, accounts typed in the widget options, plain IMAP only on localhost); not verified against a real mailbox |
| 2 | Web & data | `mqtt` | MQTT | done (basic): background connection, values by key, buttons for configured publish actions (`control`); no toggles/sliders; not verified against a real broker |
| 2 | Web & data | `octoprint` | OctoPrint printer | done (basic): job progress, ETA, file, nozzle/bed/chamber temperatures for one printer per widget; not verified on a real printer |
| 2 | Web & data | `push` | Pushed value | done (basic): `POST /api/push/<key>[?ttl=s]` (JSON or text; kept in memory, lost on agent restart; the original persists) and ntfy topics (`ntfy://server/topic`, polled every 10 s, bearer token from secret `ntfy_token`); big value, gauge and list styles, initial value; not verified against a real ntfy server |
| 2 | Web & data | `slack` | Slack | done (basic): unread mentions and unread DMs through a user token secret, optional text and message on other pages; not verified against a real workspace |
| 2 | Web & data | `stocks` | Stocks | done (basic): Yahoo chart API (any ticker, intraday 5 min series) + Tencent for sh/sz/bj/hk codes (names of Tencent quotes are GBK and dropped, code shown), list and chart-grid modes, red-up/green-up; symbols are a comma-separated string option (the original keeps the watchlist in global settings); verified live |
| 2 | Web & data | `trello` | Task board | done (basic): open cards by due date with board/list filter, done/no-due toggles; tap opens the card in this PC's browser (`open`, only addresses of the last card list); key and token are secrets; not verified against a real account |
| 2 | Web & data | `websites` | Website status | done (basic): plain HTTP GET per site (status, ms, error), `Name=url` naming, times; link-local/cloud-metadata targets are refused, private networks allowed; no TLS fingerprint pinning or expected-status options of the original; verified live |
| 3 | AI & code | `codexbar` | CodexBar | done (basic): same cards as `quotas` (rotation, page size, list layout, Codex session line); providers read: Claude (OAuth usage API), Codex (local session logs), Ollama, Z.ai; no cost overview card (`showOverview`); not verified live |
| 3 | AI & code | `gitea` | Gitea | done (basic): REST API with a token secret (`gitea_token`), review requests, own PRs with CI, unread count and titles; plain http only for local addresses, no redirects; tapping does nothing; verified against a fake server only |
| 3 | AI & code | `github` | GitHub | done (basic): REST/GraphQL with a token secret (`github_token`) instead of the `gh` CLI; review requests, own PRs with CI and review state, unread notifications; verified against a fake server only, not live |
| 3 | AI & code | `github-stars` | GitHub stars | done (basic): up to 8 public repos, change since the last earlier day / over the week from a local history (UTC days, `github-stars.json`); optional secret `github_token` raises the rate limit; not verified live |
| 3 | AI & code | `hermes-office` | Hermes office | basic: gateway state (pid checked), profiles as agents (busy/idle from the state.db modification time) and kanban board names; no tokens/cost/tasks (needs the SQLite stores, no SQLite dependency here); view styles list and cards only; not verified against a real Hermes |
| 3 | AI & code | `llama-swap` | llama-swap | done (basic): models, version, requests and tokens today, generation speed, last request; server address is a widget option (the original keeps it in Settings); no in-flight requests (needs the `/api/events` stream); not verified against a real llama-swap |
| 3 | AI & code | `quotaring` | Quota ring | done (basic): ring with pace marker for the first three limits of Claude/Codex/Ollama/Z.ai; the other providers of the picker show "not supported"; not verified live |
| 3 | AI & code | `quotas` | AI quotas | done (basic): cards/list, burn-rate forecast, pace marker, page size + rotation, Codex latest session line; providers: Claude (reads `~/.claude/.credentials.json`, never refreshes), Codex (local session logs, no CLI app-server), Ollama, Z.ai (secrets `ollama_api_key` / `zai_api_key` or env); Antigravity, Grok, OpenCode(+Go), MiniMax, Command Code, Cline, Mistral Vibe, Kiro, Kimi, Cursor show "not supported"; default providers are Claude + Codex; not verified live |
| 3 | AI & code | `sessions` | AI sessions | done (basic): Claude Code and Codex sessions from their local transcripts (working / waiting for a tool or approval / idle), grid or list; no hooks, so no Allow/Deny from the phone, no WorkBuddy/Vibe/Cursor/OpenCode/Grok/Antigravity sessions |
| 4 | Control Deck | `app-dock` | Application dock | done (basic): programs/links listed in the options (original: computer-side control ids); no per-app icons |
| 4 | Control Deck | `app-volume` | Application volume | done (basic): per-program fader + mute + level from the default output's sessions (Core Audio), pin one program with `application`; meter refreshes once a second (instant peak, no peak hold from the agent); not verified on a phone |
| 4 | Control Deck | `audio-balance` | Channel balance | done (basic): left/right channel faders (only devices exposing two channel volumes); level meter of the default output; not verified live |
| 4 | Control Deck | `audio-devices` | Audio devices | done: outputs and microphones in one card, tap sets the default device (all/media/communications/console role), device filters and labels; switching uses the undocumented `IPolicyConfig` COM interface (as every audio switcher does), the device must be in the live list and pass the widget's filter; not verified live (switching changes the user's real default device) |
| 4 | Control Deck | `audio-ducking` | Audio ducking | done (basic): while the default microphone is above a level for 0.2 s every program's volume drops to `level`% and returns 1.5 s after the voice stops; runs only while the widget is on a visible page and the phone is connected (the original runs always); originals persist in `audio-duck.json` and are restored on the next start; not verified live |
| 4 | Control Deck | `audio-inputs` | Microphone selection | done: default microphone choice, role/layout/devices/labels like outputs; not verified live |
| 4 | Control Deck | `audio-meter` | Audio levels | done (basic): output left/right + microphone left/right at 20 fps (frames per 1 s sample, like `spectrum`), or one named device at 1 Hz; bar and vertical-with-peak-hold styles; not verified on a phone |
| 4 | Control Deck | `audio-mixer` | Application mixer | done (basic): every program that plays sound, fader + mute + meter, horizontal or vertical, optional `application` pin; programs are grouped by exe name, sessions of the default output only; not verified on a phone |
| 4 | Control Deck | `audio-outputs` | Output selection | done: default output choice (see `audio-devices`); not verified live |
| 4 | Control Deck | `audio-profiles` | Audio profiles | done (basic): profiles are lines in the widget (`Name | out=.. | in=.. | volume=.. | mic=mute/open | app:name=NN`), not profiles saved elsewhere on the PC; devices resolved by name against the live list; not verified live |
| 4 | Control Deck | `audio-routing` | Application routing | basic: lists the configured `application | output` routes and whether the application is playing; no routing action (Windows has only an undocumented, version-dependent interface for per-app outputs, not attempted); the card says so |
| 4 | Control Deck | `brightness` | Display brightness | done (basic): DDC/CI monitors through the Windows monitor API and laptop panels through WMI (PowerShell, fixed script, integer only); set from the phone, monitor chosen by name or listed from the live monitors; not verified live (this PC has no DDC/CI monitor to try) |
| 4 | Control Deck | `desktops` | Virtual desktops | done (basic): previous/next/jump via Ctrl+Win+arrows, current desktop read from the registry; cannot create or remove desktops |
| 4 | Control Deck | `dev-servers` | Development servers | done: start, stop (second tap), running/stopped state with last output; options layout/colours; the agent keeps the child process, servers stop with the agent only when the agent drops them (stop_all is not wired to shutdown) |
| 4 | Control Deck | `device-volume` | Device volume | done: fader + mute for a chosen output (name/id, blank = default), live level; not verified on a phone |
| 4 | Control Deck | `discord-controls` | Discord controls | done (basic): Mute / Deafen / Leave of the current voice channel through the Discord IPC of `computer_apps` (same feed and `discord.control` action, needs `control`); the original sends assigned hotkeys instead; shows Discord setup states; connected state not screenshotted (no Discord stub here); not verified live |
| 4 | Control Deck | `display-profiles` | Display profiles | basic: `display:extend|clone|internal|external` (DisplaySwitch.exe) or any `run:` tool; no resolution/refresh/arrangement of its own |
| 4 | Control Deck | `equalizer` | Equalizer | basic: ten bands -12..+12 dB written to an `rustbox-eq.txt` for Equalizer APO (third-party driver, not included; the user adds `Include: rustbox-eq.txt`); status line says when APO is missing or its config folder is read-only; the original's Linux PipeWire path is not implemented; not verified (APO not installed here) |
| 4 | Control Deck | `external-mixer` | External mixer | basic: detects Voicemeeter and VB-Audio Cable and lists the configured strip names; no control (needs Voicemeeter's remote API DLL, a third-party driver) |
| 4 | Control Deck | `focus-profile` | Focus profiles | done (basic): routines you write in the widget (`Name: step; step`) with steps keys / focus / wait / obs-scene / obs-record / obs-camera / obs-replay / obs-stream stop; validated whole before running, OBS scenes checked live, `control` off by default; the original runs routines configured in the desktop Control Deck (no power plans, services, Focus Assist); keys and window focus need Windows, not verified live |
| 4 | Control Deck | `hotkeys` | Keyboard shortcuts | done (basic): key combinations listed in the options; the original assigns shortcuts per application |
| 4 | Control Deck | `macro-pad` | Macro pad | done: chains of keys/type/wait/run/open (max 16 steps, 15 s of waits) with running/ok/failed state |
| 4 | Control Deck | `media-favorites` | Spotify favorites | done (basic): saves/removes the current Spotify track through the Web API (token secrets, refresh-token exchange); heart + state from `spotify-now`; no Connect/OAuth flow (supply the refresh token yourself, see docs/DECK_MEDIA.md); tested against a fake Spotify API only, not verified live |
| 4 | Control Deck | `media-modes` | Shuffle and repeat | done: shuffle and repeat (off/all/one) of the selected or pinned Windows media session (SMTC), disabled with a note when the player does not support them; tested with fixtures only, real players not verified |
| 4 | Control Deck | `media-queue` | Spotify queue | done (basic): current track, up next (20) with covers fetched by the agent (the original loads them on the phone), play/pause/prev/next, tap a track to play it (restarts the queue from that track, like the Web API allows); fake API only, not verified live |
| 4 | Control Deck | `media-remote` | Media remote | done: prev/play-pause/next on the selected or pinned player, optional source chips; live SMTC session list verified on Windows (control commands not verified against real players) |
| 4 | Control Deck | `media-seek` | Playback position | done: position bar (tap to seek), +-10/30 s buttons, time labels; needs a player that allows seeking; seek not verified against a real player |
| 4 | Control Deck | `media-sleep` | Music sleep timer | done: 1-360 min timer, -/+ buttons, last 30 s fade of the player's own application volume (Windows audio session found by executable name), then pause and volume restore, cancel; the timer lives in the agent (lost on agent restart); fade not verified against a real player |
| 4 | Control Deck | `media-sources` | Media sources | done: lists every Windows media session, tap selects the player the other media widgets operate (selection kept in agent memory, reset on restart); the live session list was read from a real Windows PC |
| 4 | Control Deck | `meeting-controls` | Meeting controls | done (basic): Mic / Camera / Share / Hand / Leave press the shortcut of Zoom, Teams or Meet presets or your own (ctrl/alt/shift + key, system combos refused) after bringing the call app forward by process name; Leave needs a second tap; Mic/Camera light up from the `onair` feed; no real mute state (the shortcuts toggle); Windows only; not verified against real call apps |
| 4 | Control Deck | `meeting-profile` | Meeting profiles | done (basic): same routines engine as `focus-profile` (see there), seeded for calls; not verified live |
| 4 | Control Deck | `meeting-status` | Meeting status | done: microphone, camera and OBS recording / streaming tiles from the `onair` and `obs` feeds (Windows consent store; microphone also on Linux); no meeting-app detection beyond the using app names |
| 4 | Control Deck | `meeting-timer` | Meeting timer | done: elapsed timer kept by the agent (`meeting-timers.json`, survives restarts and a sleeping phone), shared by timer id, Start/Pause/Reset, red with overtime after the set minutes |
| 4 | Control Deck | `microphone` | Microphone | done: gain fader, mute, live level, `classic` / `big` / `mute only` layouts; not verified on a phone |
| 4 | Control Deck | `mics-camera-off` | Mics off, camera off | basic: mutes every microphone with one tap (state shown); the OBS virtual camera is not stopped (the OBS client lives in another widget group and is not shared) |
| 4 | Control Deck | `midi-pad` | MIDI pad | done (basic): note/cc/pc to ONE named MIDI output device via winmm (e.g. loopMIDI); no virtual device of its own, no MIDI input |
| 4 | Control Deck | `obs-camera` | OBS virtual camera | done: start / stop the OBS virtual camera (shows unavailable when OBS has none); against an obs-websocket stub only |
| 4 | Control Deck | `obs-mixer` | OBS mixer | done (basic): audio inputs with a -60..0 dB fader (tap to set, no drag) and mute, horizontal or vertical layout, up to 16 inputs; no meters; stub only |
| 4 | Control Deck | `obs-recording` | OBS recording and stream | done: REC / LIVE timers, record, pause/resume and stream; going live needs a second tap on the phone and `confirm` at the agent; stub only |
| 4 | Control Deck | `obs-replay` | OBS replay buffer | done: replay buffer start / stop / save, shows when the buffer is not enabled in OBS; stub only |
| 4 | Control Deck | `obs-scenes` | OBS scenes | done: scene buttons (current highlighted), scene names checked against OBS's live list; stub only |
| 4 | Control Deck | `obs-sources` | OBS sources | done (basic): show / hide the sources of the current scene (top layer first, up to 40, no groups or nested scenes); item id checked against the live list; stub only |
| 4 | Control Deck | `obs-transition` | OBS transition | done: transition buttons and duration -/+ (50 ms steps, clamped 50..20000); stub only |
| 4 | Control Deck | `osc-pad` | OSC pad | done: OSC 1.0 over UDP to the one configured host and port (int/float/string/bool args) |
| 4 | Control Deck | `panic-mute` | Emergency mute | done: mutes every output and microphone remembering what was muted before; second tap restores that (after an agent restart it unmutes everything); not verified on a phone |
| 4 | Control Deck | `pc-listen` | Listen to PC audio | done: the PC's sound is streamed to the phone (PROTOCOL, "Phone audio") and keeps playing on other pages, so there is no `keepPlaying` option |
| 4 | Control Deck | `phone-queue` | Phone queue | placeholder, not offered in the editor: needs an Android media-session bridge (the phone app would have to read the music app's queue and send it to the agent) |
| 4 | Control Deck | `playlists` | Playlists | done (basic): one-tap start of configured Spotify playlists/albums (`Name|link` lines, links, uris or ids), highlights the one playing; fake API only, not verified live |
| 4 | Control Deck | `plex-playlists` | Plex playlists | done (basic): audio playlists of the Plex server (filter by id/title), starts one on a named or the first Plex player through the server's remote-control proxy; fake server only, real Plex/Plexamp not verified |
| 4 | Control Deck | `plex-queue` | Plex queue | done (basic): now playing, progress and the play queue (needs the player to answer the timeline poll), tap a track to skip to it; no covers; fake server only, real Plexamp not verified |
| 4 | Control Deck | `power-controls` | Power controls | done (basic): sleep/hibernate/restart/shutdown behind an `enabled` option, each needs a second tap (also confirmed by the agent) with 15 s spacing; cancel via `shutdown /a`; the original uses hold-to-confirm |
| 4 | Control Deck | `power-plans` | Power plans | done: plans listed by `powercfg /list`, switch with `/setactive`; optional name filter |
| 4 | Control Deck | `presentation` | Presentation remote | done (basic): Prev / Next / Start (F5) / Blank (B) / End (Esc) for PowerPoint (POWERPNT), LibreOffice (soffice) or the window in front, window brought forward first; Windows only; not verified against a real slide show |
| 4 | Control Deck | `project-launcher` | Project launcher | done (basic): folders/files from the options, opened in the explorer or with an `opener` program; no git/IDE detection |
| 4 | Control Deck | `push-to-talk` | Push to talk | done: hold the button to open the chosen microphone, release restores the previous mute; the phone refreshes every second and the agent drops the press after 3 s without a refresh (phone gone); not verified on a phone |
| 4 | Control Deck | `radio` | Internet radio | done (basic): grid or sliding-card (arrows) view of configured stations, plays http(s) streams (mp3, aac/adts, ogg vorbis, flac via symphonia) through WASAPI on a chosen output device, volume option, status/error line; no ICY titles; the stream path was tested with local files and a refused connection only, no real station, no HLS |
| 4 | Control Deck | `script-pad` | Script pad | done: `ps:` / `run:` lines with timeout, 4 KB output cap, ok/failed state; original scripts live on the computer, ours in the options |
| 4 | Control Deck | `services` | Computer services | done (basic): start (always), stop/restart (option `allowStop`, second tap) through sc.exe; needs an administrator agent for most services |
| 4 | Control Deck | `snippets` | Text snippets | done (basic): text typed with SendInput (max 500 chars); the text is part of the widget options so the phone config contains it (the original keeps it computer-side) |
| 4 | Control Deck | `soundboard` | Soundboard | done (basic): buttons for the audio files of one folder (mp3, wav, ogg, flac, m4a/aac), plays through WASAPI on a chosen output device, tap the lit key to stop, one sound at a time; a real tone was played through the default device (verified), mp3/m4a decoding only unit-tested with generated WAV |
| 4 | Control Deck | `spotify-library` | Spotify library | done (basic): playlists (30) with covers and liked songs, open one to see up to 50 tracks, tap a track to play it inside its playlist (liked songs play as a list from the track); no search, no paging past 50; fake API only, not verified live |
| 4 | Control Deck | `system-keys` | Lock and displays | done: lock and displays-off |
| 4 | Control Deck | `task-runner` | Build and test | done: commands with a working folder, running/passed/failed with last output line; no history or log view |
| 4 | Control Deck | `window-layouts` | Window layouts | basic: per-program rectangle/max/min rules applied through a generated PowerShell (MoveWindow); matches the first window of each process only |
| 4 | Control Deck | `workflow-runner` | GitHub workflows | basic: GitHub workflow_dispatch with a token secret (second tap); shows only "started"/failure, no run status or logs |

Note: our MVP also has `net` and `ping` widget types that the original covers through `stat`/`chart` options; they stay.

## Non-widget features (all `todo` unless noted)
- Agent: GPU sensors (NVIDIA/AMD/Intel, Afterburner/LHM), process list/kill, media sessions, per-app audio, brightness, power plans, WoL, clipboard bridge, calendar, battery monitors (Logitech/Razer/Corsair). Wave 5 platform session: WoL (`power-controls` option `wol`), listening ports (`ports`), WSL homes (`wsl-homes`), session lock + privacy (`session-state`) are `done` in the agent (feeds without a phone widget yet).
- Hooks and prompts: Claude Code, Codex, OpenCode, Cursor, Copilot CLI, Pi, Vibe, WorkBuddy, Hermes: state + Allow/Deny from the phone.
- Platform (wave 5 platform session: Windows tray, autostart, setup scripts, update check and the Linux/macOS back ends are done, see `docs/PLATFORM.md`; still todo: macOS app bundle, tray on Linux/macOS, winget/scoop): QNAP container, plugin system (manifest, approval), browser panel, appearance engine, locales sync, SignPath-style signing (n/a), iOS app (experimental in original).
- Agent: GPU sensors (NVIDIA/AMD/Intel, Afterburner/LHM), process list/kill, media sessions, per-app audio, brightness, power plans, WoL, clipboard bridge, calendar, battery monitors (Logitech/Razer/Corsair), listening ports, WSL homes, privacy/session lock monitors.
- Hooks and prompts: Claude Code, Codex, OpenCode, Cursor, Copilot CLI, Pi, Vibe, WorkBuddy, Hermes: state + Allow/Deny from the phone. **done (agent + phone, see "Hooks, notifications, plugins" below and docs/HOOKS.md); only Claude Code's formats are the documented ones, the other tools are best effort and untested.**
- Platform: tray icon, macOS app bundle, installers, auto-update, Linux/macOS builds, QNAP container, plugin system (manifest, approval), browser panel, appearance engine, locales sync, SignPath-style signing (n/a), iOS app (experimental in original).
- Settings page: **mostly done** (wave 5 UX, see "Wave 5 UX" below): catalogue UI, per-widget options incl. `includesAny` rules, page management + per-page look, templates dialog with search, secrets page, appearance (language, colours, card style, font, wallpaper), phones, Wi-Fi pairing, import/export. Not done: icon upload, sound pickers (sounds belong to hooks/notifications).

## Wave 5 UX: locales, appearance, phones, settings

Rows: *locales sync*, *appearance engine*, multi-phone, editor settings parity of the table above.

- **Locales** (`crates/protocol/locales/<code>.json`, flat `key -> text`, `{name}` placeholders, `_name`/`_dir` metadata; keys `p.*` phone, `e.*` editor): en, ru, de, fr, es, it, pt, tr, pl, uk, nl, ja, ko, zh, ar (15; `cargo test -p rustbox-protocol` checks that every table has exactly the English keys and the same placeholders). Language is `theme.lang` (`auto` = the browser's language in the editor, the device's on the phone). The editor loads `/editor/locales/<code>.json` (`i18n.js`, `data-i18n` attributes); the phone reads the same tables through `rustbox_protocol::locale` (`core/i18n.rs`). Translated on the phone: pairing screen, connection labels, overview, "no pages", paired banner. **Stays English**: widget names/descriptions/option labels of the catalogue, widget-internal texts (weekday and month names, widget hints), connection error details and the page titles of templates. Arabic: the editor is mirrored (RTL); the phone draws it **without shaping** (fontdue has no Arabic joining), so the panel shows disconnected letters in left-to-right order, so do not use `ar` on the panel yet.
- **Fonts**: `system` (Roboto/Segoe/DejaVu lookup as before), `jetbrains`, `sharetech`, `vt323` (bundled in `crates/phone/assets/fonts`, SIL OFL texts next to them; ~380 KB). They cover Latin, Cyrillic and Greek; a text containing anything else falls back to the system font per string. **CJK/Hangul**: not bundled (a usable subset is several MB); `ja`/`ko`/`zh` use a system font looked up at run time (Android `NotoSansCJK` family, Windows Yu Gothic / Meiryo / Malgun Gothic / Microsoft YaHei). On a phone without one of those files CJK text renders blank. Not verified on the real phone (adb was off limits for this session).
- **Appearance**: `theme.card_style` (`glass`/`flat`/`outline`, empty = the old `glass` switch), `theme.font`, `theme.wallpaper` (revision of the stored image) + `wallpaper_dim`, per-page `accent` / `tint` overrides. Defaults reproduce the old look exactly (old configs load unchanged). The agent stores `wallpaper.jpg` in its data dir (PNG/JPEG upload through `PUT /api/wallpaper`, local only, shrunk to 1280 px, JPEG q82), the phone downloads it when the revision changes and draws it cover-fitted behind the cards (cards get 82% opacity, a dark layer by `wallpaper_dim`). The per-page tint also tints the page background while that page is shown.
- **Phones** (`agent.json` keys now carry `via`, `last_seen`, `renamed`): editor tab *Phones* lists name, link (USB/Wi-Fi), online dot (an open event stream), current page and last seen; rename (sticks against the phone's own name) and revoke (the key stops working at once). New routes: `GET /api/phones`, `PUT|DELETE /api/phones/{id}` (local only; the id is the first 12 hex characters of the key hash, the key itself never leaves the agent), `POST /api/phone/report` (phone: device name + current page). The phone sends one report after every (re)connect and whenever its page changes. **Differs from the original / not done**: no per-phone layout or start page override (the phone would need to ask for it; the Phones list is read-only about layout), USB phones mint a new key per handshake so a USB phone can appear more than once until old entries are revoked (the oldest 8 are dropped).
- **Editor**: settings dialog (tabs Appearance, Phones, Wi-Fi, Secrets, Import/export, General), page look panel, template search, `includesAny` option rule (`OptionWhen.includes_any`, alias `includesAny`, JS mirror in `model.js`; test `includes_any_rule`). Import validates the file like Save would and only loads it into the draft.
- **Verified**: unit tests (locale tables, `OptionWhen`, appearance validation, store: rename/revoke/report, wallpaper downscale), agent integration tests (`tests/phones.rs`: list, report, local-only routes, revoke, wallpaper), editor in a browser against the mock agent (English, Russian, German, Arabic/RTL; settings tabs, language switch, wallpaper upload, card style/font preview, secrets, `includesAny` toggling a chart option; no console errors); `phone_desktop` landscape + portrait screenshots against the real agent (adb hidden) with ru/JetBrains Mono/outline/wallpaper, ja/system/flat, de/Share Tech Mono/glass, zh/VT323/wallpaper, per-page accent + tint, and `--demo`/pairing/offline screens with `--lang` in ru, ja, de, zh, ko (new dev flags `--lang`, `--font`, `--card-style`). The pairing screen is English until a config with `theme.lang` has been received (the phone has no stored language of its own yet). **Not verified**: the real phone (fonts on Android, wallpaper memory use, report calls over USB/Wi-Fi), the file chooser dialog of the wallpaper upload (driven through script), sound pickers/icon upload (not implemented).

## System group notes

Verified on this PC (Windows 11, AMD Ryzen 5 5500U, AMD Radeon iGPU, no NVIDIA, no Docker, laptop battery): GPU load and memory against `Get-Counter` (VRAM identical to the byte, load within sampling noise), process list, process kill (unit/integration tests with a real child process), installed-apps scan (162 Start-menu entries), laptop battery, computer-time foreground detection. Not verified live: NVIDIA (`nvidia-smi` parsing is tested with sample output only), Docker against a real engine (fake-server tests), Linux/macOS code paths (apps, sysfs batteries, Unix socket).

Known gaps (honest list):
- No GPU/CPU temperature, power, fan or clock for AMD/Intel (needs LibreHardwareMonitor/ADL/vendor APIs; the metrics show "needs LibreHardwareMonitor" like the original). NVIDIA gets all of them through `nvidia-smi`.
- `batteries`: only the computer's own battery (Windows) and Linux `power_supply` devices. Logitech/Razer/Corsair/Sonix HID protocols and Bluetooth GATT levels are not implemented; "include the panel phone" has no effect (the Rust panel cannot read the phone battery yet).
- `chargecare`: needs the phone battery (no Android bridge in the Rust panel); draws an empty ring with an explanation.
- `apps`: no search box (no on-screen keyboard), no app icons (letter tiles), paged instead of scrolled.
- `topprocs`: tapping a row shows its instances but ending processes is only offered by `processes` (the original lets any process widget end them when one allows it).
- Option labels: the editor shows option *values* (`gputemp`), not the original's human labels (`OptionWhen` now has `includesAny`; `details` and the chart's `netMinKBps` use it).
- Charts use the last 60 samples (1 Hz), the original keeps 90 s.

### Status log: wave 1 (partial)
- Merged into main: w1-time (16), w1-weather-personal (17), w1-system (12). Full check on main: fmt, clippy -D warnings, test, `cargo ndk` check all pass.
- Verified live on Flip 3 (USB): clock, weather (Open-Meteo, Seoul), gauge, gpu, calendar, moon, processes, analog, pomodoro, note, docker (engine down message), topprocs. forecast/air show the "set a location" hint until `location` is set.
- Remaining in wave 1: media-input group (media, volume, spectrum, lyrics, shortcuts, button, trackpad, clipboard, command, app-console), then layout (stack, pagebuttons) + templates.

### Status log: layout + templates
- Templates are catalogue data: `crates/protocol/templates/*.json` (auto-collected), `Template.pending_types` is computed from the catalogue; applying a template skips pending widgets (phone config stays valid). All 36 original templates exist (ids `home` and `system` became `home-media` / `system-charts` because the core templates keep those ids; 40 listed in total). `cargo test -p rustbox-protocol pending_templates_are_listed -- --nocapture` lists which still wait for widgets (AI quotas/sessions/github, push/inbox/rules, markets, decks, media/spectrum/lyrics/shortcuts/volume, mail, ...).
- Verified: unit tests, landscape + portrait screenshots on desktop, editor in a browser (template dialog with pending badges, stack and pagebuttons options, no console errors). Not verified: on the real phone, swipe feel and auto-rotate over time, note/checklist saving inside a stack (the save is routed into the stack's document but only unit-checked).
- Group `media-input` implemented (see rows; needs a live check on a phone); remaining in wave 1: layout (stack, pagebuttons) + templates.

## Computer-apps group notes (wave 2)

Agent code: `crates/agent/src/providers/computer_apps.rs` (+ `computer_apps/`), catalogue `catalogue/computer-apps.json`. Secrets (names are options, values only in the secret store): `discord_client_id`, `discord_client_secret` (Discord tokens are stored as `discord.tokens.<client id>`), `obs_password`, `steam_api_key`. Verified: all parsing, protocol, validation and safety logic with fake servers (obs-websocket stub with the real SHA-256 challenge, Discord IPC stub over TCP incl. AUTHORIZE/token exchange, Steam Web API stub, Steam folder fixtures), plus an end-to-end run of the real agent with those stubs and `phone_desktop` screenshots in landscape and portrait. Not verified live: real OBS, a real Discord client (AUTHORIZE needs an approved application), a real Steam account and API key, Windows consent-store output on other Windows builds, `SendInput` typing, Linux/macOS paths.
Development hooks (env vars read at agent start): `RUSTBOX_DISCORD_IPC=host:port`, `RUSTBOX_DISCORD_TOKEN_URL`, `RUSTBOX_STEAM_API_BASE`, `RUSTBOX_STEAM_ROOT`.
Shared edits outside the group: `HttpClient::post_form` in `crates/agent/src/platform/http.rs` (OAuth token calls).
### Status log: wave 3 group `ai-code`
- Feeds `quotas`, `ai-sessions`, `github`, `gitea`, `stars`, `llama-swap`, `hermes-office` (agent `providers/ai_code.rs`); all read only; tokens come from the secret store (GitHub, Gitea) or the CLI's own sign-in file (Claude) and are only sent to the provider's API / the Gitea host the user named. Verified: unit tests with fake servers and fixture files, landscape and portrait `phone_desktop` screenshots against the real agent with fixture data. **Not verified live**: any real provider account (Claude, Codex logs of a real install, Ollama, Z.ai, GitHub, Gitea), a real llama-swap or Hermes.
- Shared edits outside the group: feed templates fill missing options from the catalogue default and join list options with commas (`protocol/src/feed.rs`); `clock` got the feed `quotas:{providers}|{status}` (`protocol/src/template.rs`) and its status line shows it (`phone/.../time/clocks.rs`); `HttpClient::without_redirects` (`agent/src/platform/http.rs`); the platform integration test ignores the clock's quota feed.
- Development overrides (agent env): `RUSTBOX_AI_HOME` (fake home with `.claude`, `.codex`, `.hermes`), `RUSTBOX_GITHUB_API`, `RUSTBOX_CLAUDE_USAGE_URL`, `RUSTBOX_OLLAMA_URL`, `RUSTBOX_ZAI_URL`.
- Missing: hooks and permission prompts (Allow/Deny), CodexBar cost overview, the remaining quota providers, Hermes tasks/tokens (SQLite), llama-swap in-flight list.

### Status log: waves 1-3 merged
- Wave 1 complete (time, weather-personal, system, media-input, layout+templates), wave 2 (web-public, web-accounts, computer-apps) and wave 3 (ai-code) merged on main. Post-merge fix: feed name clash `push` (web-public vs onair rules) -> onair now uses `rulepush`.
- Everything beyond the earlier live checks is verified only against fixtures/stub servers; real accounts/devices (IMAP, Slack, OBS, Discord, Steam, printers, Home Assistant, GitHub, quotas) are not verified live.
- Remaining: wave 4 (Control Deck, 65 widgets), wave 5 (platform), pending templates (see `pending_templates_are_listed` test).

### Status log: wave 4 group `deck-control`
- Agent `providers/deck_control.rs` (+ `deck_control/`), catalogue `deck-control.json`, phone `widgets/deck_control.rs` (+ `deck_control/`), editor `widgets/deck_control.js`. Feeds `deck-jobs`, `deck-services:{items}`, `deck-plans`, `deck-desktops`; actions `deck.run|stop|service|plan|desktop|system|power`. Windows only, other systems answer `supported: false` / an error.
- Safety model: the phone sends an index into the widget's own option list, never text; the agent re-reads the widget from the current config; destructive actions (power, service stop/restart, dev-server stop, workflow dispatch) need two calls (first arms for 8 s, second carries `confirm`); 10 actions per 5 s, key presses via the shared limiter, power actions 15 s apart; timeouts and 4 KB output caps; MIDI only to the configured device, OSC only to the configured host:port, GitHub token only to api.github.com without redirects.
- Shared edits outside the group: `providers/media_input.rs` makes `exec` and `keys` `pub(crate)` (command runner, key parser and rate limiter are reused, not copied).
- Verified: unit tests with a fake system (nothing touches the PC), real loopback UDP for OSC, landscape and portrait `phone_desktop` screenshots against the real agent (read-only feeds: sc query, powercfg /list, reg query). **Not verified live**: any actual action on a PC (shutdown, restart, sleep, service stop, key/typing injection into real windows, window moving, display switching, virtual desktop switching), real MIDI devices (winmm), a real OSC receiver app, a real GitHub dispatch, the editor previews in a browser.
### Status log: wave 4 group `deck-streaming`
- Agent `providers/deck_streaming.rs` (+ `deck_streaming/`: `obsdeck`, `keys`, `meeting`, `profiles`), catalogue `deck-streaming.json`, phone `widgets/deck_streaming.rs` (+ `deck_streaming/`), editor `widgets/deck_streaming.js`. Feeds `obsdeck:<url>|<password secret>|<section>` (one short obs-websocket 5 connection per sample, reusing `computer_apps::obs`) and `meetingtimer:<id>`; actions `obsdeck.control`, `meeting.key`, `presentation.control`, `profile.run`, `meetingtimer.toggle/reset`; Discord and `meeting-status` reuse the `discord` / `onair` / `obs` feeds.
- Safety: every action needs the widget's own `control` option (default off, read from the current config at the moment of the tap), the operation must belong to the widget type, OBS scene / input / transition names and scene-item ids are checked against OBS's live lists, shortcuts are parsed from options (ctrl/alt/shift only, no Windows key, no system combos), routines are validated completely before the first step and can never start a stream, passwords only come from the secret store.
- Shared edits outside the group: `computer_apps::obs`, `computer_apps::ws` (agent) and `computer_apps::common` (phone) are now `pub(crate)` so the group reuses them.
- Verified: unit tests (obs-websocket stub with live-name checks, shortcut parsing, routines, timer persistence, tap pad), end-to-end agent + Python obs-websocket stub + `phone_desktop` screenshots in landscape and portrait (OBS widgets, mixer horizontal/vertical, meeting widgets, presentation, profiles, timer, camera); actions run against the real agent. **Not verified live**: a real OBS, real Zoom/Teams/Meet/PowerPoint/LibreOffice (`SendInput`, window focus), a real Discord client for `discord-controls` (connected state not screenshotted), microphone/camera consent-store output.
## Deck-media group notes (wave 4)

Agent code: `crates/agent/src/providers/deck_media.rs` (+ `deck_media/`), catalogue `catalogue/deck-media.json`, setup guide `docs/DECK_MEDIA.md`. Feeds `dmedia`, `dmedia-sleep`, `spotify-queue|lib|now`, `plex-queue|playlists`, `soundboard`, `radio`; actions `dmedia.*`, `spotify.*`, `plex.*`, `sound.*`, `radio.*` (every handler re-checks the widget type and its current options: soundboard files must be plain names inside the configured folder, radio stations and Spotify playlists must be in the widget's lines, Spotify/Plex ids must come from the last feed, writes are throttled).
- New dependency: `symphonia` 0.5 (pure Rust decoding; mp3, aac, isomp4, flac, vorbis, ogg, wav, pcm; no output stack). Audio output is WASAPI through the `windows` crate that was already used, no `cpal`.
- Shared edits outside the group: `media_input::smtc` and `media_input::com` are `pub(crate)` and `smtc::describe(&Session)` was split out of `query()` (the deck reuses the SMTC reading); `web_accounts::net` and `testutil` are `pub(crate)` (address guard, base64, test servers); extra `windows` features in `crates/agent/Cargo.toml` (`Media`, `Foundation_Collections`, `Win32_UI_Shell_PropertiesSystem`, `Win32_Devices_FunctionDiscovery`).
- Development hooks (agent env): `RUSTBOX_SPOTIFY_API`, `RUSTBOX_SPOTIFY_TOKEN_URL`, `RUSTBOX_DECK_SESSIONS=<json file>` (fake media sessions).
- Verified: unit tests with fake Spotify/Plex servers (queue, covers, token refresh and rotation, validation of every action argument, throttling, error texts without tokens), generated WAV decoding, resampler, sleep-timer state machine with a fake backend, soundboard path safety; landscape and portrait `phone_desktop` screenshots against the real agent with stub servers; on this Windows PC: the real SMTC session list (a Telegram session was found), a 3 s tone through the default audio device (no error, finished), a refused radio connection, rejected escape/foreign-url actions.
- **Not verified live**: real Spotify (refresh flow, queue/library/play on a device), real Plex or Plexamp (timeline poll, skipTo, playMedia parameters follow the public remote-control API from memory), real radio streams (redirects, AAC/ICY), per-app volume fade, seek/shuffle/repeat on real players, Linux/macOS (SMTC/audio report unsupported).
- Missing: `phone-queue` (needs an Android bridge), Spotify OAuth sign-in (the token comes from a secret), ICY track titles, HLS radio, several simultaneous sounds.

## Platform group notes (wave 5, `docs/PLATFORM.md`)
- Done: Linux/macOS back ends (`crates/agent/src/hostos/`: media via playerctl/osascript, volume via wpctl/pactl/osascript, brightness via sysfs/brightnessctl, power via systemctl/pmset, battery via sysfs/pmset), Windows tray icon (status, open editor, show pairing code, autostart toggle, quit; `--no-tray`), autostart on all three systems (only on request), `tools/setup.ps1` / `tools/setup.sh` (dry-run verified), release-feed update check in `/api/info` + editor (default off), Wake-on-LAN (`power-controls` option `wol`, action `deck.wol`), feeds `ports`, `wsl-homes`, `session-state`.
- Not done: macOS app bundle / signing, QNAP container, winget/scoop manifests, tray on Linux/macOS, cover art and capability flags for Linux/macOS media, spectrum/per-app audio/keys/clipboard outside Windows, a phone widget that draws `ports` / `wsl-homes` / `session-state`.
- Not verified: anything on real Linux or macOS (only parsers with fixtures, and an Android `cargo ndk check` of the non-Windows paths); CI workflow `.github/workflows/agent-platforms.yml` has not run.
### Hooks, notifications, plugins, browser panel (wave 5)

Rows that were `todo` and are now implemented (the Platform line above still lists "plugin system" and "browser panel" as todo; they are done):
| Feature | State | Where |
|---|---|---|
| Hook receiver (localhost, per-install token, 64 KiB limit) | done | `providers/hooks.rs`, `POST /api/hook/<tool>`, docs/HOOKS.md |
| Session state from hooks into `sessions` | done | merged into feed `ai-sessions` (hook data wins), pending prompts shown as a ring + "N ask you" |
| Permission prompts: Allow / Deny / Always this session, default deny on timeout | done | `POST /api/prompt/<id>`, phone card `ui/attention.rs`; tap `sessions` to bring the card back |
| `rustbox-hook` helper + snippets per tool | done | `src/bin/rustbox-hook.rs`, `rustbox-hook snippet <tool>`; installing into real tool configs is manual (never done by RustBox) |
| Toasts + notification sources with per-source mute | done | always-on feed `attention`, `POST /api/notify` `source`, editor `/plugins`; the `inbox` widget is the notification centre |
| Plugin system (manifest, folder-hash approval, whitelisted commands/HTTP feeds, actions) | done | `providers/plugins.rs`, docs/PLUGINS.md, editor `/plugins`, widget `plugin` |
| Browser panel (full-page text view of `html` widget / plugin html, scripts dropped) | done, text only | tap on `html`; no web view on the phone (no JS, CSS, images, forms, links) |
Verified: unit tests (adapters, replies, prompt logic with threads, plugin approval/whitelist/timeout/output cap with real child processes), an in-process agent integration test (`crates/agent/tests/hooks.rs`, includes the helper binary), desktop screenshots of the prompt card (landscape, portrait) and the text panel. **Not verified:** any real coding-agent tool except through synthetic payloads (Codex/Cursor/Copilot/OpenCode/Pi/Vibe/WorkBuddy/Hermes formats are guesses from their docs), a real phone, plugin approval in a real browser session.
Shared edits outside the group: `protocol::GLOBAL_FEEDS` (feed `attention` is always active), `TapCtx::open_panel/show_prompts`, `Handle::post` in the phone manager, `ai_code/local.rs` (hook sessions merged), `web_public/sites.rs` (`html` tap opens the panel, long press reloads).

## Audit 2026-12-22 (against the original's `widgets.json`)

- All 165 widget types exist. Of the original's 455 widget options 39 are missing (for example `media`: source, listen, keepPlaying, lyrics; `games`: covers, totals, period, picker; `trackpad`: inertia and haptics; `sessions`: WorkBuddy and Vibe approvals). Six of them are the deck widgets' `ids`, replaced here by item lines.
- Options shown in the editor that do nothing: `codexbar.showOverview`, `hermes-office.tasks`, `dictate.language`, `media.skipButtons`, `lyrics.autoHide`, `apps.search`, `slack.toast`, `hadash.kiosk/transparent`, `inbox.autoHide`, every `giveTo`, every `sound` / `soundVolume`, `pet` sprites and AI/CI/quota/music reactions.
- Fixed: the phone screen timed out (no `FLAG_KEEP_SCREEN_ON`), 20-sided circles, seams in rings, dark corners of translucent boxes, vanishing thin glyphs, empty boxes for emoji, "Loading..." forever in `agenda` / `nextup` without a source, ignored `dev-servers` colours, duplicated CPU name in `chart`. App icon added (`android/res`, `assets/icon.svg`, tray, editor).
- Open: no Android bridge at all (battery, vibration, sound, app list and launch, speech, phone media, notifications); no CJK glyphs unless the language is ja/ko/zh; portrait layout is not reachable on Android (`sensorLandscape`, as in the original's manifest).

## Audit 2026-12-25 (every widget at its usual and its smallest size, on pictures of the desktop preview)

- Every option the editor shows does something now: `autoHide` and `giveTo` hand the cells to a neighbour (`core/layout.rs`, `give_away`), `sound`/`soundVolume` ring through the phone's speaker (`core/chime.rs`), `media.skipButtons`, `apps.search`, `slack.toast` and the pet's reactions work. What cannot work here was removed from the catalogue.
- `alarm`, `timer`, `pomodoro`, `water-intake` and `prayer-times` call from any page (`WidgetImpl::bell`); checked on a Redmi Note 9S with a timer: its page came to the front, with sound and vibration.
- Three placeholders (`pcswitch`, `phone-queue`, `chargecare`) stay for existing configs and are no longer offered.
- Texts of the widgets in Russian (`crates/phone/phrases_ru.json`), dates and the time in words included.
- Fixed: texts and buttons on top of each other in small tiles, see-through PNG logos shown as noise, players of a browser profile called "Profile2", red for rising stocks although green was set, no water reminder before the first glass of a day.

## The panel in a browser, and what a tap opens (2026-12-25)

- **Exact preview**: `crates/phone` also compiles to WebAssembly (`bin/panel_web.rs`, `tools/build-panel`). The editor shows it in an iframe (`assets/live.js`, `assets/panel/`) and lays its handles over the grid the panel reports. Compared with a screenshot of the Redmi Note 9S at the same minute: only live numbers, graphs and the edges of shapes differ. Without WebGL, or in an agent built without `panel.wasm.gz`, the old drawn preview is used. Commands of the preview are not sent to the PC. Widgets show real data before they are saved (`GET /api/draft-feed/<id>`).
- **Live demo** (`demo/`, `tools/build-demo.sh`, workflow `demo`): the same panel with an invented computer. Arabic is left out, its letters are not joined on the panel.
- **Processor and memory page**: a tap on `stat`, `gauge`, `chart` or `meters`. The list of processes comes from one system call on Windows (`winprocs.rs`), so services and other users' programs are counted. Checked against `Win32_PerfFormattedData_PerfProc_Process`: the same megabytes; the loads add up to the total.
- **Claude limits**: read from the file the Claude desktop app keeps (`claude_app.rs`), no request and no limit spent. The end of the 5-hour window is an estimate (`~`) until the server has told it once. Without the app the usage endpoint is asked, as before.
- **Websites have no access** to the local listener any more (`PROTOCOL.md`, section 4).
