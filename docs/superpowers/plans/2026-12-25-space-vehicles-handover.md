# Handover of the space, vehicles and ships work

**Date:** 2027-01-01
**Branch:** `m5-space-vehicles-ships`, pull request #1387
**Merged with:** commit `3469085d1` of `main`
**Design:** "Space, vehicles and ships in kjk", the document that the owner accepted on 2026-12-18 and changed on 2026-12-22. The numbers of sections, phases and experiments on this page are from it. The document is not in the repository.

This page is for the team that reviews the work and goes on with it. It says what is built, where the code differs from the design, what was checked, and what only the team can check.

## The state in short

- All phases of the design are built. These are the phases 0 to 8 and the modding phases A to F.
- The four sample projects of section 13 are built. They are in `samples/projects`.
- Every sentence of the design was compared with the code. The section "Where the code differs from the design" lists each difference with its reason.
- Section 14 of the design is not built, because the design leaves it for later. It has planet surfaces, asteroid fields to mine, ships and bases that players build, and free movement without gravity. The transition `seamless` and separate quests for each player are also for later, in the design's own words.
- Some proofs need computers or people that were not there. "What only the team can check" lists them.

## What only the team can check

1. **The checks of GitHub.** The changed workflows never ran there. `sim-determinism` now also runs on Windows. `wasm-determinism`, `ci` and `release` have new steps, and `release` runs the script `.github/scripts/older-mods.sh`, which nobody has run yet.
2. **Computers with an ARM processor.** The proof of phase 8 (`cargo run --release -p kjk_server --features probes --example proof`) and experiment E9 need Linux on ARM.
3. **Experiment E19.** A server has to run for 7 days. `docs/EXPERIMENTS.md` has the command.
4. **The graphics cards of the hardware tiers.** The drawing targets of section 7 are for the tiers Potato, Standard and High, and for an M4 Pro. `docs/VEHICLES.md`, "Drawing targets in space", has the commands.
5. **A real joystick and several real people in one session.** All sessions of the checks are played by programs.
6. **Sounds by ear, and generated frames in a film.** The checks compare only numbers.

## What to review first

The branch is large. These parts change code that other work uses too, so a reviewer should begin with them.

- **The steps of a universe.** `crates/sim/src/universe.rs` and the files `universe_*.rs`. A cell takes its snapshot right after its own step. The steps of this branch that come later in the tick change cells again. Each of them has to change a cell through `sim_mut()`, which discards that snapshot. A change through `peek()` leaves an outdated snapshot behind, and then the recording does not replay.
- **The number of cells and their speed.** All players of a game can be alone at different places, so the number of cells that can run at once follows from the number of seats (`sim::cells_for`). With 64 seats it is 257. `crates/sim/src/kept.rs` keeps queries from one tick to the next, `crates/sim/src/shared.rs` has maps that are copied only when one of their owners changes them, and `crates/sim/src/campaign_merge.rs` finds the changes of a cell on the thread that steps it. The program `alone` measures the result (`docs/EXPERIMENTS.md`, E4).
- **The game alone.** `crates/game/src/own_host.rs` and `server_port`. A stage in space and a campaign with flights run a `Universe` and its host inside the game program, also for one player.
- **The network.** `crates/net/src/codec`, `crates/net/src/session` and `crates/universe_host`. Far ships are sent as short rows, each player has a highest send rate, and a server can hide what the sensors of a player have not found.
- **The formats.** `bumps/m5-space-vehicles-ships.toml` describes the changes of the snapshot, save and replay formats. No `VERSION` number and no `bumps/SIM_HASH` was edited by hand. `PROTOCOL_VERSION` is 26, and it is 25 in `main`.
- **A fault of `main` that this branch corrects.** A world never forgot which components it had removed. It needed 16 more bytes for each of them, for as long as it ran. `SimWorld::advance` now clears that list in every step.

## What is built

