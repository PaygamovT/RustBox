# RustBox

A Rust clone of [PhoneBox](https://github.com/ersinkoc/phonebox): turn an old Android phone into a desk panel that shows
live PC statistics. Everything is Rust: the desktop agent, the web editor server and the Android app.

Scope (MVP): CPU, RAM, disks, network and ping widgets, a clock, multiple pages on a 12x6 grid, a browser layout editor,
USB (`adb reverse`) and paired Wi-Fi connections. See [docs/PROTOCOL.md](docs/PROTOCOL.md) for the wire contract.

## Layout

| Crate | What |
|---|---|
| `crates/protocol` | shared types, config validation, SSE parser |
| `crates/agent` | desktop agent: stats sampler (sysinfo), HTTP/SSE server, pairing + pinned TLS, adb tunnel |
| `crates/editor` | browser layout editor (embedded assets, mock agent for development) |
| `crates/phone` | phone app (macroquad): connection manager, layout engine, widgets; desktop preview binary |
| `crates/sim` | headless phone simulator and end-to-end tests |
| `android/` | APK packaging scripts (cargo-ndk + aapt2/apksigner, no Gradle) |

## Run the agent

```powershell
cargo run -p rustbox-agent --release -- --lan
```

Open the editor at <http://127.0.0.1:8765>. Options: `--data-dir`, `--local-port`, `--usb-port`, `--lan-port`, `--lan`.
If `adb` is found (PATH or the Android SDK) the agent keeps `adb reverse` active for every authorised USB device.

## Phone app

Preview on the desktop (no phone needed):

```powershell
cargo run -p rustbox-phone --bin phone_desktop -- --agent 127.0.0.1:8767
cargo run -p rustbox-phone --bin phone_desktop -- --demo --portrait
```

Build the APK (needs Rust + `aarch64-linux-android` target, cargo-ndk, Android SDK/NDK, JDK 17+):

```powershell
android/build.ps1            # add -Install to adb install -r
```

The APK has to be installed once. After that the phone gets every new build from the agent over Wi-Fi or USB: `build.ps1` hands it
over, the phone downloads it, checks it and restarts by itself (see "Phone app updates" in [docs/PROTOCOL.md](docs/PROTOCOL.md)).

Details and troubleshooting: [android/README.md](android/README.md).

### Connecting

- **USB:** enable USB debugging, connect, accept the prompt, start the agent, open the app. The app reaches the agent
  through `adb reverse` and gets its key from `GET /api/pair`.
- **Wi-Fi:** in the editor enable Wi-Fi, save, press "Pair a phone", then enter the code (or paste the `rustbox://pair` link)
  in the app and confirm the check string matches. The certificate is pinned by SHA-256 fingerprint.

## Develop

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p rustbox-editor --bin editor_dev      # editor against a mock agent
cargo run -p rustbox-agent --example stats_dump   # print real stats as JSON
cargo test --release -p rustbox-agent --test cost -- --ignored --nocapture   # CPU time of every feed (Windows)
```

## Status

Verified on Windows with a real phone (Samsung SM-F721N, Android 16, arm64-v8a):
- the APK builds, installs and runs; live CPU/RAM/disk/network/ping/clock over USB (`adb reverse`);
- pairing over Wi-Fi with the on-screen keypad (pinned certificate, check string shown), then live data over Wi-Fi;
- connection drop and recovery on both transports; layout/theme changes made through the editor API reach the phone live.

Not verified: Linux/macOS agents, Ctrl-C shutdown of the agent, resize/palette drag in the editor (browser), Tailscale.
Bandwidth fields (`*_bps`) are bytes per second.
