# Customizable Character Checklist (`kjk`)

Living steering and sanity-check list for the `kjk` customizable character system (sculpted Meta MHR v1.2.2 `LOD0`/`LOD1` foundation + clean KOTOR-named skeleton + `kjk-studio` + `odyssey_skin.wesl`).

> **Strict checkbox rule:** Only mark `[x]` when verified in code, geometry, or renders. Items marked `[ ]` with `*(In progress)*` or `*(Gate: Phase X)*` are tracked proactively before downstream assets lock.

## Core Contracts (Agreed Early)
- **Topology & LODs:** Meta MHR v1.2.2 (Apache 2.0) — `LOD0` (`73,639` verts / `147,274` tris, close-up / hero / normal-bake source) and `LOD1` (`18,439` verts / `36,874` tris, runtime) with exact neutral barycentric correspondence (`0.154 mm` median residual). Zero UE-EULA assets.
- **Units & Axes:** Authoring/glTF interchange in **metres, Y-up, `+Z`-forward** (MHR `.npz` is `cm, Y-up, +Z-forward` → scale `×0.01`); Blender/Odyssey `.mdl` export converts explicitly to **metres, Z-up, `-Y`-forward** at the single exporter boundary.
- **Engine Skinning Limits:** Bevy/glTF `JOINTS_0`/`WEIGHTS_0` = **4 influences/vertex** (`LOD1` already `max 4`; `LOD0` pruned to `<= 4` via 33-pose exact active-set QP with `0.0051 mm` M / `0.0046 mm` F mean error). Runtime uses **LBS** (`bevy_pbr::render::skinning::skin_model`). Odyssey `.mdl` SKIN chunks cap at **16 unique bones/partition** (`--auto-split-skin`).
- **Canonical Lock Status (2026-12-20):**
  - Male clay `LOD0`/`LOD1` (posed & A-pose bind): **LOCKED** (SHA-256 recorded in gitignored `v2/canonical_lock.json`, Astra visual gate **PASS WITH NOTES**, `0` local winding flips).
  - Female clay `LOD0`/`LOD1` (posed & A-pose bind + `chest_supported` / `chest_compressed` morph deltas): **LOCKED** (SHA-256 recorded in gitignored `v2/canonical_lock.json`, Astra visual gate **PASS**).
  - Shared KOTOR+32-twist rig (`86` bones), smooth 55 mm cervical-seam weights, canonical neck cut loop, 39-bit hide zones, and 9-pose (`P1`–`P8` + `P4b_lunge`) Cycles OPTIX gallery: **LOCKED** (SHA-256 recorded in `v2/canonical_lock.json`, Astra v2 visual sign-off **PASS WITH NOTES**).
  - Default fitted athletic underwear (`LOD0`/`LOD1`, Male boxer-briefs + Female sports bra on locked `Supported` chest & boyshort-briefs + 2K twill knit PBR + 5 swatches): **LOCKED** (SHA-256 recorded in `v2/canonical_lock.json`, Astra v1 visual sign-off **PASS WITH NOTES**).
  - 4K `LOD0 → MHR` Skin PBR maps (Candidate A Clean Athletic Fine-Pore v3: `albedo_4k`, `normal_4k`, `roughness_4k`, `ao_cavity_4k`, `sss_4k`, `nail_coat_4k` for Male & Female; neck `ΔE = 0.149 M / 0.101 F`): **LOCKED** (SHA-256 recorded in `v2/canonical_lock.json`, Astra v3 visual sign-off **PASS WITH NOTES**).
  - Live `kjk-studio` MHR v1.2.2 mod export (`tools/mpfb_mannequin/work_mpfb/mod_mhr_character/` + zero-Blender `export_mhr_to_kjk_studio.py` + instant `mhr_instant_mode` sliders/swatches/underwear/chest-fit/skin-shader in `kjk-studio.exe`): **VERIFIED & SIGNED OFF** (Astra v3 live Studio sign-off **PASS WITH NOTES** across all 18 captures; release benchmarks `0.034–0.053 ms` single slider, `0.621–0.675 ms` all 38–41 sliders active, `0.000–0.002 ms` underwear toggle, `1.61 s` Studio boot, `0` Blender spawns).
  - Male Torso v3 Spec-Driven Anatomy, Lossless 4K Bake, Phase 2a Live `k_D`/`k_F` Build Masks & Exact Morphed Normals (`anatomy_spec_male.json`, `clean_male_torso_geometry.py`, `bake_torso_anatomy.py`, `v2/male_torso_v3_bind.npz`, `v2/skin_4k/male_v3/`, `crates/game/src/material_maps.rs`, `crates/game_render/src/{odyssey.wesl,skin_once.rs,shadow_tiles.rs}`, `crates/kjk_studio/src/mpfb.rs`): **LOCKED** (Astra Gate G8 Pass 4 **UNCONDITIONAL PASS**: Lower-pec `4/5`, Nipples `4/5`, Umbilicus `5/5`, Cleanliness `4/5`, Build-spectrum `4/5`; G1 mirror `0.94 mm`, G2 shader-exact decode `0.317° p95`, G4 crisp `56.4/13.7/38.7 px`, G5 max fold shear `1.06 mm <= 1.50 mm` & max aniso `1.231 <= 1.25`, Heroic/Ripped lower-pec `RGB <= 24` reduced `79% -> 1.24% / 0.07%`, Gender cross-morph waistband reduced `7.03 px -> 1.13 px`, `0.00000 mm` delta outside front torso).
  - Female Torso v3 Spec-Driven Anatomy, Lossless 4K Bake, Phase 2a Live `k_D`/`k_F` (`cupsize`/`chest_fit`) & Exact Morphed Normals (`anatomy_spec_female.json`, `clean_female_torso_geometry.py`, `bake_torso_anatomy.py --gender female`, `v2/female_torso_v3_bind.npz`, `v2/skin_4k/female_v3/`, `p_bastilaba01.tpc`): **LOCKED (Live Studio)** (Astra Gate G8 Pass 2 **PASS WITH NOTES (`23/25`)**: Midsection/inframammary `5/5`, Abdominal realism `5/5`, Umbilicus `5/5`, Build-spectrum `4/5`, Garment fit `4/5`; G2 decode `0.323° p95`, G4 `75.1/16.6/35.4 px`, G6 `0` changed outside-torso px, `0 / 320` LOD1 & `0 / 1,181` LOD0 nonzero chest-morph verts moved, watch-point clearance restored to exact baseline `+0.05261 mm` (`0/24` negative), `0.0000` crushed `RGB <= 16` pixels across all builds, Gender cross-morph briefs `2.17 px` / bra underbust `2.97 px`; carry-forward note: fix 7 LOD0 upper-strap vertices `<= 0.144 mm` before any direct LOD0 release).
  - Female Posterior A3 Natural Sweep Sculpt, Briefs Provenance Refit & Clean 4K Posterior Normal/AO Bake (`sculpt_female_posterior_a3.py`, `verify_female_posterior_a3.py`, `v2/female_posterior_a3_bind.npz`, `v2/underwear/female_mhr_underwear_a3.npz`, `v2/skin_4k/female_v3_a3/`): **LOCKED (Live Studio)** (Astra Pass 2 live-Studio sign-off **PASS WITH NOTES — Cleared to lock and push**: 90° Neutral & Heavy Full waistband silhouette **PASS**, 52° flank & Walk **PASS**, Briefs fit across neutral/morphs/poses **PASS**, Front Torso v3 regression **PASS**, Bare pressed contact + A3 Natural Sweep **PASS WITH NOTES** with faint non-blocking close-up upper-cleft onset note; `0` flips on LOD0 & LOD1 body + underwear, `0.000000 mm` move on front torso `z >= 15 mm` / bra `y >= 1180 mm` / locked chest verts, exact `+0.05261 mm` bra watch-point clearance, side waistband curvature reduced `9.72 -> 1.07 mm/10mm²` & slope `16.13 -> 6.95 mm/10mm`, `0` outside-posterior pixels changed in 4K maps, stale Meshy wide-cleft normal bias stripped, matched `y=852..955..978 mm` $C^0$ contact split normals along UV-split midline cleft, `front_midsection_dark_le16 = 0.0`, `gender_cross` briefs `2.11 px` / bra `3.00 px`, `kjk_studio` 3/3 + `character_phase3` 10/10 passing).
  - **Stage A — Female Neck Posture Correction & Head Skeleton Pivot Refit (`crates/odyssey_mdl/src/{sidecar.rs,unpack.rs,pack.rs}`, `fix_female_neck_posture.py`, `verify_stage_a_neck.py`, `v2/female_stage_a_bind.npz`):** **LOCKED (Live Studio)** (Astra Gate 1 sign-off **PASS WITH NOTES — Clear to lock Stage A**: Female `-24 mm` rigid skull shift + selective `override_transform = true` under `--preserve-skeleton` refitting `neck_g`, `hturn_g`, `head_g` on Female & Male with `0.00 mm` packed pivot error; resolves forward-arching `pause1` cervical deformity while preserving clean REST/PAUSE1/WALK continuity and straps).
  - **Stage B — Reverted to Canonical Stage A MHR Female Chest (`export_mhr_to_kjk_studio.py` defaults to `v2/female_stage_a_bind.npz`, `v2/underwear/female_mhr_underwear_stage_a.npz`, `v2/skin_4k/female_v3_a3/`):** **REVERTED TO STAGE A BASELINE** *(Procedural Stage B breast-sculpt experiments v5/v6/v7 did not meet visual bar; default Studio export restored to the pre-Stage-B locked MHR v1.2.2 female chest with Stage A neck posture/pivots, Female Posterior A3, Female Torso v3, and Stage C real-time breast & glute soft-body physics intact. Procedural Stage B remains opt-in only via `--stage-b`.)*
  - **Female lower back (`sculpt_female_low_back.py`, `v2/female_low_back_bind.npz`, `v2/underwear/female_mhr_underwear_low_back.npz`, `v2/skin_4k/female_v3_low_back/`):** **LIVE IN STUDIO, picked by the owner on 2026-12-21.** The lower back goes down from the bra with a gentle hollow, and the butt starts at the waistband. This step starts from the Stage A female body. The chest, the front, the bra, the arms and everything below the butt fold keep their Stage A positions. The exporter loads these three outputs together when all of them exist, and otherwise falls back to Stage A. Export both bodies after changing this shape, because the male body uses the female shape for its gender slider.
  - **Stage C — Real-Time 4-Oscillator Breast & Glute Soft-Body Physics (`crates/character_gen/src/{soft_body.rs,recipe.rs}`, `crates/kjk_studio/src/{mpfb.rs,character.rs,ui.rs}`, `mpfbf.kjkphys`, `mpfbm.kjkphys`, `verify_stage_c_physics.py`):** **LOCKED (Live Studio)** (Astra Gate 3 v2 sign-off **PASS WITH NOTES — 8/8 rubric criteria pass**: closed-form analytical 4-DOF oscillators (`BreastL/R`, `GluteL/R`) driven by live `torsoupr_g` & `pelvis_g` skinning-bone accelerations with neutral-gravity subtraction (`0.000 mm` double-sag at rest), root-pivot pendulum rotation + asymmetric ribcage/garment clamp, uninterrupted single-impulse Bare Natural `-13.71 mm` drop (`+16 px` down) → `+3.14 mm` rebound (`-2 px` up) → `-0.001 mm` settled (`0 px`), Supported Bra `87.52%` attenuation (`-1.71 mm`, `0` poke-through across all garment frames), Compressed & separate `armored=true` hard-disable (`0.000 mm`, `0` changed px > 8), live bone-driven `run` up to `7.20 mm` (`14.47 mm` stride peak) Female & `0.000 mm` breast / `4.26 mm` glutes Male, instant `0.000 mm` clip-cut & teleport reset, Style tab UI presets/sliders + `mpfb physics ...` CLI + `.char.toml` persistence).

