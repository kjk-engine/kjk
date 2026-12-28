# Sky files

A sky file describes the sky of one area. It is `sky/<module>.toml` in a mod of the profile. It owns the area's suns and moons and the colour of its soft light. An area without a sky file is lit and drawn as before.

The latest mod in the load order that has the file wins, with its whole file. kjk Studio reads it again when it is saved. The suns then move at once, and the area is not loaded again.

## Keys

```toml
like = "desert"                      # a preset of this mod's sky/presets.toml
soft_light = [0.166, 0.137, 0.115]   # what a surface that sees the whole sky shows of it
fog_colour = [0.80, 0.63, 0.44]      # the colour of the area's fog under this sky; without it the area's own
shadow_width = 0.01                  # half the width of each sun for the bake, in radians

[[sun]]
toward = [0.444, -0.289, 0.848]      # the way toward it, in game space (Z is up)
colour = [0.743, 0.662, 0.532]       # what a surface that faces it shows of it
```

- `[[moon]]` takes the same keys as `[[sun]]`. An area has two suns and moons at most, because the shaders have room for two lights with shadows. A moon that is only seen is a `[[body]]` (see "Moons and planets that are only seen").
- Colours are stored levels. The linear light is the level to the power 2.2, as in `[bake.sun]` of a light file.
- `like` names a table of `sky/presets.toml` in the same mod. The preset fills in what the file leaves out, table by table. A list such as `[[sun]]` is taken whole from the file or from the preset.
- A key that the game does not know is an error, so that a mistyped key is not missed. The last file that parsed stays in use.

## A sun that shines through a fan

A strong lamp far above a room is a sun too. When it shines through a turning fan, `[sun.stencil]` after the first `[[sun]]` gives the fan's shape, and the shadow of its blades turns over everything the sun lights.

```toml
[sun.stencil]
mesh = "fanbladez01"     # the node of the room's mesh that turns; the shadow has its middle and its turn
blades = 8
reach = 4.0              # how far the blades reach from the middle, in metres; past `opening`, no thin ring of light stays around them
hub = 0.5                # the radius of the hub
hub_half_width = 0.28    # half a blade's width at the hub
half_width = 0.62        # half a blade's width at its widest
widest_from = 2.4        # how far from the middle it is at its widest
opening = 3.7            # the radius of the opening the fan hangs in; no light passes outside it
```

- `shadow_width` also says how fast the edges of the shadow get softer below the fan.
- The room's light must be baked with `kjk detail-bake --indirect-sun --open-sky`, and without the fan. Without `--open-sky` the bake takes the roof's opening for a skylight and lights the whole room from it. The bake then stores how much of the sun each point sees, and the game draws the sun and the shadow live.
- A placeable must take the probes' light. A bake with `--placeable-light` gives it stored light, which leaves the live sun out. In an area with a split bake (`SPLIT-LIGHT.md`) such a placeable takes the live sun too.
- The dust in the air does not show the shadow.
- Only the first sun can have a stencil. An area gets the shader code for it when it loads.

## The calculated sky

With `draw = "calculated"` the game works out the sky from its air and its suns, and draws it in place of the sky rooms that `replaces` names. It does so under Enhanced lighting only. Classic lighting keeps KOTOR's sky. Without the key, or with `draw = "original"`, the game's own sky stays.

```toml
draw = "calculated"
replaces = ["m18aa_05a"]
no_glow = ["lta_town01"]             # textures of the rooms that KOTOR lets glow, and that take the area's light instead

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
high_dust = 0.0                      # a second layer of dust high up; 0 leaves it out
high_dust_colour = [1.0, 1.0, 1.0]   # the share of each colour it scatters; it absorbs the rest
high_dust_height_km = 10.0           # where it is thickest
high_dust_depth_km = 2.0             # how far above and below that it ends
high_dust_forward = 0.7              # as `dust_forward`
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

[stars]
brightness = 0.0                     # the light of the brightest star; 0 draws none
amount = 0.2                         # how many stars, from 0 to 1
band = 0.0                           # the light of the galaxy's band
from_deg = 12.0                      # how far over the horizon the air dims them

[night_eye]
strength = 0.75                      # how far dark places lose their colour at night; 0 turns it off
colour = [0.60, 0.74, 1.0]           # the hue of what the eye sees in the dark
```

`gas`, `dust` and `ozone` are 1 for the air of the Earth. Low dust that absorbs green and blue gives a dark, reddish horizon under a low sun. `high_dust` pales the sky high up and leaves the horizon to the low dust. It is measured against the Earth's dust at the ground. `[zenith]` is pulled after `[top]` and `[horizon]`, and it darkens the clear sky only. The light that the air scatters around the suns stays. Every key has a default, so a file may set only a few.

