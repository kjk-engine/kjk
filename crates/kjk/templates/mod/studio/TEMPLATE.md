# The template `studio`

The template `studio` makes an empty mod for areas and lights. It is the older version of the template `area`, and it changes nothing in the game before somebody adds something to its files.

## The files

| File | What it does |
| --- | --- |
| `areas/tar_m02aa.toml` | What the mod adds to one area. It has examples of a light and a box. The area is the South Apartments on Taris. In a mod for KOTOR II, the file is `areas/201tel.toml`, and the area is Dock Module 126 on Citadel Station. |
| `lighting/kinds.toml` | The kinds of lamps and their light. |

## What to change first

1. Choose the area. Rename the file in `areas` to the name of the area's module, such as `danm13.toml` or `ebo_m12aa.toml`, and write the same name into `module`.
2. Remove the `#` signs in front of the light or the box, and change their numbers. All numbers are in metres.
3. Add `[[kind]]` tables to `lighting/kinds.toml` to change how much light the lamps of the game make.

`kjk mod guide studio` describes kjk Studio, which edits these files too.

## See the result

`kjk mod check .` says when a name or a number is wrong. `kjk mod try .` starts a test game and takes pictures of the area.
