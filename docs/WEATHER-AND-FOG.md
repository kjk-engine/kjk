# Weather and fog from look files

An area's look file can give the area its own air and weather. The look file is `looks/<module>.toml` in a mod of the profile, a mod folder or a packed mod. When several mods have one, the latest in the load order wins. `docs/TEXTURE-MAPS.md` describes the same file's keys for texture maps.

The game reads the look file once, when its area loads. A look file sets the area's air and weather only when it has at least one of the keys or tables below. A look file that tunes only texture maps leaves the area's fog, weather and materials as the area file makes them. An area without a look file is drawn exactly as before. Until an area whose look file sets air or weather loads, the game compiles none of the passes below. The falling rain and the runoff are drawn only when the game starts with their material plugins. kjk Studio always does. `kjk play` and the other runs do when a mod of their profile has a look file with rain (a `[rain]` table with drops), or when the area they start in has such a look file, as `kjk module --profile` does. A look file that only tunes texture maps adds no material plugin. A player who picks such a profile later in the menu sees the fog, the puddles and the wet surfaces at once, and the falling rain and the runoff after starting the game again.

Everything here is drawn only for the view. The game's rules never read it.

Positions are in game coordinates, in metres, unless a key says Bevy's Y. Bevy's Y is the game's Z, the height.

## The camera

| Key | Default | What it sets |
|---|---|---|
| `view_far` | 1000 | The camera's far plane in the area, in metres, from 100 to 20,000. A sky dome farther than 1,000 m needs it. The Refugee Landing Pad's dome stands about 1,105 m away. |

## Distance fog and the fog of low ground

These keys sit at the top level of the file.

| Key | Default | What it sets |
|---|---|---|
| `fog_color` (or `fog_colour`) | the area file's | The distance fog's colour, three numbers from 0 to 1. The world is also cleared to it. |
| `fog_near`, `fog_far` | the area file's | The distances in metres where the distance fog starts and where it is whole. |
| `height_fog_density` | 0 | How dense the fog is that fills low ground, such as a pit. 0 turns it off. |
| `height_fog_floor_y` | 0 | The height in Bevy's Y, metres, under which that fog lies. |
| `sky_fog_start`, `sky_fog_end` | none | Past `sky_fog_start` metres from the camera, the fog of low ground gives way to a thinner fog, and past `sky_fog_end` only that thinner fog is left. Set both to use it. Without them the fog of low ground thickens with distance everywhere. |
| `sky_fog_most` | 1 | The most fog the far sky keeps past `sky_fog_end`, from 0 to 1. |
| `sky_mist` | 0 | How much the sky drawn on the area's sky rooms (`sky_rooms`, lit by `sky_light`) gives way to the distance fog's colour near the horizon, from 0 to 1. A sky room takes no fog of its own, so without it the low sky glares at twice the sky's mean (under `sky_horizon` 4) through every far opening. In rain, the camera sees the low sky through kilometres of mist. At 1 the horizon shows the fog's colour, and the share falls off as e^(-6 z) toward the zenith, where z is the height of the view's way over the horizon. 0 draws as before. |
| `sky_unlit` | false | Whether the area's sky rooms (`sky_rooms`) are drawn unlit under a bake, from their texture alone, as Enhanced lighting draws them. Without it, a sky room's walls that have no lightmap are lit as a room's other flat meshes are. Under the Dune Sea's bake each wall of its sky box then took a tint of its own, with hard seams between the walls. |
| `shadow_rooms` | none | The rooms, by their names or the beginnings of their names, that stop traced light although they have no floor of their own. The game takes a room without a floor in the walkmesh for a backdrop, and traced light passes through it. The Eastern Dune Sea (`tat_m18ac`) needs it, because KOTOR keeps that area's whole walkmesh in two rooms and its dunes in a third. |

## Puddles and wet surfaces

