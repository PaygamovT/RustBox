# Platform: Linux, macOS, tray, autostart, installers, update check

Wave 5 (platform part). Everything here is in the agent (`crates/agent`); the phone only got one
widget change (Wake-on-LAN buttons) and the editor one header chip (update available).

## Support matrix

| Feature | Windows | Linux | macOS |
|---|---|---|---|
| Agent core, editor, pairing, USB/LAN, secrets, web/AI/home feeds | yes | compiles (see below), core is portable Rust | same |
| Media session (`media`, `media-art` metadata, transport buttons) | SMTC | `playerctl` (MPRIS), no cover art | AppleScript: Spotify, Music; no cover art |
| Master volume / mute (`volume`, `volume.*`) | Core Audio | `wpctl` (PipeWire), else `pactl` | `osascript` |
| Panel brightness (`audio-brightness`, `brightness.set`) | DDC/CI + panel | `/sys/class/backlight` read, `brightnessctl` or sysfs write | not supported (no stock CLI) |
| Power buttons (`deck.power`) | `shutdown.exe`, rundll32 | `systemctl suspend/hibernate/reboot/poweroff` (no "cancel": acts at once, still needs the 2-tap confirm) | `pmset sleepnow`, `osascript` restart/shut down (no hibernate, no cancel) |
| Battery | `GetSystemPowerStatus` | `/sys/class/power_supply` (laptop + peripherals) | `pmset -g batt` (laptop) |
| Listening ports feed | `netstat -ano` + process names | `ss -H -tlnp` | `lsof -nP -iTCP -sTCP:LISTEN` |
| Session lock feed | `LogonUI.exe` is running | `loginctl LockedHint` | unknown (`locked: null`) |
| Mic / camera privacy | consent store | ALSA capture state (mic only) | not supported |
| WSL homes feed | yes | n/a | n/a |
| Wake-on-LAN | yes | yes | yes |
| Tray icon | yes | no (console / autostart `.desktop`) | no (console / LaunchAgent) |
| Autostart | HKCU `Run` | `~/.config/autostart/*.desktop` | `~/Library/LaunchAgents/*.plist` |
| Not available outside Windows (answer `supported:false` or an error) | spectrum, per-app audio, Equalizer APO, SendInput keys/typing/mouse, clipboard history, foreground app, GPU sensors via Windows counters, services/plans/desktops of the Control Deck | | |

How: `crates/agent/src/hostos/` holds the Linux/macOS code. Command lines are *built* and command
output *parsed* by pure functions that take the OS as an argument, so their unit tests run on every
host (the Windows development PC included). `hostos::run` is the only place that starts a program (with
a timeout, output cap, no console window). A missing helper (`playerctl`, `wpctl`, ...) gives a readable
error ("install playerctl for media info"), never a panic. The Windows providers kept their `cfg(windows)`
code; their `cfg(not(windows))` stubs now call `hostos` instead of bailing.

## What was verified, and what was not

* **Windows** (this PC): `cargo fmt`, `clippy --workspace --all-targets -D warnings`, `cargo test --workspace`,
  `cargo ndk -t arm64-v8a --platform 26 check -p rustbox-phone`. All parsers/builders (playerctl, wpctl,
  pactl, osascript answers, pmset, ss, lsof, netstat, wsl, loginctl, systemd/pmset power commands, desktop
  entry / plist / registry command lines) are unit-tested with fixture text. Wake-on-LAN is tested over loopback UDP.
  The update check is tested against a local HTTP server.
* **Non-Windows code compiled**: `cargo ndk -t arm64-v8a --platform 26 check -p rustbox-agent` compiles every
  `cfg(not(windows))`/`cfg(unix)` path (Android is `unix`, not `target_os = "linux"`, so the
  `target_os = "linux"` / `"macos"` blocks are not covered by it; the new code uses runtime `cfg!()` checks
  instead of `#[cfg]` so it *is* compiled everywhere).
