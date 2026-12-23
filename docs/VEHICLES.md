# Vehicles and ships

A vehicle is a record, like an item or a Force power that a mod adds. The record
has the hull, the seats and the name of a handling record. The handling record
has the numbers for speed and turning. kjk comes with the speeder bike, the
courier ship and a small station, and all three are such records
(`crates/vehicle_builtin/records/`).

The first parts of this page are for players and for people who make mods. The
rest, from "The crates" on, is for people who work on kjk.

## Trying it out

`kjk play --stage space` starts on a landing pad in open space. A courier floats
beside the pad, and a waystation is about 600 m away. Press the use key near the
ship to sit down in the pilot's seat. The view then turns to where the ship points.
In any other area the console command `vehicle speeder_bike` puts a speeder bike in
front of the character. The display for a character on foot, with the action bar and
the portraits, is hidden while the character sits in a vehicle. The console refuses a vehicle that cannot move in the area.
Ships fly only in space, and ground vehicles need ground.

| Key | Ground vehicle | Ship |
|---|---|---|
| Mouse | Where the vehicle turns to | Where the ship turns to |
| Forward, Backward | Throttle and reverse | Throttle and reverse |
| Left, Right | Turn | Move to the side |
| Jump | Jump | Move up |
| Crouch | Brake | Move down |
| Walk | Boost | Boost |
| Attack, Alternate Attack | Fire the guns | Fire the guns |
| Stealth | | Switch the flight assist off while the key is held |
| Holster | | Dock, and leave the dock port again |
| Use | Leave the seat | Leave the seat |
| Action bar 1 to 10 | Change to the seat with this number | Change to the seat with this number |

The console command `vehicle courier regular` calls a second courier with an enemy
pilot. A ship with no hull points left is out of action. It no longer steers or
fires, and it drifts on.

## Making a vehicle

This command makes a small mod with a speeder bike for two characters.

```sh
kjk mod new my_speeder_mod --template vehicle
```

The mod has two record files. `records/speeder.rec.toml` is the vehicle.
`records/handling.rec.toml` is how it moves. Four commands help while you change
them.

| Command | What it does |
|---|---|
| `kjk mod check my_speeder_mod` | It checks every field. An error names the file, the line, the record and the field, and it says which values are allowed. |
| `kjk mod drive my_speeder_mod` | It drives the vehicle without the game. It prints the top speed, the way to a stop and the turn rates. |
| `vehicle my_speeder` in the console | It puts the vehicle in front of your character. |
| `reloadvehicles` in the console | It reads the record files again while you play. The area loads again, and the game goes on from the same moment with the new numbers. It works only in a game that you play alone. |

A mod can also change a vehicle of kjk or of another mod. The record then has
the ID of that vehicle and only the fields that change. Seats and hardpoints have
names, so two mods can change two seats of the same vehicle.

```toml
schema = 1
record = "kjk.vehicles:handling/speeder_hover"

[fields]
top_speed_m_s = 60.0
```

### Fields of a vehicle

All distances are in metres from the middle of the vehicle. The first number is
forward, the second is to the left and the third is up.

| Field | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `model` | The model from the game's files. A vehicle without a model is drawn as the boxes of its hull. |
| `model_at`, `model_turn_deg` | Where the model is, seen from the middle of the vehicle, and how it is turned. Use them when the model's own origin or front is somewhere else. |
| `mass_kg` | The mass without any parts. Heavy parts make the vehicle speed up more slowly. |
| `hull` | A list of boxes. `at` is the middle of a box, `half` is half its length, width and height, and `turn_deg` turns it. |
| `tuning` | The handling record for each medium: `air`, `vacuum` and `water`. A vehicle cannot move in a medium that has no record. |
| `hull_points` | How much damage the hull takes. |
| `seats` | The seats, each under its own name. |
| `hardpoints` | The places for parts, each under its own name. |
| `loadout` | The part that a new vehicle has in each hardpoint. |

### Fields of a seat

| Field | Meaning |
|---|---|
| `order` | The place of the seat in lists. The seat with the smallest number is the first one. |
| `kind` | `pilot`, `copilot`, `gunner`, `engineer`, `operator`, `passenger` or `rider`. |
| `at`, `facing_deg` | Where the character sits, and which way the character looks. |
| `pose` | The animation in the seat. It is the name of a row of `animations.2da`, and the row should be a loop. A character whose model lacks it sits as on a chair. |
| `exits` | Where a character can stand after leaving. The first place that is not blocked is used. |
| `channels` | What the seat controls. A seat with `flight` steers. A seat with `weapon.0` fires the guns of group 0. The first weapon channel is on the attack key and the second one is on the alternate attack key. |
| `locked`, `faction`, `check` | Limits on who can enter. For now a seat with one of them is shut for everybody. |

