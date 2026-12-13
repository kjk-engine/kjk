# Weather and fog from look files

An area's look file can give the area its own air and weather. The look file is `looks/<module>.toml`, in the folder that `KJK_REMASTER` names. `docs/TEXTURE-MAPS.md` describes the same file's keys for texture maps. An area without a look file is drawn exactly as before, and without `KJK_REMASTER` none of the passes below is added.

Everything here is drawn only for the view. The game's rules never read it.

## Distance fog and the fog of low ground

These keys sit at the top level of the file.

| Key | What it sets |
|---|---|
| `fog_color`, `fog_near`, `fog_far` | The distance fog's colour and the distances in metres where it starts and where it is whole. They replace the area file's values. The world is also cleared to `fog_color`. |
| `height_fog_density`, `height_fog_floor_y` | A fog that fills low ground, such as a pit, under the given height in Bevy's Y, metres. 0 turns it off. |
| `water_amount` | How much of the floor under open sky the puddles cover, from 0 to 1. |
| `wetness`, `wet_darken`, `wet_highlight`, `wet_streaks` | How wet the surfaces under open sky are, how dark a porous surface turns, how bright the highlights on the water are, and how strongly water runs down walls in streaks. `wetness` is 1 when the file has rain and 0 otherwise. |

## Rain

The `[rain]` table turns rain on. Rain falls only inside the `[[rain_zone]]` boxes, each given by its `min` and `max` corners in game coordinates. The game draws a top-down map of every roof, awning and parked ship when the area loads, so that nothing under cover gets wet or rained on.

- `[rain]` sets the drops: `count`, `near_count` and `far_count` for the three layers, their `speed`, `width`, `alpha`, `tint` and how lamps light them. `rain_intensity`, from 0 to 1, says what rain the file is tuned for.
- `[rain_splashes]` sets the splashes of the drops on the ground.
- `[rain_runoff]` sets the water that runs off roofs and ledges. `enabled = false` turns it off.

## Steam, traffic and light beams

- `[[steam]]` is a rising plume of steam at `pos`, with its `radius`, `height`, number of `puffs`, `alpha`, `tint` and rising `speed`.
- `[[traffic]]` is a lane of far speeder traffic: glowing streaks that circle an ellipse around `center`, with `radius_x`, `radius_y`, `count`, `speed`, `length`, `width`, `tint` and `alpha`.
- `[[cone]]` is a soft beam of lamp light in the air, drawn as a card that turns to the camera. It starts at `pos`, points along `dir`, and has a `length`, a `top_radius`, a `bottom_radius`, a `tint` and an `alpha`. With `fog_grid = true`, the fog grid draws the lamp's light in the air instead, and the card is hidden while the grid runs.

## The fog grid

The `[fog_grid]` table turns on the fog grid in the area. The grid lights the air with every lamp of the area and with the sun, in a grid of cells that follows the camera. The volumetrics pass then draws only the sun's shafts, and the grid draws the lamps. Its keys set how much light the air scatters (`density`, `gain`), how far a lamp lights it (`reach`, `core`), which way the light scatters (`anisotropy`), how far the grid reaches (`far`) and how much of the last frame it keeps (`history`).

`[[beam]]` marks lamps whose light in the air is cut by walls and ships, such as floodlights. A mark takes the lamps that stand within `within` metres of the point `near`, in game coordinates. It sets their beam's `reach` in metres, its `cone` (the cosine of its half angle), its `width` and its `gain`, and how bright the lamp's own `glow` in the air stays beside its beam.

`KJK_FOG_GRID` can force the grid `on` or `off` in every area. Its default, `auto`, runs it only where a look file has a `[fog_grid]` table.

## The sky haze

The `[sky_haze]` table lets the sky's light glow in the far haze, as it does over a city at night. Its keys set where the haze starts and how dense and bright it is. `KJK_SKY_HAZE=off` turns it off.

## The weather profile

The `[weather]` table sets what is in the air (`air`: rain, mist, dust, sand, snow or ash), the chance of rain or snow in each roll of the area's weather (`chance_rain`, `chance_snow`, `chance_lightning`), the wind in game coordinates, metres a second (`wind`), how hard it rains when it rains (`rain`, from 0 to 1), and how many seconds the change takes (`rise`).

Most of its other keys take either one value or three: the value in clear weather, at the profile's rain, and in a downpour. The game moves between them as the weather changes. These are the air's `density`, `colour`, `ambient` glow and `sun` light, the distance fog's `fog_near`, `fog_far` and `fog_colour`, and the low ground's `height_fog`. `height_floor` and `height_scale` make the air thickest near the ground. `[[pocket]]` adds denser air around a point.

Only an area with a look file has a weather profile. In every other area, the area file's weather, fog and clear colour stay as they are.

## The Volumetrics option

The Volumetrics row of the graphics options has a new choice, Ultra (RT). It is offered only on a card that traces rays. With a fog grid, Ultra lets walls, ships and characters cut the light of every lamp in the fog. Ultra needs Shadows at Ultra. Otherwise, and in an area without a fog grid, it draws as High.
