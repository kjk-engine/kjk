# Crates of others

kjk builds the crates in this folder instead of the ones on crates.io. Each
one is a copy of a published crate with a small change. The workspace's
`[patch.crates-io]` table in `Cargo.toml` points cargo at these copies. They
are not members of the workspace.

## sp-fidelity 0.3.4

The copy is sp-fidelity 0.3.4 from crates.io, under the MIT licence in
`sp-fidelity/LICENSE.txt`. The crate's `vendor/` folder, which holds AMD's
original FidelityFX SDK sources, is left out because no build reads it.
AMD's copyright notice and licence from that folder are also in
`LICENSE.txt`.

Two shaders are changed. Both changes are in the upscalers' accumulate pass.

- `shaders/wgsl/fsr3upscaler/ffx_fsr3upscaler_upsample.wgsl` updates the
  rectification box through a local variable and writes it back to the pass
  data afterwards.
- `shaders/wgsl/fsr2/ffx_fsr2_accumulate.wgsl` always writes the reprojected
  coordinates through local variables. The crate already did this for
  browsers.

Without the change, naga 30.0.1 panics while it converts the accumulate pass
to SPIR-V. The panic message is "Expression [N] is not cached!". naga's
SPIR-V writer cannot pass a pointer to a struct field, such as
`&params.field` or `&((*data).field)`, as a function argument. Every Vulkan
system hits the panic, so FSR could not start on Windows with Vulkan, on Linux
or on the Steam Deck. Metal and DirectX 12 were not affected, because naga's
Metal and HLSL writers convert the same shaders without the change. The
arithmetic of the shaders is unchanged.

The copy can be removed once a release of sp-fidelity or naga fixes the
problem.

## sp-fidelity-wgpu 0.3.4

The copy is sp-fidelity-wgpu 0.3.4 from crates.io, under the MIT licence in
`sp-fidelity-wgpu/LICENSE.txt`. Only `Cargo.toml` is changed.

The published crate turns on wgpu's `gles` and `webgpu` features. With those
features, every kjk build with FSR also contained wgpu's OpenGL and WebGPU
backends, and Bevy could pick OpenGL on a machine without a Vulkan, Metal or
DirectX 12 driver. kjk does not support OpenGL or WebGPU, and builds without
FSR have neither backend. The copy asks wgpu only for the Vulkan, Metal and
DirectX 12 backends, so builds with FSR have the same backends as builds
without it.

The copy can be removed once a release of sp-fidelity-wgpu leaves the choice
of backends to the program that uses it.
