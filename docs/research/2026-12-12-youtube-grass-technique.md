# The grass in Toni Macaroni's forest videos

Written on 2026-12-12. This note looks at the grass in four YouTube videos and asks how much of its technique kjk could use.

## How to read this note

Every claim carries a source. The note uses three marks.

- **Stated** means the uploader wrote it themselves, in a video description, a pinned comment, a reply or an X post.
- **Press** means a news article paraphrased Toni. These articles quote almost nothing word for word.
- **Inferred** means I worked it out from a thumbnail picture or from general rendering knowledge. The uploader did not say it.

## Limits of this research

The YouTube transcript tool had used its whole daily quota (10 requests) before this research started. It could not read any title, description or comment. The four videos have no speech, so no transcript was needed.

I could not read the YouTube comments myself. Downloading them with yt-dlp, and reading Reddit threads with curl, were both refused by the session's permission checks. The uploader's YouTube replies quoted below come from a collection made by a third party. That collection is the Meridian project's file [youtube-replies-2026-11-21.md](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md). Its author says they read 2,425 of 2,426 comments on the first video and 5,963 of 5,975 on the second, and copied every reply by the uploader. Its X replies come from a second file in the same repository, [x-replies-2026-11-21.md](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/x-replies-2026-11-21.md). I did not check either file against YouTube or X myself. X pages return HTTP 402 to automated readers.

The two older videos (the Godot ones) had their descriptions read through the r.jina.ai page reader. That reader returns only short exact quotes, so some description text below is a paraphrase. I found no reply by the uploader on those two videos. Their comments were not loaded on the page.

I looked at the four thumbnails only. I did not pull frames from the videos, because yt-dlp was refused.

## The uploader