The first seat in the order that has `flight` and somebody in it steers the
vehicle. A copilot with `flight` thus takes over when the pilot leaves.

### Hardpoints, guns and shots

A hardpoint is a place for a part. These are its fields.

| Field | Meaning |
|---|---|
| `order` | The place of the hardpoint in lists. |
| `kinds` | What fits here, such as `weapon` or `dock`. |
| `size` | The largest part that fits. |
| `at`, `turn_deg` | Where the hardpoint is, and which way it looks. |
| `half` | Half the size of the part's box. A shot that hits this box damages the part. For a dock port it is half the depth, the width and the height of the doorway. |
| `group` | The group of guns that fire together. It is 0 when the record does not say. |

A gun is a part with the field `gun`. The gun says which shot it fires (`shot`)
and how long it takes from one shot to the next (`interval_ms`). `points` says how
much damage the part takes. A gun with less than half of its points fires more
slowly. A gun without any points left does not fire.

A record of the kind `shot` has the speed, the time that the shot flies, the
damage, the kind of damage and the look. `sound` is the sound of the gun and
`hit_sound` is the sound where the shot hits. Both are names of sound files of the
game. The speed of the vehicle that fires comes on top of the speed of the shot.

A record of the kind `damage_type` says how much of the damage the hull, a part and
a character take, in thousandths. 1,000 means all of it.

```toml
schema = 1
record = "my_mod:shot/heavy_laser"

[fields]
speed_m_s = 500.0
life_ms = 2000
damage = 60
damage_type = "kjk.vehicles:damage_type/energy"
color = [0.2, 1.0, 0.3]
length_m = 9.0
width_m = 0.25
```

### Dock ports

A dock port is a hardpoint with the kind `dock`. It looks out of the vehicle along
its own first axis. A ship docks when its pilot presses the key and one of its free
ports is close to a free port of another vehicle, faces it and is slow enough. The
limits are in the chapter "Docking" of [`RULEBOOK.md`](RULEBOOK.md). A port does
not fit a port that is smaller than itself. The other vehicle then draws the ship to
its port.

### AI pilots

A record of the kind `pilot` is an AI pilot. The field `model` names the way the
pilot flies. kjk has the model `fighter`, which attacks the nearest enemy, breaks
away when it gets too close, flies around other ships, and comes back. Its numbers
say how far the pilot sees, how quickly the pilot notices a turn, and how well the
pilot aims.

### Handling models

The field `model` of a handling record names the handling model. kjk has two.

- `hover` moves vehicles that float over the ground. It needs `hover_height_m`,
  `top_speed_m_s`, `accel_m_s2` and `turn_deg_s`.
- `space` moves ships in a vacuum. Its field `assist` says what the flight
  computer does.

Each model has more numbers with sensible values. `kjk mod check` lists every
name that a model knows when a record has an unknown one. A top speed over the
limits in the chapter "Vehicles and Ships" of [`RULEBOOK.md`](RULEBOOK.md) is
refused.

## Values for screens and mods

The game writes these values for layouts and view mods. On foot only
`core.vehicle.seated` is there.

| Key | Value |
|---|---|
| `core.vehicle.seated` | Whether the player sits in a vehicle. |
| `core.vehicle.name` | The name of the vehicle. |
| `core.vehicle.seat` | The name of the seat in the record, such as `pilot`. |
| `core.vehicle.steering` | Whether the player steers. |
| `core.vehicle.speed_m_s` | The speed in metres per second. |
| `core.vehicle.speed_ratio` | The speed as a share of the top speed. With boost it is more than 1. |
| `core.vehicle.throttle` | From -1 (back) to 1 (ahead). |
| `core.vehicle.boost`, `core.vehicle.brake` | Whether these keys are held. |
| `core.vehicle.assist` | Whether the flight assist is on. |
| `core.vehicle.hull`, `core.vehicle.hull_ratio` | What is left of the hull. A vehicle that cannot be damaged has neither. |

## The crates

| Crate | What it has |
|---|---|
| `vehicle_api` | The typed records, the checked catalogue (`VehicleCatalog`), the trait `HandlingModel` and the test drive (`trial`). |
| `vehicle_handling` | The models `hover` and `space`. |
| `vehicle_ai` | The AI pilot `fighter`. |
| `vehicle_builtin` | The vehicles of kjk as records, and the registration of the models with `EngineBuilder`. |
| `game_vehicles` | The models of vehicles, their riders, the shots of their guns, the lines and marks on the screen, and the values above. |
| `vehicle_probes` | The checks `seats`, `hover`, `ships`, `docks`, `voyage`, `vehicle guns`, `vehicle pilots`, `vehicle network` and `vehicle crew` of `kjk sim probes`. |

