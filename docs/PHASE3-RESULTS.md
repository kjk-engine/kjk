# Phase 3 Results — Parametric Character Generator, Equipment Fitting, Crowd Cloth Budget & Studio Builder

**Status:** COMPLETE  
**Branch:** `feat/character-system-slice1-2`  
**Plan:** [PHASE3-PLAN.md](PHASE3-PLAN.md) (v2, incorporating all 5 Critical, 15 Major, and 7 Minor review findings)

---

## 1. Deliverables Summary

### Workstream A — Parametric Character Generator (`crates/character_gen/` + `crates/kjk/src/cli_char.rs`)
- **`.mhrpack` v2 binary codec (`MHRPACK2`):** Bounded LZ4 decompression (`<= 256 MiB`), topology BLAKE3 digest, MHR v1.2.2 LOD1 vertex/face count guard (`18,439` / `36,874`), SHA-256 + BLAKE3 provenance of `lod1.npz` and `rig.npz`, and a pure-Rust hardened ZIP/ZIP64/DEFLATE/NPY importer (`allow_pickle=False` contract enforced — rejects object/pickle dtypes).
- **Real Meta MHR v1.2.2 packing:** `kjk char pack-mhr --mhr-dir /content/mhr_audit --out mhr_v122_lod1.mhrpack` packed real MHR v1.2.2 (`18,439` verts, `36,874` tris, `19,455` UVs, `45` identity + `72` expression vectors, `127` joints) into a **`7.40 MB`** `.mhrpack`.
- **Head generator (`crates/character_gen/src/head.rs`):** Pure-Rust MHR identity + relaxed eyelid evaluation, FACS-guided `<= 16`-bone KOTOR skinning (`eyellid`/`eyerlid` weighted directly, `f_lns_g`/`f_rns_g` omitted so faces never trigger `--auto-split-skin`), opened eye sockets + duplicated-UV oral cavity bag, neck-ring freeze (`0.0000 mm` collar drift across all presets), `< 200`-tri procedural eyes/teeth/tongue, and modular hair (`full`, `under_hood`, `hidden`; `ponytail`, `short_crop`, `bob`, `buzz`).
- **Shared crowd skin palette & starter textures (`crates/character_gen/src/textures.rs`):** 8-swatch shared skin texture stems (`c_skn_01`..`c_skn_08`) with exact probed MHR facial UV landmark alignment, `_rm.a = 0` on skin and `_rm.a = 255` on non-skin (brows, lashes, beard, mouth bag, hair, eyes, teeth, robes, armor), embedded Apache-2.0 `LICENSE-MHR.txt` + `NOTICE`, and idempotent `models/<name>.toml` upsert.
- **CLI surface:** `kjk char pack-mhr`, `kjk char gen`, `kjk char controls`, and `kjk equip bind`.

### Workstream B — Modular Equipment Fitting & Starter Kit (`crates/character_gen/src/{body.rs, equip.rs}`)
- **Track A preserved-skeleton body fitter (`body.rs`):** Evaluates MHR body identity (`slim`, `athletic`, `broad`, `stocky`, `heavy`, `bastila`), matches horizontal shoulder span (`lbicep_g <-> rbicep_g`) to the reference KOTOR skeleton, auto-detects left/right X-sign against `lthigh_g`/`rthigh_g`, and maps all 127 MHR joints (including `*_transversetarsal` midfoot joints and spatial elevation fallback) onto KOTOR body bones with zero unmapped limb vertices.
- **Starter Jedi Robe & Republic Armor (`equip.rs`):**
  - Conformed solid watertight body shell (`>= 2.0 mm` guaranteed clearance; `4.275 mm` on Robe, `5.500 mm` on Armor) compatible with planar dismemberment (`ragdoll::slice::slice_mesh`).
  - Flared skinned Jedi Robe skirt (`robe_skirt`, `168` welded vertices, pelvis-locked waist ring, `loose_wear` native on `pfbj*`/`pmbj*` robes) + compact root-pinned belt sash (`robe_sash`, `60` dangly vertices, C² quintic constraints, `0` dangly fallbacks).
  - Packed with `--preserve-skeleton --optimize-cache --auto-split-skin --lods` (`LOD0/LOD1/LOD2`, `0.0000 mm` bone drift).

