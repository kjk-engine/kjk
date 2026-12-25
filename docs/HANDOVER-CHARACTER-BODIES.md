# Handover for the character bodies

This page is for the agent that takes over the bodies of the new characters. It was written on 22 December 2026. A second agent works on the heads and the faces at the same time. This page calls the two of them the body agent and the face agent.

Read these documents first.

- `docs/HERO-CHARACTERS-PLAN.md` holds the goal, the decisions and the file formats.
- `docs/CHARACTER-CREATION-CHECKLIST.md` lists the known pitfalls. An entry is ticked only after it was checked in code, in geometry or in pictures.
- `docs/CHARACTER-SYSTEM-PLAN.md` holds the hard rules and the budgets.
- `tools/mpfb_mannequin/body_shape/README.md` describes how the body sliders are made and checked.
- `docs/CLOTHES.md` and `tools/hero_human/fitting/README.md` describe clothes.
- `docs/EQUIPMENT-PLAN.md` describes how the outfits, the armor and the weapons of KOTOR will be remade.

## The goal of the owner

The owner wants a character system that looks at least as good as MetaHuman and is ready to use in the engine. These are the wishes that concern the bodies.

- The bodies are anatomically correct and look very realistic.
- They work with all animations of KOTOR, KOTOR II, Jedi Academy and Unreal Engine.
- No part passes through another part, and no limb twists in an unnatural way.
- Every body slider works well. A user can change the size of single parts of the body, and the body still looks good while it moves.
- Clothes, armor and equipment fit every body. They must not look glued on, and capes and robes must move well.
- The result is a finished product and not a technical demonstration.

The owner rated both characters 4 out of 10 on 21 December 2026, before most of the present work.

## Who works on what

| Part | Agent |
|---|---|
| Shape of the body, hands and feet, body sliders | Body |
| Skeleton, skin weights, twist bones, corrections for poses | Body |
| Body skin pictures, nails, underwear | Body |
| Swinging chest and buttocks | Body |
| Clothes, the fitter, equipment | Body |
| Head, face, teeth, eyes, expressions, face sliders | Face |
| Hair and beards | Face |
| Skin of the head, and the join of the skin at the neck | Face |
| The character creator in Studio | Both. Tell the other agent before a large change. |

These are the files of each part.

| Body agent | Face agent |
|---|---|
| `tools/mpfb_mannequin/` | `tools/hero_human/`, except the entries on the left |
| `tools/hero_human/fitting/`, `body_models.py`, `textures/body_skin.py` | `crates/game/src/face_rig/`, `crates/game/src/skin_slopes.rs` |
| `crates/character_gen/` | `crates/game_render/src/skin.wesl`, `odyssey_eye.wesl`, `odyssey_hair.wesl` |
| `crates/asset_ja/src/rig.rs` | `crates/kjk_studio/src/creator/skin.rs`, `hair.rs`, `look.rs` |
| `crates/kjk_studio/src/creator/clothes.rs`, `closet.rs`, `check.rs`, `follow.rs`, `swing.rs` | |

`odyssey_skin.wesl`, `material_maps.rs` and `tools/hero_human/common.py` and `stage.py` serve both parts. Make small changes there, and tell the other agent.

## Agreements between the head and the body

The head is a model of its own on the body's `headhook`. A change of one of these things breaks the join, so the two agents must agree on it first.

- **The neck ring.** The body ends in a ring of 44 points. The lowest ring of the head lies exactly on it, for every body slider. The file `hero/body_ring_<gender>.npz` holds how the ring moves. `body_shape/sliders.py` writes this file.
- **The order of the points.** The body has 18,439 points and 36,874 triangles in its large model. The clothes, the hide lists, the equipment slots and the neck all use these numbers. Moving points is fine. Adding, removing or reordering points means that all of those files must be made again.
- **The colour of the skin.** `SKIN_TONE` in `crates/kjk_studio/src/creator/look.rs` must equal `skin_tone` in `tools/hero_human/stage.py`. It is `1.0 0.98 0.965` today. The colour of the body at the neck comes from `TONE` in `textures/body_skin.py`. `neck_band.py` blends the head into the pictures of the body, so the head must be built again after the body pictures change.
- **Names.** The woman is `mpfbf` with the body `p_bastilaba` and the head `p_bastilah`. The man is `mpfbm` with the body `p_carthba` and the head `p_carthh`. All bone names of KOTOR stay as they are.
- **Bones per point.** A point follows at most 4 bones, and a mesh follows at most 16.

