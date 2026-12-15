# Low latency modes plan

**Date:** 2026-12-13
**Code checked:** `origin/main` at `675c1461c`. Every file and line below refers to that commit.
**Versions:** Bevy 0.20.1 (with kjk's copy of `bevy_render`), wgpu 30.0.1, ash 0.38.0 (Vulkan headers 1.3.281).

## Goal

The goal is to lower the delay between a player's input and the frame that shows it. The delay matters most with frame generation on, because frame generation keeps each real frame back until it has made the frame in between.

The plan adds one setting, **Low latency mode**, and three methods to lower the delay. The game picks the best method the player's computer supports.

1. **kjk's own limiter.** It works on every graphics card and every graphics API, including Metal on macOS and DX12 on Windows.
2. **AMD Anti-Lag**, through the Vulkan extension `VK_AMD_anti_lag`. It works on Radeon cards with a driver that supports it.
3. **NVIDIA's low latency mode (Reflex)**, through the Vulkan extension `VK_NV_low_latency2`. It works on NVIDIA cards with a driver that supports it.

The work comes in six phases. The first phase measures the delay, so every later phase can show whether it helped.

## What the code does today

### The order of work in a frame

Bevy runs with pipelined rendering (`PipelinedRenderingPlugin`, part of `DefaultPlugins` with the `multi_threaded` feature). Bevy's own notes describe the order of a frame in `third_party/bevy_render/src/pipelined_rendering.rs:115-136`:

1. The main thread copies the finished frame into the render world (extract).
2. The render thread draws that frame. At the same time, the main thread runs the `RenderExtractApp` schedule. Bevy says this schedule "is useful if you need something to run before I/O processing".
3. The main thread processes the window's events, which include keyboard, mouse and controller input.
4. The main thread runs the main schedule. The game reads input and steps the simulation here.

kjk's frame rate limit, `pace` (`crates/game/src/display.rs:408`), runs in the `Pace` schedule. `Pace` is the last label of the main schedule (`display.rs:322-336`). The limit therefore waits **after** the frame has read its input, and **before** the frame is extracted and drawn. When the frame rate limit is what limits the frame rate, every frame's input grows older by the length of the wait.

The right place for a wait that lowers delay is the `RenderExtractApp` schedule. At that point, the previous frame has already gone to the render thread, and the next frame has not yet read input.

The simulation keeps its own clock (`display.rs:401-407`). A wait changes how many ticks a frame steps, never what a tick does. None of the changes in this plan affect determinism, replays or co-op.

### How frames are presented

- **Without frame generation,** the render thread presents in `third_party/bevy_render/src/renderer/mod.rs:154` (`window.present`).
- **With frame generation,** the render thread hands the frame to kjk's presenter at `renderer/mod.rs:142`. Two presenter threads then show the generated frame and the real frame. Both are presented at `crates/game/src/frame_gen/presenter.rs:1283` (`queue.present`).
- Each `PresentFrameOut` knows whether it is a generated frame (`interpolated`). Its `frame_id` is the presenter's own counter (`presenter.rs:599`), not the main world's frame number.

### How many frames can wait

- Without frame generation, the swapchain uses wgpu's default maximum frame latency of 2. kjk doesn't set `desired_maximum_frame_latency` anywhere.
- With frame generation, the surface configuration keeps the latency at 2 or more (`third_party/bevy_render/src/view/window/frame_gen.rs:89`). The presenter also keeps a ring of three presentation slots (`presenter.rs:38`).
- The frame generation master plan asked for a swapchain latency of 1. The shipped code doesn't do that, and nobody has measured the delay. The options hint says frame generation adds "about one frame of input delay".

### Turning on extra Vulkan extensions

- `configure_vulkan_extra_exts` (`crates/game/src/runtime.rs:109-165`) adds device extensions through `RawVulkanInitSettings::add_create_device_callback`. It is compiled only with the `dlss` feature (`crates/game/Cargo.toml:88-91` and `127`).
- No release package is built with DLSS yet (`.github/workflows/release.yml:71-78`). Players' builds therefore can't turn on any extra Vulkan extension today.
- With `raw_vulkan_init` on, Bevy creates the renderer through a Vulkan instance alone. If a Vulkan driver loads but has no usable graphics card, the game stops with "GPU not found" instead of falling back to DX12 (`docs/RELEASE.md:120-130`).
- The device callback can add extensions and add structures to the device's `pNext` chain (`CreateDeviceCallbackArgs`, wgpu-hal `src/vulkan/mod.rs:1703`).

### What wgpu-hal 30 offers

- `Surface::raw_native_swapchain()` returns the Vulkan swapchain handle (wgpu-hal `src/vulkan/mod.rs:240`).
- `Device::raw_device()` returns the `ash::Device` (wgpu-hal `src/vulkan/mod.rs:1520`).
- Swapchain creation (wgpu-hal `src/vulkan/swapchain/native.rs:211`) has no way to add a structure to `VkSwapchainCreateInfoKHR`.
- wgpu-hal already has one hook of the kind this plan needs. `Surface::set_next_present_time` (wgpu-hal `src/vulkan/mod.rs:268`) adds a structure to the next present.
- ash 0.38 has bindings for `VK_NV_low_latency2` (`ash::nv::low_latency2`). It has no bindings for `VK_AMD_anti_lag`.

## What the two extensions require

These facts come from the Vulkan registry pages for both extensions. Neither extension is ratified by Khronos.

### `VK_AMD_anti_lag`

- It needs Vulkan 1.1 or `VK_KHR_get_physical_device_properties2`.
- The `antiLag` feature (`VkPhysicalDeviceAntiLagFeaturesAMD`) must be turned on when the device is created.
- The game calls `vkAntiLagUpdateAMD(device, &VkAntiLagDataAMD)`. The data has a `mode`, a `maxFPS` and a pointer to `VkAntiLagPresentationInfoAMD`, which has a `stage` and a `frameIndex`.
- The game calls it "immediately before the application processes user input" with the input stage and the frame's number. It calls it again before `vkQueuePresentKHR` with the present stage and the same frame number.
- No call takes the swapchain.
- `maxFPS` is a frame rate limit that the driver applies while Anti-Lag is on. A value of 0 turns the limit off.

### `VK_NV_low_latency2`

- It needs Vulkan 1.2 (or `VK_KHR_timeline_semaphore`), and `VK_KHR_present_id` (or `VK_KHR_present_id2`).
- `VkSwapchainLatencyCreateInfoNV` is added to swapchain creation "to allow low latency mode to be used by a swapchain". The spec has no valid-usage rule that says what happens without it. `vkSetLatencySleepModeNV` can return `VK_ERROR_INITIALIZATION_FAILED`.
- `vkSetLatencySleepModeNV` sets three things. `lowLatencyMode` turns the mode on. `lowLatencyBoost` asks the graphics card to keep its clocks high, which uses more power. `minimumIntervalUs` is the shortest time between presents, in microseconds, which works as a frame rate limit.
- `vkLatencySleepNV` returns at once. The game then waits on the signal semaphore with `vkWaitSemaphores` before it reads input. The game calls it "before input sampling, and exactly once between presents".
- The game marks points in each frame with `vkSetLatencyMarkerNV`. The markers are simulation start and end, render submit start and end, present start and end, and input sample. Each marker has a `presentID` that the game chooses. The spec says this number "is not related to presentIds passed via `VkPresentIdKHR`". The game doesn't need to add a present number to `vkQueuePresentKHR`.
- Frame generation code that delays or replaces `vkQueuePresentKHR` calls should mark each such call with the out-of-band present markers (`OUT_OF_BAND_PRESENT_START` and `OUT_OF_BAND_PRESENT_END`).
- `vkGetLatencyTimingsNV` returns a report for each recent frame. Each report has the times of input sampling, simulation, render submit, present, the driver, the operating system's render queue and the graphics card's work.
- `VkLatencySubmissionPresentIdNV` isn't needed by most programs. This plan doesn't use it.

### Corrections to earlier notes

- Item 5 of `docs/fsr31-frame-generation-plan-review.md` says Reflex markers are matched to presents by present number. The spec says otherwise. Only swapchain creation needs a change to wgpu-hal.
- In the chat on 2026-12-13, the first answer said release builds are DLSS builds. They are not, as shown above.
- The same answer said the frame rate limit runs just before the next frame reads input. It runs after the frame has read input, as shown above.

## Design

### One latency module

All of the work goes into a new module, `crates/game/src/latency/`:

- `mod.rs` has the plugin, the setting, the frame numbers and the choice of method.
- `measure.rs` records the times of each frame (phase 1).
- `limiter.rs` is kjk's own limiter (phase 2).
- `amd.rs` calls `VK_AMD_anti_lag` (phase 4). It is compiled on Windows and Linux only.
- `nvidia.rs` calls `VK_NV_low_latency2` (phase 5). It is compiled on Windows and Linux only.

The choice of method is a pure function, so a table-driven test can check every case. It takes the setting, the graphics API, the extensions the device has turned on, and whether the game runs headless. It returns one of `None`, `Own`, `AmdAntiLag` or `NvLowLatency`.

- A headless game always gets `None`.
- With the setting off, the game gets `None`. The frame rate limit still applies, in its new place from phase 2.
- With the setting on, the game uses `NvLowLatency` when that extension and the swapchain's latency mode are both active. Otherwise it uses `AmdAntiLag` when that extension is active. Otherwise it uses `Own`.
- If any Vulkan call of a vendor method fails, the game switches to `Own` for the rest of the session and writes a warning to the log.

### The frame's number

Every method needs the same frame number at every step of a frame. The main world's frame number (Bevy's `FrameCount`, which Bevy already copies into the render world) is the number.

