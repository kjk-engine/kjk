# The templates `tier1-rules`, `tier1-records` and `tier1-hybrid`

These three templates are older and shorter than `rules` and `records`. `kjk mod guide templates rules` and `kjk mod guide templates records` say more about the same files.

- `tier1-rules` makes a mod that changes two numbers of the game's rules.
- `tier1-records` makes a mod with a new Force power and a feat.
- `tier1-hybrid` makes a mod with a new Force power and a number of its own.

## The files

| File | Template | What it does |
| --- | --- | --- |
| `rules/balance.toml` | `tier1-rules` | Two numbers of kjk's rules. One is the time in which Force points come back, and one is the damage of a combat round. |
| `rules/balance.toml` | `tier1-hybrid` | A number of the mod's own, under the name `mods."my-mod".spark_damage`. |
| `records/spells.rec.toml` | `tier1-records`, `tier1-hybrid` | The row of the Force power in the game's table of powers. In `tier1-records`, it also has the row of the feat. |
| `text/strings.toml` | `tier1-records`, `tier1-hybrid` | The texts of the mod. A record names a text as `@my-mod.name`. |

## What to change first

1. The numbers in `rules/balance.toml`. `kjk mod guide rules` lists every number that a mod can change.
2. The names in `text/strings.toml`, and the number of Force points in `records/spells.rec.toml`.

The Force power has a name and a number of Force points, and it does nothing yet. The template `records` makes a power that works.

## See the result

`kjk mod check .` says when a name or a value is wrong. `kjk mod try .` starts a test area with the mod.
