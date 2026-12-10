# Reflection fallback for missed screen-space reflections

Date: 2026-12-10. Branch: `remaster/pad-puddles`, made from `remaster/hawk-paint`.

## The problem

Screen-space reflections can only show what is already on screen. A reflection that leaves the screen finds nothing. Before this change, such a reflection added nothing at all. A puddle seen from above reflects the sky, which is behind the camera, so it showed no reflection and read as a dark stain.

Ray-traced reflections solve this, but the engine turns ray queries off on Metal (`ray_structures.rs`: `available = offered && !metal`). So no Mac render, and no player on a Mac, ever gets them.

## The system

Modern engines use a chain of reflection sources. Each source is tried in order:

1. Screen-space reflections.
2. Ray-traced reflections, where the hardware has them.
3. A room reflection probe, for interiors.
4. The area's sky map, for everything outdoors.

This branch builds step 4 and the hook that every shiny surface uses.

- **The picture.** `<KJK_REMASTER>/env/<module>.png` holds six square views, 90 degrees wide, taken from one point of the area. They are stacked top to bottom: Bevy's +X, −X, +Z, −Z, +Y and −Y. The game shoots them itself with its `camera` and `screenshot` commands, with the interface hidden. The slice's script is `nar-shaddaa-slice/env-capture.sh`.
- **Loading.** `env_map.rs` loads the picture when an area loads and hands it to the render world.
- **The shader.** `ssr.wesl` reads it in `env_reflection` whenever a reflection misses, with the same weight a screen hit would get. `env_strength` in the area's look file scales it.
- **Areas without a picture.** They keep the old behaviour, so nothing changes for them.

The fallback applies to every surface that takes screen-space reflections: puddles, the Hawk's clear coat, metal and glass.

## Still to do

- **Room reflection probes** (step 3). Interiors need one picture per room, taken from the room's centre and fitted to the room's box. The capture works the same way.
- **Capture inside the engine.** Today a script shoots the views. The engine could shoot them itself on first load and cache them, so every area in both games gets a picture with no manual step.
- **Rough surfaces.** The picture is read at full sharpness. Rough surfaces need blurred copies of it.
- **Steep reflections at the screen edge.** Hits that fade out near the screen's edge do not take the picture yet.

## Folding into main

Nothing here depends on the Nar Shaddaa slice. The loader, the bind group and the shader fallback can go to `main` on their own, without the Hawk paint work they sit on in this branch. Only the capture script and the slice's picture are slice-specific.
