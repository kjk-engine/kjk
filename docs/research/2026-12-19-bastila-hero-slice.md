# Bastila hero slice

This note was written on 2026-12-19. It gathers everything found so far about remastering Bastila Shan from KOTOR 1 as a photorealistic hero character in kjk. It is the overview. Each area has its own detailed research note, listed at the end, and every claim here comes from one of them.

## Goal

The hero slice is a test. It asks how good a hero character can look in kjk if we really try, and how to get there. Bastila is the first character to go through it. What we learn on her should become the method for later hero characters.

The new Bastila must look as photorealistic as possible while keeping her likeness. The engine changes must stay small. The new assets (meshes, textures, hair, eyes, outfit) can go as deep as needed.

## Scope

The slice covers her main appearance only.

- **In scope.** Her head, `p_bastilah`, with its hair, eyes, lids, teeth and tongue. Her main dress, the body `p_bastilabb`. The cutscene copy of the same dress, `p_bastilabb02`, is the same outfit with extra bones for the flaps, so it is covered by the same work.
- **Out of scope.** Her underwear body `p_bastilaba` and its three textures. The 8 shared female armour bodies `pfbcm` to `pfbjm` and their 48 texture variants. Classic lighting. The character designer. The pre-rendered movies, which are videos and cannot show a new model.

## Decisions so far

David made these decisions on 2026-12-19.

1. **Bastila is a hero asset.** She is one fixed, hand-finished asset. Every map (colour without lighting, normal, roughness, cavity, ambient occlusion, curvature, thickness) is authored offline. She is not built from the character designer's sliders or its procedural skin paint.
2. **The character designer is out of scope.** She needs no support in it. Its code and tools are only a source to borrow from when they help, for example its fits of her KOTOR head, its measures and its eyelid hinge method.
3. **Bastila ships as a mod that forces Enhanced lighting.** Classic lighting is not supported for her. No general Classic fallback for hero characters is built now.
4. **"AI" means an LLM driving Blender.** The assets are made mostly by an LLM such as Claude working in Blender through its Python API, headless or through an MCP bridge. Neural models (image editors, face and hair reconstruction) are tools the LLM calls, not the main path.
5. **David judges the likeness by eye.** He looks at side by sides rendered in kjk next to her KOTOR head. Face-recognition scores are not the test.
6. **Licences are not a filter.** The work is personal and non-commercial, and David decides what to use. The licence table in the AI tools survey is kept as a record only.

## What she is made of in KOTOR today

- **Head.** `p_bastilah`. Its face mesh has 554 vertices and 784 triangles, with one 256 by 256 texture, `p_bastilah04`. The model also holds the hair (`hair`, 362 vertices), the bangs (`hairbangs`, 120 vertices), two lids, two eyeballs, the teeth and a tongue.
- **Hair.** The hair and bangs are dangly meshes. kjk's strand solver already turns them into strands that collide with the body. The hair mesh is not closed. It has 37 open edges and 44 triangles drawn twice.
- **Skeleton.** The head's supermodel is `p_bastilabb`, whose supermodel is the shared female skeleton `s_female03`. The face skins to 16 bones: `necklwr_g`, `neck_g`, `head_g` and 13 face bones.
- **Her own clips.** Her head carries its own `talk`, `tlknorm`, `listen`, `pause1` and `pause2` clips, which win over the shared ones. Her lip sync comes from her own `talk` clip.
- **Dress.** `p_bastilabb` has 1,918 triangles and 1,799 vertices in 8 meshes, with one 512 by 512 texture. Its four flaps are dangly meshes. The cutscene copy `p_bastilabb02` skins the same flaps to 26 extra bones. The bones called `cape01_g` to `cape05_g` drive the front flap, the `bflap` bones drive the back flap, and `lshldr` and `rshldr` drive the short upper back piece.
- **Where she is drawn.** Every place that draws her (area creatures, the party, a co-op seat, the menu views, the hair solver and the cutscenes) loads her through one function, `viewer::model_arc`. kjk never draws the cutscene stunt models. It only takes their clips, so cutscenes already show her own head and body. Her dark side look uses the same appearance row and the same head.

## The plan, area by area

### Head mesh

