#!/usr/bin/env bash
set -euo pipefail
apk=$1
data=$2
out=$3
desktop=$4
app=io.github.spreadsheets600.komado
files=/data/user/0/$app/files
friend=$(mktemp -d)
mkdir -p "$out" "$friend/data"
cp -r "$data" "$friend/data/komado"
anime=$(cat "$KOMADO_TEST_EXTENSIONS/Anime.key")
novel=$(cat "$KOMADO_TEST_EXTENSIONS/Novels.key")

adb root
adb wait-for-device
adb shell setenforce 0
adb shell settings put secure immersive_mode_confirmations confirmed
adb shell settings put global hide_error_dialogs 1
adb shell settings put secure show_ime_with_hard_keyboard 1
echo "127.0.0.1 localhost fixture.test" >hosts
adb push hosts /data/local/tmp/hosts
adb shell mount -o bind /data/local/tmp/hosts /system/etc/hosts
adb reverse tcp:80 tcp:8799
adb reverse tcp:8799 tcp:8799

adb install "$apk"
python3 - "$data/komado.db" "$files" "$novel" "$anime" <<'PY'
import json
import sqlite3
import sys
from pathlib import Path

db = sqlite3.connect(sys.argv[1])
for pkg, body in db.execute("SELECT pkg, body FROM extensions").fetchall():
    extension = json.loads(body)
    extension["path"] = f"{sys.argv[2]}/extensions/{Path(extension['path']).name}"
    db.execute("UPDATE extensions SET body = ? WHERE pkg = ?", (json.dumps(extension), pkg))
for work in sys.argv[3:]:
    newest = "(SELECT MAX(updated_at) + 1 FROM progress)"
    assert db.execute(f"UPDATE progress SET updated_at = {newest} WHERE work = ?", (work,)).rowcount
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

