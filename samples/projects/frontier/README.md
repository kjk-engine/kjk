# Frontier

One player has one ship and lives from jobs. This project shows how to make a game about the owner
of a ship in a very large galaxy.

- **The galaxy.** The generator `kjk.space:frontier` makes most of the star systems from a number.
  Three systems are written by hand in `records/stars.rec.toml`. Haven is where the player begins.
  Forge is 8 light years away, and Ember is 14 light years away.
- **The jump drive.** A ship with the usual drive jumps 10 light years. The part "Long-range drive"
  needs 0.6 times as long for a jump, and a ship with it jumps 16.7 light years. The travel rule
  `range_by_drive = 1` makes the range depend on the drive.
- **The ship.** The game begins beside the Pathfinder at Haven Dock. The field `first_ship` of the
  station says so. The Pathfinder in `records/ship.rec.toml` has mounts of three sizes. A part fits
  when it is not larger than its mount. The pilot can switch the flight computer off, and then the
  ship keeps its direction while the nose turns.
- **Jobs.** Shift+J opens the job board. It lists the jobs of the station that is less than 100
  kilometres away. The cargo makes the ship heavier. The player gets the credits when the ship
  arrives.
- **Bounties.** The player gets 400 credits for each pirate that is out of action, and 4,000 for a
  large ship. A ship is large when its hull has more than 10,000 points.
- **Others.** Eight traders fly between Haven and Forge. Two pirates wait at the Quiet Wreck near
  Forge Yard, and new ones come after 24 hours.

The script `scripts/frontier.rhai` hears of the end of each jump and of each ship that is out of
action. It gives the credits with a trade. A project with other rules could therefore refuse them.

## What the check does

`cargo run --release -p vehicle_probes --features mods --example projects -- frontier`

A player at Haven Dock wants to jump to Ember, and the jump is refused because it is too far. The
player takes the job with the medicine, jumps to Forge and gets 900 credits. A player with the
long-range drive makes the jump to Ember and gets 2,600 credits. In the last part a player shoots a
pirate down and gets 400 credits once.