When a new version of the bodies is ready, tell the face agent the folder of the new mod. The face agent then builds the heads and the neck again.

## Where everything is

The code is on the branch `feat/character-system-slice1-2`. The data is not in the repository. Git ignores the folder `tools/mpfb_mannequin/work_mpfb`, because it holds files that were made from the games' own files, and models that others own. The data exists only on the owner's computer, in the main checkout. Below, `$M` stands for that folder in the main checkout.

| Folder in `$M` | Content |
|---|---|
| `mhr_body_killtest/v2` | The shapes of both bodies, their weights, the underwear and the 4K skin pictures. The exporter reads this folder. |
| `mhr_v122` | The original body model that everything is based on. |
| `h4_body` | The body sliders, their logs and test pictures. `h4_body/mod2` is the newest mod with both bodies. The head tools read it. |
| `mod_mhr_character` | The mod that Studio opens for the owner. It holds older slider banks. |
| `checkpoints/2026-12-21-character-bodies` | A safety copy of both bodies. Never change it. Its `README.md` tells how to go back to it. |
| `agent_kit` | Scripts that build a test mod and take pictures. |
| `hero/outfits`, `hero/h12` | Fitted test clothes and the newest clothes files. |
| `equipment_study` | The study for the equipment of KOTOR. |
| `head_sources/venv` | The Python for all tools. |
| `hero`, `hero_eval` | The work of the face agent. |

## How to start

Use a checkout of your own. The face agent works in the main checkout, and two agents must not change the same files there.

1. Make a worktree with a new branch, for example `git worktree add ../kjk-body -b feat/character-body origin/feat/character-system-slice1-2`.
2. The tools look for their data in `tools/mpfb_mannequin/work_mpfb` of their own checkout. Copy these parts of `$M` to the same places in the new worktree. Together they need about 14 GB.
   - `mhr_body_killtest/v2`, `mhr_v122`, `mannequin_build_tmp` and `mod_mhr_character`. The exporter reads them.
   - `agent_kit` and `head_sources/cache`.
   - `h4_body/mod2` and all `.npz` files that lie directly in `h4_body`.
   - `hero/body_ring_female.npz` and `hero/body_ring_male.npz`.
   - `hero/outfits` and `hero/h12` for the work on clothes. They need about 9 GB more.

   Make real copies and not links, because some tools write over their files.
3. Run the tools with the Python in `$M/head_sources/venv/Scripts/python.exe`, and set `PYTHONUTF8=1`.
4. Never write into the folders of the main checkout. The face agent reads them many times a day.

These settings change where the tools read and write.

| Setting | Meaning |
|---|---|
| `MPFB_WORK_DIR` | The data folder of all tools. |
| `BODY_SHAPE_OUT` | The folder for the results of the slider tools. |
| `MHR_MOD_OUT` | The folder for the mod that the exporter writes. |
| `MHR_BANK_VERSION=2` | Writes the new slider bank. Use it always. |

### Build the bodies

Run these commands in the folder `work_mpfb` of your worktree.

```
python agent_kit/stage.py <mod folder> female --exporter ../export_mhr_to_kjk_studio.py
python agent_kit/stage.py <mod folder> male --exporter ../export_mhr_to_kjk_studio.py
```

Always pass `--exporter`. Without it the script uses an old copy that has no elbow repair. Export both bodies after a change of the female shape, because the male body uses it for its body type slider.

### Take pictures

Build Studio with `cargo studio-dev` first. Then run this command in the same folder.

```
python agent_kit/shoot3.py <mod folder> female <list> <folder for the pictures>
```

`shoot3.py` starts Studio without a window and takes a picture in about half a second. A list holds pairs of lines. The first line is the name of the picture. The second line is a repro line, such as this one.

```
KJK-REPRO/1 clip=run t=0.2/1.0 f=6 spd=0.10 play=0 | char=k1:p_bastilaba app=4 sex=f fit=supported uw=athletic | cam=t[0.00,0.00,0.92] d=4.2 y=-40 p=0 fov=24 | light=340 rig=portrait lod=high dbg=off
```

The owner sends faults as such lines from Studio. The man is `char=k1:p_carthba app=6 sex=m`. The first picture of a list needs up to 40 seconds after a change of a shader, so start each list with a picture that you throw away. `dbg=clay` shows the bare shape, and `dbg=final_normal` shows the direction of the surface.

Look at every change from the front, the side, the back and three quarters, at rest and in motion. The owner asked that nobody calls a visible fault repaired before looking at a picture.

### Rules for this computer

Several agents share the computer.

