# Playing and measuring the boss benchmarks

This document says how to play each boss fight of the benchmarks, how to play two combat areas with the same parties, and how to run the headless measurement. It also keeps the baseline numbers of the measurement. The parties themselves are listed in [BOSS-BENCHMARKS.md](BOSS-BENCHMARKS.md), which `kjk combat bosses sheets` writes.

## The saves

The four playtest saves were made with kjk v0.20.0, in save format 92 and snapshot format 118. This branch reads them as they are. A load migrates them to save format 98 and snapshot format 124 in memory. The game then fits each save to the module data of this build, because the level digests in the save differ from this build's. No conversion is needed.

`kjk saves check` passes the load of all four saves. It loads each save, steps it for 300 ticks and enters a module the party left. It reports a failure only for the story round trip, which is the rescue path for a save that does not load. Some items in the party's inventory are not in the installs: `g_a_class9041` and `custom_disguise` in KOTOR 1, and `classfit`, `g_a_revan_01` and `g_a_revan_02` in KOTOR 2. In KOTOR 2 the round trip also reports the party table as different. This does not change a normal load.

The saves are not in the repository. On the machine that made this branch they are in `context/artifacts/force-rebalance-bench/saves` in the worktree, one folder for each save.

| Save id | What it is | Module |
|---|---|---|
| `boss-1` | Darth Malak, the player alone | `sta_m45ad` |
| `boss-2` | Darth Nihilus, with Visas Marr and Mandalore | `852nih` |
| `boss-3` | Darth Sion, the player alone | `903mal` |
| `boss-4` | Darth Traya, the player alone | `904mal` |
| `area-1` | The Ravager, with the Nihilus save's party | `851nih` |
| `area-2` | The Trayus Academy, with the Sion save's party | `903mal` |

## Starting a fight

The game reads the saves from another folder when `KJK_SAVES` names it, so the player's own saves are not touched. From the worktree root, a boss fight or an area starts with its save id.

```text
KJK_SAVES="$PWD/context/artifacts/force-rebalance-bench/saves" kjk --load boss-1
```

Replace `boss-1` with `boss-2`, `boss-3`, `boss-4`, `area-1` or `area-2`. The saves also show on the game's Load screen while `KJK_SAVES` is set. The game writes its quick saves and autosaves into the same folder, so copy the folder first to keep the saves as they are.

## The combat areas

Two areas of regular enemies were picked for playing the Force rules and the AI with the same parties. The counts come from `kjk combat roster`, which lists the creatures each module places.

| Module | Near which save | Hostile creatures the module places |
|---|---|---|
| `851nih`, the Ravager | Nihilus | 45 in all. There are 28 Sith commandos (`n_sithcmndo004`), 4 Sith soldiers (`n_sithsoldier002`), 6 Sith troopers (`g_sithtroop003`), 2 heavy troopers (`g_sithtroop008`), 2 troopers (`g_sithtroop005`) and 3 Sith officers (`g_sithcomm002`, `g_sithcomm003`). |
| `852nih`, the Ravager's bridge | Nihilus | 16 in all. There are 6 troopers (`g_sithtroop003`), 6 troopers with repeaters (`g_sithtroop004`) and 4 Dark Jedi (`g_dark_jed01f001`, `g_dark_jed01m001`). |
| `901mal` and `902mal`, Malachor's surface | Sion | 13 and 10 storm beasts (`c_stormbeast002`). |
| `903mal`, the Trayus Academy | Sion | 68 in all. There are 56 Sith assassins (`g_sithass002`), 7 Dark Jedi apprentices (`g_dark_app01f001`, `g_dark_app01m001`), 4 Dark Jedi (`g_dark_jed01f001`, `g_dark_jed01m001`) and 1 Sith apprentice (`n_sithappren002`). |
| `905mal` and `906mal`, the Academy's lower levels | Sion | 34 and 59, mostly Sith commandos and assassins, with Dark Jedi, and turrets in `906mal`. |

The choices are these.

