# Slice 1 Implementation Plan (v2 — Post-Opus xhigh Audit)

> **Branch:** `feat/character-system-slice1-2` (off `origin/main` `a24884326`)  
> **Parent Plan:** [`docs/CHARACTER-SYSTEM-PLAN.md`](CHARACTER-SYSTEM-PLAN.md)  
> **Audit:** Incorporates all 28 findings from Opus 5.5 (`xhigh`) code review.

---

## Step 0 — Cherry-Pick Skin Foundation
- Cherry-pick `origin/feat/character-skin-sss` (`bd58ce3f1`) cleanly onto `feat/character-system-slice1-2`.

---

## Workstream A — `display.character_detail`, `display.texture_detail`, Whole-Mip Capping & Safe LOD Resolution

1. **Two honest graphics settings (`crates/game/src/settings.rs`, `crates/ui`):**
   - `display.character_detail` (`low | medium | high`, default `"high"`) — controls character `_lod1` / `_lod2` model selection.
   - `display.texture_detail` (`low | medium | high`, default `"high"`) — controls 3D scene diffuse & companion PBR mip-level caps (`High` = uncapped, `Medium` = diffuse `2048` / companion `1024`, `Low` = diffuse `1024` / companion `512`).
   - Both apply on the next area load (explicitly stated in help text), synced via atomics in `crates/game/src/scene.rs` (`set_character_detail`, `set_texture_detail`) at both `settings.rs:3703` (startup) and `settings.rs:3865` (on change).
   - Presets (`settings.rs:2249`): `classic` → `high`/`high` (Classic is a visual style, not a low-end tier), `low` → `low`/`low`, `medium` → `medium`/`medium`, `high` → `high`/`high`, `ultra` → `high`/`high`.
   - Bump array sizes: `DEFAULTS` (+2), `BUNDLED_GRAPHICS_KEYS` (+2), each preset bundle (+2), `QUALITY` rows (+2, fits within `COPIES = 17`), plus choice tables & strings in `crates/ui`. Note `refresh_preset` automatically updates saved Low/Medium files on first load.

2. **Whole-mip-only texture capping (`crates/asset_odyssey/src/texture.rs`, `crates/game/src/viewer.rs`):**
   - Add `TextureIr::cap_mips(&self, max_side: u32) -> Option<TextureIr>`: drops **only whole stored mip levels** while `width.max(height) > max_side && mips.len() > 1` and resulting BC dimensions remain multiples of 4. **Never** decodes BC to RGBA8 (a single-level 4K DXT1 stays untouched rather than bloating 2× into RGBA8!). Never call `fit_to_gpu` for quality capping.
   - Leave `viewer::texture_arc` and its `(LocationKey, Option<LocationKey>)` cache untouched so GUI, HUD, loading screens, Studio thumbnails, and weapon blade colors always stay full-resolution!
   - Apply `cap_mips` in `viewer::textures()` / `viewer::textures_incremental()` (`viewer.rs:3071`, `3197`) and companion loads (`3155`, `3276`), **skipping lightmaps and cube maps** (`!ir.cube && !is_lightmap`).

3. **Safe character `_lod1` / `_lod2` resolution (`crates/game/src/viewer.rs`, `crates/game/src/play.rs`, `crates/game/src/model_file.rs`):**
   - Keep each LOD's own MDL header name (so `loose_parts` cloth solver cache keyed by `ir.name` never collides with base vertex counts!).
   - Make `model_file::load` (`model_file.rs:41`) strip `_lod1`/`_lod2` suffix when looking up `models/<base>.toml`, and also support optional `[lod] lod1 = "..."` / `lod2 = "..."` in `models/<base>.toml` for base names > 11 chars (since `Resolver::find` truncates at 16 chars; `_lodN` suffix probing only runs when `base.len() <= 11`).
   - Resolve LOD names **once** into `look.body` and `look.head` in `place_look` (after `creature::align` and base-appearance fallback, BEFORE cloth setup at `viewer.rs:5078`!) AND at the top of `play::dress` (`play.rs:1749`) for player & party members.
   - If loading a LOD returns `Err` or `None` (corrupt/missing LOD), log a warning and fall back cleanly to the base model instead of aborting placement.

---

## Workstream B — `kjk mdl pack --lods` via `meshopt = "0.7"` (`crates/odyssey_mdl`, `crates/kjk`)

