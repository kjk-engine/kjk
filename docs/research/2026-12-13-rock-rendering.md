# Rock and cliff rendering without hand remodelling

Research note, 2026-12-13. The question is how to make KOTOR's rocks and cliffs look excellent in kjk without remodelling every mesh by hand. Only techniques that kjk can build on wgpu 30 (Metal and Vulkan) count.

Each claim carries a source tag such as [S7]. "Stated" means a source says it. "Inference" means it is my own reading and has not been tested in kjk.

## Summary

The answer for kjk is neither classic tessellation nor Nanite. The best value is a stack of four things.

The first is better texturing on the existing meshes. This means world-space (triplanar) detail textures, hex tiling to hide repeats on big cliffs, and height-blended layers of moss, dust and wetness driven by the world normal and by cavity.

The second is to finish the parallax occlusion mapping that kjk already has. The parallax surface should write its own depth (pixel depth offset), so that contact shadows, SSAO, SSR and intersections with other objects follow the bumps instead of the flat polygon.

The third is an offline tool that turns a low-poly rock into a dense, displaced mesh. The tool subdivides the rock, pushes the new vertices out along the height map, welds the seams, simplifies the result to a budget with meshoptimizer, and writes a GLB override. This is the only step that gives rocks real silhouettes, and real ray-traced shadows and GI, on both Metal and Vulkan with no new GPU features.

