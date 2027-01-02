# Running and scripting `kjk`

```bash
kjk                                   # opens the window, runs until closed
kjk --cmds 'wait 60f; screenshot first; dump; quit'
kjk --headless --cmds 'wait 60f; screenshot; quit'   # no window
kjk --load quick                      # opens on a save (`quick`, `0001`, …), as the main menu loads it
KJK_PERF=1 kjk --cmds '…'             # also writes a trace
kjk play --mute …                     # no sound (or KJK_MUTE=1); the settings' volumes untouched
kjk play --lighting enhanced …        # lit as classic, enhanced or baked for this run (or KJK_LIGHTING); the options untouched
kjk --reset-display                   # opens in a window: the settings' screen resolution put back
KJK_MOVIES=1 kjk play --headless …    # movies played headless too (SOUND.md)
KJK_AA=taa kjk play --headless …      # anti-aliasing for the run (1, 2, 4, taa, dlaa, dlss_quality, …; `game::temporal`)
KJK_AA=taa_performance kjk …          # kjk's own upscaler: the scene drawn at a half of the window's side (taa_quality, taa_balanced, taa_ultra_performance; `game::upscale`)
KJK_SHARPEN=0.5 kjk …                 # the sharpening after TAA, the upscaler and DLSS for the run, from 0 (off) to 1, over the Sharpening option, for tuning
KJK_AA=taa KJK_MOTION_DEBUG=1 kjk …   # the motion vectors TAA/DLSS read, drawn over the scene
KJK_DEPTH_PREPASS=none kjk …          # sets the depth prepass's coverage for the run (none or full) in place of the GPU load check. The old value rooms now gives full. TAA, the upscalers and ambient occlusion still get the full one (`game::prepasses`, docs/PREPASSES.md)
KJK_SHADOW_TILES=off kjk …            # Shadows at High without shadow tiles: capsules and boxes only
KJK_CHECKED_SHADERS=1 kjk …           # kjk's own shaders compiled with wgpu's runtime checks: every array index clamped and every loop bounded (`game::shader_checks`); 0 turns them off
KJK_SHADER_DIR=crates/game_render/src kjk …  # the shaders in that folder read from it instead of the copies built in, and compiled again while kjk runs when a file changes (`game::shader_checks`). The main shader and the rendering hub's shaders are in crates/game_render/src. `src` names this checkout's crates/game/src, which holds the game's own shaders; kjk warns when that folder is named, since it holds none of the hub's
KJK_SHADER_DUMP=folder kjk …  # the final text of every shader that kjk makes is written into that folder, which must exist
KJK_WEATHER=rain kjk …                # forces the weather of an area whose look file has a weather profile (rain, snow, clear; roll by default), for pictures and films (docs/WEATHER-AND-FOG.md)
KJK_WEATHER_ROLL_S=30 kjk …           # rolls the weather of an area whose look file has a weather profile every 30 s instead of every 300, to watch it change
KJK_CAMERA_CSV=cam.csv kjk …          # writes the scene camera every frame to cam.csv, to find snaps and jitters. Columns `t,dt,x,y,z,fx,fy,fz,fov,bx,by,bz,scene`: the game's seconds, the frame's length in seconds, the camera's place (y up), its forward direction, `fov`, the vertical field of view in degrees, `bx,by,bz`, the place of the player's own body as it is drawn, and `scene`, the number of the shown scene. It goes up when the player comes into another area or another ship. The places then count from the origin of that one. Under a `roll` each row is one filmed frame, in order. A path that cannot be created is warned about in the log
KJK_FOG_GRID=off kjk …                # no fog grid in any area: the volumetrics pass draws the lamps, so a benchmark measures what the grid costs; the perf server can change it while kjk runs (`game_render::fog_grid`)
KJK_FOG_BEAMS=off kjk …               # the fog grid's beams get no shadow maps or rays, so a benchmark measures what they cost; the perf server can change it while kjk runs (`game_render::fog_beams`)
KJK_SKY_HAZE=off kjk …                # no sky haze in any area, so a benchmark measures what it costs; the perf server can change it while kjk runs (`game_render::sky_haze`)
KJK_SKY=original kjk …                # the game's own sky where a sky file asks for a calculated one, so a benchmark measures what that costs; the perf server can change it while kjk runs (`game::sky_now`)
KJK_SKY_SHIPS=off kjk …               # the ships of an area's sky file are not drawn, so a benchmark measures what they cost; the perf server can change it while kjk runs (`game_sky::traffic`)
KJK_FOG_GRID_DEBUG=1 kjk …            # the fog grid's light in the air drawn four times as bright in place of the frame
KJK_FOG_BEAMS_DUMP=folder kjk …       # each beam's shadow map written to the folder as a grey picture when the area loads
KJK_RAIN_DEBUG=2 kjk …                # the look file's raindrops show one light alone: 1 the ambient, 2 the area's lamps, 3 the light cones, 4 the frame round each drop (`game_render::rain_fall`)
KJK_RAIN_RUNOFF_DEBUG=1 kjk …         # the drip edges of the rain's runoff drawn in place of the water, from blue for the odd drop to red for a stream (`game_render::rain_runoff`)
KJK_PASS_TIMES=1 kjk …                # each timed pass's GPU time logged as a mean over 100 frames; KJK_PASS_TIMES_WINDOW=30 takes the mean over 30 (`game::pass_times`)
KJK_PERF_SERVE=folder kjk …           # kjk runs as the perf server, taking jobs from that folder; KJK_PERF_PASSES=128 times up to 128 passes a frame (96 by default), and KJK_PERF_DUMP=10 logs the raw timestamps of 10 frames. The client is perf-job (crates/perf_job/README.md)
KJK_MERGE_ROOMS=off kjk …             # each room part drawn on its own: a room's still, opaque parts that share a material are otherwise drawn as one mesh (`game::scene`)
KJK_MERGE_CELL_M=8 kjk …              # a room's merged meshes split into squares of this many metres, for a bench; 0, the default, keeps one mesh per material for the whole room
KJK_MERGE_PROPS=off kjk …             # each placeable part drawn on its own: a placeable's still, opaque parts that share a material are otherwise drawn as one mesh
KJK_SHARE_MESHES=off kjk …            # every model gets meshes of its own: identical meshes are otherwise shared, so copies of a placeable or a character draw together
KJK_PRUNE_ROOM_NODES=off kjk …        # every room node gets an entity: a room with no clips, emitters or skins otherwise hangs its meshes from its root
KJK_SKIN_ONCE=on kjk …                # a compute pass skins each character with shadow tiles once a frame (`game_render::skin_once`)
KJK_EXTRACT_GATES=off kjk …           # every one of Bevy's extract systems runs on every frame, even with nothing to copy (see "Three switches change how kjk runs")
KJK_DANGLY=off kjk …                  # no danglymesh sways: hair, flaps and hoods stay at rest, to weigh the sway's cost in a bench (`game::dangly`)
KJK_LOOSE=off kjk …                   # no robe and cape solver: robe skirts and capes play their clips' keys as before, to weigh the solver's cost in a bench (`game::loose_parts`)
KJK_LOOSE_TUNE=damping=12,cape.bend=5e-4 kjk …  # the robes' and capes' default values changed for the run, for tuning: reach, max_distance, stretch, bend, drive, damping, inertia, radius, hang and link, for robes and capes, or for one kind with robe. or cape. before the name (`asset_ja::loose::physics::tune`)
KJK_LOOSE_TRACE=t.jsonl kjk play …    # the robe and cape solver writes one JSON line per body per frame, and one per substep from KJK_LOOSE_TRACE_FROM to KJK_LOOSE_TRACE_TO seconds of game time; the log lists each model's points (`game::loose_parts`)
KJK_LOOSE_RECORD=r.rec kjk play …     # the robe and cape solver writes the animated skeleton it reads, one binary frame per body per frame, for `loose-replay` (`loose_wear::record`)
KJK_LOOSE_OVERLAY=1 kjk play …        # draws the robe solver's capsules, points, bones and targets over a body in play; KJK_LOOSE_GHOST=0.5 fades that body (`game::loose_view`)
KJK_CLOTH_AT=3:off,5:high kjk play …  # the Cloth Physics level changes at those seconds of game time, to record a robe blending between its clips and the solver (`game::loose_parts`)
KJK_SIDE_CAM=90,3.2,1,8,40 kjk play --camera side …  # places the side camera: yaw around the player from the side, distance, height, pitch and field of view, here behind the player
KJK_STEP_BATCH=off kjk …              # each frame steps all but its last tick on the main thread, as before the step thread took them all (docs/SIM.md, "The step thread")
KJK_STEP_ASYNC=off kjk …              # each frame waits for the step thread to finish its ticks before it draws, as every frame did before 2026-11-29 (docs/SIM.md, "The step thread")
KJK_STEALTH_SHELL=1 kjk …             # Stealth Mode drawn with KOTOR's fallback shell instead of its distortion (COMBAT.md)
KJK_SHADOW_DEBUG=3 kjk …              # rooms show the shadow tiles' atlas: the characters' layer (4: the placeables')
KJK_RAYS=on KJK_AA=taa kjk …          # Shadows at Ultra for the run, whatever the settings say, on a card with ray queries (`game_render::ray_structures`)
KJK_SOFTWARE_RENDERER=1 kjk …         # a run with a window draws on a software renderer (Windows' WARP, llvmpipe) instead of closing with a message (`game::crash::refuse_software_adapter`)
KJK_RAYS=off kjk …                    # the render device is made without ray queries, as on a card that has none; Ultra draws as High
KJK_RAYS=on KJK_AA=taa KJK_SHADOW_DEBUG=5 kjk …  # characters, placeables and doors show in colour where a ray from the camera meets their structures
KJK_RAYS=on KJK_AA=taa KJK_SHADOW_DEBUG=6 kjk …  # the rooms' meshes show in colour where a ray from the camera meets their merged structures, one colour for each mesh
KJK_ROOM_QUERIES=off kjk …            # the rooms hidden behind walls are drawn too: no occlusion queries, only the VIS and the fog pick the rooms (`game::room_queries`)
KJK_PROBES=off kjk …                  # Enhanced lighting without the light probes: characters take the area's flat ambient (`game::light_probes`)
KJK_PROBES=only kjk …                 # characters, placeables and doors show their probe light alone, with no lamps and no texture
KJK_PARTICLE_LIGHT=off kjk …          # smoke, dust and steam keep the area's flat ambient, as before they took the room's light from the probes (`game::particle_light`)
KJK_LAMP_SHARE=1 kjk …                # all of each lamp's share is taken out of the probe light (0 to 1; half by default), for tuning
KJK_AO=on kjk …                       # Ambient Occlusion on for the run, whatever the settings say (`off` turns it off); it still needs Enhanced lighting and TAA, DLSS or the upscaler (`game::ambient_occlusion`)
KJK_AO=on KJK_AO_DEBUG=1 kjk …        # the surfaces that take ambient occlusion show it alone: white in the open, darker where something stands close
KJK_AO=on KJK_AO_DEBUG=2 kjk …        # those surfaces show the normals the occlusion is worked out from (green faces up)
KJK_AO_LIGHTMAP=0.3 kjk …             # the share of the occlusion a lightmapped surface takes (0 to 1; 1 by default), for tuning
KJK_AO_CONTACT=0 kjk …                # the share of the contact darkening under bodies kept while ambient occlusion is on (0 to 1; all of it by default), for tuning
KJK_ROOM_SHADOW=up kjk …              # the room's light that characters and placeables keep off the floor comes from straight above, as it did before step 7b, to compare pictures
KJK_ROOM_SHADOW=lamps_out kjk …       # that light's direction is found after the listed lamps are taken out of the probe light, to compare pictures (by default it is found before)
KJK_RESHADE_DEPTH=1 kjk …             # the cameras that draw over the world keep its depth in the window's depth texture, as they do when ReShade is loaded, for ReShade's depth effects (`0` turns it off even with ReShade; `game::reshade`)
KJK_RESHADE_FAKE_OVERLAY=1 kjk …      # the run acts as if ReShade's overlay were open the whole time: the mouse is ignored and the cursor is free, to try this without ReShade
KJK_HILT_SWAY=off kjk …               # a holstered lightsaber stays at its resting pose on the belt loop and does not swing, to compare the two (`game::hilt_stow`)
KJK_SABER_BLADE=sprites kjk …         # lightsaber blades are drawn as JA draws them, camera-facing glow sprites and a core quad, instead of two round tubes, to compare (`game_render::saber_capsule`)
KJK_HEAD_LOOK=off kjk …               # heads look at no one: no conversation look nor glance, to compare (`KJK_AUDIT_OFF=head_look` too; `game::head_look`)
KJK_FOOT_PLANT=off kjk …              # a humanoid's feet are not planted on the floor under them, to compare (`collision` plants them on the sim's collision alone, not the rooms' drawn floor; `KJK_AUDIT_OFF=feet` also leaves them out; `game::foot_plant`)
KJK_REPLAY_STAGE=arena@302nar kjk sim replay run.kjkr   # replays a recording made on an arena stage in the level that stage makes. The module alone does not make the stage's level
KJK_REPLAY_HOSTILE=GandThug,TranThug kjk sim replay …   # with KJK_REPLAY_STAGE, the creatures that `--hostile` turned against the player when the recording was made, separated by commas
KJK_REPLAY_TIMES=times.txt kjk sim replay run.kjkr      # also writes each tick's number and the microseconds since the tick before it, one tick a line. A tick after a checkpoint also counts the time to hash the checkpoint
kjk movie import k1 01a               # a movie made ours by ffmpeg, in the store
kjk installs --json                   # one JSON line: each game's folder (found, refused or missing) and whether ffmpeg is there, for the launcher; no window
kjk installs --json --check k1 <dir>  # the same for one folder a player picked; nothing is written
kjk view k1 c_bantha --headless --cmds 'screenshot; quit'   # a model
kjk view ja maps/t1_sour.bsp          # a Jedi Academy level, lit by its own stored light (or the lightmaps kept beside it), with its static models, its doors and its sky, the camera at the player's start (`asset_ja::level`, `asset_ja::sky`)
kjk play --stage ja:t1_sour           # the same level to walk in: its brushes are the collision, the player stands at its start (`asset_ja::level_collision`)
kjk view k1 n_darthmalak --clip cut013w --clip-from m44aa_c02_char02 --bones --ghost 0.55 --slow 0.4   # one clip of a model in a loop, with its loose bones drawn (docs/RAGDOLLS.md, "Seeing the loose parts")
kjk rig a --game tsl --body pmbim --head pmha01 --moves acrobatics --capsules --marks --bones --ghost 0.4   # the 14 ragdoll capsules over a robed body doing acrobatics
kjk rig a --game tsl --body pmbim --head pmha01 --moves acrobatics --sim   # the robe moved by the robe and cape solver (docs/RAGDOLLS.md)
kjk loose-replay tsl pmbim r.rec --frames f.csv   # the robe solver stepped again on a KJK_LOOSE_RECORD record, the same way every time, with its counts in each frame and the solver's time per step (`loose_wear::replay`)
KJK_LOOSE_RATE=120 kjk loose-replay tsl pmbim r.rec   # the same, with the solver at 120 substeps a second instead of 240, to test a lower rate against passing through the body (`loose_wear::replay`)
cargo run --release -p loose_wear --bin loose-replay -- counts set.txt   # the same replay without the game, on every record of a set at once, with the count tables (`loose_wear`)
cargo run --release -p loose_wear --bin loose-replay -- pictures tsl pmbim r.rec --at 8.2,8.5,8.8 --out p.png   # chosen frames of the replay from the side, drawn without the game, with --against's build in a second row
cargo run --release -p loose_wear --bin loose-replay -- convert r.jsonl r.rec   # an older record of JSON lines turned into a binary record
kjk gui catalogue --story main_menu/at-rest --at deck --headless --cmds 'wait views; screenshot; quit'   # a UI story on a virtual screen (UI-CATALOGUE.md, "The catalogue in the game")
KJK_VIDEO_MEMORY_MIB=4096 kjk play --stage 201tel --headless   # the game as on a graphics card with 4 GB of video memory: textures that do not fit are made smaller (`video_memory`)
```

