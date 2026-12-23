# {{NAME}}

{{K1}}This mod changes two numbers in {{GAME_NAME}}. The player's character runs 20% faster, and Force points come back in 10 seconds instead of 15. kjk made the mod from the template `rules`.
{{TSL}}This mod changes two numbers in {{GAME_NAME}}. The player's character runs 20% faster, and Force points come back in 10 seconds instead of 15. kjk made the mod from the template `rules`.
{{JA}}This mod changes two numbers of the rules in {{GAME_NAME}}. Characters run 20% faster, and Force points come back in 10 seconds instead of 15. kjk made the mod from the template `rules`.

## The files

| File | What it does |
| --- | --- |
{{K1}}| `rules/balance.toml` | A number of kjk's rules, which is the time in which Force points come back. |
{{TSL}}| `rules/balance.toml` | A number of kjk's rules, which is the time in which Force points come back. |
{{K1}}| `records/speed.rec.toml` | The running speed of the player's character, in the game's own table `creaturespeed.2da`. |
{{TSL}}| `records/speed.rec.toml` | The running speed of the player's character, in the game's own table `creaturespeed.2da`. |
{{JA}}| `rules/balance.toml` | The numbers that the mod changes. |

## What to change first

Change the two numbers, or add others. `kjk mod guide rules` lists the parts of the rules, and `kjk mod guide rules "force points"` finds the numbers with these words. It prints the name of each number, its normal value and what it does. A number that the mod does not name keeps its normal value.
{{K1}}
{{TSL}}
{{K1}}The rule `movement.ground.base_speed` does not make the player's character faster, because that character has speeds of its own in `creaturespeed.2da`. `kjk mod guide records` explains how a record changes a table of the game.
{{TSL}}The rule `movement.ground.base_speed` does not make the player's character faster, because that character has speeds of its own in `creaturespeed.2da`. `kjk mod guide records` explains how a record changes a table of the game.

When two mods change the same number, the lower one in the mod list wins.

## See the result

`kjk mod check {{HERE}}` says when a name or a value is wrong.
{{K1}}`kjk mod try {{HERE}}` starts a test area with the changed rules. Its answer says how many metres per second the player's character runs, with the mod and without it.
{{TSL}}`kjk mod try {{HERE}}` starts a test area with the changed rules. Its answer says how many metres per second the player's character runs, with the mod and without it.
{{JA}}`kjk mod try` works only for KOTOR and KOTOR II. Turn the mod on and play Jedi Academy to feel the change.
