# Directional Locomotion Overhaul — Current State & Technical Report

**Branch:** `feat/directional-locomotion` (clean branch containing the directional locomotion overhaul, retargeter, cloth profiles, movement speed rules, and probes)
**Primary Test Rig:** KOTOR 2 Jedi Master Robe (`pmbnm` body + separate hung head `pmhc04` on `headhook`) in `arena:201tel`
**Design Target:** Modern third-person directional locomotion (*ARC Raiders* / UE5 GASP style) running cleanly on 2003–2004 KOTOR 1 & 2 humanoid skeletons, while keeping the underlying Jedi Academy combat/movement simulation untouched.

---

## 1. Executive Summary (What We Currently Have)

We built a complete, zero-new-dependency **view-side directional locomotion pipeline** in Rust/Bevy that replaces KOTOR's turn-to-travel `gait` whenever `KJK_LOCO_PACK` is set (to a `.glb`/`.gltf`, a directory of mixed-skeleton `.glb` files, or the built-in `clean_room` test pack).

It layers **real open-license humanoid mocap** (120 fps CMU Graphics Lab full-runway running + 100STYLE idle/walks/strafe/backpedal/turn-in-place) with **runtime kinematic solvers** (Orientation Warping, Stride Warping, world-space `FootLock` 2-bone leg IK, backpedal pelvis bob damping, strafe counterbalance tilt, cursor head tracking, Turn-in-Place stepping, and `loco_weight` procedural inertia/banking). It yields cleanly to combat attacks, Force powers, jumps, rolls, cutscenes, and conversations.

---

## 2. System Architecture & Pipeline

Every rendered frame for an active character executes in this exact order:

```text
1. Sim Snapshot (JA physics/speeds from data/rules/movement.toml)
2. DirLoco::follow()        — speed/direction smoothing, calm cadence caps, Stride Warp ratio,
                              Turn-in-Place (±45° deadzone + TurnStep), Orientation Warp angles
3. Clip Blending            — phase-locked 8-way walk/run + idle/turn_l_90/turn_r_90 overlays
4. DirLoco::apply_post_pose():
   a. OrientationWarp       — lower-body yaw toward travel + spine counter-rotation +
                              idle chest lead + subtle ±4.2° strafe counterbalance roll
   b. Backpedal Bob Filter  — low-pass filter on pelvis Z (damps ~65% vertical bounce)
   c. Analytical StrideWarp — scales foot XY offset along travel axis (+14% forward-reach bias
                              on leading foot during forward run), solved via 2-bone leg IK
   d. TurnStep Lift         — procedural 2-foot pivot lift fallback (only if pack lacks turn mocap)
   e. FloorGuard            — sub-millimeter sole/toe/heel clearance >= 0.000 m
   f. FootLock (2-bone IK)  — world-space stance contact pinning + sole leveling + swing release
   g. Final FloorGuard      — guarantees IK never dips a boot below floor
5. FootPlant                — terrain/slope/stair grounding
6. HeadLook                 — cancels strafe-clip neck yaw (heading=0, head_only) and steers
                              neck_g (35%) + hturn_g (65%) onto player cursor (or NPC talk target)
7. LocoWeight               — acceleration/brake pitch, W+mouse curved steering banking & shoulder
                              lag, landing squash, slope lean (scaled down under mocap so nothing
                              double-stacks), head counter-stabilized
8. Loose Cloth Solver       — Jedi Master robe physics (data/loose/tsl.toml)
```

