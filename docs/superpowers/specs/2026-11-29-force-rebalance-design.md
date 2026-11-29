# Force points and Force powers rebalance

Date: 2026-11-29. Status: third draft, waiting for the owner's review. The first draft was reviewed on 2026-11-29. The owner asked for a simpler design at the level of complexity of the original KOTOR games, agreed that Master Speed is too strong, and asked that Stamina stays as it is. The owner also decided that no new delays between powers are added, and that Force points alone limit how often a Jedi uses powers. Everything marked "my call" is the writer's proposal.

## Why

Today kjk mixes two games' rules on one Force point bar.

- Jedi Academy's rules decide regeneration and timing. In K1 an empty pool refills in 20 seconds whatever its size, in or out of combat. Most powers can be used again after about 1 second.
- KOTOR's rules decide costs and effects. A power costs the flat amount in its description, usually 10 to 30 Force points. Its script deals the damage of a whole 3-second round each time it runs.

The two do not fit together. These are the results, all confirmed in the code.

- **Late in K1, powers are almost free.** A level 20 Jedi with 200 Force points regenerates 10 points per second. Force Wave costs 20 points and can be used every 1.1 seconds, so each Force Wave uses up only 9 points. The Jedi can clear a room with one key.
- **Force Storm strikes three times as often as in KOTOR.** A held Force Storm runs its script every second. KOTOR runs it once per 3-second round.
- **Force Wave throws enemies with no saving throw.** The script's stun allows a save, but the throw itself always works, across 26 meters.
- **Heal has no gesture and no delay.** A player can use Heal every frame in the middle of a lightsaber swing.
- **Force Armor prevents 80% of damage** and also adds KOTOR's +6 to Defense and saving throws.
- **Master Speed triples weapon damage.** In KOTOR it adds 2 attacks per round to a character who already has 2 or more.
- **A Force Jump is charged as a percentage of the pool.** A full jump takes 28% to 40% of the Jedi's maximum Force points. A Jedi with 200 points loses 80 points for one jump, which is four times the cost of Force Wave.
- **Wound, Choke and Kill are charged about 5.5 times their listed cost**, because the cost is charged again every second while the script's damage is pending.
- **Force Pull is charged at the cost of the Jedi's best push power.** A Jedi who knows Force Wave is charged 20 points for a pull, not 10.
- **K1 ignores alignment.** K1 ships the table that makes dark side powers cost more for a light side Jedi (`forceadjust.2da`), and kjk loads it only for TSL.

This design builds on the approved hold rules in [2026-11-19-crowd-control-holds-design.md](2026-11-19-crowd-control-holds-design.md). It does not change them.

## Goals

- A Jedi cannot win late-game fights by repeating one area power.
- A low-level Jedi can still use powers often. The changes must not hurt a Padawan more than a master.
- The rules are as simple as KOTOR's. A player who knows KOTOR should be able to guess most of them.
- Wisdom, Charisma and alignment matter in K1 as they do in KOTOR.
- Force Jump is cheap, so moving around a fight never stops a Jedi from using powers.

## Non-goals

- TSL's Force point regeneration stays as it is. It follows TSL's own executable.
- Stamina stays as it is. A character without the Force keeps the same Stamina bar, the same costs and the same 20-second refill.
- The games' scripts and `.2da` files are not edited.
- The hold rules for stuns (durations, saving throws each round, shorter repeated holds) are not changed.

## Anti-goals

This change fails, even if it works, in any of these cases:

- A level 20 K1 Jedi wins a Star Forge fight with Force Wave or Force Storm alone and still has most of their Force points.
- A level 5 Jedi is out of Force points after two powers and waits most of a minute in combat for the next one.
- A Jedi who jumps around a fight has too few Force points left to use powers.
- A Jedi with Master Speed and a lightsaber wins the reference fights much faster than a Jedi who uses powers.

## The rules

### 1. Force point regeneration in K1

Out of combat, nothing changes. An empty pool refills in 20 seconds.

In combat, a Jedi regenerates 1 Force point per second, plus 0.5 points per second for each point of Wisdom modifier. A Jedi with 18 Wisdom regenerates 3 points per second. A Jedi with 12 Wisdom regenerates 1.5. Items and effects that raise regeneration add their percentage to this rate.

