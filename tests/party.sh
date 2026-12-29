#!/usr/bin/env bash
set -uo pipefail
app=$1
out=$2
mkdir -p "$out"
code=$(python3 -c 'import secrets; print("".join(secrets.choice("0123456789ABCDEFGHJKMNPQRSTVWXYZ") for _ in range(8)))')
anime=$(cat "$KOMADO_TEST_EXTENSIONS/Anime.key")
manga=$(cat "$KOMADO_TEST_EXTENSIONS/Manga.key")
friend=$(mktemp -d)
mkdir -p "$friend/data" "$friend/cache"
cp -r "$XDG_DATA_HOME/komado" "$friend/data/"

Xvfb :81 -screen 0 1100x700x24 -nolisten tcp >/dev/null 2>&1 &
screens=$!
Xvfb :82 -screen 0 1100x700x24 -nolisten tcp >/dev/null 2>&1 &
screens="$screens $!"
sleep 1
export KOMADO_FRAME=own KOMADO_SIZE=1100x700 WAYLAND_DISPLAY='' RUST_LOG=warn,komado=debug
DISPLAY=:81 KOMADO_PARTY="start:$code" KOMADO_OPEN=library "$app" >"$out/party-host.log" 2>&1 &
host=$!
sleep 8
DISPLAY=:82 KOMADO_PARTY="join:$code" KOMADO_OPEN=anime XDG_DATA_HOME=$friend/data XDG_CACHE_HOME=$friend/cache \
    "$app" >"$out/party-guest.log" 2>&1 &
guest=$!

both() {
    DISPLAY=:81 import -window root "$out/$1-host.png" &
    DISPLAY=:82 import -window root "$out/$1-guest.png"
    wait $!
}

sleep 14
both party-room
kill $host
wait $host 2>/dev/null
sleep 3
both party-lost
DISPLAY=:81 KOMADO_PARTY="start:$code" KOMADO_OPEN="resume:$anime" "$app" >>"$out/party-host.log" 2>&1 &
host=$!
sleep 40
both party-playing
sleep 5
DISPLAY=:82 xdotool mousemove 500 300 key space
sleep 3
both party-paused
DISPLAY=:81 xdotool mousemove 500 300 key 5
sleep 3
both party-moved
DISPLAY=:82 xdotool key space
sleep 6
both party-on
kill $host
wait $host 2>/dev/null
DISPLAY=:81 KOMADO_PARTY="start:$code" KOMADO_OPEN="resume:$manga" "$app" >>"$out/party-host.log" 2>&1 &
host=$!
sleep 40
both party-reading
DISPLAY=:82 xdotool mousemove 500 300 key End
sleep 6
both party-turned
DISPLAY=:82 xdotool keydown r
sleep 4
both party-peeking
DISPLAY=:81 xdotool mousemove 500 300 key Home
sleep 5
DISPLAY=:82 xdotool keyup r
sleep 6
both party-rejoined
failed=0
for app in $host $guest; do
    kill -0 "$app" 2>/dev/null || { echo "::error::Komado closed on its own at the party"; failed=1; }
done
kill $host
sleep 4
both party-over
kill $guest
grep -hE "party|panick|trying|shared" "$out"/party-*.log | tail -40
for name in paused moved turned rejoined; do
    for side in host guest; do
        convert "$out/party-$name-$side.png" -crop 900x380+100+110 +repage "$friend/$side.png"
    done
    apart=$(compare -metric RMSE "$friend/host.png" "$friend/guest.png" null: 2>&1 | sed 's/.*(\(.*\)).*/\1/')
    echo "$name: the two pictures differ by $apart"
    python3 -c "import sys; sys.exit(float('$apart') > 0.05)" || { echo "::error::Not the same picture when $name"; failed=1; }
done
stayed() {
    for name in turned peeking; do
        convert "$out/party-$name-$1.png" -crop 900x300+100+350 +repage "$friend/$name.png"
    done
    compare -metric RMSE "$friend/turned.png" "$friend/peeking.png" null: 2>&1 | sed 's/.*(\(.*\)).*/\1/'
}
echo "peeking: the host's picture changed by $(stayed host), the guest's by $(stayed guest)"
python3 -c "import sys; sys.exit(not $(stayed host) < 0.05 < $(stayed guest))" || { echo "::error::A peek did not stay with who peeked"; failed=1; }
kill $screens
exit $failed