### Key Code & Data Files
- [crates/game/src/gltf_anim.rs](file:///C:/Users/O2K/kjk/crates/game/src/gltf_anim.rs) — Clean-room glTF 2.0 parser, universal humanoid bone mapper (Mixamo, UE5 Mannequin, Rigify, 100STYLE, CMU, KOTOR), 3D orthonormal limb frame alignment (`align_limb_frame`), `SpineUpper` yaw twist preservation (`22°` knee / `26°` ceil on separate-head bodies), `CollarL/R` drive (`0.90`), rigid-boot dorsiflexion cap (`<= 9°`), kinematic motion auditor (`measure_clip_motion`), and built-in `clean_room` GLB generator.
- [crates/game/src/dir_loco.rs](file:///C:/Users/O2K/kjk/crates/game/src/dir_loco.rs) — `LocoPack` loader (supports multi-skeleton folders), direction/speed audit & auto-remap, 8-way phase-locked blendspace, `OrientationWarp`, analytical Stride Warping, `FloorGuard` + backpedal bob damping, `FootLock` 2-bone leg IK, and `TurnStep` idle Turn-in-Place state machine.
- [crates/game/src/cast.rs](file:///C:/Users/O2K/kjk/crates/game/src/cast.rs) & [crates/game/src/head_look.rs](file:///C:/Users/O2K/kjk/crates/game/src/head_look.rs) — `Hold::head_only` horizon leveling, `heading: Some(0.0)` strafe-yaw cancellation, and `cursor_gaze` tracking from `view_axes(at)` (while keeping `necklwr_g` untouched for `0.0000 m` collar seam and giving NPC conversations priority).
- [crates/game/src/loco_weight.rs](file:///C:/Users/O2K/kjk/crates/game/src/loco_weight.rs) — Procedural inertia/banking/squash layer with `set_mocap_weight(dl_weight)` scaling so curved `W + mouse` steering banking stays alive without exaggerating mocap bob/pitch.
- [data/rules/movement.toml](file:///C:/Users/O2K/kjk/data/rules/movement.toml) (synced to [docs/RULEBOOK.md](file:///C:/Users/O2K/kjk/docs/RULEBOOK.md), [crates/sim/src/measure.rs](file:///C:/Users/O2K/kjk/crates/sim/src/measure.rs), [crates/approved_tests/tests/approved.rs](file:///C:/Users/O2K/kjk/crates/approved_tests/tests/approved.rs)) — Directional movement speeds:
  - Forward run: `250 u/s` (`5.21 m/s`, `1.00×`)
  - Forward-diagonal run: `200 u/s` (`4.17 m/s`)
  - Pure strafe run: `150 u/s` (`3.12 m/s`, `0.60×`)
  - Backpedal run: `120 u/s` (`2.50 m/s`, `0.48×`)
  - Walk & crouch unchanged.
- [data/loose/tsl.toml](file:///C:/Users/O2K/kjk/data/loose/tsl.toml) — Heavy woven wool profiles for `[pmbmn]`/`[pfbmn]` (Jedi Master robes), `drawn_limbs = true` on `lrobe1_g`/`rrobe1_g`, `one_sided_body = true` on `frobe1_g`, and thigh/shin/foot capsule radius offsets.
- [crates/game/src/dir_loco_probes.rs](file:///C:/Users/O2K/kjk/crates/game/src/dir_loco_probes.rs) — 8 automated quantitative probes (GLB round-trip, bone aliases, male/female retargeting, directional bracketing, blendspace floor/waist invariants, real KOTOR keyframe fidelity, world-space foot-slip / moonwalk detector, and stride reach + cadence + Turn-in-Place verification).

---

## 3. Current Mocap Pack (`arc_loco_pack`)

Built via an offline Node BVH→GLB packer (`scratch/build_arc_pack.mjs`) as a two-file folder pack (leveraging `LocoPack::from_path`'s multi-skeleton folder loading) with **every directional cycle phase-locked to left-foot mid-stance at `phase = 0.16`** and `+6.5°..8°` natural shoulder abduction clearance for wide Jedi sleeves:

| Slot | Source Mocap | Processing & Calibration | Authored / Live Notes |
|---|---|---|---|
| `run_f` | CMU Graphics Lab `09_04.bvh` (120 fps full runway) | Symmetric half-stride `[80..126]×2`, `2.67 m` stride, `16.7°` chest counter-torsion, `restPelvisY=1.058` A-pose grounding fix, `0.0°` horizon head | Live cadence capped `<= 1.62 cyc/s`, Stride Warping reaches `+41.0 cm` ahead of pelvis |
| `run_fl` / `run_fr` | CMU `09_04.bvh` | Same athletic stride with `±42°` lower-body hip warp + counter-rotated spine/neck (UE5 GASP diagonal run) | `0.06 m/s` slip; avoids blending forward sprint with 90° crossover shuffle |
| `run_l` / `run_r` | 100STYLE `CrossOver_SR.bvh` | `0.70 s` cycle (`1.59 m` stride), `4.0 cm` bob cap, `+8°` arm abduction, mirrored & phase-locked (`L_min @ 0.16`) | Live cadence capped `<= 1.48 cyc/s`, `+4.2°` opposite upper-torso roll |
| `run_b` | 100STYLE `BigSteps_BR.bvh` | Symmetric `[400..429]×2`, **`2.25 m` stride**, `0.88 s`, `2.2 cm` bob cap, `+3°` forward athletic lean | Calm `~1.11 cyc/s`, `0.13 m/s` total slip (`0.00 m/s` travel slip), laser-flat head line |
| `walk_f` / `walk_b` / `walk_l` / `walk_r` | 100STYLE `Neutral_FW`, `Strutting_BW`, `Neutral_SW` | Horizon-calibrated heads, phase-locked (`L_min @ 0.16`), `+6.5°` arm abduction | Clean low-speed walk transitions |
| `idle` | 100STYLE `Neutral_ID.bvh` | `[680..860]` breathing loop, `+6.5°` chest stack (`chestOverHip = +1.7 cm`, `hipOverAnk = 4.8 cm`) | Eliminates swayback and front-tabard protrusion |
| `turn_l_90` / `turn_r_90` | 100STYLE `Neutral_TR1.bvh` | `[2130..2190]` pivoted around self-origin, smoothstep root yaw stripped, mirrored, `0.44 s` | Blended via C1 `sin²(πu)` bell envelope inside `TurnStep` |

---

## 4. What We Tried (Iteration Log, Bugs Found & Dead Ends)

Documented here so reviewers don't spend time suggesting avenues we already tested and learned from:

1. **Procedural-only glTF (`clean_room`)**: Useful as an automated CI/probe baseline, but looks robotic in playtests -> kept strictly for probes/fallback.
2. **Free CC0 packs (Quaternius / Mixamo-style)**: Missing fast directional strafe/backpedal loops, camera-mirrored left/right strafes, and slow walks mislabeled as runs -> prompted us to build automatic stance-velocity auditing (`measure_clip_motion` + `audit_clip_direction`) and move to real mocap.
3. **100STYLE-only pack (v1–v6) & live-playtest findings**:
   - **`Strutting_ID` swayback**: Measured `+8.7 cm` forward pelvis thrust and `-10.8 cm` backward chest lean, which visually thrust the belly/front cloth flap forward -> replaced with calibrated `Neutral_ID` (`+1.7 cm` chest-over-hip).
   - **`Rushed_FR` small-volume run**: Short stride required `2.10 cyc/s` cadence; combined with a tight `10°` spine-twist clamp and `0.55` collar drive in `gltf_anim.rs`, upper body looked stiff while forearms flailed from the elbow down -> replaced with 120 fps CMU `09_04` full-runway run + raised spine twist knee (`22°`) & collar drive (`0.90`).
   - **`Rushed_BR` short backpedal (`1.05 m` stride)**: Forced frantic choppy steps and noticeable vertical upper-body bob -> replaced with `BigSteps_BR` (`2.25 m` stride) + pelvis vertical low-pass damping.
   - **Blending CMU `run_f` 50/50 with 90° `CrossOver_SR` on `W+A`/`W+D`**: Averaging a high-knee forward stride with a sideways crossover caused `2.22 m/s` foot slip and `17°` sole tilt -> solved by baking dedicated CMU diagonal `run_fl`/`run_fr` clips (slip dropped to `0.06 m/s`).
   - **CMU A-pose floating bug**: CMU's rest legs splay `~20°` outward, making straight vertical stance legs ~5 cm taller than rest Y offset -> retargeted KOTOR body hovered 5 cm off the ground with 0 stance contacts until we calibrated `restPelvisY = 1.058 m`.
4. **FootLock & Boot Contact Tuning**:
   - KOTOR boots have no toe/ball hinge, so barefoot mocap `20–25°` dorsiflexion caused stiff "heel-walking" -> fixed a bug copying `align[Shin]` onto `Foot`, added `<= 9°` soft dorsiflexion cap, and added stance sole leveling (`pit = 1.1°–2.5°`).
   - Original `FootLock` unlock decay (`tau = 75 ms`) outlasted the swing phase at high speed, dragging the swinging ankle backward so front footsteps dropped directly beneath the pelvis. Dropping to `tau = 12 ms` caused `17.5 cm` 1-frame ankle jolts -> settled on `tau = 38–55 ms` with continuous quadratic backward-drag shedding + `must_lift` anti-oscillation.
5. **Turn-in-Place Envelope & Pivot Origin**:
   - Continuous slow root turn (`24°/s`) looked like a rigid turntable spin -> replaced with a hard `±45°` deadzone freeze + explicit `TurnStep`.
   - First `Neutral_TR1` slice rotated root position around studio origin `(0,0,0)` instead of actor's own feet (`3.53 m` arc!) -> fixed to pivot around `f0` position (`0.27 m` tight pivot).
   - `sin(πu)^0.45` blend envelope had infinite derivative at `u=0` (38% blend on frame 1 -> `16.2°` / `12.1 cm` snap) -> replaced with C1 `sin²(πu)` bell curve (`9.8°` / `5.5 cm`, zero frame-1 snap).
6. **Player Head-Look Override Bug**:
   - In `cast.rs`, `own == true` (the player) takes the second pose branch, which overwrote `level.heading` with `ja_head_heading(...)` -> fixed to respect `dl_active` (`Some(0.0)`) so the player's head stays locked on the cursor during strafing instead of following JA's or the clip's sideways yaw.
7. **Loose Cloth Startup Race**:
   - Fixed a startup race where cloth solving skipped initialization on first load (`loose_parts::ensure_play_solving()` in `play::load_for`), and discovered `drawn_limbs` defaults to `false` on `Class::RobeSkirt` (`lrobe1_g`/`rrobe1_g`) -> enabled `drawn_limbs = true` in `data/loose/tsl.toml`.

---

## 5. Current Verification & Quantitative Metrics

- **Build:** `cargo build --release -p launcher` — 0 warnings, 0 errors.
- **`dir loco` probes (8/8 PASS on `arc_loco_pack` and `clean_room`):**
  - Keyframe retarget fidelity (male `pmbcm` & female `pfbam`): max error `spine=4.4°`, `arm=0.9°`, `leg=1.0°`, `wrist=1.5°`.
  - `run_f` (`5.21 m/s`): slip `0.08 m/s`, sole pitch `2.2°`, jolt `0.5 cm`, cadence `1.62 cyc/s`, lead foot reach **`+41.0 cm`** ahead of pelvis.
  - `run_fr` (`4.17 m/s`): slip `0.06 m/s`, sole pitch `2.3°`, jolt `0.4 cm`.
  - `run_b` (`2.50 m/s`): slip `0.13 m/s` (`0.00 m/s` travel slip), sole pitch `1.2°`, jolt `0.4 cm`.
  - `run_l` / `run_r` (`3.12 m/s`): slip `0.46–0.47 m/s`, sole pitch `2.3°–2.5°`, jolt `7.3–7.4 cm`.
  - Turn-in-Place: `0.00°` deadzone drift inside `±45°`, `2.7 cm` foot lift, `0.00°` final heading error.
  - Floor clearance: `min_sole = -0.0 mm`, waist drift `0.00 mm`.
- **Regression Probes & Tests:**
  - `loco weight` **13/13 PASS**
  - `foot plant` **13/13 PASS**
  - `head look` **16/16 PASS** (`0.0000 m` collar seam ring displacement)
  - `transition snaps` **12/12 PASS** (default); with `arc_loco_pack` 11/12 PASS (only synthetic instant 1-frame `BOTH_RUNBACK1 -> armed BOTH_RUN1` jump in case `3a` peaks at `21.8 cm`).
  - `approved_tests` (`movement_measures`, `rulebook`, `loose_parts`): **3/3 PASS**.
- **Cloth Replay (`loose-replay tsl pmbnm`, 433 frames):**
  - **0** frames with boots through robe back, **0** sunken robe corners, **0** thigh-through-sheet, **0** cape-in-chest, **0** frames above `200 m/s²` jolt (median `22 m/s²`).

---

## 6. Known Limitations & Specific Areas Where Feedback Would Help Most

If you are watching the showcase videos and looking for ways to push this from "good" to truly AAA (*ARC Raiders* / UE5 GASP) quality, here are the exact weak spots we know about and want critique on:

1. **Starts, Stops, & 180° Pivot Plants (Biggest Missing Motion-Matching Feel):**
   - Right now `arc_loco_pack` only has steady-state loops (`idle`, `walk_*`, `run_*`) plus `turn_l_90`/`turn_r_90`. We do **not** yet have real mocap `start_*`, `stop_*`, or `pivot_180` clips, nor true inertialization / pose-matching entry selection.
   - *Question for reviewers:* Between **dedicated start/stop clips**, **180° run pivots**, and **true inertialized blending** (dead-blending velocities instead of linear crossfade), which single addition would give the biggest perceived jump in responsiveness and weight?
2. **Strafe Slip & Silhouette (`run_l` / `run_r` at `0.46 m/s` slip, `7.3 cm` jolt):**
   - `CrossOver_SR` is an asymmetric crossover stride (left and right steps aren't equal duration), which shows slightly higher foot-lock drift (`0.46 m/s`) than `run_f` (`0.08 m/s`) and `run_b` (`0.13 m/s`).
   - *Question for reviewers:* Does the crossover strafe feel right for an unarmed Jedi / third-person explorer, or should we source/build a cleaner symmetric **tactical side-shuffle / open-hip strafe** (closer to GASP's non-crossover combat strafe) with lower drift?
3. **Forward Run Arm Swing vs. 2004 Bell-Sleeve Robes (`pmbnm`):**
   - CMU `09_04` has authentic shoulder-driven arm swing, though rear elbow pull-back looks slightly conservative in side view (which actually helps avoid clipping the wide rigid 2004 bell sleeves into the back cloak).
   - *Question for reviewers:* Does the arm/torso read connected and energetic enough in motion, or does the upper body still need more chest counter-rotation / rear elbow drive?
4. **Turn-in-Place Footwork Readability (`2.7 cm` lift, `±45°` deadzone):**
   - On floor-length Jedi robes, the `2.7 cm` step lift is mostly hidden under the hem; on unrobed armor/clothes, a higher `~4–5 cm` pivot lift or earlier `35–40°` deadzone might read cleaner. Also, mid-turn upper-body lead briefly hits `~55–65°` before the root finishes catching up.
   - *Question for reviewers:* Is `45°` the right deadzone feel with mouse panning, and does the `0.42 s` (`0.30 s` fast) step duration feel snappy or sluggish?
5. **Armed Locomotion Next Step (Lightsaber & Blaster):**
   - Currently `dir_loco` yields to JA's native animations whenever `armed == true`. Extending directional locomotion to **upper-body layered armed states** (lower body from `DirLoco`, upper body from lightsaber stances / blaster aim) is the natural next milestone — feedback on how armed strafing/backpedaling should differ from unarmed exploration is very welcome.
6. **Edge-Case Instant Transitions (`transition snaps` case `3a`):**
   - Instant 1-frame sim state flips (`run_b -> armed run_f`) still spike `rfoot_g` (`21.8 cm`) when `KJK_LOCO_PACK` is active because `FootLock` / `DirLoco` weights drop immediately on `armed = true`. Adding inertialized pose decay on yield would smooth armed draw transitions too.