- The render world reads it during extract.
- With frame generation, `PendingFgFrame` takes it to the presenter, and a new field on `PresentFrameOut` takes it to the presenter thread.
- For Reflex markers, the `presentID` is the frame number plus 1, so it is never 0.

### Where each method acts

The module offers five hooks. Each method uses the hooks it needs.

| Hook | Where it runs | `Own` | `AmdAntiLag` | `NvLowLatency` |
|---|---|---|---|---|
| Before input | A system in the `RenderExtractApp` schedule | Waits | Input stage call | Sleep, wait on the semaphore, input marker |
| Simulation | First and last systems of the main schedule | Records times | Nothing | Simulation start and end markers |
| Render submit | Around the render graph run in the render world | Records times | Nothing | Render submit start and end markers |
| Present | Around `renderer/mod.rs:136-157`, through a new hook resource in kjk's `bevy_render` copy | Records times | Present stage call (no frame generation) | Present start and end markers |
| Presenter thread | Around `queue.present` at `presenter.rs:1283` | Records times | Present stage call for the real frame only | Out-of-band present markers for both frames |

With frame generation on, the render thread's hand-off to the presenter counts as the frame's present for Reflex. The presenter thread's two real presents get the out-of-band markers, as the spec asks for frame generation code.

The AMD spec doesn't describe two presents for one frame. The plan places the present stage call before the real frame's present. Phase 4 checks on a Radeon card that frame pacing stays even. If it doesn't, the call moves to the hand-off instead.

