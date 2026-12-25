# Handover of the space, vehicles and ships work

**Date:** 2026-12-25
**Branch:** `m5-space-vehicles-ships`
**Started from:** commit `6506c0ae` of `feat/m5-world-streaming` (pull request #1358)
**Design:** "Space, vehicles and ships in kjk", the document that the owner accepted on 2026-12-18. The numbers of sections and phases on this page are from it. The document is not in the repository.

This page is for the team that goes on with the work. It says what is built, what is missing, what to do first, and how to run the checks.

## The state in short

- Phases 0 to 7 of the roadmap are built in the simulation, apart from the gaps that are listed below. So are the modding phases A and B.
- Phase 8, the server, is about half done. Universes are saved into a database while the game runs, and ships can jump, land and take off between two servers. The connections of the players do not move to the other server yet, and there is no server program.
- The modding phases C to F have not been started.
- Much of the work can be seen only in the simulation and in the checks. The section "What works in the real game" says what a player can do today.
- The branch has not been merged with `main`. No pull request is open for it.

## Do these things first

### 1. Merge the streaming work, and then `main`

Pull request #1358 was closed on 2026-12-25, because its changes went into `main` with #1381. This branch still has the older state of that work.

A direct merge of `main` gives about 120 conflicts, because #1381 is one new commit. Merging in two steps gives far fewer:

1. Merge commit `fd9a246a`, the last one of `feat/m5-world-streaming`. It has 24 conflicts. The hard ones are in `crates/universe_host/src/host.rs`, `crates/net/src/session/`, `crates/sim/src/universe*.rs` and `crates/sim/src/interest.rs`.
2. Merge `main`. Most of #1381 is there already after the first step. The two differ in 57 files, and `git diff fd9a246a origin/main` shows how.

The number of cells that run at once changed in #1357, from 3 to at most 16. The checks of this branch use their own limits, but the game's limit has to be looked at again.

### 2. Run the gate

See "What was checked and what was not" for what is still open. The approved tests have not been run in full since phase 0.

### 3. Look at the format changes

`bumps/m5-space-vehicles-ships.toml` describes the changes of the snapshot, save and replay formats. No `VERSION` number and no `bumps/SIM_HASH` was edited by hand. `PROTOCOL_VERSION` is 26, and `main` can have used that number for something else.

## What is built

| Phase | State | What is missing |
|---|---|---|
| 0. Foundations | Built | The component kinds `character`, `craft` and `object`. A part of the session rules of section 6.1. Some code that a host needs is still in crates that draw. |
| First slice | The proof passes in the simulation. | Walking through a ship on the screen. The drawing times of section 7 were not measured. |
| 1. Ground vehicles | Built | Hands and feet that hold on to the vehicle, protection for closed seats, and the shadow under a vehicle. |
| 2. Mounts and more ground vehicles | Built | Nothing that is known. |
| 3. Universe catalogue | Built | Nothing that is known. |
| 4a. Flight | Built | Cells in open space in the game itself. |
| 4b. Docking and walking aboard | Built in the simulation | Windows and walking aboard on the screen. |
| 4c. Weapons and damage | Built | Tow lines, so experiment E8 ran without them. |
| 4d. Parts and power | Built, with a vehicle editor in Studio | Nobody has looked at the booster on the screen. There is no sample ship with an interior. |
| 4e. AI fights | Built | The end of the turret fight and the change to the next area were not seen in the game. E9 needs an ARM computer. |
| 5. Crews and travel | All four proofs pass in the simulation. E16 passes with 10,000 handoffs. | The game does not turn travel on. |
| 6. The universe at scale | Built. E15 passes with 2,000 fights per matchup. | Two time limits are missed (see "Measured times"). |
| 7. Mod capabilities | Built, with the capabilities `kjk.vehicle@1`, `kjk.space@1` and `kjk.view_vehicle@1` | The scanner display and the space objects were not looked at in the game. |
| 8. Server authority | About half | See "Phase 8". |
| Modding A and B | Built | See "Open points of the modding phases A and B". |
| Modding C to F | Not started | Factions, interactions between characters, mod screens and custom animations. |

The new crates are `vehicle_api`, `vehicle_handling`, `vehicle_ai`, `vehicle_builtin`, `vehicle_probes`, `game_vehicles`, `space_api`, `space_core`, `space_builtin`, `space_kotor`, `space_lab` and `record_types`.

The documents of the work are these:

- [`VEHICLES.md`](../../VEHICLES.md) describes vehicles, ships, parts, fights and crews. It ends with a list of what is not built.
- [`STAR-SYSTEMS.md`](../../STAR-SYSTEMS.md) describes star systems, travel, trade and traffic. It ends with such a list too.
- [`NET.md`](../../NET.md) describes several universes of one server and how a universe is saved while it runs.
- [`WASM.md`](../../WASM.md) and [`modding-sdk/tier3-spec.md`](../../modding-sdk/tier3-spec.md) describe the functions for WASM modules.
- [`modding-sdk/campaign.md`](../../modding-sdk/campaign.md) describes tables, trades and prices for mods.
- [`modding-sdk/vehicle-scripts.md`](../../modding-sdk/vehicle-scripts.md) describes vehicles in KOTOR's own scripts.

## What works in the real game

A player can do these things in the game played alone:

- call vehicles with the console command `vehicle`, and ride, drive and fly them,
- fly and fight in the space stage (`kjk play --stage space`), alone or with a squad,
- play a fight between ships in the place of KOTOR 1's turret fight.

These things work only in the simulation and in the sessions of the checks:

- jumps between star systems, landing, ramps, boarding and escape pods seen from the inside,
- traffic, markets and points of interest,
- walking through a ship.

The reason is that the game steps `SimWorld` directly and not a `Universe` when it is played alone. So `Universe::set_space_lives(true)` and `Universe::set_space_traffic(true)` cannot be turned on there yet. The streaming work in `main` may have changed this. It is the first thing to look at when these features should come into the game.

## Phase 8

### What is written

1. **Storage** (`crates/universe_host/src/storage.rs`). A universe is saved as rows, and a commit has all rows that changed. The trait `Database` is for the database of a project. `Files` is a complete implementation in a folder.
2. **Keeper** (`crates/universe_host/src/keeper.rs`). It writes the universe on a thread of its own while the game goes on.
3. **Journeys to another universe** (`crates/sim/src/universe_travel.rs`, `universe_landing.rs` and `universe_handoff.rs`). `Universe::set_elsewhere` says which places other universes have. A ship on the way to such a place is listed in `UniverseView::departing`.
4. **Seats that are kept** (`Server::reserve` and `Server::tokens` in `crates/net/src/session/server.rs`).

`docs/NET.md` describes how these parts work.

### What comes next

The steps below are a plan. Nothing of them is written.

**Step 1. Move the players' connections.**

- Add `Refusal::Moved { to }` in `crates/net/src/wire.rs`. A server sends it to a player whose ship is on another server. `to` is the address of that server.
- Add `Server::send_away(seat, address)`. It closes the connection with this answer. It also remembers the player's token for 60 seconds, so a player who lost the packet gets the same answer after joining again.
- The client then joins the new address with the same token. In the game this belongs into `crates/game/src/net_join.rs`. `CellClient` in `crates/net/src/session/cells_client.rs` only notes that it was disconnected, and has to read the reason first.
- The old server passes the tokens of the crew along with the ship. They have to be in the same file as the ship, because the other process removes files that have no ship beside them (`Handoffs::sweep`).

**Step 2. Let the host carry out the handoffs.** `UniverseHost` has to use `UniverseView::departing`. These rules came out of the design:

- The old server keeps the players connected until the new one has answered that it takes the ship. A ship that is turned down then comes back to players who are still there.
- The new server has to choose the seats. `Universe::arrival_of` knows only which seats have a character. A seat can also be taken by a connected player whose ship is still on the way, and only the `Server` knows that.
- No copy for the database may be made between the moment when a ship leaves the old universe and the moment when it is stored. A crash in between would lose the ship.
- The store should be used on a thread of its own, because a write can take many milliseconds. The changes of the universe belong on the worker thread between two ticks, as `UniverseStepCmd::RebaseFrame` does it. They then get into the recording as `RecordedCellLifecycle::HandOff` and `TakeIn`.
- After each commit the host calls `Handoffs::saved` with `Entry::handoffs`.

**Step 3. A directory of the processes.** Each process needs to know which one runs a universe and where its players connect. The plan is one small program that has the directory, the ships on the way and the database, with which the other processes talk over TCP.

- A process rents a universe for about 5 seconds and renews that each second. When it stops, another process takes the universe over.
- The directory only gives addresses. That only one process writes a universe is guaranteed by `Database::claim`. A process that cannot reach the directory can therefore go on.
- The program also gives the common clock. `Universe::take_in` refuses a ship that left at a later tick than the one that the new universe has come to.

**Step 4. The program `kjk-server`.** It runs without a window. `crates/game/src/host_cells.rs` shows how a game implements the trait `Cells`, but it lies in a crate that draws. A server also needs a way to give a new player a character, because `Universe::of_server` begins without any. Today all characters come from the level or with a ship.

**Step 5. Replay of a single cell.** Recordings of a server have to be cut into parts between two commits. `UniverseRecording::replay_single_cell_isolated` stops at crossings and moved origins today.

The proof of the phase is 64 players in 2 star systems on 2 processes with ARM Linux, with a crewed ship that crosses between them. It also needs experiment E19, a run of 7 days.

## How to run the checks

The checks need no game files. They run without the game's window.

```sh
# The checks of vehicles and space. Names of groups are optional.
cargo run --release -p vehicle_probes --example vehicles -- travel "two universes"

# Ships that go between servers that stop again and again. The word at the end uses a database.
cargo run --release -p vehicle_probes --example handoffs -- 10000 database

# The times of a battle with 300 ships for 60 seconds.
cargo run --release -p vehicle_probes --example battle -- 300 60

# Whole sessions of a host with several cells and its players.
cargo run --release -p universe_host --features probes --example sessions
```

The checks of mods need the modules of the samples first. The step "Events, services, campaigns and vehicles of mods" of `.github/workflows/wasm-determinism.yml` has the commands that build them and that run the two examples:

```sh
cargo run --release -p session --features probes --example interop -- FOLDER
cargo run --release -p vehicle_probes --features mods --example mods -- FOLDER
```

`kjk sim probes --only "travel,landing"` runs the same groups in a build with the feature `probes`. A run of all groups at once panicked on this computer because `BakedLightMeshes` was missing. It did the same on the branch that this work started from.

## What was checked and what was not

@@CHECKED@@

### Never tried

- The game drawing the contacts of a guest, the scanner display of `customs`, the camera of a mod and the objects in space.
- Keys of a mod for a seat, and a KOTOR mod with `kjk_vehicles` scripts, in the real game.
- `kjk mod build` and `kjk mod check` for the samples `customs`, `podracer`, `cloak` and `salvage`.
- `kjk mod fight`, `reloadvehicles` and the console command `mods costs`.
- KOTOR 2's fight in `421dxn`, and what happens after the last fighter in KOTOR 1's `m12ab`.
- A real joystick.
- macOS. The changed workflows never ran on GitHub.
- The proofs "KOTOR's recordings stay identical" and "no measurable change in step time without mods" of the modding phases A and B.

## Measured times

All times are from a Ryzen 5 3600 with other programs running. The targets in the design are for an M4 Pro.

| What | Result | Target |
|---|---|---|
| Tick of a battle with 64 ships, mean and slowest 1% | 1.42 and 2.64 ms | none for the whole tick |
| The same with 300 ships | 5.08 and 6.98 ms | 4 and 7 ms on one ARM core (E9) |
| The same with 500 ships | 9.93 and 17.04 ms | none for the whole tick |
| 50 mods in a battle with 72 ships, mean and slowest 1% | about 0.44 and 0.86 ms | 0.4 ms |
| Asking 5,000 fleets for their places | 0.34 to 0.44 ms | 0.15 ms (missed) |
| 30 days without a player, 5,000 fleets | about 13 s | about 5 s (missed) |
| Copy of a universe for the database | at most 0.10 ms | 0.5 ms |

The battles were measured with an ordinary release build and not with the profile `dist`, and before the newest changes.

## Known faults and limits

- A server that stops at once loses what happened since its last commit. That is up to a quarter of a second after an important event and up to 30 seconds otherwise.
- A thing that a crew dropped between a save and the next handoff can be lost after a crash.
- The secret tokens of the players are in the database in readable form.
- The traffic of AI ships is simulated in every universe for itself.
- A ship whose handoff is never carried out waits in hyperspace. `Universe::interrupt_travel` ends that.
- Companions and the things of the party do not go along to another universe.
- The numbers of the quick fights were set with the same matchups that E15 compares. A matchup that was not used for this has not been tried. Fights with ships that have no record `duel` can be up to 30 points off.
- Some corrections of a passenger are larger than 25 cm when many packets are lost in a row.
- E23 passes alone, but not while a second game draws on the same computer.
- A handling model in WASM costs 0.9 to 2.6 µs more for each vehicle and tick than a built-in one.

## Open points of the modding phases A and B

- A condition of a conversation that a mod answers was not tried in the real game.
- `kjk save inspect` does not show the tables of mods.
- The names of creatures in `mods.made` stay when a creature dies.

## Changes in files that this work does not own

These are small changes that the code needed to compile:

- `crates/approved_tests/tests/approved.rs` has one more line for the new field `mod_names`.
- `crates/approved_tests/tests/suite/phase2a1_stages.rs` has one more line for the new stage `story.mod_systems`.
- `crates/approved_tests/tests/suite/phase3_ui_data_bus.rs` has two more lines for the new field `channel`.

Some lists still need entries:

- `data/rules/not-rules.txt` needs the constants that are not rules. `cargo xtask rulebook` lists them.
- `data/sim-area-edges.json` needs the area `vehicles`. The approved test `sim_area_edges` prints the numbers.
