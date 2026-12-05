# What Sith Bleed cannot do yet

This file lists what the Sith Bleed sample mod cannot do with the mod SDK, and where the engine decides it today. The probe group `kjk sim probes --only "sith bleed"` (`crates/launcher/src/sith_bleed_probes.rs`) tries each part of the gate "add one complete Force power using only the SDK". A check that fails because the engine lacks something is marked as expected to fail. Such a check fails the run as soon as it passes, so the change that closes a gap must also remove its marker. A marked check asserts only the one thing this file names as missing. If a marked check cannot get as far as that assertion, for example because a scene brought no lightsaber hit, the check fails the run and is not counted as expected to fail.

Every check passes, and no check is marked. That meets the gate of Phase 2A.2: one complete Force power added with the SDK and hooks. Since PR 2A.3b the mod's damage hook is its own WebAssembly module, which kjk loads with the profile.

The probes copy the mod's folder to a scratch folder, build its module there with `kjk mod build`, and load the copy as a `mod_folder` layer over the clean KOTOR 2 install. Without the Rust target `wasm32-unknown-unknown` every check is skipped and says why. The install's own Override folder and the Steam Workshop are left out. The power is cast at a guard in Telos station's residential module (`202tel`).

## The checks

| Check | Result | What it shows |
|---|---|---|
| `row` | Passes | The merged `spells.2da` has the row `SITH_BLEED` at row 282, after KOTOR 2's own 282 rows, with the mod's columns. Its prerequisite resolves to Force Wound's row 50. The mod's `poison.2da` row is 13 and its `effecticon.2da` row is 114. The map from install rows to the engine's rows stays the identity. |
| `compiles` | Passes | The script that kjk compiled when it loaded the mod is the same as `sith_bleed.nss` compiled with the row numbers 13 and 114 written in place of `ROW_POISON_SITH_BLEED` and `ROW_EFFECTICON_SITH_BLEED`. |
| `script` | Passes | The mod's folder as the repository keeps it has only `sith_bleed.nss`. The loaded profile serves `sith_bleed.ncs`, which kjk compiled from that source when it loaded the profile. |
| `menu` | Passes | The level's script library offers the row in the hostile Force power menu with its impact script, so the row is a power only its script casts (`Power::Scripted`). |
| `level_up` | Passes | Each of KOTOR 2's nine Force-using classes may pick the power at level 6 once the character knows Force Wound. A class may not pick it at level 6 without Force Wound, and may not pick it at level 5. |
| `level_up_chart` | Passes | On each of the nine classes' level-up charts, Force Wound, Force Choke and Force Kill stay in one row, and the power has a row of its own. See "The level-up chart" below. |
| `on_wheel` | Passes | A Jedi who knows only the power has it on the power wheel. |
| `icon` | Passes | The power's icon (`ip_plague`) is a texture the install serves. |
| `name` | Passes | The power's name is "Force Bleed" and its description is the mod's own, both from `text/strings.toml`. |
| `cast` | Passes | A Jedi who selects the row and presses the power button spends 25 Force points and acts out both of the row's cast animations. The recording replays. |
| `damage_over_time` | Passes | A guard that fails the Fortitude save loses 4 vitality points every second, 12 times. |
| `save` | Passes | A guard that passes the save loses no vitality and shows no icon, although the caster cast the power and spent 25 Force points. |
| `status_icon` | Passes | While the guard bleeds, its snapshot has the effect icon row 114 for 12 seconds. The row is a bad icon with Force Plague's picture, which the install serves. |
| `saber_bonus` | Passes | With the damage hook of the mod's WebAssembly module, as the profile loaded it, a lightsaber hit deals 10% more damage to the bleeding guard than to the same guard with the bleed taken off, from the same snapshot and the same dice. The module gets the mod's number `mods.sith-bleed.saber_bonus` (10) and the row 282 when the profile loads it. |
| `two_mods` | Passes | A second mock mod, loaded after Sith Bleed, has a damage hook that sets every lightsaber hit to twice its damage. It runs after Sith Bleed's hook, so the hit deals twice the hook-free damage whether the guard bleeds or not. |
| `load_order` | Passes | With the mock mod loaded first, its hook runs first and Sith Bleed's bonus applies after it. The bleeding guard takes 2.2 times the hook-free damage. |
| `same_twice` | Passes | The whole lightsaber scene with both mods' hooks, stepped twice from the same snapshot with the same inputs, ends with the same hash. The hash differs from the scene's hash with no hooks. |
| `native_and_wasm` | Passes | The whole lightsaber scene ends with the same hash in three worlds. The first is built from the profile's level with no hook set by the probe, so it runs the hook the profile loaded. The second has the module's hook set by the probe, and the third a native Rust copy of the hook. The hash differs from the scene's hash with no hooks. |
| `status_hook` | Passes | A test status hook that drains 10 vitality points a second while the row's icon effect runs takes 120 points more from the guard over the bleed's 12 seconds. |
| `power_hook` | Passes | A test power hook that deals 7 points to the target of each cast of the row takes exactly 7 points more from the guard. Its second command names a character outside the cast and is dropped. |
| `enemy_casts` | Passes | An enemy Jedi who knows only the row casts it at the player 1.7 seconds into the fight, before the player bleeds. |
| `enemy_waits` | Passes | The same enemy casts the power again only at 13.7 seconds, when the first bleed has ended. Before PR 2A.2d it cast again at 7.1, 12.5 and 18.7 seconds, each time while the player still bled. With a test enemy tactic hook that bids for the row, the enemy casts again at 13.1 seconds, when the bleed has 0.6 seconds left. An enemy that casts the power fewer than twice fails the check. |
| `tactic_bid` | Passes | An enemy who knows the row and Force Shock casts Force Shock first with no hook. With a test enemy tactic hook that bids for the row, it casts the row first. |
| `tactic_tie` | Passes | Two test hooks bid the same score, one for the row and one for Force Shock. In four cases the enemy casts the power whose bid comes from the mod with the lower load index, or, within one mod, the bid with the lower tag. |
| `tactic_refused` | Passes | An enemy at full health who knows the row and Force Cure casts the row first, although a test hook bids the highest score for Force Cure. The engine refuses a heal bid when nobody the heal would heal is hurt. |
| `save_and_load` | Passes | A save made 4 seconds into the bleed is written to bytes, read back and loaded. The guard's vitality then falls exactly as in the game that was never saved, from 284 to 252. |
| `co_op` | Passes | A co-op client rebuilds the bleeding guard from the snapshot codec's keyframe. The client's guard has the same lasting effects, the same poison and the same vitality as the host's. |
| `co_op_builds` | Passes | A second copy of the mod is built with one number of the module's source changed. A host with the first build refuses a peer with the second, and the refusal says "The mod profile and WASM code of the profile's mods differ". A peer with the first build is let in. |
| `replay_profile` | Passes | A recording of the lightsaber scene names the profile's digest, also after it is written and read back. It replays in the profile's level. A level built without the profile refuses it before the first step and says which profile the recording needs. |