All four videos are by **Toni Macaroni** ([@tonimacaroniy](https://www.youtube.com/@tonimacaroniy), X [@ToniMacaroniy](https://x.com/ToniMacaroniy)). The oEmbed data of each video names Toni as the author.

Toni is a modder and game developer. Their older uploads are Beat Saber mods (Saber Factory), Sons of the Forest mods and a BeamNG graphics suite ([channel video list](https://www.youtube.com/@tonimacaroniy/videos)). Wccftech links Toni to the GitHub account [ToniMacaroni](https://github.com/ToniMacaroni), which holds SaberFactory and RedLoader ([Wccftech, 2026-11-04](https://wccftech.com/custom-forest-engine-delivers-stunning-visuals-at-130-fps-on-an-rtx-3080-at-1440p-without-hardware-ray-tracing/)). None of their public repositories hold grass or rendering code.

Toni first built the forest in Godot from 2025 on. In 2026 Toni moved to a self-made engine, which Toni calls the Chlorophyll Engine. Toni writes it in C++ with Luau for scripting, and it runs on Direct3D 12 only (Stated, [YouTube replies](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md)). Toni says Toni is making a survival game with it and will release a demo (Stated, same source). No code is public.

Their channel has no video about grass alone. The other forest videos are [Realistic forest environment showcase in Godot (V2)](https://www.youtube.com/watch?v=dEfONXd3zBc) from 2025-09-14 and [Added forest ground, rivers and POIs](https://www.youtube.com/watch?v=E2tYCJ-Xwn0) from 2025-09-29. Neither visible description says anything about grass.

## What each video shows

### Video 1. [Chlorophyll Engine] 10M Trees - 15km² Test

- Link: https://www.youtube.com/watch?v=VC_NUxbeA0E
- Uploaded on 2026-11-17, in their own engine.
- The description says Toni "pushed the world to 10 million trees over 15km² now without much cost added (other than the pure shading cost)" (Stated, description, read through r.jina.ai).
- The description also says that past a certain screen size a tile's per-instance data is streamed out of the GPU. Only the tile's voxel hierarchy is then drawn. These proxy tiles are built on the player's computer (Stated, description).
- The thumbnail's overlay reads "60.0 fps, cpu 0.91 ms, gpu 12.73 ms" (Stated, the engine's own overlay in the thumbnail).
- What the thumbnail shows (Inferred). A meadow covers rolling hills from the camera to the far slopes. Near the camera the grass is dense and tall, with clear single blades and darker clumps. Sun-facing slopes turn a lighter yellow-green. Far meadows on other hills keep the same green as continuous colour, with no bare ground showing. A dry, straw-coloured plant and dark bushes stand in the near meadow.

### Video 2. Custom Engine Forest Showcase

- Link: https://www.youtube.com/watch?v=uR5EvBWxN14
- Uploaded on 2026-11-03, in their own engine. It has about 1.5 million views.
- The description lists the engine's main parts. These are virtual geometry with clustered levels of detail (CLODs), voxels for far objects, no impostors, a mix of screen-space and voxel global illumination (GI), no ray tracing, and proxies without instance data for very far objects (Stated, description).
- The pinned comment gives the frame rate. "This showcase was running on an RTX 3080 and I get an average of 130 fps uncapped (aerial views can go to 200 fps while in the deeper dense forest it can drop to 80 fps). My laptop with an RTX 3070 mobile can maintain 60 fps in most views as well." It continues: "RTX 2060 and RX 6400 is the theoretical limit because of the the GPU features I'm using." (Stated, pinned comment.) A reply says the resolution is 1440p.
- What the thumbnail shows (Inferred). A bright meadow runs into a forest edge. The grass near the camera is long and leans in different directions. Yellow flowers grow in drifts and bands, not spread evenly. Tall grass grows thicker along the forest edge.

### Video 3. [Godot Forest] SSILVB test, better LOD transitions and optimizations

- Link: https://www.youtube.com/watch?v=8v5MoWP-pzc
- Uploaded on 2025-11-19, in Godot.
- The description says Toni added SSILVB "for some crude GI". "The effect isn't cheap but with some precision loss I got it down to 0.7ms." (Stated, description.) SSILVB is "Screen Space Indirect Lighting with Visibility Bitmask", a 2023 paper ([arXiv 2301.11376](https://arxiv.org/abs/2301.11376)).
- On cost, Toni says the biggest gain came from "simplifying shaders for the shadow pass and prepass as well as doing alpha testing only in the prepass." Toni also simplified some grass meshes and made the pixel shader cheaper for objects that cover much of the screen (Stated and paraphrase, description).
- Toni rewrote level-of-detail transitions, because Godot's fade option takes the shadow camera's distance into account and "forces the object to be drawn in the alpha pass" (Stated, description).
- The thumbnail shows a conifer forest from above. No grass is visible in it.

### Video 4. Screen Space Shadows and Micro Shadows test in the forest demo

- Link: https://www.youtube.com/watch?v=CMWszy3fl9E
- Uploaded on 2025-11-08, in Godot.
- The description is the most direct statement about grass shadows. "Since the ground vegetation in my forest doesn't draw to the shadow map", Toni shadows it in screen space instead. Toni blends the result by "mixing in the result with the existing shadows, AO and the NdotL term." Toni controls the effect per object, because "I render to an additional frame buffer in the pixel shader." The pass runs in compute, and "it's only loosely based on bend studios implementation." "In the future I want to fully move to their implementation." (Stated, description, read through r.jina.ai.) The description gives no cost.
- What the thumbnail shows (Inferred). The ground is a dense mix of thin grass blades, broad-leaved plants about the size of a hand, and small white flowers. Every broad leaf throws a small, sharp, dark shadow onto the grass under it. The grass darkens towards its roots. No bare soil shows. The greens range from yellowish in the sun to bluish in shade. A rock sits on the grass with a dark rim of contact shadow round its base.

## The uploader's own words

### Replies about grass

These are the replies that speak about grass directly.

On the fade-in of grass at 4:08 of video 1, a viewer (@Vercidium) asked: "At 4:08 you can see where the grass starts fading in, is it possible to apply the same tree rendering magic to the grass?" Toni answered:

> "The grass goes through the same voxel rendering path as the trees. However I experimented with faking the grass mesh shading (mainly normals, sss response and a custom brdf) on the terrain surface and it worked pretty well. I since changed the grass mesh shading a bit (and didn't update the terrain path) so they don't agree again, thus resulting in a somewhat noticeable transition (it's only really noticeable when flying or looking against a steep hill, walking around an a flat section it's pretty seamless). I found an interesting technique some while ago of smearing shaded pixels upwards to fake grass blades in the distance, however I don't know if this would work in this kind of grass as well. Rendering some terrain tiles twice (the second time with a top down grass look) would also be some worth trying, although I'm not sure if it would be cheaper than just straight up drawing the grass in the distance."

On video 2, a foliage artist (@JeMeNommeGnome) asked how the scene stays sharp and stable under motion. Toni answered:

> "I have been fighting with this a lot as well and working with the general recommendations of DLSS and FSR you can only get so far. In the end I ended up tweaking the mip bias on the alpha tested grass and creating a "smear mask" based on movement and selectively sharpen it which does help a lot. While it of course doesn't recover the full detail, foliage captured with a real camera is never super sharp as well. The trees aren't a big problem, but the alpha tested grass can still smear (although not as much as most modern games I've played like KCD2). All in all it's not distracting anymore which is what's important to me, but I will keep improving on it if I can. I have also tested other features like reactive masks but it didn't really help."

On video 2, @ThreatInteractive asked which tone mapping and BRDF Toni uses. Toni answered:

> "Thanks! For tonemapping I use AgX with contrast control. The BRDF is Lambert + GGX, with EON for some materials. I tried Burley before, but against real world captures it made no measurable difference for foliage and bark. The shading additionally uses models fitted to measured real world data for grass (both terrain material as well as grass meshes) and canopy. Since I voxelize the assets for GI already, the same voxel opacity volume is used to get the light's optical depth through each crown and add light scattered between leaves, which brings far forests closer to a pathtraced reference (this is just for realism sake, but the forest already looks good without it so it can be turned off for weaker machines)."

On video 2, @chems asked how Toni gets past the overdraw of alpha-clipped foliage. Toni answered:

> "Trees and bushes are fully triangles or voxels, no alpha tested impostors are used here. Only the grass and smaller ground cover is alpha tested but I use a vis buffer approach which helps with the overdraw."

On X on 29 October 2026, @JKoukourakis wrote that they had shrunk their shadow map texels below the height of medium grass blades. Toni answered:

> "I always just let contact shadows handle the smaller ground cover like grass and ignore them in the shadowmap pass. It's not really worth the cost. However the result depends a lot on the grass geometry."

On X on 11 March 2026, about the Godot forest, @Foyezes asked whether Toni uses screen-space shadows. Toni answered:

> "Yes! Screen space shadows are used here and are crucial. All the ground clutter isn't rendered into the shadow map, so they shadows come entirely from SSS. The resolution of the shadow map wouldn't be enough for those small objects anyway."

On X on 11 March 2026, @MjTheHunter asked whether all generation is done in Houdini. Toni answered:

> "Thanks! I generate the terrain splat maps and certain masks (e.g. for grass types) in Houdini, as well as a point cloud for the transforms and types of larger objects (rocks, trees, etc.). The output comes from terrain simulations as well as the labs biome tools."
>
> "The assets themselves aren't generated in Houdini (they come from an asset pack). I experimented with procedurally generated trees, but didn't quite like the result. However rocks and cliffs might be a good candidate for procedural generation."

### Other replies on video 1

The pinned comment says Toni is writing an FAQ and will put it in the description.

- To @sithmaster, who asked about the engine's goal: "I'm developing a game with this engine. From the start I wanted it the game to be highly moddable, although only with limited world editing capabilities. However I recently stumbled upon the fast erosion filter video again and thought it would be nice to have some experimental option to create and populate landscapes directly at runtime. So I'm starting to port the placement logic from Houdini to an in-engine library and maybe full on runtime generation will be possible sooner than later."
- To @ParkIngLot4039, who said it was only a graphics showcase without physics: "This is a GPU driven renderer and pretty much all physics run on the CPU, so those two don't really interfere with each other. Currently the CPU is pretty much idling in most cases. I also don't really plan on having a whole physics playground, and for the couple of characters I have more than enough headroom."
- To @dzezonja3558, who said it needs ray tracing to catch up: "Not sure I'm getting the argument here. Adding something just because other engines have it sort of defeats the purpose of making a custom engine in the first place. I have some visual goals and hardware constraints in mind and I want to develop the most efficient architecture around that. Games like KCD use some pretty old tech, but I haven't heard anyone say it's unplayable because of the bad graphics."
- To @everyeye, who asked to use the videos on their channel: "Sure!"

### Other technical replies on video 2

- To @mimosaSHORTSss on the resolution: "1440p".
- To @peter2112 on performance after leaving Godot: "I mean you can't make an apples to apples comparison because of the completely different architecture, but it's a massive performance boost and way smoother frames with no micro stutter."
- To @noone191 on meshoptimizer: "I use meshopt but slightly modified so it can also emit voxels during the clod building step".
- To @Gikster007 on ray tracing and lighting: "I don't use hardware RT anywhere. I would need to build a different scene representation for hardware RT first. I'm quite happy with the screen space + voxel approach for GI (more details in a future video) but raytraced reflections would be nice for water (I have planar reflections and SSR for now). The min spec is because of features like mesh shaders that I'm using."
- To @Commentator-jh7wl on the "No DLSS 5" title card: Toni says the aim was to show that the look is not a generative filter laid over the image.
- To @Vercidium on cluster LODs: "I actually use meshoptimizer for cluster generation. Meshoptimizer has a pretty helpful clod helper and a nanite example in the repo as well to experiment with. In my engine I have a custom dag builder for emitting voxels as well during the build step. There's also the vk_lod_clusters example from nvidia which uses meshoptimizer as well. [...] Another trick I use here is to bake proxies for tiles that get used after ~1km (based on screen error). Those completely drop the instance data and traversal of the dag and only get rendered through voxels."
- To @chrisrose708 on when voxels take over: "Triangles swap to voxels based on screen error so the perceived screen size detail is always the same and you have no pop in (in practice there can still be a visible transition due to normal and shading differences). This was actually the initial reason why I started on a custom engine. I hated how the billboards would always look flat because they couldn't receive proper shadows or GI response. [...]"
- To @deRNmEpRrMm on alpha to coverage and far tree animation: "Every tree is either fully represented through triangles or voxels, there are no alpha tested impostors or leaf cards here so no MSAA A2C. I'm using a vis buffer based deferred path. [...] Shadows in my engine are semi static (VSM like) with a small dynamic shadow map around the player for the tree animations and character. The far animations wouldn't have correct shadows other than the contact shadows."
- In the same thread, on placement: "For all the scattering work I use Houdini (like always) but I make sure to have a size gradient from outer skirt to inner forest with full canopy trees being on the outside and "sparse bottom" trees being on the inside. [...] The sparse bottom trees and the ~2m spacing between the trees is super important for gameplay sake [...]"
- To @Ray3D on geometry and overdraw: "yes, CLODs and virtual textures on the terrain and I use a vis buffer approach which also helps with the overdraw".
- To @Tystros, who asked for a cost breakdown per system: "Yes I'm going to go into detail on the individual systems of the engine. Initially I only planned on creating shorter explanations on X but I should probably also post on them Youtube."
- To @UriahGnu: "Only D3D12 for now. I might support Vulkan once I know the renderer won't change much anymore."
- To @_3Leon: "C++ and luau for the scripting backend".
- To @MikAlexander on cliffs: Toni is trying other ways to draw cliffs, and plans to share a demo, ship a game and publish the full Luau game source.
- To @SyntaxDaemon on a demo: "Yes, hopefully soon. Since I don't have an AMD card I need feedback as well."
- To @blenderguru on the game: a survival game with underground shelters from heavy storms.
- To @kyzabuilds: "8 months since I started on the engine. However it uses tech that I implemented in the 2 years of using Godot so I guess it's technically a bit more than that."
- To @cptairwolf on video compression: Toni uploaded in 4K and plans a demo.

Toni also wrote 12 short joking or thank-you replies on video 2, such as "Please do it's healthy :)" and "sorry I got happy feet". They hold no technical content. The Meridian file lists them all.

### Other technical posts on X

- "Yes, the majority of the renderer is running on the compute pipeline. Since it's largely gpu driven with a vis buffer approach most of the culling and shading work is on compute." (22 October 2026)
- "No impostors are being used. It's gpu driven with meshlets and small triangles are rendered as voxels (with minimal to no detail loss)." (23 October 2026)
- "In aerial views it's ~5ms gpu time. Close to foliage it can be heavier. I'm using an rtx 3080 and I never really dip below 90 fps with GI and all the bells and whistles on." (22 October 2026)
- "All the foliage systems are custom as I have a tight houdini integration. Terrain3d is only used for the terrain geo." (9 March 2026, Godot era)

## The technique, part by part

No source states their wind, their grass interaction or their grass colour variation. Where a part below says "not stated", I searched and found nothing.

### Blade geometry

- **Stated.** Grass and small ground cover are alpha-tested meshes, not single procedural blades ([reply to @chems](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md)). In Godot Toni "simplified some grass meshes" ([video 3 description](https://www.youtube.com/watch?v=8v5MoWP-pzc)). The assets came from an asset pack in the Godot era (X, 11 March 2026).
- **Inferred.** The thumbnails show clumps of many thin blades and several plant types. This looks like scanned or hand-modelled grass cards with alpha cut-outs, arranged as crossed or curved clumps. It is not the one-blade-per-triangle-strip style of Ghost of Tsushima, so that talk is not their source.

### Placement and density

- **Stated.** In Godot Toni drew the grass with Godot's GPU particles ([80.lv, 2025-08-05](https://80.lv/articles/godot-developer-showcased-impressive-forest-scene-demo), paraphrase). Houdini produced a grass density map that masks steep hills (80.lv), and masks per grass type (X, 11 March 2026). The terrain maps come from Houdini terrain simulations and the Houdini Labs biome tools (same post). Toni is porting the placement rules from Houdini into their engine (reply to @sithmaster).
- **Inferred.** The drifts of yellow flowers in video 2 and the mix of plants in video 4 suggest several layers of ground cover, each with its own mask. That matches the "masks for grass types" Toni names.

### Level of detail

- **Stated.** Near grass is drawn as meshes. Far grass goes through the same voxel path as the trees. Further out still, the terrain itself is shaded to look like grass, with the grass meshes' normals, subsurface scattering response and custom BRDF ([reply to @Vercidium on video 1](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md)). The switch from triangles to voxels goes by screen error ([reply to @chrisrose708](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md)). The fade where grass starts is visible at 4:08 in [video 1](https://www.youtube.com/watch?v=VC_NUxbeA0E&t=248s), according to the viewer who asked.
- **Primary sources.** Cluster LOD building uses [meshoptimizer](https://github.com/zeux/meshoptimizer) and NVIDIA's [vk_lod_clusters](https://github.com/nvpro-samples/vk_lod_clusters) sample, both named by Toni. The "smear shaded pixels upwards" idea for distant grass is one Toni found but has not used. The closest public write-up I found is [Echoes of Somewhere's experimental grass](https://echoesofsomewhere.com/2023/02/19/very-experimental-grass-system/), which samples the ground colour and stretches it upward. I cannot confirm it is the one Toni meant.

### Wind

- Not stated. Their only remark on animation is about trees. Toni says animated trees far away get no correct shadows except contact shadows (reply to @deRNmEpRrMm).

### Lighting and shading

- **Stated.** The BRDF is Lambert diffuse plus GGX specular, with EON for some materials. Grass shading uses "models fitted to measured real world data", and the same model is used on the terrain material and on the grass meshes. Tone mapping is AgX with a contrast control (reply to @ThreatInteractive).
- **Stated.** Grass is left out of the sun's shadow map. Its shadows come from screen-space (contact) shadows alone. Those are blended with the shadow map, ambient occlusion (AO) and the N·L term. In Godot an extra render target, written by the pixel shader, chose which objects get the effect. The pass ran in compute and loosely followed Bend Studio's method ([video 4 description](https://www.youtube.com/watch?v=CMWszy3fl9E); X, 29 October and 11 March 2026).
- **Stated.** Global illumination is a mix of screen-space and voxel methods. In Godot Toni used SSILVB at 0.7 ms ([video 3 description](https://www.youtube.com/watch?v=8v5MoWP-pzc)).
- **Primary sources.**
  - Bend Studio's screen-space shadows, by Graham Aldridge, first used for sunlight in Days Gone (2019). Bend published example code on [its blog](https://www.bendstudio.com/blog/inside-bend-screen-space-shadows/).
  - "Micro shadows" in their video title most likely means the micro-shadowing term from Naughty Dog's [The Technical Art of Uncharted 4](https://www.advances.realtimerendering.com/other/2016/naughty_dog/index.html) (SIGGRAPH 2016). That term darkens direct light by the material's AO. Google's Filament engine ships a later form of it, from Chan's 2018 Call of Duty WWII talk, as `computeMicroShadowing(NoL, visibility)` ([surface_lighting.fs](https://github.com/google/filament/blob/main/shaders/src/surface_lighting.fs)). That function is four lines long. The link between their title and these sources is Inferred.
  - SSILVB, by Therrien, Levesque and Gilet ([arXiv 2301.11376](https://arxiv.org/abs/2301.11376), [slides](https://cdrinmatane.github.io/cgspotlight-slides/ssilvb_slides.pdf)). It replaces the two horizon angles of horizon-based AO with a bitmask of sectors, so light can pass behind thin surfaces such as grass.
  - EON, the energy-preserving Oren-Nayar diffuse BRDF, by Portsmouth, Kutz and Hill ([arXiv 2410.18026](https://arxiv.org/abs/2410.18026)).
  - AgX tone mapping, by Troy Sobotka ([github.com/sobotka/AgX](https://github.com/sobotka/AgX)).
- **Unknown.** Which measured data their grass model is fitted to, and what the fitted model looks like. Toni has promised videos on each system but none has appeared as of 2026-12-12.

### Colour variation

- Not stated for the grass itself. Houdini produced a colour map for the terrain in Godot (80.lv).
- **Inferred.** The thumbnails show yellow-green on sun-facing blades and blue-green in shade, darker roots, and several plant species mixed together. The bright side towards the sun points to light passing through the blades (translucency). That fits their mention of an "sss response" in the grass shading.

### Interaction

- Not stated. Nothing in any source mentions grass bending under characters.

### Anti-aliasing and stability

- **Stated.** Toni lowered the mip bias on the alpha-tested grass. Toni built a "smear mask" from screen motion and sharpens only where it is set. Reactive masks did not help (reply to @JeMeNommeGnome). The upscaler's own advice was not enough on its own.
- **Stated.** In Godot Toni ran the alpha test only in the depth prepass, with simpler shaders for the prepass and the shadow pass ([video 3 description](https://www.youtube.com/watch?v=8v5MoWP-pzc)).

### Culling and performance

- **Stated.** The renderer is GPU-driven. It uses mesh shaders, a visibility buffer and compute shading. Culling runs on the GPU. The visibility buffer is their answer to grass overdraw (X, 22 October 2026; reply to @chems).
- **Stated.** On an RTX 3080 at 1440p the showcase averages 130 fps, with 200 fps in aerial views and 80 fps in dense forest. An RTX 3070 laptop holds 60 fps in most views. The minimum is an RTX 2060 or an RX 6400, because of mesh shaders (pinned comment on video 2). Video 1's thumbnail overlay shows a GPU time of 12.73 ms for a meadow view.
- **Not stated.** No cost is given for the grass alone, nor for the screen-space shadows.

## How kjk draws grass today

kjk draws grass the way KOTOR's executable does.

- **Placement.** Grass grows on the faces of each room's walkmesh whose surface type grows grass. Each face gets `area × density` clusters. A random generator seeded by the face's own corners places them, so the same face always gets the same grass. Each cluster gets a random turn, one of the four quarters of the area's grass texture by the area's chances, and a size between 0.8 and 1.2 ([crates/asset_odyssey/src/grass.rs:130](../../crates/asset_odyssey/src/grass.rs)).
- **Geometry.** Each cluster is one upright quad, standing on its point and not turned to face the camera. Its top edge is wider than its bottom edge by the size factor. It is two-sided. All of a room's quads form one mesh ([crates/game/src/grass.rs:341](../../crates/game/src/grass.rs)).
- **Level of detail.** A cluster is whole within 15 m. Its alpha falls, linearly in the squared distance, to nothing at 30 m. Past 30 m its four corners collapse to one point and nothing is drawn ([crates/game/src/grass.rs:76](../../crates/game/src/grass.rs), [crates/game/src/grass.wesl:122](../../crates/game/src/grass.wesl)). There is nothing past 30 m.
- **Wind.** The top edge sways along the area's wind direction by one sine wave per cluster, `0.6 + 0.4 × sin(1.7 t + 0.3 x + 0.3 z)`. The sway eases out between 12 m and 15 m ([crates/game/src/grass.wesl:85](../../crates/game/src/grass.wesl)).
- **Lighting.** The texture is multiplied by the room's lightmap under the cluster. Where the room has no lightmap, each cluster takes a colour from the light probes or the room's ambient light ([crates/game/src/grass.rs:402](../../crates/game/src/grass.rs)). Lightning flashes add light, and the area's fog applies ([crates/game/src/grass.wesl:240](../../crates/game/src/grass.wesl), [crates/game/src/weather.rs:494](../../crates/game/src/weather.rs)). The grass has no sun shading of its own, no normal and no translucency. It casts no shadow ([crates/game/src/grass.rs:244](../../crates/game/src/grass.rs)). The area's grass colours are read but not applied, because every K1 grass area sets them to 0 ([crates/game/src/grass.rs:7](../../crates/game/src/grass.rs)).
- **Blending and stability.** The texture is alpha tested at 0.4 and then alpha blended, with depth writes on, as KOTOR does. For TAA and DLSS each patch has a "motion twin", an alpha-masked copy drawn only in the prepass to write the blades' motion ([crates/game/src/grass.rs:24](../../crates/game/src/grass.rs)). The texture uses the view's mip bias ([crates/game/src/grass.wesl:242](../../crates/game/src/grass.wesl)).
- **Ambient occlusion.** kjk has screen-space AO under Enhanced lighting ([crates/game/src/ambient_occlusion.rs:1](../../crates/game/src/ambient_occlusion.rs)). The grass writes no depth and no normal into the prepass, so AO sees the ground behind it, not the blades ([crates/game/src/grass.rs:318](../../crates/game/src/grass.rs)).
- **Culling.** A room's grass is shown when the room is visible. The option `display.grass` turns it off ([crates/game/src/grass.rs:597](../../crates/game/src/grass.rs)).
- **Interaction.** None.
- **Tone mapping.** The scene cameras use no tone mapping, because they keep the games' gamma-encoded values ([crates/game/src/scene.rs:1012](../../crates/game/src/scene.rs)).

## What kjk could take, part by part

kjk's low-end target is a GTX 1050 Ti or GTX 1650. Since 2026-12-12 the grass work targets the Ultra preset first, so the low-end cards set the fallback, not the goal. The Mac runs Metal and has no ray tracing in kjk. The costs below are estimates (Inferred) unless a source is linked.

### Blade geometry

- **What it would take.** Replace the single quad per cluster with a small clump mesh of two or three crossed, slightly bent cards, or a few curved strips. The texture quarter and the size factor stay as they are. The placement code would not change.
- **Could kjk adopt it?** Yes, partly. KOTOR's grass art is one flat picture per quarter, so more cards would repeat that picture. The real gain comes with new grass art, which is a remaster decision, not an engine one.
- **Frame cost risk.** Low to medium. Two crossed cards double the vertices and the overdraw of today's grass. Overdraw of alpha-tested grass is the main cost on a GTX 1050 Ti. A 30 m radius keeps the count small.

### Placement and density

- **What it would take.** Keep KOTOR's walkmesh placement for faithfulness. Add optional extra layers on top, each with its own mask, such as flowers in drifts or broad-leaved plants near rocks. A mask could come from walkmesh surface types, from noise, or from the distance to walls.
- **Could kjk adopt it?** Yes, as an optional Enhanced layer. Their Houdini masks themselves cannot be copied, because KOTOR areas have no terrain maps.
- **Frame cost risk.** Low per layer, and it grows with density. A density setting would cap it on weak cards.

### Level of detail

- **What it would take.** Their voxel path for far grass needs a cluster LOD and voxel renderer, which kjk does not have. That is out of reach. Their cheaper idea is within reach. Past 30 m, the ground under the grass could be shaded with the grass's average colour, a tilted normal and the same lighting model as the near grass. The blades would then fade into a ground that already looks like grass.
- **Could kjk adopt it?** The terrain shading trick, yes. kjk would need to know which room faces carry grass, which the placement code already finds ([crates/asset_odyssey/src/grass.rs:95](../../crates/asset_odyssey/src/grass.rs)). The voxel path, no.
- **Frame cost risk.** Very low. It is a change in the room shader on faces that are already drawn. The upward smear of distant pixels is a full-screen pass and has unknown quality. Toni has not tried it themselves.

### Wind

- **What it would take.** Toni gives no technique, so there is nothing of Toni's to copy. kjk's single sine could gain a slowly moving gust pattern across the ground, so neighbouring clusters move together. That is a general technique, not their.
- **Frame cost risk.** Very low. It is a few instructions in the vertex shader.

### Lighting and shading

This is where most of their look comes from, and the most useful part for kjk.

- **Contact shadows on grass.** Toni leaves grass out of the shadow map and lets screen-space shadows shade it. kjk's grass casts nothing today. A screen-space shadow pass along the sun or the main light, in the style of Bend Studio's published code, would give the small dark shadows under leaves and round rocks that video 4 shows. For it to see the grass, the grass's motion twin would have to write depth into the prepass. That conflicts with the reasons the twin writes no depth today ([crates/game/src/grass.rs:32](../../crates/game/src/grass.rs)). That conflict is the main work. Cost is one compute pass over the screen. Bend's pass is designed for PS4-class hardware, so it should fit a GTX 1050 Ti at a reduced sample count (Inferred).
- **Micro-shadowing.** Darkening the direct light by AO, as Filament's four-line `computeMicroShadowing` does, could apply to the grass if the grass received AO. The cost is almost nothing.
- **A grass shading model.** Their grass is lit by a model fitted to measured data, with normals and a subsurface term. kjk's grass is lit only by the lightmap. An Enhanced option could add a per-blade normal (bent up and away from the cluster centre), a wrap-diffuse sun term and a simple translucency term that brightens blades seen against the sun. Darkening towards the roots, by the existing `sway` value from 0 at the bottom to 1 at the top, would add depth to the mat. The cost is a few instructions per pixel. The risk is a break with KOTOR's lightmapped look, which must stay under Classic lighting.
- **SSILVB.** Toni paid 0.7 ms for it in Godot on an RTX 3080. It would likely cost several milliseconds on a GTX 1050 Ti (Inferred), which is too much for the low-end target. It could replace kjk's current AO as a high-end option.
- **AgX.** Bevy ships AgX. kjk keeps gamma-encoded values and no tone mapping to match KOTOR. AgX could only enter on the Enhanced lighting path, and it affects the whole image, not the grass.

### Colour variation

- **What it would take.** Tint each cluster slightly by a hash of its point, and darken it towards the root. The area's grass colours, which K1 sets to 0, cannot drive this.
- **Frame cost risk.** None worth measuring.

### Interaction

- Toni shows none, so there is nothing to take.

### Anti-aliasing and stability

- **What it would take.** Their two fixes are small. One is a lower mip bias on alpha-tested grass only. kjk's grass uses the view's mip bias today ([crates/game/src/grass.wesl:244](../../crates/game/src/grass.wesl)), so a grass-only offset is one constant. The other is a motion-based mask that sharpens only moving areas. kjk has a sharpening pass ([crates/game/src/sharpen.rs](../../crates/game/src/sharpen.rs)) that such a mask could steer.
- **Frame cost risk.** The mip bias costs nothing but can add shimmer if pushed too far. The mask costs one cheap full-screen read of motion vectors.

### Culling and performance

- Toni's visibility buffer cannot be copied for grass alone. It would mean rewriting kjk's whole renderer, which draws through Bevy's forward path.
- Mesh shaders are possible on Ultra. The section on mesh shaders below gives the details.
- Toni's Godot-era lessons do apply. Alpha testing only in the prepass and drawing grass with a cheap shader after it cuts overdraw cost. Simpler shaders for the shadow and depth passes are another of their gains. kjk's grass is blended for KOTOR faithfulness, which rules out the first idea under Classic lighting. It could be tried under Enhanced lighting.

## Mesh shaders in kjk's wgpu

An earlier version of this note said mesh shaders were out of reach. That was wrong for Ultra. These facts were checked on 2026-12-12 against the crates kjk builds with.

- kjk uses wgpu 30.0.1. kjk's fork changes only `wgpu-core`, so the backend code is upstream's ([Cargo.toml:212](../../Cargo.toml)).
- wgpu 30 has a feature called `EXPERIMENTAL_MESH_SHADER`. Its documentation lists Vulkan with `VK_EXT_mesh_shader`, DX12 and Metal as supported (wgpu-types 30.0.1, `src/features.rs`, around line 1277).
- On Metal, wgpu turns the feature on when the GPU is in the Metal 3, Apple7 or Mac2 family (wgpu-hal 30.0.1, `src/metal/adapter.rs`, line 700). Every Apple Silicon Mac is in one of these families.
- On Vulkan, the driver must offer `VK_EXT_mesh_shader`. NVIDIA cards from the GTX 16 and RTX 20 series onward offer it, and so do AMD cards from RDNA 2 onward. The GTX 1650 has it. The GTX 1050 Ti does not (Inferred from vendor support, not tested).
- wgpu's documentation says that naga, its shader translator, turns WGSL mesh shaders into code for Vulkan only, and that Metal and DX12 need the platform's own language passed through unchanged. The source says otherwise for Metal. naga 30.0.1 has a Metal writer for mesh shaders (`src/back/msl/mesh_shader.rs`), which refuses them only below Metal Shading Language 3.0, and wgpu-hal's Metal device builds mesh pipelines through it. So one WGSL copy may serve both Vulkan and the Mac. This was checked in the source on 2026-12-13 and is not yet tested in kjk (see the rock rendering note of 2026-12-13).
- "Experimental" is not a blocker by itself. kjk already turns on wgpu's experimental ray query feature for Ultra shadows ([crates/game/src/ray_structures.rs:104](../../crates/game/src/ray_structures.rs)). A mesh shader grass path could follow the same pattern. It would be used only when the card offers the feature, with today's grass as the fallback.
- Bevy has no mesh shader path. The grass would need its own render pass written directly against wgpu.

## The plan for Ultra grass

This section is the living part of the note. Update it as each step is tried, with the result and a link to the branch, the pull request or the recording.

The steps are ordered by how much they change the look for the work they take. Steps 1 and 2 keep KOTOR's own grass art. Step 4 is where the grass starts to look like Toni's, and it needs new grass assets.

| Step | What it does | Status |
|---|---|---|
| 1. Contact shadows | A screen-space shadow pass, in the style of Bend Studio's, shades the grass and small objects. The grass stays out of the shadow map, as in Toni's engine. The grass must start writing depth for the pass to see it. | Built on `remaster/dxun-grass`. David chose option C as the default for now. |
| 2. Grass lighting model | Under Enhanced lighting, the blades get bent normals, light passing through them towards the sun, and darker roots. Classic lighting stays as it is. | Built on `remaster/dxun-grass`. The grass now takes the ground's own light. David accepted it with the medium look as the default. He finds the grass dark and dull now, and leaves that to a later pass that tunes the look. |
| 3. Bounce light on the grass | The grass reads the same ray-traced global illumination as the ground, on cards with ray queries. Since `remaster/metal-rt` was merged into the slice branch, that includes the Mac. SSILVB stays the fallback for cards without ray queries. | Built on `remaster/dxun-grass`. The grass takes the bounced light of a fight, as its ground does. In Dxun the ground takes no other bounce light, so outside a fight nothing changes. SSILVB for cards without ray queries is not built. |
| 4. Blade meshes and density | Each cluster becomes a small mesh of several blades, with the alpha test run only in the depth prepass. A mesh shader version is possible on Ultra, as the section above explains. This step needs new grass assets for the remaster. | Built on `remaster/dxun-grass`. David chose the curved cards with new art (option B) at 2 times KOTOR's density. Each tuft varies in height, lean and colour. Since the night of 2026-12-12, an area with a flora sheet draws its plants in two layers. A base layer of short grass covers the ground, and a medium layer of larger plants grows in groups by rules that follow Dxun's ground. The rest of this step became the flora system, which has its own section below. |
| 5. Ground shaded like grass past 30 m | Room faces that carry grass are shaded with the grass's colour, normals and lighting beyond the fade distance. The edge where the grass ends then disappears. | Not started |
| 6. Stability fixes | The grass gets its own mip bias offset. A motion mask limits the sharpen pass to the moving parts of the screen. | Not started |

Besides the numbered steps, 401dxn now has an Enhanced Lightmaps bake with lightmaps under its meadow, so that steps 1 to 3 have real light to work with. The bake and the meadow's new lightmap coordinates live in `~/perso/kjk-support/dxun-grass` (`bake/401dxn/b` and `remaster/rooms`), and the test bed uses them. 402dxn is not baked yet.

### Test areas

The work happens on branch `remaster/dxun-grass`, which starts from the Nar Shaddaa slice branch (`remaster/pad-puddles`). The test setup lives outside the repository in `~/perso/kjk-support/dxun-grass`, with its own README.

- `401dxn`, Dxun's landing site, is the main area to look at. It has 41,249 grass tufts and a meadow in front of a waterfall, under rain.
- `402dxn`, Dxun's jungle, is the dark case. It has 38,339 tufts along shaded paths. It opens on a cutscene, so still shots use the module viewer.
- `danm14aa`, on K1's Dantooine, stays the place to measure the frame rate with the `dantooine` bench scene.

Voxel far grass is left out. KOTOR areas are small and rarely show grass beyond 50 to 100 m, so step 5 covers most of that distance.

### Log

- 2026-12-12. The research was written. The target was set to the Ultra preset. Mesh shader support was checked and found available on Vulkan and Metal.
- 2026-12-12. Branch `remaster/dxun-grass` was made from the Nar Shaddaa slice. The first pictures of Dxun's grass on Ultra show the starting point. The grass is evenly bright and looks lit apart from the dark, rainy scene around it. Nothing darkens it under the rocks or at its roots. The flat cards show as cards from up close, and their edges are jagged. The pictures are in `~/perso/kjk-support/dxun-grass/shots/baseline`.
- 2026-12-12. Step 1 was built. The grass now takes the Ultra path when three things are true. Lighting is Enhanced, the Contact shadows option is on, and the camera has a motion prepass, which TAA and DLSS bring. On that path the grass is alpha tested and opaque instead of blended. It writes its own depth and motion in the prepass, so it needs no motion twin there. Each texel past the 0.4 alpha test is kept with a chance equal to its alpha times the distance fade. The dither that decides this changes every frame, and TAA's average gives back the blended look. Without the dither, the opaque grass looked brighter than before, because the blades' half-transparent edges no longer let the dark ground through.
- 2026-12-12. Because the grass is now in the depth, the ground's existing contact shadows see it, and the grass casts onto the ground. The grass also receives contact shadows of its own. Its march starts from the blade and follows the light the ground's contact shadows follow. That light is the live sun's direction when the area has a sun, at 85% weight. Without a sun it is straight down from above, at 38% weight. A depth that lies on the blade's own quad is not counted as a caster. The grass stays out of the sun's shadow map. Classic lighting, the lower presets, and Enhanced without TAA or DLSS draw the grass as before.
- 2026-12-12. The ground's own march settings are too short for grass. They reach 0.32 m in 6 steps and darken by at most 36%. From a blade, a march that short finds almost no other blade and no rock. Three looks were rendered. Option A uses the ground's settings. Option B reaches 1.5 m in 12 steps, takes a caster to be 0.5 m deep, and darkens by at most 36%. Option C is option B with shadows up to 70% dark. Option C is the default in the code for now. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. The folder `before` holds today's grass, `optA`, `optB` and `optC` hold the three looks, and `options` holds each camera as a grid of four (top left before, top right A, bottom left B, bottom right C). `pairs-before-optC` holds before and option C side by side. `contact-off` shows that the grass with contact shadows off is drawn as before.
- 2026-12-12. Open points. The main character does not visibly shade the grass in these shots. The likely reason is that 401dxn's sun puts the character's contact shadow out of the camera's view, but this was not checked. The dither can show as fine noise on blades that move fast, which TAA cannot fully average. The ground's ambient occlusion now sees the grass, and so do screen-space reflections and the rain splashes. None of these showed a fault in the shots.
- 2026-12-12. David chose option C as the default for now. Option C marches 1.5 m in 12 steps, takes a caster to be 0.5 m deep, and darkens the grass by up to 70%. David said he does not see a huge difference yet.
- 2026-12-12. Step 2 found why the grass looked lit apart from the scene. Neither Dxun area has a lightmap under its grass. A room mesh without a lightmap is lit by its own self-illumination colour, plus the area's lights meant for static meshes. 401dxn has no lights of that kind. The ground there takes between 55% and 90% of full light that way, by threshold tests on its shader. The grass took 100%, because it read only lightmaps and fell back to full light without one. With the same grey colour on both, the grass came out at about 135 on a 0 to 255 scale and the ground at about 70.
- 2026-12-12. The walkmesh the grass grows on is not the mesh that is drawn, and it has no self-illumination. So on the Ultra path each tuft now looks up the drawn room mesh under it and takes that mesh's self-illumination. A tuft over a lightmapped mesh, or over no mesh within 1 m, keeps full light as before. The grass also adds the same static lights as the ground does.
- 2026-12-12. On the Ultra path each blade also darkens towards its root, and takes a normal bent up and out from its tuft's centre. A blade seen against the sun passes some of its light. Each tuft's hue and brightness move a little, by a hash of its point. The light of a lightmapped room is bent by the blade's facing towards the sun, over the ground's facing. Classic lighting and the lower presets draw the grass as before. The pictures in `shots/pairs-step1-now` show step 1 (option C) on the left and now on the right. `shots/look-grid` shows each camera as a grid of four looks: top left the light fix alone, top right subtle, bottom left medium (the default in the code), bottom right strong. The four looks are in `shots/look-off`, `look-subtle`, `look-medium` and `look-strong`.
- 2026-12-12. The main character's shadow. 401dxn's sun is fairly low and comes from one side. A character 1.8 m tall then casts a shadow several metres long, but the grass's contact march reaches only 1.5 m. So it darkens only the blades close to the character's feet. The ground under the grass gets no character shadow either. Its light is self-illumination, which no shadow in kjk takes away. So this is a gap in the area's lighting, not in the grass. It was not shown in a picture.
- 2026-12-12. David accepted step 2 as built, with the medium look as the default. He agrees the grass is now dark and dull. He said that belongs to a later pass that tunes the look, and that it is no reason to revert the change.
- 2026-12-12. Two points stay open after step 2. In 402dxn the grass has a grey-blue tint. In this dark rain, the four looks (the light fix alone, subtle, medium and strong) barely differ from one another.
- 2026-12-12. Step 3 started with the test bed. Its settings had Shadows at High and ray-traced bounce light (`display.rt_gi`) off. kjk traces rays only when Shadows is at Ultra, so no ray-traced effect ran there at all. Both are now on in the test bed's `settings.json`, as the Ultra preset sets them on a card with ray queries. The Mac offers ray queries (the run log says "ray queries offered=true metal=true available=true"). Ray-traced direct light and ray-traced reflections stay off, as before.
- 2026-12-12. How surfaces take the bounce light today. A room's mesh takes the probes' steady bounce light only on the ray-traced direct light path. That path runs only with Enhanced Lightmaps on an area kjk has not baked, or with ray-traced direct light forced on everywhere. It also skips any room mesh whose self-illumination is above 5%. Dxun's ground is lit by self-illumination of 55% to 90%, so it never takes the steady bounce light, on any setting. What it does take is the bounced light of a fight (lightsabers, blaster bolts and explosions), added on top of its own light while a fight is on. With bounce light on and off, the ground in all six cameras is the same, apart from rain and sway noise. The pair is in `shots/pairs-step2-gi-off-on`.
- 2026-12-12. So the grass now takes what its ground takes. On the Ultra path, with ray queries and bounce light on, each blade adds the bounced light of a fight from the near probes, read along its bent normal and darkened at its root as its other light is. Without ray queries, under Classic lighting, and on the lower presets, the shader does not hold this code, and the grass is drawn as after step 2. SSILVB, the fallback for cards without ray queries, is not built.
- 2026-12-12. The steady bounce light was tried on the grass as a trial and left out. It was applied as the ground's ray-traced path applies it, by taking 48% of the stored light to be bounce light and putting the probes' light in its place. In 401dxn the probes' light came out as strong as the share it replaced (36 against 35 on a 0 to 255 scale) and as grey (red, green and blue 103, 107 and 108 against 101, 102 and 101 at the same brightness). The trial's pictures could not be told from step 2's. The probes' light in Dxun is grey because it comes mostly from the overcast sky and from the grey self-illumination of the rooms. So bounce light does not bring back any green in Dxun. `shots/why/401dxn-probe-light.png` and `shots/why/402dxn-probe-light.png` show the probes' light on every surface (the grass is drawn as usual in those pictures).
- 2026-12-12. Step 3's pictures. `shots/pairs-step2-step3` shows step 2 on the left and step 3 on the right, both with Ultra shadows and bounce light on. They look the same, because no fight is on. `shots/pairs-fight-step2-step3` shows a Sith trooper fighting the main character with a blue lightsaber, step 2 on the left and step 3 on the right. The bounce on the grass is too faint to see at its real strength. `shots/why/fight-bounce-on-grass-x4.png` shows the grass's bounce light alone at four times its strength. The blades beside the fight take a light blue tint, and the ground under them takes as little. `shots/checks` shows Classic lighting and a run without ray queries, each with step 2's and step 3's shaders, and they look the same.
- 2026-12-12. Open points after step 3. SSILVB for cards without ray queries is not built. Where ray-traced direct light runs (Enhanced Lightmaps on an unbaked area), the ground over a lightmap takes live direct light and steady bounce light, but the grass on it still takes the lightmap. The grass also takes no direct light from a fight's lights, which the ground does take. Neither case was looked at, because neither happens in Dxun on the test bed's settings.
- 2026-12-12. A first bake of 401dxn did not reach the meadow. It was made the way the canon bakes are made (`tools/light-kinds/bake.sh`), with 401dxn's own sun and sky from `data/lights/bake.toml`, from 147 fitted lights with 3 bounces. It relit the meshes that already had lightmaps, which are the rocks, the trees and the waterfall's banks. The meadow's ground meshes (`dxn_grs5` and `dxn_grs6`, 1,261 triangles in rooms a to j) have no lightmap and are lit by their own self-illumination, so the ground looked the same with and without the bake. `shots/bake-ground-check` shows the bare ground (the grass turned off) without the bake on the left and with it on the right.
- 2026-12-12. David chose to give the meadow lightmap coordinates, the way the slice gave the Ebon Hawk a new texture layout. `unwrap/unwrap.py` in the test bed writes a room override for each of the 10 rooms (`remaster/rooms/401dxn?.glb`). The override hides each ground mesh and adds a copy with a new lightmap, named after its room (for example `401dxna_gr`). Its coordinates are a top-down projection, with each mesh in its own rectangle at about 1 m to a stored texel. 41 of the 1,261 triangles are steep, mostly on one bank in room a, and the projection stretches their light.
- 2026-12-12. Three code changes let that lightmap be baked and shown. First, `kjk detail-bake` bakes a room as the game draws it, with its `KJK_REMASTER` override. A new lightmap gets a stored picture at the light its mesh showed before, so the bake's room levels stay as they were. Second, the game shows a baked picture for a lightmap that the game files do not have. A room whose override adds such a lightmap is drawn from the override only under a bake, so Classic lighting and an unbaked area draw the original ground. Third, on the Ultra path, a grass patch whose walkmesh has no lightmap takes the new lightmap under its tufts, at each tuft's place on it. The other paths do not read it.
- 2026-12-12. The second bake lights the meadow. The ground now shows the sun's light and the shadows of the trees and the rocks. The bake raised the meadow's light toward its old brightness, by up to 6 times in some rooms, so the ground is about as bright as before. `shots/bake-unwrap-ground` shows the bare ground under the first bake on the left and under the second on the right.
- 2026-12-12. The grass follows the baked ground on the Ultra path. Where a tree's shadow crosses the meadow, the grass in it is darker too. `shots/pairs-step3-bake` shows step 3 before the bake on the left and under the bake on the right, for the three 401dxn cameras.
- 2026-12-12. What each step adds under the bake. `shots/steps-bake-grid` shows each 401dxn camera as a grid of four: top left no grass work (Contact shadows turned off, which also turns off the ground's contact shadows), top right step 1, bottom left step 2, bottom right step 3. Without the grass work the grass does not take the bake, and it is bright yellow-green over a darker ground with no tree shadows. With step 1 the grass takes the baked ground's light and its shadows, and it is as dark as the ground. Step 1's picture includes today's change, which lets the Ultra grass read the baked ground. Step 2 darkens the roots and the blades turned away from the sun, and the meadow looks a little deeper. Step 3 looks the same as step 2, because no fight is on. The single pictures are in `steps-bake-0-none`, `steps-bake-1`, `steps-bake-2` and `step3-bake`.
- 2026-12-12. Areas without an override and Classic lighting draw as before. `shots/checks-unwrap` holds pairs of the old build on the left and the new build on the right: 301nar as the slice runs it, 402dxn, and 401dxn under Classic lighting with no forced bake. Their mean brightness differs by at most 0.1 on a 0 to 255 scale, which is the same as two runs of one build.
- 2026-12-12. Open points. The main character casts no shadow on the ground or on the grass. A bake holds only the shadows of things that do not move, so this needs live shadows, which come later. The stretched light on the steep bank of room a was not looked at closely. 402dxn has no bake. The meadow's brightness follows the old self-illumination, because the bake holds each new lightmap to the level its mesh showed before. Whether it should be darker is a question for the later pass that tunes the look.
- 2026-12-12. Step 4 started with a way to draw many triangles per tuft. On the Ultra path, a room's tufts can now take a shape instead of KOTOR's single quad. The shape's vertices hold no data of their own. The shader takes each vertex from two lists by its number, as the particles already do. One list holds the room's tufts and the other holds the shapes. A vertex then costs 4 bytes in memory, so a tuft of a few hundred triangles stays cheap to store. The tufts are placed by KOTOR's own rules. A denser setting keeps every tuft KOTOR places and adds more from the same random sequence on each face. Each tuft keeps its quarter of the area's texture by the area's chances. The quarter gives the tuft its height and its colours, so every area keeps its own grass texture. For the prototypes the shape is chosen with `KJK_GRASS_BLADES` and the density with `KJK_GRASS_DENSITY`. The shaped grass is drawn only on the Ultra path. Elsewhere KOTOR's quads are drawn as before.
- 2026-12-12. Four shapes were rendered. Option A crosses three of KOTOR's own quads and needs no new art. Option B uses three curved cards with a new grass picture. The picture is a 2 by 2 sheet laid out like KOTOR's, rendered in Blender from Poly Haven's CC0 grass models `grass_medium_01` and `grass_medium_02`. Option C uses small clumps of modelled blades, about 180 triangles each. They are Poly Haven's `grass_medium_01` clumps, reduced in Blender, with that model's own blade picture. Option D uses 14 blades per tuft made in code, with no picture. Each blade has 4 segments and comes to a point. Poly Haven's licence is CC0, which was checked on its licence page before the download. The new art and the Blender script that makes it are in `~/perso/kjk-support/dxun-grass/art`. Options B and C take on the colour of the area's own texture quarter, and option D takes its colour from the bottom and the top of that quarter.
- 2026-12-12. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. `grid-options` shows each of the six cameras as a grid: today, then options A, B, C and D at today's density. `grid-density` shows today, option D at 1, 2 and 4 times today's density, and option B at 1 and 2 times. The scene is very dark, so `grid-options-brightened` and `grid-density-brightened` hold the same grids brightened for viewing only. At today's density option C covers the least ground, because each clump is narrow. Option D gives the cleanest single blades, and option B gives the fullest meadow.
- 2026-12-12. Classic lighting draws the grass as before, even with a shape asked for. `shots/pairs-classic` shows step 3's build on the left and this build on the right, with option D at 4 times the density asked for. The two sides differ by a mean of 5 to 8 on a 0 to 255 scale in 401dxn, and two runs of step 3's own build differ by as much (5.6 to 8.4). The wind moves the grass between runs. In 402dxn the sides differ by 0.2 to 2.2.
- 2026-12-12. David chose option B, the curved cards with new art, at 2 times today's density. He also found three faults. The grass had no variety, because all four quarters of the new sheet showed the same seed-headed grass. The meadow in 401dxn's wide view showed repeating light and dark stripes. Up close, the cards' edges showed as straight-edged blocks.
- 2026-12-12. Each quarter of the new sheet is now a different kind of plant, in the role of the same quarter of Dxun's own grass texture (`dxn_jungfx`, used by both 401dxn and 402dxn). KOTOR's lower left quarter holds thin stems with seed heads, so the new one holds tall grass with seed heads. Its lower right holds blade grass, so the new one holds short grass with some dry straw. Its upper left holds a branched leafy weed, so the new one holds nettle and a leafy shrub. Its upper right holds small round-leaved plants, so the new one holds celandine, dandelion and periwinkle, with small yellow and pink flowers. The area's chances for each quarter are kept. The plants come from Poly Haven's CC0 models `grass_medium_01`, `grass_medium_02`, `grass_bermuda_01`, `nettle_plant`, `shrub_03`, `celandine_01`, `dandelion_01` and `periwinkle_plant`. The licence is Poly Haven's site-wide CC0, checked before the download. The sheet is 2048 by 2048 texels, rendered in Blender by `art2/make_cards2.py` in the test bed.
- 2026-12-12. Each quarter's colour is now turned only 60% of the way toward the mean colour of the area's own quarter. All the way made the leafy weed draw nearly black, because KOTOR's weed quarter is very dark.
- 2026-12-12. Each tuft now varies by a hash of its point. Its height changes by up to 22% either way. It leans by up to 18% of its height in a random direction. Its brightness changes by up to 14% either way. One tuft in five turns partly dry, toward a straw colour.
- 2026-12-12. The stripes. A render with the grass's contact shadows off still showed them, so the shadows were not the cause. They went away with the new sheet and the variation, so they came from the same card standing at the same height and colour across the meadow. The block edges had two causes. In the first sheet some plants ran past the edge of their quarter and were cut by a straight line. In the new sheet every plant stays inside its quarter with a clear margin. The second cause was the cards' bottom edge, which stood clear of sloping ground under the plants' dense base. Every shaped tuft now stands 12% of its height in the ground. One straight line can remain where a flat card meets the ground. That is an open point.
- 2026-12-12. The shape and the density are no longer set by test variables alone. The shape is option B by default, and its sheet is read from `<KJK_REMASTER>/grass/<texture>/cards.png`. An area whose grass texture has no sheet draws KOTOR's quads. A new graphics setting, Grass Density, sets Normal (KOTOR's count), Dense (2 times) or Very Dense (4 times). The Ultra preset sets Dense and the other presets set Normal. A change takes effect when the next area loads. The shaped grass is built whenever the area has a sheet and is shown only on the Ultra path, so a change of preset shows it or hides it at once. `KJK_GRASS_BLADES`, `KJK_GRASS_DENSITY`, `KJK_GRASS_ART` and `KJK_GRASS_ONLY_VARIANT` stay as test switches.
- 2026-12-12. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. `grid-variety` shows the six cameras as today's grass, option B at 2 times before this work, and option B at 2 times with the variety. `grid-variety-brightened` holds the same grids brightened for viewing only. `grid-plant-kinds` and `grid-plant-kinds-brightened` show each plant kind alone, from the 401dxn close camera with a narrower view. `pairs-classic-final` shows Classic lighting with step 3's build on the left and this build on the right. In 401dxn the two differ by a mean of 5.3 to 7.2 on a 0 to 255 scale, as two runs of one build do. In 402dxn's close view the camera stood differently in one run, and both sides draw KOTOR's own quads.
- 2026-12-12. Open points after step 4. Where a card meets the ground a straight line can remain. In the wide views the meadow now reads as separate tufts with some ground between them. Only Dxun's grass texture has a sheet so far. 402dxn's grass keeps the grey-blue tint noted after step 2. Performance was not measured.

- 2026-12-12. David liked each plant kind on its own and the small flowers, but found the mixed meadow too patchy and the kinds badly blended. He asked for plants placed by rules that follow what Dxun grows, over an even base of grass. The section "What grows on Dxun's ground" below holds the research and the reading of the sources.
- 2026-12-12. A new sheet, `flora.png`, holds nine kinds of plant in 3 by 3 cells, each cell 1.25 m square. It is read from `<KJK_REMASTER>/grass/<texture>/flora.png`, and it replaces `cards.png` when both are there. It is rendered in Blender by `art2/make_flora.py` in the test bed, from Poly Haven's CC0 models. The new models are `fern_02`, `calathea_orbifolia_01` and `shrub_04`, added to the eight used before.
- 2026-12-12. The tufts keep KOTOR's places, sizes and turns, at the density the setting asks for. Only the plant each tuft draws changes. With a flora sheet the rules replace the area's chances for the four quarters on the Ultra path. Classic lighting and the lower presets still draw KOTOR's own quads with its chances.
- 2026-12-12. Each tuft's plant follows five measures. The first is the distance to the nearest water face of the walkmesh (water, puddles, swamp or mud). The second is the distance to the nearest obstacle, which is a face no one walks on, or an open edge of the walkmesh, where rocks, trees and walls usually stand. The third is the distance to the nearest path, which is a walkable face where no grass grows, such as dirt or stone. The fourth is how steep the ground is. The fifth is the baked light under the tuft, read from the lightmap and ranked among all of the area's tufts, so 0 is the darkest ground and 1 the brightest. The walkmesh faces of every room are used, so the measures cross room borders.
- 2026-12-12. Short grass covers all the ground as the base. Every other kind grows in clusters, which are where a smooth noise passes a threshold on ground that suits the kind. A cluster's edge is one to two metres wide. Inside a cluster its plant takes about 3 tufts in 4, and the base grass fills the rest. Ferns grow by water, in shade, by rocks and on steep ground. Broad leaves grow in shade near water or rocks. Purple broad leaves grow in small drifts in shade. Tall grass and flowers grow on lit ground. The leafy weed grows along rocks and walls. Paths get short trampled grass. The base grass has two cards, swapped by a noise 14 metres across, so it does not repeat.
- 2026-12-12. Two readings of Dxun are built, chosen by the test switch `KJK_GRASS_FLORA` (`jungle`, the default, or `clearing`). The jungle reading gives ferns and broad leaves the shade, the banks and the ground by rocks. The clearing reading reads 401dxn as an open clearing. There, tall grass and flowers cover more of the open ground, and the jungle plants grow only in the deepest shade and at water and rocks.
- 2026-12-12. A test switch in the shader, `FLAT_KINDS` in `grass.wesl`, draws each kind in one flat colour with no light and no fade. The map pictures of 401dxn use it through a copy of the shaders.
- 2026-12-12. The first render with the rules gave tall grass a heavier weight than the base grass over half of the open ground, so the map was mostly tall grass. Every cluster is now a sharp mask over a set share of the suitable ground. The first base grass was 0.25 to 0.45 m tall and the open ground looked nearly bare. It is now 0.45 to 0.7 m tall and fuller. Flowers were rare, because they needed ground that was lit, dry, away from rocks and away from paths all at once. They now need only lit ground off the paths, and their clusters are larger.
- 2026-12-12. Classic lighting with this build differs from the Classic pictures before the rules by a mean of 1.2 to 8.5 on a 0 to 255 scale, as two runs of one build do.
- 2026-12-12. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. `grid-flora` and `grid-flora-brightened` show the six cameras as today's grass, the variety build, and the rules in the jungle and the clearing readings. `grid-flora-kinds/maps-401dxn.png` shows 401dxn from above with each kind in a flat colour: short grass pale green, tall grass yellow, ferns teal, broad leaves blue, flowers pink, the leafy weed orange, trampled grass brown and purple broad leaves violet. `grid-flora-kinds/highs-401dxn.png` shows the same view lit as in the game. `grid-flora-kinds/kinds-brightened.png` shows each kind alone from the 401dxn close camera. `classic-flora` holds Classic lighting with this build. In the normal views the flowers are still small and hard to see. Performance was not measured.

- 2026-12-12. David liked every plant kind on its own, but the meadow still looked patchy. The other kinds showed as scattered specks over a pale base, and the ground showed between the tufts. He asked for the plants in layers: a base layer, a medium layer, and later a high layer when the trees are redone.
- 2026-12-12. The base layer is short grass on every grass face, at 1.5 times the count the density setting asks for, so 3 times KOTOR's count on Ultra. Its plants are now 0.3 to 0.5 m tall. Paths get trampled grass instead. Under 6 base tufts in 10 a square card lies on the ground, 0.75 m wide, laid along the ground's slope 3 cm above it. It shows the carpet of grass seen from above, darkened to 70%, so a gap in the carpet reads as grass in shadow and not as soil. No such card lies on ground steeper than 25 degrees, because there a flat card sank into the curved bank on one side and floated on the other.
- 2026-12-12. The medium layer is a second set of tufts on the same faces, from its own seed, at 0.75 times the setting's count. Its plants are 1.3 times as large as KOTOR's tufts. Each of its tufts grows the plant whose group covers its point, or nothing, and a tuft that grows nothing is left out. A group is where a smooth noise 10 to 14 metres across passes a threshold on ground that suits its plant. The middle of a group is solid and its edge is about two metres wide. Where two groups meet, the stronger takes most of the tufts. The medium layer grows nothing on paths. Ferns grow by water, in shade, by rocks and on steep ground. Broad leaves grow in shade near water or rocks. Purple broad leaves grow in shade. The leafy weed grows by rocks and walls. Tall grass and flowers grow on lit ground away from water, as in the clearing reading. The two readings are gone. This one starts from the jungle reading, because the game's text calls Dxun all jungle.
- 2026-12-12. The sheet is now 4 by 4 cells of 768 texels. It holds the nine kinds and the carpet seen from above, and six cells are left empty for later kinds. The flowers are now 0.3 to 0.55 m tall and three times as many in their cell, so their drifts show at a normal distance. `KJK_GRASS_MEDIUM=off` turns the medium layer off, as a test switch.
- 2026-12-12. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. `grid-layers` and `grid-layers-brightened` show the six cameras as today's grass, the jungle reading from commit f06d4b434, the layers, and the base layer alone. `grid-layers-maps/maps-401dxn.png` shows 401dxn from above in flat colours, with the layers on the left and the base layer alone on the right. Short grass is pale green, the carpet cards dark green, tall grass yellow, ferns teal, broad leaves blue, flowers pink, the leafy weed orange, trampled grass brown and purple broad leaves violet. `classic-layers` holds Classic lighting with this build. It differs from the Classic pictures before the layers by a mean of 1.2 to 7.2 on a 0 to 255 scale, as two runs of one build do. In 402dxn's close view one soft grey patch of carpet remains on a bank. Performance was not measured.

- 2026-12-12. David found the layers better and the wide views starting to look good, but asked for more variety. He saw no water plants at the shore, and no ferns or bushes in the pastel blue and purple he had liked.
- 2026-12-12. Dxun's walkmeshes mark no water. 401dxn's walkmesh has dirt, grass, metal and non-walkable faces only, so the water field had been empty. The grass now also reads the rooms' drawn meshes whose texture is water (180 triangles in 401dxn, its pool and stream). 402dxn has no water mesh.
- 2026-12-12. Four kinds are new on the sheet. Reeds and cattails, modelled in Blender in the test bed's script, grow within about 3 m of water. Bank plants (Poly Haven's CC0 `anthurium_botany_01`) grow on the wet ground behind them. Pastel blue ferns are `fern_02` recoloured. Lilac bushes are `shrub_02` recoloured. The purple broad leaves are now lighter. In some zones about 20 m across, the fern groups turn pastel blue and the broad leaf and weed groups turn lilac, so the colours stand as whole groups. The pastel kinds keep their own hue: the area's colour sets only their brightness, and they are 25% brighter than the other kinds, so the colour shows in Dxun's dim light.
- 2026-12-12. The pictures are in `~/perso/kjk-support/dxun-grass/shots`. `grid-colour` and `grid-colour-brightened` show the six cameras as today's grass, the layers from commit a3f0e563a, this build, and the base layer alone. `401dxn-shore.png` in the same folders looks at the shore near the landing, with and without the medium layer. `grid-colour/maps-401dxn.png` compares the maps from above; the new kinds are lime (reeds), dark teal (bank plants), light blue (blue ferns) and light violet (lilac). `grid-colour-kinds/new-kinds-brightened.png` shows each new kind alone in the game. The pastel kinds grow mostly in shade, so the sunny cameras show few of them. Classic lighting with this build differs from earlier Classic pictures as two runs of one build do.
- 2026-12-12. Plants no longer grow under drawn water. A tuft that stands inside a water triangle seen from above, and below its surface, grows nothing in either layer. Reeds now grow in clumps with gaps, and are at most about 1.3 m tall, and bank plants grow in fewer groups, so the water shows between them. Before, a continuous wall of reeds and bank plants on the bank hid the pool by the bamboo from a standing camera.
- 2026-12-12. A test switch, `KJK_GRASS_SHOWCASE=1`, logs the four best places for each part of the flora (blue ferns, lilac, broad leaves in shade, flowers in sun, the shore, and places where groups meet), each seen from two sides, as photo mode cameras. The showcase cameras of the test bed (`showcase.cams`, `showcase.sh`) were chosen by eye from those candidates.
- 2026-12-12. The showcase pictures are in `~/perso/kjk-support/dxun-grass/shots/showcase` and `showcase-brightened`, with the base layer alone in `showcase-base-only` and `showcase-base-only-brightened`. Nine places each have an eye-height and a third-person view, and `pool-bamboo` shows the pool by the bamboo, now clear of plants. 402dxn's views stay flat and grey-blue in its fog. With the reeds in clumps, the shore by the stream now shows ferns and only a few reeds. From this commit on, the grass placement and the layers are built on `remaster/flora-system`, not on this branch.
- 2026-12-13. The flora files replaced the code's Dxun layers on `remaster/flora-system`. Pictures of the six standard cameras, the new jungle trail, the showcase cameras, Classic lighting and Dantooine (`grid-flora-move*` in the test bed's shots) show the same look before and after. Two runs of the same build differ as much as the two builds do, except where the wind moves the blades.
- 2026-12-13. The grey-blue blades seen in the first pictures of the flora files came from the prepass and the main pass placing tufts at slightly different depths. Marking the position invariant fixed them.
- 2026-12-13. A change that lit the grass by its ground's light in areas without a lightmap made no visible difference in 402dxn and was reverted. The grey-blue patches on 402dxn's dark ground are carpet cards lit by the light probes. They are still open.
- 2026-12-13. Stand-in plants at head height tested the engine work. The camera fade removes a stand-in between the camera and the main character (`grid-standins-fade`). The stand-ins cast shadows on the ground (`grid-standins-shadows`). The map from above shows the head-high stand-ins in red at the edges of the walkable ground (`grid-standins-maps`).
## What grows on Dxun's ground

Written on 2026-12-12 for step 4, after David found the mixed meadow too patchy and asked for plants placed by rules that follow what Dxun should grow.

### What the sources say

- **The game's own text** (TSL's `dialog.tlk`). A loading hint says "Dxun is the largest moon in the Onderon system, with dense foliage and inclement weather" (string 125572). Another says "The trails on Dxun are nearly overgrown, but many craters and wreckage from the Mandalorian Wars lie buried in the jungles" (125575). Kreia says "The jungles of Dxun hide much in shadow" (123335). A Mandalorian says "Dxun's all jungle except for this camp" (88178). Dxun and Onderon "even share a bit of the same atmosphere" (125573).
- **The game's own art.** 401dxn and 402dxn draw their plants from `dxn_flora1`, a sheet of broad banana-like leaves, a fern frond, a fan-palm leaf, a heart-shaped leaf and a tangle of roots, and from `dxn_vine1`, hanging vines. Their ground textures are dark mossy grass (`dxn_grs5`) and mud with leaf litter (`dxn_grs6`, `dxn_dirt1`). Their grass texture (`dxn_jungfx`) holds thin seed-headed stems, blade grass, a branched leafy weed and small round-leaved plants.
- **Wookieepedia**, read in a browser because the site refuses automated readers. [Dxun (Legends)](https://starwars.fandom.com/wiki/Dxun/Legends) calls it temperate and covered almost entirely by dense jungle, with "constant rains and wet climate". It lists one plant, [crasna](https://starwars.fandom.com/wiki/Crasna), a carnivorous vine that pulls its prey into the canopy. That is canopy, not ground cover. [Onderon (Legends)](https://starwars.fandom.com/wiki/Onderon/Legends), whose air Dxun shares, lists jungle flora: the [glimmering broadleaf](https://starwars.fandom.com/wiki/Glimmering_Broadleaf), which has "bundles of broad purple leaves" on a thick brown stem, heliophytic fungus, leeching frond, Onderonian bamboo, palm trees, sensile blossom and uncanny rotstem. Most of these have no article of their own.
- No official concept art of Dxun's ground was found. Wookieepedia shows a piece of Dxun concept art but says nothing about it.

### The reading

Dxun's ground is a wet jungle floor, not a temperate meadow. Under the trees it is dark, and ferns and broad leaves fill the shade and the banks of water. Grass grows where the canopy opens, as it does in 401dxn's landing site. Trails are worn but overgrown. Small flowers fit the open patches. Onderon's purple broadleaf is a fair guess for the shade, since the two worlds share air and creatures.

Two readings were rendered for David on 2026-12-12, because the sources allow both. In the **jungle** reading, ferns and broad leaves filled the shade, the banks and the ground by rocks, and tall grass and flowers took the open ground. In the **clearing** reading, 401dxn was first an open clearing, and the jungle plants stayed in the deepest shade and right at water and rocks. The layered grass that replaced them starts from the jungle reading and keeps the clearing reading's tall grass and flowers for sunny ground.

### The plant kinds

The new sheet (`flora.png`, now 4 by 4 cells, each 1.25 m square) holds nine kinds, all from Poly Haven's CC0 models.

| Kind | Plants | Where it grows |
|---|---|---|
| Short jungle grass (two cards) | `grass_medium_01`, `grass_bermuda_01` | Everywhere, as the even base |
| Tall grass with seed heads | `grass_medium_01`, `grass_medium_02` | Open, sunny ground |
| Ferns | `fern_02` | Shade, banks of water, by rocks |
| Broad leaves | `calathea_orbifolia_01`, `shrub_04` | Deep shade by water and rocks |
| Small flowers | `celandine_01`, `dandelion_01`, `periwinkle_plant` | Sunny clearings, in drifts |
| Leafy weed | `nettle_plant`, `shrub_03` | Along rocks and walls |
| Trampled grass and straw | `grass_bermuda_01`, `grass_medium_02` | Along paths |
| Purple broad leaves | `calathea_orbifolia_01`, turned purple | Shade, in drifts (Onderon's glimmering broadleaf) |
| Reeds and cattails | Modelled in Blender | Within about 3 m of water |
| Bank plants | `anthurium_botany_01` | Wet ground behind the reeds |
| Pastel blue ferns | `fern_02`, recoloured | Fern groups in some zones |
| Lilac bushes | `shrub_02`, recoloured | Broad leaf and weed groups in some zones |

## A high layer later

The high layer is for when Dxun's trees are redone. It is not built. It would join the two layers this way.

- The trees and the canopy stay models placed by the area, as KOTOR places them. The grass does not place them.
- Each tree's trunk would count as an obstacle in the grass's fields, as rocks and walls do now. Ferns and broad leaves would then gather at its foot, and the paths around it would stay clear.
- The canopy's shadow would reach the grass through the baked light, which the medium layer already follows. A new tree that is not in the bake would add its own shade field, a soft disc under its crown.
- Ferns, broad leaves and purple broad leaves would favour the ground under a canopy. Tall grass and flowers would favour the gaps between crowns.
- The high layer would also add plants taller than the medium layer, such as young trees and tall bamboo-like stalks like the ones by 401dxn's waterfall. They would be placed by the same groups, at a far lower count, as their own set of tufts with a seed of their own. The sheet has six empty cells for such kinds.

## The flora system

David approved this plan on 2026-12-12. It replaces the open part of step 4. The grass work so far becomes the first two layers of a flora system that any open KOTOR area can use, not a Dxun-only feature. Dxun is the first area to use it. Other open areas, such as Dantooine, Kashyyyk, Korriban's valley, Onderon's outskirts and Telos's restored zone, would get their own plant lists and rules later without new engine work.

### The reference

David chose the look of the video "Star Wars Knights of the Old Republic II: Dxun RTX Remix" by Simulatte ([YouTube](https://www.youtube.com/watch?v=xVp6F7NF4jw)) as an inspiration. It rebuilds Dxun's jungle trails in RTX Remix with assets taken from Jedi: Fallen Order. kjk takes the look only. Every model is our own, made from CC0 sources or in Blender, and nothing comes from that video or that game. The video was watched frame by frame, about one frame every 10 seconds. It shows these things.

- The jungle floor near the trails is covered by large ferns and broad leaves from knee to hip height. No ground shows under them. Small red flowers sit among them in ones and twos (0:12, 0:32, 2:06).
- Monstera leaves, elephant-ear leaves and tree ferns stand at head height and above, right beside the path (0:22, 0:42, 2:06).
- In open stretches, dense tall grass from the hip to the chest lines both sides of the trail (0:52, 1:02, 1:42).
- Huge twisted roots, trunks and fallen logs stand by the path. Branches overhead carry moss and hanging leaves (1:12, 1:22).
- Vines hang in long curves above head height (0:22, 1:42, 2:06).
- Thick fog makes each layer paler than the one in front of it, which separates the layers.
- The magenta in some shots is the light of the main character's lightsaber on the plants, not pink plants (0:42, 1:12, 1:22).
- At 1:54 the camera ends up inside a bush, and leaves fill most of the screen. kjk must avoid that.
- Only the path itself shows the ground, as brown soil and dead leaves (1:22).

### The four layers

| Layer | Height | What grows there | Built |
|---|---|---|---|
| Base | Feet | Short grass carpet, ground cards, trampled grass and dead leaves on paths, moss and low leaves under ferns, small flowers | The grass carpet, ground cards, trampled grass and small flowers are built. Dead leaves and moss are missing. |
| Short | Up to the hips | Ferns, broad leaves, purple leaves, lilac bushes, leafy weed, tall grass, reeds, bank plants | The kinds are built. They are too small and too loose. They need to reach the hip and stand close enough that no ground shows, and tall grass needs to form solid strips along paths. |
| Mid | Hips to head | Tree ferns, monstera, elephant ears, grass up to the chest, shrubs | Started on 2026-12-16. Chest-high grass is built as a test file in the test bed (`401dxn.chestac.toml`, see "The mid layer, 2026-12-16" below), not yet in Dxun's main file. The shrubs, tree ferns, elephant ears and monstera are missing. They need real 3D models, with a flat version for far away. |
| Top | Above the character | Vines, moss on branches, roots, fallen logs, young trees | Missing. It comes with the redo of the trees, as the section above describes. |

Next to the layers, the fog needs to be set up for Dxun so that it separates the layers, and the lightsaber's light should tint the plants around the main character. Both belong to the later pass that tunes the look.

### The order of work

1. **One system for every layer and every area.** Each area gets one data file that lists its layers. For each layer, the file gives the plant kinds, their sizes, the density per graphics preset, and the placement rules (distance to water, rocks, walls and paths, slope, baked shade, smooth noise). The engine reads the file and contains no area names. The base and medium layers that exist on `remaster/dxun-grass` become the first entries of Dxun's file. An area without a file draws KOTOR's own grass, and Classic lighting always draws KOTOR's own grass.
2. **Engine work that comes before anything head high.**
   - Plants can grow off the walkable ground, on the room meshes beside it, since most tall plants in the reference stand where nobody walks.
   - Paths, doorways and trigger zones stay clear of anything above the hip.
   - Plants between the camera and the main character fade out with a dither, so the shot at 1:54 never happens in kjk.
   - Plants at hip height and above cast real shadows. The bake can read room overrides, so a fresh bake can include them too.
   - Large plants get a flat version for far away.
3. **The short layer at full size.** The existing kinds grow to the hip, stand close enough to hide the ground, and tall grass forms strips along paths. Dead leaves and moss join the base layer.
4. **The mid layer** as our own 3D plants: tree ferns, monstera, elephant ears, chest-high grass and shrubs.
5. **The top layer** with the redo of the trees: vines, moss on branches, roots, logs and young trees, followed by a fresh bake.
6. **Fog and lightsaber light** in the pass that tunes the look.

401dxn is an open meadow, while the reference shows the jungle trails. A trail in 402dxn, Dxun's jungle, joins the test areas so that the system is judged on both.

### Built on remaster/flora-system (steps 1 and 2)

Steps 1 and 2 were built on 2026-12-12 and 2026-12-13 on the branch `remaster/flora-system`.

**Flora files.** Each area's flora is a TOML file at `<KJK_REMASTER>/flora/<area>.toml`. A file can say `same_as = "401dxn"` to use another area's file, as 402dxn does. The file names the sheet of plant art and its cells, lists the plant kinds (cell, scale, pastel share, whether it lays carpet cards, and a colour for the maps), and lists the layers. Each layer gives:

- its height (feet, hips, head or above), its density for each of the three grass presets, its size and its seed;
- where it grows: on the walkmesh, or beside it on room faces whose texture name starts with one of a list of prefixes and that face upward;
- its own named values and its grow rules, written as small formulas over the measures (water, obstacle, path, up, light, walk and gate) and the functions smooth, drift, group, step, min, max and clamp;
- how a plant is chosen: the first rule that passes, or the strongest rule weighed by its value;
- its fade distances, the distance from which it turns into a flat far version, whether it casts shadows, whether it fades between the camera and the main character, and how far it keeps from paths and gates.

The engine contains no area names. Dxun's base and medium layers moved into Dxun's file. A unit test compares 40,000 random places between the old code and the file and finds no difference. An area without a file draws KOTOR's own grass, and Classic lighting draws KOTOR's own grass in every area. A test switch, `KJK_FLORA_VARIANT=<name>`, reads `<area>.<name>.toml` first.

**Engine work.**

- Placement beside the walkmesh. A layer with `ground.beside` places its plants on room faces next to the walkable ground. A plant that stands over the walkmesh is dropped, so the plants of that layer grow only where nobody walks.
- Clear paths and gates. A plant taller than the hip (1 m) grows nothing within the layer's `clear_m` of a path or of a door or trigger zone.
- Camera fade. A plant of a layer with `camera_fade` that stands between the camera and the main character's chest, within 0.9 m of that line, is dithered down to 12% of its cover.
- Plant shadows. Layers with `shadows` cast into the sun's shadow map. The base layer and KOTOR's own grass stay out of it. The rooms and the plants read that map in their shading. In 402dxn, which has no sun, the shadow falls from straight above.
- Flat far version. A layer with `flat_from_m` draws each plant beyond that distance as one flat card facing the camera.

**A fix found on the way.** Whole tufts of the shaped grass were missing from the main pass and showed the clear colour as flat grey-blue blades. The main pass draws only where its depth matches the prepass, and the two pipelines rounded the tuft positions differently once the vertex shader grew. The position is now marked invariant in both.

**Test spot.** A jungle trail in 402dxn (camera `jungle-trail` and `jungle-trail-eye` in the test bed's `trail.cams`) joins the test cameras.

**Stand-ins.** The files `401dxn.standins.toml` and `402dxn.standins.toml` in the test bed add two head-high layers made of the broad leaves and ferns scaled to about 2.5 m. One grows beside the walkmesh and one on rocky walkable ground. They exist only to test the engine work, and every picture of them is labelled as a stand-in.

### Handoff, 2026-12-13

Steps 1 and 2 are done. Dxun's flora file gives the same look as the old code on every test camera, under Ultra and Classic lighting. Areas without a file, such as Dantooine, draw KOTOR's own grass. The engine work behaves as intended in the stand-in pictures: placement beside the walkmesh, clear paths and gates, the camera fade, plant shadows and the flat far version.

These points are open:

- The camera fade spares a plant that stands right next to the main character, so a head-high plant beside the character can still hide them. The fade ignores plants in the last 20% of the line from the camera to the chest, and its radius of 0.9 m is smaller than a wide plant's leaves.
- Characters do not receive plant shadows yet. Only the ground, the rooms and the plants read the sun's shadow map.
- In 402dxn, grey-blue ground cards show on dark ground. They are the base layer's carpet cards, lit by the light probes rather than by the ground under them.
- 402dxn has no sun, so its plant shadows fall from straight above.

Picture rounds will run through the perf server's pictures-only mode, which conversation #9 is adding on `remaster/perf-server`. Until it lands, the test bed's scripts (`flora-shots.sh`, `flora-batch.sh`, `showcase.sh`) still work.

### Step 3, 2026-12-13 (first round)

Step 3 is tried as a test file, `401dxn.s3.toml` in the test bed, read with `KJK_FLORA_VARIANT=s3`. 402dxn's `402dxn.s3.toml` points to it. Dxun's own file is unchanged until David has seen the pictures in `shots/s3/compare`.

- **A new sheet of plant pictures.** `flora3.png` has 5 by 5 cells, each 1.25 m square. It is rendered by `art3/make_flora3.py` from Poly Haven's CC0 models, which are now kept in the test bed's `polyhaven` folder. In the old sheet the ferns, broad leaves and bank plants filled less than half of their cell, because the script shrank any plant wider than the cell. The new script first narrows such a plant by up to half, which keeps its height. The short layer's plants now stand about 1.1 m tall in their cell, several deep, with a lower row in front. The reeds are a low band under 0.65 m, so the water shows over them.
- **Dead leaves and moss.** Four new cells hold dead leaves and twigs and moss, each seen from the side and from above. A kind can now name its own ground card picture with `carpet_cell`, so dead leaves and moss lie on the ground under their tufts. The side view of the dead leaves holds only a few twigs, because a heap of leaves seen from the side was stretched across the card and read as planks.
- **The short layer's numbers.** Its density is twice the old one (1.5, 3 and 6 tufts per KOTOR tuft). Its size is 0.9, so its plants reach about 1 m on average. Its cards widen with their size. Its cover is 1.6 times the strongest plant's weight, so groups leave fewer gaps. Tall grass also grows in strips from 0.6 m to about 3 m beside paths, and reeds cover the band at the water's edge.
- **Grass lit by KOTOR's own lightmaps.** The grey-blue ground cards of 402dxn were lit as if in full light. The mesh under them has KOTOR's own lightmap, but the grass only read the new lightmaps of a baked area, so it fell back to full light and the light probes. The grass now reads the lightmap of the mesh drawn under it, the new one first and else KOTOR's own. 401dxn looks the same as before.
- **The camera fade.** The fade is now judged once per plant, from its middle and its reach (the larger of its half width and half height). A plant fades fully when its middle is within half the fade radius plus 60% of its reach of the line from the camera to the chest. A plant level with the main character now fades too. In the test with head-high stand-ins on all the walkable grass, the character was hidden by a leaf before and shows now.

Still open after this round: characters do not receive plant shadows, 402dxn has no sun, and the short layer has no camera fade. The base layer's carpet cards still show as round patches on 402dxn's dark mud.

### Candidates of the techniques note, 2026-12-13

The note `2026-12-13-flora-techniques.md` lists candidates for the ground cover and the short layer. They were built on the branch `remaster/flora-candidates`, with new keys in the flora file. With none of these keys, a flora file draws as before.

**New keys for a kind.**

- `mesh = "<file>.obj"` and `picture = "<file>.png"`, both under the mod folder, draw the kind as a real mesh. Each object of the OBJ file is one variant. Its points are in metres, Z up, and stand on the origin. Its normals are used for the light. The kind's `scale` is against the model's own size.
- `lie = true` lays such a mesh flat on the ground. It follows the ground's slope, does not lean or sway, and keeps its own colour instead of turning toward the area's grass.
- `blades = { count = N, width = W }` draws the kind as N blades made in the engine, each W of the plant's height wide at its root. The blades take the colours of the kind's cell of the sheet, at its bottom and its top.
- `top_cell = C` adds a card that lies across the plant at 75% of its height and shows cell C, the plant seen from above. It fades in as the camera looks down on the plant: not at all when the camera looks down by less than about 12 degrees, and fully from about 33 degrees.
- `floor = S` makes the kind take the share S (0 to 1) of the floor's colour under it. The floor's colour is read from the texture drawn on the floor under the plant, averaged over a sixteenth of the texture. A piece that lies down takes the share all over. A standing plant takes it at its base and none from 25 cm up.

Each kind that is a mesh or blades is drawn apart from the cards, with one draw per kind and per patch. Every shape in a draw is padded to the largest shape of the same draw, so a 2,400-triangle fern no longer makes a grass tuft cost as much.

**New keys and measures for a layer.**

- `walk = ["dirt", "grass"]` grows the layer on the walkable faces of the walkmesh whose surface has one of these names in surfacemat.2da, not only on its grass faces, and never on water. The paths are such faces. The list keeps a layer off metal floors and other surfaces where nothing grows, such as the ship of 402dxn's opening scene.
- The measure `track` is the distance in metres from the middle line of the bare ground a tuft stands on. Bare ground is walkable ground with no grass. A cell's distance to the nearest edge of grass, of an obstacle or of the walkmesh peaks on the middle line, and `track` is that peak, within 4 m, less the cell's own distance. It is 12 on grass and away from bare ground. A rule such as `smooth(0.3, 0.9, track)` leaves a worn track about a metre wide down the middle of each path.

`KJK_FLORA_LOG=1` also logs, for each draw group, its draws, plants and triangles over the whole area.

### Shading that gives plants depth, 2026-12-13

Built on the branch `remaster/flora-shading`. A plant used to take almost the same brightness on every leaf, so even a real 3D fern read as flat. Each kind of plant now has five shading settings. They sit in a table named `shading` on the kind, for example `shading = { occlusion = 0.8, tips = 0.1 }`. The same table at the top of the file sets them for every kind of the file. A value the kind leaves out comes from the file's table, and a value the file leaves out too takes its default. A new kind of plant needs only these numbers, and the defaults suit most plants.

- `occlusion` (default 0.65, from 0 to 1) darkens the inside and the base of the plant, as if the plant shaded itself. The base of the plant's middle keeps 1 − `occlusion` of its colour, which is 35% at the default. A point keeps more the higher it stands and the further out from the plant's middle it reaches. The plant's top and its outer edge keep all of it.
- `round` (default 0.7, from 0 to 1) bends each point's normal outward from the plant's middle, so that the whole plant shades as one rounded mass, with a lit side and a side in shadow. At 0 a mesh keeps its own normals, and at 1 it shades as a ball of its own size. The middle of that mass is at 35% of the plant's height, so most of a low, spreading plant faces up. Cards and blades have no normals of their own. On them `round` sets how far their normals lean out from the tuft's middle: 0.5 leans them as far as the cards always did, and the default 0.7 leans them 40% further.
- `through` (default 0.4, from 0 to 1) lets light pass through a leaf whose seen side faces away from the light, as through a thin leaf. Such a leaf glows with `through` times the light its other side takes. The light is the sun, or the sky above in an area with no sun such as 402dxn. Seen from above, few leaves face away from the light, so this shows mostly when the camera looks toward the sun.
- `tips` (default 0.25, from 0 to 0.9) makes the plant's tips lighter and its side near the stem darker. At 0.25 the tips are 25% lighter than the plant's middle, and the stem side is 25% darker. A tip is the point of the plant furthest from its root, counting its height and its reach together.
- `vary` (default 1, from 0 to 4) sets how much one plant's colour differs from the next one's. At 1 the plants differ as the grass always did. Their brightness differs by up to 14% in the vertex shader and 10% in the fragment shader, their hue turns by up to 0.12 radians, and one plant in five turns partly dry. At 0 every plant of the kind has the same colour, and at 2 the spread is twice as large.

Four more settings give each leaf a shape of its own, so that a leaflet no longer reads as a flat piece of paper that was curved.

- `relief` (default 0.8, from 0 to 1) makes each leaf bulge in its middle and roll down at its edges. The leaf's outline is its picture's alpha edge. When the kind is built, the engine measures how far each texel is from that outline, turns the distance into a height that rises from the outline to the leaf's middle in a rounded profile, and keeps the height's slope in a relief texture next to the picture. The shader tilts the leaf's normal by that slope. At 1 the normal at a leaf's edge tilts by about 45 degrees.
- `sheen` (default 0.2, from 0 to 1) adds a soft white highlight that follows the tilted normal, so each leaf catches a thin highlight along its length. The highlight comes from the sky above, and also from the sun where there is one, so it shows in 402dxn, which has no sun. Its strength is a share of the light the leaf takes. A leaf seen edge-on catches up to 1.5 times more.
- `back` (default 0.4, from 0 to 1) makes the back of a leaf paler and greyer than its front. At 1 the back is grey. `back_bright` (default 1.15) sets the back's brightness against the front's, and `back_tint` (default `[1, 1, 1]`) multiplies in a colour. A curled frond that shows its back then reads as a solid leaf turning over. Only meshes have a back, because their own normals tell its front from its back.

A fold of each leaf along its middle, by moving the mesh's vertices, was also considered. A fern's fronds are ribbons whose edges lie outside the picture's alpha, so the mesh does not say where a frond's middle is, and the close view already read as solid leaves without it.

The engine measures what these settings need on the plant's own shape when the kind is built. For each variant of a mesh, each set of blades and each set of cards, it finds the plant's tallest point and its widest reach from its root. Each vertex then keeps its height and its reach as shares of those, how far along the plant it is, and its way out from the plant's middle. A card that lies on the ground or across the plant takes no shading. Pieces that lie on the ground (`lie = true`) keep their own look. Before, a mesh darkened toward its root by a fixed amount, and a card by `ROOT_KEPT`. The kind's `occlusion` now replaces both.

The cost. Each vertex of a plant's shape grows from 32 to 48 bytes, and each kind from 80 to 144 bytes. Each picture gets a relief texture of the same size, or of half the size for a picture wider than 2,048 texels: about 6 MB with its mip levels for a 1,024-texel plant picture, and about 20 MB for Dxun's sheet of 3,840 texels. The relief is made once, when the area's flora is prepared in the background. Every plant of a kind shares these shapes, so there is one copy per kind and not one per plant. The vertex shader reads one more vector per vertex and passes one more vector to the fragment shader. The fragment shader reads its kind's settings, samples the relief texture once, and does about sixty more arithmetic operations. Nothing is computed per frame on the CPU.

The cost has not been measured yet.

### Fronds and leaves that sway on their own, 2026-12-14

Built on the branch `remaster/flora-sway`. A plant drawn as a real mesh used to sway as one rigid piece. Its whole shape slid sideways with the wind, so a fern or a broad-leaved plant slid about on the ground. Each frond and each leaf now moves on its own, and the plant stays rooted.

The engine finds the fronds when the kind is built. A connected part of the mesh is one frond. Two corners belong to one part when they are corners of one triangle or the same point of the OBJ file. Fronds that only touch, as at a fern's root, stay apart. A part whose lowest point stands higher than 12% of the plant's height floats, such as a calathea's leaf blade, which Poly Haven's mesh keeps apart from its stem. A floating part joins the part nearest to it, and it becomes a stiff blade on that part's stalk. A frond's root is its lowest point. Each vertex keeps the frond's own number from 0 to 1, how far along the frond it is, how much it flutters, and the frond's root. A vertex of a blade also keeps the point of its stalk. A vertex flutters more toward the tip and the further it lies from the frond's middle line. The middle line runs through the mean point of each eighth of the frond's length.

The first version of this sway was rejected after a review of films. It made the leaflets shiver at about 2.4 times a second all the time. It pumped whole fronds up and down, because each vertex was pushed straight up and down and a shared gust lifted every frond at once. Every frond and leaflet moved together, and a frond's inner part moved almost as much as its tip. Broad leaves bent and rippled like rubber.

In the current version, each frond turns by small angles about its own root. The turn grows with how far along the frond the vertex is, so the root and the plant's crown stay still, the frond keeps its length, and most of the travel is in its outer half. A frond turns in three ways at once:
- It swings from side to side about the upright, with its own phase, amount and speed.
- It dips a little at its tip in a gust.
- It leans a little downwind in a gust, together with the rest of the plant.

The gusts come from two slow waves that never line up, so they come and go unevenly, and plants a few metres apart take them at different moments. A frond's tip follows its root 0.35 seconds later, so a bend runs along the frond. A blade follows its stalk's point, which moves with its stem, and rocks about it as one stiff piece, a little behind the stem. Leaflets flutter only slightly, and only while a gust blows. A frond keeps 35% of its motion in a still area, takes all of it in a wind of strength 1, and at most 1.3 times it in a stronger wind. Like the old sway, the motion eases out between 12 and 15 metres from the camera. The depth prepass, the motion prepass and the main pass all compute it with one function, from the same inputs.

Eight settings tune it. They sit in a table named `sway` on the kind, for example `sway = { bend = 0.2 }`, or at the top of the file for every kind, as the shading's do. Only kinds drawn as a real mesh that does not lie on the ground read them. Cards, blades and pieces that lie on the ground move as the next section describes.

- `lean` (default 0.04, from 0 to 0.5) sets how far the whole plant tilts downwind in a full gust, in radians.
- `bend` (default 0.12, from 0 to 0.5) sets how far a frond turns from side to side at its tip, in radians.
- `droop` (default 0.06, from 0 to 0.5) sets how far a frond dips at its tip in a full gust, in radians.
- `speed` (default 0.35, from 0 to 4) sets how many times a second a frond sways from side to side.
- `spread` (default 1, from 0 to 1) sets how much one frond differs from the next. At 1, a frond's amount differs by up to 50% either way, and its speed by up to 30%. At 0, every frond sways by the same amount at the same speed, with its own phase still.
- `flutter` (default 0.004, from 0 to 0.05) sets how far a leaflet's edge flutters in a full gust, as a share of the plant's height.
- `flutter_speed` (default 1.6, from 0 to 12) sets how many times a second a leaflet flutters.
- `swing` (default 0, from 0 to 0.5) sets how far a frond tilts from side to side at its tip, in radians. The tilt is about a level axis, mostly along the wind and a little off it by the frond's own dice, with the frond's own timing. `bend` turns a frond about the upright, which moves a fern's fronds because they arch out, but an upright grass blade only spins in place under it. `swing` is what moves upright blades. It was added on 2026-12-16 for the chest-high grass clumps, which barely moved, and it is 0.18 on them.

### The mid layer, 2026-12-16

Step 4 of the flora system's order of work started with chest-high grass. Three candidates were built as a new head-height layer named `mid` in test files of the test bed. Candidate A is the sheet's tall-grass card, made taller. Candidate B is blades made in the engine. Candidate C is Poly Haven's three tall clumps of `grass_medium_01` as real meshes, exported by `art6/export_tall_grass.py`. The model's other clumps are low and wide, so they are left out.

The first two rounds could not be told apart from the flora without the layer. The new grass used the same picture as the hip-high tall grass, grew in the same strips beside the paths, and stood only 0.4 m taller. In round 3 the strips beside the paths, from 0.6 m to about 4.5 m out, became the mid layer's alone, and the hip-high tall grass grows only in its groups in the sun. The mid layer is twice as dense, covers its strips fully, grows in the jungle's shade as well (shade cuts it by 30%), and its grass's tips are 50% paler than its middle. Its size of 0.95 gives plants 1.42 m tall on average; 1.3 gave 1.95 m, the height of a head. It keeps 0.8 m clear of paths, doors and trigger zones, casts shadows, and fades between the camera and the main character.

David found that A and B look the same, and that C is good for variety. The chosen mix is `401dxn.chestac.toml` (`KJK_FLORA_VARIANT=chestac`; 402dxn's `402dxn.chestac.toml` points to it). A's cards are the grass, and C's clumps take over in groups about 5 m across, on about a third of it. It grows about 17,400 plants in 402dxn and about 9,750 in 401dxn. Seen from the side, the strips hide the area's creatures up to their backs. Seen from above in the flat layer colours, they show as solid red strips along the paths.

The next plants of the mid layer are Poly Haven's three shrubs (`shrub_02` to `shrub_04`, already in the test bed) as meshes, then tree ferns, elephant ears and monstera. Poly Haven has none of the last three. Since 2026-12-16, new meshes are modelled in Blender by an agy conversation on the Neon model, which is told to match Dxun's look.

### Cards and blades that sway on their own, 2026-12-16

KOTOR's own grass sways as one wave that rolls across the ground, at one speed and along the wind only. The flora's cards and blades shared that wave, so a field of them moved in step, which David found too uniform. On the flora's path each tuft now sways on its own. Each tuft takes its own speed, from 0.7 to 1.3 times the wave's, and its own amount, from 0.75 to 1.25 times. It sways in the same gusts as the fronds, which come and go unevenly over the ground, and a little across the wind. KOTOR's own grass keeps the old wave. Built on the branch `remaster/flora-sway-2`.

The films of the fix are in `kjk-support/dxun-grass/sway-films`: `side-close-bright.mp4` and `side-bank-bright.mp4` put the old motion and the new one side by side. A second reviewer measured them frame by frame and found none of the old faults and no new one. At the bank spot, a calathea blade keeps its shape within 2.4 pixels on average while it rocks by 9 degrees. On the close fern, the frond's tip travels 1.6 times as far as its inner part.

The cost. Each vertex of a plant's shape grows from 48 to 96 bytes, and each kind from 144 to 176 bytes. Finding the fronds takes a few milliseconds per mesh when the flora is prepared in the background. The vertex shader turns each vertex of a mesh plant in the depth prepass and in the main pass. Nothing is computed per frame on the CPU.

The cost has not been measured yet.

## Sources

- Videos: [VC_NUxbeA0E](https://www.youtube.com/watch?v=VC_NUxbeA0E), [uR5EvBWxN14](https://www.youtube.com/watch?v=uR5EvBWxN14), [8v5MoWP-pzc](https://www.youtube.com/watch?v=8v5MoWP-pzc), [CMWszy3fl9E](https://www.youtube.com/watch?v=CMWszy3fl9E).
- The uploader's replies, as collected by a third party: [YouTube](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/youtube-replies-2026-11-21.md), [X](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/x-replies-2026-11-21.md), [later search notes](https://github.com/zye04/Meridian/blob/main/docs/reference/chlorophyll/new-material-2026-12-02.md).
- Press: [Wccftech, 2026-11-04](https://wccftech.com/custom-forest-engine-delivers-stunning-visuals-at-130-fps-on-an-rtx-3080-at-1440p-without-hardware-ray-tracing/), [Hardware Upgrade, 2026-11-21](https://gaming.hwupgrade.it/news/videogames/chlorophyll-engine-fa-paura-ai-tripla-a-10-milioni-di-alberi-su-15-km-con-una-grafica-pazzesca_162431.html), [80.lv, 2025-08-05](https://80.lv/articles/godot-developer-showcased-impressive-forest-scene-demo).
- Techniques: [Bend Studio screen-space shadows](https://www.bendstudio.com/blog/inside-bend-screen-space-shadows/), [The Technical Art of Uncharted 4](https://www.advances.realtimerendering.com/other/2016/naughty_dog/index.html), [Filament micro-shadowing](https://github.com/google/filament/blob/main/shaders/src/surface_lighting.fs), [SSILVB](https://arxiv.org/abs/2301.11376), [EON](https://arxiv.org/abs/2410.18026), [AgX](https://github.com/sobotka/AgX), [meshoptimizer](https://github.com/zeux/meshoptimizer), [vk_lod_clusters](https://github.com/nvpro-samples/vk_lod_clusters), [Echoes of Somewhere grass smear](https://echoesofsomewhere.com/2023/02/19/very-experimental-grass-system/).