`KJK_VIDEO_MEMORY_MIB` caps the video memory budget at that many MiB, on
any graphics card. It is the one setting for a smaller card. The cap also
sets the card's size for World Streaming's tier, for the dormant texture
pool and for the shadow atlas, so a capped run streams and draws shadows as
a card of that size does. The other streaming and shadow variables only
override one part for tests. Without the cap, the budget is the one the
card's driver reports on a discrete card, and there is none on an
integrated card or on Apple's GPUs. On Linux the card's size is read from
Vulkan's largest device-local heap.

The game keeps a reserve free for meshes, render targets and ray tracing.
The reserve is 10% of the budget, at least 256 MiB (384 MiB when ray
tracing is on) and at most 768 MiB. A budget smaller than three times that
floor keeps 35% of itself, and at least 64 MiB. The budget less the reserve
is the usable limit.

The pressure says how close the game is to the usable limit. It is tight
when less than 128 MiB is left, and normal again when 256 MiB is left. It
is critical when nothing is left, and an emergency for 16 frames after the
driver refuses an allocation. Under any pressure the game stops staging the
next area, drops textures kept for a return to an area, tears departing
areas down at once and drops hidden areas, in that order. Under critical
pressure it then makes the largest texture of the current area one mip
level smaller, one texture every 8 frames. A texture that would go past the
limit is made without its largest mip levels until it fits. When the
pressure is normal again, the reduced textures are made whole again,
smallest first, two in a frame at most, when they leave 128 MiB free. A
mesh or a ray tracing structure that the driver refuses waits and is tried
again, and up to 8 frames in a row with an out-of-memory error are logged
instead of ending the game.

