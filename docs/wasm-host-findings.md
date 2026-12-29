# WASM host findings

This document records how much time WASM mods add to the sim's step, on this
Mac and on the three CI runners. It answers the question of whether a
first-party subsystem should ever move into a WASM guest. It also describes
the fuel limits that the host places on mods, and what they were measured
with. The host itself is described in `docs/WASM.md`.

Every number in this document says where it was measured. "This Mac" means
the developer's Apple M4 Pro, where the numbers were measured by hand for
this version of the document. "Linux runner", "Windows runner" and "macOS runner" mean the
GitHub runners of the workflow `wasm-determinism`, which measured the same
test on commit `7276a71a7`.

## The answer to the 5% rule

The owner decided that the base game stays native. One question remained.
A first-party subsystem may move into a guest only if the guest adds less
than 5% to the step time at 160 characters on every runner.

The answer is still no. No first-party code moves into a guest, and this
pull request moves none. There are three reasons.

1. The first-party code that a status hook would replace cannot be written
   as a status hook. That code is `combat::effects::settle`. It frees the
   slot of a faction change that ended, ends Fury, and sets the character's
   Force state to the highest state that still runs. A status hook only
   sees the effects that still run. It cannot free a slot, and it cannot
   write a character's faction, Fury or Force state. The measured guest is
   therefore not a port of `settle`. It is the test guest `tally`, which
   adds the step's milliseconds to one number of each effect. That is
   nearly no work, so the measured time is the least that any status guest
   adds.
2. In the measured scene the guest stays under 5%, but that scene is slow.
   With the batched status hook, the guest adds between 2.2% and 3.5% at 160
   characters on the four machines. The scene with no hooks takes 1,154 µs
   per step on this Mac, because its 160 characters stand 0.5 m apart and
   collide all the time. The step that `kjk sim rates` measures with 160
   characters takes 69.4 µs on this Mac. The guest adds 40.8 µs to a step
   on this Mac. Against the lighter step, that would be 59%.
3. Most of the 40.8 µs is the hook site's own work, which a native hook
   also does. The native hook adds 23.6 µs on this Mac. The guest adds 17.2
   µs more than the native hook. Against the lighter step, 17.2 µs is 25%.

The rule as the owner wrote it compares with the measured scene, and by
that comparison the guest now passes on every machine. The answer stays no
because no guest can do what `settle` does, and because the passing
percentage comes from a slow scene. On this Mac the guest took between 6
and 17 µs longer than the native hook for 160 effects. That is between 9%
and 25% of a light step.

## What changed since the first measurement

The first measurement of this pull request found that the guest added
between 8.5% and 13.2% at 160 characters, which is between 112 and 311 µs
in a step. Those numbers were too high for three reasons.

- The host called the status hook once for each effect. A step with 160
  effects made 160 guest calls. Pull request 2A.2c made the status hook
  take a whole step's effects at once, and pull request 2A.3a made the host
  pass up to 85 effects in one guest call. A step with 160 effects now
  makes 2 guest calls.
- The host read the clock twice and added to a shared counter on every
  guest call. That counter fed a warning when a mod's calls took longer
  than 500 µs in one step. This pull request removes the counter, the clock
  readings and the warning. The step-time measurement reads the clock only
  around whole steps. (A later version measures the calls of each mod again,
  because the console command `mods costs` shows them.)
- The measurement timed each step together with the snapshot made after
  it. It now times the step alone. The snapshots that the inputs and the
  rewind need are made outside the timed part.

The old numbers are kept in the history of this file. They should not be
compared with the numbers below.

## What was measured

Two scenes were measured, each with 40 and with 160 characters. Each scene
was stepped in three cases. The first case has no hooks. The second has a
native hook, which is Rust code compiled into the game. The third has the
same hook as a WASM guest.

