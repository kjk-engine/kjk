# {{NAME}}

This mod changes the colours of the menus in {{GAME_NAME}} to amber. kjk made the mod from the template `ui`.

## The files

| File | What it does |
| --- | --- |
| `ui/tokens.json` | The colours of the menus. |

## What to change first

1. The colours in `ui/tokens.json`. Each colour is written as `#rrggbb`. `base` is the colour of plain text and borders, `hilight` is the colour of the entry under the pointer, `disabled` is the colour of an entry that the player cannot choose, and `panel` is the colour of the background of windows.
2. Pictures of the menus. A picture in `textures` with the name of one of the game's pictures replaces it.

The section about `ui/` in `docs/modding-sdk/tier1-spec.md` lists everything else that a mod can change in the menus.

## See the result

`kjk mod try {{HERE}}` starts the game with only this mod and takes pictures of the main menu too. `kjk mod try {{HERE}} --window` opens the game, so that you can look at every menu.
