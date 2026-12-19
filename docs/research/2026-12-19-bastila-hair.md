# Bastila's hair for the photoreal hero head

This note was researched on 2026-12-19 for the photoreal hero Bastila Shan from KOTOR 1.
The hero head is a fixed, hand-made asset with authored maps. It is not a slider head, and the character designer is out of scope for it. Code from the `hair-3d` branch and the designer is borrowed only where it helps the hero hair.

The note answers six questions. How the hair cards should be shaded. How they should be drawn in kjk's renderer. How the hair should cast shadows on itself and on the skin. How to reproduce her hair shape faithfully, with an LLM such as Claude working in Blender. How the hair should move. And which steps make up the pipeline.

It builds on two earlier notes and does not repeat them.

- [2026-11-19-drawn-and-procedural-hair.md](2026-11-19-drawn-and-procedural-hair.md) covers Fu et al.'s field method, Yuksel's hair meshes, Choe and Ko's wisps, and a first look at DiffHairCard, Strands2Cards and Epic's card generator.
- The first survey for this task (section 5 of `2026-12-19-bastila-ai-tools-survey.md`) lists the image-to-strand models and the classic shading models by name.

Every claim carries a link to a paper, a project page, official documentation, a talk or source code. Claims about kjk and Bevy come from the source code, and the note names the file. A sentence that starts with "I infer" is my own conclusion and not a fact from a source. Licences are not a filter here. A tool gets at most one neutral line about its licence.

Terms used in this note.