- **The status scene.** The four players and their creatures stand on the
  proving ground. The creatures are neutral and do not fight. Every
  character has one lasting effect that changes nothing. The status hook
  runs once in each step with one entry for each character. The guest is
  the test guest `crates/wasm_host/guests/tally`. For every entry it adds
  the step's milliseconds to the effect's third number. The native hook is
  a closure that does the same thing.
- **The fight scene.** The scene is the same, except that the creatures are
  hostile Jedi who attack the four players with lightsabers. The players
  cannot die. The hook is Sith Bleed's damage hook. The guest is the mod's
  own module from `samples/mods/sith-bleed/wasm`, and the native hook is the
  copy in `crates/approved_tests`. Every character's lasting effect has Sith
  Bleed's power row, so every lightsaber hit deals 10% more damage.
- **The KOTOR 2 scene.** On this Mac only, `kjk sim rates --sith-bleed 7`
  times the Sith Bleed probes' lightsaber fight against a guard on Telos
  (`202tel`), with the mod loaded from its profile. This scene needs game
  data, so the runners cannot run it.

The scenes are built in `crates/sim_probes/src/timing.rs`. The test
`crates/approved_tests/tests/wasm/phase2a3_wasm_timing.rs` runs them. It checks
that the hook ran, and that the native hook and the guest end with the same
hash. It never fails on a time.

## Method

- Each run builds a new world and sets the case's hooks.
- Each run first steps 1 second of sim time without timing it, as
  `kjk sim rates` does. This keeps the world's first ticks out of the
  measurement.
- Each run then times 10 seconds of sim time at 125 Hz, which is 1,250
  ticks. The clock is read before and after each step and nowhere else.
  The time of a step is the time of `SimWorld::advance_only`, which steps
  the world and makes no snapshot.
- In the status scene and the fight scene, each tick's input comes from the
  tick's number, so no snapshot is made during the run. In the KOTOR 2
  scene the input aims at the target, so a snapshot is made before each
  step, outside the timed part.
- Each scene is run 7 times. The order of the three cases is reversed in
  every second run, so that no case always runs first or last.
- Each table shows the median of the 7 runs. The step time is the mean time
  of one step in a run.
- The hook's calls are counted in one more run of the native hook. The
  timed cases do not count anything, so the native case does no more work
  than its hook.
- After its timed steps, each run restores the snapshot of 50 ticks before
  the end and steps those 50 ticks again as a prediction. That rewind is
  timed too.
- The workflow `wasm-determinism` runs the test with `KJK_WASM_TIMING` set.
  The step is marked `continue-on-error`, so a slow runner never fails a
  run. The tables are written to the job's summary.
- Every build is the `release` profile.

## The machines

| Machine | Processor | System |
|---|---|---|
| This Mac | Apple M4 Pro, 12 cores, 24 GB | macOS 26.6.2 |
| Linux runner | GitHub `ubuntu-latest`, 4 virtual cores | Ubuntu 26.04 |
| Windows runner | GitHub `windows-latest`, 4 virtual cores | Windows Server 2025 |
| macOS runner | GitHub `macos-latest`, 3 virtual Apple cores | macOS 26 |

## The status scene

The time added is compared with the case with no hooks. A step with 40
characters passes 40 entries to the status hook, in one guest call. A step
with 160 characters passes 160 entries, in two guest calls.

| Machine | Characters | No hooks (µs) | Native hook (µs) | WASM hook (µs) | WASM added | WASM added (µs) | WASM minus native (µs) |
|---|---|---|---|---|---|---|---|
| This Mac | 40 | 207.4 | 218.2 | 223.1 | +7.5% | 15.7 | 4.9 |
| This Mac | 160 | 1154.0 | 1177.6 | 1194.8 | +3.5% | 40.8 | 17.2 |
| Linux runner | 40 | 211.6 | 218.8 | 219.5 | +3.7% | 7.9 | 0.7 |
| Linux runner | 160 | 1164.9 | 1184.9 | 1190.4 | +2.2% | 25.5 | 5.5 |
| Windows runner | 40 | 263.2 | 269.0 | 276.5 | +5.0% | 13.3 | 7.5 |
| Windows runner | 160 | 1426.5 | 1462.8 | 1472.8 | +3.2% | 46.3 | 10.0 |
| macOS runner | 40 | 596.3 | 498.5 | 497.6 | -16.6% | -98.7 | -0.9 |
| macOS runner | 160 | 2133.8 | 2145.2 | 2195.8 | +2.9% | 62.0 | 50.6 |

