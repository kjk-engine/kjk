# The main surface shader

The main surface shader draws every Odyssey mesh: rooms, characters, placeables, water and particles. Its entry file is `crates/game/src/odyssey.wesl`. The rest of its code is in WESL modules beside it, one per topic, which `odyssey.wesl` imports as `kjk::odyssey_<topic>`.

## The files

| File | What it holds |
|---|---|
| `odyssey.wesl` | `shade`, `finish_surface`, the particles' `shade` and the four entry points |
| `odyssey_bindings.wesl` | every binding of the material, the structs that Rust writes, and the flags and lengths that Rust must match |
| `odyssey_casters.wesl` | the lists of characters' capsules, placeables' boxes and shadow tiles, their lengths and lookups, and the casters near a pixel (`Near`) |
| `odyssey_shadows.wesl` | the shadows of capsules, boxes and tiles, and a light's visibility |
| `odyssey_room_shadow.wesl` | a room's baked light, kept off by characters and placeables |
| `odyssey_ray_shadows.wesl`, `odyssey_ray_gi.wesl` | shadows traced with ray queries, and the DDGI probe grid with the ray-traced direct light |
| `odyssey_light_list.wesl`, `odyssey_fight_lights.wesl`, `odyssey_fitted_lights.wesl`, `odyssey_probes.wesl` | the light list and mesh tags, the fight's lights, the fitted lights, and the light probes |
| `odyssey_ambient.wesl`, `odyssey_lightmap.wesl`, `odyssey_contact_shadow.wesl`, `odyssey_brdf.wesl` | ambient occlusion, the lightmap's bicubic sampling, the screen-space contact shadow, and the specular light |
| `odyssey_material_maps.wesl`, `odyssey_parallax.wesl` | the glow map, the PBR values and the shading normal, and the height map's parallax |
| `odyssey_water.wesl`, `odyssey_weather.wesl`, `odyssey_wound.wesl` | water and the shore, rain on surfaces and puddles, and the wound cap |
| `odyssey_helpers.wesl`, `odyssey_overdraw.wesl` | small math helpers, and the overdraw debug view |

Each file says at its top what it holds. A module imports every declaration it uses from another module by name, so its import lines are its whole interface. No two modules import each other, directly or through others.

## Adding to the shader

A new system writes its shader code in a module of its own, not in `odyssey.wesl`. It does these things:

1. It names the file `odyssey_<topic>.wesl` and puts it in `crates/game/src`.
2. It adds the file to `ODYSSEY_MODULES` and to `SHADERS` in `crates/game/src/shader_checks.rs`. `ODYSSEY_MODULES` registers it so that `odyssey.wesl` can import it. `SHADERS` builds it into the program and runs the shader bounds probes on it.
3. It imports what it uses from other modules, and `odyssey.wesl` imports what it needs from the new module. An import of a declaration that exists only under a feature switch carries the same switch: `@if(SWITCH) import kjk::odyssey_<topic>::{name};`.
4. It declares a new binding in `odyssey_bindings.wesl`, and adds the same entry to the bind group layout in `crates/game/src/material.rs`, which is written by hand.
5. If it reads a prepass texture, it adds its file to `PREPASS_READERS` in `crates/approved_tests/tests/approved.rs`.

`KJK_SHADER_DIR=src` reads the modules from disk like every other kjk shader, and an edit to a module recompiles the shader at once (`docs/RUN.md`).