`crates/sim` has the seats (`world/craft_seats.rs`), the stages
(`world/craft_stages.rs`), the guns (`world/craft_guns.rs`), docking
(`world/craft_docks.rs`), the AI pilots (`world/craft_pilots.rs`) and what a
vehicle can run into (`world/craft_around.rs`). It also has the doorways between
docked ships (`universe_docks.rs`) and the seats inside a ship
(`universe_aboard.rs`). `docs/SIM.md` describes these two.
`crates/game/src/vehicle_use.rs` has the keys, the camera and the poses.

## How a vehicle runs

A vehicle is an entity of the kind `Craft`. Its exact state is in
`Snapshot::crafts`. Places are whole steps of 1/16,384 m and rotations are fixed
point numbers, so every computer gets the same result.

Each part that is fitted to a vehicle takes 32 bytes in the snapshot. That is its
own number, the number of its record, its hardpoint, what is left of its points,
its heat, the wait until the next shot and whether it is switched on.

In each tick the seats come first, then the controls, then the handling model.
Everything that is attached to the vehicle moves last. A character in a seat does
not move by itself. The simulation puts it where the seat is.

A handling model gets the length of the tick and may not assume 8 ms. The checks
`a bike handles the same with long ticks` and `a ship handles the same with long
ticks` compare test drives with ticks of 8 ms and 32 ms. No number may differ by
more than 3%.

A shot is not an entity. `Snapshot::shots` has where it started, its speed and the
time, and every computer works out where it is from these three. Only the host takes
hull points away.

An AI pilot decides in every tenth tick and only on the host. It moves the same
controls that a player has, so it cannot turn faster than the ship can. It knows
the place, the speed and the change of speed of its target from its last look. A
target that changes its turn often is thus harder to hit than one in a steady turn.

A ship and its inside are two cells. The cell of the inside is attached to the ship
and moves with it. A doorway between two docked ships is a portal between their
insides, and it is open only while the ship is in its place at the port. The
character of a player who sits in a seat is in the cell in which the ship flies,
because the ship's controls are there.

The computer of the player who steers predicts the vehicle, so the controls
answer at once. The host sends the exact state, and the prediction starts again
from it. The check group `vehicle network` measures how far both are apart. The
limit is 25 cm.

| Vehicle | Delay there and back | Loss | Rides over 25 cm | Worst ride |
|---|---|---|---|---|
| Speeder bike | 250 ms | 8%, single packets | 0 of 96 | 0.00 m |
| Speeder bike | 250 ms | 8%, two packets in a row | 11 of 96 | 0.94 m |
| Courier | 150 ms | 5%, single packets | 0 of 16 | 0.00 m |
| Courier | 150 ms | 5%, two packets in a row | 3 of 16 | 0.65 m |
| Courier | 250 ms | 8%, single packets | 0 of 16 | 0.00 m |
| Courier | 250 ms | 8%, two packets in a row | 5 of 16 | 2.97 m |

When several packets in a row are lost, the driver's commands reach the host too
late and the host repeats the last one. A driver's clock therefore runs further
ahead of the host than that of a character on foot. Its reserve is 6 network frames
instead of 3, and it may be up to 62 ticks ahead. A ship is further off than a bike
after the same loss, because it is about four times as fast.

The check `voyage` flies a ship to a station that turns, docks, walks through the
airlock both ways, flies on and fires, and moves the origin of the cell twice. The
workflow `sim-determinism` makes this run on Linux with an x86-64 and an ARM
processor and on macOS, and it compares the hash of every second.

The check `vehicle crew` is a whole session with a host and two players. Their
packets take 250 ms there and back, and 8% of them are lost. One player flies the
ship to a station and docks. The other one stands up, walks about inside of the ship
and goes through the airlock into the station. The game is saved and loaded, the
ship leaves, and the two fight an enemy ship. Both players see only what the host
sent them. Every snapshot that their computers rebuild has to be the same as the
host's world. The clients of this check do not predict anything, so it does not
measure corrections. The check has no picture either.

A record is saved and sent as a 64 bit number that is made from its ID. Two
records whose IDs give the same number are refused when the game loads.

## What is not built yet

- Shields, armour classes, power and heat, turrets that turn, missiles, sensors, and
  repairs.
- Events of damage for scripts and mods.
- Orders for AI pilots, squads, and companions in seats.
- Lag compensation for the guns of vehicles. A shot hits where the target is on the
  host.
- Walking through a ship in the game. The simulation has it, but the game draws only
  one cell with ships in it.
- The camera names of the records. The distance of the camera comes from the
  size of the hull.
- Hands and feet that hold on to the vehicle (`ik`), and the animations of
  entering and leaving.
- Models for wheels, walkers, rails and riding creatures.
- The disconnect policies. The field `on_disconnect` is read and checked, but nothing
  follows it yet.
