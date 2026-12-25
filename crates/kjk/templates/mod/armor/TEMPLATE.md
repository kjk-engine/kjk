# The template `armor`

The template `armor` makes a mod with one robe. The robe has the shape of the game's own Jedi robe and pictures of its own. The mod puts it where a player finds it.

## The files

| File | What it does |
| --- | --- |
| `textures/pfbi51.png` | What the robe looks like on a woman. |
| `textures/pmbi51.png` | What the robe looks like on a man. |
| `textures/ia_jedirobe_051.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the robe. |

The game finds the pictures by a number, which is `TextureVar` in `records/item.rec.toml`. The number is 51 in these examples. kjk chose a number for your mod that neither the game nor another mod uses. When you change it, rename the three pictures too. The number has at most two digits.

## What to change first

1. The two pictures of the robe in `textures`. They are plain cloth at first. The game's own robe is a good start, because it shows where the sleeves, the belt and the folds are. `kjk mod preview . --stock pfbi01 --out <folder>` writes the picture of the game's brown robe for a woman, and `pmbi01` is the one for a man. Paint over them and save them under the names of the files in your mod.
2. The name, the description and the bonuses in `records/item.rec.toml`.
3. The places in `records/place.rec.toml`.

A picture that you paint over one of the game's pictures still has the game's art in it. Leave `redistributable = false` in `mod.toml` then.

## Other clothes

`BaseItem` chooses the kind of clothes. Row 85 is ordinary clothes, 38 is light armour, 39 is medium armour and 40 is heavy armour. Each kind has body models with another letter, and the pictures have the same letter in their names.

## See the result

`kjk mod preview .` draws a character who wears the robe. `kjk mod try . --give my_mod` puts it on a character in a test area and takes pictures.
