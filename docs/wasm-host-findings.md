# WASM host findings

This document records how much time WASM mods add to the sim's step, on this
Mac and on the three CI runners. It answers the question of whether a
first-party subsystem should ever move into a WASM guest. It also sets the
limits that the host places on a mod. The host itself is described in
`docs/WASM.md`.

## The answer to the 5% rule

The owner decided that the base game stays native. One question remained.
A first-party subsystem may move into a guest only if the guest adds less
than 5% to the step time at 160 characters on every runner.

The answer is no. A status hook that runs once for every character in every
step adds the following time at 160 characters, compared with the same scene
with no hooks.

| Machine | No hooks (µs) | WASM hook (µs) | Time added |
|---|---|---|---|
| This Mac (Apple M4 Pro) | 1178.0 | 1278.0 | +8.5% |
| Linux runner | 2191.4 | 2479.8 | +13.2% |
| Windows runner | 2483.9 | 2772.7 | +11.6% |
| macOS runner | 2639.7 | 2889.0 | +9.4% |

The guest adds more than 5% on every machine. The macOS runner was
measured three times, and the guest added 9.4%, 18.1% and 16.7%. The
section on limits explains why the macOS runner's numbers vary. No first-party code moves
into a guest, and this pull request moves none.

## What was measured

Two scenes were measured, each with 40 and with 160 characters. Each scene
was stepped in three cases. The first case has no hooks. The second has a
native hook, which is Rust code compiled into the game. The third has the
same hook as a WASM guest.

- **The status scene.** The four players and their creatures stand on the
  proving ground. The creatures are neutral and do not fight. Every
  character has one lasting effect that changes nothing. A status hook runs
  once for each character in each step. It adds the step's milliseconds to
  the effect's third number. The guest is the test guest
  `crates/wasm_host/guests/tally`. The native hook is a closure that does the
  same thing.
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

Each case was also timed for a rewind. A rewind restores the snapshot taken
50 ticks before the end of the run, and steps those 50 ticks again as a
prediction.

The scenes are built in `crates/sim/src/timing.rs`. The test
`crates/approved_tests/tests/phase2a3_wasm_timing.rs` runs them. It checks
that the hook ran, and that the native hook and the guest end with the same
hash. It never fails on a time.

## Method

- Every run steps 10 seconds of sim time at 125 Hz, which is 1,250 ticks.
- Each scene is run 7 times. The order of the three cases is reversed in
  every second run, so that no case always runs first or last.
- Each table shows the median of the 7 runs. The step time is the mean time
  of one step in a run. The rewind time is the time of the 50 ticks of the
  rewind.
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

The time added is compared with the case with no hooks. A status hook runs
40 times in a step with 40 characters and 160 times in a step with 160
characters.

| Machine | Characters | No hooks (µs) | Native hook (µs) | WASM hook (µs) | WASM added | Time of one guest call (µs) |
|---|---|---|---|---|---|---|
| This Mac | 40 | 218.3 | 220.7 | 251.5 | +15.2% | 0.77 |
| This Mac | 160 | 1178.0 | 1166.1 | 1278.0 | +8.5% | 0.70 |
| Linux runner | 40 | 429.1 | 431.4 | 504.6 | +17.6% | 1.83 |
| Linux runner | 160 | 2191.4 | 2192.9 | 2479.8 | +13.2% | 1.79 |
| Windows runner | 40 | 491.9 | 491.7 | 563.4 | +14.5% | 1.79 |
| Windows runner | 160 | 2483.9 | 2479.3 | 2772.7 | +11.6% | 1.83 |
| macOS runner | 40 | 401.7 | 386.3 | 530.4 | +32.0% | 3.60 |
| macOS runner | 160 | 2639.7 | 2577.8 | 2889.0 | +9.4% | 1.95 |

The time of one guest call is the WASM hook's step time minus the native
hook's step time, divided by the number of calls in a step. It includes the
reset of the guest's memory before each call (`docs/WASM.md`).

The native hook adds less than 1.5% on this Mac, on the Linux runner and on
the Windows runner. Some native rows are faster than the rows with no
hooks. That difference is noise between runs.

The macOS runner's rows come from the first of its three runs, the one in
which the native hook changed the step time by less than 3%. The two later
runs gave these numbers at 160 characters.

| Run | No hooks (µs) | Native hook (µs) | WASM hook (µs) | Native added | WASM added |
|---|---|---|---|---|---|
| Second | 2212.2 | 2628.9 | 2613.0 | +18.8% | +18.1% |
| Third | 2139.0 | 2424.2 | 2496.1 | +13.3% | +16.7% |

