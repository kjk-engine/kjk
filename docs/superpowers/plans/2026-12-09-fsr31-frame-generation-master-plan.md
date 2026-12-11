# FSR 3.1 Frame Generation Master Plan for `kjk`

**Date:** 2026-12-09 (Revised after code & AMD docs review against `origin/main` `3945212b9`)  
**Target Engine:** `kjk` (Rust 1.98.1 / edition 2024, Bevy 0.20.1, `wgpu` 30.0.1, patched `third_party/bevy_render` & `third_party/sp-fidelity*`)  
**Scope:** Single-backend MIT-clean FSR 3.1 Frame Generation targeting Vulkan and Metal (with automatic DX12 compatibility via `wgpu`), HUD-less pipeline & synchronous UI composition, paced swapchain presentation in `third_party/bevy_render`, asset/VFX/post-processing artifact prevention, telemetry, options UI, and objective visual verification.

---

## 1. Executive Summary & Architectural Decision

**Verdict: Yes — `kjk` can implement clean, MIT-licensed, cross-platform FSR 3.1 Frame Generation across Windows, Linux/Steam Deck, and macOS.**

### What Changed After Plan Review
An independent line-by-line review against `origin/main` (`3945212b9`) and AMD's FidelityFX documentation caught four flawed assumptions in the initial draft and sharpened the scope:

1. **Single MIT Backend First (Vendored `sp-fidelity` + `sp-fidelity-wgpu` on Vulkan & Metal):**
   - AMD's prebuilt signed `ffx_api` DLLs require AMD's own `VkSwapchainKHR`/`IDXGISwapChain` takeover (`ffxConfigureDescFrameGeneration::swapChain`) for driver-assisted pacing, which conflicts with `wgpu-hal` swapchain ownership unless `wgpu-hal` itself is forked.
   - Compiling AMD's C++ SDK 1.1.4 from source adds CMake + C++ + DXC/glslang to every CI platform and still omits macOS Metal.
   - Instead, we commit to **one clean MIT backend** — vendored `third_party/sp-fidelity` (0.3.4, `frame-generation` feature) running standalone `FfxOpticalflowContext` + `FfxFrameInterpolationContext` over `wgpu` — gated by a fast **Phase 0 shader & artifact audit** on real `kjk` scenes on Vulkan (and checking Naga WGSL → SPIR-V/MSL compilation cleanly).
2. **Always Call `ffx_frame_interpolation_prepare` (No Broken Fast Path):**
   - In `third_party/sp-fidelity/src/fsr3/component.rs:300-322`, AMD's combined `FfxFsr3Context` skips `ffx_frame_interpolation_prepare` when upscaling is active and never passes camera vectors. That silently disables `sp-fidelity`'s `SDK-P34` outgoing-geometry correction (`outgoing.rs:255-266`).
   - We therefore drive `FfxOpticalflowContext` + `FfxFrameInterpolationContext` **directly** and call `ffx_frame_interpolation_prepare` **every frame** with full camera basis vectors (`camera_position`, `camera_right`, `camera_up`, `camera_forward`), testing `SDK-P34` both enabled and disabled (`KJK_FG_OUTGOING=0|1`) in Phase 0.
3. **Complete HUD-less Separation & Zero UI Texture Races:**
   - Disabling `ui_composite::merge_allowed` alone does NOT remove UI — `ui_composite::composite` (`ui_composite.rs:368`) still runs and writes UI onto `ViewTarget`, and also handles `previous` wipe capture (`ui_composite.rs:289-300`) and docked-menu world stills (`ui_composite.rs:406-448`).
   - When FG is active, `ui_composite::composite` still executes `drawn.capture(&mut ctx)` and world-still bookkeeping, then skips writing to `ViewTarget` so the scene stays strictly HUD-less.
   - Because `ScreensCamera` redraws the single `screens` texture every frame (`ui_view.rs:2285-2290`), `fg_present_compose.wesl` runs **synchronously on the render thread** (writing immutable per-slot `composed[0]` and `composed[1]` textures) *before* handing the job to the presenter thread — matching `sp-fidelity-wgpu/src/presentation/native.rs:505-568` and guaranteeing zero UI tearing or cross-frame race!
   - When `FadeCamera` is active (`fade_alpha > 1e-4`), `VideoGrade` moves onto `FadeCamera` (`video_effect.rs:411-418`). Rather than altering the grade-over-fade visual look, `FgGate` cleanly **bypasses** FG during active fades (keeping faded frames 100% pixel-identical to non-FG and preventing optical flow from fighting global luminance fades).
