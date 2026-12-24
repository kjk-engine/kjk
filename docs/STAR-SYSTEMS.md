# Star systems

A star system is a set of records, like the records of a vehicle. One record is the
system. Each star, planet, moon and station is a record of its own, and so is every
place where a player can land. kjk comes with one small system, Halvane
(`crates/space_builtin/records/halvane.rec.toml`), and with the planets of KOTOR and
TSL (`crates/space_kotor/records/`). A mod can add a system, add a moon to Dantooine,
or move a station.

The first parts of this page are for people who make mods. The rest, from "The
crates" on, is for people who work on kjk.

## What the records do now

- KOTOR's galaxy map can offer an area on a planet of a mod. The host of the game
  goes there as to any other planet.
- The space stage (`kjk play --stage space`) paints its sky from the records. The
  suns, planets and moons are where they are around the waystation.
- Ships fly fast from one planet to another, and they jump to other star systems. This
  works only in a session whose host turned on cells in open space
  (`Universe::set_space_lives`). The game does not do that yet, so a player cannot
  try it out so far. The checks of kjk fly these ways.
- `kjk mod check` checks every record and names each mistake.

"What is not built yet" at the end of this page says what is missing.

## Adding a planet to the galaxy map

This command makes a small mod with a planet that the galaxy map offers.

```sh
kjk mod new my_planet_mod --template planet --game k1
```

The planet needs an area where the party arrives. The template uses an area of the
game, so the mod works at once. To give the planet an area of its own, make a new map
in kjk Studio and save it into the mod. Then change two fields of the site.

```toml
[[records]]
record = "my_planet_mod:site/landing"
[records.fields]
kind = "map"
module = "my_map"
waypoint = "wp_landing"

[records.fields.galaxy_map]
at = [0.3, 0.75]
description = "A quiet harbour on a cold sea."
```

`at` is where the middle of the button is on the map. The first number goes from the
left edge at 0 to the right edge at 1. The second number goes from the top edge at 0
to the bottom edge at 1.

A site is on the map from the start of the game. Three fields of `galaxy_map` change
that.

| Field | What it does |
|---|---|
| `needs_global` | The name of a global variable of the game's scripts. The map offers the site only when the variable is true, or a number other than 0. A script of the mod can set the variable when the party learns of the planet. |
| `script` | The name of a script. It runs when the host chooses the site, and the area is not loaded. The script then decides what happens. |
| `movies` | The names of the movies that play before the area is loaded. A site with a script cannot have movies here, because the script plays them. |

The party comes along as it does through a door. The area in which the party already
is is not on the map. The game's own scripts keep their current planet, because a site
has no row in `planetary.2da`. `GetSelectedPlanet` returns -1 after a trip to a site.
On the Ebon Hawk the map then still opens on the planet where the party was before.

## The kinds of records

A record's ID is `<owner>:<kind>/<name>`. The owner is the ID of the mod. A file with
such records is in the folder `records` of the mod, its name ends with `.rec.toml`,
and it starts with `schema = 1`. `kjk mod schemas <folder>` writes a file that lets a
text editor show the fields of every kind.

| Kind | What it is |
|---|---|
| `galaxy` | A galaxy. It can name a generator that fills it with systems. |
| `system` | A star system. It lists its stars and its place in the galaxy. |
| `body` | A star, a planet, a moon, a belt or a ring. Belts and rings are only drawn. |
| `station` | A space station. It can name the vehicle that it is in space. |
| `site` | An area where the party can arrive. |
| `lane` | A way between two systems. |
| `travel` | How ships travel in a galaxy. |
| `port` | A docking port of a station that leads to an area. |
| `poi` | A point of interest, such as a wreck. |
| `look` | The colours, the air, the clouds and the light of a body, or the sky of a system. |

### Where things are

- A place goes around its `parent`. A star that a system lists needs no parent.
- `orbit` is a circle around the parent. `radius_km` is its size and `period_days`
  is how long one round takes. A place without an orbit stays at `at_km`.
- Distances are in kilometres. A place can be up to 9,000,000,000 km from the middle
  of its system, which is about 60 times the distance from the Earth to the Sun.
- `space_radius_km` says how close a ship has to be to move along with the place.
- A place in a galaxy (`galaxy_km`) is in kilometres too. One light year is
  9,460,730,472,581 km.

