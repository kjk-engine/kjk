# Tier-3 mods

A Tier-3 mod is a Tier-1 mod (`tier1-spec.md`) that also brings code. The
code is a WebAssembly module that offers one or more of the sim's hooks,
hears the events of the game, or answers the questions of other mods. The
game runs the module inside the sim, on every co-op peer and in every replay,
and gets the same result on Windows, macOS and Linux. Some of the functions
run only on the host. The table of the hook functions below names them.

This file says what a mod must contain and what the game does with it.
`docs/WASM.md` says what a module may do, how the host calls it, and what
happens when it faults. The sample mod Sith Bleed
(`samples/mods/sith-bleed`) is a complete Tier-3 mod.

## The mod's folder

| Path | What it is |
|---|---|
| `mod.toml` | The manifest, with `capabilities.wasm = true` and a `[wasm]` section. |
| `wasm/` | The module's Rust crate. It is a cargo workspace of its own. |
| `wasm/Cargo.toml` | The crate's manifest. It depends on `mod_abi` and on nothing else of kjk. |
| `wasm/Cargo.lock` | The crate's lock file, so that two builds use the same crates. |
| `wasm/.cargo/config.toml` | The link options every module needs (`docs/WASM.md`). |
| `wasm/rust-toolchain.toml` | The Rust version the module is built with, and the target `wasm32-unknown-unknown`. Two builds with the same version make the same bytes. |
| `wasm/src/lib.rs` | The module's code. |
| The module file, for example `sith_bleed.wasm` | The built module. `kjk mod build` writes it. A mod that is shared includes it, so that players do not need Rust. |

The rest of the folder is a Tier-1 mod: `rules/`, `records/`, `text/`,
`override/` and `styles/`.

## The `[wasm]` section

```toml
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "0.1.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
rules = true
records = true
wasm = true

[wasm]
module = "sith_bleed.wasm"
rules = ["saber_bonus"]
rows = ["spells.SITH_BLEED"]

[wasm.hooks]
kjk_on_damage = 0

[streaming]
multi_cell = true
```

`multi_cell = true` says that the module works when several areas are active at once. A server
refuses a module without it. `docs/MODS.md`, "Mods in a game with several active areas", says what
to check before.

| Key | Type | Meaning |
|---|---|---|
| `module` | string | The module's file. It must end in `.wasm` and lie inside the mod's folder: no `..`, no absolute path. |
| `rules` | list of strings | Names of the mod's own rule numbers, `mods.<mod id>.<name>` in the rule book. The module gets each number when it loads. Optional. |
| `rows` | list of strings | Rows of the merged tables, each written as the table's name and the row's label, as `spells.SITH_BLEED`. The module gets each row's number when it loads. Optional. |
| `motion_require_feat` | string | The label of a row of `feat.2da`. The host calls `kjk_move_tick` only for characters with this feat. A label that `feat.2da` does not have is an error. Optional. |
| `motion_require_component` | string | The name of one of the mod's `all_peers` components. The host calls `kjk_move_tick` only for characters that have it. Optional. |
| `[wasm.hooks]` | table | Each hook function the module offers, with its priority as an integer. It must list at least one function. |

The hook functions are these:

