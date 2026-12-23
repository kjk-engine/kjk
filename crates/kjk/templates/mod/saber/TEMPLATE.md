# The template `saber`

The template `saber` makes a mod with one lightsaber. `--kind single` makes a lightsaber with one long blade, which is the usual kind. `--kind double` makes a double-bladed one, and `--kind short` makes a short one. The mod has a hilt, blades, an icon and an item with bonuses, and it puts the lightsaber where a player finds it.

## The files

| File | What it does |
| --- | --- |
| `models/w_lghtsbr_101.kjkmdl.toml` | The hilt, described with shapes, and the blades. The name starts with `w_dblsbr_` for a double-bladed lightsaber and with `w_shortsbr_` for a short one. |
| `textures/my_mod_metal.png`, `textures/my_mod_grip.png` | The pictures on the hilt. |
| `textures/iw_lghtsbr_101.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the lightsaber. |

The game finds the model and the icon by a number, which is `ModelVariation` in `records/item.rec.toml`. The number is 101 in these examples. kjk chose a number for your mod that neither the game nor another mod uses. When you change it, rename the model and the icon too. Use a number up to 255.

## What to change first

1. The name and the description in `records/item.rec.toml`.
2. The colour. Change the `texture` of every `[[blades]]` table in the model's file.
3. The shape of the hilt. Change the `[[shapes]]` tables, or use a `.glb` file of your own.
4. The places in `records/place.rec.toml`.

## The sizes of the game's hilts

All numbers are in metres, and they are the same in both games. The hand holds the hilt at `[0.0, 0.0, 0.0]`.

| Kind | Length of the hilt | Ends of the hilt | Where a blade starts | Length of a blade |
| --- | --- | --- | --- | --- |
| Single | 0.33 | 0.20 below the hand and 0.13 above it | 0.12 to 0.14 above the hand | 1.02 |
| Short | 0.33 | 0.10 to 0.16 below the hand and 0.18 to 0.23 above it | 0.10 to 0.16 above the hand | 0.85 |
| Double-bladed | 0.59 | 0.30 below the hand and 0.30 above it | 0.22 below the hand and 0.22 above it | 0.88 each |

Every hilt is 0.05 thick. The game decides how long a blade is. The hand closes around the part from -0.05 to 0.05 of a single and a short lightsaber. It closes around the part from 0.0 to 0.09 of a double-bladed one, because the game holds that lightsaber in the middle between the starts of its two blades.

The blades of a double-bladed lightsaber end 1.1 from the middle, however long the hilt is. A longer hilt therefore shows shorter blades.

## Other kinds of lightsabers

- **Single, double-bladed or short.** Make a new mod with the kind that you want, for example with `kjk mod new my-saber --template saber --kind double --game k1`. `--game tsl` makes a mod for KOTOR II. That is better than a change of the kind in a finished mod, because each kind has models, icons and an item of its own.
- **Crossguard.** Start with a single or a short lightsaber. Remove the `#` signs in front of the two side blades and the shape `crossguard` in the model's file.

`kjk mod guide models` describes blades, models and pictures.

## See the result

`kjk mod preview .` draws the hilt from several sides with its blades lit. `kjk mod try . --give my_mod` puts the lightsaber into a character's hand in a test area, swings it and takes pictures.