| Phase | What there is |
|---|---|
| 0. Foundations | Cells that turn and move, whole millimetres with a small rest, gravity, a medium and forces for each cell, the kinds of components for characters, crafts and objects, and the rules of a session (`[session]` in `mod.toml`). |
| 1 and 2. Vehicles on the ground and mounts | Speeders, bikes, wheels, legs and creatures. Riders hold on with hands and feet, get on and off with a movement, and mounts follow the party into another area. Creatures have places for a saddle, a barding and saddlebags. |
| 3. Universe catalogue | Star systems of both games and of kjk, records for mods, and generated galaxies with markets, traffic and landing places. |
| 4. Ships | Six handling models, six assists, docking, walking aboard, rooms with furniture in the large ships, windows, guns, missiles, damage by parts, power, repair, tow lines, escape pods, and pieces of ships that break up. A dock port of a station can lead straight into an area of the game. A player sees the inside of a ship or a station through its open port, with the people there, and steps through without a loading screen. Players can board an enemy ship and take it over. Stations can have turrets with a crew. A player who left a pod there gets back into it with the key for seats. |
| 5. Crews and travel | Seats for a crew, orders, fast flights, jumps, landings in the areas of both games, a galaxy map from records, and flights in a campaign, during which the game also makes its autosaves. The Ebon Hawk, the Leviathan, the Harbinger and the Ravager have their areas of the games inside. Citadel Station, the mine of Peragus, Yavin Station and the Star Forge have a hull and a port that leads into one of their areas. |
| 6. The universe at scale | 5,000 groups of ships, trade, raids, points of interest, quick fights that nobody sees, and up to 30 days that pass while the game is off. |
| 7. Mods | Vehicles and space for records, scripts and WASM modules, with providers that a mod can replace. |
| 8. Server | `kjk-server` with several universes, one process for each, players who go from one process to another, a database, recordings and the areas of KOTOR. Doors and scripts there lead to the other areas, as in the game for one player. A server can load the mods that its settings name, and ships can land in generated star systems. |
| Modding A and B | Events, services, campaign tables, trades and prices. Credits, items and experience can belong to each player, to a group of players, to the party or to the whole world. |
| Modding C to F | Factions with fame, ranks, bounties, duels and wars, moves between characters, screens of mods, and animations of mods. |
| Drawing and sound | Planets with air and clouds, belts and rings, stars, sunlight that moves through a cabin, day and night at ports, and the sound styles Cinematic, Cockpit and Vacuum. |

The section "The crates" of `docs/VEHICLES.md` and the section "The crates" of `docs/STAR-SYSTEMS.md` list the new crates of vehicles and of space. These are the others:

- `faction_api` has the records of factions, and `faction_builtin` has the factions of both games as records.
- `kjk_anim` has the animations that mods add.
- `record_types` has the macros that make a record, its reader and its schema from one Rust type.
- `content_catalog` checks the records of the program and of all mods.
- `kjk_server` is the server program, and `server_port` has the ports that a server and the space stage run.

These documents describe the parts:

- [`VEHICLES.md`](../../VEHICLES.md) describes vehicles, ships, parts, fights and crews.
- [`STAR-SYSTEMS.md`](../../STAR-SYSTEMS.md) describes star systems, travel, trade and traffic.
- [`SERVER.md`](../../SERVER.md) describes the server program and its limits, and [`NET.md`](../../NET.md) describes the network.
- [`EXPERIMENTS.md`](../../EXPERIMENTS.md) has a command, a pass rule and the state of each experiment.
- [`modding-sdk/`](../../modding-sdk/README.md) is for people who make mods. `campaign.md`, `factions.md`, `interactions.md`, `screens.md`, `animations.md`, `event-log.md`, `tier2-spec.md`, `vehicle-scripts.md` and `native/README.md` are new.
- [`samples/projects/README.md`](../../../samples/projects/README.md) and [`samples/trials/README.md`](../../../samples/trials/README.md) say how to play the sample projects and how to try the sample mods in the game.

## What a player can try