| Key | Default | What it sets |
|---|---|---|
| `water_amount` | 0 | How much of the floor under open sky the puddles cover, from 0 to 1, at the look file's own rain. Only a room's floor takes puddles. |
| `puddle_band` | 0 | How far above or below `height_fog_floor_y` puddles still form, in metres. 0 lets them form at any height. |
| `dry_floor_roughness` | 0 | The least roughness of a room's floor where no puddle lies, from 0 to 1, so the floor between the puddles asks for no reflection. 0 keeps every floor's own roughness. |
| `wetness` | 1 with rain, 0 without | How wet the surfaces under open sky are, from 0 to 1. A look file has rain when its `[rain]` table has drops. |
| `damp` | 0 | The least wetness of every surface, from 0 to 1, whatever the weather and under cover too. A damp cave sets it, so its rock and soil look wet even when it does not rain. The rain only makes a surface wetter than this. |
| `wet_darken` | 0.40 | The share of its colour the most porous surface keeps when wet, from 0.1 to 1. |
| `wet_highlight` | 4.0 | How bright the lights' highlights on the film of water are, from 0 to 16. |
| `wet_streaks` | 1.0 | How strongly water runs down walls and hulls in streaks, from 0 to 2. |
| `wet_sheen` | 0 | How strongly wet ground keeps a broad, blurred reflection where its film of water thins, from 0 to 1. Under `wet_film_follows`, the film thins on rough ground from 6 m away and in the hollows from 3 m away, so far mud loses its gloss. With `wet_sheen`, that ground still mirrors what lies along a grazing view, such as a lit cave mouth, blurred as a roughness of 0.3 blurs it and with no highlights. The water standing in a print's bottom then mirrors as a puddle does. With it, the puddles and the film also ask the reflections for the share of the surface their water covers, and leave the rise toward grazing angles to the water's Fresnel term of the area's reflection file (`env/<area>.toml`'s `water_fresnel`), so it is not counted twice. Set both together. 0 draws as before. |

When the area loads, the game draws a top-down map of every roof, awning and parked ship, so that nothing under cover gets wet or rained on.

## Rain

The `[rain]` table turns rain on. Rain falls only inside the `[[rain_zone]]` boxes, each given by its `min` and `max` corners. The game takes at most 8 zones. A `[rain]` table whose `count` is 0 has no rain: no drops, no rain map, no splashes, no runoff and no wet surfaces. When the file sets no other weather or fog key, the area is drawn as an area without a look file.

### `[rain]`

| Key | Default | What it sets |
|---|---|---|
| `count`, `near_count`, `far_count` | 16000, 1500, 8000 | The drops of the middle layer, the near layer and the far haze of rain, at a rain amount of 1. |
| `rain_intensity` | 1 | The rain the file is tuned for, from 0 (stopped) to 1 (a downpour). The counts above are scaled to it: 2.5 times at 1, once at 0.6, and 0.2 times at 0.25. |
| `radius`, `height` | 16, 24 | Half the middle layer's width round the camera, and its height, in metres. |
| `speed` | 15 | How fast a drop falls, in metres a second. |
| `wind` | 1.4, 0.8 | The wind the drops drift with, two numbers in metres a second. The `[weather]` table's `wind` takes its place. |
| `streak` | 1/30 | How long a drop's streak lasts on the screen, in seconds. |
| `width`, `alpha`, `tint` | 0.004, 0.18, 0.65 0.78 0.86 | A middle-layer drop's width in metres, how much it hides, and its colour. |
| `ambient` | 0.02 0.022 0.026 | The light every drop has, lit or not. |
| `light_gain`, `cone_gain` | 1, 1 | How strongly the area's lamps and the light cones light the drops. |
| `haze` | 10 | How bright the far haze of rain is against the middle layer. |
| `light` | `grid` | Where the drops take their light from where the fog grid runs: `grid` from the grid's light in the air, `screen` from the frame drawn round each drop. Without a fog grid the drops take the frame's light either way. |
| `surround` | 30 | How much light a drop takes from the frame round it. |
| `surround_reach` | 0.03 | How far round a drop the frame is read, as a share of the screen. |
| `surround_behind` | 15 | How many metres behind a drop the frame's light still counts. |
| `surround_cap` | 1 | The most light a drop takes from the frame. |
| `surround_near`, `surround_far`, `surround_floor` | 1, 0.1, 0 | The share of the frame's light that the near layer, the far haze and the floors under the drops give. |
| `light_falloff` | 1.5 | How fast a lamp's light on the drops falls off with distance. |
| `near_gain`, `near_width` | 0.6, 1.2 | How much brighter and how much wider a drop near the camera is. |
| `grid_light` | 1 | How bright the fog grid's light makes a drop, against `light_gain`. |
| `grid_surround` | 0 | The share of the frame's light a drop keeps when the fog grid lights it, from 0 to 1. |

### `[[rain_zone]]`

| Key | What it sets |
|---|---|
| `min`, `max` | Two corners of a box where rain falls. |

### `[rain_splashes]`

The drops splash on the floor and in the puddles. Splashes need Enhanced lighting, and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. In dry weather no splash lands and the pass asks for no prepass.

| Key | Default | What it sets |
|---|---|---|
| `rate` | 22 | Splashes per square metre per second, at heavy rain, from 0 to 200. 0 turns the splashes off. |
| `radius` | 14 | How far from the camera splashes land, in metres, from 4 to 40. |
| `life` | 0.24 | How long a splash lasts, in seconds. |
| `height`, `puddle_height` | 0.07, 0.10 | The size of a splash on a floor and in a puddle, in metres. |
| `puddle_ring` | 0.16 | The widest a ring in a puddle spreads, in metres. |
| `brightness` | 6 | How bright a splash is against the light of the floor round it. |
| `least_light` | 0.002 | The least light a splash keeps where the floor is black. |
| `tint` | 0.85 0.92 1.0 | The splashes' colour. |

