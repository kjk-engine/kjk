# KJK Mod Authoring Skill — Tier 3 Client View WASM (`[view_wasm]`)

Use this skill when building **client-only presentation mods** in Rust targeting `wasm32-unknown-unknown` (custom HUD overlays, target lock-on reticles, camera offsets/shake, mod audio clips, and view-triggered actions).

## 1. Zero-Dependency `#![no_std]` View SDK (`mod_abi::view_sdk`)
- Depend on `mod_abi` (`default-features = false`) and use `mod_abi::view_sdk::*` (`HudCanvas`, `CameraCmd`, `ViewInput`, `ViewEntityReader`, `ActionTrigger`).
- Declare `[capabilities] view_wasm = true` (and `view_look_steer = true` only if calling `set_look_steer`, which is automatically disabled during `FriendlyFire::Full` or `!allow_client_mods`).
- Subscribe only to the exact `all_peers` components (`[view_wasm].components`), notices (`[view_wasm].notices`), and target sim actions (`[view_wasm].targets`) you need.

## 2. Client-Only Purity & Gamepad Bindings
- A pure `[view_wasm]` + `ui/` mod is classified as `ClientOnly` and never changes the co-op simulation handshake digest or triggers save-load warnings.
- Declare client view inputs in `[inputs.<id>]` with `kind = "view"` and optional `default_gamepad = "RightStickPress"` (persisted under `modpad.<mod>.<input>`).
- Hybrid mods shipping both `wasm/` and `view_wasm/` build both targets in a single `kjk mod build <dir>` invocation.

## 3. Build, Verify & Benchmark
```bash
kjk mod build ./my-view-mod
kjk mod check ./my-view-mod --json
kjk mod test ./my-view-mod --verify-view --json
kjk mod bench ./my-view-mod --json
kjk mod pack ./my-view-mod --compression lz4 --key ./signing.key.toml
```