```sh
kjk play --stage space              # a landing pad in open space with a courier
kjk play --stage rooms:freighter    # the rooms of a ship
kjk play --stage ship:harbinger     # a large ship from outside
kjk play --stage ship:citadel_station   # a station of KOTOR 2 from outside
kjk play --stage fleet:grand_ammar  # many ships at a planet
```

In a game of KOTOR or KOTOR 2, the console command `vehicle speeder_bike` calls a vehicle. A project that turns flights on (`flight = true` under `[space]` in `mod.toml`) lets the party fly from planet to planet with the Ebon Hawk.

## Where the code differs from the design

### Travel, universe, sessions and server

| Section | The design | The code, and why |
|---|---|---|
| 3 | The crate `vehicle_systems` has the parts, the power, the shields and the damage of vehicles. | There is no such crate. The rules are in `vehicle_api`, and the files `crates/sim/src/world/craft_*.rs` run them, because they need the characters and the world of the sim. |
| 3 | The crate `space_core` has the rules of sensors, detail and encounters. | It has the rules of the hyperdrive and of the market. The rules of sensors and detail are in `vehicle_api`, and those of encounters are in `space_api`. A mod can replace all of them, as the design says. |
| 4.2, 5.1 | A cell or a station can follow a rail (`FrameMotion::Rail`). | There is no such motion. Zones are cubes of 40 million km around bodies, and they move with the orbits of the catalogue. Nothing needs a rail. |
| 4.3 | A host has at most 16 active cells. | The number follows from the seats and is 257 for 64 players. With 16 cells, players who are alone at more places than that would have to wait at doors. |
| 4.3 | A cell of space gets another zone when ships fly far. | Only a fast flight or a jump gives another zone. |
| 4.3, 4.10 | A stored cell keeps only the crafts that are marked. | It keeps the whole state of all crafts, so nothing gets lost. Only the ships of the traffic become groups again. |
| 4.3 | Each kind of cell has a rule for time. | The project chooses with `[session] conversations` between `gather`, `stop_place` and `private`. Space and journeys never stop. |
| 4.3 | The number of characters at the full rate grows with the threads of the computer. | It is the rule `space.cells.most_lively`, which is 48 on every computer. A recording must have the same result on a computer with other threads. |
| 4.2 | An area can have a medium such as water. | The field `medium` of a site sets it for vehicles. Characters walk under water and in a vacuum as they do in air. They cannot swim, and they need no air. |
| 4.3, 27.4 | `StartNewModule` moves only the group of the caller in every project that is not KOTOR or TSL. | The project chooses with `[session] new_module` between `everybody`, `place` and `group`. The default is `everybody`, because a project can also be a mod of KOTOR with flights. |
| 4.6 | Arrivals wait when the processor has no time. | They wait when 300 ships are within 20 km. A recording could not repeat the time of a processor. |
| 4.6 | `Masked` has the field `min_ms`. | The field is called `least_ms`. |
| 4.7 | Groups of far ships have rows with a place. | A timetable gives the place when somebody asks. |
| 4.7 | A long absence is computed in steps of one length. | The steps are 1 s for the last hour, 60 s for the rest of the day, 600 s for the rest of the week and one hour before that. |
| 4.7 | 2,000 full fights are compared with quick fights in every test. | The results of the full fights are a table in `matchups.rs`, because the full fights take too long. The program `matchups` makes the table again. |
| 4.8, 4.10 | The private data of a player is the third section of the part of a cell. | The contacts of a player are a message of their own. The third section is reserved and empty. |
| 4.8, 8 | A ship that a player only sees is guessed for at most 100 ms. | It is guessed for up to 1.5 s, because far ships are in every twelfth packet. |
| 4.8, 8 | A correction is at most 25 cm on a poor connection. | This is so when single packets are lost. On some rides a correction is larger when two packets in a row are lost at 150 to 250 ms. A bike was over the limit on 11 of 96 rides, and the courier on 3 and 5 of 16. |
| 4.8, 27.2 | Ships that the sensors have not found are never sent. | They are sent while the player can see them or one of their shots without sensors, and when they could touch the player's ship within 1.5 seconds. Otherwise players would hit invisible ships. The section "Ships that the sensors have not found" of `docs/SERVER.md` has the whole list. |
| 8 | The final hash of the ship's run is pinned. | `sim-determinism` compares four computers with each other instead. A pinned hash would change with every change of the flight. |
| 26.3 | A tick with two cells that change the same global is done once. | It is done a second time. The header of `crates/sim/src/campaign_merge.rs` gives the reason. |

