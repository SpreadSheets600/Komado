#!/usr/bin/env bash
set -uo pipefail
app=$1
out=$2
mkdir -p "$out"

shoot() {
    local name=$1 size=$2 screen=$3 wait=$4 pointer=${5:-}
    Xvfb :77 -screen 0 "${size}x24" -nolisten tcp >/dev/null 2>&1 &
    local display=$!
    sleep 1
    DISPLAY=:77 WAYLAND_DISPLAY= KOMADO_FRAME=own KOMADO_SIZE=$size KOMADO_OPEN=$screen "$app" >"$out/$name.log" 2>&1 &
    local komado=$!
    sleep "$wait"
    if kill -0 "$komado" 2>/dev/null; then
        if [ -n "$pointer" ]; then
            DISPLAY=:77 xdotool $pointer
            sleep 1
        fi
        DISPLAY=:77 import -window root "$out/$name.png"
    else
        echo "::error::Komado closed on its own while showing $name"
        cat "$out/$name.log"
        failed=1
    fi
    kill "$komado" 2>/dev/null
    wait "$komado" 2>/dev/null
    kill "$display"
    wait "$display" 2>/dev/null
}

choose() {
    python3 - "$XDG_DATA_HOME/komado/komado.db" "$@" <<'PY'
import sqlite3
import sys

db = sqlite3.connect(sys.argv[1])
db.execute("DELETE FROM settings WHERE key = ?", sys.argv[2:3])
if len(sys.argv) > 3:
    db.execute("INSERT INTO settings VALUES (?, ?)", sys.argv[2:4])
db.commit()
PY
}

failed=0
choose own.removed 1
manga=$(cat "$KOMADO_TEST_EXTENSIONS/Manga.key")
novel=$(cat "$KOMADO_TEST_EXTENSIONS/Novels.key")
anime=$(cat "$KOMADO_TEST_EXTENSIONS/Anime.key")
for view in "desktop 1440x900 340 300 420 140 700 402 1332 90 823 321 520 324" \
    "phone 390x844 80 340 200 119 200 505 302 73 242 585 190 263"; do
    read -r kind size card_x card_y field_x field_y test_x test_y many_x many_y edit_x edit_y looks_x looks_y <<<"$view"
    shoot "$kind-home" "$size" home 14
    shoot "$kind-manga" "$size" manga 12
    shoot "$kind-novels" "$size" novels 12
    shoot "$kind-surprise" "$size" surprise 12
    shoot "$kind-anime" "$size" anime 12 "mousemove 380 500 click --repeat 5 --delay 60 5 sleep 3"
    shoot "$kind-browse" "$size" browse 9
    shoot "$kind-shelves" "$size" home 12 "mousemove 380 500 click --repeat 12 --delay 60 5 sleep 4"
    shoot "$kind-search" "$size" browse 8 "mousemove $field_x $field_y click 1 type --args 1 frieren sleep 5"
    shoot "$kind-entries" "$size" library 6 "mousemove $card_x $card_y click 1 sleep 5"
    shoot "$kind-title" "$size" title:154587 12
    shoot "$kind-library" "$size" library 8
    shoot "$kind-menu" "$size" library 8 "mousemove $card_x $card_y click 3"
    shoot "$kind-choosing" "$size" library 8 "mousemove $many_x $many_y click 1 sleep 1 mousemove $card_x $card_y click 1"
    shoot "$kind-edit" "$size" title:154587 12 "mousemove $edit_x $edit_y click 1 sleep 3"
    shoot "$kind-looks" "$size" title:154587 12 "mousemove $edit_x $edit_y click 1 sleep 3 mousemove $looks_x $looks_y click 1 sleep 1"
    choose lock.pin 00:00
    shoot "$kind-locked" "$size" home 5
    choose lock.pin
    shoot "$kind-calendar" "$size" calendar 9
    shoot "$kind-welcome" "$size" welcome 12
    shoot "$kind-keys" "$size" home 6 "key question"
    KOMADO_PARTY=open shoot "$kind-together" "$size" home 9
    KOMADO_PARTY=start:7KQ2M9XT shoot "$kind-party" "$size" home 14
    KOMADO_PARTY=start:7KQ2M9XT shoot "$kind-party-player" "$size" "resume:$anime" 16 "mousemove_relative 20 90"
    shoot "$kind-activity" "$size" activity 6
    shoot "$kind-downloads" "$size" downloads 6
    shoot "$kind-extensions" "$size" extensions 5
    shoot "$kind-tester" "$size" extensions 5 "mousemove $test_x $test_y click 1 type --args 1 fixture key Return sleep 7"
    shoot "$kind-settings" "$size" settings 5
    for part in watching about sync subtitles connect; do
        shoot "$kind-settings-$part" "$size" "settings:$part" 5
    done
    shoot "$kind-reader" "$size" "resume:$manga" 14 "click 1"
    shoot "$kind-reader-look" "$size" "resume:$manga" 14 "click 1 sleep 1 key s"
    shoot "$kind-novel" "$size" "resume:$novel" 14 "click 1"
    shoot "$kind-novel-look" "$size" "resume:$novel" 14 "click 1 sleep 1 key s"
    shoot "$kind-novel-aloud" "$size" "resume:$novel" 12 "key l sleep 9 click 1"
    shoot "$kind-novel-mark" "$size" "resume:$novel" 12 "key m sleep 1 key Tab key Tab key Return sleep 1 key m"
    shoot "$kind-novel-find" "$size" "resume:$novel" 12 "key slash sleep 1 type --args 1 the"
    arrows="key --delay 700"
    shoot "$kind-arrows-home" "$size" home 12 "$arrows Down Down Down Right Right"
    shoot "$kind-arrows-menu" "$size" library 8 "mousemove $card_x $card_y click 3 sleep 1 $arrows Down Down"
    shoot "$kind-arrows-reader" "$size" "resume:$manga" 14 "$arrows Return Right"
    shoot "$kind-arrows-player" "$size" "resume:$anime" 16 "$arrows Tab Right"
    shoot "$kind-player" "$size" "resume:$anime" 16 "mousemove_relative 20 90"
    choose look.theme light
    shoot "$kind-light-home" "$size" home 12
    shoot "$kind-light-title" "$size" title:154587 12
    shoot "$kind-light-settings" "$size" settings 5
    shoot "$kind-light-library" "$size" library 8
    choose look.theme black
    choose look.accent jade
    shoot "$kind-black-home" "$size" home 12
    choose look.theme
    choose look.accent