| Function | Hook | What it may change |
|---|---|---|
| `kjk_on_damage` | damage | The damage of each hit, and a lasting effect to put on the target. |
| `kjk_tick` | status | What a lasting effect does to its bearer in each step. |
| `kjk_apply` | power | What a Force power does to the characters it catches, as up to 8 commands. |
| `kjk_score` | enemy tactic | Bids for the power an enemy casts. |
| `kjk_eval_move` | lightsaber move | The damage, the swing time and the block cost of a lightsaber move (also reads the mod's own held input bits in `MoveActor::inputs`). |
| `kjk_on_action` | mod action | Handles an `Action::Mod` declared in `[inputs.<id>]`, returning up to 8 `EffectCmd`s. It can use every capability that the mod requires, for example `kjk.vehicle@1` (section "Keys for a seat"). |
| `kjk_component_tick` | component tick | Runs once per step on the host for each declared component table that has rows; may mutate rows, remove them (`COMP_FLAG_REMOVE`), and return vitality/Force `StatDelta`s. |
| `kjk_move_tick` | motion | How a character moves in each step, just before the character moves. It runs for the players' characters and for each character with a row in one of the mod's `all_peers` component tables. It runs on the host and in a client's prediction. Sim ABI v5 and later. |
| `kjk_combat_tick` | combat tick | Runs once per step on the host while the game is running. It reads characters through the `"kjk_sim"` imports and sends commands such as blows, paired combat exchanges, walks and Force Leaps. Sim ABI v7 only. |
| `kjk_on_mode_change` | mode change | Runs on the host when a player turns the mod's switchable `[sim]` mode on or off. Sim ABI v7 only. |
| `kjk_on_event` | event | Runs on the host when an event of `[events.subscribe]` happens, for example when a creature dies. It can keep values in the save and send events of its own (`docs/WASM.md`, "Values, events and services"). |
| `kjk_service_call` | service | Runs on the host when another mod asks an interface of `[[provides]]` something. It can only read. |
| `kjk_on_save_upgrade` | save upgrade | Runs on the host when a save of an older `[mod].schema_version` is loaded. |
| `kjk_system_tick` | system | Runs on the host at the fixed rate of `[wasm.system]` (section "Systems"). |
| `kjk_on_time_advance` | system | Runs on the host when the campaign's clock goes forward. |
| `kjk_actor_tick` | characters | Runs on the host in every tick for the characters that have one of the components of `[wasm.actors]` (`interactions.md`, "Work during a move"). |
| `kjk_price_quote` | prices | Runs on the host when a player looks at a store. It changes the prices that the store asks for and pays. |
| `kjk_handling` | vehicle | Moves a vehicle whose handling record names a model of the mod (section "Vehicles"). |
| `kjk_on_craft_damage` | vehicle damage | Runs on the host when a shot hits a vehicle that has a component of the mod. It changes what the hit takes from the shield, the hull and the part. |
| `kjk_part_tick` | vehicle part | Runs on the host for the parts whose record names a function of the mod (section "Parts with a function"). |
| `kjk_pilot_plan` | AI pilots | Runs on the host some times in a second and says what AI pilots do next (section "Functions for AI pilots, gunners and missiles"). |
| `kjk_pilot_decide` | AI pilots | Runs on the host and says whether an AI pilot fights on, flees, throws its cargo away, surrenders or calls for help. |
| `kjk_turret_choose` | AI gunners | Runs on the host and picks the targets of AI gunners. |
| `kjk_missile_guide` | missiles | Runs on the host in each tick and says where guided missiles turn. |
| `kjk_space_sensors` | space | Changes what the sensors of vehicles find (section "Decisions about space"). |
| `kjk_space_detail` | space | Changes which ships of a large battle are simulated in full detail. |
| `kjk_space_travel` | space | Changes how ships jump, fly fast, land and take off. |
| `kjk_space_prices` | space | Changes what goods cost at the markets of planets and stations. |
| `kjk_space_trade` | space | Changes what a trader buys and where the trader goes next. |
| `kjk_space_encounter` | space | Changes which ships a player finds at a point of interest. |
| `kjk_space_generate` | space | Writes the star systems of a part of a galaxy. |

The functions of the host that a module can call belong to capabilities. A module names each
capability that it uses in `interfaces` under `[requires]`. `docs/WASM.md` lists the functions, and
these guides explain what they are for.

| Capability | Guide |
|---|---|
| `kjk.store@1`, `kjk.interop@1` | `docs/WASM.md`, "Values, events and services" |
| `kjk.systems@1`, `kjk.economy@1`, `kjk.world@1` | `campaign.md` |
| `kjk.faction@1` | `factions.md` |
| `kjk.interact@1` | `interactions.md` |
| `kjk.view_tables@1` | `screens.md` |
| `kjk.vehicle@1` | this guide, "Vehicles" |
| `kjk.space@1` | this guide, "Decisions about space" |

The number after the `@` is the version of a capability. A new function does not change it. When a
function changes or goes away, the capability gets a new version. A mod that was built for the old
version goes on working beside it, because kjk keeps an old version for at least two years. In the
last release with the old version, `kjk mod check` warns about each mod that needs it. A mod that
needs a capability or a version that kjk does not have is refused, and the message names it.

Every module must also export `kjk_abi_version() -> u32`. The game runs
modules that return any version from 3 (`mod_abi::wasm::ABI_VERSION_V3`)
to 7 (`mod_abi::wasm::ABI_VERSION`). `mod_abi::export_io_buffer!()`
provides `ABI_VERSION` automatically. A module that returns another
version is refused with `"rebuild this mod with the current kjk"`. The two
hooks of version 7 work together with a mod's `[sim]` section, which needs
`engine_api = "0.3"` (`docs/MODS.md`). `kjk_on_mode_change` runs only for a
mod whose `[sim]` section is switchable. `docs/WASM.md`, section "Engine API 0.3", describes
them, their imports and their commands.

A mod is a Tier-3 mod because it has a `[wasm]` section. `[mod].tier` can be 1, 2 or 3, or it can be
left out. The number changes nothing.

`capabilities.wasm = true` and the `[wasm]` section go together. A manifest
with one and not the other is refused. `rules` and `rows` together may name
at most 64 numbers. `module` is a path inside the mod's folder that ends in
`.wasm`. A path with `..`, a `\` or a `:` (a drive letter such as `C:`) is
refused on every system. The module file may be at most 8 MiB, and the game
does not read a module whose real path, after links are followed, is
outside the mod's folder. A mod's ID is at most 64 bytes long.

## The order of hooks

Each hook runs in the order of its key. A key is the priority from
`[wasm.hooks]`, then the mod's position in the profile's load order, then
the hook's entry within the mod. A hook with a lower priority runs first.
Of two hooks with the same priority, the hook of the mod loaded first runs
first. Every damage hook of one hit fills in the same value, one after the
other, so a later hook sees what an earlier one did.

The load order is the order in which the profile merges its mods: the
solved dependency order, with the order of the profile's layers as the tie
breaker (`tier1-spec.md`). A mod's lightsaber styles are ordered by the
same position.

## The init numbers

The host writes the numbers that `rules` and `rows` name into the module's
I/O buffer before it runs the module's `init_post_load`. The rule numbers
come first, in the order of `rules`, then the row numbers, in the order of
`rows`. A rule or a row that is not there is NaN, and `kjk mod check`
fails on it. `docs/WASM.md`, section
"Init numbers", gives the layout.

The module copies the numbers into its own statics in `init_post_load`.
The host saves the module's memory after `init_post_load` and puts it back
before every call, so the statics keep these values in every call and
nothing else the module writes outlives a call.

A row number is not fixed. A mod that adds rows to a table moves the rows
of every mod loaded after it. A module that needs its power's row asks for
it in `rows` instead of writing the number into its code.

## Building and checking

```sh
# Make a small mod with a module that runs once a second, to begin with.
# Its folder has a copy of the crate `mod_abi`.
kjk mod new ./my-mod --template system --game tsl

# Build the module from wasm/, check it, and write it to the file
# [wasm].module names.
kjk mod build ./mods/sith-bleed

# Check the manifest, the rules, the records and the module.
kjk mod check ./mods/sith-bleed --strict
```

`kjk mod build` needs Rust and its target `wasm32-unknown-unknown`
(`rustup target add wasm32-unknown-unknown`). It builds into a folder
outside the mod's folder, so that the build's files do not become part of
the mod. It checks the module before it writes it, so a module that fails
the check is not written. It makes the folders of a module path such as
`out/bleed.wasm`. It prints the module's size and its BLAKE3 hash.

`kjk mod check` validates the module and checks that it exports every
function `[wasm.hooks]` lists. Each key of `rules` must be a number that the
mod's rule files set, and each label of `rows` must be in the merged table
when a game install is found. When the module's file is not there and the
mod has a `wasm/` crate, the check builds the crate outside the mod's
folder and checks the result.

## What the game compares

- Two co-op peers must have the same bytes of every sim `[wasm]` module.
  The profile's simulation digest hashes simulation-affecting files across
  each mod's folder, and the `[wasm]` modules of all sim mods are also
  compared together. Presentation-only files and `[view_wasm]` modules do
  not change the join digest. A peer with another build of a sim mod's
  module cannot join. The message says that the WASM code of the profile's
  mods differs, and it does not name the mod.
- A recording names the digest of the profile it was made with. A replay
  needs a level built with the same profile. `kjk sim replay --profile
  <file>` replays with a profile.
- A save does not name the profile. A save made with a Tier-3 mod loads
  without it: any saved mod component sections whose mod, component, size, or
  sync rule no longer match the current profile are cleared with a warning
  naming the mod, and the game goes on without the mod's hooks.

## Systems

A system is code that runs at a fixed rate, for example an economy that works once a second. It
runs for the whole campaign, also for the places where no player is.

```toml
[requires]
interfaces = ["kjk.systems@1"]

[wasm.hooks]
kjk_system_tick = 0
kjk_on_time_advance = 0

[wasm.system]
cadence = "hz1"
run_in_dialogue = false
on_time_advance = true
```

| `cadence` | The function runs | Calls for one period | Fuel of one call |
|---|---|---|---|
| `"every_tick"` | 125 times a second | 1 | 100,000 |
| `"hz25"` | 25 times a second | 4 | 250,000 |
| `"hz5"` | 5 times a second | 8 | 250,000 |
| `"hz1"` | once a second | 16 | 250,000 |
| `"minute"` | once a minute | 32 | 250,000 |
| `"event_only"` | only when time is skipped | | 250,000 |

- **Work in several calls.** A call that does not finish gives back a cursor of 16 bytes. The game
  calls the function again in the next tick and passes the cursor. The module keeps nothing else
  between two calls, so everything that must stay belongs into a table or into a value of the
  save.
- **Conversations.** A conversation that stops the world also stops the system, unless
  `run_in_dialogue` is `true`.
- **Skips of time.** With `on_time_advance = true` the function `kjk_on_time_advance` runs after
  the campaign's clock went forward. It receives the seconds and can divide its work into 32
  calls.
- **Too much work.** The systems of all mods together have 520,000 units of fuel in a tick.
  What does not fit waits for the next tick, and no call is lost. The console command
  `mods costs` shows how often a system was late, and the log names it.

A mod should stay below half of each limit. `kjk mod check` runs the system for a short time in an
empty area, and warns when it uses more than half of the fuel of a call or of the calls of a
period. The section "Half of every limit" says how it tries the other functions.

`mod_abi::campaign::work` reads the arguments of both functions.

```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_system_tick(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let work = unsafe { mod_abi::campaign::work(input, output) };
    let from = work.at() as usize;
    match move_places_on(from) {
        Ok(None) => work.done(),
        Ok(Some(next)) => work.go_on(next as u64),
        Err(error) => error,
    }
}
```

`samples/mods/dynamic-economy` is a complete mod with a system, a table and changed prices.
`campaign.md` describes tables, trades, prices, creatures and the clock.

## Vehicles

A mod can bring its own way for vehicles to drive or to fly. This is a handling model. The six
models of kjk are in `docs/VEHICLES.md`, section "Handling models".

```toml
[requires]
interfaces = ["kjk.vehicle@1"]

[wasm.hooks]
kjk_handling = 0

[vehicle.handling.twin_engine]
side_keys_turn = true

[vehicle.handling.twin_engine.keys]
hover_height_m = { least = 0.3, most = 10.0, summary = "How high the middle of the racer floats over the ground." }
top_speed_m_s = { least = 1.0, most = 300.0, summary = "The speed with both engines at full power." }
spool_s = { least = 0.05, most = 10.0, default = 0.6, summary = "How long an engine needs from no power to full power." }
```

| Key of `[vehicle.handling.<name>]` | Meaning |
|---|---|
| `side_keys_turn` | With `true` the pilot's keys for left and right turn the vehicle. Otherwise they push it to the side. |
| `flies` | With `true` the invisible walls that keep a character on the ground of an area do not stop the vehicle, and the speed limit for vehicles that fly counts. |
| `keys` | The numbers that a record of this model has. Each has the smallest and the largest value (`least` and `most`) and a sentence for the person who writes a record (`summary`). A number without a `default` has to be in every record. |

A mod can have 8 models, and a model can have 64 numbers. The record of a handling names the model
with the mod's ID.

```toml
schema = 1
record = "podracer:handling/twin_engine_hover"

[fields]
model = "podracer:twin_engine"
hover_height_m = 1.4
top_speed_m_s = 160.0
```

`kjk mod check` checks the numbers of the records against the keys, and `kjk mod drive` drives the
vehicle on a test ground without the game.

Some names of numbers have a meaning for kjk. When a model has them, the parts of the vehicle, its
crew and its damage change them, and the module gets the changed numbers in `ctx`.

| Name | In `ctx` |
|---|---|
| `top_speed_m_s`, `boost_speed_m_s` | `top_speed`, `boost_speed` |
| `accel_m_s2`, `brake_m_s2`, `left_accel_m_s2`, `right_accel_m_s2`, `up_accel_m_s2`, `down_accel_m_s2` | `thrust`, in this order |
| `pitch_deg_s`, `yaw_deg_s`, `roll_deg_s` | `turn`, in this order and in radians per second |
| `hover_height_m` | It is not in `ctx`. kjk puts a new vehicle at this height over the ground. |

The function `kjk_handling` gives the accelerations of one tick, and kjk moves the vehicle.

```rust
use mod_abi::vehicle::HandlingOut;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_handling(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let handling = unsafe { mod_abi::vehicle::handling(input, output) };
    let ctx = handling.ctx;
    let aim = ctx.translate[0] * ctx.top_speed;
    handling.answer(HandlingOut {
        accel: [(aim - ctx.vel[0]) * 2.0, -ctx.vel[1], 0.0],
        ..HandlingOut::default()
    })
}
```

`samples/mods/podracer` is a complete mod with a handling model and a vehicle. `docs/WASM.md`,
section "Vehicles", describes the input, the output and the limits. It also describes
`kjk_on_craft_damage`, which changes what hits do to a vehicle.

### Parts with a function

A part of a vehicle can do something that kjk does not know. Its record names a function of a mod,
and the module does the work.

```toml
[requires]
interfaces = ["kjk.vehicle@1"]

[wasm.hooks]
kjk_part_tick = 0

[vehicle.parts.stealth]
every_ms = 200
```

`every_ms` says how much time is between two turns of such a part. It can be 8 to 60,000, and
without it the time is 200 ms. A mod can have 32 of these sections. The record of the part names
the section with the ID of the mod.

```toml
[[records]]
record = "cloak:part/stealth_field"
[records.fields]
name = "Stealth field"
kind = "utility"
size = 1
mass_kg = 350
points = 80
hook = "cloak:stealth"
[records.fields.active]
effect = "hook"
slot = "special"
duration_ms = 20000
cooldown_ms = 25000
```

The section `active` is optional. With `effect = "hook"` a key starts the effect of the part, and
kjk looks after its time, its rest, its heat and its power. What the effect does is up to the
module. The part has one more turn in the tick in which the effect begins and in the tick in which
it ends.

The parts whose turn it is come together. A call has at most 32 of them, and the host calls the
function again in the same tick when there are more.

```rust
use mod_abi::vehicle::{part_state, stat, vehicle};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_part_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let parts = unsafe { mod_abi::vehicle::parts(input) };
    for part in parts.rows {
        if part.is(part_state::WORKS | part_state::ACTIVE) {
            // For the next 500 ms others find the ship only from 5% of the usual distance.
            vehicle::change_stat(part.craft, 1, stat::SIGNATURE, -950, 500);
        }
    }
    0
}
```

The module does not have to undo anything. A changed number of a vehicle goes back by itself when
its time is over. So the function asks for a time that is a little longer than the time to its
next turn.

`samples/mods/cloak` is a complete mod with such a part.

### Functions for AI pilots, gunners and missiles

A mod can write its own AI pilots. kjk still flies the ships, avoids collisions, aims the guns and
turns the missiles. The module only makes the decisions. There are four functions for this, and
all of them run only on the host.

| Function | What it decides | Where `mod.toml` names it | The field of a record that uses it |
|---|---|---|---|
| `kjk_pilot_plan` | What a pilot does next. The pilot can attack a certain ship, go to a place, stay with its squad, or carry out its order. | `[vehicle.planners.<name>]` | `planner` of a `pilot` |
| `kjk_pilot_decide` | Whether a pilot gives a fight up. | The list `choices` in `[vehicle]` | `choices` of a `pilot` |
| `kjk_turret_choose` | Which enemy a gunner fires at. | The list `gunners` in `[vehicle]` | `policy` of a `gunner` |
| `kjk_missile_guide` | Where a missile turns, and when it loses its target. | The list `guides` in `[vehicle]` | `guide` of a `guidance` |

```toml
[requires]
interfaces = ["kjk.vehicle@1"]

