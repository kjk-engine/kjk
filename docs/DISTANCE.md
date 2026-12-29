# The far view

The far view is everything a player sees but can never reach. Examples are the dunes beyond the last dune, the towers beyond a landing pad, and the trees beyond the trees. The sky is a system of its own, and it holds what never shifts when the player walks.

A person or an AI builds a level's far view by hand, with the tools on this page. Each tool is a `kjk distance` command. kjk Studio runs the same command from its Distance menu, and its agent link and `--cmds` run it with `distance inspect` and `distance check`.

Two tools exist today. They read a level and change nothing in it.

## Inspect

```
kjk distance inspect tat_m18aa --game k1 --out FOLDER
```

It reads the original level. With `--profile`, it reads the level with that profile's mods. It writes three files:

- `inspect.png` shows the level from above. It marks where the playable ground ends and where the drawn ground ends. A pink dot is an end of the ground that a standing character can see. An orange dot can be seen only from the top of the highest Force Jump. A larger dot is seen from more of the level. A blue dot is hidden from every place. The right side shows the painted walls around the level and the paths of what flies. The bottom shows the painted walls all the way round, and their horizon again at twice the size.
- `inspect.md` is the report for reading. It has one table for the edge on each side of the level and one for every model, painted wall and flying thing.
- `inspect.json` has the same facts for a program, with each place of the edge.

These words have one meaning in all three files:

- **The playable ground** is the walkable floor that joins the module's entry.
- **Ground** is a mesh whose texture covers at least 5% of the playable ground.
- **A painted backdrop** is a mesh at least as long as the playable ground, in a room without a walkable floor.
- **A moving thing** is a mesh in such a room that one of the room's clips moves by more than 1 m.
- **A thing** is every other mesh.
- **Shift** is by how many degrees a thing moves against the far sky while a player crosses the whole level.
- **A bearing** is in degrees counterclockwise from east (+X), as the `camera` command takes it.

Inspect reads the meshes as they are in the files. Under Enhanced lighting the game raises the sand of an area with a `sand_wind` by up to 2 m where nobody walks (`dune_mesh` in `crates/game_render/src/spawn.rs`), and inspect does not show that.

What a placeable or a creature draws is not in the report, because it stands on the playable ground.

## Check

```
kjk distance check tat_m18aa --game k1 --profile PROFILE.toml --out FOLDER
```

It runs the game without a window and takes pictures from places that a player can reach. The original is above, and the level with the profile's mods is below. It writes these files:

- `check.jpg` has every place, all the way round.
- `check-PLACE.jpg` has one place at a larger size, in two halves.
- `check-PLACE-camera.jpg` has four turns of the game's own camera behind the character, for each place that asks for it.
- `views/` has every single picture and the log of each run.

The first run chooses the places from the walkable floor and writes them to `places.toml` in the folder. It takes the module's entry, the three places that see farthest over the level, the edge on four sides, and the place that sees least. Edit that file to move, add or remove places. The next run uses the file as it is. `--choose-only` writes the places and takes no pictures. `--only NAME,NAME` takes only some places. `--sheets-only` makes the sheets again from the pictures in `views/`.

The original is drawn with Classic lighting and the profile's side with Enhanced Lightmaps. `--original-lighting` and `--our-lighting` change that. `--our-program` draws the profile's side with another build of kjk. The graphics options are those of kjk's own folder (`KJK_HOME`).

Check does not measure the cost of the far view yet. Measure it with the perf server, with the far view on and off.

## Green country

A far view can be hills with grass and rivers. All parts are off without their lines.

- `kind = "hills"` in `[[land.shapes]]` makes soft, rounded hills with folds between them. `length_m` is their width and `height_m` their height. `wind` is the way across them, because they are longer than they are wide. `gaps` leaves the view open in some directions.
- `rise` in `[land]` lifts the plain, as pairs of the metres from the area's edge and the height there. A player's eye is only about 3 m above the ground, so water on flat land cannot be seen from far away. On land that rises faster and faster, each bend of a river lies higher in the picture than the one before it.
- `furrows` in `[land]` is how deep rain has furrowed the slopes. 1 is usual, and 0 leaves them smooth.
- `[[land.river]]` cuts a river and its valley. `line` has places in the area's own metres: x, y, half the width of the water and the height of the water. `valley_m` is how far the hills stand back. `bluff_m` is the height of the walls of earth where a bend cuts into a hill. The water needs no mesh of its own. It mirrors the calculated sky, and the sun makes a path on it.
- `open` in a `[[land.river]]` keeps its bends in view. `eye` is a place in the area's own metres (x, y, z), and `to_m` is how far from there the bends stay open. The land between the eye and the water is lowered where it would hide the water.
- `[[land.mound]]` puts one soft hill at `at`. `height_m` is its height over the plain, `size_m` its length and width, `turn` the way its length lies, and `folds` how deep the folds on its flanks are. `ripe` makes its grass riper (up to 1) or greener (down to -1) than the rest.
- `[[land.cliff]]` puts a long wall of folded earth at `at`, which faces the area. `height_m`, `wide_m` and `deep_m` are its size, and `colour` is its earth. `turn` turns it away from the area. `stones` is the number of old standing stones on its top, and `stone_m` is their height. `fall_m` is the width of a waterfall that drops from its top, and 0 leaves it out. `fall_at` moves the waterfall along the wall, from -1 at the left end to 1 at the right end.
- `[land.cover]` lets grass grow on all of the land. `low`, `slope` and `high` are its colours in hollows and by the water, on slopes, and on crests. `near` is the colour of the area's own ground, from which the cover starts. `glow` is how much brighter the grass is with the sun behind it. `waves` is how clearly the gusts of the wind show. `tufts` lets blades of grass stand on the nearest crests, about 2,000 triangles in all, for the views from four places in the area. `dapple` sends patches of shade over the land, as from broken clouds, and `dapple_m` is their width. `dapple_speed` is their speed as a multiple of the wind. The wind is that of the look file's `[weather]` table, or else `wind` in `[land.ripples]`. `ripe` moves the whole land toward copper (up to 1) or toward green (down to -1). They begin some way beyond the area.
- `[haze.mist]` lays thin mist over the rivers.
- `[haze.air]` is the air between the rows of hills. It begins `from_m` from the eye, reaches half of `most` after `half_m` more, and has the colour of the sky in that direction. The calculated sky has no clouds in it, so `clouds` says how much brighter the drawn sky over the horizon is (red, green and blue). Compare a far hill with the sky behind it to find the numbers.
- `ground` in `[edge]` names textures that are the area's ground too, although nobody walks on them. The land joins them. Use it for the turf of hills and for the water of a river that goes on into the land.
- `seen_from_m` in `[land]` also makes the land that an eye so high over the area sees.

