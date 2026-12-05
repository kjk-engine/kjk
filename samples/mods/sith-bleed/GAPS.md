# What Sith Bleed cannot do yet

This file lists what the Sith Bleed sample mod cannot do with the Tier-1 mod SDK, and where the engine decides it today. The probe group `kjk sim probes --only "sith bleed"` (`crates/launcher/src/sith_bleed_probes.rs`) tries each part of the gate "add one complete Force power using only the SDK". A check that fails because the engine lacks something is marked as expected to fail. Such a check fails the run as soon as it passes, so the change that closes a gap must also remove its marker. A marked check asserts only the one thing this file names as missing. If a marked check cannot get as far as that assertion, for example because a scene brought no lightsaber hit, the check fails the run and is not counted as expected to fail.

The probes load the mod as a `mod_folder` layer over the clean KOTOR 2 install. The install's own Override folder and the Steam Workshop are left out. The power is cast at a guard in Telos station's residential module (`202tel`).

## The checks

| Check | Result | What it shows |
|---|---|---|
| `row` | Passes | The merged `spells.2da` has the row `SITH_BLEED` at row 282, after KOTOR 2's own 282 rows, with the mod's columns. Its prerequisite resolves to Force Wound's row 50. The mod's `poison.2da` row is 13 and its `effecticon.2da` row is 114. The map from install rows to the engine's rows stays the identity. |
| `compiles` | Passes | `sith_bleed.nss` compiles with kjk's compiler against KOTOR 2's `nwscript.nss`. The probes load a temporary copy of the mod with the compiled `sith_bleed.ncs` beside the source, as the mod's author would build it, and that copy serves the script. |
| `script` | Expected to fail | The mod's folder as the repository keeps it, with only `sith_bleed.nss`, is served no compiled script. Nothing compiles a mod folder's `.nss` source. |
| `menu` | Passes | The level's script library offers the row in the hostile Force power menu with its impact script, so the row is a power only its script casts (`Power::Scripted`). |
| `level_up` | Passes | Each of KOTOR 2's nine Force-using classes may pick the power at level 6 once the character knows Force Wound. A class may not pick it at level 6 without Force Wound, and may not pick it at level 5. |
| `level_up_chart` | Passes | On each of the nine classes' level-up charts, Force Wound, Force Choke and Force Kill stay in one row, and the power has a row of its own. See "The level-up chart" below. |
| `on_wheel` | Passes | A Jedi who knows only the power has it on the power wheel. |
| `icon` | Passes | The power's icon (`ip_plague`) is a texture the install serves. |
| `name` | Expected to fail | The power's name and description are Force Wound's, because a Tier-1 mod cannot add talk-table lines. |
| `cast` | Passes | A Jedi who selects the row and presses the power button spends 25 Force points and acts out both of the row's cast animations. The recording replays. |
| `damage_over_time` | Passes | A guard that fails the Fortitude save loses 4 vitality points every second, 12 times. |
| `save` | Passes | A guard that passes the save loses no vitality and shows no icon, although the caster cast the power and spent 25 Force points. |
| `status_icon` | Passes | While the guard bleeds, its snapshot has the effect icon row 114 for 12 seconds. The row is a bad icon with Force Plague's picture, which the install serves. |
| `saber_bonus` | Expected to fail | A lightsaber hit deals 22.88 damage to the bleeding guard and 22.88 to the same guard with the bleed taken off, from the same snapshot and the same dice. The 10% bonus is missing. A scene with no such hit, or a hit that deals no damage without the bleed, fails the check. |
| `enemy_casts` | Passes | An enemy Jedi who knows only the row casts it at the player 1.7 seconds into the fight, before the player bleeds. |
| `enemy_waits` | Expected to fail | The same enemy casts the power again at 7.1, 12.5 and 18.7 seconds, each time while the player still bleeds from the cast before. An enemy that never casts fails the check. |
| `save_and_load` | Passes | A save made 4 seconds into the bleed is written to bytes, read back and loaded. The guard's vitality then falls exactly as in the game that was never saved, from 284 to 252. |
| `co_op` | Passes | A co-op client rebuilds the bleeding guard from the snapshot codec's keyframe. The client's guard has the same lasting effects, the same poison and the same vitality as the host's. |

The overview predicted that the status icon and the enemy's cast would fail. Both pass. The status icon passes because the script links `SetEffectIcon` to a lasting effect. The enemy's first cast passes because the enemy's chooser already classifies a mod's row from its `spells.2da` facts. The enemy's repeated casts on a bleeding target are the real gap.

## Gaps the probes found

### The mod's script source is not compiled

- **What is missing.** Nothing compiles a mod folder's `.nss` files. The profile loader serves a mod folder's files as they are (`vfs::resolver::Resolver::base_with_options` and `mod_root_folder`, and the `override` layer it builds). Only a `tsl_patch` layer compiles scripts, in `patcher::exec` (its `[CompileList]` handling calls `script_ncs::compile::compile`). The `kjk` command line has no command that compiles one script either (`kjk script` has `dis`, `check` and others, but no `compile`). The repository refuses compiled scripts (`cargo xtask publish-check` treats `.ncs` as game data), so the sample keeps only `sith_bleed.nss`. The probes compile it with `script_ncs::compile::compile` into a temporary copy of the mod.
- **Which change closes it.** None of 2A.2b to 2A.2d plans it. The nearest is 2A.2b, which adds a loader for `powers/*.toml` in `crates/record` and checks for `kjk mod check`. Compiling a mod folder's `.nss` files when the profile opens, and a `kjk script compile` command, fit there or in a small loader change of their own.