The overview predicted that the status icon and the enemy's cast would fail. Both pass. The status icon passes because the script links `SetEffectIcon` to a lasting effect. The enemy's first cast passes because the enemy's chooser already classifies a mod's row from its `spells.2da` facts. The enemy's repeated casts on a bleeding target were the real gap, and PR 2A.2d closed it.

## Gaps the probes found

### The mod's script source was not compiled (closed)

PR 2A.2f closed this gap. kjk now compiles a mod folder's `.nss` files when it loads the profile, and serves the compiled scripts from the profile's top layer. A script that does not compile stops the load with the file's name and the line.

### A Tier-1 mod could not add text (closed)

PR 2A.2f closed this gap. A mod adds talk-table lines in `text/*.toml`, and a record field names a line with a text key such as `@sith-bleed.name`. The sample's row now names its own two lines.

### No hook changed a lightsaber hit's damage (closed)

PR 2A.2c closed this gap. `combat::damage::assess_with_rules` runs the world's damage hooks (`sim::hooks`) on each hit after its damage is final. `world::harm::hurt` passes the target's running lasting effects to them. Since PR 2A.3b the hook is the mod's WebAssembly module, which kjk loads with the profile.

### An enemy cast the power again at a target that already bled (closed)

PR 2A.2d closed this gap. `combat::choose::Mark`, what the enemy's chooser sees of its target, has the power rows of the lasting effects running on the target (`choose::RunningSpells`). `world::minds::choices::Chooser::powers` does not list a hostile power that only its script casts while a lasting effect of its row runs on the target, from any caster (`choose::repeats`). The rule applies to every such row, a mod's or the games' own. The replay corpus of 106 recordings, 28 of them from the KOTOR 2 chain, replays the same with the rule, so it changes no recorded first-party fight.

