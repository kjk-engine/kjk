# {{NAME}} (`{{ID}}`)

This mod adds a speeder bike for two characters to `{{GAME}}`.

- `records/speeder.rec.toml` is the vehicle. It has the hull and the seats.
- `records/handling.rec.toml` has the numbers for speed, turning and hovering.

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

To ride the vehicle, add the mod to a profile and start the game with that
profile. Open the console and enter this command.

```
vehicle my_speeder
```

Stand next to the vehicle and press the use key to get on. Press it again to get
off.

A record can also change a vehicle of kjk or of another mod. It only needs the
fields that change. This example makes kjk's speeder bike faster.

```toml
schema = 1
record = "kjk.vehicles:handling/speeder_hover"

[fields]
top_speed_m_s = 60.0
```
