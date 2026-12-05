# Storm Bolt

Storm Bolt is a sample mod for KOTOR 2. It adds one dark side Force power, Storm Bolt. The mod has no script. It tells the engine to cast its new row as Force Lightning at level 2, the level of Force Lightning between Force Shock and Force Storm.

## Storm Bolt

Dark Side Power

Lightning arcs from the caster's hands for as long as the caster holds the power button. Storm Bolt deals the same damage as Force Lightning, but it uses 15 Force points where Force Lightning uses 20.

A Jedi or Sith of the level at which Force Lightning can be picked who knows Force Shock may pick it at level-up. Enemies who know Storm Bolt cast it as they cast Force Lightning.

The game shows Force Lightning's name and description for Storm Bolt, because a Tier-1 mod cannot add text to the game.

## What the mod contains

| File | What it does |
|---|---|
| `mod.toml` | The manifest. The mod's id is `storm-bolt` and it is for KOTOR 2 (`tsl`). It sets `powers = true`, because the mod has a `powers` folder. |
| `records/spells.rec.toml` | One new `spells.2da` row, labelled `STORM_BOLT`. Its columns are copied from Force Lightning. It costs 15 Force points, its prerequisite is Force Shock, and it has no impact script. |
| `powers/storm-bolt.toml` | The power file. It says that the row `STORM_BOLT` casts as the shape `lightning` at level 2. |

## The power file

A file in a mod's `powers` folder lists `[[power]]` entries. Each entry names a row by its label, a shape, and a level from 1 to 3:

```toml
[[power]]
row = "STORM_BOLT"
shape = "lightning"
level = 2
```

The shape decides how the engine casts the row. The `lightning` shape is the shape of Force Shock, Force Lightning and Force Storm, and the level says which of the three the row acts as. At level 1 one use of the power lasts half a second. At levels 2 and 3 the caster can keep the power going by holding the power button. At levels 1 and 2 the lightning strikes the first target in the caster's line of sight. At level 3 it strikes everyone in a cone in front of the caster. The row's own columns still decide its Force point cost, its range and its icon. `docs/modding-sdk/tier1-spec.md` lists every shape a mod row may take.

## Trying it

Check the mod:

```sh
kjk mod check samples/mods/storm-bolt --strict
```

Load it with a profile. This profile puts the mod over the KOTOR 2 install:

```toml
name = "storm-bolt"
game = "tsl"

[[layers]]
name = "base"
kind = "install"

[[layers]]
name = "storm-bolt"
kind = "mod_folder"
path = "samples/mods/storm-bolt"
```

The probe group `kjk sim probes --only "power registry"` loads the mod over the clean install. It compares a cast of Storm Bolt with a cast of Force Lightning, has an enemy cast Storm Bolt, and saves and loads a game in the middle of the channel. It also gives `kjk mod check` a set of bad power files and checks that each is refused.
