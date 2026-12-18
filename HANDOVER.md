# Character System Handover (`feat/character-system-slice1-2`)

> Temporary handover document for continuing on Windows 10 desktop PC. Remove before merging to `main`.

## 1. Current Goal (Where We Left Off)
Get a **clean, clothes-free MPFB2 naked mannequin** (Female `1.70 m` on `--appearance 4` Bastila `p_bastilah`/`p_bastilaba`, and Male `1.78 m` on `--appearance 6` Carth `p_carthh`/`p_carthba`) rendering cleanly **live inside `kjk-studio`** so the user can orbit, inspect skin/eyes/rigging/lighting, and evaluate the look and feel before layering real artist-made clothing or hair assets.

## 2. Explicit User Decisions & Constraints
- **Ditch clothes for now:** *"Just ditch the clothes, and let's focus on getting a naked mannequin working."*
- **Ditch programmatic hair (curves & hair cards):** User explicitly rejected iterative programmatic Blender hair-curve grooming and procedural hair-card ribbon placement (*"unsustainable iterative loop"*). Keep stock matte MPFB2 `ponytail01` (F) / `short02` (M) as temporary placeholders (`roughness ~0.74`) until real artist-made game hair-card packs are dropped in later.
- **Test live in `kjk-studio` locally:** User wants to orbit and feel the real engine render on desktop GPU (moving off slow Colab CPU builds to Windows 10 desktop).
- **Visual honesty:** Always inspect headless/live screenshots before claiming a visual fix worked.

## 3. Branch State (`feat/character-system-slice1-2`)
Latest commits on `origin/feat/character-system-slice1-2`:
- `d6757a1fb` — Cross-platform MPFB2 naked mannequin scripts (`tools/mpfb_mannequin/`) + `Cargo.lock` update.
- `488385dc9` — Phase 3 parametric generator (`crates/character_gen/`), equipment fitter, cloth cap, Studio builder. *(Note: Phase 3 procedural clothes/clay-looking body prototype was visually roasted by Claude Opus and superseded by the MPFB2 + 4K Lee Perry-Smith scanned skin pipeline below.)*
- `14eeeb1ea` — Slice 2 MHR single-face kill-test (`tools/mhr_killtest/`).
- `715ccd488` / `5298abd7f` — Slice 1: `odyssey_skin.wesl` (subsurface wrap shading, grazing sheen, LEADR micro-pores, dual-lobe sebum oil specular), meshopt LODs, detail tiers, Studio QA.

## 4. What Already Works & Verified Fixes
During our first live local `kjk-studio` test on macOS Metal, **KOTOR body/head alignment and `pause1` skeletal animation ALREADY worked cleanly** (MPFB2 torso, arms, hands, hips, legs, and ponytail posed cleanly with zero twisted joints). That test uncovered **3 exact visual bugs**, all now diagnosed and fixed:

1. **Bug 1 — Head skin was invisible (`stuck=["opaque_mesh_pipeline"]`):**
   - **Cause:** Stale shared `target/` skipped regenerating `main_shader_modules.rs`, so `kjk::odyssey_skin` wasn't embedded in `kjk-studio`. Every mesh with `_rm` `alpha < 255` stalled on pipeline creation.
   - **Fix (VERIFIED on Metal):** Freshly building `main_shader` + `game_render` (`cargo clean --release -p main_shader -p game_render` if reusing an older `target/`) embeds `odyssey_skin.wesl`. Verified via headless `kjk-studio --shot`: **67/67 pipelines ready, 0 failed**, face renders with warm realistic SSS skin!
2. **Bug 2 — Body showed retail 2003 Bastila jumpsuit misaligned across MPFB2 UVs:**
   - **Cause:** `crates/game/src/viewer.rs` (`viewer::retexture`) unconditionally overwrites body mesh bitmaps with `appearance.2da`'s `texa` (`p_bastilaba01` for Bastila, `p_carthba01` for Carth).
   - **Fix (in `tools/mpfb_mannequin/build_mpfb_mannequin_mod.py`):** Ditched clothes; exported a single clean naked MPFB2 body mesh (`mpfb_body_skin`) and copied our compiled 2K Lee Perry-Smith skin triplet (`diffuse`, `_n`, `_rm` with `odyssey_skin.wesl` TXI) to BOTH `mpfbf_skin`/`mpfbm_skin` AND `p_bastilaba01`/`p_carthba01`. Zero engine edits needed.
3. **Bug 3 — Eyeballs rendered pitch black (`eyela` / `eyera`):**
   - **Cause (twofold):** (a) `eyes/high-poly/high-poly.mhclo` has a double-shell transparent outer cornea that turns opaque black in `dxt1`, and (b) the old script hardcoded `eyes/materials/bluegreen.mhmat` which didn't match the asset pack path, causing `compile_simple_pbr_tpc` to silently fall back to solid dark brown `(0.10, 0.07, 0.05)`.
   - **Fix (in `tools/mpfb_mannequin/build_mpfb_mannequin_mod.py`):** Switched to single-shell `eyes/low-poly/low-poly.mhclo`, added `discover_eye_mhmat()` with `require_texture=True` (hard error if missing), and composites eye diffuse over warm sclera white (`flatten_white_bg=True`) with glossy wet `_rm` (`roughness = 0.06`, `alpha = 255`).
