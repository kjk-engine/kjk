# Drawing far plants as a field

This note answers one question for the flora system. What does the eye read in a far field of grass blades, ferns and leaves, and what is the cheapest way to draw exactly that? David wants the far plants to cost far less with very little loss of fidelity. He does not want the answer to be plain level of detail, meaning simpler meshes, and he does not want a blur, because a blur loses what the eye reads.

The note was written on 2026-12-17 from sources and code alone. Nothing was built, run or measured for it. It builds on three earlier notes and does not repeat them. These are the culling note ([2026-12-17-flora-culling-and-detail.md](2026-12-17-flora-culling-and-detail.md)), the flora techniques note ([2026-12-13-flora-techniques.md](2026-12-13-flora-techniques.md)) and the grass note ([2026-12-12-youtube-grass-technique.md](2026-12-12-youtube-grass-technique.md)). The rock rendering note ([2026-12-13-rock-rendering.md](2026-12-13-rock-rendering.md)) covers kjk's parallax.

## How to read this note

Every claim carries one of three marks.

- **Stated** means a source says it. The link follows the claim. A claim taken from an earlier kjk note says so and keeps that note's primary link.
- **Checked** means I read it in kjk's code, in kjk's flora files, or in the source of a crate kjk builds with. The file and line follow the claim. kjk paths are on the branch `origin/remaster/main`. Crate paths are in `~/.cargo/registry/src/`. The flora files are in `kjk-support/dxun-grass/remaster/flora/`.
- **Inferred** means it is my own reading or arithmetic. It has not been tested.

A few terms come up often. Each is defined here once.

