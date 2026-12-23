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
- `kjk mod check` checks every record and names each mistake.

Ships cannot fly from one planet to another yet. "What is not built yet" at the end
of this page has the full list.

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
| `space_api` | The typed records (`records`), the checked catalogue (`UniverseCatalog`), the places and speeds of orbits (`Orbit`, `Spin`), and the trait and the registry of generators. |
| `space_builtin` | The records of Halvane, the generator `kjk.space:frontier`, and the registration with `EngineBuilder`. |
| `space_kotor` | The records of the planets, moons, stations and areas of KOTOR and TSL. |

None of the three depends on `sim`. `Level::with_universe` gives a level its catalogue.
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

### A trip from the galaxy map

1. A script calls `ShowGalaxyMap`. The host works out which sites are open and sends
   their numbers with the planets (`Screen::GalaxyMap`).
2. Every player sees the map. Only the host can choose.
3. The host's choice is `Action::TravelTo`. The host checks again whether the site is
   open.
4. The movies are shown, and the area is loaded as `StartNewModule` loads one. A site
   with a script runs the script instead.

## What is not built yet

- Flying between planets, cruise, jumps, landing with a ship, and lanes that a ship
  can use. `lane`, `port` and `poi` are read and checked, but nothing uses them in
  play.
- A galaxy map that shows the games' own planets from their records. It still takes
  them from `planetary.2da`.
- Records of the Ebon Hawk and of the large ships of the two games.
- The transition `masked`. It is loaded like `loading`. `seamless` is refused.
- Visiting a system that a generator made. A save can hold the sectors that somebody
  was in, but no player can get into one yet.
- Belts and rings in the sky.
- A sky that moves. The space stage shows the sky of one moment.
