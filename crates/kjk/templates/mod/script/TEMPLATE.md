# The template `script`

The template `script` makes a mod with a script in the language Rhai. Merchants give back 10 credits for each 100 credits that the player spends.

## The files

| File | What it does |
| --- | --- |
| `scripts/main.rhai` | The script. It is an ordinary text file, and nothing has to be built. |
| `mod.toml` | Which script the game runs (`[scripts]`), which events it hears (`[events.subscribe]`) and how much it may keep in the save (`[kv]`). |

## What to change first

1. The part of the price that the merchant gives back, in `scripts/main.rhai`.
2. The events. Add a name under `[events.subscribe]` in `mod.toml`, for example `character.died`, `quest.stage` or `trigger.entered`. The function `on_event` reads the name of the event in `ctx.topic`.
3. What the script does. It can bring creatures into an area with `spawn_encounter`, and it can keep a table in the save.

`docs/modding-sdk/tier2-spec.md` in kjk's source code lists all events and functions. `docs/modding-sdk/campaign.md` in kjk's source code describes tables, trades and creatures.

## See the result

`kjk mod check .` finds mistakes in the script and names the line. To see the script at work, start the game with a profile that has the mod and buy something. The console command `mods costs` shows whether the script ran, and what it cost.