### Ships, people, drawing and sound

| Section | The design | The code, and why |
|---|---|---|
| 4.9 | The light in the air of a planet is computed in advance, and clouds are shells of their own. | The shader works out the light for each pixel, and the clouds are in the texture of the planet at their own height. No planet needs a table. |
| 4.9 | Very small objects become flat pictures and then points of light. | A far ship becomes a point of light directly. |
| 4.11 | A doorway has a component that a mod can set. | The component `shut_by` is on the ship and names the port, because a doorway is no entity. |
| 4.11, 5.8 | Rules of mods answer a request to dock or to scan. | Both are events, and a mod answers with a component or an order. |
| 5.1, 5.9 | TSL's remote droid gets an operator seat. | A new droid has one. TSL's own remote stays as it is, so that TSL plays as before. |
| 6, 7 | A game for one player and a server simulate 300 crafts of a cell at full detail, and co-op 64. | The rule `vehicles.detail.crafts` is 300 in every session. In a battle of 300 ships, simple detail for the others saves the host 0.2 ms in a tick and at most 8 KB a second for each player. |
| 5.6, 7 | A fitted part has at most 16 bytes. | It has about 32, because its permanent number alone has 8. |
| 5.7 | Interiors are detached when the frame test fails. | They are attached, as decision 7 says. |
| 5.8 | Shots and sensors use grids. | Ships are in a list that is sorted along one axis. |
| 5.8 | An AI pilot's delay reads an older place of the target from the `History` ring. | The pilot keeps what it saw at its last look. The delay is the same. |
| 5.8 | A mod adds data to each level of a contact. | A mod puts a component with `sync = "all_peers"` on the ship that was found. |
| 5.11 | The mount record has `creature = "<id>"`. | It has `creatures`, a list of `.utc` names, because the games' creatures have no record. |
| 12, decision 31 | Lag compensation goes back up to 1,000 ms. | The rule `sabers.lag.rewind_ms` starts at 400 and can be set up to 1,000. |

### Mods, factions and tools

| Section | The design | The code, and why |
|---|---|---|
| 9, Tier 1 | Orders are data records. | An order is one of six fixed words with a target or a place. A record would only repeat the word. |
| 18.1 | All mods together have 1,000,000 units of fuel in a tick. | They have 520,000, because experiment E11 measured 0.36 ms for that. |
| 18.4, 19.3 | The names `read_actor_lock`, `read_life_state`, `read_stealth_state` and `combat.killed`. | They are `read_actor_hold`, `read_actor_state` and `character.died`. |
| 22 | The times of the event bus, of `relation()` and of a screen. | The limits in the checks are four times those of the design, because the computers of CI are slow. |
| 23 | The garage sample has a screen in WASM. | The screen is a text file, and a Rhai script fills it. |
| 28, E20 | No correction of a fight on foot is 25 cm or more. | A blow can move a character by more than that, because a client cannot know that the blow will hit. Such corrections may be as large as in the form with one cell, and there may be a quarter more of them. A pilot's ship is corrected by more than 25 cm in fewer than 1% of the frames. |

## How to run the checks

The first group of commands needs no game files.