### Moons and planets that are only seen

A `[[body]]` stands in a calculated sky and gives the area no light. An area may have any number of them. The bake does not know them, so adding or moving one never makes a bake out of date.

```toml
[[body]]
toward = [-0.60, 0.55, 0.58]         # the way toward it, in game space
size_deg = 3.0                       # how wide it is seen, in degrees; 0.53 by default, as the Earth's moon
colour = [0.70, 0.70, 0.78]          # the level its lit side shows
lit_from = [0.1, -0.4, 0.9]          # the way from it toward its light; without it the first sun lights it
dark_side = 0.0                      # the share of its light that its dark side shows too
plains = 0.35                        # the share of its face that dark plains cover, about; 0 leaves none
plains_colour = [0.73, 0.74, 0.78]   # what the plains show, against `colour`
craters = 1.0                        # how many craters it has; the Earth's moon is 1, and 0 leaves none
relief = 1.0                         # how high its ground stands; the Earth's moon is 1, and 0 is flat
wear = 0.0                           # how far time has worn the craters down; a worn moon has no bright rays
cracks = 0.0                         # how many long, fine cracks run through its ice; 0 is a moon of rock, and 1 is like Europa
seed = 1                             # another whole number gives another face; without it, the body's place in the file
```

- Without `lit_from` the body has the phase that its place and the sun's give it, and the phase changes when the sun moves. `lit_from` sets the phase by hand, for example to keep a crescent far from the sun.
- `colour` is added to the sky in front of it, so by day the dark side has the colour of the sky.
- `colour` is what arrives at the ground. The game does not dim or redden a body that stands low over the horizon, so give such a body the colour it should show.
- The game makes the face of each body once, as a small picture, when the area loads or when its size, `plains`, `craters`, `relief`, `wear`, `cracks` or `seed` changes. This runs in the background, and the body is a plain ball until its picture is ready. The game lights the picture from where the sun stands, so the phase can change without a new picture.
- The lit side is shaded as the Earth's moon is, which is covered in dust. A full moon is almost evenly bright, and craters throw the longest shades where day meets night. `[[moon]]`, which gives light, keeps its simpler face.
- `plains_colour` is also the colour of the cracks. A moon of ice has few craters, no plains and a light surface, such as `craters = 0.1`, `plains = 0`, `wear = 0.85` and `cracks = 1`.
- A body hides the stars behind it, and a later body of the file stands in front of an earlier one. The discs of the suns are drawn over all bodies.
- The ground hides the part of a body that is below the horizon.

### Clouds

`[clouds]` gives a calculated sky clouds. They are drawn under Enhanced lighting, in front of the suns, the moons and the stars. An area without the table runs none of the clouds' passes and has none of their pictures.

A file needs only a `kind`. Each kind starts from its own numbers, and each number has a key. A preset in `sky/presets.toml` can hold the long form.

```toml
[clouds]
kind = "heaps"           # banks, heaps, blanket or storm
seed = 1                 # another whole number gives other clouds
cover = 0.4              # how much of the sky they take, from 0 to 1; not for banks
base_m = 1250            # how high they hang
height_m = 2300          # how tall the tallest stand
density = 1.0            # how thick the cloud is, against its kind
detail = 1.15            # how dark the creases are; 0 is the calculated light
base_light = 0.3         # how much brighter the bases are than the calculated light
wind = [12.0, 5.0]       # metres a second toward east and north, up where the clouds are
change = 1.4             # how fast their bumps change, in metres a second
brightness = 1.0         # the suns' light on the clouds against their light on the land
sun_colour = [1.0, 0.85, 0.64]  # the hue of the first sun's light on them, or the sun's own without it
soft_light = 1.0         # the light of the sky and the land on them; less makes darker clouds
shade = 1.0              # how much of the suns' light their shade takes from the land

[clouds.thin]            # the flat, high layer; without the table there is none
amount = 1.0             # how thick it is
height_m = 7000
streak_deg = -95         # the way its streaks run, counterclockwise from east
size_m = 34000           # how large its pattern is
sun_side = 0.0           # 1 keeps it on the first sun's side of the sky
fill = 0.02              # more closes its gaps
broad = 0.0              # from fine threads (0) to broad veils (1)
```

The kinds are:

- `banks`: long, shallow clouds. Each is placed by hand with a `[[clouds.bank]]`.
- `heaps`: separate clouds with flat bases.
- `blanket`: one closed cover with thinner and thicker places.
- `storm`: a heavy, uneven cover with one opening.

```toml
[[clouds.bank]]          # 24 at most
bearing_deg = -119       # where it stands, counterclockwise from east
distance_m = 11200
wide_deg = 46
deep_m = 3000            # from its near side to its far one
height_m = 550
density = 1.0            # against the density of all the clouds
```

