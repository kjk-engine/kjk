# Equivalence traces: `kjk trace`, `kjk trace-diff`

A package of the sim driven through its public API alone, one record a
step, so two builds of it can be compared exactly: today's code (the
oracle) against a rewrite that keeps the same signatures. The driver
(`sim::trace`) calls nothing a package keeps private, so the very same
driver builds against either. Both verbs come with the `probes` feature.

```bash
kjk --mute trace m1 scenarios/ --out m1.trace          # scenario files, or folders of them
kjk --mute trace m1 random --seed 1 --seeds 100 --n 10000 --out m1-random.trace
kjk --mute trace m3 random --seed 7 --emit m3-7.scn --out m3-7.trace
kjk --mute trace-diff oracle.trace new.trace           # exit 1 at the first difference
```

`--n` is the steps (queries, thinks) per seed, `--seeds` how many seeds in
a row from `--seed`. `--emit` writes the scenarios run as a scenario file:
a random run that diverges is kept as a named scenario that way (rename
it, trim it). `trace-diff` prints the first divergence: the scenario, the
step, the field, both values, and the ten records before it; it exits 0
when the traces are identical, 1 on a difference, 2 when a file cannot be
read.

## Packages

| pkg | what it drives | scenario directives |
|---|---|---|
| `m1` | `move_body` (and `carry`, `react`, `hold`, `begin_torso`, `view_of`, `stopping_distance`) in a test world, alone or with a Force pool for force jumps | below |
| `m2` | the saber move table: every row, kind, link, transition, chain angle, and `Blocked`'s order | `dump all` (or one part), `ask QUERY ARGS` |
| `m3` | `move_body`'s weapon step: the `m1` driver with a fight (saber, two, staff, fists, blasters) | as `m1` |
| `m4` | the saber rules' functions (clashes, power, defence, locks, kicks, the look, the sweep's geometry and swing, the lock's encoding) | `case KIND SEED`, `cases KIND COUNT SEED` |
| `m5` | the blade wielder's pacing (`Pace::decide`, `Pace::finish`) over many thinks, its encoding | `duel SEED THINKS [key=value]` |
| `m6` | the world's blades and the Force between players in a `SimWorld` (clashes, locks and their contests, kicks, throws, bolts at a blade; grip, push and pull, protect, drain) | below |

