# {{NAME}}

This mod adds a robe to {{GAME_NAME}}. The robe has the shape of the game's own Jedi robe and pictures of its own. kjk made the mod from the template `armor`.

## The files

| File | What it does |
| --- | --- |
| `textures/pfbi{{NUMBER}}.png` | What the robe looks like on a woman. |
| `textures/pmbi{{NUMBER}}.png` | What the robe looks like on a man. |
| `textures/ia_jedirobe_{{NUMBER3}}.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the robe. |

The game finds the pictures by the number {{NUMBER}}, which is `TextureVar` in `records/item.rec.toml`. kjk chose a number that neither the game nor another mod uses. When you change it, rename the three pictures too. The number has at most two digits.

## What to change first

1. The two pictures in `textures`. They are plain cloth now. The game's own robe is a good start, because it shows where the sleeves, the belt and the folds are. `kjk mod preview {{HERE}} --stock pfbi01 --out <folder>` writes the picture of the game's brown robe for a woman, and `pmbi01` is the one for a man. Paint over them and save them under the names above.
2. The name, the description and the bonuses in `records/item.rec.toml`.
3. The places in `records/place.rec.toml`.

A picture that you paint over one of the game's pictures still has the game's art in it. Leave `redistributable = false` in `mod.toml` then.

## Other clothes

`BaseItem` chooses the kind of clothes. Row 85 is ordinary clothes, 38 is light armour, 39 is medium armour and 40 is heavy armour. Each kind has body models with another letter, and the pictures have the same letter in their names.

## See the result

`kjk mod preview {{HERE}}` draws a character who wears the robe. `kjk mod try {{HERE}} --give {{BASE}}` puts it on a character in a test area and takes pictures.