### Changing a record of someone else

A mod writes the ID of the other record and only the fields that change. This moves
kjk's waystation farther out.

```toml
schema = 1

[[records]]
record = "kjk.space:station/halvane_waystation"
[records.fields.orbit]
radius_km = 18_000
```

When two mods change the same field, the mod that is loaded later decides, and the
list of conflicts names both.

A new record can name a planet of the game as its `parent`. The IDs of the games'
planets are in `crates/space_kotor/records/k1.rec.toml` and `tsl.rec.toml`. A site
with `galaxy_map` on such a planet gives the galaxy map a second place to go to there.

## How ships travel

A ship has two ways to travel far.

- A **fast flight** goes through one star system. The pilot chooses a planet, a moon, a
  star or a station, and the ship flies there by itself. Without a choice it flies to
  where its nose points. The ship is slower the closer it is to something, so it does not
  fly past its goal. It returns to its usual speed when it is close.
- A **jump** goes to another star system. The ship needs a part with `jump_drive`, such as
  `kjk.vehicles:part/hyperdrive`. It cannot begin a jump close to a planet, a moon, a star
  or a station.

Both begin with a charge of a few seconds. During that time the ship flies as usual, and
others can shoot at it. The charge ends early when the ship docks, when it is out of
action, or when its drive breaks. The ships of its squad come along when they are within
10 km. The crew can walk around in the ship all the time, and it can repair parts.

The seats with the channel `flight` or `helm` give these orders. The console has the
command `travel`. `travel cruise dantooine` flies to Dantooine, `travel jump tatooine`
jumps to Tatooine, and `travel stop` ends a fast flight or a charge. Nobody can stop a
jump.

### Landing and taking off

A ship can fly down to an area of a planet or of a station when it is close to it. The
usual rules allow this within 100 km of the surface, or within a quarter of the planet's
radius when that is more. The ship prepares for 2 seconds, leaves space, and stands on a
landing place of the area. The crew stays in the ship all the time. The other ships of a
squad stay in space, because each ship needs a landing place of its own.

A ship waits above the area until the area is loaded and a landing place is free. So a
ship that stands on the only landing place keeps others from landing.

A ship that stands in such an area can take off from any spot there. It prepares for 4
seconds and comes out above the planet, on the side of its star.

The console has `travel land dantooine_courtyard` and `travel launch` for this.

A ship with a ramp lets it down when it stands still on the ground, and everybody can walk
in and out. The ramp goes up when the ship prepares to take off. Whoever is outside then
stays in the area. `docs/VEHICLES.md` describes the ramps.

The landing places belong to the record of the area.

```toml
[[records]]
record = "my_planet_mod:site/landing"
[records.fields]
module = "my_map"
least_ms = 3000
landings = [
    { at = [10, 20, 0], facing_deg = 90 },
    { at = [60, 20, 0], facing_deg = 90 },
]
```

| Field | Meaning |
|---|---|
| `at` | The ground under the middle of the ship, in metres of the area. A ship is put higher when the ground around it is higher. |
| `facing_deg` | Where the nose points, in degrees to the left of the area's X axis. |
| `least_ms` | How long the way down or up takes at least, in milliseconds. |

A site without `landings` cannot be reached with a ship. Of the areas of the games, only the
courtyard on Dantooine in KOTOR has a landing place so far.

### Rules for travel

A record of the kind `travel` has the numbers. Every galaxy uses
`kjk.space:travel/hyperdrive` unless its field `travel` names another record. This record
makes a small galaxy in which jumps take long and need lanes.

```toml
schema = 1

[[records]]
record = "my_mod:galaxy/rim"
[records.fields]
name = "The Rim"
travel = "my_mod:travel/slow"

[[records]]
record = "my_mod:travel/slow"
[records.fields]
model = "hyperdrive"
light_years_per_s = 5
most_s = 600
lanes_only = 1
```