[wasm.hooks]
kjk_pilot_plan = 0
kjk_pilot_decide = 0
kjk_turret_choose = 0
kjk_missile_guide = 0

[vehicle]
choices = ["careful"]
gunners = ["weakest"]
guides = ["climb"]

[vehicle.planners.hunter]
every_ms = 200
```

A mod can have 32 names of each kind. A name and its function need each other, so a mod with a name
in `choices` must also have `kjk_pilot_decide` in `[wasm.hooks]`. `every_ms` says how much time is
between two turns of a pilot. It can be 8 to 60,000, and without it the time is 200 ms.

The records name these functions with the ID of the mod.

```toml
schema = 1

[[records]]
record = "my_mod:pilot/hunter"
[records.fields]
name = "Bounty hunter"
model = "fighter"
sight_m = 7000.0
reaction_ms = 700
planner = "my_mod:hunter"
choices = "my_mod:careful"

[[records]]
record = "my_mod:guidance/climber"
[records.fields]
pursuit = "proportional"
turn_deg_s = 60.0
guide = "my_mod:climb"
```

Everybody of the mod who has a turn comes in one call. `mod_abi::pilots` reads the input and
writes the answers.

```rust
use mod_abi::pilots::Plan;
use mod_abi::vehicle::{ContactFacts, contact_level, vehicle};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_pilot_plan(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let pilots = unsafe { mod_abi::pilots::plans(input, output) };
    pilots.answer(|_, pilot| {
        let mut contacts = [ContactFacts::default(); 16];
        let contacts = vehicle::contacts(pilot.craft, 0, &mut contacts);
        // The pilot attacks the enemy that has the least left of its hull.
        let weakest = contacts
            .iter()
            .filter(|ship| ship.is_enemy != 0 && ship.level >= contact_level::IDENTIFIED)
            .min_by(|a, b| a.hull.total_cmp(&b.hull));
        weakest.map_or(Plan::AS_TOLD, |ship| Plan::attack(ship.craft))
    })
}
```

A pilot carries out its plan until its next turn. The order that a player, a squad or a mod gave
it stays, and the pilot goes back to it with `Plan::AS_TOLD`.

`kjk_pilot_plan` can read vehicles and the campaign, keep values, ask services and give orders, as
`kjk_part_tick` can. The other three functions only calculate. They get everything that they need
in their input, and the same input must always give the same answer. The host also asks
`kjk_pilot_decide` for the fights that no player sees (`docs/VEHICLES.md`, section "Fights that no
player sees").

A script cannot take the place of these functions. It can give orders to pilots, which is
described in `tier2-spec.md`, section "Vehicles".

`docs/WASM.md`, section "Vehicles", has the inputs, the answers and the limits.

### Reading vehicles and giving orders

A module with `kjk.vehicle@1` can also read every vehicle and ask for changes. It can do this in
`kjk_part_tick`, `kjk_pilot_plan`, `kjk_actor_tick`, `kjk_on_event`, `kjk_on_action`,
`kjk_system_tick` and `kjk_on_time_advance`. In `kjk_price_quote` and `kjk_service_call` it can only
read.

- It can read where a vehicle is, how fast it is, what is left of its hull and its shields, its
  parts, its seats and what its sensors have found.
- It can change the numbers of a vehicle for some time, repair or damage the hull and the parts,
  switch parts on and off, and put other parts in.
- It can create vehicles near a character or another vehicle, and remove them again. The vehicles
  can have AI pilots, and the mod can tell these what to do.
- It can put characters into seats and let them out. It can also say how good the crew members
  without a body are who work in the empty seats.
- It can create objects in open space, such as cargo capsules and mines. This needs `kjk.space@1` as
  well.
- It can let a ship dock, leave a port, fly to another planet, jump to another star system, land
  and take off. The journeys need `kjk.space@1` as well.

`docs/WASM.md`, section "Vehicles", has all functions with their limits. Scripts have the same
functions (`tier2-spec.md`, section "Vehicles").

`samples/mods/customs` is a complete mod that uses many of these functions. Its patrol searches the
ships of the players for smuggled goods. It takes the goods and a fine, and it attacks a ship that
does not stop. The mod also has a star system of its own.

### Keys for a seat

A key of the mod can belong to a seat in a vehicle. `docs/MODS.md` explains the field `channel` in
the section "Keys for a seat in a vehicle". When a player presses the key in such a seat,
`kjk_on_action` gets the vehicle and the seat. This function repairs the hull of the ship by 50
points.

```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_action(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let Some(call) = (unsafe { mod_abi::action_call(input, input_len, output, output_len) }) else {
        return -100;
    };
    if let Some(seat) = call.seat() {
        mod_abi::vehicle::vehicle::change_hull(seat.craft, 50);
    }
    call.finish()
}
```

- `call.seat()` has the number of the vehicle in `craft`, the place of the seat in the record in
  `place`, and the number of the seat's name in `seat`. `mod_abi::campaign::name_number` makes that
  number from the name.
- `call.seat()` is `None` for a key without a channel.
- The manifest needs `interfaces = ["kjk.vehicle@1"]` under `[requires]`, and `kjk_on_action` in
  `[wasm.hooks]`.
- The host carries the change out at the end of the tick. During a pause it refuses the change, and
  the function gets `false`.

## Decisions about space

kjk decides what sensors find, how ships travel, what goods cost and much more. A mod can take part
in six of these decisions. All of these functions run only on the host, and they need `kjk.space@1`.

| Section in `mod.toml` | Functions | What is decided | Records that can be claimed |
|---|---|---|---|
| `[space.sensors]` | `kjk_space_sensors` | Whether a vehicle sees another one, and how much it knows about it. | `vehicle` |
| `[space.detail]` | `kjk_space_detail` | Which ships keep full detail when a battle is too large for that. | `vehicle` |
| `[space.travel]` | `kjk_space_travel` | Jumps, fast flights, landings and launches: whether they are allowed, how long they take and how fast the ship is. | `vehicle`, `system`, `body`, `station`, `poi`, `lane` |
| `[space.economy]` | `kjk_space_prices`, `kjk_space_trade` | What goods cost, and what traders do. One of the two functions is enough. | `market`, `good`, `body`, `station`, `system`, `traffic` |
| `[space.encounters]` | `kjk_space_encounter` | Which ships are at a point of interest. | `poi`, `system`, `encounter` |
| `[space.generators.<name>]` | `kjk_space_generate` | Which star systems a galaxy has. | |

The section `[space]` itself has one key, and it needs no function and no interface. With
`flight = true` ships can fly from planet to planet in a campaign with this mod
(`docs/STAR-SYSTEMS.md`, "Flights in a campaign"). The samples `samples/mods/free-flight-k1` and
`samples/mods/free-flight-tsl` have only this key.

Several mods can want the same decision. Each section except the last one therefore has the key
`way`, which says how the mod takes part.

- `way = "replace"`: The mod decides in the place of kjk. Only one mod of a profile can do this for
  the same decision. With two of them the profile does not load, and the message names both mods.
- `way = "claim"`: The mod decides only about the records in its list `claims`, for example about its
  own ship or its own star system. Two mods cannot claim the same record for the same decision. A
  list can have 256 records.
- `way = "modify"`: The mod changes what was decided before it.

kjk decides first. After it comes the mod that replaces, then the mods with claims, and at last the
mods that modify. Mods of the same way come in the load order. Each function gets the result so far
and can leave it as it is.

This mod makes every lane of the galaxy more dangerous and lets its own ship see farther.

```toml
[requires]
interfaces = ["kjk.space@1"]

