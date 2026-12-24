#!/usr/bin/env bash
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
adb shell settings put global hide_error_dialogs 1
echo "127.0.0.1 localhost fixture.test" >hosts
adb push hosts /data/local/tmp/hosts
adb shell mount -o bind /data/local/tmp/hosts /system/etc/hosts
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
adb push "$data/komado.db" "$data/extensions" "$data/voice" "$files/"
adb shell chown -R "$owner:$owner" "$files"

density=$(adb shell wm density | grep -oE '[0-9]+' | tail -1)
px() { echo $(($1 * density / 160)); }
tap() { adb shell input tap "$(px "$1")" "$(px "$2")"; }
failed=0
shoot() {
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

sleep 45
adb logcat -c
launch
shoot home 5
tap 100 775
shoot player 20 PlayerActivity
tap 450 200
shoot player-controls 1 PlayerActivity
launch
tap 360 775
shoot reader 15
tap 206 450
shoot reader-controls 1
tap 284 853
shoot listening 25
adb shell input keyevent HOME
sleep 8
adb shell cmd statusbar expand-notifications
sleep 2
adb exec-out screencap -p >"$out/listening-outside.png"
if ! adb shell dumpsys activity services "$app/.ReadingService" | grep -q "isForeground=true"; then
    echo "::error::Reading aloud does not go on outside the app"
    failed=1
fi
adb shell cmd statusbar collapse
launch
tap 286 850
shoot library 5
tap 80 380
shoot entries 8
tap 275 671
shoot script 8
launch
tap 382 84
shoot settings 4
tap 157 288
shoot sync 3
tap 120 713
shoot sign-in 15 CheckActivity
back=http://127.0.0.1:52817/
adb shell "am start -n $app/.CheckActivity --es url '$back#access_token=nobody&expires_in=60' --es until '$back'"
sleep 3
adb shell am start -n "$app/dev.gpui.mobile.GpuiActivity"
shoot signed-in 2

launch
adb shell input keyevent BACK
sleep 5
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
shoot reopened 20
adb shell settings put system font_scale 1.15
shoot changed 5
adb shell input swipe "$(px 200)" "$(px 600)" "$(px 200)" "$(px 300)" 600
shoot scrolled 4
adb logcat -d >"$out/logcat.txt"
grep -E " (komado|AndroidRuntime|DEBUG|RustStdoutStderr) *:| [EF] " "$out/logcat.txt" | grep -iE "komado|FATAL|panic|scancore" | tail -60 || true
if grep -q "System.err.*at com.mediumdev.scancore" "$out/logcat.txt"; then
    echo "::error::An extension failed inside the host"
    failed=1
fi
exit $failed
