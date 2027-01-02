# The main surface shader

The main surface shader draws every Odyssey mesh: rooms, characters, placeables, water and particles. Its entry file is `crates/game_render/src/odyssey.wesl`. The rest of its code is in WESL modules beside it, one per topic, which `odyssey.wesl` imports as `kjk::odyssey_<topic>`.

## The files

| File | What it holds |
|---|---|
| `odyssey.wesl` | `shade`, `finish_surface`, the particles' `shade` and the four entry points |
| `odyssey_bindings.wesl` | every binding of the material, the structs that Rust writes, and the flags and lengths that Rust must match |
| `odyssey_casters.wesl` | the lists of characters' capsules, placeables' boxes and shadow tiles, their lengths and lookups, and the casters near a pixel (`Near`) |
| `odyssey_shadows.wesl` | the shadows of capsules, boxes and tiles, and a light's visibility |
| `odyssey_room_shadow.wesl` | a room's baked light, kept off by characters and placeables |
| `odyssey_exterior_sun.wesl` | the light of a star that comes through the windows of a ship into its rooms |
| `odyssey_doorway.wesl` | which points the camera sees through a doorway into another cell |
| `odyssey_ray_shadows.wesl`, `odyssey_ray_gi.wesl` | shadows traced with ray queries, and the DDGI probe grid with the ray-traced direct light |
| `odyssey_light_list.wesl`, `odyssey_fight_lights.wesl`, `odyssey_fitted_lights.wesl`, `odyssey_probes.wesl` | the light list and mesh tags, the fight's lights, the fitted lights, and the light probes |
| `odyssey_ambient.wesl`, `odyssey_lightmap.wesl`, `odyssey_contact_shadow.wesl`, `odyssey_brdf.wesl` | ambient occlusion, the lightmap's bicubic sampling, the screen-space contact shadow, and the specular light |
| `odyssey_material_maps.wesl`, `odyssey_parallax.wesl` | the glow map, the PBR values and the shading normal, and the height map's parallax |
| `odyssey_water.wesl`, `odyssey_weather.wesl`, `odyssey_wound.wesl` | water and the shore, rain on surfaces and puddles, and the wound cap |
| `odyssey_helpers.wesl`, `odyssey_overdraw.wesl` | small math helpers, and the overdraw debug view |
| `odyssey_ground.wesl` | the remaster's ground layers: the ground's bindings (52 to 59) and `GroundParams`, its layers of surfaces, their cover, relief and shadow, and the ground's debug map's colours |
| `odyssey_rock_wall.wesl` | the remaster's rock wall surface and its own bindings (60 to 62), bound alongside the ground so the soil bank runs the area's ground shader |
| `odyssey_built.wesl` | the remaster's built surfaces (`BUILT_SURFACE`) and their own bindings (90 to 93). It lays a material's repeating layers over a room mesh's own texture and reads the building's wear map |
| `odyssey_micro_shadow.wesl` | the micro-shadow of a pixel's cracks (`micro_shadow`) and the open sky it sees (`surface_open`), which only a rock wall changes |
| `odyssey_surround.wesl` | what an ordinary surface with a roughness mirrors of the baked light or the light probes' light around it (`surround_mirror`) |
| `odyssey_hide.wesl` | the light that a creature's damp hide mirrors (`HIDE_SURFACE`), and the numbers of its look (`HideLook`, binding 94), which come from the creature's mod |
| `odyssey_cloud_shade.wesl` | the light of each sun under the clouds (`first_sun`, `second_sun`, docs/SKY.md), behind the switch `CLOUD_SHADE` |
| `odyssey_sun_stencil.wesl` | the shadow of a turning fan in the first sun's light (`sun_stencil`, docs/SKY.md), behind the switch `SUN_STENCIL` |
| `odyssey_remaster_helpers.wesl` | two helpers of the remaster: the ground's debug map (`with_ground_map`) and the share of a plant's shadow a glowing texel takes (`tex_glow_share`) |