The fourth is optional. If the offline meshes become too heavy, kjk can add cluster LOD (meshoptimizer's clusterlod, the method behind Nanite) or a runtime compute-shader tessellator such as John Hable's 2026 WebGPU design. Both run on plain compute shaders.

Hardware tessellation is not available. wgpu 30 has no hull, domain or tessellation-control stage on any backend, and WebGPU has none either [S1][S4][S5]. Compute-shader tessellation replaces it and is now the documented state of the art: Nanite Tessellation (Unreal 5.4) is a compute and software-raster system, and Hable's SIGGRAPH 2026 talk shows a full adaptive tessellator in vanilla WebGPU [S9][S10][S11].

Nanite-style cluster LOD does not add detail by itself. It only draws detail that already exists in a high-poly source. KOTOR's rocks have a few hundred triangles, so cluster LOD helps only after step three has created dense meshes [S11][S12].

Displacement micromaps are NVIDIA-only. The Vulkan extension is provisional and already deprecated, and Metal has no equivalent [S24][S25].

## What wgpu 30 offers

### No hardware tessellation

wgpu-types 30.0.1 has no tessellation feature flag. A search of the wgpu, wgpu-types, wgpu-hal and naga 30 sources for "tessellat" finds nothing (Stated, read from the crates in the local cargo registry [S1]). naga's `ShaderStage` enum lists Vertex, Task, Mesh, Fragment, Compute and the ray tracing stages, and no hull or domain stage [S4]. The WebGPU specification defines only vertex, fragment and compute shader stages [S5].

Metal itself has tessellation. In Metal a compute kernel writes the tessellation factors, a fixed tessellator splits the patch, and a "post-tessellation vertex function" places the new vertices [S6]. wgpu does not expose this path, so kjk cannot use it without patching wgpu-hal (Inference).

### Mesh shaders

`Features::EXPERIMENTAL_MESH_SHADER` exists in wgpu 30. Its documentation lists Vulkan (with VK_EXT_mesh_shader), DX12 and Metal, and says "Naga is only supported on vulkan. On other platforms you will have to use passthrough shaders" [S1].

The source tells a slightly newer story. naga 30.0.1 contains an MSL mesh shader writer (`back/msl/mesh_shader.rs`, 438 lines), and wgpu-hal's Metal device builds a `MTLMeshRenderPipelineDescriptor` from naga Task and Mesh stages [S3][S2]. The MSL backend refuses mesh shaders below MSL 3.0 [S3]. wgpu-hal enables mesh shaders on Metal for the Metal3, Apple7 or Mac2 GPU families, and never on virtual devices [S2].

Inference. WGSL mesh shaders may already compile to Metal through naga in wgpu 30, even though the feature documentation still says otherwise. A small test in kjk would settle it. Until then, kjk should plan for passthrough MSL on Metal.

### Indirect draws and compute

`MULTI_DRAW_INDIRECT_COUNT` is listed for DX12 and Vulkan 1.2 only, and wgpu-hal's Metal adapter does not set it [S1][S2]. Plain `draw_indirect` and `dispatch_workgroups_indirect` work everywhere. Hable's compute tessellator runs on "vanilla WebGPU (no extensions)" with 14 compute passes and ordinary indirect draws [S10].

`TEXTURE_INT64_ATOMIC` (needed for Nanite-style software rasterization) is listed for Vulkan with VK_EXT_shader_image_atomic_int64, DX12 SM 6.6 and Metal with MSL 3.1 [S1]. Bevy's meshlet renderer requires it and says it works "only on the Vulkan and Metal backends" [S13].

### Ray queries and procedural geometry

The `EXPERIMENTAL_RAY_QUERY` documentation in wgpu-types lists only Vulkan [S1]. The Metal backend sets the flag when the device supports ray tracing from render pipelines, on macOS 15 or newer [S2]. This matches kjk's experience that ray queries work on Metal.

wgpu 30 can build bottom-level acceleration structures from AABBs as well as triangles (`BlasGeometries::AabbGeometries`), and the Metal backend maps them to `MTLAccelerationStructureBoundingBoxGeometryDescriptor` [S1][S2]. naga writes `GenerateIntersection` for both MSL and SPIR-V [S3].

Inference. kjk could ray-trace a displaced surface without tessellating it. Each rock triangle would get an AABB that bounds its displaced prism, and the shader would march the height field inside the box and report the hit. This is the idea behind tessellation-free displacement for ray tracing [S23]. It has not been tested in kjk.

### Depth written by the fragment shader

WGSL has `@builtin(frag_depth)` on all backends, so parallax can write the depth of the parallax surface [S5]. naga also accepts `@early_depth_test(...)` with a conservative-depth mode. It writes SPIR-V `DepthGreater`, `DepthLess` or `DepthUnchanged` for Vulkan [S3]. The MSL backend writes `depth(any)` for frag_depth and emits no conservative qualifier [S3].

Inference. On Vulkan, a parallax shader that only pushes depth away from the camera can keep early depth testing. On Metal, writing frag_depth turns early depth testing off for that draw, so a depth prepass matters more there.

## Hardware tessellation and its compute replacements

### What it does

Hardware tessellation splits each triangle into many smaller ones on the GPU, and a displacement map then moves the new vertices. The result is real geometry. Silhouettes, shadow maps, contact shadows and depth all follow the displaced shape.

Games shipped with it for years. Hable lists Gears of War 2 and Halo Reach, and Call of Duty Ghosts used tessellation with Catmull-Clark subdivision (Stated [S9], citing Brainerd 2014).

### Limits of the hardware path

The tessellator caps each edge at 64 segments, and its pattern wobbles as factors change. Hable says DX11 tessellation is symmetric, has no clean edge loops, and moves in a "bouncy" way that shows as wobble under displacement [S9][S10]. Every render pass that draws the mesh (G-buffer, each shadow cascade) tessellates it again. Hable measured OpenSubdiv's hardware path at 2.51 ms per million triangles for a lit pass plus four shadow passes, against 0.81 ms for his compute path, which tessellates once (RTX 3070) [S9].

UV seams crack under displacement. Hable calls welding across UV and material seams a "fundamental limitation with hardware tessellation" [S9].

### Compute replacements

**Khoury, Dupuy and Riccio (GPU Zen 2, 2019).** This chapter refines each triangle by longest-edge bisection, with each sub-triangle stored as an integer key [S7]. Three compute or draw kernels update the keys, cull them against the frustum and draw an instanced grid per key. The chapter states it is crack-free for target edge lengths under 16 pixels. On a GTX 1080 at 1080p, a displaced terrain targeting 10-pixel edges cost 0.042 ms for the LOD kernel and 0.184 ms to render with flat shading [S7]. The code is on GitHub [S7].

**Concurrent binary trees.** Dupuy's 2020 paper generalizes the key scheme into a tree that the GPU can split and merge in parallel [S8]. Unity used it for large terrain in the SIGGRAPH 2021 Advances course [S8]. Hable notes that its splits cascade, so edges depend on each other [S9].

**Nanite Tessellation (Unreal 5.4, 2024).** Brian Karis describes it as "a system for dynamically tessellating meshes and displacing them," with the displacement written as a material graph [S11]. A `PatchSplit` compute pass splits large patches, and a dice pass turns patches with at most 8 segments per edge into up to 64 triangles. The rasterizer is mostly software. The user must give the maximum displacement range, which bounds the patches for frustum, occlusion and virtual shadow map culling. Sharp displacement steps can stretch triangles past a 64-pixel clamp and tear [S11]. Karis also explains why tessellation needs UV derivatives. The engine averages UV density per mesh, and he says "This won't work well for large differences in texture density across a single mesh" [S11].

**Hable's adaptive compute tessellation (2026).** This is the most useful reference for kjk. It targets "vanilla WebGPU (no extensions)," uses 14 compute passes no matter how many meshes there are, and welds positions across UV and material seams in a post-pass [S10]. Edge factors come from the angular arc length seen from the camera, which Hable finds more stable than projected screen length [S10]. It uses popless "clamped parallelogram" patterns with fractional factors [S9]. On a GTX 1050 laptop, an adaptive view of 23,560 triangles cost 0.458 ms to tessellate [S10]. On an RTX 3070, Catmull-Clark subdivision plus tessellation produced 10.6 to 15.9 million triangles in 2.0 to 3.4 ms [S10]. Its buffers are large. Capacity for 16 million triangles and vertices costs about 704 MB, and Hable says mesh shaders would reduce this [S9]. The viewers are MIT licensed [S10].

**NVIDIA RTX Mega Geometry tessellation.** The `vk_tessellated_clusters` sample tessellates and displaces adaptively each frame and builds ray tracing clusters from the result. It needs `VK_NV_cluster_acceleration_structure` for ray tracing, and only VK_EXT_mesh_shader or VK_NV_mesh_shader for rasterization [S25]. The ray tracing part is NVIDIA-only (Inference from the NV extension).

### Look on rocks

Real displaced geometry is the best possible look. Silhouettes break up, grazing angles hold their depth, and every shadow technique sees the bumps. The cost is that displacement along a smooth normal cannot create overhangs. Karis says amplification "can't change the genus of a surface" [S11], and Hable lists "no topology changes, overhangs, folds" as a limit [S9].

### Data needed

A height map per texture, which kjk already makes, and continuous or welded UVs (Stated [S9][S10]). KOTOR's rock meshes often have UV seams and tiled textures (Inference). The welding pass is therefore required, not optional.

### GPU cost

A runtime tessellator costs a fixed 0.2 to 0.5 ms on a small GPU plus raster time for the extra triangles [S10]. It also needs a large preallocated output buffer [S9].

### On wgpu

Compute tessellation works on both Metal and Vulkan with no extra features, because it is plain compute plus indirect draws [S10]. Mesh shaders would cut memory but are experimental, and Metal may need passthrough MSL (see above).

## Virtualized geometry and cluster LOD

### What it does

Nanite splits a dense mesh into clusters of about 128 triangles. It simplifies groups of clusters again and again into a directed graph, and at runtime it picks, per area, the coarsest clusters whose error is under a pixel [S12]. Small triangles go to a compute software rasterizer [S12].

meshoptimizer ships `clusterlod.h`, an MIT-licensed reference that does the same preprocessing. It builds meshlets, partitions them, locks group borders so no gaps appear, simplifies each group to half, and keeps error monotonic up the graph [S15]. Its header says it is "intended to either be used as is, or as a reference for implementing similar functionality in your engine" [S15].

Bevy 0.20.1 has an experimental meshlet renderer built on the same ideas. It requires `TEXTURE_INT64_ATOMIC`, `TEXTURE_ATOMIC`, `SHADER_INT64`, `SUBGROUP`, `DEPTH_CLIP_CONTROL` and `IMMEDIATES`, and works only on Vulkan and Metal [S13]. Its materials cannot change the vertex shader, must be opaque, must not use automatic derivatives, and must not use normal maps baked from high-poly meshes. MSAA must be off [S13]. JMS55, its author, measured 3,092 Stanford bunnies (144,042 triangles each) at 2.78 ms on an RTX 3080 in Bevy 0.14 [S14].

### Does it help low-poly rocks

No, not on its own. Cluster LOD chooses among detail levels of a mesh that already has the detail. A 300-triangle rock gives it nothing to choose from (Inference, from how the method works [S12][S15]). Bevy's meshlet notes say to "use the high-poly geometry directly and skip the normal map" [S13], which assumes high-poly geometry exists.

It becomes useful after kjk creates dense rocks offline (see the offline section). It then keeps the triangle count on screen bounded and gives seamless LOD.

### On wgpu

Bevy proves cluster LOD runs on wgpu Metal and Vulkan [S13]. Bevy's renderer is not a drop-in for kjk, because kjk's room shader (lightmaps, POM, KOTOR material rules) needs its own vertex and fragment logic, and Bevy's meshlet path forbids custom vertex shaders and derivatives [S13] (Inference). The practical route is to use meshoptimizer's clusterlod offline and draw the chosen clusters with kjk's own pipeline, with LOD selection in a compute pass.

## Parallax occlusion mapping and its relatives

### What they do

All of these trace the view ray through a height field in the fragment shader and shade the point where the ray hits. The polygon stays flat.

- **Parallax occlusion mapping (POM).** Tatarchuk's I3D 2006 paper marches the ray in linear steps, picks the step count from the view angle, and adds soft self-shadowing by marching toward the light [S16]. kjk already uses this, with 8 to 32 steps, up to 96 for deep maps, and a 12-step shadow trace (read from `crates/game/src/odyssey.wesl`).
- **Relief mapping.** Policarpo, Oliveira and Comba (I3D 2005) use a linear search followed by a binary search for an exact hit [S17].
- **Cone step mapping and relaxed cone stepping.** A precomputed cone map stores, per texel, how far a ray can safely jump. Relaxed cone stepping lets the ray overshoot slightly and then binary-searches. The authors show 15 cone steps plus 6 binary steps removing the artefacts of plain cone stepping [S18][S19]. The cone map is an extra texture baked offline.
- **Quadtree displacement mapping.** Drobot (GPU Pro, 2010) uses the height map's maximum mip chain as a quadtree to skip empty space. It also introduced height-based layer blending. I did not find a free copy to check, so this entry is not verified against the chapter.
- **Silhouettes.** Oliveira and Policarpo's 2005 report extends relief mapping to curved surfaces and discards fragments where the ray leaves the surface, which gives a bumpy silhouette [S17]. Shell and prism methods extrude each triangle into a volume and trace inside it, which also gives silhouettes but needs extra geometry. These work on smooth curved meshes and break on sharp corners (Inference).
- **Pixel depth offset.** The fragment shader writes the depth of the parallax hit point instead of the polygon's depth. Unity's HDRP POM node outputs "the offset to apply to the depth buffer to produce the illusion of depth" [S22]. Every depth-based effect then sees the bumps: SSAO, contact shadows, SSR, soft particles, and intersections with grass, characters and decals.

### How far POM goes on cliffs at grazing angles

POM is strong head-on and weak at grazing angles. Unreal's UE3 POM page says that at oblique angles "the ray tracing is often not precise enough" [S22b]. The ray crosses many texels, so steps must grow, or the result stair-steps and swims (Inference, consistent with kjk's own wall and graze constants in `odyssey.wesl`).