PR 2A.2d also added the enemy tactic hook (`AiTactic`, `sim::hooks`). A mod's hook sees the chooser itself and the foes and allies that the chooser sees. It sees only the characters within the chooser's sight range, in its line of sight, and spotted by it when they are in stealth mode. For each character it sees the power rows running on it, each row once, with the time left, and the engine's own effects such as Valor or a stun. The hook bids for a power the enemy should cast. The engine refuses a bid that its own choice would refuse, such as a disable at a droid or a heal when nobody is hurt, and a bid below the choice threshold. A bid scores at most 1000 thousandths, and a bid that is not a heal never replaces a heal the engine chose.

### What is still limited

- The damage hook is the mod's WebAssembly module. The status, power and enemy tactic hooks of the checks are still native Rust test hooks in the probes, because the mod does not need them.
- A bid can only name a power the chooser could cast at its current target now. A hook cannot pick another target.
- A bid may cast the row again only when every lasting effect of the row on the target ends within 1 second. The engine's own choice still waits until the bleed has ended.
- The enemy waits only while a lasting effect of the row runs on the target. A mod row whose script deals its damage with no lasting effect, for example a poison with no icon, is cast again as before.

## The level-up chart

The level-up screen's power chart (`sim::levels::Classes::power_chart`) puts each power in a row of three. The second power of a row needs only the first, and the third needs the first and another power. In KOTOR 2, Force Choke (row 9) needs Force Wound (row 50), and Force Kill (row 32) needs both. The mod's power (row 282) needs only Force Wound too.

Before this was fixed, the chart took the last power that needs only the first as the second. That was the mod's row 282, so the chart showed Force Wound, Force Bleed and Force Kill in one row. Force Choke then began a row of its own, with Force Kill a second time after it. The fix is in `sim::levels::chain`. The chart now takes as the second power the one that the third power also needs, when there is one, and the last power needing only the first otherwise. The mod's power then begins a row of its own. Without mods, the feat chart and the power chart of every class of KOTOR 1 (9 classes) and KOTOR 2 (17 classes) are the same as before the fix. The check `level_up_chart` shows the fix with the mod, and the `power_chart` check of `sim::feats::probes` shows it with no install.

## Gaps found outside the probes

