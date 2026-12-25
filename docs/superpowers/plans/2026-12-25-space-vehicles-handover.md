# Handover of the space, vehicles and ships work

**Date:** 2026-12-25
**Branch:** `m5-space-vehicles-ships`
**Started from:** commit `6506c0ae` of `feat/m5-world-streaming` (pull request #1358)
**Merged with:** commit `a19c23c8` of `main`
**Design:** "Space, vehicles and ships in kjk", the document that the owner accepted on 2026-12-18. The numbers of sections and phases on this page are from it. The document is not in the repository.

This page is for the team that goes on with the work. It says what is built, what is missing, what to do first, and how to run the checks.

## The state in short

- Phases 0 to 7 of the roadmap are built in the simulation, apart from the gaps that are listed below. So are the modding phases A and B.
- Phase 8, the server, is about half done. Universes are saved into a database while the game runs, and ships can jump, land and take off between two servers. The connections of the players do not move to the other server yet, and there is no server program.
- The modding phases C to F have not been started.
- Much of the work can be seen only in the simulation and in the checks. The section "What works in the real game" says what a player can do today.
- The branch is merged with `main`, and its pull request is a draft.

## Do these things first

### 1. Check what the merge changed

The branch has been merged with `main` as of commit `a19c23c8`. That state has the streaming work (#1381), the mod manager (#1366) and Studio inside the mod manager (#1367). These parts of both sides had to be joined by hand, so they need a reviewer first:

- `crates/sim/src/universe.rs`, `universe_traveller.rs`, `universe_near.rs` and `universe_band.rs`. A character or a craft goes through a doorway with the code of `main`. That code now also moves crafts, the people in them, and cells that turn with a ship.
- `crates/net/src/session/client.rs` and `client/`, `spots.rs` and `doorways.rs`. The client calculates the places of other cells ahead of the host, also when a cell moves and turns with a ship.
- `crates/universe_host/src/host.rs`. The host saves a universe while it runs, and it uses the rule of `main` for which cells stay active.
- `crates/sim/src/universe_aboard.rs`, `universe_boarding.rs`, `universe_handoff.rs`, `universe_ramps.rs` and `Universe::number_new_parts`. In `main` a cell takes its snapshot right after its own step, when several cells are stepped at the same time. The steps of this branch that come later in the tick change cells again. Each of them therefore has to change a cell through `sim_mut()`, which discards that snapshot. A change through `peek()` leaves an outdated snapshot behind, and then the recording does not replay. New code that changes a cell after its step has to follow the same rule.
- `crates/record/src/engine.rs`. The capabilities `kjk.vehicle@1`, `kjk.space@1` and the six others are now in the same list as `game.k1@1` and `combat.classic@1`. No mod can provide an interface from this list.
- `crates/kjk/src/mod_templates.rs`. The eight templates of this branch (`vehicle`, `rover`, `mount`, `ship`, `planet`, `encounter`, `script` and `system`) are templates of the new `kjk mod new`. Each one has a lesson, and the tool `new` for AIs offers them too. The template `system` brings its built module along. It is the file `crates/kjk/templates/mod/system/system.wasm`, which has 4 KB. Build it again when the code of the template or `mod_abi` changes.

In recordings, `HandOff`, `TakeIn`, `TurnDown` and `InterruptTravel` have the codes 6 to 9, because `main` uses the code 5 for `RefuseModule`. Recordings that were made on this branch before the merge cannot be read any more.

### 2. Finish the checks

"What was checked and what was not" lists what is still open.

### 3. Look at the format changes

`bumps/m5-space-vehicles-ships.toml` describes the changes of the snapshot, save and replay formats. No `VERSION` number and no `bumps/SIM_HASH` was edited by hand. `PROTOCOL_VERSION` is 26, and it is 25 in `main`.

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

The reason is that the game steps `SimWorld` directly and not a `Universe` when it is played alone. So `Universe::set_space_lives(true)` and `Universe::set_space_traffic(true)` cannot be turned on there yet. The streaming work in `main` did not change this, because no game mode starts its host loop (`crates/game/src/host_cells.rs`) yet. It is the first thing to work on when these features should come into the game.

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

### After the merge with `main`

These checks ran on Windows, on the code of this branch after the merge.

| Check | Result |
|---|---|
| The approved tests, the six heavy ones included | 1,399 tests pass and 2 fail. The two are named in "Tests of `main` that do not work on Windows". |
| The 54 groups of vehicle and space checks | 326 checks pass and 1 fails. "What 5,000 fleets cost" misses its time limit (see "Measured times"). "30 days of war" also misses its limit while other programs use the processor, and passes alone. |
| The host sessions with several cells | All 54 pass. |
| The mod checks `interop` and `mods` | All 33 checks of `interop` and all 33 of `mods` pass. |
| The linter with the feature sets of CI | No errors, and no remarks about code of this branch. `third_party/wgpu-core` has one remark, and eight test files of the mod manager have 12 that appear only on Windows. |
| `cargo xtask rulebook` and `cargo xtask publish-check` | No rule without a reader, no unlisted constant, and no file that may not be published. |

The vehicle and space checks, the host sessions and the mod checks ran on `main` as of `37b0eb7f`. The four commits of `main` after that change the drawing, the patcher and tests, and not the simulation. The second fault below was also corrected after these checks.

The game itself was built from the final state and started twice for a few seconds. In the space stage, the character got into the courier and flew it at 97 m/s. In KOTOR 1's `danm14aa`, the character rode a speeder bike.

The approved tests found three faults in the behaviour of the game after the merge, which are corrected now:

- A client repeated a player's last command from before a pause or a film after the world went on. The host does not do that. The player's character was therefore drawn in a wrong place for a moment.
- Credits below zero were set to zero at a pazaak table, even when nobody placed a bet.
- A cell's anchor could not be moved into its own cell any more.

### Before the merge with `main`

These checks take long, and they were not repeated after the merge:

- Ships that go between two servers which stop again and again (E16) passed with 10,000 arrivals.
- The quick fights (E15) passed with 2,000 full fights for each matchup. The largest difference was 2.4 points.
- 50 mods at the same time (E18) took 0.42 to 0.47 ms on average, and all conflicts were named.
- A flight had the same 16 hashes on Windows, on Linux with x86-64 and on emulated Linux with ARM.
- The real game with mods reached both goals of its test.
- `kjk net probes` passed 265 checks, and `kjk gui probes` passed 295.

### Not checked after the merge

- Nobody played the game for longer than the two short runs above. Fights between ships, mounts and the ship fight in the place of KOTOR 1's turret fight were last seen in the game before the merge.
- The linter did not run with the feature `dlss`, because that needs NVIDIA's SDK. The job of CI with `--all-features` will show it.

### Never tried at all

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
| 30 days without a player, 5,000 fleets | 13 to 15 s | about 5 s (missed) |
| Copy of a universe for the database | at most 0.10 ms | 0.5 ms |

The battles were measured with an ordinary release build and not with the profile `dist`, and before the newest changes.

## Known faults and limits

- The landing pad of the space stage is drawn black. It was so before the merge as well.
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

The approved tests changed in these places. No test was removed, and no limit was made weaker. The team should look at the two changes that are more than a new name or a new empty field:

- `suite/phase2a1_stages.rs` lists the 13 new stages of vehicles, space and mods. Three of them (`input.vehicle_controls`, `decide.vehicle_pilots` and `combat.vehicle_weapons`) are also in `SYNCS_AFTER`.
- `suite/phase5_7_coop_ai_runtime.rs` builds an old snapshot out of a new one. It now leaves out the crafts, their shots, the axes of a pilot, the contacts and the data of campaigns.

The other changes follow new names and new fields of the simulation:

- `StagePlugin` is called `SimPlugin` now. This changes `src/lib.rs`, `m4_regressions/threads.rs` and `suite/phase2a1_stages.rs`.
- `RigidXform` is made with `RigidXform::by_mm`, because it also has a rotation. This changes `m4_regressions/bodies.rs` and `m4_regressions/origins.rs`.
- A snapshot, a universe's view, a record database, an interface message and a script context have new fields. This adds lines to `approved.rs`, `m4_regressions/campaign.rs`, `suite/optional_ja.rs`, `suite/phase1_record_db.rs`, `suite/phase1_save_remap.rs`, `suite/phase2b_components.rs`, `suite/phase3_ui_data_bus.rs` and `suite/phase5_9g_force_rules.rs`.
- `suite/phase4_interop_events.rs` expects `Some(Game::Kotor2)`, because an id of a mod's own record belongs to no game.
- `suite/phase4_net_mod_sync.rs` expects the protocol version 26.

These lists of the repository have new entries that need a decision or a look:

- `data/rules/not-rules.txt` has about 350 more constants, each with a reason. The team should decide which of them should become rules after all. Good candidates are `FIGHT_SPEED` in `universe_traffic.rs`, `MOST_SKIP_S` and `WAITS_FOR_OTHERS_MS` in `world/mod_campaign.rs`, and `UNSEEN_S` in `fight_groups.rs`.
- `data/sim-area-edges.json` has the area `vehicles`. The number of uses from `world_kotor` to `combat` rose from 42 to 43, because `world/scripts/own_character.rs` creates a guest's own character.
- `data/rules/not-places.txt` has 14 more entries for fields and types that look like places but do not move with a cell's origin.

## Tests of `main` that do not work on Windows

These three do not come from this branch, and it does not change them:

- `suite/mod_manager_m6_agent.rs` does not compile on Windows when the feature `rig` is on. It uses `shell_program`, and that function exists only on Unix.
- `mod_manager_m5_models::files_that_ask_for_too_much_are_refused` makes an empty file with a size of 900 GB. Windows reserves the whole size, so the test needs that much free space.
- `mod_precedence` fails in the case `workshop_subscriptions`. It fails in the same way on plain `main` on this computer.
