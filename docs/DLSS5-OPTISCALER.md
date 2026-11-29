# DLSS 5, Neural Rendering, and OptiScaler Integration Guide

This document describes how `kjk` prepares linear HDR rendering buffers, pre-upscale exposure/reactive hooks, and Vulkan extensions for NVIDIA DLSS, OptiScaler, and future DLSS 5 / Neural Rendering (`nvngx_dlssnr.dll`) runtimes.

---

## 1. Render Pipeline & `PreNeuralSlot` Architecture

In Enhanced and Enhanced Lightmaps modes (on single-sample cameras such as TAA, kjk Upscaler, DLAA, and DLSS), the main 3D scene renders directly in **linear HDR** (`Rgba16Float`) before any tonemapping:

1. **`Core3dSystems::Prepass`** — Reverse-Z hardware depth, camera + skinned + rigid motion vectors (`MotionVectorPrepass`), and view normals (`NormalPrepass`).
2. **`Core3dSystems::MainPass`** — `odyssey.wgsl` linear lighting (PBR, Phase 5 SSR/water/contact shadows, Phase 6 DDGI + ReSTIR DI) + `legacy_blend` weighted blended transparency.
3. **`VolumetricsPass`** — Half-res volumetric fog/light-shafts with 3×3 bilateral upsample into linear HDR.
4. **`PreNeuralSlot`** (`crates/game/src/exposure.rs`) — Canonical pre-upscaling / pre-neural render-graph slot (`.after(VolumetricsPass).before(Core3dSystems::EarlyPostProcess)`):
   - Runs **`ClassicDlssDecodePass`** when **Classic + DLSS** is active so NGX never consumes non-linear sRGB values inside `Rgba16Float`.
   - Runs GPU **`meter_exposure`** only when the environment variable `KJK_DLSS_EXPOSURE=metered` or `KJK_DLSS_REACTIVE_MASK=1` is set. The pass fills `PreNeuralInputs.exposure_view` (a `1×1 R32Float` exposure texture in the format NGX reads) and, with the reactive mask asked for, `PreNeuralInputs.reactive_mask_view` (`R8Unorm`).
   - These two textures are an experimental hook. They are computed, but nothing hands them to DLSS or OptiScaler yet, so they do not change the picture.
5. **`Core3dSystems::EarlyPostProcess`** — Temporal Resolve (`upscale.rs`, Bevy TAA, DLAA/DLSS, or external OptiScaler / NGX hook).
6. **`Core3dSystems::PostProcess`** — Bloom (Enhanced) → Filmic Tonemap / `RollOffPass` (`AgX` default, or `encode_classic_srgb` under Classic + DLSS) → CAS `SharpenPass` → `VideoEffectPass` → Crisp native-res HUD/UI overlay (`OverlayCamera`).

> **Zero-Overhead Guarantee:** When neither `KJK_DLSS_EXPOSURE=metered` nor `KJK_DLSS_REACTIVE_MASK=1` is set (the default), `ExposurePlugin` inserts no render-world marker and schedules **0 GPU passes, 0 textures, and 0 bind groups**. Likewise, `ClassicDlssGuard` activates **only** when `LightingMode::Classic` is paired with `Dlss`.

---

## 2. Input Buffer Contract

| Buffer / Input | Format / Range | Producer / Notes |
| --- | --- | --- |
| **Scene Color** | `Rgba16Float` linear HDR `[0, 60000]` | NaN/Inf sanitized across all shaders; Classic+DLSS linearized in `PreNeuralSlot` (`ClassicDlssGuard`). |
| **Depth** | Reverse-Z hardware depth | `DepthPrepass` (`DlssFeatureFlags::InvertedDepth`). |
| **Motion Vectors** | `Rg16Float` / screen-space deltas | `MotionVectorPrepass` + rigid/skinned `motion_proxy`. |
| **Normals** | Encoded world normals | `NormalPrepass` (enabled for Enhanced AO / SSR / RT / RTGI). |
| **Metered Exposure** | `1×1 R32Float` linear scale `[0.125, 8.0]` | Enabled via `KJK_DLSS_EXPOSURE=metered`. Key value `0.18`, asymmetric adaptation (`τ_up = 1.4s`, `τ_down = 2.6s`). Computed but not yet passed to DLSS or OptiScaler. |
| **Reactive Mask** | Optional `R8Unorm` render-subrect mask | Enabled via `KJK_DLSS_REACTIVE_MASK=1` (`smoothstep` over HDR emissive/sabers above `1.25`). Computed but not yet passed to DLSS or OptiScaler. |

---

## 3. OptiScaler Setup (Windows Vulkan)

1. Build or launch the Windows executable with the `dlss` Cargo feature (`cargo build --release -p launcher --features dlss`).
2. Place OptiScaler (`OptiScaler.dll` / renamed NGX proxy + `OptiScaler.ini`) alongside `kjk.exe`.
3. In `OptiScaler.ini`:
   - Keep Vulkan NGX hooking enabled (`Vulkan` API path).
   - Do not enable OptiScaler's built-in filmic tonemapper unless debugging HDR intermediate frames, as `kjk` runs its own AgX/ACES `RollOffPass` + CAS sharpening **after** upscaling and before the HUD.
4. On startup, `kjk` scans loaded modules via `ExternalUpscalers` (`crates/game/src/reshade.rs`) and logs detection flags for `OptiScaler.dll` / `OptiScaler.ini`, `nvngx_dlssnr.dll`, and `nvngx_dlssg.dll` (also recorded in `facts.json`).
   - If multi-sample MSAA (`2x` or `4x`) is selected while OptiScaler or `nvngx_dlssnr.dll` is loaded, `kjk` logs an advisory to switch Anti-aliasing to **DLAA / DLSS / TAA** for depth, motion vector, and linear HDR compatibility.
   - Set **External Overlay Key** (`Insert`, `Home`, or `F11`) under Options → Graphics to toggle mouse cursor release while operating OptiScaler's live overlay without fighting game camera grab.

---

## 4. NVIDIA DLSS 5 Neural Rendering & Extra Vulkan Extensions

When experimenting with newer NVIDIA NGX runtimes (`nvngx_dlssnr.dll`) or custom neural Vulkan layers requiring additional device extensions beyond Bevy's stock `dlss_wgpu` set:

- Set `KJK_VULKAN_EXTRA_EXTS` to a comma-separated list of Vulkan device extension names before launch, for example:
  ```powershell
  $env:KJK_VULKAN_EXTRA_EXTS = "VK_NV_cooperative_matrix,VK_NV_cooperative_matrix2"
  .\kjk.exe play
  ```
- Each requested extension is checked against `adapter.supports_extension(...)` during `RawVulkanInitSettings` device creation; supported extensions are enabled and logged, and unsupported ones are skipped with a warning. An extension that the adapter supports but whose own required extensions are missing from the list can still make device creation fail, so list its dependencies too.
- Future native DLSS 5 / NR SDK integration attaches directly to `PreNeuralInputs` inside `Core3d` after `PreNeuralSlot` (before `EarlyPostProcess`).