---

## Chest and soft areas
- [x] Chest shape for each garment (natural, supported, flattened) *(Locked canonical natural female base + `chest_supported` & `chest_compressed` sparse CPU morph deltas in both posed & A-pose bind spaces, `0` isect/flips/e28 on LOD0 & LOD1, `0.0 mm` delta in neck seam band)*
- [x] A rule for layers that ask for different shapes *(Implemented in `crates/character_gen/src/recipe.rs`: `ChestFit { Natural = 0, Supported = 1, Compressed = 2 }` highest-rank precedence `Compressed > Supported > Natural`, `jiggle_scale` `1.0 / 0.35 / 0.0`, and `validate_chest_variant` tested in `character_phase3.rs`)*
- [x] Loose cloth spans gaps instead of sinking into them *(Use bridged/smooth proxy chest dome, as proven on earlier MPFB2 athletic bra)* *(`tools/hero_human/fitting` lifts loose cloth over the hollows of the body by up to 13.7 mm, and the jackets and the skirt were checked in Studio pictures.)*
- [x] Garment morphs for every chest size *(Six suits and the skirt set were checked at every slider end, and no skin came through the cloth.)*
- [x] Jiggle turned down under armor and tight clothing *(Stage C live soft-body physics in `crates/character_gen/src/soft_body.rs` & `crates/kjk_studio/src/mpfb.rs`: Bare Natural `1.0x`, Supported Sports Bra `87.52%` attenuated (`-1.71 mm` vs `-13.71 mm`, locked phase with `0` poke-through), Compressed & `armored=true` hard-disabled `0.000 mm` with immediate velocity clear; verified in `character_gen` unit tests & Astra Gate 3 v2)*
- [ ] Waist, belly, buttocks, thighs and calves under tight clothing
- [ ] A decision on the shape of female armor *(Decided direction: compressed/armored silhouette + covered-torso triangle culling; no exaggerated boob-plate)*

