# {{NAME}}

This mod adds a lightsaber to {{GAME_NAME}}. kjk made the mod from the template `saber`.

## The files

| File | What it does |
| --- | --- |
| `models/w_lghtsbr_{{NUMBER3}}.kjkmdl.toml` | The hilt, described with shapes, and the blades. |
| `textures/{{BASE}}_metal.png`, `textures/{{BASE}}_grip.png` | The pictures on the hilt. |
| `textures/iw_lghtsbr_{{NUMBER3}}.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the lightsaber. |

The game finds the model and the icon by the number {{NUMBER}}, which is `ModelVariation` in `records/item.rec.toml`. kjk chose a number that neither the game nor another mod uses. When you change it, rename the model and the icon too. Use a number up to 255.

## What to change first

1. The name and the description in `records/item.rec.toml`.
2. The colour. Change the `texture` of every `[[blades]]` table in the model's file.
3. The shape of the hilt. Change the `[[shapes]]` tables, or use a `.glb` file of your own.
4. The places in `records/place.rec.toml`.

## Other kinds of lightsabers

- **Crossguard.** Remove the `#` signs in front of the two side blades and the shape `crossguard` in the model's file.
- **Double-bladed.** Set `BaseItem = 9` in `records/item.rec.toml`. Rename the model to `w_dblsbr_{{NUMBER3}}.kjkmdl.toml` and the icon to `iw_dblsbr_{{NUMBER3}}.png`. Add a second blade with `start = [0.0, 0.0, -0.145]` and `direction = [0.0, 0.0, -1.0]`.
- **Short.** Set `BaseItem = 10`. Rename the model to `w_shortsbr_{{NUMBER3}}.kjkmdl.toml` and the icon to `iw_shortsbr_{{NUMBER3}}.png`. Set the length of the main blade to 0.85.

The main blade of a normal lightsaber is 1 metre long. The guide `docs/modding-sdk/models-and-pictures.md` describes blades, models and pictures.

## See the result

`kjk mod preview {{HERE}}` draws the hilt from several sides with its blades lit. `kjk mod try {{HERE}} --give {{BASE}}` puts the lightsaber into a character's hand in a test area, swings it and takes pictures.
