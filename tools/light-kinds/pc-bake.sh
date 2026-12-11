#!/bin/bash
# Bakes one area on David's Windows PC (the RTX 4080) instead of the Mac, and
# brings the bake back.
#   pc-bake.sh <git ref> <module> <game> [<label> [<folder>]]
# <module>, <game>, <label> and <folder> are bake.sh's. <git ref> is the kjk
# commit to bake with, from this repository, for example HEAD or a branch.
# Uncommitted changes are not sent.
# The PC gets the commit by a git bundle, builds it once and keeps the build.
# The game and remaster folders that KJK_KOTOR1, KJK_KOTOR2 and KJK_REMASTER
# name here are copied there, and only their new or changed files are sent
# on later runs. A game folder's files that the PC's own install also has are
# copied on the PC rather than sent. With KJK_KOTOR1 or KJK_KOTOR2 unset, the
# PC bakes with its own Steam install of that game. KJK_BAKE_TEXEL,
# KJK_BAKE_LAPS and the variables that PC_BAKE_ENV names (separated by
# spaces) are passed on as they are.
# Bakes run one at a time: a second run waits until the first is done.
# The result goes to PC_BAKE_OUT, by default target/light-kinds/pc/<folder> in
# this worktree, with the same files bake.sh leaves in its area folder:
# bake/<label>, levels-<label>.txt, lights-<label>.txt and the logs.
#   pc-bake.sh --sync-only
# only brings the PC's copies of those folders up to date, to have them ready.
# The script uses David's shared SSH connection to the PC. If it is closed,
# David has to open it again.
SYNC_ONLY=
[ "$1" = --sync-only ] && [ $# -eq 1 ] && { SYNC_ONLY=1; set -- HEAD sync none; }
[ $# -ge 3 ] && [ $# -le 5 ] || { sed -n '2,25p' "$0"; exit 2; }
ref=$1 module=$2 game=$3 label=${4:-$(date +%m%d-%H%M)} folder=${5:-bake-$2}
HOST=${PC_BAKE_HOST:-David@192.168.192.130}
CONTROL=~/.ssh/cm-%r@%h:%p
PCROOT=C:/kjk-bake
BIN=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$BIN" rev-parse --show-toplevel) || exit 1
OUT=${PC_BAKE_OUT:-$ROOT/target/light-kinds/pc/$folder}
START=$(date +%s)

say() { echo "[pc-bake $(date +%H:%M:%S)] $*"; }
fail() { say "stopped: $*"; exit 1; }
pc() { ssh -S "$CONTROL" -o BatchMode=yes "$HOST" "$@"; }
to_pc() { scp -q -o ControlPath="$CONTROL" "$1" "$HOST:$2"; }
from_pc() { scp -q -o ControlPath="$CONTROL" "$HOST:$1" "$2"; }
# Runs the bash script on stdin in Git Bash on the PC.
step=0
on_pc() {
  step=$((step + 1))
  cat > "$WORK/step-$step.sh"
  to_pc "$WORK/step-$step.sh" "$PCJOB/step-$step.sh" || return 1
  pc "& 'C:\\Program Files\\Git\\bin\\bash.exe' $PCJOB/step-$step.sh; exit \$LASTEXITCODE"
}

ssh -O check -S "$CONTROL" "$HOST" 2>/dev/null || fail "the shared SSH connection to the PC is closed. David has to open it again."
sha=$(git -C "$ROOT" rev-parse --verify "$ref^{commit}") || fail "$ref is not a commit here"
short=${sha:0:12}
[ -z "$SYNC_ONLY" ] && [ -e "$OUT/bake/$label" ] && fail "$OUT/bake/$label already exists; choose another label"

LOCK=$HOME/.cache/pc-bake/lock
mkdir -p "$(dirname "$LOCK")"
waited=
while ! mkdir "$LOCK" 2>/dev/null; do
  holder=$(cat "$LOCK/who" 2>/dev/null)
  pid=${holder%% *}
  if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
    say "the run that held the PC ($holder) is gone, so its lock is removed"
    rm -rf "$LOCK"
    continue
  fi
  [ -n "$waited" ] || say "waiting in the queue: the PC is busy with ${holder#* }"
  waited=1
  sleep 10
done
JOB=$(date +%Y%m%d-%H%M%S)-$$
WORK=$HOME/.cache/pc-bake/jobs/$JOB
PCJOB=$PCROOT/jobs/$JOB
echo "$$ $module $label at $short, from $ROOT" > "$LOCK/who"
trap 'rm -rf "$LOCK" "$WORK"; pc "Remove-Item -Recurse -Force $PCJOB -ErrorAction SilentlyContinue" 2>/dev/null' EXIT
mkdir -p "$WORK"
pc "New-Item -ItemType Directory -Force $PCJOB | Out-Null" || fail "could not reach the PC"
[ -n "$SYNC_ONLY" ] || say "baking $module ($game) as $label at $short ($ref)"

# 1. The inputs.
pc_path_of() { echo "$PCROOT/inputs/$(basename "$1")-$(printf %s "$1" | shasum | cut -c1-8)"; }
steam() {
  case $1 in
    KJK_KOTOR1) echo "D:/SteamLibrary/steamapps/common/swkotor" ;;
    KJK_KOTOR2) echo "D:/SteamLibrary/steamapps/common/Knights of the Old Republic II" ;;
  esac
}
sync_folder() {
  local name=$1 src=$2 dest=$3 seed=$4 w=$WORK/sync-$1
  mkdir -p "$w"
  from_pc "$dest/.pc-bake-manifest" "$w/old" 2>/dev/null || : > "$w/old"
  python3 -I "$BIN/pc_sync.py" plan "$src" "$w/old" "$w" | sed "s/^/[pc-bake] $name: /"
  if [ ! -s "$w/changed" ] && [ ! -s "$w/deleted" ] && [ ! -s "$w/dirs" ]; then
    say "$name: the PC's copy is up to date"
    return 0
  fi
  : > "$w/seed-hashes"
  if [ -n "$seed" ] && [ -s "$w/changed" ]; then
    to_pc "$w/changed-sizes" "$PCJOB/changed-sizes-$name" || return 1
    on_pc > "$w/seed-hashes" <<EOF || return 1
cd "$seed" || exit 0
while IFS=\$(printf '\t') read -r size rel; do
  [ -f "\$rel" ] && [ "\$(stat -c %s "\$rel")" = "\$size" ] && printf '%s\t%s\n' "\$(sha256sum "\$rel" | cut -d' ' -f1)" "\$rel"
done < $PCJOB/changed-sizes-$name
exit 0
EOF
  else
    cp "$w/changed" "$w/send"
  fi
  if [ -n "$seed" ] && [ -s "$w/changed" ]; then
    python3 -I "$BIN/pc_sync.py" split "$src" "$w" | sed "s/^/[pc-bake] $name: /"
  else
    : > "$w/from-seed"
  fi
  if [ -s "$w/send" ]; then
    COPYFILE_DISABLE=1 tar --no-xattrs -czf "$w/send.tgz" -C "$src" -T "$w/send" || return 1
    say "$name: sending $(du -h "$w/send.tgz" | cut -f1) compressed"
    to_pc "$w/send.tgz" "$PCJOB/send-$name.tgz" || return 1
  fi
  to_pc "$w/from-seed" "$PCJOB/from-seed-$name" && to_pc "$w/deleted" "$PCJOB/deleted-$name" && to_pc "$w/dirs" "$PCJOB/dirs-$name" || return 1
  on_pc <<EOF || return 1
mkdir -p "$dest" && cd "$dest" || exit 1
rm -f .pc-bake-manifest
while IFS= read -r rel; do [ -n "\$rel" ] && rm -f "\$rel"; done < $PCJOB/deleted-$name
while IFS= read -r rel; do [ -n "\$rel" ] && mkdir -p "\$rel"; done < $PCJOB/dirs-$name
while IFS= read -r rel; do
  [ -n "\$rel" ] || continue
  mkdir -p "\$(dirname "\$rel")" && cp "$seed/\$rel" "\$rel" || exit 1
done < $PCJOB/from-seed-$name
[ -f $PCJOB/send-$name.tgz ] && { tar --force-local -xzf $PCJOB/send-$name.tgz || exit 1; }
exit 0
EOF
  to_pc "$w/manifest" "$dest/.pc-bake-manifest" || return 1
  say "$name: the PC's copy is up to date"
}
envs=
for var in KJK_KOTOR1 KJK_KOTOR2 KJK_REMASTER; do
  src=${!var}
  if [ -z "$src" ]; then
    [ "$var" = KJK_REMASTER ] && continue
    envs="$envs export $var='$(steam $var)';"
    continue
  fi
  [ -d "$src" ] || fail "$var names $src, which is not a folder"
  src=$(cd "$src" && pwd)
  dest=$(pc_path_of "$src")
  say "$var: syncing $src to $dest"
  sync_folder "$var" "$src" "$dest" "$(steam $var)" || fail "could not sync $src"
  envs="$envs export $var='$dest';"