The detailed note is `2026-12-19-bastila-face-mesh.md`.

- **The shape comes from code, not from the LLM's hand.** The 2026 benchmark BlenderFaceBench found that frontier models, Claude among them, edit the wrong regions and damage a head when they keep editing it. So the head's overall shape is set and guarded by registration and filtering code that the LLM writes and runs.
- **KOTOR's shape has an exact definition.** It is the Butterfly subdivision of her KOTOR face mesh. Butterfly subdivision keeps every original vertex in place. Once its texture seams are merged, her face mesh has 408 vertices. Subdivision turns them into 6,336, and the 408 stay exactly where they were. The hero head must match this surface at every scale over about 20 mm. Finer detail is free.
- **The detail comes from three sources, in order.** First, a real head topology wrapped onto that surface brings an anatomical ear, eyelids, nostrils and lip edges. The base is the designer's MakeHuman fit of Bastila, refitted tightly with trimesh's non-rigid fitting. Second, normals predicted by Sapiens2 from the photoreal reference pictures add the creases those pictures show. Third, scripted strokes and procedural pores add what neither holds.
- **The face cannot drift.** After every detail step, a smoothing filter splits the head into a low and a high part. The low part is pulled back onto KOTOR's surface and the high part is kept. The ears, the lip slit, the nostrils, the lid margins and the skull under the hair are freed on purpose.
- **Drift is checked in code before David looks.** The checks are the low-pass distance from KOTOR's surface per region, and the designer's readings. Readings 126 and 128 measure her two known faults, the lower lip and the notch at the nose root.
- **Reference pictures.** kjk renders her KOTOR head from fixed cameras. A whole-image editor (Nano Banana, or Qwen-Image-Edit) turns each render into a photoreal picture, so all views come from one shape and agree. Identity adapters such as InstantID, PuLID and Arc2Face are avoided. A 784-triangle face gives them a weak identity reading, and they fill the gap with faces from their training photos, which pulls the result toward a real person.
- **Sizes.** The sculpt goes up to about 2.4 million faces. The game mesh is multires level 1 of the cage, about 38,000 triangles. Normal, cavity, curvature, ambient occlusion and displacement maps are baked from the sculpt. For comparison, Epic's MetaHuman face has 24,000 vertices at its closest level of detail.
- **Blender.** Every step ran headless in Blender 5.3 on test meshes. Two sculpt operators need workarounds. Writing the shape with NumPy through the multires modifier is the dependable route.
- **The pipeline has 12 steps, and David looks three times.** He picks the reference pictures. He judges the shape in kjk, in clay and with the baked normals, next to KOTOR's head. He judges the head animated, with its eyes and teeth. The method is proven first on the nose and the mouth only, before a full build.

### Face rig and animation

The detailed note is `2026-12-19-bastila-face-rig.md`.

- **How her face moves.** Outside `talk`, her own clips barely move the mouth. In `talk` her jaw turns 14 degrees and her lower lip 36 degrees, so the chin skin moves up to 26 mm. Her own clips keep her brows turned 6 to 14 degrees and her lids lowered 6 to 9 degrees for most of a conversation. Her own blinks close the lids at 31.9 degrees. The shared women's clips close them only 17 to 21 degrees. Her lid pivot sits 5.4 mm in front of the eyeball's centre.
- **Few bones for a dense face.** Bone-only faces in shipped games use 6 to 50 times more bones than KOTOR's 13 face bones. A dense face on 13 bones needs weights fitted to her motion, smoothing along the skin with the lip slit kept open, and probably corrective shapes driven by the bones' angles. A corrective shape is a small sculpted fix that blends in as a bone turns. It adds no bone. Bevy 0.20 can draw them, but kjk needs a small system to drive them each frame.
- **What protects the animations and lip sync.** The bones keep their names, parents and rest positions. KOTOR's animation keys are offsets from each bone's rest position, so a moved bone moves every mouth shape. The lower lip bones must sit at least 1.5 mm behind the hero lower lip's front edge, or "B", "M" and "P" stay open.
- **Reuse.** The designer's weights solver and its lid hinge method can be reused with an adapter. Its trained weights and bone placement files are tied to the MakeHuman mesh and cannot be reused directly.
- **The lip sync timing bug is real.** kjk shows mouth shape s at s/16 of the `talk` clip, about one key early. On Bastila this leaves "B", "M" and "P" 3.0 mm open. The original game uses (s+1)/16, which is off the other way. The clip's own keys sit at s/15. Nothing was fixed.
- **The rig plan has 10 steps.** Keep her skeleton exactly. Model the head to the rig's needs (lips that meet with an open slit, a short dark mouth pocket, the face as its own mesh). Paint the hard areas by hand. Fit the weights to her clips. Keep four bones per vertex. Make the lids close at her own angles. Measure in kjk with the game's timing. Add corrective shapes only where a measure shows a fault. Try better skinning methods before many fixes.