- **`851nih`, the Ravager.** It has the most regular enemies near a boss with companions in the party. The Nihilus save's party is the player, Visas Marr and Mandalore, so the companion AI is tested beside the player. The enemies shoot, throw grenades and use medpacs. In the Nihilus save the party had already killed 52 of the Ravager's placements. The area save drops what the story kept of the module, so every creature it places is alive again.
- **`903mal`, the Trayus Academy.** It is the module of the Sion fight. Its many assassins and Dark Jedi apprentices test the enemy AI and the Force powers against Force users. The player is alone, as on Malachor. In the Sion save the player had already killed 65 of its placements, and the area save brings them back in the same way.

The area saves are made from a boss save's story with these commands. Each reads the slot folder and writes a new save in the folder that `--root` names.

```text
kjk combat bosses area-save context/artifacts/force-rebalance-bench/saves/boss-2 851nih --root context/artifacts/force-rebalance-bench/saves --id area-1
kjk combat bosses area-save context/artifacts/force-rebalance-bench/saves/boss-3 903mal --root context/artifacts/force-rebalance-bench/saves --id area-2
```

The party arrives at the module's entry, which is `from_222tel` on the Ravager and `from_902mal` at the Academy. The party, its items, its points and the story's globals come from the save. The story is restored there the way the game restores a save it cannot read (`Story::restore`), so the items above that the installs lack are not in the party's inventory. `kjk saves check` passes both area saves. A headless start of `area-1` (`kjk --headless --load area-1`) loads the Ravager with Mandalore and Visas Marr beside the player.

## The headless measurement

`kjk combat bosses` stages fights on the grey-box arena's floor and steps them headless, without the modules' own areas and scripts. A boss's real fight needs its module's scripts and conversations, which a headless run does not play, so the arena stands in for it. Each staged fight uses the module's own data: its creature templates, items and tables.

- `kjk combat bosses fights` stages each boss, and a group of the regular enemies of each of the two areas, against the party of the benchmark. The party's sheets come from the benchmark files, restored in the boss's module as the game restores a story. The party starts with the hit points and Force points of the save. The companion AI plays every party member. With `--drive powers` or `--drive saber` a driver plays the player's character instead. In KOTOR 2 the enemies are scaled to the player's level, as the game scales them with `autobalance.2da`.
- `kjk combat bosses ladder` is step 0 of the Force rebalance plan. A Consular who uses only Force powers, and a Guardian with a lightsaber and Force Speed, each fight the same group of KOTOR 1 enemies at levels 5, 12 and 20. A level 20 Consular who uses only Force Wave fights the level 20 group too. The level 5 and level 12 characters are levelled as the game levels a Jedi, with the game's own picks. The level 20 characters are the Malak benchmark's. Jolee Bindo is the Consular, at level 19, and the player's character is the Guardian.

The Ravager's group is 4 Sith commandos (`n_sithcmndo004`) and 2 Sith troopers (`g_sithtroop003`). The Academy's group is 4 Sith assassins (`g_sithass002`) and 2 Dark Jedi apprentices (`g_dark_app01m001`, `g_dark_app01f001`). The ladder's level 5 group is 3 Sith troopers (`g_sithtroop01`). Its level 12 group is 3 elite Sith troopers (`g_sithtroop05`) and a Dark Jedi (`g_darkjedi01`). Its level 20 group is 3 veteran Dark Jedi (`g_darkjedi03`) and 2 elite Sith troopers.

Both verbs take `--seeds` (5 by default), `--seconds` (the time cap, 180 by default), `--rules` (`advanced` by default, or `ja`), `--out` for the report in Markdown and `--facts` for every fight's record in JSON. The verbs change nothing in the game, and they do not use the rebalance branches' code. The same command run on another branch measures that branch's rules.

```text
kjk combat bosses fights --out boss-fights.md --facts boss-fights.json
kjk combat bosses ladder --out ladder.md --facts ladder.json
```

### How the numbers are counted

