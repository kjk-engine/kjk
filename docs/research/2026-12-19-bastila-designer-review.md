# Bastila remaster, part B, what the kjk character designer already has

This note reviews the work on kjk's character designer. It asks what of that work can help remaster Bastila Shan's head from KOTOR 1 into a photorealistic head that keeps her likeness. It covers only what exists in this project. A separate note covers outside AI tools.

## How to read the sources

- Code and notes on the designer branch `character-customisation` are cited by their path in that branch. The branch is checked out at `.claude/worktrees/head-paint`. For example, `crates/game/src/our_head.rs:1` means `.claude/worktrees/head-paint/crates/game/src/our_head.rs`, line 1.
- The tracked research notes are in `.claude/worktrees/head-paint/docs/research/`. The main checkout's `docs/research/` is an untracked copy. Two notes exist only in that untracked copy: `docs/research/2026-12-01-skin-shader-research.md` and `docs/research/2026-12-01-eye-shader-research.md`.
- Memory notes are in the HQ's memory notes (not in the repository). They are cited by file name, such as `classic-skin-baked.md`.
- Private test data lives outside the repository, in `~/.claude/tools/likeness-fit-data/`.
- GitHub issues are on the fork `Superd22/kjk`.
- The branch `character-customisation` is 823 commits ahead of `main`. None of the designer's skin shading is on `main` or on `remaster/main` yet.

## Summary

The designer turns one shared MakeHuman head mesh into any head through 174 sliders. It paints that head with one of 12 complexions that Gemini painted onto the head's own texture layout, with light baked into the pictures. It rigs the head to KOTOR's face bones, so KOTOR's own clips move it. The game shows that head on the main character only.

Bastila is unusually present in this work. Viewer 2 opens on her. The shipped head kit was exported for her. She has fits, a lash preset, a hand-made lid, a hand-written hairstyle on an unmerged branch, and a lip part tested on her own KOTOR head in the game. She was dropped as a target for the skin paint because David found her KOTOR texture very flat.

The designer was built toward a different goal from a photoreal hero head. Since 2026-12-01, its goal is good-looking editable heads that belong in KOTOR's stylized look. Realism is explicitly not the goal. Its skin carries baked light, and its engine skin term is a painterly fake that only runs on the designer's own head. The engine has no subsurface scattering pass, no skin specular model and no eye shader.

The parts that transfer best to Bastila are the rig knowledge, the KOTOR measuring tools, the fits of her KOTOR mesh and of two Bastila mods, the lash and lid work, the hair system's Bastila style, the lip part's in-game patching of her KOTOR head, and a long list of rejected approaches.

## 1. What exists today

### 1.1 The base mesh and the fits of KOTOR's heads

- The first bet, on 2026-11-19, was the FLAME head model with controls of our own (`docs/research/2026-11-19-head-roadmap.md`, section "The goal"). FLAME was later replaced.
- Since 2026-11-25 the base is MakeHuman's own head mesh. It has 4,750 vertices (`kotor-heads-as-target.md`). MakeHuman's assets are CC0, while its code is AGPL (`docs/research/2026-11-28-open-source-skin-reuse.md`).
- The game draws that mesh with each triangle cut in four, with the triangles below the neck's cut left out (`crates/character_customisation/head/head_live/src/bin/kjk_head.rs:15`).
- The test set is 57 heads. It holds 45 heads from the two games, Kreia, Bastila and 12 heads from mods (`crates/character_customisation/tools/hq/template-zones-2026-11-19.html:129`). The games hold 194 human face meshes, which come down to 48 distinct shapes (`docs/research/2026-11-18-kotor-head-meshes.md`).
- A KOTOR face mesh holds about 250 vertices in the face region, about one every 6 to 8 mm. The study concluded that a KOTOR face is about half mesh and half paint (`docs/research/2026-11-18-kotor-head-meshes.md`, sections "What lives in the texture" and "Verdict").
- Free fits of our base onto each KOTOR head exist in several generations. They are `kotor-heads/fits_v6`, `fits_v6_smooth`, the wrap tests (`kotor-heads/wrap`, `wrap_fix`) and `freefit2/v1` to `v5` in the private data folder. The registration method and its literature (non-rigid ICP, landmarks, SPLOCS) are in `docs/research/2026-11-28-head-registration-and-sliders.md`.
- A hard rule since 2026-11-25 says that a head is only the shared base plus slider values. No head may keep its own start shape (`heads-from-sliders-alone.md`).

### 1.2 The sliders

- The shipped kit holds 174 sliders (`data/head/kit.json`, version 7, set `x9x`). The Eyes tab has 57, Skull and cheeks 25, Mouth 22, Nose 22, Ears 22, Jaw and chin 19, and Brow and forehead 7.
- A feature's sliders are MakeHuman's artist-made sliders, a fixed base movement, and local sliders built from what MakeHuman misses on the 57 KOTOR heads (`makehuman-approach.md`). The nose was the first feature done this way, as roadmap decision 85.
- Every slider is a fixed push of the skin. No solver runs while the player edits (`sliders-direct-model-a.md`).
- The can't-break check builds heads at slider ends, in pairs and in random mixes, and looks for five kinds of broken skin (https://github.com/Superd22/kjk/issues/58, https://github.com/Superd22/kjk/issues/84).
- The designer's Random button is a port of MPFB's randomiser, because home-made rules made monsters (`copy-makehuman-before-inventing.md`).

### 1.3 The measures and the comparison catalog

- The rules for building a measure are in `docs/research/2026-11-21-head-measures-and-sliders-guide.md`. The main rules are to measure features and shapes rather than millimetres, to read every measure on KOTOR's own meshes first, and to prove each measure with four checks.
- Every reading is listed in `docs/research/2026-11-27-head-measures-registry.md`. Many readings were ported to Rust in the crate `crates/character_customisation/head/head_readings`.
- The comparison catalog shoots any set the same way: seven fixed views in game light and in clay, silhouettes, coronal sections, close-ups per feature and a numbers table (`docs/research/2026-11-26-head-comparison-catalog.md`). Its scripts are in `crates/character_customisation/tools/python/compare_catalog/`.
- On 2026-11-27 a scorecard ran 21 standing readings on all 57 heads of six sets, at about 15 minutes per set (`comparison-catalog.md`).

