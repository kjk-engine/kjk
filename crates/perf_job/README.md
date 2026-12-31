# The perf server and perf-job

The perf server is one kjk run that keeps an area loaded and measures many variants of it, one job after another. It loads the area once, so a job starts in seconds. The variants it compares take turns inside the same process, so two identical sides differ by well under 0.2 ms.

`perf-job` is its client. It starts the server, sends it jobs, prints the results as tables and writes them as JSON. It is built from this crate:

```
cargo build --release -p perf_job
```

## What the server does

The server is kjk started with `KJK_PERF_SERVE=<folder>`. perf-job starts it headless at 1920x1080 on an area, with the area's settings, and then sends it jobs through that folder.

A job names one or more camera views and one or more variants. For each view, the variants take turns in short blocks of frames, in the order A B, then B A, then A B again. That way a slow drift of the machine's speed falls on every variant alike. After each switch the server waits until no pipeline is compiling, then lets 60 more frames pass before it records anything.

For every recorded frame the server keeps these numbers:
- the wall time from one frame's start to the next ("frame ms"),
- the GPU time of every render pass and compute pass,
- the time the GPU was busy with the frame ("GPU busy"), which is the sum of the passes' exclusive times,
- the time from the frame's first pass start to its last pass end ("GPU span"),
- the main thread's time for the frame's main schedules ("main ms"),
- the render thread's time for the render schedule ("render").

Every pass is timed, and no pass needs timing code of its own. kjk's copy of wgpu-core gives each render and compute pass one pair of GPU timestamps, one at its start and one at its end (`third_party/README.md`). A pass's start timestamp can come long before its work. On Metal, when passes share a command buffer, the GPU stamps a pass when it schedules it, behind the passes in front of it. So the server splits the frame into the stretches between its timestamps, and gives each stretch to the pass that ends first among the passes under way, which is the one working. A stretch with no pass under way is idle and goes to nobody. These "exclusive" times of a frame's passes add up to its GPU busy time. A pass that runs several times a frame, such as a shadow pass per light, is added up under its label.

Each block runs its frames twice. The first run is as in the game, with up to 3 frames on the GPU at once. It gives the frame, main and render times. The second run has one frame on the GPU at a time and gives the GPU busy time and the pass times. When frames overlap on the GPU, a pass's interval also holds the next frame's work, so the GPU times need frames one at a time. A timed block therefore takes about twice as long as its frames. A frame that is not timed is counted by why, under the tables and in the JSON ("untimed"). `startup.KJK_PERF_DUMP=N` writes the raw timestamps of the first N timed frames to the server's log.

By default a job steps the game's clock by exactly 1/60 of a second per frame ("step" clock), whatever the frame took to draw. So every variant sees the same motion per frame. A job can also freeze the clock (`--clock frozen`) or let it follow the wall clock (`--clock run`).

While no job runs, the server draws two frames a second, so it leaves the GPU to other work.

Without `KJK_PERF_SERVE`, none of this runs. The timestamp hooks in wgpu-core cost one atomic load per pass while no frame is being timed.

## The home folder

perf-job keeps its files in a home folder, given by `--home DIR` or by the `KJK_PERF_HOME` variable. It holds:
- `bin/kjk-server` (`kjk-server.exe` on Windows): the kjk binary the server runs, unless `--exe` names another. Copy `libsteam_api` beside it. perf-job copies the binary, and any Steam library beside it, into the server's folder at each start, so a build that replaces the binary never touches a running server.
- `areas/`: one file per area (see below).
- `server/`: the server's folder. `jobs/` holds the waiting job, `results/` the results until perf-job takes them, `status.json` what the server does, `started.json` what it was started with, `logs/` kjk's output with one file per start, `home/` the game's settings, and `work/` kjk's run folder.
- `server-1/`, `server-2/` and so on: the folders of servers that a job starts for variants with start-up settings or binaries of their own.