### `[rain_runoff]`

Water runs off roofs, ledges and hulls under open sky. A drip point with little water lets drops fall, one with more pours a stream, and the wettest hang sheets of water. Where the water lands, it splashes.

| Key | Default | What it sets |
|---|---|---|
| `enabled` | true | `false` turns the runoff off. |
| `exclude` | none | A list of model or mesh node names, in any case, that shed no water. |
| `drops_per_m2` | 6 | Drops a second for each square metre of roof that drains to a point. |
| `stream_at`, `sheet_at` | 1.5, 5 | The water a point needs to pour a stream, and to hang a sheet. |
| `least` | 0.01 | The least water a point needs to drip at all. |
| `max_points` | 4000 | The most drip points the area keeps. |
| `min_fall` | 0.25 | The shortest fall, in metres, that a drip point needs. |
| `drop_width`, `stream_width` | 0.008, 0.01 | A drop's and a stream's width, in metres. |
| `near_gain` | 5 | How much brighter a drop is near the camera. |
| `splash_gain` | 2.5 | How much brighter a splash of the runoff is than a raindrop's. |
| `brightness` | 25 | How bright the water is. |

The runoff takes its colour, its ambient light, its wind and its lighting from `[rain]`.

## Steam, traffic and light cones

### `[[steam]]`

A rising plume of steam.

| Key | Default | What it sets |
|---|---|---|
| `pos` | needed | Where it starts. |
| `radius`, `height` | 2.8, 11 | How far its puffs spread and how high it rises, in metres. |
| `puffs` | 10 | How many puffs make the column, from 2 to 32. |
| `alpha` | 0.18 | The most a puff hides of what lies behind it. |
| `tint` | 0.78 0.82 0.84 | Its colour. |
| `speed` | 0.85 | How fast it rises, in metres a second. |

### `[[traffic]]`

A lane of far speeder traffic: glowing streaks that circle an ellipse.

| Key | Default | What it sets |
|---|---|---|
| `center` | needed | The ellipse's centre. |
| `radius`, `radius_x`, `radius_y` | 280 | The ellipse's two radii, in metres. `radius` sets both. |
| `count` | 10 | How many streaks circle it, from 1 to 64. |
| `speed` | 55 | How fast they go, in metres a second. A negative speed turns the other way. |
| `length`, `width` | 22, 1.5 | A streak's length and width, in metres. |
| `tint`, `alpha` | 1.0 0.78 0.45, 0.95 | Its colour and how bright it is. |

### `[[cone]]`

A soft beam of lamp light in the air, drawn as a card that turns to the camera.

| Key | Default | What it sets |
|---|---|---|
| `pos` | needed | The lamp. |
| `dir` | 0 0 -1 | Where the beam points. |
| `length`, `top_radius`, `bottom_radius` | 8, 0.35, 2.6 | The beam's length and its radius at the lamp and at its end, in metres. |
| `tint`, `alpha` | 0.85 0.90 0.96, 0.07 | Its colour and how bright it is. |
| `fog_grid` | false | With `true`, the fog grid draws the lamp's light in the air instead. The card is hidden while the grid runs, and shows whenever it does not, such as with Volumetrics off, under Classic lighting or with anti-aliasing at 2x or 4x. |

### `[[light_sheet]]`

The flat sheet of sunlight that falls through one gap, such as the gap between two slats of a blind. It has the right shape from every side, and the ground and the walls cut it off. The volumetrics pass draws it under Enhanced lighting with Volumetrics on, and its brightness follows the Volumetric Strength. An area draws up to 64 sheets at once.

| Key | Default | What it sets |
|---|---|---|
| `corners` | needed | The four corners of the gap, each as `[x, y, z]`, in order around it. The first two are the ends of one long edge. |
| `dir` | needed | The way the light goes. |
| `length` | 8 | How far the sheet reaches, in metres. It fades out from `fade_from` on. |
| `tint` | 1 1 1 | Its colour. |
| `strength` | 0.05 | How much light it adds for each metre of a line of sight inside it. |
| `soften` | 0 | How fast its long edges get softer, for each metre of the way. 0 keeps them sharp. |
| `fade_from` | 0.5 | The share of `length` after which it starts to fade out. |
| `toward` | 0 | How much brighter it looks to a camera that faces the source. 1 doubles it. |

## The fog grid

