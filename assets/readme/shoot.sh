#!/usr/bin/env bash
set -uo pipefail
app=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
export XDG_DATA_HOME=$(mktemp -d) XDG_CACHE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
export GPUI_X11_SCALE_FACTOR=2 KOMADO_FRAME=own WAYLAND_DISPLAY=''
own=$(mktemp -d)
pictures=$(mktemp -d)
echo "XDG_PICTURES_DIR=\"$pictures\"" >"$XDG_CONFIG_HOME/user-dirs.dirs"

screen() {
    Xvfb ":$1" -screen 0 "$(($2 * 2))x$(($3 * 2))x24" -nolisten tcp >/dev/null 2>&1 &
    sleep 1
}

shoot() {
    local name=$1 wide=$2 high=$3 opens=$4 wait=$5 act=${6:-}
    screen 77 "$wide" "$high"
    local display=$!
    DISPLAY=:77 KOMADO_SIZE=${wide}x$high KOMADO_OPEN=$opens "$app" >"$out/$name.log" 2>&1 &
    local komado=$!
    sleep "$wait"
    if [ -n "$act" ]; then
        DISPLAY=:77 xdotool $act
        sleep 2
    fi
    DISPLAY=:77 import -window root "$out/$name.png"
    kill "$komado" || { cat "$out/$name.log"; echo "::error::Komado closed on its own while showing $name"; exit 1; }
    wait "$komado" 2>/dev/null
    kill "$display"
    wait "$display" 2>/dev/null
}

desk() { shoot "$1" 1440 900 "${@:2}"; }
phone() { shoot "$1" 390 844 "${@:2}"; }

episode=https://www.peppercarrot.com/0_sources/ep14_The-Dragon-s-Tooth
mkdir -p "$own/Pepper & Carrot/Episode 14" "$own/Sintel"
fetch() {
    curl -sSfL --retry 6 --retry-all-errors --retry-delay 10 -o "$1" "$2" || exit 1
}
for page in 0{1..7}; do
    fetch "$own/Pepper & Carrot/Episode 14/$page.jpg" "$episode/hi-res/en_Pepper-and-Carrot_by-David-Revoy_E14P$page.jpg"
done
fetch "$own/Pepper & Carrot/cover.jpg" "$episode/low-res/Pepper-and-Carrot_by-David-Revoy_E14.jpg"
fetch "$own/Sintel/Episode 1.mp4" https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4
ffmpeg -v error -ss 23 -i "$own/Sintel/Episode 1.mp4" -frames:v 1 "$own/Sintel/cover.jpg"

desk welcome welcome 40
python3 "$here/seed.py" "$XDG_DATA_HOME/komado/komado.db" "$own"

reader="resume:local:Pepper & Carrot"
player="resume:local:Sintel"
novel="resume:alice"
desk home home 30
desk library library 14
desk title title:16498 25
desk player "$player" 14 "mousemove 1400 700 key space mousemove 1490 1608 sleep 3 mousemove 1500 1608"
desk reader "$reader" 25
desk novel "$novel" 25
desk find "$novel" 25 "key slash sleep 1 type --args 1 rabbit"
desk surprise surprise 20
desk year year 12 "mousemove 2540 436 click 1 sleep 5"
cp "$pictures"/Komado/*.png "$out/year-picture.png"
for ix in 1 2 3 4 5; do
    ids=(x 21 101922 5114 127230 20605)
    desk "t$ix" "title:${ids[$ix]}" 25
done
python3 - "$XDG_DATA_HOME/komado/komado.db" <<'PY'
import sqlite3
import sys

db = sqlite3.connect(sys.argv[1])
db.execute("DELETE FROM settings WHERE key = 'reader.layout'")
db.commit()
PY
phone p-title title:21 25
phone p-title2 title:101922 25
phone p-library library 14
phone p-calendar calendar 25
phone p-reader "$reader" 25
phone p-novel "$novel" 25
phone p-surprise surprise 20
phone p-year year 12
phone p-home home 25

friend=$(mktemp -d)
mkdir -p "$friend/cache"
cp -r "$XDG_DATA_HOME" "$friend/data"
code=$(python3 -c 'import secrets; print("".join(secrets.choice("0123456789ABCDEFGHJKMNPQRSTVWXYZ") for _ in range(8)))')
screen 81 1440 900
screen 82 390 844
DISPLAY=:81 KOMADO_SIZE=1440x900 KOMADO_PARTY="start:$code" KOMADO_OPEN="$reader" "$app" >"$out/together.log" 2>&1 &
sleep 20
DISPLAY=:82 KOMADO_SIZE=390x844 KOMADO_PARTY="join:$code" XDG_DATA_HOME=$friend/data XDG_CACHE_HOME=$friend/cache \
    KOMADO_OPEN=home "$app" >"$out/p-together.log" 2>&1 &
sleep 60
DISPLAY=:81 xdotool mousemove 1440 900 key Right
sleep 12
DISPLAY=:81 xdotool click 1
sleep 1.5
DISPLAY=:81 import -window root "$out/together.png"
DISPLAY=:82 xdotool mousemove 390 900 click 1
sleep 1.5
DISPLAY=:82 import -window root "$out/p-together.png"
kill $(jobs -p)
