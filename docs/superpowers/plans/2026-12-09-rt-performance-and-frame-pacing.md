# Ray Tracing Performance and Frame Pacing Plan

Date 2026-12-09
Evidence source Discord `#bug-reports` thread `1580107450302996600` (`Potential Frametime/FPS Drops with RT Shadows Enabled`), 10 bug report zips from `v0.25.0-rc.3` (`f27d3941c`), revised after code review against `origin/main` (`3945212b9`), `wgpu-core 30.0.1`, and `third_party/bevy_render` 0.20.1.

## Goal

Make hardware ray tracing feel as smooth and consistent as the non-RT path during heavy lightsaber combat, enemy deaths, dismemberment, and door transitions. Success is judged by paired runs of the exact same combat replay on `origin/main` comparing RT configurations against Control (`display.shadows = high`), measured by `p95`, `p99`, worst frame, and slow-frame spike counts rather than average FPS alone.

## Empirical baseline from the 10 bug reports

All 10 reports came from Rakata Temple (`unk_m44aa`, 173 models, 2,174 meshes, 128 of 128 baked lightmaps loaded) on Windows 10 Pro with an AMD Ryzen 7 5800X3D, an NVIDIA GeForce RTX 3080 on Vulkan (driver 621.47), 32 GiB RAM, a 2560 x 1440 180 Hz display (5.56 ms per vblank), borderless fullscreen, V-Sync enabled (`AutoVsync`), no frame rate limit, and FSR 3.1 Quality (1707 x 960 internal).

Only four display settings changed between the five RT reports and the five control reports.

| Setting | RT ON reports | Control reports |
|---|---|---|
| `display.shadows` | `ultra` | `high` |
| `display.rt_direct` | `auto` | `off` |
| `display.rt_gi` | `true` | `false` |
| `display.rt_reflections` | `true` | `false` |

Because `ray_structures.rs` sets `traced = available && ultra && blended` and `rt_gi`, `rt_direct`, and RT reflections all require `traced`, the Control reports ran no ray tracing pass, built no BLAS, kept an empty TLAS, and drew shadow tiles with at most 3 fight lights casting per character. Because `unk_m44aa` is baked and `display.rt_direct` was `auto`, `rt_direct` did not run in either group.

### Measured numbers across all 10 reports

| Report | Avg FPS (5 s) | Frame p50 / p95 / max (ms) | Main p50 / p95 / max (ms) | Render p50 / p95 / max (ms) | GPU p50 (rf avg) (ms) | VRAM (MiB) |
|---|---|---|---|---|---|---|
| RT #1 | 87.5 | 11.20 / 26.06 / 31.11 | 3.43 / 4.81 / 5.84 | 10.01 / 25.11 / 30.14 | 6.72 (8.67) | 3229 |
| RT #2 | 99.6 | 10.07 / 23.06 / 26.53 | 3.23 / 5.31 / 6.26 | 9.52 / 22.10 / 26.11 | 5.35 (7.26) | 3229 |
| RT #3 | 70.9 | 17.48 / 31.45 / 52.06 | 3.73 / 5.53 / 6.52 | 15.69 / 30.12 / 50.96 | 9.24 (10.94) | 3229 |
| RT #4 | 81.4 | 12.23 / 27.03 / 33.69 | 3.35 / 5.66 / 6.64 | 11.97 / 24.38 / 33.00 | 7.22 (8.99) | 3229 |
| RT #5 | 81.4 | 11.06 / 29.99 / 36.08 | 3.69 / 6.00 / 7.10 | 10.73 / 28.31 / 33.83 | 6.81 (8.87) | 3229 |
| Control #1 | 145.4 | 5.16 / 11.92 / 13.48 | 3.35 / 4.72 / 6.75 | 4.88 / 10.40 / 12.06 | 5.36 (7.20) | 3231 |
| Control #2 | 135.0 | 8.64 / 13.90 / 15.18 | 3.13 / 4.35 / 5.98 | 5.72 / 12.12 / 13.68 | 5.57 (7.02) | 3255 |
| Control #3 | 130.5 | 8.65 / 13.71 / 15.56 | 3.53 / 5.04 / 8.50 | 6.53 / 11.90 / 13.76 | 4.70 (6.45) | 3255 |
| Control #4 | 121.6 | 9.93 / 14.71 / 16.76 | 3.36 / 4.74 / 7.15 | 8.74 / 13.34 / 15.21 | 5.44 (7.22) | 3255 |
| Control #5 | 111.3 | 10.48 / 16.16 / 17.76 | 3.78 / 5.06 / 8.65 | 10.12 / 14.04 / 15.75 | 7.53 (9.03) | 3257 |

