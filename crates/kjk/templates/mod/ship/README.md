# {{NAME}} (`{{ID}}`)

This mod adds a small ship for one pilot to `{{GAME}}`. The ship flies in space and on
planets, and its parts can be changed.

- `records/ship.rec.toml` is the ship. It has the hull, the seat and the places for
  parts.
- `records/parts.rec.toml` has a reactor, a booster and a second set of parts.
- `records/handling.rec.toml` has the numbers for speed and turning.

Check the mod after each change. An error names the file and the field, and it says
which values are allowed. A warning tells you when the reactor makes too little power
for all parts.

```sh
kjk mod check .
```

The vehicle editor of kjk Studio shows the ship from three sides, with the lines of its
model. You can move the boxes, the seats and the hardpoints there with the mouse. It
writes your changes into the files in `records`, and your comments stay.

```sh
kjk-studio vehicle .
```

Test the handling without the game. This flies the ship and writes its top speed, its
turning circle and its stopping distance.

```sh
kjk mod drive .
```

To fly the ship, add the mod to a profile and start the game with that profile. Go to a
large open place, open the console and enter this command.

```
vehicle my_ship
```

Stand next to the ship and press the use key to get in.

## Parts

The ship starts with the parts under `loadout` in `ship.rec.toml`. This command puts
the second set of parts into the ship while you sit in it.

```
refit my_ship_hunter
```

This command brings the first parts back.

```
refit my_ship
```

A part is drawn at its hardpoint when its record names a `model`. Other players see it
too. The booster of this mod uses the engine of a swoop bike. Remove `booster` from
`loadout` to see the difference.

## Parts for the ships of kjk

A mod can put its parts into other vehicles as well. This record gives kjk's speeder
bike the booster of this mod.

```toml
schema = 1
record = "kjk.vehicles:vehicle/speeder_bike"

[fields.loadout]
booster = "{{ID}}:part/my_booster"
```

The page `docs/VEHICLES.md` of kjk describes every field.
