# {{NAME}} (`{{ID}}`)

This mod adds a rover with four wheels and two seats to `{{GAME}}`.

- `records/rover.rec.toml` is the vehicle. It has the hull, the wheels and the
  seats.
- `records/handling.rec.toml` has the numbers for speed, turning and the springs.

Check the mod after each change. An error names the file and the field, and it
says which values are allowed.

```sh
kjk mod check .
```

Test the handling without the game. This drives the vehicle over flat ground and
writes its top speed, turning circle and stopping distance.

```sh
kjk mod drive .
```

To drive the rover, add the mod to a profile and start the game with that
profile. Open the console and enter this command.

```
vehicle my_rover
```

Stand next to the vehicle and press the use key to get in. Press it again to get
out. The rover needs a few metres to turn, because it steers with its wheels.
Set `steering = "tracks"` for a vehicle that turns on the spot.