- **A rule file could not define new numbers (closed).** Since PR 2A.2f a mod's rule file may define its own numbers under `[mods.<mod id>]`. The sample sets `saber_bonus = 10`. Since PR 2A.3b the module gets it through `[wasm].rules` when it loads.
- **A script could not learn the number of a mod's row (closed).** Since PR 2A.2f the compiler fills in each `ROW_<TABLE>_<LABEL>` name with the row's number in the merged table. `sith_bleed.nss` uses `ROW_POISON_SITH_BLEED` and `ROW_EFFECTICON_SITH_BLEED`, so a second mod that adds rows before this one no longer breaks it.
- **The bleed is a poison.** The script applies its damage with `EffectPoison` and the mod's `poison.2da` row, because that is the effect function the game's own scripts use for damage over time. A character has one poison slot (`combat::items::Pack::poison`). A real poison and the bleed therefore replace each other. Poison immunity ends the bleed (`world::harm::hurt`, the call to `effects::end_poison`). The HUD's party portraits mark a bleeding member as poisoned (`kjk_game::character`, `poisoned: fighter.pack.poison.is_some()`). A `StatusEffect` hook (`sim::hooks`, since PR 2A.2c) can deal a damage over time of its own from a lasting effect's slot instead.
- **The impact script runs when the button is pressed.** The first dose hits 16 ms after the press, while the cast animations run for 1.5 seconds (`world::powers`, `scripted_power` calls `cast_at` at once and `cast_clips` only shows the animation). This is how kjk casts every scripted power, not only a mod's. It is noted here, not judged.
- **`kjk mod new --template tier1-hybrid` wrote a sample that changed the game (closed).** Since PR 2A.2f the template's rule file defines a number of its own under `mods.<mod id>` and changes no rule of the game. Its row names two text lines of its own.
- **`kjk mod check` missed what makes a power fail in the game.** Since PR 2A.2f the check compiles every script when a KOTOR install is found, and warns when a `spells.2da` row names an impact script that no layer serves. It refuses a text key that no mod defines, and warns when `assets = false` and the mod has an `override/` folder. It still does not check string-reference numbers against the talk table.
- **Effect icons show on party portraits.** The HUD builds effect icons for party members (`kjk_game::character::effect_icons`, drawn by `ui::screens::hud::effect_icons`). The `status_icon` check reads the target's snapshot, which those functions would draw from. Whether a display for the target shows an enemy's icons was not checked.

## Answers for the later plans

### 1. Can the mod's row be mapped to an existing power shape without engine changes?

No. `combat::force::of_row(row)` (`crates/sim/src/combat/force.rs`) is a `match` on the fixed row numbers of `combat::spells`. It takes no other argument, and no data reaches it: not `spells.2da`, not a rule file, not a record. A mod's row is `None` there, and it becomes `Power::Scripted` only when `force::scripted` finds that the level's script library offers it in a menu. `combat::spells::kind_of_row`, which the enemy's chooser reads first, is a fixed table of the same kind.

A table from row label to (shape, level) has to be read where the level's data is loaded and turned into row numbers once. The script library is the place that already has everything it needs. `session::library::script_library` (`crates/session/src/library.rs`) builds the `sim::script::Library` from the install, reads every row's talent facts (`sheets::talents`) and keeps each row's label (`Library::with_row_labels`). The library's digest is part of the level's digest, so two co-op peers already compare it. The callers of `of_row` that have a library (`force::selected`, `force::choices`, `force::scripted`, and the enemy's chooser through `world::minds::think`) could ask a lookup that falls back to `of_row`. These callers in `crates/sim/src` have no library today and would need one passed in or a pure fallback: `combat::ai::power_reach_with_rules` and `power_cast_with_rules` (they take a `Scripted` closure instead), `combat::bar` (lines 189 and 240), `combat::choose` (lines 428, 446 and 636), `combat::effects` (lines 878, 889, 1126 and 1252, which read `Lasting::spell`), `combat::force` (lines 433 and 443, `best` and `row_at`), `module` (line 1342), and `world::minds::choices` (lines 79, 87, 165 and 401). Outside `sim`, `kjk_game::bar_view`, `kjk_game::hud`, `kjk_game::power_fx`, `kjk_game::rulebook_text` and `session::codex` call it too.

### 2. Does an enemy already cast a `Power::Scripted` row it knows?

Yes. `world::minds::think` (`crates/sim/src/world/minds.rs`, near line 628) builds the closure `scripted_row`. It returns a row's talent facts when `force::scripted` is true for the row. `run_chooser` passes it to `world::minds::choices::Chooser` as `scripted`. `Chooser::powers` lists every known row. `combat::choose::kind_of_with_rules` classifies a row the engine does not name from its `spells.2da` facts: Force Bleed is hostile and its category `0x1301` has the damage bit, so it is `Kind::Damage`. `combat::ai::power_cast_with_rules` picks the cast, and `world::powers` casts it through the impact script. The probe `enemy_casts` shows the cast 1.7 seconds into a fight. What is missing is the judgment of when not to cast: see the `enemy_waits` gap above. 2A.2d is therefore smaller than planned. It needs the target's statuses in the chooser's view, not a new way to cast.

