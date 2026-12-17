# Parity with PhoneBox

Source of truth for "everything in the original". Status values: `todo`, `wip`, `done`, `done (basic)` (exists but options/behaviour are a subset).
Update this file in the same commit that changes a status. Original: 165 widgets, 34 templates, ~290 agent modules, 24 README translations.

## Status log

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

Templates (34) are added with the widgets they need; each wave lists the templates it unlocks.

## Widgets
| Wave | Category | Type | Name | Status |
|---|---|---|---|---|
| 1 | Computer | `app-console` | App console | done (basic): keys and dial from per-app profile lines in the widget options (the original keeps them in global settings); the dial is two tap halves, not a rotary; Windows only |
| 1 | Computer | `apps` | All apps | done (basic) |
| 1 | Computer | `batteries` | Device batteries | done (basic) |
| 1 | Computer | `button` | Big button | done (basic): one `keys:`/`run:`/`ps:`/`open:` action from the options; no uploaded picture |
| 1 | Computer | `chargecare` | Battery care | done (basic) |
| 1 | Computer | `clipboard` | Clipboard history | done: opt-in recording, memory only, private copies skipped, tap copies again (+ optional paste); not verified live |
| 1 | Computer | `command` | Command | done (basic): PowerShell on Windows, `sh` elsewhere, one command field (no separate Linux/macOS command) |
| 1 | Computer | `computer-time` | Computer time | done |
| 1 | Computer | `docker` | Docker | done |
| 1 | Computer | `gpu` | GPU details | done |
| 1 | Computer | `lyrics` | Synced lyrics | done (basic): LRCLIB lookup (opt-in), synced/plain lines, offset and per-player offsets; `giveTo` not implemented, autoHide only declared; not verified live |
| 1 | Computer | `media` | Now playing | done (basic): Windows SMTC title/artist/cover/progress, play/pause/prev/next and volume row; no phone-only source, listen-to-PC-audio, per-app volume or keep-playing; not verified live |
| 1 | Computer | `processes` | Processes | done |
| 1 | Computer | `shortcuts` | Shortcut grid | done (basic): shortcuts are lines in the widget options (key combos, programs, PowerShell, open); no global shortcut store or uploaded pictures |
| 1 | Computer | `spectrum` | Spectrum bars | done (basic): WASAPI loopback FFT, frames streamed in 1 s batches (about 1 s latency); source is always everything, album style uses the accent; not verified live |
| 1 | Computer | `topprocs` | Top processes | done |
| 1 | Computer | `trackpad` | Trackpad | done (basic): move/tap/hold-drag/two-finger right-click and scroll, edge scroll bar, batched at 10/s; no inertia, haptics or double-tap drag; not verified live |
| 1 | Computer | `volume` | Volume | done: master volume slider (drag), mute; not verified live |
| 1 | Layout | `pagebuttons` | Page buttons | done (basic): `ids`, `labels`, `title`; auto grid of buttons, current page highlighted, tap opens the page; editor has a page picker |
| 1 | Layout | `stack` | Smart Stack | done (basic): vertical swipe / dots / `interval` rotation with slide animation, `showDots`; children get taps, long-press, actions (`<stack>.<n>`) and data (inside the stack's document); no nested stacks; the editor edits children as type + JSON options |
| 1 | Personal | `agenda` | Agenda | todo |
| 1 | Personal | `battery` | Phone battery | done |
| 1 | Personal | `breathe` | Breathe | done |
| 1 | Personal | `checklist` | Checklist | done |
| 1 | Personal | `counter` | Counter | done |
| 1 | Personal | `label` | Title | done |
| 1 | Personal | `note` | Note | done |
| 1 | Personal | `pcswitch` | Computers | basic (placeholder; needs multi-PC pairing in the phone manager) |
| 1 | Personal | `pet` | Pet | basic (own slime; no sprite folders, AI/CI/music reactions) |
| 1 | Personal | `phoneapps` | Apps (this device) | basic (UI + filter/search; app list and launch need Android JNI, blocked) |
| 1 | Personal | `photos` | Photo frame | done (PC folder + Immich; not verified live against Immich) |
| 1 | Personal | `quote` | Quote | done |
| 1 | Time | `alarm` | Next alarm | done (basic): own alarms stored in widget data (add/toggle/delete on the phone, daily repeat, ring = pulsing full-widget alert until tapped); the original reads Android's next-alarm - impossible without a Java change; no vibration/sound |
| 1 | Time | `analog` | Analog clock | done |
| 1 | Time | `calendar` | Calendar | done (month grid, ‹ › browse, week number, Monday-first; no locale/week-start setting) |
| 1 | Time | `clock` | Clock | done (status line = CPU/RAM/uptime plus the quota line `Claude 62% · Codex 38%` of the `providers` option from the ai-code feed `quotas:<providers>|<status>`; weather line needs a `weather:{location}` feed from the weather group, not verified live) |
| 1 | Time | `countdown` | Countdown | done |
| 1 | Time | `focushistory` | Focus history | done (basic): minutes arrive via action `focus.add` from Pomodoro taps, shown from feed `focus`; steps that end unattended are credited on the next tap of that Pomodoro |
| 1 | Time | `nextup` | Next up | done (basic): same ICS source as agenda; autoHide hides content only |
| 1 | Time | `pomodoro` | Pomodoro | done (basic): full plan/sequence/rounds/tapToStart/long-break logic, state in widget data; no vibration/sound on the phone |
| 1 | Time | `prayer-times` | Prayer times | done: offline calculation, 6 methods, Hanafi, high-latitude rule; Ramadan check for Umm al-Qura is tabular; location from lat/lon options or `location` (weather feed), not verified live |
| 1 | Time | `progress` | Time progress | done |
| 1 | Time | `stopwatch` | Stopwatch | done |
| 1 | Time | `timer` | Quick timer | done (basic): presets, run/pause/clear, full-widget alert until dismissed; no vibration/sound |
| 1 | Time | `water-intake` | Water intake | done (basic): +250/+500/undo (original has a free amount field), reminder shown in the widget (no notification/sound) |
| 1 | Time | `wordclock` | Word clock | done |
| 1 | Time | `worldclock` | World clocks | done (compiled-in tz database via chrono-tz) |
| 1 | Weather & sky | `air` | Air quality | done |
| 1 | Weather & sky | `forecast` | Forecast | done |
| 1 | Weather & sky | `moon` | Moon | done |
| 1 | Weather & sky | `sun` | Sun & moon | done |
| 1 | Weather & sky | `weather` | Weather | done |
| 2 | Computer | `chart` | Chart | done (basic) |
| 2 | Computer | `dictate` | Dictation | todo |
| 2 | Computer | `discord` | Discord | todo |
| 2 | Computer | `discord-bar` | Discord current channel | todo |
| 2 | Computer | `discord-chat` | Discord quick view | todo |
| 2 | Computer | `discord-pings` | Discord ping ticker | todo |
| 2 | Computer | `games` | Games | todo |
| 2 | Computer | `gauge` | Gauge | done |
| 2 | Computer | `meters` | Memory & disks | done |
| 2 | Computer | `obs` | OBS Studio | todo |
| 2 | Computer | `onair` | On air | todo |
| 2 | Computer | `rules` | Rules | todo |
| 2 | Computer | `stat` | Metric tile | done |
| 2 | Computer | `steam` | Steam friends | todo |
| 2 | Computer | `steam-activity` | Steam friend activity | todo |
| 2 | Computer | `steam-library` | Game library | todo |
| 2 | Web & data | `bambu` | Bambu Lab printer | todo |
| 2 | Web & data | `camera` | Camera | todo |
| 2 | Web & data | `crypto` | Crypto prices | todo |
| 2 | Web & data | `exchange` | Exchange rates | todo |
| 2 | Web & data | `feeds` | News feeds | todo |
| 2 | Web & data | `guba` | Stock forum | todo |
| 2 | Web & data | `ha` | Home Assistant | todo |
| 2 | Web & data | `ha-voice` | Home Assistant voice | todo |
| 2 | Web & data | `hackernews` | Hacker News | todo |
| 2 | Web & data | `hadash` | Home Assistant dashboard | todo |
| 2 | Web & data | `html` | Custom HTML | todo |
| 2 | Web & data | `image` | Image | todo |
| 2 | Web & data | `inbox` | Notifications | todo |
| 2 | Web & data | `jellyfin` | Jellyfin | todo |
| 2 | Web & data | `klipper` | Klipper printer | todo |
| 2 | Web & data | `mail` | Mail | todo |
| 2 | Web & data | `mqtt` | MQTT | todo |
| 2 | Web & data | `octoprint` | OctoPrint printer | todo |
| 2 | Web & data | `push` | Pushed value | todo |
| 2 | Web & data | `slack` | Slack | todo |
| 2 | Web & data | `stocks` | Stocks | todo |
| 2 | Web & data | `trello` | Task board | todo |
| 2 | Web & data | `websites` | Website status | todo |
| 3 | AI & code | `codexbar` | CodexBar | done (basic): same cards as `quotas` (rotation, page size, list layout, Codex session line); providers read: Claude (OAuth usage API), Codex (local session logs), Ollama, Z.ai; the cost overview card (`showOverview`) is not implemented; not verified live |
| 3 | AI & code | `gitea` | Gitea | done (basic): REST API with a token secret (`gitea_token`), review requests, own PRs with CI, unread count and titles; plain http only for local addresses, no redirects; tapping does nothing; verified against a fake server only |
| 3 | AI & code | `github` | GitHub | done (basic): REST/GraphQL with a token secret (`github_token`) instead of the `gh` CLI; review requests, own PRs with CI and review state, unread notifications; verified against a fake server only, not live |
| 3 | AI & code | `github-stars` | GitHub stars | done (basic): up to 8 public repos, change since the last earlier day / over the week from a local history (UTC days, `github-stars.json`); optional secret `github_token` raises the rate limit; not verified live |
| 3 | AI & code | `hermes-office` | Hermes office | basic: gateway state (pid checked), profiles as agents (busy/idle from the state.db modification time) and kanban board names; no tokens/cost/tasks (needs the SQLite stores, no SQLite dependency here); view styles list and cards only; not verified against a real Hermes |
| 3 | AI & code | `llama-swap` | llama-swap | done (basic): models, version, requests and tokens today, generation speed, last request; server address is a widget option (the original keeps it in Settings); no in-flight requests (needs the `/api/events` stream); not verified against a real llama-swap |
| 3 | AI & code | `quotaring` | Quota ring | done (basic): ring with pace marker for the first three limits of Claude/Codex/Ollama/Z.ai; the other providers of the picker show "not supported"; not verified live |
| 3 | AI & code | `quotas` | AI quotas | done (basic): cards/list, burn-rate forecast, pace marker, page size + rotation, Codex latest session line; providers: Claude (reads `~/.claude/.credentials.json`, never refreshes), Codex (local session logs, no CLI app-server), Ollama, Z.ai (secrets `ollama_api_key` / `zai_api_key` or env); Antigravity, Grok, OpenCode(+Go), MiniMax, Command Code, Cline, Mistral Vibe, Kiro, Kimi, Cursor show "not supported"; default providers are Claude + Codex; not verified live |
| 3 | AI & code | `sessions` | AI sessions | done (basic): Claude Code and Codex sessions from their local transcripts (working / waiting for a tool or approval / idle), grid or list; no hooks, so no Allow/Deny from the phone, no WorkBuddy/Vibe/Cursor/OpenCode/Grok/Antigravity sessions; `autoHide` hides the content only (`giveTo` not implemented) |
| 4 | Control Deck | `app-dock` | Application dock | todo |
| 4 | Control Deck | `app-volume` | Application volume | todo |
| 4 | Control Deck | `audio-balance` | Channel balance | todo |
| 4 | Control Deck | `audio-devices` | Audio devices | todo |
| 4 | Control Deck | `audio-ducking` | Audio ducking | todo |
| 4 | Control Deck | `audio-inputs` | Microphone selection | todo |
| 4 | Control Deck | `audio-meter` | Audio levels | todo |
| 4 | Control Deck | `audio-mixer` | Application mixer | todo |
| 4 | Control Deck | `audio-outputs` | Output selection | todo |
| 4 | Control Deck | `audio-profiles` | Audio profiles | todo |
| 4 | Control Deck | `audio-routing` | Application routing | todo |
| 4 | Control Deck | `brightness` | Display brightness | todo |
| 4 | Control Deck | `desktops` | Virtual desktops | todo |
| 4 | Control Deck | `dev-servers` | Development servers | todo |
| 4 | Control Deck | `device-volume` | Device volume | todo |
| 4 | Control Deck | `discord-controls` | Discord controls | todo |
| 4 | Control Deck | `display-profiles` | Display profiles | todo |
| 4 | Control Deck | `equalizer` | Equalizer | todo |
| 4 | Control Deck | `external-mixer` | External mixer | todo |
| 4 | Control Deck | `focus-profile` | Focus profiles | todo |
| 4 | Control Deck | `hotkeys` | Keyboard shortcuts | todo |
| 4 | Control Deck | `macro-pad` | Macro pad | todo |
| 4 | Control Deck | `media-favorites` | Spotify favorites | todo |
| 4 | Control Deck | `media-modes` | Shuffle and repeat | todo |
| 4 | Control Deck | `media-queue` | Spotify queue | todo |
| 4 | Control Deck | `media-remote` | Media remote | todo |
| 4 | Control Deck | `media-seek` | Playback position | todo |
| 4 | Control Deck | `media-sleep` | Music sleep timer | todo |
| 4 | Control Deck | `media-sources` | Media sources | todo |
| 4 | Control Deck | `meeting-controls` | Meeting controls | todo |
| 4 | Control Deck | `meeting-profile` | Meeting profiles | todo |
| 4 | Control Deck | `meeting-status` | Meeting status | todo |
| 4 | Control Deck | `meeting-timer` | Meeting timer | todo |
| 4 | Control Deck | `microphone` | Microphone | todo |
| 4 | Control Deck | `mics-camera-off` | Mics off, camera off | todo |
| 4 | Control Deck | `midi-pad` | MIDI pad | todo |
| 4 | Control Deck | `obs-camera` | OBS virtual camera | todo |
| 4 | Control Deck | `obs-mixer` | OBS mixer | todo |
| 4 | Control Deck | `obs-recording` | OBS recording and stream | todo |
| 4 | Control Deck | `obs-replay` | OBS replay buffer | todo |
| 4 | Control Deck | `obs-scenes` | OBS scenes | todo |
| 4 | Control Deck | `obs-sources` | OBS sources | todo |
| 4 | Control Deck | `obs-transition` | OBS transition | todo |
| 4 | Control Deck | `osc-pad` | OSC pad | todo |
| 4 | Control Deck | `panic-mute` | Emergency mute | todo |
| 4 | Control Deck | `pc-listen` | Listen to PC audio | todo |
| 4 | Control Deck | `phone-queue` | Phone queue | todo |
| 4 | Control Deck | `playlists` | Playlists | todo |
| 4 | Control Deck | `plex-playlists` | Plex playlists | todo |
| 4 | Control Deck | `plex-queue` | Plex queue | todo |
| 4 | Control Deck | `power-controls` | Power controls | todo |
| 4 | Control Deck | `power-plans` | Power plans | todo |
| 4 | Control Deck | `presentation` | Presentation remote | todo |
| 4 | Control Deck | `project-launcher` | Project launcher | todo |
| 4 | Control Deck | `push-to-talk` | Push to talk | todo |
| 4 | Control Deck | `radio` | Internet radio | todo |
| 4 | Control Deck | `script-pad` | Script pad | todo |
| 4 | Control Deck | `services` | Computer services | todo |
| 4 | Control Deck | `snippets` | Text snippets | todo |
| 4 | Control Deck | `soundboard` | Soundboard | todo |
| 4 | Control Deck | `spotify-library` | Spotify library | todo |
| 4 | Control Deck | `system-keys` | Lock and displays | todo |
| 4 | Control Deck | `task-runner` | Build and test | todo |
| 4 | Control Deck | `window-layouts` | Window layouts | todo |
| 4 | Control Deck | `workflow-runner` | GitHub workflows | todo |

Note: our MVP also has `net` and `ping` widget types that the original covers through `stat`/`chart` options; they stay.

## Non-widget features (all `todo` unless noted)
- Agent: GPU sensors (NVIDIA/AMD/Intel, Afterburner/LHM), process list/kill, media sessions, per-app audio, brightness, power plans, WoL, clipboard bridge, calendar, battery monitors (Logitech/Razer/Corsair), listening ports, WSL homes, privacy/session lock monitors.
- Hooks and prompts: Claude Code, Codex, OpenCode, Cursor, Copilot CLI, Pi, Vibe, WorkBuddy, Hermes: state + Allow/Deny from the phone.
- Platform: tray icon, macOS app bundle, installers, auto-update, Linux/macOS builds, QNAP container, plugin system (manifest, approval), browser panel, appearance engine, locales sync, SignPath-style signing (n/a), iOS app (experimental in original).
- Settings page: full original editor parity (widget catalogue UI, per-widget options, icons upload, sounds, fonts, wallpaper, secrets).

## System group notes

Verified on this PC (Windows 11, AMD Ryzen 5 5500U, AMD Radeon iGPU, no NVIDIA, no Docker, laptop battery): GPU load and memory against `Get-Counter` (VRAM identical to the byte, load within sampling noise), process list, process kill (unit/integration tests with a real child process), installed-apps scan (162 Start-menu entries), laptop battery, computer-time foreground detection. Not verified live: NVIDIA (`nvidia-smi` parsing is tested with sample output only), Docker against a real engine (fake-server tests), Linux/macOS code paths (apps, sysfs batteries, Unix socket).

Known gaps (honest list):
- No GPU/CPU temperature, power, fan or clock for AMD/Intel (needs LibreHardwareMonitor/ADL/vendor APIs; the metrics show "needs LibreHardwareMonitor" like the original). NVIDIA gets all of them through `nvidia-smi`.
- `batteries`: only the computer's own battery (Windows) and Linux `power_supply` devices. Logitech/Razer/Corsair/Sonix HID protocols and Bluetooth GATT levels are not implemented; "include the panel phone" has no effect (the Rust panel cannot read the phone battery yet).
- `chargecare`: needs the phone battery (no Android bridge in the Rust panel); draws an empty ring with an explanation.
- `apps`: no search box (no on-screen keyboard), no app icons (letter tiles), paged instead of scrolled.
- `topprocs`: tapping a row shows its instances but ending processes is only offered by `processes` (the original lets any process widget end them when one allows it).
- Option labels: the editor shows option *values* (`gputemp`), not the original's human labels, and `showWhen includesAny` is not expressible in `OptionWhen` yet (the `details` and `netMinKBps` options are always shown).
- Charts use the last 60 samples (1 Hz), the original keeps 90 s.

### Status log: wave 1 (partial)
- Merged into main: w1-time (16), w1-weather-personal (17), w1-system (12). Full check on main: fmt, clippy -D warnings, test, `cargo ndk` check all pass.
- Verified live on Flip 3 (USB): clock, weather (Open-Meteo, Seoul), gauge, gpu, calendar, moon, processes, analog, pomodoro, note, docker (engine down message), topprocs. forecast/air show the "set a location" hint until `location` is set.
- Remaining in wave 1: media-input group (media, volume, spectrum, lyrics, shortcuts, button, trackpad, clipboard, command, app-console), then layout (stack, pagebuttons) + templates.

### Status log: layout + templates
- Templates are catalogue data: `crates/protocol/templates/*.json` (auto-collected), `Template.pending_types` is computed from the catalogue; applying a template skips pending widgets (phone config stays valid). All 34 original templates exist (ids `home` and `system` became `home-media` / `system-charts` because the core templates keep those ids; 38 listed in total). `cargo test -p rustbox-protocol pending_templates_are_listed -- --nocapture` lists which still wait for widgets (AI quotas/sessions/github, push/inbox/rules, markets, decks, media/spectrum/lyrics/shortcuts/volume, mail, ...).
- Verified: unit tests, landscape + portrait screenshots on desktop, editor in a browser (template dialog with pending badges, stack and pagebuttons options, no console errors). Not verified: on the real phone, swipe feel and auto-rotate over time, note/checklist saving inside a stack (the save is routed into the stack's document but only unit-checked).
- Group `media-input` implemented (see rows; needs a live check on a phone); remaining in wave 1: layout (stack, pagebuttons) + templates.

### Status log: wave 3 group `ai-code`
- Feeds `quotas`, `ai-sessions`, `github`, `gitea`, `stars`, `llama-swap`, `hermes-office` (agent `providers/ai_code.rs`); all read only; tokens come from the secret store (GitHub, Gitea) or the CLI's own sign-in file (Claude) and are only sent to the provider's API / the Gitea host the user named. Verified: unit tests with fake servers and fixture files, landscape and portrait `phone_desktop` screenshots against the real agent with fixture data. **Not verified live**: any real provider account (Claude, Codex logs of a real install, Ollama, Z.ai, GitHub, Gitea), a real llama-swap or Hermes.
- Shared edits outside the group: feed templates fill missing options from the catalogue default and join list options with commas (`protocol/src/feed.rs`); `clock` got the feed `quotas:{providers}|{status}` (`protocol/src/template.rs`) and its status line shows it (`phone/.../time/clocks.rs`); `HttpClient::without_redirects` (`agent/src/platform/http.rs`); the platform integration test ignores the clock's quota feed.
- Development overrides (agent env): `RUSTBOX_AI_HOME` (fake home with `.claude`, `.codex`, `.hermes`), `RUSTBOX_GITHUB_API`, `RUSTBOX_CLAUDE_USAGE_URL`, `RUSTBOX_OLLAMA_URL`, `RUSTBOX_ZAI_URL`.
- Missing: hooks and permission prompts (Allow/Deny), CodexBar cost overview, the remaining quota providers, Hermes tasks/tokens (SQLite), llama-swap in-flight list.