- A **card** is a flat strip of polygons with a hair texture whose alpha gives the hair's coverage.
- A **strand** is one hair stored as a polyline. A **guide strand** is a strand that a person or a program places by hand, from which many other strands are made.
- The **shell** is Bastila's KOTOR hair mesh, used as the outer limit of the new hair.
- The **tangent** of a hair is the direction in which it runs. Hair shading uses it in place of the surface normal.
- **R**, **TT** and **TRT** are the three paths of light in a hair fibre. R reflects off the surface. TT goes through the fibre. TRT goes in, reflects once inside, and comes back out. These terms are defined by Marschner et al. ([2003](http://www.graphics.stanford.edu/papers/hair/hair-sg03final.pdf)).
- **Coverage** is the share of a pixel that the hair covers.

## Summary

- **Shading.** The best documented model for cards in a forward renderer is the `HairShading()` function of Unreal Engine, which Unreal uses for strands, cards and helmet meshes alike ([HairBsdf.ush](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Shaders/Private/HairBsdf.ush)). It needs no lookup table and no per-strand data. It can be ported to WGSL as a new surface of kjk's own material. Its "fake multiple scattering" term carries most of the colour of card hair.
- **Drawing.** I recommend a hashed alpha test that TAA or DLSS resolves, coverage-preserving mips, and a card order sorted once from the inside of the hair to the outside. Optionally, a second, thin blended pass gives the outline a soft edge. kjk already has coverage-preserving mips and alpha to coverage under MSAA. Bevy's order-independent transparency does not fit, because it refuses MSAA and writes no motion.
- **Shadows.** Baked ambient occlusion, a root-to-tip gradient, a sphere for the skull's occlusion and a transmittance estimate from the depth of kjk's shadow tiles can all be done in the shader. A soft, partly see-through shadow of the hair on the skin needs a new pass, for example a small deep opacity map for the head. Under Shadows at Ultra, the shadow ray can also add up the hair's opacity, which needs only shader work.
- **Shape.** Bastila's KOTOR hair is not a closed mesh. It has 37 open edges and 44 triangles drawn twice. It must be closed before it can bound anything. The research that fits the problem best fills a closed coarse hair mesh with strands. One such method, published in August 2026, needs no training and could be rebuilt in Blender. An LLM can do most of the steps through Blender's Python API and check its work with numbers measured against the shell. David still has to choose the references, say which way the hair runs inside the knot, and judge the likeness.
- **Image-to-strand models are weak on her style.** DiffLocks states that its training set has no ponytails and no buns. None of the other image methods reports a result on a bun. They are helpers for detail, not a way to get her outline.
- **Movement.** kjk's strand solver already turns her KOTOR dangly hair into strands that meet the body's capsules. Hero cards need to be skinned to a few chains of strand points, one chain for each tail and each lock in front of the ear. The knot and the swept-back hair stay still.

## What KOTOR's hair gives us

### The meshes

Bastila's head model `p_bastilah` has two dangly meshes for hair. The mesh `hair` has 362 vertices and `hairbangs` has 120 vertices. Both use the head's texture `p_bastilah04`.

I measured the two meshes as the head-paint viewer exports them (`crates/character_customisation/tools/viewer-data/hair/p_bastilah.json` in the head-paint worktree). The facts are these.

- Together they have 476 triangles.
- When vertices at the same place are merged, 261 places remain.
- 37 edges belong to only one triangle. So the mesh has holes and open borders.
- 44 triangles appear twice, once for each side. 41 edges are shared by four triangles and 5 edges by three. Those are the doubled, two-sided sheets.
- The triangles form three separate pieces. One has 434 triangles. The other two have 21 triangles each. I infer that the two small pieces are a mirrored pair, most likely the locks in front of the ears.
- The hair spans about 19 cm from side to side, 33 cm from the tips of the tails to the top of the knot, and 22 cm from front to back.

I infer three consequences. A signed distance field of this mesh has no reliable sign until the holes are closed and the doubled sheets are removed. The knot and the tails are the parts whose volume is real. The bangs and the ear locks are thin sheets and give an outline, not a volume.

### The motion data

KotorBlender imports a dangly mesh's per-vertex constraints as a vertex group named `constraints`, with each weight equal to the constraint value divided by 255. It stores the period, tightness and displacement as object properties ([danglymesh.py](https://github.com/OpenKotOR/kotorblender/blob/master/io_scene_kotor/scene/modelnode/danglymesh.py)). A constraint of 0 holds a vertex still, so these weights show which parts of her hair the original game lets swing.

kjk's strand solver measures her two tails at 18 mm wide (`crates/loose/src/tress.rs`, the comment on `WIDTH_FINE`).

### What hair-3d already has for her

The `hair-3d` branch describes her style in `crates/character_customisation/head/head_hair/styles/p_bastilah.json`. The style file says that the hair is swept back from the forehead to a raised knot at the back of the crown, about 35 mm high. It has thin bangs from a ridge over the front hairline, one lock in front of each ear down to the jaw, and two tails at the nape. Commit `aaed76c11` makes the tails into tubes whose radius swells and narrows along their length, with a profile of ten radii.

The branch's crate solves a flow field around the head in the way of Fu et al. 2007, grows strands along it and bakes them into a cap, cards and an atlas. It is written for the designer's procedural heads. I infer that three of its pieces help the hero hair. Its style file is a measured description of her hair that a script can turn into the first guide strands. Its field solver is a Rust implementation of the direction-field step that section 4 needs. And its tube profile for the tails is a good first shape for the tail cards.

## 1. Shading hair cards

### The models side by side

| Model | What it computes | Inputs a card needs | Where it fits |
|---|---|---|---|
| Kajiya-Kay with Scheuermann's two highlights (ATI, 2004) | A wrapped diffuse term and two shifted highlights along the tangent | Tangent, a shift texture, a noise mask for the second highlight, vertex AO | Cheap and art-directed. It has no light from behind and no physical colour |
| Marschner et al. 2003 | R, TT and TRT lobes, each a longitudinal Gaussian times an azimuthal term | Tangent, absorption, roughness | The physical reference. It is too costly to evaluate in full in a game |
| Karis 2016, Unreal's `HairShading()` | Marschner's lobes with closed-form fits, plus a fake multiple scattering term | Tangent, base colour, roughness, specular, scatter, backlit, a shadow value | The best documented real-time model for cards |
| Frostbite (Tafuri, 2019) | Marschner's lobes with a lookup table for TT and dual scattering | The same, plus a count of hairs along the light path | Strand hair with deep opacity maps |
| Indiana Jones and the Great Circle (2025) | Marschner without glints, a scale per lobe for artists, self-shadowing baked offline | The same, plus baked spherical harmonics | Strand hair, shaded per vertex |

### Kajiya-Kay and Scheuermann

Kajiya and Kay shade a hair as a thin cylinder. The specular term is the cosine between the view direction and the cone of mirror directions around the fibre, raised to a power. AMD TressFX implements it in `ComputeDiffuseSpecFactors` ([TressFXLighting.hlsl](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/Shaders/TressFXLighting.hlsl)).

Scheuermann built his version for ATI's Ruby demo, whose hair was layered card patches ([GDC 2004 slides](https://web.engr.oregonstate.edu/~mjb/cs557/Projects/Papers/HairRendering.pdf), [SIGGRAPH 2004 sketch](https://history.siggraph.org/wp-content/uploads/2022/12/2004-Talks-Scheuermann_Practical-Real-Time-Hair-Rendering-and-Shading.pdf)).

- The shader reads four textures. They are a base texture of stretched noise, an alpha texture, a specular shift texture and a specular noise texture that masks the sparkles.
- The diffuse term is `0.75 · N·L + 0.25`, with N the card normal. The sketch says that the Kajiya-Kay diffuse term "looks too bright without proper self-shadowing".
- Each highlight shifts the tangent toward the card normal by `T + shift · N`. The shift is a constant plus the shift texture's value minus 0.5. The two highlights use two different constants.
- The second highlight is tinted by the hair's own colour and multiplied by the noise mask. It stands in for the glints of the TRT path.
- The slides and the sketch give opposite signs for the shift. Neither gives values for the exponents.

Two shipped engines give default values. TressFX uses an exponent of 14.4 for the first highlight and 11.8 for the second. It rotates the first highlight toward the root by twice a cone angle of 10 degrees, and the second toward the tip by three times that angle ([TressFXSettings.h](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/TressFX/TressFXSettings.h)). Unity HDRP's "Approximate" hair, which Unity documents as suited to hair cards, defaults to shifts of 0.1 and −0.1 and a smoothness of 0.5 ([HDRP hair master stack](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@14.0/manual/master-stack-hair.html)).

### Marschner

Marschner et al. give the parameters of real hair in their Table 1 ([paper](http://www.graphics.stanford.edu/papers/hair/hair-sg03final.pdf)). The index of refraction is 1.55. The R lobe is shifted by −10 to −5 degrees and is 5 to 10 degrees wide. The TT lobe is shifted by minus half the R shift and is half as wide. The TRT lobe is shifted by minus one and a half times the R shift and is twice as wide. The R lobe is white. TT and TRT take the colour of the fibre's absorption.

d'Eon et al. (Weta, 2011) replaced the longitudinal Gaussian with a form built on a Bessel function, so that the model conserves energy ([DOI](https://doi.org/10.1111/j.1467-8659.2011.01976.x)). Chiang et al. (Disney, 2016) gave a mapping from an artist's colour to an absorption coefficient. Unreal ports it as `HairColorToAbsorption` ([HairShadingCommon.ush](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Shaders/Private/HairShadingCommon.ush)).

### Unreal's hair shading model

Karis presented Unreal's model in 2016 ([slides](https://blog.selfshadow.com/publications/s2016-shading-course/karis/s2016_pbs_epic_hair.pdf)). The slides keep their formulas in images. The numbers below come from the shipping function `HairShading()` in [HairBsdf.ush](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Shaders/Private/HairBsdf.ush), which needs a linked Epic account to read on GitHub.

- The index of refraction is 1.55, with Schlick's Fresnel.
- The lobes are shifted by −0.07, +0.035 and +0.14 radians for R, TT and TRT. That is −4, +2 and +8 degrees.
- With r the roughness, the lobe widths are r², r²/2 and 2r². An `Area` term is added to every width.
- The modified index of refraction is fitted as `1.19 / cosθd + 0.36 · cosθd`.
- The azimuthal term of TT is `exp(−3.65 · cosφ − 3.98)`. The azimuthal term of TRT is `exp(17 · cosφ − 16.78)`.
- The absorption of TRT is the base colour raised to the power `0.8 / cosθd`.

The fake multiple scattering term matters most for cards, because cards have no strands to scatter light between. Karis calls it "a giant artistic hack and not physically based in the slightest". The shipping code computes it in five steps.

1. It builds a fake normal. That normal is the view direction with its component along the hair removed.
2. It takes a wrapped Lambert term, `(fakeNormal·L + 1) / 4`.
3. It blends that term with `1 − |T·L|`, a Kajiya-Kay style diffuse, at a weight of 0.33.
4. It tints the result toward a more saturated base colour as the shadow value falls below 1. This stands in for light that travelled farther through the hair.
5. It scales the result by the square root of the base colour and by the material's Scatter input.

For ambient light from a cubemap, Unreal samples along the fake normal and sets `Area` to 0.2, which widens every lobe ([AmbientCubemapComposite.usf](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Shaders/Private/AmbientCubemapComposite.usf)). Karis describes this as raising the roughness for a wider light source.

The material's inputs are Base Color, Scatter, Specular, Roughness, Tangent, Backlit, Ambient Occlusion and Pixel Depth Offset ([shading models](https://dev.epicgames.com/documentation/en-us/unreal-engine/shading-models-in-unreal-engine)). Backlit scales the TT lobe.

### Multiple scattering

There are three published ways to approximate the light that bounces between hairs.

- **Karis's fake term** needs only one shadow value per light, which kjk already computes (see section 3). It is the only one of the three that suits cards without extra data.
- **Dual scattering** by Zinke et al. (2008) splits the scattered light into a global part along the path to the light and a local backscatter part ([paper as reprinted in NVIDIA's 2010 course](https://developer.download.nvidia.com/presentations/2010/SIGGRAPH/HairCourse_SIGGRAPH2010.pdf)). The global part needs the number of hairs between the point and the light. The paper sets its two density factors to 0.7 in all its results and says that 0.6 to 0.8 suits real hair. Frostbite counts the hairs with 4 deep opacity map layers ([Tafuri 2019](https://www.advances.realtimerendering.com/s2019/hair_presentation_final.pdf)).
- **Baked self-shadowing.** MachineGames bakes, offline and with ray tracing, the average number of scattering events per direction as spherical harmonics, with at most 5 events ([Indiana Jones hair slides, 2025](https://www.advances.realtimerendering.com/s2025/content/Strand%20Hair%20in%20IJGC%20-%20Final%20Slides%20(Post-Conference).pdf)). The same slides say that in the end "only a couple of assets still use hair cards".

I infer that Bastila's hair does not move much relative to her head, except the tails and the ear locks. So a bake of this kind, stored per card vertex, is a real option for her. It would give the knot a dark, dense inside under every light.

### Flow maps for the highlight direction

A card shader gets the hair's direction in one of three ways.

1. From the card's UV layout. Unreal's card tangent defaults to the V direction of the card's texture space when no tangent texture is bound ([HairCardsAttributeCommon.ush](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Shaders/Private/HairStrands/HairCardsAttributeCommon.ush)).
2. From a tangent texture in the card's texture space. Unreal's generator bakes it from the strands as an RGB8 texture decoded as `x · 2 − 1` ([setting up cards](https://dev.epicgames.com/documentation/unreal-engine/setting-up-cards-and-meshes-for-grooms-in-unreal-engine)). Scheuermann already suggested such a "tangent map" in 2004.
3. From a scalar shift texture, as in Scheuermann's method. It moves the highlight up and down the hair but does not turn it.

Artists who paint flow maps by hand use Substance 3D Painter's normal channel with a path-following brush, because the program has no flow channel ([Adobe documentation](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/advanced-channel-painting/flow-map-painting?lang=en)). I infer that baked tangents are better for Bastila, because they come from the strands themselves. A painted map is only needed for cards made without strands.

### Shading at a distance

Unreal keeps the same `HairShading()` function for strands, cards and helmet meshes. Only the geometry and the inputs change between levels of detail ([groom level of detail](https://dev.epicgames.com/documentation/unreal-engine/setting-up-level-of-detail-for-grooms-in-unreal-engine?lang=en-US)). The one distance control I found in Unreal's code is a mip bias on the coverage texture, `r.HairStrands.Cards.CoverageBias`, clamped to −16 to 16.

Two effects change with distance.

- **Coverage.** Ordinary mips average alpha, so cards thin out and vanish at a distance. Section 2 covers the fixes.
- **Specular sparkle.** A narrow highlight on a quickly changing tangent sparkles when many hairs fall in one pixel. Toksvig widened the highlight of a normal map by the shortening of the averaged normal in each mip ([Toksvig 2006](https://developer.download.nvidia.com/whitepapers/2006/Mipmapping_Normal_Maps.pdf)). I infer that the same trick works for a tangent texture whose mips are not renormalised. The shader would add the measured spread to Unreal's `Area` term. I found no hair source that does this.

MetaHuman's own levels of detail use strands at LOD 0 and 1, cards from LOD 0 to 4 with 30,000, 15,000, 10,000, 3,000 and 1,500 vertices, and plain helmet meshes at LOD 5 to 7 with 500, 250 and 100 vertices ([MetaHuman LOD specification](https://dev.epicgames.com/documentation/en-us/metahuman/platform-support-and-lod-specifications-for-metahumans)). KOTOR's own hair, with 362 and 120 vertices, falls in the helmet range.

### The inputs Bastila's cards should carry

Unreal's "Card Default" texture layout is a good target for the card bake ([GroomAssetCards.cpp](https://github.com/EpicGames/UnrealEngine/blob/release/Engine/Plugins/Runtime/HairStrands/Source/HairStrandsCore/Private/GroomAssetCards.cpp)). It has six textures.

| Texture | Format | What it does |
|---|---|---|
| Depth | R8 | A depth offset added to the pixel's depth. It gives the card volume in depth tests and contact shadows |
| Coverage | R8 | The hair's opacity |
| Tangent | RGB8 | The hair's direction in the card's texture space |
| Attributes | RGB8 | The root's UV on the scalp, the position along the hair from 0 at the root to 1 at the tip, and a random value per hair |
| Material | RGBA8 | Colour and roughness |
| Auxiliary | RGBA8 | Free for the user |

A "Card Compact" layout packs the same data into three textures. The random value per hair varies the colour, the roughness and the highlight shift from one hair to the next. The position along the hair darkens the roots, lightens the tips and can thin the coverage toward the tips.

### What fits kjk

kjk draws characters with its own material (`OdysseyMaterial` in `crates/game/src/material.rs`, shaded by `odyssey.wesl`), not with Bevy's `StandardMaterial`. Bevy's `StandardMaterial` has an anisotropy setting from the glTF `KHR_materials_anisotropy` extension (`bevy_pbr` 0.20.1, `pbr_material.rs`). That setting stretches an ordinary specular lobe. It is not a hair model.

kjk's lighting plan already computes one visibility value per light and pixel, whatever casts the shadow (`docs/LIGHTING-PLAN.md`, decision 3). Unreal's `HairShading()` needs exactly that value for its scatter tint.

I infer this route. Port `HairShading()` to WGSL as a new hair surface in `odyssey.wesl`, used only by the hero hair under Enhanced lighting. Feed it the Card Default textures. Use the fake multiple scattering term with kjk's per-light visibility. Use Unreal's `Area = 0.2` trick for the ambient light. Keep Frostbite's lookup table for TT as a later step, in case her dark brown hair looks wrong when lit from behind.

## 2. Drawing the cards

### What Bevy 0.20.1 offers

These facts come from Bevy's 0.20.1 source in the cargo registry.

- **The alpha modes.** `AlphaMode` has Opaque, Mask, Blend, Premultiplied, AlphaToCoverage, Add and Multiply (`bevy_material/src/alpha.rs`).
- **Mask** goes to the `AlphaMask3d` phase. The depth prepass and the shadow pass draw it with `MAY_DISCARD`, so they run the material's cut (`bevy_pbr/src/material.rs`, `alpha_mode_pipeline_key`, and `prepass/mod.rs`).
- **AlphaToCoverage** goes to the opaque phase. Under MSAA it turns on the pipeline's alpha to coverage. With MSAA off it falls back to `MAY_DISCARD`, which is a mask at 0.5. The doc comment in `alpha.rs` says the same.
- **Blend, Premultiplied, Add and Multiply** go to the `Transparent3d` phase. The prepass skips them. The phase is sorted back to front by one distance per entity, taken from the mesh's centre plus the material's depth bias (`bevy_core_pipeline/src/core_3d/mod.rs`, `TransparentSortingInfo3d::sort_distance`). Bevy never sorts the triangles inside one mesh.
- **Shadows.** Every alpha mode except Opaque casts with `MAY_DISCARD`, blended ones included (`bevy_pbr/src/render/light.rs`).
- **Order-independent transparency.** `OrderIndependentTransparencyPlugin` builds a per-pixel linked list of fragments in one pass and sorts and blends them in a full-screen resolve (`bevy_core_pipeline/src/oit/mod.rs`). By default it sorts at most 8 fragments exactly and sizes its buffer for 4 fragments per pixel on average. It works only for Blend, Premultiplied and Add, and only when the material turns it on. It panics when the camera has MSAA. It needs the GPU feature `FRAGMENT_WRITABLE_STORAGE`.
- **Contact shadows.** Bevy 0.20.1 has a `ContactShadows` camera component that marches the depth prepass toward the light (`bevy_pbr/src/contact_shadows.rs`). It needs the depth prepass.

### What kjk does today

- KOTOR's hair textures with alpha on a skinned head are drawn as the `OpaqueAlpha` surface. kjk maps it to `AlphaMode::Blend` with depth writes kept and draws it first among the blended surfaces (`material.rs`, `Material::alpha_mode` and `depth_bias`).
- Under a temporal resolve, a blended surface writes depth and motion only through a "motion proxy", and only where its alpha is at least 0.98 (`PROXY_SOLID` in `material.rs`). The rest of it moves with whatever is behind it.
- A punch-through texture is the `Cutout` surface. kjk maps it to `AlphaMode::Mask`, and its shader cuts at an alpha of 0.35 (`PUNCH_THROUGH_CUT`).
- Under MSAA, kjk's material already turns on alpha to coverage and sharpens the alpha by its screen-space derivative (`material.rs`, the `a2c` key, and `odyssey.wesl`'s `ALPHA_TO_COVERAGE` block).
- Under Enhanced lighting, cut-out textures already get coverage-preserving mips, unless `KJK_ALPHA_MIP_COVERAGE=off` is set (`alpha_mip_coverage_enabled` in `material.rs`).
- The anti-aliasing choices are MSAA with 1, 2 or 4 samples, Bevy's TAA, DLSS, FSR 3.1 and kjk's own temporal upscaler (`crates/game/src/temporal.rs`).
- kjk registers Bevy's OIT settings as a camera feature (`extract_gates.rs`), but I found no camera that turns it on.

I infer one consequence for the hero hair. Drawn as KOTOR's hair is drawn today, its soft fringes write no motion under TAA. A swinging tail would then smear. The hero hair should write its own depth and motion everywhere it is drawn.

### The published methods

**Alpha test and its mips.** Wyman and McGuire give three reasons why alpha-tested cards vanish at a distance ([Hashed Alpha Testing, 2017](https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf)). Mips average the alpha. The binary test erodes a hair one pixel wide to nothing. And small cards fall between samples. Castaño's coverage-preserving mips fix the first reason. For each mip, a bisection finds the threshold that keeps the base level's coverage, and the mip's alpha is scaled to match ([Computing Alpha Mipmaps](https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/)).

**Hashed alpha test.** The threshold comes from a hash of the object-space position, quantised to the pixel's size, so the noise sticks to the surface. The expected coverage then equals alpha at every distance. With TAA, the paper recommends a hash scale of 0.3 to 0.5. On a bearded head of 7,600 triangles at 1920 by 1080, the plain test cost 0.14 ms and the hashed test 0.16 ms. Unreal's "Dither Opacity Mask" is the same idea. Epic's documentation says that "when combined with Temporal Anti-Aliasing, this can provide a form of limited translucency" ([material properties](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-material-properties)).

**Alpha to coverage.** With n samples, alpha to coverage is the same as n alpha tests at thresholds spread between 0 and 1. With one sample it is a plain test at 0.5 (Wyman and McGuire, section 6). Fixed hardware patterns also make overlapping cards use the same samples, so layered hair looks like one thin layer.

**Order-independent transparency.** TressFX stores every hair fragment in a per-pixel linked list and keeps the nearest 8 in a k-buffer during the resolve ([TressFXPPLL.hlsl](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/Shaders/TressFXPPLL.hlsl)). Weighted blended OIT needs two extra targets and a composite. Its authors suggest drawing each hair system in its own pass, with a depth weight tuned to its small depth range ([McGuire and Bavoil 2013](https://jcgt.org/published/0002/02/09/paper.pdf)). Moment-based OIT took 12 ms with 6 moments on a GTX 1080 Ti for 49 million fragments ([Münstermann et al. 2018](https://cg.ivd.kit.edu/publications/2018/mboit/Muenstermann2018-MBOIT.pdf)).

**Sorting once and drawing in passes.** Scheuermann sorts the hair patches once, from the inside of the hair to the outside, and stores that order in a static index buffer (sketch and slides above). For a head, that order is close to back to front from most views. He then draws the hair in four passes.

1. An alpha-tested pass writes depth with a minimal shader.
2. The opaque texels are shaded with the depth test set to "equal".
3. The transparent back faces are drawn without depth writes.
4. The transparent front faces are drawn with depth writes.

He says that the first pass "is more than offset by the gains of early-Z culling" in the other three. He notes that a ponytail breaks the static order and needs its own handling.

Wronski's prototype at CD Projekt Red used three passes ([Hair rendering tricks, 2014](https://bartwronski.com/2014/07/20/hair-rendering-tricks/)). A first pass alpha-tests close to 1.0. A second adds specular with the depth test set to "equal". A third blends the remaining texels with an inverse alpha test and no sorting, because "alpha blended areas are small and usually on top of solid geometry". Unity HDRP's hair material has a separate alpha clip threshold for its depth prepass, its depth postpass and its shadow pass, all at 0.5 by default ([HDRP hair](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@13.0/manual/master-stack-hair.html)). Forum users report that MetaHuman's default card material, `MI_Hair_Cards`, is masked with temporal dithering in Unreal 5.6 ([forum](https://forums.unrealengine.com/t/metahuman-beard-haircards-transparent-backlighting-ue5-6/2674564)). That is a user report, not Epic's own statement.

### The recommended way in kjk

I infer this design from the facts above.

1. **One masked draw that writes depth and motion.** The cards use a hashed alpha test under TAA, DLSS and FSR, and alpha to coverage under MSAA, which kjk already supports. In Bevy terms this is `AlphaMode::Mask`, so the prepass and the shadow pass both run the cut. The prepass must compute exactly the same hash as the main pass. Otherwise the depth tests disagree and leave holes.
2. **Coverage-preserving mips** on the coverage texture, which kjk already makes for cut-out textures.
3. **A static card order**, sorted once in the asset from the inside of the hair to the outside. It costs nothing at run time and matters only for the optional blended pass.
4. **An optional blended fringe.** A second entity draws the same mesh with `AlphaMode::Blend`, testing depth without writing it, and draws only the texels below the cut, as Wronski does. Bevy sorts it by its centre, which is enough for one head. It writes no motion, so it must stay thin, or it will smear on the tails under TAA.

Bevy's OIT does not fit. It panics under MSAA, which kjk offers. It writes no motion vectors. And its linked list grows with every layer of hair.

## 3. Hair shadows

### kjk's shadows today

kjk's Shadows setting has four levels (`crates/game/src/shadows.rs`, `ShadowSettings`).

- **Off.** Nothing casts.
- **Low.** The characters nearest the camera cast from a shadow tile under the lights that light them most. A tile is a small depth picture of one caster seen from one light.
- **High**, the default. The characters nearest the camera cast from tiles drawn from their own meshes. The rest cast from capsules. Each tile is 256 texels a side in a 2,048-texel atlas (`shadow_tiles.rs`, `TILE_SIZE` and `ATLAS_SIZE`). A surface whose alpha is its coverage, hair included, casts only where its texture is mostly opaque.
- **Ultra.** Every light casts by one ray toward the light, against the characters' and placeables' own meshes (`ray_structures.rs`). A mesh cut by its texture is marked not opaque, so the shader decides for each hit whether the texel blocks the light. Ultra needs a card with ray queries and TAA or DLSS.

I infer that a 256-texel tile framing a whole 1.8 m character gives about 7 mm per texel, so her 33 cm of hair would cover about 47 texels. That is too coarse for the shadow of a lock on her cheek.

### The published methods

**Layered shadow maps.** Deep shadow maps (Lokovic and Veach, 2000) store a whole transmittance curve per texel and are an offline method. Opacity shadow maps (Kim and Neumann, 2001) slice the hair into planes facing the light. NVIDIA's Nalu demo used 16 slices and the lookup `exp(−5.5 · density)` ([GPU Gems 2, chapter 23](https://developer.nvidia.com/gpugems/gpugems2/part-iii-high-quality-rendering/chapter-23-hair-animation-and-rendering-nalu-demo)). Deep opacity maps start each texel's layers at the first hair the light sees, so the layers follow the hair ([Yuksel and Keyser 2008](https://www.cemyuksel.com/research/deepopacity/deepopacitymaps.pdf)). The paper compares them on a 150,000-strand model.

| Method | Layers | Frame rate |
|---|---|---|
| No shadows | none | 154 fps |
| Opacity shadow maps | 16 | 81 fps |
| Opacity shadow maps | 128 | 2.3 fps, still banded |
| Deep opacity maps | 3 | 114 fps, no artifacts |

Frostbite uses 4 deep opacity layers ([Tafuri 2019](https://www.advances.realtimerendering.com/s2019/hair_presentation_final.pdf)). Dragon Age: The Veilguard adds a "hero" shadow frustum fitted to each hair asset and says it comes "at a heavy cost" ([EA](https://www.ea.com/technology/news/strand-hair-dragon-age-the-veilguard)). Unreal's strands use deep opacity maps and a voxel grid of the hair ([groom scalability](https://dev.epicgames.com/documentation/unreal-engine/groom-scalability-and-performance-with-unreal-engine)). Unreal does not document how it shadows hair cards.

**Transmittance from one ordinary shadow map.** TressFX turns the depth difference between the pixel and the shadow map into a number of fibres, then attenuates the light once per fibre ([TressFXLighting.hlsl](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/Shaders/TressFXLighting.hlsl)). The code is `numFibers = depth difference / (FiberSpacing · FiberRadius)` and `shadow = (1 − ShadowAlpha) ^ numFibers`. The defaults are a ShadowAlpha of 0.35, a FiberSpacing of 0.4 and a FiberRadius of 0.0021 ([TressFXConstantBuffers.h](https://github.com/GPUOpen-Effects/TressFX/blob/master/src/TressFX/TressFXConstantBuffers.h)). Karis does the same kind of thing. He filters the shadow map "with an exponential falloff instead of a hard comparison" and takes the path length through the hair for his scatter term from that value.

**Cheap self-occlusion.**
- Scheuermann bakes ambient occlusion per vertex and multiplies the whole lighting by it.
- Unreal gives hair materials a per-curve AO value and the position along the hair ([groom materials](https://dev.epicgames.com/documentation/unreal-engine/groom-materials-in-unreal-engine)).
- Quílez gives a closed-form occlusion from a sphere that costs a few multiplications ([sphere ambient occlusion](https://iquilezles.org/articles/sphereao/)). A sphere for her skull can darken the inside of the hair and the scalp.

**Screen-space ambient occlusion on cards.** Unreal's SSAO skips the hair shading model because it has no usable normal, and Epic's support suggests putting the AO into the material instead ([forum](https://forums.unrealengine.com/t/hair-shading-model-ssao/2670684)). I infer that SSAO over alpha-tested cards is wrong for two reasons. The card normal ignores the hair's direction. And the depth of thin cards full of holes breaks SSAO's idea of a height field. kjk's own SSAO runs only with MSAA off (`ambient_occlusion.rs`).

**Hair shadows on the skin.** The shadow pass must run the cards' alpha test, or the same hash. A dithered shadow pass gives noisy shadows. Real hair shadows on skin are soft and partly see-through, which a binary depth map cannot give. Deep opacity maps can, because the skin's shader reads the same layers.

### What needs only the shader in kjk, and what needs a new pass

| Technique | In kjk | What it needs |
|---|---|---|
| Baked AO per card vertex or in the atlas | Shader only | An offline bake from the strands |
| Root-to-tip darkening | Shader only | The position along the hair in the atlas |
| A sphere for the skull's occlusion | Shader only | A uniform that follows the head bone |
| Baked self-shadowing as spherical harmonics, as MachineGames does | Shader only | An offline bake. It holds for the knot and the swept-back hair, which do not move |
| Fibre-count transmittance from the depth of a shadow tile, as TressFX does | Shader only | The hair must cast into the tile with its cut, and the shader must read the tile's raw depth |
| Hair opacity added up along the Ultra shadow ray | Shader only | The ray query keeps walking through hair hits and multiplies their transparency, instead of stopping at the first. I infer this from how Ultra already treats cut meshes |
| Contact shadows of the hairline on the forehead | Shader only, if the skin shader marches the depth prepass | Otherwise Bevy's `ContactShadows` pass, which kjk's lighting plan has not built |
| Hair left out of SSAO | A flag | A hair bit that the SSAO pass can read |
| A finer shadow tile for the hero head | A new tile kind in the existing tile pass | A head-sized tile, for example 256 texels for the hair's 33 cm, which gives about 1.3 mm per texel. That is my estimate |
| A 3-layer deep opacity map for the head | A new pass | A hair-only depth map from the key light, then a draw into an additive RGBA target. That is two extra hair draws per shadowed light |
| A soft blended outline | A second draw | See section 2 |

I infer that the hero hair needs three things to look like hair and not like a helmet. They are a baked AO and self-shadowing term, the fibre-count transmittance from a head-sized tile, and Karis's scatter tint driven by that value. A 3-layer deep opacity map is the next step if the hair's shadow on her face still looks too hard.

## 4. Reproducing her hair shape

### What the shell can and cannot tell

The shell gives the outline from every side and the volume of the knot and the tails. It does not say which way the hair runs inside. In the knot in particular, hair could wrap clockwise or anticlockwise. The shell is also open and has doubled sheets, as the measurements above show. And her two tails hang close to the neck. HairFlow's authors warn that a ponytail fused to the head in the input mesh makes its strands hard to recover ([HairFlow](https://arxiv.org/html/2610.17348)).

So the work has four parts. Close the shell. Decide the direction field inside it. Grow strands that stay inside it. Turn the strands into cards without losing the outline.

### An LLM working in Blender

David's intent is that an LLM such as Claude does this work itself in Blender, and calls neural tools only as helpers.

**The tools on this Mac.** Blender 5.3.0 is installed in `/Applications`. KotorBlender is not installed. Blender 5.3 came out on 10 November 2026, and 5.2 is the current long-term support release ([release notes](https://developer.blender.org/docs/release_notes/)). The maintained KotorBlender is OpenKotOR's fork, v4.0.9 of 19 September 2026. Its README lists Blender 5.2 as tested and does not list 5.3 ([README](https://github.com/OpenKotOR/kotorblender/blob/master/README.md)). Its import operator is `bpy.ops.kb.mdlimport`. The head-paint viewer's export of her hair, used above, is a second way in that needs no add-on.

**Two ways to drive Blender.**
- Headless runs, with `blender --background --python script.py` and `--python-exit-code` so that a failing script returns an error ([command line arguments](https://docs.blender.org/manual/en/latest/advanced/command_line/arguments.html)). Each step becomes a script that can be run again, its renders go to fixed files, and nothing opens on David's screen.
- An MCP bridge. Blender Lab, the Blender Foundation's project space, publishes an official MCP server, v1.0.3 of 11 September 2026, which needs Blender 5.1 or newer ([repository](https://projects.blender.org/lab/blender_mcp)). Its tool `execute_blender_code_for_cli` runs code in a background Blender, and it can search the Python API reference and the manual. The community bridge formerly called blender-mcp is now "MCP for Blender". Its `look` tool returns viewport views and multi-view sheets ([README](https://github.com/ahujasid/blender-mcp/blob/main/README.md)).

I infer that headless scripts suit this asset best, with the official MCP server's documentation search as a helper. That keeps every step repeatable and off David's screen.

**What the LLM can do through Blender's Python API.** Hair is a `Curves` data-block, made with `bpy.data.hair_curves.new` ([API](https://docs.blender.org/api/current/bpy.types.Curves.html)). The calls `add_curves([points per curve, ...])` and `points.foreach_set("position", ...)` write thousands of guide strands at once. DiffLocks' import script does exactly this ([npz2blender.py](https://github.com/Meshcapade/difflocks/blob/main/inference/npz2blender.py)). Blender ships hair node groups that the LLM can wire into a geometry nodes modifier from Python ([hair nodes](https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/hair/index.html)).

- **Interpolate Hair Curves** fills dense hair from guides, with a maximum distance to the guides and a density mask.
- **Clump Hair Curves**, **Curl Hair Curves**, **Frizz Hair Curves** and **Braid Hair Curves** add detail.
- **Shrinkwrap Hair Curves** pulls curves onto a target surface with an offset.
- **Set Hair Curve Profile** sets the radius from root to tip.
- **Mesh to SDF Grid**, **Sample Grid** and **Grid Gradient**, added in Blender 5.0, give the shell's signed distance and its direction at any point ([Mesh to SDF Grid](https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/mesh/operations/mesh_to_sdf_grid.html)). A point outside the shell can be moved back by its distance along the gradient.
- **Curve to Mesh** with a straight profile makes cards, and **Set Curve Normal** in Free mode turns each card to face away from the head ([Set Curve Normal](https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/curve/write/set_curve_normal.html)).

Blender 5.2 changed how Python sets a geometry nodes modifier's inputs, to `modifier.properties.inputs.<identifier>` ([5.2 Python notes](https://developer.blender.org/docs/release_notes/5.2/python_api/)). Scripts written for 4.x must be updated. The curve sculpt brushes take strokes in screen space and need a viewport, so I infer that the LLM should write positions directly instead of sculpting.

**What the research says about LLMs in Blender.** Every benchmark I found reports that models are weak at fine spatial judgment. BlenderGym found that "even the state-of-the-art VLM system struggles with tasks relatively easy for human Blender users" ([arXiv 2504.01786](https://arxiv.org/abs/2504.01786)). BlenderWorld, in October 2026, scored Opus-5 at 73.0 and the best model at 79.9, and concluded that models "still profoundly struggle with fine-grained 3D spatial coherence" ([arXiv 2610.23986](https://arxiv.org/abs/2610.23986)). LL3M's authors say that vision critics "may still struggle to accurately identify spatial artifacts" ([arXiv 2508.08228](https://arxiv.org/abs/2508.08228)). I found no published work on an LLM making a hair groom or hair cards. I infer that the LLM is strong at the parts of this task that are code and numbers, and should not be the judge of shape from pictures.

### Filling a closed shell with strands

Three papers from 2026, by Kui Wu's group at LIGHTSPEED, take a coarse closed hair mesh and grow strands inside it. In each paper the mesh comes from an image-to-3D model. I infer that Bastila's closed shell can take its place. None of the three has released code.

**Strand-based Hairstyle Generation via Large Reconstruction and Multimodal Models** ([arXiv 2608.13679](https://arxiv.org/html/2608.13679), August 2026) needs no training. Its steps are these.

1. An image-to-3D model builds a bust. The bust's body is subtracted, which leaves a closed hair mesh.
2. About 10,000 points are sampled on and inside the mesh and joined into a nearest-neighbour graph. The ablation found that 5,000 points made tracing fail and 100,000 gave no clear gain.
3. A multimodal image model looks at six renders of the mesh. It draws the hair's flow, a parting line, and masks of "constrained regions" such as ponytails and buns.
4. Directions are read from those pictures and spread over the surface. Hair in a gathering region flows toward the bun or the tail. Hair inside the bun or the tail flows away from where it is tied. Loose hair flows down.
5. The directions are spread through the inside. Surface points are held softly to their surface direction, and scalp points are pinned to the scalp's normal.
6. Strands start on the scalp and follow the field until they reach the mesh. Any inside point with no strand near it gets a new strand traced both ways. The result is about 50,000 strands, traced in about 8 minutes.

Its outline overlap with the true hair, measured as intersection over union, is 0.75, against 0.52 to 0.64 for the methods it compares with.

I infer that this method suits an LLM in Blender. Step 1 is replaced by Bastila's closed shell. Steps 3 and 4 are done by hand, because we know where her parting, her knot, her tails and her locks are. The hair-3d style file already lists her parting and her streams as curves. Steps 2, 5 and 6 are a point cloud, a smoothing solve and a tracing loop, which an LLM can write in Python with NumPy. They could also come from hair-3d's own Rust field solver, run on the closed shell instead of on hair-3d's own shell.

**HairLRM** ([arXiv 2606.15238](https://arxiv.org/html/2606.15238), SIGGRAPH 2026) reads the mesh as a signed distance field and learns a direction field from it. It takes about 15 minutes and 4 GB of GPU memory. Its outline overlap is 0.84, against 0.76 for Im2Haircut and 0.57 for DiffLocks. The paper says the quality "is capped by" the input mesh.

**HairFlow** ([arXiv 2610.17348](https://arxiv.org/html/2610.17348), October 2026) takes a coarse mesh and, optionally, sketches of the flow from 1 to 4 views. A diffusion model gives a direction field in 7 seconds, and the strands grow in 1 to 2 minutes. Its outline overlap is 0.912. Its direction error is 27.4 degrees from the mesh alone and 22.9 degrees with sketches.

A ready-made tool does part of the same job. Epic's MH Groom tools for Houdini include a Bun node with Twist and Donut types, and a Tube Fill node that "generates and styles editable curves inside tube geometry" ([MH Groom tools](https://dev.epicgames.com/documentation/metahuman/mh-groom-tools)). I infer that each tail and each ear lock can be treated as one tube. Yuksel's hair meshes, which fill tubes in the same way, are patented, as the earlier note says.

### Image-to-strand models as helpers

| Method | Input | Output | Buns and tails | Time | Can it respect the shell? |
|---|---|---|---|---|---|
| DiffLocks (CVPR 2025) | One photo | About 100,000 strands of 256 points | Its paper says the dataset "lacks hairstyles with braids, accessories, ponytails, and buns" | 2.3 s on an H100 | No |
| Gaussian Haircut (ECCV 2024) | A video or several photos | 30,000 strands | Not discussed | Up to 6 hours on an RTX 4090 | Through masks |
| Neural Haircut (ICCV 2023) | 32 views or 60 video frames | Strands of 100 points | Not discussed | About 3 days on an RTX 4090 | Through masks |
| HairStep (CVPR 2023) | One portrait | Strands | Not discussed | Not stated | No |
| Im2Haircut (ICCV 2025) | One photo or several | About 10,000 strands of 200 points | Not discussed | About 10 minutes on an A100 | Through masks and depth |
| MonoHair (CVPR 2024) | A phone video | Strands | Not discussed | Not stated | Through its outer surface |

Sources: [DiffLocks](https://arxiv.org/html/2505.06166v1), [Gaussian Haircut](https://arxiv.org/html/2409.14778), [Neural Haircut](https://ar5iv.labs.arxiv.org/html/2306.05872), [HairStep](https://github.com/GAP-LAB-CUHK-SZ/HairStep), [Im2Haircut](https://arxiv.org/html/2509.01469), [MonoHair](https://github.com/KeyuWu-CS/MonoHair). Most of their priors learn from USC-HairSalon, which has 343 styles, or from Perm, so I infer that they pull her knot and tails toward loose hanging hair.

Gaussian Haircut and Im2Haircut compare their rendered outline with a hair mask. Masks rendered from the closed shell would push their strands toward her outline. No paper tests renders of a game model, though. I infer two risks. AI-repainted photoreal views of her would not agree with each other exactly, so the directions read from them would conflict. And the inside of the hair would still come from the prior. All of these tools need a CUDA machine, which this Mac is not. DiffLocks' import script needs Blender 4.1.1.

I infer that the best use of these models is as donors of detail. A DiffLocks result from a photoreal portrait of her could give the texture of the strands on the swept-back part, after it is fitted into the shell.

### Strands into cards

| Tool | How it makes cards | How it keeps the outline |
|---|---|---|
| Epic's Hair Card Generator, Unreal 5.3 and later | Splits the strands into "filters", each with its own number of clumps, triangles, textures and flyaways. The atlas is 1,024 to 8,192 pixels ([generator](https://dev.epicgames.com/documentation/unreal-engine/hair-card-generator-for-grooms-in-unreal-engine)) | Cards follow strand clumps, so the outline is as good as the strands. Its "Trace Inside" mode can bake the strands onto any mesh with UVs, such as the shell itself for a far level of detail ([groom textures](https://dev.epicgames.com/documentation/unreal-engine/generating-groom-textures-in-unreal-engine)) |
| Strands2Cards (SIGGRAPH Asia 2025) | Four scripts: cluster, texture, fit by differentiable rendering, export through Blender 4.3.2. It needs CUDA 12.4 ([code](https://github.com/kenji-tojo/strns2cards)) | It fits the cards to see-through coverage masks of the strands, which keeps the rendered outline |
| DiffHairCard (SIGGRAPH Asia 2025) | Clusters strands, fits cards by differentiable rendering. A bun took 351 cards on a 2,048-pixel atlas of 32 textures. 100 cards took 46 minutes on an RTX 3090 ([arXiv](https://arxiv.org/html/2505.18805v2)) | Silhouette, depth and tangent losses from 64 views, and a term that keeps cards out of the head. No code |
| Houdini Hair Card Generate and Hair Card Texture | One card per cluster of curves. The texture node bakes diffuse, alpha, ID, tip, depth and UV bounds ([Hair Card Texture](https://sidefx.com/docs/houdini/nodes/out/haircardtex.html)) | Cards follow the clusters |
| Blender geometry nodes | Curve to Mesh with a straight profile, Set Curve Normal in Free mode, UVs from the spline parameter | Cards lie on the guide curves, so the outline is the curves' outline. The shell's distance field can push card vertices back inside |
| Hair Tool by Bartosz Styperek, 4.6 for Blender 5.2 and 5.3 | Cards from curves, with a baking scene for diffuse, AO, normal, opacity, root mask, two random IDs, flow, direction and depth ([baking](https://joseconseco.github.io/HairTool_3_Documentation/texture_baking.html)) | Cards lie on the curves. Its documentation gives no Python API, so a person must press its buttons. It is a paid add-on |

The brief named "EMBERGEN-style tools". JangaFX's EmberGen is a fire and smoke tool, and none of JangaFX's products makes hair ([JangaFX](https://jangafx.com/)). The nearest standalone hair tool is FiberShop, which bakes 10 card texture passes at up to 4,096 pixels ([80.lv](https://80.lv/articles/fiber-shop-advanced-hair-texture-generator-v1-released)).

Cycles cannot bake hair curves onto a mesh, and it has no alpha or depth bake type ([Cycles baking](https://docs.blender.org/manual/en/latest/render/cycles/baking.html), [Hair Tool's note](https://joseconseco.github.io/HairTool_3_Documentation/texture_baking.html)). I infer two ways around this for an LLM. The first turns a patch of strands into a mesh and bakes each channel through an emission shader with "Selected to Active". The second renders a straight, flat patch of strands with an orthographic camera into each tile of the atlas, one render pass per channel. The second is simpler and runs headless.

On budgets, Epic's tutorial example adds up to 54,500 triangles at its first level of detail over five filters ([cards and LODs tutorial](https://dev.epicgames.com/documentation/unreal-engine/creating-hair-cards-and-lods-using-hair-card-generator)). Epic's Dataflow page sets a target below 50,000 triangles for a messy-bun updo ([Dataflow](https://dev.epicgames.com/documentation/metahuman/hair-card-generator-in-dataflow-in-unreal-engine)). I infer a budget of 20,000 to 50,000 triangles and 300 to 600 cards for Bastila, with her KOTOR shell as the far level of detail.

### How the LLM checks its own work

I infer this procedure from the benchmarks above, which score with image metrics and Chamfer distance rather than with AI judges.

1. Render the closed shell and the new hair from the same fixed cameras. These are front, back, both sides, top and two three-quarter views, orthographic and with a flat material, so that each gives a clean mask.
2. Compute the intersection over union of the two masks in each view, separately for the knot, the bangs, the ear locks and the tails.
3. Render both depth maps and compare them pixel by pixel. That catches errors of volume that the outline hides.
4. Sample the shell's signed distance at every strand point and every card vertex. Report the share of points outside the shell and the largest distance outside.
5. Measure the one-sided Chamfer distance from points on the shell's surface to the nearest hair. That shows parts of the shell that no hair fills.

Python's `mathutils.bvhtree.BVHTree` gives nearest points and ray casts but no inside test ([mathutils.bvhtree](https://docs.blender.org/api/current/mathutils.bvhtree.html)). The signed distance grid gives the inside test once the shell is closed.

A vision model should only be asked plain, forced-choice questions about side-by-side pictures. On simple tests such as whether two circles overlap, four leading models averaged 58% and the best reached 78% ([VLMs are blind](https://arxiv.org/abs/2407.06581)). The likeness is David's call, made in kjk under the game's own light, next to the KOTOR head.

### What the LLM needs from a person

- David chooses the reference pictures of her hair and approves the target colour.
- David says which way the hair runs where the shell cannot show it. That is mainly the wrap of the knot, the parting, and where the tails are tied. A few drawn strokes or arrows on six renders of the shell are enough.
- David judges the likeness in kjk, region by region, after each step.
- David sets the card and atlas budget.
- A person presses the buttons of any tool without a Python API, such as Hair Tool's baking panel, if that tool is used.
- A person sets up a CUDA machine once, if a neural tool or Strands2Cards is used. kjk's machine pool has an L4 in Colab and David's Windows PC, which the HQ can reach through the `machine-pool` skill.

## 5. How the hair moves

### Today

kjk moves KOTOR's dangly meshes in two ways.

- **The sway** (`crates/game/src/dangly.rs`) copies the games' own `PartDanglyMesh::Animate`. Each vertex is a damped spring pulled back to its rest place. A vertex with constraint 0 never moves, and others may stray at most `displacement × (1 − constraint / 255)` along each axis. Most hair has displacements of 2.5 to 3.5 cm, so the sway is subtle, as in the games.
- **The strand solver** (`crates/loose/src/tress.rs` and `crates/game/src/loose_parts/comb.rs`) turns each piece of free vertices into one strand. A strand has a point about every 4 cm along the mesh, and at most 8 points after its root. Each free vertex rides on the two strand points nearest to it, as a skin would carry it. The strands meet the body's capsules, the floor, gravity, the air and the wind, as capes do. The solver makes a strand wider than 12 mm heavier and stiffer, so her 18 mm tails swing less than fine hair.

The replay tool for the robe and cape work counts the frames in which a free point of hair sinks more than 1 cm into the body, as the `hair_sunk` column (commit `c655bc273` on `loose-parts-v2-hair`).

### What the hero cards need

The strand solver makes one strand for each piece of free vertices joined by triangles. Hero cards are hundreds of separate pieces. Made into a dangly mesh, each card would become its own strand. I infer that this costs too much and lets cards of one tail drift apart.

I infer this design instead.

1. The knot, the swept-back hair and the bangs do not move. They are skinned to the head bone.
2. Each tail and each lock in front of the ear gets one chain of strand points, placed along its centre and spaced as the solver's 4 cm segments are. In Blender, the LLM builds the chain from the KOTOR mesh's own constraint weights. The free part of the chain is where KOTOR's weights let the hair swing.
3. The cards of each tail and lock are skinned to their chain, with weights that fall off smoothly along the tail. The cards then stay together and keep the tail's tube shape.
4. kjk's strand solver drives the chains. Today it treats a skinned head mesh as a lock only when its skin reaches bones below the head, as Mission's lekku do (`crates/loose_wear/src/hair.rs`). The hero head needs a small change, so that named chain nodes inside the head model can be locks too.
5. The tails' width of 18 mm stays the width the solver uses for their mass and stiffness.
6. The `hair_sunk` count in the replays checks that the cards do not sink into the neck and the shoulders.

Two rendering details follow from the movement.

- The cards must write their previous place for motion vectors. The sway and the skinned locks already do this for KOTOR's meshes.
- The tangent of each card vertex must be skinned with it, because the hair shading reads the tangent.

## 6. A recommended pipeline

Each step says who does it.

1. **Import and measure** (the LLM, headless Blender). Import `p_bastilah` with KotorBlender, or read the head-paint export. Record the dangly constraint weights. Render the KOTOR head from the fixed cameras of section 4. These renders are the reference for every later check.
2. **Close the shell** (the LLM). Remove the doubled triangles, close the 37 open edges, and voxel remesh the result into one closed volume. Pull the two tails a few millimetres away from the neck. Keep the ear locks and the bangs as thin closed slabs. Check that the closed shell's masks match the original's from every camera.
3. **Mark the regions** (David, then the LLM). On six renders of the shell, David draws the parting, the knot's wrap direction and where the tails are tied. The LLM turns those strokes into region masks and boundary directions on the shell. The hair-3d style file's partings and streams give a first draft for David to correct.
4. **Grow strands inside the shell** (the LLM). Fill the shell with a direction field in the manner of arXiv 2608.13679, or with hair-3d's Rust field solver run on the closed shell. Trace about 50,000 strands from the scalp. Push stray points back inside with the shell's distance field. Report the share of points outside, the largest distance outside, and the Chamfer distance from the shell to the hair.
5. **Add detail** (the LLM). Clump, curl and frizz with Blender's hair node groups. Optionally fit a DiffLocks result from a photoreal portrait into the swept-back region, for the texture of the strands. Check the numbers of step 4 again.
6. **Make cards** (the LLM). Cluster the strands per region and lay cards along the cluster centres with geometry nodes, facing away from the head. Use 300 to 600 cards and 20,000 to 50,000 triangles as a first budget. Sort the cards once from the inside out. Build the tail cards around hair-3d's tube profile. If a CUDA machine is used, Strands2Cards is the strongest automatic alternative.
7. **Bake the atlas** (the LLM). Render flat strand patches orthographically into a 4,096-pixel atlas with Unreal's Card Default channels. These are depth, coverage, tangent, root UV with position along the hair and a random value, colour with roughness, and baked AO. Make coverage-preserving mips.
8. **Rig the tails and locks** (the LLM). Build one chain of strand points for each tail and each ear lock, and skin their cards to the chains. Skin everything else to the head.
9. **Bring it into kjk** (code work). Add the hair surface to `odyssey.wesl`, with a port of Unreal's `HairShading()`, the hashed alpha cut in both the prepass and the main pass, and the baked AO. Let the strand solver accept the hero head's chains as locks.
10. **Shadows** (code work). Add the fibre-count transmittance from the shadow tile and a head-sized tile for the hero head. Under Ultra, add up the hair's opacity along the shadow ray. Leave the hair out of SSAO.
11. **Look in the game** (David). Look at the hair in kjk under the game's own light, next to the KOTOR head, in still shots and in recordings of her walking and turning. Judge each region. The LLM's numbers only say the shape is inside the shell. They cannot say it looks like Bastila.
12. **Optional upgrades** (code work, if David asks for them). A thin blended fringe pass for a softer outline. A 3-layer deep opacity map for the key light, if the hair's shadow on her face still looks hard. Frostbite's lookup table for TT, if the hair looks wrong when lit from behind.

## What I could not check

- Karis's slide formulas are images. The numbers in section 1 come from Unreal's shipping code instead.
- I could not open d'Eon et al.'s 2011 paper, the God of War Ragnarök slides, or a Naughty Dog or Guerrilla talk on hair shading. I found no primary source on hair shading from Guerrilla, Ubisoft, EA SEED or Activision. The Last of Us Part II technical art deck is a 152 MB file that was not downloaded.
- Epic does not document the blend mode of MetaHuman hair cards or how Unreal shadows hair cards. The statements above about MetaHuman's card material come from forum users.
- None of the three shell-filling papers of 2026 has released code. Their numbers are as the papers report them, on meshes from image-to-3D models, not on a game mesh.
- I did not run any tool. The claims about Blender's API come from its manual and API reference. The claim that the curve sculpt brushes need a viewport is my inference.
- I did not check how a shadow tile frames a character, so the estimate of about 7 mm per texel is mine.
- I did not check whether the KOTOR shell's two small pieces are the ear locks. I did not split the export into `hair` and `hairbangs`.
