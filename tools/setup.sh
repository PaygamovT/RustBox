#!/usr/bin/env sh
# Installs the RustBox agent for the current user (Linux and macOS, no root).
#   setup.sh [--from-source | --binary FILE] [--prefix DIR] [--data-dir DIR] [--autostart]
#            [--uninstall [--purge]] [--dry-run]
# --autostart registers "start at login" through `rustbox-agent --autostart on`
# (~/.config/autostart/*.desktop or ~/Library/LaunchAgents/*.plist). --dry-run only prints the steps.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
os=$(uname -s)
prefix="${HOME}/.local/share/rustbox"
bin_link_dir="${HOME}/.local/bin"
case "$os" in
  Darwin) data_dir="${HOME}/Library/Application Support/RustBox"; default_data="$data_dir" ;;
  *) data_dir="${XDG_CONFIG_HOME:-$HOME/.config}/rustbox"; default_data="$data_dir" ;;
esac
binary=""; from_source=0; autostart=0; uninstall=0; purge=0; dry=0

while [ $# -gt 0 ]; do
  case "$1" in
    --from-source) from_source=1 ;;
    --binary) binary="$2"; shift ;;
    --prefix) prefix="$2"; shift ;;
    --data-dir) data_dir="$2"; shift ;;
    --autostart) autostart=1 ;;
    --uninstall) uninstall=1 ;;
    --purge) purge=1 ;;
    --dry-run) dry=1 ;;
    -h|--help) sed -n '2,7p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

dest="$prefix/rustbox-agent"
step() { # step "text" command...
  text="$1"; shift
  if [ "$dry" = 1 ]; then echo "would: $text"; else echo "doing: $text"; "$@"; fi
}
extra=""
[ "$data_dir" != "$default_data" ] && extra="--data-dir $data_dir"

if [ "$uninstall" = 1 ]; then
  if [ -x "$dest" ]; then step "remove autostart ($dest --autostart off)" "$dest" --autostart off
  else echo "skip : $dest not found, autostart not touched"; fi
  step "remove $bin_link_dir/rustbox-agent" rm -f "$bin_link_dir/rustbox-agent"
  step "remove $prefix" rm -rf "$prefix"
  if [ "$purge" = 1 ]; then step "remove data folder $data_dir (config and phone keys)" rm -rf "$data_dir"
  else echo "kept : $data_dir (use --purge to delete it)"; fi
  exit 0
fi

if [ -z "$binary" ]; then from_source=1; fi
if [ "$from_source" = 1 ]; then
  command -v cargo >/dev/null 2>&1 || { echo "cargo was not found; install Rust (rustup) or pass --binary" >&2; [ "$dry" = 1 ] || exit 1; }
  step "build: cargo build --release -p rustbox-agent (in $repo)" sh -c "cd '$repo' && cargo build --release -p rustbox-agent"
  binary="$repo/target/release/rustbox-agent"
fi
if [ "$dry" = 0 ] && [ ! -f "$binary" ]; then echo "binary not found: $binary" >&2; exit 1; fi

step "create $prefix" mkdir -p "$prefix"
step "copy $binary -> $dest" install -m 755 "$binary" "$dest"
# the phone app the agent hands out over Wi-Fi, when it came with the program
phone="$(dirname "$binary")/phone"
if [ -f "$phone/phone.json" ]; then step "copy $phone -> $prefix/phone" sh -c "mkdir -p '$prefix/phone' && cp '$phone'/* '$prefix/phone/'"; fi
step "link $bin_link_dir/rustbox-agent -> $dest" sh -c "mkdir -p '$bin_link_dir' && ln -sf '$dest' '$bin_link_dir/rustbox-agent'"
step "create data folder $data_dir" mkdir -p "$data_dir"

if [ "$autostart" = 1 ]; then
  if [ "$dry" = 1 ]; then
    probe="$dest"; [ -x "$probe" ] || probe="$binary"
    if [ -x "$probe" ]; then "$probe" --autostart on --dry-run $extra
    else echo "would: register autostart ($dest --autostart on)"; fi
  else
    step "register autostart" "$dest" --autostart on $extra
  fi
else
  echo "note : autostart not registered (pass --autostart)"
fi
echo "start: $dest   (editor: http://127.0.0.1:8765/)"