The `[fog_grid]` table turns on the fog grid in the area. The grid lights the air with every lamp of the area and with the sun, in a grid of cells that follows the camera. The volumetrics pass then draws only the sun's shafts, and the grid draws the lamps. The grid runs under Enhanced lighting, with Volumetrics on and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS.

| Key | Default | What it sets |
|---|---|---|
| `density` | 0.012 | How much of the light the air scatters, per metre. |
| `gain` | 1 | How bright the scattered light is, times the Volumetric Strength. |
| `reach` | 1.5 | How far a lamp lights the air, as a share of how far it lights surfaces, from 0.25 to 8. |
| `core` | 0.4 | The radius of a lamp's bright core in the air, in metres. |
| `beam` | 0.25 | The radius of the core of a lamp aimed one way, such as a floodlight, as a share of its reach in the air. |
| `beam_gain` | 1 | How bright an aimed lamp's beam is in the air, against a plain lamp's halo. |
| `beam_cone` | 0 | The narrowest an aimed lamp's beam is in the air, as the cosine of the angle from its aim where the beam ends. |
| `anisotropy` | 0.4 | How much more light the air scatters forward than to the side, from -0.9 to 0.9. |
| `far` | 200 | How far the grid reaches, in metres, from 20 to 1000. |
| `history` | 0.9 | How much of the last frame the grid keeps, from 0 to 0.98. |
| `replace_cones` | false | With `true`, the grid draws every `[[cone]]`'s lamp, and every cone card is hidden while the grid runs. |
| `drop_core` | 0.5 | The radius of a lamp's core in the light it shines on rain and steam, in metres. |
| `steam_light` | 0 | How much the lamps' light brightens the steam: a puff's colour is its tint times one plus this times the light. |

### `[[beam]]`

A mark on lamps whose light in the air is cut by walls and ships, such as floodlights. At Volumetrics High, the sun and the marked lamps get shadow maps of the area's rooms, doors and placeables. At Ultra, every lamp's light in the air is cut by rays instead, characters included.

| Key | Default | What it sets |
|---|---|---|
| `near` | needed | A point. The mark takes the lamps that stand near it. |
| `within` | 1 | How near a lamp must stand, in metres. |
| `aimed` | true | Whether only lamps aimed one way are taken. |
| `reach` | the lamp's | How far the beam reaches, in metres, from 0.5 to 200. |
| `cone` | the lamp's | The cosine of the beam's half angle. |
| `width` | none | Half the length of the beam's line, in metres. |
| `gain` | 1 | How bright the beam is. |
| `glow` | 1 | How bright the lamp's own glow in the air stays beside its beam. |

## The sky haze

The `[sky_haze]` table lets the sky's light glow in the far haze, as it does over a city at night. It runs where the fog grid could, under Enhanced lighting with Volumetrics on.

| Key | Default | What it sets |
|---|---|---|
| `source`, `source_fade` | 200, 60 | How far a pixel must be, in metres, for its light to feed the haze, and over how many metres past that its light fades in. |
| `sky_distance` | 1000 | The distance given to empty sky, in metres. |
| `blur` | 0.06 | How wide the light is blurred, as a share of the view's height. |
| `start` | 30 | Where the haze starts, in metres from the camera. |
| `density` | 0.0025 | How fast the haze thickens past `start`, per metre. It follows the weather's air. |
| `most` | 0.6 | The most of a pixel the haze can cover, from 0 to 1. |
| `dim` | 0.6 | How much of what lies behind the haze it hides, from 0 (the haze only adds light) to 1. |
| `gain` | 1 | How bright the haze's light is. The haze is a power mean of the far light, so a gain of 2 brightens it 1.37 times. |
| `fill` | 0.5 | The share of far pixels round a direction under which the unseen rest count as dark. |
| `ceiling` | 1 | The brightest a far pixel counts as, so a few hot pixels do not outweigh the many lit windows round them. |
| `history` | 0.9 | How much of the last frame's far light each frame keeps, from 0 to 0.98. |

## The weather profile

The `[weather]` table sets how the area's air changes with its weather. An area whose look file sets any air or weather key has a profile. Its defaults come from the area file. In every other area, the area file's weather, fog and clear colour stay as they are.

Every frame, the rain's intensity moves toward what the area's weather roll gives: up to the profile's `rain` while it rains, and down to 0 when it stops. The intensity sets how many drops fall and splash, how wet the surfaces are, how full the puddles are, how much water runs off, the fog and the fog grid's air. The look file's own values are the ones at the profile's `rain`, so the area looks exactly as its look file made it when it rains that hard.

