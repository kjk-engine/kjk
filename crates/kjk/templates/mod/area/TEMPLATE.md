# The template `area`

The template `area` makes a mod with one more thing in an area of the game. It is a closed footlocker. It stands near the entrance of the South Apartments on Taris in KOTOR, and near the entrance of Dock Module 126 on Citadel Station in KOTOR II.

## The files

| File | What it does |
| --- | --- |
| `areas/tar_m02aa.toml` | What the mod adds to the area. The file is `areas/201tel.toml` in a mod for KOTOR II. |

## What to change first

1. The numbers in the file. The file explains each of them, and it has examples of a box and a light.
2. The area. Rename the file and change `module`. An area can have several modules, and each module needs a file of its own.

A person who wants to place many things can make a new project in kjk Studio instead. Studio shows the area, and it places models, lights, characters and doors with the mouse.

`kjk mod guide studio` describes Studio, new maps and baked light.

## See the result

`kjk mod try .` starts the game in the changed area and takes pictures.