4. **Honest Scope on Low-Latency, Async Compute, Sabers, `bevy_render`, & Quality Testing:**
   - Drop `VK_NV_low_latency2`, `VK_KHR_present_wait`, DX12 HAL/DXGI waitable/`ffx_antilag2_dx12.h`, and Vulkan async compute queues (all of which require `wgpu-hal` swapchain or multi-queue sync forks). Use `desired_maximum_frame_latency = 1`, `display::pace` coordination, and pre-input pacing (with optional `VK_AMD_anti_lag` documented for a follow-up once `raw_vulkan_init` is decoupled from `dlss`, noting Linux RADV Mesa 26.3+ requirement).
   - Never write lightsaber velocity into the shared `MotionVectorPrepass` (since `saber_capsule.rs:281` has `depth_write_enabled = false`, writing there would corrupt FSR/DLSS/TAA upscalers and smear background walls behind the glow). Any saber motion aid must target a **FG-only** depth/MV copy for opaque blade cores only, with realistic expectations around curved-arc straight-line interpolation.
   - Treat the `third_party/bevy_render` window/present integration as a clean, isolated, permanent submodule (`third_party/bevy_render/src/view/window/frame_gen.rs`) with minimal call-site hooks in `window/mod.rs`, `renderer/mod.rs`, and `screenshot.rs` so future Bevy 0.21 rebases stay straightforward.
   - Build the offline ground-truth quality test with **two separate deterministic runs** (`KJK_DANGLY=off`, `Antialias::Msaa(1)`): a 60 FPS run providing exact `(F_0, F_1, depth, MV)` inputs and a 120 FPS run providing midpoint reference `F_0.5`, comparing **HUD-less** frames (since world-space UI naturally leads by half a frame).

---

## 2. Licensing & Packaging (100% Pure MIT)

Because we use vendored `third_party/sp-fidelity` (0.3.4) and `third_party/sp-fidelity-wgpu` (0.3.4), both licensed under the **MIT License** with AMD's original FidelityFX SDK 1.1.4 copyright and permission notices retained in `third_party/sp-fidelity/LICENSE.txt`:

- **Zero proprietary binaries, zero EULA, zero external SDK environment variables** required to build or ship!
- **Ships in default `cargo xtask dist`** across Windows, Linux / Steam Deck, and macOS alongside existing FSR 3.1 upscaling (`--features wasm-mods,fsr`).
- **Trademarks:** Player text and docs refer to `"FSR 3.1 Frame Generation"` without implying AMD endorsement; `NOTICE` / `THIRD-PARTY-LICENSES.html` automatically include `sp-fidelity`'s MIT notice via `cargo about`.
- If an optional signed-DLL `ffx_api` backend is ever added in a future PR, it must read AMD's actual SDK 2.4+ license file and stage under an opt-in `cargo xtask dist --ffx` flag mirroring `--dlss` (`xtask/src/dist.rs:23-28`).

---

## 3. Holistic End-to-End Render Pipeline Architecture

### 3.1 Frame Dataflow

