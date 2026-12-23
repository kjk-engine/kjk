# {{NAME}}

This mod changes the paint of HK-47 in {{GAME_NAME}}. kjk made the mod from the template `look`.

## The files

| File | What it does |
| --- | --- |
| `textures/p_hk47_01.png` | The picture that the game wraps around HK-47's body. |

A picture in `textures` replaces the game's picture with the same name. The model stays the same.

## What to change first

1. Paint `textures/p_hk47_01.png`. It is plain metal now. The game's own picture is a good start, because it shows where each part of the body is. `kjk mod preview {{HERE}} --stock p_hk47_01 --out <folder>` writes it.
2. For another character, use the name of that character's picture. `kjk mod preview {{HERE}} <model>` draws one of the game's characters and lists the pictures on the model. The next line names some models. Characters who change clothes have one model for each kind of clothes.
{{K1}}   Some models are `p_bastilabb` for Bastila, `p_carthbb` for Carth and `p_candbb` for Canderous.
{{TSL}}   Some models are `p_attonbb` for Atton, `p_visasbb` for Visas and `p_handmaidenbb` for the Handmaiden.
3. A portrait is a picture too, such as `po_phk47`. Add `textures/po_phk47.png` to replace it.

A picture that you paint over one of the game's pictures still has the game's art in it. Leave `redistributable = false` in `mod.toml` then.

## A new character

To make a character with a look of its own, add a row to `appearance.2da` in a file in `records`. The template `conversation` shows how a mod adds a character to an area.

## See the result

`kjk mod preview {{HERE}}` draws HK-47 with the new paint from several sides.
