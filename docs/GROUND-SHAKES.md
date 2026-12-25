# Shaking ground

Heavy things shake the ground. A krayt dragon's step, its roar and an exploding mine can each shake it, and loose sand comes down where the ground shakes. A mod decides what shakes the ground and how strongly. Without such a mod nothing in the game shakes the ground, and every area looks as it did before.

A shake is only something to see. It changes no rule, it hurts nobody, and it does not move the camera. In a co-op game each player's own computer works it out.

## What a shake is

A shake has a place and three numbers. The numbers have the same names in every file.

| Key | Default | Meaning |
|---|---|---|
| `strength` | none, needed | How hard the ground shakes at the place itself. 1 is the step of an animal of 50 tonnes. 0.5 is half as hard. The most is 4. |
| `reach_m` | none, needed | How far the shake can be felt, in metres. Halfway there it has 56% of its strength, and at this distance it has none. The most is 500. |
| `lasts_s` | 0.3 | How long the ground shakes, in seconds. A step is a short jolt of about 0.3 seconds. A roar can last for several seconds. The most is 30. |

Two shakes that reach the same place at the same time add up.

## What shakes the ground

### A heavy step

A creature's file, `creatures/<model>.toml`, says how much the creature weighs. A creature of 1 tonne or more shakes the ground with each foot that it puts down. The place of the shake is the foot that landed.

```toml
# creatures/c_kraytdragon.toml
weight_kg = 50000
```

The weight alone is enough. The game works out the strength and the reach from it.

| Weight | Strength | Reach |
|---|---|---|
| Under 1 tonne | no shake | |
| 1 tonne | 0.14 | 5 m |
| 5 tonnes | 0.32 | 11 m |
| 50 tonnes | 1 | 35 m |

A foot lands harder in a run and after a jump. The shake then grows by the same factor as the depth of the creature's prints (`docs/CREATURES.md`).

A creature that should shake the ground more or less than its weight says so. `strength = 0` turns the shaking off.

```toml
[step_shake]
strength = 1.5
reach_m = 60
```

### A moment in an animation

The same file ties a shake to a moment in one of the creature's animations. This is how a roar shakes the ground. The moment counts from the start of the animation, so it stays right wherever and whenever the animation plays.

```toml
# creatures/c_kraytdragon.toml

# The roar.
[[shake]]
animation = "ctaunt"  # The animation's name in the model.
at_s = 0.3            # The shake starts this many seconds into it.
bone = "kdb_head"     # The part of the body that the shake comes from.
strength = 1.6
reach_m = 70
lasts_s = 2.4

# The dead dragon's body falls to the ground.
[[shake]]
animation = "cdie"
at_s = 3.37
bone = "kdb_torso"
strength = 2.5
reach_m = 90
lasts_s = 0.8
```

`bone` can be left out. The place of the shake is then where the creature stands. For a large animal the bone matters, because the head of a krayt dragon is many metres away from the middle of its body.

A creature can have as many `[[shake]]` tables as it needs, and one animation can have several. If the animation loops, the shake comes again in each round. The tables work for every animation that the creature plays in the game or that a conversation asks for. They do not work for the separate stunt animations that some of KOTOR's cutscenes bring along.

If two mods have a file for the same creature, only the file of the mod that is loaded later counts.

### An explosion or a script

KOTOR shows an explosion as a visual effect, which is a row of the table `visualeffects.2da`. The file `shakes.toml` in a mod's main folder names the visual effects that shake the ground. An effect is named by its number, which a script uses, or by its name in the column `label`.

```toml
# shakes.toml

# The explosion of the mines in Komad's hunt. A fragmentation grenade
# shows the same effect.
[effect.VFX_FNF_GRENADE_FRAGMENTATION]   # or [effect.3003]
strength = 0.8
reach_m = 30
lasts_s = 0.4
```

The ground then shakes wherever a script shows that effect.

The mines that a character steps on are no visual effects. They are rows of the table `traps.2da`, and the same file names them in the same way:

```toml
[trap.TRAP_FRAGMENTATION_MINE_DEADLY]    # or [trap.5]
strength = 0.6
reach_m = 20
```

A script can shake the ground without an explosion too. The mod adds a row of its own to `visualeffects.2da` that shows nothing, names the row's number in `shakes.toml`, and the script applies the effect at a place:

```c
// The cave trembles.
ApplyEffectAtLocation(DURATION_TYPE_INSTANT, EffectVisualEffect(9100), GetLocation(oCave));
```

The code of a view module (`docs/WASM.md`) does the same with `emit_visual`.

If two mods name the same effect or the same trap, the mod that is loaded later counts.

### The console

The command `shake` shakes the ground where you stand. It is for trying things out.

```
shake
shake 1.5
shake 1.5 70 2.5
shake 1.5 70 2.5 312 295 81
```

The first line is the step of an animal of 50 tonnes. The numbers are the strength, the reach in metres and the seconds. The last three are a place in the area, as X, Y and Z. Every number can be left out from the end.

## What answers

### Falling sand

Falling sand answers in every area that has it (`docs/WEATHER-AND-FOG.md`, "Falling sand"). A moment after the jolt, sand breaks loose along the lip. It falls as a burst and then thins out. A nearer or a stronger shake brings down more. A stream that stood still starts to run.

Two keys in the area's look file, `looks/<area>.toml`, change that:

```toml
[sand_fall]
shake = 1.0           # How much sand a shake brings down. 0 leaves the streams alone.

[[sand_fall.stream]]
from = [312.0, 296.5, 94.0]
to = [313.0, 295.6, 94.0]
ground = 81.5
only_shaken = true    # A dry crack. Sand runs out of it only when the ground shakes.
```

### Other things

Nothing else answers yet. In the engine every shake goes to one place, `kjk_game::ground_shake`. Any system can ask it how strongly the ground shakes at a point now, or shook there a moment ago. Dust from a ceiling, hanging lamps and cloth can use the same shakes later. A mod that shakes the ground today will then move them too, without a change to its files.
