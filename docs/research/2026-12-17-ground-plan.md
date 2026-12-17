# The ground plan of 2026-12-17

This note copies two files of the Dxun test bed, so that the design of the ground canvas (`2026-12-17-ground-canvas.md`) can point to them from the repository. The first part is the plan David chose, written by the Opus planning conversation. The second part is the list of decisions David took after reading both plans. Where the two parts disagree, the decisions win.

## Part 1. The plan


Written on 2026-12-17 by the Opus planning conversation, from the brief `brief.md` in this folder. It does not read or answer `plan-neon.md`.

### The main idea in short

Today the floor of `402dxn` is not badly drawn. It is not lit. In the close view, the floor of today's picture is about 200 times darker than the floor of the reference, so none of its mud, moss or leaves can be seen. The plan therefore starts with light and wetness, which other systems own, and only then rebuilds the ground.

The ground itself is rebuilt around one new idea, the **ground canvas**. The canvas is a top-down picture of the floor around the camera, a few millimetres per pixel near the camera, that holds the floor's colour, height, roughness and wetness. Every small feature of the floor is drawn into it as a **stamp**: a footprint, a rut, a pebble, a single leaf, a twig, a root, the mud pushed up around a stone. Because the stamps are part of the floor's own picture, they lie flat on it, take its relief, its light and its wetness, and cannot float or z-fight. This is the answer to David's request of 2026-12-13 for "a variety of leaves and sticks painted onto the ground", made at a much higher level of detail and with full control over where each piece lies.

Under the canvas, a **floor shape bake** cuts the floor into small triangles and gives it real relief at the scale of footsteps: a worn centre, ruts, trampled lumps and the basins where puddles collect. It stays within a few centimetres of the walkmesh. The same bake fills the basins with water, so every puddle lies in a real hollow of the drawn floor.

Only the pieces that must stand out of the floor are meshes: stones larger than about 15 cm, mossy logs, the roots that leave the walkable floor, and the low plants of the path's edges. They meet the floor through the same ground shader and the same canvas, so no line shows where they touch it.

### Terms used in this plan

- **The ground canvas.** A set of camera-centred textures, seen from above, that hold the floor's composed colour, height, normal, roughness, wetness and puddle depth. Three nested levels cover about 10 m, 40 m and 160 m around the camera. The floor's shader reads the canvas instead of blending its layers itself. It is built on the graphics card as the camera moves. It is kjk's form of what Unreal Engine calls a runtime virtual texture.
- **A stamp.** One small picture with height, laid into the canvas at a place, an angle and a size. A list of stamps for an area is made once, from rules, on the processor, and kept with the area's other bakes.
- **The floor shape bake.** A bake like the rock walls' wall shape bake, made by a `kjk` command and stored in the mod folder. It holds the floor meshes cut into small triangles and pushed by the floor's large-scale relief, and the water level of every puddle basin.
- **The walkmesh.** KOTOR's walkable surface, which does not move. The drawn floor may stand a few centimetres above or below it.
- **Bare mud.** The part of the floor with no green cover, along the middle of a path.
- **The green edge.** The band between the bare mud and the walls or the plants, where moss, low plants and mossy soil grow over the mud.

### 1. The gap

#### How the references were read

The four references were looked at in full and in crops of the floor at twice their size. Today's pictures of the same cameras were looked at at 1600 pixels wide, and the brightness of the floor was measured in linear light over the same region of each picture.

| Camera | Floor brightness today, median | Floor brightness in the reference, median | Reference, brightest 5% |
|---|---:|---:|---:|
| `402dxn-close` | 0.0001 | 0.023 | 0.088 |
| `402dxn-wide` | 0.0003 | 0.019 | 0.086 |

A median of 0.023 is about 40 out of 255 on screen. A median of 0.0001 is about 2 out of 255, which reads as black. The floor of today's close view is therefore 6 to 8 photographic stops darker than the reference. The brightest 5% of the reference's floor are the wet highlights and the puddles, at about 80 out of 255.

#### Corrections to the HQ's reading

The HQ's reading is right on most points. These points differ or add to it.

1. **The leaves come in two kinds.** The close reference has dozens of small dark fragments per square metre, 1 to 4 cm long, mostly the colour of the mud and half buried in it. They are part of the mud's texture. On top of those lie a few whole leaves, 5 to 10 cm long, some orange or yellow, that each stand out on their own. The HQ's "few and scattered" is true of the whole leaves only.
2. **The puddles mostly reflect a grey sky.** In the close and fern-bank views the puddles show a pale grey-blue overcast sky, not a bright light. Only in the wide view does a puddle reflect the bright opening of the canyon. The puddles are bright because they face the sky, while the mud around them faces the dark walls.
3. **The centre of the track is a runnel.** In the wide and character views a thin stream of water runs down the middle of the track, and in the fern-bank view the path is one long, shallow sheet of water. The puddles are not only round pools in hollows.
4. **The bare mud is narrower than today's floor.** In the corridor views the bare mud is about 1.2 to 2 m wide. The rest of today's floor, up to the walls, is green edge with low plants and moss. Much of what is bare floor today becomes green edge, and that green edge also hides most of the line where the floor meets the wall.
5. **Flat stone slabs lie in the track.** The character view shows flat stones 30 to 50 cm across, sunk almost level with the mud. They are larger than the pebbles the HQ lists.
6. **The wide reference has a tyre track.** A chevron tread pattern runs down the centre of the wide view. No vehicle drives this path, so the plan does not copy it. Boot prints and the claw prints of Dxun's animals take its place.
7. **The plants of today are far brighter than today's floor.** In today's fern-bank and flowers-ridge pictures the grass is a bright yellow-green and the floor under it is black. The plants and the floor are lit by different rules. Once the floor has real light, the plants must take the same light, or the floor will look wrong next to them.

#### The features, ranked by how much each closes the gap

The rank is a judgement of how much of the difference between today's pictures and the references each feature removes, across the four cameras.