```sh
# The checks of vehicles and space. Names of groups are optional.
cargo run --release -p vehicle_probes --example vehicles -- travel "two universes"

# Whole sessions of a host with several cells and its players.
cargo run --release -p universe_host --features probes --example sessions

# 64 players on 2 server processes, one of which is killed on the way.
cargo run --release -p kjk_server --features probes --example proof

# The sample projects.
cargo run --release -p vehicle_probes --features mods --example projects
cargo build --release -p settlers_host --features checks
cargo run --release -p settlers_host --features checks --example settle

# The examples in the documents for people who make mods. It needs the target
# wasm32-unknown-unknown, because it also builds the examples in Rust.
cargo run --release -p vehicle_probes --features mods --example guide
```

The checks of mods need the modules of the samples first. The step "Events, services, campaigns and vehicles of mods" of `.github/workflows/wasm-determinism.yml` has the commands that build them and that run the examples `interop` and `mods`.

`kjk sim probes`, `kjk net probes` and `kjk gui probes` need a build with the feature `probes` and the files of the games. `--only` takes the names of groups.

## What was checked

These checks ran on 31 December 2026 and 1 January 2027 on computers with Linux. One of these computers has a graphics card and both KOTOR games. None of them has Jedi Academy. The commits after the ones in the table only correct what the checks and a last review found.

| What ran | Commit | Result |
|---|---|---|
| All approved tests with the features `rig`, `wasm` and `script-mods` | `83e4fa344` | 1,878 passed and 34 failed. The list below explains these failures. |
| 150 approved tests of kjk Studio and its tools, on the computer with the graphics card | `2b3a2f3e3` | 149 passed and 1 failed. That test fails because of a change in `main`. |
| 117 approved tests of the mod tools, with both KOTOR games | `ccc7d9c78` | All passed. |
| All checks inside the game (`kjk sim probes`, `kjk net probes` and `kjk gui probes`) | `83e4fa344` | 3,989 checks in 368 groups ran, and 22 of them failed. The same 22 checks fail in `main`. The next section lists them. |
| The six trials in `samples/trials`, in the real game | `83e4fa344` | All reached their goal. The trial `salvage` had to be corrected first and then ran again, because the console places a mine farther away than before. |
| `kjk mod check` for six sample mods | `83e4fa344` | No mistakes were found. |
| 92 of the 146 groups of vehicles, sessions and the network | `98a048aa9` | 446 checks passed and 1 failed. The check `what 5,000 fleets cost` allows 0.15 ms for one question, and this computer needed 0.28 ms. |
| The checks of `kjk-server` (examples `checks`, `proof` and `endurance`) | `ccc7d9c78` | All passed. In `proof`, 64 players were on two server processes. One process was killed, and its players played again after 5.8 seconds. In `endurance`, server processes were killed or stopped 14 times, and no ship, player or credit was lost or doubled. It ran for its usual 60 seconds. |
| Compiler and clippy for the whole workspace | `2b3a2f3e3` | No findings. |

The 34 approved tests that failed in the complete run:

- 27 tests start kjk Studio. The program was missing on that computer, and the computer has no graphics card. They passed on the other computer.
- Two tests found faults of this branch. The faults are corrected, and the tests pass now. `kept_places_move` missed an entry in `data/rules/not-places.txt`. `studio_uses_the_files_of_a_mod_in_one_place` found that the vehicle editor of kjk Studio saved a file without looking for links first.
- Two tests need something that was missing on that computer. `a_new_mod_of_every_template_passes_the_check` needs a KOTOR install, and `mod_build_checks_before_writing` needs the usual build folder. Both passed on the other computer.
- Three tests fail because of changes in `main`. The next section names them.

The checks of GitHub run the approved tests without the feature `rig`, all groups of vehicles, sessions and the network, the sample projects and the examples of the modding guide. So these did not run again here on the last commit.

`kjk server-trial` plays a trial with two real games on a real server. It passed all 38 of its checks on 31 December, before the last merges of that day. On `3eed610ae` the first two stages passed. The third stage, travel, stopped because the script of the trial steered a character past the ramp of a ship. The travel of two players has not been repeated since then.

### Failures that `main` has too

