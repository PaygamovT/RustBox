# Parity with PhoneBox

Source of truth for "everything in the original". Status values: `todo`, `wip`, `done`, `done (basic)` (exists but options/behaviour are a subset).
Update this file in the same commit that changes a status. Original: 165 widgets, 34 templates, ~290 agent modules, 24 README translations.

## Status log

- Wave 0 (platform) **done and verified**: protocol v2, agent platform (providers/feeds/actions/widget-data/secrets), phone widget registry + drawing toolkit, editor schema-driven options + secrets. Verified end to end on a real phone (Flip 3): tap on `demo-counter` -> `demo.bump` action -> agent feed -> SSE -> counter shows 3. 271 tests green.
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
| 1 | Computer | `app-console` | App console | todo |
| 1 | Computer | `apps` | All apps | todo |
| 1 | Computer | `batteries` | Device batteries | todo |
| 1 | Computer | `button` | Big button | todo |
| 1 | Computer | `chargecare` | Battery care | todo |
| 1 | Computer | `clipboard` | Clipboard history | todo |
| 1 | Computer | `command` | Command | todo |
| 1 | Computer | `computer-time` | Computer time | todo |
| 1 | Computer | `docker` | Docker | todo |
| 1 | Computer | `gpu` | GPU details | todo |
| 1 | Computer | `lyrics` | Synced lyrics | todo |
| 1 | Computer | `media` | Now playing | todo |
| 1 | Computer | `processes` | Processes | todo |
| 1 | Computer | `shortcuts` | Shortcut grid | todo |
| 1 | Computer | `spectrum` | Spectrum bars | todo |
| 1 | Computer | `topprocs` | Top processes | todo |
| 1 | Computer | `trackpad` | Trackpad | todo |
| 1 | Computer | `volume` | Volume | todo |
| 1 | Layout | `pagebuttons` | Page buttons | todo |
| 1 | Layout | `stack` | Smart Stack | todo |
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
| 1 | Time | `alarm` | Next alarm | todo |
| 1 | Time | `analog` | Analog clock | todo |
| 1 | Time | `calendar` | Calendar | todo |
| 1 | Time | `clock` | Clock | done (basic) |
| 1 | Time | `countdown` | Countdown | todo |
| 1 | Time | `focushistory` | Focus history | todo |
| 1 | Time | `nextup` | Next up | todo |
| 1 | Time | `pomodoro` | Pomodoro | todo |
| 1 | Time | `prayer-times` | Prayer times | todo |
| 1 | Time | `progress` | Time progress | todo |
| 1 | Time | `stopwatch` | Stopwatch | todo |
| 1 | Time | `timer` | Quick timer | todo |
| 1 | Time | `water-intake` | Water intake | todo |
| 1 | Time | `wordclock` | Word clock | todo |
| 1 | Time | `worldclock` | World clocks | todo |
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
| 2 | Computer | `gauge` | Gauge | done (basic) |
| 2 | Computer | `meters` | Memory & disks | done (basic) |
| 2 | Computer | `obs` | OBS Studio | todo |
| 2 | Computer | `onair` | On air | todo |
| 2 | Computer | `rules` | Rules | todo |
| 2 | Computer | `stat` | Metric tile | done (basic) |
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
| 3 | AI & code | `codexbar` | CodexBar | todo |
| 3 | AI & code | `gitea` | Gitea | todo |
| 3 | AI & code | `github` | GitHub | todo |
| 3 | AI & code | `github-stars` | GitHub stars | todo |
| 3 | AI & code | `hermes-office` | Hermes office | todo |
| 3 | AI & code | `llama-swap` | llama-swap | todo |
| 3 | AI & code | `quotaring` | Quota ring | todo |
| 3 | AI & code | `quotas` | AI quotas | todo |
| 3 | AI & code | `sessions` | AI sessions | todo |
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
