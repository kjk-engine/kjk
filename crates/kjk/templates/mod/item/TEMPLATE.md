# The template `item`

The template `item` makes a mod with one weapon. `--kind sword` makes a sword, which is the usual kind. `--kind pistol` makes a blaster pistol. The mod has a model, an icon and an item with a bonus, and it puts the weapon where a player finds it.

## The files

| File | What it does |
| --- | --- |
| `models/w_lngswrd_101.kjkmdl.toml` | The model of a sword, described with shapes. The model of a blaster pistol is `w_blstrpstl_101.kjkmdl.toml`. |
| `textures/my_mod_metal.png`, `textures/my_mod_grip.png` | The pictures on the model. |
| `textures/iw_lngswrd_101.png` | The icon in the inventory. |
| `records/item.rec.toml` | The item: its name, its description, its price and its bonuses. |
| `records/place.rec.toml` | Where a player finds the weapon. |

The game finds the model and the icon by a number, which is `ModelVariation` in `records/item.rec.toml`. The number is 101 in these examples. kjk chose a number for your mod that neither the game nor another mod uses. When you change it, rename the model and the icon too. Use a number up to 255.

## What to change first

1. The name, the description and the bonuses in `records/item.rec.toml`.
2. The shapes in the model's file, or a `.glb` file of your own with the same name. A blaster keeps the table `[[points]]` of the first file in both cases.
3. The three pictures in `textures`.
4. The places in `records/place.rec.toml`.

`kjk mod guide models` describes models and pictures.

## How the hand holds a weapon

The hand holds a weapon at `[0.0, 0.0, 0.0]` of its model. All numbers are in metres, and they are the same in both games.

- **A sword** points up, along Z. The game's long sword reaches from 0.21 below the hand to 1.04 above it.
- **A blaster** points forward, along Y. Its grip is at the hand, and its barrel is above the hand. The point `bullethook` in the model's file is the end of the barrel, where the shots start.

| Blaster | `BaseItem` | Names of its models | From the back to the front (Y) | From the bottom to the top (Z) | `bullethook` |
| --- | --- | --- | --- | --- | --- |
| Blaster pistol | 12 | `w_blstrpstl_` | -0.07 to 0.30 | -0.07 to 0.15 | `[0.0, 0.32, 0.08]` |
| Heavy blaster | 13 | `w_hvyblstr_` | -0.11 to 0.37 | -0.07 to 0.12 | `[0.0, 0.36, 0.08]` |
| Blaster rifle | 77 | `w_blstrrfl_` | -0.12 to 0.58 | -0.10 to 0.16 | `[0.0, 0.56, 0.09]` |

## Other kinds of weapons

`kjk mod new my-blaster --template item --kind pistol --game k1` makes a mod for KOTOR with a blaster pistol. `--game tsl` makes one for KOTOR II. For another weapon, start with the nearer one of the two kinds:

1. Look for its row with `kjk mod find base-items --game k1`, and write the row into `BaseItem`.
2. Give the model and the icon the names of that row, such as `w_blstrrfl_101.kjkmdl.toml` and `iw_blstrrfl_101.png`.
3. Compare your model with one of the game. `kjk mod preview . --name w_blstrrfl_001 --json` draws the game's blaster rifle, and it answers with its ends in `from` and `to` and with the end of its barrel in `muzzle`.

## See the result

`kjk mod preview .` draws the weapon from several sides. `kjk mod try . --give my_mod` puts it into a character's hand in a test area, fights with it and takes pictures.