These keys shape all the clouds of an area. The numbers are those of `heaps`.

| Key | Number | What it sets |
|---|---|---|
| `edge_m` | 55 | How soft the edges are. |
| `bumps_m` | 460 | How far the bumps reach out of the tops. |
| `base_bumps_m` | 50 | How far they reach out of the bases. |
| `bump_size_m` | 4600 | How large the bumps are. |
| `fine_size_m` | 1150 | How large the small bumps on them are. |
| `stretch` | 1 | How much longer the bumps are along the wind than across it. |
| `haze_m` | 46000 | How far away the air hides most of a cloud. |
| `repeat_m` | 72000 | How far away the same clouds come again. |

**Time.** Where the clouds stand follows from the file and the game's shared time alone, so all players of a session see the same sky. The console's `anim SECONDS` holds the clouds, and so does the variable `KJK_CLOUD_SECONDS`. Use one of them for pictures that are compared. `KJK_CLOUD_SPEED=20` makes the clouds drift 20 times as fast, and `KJK_CLOUD_START=600` starts them 600 seconds later.

**How they are drawn.** The game follows rays through the thick clouds into a round picture of the whole sky, 2048 pixels wide. It makes 1 of 64 pixels in each frame. It keeps three pictures: two are shown, one going over into the other, while the third is made. The sky's shader moves the shown pictures by the wind and by the way the player went since they were made. The pictures hold how strongly a cloud answers each sun, the sky and the land, and no colours. The colours are multiplied in when the sky is drawn. The thin layer is worked out for each pixel of sky. All of it takes about 180 MB on the graphics card.

**The clouds' light on the land.**

- A map of 4096 m around the middle of the area holds what the clouds let through of each sun. Its cells are 16 m wide. It moves with the clouds in every frame. Rooms, placeables, people and plants multiply each sun's direct light by it (`first_sun` and `second_sun` in `odyssey_cloud_shade.wesl`, `ground_light` in `grass.wesl`). This works with ray tracing and without it.
- `SkyNow::set_clouds` gets the mean shade and what the clouds change of the sky's light. In an area with a split bake (`SPLIT-LIGHT.md`) the baked light follows slowly, in steps of 2%.
- An area whose lightmaps hold the suns' direct light, as an old bake does, keeps that part of the light under a cloud.
- An area's shaders hold the code for the shade only when its clouds shade the land. When kjk Studio adds the first clouds to an area that is open, the shade shows after the area is loaded again.

Water, reflections, particles, light beams and far trees do not know the clouds yet. kjk Studio has no controls for them yet.

### The night eye

In the dark, the eye hardly tells colours apart, and it takes blue-green light much better than red. An area with a calculated sky shows this in its final picture. The darker a pixel is, the more it loses its colour and shifts toward `[night_eye]`'s hue. Lamps, lightsabers and lit doorways keep their colours, and so does what is blue already, such as the night sky.

The strength follows from the light that the suns, the moons and the soft light give now. By day it is 0, and it rises by itself as the suns go down.

The suns' colours are what the area's surfaces show. The air has already taken its share of that light, so the sky is worked out from a stronger sun above the air. A sun close to the horizon would need an endless light there, so the air is taken to let through a tenth at least.

The ground beyond the area is a flat plain that is lit by the suns and veiled by the air. It stands in for the far land that KOTOR paints on its sky rooms.

`game_sky` works the air out into four small tables on the graphics card, after Hillaire's method (EGSR 2020). It makes a table again only when a number it depends on has changed. A sky that stands still costs one texture read for each pixel of sky. A moving sun makes two of the tables again in each frame.

The sky writes no depth. Every other pass sees empty sky there.

## Ships

A sky file can have ships that fly over the area. They only decorate: the simulation never sees them. The game draws them under Enhanced lighting.

A `[[ship]]` is a kind of ship, and a `[[lane]]` is a path that ships of one or more kinds fly on.

```toml
[[ship]]
name = "freighter"
model = "m18aa_05a/shipsstuff01009+shipsstuff01010"   # a room of the game and its meshes' nodes
glint = 1.0                          # how strongly its metal reflects the sky and flashes in the suns; 0 is a dull ship

[[lane]]
name = "to the port"
ships = ["freighter"]                # the kinds; the lane's ships take them in turn, so two kinds need a `count` of 2
points = [[15000, 7000, 1500], [3200, 2300, 420], [-500, 900, 45]]
speed = 190.0                        # metres a second; below 0 they fly the other way
end_speed = 70.0                     # what it slows down or speeds up to, evenly
rest_s = 40.0                        # how long none is in the air after each flight
fade_m = 2500.0                      # over how many metres it comes out of the haze
fade_end_m = 40.0                    # and goes into it at its end
```