A package's frozen API, the list of what its driver touches, is kept with
its scenarios outside the repository (the clean-room's notes).

## The trace file

A header `#kjk-trace 1 <pkg>`, then for each scenario a line `== <name>`
and a record a step: its number and `key=value` words. Every float is its
bits in hex (`f32::to_bits`, eight digits), vectors three of them joined by
commas; integers are decimal, enums by name (their `Debug`), booleans 0 or
1, lists joined by commas (`-` when empty). A movement record holds the
step's inputs (`dt t a f r u b w fs aim`), every field of the player state,
the entities touched, and with a fight the saber's and the pool's state,
the random stream's state, how many numbers the step drew from it
(`draws`) and a digest of the fighter's whole encoding (`fenc`).

## Scenario files

Plain text, `.scn`. One directive a line, words split by spaces, `#` to
the end of the line a comment. `scenario NAME` starts a scenario; the lines
after it, up to the next, are its directives, run in order. A float may be
decimal or its bits (`0x3f800000`).

```text
scenario run_up_the_limit_ramp
world ramps                  # a test world from the library
anims varied                 # animation lengths: stand_in, varied, sparse
start -96 -64 24.125 0       # origin (units), yaw (degrees)
step 250 f=127               # 250 steps of 8 ms, forward held
step 40                      # 40 more, keys let go
```

The movement directives (`m1`, `m3`):

- `world NAME`: one of `void flat ramps stairs ledges ceilings wedges
  walls boxes crevices course`, all built from boxes, ramps and prisms in
  units (`sim::trace::geometry`): ramps at many slopes either side of the
  walkable limit, stairs either side of the step height, ledges up to 1024
  units, tunnels either side of crouching and standing room, corners of 15
  to 170 degrees, walls at many slants, crates with a non-walkable top,
  invisible walls of both kinds, actors' bodies, clefts. Shapes may be
  added: `box X0 Y0 Z0 X1 Y1 Z1 [solid|nonwalk|clip|walkclip [ENTITY]]` (with
  `ENTITY`, the box is that entity's, as a placeable's shape is), `ramp X0 Y0
  Z0 X1 Y1 Z1 x|y [down]`, `prism ZLOW ZHIGH X Y X Y X Y ...` (a convex
  polygon, counter-clockwise), `body ENTITY X0 Y0 Z0 X1 Y1 Z1`, `spawn` (a
  box random scenarios may start in).
- `start X Y Z YAW`, `time MS`, `set FIELD VALUES` (`origin velocity view
  face delta flags pm_time legs torso ground gravity base_speed maxs_z
  view_height jump_start_z movement_dir in_air bob slope_recalc use_delay`,
  and with a fight `fp hp weapon_ms hand combat_until target sheath`).
- A fight: `arms KIND [key=value]`, the hands' `none fists saber dual staff
  saber_fists pistol rifle pistols rifle_saber saber_pistol` (`jump fp pool hp flurry critical power two_weapon defense dueling
  proficient melee player`), `rng SEED STREAM`, `other ENTITY ANIM`, `enemy
  X Y Z|none`, `saber key=value` (the saber's state as the server leaves
  it: `on style move blocked blocking chain change hand hand_until getup
  quicker lock_until ...`), `force key=value`, `knockdown MS`, `standup`.
- Steps: `step [N] [key=value]` with keys `f r u` (axes, -128 to 127), `b`
  (buttons: a number or names joined by `+`: `attack alt walk use style
  ...`), `w` (weapon), `fs` (power), `msec` (default 8; extremes allowed,
  the step clamps them), `pitch yaw roll` (degrees) or `a=P,Y,R` (shorts),
  `turn` and `tilt` (degrees a step), `aim=X,Y,Z`. The command's angles
  carry over from step to step. `carry X Y Z VX VY VZ YAW LEGS [keys]` is a
  walker's step; `react ANIM torso|both`, `hold ANIM torso|both [MSEC]`,
  `start_torso ANIM SENT` and `query stopping_distance S|view_of P Y R DP
  DY DR|shrugs_off_pain|anims_digest` each record one line too. `arms`
  also takes `throw=LEVEL[:COST]`, `saber` `thrown=none|leaving|out|back|
  falling|lying`, `force` `hand_until=MS`; `anims` also `long` and `tiny`.

`m5`'s `duel` keys hold `Sight` fields think after think (`gap in_view
closing arms swinging grounded moving coming facing busy ally health smv
bounced broken parried pain foe`; `pain=+MS` after each think, `ally=flip`
a change of side every five thinks), and `approach=X` (the gap's change a
think), `step=MS`, `mask=N` (the clear sides), `scramble=1` (a made-up
pace), `sides=1` (keys of any size to `finish`), `aggression=N rated=N
roam=MS` (the pace's start).

The world directives (`m6`; `sim::trace::duels`): players on the arena's
floor, friendly fire full, posed on a skeleton made here (a torso turning
across the front through its frames, a hand, a blade, a staff's two) so
blades sweep and meet without game data.

- Before `begin`: `seed N`, `friendly off|area|full`, `anims
  full|sparse|without TEXT` (`without`: every animation whose name holds
  `TEXT` missing), `module COST|none` (a module with nothing placed pricing every power:
  the Force needs one), `fighter SEAT KIND [key=value]` (`fast medium
  strong dual staff pistol rifle ion fists`, `ion` a blaster whose bolts
  no blade turns; `x y z yaw defence jump throw
  tiers hp fp level proficient powers=ROW,ROW`), `creature KIND
  [faction=hostile|friendly] [the fighter's keys]` (placed in the module,
  one made if none was asked for, fighting by its own mind, recorded as
  `c<N>`; the module's factions: hostile 1 and 3 at war with the players'
  0 and the friendly 2).
- `tick [N] [key=value]`: keys by seat, `f0 r0 u0 b0 t0 w0 p0` (the axes,
  the buttons `attack alt walk use style force grip lightning drain`
  joined by `+`, degrees turned from looking at the other, the weapon
  hand, the power row the force button casts); `until SEAT
  locked|unlocked|down N [keys]` ticks until the seat is so.
- Between ticks, the snapshot changed and the world made again from it:
  `lag SEAT MS`, `wound SEAT HP`, `place SEAT X Y Z YAW`, `saber SEAT
  key=value` (`on style move lock_until lock=none thrown`).

  Also `lock ATT DEF KIND` (a lock of `top diag_tr diag_tl diag_br diag_bl
  r l` started as a clash leaves one), and for a seat (`0`) or a creature
  (`c0`): `put WHO X Y Z YAW`, `toggle WHO absorb|protect LEVEL MS`, `stat
  WHO hp|fp N`, `force WHO key=value` (`hand throw_ready grip_ready
  drain_ready stunned immune`, ms from now), `knockback WHO MS`, `pose WHO
  ANIM MS`, `away WHO FLIGHT LEVEL`. `reason predict|authority` steps the
  ticks after as a client's prediction or the server. Tick keys also `l0`
  (degrees looked down, up negative) and `c0=N` (look at creature N);
  `creature` also `faction=ally`, `fighter` also `plot=1`, and `creature`
  also `tag=NAME` (the creature's tag, which the stance sets' table reads).
  `leave WHO module|departing` takes a seat or creature out of the area,
  into a module left or departing for a minute. `party WHO SEAT` makes a
  creature a party member led by the seat SEAT.
- Stance sets: before `begin`, `stances synthetic` gives the level the
  made-up stance sets (`sim::trace::stances::synthetic`), and `stance SEAT
  SET` puts a seat in that set in place of its table row's. After `begin`,
  `pick SEAT WHO SET` sends the seat's pick of set SET for WHO on the next
  tick (`Action::PickStance`), and `rules ja|mda` switches the world's
  saber rules as a save's load does (`SimWorld::set_saber_rules`). The
  switched world is recorded as one more snapshot of the same tick. A
  running game never switches its rules, so only the trace and a load
  reach this.

A tick's record holds each seat's player state, saber state (lock and
thrown saber included), swing, Force state, trails, new events and a
digest of its fighter's encoding, the server's stream and its draws, and
the snapshot's hash.

## Coverage

What a trace run covers is measured on a build of the driver alone (the
`sim` crate's `trace` example, the same code without the game around it):

```bash
cargo llvm-cov run -p sim --features probes --example trace --no-report -- m1 m1.trace scenarios/
cargo llvm-cov run -p sim --features probes --example trace --no-report -- m1 m1r.trace random 1 100 10000
cargo llvm-cov report --summary-only
```

The example's words: `trace PKG OUT (random SEED SEEDS N | FILE...)`.
Branch coverage needs the compiler's unstable branch option (`--branch`
under `RUSTC_BOOTSTRAP=1`); it changes only that measuring build.

## Replay corpus

The replay corpus proves that a branch steps the sim exactly as its base
commit does, on the two games' own data. The traces above drive the
movement code and the saber rules. The corpus also runs scripts,
conversations, containers, locks, the party and the creature minds.

The corpus is a list of scripted `kjk` runs that write recordings, kept
in `data/replay-corpus/corpus.json`. Each entry has a name, the `kjk`
arguments of its run, a `why` text, and an optional `replay_env` map. The
map holds the environment variables that `kjk sim replay` needs to rebuild
the level of a staged run (`KJK_REPLAY_STAGE` and `KJK_REPLAY_HOSTILE`,
`docs/RUN.md`). In the arguments, `{out}` stands for the entry's own
folder.

```bash
cp ~/Library/Application\ Support/kjk/settings.json /tmp/kjk-settings.json
export KJK_SETTINGS=/tmp/kjk-settings.json
# In a worktree of the merge base:
cargo xtask replay-corpus record --out ~/Library/Caches/kjk-replay-corpus/<base commit>
# In the branch's worktree:
cargo xtask replay-corpus check --from ~/Library/Caches/kjk-replay-corpus/<base commit>
```

Both commands build `kjk` in release first. `--kjk PATH` uses another
binary instead, and `--only NAME,NAME` runs only the entries named. A name
that the corpus (for `record`) or the manifest (for `check`) does not have
is refused. Both commands refuse to start when `KJK_SETTINGS` is not set,
so that no run changes the owner's settings. Each run's saves go to
`<dir>/saves` unless `KJK_SAVES` names another folder. Every run clears
the `KJK_REPLAY_*` variables it would inherit, so that only its entry's
`replay_env` reaches it.

Both commands run as many `kjk` processes at once as `--jobs N` says. The
default is half the processor's cores. A run folder's name ends with the
process id of the `kjk` that made it, so each run takes only its own
folders, and the folders its logs name (a chain's playthroughs). Runs side
by side, and any other `kjk` run in the same checkout, never take or
remove each other's folders.

`record` runs every entry as `kjk --mute ARGS` in the repository's root.
It copies every `*.kjkr` file and every log in the run folders that the
run made into `<dir>/<entry>/<run folder>/`, and then removes those run
folders. A playthrough that cuts its recording writes the earlier parts as
`inputs-<tick>.kjkr` beside `inputs.kjkr`, and `record` keeps all of them.
It then replays each recording once on the same build. A recording that
does not replay to its own end on the build that made it is not
deterministic. `record` leaves it out of the manifest's recordings and
fails, unless the entry's `known_unstable` map names it with a reason.
That map names a recording by its route and file name
(`star_forge_dark/inputs.kjkr`), because a chain names each route's run
folder by the time of the run. A run that exits with a failure (a blocked
route, a failed check) still counts when it wrote recordings. Last,
`record` runs `kjk --mute sim rates --hz 125 --entities 40,160` and
writes `<dir>/manifest.json`. The manifest holds the commit, each
recording's file, tick count and end hash, and the step times as numbers,
read from the facts of `sim rates`. `record --only` records the entries
named again and keeps the manifest's other entries. It refuses when the
manifest was recorded on another commit.

`sim rates` steps one second of sim time before it times any step, so
that a world's first ticks are not timed. It times five rounds of each
cell, each with a fresh world, and shows the median of each figure. It
measures the snapshot's size on every 50th tick only, and does not time
the step after it, because encoding the snapshot fills the processor's
caches with it.

`check` replays every recording of the manifest with `kjk --mute sim
replay`, with its entry's `replay_env` set. It prints each recording as
the same, diverged (with the tick and both hashes), or not replayed (with
the reason). It exits with a failure when any recording is not the same,
and also when it replayed no recording at all. It also prints the
manifest's step times beside the current build's, with the change of each
mean. A manifest recorded before 2026-12-06 kept the printed lines of
`sim rates`, and `check` shows them as they are.

The `record` half always runs on a build of the merge base, never on an
older recording. A recording holds its start snapshot, and the
snapshot's format changes several times a week. A recording made on last
week's `main` does not load on this week's. The corpus is therefore a
list of runs and not a folder of recordings, and it is recorded again
whenever the base moves. The recordings are kept outside the repository,
keyed by the base commit.

The corpus's runs do not run in CI, because they need the games' data,
which CI does not have. CI checks the rest. The approved tests
`replay_corpus_*` check the corpus tool's logic without `kjk` or game
data (the `replay_corpus` crate): the `--only` names, the list and the
manifest, the verdict, the merge of `record --only`, the run folders and
the step times. `sim_determinism` replays a recording of the placeholder
arena, made without game data, to its end hash. CI times nothing, because
a slow runner would fail a timing check.

What the corpus does not cover is listed in the `notes` of `corpus.json`.

## Converted replay check across format changes

The ordinary replay check requires the recording's exact `KJKR` and `KJKS` versions. When a branch changes the snapshot or replay layout, the ordinary check cannot decode recordings made on the base commit, and every snapshot hash changes because the snapshot head contains the format version.

The converted check lets a branch prove that unmodded gameplay still steps the same way across a format change:

1. When `cargo xtask replay-corpus record` runs its self-replay on the base build, it passes `--keep-checkpoints <dir> --keep-every 50` to `kjk sim replay`. That writes an LZ4-compressed snapshot every 50th periodic checkpoint (every 5,000 ticks), after every module install, and at the end into `<stem>.checkpoints/` beside each recording. Keeping every 100-tick checkpoint uncompressed exceeded 25 GiB because late-game snapshots carry the full visited-module stash; keeping every 50th checkpoint compressed keeps disk usage modest while still checking every module transition and final state.
2. On the branch, run:

```bash
cargo xtask replay-corpus check --from ~/Library/Caches/kjk-replay-corpus/<base commit> --converted
```

3. For each recording, `kjk sim replay --converted <checkpoints dir>` decodes the recording with `Recording::decode_converting` and decodes each kept base checkpoint with `Snapshot::decode_any`. Both decoders use the `since` gates that already read older save and snapshot versions.
4. The branch steps the sim from the converted start snapshot and compares `Snapshot::first_party_hash()` against the `first_party_hash()` of each converted base checkpoint, each post-install snapshot, and the final snapshot. If any checkpoint directory is missing or any hash differs, the check fails.

### Maintaining `Snapshot::first_party_hash`

`Snapshot::first_party_hash()` hashes the same state as `Snapshot::hash()`, except that it leaves out the head's `VERSION` field and any additive fields that a format-changing branch introduces. It also hashes the stash through `Stash::first_party_digest()`, which omits the same additive fields from stashed modules.

When a pull request adds a new snapshot field that must not affect unmodded first-party equivalence (for example, cell IDs, mod input bits, or mod component sections):

1. Document the field in the list comment on `Snapshot::first_party_hash()` in `crates/sim/src/snapshot.rs`.
2. Omit only that field in `encode_head_first_party`, `encode_entities_first_party`, `encode_tail_first_party`, or `Stash::first_party_digest`.
3. Name every field added to the omitted list in the pull request description so reviewers can verify that no first-party gameplay field was excluded.

To see which systems of the tick the corpus runs, replay it on a build
with coverage. Only `sim` and the `kjk` binary need the instrumentation,
so the dependencies come from a copy of the build seed and are not built
again:

```bash
cp -c -R ~/Library/Caches/kjk-seed/target /tmp/target-cov   # on Linux: cp -R --reflink=auto
eval "$(cargo llvm-cov show-env --sh --release)"
export CARGO_TARGET_DIR=/tmp/target-cov CARGO_LLVM_COV_TARGET_DIR=/tmp/target-cov \
  CARGO_LLVM_COV_BUILD_DIR=/tmp/target-cov __CARGO_LLVM_COV_RUSTC_WRAPPER_CRATE_NAMES=sim,kjk
cargo clean -p sim --release && cargo build --release -p launcher --bin kjk
LLVM_PROFILE_FILE="/tmp/prof/k-%p-%m.profraw" cargo xtask replay-corpus check \
  --from <dir> --kjk /tmp/target-cov/release/kjk
```

Then merge the profiles with `llvm-profdata merge` and read each system's
regions with `llvm-cov export`. A system counts as run when a region after
its early returns ran at least once. On 2026-12-05 the instrumented build
took 7 minutes, and its check took 18 minutes against 10 for the release
build. The check then replayed one recording at a time.
