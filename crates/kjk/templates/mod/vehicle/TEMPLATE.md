# The template `vehicle`

The template `vehicle` makes a mod with a speeder bike for two characters. The bike floats over the ground, and it has its own handling.

## The files

| File | What it does |
| --- | --- |
| `records/speeder.rec.toml` | The vehicle. It has the model, the hull and the seats. |
| `records/handling.rec.toml` | The numbers for speed, turning and hovering. |

## What to change first

1. The numbers in `records/handling.rec.toml`. `top_speed_m_s` is the top speed in metres per second.
2. The seats and the hull in `records/speeder.rec.toml`. Each seat has a place in metres from the middle of the vehicle.
3. The names `my_speeder` in both files. The two files must use the same name for the handling.

A record can also change a vehicle of kjk or of another mod. It has only the fields that change. This example makes kjk's speeder bike faster:

```toml
schema = 1
record = "kjk.vehicles:handling/speeder_hover"

[fields]
top_speed_m_s = 60.0
```

`docs/VEHICLES.md` in kjk's source code describes every field.

## See the result

`kjk mod check .` says when a name or a value is wrong. An error names the file and the field, and it says which values are allowed. `kjk mod drive .` tests the handling without the game. It drives the vehicle over flat ground and prints its top speed, its turning circle and its stopping distance.

To ride the bike, start the game with a profile that has the mod, open the console and enter `vehicle my_speeder`. Stand next to the bike and press the use key to get on. Press it again to get off.