### The setting

- The setting is `display.low_latency`. Its values are `off`, `on` and `boost`. The default table in `crates/game/src/settings.rs` (next to `display.frame_gen` at line 1372) gets the new entry.
- `boost` acts like `on` on every card except NVIDIA, where it also turns on `lowLatencyBoost`.
- `KJK_LOW_LATENCY=off|on|boost` overrides the saved setting, the same way `KJK_FG` does.
- The default stays `off` until phase 2's measurements are in. The owner then decides the default.
- The options row sits next to frame generation in **Options → Graphics** (`crates/ui/src/screens/graphics/rows.rs`, next to `FRAME_GEN_KEY` at line 311). The row only offers **On + Boost** on NVIDIA cards.

A draft of the options hint, written to `docs/PLAYER-TEXT-GUIDELINES.md`:

> Low latency mode makes the game wait to read your input until the graphics card is nearly ready to draw the next frame. Your actions then show up on screen sooner. It helps most when the graphics card limits the frame rate, and when frame generation is on.

A draft of the Boost hint:

> Boost also keeps the graphics card's clock speed high while the game waits. This lowers the delay a little more, but the graphics card uses more power.

### Frame rate limits

Two frame rate limits must never run at the same time.

- With `Own`, kjk's frame rate limit runs in the before-input hook.
- With `AmdAntiLag`, the game passes its frame rate limit as `maxFPS` and skips its own wait.
- With `NvLowLatency`, the game passes its frame rate limit as `minimumIntervalUs` and skips its own wait.
- With frame generation on, `display::paced_rate_for_fg` already halves the limit for real frames. It isn't clear whether the drivers count the presenter thread's two presents or the hand-off. Until phases 4 and 5 test this, kjk keeps its own frame rate limit whenever frame generation is on, and passes no limit to the driver.

## Phase 1. Measuring input delay

This phase adds no player option. It only records times, so every later phase can show its effect.

1. Record these times for each frame, by frame number:
   - **Input.** The moment the main schedule starts, which is when the frame's input has been read into the world.
   - **Simulation end.** The end of the main schedule, before `Pace`.
   - **Extract.** The moment the frame reaches the render world.
   - **Submit end.** The moment the render thread has submitted the frame's last commands.
   - **Present.** The moment of the present call. With frame generation, this is the real frame's present on the presenter thread.
   - **Graphics card done.** The time `queue.on_submitted_work_done` reports for the frame's last submit.
2. Keep the times in a small ring per frame number and match them up when the frame is presented.
3. Compute the 50th, 95th and 99th percentile and the maximum of two delays. The first is the time from input to the present call. The second is the time from input to the moment the graphics card finished the frame.
4. Write them to `performance.txt` and `DumpFacts["latency"]`, with frame generation on and off kept apart. `report_perf.rs` already does this for frame generation (`FrameGenFacts`, `report_perf.rs:68`), and the new facts follow the same pattern.
5. `KJK_LATENCY_LOG=1` writes one summary line to the log every second.

**Limits.** The numbers end at the present call. They don't include the time the window system and the display take after that. On Windows, PresentMon can check them. On NVIDIA cards, phase 5's driver reports fill in the rest.

**Tests.** A table-driven unit test checks the ring and the percentiles. A headless run checks that the latency facts say there is no window and that nothing else changes. Builds and tests run on Colab.

**Hardware runs.** This phase needs runs with a window on real hardware, with frame generation on and off. Colab has no window, and kjk never opens a game window on the owner's Mac. The runs need testers (see "Hardware tests" below).

## Phase 2. kjk's own limiter and the setting

1. **Move the frame rate limit's wait.** Move the wait in `pace` from the `Pace` schedule to a system in the `RenderExtractApp` schedule. Without a render app (a headless run), the wait stays in `Pace`.
   - The wait still must not count as work in the vitals of a dump. Check the vitals' `FrameEnd` after the move.
   - This step lowers the delay for every player who plays at their frame rate limit, with the setting on or off.
2. **Wait for the graphics card.** With the setting on and the `Own` method, the before-input hook also waits until the graphics card has finished the frame before the previous one. The render thread then has at most one frame in hand while the next frame reads input.
   - The wait uses non-blocking `PollType::Poll` ticks, like `wait_gpu_done` (`presenter.rs:1129`). `PollType::Wait` would keep wgpu-core's `snatchable_lock` locked while it waits, and that stalls the render thread, as that function's notes explain.
   - The wait has a deadline of 100 ms, so a lost signal can't freeze the game.
3. **A predicted extra wait (second step, after measurement).** The hook can also sleep for the estimated time the graphics card needs for a frame, minus the estimated time the main and render threads need. Both estimates use the last 10 frames, like the AMD `FramePacing` estimator the presenter already uses. This step is only kept if phase 1's numbers show a gain without uneven frame times.
4. **The frame generation queue.** With the measurements in place, try a swapchain latency of 1 and two presentation slots while frame generation is on. Keep the change only if the presenter shows no dropped frames and no rise in the 99th percentile of the present interval (`FrameGenTelemetry`).
5. **The setting and the options row,** as described in "The setting" above.