## Footwear and height
- [ ] Body raised by each shoe's heel height
- [ ] Ankle angle for each shoe
- [ ] Foot IK that knows each shoe's sole and heel
- [ ] Cameras and paired animations that allow for barefoot height *(Both canonical bodies grounded at `y_min = 0.00 mm` barefoot)*
- [ ] Sole stiffness for each shoe
- [ ] Wider stance for wide boots
- [x] Feet hidden inside shoes *(Requires anatomical body-zone triangle hide mask — build at start of Phase 4)* *(Three pairs of shoes leave out all skin of the feet, which was checked in the triangle counts and in Studio pictures.)*
- [ ] Footstep sounds for each type of footwear
- [ ] Heel height also applied to JA's simulation skeleton (`kjk` only)

## Body sliders
- [x] Every garment has every body morph *(Plan: barycentric `stockingBinder` + SDF refit on MHR topology)* *(Ten test outfits have a movement for each of the 104 female and 101 male slider channels. No skin came through the cloth at any slider end, on 7 heavy bodies or on 200 random bodies.)*
- [ ] Corrective morphs for extreme slider combinations
- [x] Slider ranges limited *(No triangle flips at any body slider end or in 200 random bodies per gender. The slider ends were compared with 20,000 bodies sampled from real shape statistics. All stay inside the samples except three per gender. The most weight, the most muscle and the body type change the shoulder width more than any sample does. Face sliders were not checked.)*
- [x] Loose clothing that hangs on large bodies instead of inflating *(The jacket and the shirts were looked at on 7 heavy bodies in Studio, and their size grows with the largest parts of the body without new folds.)*
- [ ] Bones that move with the morphs *(Important: MHR identity PCA moves joints via regressor; must carry joint offsets with body sliders)*
- [ ] Morphs on every LOD *(Exact `LOD0 → LOD1` barycentric transfer verified at `0.154 mm` median)*