### What the reports can and cannot establish

1. The main thread is not the bottleneck. The mean of its five `p50` values is 3.49 ms with RT ON and 3.43 ms in Control.
2. Out of combat, `kjk.log` shows FSR completing 600 dispatches every 3.4 to 3.9 seconds (155 to 176 FPS) with RT ON. Frame rate drops and tail spikes happen specifically during active lightsaber combat.
3. With RT ON, 5-second `p95` frame times ranged from 23.06 ms to 31.45 ms (1.80x to 2.71x the median), and worst frames reached 26.53 ms to 52.06 ms. In Control, `p95` stayed between 11.92 ms and 16.16 ms and worst frames stayed between 13.48 ms and 17.76 ms.
4. Because each report captures a different 5-second window of play, compares all RT features against none, and only reports GPU `p50` from the final ~0.25 to 1.0 s window (with readings over `2.0x` mean render frame dropped by `prepasses.rs:211`), the reports alone cannot attribute each spike to a single pass or separate render-thread CPU work from swapchain acquire waits. Phase 1 must run paired, controlled measurements on `origin/main` first.

## Root causes verified against origin/main

### Cause 1 Combat shadow ray multiplication and missing fast path in the forward shader

1. **Every lit pixel inside a combat light's 4.5 m radius traces rays under Ultra.** `odyssey.wesl:1551` sets `walls = fight && shadows.rays != 0u`, which bypasses the `near.count == 0u && near.boxes == 0u` early-out at line 1553. At High, a room pixel with no caster near does zero shadow work. Under Ultra, it traces 2 to 4 rays per combat light.
2. **Two point lights per ignited lightsaber blade.** `scene.rs:1451` (`BLADE_LIGHT_AT = [0.3, 0.8]`) and `scene.rs:6039-6047` emit two separate point `GpuLight` entries per blade (4.5 m radius each), doubling active combat lights in both the forward shader and `rt_gi`. No per-character or per-tile combat light cap exists under Ultra beyond the global 32-light buffer.
3. **Diffuse and specular trace the exact same combat lights twice.** `odyssey.wesl` traces `light_visibility` (2 rays per light) for diffuse lighting and then calls `fight_highlights_pbr` (2 more rays per light) for specular in three places: room pixels (`combat_lights` + line 5543), character and placeable pixels (lines 4750-4786 + line 5543), and the `rt_direct` branch (line 5503). Each lightsaber blade therefore fires 8 rays per pixel.
4. **Software candidate-hit loop on rejected geometry.** `ray_visibility` (line 1735) and `fitted_visibility` (line 2591) set `RAY_FLAG_FORCE_NO_OPAQUE`, forcing shader callbacks (`ray_blocks`) whenever a ray intersects rejected geometry such as the fragment's own character, non-near characters, non-near placeables, or fading casters. Room pixels with no caster or placeable near still enter this non-opaque path even though only walls and doors can block their combat light.

### Cause 2 Combat BLAS churn, unstable caster ordering, corpses, and door rebuilds