[wasm.hooks]
kjk_space_travel = 0
kjk_space_sensors = 0

[space.travel]
way = "modify"

[space.sensors]
way = "claim"
claims = ["my_mod:vehicle/scout"]
reach = 2.0
```

`reach` belongs only to the sensors. It says how many times as far as usual kjk looks for other
vehicles, from 1 to 10. The mod is not asked about vehicles that are farther away than that.

```rust
use mod_abi::providers::{refusal, travel};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_travel(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    unsafe {
        mod_abi::providers::way(input, output, |ask| {
            let mut way = ask.so_far;
            // One of ten ships is pulled out of its jump at each stage.
            if ask.what == travel::STAGE && ask.lane != 0 && ask.chance < 0.1 {
                way.refusal = refusal::NOT_NOW;
            }
            way
        })
    }
}
```

These rules hold for all seven functions.

- They only calculate. They cannot use any function of the host, and they cannot read the campaign.
  The same input must always give the same answer, because kjk asks again after a load. The input
  has the time of the galaxy and a random number where one is useful.
- An answer that is not possible changes nothing. The result so far stays, and the call counts as a
  failed call. `mods costs` in the console shows these.
- A claim costs less time than `modify`, because kjk asks the module only about the claimed records.

A mod that needs the campaign, for example a quest that puts a ship at a place, uses the event
`space.cell.entered` or a system and creates the ships itself (section "Vehicles").

### Generators of star systems

A generator fills a galaxy with star systems. `[space.generators.<name>]` needs the list `versions`
with whole numbers from 1 on. A mod can have 8 generators.

```toml
[space.generators.spiral]
versions = [1, 2]