A native hook that adds a number cannot add 13% to 19% to a step. These two
runs therefore measured mostly the runner's own noise.

## The fight scene

| Machine | Characters | No hooks (µs) | Native hook (µs) | WASM hook (µs) | WASM added |
|---|---|---|---|---|---|
| This Mac | 40 | 392.6 | 393.5 | 392.8 | +0.0% |
| This Mac | 160 | 2467.2 | 2484.8 | 2471.4 | +0.2% |
| Linux runner | 40 | 792.0 | 790.8 | 791.3 | -0.1% |
| Linux runner | 160 | 4477.3 | 4469.7 | 4473.7 | -0.1% |
| Windows runner | 40 | 895.6 | 908.0 | 906.8 | +1.3% |
| Windows runner | 160 | 5068.4 | 5113.5 | 5109.9 | +0.8% |
| macOS runner | 40 | 982.8 | 1058.5 | 1062.0 | +8.1% |
| macOS runner | 160 | 6001.9 | 5924.5 | 5887.7 | -1.9% |

The damage hook runs only when something deals damage, which in this scene
is a lightsaber hit. It ran 0.02 times in a step
with 40 characters and 0.11 times in a step with 160 characters. At that
rate the guest adds no time that the measurement can tell apart from noise.
On the macOS runner at 40 characters the native hook and the guest both
show about 8%, which is the runner's noise. The macOS runner's fight rows
come from its third run, because the first run's fight test stopped on a
check that was later changed.

## The KOTOR 2 scene

This scene has 19 characters. The damage hook ran 336 times in 14,000 steps,
which is 0.024 times in a step.

| Case | Step (µs) | Added | Rewind of 50 ticks (µs) | Added |
|---|---|---|---|---|
| No hooks | 134.6 | +0.0% | 3911 | +0.0% |
| Native Sith Bleed damage hook | 133.5 | -0.8% | 4098 | +4.8% |
| WASM Sith Bleed damage hook | 133.8 | -0.6% | 3954 | +1.1% |

## Rewinds

A rewind's 50 ticks are predictions. A prediction never runs the code that
deals damage (`world::harm::hurt`), and the status and damage hooks run only
there. A rewind therefore runs no hook. Every rewind time in the runs is
within 5% of the case with no hooks, except where the runs were noisy. A
rewind of 50 ticks takes 42.8 ms at 160 characters on this Mac and 79.7 ms
on the Linux runner, with or without hooks. That time comes from the scene
and not from the mods.

## Whether the status hook needs one batched call per tick

The host calls a status hook once for each lasting effect in each step. One
call takes 0.7 µs on this Mac and between 1.8 and 2 µs on the runners.
Nearly all of that time is spent entering the guest and resetting its
memory, because the hook itself adds a number.

- For a mod, an unbatched hook is acceptable. Sith Bleed's bleed lasts 12
  seconds on one target, so its status hook would run once in a step. A
  mod that puts an effect on every one of 160 characters adds between 112
  and 287 µs to a step. That is under the step-time allowance below.
- For a first-party subsystem, the hook would need one batched call per
  tick. A batched call would pass every effect of the step to the guest at
  once. It would replace 160 calls with one. This was not built or measured,
  so its cost is not known. It is open work, and it is the first thing to
  build if the 5% question is asked again.

## The players' build

The `dist` profile is the build that players download. It uses full
link-time optimisation. Pull requests 2A.1 and 2A.2 measured steps up to
2.4% slower in the `release` profile. This comparison shows whether players
see any of that.

The base is `main` at the start of the Phase 2A stack (`ae5f01323`). The tip
is this branch. Each binary ran `kjk --mute sim rates --hz 125 --entities
40,160` 7 times, alternating between the base and the tip. No mod was
loaded. The table shows the median of the 7 mean step times.

| Profile | Characters | Base (µs) | Tip (µs) | Change |
|---|---|---|---|---|
| `dist` | 40 | 41.8 | 41.5 | -0.7% |
| `dist` | 160 | 65.2 | 64.3 | -1.4% |
| `release` | 40 | 48.9 | 50.8 | +3.9% |
| `release` | 160 | 70.9 | 72.4 | +2.1% |

In the `dist` profile the tip is as fast as the base. The differences are
smaller than the spread between runs, which is about 2 µs at 40 characters
and 4 µs at 160 characters. Players therefore see no slowdown from Phase 2A
when no mod is loaded. In the `release` profile the tip is 2% to 4% slower,
as pull requests 2A.1 and 2A.2 measured.