| Rank | Feature | Who owns it | What the references show |
|---:|---|---|---|
| 1 | Light on the floor | The light system and the lightmap bake | Cool light from the openings and the sky falls on the floor and fades into deep shade. Without it nothing else can be seen. |
| 2 | Wetness and reflections | The weather and water systems, fed by the ground | The whole floor has a wet sheen, and puddles mirror the sky. This is most of what makes the floor read as mud. |
| 3 | Footstep-scale relief | The ground | Ruts, footprints, lumps and a worn centre break the floor into small lit and shaded faces. |
| 4 | The green edge and its low plants | The ground and the flora | The bare mud fades into moss, clover-like plants and tufts, with no border. This dominates the fern-bank and flowers-ridge views. |
| 5 | The mud's own material | The ground | Grey-brown, packed, slightly lumpy mud with small fragments in it. |
| 6 | Puddles in the right places | The ground, then the water system | Puddles lie in ruts, footprints and low ground, and a runnel runs down the centre. |
| 7 | Stones and pebbles | The ground for small ones, the scatter for large ones | From grains to 50 cm slabs, half sunk, some mossy. |
| 8 | Roots across the edges | The ground and the scatter | Thin roots run from the plants and walls across the edges and dive into the mud. |
| 9 | Moss banks and mossy logs | The scatter | Low mossy steps along the path in the fern-bank view. |
| 10 | The foot of the walls | The ground and the rock family | Damp dark soil, moss and clumps of ferns, with no seam. |
| 11 | Leaves and twigs | The ground | Many small fragments and a few whole leaves, flat and wet. |
| 12 | Rain rings on the puddles | The weather | Rings on the puddles, seen only from close. |

#### What the ground needs from the other systems, in order

1. **A lightmap bake of `402dxn` that includes the floors.** Today KOTOR draws the corridor's floor by its own small self-illumination, with no lightmap, which is why it is black. The floor needs lightmap coordinates and a bake with a sky that shines through the canyon's openings. This comes first, because every later step is judged by eye and nothing on the floor can be seen without it.
2. **The same light on the plants.** The flora must take the bake's light where it stands, so the green edge and the bare mud are lit alike.
3. **Wet highlights.** A wet floor in shade reads by what it reflects. The floor needs a specular highlight from the bake's main light direction, and reflections from the screen, from rays at Ultra, and from pictures of the surroundings taken at several places along the corridor.
4. **Rain and its shelter.** The rain, the wet film and the ripples exist. The ground must tell the weather where its puddles are, and the weather must keep rain out of the covered parts of the corridor.
5. **Fog low on the floor.** The fog grid exists. The mist that pools in the openings gives the cool glow the puddles reflect. It is tuned after the light, not by the ground.

### 2. The state of the art

A research sub-agent on Opus read the talks, papers and engine documents below. Its full report, with a table of what each technique needs from the hardware, is kept next to this plan as `plan-opus-research.md`. This section gives what matters for the plan. Where the named games have no public source, it says so.

#### What current games and engines do