```text
Main World (Sim @ 125 Hz -> PresentedSnapshot interpolated to render frame N)
  ├─ TemporalCut / LastPose jump detector ──► fg_reset (1-frame cut guard)
  ├─ FgGate state machine ──────────────────► Disabled | Bypass | Reset | Generate
  └─ PrepassNeeds::declare("frame_gen", Need::TEMPORAL) [DepthCoverage::Full + MotionVectorPrepass]
       │
       ▼
Render World — Core3d (SceneCamera, order 0/1)
  1. Shadow Tiles / SkinOnce / Ray Structures
  2. Core3dSystems::Prepass
       ├─ Reverse-Z Infinite-Far Depth32Float (0..drawn subrect)
       ├─ Unjittered MotionVectorPrepass Rg16Float (0..drawn subrect)
       │    (Opaque, AlphaMask, Skinned, BackgroundMotionVectors, MotionProxy, GrassMotion, Dangly)
       └─ Optional NormalPrepass (GTAO/SSAO)
  3. GTAO / RT-GI (DDGI) / RT-Direct (ReSTIR DI)
  4. Core3dSystems::MainPass
       ├─ Opaque + SSR/RT Reflections + Transmissive + Transparent (water, sabers, emitters)
       ├─ LegacyBlend (produces LegacyTransparencyMasks R8Unorm)
       └─ HeatHaze / RingDistort / SpeedBlur ──► optional DistortionField (R16G16Float UV delta)
  5. VolumetricsPass ──► PreNeuralSlot (ClassicDlssDecode + Metered Exposure + ReactiveMask)
  6. Core3dSystems::EarlyPostProcess (Upscale / AA -> full window resolution)
       └─ FSR 3.1 / DLSS / Bevy TAA / kjk Upscale / Native Msaa(1)
  7. Core3dSystems::PostProcess (window resolution, strictly HUD-LESS when FG active!)
       ├─ Bloom (Enhanced linear HDR)
       ├─ RollOffPass (AgX/ACES/RollOff/Classic encode -> sRGB [0,1])  [merge_allowed = false]
       ├─ SharpenPass (CAS)                                            [merge_allowed = false]
       └─ VideoEffectPass (Grade + Force blur ONLY; film noise deferred to fg_present_compose!)
       │
       │  ═══ HUD-LESS SCENE TARGET (offscreen Rgba8UnormSrgb/Bgra8UnormSrgb) ═══
       ▼
  8. ScreensCamera (order 12) -> native-res premultiplied Rgba8Unorm `screens` (+ `previous`)
  9. UiCamera (order 13): runs `drawn.capture()` + `keep_world`/`show_still` bookkeeping ONLY;
     skips drawing into ViewTarget when FG active, exporting `FgComposeSnapshot` for step 11.
 10. FrameGen Worker (dedicated thread owning `Rc<RefCell<FfxWgpuBackend>>`, sharing `PipelineCache`)
       ├─ `ffx_frame_interpolation_prepare` (ALWAYS called with full camera position/right/up/forward!)
       ├─ `ffx_opticalflow_context_dispatch` (on post-tonemap HUD-less sRGB current vs previous)
       ├─ `ffx_frame_interpolation_dispatch` (produces `slot.interpolated` for frame N - 0.5)
       └─ Returns recorded CommandBuffer to render thread
 11. Synchronous UI Composition on Render Thread (`fg_present_compose.wesl` extending `ui_over.wesl`)
       ├─ Reads `screens`, `previous`, and deferred `VideoEffect` noise seed IMMEDIATELY on game queue
       ├─ Writes immutable `slot.composed[0]` (interpolated + noise + UI/wipe + brightness gamma + debug)
       └─ Writes immutable `slot.composed[1]` (real + noise + UI/wipe + brightness gamma + debug)
           (Zero texture race with frame N+1 redrawing `screens` or `previous`!)
 12. SwapchainPresenter (`third_party/bevy_render/src/view/window/frame_gen.rs`)
       ├─ Submits frame + FG + dual composition on `RenderQueue` -> `SubmissionIndex`
       ├─ Completion Pacer Thread: waits for GPU completion, updates AMD 10-sample `FramePacing`
       └─ Presenter Thread:
            • Acquires surface texture, copies/blits `slot.composed[0]`, presents (N - 0.5)
            • Waits `pacing_interval` (sleep + 2 ms hybrid spin)
            • Acquires surface texture, copies/blits `slot.composed[1]`, presents (N)
```

### 3.2 Decoupled AA × Frame Generation Compatibility Matrix

Frame Generation is exposed as an **independent setting** (`display.frame_gen: Off | Fsr3`):

