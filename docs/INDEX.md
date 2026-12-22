# `docs/`: the one-page map

One file per area: what lives where, the rules it keeps, and the `kjk`
commands that run and check it. Each opens with what a newcomer needs; keep
that part short, since nobody opens a long file twice. New here: the
repository's `README.md`, then `CONTRIBUTING.md`, then the file for the
area you touch.

| file | about | when to read |
|---|---|---|
| [`BUILD.md`](BUILD.md) | toolchain pin, Windows MSVC requirement, first build, running `kjk`; the crates of the programs (`game`, the rendering hub `game_render`, the libraries `kjk` and `kjk_studio`, the programs `launcher` and `studio`) and the rendering systems in crates of their own (`game_grass`, `game_effects`) | before your first build |
| [`SYSTEM-CRATES.md`](SYSTEM-CRATES.md) | how a rendering system lives in a crate of its own: the crate, its one registration (`SystemCrate`) field by field with the grass as the example, and what a system crate must not do | before you move a rendering system out of the rendering hub |
| [`RELEASE.md`](RELEASE.md) | the player's build (`cargo xtask dist`), its packages, the first-run setup, where a player's files go | before making a release, or touching the setup |
| [`BUG-REPORTS.md`](BUG-REPORTS.md) | F12's bug report zip (what it holds, where it goes) and `kjk report show` / `replay` | before opening a player's report, or touching what a report holds |
| [`RULEBOOK.md`](RULEBOOK.md) | every number the game's rules use and what it does, generated from `data/rules/*.toml` (`data/rules/README.md`); `kjk rules` adds the game data's | any number a rule plays by: change it there, never in code |
| [`COMBAT.md`](COMBAT.md) | characters, sheets, factions, bodies, the combat systems of a step, the damage pipeline; `kjk combat` | touching fighting, sheets or the damage numbers |
| [`FALLING.md`](FALLING.md) | party members downed at 0 HP, getting up when the fight ends, reviving by holding use, the whole party down as the loss and its box; `kjk sim probes --only falls` | touching deaths, revives or what losing does |
| [`COLLISION.md`](COLLISION.md) | the level's collision: `Level`, traces, capsules, door states, how KOTOR areas become brushes, clip-brush files, the containment audit; `kjk collision` | touching collision, movement's traces, or a module's clip file |
| [`NAV.md`](NAV.md) | the navigation mesh baked from walkmeshes, routes, doors on the way, `sim::walk::Walker`; `kjk collision nav`, `kjk collision walk` | touching routes, walkers or AI movement |
| [`TRACE-SPEC.md`](TRACE-SPEC.md) | the brush clip every world shares, and how `BoxWorld`/`BrushWorld` combine brushes (the brush clip's own rules removed, pending a clean-room rewrite) | changing `collision::brush::clip` or a list world's trace |
| [`FORMATS.md`](FORMATS.md) | GFF, 2DA, TLK, SSF readers and writers; `kjk formats`, `kjk show`; what write-back results mean | a data file reads wrong, or a new format lands |
| [`FX-SPEC.md`](FX-SPEC.md) | saber ignition and lightning (`asset_ja::blade_lengths`, `fx::bolt`); the detailed spec removed, pending a clean-room rewrite | changing how a blade lights or a bolt is drawn |
| [`FX-PRIMITIVES.md`](FX-PRIMITIVES.md) | JA's effect primitives in our words: spawning on spheres and cylinders, particles, oriented particles, tails, cylinders, decals, runners, sounds, physics | changing how an `.efx` primitive spawns or draws |
| [`G2-SPEC.md`](G2-SPEC.md) | Ghoul2 playback: the ranges, picking up the other part's frame, the blend's start pose (`asset_ja::g2`); which frames a bone shows removed, pending a clean-room rewrite | changing frame timing, loops or blends |
| [`LIFECYCLE.md`](LIFECYCLE.md) | module installs: plan, commit, announcement; GIT objects as sim entities; doors, triggers, transitions, the loading screen; `kjk lifecycle` | touching module loading, transitions, doors, or what a client needs to join a module |
| [`PARTY.md`](PARTY.md) | the party as one: in combat, the break, the ready check; `kjk sim probes` | touching pause, area exits or what "in combat" means |
| [`LOOK-SPEC.md`](LOOK-SPEC.md) | the look (`asset_ja::angles`) and how the sim runs it; the detailed spec removed, pending a clean-room rewrite | changing how legs, spine or head turn |
| [`MOVEMENT.md`](MOVEMENT.md) | JA's player movement in the sim (units, what is in, trig), the view and third-person camera, `kjk move`, `kjk play` | touching movement, the camera, or a level's walkability |
| [`MOVEMENT-SPEC.md`](MOVEMENT-SPEC.md) | the slide and step moves; the detailed spec removed, pending a clean-room rewrite | changing `sim::motion::slide` |
| [`GROUND-SPEC.md`](GROUND-SPEC.md) | the ground trace, landings, standing up; the detailed spec removed, pending a clean-room rewrite | changing `move_body`'s ground, landing or crouch code |
| [`NET.md`](NET.md) | the network: layers, frames and messages, rates and rules, measured bandwidth and prediction cost; `kjk net` | touching the network, sessions, prediction or installs over a link |
| [`COOP.md`](COOP.md) | co-op over the network: seats and the bodies guests drive, joining a module planned for more players, holds, save copies, reloads, idle commands; the co-op duos | touching seats, guests' bodies, or what a hold, save or reload sends |
| [`RAGDOLLS.md`](RAGDOLLS.md) | deaths as active ragdolls: humanoids by plan, beasts and droids fitted from their mesh (flesh, metal), joints, the death animation's hold and tiring muscles, the level's faces, sleeping; saber kills cutting parts off (meshes parted and seared); `kjk play --aim` | touching how bodies die, fall and are cut |
| [`PLAYTESTS.md`](PLAYTESTS.md) | playing modules end to end headless (`kjk playthrough`): walkthrough first, nav checks, routes of tags, god mode, segments, reading BLOCKED, fixing as engine rules | before a playtest run of an area |
| [`LIGHTING-PLAN.md`](LIGHTING-PLAN.md) | the plan for fight lights and shadows: decisions, steps 0 to 6, settings, risks, what step 0 measured | before touching lights, shadows, HDR or the upscaler |
| [`MAIN-SHADER.md`](MAIN-SHADER.md) | the main surface shader `odyssey.wesl` and its modules by topic, and what a new system does to add shader code | before touching the main shader or adding a system that draws on its surfaces |
| [`WEATHER-AND-FOG.md`](WEATHER-AND-FOG.md) | the look file keys that give an area its own fog, rain, puddles, steam, fog grid, sky haze and weather profile (`looks/<module>.toml` in a mod), and their switches for tests and benchmarks | before writing a look file's weather, or touching `weather_air`, `fog_grid`, `sky_haze` or the `rain*` modules |
| [`SKY.md`](SKY.md) | the sky file (`sky/<module>.toml` in a mod) that owns an area's suns, moons and soft light, the calculated sky and its controls, who reads the suns while the game runs, and the bake's record of its sky | before writing a sky file, or touching anything that reads a sun |
| [`TEXTURE-MAPS.md`](TEXTURE-MAPS.md) | the companion maps a texture pack gives a texture in the override folder (normal, roughness and metalness, glow, height), the look file in a mod (`looks/<module>.toml`) whose keys tune them per area, tuning one texture in its maps' TXI or a `[texture.<name>]` table, and the picture of an area's surroundings for missed reflections (`env/<module>.png`) | before making a texture pack, or touching `material_maps`, `look_file` or `surroundings` |
| [`PREPASSES.md`](PREPASSES.md) | the scene camera's depth, normal and motion prepasses: why the depth prepass exists, who reads which, how they are derived each frame from the features' needs, the GPU load check, `KJK_DEPTH_PREPASS` | before touching a prepass, anything that reads one, or the anti-aliasing |
| [`DLSS5-OPTISCALER.md`](DLSS5-OPTISCALER.md) | the linear HDR buffers kjk hands an upscaler, the experimental exposure and reactive-mask hook (`KJK_DLSS_EXPOSURE`, `KJK_DLSS_REACTIVE_MASK`), setting up OptiScaler on Windows, extra Vulkan extensions (`KJK_VULKAN_EXTRA_EXTS`) | before testing DLSS, OptiScaler or a newer NVIDIA runtime |
| [`FSR3-FRAME-GEN.md`](FSR3-FRAME-GEN.md) | AMD FSR 3.1 Frame Generation (`display.frame_gen`): architecture, HUD-less synchronous UI composition, paced dual-frame presentation, frame gating, and `KJK_FG*` diagnostics | before touching frame generation, swapchain presentation, or UI compositing |
| [`RUN.md`](RUN.md) | `--cmds` scripts and their commands, `--headless`, the run folder (log, manifest, trace) | before a scripted or headless run |
| [`EVENTS.md`](EVENTS.md) | objects' script events (spawn, heartbeat, triggers, doors, damage, death, user-defined) and action queues; `kjk script coverage` | touching what runs scripts or what `Action…` routines do |
| [`PAZAAK.md`](PAZAAK.md) | the card game: its rules from the game's data, the match in the sim, `PlayPazaak`, the three screens, the opponent | touching pazaak |
| [`MODS.md`](MODS.md) | for players: installing Force power and feat mods with HoloPatcher, what kjk reads of them, KOTOR 2's powers in a modded KOTOR 1, what does not work, co-op and saves | helping a player with a mod, or changing what kjk reads of one |
| [`modding-sdk/README.md`](modding-sdk/README.md) | the kjk Modding SDK overview: its four parts (documents, AI agent skills, `kjk mod`/`kjk profile` commands, and kjk Studio), precedence, and quickstart | starting any kjk mod or choosing the right SDK tool |
| [`modding-sdk/tier1-spec.md`](modding-sdk/tier1-spec.md) | Tier-1 modding specification: `mod.toml` (`engine_api` 0.1 to 0.4), capabilities, rules, records, powers, styles, text, and level/map/lighting/bake/JA folders | authoring or validating `mod.toml` and declarative mod files |
| [`modding-sdk/tier3-spec.md`](modding-sdk/tier3-spec.md) | Tier-3 WASM modding specification: `[wasm]`, `kjk mod build`, and co-op/replay verification | authoring a WASM mod |
| [`modding-sdk/studio/GUIDE.md`](modding-sdk/studio/GUIDE.md) | kjk Studio (`kjk-studio`): editing areas, new map recipes, lighting and bakes, quests, conversations, scripts, test play, and `.kjkmod` export | building or editing levels, maps, or lighting in kjk Studio |
| [`modding-sdk/studio/AGENT.md`](modding-sdk/studio/AGENT.md) | kjk Studio's agent link and `studio_core::bus::CommandBus`: `live.json`, `inbox.txt`, batching, path boundaries, and command reference | driving kjk Studio from an AI agent or automation script |
| [`modding-sdk/studio/IMPORT.md`](modding-sdk/studio/IMPORT.md) | importing legacy `kjk-editor` 0.20.x projects and loose-file exports with `kjk-studio import`, plus the importer removal policy | migrating a legacy 0.20.x editor project or export to kjk Studio |
| [`MINIGAMES.md`](MINIGAMES.md) | the swoop races and the Ebon Hawk's turret: the ARE's `MiniGame`, the course in the sim, the `SWMG_*` routines, the view, `race` and `turrets` | touching a minigame |
| [`MODEL-FX.md`](MODEL-FX.md) | models' own effects: clips keying meshes' alpha and self-illumination, MDL emitters and their particles (`model_fx`); rooms' `animloop` clips and emitters, placeables' clips by their look and emitters (`own_fx`: Tatooine's sand, Manaan's birds, the Star Forge's captives); scripts' visuals on characters and objects (`script_fx`) | touching emitters, particles, what rooms and placeables animate |
| [`GRASS-WEATHER.md`](GRASS-WEATHER.md) | the area's grass (placed and drawn as the executables do, the grass option), TSL's rain, snow, lightning and thunder, the fog, the clear colour and which rooms are drawn, and what stayed `[verify]`; the commands to see each (`kjk module tsl …`) | touching grass, weather, lightning, or the particle limit and emitter orientations |
| [`SCRIPTS.md`](SCRIPTS.md) | NWScript: the NCS bytecode, the routine catalog from `nwscript.nss`, the VM, the compiler; `kjk script`, `kjk script compile`, `kjk try-script` | touching scripts, the VM or the engine routines |
| [`DIALOGUE.md`](DIALOGUE.md) | conversations: DLG trees, the walk, its contract with the scripts; `kjk dialogue` | touching conversations or the routines they own |
| [`IMPORT.md`](IMPORT.md) | the engine's principles, the import step (installs into our own formats, once) and the store every worktree shares; `kjk store` | touching how game data is read, imported, cached or stored |
| [`WORLD-STATE.md`](WORLD-STATE.md) | items, inventories, equipment, gold, locks and Security, the party table, the journal, XP and levels as scripts drive them; `kjk script items`, `kjk script party`, `kjk script security`, `kjk script journal`, `kjk script xp`, `kjk script levels` | touching items, inventories or what scripts keep about the world |
| [`EDIT.md`](EDIT.md) | the save edit API (`crates/edit`) the save editor stands on: opening a save or refusing it by format, its characters, edits through kjk's own rules (items, equipment, feats, powers, stats, quests, globals), party changes queued as routine runs, the checks before a write | touching the save editor or a rule it calls from outside play |
| [`SIM.md`](SIM.md) | the sim funnel: `step`, snapshots, inputs, RNG, tick rate, saves, replay; the rules systems keep; the core crate `sim_core` and what belongs in it; `kjk sim` | touching game state, saves, replay or the tick rate |
| [`SKELETON.md`](SKELETON.md) | JA animation on KOTOR characters: the Ghoul2 player, retarget, grip, saber; `kjk rig`, its measures, how to check a change | touching animation, retargeting or sabers |
| [`SKELETON-SIM.md`](SKELETON-SIM.md) | the sim's skeleton: hand and blade bolts as JA's server finds them, bit-identical everywhere (`sim::skeleton`), every divergence; `kjk sim skeleton` | touching where blades are for hits, or the sim's poses |
| [`SOUND.md`](SOUND.md) | the view's sound: files, how a sound is placed (JA's rules), slots, the window's device and the headless capture, `record`, `clip` | touching what sounds or how it is heard |
| [`EQUIVALENCE.md`](EQUIVALENCE.md) | equivalence traces of a sim package through its public API, floats as bits: `kjk trace`, `kjk trace-diff`, the scenario files and test worlds, coverage of a trace run | proving a rewrite of a package behaves bit for bit as the old one |
| [`TESTS.md`](TESTS.md) | the approved tests (`crates/approved_tests`): what each checks, running them, re-pinning the sim hash and jolt ceilings | before changing what they measure, or when one fails |
| [`UI.md`](UI.md) | the game's screens: layouts, fonts, the paint and the stack, view-models, the HUD, actions and notices over the network; `kjk gui`, the `ui` console verbs | touching a screen, the menu, the HUD or what the UI sends |
| [`UI-GUIDELINES.md`](UI-GUIDELINES.md) | the principles that keep a screen feeling like KOTOR, the five sizes and three distances screens are checked at, and the numbered rules the lint and the reviews use | before changing how a screen looks or works |
| [`VFS.md`](VFS.md) | finding installs, archive formats, KOTOR and JA precedence, `ls`/`extract`/`check`, the fingerprint | a resource resolves to the wrong file, a game is not found |
| [`WASM.md`](WASM.md) | WASM mods: the value types' crate `mod_abi`, the host crate `wasm_host`, what a mod's module must be, the hook functions and their bytes, the reset before each call, fuel, faults, the compiled-module cache, the test guests and the three-system workflow | touching `mod_abi` or `wasm_host`, or writing a WASM mod |
| [`wasm-host-findings.md`](wasm-host-findings.md) | how much time WASM hooks add to the sim's step on this Mac and on the three CI runners, the answer to the 5% rule for moving first-party code into a guest, the `dist` comparison of Phase 2A, and the fuel limit for mods | changing the WASM host's limits, or asking whether a subsystem should run as a guest |

Living maps outside `docs/`:

| file | about |
|---|---|
| [`../README.md`](../README.md) | what the project is, its status, what you need, first commands, the crates |
| [`../CONTRIBUTING.md`](../CONTRIBUTING.md) | working in the repository: branches, the gate, pull requests, the sim hash, walkthroughs |
| [`../ROADMAP.md`](../ROADMAP.md) | goals, principles, decisions, where it stands and what is next |
| [`../QUIRKS.md`](../QUIRKS.md) | reference bugs we reproduce on purpose |
| [`../CONTEXT.md`](../CONTEXT.md) | the maintainer's workflow: journal, slices, reports |
| [`../AGENT.md`](../AGENT.md) | rules for agents working in the repo |
| [`../skills/kjk-studio/SKILL.md`](../skills/kjk-studio/SKILL.md) | instruction file for AI agents driving kjk Studio (`--headless`, agent link, `kjk mod`, `--profile`) |
