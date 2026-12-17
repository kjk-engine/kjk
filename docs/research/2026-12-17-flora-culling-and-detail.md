# Culling and simpler models for the flora

This note answers one question for the flora system's performance plan. How do current games leave out and simplify dense plants, and which of their designs fits kjk? It was written on 2026-12-17 from sources and code alone. Nothing was built, run or measured for it.

The note replaces steps 2 to 4 of the performance plan in [the roadmap comment of 2026-12-16](https://github.com/kjk-engine/roadmap/issues/41#issuecomment-7787500633). Step 1 of that plan, the baseline, stays as it is.

## How to read this note

Every claim carries one of three marks.

- **Stated** means a source says it. The link follows the claim.
- **Checked** means I read it in kjk's code or in the source of a crate kjk builds with. The file and line follow the claim. kjk paths are on the branch `origin/remaster/main` unless the note says otherwise. Crate paths are in `~/.cargo/registry/src/` or in kjk's `third_party/`.
- **Inferred** means it is my own reading or arithmetic. It has not been tested.

A few terms come up often. Each is defined here once.

- A **draw** is one command that tells the GPU to draw a number of vertices, possibly several times over (each time is an **instance**).
- An **indirect draw** is a draw whose vertex count and instance count the GPU reads from a buffer when it runs the draw. A compute shader can write that buffer in the same frame, so the GPU decides how much to draw without the CPU waiting for an answer.
- **Culling** means leaving out what cannot be seen before the GPU spends time on it. **Frustum culling** leaves out what lies outside the camera's view. **Distance culling** leaves out what lies past the distance where it has faded out. **Occlusion culling** leaves out what is hidden behind something nearer.
- **Compaction** means writing only the plants that pass the culling into a short list, so that the draw that follows runs only over those.
- A **Hi-Z** (hierarchical Z buffer, or depth pyramid) is a chain of smaller and smaller copies of the depth buffer. Each texel of a smaller copy keeps the farthest depth of the texels it covers. A shader can then test a plant's whole bounding box against a handful of texels and know for sure that it is hidden.
- **Two-phase occlusion culling** draws first what was visible in the frame before, builds a Hi-Z from that, tests the rest against it, and draws in a second phase what turns out to be visible after all.
- A **cascade** is one of the sun's shadow maps. kjk's sun has two. Each covers a different range of distance from the camera.
- A **meshlet** (or cluster) is a small piece of a mesh, usually 64 to 128 triangles, with its own bounding sphere, so that parts of one mesh can be culled on their own.
- A **mesh shader** is a newer kind of GPU program that outputs small batches of triangles directly, in place of the vertex shader and the fixed vertex input. A **task shader** (amplification shader) runs before it and decides how many mesh shader groups to start, which is where per-plant or per-meshlet culling would run.
- A **level of detail** (LOD) is a simpler version of a model drawn at a distance.
- An **impostor** is a flat picture of a model drawn in its place, chosen or blended by the direction of the camera.

## Limits of this research

- The YouTube transcript service allowed 10 requests a day. Ghost of Tsushima's grass talk was searched by keywords in full. The Horizon Zero Dawn vegetation talk could only be searched by keywords once, and its shadow and LOD section could not be read in full. Claims about it come from that search and from the earlier flora techniques note.
- Three PDFs could not be read. Guerrilla's procedural placement talk (238 MB) and its Decima visibility talk store their text in a form my extractor cannot read, and Frostbite's 2016 compute talk would not download. For Decima visibility I read only the talk's abstract. For Frostbite I rely on the GDC listing and on facts the flora techniques note already took from the slides.
- The slides of Haar and Aaltonen were read as text pulled from the PDF. The page numbers of that text are not reliable, so this note names their slides by title.
- Alan Wake 2's mesh shader deck was read in full, slide text and notes.
- No GDC Vault video behind its paywall was watched.
- I found no primary source on how Horizon Forbidden West culls its plants. Its known foliage work is the visibility buffer.
- I found no primary source on Unreal 5.6 foliage changes. Secondary coverage says the voxel foliage shown at the 5.6 launch arrived in 5.7.

## The short answer

- **Every game studied culls each plant, or each small piece of a plant, on the GPU, with a compute shader that writes the arguments of indirect draws.** Ghost of Tsushima culls each grass blade by distance, frustum and occlusion. Assassin's Creed Unity culls each instance and each 64-vertex cluster. Alan Wake 2 culls each instance and each meshlet, for the camera and for every shadow cascade. Nanite does the same with its own clusters. None of them relies on coarse CPU squares alone (Stated, sources in section 1).
- **Frustum and distance culling give the largest gain. Occlusion culling comes second, and how much it gives depends on the scene.** In Alan Wake 2's forest, frustum culling cut the shadow maps from 25.60 ms to 3.55 ms. Occlusion culling then cut the depth prepass from 3.17 ms to 2.56 ms. Ghost of Tsushima found its per-blade occlusion culling "a small performance [win] in the majority of shots" (Stated).
- **kjk can do this without mesh shaders and without leaving Bevy.** Bevy 0.20 lets a material set its own draw commands (its `manual_material` example). The flora can keep its material, its pipelines, its prepass and its shadow pass, and replace only the last command with indirect draws whose counts a compute pass writes for each view (Checked, section 3).
- **On Metal the counts must stay in the arguments, not in a count buffer.** wgpu 30 has no GPU-written draw count on Metal, and it runs a "multi" indirect draw as a loop of single indirect draws on the CPU. So the design uses a fixed set of indirect draws, one per plant shape and level of detail, whose instance counts the GPU writes. This is the pattern of Trials and of Ghost of Tsushima (Checked and Stated).
- **The per-variant draws come for free.** Once each draw is one shape of one kind, each draw has that shape's own vertex count, and the padding of `padded` disappears (Checked).
- **The 16 m squares are worth landing first, as a cheap step and as the coarse level under the GPU cull.** They do not replace the GPU cull (Inferred, section 5).
- **Mesh shaders come later, if ever.** They add per-meshlet culling of big plants and shorter vertex work, but the GTX 1050 Ti lacks them, so the compute path must exist anyway. They should be weighed only after the compute path is measured (Inferred, section 5).

## What the flora does today

These facts were checked in the code.

- Each room's flora is one entity per group of plant kinds, and one more for the layers that cast shadows. A group is the sheet's cards or one kind with a real mesh. Each entity has its own material, its own tuft list and a blank mesh of `tufts × per` vertices ([crates/game_grass/src/lib.rs:1382](../../crates/game_grass/src/lib.rs), lines 1382 to 1392).
- The entity's box covers every tuft of the patch plus a reach for the wind ([crates/game_grass/src/lib.rs:984](../../crates/game_grass/src/lib.rs)). It carries `NoAutoAabb` so Bevy does not replace it ([crates/game_grass/src/lib.rs:1476](../../crates/game_grass/src/lib.rs)). Its transform is the identity ([crates/game_grass/src/lib.rs:1387](../../crates/game_grass/src/lib.rs)).
- A room's flora is shown when KOTOR's room visibility shows the room ([crates/game_grass/src/lib.rs:1217](../../crates/game_grass/src/lib.rs)).
- The material is a plain Bevy `Material` ([crates/game_grass/src/lib.rs:617](../../crates/game_grass/src/lib.rs)). The shaped patches are alpha masked, so Bevy draws them in its alpha-masked depth prepass and its alpha-masked main pass. The layers that cast also go to the shadow pass, which the material recognises by Bevy's orthographic, unclipped depth key ([crates/game_grass/src/lib.rs:683](../../crates/game_grass/src/lib.rs)).
- The vertex shader pulls everything from storage buffers. The vertex index, divided by the vertices per tuft, picks the tuft. The rest picks the corner of the tuft's shape ([crates/game_grass/src/grass.wesl:605](../../crates/game_grass/src/grass.wesl), lines 605 to 613).
- The shader shapes every vertex first and only then tests the plant's distance. A plant past its fade still has each of its vertices read and shaped before they collapse to one point ([crates/game_grass/src/grass.wesl:1078](../../crates/game_grass/src/grass.wesl), lines 1078 to 1086, and `beyond` at line 1008).
- Far away, a kind of card or blade turns into one flat card that faces the camera. The template's first 6 vertices make that card, and every other vertex of the template still runs and collapses onto the tuft's point ([crates/game_grass/src/grass.wesl:752](../../crates/game_grass/src/grass.wesl), lines 749 to 776). A kind with a real mesh has no far form.
- The distance of the fade is judged from the camera, in the shadow pass too ([crates/game_grass/src/grass.wesl:347](../../crates/game_grass/src/grass.wesl)).
- Every template of a kind is padded to the longest one, with extra vertices placed on the template's last point ([crates/game/src/grass_blades.rs:511](../../crates/game/src/grass_blades.rs)). The roadmap comment gives the waste as 35% for fern_02, 60% for the litter leaves and 10% for calathea.
- KOTOR's own grass under Enhanced lighting is already cut into squares of 16 m (`CHUNK_M`, [crates/game_grass/src/lib.rs:1050](../../crates/game_grass/src/lib.rs)). Commit `7a4825d62` on `remaster/flora-perf` cuts the flora the same way. It is not on `remaster/main` yet.

## 1. How shipped games and engines cull dense plants

### Ghost of Tsushima

Eric Wohllaib's GDC 2021 talk describes the grass of Ghost of Tsushima ([talk on YouTube](https://www.youtube.com/watch?v=Ibe1JBF5i5Y)).

- **Per blade, in compute.** The world is cut into tiles. For each render tile, one compute shader gives each thread one place on a grid with a random offset. "Once we know where it is we do distance culling and frustum culling" (3:06, Stated, from the machine transcript, where "calling" stands for "culling").
- **Occlusion culling.** After the grass type and height are read, "now that we're fairly certain we have a grass blade we do occlusion culling". Wohllaib adds that "late in the project we found this to be a small performance [win] in the majority of shots" (3:37, Stated).
- **Compaction and indirect draws.** The first compute shader writes each surviving blade's 16 floats and adds to the blade count. A second compute shader, one wavefront long, moves the count into the indirect draw arguments of that tile's draw (7:08, Stated). Each tile is one draw, instanced, with no vertex streams. The vertex shader builds each vertex from its index and its instance (8:09, Stated).
- **Memory.** The instance buffer holds 8 tiles' worth of blades. Four tiles are culled while the four before them draw (7:38, Stated).
- **Level of detail.** A high LOD blade has 15 vertices and a low LOD blade 7. Low LOD tiles are twice as large with the same number of blades. Before a high LOD tile turns low, it drops three of every four blades, and its blades bend towards the low LOD shape (8:09 to 9:10, Stated).
- **Shadows.** The full grass pipeline can run for shadow-casting lights but is "very expensive", so it is rare. Instead the terrain is raised to the grass's height in the shadow map, with a dithered depth offset, and screen-space shadows add the fine detail (20:55 to 21:58, Stated).
- **Far away.** Grass blades are not drawn to the horizon. An artist-authored texture replaces the terrain's material there (19:23, Stated).
- **Scale.** The earlier flora note gives about 83,000 blades drawn from just over 1 million considered, in about 2.5 ms (Stated in that note, from the same talk). The talk's end says "almost a hundred thousand bezier curves on screen" (24:34, Stated).
- **Mesh shaders.** None. It ran on PS4.

### Horizon Zero Dawn and Horizon Forbidden West (Decima)

- **Culling on the GPU.** Guerrilla's 2017 visibility talk says Horizon Zero Dawn had to "quickly query a very large set of potential objects to find which should be visible", and ran those queries on the PS4's asynchronous compute, collecting batches of instances during the query ([abstract](https://www.guerrilla-games.com/read/decima-engine-visibility-in-horizon-zero-dawn), Stated). The slides themselves could not be read.
- **Shadow cascades.** Gilbert Sanders' GDC 2018 vegetation talk says the sun uses four cascades. A special first cascade holds only Aloy, and "vegetation does not render in this cascade". Cascades 0 and 1 are standard shadow maps, and a distance cascade uses a height field ([talk](https://www.youtube.com/watch?v=wavnKZNSYqU), 42:51 to 43:21, Stated, machine transcript, low confidence on the wording). Each plant's shadow LOD is chosen by its cascade, not by its distance to the camera, so shadow LODs never pop (43:54, Stated in the flora techniques note).
- **Level of detail.** Grass LOD 3 has no animated vertex program and samples no normal map (17:20, Stated). Wind is scaled down to zero by the last LOD (19:58, Stated in the flora techniques note). Cross planes appear only in the far LODs 4 and 5 (Stated in the flora techniques note, low confidence).
- **Alpha.** Coverage-preserving alpha mips saved almost 2% of the frame in the shadow pass and about 1% in the depth prepass (25:11, Stated).
- **Forbidden West.** James McLaren's GDC 2022 talk says "Most of our plants are made up of alpha tested geometry, and there can be very large amount of overdraw". The game first ran the alpha test in a depth prepass and drew the plants again under an EQUAL depth test, then built a visibility buffer "primarily to accelerate our foliage" ([McLaren deck](https://d3d3g8mu99pzk9.cloudfront.net/JamesMcLaren/AdventuresWithDeferred_McLaren_James.pptx), slides 6, 9 and 2, Stated in the flora techniques note). I found nothing on its culling.
- **Mesh shaders.** None stated.

### Assassin's Creed Unity and Trials (Haar and Aaltonen, SIGGRAPH 2015)

Ulrich Haar and Sebastian Aaltonen's talk "GPU-Driven Rendering Pipelines" is the reference design for compute culling with indirect draws ([slides](https://advances.realtimerendering.com/s2015/aaltonenhaar_siggraph2015_combined_final_footer_220dpi.pdf), Stated for every point below, slide titles given).

- **The pipeline.** The CPU culls coarsely with a quad tree and merges draws by material. The GPU then culls each instance (frustum and occlusion), expands each instance into chunks of clusters, culls each cluster (frustum, occlusion and backface), and compacts the index buffer. One multi-draw call draws the result ("Rendering Pipeline Overview").
- **Clusters.** Every mesh is split into clusters of a fixed 64-vertex strip. The vertex shader fetches vertices itself from a shared buffer. GPU culling "outputs cluster list & drawcall args" for `DrawInstancedIndirect` ("Mesh Cluster Rendering").
- **The occlusion depth.** Unity draws its 300 best occluders in a depth prepass (about 600 µs on PS4), downsamples to 512 × 256 (100 µs), combines that with the last frame's depth reprojected (50 µs) and builds the hierarchy (50 µs) ("Occlusion Depth Generation").
- **Shadow cascades.** For each cascade, the camera's depth is reprojected into the light's space (about 70 µs), combined with the reprojected shadow depth (10 µs), and turned into a hierarchy for culling (30 µs). This culled 30 to 80% of the shadow triangles ("Shadow Occlusion Depth Generation", "Results").
- **Results.** One to two orders of magnitude fewer draws on the CPU, and 20 to 40% of the triangles culled by backface and cluster bounds ("Results").
- **Trials and two-phase occlusion.** RedLynx's half builds its depth pyramid from the hardware's HTILE data and runs two phases. The first phase culls and draws what is visible, the pyramid is refreshed, and the second phase tests what was culled and draws "false negatives" ("Two-Phase Occlusion Culling").
- **No multi-draw on Trials.** The benchmark draws 250,000 separate moving objects with "No ExecuteIndirect / MultiDrawIndirect" and "Only two DrawInstancedIndirect calls". On Xbox One at 1080p the GPU time was 2.3 ms in total, of which culling and LOD took 0.28 ms and 0.26 ms in the two phases. The CPU time was 0.2 ms on one core ("Benchmark", "Benchmark Results").
- **Mesh shaders.** None. They did not exist yet.

### Alan Wake 2 (Remedy's Northlight)

Erik Jansson's Digital Dragons 2024 deck describes a forest renderer that is GPU-driven from end to end ([deck](https://presentations.remedy.fi/gpu-driven-rendering-with-mesh-shaders-in-alan-wake-2-dd2024.ppsx), Stated for every point below, slide numbers given). It is the best documented foliage case I found.

- **The scene.** About 200,000 instances, 4 million meshlets and 200 million triangles before culling, with "No clear 'main' occluders, lots of alpha test" (slides 13 and 26).
- **The order of the culls.** Meshes are culled by frustum, by contribution (their size on screen) and by occlusion. Their meshlets are culled by frustum, contribution, occlusion and normal cone. The result goes to `ExecuteIndirect` (slide 28).
- **Shadow cascades.** "Camera, spotlight, point light, and directional light cascade frustum. They're all the same, it's just a question of how many clip planes!" The cascade frustums are fitted to the main camera (slide 29). Contribution culling runs only in the shadow pass, because the camera's LODs already handle size there (slide 31).
- **Two-pass occlusion.** The last frame's occluders are drawn to build the Hi-Z, then the remaining occluders are drawn after culling. Visibility is tracked per meshlet in a GPU bitfield of 56.65 MB (slide 16).
- **The Hi-Z.** The depth is downsampled with a max operator by a single-pass downsampler like AMD's SPD, in 47.6 µs on Xbox Series X at 2258 × 1270 (slide 38). Remedy's depth is not reversed, so max means farthest (Inferred).
- **The gains, on Xbox Series X** (slides 27 to 53).

| Culling added | Depth prepass | G-buffer | Shadow maps |
|---|---|---|---|
| None | 6.64 ms | 10.19 ms | 25.60 ms |
| Frustum | 3.33 ms | 3.71 ms | 3.55 ms |
| Contribution | 3.33 ms | 3.71 ms | 3.37 ms |
| Normal cone | 3.17 ms | 3.69 ms | 3.06 ms |
| Occlusion | 2.56 ms | 2.56 ms | 2.60 ms |
| Per triangle, in the mesh shader | 2.24 ms | 2.56 ms | 2.13 ms |

- **Mesh shaders.** On an RTX 4090, mesh shaders took the depth prepass from 1.3 ms to 0.7 ms, the G-buffer from 1.0 ms to 0.8 ms and the shadow maps from 1.8 ms to 1.2 ms against vertex shaders (slide 50). Per-triangle culling inside the mesh shader gave "mixed" results on PC. The RTX 3090 and RTX 4090 got slower, the RX 7900 XT was unaffected and the RX 6700 XT was 1.8 ms faster, so Remedy did not use it on PC (slide 51).
- **LODs.** Remedy's LODs "are quite good in AW2 but there are cases when they pop" (slide 56).

### Frostbite

- Graham Wihlidal's GDC 2016 talk moves culling into compute ahead of the fixed vertex pipeline, down to single triangles, with backface and Hi-Z tests ([GDC Vault](https://gdcvault.com/play/1023109/Optimizing-the-Graphics-Pipeline-With), Stated in the listing, details as described in a [gamedev.net thread](https://gamedev.net/forums/topic/677240-per-triangle-culling-gdc-frostbite/5282984/)). On AMD's GCN, a triangle that covers one pixel runs the rasteriser at 6.25% of its efficiency ([slides](https://www.slideshare.net/gwihlidal/optimizing-the-graphics-pipeline-with-compute-gdc-2016), slide 51, Stated in the flora techniques note).
- Battlefield 3 spent 1 to 4 ms of a PS3 frame on terrain decoration, drawing sparse pieces far out and denser pieces near the camera ([Widmark, GDC 2012](https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf), slides 21, 26 and 27, Stated in the flora techniques note).
- I could not download the 2016 slides themselves, so I give no Frostbite numbers for plants.

### Unreal Engine 5

- **Nanite.** Nanite culls clusters of about 128 triangles on the GPU, by frustum and by two-phase occlusion against a Hi-Z, and picks the coarsest clusters whose error stays under a pixel ([Karis, Stubbe and Wihlidal, SIGGRAPH 2021](https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf), Stated in the rock rendering note). Epic says masked materials are "fairly expensive compared to Opaque ones", and that geometry foliage "has shown to be faster with Nanite than card approaches" ([Working with Nanite-enabled content](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content), Stated in the flora techniques note).
- **Nanite Foliage, new in 5.7.** It arrived as Experimental in Unreal 5.7, in November 2025, with three parts ([5.7 announcement](https://www.unrealengine.com/news/unreal-engine-5-7-is-now-available), [5.7 release notes](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-7-release-notes), Stated). The current documentation page is titled for 5.9 and still marks it Experimental ([Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated for the rest of this list).
  - **Nanite Assemblies** build a plant from instanced parts, such as branches and fronds. One assembly can hold up to 65,000 instances of other meshes. The parts are transformed on demand during cluster culling, so nothing is duplicated at build time.
  - **Nanite Voxels** replace far clusters with at most 128 bricks of 4 × 4 × 4 voxels. The switch from triangles to voxels happens only when voxels give the lower error. Each voxel stores a distribution of normals, sampled at random per pixel.
  - **Nanite Skinning** drives wind with bones instead of moving vertices in the material, which lets the clusters keep "optimal cluster bounds". 100,000 updating bones cost about 0.1 ms. Skinning stops for objects smaller than 0.1 of the screen by default.
  - Virtual shadow maps need the animation turned off in the distance to perform well.
  - On platforms without Nanite, the parts are merged into one mesh and simplified into a fallback mesh.
  - The demo drew 500,000 instances of dozens of tree variants, each of 1 to 10 million polygons.
- **Unreal 5.6.** I found no foliage culling change in 5.6. Secondary coverage says the voxel foliage shown with 5.6 was not in 5.6 ([Puget Systems](https://www.pugetsystems.com/blog/2025/06/19/unreal-engine-5-6-faster-open-worlds-smoother-animation-better-icvfx/), Stated).
- **Mesh shaders.** Nanite sends small triangles to a software rasteriser in compute (Stated in the rock rendering note, from the Nanite talk). Whether it uses mesh shaders for its other triangles was not checked for this note.

### Toni Macaroni's Chlorophyll engine

The earlier grass note covers it ([docs/research/2026-12-12-youtube-grass-technique.md](2026-12-12-youtube-grass-technique.md), section "Culling and performance"). The renderer is GPU-driven, with mesh shaders, a visibility buffer and GPU culling. Near grass is meshes, far grass is voxels, and beyond that the terrain is shaded as grass. The switch from triangles to voxels goes by screen error. Grass stays out of the sun's shadow map and takes only screen-space shadows. Cluster LOD is built with meshoptimizer and NVIDIA's `vk_lod_clusters`. The minimum GPU is an RTX 2060 or RX 6400, because of mesh shaders (all Stated in that note).

### Bevy 0.20

Bevy has its own GPU culling, but kjk has turned it off, for good reasons.

- Bevy's mesh preprocessing compute shader can cull each mesh instance by frustum, by visibility range and by two-phase occlusion against a Hi-Z ([bevy_pbr-0.20.1/src/render/mesh_preprocess.wesl:1](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh_preprocess.wesl), lines 1 to 15, Checked). It works on whole entities and their boxes, never on parts of an entity (Checked, `MeshCullingData` at line 38).
- Its occlusion culling needs a depth prepass and indirect drawing. The depth pyramid is made only for views with `OcclusionCulling` and without `NoIndirectDrawing` ([bevy_core_pipeline-0.20.1/src/mip_generation/experimental/depth.rs:708](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/mip_generation/experimental/depth.rs), Checked).
- kjk puts `NoIndirectDrawing` on every camera, because Bevy's culling, with its per-view compute, bind groups and indirect buffers, cost the render app 4 to 9 ms a frame for no gain in kjk's scenes ([crates/game_render/src/spawn.rs:3609](../../crates/game_render/src/spawn.rs), lines 3609 to 3618, Checked). Bevy also puts it on shadow views when the camera has it ([bevy_pbr-0.20.1/src/render/light.rs:2030](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/light.rs), Checked).
- Bevy's meshlet renderer needs 64-bit texture atomics and forbids custom vertex shaders ([rock rendering note](2026-12-13-rock-rendering.md), Stated there). The flora's vertex shader is the heart of its sway, so the meshlet renderer cannot draw it (Inferred).

### Comparison

| Engine | Unit culled | Frustum | Distance | Occlusion | Shadow cascades | Compaction and draws | Mesh shaders |
|---|---|---|---|---|---|---|---|
| Ghost of Tsushima | Each blade | Yes | Yes | Yes, a small win | Terrain raised as a stand-in, plus screen-space shadows | Count moved into one indirect draw per tile | No |
| Horizon Zero Dawn | Instances (slides unread) | Yes (Inferred) | Yes, by LOD | Not found | LOD chosen per cascade | Batches gathered in async compute | No |
| Assassin's Creed Unity | Instance, then 64-vertex cluster, then triangle | Yes | By LOD | Hi-Z of best occluders and the last frame | Camera depth reprojected per cascade | Compacted index buffer, multi-draw indirect | No |
| Trials | Object, then cluster | Yes | By LOD | Two-phase, Hi-Z from HTILE | Virtual shadow pages culled | Two `DrawInstancedIndirect` calls | No |
| Alan Wake 2 | Instance, then meshlet, then triangle | Yes | Contribution | Two-pass, Hi-Z by SPD | Same culling per cascade, contribution culling there only | `ExecuteIndirect` | Yes, with a vertex shader fallback |
| Unreal 5 Nanite | Cluster | Yes | Error-driven LOD | Two-phase Hi-Z | Virtual shadow maps | Its own rasterisers | Not checked |
| Chlorophyll | Not stated in detail | Yes | Error-driven | Not stated | Grass not in the shadow map | GPU-driven | Required |
| Bevy 0.20 | Entity | Yes | Visibility range | Two-phase Hi-Z | Per view | Multi-draw indirect | No |
| kjk flora today | Room and group entity | Per entity | In the vertex shader | None | Per entity, both cascades | None | No |

## 2. How they simplify plants at a distance

### Simpler meshes that keep their leaf area

- **The problem.** Plants are made of separate leaves. A plain simplifier removes whole leaves, so a far plant thins out and grows see-through (Stated in the flora techniques note).
- **meshoptimizer.** kjk already depends on `meshopt = "0.7"`, which vendors meshoptimizer 1.3 (`meshopt-0.7.0/vendor/src/meshoptimizer.h:15`, Checked). It offers attribute-aware simplification with locks (`simplify_with_attributes_and_locks`), a `Prune` option that removes small disconnected parts, a `Permissive` option that may collapse across attribute seams, and `simplify_with_update`, which moves the kept vertices to better places (`meshopt-0.7.0/src/simplify.rs:8` to `:35`, `:235`, `:347`, Checked). Plain simplification writes a new index buffer into the original vertices (`meshoptimizer.h:508`, Checked). So a simpler fern keeps the exact sway data of each vertex it keeps (Inferred).
- **Area kept on purpose.** meshoptimizer's cluster LOD builder has an option that pushes open borders outwards by the area they lost. Its comment says "most useful for foliage, should not be enabled everywhere" (`meshopt-0.7.0/vendor/demo/clusterlod.h:64`, Checked). The Rust crate exposes the cluster LOD builder but refuses that option, because it changes vertex positions in place (`meshopt-0.7.0/src/clusterlod.rs:72` to `:82`, Checked). Using it from kjk means porting `dilateBorders` (`clusterlod.h:604` to `:690`, about 90 lines of C++) or patching the crate (Inferred). Nanite's "Preserve Area" does the same job ([Epic](https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content), Stated in the flora techniques note).
- **Fewer, larger leaves.** SpeedTree makes far LODs from fewer, larger leaf cards, shrinking some and growing others ([SpeedTree runtime LOD](https://docs.unity.com/en-us/speedtree-runtime-sdk/10/level-of-detail), Stated in the flora techniques note). For kjk this would mean scaling each kept leaf about its own centre by the square root of the lost area, measured offline (Inferred).
- **Alpha that keeps its coverage.** Each mip of an alpha-tested texture usually covers less, so far leaves thin out. Horizon built coverage-keeping mips offline (Stated above). kjk's grass already rescales its mips' alpha to keep the first level's coverage under Enhanced lighting ([crates/game_grass/src/lib.rs:1069](../../crates/game_grass/src/lib.rs), Checked). Whether the mesh kinds' own textures get the same treatment was not checked.

### Fewer cards and fewer plants, with the loss made up

- Ghost of Tsushima drops three of every four blades before its low LOD and spreads the rest twice as far (Stated above).
- AMD's mesh shader grass sample drops from 32 to 2 blades per patch with distance, and widens the blades that remain ([AMD GPUOpen](https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/), Stated in the flora techniques note).
- For kjk, a stable hash of each tuft's position can choose which tufts drop past a distance, and the tufts that stay can grow wider by the square root of the share dropped (Inferred). A tuft then never flickers in and out, because the hash does not change.

### Impostors, voxels and cluster LOD

- Hemi-octahedral impostors are pictures of the plant from many directions over the upper half of a sphere. They are the far form of trees in Fortnite when Nanite is off, and they show a real top view from a high camera ([Epic Impostor Baker](https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine), Stated in the flora techniques note). They cannot sway, and their shadows look odd (Stated there).
- Voxels and cluster LOD pay off for forests kilometres wide. At kjk's distances a 2 m tree fern at 60 m still covers about 31 pixels of a 1080p screen, so the plant still needs its triangles (Inferred in the flora techniques note).

### Ground shaded as grass past the plants

Ghost of Tsushima draws an artist texture where grass would be too far to draw. Chlorophyll shades the terrain as grass. kjk's grass plan has this as its step 5 (all Stated above, plan in the grass note). It is the cheapest far form of all, and it belongs to the look work, not to this plan.

### Hiding the switch

- A dither pattern that changes every frame, averaged by TAA, turns a switch into a blend. kjk's flora fade already uses one ([crates/game_grass/src/grass.wesl:1065](../../crates/game_grass/src/grass.wesl), Checked).
- Ghost of Tsushima bends the high LOD towards the low LOD's shape before the switch (Stated above).
- Horizon fades wind to zero by the last LOD and picks shadow LODs per cascade (Stated above).
- Unity fades a switch over 0.5 s by default, so no plant rests half-faded ([Unity LODGroup](https://docs.unity.com/en-us/engine/current/script-reference/unityengine/lodgroup/crossfadeanimationduration), Stated in the flora techniques note).

## 3. What fits kjk

### Can the flora's material draw indirect?

- **Not through the `Material` trait.** A `Material`'s draw commands are fixed. Bevy builds them as `DrawMaterial` for the main passes and `DrawPrepass` for the prepass and the shadow pass ([bevy_pbr-0.20.1/src/material.rs:1690](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/material.rs), lines 1690 to 1735, Checked). With `NoIndirectDrawing`, Bevy's `DrawMesh` ends in a plain draw of the mesh's vertices (`bevy_pbr-0.20.1/src/render/mesh.rs:4658`, Checked).
- **Yes through Bevy's type-erased materials.** In Bevy 0.20 a material's draw commands are data. `MaterialProperties::draw_functions` holds them, and `add_draw_function` sets one per label ([bevy_material-0.20.1/src/lib.rs:79](https://docs.rs/crate/bevy_material/0.20.1/source/src/lib.rs), and line 122, Checked). Bevy's example `shader_advanced/manual_material.rs` at v0.20.1 implements `ErasedRenderAsset` for its own material and sets its draw function itself ([example](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/shader_advanced/manual_material.rs), lines 134, 161 and 206, Checked).
- **So the flora can keep almost everything.** The flora can implement `ErasedRenderAsset` the way `MeshMaterial3d<M>` does (`bevy_pbr-0.20.1/src/material.rs:1617`, Checked), keep `GrassMaterial`'s bind group and specialization, and register its own draw command for four labels. These are the main alpha-masked pass, the alpha-masked prepass, the shadows and the shadows' depth-only variant. Its last command would replace `DrawMesh` with indirect draws from a buffer that belongs to the view being drawn (Inferred). A Bevy render command can read the view's components through its view query (Inferred from Bevy's `RenderCommand` API, not checked in 0.20's source).
- **The tie to Bevy's mesh uniform must go.** The vertex shader reads `mesh[instance_index].first_vertex_index` and the world transform ([crates/game_grass/src/grass.wesl:606](../../crates/game_grass/src/grass.wesl), Checked). With instanced indirect draws the instance index would be the plant's place in the visible list, not Bevy's mesh index. Since every flora entity's transform is the identity ([crates/game_grass/src/lib.rs:1387](../../crates/game_grass/src/lib.rs), Checked), the flora's shader can stop reading the mesh uniform altogether (Inferred).
- **The compute pass.** kjk already adds compute work to Bevy's `Core3d` schedule between `Core3dSystems::Prepass` and `Core3dSystems::MainPass` ([crates/game/src/ambient_occlusion.rs:288](../../crates/game/src/ambient_occlusion.rs), Checked). Bevy runs its shadow passes in the same schedule, before the main pass ([bevy_pbr-0.20.1/src/lib.rs:411](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/lib.rs), lines 411 to 431, Checked). The flora's cull would run in `Core3d` before the prepass and before the shadow passes (Inferred).

### What Bevy 0.20 offers itself, and why it does not fit

- Bevy's GPU culling works per entity (Checked above). One flora entity is a whole room's group, or a 16 m square of it with `7a4825d62`, so it would cull no finer than the squares already do (Inferred).
- Turning it back on would bring back the 4 to 9 ms of render-app work that kjk removed (Checked above).
- Bevy's two-phase occlusion and its depth pyramid come only with indirect drawing on the whole view (Checked above).
- Bevy's `VisibilityRange` is a distance cull per entity, which `7a4825d62` already uses (Checked in the commit).

### wgpu 30 indirect features on each backend

| Feature | Vulkan | DX12 | Metal | Where checked |
|---|---|---|---|---|
| `draw_indirect` | Yes | Yes | Yes, one `drawPrimitives` with an indirect buffer | `wgpu-hal-30.0.1/src/metal/command.rs:1589` |
| `multi_draw_indirect` | Native | Native | Emulated as a CPU loop of single indirect draws, with a count fixed by the CPU | `wgpu-hal-30.0.1/src/metal/command.rs:1595` to `:1605`, `wgpu-30.0.1/src/api/render_pass.rs:358` |
| `MULTI_DRAW_INDIRECT_COUNT` (a draw count written by the GPU) | Vulkan 1.2 or `VK_KHR_draw_indirect_count` | Yes | No. The Metal functions are empty `//TODO` stubs | `wgpu-types-30.0.1/src/features.rs:870` to `:887`, `wgpu-hal-30.0.1/src/metal/command.rs:1651` to `:1660`, `wgpu-hal-30.0.1/src/vulkan/adapter.rs:811`, `wgpu-hal-30.0.1/src/dx12/adapter.rs:465` |
| `INDIRECT_FIRST_INSTANCE` | "mostly" | Yes | Apple3 or Mac1 and later, so every Apple Silicon Mac | `wgpu-types-30.0.1/src/features.rs:1670` to `:1684`, `wgpu-hal-30.0.1/src/metal/adapter.rs:572` and `:1202` |
| Indirect draws at all (`DownlevelFlags::INDIRECT_EXECUTION`) | Yes | Yes | Not on Apple1 or Apple2 | `wgpu-types-30.0.1/src/limits.rs:1112` |
| Compute writing indirect arguments | Yes | Yes | Yes. A buffer with `STORAGE` and `INDIRECT` usage is ordinary | Inferred, standard WebGPU usage |
| `EXPERIMENTAL_MESH_SHADER` | `VK_EXT_mesh_shader` | Yes | Metal3, Apple7 or Mac2 families | `wgpu-types-30.0.1/src/features.rs:1302`, `wgpu-hal-30.0.1/src/metal/adapter.rs:700` and `:1308` |

Two more facts matter for the design.

- wgpu validates indirect draws with a compute pass of its own when `InstanceFlags::VALIDATION_INDIRECT_CALL` is set, and its release build default sets it (`wgpu-types-30.0.1/src/instance.rs:200` to `:223`, `:268` to `:273`, Checked). Its documentation warns that without it, DX12 reports wrong `instance_index` values when `first_instance` is not 0 (same lines, Checked). kjk should keep it on. I found no place where kjk changes the instance flags (Checked with `git grep InstanceFlags`).
- That validation checks that `first_vertex` plus `vertex_count` fits every bound per-vertex buffer (same lines, Checked). The flora's blank mesh would have to be as long as the longest draw, or the flora's own pipeline would bind no vertex buffer at all (Inferred).

kjk's targets all have what the design needs. Apple Silicon has indirect draws and `INDIRECT_FIRST_INSTANCE`. Vulkan on a GTX 1050 Ti or GTX 1650 has them (Inferred from vendor support, not tested). DX12 has them. kjk targets only Vulkan, DX12 and Metal, so no fallback without indirect draws is needed (Inferred from the targets in the brief).

### Is there a depth pyramid to test plants against?

- **No.** I searched kjk's crates for "pyramid", "hi-z", "hierarchical z" and "downsample_depth" (Checked). The only depth downsample is the half-size depth for particles, which keeps the nearest of four pixels ([crates/game_render/src/effects_quality.rs:403](../../crates/game_render/src/effects_quality.rs), Checked). Culling needs the farthest, so it cannot be reused.
- **Bevy's pyramid exists only with Bevy's occlusion culling.** It is made only for views without `NoIndirectDrawing` (Checked above). Its shader reduces with `min`, which is the farthest depth under Bevy's reversed depth (`bevy_core_pipeline-0.20.1/src/mip_generation/experimental/downsample_depth.wesl:383`, Checked). kjk could copy that shader into its own pass (Inferred).
- **This frame's prepass is not a safe source.** kjk's depth prepass switches between no coverage and full coverage by a GPU load check. "A view with no coverage keeps no mesh in it" ([crates/game/src/prepasses.rs:682](../../crates/game/src/prepasses.rs), Checked). The safe source is the previous frame's finished depth, tested with the previous frame's view, as Bevy's early phase and Assassin's Creed Unity do (Inferred).

### How the shadow cascades would cull

- Bevy culls each entity against each cascade's frustum on the CPU (`bevy_light-0.20.1/src/lib.rs:342`, `check_dir_light_mesh_visibility`, Checked). With `7a4825d62` that is per 16 m square.
- Each cascade is its own render-world view, with its own projection (Inferred from Bevy's light views at `bevy_pbr-0.20.1/src/render/light.rs:2030`). The flora's compute pass can take each cascade's planes and write a separate list and separate draw arguments for it, as Alan Wake 2 does (Stated above for Alan Wake 2, Inferred for kjk).
- The fade distance must still be judged from the camera in the cascade's cull, as the shader already does ([crates/game_grass/src/grass.wesl:347](../../crates/game_grass/src/grass.wesl), Checked). Otherwise a plant the camera sees would lose its shadow, or a faded plant would keep one.
- The level of detail for shadows should be chosen by cascade, as Horizon does, so shadow LODs do not pop (Stated above). The far cascade could also leave out plants smaller than a set size in its map, as Alan Wake 2 does (Stated above).
- Occlusion culling of shadow casters needs the camera's depth reprojected into the light's space, as Assassin's Creed Unity does. That is a further step and not part of this plan (Inferred).

### Where per-variant draws remove the padding

- Today one long draw covers every tuft of a group, so every tuft must have the same number of vertices, which is why `padded` exists ([crates/game/src/grass_blades.rs:511](../../crates/game/src/grass_blades.rs), and the shape index `shape * per + n % per` at [crates/game_grass/src/grass.wesl:612](../../crates/game_grass/src/grass.wesl), Checked).
- In the new design, each indirect draw is one shape of one kind at one level of detail. Its vertex count is that shape's own length. The tufts are instances, and the instance index picks the tuft from the visible list. No template needs padding (Inferred).
- The same holds for the far flat card. It becomes its own draw of 6 vertices per tuft, where today every vertex of the template still runs and collapses ([crates/game_grass/src/grass.wesl:752](../../crates/game_grass/src/grass.wesl), Checked). This saves work without changing the picture (Inferred).

## 4. The recommended design

The design is compute culling with indirect draws, inside Bevy's material system, with simpler models chosen in the same compute pass. It follows Ghost of Tsushima and Trials, and the per-view culling of Alan Wake 2, without mesh shaders.

1. **The plants live in GPU buffers for the whole area.** At load, the background preparation writes one tuft buffer for the area, sorted by room and by 16 m square. Each square gets a record with its box, its room and the range of its tufts. Each tuft keeps today's data and gains a bounding sphere, from its kind's height and width and the reach of its sway (Inferred).
2. **Each frame, one compute pass culls every plant for every view.** The views are the camera and each shadow cascade that the flora casts into. For each tuft, the pass tests in order the room's visibility (an array of KOTOR's room flags, written by the CPU each frame), the square's box, the fade distance judged from the camera, and the view's frustum. It then picks the level of detail from the distance, or from the cascade for shadows. It adds the tuft's index to the list of its (kind, shape, level of detail) and adds one to that list's instance count with an atomic operation (Inferred).
3. **One indirect draw per list and view.** The draw's vertex count is the shape's own length, and its instance count is the one the compute pass wrote. The list's start in the shared buffer is the draw's `first_instance`. On Metal these are single indirect draws in a CPU loop. A draw whose count is zero still costs the CPU one command, so the number of lists should stay in the low hundreds per view (Inferred).
4. **The flora keeps Bevy's pipelines.** `GrassMaterial` keeps its specialization, its bind group, its prepass with motion vectors, its shadow key and its warm-up. Only the draw command changes, through a type-erased material as in Bevy's `manual_material` example. The draw command reads the view's own list buffers (Inferred).
5. **The shader stops reading Bevy's mesh uniform.** The instance index becomes the tuft's place in the visible list, and the vertex index becomes the corner of the shape. The world transform is the identity (Inferred).
6. **Occlusion culling is a later, optional test in the same pass.** It tests the camera's list against a Hi-Z built from the previous frame's depth with the previous frame's view. It only runs if the measurements after the steps above show the prepass and the shadow passes still spend most of the flora's time on hidden plants (Inferred).
7. **Classic lighting and areas without a flora file do not change.** KOTOR's own grass keeps its own path and its own material key, which this design does not touch (Checked that the shaped path has its own key, `GRASS_SHAPED`, [crates/game_grass/src/lib.rs:703](../../crates/game_grass/src/lib.rs)).

### What it would cost per frame

- The compute pass runs one thread per tuft per view. The total tuft count of 402dxn is not known to me. The mid layer alone is about 17,400 plants (Stated in the grass note). Ghost of Tsushima tested about a million blades per frame on a PS4 inside its 2.5 ms budget (Stated above). A few hundred thousand tufts times three views should cost a small part of a millisecond on a GTX 1650 (Inferred, not measured).
- The number of indirect draws is the number of (kind, shape, level of detail) lists times the number of passes. With about 10 kinds, up to 4 shapes, 3 levels and 4 passes (prepass, main pass, two cascades), that is up to about 480 draws, most of them empty. Each is one CPU call on Metal (Inferred). Lists of one kind with equal vertex counts can share a draw to cut this.
- The vertex shader would then run only for plants that are in view, in range and drawn at their own level of detail. Today it runs for every padded vertex of every plant of every shown room, in the prepass, the main pass and both cascades (Checked above for today, Inferred for the new design).

## 5. The ordered plan

This plan replaces steps 2 to 4 of [the roadmap comment](https://github.com/kjk-engine/roadmap/issues/41#issuecomment-7787500633). Step 1, the baseline, comes first and stays as written. Each step is measured against the baseline and shown with before and after pictures from the same cameras. None of the steps needs mesh shaders.

### Step 2. The 16 m squares and an early exit in the vertex shader

- **What it does.** It lands commit `7a4825d62`, which cuts each room's flora into 16 m squares that the camera, the cascades and the layers' fade leave out on the CPU. It also moves the distance test in the vertex shader to the start, so a vertex of a faded plant returns after reading its tuft's point and its kind's fade distance, instead of after shaping (Inferred, the second part is not written yet).
- **What changes in the look.** Nothing.
- **What proves it.** `kjk compare-pictures` on the baseline's cameras, in both test areas, in the plants view and the flat map views, which must still draw every square. `KJK_FLORA_LOG` gives the draws, plants and triangles before and after.
- **Risks.** Each room's groups become many entities. Each entity has its own material, buffers and bind group, and costs Bevy's render app some CPU time each frame (Inferred). The measurement must report the render app's time next to the GPU time. A camera standing at a square's edge must not lose plants whose sway reaches across it, which the box's wind reach covers ([crates/game_grass/src/lib.rs:984](../../crates/game_grass/src/lib.rs), Checked).
- **Mesh shaders.** Not needed.

### Step 3. Plants culled on the GPU and drawn per shape

- **What it does.** It builds the design of section 4 without occlusion and with today's levels of detail only. The levels are the full shape and, for cards and blades, today's flat far card as its own 6-vertex draw. The per-view compute pass culls each plant by room, square, fade distance and frustum, for the camera and each cascade, and writes the indirect draws. The draws per shape remove the padding of `padded` and the collapsed vertices of the far card.
- **What changes in the look.** Nothing. Every kept plant is drawn by the same shader math as today, and the plants left out are the ones the shader already collapsed or that lie outside the view (Inferred).
- **What proves it.** `kjk compare-pictures` on the same cameras, the flat map views, a shadow-only view if one exists, and a camera cut. The motion vectors must match too, since TAA and DLSS read them, so a short recording of a pan goes with the pictures.
- **Risks.**
  - The type-erased material is the main engineering risk. kjk has not used Bevy's `ErasedRenderAsset` before (Checked, no use found with `git grep`).
  - The warm-up of pipelines (`WarmupMesh`) and the motion twins must keep working with the new draw command (Inferred).
  - A plant's bounding sphere must include its sway, its lean and its camera fade, or a plant at the frustum's edge can vanish a frame early (Inferred).
  - On DX12, `first_instance` needs wgpu's indirect validation, which must stay on (Checked above).
  - The squares' entities from step 2 are retired here. One entity per kind group and per area, with a box as large as the area, replaces them. Their sorting of tufts by square stays, as the coarse level of the cull (Inferred).
- **Mesh shaders.** Not needed.

### Step 4. Simpler models at a distance

- **What it does.** It adds levels of detail to the lists of step 3. Each mesh kind gets one or two simpler copies, made with meshoptimizer from Rust during the background preparation. The leaves keep their area by one of two methods, either the border push of meshoptimizer's cluster LOD (ported) or kept leaves scaled up by the area lost. Cards and blades can lose tufts past a distance, chosen by a stable hash, with the rest widened. Mesh kinds get a far form for the mid layer's 60 m. That far form is one of the flora techniques note's three candidates, mesh LODs all the way, mesh LODs then impostors, or mesh LODs then cards with a top view. The shadow cascades pick their level by cascade, as Horizon does. Wind fades to zero before the last level.
- **What changes in the look.** It changes, so it is David's choice. Each option goes to him as recordings of the same walk and the same turn, at the same cameras, before it lands. The switch uses kjk's dither that changes each frame.
- **What proves it.** Recordings for the choice. After the choice, the triangle counts from `KJK_FLORA_LOG` and the measurements against the baseline.
- **Risks.** Simplified ferns thin out or change shape. The sway data must follow the kept vertices, which plain simplification guarantees and `simplify_with_update` does not, since it moves vertices (Checked above for the guarantee, Inferred for the consequence). Impostors need an offline bake per species.
- **Mesh shaders.** Not needed.

### Step 5. Occlusion culling, only if the measurements ask for it

- **What it does.** A compute pass builds a Hi-Z from the previous frame's finished depth, with a reduction to the farthest depth. The flora's cull tests each plant's sphere against it with the previous frame's view, for the camera only. Occlusion is turned off for one frame after a camera cut and when the camera moves farther than a set distance in one frame.
- **What changes in the look.** It should change nothing in still pictures. A plant that comes out from behind a wall could appear one frame late, which a full two-phase cull would avoid. Two-phase culling needs the flora's prepass split around a Hi-Z build, which Bevy's phases do not offer without Bevy's own culling (Inferred). So step 5 is single-phase, and its late plants are shown to David as recordings of fast turns past walls and trunks.
- **What proves it.** `kjk compare-pictures` on still cameras, recordings for motion, and measurements.
- **When.** Only if step 3's and step 4's measurements show that the flora's prepass and main pass still spend much of their time on plants hidden behind rooms or other plants. Ghost of Tsushima found the gain small. Alan Wake 2 found it the largest after frustum culling in a forest (Stated above). Dxun's jungle trails are closer to the second case, and its open meadow to the first (Inferred).
- **Risks.** Disocclusion, camera cuts, the depth prepass's changing coverage, and the cost of the Hi-Z itself, which Alan Wake 2 gives as 47.6 µs on an Xbox Series X (Stated above).
- **Mesh shaders.** Not needed.

### The verdict on the 16 m squares

Commit `7a4825d62` is worth keeping, for three reasons. It is already written. It needs no new rendering path, so it can land and be measured within days of the baseline. And its grouping of tufts by square becomes the coarse level of step 3's GPU cull. It is not a final design. It culls no finer than 16 m, its distance cull is per square while the fade is per plant, and it multiplies the number of entities. When step 3 lands, its entities are retired and only its sorting of tufts stays (Inferred). If step 3 is started at once and the Mac is short of time, step 2 can be measured as one extra row of the baseline and not polished further.

Decided on 2026-12-17. The 16 m squares are not landed as their own step, because their many entities would be retired again by the GPU cull. Only their sorting of tufts by square is kept, as the coarse level of the GPU cull. The roadmap plan numbers the steps from that decision: step 2 is the GPU cull, step 3 the simpler models, step 4 the occlusion culling.

### The verdict on mesh shaders

- **What a mesh shader path would add over step 3.**
  - Culling inside the draw. A task shader could cull each plant, and each meshlet of a big plant, without writing visible lists to memory (Inferred).
  - Culling of parts of big plants. A fern of 2,384 triangles splits into about 37 meshlets of 64 triangles, so a fern at the screen's edge or half behind a trunk would draw only its visible pieces (Inferred, arithmetic).
  - Faster vertex work. Alan Wake 2's depth prepass went from 1.3 ms to 0.7 ms on an RTX 4090 (Stated above).
- **What it would cost.**
  - The GTX 1050 Ti has no `VK_EXT_mesh_shader`, so step 3 must exist anyway as the fallback (Inferred in the grass note).
  - wgpu's feature is experimental. Its Metal path through naga's MSL mesh writer is untested in kjk (grass note and rock rendering note).
  - Bevy has no mesh shader path, so the flora would leave Bevy's material system and need its own pipelines, passes, motion vectors and shadow integration (Inferred, as the grass note says).
  - Per-triangle culling in the mesh shader made NVIDIA's RTX 3090 and RTX 4090 slower (Stated above).
- **When.** Later, and only if the measurements after step 4 show the flora is still limited by vertex work in the prepass and shadow passes. It should never come first. If it comes, it shares step 3's buffers and lists, and only the draw changes.

## What step 2 built (2026-12-17)

The roadmap numbers this plan's step 3 as step 2. It is on the fork's branch `remaster/flora-gpu-cull`. The code is in `crates/game_grass/src/flora_cull.rs` and `flora_cull.wesl`, and its module documentation describes it. It differs from section 4 in three ways.

- Each room patch stays one entity, because each patch's material binds its own room's lightmap and origin. One compute dispatch still culls every plant of the area.
- Each list is bound as a vertex buffer that steps once per plant, from the list's start. Every draw then starts at plant 0, so `INDIRECT_FIRST_INSTANCE` is not needed.
- The draw functions of the shaped materials are swapped after Bevy prepares them. `GrassMaterial` keeps Bevy's `MaterialPlugin`.

These counts come from `KJK_FLORA_LOG` on the test bed's cameras, with the main flora file. "Before" is what the patches that Bevy drew in that pass held, whole and padded, which is what the flora drew before step 2. The main pass draws the same plants as the prepass.

| Camera | Plants before | Plants after | Triangles before | Triangles after | Draws in the pass |
|---|---|---|---|---|---|
| 401dxn wide | 194,021 | 27,738 | 50.12 million | 3.69 million | 106 |
| 401dxn close | 192,902 | 19,431 | 47.45 million | 3.28 million | 102 |
| 401dxn character | 304,107 | 29,478 | 82.70 million | 3.96 million | 200 |
| 402dxn jungle trail | 184,599 | 15,882 | 43.31 million | 1.53 million | 221 |

The chestac variant has a layer that casts shadows. On the jungle trail its first cascade draws 1,703 of 7,673 plants (0.12 of 0.61 million triangles), and its second 5,894 of 10,843 (0.44 of 0.85 million triangles).

## Facts I could not check

- The total number of tufts per area, the number of flora entities per room, and the number of kinds and shapes per area. `KJK_FLORA_LOG` in the baseline will give them.
- Whether Bevy 0.20's `RenderCommand` view query gives a draw command the shadow cascade's own view entity, as I expect. The example I read draws only in the main opaque pass.
- Whether `GRASS_SHAPED` patches have any other reader of Bevy's mesh uniform, for example the motion vector path, that would break when the instance index changes meaning.
- Whether the Poly Haven ferns' fronds are separate pieces or one connected mesh. This decides whether `Prune` would remove whole fronds.
- Whether the mesh kinds' textures get the coverage-keeping mips that the cards get.
- How Horizon Zero Dawn and Forbidden West cull their plants, beyond the abstract and the transcript search.
- Frostbite's numbers for plants.
- Whether the GTX 1050 Ti's Vulkan driver reports `INDIRECT_FIRST_INSTANCE` in wgpu 30. NVIDIA drivers support `drawIndirectFirstInstance`, but this was not tested.
- The cost of wgpu's indirect validation pass with a few hundred indirect draws a frame.

## Sources

Talks, papers and decks.

- Wohllaib, "Procedural Grass in 'Ghost of Tsushima'", GDC 2021. https://www.youtube.com/watch?v=Ibe1JBF5i5Y and https://gdcvault.com/play/1027214/Advanced-Graphics-Summit-Procedural-Grass
- Sanders, "Between Tech and Art: The Vegetation of Horizon Zero Dawn", GDC 2018. https://www.youtube.com/watch?v=wavnKZNSYqU
- Guerrilla, "Decima Engine: Visibility in Horizon Zero Dawn", 2017 (abstract). https://www.guerrilla-games.com/read/decima-engine-visibility-in-horizon-zero-dawn
- McLaren, "Adventures with Deferred Texturing in Horizon Forbidden West", GDC 2022. https://d3d3g8mu99pzk9.cloudfront.net/JamesMcLaren/AdventuresWithDeferred_McLaren_James.pptx and https://guerrilla-games.com/read/adventures-with-deferred-texturing-in-horizon-forbidden-west
- Haar and Aaltonen, "GPU-Driven Rendering Pipelines", SIGGRAPH 2015. https://advances.realtimerendering.com/s2015/aaltonenhaar_siggraph2015_combined_final_footer_220dpi.pdf
- Jansson, "GPU-driven rendering with mesh shaders in Alan Wake 2", Digital Dragons 2024. https://presentations.remedy.fi/gpu-driven-rendering-with-mesh-shaders-in-alan-wake-2-dd2024.ppsx
- Wihlidal, "Optimizing the Graphics Pipeline with Compute", GDC 2016. https://gdcvault.com/play/1023109/Optimizing-the-Graphics-Pipeline-With and https://www.slideshare.net/gwihlidal/optimizing-the-graphics-pipeline-with-compute-gdc-2016
- gamedev.net thread on the Frostbite talk. https://gamedev.net/forums/topic/677240-per-triangle-culling-gdc-frostbite/5282984/
- Widmark, "Terrain in Battlefield 3", GDC 2012. https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc12-terrain-in-battlefield3.pdf
- Karis, Stubbe and Wihlidal, "A Deep Dive into Nanite Virtualized Geometry", SIGGRAPH 2021. https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf

Engine documentation.

- Epic, Nanite Foliage. https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage
- Epic, Unreal Engine 5.7 announcement. https://www.unrealengine.com/news/unreal-engine-5-7-is-now-available
- Epic, Unreal Engine 5.7 release notes. https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-7-release-notes
- Epic, Working with Nanite-enabled content. https://dev.epicgames.com/documentation/en-us/unreal-engine/working-with-naniteenabled-content
- Epic, Impostor Baker plugin. https://dev.epicgames.com/documentation/unreal-engine/impostor-baker-plugin-in-unreal-engine
- Puget Systems on Unreal 5.6. https://www.pugetsystems.com/blog/2025/06/19/unreal-engine-5-6-faster-open-worlds-smoother-animation-better-icvfx/
- SpeedTree runtime LOD. https://docs.unity.com/en-us/speedtree-runtime-sdk/10/level-of-detail
- Unity LODGroup cross-fade. https://docs.unity.com/en-us/engine/current/script-reference/unityengine/lodgroup/crossfadeanimationduration
- AMD GPUOpen, procedural grass with mesh shaders. https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/
- Bevy 0.20.1 example `manual_material.rs`. https://github.com/bevyengine/bevy/blob/v0.20.1/examples/shader_advanced/manual_material.rs
- Bevy's occlusion culling documentation links Kruszewski's "Two-pass occlusion culling". https://medium.com/@mil_kru/two-pass-occlusion-culling-4100edcad501

Crate source, read locally (the docs.rs pages carry the same files).

- bevy_pbr 0.20.1, `src/material.rs`, `src/render/mesh.rs`, `src/render/mesh_preprocess.wesl`, `src/render/light.rs`, `src/lib.rs`. https://docs.rs/crate/bevy_pbr/0.20.1/source/
- bevy_core_pipeline 0.20.1, `src/mip_generation/experimental/depth.rs` and `downsample_depth.wesl`, `src/schedule.rs`. https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/
- bevy_material 0.20.1, `src/lib.rs`. https://docs.rs/crate/bevy_material/0.20.1/source/
- bevy_render 0.20.1 as forked in `third_party/bevy_render`, `src/occlusion_culling/mod.rs` and `src/batching/gpu_preprocessing.rs`.
- bevy_light 0.20.1, `src/lib.rs`. https://docs.rs/crate/bevy_light/0.20.1/source/
- wgpu 30.0.1, `src/api/render_pass.rs`. https://docs.rs/crate/wgpu/30.0.1/source/
- wgpu-types 30.0.1, `src/features.rs`, `src/limits.rs`, `src/instance.rs`. https://docs.rs/crate/wgpu-types/30.0.1/source/
- wgpu-hal 30.0.1, `src/metal/command.rs`, `src/metal/adapter.rs`, `src/vulkan/adapter.rs`, `src/dx12/adapter.rs`. kjk's copy in `third_party/wgpu-hal` changes only the Vulkan swapchain (`third_party/README.md`). https://docs.rs/crate/wgpu-hal/30.0.1/source/
- wgpu-core 30.0.1 as forked in `third_party/wgpu-core`, `src/indirect_validation/draw.rs` and `src/device/resource.rs`.
- meshopt 0.7.0 and its vendored meshoptimizer 1.3, `src/simplify.rs`, `src/clusterlod.rs`, `vendor/src/meshoptimizer.h`, `vendor/demo/clusterlod.h`. https://docs.rs/crate/meshopt/0.7.0/source/ and https://github.com/zeux/meshoptimizer

kjk notes and plans.

- The grass note, `docs/research/2026-12-12-youtube-grass-technique.md`.
- The rock rendering note, `docs/research/2026-12-13-rock-rendering.md`.
- The flora techniques note, `docs/research/2026-12-13-flora-techniques.md`.
- The performance plan of 2026-12-16. https://github.com/kjk-engine/roadmap/issues/41#issuecomment-7787500633
- Commit `7a4825d62` on `remaster/flora-perf`.