The render facts `vram_budget_mib` and `textures_reduced` and the dump
facts under `video_memory` show the budget, the reserve, the pressure and
the counts. `KJK_VIDEO_MEMORY_TRACE=1` adds one log line a second, under
the target `video_memory_trace`, with the same numbers, for a chart of a
run. On a capped run on an integrated card or on lavapipe, the
memory in use is what wgpu has allocated, because lavapipe counts all of
the system's memory as in use.

`KJK_VIDEO_MEMORY_REFUSE_PERCENT` is for tests of a full graphics card.
wgpu then refuses any allocation that would take the game past that
percent of the card's budget, as the driver of a full card does. It works
on Vulkan with the memory budget extension. lavapipe has the extension, but
its budget is all of the VM's memory and its use counts every program on
the VM, so there the percent is a share of the whole VM.

`KJK_ORIGIN_FOLLOWS_M` is how far the camera can go from the render origin before
the origin follows it, in metres. It is 4,000 without the variable. A smaller
number shows whether a player sees such a move (`docs/EXPERIMENTS.md`, E12). The
least number is 72. A dump's `render_origin` fact says where the origin is
(`at_m`), how often it has moved (`moves`) and the anti-aliasing of the frame
(`antialias`).

`KJK_HOME` names kjk's folder for its settings, saves and logs. When the
system's own folder for kjk has a file `moved-to.txt` whose first line is
the path of an existing folder, kjk uses that folder instead.

## Commands

Separated by `;` or new lines. Each one finishes only when what it promises
is true, and the next starts after it. A command that cannot keep its promise
ends the run with exit code 1; a script that does not parse exits with 2.

