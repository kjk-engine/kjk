# Techniques for drawing plants and ground cover

Written on 2026-12-13. This note collects the ways current games draw plants on the ground, for each kind of plant in kjk's flora system. It compares them side by side so that two or three per kind can be built on one test spot in 402dxn, and David can choose from pictures. The note decides nothing and calls no candidate the best.

It builds on two earlier notes and does not repeat them.

- The grass note, [2026-12-12-youtube-grass-technique.md](2026-12-12-youtube-grass-technique.md), studied Toni Macaroni's engine, checked mesh shaders in wgpu 30, and holds the plan and log of the flora system.
- The rock note, `docs/research/2026-12-13-rock-rendering.md` on the branch `remaster/dxun-grass`, covers what wgpu 30 offers and lacks: no hardware tessellation, experimental mesh shaders, indirect draws without a GPU-written draw count on Metal, compute, ray queries and 64-bit texture atomics.

## How to read this note

Every claim carries a link to its source. The note uses two marks.

- **Stated** means the linked source says it.
- **Inferred** means it is my own reading, my arithmetic, or general rendering knowledge. It has not been tested in kjk.

Costs come only from the sources, with the GPU or console that the source names. Nothing was measured on our machines. A cost from a 2020 console is a guide to proportions, not a promise for kjk.

Four research sub-agents on Opus read most of the primary sources for this note. Their full reports, with every link, were kept in the session's scratchpad. The facts below were checked against those reports, and the kjk facts against the code on `remaster/flora-system`.

### Limits of this research

- The YouTube transcript service ran out of its daily quota during the research. The Ghost of Tsushima grass talk and the Horizon Zero Dawn vegetation talk were read partly through machine transcripts of poor quality. Claims from those transcripts are marked "low confidence".
- Most GDC Vault talks are behind a paywall. The Far Cry 5 terrain talk, the Witcher 3 landscape talk and Ghost of Tsushima's "Samurai Landscapes" could not be read.
- No primary source was found on how plants or ground cover are built in Red Dead Redemption 2, The Last of Us Part II, Uncharted 4, Star Wars Jedi: Survivor, Black Myth: Wukong, Kingdom Come: Deliverance 2 or Avatar: Frontiers of Pandora. The note makes no claim about them. Massive says only that Avatar has separate systems for foliage and for "micro-details" ([GamesBeat interview](https://gamesbeat.com/how-massive-created-the-world-of-avatar-frontiers-of-pandora-interview/), Stated).
- Ryan Brucks' own post on octahedral impostors (shaderbits.com) did not load. Epic's documentation of his Impostor Baker plugin was used instead.
- humus.name was down, so Emil Persson's numbers on trimming sprites come from his PDF only.

## What David saw

The picture David judged is `~/perso/kjk-support/dxun-grass/shots/s3/compare/6-402-path.png`. It shows 402dxn's canyon path from the third-person camera, with the step 2 build on the left and the step 3 build on the right.

- The path is a dark, flat soil texture between two mossy rock walls. It covers about half of the picture.
- On the right, a row of pale dead-leaf cards lines the left edge of the path. Each card is a few curled leaves on a flat picture. From this camera, which looks down at the path, they read as cut-out paper shapes lying on the soil.
- A few grass tufts stand at the far end of the path and along its right edge. The soil between them is bare.

The other pictures in that folder show the same problem in other places.

- `5-402-jungle-trail.png` shows tall grass on the right as large flat sheets of blades with straight edges, standing on dark ground. A lilac fern on a card stands alone in the foreground.
- `2-401-shade-corner.png` shows ferns and broad leaves in 401dxn's shade. Seen from a little above, the blue ferns form a mat of flat shapes. The broad leaves read best, because their cells are large and dense.
- `1-401-character.png` shows the meadow, which reads well. Grass seen from the side is what crossed cards do best.
- `7-camera-fade.png` shows head-high stand-ins of broad leaves. Up close each leaf is a large flat picture, and its veins and edges are blurred. The camera fade on the right works.

**Inferred.** The plants that fail are the ones whose real shape is wide and flat, or whose leaves are large: dead leaves, ferns and broad leaves. A crossed vertical card cannot show them from above, because from above a vertical card shows its edge. Grass seen from the side does not have this problem.

## The short version

These are the main findings. Each is explained, with its sources, in the sections below.

1. **Current games no longer draw hip-high plants as crossed pictures.** They draw real stems, and each leaf or frond is its own small mesh. The mesh is cut tightly around the leaf's outline, and alpha cuts only the ragged edge. Big leaves are often fully modelled, with no alpha at all. Crossed cards remain for grass, small ground cover and far away ([SpeedTree cutout editor](https://docs.unity.com/en-us/speedtree-modeler/10/cutout-editor), [Epic on Nanite content](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content), Stated).
2. **kjk already owns plants of that kind.** The Poly Haven CC0 models that kjk renders into its sheet are game-style plants of 800 to 16,000 triangles each, with real fronds and leaves. kjk could draw the meshes, or reduced copies, instead of pictures of them (measured from the files, see section 3).
3. **Shipped games never rely on the floor material alone near the camera.** Frostbite's terrain notes say a heightfield floor "will still not look natural up close" without small 3D pieces on it ([Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), Stated). The pattern that ships is a pair. A layered floor material carries colour, small relief and wetness. Small meshes placed from the same masks carry the shapes, and they take the floor's colour and normal at their base so that no line shows ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf), Stated).
4. **None of the near techniques needs anything kjk lacks.** Instanced meshes, compute culling, one indirect draw per plant kind with a count written by compute, translucency, baked ambient occlusion and wind all run on plain vertex, fragment and compute shaders on both Metal and Vulkan. Mesh shaders and visibility buffers are later speed-ups (Inferred, from the sources in section 6).
5. **Voxels and cluster LOD solve forests kilometres wide.** At KOTOR's distances, a 2 m tree fern at 60 m still covers about 31 pixels of a 1080p screen. The far form must hold up at 25 to 100 pixels and from above. Mesh LODs and hemi-octahedral impostors fit that range (Inferred, arithmetic in section 5).

## How kjk draws plants today

This section restates only what the comparisons below need. The grass note has the full story.

- Each tuft is a shape pulled from two lists by vertex number. One list holds the room's tufts and the other holds the shapes. A vertex costs 4 bytes ([crates/game/src/grass_blades.rs:103](../../crates/game/src/grass_blades.rs)).
- Every shape in a patch is padded to the vertex count of the largest shape ([crates/game/src/grass_blades.rs:430](../../crates/game/src/grass_blades.rs)). **Inferred.** This matters for real meshes. If a 2,384-triangle fern joined the same list as the grass, every grass tuft in that patch would also cost 7,152 vertices. Real meshes therefore need their own patches or draws per kind, or per size class.
- Today's shape for a flora plant is three curved cards through one point, cut from a cell of the sheet ([crates/game/src/grass_blades.rs:534](../../crates/game/src/grass_blades.rs)). Under some kinds a fourth card lies flat on the ground as a carpet.
- On the Ultra path the alpha test runs in the depth prepass with a dither, and the main pass draws where its depth matches the prepass. The main pass still samples the alpha and discards again ([crates/game/src/grass.wesl:1049](../../crates/game/src/grass.wesl)).
- A layer can switch each plant to one flat card that faces the camera past a set distance (`flat_from_m`).
- Wind is one sine wave per tuft along the area's wind direction. The prepass and the main pass write motion for TAA and DLSS.
- The grass takes the lightmap of the room mesh under it, contact shadows on the Ultra path, a bent normal, darker roots and a little light through the blades.

## 1. Ground cover on soil

This is the base layer on a soil floor: dead leaves, twigs, moss, roots, seedlings and small stones. It is David's main complaint about the canyon path.

### G1. A layered floor material with height blending

**What it is.** The floor is several tiled materials, for example wet packed mud, leaf litter, moss, a mat of roots and gravel. Each has its own height map. The blend between layers compares heights, so mud fills the gaps between leaves and moss sits on the bumps. A plain linear blend makes stones look evenly coated in sand ([Mishkinis, Advanced Terrain Texture Splatting](https://www.gamedeveloper.com/programming/advanced-terrain-texture-splatting), Stated). The masks come from paint or from rules such as slope, cavity, height above water, distance to the path and noise. Frostbite computed its masks in the shader from slope and height and added tiled detail masks for close views ([Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), Stated).

Call of Duty hides tiling by giving each vertex a random rotation, one of 16, from its world position. A pixel then samples the same material up to four times. The talk calls the cost "well worth it" ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf), Stated). The rock note covers hex tiling, which does the same job.

**How it would look on the trail.** The path would read as packed mud with litter heaped at its edges, and the sides as almost all litter and moss. The edge between them would be soft but uneven, as on a real trail. Rain would help, because puddles in the low parts of the height map and darker, glossier mud make the relief readable in the dark. It would still be a flat floor from the side (Inferred).

