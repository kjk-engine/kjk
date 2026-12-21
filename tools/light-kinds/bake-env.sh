# Sourced by the bake scripts. $1 is the area's scratch folder, by name.
# Sets BIN (the scripts' own folder), ROOT (the worktree's root, taken from this file's place or from
# KJK_ROOT), KJK (the game) and HERE (target/light-kinds/game/<folder>), and
# points every launch at scratch saves, settings and APPDATA, muted.
# The scripts work from tools/light-kinds and from a copy in target/light-kinds.
BIN=$(cd "$(dirname "$0")" && pwd)
if [ -z "$KJK_ROOT" ]; then
  KJK_ROOT=$(cd "$BIN/../.." && { pwd -W 2>/dev/null || pwd; })
fi
ROOT=$KJK_ROOT
KJK=$ROOT/target/release/kjk
[ -f "$KJK.exe" ] && KJK=$KJK.exe
# KJK_EXE names another build of the game, for when the owner's own game runs
# from target/release/kjk.exe and a build cannot replace it.
[ -n "$KJK_EXE" ] && KJK=$KJK_EXE
HERE=$ROOT/target/light-kinds/game/$1
# A relative KJK_PROFILE is read from the caller's folder, before any script
# changes folder.
case $KJK_PROFILE in
  ''|/*|[A-Za-z]:*) ;;
  *) KJK_PROFILE=$(pwd)/$KJK_PROFILE; export KJK_PROFILE ;;
esac
# The module's flags, one argument a line, as detail_bake below takes them:
# BAKE_FLAGS for the bake, and BAKE_MEASURE_FLAGS for the measuring run of
# rebake.sh, which takes only the flags that choose the rooms and
# --gpu-fields. bake.sh sets them from KJK_BAKE_FLAGS and
# KJK_BAKE_MEASURE_FLAGS. An older caller sets KJK_BAKE_EVEN alone, with its
# flags separated by spaces, and the measuring run then takes its
# --every-room and --gpu-fields, as it did before.
if [ -n "${KJK_BAKE_FLAGS+set}" ]; then
  BAKE_FLAGS=$KJK_BAKE_FLAGS BAKE_MEASURE_FLAGS=$KJK_BAKE_MEASURE_FLAGS
else
  set -f
  BAKE_FLAGS=$(printf '%s\n' $KJK_BAKE_EVEN)
  BAKE_MEASURE_FLAGS=$(printf '%s\n' $KJK_BAKE_EVEN | grep -x -e --every-room -e --gpu-fields)
  set +f
fi
mkdir -p "$HERE/run" "$HERE/appdata" "$HERE/shots" "$HERE/bake" || exit 1
export KJK_SAVES=$ROOT/target/detail-bake/saves
export KJK_SETTINGS=$ROOT/target/detail-bake/shots/enhanced.json
export KJK_MUTE=1
export APPDATA=$HERE/appdata
# The settings are Enhanced lighting with the other options as a player
# leaves them (enhanced.json beside this file), copied on the first run.
mkdir -p "$KJK_SAVES" "$(dirname "$KJK_SETTINGS")" || exit 1
[ -f "$KJK_SETTINGS" ] || cp "$BIN/enhanced.json" "$KJK_SETTINGS" || exit 1
# Runs kjk detail-bake with the other arguments given, then with the flags of
# $1, which hold one argument a line, so that an argument keeps its spaces.
# KJK_PROFILE, where it is set, names the profile whose mods are baked.
detail_bake() {
  flags=$1
  shift
  set -f
  IFS='
'
  set -- "$@" $flags
  unset IFS
  set +f
  "$KJK" ${KJK_PROFILE:+"--profile=$KJK_PROFILE"} detail-bake "$@"
}