| Anti-Aliasing / Upscaler | Compatible with FSR 3.1 FG? | `render_size` / `jitter` | `PrepassNeeds` |
|---|---|---|---|
| **FSR 3.1** (Native / Quality / Balanced / Perf / UltraPerf) | **Yes** | `drawn`, `-jitter.offset` | Already `Need::TEMPORAL` |
| **DLSS / DLAA** | **Yes** | `drawn`, `-jitter.offset` | Already `Need::TEMPORAL` |
| **Bevy TAA** | **Yes** | `window`, `-jitter.offset` | Already `Need::TEMPORAL` |
| **kjk Upscaler** (`Upscaler::Taa`) | **Yes** | `drawn`, `-jitter.offset` | Already `Need::TEMPORAL` |
| **Native / AA Off** (`Msaa(1)`) | **Yes** | `window`, `(0.0, 0.0)` | FG declares `Need::TEMPORAL` |
| **MSAA 2× / 4×** | **No (Gated Off)** | Incompatible (multisampled depth/MV) | Options UI disables FG with plain explanation |

### 3.3 Exact Mathematical & Resource Contracts

- **Depth**: Hardware Reverse-Z infinite far (`Depth32Float`). Flags: `FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INVERTED | FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INFINITE`. `camera_near = f32::MAX`, `camera_far = clip_from_view.w_axis.z` (`NEAR_M = 0.05`), `camera_fov_angle_vertical = 2.0 * (1.0 / clip_from_view.y_axis.y).atan()`, `view_space_to_meters_factor = 1.0`.
- **Camera Pose**: Extracted from `ExtractedView.world_from_view`: `position = translation()`, `right = right().as_vec3()`, `up = up().as_vec3()`, `forward = forward().as_vec3()`. Verified orthonormal (`|dot| < 1e-3`) and handedness-validated in Phase 0 via pure yaw/pitch/strafe tests!
- **Motion Vectors**: Unjittered UV-space `(now - then) * (0.5, -0.5)` (`odyssey_prepass.wesl:145-151`). Pass `motion_vector_scale = -render_size.as_vec2()` (matching `fsr_pass/render.rs:526`). Keep `ENABLE_JITTER_MOTION_VECTORS` and `ENABLE_DISPLAY_RESOLUTION_MOTION_VECTORS` **unset** (always bind `render_size = drawn`, reading top-left `0..drawn` subrect of prepass textures).
- **Color Space**: Post-tonemapped sRGB (`Rgba8UnormSrgb`/`Bgra8UnormSrgb` read via non-sRGB alias), `FfxBackbufferTransferFunction::Srgb`, `min_max_luminance = [0.0, 1.0]`, `ENABLE_HDR_COLOR_INPUT` **unset**.
- **Monotonic `frame_id`**: `u64` strictly incremented by `+1` on every dispatched frame.
- **`PREPASS_READERS` Invariant**: Register FG's prepass-reading module in `crates/approved_tests/tests/approved.rs:10450`.

---

## 4. Asset, Material, VFX & Post-Processing Artifact-Prevention Strategy

| Visual / Asset Class | Failure Mode if Unhandled | Mitigation |
|---|---|---|
| **Static Rooms, Doors, Placeables, Skinned Characters, `MotionProxy`, `GrassMotion`, `Dangly`** | Generally clean; newly spawned severed limbs lack previous pose; cloth steps at `DT_MIN = 12.5 ms` (`dangly.rs:57`) | Preserve clean prepass MVs; verify severed limbs have zero spawn-frame velocity; inspect `GrassMotion` and capes under FG. |
| **UI, HUD, Crosshairs, World-Space UI, Wipes & Brightness Gamma (`ScreensCamera` + `UiComposite`)** | Warped/ghosted HUD or torn cross-frame `screens` texture if read on presenter thread | Keep SceneCamera HUD-less; run `drawn.capture()` + still bookkeeping in `ui_composite`; compose synchronously on render thread into per-slot `composed[0..2]` via `fg_present_compose.wesl` (`kjk::ui_over::screens_over`). Note: world-space UI naturally sits at frame `N` over frame `N−0.5` (half-frame lead, standard for all FG). |
| **`VideoEffectPass` Film Noise (`enablescannoise`, `NOISE = 0.02`)** | Per-frame random 32×32 grain breaks `msad4` optical flow → swarming macroblocks | Keep deterministic `enablesaturation` grade & Force blur pre-FG; defer procedural film noise into `fg_present_compose.wesl` with a fresh seed per presented frame (`N - 0.5` and `N`). |
| **`FadeCamera` (`order: 5`) + `VideoGrade` (`video_effect.rs:411-418`)** | Global fade confuses optical flow, AND moving fade post-FG changes visual order vs `VideoGrade` | Cleanly `FgGate::Bypass` whenever `FadeCamera` is active (`fade_alpha > 1e-4`), guaranteeing 100% pixel-identical fade+grade output! |
| **Lightsaber Blades (`saber_capsule.rs`)** | `CapsuleMaterial` has `depth_write_enabled = false` (`saber_capsule.rs:281`) and no prepass MVs; wide fast swings can ghost | **Never** write saber MVs into shared `ViewPrepassTextures` (would corrupt upscalers & smear background behind glow). Evaluate real saber combat in Phase 0/4; if needed, add a **FG-only** depth/MV copy for opaque blade cores only (aiming for reduced ghosting at 60+ base FPS, respecting linear-interpolation arc limits). |
| **Heat Haze / Force Wave Ripples (`heat_haze.rs`, `ring_distort.wesl`)** | Displaced background without matching MVs causes shimmering ripples | Wire optional `R16G16Float` `DistortionField` into `FfxFrameInterpolationDispatchDescription.distortion_field` when distortions draw during FG. |
| **Modern Water, SSR/RT, Particles, Weather, Skyboxes** | Shoreline swimming, reflection parallax, lightning SCD flashes | Audit empirically across curated stress scenes (`manaan`, `unk_m44aa`, `dune_sea`, `anchorhead_brawl`, TSL weather) using `KJK_FG_DEBUG=only_gen` and `view`. |

