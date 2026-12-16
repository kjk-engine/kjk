# Rendering systems in crates of their own

This page is for a person who moves a rendering system out of the rendering
hub (`crates/game_render`) into a crate of its own. The grass
(`crates/game_grass`) was the first such crate, and it is the example
throughout. The effects (`crates/game_effects`) are the second.

## Why a system lives in a crate of its own

Rust compiles a crate as one unit, so an edit anywhere in a crate compiles
all of it. The game (`crates/game`, library `kjk_game`) holds what is not
rendering. The rendering hub (`crates/game_render`) sits above it and holds
the main material, the spawner, the scene's passes and the run of the game.
A rendering system in a crate of its own sits above both. Only the two
programs, `kjk` (`crates/launcher`) and `kjk-studio` (`crates/studio`),
depend on it. The game, the hub and the programs' libraries
(`crates/kjk` and `crates/kjk_studio`) do not. So an edit in the system
compiles the system and the two programs, and not the game, the hub or the
libraries. `cargo tree -e normal -p kjk`, `cargo tree -e normal -p
kjk_studio` and `cargo tree -e normal -p game_render` show no system crate.

## The crate

- **Its name.** The folder, the package and the library share one name,
  `game_<system>`: `crates/game_grass`, package `game_grass`, library
  `game_grass`. Leave out the `[lib]` section, so that the library takes the
  package's name. The hot-patching tool finds a library by its package's
  name, and the commit stamp finds a package by its folder's name.
- **Its dependencies.** It depends on `game`, on `game_render` when it uses
  the hub's items (the main material, the particles' lists, the warm-up's
  registrations), and on whatever else it needs. Nothing in the workspace
  depends on it but the two programs.
- **Its features.** It has a `probes` feature that turns on `game/probes`
  (and `game_render/probes` when it depends on the hub), and a
  `disk-shaders` feature that turns on `game/disk-shaders` (and
  `game_render/disk-shaders`). The
  programs turn on the system's feature with their own:
  `crates/launcher/Cargo.toml` lists `game_<system>/probes` under its
  `probes` feature, and both programs list `game_<system>/disk-shaders`
  under their `disk-shaders` feature.
- **The programs.** Each program hands its commit stamp and its systems to
  its library. Add the new system after the systems already there:
  `kjk::run(stamp, &[game_grass::SYSTEM, game_effects::SYSTEM])` in
  `crates/launcher/src/kjk.rs`, and the same list in
  `crates/studio/src/kjk_studio.rs`.

## The one registration: `SystemCrate`

A system crate exports one constant of the type
`kjk_game::systems::SystemCrate`, and that constant is the only way the
system reaches the game. The program hands it to its library, and the
library installs it before any area loads (`runtime::install`). The
systems and their area builders are installed in one step. A second
install with the same systems, by name, changes nothing, as in a test that
builds many apps in one process. A second install with other systems stops
the program, because a program's systems do not change while it runs. The
install also stops the program, naming the system, when a system's shader
file takes the name of the game's or of another system's, or when its
vertex attribute or area builder takes the name of another system's.

The rendering hub gives the game its shaders, its area builders, its
vertex attributes and its probe groups through the same type
(`game_render::runtime::HUB`). `runtime::install` puts it first in the
list. Its plugin adds nothing, because the hub adds its plugins itself
and loads each of its shaders where the plugin that needs it is built.
`systems::add` does not load a shader again that its system loaded
already. Here is the grass's constant, from
`crates/game_grass/src/lib.rs`:

```rust
pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "grass",
    plugin: |app| {
        app.add_plugins(GrassPlugin);
    },
    shaders: SHADERS,
    area_builders: &[],
    vertex_attributes: &[("sway", SWAY), ("base", BASE)],
    probes: PROBES,
};
```

Its fields:

- **`name`.** The system's name. The log names the system with it, and so
  does the message of any error at start-up.