### 3. Which `Lasting` slot can represent "this target bleeds", and which `Modifies` variant does the damage over time use?

Any running `combat::effects::Lasting` on the target whose `spell` is the mod's row can represent it, with no new snapshot bytes. The script's `SetEffectIcon(EffectVisualEffect(VFX_PRO_AFFLICT), 114)` with `DURATION_TYPE_TEMPORARY` for 12 seconds leaves two such lastings: one `Modifies::Icon` with `amount` 114 and one `Modifies::Visual` with `amount` 1003. Both have `spell` 282, `by` the caster and `until` 12 seconds after the cast. Neither changes any number. A hook can test `fighter.effects.running(now).any(|l| l.spell == row)`. The probe `saber_bonus` takes the bleed off by clearing exactly these slots and the poison.

The damage over time uses no `Modifies` variant. It is a poison: `EffectPoison(13)` puts the `poison.2da` row's course (`combat::items::Course`, 4 points every 1000 ms for 12000 ms) in `Pack::poison` (`combat::items::Poisoned`). `Pack::doses` (`crates/sim/src/combat/items.rs`) returns the doses due, and `world::harm::hurt` deals each as a `damage::Source::Script` hit. A script sees the poison as `Modifies::Poison` only through the stand-in slot `POISON_ID` (`script::engine`, the `slot` function).

### 4. Where would a hook that changes lightsaber damage on a bleeding target have to run?

In `combat::damage::assess_with_rules` (`crates/sim/src/combat/damage.rs`), after the first-party damage is worked out and before `Assessed` is built: after the damage multipliers, where `damage` is final. A lightsaber hit is the `Source::Weapon` arm whose `weapon.delivery` is `Delivery::Saber(_)`. The function does not see the target's lasting effects, because it receives only the target's `Sheet` (the `defending` sheet). Its callers must pass a flat view of them: `world::harm::hurt` (`crates/sim/src/world/harm.rs`, the call near line 923, where `fighting.0.effects` and `clock.time_ms` are at hand) and `world::objects` (`crates/sim/src/world/objects.rs`, the call near line 528, for placeables). A slice of `(spell, modifies, amount, by)` for the target's running lastings is enough for the bleed.

## How the mod's row gets its number

The record merge appends a row whose label the table lacks at the end of the table (`record::db`, `find_or_insert_twoda_row_state`). Mods merge in the solved dependency order, with the profile's layer order as the tie-breaker (`record::solve_order`). On a clean KOTOR 2 install, `SITH_BLEED` is therefore row 282 of `spells.2da`, row 13 of `poison.2da` and row 114 of `effecticon.2da`.

The engine's own row number comes from `rules::rows::RowMap::build` (`crates/rules/src/rows.rs`). On KOTOR 2 a row that the engine does not name keeps its own number when that number is free, so the map stays the identity and the power is row 282 everywhere. The number depends only on the merged table. It is the same in every run with the same install and the same profile, and on two co-op peers with the same data. Two peers with different mods do not connect, because the install's world digest includes the profile and the record merge (`kjk_game::installs::Install::world`, `record::RecordDB::digest`). A save keeps each power by its label (`sim::Save::power_labels`) and fits saved rows to the new numbers when it loads.

The set of known powers, `combat::sheet::Powers`, is a fixed bitset of 512 rows (`Rows<8>`, `Powers::ROWS`). Row 282 is a bit like any other: `Powers::has`, `force::choices` and the snapshot all treat it as they treat a first-party row, and the probe `on_wheel` finds it on the power wheel. A row that would get a number of 512 or more gets none, and `RowMap::build` reports it. `session::classes` and `force::choices` look at no row past 511.