At 160 characters the guest adds between 25.5 and 62.0 µs to a step on the
four machines. The native hook adds between 11.4 and 36.3 µs. The
difference is the hook site's own work: it lists each character's effects,
sorts them and adds each character's change to its points. The site does
that work for a native hook too, so it is not time that WASM adds.

This Mac ran the status scene four times. The guest added 4.6%, 3.3%, 3.2%
and 3.5% at 160 characters. The guest's time minus the native hook's time
was 15.7, 9.7, 6.3 and 17.2 µs. The table shows the fourth run. During the
first run another session was building on the machine, and during the
fourth run the machine's load was lowest. The micro-benchmark of pull
request 2A.3a times the two guest calls alone, and it found 2.3 to 2.5 µs
for 160 entries on this Mac. The rest of the 6 to 17 µs is the difference
between two medians of a 1,154 µs step, so it is partly noise.

On the macOS runner at 40 characters, both hooks were 16% faster than no
hooks. A hook cannot make a step faster, so that row measured the runner's
own noise.

## The fight scene

| Machine | Characters | No hooks (µs) | Native hook (µs) | WASM hook (µs) | WASM added |
|---|---|---|---|---|---|
| This Mac | 40 | 367.8 | 370.3 | 373.9 | +1.7% |
| This Mac | 160 | 2524.4 | 2547.2 | 2545.0 | +0.8% |
| Linux runner | 40 | 424.1 | 422.7 | 421.1 | -0.7% |
| Linux runner | 160 | 2806.2 | 2804.1 | 2790.8 | -0.6% |
| Windows runner | 40 | 520.0 | 513.4 | 513.5 | -1.2% |
| Windows runner | 160 | 3325.4 | 3342.9 | 3356.9 | +0.9% |
| macOS runner | 40 | 661.0 | 669.6 | 681.2 | +3.1% |
| macOS runner | 160 | 4870.2 | 4949.6 | 5031.3 | +3.3% |

The damage hook runs only when something deals damage, which in this scene
is a lightsaber hit. It ran 0.01 times in a step with 40 characters and
0.09 times in a step with 160 characters. At that rate the guest adds no
time that the measurement can tell apart from noise. The native hook and
the guest differ by less than 2% on every machine.

## The KOTOR 2 scene

This scene ran on this Mac only. It has 19 characters. The damage hook ran
52 times in 2,125 steps, which is 0.024 times in a step.

| Case | Step (µs) | Added | Rewind of 50 ticks (µs) | Added |
|---|---|---|---|---|
| No hooks | 97.7 | +0.0% | 2202 | +0.0% |
| Native Sith Bleed damage hook | 97.6 | -0.0% | 2203 | +0.0% |
| WASM Sith Bleed damage hook | 97.6 | -0.1% | 2198 | -0.2% |

The first measurement found 134.6 µs for a step of this scene with no
hooks. The difference is the snapshot, which that measurement timed with
each step.

## Rewinds

A rewind steps its ticks as predictions. Four of the five hook sites do not
run in a prediction.

- The status and damage hooks do not run, because `world::harm::hurt` and
  `world::objects` return at once in a prediction.
- The power hook does not run, because `scripts::scripts` runs only on the
  authority.
- The enemy tactic hook does not run, because `minds::think` runs only on
  the authority.