done
shoot desktop-opening 1440x900 opening 1.2
shoot desktop-peek 1440x900 "resume:$anime" 16 "mousemove 900 804 sleep 2 mousemove 960 804 sleep 1"
shoot desktop-more 1440x900 title:16498 12 "mousemove 477 521 click 1 sleep 8 mousemove 900 700 click --repeat 5 --delay 60 5 sleep 2"
choose look.folded 1
shoot desktop-folded 1440x900 home 12
shoot desktop-folded-library 1440x900 library 8
choose look.folded

kept=$XDG_DATA_HOME
XDG_DATA_HOME=$(mktemp -d)
cp -r "$kept/komado" "$XDG_DATA_HOME/"
python3 - "$XDG_DATA_HOME/komado/komado.db" <<'PY'
import random
import sqlite3
import sys
import time

random.seed(7)
db = sqlite3.connect(sys.argv[1])
works = db.execute("SELECT key, kind FROM works WHERE saved_at IS NOT NULL ORDER BY key").fetchall()
for back in range(1, 350):
    for ix in range(random.choice([0, 0, 1, 1, 2, 4, 9])):
        key, kind = random.choice(works[: 1 + back % len(works)])
        long = 1440 if kind == "anime" else 20
        at = int(time.time()) - back * 86400
        row = (key, f"seeded-{back}-{ix}", "Seeded", long, long, at)
        db.execute(
            "INSERT INTO progress (work, entry, label, position, total, done, updated_at) VALUES (?, ?, ?, ?, ?, 1, ?)", row
        )
db.commit()
PY
folders=${XDG_CONFIG_HOME:-$HOME/.config}
mkdir -p "$folders" "$HOME/Pictures"
echo 'XDG_PICTURES_DIR="$HOME/Pictures"' >"$folders/user-dirs.dirs"
shoot phone-year 390x844 year 8
shoot desktop-year 1440x900 year 8 "mousemove 1270 218 click 1 sleep 5"
cp "$HOME"/Pictures/Komado/Komado*.png "$out/year-picture.png" || failed=1

link=$(python3 tests/site/setup.py "$KOMADO_TEST_REPO" mangayomi.7.en mangayomi.8.en mangayomi.9.en lnreader.gone)
for view in "desktop 1440x900" "phone 390x844"; do
    read -r kind size <<<"$view"
    XDG_DATA_HOME=$(mktemp -d)
    (sleep 7 && env -u DISPLAY "$app" "$link") &
    shoot "$kind-setup" "$size" extensions 16
done
exit $failed