| Field | Usual value | Meaning |
|---|---|---|
| `charge_s` | 6 | How long the drive charges before a jump, in seconds. |
| `light_years_per_s` | 600 | How far a ship comes in a second of its jump. |
| `least_s`, `most_s` | 15, 90 | How long a jump takes at least and at most, in seconds. |
| `range_light_years` | 0 | How far a ship can jump. With 0 it can jump to every system. |
| `well_radii` | 0.5 | How far from the surface of a body a jump can begin, in radii of the body. |
| `well_km` | 5 | How far from every body and every station a jump can begin at least, in kilometres. |
| `lanes_only` | 0 | With 1 a ship can jump only along lanes. |
| `gate_km` | 50 | How close a ship has to be to a gate to jump through it, in kilometres. |
| `stages` | 3 | How often something can pull a ship out of its jump. |
| `danger_thousandths` | 0 | How likely that is each time, in thousandths. The danger of the lane is added to it. |
| `cruise_charge_s` | 4 | How long the engines charge before a fast flight, in seconds. |
| `cruise_most_km_s` | 30,000,000 | The top speed of a fast flight, in kilometres per second. |
| `cruise_least_m_s` | 1,000 | A ship that would be slower than this returns to its usual speed. The number is in metres per second. |
| `cruise_share_per_s` | 0.3 | The share of the way to the nearest surface that a ship flies in a second. |
| `cruise_settle_s` | 1 | How long a ship takes to get close to another speed, in seconds. |
| `land_km`, `land_radii` | 100, 0.25 | How close to a surface or to a station a ship has to be before it can land there. The first number is in kilometres and the second one in radii of the body. The larger distance counts. |
| `land_charge_s` | 2 | How long a ship prepares before it flies down, in seconds. |
| `launch_charge_s` | 4 | How long a ship prepares before it takes off, in seconds. |
| `arrive_km`, `arrive_radii` | 15, 0.1 | How far from a surface a ship comes out. The first number is in kilometres and the second one in radii of the body. The larger distance counts. |

A `jump_drive` of 1.5 makes every jump take 1.5 times as long, within `least_s` and
`most_s`. A damaged drive takes longer, up to twice as long.

### Lanes and ambushes

A record of the kind `lane` joins two systems. It counts for a ship that jumps from one of
them to the other.

```toml
[[records]]
record = "my_mod:lane/pirate_run"
[records.fields]
from = "kjk.space:system/dantooine"
to = "kjk.space:system/tatooine"
danger_thousandths = 200
ambush = "my_mod:encounter/pirates"

[[records]]
record = "my_mod:encounter/pirates"
[records.fields.groups.first]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 2
```

| Field | Meaning |
|---|---|
| `from`, `to` | A system, or a body or a station in it. |
| `one_way` | With `true` the lane leads only from `from` to `to`. |
| `kind` | A lane of the kind `gate` begins at the body or the station that `from` names. A ship has to fly there first. |
| `time_s` | How long the jump takes. Without this field the travel rules say it. |
| `danger_thousandths` | How likely it is at each stage that something pulls the ship out, in thousandths. |
| `ambush` | The fight that waits then: a record of the kind `encounter` without `ship` and without `replaces`. Its groups come around the ship ([`VEHICLES.md`](VEHICLES.md)). |

A ship that was pulled out is between the two systems. It can fight there, and it can
charge its drive again and jump on.

## Galaxies that a generator fills

A `galaxy` record can name a generator. The generator writes the systems of one
sector at a time from the galaxy's `seed`. A sector is a cube with sides of 100 light
years. The same seed always gives the same systems, on every computer. Records that a
person wrote and records of a generator can be mixed.

A generator has a version. A better version of a generator would change a galaxy that
someone already plays in. kjk therefore keeps every version that a release had, and
the record's `generator_version` names the one to use.

A game remembers the generator, the version and the seed of each galaxy that it began
with, and its save has them too. They win over the record. When a mod asks for a newer
version later, old saves keep their galaxy and new games get the new one.

kjk has one generator, `kjk.space:frontier`. No galaxy of kjk uses it yet. A program
that is built on kjk can add its own (`space_api::SystemGenerator`).

## The crates

| Crate | What it has |
|---|---|
| `space_api` | The typed records (`records`), the checked catalogue (`UniverseCatalog`), the places and speeds of orbits (`Orbit`, `Spin`), the trait and the registry of generators, and those of travel rules (`TravelRules`). |
| `space_core` | The usual travel rules (`Hyperdrive`). |
| `space_builtin` | The records of Halvane and of the usual travel rules, the generator `kjk.space:frontier`, and the registration with `EngineBuilder`. |
| `space_kotor` | The records of the planets, moons, stations and areas of KOTOR and TSL. |