### Workstream C — Global `loose_wear` Crowd Cap & Severing Integration (`crates/game/src/loose_parts.rs`, `crates/game_effects/src/severing.rs`, `crates/ui/src/strings.rs`)
- Global simulated cloth body cap per quality tier (`Off = 0`, `Low = 4`, `Medium = 6`, `High = 12`) with `TIER_MARGIN` hysteresis and distance priority.
- Players are **never** capped (even in 64-seat co-op).
- Demoted bodies stop stepping immediately via `Turned::blend_keep` so active `jobs.len()` never exceeds the cap while smoothly blending back to skinned pose.
- `Solving::skirt_open_mask` wired into `crates/game_effects/src/severing.rs` so capped robe NPCs still receive `open_verts` on waist cuts instead of a solid lid.
- Updated `CLOTH_HELP` string in `crates/ui/src/strings.rs`.

### Workstream D — `kjk-studio` Live Character Builder (`crates/kjk_studio/src/{character.rs, agent.rs, ui.rs, lib.rs}`)
- Synchronous `KJK_EDITOR_LINK` commands: `char controls`, `char preset`, `char set`, `char equip`, `char mhr`, and `char export` (with `.kjk_char_gen.json` overwrite safety guard, `character.builder` state reported in `live.json`, and live VFS remount + viewport reload).
- Live Studio Character panel in `crates/kjk_studio/src/ui.rs`.

---

## 2. Verification & Test Gates (Colab NVIDIA L4)

| Gate | Command | Result |
|---|---|---|
| Release build | `cargo build --release -p launcher -p studio` | **PASS** (0 errors, 0 warnings in workspace crates) |
| Phase 3 approved tests | `cargo test --release -p approved_tests --test character_phase3` | **PASS** (6/6 passed) |
| Phase 3 rig tests | `cargo test --release -p approved_tests --features rig --test character_phase3_rig` | **PASS** (2/2 passed) |
| Slice 1 regression tests | `cargo test --release -p approved_tests --features rig --test character_slice1` | **PASS** (5/5 passed) |
| Clippy (`-D warnings`) | `cargo clippy --release -p character_gen -p kjk -p kjk_studio -p game -p game_effects -p ui -p odyssey_mdl -- -D warnings` | **PASS** |
| Formatting | `cargo fmt --all -- --check` | **PASS** |
| Publish hygiene | `cargo xtask publish-check` | **PASS** (0 findings) |

### Real-MHR v1.2.2 End-to-End CLI + Headless Studio Metrics (`capture_phase3.py`)
- **7 Heads (`slim`, `athletic`, `broad`, `stocky`, `heavy`, `under_hood`, `hidden`):** all `max_bone_drift_mm = 0.0`, `max_skin_bones = 15`, `dangly_fallback_vertices = 0`, `lod_count = 2`, passed standalone `kjk mdl check replacement`.
- **5 Jedi Robes (`pfbj_p00..04`):** all `min_clearance_mm = 4.275 mm`, `dangly_vertices = 60`, `max_bone_drift_mm = 0.0`, `max_skin_bones = 16`, `skin_splits = 1`, `dangly_fallback_vertices = 0`, `lod_count = 2`, passed `kjk mdl check replacement`.
- **5 Republic Armors (`pfbm_p00..04`):** all `min_clearance_mm = 5.500 mm`, `dangly_vertices = 0`, `max_bone_drift_mm = 0.0`, `max_skin_bones = 16`, `skin_splits = 1`, `dangly_fallback_vertices = 0`, `lod_count = 2`, passed `kjk mdl check replacement`.
- **Live `KJK_EDITOR_LINK` session:** `char controls` -> `char preset athletic` -> `char set build 0.35` -> `char set cheekbones 0.65` -> `char set skin_swatch golden_brown` -> `char set eye_color sith_gold` -> guarded rejection of `char set build 99.0` (`build must be in -1..=1, got 99`) -> `char equip armor full` -> `char export` (`drift=0.0000mm`, `clearance=5.5mm`, `lods=2`).

### Visual Polish Rounds (Inspected via Headless `kjk-studio` PNGs)
1. **Round 1 -> Round 2:** Fixed A-pose arm vertices inflating `robe_skirt` width (`p[0].abs() < 0.26` filter + pelvis-pinned waist ring), fixed midfoot `*_transversetarsal` joints falling through to `pelvis_g` (eliminated foot stretching across all bodies), removed double-scaling of `build`/`athletic`, calibrated relaxed upper eyelids + eyeball seating, upgraded Jedi Robe linen weave & Republic Armor satin-painted durasteel materials, and replaced Unicode em-dashes in capture strip banners.
2. **Round 2 -> Round 3:** Probed exact remapped MHR v1.2.2 head UV landmarks (`brows v=0.212`, `eyes v=0.295`, `nostrils v=0.457`, `lips v=0.565`) so brows, lash lines, nostrils, and lips align accurately on every generated head, and matched MHR body shoulder span to reference `lbicep_g <-> rbicep_g`.
