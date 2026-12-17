#!/usr/bin/env bash
# Helper for checking the RustBox phone app on the connected (rooted Galaxy Z Flip3) test phone.
# Usage: tools/phone.sh wake | shot OUT.png | tap X Y | install APK | launch | clear | key KEYCODE
# - wake  : wakes the screen and dismisses the keyguard through root (only that; it changes no settings).
# - shot  : screenshot of the MAIN (inner) display, wakes the screen first.
# - tap   : input tap in main-display pixels (the screenshot's pixel coordinates).
# - clear : `pm clear` the app (forget pairing) - use before testing the pairing flow.
set -e
ADB="${ADB:-/c/Users/guest/AppData/Local/Android/Sdk/platform-tools/adb.exe}"
MAIN_DISPLAY="${MAIN_DISPLAY:-4630947232161729154}"
PKG=com.rustbox.phone
case "$1" in
  wake)    "$ADB" shell "su -c 'input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard'" >/dev/null ;;
  shot)    "$0" wake; sleep 0.5; "$ADB" exec-out screencap -p -d "$MAIN_DISPLAY" > "$2" ;;
  tap)     "$0" wake; "$ADB" shell input tap "$2" "$3" ;;
  key)     "$0" wake; "$ADB" shell input keyevent "$2" ;;
  install) "$ADB" install -r "$2" ;;
  launch)  "$0" wake; "$ADB" shell am start -n $PKG/$PKG.MainActivity >/dev/null ;;
  clear)   "$ADB" shell pm clear $PKG ;;
  *) echo "usage: $0 wake|shot OUT.png|tap X Y|key KEYCODE|install APK|launch|clear" >&2; exit 2 ;;
esac
