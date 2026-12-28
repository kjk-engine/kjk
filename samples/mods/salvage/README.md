# Salvage (`samples/mods/salvage`)

This mod adds containers with cargo, mines and rocks that drift in space. It has only records and
one script, so nothing has to be built.

**What the player sees**

- The Halvane Wreck Field near the planet Halvane Prime has 6 containers, 8 mines and 7 rocks. Two
  days after the last visit all of them are there again.
- A pilot who flies closer than 50 m to a container reads "Take the cargo on board" and presses R.
  The container disappears, and the party gets 150 to 349 credits.
- A mine explodes when a ship comes closer than 60 m. The ship loses 400 hull points. The sensors
  find a mine only from close up, and one shot destroys it.
- A rock stops ships and shots. Sensors do not find a ship behind it.
- A ship that is shot down leaves a container behind, which stays for 10 minutes.
- A tractor beam can take a container in tow.

**What the mod shows**

- `records/objects.rec.toml` has the three objects. Each is a record of the kind `object`. The field
  `used_by` says whether a pilot presses a key or whether the object works by itself, and `use_m`
  says from how close.
- `records/wreck_field.rec.toml` has the point of interest. Its field `objects` says which objects
  are there, how many, and how far apart.
- `scripts/salvage.rhai` hears the event `space.object.interacted` and decides what it means. It
  pays with `request_trade`, and a mine takes hull points with `change_craft_hull`.
- On `vehicle.disabled` the script creates a container beside the ship with `create_object`.
- The mod sends the event `salvage.found` with the fact `credits`, so another mod can react to it.

`docs/VEHICLES.md` has all fields of an object in the section "Objects in space". The functions of
scripts are in `docs/modding-sdk/tier2-spec.md`, section "Vehicles".

To try the mod, start the space stage of the game and fly to the wreck field. The commands for this
and what you should see are in `samples/trials/README.md`. A level with open space can also have no
star systems at all. There the script puts three containers, two mines and a rock in front of the
first ship that a player enters.
