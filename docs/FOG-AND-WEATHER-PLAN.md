# Volumetric fog and weather plan

Status: proposed on 2026-12-11. Nothing in it is built yet.

This plan grew out of the Nar Shaddaa slice, but it is for every area of both games. Nar Shaddaa is the first area it is tuned on.

## What the player should see

- Every lamp, sign and floodlight lights the air around it. In rain, mist or dust, a lamp gets a glowing halo, and a floodlight shows its beam.
- The distant city fades into a haze coloured by its own lights. Near and far buildings no longer look equally sharp and dark.
- The air depends on the area and its weather. Rain at night on Nar Shaddaa gives grey-blue mist. Tatooine's air is dusty and turns light warm and brown. Heavier weather makes all of it stronger.
- Rain, steam and dust take the same light as the air around them, so they never look pasted onto the scene.
- A beam is cut by what stands in its way. For example, the Ebon Hawk's hull blocks a floodlight's beam. This works without ray tracing for a few chosen lights, and for every light with ray tracing.

## Where we are

These facts were checked in the code and in two root cause analyses on 2026-12-11.

**The volumetrics pass** (`crates/game/src/volumetrics.rs`) marches light through the air at half resolution. It takes at most 32 lights (`MAX_LIGHTS`), and only those within about 36 m of the camera (`MAX_DIST`). It picks them from the fitted lights and the lightsabers. It also draws the sun's shafts and the cones placed by hand in a look file. Nar Shaddaa has 7 such cones. In a render of the slice's Front, deck and skyline views, only the hand-placed cones and the two nearest deck lamps put any light in the air. The skyline puts none.

**The fog** comes from the look file: a fog colour, a near and far distance, and height fog. Its density is a fixed number per area.

**There are two weather systems.**
- `crates/game/src/weather.rs` replays TSL's own weather. It reads each area's chances of rain, snow and lightning and its wind from the area file (`crates/asset_odyssey/src/module.rs`). Every 300 s it rolls whether it rains or snows. It keeps the rooms the area marks as dry free of weather. It draws the game's own rain and snow particles, and the lightning's flash.
- The slice's look file draws its own rain: GPU streaks, splashes, puddle rings, runoff and wet surfaces, all driven by one rain intensity, inside boxes the look file lists.

**The lights.** kjk makes its lights from the glowing textures of each area's lamps (`crates/game/src/fitted_lights.rs`, with the kinds in `data/lights/`). The same lights feed the live lighting, the ray-traced lighting and every Enhanced Lightmaps bake. Two faults were found:
- **A system fault.** A glowing mesh keeps at most its 48 largest pieces (`PARTS`). The smaller pieces get no light. On Nar Shaddaa's deck, all 20 lamp posts are dropped this way. A census found 128 meshes over the cap, in 23 KOTOR 2 areas and 15 KOTOR 1 areas, all of them in the lighting download players have today.
- **A data fault.** The slice's bake adds and changes lights by hand. It widens the 6 floodlight banks around the landing pad from 5 m to 26 m and adds 5 lights around the Ebon Hawk. That is why the Hawk's underside is lit as brightly as the floor. These hand-made lights exist only in a text file the bake reads on the Windows PC. The running engine never sees them, so the fog, the lit rain and the ray-traced lighting cannot use them.

**The neon on Nar Shaddaa's towers** is painted on the skybox, 280 to 900 m away. By design it gives no light.

## Decisions

These were decided by David on 2026-12-11.

1. The fog grid is built for every area, under the existing Volumetrics option of Enhanced lighting.
2. A weather system sets each area's air: how dense it is, what is in it and what colour it gives to light. It also sets the wind.
3. Light data that is wrong is fixed in any case. Every part of the engine uses one light list per area.
4. Beams can be cut by what blocks them both without and with ray tracing. Each of the two has its own setting.

## The steps

Each step ends with renders and clips of the same views before and after. David checks them before the next step starts.

### 1. Right lights in one list

This step comes first, because the fog can only glow where a light exists.

- **Fix the 48-piece cap.** Keep every piece of a glowing mesh that passes the existing tests. A mesh with 48 pieces or fewer keeps exactly the lights it has today. Check each of the 38 areas in four ways:
  1. A census of dropped pieces must find none.
  2. In a diff of the light list, new lights may appear only at pieces that were dropped.
  3. The rooms' brightness scales must be compared, because more lights in a room dim its other lamps.
  4. The areas are rebaked and compared in pictures. The Endar Spire, Peragus and the Harbinger, where David walked the lighting before, are walked again.
- **Fix the slice's floodlights.** The 6 banks go back to about 6 to 8 m. If the pad gets too dark, lights aimed down at the floor are added. A good bake leaves the Hawk's underside no brighter than the floor under it.
- **One light list.** The slice's hand-made lights move out of the PC's text file into a file in the remaster folder. Both the bake and the running engine read it. It also holds the coloured lights the chevron gate depends on. A light fixed once is then fixed in the bake, the live lighting, the ray-traced lighting, the fog and the lit rain.

### 2. The fog grid