The rate is a flat number and not a percentage of the pool. My call: a percentage would cut a Padawan's regeneration more than a master's. With a flat rate, a Padawan with 40 Force points and 14 Wisdom regenerates 2 points per second, which is what they have today. A level 20 Jedi with 18 Wisdom drops from 10 points per second to 3.

A Jedi who fights only with powers must be able to keep fighting in a long battle. With these numbers a level 20 Consular who has used up the whole pool can still use one 20-point power about every 8 seconds.

A character counts as in combat for 8 seconds after their last attack or the last attack against them. This is the timer kjk already has.

Enemies follow the same rule. An enemy Dark Jedi then runs out of Force points in a long fight, as the player does.

### 2. No regeneration for 1 second after a power

After a Jedi uses any Force power, their Force points do not regenerate for 1 second, which is the length of the hand gesture. Regeneration also stops while lightning, drain or a choke is active, as it does today.

This rule replaces today's rule that regeneration stops for as long as Force Speed, Force Armor, Force Immunity or Affect Mind is running. Those powers no longer stop regeneration. My call: one short pause after every power is easier to understand than a list of powers that freeze the bar, and it matches TSL, where toggled powers never stop regeneration.

A Force Jump is not a power for this rule. Jumping never stops regeneration.

### 3. Alignment costs in K1

K1 loads `forceadjust.2da`, as TSL already does. A Jedi is charged as little as 75% of the listed cost for a power of their own alignment, and as much as 175% for a power of the opposite alignment. Each point of Charisma modifier lowers that penalty by 5 percentage points. The code for this already exists and needs only to be switched on for K1.

### 4. Maximum Force points

**Correction of 2026-11-29: this rule is not built, because the game already does it.** The Force points a character can spend come from `Sheet::force_points`. That function already adds the Wisdom modifier for every level, and in KOTOR 1 the Charisma modifier too. The level 20 character of the Malak benchmark has 88 points from Force dice and 328 Force points in play. The text below counted only the Force dice, so its figure of 80 to 160 points was wrong. No save migration is needed.

When a Jedi gains a level in a Jedi class, their maximum Force points rise by the class's Force die plus their Wisdom modifier plus their Charisma modifier, as in KOTOR. Today only the Force die is added.

This is required and not optional. KOTOR's flat costs were written for KOTOR's pools. With today's pools of about 80 to 160 points, a level 20 Jedi could use Force Wave only 5 to 8 times. With this rule a Consular with 18 Wisdom and 14 Charisma reaches about 200 points.

A character in an existing save gets the missing points for the Jedi levels they already have. How that is done is left to the builder.

### 5. No new delays between powers

This design adds no delay to any power. Every power keeps the gesture and the delay it has today. Force Push and Force Wave can be used every 1.1 seconds.

This is the owner's decision of 2026-11-29. In a real-time game the player should be able to see when the next power is possible. A hidden timer does not show that. The Force point bar does. A Jedi who wants to spend the whole pool in the first seconds of a fight may do so, and then has only the regeneration of rule 1.

The first draft gave every family of powers its own delay, between 1.5 and 3.5 seconds. The second draft had one shared delay for area powers. Both are dropped.

### 6. Lightning and drain strike once per use

Where a power's script runs, one use of Shock, Force Lightning, Force Storm, Drain Life, Death Field or Drain Force shows its effect for half a second, runs the script once and costs the listed amount once. The power can then be used again after the delay it already has today, which is 3 seconds for Shock and Drain Life and 1.5 seconds for the higher ranks. Holding the key uses it again as soon as it is ready.

Today a held power runs the script every second and charges the cost every second. With this rule each strike is one use with its own cost, so Force points limit it as they limit every other power.

Stages where no script runs keep Jedi Academy's held lightning.

### 7. Ranges

Two numbers replace today's five.

- A power reaches 15 meters. This applies to Force Push, Force Pull, Force Wave, Force Repulsion, lightning, drain, stuns, fears, droid powers, Slow, Force Suppression and Force Breach. Today these reach 13, 26 or 52 meters.
- A cone or a grip reaches 10 meters. This applies to Force Whirlwind, Force Storm, Death Field, Wound, Choke, Kill and Force Crush. Today these reach 6.5, 7.6, 13 or 26 meters.