| command | finishes when |
|---|---|
| `wait 2s`, `wait 500ms`, `wait 30f` | the time, or that many frames, has passed |
| `screenshot [name]` | no render pipeline has been compiling for 3 frames (60 s limit), then `<name>.png` exists (10 s) |
| `film 8s [name]` | as `screenshot`, then every frame for that long (wall time) went to `<name>.rgb` (raw RGB, one frame after another, written on its own thread; about 1.4 GB for 10 s at 1280×720), and `<name>.txt` gives the size (`1280x720`), then each frame's ms since the first |
| `film 80s name 30fps` | as `film`, but the game's time moves exactly 1/30 of a second for each rendered frame, however long each frame takes to draw, and every frame is recorded. So the same script films the same frames every time. The film clock that `path` plays on starts again at 0 on the film's first frame. The rate must be from 16 to 120 frames a second |
| `roll name 60fps` | films as `film 80s name 60fps` does, with the same files and disk use. The differences: the commands after it run while it films, so a script can press buttons on film (`ui padbutton hold LeftBumper`) and count time in frames (`wait 30f` is half a second); it films until `cut`, not for a set time; and a `path` or `rain` ramp already playing plays on, rather than starting again at 0. Use `film` for a shot nothing presses on, and `roll` for one the script acts in. One roll at a time, with no `film` inside it (`clip` and `record` work). A script that leaves a roll uncut, or quits during one, is refused before it runs |
| `cut` | ends the roll. Game time follows real time again. The command finishes when all frames and `<name>.txt` are written |
| `dump [name]` | `<name>.json` is written: frame, elapsed time, entity count, facts such as the render adapter |
| `wait world`, `wait loading`, `wait loading_screen` | the state a plugin publishes is true (no module loading; one loading; its screen up) |
| `module end_m01ab [tag]` | the module is installed (`kjk play`), arriving at the tag's door or waypoint, and the world is up |
| `travel end_m01ab [tag]` | the same install asked for, done as soon as the game takes it: what follows runs while it loads (`wait loading_screen; screenshot`) |
| `camera 20 20 1.5 90 0 [60]` | at once: the camera at x y z (metres, game space) looking along yaw and pitch (degrees), with a vertical field of view if given |
| `path keys.txt`, `path off` | at once: the camera follows the keys of the file on the film clock, or is let go. Each line of the file is one key, `seconds x y z yaw pitch fov`, in rising time, and `#` starts a comment. Between keys the camera follows a Catmull-Rom curve. It starts and ends at rest, and two equal keys in a row hold the shot. A key that ends in `cut` makes the camera jump to it. The film clock starts at 0 when `path` runs and moves with the game's time |
| `rain 0 1 30 8`, `rain off` | at once: in an area whose look file has a weather profile, how hard it rains goes from the first number to the second (each from 0 to 1) over the third, in seconds, starting the fourth number of seconds into the film clock (0 when left out). It eases in and out, and holds the first number before and the second after. The fog, the puddles and the wet surfaces follow it as they follow the weather. `rain off` hands the rain back to the weather. The film clock starts again at 0 when `rain` runs, unless a camera path is playing, whose clock the ramp then follows |
| `lightning 2`, `lightning 2 4 -6 5.5` | at once: in an area that has lightning, a flash starts with flash clip 1, 2 or 3 (1 when left out). Its light stands 10 m above the controlled character, and the next two numbers move it that many metres along X and Y. The last number is when it strikes, in seconds on the film clock, so a flash can fall in the middle of a film. It strikes at once when the number is 0 or left out. It flashes even when the look file gives no chance of lightning, so a film can turn random flashes off and place one where it wants |
| `ui photo own hide`, `ui photo own show` | at once: the main character is hidden, or shown again, whether photo mode is on or not, for a film the camera makes alone |
| `ui open inventory`, `ui press BTN_OK`, … | at once: the request handed to the game's screens (`UI.md` lists them) |
| `vfx 2007 end_trask [9] [source]` | at once: a `visualeffects.2da` row played on the creature with that tag, as a script's would be, for that many seconds, a beam from the source's tag |
| `anim 2.5`, `anim run` | at once: animation and game time are held at that second (`kjk play` steps the sim up to it), or run with the clock again |
| `tick 400`, `tick run` | the world has stepped to that tick of the sim. The world is then held there. Frames go on, but no later tick is stepped until `tick run` or a later `tick`. An order given while the world is held lands on the next tick, once a few frames have passed (`wait 10f`). So a run that holds and gives its orders at the same ticks plays the same ticks every time. The command fails if the world is already past that tick, or if it has not reached it within 120 s. It works in `kjk play` without co-op, and it follows `wait world` |
| `record name 1.5 5.5 [30]` | game time is held at each frame's moment from 1.5 s to 5.5 s in turn (30 a second), each screenshotted (`name-0000.png`, …), then `name.mp4` is made of them with the run's `audio.wav` by `ffmpeg` (none: the frames stay, with a warning) |
| `clip name 9 [12]` | the game, running on, screenshotted 12 times a second of its time for 9 s (later when capturing falls behind), each frame stamped with the game's time it shows, then `name.mp4` of them with the sound (`SOUND.md`) |
| `size 1920 1080` | at once: a headless run's frame is resized to that width and height in pixels, as a player resizing the game's window would resize it. A run with a window fails this command. `size 0 0` stands for a minimized window. Every camera drawing the frame is then sized 0 by 0, as Bevy sizes the cameras of a minimized window on Windows, and the frame keeps its image. The next `size` brings the cameras back. |
| `quit` | always; the run ends with success |
| any other command, such as `god`, `spawn g_sithtroop01` or `attribute strength 18` | Runs any console command from `CONSOLE.md` (including legacy `arena ...` aliases). Validated before startup (exit code 2 on error). |

Unnamed screenshots and dumps are numbered (`screenshot-1`, `dump-1`, …).

A dump's `census` fact counts what a long session could pile up. It gives
how many entities have each component, the archetypes, the resources, and
the systems each schedule runs. It gives the render world's entities. It
gives how many buffers, textures, bind groups and other objects wgpu still
holds for the program (`gpu_objects`, counted every 30 render frames), and
the GPU memory wgpu's allocator has handed out (`gpu_memory`). The `assets`
fact counts the meshes, images, shaders and each kind of material. The
`vitals` fact gives the process's memory, on Windows its private bytes
(`footprint_mb`) and its working set (`resident_mb`). Dumps taken at the
same spot after each load or area change should give the same counts. A
count that grows each time is something the session keeps that it should
let go (issue 445).

`kjk play` (and `host`, `join`) opens its window at once on KOTOR's loading screen and loads its
stage on a thread meanwhile (as the main menu's New Game does), drawing the
scene's remembered pipelines while it waits. Its script starts once the
stage is in, so `wait 30f` is 30 frames of the game, as before. A stage that
does not load ends the run with exit code 1 and why.

## The run folder: `kjk-artifacts/runs/<utc time>-<pid>/`

- `kjk.log`: the log, without colours.
- `manifest.json`: git commit (with `-dirty`), build profile, headless or
  not, the script, the render adapter, and each install's fingerprint when
  the fingerprint cache already covers it (`kjk fingerprint` fills it).
- screenshots and dumps the script asked for, and `record`'s videos.
- `audio.wav` from a headless `kjk play`: its sound on the game's clock
  (`SOUND.md`).
- `inputs.kjkr`: the recording of a session (`docs/SIM.md`). The space stage writes the folder
  `recordings` instead. It has one file for each minute of the last hour, and the name of a file
  is its first tick. A file has the whole universe at its beginning and all that the players did.
  `kjk` has no command yet that plays such a file again. A campaign with flights writes no
  recording.
- `trace.json` with `KJK_PERF=1`: Chrome trace format, with a span per Bevy
  system per frame. Open it at <https://ui.perfetto.dev>. It is large (about
  15 MB per second of running), so it is opt-in.
- `long.tsv` with `KJK_PERF=long`: one line for each of the same spans that
  took at least 0.1 ms. A line has the time on the clock and the processor time
  of the span's thread. Other programs on a busy machine make the first one
  longer and barely change the second.

## Where a launch's time goes

```bash
kjk launch-report                      # end_m01aa, 3 launches
kjk launch-report --stage course --runs 5
```

Each launch is a headless `kjk play` that dumps `launch` (`dump launch`
in any script does too): the loader's phases in ms (the JA rig, the KOTOR
stage's installer, archives, plan and its parts, scene; the app's engine
and game plugins; the scene's spawn; the pipeline warm-up), and moments
since the process began (loaded, app built, world up, scene spawned,
pipelines warmed). The report tables each one's median, fastest and
slowest. A phase is added with `launch_times::timed` or `record`.

## Frame rate: `kjk bench`

