# Windows RTX 4070 Ti SUPER — Checkpoint #6 Handoff (Phase 6 RT Tier)

Branch: `feat/visual-phase6-rtgi-restir`

## 1. Build & Automated Sanity Checks

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p approved_tests --features rig lighting
cargo run -p launcher --features probes -- sim probes --only "shader bounds,pbr material,phase5 visuals,phase6 rt"
cargo xtask publish-check
```

With Vulkan shader bounds validation enabled:

```powershell
$env:KJK_CHECKED_SHADERS="1"
cargo run --release -p launcher -- --help
```

Confirm zero Vulkan device lost, zero Naga shader compile errors across `rt_gi.wgsl`, `rt_direct.wgsl`, `odyssey_rays.wgsl`, and `ssr_rays.wgsl`.

## 2. Unbaked Area Zero-Bake Verification (Dune Sea `tat_m18aa`)

Launch `tat_m18aa` under **Enhanced** + **Shadows: Ultra** + **TAA/DLSS** without any Store bake installed (ensuring `KJK_RT_DIRECT` is unset/`auto`):

1. Verify twin-sun crisp shadows across dunes, Sand People camps, and rocks, plus warm sky/sand DDGI indirect bounce in shaded dune hollows and rocky alcoves (`KJK_RTGI_DEBUG=1` to inspect probe field, `KJK_RT_DIRECT_DEBUG=1` to inspect half-res ReSTIR DI).
2. Check distant dunes (`>40m`): verify smooth horizon fill with zero hard 36m cutoff seams.
3. Capture baseline vs RT screenshots using `tools/visual-baseline/capture.py` (8-scene suite including `tat_m18aa` and `manm26aa`).

## 3. Baked Areas + Dynamic Combat RTGI (`101per`, `tar_m03ae`, `danm13`)

Launch `101per` (Peragus dark corridors), `tar_m03ae` (Taris Upper City / Cantina), and `danm13` (Dantooine Enclave) with Enhanced Lightmaps + Shadows Ultra:

1. Verify moody dark Peragus shadows remain intact (zero sky-leak through indoor ceilings/walls; `ddgi.header.origin_flags.w & 2` indoor gate active).
2. Ignite a blue/red lightsaber or fire blaster bolts in a dark Peragus hallway: confirm real-time colored indirect bounce illuminates nearby metallic walls, floors, and companions (`KJK_RTGI_DEBUG=2` isolates dynamic combat bounce GI).
3. Test `KJK_RT_DIRECT=all` on `tar_m03ae` and `danm13` to compare live ReSTIR DI + full DDGI side-by-side against `.klm` baked lightmaps.

## 4. HW RT Reflection Fallback (`101per`, `manm26aa`, `ebon_hawk`)

1. Inspect polished metallic floors (`101per`, Manaan `manm26aa`, Ebon Hawk): verify smooth transition where screen-space reflections clip at screen edges into 1-spp HW RT reflections (`KJK_RT_REFLECTIONS_DEBUG=1` vs `KJK_RT_REFLECTIONS=off`).
2. Verify water reflections (`manm26aa` / Lehon `lun_sea01`) preserve Windows water optimizations intact and add off-screen reflection continuity cleanly.

## 5. Performance & Parity Budgets (RTX 4070 Ti SUPER, 1440p)

Record GPU frame times via `KJK_FACTS` / render telemetry across:
- **Classic**: `rt_gi`, `rt_direct`, `ssr_rt` completely absent (**0.00 ms** delta).
- **Enhanced (Baked, Shadows High)**: `rt_gi`, `rt_direct` skipped (**0.00 ms** delta).
- **Enhanced (Ultra, Baked area)**: `rt_gi` target **<= 0.7 ms**, `rt_direct` idle (**0.00 ms**), `ssr` + RT fallback **<= 0.5 ms**.
- **Enhanced (Ultra, Unbaked area / `KJK_RT_DIRECT=all`)**: `rt_direct` (`960x540`) target **<= 1.0 ms**, `rt_gi` **<= 0.7 ms**.
