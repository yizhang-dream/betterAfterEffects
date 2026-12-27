#!/bin/bash
# trapcode.sh <bae> <python with numpy and Pillow> [part of a name]: every parameter of every Trapcode effect that is
# installed, in the scenes each one needs, against After Effects. One folder and one table each in /private/tmp/bae-sweep.
# Wants the plug-ins in the usual place, and a licence or a running trial. After Effects' pictures are made once.
set -u
bae=$1 python=$2 only=${3:-}
here=$(cd "$(dirname "$0")" && pwd)
root=/private/tmp/bae-sweep
mkdir -p $root
python3 "$here/setups/sound.py"
"$python" "$here/sweep.py" --list --out $root > $root/effects.txt
run() { # name in the list, scene, further arguments
    local want=$1 scene=$2 match
    shift 2
    [[ -n $only && $want != *"$only"* ]] && return
    match=$(awk -F'\t' -v n="$want" 'tolower($2) == tolower(n) || tolower($1) == tolower("tc " n) { print $1; exit }' $root/effects.txt)
    [[ -z $match ]] && { echo "== $want: not installed"; return; }
    echo "== $want, $scene"
    local setup=()
    [[ $scene == plain ]] || setup=(--setup "$here/setups/$scene.jsx")
    "$python" "$here/sweep.py" --effect "$match" --bae "$bae" --out "$root/${want// /-}-$scene" "${setup[@]}" "$@" | tail -12
}
run Particular plain
run Particular camera
run Particular camera-lights --only "Emitter"
run Particular text-mask --only "Emitter"
run Particular layers-3d --only "Layer"
run Form plain
run Form camera
run Form layers-3d --only "Layer"
run Form sound --only "Audio"
run Mir camera
run Mir camera-lights --only "Shad"
run Tao camera
run Tao text-mask --only "Path"
run "3D Stroke" text-mask
run "3D Stroke" camera --only "Camera"
run Shine text-mask
run Shine plain --adjust --only "Source"
run Starglow plain --adjust
run Starglow text-mask --only "Preset"
run Lux camera-lights --adjust
run Horizon camera
run Echospace layers-3d
run "Sound Keys" sound
run Geo layers-3d
run Geo text-mask --only "Text"