`cargo xtask dist` builds without the `probes` feature, and `kjk sim rates`
needs it. Both `dist` binaries were therefore built with `cargo build
--profile dist -p launcher --no-default-features`. The base had the
`probes` feature, and the tip had `probes` and `wasm-mods`. Steam was off
in both.

## The limits for mods

### Fuel for each call

The fuel for each call stays at 1,000,000 units (`CALL_FUEL`). The largest
call of the test guests uses 1,287 units, so a call has more than 700 times
the fuel it needs. A guest that loops forever runs out of fuel after about
45 µs on this Mac. That is about 60 calls' worth of ordinary work. A lower
limit would not make a looping mod much less harmful, and it would make a
mod that does real work more likely to run out. Fuel counts WebAssembly
instructions, so it stops a call at the same instruction on every peer.

### Time for each mod in each step

A mod's calls may take 500 µs in one step (`wasm_host::STEP_ALLOWANCE`).
The game measures the time with the machine's clock. When a mod's calls in
one step take longer, the game counts the step and prints this warning the
first time:

```text
The WASM mod <id> took <n> microseconds in one step, and a mod may take 500 microseconds in one step. The game may run slowly while this mod is loaded. Later steps over the limit are counted and not printed.
```

These are the reasons for 500 µs.

- A tick at 125 Hz is 8,000 µs long. 500 µs is 6.25% of it.
- The heaviest mod measured here, a status hook on all 160 characters, takes
  112 µs in a step on this Mac and 287 µs on the Linux runner. Both are under
  the limit, so an ordinary mod does not trigger the warning.
- About 11 calls that each run out of fuel take more than 500 µs. A mod that
  goes over the limit is therefore either broken or doing far more work than
  any mod measured here.

The warning changes nothing in the sim. The clock's readings go only into
the warning and the count. A hook's output, the sim's state and a
snapshot's hash never depend on them, so two peers on machines of
different speeds still step alike. A peer on a slow machine may print the
warning when a peer on a fast machine does not.

The two numbers are constants in `crates/wasm_host`. They are not in the
rule book (`data/rules/*.toml`) and not in `data/rules/not-rules.txt`. The
`rulebook` test scans only the crates that hold game rules, and
`wasm_host` is not one of them. Neither number changes how the game plays.

## Replaying a recording made with a mod

`kjk sim replay --profile` was checked by hand with a recording made under
the Sith Bleed profile. The Sith Bleed probes write the recording and the
profile when `KJK_SITH_BLEED_EXPORT` names a folder. The recording replays
with `KJK_REPLAY_STAGE=202tel KJK_REPLAY_HOSTILE=guard`, which builds the
probes' level.

- With the profile it was made with, the recording ends with the hash it
  recorded.
- With no profile, and with a profile in which the mod is turned off, the
  replay is refused at tick 0. The message names both profiles' digests and
  says to replay with the profile the recording was made with.

The replay used to check the level's data before the profile. A mod changes
the level's data too, so the refusal said only that the data differed. The
profile is now checked first, so the message names the profile.

## Limits of the measurement

- The runners are shared virtual machines. Their times move by 10% or more
  between runs of the same commit. The status scene's guest added 16.4% at
  160 characters on the Linux runner in one run and 13.2% in another. The
  macOS runner was the noisiest, as its section shows. The answer to the 5%
  rule holds in every run, because the guest never added less than 8.5%
  in any run on any machine.
- The time of one guest call on the macOS runner, 3.60 µs at 40
  characters and 1.95 µs at 160 characters, is less exact than on the other
  machines for the same reason.
- The scenes are built in code, because the runners have no game data. Their
  creatures run no scripts. In a real module the game's scripts make each
  step take longer, so the same hook adds a smaller percentage there.
- The fight scene's damage hook ran too rarely to measure. A fight with more
  hits would show more. Each hit makes one guest call, which takes about 1
  to 2 µs.
- The time of one guest call is a difference between two medians. It is
  close to the cost of one call, but it is not measured call by call.
- A batched status hook was not built, so its cost is an estimate.
- The `dist` comparison ran only on this Mac.

## Open work

- **One batched call per tick for status hooks.** It is needed before any
  first-party status system could move into a guest. See above.
- **The `wasm-power` template for `kjk mod new`.** Pull request 2A.3b left
  it out.
- **`kjk mod test --verify-determinism`.** Pull request 2A.3b left it out.
  It would check that a mod's hooks make the sim step alike on every run.
- **Not verified.** A real co-op join between two builds with a WASM mod,
  and `kjk mod build` outside the repository.
