# Sky files

A sky file describes the sky of one area. It is `sky/<module>.toml` in a mod of the profile. It owns the area's suns and moons and the colour of its soft light. An area without a sky file is lit and drawn as before.

The latest mod in the load order that has the file wins, with its whole file. A development build and kjk Studio read it again when it is saved. The suns then move at once, and the area is not loaded again.

## Keys

```toml
like = "desert"                      # a preset of this mod's sky/presets.toml
soft_light = [0.166, 0.137, 0.115]   # what a surface that sees the whole sky shows of it
shadow_width = 0.01                  # half the width of each sun for the bake, in radians

[[sun]]
toward = [0.444, -0.289, 0.848]      # the way toward it, in game space (Z is up)
colour = [0.743, 0.662, 0.532]       # what a surface that faces it shows of it
```

- `[[moon]]` takes the same keys as `[[sun]]`. An area has two suns and moons at most, because the shaders have room for two lights with shadows.
- Colours are stored levels. The linear light is the level to the power 2.2, as in `[bake.sun]` of a light file.
- `like` names a table of `sky/presets.toml` in the same mod. The preset fills in what the file leaves out, table by table. A list such as `[[sun]]` is taken whole from the file or from the preset.
- A key that the game does not know is an error, so that a mistyped key is not missed. The last file that parsed stays in use.

## Who owns the suns

`sky_now::SkyNow` holds the suns while the game runs. Every system that lights, shades or draws by a sun asks it each frame with `SkyNow::suns`. A sun may therefore move from one frame to the next. Whatever moves a sun calls `SkyNow::set_suns`.

A system that must store work done for a sun's place keeps that place, and compares it with `sky_now::has_moved`. The fog's shadow map is drawn again when the sun has moved by half a degree. The grass in rooms without a lightmap takes new colours after two degrees.

Each reader has a name in `sky_now::Reader`. The state dump lists the readers under `sky`, and says which of them have not read the suns since they last changed.

The suns come from the first of these that exists:

1. The area's sky file.
2. The suns that the area's bake holds.
3. The game's own lamps that are at least 100 m wide.

Classic lighting does not read sky files.

## The bake

`kjk detail-bake`, `tools/light-kinds/bake.sh` and kjk Studio take the suns and the soft light from the sky file when the area has one. The light file keeps the lamps, the room levels and how the bake works. When its `[bake.sun]` still names suns, the sky file wins, the log says so, and kjk Studio lists it as a problem. `skylights` stays in `[bake.sun]`.

A bake writes the sky it was made for into `sky.txt`. When the sky file later differs, the log and kjk Studio say what differs. The bake is still shown. A bake without `sky.txt` is shown as it is.