1. **Caster list distance-sorting destroys and recreates character BLASes mid-combat.** `shadows.rs:1785-1788` sorts casters by camera distance every frame. Whenever two characters swap distance order during melee combat, or a caster enters/leaves view or dies, `shadow_tiles::prepare` remakes `SkinOnce` jobs and shifts `first` vertex offsets. Because `ray_structures.rs:1239-1255` keys `posed` BLAS entries by `(piece.mesh, first)`, every caster after the shifted slot misses the cache, drops its BLAS, and calls `device.create_blas` in one frame.
2. **Dismembered corpses are skinned and BLAS-built multiple times.** Each severed limb adds a caster entry for the same model (`play_view.rs:400-410`, `shadows.rs:1948`), so a dismembered body is skinned and built once per limb.
3. **Frozen corpses rebuild every frame for up to 120 seconds.** Up to 10 dead bodies remain casters (`going_view.rs:41-44`, `play_view.rs:369-375`) and `ray_structures.rs:1394` rebuilds every character BLAS whenever any joint matrix of any caster changes (`ready.moved()`).
4. **Doors rebuild the entire merged doors BLAS twice per open/close.** `ray_structures.rs:1058-1108` (`settle_props`) tears down and rebuilds the entire `MergedProps` doors structure when a door starts moving and again 30 frames after it stops. Destroying a static placeable similarly rebuilds every `Part` of `MergedProps` instead of only the affected part.
5. **Separate `build_acceleration_structures` calls add redundant barriers and scratch allocations.** A normal combat frame makes 2 separate build calls (characters, then TLAS), and up to 4 when placeables or rooms rebuild. Each call allocates a temporary `ScratchBuffer` in `wgpu-core` and ends in a full Vulkan memory barrier.

### Cause 3 Per-material TLAS validation overhead in wgpu-core

`material.rs:1901-1924` binds `structures.tlas()` into every `OdysseyMaterial` bind group at Group 3, including particles, non-depth-writing transparents, and `on_top` overlays that never compile `RAY_QUERIES`. In `wgpu-core 30.0.1`, every draw that refreshes bindings from Group 2 or Group 3 upward pushes another `AsAction::UseTlas` entry (`pass.rs:144-174`). At submit, `validate_acceleration_structure_actions` takes read locks on every TLAS instance dependency per entry (`ray_tracing.rs:515-538`), and `set_acceleration_structure_dependencies` gathers them into a `Vec` that Vulkan discards (`wgpu-hal vulkan/command.rs:775-779`). While this cost is steady rather than spiky, eliminating it on non-traced materials (and measuring remaining overhead) directly lowers render-thread CPU time.

### Cause 4 DDGI combat bounce overhead on main

