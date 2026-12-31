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
  (`Universe::set_space_lives`). The space stage has such a host (`docs/VEHICLES.md`,
  "Travel to other places"). A campaign has one when a mod turns flights on. The section
  "Flights in a campaign" describes this.
- The galaxy map of the games shows the name, the picture and the model that a mod sets for
  one of the games' own planets.
- In open space the suns, planets and moons move smoothly over the sky, and they grow while
  a ship flies to them. Planets have a day side and a night side, air with a blue or a coloured edge,
  clouds that move, and rings. A star system can have belts of rocks.
- The landing ports on planets and moons have day and night (`docs/SERVER.md`, "The world").
- A generator makes up star systems around Halvane. A ship can jump to them as to any
  other star system.
- Three freighters fly goods between the two planets of Halvane that have a market, Halvane Prime and
  Cinder. The waystation has no market, and a mod can bring one for it.
- Citadel Station, the mine of Peragus, Yavin Station and the Star Forge have a hull in space. A
  ship can dock at them, and the port leads into an area of the game ("Ports that lead into an
  area"). Shots damage the stations, and Citadel Station has turrets ("Stations that fight").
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

A site is on the map from the start of the game. The table `galaxy_map` needs only the field
`at`. It has four more fields.

| Field | What it does |
|---|---|
| `description` | The text that the map shows under the name. |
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
| `body` | A star, a planet, a moon, a belt or a ring. Belts and rings are only drawn ("Belts and rings"). |
| `station` | A space station. It can name the vehicle that it is in space. |
| `site` | An area where the party can arrive. |
| `lane` | A way between two systems. |
| `travel` | How ships travel in a galaxy. |
| `port` | A docking port of a station that leads to an area. |
| `poi` | A point of interest, such as a wreck. Ships can wait or fight there, and objects such as cargo capsules can drift there. |
| `good` | Something that markets sell and that ships carry. |
| `market` | What a body or a station buys and sells. |
| `economy` | How the markets of a galaxy make their prices. |
| `traffic` | Ships that fly between places on their own. |
| `look` | The colours, the air, the clouds and the light of a body, or the sky of a system. |

### Where things are

- A place goes around its `parent`. A star that a system lists needs no parent.
- `orbit` is a circle around the parent. `radius_km` is its size and `period_days`
  is how long one round takes. A place without an orbit stays at `at_km`. A place cannot
  have both.
- Distances are in kilometres. A place can be up to 9,000,000,000 km from the middle
  of its system, which is about 60 times the distance from the Earth to the Sun.
- `space_radius_km` says how close a ship has to be to move along with the place.
- A place in a galaxy (`galaxy_km`) is in kilometres too. One light year is
  9,460,730,472,581 km.

A `system` needs the fields `name`, `galaxy_km` and `stars`.

| Field of a `system` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `galaxy_km` | Where the system is in its galaxy, as three whole numbers in kilometres. |
| `stars` | The bodies of the kind `star` that the system has. It needs at least one, and the first one lights the system. A star can be in only one system. |
| `galaxy` | The galaxy that the system is in. |
| `look` | The sky of the system. |

A `body` needs the fields `name`, `kind` and `radius_km`. Every body but a star that a system lists
needs `parent` too.

| Field of a `body` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `kind` | `star`, `planet`, `moon`, `belt` or `ring`. |
| `radius_km` | How far the surface is from the middle, in kilometres. "Belts and rings" says what it is for these two kinds. |
| `parent` | The body that it goes around. It cannot be a belt or a ring. |
| `orbit` | The circle around the parent. The table below has its fields. |
| `at_km` | Where a body without an orbit is, as three numbers in kilometres from the middle of its parent. It is `[0, 0, 0]` without this field. |
| `spin` | How the body turns around itself. The table below has its fields. A body without this field does not turn. |
| `space_radius_km` | A ship within this distance of the middle of the body moves along with it, in kilometres. It is 0 without this field, and then no ship does this. |
| `width_km` | How wide a belt or a ring is, in kilometres. |
| `sites` | The areas on the body. A site can be in the list of only one place. A belt and a ring have none. |
| `map_rows` | The rows of `planetary.2da` that the body has ("The games' own planets on the galaxy map"). |
| `look` | How the body looks. |

A `station` needs the fields `name` and `parent`. Its fields `orbit`, `at_km`, `sites` and `map_rows`
are those of a body.

| Field of a `station` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `parent` | The body that the station goes around. |
| `vehicle` | The record of the vehicle that the station is in space. Nobody can see or reach a station without this field in space. |
| `first_ship` | The record of the vehicle that waits beside the landing pad when players begin a game at this station (`kjk play --stage space`). A courier waits there without this field. |
| `faction` | The faction that the crew of the station fights for. It is the number of a row in the game's table of factions (`repute.2da`). The guns of a station without this field fire at nobody. See "Stations that fight". |
| `space_radius_km` | A ship within this distance moves along with the station, in kilometres. It is 100 without this field. |
| `turn_deg` | How the station is turned, as yaw, pitch and roll in degrees. |

An `orbit` needs the field `radius_km`. All of its other numbers are 0 when they are left out.

| Field of an `orbit` | Meaning |
|---|---|
| `radius_km` | How far the place is from the middle of its parent, in kilometres. |
| `period_days` | How long one round takes, in days of 24 hours. With 0 the place stands still on its orbit. |
| `phase_deg` | Where on the circle the place starts, in degrees. |
| `tilt_deg` | How far the circle leans out of the plane of the system, in degrees. |
| `node_deg` | The direction around which the circle leans, in degrees from the X axis. |

No field of a `spin` is required.

| Field of a `spin` | Meaning |
|---|---|
| `period_h` | How long one turn takes, in hours. With 0 the body does not turn. |
| `tilt_deg` | How far the axis leans, in degrees. |
| `phase_deg` | How far the body has turned at the start, in degrees. |

### Stations that fight

A station can have guns, shields, a reactor and other parts. It uses the same record as a ship, which
is a record of the kind `vehicle` ([`VEHICLES.md`](VEHICLES.md)). It has no handling record, so
nothing moves it.

- Its parts are in `hardpoints` and `loadout`, as in a ship. A shot that hits the box of a part
  damages the part.
- Its turrets need a seat with the field `crew`, because nobody else fires them. A crew member
  without a body then does. Give the seat `locked = true`, so that no player can sit down in it.
- The record of the station names the side of the crew in the field `faction`. The turrets fire at
  every ship of a faction that is hostile to it.
- A seat with the channel `repair` and the field `crew_skill` has a crew member who repairs the
  broken parts. Nobody repairs the hull.

A station of a mod can be destroyed when its record has `hull_points` and does not have
`least_hull_points`. AI pilots attack it when their faction is hostile to it. A station without hull
points left is out of action. With `breaks_up_ms` it breaks up after that time, and it never comes
back in this game. A station with rooms (`inside`) does not break up.

The four stations of the games have shield generators and a reactor, and shots damage their hulls. The
story needs these places. Their records therefore have `least_hull_points`, so a hull never has less
than a quarter of its points, and nothing puts the station out of action. They also have
`spared = true`. AI pilots do not attack them, because such a fight would never end.

| Station | Hull points | Lowest number | Points of each shield | Turrets |
|---|---|---|---|---|
| Citadel Station | 400,000 | 100,000 | 5,000 | 4 defence laser turrets, two above and two below |
| The mine of Peragus | 200,000 | 50,000 | 2,500 | none |
| Yavin Station | 60,000 | 15,000 | 2,500 | none |
| The Star Forge | 2,000,000 | 500,000 | 7,500 | none |

Only Citadel Station has turrets. The security force of Telos guards it, and its turrets fire at
raiders. A defence laser reaches 3 km. Its shots fly at 2,500 m/s, because small ships fly out of the
way of the shots of a heavy laser. A ship of a mod for KOTOR 2 can have the same turret, which is the
part `kjk.space:part/defence_laser_turret`. The mine of Peragus and the trading post at Yavin have no
soldiers. The fleet of the Sith guards the Star Forge. Turrets there would also fire at the Ebon Hawk
when the story brings the party to the Star Forge.

### Belts and rings

A belt is a body with the kind `belt`, and its parent is a star. A ring is a body with the kind `ring`,
and its parent is a planet or a moon. kjk draws one ring for each of them. Ships fly through belts and
rings without a hit, because kjk only draws them.

- `radius_km` is the distance from the middle of the parent to the middle of the rocks.
- `width_km` is how wide the belt or the ring is, from its inner edge to its outer one. Without this
  field it is 40% of the radius.
- `spin` turns the rocks, and its `tilt_deg` tilts them. A ring without a `spin` lies over the equator of
  its planet.
- `color` of the look is the colour of the rocks.

This record adds a ring to kjk's moon Orsk.

```toml
schema = 1

[[records]]
record = "my.mod:look/orsk_ring"
[records.fields]
color = [0.62, 0.60, 0.66]

[[records]]
record = "my.mod:body/orsk_ring"
[records.fields]
name = "Ring of Orsk"
kind = "ring"
parent = "kjk.space:body/orsk"
radius_km = 7_000
width_km = 2_500
look = "my.mod:look/orsk_ring"
```

### How a body looks from space

A record of the kind `look` describes a body or the sky of a system. None of its fields is required.
Each colour is a list of red, green and blue, from 0 to 1. A planet or a moon without a `look` is
grey rock.

| Field of a `look` | Without the field | Meaning |
|---|---|---|
| `color` | `[1, 1, 1]` | The colour of the surface, of the rocks, or of the light of a star. |
| `second_color` | `[1, 1, 1]` | A second colour of the surface. A planet with a radius of more than 20,000 km has bands of both colours. The continents of a smaller one have this colour. |
| `light` | 1 | How strong the light of a star is. With 1 a planet that people live on is as bright as the Earth. |
| `air_color` | `[0, 0, 0]` | The colour of the air. |
| `air_km` | 0 | How high the air reaches above the surface, in kilometres. With 0 the body has no air and no clouds. |
| `haze_color` | `[0, 0, 0]` | The colour of the clouds of gas between the stars, in the sky of a system. |
| `stars` | 4,000 | How many stars the sky of a system has. The most is 20,000. |
| `model`, `icon` | none | The model and the picture that the galaxy map of the games shows for the body. They count only when the body has `map_rows`. |
| `texture` | none | The record can have this field, but kjk does not use it yet. |

`kjk play --stage sky:grand_ammar` shows a body without a flight. The name behind the colon is the ID of
the record of the body, or the last part of it. The body is over the horizon, and a free camera that looks
at it is `camera 11 11 6 90 15 60`.

- `sky:grand_ammar@6` shows it from a distance of 6 radii from its middle. Without the number it is 4.
- `sky:grand_ammar@6@120` moves the viewer 120 degrees around the body, away from the middle of its day
  side. With 0 the whole day side is seen, and with 180 the whole night side. Without the number it is 55.

This command saves a picture and ends.

```
kjk play --stage sky:grand_ammar@5 --headless --cmds "wait 5s; camera 11 11 6 90 15 60; screenshot ring; quit"
```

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
with `galaxy_map` on such a planet adds a second place on the galaxy map there.

## How ships travel

A ship has two ways to travel far.

- A **fast flight** goes through one star system. The pilot chooses a planet, a moon, a
  star or a station, and the ship flies there by itself. Without a choice it flies to
  where its nose points. While the ship flies to a goal, the player's view turns along with
  it. The pilot can steer by hand on the way. When the pilot lets go of the controls, the
  ship turns to its goal again. While the ship still flies past its goal on one side, its
  nose points as far to the other side, so the ship arrives with its nose pointing to its
  goal. It steers around planets, moons and stars along its course, keeping at least the
  factor in the rule `space.travel.clears_radii` times the body's radius away from the
  middle. The ship is slower the closer it is to something, so it does not
  fly past its goal. It returns to its usual speed when it is close. On its way the ship
  moves along with the planet or the station that is nearest to it, because these go
  around their star at many kilometres per second.
- A **jump** goes to another star system. The ship needs a part with `jump_drive`, such as
  `kjk.vehicles:part/hyperdrive`. Only a jump through a gate needs no such part. A ship cannot
  begin a jump close to a planet, a moon, a star or a station. Streaks of light fly past the ship during the jump. The crew also sees them
  through the windows of the ship's room.

Both begin with a charge of a few seconds. During that time the ship flies as usual, and
others can shoot at it. The charge ends early when the ship docks, when it is out of
action, or when its drive breaks. The ships of its squad come along when they are close
enough. The rule `space.cells.merge_m` of `data/rules/space.toml` says how close. The crew can
walk around in the ship all the time, and it can repair parts.

Mods can send ships on journeys too, and they hear when a journey begins and ends. The rules
are the same for them. `docs/modding-sdk/tier2-spec.md` has the function `start_travel` in its
section "Vehicles" and the events of journeys in its section "Events". The function `read_ship`
in the same section tells a mod in which star system and near which planet a ship is.

The seats with the channel `flight` or `helm` give these orders. The console has the
command `voyage`. `voyage cruise dantooine` flies to Dantooine, `voyage jump tatooine`
jumps to Tatooine, and `voyage stop` ends a fast flight or a charge. Nobody can stop a
jump.

### Flights in a campaign

KOTOR and KOTOR 2 have one area at a time. When the party goes to another area, the game
stops, loads that area and goes on there. A campaign in which ships fly needs more than one
area at a time. A mod turns this on in its `mod.toml`.

```toml
[space]
flight = true
```

The repository has two finished mods with this line, because a mod belongs to one game.
`samples/mods/free-flight-k1` is for KOTOR, and `samples/mods/free-flight-tsl` is for KOTOR 2. To
play with flights, open **Mods** in the kjk launcher, click **Add** and choose the folder for your
game. The command `kjk mod add samples/mods/free-flight-k1` does the same. The mod works with a new
game and with saves from before.

Without this line in any mod, both games play as they always did. Two session rules also give
a campaign several areas at a time, but no flights. They are `guests = "character"` and a
`new_module` that does not move everybody (`docs/modding-sdk/campaign.md`).

With it the game keeps running while it loads another area. These are the differences.

- A ship can leave its area, fly to another planet and land there. The story goes on in the
  area where it landed.
- An area runs as long as a player is in it, or a ship on its way down needs it. When nobody
  needs it any more, the game stores it as it is. When somebody comes back, everything is as
  it was left.
- When players go to another area through a door or because a script says so, they stand still
  until all of their computers have loaded it. The rule `space.cells.area_wait_ms` says how long
  they wait at most. The time stands still in an area whose players all wait. The game goes on in
  all other areas.
- The session rule `new_module` says who goes to the other area. It can be all players, the
  players in the same area as the caller, or only the group of the caller. The caller is the
  player who went through the door, or the player for whom the script ran.

The Ebon Hawk, the Leviathan, the Harbinger and the Ravager are ships in such a campaign, and their
insides are the areas of the games. While somebody is aboard, the area flies with the ship. The
people in it walk about, talk and trade as always. [`VEHICLES.md`](VEHICLES.md) describes this in
"An area as the inside of a ship". The Ebon Hawk is there as soon as the party has it in the story,
and it is docked on the planet where the story has it ("The ships of the story" below). The other
three come only when a mod or the console command `vehicle` calls them.

The game saves such a campaign like any other. The save has the area of the player's character
in the same form as every other save. The file `universe.kjku` beside it has all other areas,
the ships and open space. If the game cannot use this file, it goes on from the one area and
says so. This happens when the file is damaged, or when the save was made with other records.

The player can also save while the ship is in space, or from inside of the ship. The list of
saves then shows the name of the planet nearby, such as "Dantooine - Space". Far away from every
planet it shows the name of the star system.

The game also makes autosaves in a flight. It makes one at each of these moments.

- The ship has taken off and is in space.
- The ship has arrived in another star system.
- The ship has arrived at another planet or station after a fast flight.
- The ship has docked at a station or at another ship.
- The ship has landed, and the player is still in the same area as before the flight or in a ship.
  A player who comes into another area gets the autosave of that area, as always.

No autosave is made during a jump, while the ship takes off or lands, or in a fight. A fight means
here that another ship attacks the player's ship or a ship that fights for the party, or that one
of these ships attacks somebody. The autosave is then made as soon as this is over. The player can
still save by hand. The session rule `save_every_min` works in space too. A player who turns the
option "Autosave" off gets no autosave in a flight either.

When the player loads a save that was made in a flight, the ship is at the same place with the same
speed, and everybody in it is where they were. The camera looks in the same direction as before. A
ship that does not fly by itself then slows down as always, until the pilot presses the key W.

A save that was made in space needs the mod that turns flights on. Without such a mod the game does
not load it. The message says that the save was made in space and that the mod has to be turned on
in the profile. The save itself does not change, so it loads again when the mod is back.

Several players can play such a campaign together. The host starts it in the co-op lobby or with
`kjk host`, as any other game. When the player on the first seat leaves for good, the player who
hosts takes that seat, because the first seat plays the main character.

### Landing and taking off

A ship can fly down to an area of a planet or of a station when it is close to it. The
usual rules allow this within 100 km of the surface, or within a quarter of the planet's
radius when that is more. The ship prepares for 2 seconds, leaves space, and stands on a
landing place of the area. The crew stays in the ship all the time. The other ships of a
squad stay in space, because each ship needs a landing place of its own.

A ship waits above the area until the area is loaded and a landing place is free. So a
ship that stands on the only landing place keeps others from landing. The players on board read
that there is no free place. When the area cannot be loaded, they read that. The
pilot can then stop the landing with the keys for a flight or with `voyage stop` in the console.
The ship comes out above the planet, on the side of its star, like a ship that took off there. A
landing cannot be stopped before the ship has arrived above the area.

A ship that stands in such an area can take off from any spot there. It prepares for 4
seconds and comes out above the planet, on the side of its star.

The console has `voyage land dantooine_courtyard` and `voyage launch` for this.

A ship with a ramp lets it down when it stands still on the ground, and everybody can walk
in and out. The ramp goes up when the ship prepares to take off. Whoever is outside then
stays in the area. `docs/VEHICLES.md` describes the ramps.

The landing places belong to the record of the area. Only the field `module` is required in a record
of the kind `site`.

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

| Field of a `site` | Meaning |
|---|---|
| `module` | The name of the area. It has at most 16 letters for a module of the game and at most 12 for a map. |
| `kind` | `module` for a module of the game or of a mod, and `map` for a map of kjk Studio. It is `module` without this field. |
| `name` | The name that the player reads. A site without it shows the name of its body or its station. |
| `waypoint` | The tag of the waypoint where the party arrives from the galaxy map. Without it the party arrives where the area begins. |
| `landings` | The landing places, at most 256. Each of them needs the field `at`. |
| `at` | A field of a landing place. It is the ground under the middle of the ship, in metres of the area. Each of the three numbers is at most 100,000. A ship is put higher when the ground around it is higher. |
| `facing_deg` | A field of a landing place. It says where the nose points, in degrees to the left of the area's X axis. It is 0 without this field. |
| `least_ms` | How long the way down or up takes at least, in milliseconds. It is 0 without this field. |
| `transition` | What the crew sees on the way. `loading` shows the loading screen of the area, and it is the default. `masked` shows the planet coming closer. |
| `copy` | A short name of 1 to 32 letters, digits and underscores. A site with it has the area `module` for itself. Several sites can use the files of one area in this way, and what happens in one of them does not change the others. |
| `at_deg` | Where the site is on the body, as its latitude and its longitude in degrees. The landing ports of a server use it for the time of day. It is `[0, 0]` without this field. |
| `story_ships` | The ships that the story has at the site ("The ships of the story"). |
| `port_stays_open` | With `true` the port of a station into this site stays open while the ships of the story are somewhere else ("Ports that lead into an area"). It is `false` without this field. |
| `galaxy_map` | How the galaxy map offers the site ("Adding a planet to the galaxy map"). |
| `gravity` | How strong the gravity of the area is, from 0.1 to 3. The default is 1, which is the gravity of the KOTOR games. |
| `medium` | What the area is filled with. It is `air` (the default), `vacuum` for a moon without air, or `water` for the bottom of a sea. |

A site without `landings` cannot be reached with a ship.

The gravity counts for everything that falls. Characters jump higher when it is weaker, and
vehicles fall more slowly. A vehicle uses the handling record that it has for the medium in its
field `tuning`. It cannot move in a medium for which it has no record. Characters walk under
water and in a vacuum as they do in air, and they need nothing to breathe. A mod can add rules for
that.

This site is on a moon without air.

```toml
[[records]]
record = "my_planet_mod:site/moon_base"
[records.fields]
module = "my_moon"
gravity = 0.166
medium = "vacuum"
landings = [{ at = [0, 0, 0] }]
```

`gravity` and `medium` also count when nobody flies to the area. They count for every area of the
game that a site names, in every campaign with the mod. When several sites name the same area,
all of them need the same `gravity` and the same `medium`.

With `transition = "masked"` the crew sees the planet come closer, and then the air of the
planet covers the view. The area loads during this time. The way takes as long as `least_ms`
says, so such a site needs a number above 0 there. When the area needs more than 1.5 seconds longer than
that, the crew sees its loading screen. The areas of both games use `masked` with 8 seconds.

These areas of the games have landing places.

| Game | Planet or station | Areas |
|---|---|---|
| KOTOR | Taris | Upper City, Undercity |
| KOTOR | Dantooine | The landing pad at the Jedi Enclave, the courtyard |
| KOTOR | Tatooine | The docking bay, Anchorhead, the Dune Sea |
| KOTOR | Kashyyyk | The Great Walkway |
| KOTOR | Manaan | The docking bay |
| KOTOR | Korriban | The Valley of the Dark Lords |
| KOTOR | The Unknown World | The beach |
| KOTOR 2 | Peragus | The hangar |
| KOTOR 2 | Telos | The Restoration Zone, the polar plateau |
| KOTOR 2 | Citadel Station | The docks |
| KOTOR 2 | Nar Shaddaa | The landing pad |
| KOTOR 2 | Onderon | The spaceport of Iziz, the merchant quarter |
| KOTOR 2 | Dxun | The landing site, the jungle, the Mandalorian ruins |
| KOTOR 2 | Dantooine | The Khoonda plains, the courtyard of the enclave |
| KOTOR 2 | Korriban | The Valley of the Dark Lords |
| KOTOR 2 | Malachor V | The surface |

KOTOR 2 names the planet M4-78 and has no module for it. The galaxy map shows the planet, and a ship
can fly there, but it has no landing place. A mod that adds such a module can add a site for it.

Each landing place is large enough for the courier. The other areas in the
records have no free ground of this size.

### The ships of the story

The party of KOTOR has the Ebon Hawk after Taris, and the party of KOTOR 2 has it once it has left
Peragus. A global variable of the scripts says on which planet the ship is. The record of a site
names this variable.

```toml
[[records]]
record = "kjk.space:site/tatooine_docking_bay"
[records.fields]
story_ships = [{ ship = "kjk.space:vehicle/ebon_hawk", global = "K_CURRENT_PLANET", is = 35 }]
```

All three fields are required.

| Field | Meaning |
|---|---|
| `ship` | The ship. It is a record of the kind `vehicle`. Without this record the site has no such ship, so a project can use the star systems of a game without its ships. |
| `global` | The name of a global variable with a number. |
| `is` | The number that the variable has while the ship is at this site. |

A campaign with flights has the ship as soon as the variable has one of these numbers. A game
without flights does not use the field.

- The ship is docked at the site. The area of the game shows the ship, so the game draws no
  second one and nobody can walk into it.
- The party goes aboard and leaves the ship through the doors of the game, as always. While
  somebody is in the area inside of the ship, this area belongs to the ship. People can then sit
  down in its seats.
- The pilot of the docked ship can take off with the keys for a journey, or with `voyage launch`.
  The pilot sees the planet from close by and not the area.
- The players can fly the ship anywhere. It stays there until the variable gets the number of
  another site, for example because the party chose a planet on the galaxy map. Then the ship is
  docked at that site. A ship in a jump arrives first. When a player sits in a ship that flies, the
  ship goes to the site after the player has left the seat. Other ships that fly fast together with
  it do not go to the site. They stop where they are.
- A ship that lands on the site where the story has it is docked there again. On every other site it
  lands on a landing place.
- A flight does not change the variable, so the scripts of the game do not notice it. The door of
  the Ebon Hawk that leads out of the ship still leads to the planet of the story.
- After the ship has taken off, the area of the game still shows it, because it is a part of the
  area's model.

These sites have the Ebon Hawk.

| Game | Sites |
|---|---|
| KOTOR | The landing pad at the Jedi Enclave, the landing port on Kashyyyk, the docking bays on Manaan and Tatooine, Dreshdae on Korriban, Yavin Station, the first deck of the Star Forge |
| KOTOR 2 | The docks of Citadel Station, the secret academy on Telos, the landing pad on Nar Shaddaa, the landing site on Dxun, the Khoonda plains on Dantooine, the Valley of the Dark Lords on Korriban |

The Ebon Hawk is not docked on the Unknown World and on Malachor V. It has crashed there, and its
inside is another area on the Unknown World.

### Ports that lead into an area

A ship can dock at a station. A record of the kind `port` says which area is behind one of the
dock ports of the station. Whoever leaves the ship through its airlock then comes into this area.

```toml
[[records]]
record = "kjk.space:station/halvane_waystation"
[records.fields]
sites = ["my_mod:site/hall"]

[[records]]
record = "my_mod:site/hall"
[records.fields]
kind = "map"
module = "my_hall"

[[records]]
record = "my_mod:port/front"
[records.fields]
station = "kjk.space:station/halvane_waystation"
hardpoint = "dock_front"
site = "my_mod:site/hall"
door = "wp_airlock"
```

A `port` needs the fields `station` and `hardpoint`.

| Field | Meaning |
|---|---|
| `station` | The station. It needs the field `vehicle`, because only a vehicle has dock ports. |
| `hardpoint` | The name of the dock port in the record of that vehicle. |
| `site` | The area. It has to be in the list `sites` of the station. A port without this field leads to no area. |
| `door` | The tag of a door or a waypoint in the area. The doorway is there, and people come out of it in the direction of the door or the waypoint. Without this field and without `at` it is where the area begins. |
| `at` | The place of the doorway on the floor of the area, in metres. A port has either `door` or `at`. |
| `facing_deg` | The direction in which people come out at `at`, in degrees from -360 to 360. 0 is along the X axis of the area, and 90 is along its Y axis. It is 0 without this field. |

The game loads the area when a ship with a player on board is at the port. The doorway is open as
long as the ship is there. Whoever is in the area when the ship leaves stays there.

A player in the ship sees the area through the open airlock, and a player in the area sees the
rooms of the ship. The area can be much larger than the station. The game draws only the part of it
that is seen through the opening of the port, so it is not seen through the windows of the ship. A
door of two halves is in the opening until the area is loaded.
A player in the ship sees and hears the people of the area through the airlock, and a player in the
area sees and hears those in the ship. The step through the port is no cut in the picture
([`docs/NET.md`](NET.md), "People behind a doorway").

People walk through this doorway in both directions as through the one between two docked ships. A
character comes out as far to the side as it went in. It keeps its speed, and it walks and looks
in the same direction through the doorway. Blaster bolts fly through, and people fight each other
through the doorway. When something low is in the way behind it, a character comes out up to 30 cm
higher. A character who has no room there stays on its own side. A fight near the doorway does not
put anybody into the wall or the closed hatch behind it. A character who walks away from an enemy
gets through the doorway too.

The area needs 90 cm of free space behind the opening. Whoever is in this space is in the ship in the
next step of the simulation. The fastest bolt flies 71 cm in one step, so it does not hit what is
behind the free space.

The area is not at the place of the station in the universe. So the doorway itself says how the two
cells lie to each other (`Portal::way` and `Joint::Opening` in `sim_core`). The dock port of the ship
and the place with the `door` look at each other there, and both floors are at the same height. The
frame of the area does not change for this, so two ports of a station can lead into the same area.

An escape pod or a boarding pod has no inside. The player in its seat looks through the port into
the area while the pod is there ([`VEHICLES.md`](VEHICLES.md), "Docking by force"). The use key takes the
player out into the area. There is no way to walk back into the pod. A player
who stands close to the opening in the area can take a seat of the pod with the key for
seats. The game shows the name of the pod and the key there, as beside every other vehicle. The
player gets the first free seat. The player's computer then loads the space around the station, and
the player sits down when it has done so. When this takes longer than the rule
`space.cells.area_wait_ms` allows, nothing happens.
In an area with two ports each pod is at the door of its own port.

The ship or the pod stays as it is while a player is in the area. When all players go on to another
area, the game stores the space around the station. It brings that space back when one of them comes
back into the area. An escape pod breaks up 10 seconds after nobody is in it any more
([`VEHICLES.md`](VEHICLES.md), "Escape pods and wrecks"), so a player has to be quick to use it
again. A boarding pod stays.

A port works only at a station that the game itself puts into space. It does this in a campaign
with flights and in the space stage.

These stations of the games have a hull and a port. The hulls consist of simple shapes, because the
games have no model of the stations. Shots damage them, but never below a quarter of their hull
points.

| Game | Station | The port leads to | Place of the airlock | People come out |
|---|---|---|---|---|
| KOTOR | Yavin Station | The station's only area, `liv_m99aa` | 6.0, 4.9 | at 0 degrees |
| KOTOR | Star Forge | The first deck, `sta_m45aa` | 45.6, 157.9 | at 45 degrees |
| KOTOR 2 | Citadel Station | The docks, `201tel` | -3.85, 11.6 | at 180 degrees |
| KOTOR 2 | Peragus Mining Facility | The administration level, `101per` | 46.2, -78.4 | at 90 degrees |

The doors to the Ebon Hawk on Yavin Station and to the Harbinger at Peragus belong to the story. A
docked ship in front of them would be in its way. The other two areas have no door to space at all.
So each of the four areas has a short airlock of simple shapes. It stands in front of a wall where
nobody of the story walks. It has a frame of 1.6 m by 2.5 m and a hatch that is closed while no ship
is at the port, and it uses textures of its area.

The airlocks are there only in a world with flights. In every other game the four areas stay as they
are. The files are in the folder `areas` of `crates/space_kotor`, and they are written like those of a
mod (`areas/<module>.toml`). A mod can replace a part of an airlock with an entry of the same name. A
crate of a project adds files for areas in the same way (`record::SpaceAreas`).

The story can keep a port shut. The rule uses the two fields of the site that also decide about
landings and about the ships of the story, and the field `port_stays_open`.

| The site has | The port is open |
|---|---|
| no `story_ships` | always |
| `story_ships` and `landings` | always, because a ship can land there at any time too |
| `story_ships` and `port_stays_open = true` | always |
| `story_ships`, no `landings` and no `port_stays_open` | while a variable of the scripts says that one of these ships is there |

Of the four stations only the Star Forge is of the last kind. Its port is open while the story has
the Ebon Hawk there. Yavin Station has the Ebon Hawk too, but it is a trading post. Its record has
`port_stays_open = true`, so other ships can dock there while the Ebon Hawk is away. A ship can dock at a shut port, but the game does not load the area, and the
people stay in the ship. A player who comes within 1.5 m of the port inside of the ship reads that
the port opens only while the story is at this station. The player in a pod reads it when the pod
docks. Everybody reads it once, and again after they were 3 m away from the port.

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

Only the field `model` is required. Its value is `hyperdrive` for the rules of this table.

| Field | Usual value | Meaning |
|---|---|---|
| `charge_s` | 6 | How long the drive charges before a jump, in seconds. |
| `light_years_per_s` | 600 | How far a ship comes in a second of its jump. |
| `least_s`, `most_s` | 15, 90 | How long a jump takes at least and at most, in seconds. |
| `range_light_years` | 0 | How far a ship can jump. With 0 it can jump to every system. |
| `range_by_drive` | 0 | With 1 the range is `range_light_years` divided by the `jump_drive` of the ship's drive. A ship with a drive of 0.5 then jumps twice as far. A damaged drive jumps less far, because its number is higher. |
| `well_radii` | 0.5 | How far from the surface of a body a jump can begin, in radii of the body. |
| `well_km` | 5 | How far from every body and every station a jump can begin at least, in kilometres. |
| `lanes_only` | 0 | With 1 a ship can jump only along lanes, routes and gates (see the field `kind` of a lane). |
| `gate_km` | 50 | How close a ship has to be to a gate to jump through it, in kilometres. |
| `stages` | 3 | How often something can pull a ship out of its jump. |
| `danger_thousandths` | 0 | How likely that is each time, in thousandths. The danger of the lane is added to it. |
| `cruise_charge_s` | 4 | How long the engines charge before a fast flight, in seconds. |
| `cruise_most_km_s` | 30,000,000 | The top speed of a fast flight, in kilometres per second. |
| `cruise_least_m_s` | 1,000 | A ship that would be slower than this returns to its usual speed. The number is in metres per second. |
| `cruise_share_per_s` | 0.3 | The fraction of the distance to the nearest surface that a ship flies in a second. |
| `cruise_settle_s` | 1 | How long a ship takes to get close to another speed, in seconds. |
| `land_km`, `land_radii` | 100, 0.25 | How close to a surface or to a station a ship has to be before it can land there. The first number is in kilometres and the second one in radii of the body. The larger distance counts. |
| `land_charge_s` | 2 | How long a ship prepares before it flies down, in seconds. |
| `launch_charge_s` | 4 | How long a ship prepares before it takes off, in seconds. |
| `arrive_km`, `arrive_radii` | 15, 0.1 | How far from a surface a ship comes out. The first number is in kilometres and the second one in radii of the body. The larger distance counts. |

A ship waits before it comes out of a jump or rises from an area while too many other ships are
near that place. The rule `space.cells.split_m` says how close to the place they count. The ship
asks again every second and comes out as soon as there are fewer. The rule
`space.travel.most_ships` in `data/rules/space.toml` is the number of ships, and a project can
change it. The limit is a number of ships and not the time that the computer needs for them,
because a recording must have the same result on every computer. Rules of another crate can
have another limit (`TravelRules::waits`), and a mod can change the answer. The checks are `a ship
waits for room at the end of its jump` and `a project changes how many ships can arrive`.

Ships that arrive at the same place come out 2 km beside each other. When 64 of them are in a row,
the next ones come out in another row 2 km above it.

A `jump_drive` of 1.5 makes every jump take 1.5 times as long, within `least_s` and
`most_s`. A damaged drive takes longer, up to the factor in the rule `vehicles.guns.worn_jump`.

A mod with a WASM module can change the answers of these rules, for all ships or only for some
ships, lanes and places (`docs/modding-sdk/tier3-spec.md`, section "Decisions about space"). It can do
the same with prices, with traders and with the ships at points of interest. A crate can add rules
that work in another way (`space_api::TravelRules`).

A drawing module of a mod can read the star systems, the places in them and the lanes, for example
for a map of its own. It needs the capability `kjk.view_vehicle@1` ([`WASM.md`](WASM.md), section
"Drawing vehicles and star systems").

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

A `lane` needs the fields `from` and `to`.

| Field | Meaning |
|---|---|
| `from`, `to` | A system, or a body or a station in it. The two have to be in different systems. |
| `name` | The name that the player reads. |
| `one_way` | With `true` the lane leads only from `from` to `to`. It is `false` without this field. |
| `kind` | `lane`, `route` or `gate`. The usual value is `lane`. See below. |
| `time_s` | How long the jump takes, in whole seconds. With 0 or without this field the travel rules say it. |
| `danger_thousandths` | How likely it is at each stage that something pulls the ship out, from 0 to 1,000 thousandths. It is 0 without this field. |
| `ambush` | The fight that waits then: a record of the kind `encounter` without `ship` and without `replaces`. Its groups come around the ship ([`VEHICLES.md`](VEHICLES.md)). |

The kind of a lane says what a ship needs for it.

- A ship can follow a `lane` even if the other system is farther away than
  `range_light_years`.
- A `route` has to be within `range_light_years`. It is of use in a galaxy with
  `lanes_only = 1`, where a ship can jump only along lanes, routes and gates.
- A `gate` begins at the body or the station that `from` names. A ship has to fly there first. It
  comes out at the body or the station that `to` names, also when the pilot chose another place in
  that system. A ship needs no jump drive for a gate, and the range of a drive does not count.

A ship that was pulled out is between the two systems. It can fight there, and it can
charge its drive again and jump on.
A ship that came through a gate without any jump drive can jump on as well. A ship whose
drive is broken has to repair it first.

## Trade and traffic

Ships can fly between the places of a galaxy on their own. They do this while no player is
near, too. A host has to turn it on (`Universe::set_space_traffic`). The space stage and a
campaign with flights do this. The planets of KOTOR and KOTOR 2 have no markets and no ships of
this kind until a mod brings records for them.

This mod has ore for sale at kjk's waystation, a second market, 20 traders and 2 groups of
raiders.

```toml
[[records]]
record = "my_mod:good/ore"
[records.fields]
name = "Ore"
price = 40

[[records]]
record = "my_mod:market/waystation"
[records.fields]
at = "kjk.space:station/halvane_waystation"
goods.ore = { good = "my_mod:good/ore", stock = 900, most = 1_000, per_hour = 20 }

[[records]]
record = "my_mod:market/moon"
[records.fields]
at = "kjk.space:body/orsk"
goods.ore = { good = "my_mod:good/ore", stock = 100, most = 1_000, per_hour = -20 }

[[records]]
record = "my_mod:traffic/traders"
[records.fields]
name = "Trader"
fleets = 20
ship = "kjk.vehicles:vehicle/freighter"
pilot = "kjk.vehicles:pilot/trader"
places = ["kjk.space:station/halvane_waystation", "kjk.space:body/orsk"]

[[records]]
record = "my_mod:traffic/raiders"
[records.fields]
name = "Raider"
does = "raid"
fleets = 2
count = 2
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/raider"
faction = 1
places = ["kjk.space:station/halvane_waystation", "kjk.space:body/orsk"]
```

A market asks more for a good when it has little of it, and less when it has much. The
economy `kjk.space:economy/market` has the numbers for this. A `galaxy` record can name
another one with `economy`.

This record makes prices that change half as much as usual.

```toml
[[records]]
record = "my_mod:economy/calm"
[records.fields]
model = "market"
spread = 0.25
```

Only the field `model` of an `economy` is required. Its value is `market` for the rules of this
table.

| Field | Usual value | Meaning |
|---|---|---|
| `spread` | 0.5 | How far the price of a market goes above and below the usual price, from 0 to 1. With 0.5 a full market asks half of the usual price. An empty one asks one and a half times the usual price. |
| `least_gain` | 0.05 | What a trade has to bring in, from 0 to 10. With 0.05 a trader carries goods only when the profit is more than 5% of what the goods cost. |
| `misjudged` | 0.25 | How far a trader is wrong about the profit of a trip, from 0 to 1. With 0.25 the trader's guess is up to 25% too high or too low. Each guess is random, so traders do not all fly the same way. |

A `good` needs both of its fields. `name` is the name that the player reads. `price` is what one unit
usually costs, as a whole number of credits.

These are the fields of a `market`. It needs `at` and `goods`. A place can have only one market, and a
market can have each good only once.

| Field | Meaning |
|---|---|
| `at` | The body or the station. |
| `goods` | The goods. Each one has a name that the market chooses. Each one needs the fields `good` and `most`. |
| `good` | A record of the kind `good`. |
| `most` | For how many units the market has room, from 1 to 1,000,000,000. |
| `stock` | How many units there are at the start. It is 0 without this field, and it cannot be more than `most`. |
| `per_hour` | How many units the place makes in an hour. With a number below 0 it uses so many up. It is 0 without this field. |

These are the fields of a `traffic` record. It needs `name`, `fleets`, `ship` and `places`.

| Field | Meaning |
|---|---|
| `name` | The name of the ships that the player reads. |
| `does` | `trade` ships move goods from market to market. `patrol` ships fly from place to place. `raid` ships wait outside of a place for others. It is `trade` without this field. |
| `fleets` | How many groups there are, from 1 to 10,000. |
| `ship` | The ships of a group. It is a record of the kind `vehicle` or `loadout`. |
| `count` | How many ships are in each group, from 1 to 32. It is 1 without this field. |
| `places` | The bodies and the stations between which they fly. A trader needs a market at each of them. `trade` and `patrol` need at least two places, and `raid` needs at least one. |
| `pilot` | The AI pilot of each ship. It is `kjk.vehicles:pilot/regular` without this field. |
| `formation` | How the ships of a group fly together. It is `kjk.vehicles:formation/arrowhead` without this field. |
| `faction` | The faction of the ships, which is a row of `repute.2da`. It is 5 without this field. |
| `hold` | How many units of goods fit into each ship. It is 100 without this field. |
| `credits` | How many credits each group has at the start. It is 5,000 without this field. |
| `stay_s` | How long a group stays at a place, from 1 to 86,400 seconds. It is 120 without this field. Each time it is between half as long and half as long again. |
| `again_s` | How long it takes until a new group comes for one that was lost, from 0 to 31,536,000 seconds. It is 1,800 without this field. A group that lost only some of its ships gets one of them again after about as long at a place. With 0 no ship comes. |
| `meets` | How likely it is that a waiting group attacks an enemy that comes past, from 0 to 1. It is 0.5 without this field. Traders attack nobody. |
| `repair_h` | How many hours a crew needs to repair a hull of which nothing was left, from 0 to 10,000. It is 6 without this field. With 0 the crew repairs nothing. |
| `always` | With `true` the ships fly from the start of the game on. Otherwise they begin when a player comes into one of their star systems for the first time. It is `false` without this field. |

A group that comes close to a player becomes real ships with AI pilots. The rule
`space.traffic.near_m` says how close. The ships go on without being seen when they are farther
than `space.traffic.far_m` away from every player. The rule `space.traffic.most` says how many such
ships are in one cell at most. These rules are in the section `traffic` of `data/rules/space.toml`.

Some sensors find a ship from farther away than `space.traffic.near_m`. The sensors of a frigate reach
12 km, for example, and they find a ship with a signature of 1.2 from 14.4 km away. Such a ship becomes
real at that distance, so the sensors of a player never miss a group. The distance at which it goes on
without being seen then grows by the same number of metres. That distance is never larger than
`space.cells.split_m`, because ships that are farther apart are in different cells. Damage, the use of
power and the parts of the player's ship change the reach of its sensors, and the distance changes with
it.

Groups whose factions are enemies fight. A group attacks nobody while one of its ships has
less of its hull than the rule `space.fights.fit` says. This rule and the others for these fights are
in the section `fights` of `data/rules/space.toml`. When no player is near, the engine works the fight out quickly. The section about fights without a player in [`VEHICLES.md`](VEHICLES.md) says
how. A player who comes to a fight finds the ships as they are at that moment. The fight goes
on without real ships when the last player leaves.

## Points of interest

A record of the kind `poi` is a place in a star system without a body or a station. A ship can
fly or jump there like to a station. With `encounter` the place has ships, and with `objects` it has
objects such as cargo capsules, mines or rocks.

```toml
[[records]]
record = "my_mod:poi/old_battle"
[records.fields]
name = "Old Battle"
parent = "kjk.space:body/halvane_prime"
orbit = { radius_km = 60_000, period_days = 2 }
encounter = "my_mod:encounter/old_battle"
again_h = 48

[[records]]
record = "my_mod:encounter/old_battle"
[records.fields.groups.raiders]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/raider"
count = 2
at_m = [1_500, 0, 200]
hull = [1.0, 0.6]
faction = 1
attacks = "traders"
[records.fields.groups.traders]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/trader"
count = 2
adrift = 1
at_m = [0, 0, 0]
hull = [0.7, 0.7]
faction = 5
```

Two raiders attack a trader there, and a second trader is out of action already. The fight
begins at the moment when a player comes within `space.traffic.near_m` of one of the ships. It
begins farther away when the player's sensors reach farther, as for ships that fly on their own.

A `poi` needs the fields `name` and `parent`.

| Field of a `poi` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `parent`, `orbit`, `at_km` | Where the place is, as for a station. |
| `radius_km` | A ship within this distance is at the place and moves along with it. It is 50 without this field. |
| `arrive_km` | How far from the place a fast flight or a jump to it ends, in kilometres. It has to be more than 0 and at most `radius_km`. Without this field the travel rules decide, and that is 15 kilometres with kjk's rules. Ships and objects appear only within `space.traffic.near_m`, which is 9 kilometres. So a place with small objects needs a number below that. With kjk's rules a fast flight ends in any case about 3.3 kilometres away from a place, because the ship is too slow for it from there on. That is also true for a ship that only flies past. So a number below 7 makes it likely that a pilot who flies on from here in a new direction is stopped once more. |
| `what` | A word for what the place is. A crate that decides who comes to the place can look for it (`space_api::EncounterProvider`). |
| `encounter` | The ships: a record of the kind `encounter` without `ship` and without `replaces`. [`VEHICLES.md`](VEHICLES.md) has all of its fields. |
| `objects` | The objects, in groups that each have a name of their own. The next table has the fields of a group. |
| `again_h` | After so many hours without a player at the place, everything is there again as at first. The number has to be above 0. Without this field it happens only once. |

This place has five cargo capsules that are scattered over 600 m.

```toml
[records.fields.objects.capsules]
object = "kjk.vehicles:object/cargo_capsule"
count = 5
at_m = [200, 0, 0]
spread_m = 300
```

A group of objects needs only the field `object`.

| Field of a group of objects | Meaning |
|---|---|
| `object` | A record of the kind `object` ([`VEHICLES.md`](VEHICLES.md), section "Objects in space"). |
| `count` | How many there are, from 1 to 128. All groups of a place together can have 128. It is 1 without this field. |
| `at_m` | Where they are, in metres from the middle of the place. Each of the three numbers is from -100,000 to 100,000. It is the middle without this field. |
| `spread_m` | How far they are scattered around that point along each axis, from 0 to 100,000 metres. More than one object needs a number above 0 here. |
| `turn_deg` | How they are turned, as yaw, pitch and roll in degrees. |

When all players are farther than `space.traffic.far_m` away, the ships and objects are taken away.
This distance grows with the reach of the players' sensors too. The game keeps where
each of them was and how much of its hull was left. Nothing moves there until a player
comes back. Ships that are enemies still fight. The engine works out such a fight without real
ships, as it does for the traffic. It takes as long as it would take with a player near. A player
who comes back during the fight finds the ships as they are at that moment. After a fight, the
winners fight the next enemies who are there. Ships that come later join the side that has the
same enemies. A ship that was destroyed, that got away or that a player took does not come
back. An object that was destroyed or used up does not come back either. An object with a
time limit gets its full time again.

A crate can decide by itself which ships are at such a place
(`space_api::EncounterProvider`). Only one crate of a build can do this. Mods and other crates can
change what it decided (`[space.encounters]`, `space_api::EncounterChange`).

## Galaxies that a generator fills

A `galaxy` record can name a generator. The generator writes the systems of one
sector at a time from the galaxy's `seed`. A sector is a cube with sides of 100 light
years. The same seed always produces the same systems, on every computer. Records that a
person wrote and records of a generator can be mixed.

The galaxy of kjk is `kjk.space:galaxy/frontier`. Halvane is in it. About 170 generated
star systems are close to Halvane. The planets of KOTOR and TSL are in no such galaxy, so
nothing was added around them.

Only the field `name` of a `galaxy` is required.

| Field of a `galaxy` | Meaning |
|---|---|
| `name` | The name that the player reads. |
| `generator` | The generator that fills the galaxy. A galaxy without this field has only the systems that a person wrote. |
| `generator_version` | The version of the generator. It is 1 without this field. |
| `seed` | The number from which the generator starts, from 0 to 4,294,967,295. Another number makes other systems. It is 0 without this field. |
| `travel` | The record of the kind `travel` for the ships of the galaxy. It is `kjk.space:travel/hyperdrive` without this field. |
| `economy` | The record of the kind `economy` for its markets. It is `kjk.space:economy/market` without this field. |
| `settled` | What people have in the generated systems. See below. |
| `replaces_others` | With `true` the game leaves out every star system that is in no galaxy with this field. See below. |

A star system that a person wrote belongs to a galaxy when its field `galaxy` names one.
This is how a mod makes a galaxy of its own.

```toml
[[records]]
record = "my_mod:galaxy/reach"
[records.fields]
name = "The reach"
generator = "kjk.space:frontier"
generator_version = 1
seed = 12

[[records]]
record = "my_mod:system/port"
[records.fields]
name = "Port"
galaxy = "my_mod:galaxy/reach"
galaxy_km = [0, 0, 0]
stars = ["my_mod:body/port_sun"]

[[records]]
record = "my_mod:body/port_sun"
[records.fields]
name = "Port's Sun"
kind = "star"
radius_km = 690_000
```

A project can also play without the planets of KOTOR and TSL and without the star systems of
kjk. Its galaxy then has the field `replaces_others = true`. The game leaves out every star system
that is in no galaxy with this field. The planets, stations, areas, ports, lanes, points of
interest, markets and ships of these star systems are left out too. A star system of the games
stays when the project writes its own galaxy into the field `galaxy` of that system. A lane from a
star system that stays to one that is left out is an error, and `kjk mod check` names it. The
sample projects `samples/projects/frontier` and `samples/projects/gatelanes` have such a galaxy.

`kjk play --stage space` starts beside a station of this galaxy. It is the waystation
(`kjk.vehicles:vehicle/waystation`) whose star system is closest to the place `[0, 0, 0]` of the
galaxy. So a project writes `galaxy_km = [0, 0, 0]` into the star system where its players begin,
and puts a waystation into that system. When the galaxy has no waystation, the stage is beside the
closest other station. The group `areas of the space stage` of `kjk sim probes` checks this with
both sample projects.

A galaxy has far more star systems than a computer can hold. The game therefore makes only
those that a ship can reach. A ship with a player on board has charts. They name the sector
of the star system in which the ship is. The game knows every star system in that sector and
in the 26 sectors around it. While a ship jumps, its charts have the sectors of both ends of
the jump. A ship that arrives in another sector can go on from there, so a journey can lead
through the whole galaxy. A ship that comes to a star system without such a galaxy has no
charts any more.

A generated system has the same things as one that a person wrote. A ship can fly to its
planets and dock at its stations. The table `settled` of the galaxy says what people have in its
generated systems. It can have areas for landings, markets, and ships that fly on their own. It
works with every generator, and it changes nothing in the systems that a person wrote.

In kjk's galaxy every generated station has a market. A quarter of the planets have one too, and
so do 15% of the moons. Six traders and a patrol of two ships fly in every sector that has two or more
markets. Two raiders fly in every sector that has at least one market. The records of the galaxy have no
landing areas, because kjk brings no area of its own. The space stage of the game and `kjk-server` add
a port to each planet and each moon. A port is a flat field with 16 landing places (`docs/SERVER.md`,
"The world"). In a campaign there are no such ports.

A mod can add areas of its own. This record puts the area `my_mine` on half of the planets and moons.

```toml
[[records]]
record = "kjk.space:galaxy/frontier"
[records.fields.settled.areas.mine]
share = 0.5
[records.fields.settled.areas.mine.site]
name = "Mine"
module = "my_mine"
landings = [{ at = [10, 20, 0], facing_deg = 90 }]
```

Each entry of `settled` has a name that the mod chooses, here `mine`. Mods that choose different
names add their entries to those that are there. These are the kinds of entries.

| Entry | Fields |
|---|---|
| `areas` | `site` has the fields of a record of the kind `site`. Every place gets the area for itself, so `copy` cannot be used here. |
| `markets` | `goods` is the same table as in a record of the kind `market`. |
| `traffic` | The fields of a record of the kind `traffic` without `places` and `always`. The ships fly between all markets of one sector. A sector with fewer than two markets has no ships that trade or patrol, and a sector without a market has no raiders. |

`site`, `goods` and the required fields of a `traffic` record are required here too. Two more fields say which places get an area or a market.

| Field | Meaning |
|---|---|
| `on` | A list with one or more of `planet`, `moon` and `station`. Without this field, areas are on planets and moons, and markets are at stations. |
| `share` | How many of these places get one, from 0 to 1. Without this field it is 0.2 for areas and 1 for markets. |

A place can have several areas but only one market. When several entries choose the same place for a
market, the place has the one whose name comes first in the alphabet. The same place always gets the same things,
and a new entry does not change which places the other entries of areas have.

The ships of a sector begin to fly when a player comes into one of its generated systems for the
first time. They go on when the player has left.

A generator has a version. A better version of a generator would change a galaxy that
someone already plays in. kjk therefore keeps every version that a release had, and
the record's `generator_version` names the one to use.

A game remembers the generator, the version and the seed of each galaxy in which a player
was, and its save has them too. They win over the record. When a mod asks for a newer
version later, old saves keep their galaxy and new games get the new one.

kjk has one generator, `kjk.space:frontier`. A program that is built on kjk can add its own (`space_api::SystemGenerator`), and so can a mod with a WASM
module (`docs/modding-sdk/tier3-spec.md`, section "Generators of star systems").

## The crates

| Crate | What it has |
|---|---|
| `space_api` | The typed records (`records`), the checked catalogue (`UniverseCatalog`), the places and speeds of orbits (`Orbit`, `Spin`), the trait and the registry of generators, those of travel rules (`TravelRules`) and of economies (`EconomyModel`), the ships that fly on their own (`Traffic`) and the trait `EncounterProvider`. |
| `space_core` | The usual travel rules (`Hyperdrive`) and the usual economy. |
| `space_builtin` | The records of Halvane, of the usual travel rules and of the usual economy, the generator `kjk.space:frontier`, and the registration with `EngineBuilder`. |
| `space_kotor` | The records of the planets, moons, stations and areas of KOTOR and TSL, and of the Ebon Hawk and three large ships. It also has their registration with `EngineBuilder`. Each game gets its own ones. |
| `content_catalog` | The check of the records of the program and of all mods, and the catalogue of star systems that is made from them. |

None of the five depends on `sim`. `Level::with_universe` attaches the catalogue to a level.
`crates/sim/src/script/sites.rs` decides which sites the galaxy map offers and takes
the party there. `crates/ui/src/screens/galaxy_map.rs` makes the buttons.
`crates/game/src/space_sky.rs` paints the stars, and the whole sky of a port. In open space
`crates/game/src/space_bodies.rs` moves the suns, planets, moons, rings and belts over the stars, and
the crate `game_space` draws them. `crates/game/src/port_sky.rs` works out the sky and the light over a
port on a planet.

The checks are the groups `star systems`, `mods and space`, `planets of the games`, `landing places
of the games`, `ships of the games` and `stage in space` of `kjk sim probes`. The last four need the
installed games. The first three of these compare the records with `planetary.2da` and with the areas,
and the last one opens the space stage with each of the two games. The galaxy map has the check `galaxy_map_site_of_a_mod` in `kjk gui probes`.

### Numbers

- `UniverseCatalog::place_mm` returns whole millimetres from the middle of the
  system. It uses 64 bit numbers and the sine and cosine of `collision::libm`, so
  every platform gets the same place.
- Whole rounds are taken off the time as an integer first. A planet is therefore at
  the same place after a million rounds.
- A record's ID gets a number (`InternId`). The catalogue refuses two IDs with the
  same number.

### How the sky of open space is drawn

The stars of the galaxy are six painted pictures around the camera. They change only when the ship comes
into another star system.

The other bodies have no painted pictures. Each one is a flat square that faces the camera
(`crates/game_space`). The shader `sky_bodies.wesl` works out for each pixel of the square where the line
of sight meets the ring, the air, the clouds and the ground of the body. A planet therefore has a sharp
edge at every distance. When a planet fills most of the view, a cube around the camera takes the place of
the square.

- **Distance.** All bodies are drawn 30 km away from the camera, in the right direction and with the
  right width. They are thus behind every ship and in front of the stars. The farthest body is drawn
  first.
- **Ground and clouds.** They are a cube texture that threads paint beside the game. A planet begins with
  one colour, and it gets a larger texture while it is seen larger. A side of the largest one has 1,024
  texels. The shader adds small shapes when the camera is near. The same few threads read the models of
  the ships. Painting a planet takes them seconds, so they do other work that waits after each line of the
  picture. Without this the model of a ship can wait for seconds until a thread is free.
- **Air.** The shader adds up the light that the air scatters at 10 points along the line of sight. For
  each point it works out how much air is between that point and the star with Chapman's approximation,
  which is a short formula. Other games store these numbers in a texture for each kind of air. kjk
  does not, because every planet has air of its own colour and height, and a mod can change both while the
  game runs.
- **Belts.** A belt is one mesh with 3,600 rocks. No rock is smaller on the screen than about one pixel.
  Rocks that are very close to the camera fade away.
- **Doorways.** Somebody at the port of a station can look into a docked ship and out of its windows.
  The planets around the ship are then drawn only in the opening, and those of the area only beside it.
  Two docked ships have one sky, and the opening between them does not cut it. The sky of a ship that
  is docked at a station and at another ship is therefore cut only at the port of the station.
- **Cost.** A scene without space has none of these meshes. At most 96 bodies and far ships are drawn at
  once, and the nearest ones come first.

The group `planets in the sky` of `kjk sim probes` checks the textures, the order and the squares. The
group `space stage` compares the places of the bodies with a sky that is painted as a whole.

### Travelling ships in the simulation

`crates/sim/src/universe_travel.rs` moves the ships.

- The coordinates of the universe are divided into zones, which are cubes with sides of 40
  million kilometres. The middle of a zone is a body, a station, a fixed place in a system
  or a place between the stars (`Origin`). A cell near Dantooine is measured from the zone
  of Dantooine, and it moves along with the planet. So two cells are close to each other
  only when they are close to each other in the galaxy. The code that lets cells meet and
  part knows nothing of planets.
- A host says with `Universe::set_home_in_space` where the root of the universe is. Its first
  cells are then in the zone of that place. A host that makes more cells in open space asks
  `Universe::space_zone` where their origins have to be. The game and `kjk_server` do not need
  it.
- A ship on its way has the component `Travel`. It has a cell for itself, its crew and its
  squad, and it rests in there. That cell is nowhere until the ship arrives.
- When something else is in the ship's cell, the universe makes the cell for the journey as
  soon as the charge begins (a berth). The clients of the players on board have the time of
  the charge to load it. A player who comes on board during the charge counts too, and one who
  gets out does not count any longer. The ship flies on during the charge. When it gets more than
  131 km away from the new cell, this cell is moved to the ship before the ship goes into it. The
  ship then waits for the clients. The rule `space.cells.journey_wait_ms` of
  `data/rules/space.toml` says how long at most. The same wait is at the end of a journey. When it
  is over in open space and a player's computer still does not have the place,
  the ship goes on without this player. Until the computer is ready, the ship does what it does
  for a player who lost the connection (`on_disconnect` in the record of the ship). With `ai` its
  own pilot flies it. Ships that only fly close to each other wait for a shorter time
  (`space.cells.client_wait_ms`), because they do not see each other in the meantime.
- `crates/sim/src/universe_landing.rs` moves ships between space and an area. A ship that
  lands rests in its cell until the area is an active cell (`Universe::wanted_sites` tells
  the host which areas are needed), the clients have it, and a landing place is free. Then
  the ship's cell is moved over that place, and the ship crosses into the area with
  everybody on board. The ship also waits while the area has too many visitors to take everybody
  on board (`sim::visitors::MAX_VISITORS`). A ship that takes off gets a cell of open space with the vehicles and
  the star systems of the area.
- Only the host asks the travel rules. The random numbers of a jump come from the seed of
  the universe, the number of the ship and the time. A replay gets the same ones.
- `Universe::interrupt_travel` ends the journey of a ship in the next tick, whatever the
  travel rules say. A charge stops, a fast flight ends where the ship is, and a ship in a
  jump comes out between the stars. It does nothing for a ship that is landing or taking off.
- `Universe::refuse_module` says that the host cannot load an area. A ship can fly down to this
  area all the same, because the order of a pilot must have the same result in every replay. It
  waits above the area then, and its crew is told (`Refusal::NoArea`). When the landing places are
  taken, the crew is told too (`Refusal::NoRoom`). The pilot stops the landing with the order
  `TravelOrder::Stop`, and the ship then comes out like one that took off.
- `Universe::last_travels` says what happened to travelling ships in the last tick.

The checks are the groups `travel` and `landing` of `kjk sim probes`.

`crates/sim/src/universe_ports.rs` makes the way from a docked ship into the area behind a port.
It is a portal between the cell inside of the ship and the cell of the area. The area is not where
the station is, so the portal itself has the way between its two cells (`Joint::Opening`). Whatever
goes through it is moved along this way (`Universe::go_through_gate`), and the client moves its own
character in the same way before the host says so. `Universe::wanted_sites` also names
the areas behind ports. The cell with the station keeps running while a player is in such an area,
also when nobody is on board of a ship there. `Universe::story_opens` says whether the story keeps
a port shut. A stored cell keeps the names of these areas
(`universe_space::Asleep`), and it comes back when a player is in one of them.

A craft without an inside gets no portal. `Universe::crafts_at_ports` lists these crafts for the
players in the area, and message 35 tells them ([`docs/NET.md`](NET.md), "Several active cells"). It also lists
the crafts with a player for the cell that they are in, each with the way through its port
(`CraftAtPort::hatch`). `crates/game/src/hatches.rs` makes a doorway of it. A player who
takes a seat from the area waits in `PortalWaits::sitting` until the player's computer has the cell
of the craft, for at most `space.cells.area_wait_ms`. The checks are the group `ports into areas` of `kjk
sim probes`.

`crates/sim/src/universe_story_ships.rs` has the ships of the story. A docked one rests in a cell of
its own with the state `Travel::Moored`, like a ship that waits above an area. The universe looks
once a second whether a variable has the number of another site. When the ship is in a stored area,
the universe asks the host for this area first (`Universe::wanted_modules`). The checks are the
group `ships of the story` of `kjk sim probes`.

`crates/sim/src/universe_modules.rs` brings players to another module without an install. The host
allows it with `Universe::set_moves_players`. [`docs/NET.md`](NET.md) describes the messages.

`crates/game/src/campaign_host.rs` starts the host of a campaign with several areas, and
`crates/game/src/campaign_cells.rs` assigns each module its cell. `crates/game/src/landing_view.rs`
draws the way down for `masked`. The checks are the groups `view of a landing` and `saves with
flights` of `kjk sim probes`, and the group `sessions with cells` of `kjk net probes`.

The thread that writes saves (`crates/game/src/save_thread.rs`) also writes `universe.kjku`. It writes
the save first, then this file with the hash of the save. The campaign's list of saves gets
the new save only after both are on the disk (`campaign_view::tell`).

`crates/game/src/flight_autosave.rs` has the rules for the autosaves in a flight. The player's own
game asks its host once a second where the ship of the player is (`flight_autosave::look`), and
`Flight::observe` compares this with the answers before. `flight_autosave::refusal` says when an
autosave waits. `campaign_view::autosave` makes the save in the same way as one that the player asks
for. The checks are the group `autosaves in flights` of `kjk sim probes`.

### Star systems of a generator in the simulation

`UniverseCatalog::charted` makes the catalogue for the charts of a ship. It has the systems of
the records and every system of the sectors nearby. The same charts always produce the same
catalogue. This takes about 50 milliseconds for 170 systems in a build without optimization, and
the catalogues in use are kept, so the host and the clients of one program reuse them.

`crates/sim/src/universe_charts.rs` looks once a second where the ships with players are, and
assigns them their charts (`sim_world::travel::Charts`). The charts are a component of the ship.
They are therefore in snapshots, saves and recordings, and a ship takes them along to another
cell and to another server. They need 87 bytes in a snapshot, and nothing for a ship without
charts. `crates/sim/src/world/craft_charts.rs` attaches the systems in the
charts of its ships to the level of a cell at the beginning of each tick, after a load, and when a ship arrives in the
cell. In the game, `crates/game/src/charts.rs` does the same for the level that the views read.

The campaign keeps which sectors a player was in and what made their galaxies
(`script::state::Galaxy::generated`). The traffic and the points of interest use the systems of
the records and those of all these sectors (`UniverseCatalog::visited`). The traffic therefore does not
depend on where the players are at the moment.

`crates/space_api/src/settle.rs` adds what people have in the generated systems. It works on the
records that a generator wrote, so the generator itself does not change. An area with a copy has the name `<module>@<copy>`
(`sim_core::campaign::copy_of_area`). The game loads the files of the module for it, and keeps the
state of the area under the whole name.

A server can have several universes (`docs/SERVER.md`). A ship that jumps to a generated system
stays in the universe in which it is.

The checks are the group `generated systems` of `kjk sim probes`.

### Ships that fly on their own in the simulation

`space_api::Traffic` knows where every group of ships is at each moment, and what the markets
have. It has no crafts. It works with the time of the galaxy, and it can go forward by any
time at once. After a gap, the last hour goes by exactly. The rest of the last day goes by in
steps of a minute, the rest of the last week in steps of 10 minutes, and everything before in
steps of an hour. With 5,000 groups, one second of the game takes 0.038 milliseconds of one
processor core, and 1% of the seconds take more than 0.210 milliseconds. A gap of 30 days takes
2.8 seconds.

A group that no player is near to has no row in a cell. Its timetable determines its place at every
moment, so nothing has to move it forward. The ships with a crew of players are always real, and
those on a fast flight or in a jump have a cell of their own. This is why the simulation has no
simplified ships between the real ones and the timetable.

`crates/sim/src/universe_traffic.rs` looks once a second whether a group is close to the ship
of a player. For each player's ship, `Watcher::range_m` works out how close that is from the reach
of its sensors. It puts the ships into the cell of the player and takes them away later. The
crafts of the stations come from there too. `crates/sim/src/universe_encounters.rs` does the
same for the ships at the points of interest. Everything is saved with the game.

The checks are the groups `traffic`, `traffic near a player`, `raids near a player` and
`points of interest` of `kjk sim probes`.

### A trip from the galaxy map

1. A script calls `ShowGalaxyMap`. The host works out which sites are open and sends
   their numbers with the planets (`Screen::GalaxyMap`).
2. Every player sees the map. Only the host can choose.
3. The host's choice is `Action::TravelTo`. The host checks again whether the site is
   open.
4. The movies are shown, and the area is loaded as `StartNewModule` loads one. A site
   with a script runs the script instead.

### The games' own planets on the galaxy map

The rows of `planetary.2da` are the planets of the galaxy map. The field `map_rows` of a body or a
station lists the rows that this place has. The map shows the name, the picture and the model
from the table. When a mod writes one of them into the record of the place, the map shows
the mod's one instead (`UniverseCatalog::map_row`). A mod that changes `planetary.2da` itself still
works, because the records of kjk alone change nothing. Two places cannot have the same row.

## What is not built yet

- The transition `seamless`. kjk refuses a record with it.