### A Tier-1 mod cannot add text

- **What is missing.** A Tier-1 mod has no way to add talk-table lines. Its records can only name existing string references. A mod folder may include a whole `dialog.tlk`, which replaces the game's own (`Resolver::base_with_options`, `virtual_talk`), but that means shipping the game's entire text. Appending lines exists only for `tsl_patch` layers (`patcher::exec`, `ensure_tlk`). The sample's row names Force Wound's lines, 309 and 1249.
- **Which change closes it.** None of 2A.2b to 2A.2d plans it. It is a Tier-1 record feature: a record kind for new talk-table lines, with a `ref_row`-like reference that a `name` or `spelldesc` cell can name.

### No hook changes a lightsaber hit's damage

- **What is missing.** `combat::damage::assess_with_rules` (`crates/sim/src/combat/damage.rs`) works out a hit's damage from the attacker's sheet, the target's sheet and the blow. It never sees the target's `Fighter`, so it cannot see the target's lasting effects. Its caller, `world::harm::hurt` (`crates/sim/src/world/harm.rs`, the call near line 923), has the target's `Fighter` but changes nothing by its effects.
- **Which change closes it.** 2A.2c, the `DamageHook` chain.

### An enemy casts the power again at a target that already bleeds

- **What is missing.** The enemy's chooser (`world::minds::choices::Chooser::powers`) lists the row each time its Force points allow it. `Chooser::row_running` reads only the chooser's own effects. `combat::choose::Mark`, what the chooser sees of its target, has only the fields `deaf`, `buff` and `beast`, so `combat::choose::does_something` cannot tell that the target already bleeds. The scoring in `combat::choose::score_with_why_with_rules` scores a `Kind::Damage` row the same whether or not its effect already runs on the target.
- **Which change closes it.** 2A.2d, the `AiTactic` hook, whose `AiView` lists the active statuses of the visible enemies.

## The level-up chart

The level-up screen's power chart (`sim::levels::Classes::power_chart`) puts each power in a row of three. The second power of a row needs only the first, and the third needs the first and another power. In KOTOR 2, Force Choke (row 9) needs Force Wound (row 50), and Force Kill (row 32) needs both. The mod's power (row 282) needs only Force Wound too.

Before this was fixed, the chart took the last power that needs only the first as the second. That was the mod's row 282, so the chart showed Force Wound, Force Bleed and Force Kill in one row. Force Choke then began a row of its own, with Force Kill a second time after it. The fix is in `sim::levels::chain`. The chart now takes as the second power the one that the third power also needs, when there is one, and the last power needing only the first otherwise. The mod's power then begins a row of its own. Without mods, the feat chart and the power chart of every class of KOTOR 1 (9 classes) and KOTOR 2 (17 classes) are the same as before the fix. The check `level_up_chart` shows the fix with the mod, and the `power_chart` check of `sim::feats::probes` shows it with no install.

## Gaps found outside the probes

- **A rule file cannot define new numbers.** `rules::RuleBook::apply_toml` accepts only rules the engine already has. A `rules/balance.toml` with `[mods.sith_bleed]` and `damage_per_second = 4` fails `kjk mod check` with "unknown rule path `mods.sith_bleed.damage_per_second`". The sample's `rules/balance.toml` is therefore empty. The damage, the period and the duration are in the `poison.2da` row, and the 10% bonus has nowhere to live. The hooks of 2A.2c need a place for a mod's own numbers, so 2A.2c should add it.
- **A script cannot learn the number of a mod's row.** `ref_row` resolves row numbers for records only. A script has no such reference, so `sith_bleed.nss` writes the numbers 13 and 114 into its code. A second mod that adds rows to `poison.2da` or `effecticon.2da` before this one moves them, and the script then applies the wrong rows. TSLPatcher solves this with tokens that its compiler fills in. 2A.2b resolves labels to numbers once at load for the power registry, and the same table could tell scripts their numbers.
- **The bleed is a poison.** The script applies its damage with `EffectPoison` and the mod's `poison.2da` row, because that is the effect function the game's own scripts use for damage over time. A character has one poison slot (`combat::items::Pack::poison`). A real poison and the bleed therefore replace each other. Poison immunity ends the bleed (`world::harm::hurt`, the call to `effects::end_poison`). The HUD's party portraits mark a bleeding member as poisoned (`kjk_game::character`, `poisoned: fighter.pack.poison.is_some()`). 2A.2c's `StatusEffect` hook is the place for a damage over time of its own.
- **The impact script runs when the button is pressed.** The first dose hits 16 ms after the press, while the cast animations run for 1.5 seconds (`world::powers`, `scripted_power` calls `cast_at` at once and `cast_clips` only shows the animation). This is how kjk casts every scripted power, not only a mod's. It is noted here, not judged.
- **`kjk mod new --template tier1-hybrid` writes a sample that changes the game.** Its `rules/balance.toml` sets `movement.ground.base_speed` to 300, and the rule book's value is 250, so every character runs 20% faster. Its record adds the row `kjk_hybrid_spark` with the name string reference 90011, which the mod cannot add. The template has no folder for override files or scripts.
- **`kjk mod check` misses what makes a power fail in the game.** It passes the sample as the repository keeps it, with no `sith_bleed.ncs`, although the row's `impactscript` then names a script that no layer serves. It does not check string references against the talk table. It gave no warning with `assets = false` in `mod.toml` and files in `override/`. It cannot check numbers a script writes into its code.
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
