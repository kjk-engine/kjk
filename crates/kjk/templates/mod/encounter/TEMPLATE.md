# The template `encounter`

In the games, the player fires a turret of the Ebon Hawk while the ship flies along a fixed path. The template `encounter` makes a mod that puts another fight in the place of that one. The player steers the Ebon Hawk freely, and the companions fire its two turrets.

The story goes on as before. The scripts of the area hear about each enemy that is out of action. When the last one is, they start the next part of the story. When the players' ship is out of action, they end the game.

## The files

| File | What it does |
| --- | --- |
| `records/fight.rec.toml` | The fight. It has the areas of the game, the ship of the players and the groups of other ships. |
| `records/fighter.rec.toml` | The fighter of the enemies, how it flies and how its pilot shoots. |

## What to change first

1. The groups of ships in `records/fight.rec.toml`. To give the players help, add a group with `side = "ally"`. Those ships come behind the ship of the players and fly with it.
2. The seat of the first player. With `seat = "gunner_top"` under `[fields.ship]`, the player fires the upper turret and the ship flies by itself.
3. The ship of the players. Write the name of its record into `ship`. Every vehicle with a seat that steers it works. The template `ship` makes such a ship.
4. The areas in `replaces`. An area that is not in the list keeps the turret fight of the game. Two mods cannot replace the same fight.

`docs/VEHICLES.md` in kjk's source code describes every field.

## See the result

`kjk mod check .` says when a name or a value is wrong. `kjk mod fight .` plays the fight five times without a player and without the game, and prints how each one went. The ship of the players flies by itself, and its crew fires the turrets. A good player does better than that.

To play the fight, start the game in its area with a profile that has the mod. The first command is for KOTOR, and the second one is for KOTOR II. Write the name of the profile in place of PROFILE.

```sh
kjk --profile PROFILE play --stage m12ab --global K_KOTOR_MASTER=10
kjk --profile PROFILE play --stage 421dxn
```
