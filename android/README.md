# RustBox phone: Android packaging

The phone app is the `rustbox-phone` crate (macroquad UI + a platform-independent
`core`). On Android it is a `cdylib` (`librustbox_phone.so`) exporting
`quad_main()`; miniquad's Java `MainActivity` loads it. No Gradle, no
`cargo-quad-apk`: the APK is assembled from the Android SDK command line tools.

## Build

```powershell
powershell -ExecutionPolicy Bypass -File android\build.ps1            # arm64-v8a, release
powershell -ExecutionPolicy Bypass -File android\build.ps1 -Install   # + adb install -r
powershell -ExecutionPolicy Bypass -File android\build.ps1 -Abi x86_64 -Profile debug
```

Output: `android\build\rustbox-phone-<abi>.apk` (debug-signed). Everything generated
lives in `android\build` (gitignored).

Pipeline (see the script): `cargo ndk` -> `.so`; miniquad's `MainActivity.java` and
`QuadNative.java` (package/library names substituted) -> `javac --release 8` -> `d8` ->
`classes.dex`; `aapt2 link` (manifest only, no resources) -> add dex + `.so` ->
`zipalign -p` -> `apksigner` with `%USERPROFILE%\.android\debug.keystore`
(created inside `android\build` if missing).

### Requirements (all found automatically)

* Android SDK (`ANDROID_HOME`, default `%LOCALAPPDATA%\Android\Sdk`) with build-tools
  (aapt2, d8, zipalign, apksigner) and a platform >= 26 (`android.jar`).
* Android NDK (`ANDROID_NDK_HOME` or the newest under `<sdk>\ndk`).
* A JDK 17+ (`JAVA_HOME`, Android Studio's `jbr`, or `javac` on `PATH`).
* `cargo install cargo-ndk` and `rustup target add aarch64-linux-android`
  (`x86_64-linux-android` for `-Abi x86_64`, i.e. the emulator).

## Behaviour notes

* Package `com.rustbox.phone`; the crate name `rustbox_phone` must stay in sync with
  `LibName` in `build.ps1`; the package with `AndroidManifest.xml` and
  `ANDROID_PACKAGE` in `crates/phone/src/ui/mod.rs`.
* Orientation is `sensorLandscape` (the 12x6 grid is a landscape layout). The layout
  engine also supports portrait (grid transposed); change `screenOrientation` in the
  manifest to `fullSensor` to allow it.
* Pairing data is stored in `/data/data/com.rustbox.phone/files/pairing.json`.
* USB mode: the agent runs `adb reverse tcp:8767 tcp:<usb_port>`; the app connects to
  `127.0.0.1:8767` over plain HTTP. Wi-Fi mode: HTTPS with the certificate pinned by
  SHA-256 fingerprint (pairing code typed on the on-screen keypad).
* Not wired: volume keys for page switching (macroquad does not expose them),
  `rustbox://pair` links as Android intents, system clipboard paste.

## Desktop preview

```text
cargo run -p rustbox-phone --bin phone_desktop -- --demo
cargo run -p rustbox-phone --bin phone_desktop -- --agent 127.0.0.1:8767 --key <hex>
cargo run -p rustbox-phone --bin phone_desktop -- --demo --portrait --screenshot out.png --after-secs 3
```

On the `windows-gnu` toolchain Rust's bundled MinGW lacks `libimm32.a` (needed by
miniquad); `crates/phone/build.rs` generates it with the bundled `dlltool`.