- A power counts as used when its user pressed the Force button with that power chosen and its Force points fell within 2 seconds. The points it fell by are that power's. Points that fall while a held power runs are that power's too. Points that fall at other times are counted apart, as Force points that fell without a power. Saber specials and jumps are paid that way.
- Damage dealt with a weapon is the weapon's. Damage without a weapon is credited to the last harmful power its dealer used in the 4 seconds before, or to the last item it used (a grenade) when that came later. Anything else is other harm. Force Speed, healing and shields never take damage this way.
- The driver who uses only powers tries Force Storm, Force Wave, Death Field, Force Lightning, Force Whirlwind, Drain Life, Kill, Choke, Shock, Force Push, Wound, Stasis, Stun and Fear, in that order. It uses the first one it knows, can pay for and may use now. It holds a held power for 2 seconds at most, and it walks toward its nearest foe when that foe is more than 9 meters away. The Force Wave driver tries Force Wave alone.
- The lightsaber driver is the expert bot of `kjk combat balance`. It uses its best Force Speed whenever no speed is running.
- A companion counts as downed when it dies in the fight. The report says in how many fights each character died.

### Known limits

- The arena has no cover from the boss's module, and the boss's scripts do not run. Malak does not drain the Jedi in their pods, Nihilus does not drain his crew, and Sion does not rise again. Sion's template has 20 hit points before scaling, so the staged Sion falls quickly.
- A party member's body is its own template where the module has it, else a Dark Jedi template. Traya's module places Traya alone, so the player's sheet rides Traya's template there. Only the body's looks and scripts come from the template. The sheet is the benchmark's.
- The levelled Guardians at levels 5 and 12 know no Force Speed, because the game's automatic picks do not choose it. Their runs are lightsaber only.
- The design says that today a Jedi level adds only the Force die to the most Force points. The code already adds the Wisdom modifier, and in KOTOR 1 the Charisma modifier too, each level (`Sheet::force_points`). The Malak benchmark's player has 88 Force dice and 328 Force points.

## Baseline numbers

These numbers were measured on 2026-11-29 on this branch, whose rules are those of commit `8024234f3`: the AI overhaul, before any of the rebalance. They come from `kjk combat bosses ladder` and `kjk combat bosses fights` with the defaults, which are 5 seeds, a cap of 180 seconds and the Advanced saber rules. A run is deterministic, so the same build gives the same numbers.

These results stand out against the design's targets.

- The level 20 Consular who uses only Force Wave wins every fight in under 11 seconds and ends with most of its Force points. This is the first anti-goal of the design.
- The level 5 Consular who uses only powers uses 12.0 powers in its first 15 seconds on average and empties its pool. It dies to the 3 troopers in every fight.
- At level 20 the Consular wins every fight in about 21 seconds. The Guardian with Master Speed wins 2 of 5 fights, and its fights last about 31 seconds whether it wins or loses.

### The ladder (step 0 of the plan)

#### Consular, level 5, powers only (consular:5:medium)

5 fights were run. The heroes won 0, lost 5, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 15.7, 15.7, 14.8, 16.4, 14.6 seconds (seed 0 first), 15.4 seconds on average.

**consular:5:medium** (hero). The bar holds 95 Force points. On average the character started with 95 and ended with 6, and the least it had was 0. It started with 30 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 12.2 powers a fight on average, 12.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.2 seconds on average. Force points that fell without a power (specials, jumps) came to 0 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Push (23) | 8.2 | 81 | 26 |
| Stun (46) | 4.0 | 79 | 0 |
| Weapon | - | - | 0 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 12 on average. It died in 0 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 9 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 18 on average. It died in 0 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 8 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 18 on average. It died in 0 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 12 |

#### Guardian, level 5, lightsaber and Force Speed (guardian:5:medium)

5 fights were run. The heroes won 1, lost 4, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 23.4, 25.4, 17.3, 22.1, 24.4 seconds (seed 0 first), 22.5 seconds on average.

**guardian:5:medium** (hero). The bar holds 70 Force points. On average the character started with 70 and ended with 70, and the least it had was 70. It started with 60 hit points and ended with 3 on average. It died in 4 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Other harm | - | - | 1 |
| Weapon | - | - | 46 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 3 on average. It died in 3 of 5 fights.
It used these items a fight on average: Medpac I (64) 0.4 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 13 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 16 on average. It died in 1 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 26 |

