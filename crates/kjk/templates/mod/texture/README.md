# {{NAME}}

This mod changes the paint of the footlockers in {{GAME_NAME}}. kjk made the mod from the template `texture`.

## The files

| File | What it does |
| --- | --- |
| `textures/plc_footlker.png` | The picture that the game wraps around a footlocker. |
| `textures/plc_footlker.txi` | The settings of the picture. |

A picture in `textures` replaces the game's picture with the same name everywhere in the game.

## What to change first

1. Paint `textures/plc_footlker.png`. It is painted metal now. `kjk mod preview {{HERE}} --stock plc_footlker --out <folder>` writes the game's own picture, which shows where each part of the footlocker is.
2. Add more pictures with the names of other pictures of the game. `kjk mod preview {{HERE}} <model>` draws one of the game's models and lists the pictures on it.

Sides that are powers of two, such as 512 or 1,024, work best. Delete the `.txi` file when the picture must not shine. The guide `docs/modding-sdk/models-and-pictures.md` describes pictures and their settings.

A picture that you paint over one of the game's pictures still has the game's art in it. Leave `redistributable = false` in `mod.toml` then.

## See the result

`kjk mod preview {{HERE}}` draws the footlocker with the new picture from several sides.