| Key | Default | What it sets |
|---|---|---|
| `air` | `plain` | What is in the air: `plain`, `rain`, `mist`, `dust`, `sand`, `snow` or `ash`. It sets the colour the air gives to light. |
| `chance_rain`, `chance_snow`, `chance_lightning` | the area file's | The chances, from 0 to 100, in each roll of the area's weather. A look file with rain has a 100% chance of rain unless it says otherwise. |
| `wind` | the rain's, else the area file's | The wind, two numbers in metres a second. The rain, the runoff, the game's own rain and snow, the fog grid's drifting air, the cloth that moves in the wind and the blown sand all take it. |
| `gust_length` | 16 | How long a gust is, in metres. A gust crosses the area with the wind at 6.5 metres a second, and moves the cloth and the blown sand when it passes. |
| `gust_calm` | 0.45 | How much the edges of the cloth still move between two gusts, from 0 to 1. |
| `rain` | `[rain]`'s `rain_intensity`, else 0.6 | How hard it rains when it rains, from 0 to 1. |
| `rise` | 6 | How many seconds the rain takes to rise or die away. |
| `height_floor`, `height_scale` | `height_fog_floor_y`, 0 | The fog grid's air halves every `height_scale` metres above `height_floor` (Bevy's Y). A scale of 0 keeps it the same at every height. |
| `wisps` | 0 | How much the air's density wavers as the wind blows it, from 0 to 1. |
| `steam` | 0 | How much denser the air is in each `[[steam]]` plume. |

These keys take one value, or three: the value in clear weather, at the profile's `rain`, and in a downpour. The game draws straight lines between them.

| Key | Default | What it sets |
|---|---|---|
| `density` | the grid's `density`, 0.5 and 1.6 times | The fog grid's air. |
| `colour` (or `color`) | the `air`'s colour | The colour the air gives to the light it scatters. |
| `ambient` | 0 | The air's own glow under open sky, linear. |
| `sun` | 0 | How much of the sun's light the air scatters under open sky. |
| `fog_near`, `fog_far` | 1.4 and 0.7 times, 1.5 and 0.7 times | The distance fog's distances. |
| `fog_colour` (or `fog_color`) | the distance fog's colour | The distance fog's colour. The world is cleared to it too. |
| `height_fog` | 0.5 and 1.4 times | The fog of low ground. |

The defaults that are "times" a value apply only in an area that can rain or snow. They give clearer air and farther fog in clear weather, and denser air and nearer fog in a downpour. In an area that never rains, these values do not change.

### `[[weather.pocket]]`

A place where the air is denser, such as a pit full of smog. Up to 24 pockets and steam plumes count.

| Key | Default | What it sets |
|---|---|---|
| `pos` | needed | Its foot. |
| `radius` | 6 | Its radius, in metres. |
| `height` | 0 | How far up from its foot it reaches, in metres. 0 makes a ball. |
| `density` | 0.02 | The density it adds at its middle, per metre. |

## The visual settings

A look file can tune some of the graphics options for its area, with these keys at its top level. Each one gives the value the area is tuned for, where the player keeps the option's default. The values hold only while the area is drawn, and the player's own settings come back in the next area. The `KJK_*` environment variables of `docs/RUN.md` always win over both the player's settings and the look file.

| Key | The option it tunes | Default | Range | How the player's own setting is kept |
|---|---|---|---|---|
| `exposure_bias` | Exposure | 0.0 | -1.0 to 1.0, in stops | The player's offset from the default exposure is added. |
| `bloom_strength` | Bloom | 0.16 | above 0 to 0.30 | The player's share of the default bloom is kept. |
| `volumetrics_strength` | Volumetrics strength | 1.0 | above 0 to 2.0 | The player's share of the default is kept. |
| `ssr_strength` | Reflection strength | 1.0 | 0.25 to 1.50 | The player's share of the default is kept. |
| `ao_strength` | Ambient occlusion strength | 1.0 | 0.25 to 1.50 | The player's share of the default is kept. |
| `pbr_specular` | Specular strength | 1.0 | 0.25 to 1.50 | The player's share of the default is kept. |
| `rt_gi_strength` | Ray-traced global illumination strength | 1.0 | above 0 to 3.0 | The player's share of the default is kept. |

`bloom_strength` is the bloom's own intensity, not the Bloom option's percentage. The option's 100% is an intensity of 0.16, so `bloom_strength = 0.24` asks for 1.5 times the default bloom.

For example, a look file with `ssr_strength = 1.5` gives a player at the default strength of 1 a strength of 1.5, and a player who chose 0.8 a strength of 1.2. The result always stays within the option's range. A strength in the look file must be above 0, so an area can lower an effect that the player turned on but cannot switch it off. A value outside the range in the table is brought into it, and a value that is not a number is left out. The game writes a warning to its log in each case.

The tone mapping is always the player's choice. A look file's `tonemap` key is left out, with a warning.

## The Volumetrics option