On cliffs, three things go wrong (Inference).

1. The silhouette stays polygonal. A cliff edge seen against the sky is still the original straight edge.
2. Shadow maps and ray-traced shadows from other objects fall on the flat polygon. POM's own light march can shadow the bumps of the same surface, but a bump cannot shadow a neighbouring polygon.
3. Depth of 18 cm, as on the kjk landing pad, reads well. Depth of a metre on a cliff, which real cliffs need, stretches the texture at corners and makes the flat polygon obvious.

POM is therefore the right tool for centimetre to decimetre detail on rocks: cracks, strata and pebbles. It is not the tool for metre-scale shape.

### Data needed and cost

A height map, which kjk has. Relaxed cone stepping also needs a cone map baked once per height map [S18]. Cost scales with steps times pixels. For full-screen cliffs at 4K this is the largest cost of the material (Inference).

### On wgpu

All of it works on both backends. frag_depth is core WGSL [S5]. On Metal, writing depth disables early depth testing, as noted above.

## Offline displaced meshes from the low-poly rock

### What it does

A tool runs once per room. It finds rock and cliff faces, subdivides them, smooths them a little (for example Phong or PN-style smoothing, which Hable uses for his compute tessellator [S10]), and moves every new vertex out along the smoothed normal by the height map. It then welds seams, simplifies the result to an error target with meshoptimizer, and writes a GLB override that kjk already knows how to load.

This is the same pipeline as runtime tessellation, done once and stored. Hable's talk argues the disk cost of displacement is small: a 2K height map encoded his 5.45 million triangle Suzanne in 1.19 MB [S9]. The baked dense mesh costs more, roughly 5 bytes per triangle compressed by his baseline [S9].

### Problems to solve

