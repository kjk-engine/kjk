# Crates of others

kjk builds the crates in this folder instead of the ones on crates.io. Each
one is a copy of a published crate with a small change. The workspace's
`[patch.crates-io]` table in `Cargo.toml` points cargo at these copies. They
are not members of the workspace.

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
   - Raises `KEPT_GROUPS` from `2` to `16` so multi-mip optical-flow pyramid
     passes and triple-buffered frame-generation slots hit cached bind groups
     instead of recreating views and descriptor sets every frame.
   - Tracks `TextureBufferSync` (`Clean` / `BufferDirty` / `TextureDirty`) and a
     short epoch TTL on texture-buffer mirrors so external optical-flow
     resources (`of_vector`, `of_scd`) stay cached across frames instead of
     being pruned and rebuilt every frame. `restore_buffer_bindings` only
     flushes when an observer is attached, zero clears on buffer-backed textures
     fast-path to `encoder.clear_buffer`, and `destroy_backend_context` releases
     dead backings immediately.
   - Adds `set_queue` and a reusable bump-allocated `constant_staging` buffer in
     `stage_constants` so FSR upscaling and frame generation reuse a single
     upload buffer instead of allocating 3–4 transient CBV buffers per frame.
3. `src/presentation/pacing.rs`: ramps `FramePacing::sample` smoothly from the
   first valid interval after a reset instead of returning `0` for 10 frames and
   clumping early frame-generated presents.

The copy can be removed once upstream `sp-fidelity-wgpu` leaves backend
selection to the caller, exposes pipeline cache and queue wiring, tracks
texture-buffer dirty state across frames, and warm-starts frame pacing.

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
   - Adds `PipelineCache::set_render_pipeline_hook`. The function it sets
     sees every render pipeline's descriptor as that cache's
     `queue_render_pipeline` queues it, and may change it. The hook belongs
     to one cache, so another app in the same process is not affected. While a view has the normal prepass, kjk's main opaque pass
     has a second colour target for the shading normals
     (`crates/game/src/detail_normals.rs`). wgpu draws a pipeline only in a
     pass with the same colour targets, so the hook gives that target to
     every pipeline of the pass, Bevy's `StandardMaterial` ones included,
     whose `specialize` kjk cannot change.
3. `bevy_render/src/view/window/frame_gen.rs` (plus call-site hooks in
   `view/window/mod.rs` and `renderer/mod.rs`):
   - Adds the `WindowPresenter` trait and `PrimaryWindowPresenter` resource so
     FSR 3.1 Frame Generation can redirect the primary window to a
     double-buffered HUD-less offscreen target, configure the surface for paced
     dual-frame presentation (non-sRGB view alias, `COPY_DST` when supported,
     at least 2 frames of swapchain latency, banning `PresentMode::Mailbox`), and
     drain presentation threads cleanly across resizes and surface rebuilds.
   - Adds `WindowPresenter::owns_swapchain` and passes the device, surface, and
     configuration to `on_surface_configured`. When the presenter owns the
     primary swapchain on Vulkan, `create_surfaces` unconfigures wgpu's native
     swapchain and leaves swapchain ownership to the presenter's dedicated
     present queue.
   - Keeps Wayland's `needs_initial_present` commit and `Screenshot` captures
     working, and leaves Bevy's normal direct swapchain path untouched when no
     presenter is active.
   - Adds the `RenderLatencyHooks` trait and the `PrimaryWindowLatencyHooks`
     resource for kjk's low latency mode (`crates/game/src/latency/`). The
     render thread calls the hooks when it starts and ends a frame's
     commands, before and after it presents the primary window, and before
     and after it configures the primary window's surface. kjk uses these
     calls to time each frame and to send NVIDIA's latency markers.
     `prepare_windows` also calls the last two when it configures an outdated
     surface again. Without them the latency code kept the destroyed
     swapchain and passed it to the driver, which crashed the game
     (issue 1373). If the surface is still outdated after that, the next
     frame asks the surface again what it can do.
4. `bevy_render/src/renderer/mod.rs`: the raw Vulkan instance is made only
   when the allowed backends include Vulkan, so `WGPU_BACKEND=dx12` still
   picks DX12. When a Vulkan driver loads but offers no usable adapter, the
   renderer is made again through wgpu's own choice among every allowed
   backend, which is DX12 on Windows. Upstream Bevy stops with "GPU not
   found" in that case. The adapter choice moved into `select_adapter` so
   that both tries use it.