The last eight modules are the remaster's own and are not on `main`. A rock wall's variant has the switch `ROCK_WALL` on top of `GROUND_LAYERS`. It holds the rock wall's code and calls `micro_shadow`, and a floor's variant holds the floor's code alone. Every other variant leaves `micro_shadow` out, since it gives 1 everywhere but on a rock wall. So an edit of the rock wall or of `micro_shadow` compiles the rock walls' variants alone. The ground's bindings are the one exception to the rule that every binding is in `odyssey_bindings.wesl`, so that `odyssey_bindings.wesl` stays the same file as `main`'s. The ground's bindings start at 52, after the look-dev slots (47 to 51), so an area with both weather and ground (`MATERIAL_WEATHER` and `GROUND_LAYERS`) gets no clash.

Each file says at its top what it holds. A module imports every declaration it uses from another module by name, so its import lines are its whole interface. No two modules import each other, directly or through others.

## Keeping the compile short

On a first start, the graphics driver compiles every variant that the area needs before the player sees it. The driver compiles a copy of a function for each place that calls it, and the functions which that one calls are copied with it. A long function that is called from many places can therefore take most of the time. In December 2026 the ground's noise stood in the shader 195 times, and each ground variant took 41 to 56 seconds to compile on an RTX 4080.

- Call a long function from one place in a loop, instead of once for each value. `ground_line_noises` and the steps of `ground_parallax` do this.
- Put code that only some areas need behind a switch. `SAND_WIND` holds the code of windy sand. A material has it when its area's ground file sets `sand_wind`.

## On a Mac

Apple's shader compiler crashes on some variants of this shader when enough of its code comes together. kjk then quits with `XPC_ERROR_CONNECTION_INTERRUPTED`. This was seen on macOS 26.6 with an M4 Max, in views that trace no rays. No single line is at fault.

kjk therefore keeps four large functions apart in those variants: `near_casters`, `combat_lights_fused`, `room_shadow` and `ground_surface_at`. The compiler then does not copy them into their callers. The picture stays the same. What it costs per frame has not been measured.

- The names are in `main_shader::KEPT_APART`. kjk's copy of `wgpu-hal` puts the mark into the Metal text (third_party/README.md).
- The hub's build script stops the build when no module declares a named function. While kjk runs, the log has an error when none of the first 30 main shaders without rays holds one, for example after a live edit renamed it. Three functions are left out of that second check (`main_shader::KEPT_APART_IN_SOME`). Most areas have no ground and no `ground_surface_at`. A variant that reads shadows which are traced before the main pass (`COMPUTE_SHADOW_RAYS`), or that takes no shadows, has no `near_casters` and no `room_shadow`. So a function that is renamed must be renamed in `KEPT_APART` too.
- The marks work as a set. With the first three alone, the compiler crashed on see-through ground with 2x and 4x MSAA, because of the mark on `combat_lights_fused`. The mark on `ground_surface_at` stops that. So do not add or remove a mark without compiling the ground, the built walls and the lit surfaces again, with MSAA and without.
- Whoever writes the ground's shader puts new work on the ground's surface into `ground_surface_at` or into a function that it calls, not into `ground_surface` or `shade`. It then stays apart from the rest of the shader.

## Under D3D12

On Windows kjk uses Vulkan when the driver offers it, and D3D12 otherwise. Under D3D12, wgpu compiles the shaders with FXC, Microsoft's older compiler. FXC refuses some code that every other compiler takes, and kjk stops at the first shader that is refused.

The remaster does not support D3D12 for now. FXC needed 200 and 274 seconds for two variants of the main shader without a ground, three at a time on an i7-8700K. DXC, the newer compiler, is used when `dxcompiler.dll` lies in the folder that kjk starts from.

- FXC cannot write a part of a vector that is chosen while the shader runs, such as `height[i] = value`. It unrolls the loop around it instead. It refuses the shader when the loop's count is only known while the shader runs. Write `height = with_part(height, i, value)` there (`ground_compose.wesl`). A part of an array may be written with an index.
- `KJK_SHADER_DUMP=folder` writes the final text of every shader that kjk makes into the folder, which must exist. These texts can be put through FXC outside the game.

## Numbers that belong to a mod

A shader holds the method. A mod holds the numbers that suit its own creature or area. No tint, brightness or size that was tuned for one creature or one area may stay in a shader of the engine.