**Tests.**
- A table-driven test checks the choice of method for every combination of setting, graphics API, extensions and headless.
- A table-driven test checks the wait times of the limiter, in the same style as the existing test for `paced`.
- The `frame_rate_ceilings` verb (`display.rs:806`) still passes.
- The approved tests for the graphics rows cover the new row and its hint.

## Phase 3. Extra Vulkan extensions in every Windows and Linux build

Phases 4 and 5 need extra Vulkan extensions in players' builds, which today have no DLSS.

1. Turn on `bevy_render`'s `raw_vulkan_init` feature in every Windows and Linux build, not only in DLSS builds.
2. Move `configure_vulkan_extra_exts` and its device callback out of the `dlss` `cfg`. `KJK_VULKAN_EXTRA_EXTS` then works in every Windows and Linux build.
3. Fix the DX12 fallback in kjk's `bevy_render` copy (`renderer/mod.rs:231-300`):
   - When the raw Vulkan instance finds no usable graphics card, create the normal wgpu instance and choose again. That choice includes DX12.
   - When `WGPU_BACKEND` excludes Vulkan, skip the raw Vulkan instance altogether.
4. Update `docs/RELEASE.md` and the DLSS notes to match.

**Tests.** Build every feature set on Colab. Run with `WGPU_BACKEND=dx12` on a Windows machine, and on a Windows machine whose Vulkan driver has no usable card if a tester has one.

**Risk.** This changes how the renderer starts for every Windows and Linux player. The owner decides whether to accept that (decision 1).

## Phase 4. AMD Anti-Lag

1. **Device creation.** In the device callback, query `VkPhysicalDeviceAntiLagFeaturesAMD`. If the card has the extension and the feature, add `VK_AMD_anti_lag` to the extensions and add the feature structure, with `antiLag` set to true, to the `pNext` chain. The structure must stay alive until the device is created, the same way `dlss_wgpu`'s features do through `AdditionalVulkanFeatures`.
2. **Types and the function.** ash 0.38 has no bindings for this extension. Write the three structures and two enums by hand as `#[repr(C)]` types, with values copied from Vulkan's `vulkan_core.h`. Load `vkAntiLagUpdateAMD` with `vkGetDeviceProcAddr`, through the raw `ash::Device` from `device.as_hal::<Vulkan>()`.
3. **The calls.**
   - In the before-input hook, call with the input stage and the frame number. The driver may sleep inside this call.
   - Without frame generation, call with the present stage and the same frame number in the present hook, right before `window.present`.
   - With frame generation, make the present stage call on the presenter thread, right before the real frame's `queue.present`. Generated frames get no call.
   - Calls come from the main thread and the presenter thread. The function only takes the device, but a mutex keeps the calls in order anyway.
4. **The frame rate limit** goes to `maxFPS`, as described in "Frame rate limits" above.
5. **`performance.txt`** records which method is active.

**Tests.** A Radeon card on Windows with a recent Adrenalin driver. A Radeon card on Linux with RADV from Mesa 26.3 or newer. A Steam Deck, after checking which Mesa version SteamOS ships. Each test runs with frame generation on and off, and compares phase 1's numbers with the `Own` method on the same machine.

## Phase 5. NVIDIA low latency mode

### A short test first

Before any other work, test whether `vkSetLatencySleepModeNV` works on the swapchain wgpu creates today, which has no `VkSwapchainLatencyCreateInfoNV`. If the call returns `VK_ERROR_INITIALIZATION_FAILED`, kjk needs its own copy of wgpu-hal. The plan expects that it does.

### A copy of wgpu-hal

1. Copy wgpu-hal 30.0.1 to `third_party/wgpu-hal` and add it to `[patch.crates-io]`, next to `wgpu-core`.
2. Add `Surface::set_latency_mode(bool)`. The surface keeps the value, and every swapchain creation (`native.rs:211`) adds `VkSwapchainLatencyCreateInfoNV` with `latencyModeEnable` set to that value.
3. The change is about 30 to 50 lines. It follows the same pattern as `set_next_present_time`, so it is a good candidate for a pull request to wgpu. If wgpu accepts it, kjk can drop its copy later.

### The work in the game

1. **Device creation.** Add `VK_NV_low_latency2` and `VK_KHR_present_id`, which the extension depends on, when the card has both.
2. **The semaphore.** Create one timeline semaphore through the raw `ash::Device`, because wgpu has no timeline semaphores in its public API.
3. **The swapchain handle.** The render world passes a clone of the window's `Arc<wgpu::Surface>` to the main world through a resource. The before-input hook reads `raw_native_swapchain()` every frame. When the handle changes, because the window was resized or the swapchain was rebuilt, the hook calls `vkSetLatencySleepModeNV` again.
4. **Each frame.**
   - Before input, call `vkLatencySleepNV` with the semaphore and the next value. Then wait on that value with `vkWaitSemaphores`, with a deadline of 100 ms. Then set the input marker.
   - Set the simulation markers at the start and end of the main schedule.
   - Set the render submit markers around the render graph run.
   - Set the present markers around the present, or around the hand-off to the presenter when frame generation is on.
   - On the presenter thread, set the out-of-band present markers around each `queue.present`.
5. **Driver reports.** Once a second, read `vkGetLatencyTimingsNV` and write the latest report to `performance.txt`. On NVIDIA cards these reports replace phase 1's own estimates.
6. **Boost and the frame rate limit,** as described in "The setting" and "Frame rate limits" above.

