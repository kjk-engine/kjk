# Bevy's shader modules for the soft switch test

These fifteen files are `bevy_pbr` 0.20.1's own, copied unchanged from its
crates.io package (`src/...`, the same paths below `bevy_pbr/`). They are
the modules of `bevy_pbr` that the main surface shader's link reaches. The
approved test `main_shader_soft_switches` links the main shader with them,
with `bevy_render`'s modules from `third_party/bevy_render`, and validates
each linked text with naga. `prepass_material_reads` links the depth pass's
shader in the same way and needs `prepass/io.wesl`.

They are here so that the test needs no Bevy rendering crate built or
unpacked: CI's tests job builds none. Bevy is under MIT or Apache-2.0, at
the licensee's choice, and both licence files are in this folder.

The test reads `Cargo.lock` and fails when the workspace builds another
version of `bevy_pbr`. To move them to it, copy the same files from the new
package's `src` folder over these. A module that the main shader newly
reaches makes the test fail with the module's name, and is copied the same
way.
