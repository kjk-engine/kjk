# The sim funnel (`sim`)

The world changes only through `sim::step(world, tick, input, msec, reason)
-> Snapshot`, and between steps through `SimWorld::install` (a module's
commit, `docs/LIFECYCLE.md`). Authority, prediction and replay call `step`;
`StepReason::Predict` skips what only the authority runs (the placeholder
spawner, module transitions, scripts), `Replay` runs exactly what
`Authority` does. Players move by JA's movement (`sim::motion`,
`docs/MOVEMENT.md`), use doors and walk through doors and triggers
(`interact`); wanderers are the placeholder world's.

## Pieces
- `SimWorld`: a bevy_ecs world the crate keeps private (world, components,
  systems); built from a `WorldConfig` or from any `Snapshot`, in a `Level`
  (a name, the collision, JA's animation lengths and a module's objects:
  static data, not in snapshots; `digest()` names them; `Level::arena()` is
  the placeholder, walls and steps). A snapshot restores only in its own
  level (a typed `InstallError`).
- `TickInput`: one `Command` (JA's `usercmd_t`: view angles, axes, buttons)
  per `Seat`, kept in seat order, so arrival order cannot matter. Who sent
  it is not sim input. A seat without a command keeps its view. A world
  holds at most `MAX_SEATS` (64) players: tenancies keep a bit per seat.
- Randomness: two PCG32 streams saved in the state: `shared` (every step)
  and `authority` (authority-only systems), so prediction stays in step.
- Time: whole milliseconds. `TICK_HZ` in `rate.rs` is the one rate constant:
  125 (8 ms, OpenJK's default movement step; Decision 3, `ROADMAP.md`). A rate that does
  not divide 1000 gets uneven ticks (60 Hz: 16, 17, 17). `Accumulator` turns
  wall time into due ticks, at most `MAX_CATCH_UP` (8) per frame, and gives
  the blend `alpha`: frames run at the display's rate and draw between the
  last two snapshots, so smoothness does not depend on the tick.
- `Snapshot`: plain values, one byte encoding (`KJKS` v79: characters
  (players and creatures) carry their `MotionState` and `Fighter`, players
  their `Sheet`, bolts their flight (docs/COMBAT.md); the module (`place`,
  with the players it was planned for), its objects' changing state
  (doors' states, which their collision follows through
  `collision::Level::with_states`; triggers' tenants), the step's
  transition ask, the modules left; the screen's fade scripts, the engine
  and conversations' lines set, `Fade`, `WorldFadeIn`; the video effect
  scripts enabled, `video_effect`, from v59; a status may be TSL's
  influence gained or lost, from v60; a lasting effect's time of taking
  hold, KOTOR's states and TSL's effects, Fury's kills and the state
  holding a fighter, from v61; sheets TSL's bonus Force
  points, base save bonuses and Form, fighters fake combat, a status the
  most Force points raised or lowered, from v62; a fighter its look
  scripts gave it for good, the progress the feedback floating over
  objects, the tail the in-game screens as scripts leave them, from v63; a minigame's course its jump key, jump speed, held speed and
  destroyed obstacles, from v64; the screens whether TSL's Bao-Dur has been
  met, from v65; the later steps are named in `sim::since`, the full list is
  `snapshot.rs`'s), BLAKE3 `hash()`.
  The modules left
  (`Stash`) change only at an install: shared (a snapshot's copy is a
  pointer), encoded and hashed once then; the tail carries their digest,
  their bytes end the encoding, and `hash()` covers the digest, not the
  bytes, so stepping, hashing and the network's frames cost the same
  however many modules were left. `split()` cuts the encoding into head,
  one fixed-length record per entity, tail and stash (`Parts`), what the
  network diffs; `Snapshot::join` decodes them back.
  `Presented` (last two snapshots, `alpha`) is what render, UI and audio get.
- `Save` (`KJKV` v72: TSL's influence, puppets, `DisableHealthRegen`,
  `SetOrientOnClick`, mines set on doors, the workbench's components and
  chemicals, the companions' base alignments, the forfeit conditions, the
  second weapon set and a queued `ActionSwitchWeapons`, the components and
  chemicals of creatures outside the party, queued casts and surrenders,
  state effects waiting, the Demolitions a mine was set with, the
  heartbeats `ForceHeartbeat` ran, the map jammed, the tutorial windows
  shown, the areas' transit, a queued bark, the UTE encounters as they run,
  a puppet's queued follow of its owner; the later steps are named in
  `sim::since`, the full list is `save.rs`'s): rate, the level it
  was made in (`LevelId`: name,
  digest), snapshot, and the script VM's state (`script::State`: globals,
  queues, conversations, goods, party, journal, XP, the goals and
  intents the scripts last gave the minds, which the next step acts on,
  and the world as the scripts' step last saw it, which its events are
  told from).
  The game keeps saves on disk with the `saves` crate
  (`UI.md`); a host's players keep a copy of each
  (`saves::copies`, `r0001`…).
  A save holds the canonical numbers of `spells.2da` and `feat.2da` rows
  (`rules::rows`, `docs/VFS.md`). A save made before rows by label, on an
  install whose mods made the map other than the identity, holds the
  install's numbers instead. Such a save is not migrated, so a character
  in it may know other powers and feats than it did. A save made before a
  mod was installed or removed may likewise name other rows, since the map
  depends on the install's tables.
- `Recording` (`KJKR` v39): the level, start snapshot, each tick's msec and
  input, a hash every 100 ticks and at the end, the installs'
  announcements (`KJKA` v4, with their seats and players); `play(level)` /
  `play_with(level, levels)` refuse another level and name the first
  checkpoint (or install) off.

## Rules every system keeps
The sim must be bit-identical on every platform (Decision 3, `ROADMAP.md`): co-op and
shared replays run between Windows, Linux and macOS machines.
- One thread, a fixed `chain`; anything order-dependent (random draws above
  all) visits entities by `SimId` or seat, never in storage order, which a
  restore does not keep, and never through a hash map's iteration order.
- No clocks, no thread timing, no platform or build-dependent values.
- A break holds the world inside the step: a paused step moves its tick,
  not its time (`world::party`), so `time_ms` no longer follows the tick.
- Floats only through `+ - * /`, `sqrt`, comparisons, rounding to a whole
  number (`round_ties_even`: one right answer) and exact bit operations,
  which IEEE 754 rounds the same everywhere; no `mul_add`, and no `sin`,
  `cos`, `atan2`, `powf`, `exp` from the platform library, whose results
  differ by OS. One portable trigonometry, `collision::trig`, serves the
  sim (re-exported as `sim::math`: movement's `AngleVectors`) and the
  level it moves in (turned doors and placeables, the slopes of the course
  and the measures); facings read from game data go through its
  `atan2_deg` (`session`, `collision_odyssey::turn`), never
  `Instance::facing`, which is the platform's and for drawing.
- `kjk sim determinism` (`sim::determinism`) catches a break on one
  machine (checks B to G); `--expect <hash>` checks that a machine reaches
  the pinned state. Its world starts in the arena (boxes, wanderers, the
  spawner) and after a third of the run installs `proving_ground`: a
  built `collision::Level` of triangles turned 34° some 550 m from the
  origin, with ramps, a door the pilot opens (brushes per door state) and
  a trigger that asks for a transition.

## Stages
Every system in the tick's schedule (`build_schedule()` in
`crates/sim/src/world/state.rs`) belongs to one named stage. A stage is a
variant of `sim::Stage`. Each stage has a stable ID, such as
`combat.sabers`, and belongs to one of the phases in `sim::Phase`. Tests,
tools and later mod hooks use the ID to refer to one system. `Stage` is a
plain enum. A crate can name a stage without depending on `bevy_ecs`. The
variants are declared in tick order, so the derived order of two stages is
their order in the tick. `Stage::from_id` finds a stage by its ID.

The labels do not change the order of the systems. Each system is added
with `staged(system, Stage::X)` in the place where the tuple names it. The
function `staged` puts the system in the set `StageSet(Stage::X)`, which is
private to `sim`. It also adds the condition `on_authority` when
`Stage::X.authority_only()` is true. No system receives `on_authority` in
any other way, so the table and the schedule cannot differ.

The table below lists the stages in the order the tick runs them. "Authority
only" means that a client skips the system on the steps it predicts ahead
of the host.

| # | Stage ID | System | Phase | Authority only |
|---|---|---|---|---|
| 1 | `session.breaks` | `party::breaks` | SessionGate | |
| 2 | `session.mod_mode_switch` | `modes::mode_switch` | SessionGate | |
| 3 | `session.mod_paused` | `modes::paused_actions` | SessionGate | Yes |
| 4 | `input.drivers` | `drivers::assign` | InputResolve | Yes |
| 5 | `input.minigame` | `minigame::steer` | InputResolve | |
| 6 | `input.scene_hold` | `scene::hold` | InputResolve | |
| 7 | `input.remote_launch` | `remote::launch` | InputResolve | Yes |
| 8 | `input.hold_talkers` | `hold_talkers` | InputResolve | |
| 9 | `input.restrict_seats` | `restrict_seats` | InputResolve | |
| 10 | `input.ready_grenades` | `ready_grenades` | InputResolve | |
| 11 | `input.opening_doors` | `tick_opening_doors` | InputResolve | |
| 12 | `input.vehicle_seats` | `craft_seats::vehicle_seats` | InputResolve | Yes |
| 13 | `input.vehicle_controls` | `craft_stages::vehicle_controls` | InputResolve | |
| 14 | `decide.faces` | `made_faces` | Decision | |
| 15 | `decide.minds` | `minds::think` | Decision | Yes |
| 16 | `decide.vehicle_pilots` | `craft_pilots::vehicle_pilots` | Decision | Yes |
| 17 | `pre.force` | `powers::force` | PreMotion | |
| 18 | `pre.stances` | `stances::picks` | PreMotion | |
| 19 | `pre.feat_styles` | `feat_styles::feat_styles` | PreMotion | |
| 20 | `move.space_frames` | `craft_stages::space_frames` | Locomotion | |
| 21 | `move.actors` | `move_actors` | Locomotion | |
| 22 | `move.remote_flight` | `remote::flight::fly` | Locomotion | |
| 23 | `move.remote_kit` | `remote::kit::kit` | Locomotion | Yes |
| 24 | `move.vehicle_steer` | `craft_pilots::vehicle_steer` | Locomotion | |
| 25 | `move.vehicles` | `craft_stages::vehicles` | Locomotion | |
| 26 | `combat.pre_reset` | `modes::pre_combat_reset` | ActionCombat | |
| 27 | `combat.mod` | `modes::mod_combat` | ActionCombat | Yes |
| 28 | `combat.fire` | `fire` | ActionCombat | |
| 29 | `combat.sabers` | `sabers::sabers` | ActionCombat | |
| 30 | `combat.strikes` | `strikes::strikes` | ActionCombat | |
| 31 | `combat.grapples` | `grapples::grapples` | ActionCombat | Yes |
| 32 | `combat.bolts` | `fly` | ActionCombat | |
| 33 | `combat.vehicle_weapons` | `craft_guns::vehicle_weapons` | ActionCombat | |
| 34 | `hit.hurt` | `hurt` | HitResolution | |
| 35 | `hit.objects` | `objects::objects` | HitResolution | |
| 36 | `hit.party_combat` | `party::combat` | HitResolution | |
| 37 | `hit.falls` | `falls::falls` | HitResolution | Yes |
| 38 | `hit.vehicles` | `craft_guns::vehicle_hits` | HitResolution | |
| 39 | `world.interact` | `interact` | WorldInteract | |
| 40 | `world.party_ready` | `party::ready` | WorldInteract | |
| 41 | `world.containers` | `containers::containers` | WorldInteract | |
| 42 | `world.locks` | `locks::locks` | WorldInteract | Yes |
| 43 | `world.covert` | `covert::covert` | WorldInteract | Yes |
| 44 | `world.wander` | `wander` | WorldInteract | |
| 45 | `world.spawn_wanderers` | `spawn_wanderers` | WorldInteract | Yes |
| 46 | `post.integrate` | `integrate` | PostMotion | |
| 47 | `post.vehicle_systems` | `craft_stages::vehicle_systems` | PostMotion | |
| 48 | `post.attach` | `craft_stages::attach` | PostMotion | |
| 49 | `post.space_crossings` | `craft_stages::space_crossings` | PostMotion | |
| 50 | `post.explore` | `charting::explore` | PostMotion | Yes |
| 51 | `post.expire` | `expire` | PostMotion | |
| 52 | `post.history` | `history::remember` | PostMotion | Yes |
| 53 | `story.scripts` | `scripts::scripts` | ScriptAndStory | Yes |
| 54 | `story.scene_hold` | `scene::hold` (second run) | ScriptAndStory | Yes |
| 55 | `story.apply` | `scripts::apply` | ScriptAndStory | Yes |
| 56 | `story.locks_refused` | `locks::refused` | ScriptAndStory | Yes |
| 57 | `story.free_shut_in` | `shut_in::free_shut_in` | ScriptAndStory | Yes |
| 58 | `story.bars` | `bars::settle` | ScriptAndStory | Yes |
| 59 | `story.space_travel` | `craft_stages::space_travel` | ScriptAndStory | Yes |
| 60 | `story.mod_systems` | `mod_systems` | ScriptAndStory | Yes |
| 61 | `story.mod_events` | `mod_events` | ScriptAndStory | Yes |
| 62 | `story.mod_mirror` | `mod_mirror` | ScriptAndStory | Yes |

Stage 1 always runs. Stages 5 to 61 run only while `party::running` is
true, that is while no player has paused the game. The condition
`party::running` sits on the group of stages 5 to 61, so it is checked once
per tick, after `party::breaks`. It must stay on the group. A script can
pause the party in the middle of a tick, and a check before each system
would then stop the systems after that script.

A paused step that carries an action that may run during a pause is a
zero-time step (`party::zero_dt`). These actions are the first player's
leader change, solo mode change and `[sim]` mod switch
(`Action::SetModMode`), another player's choice of a free companion
(`Action::Play`), any player's equipment or weapon-set changes
(`Action::Equip`, `Unequip`, `EquipOn`, `UnequipFrom`, `SwitchWeapons`,
`SwitchWeaponsOn`), any player's AI style change for a companion that
player may set (`Action::AiStyle`), and a mod action whose input declares
`pause_policy = "run_zero_dt"`. No time passes in a zero-time step. Stages
2, 4 and 62 run under `party::stepping`, which is true in every step that
runs and in every zero-time step. Stage 3 runs under `party::zero_dt` and
runs only in zero-time steps. The game's own combat stages, 28 to 32, also
run under `modes::combat_action_live`. They are skipped while an active
`[sim]` mod replaces `"combat.action"` (`docs/MODS.md`).

The nine stages of vehicles are `input.vehicle_seats`,
`input.vehicle_controls`, `decide.vehicle_pilots`, `move.vehicle_steer`,
`move.vehicles`, `combat.vehicle_weapons`, `hit.vehicles`,
`post.vehicle_systems` and `post.attach`. They also run under
`craft_stages::any_craft`, which is true while the cell has a craft, a seat,
somebody who is attached to a craft, or a shot of a craft. The condition sits on the group of the
nine stages, so a cell without vehicles asks once per tick and then skips all
of them. The three stages of space, `move.space_frames`,
`post.space_crossings` and `story.space_travel`, do not have this condition,
because a traveller may be on foot.

The stage `story.mod_events` also runs under `state::has_mod_work`. The
condition is true when a mod has something to hear or to do in this tick: an
event, a request, a hook that works in every tick, an open screen of a mod, a
trade that waits for its answer, or money that waits for a character who is
away. It is also true while the campaign has anything about factions, while a
move of two characters holds somebody, while somebody is unconscious, and in a
project whose rule for a defeat is not to load a save. In a game without mods
it is false in almost every tick, and then the stage does nothing.

The core has one system in each of these twelve stages. Nine of them do
something:

- `craft_seats::vehicle_seats` puts characters into seats and lets them out.
- `craft_stages::vehicle_controls` turns the command of the character who steers
  into the controls of the craft.
- `craft_pilots::vehicle_pilots` lets the AI pilots decide, each in every tenth
  tick.
- `craft_pilots::vehicle_steer` moves the controls of the crafts that have an AI
  pilot. It also keeps the body of a companion in a seat still.
- `craft_stages::vehicles` moves every craft with its handling model. A craft
  without a handling model keeps its speed and its spin.
- `craft_guns::vehicle_weapons` moves the shots of crafts, finds what they hit
  first, and fires the guns whose button is held.
- `craft_guns::vehicle_hits` takes points from the hulls and the parts that were
  hit.
- `craft_stages::vehicle_systems` runs the parts of each craft. The crew shares the
  power, effects start and end, and parts get hot and cool down. The stage then works
  out what the craft can do with the parts that work. After that, crafts dock and leave
  their ports.
- `craft_stages::attach` puts everything that is attached to a craft where the
  craft is now.

The systems of the three stages of space are empty and hold the place of their
stage. `docs/VEHICLES.md` describes vehicles as a whole. The crates for vehicles and space add their own
systems to these stages, in the set `StagePluginSet`, which runs after the
core's system.

The condition `on_authority` is checked before each authority-only system.
The step's reason does not change during a tick, so every check in one tick
has the same result.

The last phase, `Phase::SnapshotPack`, is `world.snapshot()` in `step()`. It
runs after the schedule and has no system, so no stage belongs to it.

To add a system to the tick:
1. Choose its position in the tuple in `build_schedule()` and add it there
   with `staged(system, Stage::X)`. Do not add `.run_if(on_authority)`.
2. Add a row for `Stage::X` to the `stages!` table in
   `crates/sim_world/src/stages.rs`, at the same position. The row names the
   ID, the phase and whether the system runs only on the authority.
3. Add a row at the same position in the list `PINNED` of the approved
   tests (`crates/approved_tests/tests/suite/phase2a1_stages.rs`). The row names the
   ID, the phase, the system and whether it runs only on the authority.
4. Add the row to the table above.

The approved test `stage_order_matches_table` builds the real schedule and
checks that its stages run in the order of `Stage::ALL`. The test
`stages_are_pinned` checks each stage's ID, phase and authority flag
against `PINNED`. The test `built_schedule_matches_stages` reads the built
schedule. It fails when a system has no stage or more than one, when a
system's name differs from `PINNED`, when a system runs under `on_authority`
and its stage is not authority only or the other way round, and when a
system runs under other pause or combat conditions than the ones the
paragraphs above give it.

The built schedule also has 5 points where `bevy_ecs` applies the commands
that systems queued. They are not systems of the game. The same test pins
the stages they follow, in the list `SYNCS_AFTER`. Do not order stages with
`configure_sets(...).before(...)`. An ordering between sets can add a point
where queued commands are applied, and that can change what the sim
computes.

## The core crate
`sim_core` holds the code that would be the same in a game that is not
KOTOR. It knows nothing of KOTOR or Jedi Academy. The mod host will depend
on it, and so does `sim`, so both use the same types without the mod host
depending on `sim`. The crate holds these items:
- The byte form, which is `DecodeError`, `Writer` and `ByteReader`
  (`sim_core::wire`).
- The random number generator `SimRng` and its helpers (`sim_core::rng`).
- The vector and angle functions (`sim_core::math`).
- The entity ID `SimId` and the snapshot hash `SnapshotHash`.
- The mod hooks' traits and the ordered hook list (`sim_core::hooks`, see
  "Hooks" below). The hooks' flat values are in the crate `mod_abi`, which
  `sim_core::hooks` re-exports.

The stages `Stage` and `Phase` stay in `sim`, because their variants name
the systems of KOTOR's tick.

`sim` re-exports each of these items at its old path, so `sim::SimId`,
`sim::math::scale` and `sim::rng::hashed` still work. Some code stays in
`sim` although it looks generic. `sim::wire::Reader` wraps a `ByteReader`
and adds the versions of the stored formats, which `sim`'s build script
writes. The tick rate types in `rate.rs` read `rules::engine::tick`.
`sim::math` re-exports `collision::trig` beside the functions of
`sim_core::math`.

`sim_core` depends only on `mod_abi`, and `mod_abi` has no dependencies.
`mod_abi` builds without `std`, so that a WASM mod can depend on it
(`docs/WASM.md`). The small functions of both crates are marked
`#[inline]`, because the release build has no link-time optimisation and
`sim` calls them across the crate boundary on every tick.

The table `rules::audit::FIREWALLS` lists each crate whose dependencies are
checked, with the dependencies it may name. `cargo xtask publish-check` and
the approved test `phase2a1_sim_core` parse the crate's `Cargo.toml` as
TOML. They fail when any dependency table names a crate that the line does
not allow. A dependency table at the top of the manifest and one inside a
`target` table both count. A dependency renamed with a `package` key counts
by its real name, also when the rename is in the workspace's own
`Cargo.toml`. The rules audit (`rules::audit`) scans `crates/sim_core/src`
and `crates/mod_abi/src` as well as `crates/sim/src`, so a number the game
plays by cannot hide in the core crates.

## Hooks
A mod changes the fight through hooks. A hook is a plain function or a
boxed closure behind one of five traits in `sim_core::hooks`. `sim::hooks`
re-exports them and holds the world resource `Hooks`, which has one ordered
list (`HookList`) for each kind.

| Kind | Signature | Where it runs | What it may change |
|---|---|---|---|
| `DamageHook` | `on_damage(ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod)` | `combat::damage::assess_with_rules`, on each hit that is not refused and is not the story's death (`EffectDeath`), after the first-party multipliers have made the damage final. `world::harm::hurt` passes the target's running lasting effects. `world::objects::objects` passes none, because a door or a placeable has no effects. | The damage, scaled by a factor between 0 and 4 times. The host lowers the factor to 4 times after each hook. One lasting effect of a kind mods may use to put on the target, which `hurt` puts on when the blow was not parried and the target still stands. The host refuses a status request whose spell row is a first-party Speed, Protect or Absorb toggle. |
| `StatusEffect` | `tick_all(now_ms: u64, dt_ms: u32, entries: &mut [StatusEntry], out: &mut [StatDelta])`, or the provided per-entry `tick(entry: &mut StatusEntry, now_ms: u64, dt_ms: u32, out: &mut StatDelta)` | `world::harm::hurt`, once a step, just before the effects are settled (`combat::effects::settle`). Each hook is called once with every running lasting effect of every living character, in the order of the characters' IDs and then of the slots. Each entry has the bearer's ID. | The slot's `amount`, `of`, third integer and end, kept only for the kinds mods may use. When several mods have a status hook, a later hook sees what an earlier hook wrote into the entries, and the host keeps only the allowed changes at the end. The bearer's vitality and Force points, at most 100 points each way a step for all its effects and all hooks together, never below 1 vitality point and never past the most of the bearer's sheet with its effects (`sheet_now`). |
| `PowerEffect` | `apply(ctx: &CastCtx, out: &mut EffectCmds)` | `world::scripts::scripts`, on each cast of the step, after every cast's impact script has run. A power that the engine casts by its shape sends a cast there when its row has an impact script, so the hook then runs after the shape too. A mod's row that a mod gave a shape (`powers/*.toml`) and no impact script, such as the sample Storm Bolt, sends its cast to the power hooks alone, once when the cast is paid. For a held power that is the step the channel starts. Its cast names the characters the power reached in that step, and the first of them, or the grip's victim, is the character aimed at. A first-party row with no impact script runs no power hook. The casts of items, such as medkits, stims and grenades, run no power hook, because no Force power menu offers their rows. | At most 8 commands for each hook, in a list of its own: deal damage of a type 0 to 12 or untyped, add a lasting effect of a kind mods may use, remove a lasting effect by its ID, and push. The host refuses a removal that names the poison ID or an item energy shield's ID. A command may name only the caster, the character aimed at and the characters the cast caught. The commands become effects in the scripts' list of applied effects, so the next step's `hurt` applies them as it applies a script's. |
| `SaberMove` | `eval_move(actor: &MoveActor, out: &mut MoveMod)` | `hooks::MoveSite::eval`, at three places. `motion::saber` runs it when a character starts a lightsaber move, and a start or an attack is held for `swing_time_permille` thousandths of its time. `world::sabers` runs it when a blow is dealt, and the blow's cadence, which its damage follows, is scaled by `damage_permille`. `world::sabers::duel` runs it for the blocker when a lightsaber blow meets a blade. The exchange (`duel::exchange::resolve_with_rules`) scales the block's cost by `block_cost_permille` before it decides whether the block is a parry or an empty block. A block of at least 1 point still costs at least 1 point. Blocks of blaster bolts and of beasts' attacks are not scaled. `MoveActor` has the character's ID, the move's number, the stance set's number and the base style's number. | The three factors of `MoveMod`, in thousandths. Each starts at 1000. The site holds each between 500 and 2000 after each entry, before the next entry runs. |
| `AiTactic` | `score(view: &AiView, out: &mut TacticBids)` | `world::minds::run_chooser`, each time a character chooses a power, an item or a grenade of its own, when the character could cast at least one power now. A character with no such power runs no tactic hook. `AiView` has the chooser's ID, its target's ID, and up to 16 characters: the chooser itself first, then the living foes and allies it sees, nearest first. A foe or an ally counts as seen when it stands within the chooser's sight range, the chooser has a line of sight to it, and the chooser spots it if it is in stealth mode. These are the rules the chooser uses to pick its own foes. Each character has its ID, its distance in metres, its vitality in thousandths of its most, up to 8 power rows of the lasting effects running on it, and the milliseconds left of each row's last effect. Each row is listed once, however many lasting effects it applied. A bit of `hooks::status` is set for each of the engine's own effects on it: Valor, Energy Resistance, Slow, a stun, a knock-down, Burst of Speed, Force Armor and Force Absorb. | At most 8 bids, each a power row, a score in thousandths and a tag. A score above 1000 counts as 1000, which is the highest score the engine's own choices reach. A bid counts only when the chooser can cast its row at its target now, and when the engine's own checks do not refuse it (`choose::bid_refusal`). The engine refuses a power used on enemies when the chooser has no target, a droids-only power at a target that is not a droid, a disable that is not made for droids at a droid, a disable at a target that is already stunned, knocked down or slowed, and Throw Lightsaber at a target within the reach of the chooser's weapon. It refuses a buff that already runs, a heal or a buff that does nothing for the chooser's body, a heal when no living character it would heal is hurt, and a bid that scores below `ai.choices.threshold`. Only a bid that would replace the engine's own choice (`choose::bid_wins`) enters the ranking. The highest qualifying bid wins. Of qualifying bids with the same score, the bid from the mod with the lowest load index wins, then the bid with the lowest tag, then the bid made first. A heal comes before every other kind of choice, as it does in the engine's own ranking. A bid that is not a heal never replaces a heal the engine chose, so it cannot block a lower-scoring heal bid from replacing that heal. A heal bid replaces any choice that is not a heal. Between two heals, or two choices that are not heals, a bid replaces the engine's choice when its score is higher than that choice's score in thousandths. Any accepted bid replaces no choice. The engine never casts a power that only its script casts while a lasting effect of that power runs on the target (`choose::repeats`). A bid may cast such a power again once every lasting effect of it on the target ends within 1000 ms (`hooks::RENEW_WITHIN_MS`). |

A list runs its hooks in the order of their `HookKey`: the priority
first, lowest first, then the mod's load index, then the entry ID. The
mod's load index is its position in the profile's load order, the order in
which the profile merges its mods. A list refuses a
second hook at a key it already has, so two hooks never tie.

The level's mod styles (`combat::saber::styles`, `styles/*.toml`) run at
the lightsaber move site as entries of the same order. Each style has a
key with priority 0, its mod's position in the profile's load order, and
its place in its mod's files. `MoveSite::eval` merges the
styles and the `SaberMove` hooks by key, so a code hook with a lower key
runs before a style and one with a higher key runs after it. A style
scales the factors only for a character in its stance set and its base
style. A site with no style and no hook asks for the length of both lists
and does nothing else.

A level carries its profile's mods (`Level::with_mods`, a
`hooks::ModHooks`), and every world built in the level starts with their
hooks (`SimWorld::from_snapshot_with_rules`). A level change takes the new
level's hooks. `docs/WASM.md`, section "Mods in a profile", says where the
game loads them. `SimWorld::set_hooks` replaces a world's hooks outside any
step, which the probes use. No system changes the hooks during a tick,
because every system reads `Res<Hooks>`. The hooks are not part of a
snapshot or a save, and a level's mods are not part of its digest. A world
built from a snapshot, a save or a recording gets its hooks from the level
it is built in.

A prediction step runs four of the five hook sites not at all. The status
and damage hooks do not run, because `world::harm::hurt` and
`world::objects` return at once in a prediction. The power hook does not
run, because `scripts::scripts` runs only on the authority. The enemy
tactic hook does not run, because `minds::think` runs only on the
authority. The lightsaber move hook does run in a prediction, in
`move_actors` and in `sabers::sabers`. A client's rewind therefore runs
every lightsaber move hook again for each tick it steps again
(`docs/wasm-host-findings.md`).

With every list empty, each hook site asks `HookList::is_empty` once and
does nothing else. The site does not build the slice of lasting effects
either, and the enemy tactic site does not build its `AiView`. A world with no hooks therefore steps bit for bit as it did before
hooks existed, and the replay corpus checks that.

The values that cross into a hook are `#[repr(C)]` structs of plain
numbers and fixed arrays, or slices of them. They live in the crate
`mod_abi`. They refer to no ECS type, no `String` and no `Vec`, so that the
mod host (`wasm_host`, `docs/WASM.md`) can copy them into a WASM module's
memory. The approved test `phase2a3_mod_abi_layout` pins their layout.
The kinds a hook writes back (`CmdKind`, the `modifies` of a status) are
plain bytes, and the host refuses a byte it does not know.

A mod may use these kinds of lasting effect (`sim::hooks::MOD_MODIFIES`): Ability, Defence, Save, Attack, Damage, Resistance, Damage Immunity, Speed, Skill, Force Resistance, Force points, vitality, the effect icon and concealment. The host refuses every other kind, such as Faction, a KOTOR state and Fury, because those change parts of a character that only the engine may set. A mod's effect adds between 0 and 100 Force points or vitality points. The host refuses a lasting effect with a duration of 0.

### Rules for hook authors
- A hook must be deterministic. It may read only its arguments and the
  numbers it captured when it was registered, such as a mod rule read with
  `rules::RuleBook::mod_number`. It may not read a clock, a random number
  generator of its own, a file, the network or a global that changes.
- A hook must give the same answer on every machine. The rules of
  "Rules every system keeps" above apply: integer arithmetic where it can,
  and floats only through `+ - * /`, `sqrt`, comparisons and rounding.
- A hook runs on every peer where its site runs on every peer. The damage
  and status sites run in `hurt` and the door and placeable site in
  `objects`, which run on the authority and in replays and not in a
  client's prediction. The power site runs in `scripts`, and the enemy
  tactic site in `minds::think`. Both run only on the authority. The
  lightsaber move site runs on every peer that runs the motion step or the
  blades step. Every peer
  and every replay must therefore register the
  same hooks in the same order, or their worlds part.
- A hook keeps no state of its own between calls. State that must last
  goes either in a lasting effect's slot or in a declared mod component
  (`[components.<id>]`, `sim::components::ModComponentTables`), which the
  snapshot keeps.
- Prediction rule: `SaberMove` runs on both host and predicting clients, so it
  may read only `all_peers` component rows. `ComponentTick` runs on the host
  only (never under `StepReason::Predict`), and `authority_only` components
  stay off the wire and out of `Parts::hash`.

## Cells
Every KOTOR module that the party enters gets a numeric cell ID (`sim_core::CellId`), stored in `Place::cell` beside the module's name. The current module is the one active cell, and each module in `Snapshot::stash` is a dormant cell.

A new game starts with `Snapshot::next_cell` at 0. The first time `install::assemble` installs a module, it assigns `CellId(next_cell)` and raises `next_cell` by 1. When the party leaves that module, its `Stashed` entry keeps its `Place::cell`. Returning to the module reuses that same cell ID instead of handing out a new one.

Snapshots and saves from before cell IDs were added receive deterministic cell IDs when they are decoded: each stashed module gets an ID in its stored order starting at 0, and the active module gets the next ID. Because a converted save and a freshly played game can number the same modules differently, level matching (`Place::same_level`) ignores `Place::cell`.

`Snapshot::cell_of` and `Snapshot::module_of` (and the matching methods on `SimWorld`) translate between module names and cell IDs across both the active cell and dormant cells. Script state (`script.left`), fog of war (`explored`), and the story's visited map stay keyed by module name; the cell ID is a second identifier for a module and does not replace its name.

### Cells that turn and move
Each cell of a universe has a frame (`sim_core::CellFrame`). The frame says where
the cell's own coordinates lie. Its origin is a whole number of millimetres plus 0
to 999 micrometres on each axis, seen from the parent cell. Its rotation is a
fixed point quaternion (`DetQuat`). `Universe` uses only `+`, `-`, `*`, `/` and
square roots for these, so every computer gets the same numbers.

A frame can follow a craft (`FrameMotion::Anchored`). The inside of a ship is such
a cell, and the ship itself flies in another cell. The floor of the inside stays
level for everybody who walks in it, however the ship turns, because the
characters are simulated in the coordinates of the inside.

A portal joins two cells. `Portal::rest` has one conversion for each direction,
with a rotation. When one of the two cells moves, `Portal::placed` works out the
conversion of this tick from it.

A dormant cell keeps its frame. When the craft that a frame follows is gone, or
its cell is stored, the frame stays where it is.

### Doorways between docked ships
Two crafts that are docked get a doorway between their insides
(`crates/sim/src/universe_docks.rs`). The doorway is a portal that nobody adds by
hand. It follows from the two crafts alone, so a loaded game has the same one. It
is closed while the port still draws the ship in, and it goes away when the ship
leaves.

### Seats inside a ship
The inside of a ship and the ship are different cells, and the seats belong to the
ship. A character who sits down moves from the inside to the ship's cell, and a
character who stands up moves back (`crates/sim/src/universe_aboard.rs`). This
happens at the start of the tick, before the cells are stepped. The places in the
vehicle's record are right in both cells, because the middle of the inside is the
middle of the ship.

## The parts of an engine
A program puts its simulation together with `sim_world::EngineBuilder`. Each crate
has a function that adds what it has. `combat_builtin`, `vehicle_builtin`,
`space_builtin` and `space_kotor` are the four crates of kjk that do this.

- `plugin` names the crate and gives its version. Two players with different
  versions cannot play together. The name starts with the name of the project,
  such as `kjk.vehicles`. The same name cannot be added twice.
- `several_cells` in the description of a crate says whether it works when several
  areas are active at once. A program that wants several areas does not start with a
  crate that does not, and the message names the crate.
- `stages` adds systems to the stages in the table above. The same object can also give hooks
  (`SimPlugin::hooks`). `NativeHooks` has one field for each function that a WASM module can offer,
  so a crate can do everything that a mod can do, such as changing damage or prices, hearing events,
  working at a fixed rate, and keeping values, tables and components in the save. The hooks run in
  the same places and with the same limits as those of a mod.
- A crate offers services with `NativeHooks::services`. Mods and other crates ask them by the name
  of the interface, such as `my_crate.prices@1`. A mod that offers the same interface goes before
  the crate. A mod does not name the interface of a crate in `[requires].interfaces`, because the
  profile knows only the interfaces of mods. It asks `service_has` instead. A crate asks services
  with `sim_core::services::Services`.
- `NativeHooks::schema_version` is the version of what a crate keeps in the save. When a save has a
  lower version, `NativeHooks::save_upgrade` converts it. A save with a higher version is refused.
  A crate with the version 0 does not appear among the mods of a save.
- `NativeHooks::players` is a rule that only a crate can give. It says how players in different
  groups stand to each other, and it takes the place of the key `players` under `[session]`. It
  knows the two characters, their groups and the area. The host asks it, and the answers travel to
  the clients in the snapshot. When several crates have such a rule, the first one counts.
- `combat_mode` adds a combat mode.
- `registry` returns the registry of another API crate, such as the handling
  models and AI pilots of `vehicle_api`, and the generators of star systems of
  `space_api`. `sim_world` does not have to know these crates.

A project outside kjk can leave out one of these crates or add its own, and it does
not have to change a file of kjk for that. [`modding-sdk/native/README.md`](modding-sdk/native/README.md)
explains how it makes its own game, kjk Studio and server with them.

Only the programs and the crate with the checks (`vehicle_probes`) name these
crates. The library of the game (`crates/game`) and the
library of the editors (`crates/studio_core`) work with every engine, and also with one
that has no vehicles and no star systems. The crate `content_catalog` makes the vehicles
and the star systems of a level from the records of the engine and of the mods.

The programs `kjk` and `kjk-studio` have two features for the crates. Both are on by
default.

- `vehicles` adds the vehicles and ships of kjk (`vehicle_builtin`).
- `space` adds the star systems of kjk (`space_builtin`) and those of KOTOR and KOTOR 2
  (`space_kotor`). It turns on `vehicles` too, because the traders in the star systems fly
  the ships of kjk.

The command `cargo build -p launcher --no-default-features --features combat-rtwp` builds
kjk without both of them.

## Areas
The files of `crates/sim/src` belong to five areas. `data/sim-areas.json`
lists the files of each area.
- `combat` is the combat rules. It contains `combat/` and these systems of
  `world/`: `sabers`, `strikes`, `grapples`, `powers`, `firing`, `bolts`,
  `harm`, `feat_styles`, `stances`, `minds` and `falls`.
- `move_ja` is the movement and animation taken from Jedi Academy. It contains
  `motion/`, `moves.rs`, `walk.rs`, `skeleton/` and `world/movement.rs`.
- `world_kotor` is the game of KOTOR around the fights. It contains the
  scripts, modules, items, pazaak, minigames, traps, stealth, levels and
  the world systems that serve them. The combat arena and the console's
  cheats (`world/arena.rs`, `world/arena/edits.rs` and `world/cheats.rs`)
  are here too, because they make creatures from KOTOR's templates.
- `vehicles` is vehicles and ships. It contains the files `world/crafts.rs` and
  `world/craft_*.rs`, and the three files that join a ship with its inside
  (`universe_aboard.rs`, `universe_docks.rs` and `universe_riders.rs`).
- `shared` is the crate root, the world itself (`world.rs`,
  `world/state.rs`, `world/level.rs` and `world/stages.rs`), the snapshot,
  the save and replay formats, the input and the other small modules that
  every area uses.

A file is a probe file when a part of its path is `probes` or ends with
`_probes`. The files that `data/sim-areas.json` lists under `probes` are
probe files too. They are `trace/`, `measure.rs`, `scaling.rs`, `probe.rs`
and four modules that `sim` compiles only with the `probes` feature. Probe
files have no area, because a check may reach anywhere.

`sim_core` has no areas. Everything in it is shared, and it cannot refer
to `sim` at all. A path to `sim_core` is a path to another crate, so the
counter does not see it.

The approved test `sim_area_edges` counts how many files of each area refer
to each other area. A file counts once for each other area it refers to.
The counter reads each file with the Rust parser `syn`. It first removes
every item, statement, struct field, enum variant, match arm and list
element marked `#[cfg(feature = "probes")]`. A mark in any other place
fails the test, because the counter cannot remove it. Comments and the
text of strings are never read as paths.

The counter then reads the paths in `use` lines, in code and in the bodies
of macros. A path counts when it starts with `crate`, `super` or `self`,
with a child module of the file's module, or with a name that the module
imports with `use`. The counter follows each imported name to the module it
comes from. For example, `lib.rs` has the line `pub use world::party;`, so
the path `crate::party::Party` counts as a reference to `world/party.rs`,
which is in `world_kotor`. The modules that a path passes through count
too. `crate::motion::HALF_WIDTH` therefore counts as a reference to
`motion`, although `motion` imports the constant from the crate
`collision`. A path that names the crate root and then a name that
`lib.rs` neither declares nor imports fails the test.

On 2026-12-05, before vehicles, the counts were these:

| From \ to | combat | move_ja | world_kotor | shared |
|---|---|---|---|---|
| combat | - | 28 | 17 | 48 |
| move_ja | 9 | - | 3 | 12 |
| world_kotor | 43 | 16 | - | 70 |
| shared | 14 | 6 | 16 | - |

`data/sim-area-edges.json` pins the counts between `combat`, `move_ja`,
`world_kotor` and `vehicles`. A reference into `shared` or out of it is not
pinned. The test fails when a count is above its pin. A new reference from
one area to another needs a reason in the pull request description, and
the pull request raises the pin by hand. The test also fails when a count
is below its pin. The author then lowers the pin, so that the pin is always
the real count. The long-term direction is for `move_ja` to refer to no
other area.

A glob import of a module of the crate, such as `use super::*;`,
`use crate::world::*;` or `pub use {firing::*, level::*};`, hides which
names a file uses, so the counter cannot see them. The same file lists the
24 files that have such an import, and no other file may have one. A glob
import of an enum's variants or of another crate is allowed.

To write both JSON files again after a change, run the test. When it fails,
it prints the counts of today in the form of `data/sim-area-edges.json`.
A new file gets an area by an entry in `data/sim-areas.json`. An entry that
ends with `/` names a module and every module under it. Any other entry
names one module. `lib` is the crate root.

## Cross-platform check
The workflow `sim-determinism` compares the results of Linux and Windows on x86-64
with those of Linux and macOS on ARM. A pull request compares Linux on x86-64 with macOS on ARM.
All four are compared for each push to `main`, when somebody starts the workflow by hand, and for a
pull request with the label `cross-os`. The workflow makes the same run as below, and also the run
of a ship (`cargo run -p vehicle_probes --example voyage`). The ship's run ends with a
drive of 10 seconds for each of the other handling models. These are `hover`,
`atmosphere`, `wheeled`, `walker` and `rail`.

The approved test `sim_determinism` (docs/TESTS.md) runs the same run as
`kjk sim determinism` and requires its final hash to be the one pinned in
`bumps/SIM_HASH`: on Linux at every push to main and
pull request (`cargo test --release -p approved_tests`, no Bevy), on Windows and macOS
in the manual workflow, on the 1st of each month and when started by hand. When the sim changes on purpose, run
`kjk sim determinism` on one machine and put its `final` hash in both files
in the same commit; a change that moves the hash without meaning to is a
determinism bug. Locally, `kjk sim determinism --expect <hash>` checks it.

That run builds no level from the games' data, so the code that does is
guarded by clippy instead: every crate that decides sim state or a level's
digest (`sim`, `sim_core`, `sim_world`, `collision`, `collision_odyssey`, `session`,
`script_ncs`, `asset_odyssey`, `fmt_odyssey`, the crates `combat_*`, `vehicle_*` and
`space_*`, and `server_port`) has a `clippy.toml` refusing the
platform's `sin`, `cos`, `tan`, `acos`, `atan2`, `hypot`, `powf`, `exp` and
`ln`, which round their last bits differently between C libraries. A
level built with them had another digest on Windows than on macOS, and
the Mac's saves were refused there. `collision::trig` is the portable
trigonometry; `sqrt` and `+ - * /` are exact everywhere.

A project that builds on kjk and has native crates of its own can copy
[`modding-sdk/native/clippy.toml`](modding-sdk/native/clippy.toml) next to the `Cargo.toml` of each crate that decides
sim state. `cargo clippy` then refuses the same functions there.

An update of some dependencies can change a hash although no code of kjk changed.
These are Wasmtime (docs/WASM.md, "Wasmtime"), the functions in `collision::trig` and
`collision::libm`, and `lz4_flex`, whose sizes decide which form of a message is sent.
After such an update, the workflow `sim-determinism` has to pass, and `kjk net probes`
has to pass because it has the limits for the sizes of messages.

## Render reads no authority state
Structural: outside `sim` the world, its components and `advance` do not
compile (E0616, E0603, E0624), and a `Snapshot` cannot be forged (E0451).
In `kjk`, `sim_host` keeps the `SimWorld` in a private resource and
publishes `PresentedSnapshot`, made of the snapshots the player's own
network client rebuilt (`solo`, docs/NET.md); `sim_view` draws from that.


## The step thread
A live game's frame hands every tick that is due to a thread of its own
(`game::sim_worker`), and the main thread draws while the sim steps. This
is the default since 2026-11-18
(https://github.com/kjk-engine/kjk/issues/395). It puts the view a frame
later, which is about 8 ms at 120 frames a second. The owner judged it in
a blind test on 2026-11-18. They played the same fight in Anchorhead with
it on and with it off. They felt the same responsiveness both ways, and
they noticed a higher frame rate with it on. On the owner's PC (an RTX
4080 and an i7-8700K), big fights ran 37% to 71% faster with it on. The
Jekk'Jekk Tarr cantina went from about 49 to 80 frames a second, the
Refugee Quad from 49 to 84, and Anchorhead from 51 to 70. Those fights
were measured before `kjk bench` could repeat a fight, so the fight with
the step thread on was not the same as the fight with it off.

`KJK_STEP_BATCH=off` turns it off for the run. Every frame then steps all
but its last tick itself, and hands only the last to the thread. Every
frame did this before 2026-11-18. At 40 frames a second that is 2 ticks
of every frame on the main thread.

With it on, a live game's frame does not step the world itself. The frame
makes the commands of every tick that is due, at most 8, and hands the
ticks with the world to the thread. The thread steps them in order
while the frame draws. The next frame takes the
world back first, and then records each tick, tells the session of it and
shows it, in order, as if it had stepped them itself. Whatever must read
the world sooner (a save, a dump, the session's end) waits for the thread
(`Authority::settle`).

- **What the player sees** is the time of the frame before, less one tick.
  The frame blends the two newest ticks by the clock of the frame that
  handed them over, so the view moves evenly whatever number of ticks each
  frame has. The view is one frame and 8 ms behind the clock, which is
  33 ms at 40 frames a second. With `KJK_STEP_BATCH=off`, a slow frame
  shows the ticks it stepped itself, 16 ms behind the clock.
- **A tick that holds the world** ends the thread's work: a tick that calls
  a break, or one that asks for a transition when the session installs
  modules. The thread steps no tick after it. The clock goes back to that
  tick, and the players' actions taken for the ticks after it wait for the
  next tick (`Solo::unstepped`).
- **A frame steps all but its last tick itself** when a tick's command
  depends on the tick before it, as every frame does with
  `KJK_STEP_BATCH=off`. This happens when a pilot or a minigame's bot
  drives, when a break holds at the frame's start, or when a transition
  failed to plan and the steps still ask for it. Only the last tick goes
  to the thread then.
- **A host that players can join over the network** hands every tick to
  the thread too. The thread takes the guests' commands for a tick from
  the server just before it steps that tick, so the guests' commands keep
  the time they had to arrive.
- **A replay, or a time held by `anim`,** steps every tick in the frame, so
  the frame shows the moment it holds. A guest steps its own world beside
  its frames (docs/NET.md).
- A human player's keys are read once a frame, so every tick of a frame
  gets the same keys either way. One thing is decided once a frame:
  whether a shared Block and alternate attack button blocks, by what the
  character held when the frame began.
- A dump's `sim` fact counts the ticks stepped
  each way: `ticks_on_main_thread` and `ticks_on_step_thread`.

### Frames that do not wait for the step thread

Since 2026-11-29 a frame does not wait for the step thread to finish its
ticks before it draws. `KJK_STEP_ASYNC=off` turns this off for the run.
Every frame then takes the world back before it draws, as described
above. `KJK_STEP_BATCH=off` turns it off as well.

The main thread keeps the `SimWorld` checked into `game::sim_worker` instead of waiting in `Authority::settle`. It queues up to `MAX_CATCH_UP` (8) ticks, drains completed ticks without blocking, and interpolates between neighbouring landed ticks along a monotonic `ViewClock`. The clock never extrapolates past the newest landed tick.

When the step thread had nothing left to step as the frame began, the frame waits up to 2 ms for the ticks it has just queued. It waits only when the recent ticks' step time says they can land within those 2 ms, so a slow step thread is never waited for. Once every queued tick has landed, the frame draws the newest tick interpolated with the clock's fraction of a tick. The picture then trails the newest input by one tick, which is 8 ms at 125 Hz (issue 946). Measured on 2026-12-04 at 51 frames a second, a frame with `KJK_STEP_ASYNC=off` trails it by one frame and one tick, and a frame with `KJK_STEP_BATCH=off` by two ticks.

When the ticks have not all landed after 2 ms, or the frame did not wait, the clock trails issued simulation time by the recent frame cadence plus 1.5 ticks. The cadence is the second longest of the last 16 frame times. An uneven but steady cadence, such as VSync or ProMotion mixing 16.7, 25 and 33.3 ms frames, is covered by it. A single hitch is not, so one frame of 70 ms does not make the picture trail by 70 ms for the next 16 frames. The picture holds on the hitch itself, because nothing newer has landed. It then catches up at up to 20% faster than real time. A frame whose wait runs out holds the same way.

The clock goes back to drawing one tick behind issued time only after every frame of the last 100 ms has had all its ticks land. It moves there at up to 20% faster than real time, so the picture does not jump ahead after a hold. Some frames alternate between waiting and not waiting. This happens when the ticks' expected step time sits near 2 ms, or on a display faster than 125 Hz, where the frames with no tick due have nothing to wait for. Those frames keep trailing by the cadence, so the picture neither holds on each frame that did not wait nor speeds up on the next one.

The frame rate rises most where the step thread cannot keep up with the
clock. All of these runs were headless at 1280x720 on the `low` preset,
with the queue off and on in turns.

- On a GTX 1650 with a Xeon E5-2620 v4, the Jekk'Jekk Tarr fight
  (`crowd_brawl`) went from 7.5 to 23.0 frames a second and the
  Anchorhead fight (`anchorhead_brawl`) from 12.9 to 17.3. On an RTX 4080
  with an i7-8700K, the two fights' frame rates rose by 1% and 6%, and
  their slowest 1% of frames went from 34.8 to 58.0 and from 45.0 to 64.4
  frames a second. These runs were made on 2026-11-28, before the queue's
  cap and the view's clock were changed for a slow step thread
  (https://github.com/kjk-engine/kjk/pull/838).
- On an M4 Pro on 2026-11-29, while other programs were compiling, the
  step thread kept up in the bench's scenes, and the frame rate was the
  same either way: 181 and 179 frames a second in `crowd_brawl`, 123 and
  125 in `anchorhead_brawl`, 552 and 548 in `cantina` (the median of 6
  runs each). The picture was 12 to 15 ms behind the clock on average and
  never more than 77 ms.
- On the same M4 Pro, an Anchorhead fight with 160 foes in place of 40
  ran at 15 frames a second with the queue off and at 82 with it on (the
  median of 5 runs each). The step thread could not keep up in either
  case. It stepped 60 ticks a second with the queue off and 53 with it
  on, where the clock asks for 125. So the fight played 13% slower with
  the queue on, while the picture moved five times as often.

A fight that the step thread cannot keep up with still plays in slow
motion. The queue changes how often the picture is drawn, not how fast
the world is stepped.

When the step thread runs slower than real time across multiple frames, the queue cap tightens to the measured landing rate plus one tick to limit latency. Under saturation, `ViewClock` advances at the measured landing rate behind the newest landed tick so frame motion stays smooth.

Co-op hosts use the same queue. The step thread pulls live guest commands right before each tick, delivers screen, sound, and explosion notices ahead of the snapshot, publishes the finished snapshot directly into the shared server, and wakes `net_thread` immediately.

When leaving async queue mode for breaks, menus, holds, transitions, saves, or shutdown, the host checks the world back out, ingests remaining ticks in order so replays stay bit-exact, and slews smoothly up to settled time. Dumps and traces report additional counters in this mode.

- `step_async` records whether the async queue is enabled.
- `wait_ms_total`, `wait_ms_max`, and `wait_frames` measure blocking waits on the step thread.
- `frames_without_new_tick_while_due`, `view_held_frames`, `max_queue_depth`, and `cap_hits` track queue saturation and presentation holds.
- `picture_age_ms_mean` and `picture_age_ms_max` report presentation lag behind issued simulation time.
- `step_busy_share` measures the step thread's active wall-time share.
- `KJK_PERF=1` emits `sim.step` counters and `sim.wait` trace spans.

## Commands
```bash
kjk sim determinism [--ticks 10000] [--hz N] [--seed N] [--pilot N] [--expect HASH]
kjk sim probes [--only GROUP,CASE]   # groups: the list in crates/kjk/src/sim_probes.rs (containers, falls, party, dual pistols, …)
kjk sim record run.kjkr [--ticks N]  ;  kjk sim replay run.kjkr
kjk sim save s.kjkv --ticks 5000 --then 5000  ;  kjk sim load s.kjkv --then 5000
kjk sim rates [--hz 20,40,60,125] [--entities 8,256,2048] [--rounds 5]   # use --release; 1 s warm-up, the median of the rounds
kjk sim skeleton [--saber single_1]   # blades vs Ghoul2 and the renderer (SKELETON-SIM.md)
kjk sim view [--replay file] [--headless --cmds 'wait 3s; dump; quit']
kjk play …   # the player on a stage (docs/MOVEMENT.md); same host
```
A recording made on an arena stage (`kjk play --stage arena@302nar`) is
replayed in the level that stage makes, because the module alone does not
make that level. `KJK_REPLAY_STAGE` names the stage for `kjk sim replay`.
`KJK_REPLAY_HOSTILE` names the creatures that `--hostile` turned against
the player when the recording was made, separated by commas. With
`KJK_REPLAY_TIMES` set to a file name, the replay also writes into that
file each tick's number and the microseconds since the tick before it,
one tick a line. A tick after a checkpoint also counts the time to hash
the checkpoint.
An `anim <seconds>` command holds the host's clock: it steps up to that
time, so a scripted `kjk play` shot shows the same moment every run.
Each writes `facts.json` into a run folder; `view` also writes the session's
`inputs.kjkr` and `end.kjkv` there, and puts a `sim` block in dumps.