- The tables of such numbers are in `crates/game/src/shading_file.rs`: `HideLook` for a creature's hide, `WallLook` for rock walls and bark, `HangLook` for hanging plants, `SandLook` for the sand of the ground, and `FlyingSandLook` for sand in a gust. The file says what each number does. Its defaults favour no creature and no area.
- An area's numbers are in `shading/<area>.toml` in a mod, in the tables `[walls]`, `[hanging]`, `[sand]` and `[flying_sand]`. `shading/common.toml` holds numbers for all of a mod's areas. The area's file goes over the common one, and a later mod goes over an earlier one, number by number.
- A creature's numbers are lines such as `kjkhide_oil 0.92 0.96 0.78` in the TXI of its skin texture, beside `kjkskin 1` and `kjkfolds 1`.
- A number that is missing takes its default. A number that kjk does not know, or that has the wrong count of parts, is left out, and the log says so.
- To add a number, add it to its table in `shading_file.rs` and at the same place in the shader's struct. Then write the value that was tuned into the mod that needs it.

## Adding to the shader

A new system writes its shader code in a module of its own, not in `odyssey.wesl`. It does these things:

1. It names the file `odyssey_<topic>.wesl` and puts it in `crates/game_render/src`, the rendering hub's folder.
2. It adds the file to `MODULES` in `crates/main_shader/src/lib.rs`. `MODULES` is the one list of the main shader's modules. The hub's build script writes each module of it as one of the hub's shaders (`game_render::shaders::MAIN_MODULES`), which registers it so that `odyssey.wesl` can import it, builds it into a players' program, and runs the probes of the group "system shaders" on it. The approved tests read the same list.

A module of the main shader lives in the hub. A rendering system in a crate of its own cannot add one yet (docs/SYSTEM-CRATES.md, "What is not open yet"). A players' build refuses a shader of the hub that names a spare slot of the look-dev build: the hub's build script scans them (`main_shader::spare_slots_in`), as the game's build script scans the game's own shaders. A system's own shaders are checked while its crate compiles, by the macro `system_shader!` with `main_shader::names_spare_slot`, a `const fn`.
3. It imports what it uses from other modules, and `odyssey.wesl` imports what it needs from the new module. An import of a declaration that exists only under a feature switch carries the same switch: `@if(SWITCH) import kjk::odyssey_<topic>::{name};`.
4. It declares a new binding in `odyssey_bindings.wesl` (a remaster system's own bindings may stay in its own module, as the ground's do), and adds the same entry to the bind group layout in `crates/game_render/src/material.rs`, which is written by hand.
5. If it reads a prepass texture, it adds its file to `PREPASS_READERS` in `crates/approved_tests/tests/approved.rs`.

`KJK_SHADER_DIR=crates/game_render/src` reads the main shader and its modules from disk, and an edit to a module recompiles the shader at once (`docs/RUN.md`). A development build with the `disk-shaders` feature reads them from that folder without the setting. `KJK_SHADER_DIR=src` names the game crate's folder, which no longer holds them, and kjk then warns that it reads none of the hub's shaders from there.

## The sunlight in the rooms of ships

A material in the rooms of a ship has the switch `EXTERIOR_SUN` and the storage buffer `exterior_sun` at
binding 44. No other material has them, so a scene without a ship costs the same as before. The switch
comes from `AreaLight::windowed`, and it is a part of the material's key. It is not a soft switch,
because it guards a binding.

The buffer has at most 16 windows that face the star and at most 256 boxes. Each window has a list of the
boxes that its beam of light meets. The function `sun_through_windows` follows the ray from a point to
the star. The point is lit when the ray goes through the glass of a window and meets no box in the list
of this window. Then the shader multiplies the light of the scene's sun by the result.
`crates/game/src/exterior_sun.rs` fills the buffer again when the ship has turned.

## Two cells in one picture

A player can look through a doorway into another cell, such as the rooms of a docked ship
(`docs/NET.md`, "What is drawn"). Both cells are then drawn in one picture. Each point of the other
cell is drawn only when the line from the camera to it goes through the opening. A point of the shown
cell is drawn only when that line does not go through the opening. The test is a `discard` in the main
pass and in the prepass, so the depth, the normals and the motion vectors have the same holes.