**What it needs.**
- Art. Four to six tileable materials with colour, normal, roughness and height. Poly Haven has CC0 textures that fit, among them `forest_leaves_02`, `forest_leaves_03`, `forest_leaves_04`, `leaves_forest_ground`, `brown_mud_leaves_01`, `forest_floor`, `forest_ground_04` to `06`, `mud_forest`, `roots`, `dry_decay_leaves` and `moss_wood` (listed from the [Poly Haven API](https://api.polyhaven.com/assets?type=textures) on 2026-12-13).
- Engine. KOTOR's floors are room meshes with one texture each, not terrain. The layered material would be a remaster material for the floor faces, with masks computed per room at load from the same fields the flora already measures (water, obstacle, path, slope and light). This joins the floor redo that David already plans (Inferred).
- Data. A mask texture per room, or masks computed in the shader from world position and the flora fields.

**Cost.** Frostbite's shader splatting cost 10 to 20 ms on PS3-era hardware before it cached the floor in a virtual texture ([Widmark, GDC 2012](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf), slide 31, Stated). That was for a whole open-world terrain with many layers on a 2006 console. On a 2026 GPU, four to six layers on room floors is a moderate pixel cost (Inferred).

**wgpu.** Plain fragment shading on Metal and Vulkan.

### G2. Parallax on the floor

**What it is.** The floor's fragment shader marches the view ray through the height map, so leaves seem to stack and stones seem to stand up. kjk already has parallax occlusion mapping on rooms, and the rock note covers it. Tatarchuk's method fades it to plain normal mapping at a distance and raises the sample count at grazing angles ([Tatarchuk, SIGGRAPH 2006](https://www.advances.realtimerendering.com/s2006/Tatarchuk-POM.pdf), Stated).

**How it would look on the trail.** Leaf litter is only a few centimetres deep, so parallax suits it well at 2 to 10 m. Each leaf edge would break the wet highlight instead of one smooth sheen across the patch. Anything taller than a few centimetres keeps a flat outline and swims as the camera moves (Inferred). The Horizon Zero Dawn remaster dropped "an earlier approach using higher-resolution textures and parallax mapping" for two city floors and rebuilt them with geometry ([PlayStation Blog, 2024-10-17](https://blog.playstation.com/2024/10/17/horizon-zero-dawn-remastered-a-deep-dive-into-its-enhancements/), Stated).

**What it needs.** Height maps for the floor layers, which the Poly Haven textures include. Writing the parallax depth, as the rock note proposes, would let contact shadows and the plants' bases meet the litter's surface.

**Cost.** No source gives a millisecond figure. The cost grows with steps times pixels, and the floor fills much of a third-person screen (Inferred).

**wgpu.** Already in kjk on both backends.

### G3. Small 3D pieces placed from the floor's own masks

**What it is.** A pass places small meshes near the camera on a jittered grid, reading the floor's masks at each point. Frostbite called them "undergrowth": "grass, plants, stones and debris", "about 1 m max", "up to a couple of instances per m²". It placed them from the same masks that texture the floor, because separate maps had to be repainted by hand whenever the floor changed ([Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), Stated). Battlefield 3 called terrain decoration "as important as the terrain surface itself". It drew sparse pieces far out and added denser pieces near the camera ([Widmark, GDC 2012](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf), slides 8, 21 and 22, Stated). Horizon Zero Dawn placed undergrowth 1 m apart in 32 × 32 m blocks, from more than 500 asset types ([van Muijden, GDC 2017](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf), Stated). DICE scanned "leaves and twigs", clover ground, ferns, logs and stumps as ground scatter for Star Wars Battlefront ([Hamilton and Brown, GDC 2016](https://www.slideshare.net/slideshow/photogrammetry-and-star-wars-battlefront/60185500), Stated).

**The pieces that lie flat.** Leaves, leaf clusters, twigs, root segments and pebbles lie on the ground. Seen from above, a crossed vertical card shows only its edge, so these pieces must be real low-poly meshes that lie on the surface and follow its slope (Inferred). A leaf of 6 to 12 triangles cut to its outline needs no alpha test and causes no overdraw (Inferred). Frostbite notes that fine alpha detail defeats the GPU's hierarchical depth culling ([Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), Stated).

**The pieces that stand up.** Seedlings, small ferns and moss tufts stand up. They can be small real meshes, or alpha cards arranged as a star with cards tilted outward, so they keep some area from above (Inferred).

**How it would look on the trail.** This is what replaces "a soil texture plus a few sprites". The path's edges and sides would be covered by curled leaves, crossing twigs, roots and pebbles, each with its own shading and its own wet highlight. From the third-person camera the leaves would show their tops and their curl, not a cut-out outline (Inferred).

**What it needs.**
- Art. A small set of pieces per biome: 6 to 10 single leaves in three or four states of decay, 3 or 4 leaf clusters, twigs, root segments, pebbles, moss clumps and seedlings. Poly Haven has CC0 models that fit or can be cut up: `root_cluster_01`, `root_cluster_02`, `single_root`, `pine_roots`, `bark_debris_01`, `dry_branches_medium_01`, `moss_01` (204 triangles in all) and the rocks of `rock_moss_set_01` and `_02` (listed from the [Poly Haven API](https://api.polyhaven.com/assets?type=models&categories=nature) on 2026-12-13). Single leaves are simple to model or to cut from a scanned leaf texture in Blender (Inferred).
- Engine. A new base-layer kind that places meshes, not cards. kjk's flora rules already decide per point what grows. The pieces would be a layer with its own density, drawn as instanced meshes in their own draw per piece type (Inferred).
- Data. A footprint per piece so that pieces do not overlap (Stated for Horizon), and a rule per piece in the flora file.

**Cost.** Battlefield 3 on PS3 spent 1 to 4 ms drawing its terrain decoration ([Widmark, GDC 2012](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf), slides 26 and 27, Stated). Horizon Zero Dawn's whole placement system averaged about 250 µs of GPU time for over 100,000 objects, on PS4 by inference ([van Muijden, GDC 2017](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf), Stated). kjk places tufts once at load, so it pays no placement cost per frame (Inferred).

**wgpu.** Instanced draws, or one indirect draw per piece type with the instance count written by compute. That works on Metal without a GPU-written draw count (Inferred).

### G4. Pieces that take the floor's colour and normal

**What it is.** Each piece reads the floor's colour, and sometimes its normal, at its own position. It blends toward them near its base. Frostbite's undergrowth "blends in with the terrain by compositing its color map with the diffuse color from the actual terrain grass shader. Lighting uses the normal of the heightfield to look the same as the terrain" ([Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), figure 22, Stated). Call of Duty tints clutter from a low mip of the terrain's virtual texture and snaps grass to the terrain height. Without the snap, "the grass actually floats above the terrain" ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf), Stated).

**How it would look on the trail.** In the dark and the rain, the difference that shows most is light. A piece lit by its own normal looks brighter or darker than the soil around it. A piece lit by the floor's normal near its base looks like part of the ground (Inferred). kjk's grass already takes the lightmap under it, which is half of this. The other half is the floor's colour.

**What it needs.** A floor colour that a piece can read anywhere. In kjk that can be the room texture under the piece, sampled at its UV, as the grass already finds the lightmap under each tuft. A shared leaf atlas between the litter layer of the floor and the litter pieces would make the 3D leaves the top layer of the same litter (Inferred, built from the Frostbite and Call of Duty sources).

**Cost.** One texture fetch per vertex or per pixel and a blend. Call of Duty samples a low mip on purpose to keep it cheap (Stated).

**wgpu.** Plain shading.

### G5. Skirts for roots, logs and rocks

**What it is.** The base of a larger piece sinks into the floor without a hard line. Call of Duty's "skirts" move vertices near the ground to the terrain height, and blend pixels to the floor's colour by their height above it ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf), Stated). Unreal does it with runtime virtual textures, which the landscape writes and the meshes read back ([Unreal RVT docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/runtime-virtual-texturing-in-unreal-engine), Stated). Unreal artists also offset pixel depth and dither the edge under TAA. Forum posts call that expensive, and no first-party cost figure was found ([Unreal forum](https://forums.unrealengine.com/t/is-there-a-way-to-have-pixel-depth-offset-blend-multiple-non-landscape-meshes-together-using-the-same-material/468004), Stated by forum posts only).

**How it would look on the trail.** Roots that cross the path and half-buried stones would grow out of the mud instead of sitting on it. This also answers the straight line the grass log notes where a flat card meets the ground (Inferred).

**What it needs.** The floor height under each vertex, which kjk has from the walkmesh, and the floor colour from G4.

**Cost.** No source gives one. Depth offset in the fragment shader turns off early depth testing for those pixels (Inferred).

**wgpu.** Plain shading. Fragment depth writes exist on both backends.

### G6. Decals on the floor

**What it is.** A decal paints colour, normal and roughness onto a surface, for example a drift of leaves against a root, a dark wet patch or a mud splash. Call of Duty uses top-down projected decals, decals along splines for roads, and volume decals, and renders them into its virtual texture ([Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf), Stated). Far Cry 4 baked decals into a virtual texture at 10 texels per cm ([GDC Vault abstract](https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in), Stated). Bevy has `ForwardDecal`, which needs a depth prepass, and `ClusteredDecal`, which needs bindless textures ([Bevy decal example](https://bevy.org/examples/3d-rendering/decal/), [ClusteredDecal docs](https://docs.rs/bevy/latest/bevy/light/struct.ClusteredDecal.html), Stated).

**How it would look on the trail.** Decals break up the tiling and put variation where it makes sense, but they are flat. They add colour and normal, never a shape (Inferred).

**What it needs.** Decal pictures with alpha and normals. Placement from the same flora fields as the pieces.

**Cost.** One fragment pass over the pixels each decal covers. No source gives a figure per decal (Inferred).

**wgpu.** Plain shading. Whether `ClusteredDecal`'s bindless textures work in kjk on Metal was not checked.

### G7. The floor shaded like the plants past the fade (step 5 of the grass plan)

**What it is.** Step 5 of the grass plan shades the floor under the grass with the grass's colour, normals and lighting beyond the fade distance. A Unity copy of Ghost of Tsushima's grass "blend[s] the color of distant terrain to match the top color of the grass" to fake the same density at a distance ([cainrademan/Unity-Grass](https://github.com/cainrademan/Unity-Grass), Stated, not clearly attributed to Sucker Punch). Ghost of Tsushima itself draws an artist texture far out instead of grass ([Wohllaib, GDC 2021 talk](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), 19:23, Stated).

**How far it carries toward the camera.** This answers the handover conversation's question (Inferred, from G1 to G4).
- Past 15 to 30 m, a litter and moss floor with the right average colour and roughness carries the look by itself. Leaves and twigs are a few pixels wide there.
- From 8 to 15 m, a height-blended litter floor with parallax carries the ground between the larger pieces. The small pieces can thin out.
- From 2 to 8 m, the floor carries only the ground between pieces. At this range the camera sees leaves curl, twigs cross and stones stand up, and a flat material keeps a flat outline ([Bevy StandardMaterial docs](https://docs.rs/bevy/latest/bevy/pbr/struct.StandardMaterial.html), Stated for the outline).

So step 5 stays right for the far ground. Near the camera it needs G1 and G3 together. If the litter pieces share the floor's leaf atlas, as G4 suggests, the floor already looks like the same leaves when the pieces thin out, and the same logic holds at every distance (Inferred).

### Which games lean on which

| Game | What does most of the floor's work | Source |
|---|---|---|
| Call of Duty, from Black Ops Cold War on | The floor material, with layers blended by painted maps, decals in a virtual texture, and tiling hidden. Grass is tinted from the floor, and rocks blend with skirts. | [Etienne 2023](https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf) |
| Far Cry 4 | The floor material, in a virtual texture at 10 texels per cm with decals baked in. | [GDC Vault](https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in) |
| Battlefield 3 and Bad Company | Both. A splatted floor plus small pieces from the same masks. | [Andersson 2007](https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf), [Widmark 2012](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf) |
| Star Wars Battlefront (2015) | Both. Scanned floors and scanned scatter of leaves, twigs, clover, ferns and logs. | [Hamilton and Brown 2016](https://www.slideshare.net/slideshow/photogrammetry-and-star-wars-battlefront/60185500) |
| Horizon Zero Dawn and its remaster | Scattered pieces, from over 500 asset types. The remaster swapped some parallax floors for geometry. | [van Muijden 2017](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf), [PlayStation Blog](https://blog.playstation.com/2024/10/17/horizon-zero-dawn-remastered-a-deep-dive-into-its-enhancements/) |
| Ghost of Tsushima and Ghost of Yōtei | Scattered pieces. Grass made blade by blade in compute, whose budget Yōtei doubled. | [GDC Vault](https://gdcvault.com/play/1027214/Advanced-Graphics-Summit-Procedural-Grass), [PlayStation Blog](https://blog.playstation.com/?p=411201) |
| Witcher 4 demo | Scattered pieces as real geometry, through Nanite Foliage. | [Unreal Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage) |

No first-party talk on a forest floor of leaf litter in a jungle game was found. These open-world games mostly grow grass (Stated as absent).

### Comparison for ground cover

| Technique | Look on the canyon path | Art | Engine work | GPU cost from sources | Metal and Vulkan |
|---|---|---|---|---|---|
| Today: carpet cards and side cards | Flat paper shapes on bare soil | Exists | None | Low | Yes |
| G1. Layered floor material | Soil with litter and moss in the right places, flat from the side | 4 to 6 CC0 materials | Remaster floor material with masks from the flora fields | Moderate pixel cost (no modern figure) | Yes |
| G2. Parallax on the floor | Litter that stacks and catches light, flat outline | Height maps (in the CC0 textures) | Exists in kjk, needs depth written | Grows with steps × pixels (no figure) | Yes |
| G3. Small 3D pieces | Curled leaves, twigs, roots and pebbles with real shapes | 15 to 30 small pieces, some CC0 | A mesh-placing layer kind, one draw per piece type | Battlefield 3: 1 to 4 ms on PS3 | Yes |
| G4. Floor colour and normal on pieces | The pieces belong to the soil | Shared leaf atlas | Sample the room texture under each piece | One fetch per vertex or pixel | Yes |
| G5. Skirts | Roots and stones grow out of the mud | None | Height and colour blend near the base | No figure | Yes |
| G6. Decals | Variation and drifts, flat | Decal pictures | Decal pass or Bevy decals | Per covered pixel (no figure) | Forward decals yes; clustered not checked on Metal |
| G7. Floor shaded like plants far away | No line where plants end | None | Step 5 of the grass plan | Very low | Yes |

### Candidates for the test spot

These are the combinations to render on the canyon path. Each is a full look, because the techniques work in pairs.

- **Ground A. Floor material only.** G1 with G2, and today's flora on top. It shows how far the floor redo goes by itself.
- **Ground B. Floor material with 3D litter.** G1 and G2, plus G3 with G4 and G5: leaves, twigs, roots and pebbles as meshes from the floor's masks, sharing its leaf atlas.
- **Ground C. Today's floor with 3D litter.** G3 with G4 on the existing KOTOR floor texture, no new material. It shows how much the pieces do alone.

## 2. The short layer, up to the hip

Ferns, broad leaves, bushes, tall grass and reeds.

### S1. Crossed cards, today's shape

**What it is.** Three curved cards through one point, cut from a rendered picture of the plant. Crysis drew leaves with alpha test and grass with alpha blending ([Sousa, GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch16.html), Stated). Horizon Zero Dawn used cross planes only for its far LODs 4 and 5 ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), low confidence).

**How it looks on the trail.** Good for grass seen from the side. Weak for ferns and broad leaves seen from above, because the camera sees the cards' edges and each fern collapses into a star of thin lines. A wet highlight slides across each card as one flat surface, which gives the trick away (Inferred).

**Improvements within cards.** Horizon tilted its grass cards away from a rising camera, "to try to avoid having the grass look like cards" ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), 19:27, Stated). SpeedTree adds a horizontal billboard that fades in as the camera rises ([SpeedTree runtime LOD docs](https://docs.unity.com/en-us/speedtree-runtime-sdk/10/level-of-detail), Stated). A fern could get a fourth card lying flat, showing the fern's rosette from above, faded in by the camera's pitch (Inferred).

**Cost.** Few triangles and a lot of alpha overdraw (see section 6).

### S2. Real plant meshes with leaves cut to their outline

**What it is.** The plant keeps its real stems. Each leaf or frond is a small mesh whose outline follows the leaf's alpha closely. SpeedTree's Cutout Editor builds such meshes from the opacity map "with little empty space around the material", and the leaf can then be folded, curled and twisted ([SpeedTree cutout editor](https://docs.unity.com/en-us/speedtree-modeler/10/cutout-editor), [SpeedTree meshes](https://docs.unity.com/en-us/speedtree-modeler/10/meshes), Stated). Horizon Zero Dawn built its plants in SpeedTree and refined them in Maya ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), low confidence). Alan Wake 2's forest is "layers and layers of bushes, ferns, and bigger trees", all high-poly and skinned with bones ([Remedy, GDC 2024 skinning slides](https://presentations.remedy.fi/large-scale-gpu-based-skinning-for-vegetation-in-alan.ppsx), Stated).

**kjk's own models are of this kind.** The Poly Haven files in `~/perso/kjk-support/dxun-grass/polyhaven` were measured for this note. Each holds several variants of one plant, with one alpha-masked, double-sided material and colour, normal, roughness and ambient occlusion maps.

| Model | Variants | Triangles per variant | Largest variant (width × height) |
|---|---|---|---|
| `fern_02` | 4 | 784, 816, 2,248 and 2,384 | 0.99 × 0.43 m |
| `calathea_orbifolia_01` | 5 | 1,802 to 5,904 | 0.60 × 0.42 m |
| `anthurium_botany_01` | 6 | 7,664 to 15,808 | 0.90 × 0.50 m |
| `shrub_02` | 4 | 5,188 to 9,234 | 2.18 × 1.17 m |
| `shrub_03` | 4 | 1,790 to 2,385 | 0.20 × 0.40 m |
| `nettle_plant` | 6 | about 5,200 on average | not measured |
| `grass_medium_01` | 17 | about 1,450 on average | not measured |
| `moss_01` | 12 | about 17 on average | not measured |

The first five rows are per variant, measured by a sub-agent. The last three are each file's total divided by its number of meshes, measured for this note.

**The rejected clumps.** The test of 2026-12-12 rejected modelled clumps of about 180 triangles because each clump was narrow and covered the least ground at the same density. It did not find that they looked worse. A real fern is wider than it is tall: `fern_02`'s variants are 0.55 to 0.99 m wide and 0.21 to 0.43 m tall, and they cost 4 to 13 times the clump's triangles (measured). The clumps were too small, not the wrong approach (Inferred). The next test would put one `fern_02` variant against today's three-card fern on the same footprint (Inferred).

**How it would look on the trail.** From above, each frond and each broad leaf shows its top surface, its bend and its midrib. The rain's highlight follows the real curve of each leaf. Alpha cuts only the fringe of the leaflets, and in a dark scene its shimmer shows less than in daylight (Inferred).

**What it needs.**
- Art. The models exist. Each needs a reduced LOD 1, and the sheet's recolours (pastel blue ferns, lilac bushes) become material tints.
- Engine. Draws of real meshes per kind. kjk's vertex-pulling tuft path can hold any shape, but padding every shape in a patch to the largest one rules out mixing a 2,000-triangle fern with grass in one patch. Each kind, or each size class, would get its own patch or its own instanced draw (Inferred, from [crates/game/src/grass_blades.rs:430](../../crates/game/src/grass_blades.rs)). The materials need the Poly Haven normal maps, which today's sheet bakes away.
- Data. The flora file would name a model per kind instead of a cell, with a LOD distance.

**Cost.** Alan Wake 2's forest held about 200 million triangles before culling and about 10.6 million after, with "lots of alpha test", on Xbox Series X. GPU culling took the shadow maps from 25.6 ms to 2.13 ms and the G-buffer from 10.19 ms to 2.56 ms ([Remedy, Digital Dragons 2024 slides](https://presentations.remedy.fi/gpu-driven-rendering-with-mesh-shaders-in-alan-wake-2-dd2024.ppsx), Stated). For scale, 2,000 ferns of 2,000 triangles each would be 4 million triangles before culling (Inferred). With LOD 1 at a third of the triangles past 10 m, the near count falls a lot (Inferred).

**wgpu.** Instanced indexed draws with alpha test, on Metal and Vulkan.

### S3. Fully modelled leaves with no alpha

**What it is.** Every leaf is opaque triangles. Epic says masked materials are "fairly expensive compared to Opaque ones", that "masked-out pixels cost nearly as much as drawn pixels", and that "geometry foliage has shown to be faster with Nanite than card approaches ... It also looks better" ([Epic, Working with Nanite-enabled content](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content), Stated). Unreal 5.7's Nanite Foliage builds plants from reused part meshes ("assemblies"), drives wind with bones, and turns far clusters into voxels ([Unreal Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated). Its newer page also advises against modelling every leaf as unique triangles, because it simplifies poorly and costs disk space. Assemblies are its answer (same page, Stated).

**How it would look on the trail.** For big leaves such as calathea, anthurium, elephant ears and monstera, a leaf is a few hundred triangles with no alpha and no overdraw, with a true outline and true normals. For feathery fern fronds, full modelling costs many triangles per frond, and the cut-out version looks nearly the same at third-person distances (Inferred).

**What it needs.** Big-leaf plants modelled in Blender with real leaf outlines and midrib folds. For calathea and anthurium, the Poly Haven leaves could be cut to their alpha outline in Blender, which turns S2 into S3 for those plants (Inferred). On kjk's GPUs, without a software rasteriser, very small triangles are expensive, so the LODs must drop leaves (Inferred).

**Cost.** Epic gives no millisecond figure for opaque foliage against cards. On AMD's GCN a triangle covering 1 pixel runs the rasteriser at 6.25% efficiency ([Wihlidal, GDC 2016](https://www.slideshare.net/gwihlidal/optimizing-the-graphics-pipeline-with-compute-gdc-2016), slide 51, Stated). That is why far LODs matter.

**wgpu.** Plain draws on both backends.

### S4. Blades made in code for tall grass and reeds

**What it is.** Ghost of Tsushima made each grass blade on the GPU, with its own shape and motion ([Wohllaib, GDC 2021](https://gdcvault.com/play/1027214/Advanced-Graphics-Summit-Procedural-Grass), Stated). Its grass considered just over 1 million blades and drew about 83,000 in about 2.5 ms, on PS4 by inference ([Wohllaib talk](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), Stated). AMD's mesh shader sample makes patches of up to 32 blades of 8 vertices each, and drops from 32 to 2 blades with distance while the remaining blades widen ([AMD GPUOpen](https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/), Stated, no timings). kjk's option D of 2026-12-12 was already this, with 14 blades per tuft.

**How it would look on the trail.** For tall grass along the path, single blades with real width and lean read as grass from every angle, including from above. Reeds are long and narrow, so a few triangles per reed with no alpha are enough (Inferred). The strips of tall grass in `5-402-jungle-trail.png` would lose their straight-edged sheet look (Inferred).

**What it needs.** Nothing new. Option D exists. It needs colour from the area's art and a denser count than option D's test.

**Cost.** The figures above. Blades are opaque, so they cost triangles and not overdraw.

**wgpu.** Already built in kjk without mesh shaders. A mesh shader version is possible on Ultra.

### S5. Bushes as branches with leaf clusters

**What it is.** A bush is real branches with cut-out leaf clusters or single leaves. SpeedTree can build a bush only from cut-out meshes placed with anchors, with three mesh levels per asset ([SpeedTree meshes](https://docs.unity.com/en-us/speedtree-modeler/10/meshes), Stated). At mid range, artists copy normals from a soft hull round the bush so it shades as one round volume ([polycount thread](https://polycount.com/discussion/72325/tree-making-fast-technique/p2), Stated by forum and tool sources). Horizon Zero Dawn used such normals on some assets and called it "a highly artistic choice" ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), 30:22, Stated).

**How it would look on the trail.** The lilac bushes and the leafy weed would get depth and inner shadow. Hull normals help a bush at 15 m read as round. They are wrong for a fern or a big leaf near the camera, which must shade leaf by leaf (Inferred).

**What it needs.** `shrub_02`, `shrub_03` and `nettle_plant` exist. Hull normals are a Blender step.

**wgpu.** Plain draws.

### How shipped games split geometry from alpha, by kind

Toni Macaroni draws trees and bushes "fully triangles or voxels" and alpha-tests only "the grass and smaller ground cover" (grass note, Stated). Primary sources rarely break this down by species, so most of this table is Inferred.

| Kind | What current games do | Evidence |
|---|---|---|
| Ferns | Real stems, each frond a cut-out mesh with alpha for the leaflets. Fully modelled in Unreal 5.7. | Poly Haven measured. Alan Wake 2 lists ferns among its skinned meshes (Stated). The split is Inferred. |
| Broad leaves | Fully modelled leaves with real bends. Alpha only for torn or lobed edges. | Poly Haven measured. The practice is Inferred. |
| Bushes | Branches with cut-out leaf clusters. Hull normals at mid range. Impostors far away. | SpeedTree, Horizon, Epic (Stated). |
| Tall grass | Alpha cards, or blades made in code. | Ghost of Tsushima, Crysis, Toni (Stated). |
| Reeds | Thin strips with no alpha. | Inferred. |
| Dead leaves on the ground | Floor material and decals, plus small leaf meshes. | Section 1. |

### Comparison for the short layer

| Technique | Look from the third-person camera | Art | Engine work | GPU cost from sources | Metal and Vulkan |
|---|---|---|---|---|---|
| S1. Crossed cards (today) | Grass good, ferns and leaves flat from above | Exists | None | Low triangles, high overdraw | Yes |
| S1 with a flat top card | Ferns show a rosette from above, still flat close up | One top view per kind | A fourth card faded by camera pitch | As S1 | Yes |
| S2. Real meshes, leaves cut to outline | Fronds and leaves with true tops, bends and highlights | Poly Haven models exist, need LODs | Draws per kind, normal maps | Alan Wake 2: 10.6 M triangles after culling on Series X | Yes |
| S3. Fully modelled big leaves | Best for big leaves, no shimmer | Blender work per plant | As S2, without alpha | No figure; tiny triangles cost | Yes |
| S4. Blades in code | Tall grass and reeds read from all sides | None | Exists as option D | Tsushima: 83,000 blades in 2.5 ms | Yes |
| S5. Branches with leaf clusters | Round, deep bushes | Models exist | As S2, plus hull normals | As S2 | Yes |

### Candidates for the test spot

- **Short A. Cards with a top view.** Today's cards for every kind, plus a flat top card for ferns and broad leaves, faded in as the camera looks down.
- **Short B. Real meshes for ferns and broad leaves.** `fern_02`, `calathea_orbifolia_01` and `anthurium_botany_01` drawn as meshes, with today's cards for grass and flowers.
- **Short C. Real meshes plus blades.** Short B, with tall grass and reeds as blades made in code (option D) in their strips along the path.

## 3. The mid layer, from hip to head

Tree ferns, monstera, elephant-ear leaves (colocasia and alocasia), chest-high grass and shrubs.

### What changes at this size

At head height the camera passes close to these plants, and `7-camera-fade.png` shows what a card does there: each leaf becomes a large, blurred flat picture. A real leaf at 1.5 m from the camera covers hundreds of pixels, so its outline, its fold and its veins must hold up (Inferred).

### M1. Real meshes with cut-out fronds (tree ferns)

**What it is.** A trunk mesh with a crown of long frond meshes, each built as in S2 at a larger size. Alan Wake 2 skins such plants with bones for wind ([Remedy skinning slides](https://presentations.remedy.fi/large-scale-gpu-based-skinning-for-vegetation-in-alan.ppsx), Stated). No source specific to tree ferns was found.

**How it would look on the trail.** Fronds arching over the path, seen from below and the side, with light through them. Their wind would matter, because large fronds that sway as one card look stiff (Inferred).

**What it needs.** No CC0 tree fern was found on Poly Haven. The nature models listed there include `pachira_aquatica_01`, already in the test bed, saplings and trees, but no tree fern, monstera or colocasia ([Poly Haven API](https://api.polyhaven.com/assets?type=models&categories=nature), Stated). A tree fern can be built in Blender from a trunk and scaled `fern_02` fronds (Inferred).

### M2. Fully modelled big leaves (monstera and elephant ears)

**What it is.** S3 at a larger size. A big leaf needs real curvature and a real midrib fold, which a card cannot fake. Monstera's holes can be real holes or alpha (Inferred, no studio source specific to these species).

**How it would look on the trail.** Leaves the size of a torso along the path, each with its own shading and wet highlight. No alpha shimmer at all, which helps under TAA and DLSS (Inferred).

**What it needs.** Blender modelling. Each plant is a stem and 5 to 12 leaves of a few hundred triangles each, so a plant would be 2,000 to 5,000 triangles (Inferred).

### M3. Chest-high grass

Blades made in code (S4) at a larger size, or real grass clumps such as `grass_medium_01` scaled up. The Simulatte reference shows strips of dense tall grass along open stretches (grass note, Stated).

### M4. Cards at head height (today's stand-ins)

The stand-ins in `7-camera-fade.png` are this. They are kept in the table as the baseline.

### Comparison for the mid layer

| Technique | Look | Art | Engine work | Cost | Metal and Vulkan |
|---|---|---|---|---|---|
| M4. Cards (stand-ins) | Large blurred flat leaves up close | Exists | None | Low triangles, very high overdraw at this size | Yes |
| M1. Trunk and cut-out fronds | Real tree ferns over the path | Blender, from `fern_02` fronds | As S2, plus wind on long fronds | As S2 | Yes |
| M2. Fully modelled big leaves | Real monstera and elephant ears, no shimmer | Blender, 2,000 to 5,000 triangles per plant | As S2 | As S2 | Yes |
| M3. Chest-high blades or clumps | Dense strips of tall grass | None, or `grass_medium_01` | Exists | As S4 | Yes |

### Candidates for the test spot

- **Mid A. Cards from new renders.** Today's head-high stand-ins, re-rendered from new Blender plants, as the baseline.
- **Mid B. Real meshes.** A tree fern and an elephant ear modelled in Blender, drawn as meshes, with M3 blades for the grass.
- **Mid C. Real meshes with bone wind.** Mid B, with the fronds and leaves swaying on a few bones each (section 6).

## 4. Far versions

This section covers what each plant turns into at a distance, and how the switch is hidden.

### How big plants are on screen

With a 60° vertical field of view at 1080p, a 2 m tree fern covers about 31 pixels at 60 m and about 62 pixels at 30 m. A 0.8 m fern covers about 25 pixels at 30 m (Inferred, arithmetic: the screen's height at distance d is about 1.15 d metres). KOTOR areas rarely show plants beyond 50 to 100 m (grass note). So kjk's far forms must hold up at 25 to 100 pixels, seen from above.

### F1. One card facing the camera (today)

A single picture turns with the camera, so the plant seems to spin in place as the camera circles it. From a high camera, a card that faces the camera fully shows a side view of the plant from above, which is wrong for a fern (Inferred). Unreal's billboard set uses 8 side views and 1 top view, each on its own card, for 72 triangles. It has more masked overdraw than a single impostor card of 8 triangles ([Epic Impostor Baker docs](https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine), Stated).

### F2. Hemi-octahedral impostors

**What it is.** The plant is rendered offline from many directions over the upper half of a sphere, packed into one atlas. At runtime one card faces the camera, and the shader blends the three stored views closest to the camera's direction ([Epic Impostor Baker docs](https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine), [Amplify Impostors manual](https://wiki.amplify.pt/index.php?title=Unity_Products:Amplify_Impostors/Manual), Stated). Fortnite uses upper-hemisphere impostors for all trees when Nanite is off, with 12 × 12 frames in 2048 atlases (Epic, Stated). Most impostors need only colour and normal, with depth in a spare channel (Epic, Stated). The baked normals let the impostor take the same live light and shadows as the mesh (Amplify, Stated).

**How it would look.** From kjk's high camera, a hemi-octahedral impostor shows real top-down views, so a far fern shows its rosette (Inferred). Up close the blended views ghost, and Amplify says impostors "are not a substitute for real meshes" (Stated). Impostors cannot sway, and shadows from them look odd because blended frames do not suit a hard shadow test (Amplify, Stated).

**What it needs.** An offline bake per species of colour with alpha, normal with depth, and ambient occlusion with thickness. 8 × 8 to 12 × 12 frames in a 1024 atlas come to about 2.7 MiB per species in BC7 (Inferred, arithmetic). A texture array lets one draw cover every species (Inferred).

**Cost.** Epic says impostors render faster overall than the 8-card set, though their pixel shader costs more. Amplify says texture bandwidth is usually the bottleneck. No source gives GPU timings (Stated).

**wgpu.** Plain shading and texture arrays on both backends.

### F3. Billboard clouds

**What it is.** A small set of textured planes chosen to lie close to the model's faces. One model of 5,138 polygons became 32 planes ([Décoret et al. 2003](https://my.eng.utah.edu/~cs5610/handouts/billboard-clouds.pdf), Stated). The method is limited by fill rate and suits objects that are small on screen (same, Stated). Lacewell and others adapted it to tree foliage with a smooth LOD switch ([dblp](https://dblp.org/rec/journals/jgtools/LacewellEST06.html), Stated from the abstract).

**How it would look.** For a tree fern or a big-leaf plant, 10 to 30 planes keep real depth and a top, so they hold up better from a high camera than one card (Inferred). KOTOR's own plant meshes are already crossed alpha planes, so this is close to the original game's art (Inferred).

**What it needs.** An offline tool to choose the planes, which kjk would write. None exists for Bevy (Inferred).

### F4. Mesh LODs that keep their area

**What it is.** One or two simplified copies of the real mesh. Leaves are separate pieces, so plain simplification deletes whole leaves and the plant thins out. meshoptimizer's `clusterlod.h` has a `simplify_dilate_borders` option, "most useful for foliage", which pushes open borders outward by the lost area ([clusterlod.h](https://github.com/zeux/meshoptimizer/blob/master/demo/clusterlod.h), Stated). Nanite's "Preserve Area" does the same ([Epic](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content), Stated). SpeedTree instead makes far LODs from fewer, larger leaf cards, shrinking some and growing others ([SpeedTree runtime LOD docs](https://docs.unity.com/en-us/speedtree-runtime-sdk/10/level-of-detail), Stated). Alan Wake 2 shipped discrete LODs made with Simplygon, and Remedy admits "there are cases when they pop" ([Remedy REAC 2024](https://enginearchitecture.org/downloads/REAC_2024_Remedy.pdf), Stated).

**How it would look.** The real plant at all distances, thinner but not see-through. With alpha mips that keep their coverage (section 6), far ferns do not dissolve (Inferred).

**What it needs.** An offline step with meshoptimizer, which kjk can call from Rust. Plain draws.

### F5. Voxels and cluster LOD

Unreal 5.7 turns far clusters into bricks of 4 × 4 × 4 voxels near pixel size, each with a distribution of normals, when voxels give a lower error ([Unreal Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated). Toni Macaroni's engine draws far plants as voxels too (grass note). Bevy's meshlet renderer needs 64-bit texture atomics and runs on Vulkan and Metal only (rock note). At 25 to 100 pixels per plant, near-pixel voxels would be much smaller than the plant, so the plant would still need its triangles. These systems pay off for forests kilometres wide (Inferred). They are listed for completeness, not as a candidate.

### Hiding the switch

- **Bevy's dither.** Bevy's `VisibilityRange` discards pixels with a fixed 4 × 4 pattern in screen space, with complementary patterns for the outgoing and incoming LOD. The pattern does not change over time (bevy_pbr 0.20.1, `mesh_functions.wesl` and `pbr_functions.wesl`, Stated). A plant that stays in the band shows a checkerboard. SpeedTree names that artifact ([SpeedTree for Unity](https://speedtree.com/unity), Stated).
- **A dither that changes each frame.** A blue-noise pattern shifted every frame lets TAA average the fade into a blend (Inferred). zeux says cluster LOD switches stay under one pixel and are hidden by TAA ([zeux 2025](https://zeux.io/2025/09/30/billions-of-triangles-in-minutes/), Stated). kjk's grass already uses a dither that changes every frame on the Ultra path.
- **A fade over time.** Unity's cross-fade runs over a time once the switch distance is crossed, 0.5 s by default ([Unity LODGroup docs](https://docs.unity.com/en-us/engine/current/script-reference/unityengine/lodgroup/crossfadeanimationduration), Stated). No plant then rests half-faded (Inferred).
- **Morphs.** SpeedTree moves each vertex toward a stored LOD position (SpeedTree docs, Stated). Ghost of Tsushima morphs grass blades toward their low LOD shape and removes three of every four blades before the switch ([Wohllaib talk](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), 8:40, Stated).
- **Matching the shading.** Ghost of Tsushima blends each blade's normal toward its clump's normal and lowers gloss with distance, which stopped glittering highlights in the rain (same talk, 14:17, Stated). Horizon Zero Dawn scales wind down to zero by the last LOD, so the change from a moving to a still mesh does not show ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), 19:58, Stated). Horizon also picks each plant's shadow LOD by shadow cascade, not by camera distance, so shadow LODs never pop (same talk, 43:54, Stated).
- **Alpha to coverage** needs MSAA, which kjk's TAA and DLSS path does not use (Inferred).

### Comparison for far versions

| Technique | Look from a high camera at 30 to 60 m | Art and bake | Engine work | Cost | Metal and Vulkan |
|---|---|---|---|---|---|
| F1. One card (today) | Spins with the camera, side view from above | Exists | None | Low | Yes |
| F1 with a top card | Rosette from above, still spins | One top view | A second card faded by pitch | Low | Yes |
| F2. Hemi-octahedral impostor | Correct views from above, no sway | Bake per species, about 2.7 MiB | Impostor shader, texture array | Bandwidth bound, no timing | Yes |
| F3. Billboard cloud | Real depth and a top | Offline plane fitting tool | Plain cards | Fill bound | Yes |
| F4. Mesh LODs with area kept | The real plant, thinner | meshoptimizer step | Draws per LOD | Triangles, no figure | Yes |
| F5. Voxels, cluster LOD | Built for kilometres | Large build | Very large | Not needed here | Partly |

### Candidates for the test spot

- **Far A. Mesh LODs all the way.** F4 to the end of the view, with no flat card.
- **Far B. Mesh LODs, then impostors.** F4 to about 30 m, then F2, with a dither that changes each frame and a timed fade.
- **Far C. Mesh LODs, then cards with a top view.** F4 to about 30 m, then today's card plus a flat top card.

Each far candidate is judged with the same near plants, and with wind fading to zero before the switch.

## 5. What holds across every kind

### Alpha against geometry

- A pixel shader always runs on 2 × 2 quads. A small triangle that writes 4 pixels can cost the work of 16 ([McLaren, GDC 2022 deck](https://d3d3g8mu99pzk9.cloudfront.net/JamesMcLaren/AdventuresWithDeferred_McLaren_James.pptx), slides 11 to 14, Stated). Hable estimates the pixel shader runs about once per pixel for large triangles, twice for 10-pixel triangles and four times for 1-pixel triangles ([Filmic Worlds](http://filmicworlds.com/blog/visibility-buffer-rendering-with-material-graphs/), Stated).
- Horizon Forbidden West says "Most of our plants are made up of alpha tested geometry, and there can be very large amount of overdraw" (McLaren, slide 6, Stated).
- **Inferred.** The sources agree on a pattern. Geometry wins near the camera, while its triangles stay several pixels wide. Cards or voxels win far away, where real leaves would become triangles smaller than a pixel.

### Cutting cards tight

Persson found that shrinking a sprite's quad to its bounding box alone saved over 30% of fill, and that a fitted polygon of up to about 8 vertices does better, with little gain past 8 ([Persson, Graphics Gems for Games](https://www.humus.name/Articles/Persson_GraphicsGemsForGames.pdf), Stated). The same holds for leaf cards (Inferred). Today's flora cards are rectangles over cells that are partly empty. Fitting each card's outline to its cell's alpha with 6 to 8 vertices would cut the transparent area of every card in the sheet, without changing the look (Inferred). This applies to every card candidate above.

### Alpha only in the prepass

Horizon Zero Dawn ran the alpha test in a depth prepass, then drew the plants again with the full shader, without alpha test, under a depth EQUAL test (McLaren, slide 9, Stated). Guerrilla lists three costs of this. Every vertex is transformed twice, the GPU often sits half idle in the second pass, and quad overdraw remains (slide 10, Stated). kjk's Ultra grass already runs the alpha test in the prepass, but its main pass samples the alpha and discards again ([crates/game/src/grass.wesl:1049](../../crates/game/src/grass.wesl)). If the main pass's depth test is EQUAL, the second discard could go (Inferred, not checked against the pipeline's depth state).

### Alpha that holds up at a distance

- **Coverage-preserving mips.** Each mip level of an alpha-tested texture usually covers less, so plants grow see-through with distance. Castaño's fix scales each mip's alpha so it keeps the same share of texels above the threshold ([Castaño](https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/), Stated). Horizon Zero Dawn built such mips offline and saved almost 2% of its shadow pass and about 1% of its prepass ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), 24:10, Stated). It costs nothing at runtime.
- **Hashed alpha.** The fixed 0.5 threshold becomes a stable hash of the object-space position, scaled so the noise stays about one pixel wide. On a GTX 1080 at 1080p, a 3-million-triangle foliage scene cost 2.52 ms with a plain alpha test and 2.86 ms with hashed alpha ([Wyman and McGuire 2017](https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf), Stated). With TAA, noise slightly below a pixel is averaged away (same, Stated). kjk's grass dither already does a version of this.

### GPU culling and LOD

- Remedy's culling table for Alan Wake 2 on Xbox Series X runs from 49.9 million triangles and 6.64 ms in the depth prepass with no culling, to 7.3 million and 2.56 ms with frustum and two-phase occlusion culling ([Remedy slides](https://presentations.remedy.fi/gpu-driven-rendering-with-mesh-shaders-in-alan-wake-2-dd2024.ppsx), slide 53, Stated). Occlusion culling was the largest single gain after frustum culling in a forest (Stated).
- RedLynx drew 250,000 moving objects with "only two DrawInstancedIndirect calls" and no multi-draw indirect, in 2.3 ms on Xbox One ([Haar and Aaltonen, SIGGRAPH 2015](https://advances.realtimerendering.com/s2015/aaltonenhaar_siggraph2015_combined_final_footer_220dpi.pdf), slides 53 and 54, Stated). That is the pattern that works on Metal through wgpu.
- **Inferred.** For KOTOR's scale, with tens of plant kinds and not thousands, one indirect draw per kind and LOD, with the instance count written by a compute cull, is enough on both backends. Bevy 0.16 and later has GPU instance culling and two-phase occlusion culling of its own, which kjk's plant draws might use. That was not checked against kjk's branch.

### Mesh shaders

On an RTX 4090, mesh shaders took Alan Wake 2's depth prepass from 1.3 to 0.7 ms, its G-buffer from 1.0 to 0.8 ms and its shadow maps from 1.8 to 1.2 ms (Remedy slides, slide 50, Stated). Culling single triangles in the mesh shader made things slower on NVIDIA, and Remedy turned it off on PC (slide 51, Stated). **Inferred.** Mesh shaders are a later fast path for kjk, with a second MSL copy for the Mac, as the grass note says.

### Visibility buffers

- Horizon Forbidden West built its visibility buffer "primarily to accelerate our foliage". It writes one 32-bit ID per pixel and shades plants in compute during the shadow pass. In a forest scene this saved about 1.4 ms on PS5 at 4K and almost 2.5 ms on a base PS4. Pixel shading waves fell to 40% of the old count in the forest and 25% in tall grass (McLaren, slides 2, 97 and 101, Stated).
- Nixxes did not carry the system to the PC port ([Digital Foundry interview, quoted](https://m.neogaf.com/threads/digital-foundry-the-big-horizon-forbidden-west-pc-tech-interview-with-nixxes-and-guerrilla-games.1668764/), Stated).
- Hable's crossover on an RTX 3070 is near 8 to 10 pixels per triangle. Below that the visibility buffer wins, and with large triangles it loses ([Filmic Worlds](http://filmicworlds.com/blog/visibility-buffer-rendering-with-material-graphs/), Stated).
- **Inferred.** A foliage-only visibility buffer in kjk needs only compute, storage textures and indirect dispatch, so it works on both backends. It is a large change in a forward engine, and it should be measured against the prepass and EQUAL method first.

### Wind

- **Crysis.** Main bending moves the whole plant with the wind. Detail bending moves leaves, from phases and stiffness painted into the vertex colours ([Sousa, GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch16.html), Stated).
- **SpeedTree.** Shared motion is slower than branch motion, and branch motion slower than leaf motion ([SpeedTree games wind](https://docs.unity.com/en-us/speedtree-modeler/10/wind-games), Stated).
- **Unreal Pivot Painter 2** bakes each part's pivot and parent into textures, for up to 4 levels ([Epic](https://dev.epicgames.com/documentation/unreal-engine/pivot-painter-tool-2.0-in-unreal-engine), Stated).
- **Ghost of Tsushima.** A main wind with noise in its strength, plus local "vorticles" that carry a position, a radius and a wind vector. A single array scan works "even up to hundreds of vorticles". Grass and foliage also take local disturbances such as footsteps ([Game Developer report](https://gamedeveloper.com/design/using-vorticles-to-simulate-wind-in-i-ghost-of-tsushima-i-), Stated).
- **Bones animated in compute.** Alan Wake 2 rigs every plant with bones and animates them in compute, then skins them once into a buffer that every pass reads. One area on PS5 held 4,700 meshes, 6.9 million vertices and 270,000 bones, for about 1.45 ms ([Remedy skinning slides](https://presentations.remedy.fi/large-scale-gpu-based-skinning-for-vegetation-in-alan.ppsx), slides 50 to 53, Stated). Unreal 5.7 moved foliage wind to bones too, at about 0.1 ms per 100,000 bones ([Unreal Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated).
- **Inferred, for kjk.** Crysis-style weights baked into the meshes at import are the cheap first step, and they work for every candidate above. Bones in compute are the step after, and they matter most for the mid layer's long fronds. A pre-skinned buffer would also give ray-traced shadows that move with the plants. Local wind sources in the Tsushima style would let the main character push plants aside, which nothing in kjk does today.

### Light through leaves and wet leaves

- Crysis shades the back of a leaf with a wrapped diffuse term times a painted map ([GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch16.html), Stated). Frostbite's term adds 13 to 15 instructions and uses a thickness map baked as ambient occlusion on the inverted normals ([Barré-Brisebois and Bouchard, GDC 2011](https://www.sambuz.com/doc/hi-my-name-is-colin-barr-brisebois-and-i-m-a-rendering-pdf-document-748870), Stated).
- Lagarde's wet surfaces darken porous materials by up to a factor of 0.2 and raise gloss by half the wet level. Smooth surfaces do not darken ([Lagarde 2013](https://seblagarde.wordpress.com/2013/04/14/water-drop-3b-physically-based-wet-surfaces/), Stated). **Inferred.** Leaves are waxy, so a wet leaf mainly gains gloss, while dead leaves and soil also darken. Dxun is always raining, so this matters for every candidate with real normals.

### Ambient occlusion and contact shadows

- Crysis and Horizon Zero Dawn bake ambient occlusion into a vertex channel ([GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch16.html), Stated; Horizon low confidence).
- The Last of Us Part II pairs screen-space AO with cone tracing against the depth, for about 1.27 ms on a base PS4 at 1080p. It shadows indirect light between objects with capsules, and admits its probe occlusion "can't accurately represent high frequency environments like complex vegetation" ([Doghramachi, SIGGRAPH 2020](https://s3.amazonaws.com/nd.images/research/2020_siggraph/LightingTechTlou2.pptx), Stated).
- GTAO's thickness guess over-darkens thin objects such as grass. XeGTAO drops it, and says bent normals add about 25% to its cost ([XeGTAO](https://github.com/GameTechDev/XeGTAO), Stated).
- **Inferred, for kjk.** Real meshes can have AO baked per vertex at import by a Rust ray caster over the plant and a ground plane. The plants' contact shadows already exist on the Ultra path (grass note). Real meshes in the depth buffer give those shadows real shapes to march against, which crossed cards cannot.

### Light with and without a sun

- Ghost of Tsushima's probes store sky visibility, not light, and are relit at runtime from the sky. The updates cost under 0.2 ms on a base PS4 ([Patry, SIGGRAPH 2021](https://www.advances.realtimerendering.com/s2021/jpatry_advances2021.pdf), Stated).
- The Last of Us Part II is "mainly overcast". It pulls a main light direction and colour out of each pixel's probe light, so surfaces get a direction of light where there is no sun ([Doghramachi, SIGGRAPH 2020](https://s3.amazonaws.com/nd.images/research/2020_siggraph/LightingTechTlou2.pptx), Stated).
- **Inferred, for kjk.** 402dxn has no sun, and its plant shadows fall from straight above (grass note). A main light direction from the probes would give its plants a side to be lit from and a side to be dark. The grass note found that Dxun's probe light is grey, so this would add shape, not colour.

### Motion vectors

Wind-moved plants must write motion, or TAA and upscalers ghost them ([AMD FSR 2 Unreal notes](https://gpuopen.com/learn/fsr-2-1-unreal-engine-plugin-part2/), Stated). Horizon Forbidden West stores the previous frame's position next to the current one for this (McLaren, slide 65, Stated). kjk's grass already does this, and real meshes would need the same.

## 6. Grass, where the grass note was thin

The grass note has one main source, Toni Macaroni. These points from other games add to it.

- **Ghost of Tsushima's grass.** About 83,000 of just over 1 million blades drawn in about 2.5 ms. Two LODs with a morph between them, three of every four blades removed before the switch, normals blended toward the clump's normal and gloss lowered with distance. Far away, an artist texture replaces the grass, and the terrain is raised to the grass height in the shadow map ([Wohllaib talk](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), Stated).
- **Horizon Zero Dawn's grass.** Cards tilted away from a rising camera, 32 triangles per card group, a footprint of about 1.5 m, wind scaled to zero by the last LOD, and vertex animation and normal maps turned off far away ([Sanders, GDC 2018](https://www.youtube.com/watch?v=wavnKZNSYqU), Stated).
- **Wind and interaction.** The grass note found nothing on these. The wind section above covers them.
- **Tall grass along paths.** The straight-edged sheets in `5-402-jungle-trail.png` are what blades made in code (S4) or cards tilted with the camera (Horizon) answer.

## 7. Candidates for the test spot

The test spot is the 402dxn jungle trail and canyon path, from the cameras `jungle-trail`, `jungle-trail-eye` and the canyon path camera of `6-402-path.png`. Each row lists two or three candidates. None is ranked.

| Kind | Candidate A | Candidate B | Candidate C |
|---|---|---|---|
| Ground cover on soil | Ground A. New layered floor material with parallax, today's flora on top | Ground B. New floor plus 3D litter (leaves, twigs, roots, pebbles) sharing its leaf atlas, with skirts | Ground C. Today's floor plus 3D litter |
| Short layer | Short A. Today's cards plus a flat top card for ferns and broad leaves | Short B. Poly Haven ferns and broad leaves as real meshes | Short C. Short B plus tall grass and reeds as blades made in code |
| Mid layer | Mid A. Head-high cards from new Blender plants | Mid B. Tree fern and elephant ear as real meshes | Mid C. Mid B with bone wind |
| Far versions | Far A. Mesh LODs to the end of the view | Far B. Mesh LODs, then hemi-octahedral impostors | Far C. Mesh LODs, then cards with a top view |

Some work serves every candidate and could come first.

- Card outlines fitted to each cell's alpha, to cut overdraw.
- Coverage-preserving alpha mips for the sheet and the leaf textures.
- Wind weights baked into meshes at import.
- Floor colour and normal under every piece (G4).

## What this changes in the flora plan

- **The mid layer needs Blender work, not CC0 downloads.** Poly Haven has no tree fern, monstera or elephant ear. The flora plan said the mid layer needs real 3D models. Those models must be built.
- **Real meshes do not fit one patch with the grass.** Every shape in a patch is padded to the largest one. Real ferns and broad leaves need their own patches or draws per kind, or per size class, before they can join the short layer.
- **The short layer could use real meshes too, not only the mid layer.** The flora plan keeps the short layer as cards and saves real models for the mid layer. The sources and the pictures both point at ferns and broad leaves in the short layer as the plants that fail as cards. kjk already owns meshes for them.
- **The base layer needs a mesh kind.** Dead leaves, twigs, roots and pebbles that lie flat cannot be cards seen from above. The base layer would gain a kind that places small meshes, with the floor's colour at their base.
- **The floor redo and the base layer are one piece of work.** Shipped games place ground pieces from the same masks that texture the floor, and share textures between them. The floor's layers and the flora's base layer would read the same fields.
- **Step 5 holds for the far ground only.** Near the camera, the floor material carries only the ground between pieces.
- **The far version could stay a mesh.** At KOTOR's distances, mesh LODs with their area kept may reach the end of the view. The flat card is then a fallback.

## Sources

- Andersson, "Terrain Rendering in Frostbite Using Procedural Shader Splatting", SIGGRAPH 2007. https://www.advances.realtimerendering.com/s2007/Andersson-TerrainRendering(Siggraph07)-CourseNotes.pdf
- Widmark, "Terrain in Battlefield 3", GDC 2012. https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf
- Etienne, "Large Scale Terrain Rendering", Advances in Real-Time Rendering 2023. https://advances.realtimerendering.com/s2023/Etienne(ATVI)-Large%20Scale%20Terrain%20Rendering%20with%20notes%20(Advances%202023).pdf
- van Muijden, "GPU-Based Procedural Placement in Horizon Zero Dawn", GDC 2017. https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf
- Sanders, "Between Tech and Art: The Vegetation of Horizon Zero Dawn", GDC 2018. https://www.youtube.com/watch?v=wavnKZNSYqU
- Horizon Zero Dawn Remastered deep dive. https://blog.playstation.com/2024/10/17/horizon-zero-dawn-remastered-a-deep-dive-into-its-enhancements/
- McLaren, "Adventures with Deferred Texturing in Horizon Forbidden West", GDC 2022. https://d3d3g8mu99pzk9.cloudfront.net/JamesMcLaren/AdventuresWithDeferred_McLaren_James.pptx
- Hamilton and Brown, "Photogrammetry and Star Wars Battlefront", GDC 2016. https://www.slideshare.net/slideshow/photogrammetry-and-star-wars-battlefront/60185500
- Chen, "Adaptive Virtual Texture Rendering in Far Cry 4", GDC 2015. https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in
- Wohllaib, "Procedural Grass in Ghost of Tsushima", GDC 2021. https://gdcvault.com/play/1027214/Advanced-Graphics-Summit-Procedural-Grass and https://www.youtube.com/watch?v=Ibe1JBF5i5Y
- Ghost of Tsushima wind. https://gamedeveloper.com/design/using-vorticles-to-simulate-wind-in-i-ghost-of-tsushima-i-
- Patry, "Real-Time Samurai Cinema", SIGGRAPH 2021. https://www.advances.realtimerendering.com/s2021/jpatry_advances2021.pdf
- Ghost of Yōtei tech deep dive. https://blog.playstation.com/?p=411201
- Doghramachi, "Lighting Technology of The Last of Us Part II", SIGGRAPH 2020. https://s3.amazonaws.com/nd.images/research/2020_siggraph/LightingTechTlou2.pptx
- Remedy, "GPU-driven rendering with mesh shaders in Alan Wake 2", Digital Dragons 2024. https://presentations.remedy.fi/gpu-driven-rendering-with-mesh-shaders-in-alan-wake-2-dd2024.ppsx
- Remedy, "Large Scale GPU-Based Skinning for Vegetation in Alan Wake 2", GDC 2024. https://presentations.remedy.fi/large-scale-gpu-based-skinning-for-vegetation-in-alan.ppsx
- Remedy, REAC 2024. https://enginearchitecture.org/downloads/REAC_2024_Remedy.pdf
- Haar and Aaltonen, "GPU-Driven Rendering Pipelines", SIGGRAPH 2015. https://advances.realtimerendering.com/s2015/aaltonenhaar_siggraph2015_combined_final_footer_220dpi.pdf
- Wihlidal, "Optimizing the Graphics Pipeline with Compute", GDC 2016. https://www.slideshare.net/gwihlidal/optimizing-the-graphics-pipeline-with-compute-gdc-2016
- Sousa, "Vegetation Procedural Animation and Shading in Crysis", GPU Gems 3 chapter 16. https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch16.html
- Barré-Brisebois and Bouchard, "Approximating Translucency", GDC 2011. https://www.sambuz.com/doc/hi-my-name-is-colin-barr-brisebois-and-i-m-a-rendering-pdf-document-748870
- Lagarde, "Water drop 3b, physically based wet surfaces". https://seblagarde.wordpress.com/2013/04/14/water-drop-3b-physically-based-wet-surfaces/
- Wyman and McGuire, "Hashed Alpha Testing", I3D 2017. https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf
- Castaño, "Computing alpha mipmaps". https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/
- Hable, "Visibility Buffer Rendering With Material Graphs". http://filmicworlds.com/blog/visibility-buffer-rendering-with-material-graphs/
- Persson, "Graphics Gems for Games". https://www.humus.name/Articles/Persson_GraphicsGemsForGames.pdf
- Mishkinis, "Advanced Terrain Texture Splatting". https://www.gamedeveloper.com/programming/advanced-terrain-texture-splatting
- Tatarchuk, "Practical Parallax Occlusion Mapping", SIGGRAPH 2006. https://www.advances.realtimerendering.com/s2006/Tatarchuk-POM.pdf
- Décoret, Durand, Sillion and Dorsey, "Billboard Clouds for Extreme Model Simplification", SIGGRAPH 2003. https://my.eng.utah.edu/~cs5610/handouts/billboard-clouds.pdf
- Epic, Nanite Foliage. https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage
- Epic, Working with Nanite-enabled content. https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content
- Epic, Impostor Baker. https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine
- Epic, Runtime Virtual Texturing. https://dev.epicgames.com/documentation/en-us/unreal-engine/runtime-virtual-texturing-in-unreal-engine
- Epic, Pivot Painter 2. https://dev.epicgames.com/documentation/unreal-engine/pivot-painter-tool-2.0-in-unreal-engine
- Amplify Impostors manual. https://wiki.amplify.pt/index.php?title=Unity_Products:Amplify_Impostors/Manual
- SpeedTree Modeler 10, cutout editor, meshes and games wind. https://docs.unity.com/en-us/speedtree-modeler/10/cutout-editor, https://docs.unity.com/en-us/speedtree-modeler/10/meshes, https://docs.unity.com/en-us/speedtree-modeler/10/wind-games
- SpeedTree runtime LOD. https://docs.unity.com/en-us/speedtree-runtime-sdk/10/level-of-detail
- meshoptimizer clusterlod.h. https://github.com/zeux/meshoptimizer/blob/master/demo/clusterlod.h
- zeux, "Billions of triangles in minutes". https://zeux.io/2025/09/30/billions-of-triangles-in-minutes/
- AMD, procedural grass with mesh shaders. https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/
- XeGTAO. https://github.com/GameTechDev/XeGTAO
- Bevy StandardMaterial, decals and ClusteredDecal. https://docs.rs/bevy/latest/bevy/pbr/struct.StandardMaterial.html, https://bevy.org/examples/3d-rendering/decal/, https://docs.rs/bevy/latest/bevy/light/struct.ClusteredDecal.html
- Unity LODGroup cross-fade. https://docs.unity.com/en-us/engine/current/script-reference/unityengine/lodgroup/crossfadeanimationduration
- Poly Haven API, for the CC0 models and textures listed. https://api.polyhaven.com/assets?type=models&categories=nature and https://api.polyhaven.com/assets?type=textures
