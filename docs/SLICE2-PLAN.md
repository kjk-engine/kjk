# Slice 2 Implementation Plan (v2, Post-Opus `xhigh` Review) — MHR Single-Face Kill-Test (`p_bastilah`)

> **Branch:** `feat/character-system-slice1-2`  
> **Parent Plan:** [`docs/CHARACTER-SYSTEM-PLAN.md`](CHARACTER-SYSTEM-PLAN.md)  
> **Prerequisite:** Slice 1 (`715ccd488` — `odyssey_skin.wesl`, `SKIN_MICRO` LEADR pores, `kjk mdl pack --lods`, `kjk-studio` `lod` & `shot triptych`)  
> **Review:** Incorporates all 3 Critical, 9 Major, and 9 Minor findings from Claude Opus 5.5 (`effort: "xhigh"`) adversarial audit.

---

## 1. Objective & Kill-Test Gate

Empirically prove (or falsify) that **Meta MHR v1.2.2 (`LOD1`, Apache-2.0)** can replace a retail KOTOR 1 head (`p_bastilah` — Bastila Shan) inside `kjk` with modern-RPG visual fidelity, clean dialogue animation, watertight neck integration onto stock bodies (`p_bastilaba` and armored bodies), and full LOD support — using **zero** Epic UE-EULA assets, **zero** non-commercial assets, and **zero** copied retail geometry.

### Hard Pass/Fail Criteria
1. **Contract compliance:** Compiled with:
   ```
   kjk mdl pack ref/p_bastilah.glb --meta ref/p_bastilah.kjkmdl.toml \
     --reference <retail>/p_bastilah.mdl --preserve-skeleton \
     --optimize-cache --lods --out mod_bastila_mhr/override --json
   ```
   (NO `--auto-split-skin`, so any accidental 17th bone fails loudly!).
   - `pack --json` confirms `dangly_fallback_vertices == 0`, `skin_splits == 0`, and records actual `lods_written` triangle counts.
   - `kjk mdl check replacement --expect-parent teethl=f_jaw_g --expect-parent teethu=head_g --expect-parent eyela=head_g --expect-parent eyera=head_g --json` passes on LOD0, LOD1, and LOD2 with `max_bone_drift_mm <= 0.05` (exact `0.0000 mm` via `--preserve-skeleton`), `max_skin_bones <= 16`, and zero `ModelIr` refusals.
