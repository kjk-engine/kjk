# Customs Patrol (`samples/mods/customs`)

This mod adds a star system with a customs station and a patrol that looks for smuggled goods.
The scanner of the patrol is written in Rust and runs as a WASM module. A second module fills a
display that lists the ships around the player's ship.

**What the player sees**

- Two ships of the patrol wait at the Varn Checkpoint in the star system Corsin. They fly to a
  ship of the players that comes there. When they have been close to it for 5 seconds, they know
  what the party carries.
- Without smuggled goods they fly away again. They do not search the same ship again for 10
  minutes.
- With smuggled goods the players have 20 seconds to stop their ship. The patrol then takes the
  goods away and a fine of 250 credits for each of them. A party with less money pays what it has.
- A ship that does not stop is attacked for 3 minutes. The attack ends as soon as the ship stands
  still or is out of action, and then the party pays.
- The patrol does nothing in the star system of Nar Shaddaa.
- Pirates wait on the way from Halvane to Corsin. They pull about one of four ships out of
  hyperspace.

- The display on the right of the screen lists the five nearest ships that the sensors have found,
  with their names and distances. Enemies are red, and ships of the party are green. A ship that is
  only detected is called "Unknown ship". A ship with cargo has the word "Cargo" on it as soon as
  the sensors have scanned it.
- When the patrol stops the player's ship, the display says how high the fine is and how many seconds
  are left.

The console command `giveitem contra_codes 3` gives the party three smuggled goods. The patrol
looks for every item whose name begins with `contra_`, so another mod can add more kinds.

**What the mod shows**

- `records/varn.rec.toml` adds the star system, the planet, the station, the checkpoint and the
  lane with the ambush. `records/patrol.rec.toml` adds the scanner, the ship of the patrol and the
  two groups of ships. `records/goods.rec.toml` adds an item. None of this needs a module.
- The scanner is a part with a function. The game calls the function once a second for each
  scanner, because `[vehicle.parts.scanner]` in `mod.toml` has `every_ms = 1000`.
- The function reads the contacts of its ship with `vehicle::contacts`, the star system with
  `space::ship` and the goods of the party with `economy::items`. It sends the ships of the patrol
  with `vehicle::send` and `vehicle::order`, and it asks for the fine with `economy::trade`.
- What a ship of the patrol does at the moment is in the component `case`. It is a part of the
  save, so a loaded game goes on in the middle of a search.
- The mod sends the events `customs.stop`, `customs.cleared`, `customs.paid` and `customs.attack`.
  Another mod can listen to them. The event `customs.stop` has the facts `pieces`, `fine` and
  `seconds`.

- The ship that the patrol deals with has the component `notice`. Its `sync` is `all_peers`, so the
  game of each player gets it.
- The module in `view_wasm/` reads the ships with `view_vehicle::crafts` and the component `notice`.
  It writes words, colours and places to keys such as `mod:customs:name_1`.
- The layout `ui/vehicle_hud.toml` shows these keys while the player sits in a vehicle, together with
  the game's own lines about the vehicle. You can move the display or give it other colours there
  without building a module.

The guide is in `docs/modding-sdk/tier3-spec.md`, and `docs/WASM.md`, sections "Vehicles" and "Drawing
vehicles and star systems", has all functions. Build the modules with `kjk mod build samples/mods/customs`, and add the folder to a
profile.

To try the mod, start the space stage of the game and fly from Halvane to Corsin. The commands for
this and what you should see are in `samples/trials/README.md`. A level with open space can also
have no star systems at all. There the mod sends one ship of the patrol when a player enters a ship
for the first time.