1. Add `meshopt = "0.7"` (MIT OR Apache-2.0, `deny.toml`-clean) to workspace `Cargo.toml` and `crates/odyssey_mdl/Cargo.toml`.
2. Add `--lods`, `--lod1-ratio`, `--lod2-ratio` to `kjk mdl pack`, plus `[lod]` sidecar overrides (`lod1_ratio`, `lod2_ratio`, `head_mode`, `lod2_keep_dangly` — default keeps dangly meshes unsimplified or lightly simplified without deleting skirts!).
3. Refuse any generated LOD stem `> 16` chars (unless explicit `<= 16`-char names are provided in `[lod]`); emit `models/<base>.toml` `[lod]` table when base > 11 chars.
4. Implement `simplify_prepared_mesh` in `crates/odyssey_mdl/src/mesh_ops.rs` called right after `pack.rs:335` (before cache optimizer, `partition_skin_mesh`, and `compute_tangent_basis`):
   - Snap UV-seam coincident vertices to exact identical positions before `meshopt` so `SimplifyOptions::LockBorder` locks true open borders (neck seam, wrists, ankles, hair edges) without locking interior UV seams.
   - Lock `&[bool]` vertices weighted to real facial speech/blink bones (verified from `face.rs`/`speech.rs`: `eyellid`, `eyerlid`, `f_um_g`, `f_llm_g`, `f_rlm_g`, `f_lmc_g`, `f_rmc_g`, `f_jaw_g`, `f_tonguetip_g`, `f_lns_g`, `f_rns_g`) and vertices with `dangly_constraint == 0.0`.
   - Attributes: `[nx, ny, nz, u, v]` (5 floats, stride 20 <= 256, attrs 5 <= 32 — asserted in Rust before calling C++!). Do not pass unsorted `w0..w3` as raw attributes.
   - Use `SimplifyOptions::LockBorder | SimplifyOptions::ErrorAbsolute` with metre error ceilings (`0.002 m` / `0.006 m` for heads; `0.005 m` / `0.015 m` for bodies). Preserve small sub-meshes `< 200` tris untouched.
   - Compact vertex buffers to only referenced indices (`meshopt` returns indices into existing vertices — no skin-weight renormalization or normal recomputation needed!).
   - Validate every LOD via `check_model(CheckMode::Replacement)` against the **LOD0 packed model** as reference (`0.000 mm` bone drift, `<= 16` bones/skin mesh, `dangly_fallback_vertices == 0`).

---

## Workstream C — Upgraded Real-Time Skin Shader (`crates/game_render/src/odyssey_skin.wesl` + `skin_micro.rs`)

1. **Constant `SKIN_MICRO` texture (`crates/game_render/src/skin_micro.rs`):**
   - Port Humanoit's 72-line MIT `scripts/skin/micro.mjs` (two-scale Voronoi sulci-cutis furrows + oriented pores with raised rims → `512×512` `Rgba8Unorm` with full 10-level box-filtered mip chain, ~1.4 MB VRAM, preserving LEADR second moment in `.a`, cached via `store` like `water_spectrum.rs`; add manual MIT attribution notice!).
   - Register `pub const SKIN_MICRO: Handle<Image> = uuid_handle!(...)` and insert into `Assets<Image>` at plugin startup beside `WATER_SPECTRUM` (`material.rs:520`).
   - Bind at `@binding(42) var skin_detail_texture: texture_2d<f32>` inside `@if(MATERIAL_MAPS)` (`MapsBound` in `material.rs`, `maps_entries()` grows 4 → 5), sampled with repeating linear-mipmap `water_spectrum_sampler` via **`textureSampleGrad`** (uniform control flow!).
2. **`MapParams` & TXI keys (`crates/game/src/material_maps.rs`, `odyssey_bindings.wesl`):**
   - Append `pub skin: Vec4` to `MapParams` in both Rust and WGSL (`x = skin_micro_scale` `[1..=80]` default `22.0`, `y = skin_micro_strength` `[0..=1.5]` default `0.42`, `z = skin_oil_roughness` `[0.12..=0.65]` default `0.28`, `w = skin_oil_strength` `[0..=1.5]` default `0.45`). Add the 4 new keys to `KEYS` with explicit clamp ranges (companion map TXIs & look files only).
   - **Zero `params.paint` in `AreaMaps::of` whenever `look.skin_sss > 0.0 || look.skin_sheen > 0.0`** — eliminates the default `clear_coat = 1.0` car-paint wax bug and removes the need for SSR overrides!