Heal, Valor and Affect Mind keep their ranges.

### 8. A throw allows a saving throw

Force Push, Force Whirlwind, Force Wave, Force Repulsion and Force Pull check the target before they throw it.

- If the target's Force Resistance stops the power, the target is not thrown and not knocked down.
- Otherwise the target rolls a Reflex save against the Jedi's power DC. A target that succeeds is thrown at half speed and is not knocked down.

Both checks use the rolls kjk already has for scripted powers.

A target that is still knocked down or stunned by a Force Push, Force Whirlwind, Force Wave or Force Repulsion is not affected by another one. It is not thrown again and takes no damage from it. The Jedi is still charged the Force points.

This is the owner's request of 2026-11-29 to lower Force Wave's damage. Force Wave deals one and a half times the Jedi's level in damage and knocks the target down for 6 seconds. One Force Wave is not too strong. Ten in a row on the same enemies are, because every one deals its damage again. With this rule a second Force Wave on enemies who are already down is wasted, and the player can see why. An enemy who made the Reflex save is still standing and can be hit again. My call: this is preferred over changing the damage number, because the power's description stays true and no script damage has to be scaled.

If playtests show that a single Force Wave is still too strong, the next step is a higher Force point cost for Force Whirlwind and Force Wave.

### 9. Force Speed

Each extra attack per round adds 50% to weapon damage. Knight Speed, with 1 extra attack, multiplies weapon damage by 1.5. Master Speed, with 2 extra attacks, multiplies it by 2. Today each extra attack adds 100%, so Master Speed multiplies damage by 3.

My call: a KOTOR character has 2 attacks per round in most builds, so 1 extra attack is worth half again as much damage. The same rule applies to extra attacks from TSL's lightsaber forms and from scripts.

Force Speed keeps its durations, its Defense bonus and its movement speed.

### 10. Force Aura, Force Shield and Force Armor

Where the power's script runs, these powers add KOTOR's +2, +4 and +6 to Defense and saving throws and nothing else. Jedi Academy's damage prevention (40%, 60% and 80%) applies only on stages where no script runs.

My call: this is simpler than keeping a smaller damage prevention with a new Force point charge per hit, which the first draft recommended. The powers then do what their descriptions say.

### 11. Force Jump

A full Force Jump costs about 7 Force points at rank 1, 5 points with Improved Force Jump and 3 points with Master Force Jump. A short hop is free, as today. The cost no longer depends on the size of the pool.

### 12. Fixes

- **Heal.** Cure, Heal and Master Heal need a free hand and show the 1-second gesture, as other powers do. The gesture is the only delay.
- **Wound, Choke, Kill and Force Crush.** Where the script runs, the Jedi is charged the listed cost once, when the grip takes effect.
- **Force Pull.** Force Pull costs what Force Push costs, 10 points.
- **Force Resistance and Force Immunity.** A Jedi who absorbs a power gains half of that power's cost in Force points. Today the Jedi gains a percentage of their own maximum.

### 13. Lightsaber special attacks for a Jedi

A Jedi is still charged for lightsaber special attacks and feat attacks from the Force point bar, at the same percentages as today. For this charge, a pool larger than 40 points is counted as 40. A kata then costs at most 20 Force points, a forward or backward special 10, a side special 4 and a blaster feat attack 6.

My call: this is the smallest change that works. Today a kata costs a Jedi with 200 points 100 of them. That is tolerable while the pool refills in 20 seconds and not once regeneration in combat is 3 points per second. The Stamina bar of a character without the Force does not change in any way.

## What the rules add up to