4. **Bonus cleanup — Neck seam:**
   - Changed body/head split in `build_mpfb_mannequin_mod.py` from a 14 mm overlapping collar to an exact non-overlapping triangle partition at `neck_y` (`cy < neck_y` body, `cy >= neck_y` head) to prevent neck Z-fighting.

## 5. Ready-to-Run Scripts (`tools/mpfb_mannequin/`)
All scripts are cross-platform (Windows 10, Linux, macOS) and configured via env vars (`MPFB_WORK_DIR`, `KJK_BIN`, `KJK_K1_DIR`, `MPFB_MOD_OUT`):
- `tools/mpfb_mannequin/README.md` — full PowerShell quickstart.
- `tools/mpfb_mannequin/bake_lps_skin.py` — bakes Lee Perry-Smith 4K scan (`CC-BY 3.0`: `bump.png`, `lambertian.jpg`, `Map-SPEC.jpg`, coverage mask) onto MPFB2 UV.
- `tools/mpfb_mannequin/postprocess_lps_skin.py` — computes 16-bit high-pass facial pores, dermis mottling, softened face mask, and seamless 1K body pore tile.
- `tools/mpfb_mannequin/build_mpfb_mannequin_mod.py` — generates Female + Male MPFB2 mannequins, transfers KOTOR retail skinning weights via KD-tree, compiles 2K skin/eye/hair/brow/lash/teeth/tongue TPCs via `kjk mdl tex`, and packs `p_bastilaba`/`p_bastilah`/`p_carthba`/`p_carthh` via `kjk mdl pack --preserve-skeleton --auto-split-skin --optimize-cache --lods`.

## 6. Exact Next Steps on Windows 10
1. **Build `kjk` and `kjk-studio`:**
   ```powershell
   cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
   ```
   *(Important: the CLI binary is `-p launcher --bin kjk`, NOT `-p kjk`.)*
2. **Download MPFB2 + CC0 packs (`makehuman_system_assets`, `skins01`, `eyebrows01`, `eyelashes01`, `hair01`) + Lee Perry-Smith 4K scan** into `tools\mpfb_mannequin\work_mpfb\` (exact PowerShell commands are in `tools/mpfb_mannequin/README.md`).
3. **Run the 3 Python steps** (`bake_lps_skin.py` -> `postprocess_lps_skin.py` -> `build_mpfb_mannequin_mod.py`).
4. **Pre-flight headless verification BEFORE handing to the user:**
   ```powershell
   .\target\release\kjk-studio.exe character k1 --appearance 4 --mod "$WORK\mod_mpfb_mannequin" --lighting enhanced --headless --size 800x800 --shot female_check.png
   .\target\release\kjk-studio.exe character k1 --appearance 6 --mod "$WORK\mod_mpfb_mannequin" --lighting enhanced --headless --size 800x800 --shot male_check.png
   ```
   Inspect both PNGs and verify:
   - `0` failed/stuck pipelines in log (`odyssey_skin.wesl` active on both head AND body).
   - Smooth, seamless neck transition (no gap, no color step, no Z-fighting).
   - Bright, properly UV-mapped wet eyes (NOT black, iris centered — if `eyes/low-poly` UVs are offset/rotated, adjust before showing the user!).
   - Clean naked mannequin body wrapping (ZERO retail Bastila/Carth texture bleed).
   - Check teeth/mouth closure in `pause1` and `tlknorm` clips (make sure teeth don't poke through closed lips).
5. **Launch interactive `kjk-studio.exe`** for the user to orbit & feel live:
   ```powershell
   .\target\release\kjk-studio.exe character k1 --appearance 4 --mod "$WORK\mod_mpfb_mannequin" --lighting enhanced
   ```

## 7. Known Gotchas & Dead Ends (Do NOT Repeat)
- **Never write procedural Python hair cards or Blender hair-curve grooming scripts** — user explicitly vetoed this loop.
- **Never give hair a glossy Principled BSDF / low roughness (`0.36`)** — produces a polished-boot shine. Keep hair matte (`roughness ~0.74`).
- **Never use `conform_equipment` / outward-extruded body shells as clothing** — turns hands into mittens and feet into socks. Future clothing must be real tailored meshes.
- **Studio UI minor bug (low priority, noted during test):** Clicking LOD/Triptych buttons in Studio UI emitted `edit lod low` / `edit shot triptych` -> `Unknown edit command` in logs. Only fix if the user asks.
- **Skin tone note:** MakeHuman's `young_caucasian_female2` is slightly pale/cool out of the box; `compile_skin_pbr_tpc` already applies warm RGB balancing (`* 0.87, * 0.83, * 0.80` + 1.12x sat) and `odyssey_skin.wesl` TXI (`skin_sss 0.62; skin_sheen 0.30; skin_micro_scale 24.0; skin_micro_strength 0.38; skin_oil_roughness 0.28; skin_oil_strength 0.44`). Tune these live in Studio with the user once the naked mannequin looks clean!
