#!/usr/bin/env bash
# Runs the APK on the connected emulator against tests/site, and saves what it looks like.
#   tests/android.sh <apk> <data folder the end-to-end test left> <folder for the pictures>
set -euo pipefail
apk=$1
data=$2
out=$3
app=io.github.spreadsheets600.komado
files=/data/user/0/$app/files
mkdir -p "$out"

adb root
adb wait-for-device
adb shell setenforce 0
adb shell settings put secure immersive_mode_confirmations confirmed
# The emulator's own launcher is slow enough to be reported.
adb shell settings put global hide_error_dialogs 1
echo "127.0.0.1 localhost fixture.test" >hosts
adb push hosts /data/local/tmp/hosts
adb shell mount -o bind /data/local/tmp/hosts /system/etc/hosts
# The extensions ask for port 80 here, and saved covers for the desktop test's port.
adb reverse tcp:80 tcp:8799
adb reverse tcp:8799 tcp:8799

adb install "$apk"
python3 - "$data/komado.db" "$files" <<'PY'
import json
import sqlite3
import sys
from pathlib import Path

db = sqlite3.connect(sys.argv[1])
for pkg, body in db.execute("SELECT pkg, body FROM extensions").fetchall():
    extension = json.loads(body)
    extension["path"] = f"{sys.argv[2]}/extensions/{Path(extension['path']).name}"
    db.execute("UPDATE extensions SET body = ? WHERE pkg = ?", (json.dumps(extension), pkg))
db.commit()
db.execute("PRAGMA journal_mode = DELETE")
PY
owner=$(adb shell stat -c %U "/data/user/0/$app" | tr -d '\r')
adb shell mkdir -p "$files"
adb push "$data/komado.db" "$data/extensions" "$files/"
adb shell chown -R "$owner:$owner" "$files"

density=$(adb shell wm density | grep -oE '[0-9]+' | tail -1)
px() { echo $(($1 * density / 160)); }
tap() { adb shell input tap "$(px "$1")" "$(px "$2")"; }
failed=0
shoot() { # name seconds [activity]
    sleep "$2"
    adb exec-out screencap -p >"$out/$1.png"
    if ! adb shell dumpsys activity activities | grep -E "[rR]esumedActivity" | grep -q "$app.*${3:-GpuiActivity}"; then
        echo "::error::Komado is not on the screen for $1"
        failed=1
    fi
}
launch() {
    adb shell am force-stop "$app"
    adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
    sleep 20
}

# A fresh system sets up its input devices again and again for a while, which cancels gestures.
settle() {
    for _ in $(seq 30); do
        since=$(adb shell "date -d @\$((\$(date +%s) - 12)) '+%m-%d %H:%M:%S.000'" | tr -d '\r')
        adb logcat -d -T "$since" | grep "Reconfiguring input devices" >/dev/null || return 0
        sleep 5
    done
}
down() {
    settle
    adb shell input swipe "$(px 200)" "$(px 600)" "$(px 200)" "$(px 300)" 600
}

sleep 45
adb logcat -c
launch
shoot home 5
down
shoot continue 4
tap 100 510
shoot player 20 PlayerActivity
tap 450 200
shoot player-controls 1 PlayerActivity
launch
down
sleep 3
tap 360 510
shoot reader 15
tap 206 450
shoot reader-controls 1
launch
tap 286 850
shoot library 5
tap 80 380
shoot entries 8
# Its second source, a Mangayomi script.
tap 275 671
shoot script 8

# Left with Back and opened again, then a setting changes under it.
launch
adb shell input keyevent BACK
sleep 5
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
shoot reopened 20
adb shell settings put system font_scale 1.15
shoot changed 5
adb logcat -d >"$out/logcat.txt"
grep -E " (komado|AndroidRuntime|DEBUG|RustStdoutStderr) *:| [EF] " "$out/logcat.txt" | grep -iE "komado|FATAL|panic|scancore" | tail -60 || true
exit $failed