- **`plugin`.** A function that adds the system to an app. The game calls
  it for every app it builds, after every plugin and resource of its own,
  and after it has loaded the system's shaders. So the plugin may rely on
  anything the game adds. The plugin adds the system's systems and materials. It is also
  where the system registers its warm-up stand-ins and its extract gates,
  which are resources of the app:
  - `warmup::register_stand_ins` gives the warm-up a maker of the
    material of a stand-in. The warm-up then compiles the system's
    pipelines before the first frame. The system marks its meshes with
    `warmup::WarmupMesh`, which names the kinds of the warm-up's pairs.
    The grass registers the kind `grass`, with one word, `0` or `1`, for
    its pipelines without and with the motion vectors.
  - `extract_gates::gate_material::<M>` gates the system's material in
    the extract schedule like the game's own, so that an area without the
    system's meshes pays nothing for it.
- **`shaders`.** The system's shaders. Each one is made by
  `kjk_game::system_shader!("<file>.wesl")`, which names `src/<file>.wesl`
  of the system's crate. A shader whose buffer reads must clamp their index
  with `min(` names those buffers too, as the game's table `CLAMPED` does
  for the game's shaders:
  `kjk_game::system_shader!("rain_fall.wesl", clamped = ["drops["])`. The
  grass has one shader, with no such buffer:

  ```rust
  pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
      &[kjk_game::system_shader!("grass.wesl")];
  ```

  The game loads each shader before it adds the plugin, under a handle
  fixed by the file's name. A material names its shader with that handle:
  `ShaderRef::Handle(SHADERS[0].handle())`. The shader is registered as
  `embedded://kjk/<file>`, as the game's own are, so it imports the game's
  modules (`kjk::tone`) the same way. Where its text comes from
  depends on the build:
  - **A players' build** (without the system's `disk-shaders`) builds the
    file into the program. It reads a file only from the folder that
    `KJK_SHADER_DIR` names, when that folder holds a file of the shader's
    name, and it keeps no path of the machine that built it. The crate
    fails to compile when the built-in text names a spare slot of the
    look-dev build (`kjk::lookdev`, `LOOKDEV_` or a look-dev binding), which
    a shipped shader may not name (`docs/MAIN-SHADER.md`).
  - **A development build** (`disk-shaders`, as `cargo kjk-dev` and `cargo
    studio-dev` make it) does not build the file in, so an edit to it
    compiles nothing and does not mark the commit stamp `-dirty`. It reads
    the file from the folder that `KJK_SHADER_DIR` names when that variable
    is set and the folder holds the file, and otherwise from the system's
    own `src` folder. It compiles the shader again when that file changes,
    as it does for the game's shaders.

  `kjk sim probes` checks the shaders in its group "system shaders": every
  read of a buffer the shader names in `clamped` clamps its index, no
  loop's count is read from a buffer without a clamp, no shader names a
  spare slot of the look-dev build, and every shader file in the system's
  folder is a WESL file that the system lists.
- **`area_builders`.** What the system makes from an area while the area
  loads, off the main thread. Each `area_builds::AreaBuilder` has a name, a
  function, and `after`, the names of the builders whose results it reads.
  The function gets the area as loaded and returns a value, which the load
  keeps by its type in `LoadedScene::builds`. A system reads it there with
  `scene.builds.get::<T>()`. The game's own builders are `"rain map"`,
  `"rain runoff"` (after `"rain map"`), `"fitted lights"` and `"fog beams"`
  (after `"fitted lights"`). A system's builder may name those, or another
  system's. The grass builds nothing while an area loads, so its list is
  empty. At start-up, the game orders every builder after the ones it
  names. It stops the program, naming the system and the builder, when a
  builder names one that nobody has, when two builders share a name, or
  when builders wait on each other in a cycle. The group "area builders"
  of `kjk sim probes` checks that order.
- **`vertex_attributes`.** The vertex attributes of the system's own
  meshes, each with a short name. The warm-up remembers the layout of every
  mesh it saw by these names, and makes a stand-in mesh with the same
  layout at the next start. The grass's meshes have two attributes of
  their own, `("sway", SWAY)` and `("base", BASE)`.