- Start Blender, `kjk`, `kjk-studio` and every Python script that uses the graphics card or more than 2 GB of memory through the job queue. The owner's global instructions describe it.
- Run cargo without `-j`, and never start the same build twice. Use `cargo studio-dev` to try a change.
- Only one Studio may take pictures at a time. Two heavy programs on the graphics card can reset its driver, which closes every Studio.
- Never write over a `.tpc` file in place. It can be a hard link to a file of another mod. Write a new file and swap it in.
- Never write into a mod while Studio takes pictures of it.
- Do not run `cargo fmt` on `kjk_studio`. Format single files with `rustfmt --edition 2024`.

## What is finished

- **Shape.** The owner approved the shape of both bodies on 21 December 2026. The lower back of the woman is the version of `sculpt_female_low_back.py`, which the owner picked from two.
- **Arms and hands.** The arm bones rest in the same directions as on the original bodies. The fingers have bones of their own, so the hands close around a weapon. Both were faults in 10 repro lines of the owner, and all 10 were repaired and checked.
- **Motion.** The crate `body_motion` corrects every pose of the new bodies, in Studio and in the game: feet, grips, arms, the second hand and hands on the floor. `docs/BODY-MOTION-PLAN.md` holds the limits, the measurements and what is open.
- **Extra bones.** Bones named `lhlp_…` and `rhlp_…` keep the shoulders, upper arms, elbows, forearms, wrists, fingers, hips, thighs, knees and shins in shape. No clip knows them. `crates/body_motion/src/drive.rs` places them in every frame, and `joint_skin.py` fits the skin to them, so both files must work the same way. A program that poses a new body without moving them breaks its skin. The two older elbow bones and the older knee bones are gone.
- **Weights of the clothes.** `cloth_skin.py` fits the underwear to the skin in some hundred poses of real clips. The skin that nobody sees lies up to 10 mm deeper, and the straps of the bra lie 3 mm higher on top of the shoulders.
- **Kneecaps.** `knee_cap.py` gives the woman a kneecap, in the shape and in the normal map. It runs inside `sculpt_female_low_back.py`, just before the briefs. The man already had a kneecap in his shape.
- **Briefs of the woman.** `female_briefs.py` makes them on the finished body, as the last part of `sculpt_female_low_back.py`. They are ordinary full briefs without a leg part. The numbers at the top of the file set the height of the waistband and of the leg openings. The bra is still the old one. `male_shorts.py` pulls the shorts of the man closer to the body. The skin is left out from 5 mm inside the edges, and the cloth is stiff only over the wide back piece. The fitted test outfits name the hidden triangles of the old shorts, so they must be fitted again on the new body.
- **Waist.** It no longer tears open in flips.
- **Sliders.** New sliders come from the statistics of scanned people. No triangle flips at the end of a slider or in 200 random bodies of each gender. Two sliders that fill the same place are corrected together. The joints move with the sliders.
- **Clothes.** Ten test outfits and two hats can be changed while Studio runs. They follow every slider. Studio hides the skin below them.
- **Soft movement.** The chest and the buttocks swing, and tight clothes make them swing less.
- **Light on bent skin.** The engine used to give wrong light wherever the skin follows several bones, because it turned the surface direction with the bones only. `skin_slopes.rs` and `skin.wesl` now compute the true direction. This helps elbows, knees, shoulders and the neck too.
- **Export.** `tools/hero_human/export_gltf.py` writes the whole character for Unreal Engine and Blender. Nobody has opened it in Unreal Engine yet.

## What is open

The most important things come first.

