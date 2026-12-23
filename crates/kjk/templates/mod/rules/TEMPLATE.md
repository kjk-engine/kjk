# The template `rules`

The template `rules` makes a mod that changes the numbers of the game's rules. The player's character runs 20% faster, and Force points come back in 10 seconds instead of 15. In a mod for Jedi Academy, every character runs faster.

## The files

| File | What it does |
| --- | --- |
| `rules/balance.toml` | The numbers of kjk's rules that the mod changes. |
| `records/speed.rec.toml` | The running speed of the player's character, in the game's own table `creaturespeed.2da`. A mod for Jedi Academy does not have this file. |

## What to change first

Change the two numbers, or add others. `kjk mod guide rules` lists the parts of the rules, and `kjk mod guide rules "force points"` finds the numbers with these words. It prints the name of each number, its normal value and what it does. A number that the mod does not name keeps its normal value.

In KOTOR and KOTOR II, the rule `movement.ground.base_speed` does not make the player's character faster, because that character has speeds of its own in `creaturespeed.2da`. `kjk mod guide records` explains how a record changes a table of the game.

When two mods change the same number, the lower one in the mod list wins.

## See the result

`kjk mod check .` says when a name or a value is wrong. `kjk mod try .` starts a test area with the changed rules. Its answer says how many metres per second the player's character runs, with the mod and without it.

`kjk mod try` works only for KOTOR and KOTOR II. To feel the change in Jedi Academy, start the game with a profile that names the mod.
