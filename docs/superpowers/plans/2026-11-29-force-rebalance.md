# Force points and Force powers rebalance plan

Written: 2026-11-29. Baseline commit: `a16760abb`. Status: waiting for the owner's review. No code or rulebook numbers are changed yet.

This plan builds the design in [2026-11-29-force-rebalance-design.md](../specs/2026-11-29-force-rebalance-design.md). The design explains why each rule exists. This plan says what to change, in which order, and how to check it.

## Summary

The work is three pull requests. Each one can be merged and played on its own.

1. **Fixes that stand alone.** Force Jump's cost, Heal's gesture, the charge for Wound, Choke and Kill, Force Pull's cost, the gain from absorbing a power, and the saving throw against a throw.
2. **Force points.** Regeneration in combat, the 1-second pause after a power, alignment costs in K1, larger pools, and the cap on what a Jedi is charged for lightsaber specials.
3. **Powers.** Lightning and drain as single strikes, the two ranges, Force Speed's damage, and Force Armor.

Before pull request 1 there is a small measurement step, so each later change can be judged against numbers.

## Rules for every pull request

- Every tuning number goes in `data/rules/force.toml`, `data/rules/force_effects.toml` or `data/rules/saber_moves.toml`. Run `cargo xtask rulebook` after changing them.
- The sim hash changes in every pull request. Each branch adds `bumps/<branch-name>.toml` with a `sim` line. A branch that adds a field to `ForceState` also declares `snapshot` and `save` under `[formats]` and adds a decoder that reads old saves.
- The step must stay deterministic. New regeneration arithmetic uses whole hundredths of a Force point, as `regenerate_tsl` does with its accumulator.
- TSL's Force point regeneration (`force::regenerate_tsl`) is not touched.
- The Stamina bar of a character without the Force is not touched. Pull request 2 adds a probe that proves this.
- The games' scripts and `.2da` files are not edited.
- Each departure from the original games gets an entry in `QUIRKS.md`.
- Before a pull request is opened: `cargo fmt --all -- --check`, clippy with `--all-features`, the Force probes, `kjk sim determinism`, and the approved tests. The owner approves any approved test whose output changes.

## Step 0. Measurement

No behaviour changes in this step.

**What to build**

- A staged fight that can be run from the command line, next to `kjk combat force k1`. It runs the same group of enemies against two characters at levels 5, 12 and 20. The first is a Consular who uses only powers. The second is a Guardian who uses a lightsaber with Force Speed.
- For each run it reports the time to win, the number of powers used, the Force points left, and the damage dealt by each power.
- One more run for a level 20 Consular who uses only Force Wave.

**How to check it**

- Run it on the baseline commit and save the output in the pull request description. These are the numbers "today" for every later comparison.

## Pull request 1. Fixes that stand alone

None of these depends on another. All of them make the game more correct even if pull requests 2 and 3 never merge.

| Change | Where | What to do |
|---|---|---|
| Force Jump's cost | `crates/sim/src/motion/force_jump.rs`, `[jump.cost_points]` in `force.toml` | Charge flat hundredths of a Force point for each step of the jump, divided by the jump's rank. Remove the multiplication by `max_fp`. A full jump costs about 7, 5 and 3 points at ranks 1, 2 and 3. A short hop stays free. |
| Force Jump and regeneration | `ForceState::pausing` in `crates/sim/src/combat/force.rs` | Remove `self.jumping` from the list. |
| Heal | `Cast::heal` in `crates/sim/src/world/powers.rs` | Return early unless `free_hand(at, false)`. Set `force.hand` to the push gesture for `casting.hand_ms`, as `Cast::trick` does. |
| Wound, Choke, Kill, Force Crush | `Cast::run` in `powers.rs` | Where the script runs, charge the listed cost once when the grip takes effect, and charge nothing while the script's damage is pending. |
| Force Pull's cost | `force::selected` in `force.rs` | Charge the cost of the Force Push row. Keep the Jedi's best push rank for the strength of the throw. |
| Absorbing a power | `Cast::feed` callers in `powers.rs`, `[absorb.throw_gain]` and `[absorb.tick_gain]` | The absorbing Jedi gains half of the power's cost. |
| Saving throw against a throw | `Cast::push_pull` and `Cast::knock` in `powers.rs` | Before the throw, call `self.resists(at, them)`. A target that resists is skipped. Otherwise call `self.saves(them, 1, self.power_dc(at))`. A target that succeeds is thrown at half strength and is not knocked down. |
| No second throw on a downed target | `Cast::push_pull` in `powers.rs` | Skip a target that still has a knockdown or stun from one of the four push powers. Leave it out of the list that the script receives, so it takes no damage. The lasting effect already records which power applied it. |

**Probes to add** (in `crates/sim/src/world/force_probes.rs`)

- A full jump at each rank costs the same for a pool of 40 and a pool of 200.
- Force points regenerate during a jump.
- Heal does nothing while the hand is out, and shows the gesture when it works.
- Force Kill is charged its listed cost exactly once.
- Force Pull costs 10 points for a Jedi who knows Force Wave.
- A target with high Force Resistance is not thrown. A target with a very high Reflex save is thrown at half strength and stays on its feet.
- A second Force Wave on a knocked-down target deals no damage and still charges the Jedi.

**Risks**

- The enemy AI uses Heal through the same code. Check that a companion who heals still does so after the gesture is required.
- The whirlwind path (`Cast::whirlwind`) already rolls a Reflex save. Make sure a target does not roll twice.

## Pull request 2. Force points

These changes must merge together. Slower regeneration without the larger pool, or without the cap for lightsaber specials, would leave a Jedi weaker than the design intends.

