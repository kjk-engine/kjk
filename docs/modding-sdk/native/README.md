# Programs of a project

A project can have native crates of its own in Rust, for example a new way to fly, rules for
sensors, or systems that run in each tick. Such a crate can do everything that a WASM module can
do, and it is faster. It is not a mod. The project builds its own program from the libraries of
kjk, and the players start this program instead of `kjk`. A mod in a `.kjkmod` file has only
data, scripts and WASM.

## A crate that takes part in the simulation

The crate has one function that adds everything to the engine. The crates of kjk do the same.

```rust
use sim_world::{EngineBuilder, EngineError, NativePlugin};
use vehicle_api::VehicleEngine;

pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: "dunes.sail",
        version: "1.0.0",
        several_cells: true,
    })?;
    engine.handling_model(SandSail)
}
```

- `id` begins with the name of the project. It never changes.
- `version` changes when the crate plays differently. Players with different versions cannot play
  together, and a recording runs only with the version that made it.
- `several_cells` says that the crate works when several areas are active at once. A server and the
  space stage need this. Without it they do not start, and the message names the crate.

| Function of `EngineBuilder` | What it adds | Trait to import |
|---|---|---|
| `stages` | Systems in the stages of the tick, and hooks as a WASM module has them ([`SIM.md`](../../SIM.md), "The parts of an engine") | |
| `combat_mode` | A combat mode | |
| `handling_model`, `pilot_model`, `turret_policy` | Ways to move, AI pilots, and AI gunners | `vehicle_api::VehicleEngine` |
| `sensor_rules`, `detail_policy`, `damage_rules` | Other rules in place of those of kjk. Only one crate can replace each of them | `vehicle_api::VehicleEngine` |
| `travel_rules` | Rules for travel between star systems | `space_api::TravelEngine` |
| `economy_model` | A model of prices and trade | `space_api::EconomyEngine` |
| `encounter_provider` | Which ships are at the points of interest | `space_api::EncounterEngine` |
| `system_generator` | A generator of star systems | `space_api::SpaceEngine` |
| `registry::<record::ContentRecords>().add(…)` | Records of vehicles, star systems and so on (`record::own_records` reads them from text) | |

The simulation has to give the same result on every computer. Copy [`clippy.toml`](clippy.toml) from
this folder into the folder of the crate. Clippy then refuses the functions that differ between
computers. The first lines of the file say how to run it.

## The game

The program of the game is a small `main.rs`. `parts` are the crates of the project. They come after
those of kjk.

```rust
fn main() -> std::process::ExitCode {
    kjk::run_program(kjk::Program {
        stamp: kjk::BuildStamp { version: "1.0.0", git_sha: "unknown" },
        systems: &[game_grass::SYSTEM, game_effects::SYSTEM, game_space::SYSTEM],
        parts: &[dunes_sail::register],
        vehicle_views: kjk::VehicleViews::default(),
    })
}
```

The features `vehicles` and `space` of the crate `kjk` bring the vehicles and the star systems of kjk.
They are on by default. A project that wants only its own ones turns them off.

`systems` are the crates that draw something of their own (`kjk_game::systems::SystemCrate`). A
project adds its own crate here. `vehicle_views` says which views of the vehicles of kjk the program
has. Each one is a plugin of its own:

| Field | Plugin | What it is |
|---|---|---|
| `drawing` | `game_vehicles::VehicleDrawingPlugin` | The vehicles, the ships, their shots and effects, and the values `core.vehicle.*` for layouts |
| `hud` | `game_vehicles::VehicleHudPlugin` | The lines about the own vehicle, the marks of other ships, and the lines about seats and docks |
| `cameras` | `kjk_game::hud_api::VehicleCameraPlugin` | The cameras of the seats |

A project can leave out one of them and put a system crate of its own in its place:

```rust
vehicle_views: kjk::VehicleViews { hud: false, ..kjk::VehicleViews::default() },
```

A camera of a project is a function in the resource `kjk_game::hud_api::VehicleCamera`. It gets the
seat of the player, the vehicle as it is drawn, the level, and where the player looks. It can call
`seat_camera` for the camera of kjk and change the answer. Without the resource, a player in a seat
has the same camera as on foot.

A project that only wants another look for the lines about the own vehicle needs no program. A mod
can replace them ([`VEHICLES.md`](../../VEHICLES.md), "A vehicle HUD of a mod").

`kjk_studio::run_with` does the same for kjk Studio, so the vehicle editor knows the handling models
and the records of the project.

## The server

`kjk_server::engine(&[dunes_sail::register])` makes the engine, and it goes into the field `engine` of
`kjk_server::Mods` ([`SERVER.md`](../../SERVER.md), "A program of your own"). The game of the players
needs the same crates. A game without them cannot join, and the player reads which crates are
different.

## Checks

These groups of `kjk sim probes` need no files of a game:

- `engine parts` has engines with and without the crates of kjk, and one with the crate of a project.
- `vehicle systems` has the engine of the game with such a crate, and the three views of vehicles.
- `vehicle keys` has the camera of a project.

The approved test `kjk_server_has_the_crate_of_a_project` runs a server with such a crate.
