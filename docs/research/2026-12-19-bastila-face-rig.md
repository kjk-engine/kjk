# Rigging a hero Bastila head to KOTOR's face bones

This note was written on 2026-12-19. David wants to remaster Bastila Shan from KOTOR 1 as a photorealistic hero head. Her KOTOR head, `p_bastilah`, has 554 skin vertices and 784 triangles. The new head will have tens of thousands of triangles. It must keep KOTOR's bones and add no new ones, so that every KOTOR facial clip and the lip sync still work on it (the memory note `animation-on-every-kotor-face.md`).

The note answers five questions. It describes how Bastila's face bones move. It collects the known ways to weight a dense face to a few bones, including corrective shapes. It lists what the character designer's rig work gives a hero head. It checks the lip sync timing in kjk against the original game. It ends with a recommended way to rig the hero head, as steps.

It builds on the rig contract, `docs/research/2026-11-16-head-body-rig-contract.md`. It does not repeat that note, and it corrects one of its conclusions (the section "The lip sync timing").

## How this was checked

- **Bastila's own files.** `p_bastilah`, her body `p_bastilabb` and the supermodels `s_female03`, `s_female02`, `s_female01`, `s_male02` and `s_male01` were copied out of the Mac install of KOTOR 1 with `kjk extract k1`. A throwaway Python reader in the session's scratch folder read each model's node rests and every clip's position and rotation keys. It follows kjk's own parser (`crates/fmt_odyssey/src/mdl.rs:455-530` for nodes and controllers, `crates/fmt_odyssey/src/mdl.rs:860-915` for animations). The skin weights came from the existing tool `~/.claude/tools/kotor-heads/dump` (`weightsfile`).
- **The skin's motion.** The reader posed the skeleton at every 1/30 s of each clip, skinned the 554 vertices with linear blend skinning, and measured each vertex's move in `head_g`'s own frame. A move in that frame leaves out the turn of the neck and the head. Position keys were added to each bone's rest, and rotation keys replaced the rest rotation, as kjk does (`crates/asset_odyssey/src/anim.rs:166-186`).
- **The LIP files.** The reader opened all 18,206 LIP files in KOTOR 1's `lips` folder.
- **The original game.** The Odyssey reconstruction of `swkotor.exe` 1.03 (https://github.com/TeamGizka/Odyssey, commit 7ac4b01) was read for lip sync. It was only read.
- **kjk's code** on `remaster/main` (worktree `.claude/worktrees/remaster-main`, commit 8f792d59d) and on the designer branch `character-customisation` (worktree `.claude/worktrees/head-paint`, commit d406513f4). It is cited as `file:line`.
- **Outside sources** are papers and vendor documents, cited by URL. A research helper checked each one on the web.

The game was not launched, nothing was built, and no code was changed.

## Terms used in this note

- A **bone** is one of the 16 nodes the face skin follows. They are `necklwr_g`, `neck_g`, `head_g` and 13 face bones. The face bones are the upper lip `f_um_g`, the mouth corners `f_lmc_g` and `f_rmc_g`, the jaw `f_jaw_g`, the lower lip halves `f_llm_g` and `f_rlm_g`, the tongue tip `f_tonguetip_g`, the brows `f_mdbrw_g`, `f_lbrw_g` and `f_rbrw_g`, the bones under the eyes `f_llweye_g` and `f_rlweye_g`, and the cheeks `f_lns_g` and `f_rns_g`.
- The **lid nodes** are `eyellid` and `eyerlid`. In KOTOR they are rigid lid meshes, not skin bones. The clips turn them about their own pivot to blink.
- A **skin weight** says how much a vertex follows a bone. A weight of 1.0 means the vertex moves fully with that bone.
- A **dominant bone** of a vertex is the bone that holds its largest weight.
- A **clip** is one named animation. **Her own clips** are the five that `p_bastilah` carries itself. **Shared clips** are the clips she gets from `s_female03` and the supermodels below it.
- A **shape** is one of the 16 mouth positions a LIP file names, from 0 to 15. Shape 0 is the mouth at rest and shape 11 is "B M P", where the lips close.
- The **lip gap** is the height between the lowest point of the upper lip and the highest point of the lower lip at the middle of the mouth. A negative gap means the lips meet and overlap.
- A **corrective shape** is a stored move of some vertices that is added on top of skinning, by an amount computed from the bones' pose each frame.
- A **hero head** is the new photorealistic Bastila head.

## How Bastila's face bones move

### Which clips reach her head

Her head names `p_bastilabb` as its supermodel, and the body names `s_female03`. Her head carries five clips of its own, which win over the shared ones. They are `talk` (0.5 s), `pause1` (10.0 s), `tlknorm` (16.667 s), `listen` (16.667 s) and `pause2` (16.667 s). The four long clips key 20 nodes each. They are the 13 face bones, the four eye and lid meshes, `neck_g`, `head_g` and one more. Her `talk` keys 9 nodes. They are the 7 mouth bones, `talkdummy` (one rotation key) and the lower teeth `teethl` (position keys, all zero).

Every other face clip she plays comes from `s_female03`. Among them are `tlklaugh`, `tlksad`, `tlkplead`, `tlkforce`, `pause3`, `flirt`, `good`, `hturnl`, `hturnr`, `die` and `dead`. Her body carries no clips.

No clip keys a position on her lids or her eyeballs. The clips only turn them.

### How far each bone moves

The table gives the largest move of each bone over a clip. The first number is the position offset in millimetres. The second is the turn away from the bone's rest, in degrees. Left and right are given together when they are close.

| Bone | `talk` (hers) | `tlknorm` (hers) | `listen` (hers) | `pause1` (hers) | `pause2` (hers) | `tlklaugh` (shared) | `tlksad` (shared) | `die` (shared) |
|---|---|---|---|---|---|---|---|---|
| Upper lip | 2.4 mm, 21.5° | 1.1 mm | 1.1 mm | none | 2.5 mm, 3° | 3.1 mm | 0.3 mm | 4.2 mm, 9.7° |
| Mouth corners | 8.3 to 8.5 mm, 16 to 18° | 0.7 mm, 2° | 5.0 mm, 6.9° | none | 4.8 to 5.2 mm, 13° | 7.5 mm, 5° | 3.2 to 3.7 mm, 16 to 19° | 5.6 to 6.0 mm, 23 to 26° |
| Jaw | 1.8 mm, 14.1° | 3.7° | 3.6° | 2.2° | 2.2° | 9.5° | 5.6° | 2.1 mm, 12.0° |
| Lower lip halves | 9.5 to 10.6 mm, 35 to 36° | none | 1.4 mm, 6.9° | none | 3.3 mm, 11° | 7.0 mm, 21° | 2.3 mm, 17.9° | 9.4 to 11.7 mm, 27° |
| Tongue tip | 5.4 mm, 20° | none | none | none | none | none | none | none |
| Side brows | none | 11.9 to 16.7 mm, 17° | 14 mm, 23 to 29° | 38 to 42° | 9.5 to 14.7 mm, 31 to 32° | 24 to 25 mm, 49 to 58° | 26 mm, 58° | 14 to 16 mm, 15 to 16° |
| Middle brow | none | 1.3 mm | 0.3 mm | none | none | 13.1 mm | 9.7 mm | 12.7 mm |
| Under the eyes | none | 6.4 mm | 0.3 mm | none | none | 10.6 mm | 2.2 to 2.6 mm | 13.2 mm |
| Cheeks | none | none | 6.4 mm, 11° | none | none | none | 4.2 mm, 11° | 6.9 mm |
| Eyeballs | none | 11.7° | 15.2° | 18.9° | 25.7° | 13.8° | 22.6° | 32.1° |
| Lids | none | 14.0° | 30.3° | 31.9° | 31.3° | 28.6° | 4.7° | 12.8° |

Three things stand out.

- Her own clips move the mouth very little outside `talk`. In `pause1` the mouth bones do not move at all, and in `tlknorm` the corners move by 0.7 mm. The shared expression clips (`tlklaugh`, `tlksad`, `tlkplead`, `die`) are the ones that pull the corners, the lower lip and the brows hard.
- Her own clips hold the brows turned the whole time. In `pause1` the side brows never turn less than 14° from their rest, and they reach 38 to 42°. In `tlknorm` they never turn less than 5.6 to 8.5°. The face the player sees in a conversation is therefore never the rest pose. The hero head's brows must look right turned by 6 to 14°, not only at rest.
- The cheek bones move only in `listen`, `tlksad`, `tlkplead` and the death clips. They never move in her `talk`, `tlknorm`, `pause1` or `pause2`.

### How far the skin moves

The table gives the largest move of any vertex, grouped by the vertex's dominant bone. It is measured in `head_g`'s frame on her own 554 vertices.

| Skin dominated by | `talk` (hers) | `listen` (hers) | `pause2` (hers) | `tlklaugh` (shared) | `die` (shared) |
|---|---|---|---|---|---|
| The jaw (chin and lower face) | 26.4 mm | 6.7 mm | 4.2 mm | 17.8 mm | 12.0 mm |
| The lower lip halves | 20.2 to 21.7 mm | 5.4 to 6.1 mm | 3.4 to 3.7 mm | 16.6 to 19.1 mm | 10.8 to 12.2 mm |
| The mouth corners | 12.8 to 13.4 mm | 5.3 mm | 5.1 to 5.5 mm | 8.1 to 8.6 mm | 7.0 to 9.0 mm |
| The upper lip | 5.4 mm | 1.8 mm | 2.5 mm | 3.8 mm | 5.1 mm |
| The side brows | none | 10.2 to 10.4 mm | 9.2 to 10.6 mm | 13.2 to 17.4 mm | 9.9 to 10.2 mm |
| The cheeks | none | 2.1 to 2.2 mm | none | none | 3.5 mm |
| `head_g` (vertices with some face weight) | 7.0 mm | 10.3 mm | 10.8 mm | 15.5 mm | 10.5 mm |

The lower face moves the most, in `talk`. The chin moves by up to 26 mm and the lower lip by up to 22 mm. These are the places where a dense mesh will show every step in its weights.

### Her `talk` clip, shape by shape

Her `talk` clip has 16 keys on every mouth track, one every 1/30 s from 0 to 0.5 s. The table shows what each key does on her own skin.

| Key | Lip gap | Jaw turn | Lower lip turn | Corner moves inward | What it looks like |
|---|---|---|---|---|---|
| 0 | −1.1 mm | 0.3° | 0° | 0 mm | Lips meet. This is shape 0, rest. |
| 3 | 13.7 mm | 12.1° | 14.3° | 0.2 mm | Wide open (AA AE AH). |
| 4 | 11.7 mm | 10.2° | 20.8° | 4.3 mm | Open and rounded (OW OY). |
| 5 | 5.7 mm | 6.3° | 29.3° | 6.7 mm | Puckered (UH UW W). |
| 8 | 2.0 mm | 0.3° | 27.2° | 0.1 mm | Lower lip turned in under the upper lip (F V). |
| 11 | −3.3 mm | 2.2° | 19.4° | 0 mm | Lips pressed shut (B M P). |
| 14 | 16.3 mm | 14.1° | 14.3° | 0.2 mm | The widest opening (AW AY). |
| 15 | 11.5 mm | 8.9° | 18.5° | 0 mm | Open (AO). |

The keys match the shape names that kjk gives in `crates/fmt_odyssey/src/lip.rs:4-7`. Key 0 and key 11 are the only closed keys, and key 8 is the only one that tucks the lower lip. So key *s* holds shape *s*.

Her own `talk` differs from the shared one in `s_female03`. Her jaw turns up to 14.1° and the shared one 11.4°. Her lower lip halves turn up to 36° and the shared ones 52.5°. Her corners turn up to 18° and the shared ones 13°.

### Her lids

- In `pause1` she blinks 5 times in 10 s. Each blink turns the lids by 31.9° for 0.13 s.
- In `listen` and `pause2` her lids are held lowered almost the whole time. They are turned by more than 5° for 95 to 98% of the clip, with a median of 9.5° in `listen` and 7.6° in `pause2`. Blinks reach 30.3° and 31.3°.
- In `tlknorm` the lids rest at about 6° (median 5.9°), and its blinks reach only 8 to 14°.
- The shared women's clips blink less far. `s_female03`'s `pause1` and `listen` blink to 17.2 to 17.9°, its `tlknorm` to 18.4 to 21.1°, and its `tlklaugh` to 28.6°. The men's `s_male02` blinks to 30 to 35°.
- Her lid nodes do not sit at the eyeball's centre. `eyellid` rests at (−32.7, 92.3, 82.2) mm in `head_g`'s frame, and the eyeball `eyela` at (−31.6, 86.9, 82.2) mm. The pivot is 5.4 mm in front of the eyeball's centre and 1.1 mm outward. The lids turn about the head's sideways axis, (1, 0, 0).

### How her skin is weighted

- Of her 554 skin vertices, 197 follow one bone, 329 follow two and 28 follow three. None follows four.
- The weights take 37 different values. The most common are 1.0 (197 times), 0.5 (146), 0.15 (73), 0.85 (55), 0.1 (45) and 0.9 (40). They look hand-painted in steps of 0.05.
- 301 vertices have `head_g` as their dominant bone. Next come the jaw (52), the right corner (34), the upper lip (34), the left corner (31) and the left lower lip half (21).
- 225 vertices take some weight from a mouth bone. Only 47 of them follow one bone fully. Issue 59 says that on a typical KOTOR head every point of a lip follows one bone fully. On Bastila the lips are softer than that. The lower lip halves never carry a vertex fully. Their weights are 0.1, 0.5 (16 vertices, at the middle where the two halves meet) and 0.9.
- Each bone's weights reach this far from the bone (median, then the largest):
  - the upper lip, 71 vertices, 13 and 29 mm, with weights from 0.1 to 1.0;
  - each mouth corner, 54 to 57 vertices, 16 and 32 mm, with weights from 0.1 to 1.0;
  - each lower lip half, 35 vertices, 14 and 21 mm;
  - each side brow, 22 to 23 vertices, 23 and 44 mm, with weights of at most 0.6;
  - the middle brow, 15 vertices, 18 and 30 mm, with weights of at most 0.4;
  - each bone under the eye, 31 to 39 vertices, 22 and 41 mm, with weights of at most 0.3;
  - each cheek, 18 vertices, all at 0.5.

### What this means for weighting a dense face

- **The lips must be split exactly at the slit.** At rest her lips overlap by 1.1 mm, and in "B M P" by 3.3 mm. A vertex of the upper lip that takes any weight from the lower lip halves or the jaw drops when the mouth opens by up to 26 mm. The two lips are a few millimetres apart in space and far apart along the skin. Every step that picks or smooths weights must measure along the skin, with the slit kept open.
- **The lower lip turns a lot.** Its halves turn by 36° in `talk` and by 27° in `die`. A dense lower lip that is fuller than KOTOR's travels further under the same turn. Issue 59 found that this makes the lips run into each other in "F V" (key 8), and that it opens "B M P" when the lip's edge stands behind the bones' pivot.
- **The mouth corners carry the widest soft area.** The corners move by 8.5 mm and turn by 18° in `talk`, and turn by 26° in `die`. Their weights fade from 1.0 to 0.1 over about 30 mm. On a dense mesh the fade must be smooth along the skin, or the cheek folds next to the corner (the "Smirk" and "Smile 2" faults of issue 59).
- **The brows move far with small weights.** The brow bones move by up to 26 mm and turn by up to 58° in the shared clips. Her brow weights are never above 0.6 and reach about 23 mm. A dense forehead must keep weights as small and as narrow, or the forehead slides. Issue 50 found exactly this on the designer's head ("our forehead followed each brow bone over a much wider patch").
- **The cheeks and the under-eye bones are weak.** Their weights are 0.5 and at most 0.3. They move in only a few clips.
- **The lids need their own answer.** Her rigid lids close at about 32° in her own clips, but the shared women's clips turn them by only 17 to 21°. Her own clips also hold them lowered by 6 to 9° for most of a conversation. A skin lid hung on the lid node must look right at all of these turns. See step 7 of the recommendation.
- **The face is never at rest in a conversation.** Her brows stay turned by 6 to 14° and her lids by 6 to 9°. The hero head must be judged in those poses, not only in its bind pose.

## How to weight a dense face to few bones

### Moving weights from a low-poly rig to a dense mesh

- **Closest point transfer.** Maya's Copy Skin Weights (https://help.autodesk.com/cloudhelp/2023/ENU/Maya-CharacterAnimation/files/GUID-23A76179-A77B-4595-823D-59EA028F0298.htm), Blender's Data Transfer modifier in "Nearest Face Interpolated" mode (https://docs.blender.org/manual/en/latest/modeling/modifiers/modify/data_transfer.html) and Houdini's Attribute Transfer (https://sidefx.com/docs/houdini/character/object_level/pipeline.html) all take each new vertex's weights from the closest point of the source mesh. They measure straight distance. At the lips this picks the wrong lip for some vertices.
- **Robust transfer by inpainting.** Abdrashitov, Raichstat, Monsen and Hill, "Robust Skin Weights Transfer via Weight Inpainting", SIGGRAPH Asia 2023 Technical Communications, Epic Games (https://doi.org/10.1145/3610543.3626180, project page https://www.dgp.toronto.edu/~rinat/projects/RobustSkinWeightsTransfer/). A new vertex keeps the closest point's weights only if that point is within 5% of the mesh's bounding-box diagonal and the two normals differ by at most 35°. The other vertices are filled by a smooth solve over the new mesh, with the trusted vertices held. The code is public under the MIT licence (https://github.com/rin-23/RobustSkinWeightsTransferCode). The normal test is what rejects a lower-lip vertex that found the upper lip, because the two lips face opposite ways at the slit.
- **Weights fitted to motion, not copied.** Instead of copying weights, one can choose each vertex's weights so that it moves like the matching point of the source head over many poses. The designer's calibration does this (see "What the designer's rig work gives a hero head"). The same idea appears in Le and Deng, "Smooth Skinning Decomposition with Rigid Bones", ACM TOG 31(6), 2012 (https://graphics.cs.uh.edu/ble/papers/2012sa-ssdr/index.html). EA's open-source Dem Bones (https://github.com/electronicarts/dem-bones, BSD-3) lists "solving skinning weights from shapes and skeleton poses" as a use, with the bones held fixed. James and Twigg, "Skinning Mesh Animations", ACM TOG 24(3), 2005 (https://www.ri.cmu.edu/publications/skinning-mesh-animations) solves bones too, so it fits our case less well.

### Smoothing weights along the skin

- **Heat weights.** Baran and Popović, "Automatic Rigging and Animation of 3D Characters" (Pinocchio), ACM TOG 26(3), 2007 (https://people.csail.mit.edu/ibaran/papers/2007-SIGGRAPH-Pinocchio.pdf). The weights spread like heat over the surface, so they do not jump across a gap, provided the two lips are not welded together.
- **Bounded biharmonic weights.** Jacobson, Baran, Popović and Sorkine, ACM TOG 30(4), 2011 (https://homes.cs.washington.edu/~jovan/papers/jacobson-2011-bbw.pdf). The weights minimise a smoothness energy and are held between 0 and 1 and summing to 1. The bounds prevent the small negative weights that the inpainting paper must clamp.
- **Geodesic voxel binding.** Dionne and de Lasa, SCA 2013 (https://diglib.eg.org/handle/10.2312/15001). It measures distance through a voxel grid and copes with broken meshes. A grid coarser than the lip gap bridges the lips, so it needs voxels finer than about 1 mm at the mouth.
- **The common rule.** Smoothing must follow the mesh's edges (a Laplacian over the skin), never a ball of straight distance. The lip slit must stay cut. The designer's solver ties neighbouring vertices by their edges for this reason (`crates/character_customisation/head/head_rig/src/calibrate/solve.rs:1-3`).

### Keeping four bones per vertex

Engines cap a vertex at four bones (Unity's import setting, https://docs.unity3d.com/ScriptReference/ModelImporterSkinWeights.html, and Unreal's EnforceMaxInfluences, https://dev.epicgames.com/documentation/unreal-engine/BlueprintAPI/Weights/EnforceMaxInfluences). KOTOR's files hold at most four, and Bastila uses at most three. Keeping the four largest weights and renormalising can break the smoothness where a fifth bone mattered, such as where a mouth corner meets a lower lip half and the cheek. A safer order is to prune, smooth along the skin again with at most four bones per vertex, and renormalise. Landreneau and Schaefer, "Poisson-Based Weight Reduction of Animated Meshes", Computer Graphics Forum 2010 (https://people.engr.tamu.edu/schaefer/research/weightreduction.pdf) re-solves the reduced weights against example poses, which is better still.

### Skinning methods that need no new bones

- **Dual quaternion skinning.** Kavan, Collins, Žára and O'Sullivan, I3D 2007 (https://users.cs.utah.edu/~ladislav/kavan07skinning/kavan07skinning.html) and ACM TOG 27(4), 2008 (https://users.cs.utah.edu/~ladislav/kavan08geometric/kavan08geometric.html). It removes the collapse that linear blending gives under a turn, with the same weights. It changes nothing for bones that only move. On Bastila the turns that matter are the jaw (14°), the lower lip (36°) and the brows (up to 58°).
- **Optimized centres of rotation.** Le and Hodgins, ACM TOG 35(4), 2016, Disney Research (https://la.disneyresearch.com/wp-content/uploads/Real-time-Skeletal-Skinning-with-Optimized-Centers-of-Rotation-Paper.pdf). Each vertex gets one centre of rotation computed once from the rest pose and the weights. It avoids both the collapse of linear blending and the bulge of dual quaternions.
- **Delta mush.** Mancewicz, Derksen, Rijpkema and Wilson, DigiPro 2014 (https://history.siggraph.org/?p=138877), and Le and Lewis, "Direct Delta Mush Skinning and Variants", ACM TOG 38(4), 2019 (https://www.ea.com/seed/news/siggraph2019-direct-delta-mush). The skinned result is smoothed and the rest detail is added back. The direct form is a per-frame formula with precomputed data. The helper confirmed the 2014 method only from Maya's documentation and abstracts.

### What shipped games with bone-only faces do

- Naughty Dog's Uncharted 2 face was "all joints", with 97 joints and 3 to 5 bones per vertex, according to its character pipeline slides (https://www.slideshare.net/naughty_dog/uncharted-2-character-pipeline). The slides also mention "fixer shapes" for combined poses. It is not clear whether those are on the face.
- A Naughty Dog artist wrote that Joel's face in The Last of Us is "all joints, no morph targets", and that "translation is more important to us than rotation" (https://www.zbrushcentral.com/t/the-last-of-us-character-sculpts-images-pg-8-pg-12/205751?page=8).
- Crytek's Ryse gave the main character's face about 260 joints and 230 corrective shapes. The corrective shapes were dropped a couple of metres from the camera (https://www.fxguide.com/?p=49486).
- Epic's Rig Logic white paper describes a state-of-the-art face rig as "around 800 joints and more than 200 controls … 1,000+ corrective expressions" (https://cdn2.unrealengine.com/rig-logic-whitepaper-v2-5c9f23f7e210.pdf). Its correctives are driven by combinations of controls, not by bone poses.

Every one of these faces has 6 to 50 times more bones than KOTOR's 13 face bones. A bone-only photoreal face is possible, but not with 13 bones. A KOTOR head hides this because its few large flat faces bend where nobody sees it (issue 59). A hero head on 13 bones will need either very careful weights and a forgiving skinning method, or corrective shapes, or both.

### Corrective shapes driven by the bones

The classic method is Pose Space Deformation. Lewis, Cordner and Fong, SIGGRAPH 2000 (https://www.scribblethink.org/Work/PSD/PSD.pdf). A sculpted fix is stored for each example pose, and the fixes are blended over the space of poses with radial basis functions. Unreal's Pose Driver node does the same in a game engine (https://dev.epicgames.com/documentation/unreal-engine/pose-driver-in-unreal-engine). It reads chosen bones' turns or moves, runs a radial basis solver, and drives morph targets. Maya's Pose Interpolator is the authoring version (https://help.autodesk.com/cloudhelp/ENU/MayaCRE-CharacterAnimation/files/GUID-00699C13-8CA1-450C-937D-57C7B3DFD8C6.htm).

This needs no new bones. The drivers are KOTOR's own bones, as the clips pose them. A mod or a KOTOR head is not affected, because the shapes live on the hero head only. This fits David's rule, which allows our own heads to have their own skin as long as they behave like KOTOR's under the same bone moves.

For Bastila the useful drivers are few.

- The jaw's turn (0 to 14° in `talk`) and the lower lip halves' turn (0 to 36°). A fix can keep the lower lip's volume, fill the chin's fold, and press the lips shut at shape 11.
- The mouth corners' move (up to 8.5 mm) and turn (up to 26°). A fix can shape the cheek fold beside the corner and keep the corner from opening unevenly.
- The brows' turn and move (up to 58° and 26 mm). A fix can add the forehead's lines and stop the skin from sliding.
- The lid node's turn (0 to 32°). A fix can close the skin lid along its real curve instead of a hinge, and fold the skin above it.

### What corrective shapes would need in kjk

- **The renderer can draw them.** Bevy 0.20, which kjk uses, supports morph targets on skinned meshes. A mesh may have up to 256 targets (`MAX_MORPH_WEIGHTS`, `bevy_mesh-0.20.1/src/morph.rs:15`). Where morph textures are used, all targets of one mesh share a budget of 2048 × 2048 = 4,194,304 floats, and each vertex of each target takes 9 floats (`morph.rs:12-22`, `morph.rs:171`). A 20,000-vertex head can therefore hold about 23 targets as one mesh. Splitting the face front (the mouth, the brows and the lids, perhaps 6,000 vertices) into its own mesh would allow about 77. kjk already has a render gate for morph weights (`crates/game/src/extract_gates.rs:30`, `crates/game/src/extract_gates.rs:394-395`), but no kjk content uses morph targets yet.
- **A driver system.** Each frame, after every system that poses the face has run, a system would read the face bones' local pose and write the head's morph weights. The writers it must run after are the body clips on the face (`crates/game/src/face.rs:89-118`), the lip pose (`crates/game/src/dialogue_view.rs:1745-1755` on `remaster/main`) and the designer's expressions (`game::expressions`, issue 50). The rig contract already warns that these systems need a fixed order. A first version can be simple ramps, one per driver, such as "jaw turn from 0 to 14° gives the jaw fix from 0 to 1". A radial basis solver is only needed for combined poses.
- **A precedent.** The designer's lash band is already rebuilt on the CPU every frame from the lid bones' turn (memory note `eyelids-kjk.md`, commit 7d850309). A pose-driven fix is the same kind of system, done on the GPU.
- **A way to load a skinned hero head.** On `remaster/main` the model replacement refuses skinned meshes. `crates/game/src/replacement.rs:488-492` rejects a replacement whose template mesh is skinned, dangly or referenced. The designer branch already draws a non-KOTOR skinned head on a KOTOR head's bones (`crates/game/src/our_head.rs:1-11`). A hero head can take that path, or the replacement can learn to read glTF skins (`JOINTS_0`, `WEIGHTS_0`) and morph targets.
- **The original game gets none of it.** The fixes are a kjk feature. The head still plays every KOTOR clip without them, only less well.

## What the designer's rig work gives a hero head

The designer rigs a 4,750-vertex MakeHuman head to KOTOR's face bones (`crates/character_customisation/head/head_live/src/rig.rs`, `crates/character_customisation/head/head_rig`). Its shipped kit names `p_bastilah` as its head (`data/head/kit.json`).

### What can be reused as it is

- **The weights solver, as a method and as code.** The calibration chooses each vertex's weights so that the vertex moves like KOTOR's matched point over the lip sync shapes and 6 frames of each expression clip (`crates/character_customisation/head/head_rig/src/bin/calibrate.rs:1-8`). A term ties the weights of vertices joined by an edge, so the skin does not crease. The weights cannot go negative and are pulled to sum to 1 (`calibrate/solve.rs:1-7`). The matching keeps the lips apart. A vertex on the upper lip's side only matches triangles of KOTOR's upper lip (`calibrate/kotor.rs:1-3`). This is the method a hero head needs. It is better than copying weights, because it learns from how her head moves rather than from where its 554 vertices happen to be. It needs an adapter, because it reads viewer 2's data files (`calibrate/data.rs:1-2`) and its regions are set on the MakeHuman base (`calibrate/regions.rs:1-2`).
- **The lid hinge, as a method.** `head_eyes::lid_close` finds a hinge for the lid node and a weight per skin vertex, so that the clips' turn brings the upper lid's edge down onto the lower lid (`crates/character_customisation/head/head_eyes/src/lid_close.rs:1-9`). `head_live::skin_lids` hangs the upper lid's skin from `eyellid` and `eyerlid` (`head_live/src/skin_lids.rs:1-3`). This uses existing nodes, so it adds no bone. No clip keys the lid nodes' positions, so the hero head may place its lid pivot wherever its own hinge works.
- **The key scale.** `head_rig::bones::key_scale` scales KOTOR's clip offsets by the size of the head's bone layout against KOTOR's average (`head_rig/src/bones.rs:102-104`). The game applies it (`crates/game/src/our_head.rs:310`). A hero Bastila that keeps her own bone places has a key scale of 1 against her own clips.

### What cannot be reused directly

- **The regressor.** It places each bone as a fixed mix of MakeHuman vertices and refuses any other mesh (`head_rig/src/regressor.rs:30-36`). A hero head should keep Bastila's own bone places instead, because her own clips were made for them.
- **The weights rule.** `rig_weights_model.json` maps weights onto MakeHuman vertex numbers (`head_rig/src/weights.rs:16-17`). It cannot be read onto another mesh. It is also from 2026-11-20 and was never learned again after four rebuilds of the lips (issue 59).
- **`face_weights.json`.** The averaged weights of 44 KOTOR heads for the brows, the nostrils and the lower lids are also on MakeHuman vertices (issue 50).
- **The lid hinge's numbers.** The hinge is found on MakeHuman's rings and spokes round the eye (`head_eyes/data/lid_rings.txt`). It is tuned for a 34° turn (`head_eyes/src/lid.rs:32`). Bastila's own clips close at 31.9°, the shared women's clips at 17 to 21°, and her `tlknorm` holds about 6°.

### The lip lessons (issue 59)

- KOTOR's lips move as rigid panels on a typical head, and a dense rounded lip does not. On Bastila only 47 of the 225 mouth vertices follow one bone fully, so her lips are softer than typical, but still much coarser than a dense lip.
- Averaging KOTOR's weights over many heads blurs their sharp steps into a ramp, and the ramp creased the skin round the lips. This failed twice, on 2026-11-19 and on 2026-12-06. A hero Bastila has one target head, her own, so this does not arise. Copying her own weights by closest point does arise, and it fails at the slit for the same reason.
- The lower lip bones curl the lip about a point about 14 mm under the slit. If the lip's edge stands behind that point, "B M P" stays open. Holding the lower lip bones at least 1.5 mm behind the edge took the typical "B M P" gap from 0.82 mm to 0.10 mm on 57 heads. The fix is commit d1d15a24c on branch `mh-mouth-13` and nowhere else.
- The upper lip's curl overlapped the lower lip at rest, so the rig lifts it (`head_rig/src/lips.rs:1-5`). A hero head should be modelled with the lips just meeting instead.
- The inner surfaces of the lips and the mouth bag have nothing to learn from on KOTOR's heads, because KOTOR's mouths are dark holes. Their weights must be designed. Issue 59 found the inner lower lip following the jaw at 0.78 while the bag behind it followed at 0.00, which stood up as a pale sheet when the jaw opened.
- The expressions keep the middle lip bones from moving back by more than 1.5 mm, so the lips do not sink behind the rigid teeth (issue 50).
- Every fix that stayed in a test tool never reached the game. Every measurement must run in kjk with the game's own lip timing.

## The lip sync timing

### What kjk does

Both branches look up shape *s* at *s* ÷ 16 of the `talk` clip's length, then blend toward the next LIP key's shape. The code is the same line on both:

- `remaster/main`, `crates/game/src/dialogue_view.rs:1750`;
- `character-customisation`, `crates/game/src/dialogue_view.rs:1572`.

`lip::SHAPES` is 16 (`crates/fmt_odyssey/src/lip.rs:15`). `talk.length()` is the clip's length (`crates/game/src/scene.rs:1371-1373`), which is 0.5 s. The line has not changed since kjk's first public commit 4371229b4.

### What the data says

- All 18,206 LIP files of KOTOR 1 start with shape 0 and end with shape 0. Shape 0 is therefore the closed mouth at rest.
- Her `talk` clip has 16 keys, at *s* ÷ 30 s, which is *s* ÷ 15 of the length. Key 0 and key 11 are the only closed keys, and key 8 is the "F V" tuck. Key *s* holds shape *s*.

### What the original game does

The Odyssey reconstruction of `swkotor.exe` 1.03 (commit 7ac4b01) looks up shape *s* at (*s* + 1) ÷ 16 of the clip's length.

- `CSWCCreature::LipSync` turns each LIP key's shape into (shape + 1) × 0.0625 (`dev/game/clientcore/nwccreature.cpp:84` and `:5925-5926`). It also refuses a LIP file unless its first key is at 0 and its last at the line's length (`:5941-5944`).
- `CSWCAnimBaseHeadWield::SetAnimationVisemes` plays `talk` with these values on both the body and the head (`dev/game/clientcore/nwcanimbaseheadwield.cpp:218-236`).
- `OOAnimRun` multiplies each value by the clip's length to get a time in the clip (`dev/libsource/AURORA/auranim.cpp:193`). Between two LIP keys it blends the clip's pose at the two times (`auranim.cpp:2052-2071`), as kjk does.

### What each timing shows on Bastila

The table gives the lip gap on her own skin in her own `talk` clip, at the clip time each timing picks. The "key" columns say where that time falls between the clip's keys.

| Shape | Key the data gives | Gap | kjk (*s* ÷ 16) | Gap | Original ((*s* + 1) ÷ 16) | Gap |
|---|---|---|---|---|---|---|
| 0, rest | 0 | −1.1 mm | 0 | −1.1 mm | 0.94 | 3.4 mm |
| 8, F V | 8 | 2.0 mm | 7.5 | 3.3 mm | 8.44 | 4.0 mm |
| 11, B M P | 11 | −3.3 mm | 10.31 | 3.0 mm | 11.25 | −0.9 mm |
| 14, AW AY | 14 | 16.3 mm | 13.12 | 4.4 mm | 14.06 | 16.0 mm |
| 15, AO | 15 | 11.5 mm | 14.06 | 16.0 mm | 15 | 11.5 mm |

### Conclusion

The fault is real. kjk does not match the original game.

- kjk shows each shape about one key early. For shape *s* it shows key 15*s* ÷ 16, which is *s* ÷ 16 of a key before the right one. The error grows with the shape number. On Bastila, "B M P" stays 3.0 mm open, and "AW AY" opens 4.4 mm instead of 16.3 mm, because kjk shows mostly the key before each one.
- The original game is off too, but the other way. It shows key 15(*s* + 1) ÷ 16, which is (15 − *s*) ÷ 16 of a key after the right one. Its "B M P" closes (−0.9 mm), and its high shapes are almost exact. Its rest shape shows the lips 3.4 mm apart during a line, because it plays 94% of key 1. When the line ends, the clip blends out and the mouth closes.
- The rig contract's suggested fix, *s* ÷ 15, matches the data exactly. It does not match the original game. If kjk should look like the original, the formula is (*s* + 1) ÷ 16. If it should show each shape as the clip holds it, the formula is *s* ÷ 15. This choice is David's.
- Every "B M P" measurement of the designer's mouth work used a third timing, the clip's own keys (issue 59). Under kjk's current timing none of them measured what the game shows.

The fix was not made, as the brief asked.

## Recommended way to rig the hero head

1. **Keep her skeleton exactly.** Copy `p_bastilah`'s node tree, names, parents, rest places and rest turns. Keep the animation root at `neck_g` and the supermodel `p_bastilabb`. Her five own clips were made for these places, and the key scale is then 1. Move a bone only if the hero sculpt puts the feature it carries somewhere else, and then by the same amount as the feature. The lower lip bones are the exception, see step 4.

2. **Model the head to the rig's needs.** The lips should just meet at rest, with an open slit that goes all the way to the corners, so the two lips are separate along the skin. The mouth's inside should be a short dark pocket. Give the face its own mesh (the mouth, the brows and the lids), separate from the skull, so that it can carry corrective shapes within Bevy's budget. Keep the eyeballs as rigid meshes, as KOTOR does, and give the upper lid skin its own clean rings round the eye.

3. **Set the hard areas by hand first.** Paint three areas before any solve. The neck's lowest ring is 1.0 on `necklwr_g`. The skull, the ears and the back of the head are 1.0 on `head_g`. The upper lip is held away from the jaw and the lower lip bones, and the lower lip away from the upper lip bone, by a seam along the slit. The solver may not cross these.

4. **Check the lower lip bones against the lip's edge.** Place `f_llm_g` and `f_rlm_g` at least 1.5 mm behind the hero lower lip's front edge (the rule of commit d1d15a24c on `mh-mouth-13`). Without this, "B M P" stays open.

5. **Fit the weights to her motion.** Use the designer's weights solver with an adapter for the hero mesh. Match each hero vertex to her KOTOR skin, with the robust test of Abdrashitov and others (5% of the bounding-box diagonal, 35° between normals), and keep each lip on its own side. Take the data term from her own clips and the shared ones she plays. These are her `talk` keys 0 to 15, frames of her `tlknorm`, `listen`, `pause1` and `pause2`, and frames of the shared `tlklaugh`, `tlksad`, `tlkplead`, `tlkforce` and `die`. Use the edge-tied smoothness term along the skin. Vertices with no trusted match, such as the inner lips and the mouth pocket, are filled by the smooth solve. Their bones must be set by hand. The inner upper lip follows `f_um_g`, the inner lower lip follows the lower lip halves, and the pocket fades from those to `head_g` and `f_jaw_g`.

6. **Keep four bones per vertex well.** Prune to four, run a short smoothing pass along the skin within those four, and renormalise. Compare the result against the unpruned weights in the same poses.

7. **Make the lids close at her own angles.** Hang the upper lid's skin from `eyellid` and `eyerlid` with the designer's hinge method. Place the lid node's pivot where the hinge works, since no clip keys its position. Tune it so that the lid is shut at 31.9° (her own blinks) and holds her heavy-lidded look at 6 to 9° (her `listen`, `pause2` and `tlknorm`). The shared women's clips close only to 17 to 21°. Either map the lid's turn to its closure with a curve that is closed from about 18° on, or scale the shared clips' lid turns as the designer already does (issue 50 notes that play does not do this yet). The curve is a corrective driven by the lid's turn, so it needs step 9's system. Before tuning, measure how much of her KOTOR eyeball her rigid lid covers from the front at 0, 7, 18 and 32°, and match those covers.

8. **Measure in kjk with the game's own timing.** Pose the hero head in all 16 `talk` shapes, in her four long clips and in the shared expression clips listed in step 5. Read the lip gap at shapes 0 and 11, the "F V" tuck at shape 8, folds round the corners and the brows, and the lid's cover. Compare each one with her KOTOR head in the same pose. Decide the lip timing (the previous section) before these measurements, or they will measure a pose the game does not show.

9. **Add corrective shapes only where the measurements show a fault.** Start with the jaw and lower lip (volume, chin fold, "B M P" press), the mouth corners (the cheek fold), the brows (forehead lines and slide) and the lids (the closing curve). Drive each one with a simple ramp on one bone's turn or move. This needs a kjk system that writes the morph weights each frame after the face clips, the lip pose and the expressions, and a way to load a skinned hero head (the designer's `our_head` path, or glTF skins in the replacement). It adds no bone.

10. **Try a better skinning method before adding many fixes.** Optimized centres of rotation, or dual quaternions for the jaw and the lower lip, may remove some faults with no extra data. Compare them on the step 8 poses.

## Open questions for David

1. Which lip timing kjk should use: the original game's (*s* + 1) ÷ 16, or the clip's own keys at *s* ÷ 15.
2. Whether the hero head may carry corrective shapes. They add no bone and leave mods and KOTOR's heads alone, but they are a feature only the hero head has.
3. Whether the shared women's clips should have their lid turns scaled for Bastila, or whether her lid should close fully from about 18°.
4. Whether the hero head may move her face bones' rest places when the sculpt moves a feature, or must keep them exactly.