**Wet ground.** The common model is still Sébastien Lagarde's "Water drop" series from Remember Me ([3a](https://seblagarde.wordpress.com/2013/03/19/water-drop-3a-physically-based-wet-surfaces/), [3b](https://seblagarde.wordpress.com/2013/04/14/water-drop-3b-physically-based-wet-surfaces/)), built on Jensen, Legakis and Dorsey's [Rendering of Wet Materials](https://groups.csail.mit.edu/graphics/pubs/wet_materials_egwr99.pdf). A wet porous surface has its colour multiplied by a factor that goes down to about 0.2 for a fully porous material, and its roughness moves toward that of water. Packed mud is very porous, so it darkens strongly and turns glossy, which is the look of the references. kjk's wet film already follows this model.

**Puddles.** Lagarde's [part 2b](https://seblagarde.wordpress.com/2013/01/03/water-drop-2b-dynamic-rain-and-its-effects/) fills puddles by height. Water appears first in the lowest pixels of the height map and rises with the rain. Footprints and ruts are the lowest points of mud, so they fill first. Part 2b also keeps covered places dry with a depth map seen from the rain's direction, which kjk's rain exposure already does. Ubisoft's write-up of [Simulating Tropical Weather in Far Cry 6](https://www.ubisoft.com/en-us/company/how-we-make-games/technologies/articles/simulating-tropical-weather-in-far-cry-6) (GDC 2022) is the closest published match to Dxun. It uses a wetness shadow map, puddles that grow from their centre as terrain decals, procedural ripples, and reflection pictures relit for the weather.

**Rain rings.** Lagarde's part 2b compares a water simulation, a flip-book and procedural rings, and chooses the rings. A texture holds circles with a random phase each, and four layers fade in as the rain gets heavier. kjk's `rain_ripples` is of this kind.

**Reflections.** Games chain several sources. Frostbite's [Stochastic Screen-Space Reflections](https://www.ea.com/frostbite/news/stochastic-screen-space-reflections) (SIGGRAPH 2015) is the reference for reflections from the screen. Lagarde and Zanuttini's [parallax-corrected cube maps](https://history.siggraph.org/?p=140207) (SIGGRAPH 2012) fill what the screen misses, with pictures fitted to nearby walls. An independent [frame study of Red Dead Redemption 2](https://imgeself.github.io/posts/2020-06-19-graphics-study-rdr2) reports that cube maps are its main reflection source and that its water adds screen-space reflections. EA SEED's [hybrid rendering talk](https://media.contentapi.ea.com/content/dam/ea/seed/presentations/dd18-seed-raytracing-in-hybrid-real-time-rendering.pdf) (2018) traces rays where the screen has no answer.

**Footstep-scale relief.** Parallax occlusion mapping, from Tatarchuk's [I3D 2006 paper](https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/Tatarchuk-POM-SI3D06.pdf), is still how games draw fine relief without more triangles. The same RDR2 frame study reports that Red Dead Redemption 2 writes footprints and wagon trails into a height texture that feeds parallax on the terrain. That is the best shipped example of footprints in mud without tessellation, and it is a source for the stamps of this plan. Unreal Engine 5's [Nanite displacement](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-virtualized-geometry-in-unreal-engine) runs inside Nanite's own rasteriser on the graphics card, so it cannot be copied outside Unreal. Its offline form bakes the displacement into the mesh, which is what the floor shape bake does.

**Layers and blending.** Height-blended layers, as in Mishkinis's [Advanced Terrain Texture Splatting](https://gamedev.net/tutorials/programming/graphics/advanced-terrain-texture-splatting-r3287), let pebbles show through mud and moss fill hollows first. kjk's ground already blends this way. Unreal's [Runtime Virtual Texturing](https://dev.epicgames.com/documentation/en-us/unreal-engine/runtime-virtual-texturing-in-unreal-engine) draws the blended ground into a texture once, which rocks and plants then read to fade into the ground. Far Cry 4's [Adaptive Virtual Texture Rendering](https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in) (GDC 2015) drew terrain and its decals into a virtual texture in the same way. Frostbite's [Terrain in Battlefield 3](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf) (GDC 2012) covers procedural masks on terrain. The ground canvas of this plan is a small form of the same idea.

**Placing small objects.** Guerrilla's [GPU-Based Run-Time Procedural Placement in Horizon Zero Dawn](https://www.guerrilla-games.com/read/gpu-based-procedural-placement-in-horizon-zero-dawn) (GDC 2017) places every object from density rules over painted and generated maps. The talk reports more than 500 kinds of asset and about 250 microseconds of graphics time on average. kjk's flora and ground masks already work from rules of this kind, and the stamp list uses them too.

**Lighting in shade.** The Last of Us Part II's [lighting talk](https://history.siggraph.org/?p=76961) shows baked ambient light carrying overcast scenes. Ghost of Tsushima lights its world with a grid of baked probes ([Patry, SIGGRAPH 2021](https://www.advances.realtimerendering.com/s2021/jpatry_advances2021.pdf)). Glossy wet mud also needs its reflections darkened where it cannot see the sky. Activision's [GTAO paper](https://www.iryoku.com/downloads/Practical-Realtime-Strategies-for-Accurate-Indirect-Occlusion.pdf) (2016) gives that occlusion from the screen, and [Moving Frostbite to Physically Based Rendering](https://www.ea.com/frostbite/news/moving-frostbite-to-pb) (SIGGRAPH 2014) gives a cheaper formula from occlusion and roughness.

**Where no source was found.** No public talk was found on the wet ground or the ground litter of The Last of Us Part II, Horizon Forbidden West, Hellblade II or Ghost of Tsushima, nor on the wet roads of the Matrix Awakens demo. Hellblade II's published material covers its photogrammetry. A secondary source reports that Ghost of Tsushima tessellates its terrain, which kjk cannot copy.

#### What fits kjk's limits and what does not

| Idea | Source | Fits kjk | Why |
|---|---|---|---|
| Porous wetness and a wet film | Lagarde, Remember Me | Yes, exists | Shader arithmetic only. |
| Puddles filled by height | Lagarde, Far Cry 6 | Yes | Shader arithmetic on a height. This plan fills real basins in the bake, which is more exact. |
| Procedural rain rings | Lagarde | Yes, exists | A few texture reads in puddles. |
| Reflections from the screen, then rays, then pictures | Frostbite, SEED, Lagarde | Yes | All three exist. Pictures at several places along a canyon are new. Rays run only at Ultra on cards that trace them. |
| Planar reflections | RDR2 mirrors | No | The floor holds many puddles at different heights, and a second scene pass is costly. |
| Parallax with depth written | Tatarchuk, Unreal's pixel depth offset | Yes | New code in kjk. It costs early depth testing on the floor. |
| Footprints in a height texture | RDR2 | Yes | The stamps and the canvas. |
| Nanite runtime displacement | Unreal Engine 5 | No | It needs Nanite's own rasteriser. |
| Hardware tessellation | Ghost of Tsushima, older engines | No | wgpu has no tessellation stage. |
| Mesh shaders | Unreal Engine 5, recent engines | No | They leave out the GTX 1050 Ti. |
| Displacement baked into the mesh | Unreal's offline Nanite displacement | Yes | The floor shape bake, on the rock bake's code. |
| Runtime virtual texture of the ground | Unreal, Far Cry 4 | Yes | Render to texture and texture reads only. The canvas. |
| Deferred and G-buffer decals | Unreal | No | kjk has no G-buffer. Decals would also not change the height. |
| Placement from density rules | Horizon Zero Dawn | Yes | kjk's masks already work this way. The stamp list runs on the processor in the bake. |
| Baked light with direction | The Last of Us Part II, Ghost of Tsushima | Yes | kjk's baker and directional lightmaps exist. |
| Screen-space occlusion of reflections | GTAO, Frostbite | Yes | Depth and normals only. kjk has ambient occlusion and specular occlusion on rock. |

The research also proposed laying leaves and twigs as small meshes bent to the baked ground. This plan does not take it. A bent mesh still has its own edge and its own depth over the floor, which is how the cards of 2026-12-13 failed. Stamps in the canvas give the same flat placement with no edge at all.

### 3. The technique for each feature

Each entry says what is chosen, why, which other candidate lost and why, whether it is code in kjk or content in the test bed, and where the material comes from.

#### 3.1 Light on the floor

**Chosen.** A lightmap bake of `402dxn` with the floors included, made with the existing baker (`tools/light-kinds/bake.sh`, the one that baked `401dxn`) and directional lightmaps. The floors get lightmap coordinates projected from above, as `401dxn`'s meadow got them from `unwrap/unwrap.py`. A projection from above does not change when the floor's shape changes by a few centimetres, so a later floor shape bake does not force a new unwrap. The sky of the bake is an overcast dome, brighter toward the canyon's openings, with a weak, high sun behind clouds. The bake also gives the ground system real shade, which can replace the "shaded" guess the ground file makes today from the distance to walls and plants.

**Lost.** Ray-traced bounce light alone lost, because it runs only at Ultra and on cards that trace rays, and because room meshes in kjk are drawn as their texture times their lightmap, so they would need a new lighting path. Raising the floor's self-illumination lost, because it gives flat light with no direction and no falloff from the openings, which is the very thing the references show.

**Kind of work.** Mostly content and tooling. The unwrap of the floors and the bake are content in the test bed. Porting the unwrap from Python to Rust is code, and is worth doing because every natural floor of both games will need it.

#### 3.2 Wet highlights and reflections

**Chosen.** Three sources, used in this order.

1. Screen-space reflections, which exist, for what is on screen.
2. Ray-traced reflections at Ultra, which exist on Metal. Their hits must be shaded with the hit surface's colour and its lightmap, which the water system's plan (issue 51, section 7) already asks for.
3. Pictures of the surroundings at several places. Today `env/<module>.png` is one picture for a whole area. A long canyon needs about 6 to 10 such pictures along its path, each with a sphere of influence, and the floor reads the nearest one or blends between two. This is a room reflection probe as the reflection note of 2026-12-10 names it in its "Still to do" list.

On top of these, the wet film takes a small highlight from the main direction stored in the directional lightmap. This highlight costs a few arithmetic operations and gives every wet lump a glint toward the light, at every preset.

**Lost.** A single picture of the surroundings for the whole area lost, because a puddle near the dark end of the corridor would reflect the bright opening. Planar reflections lost, because the floor is not one plane and they need a second render of the scene.

**Kind of work.** Code in kjk for the several pictures and their blending, and for the highlight from the lightmap's direction. Content in the test bed for the capture points and the pictures.

#### 3.3 Footstep-scale relief

**Chosen.** Relief at two scales.

- **From 5 cm to 1 m, geometry.** The floor shape bake cuts every floor triangle of the area that lies within a set distance of the walkable ground into pieces of about 4 cm near the walkable floor, growing to 16 cm farther away, as the rock bake does for walls. It pushes each corner by a height field computed in Rust from rules: a worn centre that follows the `track` measure, ruts along the path's direction, trampled lumps from noise, puddle basins, the large stamps (footprints, roots, flat slabs), and the large-scale relief of the chosen mud scan. Then meshoptimizer simplifies the result to within 2 mm, as the rock bake does. The edges shared between rooms stay fixed, so no crack opens.
- **Under 5 cm, parallax on the canvas.** The floor's shader runs its parallax on the canvas's single height texture, instead of on three blended layers as today. At Ultra it writes the depth it finds, so grass blades, stones and the main character's boots meet the relief where it is, not where the flat face is. No shader of kjk writes a depth from parallax today, so this is new code, in the prepass and in the main pass alike.

**The limit on height.** The proposed limit is 2 cm below the walkmesh to 4 cm above it on the trodden part of the path, and up to 6 cm above it within 40 cm of the walkable edge. A boot that sinks 1 or 2 cm into mud looks right, while a boot that floats over a rut looks wrong. So the worn centre is made by raising the edges, not by lowering the middle, and the ruts are cut down from a base that stands 2 cm above the walkmesh. David decides the final numbers from a recording of the main character walking and fighting on the path.

**Lost.** Parallax alone at a depth of 8 to 10 cm lost. It swims at grazing angles, it costs most exactly where the camera looks along the floor, and it cannot change what a boot or a stone touches. Tessellation lost, because wgpu has no tessellation stage. Mesh shaders lost, because they leave out the GTX 1050 Ti. Displacing the floor in the vertex shader from the canvas lost for now, because the lightmap bake and the ray-tracing structures would not see that shape. It stays a later option for camera close-ups.

**Kind of work.** Code in kjk for the floor shape bake, built on `wall_shape.rs`, `wall_bake.rs` and the format 3 bake file. Content in the test bed for the rule numbers and the large stamps.

#### 3.4 The ground canvas

**Chosen.** A camera-centred clipmap of three levels, each 1024 by 1024 pixels. The inner level covers about 10 m at about 1 cm per pixel, the middle one about 40 m at 4 cm, and the outer one about 160 m at 16 cm. When the camera moves, only the strips of the clipmap that come into view are drawn again, by a render pass that draws:

1. the area's surface layers (the mud, the soil, the moss), blended by height from today's mask rules;
2. the stamps that touch the new strips, in the order the bake lists them;
3. the wetness and the water depth of the floor shape bake.

The floor shader then reads one colour texture and one height and normal texture per pixel, and runs its parallax on the height alone.

**Why.** Today every pixel of the floor blends up to three layers and two leaf tiles, and does it again at each of up to 32 parallax steps. That makes every new feature cost more on every pixel, every frame. The canvas does that work once, when a strip comes into view, and the cost of a frame stays the same however many stamps there are. It also makes every stamp part of the floor itself, which is what David asked for after the leaf cards failed.

**Lost.** Drawing the stamps directly in the floor shader by texture bombing (looking up the nearby cells of a grid in each pixel) lost, because each pixel would read 4 to 9 cells, at each parallax step, for each kind of stamp. It stays as the fallback if the canvas fails (see the risks). Deferred decals lost, because kjk shades in a forward pass after a depth and normal prepass and has no G-buffer to project decals into, and because a decal does not change the height that the parallax, the puddles and the shadows use. Baking one large texture for the whole area lost, because the walkable floor of `402dxn` would need tens of millions of pixels at 1 cm.

**Kind of work.** Code in kjk. It is the largest single piece of new code in this plan.

#### 3.5 The mud's material

**Chosen.** A new wet packed mud, made from downloaded CC0 scans that carry a measured height map. The candidates are the mud and forest-ground scans of Poly Haven and ambientCG. `brown_mud_02` and `mud_forest` from Poly Haven are already in `polyhaven/tex2k`. A Rust tool regrades the chosen scan's colour toward the reference's grey-brown, measured on crops of `402dxn-close.jpg`, and rebuilds its roughness so the raised lumps are a little rougher than the wet hollows. The small dark fragments of the first kind of leaf are part of this material, as stamps of the "crumb" kind (see 3.8), not as painted texture.

Gemini (Nano Banana) may make colour variants of the chosen scan, for example a darker silt and a paler dry crust, using the scan as its reference. The height of a variant always comes from the scan, never from the generated colour, which follows David's rule on height maps.

**Lost.** A material generated entirely by an image model lost, because it has no measured height. Today's track texture lost, because it reads as lumpy stones more than as packed mud at the scale of the close view.

**Kind of work.** Content in the test bed, made by a Rust tool in `kjk-support`.

#### 3.6 Puddles and the runnel

**Chosen.** The floor shape bake fills the basins of its height field with water, by the priority-flood method. Each basin gets the height its water would reach before it spills. The rain's amount then sets how full each basin is, from a damp film to the brim. The bake stores the water level on each corner of the floor mesh, and the canvas stores it per pixel. A pixel is under water where the canvas's height is below the water level, so the puddle's edge follows every lump of the mud. The runnel down the centre is a chain of basins along the lowest line of the worn track, with a slight slope toward the canyon's low end, so its water reads as flowing.

The puddle's surface uses the existing puddle shading in `odyssey.wesl`: a flat normal, a roughness of 0.045, the reflection chain of 3.2 and the rain's rings (`rain_ripples::rings_lod`). The ripples run only where the water is deeper than about 5 mm, so they do not ring on wet mud.

**Lost.** Today's puddles from the rain map (`puddle_at`) lost, because they come from noise and from the texture's cavity, so they do not lie in the ruts and footprints. They stay as the fallback for every floor that has no floor shape bake.

**Kind of work.** Code in kjk for the fill and the water level. The amount of water is a number in the test bed's look file.

#### 3.7 Footprints and ruts

**Chosen.** Ruts are part of the floor shape bake's rules (two shallow grooves along the track, 30 to 40 cm apart, wandering slowly). Footprints are stamps. An agy conversation on Gemini Neon sculpts in Blender a set of 6 to 8 boot prints with our own sole patterns, plus the prints of a large clawed animal, and renders each as a height and colour stamp from above. The bake lays boot prints along the lowest line of the worn track, at a stride of 0.7 to 0.8 m, alternating left and right, in two or three overlapping trails, with older prints softer and partly filled with water. Prints deeper than about 2 cm go into the floor shape bake. Fainter ones go only into the canvas.

**Lost.** Footprint decals drawn over the floor lost, because they do not change the floor's height, so they do not collect water or catch light like the references' prints.

**Kind of work.** Content for the stamps, from Blender. Code in kjk for laying them along the track.

#### 3.8 Pebbles, crumbs, leaves and twigs

**Chosen.** All four are stamps in the canvas.

- **Crumbs** are the small fragments: bits of leaf, bark and grit, 1 to 4 cm. There are dozens per square metre on the green edge and fewer on the bare mud. They are cut from the leaves already made by agy for the leaf cover (`art5/leaves`), and from bark and twig renders, by a Rust tool that darkens them toward the mud's colour.
- **Pebbles** from a few millimetres to about 5 cm are cut, one stone at a time, from a CC0 gravel scan, keeping each stone's measured height.
- **Whole leaves**, 5 to 10 cm, come from the same agy leaves. They are rare, as in the references. A rule sets how many lie per square metre for each place, and the bake writes exactly that many.
- **Twigs** are rendered from above in Blender from Poly Haven's `dry_branches_medium_01`, which the ground plan of 2026-12-13 already named.

Each stamp carries its own roughness and wetness, so a leaf on wet mud is glossy and dark. The mud's height is blended with the stamp's height, so mud covers the low edges of a leaf or a pebble and it looks pressed in. The leaf cover of today (two tiles at four levels) is replaced by these stamps.

**What is different from the rejected leaf cards and litter pieces.** The cards were separate flat meshes over the floor, so they floated and z-fought. The litter pieces were 3D meshes placed at random, so they did not lie flat. A stamp is neither. It is written into the floor's own picture and height, at the floor's own place, so it cannot float, cannot z-fight, and cannot stand at an angle to the floor. Its density is a number per place, not the density of a pre-rendered tile, so the "too many leaves" problem of the tiles cannot come back.

**Lost.** Today's leaf tiles lost, because one tile already covers 57% of the ground with 15% of its leaves, and because the tiles repeat. Mesh decals lost, because David rejected that look twice.

**Kind of work.** Content for the stamps. Code in kjk for the stamp list and the rules that place it.

#### 3.9 Large stones and flat slabs

**Chosen.** Stones from about 15 cm to 50 cm, and the flat slabs of the character view, are meshes from CC0 rock scans (Poly Haven's rock models, reduced to 300 to 1,500 triangles each and sorted into rounded stones and flat slabs). The scatter system places them by rules: in the green edge, along the foot of the walls, at the edges of puddles, and as rare slabs in the track. Each one sinks 50 to 70% into the floor and turns to follow the floor's slope from the floor shape bake. Its lowest 3 to 5 cm are shaded by the ground shader, with the same canvas, so its foot takes the mud's colour and wetness. A stamp of mud pushed up around it goes into the canvas and into the floor shape bake. Moss grows on its top by the rock family's ledge rule.

**What is different from the rejected litter pieces.** The pieces of 2026-12-13 sat on a flat floor, at random places, and some stood half up the wall. These stones sink into a floor that has real relief, at places that follow rules, with their foot painted by the floor's own shader and a ring of mud around them. A stone in the track is a flat slab almost level with the mud, so it does not rise over the walkmesh by more than the floor's own limit.

**Lost.** Stamps alone for all stones lost, because a 30 cm stone needs a silhouette and its own shadow. Stamps alone are kept as the fallback for the Low preset.

**Kind of work.** Content for the meshes. Rules in the scatter system's data. Code in kjk for the foot blending, which already exists for the soil bank at the foot of the walls.

#### 3.10 Roots

**Chosen.** Roots on the walkable floor are part of the floor. A rule draws root lines from the foot of the walls and from the large plants across the green edge, with a few crossing into the track. The floor shape bake raises a narrow ridge along each line, 2 to 4 cm high, and the canvas paints a root's bark along it, thinning and diving into the mud at its end. Roots off the walkable floor, at the foot of the walls and under the large plants, are meshes modelled in Blender by an agy conversation on Gemini Neon. They are 5 to 15 cm thick and dive into the floor and into the rock, and their foot is shaded by the ground shader.

**Lost.** Root meshes on the walkable floor lost, because a root thick enough to read as a mesh rises above the floor's limit, and characters would walk through it.

**Kind of work.** Code in kjk for the root lines in the floor shape bake. Content for the root meshes and the bark stamp.

#### 3.11 The green edge

**Chosen.** One gradient measure, from the bare mud's centre to the walls, drives both the surface and the plants. On the surface, the canvas blends from bare mud to trampled mossy mud, then to mossy soil and thick moss, with noise so the line wanders. In the flora system, the same measure sets the density of the low plants: none on the bare mud, a few small sprouts where the moss starts, then clover-like plants and low tufts, then ferns toward the walls. The low plants come from CC0 meshes already downloaded (Poly Haven's `celandine_01`, `periwinkle_plant` and `weed_plant_02`) and from the existing grass cards. Their bases take the floor's light from the bake, as point 2 of "What the ground needs" asks.

**Lost.** A hard mask between mud and moss lost, because the references have no border. A rule that fills the edge with plants only, without changing the surface, lost, because the gaps between plants would show bare mud.

**Kind of work.** Content in the ground file and the flora file. A small code change in kjk so the flora can read the ground's measure.

#### 3.12 Moss banks and mossy logs

**Chosen.** An agy conversation on Gemini Neon models in Blender three or four mossy log pieces, 1 to 3 m long, and two bank lips, which are low curved shelves of soil with moss on top and roots showing in their face. The scatter system places them along the edges of the raised banks that KOTOR's floor already has, found from the floor's slope. Each one is sunk into the bank, and its foot and top take the ground shader and the moss layer.

**Lost.** Moss layers alone on KOTOR's bank lost, because the bank's edge stays one straight polygon. The wall shape bake applied to floors lost, because the banks are walkable.

**Kind of work.** Content for the meshes and the placing rules.

#### 3.13 The foot of the walls

**Chosen.** The soil bank of 2026-12-16 stays. The canvas adds the damp, darker band about 0.5 m wide along the walls, using the floor shape bake's distance to the rock. A dark crease comes from that distance and from the bake's occlusion. The stones of 3.9 and the roots of 3.10 collect along the foot, and the green edge's ferns grow in clumps there. The rock family's foot band (moss and soil creeping up the rock) already reads the floor's soil picture, and will read the canvas instead.

**Lost.** Rock meshes placed along the foot to hide the seam lost for the corridor, because the rock meets the walkable ground within 17 cm along half of the corridor's edge (the measure of 2026-12-16), so there is no room for them to stand in front of the wall.

**Kind of work.** Mostly content. Small code in kjk so the rock wall's foot reads the canvas.

#### 3.14 Rain rings, splashes and drips

**Chosen.** The existing rings and splashes, limited to water deeper than about 5 mm, and kept out of the covered parts by the existing rain exposure. Drips under overhangs are a later item of the weather, not of this plan.

**Kind of work.** Tuning in the look file, and a small code change so the rings read the canvas's water depth.

### 4. The steps

Each step lists what David sees that he cannot see today, on which cameras, and which choices are his. All pictures are taken in the game's own light and are never brightened.

**The cameras.** The four reference cameras are the standard cameras `402dxn-wide` and `402dxn-close` (`shots4.sh`), and the showcase cameras `402dxn fern-bank-third` and `402dxn flowers-ridge-third` (`showcase.cams`). The corridor cameras are the nine cameras of `shots/cave-inventory/cams.txt`. Each step shows the reference next to the new picture for the four reference cameras.

#### Step 1. Light the corridor

- **What is done.** The floors get lightmap coordinates from above. `402dxn` gets a bake with an overcast sky that is brighter toward the openings. The flora takes the bake's light.
- **What David sees.** For the first time, the corridor's floor can be seen. Light falls in from the openings and the bend and fades into shade deeper in. Today's ground (its mud, moss and leaves) shows as it is, without any change to it.
- **Cameras.** All four reference cameras and the nine corridor cameras.
- **David's choices.** Three bakes, each a set of pictures. They differ in how bright the sky is through the openings and how dark the deepest part of the corridor stays. David said on 2026-12-14 that the corridor stays dark in the end, perhaps with a lit entrance, and the three bakes span that range. He also says whether the plants now look right next to the floor.

#### Step 2. Wet highlights and reflections

- **What is done.** Six to ten pictures of the surroundings along the corridor. The highlight from the lightmap's main direction on the wet film. The ray-traced reflections shade their hits with colour at Ultra.
- **What David sees.** Today's puddles and wet film start to shine. The puddles near the openings reflect the bright sky and the opening, and the ones deep in the corridor reflect the dark walls. The wet mud glints toward the light.
- **Cameras.** The four reference cameras and the corridor cameras `canyon-b`, `canyon-c` and `canyon-floor`, plus a recording that walks the corridor, because reflections change as the camera moves.
- **David's choices.** How strong the wet highlight is, from two or three versions.

#### Step 3. The ground canvas, with today's look

- **What is done.** The canvas replaces the floor shader's own layer blending. It draws today's layers and today's leaf tiles into the canvas.
- **What David sees.** Nothing new. This step lays the groundwork for steps 4 to 9. Its pictures must match those of step 2, and a recording of a fast run down the corridor must show no seams, no swimming and no late strips.
- **Cameras.** The four reference cameras and the corridor cameras, before and after, with the difference measured.
- **David's choices.** None. He can skip looking at this step.

#### Step 4. The new mud

- **What is done.** Three or four candidate wet mud materials from CC0 scans, regraded toward the reference, drawn into the canvas in place of today's track mud and soil.
- **What David sees.** Grey-brown packed mud instead of today's lumpy brown soil.
- **Cameras.** `402dxn-close` and `canyon-floor` first, then all four reference cameras for the chosen one.
- **David's choices.** Which mud. Each candidate is shown as the same two cameras side by side with the reference crop.

#### Step 5. The floor shape bake and its puddles

- **What is done.** The floor shape bake, with the worn centre, the ruts, the trampled lumps and the basins, and the water fill. The bake of step 1 is made again with the new floor.
- **What David sees.** The floor is no longer a flat plane. Light catches the ruts and lumps. Puddles lie in the ruts and the low ground, and a thin runnel runs down the track's centre. The main character's boots stand in the mud.
- **Cameras.** The four reference cameras, the corridor cameras at low angles (`canyon-a`, `canyon-b`, `canyon-c`), and a recording of the main character walking the corridor and of a fight there (`fight.sh` places one in `401dxn` and needs a camera in `402dxn`).
- **David's choices.** How high the edges stand over the centre, how deep the ruts go, within the limits of 3.3. How much water the basins hold when it rains.

#### Step 6. Footprints and stamps

- **What is done.** Boot prints and animal prints along the track. Crumbs, pebbles, whole leaves and twigs as stamps. Today's leaf tiles go away.
- **What David sees.** Footprints in the mud, some holding water. Fine grit and fragments in the mud. A few whole leaves and twigs, each one on its own and flat on the mud.
- **Cameras.** `402dxn-close` and `canyon-floor` for detail, then the four reference cameras.
- **David's choices.** How many whole leaves and twigs, and how many crumbs, from three densities. Whether the animal prints stay.

#### Step 7. The green edge

- **What is done.** The gradient measure from the track's centre to the walls. The moss and mossy soil in the canvas. The flora's low plants following the same gradient.
- **What David sees.** The bare mud narrows to the middle of the path. Moss and low plants grow over its edges, with no border, and hide most of the seam with the walls.
- **Cameras.** All four reference cameras, and `canyon-left` and `canyon-right`.
- **David's choices.** How wide the bare mud stays, and how thick the edge plants are.

#### Step 8. Roots and large stones

- **What is done.** Root lines in the floor shape bake and the canvas. Root meshes at the foot of the walls. Large stones and flat slabs from CC0 scans.
- **What David sees.** Roots crossing the edges and diving into the mud. Mossy stones half sunk in the green edge and at the foot of the walls. A few flat slabs in the track.
- **Cameras.** `402dxn-wide`, the character camera of `shots4.sh`, `canyon-left`, `canyon-right` and `canyon-floor`.
- **David's choices.** How many roots and stones. Whether each kind looks like it belongs to the floor or looks placed, judged kind by kind.

#### Step 9. Moss banks, logs and the foot of the walls

- **What is done.** The log pieces and bank lips from Blender. The damp band and crease at the foot of the walls from the canvas. The rock's foot band reads the canvas.
- **What David sees.** Mossy steps along the fern bank. A dark, damp band where the floor meets the rock, with stones, roots and fern clumps along it.
- **Cameras.** `402dxn fern-bank-third`, `canyon-left`, `canyon-right`, `canyon-back`.
- **David's choices.** Which log pieces and lips to keep.

#### Step 10. Rain on the new floor

- **What is done.** The rings and splashes follow the water depth. The rain stays out of the covered parts.
- **What David sees.** Rings on the puddles in the close view, and no rain where rock covers the corridor.
- **Cameras.** `402dxn-close` and a recording of the close view, because rings move.
- **David's choices.** How many rings, from two versions.

#### Step 11. The other preset levels

- **What is done.** The fallbacks of section 5 for High, Medium and Low.
- **What David sees.** The same four cameras at each preset.
- **David's choices.** Whether each preset's fallback is acceptable. Frame rates are measured only if David asks for it.

#### Step 12. The second area

- **What is done.** `401dxn` gets a ground file and a floor shape bake from the same rules, with no new code.
- **What David sees.** The landing site's meadow and paths in the new ground.
- **Cameras.** The standard cameras of `401dxn` and its showcase cameras.
- **David's choices.** Only tuning numbers. If `401dxn` needs new code, that is a sign that a rule was written for `402dxn` alone, and the plan fixes the rule.

#### How the systems serve every other natural floor

Each natural floor of both games takes the same pieces, chosen by the material map that links each original floor texture to a family and a preset.

- **The canvas, the floor shape bake and the stamps are shared.** An area's preset says which layers, which stamps and which rules it uses. Dxun's preset is wet mud with leaves, crumbs, roots and puddles.
- **Wet presets** (Dxun's jungle and landing, Kashyyyk's forest floor and the Shadowlands, the Unknown World's jungle paths, Telos's Restoration Zone) take puddles, wet film and roots.
- **Dry presets** (Korriban's valleys in both games, Dantooine's plains in both games, Malachor V's surface) turn off the water fill and the wet film, and use dust, cracked crust, grass edges, bones or ash as stamps. The floor shape bake still gives them ruts and footprints.
- **Sand** (Tatooine's dunes, the Unknown World's beach) belongs to the sand family. It uses the same floor shape bake for ripples and footprints and the same canvas for shells and pebbles.
- **Snow** (Telos's polar plateau) uses the floor shape bake for footprints and drifts, with the canvas holding the snow's sparkle and its trodden paths.
- **Each area needs a lightmap bake with its floors in it.** The unwrap from above, ported to Rust in step 1, serves every area whose floors have no lightmap coordinates today.

### 5. The cost

No step was measured. The costs below are in kind only.

| Step | What it adds on the graphics card | Fallback for lower presets |
|---|---|---|
| 1. Light | One lightmap read and one direction read per floor pixel, which other rooms already pay. About 8 to 10 MB of lightmaps for the area. | The same at every preset. Classic lighting does not use it. |
| 2. Reflections | 6 to 10 small pictures of the surroundings, about 1 to 2 MB each after blurring. One or two more reads where a screen ray misses. Ray-traced reflections on puddles at Ultra, which exist. | High and below take the pictures only, with no rays. Low takes the nearest picture only, with no blend between two. |
| 3. Canvas | Three textures of 1024 by 1024 for colour and three for height, normal and roughness, about 24 MB. A small render pass when the camera moves, drawing the new strips. The floor shader then reads fewer textures per pixel than today, because its parallax reads one height instead of three. | High keeps two levels. Medium keeps one level at 4 cm. Low keeps one level at 8 cm and no parallax. |
| 4. Mud | Nothing beyond the canvas. Texture memory for 3 layers at 2048 pixels, about the same as today. | The same pictures at lower mip levels. |
| 5. Floor shape bake | More triangles on the floor, up to about 1 to 2 million corners for the area by analogy with the rock walls, to be counted when the bake runs. A bake file of tens of MB in format 3. A water level per corner. Depth written by the parallax at Ultra, which turns off early depth testing on floor pixels and makes the prepass run the parallax too. | High and Medium use a coarser cut, 8 cm near and 32 cm far. Low draws KOTOR's flat floor with the canvas's normals. No preset below Ultra writes the parallax's depth. |
| 6. Stamps | More drawing in the canvas's update pass only. The stamp pictures, about 10 to 20 MB as one texture array. | The same stamps at every preset that has the canvas. Low draws only the whole leaves and the pebbles. |
| 7. Green edge | The flora's low plants, whose cost belongs to the flora's own culling and distant-plant plan (issue 41). | The flora's own fallbacks. |
| 8. Roots and stones | Instanced stone meshes, a few hundred near the path, at 300 to 1,500 triangles each, with shadows. Root meshes at the foot of the walls. | High and Medium use fewer and simpler stones. Low draws stones as stamps only. |
| 9. Banks and logs | A few dozen meshes. | Low drops the logs and keeps the bank lips. |
| 10. Rain | Nothing new. The rings already run on puddles. | The same as today. |

### 6. The risks

1. **The light makes the corridor flat and grey instead of dark and moody.** The references are dark, with light only in the openings and on wet surfaces. A bake with too bright a sky will wash out the walls and the floor alike. Step 1 shows this at once, in three bakes. If all three look flat, the plan lowers the sky dome's floor brightness and leans more on the wet highlights of step 2 for what can be seen.
2. **Feet float over or sink into the new floor.** This is the most likely fault of the floor shape bake. Step 5's recordings show it, and the bake can also print a map of how far the drawn floor stands from the walkmesh. If feet float, the floor's base is raised. If they sink too much, the edges' rise is reduced. If neither works on some slope, the bake keeps that slope flat.
3. **The canvas swims, shows seams or fills in late.** Clipmaps can show a line between levels, can lag when the camera turns fast, and must be rebuilt after a load or a cutscene cut. Step 3 exists to show this before anything depends on it, by matching step 2's pictures and by a fast recording. If the canvas cannot be made clean, the plan falls back to texture bombing in the floor shader, with fewer kinds of stamps and fewer parallax steps.
4. **Stamps look like stickers.** If a leaf or a pebble reads as printed on the floor, step 6's close pictures show it. The plan then deepens the height blend so mud covers more of each stamp's edge, and adds the stamp's own shadow from the canvas's height. If whole leaves still look wrong, the plan keeps only crumbs and pebbles, which are too small to read as stickers.
5. **Large stones look placed, like the litter of 2026-12-13.** Step 8 judges each kind on its own. If stones still look placed, the plan keeps them only at the foot of the walls and in the green edge, where plants cover their foot, and takes them out of the track.
6. **Puddles show as dark stains where reflections miss.** The reflection note of 2026-12-10 describes this failure. Step 2's walking recording shows it. The pictures of the surroundings exist for this case, and more capture points are added where a stain shows.
7. **The CC0 mud scans do not look like the reference's mud.** Step 4 shows several candidates side by side. If none fits, the plan makes colour variants with Gemini from the closest scan, keeping the scan's height.
8. **The floor shape bake changes the light bake every time.** A new floor shape needs a new light bake to be exact. Because the floor's coordinates come from above and the shape moves by a few centimetres, an old light bake can be kept while the floor's shape is being tuned. The final bake is made once the shape is chosen. The bake's hash of its inputs must name the floor shape bake, so a stale light bake is reported rather than drawn silently.
9. **The bake files grow too big for a packed mod.** The rock walls' bake of `401dxn` is 61 MB in format 3, above the packer's 32 MiB per file. The floor shape bake will meet the same limit. The plan writes the floor bake in the same format 3, splits it per room if needed, and follows whatever the rock work decides on shipping bakes.
10. **The work costs too much at Ultra.** Nothing is measured in this plan. The canvas is designed to make the floor cheaper per pixel than today, and the triangle count of step 5 is printed by the bake. Frame rates are measured only if David asks.
11. **The references ask for more than the ground can give.** Some of their look comes from the image model's own grading, depth of field and volumetric mist. Each step compares the same cameras with the references, and the gap that remains after step 10 is listed for the light, fog and camera systems, not forced into the ground.

## Part 2. The decisions

David read both plans and chose the ground canvas ("the canvas is way cleaner"). The plan that the work follows is therefore `plan-opus.md`, with its twelve steps. The points below are taken from `plan-neon.md` and added to it. Where this file and `plan-opus.md` disagree, this file wins.

### What is taken from the Neon plan

1. **Wetness numbers.** Wet mud outside the puddles has a roughness of 0.15 to 0.30. Standing water has a roughness of 0.02 to 0.05. Wet porous mud keeps 35 to 55% of its dry brightness. These are starting values for step 2 and step 4, and David tunes them from pictures.
2. **Muddy water.** Where the camera looks straight down into a puddle, the puddle shows shallow brown water, with the mud, pebbles and leaves under it visible near its rim. At grazing angles the same puddle turns into a mirror of the sky. This is part of step 5.
3. **Puddles under the overhangs.** Water that runs off collects in the basins of the covered parts of the corridor too. Rain rings stay out of those covered parts, because no rain falls there. This is part of steps 5 and 10.
4. **Specular anti-aliasing.** Glossy wet mud and rain rings sparkle in motion if their normals are too sharp for their roughness. Every step that adds gloss widens the roughness from the normal's variation across the pixel, as `odyssey.wesl` already does for paint coats, and checks a moving recording.
5. **Mixed tiles.** The mud, soil and moss use hex tiling, as the rock walls already do, so that no grid shows down the corridor. The tiling code is shared by the canvas pass and the floor shader. Because the floor's colour is still read per pixel (see the canvas below), the tiling costs three reads per layer once per pixel, and nothing per parallax step.

### The canvas holds the relief, not the colour (2026-12-17)

The ground-canvas conversation changed one point of the plan, in its design note `docs/research/2026-12-17-ground-canvas.md` on `remaster/ground-canvas`. The canvas holds the floor's height (the blended surfaces and the leaves), with two channels kept for wetness and water depth, but not the floor's final colour. Today's floor pictures have 1.5 to 2.4 mm per texel and are read at full sharpness out to about 10 m at 4K. A canvas of 1024 texels a level would blur the floor by two to three mip levels. So the parallax and the relief shadows read the canvas, and the floor shader reads the colour once per pixel at the point the parallax found, with today's code. The levels are four clipmap levels of 2048 texels, from 2 mm to 16 mm per texel, out to 16 m (64 MB at Ultra; five levels of 1024 texels, 20 MB, at High). The canvas is updated by a compute pass before the frame draws, so no strip can fill in late. Stamps go in as height plus a colour overlay, which is the one place the canvas's resolution shows on screen. The HQ asked the conversation to check the overlay's texel size at 3, 5 and 8 m from the standard cameras, and to consider centring the levels on the point the camera looks at.
6. **A separate floor bake file.** The floor shape bake is stored in its own file, not in the wall shape bake's file, because `401dxn`'s wall bake already exceeds the packer's 32 MiB limit for one file.
7. **One light pass for the floor and the soil bank.** The floor and the rock walls' soil bank are baked in the same lightmap pass, with the same sky, so no brightness seam shows where the bank meets the floor.

### Open choices

- **Roots on the walkable floor.** The Opus plan makes them ridges in the floor with bark painted from the canvas, so no character walks through a root. The Neon plan made them 3D meshes. The plan follows the Opus way, because it fits the canvas. David can still ask for meshes at step 8.

### The order of work

- Step 1 (the light) and step 3 (the canvas with today's look) do not depend on each other. They run at the same time, in two conversations.
- The canvas conversation proves step 3 against the floor's look of the moment, then again once step 1's bake is in.
- Step 2 (reflections) follows step 1.