---

## 5. `FgGate` State Machine, `third_party/bevy_render` Seam & Pacing

### 5.1 `FgGate` Priority Rules
- **`Disabled`**: `display.frame_gen == Off`, MSAA > 1×, headless (unless `KJK_FG_OFFLINE=1`), worker faulted, or `ExternalUpscalers` detects `OptiScaler` / `nvngx_dlssg.dll` (`reshade.rs:95-113`).
- **`Bypass` (1× real frame only, drain pending slots, mark `reset = true` on resume)**:
  - `Loading` (`order: 10`), `MovieView::Showing` (`order: 20`), `Splash` (`order: 20`), `SetupPlugin`
  - `FadeCamera` active (`fade_alpha > 1e-4`)
  - Docked menu world-still (`show_still || keep_world`) or `UiOpen == true`
  - Window unfocused, occluded, minimized (`0×0`), or `< SMALLEST_WINDOW (320×240)`
  - `PhotoMode` stopped (`Speed::Stopped`) or `UiComposite.bare`
  - Active `Screenshot` capture (unless `KJK_FG_CAPTURE_INTERPOLATED=1`)
  - `ReShade` depth debug view active
- **`Reset` (prime history on this frame, skip interpolation, resume next frame)**:
  - `TemporalCut(true)` or `temporal::cut` pose/FOV jump (`> 2 m`, `> 30°`, `> 2° FOV`, `!last.drew`)
  - Window resize, present mode change, AA/scale/lighting change, or `frame_time_delta > 100 ms`
  - First frame returning from `Bypass`.
- **`Generate`**: Normal 2× operation (`N - 0.5`, then `N`).

### 5.2 `third_party/bevy_render` Swapchain Architecture (Permanent Clean Submodule)
Rather than scattering edits across `bevy_render`, add a dedicated `third_party/bevy_render/src/view/window/frame_gen.rs` submodule with small, well-marked call-site hooks in:
- `third_party/bevy_render/src/view/window/mod.rs` (`create_surfaces`, `prepare_windows`, `WindowRenderPlugin`)
- `third_party/bevy_render/src/renderer/mod.rs` (`render_system`)
- `third_party/bevy_render/src/view/window/screenshot.rs` (ensuring `Screenshot::primary_window()` still reads from the final composed frame or bypasses FG cleanly on capture frames!)

