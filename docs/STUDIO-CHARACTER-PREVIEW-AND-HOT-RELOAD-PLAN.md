# Plan: `kjk-studio` Live Asset Hot-Reload & Character Preview Mode (v2 — Audited)

> **Goal:** Eliminate cold-boot asset iteration loops (`472` cold `kjk` boots on Bastila) by adding **live asset hot-reload** (`.mdl`/`.mdx`, `.tpc`/`.tga`/`.txi`, `models/<head>.toml`, `.2da`) and a dedicated **Character Preview & Equipment Mannequin Mode** to `kjk-studio` — usable both interactively in the GUI and headlessly by AI agents over `KJK_EDITOR_LINK`.
>
> *Audited against `C:/Users/O2K/kjk-bastila` (`341031f7`) with Claude Opus; all file paths, caches, Bevy systems, and reload semantics below reflect the real engine.*

---

## 1. Core Architecture Decisions & Performance Strategy

Instead of building a fragile custom in-place patcher from day one, we exploit how `kjk-studio` actually works:
- Studio **already** rebuilds `LoadedScene` cleanly via `state/scene_build.rs::redraw` (keeping the previous scene intact on any parse/load error), and `spawn_scene` already runs `AreaMaps::of_area`, `settle_rm_maps`, `prepare_height_aux`, `ModeSwapped` (Classic/Enhanced copies), and `dangly::free_slots` (on `AssetEvent::Removed`).
- On a **single-character neutral stage** (course floor + 1 character + lights), a full rebuild after remounting mod folders should land in the **low hundreds of milliseconds** — automatically handling `.tpc`, `.tga`, `.txi`, `_n`, `_rm`, `_h`, `_g`, `.mdl`/`.mdx`, `models/<head>.toml`, and `.2da` with **one unified, bug-free path**.
- We **measure first** using the existing `"drew {module} in N ms"` log line, and only add the specialized Tier-1 in-place pixel-swap fast path (`SharedImages::replace` + `SceneContent.textures` bypass + `_rm`/`_h` prep) in Phase 2 if full single-character rebuild exceeds `300 ms`.
- For **heavy real module stages** (`manm26ab`, `605dan`, etc.) in Phase 2, we reuse the proven **`crates/game/src/made.rs:1-66` + `guise`** pattern (load character on async task pool, mutate `SceneContent` with change detection bypassed, respawn only the character) so the level geometry never rebuilds.

**Hard architectural invariants:**
1. **Game installs stay strictly read-only.** Hot-reload watches *only* enabled `mod_folder` layers from `--mod` / `--profile` / Studio project.
2. **Zero impact on gameplay or co-op determinism.** File watching lives in `kjk_studio` (with `notify.workspace = true` directly in `crates/kjk_studio/Cargo.toml`, NOT behind `disk-shaders` and NOT in `game`), so release `kjk-studio` always has it and `kjk play`/`host`/`join` can never register it.
3. **Zero new workspace dependencies.** `notify = "8"` is already in workspace `Cargo.toml:88`.
4. **Never blank or crash the viewport on a broken save.** Existing `redraw` error retention keeps the previous valid character visible while surfacing `reload_error` in the viewport banner and `live.json`.
5. **Coexists with `#1238` shader live-reload.** `cargo studio-dev` (`disk-shaders` + `lookdev.toml`) and asset hot-reload run side-by-side cleanly.
6. **Keep `kjk play` for full gameplay QA.** Full multi-room locomotion, combat, and cutscenes stay in `kjk play --stage arena@<module> --body --head`; Studio Character Mode focuses on sub-second visual, equipment, pose, speech, and on-the-spot physics iteration.

---

## 2. Exact Engine Caches & Correctness Fixes Required for Live Reload

Every cache and race condition below was verified against the live codebase; skipping any one of them causes silent stale pixels or truncated/corrupted reads:

