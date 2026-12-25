# The template `rover`

The template `rover` makes a mod with a rover. It has four wheels with springs and two seats.

## The files

| File | What it does |
| --- | --- |
| `records/rover.rec.toml` | The vehicle. It has the hull, the wheels and the seats. |
| `records/handling.rec.toml` | The numbers for speed, turning and the springs. |

## What to change first

1. The numbers in `records/handling.rec.toml`. The rover needs a few metres to turn, because it steers with its wheels. With `steering = "tracks"` it turns on the spot.
2. The wheels and the seats in `records/rover.rec.toml`.
3. The names `my_rover` in both files. The two files must use the same name for the handling.

`docs/VEHICLES.md` in kjk's source code describes every field.

## See the result

`kjk mod check .` says when a name or a value is wrong. An error names the file and the field, and it says which values are allowed. `kjk mod drive .` tests the handling without the game. It drives the vehicle over flat ground and prints its top speed, its turning circle and its stopping distance.

To drive the rover, start the game with a profile that has the mod, open the console and enter `vehicle my_rover`. Stand next to the rover and press the use key to get in. Press it again to get out.