* **Not possible here**: `cargo check --target x86_64-unknown-linux-gnu` / `aarch64-apple-darwin` need the
  target's standard library (`rustup target add`, installs outside the project) and a C cross toolchain for
  `ring`; the task rules forbid installing, so it was not done. `.github/workflows/agent-platforms.yml` runs
  clippy + tests on ubuntu, macOS and Windows runners: that is the real Linux/macOS check.
* **Never run live**: playerctl/wpctl/pactl/brightnessctl/systemctl/osascript/pmset/loginctl/ss/lsof against
  real systems, the tray menu clicks on a real desktop session beyond start-up (the agent ran for real on this PC with the tray on: `Shell_NotifyIconW` accepted the icon, `/api/info` and `/api/pair/start` answered, the process was stopped by PID; the menu was not clicked), autostart registration
  (only its plan and `--dry-run`; nothing was written to the registry, startup folders or LaunchAgents).

## Tray icon (Windows)

`rustbox-agent` shows a tray icon (`--no-tray` turns it off). Menu: status line ("N phones connected"),
**Open editor**, **Show pairing code** (asks the local agent for a code like the editor does and shows it in a
message box; it tells you to turn Wi-Fi on when it is off), **Start with Windows** (checkbox), **Quit**.
Double click opens the editor. Pure Win32 through the `windows` crate that was already a dependency
(features `Win32_UI_Shell`, `Win32_System_LibraryLoader`, `Win32_System_Console` added; no new crates).
The icon is drawn in memory. If Explorer restarts the icon is re-added.

## Autostart

Nothing is registered unless you ask: tray menu, or the CLI

```powershell
rustbox-agent --autostart on --dry-run   # shows the registry value / file that would be written
rustbox-agent --autostart on
rustbox-agent --autostart status
rustbox-agent --autostart off
```

The autostarted command is `rustbox-agent --background [--data-dir DIR]`; `--background` hides the console window
(the tray is the interface). Windows: value `RustBox` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
(no admin rights). Linux: `~/.config/autostart/rustbox-agent.desktop`. macOS: `~/Library/LaunchAgents/io.rustbox.agent.plist`
(`RunAtLoad`; takes effect at the next login, no `launchctl` call).

## Installers

`tools/setup.ps1` (Windows) and `tools/setup.sh` (Linux, macOS): build with cargo (`-FromSource` / `--from-source`,
default) or copy a binary (`-Binary` / `--binary`), install to a per-user prefix (no admin / root), create the data
folder, optionally register autostart through the agent (`-Autostart` / `--autostart`), `-Uninstall`/`--uninstall`
(data kept unless `-Purge`/`--purge`). `-DryRun` / `--dry-run` prints every step and changes nothing; only
dry runs were executed.

## Update check (never installs)

`GET /api/info` has an optional `update` object: `{available, latest, url, notes, checked_at, error}`. It is
present only when a feed is configured, and the editor header shows "Update X available" with a link.
The feed URL is `RUSTBOX_UPDATE_FEED` or `update.json` in the data folder (`{"feed_url": "https://..."}`),
**default none = no network traffic**. `https://` only (plain `http://` only to loopback for tests). The answer
is `{ "version": "0.2.0", "url": "https://...", "notes": "..." }` or a GitHub release object
(`tag_name`, `html_url`, `body`). Checked 30 s after start and every 24 h; `rustbox-agent --check-update` checks
once and prints. Only `https` links are passed on. Nothing is downloaded or executed.

## Wave 5 agent extras

* **Wake-on-LAN**: widget `power-controls` option `wol` (lines `label | MAC | optional broadcast`). The phone shows a
  "Wake <label>" button per line; action `deck.wol` carries only the line index, the agent reads MAC and address from the
  widget's saved options. The broadcast address must be IPv4 and local (private, link-local, loopback or
  255.255.255.255); UDP port 9; one packet every 2 s at most.
* **Feeds** (agent `providers/host_feeds.rs`; no phone widget draws them yet, they are available to widgets, the
  command/rules engine and the editor feed viewer): `ports`, `wsl-homes`, `session-state` (see the file header for the JSON).
  `wsl-homes` lists home folders only for distros that already run (opening the share of a stopped distro would start it).