The view is divided into a grid of small 3D cells, about 160 by 90 by 64. Each frame, every light adds its light to the cells it reaches, and the fog is then summed along each view ray. Unlike today's pass, the cost depends on the grid's size, not on the number of lights. That is what lets hundreds of lamps, near and far, light the air.

- The grid reuses the lights' screen tiles (`KJK_TILED_LIGHTS`) to find which lights reach which cells.
- The grid also reuses the previous frame's result, which keeps it smooth and cheap.
- In this step the density is still one number per area, from today's look file or the area's fog. The hand-placed cones are kept until the grid matches them.
- **What David sees:** a halo round every lamp in the fog, and a haze lit by the city's lights in the distance.

Built on 2026-12-11 (`crates/game/src/fog_grid.rs` and `fog_grid.wesl`). The grid is 160 by 90 by 64 cells and reaches 200 m. Each block of 5 by 5 by 4 cells finds the lights that reach it on the GPU, so it does not use the 32 by 18 screen tiles of `KJK_TILED_LIGHTS`, which hold only the 32 lights a surface is lit by. A long lamp lights the air along its length. An aimed lamp, such as a floodlight, gets a wider and dimmer core along a narrower beam. The grid runs in an area whose look file has a `[fog_grid]` table, and `KJK_FOG_GRID=on` or `off` turns it on or off everywhere. While it runs, the old pass draws only the sun's shafts. A hand-placed cone with `fog_grid = true` is hidden and its lamp is drawn by the grid. The other cones stay, and the grid leaves out the lamps within 1.5 m of them.

### 3. Weather that sets the air

Each area gets a weather profile. Its defaults come from the area file: the fog's distances and colour, the chances of rain and snow, and the wind. A look file or a weather file can override any of it.

A profile sets:
- **how dense the air is**, with height fog and pockets of fog in given places;
- **what is in the air:** rain, mist, dust, sand, snow or ash;
- **the colour the air gives to light.** Dust and sand are warm, and rain and mist are grey-blue;
- **the wind,** shared by the particles, the fog, the rain and the cloth.

The rain intensity joins the two weather systems. When the game's own roll makes it rain, the intensity rises. The streaks, splashes, puddles, wet surfaces and the fog's density all follow it. The dry rooms stay dry for every effect. Steam plumes add density where they stand.

- **What David sees:** the same area clear, in light rain and in a downpour. Then a Tatooine area with dusty air.

Built on 2026-12-11 (`crates/game/src/weather_air.rs`). The profile lives in the area's look file, as a `[weather]` table. The look file already holds the area's fog, rain and fog grid, so all of an area's weather is tuned in one file. An area without a `[weather]` table takes its values from the area file and from the rest of its look file.

- A value that follows the rain can be given as three values. They are its values in clear weather, at the profile's `rain`, and in a downpour (rain 1). Between them it changes in a straight line. The middle values are the look file's own, so an area looks exactly as its look file made it when it rains as hard as the look file says.
- Each frame the rain intensity moves toward the weather the roll gives, over `rise` seconds. It sets how many drops fall, how many splashes land, how wet surfaces are, how full the puddles are, how many rings the drops make, how much water runs off, the distance fog and the height fog, and the fog grid's air. The surfaces read it from the rain map's buffer, so no material is rebuilt.
- The drops for a downpour are made with the area but stay hidden until the rain needs them. At the look file's own rain, the same drops fall as before.
- The fog grid's air has a density that thins with height, pockets of denser air, and the steam plumes when `steam` is set. The air gives its colour to the lamps' light and to the sun's shafts. Under open sky it also scatters the sky's light and the sun's light, which is what makes dust glow. The rain map tells the grid where the sky is open.
- In a room the area keeps dry, the air loses the rain's mist over the same `rise` seconds. Wet surfaces and splashes already keep to the open sky through the rain map.
- A look file with its own rain makes it rain in every roll unless its profile gives a chance of rain. `KJK_RAIN_INTENSITY` sets how hard it rains, `KJK_WEATHER=rain` or `clear` forces the roll, `KJK_WEATHER_ROLL_S` shortens the 300 s between rolls, and `KJK_WEATHER_AIR=off` turns the weather's control off.
- Not done: the cloth does not take the wind yet. The runoff is made for the look file's rain, so it fades when it rains less but does not grow in a downpour.

### 4. Rain, steam and particles lit by the air

The rain streaks, the steam and the game's particles read their light from the fog grid, and are fogged like the rest of the scene. This may replace the lit rain's screen-space light, which misses lights just off screen. It replaces it only if David prefers the result in clips.

Built on 2026-12-11 (`crates/game/src/air_light.rs` and `air_light.wesl`), and not yet seen by David.