| Change | Where | What to do |
|---|---|---|
| Regeneration in combat | `force::regenerate` and `regen_every` in `force.rs`, the `None` branch of the step in `powers.rs` (near line 1906) | Out of combat, keep today's 20-second refill. In combat (`fighter.combat_until > now`), add 1 point per second plus 0.5 per point of Wisdom modifier, with a floor of 1 point per second. Add the percentage from `Modifies::FpRegen`. Keep the fraction in `ForceState::fp_carry`. |
| Stamina stays as it is | The same branch in `powers.rs` | A character with `sheet.max_fp == 0` keeps the old call with no combat rule. |
| Pause after a power | `ForceState` in `force.rs`, `Cast::pay` in `powers.rs` | Add `cast_pause_until`. Every power that is charged sets it to `now + 1000`. `pausing` returns true until then. |
| Toggled powers no longer stop regeneration | `ForceState::pausing` | Remove `speed_until`, `protect_until`, `absorb_until`, `trick_until`, `rage_until` and `sight_until`. Keep the channel check. |
| Alignment costs in K1 | `fill` in `crates/session/src/sheets.rs` (near line 248) | Call `force_rules(tables)` for K1 as well. K1 has no room ratings, so that list stays empty. |
| Larger pools | Not built | `Sheet::force_points` already adds the Wisdom modifier for every level, and the Charisma modifier in KOTOR 1. The design counted only the Force dice. There is no save migration. |
| Pools in existing saves | The save migration | Add the missing points for the Jedi levels a party member already has. Use the modifiers the character has at load time. |
| Cap for lightsaber specials | `crates/sim/src/combat/specials.rs` (line 221) and `crates/sim/src/motion/saber.rs` | For a character with Force points, count the pool as at most 40 when working out the charge. Add the number to `saber_moves.toml`. |

New rulebook entries in `force.toml`: the in-combat rate, the Wisdom bonus, and the pause. The `[pool]` summary text is rewritten to describe both rates.

**Probes to add**

- A Jedi with 40 points and 14 Wisdom gains 2 points per second in combat.
- A Jedi with 200 points and 18 Wisdom gains 3 points per second in combat and refills in 20 seconds out of combat.
- No Force points are gained for 1 second after a power.
- A Jedi with Force Speed active regenerates.
- A light side Jedi in K1 is charged more than the listed cost for Force Storm, and less with a higher Charisma.
- A Consular with 18 Wisdom and 14 Charisma gains 14 points at a level.
- A character without the Force refills Stamina in 20 seconds in combat, tick for tick as on the baseline.
- A kata costs a Jedi with 200 points 20 of them.

**Risks**

- Enemies in K1 regenerate through the same code. A long boss fight changes, because the boss can now run out of Force points. Run the Malak fight in a K1 chain.
- The save migration changes a character's maximum Force points. The save editor and `kjk saves check` must still accept the result.
- `ForceState` gets a new field, so the branch declares `snapshot` and `save` in its bumps file.

## Pull request 3. Powers

| Change | Where | What to do |
|---|---|---|
| Lightning and drain strike once per use | `Cast::run` and `Cast::end` in `powers.rs`, `force::channel_cost` | Where the script runs, a use lasts `channel.run_ms`, runs the script once and is charged once. Holding the key starts a new use when `channel.delay_ms` has passed. Remove the repeated script run every `impact_every_ms` and that rulebook entry. Stages with no script keep the held power. |
| Ranges | `force.toml` | `push.aimed_reach`, `push.area_reach` for rank 3, `channel.line_range` and `crowd.reach` become 15 meters (590 units). The Whirlwind reach, `lightning.radius`, `drain.radius` and `grip.range` become 10 meters (394 units). `push.area_reach` becomes a pair of values for ranks 2 and 3. |
| Force Speed | `world/harm.rs` (near line 615), `[speed.attacks]` in `force_effects.toml` | Each extra attack adds 50% to the weapon hit. Add the number to the rulebook. The same rule covers extra attacks from TSL's forms and from scripts. |
| Force Armor | `force::protect` callers in `world/harm.rs` | Skip the damage prevention when the power's script applied its own bonuses. Keep it on stages with no script. |

**Probes to add**

- One use of Force Storm runs its script once and is charged once. Holding the key for 4 seconds gives two strikes.
- Force Wave does not reach a target 16 meters away. Force Storm does not reach a target 11 meters away.
- A weapon hit under Master Speed deals twice the damage of the same hit without it.
- A hit on a Jedi with scripted Force Armor deals full damage and uses no Force points.

**Risks**

- The enemy AI reads its reaches from the same rulebook numbers. Check in a staged fight that an enemy Dark Jedi still closes to 10 meters before using a grip.
- TSL's forms change with the Speed rule. This is owner decision 3 in the design. If the owner limits the rule to Force Speed, only the Speed term in `effects::extra_attacks` is halved.
- Approved tests that record lightning damage over time will change.

## After each pull request

- Run the staged fight from step 0 and put the before and after numbers in the pull request description.
- Compare them with the targets in the design: the level 5 Jedi uses at least 4 powers in the first 15 seconds and one more every 10 seconds, the Force Wave Consular runs out of Force points before the fight is won, and the Consular's and the Guardian's times to win are within 30% of each other.
- If a result is far from its target, report it to the owner. Do not change a rule without the owner.
- Update `docs/COMBAT.md` for the rules that changed.
- Run one K1 chain and one TSL chain.

## Open decisions

The design lists four decisions for the owner. Pull request 1 does not depend on any of them. Pull request 2 needs decisions 1 and 4. Pull request 3 needs decisions 2 and 3.

1. The cap on lightsaber special charges for a Jedi.
2. Force Armor with KOTOR's bonuses only.
3. Force Speed at 1.5 and 2 times weapon damage, and whether TSL's forms follow the same rule.
4. The in-combat regeneration number.