### 2.1 Process-Wide Viewer Caches (`crates/game/src/viewer.rs:922-976`)
- **Problem:** `viewer.rs` keeps four global caches (parsed models, model data, model effects, decoded textures) keyed by `LocationKey` = `(path, offset, size)` with **no modification time**. A retouched `.tpc` of the exact same size/format hits the stale cache forever even after rebuilding the resolver.
- **Fix:** Add `modified: Option<SystemTime>` (or nanos) to `LocationKey`, **and** expose `viewer::forget(paths: &[PathBuf])` to evict changed mod files from all four global caches immediately on reload.

### 2.2 Loose-File Size Truncation (`crates/vfs/src/resolver.rs:229-238, 346-357`)
- **Problem:** `Location::on_disk(path, offset, size)` stores the file size captured when the folder was indexed. If an overwritten `.mdl`/`.mdx`/`.tpc` grows, `Location::read` silently truncates it to the old size; if it shrinks, it returns an EOF error.
- **Fix:** Never read changed mod files through a stale `Location`. Re-index mod folders on every reload via `Install::remount_mods` (below) so every `Location` carries the exact fresh byte size.

### 2.3 Full Mod-Layer Remount (`crates/vfs` + `crates/game/src/installs.rs` + `crates/kjk_studio`)
- **Problem:** Mod folders are flattened into `Resolver.layers: Vec<Arc<Layer>>` (`mod/<name>/override` and `mod/<name>` via `mod_root_folder`, `resolver.rs:1094-1104, 1573`), `Rows` and `Rulebook` stack on top (`lines 1106-1107`), `Install::base()` caches the base resolver (`installs.rs:1442-1452`) and install-wide `mod_txi_impact` (`installs.rs:40`), and Studio caches `state.setup.resolver` + `install_templates` (`state/mod.rs:1092-1160`).
- **Fix:**
  - Add `Install::remount_mods(&self) -> Result<Install, String>` in `crates/game/src/installs.rs`: reuses the base game install's `index: Arc<DirIndex>` (no install rescan!), re-indexes each enabled mod folder with `DirIndex::of_mod_folder`, and starts with an empty `base` cache so `Rows`, `Rulebook`, and `mod_txi_impact` rebuild cleanly.
  - Studio replaces `state.setup.resolver` with the remounted resolver and clears `install_templates`.
  - *(Cost: tens to low hundreds of ms — includes `chitin.key` base-resolver rebuild; measured in Phase 1.)*

### 2.4 Atomic `.mdl`/`.mdx` Write Ordering (`crates/odyssey_mdl/src/lib.rs:25-58`)
- **Problem:** `write_mdl_mdx_atomic` currently renames `.mdl` first and `.mdx` second, and on Windows its fallback path deletes the target before renaming. A watcher seeing `.mdl` immediately can read a new `.mdl` paired with an old or momentarily absent `.mdx`.
- **Fix:** Reorder `write_mdl_mdx_atomic` to write/rename **`.mdx` first and `.mdl` last** so `.mdl` is the commit signal. In the reloader, treat transient `NotFound` / `ERROR_SHARING_VIOLATION` reads as retryable (up to 5 retries, 40 ms apart).

### 2.5 Watcher Scope & Stability Check (`crates/kjk_studio/src/watch.rs`)
Modelled directly on `crates/game/src/shader_checks.rs:738-830`:
- Add `notify.workspace = true` directly to `crates/kjk_studio/Cargo.toml` (active in release builds too!).
- Watch each enabled mod folder **recursively** (covers mod root for `mod_root_folder`, `override/` + K2 `Depth::OneLevel` subfolders, and `models/`), skipping `.kjk-studio/`, `.git/`, and temporary files matching `*.tmp`, `*.tmp.*` (which `odyssey_mdl/src/lib.rs:73-77` writes as `<file>.tmp.<pid>`), `*.part`, `*.bak`, `~*`, `*.blend*`.
- **Two-snapshot stability instead of fragile event classification:**
  - Any `notify` event merely flips a dirty flag (with a 250 ms polling fallback in case OS events drop).
  - When dirty, walk the watched mod folders to snapshot `(path, size, mtime)`.
  - Trigger a reload once **two consecutive snapshots 50–100 ms apart are identical** and differ from the last loaded snapshot. This handles `.mdl`+`.mdx` bursts, multi-texture `kjk mdl pack` runs, and Blender exports cleanly with zero race conditions!