[wasm.hooks]
kjk_space_generate = 0
```

The record of a galaxy names the generator as `my_mod:spiral` and the version that it wants in
`generator_version`. A saved game keeps the version that it began with. When you make a better
version, add a new number to the list and let the module still write the old one.

The module writes one sector at a time. A sector is a cube of 100 light years. The answer is a text
with records, as in a file of the folder `records` but without the line `schema`.

```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_space_generate(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let mut out = unsafe { mod_abi::providers::sector(input, output) };
    let mut nth = out.ctx.cursor[0];
    while nth < 12 {
        let used = out.used();
        if write_system(&mut out, nth).is_err() {
            // The text is full. The next call goes on with the same star system.
            out.back_to(used);
            let mut cursor = [0; 16];
            cursor[0] = nth;
            return out.more(cursor);
        }
        nth += 1;
    }
    out.done()
}
```

`write_system` is a function of the mod that uses `write!`. The ID of each record has to begin with
the ID of the mod. The field `galaxy` of each star system has to name the galaxy, and `galaxy_km` has
to be a place inside of the sector. kjk refuses the whole sector when one of its records is wrong.

`kjk mod check` lets each generator write 27 sectors around the middle of its galaxies and names
everything that is wrong with them. In the game the generator writes the sectors around each ship
with a player on board (`docs/STAR-SYSTEMS.md`, section "Galaxies that a generator fills").

`docs/WASM.md`, section "Decisions about space", has the inputs, the answers and the limits.

## Limits of all mods together

A player can have many mods. Each call has a limit of its own, and the calls of all mods together
have limits for each tick as well. These limits keep the game at its normal speed. They count fuel
and never time, so every computer in co-op reaches them at the same point.

| What the functions do | Limit of all mods in a tick | What happens above it |
|---|---|---|
| Systems (`kjk_system_tick`, `kjk_on_time_advance`) | 520,000 units of fuel | The call waits for the next tick. |
| Events (`kjk_on_event`, `on_event` of scripts) | 400,000 units of fuel, and 1,024 events. Each mod can get 256 of them. | The event waits for the next tick. At most 1,024 events can wait, and the rest are dropped and counted. |
| Parts and plans of AI pilots (`kjk_part_tick`, `kjk_pilot_plan`) | 400,000 units of fuel. Parts come first. | The part or the pilot is left out until its next regular turn. |
| Characters (`kjk_actor_tick`) | 400,000 units of fuel | The characters that are left get no turn in this tick. Another mod is the first one in the next tick. |
| Hits on vehicles (`kjk_on_craft_damage`) | 400,000 units of fuel, and 32 calls for each mod | The hit keeps the result that it has. |
| Sensors (`kjk_space_sensors`) | 2,048 ships in a cell | The ship keeps the sensors that kjk worked out. The mods have equal shares. |
| Detail (`kjk_space_detail`) | 1,168 ships in a cell | The ship keeps the detail that kjk chose. The mods have equal shares. |

A read of the host costs fuel too. Gathering many ships or many rows of a table is often most of the
work of a mod. The prices are in `docs/WASM.md`.

A mod cannot count on the whole limit, because other mods use it as well. Let a function run no
more often than it has to. The console command `mods costs` shows the calls, the fuel and the time
of each mod, and what was left out.

### Half of every limit

Every function of a mod should use less than half of the fuel that one call may use, and a script
less than half of its operations. A later version of the module host can count more fuel for the
same work. A mod that stays below half goes on working then.

`kjk mod check` tries the code of a mod for a moment and names each function that uses more than
half.

- Each event that the mod asks for comes once, without its facts.
- The player gets one row of each component for characters.
- A store asks for the prices of 64 goods.
- The vehicles and the ships that the mod adds or changes fight against others of the same kind for
  10 seconds, in space and over flat ground. The pilots, the turrets, the missiles, the parts and
  the sensors work in this fight.
- A view module draws 8 frames with 40 characters and 40 ships.

The check does not try anything while a module is not built, or while another mod is missing that
the mod needs. The trial does not know what a mod waits for, so a function can use more in the
game. The game writes the same words into its log when a function uses more than half. `mods costs`
lists these functions too.

`docs/wasm-host-findings.md` has the measurements behind these numbers.

## Mod components

A Tier-3 mod can store custom state of characters, objects and vehicles in `[components.<id>]` tables
(requiring `capabilities.components = true`), with either `size = 1..=64` or
`max = 1..=512` and `sync = "all_peers"` or `"authority_only"`. `on = ["craft"]` keeps a component
to vehicles and ships. The other kinds are `character` and `object`. `docs/MODS.md` has the limits.

- `mod_abi` provides `damage_comp`, `push_damage_comp_write`, and little-endian
  helpers (`read_u32_le`, `write_u32_le`, `read_i32_le`, `write_i32_le`,
  `read_u64_le`, `write_u64_le`) for reading and writing fixed-width rows.
- A system of a mod (`kjk_system_tick`) can read, set and remove the components of characters in
  every area that runs. A row is in the table of the area that the character is in. When the call
  of the system fails, the rows of all areas are as they were before the call. The other hooks
  work for one area, and they can change only the components of the characters there.
- `kjk_component_tick` ticks each non-empty table once per step on the host,
  returning updated/removed rows and per-row `StatDelta`s applied through the
  same vitality/Force point clamping path as `StatusEffect`.
- `kjk_eval_move` also runs during client prediction and therefore sees only
  `all_peers` component rows; `authority_only` rows never leave the host.

## Builds of kjk

The release builds of kjk run Tier-3 mods. A build made without the cargo
feature `wasm-mods` refuses a profile with a Tier-3 mod, and `kjk mod check`
refuses such a mod. The message names the mod and the feature.

## Writing the module

A module in Rust:

- is a `cdylib` crate with `#![no_std]`;
- builds with `panic = "abort"`, `opt-level = "s"`, `lto = true`,
  `codegen-units = 1` and `strip = true` in `[profile.release]`;