The lightsaber move hook does run in a prediction. It runs in
`move_actors` and in `sabers::sabers`, and neither runs only on the
authority. A client's rewind therefore runs a mod's lightsaber move hook
again for every tick it steps again. The first version of this document
said that a rewind runs no hook, which was wrong for that hook.

The status and fight scenes register no lightsaber move hook. Their rewinds
therefore ran no hook. Every rewind time is within 3% of the case with no
hooks on this Mac. On the runners, some rewinds differ by 5% to 14% in
either direction, which is noise, since the same hooks did not run. A
rewind of 50 ticks takes 41.2 ms in the status scene at 160 characters on
this Mac, with or without hooks. That time comes from the scene and not
from the mods.

The third test in `phase2a3_wasm_timing` (`saber_move_hook_rewind_time`)
measures a lightsaber move hook in the fight scene and in its 50-tick
rewind, using `doubler`'s `kjk_eval_move` and an identical native Rust
closure. On this Mac (median of 7 release runs at 125 Hz, 1,250 timed ticks
and a 50-tick rewind), the hook ran 531 times across 1,375 authority steps
and 6 times across the 50 rewind ticks at 40 characters. At 160 characters
it ran 2,424 times across 1,375 authority steps and 24 times across the 50
rewind ticks. The native hook and the WASM guest ended with the same
snapshot hash at both sizes.

| Characters | Case | Step (µs) | Rewind of 50 ticks (µs) | Rewind added |
|---|---|---|---|---|
| 40 | No hooks | 441.8 | 13914 | +0.0% |
| 40 | Native hook | 431.7 | 15904 | +14.3% |
| 40 | WASM hook | 408.3 | 15472 | +11.2% |
| 160 | No hooks | 2659.1 | 91441 | +0.0% |
| 160 | Native hook | 2507.0 | 96398 | +5.4% |
| 160 | WASM hook | 2665.6 | 95029 | +3.9% |

Both the native hook and the WASM hook shorten swing times in that scene, so
the fighters start slightly more swings during the rewind than with no
hooks. The WASM guest adds no measurable overhead over the native hook in
the 50-tick rewind.

## Step time with no mod

The removal of the per-call clock and the earlier changes of this pull
request do not touch the step when no mod is loaded. `kjk --mute --headless
sim rates --hz 125 --entities 40,160` ran 6 times on this Mac for this
branch and for the branch below it (`9ce68f12d`), alternating between the
two. The table shows the median of the 6 mean step times.

| Characters | Branch below (µs) | This branch (µs) | Change |
|---|---|---|---|
| 40 | 48.25 | 48.2 | -0.1% |
| 160 | 69.5 | 69.4 | -0.1% |

## The players' build

This comparison was measured once, on an earlier commit of this pull
request (`861830aee`). It was not repeated, because this pull request's
later changes do not touch the step when no mod is loaded.

The `dist` profile is the build that players download. It uses full
link-time optimisation. Pull requests 2A.1 and 2A.2 measured steps up to
2.4% slower in the `release` profile. This comparison shows whether players
see any of that.

The base is `main` at the start of the Phase 2A stack (`ae5f01323`). The tip
was this branch at `861830aee`. Each binary ran `kjk --mute sim rates --hz
125 --entities 40,160` 7 times on this Mac, alternating between the base
and the tip. No mod was loaded. The table shows the median of the 7 mean
step times.

| Profile | Characters | Base (µs) | Tip (µs) | Change |
|---|---|---|---|---|
| `dist` | 40 | 41.8 | 41.5 | -0.7% |
| `dist` | 160 | 65.2 | 64.3 | -1.4% |
| `release` | 40 | 48.9 | 50.8 | +3.9% |
| `release` | 160 | 70.9 | 72.4 | +2.1% |

In the `dist` profile the tip is as fast as the base. The differences are
smaller than the spread between runs, which is about 2 µs at 40 characters
and 4 µs at 160 characters. Players therefore see no slowdown from Phase 2A
when no mod is loaded. In the `release` profile the tip was 2% to 4%
slower, as pull requests 2A.1 and 2A.2 measured.

