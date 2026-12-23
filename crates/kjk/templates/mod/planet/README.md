# {{NAME}} (`{{ID}}`)

This mod adds a star system with one planet to `{{GAME}}`. The galaxy map offers the
planet, and the party can go there.

- `records/system.rec.toml` has the star system, the star, the planet and what the
  planet looks like.
- `records/landing.rec.toml` has the area where the party arrives and the planet's
  place on the galaxy map.

Check the mod after each change. An error names the file and the field, and it
says which values are allowed.

```sh
kjk mod check .
```

To see the planet, add the mod to a profile and start the game with that profile.
Then open the galaxy map on the Ebon Hawk.

## An area of your own

The planet uses an area of the game at first. Follow these steps to give it an area of
its own.

1. Open the mod in kjk Studio and make a new map. Its name can have at most 12 letters.
2. Put a waypoint where the party arrives, and give it the tag `wp_landing`.
3. Save the map.
4. Open `records/landing.rec.toml`. Set `kind` to `"map"`, set `module` to the name of
   the map, and remove the `#` in front of `waypoint`.

## More

The page `docs/STAR-SYSTEMS.md` of kjk describes every kind of record. This command
writes a file that lets a text editor show the fields. It also says which line a record
file has to start with for this.

```sh
kjk mod schemas .
```