Only a mesh that can be on both sides of an edge of the opening needs the test. It is drawn with a copy
of its material (`game_render::doorway_view`). The test makes a surface slower to draw, because the
prepass then needs a fragment stage. So no mesh of the shown cell has a copy while the opening is not in
the picture, and the other cell is not visible then. A wall of the shown cell has one only while a part
of it is seen through the opening (`doorway_cut::Walls`). The parts of a ship behind its ports are a
model of their own for that (`ship_rooms::split_at_ports`). The other surfaces of the shown cell are
drawn before the copies, so that the walls around the opening hide most of the other cell.

A mesh has its copy only from the end of `PostUpdate` until the next frame begins. `doorway_view::put_back`
then gives it its own material again. A system that puts another material on a mesh, such as the fade of
the player's body, never sees a copy. In `PostUpdate` such a system has to be in the set
`view_material::MaterialsSwapped`, so that it runs before the copies are put on.

A person whose copy needs a pipeline that is not compiled yet is drawn without the cut until it is
compiled (`warmup::DoorwayPipelines`). A substitute (`substitute.rs`) changes only the material of the
person itself, and the copy always has the person's own look.

A copy has these switches in its key.

| Switch | Which copies have it | What it does |
|---|---|---|
| `DOORWAY` | All copies | Binds the openings (`doorway`, binding 45) and leaves out the points that are not seen. |
| `DOORWAY_OWN` | Copies for the other cell | Works out the light in the places of the other cell. No rays are traced. |

A copy for the other cell binds that cell's own lists at the usual bindings. These are the lights, the
probes, the fitted lights, the windows with the star, and the shores of the water. All places in the
lists count from the middle of that cell and along its axes. The shader turns the point, the normal and
the way to the camera into them once, with the three rows at the end of the buffer `doorway`.

The grass (`game_grass`) and the planets, suns and far ships (`game_space`) have materials of their own
with the switch `DOORWAY`. In the sky it is on only while the sky ends at a doorway. No other
material has the two switches, so a scene without a doorway has the same pipelines, the same
bindings and the same picture as before. The two switches are not soft switches. `DOORWAY` guards a
`discard` and a binding, and `DOORWAY_OWN` changes which lists are bound.

The probe group `doorways into another cell` compares the test in Rust with the cases that matter.
`kjk doorway-pictures` takes pictures with and without a doorway and checks that nothing changes
beside the opening.

## In a look-dev build

A look-dev build is one made with the `disk-shaders` feature, such as the ones `cargo kjk-dev` and `cargo studio-dev` make (`docs/BUILD.md`, "A build for look work"). In it, the main shader is built for fast edits. Players' builds have none of this.

### Wide variants

The main shader has one variant for each combination of feature switches that the scene uses. In a look-dev build, eleven of those switches are tested at run time instead. They are listed in `SOFT_SWITCHES` in `crates/main_shader/src/lib.rs`, and they are called soft switches. The game keeps the condition that turns each one on beside its name, in `SOFT_SWITCHES` in `crates/game_render/src/material.rs`, and it does not compile when the two lists differ in their names or their order. `HAS_HEIGHT_MAP` is not one of them: its branch declares the texture coordinate `uv` with a call of `parallax_uv`, which a run-time test cannot hold, so a material with a height map still has variants of its own. `ALPHA_TEST` is not one either: it guards a `discard`, and a `discard` tested at run time would stay in the shader of every opaque surface, where it turns off the graphics card's early depth test. So an alpha-tested material has variants of its own too. The scene then draws with a few wide variants, and an edit of a function compiles those few in place of one variant per combination.