```bash
kjk bench                                   # every scene, the default settings
kjk bench --preset low --label mine         # MSAA and shadows off
kjk bench --scenes cantina,harbinger --seconds 10
kjk bench --exe path/to/old/kjk.exe --label v0.10.0   # another build, run from here
kjk bench --scenes cantina --trace          # also keep each scene's trace.json
kjk bench --scenes ebon_hawk,peragus_hangar,dark_fight --preset shadows-hard --gpu
kjk bench --scenes ebon_hawk --preset enhanced --gpu               # the Lighting setting's cost
kjk bench --scenes dark_fight --preset shadows-soft --gpu --headless --size 3840x2160
kjk compare-pictures first.png second.png --out difference.png
```

Each scene (`bench::SCENES`: a stage or a chain save, copied to
`kjk-artifacts/bench/saves`, and a script) opens in a 1920x1080 window
with v-sync off, movies and sound off, its settings a preset over the
defaults. After the warm-up it dumps every few seconds; the dumps' vitals
give the frame times (mean, p50, p95, p99), the CPU of the main app's
schedules and of the render schedule per frame (the render graph's share
apart), the views and the main passes' draws, and the frames counted
between the first and last dump give the mean (so an older `kjk` that
dumps no CPU is measured alike). A table, a line of JSON per scene in
`kjk-artifacts/bench/LABEL/results.jsonl`, and each scene's last frame
beside it; the run folders are deleted. A frame takes about the longer of
the two threads plus the extract (which runs on the main thread while the
render thread waits).

The results count the draw calls of the main opaque pass
(`opaque_draws`), of its alpha-masked pass (`mask_draws`), of the depth
prepass (`prepass_draws`) and of the see-through items
(`transparent_draws`). Since 2026-11-18 a multi-drawn batch set counts as
one draw in each of them. Before that, `opaque_draws` left those batch sets
out, so it can read higher than in older results. Each scene's
`depth_prepass` gives the share of the measured frames at each coverage of
the depth prepass (none or full) and the number of changes. It also gives
the GPU load check's mean GPU time and render frame time over the run,
when the GPU was timed (`docs/PREPASSES.md`).

Two more scenes, Citadel Station (`telos`) and Kashyyyk's Great Walkway
(`kashyyyk`), run only when named (`--scenes telos,kashyyyk`): a
profile-guided build is trained on the others (docs/RELEASE.md), and these
check that its gain holds beyond them. The lighting plan's two scenes
(`docs/LIGHTING-PLAN.md`) also run only when named. `ebon_hawk` is TSL's
Ebon Hawk (003ebo), loaded from the chain save `tsl-14`. `dark_fight` is a
fight with eight foes in Leviathan's dark hall (`arena@lev_m40ac`). The
plan measures them together with `peragus_hangar`.

Six crowd scenes also run only when named. They put the most characters
in view at once, to measure what posing them costs. Each scene holds the
camera where it shows the most of them.

- `crowd_brawl` is the Jekk'Jekk Tarr cantina on Nar Shaddaa. It adds 40
  foes, and about 120 characters stand within 150 m of the camera.
- `refugee_brawl` is Nar Shaddaa's Refugee Quad. It adds 40 foes, and
  about 100 characters stand within 150 m.
- `anchorhead_brawl` is Anchorhead on Tatooine. It adds 40 foes, and about
  70 characters stand within 150 m.
- `proving_grounds` is the Trayus Proving Grounds on Malachor, with its 59
  foes.
- `trayus_academy` is the Trayus Academy on Malachor, with its 70 Sith.
- `upper_cantina` is Taris's Upper City Cantina, with 41 characters. It is
  the only crowd at peace.

The first five are fights, and in each of them the player is made
immortal so that the fight lasts the whole measurement.

The five fights play the same fight in every run. In the three fights
with 40 added foes, the bench holds the world at tick 400 (`tick 400`),
makes the player immortal, calls in the 40 foes and places the camera,
then lets the world run on. Every order lands on tick 401. In the two
Malachor fights, the bench holds the world at tick 125 and makes the
player immortal, so the order lands on tick 126. It then holds the world
again while it places the camera. That is at tick 500 for
`trayus_academy` and at tick 1000 for `proving_grounds`. So every run
simulates the same ticks with the same inputs, and two builds with the
same sim hash (`bumps/SIM_HASH`) are measured on the same fight. A `kjk`
older than the `tick` command cannot run these five scenes. The dumps are still taken at moments of
wall time, so a slow frame can move a measuring window by a few ticks.
Each scene's line in the results file gives `ticks`, the sim's tick at
the first dump and at the last. Two builds that kept up with the clock show nearly
the same ticks. A build whose frames took longer than 64 ms falls behind
the clock and shows fewer ticks, and its fight is then not the same.

```bash
kjk bench --scenes crowd_brawl,refugee_brawl,anchorhead_brawl,trayus_academy,proving_grounds,upper_cantina
```