After `v0.25.0-rc.3`, commit `605d906a` (#1129) upgraded `rt_gi` to 2-cascade DDGI (4,096 far probes staggered 4x, 2,048 near probes with a combat bounding sphere of extent + 12 m). Two combat costs remain on `main`:
1. `need_dyn = dyn_active` (`rt_gi.wesl:762`) applies to every near probe during combat and for 48 tail frames afterward, adding an extra 8-probe lookup per ray hit even for probes outside `combat_bounds`.
2. Inside `combat_bounds`, `rt_gi.wesl:758` disables outer-probe 2x staggering and `eval_combat_at` (lines 249-284) fires a `trace_occluded` ray for every active combat light in range on every ray hit.

### Cause 5 Full-resolution RT reflections and unmeasured present mode

1. With `display.ssr = full`, `ssr_rt` traces RT reflection fallbacks at full internal resolution, whereas `display.ssr = half` already runs RT reflections at half resolution with depth-and-normal-aware bilateral upsampling.
2. With V-Sync on, `display.rs` requests `AutoVsync`, which prefers `FifoRelaxed` before falling back to `Fifo`. `main` now logs the chosen present mode and provides `KJK_PRESENT_MODE`, so presentation smoothness must be measured directly rather than assumed.

---

## Execution plan

We execute in five disciplined phases, reusing the existing profiling and benchmark tools first, landing the highest-confidence wins next, and gating any larger architectural rewrite on real post-fix measurements.

### Phase 1 Targeted instrumentation and paired baseline on origin/main

Reuse existing tools (`KJK_GPU_TIMES=1`, `kjk bench` with `arena_fight` / `dark_fight` / `crowd_brawl`, `ray_structures` and `shadow_tiles` dump counters, `KJK_RTGI=off`, `KJK_RT_REFLECTIONS=off`, `KJK_PRESENT_MODE`) and fill only the verified measurement gaps:

1. **Add missing GPU and CPU profiling spans and counters:**
   - Split `rt_gi` GPU diagnostic spans into `rt_gi_far` and `rt_gi_near` in `crates/game/src/rt_gi.rs`, and add a `skin_once` GPU span in `crates/game/src/shadow_tiles.rs`.
   - Add per-frame `blas_created` and `blas_dropped` atomic counters in `crates/game/src/ray_structures.rs` and include them in `ray_structures` dump facts.
   - Add a lightweight slow-frame spike recorder (logging/recording which RT counters fired on any frame > 2x rolling median: BLAS creates/drops, prop/door/room rebuilds, `shadow_tiles` remade, active combat lights).
2. **Add unfiltered 5-second GPU tail percentiles and acquire timing for `performance.txt`:**
   - Keep `prepasses.rs`'s `LoadCheck` and `too_long` filter untouched so depth prepass decisions do not change.
   - Record an unfiltered 5-second ring buffer of GPU frame times in `gpu_load.rs` so `report_perf.rs` reports `gpu_p50`, `gpu_p95`, and `gpu_max` over the same 5-second window as `frame_ms`.
   - Log/report the chosen swapchain present mode alongside the requested mode, and measure swapchain acquire time around `prepare_windows` (separately from `graph_ms`).
3. **Run paired baseline benchmarks on `origin/main`** across four configs (`A` Control High, `B` Ultra Shadows only, `C` Ultra + RT GI, `D` Full RT with `ssr=full` and `ssr=half`), both uncapped/V-Sync off (for pure CPU/GPU cost) and V-Sync on (for pacing).

### Phase 2 Forward shader combat shadow ray optimizations

1. **Fuse diffuse and specular combat lighting across all three call sites** in `crates/game/src/odyssey.wesl`:
   - Room pixels (`combat_lights` + line 5543 `fight_highlights_pbr` / `fight_highlights`).
   - Character and placeable pixels (lines 4750-4786 inline combat loop + line 5543).
   - `rt_direct` branch (line 5503).
   - Compute `light_visibility` once per combat light using `geom_normal` for ray lifting, accumulate both diffuse and specular from that visibility, and remove the duplicate second pass.
2. **Hardware-opaque fast path for room pixels with no caster or placeable near** in `crates/game/src/ray_structures.rs` and `crates/game/src/odyssey.wesl`:
   - Add `DOOR_MASK = 8` on door instances in `ray_structures.rs` (keeping existing mask bits intact: doors get `MASK | PROP_MASK | DOOR_MASK = 13`).
   - In `odyssey.wesl`, when a combat light traces from a room pixel with `near.count == 0u && near.boxes == 0u`, trace a single hardware-opaque query (`RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT`) against `ROOM_MASK | DOOR_MASK` (`10u`) with no `while rayQueryProceed` loop.
3. **Collapse each lightsaber blade from 2 point lights to 1 line-segment light** in `crates/game/src/scene.rs` and `crates/game/src/ssr.wesl`:
   - Emit 1 segment `GpuLight` centered at `origin + blade * 0.55` with `way = (dir, 0.25 * blade_length)` and tuned strength to match visual brightness.
   - Update `ssr.wesl:470` to compute the nearest point along `way` (matching `fight_point`) so reflected lightsaber highlights stay accurate as blades.
4. **Bound worst-case combat lights traced per pixel and per character under Ultra** in `crates/game/src/odyssey.wesl` and `crates/game/src/shadows.rs`:
   - Select the top `MAX_COMBAT_SHADOW_LIGHTS` (6) brightest combat lights per pixel for shadow ray tracing while adding weaker overlapping combat lights unshadowed (or analytically attenuated) so 15+ simultaneous lights cannot blow up per-pixel ray counts.

### Phase 3 Eliminate BLAS churn, corpse rebuilds, door spikes, and non-traced TLAS binds

1. **Stabilize caster order and decouple BLAS cache keys from `SkinOnce` offsets** in `crates/game/src/shadows.rs`, `crates/game/src/shadow_tiles.rs`, and `crates/game/src/ray_structures.rs`:
   - After choosing the nearest casters in `shadows.rs`, sort the selected casters by stable `model.index` so moving characters swapping camera distances never churn `SkinOnce` job order or remake the caster list.
   - Key `ray_structures` `posed` and `swayed` caches by `(owner_model, piece.mesh)` with `first` stored as a mutable field, preventing BLAS destroy/create storms whenever a caster is added or removed.
2. **Deduplicate dismembered corpse casters and skip frozen corpses** in `crates/game/src/shadows.rs`, `crates/game/src/shadow_tiles.rs`, `crates/game/src/skin_once.rs`, and `crates/game/src/ray_structures.rs`:
   - Deduplicate `Casters` by `model.index` so a dismembered body is skinned and built once instead of once per severed limb.
   - Track per-caster matrix hashes so frozen corpses (and motionless NPCs) skip both `SkinOnce` job dispatch and BLAS rebuilds while living characters move.
3. **Stop merging doors and rebuild only dirty placeable parts** in `crates/game/src/ray_structures.rs`:
   - Keep doors as individual cached `Still` BLAS instances driven by their per-frame TLAS instance transforms (eliminating both door-open and door-close full rebuilds completely).
   - Split static `MergedProps` into smaller spatial/capped chunks and rebuild only the specific `Part` whose membership changed rather than discarding and rebuilding all parts.
4. **Coalesce BLAS and TLAS builds into one `encoder.build_acceleration_structures` call** in `crates/game/src/ray_structures.rs` (keeping existing TLAS `PREFER_FAST_TRACE` flag).
5. **Bind a dedicated always-empty TLAS on `OdysseyMaterial` instances that never trace** in `crates/game/src/ray_structures.rs` and `crates/game/src/material.rs`:
   - Create one persistent empty `Tlas` in `RayStructures` and bind it on particles, non-depth-writing transparents, `on_top` overlays, and plain unlit materials so `wgpu-core` walks zero dependencies for those bind groups.

### Phase 4 Bound DDGI combat overhead and evaluate further optimizations from data

1. **Scope `need_dyn` to the combat bounding sphere and cap combat occlusion rays in `rt_gi.wesl`:**
   - Restrict `need_dyn` to near probes inside `combat_bounds` (plus probes that still hold nonzero `dyn_irrad` during tail decay) so probes outside the fight skip the extra 8-probe dynamic lookup.
   - In `eval_combat_at`, cap `trace_occluded` to the top 2 brightest combat lights at `hit_pos` instead of tracing every active combat light.
   - Keep 2x outer-probe temporal staggering active during combat (compensated with boosted `ALPHA_DYN`).
   - On baked areas with `rt_reflections == false`, skip static GI updates when no combat lights or tail frames are active.
2. **Data-driven decision gate after re-benchmarking Phases 1 to 4:**
   - Re-run the exact Phase 1 paired benchmarks (`A`, `B`, `C`, `D`).
   - Only if a measurable gap remains, evaluate targeted follow-ups based on the numbers:
     - Defaulting `ssr` to half-res RT fallback if `ssr_rt` dominates `D` vs `C`.
     - Patching vendored `wgpu-core` to deduplicate `UseTlas` per command buffer or enable Vulkan BLAS `PreferUpdate` refitting if `ray_structures` or submit CPU still dominates.
     - Designing a deferred screen-space shadow pass only if forward shadow rays still dominate after all Phase 2 reductions.

### Phase 5 Presentation verification and repo gates

1. Test `KJK_PRESENT_MODE` (`fifo`, `fifo_relaxed`, `mailbox`, `immediate`) and V-Sync pacing on the paired combat benchmark and confirm no frame-time regression.
2. Capture visual before-and-after comparison screenshots across lightsaber combat (`unk_m44aa` or arena fight), unbaked `rt_direct` (`tat_m18aa`), and indoor door areas.
3. Run the full repo quality gate from `AGENTS.md`:
   - `cargo fmt --all -- --check`
   - `cargo clippy -q --workspace --all-targets --all-features -- -D warnings`
   - `cargo clippy -q -p launcher --all-targets --no-default-features -- -D warnings`
   - Targeted probes (`report_perf`, `ray_structures`, `rt_gi`, `rt_direct`, `ssr`, `shadows`).

## Paired success criteria

All targets are measured against Control (`shadows=high`, RT OFF) on the exact same deterministic combat replay and build:

1. RT `p95` frame time is at most `1.20x` Control `p95`.
2. Worst RT frame time is within one refresh interval of the worst Control frame time.
3. Zero frames slower than `2.0x` median are triggered by BLAS creation, BLAS drops, or door/placeable structure rebuilds (verified by the Phase 1 slow-frame spike counters).
4. Visual parity is preserved for lightsaber lighting, character shadows, dynamic combat bounce GI, and reflections.