`cargo xtask dist` builds without the `probes` feature, and `kjk sim rates`
needs it. Both `dist` binaries were therefore built with `cargo build
--profile dist -p launcher --no-default-features`. The base had the
`probes` feature, and the tip had `probes` and `wasm-mods`. Steam was off
in both.

## The fuel limits for mods

Fuel counts WebAssembly instructions, so it stops a call at the same
instruction on every computer. When this document was first written, only
one limit existed. Each call could use 1,000,000 units (`CALL_FUEL`), and
nothing limited the calls of a step together. A guest that loops forever ran
out of fuel after about 45 µs on a Mac.

Mods can do far more now. They have systems, tables, trades, functions for
vehicles and rules for star systems. Many of these calls ask the host for
something, and the host needs time to answer. This time did not count as
fuel at first. A tick in which all mods used all of their fuel could then
take up to 2.6 ms, and a tick lasts 8 ms.

Two things changed because of this.

1. The answers of the host cost fuel as well. Reading a row of a table, a
   vehicle or a sensor contact has a price, and so does each call of a
   function. The prices are in `mod_abi` (`FUEL_CALL`, `FUEL_READ`,
   `FUEL_CRAFT` and others).
2. All mods together have limits for a step. The table in
   [`modding-sdk/tier3-spec.md`](modding-sdk/tier3-spec.md), section
   "Limits of all mods together", lists them.

### What a unit of fuel costs

The goal is that one unit of fuel takes about the same time, whatever the
mod does with it. This was measured on a Ryzen 5 3600 with Windows and a
`release` build. The last column shows a step in which the systems use
1,000,000 units for this kind of work. That was their limit when this was
measured. The goal of the design is at most 0.4 ms for all systems in a step.

| Kind of work | Time for a unit (ns) | A full step (ms) |
|---|---|---|
| Calls that do nothing | 0.298 | 0.30 |
| A loop that calculates | 0.078 | 0.08 |
| Scans of 64 rows of a table | 0.286 | 0.29 |
| Reads of one row | 0.194 | 0.19 |
| Changes of one row | 0.183 | 0.18 |
| Reads of a stored value | 0.258 | 0.26 |
| Changes of a stored value | 0.272 | 0.27 |
| Reads of a purse | 0.217 | 0.22 |
| Reads of the goods of a store | 0.221 | 0.22 |
| Reads of the place of a character | 0.185 | 0.18 |
| Requests, such as a trade | 0.172 | 0.17 |

A second run on the same computer was 10% to 40% slower. Its slowest row was
0.39 ms, which is still within the goal.

Scripts in Rhai count operations, and the host turns them into fuel. All
event functions together have 400,000 units in a step.

| Kind of work in a script | Time for a unit (ns) | A full step (ms) |
|---|---|---|
| Calls that do nothing | 0.253 | 0.10 |
| A loop that calculates | 0.145 | 0.06 |
| Reads of stored values | 0.281 | 0.11 |

A call that does nothing takes 3.3 µs in a module and 7.3 µs in a script. In
a module most of that time puts the 64 KiB of its memory back to the start,
because a module may not remember anything between two calls.

### Six real mods

The same computer measured the sample mods in `samples/mods`. The fuel is the
mean of a call.

| Mod | What was called | Calls | Fuel for a call | Time for a call (µs) | Time for a unit (ns) |
|---|---|---|---|---|---|
| `dynamic-economy` | prices of 20 places | 120 | 82,616 | 55.0 | 0.666 |
| `bounty-prices` | its service | 801 | 12,136 | 6.6 | 0.545 |
| `bounty-board` | its script | 801 | 200,737 | 28.0 | 0.140 |
| `podracer` | a handling model | 36,001 | 18,659 | 6.6 | 0.354 |
| `cloak` | a part of a ship | 302 | 12,073 | 8.4 | 0.693 |
| `customs` | a scanner of a ship | 62 | 21,084 | 39.2 | 1.857 |