The scene `robe_acrobatics` also runs only when named. It puts many robes
under hard moves, to measure what moving loose parts costs
(https://github.com/kjk-engine/roadmap/issues/5). It is the Trayus Academy
on Malachor with its 70 Sith. The bench holds the world at tick 125, makes
the player immortal and calls in 40 robed Sith, so 44 of the 110
characters have robe bones. The player wears a robe (`pmbim`) and plays
the same round of moves five times: a run, a forward flip, a cartwheel, a
back flip, a run into a roll and two turns on the spot. The camera
follows the player from the side.

```bash
kjk bench --headless --scenes robe_acrobatics
```

The scene `robe_solo` is the same scene with 4 robed Sith called in, in
place of 40. That is about as many robes as a player alone meets at once.
It also runs only when named.

```bash
kjk bench --headless --scenes robe_solo
```

The table's last two columns give the mean time per frame spent posing
the characters (`game::cast`) and how many were posed per frame. A `kjk`
whose dumps do not sum them shows `-`.

Each scene's line in the results file also has `dangly`, the danglymesh
sway (`game::dangly`). `sway_ms` is the sway's mean time per frame on the
main thread. `stepped` and `stepped_vertices` are the meshes it moved per
frame and the vertices those meshes hold. Only the meshes a camera saw in
the frame before are moved. `meshes` and `vertices` count every
danglymesh in the world at the last dump. A `kjk` from before 2026-11-19
does not time the sway, and its `dangly` is null.

Each scene's line also has `loose`, the robe and cape solver
(`game::loose_parts`). `on` says whether the solver ran, which
`KJK_LOOSE=off` turns off. `solve_ms` is the solver's mean time per frame,
from the bodies the cast posed to the bone turns written. `bodies`,
`points` and `substeps` are the bodies it solved per frame, their points
and the substeps it took for them, summed over the bodies. `resets` is
the bodies per frame whose points went back to their target pose. A `kjk`
without the solver has a null `loose`.

The scene `main_menu` is K1's main menu, started with no arguments. Malak
stands in smoke and mist there, which the menu draws into a 3D view of its
own (`game::gui_scene`). Its line in the table is followed by a line for
each such view: the particle quads drawn, the pixels they cover, the
view's own pixels, and the samples each pixel takes. A pixel covered by
ten quads counts ten times. These numbers do not depend on the GPU, so
they compare a fast machine's run with a slow one's. On 2026-11-13 the
menu drew about 640 quads, which covered each pixel of its view about 75
times over. The results file has them as `view_particles`.

On macOS, `--gpu` can lose the device at the start of a run (Metal cannot
make the timing queries' buffer). Run without it there.

There are twenty presets. `default` keeps the settings' defaults. `low`
turns MSAA and shadows off. `high` sets MSAA 4 and Shadows to High. The
other three set the shadows alone, over MSAA 4. `shadows-off` sets
Shadows to Off, `shadows-hard` sets it to Low, and `shadows-soft` sets it
to High. Shadows are cast by the characters' capsules. At Low and at
High the area's lamps and its sun cast them. A fight's lights cast them
too: from each character, the 3 that light it most at High, and the 1
that lights it most at Low, where each traces 3 merged capsules. At
Ultra every one of a fight's lights casts.
At High the characters nearest the camera and the placeables also
cast from shadow tiles, depth pictures drawn from their own meshes
(`game_render::shadow_tiles`). `KJK_SHADOW_TILES=off` turns the tiles off, so
one build measures High with and without them. When tiles are drawn, a
line under each scene gives their count, the meshes drawn into them, the
draw calls a frame, and the microseconds each step of the tile pass took:
`gather` on the main thread, `extract`, `prepare` and `draw` on the render
thread. The results file has them as `shadow_tiles`.
With `KJK_SKIN_ONCE=on` a compute pass places each character's skinned
vertices in the world once a frame, and the character's tiles draw them
(`game_render::skin_once`). Without it, the tile pass skins each mesh once for
each tile. The switch lets one build measure both. The compute pass's
work is inside `prepare` and `draw`. The results file's
`shadow_tiles.skin_once` gives the meshes it places and their vertices.
`shadows-ultra` sets Shadows to Ultra over TAA, and `shadows-high-taa`
sets Shadows to High over TAA, so the two can be compared. At Ultra each
light's shadow is one ray toward the light. The ray is traced against
acceleration structures of the casting characters, the placeables and the
doors (`game_render::ray_structures`). A fight's light is also traced against the
rooms' structures, which are built once as an area loads, so a wall or a
closed door stops it. No tile is drawn, and the skin-once pass
places every casting character for the structures. Ultra needs a card
with ray queries, and TAA or DLSS. TAA at the window's size and kjk's own
upscaler both count as TAA. Under MSAA, or on a card without ray
queries, Ultra draws as High does. The GPU span `ray_structures` times
all the builds of a frame together. The rooms' structures are built over
several frames as an area loads. One structure holds at most 1,024 room
meshes, or fewer when the graphics card allows fewer.
A dump's `ray_structures` fact gives the counts, and whether the structures
are traced. `room_builds` counts how often the structures of an area's
rooms were built anew. `instances` counts the top-level structure's instances. wgpu
walks every one of them at the frame's submit, once for each time the
frame sets an Odyssey material. This count is what makes Ultra cost time
on the CPU.
`dependencies` counts the bottom-level structures those instances use,
each once. The rooms' meshes are geometries of a few merged structures
(`room_structures`, `room_geometries`, `room_triangles`). The placeables'
meshes that stand still are geometries of merged structures too
(`prop_structures`, `prop_geometries`), and so are the doors'
(`door_structures`, `door_geometries`). `room_builds`, `prop_builds` and
`door_builds` count how many times each kind of merged structure was built
since the run started. In a scene where nothing moves they stay the same.
`room_moving` counts the room meshes that an area's animation keeps
moving. They are left out of the rooms' structures. `room_lists` counts
how many times the list of room meshes was made since the run started.
`props_apart` and `doors_apart` count the placeables' and doors' meshes
that moved or appeared in the last 30 frames, which have instances of
their own. `rigid_meshes` counts the characters' weapons and helmets, which
have instances of their own too. `KJK_RAYS=on`
makes a run use Ultra whatever the settings say. `KJK_RAYS=off` makes the
render device without ray queries, so a run acts as a card that has none.
`classic` and `enhanced` set the options' Lighting alone, over MSAA 4 and
Shadows at High. `KJK_AA=taa` in front of the command runs either under
TAA. `effects-high` and `effects-low` set the options' Effects Quality
alone, over MSAA 4 and Shadows at High. Each view's particle line then
also names the Effects Quality and the pixels the particles are drawn
over at it. At Low that is a quarter of the pixels they cover, since the
particles are drawn at half the width and half the height.
`ao-off` and `ao-on` set the options' Ambient Occlusion alone, over TAA,
Enhanced lighting and Shadows at High, since the option needs TAA and
Enhanced lighting. With `--gpu`, a line under each scene gives the GPU time
of the pass (`ambient_occlusion`, its three compute passes together) and
of the depth prepass (`early prepass`), which also writes the normals while
the option is on. A dump's `ambient_occlusion` fact says whether the scene
camera has the pass (`on`), why not (`why_not`: `off`, `classic`, `msaa`
or `unsupported`), how many frames it ran in since the run began
(`frames_run`), the size of the frame it last ran over (`size`, the
smaller frame under an upscaler), its samples a pixel (`samples`), and the
two shares set by `KJK_AO_LIGHTMAP` and `KJK_AO_CONTACT`.
Six presets set the anti-aliasing alone. `taa` sets TAA at the
window's size. `taa-quality`, `taa-balanced`, `taa-performance` and
`taa-ultra-performance` set kjk's own upscaler at two thirds, 58%, a half
and a third of the window's side. `dlss-performance` sets DLSS at a half
of the side, and falls back to `taa-performance` on a card or a build
without DLSS. Under a temporal choice, a line under each scene gives the
GPU time of the upscaler's resolve (`taa_upscale`) and of the sharpening
(`sharpen`). `taa-sharpen-off` is `taa` with the options' Sharpening off,
to compare with `taa`, where it is at Medium.

`space-potato`, `space-standard` and `space-high` compare the game with the
drawing targets in space (`docs/VEHICLES.md`, "Drawing targets in space"). Each
has the settings and the picture size of such a computer. They set
`KJK_STREAM_TIER` and time the graphics card. Without `--scenes` they run
`space_fleet` and `space_fleet_outside`. The bench then prints for each number
whether it is within the target, and it ends with an error when one is not.

```bash
kjk bench --preset space-standard --label space
```

`kjk space-pictures` films three scenes in space without a window and compares the
frames of each film. `docs/EXPERIMENTS.md` describes them as E12, E13 and E14.
`--only origin`, `--only cabin` and `--only depth` run one of them, `--look taa`
runs only the films with TAA, and `--keep` keeps the films. The pictures that show
the most are in `kjk-artifacts/space-pictures`. A film takes 1.5 MB for each frame
on the disk while it is measured.

`kjk doorway-pictures` takes pictures of doorways through which the player sees
another cell, without a window. Each picture is taken without the doorway, with
the door open and with the door shut. The verb fails when a pixel changes that is
outside of the opening. `--only ships` shows two docked ships from one of them,
`--only back` shows them from the other one, and `--only area` shows an area of
KOTOR 2 from a ship. The pictures are in `kjk-artifacts/doorway-pictures`. A build
with the feature `probes` can also put a doorway into any stage by hand. The
variable `KJK_DOORWAY` names the two places, and the comment of
`crates/game_render/src/doorway_view/by_hand.rs` describes its form.

`kjk server-trial` starts a `kjk-server` and plays the game on it with two players,
without a window. The players fly, land, dock and walk through a door to another area,
and they join again after the server has started again. It takes about 16 minutes on
a PC with 4 processor cores.
`docs/SERVER.md` describes it in "A trial with the whole game".

`kjk compare-pictures` tells how far two pictures of one size differ. It
prints the largest and the mean difference of a colour channel, in steps
of 255, and how many pixels differ by more than 2 steps. `--out` writes a
grey picture of the differences, 16 times as bright.

Two runs of one build never draw quite the same picture. Characters
breathe, console lights blink and dust blows. `--still third.png` takes a
second picture made the same way as the first. Only the pixels that are
exactly the same in those two are then compared. `--up-to 229` compares only the
colour channels that are at most 229 of 255 in the first picture. That is
the roll-off's knee (`game::rolloff`), below which Enhanced lighting
leaves a value alone.

The pictures for such a check come from headless runs, which draw the
same frames each time. A bench's picture does not, because its window
runs as fast as it can. This takes one picture of the cantina at frame
240, under the settings file named in `KJK_SETTINGS`:

```bash
kjk play --stage tar_m03ae --headless --cmds 'wait world; wait 240f; screenshot still; quit'
```

The Dune Sea's dust moves over the whole frame, so almost every pixel
changes between two runs there.

`--size 3840x2160` sets the frame's size in place of 1920x1080.
`--headless` runs each scene with no window. A headless run is paced at
60 frames a second, so its frame times say little, but `--gpu`'s pass
times hold. A card too fast to show a GPU cost at 1920x1080 shows it this
way.

`--gpu` times the render passes on the GPU. It sets `KJK_GPU_TIMES=1`,
which any run can set. Bevy's render diagnostics then time its main
passes, and count their fragment shader invocations where the adapter
counts them. kjk's own passes over the frame are timed too, as `roll_off`,
`video_effect` and `ui_composite`. A `shadows` span also times Bevy's
shadow-map systems. No
light draws a shadow map since the capsule shadows, so the span is about
0 ms on builds that have them. Each
pass's milliseconds are summed over every camera and light view of a
frame. A dump's `vitals.gpu` has them per pass (`ms` and `fragments`),
and their total (`spans_ms`). The table shows them on a line under each
scene. The results file has them as `gpu_ms`, `gpu_fragments` and
`gpu_spans_ms`. The timestamp queries cost a little. So a comparison of
two builds runs both with `--gpu` or both without it. An older build
has no GPU timings at all.

Three switches change how kjk runs, to measure against.

`KJK_EXEC` names the schedules that run on one thread. By default these
are `allmain,render,graph`. `main` names the main app's `First`,
`PreUpdate`, `Update`, `PostUpdate` and `Last`. `allmain` names every
schedule of the main app's frame: `main`'s five, the fixed-step
schedules, `StateTransition`, `SpawnScene` and the others. The startup
schedules are never run on one thread. `main,render,graph` was the default
before December 2026. With `none`, Bevy's multithreaded executor runs
every schedule. On macOS, a run with a window keeps `render`
multithreaded, because its surface is made on the main thread.

`KJK_PERF=1` keeps Bevy's spans. They cost about a quarter of the frame
rate.

`KJK_EXTRACT_GATES=off` runs every one of Bevy's extract systems on every
frame. By default, kjk skips an extract system on the frames where it has
nothing to copy. In a fight, about half of them are skipped.

## The rooms' own light: `kjk room-lights`

```bash
kjk room-lights                          # K1 and TSL, into target/room-lights
kjk room-lights tsl --out somewhere/else
```

This survey opens no window. It reads every area's rooms, doors,
placeables and creatures, and the rooms' lightmaps. It writes
`room-lights.json` with every lamp, every glowing mesh, every room and
every lightmapped room mesh. It writes `room-lights.txt` with the tables
of step 7a and 7d of `LIGHTING-PLAN.md`. A run over both games takes
about half a minute.

## Lights fitted to the lightmap: `kjk room-light-fit`

```bash
kjk room-light-fit tar_m03ae               # into target/room-lights/fit
kjk room-light-fit 003ebo --game tsl
kjk room-light-fit lev_m40ac --every-glow  # every glowing mesh is a panel
```

This trial tool opens no window and works on one module. It searches
K1 and then TSL for the module unless `--game` names one. It takes the
area's lamps and glowing panels as lights at fixed places. It then solves
for the strengths that best match BioWare's lightmaps, as step 7c of
`LIGHTING-PLAN.md` describes. For each area it writes four files. The
`.txt` file holds the tables. The `.json` file holds every candidate light
with its fitted strength. The `-lightmaps.png` picture shows every
lightmap beside the fitted light and their difference. The `-top.png`
picture shows the floors from above in the same three panels. A run takes
from 10 seconds to about a minute.

## The whole-game sweep

```bash
kjk sweep                       # K1 and TSL, every module
kjk sweep tsl --only 1          # one game, the modules starting so
kjk sweep k1 --skip render,audit --seconds 20 --jobs 6
```

Every module is built (`ModuleIr`), its scripts stepped headless for
`--seconds` (`kjk script sweep`: gaps, faults, and the scripts the game
names but does not have, which run nothing as in the original), a
640×360 frame rendered from its entry as a `kjk tour` `entry` stop (a child `kjk module` run that
also dumps the scene's facts: missing models, textures and clips, refused
creatures, room walkmeshes that do not read; rooms the game gives no
walkable face, a sky or a backdrop, are listed as seen only and are not a
fault), and its containment audit run as `kjk
collision audit` does by default. `--jobs` modules are built, rendered
and audited at once while the scripts step. The run folder holds:

- `index.html`: tallies per game, then every module worst first with its
  frame, its audit map and what is wrong, filterable by game and area,
  then the bug lists as tables. The score orders it: a module that does
  not build 1000, whose scripts do not install 500, a failed render or
  audit 300 and 200, script faults 100 and up, a near-black frame 80,
  escapes on foot 50 and up and by jump 20 and up, missing assets, then
  one per script gap reached and per script named but missing. A game whose install is missing is left
  out with a warning; the others are still swept.
- `bugs.md`: the same lists in Markdown, for handing out: refusals and
  failed stages, script faults by message, script gaps by modules reaching
  them per game, scripts named but missing, containment escapes, the
  slowest audits, missing assets; each missing texture with what is drawn
  in its place (no lightmap, the lightmap alone, nothing, no env map, or
  the body model's own textures: `viewer::stand_in`). On the Steam installs
  every texture listed is one the game does not ship in any archive: TSL
  models naming K1 textures, lightmap names from before the lightmaps were
  packed, body textures `appearance.2da` names.
- `sheet-k1.png`, `sheet-tsl.png`: every frame of a game, worst first.
- `shots/`, `audits/`, `logs/` (each render's output), and `facts.json`.

## Playing a module through: `kjk playthrough`

The working method (walkthrough, nav checks, routes, reading blockers): `PLAYTESTS.md`.

```bash
kjk playthrough k1 end_m01aa 'talk; use end_locker01; to end_door01'
kjk playthrough k1 end_m01aa route.txt --arrive end_wp_flame01 --follow end_trask
kjk playthrough k1 end_m01aa data/routes/k1/endar_spire.route \
  --god --skill security=2     # the Endar Spire, the bunks to Taris
kjk playthrough k1 @taris_start data/routes/k1/taris_upper_city.route --god
```

`--god` keeps the player above 0 HP (the sheet's immortal flag, which a
script's `SetMinOneHP` leaves alone): a walk that tests what the scripts and the world do, not
the fights' balance. `--mighty` makes the player's blows count ten times
over, in KOTOR 2 each with the greatest chance to hit (fights end quickly; a test aid as `--god` is). The player clicks
past every conversation line that plays out on its own, as a player
skips dialogue (`Pick::Skip`); `--listen` hears every line out.
`--stale` starts from a checkpoint made with other level data than this
build's: its module takes this build's data and the modules it left are
met anew — a dev aid to go on at the chain's top while the chain is
remade, not the run the chain would make. `--coop` plays the route in a
2-seat simulated-network co-op session (`--coop-netem SPEC`, default
`delay=50ms,jitter=5ms,loss=2%,burst=3`), with Seat 0 (host) and Seat 1
(guest) taking turns across goals. `--skill NAME=RANK`,
`--class`, `--global NAME=N`, `--run SCRIPT` and `--follow TAG` as
`kjk play`'s.

No window: the authority stepped as fast as it goes, a player driven goal
by goal (`launcher::playthrough` lists the goals: `talk`, `pick`, `say`, `party`, `travel`, `to`,
`at`, `use`, `exit`, `fight`, `race` and `turrets` (a minigame played to
its end, `MINIGAMES.md`; `turrets hold` without firing), `pazaak`, `equip` (`equip TEMPLATE`: that item; `equip saber`: the strongest lightsaber the party has),
`put`, `save NAME` (a checkpoint; `@NAME` for the module starts from it), `unlock` (Security, with a spike
the party carries if named), `bash` (struck with what is in hand until its lock breaks), `disarm X,Y`
(the mine the party sees nearest there, Demolitions, from where the player stands; `recover X,Y`
the same, keeping its kit), `shoot X,Y` (the mine the party sees nearest there shot with a blaster
from where the player stands, until no mine the party sees is left within 3 m), `cast ROW`
(that power cast on the player from its power list until its effect lasts), `heal ROW`
(that healing power cast on the player until its vitality is full), `item TEMPLATE`
(one of that item the party carries used on the player, once, as the inventory's Use Item button does:
Manaan's sonic emitter), `use item:TEMPLATE` (what
holds that item: remains searched, their creature fallen in a route before, or a foe fought), `leader`, `solo`, `return` (the map's return to the Ebon Hawk or back, blocked where the page refuses it), `levelup`, `sell`, `credits`, `wait`, `until`,
`module`, `if` and `while` blocks closed by `end`; and, for what a route stands in for, `global`,
`gold`, `skill NAME=RANK` and `goto MODULE [TAG]`, the module's entry
without a tag). Walks go over the
navigation mesh (`sim::walk`), pressing use on the way; offers are
answered once their line has played (`pick`'s choices, else the first); a
container used is emptied; a party selection screen a script shows is
closed keeping whom it forces in; a door that leads out installs its module and
the route goes on there (an exit the party may not take in a fight, or whose way a door
stayed shut on with foes near, has its foes fought first, as `fight 25`,
as a player must). A level the party's XP allows is taken as a goal
starts, as a player would, in the class taken last (`levelup` names
another); a `use` of a foe still standing attacks it, and a target is
found by its tag or its template. A goal not met within `--goal-seconds` of play is
**BLOCKED**: the line says where the player stood, the conversation that
holds it and every script queue at work (a move's target, its route,
the mind walking it), how far the target is, whether a way leads there
and the doors and placeables on the straight way (locks, DCs); the run
ends there (with `--keep-going` it goes on with the next goal), and exits
1. `save` goals write to `kjk-artifacts/checkpoints/GAME` (`--save-to
DIR`: there). The run folder has `facts.json`
(each goal with its play time and its wall time, `wall_ms`; the
scripts' faults, gaps, missing scripts, the globals),
`transcript.txt`, `trace.txt` (the scripts' first lines) and
`inputs.kjkr` (a recording; `kjk play --replay` draws one made off a
module, not yet one made in a module).

## Playing the routes through: `kjk chain`

```bash
kjk chain k1                                 # every route of data/routes/k1
kjk chain k1 manaan                          # Manaan and every route after it
kjk chain k1 manaan tatooine --alone --jobs 2  # just these two, from their kept checkpoints
kjk chain k1 --quick                         # every route alone, at once
kjk chain k1 --coop                          # every route in 2-seat co-op over simulated network conditions
kjk chain k1 --dry-run                       # each route's command and cached outcome
```

A game's routes as the chain they make (`PLAYTESTS.md`): each route a
`kjk playthrough` with the game's chain flags (`data/routes/GAME/
chain.flags`, k1's `--mighty --skill security=2`; `--bare` leaves them
out), its header line's start and flags, and `--mighty`, each `--skill`,
`--keep-going` and `--goal-seconds` when given here, each flag once. A
route starts as soon as the route before it (the one whose `save` makes
its checkpoint) has saved it in this run (one saved in a `while`, or
twice, once that route has ended); one not saved skips it and the routes
after it. The chain stops at its first block: no route starts after one
(`--keep-going` plays on). Routes named start from the checkpoints kept
(`kjk-artifacts/checkpoints/GAME`) as they stood when the run began;
`--alone` (`--quick`) starts every route chosen so, none waiting on
another. Up to `--jobs` play at once (half the cores by default).

The run folder holds a copy of the binary every route runs (let go at
the end), the routes as they were, `starts/` (the kept checkpoints it
started from) and `checkpoints/` (what its routes saved, `--save-to`).
After the run, the checkpoints `data/routes/GAME/saves.list` names are
written as saves `k1-01`, `k1-02`, … for the window's Load screen and
`kjk --load k1-03` (the main checkout always; a worktree with `--saves`;
`PLAYTESTS.md`).
The checkpoints of a route met replace the kept ones; a blocked route's
stay in the run folder. A route met or blocked is cached
(`kjk-artifacts/chain-cache/GAME`, the last three binaries') under a
hash of the binary, the game data's fingerprint, its start checkpoint's
bytes, its route and its arguments; an identical rerun is taken from
there, its checkpoints and log with it (`--no-cache`: every route
played). `--coop` (with optional `--coop-netem`, default
`delay=50ms,jitter=5ms,loss=2%,burst=3`) runs each route in a 2-seat
co-op session with isolated checkpoints (`kjk-artifacts/checkpoints/GAME-coop/`)
and cache (`kjk-artifacts/chain-cache/GAME-coop/`), printing a `coop:`
audit summary (`wrong`, `save copies`, goal and switch counts). Each
route's line gives how it ended (`met`, `BLOCKED`,
`FAILED`, `skipped`), its wall time, `(cached)` when taken from the
cache, and its summary; the run folder has each route's log and
`facts.json` (each route's command). Exit 0 when every route met all its
goals.

## Headless

`--headless` runs with no window and no windowing system: the camera renders
into a 1280×720 image (`--size 1600x1200` for another), and `screenshot`
reads that image back. Use it for
CI, agents and, later, the dedicated host.