- The fog grid fills a second grid of the same cells. Each cell holds the light that the lamps near it shine on a drop at the cell's middle. A drop nearer a lamp than `drop_core` metres (0.5 m by default) is lit about as much as a drop at that distance.
- An aimed lamp, such as a floodlight, lights a drop with its own strength, as a plain lamp would. In the air its core is wider and its colour dimmer by the same factor, so a line of sight through its beam gathers the right amount of light. A drop or a wisp of steam is lit at a single point, so it does not take that wider core. With the wider core, a floodlight bank lit the steam 10 m away about 20 times too brightly, and the two plumes by the Ebon Hawk glowed white in its beams.
- The rain streaks and the runoff read that grid at each drop's place. They read the grid of the frame before, because they are drawn before the grid. A drop under a lamp that is off screen lights up, and a drop in the dark between lamps stays dim. A far drop fades with the distance fog, as a surface at the same distance does.
- The look file's `grid_light` sets how bright the grid makes a drop. A drop also keeps the `grid_surround` share of the old screen-space light. On the slice these are 6 and 0.7. Without that share, the rain over the middle of the landing pad, where few lamps reach, was fainter than the approved look.
- The steam plumes take the same light, worked out on the CPU from the grid's list of lamps. Each puff's colour is its tint times one plus `steam_light` times the light. On the slice `steam_light` is 600. The lamps light the upper parts of the plaza plumes, and the parts low in the pit stay unlit.
- `KJK_RAIN_LIGHT=screen` brings back the old screen-space light, so the two can be compared. Where the fog grid does not run, the rain takes the old light in either case.
- Not done: the splashes still take their light from the floor under them, which is already lit by every lamp. The game's own particles keep the light probes' light, which does not depend on the screen either.

### 5. The sky's light in the far haze

The bright parts of the skybox, such as the painted neon and the windows of the far towers, feed the far haze. The haze over the city then takes their colours, even though nothing near them can be lit.

### 6. Beams cut by what blocks them

- **Without ray tracing.** A few chosen lights get a shadow map that the fog grid reads. These are the sun and lights a look file marks, such as the landing pad's floodlights. The other lights keep their halos, without beams.
- **With ray tracing.** Each cell checks with a ray whether it sees each light near it, so every light's beam can be cut. Since 2026-12-11 this also works on a Mac.

Built on 2026-12-11 (`crates/game/src/fog_beams.rs`).

- At High, the sun and the lamps a look file marks with `[[beam]]` get shadow maps. The maps are drawn on the CPU from the area's rooms', doors' and placeables' meshes as the area loads, as the rain map is. On the slice the 6 floodlight banks take 11 ms. An aimed lamp gets one map of 512 by 512 texels along its aim. A lamp that shines every way gets six, one for each side of a cube. The sun gets one map over the whole area. The maps hold only what stands still, so a character does not cut a beam at High.
- The fog grid lists the marked lamps first. For each of them, each cell reads the map and keeps only the light that reaches it.
- A `[[beam]]` entry also sets the lamp's beam in the air, without changing its light on surfaces. It sets how far the beam reaches, the cosine of its half angle, how bright it is, how wide its source is, and how much of the lamp's own glow in the air stays beside the beam. The slice's floodlight banks are 7.9 m long strips of light. Each bank's beam comes from its whole strip, as a wide slab 22 m long with a half angle of 18 degrees, at 5 times the brightness of the grid's other aimed lamps. A lamp along a strip gets 3 maps spread along it, and each cell blends the two nearest to where its light comes from. The strip's light is shared out so that the slab is about as bright to look through as a beam from a point. The bank keeps its own glow in the air as well. A lamp with maps also gets a firmer edge to its beam.
- At Ultra, each cell sends a ray toward each lamp that lights it noticeably, and toward the sun. The rays stop half a metre short of the lamp, so they do not hit its own housing. Characters cut the beams too. The rays need the scene's ray-traced structures, which run while Shadows is at Ultra. Otherwise Ultra draws as High.
- At Low the grid has half the cells each way (80 by 45 by 32) and draws no beams.
- `KJK_FOG_BEAMS=off` turns the maps and the rays off, and `KJK_FOG_BEAMS_DUMP` writes each map as a picture.
- Not done: the sun's map is built but not judged, because the slice's night has no sun.

## Settings

The Volumetrics option gets the same levels as Shadows:

| Level | What it draws |
|---|---|
| Off | No light in the air. The weather's particles still fall. |
| Low | The fog grid at a coarser size, with halos and haze, and no beams. |
| High | The full grid, with beams for the chosen lights. |
| Ultra (RT) | The full grid, with ray-traced beams for every light. It needs a card with ray tracing, as Shadows at Ultra does. |

The Volumetric Strength slider stays.

## Checks

- **The views.** The slice's views (Front, From above, Underside, chevron, plaza, deck, skyline) and the matching views of a Tatooine area are rendered before and after each step. They are filmed in clear weather, at rain 0.8, and in a downpour.
- **Other areas.** The Endar Spire, Peragus, the Harbinger and Telos are rendered with Volumetrics off and at each level, to catch areas that get too foggy or too bright.
- **Cost.** It is measured on the Mac, on the Windows PC and on the weak rented GPU tier, with mean and 1% low frame rates, at each level.

## Open questions

- How coarse can the grid be at Low on the weakest GPU tier and still look good?
- Should a weather profile live in the look file or in its own file per area?
- When can the hand-placed cones go? It depends on whether the grid's floodlight beams match them.
- Which area files carry fog and weather in KOTOR 1 and in KOTOR 2? A census of both games would answer it.