| Character | Today | With this design |
|---|---|---|
| Level 5 Jedi, 40 Force points, 14 Wisdom, using Force Push (10 points) | Regenerates 2 points per second. Force Push is never limited. | Regenerates 2 points per second. After 4 pushes in a row, one more push every 6 seconds. |
| Level 20 Consular, 200 points, 18 Wisdom, using only Force Wave (20 points) | One wave every 1.1 seconds. Each wave uses up 9 points. About 22 waves in 24 seconds. | One wave every 1.1 seconds. Each wave uses up the full 20 points. 10 waves in 11 seconds, then one wave about every 8 seconds. Enemies can save against the throw. An enemy who is knocked down takes damage from only the first wave until they are up again. |
| The same Consular, light side with 10 Charisma, using Force Storm | 20 points and one strike per second at up to 52 meters. | Up to 35 points for each strike, one strike every 2 seconds at 10 meters. 5 or 6 strikes empty the pool. |
| Level 20 Guardian with Master Force Jump and Master Speed | A full jump takes 30% of the pool. Weapon damage is tripled. | A full jump costs 3 points. Weapon damage is doubled. |

## Order of work

1. **Fixes that stand alone.** Force Jump's cost, Heal, the grip charge, Force Pull's cost, the absorb gain and the saving throw on a throw. None of these depends on the others.
2. **Force points.** Regeneration in combat, the 1-second pause, alignment costs in K1, maximum Force points and the cap for lightsaber specials. These must ship together. Slower regeneration without the larger pool or without the cap for specials would leave Jedi worse off than this design intends.
3. **Powers.** Lightning and drain as single strikes, the two ranges, Force Speed and Force Armor.

Each step changes `ForceState` or the rulebook, so each needs a bumps file and, where a field is added, a snapshot migration.

## What changes in the code

- `crates/sim/src/combat/force.rs`: `regenerate` takes the combat state and the Wisdom modifier. `ForceState` gets `cast_pause_until`, and `pausing` drops the toggled powers and the jump. `selected` charges Force Pull at Force Push's cost.
- `crates/sim/src/world/powers.rs`: the step keeps today's 20-second refill for a character with no Force points, so Stamina is untouched. `heal` checks the hand and shows the gesture. `push_pull` rolls the two checks. Scripted lightning, drain and grip are charged once.
- `crates/sim/src/world/harm.rs`: extra attacks add 50% each. Force Armor's damage prevention is skipped where the script runs.
- `crates/sim/src/motion/force_jump.rs` and `crates/sim/src/motion/saber.rs`: flat jump cost, capped pool for specials.
- `crates/sim/src/levels.rs` and `crates/session/src/sheets.rs`: maximum Force points per Jedi level, and `forceadjust.2da` for K1.
- `data/rules/force.toml`, `force_effects.toml`, `saber_moves.toml`, then `cargo xtask rulebook` and `docs/COMBAT.md`.

The enemy AI reads its reaches from the same rulebook numbers, so it follows the new ranges without changes.

## How to check it

- A probe for each rule: regeneration in and out of combat, the 1-second pause, the alignment cost in K1, the pool per level, a single lightning strike per use, both checks on a throw, no second throw on a target that is still down from the first, Speed's damage, Heal's hand and gesture, the grip charge and the jump cost.
- A probe that a character without the Force regenerates Stamina exactly as before.
- A measurement for the anti-goals. Stage the same fight at levels 5, 12 and 20 for a Consular who uses powers and a Guardian who uses a lightsaber with Force Speed. Report for each the time to win, the number of powers used and the Force points left. My call on the targets, as a starting point for playtests:
  - The level 5 Jedi uses at least 4 powers in the first 15 seconds and at least one more every 10 seconds after that.
  - The level 20 Consular who uses only Force Wave is out of Force points before the fight is won.
  - The same Consular, once out of Force points, still uses at least one power every 10 seconds.
  - At each level, the Consular's and the Guardian's times to win are within 30% of each other.
  If the results are far off, the builder reports this and does not change the rules without the owner.
- The approved tests that measure Force points and power timing change their output, and the owner approves them.
- A K1 chain and a TSL chain, because companions and enemies use powers on many routes.

## Owner decisions

1. **Lightsaber specials for a Jedi (rule 13).** Is a pool counted as at most 40 points acceptable, or should the specials stay exactly as they are until playtests show a problem?
2. **Force Armor (rule 10).** KOTOR's bonuses only, or keep a smaller damage prevention?
3. **Force Speed (rule 9).** Are 1.5 and 2 times weapon damage right, and should the same rule apply to extra attacks from TSL's forms?
4. **Regeneration in combat (rule 1).** Is 1 point per second plus 0.5 per point of Wisdom modifier the right starting number?