None of the four depends on `sim`. `Level::with_universe` gives a level its catalogue.
`crates/sim/src/script/sites.rs` decides which sites the galaxy map offers and takes
the party there. `crates/ui/src/screens/galaxy_map.rs` makes the buttons.
`crates/game/src/space_sky.rs` paints the sky.

The checks are the groups `star systems` and `planets of the games` of `kjk sim
probes`. The second one needs the installed games, because it compares the records with
`planetary.2da` and with the areas. The galaxy map has the check `galaxy_map_site_of_a_mod` in `kjk gui probes`.

### Numbers

- `UniverseCatalog::place_mm` returns whole millimetres from the middle of the
  system. It uses 64 bit numbers and the sine and cosine of `collision::libm`, so
  every platform gets the same place.
- Whole rounds are taken off the time as an integer first. A planet is therefore at
  the same place after a million rounds.
- A record's ID gets a number (`InternId`). The catalogue refuses two IDs with the
  same number.

### Travelling ships in the simulation

`crates/sim/src/universe_travel.rs` moves the ships.

- The coordinates of the universe are divided into zones, which are cubes with sides of 40
  million kilometres. The middle of a zone is a body, a station, a fixed place in a system
  or a place between the stars (`Origin`). A cell near Dantooine is measured from the zone
  of Dantooine, and it moves along with the planet. So two cells are close to each other
  only when they are close to each other in the galaxy. The code that lets cells meet and
  part knows nothing of planets.
- A host puts its first cells into a zone with `Universe::space_zone`. It says with
  `Universe::set_home_in_space` where the root of the universe is.
- A ship on its way has the component `Travel`. It has a cell for itself, its crew and its
  squad, and it rests in there. That cell is nowhere until the ship arrives.
- When something else is in the ship's cell, the universe makes the cell for the journey as
  soon as the charge begins (a berth). The clients of the players on board have the time of
  the charge to load it. The ship then waits for them for at most 4 seconds.
- `crates/sim/src/universe_landing.rs` moves ships between space and an area. A ship that
  lands rests in its cell until the area is an active cell (`Universe::wanted_sites` tells
  the host which areas are needed), the clients have it, and a landing place is free. Then
  the ship's cell is moved over that place, and the ship crosses into the area with
  everybody on board. A ship that takes off gets a cell of open space with the vehicles and
  the star systems of the area.
- Only the host asks the travel rules. The random numbers of a jump come from the seed of
  the universe, the number of the ship and the time. A replay gets the same ones.
- `Universe::interrupt_travel` ends the journey of a ship in the next tick, whatever the
  travel rules say. A charge stops, a fast flight ends where the ship is, and a ship in a
  jump comes out between the stars. A ship that is landing or taking off cannot be stopped.
- `Universe::last_travels` says what happened to travelling ships in the last tick.

The checks are the group `travel` of `kjk sim probes`.

### A trip from the galaxy map

1. A script calls `ShowGalaxyMap`. The host works out which sites are open and sends
   their numbers with the planets (`Screen::GalaxyMap`).
2. Every player sees the map. Only the host can choose.
3. The host's choice is `Action::TravelTo`. The host checks again whether the site is
   open.
4. The movies are shown, and the area is loaded as `StartNewModule` loads one. A site
   with a script runs the script instead.

## What is not built yet

- Fast flights and jumps in the game itself. The simulation has them, but the game does
  not have cells in open space yet.
- Landing places in most areas of the games, and buttons for landing and taking off.
- `port` and `poi` are read and checked, but nothing uses them in play.
- Other ships that travel on their own.
- A server with a universe for each planet. The simulation can move a ship from one universe
  to another (`docs/NET.md`), but no host does it yet.
- A galaxy map that shows the games' own planets from their records. It still takes
  them from `planetary.2da`.
- Records of the Ebon Hawk and of the large ships of the two games.
- The transition `masked`. It is loaded like `loading`. `seamless` is refused.
- Visiting a system that a generator made. A save can hold the sectors that somebody
  was in, but no player can get into one yet.
- Belts and rings in the sky.
- A sky that moves. The space stage shows the sky of one moment.
