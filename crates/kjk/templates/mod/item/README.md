# {{NAME}}

This mod adds a sword to {{GAME_NAME}}. kjk made the mod from the template `item`.

## The files

| File | What it does |
| --- | --- |
| `models/w_lngswrd_{{NUMBER3}}.kjkmdl.toml` | The sword's model, described with shapes. |
| `textures/{{BASE}}_metal.png`, `textures/{{BASE}}_grip.png` | The pictures on the model. |
| `textures/iw_lngswrd_{{NUMBER3}}.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the sword. |

The game finds the model and the icon by the number {{NUMBER}}, which is `ModelVariation` in `records/item.rec.toml`. kjk chose a number that neither the game nor another mod uses. When you change it, rename the model and the icon too. Use a number up to 255.

## What to change first

1. The name, the description and the bonuses in `records/item.rec.toml`.
2. The shapes in `models/w_lngswrd_{{NUMBER3}}.kjkmdl.toml`, or a `.glb` file of your own with the same name.
3. The three pictures in `textures`.
4. The places in `records/place.rec.toml`.

The guide `docs/modding-sdk/models-and-pictures.md` describes models and pictures.

## See the result

`kjk mod preview {{HERE}}` draws the sword from several sides. `kjk mod try {{HERE}} --give {{BASE}}` puts it into a character's hand in a test area, swings it and takes pictures.