### Hair

The detailed note is `2026-12-19-bastila-hair.md`.

- **Shape.** The KOTOR hair mesh gives the exact outline and volume, once it is closed. Strands are grown inside the closed shell, with the training-free method of arXiv 2608.13679 rebuilt in Blender, or with the Rust field solver of the `hair-3d` branch. About 50,000 strands are traced, and stray points are pushed back inside. David draws three things by hand: the parting, the direction the hair wraps round the knot, and where the tails are tied. Image-to-strand models (DiffLocks and others) are weak on buns. DiffLocks says its training set has no buns or ponytails. They only add strand texture.
- **Cards.** 300 to 600 cards and 20,000 to 50,000 triangles as a first budget, sorted once from the inside out, with a 4,096-pixel atlas baked in Blender.
- **Shading.** A new hair surface in `odyssey.wesl`, a WGSL port of Unreal's `HairShading()`. It needs no lookup table and no per-strand data.
- **Drawing.** A hashed alpha cut in both the prepass and the main pass, so the cards write their own motion and TAA or DLSS resolves them. kjk already has coverage-preserving mipmaps. Bevy's order-independent transparency does not fit, because it refuses MSAA and writes no motion.
- **Shadows.** Baked ambient occlusion, light that fades with the number of hair fibres it crosses in a head-sized shadow tile, and hair opacity added up along the ray under Shadows at Ultra. All three are shader work only. A deep opacity map is a later upgrade.
- **Movement.** The tails and the locks in front of the ears are skinned to chains of strand points that kjk's strand solver drives. The solver needs a small change to accept chains inside a head model. The knot and the swept-back hair stay still.
- **The pipeline has 12 steps**, and the note says who does each one.

### Eyes, teeth, tongue and lashes

On 2026-12-19 David said these parts can most likely be taken from the character designer. The designer branch has the following, as `2026-12-19-bastila-designer-review.md` describes.

- **Teeth and tongue.** The teeth and tongue are meshes with picture textures made from Gemini prompts (`data/head/teeth.png`, the white, stained, worn and dark side variants, and `tongue.png`). The upper teeth hang from `head_g` and the lower teeth from `f_jaw_g`, as on KOTOR's heads. The tongue has a body. David found the teeth fine at face distance on 2026-12-07.
- **The inside of the mouth.** It is darkened down to the throat by vertex colours (`lip_part::MouthShade`), because KOTOR's mouths are dark inside.
- **Eyeballs.** Each eyeball is an ellipsoid fitted to its eye opening and hung from KOTOR's eye bones `eyela` and `eyera`. The iris, pupil, eye white and catchlight are painted into one 1,024 by 512 picture (`data/head/eyes.png`).
- **Lashes.** Cards with rules that keep them out of the skin through the whole blink.

These parts were made for a stylized head, so the hero head borrows them as a starting point. The bone hookup and the fitting can be reused as they are. The eyes are the part most likely to need more for a photoreal face. The designer's eye has no cornea, and its catchlight is painted. The face mesh note (section 5) describes what a photoreal eye adds: a cornea bulge with refraction in the shader, a tear line, a shell that darkens and softens the edge of the eye, and a piece for the inner corner. ICT FaceKit's eye parts are the fallback if the designer's eyes cannot carry that.

### Skin textures and maps

