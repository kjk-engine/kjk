# The template `ship`

The template `ship` makes a mod with a small ship for one pilot. The ship flies in space and on planets, and its parts can be changed.

## The files

| File | What it does |
| --- | --- |
| `records/ship.rec.toml` | The ship. It has the hull, the seat and the places for parts, which are called hardpoints. |
| `records/parts.rec.toml` | A reactor, a booster and a second set of parts. |
| `records/handling.rec.toml` | The numbers for speed and turning, in space and in the air. |

## What to change first

1. The numbers in `records/handling.rec.toml`.
2. The parts under `loadout` in `records/ship.rec.toml`. The ship starts with these parts. `kjk mod check .` warns when the reactor makes too little power for all of them.
3. The hull, the seat and the hardpoints. The vehicle editor of kjk Studio shows them from three sides, and you can move them with the mouse. `kjk-studio vehicle .` opens it. It writes your changes into the files in `records` and keeps your comments.

A part is drawn at its hardpoint when its record has a `model`. The booster of the template uses the engine of a swoop bike. Remove `booster` from `loadout` to see the difference.

A mod can put its parts into other vehicles too. This record gives kjk's speeder bike the booster of the mod:

```toml
schema = 1
record = "kjk.vehicles:vehicle/speeder_bike"

[fields.loadout]
booster = "my-mod:part/my_booster"
```

`docs/VEHICLES.md` in kjk's source code describes every field.

## See the result

`kjk mod check .` says when a name or a value is wrong. `kjk mod drive .` tests the handling without the game. It flies the ship and prints its top speed, its turning circle and its stopping distance.

To fly the ship, start the game with a profile that has the mod. Go to a large open place, open the console and enter `vehicle my_ship`. Stand next to the ship and press the use key to get in. The console command `refit my_ship_hunter` puts the second set of parts into the ship while you sit in it. `refit my_ship` brings the first parts back.
