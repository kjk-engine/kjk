#!/bin/sh
# Bakes one area's lightmaps from the game's fitted lights, at the levels
# that data/lights/bake.toml gives its module.
#   bake.sh <module> <game> [<label> [<folder>]]
# <module> is the module as detail-bake takes it, for example danm13 or
# end_m01aa. <game> is k1 or tsl.
# <label> names the round and is the month, day and time when left out.
# <folder> is the area's scratch folder under target/light-kinds/game and is
# bake-<module> when left out.
# A module with a share bakes twice (rebake.sh): once to measure each room's
# level, and once held to the share of it. A module with a levels file
# bakes once, held to that file (rebake-held.sh), and its `of` says which
# level of the room the file holds. Its `scale` multiplies every level of
# the file, so an approved file can be made darker and stay as it was. The result is bake/<label>
# in the area's folder, and levels-<label>.txt there holds the levels used.
# A module with a sun in data/lights/bake.toml is baked with it.
# Its `even`, `fill`, `every_room`, `backdrop`, `least`, `most`,
# `models_most`, `floor`, `open_sky`, `sky_rooms`, `sky_horizon`,
# `sky_mist`, `sky_least`, `sky_least_walls`, `sky_least_undirected`,
# `sky_mist_gain`, `sky_bounces`, `sky_bounce_gain` and `fields` there become
# detail-bake's flags.
# Every run keeps the bounces' light fields on the graphics card
# (--gpu-fields), as kjk Studio does. An entry with `fields = "cpu"` smooths
# them on the main processor instead, in Studio and here.
# Where KJK_PROFILE names a profile, the [bake] table of the area's light file
# in the profile's mods takes the place of the module's entry, as in kjk
# Studio.
# The bake has the placeables block rays and lights them at their vertices,
# as the shipped bakes are made. canon/canon.sh bakes every module of a game
# for the lighting download, with the same flags but --gpu-fields. It reads
# the settings with its own reader (canon/settings.py).
[ $# -ge 2 ] && [ $# -le 4 ] || { sed -n '2,31p' "$0"; exit 2; }
module=$1 game=$2 label=${3:-$(date +%m%d-%H%M)} folder=${4:-bake-$1}
# Some shells, such as Debian's sh, do not pass a sourced file its arguments,
# so the folder is this script's own first argument here.
set -- "$folder"
. "$(dirname "$0")/bake-env.sh"
# kjk reads the module's bake settings as kjk Studio reads them, and prints
# one setting a line: its name, a tab and its value. A flag of detail-bake
# is one line for each of its arguments.
settings=$("$KJK" ${KJK_PROFILE:+"--profile=$KJK_PROFILE"} detail-bake "$module" --game "$game" --bake-settings "$ROOT/data/lights/bake.toml") || exit 1
nl='
'
tab=$(printf '\t')
kind= amount= of= scale= ceiling= dark= source=
KJK_BAKE_SUN= KJK_BAKE_SKYLIGHTS= KJK_BAKE_FLAGS= KJK_BAKE_MEASURE_FLAGS=
while IFS=$tab read -r name value; do
  case $name in
    source) source=$value ;;
    levels|share) kind=$name amount=$value ;;
    of) of=$value ;;
    scale) scale=$value ;;
    ceiling) ceiling=$value ;;
    dark_unlit) dark=$value ;;
    sun) KJK_BAKE_SUN=$value ;;
    skylights) KJK_BAKE_SKYLIGHTS=$value ;;
    flag) KJK_BAKE_FLAGS=$KJK_BAKE_FLAGS$value$nl ;;
    measure_flag) KJK_BAKE_MEASURE_FLAGS=$KJK_BAKE_MEASURE_FLAGS$value$nl ;;
  esac
done <<SETTINGS
$settings
SETTINGS
# KJK_BAKE_FLAGS and KJK_BAKE_MEASURE_FLAGS hold one argument a line.
export KJK_BAKE_SUN KJK_BAKE_SKYLIGHTS KJK_BAKE_FLAGS KJK_BAKE_MEASURE_FLAGS
[ "$source" = "the light file" ] && echo "$module takes its bake settings from its light file"
[ -n "$KJK_BAKE_SUN" ] && echo "$module has a sun: $KJK_BAKE_SUN"
case "$kind" in
  levels)
    echo "$module is held to data/lights/$amount"
    python -I - "$ROOT/data/lights/$amount" "$scale" > "$HERE/levels-$label.txt" <<'PY' || exit 1
import sys
for line in open(sys.argv[1]):
    parts = line.split()
    if len(parts) != 2 or line.startswith('#'):
        print(line, end='')
    else:
        print(parts[0], f'{float(parts[1]) * float(sys.argv[2]):.4f}')
PY
    "$BIN/rebake-held.sh" "$folder" "$module" "$game" "levels-$label.txt" "$label" "$of" ;;
  share)
    echo "$module aims at $amount of each room's $of level, ceiling $ceiling"
    "$BIN/rebake.sh" "$folder" "$module" "$game" "$label" "$amount" "$ceiling" "$of" ;;
  *) echo "kjk gave no level for $module"; exit 1 ;;
esac
# A module whose entry has `dark_unlit = true` gets `unlit.txt` in its set,
# and the game then shows its rooms' surfaces with no lightmap dark.
status=$?
if [ "$dark" = yes ]; then
  for set_ in "$HERE/bake/$label"/*/b; do [ -d "$set_" ] && echo "dark" > "$set_/unlit.txt"; done
fi
exit $status