2. **Pre-render Python deformation gate (M8):** Posing the exported MHR head in Python through all 16 frames of retail `p_bastilah`'s `talk` clip + `pause1` blink peak (`t = 1.50 s`, `31.9°`) produces **0 inverted triangles** and acceptable mouth/lid stretch before rendering.
3. **Anatomical, seam & animation quality (inspected via downloaded PNGs):**
   - Seamless neck transition onto `p_bastilaba` and an alternate armor body (`camera preset nape` + `hturnl`/`hturnr`), with `3–5 mm` collar overlap, copied smooth boundary normals, and `_rm.A` faded to `255` over the bottom 2 neck rings so skin shading blends cleanly into stock bodies.
   - Opened anatomical eye sockets (removing MHR's 38 eye-slit membrane triangles + adding a dark inward orbital rim), separate `< 200`-tri UV eyeballs (`eyela`, `eyera`, `shadow = false`, slightly converged on a `1.5 m` gaze point), and **MHR's own sculpted upper eyelids skinned directly to `eyellid`/`eyerlid`** (dropping low-motion `f_lns_g`/`f_rns_g` to stay at `<= 16` bones!) so `pause1` blink closure sweeps MHR's real lid & lashline cleanly down over the eyeball.
   - Split lip contact seam (removing MHR's 12 fused mouth-seal triangles + rolling inner lip rim inward 3–4 mm) backed by a dark weighted oral-cavity bag (`head_g` roof / `f_jaw_g` floor), neutral pose lips touching (`speech.rs` frames 0 & 11), plus curved `teethu`/`teethl` (showing `~1.5 mm` upper incisors on open vowels) and `tongue` tested via `talk <bastila_vo> <t>` with `[speech] coarticulation = true`.
   - Rigid scalp/crown hair cap (`trimesh` on `head_g` — never swings off skull!) + separate `dangly` bangs (`hairbangs`) and ponytail (`hair`) with explicit root-pinned `_KOTOR_CONSTRAINT` and `DXT5` + `blending punchthrough` (cutoff `0.35`), `backface_offset = 0.0002` set per-mesh in sidecar only.
4. **Non-clay skin fidelity across lighting stages & comparisons:**
   - Verified on `neutral` studio stage, `danm14aa` sunlit Dantooine courtyard, `ebo_m12aa` warm Ebon Hawk interior, and `lighting classic` (diffuse-only check).
   - Side-by-side same-camera composites comparing MHR Bastila against **stock 2003 Bastila** AND **Slice 1 enhanced-skin Bastila**, plus a multi-frame speaking viseme contact sheet (`talk`) and `LOD0` vs `LOD2` dialogue close-up.
   - Capped at at most 3 visual refinement rounds before reporting results for owner sign-off (Gate 6).

---

## 2. Verified Empirical Inputs (Colab Audit)

- **MHR v1.2.2 `LOD1` (`/content/mhr_audit/lod1.npz` + `rig.npz`, Apache-2.0):**
  - Y-up, `+Z` forward, cm (`172.6 cm` tall), `18,439` verts / `36,874` tris, single watertight shell (`0` boundary edges), `19,455` UVs.
  - Pure head/face identity vectors: `id[20..39]` (`body_max <= 0.004 cm`).
  - 72 sparse FACS expressions (`shape_vectors[45..116]`): brow lower/inner/outer (`0,1,22,23,66,67`), eyelid blink/squint (`14,15,28,29`), jaw drop (`24`), smile/frown (`32,33,42,43`), upper/lower lip (`50..55`), nose wrinkle (`60,61`).
  - Eye slits: exactly **19 bridging membrane triangles per eye** (`38` total) spanning an `~8.6 mm` opening around `l_eye = [+3.208, 162.532, 10.533]` / `r_eye = [-3.208, 162.532, 10.533]`.
  - Mouth seam: **12 high-stretch bridging triangles** inside the lip seal (`z ~ 13.5..13.6 cm`).
  - Head UV island: symmetric unwrap in `[0.003, 0.499] × [0.003, 0.572]` (midline `u = 0.251`).
- **Retail K1 `p_bastilah` (`/content/slice1_proof/assets/unpack_p_bastilah/p_bastilah.glb`):**
  - glTF Y-up, `-Z` forward, metres. `36` nodes, `27` meshes, `5` animations (`pause1`, `talk`, `pause2`, `tlknorm`, `listen`).
  - Open neck collar ring (`8` verts): dips to `y = -0.0042` at front throat (`z = -0.0331`), rises to `y = +0.0252` at back nape (`z = +0.0773`, matching `p_bastilaba`'s `torso` collar `y = 1.4752 - 1.45 = +0.0252` to `0.1 mm`!).
  - Retail `eyellid`/`eyerlid` blink (`pause1` at `t = 1.50 s`): rotates `31.9°` around `-X`.
  - Retail `talk` clip: 7 speech bones (`f_jaw_g` `14.1°`, `f_um_g`, `f_llm_g`, `f_rlm_g`, `f_lmc_g`, `f_rmc_g`, `f_tonguetip_g`).
  - Retail head texture in `heads.2da` / `appearance.2da`: `p_bastilah04` (12 chars; `_n` = 14 chars, `_rm` = 15 chars).

---

## 3. Technical Architecture (`tools/mhr_killtest/`)

1. **Step 2.1 — glTF-Space Alignment, Eye/Mouth Opening & Neck Seam (`build_bastila_mhr.py`):**
   - Start from unpacked `ref/p_bastilah.glb` + `ref/p_bastilah.kjkmdl.toml`; work strictly in glTF Y-up `-Z`-forward metres with top-left `TEXCOORD_0` (omitting `inverseBindMatrices` so `pack` binds cleanly to the preserved retail skeleton).
   - Apply gentle curated feminine shaping on MHR `id[20..39]`, recompute reshaped eye-socket centers directly from the eye-margin vertices, and fit `(scale, pitch, t)` symmetrically onto `(eyela, eyera, f_jaw_g)` (reporting per-landmark residuals in mm).
   - Remove the 38 eye-slit membrane triangles and extrude a `2.5 mm` dark inward orbital rim behind the margins.
   - Remove the 12 mouth-seal triangles, roll inner lip rim inward `3.5 mm` (leaving outer lips touching at neutral!), and attach a dark weighted oral-cavity bag (`head_g` roof, `f_jaw_g` floor).
   - Extract head above the tilted neck collar plane with `4 mm` collar overlap below `p_bastilah`'s neck ring, smoothly blend the bottom 5 rings onto the periodic Catmull-Rom collar curve, compute smooth normals on the welded mesh (and outward smooth collar normals on the bottom rings), then transfer normals to UV-split vertices.
2. **Step 2.2 — 16-Bone KOTOR Skinning with Skinned Upper Eyelids (C2 + M3 + M8):**
   - Exact 16-bone `head` skin list (all verified present in `p_bastilah.glb`):
     `head_g`, `neck_g`, `necklwr_g`, `f_jaw_g`, `f_um_g`, `f_llm_g`, `f_rlm_g`, `f_lmc_g`, `f_rmc_g`, `f_llweye_g`, `f_rlweye_g`, `f_mdbrw_g`, `f_lbrw_g`, `f_rbrw_g`, `eyellid`, `eyerlid` (dropping `f_lns_g`/`f_rns_g` to stay strictly `<= 16` bones!).
   - Set `eyellid`/`eyerlid` original nodes to `render = false` dummy bones (zero competing rigid disc!), and skin MHR's upper eyelid margin + crease vertices smoothly to `eyellid`/`eyerlid` using MHR's `expr[14]`/`expr[15]` blink fields!
   - Compute facial bone weights from MHR's FACS fields calibrated to retail `p_bastilah`'s measured per-bone amplitudes, strictly separating upper/lower lip weights across the cut mouth seam, pruning weights `< 0.025` before normalizing (keeps LOD1/LOD2 simplification unstalled!), max 4 weights/vert, `sum == 1.0`.
   - Run the Python pose validator across all 16 `talk` frames + `pause1` blink peak before writing the GLB.
3. **Step 2.3 — Separate Eyeballs, Teeth, Tongue & Hair (`build_bastila_mhr.py`):**
   - `eyela`, `eyera`: `< 200`-tri smooth spheres (`16×7` = `192` tris so LOD2 never decimates them!), centered on the fitted MHR eye centers, aimed inward at `1.5 m` gaze convergence, `shadow = false`, dedicated `p_bastil_eye` (`1024×1024`, `_rm.A = 255` everywhere, corneal `R = 0.05`).
   - `teethu` (on `head_g`), `teethl` (on `f_jaw_g`), `tongue` (skinned on `f_jaw_g`/`f_tonguetip_g`): curved parabolic dental arches & sculpted tongue positioned inside the oral cavity (`~1.5 mm` upper-incisor visibility on open vowels), `p_bastil_tth` (`512×512`, `_rm.A = 255` everywhere).
   - `haircap` (new rigid `trimesh` child of `head_g` — zero bald scalp swing!), plus `hair` (banded back ponytail, `dangly` with explicit root-pinned `_KOTOR_CONSTRAINT`) and `hairbangs` (layered side-parted framing bangs, `dangly` with explicit root-pinned `_KOTOR_CONSTRAINT`), all using `p_bastil_hair` (`2048×2048`, `DXT5` + `blending punchthrough`, `_rm.A = 255` everywhere, `backface_offset = 0.0002` per-mesh in sidecar).
4. **Step 2.4 — High-Def 2K Anatomical Skin Maps & Licensing (`textures.py`):**
   - Remap MHR head UV island to `[0.02, 0.98]²` with `>= 16 px` UV island dilation padding.
   - Rasterize exact 3D position, normal, 3D cavity AO, and FACS masks into UV space to synthesize `p_bastilah04` (`DXT1`), `p_bastilah04_n` (`DXT1 --normal-map`, OpenGL +Y green), and `p_bastilah04_rm` (`DXT5` + TXI: `skin_sss 0.62; skin_sheen 0.28; skin_micro_scale 24.0; skin_micro_strength 0.46; skin_oil_roughness 0.26; skin_oil_strength 0.50`).
   - Exact `_rm.A` byte values: `0` on all face/neck/ear/lip skin (`1 - a = 1.0`, full SSS + pores + sebum oil), fading smoothly to `255` on eyebrow hairs, lash line, scalp under-paint, inner mouth bag, and the bottom 2 neck collar rings.
   - Emit `mod_bastila_mhr/models/p_bastilah.toml` (`[eyelids] gain = 1.25, max_turn = 42.0`, `[speech] coarticulation = true`), plus `mod_bastila_mhr/LICENSE-MHR.txt` and `mod_bastila_mhr/NOTICE` (with Apache-2.0 modification statement, MHR v1.2.2 `lod1.npz`/`rig.npz` sha256 hashes, and MIT attribution for `skin_micro.rs`).

---

## 4. Verification & Visual Proof Plan (Colab NVIDIA L4)

1. `kjk mdl check replacement` + `--expect-parent` on LOD0, LOD1, LOD2 (`--json` verified).
2. Download & inspect with `read_file`:
   - `s2_01_neutral_triptych.png` (`face`, `1536×512`) + `s2_02_neutral_closeup.png` (`eyes`, `1024×1024`)
   - `s2_03_danm14aa_triptych.png` (sunlit Dantooine courtyard, `1536×512`) + `s2_04_danm14aa_closeup.png` (`1024×1024`)
   - `s2_05_ebo_m12aa_triptych.png` (Ebon Hawk warm interior, `1536×512`)
   - `s2_06_compare_strip.png` (same-camera 3-way side-by-side: stock 2003 Bastila | Slice 1 enhanced-skin Bastila | Slice 2 MHR Bastila!)
   - `s2_07_speech_visemes.png` (multi-frame `talk` viseme strip + `camera preset mouth` open-vowel close-up!)
   - `s2_08_blink_and_nape.png` (`clip pause1 1.50` blink closure + `camera preset nape` neck seam + armor body check!)
   - `s2_09_lod0_vs_lod2_and_classic.png` (`lod high` vs `lod low` dialogue close-up + `lighting classic` diffuse-only check!)
3. Iterate at most 3 rounds on any visual defect before committing Slice 2 and advancing to Phase 3.
