#!/usr/bin/env bash
set -uo pipefail
app=$1
out=$2
mkdir -p "$out"
here=$(mktemp -d)
mkdir -p "$here/covers"
cp -r "$XDG_DATA_HOME" "$here/data"
export XDG_DATA_HOME=$here/data XDG_CACHE_HOME=$here/cache DISPLAY=:78 WAYLAND_DISPLAY= KOMADO_MEASURE=1 KOMADO_SIZE=1440x900
ffmpeg -v error -f lavfi -i testsrc2=size=600x900:rate=50:duration=40 -q:v 4 "$here/covers/%d.jpg"

python3 - "$XDG_DATA_HOME/komado/komado.db" "$here/covers" <<'PY'
import json
import sqlite3
import sys

db = sqlite3.connect(sys.argv[1])
for title in range(1, 2001):
    key = f"many:{title}"
    work = {"key": key, "kind": "MANGA", "title": f"Title {title}", "cover": f"file://{sys.argv[2]}/{title}.jpg"}
    db.execute("INSERT INTO works (key, kind, body, saved_at) VALUES (?, 'manga', ?, ?)", (key, json.dumps(work), title))
    chapters = [(key, f"n{number}", "{}", number) for number in range(12 + title * 7 % 230)]
    db.executemany("INSERT INTO entries (work, key, body, found_at) VALUES (?, ?, ?, ?)", chapters)
    done = [(key, f"n{number}", str(number), title) for number in range(title % 40)]
    db.executemany("INSERT INTO progress (work, entry, label, position, total, done, updated_at) VALUES (?, ?, ?, 1, 1, 1, ?)", done)
db.commit()
PY

Xvfb :78 -screen 0 1440x900x24 -nolisten tcp >/dev/null 2>&1 &
display=$!
sleep 1
failed=0

measure() {
    local name=$1 screen=$2
    shift 2
    KOMADO_OPEN=$screen "$app" >"$out/measure-$name.log" 2>&1 &
    local komado=$!
    sleep 12
    xdotool mousemove 720 600
    "$@"
    import -window root "$out/measure-$name.png"
    if ! kill -0 "$komado" 2>/dev/null; then
        echo "::error::Komado closed on its own while $name was measured"
        failed=1
    fi
    kill "$komado" 2>/dev/null
    wait "$komado" 2>/dev/null
    echo "== $name"
    grep -E "frames|WARN|ERROR" "$out/measure-$name.log" | tail -8
}

scroll() {
    for _ in $(seq 6); do
        xdotool click --repeat 60 --delay 25 5
        xdotool click --repeat 60 --delay 25 4
    done
}

measure library library scroll
measure home home scroll
measure video "resume:$(cat "$KOMADO_TEST_EXTENSIONS/Anime.key")" sleep 25
measure novel "resume:$(cat "$KOMADO_TEST_EXTENSIONS/Novels.key")" sh -c "xdotool key a; sleep 20"

kill "$display"
rm -rf "$here"
exit $failed