- **UV seams.** Adjacent faces may sample different parts of the texture. The tool must displace seam vertices once and share them, or sample height in world space (Inference, matching Hable's welding [S10]).
- **Tiled textures.** A rock texture tiled four times gives the same bumps four times. Mixing a world-space macro height layer breaks this up (Inference).
- **Room meshes.** KOTOR bakes rocks into room meshes, so the tool must find rock faces by texture name and leave walkable floors alone, or walkmesh and visual ground will disagree (Inference).
- **Lightmaps.** A new mesh needs new lightmap UVs and a new bake. kjk has a GPU lightmap baker with 3 bounces, so this is a tool run, not hand work.
- **Hand work.** The tool needs no modelling. An artist only marks displacement depth per texture and fixes rare failures.

### AI and procedural detail

kjk already makes high-resolution AI repaints with height maps. The same height maps drive this displacement. Procedural detail (fractal noise, strata following world height) can add metre-scale shape that a tiled texture cannot provide (Inference). This step can also be done in Blender with a subdivision and displace modifier, then simplified, if a scripted pipeline is preferred.

### Look on rocks

The same as runtime tessellation at the chosen density: real silhouettes, real shadows from every source, and correct ray-traced shadows, reflections and GI because the BLAS holds the real shape. Close up, the density is fixed, so very close views still rely on POM or normal maps for the finest detail (Inference).

### Cost and wgpu

Runtime cost is only more triangles and memory. A cliff at 200,000 triangles is cheap for any GPU from the last eight years (Inference). It needs no new wgpu features, and works the same on Metal and Vulkan. If triangle counts grow, cluster LOD from the previous section keeps them in check.

## Triplanar texturing, macro and micro detail, and anti-tiling

### What they do

- **Triplanar mapping** samples a texture three times, projected along the world X, Y and Z axes, and blends by the surface normal. Geiss introduced it for procedural terrain in GPU Gems 3 chapter 1 [S26]. It removes UV stretching on cliffs, which matters for KOTOR rocks with stretched UVs (Inference). Normal maps need a correct swizzle per axis.
- **Macro and micro detail** layers a large, low-frequency texture (colour variation, broad dents over tens of metres) with a small tiling detail normal and height texture seen only close up. kjk already has a detail normals module (`crates/game/src/detail_normals.rs`).
- **Stochastic and hex tiling** hide repetition. Heitz and Neyret (HPG 2018) blend random tiles on a triangle grid and keep the texture's histogram with a Gaussian transform [S27]. Burley (JCGT 2019) replaces the costly preprocessing with per-channel lookup tables and suggests exponentiated weights to reduce ghosting [S28]. Mikkelsen (JCGT 2022) makes a practical hex-tiling version, focused on normal maps, with random rotation per tile and three samples per texture in blend areas [S29].

### Look on rocks

These do not add depth. They remove the two most visible faults of old rocks on large cliffs: stretched textures and obvious repeats (Inference). They combine well with POM and with displaced meshes.

### Data and cost

A few detail textures, shared across many rocks. Triplanar costs three samples per texture, and hex tiling three samples in blend areas [S29]. Triplanar POM costs three ray marches and is expensive (Inference). A cheaper choice is to POM only the dominant projection.

### On wgpu

Plain fragment shader work on both backends.

## Height-blended material layers

### What they do

A rock shader blends extra layers by rules: moss and dust on faces whose world normal points up, wetness in low areas or after rain, dirt and darkening in crevices. Blending by the height map instead of a soft fade gives crisp, natural borders, where moss fills cracks first.

### Shipped games

- Naughty Dog's SIGGRAPH 2016 talk "The Technical Art of Uncharted 4" lists "Moss Shading" among its features [S30]. The slide text was not readable in my fetch, so I cannot state its method.
- CD Projekt Red's GDC talk on REDengine 3 terrain (The Witcher 3) argues for moving away from linear blending of terrain layers [S31].
- Activision's SIGGRAPH 2023 Advances talk on Call of Duty terrain blends layers through artist-painted reveal maps [S32].
- For Horizon Forbidden West I found only a secondary source. A Guerrilla art director said on social media that rocks use a shader network that takes local ecotope, erosion, moss, lichen and dust into account [S33]. No primary talk was found.
- For Red Dead Redemption 2, The Last of Us Part II, Ghost of Tsushima and the Star Wars Jedi games, I found no primary talk on rock material layering. Their methods are not documented here.

### Data needed

World normal (free), the height map (kjk has it), and a cavity or AO term. kjk's lightmap baker could bake a per-vertex or per-texel cavity and curvature term once per room (Inference). Each layer needs its own small texture set, shared across rooms.

### Cost and wgpu

A few texture samples and blends per pixel. Plain shader work on both backends.

## Small-scale shadows and occlusion

- **Screen-space shadows.** Bend Studio's method marches the depth buffer toward the light to catch small shadows that shadow maps miss. Days Gone was the first title to use it for sun shadows, and Bend published the SIGGRAPH 2023 slides and code [S34]. kjk already has screen-space contact shadows. With pixel depth offset, they would also catch the bumps of POM surfaces (Inference).
- **Ray-traced shadows on displaced or POM surfaces.** With a displaced mesh, ray queries are correct with no extra work. With POM, the shadow ray starts from the flat surface, so kjk should start the ray from the parallax hit point and keep POM's own light march for self-shadowing (Inference). The AABB procedural route described in the wgpu section would give exact ray-traced displacement without extra triangles, in the spirit of Thonat et al. [S23], but it is untested.
- **Bent normals and specular occlusion.** Jimenez et al. (Activision, 2016) approximate visibility from a bent normal and an AO cone, and derive specular occlusion from it [S35]. XeGTAO, an MIT implementation, reports that the bent normal adds about 25% to the AO cost [S36]. For rocks, a bent normal and AO baked offline from the height map is nearly free at runtime and stops crevices from showing sky reflections (Inference).

All of these work on both backends. The ray-traced parts use `EXPERIMENTAL_RAY_QUERY`, which kjk already uses on both.

## Newer techniques

- **Displacement micromaps.** NVIDIA's `VK_NV_displacement_micromap` adds subdivided, displaced triangles to a ray tracing acceleration structure. It is "a provisional extension," depends on `VK_EXT_opacity_micromap`, and is deprecated in favour of `VK_NV_cluster_acceleration_structure` [S24]. NVIDIA archived its displacement micromap sample in January 2025 and says Mega Geometry "supercedes displaced Micro-Meshes" [S24b]. Metal has no equivalent that I found. wgpu exposes neither. It is not usable for kjk.
- **RTX Mega Geometry and clustered acceleration structures.** Vulkan exposes it through an NV extension [S25]. Microsoft announced clustered geometry for DirectX as a preview in October 2026 [S37]. It is not in wgpu and not on Metal.
- **Tessellation-free ray-traced displacement.** Thonat et al. (SIGGRAPH Asia 2021, Adobe) build a displacement-specific acceleration structure on the base mesh and avoid tessellation [S23]. A follow-up, RMIP, appeared at SIGGRAPH Asia 2023 [S23]. The idea maps to wgpu's AABB acceleration structures on both backends (Inference).
- **Neural materials.** Zeltner et al. (SIGGRAPH 2024) decode layered materials with small neural networks and report shaders over ten times faster than the layered originals [S38]. This speeds up complex shading. It does not add geometry, and it is a research system (Inference).
- **Gaussian splats and point detail.** I found no published game technique that uses splats for rock detail on meshes. They do not fit lightmaps, shadow maps or ray queries in kjk (Inference).
- **Signed distance field detail.** No shipped technique for rock surface detail was found. Not recommended.
- **Mesh shader and work graph tessellation.** Mesh shaders could replace the large buffers of compute tessellation [S9]. Work graphs are a DX12 feature and are not in wgpu (Inference).

## Comparison table

| Technique | Look on rocks | Art or data needed | GPU cost | wgpu Metal | wgpu Vulkan | Fits kjk's low-poly rocks |
|---|---|---|---|---|---|---|
| Hardware tessellation with displacement | Real silhouettes and shadows | Height maps, welded UVs | Medium, repeated per pass | Not exposed | Not exposed | No, not available |
| Compute adaptive tessellation (Khoury, Hable) | Real silhouettes, adaptive density | Height maps, welding pass | 0.2 to 0.5 ms base plus raster, large buffers | Yes, plain compute | Yes, plain compute | Yes, the best runtime option |
| Mesh shader tessellation | Same as compute | Same | Lower memory than compute | Experimental, maybe passthrough MSL | Experimental, VK_EXT_mesh_shader | Later, when stable |
| Nanite-style cluster LOD | Only as good as the source mesh | A dense source mesh | Moderate fixed overhead | Yes (Bevy proves it) | Yes | Only after densifying |
| Nanite Tessellation (as published) | Excellent | Height via material graph | High engineering cost | Rebuild on compute | Rebuild on compute | Too big a project |
| Parallax occlusion mapping | Good depth head-on, flat silhouettes, weak at grazing | Height maps | 8 to 96 steps per pixel | Yes | Yes | Yes, already in kjk |
| Relief or relaxed cone stepping | Fewer artefacts than POM at the same steps | Height plus baked cone map | Lower than POM for the same quality | Yes | Yes | Yes, an upgrade |
| Pixel depth offset | Effects follow the bumps | None | Loses early depth on Metal | Yes | Yes, with conservative depth | Yes, high value |
| Offline displaced mesh | Real silhouettes, correct RT | Height maps, a tool, relight | More triangles and memory | Yes | Yes | Yes, the best for silhouettes |
| Triplanar and hex tiling | No stretching, no repeats | A few detail textures | Two to three times the samples | Yes | Yes | Yes, high value |
| Height-blended layers | Moss, dust and wetness that sit in the rock | Layer textures, cavity bake | A few samples | Yes | Yes | Yes, high value |
| Screen-space shadows | Small contact shadows | None | Low | Yes | Yes | Already in kjk |
| Bent normals and specular occlusion | Darker, correct crevices | Offline bake from height | Very low if baked | Yes | Yes | Yes |
| AABB ray-traced displacement | Exact RT shadows on displacement | Height maps, AABB bounds | High per ray | Yes (AABB BLAS and ray query) | Yes | Possible, untested |
| Displacement micromaps | Exact RT displacement | Micromap bake | Low on NVIDIA hardware | No | Not in wgpu, NVIDIA only, deprecated | No |
| Neural materials | Faster complex shading | Training per material | Low per pixel | Possible | Possible | No, not about shape |

## Recommended stack for kjk's Ultra preset

The steps are in order of value for effort. Each step stands on its own.

1. **Pixel depth offset for the existing POM.** The parallax shader writes the depth of its hit point. On Vulkan it should declare that depth only moves away from the camera, so early depth testing stays on. On Metal, the depth prepass should carry the same offset. This makes contact shadows, SSAO, SSR and grass contact follow the bumps. It needs no new art.

2. **World-space detail and anti-tiling on rock textures.** kjk adds triplanar sampling for cliff faces with steep normals, a macro colour and height layer to break up large cliffs, and hex tiling for detail normals. It needs a small set of rock detail textures and a per-texture flag in the existing data files.

3. **Height-blended layers.** Moss and dust on upward faces, darkening and dirt in cavities, and wetness where the remaster's wet-floor system already applies. The layer border follows the height map. It needs a cavity and curvature bake per room from the lightmap baker, and a few shared layer textures.

4. **Baked bent normals and specular occlusion from height maps.** One offline pass per height map. It stops sky reflections inside cracks and makes POM recesses look deeper. It needs only a tool run.

5. **Offline displaced meshes for cliffs and large rocks.** A tool subdivides rock faces, displaces them by the height map plus a macro layer, welds seams, simplifies with meshoptimizer, writes GLB overrides and rebakes lightmaps. Start with the rocks the camera sees against the sky. This is the step that fixes silhouettes, and it makes ray-traced shadows and GI correct. It needs the tool, per-texture displacement depths, and a check that walkable floors stay untouched.

6. **Relaxed cone stepping instead of linear POM steps.** It needs a cone map baked per height map, and it cuts the steps needed at grazing angles on cliffs.

7. **Cluster LOD for the dense meshes, only if needed.** If step 5 makes rooms too heavy, kjk preprocesses the overrides with meshoptimizer's clusterlod and selects clusters in a compute pass. It needs no new GPU features for hardware rasterization of clusters.

8. **Runtime compute tessellation, only for extreme close-ups.** If very close views still look faceted after step 5, kjk can port Hable's vanilla WebGPU tessellator, which is MIT licensed. It needs a welding pass, a large output buffer and per-material displacement passes.

Steps to skip: hardware tessellation (not in wgpu), displacement micromaps (NVIDIA only and deprecated), a full Nanite Tessellation clone (too much work for KOTOR's scale), neural materials, and splat-based detail.

## The rock system

This section turns the recommended stack into a system for every area of both games. It follows the flora system (https://github.com/kjk-engine/roadmap/issues/34). Each rock texture and each area gets a data file, the engine holds no texture or area names, and Classic lighting draws KOTOR's rocks exactly as today. The count it relies on is in `~/perso/kjk-support/rock-system`, whose README gives the method and the tables.

### What the count found

KOTOR has 37 rock textures and KOTOR 2 has 46. Two of them, `m36_rock` and `m36_rockwall2`, are the same Korriban art in both games, so the system has 81 different rock textures to set up. The games also have 34 rocky ground textures, such as riverbeds and stony dirt, where characters walk.

The rock near the player is concentrated on a few planets. Malachor V has about 215,000 m² of it, KOTOR's Korriban about 215,000 m², KOTOR 2's Korriban about 171,000 m², Dxun about 159,000 m² and the Unknown World about 126,000 m². Tatooine has only about 16,000 m², because the Dune Sea is mostly sand. Kashyyyk has no rock texture in its rooms at all.

A few textures carry most of the rock. The 15 largest rock textures cover about three quarters of all the rock near the player in both games. Almost all rocks are part of the room meshes. Only small rubble and rock piles are separate placeables, with 167 to 734 triangles each.

### The data files

The rock system adds a folder `rocks` to the remaster folder (the folder that `KJK_REMASTER` names), next to `looks`, `lights` and `flora`. In the remaster repository it is `remaster/rocks`. A texture is part of the rock system only because a file for it exists there. An area or a texture without a file is drawn as today.

**One file per rock texture**, `rocks/textures/<texture>.toml`. It says how that texture behaves wherever it is used. It holds these settings.

- `height` names the height map. By default it is `<texture>_h` in the game's override folder, where the Nar Shaddaa slice already puts its height maps, so the existing parallax reads it unchanged.
- `relief` is how deep the black of the height map lies under the surface, in metres. Today `parallax_depth` sets this once for a whole area in the look file. A cliff needs a deeper relief than a pebble floor, so the rock file sets it per texture, and the look file's value stays the default for other textures.
- `displace` is how far the offline tool of step 5 pushes the surface out, in metres, and `macro` names the large-scale height layer that it adds. A texture with `displace = 0` is never displaced.
- `walkable = true` marks a rocky ground texture. Such a texture takes the texturing and the layers, but it is never displaced, so the floor where characters walk never moves.
- `triplanar` turns world-space projection on or off, with the slope from which it starts and the size of its tiles. `hex_tiling` turns the anti-repeat tiling on or off.
- `detail` names a shared detail set in `rocks/detail/` (for example a fine granite or a layered sandstone).
- `layers` lists the layers the texture takes and how strongly. A sandstone cliff might take dust and dirt and no moss.
- `painted_plants` names a mask of the parts of the colour map that are painted plants, not rock. `dxn_clif2` and `dxn_clif4` need it. Those parts stay flat in the height map and are never displaced.

**One file per area**, `rocks/areas/<area>.toml`. It sets the layers for the whole area: how much moss, dust, wetness and dirt, their colour, and the slope and height at which they grow. An area can say `same_as = "401dxn"`, as Dxun's flora file does. Dxun would be wet and mossy, Tatooine dusty, and Korriban dry and dark in its cracks. The area file only tunes the layers. It never turns a layer on for a texture whose own file leaves it out.

**Shared art** lives beside the files. `rocks/layers/` holds the layer textures (moss, dust, wet streaks and dirt). `rocks/detail/` holds the detail sets. Displaced room meshes from step 5 go into `rooms/<room>.glb`, where the slice already puts room overrides.

Each game has its own remaster folder, as each slice does today. `m36_rock` and `m36_rockwall2` therefore get one file in each game's folder, with the same content.

A small example of a texture file:

```toml
# rocks/textures/dxn_clif3.toml
relief = 0.25
displace = 0.6
macro = "cliff_folds"
triplanar = { from_slope = 50, tile_m = 4.0 }
hex_tiling = true
detail = "wet_granite"
layers = { moss = 1.0, wet = 1.0, dirt = 0.5 }
```

And an area file:

```toml
# rocks/areas/401dxn.toml
moss = { amount = 0.7, colour = [0.22, 0.30, 0.12], up_slope = 35 }
wet = { amount = 0.6 }
dirt = { amount = 0.4 }
```

### The eight steps in the system

Before any step, the engine needs the loader. It reads `rocks/textures` and `rocks/areas` when an area loads, gives each rock texture's material its settings, and does nothing when `KJK_REMASTER` is not set or the lighting is Classic. It is small engine work in `remaster.rs` and `material.rs`, next to the flora file's reader.

The steps are built in the order below. Each one is judged on the first test area before the next one starts.

1. **Parallax that writes its own depth.** Engine work only, in the room shader and the depth prepass. It needs no art and no data. The rock file's `relief` replaces the area-wide depth for rock textures. It also helps the flora, because grass contact shadows and ambient occlusion then follow the rock's relief at the foot of a cliff.
2. **Triplanar texturing, a macro layer and hex tiling.** Engine work in the room shader. Art is a small set of detail textures (`rocks/detail/`) and two or three macro height and colour textures shared by every area. Data is the texture files' `triplanar`, `hex_tiling`, `detail` and `macro` settings.
3. **Moss, dust, wetness and dirt layers.** Engine work in the room shader. Art is the shared layer textures (`rocks/layers/`). Data is the area files and the texture files' `layers`. Tool work is a cavity and curvature term per room. The lightmap baker (`crates/launcher/src/detail_bake.rs`) can write it once per room, next to the lightmaps. The wet layer reuses the remaster's wet surfaces, so it follows the same rain that already wets Nar Shaddaa.
4. **Bent normals and darker reflections in crevices.** Tool work only: a pass over each height map that writes a bent normal and an occlusion map beside it. The shader reads them where it already reads the height map.
5. **Displaced meshes for cliffs and large rocks.** This is the largest step. It needs a tool that reads a room with `kjk export-room`, finds the faces of textures whose files have `displace` above 0, subdivides and displaces them by the height map and the macro layer, welds the seams, reduces the result with meshoptimizer and writes `rooms/<room>.glb`. The tool must check that no walkable face moves, as the slice's export already reports the floor's change. The area is then baked again. Art is the macro layers and the height maps of the displaced textures. On Dxun, 401dxn's bake would be made again with the new rocks, and 402dxn would get its first bake.
6. **Relaxed cone stepping.** Tool work (a cone map baked beside each height map) and engine work (the parallax loop). It needs no new art.
7. **Cluster LOD**, only if step 5 makes rooms too heavy. Tool work with meshoptimizer's cluster LOD and engine work for a selection pass.
8. **Compute tessellation**, only if close views still look faceted after step 5. Engine work, a port of Hable's tessellator.

Steps 1 to 4 make every rock texture with a file look better at once, in every area that uses it. Step 5 is per room and needs a bake, so it goes area by area.

### Where the height maps come from

There are two ways to get a height map for a rock texture.

**Painted with the remaster's texture pipeline.** This is how Nar Shaddaa's textures were made. Each texture gets a written reading, a Gemini repaint from that reading, and `hawk-tex tile`, which brings it back to the original's tone, closes the seams and writes the height, normal and roughness maps. David signs off each texture on three-way sheets. This gives the best look, because the height map matches a new, sharper colour map. It costs a reading, a repaint and a sign-off for each texture.

**Derived from the existing texture.** A tool reads the original colour map and guesses a height map from it, as the PBRify height model did for nine of Nar Shaddaa's textures. This takes minutes for all 81 rock textures. Its faults are known. A dark patch of moss or a painted shadow reads as a hole, and painted light reads as relief. That is acceptable for the centimetres of parallax, and it is not good enough for displacement, which turns each fault into a real dent in the silhouette.

Neither kind of map gives the metre-scale shape a cliff needs. A tiled 1,024-pixel texture repeats every few metres, so a cliff displaced by it alone gets the same bump many times. That shape has to come from the macro layer, a large height texture or a world-space noise sampled once across the whole cliff.

The recommendation is both, in this order. Every rock texture first gets a derived height map, so steps 1 to 4 can be judged in every area. The textures of the first test area are then repainted and get painted height maps, and only painted height maps drive displacement in step 5. Repainted textures follow the slice's rules. The repaint keeps the original's cracks and strata and invents nothing. On Dxun's cliffs, the painted plants stay plants, and the `painted_plants` mask keeps them flat.

### The first test area

The candidates were Dxun, where the flora work is, and an area with more rock textures, such as Dantooine, Tatooine or Korriban.

The count changes the question. No area has many rock textures. The most in one area is six, on Malachor V's surface. Dantooine has ten textures in KOTOR and eight in KOTOR 2, but each of its areas uses two to four of them, and its largest area has about 22,000 m² of rock near the player. Tatooine has too little rock to judge a system. What matters is how much rock a few textures cover and how much else is ready.

**The recommendation is Dxun, with the landing site (401dxn) first and the jungle (402dxn) next.** The reasons are these.

- Three cliff textures cover all of the rock in both areas, about 106,000 m² near the player. Three texture files and three painted height maps give a whole area to judge.
- The test bed is ready. 401dxn has a bake, the standard and showcase cameras exist, and the render scripts and the flora file work. Step 5 needs a new bake, and the bake of 401dxn has already been made once with room overrides.
- Rocks and plants meet there. The flora's placement rules already read the distance to rocks, and steps 1 and 3 change what the grass sees at the foot of a cliff. Building both systems in the same area catches the faults where they meet.
- Dxun tests the hardest layers first, which are moss and wetness, and the hardest textures, which mix painted plants into rock.

Dxun has two weaknesses. Its scene is dark and rainy, which hides detail, and the test bed already makes brightened copies of every picture for that reason. And it has no dry rock against an open sky, which is where step 5's silhouettes matter most.

**The second area is the Valley of the Dark Lords on Korriban** (`korr_m36aa` in KOTOR and `701kor` in KOTOR 2). Two textures, `m36_rock` and `m36_rockwall2`, cover about 89,500 m² near the player in each game. The same two files would improve both games' valley at once. The valley is dry, bright and open to the sky, so it tests dust, triplanar texturing on tall cliffs and the silhouettes of step 5. It should follow as soon as steps 1 to 3 are signed off on Dxun.

### How results are shown

Every result is shown as pictures from fixed cameras, rendered headless through machine-pool, as the Dxun test bed does.

- The test bed gets a camera list for rocks, `rock.cams`. Each area has six views: a cliff close up at eye height (2 to 3 m away), the same cliff in the third-person view, a cliff seen along its face at a grazing angle, a cliff edge against the sky, the foot of a cliff with grass, and a wide view of the area. The views are chosen from probe renders and David signs off the list before the first step, as in step 1 of the slice playbook.
- Each round renders the rock cameras, the six standard cameras and the showcase cameras, so the flora is checked at the same time.
- Each choice is shown on a three-way sheet: the original game, today, and the new version. Steps are also shown as grids, one picture per step, as the flora's step grids were. Dark Dxun pictures also get a brightened copy.
- Each round also renders the same cameras under Classic lighting. They must differ from today's Classic pictures only as much as two runs of one build do.
- `slice-tex idmap` paints each rock texture in a flat colour of its own, so one picture shows which surfaces each texture file changes.
- Step 5 is also filmed. A camera that moves past a cliff shows whether the new silhouette swims or pops, which a still picture cannot show.
- When an area's rocks are signed off, its pictures go into a viewer page, as the slice's viewer did.

### Open questions

- The six textures marked unsure in the count need one look in the game each.
- Rocky ground textures could also take displacement where nobody walks, such as a riverbed's banks. The first version never displaces them.
- Where the macro layer comes from is not settled: a world-space noise in the shader, or a height texture painted once per cliff.

## Sources

- [S1] wgpu-types 30.0.1, `src/features.rs`, read from the local cargo registry. Online copy: https://docs.rs/crate/wgpu-types/30.0.1/source/src/features.rs
- [S2] wgpu-hal 30.0.1, `src/metal/adapter.rs`, `src/metal/device.rs` and `src/metal/conv.rs`. https://docs.rs/crate/wgpu-hal/30.0.1/source/src/metal/adapter.rs
- [S3] naga 30.0.1, `src/back/msl/mesh_shader.rs`, `src/back/msl/mod.rs`, `src/back/msl/ray.rs`, `src/back/spv/writer.rs`, `src/ir/mod.rs`. https://docs.rs/crate/naga/30.0.1/source/src/back/msl/mesh_shader.rs
- [S4] naga-types 30.0.1, `ShaderStage`. https://docs.rs/crate/naga-types/30.0.1/source/src/lib.rs
- [S5] WebGPU specification (W3C). https://www.w3.org/TR/webgpu/
- [S6] Apple, Metal Programming Guide, Tessellation (archived). https://developer.apple.com/library/archive/documentation/Miscellaneous/Conceptual/MetalProgrammingGuide/Tessellation/Tessellation.html
- [S7] Khoury, Dupuy, Riccio, "Adaptive GPU Tessellation with Compute Shaders", GPU Zen 2, 2019. https://onrendering.com/data/papers/isubd/isubd.pdf and code https://github.com/jadkhoury/TessellationDemo
- [S8] Dupuy, "Concurrent Binary Trees (with application to longest edge bisection)", HPG 2020, https://diglib.eg.org/handle/10.1145/3406186 . Deliot, Dupuy, Rijnen, Yao, terrain tessellation, SIGGRAPH 2021 Advances, https://www.advances.realtimerendering.com/s2021/Siggraph21%20Terrain%20Tessellation.pdf
- [S9] Hable, "Adaptive Tessellation and Subdivision", SIGGRAPH 2026 Advances in Real-Time Rendering. https://advances.realtimerendering.com/s2026/content/Adaptive%20Tessellation%20and%20Subdivision_7.pdf
- [S10] Hable, Filmic Worlds blog, 2026: "Compute Tessellation with Clamped Parallelograms" https://filmicworlds.com/blog/compute-tessellation-with-clamped-parallelograms/ , "Adaptive Compute Tessellation" https://filmicworlds.com/blog/adaptive-compute-tessellation/ , "Adaptive Catmull-Clark Subdivision with Compute Tessellation" https://filmicworlds.com/blog/adaptive-catmull-clark-subdivision-with-compute-tessellation/
- [S11] Karis, Graphic Rants, Nanite Tessellation series, 2026. https://graphicrants.blogspot.com/2026/02/nanite-tessellation.html , https://graphicrants.blogspot.com/2026/02/nanite-reyes.html , https://graphicrants.blogspot.com/2026/03/variable-sized-work.html
- [S12] Karis, Stubbe, Wihlidal, "A Deep Dive into Nanite Virtualized Geometry", SIGGRAPH 2021 Advances. https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf (too large to fetch in this session; claims about it here come from the course page and Karis's own later posts [S11])
- [S13] Bevy 0.20.1, `bevy_pbr/src/meshlet/mod.rs` and `asset.rs`. https://docs.rs/crate/bevy_pbr/0.20.1/source/src/meshlet/mod.rs
- [S14] JMS55, "Virtual Geometry in Bevy 0.14", 2024. https://jms55.github.io/posts/2024-06-09-virtual-geometry-bevy-0-14/
- [S15] Kapoulkine, meshoptimizer `demo/clusterlod.h`. https://github.com/zeux/meshoptimizer/blob/master/demo/clusterlod.h
- [S16] Tatarchuk, "Dynamic Parallax Occlusion Mapping with Approximate Soft Shadows", I3D 2006. https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/Tatarchuk-POM-SI3D06.pdf
- [S17] Oliveira, Real-Time Relief Mapping page (Policarpo, Oliveira, Comba, I3D 2005, and the 2005 curved-surface silhouette report). https://www.inf.ufrgs.br/~oliveira/RTM.html
- [S18] Policarpo, Oliveira, "Relaxed Cone Stepping for Relief Mapping", GPU Gems 3, chapter 18. https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-18-relaxed-cone-stepping-relief-mapping
- [S19] Dummer, "Cone Step Mapping", 2006. https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/cone-steppping.pdf
- [S22] Unity HDRP, Parallax Occlusion Mapping node (pixel depth offset output). https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@7.7/manual/SGNode-Parallax-Occlusion-Mapping.html
- [S22b] Epic, UDK "Parallax Occlusion Mapping" gem. https://docs.unrealengine.com/udk/Three/DevelopmentKitGemsParallaxOccludedMapping.html
- [S23] Thonat, Beaune, Sun, Carr, Boubekeur, "Tessellation-free Displacement Mapping for Ray Tracing", SIGGRAPH Asia 2021. https://research.adobe.com/publication/tessellation-free-displacement-mapping-for-ray-tracing . RMIP follow-up: https://research.adobe.com/publication/rmip
- [S24] Khronos, `VK_NV_displacement_micromap`. https://docs.vulkan.org/refpages/latest/refpages/source/VK_NV_displacement_micromap.html
- [S24b] NVIDIA, `vk_displacement_micromaps` sample (archived). https://github.com/nvpro-samples/vk_displacement_micromaps
- [S25] NVIDIA, `vk_tessellated_clusters` sample. https://github.com/nvpro-samples/vk_tessellated_clusters
- [S26] Geiss, "Generating Complex Procedural Terrains Using the GPU", GPU Gems 3, chapter 1. https://developer.nvidia.com/gpugems/gpugems3/part-i-geometry/chapter-1-generating-complex-procedural-terrains-using-gpu
- [S27] Heitz, Neyret, "High-Performance By-Example Noise using a Histogram-Preserving Blending Operator", HPG 2018. https://doi.org/10.1145/3233304
- [S28] Burley, "On Histogram-Preserving Blending for Randomized Texture Tiling", JCGT 8(4), 2019. https://www.jcgt.org/published/0008/04/02/paper.pdf
- [S29] Mikkelsen, "Practical Real-Time Hex-Tiling", JCGT 11(3), 2022. https://jcgt.org/published/0011/03/05/paper.pdf and demo https://github.com/mmikk/hextile-demo
- [S30] Brinck, Maximov, "The Technical Art of Uncharted 4", SIGGRAPH 2016. https://advances.realtimerendering.com/other/2016/naughty_dog/index.html
- [S31] CD Projekt Red, "Landscape Creation and Rendering in REDengine 3", GDC 2014. https://gdcvault.com/play/1020394/
- [S32] Activision, "Large Scale Terrain Rendering", SIGGRAPH 2023 Advances. https://advances.realtimerendering.com/s2023/Etienne%28ATVI%29-Large%20Scale%20Terrain%20Rendering%20with%20notes%20%28Advances%202023%29.pdf
- [S33] GamesRadar, on Horizon Forbidden West's rocks (secondary source, quoting a Guerrilla art director). https://www.gamesradar.com/heres-why-horizon-forbidden-wests-rocks-look-so-dang-real-straight-from-one-of-the-devs
- [S34] Bend Studio, "Inside Bend: Screen Space Shadows", with SIGGRAPH 2023 slides and code. https://bendstudio.com/blog/inside-bend-screen-space-shadows/
- [S35] Jimenez, Wu, Pesce, Jarabo, "Practical Real-Time Strategies for Accurate Indirect Occlusion", Activision 2016. https://www.activision.com/cdn/research/Practical_Real_Time_Strategies_for_Accurate_Indirect_Occlusion_NEW%20VERSION_COLOR.pdf
- [S36] Intel, XeGTAO. https://github.com/GameTechDev/XeGTAO
- [S37] Microsoft DirectX blog, clustered geometry and partitioned TLAS preview, October 2026. https://devblogs.microsoft.com/directx/clas-ptlas-preview/
- [S38] Zeltner et al., "Real-Time Neural Appearance Models", SIGGRAPH 2024. https://research.nvidia.com/labs/rtr/neural_appearance_models/
