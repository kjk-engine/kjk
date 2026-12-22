# Sky files

A sky file describes the sky of one area. It is `sky/<module>.toml` in a mod of the profile. It owns the area's suns and moons and the colour of its soft light. An area without a sky file is lit and drawn as before.

The latest mod in the load order that has the file wins, with its whole file. kjk Studio reads it again when it is saved. The suns then move at once, and the area is not loaded again.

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

## The calculated sky

With `draw = "calculated"` the game works out the sky from its air and its suns, and draws it in place of the sky rooms that `replaces` names. It does so under Enhanced lighting only. Classic lighting keeps KOTOR's sky. Without the key, or with `draw = "original"`, the game's own sky stays.

```toml
draw = "calculated"
replaces = ["m18aa_05a"]

[[sun]]
toward = [0.444, -0.289, 0.848]
colour = [0.743, 0.662, 0.532]
size_deg = 1.1                       # how wide its disc is seen, in degrees; its light on the ground stays
brightness = 40.0                    # the disc against its light on a surface
disc_colour = [1.0, 0.97, 0.9]       # the disc and its glare, or the hue of `colour` without it
halo = 0.03                          # the tight halo at the disc's edge, against the disc
halo_widths = 0.5                    # how far from the edge the halo falls to a third, in widths of the disc
glow = 0.02                          # the wide glow around the disc, against the disc
glow_widths = 2.0                    # how far from the middle the glow falls to half, in widths of the disc

[air]
gas = 1.0                            # the gas that makes a sky blue
gas_colour = [1.0, 1.0, 1.0]         # what the gas's colour is times
gas_height_km = 8.0
dust = 4.0
dust_colour = [0.97, 0.90, 0.78]     # the share of each colour the dust scatters
dust_height_km = 0.8
dust_forward = 0.76                  # more makes a brighter, smaller haze around the suns
coarse_dust = 0.0                    # the share of the dust's light that coarse grains send almost straight on
coarse_forward = 0.93                # more makes that glare brighter and smaller
ozone = 1.5                          # deepens the blue overhead
brightness = 1.0                     # the sky against the suns' light
white_suns = 0.0                     # 1 lights the air with white suns, whatever their light on the ground
planet_km = 6360.0

[ground]
colour = [0.80, 0.68, 0.45]          # the flat ground from the area to the horizon
veil_deg = 0.0                       # how far below the horizon dust hides it

[top]
colour = [0.09, 0.20, 0.52]          # what the sky shows straight up at a strength of 1
strength = 0.6                       # 0 keeps the calculated colour
reach = 0.5                          # a higher number keeps the pull closer to the top

[zenith]
colour = [0.03, 0.06, 0.16]          # what the clear sky shows high up at a strength of 1
strength = 0.0                       # 0 leaves the sky high up as it is
from_deg = 15.0                      # the height over the horizon where this pull starts
full_deg = 60.0                      # and where it is whole

[horizon]
colour = [0.86, 0.80, 0.68]
strength = 0.5
height_deg = 5.0                     # how high the pull reaches
```

`gas`, `dust` and `ozone` are 1 for the air of the Earth. `[zenith]` is pulled after `[top]` and `[horizon]`, and it darkens the clear sky only. The light that the air scatters around the suns stays. Every key has a default, so a file may set only a few.

The suns' colours are what the area's surfaces show. The air has already taken its share of that light, so the sky is worked out from a stronger sun above the air. A sun close to the horizon would need an endless light there, so the air is taken to let through a tenth at least.

The ground beyond the area is a flat plain that is lit by the suns and veiled by the air. It stands in for the far land that KOTOR paints on its sky rooms.

`game_sky` works the air out into four small tables on the graphics card, after Hillaire's method (EGSR 2020). It makes a table again only when a number it depends on has changed. A sky that stands still costs one texture read for each pixel of sky. A moving sun makes two of the tables again in each frame.

The sky writes no depth. Every other pass sees empty sky there.

## In kjk Studio

The Sky window has a control for every key. It opens from the Lighting menu. A change shows in the drawn area at once, and the area is not loaded again. Save sky writes `sky/<module>.toml` into the project. When the sky file comes from another mod, the project gets a file of its own with that mod's preset filled in, and the other mod's file is not changed.

## Who owns the suns

`sky_now::SkyNow` holds the suns while the game runs. Every system that lights, shades or draws by a sun asks it each frame with `SkyNow::suns`. A sun may therefore move from one frame to the next. Whatever moves a sun calls `SkyNow::set_suns`.

A system that must store work done for a sun's place keeps that place, and compares it with `sky_now::has_moved`. The fog's shadow map is drawn again when the sun has moved by half a degree. The grass in rooms without a lightmap takes new colours after two degrees.

Each reader has a name in `sky_now::Reader`. The state dump lists the readers under `sky`, and says which of them have not read the suns since they last changed. Particles read the suns each time one is lit and keep nothing, so they are listed as idle and not as stale when none was lit.

The suns come from the first of these that exists:

1. The area's sky file.
2. The suns that the area's bake holds.
3. The game's own lamps that are at least 100 m wide.

Classic lighting does not read sky files.

## The bake

`kjk detail-bake`, `tools/light-kinds/bake.sh` and kjk Studio take the suns and the soft light from the sky file when the area has one. The light file keeps the lamps, the room levels and how the bake works. When its `[bake.sun]` still names suns, the sky file wins, the log says so, and kjk Studio lists it as a problem. `skylights` stays in `[bake.sun]`.

A bake writes the sky it was made for into `sky.txt`. When the sky file later differs, the log and kjk Studio say what differs. The bake is still shown. A bake without `sky.txt` is shown as it is.
