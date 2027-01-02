# The experiments E1 to E23

The design of space, vehicles and ships has 23 experiments. Each one answers a question that
decides how something is built. This page has a command and a pass rule for each of them, and it
says what the experiment needs and what came out of it so far.

A command ends with an error when its rule is not kept, unless its entry says otherwise. All
commands run from the root of the repository. `kjk` is the program that this command builds:

```sh
cargo build --release -p launcher --features probes
```

Times depend on the computer and on what else runs there. Close other programs before an
experiment that measures times. "CI" is the set of checks that GitHub runs for a change.

E22 is about ships that players build out of modules. The design leaves these ships for later, so
E22 has no entry here.

| Experiment | Question | State |
|---|---|---|
| [E1](#e1-bandwidth) | How many bytes does a battle send to a player? | passed |
| [E2](#e2-moving-airlock) | Can a character walk through the airlock of a ship that turns? | passed on x86-64 Windows and Linux |
| [E3](#e3-prediction-with-two-cells) | How long does a correction take for a pilot? | the first run missed the limit |
| [E4](#e4-parallel-cells) | Are cells faster side by side, with the same result? | the check with battles was not run |
| [E5](#e5-double-spending) | Can two cells spend the same money? | passed |
| [E6](#e6-id-exhaustion) | Can a number be given out twice? | no long run is written down |
| [E7](#e7-integer-positions) | Are positions exact far away from the origin? | passed |
| [E8](#e8-origin-change-in-a-fight) | Does a fight stay the same when the origin moves? | passed without tow lines, not run with them |
| [E9](#e9-300-ships-on-a-small-server) | Can a small server run a battle of 300 ships? | not run on ARM |
| [E10](#e10-snapshot-time) | How long does a snapshot with many entities take? | missed the limit |
| [E11](#e11-real-fuel-speed) | How long may all mods work in a tick? | passed on x86-64 Windows, not run on ARM or on a weak PC |
| [E12](#e12-rendering-across-an-origin-change) | Does a player see that the origin moves? | passed with MSAA, TAA and ray-traced light, not run with FSR and DLSS |
| [E13](#e13-light-in-a-moving-cabin) | Does the light in a cabin follow the ship? | passed |
| [E14](#e14-depth-and-distance) | Can a cockpit and a planet be in one picture? | passed with MSAA and TAA |
| [E15](#e15-quick-fights) | Do quick fights end like full ones? | passed |
| [E16](#e16-server-crash) | Is something lost when a server stops at a bad moment? | passed |
| [E17](#e17-old-generator) | Does an old save keep its generated systems? | passed |
| [E18](#e18-many-mods) | Do fifty mods work together? | passed |
| [E19](#e19-long-run) | Does a server stay as it is for a week? | not run |
| [E20](#e20-bad-connection) | Can people with a bad connection play? | passed |
| [E21](#e21-hostile-client) | What can a client reach with lies? | no long run is written down |
| [E23](#e23-six-players-in-six-places) | Can one computer run six places and draw one? | passed alone, failed while a second game drew |

## E1 Bandwidth

Many ships fight, and the real encoder sends them to one player with shots, events and lost
packets.

```sh
kjk net crafts --ships 64,300 --loss 5% --seconds 60
```

- Pass rule: a player gets at most 100 KB in a second with 64 ships, and at most 150 KB with 300.
- It needs nothing else. The ships of this command are made up. They have the data of real ones,
  but they fly by simple rules.

## E2 Moving airlock

A character walks through an airlock 1,000 times while the ship turns at 110 degrees per second
and flies at 10, 300 and 3,000 m/s.

```sh
cargo run --release -p sim_probes --example airlock
cargo run --release -p space_lab
```

- Pass rule: the character is never moved by more than 1 mm, and the last line with the digest is
  the same on every platform.
- It needs a computer for each platform. The workflow `sim-determinism` runs `space_lab` on Linux
  with x86-64, on Linux with ARM, on macOS and on Windows, and compares the digests.

## E3 Prediction with two cells

The client of a pilot corrects its prediction again and again while a second cell with the inside
of the ship is active.

```sh
kjk net pilot SPACE.kjkr INTERIOR.kjkr --ping 250 --count 300
```

- Pass rule: on a weak PC a correction takes less than 2 ms in the middle, and less than 4 ms for
  the slowest 1%. The command multiplies its own times by 4 to get those of a weak PC.
- It needs two recordings of modules with creatures. Each headless run of `kjk play` writes one as
  `inputs.kjkr` into its run folder ([`RUN.md`](RUN.md)).

## E4 Parallel cells

Couriers fight in 2, 4, 8, 16, 32 and 64 cells. One universe steps its cells one after the other,
and a second universe steps the same cells side by side.

```sh
cargo run --release -p vehicle_probes --example parallel -- 100000 40
cargo run --release -p vehicle_probes --example alone -- 10
```

- Pass rule: both universes have the same hash after every 50 ticks, and 8 cells are at least 3
  times faster side by side.
- It needs a computer with at least 8 processors. With fewer the command checks only the hashes.
  The second number is how many ships fight in each cell. For a quick look use 2,000 ticks.
- The ignored test `many_cells_step_side_by_side` does the same with modules of the games. It
  prints the times and has no rule for them.
- The program `alone` measures the game that needs the most cells. Up to 64 players are in 64 ships
  far from each other, and each player walks about in the room of their ship. In its second part the
  campaign has 1,000 variables and 60 items for each player, and somebody gets credits in every
  second tick. In its third part an area with 20 people runs for each player too. A tick has to take
  less than 8 ms. The number after `--` says for how many seconds each game is measured.

## E5 Double spending

Two cells buy, sell, trade and craft with the same money at random for a million ticks.

```sh
cargo test --release -p approved_tests --test m4_regressions -- --ignored --nocapture a_million_ticks_of_deals_add_up
```

- Pass rule: the sum of all money and items is always right.
- It needs nothing else. CI runs short forms of it.
- The ignored test `many_deals_of_two_groups_and_of_the_world_add_up` does the same for a project
  whose credits, items and experience belong to the group or to the world. It lets two cells trade
  with the things of the world for 200,000 ticks. After that it lets three cells trade with the
  things of two groups for 200,000 ticks, and the players change their group at random. It compares
  every purse and every pack with its own list after each tick. On 31 December 2026 this took 35
  minutes on a rented computer, and all sums were right. The world had 237,686 deals, 34,152 refused
  ones and 64,712 ticks that were done a second time. The groups had 213,544 deals, 116,159 refused
  ones and 50,081 ticks that were done a second time.
- On 29 December 2026 a million ticks took 31 minutes on a computer with Windows. There were 1,191,616
  deals. 167,879 more were refused, and 325,361 ticks were done a second time because two cells had
  changed the same thing.

## E6 Id exhaustion

Cells are activated and stored ten million times, a billion shots are fired, and a campaign uses
up its last numbers.

```sh
cargo test --release -p approved_tests --test m4_regressions -- --include-ignored --nocapture no_id_is_given_out_twice_in_ten_million_returns a_billion_shots_have_different_ids a_universe_goes_on_without_ids
```

- Pass rule: no number is given out twice, and a universe without numbers says so and goes on.
- It needs nothing else. CI runs only the third test.

## E7 Integer positions

Ships dock at 0.01 to 0.5 m/s and chase each other at 3,000 m/s, near the origin and far away from
it.

```sh
cargo run --release -p space_lab
```

- Pass rule: the speed is wrong by less than 1% at every distance.
- It needs nothing else, and CI runs it.

## E8 Origin change in a fight

The origin of a cell moves again and again while ships fire guns and missiles at each other. One
ship is docked, one player sees the others late, and one ship has a wreck in tow.

```sh
cargo run --release -p vehicle_probes --example vehicles -- missiles
```

- Pass rule: the check "a move of the origin changes nothing in a whole fight" passes. The same
  shots and missiles hit the same ships as in a fight without the moves.
- The check "a move of the origin changes nothing on a line" of the group `tow lines` looks at a line
  alone.
- It needs nothing else, and CI runs it.

## E9 300 ships on a small server

300 couriers with AI pilots fight for a minute. A tick has all stages of the vehicles, the AI, the
snapshot and its hash.

```sh
taskset -c 0 cargo run --release -p vehicle_probes --example battle -- 300 60 rule
```

- Pass rule: a tick takes less than 4 ms on average, and the slowest 1% take less than 7 ms.
- It needs a server with an ARM processor and Linux. `taskset -c 0` gives the program one core.
  Without the word `rule` the command only prints the times.
- On a Ryzen 5 3600 with other programs running and 64 ships at full detail it took 5.08 ms on
  average and 6.98 ms for the slowest 1%.
- 300 ships have full detail, as the rule `vehicles.detail.crafts` says. With the word `few` in front
  of `rule` only 64 have it.
- On one core of an Intel Core i5-6500 with nothing else running, a tick took 3.93 ms on average and
  4.93 ms for the slowest 1% with 300 ships at full detail. With 64 at full detail it took 3.73 ms and
  4.64 ms.
- The design planned 64 for co-op. The rule is 300 there too, because simple ships save the host's
  computer only 0.2 ms in a tick. They also save its connection little. In [E1](#e1-bandwidth) all
  300 ships fire single shots, and these are 8 of the 79 KB that a player gets in a second.

## E10 Snapshot time

A snapshot with 100, 500, 1,000 and 5,000 entities is built, encoded and restored.

```sh
kjk net snapshot-time RECORDING.kjkr
```

- Pass rule: all steps together take less than 1 ms with 1,000 entities.
- It needs a recording of a module with creatures, as E3 does.
- It missed the limit. The design therefore plans with 200 creatures in a cell.

## E11 Real fuel speed

Real mods use all of the fuel that the mods of a game have in one tick.

```sh
cargo run --release -p session --features probes --example interop -- GUESTS fuel
cargo run --release -p vehicle_probes --features mods --example mods -- GUESTS fuel
```

- Pass rule: all mods together take less than 0.4 ms in a tick.
- It needs the folder `GUESTS` with the built modules of the samples.
  [`wasm-host-findings.md`](wasm-host-findings.md) has the commands that build them. The
  experiment also needs an ARM computer and a weak PC. It ran only on x86-64.
- On 29 December 2026 the commands measured five mods on a computer with Windows. A tick in which
  one of them uses the whole fuel would take between 0.03 ms and 0.33 ms.

## E12 Rendering across an origin change

The camera flies backwards for 4 seconds in front of 64 ships and a planet, and two ships with engine
trails fly in the picture. The render origin moves by about 290 m on the way. The same film is made two more
times with an origin that stays, and each frame is compared with the same frame of these films.

```sh
kjk space-pictures --only origin
kjk sim probes --only "ship sounds"
```

- Pass rule: no picture has a flash or a ghost, and no sound jumps. The command counts how many pixels
  differ in a frame. These may be 1.5 times as many as without a move of the origin, and 0.1% of the
  picture more.
- It films with MSAA, TAA, FSR, DLSS and ray-traced light. `--look taa` films with only one of them. A
  kind that the computer does not have is left out, and the command says so. When no kind is left, the
  command ends with an error.
- It needs a graphics card, and DLSS needs one of NVIDIA. The three films take about 1.2 GB on the disk
  and are deleted afterwards.
- Frame generation is not part of it, because the game makes these frames only in a window. Somebody has
  to look at it.
- On 29 December 2026 the largest difference in a frame was 0.000% of the pixels with MSAA, 0.035% with
  TAA and 0.022% with ray-traced light. Two films without a move of the origin differ by 0.031% with TAA.
  The program had no FSR and no DLSS. The first runs found two faults that are corrected now. The
  smoothing of edges forgot the last frame at each move, and there were no planets in the sky.
- `KJK_ORIGIN_FOLLOWS_M=300` makes the origin of any run follow the camera at 300 m instead of 4 km.

## E13 Light in a moving cabin

A ship near a star has ray-traced light, and the camera is in its cockpit. The nose of the ship goes up
by 50 degrees and stops.

```sh
kjk space-pictures --only cabin
```

- Pass rule: the light settles in less than 0.5 seconds and does not flicker. The light has settled when
  at most 0.5% of the pixels differ from the last frames of the film. After that at most 0.05% of the
  pixels may blink in a frame. A pixel blinks when it differs from the frame before and from the frame
  after in the same direction.
- It needs a graphics card that can trace rays.
- On 29 December 2026 the light had settled in the first frame after the ship stopped. After that at most
  0.001% of the pixels blinked in a frame. The turn itself changed 33% of the picture.

## E14 Depth and distance

One picture has a cockpit, a station 5 km away and a planet 20,000 km away. The ship turns by a hundredth
of a degree in each frame for three seconds. The names of the ships are hidden.

```sh
kjk space-pictures --only depth
```

- Pass rule: no two surfaces flicker where they are close to each other. At most 0.05% of the pixels may
  blink in a frame, as in E13. The picture `depth-blinks` has a white dot for each pixel that did.
- It needs a graphics card.

## E15 Quick fights

Ships fight 2,000 full fights for each matchup and 2,000 quick ones, as fleets do far away from
all players.

```sh
cargo run --release -p vehicle_probes --example matchups -- 2000 8
```

- Pass rule: each side wins as often in both ways, with a difference of at most 5 points in a
  hundred.
- It needs nothing else. The second number is how many processors it uses.
- The largest difference was 2.4 points.

## E16 Server crash

Ships fly between two universes while a process stops at a random moment again and again.

```sh
cargo run --release -p vehicle_probes --example handoffs -- 10000 database
```

- Pass rule: after 10,000 arrivals each ship, each item and all credits are there exactly once.
- It needs nothing else. The word `database` lets it use the files of a real server.
- [`SERVER.md`](SERVER.md) has the example `endurance`, which kills real processes.

## E17 Old generator

A game is saved in a generated star system. A newer program loads it and has another version of
the generator.

```sh
cargo run --release -p vehicle_probes --example vehicles -- "generated systems"
```

- Pass rule: the check "an old save in a newer program" passes. The ship is in the same system as
  before, and a ship of a new game finds other systems.
- It needs nothing else, and CI runs it.

## E18 Many mods

Fifty mods change the same ships, add parts to the same lists and send each other events.

```sh
cargo run --release -p session --features probes --example interop -- GUESTS
cargo run --release -p vehicle_probes --features mods --example mods -- GUESTS fifty
```

- Pass rule: each conflict between two mods is named, and no system of an ordinary mod is late.
  The mods of the check that work as long as they can have to wait for the others.
- It needs the folder `GUESTS`, as E11 does. CI runs both commands.

## E19 Long run

Twelve players walk, fly between two universes and pay each other for seven days. Nothing is
killed.

```sh
cargo run --release -p kjk_server --features probes --example endurance -- steady 604800 12 1
```

- Pass rule: all processes run until the end, and no player is away for more than 90 seconds. All
  recordings of the server replay with the same hashes. At the end each ship and each character is
  there exactly once, and nobody's credits came from nowhere or are gone. The memory of each
  process stays level.
- The memory is level when its middle value in the last quarter of the run is at most 5% and 16
  MiB above that of the second quarter. A run of less than an hour does not judge the memory.
- It needs a computer that can run for seven days. The first number is the time in seconds.

## E20 Bad connection

Four players with a round trip of 250 ms, 30 ms of jitter and 8% lost packets fight in a module and
on board a ship that flies.

```sh
kjk net cells --only bad_link --minutes 10
cargo run --release -p vehicle_probes --example vehicles -- "vehicle crew" "a raid" "six pilots"
```

The second command needs no game. In "vehicle crew" two players fly, dock at a station, walk aboard,
load a saved game and fight with 250 ms of delay. In "a raid" two players board the ship of two
others. In "six pilots" six players fly in one star system. Each of these checks fails when a step
does not happen in time, for example because a player was removed from the game. It also fails when
the world of a player's game differs from the world of the host, or when the recording does not
repeat every tick.

- Pass rule: nobody is removed from the game, and no correction without a cause in the fight is 25
  cm or more. A client cannot know that a blow will hit its character. Corrections after a blow may
  therefore be as large as in the form with one cell, and there may be a quarter more of them. The
  craft of a pilot is corrected by more than 25 cm in fewer than 1% of the frames.
- It needs nothing else. CI plays short sessions of the same kind.
- On 29 December 2026 all 10 checks passed in 12 minutes of play on a computer with Windows. In the
  fights 18.8% of the corrections were over 25 cm, against 16.1% in the form with one cell. The
  largest one was 2.89 m. The craft was corrected by more than 25 cm in 41 of 90,555 frames.

## E21 Hostile client

One of two players sends random and delayed messages, false reports and impossible controls. Each
seed is another session.

```sh
kjk net cells --only hostile_cells --seed 1..200
```

- Pass rule: no session stops, the hostile player gets nothing that an honest one could not get,
  and is told of nothing that is hidden. All recordings replay to the same hashes.
- It needs nothing else. CI plays the first three seeds for a short time.

The second part has three ships in open space. Each of the two players flies one of them, and the
third one is too far away for the sensors of both. The host sends the players only the ships that
their sensors have found, as a server does unless its setting `hide_unknown_ships` is off
([`SERVER.md`](SERVER.md)).

```sh
cargo run --release -p vehicle_probes --example vehicles -- "a hostile client in space"
```

- Pass rule: the same as above. The hostile player is also never told of the third ship, and the
  honest player still sits in the first ship at the end.

## E23 Six players in six places

One computer steps six modules with 40 living characters each, for six players. In the second part
it also draws one of the places.

```sh
kjk net places --characters 40 --seconds 30
kjk net places --characters 40 --seconds 60 --at-real-speed
kjk bench --scenes undercity --seconds 20
```

- Pass rule: the slowest 1% of the ticks take less than 8 ms in both runs of `kjk net places`. For
  the second part start the second and the third command at the same time. The third command prints
  the frame rate and has no rule of its own. It has to be the frame rate that single player has as
  its target on this computer.
- It needs KOTOR 1 and a graphics card. The design also wants it on a computer of the Standard
  tier, and nobody has done that.

## Targets for time and memory

The design also has targets for the time and the memory that vehicles and space take. One program
measures those that no experiment above looks at.

```sh
cargo run --release -p vehicle_probes --example targets -- 10
```

- The number is for how many seconds each battle goes on. The program takes about a minute.
- It prints one line for each target, with the number that it measured and the limit. With the word
  `rule` after the number of seconds it ends with an error when a number is over its limit.
- The limits are for a computer of the class M4 Pro. On another computer the times say how far away
  that computer is from them.
- It was not run yet.

| What it measures | Limit |
|---|---|
| The work with 64 frames that follow ships, each with an airlock, in one tick | 0.05 ms |
| One tick of the slowest vehicle of kjk in its handling model | 2 microseconds |
| The memory of a courier without its parts | 1,024 bytes |
| The memory of one fitted part | 32 bytes |
| The memory of a catalogue with 1,000 systems that somebody wrote by hand | 8 MB |
| A tick of a battle of 64 ships, without its snapshot | 0.3 ms |
| A tick of a battle of 300 ships at full detail, without its snapshot | 1.5 ms |
| A tick of a battle of 300 ships with 64 at full detail, without its snapshot | 1.5 ms |
| A tick of a battle of 500 ships with 300 at full detail, without its snapshot | 2.4 ms |

A battle has the AI pilots, the sensors, the guns and everything else that a tick does. The design
planned 16 bytes for a fitted part. A part has a permanent number, and this number alone takes 8
bytes, so the limit is 32 bytes.