`customs` was called only 62 times, and the first of its reads gathers all
ships of the cell. Its number is therefore the least certain one.

The limit for the systems of all mods in a step follows from this table. It is
520,000 units (`sim_core::systems::MOST_FUEL_OF_TICK`). The slowest of the
first five mods needs 0.693 ns for a unit, so a step in which the systems use
everything takes 0.36 ms. `customs` does not count for this limit, because it
has no system. Its function only runs when somebody uses the scanner.

This is enough for 50 ordinary mods. A mod should use less than half of each
limit. A system with the cadence `hz1` then makes at most 8 calls in a second,
and each call uses at most 125,000 units and the 9,000 units that every call
costs. 50 such systems use 428,800 units in a step on average. Systems that
run more often have to do less in each call, or fewer mods can have them.

These two commands measure the five mods again and compare each one with the
goal:

```sh
cargo run --release -p session --features probes --example interop -- FOLDER fuel
cargo run --release -p vehicle_probes --features mods --example mods -- FOLDER fuel
```

FOLDER has the built modules. The workflow `wasm-determinism` shows how to
build them. A command passes when a full step takes at most 0.4 ms for each
mod. The times depend on the computer, so the workflow does not run this.

The design asks for this measurement on an x86 computer, on an ARM computer
and on a weak PC. Only the x86 computer was measured.

### Fifty mods in one battle

One check loads 50 mods at once and lets 72 ships fight for 20 s
(`kjk sim probes`, group "mod vehicles", check "fifty mods in a battle").
Some of the mods change the same records. The others run scripts, react to
hits, change the rules for sensors, add parts with a function, or have a
system. Six mods have a system, and three of these run 25 times a second. A
call of a system reads 30 ships and looks closely at one of them. This is less
than half of the fuel of a call. The check fails when a system is late.

The check "fifty systems in a battle" gives all 50 mods a system that runs 25
times a second. A step does not have room for that. The check fails when the
systems use more than their limit, when a call goes wrong because it was late,
or when one system gets many more calls than another one.

The results below were measured before the limit for systems went down from
1,000,000 to 520,000 units. At that time, each system read everything about
all ships and used almost all of its fuel.

- The 50 mods have 50 files with 54 records. 96 conflicts were found, and
  each of them names both mods.
- No limit was exceeded, no event was lost and no mod went wrong.
- A second run of the same battle had the same hash.
- The table shows the time that the functions of all 50 mods took in a step,
  in three runs on the Ryzen 5 3600.

| Run | Mean (ms) | Slowest 1% (ms) | A whole step with the mods (ms) | A whole step without mods (ms) |
|---|---|---|---|---|
| 1 | 0.416 | 0.760 | 1.92 | 0.94 |
| 2 | 0.471 | 0.935 | not noted | not noted |
| 3 | 0.434 | 0.892 | 2.10 | 0.97 |

The mean is a little above the goal of 0.4 ms, and the slowest steps need
twice as much. The systems are only one of five groups of functions here, and
each group has its own limit. When all groups use all of their fuel in the
same step, that step takes more than 0.4 ms.

The mods asked for much more than the limits allowed. The systems ended one of
their periods too late 250 times. In the 2,500 steps, 1.25 million turns of
parts, looks of sensors and questions about hits were left out. The game went
on without them, as the guide for modders says.

### Fifty mods with factions and characters

A second check loads 50 mods that all change the same faction
(`kjk sim probes --only "fifty mods"`). 20 of them have only records, 10 have a
script too, and 20 have a module. Each module works for every character of an
area with 46 characters. In each of 20 rounds, the 20 modules ask for a move of
the same two characters.

- The 50 mods have 100 records. 95 conflicts were found, and each of them
  names both mods.
- In each round one mod got the two characters. The other 380 requests were
  refused, and each mod was told so.