**Tests.** An NVIDIA card on Windows and on Linux with the proprietary driver, with frame generation on and off. NVIDIA's overlay or FrameView can check the numbers. Colab only builds and tests. It can't test this phase, because it runs without a window.

## Phase 6. Defaults and documentation

1. Decide the default of `display.low_latency` from the measurements (decision 3).
2. Update the frame generation hint if the measured delay differs from "about one frame".
3. Write `docs/LOW-LATENCY.md` with the methods, the environment variables and the measurement fields.
4. Add the change to the release notes.

## Hardware tests

| Machine | Graphics API | Methods to test |
|---|---|---|
| Windows, NVIDIA | Vulkan | `Own`, `NvLowLatency` |
| Windows, Radeon | Vulkan | `Own`, `AmdAntiLag` |
| Windows, any card, `WGPU_BACKEND=dx12` | DX12 | `Own`, and the startup fallback from phase 3 |
| Linux, NVIDIA proprietary driver | Vulkan | `Own`, `NvLowLatency` |
| Linux, Radeon, Mesa 26.3 or newer | Vulkan | `Own`, `AmdAntiLag` |
| Steam Deck | Vulkan | `Own`, and `AmdAntiLag` if SteamOS's Mesa supports it |
| macOS, Apple silicon | Metal | `Own` |

Each machine runs the same scene twice, once with frame generation off and once with it on, and sends `performance.txt`.

## Risks

- **A wait in the wrong place makes the delay worse.** Phase 1's measurements are there to catch this before any default changes.
- **Two frame rate limits at once make frame times uneven.** The rules in "Frame rate limits" prevent this, and the hardware tests check it.
- **The specs don't cover frame generation fully.** The AMD spec doesn't describe two presents per frame. The NVIDIA spec only describes it for frame generation code that replaces presents. Both need checks on hardware.
- **Phase 3 changes the renderer's startup for every Windows and Linux player.** The DX12 fallback fix and the DX12 test cover this.
- **Resizing and the first Wayland present.** The swapchain is rebuilt on resize, and the sleep mode must be set again each time. The presenter's `before_surface_reconfigure` path must also stop any wait on the semaphore.
- **Driver bugs in unratified extensions.** `KJK_LOW_LATENCY=off` turns everything off, and any failed Vulkan call switches the game to `Own`.

## Decisions for the owner

1. **Raw Vulkan startup.** Should every Windows and Linux build start the renderer through raw Vulkan (with the DX12 fallback fix), or only when Low latency mode is on at startup? The second choice is safer, but changing the setting then needs a restart.
2. **Names.** Should the option use a neutral name such as "Low latency mode", or the names "NVIDIA Reflex" and "AMD Anti-Lag"? The vendor names may need written approval. NVIDIA's approval of its marks for DLSS hasn't come yet.
3. **Default.** Should Low latency mode be on or off by default once phase 2's measurements are in?
4. **wgpu-hal.** Is a third copied graphics crate in `third_party/` acceptable for phase 5?
5. **Testers.** Who can test on Radeon and NVIDIA cards on Windows and Linux, and on a Steam Deck?
6. **The frame generation queue.** Should the swapchain latency and slot count change if phase 2's measurements support it?

The owner answered on 2026-12-13:

1. Every Windows and Linux build starts the renderer through raw Vulkan, with the DX12 fallback fix.
2. The option is called "Low Latency Mode".
3. The setting is on by default if the measurements are good.
4. The copy of wgpu-hal is fine.
5. The owner tests NVIDIA's mode on their Windows PC on 2026-12-14.
6. Frame generation should be as smooth and responsive as possible.

## Status

All six phases are written on branch `feat/low-latency-modes`, in one change. `docs/LOW-LATENCY.md` describes the result.

### Measurements on the owner's Mac, 2026-12-13

The game must never open a window on the owner's Mac, so every run was headless. A headless run renders each frame into an image and has no swapchain. Each run loaded `end_m01aa`, waited until the area was drawn, and then measured for 25 seconds with `KJK_LATENCY_LOG=1`. The delay is the time from the moment a frame read its input to the moment the graphics card finished it. A headless run has no present, so the time until the present could not be measured.

| Frame size | Frame rate limit | Mode | Frames queued | Frames a second | Median delay | 99th percentile |
|---|---|---|---|---|---|---|
| 2560×1440 | none | off | no limit | 130.8 | 1,368 ms | 1,393 ms |
| 2560×1440 | none | on | 1 (fixed) | 109.7 | 17.6 ms | 20.1 ms |
| 2560×1440 | none | on | 2 (fixed) | 125.1 | 23.0 ms | 23.8 ms |
| 2560×1440 | none | on | 3 (fixed) | 125.1 | 30.7 ms | 31.3 ms |
| 2560×1440 | none | on | chosen: 2 | 123.9 | 23.0 ms | 23.6 ms |
| 3840×2160 | none | off | no limit | 64.0 | 2,978 ms | 3,212 ms |
| 3840×2160 | none | on | 1 (fixed) | 54.5 | 35.6 ms | 43.3 ms |
| 3840×2160 | none | on | 2 (fixed) | 58.2 | 49.9 ms | 57.2 ms |
| 3840×2160 | none | on | chosen: 1 | 54.2 | 35.8 ms | 43.5 ms |
| 2560×1440 | headless loop of 60 a second | off | no limit | 49.8 | 13.8 ms | 16.4 ms |
| 2560×1440 | headless loop of 60 a second | on | chosen: 1 | 50.0 | 13.9 ms | 16.4 ms |

What the runs show:

