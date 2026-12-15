# KOTOR 1 & KOTOR 2 (TSL) RTwP Clean-Room Behavioral Specification

This document specifies the exact, implementation-ready behavioral contract for authentic **Star Wars: Knights of the Old Republic (K1)** and **Star Wars: Knights of the Old Republic II: The Sith Lords (TSL)** Real-Time-with-Pause (RTwP) combat, autopause, HUD, and controls in KJK (targeting PRs 5.2–5.6).

---

## 0. Clean-Room Provenance & Scope

- **MIT License Wall (`ROADMAP.md`, `NOTICE`)**: Written exclusively in original clean-room prose, formulas, and tables. Verified against KJK's existing MIT-licensed workspace (`crates/sim/src/combat/`, `crates/sim/src/script/`, `crates/ui/src/screens/hud.rs`, `crates/game/src/hud.rs`, `data/rules/`, `docs/COMBAT.md`) and public Odyssey/d20 behavioral documentation (StrategyWiki, 2DA/GUI schemas). No source code from GPL/LGPL projects (`reone`, `xoreos`, `OpenJK`) is included, translated, or adapted.
- **Game Selector**: Where K1 and TSL diverge, behavior switches on `sim::combat::passive::Game` (`Game::K1` vs `Game::Tsl`), matching `Level::game` and `sheet::flags::TSL`.
- **Deterministic Tick Grid**: All timers execute on KJK's deterministic 125 Hz (`8 ms`) simulation clock (`sim::TICK_HZ`) using integer arithmetic and the `authority` RNG stream so single-player, co-op, and replays remain bit-identical across platforms.

---

## 1. 3.0 s Round Clock & 1.5 s Melee Stagger

### 1.1 Round Lifecycle & Melee Stagger
Every combatant runs an independent **3.0 s (`3000 ms`, `sim::combat::ROUND_MS`)** combat round clock once it enters combat:

1. **Entering Combat**: Triggered when a character resolves or receives a hostile attack, begins a hostile Force power/grenade cast, executes `ActionAttack` within weapon reach, or is put into combat by a script (`Change::InCombat`).
2. **Combat Exit Delay**: A character remains `in_combat` while actively engaging/targeting a living hostile or until **8.0 s (`8000 ms`, `sim::combat::COMBAT_MS`)** elapse after its last attack or damage taken.
3. **1.5 s Melee Stagger (`1500 ms`, `combat::rounds::HALF_ROUND_MS`)**:
   - When two melee combatants mutually target each other (a melee duel), the engine offsets the defender's combat round start by **`+1500 ms`** relative to the attacker's active attack slot so their choreographed blade exchanges (`combatanimations.2da`) alternate cleanly every `1.5 s` rather than colliding simultaneously.
   - Each attack action occupies `1500 ms` (half a round) of active swing time followed by `1500 ms` of defensive/parry/dodge/idle window (during which the opponent executes its `1500 ms` counter-exchange).
   - **Hit-moment timing**: Melee hits resolve at the `combatanimations.2da` `hit1` timestamp (ms into the swing clip); ranged attacks and fallback animations without a `hit1` entry resolve at **`1500 ms`** (half-round) or at bolt arrival for ranged visuals. Multi-attack rounds (APR > 1) distribute hits evenly across the active `1500 ms` swing window (or on the animation's multi-hit `hit1`/`hit2` markers, falling back to `1500 ms / APR` spacing).
   - **Choreographed vs. Plain Clip Selection** (`combat::rounds`):
     - Both sides hold a melee blade/lightsaber (right-hand weapon class `2..=4`): choreographed set `c<class>a1`..`c<class>a5` (rerolling to avoid repeating either of the last 2 clips).
     - Either side is a non-humanoid creature model (`appearance.2da` `modeltype` `S` or `L`): `m<class>a1`..`m<class>a2` (beasts use their own `m0a1`/`g0a1` hit event).
     - Any other pairing (stun baton class `1`, blasters `5/6/7/9`, unarmed `8`): plain set `g<class>a1`..`g<class>a2`.
     - Active melee feats override the clip with `f<class>a1` (Critical Strike), `f<class>a2` (Flurry), `f<class>a3` (Power Attack), `f<class>a4` (Force Jump) for classes `2..=4`; stun batons use `g1a1` (Crit/Power) and `g1a2` (Flurry).

### 1.2 Four-Slot Combat Action Queue
Each party member maintains a **4-slot** visual/tactical combat queue (`LBL_QUEUE0`..`LBL_QUEUE3`):

| Slot | Role | Rules |
| :--- | :--- | :--- |
| **Slot 0** (`LBL_QUEUE0`) | Active round action | Currently executing action (or next action about to fire when the current round ticks over). |
| **Slots 1–3** (`LBL_QUEUE1..3`) | Pending queued actions | FIFO queue up to 3 subsequent rounds. Clicking a 5th action while all 4 slots are full replaces or is ignored (original behavior: **ignored** once 4 slots are occupied; user must clear a slot first). |

- **Clear Single (`BTN_CLEARONE`, `Y` key)**: Cancels **Slot 0** (active action) if not yet committed past the hit frame, or removes the next pending queued action and shifts remaining slots left (`[1..3] -> [0..2]`).
- **Clear All (`BTN_CLEARALL`, `F` / Cancel Combat)**: Wipes **all 4 slots**, drops current combat target lock for the leader, and halts auto-requeue until a new target/action is chosen.
- **Auto-Requeue**: When Slot 0 completes a weapon attack and Slots 1–3 are empty, if the character still has a living hostile target and combat was not cancelled, the engine automatically enqueues a **default weapon attack** (`ActionAttack`) for the next round. If the target died or vanished, the engine checks for the next nearest visible hostile within `ranges.2da` `PartyCombat` (and triggers **New Target** or **End of Combat** autopause as configured).
- **Movement Cancel**: Sustained manual directional movement (`W/S/A/D`, arrow keys, or left analog stick beyond deadzone) by the player-controlled leader immediately clears all 4 combat queue slots and aborts any uncommitted attack or non-instant cast, transitioning directly to locomotion. Moving does **not** clear queues of other party members.

### 1.3 One-Free-Inventory-Item-Per-Round Rule
- **HUD Utility Bar (`BTN_ACTION*`)**: Using a medpac, repair kit, stim, antidote, or energy shield from the HUD action bar **consumes the character's current combat round** (queued into the 4-slot queue; `spells.2da` `conjtime` `170 ms` + `casttime` `1330 ms` = `1500 ms` activation).
- **Inventory Screen Free Use**: Opening the Inventory screen (`I`) during combat and clicking **Use Item** applies a single consumable (medpac, repair kit, stim, antidote, or energy shield) **instantly without consuming the combat round or clearing the combat queue**, subject to a strict **1 free inventory item per 3.0 s combat round** limit per character:
  - Track `inventory_item_used_this_round: bool` per character.
  - Reset to `false` at the start of every new `3000 ms` combat round (and immediately on leaving combat).
  - Attempting a second inventory use in the same round is refused (in-game feedback: cannot use another item this round / button disabled until next round).
  - Opening the Equipment screen (`U`) to swap equipped armor/weapons during combat is permitted out of pause/unpause, but weapon-set switching via `ActionSwitchWeapons` takes `1000 ms` in combat (`Section 5.2`).

### 1.4 Script & AI Round Integration (`k_ai_master` / `OnCombatRoundEnd`)
At the end of every `3000 ms` round for any creature in combat (enemies, neutral combatants, and non-player-controlled companions when not in Solo mode):
1. Engine fires the creature's **`OnCombatRoundEnd`** hook (`ScriptEndRound` in UTC, typically `k_def_endconv` / `k_hen_combat` -> `k_ai_master` -> `DetermineCombatRound()`).
2. **RTwP vs. JA/Advanced Difference**: In JA/Advanced mode, `Engine::leaves_talent_to_chooser` intercepts generic AI script `ActionUseTalentOnObject` calls so the real-time chooser runs. In **RTwP mode**, `leaves_talent_to_chooser` MUST be disabled so `k_ai_master` directly drives enemy and companion combat actions according to their assigned AI script style (`Default Attack`, `Jedi Support`, `Grenadier`, `Stationary`, `Ranged`, `Melee` — `AI_STYLE_*`).
3. **Action Queue Consumption Order**:
   - `ActionAttack(oTarget, bPassive)`: Sets combat target; if out of weapon reach (`maxattackrange` from `baseitems.2da`, typically `1.5 m–2.0 m` melee, `10 m–28 m` ranged), walks/runs into range first; executes one full combat round (all APR attacks) per `3000 ms` tick; completes early if `oTarget` dies/invalidates.
   - `ActionUseFeat(nFeat, oTarget)` / `ActionUseTalentOnObject(tTalent, oTarget)` (when `tTalent` is a combat feat): Executes the requested active combat feat for one `3000 ms` round (applying its attack/Defense/damage/threat/APR modifiers for that round).
   - `ActionUseTalentOnObject` / `ActionUseTalentAtLocation` (when `tTalent` is a Force power, grenade, or item spell) and `ActionCastSpellAtObject`: Plays `conjtime` + `casttime` (`spells.2da`), deducts FP / consumes item, resolves Force Resistance + Saving Throw + impact script (`k_sp1_generic`), and occupies one `3000 ms` combat round.
   - If the player manually queued actions in Slots 0–3 for a companion, `OnCombatRoundEnd` MUST NOT overwrite the player's non-empty queue (`GetCurrentAction() != ACTION_INVALID`); `k_ai_master` only fills the next round when the queue is empty.

---

## 2. Complete d20 Attack, Defense & APR Rules (K1 & TSL)

### 2.1 Core d20 Attack Roll
For every individual attack within a round:
$$\text{Attack Total} = \text{d20} + \text{Attack Bonus}$$
- **Natural 1** (`d20 == 1`): Automatic **miss** (never threatens a critical hit).
- **Natural 20** (`d20 == 20`): Automatic **hit** and automatic **critical threat** (regardless of Defense).
- **Rolls 2–19**: Hit if and only if $\text{Attack Total} \ge \text{Target Defense}$.
- Effective hit probability is therefore clamped to $[5\%, 95\%]$.

### 2.2 Complete Attack Bonus Terms
$$\text{Attack Bonus} = \text{BAB} + \text{AbilityMod} + \text{HandMod} + \text{FeatPassive} + \text{FeatActive} + \text{FormMod} + \text{Situational} + \text{Clamp}(\text{Effects} + \text{WeaponAB},\, \text{Cap})$$

| Term | Exact K1 Rule | Exact TSL Rule | 2DA / Source |
| :--- | :--- | :--- | :--- |
| **BAB** | Sum of class BAB from `cls_atk_*.2da` (levels 1–20; extends past 20 via KJK cap rule) | Sum of class BAB from `cls_atk_*.2da` (levels 1–50) | `classes.2da` `attackbonustable` |
| **AbilityMod (Ranged)** | `DEX_mod` (`floor((DEX - 10) / 2)`) | `DEX_mod` | `Sheet::modifier` |
| **AbilityMod (Lightsaber)** | `max(STR_mod, DEX_mod)` **automatically** (no feat needed) | `STR_mod`, or `max(STR_mod, DEX_mod)` with `Finesse: Lightsabers` (`193`) — *vanilla TSL quirk: `Finesse: Melee Weapons` (`194`) also enables lightsaber finesse in original TSL exe; spec recommends honoring `193` cleanly with optional vanilla quirk flag* | `feat.2da` `193`, `194` |
| **AbilityMod (Other Melee / Baton)** | `STR_mod` (`Finesse: Melee Weapons` does not exist in vanilla K1) | `STR_mod`, or `max(STR_mod, DEX_mod)` with `Finesse: Melee Weapons` (`194`) | `feat.2da` `194` |
| **AbilityMod (Unarmed)** | `STR_mod` (never Finesse) | `STR_mod` (never Finesse) | `Delivery::Unarmed` |
| **Weapon Focus** | `+1` for matching weapon group | `+1` for matching weapon group | `feat.2da` `32,33,35,36,37` |
| **Superior Weapon Focus: Lightsaber** | N/A | `+1` / `+2` / `+3` (ranks I–III, highest applies; stacks with Weapon Focus) | `feat.2da` `156..158` |
| **Targeting I–VIII** | N/A | `+1` to `+8` ranged attack (highest tier applies) | `feat.2da` `126..133` |
| **Non-Proficiency** | `-4` if missing required weapon proficiency (and no `Proficiency All` `93`) | `-4` (same) | `baseitems.2da` `reqfeat0..4` |
| **Dueling I–III** | `+1` / `+2` / `+3` with 1 one-handed weapon of `weaponwield` `2` or `4` and an empty off hand. A stun baton does not count (checked in the K1 decompilation) | `+1` / `+2` / `+3` with 1 one-handed weapon (`weaponwield` `1,2,4`) and an empty off hand, **plus** when fighting **unarmed** (`[None, None]`) | `feat.2da` `113..115` |
| **Two-Weapon Fighting** | See table in Section 2.3 | See table in Section 2.3 (+ Superior TWF) | `feat.2da` `3,9,85`, `159..161` |
| **Melee-vs-Ranged** | **`+10`** when attacker uses melee and defender currently wields a ranged weapon | **`+6`** base; mitigated by defender's `Close Combat` (`+4`) or `Improved Close Combat` (`+2`) | `feat.2da` `139,140` |
| **Close Proximity Ranged** | **`+10`** when the ranged attacker is at most **`5.0 m`** from the target, measured in 3D (checked in the K1 decompilation) | **`0`** base; **`+1`** with `Close Combat`, **`+2`** with `Improved Close Combat` within `10.0 m` | Rulebook `ranged_close_m` (K1) and `ranged_close_tsl_m` (TSL) |
| **Multiple Attackers (Flanking)** | **None.** K1 adds no bonus when several characters attack the same target (checked in the K1 decompilation) | kjk adds `+2` per extra melee ally that attacks the same target, at most `+4`. This rule is not yet checked against TSL | Combat target tracking |
| **Dual Strike I–III** | N/A | **`+2` / `+4` / `+6`** when another ally on attacker's side is currently attacking/targeting the same enemy | `feat.2da` `190..192` |
| **Active Feat** | Power Attack/Blast `-3`, Flurry/Rapid Shot `-4/-2/-1`, Force Jump `+4` | Power Attack/Blast `-3`, Flurry `-4/-2/0`, Rapid Shot `-4/-2/0` (`+1` per Rapid Shot Bonus item), Sniper Bonus item `+4`, Force Jump `+4` | Section 3 |
| **Lightsaber Form** | N/A | Shii-Cho `+1`, Makashi `+3` vs lightsaber, Shien `+2`, Niman `+1` | Section 5.1 |
| **Versus Race/Alignment** | Weapon `iprp` attack bonus vs matching `racialtypes.2da` or `iprp_aligngrp.2da` | Same | `combat::gear::Versus` |
| **Effect / Item Bonus Cap** | Sum of item + weapon enhancement + Force/stim attack bonuses clamped to **`[-20, +20]`** | Clamped to **`[-60, +60]`** (`3×` K1 cap) | `combat::gear::Caps` |

### 2.3 Two-Weapon Fighting & Balanced Off-Hand Table
Applies whenever both weapon slots are filled (`[Some(main), Some(off)]`) OR main hand holds a double-bladed weapon (`weaponwield == 3`: double-bladed sword/vibroblade/lightsaber, quarterstaff, gaffi stick, Wookiee warblade, force pike).

| TWF Tier | Main Hand (Unbalanced) | Main Hand (Balanced Off-Hand / Double-Bladed) | Off Hand |
| :--- | :---: | :---: | :---: |
| **Untrained** | `-6` | `-4` (`+2` balanced) | `-10` |
| **Two-Weapon Fighting** (`3`) | `-6` | `-4` | `-6` |
| **Improved TWF** (`9`) | `-4` | `-2` | `-4` |
| **Master TWF** (`85`) | `-2` | `0` | `-2` |

- **Balanced Rule**: An off-hand weapon with `baseitems.2da` `weaponsize <= 2` (e.g., short sword, short lightsaber, vibroblade, or blaster pistol, which has `weaponsize == 2`) **or** any double-bladed weapon (`weaponwield == 3`, which acts as its own balanced off-hand in both executables) reduces the **main-hand** penalty by **`+2`**.
- **TSL Superior Two-Weapon Fighting (`159, 160, 161`)** (Weapon Master / Marauder): Applies to **both melee and dual blasters**:
  - Rank I: `+1` main hand, `0` off hand
  - Rank II: `+2` main hand, `0` off hand
  - Rank III: `+2` main hand, `+1` off hand (with Master TWF + Balanced, yields `+2` net main / `-1` off, or `0/-1` unbalanced; in TSL, Superior TWF reduces penalty and in executable adds directly to attack bonus).

### 2.4 Complete Defense Formula
$$\text{Defense} = 10 + \text{DexMod}_{\text{eff}} + \text{Armor} + \text{Natural} + \text{ClassDef} + \text{Dueling} + \text{Dodge/Effects} + \text{FormDef} + \text{VersusDef} - \text{Penalties}$$

1. **Effective DEX (`DexMod_eff`)**:
   - Normally $\min(\text{DEX\_mod},\; \text{ArmorMaxDex} + \text{GearDexCapBonus})$.
   - If the defender is **Debilitated** (stunned, paralyzed, horrified/feared, asleep, choked, knocked down, or frozen by Force Whirlwind): positive `DEX_mod` is stripped ($\min(\text{DEX\_mod}, 0)$) **and** an additional **`-4` Debilitated Defense penalty** applies.
   - In K1, the defender's `DEX_mod` counts in full only against an attacker the defender has seen. Against an unseen attacker who is hidden by stealth or invisibility, only a negative `DEX_mod` counts. Against any other unseen attacker, the `DEX_mod` does not count at all (checked in the K1 decompilation). kjk's Classic mode asks the engine whether the defender has seen the attacker. TSL keeps the defender's `DEX_mod` against every attacker, because TSL's rule is not yet checked.
2. **Class Defense (`acbonus.2da`)**: Automatically grants Scoundrel's Luck (`+2/+4/+6`), Jedi Sense (`+2/+4/+6`), and Droid Logic Upgrades.
3. **Dueling**: `+1 / +2 / +3` (single 1H weapon + empty off-hand; also unarmed in TSL).
4. **Effect / Force / Item Defense Bonuses**:
   - Force Aura / Shield / Armor: `+2 / +4 / +6`.
   - Burst of Speed / Knight Speed / Master Speed: `+2 / +4 / +4`.
   - Item Dodge/Defense bonuses stack up to the cap (`±20` K1 / `±60` TSL for generic effect AC; Base Armor AC and Class Defense are outside the effect cap).
5. **Active Feat Defense Penalties (last 1 round / `3000 ms`)**:
   - Critical Strike / Sniper Shot: **`-5`** (K1 & TSL).
   - Flurry: **`-4 / -2 / -1`** (K1); **`-2 / -1 / 0`** (TSL).
   - Rapid Shot: **`-4 / -2 / -1`** (K1); **`-2 / -1 / -1`** (TSL; each equipped Rapid Shot Bonus item eases penalty by `+1`, up to `0`).
6. **Attack of Opportunity & Running Penalty**:
   - **No tabletop Attacks of Opportunity** exist in K1 or TSL. Odyssey replaces AoOs on ranged attackers with the **Melee-vs-Ranged** bonus (`+10` K1 / `+6` TSL).
   - **No `-4` running Defense penalty** applies in K1 or TSL combat rolls (unlike NWN's flat-footed/running rules). Moving away from a melee attacker simply allows the attacker to finish any in-progress melee round if the runner remains within melee reach at the hit moment.

### 2.5 Strength Damage Multipliers by Wield Mode
(Applies to melee, lightsaber, baton, and unarmed only; ranged attacks add **0** STR — neither positive nor negative — in actual damage resolution.)

| Wield Configuration | K1 Main / Off STR Multiplier | TSL Main / Off STR Multiplier |
| :--- | :--- | :--- |
| Unarmed / Stun Baton | `1.0×` / — | `1.0×` / — |
| Single 1H Melee / Lightsaber (off-hand empty) | `1.0×` / — | `floor(1.5×)` (if STR > 0; `1.0×` if negative) / — |
| Dual-Wield (two separate weapons) | `1.0×` / `1.0×` | `1.0×` / `floor(0.5×)` |
| Double-Bladed Weapon (`weaponwield == 3`) | `1.0×` / `1.0×` | `floor(1.5×)` / `floor(0.5×)` |

*(Negative STR modifiers always apply at full `1.0×` to both main hand and off hand; minimum weapon damage roll before guards is `1`.)*

*(In K1, every melee hit adds the full STR modifier, in either hand and with any weapon. This is checked in the K1 decompilation. The TSL column is kjk's rule and is not yet checked against TSL.)*

### 2.6 Attacks Per Round (APR) Stacking & Caps (K1 vs TSL)
Unlike tabletop d20, **BAB never grants iterative extra attacks** in KOTOR. Every character starts at **1 base main-hand attack per 3.0 s round**.

| Source | Hand | K1 Bonus | TSL Bonus | Stacking Rules |
| :--- | :--- | :---: | :---: | :--- |
| **Base Attack** | Main | `1` | `1` | Always present |
| **Dual-Wield / Double-Bladed** | Off | `+1` | `+1` | Requires 2 weapons or `weaponwield == 3` |
| **Flurry** (Ranks I–III) | Main | `+1` | `+1` | Active melee feat |
| **Rapid Shot** (Ranks I–III) | Main | `+1` | `+1` | Active ranged feat (*K1 `MULTI_SHOT` tooltip says "+2" in `dialog.tlk`, but original K1 & TSL engines grant **`+1`**!*) |
| **Knight Speed** | Main | `+1` | `+1` | **Does NOT stack with Fury / Wookiee Rage** (highest bonus wins). *K1 quirk: Force Speed does NOT grant extra attacks during Power Blast or Sniper Shot; TSL fixes this so Speed works with all ranged feats.* |
| **Master Speed** | Main | `+2` | `+2` | Same as Knight Speed |
| **Force Enlightenment** (TSL) | Main | N/A | Casts best known Speed (`+1`/`+2`) | Also simultaneously activates best known Force Valor & Force Armor |
| **Fury** / **Improved** / **Master Fury** (TSL) | Main | N/A | `+1` / `+2` / `+2` | Marauder power (`+1` at I, `+2` at II–III); mutually exclusive with Speed extra-attack slot (highest wins) |
| **Juyo (Form VII)** (TSL) | Main | N/A | `+1` | Requires lightsaber in main hand; **stacks with Speed/Fury, Flurry, and Dual-Wield** |
| **Hard Cap (Total APR)** | **Main + Off** | **5 APR** (`4 main + 1 off`) | **6 APR** (`5 main + 1 off`) | All attacks execute and log to Messages Log (floating HUD text may show up to 5 simultaneous popups). |

---

## 3. All Active Combat Feats (K1 & TSL Ranks I–III)

### 3.1 Power Attack (`28, 17, 83`) & Power Blast (`29, 18, 82`)
| Rank | Attack Penalty | Defense Penalty | K1 Damage Bonus | TSL Damage Bonus | TSL Crit Mult Bonus | TSL Knockback (on 1st main-hand crit) |
| :--- | :---: | :---: | :---: | :---: | :---: | :--- |
| **Rank I** (Base) | `-3` | `0` | `+5` | `+3` | `+1×` | Fortitude save `DC = level + 2 × STR_mod` (Power Attack) or `level + 2 × DEX_mod` (Power Blast) |
| **Rank II** (Improved) | `-3` | `0` | `+8` | `+7` | `+1×` | Same |
| **Rank III** (Master) | `-3` | `0` | `+10` | `+12` | `+1×` | Same |

- Damage bonus applies to **every** hit in the round and **IS multiplied** on a critical hit.
- *K1 vs TSL note*: K1 grants no critical multiplier increase and no knockback; K1 Force Speed does **not** grant extra attacks with Power Blast (works normally in TSL).

### 3.2 Flurry (`11, 91, 53`) & Rapid Shot (`30, 92, 26`)
| Feat & Rank | Extra Attacks (Main) | K1 Attack / Defense | TSL Attack / Defense | Notes |
| :--- | :---: | :---: | :---: | :--- |
| **Flurry** (`11`) | `+1` | `-4` / `-4` | `-4` / `-2` | Defense penalty lasts `3000 ms` (1 round) |
| **Improved Flurry** (`91`) | `+1` | `-2` / `-2` | `-2` / `-1` | |
| **Master Flurry** (`53`) | `+1` | `-1` / `-1` | **`0` / `0`** | Zero penalties in TSL |
| **Rapid Shot** (`30`) | `+1` | `-4` / `-4` | `-4` / `-2` | TSL items with `Rapid Shot Bonus` (prop `67`) reduce penalty by `1` each (floor `0`) |
| **Improved Rapid Shot** (`92`) | `+1` | `-2` / `-2` | `-2` / `-1` | |
| **Master Rapid Shot / Multi Shot** (`26`) | `+1` | `-1` / `-1` | **`0` / `-1`** | Stacks with Knight/Master Speed in both K1 & TSL |

### 3.3 Critical Strike (`8, 19, 81`) & Sniper Shot (`31, 20, 77`)
| Rank | Attack Mod | Defense Penalty | Threat Range Multiplier | Stun Effect (on 1st main-hand hit) |
| :--- | :---: | :---: | :---: | :--- |
| **Rank I** (Base) | `0` | `-5` | **`2×`** base threat range | **Stun 6.0 s** (`6000 ms`) unless Fortitude save succeeds |
| **Rank II** (Improved) | `0` | `-5` | **`3×`** base threat range | Same |
| **Rank III** (Master) | `0` | `-5` | **`4×`** base threat range | Same |

- **Stun Save DC**:
  - **Critical Strike**: Fortitude save, `DC = base + attacker_level + STR_mod`.
  - **Sniper Shot**: Fortitude save, `DC = base + attacker_level + INT_mod` (*TSL item property `66` `Sniper Bonus` adds `+4` to hit with Sniper Shot*).
  - **Base Constant Note (`base = 0` vs `10`)**: StrategyWiki's combat-log measurements report **`DC = attacker_level + STR_mod / INT_mod`** (`base = 0`) in original K1 & TSL, whereas tabletop d20 / some community docs cite `10 + level + mod` (`base = 10`). Expose `crit_stun_dc_base` in `data/rules/` (default `0` for strict StrategyWiki combat-log parity, verified cleanly via a single rulebook knob).
  - Blocked by `IMMUNITY_TYPE_MIND_SPELLS`, `IMMUNITY_TYPE_STUN`, or `Force Immunity: Stun` (`99`).
  - Stun triggers on a **normal hit** of the first main-hand attack (does **not** require scoring a critical hit).
  - In K1, Force Speed does **not** grant extra attacks with Sniper Shot (fixed in TSL).

### 3.4 Force Jump (`101, 102, 103`)
Automatically triggers when a **Jedi Guardian** (or TSL Guardian/Weapon Master/Marauder with the feat) issues a **default regular attack** (`ActionAttack` — **never** triggers on Flurry/Power Attack/Critical Strike) while wielding a lightsaber:

| Parameter | Value |
| :--- | :--- |
| **Minimum Range** | **`10.0 m`** (2D distance from attacker to target) |
| **Maximum Range** | **`25.0 m`** (unobstructed line-of-sight and navigable landing spot at target) |
| **Attack Bonus (opening leap strike)** | **`+4`** (all ranks) |
| **Damage Bonus (opening leap strike)** | Rank I: **`+1`** (Guardian L1) · Rank II (Improved, L6): **`+2`** · Rank III (Master, L12): **`+4`** |
| **Sneak Attack Interaction** | The leap attack **always counts as a Sneak Attack** (if attacker has Sneak Attack ranks and target lacks immunity/Uncanny Dodge), regardless of whether the target was aware or facing the leaper — making Scoundrel/Guardian a signature K1 build. |
| **Extra Attacks** | Only the opening leap attack gains the `+4` attack / `+1..+4` damage bonus; if Speed/dual-wield/off-hand attacks follow in the same round, they resolve at normal bonuses (and retain Sneak Attack only if the target is otherwise eligible). |

---

## 4. Critical Hits, Blaster Bolt Deflection, Sneak Attack, Saves, Shields & Difficulty

### 4.1 Critical Hits & Keen Stacking
1. **Base Threat Width ($W_0$)**: From `baseitems.2da` `critthreat` (e.g., `1` = 20 only [5%], `2` = 19–20 [10%], `3` = 18–20 [15%]).
2. **Additive Threat Multipliers (Keen + Critical Strike/Sniper Shot)**:
   - **Keen** (weapon property / crystal) adds **`+W_0`** (`+1×` base width).
   - **Critical Strike / Sniper Shot** adds **`+(Rank) × W_0`** (`+1×` at Rank I, `+2×` at Rank II, `+3×` at Rank III).
   - **TSL Lightsaber Forms** apply a flat shift after multipliers: **Ataru** `+1` width (cap 20), **Soresu** `-1` width (floor 1, never below nat 20).
   - **Total Threat Width**:
     $$W = \text{clamp}\!\left(W_0 \cdot (1 + \mathbb{I}_{\text{keen}} + \text{CritFeatRank}) + \Delta_{\text{form}},\; 1,\; 19\right)$$
     *Example*: Lightsaber (`W_0 = 2`, 19–20) + Keen (`+2`) + Master Critical Strike (`+6`) = `W = 10` (**11–20**, 50% threat rate — maximum in K1; +1 with TSL Ataru = **10–20**, 55%).
3. **Threat Check & Confirmation Roll**:
   - Attack threatens a critical if `d20 >= 21 - W` (and attack hit) AND target does not have `IMMUNITY_TYPE_CRITICAL_HIT` (`31`).
   - Roll a second confirmation `d20`: critical is **confirmed** if:
     $$\text{d20}_{\text{confirm}} + \text{Attack Bonus} + \text{FormConfirmBonus} \ge \text{Target Defense}$$
     where `FormConfirmBonus` is **`+4`** under TSL **Juyo** (`0` otherwise). In TSL, kjk lets a natural 20 on the confirmation roll confirm the critical hit and a natural 1 fail it. In K1, the confirmation roll has no automatic result. A natural 20 confirms only when the total reaches the target's Defense, and a natural 1 confirms when it does (checked in the K1 decompilation).
4. **Multiplied vs. Non-Multiplied Damage Terms** (`M = crit_mult`, `baseitems.2da` `crithitmult`, e.g. `2`, `+1` under TSL Shien, `+1` under TSL Power Attack/Blast):
   - **Multiplied by `M`**: Weapon base dice, weapon flat bonus/enhancement, STR modifier (melee), Weapon Specialization (`+2`), Power Attack / Power Blast bonus, Precise Shot bonus, Increase Combat/Melee Damage (TSL), Makashi `+3` damage (TSL), Unarmed Specialist / Echani Strike dice (TSL), Dark Guardian/Warrior Mastery `1d8` (TSL), weapon elemental/versus bonus dice (in original Odyssey engine, bonus energy/ion/etc. dice on weapons ARE multiplied on crits, matching KJK's `damage.rs` line 709).
   - **NOT Multiplied by `M` (added once after multiplication)**: **Sneak Attack** `Nd6`, **Massive Criticals** (`itempropdef` 44), and **TSL Assassin Protocols** fractional HP loss.
   - **How K1 multiplies**: K1 rolls the weapon's dice and its bonus dice `M` separate times and adds the rolls. It multiplies the flat bonuses by `M`. A critical hit with a 1d8 weapon and a `+2` bonus at `M = 2` therefore deals 2d8 + 4 (checked in the K1 decompilation). In TSL, kjk rolls the dice once and multiplies the whole sum by `M`, because TSL's rule is not yet checked.

### 4.2 Blaster Bolt Deflection (BBD) & Reflection
When a defender wielding a **lit lightsaber** (or possessing TSL `Force Deflection` / `Force Redirection` powers) is targeted by a ranged blaster bolt:

1. **Eligibility**: Defender is not debilitated, holds a lightsaber (or has TSL `Force Deflection`/`Force Redirection` active), and has Jedi Defense (`55, 1, 24`) or an innate deflection bonus.
   - *K1 vs TSL Trigger Note*: In K1, BBD triggers when an incoming blaster attack **hits** (or misses within deflection margin) against a Jedi wielding a lightsaber; practically, the engine rolls an opposed BBD check whenever a blaster bolt would hit (and plays a deflection animation on misses too).
2. **Deflection Roll**:
   $$\text{Deflect Total} = \text{d20} + \text{BAB} + \text{JediDefenseBonus} + \text{SaberDeflect} + \text{FormDeflect} + \text{WMDeflect} + \text{ForceRedirection} - \text{AttackerPreciseShot}$$
   - **Jedi Defense (`55, 1, 24`)**: `0` (Base: unlocks deflection), **`+3`** (Improved), **`+6`** (Master).
   - **SaberDeflect**: Sum of lightsaber/crystal `Blaster Bolt Deflection` properties.
   - **TSL FormDeflect**: Soresu **`+4`**, Shien **`+2`**, Niman **`+1`**, Ataru **`-4`**, Makashi **`-5`**.
   - **TSL Weapon Master `Deflect` (`168`)**: `+1` at WM level 1, `+1` every 2 WM levels thereafter (`1 + (wm_level - 1) / 2`).
   - **TSL `Precise Shot` I–V (`240..244`)**: Attacker imposes **`-2 / -4 / -6 / -8 / -10`** penalty to defender's deflection roll.
   - **Attack Modifier does NOT apply**: Only **BAB** (not STR/DEX/Weapon Focus) adds to the deflection roll.
3. **Resolution vs. Attacker's Attack Roll (`AttackTotal`)**:
   - **Deflected (Negated)**: $\text{Deflect Total} \ge \text{AttackTotal}$ (no damage taken; bolt deflected harmlessly).
   - **Reflected Back at Shooter**: $\text{Deflect Total} \ge \text{AttackTotal} + 10$ (beats attacker's roll by **10 or more**; requires Jedi Defense / lightsabers or TSL `Force Redirection` — `Force Deflection` alone only deflects, never reflects). Reflected bolt resolves as an attack back on the original shooter using the original weapon's damage (scaled by Difficulty if hitting a party member!).
   - **TSL Shien Special**: Under **Shien (Form V)**, successful deflection has an enhanced reflection angle/roll bonus (`+2` deflection directly widens the `+10` reflection band).

### 4.3 Sneak Attack (`60..69`, Ranks I–X = `1d6..10d6`)
- **Range Limit**: Target must be within **`10.0 m`** (for melee/ranged stealth, rear-arc, or unaware strikes; *debilitated* targets bypass the 10 m limit in K1/TSL StrategyWiki rules, though keeping a uniform `10.0 m` check for ranged non-debilitated is mandatory).
- **Trigger Conditions (any one suffices)**:
  1. Target is **Debilitated** (stunned, paralyzed, horrified/feared, asleep, choked, knocked down, or in Force Whirlwind).
  2. Attacker is in **Stealth Mode** (first attack breaking stealth) or under unspotted invisibility.
  3. Target is **Unaware** (out of combat / has not yet noticed the attacker).
  4. Attacker strikes from target's **Rear Arc** (rear `90°` cone, $\cos\theta \le -\frac{\sqrt{2}}{2}$) while target is engaged with another foe — **negated** if target has **Uncanny Dodge 1 or 2** (`56, 57`).
  5. Attacker performs a **Force Jump** opening strike (Section 3.4).
- **Application**: Triggers on **every successful hit** in the round against an eligible target (including off-hand and Speed/Flurry attacks). Blocked by `IMMUNITY_TYPE_SNEAK_ATTACK` (`30`) or `IMMUNITY_TYPE_CRITICAL_HIT` (`31`). Never multiplied on critical hits.
- **K1's own rule (checked in the K1 decompilation)**. The conditions above are kjk's TSL rule. K1 counts a hit as a sneak attack in three cases:
  1. The target is stunned or dying. kjk's Classic mode uses its debilitated set for "stunned", and does not yet count a dying target.
  2. The target has not seen the attacker. A ranged attacker must be at most `10.0 m` away (rulebook `sneak_range_m`).
  3. The attacker stands more than `45°` off the direction the target faces, measured in 3D (rulebook `sneak_facing_deg`). A ranged attacker must be at most `10.0 m` away.
  - An immunity to sneak attacks or to critical hits blocks only cases 1 and 2. An immune target still takes a sneak attack from an attacker who stands off its facing.

### 4.4 Saving Throws, Evasion & Force Resistance
1. **Saving Throw Roll**:
   $$\text{d20} + \text{SaveTotal} \ge \text{DC}$$
   - `SaveTotal = BaseSave(cls_st_*.2da) + KeyAbilityMod + Conditioning(+1/+2/+3) + Gear/Effects(capped ±20 K1 / ±60 TSL)`.
   - Key abilities: **Fortitude** = `CON`, **Reflex** = `DEX` (+ `+2/+4` Uncanny Dodge 1/2 vs grenades), **Will** = `WIS`.
   - **Natural 1** always fails; **Natural 20** always succeeds.
2. **Force Power Save DC**:
   $$\text{DC} = \text{Base} + \text{CasterLevel} + \text{WIS\_mod} + \text{CHA\_mod} + \text{ForceFocus} + \text{CasterFormDCMod} - \text{TargetFormSavesVsFP}$$
   - `Base` is `5` in K1 and TSL, except TSL Force Scream / Improved Force Scream / Master Force Scream (`spells.2da` rows `159..=161`), which use `10`. Without a creature caster, `GetSpellSaveDC` returns `14`.
   - `ForceFocus`: `+1 / +2 / +4` in K1; `+2 / +3 / +4` in TSL.
   - *(In TSL, `k_sp1_generic` applies Form DC modifiers: caster Force Mastery `+2`; target Makashi or Force Focus `-2`, else Niman `-1`, else Juyo or Force Mastery `+4`; Shii-Cho, Soresu, Ataru, Shien, and Force Potency make no DC change. Clamped at `0`.)*
3. **Evasion (`125`)**: On a **successful Reflex save** against a grenade, mine, or Force power that normally deals half damage on a save, the target takes **0 damage**.
4. **Force Resistance (`ResistForce`)**:
   - Checked **before** saving throws for resistible Force powers (Force Suppression & Force Breach cannot be resisted).
   - Target's Force Resistance value:
     $$\text{FR} = \max\!\left(\text{GearFR},\; \text{PowerFR}\right), \quad \text{PowerFR} = \begin{cases} 10 + \text{TargetLevel} & \text{Resist Force} \\ 15 + \text{TargetLevel} & \text{Force Immunity} \end{cases}$$
   - Caster's breach roll:
     $$\text{d20} + \text{CasterLevel} \ge \text{FR}$$
     If the roll fails, the Force power is completely negated (0 damage, 0 status effect). *(Natural 1/20 do NOT auto-fail/auto-succeed on SR/FR checks in d20/Odyssey, though check if `d20 + CL >= FR`.)*

### 4.5 Damage Mitigation Order, Energy Shields, Toughness & Difficulty
When a hit deals damage of type $T$ (a multi-type weapon deals the type the target mitigates least), mitigation executes in this **exact 5-step pipeline**:

1. **Damage Immunity / Vulnerability (%)**:
   - Sum all immunity (`-X%`) and vulnerability (`+Y%`) modifiers for type $T$; scale damage by $(100 - \text{Immunity} + \text{Vulnerability}) / 100$. At $\ge 100\%$ immunity, damage becomes `0` immediately.
2. **Energy Shields (`forceshields.2da`)**:
   - Only one shield active at a time (`200 s` duration or until pool `amount` = 0).
   - Applies only if damage type $T$ is in the shield's `damageflags`.
   - Per-hit absorption cap: `resistance` column of `forceshields.2da` (or remaining shield pool).
   - **Vulnerability Drain (`vulnerflags`, e.g., Ion)**: Damage of a vulnerable type drains the shield's pool at **`2×`** rate (`pool -= 2 × absorbed`). Excess damage past the cap or depleted pool passes through to Step 3.
3. **Toughness & Prestige DR Feats**:
   - **Improved Toughness (`123`)**:
     - **K1**: `-2` flat off physical damage (Bludgeoning, Piercing, Slashing) per hit.
     - **TSL**: `-floor(max(damage - 20, 0) / 10)` (10% of damage above 20) off **all** damage types.
   - **Wookiee Toughness I / II / III (`95, 224, 225`)**:
     - Rank I: `-2` flat.
     - Rank II (TSL): `-5 - floor(max(damage - 5, 0) / 20)` (5 flat + 5% of remainder).
     - Rank III (TSL): `-8 - floor(max(damage - 8, 0) / 10)` (8 flat + 10% of remainder).
   - **Ignore Pain I–III (`150..152`) / Inner Strength I–III (`169..171`)** (TSL, highest rank across both lines): **`-5% / -10% / -15%`** off remaining damage.
4. **Damage Resistance (Flat Points)**:
   - Highest single active resistance for type $T$ (e.g., `Energy Resistance` = `15` vs sonic/fire/cold/electrical/energy; armor/implant resistances; physical soak vs enhancement) is subtracted once (resistances of the same type do **not** stack). Floored at `0`.
5. **Combat Difficulty Multiplier** (applied to **damage suffered by party members**, including friendly-fire grenades & reflected bolts; floor-rounded):
   - **Easy**: **`0.5×`** damage taken by party (enemies also cannot score critical hits against the party on Easy in K1/TSL).
   - **Normal**: **`1.0×`** damage taken by party.
   - **Difficult**: **`1.5×`** damage taken by party.

---

## 5. TSL-Specific Systems

### 5.1 All 7 Lightsaber Forms & 4 Force Forms (`spells.2da` 258–268, `formmask = 0x40`)
Switching Forms takes **no action, 0 ms, and 0 FP** (can be switched freely while paused or mid-combat). Lightsaber Forms (`258..264`) require a **lightsaber in the main (right) hand** (`IsWieldingLightsaber`, still applying bonuses to off-hand attacks even if off-hand is a melee weapon); Force Forms (`265..268`) are always active regardless of weapon.

#### Lightsaber Forms (Forms I–VII)
*(Verified against TSL's executable in `data/rules/forms.toml` and `k_sp1_generic` `IsFormActive` hooks.)*

| Row | Form (In-Game Name) | Attack | Def vs Target | Def vs Others | Damage | Crit Threat / Mult / Confirm | Bolt Deflect | Saves vs FP* | Force / Extra |
| :-: | :--- | :---: | :---: | :---: | :---: | :--- | :---: | :---: | :--- |
| `258` | **Shii-Cho** (*Determination*) | `+1` | `0` | `+3` | `0` | — | `0` | `0` | — |
| `259` | **Makashi** (*Contention*) | `+3` (vs saber) | `0` | `0` | `+3` | — | `-5` | `+2` | — |
| `260` | **Soresu** (*Resilience*) | `0` | `+2` | `0` | `0` | Threat `-1` (min 1) | **`+4`** | `0` | — |
| `261` | **Ataru** (*Aggression*) | `0` | `+3` | `-2` | `0` | Threat **`+1`** (max 20) | `-4` | `0` | — |
| `262` | **Shien** (*Perseverance*) | `+2` | `-5` | `0` | `0` | Crit Mult **`+1×`** | **`+2`** | `0` | — |
| `263` | **Niman** (*Moderation*) | `+1` | `+1` | `+1` | `0` | — | `+1` | `+1` | Combat FP regen base `= 0.3×` OOC |
| `264` | **Juyo** (*Ferocity*) | `0` | `-2` | `-4` | `0` | Confirm **`+4`** | `0` | `-4` | **`+1` main-hand APR** |

#### Force Forms (Force Forms I–IV)
| Row | Form (In-Game / Internal) | Force Power Damage | Force Power Duration | Own Force DC | Own Saves vs FP* | FP Cost Mult | FP Regen Modifier |
| :-: | :--- | :---: | :---: | :---: | :---: | :---: | :--- |
| `265` | **Force Channel** (`FORM_FORCE_I_FOCUS`) | **`+3`** flat per damage roll (`k_sp1_generic`) | `0%` | `0` | `+2` | `1.0×` | **`+0.5`** to regen rate (in & out of combat) |
| `266` | **Force Potency** (`FORM_FORCE_II_POTENCY`) | **`+30%`** (truncated) | `0%` | `0` | `0` | **`1.2×`** (`+20%`, floor) | — |
| `267` | **Force Affinity** (`FORM_FORCE_III_AFFINITY`) | `0%` | `0%` | `0` | `0` | `1.0×` | Combat FP regen base **`= 0.6×`** OOC (`+500%` over base `0.1×`) |
| `268` | **Force Mastery** (`FORM_FORCE_IV_MASTERY`) | `0%` | **`+50%`** | **`+2`** (enemies `-2` saves) | `-4` | **`1.2×`** (`+20%`, floor) | — |

*\*Recall TSL's Saves-vs-FP implementation: positive values reduce incoming enemy Force Power DC by that amount; negative values increase incoming enemy Force Power DC by that amount (`k_sp1_generic`).*

- **Automatic Form Grants**: All Jedi learn 4 base forms at Jedi levels 11–14 (Guardian: Shii-Cho, Makashi, Soresu, Force Channel; Consular: Shii-Cho, Force Channel, Makashi, Soresu; Sentinel: Shii-Cho, Soresu, Force Channel, Makashi). The 3 Lost Jedi Masters teach up to 3 advanced forms based on base/prestige class and alignment (7 total learned per playthrough).

### 5.2 Weapon Set Swapping (`ActionSwitchWeapons`)
- Characters have **2 Weapon Sets** (Set I & Set II: main + off-hand pair each).
- Triggered via HUD `BTN_SWAPWEAPONS`, hotkey (`B` in KJK / `X` or `Tab`-adjacent in TSL), or script `ActionSwitchWeapons`.
- **Out of Combat**: Instant (`0 ms`).
- **In Combat**: Clears the character's combat action queue, executes as a **`1000 ms` (`combat.timing.swap_ms`)** combat round action (`CSWSCombatRound::AddSwitchWeaponsAction`), exchanges active weapon sets immediately, and re-queues `ActionAttack` on the current target if one existed.

### 5.3 Prestige Classes & Alignment Mastery Bonuses
- **Alignment Mastery Thresholds**: Full Light Side (`GoodEvil >= 100`) or Full Dark Side (`GoodEvil <= 0`).
  - **K1**: Applies to the **player character only** (single Jedi class).
  - **TSL**: Applies to **player and all Jedi companions**, and **base Jedi class mastery stacks with prestige class mastery**!

| Class Group | Full Light Side (`100`) | Full Dark Side (`0`) |
| :--- | :--- | :--- |
| **Jedi Guardian** / **Weapon Master** / **Sith Marauder** | `+3 STR` (per eligible class) | `+1d8` weapon damage on every armed attack (excludes unarmed) |
| **Jedi Sentinel** / **Jedi Watchman** / **Sith Assassin** | `+3 CON` (per eligible class) | K1: **Poison Immunity** · TSL: **`+3 DEX`** (per eligible class) |
| **Jedi Consular** / **Jedi Master** / **Sith Lord** | K1: **`+3 CHA`** · TSL: **`+3 WIS`** (per eligible class) | `+50` Max Force Points (per eligible class) |

- **TSL Prestige Combat Feats**:
  - **Weapon Master / Marauder**: Superior TWF I–III (`159..161`), Superior Weapon Focus: Lightsaber I–III (`156..158`), Inner Strength I–III (`169..171`) / Ignore Pain I–III (`150..152`, `5%/10%/15%` DR), Increase Melee Damage I–III (`172..174`, `+2/+4/+6`) / Increase Combat Damage I–III (`153..155`, `+2/+4/+6`), Deflect (`168`), Fury I–III (Marauder: `+1/+2/+2` APR + `+1` dmg per kill up to `+6`, bypassing item cap).
  - **Watchman / Assassin**: Sneak Attack I–X (`60..69`), Force Camouflage (`spells.2da` — grants 1 virtual Stealth rank if untrained), Stealth Run (`197`).
  - **Jedi Master / Sith Lord**: Inspire Followers / Crush Opposition, enhanced Influence pull (`1.2×..2.0×` at prestige levels `6/10/14/18`).

### 5.4 Unarmed Specialist, Echani Strike, Repulsor Strike & Assassin Protocols
- **Unarmed Specialist I–VIII (`212..219`)**: Adds **`1d4` to `8d4`** bludgeoning damage to unarmed attacks (highest tier applies; multiplied on crits; granted automatically to Jedi classes).
- **Echani Strike I–III (`209..211`, Handmaiden)**: Adds **`1d4 / 2d4 / 3d4`** unarmed damage (stacks with Unarmed Specialist) + **`10% / 15% / 20%`** chance on hit to Knockdown (Fortitude `DC = 15 + attacker_level`).
- **Repulsor / Electrical / Gravitonic Strike (`221..223`, Bao-Dur)**: Adds **`1d6 / 2d6 / 3d6`** electrical damage to unarmed attacks + **`10% / 15% / 20%`** chance on hit to Slow for `2` rounds (`6000 ms`, Fortitude `DC = 15 + attacker_level`).
- **Assassin Protocols I–III (`228..230`, HK-47)**: On a critical hit leaving target alive, **`20%`** chance to deal extra damage equal to **`1/4`, `1/3`, or `1/2`** of target's remaining HP (Fortitude `DC = 10 + attacker_level`).
- **Shield Breaker (`220`, HK droids)**: Active melee/unarmed strike that immediately collapses target's active Energy Shield on hit.

### 5.5 Stealth Run & Remote / Puppets
- **Stealth Run (`197`)**: Allows full running speed while in Stealth Mode (normally capped to walk speed, `walk_axis = 64/127`). Spot/listen checks still apply the running modifier (`-5` to watcher spot while watcher runs; moving sneaker loses the `-5` still-sneaker bonus). Items with `Special Walk` (`prop 52`) still force walking.
- **Puppets (Bao-Dur's Remote, `progression.party.puppets_joined = 2`)**:
  - Follows owner via `ActionFollowOwner(fRange)` (holds queue while within 2D range; queues run + follow when owner moves farther; persists until queue cleared or puppet dies).
  - Non-targetable/plot-protected in specific story sections (`001EBO`, Malachor V); controllable directly when scripted as solo party leader (e.g., Malachor V Remote sequence).

---

## 6. All 7 KOTOR Autopause Triggers & Exact Banner Text / Behavior

Original K1 and TSL expose **7 autopause triggers** (configured via the `optautopause` / `optautopause_p` options screen and persisted in `swkotor.ini` / `swkotor2.ini` under `[Autopause Options]`).

When any enabled trigger fires in RTwP mode, the simulation pauses immediately (`paused = true`), freezes the `3000 ms` combat round clock and all actor motion/timers, lights `TB_PAUSE`, and displays the pause reason banner in **`LBL_CMBTMODEMSG`** over **`LBL_CMBTMSGBG`** (top-center of `mipc28x6` / `mipc28x6_p`). Pressing `Space` (or clicking `TB_PAUSE`) resumes cleanly.

| # | Trigger Name | INI Key (`[Autopause Options]`) | Default (K1 / TSL) | Exact Banner Text (`LBL_CMBTMODEMSG`) | Exact Firing Condition |
| :-: | :--- | :--- | :---: | :--- | :--- |
| **1** | **Enemy Sighted** | `Enemy Sighted` | `1` (On) | `PAUSED: Enemy Sighted` *(K1/TSL `dialog.tlk` combat-pause prefix + reason)* | The character the player controls sees a living, hostile creature that is less than 30 m away and in its line of sight, while that character is out of combat. The game pauses once per encounter, not once per enemy. After the first pause, no new enemy pauses the game until no enemy has been in view for 10 seconds, or until a party member has left combat and no enemy is in view. A conversation clears this memory. See the note on Enemy Sighted below. |
| **2** | **End of Combat Round** | `End Of Combat Round` *(or `End Round`)* | `0` (Off) | `PAUSED: End of Combat Round` | The currently controlled party leader's `3000 ms` combat round finishes and its next round is about to begin (lets tactical players queue every round turn-by-turn). |
| **3** | **Mine Sighted** | `Mine Sighted` | `1` (On) | `PAUSED: Mine Sighted` | Any active party member's Awareness check detects a previously hidden hostile mine/trap (`traps.2da`). Fires once per newly revealed mine so the party stops before stepping on it. |
| **4** | **Party Member Downed** | `Party Killed` | `1` (On) | `PAUSED: Party Member Downed` *(K1: `Party Member Killed` / `Party Member Downed`)* | Any active party member (leader or companion) drops to `0 HP` and enters the Downed/Incapacitated state (fires before party-wipe check if others remain standing). |
| **5** | **Target Incapacitated / Killed** | `Action Menu` / `Target Incapacitated` *(see note below)* | `0` (Off) | `PAUSED: Target Incapacitated` | The leader's current hostile target becomes killed (`0 HP`) or incapacitated (stunned/paralyzed/horrified/knocked down), letting the player switch targets or capitalize on Sneak Attack. |
| **6** | **New Target** | `New Target Selected` | `0` (Off) | `PAUSED: New Target` *(or `New Target Selected`)* | A party member's previous combat target dies/disengages and the engine automatically acquires a new hostile target, OR the player explicitly cycles/clicks onto a new hostile target during combat. |
| **7** | **End of Combat** | `Combat End` *(K1/TSL 7th trigger)* | `0` (Off) | `PAUSED: End of Combat` | All hostiles in the active engagement are defeated/neutralized and the party transitions out of combat (lets players heal/loot/re-enter Stealth before moving). |

- **Enemy Sighted**: K1 checks once a frame, from the character the player controls only. A companion who sees an enemy does not pause the game. When the player uses, locks or bashes a door, K1 holds back the next Enemy Sighted or Mine Sighted pause within 5 seconds. The held pause fires 1 second later if the player's character is not in combat. kjk's Classic mode does the same, with two differences. In co-op, every character that a player controls looks for enemies, and the party shares one memory. A held pause that meets a character in combat is dropped, where K1 keeps it stored and then skips both checks until the player leaves the area (`QUIRKS.md`, Q-0771).
- **Manual Pause Banner**: Pressing `Space` / `Pause` / `TB_PAUSE` manually displays **`PAUSED`** (or **`COMBAT PAUSED`** when in combat) in `LBL_CMBTMODEMSG`.
- **Action Menu Pause (`Action Menu` INI key in K1/TSL)**: Optional 8th legacy checkbox on `optautopause` in PC builds that pauses when the player opens/cycles the target action menu; can be folded cleanly alongside the 7 core combat triggers in `optautopause`.
- **Co-op Policy**: In single-player RTwP, autopause triggers freeze the simulation directly. In co-op (2+ seats), autopause triggers default to **Off** (or host-only opt-in), and manual pause routes through KJK's existing break banner (`Paused by player N`, `crates/game/src/party_calls.rs`).
- **Debouncing**: If multiple triggers fire on the same 8 ms tick (e.g., Target Killed + End of Combat), pause once and display the highest-priority banner (`Party Member Downed` > `End of Combat` > `Enemy Sighted` > `Mine Sighted` > `Target Incapacitated` > `New Target` > `End of Combat Round`).

---

## 7. Authentic K1 `mipc28x6` & TSL `mipc28x6_p` HUD Control Inventory

KJK loads the HUD via `crates/ui/src/screens/hud.rs` (`LAYOUT = "mipc28x6"`, mapped by `skin::moved` to `"mipc28x6_p"` for the TSL skin) and populates its data in `crates/game/src/hud.rs`. In JA/Advanced mode, `hud.rs` hides the `HIDDEN` prefix list (`LBL_CMBT`, `LBL_COMBATBG`, `LBL_QUEUE`, `BTN_CLEAR`, `TB_`, `BTN_ACTIONUP`, `BTN_ACTIONDOWN`, etc.) and `BTN_SWAPWEAPONS`. **In RTwP mode, these authentic controls MUST be unhidden and wired live.**

### 7.1 Complete HUD Control Tag Inventory

| Region | Exact Control Tags | Role & Behavior in RTwP | K1 (`mipc28x6`) vs TSL (`mipc28x6_p`) Delta |
| :--- | :--- | :--- | :--- |
| **Combat Queue** (Bottom Center) | `LBL_QUEUE0`..`LBL_QUEUE3`, `LBL_COMBATBG1`, `LBL_COMBATBG2`, `LBL_COMBATBG3`, `BTN_CLEARALL`, `BTN_CLEARONE` | 4-slot FIFO queue icons (`0` = current executing action, `1..3` = queued); backings `LBL_COMBATBG1..3` frame the queue; `BTN_CLEARONE` cancels slot 0 / next; `BTN_CLEARALL` clears all 4 slots. Always narrowed toward window center (`hud::MIDDLE`). | Identical tags in K1 & TSL; TSL adds green skinning and slight bottom-center padding. |
| **Combat Message / Pause Banner** (Top Center) | `LBL_CMBTMODEMSG`, `LBL_CMBTMSGBG`, `LBL_CMBTMSG` | Displays `PAUSED`, `COMBAT PAUSED`, `PAUSED: <Trigger>`, or round notices. Note `hud::known` respects mod renames (e.g., `*LBL_CMBTMODEMSG`). | Identical tags; K1 uses blue frame, TSL green frame. |
| **Floating Target Carousel** (3 Slots over Target) | `LBL_NAME`, `LBL_NAMEBG`, `LBL_HEALTHBG`, `PB_HEALTH`, `BTN_TARGET0`..`BTN_TARGET2`, `LBL_TARGET0`..`LBL_TARGET2`, `BTN_TARGETUP0`..`BTN_TARGETUP2`, `BTN_TARGETDOWN0`..`BTN_TARGETDOWN2`, `LBL_ACTIONDESC`, `LBL_ACTIONDESCBG` | Floats `32 px` (`FLOAT_GAP`) above target's world menu point inside `FLOAT_AREA` (`LBL_ARROW_MARGIN`, `LBL_MENUBG`, `TB_PAUSE`), lingering `0.5 s` (`FLOAT_LINGER`) on pointer leave. 3 columns: **Slot 0** = Weapon Attacks & Combat Feats (Default, Flurry/Rapid, Power Attack/Blast, Critical/Sniper); **Slot 1** = Offensive Force Powers / Droid Weapons; **Slot 2** = Grenades / Context Skills (Security, Demolitions Disarm/Recover, Bash, Open, Talk). Up/Down arrows cycle within each column; clicking `BTN_TARGETn` queues that action. `PB_HEALTH` tints red (`HOSTILE`) or `poison_bar` when poisoned. | Identical tags in K1 & TSL! (In JA/Advanced mode, KJK hides `BTN_TARGETUP*`/`BTN_TARGETDOWN*`; RTwP MUST show them whenever a column has >1 entry.) |
| **Utility / Action Bar** (Bottom Left) | `BTN_ACTION0`..`BTN_ACTION5`, `LBL_ACTION0`..`LBL_ACTION5`, `BTN_ACTIONUP0`..`BTN_ACTIONUP5`, `BTN_ACTIONDOWN0`..`BTN_ACTIONDOWN5`, `LBL_MOULDING3` | Quick-use slots with up/down cycle arrows. **K1 has 3 slots (`0..2`)**: `0` = Friendly/Self Force Powers (hotkey `4`), `1` = Medical Items (`5`), `2` = Shields/Stims (`6`). **TSL has 6 slots (`0..5`)**: `0` = Friendly Force Powers (`4`), `1` = Medpacs/Repair (`5`), `2` = Stims (`6`), `3` = Energy Shields (`7`), `4` = Mines (`8`), `5` = Lightsaber/Force Forms (`9`). | **Major K1 vs TSL Delta**: K1 `mipc28x6` defines `0..2` (3 slots); TSL `mipc28x6_p` defines `0..5` (6 slots) + `BTN_SWAPWEAPONS`. |
| **Mode Toggles & Weapon Swap** (Bottom Right / Center) | `TB_PAUSE`, `TB_SOLO`, `TB_STEALTH`, `BTN_SWAPWEAPONS` | `TB_PAUSE` toggles tactical pause (`Space`, lit when paused); `TB_SOLO` toggles Solo mode (`V`, lit when active); `TB_STEALTH` toggles Stealth mode (`G`, lit when stealthed); `BTN_SWAPWEAPONS` swaps Weapon Set I ↔ II (TSL only). | **Delta**: `BTN_SWAPWEAPONS` exists only in TSL `mipc28x6_p` (K1 has single weapon set). In JA mode KJK relocates `TB_SOLO` via `solo_beside_portrait`; in RTwP keep authentic layout anchor! |
| **Party Portraits & Bars** (Bottom Left/Right) | `LBL_CHAR1..3`, `BTN_CHAR1..3`, `LBL_BACK1..3`, `PB_VIT1..3`, `PB_FORCE1..3`, `LBL_LEVELUP1..3`, `LBL_LVLUPBG1..3`, `LBL_CMBTEFCTINC1..3`, `LBL_CMBTEFCTRED1..3`, `LBL_DEBILATATED1..3`, `LBL_DISABLE1..3` | `1` = current leader, `2..3` = companions (click switches leader). `PB_FORCE*` hidden when `max_fp == 0`. `LBL_CMBTEFCTINC*` (up to 9 on leader, 5 on companions) = active buff icons/arrows; `LBL_CMBTEFCTRED*` = debuffs; `LBL_DEBILATATED*` = portrait overlay when stunned/downed. | **Delta**: K1 `mipc28x6` includes `LBL_LVLUPBG1..3` dark backing under level-up arrow; TSL `mipc28x6_p` omits `LBL_LVLUPBG*` (KJK already synthesizes it via `hud::backed`). Portrait alignment: K1 puts portraits bottom-left; TSL puts portraits bottom-left with utility bar shifted right/adjacent. |
| **Minimap** (Top Left) | `LBL_MAP`, `LBL_MAPVIEW`, `LBL_MAPBORDER`, `BTN_MINIMAP`, `LBL_ARROW`, `LBL_ARROW_MARGIN` | Area map clipped to `LBL_MAPVIEW` with fog-of-war + rotated player arrow (`LBL_ARROW`). Click opens Map screen (`M`). | Identical tags. |
| **Quick Menu Buttons** (Top Right) | `BTN_EQU`, `BTN_INV`, `BTN_CHAR`, `BTN_ABI`, `BTN_MSG`, `BTN_JOU`, `BTN_MAP`, `BTN_OPT`, `LBL_MENUBG` | 8 top-right screen shortcut buttons (hidden together when Feedback option `HIDE_MENU_BUTTONS` is on). | Identical tags; TSL maps `BTN_MSG` slot to Party Selection (`partyselect_p`) and moves Messages inside Journal. |
| **Status Flash Icons** | `LBL_JOURNAL`, `LBL_CASH`, `LBL_PLOTXP`, `LBL_ITEMRCVD`, `LBL_ITEMLOST`, `LBL_LIGHTSHIFT`, `LBL_DARKSHIFT`, `LBL_STEALTHXP` | Brief notification icons lit on journal update, credits, XP, item add/remove, alignment shift, and stealth XP. | Identical tags (`LBL_STEALTHXP` used in TSL / optional in K1). |

### 7.2 Cursor Icon Resrefs (`swpc_tex_gui.erf` / `gui_mp_*`)
Each cursor has an up/hover (`*u`) and down/pressed (`*d`) texture variant (fallback `gui_mp_defaultu` / `gui_mp_cursor`):

| Context | Hover Resref (`u`) | Pressed Resref (`d`) | Usage |
| :--- | :--- | :--- | :--- |
| **Default Pointer** | `gui_mp_defaultu` *(alias `gui_mp_cursor`)* | `gui_mp_defaultd` | Free cursor over UI or walkable ground |
| **Attack / Hostile** | `gui_mp_attacku` | `gui_mp_attackd` | Hovering over hostile creature or bashable hostile placeable |
| **Dialogue / Talk** | `gui_mp_talku` | `gui_mp_talkd` | Hovering over non-hostile conversable NPC |
| **Use / Container** | `gui_mp_useu` | `gui_mp_used` | Hovering over lootable container, terminal, or corpse |
| **Door / Transition** | `gui_mp_dooru` | `gui_mp_doord` | Hovering over unlocked/locked door or area transition |
| **Trap / Mine** | `gui_mp_trapu` | `gui_mp_trapd` | Hovering over detected hostile mine |
| **Select / Party** | `gui_mp_selectu` | `gui_mp_selectd` | Selecting neutral target or party member |
| **No-Action / Blocked** | `gui_mp_invalidu` | `gui_mp_invalidd` | Unreachable/invalid click target (optional QoL click-to-move feedback) |

---

## 8. Controls & QoL Matrix

### 8.1 Original PC & Original Xbox Gamepad Controls vs. KJK QoL Additions

| Action | Original PC (K1 / TSL) | Original Xbox Gamepad | KJK RTwP QoL Option / Addition |
| :--- | :--- | :--- | :--- |
| **Pause / Unpause** | `Space` or `Pause` | `White` button (`RB` on modern pads) | `Space` (KB) / `RB` or `View/Back` (pad); clicking `TB_PAUSE` |
| **Move Forward / Back** | `W` / `S` | Left Stick Up / Down | `W` / `S` + optional **Click-to-Move** (LMB on walkable floor when not hovering an entity, pathing via `sim::walk::Walker`) |
| **Turn vs. Strafe** | `A` / `D` = Pan Camera; `Z` / `C` = Strafe | Left Stick Left/Right = Move/Turn; Right Stick = Orbit Camera | **Control Scheme Toggle**: *Classic KOTOR* (`A`/`D` pan, `Z`/`C` strafe, `LMB+RMB` forward) **OR** *Modern WASD+RMB* (`A`/`D` strafe, hold `RMB` for smooth mouselook & character steer, `LMB` free cursor select/interact!) |
| **Camera Orbit (Paused or Live)** | Hold `RMB` or `Ctrl` + Mouse, or `A`/`D` | Right Stick Left / Right; Click `RS` = First-Person Look | **Smooth Pause Camera Orbit**: Full 360° yaw + pitch orbit and mouse-wheel zoom while paused (original K1/TSL locked vertical pitch and felt stiff during pause) |
| **Select / Cycle Targets** | `LMB` click; `Q` / `E` cycle nearest targets | `LT` / `RT` cycle targets | `LMB` click + `Q`/`E` cycle + `LT`/`RT` on pad; optional smart nearest-hostile auto-target |
| **Default Action / Queue Attack** | `LMB` click target or `R` | `A` (Execute default) / `X` (Add to queue) | `LMB` on target queues default attack/interact; `LMB` on `BTN_TARGET0..2` queues chosen column action; **Mouse Wheel** over target slot cycles its column |
| **Target Carousel Slots 1–3** | `1`, `2`, `3` (activate left/mid/right target column) | `D-Pad Left/Right` select column, `D-Pad Up/Down` cycle ability, `A`/`X` queue | Preserve `1`/`2`/`3` + clickable `BTN_TARGETUP*`/`BTN_TARGETDOWN*` + mouse-wheel hover scroll |
| **Utility Bar Slots** | K1: `4` (Power), `5` (Med), `6` (Shield/Stim) · TSL: `4..9` | `D-Pad` via utility focus / triggers | Preserve `4..9` + clickable `BTN_ACTION0..5` + optional KJK Power Wheel (`F` hold) for rapid spell selection without scrolling arrows |
| **Cancel Slot / Cancel Combat** | `Y` (Clear 1) / `F` (Cancel all) | `Y` (Clear action) / `B` (Cancel) | `Y` / `F` + `BTN_CLEARONE` / `BTN_CLEARALL` + movement auto-cancel |
| **Switch Party Leader** | `Tab` or click `LBL_CHAR2..3` | `Black` button (`LB` on modern pads) | `Tab` / `F1–F3` / portrait click / `LB` |
| **Solo Mode / Stealth / Weapon Swap** | `V` (Solo) · `G` (Stealth) · TSL `BTN_SWAPWEAPONS` | `Back` (Solo) | `V` / `G` / `B` (Weapon Swap) + clickable `TB_SOLO` / `TB_STEALTH` / `BTN_SWAPWEAPONS` |
| **Weapon Flourish** | `X` | `Y` (out of combat) | `X` (out of combat) |
| **Quick Save / Quick Load** | `F4` / `F5` | Start → Save | Configurable (`F4`/`F5` Classic or `F5`/`F9` KJK default) |
| **Menus** | `I` Inv, `U` Equip, `P` Char, `K` Abilities, `L`/`J` Journal, `M` Map, `O` Options, `Esc` | `Start` | Identical shortcuts + clickable top-right `MENU_BUTTONS` |

### 8.2 Seamless Live Mode Switching (RTwP ↔ JA ↔ Advanced)
`SaberRules` (or a unified `CombatMode` enum extending `SaberRules::Ja` and `SaberRules::DuelAdvanced` with `CombatMode::Rtwp`) MUST support **seamless live switching mid-session** (via Combat Options or an optional quick hotkey, host-authoritative in co-op) with zero restart or save reload:

1. **Entering RTwP from JA / Advanced**:
   - Clear any in-flight JA saber swing, charge, Power Blast hold, Sniper Shot steady, grab, or Stamina guard state (`Fighter::saber`, `Shooting::interrupt`).
   - Reset each fighter's `3000 ms` round clock (`round_elapsed_ms = 0`) and stagger mutually engaged melee pairs by `1500 ms`.
   - Disable `leaves_talent_to_chooser` so `k_ai_master` resumes full round-by-round control of enemies and uncommanded companions.
   - Unhide RTwP HUD elements (`LBL_QUEUE0..3`, `LBL_COMBATBG1..3`, `BTN_CLEARONE`, `BTN_CLEARALL`, `TB_PAUSE`, `BTN_TARGETUP/DOWN*`, `BTN_ACTIONUP/DOWN*`, `BTN_SWAPWEAPONS`), switch pointer to free-cursor mode (with `gui_mp_*` icons), and enable configured Autopause triggers.
2. **Leaving RTwP for JA / Advanced**:
   - Unpause any active RTwP tactical pause (preserving explicit co-op break pauses if any).
   - Clear all 4-slot RTwP combat queues (`LBL_QUEUE0..3`) and hide RTwP-only HUD controls (restoring KJK's 10-slot action bar, crosshair/reticle, and `solo_beside_portrait`).
   - Re-enable `leaves_talent_to_chooser` and lock mouse for direct third-person/first-person aim (or restore JA/Advanced camera preset).
   - Preserve all HP, FP, active Force effects, energy shields, stims, inventory, positions, factions, and active scripts losslessly across the transition.