### 2.6 Fixing the `shot view` Settle Race (`crates/kjk_studio/src/picture.rs:60-75`)
- **Problem:** `PICTURE_SETTLED_FRAMES` (`10` frames) lives in `crates/game/src/picture.rs:33` and only waits for pipelines, while Studio's own redraw waits `SETTLE_FRAMES` (`12` quiet frames, `state/mod.rs:47`). Sending `reload` + `shot view` in the same `inbox.txt` batch can capture the pre-reload frame!
- **Fix:** In `kjk_studio/src/picture.rs::hand_over`, **hold back** queued picture requests until no reload is pending AND `state.built == state.editor.changes()` (and character stage is spawned). Increment `reload_generation: u64` in `live.json` only after the new scene is submitted, so agents can deterministically wait on `reload_generation > before` or queue `reload` + `shot view` in one batch safely.

---

## 3. Character Preview Mode & Modular Base Mannequin System

### 3.1 How KOTOR Equipment & Modular Attachments Map to Character Studio
- **Runtime Mannequin in `kjk-studio`:**
  - Reuses `CreatureLoad::place_appearance` (`crates/game/src/viewer.rs:4259`), `hang_headgear` (`viewer.rs:4798`), and `asset_odyssey::hooks` (`HEAD_HOOK = "headhook"`, `HEADGEAR_HOOK = "gogglehook"`, `RIGHT_HAND = "rhand"`, `LEFT_HAND = "lhand"`, plus `TALK_DUMMY`, `HEAD_CONJURE`, `HAND_CONJURE`, `IMPACT`).
  - **Body / Armor / Clothing Slot:** Pick any `appearance.2da` row (or direct `.mdl` + optional body texture override) and equip any `UTI` armor/robe/disguise item (automatically resolves `modela..modelj` + `texa..texj`), OR drop a custom body `.mdl` + `.tpc`.
  - **Head Slot (`headhook`):** Pick any `heads.2da` row or custom `.mdl` + optional texture override (with `head_rigid_in_chain` rest protection).
  - **Headgear Slot (`gogglehook`):** Attach any `UTI` mask, visor, goggles, circlet, or custom `.mdl`.
  - **Weapon Slots (`rhand`, `lhand`):** Attach any `UTI` weapon or custom `.mdl` (lightsabers, blasters, vibroblades).
  - **Custom Hook Slot:** Attach any arbitrary `.mdl` to any named hook via `Placed { hook: Some((model_idx, node_idx)) }`.
  - **1-Click Canonical Mannequin Presets:** `k1_female`, `k1_male`, `tsl_female`, `tsl_male` (plus user-saved presets) — artists authoring a new mask, lightsaber, or armor set click one mannequin preset and preview their asset live on a real rigged KOTOR/TSL character!
