# {{NAME}}

This mod changes an area of {{GAME_NAME}}. A closed footlocker stands here: {{PLACE}}. kjk made the mod from the template `area`.

## The files

| File | What it does |
| --- | --- |
| `areas/{{MODULE}}.toml` | What the mod adds to the area. |

## What to change first

1. The numbers in `areas/{{MODULE}}.toml`. The file explains each of them, and it has examples of a box and a light.
2. The area. Rename the file and change `module`. An area can have several modules, and each module needs a file of its own.

A person who wants to place many things can make a new project in kjk Studio instead. Studio shows the area, and it places models, lights, characters and doors with the mouse.

`docs/modding-sdk/studio/GUIDE.md` describes Studio, new maps and baked light.

## See the result

`kjk mod try {{HERE}}` starts the game in this area and takes pictures.
