# The template `planet`

The template `planet` makes a mod with a star system that has one planet. The galaxy map offers the planet, and the party can go there.

## The files

| File | What it does |
| --- | --- |
| `records/system.rec.toml` | The star system, its star, the planet, and what the planet looks like. |
| `records/landing.rec.toml` | The area where the party arrives, and the place of the planet on the galaxy map. |

## What to change first

1. The names and the numbers of the star and the planet in `records/system.rec.toml`.
2. The place on the galaxy map, which is `at` in `records/landing.rec.toml`.
3. The area where the party arrives. At first it is an area of the game.

The planet can have an area of its own:

1. Open the mod in kjk Studio and make a new map. Its name can have at most 12 letters.
2. Put a waypoint where the party arrives, and give it the tag `wp_landing`.
3. Save the map.
4. Open `records/landing.rec.toml`. Set `kind` to `"map"`, set `module` to the name of the map, and remove the `#` in front of `waypoint`.

`kjk mod schemas .` writes a file with which a text editor can show the fields of the records. It also prints the line with which a record file has to start for this. `docs/STAR-SYSTEMS.md` in kjk's source code describes every kind of record.

## See the result

`kjk mod check .` says when a name or a value is wrong. To see the planet, start the game with a profile that has the mod, and open the galaxy map on the Ebon Hawk.
