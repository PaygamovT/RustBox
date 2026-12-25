<div align="center">

<img src="assets/icon.svg" width="96" alt="RustBox icon">

# RustBox

**Give your old Android phone a second life: a live control panel for your computer.**

Do not throw it away and do not buy a desk display. The phone from your drawer shows PC stats, a volume mixer,
media controls, Claude and Codex limits, timers and 170+ other widgets. Written in Rust. No cloud, no account.

**[Try it in your browser](https://paygamovt.github.io/RustBox/)** · [Quick start](#quick-start) · [Widgets](#what-it-can-show) · [How it works](#how-it-works) · [Contribute](#contribute)

<a href="https://paygamovt.github.io/RustBox/"><img src="docs/images/film.webp" width="860" alt="An old phone wakes up beside a monitor. A finger on it changes the music, the volume and the brightness of the PC, finds the program that slows it down, and swipes through the pages"></a>

The film with sound, 40 seconds: [English](https://paygamovt.github.io/RustBox/film-en.mp4) · [Русский](https://paygamovt.github.io/RustBox/film-ru.mp4)

</div>

## Why RustBox

- **Less e-waste, more desk.** A phone too old for daily use still has a good touch screen, Wi-Fi and a speaker. That is all RustBox needs
  (64-bit ARM, Android 8 or newer).
- **Touch it, and the PC reacts.** Turn the volume, change the monitor brightness, switch the audio device, skip a track, press deck buttons.
- **Tap a number to see why.** The CPU and memory tiles open the list of programs behind the load, the weather opens the whole forecast.
- **See your AI limits before you hit them.** Claude and Codex gauges show what is left of the 5-hour and weekly windows, and when it resets.
- **What you see is what you get.** The editor in the browser previews your pages with the phone's own program, so they look on the phone exactly as there.
- **Wi-Fi or USB.** Pair once with a code. The connection is encrypted and the certificate is pinned.
- **The phone updates itself.** Install the app once. New builds arrive from your PC over Wi-Fi, and a version that does not start is rolled back.
- **Light enough to forget.** The screen is redrawn only when something changes.
- **Yours.** Everything runs between your PC and your phone. Only widgets that show online data, such as weather, go to the internet.

| Measured on | CPU | Memory |
|---|---|---|
| Phone app, Redmi Note 9S | 5 to 12 % of one core | about 140 MB |
| Windows agent, Ryzen 5 5500U | about 1.4 % of one core | about 45 MB |

## What it can show

<img src="docs/images/desk.png" width="49%" alt="Clock, Claude and Codex limits, music, weather, CPU, RAM, network, mixer, brightness"> <img src="docs/images/work.png" width="49%" alt="Tasks with subtasks, coding sessions, calendar, a note, world clock">
<img src="docs/images/system.png" width="49%" alt="CPU, RAM and temperature gauges, the busiest programs, a history chart, disks"> <img src="docs/images/home.png" width="49%" alt="Lights and locks at home, the week's weather, a small pet, sun and moon, air quality">

The computer in these pictures is invented.

| Group | Examples |
|---|---|
| **PC** | CPU, RAM, GPU, disks, network, ping, processes, batteries |
| **Sound and screen** | mixer per app, output and input devices, push to talk, brightness |
| **AI and code** | Claude and Codex limits, coding sessions, permission prompts, GitHub |
| **Decks** | buttons for apps, hotkeys and scripts, OBS, meetings, soundboard |
| **Media** | now playing with cover art, Spotify, Plex, radio, lyrics |
| **Everyday** | clocks, timers, calendar, checklist, notes, weather, a small pet |
| **Home and web** | Home Assistant, mail, feeds, prices, printers, NAS |

The phone can also be a wireless speaker and microphone for the PC. Panels speak 15 languages. You can add widgets with [plugins](docs/PLUGINS.md).

## Quick start

**1. On the computer** download the archive for your system from the [latest release](https://github.com/PaygamovT/RustBox/releases/latest),
unpack it and start the agent:

| System | File | Start |
|---|---|---|
| Windows 10, 11 | `rustbox-windows-x64.zip` | `rustbox-agent.exe --lan` |
| Linux x64, ARM | `rustbox-linux-x64.tar.gz`, `rustbox-linux-arm64.tar.gz` | `./rustbox-agent --lan` |
| macOS, Apple silicon or Intel | `rustbox-macos-arm64.tar.gz`, `rustbox-macos-x64.tar.gz` | `./rustbox-agent --lan` |

The programs are not signed. Windows SmartScreen asks once ("More info", "Run anyway"); on macOS run
`xattr -d com.apple.quarantine rustbox-agent` first. `SHA256SUMS.txt` lets you check the files.

**2. On the phone** install `rustbox-phone.apk` from the same page. Later versions reach the phone through the agent.

**3. Pair them.** Open <http://127.0.0.1:8765>, press "Pair a phone" and type the code on the phone. Both must be in the same Wi-Fi.
Then arrange your pages in the editor.

To install the agent for good and start it at login: `tools/setup.sh --binary FILE --autostart` or `tools/setup.ps1 -Binary FILE -Autostart`.

### Build it yourself

You need [Rust](https://rustup.rs) and, for the phone app, the Android SDK and NDK, `cargo-ndk`, JDK 17+ and `rustup target add aarch64-linux-android`.

**Look at it without a phone**

```powershell
git clone https://github.com/PaygamovT/RustBox
cd RustBox
cargo run --release -p rustbox-phone --bin phone_desktop -- --demo
```

**Agent**

```powershell
cargo run --release -p rustbox-agent -- --lan
```

**Phone app** (USB debugging on, only this once)

```powershell
android/build.ps1 -Install
```

Over USB the phone connects by itself, without a code.

Stuck? See [android/README.md](android/README.md).

## How it works

```mermaid
flowchart LR
    E[Browser editor] -->|pages and settings| A
    A[Agent on the PC] -->|live data over Wi-Fi or USB| P[Phone panel]
    P -->|taps and sliders| A
    A -->|new app builds| P
```

| Folder | What |
|---|---|
| `crates/agent` | collects data, runs actions, talks to phones |
| `crates/phone` | the panel, drawn with macroquad; also runs on the desktop |
| `crates/editor` | the layout editor in the browser |
| `crates/protocol` | shared types and the widget catalogue |
| `crates/sim` | a simulated phone for end-to-end tests |
| `demo/` | the [live demo](https://paygamovt.github.io/RustBox/): the panel in a browser with an invented computer |
| `android/` | builds the APK without Gradle |

More: [protocol](docs/PROTOCOL.md) · [platforms](docs/PLATFORM.md) · [hooks](docs/HOOKS.md) · [plugins](docs/PLUGINS.md)

## Status

Used daily on Windows 11 with a real phone (arm64, Android 12 and newer tested). The Linux and macOS agents
pass the automatic tests, but nobody has used them with a phone day to day yet, and some widgets are Windows only ([list](docs/PLATFORM.md)). [docs/PARITY.md](docs/PARITY.md) lists what is done and what is missing.

## Contribute

Reports from other phones, Linux and macOS help the most. So do new widgets: [start here](crates/phone/src/widgets/README.md).

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p rustbox-editor --bin editor_dev      # editor against a mock agent
cargo run -p rustbox-agent --example stats_dump   # print real stats as JSON
tools/build-panel.ps1                             # the phone's program for the browser: exact preview in the editor
sh tools/build-demo.sh                            # then: the live demo in target/demo
cargo test --release -p rustbox-agent --test cost -- --ignored --nocapture   # CPU time of every feed (Windows)
```


If RustBox gave an old phone a second life, a star helps other people find it.

## Credits

A Rust take on [PhoneBox](https://github.com/ersinkoc/phonebox) by Ersin KOÇ, whose display design RustBox adapts
(see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)). Drawing by [macroquad](https://github.com/not-fl3/macroquad).
Claude and Codex are trademarks of their owners; RustBox is not affiliated with them.

[MIT](LICENSE)
