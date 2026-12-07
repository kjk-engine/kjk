# Crates of others

kjk builds the crates in this folder instead of the ones on crates.io. Each
one is a copy of a published crate with a small change. The workspace's
`[patch.crates-io]` table in `Cargo.toml` points cargo at these copies. They
are not members of the workspace, so kjk's lints and formatting do not apply
to them.

## sp-fidelity 0.3.4

The copy is sp-fidelity 0.3.4 from crates.io, under the MIT licence in
`sp-fidelity/LICENSE.txt`. The crate's `vendor/` folder, which holds AMD's
original FidelityFX SDK sources, is left out because no build reads it.
AMD's copyright notice and licence from that folder are also in
`LICENSE.txt`.

Two kinds of changes are carried in this copy:

1. **naga SPIR-V pointer-to-struct-field workaround** (accumulate passes):
   - `shaders/wgsl/fsr3upscaler/ffx_fsr3upscaler_upsample.wgsl` updates the
     rectification box through a local variable and writes it back to the pass
     data afterwards.
   - `shaders/wgsl/fsr2/ffx_fsr2_accumulate.wgsl` always writes the reprojected
     coordinates through local variables. The crate already did this for
     browsers.

   Without this change, naga 30.0.1 panics while it converts the accumulate pass
   to SPIR-V ("Expression [N] is not cached!"), because naga's SPIR-V writer
   cannot pass a pointer to a struct field (`&params.field` or
   `&((*data).field)`) as a function argument. Every Vulkan system (Windows
   Vulkan, Linux, Steam Deck) hits the panic.

2. **FSR 3.1 compute & startup performance**:
   - `shaders/wgsl/fsr3upscaler/ffx_fsr3upscaler_{upsample,prepare_inputs,prepare_reactivity,shading_change_pyramid}.wgsl`:
     adds `FFX_UNROLL` (and constant array indexing for `fSamples[9]` in
     `upsample.wgsl`) on the fixed-bound 3×3 / 5-tap / 9-tap loops that HLSL
     marks `[unroll]`. Because naga translates WGSL `for` loops to `while(true)`
     loops, Metal otherwise refuses to unroll them and spills local arrays to
     thread-local memory.
   - `shaders/wgsl/fsr3upscaler/ffx_fsr3upscaler_reproject.wgsl` and
     `ffx_fsr3upscaler_sample.wgsl`: routes non-LUT reprojection
     (`REPROJECT_USE_LANCZOS_TYPE != 1`, used on non-RDNA GPUs including Apple
     Silicon and NVIDIA) to `Lanczos2Approx` instead of trigonometric
     `sin(pi*x)/(pi*x)`, and hoists the four horizontal Lanczos weights out of
     the 4×4 row loop.
   - `src/fsr3upscaler/component.rs`: compiles only the 7 core pipelines during
     `ffx_fsr3_upscaler_context_create` and lazily compiles the 4 optional
     pipelines (`rcas`, `accumulate_sharpen`, `generate_reactive`, `debug_view`)
     on first dispatch.

The copy can be removed once upstream `sp-fidelity` and `naga` include these
fixes.

## sp-fidelity-wgpu 0.3.4

The copy is sp-fidelity-wgpu 0.3.4 from crates.io, under the MIT licence in
`sp-fidelity-wgpu/LICENSE.txt`.

1. `Cargo.toml` drops wgpu's `gles` and `webgpu` features, asking wgpu only for
   the Vulkan, Metal and DirectX 12 backends so builds with FSR have the same
   backends as builds without it.
2. `src/lib.rs`:
   - Hoists constant-buffer `copy_buffer_to_buffer` uploads ahead of the compute
     dispatch loop when all compute jobs in the batch use distinct pipelines
     (every normal FSR 3.1 frame), avoiding interleaved blit↔compute encoder
     switches between the 7 FSR passes.
   - Caches the per-texture `(texture, mip, color_bits) -> BindGroup` used by
     `execute_clear` (cleared on `destroy_backend_context`) instead of creating
     a new `TextureView`, uniform `Buffer`, and `BindGroup` on every frame's
     clear jobs.
   - Accepts an optional `Arc<wgpu::PipelineCache>` (`set_pipeline_cache`) and
     passes it to every `create_compute_pipeline` call so compiled FSR shaders
     reuse the persistent Vulkan pipeline cache across launches.

The copy can be removed once upstream `sp-fidelity-wgpu` leaves backend
selection to the caller, exposes pipeline cache wiring, and batches CB uploads /
clear bind groups.

## bevy_render 0.20.1 & bevy_shader 0.20.1

The copies are `bevy_render` 0.20.1 and `bevy_shader` 0.20.1 from crates.io
(MIT OR Apache-2.0):

1. `bevy_shader/src/shader_cache.rs`: adds read-only `get_cached` /
   `compile_uncached` and write-side `insert_compiled` / `record_pipeline` so
   multiple shader variants can run `wesl::compile` and Naga translation
   concurrently under a shared `RwLock::read()`.
