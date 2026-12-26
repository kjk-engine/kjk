# Phase 3 Implementation Plan (v2 — Post-Opus `xhigh` Review)

> **Branch:** `feat/character-system-slice1-2`  
> **Parent Plan:** [`docs/CHARACTER-SYSTEM-PLAN.md`](CHARACTER-SYSTEM-PLAN.md)  
> **Prerequisites:** Slice 1 (`715ccd488`) + Slice 2 MHR Kill-Test (`14eeeb1ea`, **TECHNICAL GO**)  
> **Plan Review Incorporated:** All 5 Critical (`C1–C5`), 15 Major (`M1–M15`), and 7 Minor (`m1–m7`) findings from the Opus 5.5 `xhigh` review are incorporated below.

---

## 1. Objective & Deliverables

Build the production Rust character generation, equipment conforming, crowd cloth budget, and Studio builder pipeline proven by Slices 1–2, adding **zero** new external crates (reusing only workspace dependencies: `odyssey_mdl`, `fmt_odyssey`, `asset_odyssey`, `glam`, `image`, `lz4_flex`, `miniz_oxide`, `blake3`, `serde`, `serde_json`, `toml_edit`, `loose_wear`, `ragdoll`):

1. **Workstream A — `crates/character_gen` (Pure-Rust Parametric MHR Evaluator & `.char.toml` Generator) + `kjk char` CLI (`crates/kjk/src/cli_char.rs`):**
   - Binary MHR template pack format (`.mhrpack` — `MHRPACK2` header + bounded `lz4_flex` decompression `<= 256 MiB`, MHR version tag `"mhr-1.2.2"` / `"synthetic-v1"`, topology `blake3` hash of `faces` + `texcoord_faces`, enforced `18,439` verts / `36,874` faces for real MHR v1.2.2, plus BOTH **SHA-256** and **BLAKE3** provenance hashes of `lod1.npz` & `rig.npz`), created directly from `lod1.npz` + `rig.npz` via a hardened pure-Rust ZIP/ZIP64/DEFLATE/NPY reader (`|i1`, `|u1`, `<i2`, `<u2`, `<i4`, `<u4`, `<i8`, `<u8`, `<f4`, `<f8`, `<U*`, `|S*`, bounded `decompress_to_vec_with_limit`).
   - Strict `.char.toml` recipe schema (`CharacterRecipe`): rejects unknown keys, validates `game` (`"k1" | "tsl"`), validates `name` (`1..=16` `[a-zA-Z0-9_]`), rejects non-finite/out-of-range floats (`hair_rgb` included), formats floats at 6 decimals for exact round-trip, provides 8-swatch shared crowd skin palette (`c_skn_01..08`, deterministic fixed crowd textures), 5 eye presets, 4 hair styles + `hair_mode = "full" | "under_hood" | "hidden"`.
   - **Track A Preserved-Skeleton Proportions (`C3`):** On Track A `.mdl` (`--preserve-skeleton`), vertical limb bone lengths stay locked (`0%` limb-length drift). The 5 proof body archetypes vary **girth, shoulder taper, and torso mass** (`slim`, `athletic`, `broad`, `stocky`, `heavy`, plus hero preset `bastila`; `tall`/`short` accepted as aliases with limb lengths locked on Track A, full height scaling deferred to Track B / Phase 4).
   - **Neck-Ring Freeze (`M12`):** Both `head.rs` and `body.rs` smoothly lock the collar seam ring to the neutral template so ANY parametric head meets ANY body at `headhook` within `< 0.1 mm` (`neck_join()`).
   - **Correct glTF `_KOTOR_CONSTRAINT` Normalization (`C4`):** `glb_out.rs` divides Odyssey `0..=255` constraints by `255.0` into glTF `0.0..=1.0` so `odyssey_mdl::pack_file` round-trips intermediate constraints verbatim (verified by an approved test).
   - **Complete Sidecar & Provenance (`M9`, `M15`):** Copies reference `supermodel`, `classification`, `subclassification`, `affected_by_fog`, and `anim_scale`; auto-clamps `[lod]` names to `<= 16` chars when `stem.len() > 11`; merges `[eyelids]` and `[speech] coarticulation = true` into `models/<name>.toml` via `toml_edit` without duplicating tables; ALWAYS emits embedded Apache-2.0 `LICENSE-MHR.txt` + `NOTICE` (recording SHA-256 + BLAKE3 + MIT `skin_micro.rs` notice).
   - **CLI Placement (`C2`):** Lives in `crates/kjk/src/cli_char.rs` (wired into `crates/kjk/src/lib.rs`, leaving `crates/launcher` untouched):
     - `kjk char pack-mhr --mhr-dir <dir> --out <file.mhrpack> [--json]`
     - `kjk char gen [<recipe.char.toml> | --preset <name>] --mhr <file.mhrpack> --reference <ref.mdl> --out <mod_dir> [--no-lods] [--json]`
     - `kjk char controls [--json]`
     - `kjk equip bind [<manifest.kjkequip.toml> | --starter robe|armor] --preset <name> --mhr <file.mhrpack> --reference <ref_body.mdl> --out <mod_dir> [--no-lods] [--json]`