- **`probes`.** The system's probe groups, each a name and a function that
  returns its checks. `kjk sim probes` runs them after the game's. They
  exist only with the system's `probes` feature, so the constant has two
  versions:

  ```rust
  #[cfg(feature = "probes")]
  const PROBES: &[kjk_game::systems::ProbeGroup] = &[("grass culling", culling_probes)];
  #[cfg(not(feature = "probes"))]
  const PROBES: &[kjk_game::systems::ProbeGroup] = &[];
  ```

## A mesh that belongs to a room

A mesh that the system draws as part of a room, such as a patch of grass,
carries the game's component `scene::RoomPart(room)`, with the room's index
in `LoadedScene::rooms`. The room culling then counts it with the rooms,
not as an object. The grass puts `RoomPart(room)` on every patch, beside its
own marker `GrassOf(room)`.

## Ordering against the game

The system orders its systems against sets that the game or the hub
declares, never against a function of either. The sets so far are `scene::SceneSpawn` and
`scene::RoomsCulled`, `pipelines::WarmupStart`, the hub's `weather::FlashLit`,
`scene_view::AssetsCounted`, `passes::SsrPass`,
`passes::VolumetricsPass` and `settings::AreaFollowed`. The grass spawns its
patches after `SceneSpawn` and before `WarmupStart`, so that the warm-up
sees its meshes. A system that needs another point in the frame asks for a
new set in the game.

## What a system crate must not do

- It must not register itself anywhere but its `SystemCrate`. It does not
  call `area_builds`, load its shaders by hand, add its plugin to an app,
  or ask a program to call anything of its own.
- It must not name the game's internals to reach its result. When the
  system needs something of the game that is not public, it asks for a
  hook, a set or a public item, and says why. Each such item is listed in
  the pull request that adds it. When the game names an item of the
  system, the system is not yet ready to leave the game.
- It must not change what the game draws or does when the program leaves
  the system out. The game runs without any system installed, in the
  approved tests and in tools.
- It must not build a shader into the program by itself
  (`include_str!` of a `.wesl` or `.wgsl` file). `cargo xtask
  publish-check` refuses that in the game and in every `crates/game_*`
  crate. A shader goes through `system_shader!`.
- It must not name its shaders with `system_shader!(checked_by_build_script
  ..)`. That form is the rendering hub's alone. It leaves the check of spare
  slots to the hub's build script, which scans the hub's shaders with the
  main shader's own exceptions (`main_shader::spare_slots_in`), because the
  main shader declares the look-dev bindings itself. The form does not
  compile in a crate without `crate::SPARE_SLOTS_SCANNED`, the mark that
  the hub's build script writes beside its scan. A system crate uses
  `system_shader!("file.wesl")`, which makes the check while the crate
  compiles.

## What is not open yet

`SystemCrate::shaders` lists a system's own shaders, such as `grass.wesl`,
each with a pipeline of its own. The crate `main_shader`
(`crates/main_shader`) holds another list, the modules of the main surface
shader, with its soft switches and its spare slots. A system crate cannot
yet add a module or a binding to the main shader.

A system whose shader needs a slot in the main material's bind group cannot
leave the hub through these hooks yet. The rain and the fog are such
systems. The main material binds the rain's map and its puddle map, and the
volumetric lights, and the reflections read the rain's area and clock. They
stay in the hub until a system crate can add a module and its bindings to
the main shader: the main material would then own its bindings for wetness
and for volumetric lights as plain data, which the rain and the fog fill.

The shell effect (`game_render::shell`) also stays in the hub, because the
duel HUD (`crates/game_action_hud`) draws a shell around each fighter with
it. So an edit in the hub compiles the duel HUD again. That ends when the
shell becomes data that a plugin of the hub draws, as the script effects'
glows are (`script_glow_view`).