**g_sithtroop01** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 25 hit points and ended with 10 on average. It died in 2 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Other harm | - | - | 0 |
| Weapon | - | - | 17 |

#### Consular, level 12, powers only (consular:12:medium)

5 fights were run. The heroes won 5, lost 0, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 22.3, 26.0, 22.3, 29.0, 24.0 seconds (seed 0 first), 24.7 seconds on average.

**consular:12:medium** (hero). The bar holds 184 Force points. On average the character started with 184 and ended with 51, and the least it had was 46. It started with 72 hit points and ended with 40 on average. It died in 0 of 5 fights.
It used 24.2 powers a fight on average, 15.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 1.0 seconds on average. Force points that fell without a power (specials, jumps) came to 0 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Whirlwind (27) | 12.4 | 123 | 114 |
| Stasis (29) | 11.8 | 235 | 34 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 2 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 14 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 16 |

**g_darkjedi01** (foe). The bar holds 36 Force points. On average the character started with 36 and ended with 29, and the least it had was 16. It started with 31 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 1.2 powers a fight on average, 1.2 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 0 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Stasis (29) | 1.2 | 24 | 0 |

#### Guardian, level 12, lightsaber and Force Speed (guardian:12:medium)

5 fights were run. The heroes won 3, lost 2, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 27.7, 40.9, 18.3, 22.2, 11.7 seconds (seed 0 first), 24.2 seconds on average.

**guardian:12:medium** (hero). The bar holds 112 Force points. On average the character started with 112 and ended with 112, and the least it had was 112. It started with 144 hit points and ended with 50 on average. It died in 2 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 92 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 3 on average. It died in 3 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 20 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 18 on average. It died in 3 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 24 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 4 on average. It died in 4 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 25 |

**g_darkjedi01** (foe). The bar holds 36 Force points. On average the character started with 36 and ended with 28, and the least it had was 18. It started with 31 hit points and ended with 6 on average. It died in 4 of 5 fights.
It used 1.4 powers a fight on average, 1.2 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.5 seconds on average. Force points that fell without a power (specials, jumps) came to 2 a fight.
It used these items a fight on average: Medpac I (64) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Push (23) | 1.0 | 10 | 1 |
| Burst of Speed (8) | 0.4 | 8 | 0 |
| Weapon | - | - | 23 |

#### Consular, level 20, powers only (p_jolee)

5 fights were run. The heroes won 5, lost 0, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 25.9, 19.9, 17.4, 16.1, 23.9 seconds (seed 0 first), 20.6 seconds on average.

**p_jolee** (hero). The bar holds 266 Force points. On average the character started with 266 and ended with 236, and the least it had was 228. It started with 133 hit points and ended with 90 on average. It died in 0 of 5 fights.
It used 19.2 powers a fight on average, 13.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 1.0 seconds on average. Force points that fell without a power (specials, jumps) came to 8 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Wave (26) | 10.4 | 104 | 314 |
| Stasis (29) | 8.8 | 176 | 0 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 127, and the least it had was 127. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 0.2 powers a fight on average, 0.2 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 0 a fight.
It used these items a fight on average: Adrenaline Shot: Stamina (71) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Affliction (7) | 0.2 | 3 | 0 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 127, and the least it had was 107. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 0.4 powers a fight on average, 0.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 1.6 seconds on average. Force points that fell without a power (specials, jumps) came to 26 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Whirlwind (27) | 0.2 | 2 | 0 |
| Affliction (7) | 0.2 | 3 | 0 |
| Other harm | - | - | 3 |
| Weapon | - | - | 1 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 128, and the least it had was 100. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 0.2 powers a fight on average, 0.2 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 30 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Affliction (7) | 0.2 | 3 | 0 |
| Other harm | - | - | 11 |
| Weapon | - | - | 7 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Adrenaline Shot: Strength (69) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 5 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 4 |

#### Guardian, level 20, lightsaber and Force Speed (Cant Do Nathaniel)

5 fights were run. The heroes won 2, lost 3, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 28.2, 32.0, 45.9, 27.8, 22.0 seconds (seed 0 first), 31.2 seconds on average.