**The path of a lane** is either a list of `points` or an ellipse. An ellipse has a `centre`, a `radius_x` and a `radius_y`.

**A lane with `points` alone is a real flight.** The points are the corners of a flight plan: straight legs, joined by turns. A turn is as wide as the speed asks for at the largest bank, so a ship passes inside the point and not through it. The nose always points along the path, and the ship leans into each turn.

- `bank_deg` is the largest bank, 30 degrees by default. At 30 degrees a turn at 70 m/s has a radius of 870 m, and at 190 m/s one of 6.4 km. kjk Studio says so when a turn has no room.
- `closed = true` leads from the last point back to the first. `count` puts that many ships on the lane, evenly spaced.
- `delay_s` starts the lane later, so that several lanes do not start together.
- `wing` puts that many ships into each flight, in a loose formation, `wing_gap_m` metres apart.
- An open lane should start and end where no player can see it: far away, with a fade, or behind something.

**A lane with `times` follows its points exactly**, straight from one to the next. `kjk sky-ships` writes such lanes.

- `times` gives each point the second at which a ship is there, from 0. `speed` is then a factor of those times, and 1 by default.
- `turns` gives each point the ship's turn as a quaternion (x, y, z, w). Without it a ship faces the way it flies.
- The path is closed when its last point is its first. A ship on an open path starts again at its first point.

For every lane:

- `on = false` keeps the lane in the file, and no ship flies on it.
- `height` is added to every point, in metres.
- `vary_spacing`, `vary_speed`, `vary_size` and `vary_radius` make the ships of a lane uneven, each as a share from 0 to 1. `vary_height` does so in metres. All are 0 by default.

**A ship** is a `model`, a glowing streak, or both.

A `model` is one of these:

- A name such as `"hauler"`. The game then reads `ships/hauler.glb` from the mod. The nose is +Y, up is +Z, and one unit is a metre at `size = 1`. Each mesh needs normals, UVs and a material that is named after its texture. A mesh whose extras have `far = true` belongs to a lighter version, which the game draws while the ship is less than 26 pixels long. The texture's alpha says how much of the surface is bare metal, from 0 for paint to 1 for a mirror.
- Meshes of one of the area's rooms, as `room/node+node`. `kjk sky-ships` writes such models.

| Key | Default | What it sets |
|---|---|---|
| `size` | 1 | The model's size, against its own. |
| `glint` | 0 | How strongly its metal reflects the sky and flashes in the suns. |
| `streak_colour` | none | The colour of the streak. Without it the ship has none. |
| `streak_length`, `streak_width` | 22, 1.5 | The streak's size, in metres. |
| `streak_alpha` | 0.95 | How bright the streak is. |
| `streak_from_m` | 0 | How far away the model has become its streak, in metres. 0 keeps the model. |
| `streak_at_night` | false | With `true` the streak takes the model's place while no sun is over the horizon. |
| `trail_length` | 0 | How far a trail reaches behind the ship, in metres. 0 leaves none. |
| `trail_width`, `trail_end_width` | 0.6, 4 | The trail's width at the ship and at its end, in metres. |
| `trail_gap` | 0 | How far behind the hull the trail starts, in metres. |
| `trail_spread` | 0.7 | Less widens the trail right behind the ship, more only at its end. |
| `trail_fade` | 1.5 | More makes the trail fade sooner. |
| `trail_waver` | 0.3 | How far the wind of the look file bends the trail's end, in metres for each metre a second. |
| `trail_density` | 0.4 | How thick the trail is right behind the ship. |
| `trail_colour` | 0.9 0.9 0.9 | The share of each colour that the trail scatters, up to 1. |

A trail is worked out from the lane and the time alone, so it is the same after a pause or a jump in time. It is brightest when one looks through it toward a sun.

A sky that takes the place of a room of the game also hides the ships that KOTOR flies in that room. This command reads them out of the room and writes them as lanes on their exact paths, within 5 cm:

```sh
kjk sky-ships tat_m18aa --rooms m18aa_05a --out ships.toml
```

Copy the tables into the area's sky file. They name the game's own meshes and hold no copy of them.

The `[[traffic]]` entries of a look file (`docs/WEATHER-AND-FOG.md`) are drawn by the same code, as lanes of streaks.

## In kjk Studio

The Sky window has two tabs. **Traffic** lists the lanes and has a control for each number of the chosen lane and of its ships. While it is open, the view shows every lane, and the chosen lane has a handle on each point. Drag a handle to move the point level. Hold Shift to move it up or down.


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
