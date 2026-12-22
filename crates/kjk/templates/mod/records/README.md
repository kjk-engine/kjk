# {{NAME}}

This mod adds a dark side Force power to {{GAME_NAME}}. The power looks and works like Force Shock, and it uses 10 Force points where Force Shock uses 20. kjk made the mod from the template `records`.

## The files

| File | What it does |
| --- | --- |
| `records/power.rec.toml` | The power's row in the game's table of powers. |
| `powers/power.toml` | How kjk casts the power. |
| `text/strings.toml` | The power's name and description. |

A record changes one row of a table or one file of the game, and it names only the fields that change. Other mods can change other fields of the same row. `docs/modding-sdk/tier1-spec.md` describes records for tables, items, characters, conversations and areas.

## What to change first

1. The name and the description in `text/strings.toml`.
2. The `level` in `powers/power.toml`. Level 2 is Force Lightning, and level 3 is Force Storm.
3. The number of Force points (`forcepoints`) in `records/power.rec.toml`.

## See the result

A Jedi or a Sith can pick the power at level-up. This command starts a test area with a character who knows the power, and casts it at an enemy:

```sh
kjk mod try {{HERE}} --power {{LABEL}}
```