## Proportions
- [ ] Walk speed scaled with leg length
- [ ] Hand IK for two-handed grips and door handles
- [ ] Arm offsets or IK for wide bodies
- [x] One rule for whether scale passes down to child bones *(Locked per Opus xhigh review: bone length = child translation offset only, unit scale `1.0` on all bind/animation joints, hand scale baked into finger offsets)*
- [ ] Sockets and holsters that follow scaled bones *(Ten equipment slots follow every slider and every pose in the geometry checks. The engine does not read them yet.)*

## Joints and skinning
- [x] Twist bones in forearms, upper arms and thighs *(Preserved 32 procedural twist joints in shared KOTOR-named `.glb` skeleton (`86` bones total) with canonicalized swing-twist driver; P2 70° forearm pronation preserves `97.9%` M / `97.6%` F area with `0` intersections/flips; P6 overhead swing isolated humerus slices `t40..t75` preserve `95.8%–99.1%` M / `94.9%–98.2%` F)*
- [ ] Correctives at elbows, knees, groin and armpits *(Carried-forward pose-space corrective list from Astra v2 sign-off: Male P6 overhead axilla compression & proximal `t25` deltoid volume; extreme P3/P7 hip, thigh, torso & posterior-knee compression; P4b trailing-foot placement)*
- [x] Shoulders tested with the arms raised *(Astra v2 visual sign-off **PASS WITH NOTES**: P1 `110°` overhead has `0` flips & `0` LOD0/LOD1 intersections on both genders; P6 overhead swing has clean neck continuity, `95–99%` humerus midshaft volume retention, `0` flips/isect on Female, and `0` LOD1 / `27` minor LOD0 axilla contacts on Male carried to later shoulder corrective)*
- [x] Linear or dual quaternion skinning chosen *(LBS in `bevy_pbr::render::skinning` — pair with twist bones + pose correctives)*
- [x] Garments have the same correctives as the body *(The corrections for stacked sliders are channels of the bank, and every garment has its own movement for each of them. The body has no corrections for poses yet.)*
- [x] Bones per vertex within the engine's limit *(Verified: `LOD1` has `0` verts > 4; `LOD0` pruned to `<= 4` via 33-pose exact active-set QP: `0.0051 mm` M / `0.0046 mm` F mean error across all `73,639` verts)*
- [x] Bones per skeleton within the engine's limit *(Native `.glb` = `86` KOTOR+twist bones `<= 256` Bevy limit; Track A `.mdl` = `18` core bones `<= 16`/chunk via `--auto-split-skin`; head = `16` bones)*
- [x] Joint pivots refitted to final sculpted landmarks *(Refitted all 127 MHR pivots via landmark-frame `α_j` encoding on locked bind meshes; every hinge `>= 16.5..79.9 mm` inside skin, L/R symmetrized, Male vs Female `l_uparm` distinct by `21.45 mm`)*
- [x] Fix `crates/asset_ja/src/rig.rs:862, 1120, 1771` collar gender heuristic and forced gun-reach shoulder shrug *(Implemented angle-based `COLLAR_ALIGN_MAX_RAD = 12°`, `Options::style: MoveStyle { Auto, Man, Woman }`, and `CollarLimits::MHR` (`25°`, `4 cm` rise cap); bit-identical on retail defaults, 14/14 `approved_tests --test rig` pass)*