- A soft switch is a switch of the material's key that only changes the fragment shader's statements. In a look-dev build the material's key leaves it out, and the material's own value of it is a bit of `OdysseyParams::switches` in its uniform.
- When a variant is linked, each `@if` on a statement that names a soft switch becomes an ordinary `if` that tests that bit. The rewrite is kjk's crate `shader_lookdev`, which the game hands to the copied shader cache through its hook (`bevy_shader::SourceHook`, third_party/README.md). It changes the text in place, so an error still points at the line of the file.
- A wide variant has every soft switch on outside its functions, so that what one guards there (an import, a declaration, a struct member) is declared. So a soft switch may not be negated outside a function, and no `@else` may follow it there.
- A block under a soft switch that declares a name the code after it uses would hide that name inside a run-time `if`. The rewrite moves such a declaration above the block, and picks its value with `select` when the branches give different values. It refuses a declaration whose value reads something the block did before it, or calls a function of the shader, because that value could change once it moves.
- The rewrite fails with the file, the line and the reason when it cannot turn a soft switch into a run-time test. The variant then keeps its last version, and the error is in the log. The approved test `every_soft_switch_becomes_a_run_time_test` (`crates/approved_tests/tests/suite/main_shader_soft_switches.rs`) checks every module of the shader.

`KJK_WIDE_SHADERS=off` draws a look-dev build with one variant per combination, as players' builds do. A wide variant draws the same picture as the variants it replaces, up to rounding: on the canyon of `402dxn`, no pixel differed by more than 2 of 255. What a wide variant costs per frame is an open question, because it has not been measured. It runs the tests on every pixel. Frame times are only measured on the specialised variants.

Two kinds of surface keep the players' variants on macOS, because Apple's shader compiler crashes on their wide variants (seen on macOS 26.6 with an M4 Max). kjk then quits with `XPC_ERROR_CONNECTION_INTERRUPTED`.

- See-through surfaces with ground layers, while MSAA is on. The same variants compile without MSAA, and without blending.
- Surfaces with the fitted lights, in a view that traces no rays, for example with Shadows at Low. The compiler stops with "Failed to encode." when enough of the shader's code comes together. No single line is at fault.

`OdysseyKey::one_combination` names these surfaces, and `main_shader::ONE_COMBINATION` marks their variants. An edit of the shader then compiles one variant for each combination of these surfaces that the scene uses. Once Apple has repaired the compiler, both can go.

The second crash also reached one of the players' variants. The debug views of `KJK_MODEL_LIGHT` keep eight colours to the end of the shader, so they are now compiled only when that variable is set (`LIGHT_TERMS`). With the variable, the game can crash on a Mac. A change that adds code to this shader can bring the crash back to the players' variants.

To make another switch soft, it must only change the fragment shader's statements: no pipeline state, no binding and nothing in the prepass. Add its name to `main_shader::SOFT_SWITCHES`, add it with the condition that turns it on to the game's `SOFT_SWITCHES` at the same place, and give it its wide value in `OdysseyKey::widened`.

### Numbers read from a table

In a look-dev build, a float number written in a function of the main shader can be changed without a compile, once the function is armed.

- The first time an edit changes only numbers in a function, the function is armed. That edit compiles the variants that use it, once. From then on, every float number in that function is read from a table on the graphics card, the look-dev values at binding 47 (`lookdev_values` in `odyssey_bindings.wesl`).
- A later edit that changes only numbers in armed functions writes the new numbers into the table and compiles nothing. The shader reload's log line then says that no pipeline was queued, and the program says which function's numbers it wrote.
- An edit that changes numbers and code in one save compiles what the code changed, and writes the numbers of the armed functions. An armed function whose code changes is compiled again and armed with its new numbers.
- Numbers in a `const` declaration or in a `const_assert` stay in the text, because WGSL needs their values as it compiles. So do whole numbers, and every number outside a function, such as a module's `const`. An edit of one of those compiles as before.
- The armed functions are kept in a file in the build folder (`target/lookdev/armed-<folder>.txt`, one for each shader folder). A restarted program arms them again before it first compiles the shader, so the first number edit after a restart compiles nothing either. An armed function reads every number from the table, which the compiler cannot fold, so it stays armed only until it is disarmed: starting with `KJK_LOOKDEV_DISARM=1` deletes the file and arms nothing.
- The table holds 16,384 numbers. When it is full, a function is no longer armed, and the log says so. A restart empties it, keeping only the functions in the file.