- defines a panic handler that runs `core::arch::wasm32::unreachable()`;
- calls `mod_abi::export_io_buffer!()` once, which defines the I/O buffer,
  the export `io_buffer` and the function `kjk_init_numbers()`;
- exports `init_post_load` and each hook function with
  `#[unsafe(no_mangle)] pub extern "C"`.

`samples/mods/sith-bleed/wasm/src/lib.rs` is a small module that
does all of this. A sim module must not keep state between calls, must not
recurse deeply, and may import only the functions that `docs/WASM.md` names.
`samples/mods/bounty-prices/wasm/src/lib.rs` is a smaller module, which hears
events and answers other mods.

## Client-side presentation modules

A mod with `capabilities.view_wasm = true` and a `[view_wasm]` section runs a
stateful client-side WASM module (View ABI v1 to v4, `docs/WASM.md`) that
can read frame snapshots, subscribed `all_peers` components, and reliable
`ModNotice` events, and emit `UiDataBus` values, VFX, audio, declared
`send_mod_input` actions, and clamped camera poses without affecting co-op join
digests. `samples/mods/sith-bleed-hud` is a complete client-only companion mod
pairing `[view_wasm]` with `ui/tokens.json` and `ui/mipc28x6.toml`.

```toml
[capabilities]
ui = true
view_wasm = true

[view_wasm]
module = "sith_bleed_hud.wasm"
priority = 0
components = ["sith-bleed:bleed"]
targets = []
notices = []
```