- With the mode off and no frame rate limit, the main thread ran up to 176 frames ahead of the graphics card, because nothing stopped it. In a window, the swapchain stops it after 2 or 3 frames, so a window's delay with the mode off is far lower than these headless numbers. The frame rate of the off runs counts the main thread's frames. The graphics card finished fewer.
- kjk's own limiter removes the queue. The delay falls to 2 or 3 frames.
- When the graphics card is not the bottleneck (the 60-a-second loop), the limiter never waits and changes nothing.
- A queue of 1 frame made every frame about 1.2 ms longer on this Mac, at any frame size. This led to a first self-choosing queue, which used 2 frames above 100 frames a second. The checks of 2026-12-14 (below) found that a bug caused the 1.2 ms, and replaced that rule.
- AMD Anti-Lag and NVIDIA's mode cannot run on a Mac. Neither can frame generation, which needs FSR on Windows or Linux.

The setting stays on by default (decision 3). It removes the queue wherever frames queue.

### Checks on Linux, 2026-12-14

The gate ran on Colab, without the `dlss` feature, because the Colab VM has no DLSS SDK:

- `cargo clippy -q --workspace --all-targets -- -D warnings` passed. This compiles `latency/vulkan.rs`, the wgpu-hal copy and the raw Vulkan startup for Linux.
- `cargo clippy -q -p launcher --all-targets --no-default-features -- -D warnings` passed.
- `cargo test --release -p approved_tests -p launcher --test approved` passed all 275 tests.
- 7 unit tests of `latency` passed. They checked the setting's names, the choice of method, the queue's thresholds and the delay percentiles. They were written only to check the code while it was written. Permanent tests live only in `crates/approved_tests`, after the owner approves them, so the 7 tests were taken out before the commit.

### Checks on the owner's Mac, 2026-12-14

The owner asked for the pull request to be tested on the Mac. Every run was headless, and used a scratch kjk folder (`KJK_HOME`) with a copy of the owner's settings. Other threads were compiling and testing on the Mac at the same time, and the Mac was on battery, so frame rates varied by a few percent from run to run.

The checks found a bug. `BeforeInput` ran on Bevy's multithreaded executor, so `before_input` ran as a task of the compute task pool, which has one thread in kjk. The render thread runs that pool's tasks while it waits for its own, so it could take the wait and sleep in it. The frame just handed to it was then drawn after the wait. With a frame rate limit of 60, the delay from input until the graphics card finished the frame was 26 ms, against 16 ms with the headless loop's own wait of 60 frames a second. `BeforeInput` now runs on one thread (`SingleThreadedExecutor`), so the waits happen on the main thread. Afterwards the limit of 60 gave 16 ms, the limit of 30 gave 15 ms instead of 34 ms, and every limit still held its frame rate within 0.2 frames a second.

The same bug caused the 1.2 ms that a queue of 1 frame seemed to add. After the fix, 1 frame cost no frame rate at 1920×1080, 2560×1440 and 3840×2160. It did lower the frame rate by about 30% at 1280×720, where the game drew about 350 frames a second, because the processor's part of a frame took as long as a whole frame. `latency/queue.rs` now uses 2 frames once the time from input to submit is at least 90% of the frame period, and 1 frame again below 85%.

The new rule, with no frame rate limit unless named:

| Frame size | Frame rate limit | Frames queued | Frames a second | Median delay | Before the fix |
|---|---|---|---|---|---|
| 1280×720 | none | chosen: 2 | 364.5 | 7.9 ms | |
| 1280×720 | 165 | chosen: 1 | 165.0 | 7.9 ms | 9.9 ms |
| 1920×1080 | none | chosen: 1 | 201.9 | 9.5 ms | |
| 2560×1440 | none | chosen: 1 | 123.0 | 15.3 ms | 23.0 ms, chosen: 2 |
| 2560×1440 | 60 | chosen: 1 | 60.0 | 14.2 ms | 26 ms |
| 3840×2160 | none | chosen: 1 | 57.7 | 33.5 ms | 35.8 ms |

The choice settled within 2 seconds of the area loading and never switched back and forth.

Other checks:

- The method follows the setting. A headless run with no `KJK_LOW_LATENCY` and one with `off` used no method. `on`, `boost` and an unknown value used kjk's own limiter.
- The graphics menu shows "Low Latency Mode" on the Quality tab, after Frame Generation, with its help text. The right arrow key changed On to On + Boost, and Apply saved `display.low_latency` as `boost`.
- A bug report made with `ui report` has the low latency lines in `performance.txt`: the setting, the method, the driver's support and the delays.
- A run of 3 minutes at 2560×1440 with no frame rate limit, and one of 2 minutes with the owner's limit of 165, stayed at 125 frames a second with 1 frame queued. After the area loaded, the 99th percentile of the delay was never above 20.2 ms, and the log had no errors.
- The release build of `launcher` on the Mac has no new warnings. `cargo clippy -q -p game -p ui -p launcher --all-targets --all-features -- -D warnings` passed on the Mac, which compiles the code that only macOS builds.

### Checks in CI, 2026-12-14

CI passed on the pull request's first commit:

- The `clippy` job installs NVIDIA's DLSS SDK and runs `cargo clippy` with `--all-features`, so the `dlss` feature compiled and passed clippy on Linux.
- The `proving-ground short demo (windows-latest)` job built `launcher` for Windows without default features, and ran a short headless demo. So the game crate, `latency/vulkan.rs`, the wgpu-hal copy and the raw Vulkan startup compiled on Windows. That build leaves out the `fsr` feature, so frame generation's presenter code has not compiled on Windows.

