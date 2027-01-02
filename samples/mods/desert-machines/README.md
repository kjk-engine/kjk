# Desert Machines (`samples/mods/desert-machines`)

This mod has one vehicle that walks and one that follows a track. It consists of records only, so it
needs no script and no WASM module.

- The spider droid walks on four legs. A character steers it from a distance of at most 80 m. It
  goes in whole steps, stops with its feet on the ground, and climbs dunes of up to 45 degrees. It
  uses the handling model `walker`. The walking animation of the droid from the game takes each step
  at the same time.
- The dune tram has a driver and three passengers. It follows a round track of about 280 m and goes
  18 m/s at most. It leans into the curves. The driver can steer it 1 m to each side of the track. It
  uses the handling model `rail`, and the record `desert-machines:path/dune_round` has the track. Its
  floor is about 1 m over the sand, so characters get on from both sides.

The track is made for the area `tat_m18ab`, the Dune Sea on Tatooine in KOTOR. The places of a path
are in metres of one area, so a tram in another area needs a path of its own. The game does not draw
the track. A mod that wants rails or posts puts them into the area as placeables.

`kjk mod check samples/mods/desert-machines` checks the records. `kjk mod drive
samples/mods/desert-machines` moves both vehicles without the game and measures them. To see them in
the game, add the folder to a profile and start in the Dune Sea.

```
kjk play --stage tat_m18ab --profile <your profile>
```

Then enter these console commands. The first one puts the tram on its track at the place that is
nearest to you, and the second one puts the droid in front of you.

```
vehicle tram
vehicle spider_droid
```

The numbers of both handling models are explained in `docs/VEHICLES.md`, section "Handling models".