- An **element** is one blade, one leaflet, one leaf or one twig. A **plant** (a tuft, in kjk's code) is a group of elements drawn together. A **field** is many plants seen together.
- A pixel's **footprint** is the patch of ground or plant that one pixel covers. At 30 m in kjk's scene camera, one pixel covers about 2.9 cm (Inferred, arithmetic in section 1).
- **Coverage** is the share of a pixel, or of a patch of ground, that plants hide. A coverage of 1 means no ground shows through.
- The **top silhouette** is the ragged outline where the top of a stand of plants meets what lies behind it, such as a rock, a wall, a path or the sky.
- A **normal distribution** is the spread of the directions that the surfaces inside one pixel face. A field of blades has a wide one. A flat floor has a narrow one.
- **Prefiltering** means working out offline, or once per plant, what a pixel full of elements looks like on average, and drawing that average directly instead of drawing every element and letting the pixel average them.
- A **vertex invocation** is one run of the vertex shader. A **quad** is the block of 2 × 2 pixels that a GPU always shades together.
- **TAA** is temporal anti-aliasing. It averages each pixel over many frames. DLSS does the same while it upscales. Both need **motion vectors**, which say where each pixel was in the frame before.
- A **switch** is the place, in distance, where a plant changes from one way of being drawn to another. A **seam** is the visible line or change that a switch can leave.

## Limits of this research

- Several primary sources could not be opened. Boulanger's thesis and the UCF copy of it returned HTTP 403. Pixar's paper pages for Cook et al.'s stochastic simplification and stochastic pruning now redirect to a general page, and the Internet Archive cannot be reached from here. Ben Golus's alpha-to-coverage article on Medium returned HTTP 403. The Echoes of Somewhere grass post returned HTTP 403. Jahrmann and Wimmer's 2017 grass paper and Hasselgren et al.'s 2021 simplification paper were too large to fetch. Claims about these works rest on their abstracts and on their records in digital libraries, and say so.
- I found no primary source, meaning a talk, paper or postmortem by the developers, for a shipped game that draws far grass with shells. Only forum posts and a news article name games (section 2.1).
- I found no primary source that gives a timing for Unreal 5.7's voxel foliage. Epic's page gives none (section 2.2).
- I found no primary source for a shipped game that draws far plants as points. The point and line work for plants is research from 2002 to 2005 (section 2.3).
- wgpu 30 has no variable rate shading. I searched `wgpu-types-30.0.1/src` and `wgpu-hal-30.0.1/src` for "shading rate" and "variable rate" and found nothing (Checked).
- The other conversation's count of flora triangles by distance had not arrived when this note was written. Section 1 gives the shares that a uniform field would have, and marks them Inferred.

## The short answer

- **At kjk's distances the plants are large on screen, but their elements are smaller than a pixel.** At 30 m a 1 m fern is about 35 pixels tall, while each of its leaflets is half a pixel wide and each blade of grass a fifth of a pixel. So what the eye reads far away is two things at once. Each plant still shows its shape, its lit top, its dark underside and its outline. Inside that outline, the elements show only as statistics, which are an average colour, a spread of colour, a coverage, a spread of normals, a sheen and light through the leaves (Inferred, section 1).
- **Most plants, and so most triangles, sit far from the camera.** In a uniform field drawn to 30 m, 75% of the plants stand beyond 15 m. In the mid layer, drawn to 60 m, 94% stand beyond 15 m (Inferred, arithmetic). The counted shares will be lower, because rooms, walls and the camera's height cut the far field, but the far band will still hold most of the work.
- **The far plants already lose most of what is costly about them, but still pay for it.** A plant beyond 15 m has no sway, and beyond 22 m it has no contact shadows. Yet its vertex shader still computes every frond's sway, twice in the prepass, and multiplies the result by zero (Checked, section 1). In the fade band from 15 m to 30 m each plant pays its full vertex cost while the dither keeps only part of its pixels. At 25 m the dither keeps 41% of them (Checked for the rule, Inferred for the number).
- **The flora draws triangle lists with no index buffer.** Each triangle runs the vertex shader three times. The Poly Haven meshes have 0.7 to 1.2 points per triangle in their files, so an indexed draw would run the shader about 2 to 3 times less often, at every distance and with no change to the picture (Checked for the counts, Inferred for the gain, section 2.7).
- **The families that suit 3 to 20 pixel plants best are these.** Prefiltered shading once per plant, with a cheap vertex variant and indexed draws (sections 2.4 and 2.7). Thinning with area and contrast kept, in place of the per-pixel fade (section 2.5). Per-plant impostors with depth and normals for the big plants (section 2.6). A raised grass slab, ray-marched in a shell over the ground, for the short carpet (section 2.2). Compute-rasterised points are the most powerful of all, but also the largest change and the riskiest on Metal (section 2.3).
- **Three combinations are proposed side by side in the last section.** Combination A keeps every plant and makes each far plant cheaper. Combination B turns far plants into pictures and the far carpet into a raised slab. Combination C turns far plants into points drawn by a compute pass. None is called the best. David chooses from recordings.
- **The expected gain is 3 to 10 times less flora vertex and triangle work in the views that the far band dominates.** The basis is the share arithmetic of section 1, the vertex counts of section 2.7, and each family's cost per far plant. The gain on pixel shading is smaller, about 1.5 to 3 times in the far band, from fewer quads that run on tiny triangles and from a cheaper far shader. None of this is measured (Inferred).

## 1. What the eye reads in a far field, and what kjk pays for it

### How large things are on screen

kjk's scene camera has a vertical field of view of 55° (`DEFAULT_VIEW_ANGLE`, [crates/game/src/viewer.rs:5562](../../crates/game/src/viewer.rs), used by [crates/game/src/scene.rs:1683](../../crates/game/src/scene.rs), Checked). At 1080p a metre at distance d then covers about 1,037 / d pixels (Inferred, 1080 / (2 tan 27.5° × d)). Under DLSS the internal picture is smaller, so every size below shrinks by the upscale factor (Inferred).

The sizes of the plants come from the flora file. The medium layer's plants stand about 1 m tall, the mid layer's chest-high grass about 1.4 m, and the litter pieces lie flat (`401dxn.chestac.toml`, comments of the layers `medium`, `mid` and `litter`, Checked). The short grass's height, the width of a blade and the width of a fern's leaflet are my estimates.

| Thing | Size | 10 m | 15 m | 22 m | 30 m | 45 m | 60 m |
|---|---|---|---|---|---|---|---|
| Pixels per metre | | 104 | 69 | 47 | 35 | 23 | 17 |
| Short grass tuft | about 0.35 m tall | 36 | 24 | 16 | 12 | | |
| Litter piece, lying flat | about 0.15 m across | 16 wide, 2 to 4 tall | 10 wide | | | | |
| Fern or broad leaf | about 1 m tall | 104 | 69 | 47 | 35 | | |
| Chest-high grass | about 1.4 m tall | 145 | 97 | 66 | 49 | 32 | 24 |
| Grass blade | about 5 mm wide | 0.5 | 0.35 | 0.24 | 0.17 | 0.12 | 0.09 |
| Fern leaflet | about 15 mm wide | 1.6 | 1.0 | 0.7 | 0.5 | | |

All numbers in this table are Inferred, arithmetic. Empty cells are past the layer's fade distance.

So the "3 to 20 pixel" plants of David's question are the short grass tufts from about 18 m to 30 m and the litter pieces from about 8 m to 18 m. The ferns, the broad leaves and the chest-high grass stay larger than 20 pixels to the end of their layers. For every layer, though, the elements are smaller than a pixel from about 10 m to 15 m on (Inferred, from the table).

### What a pixel of a far field shows

KOTOR's camera stands a few metres above the ground. At 30 m it looks at the ground about 6° below the horizon (Inferred, for a camera 3 m up). These are the properties of the field, and what carries each of them when the elements are smaller than a pixel.

- **Average colour and its variation.** Each pixel shows the mean of the elements inside it. Variation that the eye can see comes from things larger than a pixel. These are one plant against the next, one kind against another, a group of plants in sun against one in shade, and a plant's lighter tips against its darker base. Variation between blades inside one tuft averages away (Inferred).
- **Coverage.** At a grazing angle a view ray crosses a long stretch of field before it reaches the ground. A ray 6° below the horizon crosses about 3.3 m of a carpet 0.35 m deep (Inferred, 0.35 / tan 6°). So the ground under a dense carpet is invisible in the far field, and coverage matters only at gaps between groups, at paths, and at the top silhouette. From a high camera looking down, coverage matters again, because the ground shows between plants.
- **The spread of normals and so the spread of light.** A pixel full of blades facing many ways reflects light as a rough, matte surface does. A single flat normal per pixel reads as a smooth floor. The spread also sets the sheen. A wide spread gives a soft, broad sheen, and a single sharp normal gives sparkle that flickers under TAA (Stated for normal distributions in general by [Kaplanyan et al. 2016](https://research.nvidia.com/publication/2016-06_filtering-distributions-normals-shading-antialiasing), Inferred for plants).
- **Light through leaves.** A far stand seen against the light glows at its edges and in its thin parts. kjk already models this per pixel (`through` and `glow`, [crates/game_grass/src/grass.wesl:1408](../../crates/game_grass/src/grass.wesl) and `:1469`, Checked). Far away it can be computed per plant, because it depends on the plant's direction to the light and the camera, not on the leaflet (Inferred).
- **The shimmer and the waves of wind.** At 30 m a frond tip that moves 10 cm moves 3.5 pixels, which reads as shimmer. A gust that crosses a meadow reads as a wave of brightness, because the bent plants show more of their lit or paler sides. The waves are many metres wide and are read even at 60 m (Inferred).
- **The ragged top silhouette.** Where a stand meets a rock, a path or the sky, its outline is the strongest cue that it is made of plants and not of carpet. The outline is set by the plants' tips, which are larger than a pixel at kjk's distances (Inferred).
- **Depth and parallax.** A stand 0.35 m deep hides the base of a rock and lifts the visible surface above the ground. As the camera moves sideways, near stands slide over far ones. At 30 m the slide of the carpet's top against the ground is small, but the lift and the hidden bases still read (Inferred).
- **Shadows into and from the patch.** A stand darkens inside and toward its base, and it casts onto the ground and onto its neighbours. Far away this is a gradient over the plant's height and a darker band at the foot of tall stands (Inferred).
- **Temporal stability.** Elements smaller than a pixel flicker as the camera's jitter moves over them. TAA hides the flicker only if the mean colour of a pixel stays the same from frame to frame. Sub-pixel sparkle from sharp highlights or alpha edges breaks that (Inferred, consistent with [Wyman and McGuire 2017](https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf), Stated in the flora techniques note).

### What a far plant costs in kjk today

These facts were checked in the code and the flora files.

- **Triangle lists without an index buffer.** "Every shape has this many vertices (a triangle list)" ([crates/game/src/grass_blades.rs:146](../../crates/game/src/grass_blades.rs), Checked). The cull's draws are `draw_indirect` calls ([crates/game_grass/src/flora_cull.rs:1022](../../crates/game_grass/src/flora_cull.rs), Checked). So each triangle runs the vertex shader three times.
- **Vertex counts of the meshes.** I counted the points (`v`) and faces (`f`) of the OBJ files. `fern_02.obj` has 6,232 faces and 4,337 points in 4 objects, about 0.7 points per face. `calathea_orbifolia_01.obj` has 11,293 faces and 6,806 points, about 0.6. `grass_medium_01_tall.obj` has 940 faces and 1,078 points, about 1.15. The litter's `leaves.obj` has 672 faces and 588 points (Checked by counting). A point can carry more than one normal or uv, so the unique vertices are somewhat more than the points (Inferred).
- **A fern at 30 m.** One fern variant has about 1,558 triangles on average (6,232 / 4). At 30 m it is about 35 pixels tall and covers perhaps 500 pixels. That is about 3 triangles and 9 vertex invocations per covered pixel, in each of the prepass and the main pass (Inferred, arithmetic).
- **No sway past 15 m.** The sway of cards and blades and the turn of fronds both ease to nothing between 12 m and 15 m (`near` at [crates/game_grass/src/grass.wesl:899](../../crates/game_grass/src/grass.wesl) and `:955`, with `NEAR_M` 15 m in `GrassParams::shape.z`, [crates/game_grass/src/lib.rs:1061](../../crates/game_grass/src/lib.rs) to `:1064`, Checked). The frond's turn is still computed in full and only then scaled by `near` (Checked, `frond_turn`, lines 951 to 1001). The prepass computes the swayed position a second time for the frame before, for motion vectors ([crates/game_grass/src/grass.wesl:1136](../../crates/game_grass/src/grass.wesl), Checked). So every plant past 15 m pays for three sway evaluations per vertex per frame and moves only with the camera.
- **The fade.** A plant is whole to 15 m and gone at 30 m, linearly in the squared distance ([crates/game_grass/src/grass.wesl:1028](../../crates/game_grass/src/grass.wesl), Checked). The mid layer fades from 35 m to 60 m and the litter from 10 m to 18 m (`fade_m` in `401dxn.chestac.toml`, Checked). The fade is a dither that changes each frame and keeps a pixel with the chance of its alpha times the fade (`kept`, line 1096, Checked). The cull keeps every plant nearer than its fade's end ([crates/game_grass/src/flora_cull.wesl:139](../../crates/game_grass/src/flora_cull.wesl), Checked). So a plant at 25 m costs all its vertices and shows 41% of its pixels, and one at 28 m shows 15% (Inferred, from the formula).
- **The main pass's shading per pixel.** It samples the picture, the relief and the leaf maps ([crates/game_grass/src/grass.wesl:1631](../../crates/game_grass/src/grass.wesl), Checked). It loops over up to 32 of the area's lights twice, once for light and once for sheen (`list_light` at line 1417, `sheen` at line 1550, Checked). It marches contact shadows through the depth in 6 to 36 steps, which stop beyond 22 m and fade out from 12 m to 22 m (lines 1263 and 1267, Checked). It reads the plants' shadow map (line 1862, Checked).
- **Where the plants stand.** In a uniform field, the share of the plants beyond a distance r, of a layer drawn to a distance R, is 1 − (r / R)² (Inferred, arithmetic).

| Layer, drawn to | Beyond 10 m | Beyond 15 m | Beyond 22 m | Beyond 35 m |
|---|---|---|---|---|
| Litter, 18 m | 69% | 31% | | |
| Base and medium, 30 m | 89% | 75% | 46% | |
| Mid, 60 m | 97% | 94% | 87% | 66% |

The counted shares will differ, because rooms hide the far field on the jungle trail, the camera's height cuts the near field, and plants grow only where the rules let them (Inferred).

## 2. The families

Each family below says what it is, what it keeps and loses of the properties above, the band it fits, its cost against today's triangles, how it handles wind, shadows, TAA, a high camera and the switch, and what it needs in kjk.

### 2.1 Shells and fins

**What it is.** The ground under the field is drawn several more times, each copy lifted a little higher, as a stack of thin layers called **shells**. Each shell samples a texture that holds the cross-section of the field at its height. Where the texture is empty the shell discards the pixel. Lengyel, Praun, Finkelstein and Hoppe drew fur this way, and added **fins**, which are textured planes standing up along the outline of the surface, to fix the outline that shells lack ([Lengyel et al., I3D 2001](https://hhoppe.com/proj/fur/), Stated). Hoppe's page says fins "became popular in games" (same page, Stated).

**Shipped use.** I found no primary source for shells used for far grass in a shipped game. A news article reports grass made of stacked planes in Spider-Man 2 on the original Xbox ([80.lv](https://80.lv/articles/classic-video-games-trick-for-rendering-grass-fur/), Stated, secondary). A forum post links shells to Shadow of the Colossus's fur ([Polycount](https://polycount.com/discussion/comment/1176793), Stated, secondary).

**What it keeps and loses.**
- It keeps the average colour, a colour gradient over the height, and coverage from above. It keeps a little parallax, because the layers slide against each other as the camera moves (Inferred).
- At a grazing angle, which is how kjk sees its far field, the eye looks between the shells and sees them as separate sheets with gaps. A student project notes that "at the edge of the model, the layers become quite visible" ([Shell texturing project](https://stan4dbunny.github.io/Shell-Texturing), Stated). The top silhouette is a stack of straight edges unless fins are added (Inferred).
- The normal spread can be stored per shell and so is kept (Inferred).

**Band.** It suits a short carpet seen from above. For kjk's camera at 6° below the horizon, a carpet 0.35 m deep at 30 m is about 12 pixels tall on screen, so 8 to 16 shells would be needed to hide the gaps (Inferred).

**Cost.** Each shell is a full layer of alpha-tested pixels over the far ground, so 8 to 16 layers mean 8 to 16 times the far ground's pixels, mostly discarded. The vertex cost is tiny. On a GTX 1050 Ti, where alpha-tested overdraw is the main cost of grass (grass note), this trades triangles for a large overdraw (Inferred).

**Wind, shadows, TAA, the high camera and the switch.** Wind is a shear of the upper shells along the wind, which gives travelling waves cheaply (Inferred). Shells can write depth in the prepass and so receive contact shadows, but they cast nothing useful into the shadow map. TAA must hide the dither of each shell. From a high camera shells look best. The switch to real tufts needs both drawn over a band, with a dither (Inferred).

**Fit with kjk.** It needs a copy of the grass faces per shell and a cross-section texture baked from the real cards. Everything is plain alpha-tested drawing on both backends. The risk is the overdraw, and the gaps at kjk's grazing view (Inferred).

### 2.2 A slab ray-marched in a shell, and voxel bricks

**What it is.** Instead of many shells, one shell is drawn at the top of the field, as a copy of the grass faces lifted by the carpet's height. Its pixel shader marches the view ray down through the slab between that top and the ground, against a texture that holds, for each spot of ground, the height of the tallest tip there. The first point where the ray dips below a tip is the hit. This is parallax occlusion mapping, which kjk already uses on its floors ([crates/game_render/src/odyssey_parallax.wesl](../../crates/game_render/src/odyssey_parallax.wesl), and the rock rendering note), turned upside down so that the slab's top is the polygon and the field hangs below it (Inferred). The general idea of a texture that holds a volume over a surface is old. Kajiya and Kay drew fur with three-dimensional textures in 1989, and Neyret extended the idea to forests, foliage, grass, hair and fur, with the volume prefiltered at several scales as mip maps are ([Neyret 1998, IEEE TVCG](https://evasion.inrialpes.fr/Publications/1998/Ney98), Stated from the abstract). Decaudin and Neyret drew a forest of about 2,300 trees from volumetric texture slices on prisms laid aperiodically over the ground, with up to 128 slices of 256 × 256, needing only 3D textures and decent fill rate ([Decaudin and Neyret, EGSR 2004](https://evasion.inrialpes.fr/Publications/2004/DN04), [project page](https://phildec.users.sourceforge.net/Research/Forest.php), Stated). Boulanger, Pattanaik and Bouatouch drew grass terrains as geometry near the camera and as lit volume slices farther out, with dynamic lighting, shadows and parallax ([Boulanger et al., IEEE CG&A 2009](https://dblp.dagstuhl.de/rec/journals/cga/BoulangerPB09.html), Stated from the abstract). A secondary summary says the middle band uses vertical slices and the far band horizontal slices ([Porcino](https://nickporcino.com/meshula-net-archive/posts/post119), Stated, secondary). I could not open the thesis to check the bands.

**Voxel bricks.** Unreal 5.7's Nanite Foliage turns far clusters into at most 128 bricks of 4 × 4 × 4 voxels, but only when voxels give the lower error. Each voxel stores "a distribution of normals", and the renderer picks one normal per pixel at random from it. The voxels are rasterised, sorted into depth buckets front to back for early depth testing, and this "generally performs better than rasterizing triangles at a distance". Epic says voxels "preserve the general silhouette" of disconnected pieces, as an answer to foliage thinning out. Epic plans to use the distribution in shading directly, "similar to how roughness is handled", to reduce noise. The page gives no timing and no memory figure ([Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated for every point here). Toni Macaroni's engine draws far grass through the same kind of voxel path (grass note, Stated there). Loubet and Neyret keep surfaces larger than a pixel as simplified meshes and turn the rest into a volume of microflakes, which are tiny oriented flakes with a normal distribution, so a level of detail stays seamless at any size ([Loubet and Neyret, CGF 2017](https://hal.archives-ouvertes.fr/hal-01468817v1), Stated from the abstract).

**What the slab keeps and loses.**
- It keeps the average colour and its variation, because the tip height texture can carry a per-tuft tint baked from the real cards. It keeps the height and lift of the carpet, the hidden bases of rocks, a real ragged top silhouette wherever the slab's top polygon covers the pixel, and coverage from above and at a grazing angle. It keeps the parallax inside the slab, because the march is in world space (Inferred).
- It keeps the normal spread and the light through the blades if the texture also stores a normal per spot and the shader uses kjk's grass lighting (`shaped`, `through`) at the hit (Inferred).
- It loses the identity of single tufts. Its tufts are the texture's, not the placement's, so at the switch the plants do not line up one to one (Inferred).
- At the slab's outer edge, where the grass faces end, the ragged edge needs a skirt, which is a strip standing up along the edge, or the top polygon must reach a little past the edge (Inferred).

**Band.** It suits the base carpet from about 10 m to the end of the view, and beyond 30 m where nothing is drawn today. It does not suit ferns and broad leaves, whose single plants are 35 to 70 pixels tall and must keep their own shape (Inferred, from section 1).

**Cost.** One layer of pixels over the far ground, with 8 to 16 texture reads in the march and one shading at the hit. At 30 m the slab is about 12 pixels tall on screen, so a short march finds the hit (Inferred). The rock rendering note found POM costly for full-screen cliffs at 4K, but the slab covers only the far ground, which is a smaller part of the screen (Inferred). The cost replaces the far tufts' vertex work entirely.

**Wind, shadows, TAA, the high camera and the switch.**
- Wind can shear the texture's lookup along the wind by the height of the hit, with the gust from kjk's `gust_at` ([crates/game_grass/src/grass.wesl:935](../../crates/game_grass/src/grass.wesl), Checked). That gives travelling waves. A brightness wave can follow the same gust (Inferred).
- The slab must write the depth of its hit, a **pixel depth offset**, so that contact shadows, ambient occlusion and the edges of near plants meet it correctly. kjk's parallax does not write depth today. The only depths written by fragment shaders are the prepass's unclipped depth, the saber capsule, and full-screen copies (`frag_depth` in [crates/game_render/src/odyssey_prepass.wesl:195](../../crates/game_render/src/odyssey_prepass.wesl), [crates/game_render/src/saber_capsule.wesl:206](../../crates/game_render/src/saber_capsule.wesl), [crates/game/src/reshade_depth.wesl:16](../../crates/game/src/reshade_depth.wesl), Checked). The saber capsule shows that a ray-marched surface writing its own depth already works in kjk's passes (Inferred).
- Writing depth turns off early depth testing for those pixels (rock rendering note, Stated there for Metal). The prepass and the main pass would both run the march, unless the main pass reads the hit back from the depth (Inferred).
- The slab's motion vectors are the ground's plus the wind's shear, which the shader can compute (Inferred).
- For shadows, Ghost of Tsushima raises the terrain to the grass's height in the shadow map with a dithered depth offset (culling note, Stated there). The slab can do the same in kjk's plant shadow map, if the base layer should ever cast (Inferred).
- From a high camera the march is short and the slab looks its best (Inferred).
- The switch to real tufts needs both drawn over a band of 2 to 4 m, the tufts thinning by a stable hash while the slab grows in. Its colour and normal statistics must be baked from the same cards to hide the seam (Inferred).

**Fit with kjk.** The slab is a new material on a copy of the grass faces, which the placement code already finds. The march can reuse `odyssey_parallax.wesl`'s stepping. The tip height texture is baked offline from the near cards, rendered from above. It works on Metal and Vulkan with no new feature (Inferred). Voxel bricks in the Nanite sense need a cluster renderer that kjk does not have (culling note).

**Risks.** The seam at the switch, the slab's outer edge, the cost of the march under the prepass and the main pass, and swimming of the texture at grazing angles if the march has too few steps (Inferred, the last from the rock rendering note).

### 2.3 Points, splats and compute rasterisation

**What it is.** Each far plant is drawn as a set of points sampled on its leaves offline, each point with a position, a normal, a colour and a size of about one pixel. Deussen, Colditz, Stamminger and Drettakis drew whole plant ecosystems this way. Long, thin parts such as leaves and branches became lines, and compact parts became points, with a smooth blend from polygons to points and lines as plants shrink ([Deussen et al., IEEE Visualization 2002](https://hal.archives-ouvertes.fr/inria-00606721), Stated from the abstract). Schütz, Kerbl and Wimmer showed that a compute shader that writes points itself, with a 64-bit atomic minimum that packs depth and colour, beats the hardware's point drawing "by up to an order of magnitude". They drew 796 million points at 62 to 64 frames per second on an RTX 3090, about 50 billion points per second ([Schütz et al. 2021](https://arxiv.org/abs/2104.07526), Stated). Their 2022 paper draws up to two billion points at 60 frames per second, with frustum culling and levels of detail, and reads only 4 bytes for most points ([Schütz et al. 2022](https://arxiv.org/abs/2204.01287), Stated). Nanite also sends small triangles to a software rasteriser in compute (rock rendering note, Stated there).

**How the output joins a forward renderer.** Bevy's own meshlet renderer shows the pattern. Its software rasteriser writes a 64-bit value per pixel, the depth in the high 32 bits and the ids in the low 32, with `textureAtomicMax` ([bevy_pbr-0.20.1/src/meshlet/visibility_buffer_software_raster.wesl:170](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/meshlet/visibility_buffer_software_raster.wesl), lines 170 to 176, Checked). A full-screen pass then writes that depth into the depth buffer with `frag_depth` ([bevy_pbr-0.20.1/src/meshlet/resolve_render_targets.wesl:12](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/meshlet/resolve_render_targets.wesl), Checked). For kjk, a compute pass would write the far points into such a buffer after the cull. A full-screen pass in the prepass would write their depth and motion vectors. The main pass would shade the pixels where the point buffer's depth equals the depth buffer's, reading each point's normal and colour by its id (Inferred).

**What it keeps and loses.**
- It keeps the plant's real shape, its top silhouette, its parallax and its depth, because the points sit on the real leaves. It keeps the colour variation, the normal spread and the translucency per point. A sequential selection of points, where a smaller footprint takes a shorter prefix of a shuffled list, keeps the coverage as the plant shrinks, if each point's size grows with the footprint (Inferred).
- It loses fine edges below a pixel and is prone to holes when points are too small, and to noise when points are too large and overlap. TAA can average a stochastic point size (Inferred).

**Band.** It suits every kind from the point where a plant's elements fall below a pixel, about 10 m to 15 m, to the end of the view (Inferred, from section 1).

**Cost.** A fern of 35 pixels needs a few hundred to a thousand points, against about 4,700 vertex invocations and 1,558 triangles per pass today (Inferred). Schütz's numbers say a compute pass draws such points an order of magnitude faster than the hardware draws points (Stated above). The resolve pass costs one full-screen read and write (Inferred).

**Wind, shadows, TAA, the high camera and the switch.** Each plant's points move with one whole-plant lean, computed once per plant (Inferred). Motion vectors come from the lean of the frame before. Shadows need the points drawn into each cascade too, or a stand-in. TAA needs the jitter applied to the points, so that a still plant's points land on the same sub-pixel spots as a triangle would (Inferred). From a high camera points work as well as from the side. The switch can blend with a dither over a band, since both forms sit on the same leaves and line up exactly (Inferred).

**Fit with kjk.**
- The 64-bit texture atomic (`TEXTURE_INT64_ATOMIC`) needs the Apple9 family on Metal, meaning M3 and later, and MSL 3.1 (`wgpu-hal-30.0.1/src/metal/adapter.rs:1087` and `:1272`, Checked). 64-bit buffer atomic minimum and maximum need Apple9, or Apple8 together with Mac2 (same file, `:1083`, Checked). On Vulkan they need `VK_KHR_shader_atomic_int64` (`wgpu-types-30.0.1/src/features.rs:1172` to `:1182`, Checked). A path without 64-bit atomics is a 32-bit depth `atomicMax` first, then a second pass that writes the id where the depth matches (Inferred).
- kjk has no compute rasteriser today. This is the largest engineering change of the families here. It also leaves Bevy's material path for the far plants, so motion vectors, the main pass's shading and the shadow cascades all need new code (Inferred).

**Risks.** Metal's atomics on older Macs, the resolve's edges against near plants, the holes and noise of points, and the size of the work (Inferred).

### 2.4 Prefiltered appearance

**What it is.** The look of many elements in a pixel is worked out in advance and drawn directly. Several techniques work at different scales.

- **Shading once per plant.** Past the band where per-pixel detail reads, the light a plant takes, its tint, its translucency toward the light and its sheen from the room's light can be computed once per plant. The cull's compute pass already visits each plant once per view ([crates/game_grass/src/flora_cull.wesl:133](../../crates/game_grass/src/flora_cull.wesl), Checked). The pixel shader then needs only the picture's colour, the plant's light and a gradient over its height. kjk already shades each plant "as one rounded mass" by bending normals toward a normal out from the plant's middle (`rounded`, [crates/game_grass/src/grass.wesl:1753](../../crates/game_grass/src/grass.wesl), Checked). Far away that rounded normal is most of what the eye reads (Inferred).
- **Normal distribution prefiltering.** When a normal map's mip levels average many directions, the averaged normal grows shorter. Toksvig turns that shortening into a wider highlight. LEAN mapping stores the first and second moments of the normals so that the hardware's linear filtering gives the right spread ([Olano and Baker, I3D 2010](https://userpages.cs.umbc.edu/olano/papers/lean/), Stated from the abstract). Kaplanyan, Hill, Patney and Lefohn widen the normal distribution over each pixel's footprint, found from the screen derivatives, which is temporally stable and works with normal maps ([Kaplanyan et al., HPG 2016](https://research.nvidia.com/publication/2016-06_filtering-distributions-normals-shading-antialiasing), Stated). Ghost of Tsushima blends each blade's normal toward its clump's normal and lowers gloss with distance, which stopped glittering highlights in the rain (flora techniques note, Stated there).
- **Coverage-keeping alpha mips.** Each mip level of an alpha-tested picture is rescaled so that the same share of texels passes the test (Castaño, Stated in the flora techniques note). kjk does this for KOTOR's grass under Enhanced lighting ([crates/game_grass/src/lib.rs:1094](../../crates/game_grass/src/lib.rs) to `:1108`, Checked). Whether the flora's sheet and the meshes' pictures get it was not checked here, as the culling note also left open.
- **Alpha to coverage.** The pixel's alpha becomes a share of its MSAA samples. wgpu 30 has the switch (`alpha_to_coverage_enabled`, `wgpu-types-30.0.1/src/render.rs:442`, Checked), but it needs MSAA. Bevy's TAA says that a camera with it "must also disable `Msaa`" (`bevy_anti_alias-0.20.1/src/taa/mod.rs:101`, Checked), and kjk's settings turn the anti-aliasing choice into either MSAA or a temporal method ([crates/game/src/settings.rs:2357](../../crates/game/src/settings.rs), Checked). So on the Ultra path, which needs TAA or DLSS, it does not fit (Inferred).
- **Stochastic transparency and hashed alpha.** A pixel is kept with the chance of its alpha, by a noise that TAA averages. kjk's grass dither already does this ([crates/game_grass/src/grass.wesl:1096](../../crates/game_grass/src/grass.wesl), Checked). Wyman and McGuire's hashed alpha keeps the noise stable in object space (flora techniques note, Stated there).
- **Aggregate appearance research.** The SGGX distribution represents microflakes by their projected area, which allows "robust linear interpolation and prefiltering" ([Heitz et al., SIGGRAPH 2015](https://research.nvidia.com/publication/2015-08_sggx-microflake-distribution), Stated). Vicini, Jakob and Kaplanyan say foliage behaves as an uncorrelated medium whose transmittance is exponential, while solid surfaces have linear transmittance, and they model the range between ([Vicini et al., SIGGRAPH 2021](https://dvicini.github.io/non-exponential-representation), Stated). For kjk this means a far stand's coverage grows with the length of the ray through it as 1 − e^(−density × length), which a slab or a per-plant impostor can use (Inferred). Weier et al. prefilter scenes with small networks on a sparse voxel grid, trained for 10 to 20 minutes per asset ([Weier et al., SIGGRAPH 2023](https://graphics.cg.uni-saarland.de/publications/weier-2023-neural-lod.html), Stated). That work targets path tracing and is not a fit for kjk's real-time path (Inferred).

**What it keeps and loses.** Per-plant shading keeps the plant's mean light, its lit top and dark side, its translucency and a soft sheen. It loses the sparkle of single leaves, the relief of each leaf and the contact shadow between leaves. Past 15 m to 22 m those are mostly sub-pixel or already faded in kjk (Checked for the contact shadows, Inferred for the rest). Normal prefiltering keeps the spread of light and removes flicker. It loses nothing the eye reads (Inferred).

**Band.** From about 12 m to the end of every layer (Inferred).

**Cost.** The pixel shader of a far plant would sample one or two textures and do a few multiplications, instead of three textures, two loops over up to 32 lights and a march of up to 36 steps (Checked for today, Inferred for the far shader). The cull pass gains one shading per plant per view, which is a few thousand to tens of thousands of evaluations, against millions of pixels (Inferred).

**Wind, shadows, TAA, the high camera and the switch.** The far shader's gust wave can modulate brightness per plant (Inferred). Shadows from the plant shadow map can be read once per plant at its middle, since far plants are small against the cascade's texels (Inferred). Prefiltering makes TAA's work easier. From a high camera the rounded normal still holds. The switch is a blend of the per-pixel and per-plant terms over a band of a few metres, judged by distance, so no plant changes all at once (Inferred).

**Fit with kjk.** It needs a far variant of the main pass's fragment shader, chosen per plant. The cull already sorts plants into lists per shape. A far list per shape, drawn with a far pipeline, fits that design (Inferred, from `flora_cull.wesl`'s far card lists, Checked at lines 148 to 153). Two pipelines per material mean more pipeline warm-up (Inferred).

**Risks.** A visible change of light at the switch if the per-plant light does not match the mean of the per-pixel light. The match must be tested on both lightmapped and unlit rooms, since the light comes from different places in each ([crates/game_grass/src/grass.wesl:1791](../../crates/game_grass/src/grass.wesl) to `:1801`, Checked).

### 2.5 Thinning with compensation

**What it is.** Past a distance, a share of the plants is left out, chosen by a stable hash, and the plants that stay grow to keep the field's look. Cook, Halstead, Planck and Ryu named this case "aggregate detail", complexity that comes from many simple elements, and rendered "a random subset" of the elements "altered statistically to preserve the overall appearance" ([Cook et al., SIGGRAPH 2007](https://graphics.pixar.com/library/StochasticSimplification), Stated from the abstract). From my reading of the paper, which I could not open again, they enlarge the kept elements by the inverse of the share kept, so the total area stays the same, and they move the kept elements' colours toward the mean, because fewer, larger elements in a pixel show more contrast than many small ones (Inferred, not checked against the text). A 2021 paper reimplements it by dropping 90% of leaves and scaling each kept leaf by √(1/λ), with λ the share kept (Stated in a search summary of [Hasselgren et al. 2021](https://arxiv.org/abs/2104.03989), not checked). Ghost of Tsushima drops three blades of four and spreads the rest twice as far (culling note, Stated there). AMD's grass sample drops from 32 to 2 blades per patch and widens the rest (flora techniques note, Stated there).

**What it keeps and loses.**
- It keeps the average colour, the coverage, the normal spread, the light through the plants, the top silhouette (which kept plants still make) and the depth. The contrast correction keeps the colour variation as it would look averaged (Inferred, from the paper's aim).
- It loses the exact plants. A careful eye can see that stands grow sparser and their plants larger. A kept plant that grows past its neighbours' height would change the top silhouette, so plants should widen, not grow taller (Inferred).
- It is not a blur. Every kept plant is still drawn sharp (Inferred).

**Band.** It can start where elements fall below a pixel, about 12 m to 15 m, and reach a kept share of 25% to 50% at the fade's end (Inferred).

**Cost.** The cost falls in proportion to the share kept. Replacing today's per-pixel fade from 15 m to 30 m with the same expected coverage made of whole plants would draw on average about half the plants in that band (Inferred, from the linear fade in squared distance).

**Wind, shadows, TAA, the high camera and the switch.** The kept plants keep today's motion. Shadows follow, since a cascade's cull can use the same hash, judged from the camera (Inferred). A plant that leaves fades over a short band by kjk's dither, so TAA blends it out (Inferred). From a high camera, sparser plants show more ground between them, so the widening matters more there (Inferred).

**Fit with kjk.** The test is a few lines in `flora_cull.wesl`, which already has each plant's distance and a hash of its point is cheap. The widening is a scale in the vertex shader, read from the plant's distance (Inferred). This is the smallest change of all the families.

**Risks.** Sparser, larger plants can read as a different kind of field. The contrast correction must be tuned by eye (Inferred).

### 2.6 Many plants as one far object, and impostors

**What it is.**
- **Per-plant impostors.** Each species is rendered offline from many directions over the upper half of a sphere into an atlas of colour, normal and depth. At runtime one card per plant blends the three nearest views (flora techniques note, F2, Stated there). With depth stored, the card can write a pixel depth offset, so it meets the ground and other plants at the right depth and takes contact shadows (Inferred).
- **Billboard clouds.** A model becomes a few dozen textured planes fitted to its surfaces, 32 planes for a model of 5,138 polygons in the original paper (flora techniques note, F3, Stated there).
- **Cluster impostors.** Several plants, or a whole patch of ground, are rendered together into one impostor. Decaudin and Neyret's forest prisms are this idea for trees (section 2.2). In kjk, plants are placed per walkmesh face by rules, so a patch impostor would not match the near plants' positions, and the switch would show (Inferred).
- **Texture-animated sway.** An impostor can sway as a whole by a lean of its card, and its picture can carry a few baked frames of frond motion. I found no primary source for baked sway frames in impostors of plants. Nanite stops skinning far trees below a tenth of the screen by default, so Epic too treats far plants as rigid ([Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage), Stated).

**What it keeps and loses.** A per-plant impostor keeps the plant's shape, its top view from a high camera, its colour, its baked normals and so its live light, its depth and its top silhouette. It loses the inner parallax of the plant as the camera circles, the views ghost as they blend, and it loses frond motion (flora techniques note, Stated there for the ghosting). A billboard cloud keeps more parallax and a real top, at more fill (Inferred).

**Band.** Ferns, broad leaves and chest-high grass from about 10 m to 15 m to the end of their layers, where they are 25 to 70 pixels tall (Inferred, from section 1). At 25 to 70 pixels a view atlas of 8 × 8 to 12 × 12 frames at 64 to 128 texels each is enough (Inferred).

**Cost.** 4 to 8 vertices per plant, against about 4,700 vertex invocations per fern per pass today. The pixel cost is one alpha-tested card per plant, which has more overdraw than the real mesh's sparse fronds but runs on larger triangles, so fewer quads run for nothing (Inferred, from Hable's estimate of shading runs on small triangles, flora techniques note).

**Wind, shadows, TAA, the high camera and the switch.** The card leans with the plant's gust, one value per plant. The mid layer's shadow cascades can draw the same card, alpha-tested, without dither, as the shader does for shadows today ([crates/game_grass/src/grass.wesl:1097](../../crates/game_grass/src/grass.wesl), Checked). Impostor shadows "look odd" when views blend (flora techniques note, Stated there). TAA averages the blend of views. From a high camera the upper-hemisphere atlas shows the rosette. The switch from the mesh needs a dither band, and the impostor's normals and colour must be baked with kjk's own shading so the seam does not show (Inferred).

**Fit with kjk.** An offline bake per species, which kjk would write, a texture array, and a far list per kind in the cull. The impostor is drawn by the flora's own material with a new shape, so it stays in Bevy's passes and keeps motion vectors (Inferred).

**Risks.** Ghosting at the switch distance, the bake's match with live shading, and odd shadows (Inferred, the last Stated in the flora techniques note).

### 2.7 Less work per vertex and per pixel far away

**What it is.** The same plants are drawn, but their far vertices and pixels run cheaper code.

- **Indexed draws.** With an index buffer, a vertex shared by several triangles can run once. GPUs reuse vertices in batches, not through one shared cache, so the reuse is partial ([Kerbl et al., HPG 2018](https://www.tugraz.at/institute/icg/research/team-steinberger/research-projects/gpu-rendering-pipelines/vertexreuse/), Stated from the record). With 0.6 to 1.2 points per triangle in kjk's meshes (section 1), and partial reuse, the shader would run about 1 to 1.5 times per triangle, against 3 today (Inferred). wgpu's Metal backend has indexed indirect draws (`draw_indexed_indirect`, `wgpu-hal-30.0.1/src/metal/command.rs:1608`, Checked). The flora's shader pulls its data by vertex number, so it would read the index from `vertex_index`, which an indexed draw supplies (Inferred). meshoptimizer, which kjk already depends on, orders indices for vertex reuse (culling note, Checked there for the crate).
- **A far vertex variant.** Past 15 m sway is already zero (section 1). A far variant would skip `frond_turn` and `pushed`, compute the position once in the prepass, since the plant moves only with the camera, and take one whole-plant lean from a gust value the cull computes per plant (Inferred). Horizon Zero Dawn's grass LOD 3 has no animated vertex program and samples no normal map (culling note, Stated there).
- **A far fragment variant.** This is section 2.4's per-plant shading.
- **Lower shading rate.** wgpu 30 has no variable rate shading (Checked, see the limits). kjk's upscalers already shade at a lower internal resolution (Inferred).
- **Shading in the vertex shader.** For a far fern there are about 9 vertex invocations per covered pixel (section 1). Moving shading into the vertex shader would cost more, not less, at kjk's far distances (Inferred). Shading per plant in the cull is the cheaper place.

**What it keeps and loses.** Indexed draws change nothing in the picture. The far vertex variant changes nothing past 15 m, since sway is already zero there, except that a gust lean would add motion the far field lacks today (Checked for today, Inferred for the change).

**Band.** Indexing helps at every distance. The variants fit past 15 m (Inferred).

**Cost.** Indexing divides vertex invocations by about 2 to 3. The far variant removes the frond math and one of the two prepass evaluations, perhaps halving the remaining vertex work of far plants (Inferred).

**Wind, shadows, TAA, the high camera and the switch.** The far variant's motion vectors are the camera's plus the gust lean. The cascades draw the far variant too. The switch at 15 m is invisible, because the near shader's sway is already zero there (Inferred, from the checked ease).

**Fit with kjk.** An index buffer per shape, written at load with meshoptimizer's ordering, a `draw_indexed_indirect` in `DrawFloraLists`, and a second vertex entry point for far lists. wgpu's indirect validation also checks indexed draws, which must stay on (culling note, Checked there for the validation).

**Risks.** Cards with many separate quads gain less from indexing. The far list doubles the number of lists per shape, and so the number of indirect draws, which on Metal is a CPU loop (culling note, Checked there).

### 2.8 Ground shaded as grass

**What it is.** Beyond the plants, or under the far band, the ground's own material takes the grass's colour, normal and light, so the field seems to go on. Ghost of Tsushima replaces the terrain's material with an artist-authored texture where its grass ends (culling note, Stated there). Toni Macaroni's engine shades the terrain with the grass meshes' normals, subsurface response and BRDF, with "the same model" on terrain and grass (grass note, Stated there). A Unity copy of Ghost of Tsushima's grass blends distant terrain's colour toward the grass's top colour (flora techniques note, G7, Stated there).

**How the seam disappears.** The ground must match the far plants on four things (Inferred).
- **Colour.** The mean colour that a pixel of near field shows at the switch distance, taken from the same cards and tints. At a grazing angle the eye sees the tips, so the ground takes the tips' colour, and from above more of the roots' colour. The share can follow the view angle, by the slab's coverage law of section 2.4.
- **Normal.** The rounded, upward-leaning normal spread of the tufts, not the floor's own normal map.
- **Light.** kjk's grass lighting (`shaped`, `through`, the sky term without a sun) applied to that normal.
- **Variation.** The same per-tuft tint hash, sampled on a grid of the tufts' spacing, so the far ground carries the near field's mottling.

**What it keeps and loses.** It keeps the average colour, its large variation and the spread of light. It loses the height of the field, the ragged top silhouette, parallax and the hidden bases of rocks. At a grazing angle its flatness can show as a carpet painted on the ground (Inferred). The slab of section 2.2 adds back what the flat ground loses.

**Band.** Beyond 30 m for the base carpet, where nothing is drawn today. Under the mid layer beyond its fade (Inferred). The litter, from about 8 m, as a floor layer matched to the litter pieces (flora techniques note, G1 and G4, Stated there).

**Cost.** Almost none. It is a change in the room shader on faces already drawn (grass note, Stated there).

**Wind, shadows, TAA, the high camera and the switch.** A brightness wave by the gust keeps the read of wind. Shadows are the ground's own. It is stable under TAA. From a high camera it looks most right. The switch is the same dither band as the slab's (Inferred).

**Fit with kjk.** Step 5 of the Ultra grass plan, "Not started" (grass note). The placement code knows the grass faces ([crates/asset_odyssey/src/grass.rs:95](../../crates/asset_odyssey/src/grass.rs), cited in the grass note).

### 2.9 Other ideas found

- **Smearing shaded ground pixels upward in screen space.** Toni found this idea but did not use it (grass note, Stated there). The closest write-up could not be opened. A screen-space pass cannot write correct depth or motion for what it smears, so TAA and contact shadows would see the flat ground (Inferred). I do not propose it.
- **Neural appearance prefiltering.** It targets offline path tracing (section 2.4). Not proposed.
- **A cached picture of the whole far field.** KOTOR areas are small and the camera moves freely, so a cache would need refreshing every few frames, and its parallax would be wrong (Inferred). Not proposed.

## 3. The families side by side

| Family | Keeps | Loses | Band in kjk | Cost against today's far triangles | Wind | Shadows | TAA | High camera | Metal and Vulkan | Size of the work |
|---|---|---|---|---|---|---|---|---|---|---|
| 2.1 Shells and fins | Colour, coverage from above | Gaps at a grazing view, straight edges | Carpet from above only | Vertex tiny, overdraw 8 to 16 layers | Shear of shells | Contact only | Dither per shell | Good | Yes | Medium |
| 2.2 Slab in a shell | Colour, coverage, height, ragged top, parallax in the slab | Single tufts, slab edge needs a skirt | Base carpet from 10 m on | One layer of pixels, 8 to 16 reads | Shear by gust | Contact, raised in the shadow map | Stable if the march is | Good | Yes | Medium |
| 2.3 Points | Real shape, silhouette, depth, normals | Fine edges, holes or noise | All kinds from 10 to 15 m | A tenth or less | Lean per plant | New work per cascade | Needs jitter | Good | 64-bit atomics on M3 and later only | Large |
| 2.4 Prefiltered shading | Mean light, translucency, soft sheen | Leaf sparkle and relief | All kinds from 12 m | Pixels a few times cheaper | Brightness wave | Read once per plant | Better | Good | Yes | Small to medium |
| 2.5 Thinning | Everything as an average, sharp plants | Exact plants, sparser stands | From 12 to 15 m | In proportion to the share kept | Unchanged | Unchanged | Dither on leaving | Needs widening | Yes | Small |
| 2.6 Impostors | Shape, top view, normals, depth | Inner parallax, ghosting, frond motion | Big kinds from 10 to 15 m | 4 to 8 vertices a plant | Lean per plant | Card in cascades, odd | Blend of views | Good | Yes | Medium |
| 2.7 Cheaper vertex work | Everything | Nothing | All distances (index), past 15 m (variant) | 2 to 3 times fewer vertex runs, then about half | Adds a far lean | Unchanged | Unchanged | Unchanged | Yes | Small |
| 2.8 Ground as grass | Mean colour, light | Height, silhouette, parallax | Beyond 30 m, litter from 8 m | Almost none | Brightness wave | Ground's | Stable | Best | Yes | Small |

Every cell is Inferred from the sections above.

## 4. Three combinations to build and record

These are three ways to combine the families by distance. Each keeps today's plants near the camera. Each lands indexed draws first (section 2.7), because they change nothing in the picture and help every combination. None of the three is called the best. David chooses after seeing them recorded.

| Band | A. Same plants, cheaper | B. Plants become pictures | C. Plants become points |
|---|---|---|---|
| 0 to 12 m (litter to 8 m) | Today's plants, indexed | Today's plants, indexed | Today's plants, indexed |
| Litter beyond 8 m | Floor layer matched to the pieces (2.8) | Floor layer matched to the pieces (2.8) | Points (2.3) to 18 m, then the floor layer |
| Base carpet, 12 to 30 m | Today's cards with the far vertex variant (2.7), per-plant shading (2.4), and thinning with compensation in place of the dither fade (2.5) | Raised slab ray-marched in a shell (2.2), with tufts thinning out over 10 to 14 m | Points and lines (2.3) |
| Ferns, broad leaves, 12 to 30 m | The same meshes with the far vertex variant, per-plant shading and thinning | Per-plant impostors with depth and normals (2.6) | Points (2.3) |
| Chest-high grass, 15 to 60 m | The same, thinning to about 25% kept at 60 m | Impostors for the mesh clumps, today's cards with per-plant shading | Points (2.3) |
| Beyond 30 m on grass faces | Ground shaded as grass (2.8) | The slab continues to the end of the view | Ground shaded as grass (2.8) |
| Wind past 15 m | A gust lean per plant and a brightness wave, both new | A card lean and the slab's shear, both new | A lean per plant, new |
| Expected cut of far vertex and triangle work | 3 to 6 times | 5 to 15 times | 4 to 10 times |
| Main risks | Sparser stands, a light seam at the switch | Ghosting, the slab's seam and edge | Metal atomics, holes and noise, a new render path |

The expected cuts are Inferred. They come from the shares of section 1 and the cost per far plant in each family. They apply to the views that the far band dominates, such as the meadow of 401dxn. On the jungle trail of 402dxn, rooms hide more of the far field, so the cuts there will be smaller. The near band's share sets the ceiling. With today's plants kept to 12 m, the near band holds about 16% of a 30 m layer's plants, so no far form alone can give more than about 6 times on that layer. Indexing lowers the near band's cost too, which is why every combination starts with it (Inferred, arithmetic).

### What the recordings should show

Each combination is recorded next to today's look, with the same walk and the same cameras, in both test areas. `KJK_FLORA_LOG` gives the plant and triangle counts of each pass. Frame times are taken only if David asks for them.

**On the 402dxn jungle trail.**
- The standard third-person walk along the trail, at the usual camera height. This shows whether the stands beside the path still read as dense and whole as they recede, and whether any change of brightness or colour runs along the path at 12 m.
- A walk toward a stand of ferns from 30 m to 5 m, so each plant crosses every switch. This shows popping, ghosting in B, sparser plants in A and holes in C.
- A slow sideways step past trunks and rocks. This shows the top silhouette of the stands against the darker jungle behind them, and the parallax between near and far stands.
- A still camera for 10 seconds. This shows shimmer and crawling under TAA and DLSS, which a moving camera hides.

**On the 401dxn meadow.**
- A slow turn of 360° at the middle of the meadow, at the usual camera pitch and again looking down from high. This shows the far carpet's colour against the near carpet's, the far edge of the grass faces, and, in B, the slab's edge and its view from above.
- A still camera in wind for 10 seconds, looking across the meadow. This shows whether gusts read as waves past 15 m, which they do not today.
- The camera low, looking across the meadow toward the rocks and the sky. This shows the ragged top silhouette at a grazing angle, which is where shells would fail and where the slab and points must hold.
- Rain and a lightning flash. This shows whether far plants take the flash and the wet sheen as the near ones do.

## Facts I could not check

- Where the flora's triangles actually sit by distance. The other conversation's count will replace the uniform shares of section 1.
- Whether the flora's frame time is set by its vertex work, its triangle setup, or its pixel shading, on each machine. Nothing was measured, and the split decides which family pays most.
- The real vertex reuse of indexed draws with kjk's vertex pulling on Apple GPUs, NVIDIA Pascal and Turing. Kerbl et al.'s measurements cover desktop GPUs of 2018.
- The unique vertex counts of the meshes after the import splits points by normal and uv. Section 1 counts only the OBJ files' points.
- Whether the flora's sheet and the meshes' pictures get coverage-keeping mips.
- The exact bands and the slicing of Boulanger et al.'s grass, which needs the thesis.
- The exact area and contrast corrections of Cook et al., which need the paper.
- Which Mac David benches on. The points of combination C need 64-bit atomics that only M3 and later have in textures, and M2 or later in buffers.
- The cost of writing a pixel depth offset in both the prepass and the main pass on Metal's tile-based GPUs.

## Sources

Talks, papers and project pages.

- Lengyel, Praun, Finkelstein and Hoppe, "Real-Time Fur over Arbitrary Surfaces", I3D 2001. https://hhoppe.com/proj/fur/
- Neyret, "Modeling, Animating, and Rendering Complex Scenes Using Volumetric Textures", IEEE TVCG 1998. https://evasion.inrialpes.fr/Publications/1998/Ney98
- Decaudin and Neyret, "Rendering Forest Scenes in Real-Time", EGSR 2004. https://evasion.inrialpes.fr/Publications/2004/DN04 and https://phildec.users.sourceforge.net/Research/Forest.php
- Boulanger, Pattanaik and Bouatouch, "Rendering Grass in Real Time with Dynamic Lighting", IEEE CG&A 2009. https://dblp.dagstuhl.de/rec/journals/cga/BoulangerPB09.html and the SIGGRAPH 2006 talk https://history.siggraph.org/learning/rendering-grass-terrains-in-real-time-with-dynamic-lighting-by-boulanger-pattanaik-and-bouatouch
- Boulanger, "Real-time Realistic Rendering of Nature Scenes with Dynamic Lighting", PhD thesis, UCF 2008. https://stars.library.ucf.edu/etd/3508 (PDF not reachable)
- Porcino, summary of Boulanger's grass (secondary). https://nickporcino.com/meshula-net-archive/posts/post119
- Loubet and Neyret, "Hybrid Mesh-volume LoDs for All-scale Pre-filtering of Complex 3D Assets", CGF 2017. https://hal.archives-ouvertes.fr/hal-01468817v1
- Heitz, Dupuy, Crassin and Dachsbacher, "The SGGX Microflake Distribution", SIGGRAPH 2015. https://research.nvidia.com/publication/2015-08_sggx-microflake-distribution
- Vicini, Jakob and Kaplanyan, "A Non-Exponential Transmittance Model for Volumetric Scene Representations", SIGGRAPH 2021. https://dvicini.github.io/non-exponential-representation
- Weier, Zirr, Kaplanyan, Yan and Slusallek, "Neural Prefiltering for Correlation-Aware Levels of Detail", SIGGRAPH 2023. https://graphics.cg.uni-saarland.de/publications/weier-2023-neural-lod.html
- Deussen, Colditz, Stamminger and Drettakis, "Interactive Visualization of Complex Plant Ecosystems", IEEE Visualization 2002. https://hal.archives-ouvertes.fr/inria-00606721
- Schütz, Kerbl and Wimmer, "Rendering Point Clouds with Compute Shaders and Vertex Order Optimization", 2021. https://arxiv.org/abs/2104.07526
- Schütz, Kerbl and Wimmer, "Software Rasterization of 2 Billion Points in Real Time", 2022. https://arxiv.org/abs/2204.01287 and https://github.com/m-schuetz/compute_rasterizer
- Cook, Halstead, Planck and Ryu, "Stochastic Simplification of Aggregate Detail", SIGGRAPH 2007. https://graphics.pixar.com/library/StochasticSimplification (PDF not reachable)
- Hasselgren, Munkberg, Lehtinen, Aittala and Laine, "Appearance-Driven Automatic 3D Model Simplification", 2021. https://arxiv.org/abs/2104.03989
- Olano and Baker, "LEAN Mapping", I3D 2010. https://userpages.cs.umbc.edu/olano/papers/lean/
- Kaplanyan, Hill, Patney and Lefohn, "Filtering Distributions of Normals for Shading Antialiasing", HPG 2016. https://research.nvidia.com/publication/2016-06_filtering-distributions-normals-shading-antialiasing
- Wyman and McGuire, "Hashed Alpha Testing", I3D 2017. https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf
- Kerbl, Kenzel, Ivanchenko, Schmalstieg and Steinberger, "Revisiting the Vertex Cache", HPG 2018. https://www.tugraz.at/institute/icg/research/team-steinberger/research-projects/gpu-rendering-pipelines/vertexreuse/

Engine documentation.

- Epic, Nanite Foliage (Nanite Voxels, skinning and screen size). https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage

Secondary sources on shells.

- 80.lv on stacked-plane grass. https://80.lv/articles/classic-video-games-trick-for-rendering-grass-fur/
- Polycount thread on shells. https://polycount.com/discussion/comment/1176793
- A student project on shell texturing. https://stan4dbunny.github.io/Shell-Texturing

Crate source, read locally.

- bevy_pbr 0.20.1, `src/meshlet/visibility_buffer_software_raster.wesl` and `src/meshlet/resolve_render_targets.wesl`. https://docs.rs/crate/bevy_pbr/0.20.1/source/
- bevy_anti_alias 0.20.1, `src/taa/mod.rs`. https://docs.rs/crate/bevy_anti_alias/0.20.1/source/
- wgpu-types 30.0.1, `src/features.rs` and `src/render.rs`. https://docs.rs/crate/wgpu-types/30.0.1/source/
- wgpu-hal 30.0.1, `src/metal/adapter.rs`, `src/metal/command.rs` and `src/vulkan/adapter.rs`. https://docs.rs/crate/wgpu-hal/30.0.1/source/

kjk code, notes and data.

- `crates/game_grass/src/grass.wesl`, `crates/game_grass/src/lib.rs`, `crates/game_grass/src/flora_cull.rs`, `crates/game_grass/src/flora_cull.wesl`, `crates/game_grass/src/flora_shadow.rs`, `crates/game/src/grass_blades.rs`, `crates/game/src/flora.rs`, `crates/game/src/viewer.rs`, `crates/game/src/scene.rs`, `crates/game/src/settings.rs`, `crates/game_render/src/odyssey_parallax.wesl`, `crates/game_render/src/saber_capsule.wesl`.
- The flora file `401dxn.chestac.toml` and the meshes in `flora/meshes` and `flora/pieces`, in `kjk-support/dxun-grass/remaster/`.
- The culling note, `docs/research/2026-12-17-flora-culling-and-detail.md`.
- The flora techniques note, `docs/research/2026-12-13-flora-techniques.md`.
- The grass note, `docs/research/2026-12-12-youtube-grass-technique.md`.
- The rock rendering note, `docs/research/2026-12-13-rock-rendering.md`.