3. **Shader math (`crates/game_render/src/odyssey_skin.wesl`, registered in `crates/main_shader/src/lib.rs` `MODULES`):**
   - Track `skin_mask: f32` in its own private variable (independent of `skin_sss > 0` so `skin_sss 0, skin_sheen 0.5` still acts as skin!).
   - Enable `dp1/dp2/duv1/duv2` computation in `odyssey.wesl` whenever `maps.skin.y > 0.0` (under `@if(HAS_PAINT_COAT)` uniform test) even without `_n`.
   - Compute `fp`, `curv` (`clamp(length(fwidth(geom_normal)) / max(length(fwidth(world_pos)), 1e-4) * 0.035, 0.80, 1.25)`), and `textureSampleGrad(skin_detail_texture, water_spectrum_sampler, uv * maps.skin.x, duv1 * maps.skin.x, duv2 * maps.skin.x)` **outside per-pixel branches** (branching ONLY on uniform `maps.glow.z > 0.0 || maps.glow.w > 0.0`) so naga strict validation passes 100%!
   - Perturb specular `shade_normal` using the exact cotangent tangent frame from `odyssey_material_maps.wesl:79-95`, and apply Toksvig/LEADR roughness variance in roughness-fourth space: `r' = pow(r^4 + 2.0 * variance, 0.25)`.
   - **Energy-conserving `F0 = 0.028` dual-lobe skin specular (`skin_spec`):** `mix(primary_ggx, oil_ggx, clamp(0.15 * maps.skin.w, 0.0, 0.5))` (no >1.0 energy blowup!).
   - **`skin_sheen`:** Compute using macro `_n` normal (BEFORE tiled micro-normal perturbation so silhouette rim does not sparkle!), gated by directional lighting `direct_luma = dot(max(diffuse_sum + sun_direct, vec3(0.0)), LUMA)` (`smoothstep(0.04, 0.30, direct_luma)`).
   - **Curvature-aware SSS + warm probe fill:** Scale hemoglobin terminator scatter & backlit translucency by `curv` (`0.80..1.25`); on probe-lit interiors (`from_probes`), tint the shadow side warmly using `shadow_factor = clamp(1.0 - dot(area_ambient, LUMA), 0.0, 1.0)`.
   - Verify naga validation of the skin variant (`MATERIAL_MAPS`, `HAS_PAINT_COAT`, `HAS_PBR_RM_TEX`, `ENHANCED_LIGHTING`).

---

## Workstream D — `kjk-studio` Slice 1 QA Ergonomics (`crates/kjk_studio`)

1. Add `image.workspace = true` to `crates/kjk_studio/Cargo.toml`.
2. Add `lod high|med|low|auto` command + UI buttons to `character.rs`: updates `scene::set_character_detail` & `scene::set_texture_detail`, marks **all** character textures dirty so `textures_incremental` re-caps them, triggers `PendingAction::CharacterOnly`, and reports `lod` + `texture_bytes` in `CharacterStats` / `live.json` / HUD.
3. Add `["shot", "triptych", rest @ ..]` arm **before** `["shot", rest @ ..]` in `agent.rs`: routes into a stateful `TriptychCapture` on `CharacterState` keeping `cs.is_busy() == true` until all 3 panel PNGs (`yaw+0°`, `yaw+35°`, `yaw+90°`) are **written to disk** (`pictures.outcome`), stitches them into a `W × H` PNG (`W/3 × H` per panel, default `1536×512`), restores the prior camera pose, and reports completion in `live.json`.

---

## Verification & Proof Gates (All Required Before Moving to Slice 2)
- All 11 new unit/integration tests recommended by Opus (GUI uncapped under Low, single-level BC never bloats, 11/12/16-char LOD probing, `model_file::load` + `speech.rs` on `_lod2`, `play::dress` LOD + cloth head match, corrupt LOD fallback, all settings preset invariants, naga skin variant validation, UV-seam coincidence after `meshopt`, `lod low` + `shot triptych` batch ordering).
- `kjk sim probes --only "shader bounds,system shaders"` + `cargo deny check` + `cargo xtask publish-check` on Colab.
- 20-character crowd benchmark (`High` vs `Medium` vs `Low`: tris, `texture_bytes`, frame time) on Colab NVIDIA L4.
- Visual proof PNGs inspected directly via `read_file`: skin before/after close-up triptychs (neutral studio + real KOTOR module stages) AND LOD0 vs LOD1 vs LOD2 (including LOD2 dialogue close-up!) + Enhanced vs Legacy Graphics.
