#!/bin/sh
# Builds the panel for browsers: the editor's exact preview and the demo page. See build-panel.ps1.
# Needs once: rustup target add wasm32-unknown-unknown
set -e
cd "$(dirname "$0")/.."
cargo build --locked --profile web --target wasm32-unknown-unknown -p rustbox-phone --bin panel_web
out=crates/editor/assets/panel/panel.wasm.gz
gzip -9 -n -c target/wasm32-unknown-unknown/web/panel_web.wasm > "$out"
ls -l "$out"