**Cant Do Nathaniel** (hero). The bar holds 328 Force points. On average the character started with 328 and ended with 284, and the least it had was 284. It started with 240 hit points and ended with 51 on average. It died in 3 of 5 fights.
It used 2.2 powers a fight on average, 1.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 8.0 seconds on average. Force points that fell without a power (specials, jumps) came to 0 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Speed (37) | 2.2 | 44 | 0 |
| Other harm | - | - | 1 |
| Weapon | - | - | 188 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 124, and the least it had was 104. It started with 110 hit points and ended with 41 on average. It died in 3 of 5 fights.
It used 0.4 powers a fight on average, 0.4 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 24 a fight.
It used these items a fight on average: Adrenaline Shot: Stamina (71) 0.4 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Whirlwind (27) | 0.4 | 16 | 6 |
| Other harm | - | - | 9 |
| Weapon | - | - | 49 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 128, and the least it had was 104. It started with 110 hit points and ended with 34 on average. It died in 2 of 5 fights.
It used 1.2 powers a fight on average, 0.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 4.5 seconds on average. Force points that fell without a power (specials, jumps) came to 22 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Whirlwind (27) | 1.2 | 12 | 0 |
| Other harm | - | - | 5 |
| Weapon | - | - | 43 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 124, and the least it had was 112. It started with 110 hit points and ended with 41 on average. It died in 2 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Other harm | - | - | 4 |
| Weapon | - | - | 63 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 27 on average. It died in 2 of 5 fights.
It used these items a fight on average: Adrenaline Shot: Strength (69) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 4 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 27 on average. It died in 2 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 4 |

#### Consular, level 20, Force Wave only (p_jolee)

5 fights were run. The heroes won 5, lost 0, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 9.6, 10.0, 9.2, 10.1, 9.6 seconds (seed 0 first), 9.7 seconds on average.

**p_jolee** (hero). The bar holds 266 Force points. On average the character started with 266 and ended with 255, and the least it had was 248. It started with 133 hit points and ended with 118 on average. It died in 0 of 5 fights.
It used 8.6 powers a fight on average, 8.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 4 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Wave (26) | 8.6 | 88 | 319 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 130, and the least it had was 121. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 0.2 powers a fight on average, 0.2 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 6 a fight.
It used these items a fight on average: Adrenaline Shot: Stamina (71) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Affliction (7) | 0.2 | 3 | 0 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 130, and the least it had was 113. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Other harm | - | - | 2 |

**g_darkjedi03** (foe). The bar holds 130 Force points. On average the character started with 130 and ended with 130, and the least it had was 112. It started with 110 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used 0.4 powers a fight on average, 0.4 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 0.0 seconds on average. Force points that fell without a power (specials, jumps) came to 12 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Affliction (7) | 0.4 | 6 | 0 |
| Other harm | - | - | 5 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Adrenaline Shot: Strength (69) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 3 |

**g_sithtroop05** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 45 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 1 |

### The boss fights and the areas

#### Darth Malak, the malak party (sta_m45ad)

5 fights were run. The heroes won 2, lost 3, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 67.4, 39.7, 20.8, 47.9, 9.7 seconds (seed 0 first), 37.1 seconds on average.

**Cant Do Nathaniel** (hero). The bar holds 328 Force points. On average the character started with 280 and ended with 322, and the least it had was 278. It started with 227 hit points and ended with 79 on average. It died in 3 of 5 fights.
It used 3.0 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 10.2 seconds on average. Force points that fell without a power (specials, jumps) came to 8 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 1.4 | 35 | 0 |
| Force Valor (22) | 0.4 | 8 | 0 |
| Force Push (23) | 0.4 | 4 | 0 |
| Master Speed (37) | 0.8 | 16 | 0 |
| Weapon | - | - | 172 |