- No event was lost and no mod went wrong.
- The modules used at most 849,678 fuel in one tick. The limit is 1,300,000.
- The function for characters ran 247 to 303 times for a mod. 664,516 turns were
  left out because of the limit for a tick.
- A second run ended with the same hash.

The same battle needed 0.969 ms in a step at first. The host then gathered the
ships again for each mod that asked for them. Now it gathers them once for all
mods.

## Replaying a recording made with a mod

`kjk sim replay` builds the recording's level, checks it, and then plays
the recording. A mod changes the level's data, so a recording made with a
mod fails the check of the level's data in a level built without the mod.
The check of the mod profile now comes first, so the refusal names the two
profiles' digests and says to replay with the profile the recording was
made with.

The three checks are in one place, `Recording::check_level`. It checks the
mod profile, then the level's data (`LevelId::check`), then the stance
sets. `kjk sim replay`, `kjk sim view --replay`, the reports' replays, the
game's replay and `Recording::play_checked` all use it. Before this change,
`kjk sim replay` without `KJK_REPLAY_STAGE` checked the level's data while
it built the level, so a modded recording was refused for its data before
the profile was ever checked.

The approved test `phase2a3_mod_profiles` checks that a level whose data
and profile both differ from the recording's is refused for its profile.
The Sith Bleed probe `replay_profile` checks that a recording of the
modded scene replays with its profile and is refused without it. A replay
by hand of a modded recording through `kjk sim replay --profile` was not
repeated after this change.

## Limits of the measurement

- The runners are shared virtual machines, and their times move by 10% or
  more between runs. Each runner ran the measurement once, on one commit.
- The macOS runner was the noisiest. Its row at 40 characters in the status
  scene shows both hooks 16% faster than no hooks.
- The scenes are built in code, because the runners have no game data. Their
  creatures run no scripts. The status scene's 160 creatures stand 0.5 m
  apart, which makes its step about 17 times as long as the step of `kjk
  sim rates` with 160 characters. The same hook therefore adds a much
  smaller percentage in this scene than in a light one.
- The status guest does almost nothing. A guest that did the work of
  `settle` would take longer.
- The fight scene's damage hook ran too rarely to measure. Each hit makes
  one guest call.
- The guest's own cost is a difference between two medians. The
  micro-benchmark of pull request 2A.3a measures the guest calls alone.
- The light step of `kjk sim rates` was measured on this Mac only.
- The `dist` comparison ran only on this Mac, on an earlier commit.

## Open work

- **A status hook that can express `settle`.** It would need to see effects
  that ended, free slots, and write a character's faction, Fury and Force
  state. It is needed before the 5% question can be asked again for that
  code.
- **The `wasm-power` template for `kjk mod new`.** Pull request 2A.3b left
  it out.
- **`kjk mod test --verify-determinism`.** Pull request 2A.3b left it out.
  It would check that a mod's hooks make the sim step alike on every run.
- **Verified locally on this Mac.** Two headless processes (`kjk host
  --headless --profile` and `kjk join --headless --profile`) joined over
  UDP on `127.0.0.1` in KOTOR 2's `202tel` with both `sith-bleed` (WASM)
  and `form-zero` (mod lightsaber style) loaded, exchanged live snapshots,
  and refused a guest with altered `.wasm` bytes with `GameData` naming
  `["profile", "wasm"]`. `kjk mod build` built cleanly from folders outside
  the repository with an absolute path to `mod_abi`, a standalone vendored
  copy of `mod_abi`, and a `git` dependency, producing the same 491-byte
  module in all three modes. The lightsaber move hook was timed in a
  50-tick rewind (above), and `kjk sim probes --only "sith bleed"` ran all
  five hooks as WASM on KOTOR 2 `202tel` data with native hash parity.
- **Not yet verified.** Two-machine co-op across different operating
  systems, and live co-op binding of a mod lightsaber style on a machine
  with Movie Duels skeletons installed (this Mac has no Movie Duels
  skeletons).