2. **Workstream B — Equipment Fitting Proof Slice (`.kjkequip.toml` + `kjk equip bind` + `loose_wear` + Dismemberment & Mod-Compat Gates):**
   - **Pure-Rust Conformer Decision (`M13`):** Phase 3 implements the deterministic pure-Rust surface conformer in `crates/character_gen/src/equip.rs` directly (zero Blender runtime dependency for users/CI/Colab) while keeping `.kjkequip.toml` compatible with artist-authored `.glb` garments.
   - **Starter Jedi Robe (`pfbj_r01` / `pfbj_*`, `M5` + `m5`):**
     - Uses the `pfbj*` prefix so `loose_wear::model::has_legs_skirt` recognizes and simulates the flared skinned `robe_skirt` (`pelvis_g` + `lthigh_g`/`rthigh_g` + `lshin_g`/`rshin_g`, `168` welded verts `<= 300` particle budget, zero thigh poke-through in clips or physics!) natively!
     - Uses Odyssey `dangly` ONLY for the compact root-pinned belt tabard/sash (`robe_sash`, `60` verts `<= 300`, `dangly_fallback_vertices == 0`, verified intermediate constraints).
   - **Starter Republic Armor (`pfbm_a01` / `pfbm_*`):** Sculpted cuirass/pauldrons/vambraces/greaves over solid closed torso & limb shells (`>= 2.0 mm` clearance everywhere).
   - **5-Body Proof Slice:** Conforms BOTH Jedi Robe and Republic Armor across all 5 Track A body archetypes (`slim`, `athletic`, `broad`, `stocky`, `heavy`) with `--preserve-skeleton --auto-split-skin --optimize-cache --lods` and `kjk mdl check replacement` (`0.0000 mm` bone drift, `0` errors).
   - **Real Dismemberment Gate (`M4`):** Runs `ragdoll::slice::slice_mesh` directly on the **packed `.mdl`** converted to Game Z-up metres (`asset_odyssey::model::ModelIr`), with bone-side classification matching `severing.rs`, verifying solid limb cuts produce non-hollow watertight caps AND open-cloth robe skirt cuts produce zero solid lid.
   - **Real `loose_wear` Gate (`M5`, `M6`):** Instantiates `loose_wear::model::Model::new` on the packed `pfbj*` Jedi Robe and checks real `Pattern::particles() <= 300`.

3. **Workstream C — Global `loose_wear` Active-Character Crowd Cap + Capped-Skirt Severing Fix (`M1`, `M2`, `M3`, `crates/game/src/loose_parts.rs`, `crates/ui/src/strings.rs`, `crates/game_effects/src/severing.rs`):**
   - Players are **NEVER** capped (even in 64-seat co-op; `M2`).
   - NPC cap: `Off = 0`, `Low = 4` (players only), `Medium = 6` total active, `High = 12` total active (`TIER_MARGIN` hysteresis bonus prevents frame-to-frame thrashing).
   - **Strict Job Budget (`M1`):** Demoted bodies (`Tier::Animated`) stop stepping immediately (`enter()` returns `false` so `jobs.len()` never exceeds cap!) and smoothly settle from their last solved pose via `Turned::blend_keep(self.weight)` over `BLEND_SECONDS = 0.25 s`.
   - **Capped Robe Waist Cut Fix (`M3`):** `Solving` retains `skirt_wearers` (`Wearer` for every spawned robe wearer) and exposes `skirt_open_mask(...)`, used by `crates/game_effects/src/severing.rs` when `cloth_info` is `None` so capped/Off/Low robe NPCs NEVER get a solid lid on waist cuts.
   - Updated `CLOTH_HELP` in `crates/ui/src/strings.rs` and module docs in `loose_parts.rs` to match exact caps.

4. **Workstream D — `KJK_EDITOR_LINK` Character Builder Commands (`M10`, `M11`, `m4`, `crates/kjk_studio`):**
   - Synchronous validation in `agent.rs` (`run_builder_command` runs in `run_inbox`, recording errors on `link_state` and writing exact answers immediately to `live.json`):
     - `char controls` — writes `char_controls.json` with schema + active recipe.
     - `char preset <slim|athletic|broad|stocky|heavy|bastila>` — applies preset.
     - `char set <param> <value>` — validates/updates control bounds (rejects unknown/out-of-range with explicit errors!).
     - `char equip <robe|armor|none> [full|under_hood|hidden]` — updates active starter equipment & hair mode.
     - `char mhr <path>` — sets `.mhrpack` path.
     - `char export <out_mod_dir> [mhrpack]` — refuses to overwrite hand-authored mods lacking `.kjk_char_gen.json` (`M11`), exports head (+ optional fitted equipment + LODs + `recipe.char.toml` + `NOTICE` + `LICENSE-MHR.txt`), remounts into live VFS, and hot-reloads the viewport.
   - Exposes `character.builder` summary in `live.json` (`m4`).