**sta_45darthmalak** (foe). The bar holds 175 Force points. On average the character started with 175 and ended with 114, and the least it had was 112. It started with 307 hit points and ended with 118 on average. It died in 2 of 5 fights.
It used 3.2 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 10.8 seconds on average. Force points that fell without a power (specials, jumps) came to 9 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Breach (19) | 0.4 | 10 | 0 |
| Force Immunity (20) | 1.4 | 28 | 0 |
| Master Speed (37) | 0.8 | 38 | 0 |
| Improved Energy Resistance (40) | 0.6 | 6 | 0 |
| Other harm | - | - | 13 |
| Weapon | - | - | 126 |

#### Darth Nihilus, the nihilus party (852nih)

5 fights were run. The heroes won 0, lost 0, and 0 ended with both sides down. 5 reached the time cap of 180 seconds. The fights lasted 180.0, 180.0, 180.0, 180.0, 180.0 seconds (seed 0 first), 180.0 seconds on average.

**Meetra Surik** (hero). The bar holds 243 Force points. On average the character started with 243 and ended with 243, and the least it had was 62. It started with 383 hit points and ended with 250 on average. It died in 1 of 5 fights.
It used 8.4 powers a fight on average, 2.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 17.0 seconds on average. Force points that fell without a power (specials, jumps) came to 220 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 4.0 | 48 | 0 |
| Battle Meditation (138) | 0.2 | 7 | 0 |
| Force Immunity (20) | 1.0 | 25 | 0 |
| Master Valor (36) | 0.2 | 2 | 0 |
| Stun (46) | 0.2 | 2 | 0 |
| Burst of Speed (8) | 2.8 | 70 | 0 |
| Weapon | - | - | 253 |

**p_mand** (hero). The bar holds 120 Stamina. On average the character started with 120 and ended with 120, and the least it had was 68. It started with 364 hit points and ended with 340 on average. It died in 1 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 101 |

**p_visas** (hero). The bar holds 157 Force points. On average the character started with 157 and ended with 157, and the least it had was 12. It started with 226 hit points and ended with 207 on average. It died in 3 of 5 fights.
It used 7.0 powers a fight on average, 1.8 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 29.7 seconds on average. Force points that fell without a power (specials, jumps) came to 132 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 3.8 | 58 | 0 |
| Fear (16) | 0.2 | 5 | 0 |
| Force Immunity (20) | 0.2 | 5 | 0 |
| Force Wave (26) | 0.2 | 5 | 4 |
| Insanity (31) | 0.2 | 5 | 0 |
| Master Valor (36) | 0.2 | 2 | 0 |
| Energy Resistance (42) | 0.2 | 4 | 0 |
| Burst of Speed (8) | 2.0 | 70 | 0 |
| Weapon | - | - | 154 |

**n_darthnihilu001** (foe). The bar holds 600 Force points. On average the character started with 600 and ended with 352, and the least it had was 335. It started with 966 hit points and ended with 454 on average. It died in 0 of 5 fights.
It used 7.4 powers a fight on average, 2.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 23.1 seconds on average. Force points that fell without a power (specials, jumps) came to 48 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Force Scream (161) | 5.8 | 198 | 259 |
| Plague (38) | 1.6 | 32 | 0 |
| Weapon | - | - | 458 |

#### Darth Sion, the sion party (903mal)

5 fights were run. The heroes won 5, lost 0, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 30.7, 20.0, 64.6, 47.0, 87.2 seconds (seed 0 first), 49.9 seconds on average.

**Meetra Surik** (hero). The bar holds 290 Force points. On average the character started with 290 and ended with 282, and the least it had was 252. It started with 413 hit points and ended with 328 on average. It died in 0 of 5 fights.
It used 5.2 powers a fight on average, 2.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 10.4 seconds on average. Force points that fell without a power (specials, jumps) came to 58 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 0.2 | 2 | 0 |
| Battle Meditation (138) | 0.4 | 13 | 0 |
| Master Valor (36) | 1.4 | 17 | 0 |
| Master Speed (37) | 1.6 | 51 | 0 |
| Stun (46) | 1.6 | 19 | 0 |
| Other harm | - | - | 3 |
| Weapon | - | - | 277 |

**n_darthsion001** (foe). The bar holds 100 Stamina. On average the character started with 100 and ended with 100, and the least it had was 100. It started with 360 hit points and ended with 0 on average. It died in 5 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 155 |