### Windows test on the owner's PC, 2026-12-14

The owner's PC has an RTX 4070 Ti SUPER, NVIDIA's driver 621.40 and a 2560×1440 screen at 165 Hz. It built a04957a97 with `--features fsr` and ran windowed at 1280×720 with FSR 3.1 upscaling. Every run measured 30 seconds in the Endar Spire.

What worked:

- The driver offers `VK_NV_low_latency2`, and the game turned it on. No call failed, and the swapchain was a Vulkan one.
- Every run with the mode on used NVIDIA's mode, and the driver reported its own times.
- During the opening movie, the mode lowered the median delay until the present from 11.5 ms to 9.4 ms at the limit of 165, with 5% fewer frames a second. Without a limit, and with v-sync, it held the frame rate within 4%.
- In play, at the limit of 165, the mode lowered the median delay from 11.5 ms to 8.8 ms, with 4% fewer frames a second (155 against 162).
- The limits held with NVIDIA's driver applying them: 59.8 frames a second at a limit of 60.
- DX12 started, and used kjk's own limiter. With FSR upscaling, DX12 stops on FSR 3's shaders (FXC's "redefinition of NagaRWDimensions2D"). That is not from this branch, which does not touch FSR.
- `performance.txt` reported the method, the driver's support and the delays.

What failed, and the fixes:

- **Switching the setting from On + Boost to Off crashed the game in NVIDIA's driver.** The game turned the mode off with a null sleep mode. The spec allows that, but driver 621.40 reads the null pointer. The game now passes a sleep mode with everything off.
- **Menus and movies with frame generation on left the present unmarked.** The frame generation presenter presents those frames itself (`present_direct`), and that present made no AMD present call, no NVIDIA out-of-band markers and no delay record. The log showed `present=none`. That present now gets all three, like the presenter thread's presents.
- **The input marker came before the simulation start marker.** The spec puts the simulation start right after the sleep, and the input sample after it. Both markers are now set when the frame starts.

What is still open:

- **The in-game menu ran at 17 frames a second after frame generation had made frames.** The main menu, before frame generation had run, held 60. In the slow menu, the time from input to submit was about 62 ms. So the render thread, not the main thread's wait, took the time. The test did not check whether this happens with the mode off. The out-of-band markers on the direct present may fix it, because the driver then sees the same markers as while frame generation made frames.
- **In play, the mode lowered the frame rate in three of four runs.** Without a limit, the frame rate fell from 164 to 106. With On + Boost at the limit of 165, it fell to 88, and it rose to 144–160 only in the last 4 seconds. With v-sync, it fell from 154 to 137. The time from input to submit rose from 9 ms to 13–30 ms. The same runs during the movie lost at most 4%. The log now has `wait_ms` and `render_ms`, which tell whether NVIDIA's sleep or the render thread takes the time.
- The first try of one run ended after 2 ms with "No windows are open". Something closed the window. The log has no error.

### Second Windows test, 2026-12-14

The same PC ran 7824a6913 in play (`KJK_MOVIES=0`), at 1280×720 with FSR 3.1 upscaling, with `KJK_UNCAPPED=1`. Every run showed the game held to the screen's 165 Hz, even with no frame rate limit and v-sync off in kjk's settings. The render thread waited about 2.5 ms in each present. So something outside the game, probably a v-sync setting in NVIDIA's control panel, holds the frame rate to the refresh rate.

- **The crash is fixed.** A scripted run switched the setting from On to On + Boost, Off, On and Off, 5 seconds apart. The method changed within a second each time, and the game ran on and exited by itself.
- **The slow menu is fixed in this test.** After 15 seconds with frame generation making about 82 real frames a second, the graphics options ran at 165 frames a second with the mode on (163 with it off). With `KJK_UNCAPPED=1` the menu used the limit of 165, not the menu's usual ceiling of 60, so the original case, with NVIDIA's driver holding the menu to 60, has not been run again.
- **The frame rate loss in play did not come back.** All 8 runs held 162 to 166 frames a second. The likely cause was the input marker before the simulation start marker, which 7824a6913 fixed, but the test cannot prove that.
- **NVIDIA's sleep works only part of the time.** In 65 of the 154 measured seconds with the mode on, the main thread waited about 1.7 ms in NVIDIA's sleep. The render thread then waited in no present, the game ran at about 162 frames a second, and the driver measured 7.4 ms from input to the end of the present. In the other 89 seconds the sleep returned at once, the game ran at 165, and the delay was 11.5 ms, the same as with the mode off. A run stayed in one state for many seconds and changed state without any change in the game. The driver alone decides when to sleep. It seems not to sleep when the screen's refresh rate, not the graphics card, holds the frame rate.
- After the mode was switched off, the log still showed NVIDIA's times, some of them broken (up to 5,057 ms). The game now reports NVIDIA's times only while it uses NVIDIA's mode.

### Third Windows test, 2026-12-14

The same PC ran 352dbf9c8 in play. No run logged a latency warning or an error.

- **The original slow menu is fixed.** These runs left out `KJK_UNCAPPED`, so the menu was held to 60 frames a second, as for a player. After 11 seconds with frame generation making about 83 real frames a second, the graphics options ran at 60 frames a second with the mode on and with it off. With the mode on, NVIDIA's driver applied the limit: the main thread waited 12.5 ms in NVIDIA's sleep, and the driver measured 7.0 ms from input to the end of the present.
- **A limit just below the refresh rate makes NVIDIA's sleep work every time.** With a limit of 160 on the 165 Hz screen, the sleep worked in all 87 measured seconds of three runs with the mode on (two with On, one with On + Boost).

| Run | Frames a second | Main thread's wait | Render thread's time | Delay until the present |
|---|---|---|---|---|
| Limit 165, mode off (second test) | 165.0 | 0.0 ms | 4.5 ms | 11.6 ms |
| Limit 160, mode off | 160.0 | 1.8 ms | 3.7 ms | 9.0 ms |
| Limit 160, On | 158.9 | 1.8 ms | 2.0 ms | 7.3 ms |
| Limit 160, On (second run) | 158.8 | 1.8 ms | 1.9 ms | 7.3 ms |
| Limit 160, On + Boost | 159.1 | 1.7 ms | 1.9 ms | 7.2 ms |

At the refresh rate, every frame waited in its present for the screen. Below it, the frames never waited there. A limit of 160 lowered the delay even with the mode off, from 11.6 ms to 9.0 ms, because kjk's own pacer then waits before input instead.

The owner did not send the NVIDIA Control Panel settings or the log of the check by hand.

### An automatic limit below the refresh rate, tried and removed, 2026-12-15

After the third test, the owner agreed that the game should set a limit just below the refresh rate by itself. Two versions were tried.

The first version (e85c2c21e) set the limit to 97% of the refresh rate on every screen while Low Latency Mode was on. That would have made two kinds of player worse off. On a screen with a fixed refresh rate and v-sync on, 58 frames a second on a 60 Hz screen show 2 frames twice each second. With v-sync off, the game would have drawn 58 frames a second instead of up to 240. The owner asked that nobody be worse off.

The second version (8e49b6e6c) followed Gemini 4 Neon's advice. It asked the driver through `VK_EXT_present_timing` whether the screen uses a variable refresh rate. It set NVIDIA's limit for Reflex, the refresh rate minus the refresh rate squared divided by 3600, only on such a screen. That limit is 157 frames a second on a 165 Hz screen.

The fourth Windows test ran 8e49b6e6c on the owner's PC in 12 runs. G-SYNC was set to full screen mode only in the first 6 runs, and to windowed and full screen mode in the other 6. These were the results:

- NVIDIA's driver 621.40 offers `VK_EXT_present_timing`.
- The driver reported a fixed refresh rate in every run. Both `refreshDuration` and `refreshInterval` were 6,060,606 ns. For a variable refresh rate, `refreshInterval` would have been `UINT64_MAX`. So the game never set the limit.
- With the mode on and no frame rate limit at all, in a window with v-sync off, the game ran at 157.1 frames a second on average in the first pass and 155.4 in the second. The delay until the present was 7.5 ms in the first pass and 7.7 ms in the second, against 11.6 ms with the mode off. With v-sync on or in fullscreen, the delay was 7.6 to 8.3 ms. NVIDIA's sleep worked in 25 of 29 seconds in the first pass and in 27 of 28 seconds in the second. The driver kept the frame rate near 157 by itself. The long delay in the earlier tests came from kjk's own limit set to exactly 165.
- With frame generation on, the mode on and no limit, the game drew 120 real frames a second and presented 240 on the 165 Hz screen, because 240 is the game's ceiling in play. With the mode off, the NVIDIA Control Panel's Max Frame Rate kept it at 82 real frames and 165 presented. The delay until the present fell from 41.6 ms to 16.4 ms with the mode on.
- The Windows thread did not read the NVIDIA Control Panel settings again. It wrote down the earlier values, which were Max Frame Rate 165 and v-sync set for G-SYNC.

Without frame generation the driver already does what the limit was meant to do, and with frame generation the game cannot tell whether the screen uses G-SYNC. The owner therefore decided to remove both versions. The commit after 8e49b6e6c reverts e85c2c21e and 8e49b6e6c, so the game code is the same as at 5b5582363.

### Not done yet

- With frame generation and the mode on, a screen with a variable refresh rate gets more presented frames than its refresh rate when the player sets no limit. A fix needs another way to learn whether G-SYNC or FreeSync is on, such as NVIDIA's NVAPI on Windows.
- AMD Anti-Lag has not run on any machine.
- The other hardware tests in "Hardware tests" are still open.

## Order of pull requests

1. Phase 1, measuring input delay.
2. Phase 2, kjk's own limiter, the moved frame rate limit and the setting.
3. Phase 3, extra Vulkan extensions in every Windows and Linux build.
4. Phase 4, AMD Anti-Lag.
5. Phase 5, the wgpu-hal copy and NVIDIA's low latency mode. The wgpu pull request goes out at the same time.
6. Phase 6, defaults and documentation.

Phases 4 and 5 don't depend on each other. Both depend on phase 3.

## Sources

- [VK_AMD_anti_lag](https://registry.khronos.org/vulkan/specs/latest/man/html/VK_AMD_anti_lag.html)
- [VK_NV_low_latency2](https://registry.khronos.org/vulkan/specs/latest/man/html/VK_NV_low_latency2.html)
- [Phoronix: VK_AMD_anti_lag in RADV for Mesa 26.3](https://phoronix.com/news/Mesa-26.3-RADV-VK_AMD_anti_lag)
- `docs/fsr31-frame-generation-plan-review.md`
- `docs/superpowers/plans/2026-12-09-fsr31-frame-generation-master-plan.md`