These checks fail in the same way in a build of `main` at `5a13aa7ed` on the same computer. This branch does not change them. The computer runs Linux and has both KOTOR games, but not Jedi Academy.

| Group of `kjk sim probes` | Checks that fail |
|---|---|
| `arena panel` | `arena_keys_no_f2_conflict` |
| `creature_attack` | a rising weapon timer begins an attack; rapid main or offhand shots re-trigger Attack |
| `duelling` | `chain_limits`, `every_holder_has_stamina`, `stays_on_the_crate_it_jumped_onto`, `unblockable_blow_at_an_idle_blade` |
| `flee` | fleeing clears range so heartbeat sound stops; fleeing follows sloped and turned walkway |
| `k1 force costs` | `k1_alignment_costs` |
| `kotor2 feats` | evasion; regenerate force points |
| `kotor2 powers` | kotor2 arena |
| `scene visuals` | live mode swap restores classic OpaqueAlpha material |
| `sith bleed` | `saber_bonus`, `two_mods`, `load_order`, `wasm_saber_move_hook`. No lightsaber hit landed while the target bled. |
| `system shaders` | every index read from a buffer is clamped to its list (`odyssey_probes.wesl`) |
| `targeted` | `two_attackers`, `held_blow_keeps_its_move` |
| `world streaming m4` | M4-9 JA Action headless Bevy continuity |

Three approved tests need the feature `rig` and fail because of changes in `main`. The checks of GitHub do not notice this, because they do not use the feature `rig`. These tests were not run in a build of `main`, but the code that they fail on is the same there.

- `weather_in_scenes`: the commit `1e6af7007` added the resource for the capsules of lightsaber blades to `ModelAssets`, and the test does not create this resource.
- `phase0_rulebook_staging::game_loaded_profile_rules_and_install_isolation`: the commit `b145b94a4` moved the edition of the rules out of the field `build` into the field `rules_edition`. The test still looks for it in `build`.
- `mod_manager_m6_studio::a_script_from_another_level_waits_for_the_save`: kjk Studio looks for the file of a script by its exact name. The test asks for `K_OWN`, and the file has the name `k_own.ncs`. This fails on Linux, where file names are case sensitive.

An older build of `main` at `329c8c8c8` had more failures on a Windows laptop. This list was not made again for a newer commit.