5. `bevy_render/src/settings.rs`: keeps wgpu's `VALIDATION_INDIRECT_CALL`
   flag only on Windows. Bevy keeps the flag whenever the backends include
   DX12, and `Backends::all()` names DX12 on every system. So the flag stayed
   on for Metal and for Vulkan on Linux, where it adds a pre-pass to every
   render pass. On Metal that pre-pass also gives each render pass a Metal
   command buffer of its own (see the wgpu-core entry below).
6. `bevy_render/src/texture/gpu_image.rs`: an image that is replaced by one
   with the same texture descriptor keeps its texture, and its new data is
   written into every mip level and layer, in the image's data order, as
   wgpu's `create_texture_with_data` writes a new texture. Upstream wrote
   all the data into mip level 0 as if the image had no mipmaps and no
   layers. An array with mipmaps then had its second layer filled with the
   first layer's mipmaps. The in-place texture changes of look work
   replace images this way.

   A texture that the graphics card has no memory for no longer ends the
   program (issue 1310). Upstream made a new texture with
   `create_texture_with_data`, and a refused allocation went to the
   uncaptured error handler, where kjk quits on any out-of-memory error.
   The copy now makes the texture inside an out-of-memory error scope
   (`made`, `made_with_data`), and writes its data the same way
   `create_texture_with_data` does.
   - An image whose texture did not fit waits for up to 4 frames
     (`WAIT_FRAMES`) as `RetryNextUpdate`. Each try lets the graphics card
     finish the frames it was given (`not_fitted`, at most once every
     8 ms), so that the textures of an area the party left are freed.
   - After the wait, the image is made without its largest mip level, then
     without its two largest, and so on, until it fits
     (`fitted_texture`, `without_top_levels`). The `GpuImage` keeps the
     smaller descriptor. The first 16 smaller textures are logged under the
     target `video_memory`. A texture that was made but whose data the
     driver had no memory for is destroyed at once, so that the next,
     smaller try can use its memory.
   - An image replaced by one with the same descriptor writes its new data
     into its old texture inside the same kind of error scope. When the
     driver refuses the memory for that write, the image waits as above.
     The image keeps its old texture view only when its old texture was
     kept.
   - A texture whose longest side is 256 texels or less
     (`SMALLEST_SIDE_UNDER_BUDGET`) is never made smaller, and only the
     driver can refuse it.
   - An image without data, such as a render target, waits until it fits.
   - A program can set a check that every texture made from data passes
     first (`set_texture_room`). kjk's `video_memory` module sets it from
     the card's memory budget, so that a texture is made smaller before the
     driver refuses it. Without a check, only the driver decides, and a
     texture that fits is made exactly as before.
   - `textures_reduced` and `textures_not_fitted` count the smaller
     textures and the tries that did not fit. `RenderAsset::unload_asset`
     forgets the wait of an image that is removed.
   - A program can also set two callbacks (`set_texture_events`). The copy
     calls `made` for every texture it makes from data, with the image's id,
     its size in bytes and how many mip levels it left out. It calls
     `not_fitted` for every try that did not fit. kjk's `video_memory`
     module uses `made` to know which textures were made smaller, so that
     it can make them whole again later, and `not_fitted` to ask the main
     world to free memory at once.