## Stretching
- [ ] Textures checked at extreme slider values
- [x] Buttons, buckles and badges made as rigid parts *(The buckles and buttons of the dungarees and the soles of the shoes only move, turn and change their size as one piece. Their form changed by less than 0.2 mm on 67 bodies.)*
- [x] Normal maps checked on stretched shapes *(Static base meshes verified: `0` edges `> 2.8×` on all 4 meshes; Male Torso v3 verified across Soft/Heavy/Neutral/Lean/Heroic #14/Ripped Max/Gender cross-morph with runtime welded `Quat::from_rotation_arc` morphed normals in `crates/kjk_studio/src/mpfb.rs`, Phase 2a `k_D`/`k_F` build-spectrum masks in `odyssey.wesl`, max landmark aniso `1.231 <= 1.25`, max fold shear `1.06 mm <= 1.50 mm`, and Astra Gate G8 Pass 4 **PASS**)*
- [ ] Wrinkle maps at bent joints
- [ ] Texel density checked on large bodies
- [x] Preserve UV seams on export — fix `crates/character_gen/src/body.rs:143` position-only vertex dedup (`988` seam pairs) *(Fixed with `(vi, uv_i)` dedup, pre-cut welded normals over all MHR faces, exposed `weld_id`, regression-tested in `character_phase3.rs`)*

## Clipping and layers
- [x] Body regions hidden under garments *(Locked 64-bit anatomical hide mask with 39 active zones bits `0..38` across midline/L/R on LOD0 & BVH-transferred LOD1 in `v2/phase4_rig_zones.npz`)*
- [x] No holes at slits, sleeves and collars *(On all standing bodies, no triangle of the ten test outfits that was left out can be seen. In 13 poses at most two such triangles can be seen, below the jacket on a heavy body. The outfits were also looked at in Studio.)*
- [ ] Layer order holds in every pose *(It holds on every standing body. In fast poses up to 0.4 % of the places with two layers cross on the test suits, and up to 10.9 % on a stock KOTOR outfit, because a raised thigh passes through the loose flap in front of the legs.)*
- [ ] Tucked and untucked versions of shirts, trousers and sleeves
- [ ] No waist gap with the arms raised
- [ ] Collars and necklaces follow the neck
- [ ] Room on the back for capes, packs, sheaths and hair
- [ ] Shoulder armor clear of the head
- [x] Clipping checked on every LOD *(Replaced fake offset tracking in `crates/character_gen/src/equip.rs` with exact spatial-hash `BodySurfaceSdf` + centroid/edge-midpoint sampling + clearance-preserving smoothing; negative poke-through detection verified in `character_phase3.rs`)*
- [ ] Cut limbs not hollow under armor *(Cross-check with dismemberment caps in `kjk`)*

## Long clothing
- [x] Skirts that neither stretch nor split between the legs *(One knee-length skirt was looked at in 9 poses with runs, crouches and jumps, on the base body and on the heaviest body. It stays one piece over both thighs.)*
- [ ] Robes checked when sitting
- [ ] Robes checked when kicking and running
- [ ] Capes clear of legs, weapons and back items
- [ ] Coat slits that open
- [ ] Raised and lowered hood states

## Rigid armor
- [ ] Each plate follows one bone
- [ ] Plates overlap at joints
- [ ] Hip and thigh plates checked when sitting
- [ ] Armor sizes that do not stretch

## Hands
- [ ] Hand size matches each glove
- [ ] Grip offsets for thick gloves
- [ ] Rings hidden under gloves or placed on top of them
- [ ] First-person arms match the body
- [x] Neutral straight wrists (`0.0°` forearm-to-hand deviation on both bodies) *(Added for `kjk`: fixed MHR's raw `8.58°` and retail's `14–22°` wrist bend)*

## Heads and hair
- [x] Tucked or hidden hair under headwear *(Two hats were checked with eight hair styles. On 30 random heads per style at most 0.98 % of the hair comes through the hat.)*
- [ ] Ponytails that come out through hoods
- [ ] Head morphs on hair
- [ ] Helmets for ears, horns, lekku and montrals *(Star Wars / KOTOR species priority)*
- [ ] Beards clear of collars, masks and chin guards
- [ ] Beards follow jaw morphs
- [ ] Glasses, masks and earrings follow face morphs
- [ ] Eyes, teeth and tongue follow face morphs *(Verified `0` new mouth/eye contacts under volumetric female & male head shaping; still verify under FACS/sliders)*
- [ ] Eyelids close at every eye position
- [ ] Lip sync checked on extreme faces
- [x] Neck seam matches in position, normals, weights and colour *(Geometry, normals, smooth 55 mm cervical weights, AND 4K skin albedo visually signed off by Astra: canonical `78`v LOD0 / `44`v LOD1 loop, `0.0 mm` gap, `0.0°` pre-cut normal diff, `0/0` flips & isect in P8 shrug/lateral, `0.0 mm` chest delta, and CIE76 `ΔE = 0.149` Male / `0.101` Female `<= 1.0`)*

## Simulation
- [ ] Colliders scale with the body
- [x] Reset on teleports and camera cuts *(Verified for Stage C soft-body physics: `TELEPORT_JUMP_M = 0.35 m` & `MAX_PAUSE_DT_S = 0.60 s` automatic hard reset in `SoftBodySolver::step`, plus explicit clip-cut reset in `apply_clip_live`, appearance switch, underwear/fit toggle, and manual reset — verified `0.000 mm` post-cut in unit tests & Astra Gate 3 v2; cloth/cape sim still to hook when added)*
- [ ] Cloth stays outside the body in fast attacks and rolls *(In 13 poses up to 0.45 % of the covered skin still comes through, most of it at the armpits in the butterfly jump.)*
- [ ] Cloth looks the same each time a cutscene plays
- [ ] A cap on how many characters are simulated

## Animation
- [x] One skeleton or several, chosen *(Locked: one shared `86`-bone KOTOR+32-twist hierarchy with per-body refit bone-length offsets and `18`-bone Track A `.mdl` projection)*
- [ ] Animation set chosen separately from gender
- [ ] Paired animations across heights
- [ ] Furniture and props across heights
- [ ] Conversation eye lines across heights
- [ ] Root motion scaled with leg length

## Gameplay
- [ ] Collision capsule size
- [ ] Hitbox size in player-versus-player combat
- [ ] Ragdoll size
- [ ] Camera height with heels
- [ ] Portraits and inventory previews
- [ ] Item rules for each body type and species
- [ ] Tail holes in trousers and robes

## Materials
- [ ] Seams between body parts
- [ ] Skin tone matches across textures
- [ ] Tattoos that cross mesh seams
- [ ] Dye masks
- [ ] Body visible under sheer clothing
- [ ] Transparency order for hair, lashes, sheer cloth and visors
- [ ] Shadows on layers close to the body
- [x] 4K `LOD0`/sculpt → MHR Normal, Cavity/AO, Roughness, and Albedo bake (muscle insertions, pec tone, pores, glossy fingernails/toenails) *(LOCKED in `v2/skin_4k/{male,female}_v2/` & `v2/canonical_lock.json`: Nano Banana Candidate A selected & signed off **PASS WITH NOTES** by Astra v3; 3 mm-cage 16-bit `LOD0→LOD1` normals, pure unlit cross-polarized albedo, 12×12 fine micro-pores, glossy nails, sculpted-dome eyes, `ΔE = 0.149 M / 0.101 F` neck continuity)*

## Performance
- [ ] Meshes and textures merged at runtime
- [x] Morph memory *(Verified on `mod_mhr_character`: sparse quantized `.mpfbm` banks `5.72 MB` Female `89` ch / `5.32 MB` Male `82` ch, RAM-cached across character switches, `4.11–5.02 ms` cold load, `0.00 ms` warm switch)*
- [x] Hidden body removed *(Baked `mhr_body_clothed` with underwear-covered triangles culled via 39-bit hide mask alongside `mhr_body_bare` for `< 0.002 ms` instant visibility toggle)*
- [x] GPU time for active morphs *(Verified in release `kjk-studio`: O(1) pre-indexed channel table + stamp-based dirty normal re-norm -> `0.034 ms` single face drag (`~29 kHz`), `0.047–0.054 ms` single body drag (`~19–21 kHz`), `0.612–0.668 ms` all 38–41 sliders active (`~1.5–1.6 kHz`), `0.06–0.32 ms` live in GPU Studio)*
- [ ] Shaders warmed up for new combinations *(Shader warmup infra already exists in `crates/game_render/src/warmup.rs` — extend for MHR skinning/morph words)*

## Pipeline
- [x] Base body locked first *(Both canonical Male & Female clay `LOD0`/`LOD1` locked in `v2/canonical_lock.json` with SHA-256 hashes for both posed and A-pose bind states + female chest morphs)*
- [x] Rest pose chosen (an A-pose is recommended) *(Un-posed both locked bodies via exact algebraic 8-slot LBS inverse (`0.000000 mm` round-trip) to MHR's symmetric `47.87°` A-pose with `0.0°` straight wrists; `0` self-intersections and `0` female flips on LOD0 & LOD1)*
- [ ] Weights fixed by hand on loose clothing
- [x] Units and axes agreed *(Metres, Y-up `+Z`-fwd authoring/glTF; Z-up `-Y`-fwd Blender/Odyssey export boundary)*
- [x] Clipping gallery in the hardest poses *(Automated 9-pose `P1`–`P8` + `P4b_lunge` Cycles OPTIX gallery + `33%/66%/100%` `P6`/`P8` ramp sheets + close-ups + heatmaps + JSON metrics in `scratch/mhr_body_killtest_v2/p4_gallery/`; Astra v2 visual sign-off **PASS WITH NOTES** — base rig locked, extreme P3/P7 & male P6 axilla carried to pose-space correctives)*
- [ ] Guide for contractors and modders

## Saves, multiplayer and mods
- [ ] Old saves still load after slider changes
- [ ] Appearance data small enough for multiplayer
- [ ] Mods use the same base body

## Design
- [ ] Body type separate from gender
- [x] Extreme bodies tested *(All slider ends, 7 heavy stacks and 200 random bodies per gender were measured with each test outfit, and the heavy stacks were also looked at in Studio.)*
- [ ] Curly and coily hair
- [ ] No childlike adult bodies
- [x] Default underwear layer *(LOCKED on MHR v1.2.2 `LOD0` & `LOD1` in `v2/underwear/`: Male athletic boxer-briefs + Female sports bra on locked `Supported` chest with MLS chest dome & continuous over-shoulder straps + athletic boyshort-briefs, 2K fine-gauge twill knit PBR + 5 swatches, `>= 1.3 mm` bind BVH clearance, `0` exposed outer-shell contacts in P1/P2/P6/P8 Male & P1/P2 Female; Astra v1 visual gate **PASS WITH NOTES**)*
