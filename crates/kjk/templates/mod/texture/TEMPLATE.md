# The template `texture`

The template `texture` makes a mod with a new picture on the game's things. The picture is the paint of the footlockers.

## The files

| File | What it does |
| --- | --- |
| `textures/plc_footlker.png` | The picture that the game wraps around a footlocker. |
| `textures/plc_footlker.txi` | The settings of the picture. |

A picture in `textures` replaces the game's picture with the same name everywhere in the game.

## What to change first

1. Paint `textures/plc_footlker.png`. It is painted metal at first. `kjk mod preview . --stock plc_footlker --out <folder>` writes the game's own picture, which shows where each part of the footlocker is.
2. Add more pictures with the names of other pictures of the game. `kjk mod preview . <model>` draws one of the game's models and lists the pictures on it.

The width and the height work best as powers of two, such as 512 or 1024. Delete the `.txi` file if the picture should not shine. `kjk mod guide models` describes pictures and their settings.

A picture that you paint over one of the game's pictures still has the game's art in it. Leave `redistributable = false` in `mod.toml` then.

## See the result

`kjk mod preview .` draws the footlocker with the new picture from several sides.