1. **Judge the bodies again.** Take pictures of both bodies from all sides, at rest and in about 20 clips, and compare them with real anatomy. Look at the shoulders with raised arms, the armpits, the knees, the groin, the hips in a deep crouch, the wrists, the hands and the feet. There is no record of a close look at the hands, the feet and the nails after the finger bones were added.
2. **Faults in motion.** The list of open clips is in `docs/BODY-MOTION-PLAN.md`. Most of them are arms that press into the fuller body for a moment, and fingers that go a little too deep into a grip. The hands on weapons are the most visible fault. Some touch a hilt with the back of the fingers, some hold air beside it, and the fingers stand apart where they should lie side by side. The engine has no morphs while the game runs, so a correction of the skin must be a bone.
3. **Skin of the body.** The pictures come from `textures/body_skin.py`. The skin of the face has much finer detail now, so the body looks plainer beside it. The body needs pores, fine lines, knuckles, nails, veins and believable colour differences at the same quality. `textures/skin_structure.py` shows how the face does it. It works on the graphics card and needs about 15 seconds.
4. **Bodies of the extreme sliders in motion.** The height slider of Studio's character creator only makes the head larger or smaller. `body_shape/sliders.py` describes height as a uniform scale of the whole character, and only the older code in `crates/kjk_studio/src/mpfb.rs` applies that scale. The fist of the heaviest man sinks up to 40 mm into the belly in the run. Hands, arms and thighs of wide bodies need room.
5. **Neck bones.** The exporter still needs a repair of the female neck bone. The male body model has no neck bone, so the collars of men stay with the chest when the neck turns. Agree on this with the face agent.
6. **Smaller models.** The bra shows gaps in the medium model. The underwear in the low model was not checked. In both, the bare skin must stay hidden when the character wears underwear.
7. **Clothes in fast poses.** Up to 0.45% of the covered skin and up to 1.64% of the underwear still come through in fast poses. Add a run with the left leg in front and a high kick to the poses of the fitter.
8. **The outfits of KOTOR.** The test clothes from MakeHuman will never be used in the game, so do not improve them. The next step is the pilot from `docs/EQUIPMENT-PLAN.md`, with a Jedi robe, a heavy armor and one set of clothes. It needs the new rule for stiff plates and the field for loose cloth first. Robes and capes must move with the cloth solver that the engine already has.
9. **Separate toes.** The feet have no toes of their own, so bare feet look like socks. The owner wants separate toes for bare feet. They need new points on the body, so this is a task of its own, and it starts only after the face agent and the equipment agent agreed to it.
10. **The mod of the owner.** `mod_mhr_character` should be replaced by the new bodies and heads when both agents are done.
11. **The game itself.** The new bodies stand, move and fight in the game. Outfits, sliders and soft movement must work there too.

The unticked entries of the checklist belong to this list as well. Many of them concern shoes, height, seats, paired animations and hands.

## Decisions that must stay

- The change of the female chest that was called Stage B was rejected. It must not come back.
- Underwear stays on in all pictures.
- Clothes are never made by pushing the skin of the body outward.
- No files of the games, no parts of MetaHuman and no other Unreal Engine content may enter the repository. The repository is public.
- Photographs of real people are only for anatomy. Never build a likeness of a real person.
- The scripts that build the weapons of KOTOR stay outside of the repository until the owner decides about them.
- Tests that are added or changed in `crates/approved_tests` need the approval of the owner.
- Commit and push only when the owner asks for it.

## State of the tests

The last full run of `approved` had 270 passing and 10 failing tests. It was before the work on motion. The failing ones were `foot_planting`, `mod_precedence`, `kotor2_feats_in_kotor1`, `kotor2_powers_in_kotor1`, `firing_motion`, `saber_styles`, `sith_bleed`, `weather_in_scenes`, `script_room_clips` and `duel_rules`.

Three of them concern movement, and they were run again on 25 December 2026 with an installed KOTOR 1 that has no mods in its `Override` folder. `foot_planting` and `saber_styles` pass. In `saber_styles` the check of the stance set now switches the Advanced rules on first, because the stances of a style play only under those rules. `firing_motion` fails 4 of its 40 checks. All four pose the old bodies of KOTOR. A build of `main` at commit `a24884326`, from before the work on the new bodies, fails the same four checks, and its measured values are the same. The four are `raised_rifle_clears_face`, `each_gun_raised_on_carth`, `each_gun_raised_on_a_woman` and `each_gun_carried_on_carth`. The two checks in the middle now skip a gun whose model the installed game does not have. On `main` they stop at that gun.

`verify_mhr_studio_e2e.py` always reports success, because it reads the wrong field of Studio's answer. Do not trust it. One check in `verify_stage_c_physics.py`, called `pass_compressed_and_armored_zero`, failed before this work already.

Run these checks after every change of a body.

| Command | What it checks |
|---|---|
| `body_shape/checks.py female 200` | Every slider end, five stacks of sliders and 200 random bodies at rest |
| `body_shape/posed.py female <mod folder> 200` | The same bodies in 13 poses from the clips of the game |
| `body_shape/check_bank.py female <mod folder>` | The joints in the slider bank against the exported model |

Run them for `male` too.

## What the face agent does now

The face agent rebuilds the smile and the other expressions from scans of real faces, so that the cheeks, the eyes, the nose and the chin move together with the mouth. After that come glossy teeth, the new base faces of both genders, all skins of the library and the KOTOR characters. The file `tools/hero_human/muscles.py` is the beginning of this work. No other tool uses it yet.