7. `bevy_render/src/render_resource/reload_report.rs` (new), with calls in
   `pipeline_cache.rs`: one log line, under the target `shader_reload`,
   for every shader that is replaced while pipelines use it. The line
   gives how many pipelines were queued again and when they were all
   ready, how long after the file was written the program noticed it
   (`note_shader_file`, which kjk's `shader_checks` calls), the time of
   the WESL links, of naga's modules and of the driver's pipeline
   creation, and the frame that first drew them. On macOS the driver's
   time holds naga's Metal output, Metal's library compile and Metal's
   pipeline state together, because wgpu-hal times none of them apart.
   `KJK_SHADER_DUMP=folder` also writes the final text of every shader
   there (`load_module`).
8. `bevy_render/src/render_resource/pipeline_cache.rs`: a shader reload
   that never stops the frames or the program.
   - A pipeline that a reload queues again keeps its last pipeline
     (`CachedPipeline::kept`), and the getters return that one, so the
     old look draws while the new one is created. When every pipeline of
     the reload is ready, they all change in the same frame. A pipeline
     whose new version fails keeps its last one, and its error is logged.
     `CachedPipeline::queued_again` counts how many times a pipeline was
     queued again, so that kjk's warm-up can tell that a pipeline it gave
     up waiting for is being created anew.
   - When `catch_refused_pipelines` is on, each pipeline is created
     inside a validation error scope (`created`). A pipeline the driver
     refuses, such as one whose binding is not in its layout, is then an
     error of that pipeline instead of one that stops the program. kjk
     turns it on only when it reads its shaders from disk, so a player's
     game still quits on such an error, as in Bevy. `bevy_render`'s
     manifest turns on wgpu's `std` feature, which makes the error scopes
     per thread, so pipelines on several threads each have their own.
   - On macOS, Bevy creates every pipeline on the render thread, inside
     one frame. A pipeline that keeps its last one is now created on a
     worker thread when `compile_reloads_off_thread` is on, which kjk does
     when it reads its shaders from disk. While `compile_new_off_thread` is
     on, every pipeline is created on the worker threads. kjk turns that on
     while a warm-up runs, whose pipelines the loading screen waits for. Any
     other new pipeline is created as before.
9. `bevy_shader/src/shader_cache.rs` and `bevy_shader/src/declarations.rs`
   (new): a shader edit queues again only the pipelines whose variant used
   a declaration that changed. Each linked WESL variant keeps the names of
   the declarations it used from each module (WESL's
   `CompileResult::used_items`), and the cache keeps which pipelines use
   each variant. When a WESL shader is replaced, its old and new sources
   are compared declaration by declaration, as wgsl_parse prints them, so
   an edit of a comment or of spacing changes nothing. A variant that used
   none of the changed declarations keeps its module, and its pipelines
   keep drawing. Upstream dropped every variant of the shader and of every
   shader that imports it. Every variant is still dropped when the edit
   touches the imports, the directives or a `const_assert`, removes a
   declaration, or adds a declaration under a name that an old declaration
   mentions.
   `ShaderCache::record_pipeline` takes the variant's shader defs, and
   `bevy_shader` depends on `wgsl-parse`, which WESL already uses. The
   tests of this patch are in `declarations.rs`
   (`cargo test -p bevy_shader --lib`).

10. `bevy_shader/src/source_hook.rs` (new), with its calls in
    `shader_cache.rs` and `declarations.rs`, and
    `PipelineCache::set_shader_source_hook` in `bevy_render`: a hook that a
    program sets on one shader cache (`ShaderCache::set_source_hook`). It
    has two parts.
    - `SourceHook::rewrite` gives the text of a WESL module for one link,
      with the link's root module and features. `ShaderResolver` calls it
      where it hands a module's source to WESL, and an error fails the link
      with the shader's path.
    - `SourceHook::compared` gives the text that an edit compares a function
      by, in place of its own text. With a hook, a module's declarations are
      read as it loads, so that the first edit compares against the texts
      of that time.

    The hook belongs to one cache, like `set_render_pipeline_hook`, so
    another app in the same process is not affected. A cache without a hook
    links and compares every module as upstream does. These two calls are
    the copy's whole part of kjk's look-dev rewrite of the main shader
    (`docs/MAIN-SHADER.md`, "In a look-dev build"). The rewrite itself, its
    table of numbers and its tests are kjk's own code, in
    `crates/shader_lookdev` and `crates/approved_tests`. The copy's test of
    the hook is in `declarations.rs` (`cargo test -p bevy_shader --lib`).
11. `bevy_render/src/material_bind_groups.rs`: a material that builds its
    bind group itself (`AsBindGroupError::CreateBindGroupDirectly`) frees
    its previous bind group when it is prepared again. Upstream stored the
    new bind group in a new slot and overwrote the old slot's number
    without freeing it, so every change of such a material kept the old
    bind group and its buffers until the program ended. kjk's grass and
    room materials take that path while ray queries are available. In
    401dxn on 2026-12-20 the lightning's flash changed the grass materials
    in many frames, and an idle kjk Studio grew by about 2 GB a minute
    (795,361 buffers in four minutes) until it passed 30 GB.

11. `bevy_render/src/render_resource/pipeline_cache.rs` (`impl Drop for
    PipelineCache`): a pipeline cache that is dropped cancels the pipelines
    still being created on worker threads. One that has not started never
    starts, and the cache waits for the ones that are running, for at most
    5 s in all. A headless run that quits soon after it starts, such as CI's
    short demo of kjk Studio on llvmpipe, otherwise ended the process while
    the driver still compiled on those threads, and crashed at exit. The
    cache cancels every pipeline first and then waits for them together,
    so a queued pipeline cannot start while the cache waits for another.
    It logs a warning when it stops waiting at the 5 s limit. On macOS a
    new pipeline is created on the render thread. The cache waits there
    only for pipelines of the background lane (12), and for pipelines that a
    shader reload is creating again on a worker thread.

12. `bevy_render/src/render_resource/pipeline_cache.rs`
    (`PipelineCache::set_background`, `is_background` and `process_queue`):
    two lanes for creating pipelines. A program names the render pipelines
    of the background lane with `set_background`, and every other pipeline
    is urgent. `process_queue` starts every queued urgent pipeline first. A
    queued background pipeline starts only once no urgent pipeline is
    queued, being created or waiting for its shader to load, so it takes no
    processor time from one that a loading screen waits for. An urgent
    pipeline that the program names with `set_stuck` does not hold back the
    background ones, because nothing waits for it any more. A background
    pipeline also starts only while fewer than 1 or 2
    background pipelines are being created: half of the async compute
    threads, at least 1 and at most 2. Background pipelines are created on
    those threads on macOS too, where upstream creates every pipeline on the
    render thread. The render thread would otherwise stop for a pipeline that
    nothing on screen draws with yet. With synchronous creation, 1 background
    pipeline starts in each frame, on the render thread.
    Upstream hands every queued pipeline to the async compute threads in
    the order of a hash set. kjk warms the pairs a module's creatures may
    need later in the background lane (`crates/game_render/src/lanes.rs`).
    On a cold driver cache each of those pipelines compiles for seconds,
    and a pipeline that a creature on screen waits for would otherwise
    come after all of them. A pipeline left out of a later call moves back
    to the urgent lane, and a background pipeline that is already being
    created finishes as it is. Each frame, `process_queue` first drops
    from its set of background pipelines being created every pipeline that
    is not being created any more. A shader reload (`set_shader`,
    `remove_shader`) queues a pipeline that is being created again.
    Without this, that pipeline kept its place in the set for good, and no
    background pipeline started again. `block_on_render_pipeline` makes a
    pipeline that is still queued urgent and starts it before it waits.
    Upstream waits only for a pipeline that is being created, so it would
    return without one that is waiting for its turn in the background lane.

13. Buffers and textures that the graphics card has no memory for no longer
    end the program (issue 1310). Upstream sent such a refusal to the
    uncaptured error handler, where kjk quits on any out-of-memory error.
    - `bevy_render/src/renderer/render_device.rs`: `RenderDevice` has
      `try_create_buffer`, `try_create_texture`,
      `try_create_buffer_with_data` and `try_make`. Each makes the resource
      inside an out-of-memory error scope and returns `None` when the driver
      refuses it. After the first refusal, it lets the graphics card finish
      the frames it was given (`settle`, at most 500 ms, at most once every
      8 ms) and tries once more. `try_create_buffer_with_data` maps the
      buffer only after the driver made it, because wgpu panics when a
      refused buffer is mapped. `set_allocation_refused` sets a callback
      that the copy calls once for every resource the driver refused. kjk's
      `video_memory` module uses it to free memory at once.
    - The same file keeps a spare buffer of 32 MiB (`keep_spare`,
      `free_spare`, `has_spare`). kjk makes it while memory is not short.
      `create_buffer_freeing` and `create_buffer_with_data_freeing` make a
      buffer at its whole size. When the driver refuses it, they free the
      spare buffer, let the card finish its frames, and try once more. When
      that is refused too, they make the buffer as upstream does, so that
      the refusal reaches the render error handler as before. No buffer is
      ever made smaller than its users expect.
    - `bevy_render/src/slab_allocator.rs`: a mesh slab that has to grow
      keeps its old buffer and its old size when the larger buffer is
      refused (`reallocate_slab`). `copy_element_data` returns false when
      the data of an allocation does not fit in the slab's buffer, or when
      the buffer of a large mesh is refused, and leaves the allocation
      pending.
    - `bevy_render/src/mesh/allocator.rs`: a mesh whose data did not fit
      gives back all its allocations and waits in `MeshAllocator::deferred`.
      The allocator tries the waiting meshes again every 8 frames
      (`DEFERRED_EVERY`). The 8 frames start when the first mesh begins to
      wait, so that new meshes that do not fit never put the next try off.
      A waiting mesh is not drawn. A waiting mesh that is
      removed or replaced stops waiting. `meshes_allocated_late` lists the
      meshes that waited and were allocated in this frame, so that kjk can
      extract the entities that use them again. Bevy read their first vertex
      and index while the mesh had none.
    - `bevy_render/src/render_resource/buffer_vec.rs`,
      `storage_buffer.rs` and `uniform_buffer.rs`: a buffer vector, a
      storage buffer or a uniform buffer makes its buffers with
      `create_buffer_freeing` or `create_buffer_with_data_freeing`. Their
      users bind the whole length of the data they wrote, so a buffer
      smaller than that data would hand the graphics card a range outside
      the buffer. The sparse buffer vectors, the texture cache and the
      render targets of optional passes still make their resources the
      upstream way. A refusal there reaches kjk's render error handler. That
      handler forgives such errors in up to 8 frames close together before
      it ends the program.
    - `bevy_render/src/error_handler.rs`: a validation or internal error
      replaces an out-of-memory error of the same frame, so that kjk never
      forgives a program error that came after an out-of-memory error.

14. `bevy_render/src/renderer/render_context.rs` and
    `bevy_render/src/render_phase/draw_state.rs`: a command encoder with 32
    draw calls or more (`FINISH_EARLY_DRAWS`) is finished as soon as its
    system ends. Finishing an encoder is where wgpu checks and translates its
    commands, and it takes longer than recording them. Upstream finishes
    every encoder of a frame together, just before the frame is submitted,
    and the render thread waits for the longest one. A camera's schedule
    applies its systems' deferred state only at its end, so
    `RenderContext` hands a large encoder to one of two threads of its own
    (`finishers`) when it is dropped. The compute task pool would do this
    too, but the main thread's systems wait for that pool. `TrackedRenderPass`
    counts the draw calls. The command buffer keeps its place in the order,
    and smaller encoders are finished as before. A pending buffer that is
    dropped, as after a panic, waits for its thread first. A panic while
    finishing is raised again on the render thread.
    `KJK_FINISH_EARLY=0` turns this off, to test whether these threads cause a
    lost device.

15. `bevy_render/src/render_resource/pipeline_cache.rs`:
    `PipelineCache::read_render_pipeline_descriptor` reads the descriptor of
    a render pipeline, also of one that was queued in the same frame. Upstream's
    `get_render_pipeline_descriptor` panics for such a pipeline.
    `game_render`'s `prepass_material` uses it to see whether a prepass
    pipeline reads the material.
16. `bevy_render/src/render_asset.rs`: four changes to the limit on what a frame
   uploads (`RenderAssetBytesPerFrame`), which kjk sets in
   `crates/game/src/load_memory.rs`. `uploads_held` tells how many assets wait
   for the limit, so that the loading screen stays up until the new area is
   uploaded whole. An asset that is drawn already is updated even when the
   limit is reached. And the limit holds in `extract_render_asset` too, because
   the mesh allocator uploads every extracted mesh before `prepare_assets`
   looks at the limit. Upstream removes its old version first, so it would vanish
   from the picture until its turn came. `take_late_uploads` gives the assets
   that the limit held back once they are uploaded. `bevy_pbr` never draws an
   object whose mesh was missing when it first looked at it, so kjk marks these
   objects as changed. Any other use of the limit must do that too.

The `shader_cache` patch and the `pipeline_cache` patch's
`set_wgpu_pipeline_cache` can be removed once upstream Bevy supports
persistent `wgpu::PipelineCache` and parallel `ShaderCache` compilation.
Upstream Bevy has nothing like `set_render_pipeline_hook` or the trace
spans, so those two parts of the `pipeline_cache` patch must be carried to
every Bevy upgrade for as long as `detail_normals` and the traces use them.
The `view/window/frame_gen.rs` seam is maintained as a small isolated
submodule across Bevy upgrades.
The `settings.rs` patch can be removed once upstream Bevy keeps the flag
only where DX12 can run.
The `renderer/mod.rs` patch can be removed once upstream Bevy's raw Vulkan
init falls back to the other backends by itself.
The `gpu_image.rs` patch can be removed once upstream Bevy writes every mip
level and layer of a replaced image, and lets a program recover from a
texture that the graphics card has no memory for. The `render_device.rs`,
`slab_allocator.rs`, `mesh/allocator.rs`, buffer and `error_handler.rs`
parts of item 13 can be removed once upstream Bevy lets a program recover
from a buffer that the graphics card has no memory for. The
`material_bind_groups.rs` patch can be removed once upstream Bevy frees a
directly built bind group's old slot. The reload report, the
declaration-level invalidation and the source hook have no upstream
counterpart and are carried as they are. The wait at the cache's drop can
be removed once upstream Bevy waits for its pipeline tasks at exit. The two
lanes have no upstream counterpart and are carried as they are.
Item 14 can be removed once upstream Bevy finishes an encoder when its
system ends.
Item 15 can be removed once upstream Bevy reads the descriptor of a queued
pipeline without a panic.
Item 16 can be removed once upstream Bevy keeps an asset's old version until the
new one is uploaded and tells how many assets still wait.

## wgpu-core 30.0.1

The copy is `wgpu-core` 30.0.1 from crates.io (`MIT OR Apache-2.0`, with
`LICENSE.APACHE` and `LICENSE.MIT` from upstream):

1. `src/command/pass.rs`: in `flush_bindings_helper`, skips pushing a duplicate
   `AsAction::UseTlas` entry when the same `Arc<Tlas>` is already present in the
   trailing `UseTlas` run of `state.base.as_actions` (scanning back until any
   `AsAction::Build`). Without this change, every material draw call in a pass
   that binds a TLAS appends another `UseTlas` action (hundreds per frame), and
   queue submission re-locks and walks every BLAS dependency for each duplicate
   entry, adding several milliseconds of CPU time to `graph_ms` in scenes with
   many TLAS instances.
2. `src/command/render.rs`, `src/command/compute.rs`,
   `src/command/memory_init.rs` and `src/device/queue.rs`: on Metal, passes
   share one Metal command buffer. wgpu closes the open command buffer before
   every render or compute pass and opens a new one, so that it can put a
   pre-pass buffer in front of the pass for barriers, query resets and
   clears. On Metal, barriers and query resets record nothing, so these
   buffers are mostly empty. Each Metal command buffer still takes one of a
   small number of slots, and Metal blocks the CPU while every slot waits on
   the GPU. With the change, a pass goes into the command buffer that is
   already open, unless a surface that was discarded earlier in the same
   command buffer needs a clear, or indirect draw validation is on. A pass
   that has no pre-pass work after all records its barriers and returns
   without opening a pre-pass buffer. At submit, the "Transit" buffer is
   opened only when memory initialisation records a clear. Other backends
   are unchanged.
3. `src/auto_times.rs` (new), `src/lib.rs`, `src/device/resource.rs`, and the
   start of `begin_render_pass` in `src/command/render.rs` and of
   `begin_compute_pass` in `src/command/compute.rs`: timestamps for every
   pass, for kjk's perf server (`crates/game/src/perf_server.rs`). A query
   set made under the label `kjk_auto_pass_times` is registered. While kjk
   holds a frame's range of that set open, every render or compute pass that
   asks for no timestamps of its own is given a pair from it, one at the
   pass's start and one at its end, and is listed with its label. So the
   server times every pass with no timing code in the passes. While no range
   is open, a pass is left as it is, at the cost of one atomic load. The
   registered set is held weakly, so it does not keep its device alive, and
   a pass on another device than the set's is given no pair.
4. `src/track/mod.rs`, `src/track/metadata.rs`, `src/track/buffer.rs` and
   `src/track/texture.rs`: command buffers reuse their resource trackers.
   A command buffer's tracker holds one entry for every buffer and every
   texture of the device, not only for those it uses. Upstream, each new
   command buffer allocates and fills these tables, and dropping it walks
   every entry. The usage scope of each pass is cleared and filled again in
   the same way. With the thousands of resources of an area and about 30
   command buffers a frame, this was a large part of the render thread's
   fixed cost on Vulkan. Now a dropped `Tracker` empties only the entries of
   the resources it used and goes back to a pool of up to 96, and
   `Tracker::new` takes one from that pool. The tracker is emptied before
   the pool is locked, because emptying it can drop the last reference to a
   buffer, a texture or a device. A usage scope's `clear` also resets only
   its members, and a compute pass that removes a resource from its usage
   scope resets that resource's entry. `ResourceMetadata` drops only its
   members. The entries of resources that are not members keep the value
   that `set_size` gives new entries, as before, so trackers behave as new
   ones.
5. `src/command/ray_tracing.rs` and `src/device/ray_tracing.rs`: implements
   in-place BLAS refit for `AccelerationStructureUpdateMode::PreferUpdate` when
   the BLAS carries `ALLOW_UPDATE` and has already been built (`built_index` is
   set), with staggered periodic full in-place rebuilds. The scratch allocation
   reserves `max(build_scratch_size, update_scratch_size)`, `map_blas` passes
   `AccelerationStructureBuildMode::Update` with
   `source_acceleration_structure: Some(raw)`, and the pre-build barrier covers
   prior `BUILD_OUTPUT` and `SHADER_INPUT` accesses. `Device::blas_refit_rebuild_period`
   uses period `6` on AMD integrated Vulkan GPUs (e.g. Steam Deck RADV Van Gogh,
   where skeletal refit degrades BVH traversal quickly), `300` elsewhere, and
   honours `KJK_BLAS_REFIT_PERIOD`; `Device::create_blas` staggers `refit_count`
   evenly across `1..=period` with an atomic counter.

The first change can be removed once upstream `wgpu-core` deduplicates
repeated `AsAction::UseTlas` tracking within a command encoder. The second
can be removed once upstream `wgpu-core` stops opening empty pre-pass and
transit command buffers on Metal. The third has no upstream equivalent. It
must be carried again with every wgpu upgrade for as long as kjk keeps its
perf server.
The fourth can be removed once upstream `wgpu-core` stops allocating and
walking a full tracker for every command buffer. The fifth can be removed once
upstream `wgpu-core` implements `PreferUpdate` in `map_blas`.

## wgpu-hal 30.0.1

The copy is `wgpu-hal` 30.0.1 from crates.io (`MIT OR Apache-2.0`, with
`LICENSE.APACHE` and `LICENSE.MIT` from upstream). Its `[[example]]`
sections are removed from `Cargo.toml`, because the examples are not copied.

1. `src/vulkan/swapchain/native.rs` and `src/vulkan/mod.rs`:
   - `Surface::set_latency_mode(true)` makes every later swapchain of that
     surface carry a `VkSwapchainLatencyCreateInfoNV` with `latencyModeEnable`
     set. The `VK_NV_low_latency2` extension needs this at swapchain creation,
     and upstream wgpu-hal offers no way to add it. kjk calls the function only
     when the device has the extension. A surface made through DXGI returns
     `false` and is not changed.
   - `Surface::set_next_present_id(u64)` chains a `VkPresentIdKHR` onto the
     next `vkQueuePresentKHR` on native Vulkan swapchains, and
     `set_next_submission_present_id(Option<u64>)` chains a
     `VkLatencySubmissionPresentIdNV` onto the next `vkQueueSubmit` on the
     calling thread. Together they bind NVIDIA low-latency markers to the
     matching GPU submission and present call.
   - `Surface::raw_native_surface()` exposes the raw `VkSurfaceKHR`, and
     `Surface::unconfigure_native(&Device)` tears down wgpu's native swapchain
     when kjk's dedicated present queue takes direct ownership of the surface's
     swapchain for Frame Generation.
2. `src/vulkan/mod.rs`: `get_unexpected_err` logs the name of the Vulkan error,
   and for the first error the calls that led to it. Upstream drops both and
   returns `DeviceError::Unexpected`. A lost device becomes
   `DeviceError::Lost` from every call. Upstream does this only for the calls
   whose documentation lists the error.

2. `src/tally.rs`, `src/lib.rs` and `src/metal/device.rs`: a tally of the
   graphics card's memory by label. When the environment variable
   `KJK_GPU_TALLY` is set, the Metal backend notes each buffer, texture and
   acceleration structure it makes, with its label and the bytes Metal
   allocated for it (`allocatedSize`), and forgets it when it is destroyed.
   `wgpu_hal::tally::report` sums the live ones by kind and label. kjk
   Studio's heap profiler (`crates/studio`, feature `heap-profile`) sets
   the variable and writes the report beside its heap snapshots. Without
   the variable, each creation and destruction only reads a flag.
3. `src/metal/apart.rs`, `src/metal/mod.rs` and `src/metal/device.rs`: a few
   named functions stay functions of their own in one shader's Metal text.
   `keep_apart` takes the names and a text that only this shader holds. Every
   later fragment shader with that text, unless it traces rays, gets
   `__attribute__((noinline))` in front of those functions. WGSL has no such
   attribute. Without it, Apple's shader compiler crashes on some variants of
   kjk's main shader. The library logs an error when none of the first 30 such
   shaders holds a named function, except for the names that only some of
   these shaders hold (`in_some`).
4. `src/metal/mod.rs` and `src/metal/command.rs`: a command buffer that Metal
   stopped is reported. Upstream takes it as finished, and its missing work
   shows nowhere. A command buffer also keeps the residency sets it was
   submitted with until it is done. Light bakes on a Mac still lose work now
   and then ("Caused GPU Hang Error"), and the cause is not known.

5. `src/vulkan/device.rs`: `pipeline_cache_get_data` reads the cache into a
   buffer with room for the header that wgpu-core puts in front of it.
   Upstream returns a full buffer, which then grows to twice its size.

The first change can be removed once upstream `wgpu-hal` lets an application
extend swapchain creation, queue submits, and presents, or exposes dedicated
present queue ownership. The second can be removed if wgpu gains its own
memory report on Metal. The third can be removed once Apple's shader compiler
no longer crashes on the shaders in docs/MAIN-SHADER.md, "On a Mac". The
fourth can be removed once upstream reports such command buffers itself. The
fifth can be removed once upstream leaves room for the header.

kjk also works around a fault of `wgpu-hal` 30, which kjk does not change.
Its Metal backend hands a merged acceleration structure's transform buffer
to Metal as it is. Metal reads four columns of three numbers, while wgpu
writes three rows of four. So `matrix_bytes` in
`crates/game/src/ray_structures.rs` writes the matrices as columns under
Metal. This covers every merged structure: the rooms and the chunks of
settled placeables and doors. When wgpu is upgraded, check whether
`wgpu-hal` now reorders the buffer itself. If it does, `matrix_bytes` must
stop doing it, or every room, settled placeable and door stands at a
scrambled place for Metal's rays again.

## gilrs 0.11.2 & gilrs-core 0.6.8

The copies are `gilrs` 0.11.2 and `gilrs-core` 0.6.8 from crates.io
(`Apache-2.0/MIT`, with `LICENSE-APACHE` and `LICENSE-MIT` from upstream):

1. `gilrs/src/mapping/mod.rs` & `gilrs/src/gamepad.rs`:
   - Honours the trailing `~` inversion modifier in `SDL_GameControllerDB`
     mappings for stick axes (backport of upstream `9949d168`, unreleased after
     0.11.2) and extends it to analog trigger mappings (`1.0 - val`, per SDL's
     convention), fixing inverted stick axes and triggers on controllers whose
     SDL entry uses `~`.
   - Implements half-axis SDL mappings (`+aN` / `-aN`, including output half
     ranges) so split-trigger axes (e.g. DirectInput-style raw pads with
     `lefttrigger:+a2,righttrigger:-a2`) and axis-based D-pads
     (`dpdown:+a1,dpup:-a1`) no longer overwrite each other on the same
     `EvCode`.
   - Strips SDL 2.26+ CRC16 bytes (bytes 2–3) on hardware GUIDs and adds
     unambiguous version-blind `(bustype, vendor, product)` fallback in
     `MappingDb` (refusing to guess when sibling versions disagree), so Steam's
     CRC-bearing `SDL_GAMECONTROLLERCONFIG` lines and controllers with different
     firmware/kernel versions still match their mappings instead of falling back
     to `Mapping::default`.
   - Honours `SDL_GAMECONTROLLER_IGNORE_DEVICES` and
     `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` (matching SDL's precedence rules)
     so Steam Input's hidden raw physical controller does not stay open
     alongside `Steam Virtual Gamepad`. As in SDL, the lists compare VID/PID
     pairs exactly, and they never hide Steam Virtual Gamepad (`28de:11ff`, or
     `045e:028e` with version 0 on macOS) when Steam sets
     `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD`. Without that exception,
     a Steam Deck in Game Mode has no controller at all. The three variables
     are logged at `info` level when any of them is set.
   - Overrides the Windows WGI (`feature = "wgi"`) mapping for Google Stadia
     Controller (`18d1:9400`) to use its HID-ordered axes and buttons (matching
     Linux/macOS/Chromium HID descriptors) instead of the DirectInput-ordered
     `platform:Windows` entry (which left right-stick X unmapped, mapped RT to
     `RightStickY`, and broke Start).
   - Logs each connected gamepad's name, VID:PID, UUID, matched mapping source,
     and axis/button counts at `info` level for bug-report diagnostics.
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
Laukkarinen), under MIT OR Apache-2.0. They draw kjk Studio's move, rotate and
scale handles. The licence files in each folder are the project's own, from its
repository. The crates.io packages leave them out.

Two changes are carried in these copies:

1. Their `epaint` and `egui` dependencies take no default features. The
   default features pull egui's own fonts into the program, under OFL-1.1
   and the Ubuntu font licence, which kjk's licence list (`about.toml`) does
   not take. kjk Studio draws with the system's fonts instead.
2. `transform-gizmo-egui`'s example dependency (`eframe`) is gone.

The copies are for egui 0.36 alone. From egui 0.37 on, egui and epaint ship
their fonts only to a program that asks for them, so the crates.io packages
need no change. `bevy_egui` and `transform-gizmo` have no release for egui
0.37 yet. When both have one, kjk Studio moves to egui 0.37, and these two
folders and their `[patch.crates-io]` entries are removed. kjk Studio and the
save editor are then built on one egui.

To move one of them to a newer version, copy the new package from cargo's
registry over its folder and make the same changes again.
