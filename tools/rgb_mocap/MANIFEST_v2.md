# RGB MoCap Master Animation Library

- **Library root:** `C:\RGBMoCap\library`
- **Total tracked animations:** **91** (`25 male locomotion` + `62 male portrait` + `4 female batch1`)
- **Pipeline:** FlowHMR (`SMPL-H` + Static Camera + HaMeR every-frame fingers + Flat Ground + Foot Locks) -> Blender 4.5 canonical `-Y` Blender / `+Z` FBX forward, origin `(0, 0)`, grounded floor, rotation-only non-root bones, `0.00°` cyclic loops.
- **Polished `passive_marker_man` v1 Library (`library\male\pmm_polished_v1\`):** **87** `root_motion` + **48** `in_place` FBXs (embedded textures, per-class head gaze calibration, anatomical finger reconstruction & weapon grips, A-pose trims, half-open cyclic loops, `0.001 mm` max bone-length error, `0 / 87` finger spikes > 15°).
- **Full 87-Clip Polished Showcase Reels (fixed `Z=0` floor, split-screen, plain-English descriptions):**
  - **Polished v1 Discord-ready (`17.78 MB`, `<= 20 MB`, `4m 53s`):** `library\male\male_all_87_pmm_polished_discord.mp4`
  - **Polished v1 Master (`22.38 MB`):** `library\male\male_all_87_pmm_polished_master.mp4`
  - **8-Clip Before/After Pilot (`2.84 MB`):** `library\male\pmm_polished_v1\pmm_pilot_v1_before_after.mp4`

---

## Summary

| Batch | Folder | Clips | In-Place Loops | Root Motion | PMM Polished v1 | Status | Showcase Reel |
| :--- | :--- | ---: | ---: | ---: | ---: | :--- | :--- |
| **Male Locomotion** | `library\male\locomotion\` | **25** | 19 | 25 | 25 RM / 19 IP | **POLISHED v1 & Verified** | `male_all_87_pmm_polished_discord.mp4` |
| **Male Portrait** | `library\male\portrait\` | **62** | 29 | 62 | 62 RM / 29 IP | **POLISHED v1 & Verified** | `male_all_87_pmm_polished_discord.mp4` |
| **Female Batch 1** | `library\female\batch1\` | **4** | — | 4 (raw) | 0 | **DONE (test)** | — |

---

## 1. Male Locomotion (25 / 25 DONE)

| Clip | Type | Frames | Duration | Loop Seam | Travel `(X, Y)` | Floor `Z` |
| :--- | :--- | ---: | ---: | ---: | :--- | ---: |
| `forward_jump` | jump | 61 | 2.03s | one-shot | `(+0.00, -2.42) m` | `0.014 m` |
| `hturnl_180` | turn | 47 | 1.57s | one-shot | `(+0.26, +0.05) m` | `0.014 m` |
| `hturnl_90` | turn | 43 | 1.43s | one-shot | `(-0.06, -0.07) m` | `0.015 m` |
| `hturnr_180` | turn | 48 | 1.60s | one-shot | `(+0.03, -0.09) m` | `0.015 m` |
| `hturnr_90` | turn | 46 | 1.53s | one-shot | `(-0.03, +0.07) m` | `0.015 m` |
| `pause1` | idle | 121 | 4.03s | 0.00° | `(-0.00, +0.00) m` | `0.015 m` |
| `pause2` | idle | 93 | 3.10s | 0.00° | `(+0.00, -0.01) m` | `0.015 m` |
| `pause3` | idle | 109 | 3.63s | 0.00° | `(-0.00, -0.00) m` | `0.015 m` |
| `pausebrd` | idle | 149 | 4.97s | 0.04° | `(-0.01, -0.01) m` | `0.015 m` |
| `pauseinj` | idle | 97 | 3.23s | 0.00° | `(-0.01, +0.02) m` | `0.015 m` |
| `pausepsn` | idle | 99 | 3.30s | 0.00° | `(+0.01, -0.00) m` | `0.014 m` |
| `pausestlh` | idle | 110 | 3.67s | 0.04° | `(+0.00, -0.00) m` | `0.015 m` |
| `run` | loco | 24 | 0.80s | 0.00° | `(+0.00, -1.04) m` | `0.015 m` |
| `run_backward` | loco | 23 | 0.77s | 0.00° | `(+0.00, +0.79) m` | `0.014 m` |
| `runinj` | loco | 26 | 0.87s | 0.06° | `(+0.00, -1.10) m` | `0.014 m` |
| `standstill` | idle | 91 | 3.03s | 0.00° | `(+0.00, -0.00) m` | `0.015 m` |
| `strafe_left` | loco | 41 | 1.37s | 0.00° | `(+0.55, +0.66) m` | `0.014 m` |
| `strafe_left_run` | loco | 23 | 0.77s | 0.00° | `(+0.46, +0.67) m` | `0.014 m` |
| `strafe_right` | loco | 39 | 1.30s | 0.04° | `(-0.59, +0.57) m` | `0.014 m` |
| `strafe_right_run` | loco | 21 | 0.70s | 0.04° | `(-0.53, +0.37) m` | `0.013 m` |
| `vertical_jump` | jump | 68 | 2.27s | one-shot | `(+0.04, -0.06) m` | `0.015 m` |
| `walk` | loco | 40 | 1.33s | 0.04° | `(+0.00, -1.00) m` | `0.014 m` |
| `walk_backward` | loco | 40 | 1.33s | 0.00° | `(+0.00, +0.83) m` | `0.014 m` |
| `walkinj` | loco | 39 | 1.30s | 0.00° | `(+0.00, -0.79) m` | `0.015 m` |
| `walkstlh` | loco | 55 | 1.83s | 0.04° | `(-0.42, -0.71) m` | `0.014 m` |

---

## 2. Male Portrait (62 / 62 DONE)

| Clip | Type | Frames | Duration | Loop Seam | Floor `Z` |
| :--- | :--- | ---: | ---: | ---: | ---: |
| `animloop01` | Loop (IP + RM) | 130 | 4.33s | 0.04° | `0.015 m` |
| `animloop01_front` | Loop (IP + RM) | 133 | 4.43s | 0.00° | `0.015 m` |
| `animloop02` | Loop (IP + RM) | 160 | 5.33s | 0.04° | `0.014 m` |
| `animloop03` | Loop (IP + RM) | 121 | 4.03s | 0.04° | `0.015 m` |
| `b11a3` | One-Shot (RM) | 143 | 4.77s | — | `0.014 m` |
| `bow` | One-Shot (RM) | 107 | 3.57s | — | `0.015 m` |
| `choke` | Loop (IP + RM) | 91 | 3.03s | 0.00° | `0.015 m` |
| `cuthand` | One-Shot (RM) | 58 | 1.93s | — | `0.015 m` |
| `flirt` | Loop (IP + RM) | 136 | 4.53s | 0.00° | `0.015 m` |
| `forcecrush` | One-Shot (RM) | 85 | 2.83s | — | `0.015 m` |
| `forcerage` | One-Shot (RM) | 145 | 4.83s | — | `0.014 m` |
| `g1r1` | Loop (IP + RM) | 95 | 3.17s | 0.00° | `0.015 m` |
| `g1w1` | One-Shot (RM) | 136 | 4.53s | — | `0.014 m` |
| `g2r1` | Loop (IP + RM) | 106 | 3.53s | 0.00° | `0.015 m` |
| `g2w1` | One-Shot (RM) | 100 | 3.33s | — | `0.015 m` |
| `g4r1` | Loop (IP + RM) | 110 | 3.67s | 0.04° | `0.015 m` |
| `g4w1` | One-Shot (RM) | 58 | 1.93s | — | `0.015 m` |
| `g5r1` | Loop (IP + RM) | 118 | 3.93s | 0.00° | `0.015 m` |
| `g5w1` | One-Shot (RM) | 76 | 2.53s | — | `0.014 m` |
| `g5w1_cross` | One-Shot (RM) | 54 | 1.80s | — | `0.015 m` |
| `g6r1` | Loop (IP + RM) | 120 | 4.00s | 0.00° | `0.015 m` |
| `g6w1` | One-Shot (RM) | 130 | 4.33s | — | `0.013 m` |
| `g8r1` | Loop (IP + RM) | 106 | 3.53s | 0.00° | `0.015 m` |
| `getfromtbl` | One-Shot (RM) | 70 | 2.33s | — | `0.015 m` |
| `greeting` | One-Shot (RM) | 64 | 2.13s | — | `0.015 m` |
| `horror` | Loop (IP + RM) | 118 | 3.93s | 0.04° | `0.015 m` |
| `inject` | One-Shot (RM) | 130 | 4.33s | — | `0.015 m` |
| `kdtlkangry` | Loop (IP + RM) | 166 | 5.53s | 0.04° | `0.035 m` |
| `kdtlksad` | Loop (IP + RM) | 124 | 4.13s | 0.04° | `0.033 m` |
| `lhandchop` | One-Shot (RM) | 373 | 12.43s | — | `0.013 m` |
| `listen` | Loop (IP + RM) | 133 | 4.43s | 0.00° | `0.015 m` |
| `listeninj` | Loop (IP + RM) | 121 | 4.03s | 0.00° | `0.015 m` |
| `meditate` | Loop (IP + RM) | 121 | 4.03s | 0.00° | `0.035 m` |
| `meditatestand` | Loop (IP + RM) | 121 | 4.03s | 0.00° | `0.015 m` |
| `nodno` | One-Shot (RM) | 52 | 1.73s | — | `0.015 m` |
| `nodyes` | One-Shot (RM) | 60 | 2.00s | — | `0.015 m` |
| `offhood` | One-Shot (RM) | 109 | 3.63s | — | `0.015 m` |
| `onhood` | One-Shot (RM) | 181 | 6.03s | — | `0.015 m` |
| `open` | One-Shot (RM) | 71 | 2.37s | — | `0.015 m` |
| `paralyzed` | Loop (IP + RM) | 61 | 2.03s | 0.00° | `0.015 m` |
| `persuade` | One-Shot (RM) | 87 | 2.90s | — | `0.015 m` |
| `point` | One-Shot (RM) | 99 | 3.30s | — | `0.015 m` |
| `pointdown` | One-Shot (RM) | 78 | 2.60s | — | `0.015 m` |
| `pointloop` | Loop (IP + RM) | 91 | 3.03s | 0.00° | `0.015 m` |
| `rolleyes` | One-Shot (RM) | 61 | 2.03s | — | `0.015 m` |
| `salute` | One-Shot (RM) | 89 | 2.97s | — | `0.015 m` |
| `scanning` | One-Shot (RM) | 171 | 5.70s | — | `0.015 m` |
| `shrug` | One-Shot (RM) | 72 | 2.40s | — | `0.015 m` |
| `spasm` | Loop (IP + RM) | 70 | 2.33s | 0.00° | `0.014 m` |
| `talkinj` | Loop (IP + RM) | 154 | 5.13s | 0.00° | `0.015 m` |
| `taunt` | One-Shot (RM) | 136 | 4.53s | — | `0.015 m` |
| `tlkforce` | Loop (IP + RM) | 154 | 5.13s | 0.00° | `0.015 m` |
| `tlknorm` | Loop (IP + RM) | 175 | 5.83s | 0.00° | `0.015 m` |
| `tlkplead` | Loop (IP + RM) | 106 | 3.53s | 0.04° | `0.015 m` |
| `tlksad` | Loop (IP + RM) | 316 | 10.53s | 0.00° | `0.015 m` |
| `touchheart` | One-Shot (RM) | 67 | 2.23s | — | `0.015 m` |
| `unlockdr` | One-Shot (RM) | 136 | 4.53s | — | `0.013 m` |
| `uppoint` | One-Shot (RM) | 100 | 3.33s | — | `0.015 m` |
| `usecomp` | One-Shot (RM) | 110 | 3.67s | — | `0.015 m` |
| `usecomplp` | Loop (IP + RM) | 115 | 3.83s | 0.00° | `0.015 m` |
| `victory` | One-Shot (RM) | 146 | 4.87s | — | `0.015 m` |
| `weld` | Loop (IP + RM) | 106 | 3.53s | 0.00° | `0.015 m` |

---

## 3. Female Batch 1 (4 clips)

- `pause1`, `pause2`, `run`, `walk` (in `library\female\batch1\`)

---

## 4. Still Remaining From Shot List (Next Filming Batches)

- **Male Locomotion transitions:** `start_to_run`, `stop_to_run`
- **Portrait leftovers (optional P2):** `tlklaugh`, `dance`, `dance1`, `downpoint`, `activate`, `animloop04`, `animloop05`
- **Part 2B–2D — Saber / Melee Combat (Landscape):**
  - Single saber (`g2`): `walkss`, `runss`, `g2a1`/`g2a2`, directional slashes, parries, deflects, flourishes
  - Dual sabers (`g4`): `walkds`, `runds`, dual attacks & blocks
  - Double-bladed / staff (`g3`): `g3r1`, `g3w1`, `walkst`, `runst`, staff sweeps & blocks
- **Part 2E — Blasters & Unarmed Combat (Landscape):** `b5a1`, `b6a1`, `g7r1`/`g7w1`/`walkrf`/`runrf`/`b7a1`, `g9r1`/`g9w1`/`b9a1`, `g8a1`/`g8a2`, KOTOR 2 unarmed finishers & kicks
- **Part 2F — Wide Force Casts, Throws & Low Interactions (Landscape):** `castout1–3` (+ loops), `throwsab` (+ loop), `throwgren`/`throwgren1`, `getfromgnd`, `unlockcntr`, `disablemine`, `setmine`, `treatinj`/`treatinjlp`
- **Part 2G — Floor Work & Rolls (Landscape):** hit flinches, `kdbck`/`kdbckloop`, `collapselp`/`collapsestand`, `die`, `talkprone`/`talkpronedie`, `diveroll` / combat rolls (`GVHMR`)