With a cover, hills throw their shadows on the land, and the shade of the clouds moves over it. The hills' shadows are worked out while the area loads, so they do not follow a sun that moves later.

## Moving air

Two parts of the far view's file (`distance/<area>.toml`) move the air over the far land. Both are off without their numbers.

- `[haze.drift]` sends veils of dust over the plain and along the feet of the rock. `strength` is from 0 to 1 and says how uneven the veils make the haze. `speed` is a multiple of the wind in the area's look file.
- `[haze.shimmer]` is hot air, in which far things low on the horizon waver. `strength` is how far they move at most, in pixels of a screen 1080 pixels high, and 0 turns off the mirage too. `speed` is how fast they waver. `mirage`, from 0 to 1, is how bright the strip under a far thing gets now and then.

The hot air moves the vertices of the far land and its landmarks. Nothing else in the picture can bend. A landmark's model needs edges of about 10 m, or only its corners waver.

An area whose look file has a `[heat]` table (`docs/WEATHER-AND-FOG.md`) does not use the `strength` and `speed` of `[haze.shimmer]`. The hot air of the whole picture makes the far land waver in their place. The strip of `mirage` stays, because it bends nothing.

In kjk Studio, Distance > Far haze opens a window with these numbers and the haze on far rock. The scene shows each change at once. `distance set drift.strength 0.5`, `distance show`, `distance save` and `distance revert` do the same from the agent link and `--cmds`.

## A town that sees its neighbour's land

An area with walls round it, such as Anchorhead, can show far buildings and the land of the area next to it. Four parts of the file do that. All are off without their lines.

- `[[built]]` draws a model of far buildings or far ground, in the area's own metres and at its own place. The model is a shell of few triangles, and all its detail is in two pictures. `picture` has the colour, and in its alpha how much of the sky each place sees. `light` says how the light falls: how much of the first sun and of the second sun reaches the place, with the angle of its surface and the shadows on it, and how far the surface faces up. The colour and the strength of the suns still come from the sky file. When a sun moves, `light` has to be made again. `haze` is how much of the haze the model takes, and more than 1 makes it paler than the land. With `ground = true` the land joins the model's edge.
- `[land.shared]` takes the land of the neighbour. Copy the neighbour's `[land]` and its landmarks. `from` is a place in the neighbour, `to` is the same place in this area, and `turn` says how far the neighbour is turned. The cliffs and the landmarks then stand where a player finds them in the neighbour. `base_m` and the wind of `[land.ripples]` have to be this area's own.
- `[[land.hidden]]` leaves out a part of the land that no player can see, such as the plain behind a town. `arc` has its two bearings, and `to_m` says how far out it goes.
- `area = false` in `[haze]` leaves the area's own surfaces with their fog, and only the far view takes the haze.

## Triangles

A far view has at most 40,000 triangles, and at most 20,000 in one view: 10,000 for the land with its landmarks, and 10,000 for far buildings. At 1080p the far land is a strip of about 1,920 by 200 pixels, so more triangles show nothing. While an area loads, the log says how many triangles its far view has, and warns above the limit. `kjk distance check` prints the same line.

`triangles` in `[land]` is the most that the land has, all the way round (23,000 without it). The land is worked out in full, with about a million triangles. Its slopes and colours go into a picture that the shader reads. The mesh keeps only the triangles that its outline on the screen needs, and none where no player can look, even from the top of the highest Force Jump. The log says by how many pixels the outline strays. A landmark loses what shows less than half a pixel at its distance.

The land is worked out on a thread of its own while the rest of the area loads. The finished land goes into the store, under `cache/far-land-v1`, and the next load reads it from there. The land is worked out again when the drawn rooms of the area change, or its file, the models and pictures that the file names, the wind, the first sun, or the code that shapes the land. The log says "Worked out" or "Read from the store".

## The code

`crates/distance` holds the tools. `area` reads the level, `ground` finds the edge and what can be seen, `inspect` and `map` write the report, `places` chooses the places, and `check` runs the game and makes the sheets with `panorama`. `crates/kjk/src/distance_cli.rs` is the command, and `crates/kjk_studio/src/distance.rs` is the menu and its window.