### 1.4 The skin paint and how it is made

The skin paint went through five approaches. Only the last one ships.

1. **Procedural layers (2026-11-19 to 2026-11-25).** A GPU painter in `crates/character_customisation/head/head_paint_gpu` painted tone, pores, wrinkles, lips, brows, eye makeup and facial hair from the head's 3D surface. David said the result read flat, like SWTOR, and that pushing its sliders made Bastila and Jolee look dirty or bruised (`skin-paint-needs-new-layers.md`).
2. **MakeHuman's CC0 skin pictures as detail (2026-11-28).** The tone was multiplied by the variation of a MakeHuman skin picture within about 6 mm. David found it "way way better and less flat looking". MakeHuman's pictures give the face only about 2 pixels per millimetre (`makehuman-skin-detail.md`).
3. **Painted light and shade fitted to KOTOR, with a Classic bake (2026-12-04 to 2026-12-05).** This is issue 66 (https://github.com/Superd22/kjk/issues/66). It fitted a painted key light to KOTOR's 12 light player heads and 2 dark ones, added cheek modelling and painted pores, and baked the Enhanced look into the texture for Classic lighting (`head_paint/src/light_shade.rs`, `head_paint/src/classic.rs`).
4. **A painted kit from a friend (2026-12-07).** Three textures per sex, a light, a dark and a weathered skin, mixed in the OKLab colour space. They were probably made with Gemini. David said they looked far better than anything we had produced (https://github.com/Superd22/kjk/issues/92, first comment).
5. **Twelve Gemini-painted complexions (shipped, 2026-12-08).** There are six faces per sex, `face_f1` to `face_f6` and `face_m1` to `face_m6`, each 2,048 by 2,048 pixels in our layout. Each face has a light, medium and dark tone, a plain version, aged versions at 45 and 70, and a lipless version. Mark pictures (freckles, moles, pockmarks, sunspots, broken veins, scars, weathering) and two Dark Side stages per sex are layers with sliders (`data/head/`, commits `25fbb63c9`, `249c8e065`, `893ab005f`). The pictures go through Git LFS. They weighed about 470 MB before compression (https://github.com/Superd22/kjk/issues/92).

How the shipped paint is made:
- Gemini paints one whole face onto our UV layout, with its light baked in. Every other layer is made as an edit of that face, "the same image, with only X changed", so it lines up pixel for pixel (issue 92, "Rules for every picture").
- Gemini's tool returns 1,024 by 1,024 pixels. To keep pores sharp at 2,048 pixels, mouth edits were made on a 1,024-pixel crop at native scale, then aligned by an offset search of plus or minus 6 pixels, colour matched on a 24-pixel collar, and feathered back (issue 92, "Gemini handoff for the last four lipless faces").
- Every face's lips are warped into one shared lip outline over lipless skin, so lip sliders stretch the lips like a texture (`lip-paint-baked-mean.md`).
- The painted skin round each eye moves with the eye, so an eye slider does not leave the painted fold behind (commit `478e0b791`).
- The painter mixes the pictures in `crates/character_customisation/head/head_live/src/paint.rs:1108`. The 14 KOTOR player heads each map to one painted face in `head_live/src/skin_look.rs:10`. Bastila is not in that table, so the shipped kit wears face `f1` by default (`head_live/src/paint.rs:38`).
- The painted skin writes a flat gloss map and no height map. So Enhanced lighting shows neither the skin's shine nor its pores. That is open as https://github.com/Superd22/kjk/issues/110.
- The UV layout was redone so the face gets more of the texture. The old layout filled 24% of the texture and gave the lips 4.8 pixels per square millimetre at 2,048 pixels (`docs/research/2026-11-19-head-roadmap.md`, part C). A texel of the face covers about 0.11 mm of skin at 2,048 pixels, measured on Bastila, Carth and Kreia (`head_paint_gpu/src/layers/maps.rs:7`).

### 1.5 The eyes

- Each eyeball is an ellipsoid fitted to its eye opening (`head_eyes::ellipsoid`). It hangs from KOTOR's eye bones `eyela` and `eyera` (`kjk_head.rs:18`).
- The iris, pupil and eye white are painted into one picture of 1,024 by 512 pixels (`data/head/eyes.png`), by `head_paint_gpu/shaders/eyeball.wgsl`. The catchlight is painted too. The engine has no eye shader, no cornea and no refraction.
- The upper lid is our own skin, closed by KOTOR's lid bone. A hinge and a weight per vertex come from MakeHuman's rings round the eye (`eyelids-kjk.md`). KOTOR turns the lid 21.0 degrees on women and 35.3 degrees on men. Our lids close fully only at 34 degrees, and the game does not yet scale the turns in play, so a woman's blink may close only halfway (https://github.com/Superd22/kjk/issues/50).
- The eye shader research lists options without choosing one (`docs/research/2026-12-01-eye-shader-research.md`). The skin plan of 2026-11-30 judged a refracting cornea "not worth it for KOTOR's look" (`docs/research/2026-11-30-skin-look-in-kjk-plan.md`).

### 1.6 The lashes

- The lash is drawn as cards along each lid's rim, with a code-painted picture of wisps. It has nine sliders (https://github.com/Superd22/kjk/issues/93).
- KOTOR's lash looks fall into four families. Bastila is in the third: a heavy black lash with a wing, a solid ridge 15 to 30% of the eye's height that stands off the eye like a shelf (issue 93).
- The lash has rules so it never enters the skin during a blink. It is checked at a quarter, half and three quarters of the blink and closed.

### 1.7 The lips, teeth and mouth

- The lips are a separate part built from 14 named numbers, with KOTOR-style hard edges (`lip-part-from-numbers.md`, `crates/game/src/lip_part.rs:1`). Our head always wears it since commit `7865444c3`.
- The teeth and tongue are Gemini pictures (`data/head/teeth*.png`, `tongue.png`). The upper teeth hang from `head_g` and the lower from `f_jaw_g`, as on KOTOR's heads (https://github.com/Superd22/kjk/issues/50).
- The inside of the mouth is darkened by vertex colours (`teeth-and-tongue-pictures.md`).
- Issue 59 is closed (https://github.com/Superd22/kjk/issues/59). David owns the lips and does not want others to change them (`lips-owned-by-david.md`).

### 1.8 The hair

- Hair groups are strokes or filled areas on a grid, shaped by dragging points. Brows and stubble are hair groups too (`crates/character_customisation/GLOSSARY.md`).
- The 3D hair has three layers: a cap that follows the skull, cards and tubes for locks, and short hairs painted on the skin (commit `875f06f74`).
- The 3D hair is on the branch `hair-3d`, two commits ahead of `character-customisation`, and not merged (https://github.com/Superd22/kjk/issues/74).
- The hair cap and cards are painted like KOTOR paints its hair, with broad clumps and dark gaps. Hair physics is out of scope for v1.0 (https://github.com/Superd22/kjk/issues/46).

### 1.9 The engine's lighting modes and skin shading

- The game has three lighting modes (`crates/game/src/rolloff.rs:78`). Classic keeps the original 0 to 1 look. Enhanced is a linear HDR pass with filmic tone mapping. Baked is Enhanced with kjk's own baked lightmaps.
- Classic lighting lights a head with KOTOR's lamps on the colour texture and nothing more. David decided that grain and sheen must be baked into the texture for Classic, and that live skin shading goes behind Enhanced only (`classic-skin-baked.md`).
- Under Enhanced lighting, the designer's head gets a skin term compiled as `OUR_SKIN` in `crates/game/src/odyssey.wesl`. It is chosen for textures whose names start with `kjkhead_` (`crates/game/src/scene.rs:2854`, `crates/game/src/our_head.rs:746`). It holds these pieces:
  - a per-channel wrap of the light past the shadow's edge, 0.35 in red, 0.1 in green and 0.05 in blue (`odyssey.wesl:355`);
  - a painterly lit plateau, so the lit side reads as a few broad planes (`odyssey.wesl:360`);
  - a warm band along the shadow's edge (`odyssey.wesl:364`);
  - a shadow colour per face zone, from a zone map: rose on the cheeks, nose and ears, mauve round the eyes, deep red on the lips and olive on the jaw (`odyssey.wesl:377` to `381`, `skin_shadow_colour` at `odyssey.wesl:920`);
  - a darker rim at the face's outline (`odyssey.wesl:385`);
  - light through the ears from behind, after Jimenez's 2010 transmittance profile (`odyssey.wesl:388` to `400`);
  - an optional procedural grain with GGX glints, roughness 0.35 to 0.7 and a weak bump, after Kenny Praise's Blender skin video (`OUR_SKIN_BUMP`, `odyssey.wesl:729` to `880`).
- Every other model gets the generic Phase 4 material in Enhanced lighting. It reads an optional tangent-space normal map named `<texture>_n` and an optional roughness, metalness and cavity map named `<texture>_rm`, with GGX specular (`crates/game/src/material.rs:158` to `161`, `crates/game/src/scene.rs:2780` to `2846`, `odyssey.wesl:4442`). This applies to any model whose texture has those companions in the override folder. I did not confirm in play that creature heads load the companions through the same path as placed models (`crates/game/src/viewer.rs:2755` to `2790`).
- Characters are lit by hybrid probes for indirect light and live direct lights, with hardware ray-traced room occlusion on Vulkan Ultra (`docs/superpowers/plans/2026-11-27-phase3-hybrid-character-lighting.md`).
- The engine has no screen-space subsurface blur, no pre-integrated skin lookup table, no two-lobe skin specular and no hair shading model.
- An unmerged branch, `skin-shader-sota`, adds a tiling scanned pore normal map (CC0, "Human Materials 1") with pore glints in Enhanced lighting. It also lets diffuse light see only 20% of the pores' tilt. The commits are `b2a43dc86` and `bf06fd403`. The same branch adds `head_obj`, a tool that writes the head as the game builds it, for rendering in Blender.

### 1.10 The export to game files and play

- `kjk_head` exports viewer 2's head into `data/head`: the kit the game builds the head from, and the pictures painted at the kit's values (`crates/character_customisation/head/head_live/src/bin/kjk_head.rs:1` to `26`).
- The game builds the skin, eyeballs and lash from the kit, in a KOTOR head model's space, and draws them in place of the KOTOR head the body wears (`crates/game/src/our_head.rs:1` to `22`). The head hangs on the body's head hook.
- Only the main character wears the custom head (https://github.com/Superd22/kjk/issues/49). Custom heads for NPCs and companions are out of scope for v1.0 (https://github.com/Superd22/kjk/issues/46).
- `data/head` was about 16.5 MB without the face pictures. Shipping it in release packages is open as https://github.com/Superd22/kjk/issues/109.
- There is also a test switch that patches a KOTOR head model's own skin at load. `KJK_LIP_PART=<model>=<file>` cuts the model's lips out and puts the lip part in their place, with the model's own texture places and skin weights (`crates/game/src/lip_part.rs:10` to `12`, `crates/game/src/viewer.rs:2405`). It was used on Bastila's K1 head.

### 1.11 The rig and facial animation

- The rig contract lists what any new head must keep for KOTOR's clips, lip sync, blinks and head turns to work (`docs/research/2026-11-16-head-body-rig-contract.md`). Its checklist for a new head is at line 326.
- `head_live::rig` places the face bones on each new shape with a learned regressor and gives the skin its weights (`crates/character_customisation/head/head_live/src/rig.rs:1` to `4`). The calibration files are `rig_weights_model.json`, `rig_regressor.json` and `rig_lips.json` in `data/head`.
- Since 2026-12-06, the brows, nostrils and lower lids take the average weights of 44 KOTOR heads (`data/head/face_weights.json`, commit `7af237556`).
- Sixteen portrait expressions are our own, built from MakeHuman's CC0 pose units on KOTOR's face bones (`data/head/expressions.json`, commit `981995be6`). Smile 2 looks odd even on KOTOR's own Bastila, and the smiles lift the two halves of the lower lip unevenly (https://github.com/Superd22/kjk/issues/108).
- David decided that animation keeps KOTOR's bones and adds no new ones. Every animation must work on every KOTOR face, including modded heads (`animation-on-every-kotor-face.md`).
- Known gaps in play: our mouth opens about half as far as KOTOR's under the same bone moves (15 mm against 4 mm in one key of KOTOR 2's emotions clip). Lip sync from the game's lip files on our head is not checked. Lid scaling is missing in play (https://github.com/Superd22/kjk/issues/50).

### 1.12 Other parts that are done

- The head record saves sliders, paint, eye look, hair groups, makeup and markings (https://github.com/Superd22/kjk/issues/47, https://github.com/Superd22/kjk/issues/91).
- Headgear is fitted and pushed out of the skin (`crates/game/src/headgear_fit.rs`, https://github.com/Superd22/kjk/issues/51).
- The portrait is rendered from the custom head at 512 by 512 pixels (https://github.com/Superd22/kjk/issues/53).
- Co-op sends the head record in the lobby (https://github.com/Superd22/kjk/issues/54).

## 2. What applies to Bastila

### 2.1 Bastila's resource names in KOTOR

- **Head model.** `p_bastilah`. Its face mesh `head` has 554 vertices and 784 triangles. The model also holds `hair` (362 vertices), `hairbangs` (120 vertices), the lids `eyellid` and `eyerlid` (52 vertices each), the eyeballs `eyela` and `eyera`, the teeth and a tongue of 22 vertices (`docs/research/2026-11-18-kotor-head-meshes.md:475`, private inventory `kotor-heads/inventory_raw.json`).
- **Face texture.** `p_bastilah04`, 256 by 256 pixels in KOTOR 1 (`docs/research/2026-11-16-likeness-recreation.md:212`). The survey lists no alternate textures for her head. I did not check `heads.2da` for dark side variants myself.
- **Skin bones.** The face skin uses the same 16 bones as every human head: `necklwr_g`, `neck_g`, `head_g` and 13 face bones (`kotor-heads/survey.json`).
- **Supermodel chain.** `p_bastilah` names `p_bastilabb` as its supermodel, which names `s_female03` (`docs/research/2026-11-16-head-body-rig-contract.md:95`).
- **Her own clips.** Bastila's head carries `pause1`, `talk`, `pause2`, `tlknorm` and `listen`, which win over the supermodel's (`docs/research/2026-11-16-head-body-rig-contract.md:95`). So her lip sync comes from her own `talk` clip.
- **Hair.** Her `hair` and `hairbangs` are dangly meshes (`docs/research/2026-11-16-head-body-rig-contract.md:91`).
- **Appearance rows.** `Party_NPC_Bastila`, `Party_NPC_Bastila_CUTSCN` and `Party_NPC_Bastila_SLAVE` use the head. It sits in `heads.2da` row 1 (`kotor-heads/survey.json`).
- **KOTOR 2.** KOTOR 2 ships the same `p_bastilah` geometry and texture.
- **Bodies.** `p_bastilabb` and `p_bastilabb02`. Her dress carries flap, shoulder and cape bones (`docs/research/2026-11-19-loose-bone-solver-prep.md:163`).
- **Cutscene models.** Three KOTOR 1 stunt models carry their own copies of Bastila's hair and lids: `m12aa_c07_char02`, `m41ad_c01_char01` (which uses an older texture, `p_bastillah01`) and `m44ac_c01_char01`, the dark side ending (`kotor-heads/inventory_raw.json`). The torture scene uses `m44aa_c02_char01` (`docs/research/2026-11-19-malak-cutscene-cloth.md:31`). A new `p_bastilah` alone would not reach these cutscenes. I did not check whether their face meshes are separate copies.
- **A test head.** `p_bastillah`, with a double "l", sits in `heads.2da` row 0 under the label "Test" and is not in the mesh survey.

### 2.2 Bastila in the designer's work so far

- **Viewer 2 opens on her.** The export tool's default head is `p_bastilah` (`kjk_head.rs:41`).
- **The shipped kit was exported for her.** `data/head/kit.json` names `"head":"p_bastilah"`. The woman's base mesh of the starting heads is that kit's own (`crates/character_customisation/head/head_live/src/starting.rs:4`). So the game's default woman's head is our slider fit of Bastila's KOTOR mesh, with face `f1`'s paint.
- **Fits.** There are fits of `p_bastilah` and of two Bastila mods, `mod_tcs_bastila` and `mod_improved_bastila`, in `kotor-heads/fits_v6`, `fits_v6_smooth`, the wrap folders and `freefit2/v1` to `v5`.
- **Mod meshes.** TCS Bastila V7.1 has 6,328 vertices and 12,544 triangles. It started as the vanilla head subdivided twice. Improved Bastila has 414 vertices and 800 triangles, reshaped toward the cover art (`docs/research/2026-11-18-kotor-head-mods.md:173` to `195`). Mod heads are private test targets only, and kjk never ships them or anything derived from them (`kotor-heads-as-target.md`).
- **Higher-resolution textures of her face, privately downloaded.** RedRob41's party fix is 2,048 pixels. Fen's Bastila and two 4x upscales are 1,024 pixels. Curtis1973's retexture and two Ultimate Character Overhaul lite textures are 512 pixels (`kotor-heads/hd-textures/*/png/p_bastilah04.png`). Bastila's mod texture gives her lips 42 pixels per square millimetre at 2,048 pixels (`docs/research/2026-11-19-head-roadmap.md:76`).
- **Measures of our fit against her KOTOR head.** Our fit's mouth is 52.0 mm wide against KOTOR's 53.5 mm (`docs/research/2026-11-19-head-roadmap.md:318`). Our inner brow sits 4.4 mm higher than hers, and our nose root is 5.0 mm narrower (`docs/research/2026-11-19-head-roadmap.md:302` to `303`).
- **Faults found on her.** A notch at the root of the nose reads as a bump at three quarters, and a dark band crosses the nose root in game light (`crates/character_customisation/tools/python/compare_catalog/gaps/nose_bumps.py`, `gaps/light.py`). Her lower lip was "a bit wrong" in fullness and "too forward" in viewer 2 (`gaps/lowlip_full.py`, `gaps/lowlip_reach.py`). No proven reading exists for the nose root band (`comparison-catalog.md`).
- **Her lids and lash.** Her KOTOR lid piece and the Handmaiden's protrude so far that they form a capsule (`eyelids-kjk.md`). A hand-set lid wedge read off her KOTOR corners is in `crates/character_customisation/head/head_readings/src/bin/r149_lid_cut.rs:1375` to `2205`. Her liner wing sticks out past her eye and could not be made by paint transfer (`docs/research/2026-11-19-eyelids-and-lashes.md:61`). The lash preset `BASTILA` is in `crates/character_customisation/head/head_eyes/src/lash/cards.rs:129`, with her lower lash at 66% of the upper (commit `45396839a`).
- **Her hairstyle.** The file `crates/character_customisation/head/head_hair/styles/p_bastilah.json` on `hair-3d` describes hair swept back to a raised knot about 35 mm high, thin bangs, a lock in front of each ear and two tails. Commit `aaed76c11` made her tails thick tubes that start behind the ears and hang below the jaw.
- **The lip part on her KOTOR head in the game.** `LIP_GAME=k1 lip_part bake <out.json> p_bastilah` writes her skin cut open round the lips plus the part, and the game loads it with `KJK_LIP_PART`. It held up at rest, in a smile, in the shocked pose and in talk (`lip-part-from-numbers.md`). This is the closest existing precedent for replacing part of an NPC head's mesh in play.
- **Expressions on her KOTOR head.** The 16 portrait expressions play on KOTOR's own Bastila. Pictures of Smile 2 on her are on https://github.com/Superd22/kjk/issues/108.

### 2.3 Why Bastila was dropped as a skin paint target

On 2026-11-25 she was a paint target for a few hours. David then dropped her, because her KOTOR texture is very flat. A flat texture does not help learn what gives KOTOR's skin its depth (`skin-targets-player-heads.md`). Since then the paint targets are the 14 player heads, and Bastila is left out of averages and templates. One older median still includes her: the "KOTOR structure" test data in `crates/character_customisation/head/head_paint_gpu/src/head.rs:56`.

For the remaster this matters twice. Her original texture carries little painted light and shade, so a likeness built from it gets little help from her painted modelling. And the mod textures listed above are a richer reference for her look, but only as private reference.

### 2.4 What transfers directly and what needs adapting

These parts transfer directly:
- the rig contract and its checklist, because a Bastila hero head must keep KOTOR's node names, her own clips and the 4-weights-per-vertex limit;
- the fits and readings of her KOTOR mesh, which give measured proportions to hold the likeness to;
- the comparison catalog's fixed views, which can compare a hero head with her KOTOR head and the mods;
- the lash cards and the `BASTILA` preset, the lid rules and the blink checks;
- the hair style file and the tube locks, once `hair-3d` lands;
- the lip part's model patching and its lessons about which bone a lip vertex must follow;
- the teeth and tongue pictures and their bone hookup;
- the Gemini editing rules of issue 92, which are general rules for consistent texture layers.

These parts need adapting:
- the skin paint, whose baked light fights a relightable photoreal skin;
- the `OUR_SKIN` shader term, which is stylized and tied to `kjkhead_` textures;
- the slider kit, which a fixed bespoke head does not need;
- the face weights, which were averaged from 44 heads and are blurred for a mouth that moves like KOTOR's rigid panels.

## 3. What the designer pipeline cannot do for a photoreal hero head

### 3.1 The goals differ

- Since 2026-12-01 the designer's goal is good-looking starting heads and sliders that cannot make monsters. Exact likeness is no longer a goal (`clean-up-direction.md`).
- KOTOR's faces are a style check, not targets to copy (`crates/character_customisation/GLOSSARY.md`, "Style check").
- On 2026-11-30 David chose a stylized look like KOTOR's. Under Enhanced lighting a physically based way is preferred if it reaches the look, but "the goal is not realism" (`skin-paint-from-scratch-in-kjk.md`).
- A hero head can be a fixed asset. It needs no sliders, no can't-break check over slider ranges, and no shared UV layout. The designer's rules against per-head shapes and per-head paint do not apply to it.

### 3.2 The mesh and the texture

- The designer's mesh is MakeHuman's 4,750-vertex head, cut once, shared by every head. A hero head can have its own topology with edge loops for the lid crease, the lip border and the nasolabial fold. The lip work found that a push of the skin cannot draw a sharp lip ridge on points 2.7 mm apart with no row of points on the ridge (https://github.com/Superd22/kjk/issues/59, "Why the shape work kept failing").
- The designer's texture is one 2,048-pixel colour picture with baked light. A photoreal head needs separate albedo, normal, roughness and probably cavity and scatter maps, at 4,096 pixels for close-ups.
- Our layout's texel covers about 0.11 mm at 2,048 pixels on the face. That is enough for pores at dialogue distance.

### 3.3 The painted skin has baked light

- Issue 92 says it plainly: "We keep the painted look, including its baked light, because our own lighting cannot match it."
- Baked light does not move when the lamp moves. A photoreal skin must be lit by the scene. So a Bastila skin has to start from an unlit albedo, and the light must come from the shader.
- The painted pictures were made by editing one Gemini face. The rules for editing (same layout, edit rather than regenerate, same light) still help. The rule "same light" becomes "no light".

### 3.4 What the engine's lighting can do today

- **Classic lighting** can only show what is in the colour texture. A photoreal head in Classic lighting would need its light baked in, as the designer's Classic bake does (`head_paint/src/classic.rs`). That loses relighting. The decision that Classic keeps the fixed-function look applies here too (`classic-skin-baked.md`).
- **Enhanced lighting** gives any model GGX specular with a normal map and a roughness map, if `<texture>_n` and `<texture>_rm` exist. A Bastila head shipped as a model override with those companions would get a generic physically based look without engine changes. It would not get any skin-specific scattering.
- **The `OUR_SKIN` term** gives a cheap, painterly imitation of scattering (a per-channel wrap, a warm band and zone shadow tints). It is enabled only for `kjkhead_` textures and reads a zone map and a thin-skin map in place of the lightmap and the sphere map (`odyssey.wesl:4522`). Reusing it for Bastila would be a small engine change, but its terms were tuned for a stylized look and lose the shadow side's detail.
- **Missing pieces.** There is no screen-space subsurface blur, no pre-integrated scattering, no transmission beyond the ears' approximation, no two-lobe skin specular, no micro-detail normal tiles in the shipped default, no eye shader with a refracting cornea or iris parallax, and no anisotropic hair shading. The skin plan of 2026-11-30 judged a real subsurface pass, a clear coat and a refracting cornea "not worth it for KOTOR's look". That judgement was made for stylized heads and does not hold for a photoreal one.
- **Character light.** Characters get hybrid probes for indirect light and live direct lights. A dialogue close-up often has few directional lamps. The detail map note warned that a normal map shows nothing under flat ambient light (`docs/research/2026-11-20-head-detail-maps.md`, summary). A photoreal face may need its own dialogue key light. I did not check whether kjk has one.

### 3.5 Play and animation

- Only the main character wears a custom head. Bastila is a companion and an NPC, so the `our_head` path does not reach her. A hero head would go through KOTOR's normal model path, as a replacement `p_bastilah`, or through a new hook that extends `our_head` to named NPCs. The lip part's `KJK_LIP_PART` patch shows that model patching at load is possible.
- KOTOR's clips move the face by bones only. A photoreal face needs more faithful deformation than 13 face bones give, but adding bones is ruled out (`animation-on-every-kotor-face.md`). So the hero head's realism in motion is limited to good skin weights, corrective tricks that need no bones, and her own `talk` clip.
- Our head's mouth opens about half as far as KOTOR's under the same bone moves (https://github.com/Superd22/kjk/issues/50). A hero head built with its own weights would have to be checked against her own `talk` clip, `tlknorm` and the 16 lip shapes.
- A female blink turns the lid 16 to 22 degrees in KOTOR's clips. A realistic lid needs to close within that turn, or the game must scale the turn (https://github.com/Superd22/kjk/issues/50).

## 4. Lessons a Bastila effort must respect

### 4.1 Judging and showing

- Judge heads in the engine, not in viewer 2's three.js light. David said "we need to start seeing stuff in engine rather than in three.js or i'm afraid we will drift" (`judge-heads-in-engine.md`). The lip history shows faults that only appeared in the game (https://github.com/Superd22/kjk/issues/59, finding 5).
- Show pictures in the game's own light, with no look-dev light (`show-game-light.md`).
- Do not say something works from numbers alone. Give David videos or a viewer (`show-dont-claim.md`). Every choice comes with videos on a page (`choices-come-with-videos.md`).
- Show KOTOR next to the new version only, with no "ours today" column (`compare-kotor-to-new.md`).
- A fault is broken only if it shows on the whole face at a normal distance (`broken-means-visible.md`).
- David checks each paint step in the game before the next one starts (`david-checks-each-paint-step.md`).
- Do not call an option "the best" before David has looked (`no-best-before-david-sees.md`).
- Make a look David passed the default before calling the work done. In issue 66 the passed look stayed behind test switches after the ticket closed (`skin-style-paused.md`).

### 4.2 Measures

- A measure must be proven on KOTOR's own meshes first, and must measure what a person sees (`docs/research/2026-11-21-head-measures-and-sliders-guide.md`). The lip targets were wrong at least nine times, and each wrong target produced a set that passed its numbers and looked wrong to David (issue 59).
- Millimetres missed what David saw. The upper lip was "not tall enough" while the numbers matched (issue 59).
- Shots of the same head differ between runs because the idle animation moves the head. A fixed crop of the nose read 84 in one shot and 127 in the next (issue 66, step 17).
- In zsh, a variable that holds several settings is not split into words. The shots of issue 66 steps 12 to 14 silently dropped their paint settings because of this (`zsh-no-word-split-before-restore.md`).

### 4.3 Skin and paint

- Drawn crease lines were rejected as "really really bad". No thin dark lines, and no lines along a zone's edge. A colour change at a zone's edge fades over several millimetres (`drawn-crease-lines-rejected.md`).
- Colour grain was rejected. The look of good skin comes from bump and light, not colour speckle (issue 66, step 2).
- A bump that shades every lamp's matte light was rejected as far too deep. Fine detail must live in the highlight and in roughness, with a weak bump (issue 66, step 3, `classic-skin-baked.md`).
- Pores painted as embossed blobs with their own light and shade looked far too big on Bastila (`skin-paint-needs-new-layers.md`). KOTOR's pores measure 0.4 to 0.5 mm across and 1.2 to 1.5 mm apart on the A4 cheek (issue 66, step 6).
- Pores laid out in the texture's layout came out as stretched dashes. They must be placed in 3D on the skin (issue 66, step 13).
- Stronger glints made skin look wet, and widening them made the face flat (issue 66, step 9). Glints were halved and the roughness range narrowed to 0.35 to 0.7.
- A shine reads as a paler lit colour. Matte lit skin keeps or gains saturation as it brightens (issue 66, step 12).
- Pushing the old procedural skin sliders made faces look dirty or bruised. Real texture (MakeHuman's CC0 skins, then Gemini faces) beat procedural noise (`makehuman-skin-detail.md`, issue 92).
- Every image layer must be an edit of one base face. A regenerated picture moves the eyes, nose and mouth by a few pixels and no longer lines up (issue 92, rule 2).
- Image models are not reliable at normal or height maps of a whole face. Masks come from our landmarks, not from Gemini (issue 92, "What we do not ask Gemini for").
- Gemini's 1,024-pixel output halves pore sharpness on a 2,048-pixel face unless the edit is made on a native-scale crop (issue 92).
- A Gemini face painted with makeup or blush cannot have them removed by a slider. Ask for plain faces first (issue 92, fault 3).
- A painted feature stays where it was painted when a slider moves the shape. The lips and the fold under the eye both hit this (issue 92). For a fixed hero head this risk moves to animation: baked shading must not fight the moving face.
- Refit the paint after any shape change, in the same step (`refit-paint-after-shape.md`).
- The skin's surface must be smooth. Our heads looked like "papier maché" in clay because of shallow dents 8 to 15 mm wide. Smoothing after the fact removed at most 10 to 20% of the roughness (https://github.com/Superd22/kjk/issues/68, `skin-smoothness-and-age.md`).
- MakeHuman's age targets were a dead end for wrinkles. Clean wrinkles need artist shapes or paint (`skin-smoothness-and-age.md`).

### 4.4 Lips, eyes and animation

- The shape, the paint and the movement of the lips must be built and judged together, in the game. Working on them apart was the main cause of four restarts (issue 59, finding 2).
- KOTOR's lips are rigid panels of a few flat faces, each following one bone. Averaged weights turn their sharp steps into one blurred ramp (issue 59, "Why KOTOR's heads deform cleanly and ours do not").
- KOTOR's models keep hard normals along the line between the lips on 42 of 45 heads. Without such edges a rebuilt upper lip vanished in clay (`lip-part-from-numbers.md`).
- The inside of the mouth must be dark, as KOTOR's is (`teeth-and-tongue-pictures.md`).
- A rigid lid piece cannot close well, because our upper lid stands 3.5 to 6 mm in front of the eyeball. The lid had to become the skin's own lid (`eyelids-kjk.md`).
- A lid piece once matched from the front but formed a cone from above. Check close-ups from three quarters and above (`close-up-checks.md`).
- Lashes must be checked at four moments of the blink, not only closed (issue 93).
- Never add face bones. Fix skin weights toward KOTOR's instead (`animation-on-every-kotor-face.md`).

### 4.5 Ways of working

- Never let a model invent how skin moves by eye. Take movement from an artist's shape, KOTOR's heads or David's words (`slider-authoring-is-the-fear.md`). For a hero head, the same fear applies to sculpting by eye from pictures.
- Copy MakeHuman or MPFB before inventing a behaviour (`copy-makehuman-before-inventing.md`).
- Keep what works and change only what was asked (`change-only-what-was-asked.md`).
- Write our own code from papers for techniques found in GPL or closed sources. Never copy their files (`skin-shader-research.md`). kjk is MIT.
- Mod heads and likenesses of real people are private test targets only and never ship (`kotor-heads-as-target.md`).
- When remastering a texture, first write down what material the original evokes and keep its marks (`judge-original-material.md`).
- Take no frame rate measurements unless David asks (`no-unasked-measurements.md`).
- Remaster content goes in the remaster repository, not in kjk. A system runs only when its data is present (`remaster-main-dev-branch.md`).

## 5. Prior art on face textures and skin shading, so it is not repeated

### 5.1 `docs/research/2026-11-28-face-texture-sota.md`

- It surveyed procedural layers, texture synthesis by example, pigment models, inverse procedural fitting, learned texture models, diffusion UV generators, neural texture compression, wrinkles and age, specular and subsurface colour, and shipped creators.
- It concluded that nothing learned from photographs or scans could ship in kjk, because the licences are non-commercial or unstated and no model has code a Rust game can run.
- It also concluded that none of those models matched KOTOR's look, because they make photographic skin. That conclusion was about the stylized designer. For a photoreal Bastila it reverses: photographic skin is the goal, but the licence and runtime findings still stand.
- It recommended, in order, fitting the paint to KOTOR's statistics per region, pigment maps separated from KOTOR's textures with Tsumura's method, a signed distance stamp layer, one age driver, a histogram-preserving grain blend and regional gloss values.
- It named FaceRiff (SIGGRAPH Asia 2026), DreamFace, VISAGE, the Ubisoft LaForge head generator and a GAN distilled from diffusion. All were judged reading only.
- It found that shipped creators pick authored complexions and expose a few knobs. MetaHuman's map set (base colour, packed specular, roughness, normal, a 512-pixel scatter map) is the reference production set.
- It could not read Weyrich and colleagues' regional specular numbers.

### 5.2 `docs/research/2026-12-01-skin-shader-research.md`

- It listed sources kjk cannot use: Universal Human, Advanced Skin for Skyrim (GPL-3.0), Unreal's and Unity HDRP's skin code, NVIDIA FaceWorks, Texturing XYZ, 3D Scan Store, Digital Emily, and FLAME's texture space.
- It listed sources kjk can reuse: Penner's pre-integrated skin (method), Godot's screen-space skin blur (MIT), Jimenez's Separable SSS (BSD-style, with a credit line), Bevy's diffuse transmission (MIT or Apache-2.0), Filament's subsurface model (Apache-2.0), Pixar's RenderMan skin presets, ShareTextures Human Skin 5 (CC0) and a CC-BY Blender skin.
- It ranked stylized techniques. Only the colour ramp, zone shadow colours and rim were built (the `OUR_SKIN` term).
- Its section on fine detail recommends a stack: diffuse light on the smooth normal, a fine bump only in the highlight, cell-noise pores at 0.6 to 1.0 mm by region, a cavity term inside Fresnel, detail fading into roughness with Tokuyoshi and Kaplanyan's filter, and one GGX lobe at roughness 0.4 or Unreal's two lobes. It cites Jimenez's "Next-Generation Character Rendering", Call of Duty WWII's detail gloss, Uncharted 4's micro shadowing, Graham et al. 2013 and Nagano et al. 2015.
- David said he does not care about a closed skin tone field and deferred makeup.

### 5.3 Other notes on the same ground

- `docs/research/2026-11-28-procedural-skin-that-reads-as-skin.md` argues that paint cannot make light scatter, and that the renderer needs scattering.
- `docs/research/2026-11-28-open-source-skin-reuse.md` concludes that no permissive open skin generator beats kjk's own, and that Jimenez's separable SSS is the most promising renderer reuse.
- `docs/research/2026-11-30-skin-look-in-kjk-plan.md` planned four cheap shader terms and judged a real subsurface pass, a clear coat and a refracting cornea not worth it for KOTOR's look.
- `docs/research/2026-11-30-mpfb-skin-materials.md` found that MPFB's subsurface weight is only about 0.015 to 0.02, so its scattering is very faint.
- `docs/research/2026-11-20-head-detail-maps.md` found that the original engine masks specular by one minus the colour texture's alpha, as mod heads do. It predates the Phase 4 normal and roughness maps.
- `docs/research/2026-11-17-head-scan-datasets.md` found no truly open dataset of 50 or more real heads. Ava-256, FaMoS, NoW and Multiface are non-commercial.
- `docs/research/2026-11-16-likeness-recreation.md` gathers what carries a face's identity. Eyebrows matter more than eyes for recognition, and hair and the face outline dominate at low resolution.
- `docs/research/2026-12-05-eyelash-rendering.md` and issue 93 cover lash cards.

## 6. Suggested follow-up research topics

1. **A skin shading model for one hero head in Enhanced lighting.** Compare Jimenez's separable SSS, Godot's MIT blur, pre-integrated skin with a curvature lookup, and Bevy's diffuse transmission on kjk's renderer. Measure what each needs from the material (a scatter map, a curvature map, a thickness map) and how it combines with the hybrid probes and ray-traced shadows. Decide whether a skin-only pass is a small engine change.
2. **Two-lobe skin specular and micro-detail.** Specify the roughness, cavity and detail-normal maps for Bastila, and how they fade into roughness at a distance, from the fine detail stack in `docs/research/2026-12-01-skin-shader-research.md`.
3. **An eye for a hero head.** Look at a cornea with refraction or iris parallax, a wet tear line and a caruncle, within the constraint that the eyeballs stay rigid meshes named `eyela` and `eyera` turned by KOTOR's clips.
4. **Hair for a hero head.** Look at strand-like cards with an anisotropic highlight (Kajiya-Kay or Marschner), alpha-to-coverage or dithering with TAA, and how dangly meshes move under the engine's loose-part simulation. Check the hair patent rule of decision 38 first (`docs/research/2026-11-19-drawn-and-procedural-hair.md`).
5. **A likeness target set for Bastila.** Gather and rank her references: the 256-pixel KOTOR texture, her mesh, the official cover art, concept art, in-game close-ups, and the private mod heads and textures. Decide which features carry her likeness (brows, the heavy lash and wing, the lip shape, the hair) and how to measure each. The likeness note's ranking of features is the starting point.
6. **How a hero head reaches the game.** Compare a replacement `p_bastilah` model in the override or remaster content with `_n` and `_rm` companions, an extension of `our_head` to named NPCs, and the lip part's load-time patching. Confirm in play that creature heads load `_n` and `_rm` companions. List every model that draws Bastila's face, including the cutscene stunt models.
7. **Deformation of a dense face on KOTOR's 13 face bones.** Find how to weight a photoreal mesh so that her own `talk`, `tlknorm`, `listen` and the body clips look good, with no new bones. Study corrective shapes driven by bone angles, if they can be added without new bones, and the rigid-panel finding of issue 59.
8. **Her own clips and lip sync.** Measure her `talk` clip's 16 shapes and the lid turns in her clips on her KOTOR head. Check the likely kjk lip sync timing bug in `docs/research/2026-11-16-head-body-rig-contract.md` (shape s sampled at s times length divided by 16, where the keys sit at s divided by 30 seconds).
9. **Texture authoring from image models for a relightable skin.** Find how to get an unlit albedo, not a lit painting, from Gemini or other tools. Test delighting, and test deriving normal and cavity maps from scans or sculpts rather than from image models. Reuse the edit-not-regenerate and crop-at-native-scale rules of issue 92.
10. **Dark side stages for a hero head.** KOTOR shows four dark side stages. Find whether Bastila's dark side look in KOTOR 1 changes her head texture or model, and plan matching albedo layers. The designer's Dark Side layers are a precedent.
11. **Classic lighting for a photoreal head.** Decide whether Bastila's hero head appears in Classic lighting at all, and if so, how its light is baked without looking out of place next to KOTOR's other heads. The designer's Classic bake in `head_paint/src/classic.rs` is the starting point.
12. **A dialogue light for close-ups.** Check how kjk lights a face in a conversation close-up today, and whether a photoreal face needs a key and rim light of its own.
13. **Performance on the low-end target.** Measure a 10,000 to 30,000 vertex head with 4,096-pixel maps and a skin pass against `docs/research/2026-11-18-minimum-gpu-target.md`, only when David asks for numbers.
14. **Rights and licences.** Check what may ship: a likeness of a Lucasfilm character derived from BioWare's mesh and texture, scan data, CC0 skin sets, and code under MIT, BSD or Apache. The mod heads may never ship.

## 7. Files and data worth opening first

- `.claude/worktrees/head-paint/docs/research/2026-11-16-head-body-rig-contract.md`, for the rules any new head must keep.
- `.claude/worktrees/head-paint/docs/research/2026-11-18-kotor-head-meshes.md`, for Bastila's mesh facts.
- `.claude/worktrees/head-paint/docs/research/2026-11-18-kotor-head-mods.md`, for the Bastila mods and their terms.
- `.claude/worktrees/head-paint/crates/game/src/odyssey.wesl`, lines 340 to 400 and 729 to 925, for the skin term.
- `.claude/worktrees/head-paint/crates/game/src/our_head.rs`, for how a non-KOTOR head is drawn in the game.
- `.claude/worktrees/head-paint/crates/game/src/lip_part.rs`, for patching a KOTOR head model at load.
- https://github.com/Superd22/kjk/issues/59, https://github.com/Superd22/kjk/issues/66 and https://github.com/Superd22/kjk/issues/92, for the full histories of the lips and the skin.
- `~/.claude/tools/likeness-fit-data/kotor-heads/k1/obj/p_bastilah.obj` and `p_bastilah04.png`, Bastila's KOTOR mesh and texture exported for study.
- `~/.claude/tools/likeness-fit-data/kotor-heads/hd-textures/`, the private higher-resolution Bastila textures.