done
for var in KJK_BAKE_TEXEL KJK_BAKE_LAPS $PC_BAKE_ENV; do
  [ -n "${!var+set}" ] && envs="$envs export $var='${!var}';"
done

[ -n "$SYNC_ONLY" ] && { say "the inputs are on the PC"; exit 0; }

# 2. The commit.
bases=$(on_pc <<EOF
cd /c/kjk-bake/kjk || exit 1
git cat-file -e $sha 2>/dev/null && echo have || git for-each-ref --format='%(objectname)'
EOF
) || fail "could not read the PC's git repository"
if [ "$bases" = have ]; then
  say "the PC already has commit $short"
else
  nots=
  for base in $(echo "$bases" | sort -u); do
    git -C "$ROOT" cat-file -e "$base" 2>/dev/null && nots="$nots ^$base"
  done
  tmpref=refs/pc-bake/$short-$$
  git -C "$ROOT" update-ref "$tmpref" "$sha"
  git -C "$ROOT" bundle create "$WORK/code.bundle" "$tmpref" $nots 2>/dev/null
  made=$?
  git -C "$ROOT" update-ref -d "$tmpref"
  [ $made -eq 0 ] || fail "could not bundle $short"
  say "sending commit $short as a git bundle ($(du -h "$WORK/code.bundle" | cut -f1))"
  to_pc "$WORK/code.bundle" "$PCJOB/code.bundle" || fail "could not send the bundle"
  on_pc <<EOF || fail "the PC could not read the bundle"