When several people or programs share a machine, `--lock CMD` or the `KJK_PERF_LOCK` variable names a lock command. perf-job then runs itself again under that lock before it starts a server or runs a job, as `CMD NAME PERF_JOB ARGS...`, with `KJK_PERF_LOCK_HELD=1` set. A pictures job only draws, so it asks for a shared turn by putting `--shared` before `NAME`. Without a lock command, perf-job runs at once.

## Areas

An area file gives the module to load, the `KJK_*` settings to start it with, the game's settings file to start from, and the camera views. `areas/tar_m02ae.json` in this crate is the Taris Upper City Cantina with two views. A camera is `x y z yaw pitch [fov]`. An area file may also name a mod profile file under `profile`, such as the Nar Shaddaa slice's `profile-mods.toml`. perf-job then starts the server with `kjk --profile` and that file, and the profile's mods give the area its look file, its surroundings picture and its texture maps. Without `profile`, the server runs on the bare install. An area file may also hold `setup`, script commands (`docs/RUN.md`) that the server runs once the area is up, such as `"spawn g_sithtroop01; spawn g_sithtroop01"`. They need the game's clock, so let a job with the "step" clock run first when a later job freezes it. A relative `settings` or `profile` path is read from the area file's folder. A server started with one profile is started again for an area with another. `--area` takes an area's name in `HOME/areas`, or the path of an area file. The game's install folders (`KJK_KOTOR1`, `KJK_KOTOR2`) come from the environment, or from the area's `env`.

## Running a job

```
perf-job --home ~/kjk-perf run cantina-check \
    --area crates/perf_job/areas/tar_m02ae.json \
    --variant "base" \
    --variant "mine shaders=/path/to/kjk/crates/game_render/src" \
    --out perf-runs
```

If the server is not up, perf-job starts it first. Loading takes about two minutes. The server then stays loaded and idle for the next job.

The result is printed as tables and written to `OUT/NAME.json`. That file holds every block's raw numbers ("result") and the summaries ("summary"). The first table of each view gives each variant's frame ms, GPU busy, GPU span, main ms and render ms, as medians with the 25th to 75th percentile. Below it, each variant is compared with the first one, round by round. For example, "mine - base frame: -0.310 ms (rounds -0.402 to -0.255)" means that the median of the round-by-round differences is -0.31 ms, and that the rounds ranged from -0.40 to -0.26 ms. The pass table ranks the passes by their mean exclusive time, with a difference column per variant.

A variant is one quoted string. It starts with its name. After the name it may have any of these:
- `shaders=DIR`: a folder of `.wesl` files. Only the files the folder holds replace the server's own, so a folder may hold just the one or two shaders you changed. At each start the server writes the shaders built into its binary into `server/run/shaders`, so they always match the binary that runs.
- `KJK_X=VALUE`: a setting that changes while the server runs (see below).
- `display.x=VALUE`: one of the game's graphics options, such as `display.ssr=half`. The server sets it as the Graphics options screen does.
- `preset=NAME`: a graphics preset: classic, low, medium, high or ultra.
- `exe=PATH`: a kjk binary of the variant's own, for changes to Rust code.
- `startup.NAME=VALUE`: a variable given at start-up, such as `startup.WGPU_BACKEND=dx12`.
- `timer=off`: no pass timer for this variant. Use it only to measure the timer's own cost.

Without `--variant`, a job has one variant called base.