These are covered in `2026-12-19-bastila-ai-tools-survey.md` (section 4) and `2026-12-19-bastila-face-mesh.md`. The colour map must carry no lighting, so the engine can light it. It is projected from the photoreal reference pictures with their lighting removed (for example with Marigold's intrinsic decomposition), then cleaned up. Normal, cavity, curvature, thickness and ambient occlusion maps are baked from the sculpt. Image models are never asked for normal maps. Earlier skin work rejected drawn crease lines, colour grain, embossed pores, a bump that shades all the light and glints that were too strong.

### Skin shader

These are covered in `2026-12-19-bastila-ai-tools-survey.md` (section 7) and the earlier skin shader research on the character designer branch.

- **Shader-only layers.** These go in the head's own material, with no new pass. Pre-integrated skin (Penner's lookup table by light angle and curvature) uses a curvature map baked once, which a fixed head allows. Red light gets a softer normal than green and blue. Two specular lobes are mixed about 85 to 15. The cavity map dims the shine inside pores and creases. A thickness map lets light through the ears and nostrils, with Bevy's own diffuse transmission.
- **One new pass, if close-ups still look hard.** A screen-space Burley diffusion blur, as MetaHumans and Unity HDRP's digital humans use. To leave Bevy's main pass alone, the hero head is drawn twice: once for its diffuse light into a separate target that is blurred, then once for its shine.
- **What Bevy 0.20.1 does today.** It has contact shadows. Its specular occlusion comes only from SSAO and only darkens environment light. A material's own occlusion map darkens only diffuse light. It has no subsurface scattering pass.
- **A skin flag.** Her skin needs a material flag like the designer's `OUR_SKIN`, chosen by her skin texture. `remaster/main` has no such flag yet.

### Face lighting

The detailed note is `2026-12-19-bastila-face-lighting.md`. It covers Enhanced lighting only.

- **Today.** A face takes the area's lamps as plain diffuse light with no shine. Its ambient light is one six-sided probe value taken at chest height. The light sum is clamped at 1 in gamma space. No character shadows itself, so the nose and brow cast nothing on the face. The dialogue camera adds no light. In a close-up the head is about 0.65 m from the camera and fills about 40% of the screen's height.
- **Shipped games** add character-only key and rim lights per shot in conversations, give the hero's head its own fine shadow map, add short contact shadows, and dim the shine of the skin and eyes with baked occlusion.
- **The recommended order has seven steps.** None of them changes how an area looks.
  1. Fixed close-up views of Bastila, to judge each change in the same place.
  2. An unclamped light sum in linear space, and a shine from the lamps, on the hero head.
  3. A key light and a rim light that follow the dialogue camera, using KOTOR's lamp kind that lights only people.
  4. Baked occlusion, shine occlusion, micro-shadow and eye occlusion maps.
  5. A small shadow map for her head under the key light.
  6. A short contact shadow along the key light.
  7. Ambient light taken at the head instead of the chest.

### Body and outfit

The detailed note is `2026-12-19-bastila-body-and-outfit.md`. Only the main dress is in this slice.

- **Workflow.** An LLM in Blender can draft the dress as flat panels, simulate them with Blender's cloth, use the flat panels as the texture layout, transfer the weights, bake the maps, and check its work with numbers and renders in extreme poses. David is still needed for the design of the folds and the final look. Marvelous Designer is still better for drafting layered garments.
- **Budget.** 25,000 to 40,000 triangles for the body and dress without the head, which is 13 to 21 times today's 1,918. The flaps get a few hundred simulated vertices each, about 1,000 to 1,500 in total. One 4,096 by 4,096 texture set for the dress, bodice and flaps, and one 2,048 by 2,048 set for the belts, gloves, boots and metal trims.
- **Shading.** Characters use kjk's own material, not Bevy's StandardMaterial. A new outfit can already use `_n`, `_rm` and `_e` companion maps. Sheen on the cloth, a repeating weave normal, MikkTSpace tangents, cavity used as shine occlusion and better reflections on rough cloth need new code in kjk's own shader. None of it needs a change to Bevy or a G-buffer, because kjk renders forward. Bevy 0.20.1 has no sheen.
- **Flaps.** The cloth solver from PR 736 should drive skinned flaps that keep the 26 bones, with no profile entry and no collision data. This was read from the code, not run.
- **Tiers.** Tier 0 is new textures on the KOTOR mesh. Tier 1 is a new mesh on the old rig, exported as MDL, with no engine change. Tier 2 is the cloth, leather and metal shading. Tier 3 is the skinned glTF path and a coarse cloth sheet driving the denser mesh.

