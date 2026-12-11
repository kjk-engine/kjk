# FSR 3.1 Frame Generation

AMD FSR 3.1 Frame Generation (`display.frame_gen`) doubles the presented frame
rate during gameplay by synthesizing an intermediate frame (`N - 0.5`) between
each pair of real rendered frames (`N - 1` and `N`). It is powered by the
MIT-licensed `sp-fidelity` / `sp-fidelity-wgpu` port of AMD FidelityFX SDK 1.1.4
optical flow and frame interpolation, running directly over `wgpu` on Vulkan,
Metal, and DirectX 12 with no external binary blobs.

## Architecture

1. **Decoupled from anti-aliasing and upscaling** (`crates/game/src/frame_gen/worker.rs`):
   - Drives `FfxOpticalflowContext` and `FfxFrameInterpolationContext` directly
     rather than the composite `FfxFsr3Context`, always calling
     `ffx_frame_interpolation_prepare` with world-space camera basis vectors
     (`position`, `right`, `up`, `forward`).
   - Keeps `sp-fidelity`'s SDK-P34 outgoing-geometry reconstruction active on
     every frame, and works identically alongside FSR 3.1, DLSS, TAA, kjk's
     upscaler, and native `Msaa(1)` (declaring `Need::TEMPORAL` in
     `frame_gen/render.rs`). MSAA 2x/4x/8x is gated off because optical flow
     and frame interpolation require single-sample depth and motion prepasses.
2. **HUD-less scene + synchronous UI composition** (`crates/game/src/frame_gen/compose.rs`, `fg_present_compose.wgsl`):
   - While generating, `ui_composite::merge_allowed` returns `false` and
     `ui_composite::composite` keeps wipe-capture and docked-still bookkeeping
     intact while publishing `ComposeUiInputs` instead of writing UI onto the
     scene target.
   - `video_effect.rs` defers random per-frame film noise (`FgDeferredNoise`)
     to post-interpolation so optical flow does not track random static.
   - `fg_present_compose.wgsl` runs synchronously on the render thread into
     immutable per-slot textures (`slot.composed[0]` for generated,
     `slot.composed[1]` for real) before handing off to the presentation
     threads, eliminating any texture race with `ScreensCamera` redrawing
     `screens` on frame `N + 1`.
   - Offscreen scene targets are allocated as non-sRGB (`Bgra8Unorm` /
     `Rgba8Unorm`) with an sRGB render-view alias so Bevy encodes sRGB once on
     render while FidelityFX reads raw encoded bytes without double-sRGB
     darkening.
3. **Async-overlapped dispatch & paced dual-frame presentation** (`crates/game/src/frame_gen/presenter.rs`, `third_party/bevy_render/src/view/window/frame_gen.rs`):
   - A small `WindowPresenter` trait in `bevy_render` redirects the primary
     window to a triple-buffered offscreen target only while frame generation
     is attached (`display.frame_gen = "off"` keeps zero overhead and allocates
     no FG context).
   - `render::capture_and_kick` starts `"fsr_fg"` command recording at
     `RenderGraphSystems::Begin` so all ~24 FidelityFX compute passes record in
     parallel with Bevy's `RenderGraph` (~0.01 ms wait in `FgPresenter::present`).
   - `fg_pacer` tracks GPU completion via `queue.on_submitted_work_done` and
     non-blocking `PollType::Poll` ticks (avoiding `wgpu-core`'s
     `snatchable_lock` convoy under `PollType::Wait`) and feeds AMD's 10-sample
     `FramePacing` estimator.
   - `fg_presenter` submits each swapchain copy before waiting for the pacing
     deadline and spaces both interpolated and real frames evenly from
     `last_present + interval` over a 3-slot presentation ring.
   - `PresentMode::Mailbox` is banned while FG is active (replaced with
     `Immediate` or `Fifo`) and swapchain latency stays at least `2` so
     dual-frame presentation never drops frames or starves acquisition.
   - `display::paced_rate_for_fg` halves the active play frame cap (`frame_limit`
     and `PLAY_CEILING`) while FG is generating so the player's cap bounds
     presented output FPS.
4. **Deterministic frame gating & fault isolation** (`crates/game/src/frame_gen/gate.rs`):
   - **Disabled**: off in settings, device unsupported, worker failed, MSAA > 1,
     headless, or external frame generation (`ExternalUpscalers::optiscaler` /
     `dlss_fg`) detected.
   - **Bypass (1x direct)**: loading screens, movies/splash, active
     `FadeCamera` (`fade_alpha > 1e-4`), open menus (`UiOpen`), docked stills,
     unfocused or tiny (< 64x64) windows, stopped photo mode, `bare` captures,
     pending screenshots, ReShade depth debug, or inactive scene camera.
   - **Reset (history primed, 1x real presented)**: first active frame,
     `TemporalCut` (camera cut >= 2 m, 30 deg, or 2 deg FOV), window/AA/vsync
     change, or frame delta > 250 ms.
   - All `sp-fidelity` calls run inside `crate::crash::catch_panic`; any worker
     error degrades cleanly to normal 1x presentation and notifies the player.

## Player setting & diagnostics

- **Setting**: `display.frame_gen` (`"off"` default, `"fsr3"`), exposed in
  **Options -> Graphics -> Quality** as **Frame Generation**.
- **Environment variables**:
  - `KJK_FG=off|fsr3` — override the saved setting.
  - `KJK_FG_OUTGOING=0|1` — toggle SDK-P34 outgoing-geometry reconstruction (default `1`).
  - `KJK_FG_DEBUG=tear,pacing,reset,view,only_gen` — AMD diagnostic overlays / generated-only output.
  - `KJK_FG_FAIL=1` — force context creation failure to test automatic 1x fallback.
  - `KJK_FG_DUMP_DIR=<dir>` and `KJK_FG_DUMP_SKIP=<n>` — save paired `frame_NNNN_gen.png` and `frame_NNNN_real.png` captures.
  - `KJK_PASS_TIMES=1` — logs `pass times: fsr_fg own passes ... ms`.
- **Telemetry**: `performance.txt` (F12 bug report) and `DumpFacts["frame_gen"]`
  record presented FPS, p50/p95/p99/max present intervals, generated/bypass/reset
  frame counts, and failure state.