- **Authoring Base Kit (Phase 5):**
  - `kjk mdl mannequin <k1|tsl> <male|female> --out <dir>` unpacks the canonical base skeleton/body + head into `.glb` + `.kjkmdl.toml` with labeled hook empties so Blender artists sculpt armor/headgear/weapons directly onto the canonical mannequin, compile with `kjk mdl pack --reference <base.mdl> --preserve-skeleton`, and see it hot-reload in Studio.
  - *(Stays 100% compatible with retail KOTOR/TSL's body-swap + hook-attachment architecture.)*

### 3.2 Neutral Character Stage Builder (New, Missing Today)
The existing proving ground (`course`, `scene_build.rs:224-290`) has no game install and spawns no creatures (`creature_views: Vec::new()`). Phase 1 adds a dedicated **`character_stage::build_neutral_scene`** builder that:
- Takes the lightweight `course` floor (calibrated mid-grey surface with 1 m grid) + a clean 3-point PBR light rig (key, fill, rim — rotatable in GUI/agent link),
- Opens the real game install + `--mod` / `--profile` resolver (with zero fake `studio/projects/<module>/` folder!),
- Calls `CreatureLoad::place_appearance` (or direct body/head/hook override) to spawn the character cleanly at origin with `loose_parts::worn` + `Dangly` active.

### 3.3 What `kjk-studio` Runs Today vs What We Must Wire for Bells & Whistles

| Capability | Runs in `kjk-studio` today? | Work Required |
|---|---|---|
| `DanglyPlugin`, `LooseViewPlugin`, `LooseSimPlugin`, `WindPlugin` | **Yes** (`spawn.rs:115-137`) | Works out of the box in Phase 1! |
| `OdysseyMaterialPlugin`, Classic/Enhanced swap, `ShaderDiskPlugin` | **Yes** (`spawn.rs:103-106, 200`) | Works out of the box in Phase 1! |
| `SoundPlugin` | **Yes** (`app_plugins.rs:66-72`) | Works out of the box! |
| Creature idle animation (`own_fx`) | **Yes** (`own_fx.rs:330-380`) | Works out of the box! |
| `AnimationTime` + `anim <seconds>` freeze/scrub | **Yes** | Preserves clip timestamp across rebuilds automatically! |
| Switching animation clips (`walk`, `run`, `tlknorm`, `victory1`, etc.) | **No** (only `play_view` writes `BodyClips`) | **Phase 3:** Add clip selector driving `own_fx` with change-detection bypass (like `made.rs`) so changing clips does not respawn the scene. |
| `Face`, `model_file::lids` (`[eyelids]`), `speech::Rig` (`[speech]`) | **No** (live only in `cast.rs:4937` & `dialogue_view.rs:1821-1836`) | **Phase 3:** Extract shared `FacePreviewPlugin` from `cast`/`dialogue_view` so Studio previews `models/<head>.toml` eyelid gain & `.lip`/`.wav` speech coarticulation live. |
| Debug views (loose capsules, look-dev channels) | **Partially** (`loose_view.rs:683` `DebugView`, `game_render/src/lookdev`) | **Phase 4:** Extend existing `DebugView` + `lookdev` rather than building parallel systems. |

### 3.4 CLI & Agent-Link Surface

**CLI (`crates/kjk_studio/src/lib.rs`):**
```sh
kjk-studio character <k1|tsl> \
  [--mod <mod_folder> | --profile <profile.toml>] \
  [--mannequin k1_female|k1_male|tsl_female|tsl_male] \
  [--appearance <row>] [--body <mdl>] [--body-tex <resref>] \
  [--head <row_or_mdl>] [--head-tex <resref>] \
  [--armor <uti_or_mdl>] [--headgear <uti_or_mdl>] \
  [--rhand <uti_or_mdl>] [--lhand <uti_or_mdl>] \
  [--stage neutral|<module>] [--at X,Y,Z,YAW] \
  [--clip <name>] [--lighting enhanced|classic] \
  [--watch] [--viewer] [--headless] [--size WxH] [--shot out.png]
```

**Agent-link commands (`crates/kjk_studio/src/agent.rs`):**
- **Phase 1:** `reload`, `lighting enhanced|classic`, `camera X Y Z YAW PITCH`, `anim <seconds>|run`, `shot view <name>.png [WxH]` (with `reload_generation`, `last_reload_ms`, `reload_error` in `live.json`).
- **Phase 2:** `character mannequin|appearance|body|head|armor|headgear|rhand|lhand <val>`, `stage neutral|<module> [x y z yaw]`, `camera preset front|back|flank|face|eyes|mouth|nape|hips`, `light_yaw <deg>`.
- **Phase 3:** `clip <name> [time_s]`, `clip play|pause|speed <f>|rest`, `talk <vo_resref> [time_s]`, `speech coarticulation on|off`, `eyelids <gain> <max_turn>`, `physics on|off|reset|wind <x>`.
- **Phase 4:** `debug off|wireframe|bones|dangly|capsules|channel <name>` (extending `loose_view::DebugView` and `game_render/src/lookdev`).

*(Note on Live Side-by-Side Vanilla Compare: because `LoadedScene.textures` is keyed by texture resref name and stock vs modded `p_bastilabb` share the same name, live side-by-side stock comparison requires texture namespace prefixing or a second render view — deferred to Phase 4 rather than complicating Phase 1–2.)*

---

## 4. Phased Implementation Roadmap

### Phase 1 — MVP: Sub-Second Character Mode + Bulletproof Asset Hot-Reload (Ship First!)
1. **Fix `odyssey_mdl::write_mdl_mdx_atomic`:** write/rename `.mdx` first, `.mdl` last (`crates/odyssey_mdl/src/lib.rs:50-58`).
2. **Fix viewer & VFS reload freshness:**
   - Add `mtime` to `LocationKey` + `viewer::forget(paths)` (`crates/game/src/viewer.rs:922-976`).
   - Add `Install::remount_mods(&self)` (`crates/game/src/installs.rs`) reusing install `index: Arc<DirIndex>`, re-indexing only profile mod folders with `DirIndex::of_mod_folder`, clearing `base` cache.
3. **Add `kjk-studio character <k1|tsl>` + Neutral Stage:**
   - Ephemeral `--mod <dir>` / `--profile <toml>` mount (no fake level project folder).
   - Neutral stage builder (course floor + 3-point PBR light rig + `CreatureLoad::place_appearance` + `hang_headgear` + `rhand`/`lhand` + `--mannequin` presets).
   - Turntable orbit camera + `Enhanced ↔ Classic` toggle.
4. **Add `kjk_studio` File Watcher & Safe `shot view`:**
   - Direct `notify.workspace = true` in `crates/kjk_studio/Cargo.toml`.
   - Recursive mod-folder watch (`override/` including K2 subfolders, mod root, `models/`), filtering `*.tmp*`/`*.blend*`, using `shader_checks.rs:738-830` two-snapshot stability (50–100 ms agreement) + 250 ms polling fallback.
   - Reload sequence: `Install::remount_mods` → `viewer::forget` → swap `state.setup.resolver` + clear `install_templates` → trigger `redraw` (retaining old scene + reporting `reload_error` on failure).
   - Hold back `shot view` in `kjk_studio/src/picture.rs::hand_over` while a reload/rebuild is pending; expose `reload_generation`, `last_reload_ms`, and `reload_error` in `live.json`.
   - Add `reload` agent-link command + `F5` GUI reload button.
5. **Measure rebuild latency** via `"drew {module} in N ms"` on a real character (e.g., Bastila HD).

### Phase 2 — Real Module Stages, Live Equipment Swapping & Optional Pixel Fast-Path
1. **Only if Phase 1 single-character rebuild measures `> 300 ms`:** Add Tier-1 in-place pixel swap (`SharedImages::replace` + `variant = 1` cutout mips + flipbook frames + `SceneContent.textures` update bypassing change detection + routing `_rm` through `settle_rm_maps` and `_h` through `prepare_height_aux`).
2. **Real module stages (`--stage manm26ab`, `605dan`, etc.):** Use the `crates/game/src/made.rs:1-66` async creature-insertion pattern (bypassing `SceneContent` change detection) so reloading or swapping equipment respawns **only** the character without rebuilding the module's rooms/lightmaps.
3. **Interactive Equipment & Picker UI:** "Character Preview" tab in `picker.rs`, searchable dropdowns for `appearance`, `armor`, `head`, `headgear` (`gogglehook`), `rhand`/`lhand` (+ lightsaber ignite), custom hook attachment, 1-click camera presets, rotatable light-rig azimuth.

### Phase 3 — Animation Browser, Speech/Eyelid Rig & On-the-Spot Physics Controls
1. **Supermodel Clip Browser:** Searchable list of all clips in the model + supermodel chain, play/pause/speed/scrub/frame-step, 1-click stress poses (`Rest`, `Blink`, `Arms Raised`, `Stride`, `Head Extremes`), updating `own_fx` with change-detection bypass.
2. **Extract & Wire `Face` + `speech::Rig`:** Share facial animation / `model_file::lids` / `speech::Rig` cleanly between `cast`/`dialogue_view` and Studio so `models/<head>.toml` edits hot-reload visibly and artists can scrub `.lip` + `.wav` lines with a live Old-vs-New coarticulation toggle.
3. **Physics Sandbox Controls:** Toggle `loose`/`dangly`, reset to rest, virtual wind vector, and scripted spin/hop/shake root impulse.

### Phase 4 — Diagnostic Overlays, Channel Views & Vanilla Comparison
1. Extend `loose_view::DebugView` (`loose_view.rs:683`) and `game_render/src/lookdev` (zero parallel shader hacks): wireframe, skeleton/hook axes + bone-drift readout, dangly constraint heatmap, loose collision capsules, material channel views (`Albedo`, `Normal`, `Roughness`, `Metalness`, `Cavity`, `1 - _rm.a`), and live mesh/bone/dangly-budget stats HUD.
2. Namespaced side-by-side stock vanilla comparison (`character compare on`).

### Phase 5 — Authoring Base Kit & Playbook Integration
1. Add `kjk mdl mannequin <k1|tsl> <male|female> --out <dir>` to unpack canonical base `.glb` + `.kjkmdl.toml` authoring rigs.
2. Update `docs/CHARACTER-REMASTER-FAST-PLAYBOOK.md` and `skills/kjk-studio/SKILL.md` to use persistent `kjk-studio character --watch` for visual iteration.

---

## 5. Automated Verification Plan

*(Note: No `approved_tests` target currently drives `kjk-studio`; Phase 1 establishes the first headless Studio character test harness.)*

1. **Same-size `.tpc` overwrite test (Phase 1 — guards Finding #1):** Overwrite an existing `.tpc` in a temp mod folder with different pixels of the **exact same byte size** (`same (path, offset, size)`), trigger reload, and assert `viewer::texture` + `shot view` reflect the new pixels (would have caught the `LocationKey` mtime bug!).
2. **Changed-size `.mdl`/`.tpc` + new companion-map test (Phase 1 — guards Findings #2 & #3):** Grow and shrink a `.tpc` and `.mdl`, and add a brand-new `_n.tpc` / `models/<head>.toml` after startup; assert `Install::remount_mods` picks them up with zero truncation/EOF errors.
3. **Broken-asset resilience test (Phase 1):** Write truncated/corrupt `.mdl` bytes into `override/`, trigger reload, and assert Studio stays alive, keeps rendering the previous valid frame, and populates `reload_error` in `live.json`.
4. **`reload` + `shot view` race test (Phase 1 — guards Finding #6):** Send `reload` and `shot view after.png` in the **same** `inbox.txt` batch, and assert `after.png` always shows the post-reload texture/model (never the stale frame).
5. **Equipment hook & 50-reload soak test (Phase 2):** Swap `headgear` (`gogglehook`) and `rhand`/`lhand` weapons + run 50 consecutive `.mdl`+`.tpc` reloads headlessly, verifying zero panics, bounded `Assets<Mesh>`/`Assets<Image>`, and that `dangly::free_slots` releases all prior sway slots.