### Getting her into the game

The detailed note is `2026-12-19-bastila-engine-path.md`.

- **First test, with no engine change.** Export her head and dress as ordinary KOTOR `.mdl` files with KotorBlender and load them from the override folder. kjk has no MDL writer of its own. Whether KotorBlender exports skinned meshes correctly is not verified.
- **The proper path is a mesh patch at model load.** It generalises the lip part hook in `viewer::model_arc`. kjk reads `models/<model>.glb` from a mod, now with joints, weights and dangly constraints, and puts its meshes in place of the model's own. Every node and clip of KOTOR's model stays. Because every place loads her through that one function, the patch reaches all of them, and the hair solver sees the new hair.
- **Rejected paths.** Extending the `.glb` model replacement to characters was rejected, because that replacement is drawn only and the hair solver would keep the old hair. Extending `our_head` to Bastila was rejected, because it routes her through the designer.
- **Two more small changes.** Today `retexture` gives every body mesh one texture, so a body with several materials needs a fix. Her skin needs the skin flag described above.
- **The mod forces Enhanced lighting.** Whether a kjk mod can already set the lighting mode was not checked. If it cannot, a small switch read from the mod's settings is enough.

## First checks before any modelling

These use only today's game files, so they can run first.

1. Export `p_bastilah` and `p_bastilabb02` unchanged through KotorBlender into the override folder, and look in kjk. This shows whether skinning and the 26 flap bones survive the round trip.
2. Run `loose-replay profile k1 p_bastilabb02`, to see whether the loose parts finder turns the flaps into one cloth sheet.
3. Load a rough dense head on her bones through the same route, and look at blinks, glances, `talk` and `tlknorm` in a voiced conversation.

## Rig decisions

David answered the four rig questions on 2026-12-19.

1. **Lip sync timing.** kjk's timing is left as it is. It is not tweaked for this slice.
2. **Corrective shapes.** The hero head may carry corrective shapes.
3. **Her blinks.** Her lids are built to close at her own 31.9 degrees. Whatever the shared women's blinks need is handled inside the mod.
4. **Bone positions.** Her face bones' rest positions may move with the sculpt.

## Plan and progress

The plan by stage and every step since are recorded on https://github.com/kjk-engine/roadmap/issues/55. Two rules come with it.

- Work that needs taste or an artist's eye (skin, eye, hair and cloth shading, and other look work) goes to Astra through a codex conversation. The rest is done by Claude.
- The head's shape is built first, with no photoreal pictures, and David judges it in clay in kjk next to her KOTOR head in clay. The pictures come later, for her fine detail and the colour map.

## Research notes

| Note | What it covers |
|---|---|
| `2026-12-19-bastila-ai-tools-survey.md` | Outside AI tools and papers: reference pictures, image to 3D, wrapping and retopology, face textures and delighting, hair, eyes, skin shading, triangle budgets, likeness, prior art, three pipelines. |
| `2026-12-19-bastila-designer-review.md` | What the character designer branch built, what of it applies to Bastila, what it cannot do for a hero head, and the lessons learned. |
| `2026-12-19-bastila-face-mesh.md` | A photoreal face mesh that stays faithful to KOTOR's, built by an LLM in Blender, with drift checks and a 12-step pipeline. |
| `2026-12-19-bastila-face-rig.md` | How her face bones move, weighting a dense face to 13 face bones, corrective shapes, the lip sync timing bug and a 10-step rig plan. |
| `2026-12-19-bastila-hair.md` | Hair card shading, drawing and shadows in kjk, reproducing her hair inside KOTOR's shell, movement and a 12-step pipeline. |
| `2026-12-19-bastila-face-lighting.md` | What lights a face in kjk today, how shipped games light faces in conversations, and seven changes in order. |
| `2026-12-19-bastila-body-and-outfit.md` | Her outfits, the body and dress workflow, cloth and leather shading, flap physics, budgets and five tiers. |
| `2026-12-19-bastila-engine-path.md` | How a hero character reaches every place she is drawn, with the smallest engine change. |