---

## 2. Test Architecture (`C1`, `M14`)

Zero `#[test]` / `#[cfg(test)]` / `mod tests` outside `crates/approved_tests` (strict `cargo xtask publish-check` compliance!):

1. **`crates/approved_tests/tests/character_phase3.rs` (default CI features, no `rig`):**
   - `.char.toml` & `.kjkequip.toml` round-trip, strict unknown-key / bounds / NaN / invalid-name rejection, 8-swatch shared palette checks.
   - `.mhrpack` binary round-trip + topology hash check + ZIP64/DEFLATE `.npz` reader test.
   - Dangly `_KOTOR_CONSTRAINT` round-trip check verifying intermediate values (`0`, `64`, `128`, `255`) survive pack (`C4`).
   - Neck-ring freeze check verifying mismatched head/body presets meet within `< 0.1 mm` (`M12`).
   - Synthetic KOTOR head + body skeleton generation (`<= 16` bones, `0.0000 mm` drift, `models/<name>.toml` upsert idempotency, embedded Apache-2.0 `LICENSE-MHR.txt` + SHA-256 `NOTICE`).
   - **5-Body Equipment Proof Slice** (`slim`, `athletic`, `broad`, `stocky`, `heavy` × Jedi Robe + Republic Armor): clearance `>= 2.0 mm`, `dangly_vertices <= 300`, `dangly_fallback_vertices == 0`, `0.0000 mm` drift, LOD1/LOD2 valid, AND `loose_wear::model::Model::new` particle count `<= 300` (`M5`, `M6`).
   - **Packed-MDL Dismemberment Gate (`M4`):** Slices packed Republic Armor limbs and Jedi Robe skirt in Game Z-up via `ragdoll::slice::slice_mesh` with proper bone sides — watertight positive-area single cap on solid limbs, zero solid lid on open-cloth robe skirt.
2. **`crates/approved_tests/tests/character_phase3_rig.rs` (`required-features = ["rig"]`):**
   - `kjk_game::loose_parts` 20-character crowd cap (`Off`/`Low`/`Medium`/`High`, 64-seat co-op player exemption, `TIER_MARGIN` hysteresis, strict active count).
   - VFS mod-compatibility gate: mounts a generated Phase 3 character mod alongside a vanilla armor retexture override + `heads.2da`/`appearance.2da` override mod + `kjk_game::model_file::load` ownership isolation.

---

## 3. Verification & Visual Proof Plan (Colab NVIDIA L4)

1. Verify real MHR v1.2.2 `/content/mhr_audit/{lod1.npz, rig.npz}` array dtypes/shapes (`M7`) and run `kjk char pack-mhr` -> `/content/phase3_proof/mhr_v122_lod1.mhrpack`.
2. Build `cargo build --release -p launcher -p studio` and run:
   - `cargo test --release -p approved_tests --test character_phase3`
   - `cargo test --release -p approved_tests --features rig --test character_phase3_rig --test character_slice1`
   - `cargo xtask publish-check`
   - `cargo clippy --release -p character_gen -p kjk -p kjk_studio -p game -p game_effects -p ui -- -D warnings`
3. Run real-MHR CLI end-to-end across all 5 body archetypes (`slim`, `athletic`, `broad`, `stocky`, `heavy`) × Jedi Robe + Republic Armor + `kjk mdl check replacement`.
4. Capture & inspect EVERY visual proof PNG via `read_file`:
   - `p3_01_five_bodies_robe.png` (5-panel `slim | athletic | broad | stocky | heavy` wearing Jedi Robe)
   - `p3_02_five_bodies_armor.png` (5-panel `slim | athletic | broad | stocky | heavy` wearing Republic Armor)
   - `p3_03_heads_palette_strip.png` (4 distinct `kjk char gen` heads sharing crowd skin palette + `under_hood` & `hidden` hair modes)
   - `p3_04_studio_builder_export.png` (live `KJK_EDITOR_LINK` `char controls` → `char preset` → `char set` → `char equip` → `char export` render in `kjk-studio`)
5. Run `cargo fmt --all -- --check`, commit Phase 3 cleanly, `kjk-colab save-cache --gpu -s char-sys-gpu`, and **`kjk-colab stop --gpu -s char-sys-gpu`**.
