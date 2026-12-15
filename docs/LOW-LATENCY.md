# Low latency mode

Input delay is the time from the moment the game reads the player's input
to the moment the frame that shows its result reaches the screen. kjk's
"Low Latency Mode" option, in the graphics settings, shortens this time. It
has three values:

- **Off.** The game reads input as soon as it can start a new frame.
- **On** (the default). The game waits before it reads input, so that a
  frame does not sit in a queue behind older frames.
- **On + Boost.** As On. On NVIDIA cards, the driver also keeps the
  graphics card's clock speed high while the game waits. This uses more
  power.

The code is in `crates/game/src/latency/`. The plan and its decisions are in
`docs/superpowers/plans/2026-12-13-low-latency-modes.md`.

## Why a frame's input gets old

kjk uses Bevy's pipelined rendering. The main thread reads input, steps
the simulation and hands the frame to the render thread. The render thread
records the frame's commands and submits them to the graphics card. While
it does so, the main thread already starts the next frame.

When the graphics card is the slowest part, frames pile up. The main thread
starts frame 3 while the graphics card still draws frame 1 and frame 2
waits for it. Frame 3's input is then about three frames old when it
reaches the screen.

Before this change, kjk's frame rate limit (`display::pace`) also waited in
the wrong place. It slept at the end of the main schedule, after the frame
had read its input. The input therefore aged by the whole wait.

## Where the game waits now

Bevy runs the `RenderExtractApp` schedule after a frame has gone to the
render thread and before the next frame reads its window events. The
latency module sets this schedule to `BeforeInput` and does all of its
waits there:

1. The frame rate limit's wait. `display::pace` only works out when the
   next frame is due and hands the time to the module.
2. The wait of the method in use (below).

`BeforeInput` runs on one thread, so these waits happen on the main thread
itself. With Bevy's multithreaded executor, the wait ran as a task of
Bevy's compute task pool, which has only one thread in kjk. The render
thread runs that pool's tasks while it waits for its own tasks, so it
could take the wait and sleep in it. The frame just handed to it was then
drawn after the wait, and its input was as old as before. On an M-series
Mac with a frame rate limit of 60, this made the delay from input until
the graphics card finished the frame 26 ms instead of 16 ms.

A run without pipelined rendering has no `RenderExtractApp`. In that case
`display::pace` waits itself, as before.

## The three methods

The game picks one method each frame from the setting and from what the
graphics driver offers.

### kjk's own limiter

This method works on every graphics card and on macOS. Before frame N+1
reads its input, the game waits until the graphics card has at most 1 or 2
frames left to draw. The wait polls the device every 200 microseconds and
stops after 100 milliseconds at most, so a lost signal can never freeze the
game.

With 1 frame, the input is as new as it can be. With 2 frames, the
graphics card always has the next frame waiting, and the input is one frame
older. 1 frame lowers the frame rate only when the processor's part of a
frame, from reading input to submitting the frame's commands, takes about
as long as a whole frame. The main thread and the render thread must then
work on two frames at once, and 1 frame does not let them. On an M-series
Mac with no frame rate limit, 1 frame cost no frame rate at 1920×1080,
2560×1440 and 3840×2160, and shortened the delay by 5 to 23 ms. At
1280×720, where the game drew about 350 frames a second with 2 frames, 1
frame lowered the frame rate by about 30% and shortened the delay by less
than 1 ms.

The limiter therefore chooses for itself (`latency/queue.rs`). It keeps
running averages of the frame period and of the time from a frame's input
to the submit of its commands. It uses 2 frames once that time is at least
90% of the frame period, and 1 frame again once it is below 85%. With 2
frames the period is never longer than with 1, so the limiter does not
switch back and forth.

### AMD Anti-Lag

This method uses the Vulkan extension `VK_AMD_anti_lag`. AMD's Windows
driver and Mesa's RADV driver from version 26.3 offer it. The game calls
`vkAntiLagUpdateAMD` with the input stage before a frame reads input, and
the driver decides how long to wait inside that call. The game calls it
again with the present stage, and the same frame number, before it presents
the frame. The `antiLag` device feature is turned on when the render device
is made.

### NVIDIA low latency mode

This method uses the Vulkan extension `VK_NV_low_latency2`, which is the
Vulkan form of NVIDIA Reflex. It needs `VK_KHR_present_id` as well. The
game:

- marks the window's swapchain for the mode when the swapchain is made
  (kjk's copy of `wgpu-hal`, `third_party/README.md`),
- sets the sleep mode on the swapchain (`vkSetLatencySleepModeNV`), with
  Boost and the frame rate limit. To turn the mode off, the game passes a
  sleep mode with everything off. The spec also allows a null pointer for
  that, but NVIDIA's driver 621.40 crashes on a null pointer,
- calls `vkLatencySleepNV` before a frame starts and waits on the timeline
  semaphore that the driver signals,
- sends the driver markers for the frame's simulation start and end, its
  input, its render submit and its present. The simulation start marker
  comes right after the sleep, and the input marker right after it, as the
  spec asks. With frame generation, the presenter's presents also get the
  out-of-band present markers.

NVIDIA's driver decides how long each sleep lasts. On the owner's PC, with
the screen's 165 Hz refresh rate holding the frame rate, the driver slept
in only about 40% of the measured seconds. While it slept, the delay until
the present fell from 11.5 ms to 7.4 ms. While it did not, the delay was
the same as with the mode off. With a frame rate limit of 160, just below
the refresh rate, the driver slept in every measured second, and the delay
was 7.3 ms. On a screen with a variable refresh rate, the game therefore
sets a limit just below the refresh rate (see "Frame rate limits" below).

The game does not use the names "NVIDIA Reflex" or "AMD Anti-Lag" in its
menus, because the vendors' marks may need their approval.

### Which method the game picks

| Setting | Driver offers | Method |
|---|---|---|
| Off | anything | none |
| On or On + Boost | NVIDIA's mode, and the window has a Vulkan swapchain | NVIDIA low latency mode |
| On or On + Boost | AMD Anti-Lag | AMD Anti-Lag |
| On or On + Boost | neither | kjk's own limiter |

If a call to NVIDIA's driver fails, the game logs it and uses kjk's own
limiter for the rest of the run. When the method changes, the game turns
off the driver mode it no longer uses.

A headless run keeps the mode off unless `KJK_LOW_LATENCY` asks for it, so
that test runs keep their timing.

## Frame rate limits

### The limit below the refresh rate

At the refresh rate itself, every frame waits in its present until the
screen is ready, and NVIDIA's driver then often skips its sleep. Just below
the refresh rate, no frame waits there. Low Latency Mode therefore sets a
limit just below the refresh rate, but only where the limit makes no
player's game worse (`display::RefreshHold`):

- The screen must use a variable refresh rate, such as G-SYNC or FreeSync.
  Such a screen waits for each frame, so a frame rate just below its
  refresh rate shows every frame once. On a screen with a fixed refresh
  rate and v-sync on, the same limit would show some frames twice. On a
  60 Hz screen at 58 frames a second, that happens twice a second.
- The screen must hold the game at its refresh rate. That happens with
  kjk's v-sync on, or when the graphics driver syncs by itself, for example
  with v-sync forced in NVIDIA's control panel. The game notices the second
  case when the frame rate stays within 1% of the refresh rate for 2
  seconds while kjk's v-sync is off and the pacer allows more. With v-sync
  off and no such sync, the game keeps drawing as fast as before, up to
  240 frames a second. A game that the graphics card itself holds within
  1% of the refresh rate for 2 seconds looks the same, and it gets the
  limit too. On a 165 Hz screen that costs it at most 8 frames a second,
  on a screen that has no tearing below its refresh rate.

The limit is R - R² / 3600 frames a second for a screen of R Hz, rounded
down. NVIDIA's Reflex SDK uses the same rule. That is 59 on a 60 Hz screen,
138 at 144 Hz, 157 at 165 Hz and 224 at 240 Hz. When the player's own
frame rate limit is lower, the player's limit is used instead.

Only the graphics driver can say whether the screen uses a variable
refresh rate. kjk asks it once a second through the Vulkan extension
`VK_EXT_present_timing` (`latency::refresh_mode`). The spec says the screen
uses a variable refresh rate when `vkGetSwapchainTimingPropertiesEXT`
returns `UINT64_MAX` as the `refreshInterval`. The extension needs
`VK_KHR_present_id2`, `VK_KHR_calibrated_timestamps` and the instance
extension `VK_KHR_get_surface_capabilities2`, and the game turns them all on
when the driver offers them. kjk's wgpu-hal copy makes the window's
swapchain with `VK_SWAPCHAIN_CREATE_PRESENT_TIMING_BIT_EXT` and holds the
swapchain's lock during the query. NVIDIA's Vulkan driver notes list the
extension in Windows driver 582.15 from December 2025, and Mesa has it from
version 26.1. No test has yet checked what driver 621.40 reports. On DX12,
on macOS, and with older drivers, the game never learns the refresh mode,
so it sets no limit there.

The limit applies with any of the three methods. It applies only to a game
with a window, and not with `KJK_UNCAPPED=1`, which the benchmark sets.
`performance.txt` says which refresh mode the driver reported, and reports
the limit in its "In play, kjk draws at most" line.

### Which limit applies

Only one frame rate limit runs at a time. With AMD Anti-Lag or NVIDIA's
mode and frame generation off, the driver applies the limit. kjk passes it
as `maxFPS` to AMD's driver, and as `minimumIntervalUs` to NVIDIA's. In
every other case kjk's own pacer applies the limit, in `BeforeInput`.

With frame generation on, kjk always applies the limit itself. Neither
extension's specification says which presents the driver counts when
generated frames are presented between real ones. The limit then counts
presented frames, so the game draws half of it as real frames. On a 165 Hz
screen with a variable refresh rate, the limit below the refresh rate
allows 79 real frames and 157 presented frames a second.

## Frame generation

With FSR 3.1 frame generation, the render thread hands each real frame to
the presenter thread, which presents a generated frame and then the real
one. The frame's number goes with it (`PresentFrameOut.latency_frame`), so
the presenter can mark the real frame's present. AMD Anti-Lag's present
call is made only for real frames. NVIDIA's out-of-band present markers
are sent for both.

In menus, movies and other frames that frame generation skips, the
presenter presents the real frame itself on the render thread
(`present_direct`). That present gets the same out-of-band markers and
AMD's present call, so the drivers see every present the game makes.

## Raw Vulkan startup on Windows and Linux

Both extensions must be turned on when the render device is made. Every
Windows and Linux build therefore starts the renderer through Bevy's raw
Vulkan path (`raw_vulkan_init`), not only DLSS builds. kjk's copy of
`bevy_render` changes this path in two ways:

- The raw Vulkan instance is made only when the allowed backends include
  Vulkan. `WGPU_BACKEND=dx12` still picks DX12.
- When a Vulkan driver loads but offers no usable adapter, the renderer is
  made again through wgpu's own choice among every allowed backend. On
  Windows this is DX12. Upstream Bevy stops with "GPU not found" instead.

## Environment variables

| Variable | Effect |
|---|---|
| `KJK_LOW_LATENCY=off`, `on` or `boost` | Overrides the saved setting. It also turns the mode on in a headless run. |
| `KJK_LATENCY_LOG=1` | Measures the delays and logs them once a second under the `latency` target (see below). |
| `KJK_LATENCY_QUEUE=1`, `2` or `3` | Makes kjk's own limiter always allow this many frames on the graphics card, instead of choosing 1 or 2 itself. |

While `KJK_LATENCY_LOG=1` is set, a thread polls the device every 250
microseconds. wgpu learns that the graphics card has finished a frame only
when someone polls the device, which the render thread otherwise does at its
next submit, up to a frame later. The "graphics card done" delay is
therefore recorded only while the game measures. Without the thread, kjk's
own limiter would see finished frames sooner than the other methods, and the
comparison would be unfair.

Each `input delay` line has these running averages, in milliseconds:

- `period_ms` is the time between the starts of two frames.
- `submit_ms` is the time from a frame's input to the submit of its
  commands.
- `wait_ms` is the main thread's wait before a frame reads input. It holds
  the frame rate limit's wait, kjk's own limiter's wait, and the time inside
  AMD's input call or NVIDIA's sleep.
- `render_ms` is the render thread's time from the start of a frame's
  render graph to the end of its present.

## What performance.txt says

`performance.txt` has these lines about the mode:

- the setting, the method in use, and which extensions the driver offers,
- for frames without and with frame generation, the time from reading
  input until the frame was presented, as the median, the 95th and 99th
  percentiles and the maximum over the last 1,200 frames,
- the same times until the graphics card finished the frame, when the game
  measured,
- on NVIDIA's mode, the driver's own times of a recent frame, from input to
  the end of the present and to the end of the graphics card's work.

## Measurements

The results of the measurement runs are in
`docs/superpowers/plans/2026-12-13-low-latency-modes.md`, under "Status".

## Testing on hardware

| Machine | Graphics API | Methods to test |
|---|---|---|
| Windows, NVIDIA | Vulkan | kjk's own limiter, NVIDIA low latency mode |
| Windows, Radeon | Vulkan | kjk's own limiter, AMD Anti-Lag |
| Windows, any card, `WGPU_BACKEND=dx12` | DX12 | kjk's own limiter, and the fallback to DX12 |
| Linux, NVIDIA proprietary driver | Vulkan | kjk's own limiter, NVIDIA low latency mode |
| Linux, Radeon, Mesa 26.3 or newer | Vulkan | kjk's own limiter, AMD Anti-Lag |
| Steam Deck | Vulkan | kjk's own limiter, and AMD Anti-Lag if SteamOS's Mesa offers it |
| macOS, Apple silicon | Metal | kjk's own limiter |

Each machine runs the same scene with `KJK_LATENCY_LOG=1`, once with the
setting off and once on, each time with frame generation off and on. The
log's `input delay` lines and `performance.txt` give the delays.
