# Reflection fallback for missed screen-space reflections

Date: 2026-12-10, rewritten on 2026-12-13 for the Better materials pull request. The work started on the Nar Shaddaa slice (branch `remaster/pad-puddles`).

## The problem

Screen-space reflections can only show what is already on screen. A reflection that leaves the screen finds nothing, and before this change it added nothing at all. A floor seen from above reflects the sky, which is behind the camera, so it showed no reflection and read as a dark stain.

Ray-traced reflections solve this on a card that traces rays. Since the Core pull request, that includes a Mac whose graphics card has ray queries. But ray tracing costs much more than a texture read, and the Low, Medium and High settings do not trace rays. So the screen-space reflections still need a cheap answer for what they miss.

## The system

Modern engines try a chain of reflection sources, in order:

1. Screen-space reflections.
2. Ray-traced reflections, where the card has them and the settings ask for them.
3. A room reflection probe, for interiors.
4. A picture of the area's surroundings, for everything outdoors.

kjk now has step 4.

- **The picture.** `env/<module>.png`, in a mod of the profile, holds six square views, 90 degrees wide, taken from one point of the area. They are stacked top to bottom: Bevy's +X, -X, +Z, -Z, +Y and -Y. The game can shoot them itself with its `camera` and `screenshot` commands, with the interface hidden. `surroundings::FACES` lists each view's yaw and pitch.
- **Loading.** `surroundings.rs` reads the picture on the loader thread when an area loads. It shrinks and blurs each view twice: lightly for glossy surfaces and broadly for semi-gloss ones.
- **The shader.** `ssr.wesl` reads it in `surroundings_reflection` whenever a reflection misses and the ray did not pass behind something on screen. A glossy surface takes it with the same weight a screen hit would get. A rough surface takes less, by Karis's fit of the split-sum lookup. Reflections that point below the horizon take none, because the ground is on screen or seen from the wrong place in the picture.
- **Tuning.** `env_strength`, `env_origin`, `env_radius` and `env_blur` in the area's look file tune it. With `env_origin` and `env_radius`, a ray is read where it leaves a sphere around the point the picture was shot from, so nearby lights land where they stand.
- **Areas without a picture.** The reflection pass is built without the surroundings and binds no picture, so nothing changes for them.

The fallback applies to every surface that takes screen-space reflections: floors, painted coats, metal and glass.

## Still to do

- **Room reflection probes** (step 3). Interiors need one picture per room, taken from the room's centre and fitted to the room's box. The capture works the same way.
- **Capture inside the engine.** Today the views are shot by hand or by a script. The engine could shoot them itself on an area's first load and cache them, so every area of both games gets a picture with no manual step.
- **Steep reflections at the screen edge.** Hits that fade out near the screen's edge do not take the picture yet.