find_on() {
    python3 - "$@" <<'PY'
import re
import sys
import xml.etree.ElementTree as tree

page, wanted, top, bottom = sys.argv[1:]
found = []
for node in tree.parse(page).iter("node"):
    left, above, right, below = map(int, re.findall(r"-?\d+", node.get("bounds")))
    known = (node.get("class").rsplit(".")[-1], node.get("text"), node.get("content-desc"))
    if wanted in known and right - left > 10 and int(top) < (above + below) // 2 < int(bottom):
        found.append((above, (left + right) // 2, (above + below) // 2))
if found:
    print(*max(found)[1:])
PY
}
press() {
    local place try
    for try in 1 2 3 4 5 6; do
        adb shell uiautomator dump /sdcard/page.xml >/dev/null
        adb pull /sdcard/page.xml "$friend/page.xml" >/dev/null
        place=$(find_on "$friend/page.xml" "$1" "$(px 120)" "$(px 800)")
        [ -n "$place" ] && break
        sleep 1
    done
    if [ -z "$place" ]; then
        echo "::error::There is no $1 to press"
        failed=1
    else
        adb shell input tap $place
    fi
}
keyboard() {
    sleep 3
    if [[ $(adb shell dumpsys input_method) != *"mInputShown=$1"* ]]; then
        echo "::error::The keyboard is not as it should be for $2"
        failed=1
    fi
    shoot "$2" 1
}

beside() {
    KOMADO_PARTY=$1 KOMADO_OPEN=$2 KOMADO_SIZE=900x600 WAYLAND_DISPLAY='' RUST_LOG=warn,komado=debug \
        XDG_DATA_HOME=$friend/data XDG_CACHE_HOME=$friend/cache "$desktop" >>"$out/party-desktop.log" 2>&1 &
    komado=$!
}
alone() {
    kill $komado || { echo "::error::Komado closed on its own on the desktop"; failed=1; }
}
both() {
    import -window root "$out/$1-desktop.png"
    shoot "$1" 0 PlayerActivity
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
tap 312 732
shoot script 8
tap 347 529
sleep 3
tap 190 736
keyboard true keyboard-dialog
adb shell input keyevent BACK
keyboard false keyboard-dialog-closed
launch
tap 382 84
shoot settings 4
tap 200 142
keyboard true keyboard
adb shell input keyevent BACK
keyboard false keyboard-closed
tap 200 142
keyboard true keyboard-again
tap 379 831
keyboard false keyboard-done
tap 200 142
sleep 3
adb shell input keyevent ENTER
keyboard false keyboard-entered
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
link=$(python3 tests/site/setup.py "$KOMADO_TEST_REPO" mangayomi.7.en)
adb shell am start -W -a android.intent.action.VIEW -d "$link"
shoot setup-asked 10
tap 280 843
shoot setup-added 15
launch
tap 341 84
shoot extensions 5
for _ in 1 2; do
    adb shell input swipe "$(px 200)" "$(px 700)" "$(px 200)" "$(px 300)" 1500
done
shoot extensions-scrolled 3
press "Install Fixture Videos"
shoot extensions-installed 15

adb shell pm grant "$app" android.permission.RECORD_AUDIO
adb shell pm grant "$app" android.permission.POST_NOTIFICATIONS
export DISPLAY=:83
Xvfb :83 -screen 0 900x600x24 -nolisten tcp >/dev/null 2>&1 &
screen=$!
sleep 2
code=$(python3 -c 'import secrets; print("".join(secrets.choice("0123456789ABCDEFGHJKMNPQRSTVWXYZ") for _ in range(8)))')
beside "start:$code" "resume:$anime"
sleep 30
xdotool mousemove 400 250 key space
launch
adb shell am start -W -a android.intent.action.VIEW -d "komado://party/$code"
shoot party-asked 8
tap 350 843
sleep 30
both party-joined
xdotool key space
sleep 12
both party-plays
tap 200 200
sleep 1
adb shell input keyevent MEDIA_PAUSE
sleep 4
both party-stopped
alone
shoot party-lost 6 PlayerActivity

launch
tap 214 84
shoot together 5
tap 100 729
shoot party-started 12
tap 325 607
sleep 6
adb exec-out screencap -p >"$out/party-given.png"
adb shell uiautomator dump /sdcard/given.xml
code=$(adb shell cat /sdcard/given.xml | grep -oE 'party/[0-9A-Z-]+' | head -1 | cut -d/ -f2 || true)
if [ -z "$code" ]; then
    echo "::error::The phone gives no code to its friends"
    failed=1
else
    adb shell input keyevent BACK
    sleep 2
    adb shell input keyevent BACK
    beside "join:$code" anime
    shoot party-hosted 25
    adb shell input swipe "$(px 200)" "$(px 600)" "$(px 200)" "$(px 400)" 1500
    sleep 2
    tap 343 575
    sleep 40
    both party-hosts
    xdotool mousemove 400 250 key space
    sleep 4
    both party-hosts-stopped
    alone
fi
kill $screen

launch
adb shell input keyevent BACK
sleep 5
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
shoot reopened 20
adb shell settings put system font_scale 1.15
shoot changed 5
adb shell input swipe "$(px 200)" "$(px 600)" "$(px 200)" "$(px 300)" 600
shoot scrolled 4

python3 tests/renew.py serve 8798 "$apk" &
serves=$!
adb reverse tcp:8798 tcp:8798
adb shell setprop debug.komado.releases http://127.0.0.1:8798/latest
adb shell settings put global package_verifier_enable 0
adb shell appops set "$app" REQUEST_INSTALL_PACKAGES allow
installed() { adb shell dumpsys package "$app" | grep -m1 lastUpdateTime; }
before=$(installed)
adb shell am force-stop "$app"
adb shell am start -W -n "$app/dev.gpui.mobile.GpuiActivity"
shoot renew-offered 10
tap 288 702
sleep 40
adb exec-out screencap -p >"$out/renew-asked.png"
press Update
sleep 30
if [ "$(installed)" = "$before" ]; then
    echo "::error::The new version was not installed"
    failed=1
fi
kill $serves
launch
shoot renewed 1
adb logcat -d >"$out/logcat.txt"
grep -E " (komado|AndroidRuntime|DEBUG|RustStdoutStderr) *:| [EF] " "$out/logcat.txt" | grep -iE "komado|FATAL|panic|scancore" | tail -60 || true
if grep -q "System.err.*at com.mediumdev.scancore" "$out/logcat.txt"; then
    echo "::error::An extension failed inside the host"
    failed=1
fi
exit $failed
