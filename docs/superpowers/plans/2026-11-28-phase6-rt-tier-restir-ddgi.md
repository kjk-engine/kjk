# Phase 6 Architecture: Real-Time RT Tier (Live ReSTIR DI + Live DDGI / RTGI + RT Reflections Fallback)

Date: 2026-11-28
Branch: `feat/visual-phase6-rtgi-restir`

## Overview

Phase 6 completes the third unified tier of `docs/superpowers/plans/2026-11-27-next-gen-visuals-roadmap.md`:

- **Classic (`LightingMode::Classic`)**: Untouched 2003 gamma-encoded path, zero extra passes or bindings.
- **Enhanced (Baked)**: Non-RT path for GTX 1050 Ti / Steam Deck / Metal — linear HDR, AgX, PBR normals/GGX, `.klm` lightmaps, hybrid probes, XeGTAO, SSR, modern water, volumetrics. Zero `wgpu_ray_query` compilation.
- **Enhanced (RT / Next-Gen)** on HW RT GPUs (RTX / RDNA2+ with `EXPERIMENTAL_RAY_QUERY` & non-Metal):
  1. **Live Fitted Lights ReSTIR DI (`crates/game/src/rt_direct.rs`, `rt_direct.wgsl`)**:
     - Half-res (`960x540`) compute pipeline running two passes (`initial_temporal` and `spatial_resolve`) between `Prepass` and `MainPass`.
     - Resamples up to 24 fitted-light candidates per world-grid cell using RIS + motion-vector temporal history (`res_history[2]`, capped `M <= 20`) + 3-tap spatial reuse (`M <= 28`), firing 1-spp HW RT shadow rays (`RAY_WALLS`) for the winning fitted light and Twin Suns.
     - Bilaterally upsampled (`2x2` depth-aware) in `odyssey.wgsl`, driving normal-map directional modulation and GGX specular.
     - Enables **zero-bake full dynamic lighting** on unbaked areas (such as Dune Sea `tat_m18aa` and custom mods) automatically (`KJK_RT_DIRECT=auto`), or forced across baked modules (`KJK_RT_DIRECT=all`) for instant A/B verification.
  2. **Live DDGI / RTGI (`crates/game/src/rt_gi.rs`, `rt_gi.wgsl`)**:
     - Scrolling toroidal `16x8x16` (`2,048` probes, `[2.25m, 1.75m, 2.25m]`) 6-axis irradiance + Chebyshev radial visibility + automatic relocation volume.
     - Traces 32 Fibonacci-sphere rays/probe/frame (`RAY_WALLS`) evaluating fitted lights, Twin Suns, dynamic combat lights (sabers, bolts, Force flashes), outdoor sky misses, and previous-frame multi-bounce.
     - Stores both **static+dynamic total GI** (`irrad`, used when `RT_DIRECT_BIT` is active) and isolated **dynamic combat bounce GI** (`dyn_irrad`, added on top of baked `.klm` areas so sabers and blasts bounce real-time indirect light into surrounding corridors!).
  3. **1-spp HW RT Reflections Fallback (`crates/game/src/ssr.rs`, `ssr.wgsl`)**:
     - When SSR misses (off-screen/occluded geometry, glancing floor angles, water horizons), smooth reflective surfaces (`roughness <= 0.36` or water) fire 1 HW RT ray against `RayStructures` evaluating live DDGI + combat lights + sky.

## Bindings & Feature Flags

- `OdysseyMaterial` HW-RT-only fragment bindings:
  - `@binding(17)`: `scene_rays: acceleration_structure`
  - `@binding(18)`: `ray_numbers: array<u32>`
  - `@binding(30)`: `ddgi: DdgiVolume` (`655,424` bytes)
  - `@binding(31)`: `rt_direct: RtDirectGrid` (`16,588,864` bytes)
- `LightList::enhanced` Phase 6 bits:
  - `RT_DIRECT_BIT = 128`
  - `RT_GI_BIT = 256`
  - `RT_REFLECTIONS_BIT = 512`

## Runtime Env Switches

- `KJK_RT=off` / `KJK_PHASE6=off`: Disable all Phase 6 RT features.
- `KJK_RT_DIRECT=off|auto|all`: Disable (`off`), auto-enable on unbaked areas (`auto`, default), or force on baked areas (`all`).
- `KJK_RT_DIRECT_DEBUG=1`: Visualize half-res bilateral ReSTIR DI direct irradiance.
- `KJK_RTGI=off`: Disable live DDGI update and bounce sampling.
- `KJK_RTGI_STRENGTH=<f32>`: Scale DDGI contribution (default `1.0`).
- `KJK_RTGI_DEBUG=1|2`: Visualize total DDGI irradiance (`1`) or dynamic combat bounce GI (`2`).
- `KJK_RT_REFLECTIONS=off`: Disable 1-spp HW RT reflection fallback in SSR.
- `KJK_RT_REFLECTIONS_DEBUG=1`: Isolate SSR + HW RT reflections.