- Four checks of the group `firing motion` failed there: `raised_rifle_clears_face`, `each_gun_raised_on_carth`, `each_gun_raised_on_a_woman` and `each_gun_carried_on_carth`.
- All checks of the group `sith bleed` that build a module failed there. The path of the temporary folder begins with `\\?\` on Windows, and cargo cannot use it.

The approved test `mod_manager_m5_models::files_that_ask_for_too_much_are_refused` makes an empty file with a size of 900 GB. Windows reserves the whole size, so the test needs that much free space.

`kjk sim probes --only` runs every group when it does not know a name. Such a run of all groups in one program ends with a panic.

## Known faults and limits

- A server that stops at once loses what happened since its last commit. That is up to a quarter of a second after an important event and up to 30 seconds otherwise.
- A thing that a crew dropped between a save and the next handoff can be lost after a crash.
- The traffic of AI ships is simulated in every universe for itself.
- The numbers of the quick fights were set with the same matchups that E15 compares. A matchup that was not used for this has not been tried. Fights with ships that have no record `duel` can be up to 30 points off.
- An escape pod at a port that leads into an area breaks up 10 seconds after the player left it, as in open space. A player who comes back later finds no pod there. A boarding pod stays.
- The port of the Star Forge leads nowhere until the story has the Ebon Hawk there, and no message tells the player why. Each of the four stations has one port.
- Peragus stays in space after the story has destroyed it. The landing places of its hangar did so before.
- A handling model in WASM needs 0.9 to 2.6 µs more for each vehicle and tick than a built-in one.
- The messages between the processes of a server are not encrypted.
- With 64 players who are all alone and far from each other, a tick takes 7.4 ms on average on a computer from 2015 with 4 processors, and 8.2 ms with the campaign of a long game. The next tick begins after 8 ms. No faster computer was measured. The measurement has no fights in it and does not count the time to send data to the players.
- The stage `space` cannot be saved. When a player presses F5 there, no message says so.
- The next section has the limits of doorways between two cells.
- `docs/VEHICLES.md`, "What vehicles do not do", and `docs/SERVER.md`, "Limits", have the rest.

### Doorways between two cells

A player can look and walk through the port of a docked ship or station. The other side is another cell, and this has some limits.

While the player looks through the doorway:

- The player cannot talk to anybody on the other side and cannot use anything there.
- Placed sounds, sounds of scripts and explosions of mines on the other side are not heard. The sounds that are heard do not go round corners there.
- Lamps that move do not light the room on the other side, and particles there take no light from it.
- A player who watches a conversation on the other side sees no text when it belongs to another module.
- While the camera is still in a station, the windows of the docked ship show stars but no ships outside.

At the step through the doorway:

- Capes and the hilts on belts start their movement again.
- Bodies that a lightsaber cut are whole again, and the marks of hits on bodies are gone.
- Effects that are part of the area appear only after the step.
- The light on the character changes within one frame.

The wing of a courier that is docked to another courier reaches into the cockpit of the other one. The doorways were not tried with the camera of Jedi Academy.

## Changes in files that this work does not own

One approved test was replaced, and the limits in four approved tests are higher than before. Please look at these:

- `m4_regressions/waits.rs` had the test `a_rule_for_groups_is_refused`. It said that the rule for a group of players is reserved, so that a save with this rule is refused. The rule works now. The test `a_rule_without_a_meaning_is_refused` took its place. A save with the rule for groups is read, and a save with the unused number 3 is refused.
- `suite/phase2b_bandwidth.rs`, `component_mount_limits_are_enforced_and_name_mods`: all mods of a profile together could store 512 bytes for each character that no player is sent. Now they can store 4,096 bytes, and each mod can count on 512 of them. The test also checks now that a mod within its own 512 bytes is not blamed.

- `m4_regressions/stops.rs`, `rig/cell_streaming.rs` and `pr1387_fixes::kjk_server_settings_say_what_is_wrong` expected at most 16 cells in a universe. They expect at most 257 now, because each of 64 players can be alone. `m4_regressions/broken.rs` damages a save with a number of cells that is too high. That number was 200 and is 300 now. The numbers of cells have two bytes in a save.

These changes in other approved tests are more than a new name or a new empty field:

- `m4_regressions/campaign.rs`, `the_modules_left_are_in_a_save`: the area that the party left has a module of its own in the test now. A cell that is the area of a module takes this module out of the list, so the test would not find it otherwise.
- `m4_regressions/places.rs`, `forgotten_places_are_found`: the test also looks for the places of ships.
- `phase4_script_determinism.rs`: a script can only use the functions that its mod asks for in `mod.toml`. The tests ask for them now. The condition of a dialogue gets the numbers of two characters instead of one.
- `suite/phase2a1_stages.rs` lists the new stages of vehicles, space and mods.
- `suite/phase5_7_coop_ai_runtime.rs` builds an old snapshot out of a new one. It leaves out what the old one did not have.
- `suite/phase4_net_mod_sync.rs` expects the protocol version 26.
- `suite/batch4_gameplay_and_arrivals.rs` chooses the stage plugins itself. Before, it failed when it ran first.

These lists of the repository have new entries that need a look:

- `data/rules/not-rules.txt` has about 900 more constants, each with a reason. The team should decide which of them should become rules after all.
- `data/rules/not-places.txt` has more fields and types that look like places but do not move with a cell's origin.
- `data/sim-area-edges.json` has the area `vehicles`. More code of `world_kotor` uses `combat` than before (47 places, and 42 in `main`). A guest's own character is made there, characters sleep aboard ships and wake up at a safe place after a defeat, and people on foot react to vehicles.