The Volumetrics row of the graphics options offers Ultra (RT) only in an area with a fog grid, on a card that traces rays. There, Ultra lets walls, ships and characters cut the light of every lamp in the fog. Ultra needs Shadows at Ultra, and otherwise draws as High. A player who chose Ultra in such an area keeps the choice, and every other area draws it as High.

## Switches for tests and benchmarks

These environment variables are not settings. `docs/RUN.md` lists them with the others.

- `KJK_WEATHER=rain`, `snow` or `clear` forces the weather of an area with a profile, for pictures and films. `roll` is the default.
- `KJK_WEATHER_ROLL_S=30` rolls the weather of an area with a profile every 30 seconds instead of every 300, to watch it change.
- `KJK_FOG_GRID=off`, `KJK_FOG_BEAMS=off` and `KJK_SKY_HAZE=off` turn the fog grid, the beams' shadow maps and the sky haze off in every area, so a benchmark can measure what each costs. The perf server can change them while kjk runs.
- `KJK_FOG_GRID_DEBUG`, `KJK_RAIN_DEBUG`, `KJK_RAIN_RUNOFF_DEBUG` and `KJK_FOG_BEAMS_DUMP` draw or write debug views.

## Sand blown off high edges

The `[blown_sand]` table lets the wind tear thin veils of sand off high edges, such as the corners of roofs and towers. The game finds the edges from the shape of the area while it loads. An edge counts when a flat top lies before it, the ground lies well below it, and nothing keeps the wind from it. Corners and the highest edges come first. An edge in the shade of everything around it is left out. No sand comes off a material that has a `[built.wind]` table, because that is cloth.

A place blows when one of the wind's gusts crosses it, and only when it is its turn. The sand takes its light from the area's suns, and a place in the shade is dark. It is drawn under Enhanced lighting only. An area needs a wind for it. Without the table nothing is worked out or drawn.

| Key | Default | What it sets |
|---|---|---|
| `strength` | 1 | How dense the sand is, from 0 to 4. |
| `colour` | 0.80 0.60 0.34 | The sand's colour, as stored levels from 0 to 1. |
| `places` | 16 | The most places that the game finds by itself, up to 64. |
| `apart_m` | 14 | The least distance between two places, in metres. |
| `least_height_m` | 5 | How far below an edge the next surface lies at least, in metres. |
| `edge_m` | 4 | How long the stretch of an edge that sand comes off may get, in metres. It ends sooner where the edge ends. 0 keeps the short stretch that the game finds first. |
| `share` | 0.17 | Which part of the places blows in one gust, from 0.02 to 0.5. The places take turns, and none blows in two gusts in a row. |
| `reach_m` | 6 | How far the sand flies, in metres. |

`[[blown_sand.place]]` adds a place by hand. `from` and `to` are the two ends of its edge, and `strength` (1) is its own density. `[[blown_sand.keep_free]]` keeps a part of the area free of the places that the game finds. It has a middle, `at`, and a `radius` (5) in metres.

`KJK_BLOWN_SAND=on` lets every place blow all the time, and `KJK_BLOWN_SAND=off` hides them all.

In an area with strong gusts, which the next section describes, the places do not take turns. They blow with the strong gust and are still between two gusts.

## Falling sand

The `[sand_fall]` table lets thin curtains of sand run over a lip of rock and fall, such as at the mouth of a cave. Each `[[sand_fall.stream]]` is one curtain. An area without a stream draws nothing. It is drawn under Enhanced lighting only.

| Key | Default | Meaning |
|---|---|---|
| `colour` | `[0.62, 0.62, 0.62]` | The sand's colour, as a picture would store it. |
| `strength` | 1 | How dense all streams are, from 0 to 4. |
| `rhythm_s` | 17 | About how many seconds pass from one swell of a stream to the next. Each stream has a pace of its own near this one. |
| `gust` | 0.6 | How much a strong gust (`[sand_gust]`) adds to every stream while it passes. |
| `shake` | 1 | How much sand comes loose when the ground shakes (`docs/GROUND-SHAKES.md`), from 0 to 4. |
| `speed` | 5 | How fast the sand falls in the end, in metres a second. |
| `spread_m` | 0.35 | How far the sand spreads on its way down, in metres. |
| `dust` | 1 | How much dust rises where the sand lands, from 0 to 4. |

A stream has `from` and `to`, the two ends of the edge that the sand leaves, and `ground`, the height at which it lands. Its own `strength` (1) multiplies the table's. An area can have up to 16 streams. A stream that breaks on a ledge can go on under it: `after` is the number of the stream above, counted from 1, and the lower stream then follows its rhythm.

When something shakes the ground, a burst of sand breaks loose from the lip a moment later. It falls and then thins out. A nearer or a stronger shake brings down more, and a stream that stood still starts to run. A stream with `only_shaken = true` is a dry crack. It has no rhythm, no gust reaches it, and sand runs out of it only when the ground shakes.

