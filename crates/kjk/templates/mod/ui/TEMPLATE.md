# The template `ui`

The template `ui` makes a mod that changes the colours of the menus. The menus become amber.

## The files

| File | What it does |
| --- | --- |
| `ui/tokens.json` | The colours of the menus. |

## What to change first

Change the colours in `ui/tokens.json`. Each colour is written as `#rrggbb`.

- `base` is the colour of plain text, borders and icons.
- `hilight` is the colour of the entry under the pointer.
- `disabled` is the colour of an entry that the player cannot choose.
- `panel` is the colour of the background of windows.

In a mod for KOTOR, the file has one group of colours, `k1`. In a mod for KOTOR II, the file has three groups, because the menus of KOTOR II take their colours from three places. `tsl-layout` has the colours of the game's own menus. `tsl` has the colours of the parts that kjk adds. `tsl-engine` has the colours of conversations and of the list of feats and Force powers. Change a colour in all three groups, or some menus keep the old one.

## What the colours do not change

Some parts of the menus are pictures, and a picture keeps its own colours. To change one, put a `.png` picture with the same name into the folder `textures`. Paint every pixel in its final colour, because the colours in `ui/tokens.json` do not change these pictures.

| Picture | What it is | Pixels |
| --- | --- | --- |
| `uibit_fill_16g` | The bar inside every scroll bar. | 32 by 32 |
| `uibit_uparrowg` | The upper arrow of every scroll bar. The lower arrow is the same picture upside down. | 16 by 16 |
| `ihead`, `iimplant`, `ihands`, `iforearm_l`, `iforearm_r`, `iarmor`, `ibelt`, `iweap_l`, `iweap_r` | The empty places on the equipment screen. | 128 by 128 |
| `pnl_pause_pc` | The metal frame around the menus. | 1024 by 1024 |

`kjk mod find textures uibit_ --game tsl` lists more of them. kjk draws the menus of KOTOR with the pictures of KOTOR II, so the command has `--game tsl` for both games.

## Other changes to the menus

A mod can also move the parts of a menu, add parts and draw a display of its own during play. `kjk mod guide menus` describes the files for that, and `kjk mod guide menu-parts` describes the parts. The section "Client-only UI and view mods" of `kjk mod guide features` says what else such a mod can do.

## See the result

`kjk mod try .` starts the game with only this mod and takes pictures of the main menu and five other screens. `kjk mod try . --window` opens the game, so that a person can look at every menu.