### Displays for ships

A drawing module can also read vehicles and star systems. It names the capability in the manifest.

```toml
[requires]
interfaces = ["kjk.view_vehicle@1"]
```

This function lists the enemies that the sensors of the player's ship have identified, and how much
of their hull is left.

```rust
use mod_abi::view::host;
use mod_abi::view_vehicle::{MOST_VIEW_NAME, ViewCraft, view_craft, view_vehicle};

fn enemies() {
    let mut crafts = [ViewCraft::default(); 16];
    let crafts = view_vehicle::crafts(0, &mut crafts);
    let enemy = crafts.iter().find(|craft| craft.state & view_craft::ENEMY != 0);
    host::set_bus_bool("has_enemy", enemy.is_some());
    if let Some(enemy) = enemy {
        let mut name = [0; MOST_VIEW_NAME];
        let name = view_vehicle::name(enemy.vehicle, &mut name).unwrap_or("Unknown ship");
        host::set_bus_str("enemy", name);
        host::set_bus_ratio("enemy_hull", enemy.hull, 1.0);
    }
}
```

- The vehicles are in the order of their distance, so the first enemy of the list is the nearest one.
- A module knows only what the player may know. A ship that was only detected has no name, and nobody
  can see that it is an enemy.
- `view_vehicle::places` and `view_vehicle::lanes` have what a map of the galaxy needs.
- `view_vehicle::camera` puts the camera at a place beside the ship.

A mod with a module for the simulation has its drawing module in the folder `view_wasm`, and
`kjk mod build` builds both. The two modules cannot call each other. The module of the simulation
puts a component with `sync = "all_peers"` on a ship, and the drawing module reads it.
`samples/mods/customs` does this. When its patrol stops a ship, the display of that ship says how high
the fine is and how many seconds are left.

`docs/WASM.md`, section "Drawing vehicles and star systems", has all functions.