A stream swells, thins to a trickle, and stops for some seconds. While no strong gust blows, the streams of an area never all stop, and two or more streams never all run full.

`KJK_SAND_FALL=on` lets every stream run full, and `KJK_SAND_FALL=off` hides them all.

## Strong gusts over sand

The `[sand_gust]` table of an area's ground file lets a strong gust cross the area's sand now and then. It drives sand over the ground, makes the crests of the dunes smoke, fills the prints of boots, and sweeps stretches of the ripples smooth, which form again after it. The area needs the `[sand]` and `[sand_rise]` tables and a `sand_wind`.

The centre is the middle of the ripples' field, `centre` in `[sand]`. Distances count from there.

| Key | Default | What it sets |
|---|---|---|
| `first_s` | none, needed | The seconds from the start of the area until the first gust. |
| `every_s` | none, needed | The seconds from one gust to the next, at least 76. |
| `lasts_s` | 9 | How long a gust blows at one place, in seconds. |
| `veil` | 1 | How dense the flying sand is, from 0 to 4. |
| `ripples` | 1 | How much of the ripples' change shows, from 0 to 1. |
| `swell_shade_m` | 0 | How far a gust can walk the edge between the bright and the dark side of a low swell, in metres. 0 leaves the swells as they are. Around 1.3 the edge still lies on the crest of a swell of 0.45 m. The edge goes on for about ten gusts, wears down, and a new one grows at the first place. Only the shade moves. The ground, its collision and the raised mesh stay. |
| `gusts_before` | 0 | How many gusts have walked the swells before the area starts, up to 1000. |
| `calm_places` | true | Whether there are places that the flying sand and the smoking crests stay away from. With `false` the gust blows everywhere, and the next three keys count for nothing. |
| `sand_ends_m` | 42, 58 | Beside the centre and down the wind from it, the sand that flies over the ground gets thinner from the first distance on and is gone at the second. |
| `crests_end_m` | 24, 38 | The same for the smoke off the crests of the dunes. |
| `calm_side_m` | 11, 20 | To the right of the wind, down the wind from the centre, a strip is calm. It starts this far to the side and is fully calm at the second distance. |
| `swept_at` | 2.65, -2.85 | The middle of a wide stretch of ripples that every gust sweeps, in metres down the wind and to the left of it. |
| `still_at` | none | A place in the area, as its X and Y, where no sand of the gust flies, such as the mouth of a cave. |
| `still_m` | 10, 20 | How far from `still_at` the flying sand starts, and where all of it is there. |

The defaults fit the Dune Sea, where the sandcrawler stands down the wind. Another area most likely wants `calm_places = false`, or distances of its own.

## Heat

The `[heat]` table makes the air waver over sunlit ground. Where the view passes low over hot ground, the picture behind it bends a little, and far away the ground mirrors what stands behind it. The effect grows with the distance, so nothing near the camera ever bends. The hot air is drawn under Enhanced lighting, with anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. It is drawn over the finished picture, before the interface. Without the table nothing is worked out or drawn.

It takes the place of the older hot air over the dunes (`air_m` in the ground file) and of the wavering in the far view (`strength` in `[haze.shimmer]`). An area with a `[heat]` table does not draw those two. The far view keeps the bright strip under its far things (`mirage` in `[haze.shimmer]`).

The game works out where the ground lies and which parts of it the suns reach while the area loads. Ground in the shade gives 15% of the heat of sunlit ground.

| Key | Default | What it sets |
|---|---|---|
| `hotter_by` | 25 | How many degrees Celsius hotter sunlit ground is than the air, from 0 to 60. A desert at noon has 20 to 30. A windy area has less, because the wind cools the ground. |
| `strength` | 1 | How strongly the waves are exaggerated, from 0 to 4. This is a matter of taste. |
| `mirage` | 1 | How strongly the mirage is exaggerated, from 0 to 20. 1 shows it only where a real one could be, and 0 turns it off. This is a matter of taste. |
| `height_m` | 1.5 | How high the hot air stands, in metres. At this height it has 37% of the heat it has at the ground. |
| `wave_m` | 1.1 | How wide a wave is 20 metres away, in metres. Waves farther away are larger. |
| `start_m` | 8 | Nothing bends nearer than this, in metres. The bending is whole at three times this distance. |

A mirage lies on ground that is far away, flat and hot. It is a thin strip that mirrors the sky and the feet of the things behind it. It breaks up and joins again, and it is gone when the player walks closer.

These parts follow physics:

- **Warmth.** The bending grows in proportion to `hotter_by`. The waves rise faster with its square root. Both come from the similarity theory of the air near the ground (Monin and Obukhov, with the temperature function of Wyngaard, 1971).
- **Distance.** The bends of the air along the view are random, so they add up as the square root of the way through hot air. A bend close to the eye moves the picture more than one close to the thing that is seen.
- **The mirage's distance.** The ground mirrors only a view that meets it at less than a critical angle, which is the square root of twice the change of the air's refractive index. At 25 degrees this is 0.36 degrees of angle, so a true mirage begins about 270 metres from a standing player.
- **Wind.** It carries the waves. By the same theory, a gust hardly changes the bending while the ground stays as hot. A steady wind weakens it by cooling the ground, and `hotter_by` stands for that.

These parts are taste:

- How strongly a mirage mirrors, and `mirage` itself.
- The size of the bending. Real hot air bends a view far less than the game shows.
- The size of the waves, how slowly they rise and how little the wind carries them.
- The height of the hot air, which thins out faster than real air does.
- The plumes, which make the waves stronger and weaker in turn, and the patches of the mirage, which a gust thins out.

A player can turn the hot air off with Heat Haze in the graphics options, on the Quality tab.

In kjk Studio, Heat beside Sky in the lighting tools opens a window with these numbers. The scene shows each change at once, when Studio was started with `KJK_AA=taa`. With Studio's usual anti-aliasing the view cannot draw the heat, and the window says so. `heat set strength 0.5`, `heat show`, `heat save` and `heat revert` do the same from the agent link and `--cmds`. The changes go into the area's look file in the project. When the look file comes from another mod, the project gets a copy of it.

`KJK_HEAT=2` doubles the strength for a run, and `KJK_HEAT=off` turns the effect off. `KJK_HEAT_DEBUG=1` shows in red how much heat each place of the picture is seen through, and in green where a mirage lies.

## Eyes

The `[eyes]` table gives the player eyes that need a moment to get used to the light. After a step from a dark street into the sun, the picture is much too bright for one to two seconds. After a step back into the shade it is too dark for a moment. Then it settles.

The graphics card measures the finished picture in every frame. It leaves out the darkest 35% and the brightest 8% of it, so that black corners, the suns and flashes do not count. A change of less than about half a stop is hardly felt, so a small turn of the head changes nothing. A quick look around changes little too, because the light around the player stays the same: the eyes feel only 15% of a change that comes from a turn faster than 160 degrees a second, and all of it below 40 degrees a second. After a camera cut, a load or a jump the eyes are settled at once. The eyes run under Enhanced lighting, after the hot air and before the bloom, and the interface keeps its brightness. Without the table nothing is measured or drawn.

Glare comes from everything that is bright after the eyes have settled. A sunlit wall gets a soft glow, and a sun washes out the picture around it. A sun behind a building gives no glare, because the glare is made from the picture itself. The glare has a limit, so that a character in front of a sun can still be seen. The brightest places also lose their colour and go towards white.

People are often brighter than a sunlit wall, so they are treated apart. They keep their colours, and their faces and clothes hardly glare. Under MSAA the game cannot tell where they are in the picture, and they lose a little of their colour. In a conversation a quarter of the glare is left, because its cameras stand close to a face.

| Key | Default | What it sets |
|---|---|---|
| `darkest` | 0.02 | The eyes get used to nothing darker than this. It is linear light, where 1 is white. |
| `brightest` | 0.23 | The eyes get used to nothing brighter than this. In a place this bright, the settled picture is the same as without the eyes. |
| `adapt` | 1 | How strongly the picture follows the eyes, from 0 to 3. |
| `glare` | 0 | How strongly bright light scatters in the eyes, from 0 to 4. 0 turns the glare off, and 1 is the usual strength. |
| `bleach` | 0 | How strongly the brightest places lose their colour, from 0 to 2. 0 turns this off, and 1 is the usual strength. |

In kjk Studio, Eyes beside Heat in the lighting tools opens a window with these numbers. The scene shows each change at once. `eyes set glare 0.9`, `eyes show`, `eyes save` and `eyes revert` do the same through the agent link, and `ui eyes on` opens the window. The heat and the eyes stand in one look file, so saving or reverting one also takes the other. In Studio's view people get a little paler in the sun, because no game runs there that tells where they stand.

The option Reduce flashes and glare (`game.reduce_glare`) turns off the short blindness and the glare. The settled picture and the bleached highlights stay.

`KJK_EYES=2` doubles `adapt` for a run, and `KJK_EYES=off` turns the eyes, the glare and the bleaching off. `KJK_EYES_DEBUG=1` draws four bars at the top of the picture, on a scale from -10 to 6 stops: the brightness that was measured, the one that the eyes see, the one that they are used to, and how many stops brighter the picture is shown.
