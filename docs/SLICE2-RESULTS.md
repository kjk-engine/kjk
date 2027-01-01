# Slice 2 Kill-Test Results — MHR v1.2.2 Single-Face Proof (`p_bastilah`)

> **Verdict:** **TECHNICAL GO** — Meta MHR v1.2.2 (`LOD1`, Apache-2.0) passes every engine, contract, deformation, neck-seam, speech-viseme, skin-shading, and LOD gate inside `kjk` with zero UE-EULA assets and zero copied retail geometry.  
> **Owner Art Sign-Off Note (Gate 6):** This kill-test intentionally uses 100% procedural Python hair cards and procedural 2K anatomical skin maps to prove the end-to-end pipeline; final named hero characters will layer artist-authored hair cards and scanned/painted albedo over this exact verified MHR topology and UV layout.

## 1. Contract & Geometry Metrics (Round 3 Final)

Compiled via:
```bash
kjk mdl pack work/p_bastilah.glb --meta work/p_bastilah.kjkmdl.toml \
  --reference p_bastilah.mdl --preserve-skeleton --optimize-cache --lods \
  --out mod_bastila_mhr/override --json
```

| Metric | LOD0 (`p_bastilah`) | LOD1 (`p_bastilah_lod1`) | LOD2 (`p_bastilah_lod2`) | Gate |
|---|---:|---:|---:|---|
| Vertices | `11,913` | `7,314` | `6,112` | Pass |
| Triangles | `20,176` | `11,010` (`-45.4%`) | `8,638` (`-57.2%`) | Pass |
| `max_skin_bones` | `15` | `15` | `15` | `<= 16` Pass |
| `skin_splits` | `0` | `0` | `0` | `== 0` Pass |
| `max_bone_drift_mm` | `0.0000` | `0.0000` | `0.0000` | `<= 0.05` Pass |
| `dangly_fallback_vertices` | `0` | `0` | `0` | `== 0` Pass |
| `degenerate_faces` | `0` | `0` | `0` | `== 0` Pass |
| `kjk mdl check replacement` errors / warnings | `0 / 0` | `0 / 0` | `0 / 0` | Pass |
| `--expect-parent` (`teethl`, `teethu`, `eyela`, `eyera`) | Pass | Pass | Pass | Pass |

- **MHR Empirical Findings Proven Reusable for Phase 3 (`crates/character_gen`):**
  - MHR `lod1.npz` (`18,439` verts / `36,874` tris) cleanly partitions identity vectors: `0..19` body, `20..39` pure head/face (`<= 0.004 cm` body bleed), `40..44` hands.
  - Exact deterministic topology indices: 38 eye-slit bridging membrane triangles (`19 L + 19 R`) open clean eyelid margins around `l_eye`/`r_eye`; 12 mouth-seal triangles disconnect upper/lower lips for an extruded dark weighted oral-cavity bag.
  - MHR's 72 sparse FACS expressions (`shape_vectors[45..116]`) drive all 15/16 KOTOR facial bones (including direct skinning of MHR's sculpted upper eyelids onto `eyellid`/`eyerlid`, dropping low-motion `f_lns_g`/`f_rns_g`).
  - Pruned `< 0.025` skin weights avoid stalling `meshopt` LOD simplification while keeping `< 200`-tri eyeballs/teeth/tongue untouched at LOD2.

## 2. Visual Verification (3 Refinement Rounds on Colab NVIDIA L4)

All 9 proof PNGs were rendered headless in `kjk-studio character` and visually inspected via `read_file`:
1. `s2_01_neutral_triptych.png` & `s2_02_neutral_closeup.png` — Front / 3/4 / profile & eye close-up on neutral studio stage.
2. `s2_03_danm14aa_triptych.png` & `s2_04_danm14aa_closeup.png` — Sunlit Dantooine Enclave courtyard (`danm14aa`): living pore detail, warm hemoglobin terminator scatter, soft `F0 = 0.028` oil highlights, balanced non-orange skin matching `p_bastilaba01`.
3. `s2_05_ebo_m12aa_triptych.png` — Ebon Hawk warm interior probes (`ebo_m12aa`).
4. `s2_06_compare_strip.png` — Same-camera side-by-side comparison vs stock 2003 Bastila in both `neutral` and `danm14aa`.
5. `s2_07_speech_visemes.png` — `talk` visemes (`t=0.00s, 0.23s, 0.37s, 0.47s`): watertight closed neutral lips, `~1.5 mm` upper-incisor visibility on mid vowels, clean wide vowel revealing teeth, dark oral cavity, and tongue with zero corner spikes.
6. `s2_08_blink_and_nape.png` — `tlknorm` animated gaze/lids, `camera preset nape` collar seam on `p_bastilaba`, and `character armor g_a_jedirobe01` neck integration.
7. `s2_09_lod0_vs_lod2_and_classic.png` — `LOD0` vs `LOD2` dialogue close-up stability + `lighting classic` diffuse-only check.

## 3. Licensing & Provenance

`mod_bastila_mhr/` ships `LICENSE-MHR.txt` (full Apache-2.0 text) and `NOTICE` recording MHR v1.2.2 `lod1.npz` / `rig.npz` SHA-256 hashes, modification statement, and MIT attribution for `skin_micro.rs` (`azakhary/humanoit`).