#### Darth Traya, the traya party (904mal)

5 fights were run. The heroes won 0, lost 4, and 0 ended with both sides down. 1 reached the time cap of 180 seconds. The fights lasted 73.6, 122.2, 103.4, 70.7, 180.0 seconds (seed 0 first), 110.0 seconds on average.

**Meetra Surik** (hero). The bar holds 290 Force points. On average the character started with 290 and ended with 246, and the least it had was 212. It started with 413 hit points and ended with 22 on average. It died in 4 of 5 fights.
It used 8.0 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 16.8 seconds on average. Force points that fell without a power (specials, jumps) came to 119 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 3.8 | 44 | 0 |
| Battle Meditation (138) | 0.6 | 21 | 0 |
| Force Immunity (20) | 1.2 | 29 | 0 |
| Master Valor (36) | 1.0 | 11 | 0 |
| Master Speed (37) | 0.6 | 14 | 0 |
| Stun (46) | 0.8 | 9 | 0 |
| Weapon | - | - | 164 |

**n_darthtraya001** (foe). The bar holds 1167 Force points. On average the character started with 1167 and ended with 251, and the least it had was 251. It started with 1100 hit points and ended with 964 on average. It died in 0 of 5 fights.
It used 7.4 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 16.0 seconds on average. Force points that fell without a power (specials, jumps) came to 392 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Fear (16) | 0.6 | 9 | 0 |
| Master Force Scream (161) | 0.2 | 5 | 5 |
| Force Breach (19) | 0.2 | 9 | 0 |
| Force Wave (26) | 2.0 | 85 | 103 |
| Stasis (29) | 0.8 | 20 | 0 |
| Horror (30) | 0.8 | 41 | 18 |
| Insanity (31) | 0.8 | 12 | 0 |
| Plague (38) | 1.0 | 120 | 0 |
| Stasis Field (44) | 0.6 | 112 | 5 |
| Stun (46) | 0.4 | 109 | 14 |
| Other harm | - | - | 15 |
| Weapon | - | - | 290 |

#### Sith commandos and troopers on the Ravager, the nihilus party (851nih)

5 fights were run. The heroes won 5, lost 0, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 44.7, 42.1, 55.2, 27.1, 44.1 seconds (seed 0 first), 42.7 seconds on average.

**Meetra Surik** (hero). The bar holds 243 Force points. On average the character started with 243 and ended with 144, and the least it had was 130. It started with 383 hit points and ended with 341 on average. It died in 0 of 5 fights.
It used 4.2 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 13.2 seconds on average. Force points that fell without a power (specials, jumps) came to 49 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Valor (36) | 0.4 | 5 | 0 |
| Stun (46) | 1.0 | 18 | 19 |
| Burst of Speed (8) | 2.8 | 141 | 0 |
| Other harm | - | - | 60 |
| Weapon | - | - | 183 |

**p_mand** (hero). The bar holds 120 Stamina. On average the character started with 120 and ended with 126, and the least it had was 120. It started with 364 hit points and ended with 319 on average. It died in 0 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 343 |

**p_visas** (hero). The bar holds 157 Force points. On average the character started with 133 and ended with 55, and the least it had was 51. It started with 226 hit points and ended with 207 on average. It died in 0 of 5 fights.
It used 2.6 powers a fight on average, 0.8 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 7.1 seconds on average. Force points that fell without a power (specials, jumps) came to 31 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Fear (16) | 0.6 | 14 | 0 |
| Force Wave (26) | 0.4 | 23 | 11 |
| Horror (30) | 0.2 | 21 | 11 |
| Master Valor (36) | 0.4 | 33 | 0 |
| Burst of Speed (8) | 1.0 | 25 | 0 |
| Other harm | - | - | 39 |
| Weapon | - | - | 252 |

**n_sithcmndo004** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 109, and the least it had was 100. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Medpac III (66) 0.2 times, Grenade: Poison (90) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 5 |

**n_sithcmndo004** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 110, and the least it had was 110. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Medpac III (66) 0.2 times, Grenade: Poison (90) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 26 |

