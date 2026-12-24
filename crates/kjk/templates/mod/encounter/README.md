# {{NAME}} (`{{ID}}`)

In `{{GAME}}` the player fires a turret of the Ebon Hawk while the ship flies along a
fixed path. This mod puts another fight in the place of that one. The player steers the
Ebon Hawk freely, and the companions fire its two turrets.

- `records/fight.rec.toml` is the fight. It names the modules of the game, the ship of
  the players and the groups of other ships.
- `records/fighter.rec.toml` has the fighter of the enemies, how it flies and how its
  pilot shoots.

The story goes on as before. The scripts of the module hear about each enemy that is out
of action. When the last one is, they start the next part of the story. When the
players' ship is out of action, they end the game.

Check the mod after each change. An error names the file and the field, and it says
which values are allowed.

```sh
kjk mod check .
```

This command plays the fight five times without a player, and prints how each one went.
The ship of the players flies by itself, and its crew fires the turrets. A good player
does better than that.

```sh
kjk mod fight .
```

To try the fight, add the mod to a profile and start the game in the module of the
fight.

```sh
{{FIGHT_COMMAND}}
```

## Other fights

- To let the first player fire the upper turret, write `seat = "gunner_top"` under
  `[fields.ship]`. The ship then flies by itself.
- To give the players help, add a group with `side = "ally"`. Those ships come behind the
  ship of the players and fly with it.
- To use another ship, write its id under `ship`. Every vehicle with a seat that steers
  it works. `kjk mod new my_ship --template ship` makes a mod with such a ship.
- To keep the turret fight of a module, take the name of the module out of `replaces`.
  Two mods cannot replace the same fight.

The page `docs/VEHICLES.md` of kjk describes every field.