2. `bevy_render/src/render_resource/pipeline_cache.rs`:
   - Replaces the global `Mutex<ShaderCache>` with `RwLock<ShaderCache>` plus
     per-`(AssetId<Shader>, ShaderDefVal[])` deduplication gates so distinct
     shaders compile in parallel across `AsyncComputeTaskPool`, while
     serializing `wgpu::Device::push_error_scope` / `pop` inside `load_module`.
   - Adds `PipelineCache::set_wgpu_pipeline_cache` and forwards it to every
     `create_render_pipeline`, `create_compute_pipeline`, and
     `create_mesh_pipeline` call instead of `cache: None`.
   - Opens a trace span named `create pipeline`, with the pipeline's label,
     around the start of each pipeline's creation, and a span named
     `shader module` around each shader module's compilation. A trace
     (`KJK_PERF=1`) then shows which pipelines a frame compiled and how long
     each took. On macOS a pipeline is compiled whole inside its span.

The copies can be removed once upstream Bevy supports persistent
`wgpu::PipelineCache` and parallel `ShaderCache` compilation.

## gilrs 0.11.2 & gilrs-core 0.6.8

The copies are `gilrs` 0.11.2 and `gilrs-core` 0.6.8 from crates.io
(`Apache-2.0/MIT`, with `LICENSE-APACHE` and `LICENSE-MIT` from upstream):

1. `gilrs/src/mapping/mod.rs` & `gilrs/src/gamepad.rs`: honours the trailing
   `~` inversion modifier in `SDL_GameControllerDB` mappings for stick axes
   (backport of upstream `9949d168`, unreleased after 0.11.2) and extends it to
   analog trigger mappings (`1.0 - val`, per SDL's convention), fixing inverted
   stick axes and triggers on controllers whose SDL entry uses `~`.
2. `gilrs/SDL_GameControllerDB/gamecontrollerdb.txt`: refreshed from upstream
   `mdqinc/SDL_GameControllerDB` (adds mappings published after May 2026).
3. `gilrs/src/ff/server.rs`: skips redundant zero-magnitude force-feedback
   writes when a controller is not vibrating (backport of upstream `5d30414d`),
   preventing Nintendo Switch Pro controller firmware hangs.
4. `gilrs-core/src/platform/windows_wgi/gamepad.rs`:
   - Checks `GetForegroundWindow` / `GetWindowThreadProcessId` before ignoring
     all-zero unfocused `RawGameController` readings (releasing held buttons
     and switches and recentering axes to their initial focused rest reading
     instead of converting `0.0` into `-32768` / `-1.0`), avoiding both
     unfocused stick slams and false positives on 2-axis D-pad controllers.
   - Falls back to process-local COM `IUnknown` identity (logging a one-time
     warning) when `RawGameController::NonRoamableId()` fails (e.g.
     `E_INVALIDARG` / `0x80070057`, upstream gilrs issue #208 on Windows 11
     24H2/25H2).
   - Waits for `EventType::Connected` before inserting a newly discovered
     hot-plugged controller in `handle_event` (backport of upstream `6d8c47c`),
     preventing an index-out-of-bounds panic in `gilrs::Gilrs::gamepad`.
5. `gilrs-core/src/platform/macos/{io_kit,gamepad}.rs`: moves D-pad usages from
   the Button page to `PAGE_GENERIC_DESKTOP` (backport of upstream `409fef63`)
   so controllers with more than 15 buttons (such as Xbox Elite Series 2) do
   not report extra buttons as D-pad presses on macOS.

The copies can be removed once upstream `gilrs` and `gilrs-core` release these
fixes on crates.io.

## transform-gizmo 0.11.0 and transform-gizmo-egui 0.11.0

The copies are transform-gizmo 0.11.0 and transform-gizmo-egui 0.11.0 from
crates.io (https://github.com/urholaukkarinen/transform-gizmo, by Urho
Laukkarinen), under MIT OR Apache-2.0. They draw the level editor's move,
rotate and scale handles. The licence files in each folder are the project's
own, from its repository. The crates.io packages leave them out.

Two changes are carried in these copies:

1. Their `epaint` and `egui` dependencies take no default features. The
   default features pull egui's own fonts into the program, under OFL-1.1
   and the Ubuntu font licence, which kjk's licence list (`about.toml`) does
   not take. KJK-SDK draws with the system's fonts instead.
2. `transform-gizmo-egui`'s example dependency (`eframe`) is gone.

The copies are for egui 0.36 alone. From egui 0.37 on, egui and epaint ship
their fonts only to a program that asks for them, so the crates.io packages
need no change. `bevy_egui` and `transform-gizmo` have no release for egui
0.37 yet. When both have one, KJK-SDK moves to egui 0.37, and these two
folders and their `[patch.crates-io]` entries are removed. KJK-SDK and the
save editor are then built on one egui.

To move one of them to a newer version, copy the new package from cargo's
registry over its folder and make the same changes again.