An armed function reads each number from a buffer, so its compiled code is slower, and Metal takes longer to make its pipeline. That is why only the functions that are edited are armed, and not every function.

A number read from the table is not known when the shader compiles, so the compiler cannot fold it into the expressions around it. Two things can then differ from a players' build, which keeps every number in the text:

- A number that makes a constant expression invalid, such as a division of a constant by `0.0`, is accepted in a look-dev build, where the number is read from the table. A players' build refuses the same text when it compiles.
- An expression with a folded number can give a slightly different result from the same expression computed while the shader runs, for example `pow` of a value just below zero.

So the last look of a tuned function is checked with `KJK_LOOKDEV_DISARM=1`, which compiles every number in the text, as a players' build does.

The code is in `crates/game_render/src/lookdev/numbers.rs` (`shader_edited`) and in `crates/shader_lookdev` (`arm`, `numbers_of`). The shader cache compares an armed function's text with its numbers masked, which the hook gives it (`shader_lookdev::compared`), so an edit of its numbers alone changes no declaration.

### Spare slots

A new value, texture or switch of the main shader needs a Rust build and a restart, because `crates/game_render/src/material.rs` holds the material's uniform values, its bindings and its switches by hand. A look-dev build has spare ones, named in the file `lookdev.toml` in the shader folder (by default `crates/game_render/src/lookdev.toml`, which git ignores). The program reads the file again within a quarter of a second of a save.

```toml
# Up to 32 spare values. Each becomes a function kjk::lookdev::NAME() that
# returns it. Changing a value compiles nothing.
[values]
wall_wetness = 0.3

# Up to 4 spare textures, read as they are stored (no sRGB conversion), with
# one linear sampler that repeats. Each becomes two functions,
# kjk::lookdev::NAME(uv) and kjk::lookdev::NAME_level(uv, level). A path is
# from this file's folder.
[textures]
grime = "pictures/grime.png"

# Up to 16 spare switches, each named LOOKDEV_ and more. A shader tests one
# with @if(LOOKDEV_NAME), as a soft switch: flipping it compiles nothing.
[switches]
LOOKDEV_WET_ROCK = true
```

- A shader reads a spare value or texture through the module `kjk::lookdev`, which the program makes from the file. For example `import kjk::lookdev::{wall_wetness};`, or `kjk::lookdev::wall_wetness()` in place.
- Adding, removing or renaming a value or a texture changes that module, so it compiles the variants that use it. Changing a value or a switch's on or off writes the look-dev values and compiles nothing. Naming another picture reads it, and makes every material's bind group again.
- Adding, removing or renaming a spare switch compiles the whole main shader again, since every variant tests the switches.
- A spare switch works as a soft switch everywhere, also in a build with `KJK_WIDE_SHADERS=off`. So it may only be negated inside a function.
- A variant without the switch `LOOKDEV` has no look-dev bindings. Today every variant that links the main shader has it: the depth prepass links its own shader, `odyssey_prepass.wesl`. Should a variant without it link the main shader, a spare switch there is off, a spare value reads 0 and a spare texture reads white.

**Before it ships.** A shipped shader may not name a spare slot: the module `kjk::lookdev`, a name that starts with `LOOKDEV_`, or the look-dev bindings `lookdev_values`, and `lookdev_texture_0` to `lookdev_texture_3`, which only `odyssey_bindings.wesl` declares (`main_shader::spare_slots_in`, and its `const fn` form `names_spare_slot`). A players' build then fails in the build script of the crate that holds the shader: `crates/game_render/build.rs` for the main shader and the hub's other shaders, `crates/game/build.rs` for the game's own, and `system_shader!` for a system's. The probe "no shader names a spare slot of the look-dev build" of `kjk sim probes` also fails, in the group "system shaders" for the hub's and a system's shaders and in the group "shader bounds" for the game's. So a value or a texture that is kept moves into a real Rust field and binding first: a field of `OdysseyParams` or of a system's own params (such as the remaster's `GroundParams`), or a binding of `OdysseyBound`, written in `material.rs` like the others. A switch that is kept becomes a switch of the material's key, or a soft switch (`SOFT_SWITCHES`).