Other options of `run`:
- `--views`: views of the area, separated by commas. The default is every view of the area.
- `--camera "NAME X Y Z PITCH YAW [FOV]"`: a camera given with the job, in place of the area's views. Its pitch comes before its yaw, as photo mode takes them, while an area file gives the yaw first. It is photo mode's camera, with the main character hidden and no interface or corner line. A last word `own` shows the main character. `--camera "NAME own"` is the game's own camera on the main character, with the interface. The option can be given several times.
- `--cams FILE`: every camera of a camera file whose first word is the area's module. Each line is `AREA NAME` and then the words of a `--camera`. A line that starts with `#` is a comment.
- `--pictures`: one picture of each view and variant, and no frames recorded. The variants take turns, each over every view, so a shader folder compiles once. The pictures are written to `OUT/NAME/<view>-<variant>.png`, and their paths are printed.
- `--exe`: the server's binary, in place of `HOME/bin/kjk-server`. The shared server stays loaded on that binary for the next job that names it. When the running server was started with the same binary and the same settings, a job on another area travels there instead of starting the server again.
- `--frames`: frames recorded per block (default 120).
- `--blocks`: rounds, that is blocks per variant and view (default 4). More rounds give a steadier answer.
- `--settle`: frames left out after each switch, once nothing compiles (default 60).
- `--screenshots`: a screenshot of every view and variant after its first block, written to `OUT/NAME/<view>-<variant>.png`.
- `--clock step|frozen|run`: see above.

Other commands: `perf-job status` says what the server does. `perf-job stop` ends it. `perf-job show OUT/NAME.json` prints a result's tables again. `perf-job start --area AREA` starts the server by hand.

## Settings

A setting in a variant is handled in one of two ways.

**Live.** These change from one frame to the next. They are the settings the game's visual settings take from the environment (KJK_TONEMAP, KJK_BLOOM, KJK_EXPOSURE_BIAS, KJK_DARK_ROOM_LIGHT, KJK_PBR, KJK_PBR_SPECULAR, KJK_AO, KJK_AO_STRENGTH, KJK_PHASE5, KJK_CONTACT_SHADOWS, KJK_WATER, KJK_SSR, KJK_SSR_STRENGTH, KJK_VOLUMETRICS, KJK_VOLUMETRICS_STRENGTH, KJK_SOFT_PARTICLES, KJK_RT, KJK_PHASE6, KJK_RT_DIRECT, KJK_RTGI, KJK_RTGI_STRENGTH, KJK_RT_REFLECTIONS and KJK_OVERLAY_KEY), plus KJK_AA, KJK_WEAPON_LEVEL and KJK_HAIR. The graphics options and presets are live too. The server changes them through `crates/game/src/live_env.rs`. Each change leaks one small copy of the visual settings, which is fine for a measuring tool.

**With a server of its own.** Every other setting is read only once, when kjk starts. Write such a setting as `startup.KJK_X=VALUE`. For each such variant, and for each variant with its own binary (`exe=`), perf-job starts a server of its own, in a folder of its own. That server loads once and stays loaded for the whole job. Each block runs on its variant's server, in the order A B, B A, and so on, while the other servers idle at two frames a second. The job's servers stop when the job ends. When memory does not allow another loaded server, perf-job instead starts one server again for every block, which costs a load per block.

A variant that sets a graphics option also drops the start-up setting that would override that option. For example, an area that starts with KJK_SSR=full would make `display.ssr=half` change nothing. So the server lifts KJK_SSR for that variant. An option that a master switch can turn off lifts that switch too: KJK_PHASE5 for contact shadows, water, reflections, volumetrics and soft particles, and KJK_RT and KJK_PHASE6 for the ray-traced options.

## Rules

- A shader folder only works when its shaders fit the binary. A shader that needs a new binding or a new Rust-side value does not compile on the server's binary. Then use `exe=` with your own binary and `shaders=` with your folder. The tables print "PIPELINES FAILED" for a variant whose shaders did not compile, and its numbers mean nothing.
- Put both sides of a comparison in the same job, as two variants. Never compare numbers from two different jobs or two machines. Every result names its machine, its graphics card and its backend.
- A job lives only while its client does. perf-job touches a heartbeat file every second while it waits. When the client is cancelled or dies, the server stops the job within 15 seconds, puts itself back as it was, and takes the next job.
- On Windows, the "main cpu" and "rend cpu" columns are empty, because the per-thread CPU time is read only on macOS and Linux. D3D12 compiles shaders with FXC unless `WGPU_DX12_COMPILER=dxc` is set. perf-job copies `dxcompiler.dll` and `dxil.dll` next to the server when they are beside its binary or in `HOME/bin`.