Key guarantees:
- **Zero overhead when FG is Off**: standard Bevy `prepare_windows` / `window.present` path executes untouched.
- **Wayland `needs_initial_present`**: preserved cleanly when presenter is attached.
- **Surface configuration**: adds `COPY_DST` (when supported) + non-sRGB view alias + `desired_maximum_frame_latency = 1` while FG is active, and bans `PresentMode::Mailbox` (selecting `Immediate` → `Fifo` when VSync is off, `Fifo`/`FifoRelaxed` when VSync is on).
- **Safe resize / mode switch / shutdown**: drains presenter worker (`wait_for_presents`) before `configure_surface` or drop; recovers cleanly from `Outdated` / `Lost` / `Occluded`.
- **`display::pace` coordination (`crates/game/src/display.rs:356-409`)**: halves active play `frame_limit` / `PLAY_CEILING` to real-frame target when `FgFrameAction::Generate` is active so player caps match **presented** FPS.
- **Fault isolation**: worker panics (`crate::crash::catch_panic`) or GPU errors disable FG cleanly and revert to 1× rendering on the next frame.

---

## 6. Execution Phases

1. **Phase 0 — Fast Shader & Artifact Spike (Vulkan/wgpu)**:
   - Enable `frame-generation` on `third_party/sp-fidelity` & `third_party/sp-fidelity-wgpu`.
   - Fix any Naga 30.0.1 SPIR-V pointer-to-struct-field bugs in `opticalflow` / `frameinterpolation` / `outgoing` WGSL shaders (matching `third_party/README.md:18-30`).
   - Run an end-to-end GPU smoke test verifying every optical flow & frame interpolation pipeline compiles and dispatches cleanly on Vulkan, testing both `SDK-P34` ON and OFF!
2. **Phase 1 — HUD-less Seam, `FgGate`, & Synchronous `fg_present_compose.wesl`**:
   - Create `crates/game/src/frame_gen/` (`mod.rs`, `gate.rs`, `compose.rs`, `fg_present_compose.wesl`).
   - Wire `ui_composite.rs` (`merge_allowed = false` + capture/still-only mode when FG active) and `video_effect.rs` (deferred film noise).
   - Verify 1× passthrough matches standard rendering pixel-for-pixel across gameplay, UI wipes, brightness gamma, fades, and video effects.
3. **Phase 2 — `SwapchainPresenter` in `third_party/bevy_render` + Paced Worker**:
   - Implement `third_party/bevy_render/src/view/window/frame_gen.rs` and hooks in `window/mod.rs`, `renderer/mod.rs`, `screenshot.rs`.
   - Integrate AMD's 10-sample `FramePacing` estimator, `PresentMode` safety (no `Mailbox`), `desired_maximum_frame_latency = 1`, and `display::pace` 2× limit halving.
4. **Phase 3 — Standalone FSR 3.1 Optical Flow + Frame Interpolation Worker**:
   - Wire `FfxOpticalflowContext` + `FfxFrameInterpolationContext` (calling `ffx_frame_interpolation_prepare` every frame with full camera pose) on a dedicated FG worker thread sharing `wgpu::PipelineCache`.
   - Support all single-sample AA modes (FSR 3.1, DLSS, TAA, kjk Upscaler, Native `Msaa(1)`), `PrepassNeeds::declare("frame_gen", Need::TEMPORAL)`, `PREPASS_READERS`, `KJK_FG_DEBUG` flags (`tear`, `pacing`, `reset`, `view`, `only_gen`), `KJK_FG_OUTGOING=0|1`, and `KJK_FG_FAIL=1`.
5. **Phase 4 — Visual Artifact Audit, Distortion Field & Polish**:
   - Capture real generated (`only_gen`), debug-view, and paired frames across `kjk` scenes on GPU and inspect every rendered image directly!
   - Wire `distortionField` from `heat_haze.rs` if distortion artifacts appear; verify camera handedness, saber motion, water, dialogue cuts, wipes, and film noise.
6. **Phase 5 — Options UI, Telemetry, Tests, Docs & PR**:
   - Add `display.frame_gen` setting + Options → Graphics → Advanced control with player-facing copy: *"Frame generation works best when the game runs at 60 frames per second or more without it. It adds about one frame of input delay."*
   - Add Base FPS, Presented FPS, pacing interval stats, FG GPU pass times (`pass_times.rs`), and FG counters to `report_perf.rs`.
   - Add deterministic unit tests in `crates/approved_tests`, update `docs/FSR3-FRAME-GEN.md`, `docs/INDEX.md`, and `third_party/README.md`.
   - Run full commit gate (`fmt`, `clippy --all-features`, `clippy --no-default-features`, `approved_tests`, `xtask publish-check`), verify live/scripted renders visually, and open PR.
