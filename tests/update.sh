#!/usr/bin/env bash
set -uo pipefail
app=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
before=$(mktemp -d)
gh release download --pattern komado-linux-x64.tar.gz --dir "$before" || exit 1
tar -xzf "$before/komado-linux-x64.tar.gz" -C "$before"
runtime=${KOMADO_RUNTIME:-}
unset KOMADO_RUNTIME
export XDG_DATA_HOME=$(mktemp -d) XDG_CACHE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
library=$XDG_DATA_HOME/komado/komado.db

open() {
    Xvfb :78 -screen 0 1440x900x24 -nolisten tcp >/dev/null 2>&1 &
    local display=$!
    sleep 1
    DISPLAY=:78 WAYLAND_DISPLAY= KOMADO_SIZE=1440x900 KOMADO_OPEN=$3 "$2" >"$out/$1.log" 2>&1 &
    local komado=$!
    sleep 12
    DISPLAY=:78 import -window root "$out/$1.png"
    kill "$komado" || { cat "$out/$1.log"; echo "::error::Komado closed on its own"; exit 1; }
    wait "$komado" 2>/dev/null
    kill "$display"
    wait "$display" 2>/dev/null
}

open update-first "$before/komado/komado" library
python3 "$here/update.py" fill "$library" "$XDG_DATA_HOME/kept"
open update-before "$before/komado/komado" library
python3 "$here/update.py" remember "$library" "$before/rows.json"
[ -n "$runtime" ] && export KOMADO_RUNTIME=$runtime
open update-after "$app" library
open update-title "$app" title:21
python3 "$here/update.py" compare "$library" "$before/rows.json"