cd /c/kjk-bake/kjk && git fetch -q $PCJOB/code.bundle $tmpref:refs/pc-bake/$short
EOF
fi

# 3. The build.
TREE=$PCROOT/trees/$short
if on_pc <<EOF
[ -f $TREE/.ready ]
EOF
then
  say "the PC already has a build of $short"
else
  say "building $short on the PC (cargo build --release -p launcher --bin kjk); the log is $TREE.build.log there"
  t=$(date +%s)
  on_pc <<EOF || fail "the build failed"
export PATH="/c/Users/david/.cargo/bin:\$PATH"
cd /c/kjk-bake/kjk || exit 1
git checkout -q --force --detach $sha || exit 1
mkdir -p /c/kjk-bake/trees
if ! cargo build --release -p launcher --bin kjk > $TREE.build.log 2>&1; then
  grep -E '^error' -A5 $TREE.build.log | head -40
  exit 1
fi
tail -1 $TREE.build.log
rm -rf $TREE && mkdir -p $TREE/target/release || exit 1
cp target/release/kjk.exe target/release/*.dll $TREE/target/release/ || exit 1
git archive $sha tools/light-kinds data | tar -x -C $TREE || exit 1
touch $TREE/.ready
EOF
  say "built in $(( $(date +%s) - t )) s"
fi

# 4. The bake.
say "baking on the PC"
t=$(date +%s)
on_pc <<EOF
export PATH="/c/kjk-bake/python:\$PATH" KJK_ROOT=$TREE
$envs
cd $TREE/tools/light-kinds || exit 1
rm -rf "$TREE/target/light-kinds/game/$folder/bake/$label"
sh ./bake.sh "$module" "$game" "$label" "$folder" 2>&1 | sed 's/^/  pc| /'
status=\${PIPESTATUS[0]}
cd "$TREE/target/light-kinds/game/$folder" 2>/dev/null || exit 1
files=\$(ls -d *"$label"* 2>/dev/null)
tar --force-local -czf $PCJOB/out.tgz \$files \$( [ -d "bake/$label" ] && echo "bake/$label" )
exit \$status
EOF
status=$?
say "the bake took $(( $(date +%s) - t )) s on the PC and ended with status $status"

# 5. The result.
from_pc "$PCJOB/out.tgz" "$WORK/out.tgz" || fail "could not copy the bake back"
mkdir -p "$OUT" && COPYFILE_DISABLE=1 tar -xzf "$WORK/out.tgz" -C "$OUT" || fail "could not unpack the bake into $OUT"
[ $status -eq 0 ] || fail "the bake failed; its logs are in $OUT"
say "the bake is in $OUT/bake/$label ($(find "$OUT/bake/$label" -type f 2>/dev/null | wc -l | tr -d ' ') files); $(( $(date +%s) - START )) s in all"
exit $status