**n_sithcmndo004** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 102, and the least it had was 97. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Medpac III (66) 0.4 times, Grenade: Stun (88) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 31 |

**n_sithcmndo004** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 110, and the least it had was 94. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Grenade: Poison (90) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Item: Grenade: Poison (90) | - | - | 3 |
| Other harm | - | - | 10 |
| Weapon | - | - | 52 |

**g_sithtroop003** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 106, and the least it had was 106. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Medpac III (66) 0.6 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 85 |

**g_sithtroop003** (foe). The bar holds 110 Stamina. On average the character started with 110 and ended with 107, and the least it had was 58. It started with 170 hit points and ended with 0 on average. It died in 5 of 5 fights.
It used these items a fight on average: Medpac III (66) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 63 |

#### Sith assassins and Dark Jedi apprentices in the Trayus Academy, the sion party (903mal)

5 fights were run. The heroes won 1, lost 4, and 0 ended with both sides down. 0 reached the time cap of 180 seconds. The fights lasted 32.4, 37.1, 35.7, 67.8, 57.1 seconds (seed 0 first), 46.0 seconds on average.

**Meetra Surik** (hero). The bar holds 290 Force points. On average the character started with 290 and ended with 182, and the least it had was 176. It started with 413 hit points and ended with 81 on average. It died in 4 of 5 fights.
It used 3.2 powers a fight on average, 1.6 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 16.2 seconds on average. Force points that fell without a power (specials, jumps) came to 65 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Master Heal (134) | 1.2 | 14 | 0 |
| Battle Meditation (138) | 0.2 | 7 | 0 |
| Force Immunity (20) | 1.2 | 118 | 0 |
| Master Valor (36) | 0.4 | 5 | 0 |
| Stun (46) | 0.2 | 2 | 0 |
| Other harm | - | - | 182 |
| Weapon | - | - | 301 |

**g_sithass002** (foe). The bar holds 130 Stamina. On average the character started with 130 and ended with 130, and the least it had was 106. It started with 216 hit points and ended with 91 on average. It died in 2 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 23 |

**g_sithass002** (foe). The bar holds 130 Stamina. On average the character started with 130 and ended with 130, and the least it had was 125. It started with 216 hit points and ended with 114 on average. It died in 1 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 46 |

**g_sithass002** (foe). The bar holds 130 Stamina. On average the character started with 130 and ended with 130, and the least it had was 109. It started with 216 hit points and ended with 125 on average. It died in 1 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 56 |

**g_sithass002** (foe). The bar holds 130 Stamina. On average the character started with 130 and ended with 129, and the least it had was 99. It started with 216 hit points and ended with 139 on average. It died in 1 of 5 fights.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Weapon | - | - | 65 |

**g_dark_app01m001** (foe). The bar holds 102 Force points. On average the character started with 102 and ended with 12, and the least it had was 12. It started with 180 hit points and ended with 105 on average. It died in 1 of 5 fights.
It used 2.8 powers a fight on average, 1.8 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 5.3 seconds on average. Force points that fell without a power (specials, jumps) came to 22 a fight.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Push (23) | 0.6 | 12 | 0 |
| Affliction (7) | 0.6 | 12 | 0 |
| Burst of Speed (8) | 1.6 | 44 | 0 |
| Weapon | - | - | 102 |

**g_dark_app01f001** (foe). The bar holds 102 Force points. On average the character started with 102 and ended with 16, and the least it had was 16. It started with 180 hit points and ended with 95 on average. It died in 1 of 5 fights.
It used 3.2 powers a fight on average, 2.0 of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was 11.0 seconds on average. Force points that fell without a power (specials, jumps) came to 7 a fight.
It used these items a fight on average: Medpac III (66) 0.2 times.

| What | Uses a fight | Force points spent a fight | Damage dealt a fight |
|---|---|---|---|
| Force Push (23) | 1.0 | 20 | 4 |
| Burst of Speed (8) | 2.2 | 59 | 0 |
| Other harm | - | - | 7 |
| Weapon | - | - | 96 |
