#!/bin/sh
# Collects the live demo page (demo/) with the panel into a folder that any web server can show:
#   sh tools/build-panel.sh && sh tools/build-demo.sh [folder, default target/demo]
set -eu
cd "$(dirname "$0")/.."
out=${1:-target/demo}
panel=crates/editor/assets/panel
rm -rf "$out"
mkdir -p "$out/panel"
cp demo/index.html demo/demo.js demo/pc.js demo/film-en.mp4 demo/film-ru.mp4 assets/icon.svg docs/images/desk.png "$out/"
cp "$panel/index.html" "$panel/gl.js" "$panel/panel.js" "$panel/LICENSE-miniquad.txt" "$out/panel/"
gzip -dc "$panel/panel.wasm.gz" > "$out/panel/panel.wasm"
echo "$out"
